//! 참가자 하나를 실행하고 SPDP로 발견한 참가자와 지운 참가자를 출력하는 예제 (chapter9).
//!
//! 엔드포인트는 만들지 않는다. 공지를 보내고, 받은 공지로 참가자 목록을 유지할 뿐이다.
//!
//!   cargo run -p mdds --example spdp -- --seconds 30
//!
//! 옵션은 `--help`. 끝날 때 (`--seconds`가 지나거나 SIGINT가 아니라 정상 종료) 떠남을 알린다.

use std::net::{Ipv4Addr, SocketAddrV4};
use std::process::ExitCode;
use std::time::{Duration, Instant};

use mdds::{DiscoveryConfig, Participant, UdpConfig};
use mdds_rtps::Locator;
use mdds_rtps::discovery::{DiscoveredParticipant, SpdpEvent};

const USAGE: &str = "\
usage: spdp [options]

options:
  --interface IP     local address for locators and multicast (default 127.0.0.1)
  --domain N         DDS domain id (default 0)
  --seconds N        stop after N seconds and announce leaving (default 30)
  --lease-secs N     leaseDuration announced to others (default 10)
  --peer IP:PORT     also announce to this metatraffic unicast locator (repeatable)";

struct Options {
    interface: Ipv4Addr,
    domain_id: u32,
    seconds: u64,
    lease: Duration,
    peers: Vec<SocketAddrV4>,
}

fn parse(args: &[String]) -> Result<Options, String> {
    let mut options = Options {
        interface: Ipv4Addr::LOCALHOST,
        domain_id: 0,
        seconds: 30,
        lease: DiscoveryConfig::default().lease_duration,
        peers: Vec::new(),
    };
    let mut rest = args.iter();
    while let Some(flag) = rest.next() {
        let mut value = || {
            rest.next()
                .cloned()
                .ok_or_else(|| format!("{flag} needs a value"))
        };
        let bad = |e: &dyn std::fmt::Display| format!("{flag}: {e}");
        match flag.as_str() {
            "--interface" => options.interface = value()?.parse().map_err(|e| bad(&e))?,
            "--domain" => options.domain_id = value()?.parse().map_err(|e| bad(&e))?,
            "--seconds" => options.seconds = value()?.parse().map_err(|e| bad(&e))?,
            "--lease-secs" => {
                options.lease = Duration::from_secs(value()?.parse().map_err(|e| bad(&e))?)
            }
            "--peer" => options.peers.push(value()?.parse().map_err(|e| bad(&e))?),
            other => return Err(format!("unknown option {other}")),
        }
    }
    Ok(options)
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.iter().any(|a| a == "--help" || a == "-h") {
        println!("{USAGE}");
        return ExitCode::SUCCESS;
    }
    let options = match parse(&args) {
        Ok(options) => options,
        Err(e) => {
            eprintln!("error: {e}\n\n{USAGE}");
            return ExitCode::from(2);
        }
    };
    let config = UdpConfig {
        domain_id: options.domain_id,
        interface: options.interface,
        ..UdpConfig::default()
    };
    let discovery = DiscoveryConfig {
        lease_duration: options.lease,
        initial_peers: options
            .peers
            .iter()
            .map(|p| Locator::udpv4(*p.ip(), u32::from(p.port())))
            .collect(),
        ..DiscoveryConfig::default()
    };
    let mut participant = match Participant::with_discovery(config, discovery) {
        Ok(participant) => participant,
        Err(e) => {
            eprintln!("error: cannot open sockets: {e}");
            return ExitCode::FAILURE;
        }
    };
    println!(
        "participantId {}, guidPrefix {:?}, metatraffic {}, lease {}s",
        participant.participant_id(),
        participant.guid_prefix(),
        show(participant.metatraffic_unicast_locator()),
        options.lease.as_secs()
    );

    let started = Instant::now();
    let deadline = started + Duration::from_secs(options.seconds);
    while let Some(left) = deadline.checked_duration_since(Instant::now()) {
        participant.run_for(left.min(Duration::from_millis(100)));
        for event in participant.take_discovery_events() {
            let at = started.elapsed().as_secs_f64();
            match event {
                SpdpEvent::Discovered(prefix) | SpdpEvent::Updated(prefix) => {
                    let verb = if matches!(event, SpdpEvent::Discovered(_)) {
                        "discovered"
                    } else {
                        "updated"
                    };
                    let known = participant
                        .discovered_participants()
                        .find(|p| p.data.guid_prefix == prefix);
                    println!("{at:7.3}s {verb} {}", describe(prefix, known));
                }
                SpdpEvent::Removed {
                    guid_prefix,
                    reason,
                } => println!("{at:7.3}s removed {guid_prefix:?} ({reason:?})"),
            }
        }
    }
    println!(
        "{:7.3}s leaving, {} participant(s) known",
        started.elapsed().as_secs_f64(),
        participant.discovered_participants().count()
    );
    // participant를 버리면 떠남 (DATA(p[UD]))을 보낸다.
    ExitCode::SUCCESS
}

fn describe(prefix: mdds_rtps::GuidPrefix, participant: Option<&DiscoveredParticipant>) -> String {
    let Some(p) = participant else {
        return format!("{prefix:?}");
    };
    let lease = match mdds_rtps::qos::Duration::try_from(p.data.lease_duration) {
        Ok(mdds_rtps::qos::Duration::Finite(d)) => format!("{d:?}"),
        Ok(mdds_rtps::qos::Duration::Infinite) => "infinite".into(),
        Err(_) => "invalid".into(),
    };
    let locators: Vec<String> = p
        .data
        .metatraffic_unicast_locators
        .iter()
        .map(|l| show(*l))
        .collect();
    format!(
        "{prefix:?} vendor {:02x}{:02x}, lease {lease}, metatraffic [{}]",
        p.data.vendor_id.0[0],
        p.data.vendor_id.0[1],
        locators.join(", ")
    )
}

fn show(locator: Locator) -> String {
    match locator.ipv4() {
        Some(ip) => format!("{ip}:{}", locator.port),
        None => format!("kind {} port {}", locator.kind, locator.port),
    }
}
