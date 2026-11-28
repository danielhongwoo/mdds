//! reliable writer / reader로 번호 샘플 (u32)을 주고받는 예제 (chapter10).
//!
//! 엔드포인트 디스커버리 (SEDP, chapter11)가 없으므로 매칭은 이 예제의 임시 규칙으로 한다.
//! SPDP로 mdds 참가자 (vendorId 02 48)를 발견하면, 그 참가자의 첫 사용자 엔드포인트
//! (writer `00 00 01 02`, reader `00 00 01 07`)와 매칭하고 상대의 기본 유니캐스트 로케이터로
//! 보낸다. 참가자가 사라지면 매칭을 푼다.
//!
//!   cargo run -p mdds --example reliable -- sub --seconds 20
//!   cargo run -p mdds --example reliable -- pub --count 100
//!
//! 옵션은 `--help`.

use std::net::Ipv4Addr;
use std::process::ExitCode;
use std::time::{Duration, Instant};

use mdds::{Participant, ReliableReaderHandle, ReliableWriterHandle, Sample, UdpConfig};
use mdds_rtps::discovery::SpdpEvent;
use mdds_rtps::reliable::{ReaderDurability, ReaderProxyConfig, WriterProxyConfig};
use mdds_rtps::{EntityId, Guid, GuidPrefix, Locator, MDDS_VENDOR_ID};

/// 매칭 상대로 보는 원격 엔드포인트. 이 예제가 만드는 엔드포인트도 같은 entityId를 갖는다
/// (참가자의 첫 사용자 엔드포인트. entityKey 1).
const WRITER_ID: EntityId = EntityId([0x00, 0x00, 0x01, 0x02]);
const READER_ID: EntityId = EntityId([0x00, 0x00, 0x01, 0x07]);

const USAGE: &str = "\
usage: reliable sub [options]
       reliable pub [options]

common options:
  --interface IP     local address for locators and multicast (default 127.0.0.1)
  --domain N         DDS domain id (default 0)

sub options:
  --seconds N        stop after N seconds (default 20)

pub options:
  --count N          number of samples (default 100)
  --period-ms MS     time between samples (default 20)
  --wait-secs N      give up waiting for a reader or for acknowledgments after N seconds (default 15)";

struct Options {
    publish: bool,
    interface: Ipv4Addr,
    domain_id: u32,
    seconds: u64,
    count: u32,
    period: Duration,
    wait: Duration,
}

fn parse(args: &[String]) -> Result<Options, String> {
    let mut options = Options {
        publish: match args.first().map(String::as_str) {
            Some("pub") => true,
            Some("sub") => false,
            _ => return Err("first argument must be pub or sub".into()),
        },
        interface: Ipv4Addr::LOCALHOST,
        domain_id: 0,
        seconds: 20,
        count: 100,
        period: Duration::from_millis(20),
        wait: Duration::from_secs(15),
    };
    let mut rest = args[1..].iter();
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
            "--count" => options.count = value()?.parse().map_err(|e| bad(&e))?,
            "--period-ms" => {
                options.period = Duration::from_millis(value()?.parse().map_err(|e| bad(&e))?)
            }
            "--wait-secs" => {
                options.wait = Duration::from_secs(value()?.parse().map_err(|e| bad(&e))?)
            }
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
    let participant = match Participant::new(config) {
        Ok(participant) => participant,
        Err(e) => {
            eprintln!("error: cannot open sockets: {e}");
            return ExitCode::FAILURE;
        }
    };
    println!(
        "participantId {}, guidPrefix {:?}, unicast {}",
        participant.participant_id(),
        participant.guid_prefix(),
        show(participant.unicast_locator()),
    );
    let ok = if options.publish {
        publish(participant, &options)
    } else {
        subscribe(participant, &options)
    };
    if ok {
        ExitCode::SUCCESS
    } else {
        ExitCode::FAILURE
    }
}

/// 매칭할 엔드포인트의 짝. 쪽마다 하나만 쓴다.
enum Endpoint {
    Writer(ReliableWriterHandle),
    Reader(ReliableReaderHandle),
}

