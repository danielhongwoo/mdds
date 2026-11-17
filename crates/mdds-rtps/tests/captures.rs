//! 캡처의 RTPS 메시지 전부를 읽고 다시 써서 같은 바이트가 되는지 본다 (chapter7 Lab 7-3).
//!
//! 입력은 `captures/cyclone-fastdds/`의 참고 캡처다. 프레임 번호는 Wireshark의 번호와 같다.

mod common;

use std::collections::BTreeMap;

use common::{Datagram, read_capture};
use mdds_rtps::Message;

/// 캡처 이름과 그 안의 RTPS 메시지 수 (`tshark -r <캡처> -Y rtps | wc -l`).
const CAPTURES: [(&str, usize); 10] = [
    ("best-effort-cyclone-pub", 157),
    ("best-effort-fastdds-pub", 150),
    ("dispose-on-exit", 276),
    ("large-sample", 310),
    ("lease-expiry", 286),
    ("partition-mismatch", 59),
    ("qos-mismatch", 59),
    ("reliable-cyclone-pub", 256),
    ("reliable-fastdds-pub", 205),
    ("xcdr2", 270),
];

fn rtps_messages(name: &str) -> Vec<Datagram> {
    read_capture(name)
        .into_iter()
        .filter(Datagram::is_rtps)
        .collect()
}

#[test]
fn every_message_in_every_capture_decodes_and_encodes_to_the_same_bytes() {
    for (name, expected) in CAPTURES {
        let messages = rtps_messages(name);
        assert_eq!(messages.len(), expected, "{name}: RTPS 메시지 수");
        for datagram in &messages {
            let message = Message::decode(&datagram.payload)
                .unwrap_or_else(|e| panic!("{name} 프레임 {}: {e}", datagram.frame));
            let encoded = message
                .encode()
                .unwrap_or_else(|e| panic!("{name} 프레임 {}: {e}", datagram.frame));
            assert_eq!(
                encoded, datagram.payload,
                "{name} 프레임 {}: 다시 쓴 바이트가 다르다",
                datagram.frame
            );
        }
    }
}

#[test]
#[ignore = "캡처에 무엇이 있는지 세어 출력한다: cargo test -p mdds-rtps --test captures census -- --ignored --nocapture"]
fn census() {
    // (벤더 ID, 서브메시지 id, flags) -> 개수
    let mut kinds: BTreeMap<(String, u8, u8), usize> = BTreeMap::new();
    for (name, _) in CAPTURES {
        for datagram in rtps_messages(name) {
            let message = Message::decode(&datagram.payload).unwrap();
            for submessage in &message.submessages {
                let key = (
                    format!("{:?}", message.header.vendor_id),
                    submessage.id(),
                    submessage.flags(),
                );
                *kinds.entry(key).or_default() += 1;
            }
        }
    }
    for ((vendor, id, flags), count) in kinds {
        println!("vendor {vendor} id {id:#04x} flags {flags:#04x}: {count}");
    }
}
