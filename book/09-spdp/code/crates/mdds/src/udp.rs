//! UDP 드라이버: 소켓을 열고, 데이터그램을 보내고 받는다 (RTPS 2.5 Sec. 9.5, 9.6.2).
//!
//! 프로토콜 판단은 하나도 하지 않는다. 무엇을 어디로 보낼지는 mdds-rtps의 writer가, 받은
//! 바이트로 무엇을 할지는 reader가 정한다. 이 모듈이 하는 일은 셋이다.
//! - participantId 찾기: 사용자 유니캐스트 포트와 메타트래픽 (SPDP) 유니캐스트 포트를
//!   participantId 0부터 차례로 bind해 보고, 둘 다 성공한 첫 번호를 쓴다 (Sec. 9.6.2.1).
//! - 멀티캐스트: 사용자 멀티캐스트 포트와 SPDP 멀티캐스트 포트를 같은 호스트의 다른 참가자와
//!   함께 쓰도록 SO_REUSEADDR / SO_REUSEPORT를 걸고 bind한 뒤 그룹에 가입한다.
//! - 받기: 소켓마다 스레드 하나가 데이터그램을 받아 채널에 넣는다.

use std::io;
use std::net::{Ipv4Addr, SocketAddr, SocketAddrV4, UdpSocket};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, Sender};
use std::thread::{self, JoinHandle};
use std::time::Duration;

use mdds_rtps::{DEFAULT_MULTICAST_ADDRESS, Locator, OutgoingMessage, PortMapping};
use socket2::{Domain, Protocol, SockAddr, Socket, Type};

/// UDP 데이터그램의 최대 크기. RTPS 메시지 하나가 데이터그램 하나다 (Sec. 9.5).
const MAX_DATAGRAM: usize = 65_536;

/// 받는 스레드가 멈출 때가 되었는지 확인하는 간격.
const POLL_INTERVAL: Duration = Duration::from_millis(100);

/// 드라이버 설정.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UdpConfig {
    pub domain_id: u32,
    pub ports: PortMapping,
    /// 이 참가자의 주소. 로케이터에 싣는 주소이고, 멀티캐스트를 보내고 가입하는 인터페이스다.
    pub interface: Ipv4Addr,
    /// 가입할 멀티캐스트 그룹. `None`이면 멀티캐스트 소켓을 열지 않는다.
    pub multicast_group: Option<Ipv4Addr>,
    /// participantId를 이 값까지 시도한다 (포함).
    pub max_participant_id: u32,
}

impl Default for UdpConfig {
    /// 도메인 0, 규격의 기본 포트, 루프백 인터페이스, 239.255.0.1 가입.
    fn default() -> Self {
        UdpConfig {
            domain_id: 0,
            ports: PortMapping::DEFAULT,
            interface: Ipv4Addr::LOCALHOST,
            multicast_group: Some(DEFAULT_MULTICAST_ADDRESS),
            // 기본 매개변수로는 호스트 하나, 도메인 하나에 약 120개 (Sec. 9.6.2.3).
            max_participant_id: 119,
        }
    }
}

/// 받은 데이터그램 하나.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Datagram {
    pub from: SocketAddr,
    pub bytes: Vec<u8>,
}

/// 열린 UDP 소켓들.
#[derive(Debug)]
pub struct UdpTransport {
    config: UdpConfig,
    participant_id: u32,
    unicast_port: u16,
    multicast_port: Option<u16>,
    metatraffic_unicast_port: u16,
    metatraffic_multicast_port: Option<u16>,
    /// 사용자 유니캐스트 포트로 받고, 모든 메시지를 이 소켓으로 보낸다.
    unicast: UdpSocket,
    received: Receiver<Datagram>,
    stop: Arc<AtomicBool>,
    threads: Vec<JoinHandle<()>>,
}