/// SPDP 사건을 매칭으로 옮긴다 (SEDP 대신 쓰는 이 예제의 임시 규칙).
fn follow_discovery(participant: &mut Participant, endpoint: &Endpoint, started: Instant) {
    for event in participant.take_discovery_events() {
        let at = started.elapsed().as_secs_f64();
        match event {
            SpdpEvent::Discovered(prefix) => {
                let Some(remote) = participant
                    .discovered_participants()
                    .find(|p| p.data.guid_prefix == prefix)
                else {
                    continue;
                };
                if remote.data.vendor_id != MDDS_VENDOR_ID {
                    continue;
                }
                let unicast = remote.data.default_unicast_locators.clone();
                match endpoint {
                    Endpoint::Writer(w) => {
                        let guid = Guid {
                            prefix,
                            entity_id: READER_ID,
                        };
                        participant.match_remote_reader(
                            *w,
                            ReaderProxyConfig {
                                remote_reader_guid: guid,
                                unicast_locator_list: unicast,
                                multicast_locator_list: vec![],
                                durability: ReaderDurability::Volatile,
                            },
                        );
                        println!("{at:7.3}s matched reader {guid:?}");
                    }
                    Endpoint::Reader(r) => {
                        let guid = Guid {
                            prefix,
                            entity_id: WRITER_ID,
                        };
                        participant.match_remote_writer(
                            *r,
                            WriterProxyConfig {
                                remote_writer_guid: guid,
                                unicast_locator_list: unicast,
                                multicast_locator_list: vec![],
                            },
                        );
                        println!("{at:7.3}s matched writer {guid:?}");
                    }
                }
            }
            SpdpEvent::Removed { guid_prefix, .. } => {
                let removed = match endpoint {
                    Endpoint::Writer(w) => {
                        participant.unmatch_remote_reader(*w, remote(guid_prefix, READER_ID))
                    }
                    Endpoint::Reader(r) => {
                        participant.unmatch_remote_writer(*r, remote(guid_prefix, WRITER_ID))
                    }
                };
                if removed {
                    println!("{at:7.3}s unmatched {guid_prefix:?}");
                }
            }
            SpdpEvent::Updated(_) => {}
        }
    }
}

fn remote(prefix: GuidPrefix, entity_id: EntityId) -> Guid {
    Guid { prefix, entity_id }
}

fn publish(mut participant: Participant, options: &Options) -> bool {
    let started = Instant::now();
    let writer = participant.create_reliable_writer();
    let endpoint = Endpoint::Writer(writer);
    println!("writer {:?}", participant.reliable_writer_guid(writer));

    // 1. 매칭된 reader가 생길 때까지 기다린다. VOLATILE이라 그 전에 쓴 샘플은 가지 않는다.
    let give_up = Instant::now() + options.wait;
    let mut matched = false;
    while !matched && Instant::now() < give_up {
        participant.run_for(Duration::from_millis(100));
        follow_discovery(&mut participant, &endpoint, started);
        matched = participant
            .discovered_participants()
            .any(|p| p.data.vendor_id == MDDS_VENDOR_ID);
    }
    if !matched {
        eprintln!("error: no mdds reader found within {:?}", options.wait);
        return false;
    }

    // 2. 쓴다.
    for value in 1..=options.count {
        if let Err(e) = participant.write_reliable(writer, &value) {
            eprintln!("error: {e}");
            return false;
        }
        participant.run_for(options.period);
        follow_discovery(&mut participant, &endpoint, started);
    }
    println!(
        "{:7.3}s wrote {} samples, unacked {}",
        started.elapsed().as_secs_f64(),
        options.count,
        participant.unacked_changes(writer)
    );

    // 3. 모두 확인받을 때까지 기다린다. 확인받기 전에 끝나면 잃은 샘플을 다시 보낼 수 없다.
    let give_up = Instant::now() + options.wait;
    while participant.unacked_changes(writer) > 0 && Instant::now() < give_up {
        participant.run_for(Duration::from_millis(100));
        follow_discovery(&mut participant, &endpoint, started);
    }
    let unacked = participant.unacked_changes(writer);
    println!("{:7.3}s unacked {unacked}", started.elapsed().as_secs_f64());
    unacked == 0
}

fn subscribe(mut participant: Participant, options: &Options) -> bool {
    let started = Instant::now();
    let reader = participant.create_reliable_reader();
    let endpoint = Endpoint::Reader(reader);
    println!("reader {:?}", participant.reliable_reader_guid(reader));

    let deadline = started + Duration::from_secs(options.seconds);
    let mut values: Vec<u32> = Vec::new();
    while let Some(left) = deadline.checked_duration_since(Instant::now()) {
        let samples: Vec<Sample<u32>> =
            participant.take_reliable(reader, left.min(Duration::from_millis(100)));
        values.extend(samples.iter().map(|s| s.value));
        follow_discovery(&mut participant, &endpoint, started);
    }
    let in_order = values.iter().zip(1..).all(|(v, expected)| *v == expected);
    println!(
        "received {}, first {:?}, last {:?}, in order without gaps: {in_order}",
        values.len(),
        values.first(),
        values.last()
    );
    in_order
}

fn show(locator: Locator) -> String {
    match locator.ipv4() {
        Some(ip) => format!("{ip}:{}", locator.port),
        None => format!("{locator:?}"),
    }
}
