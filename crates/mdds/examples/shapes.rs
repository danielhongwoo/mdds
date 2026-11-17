//! best-effort로 ShapeType 샘플을 보내고 받는 예제 (chapter8).
//!
//! 디스커버리가 없으므로 받는 쪽 로케이터를 직접 적는다.
//!
//!   cargo run -p mdds --example shapes -- sub
//!   cargo run -p mdds --example shapes -- pub --peer 127.0.0.1:7411
//!   cargo run -p mdds --example shapes -- pub --multicast
//!
//! 옵션은 `--help`.

use std::net::{Ipv4Addr, SocketAddrV4};
use std::process::ExitCode;
use std::time::{Duration, Instant};

use mdds::{Participant, Sample, UdpConfig};
use mdds_cdr::{CdrDeserialize, CdrError, CdrReader, CdrSerialize, CdrWriter};
use mdds_rtps::Locator;

/// OMG 상호운용 테스트의 ShapeType (dds-rtps 526dc56e `srcC/shape.idl`).
/// chapter6의 `mdds-cdr/tests/shape_type.rs`와 같은 손 구현이다.
#[derive(Debug, Clone, PartialEq, Eq)]
struct ShapeType {
    color: String,
    x: i32,
    y: i32,
    shapesize: i32,
    additional_payload_size: Vec<u8>,
}

impl CdrSerialize for ShapeType {
    fn serialize(&self, w: &mut CdrWriter) -> Result<(), CdrError> {
        w.write(&self.color)?;
        w.write(&self.x)?;
        w.write(&self.y)?;
        w.write(&self.shapesize)?;
        w.write(&self.additional_payload_size)
    }
}

impl CdrDeserialize for ShapeType {
    fn deserialize(r: &mut CdrReader<'_>) -> Result<Self, CdrError> {
        Ok(ShapeType {
            color: r.read()?,
            x: r.read()?,
            y: r.read()?,
            shapesize: r.read()?,
            additional_payload_size: r.read()?,
        })
    }
}

const USAGE: &str = "\
usage: shapes sub [options]
       shapes pub [options]

common options:
  --interface IP     local address for locators and multicast (default 127.0.0.1)
  --domain N         DDS domain id (default 0)

sub options:
  --seconds N        stop after N seconds (default 10)

pub options:
  --peer IP:PORT     send to this unicast locator (repeatable)
  --multicast        send to the user multicast locator 239.255.0.1:<7401 + 250 * domain>
  --count N          number of samples (default 10)
  --period-ms MS     time between samples (default 100)
  --color NAME       color (default BLUE)";

struct Options {
    publish: bool,
    interface: Ipv4Addr,
    domain_id: u32,
    seconds: u64,
    peers: Vec<SocketAddrV4>,
    multicast: bool,
    count: u32,
    period: Duration,
    color: String,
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
        seconds: 10,
        peers: Vec::new(),
        multicast: false,
        count: 10,
        period: Duration::from_millis(100),
        color: "BLUE".into(),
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
            "--peer" => options.peers.push(value()?.parse().map_err(|e| bad(&e))?),
            "--multicast" => options.multicast = true,
            "--count" => options.count = value()?.parse().map_err(|e| bad(&e))?,
            "--period-ms" => {
                options.period = Duration::from_millis(value()?.parse().map_err(|e| bad(&e))?)
            }
            "--color" => options.color = value()?,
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
        "participantId {}, guidPrefix {:?}, unicast {}, multicast {}",
        participant.participant_id(),
        participant.guid_prefix(),
        show(participant.unicast_locator()),
        participant.multicast_locator().map_or("-".into(), show)
    );
    let result = if options.publish {
        publish(participant, &options)
    } else {
        subscribe(participant, &options);
        Ok(())
    };
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("error: {e}");
            ExitCode::FAILURE
        }
    }
}

fn show(locator: Locator) -> String {
    match locator.ipv4() {
        Some(ip) => format!("{ip}:{}", locator.port),
        None => format!("{locator:?}"),
    }
}

fn publish(mut participant: Participant, options: &Options) -> std::io::Result<()> {
    let writer = participant.create_writer();
    println!("writer {:?}", participant.writer_guid(writer));
    for peer in &options.peers {
        participant.add_reader_locator(writer, Locator::udpv4(*peer.ip(), u32::from(peer.port())));
    }
    if options.multicast {
        let Some(group) = participant.multicast_locator() else {
            return Err(std::io::Error::other("no multicast locator"));
        };
        participant.add_reader_locator(writer, group);
    }
    for i in 0..options.count {
        let shape = ShapeType {
            color: options.color.clone(),
            x: (10 * i as i32) % 250,
            y: (5 * i as i32) % 250,
            shapesize: 20,
            additional_payload_size: vec![],
        };
        let seq = participant.write(writer, &shape)?;
        println!(
            "write seq {}: {} {} {} [{}]",
            seq.0, shape.color, shape.x, shape.y, shape.shapesize
        );
        std::thread::sleep(options.period);
    }
    Ok(())
}

fn subscribe(mut participant: Participant, options: &Options) {
    let reader = participant.create_reader();
    println!("reader {:?}", participant.reader_guid(reader));
    let deadline = Instant::now() + Duration::from_secs(options.seconds);
    while let Some(left) = deadline.checked_duration_since(Instant::now()) {
        let samples: Vec<Sample<ShapeType>> = participant.take(reader, left);
        for s in samples {
            println!(
                "seq {} from {:?}: {} {} {} [{}]",
                s.sequence_number.0,
                s.writer,
                s.value.color,
                s.value.x,
                s.value.y,
                s.value.shapesize
            );
        }
    }
    let stats = participant.reader_stats(reader);
    println!(
        "accepted {}, lost {}, old {}, not for this reader {}, ignored {}, malformed {}",
        stats.accepted,
        stats.lost,
        stats.old,
        stats.not_for_this_reader,
        stats.ignored,
        stats.malformed
    );
}