impl UdpTransport {
    /// participantId를 찾고 소켓을 연다.
    pub fn open(config: UdpConfig) -> io::Result<Self> {
        let BoundUnicast {
            participant_id,
            user: (unicast_port, unicast),
            metatraffic: (metatraffic_unicast_port, metatraffic_unicast),
        } = bind_unicast(&config)?;
        // 멀티캐스트를 보낼 인터페이스. 정하지 않으면 운영체제가 경로표로 고른다.
        unicast.set_multicast_if_v4(&config.interface)?;
        // 같은 호스트의 다른 참가자도 멀티캐스트를 받도록 루프백을 켠다 (기본값이지만 밝혀 둔다).
        unicast.set_multicast_loop_v4(true)?;
        let unicast: UdpSocket = unicast.into();

        let open_multicast = |port: Option<u16>| -> io::Result<Option<(u16, UdpSocket)>> {
            match config.multicast_group {
                Some(group) => {
                    let port = port.ok_or_else(|| port_overflow(config.domain_id))?;
                    Ok(Some((port, bind_multicast(group, port, config.interface)?)))
                }
                None => Ok(None),
            }
        };
        let multicast = open_multicast(config.ports.user_multicast_port(config.domain_id))?;
        let metatraffic_multicast =
            open_multicast(config.ports.spdp_multicast_port(config.domain_id))?;

        let (tx, received) = mpsc::channel();
        let stop = Arc::new(AtomicBool::new(false));
        let mut threads = vec![
            spawn_receiver(unicast.try_clone()?, tx.clone(), stop.clone())?,
            spawn_receiver(metatraffic_unicast, tx.clone(), stop.clone())?,
        ];
        let mut port_of = |socket: Option<(u16, UdpSocket)>| -> io::Result<Option<u16>> {
            match socket {
                Some((port, socket)) => {
                    threads.push(spawn_receiver(socket, tx.clone(), stop.clone())?);
                    Ok(Some(port))
                }
                None => Ok(None),
            }
        };
        let multicast_port = port_of(multicast)?;
        let metatraffic_multicast_port = port_of(metatraffic_multicast)?;
        Ok(UdpTransport {
            config,
            participant_id,
            unicast_port,
            multicast_port,
            metatraffic_unicast_port,
            metatraffic_multicast_port,
            unicast,
            received,
            stop,
            threads,
        })
    }

    pub fn config(&self) -> &UdpConfig {
        &self.config
    }

    pub fn participant_id(&self) -> u32 {
        self.participant_id
    }

    /// 이 참가자의 사용자 유니캐스트 로케이터. 상대 writer가 이 로케이터로 보내면 받는다.
    pub fn unicast_locator(&self) -> Locator {
        Locator::udpv4(self.config.interface, u32::from(self.unicast_port))
    }

    /// 가입한 멀티캐스트 그룹의 사용자 로케이터.
    pub fn multicast_locator(&self) -> Option<Locator> {
        let group = self.config.multicast_group?;
        Some(Locator::udpv4(group, u32::from(self.multicast_port?)))
    }

    /// 내장 엔드포인트 (SPDP)의 유니캐스트 로케이터. SPDP 공지의 metatrafficUnicastLocator다.
    pub fn metatraffic_unicast_locator(&self) -> Locator {
        Locator::udpv4(
            self.config.interface,
            u32::from(self.metatraffic_unicast_port),
        )
    }

    /// 가입한 멀티캐스트 그룹의 SPDP 로케이터 (Sec. 9.6.2.4의 DefaultMulticastLocator).
    pub fn metatraffic_multicast_locator(&self) -> Option<Locator> {
        let group = self.config.multicast_group?;
        Some(Locator::udpv4(
            group,
            u32::from(self.metatraffic_multicast_port?),
        ))
    }

    /// 메시지 하나를 보낸다. UDPv4 로케이터가 아니면 `InvalidInput`이다.
    pub fn send(&self, message: &OutgoingMessage) -> io::Result<()> {
        let (Some(ip), Ok(port)) = (message.locator.ipv4(), u16::try_from(message.locator.port))
        else {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                format!("not a UDPv4 locator: {:?}", message.locator),
            ));
        };
        self.unicast
            .send_to(&message.bytes, SocketAddrV4::new(ip, port))?;
        Ok(())
    }

    /// 데이터그램 하나를 기다린다. `timeout` 안에 오지 않으면 `None`.
    pub fn recv_timeout(&self, timeout: Duration) -> Option<Datagram> {
        self.received.recv_timeout(timeout).ok()
    }

    /// 이미 도착해 있는 데이터그램 하나. 없으면 `None`.
    pub fn try_recv(&self) -> Option<Datagram> {
        self.received.try_recv().ok()
    }
}

impl Drop for UdpTransport {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        for thread in self.threads.drain(..) {
            let _ = thread.join();
        }
    }
}

fn port_overflow(domain_id: u32) -> io::Error {
    io::Error::new(
        io::ErrorKind::InvalidInput,
        format!("port for domain {domain_id} does not fit in 16 bits"),
    )
}

/// participantId 하나로 연 유니캐스트 소켓 둘.
struct BoundUnicast {
    participant_id: u32,
    user: (u16, Socket),
    metatraffic: (u16, UdpSocket),
}

/// participantId를 0부터 늘려 가며 사용자 유니캐스트 포트와 메타트래픽 유니캐스트 포트를
/// bind한다 (Sec. 9.6.2.1: "participantId values ideally start at 0 and are incremented").
/// 두 포트는 같은 participantId의 것이어야 하므로, 하나라도 쓰이고 있으면 다음 번호로 넘어간다.
///
/// SO_REUSEADDR / SO_REUSEPORT를 걸지 않는다. 이 포트는 참가자마다 달라야 하고, 이미 다른
/// 참가자가 쓰고 있으면 bind가 실패해야 다음 번호로 넘어갈 수 있다.
fn bind_unicast(config: &UdpConfig) -> io::Result<BoundUnicast> {
    let ports = &config.ports;
    for participant_id in 0..=config.max_participant_id {
        let (Some(user_port), Some(metatraffic_port)) = (
            ports.user_unicast_port(config.domain_id, participant_id),
            ports.spdp_unicast_port(config.domain_id, participant_id),
        ) else {
            return Err(port_overflow(config.domain_id));
        };
        let user = match bind_exclusive(user_port) {
            Ok(socket) => socket,
            Err(e) if e.kind() == io::ErrorKind::AddrInUse => continue,
            Err(e) => return Err(e),
        };
        match bind_exclusive(metatraffic_port) {
            Ok(metatraffic) => {
                return Ok(BoundUnicast {
                    participant_id,
                    user: (user_port, user),
                    metatraffic: (metatraffic_port, metatraffic.into()),
                });
            }
            Err(e) if e.kind() == io::ErrorKind::AddrInUse => continue,
            Err(e) => return Err(e),
        }
    }
    Err(io::Error::new(
        io::ErrorKind::AddrInUse,
        format!(
            "participantId 0..={} are all in use",
            config.max_participant_id
        ),
    ))
}

/// 모든 주소 (0.0.0.0)의 `port`에 재사용 옵션 없이 bind한 UDP 소켓.
fn bind_exclusive(port: u16) -> io::Result<Socket> {
    let socket = Socket::new(Domain::IPV4, Type::DGRAM, Some(Protocol::UDP))?;
    socket.bind(&SockAddr::from(SocketAddrV4::new(
        Ipv4Addr::UNSPECIFIED,
        port,
    )))?;
    Ok(socket)
}

/// 멀티캐스트 포트를 연다. 같은 호스트, 같은 도메인의 참가자는 모두 같은 포트를 쓰므로
/// bind 전에 SO_REUSEADDR와 SO_REUSEPORT를 건다.
fn bind_multicast(group: Ipv4Addr, port: u16, interface: Ipv4Addr) -> io::Result<UdpSocket> {
    let socket = Socket::new(Domain::IPV4, Type::DGRAM, Some(Protocol::UDP))?;
    socket.set_reuse_address(true)?;
    socket.set_reuse_port(true)?;
    socket.bind(&SockAddr::from(SocketAddrV4::new(
        Ipv4Addr::UNSPECIFIED,
        port,
    )))?;
    socket.join_multicast_v4(&group, &interface)?;
    Ok(socket.into())
}

/// 소켓 하나에서 받은 데이터그램을 채널로 넘기는 스레드.
fn spawn_receiver(
    socket: UdpSocket,
    tx: Sender<Datagram>,
    stop: Arc<AtomicBool>,
) -> io::Result<JoinHandle<()>> {
    socket.set_read_timeout(Some(POLL_INTERVAL))?;
    Ok(thread::spawn(move || {
        let mut buf = vec![0; MAX_DATAGRAM];
        while !stop.load(Ordering::Relaxed) {
            match socket.recv_from(&mut buf) {
                Ok((len, from)) => {
                    let datagram = Datagram {
                        from,
                        bytes: buf[..len].to_vec(),
                    };
                    if tx.send(datagram).is_err() {
                        return;
                    }
                }
                Err(e)
                    if matches!(
                        e.kind(),
                        io::ErrorKind::WouldBlock | io::ErrorKind::TimedOut
                    ) => {}
                Err(_) => return,
            }
        }
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 시험마다 다른 도메인을 써서 같은 호스트의 다른 시험, lab의 프로세스와 겹치지 않게 한다.
    fn config(domain_id: u32) -> UdpConfig {
        UdpConfig {
            domain_id,
            ..UdpConfig::default()
        }
    }

    #[test]
    fn second_participant_on_the_same_host_gets_the_next_participant_id() {
        let a = UdpTransport::open(config(201)).unwrap();
        let b = UdpTransport::open(config(201)).unwrap();
        assert_eq!(b.participant_id(), a.participant_id() + 1);
        // 7400 + 250 * 201 + 11 + 2 * participantId
        assert_eq!(a.unicast_locator().port, 57661 + 2 * a.participant_id());
        assert_eq!(b.unicast_locator().port, a.unicast_locator().port + 2);
        // 멀티캐스트 포트는 둘이 같다 (7400 + 250 * 201 + 1).
        assert_eq!(a.multicast_locator().unwrap().port, 57651);
        assert_eq!(a.multicast_locator(), b.multicast_locator());
        // 메타트래픽 포트도 같은 participantId를 쓴다 (chapter9): 7400 + 250 * 201 + 10 + 2 * id.
        assert_eq!(
            a.metatraffic_unicast_locator().port,
            57660 + 2 * a.participant_id()
        );
        assert_eq!(
            b.metatraffic_unicast_locator().port,
            a.metatraffic_unicast_locator().port + 2
        );
        assert_eq!(a.metatraffic_multicast_locator().unwrap().port, 57650);
    }

    #[test]
    fn exhausted_participant_ids_are_an_error() {
        let cfg = UdpConfig {
            max_participant_id: 0,
            multicast_group: None,
            ..config(202)
        };
        let _first = UdpTransport::open(cfg.clone()).unwrap();
        let second = UdpTransport::open(cfg).unwrap_err();
        assert_eq!(second.kind(), io::ErrorKind::AddrInUse);
    }

    #[test]
    fn participant_id_is_skipped_when_its_metatraffic_port_is_taken() {
        // participantId 0의 SPDP 유니캐스트 포트 (7400 + 250 * 205 + 10)만 다른 소켓이 쓰고 있다.
        let _taken = UdpSocket::bind(SocketAddrV4::new(Ipv4Addr::UNSPECIFIED, 58660)).unwrap();
        let t = UdpTransport::open(config(205)).unwrap();
        assert_eq!(t.participant_id(), 1);
        assert_eq!(t.unicast_locator().port, 58663);
        assert_eq!(t.metatraffic_unicast_locator().port, 58662);
    }

    #[test]
    fn unicast_message_arrives() {
        let a = UdpTransport::open(config(203)).unwrap();
        let b = UdpTransport::open(config(203)).unwrap();
        a.send(&OutgoingMessage {
            locator: b.unicast_locator(),
            bytes: b"RTPS hello".to_vec(),
        })
        .unwrap();
        let datagram = b.recv_timeout(Duration::from_secs(2)).unwrap();
        assert_eq!(datagram.bytes, b"RTPS hello");
    }
}
