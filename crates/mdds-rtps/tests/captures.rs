//! 캡처의 RTPS 메시지 전부를 읽고 다시 써서 같은 바이트가 되는지 본다 (chapter7 Lab 7-3).
//!
//! 입력은 `captures/cyclone-fastdds/`의 참고 캡처다. 프레임 번호는 Wireshark의 번호와 같다.

mod common;

use std::collections::BTreeMap;
use std::net::Ipv4Addr;

use common::{Datagram, ShapeType, frame, read_capture};
use mdds_cdr::{EncapsulationHeader, Endianness, RepresentationId, from_payload};
use mdds_rtps::{
    Data, EntityId, GuidPrefix, Locator, Message, ParameterId, ParameterList, ProtocolVersion,
    Receiver, SequenceNumber, SerializedPayload, Submessage, Unknown, VendorId,
};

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

#[test]
#[ignore = "fuzz의 시작 입력을 캡처에서 만든다: cargo test -p mdds-rtps --test captures write_fuzz_corpus -- --ignored"]
fn write_fuzz_corpus() {
    let fuzz = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("fuzz/corpus");
    let (messages, lists) = (fuzz.join("message"), fuzz.join("parameter_list"));
    std::fs::create_dir_all(&messages).unwrap();
    std::fs::create_dir_all(&lists).unwrap();
    for (name, _) in CAPTURES {
        for datagram in rtps_messages(name) {
            // 조각 하나가 13KB인 large-sample의 메시지는 fuzz를 느리게 하므로 뺀다.
            if datagram.payload.len() > 2048 {
                continue;
            }
            let file = format!("{name}-{}", datagram.frame);
            std::fs::write(messages.join(&file), &datagram.payload).unwrap();
            // 디스커버리 DATA의 페이로드에서 캡슐화 헤더를 뗀 ParameterList.
            let message = Message::decode(&datagram.payload).unwrap();
            for submessage in &message.submessages {
                if let Submessage::Data(data) = submessage
                    && let Some(payload) = data.payload
                    && ParameterList::from_payload(payload.bytes()).is_ok()
                {
                    std::fs::write(lists.join(&file), &payload.bytes()[4..]).unwrap();
                }
            }
        }
    }
}

const CYCLONE: VendorId = VendorId([0x01, 0x10]);
const FASTDDS: VendorId = VendorId([0x01, 0x0f]);
const PID_DEFAULT_UNICAST_LOCATOR: ParameterId = ParameterId(0x0031);
const PID_KEY_HASH: ParameterId = ParameterId(0x0070);
const PID_STATUS_INFO: ParameterId = ParameterId(0x0071);

fn blue(x: i32, y: i32) -> ShapeType {
    ShapeType {
        color: "BLUE".to_string(),
        x,
        y,
        shapesize: 20,
        additional_payload_size: Vec::new(),
    }
}

/// 메시지의 첫 DATA 서브메시지.
fn first_data<'m, 'a>(message: &'m Message<'a>) -> &'m Data<'a> {
    message
        .submessages
        .iter()
        .find_map(|submessage| match submessage {
            Submessage::Data(data) => Some(data),
            _ => None,
        })
        .expect("DATA가 있어야 한다")
}

#[test]
fn user_data_from_cyclone_deserializes_to_the_sample_in_the_subscriber_log() {
    // reliable-cyclone-pub 프레임 50: chapter6 Lab 6-1에서 손으로 읽은 샘플이다.
    let capture = read_capture("reliable-cyclone-pub");
    let message = Message::decode(&frame(&capture, 50).payload).unwrap();
    assert_eq!(message.header.vendor_id, CYCLONE);
    assert_eq!(message.header.version, ProtocolVersion::V2_5);
    assert!(matches!(
        message.submessages[..],
        [
            Submessage::InfoTimestamp(_),
            Submessage::Data(_),
            Submessage::Heartbeat(_)
        ]
    ));

    let data = first_data(&message);
    assert_eq!(data.reader_id, EntityId::UNKNOWN);
    assert_eq!(data.writer_id, EntityId([0x00, 0x00, 0x02, 0x02]));
    assert_eq!(data.writer_sn, SequenceNumber(12));
    assert_eq!(data.inline_qos, None);
    let Some(SerializedPayload::Data(payload)) = data.payload else {
        panic!("D 플래그가 있어야 한다");
    };
    assert_eq!(from_payload::<ShapeType>(payload), Ok(blue(161, 156)));
}

#[test]
fn user_data_from_fastdds_carries_info_dst_and_a_key_hash() {
    // reliable-fastdds-pub 프레임 32: Fast DDS writer의 첫 사용자 DATA.
    let capture = read_capture("reliable-fastdds-pub");
    let message = Message::decode(&frame(&capture, 32).payload).unwrap();
    assert_eq!(message.header.vendor_id, FASTDDS);
    assert_eq!(
        message.header.version,
        ProtocolVersion { major: 2, minor: 2 }
    );
    assert!(matches!(
        message.submessages[..],
        [
            Submessage::InfoDestination(_),
            Submessage::InfoTimestamp(_),
            Submessage::Data(_),
            Submessage::Unknown(Unknown { id: 0x80, .. })
        ]
    ));

    let data = first_data(&message);
    assert_eq!(data.reader_id, EntityId([0x00, 0x00, 0x02, 0x07]));
    assert_eq!(data.writer_id, EntityId([0x00, 0x00, 0x01, 0x02]));
    assert_eq!(data.writer_sn, SequenceNumber(2));
    let inline_qos = data.inline_qos.as_ref().unwrap();
    assert_eq!(inline_qos.parameters.len(), 1);
    assert_eq!(inline_qos.get(PID_KEY_HASH).unwrap().value.len(), 16);
    let Some(SerializedPayload::Data(payload)) = data.payload else {
        panic!("D 플래그가 있어야 한다");
    };
    assert_eq!(from_payload::<ShapeType>(payload), Ok(blue(194, 66)));
}

#[test]
fn receiver_state_follows_info_dst_and_info_ts() {
    let cyclone = GuidPrefix([
        0x01, 0x10, 0x97, 0xe1, 0xa9, 0x49, 0xf1, 0x82, 0x8e, 0x72, 0xca, 0x97,
    ]);
    let somebody_else = GuidPrefix([0xee; 12]);
    let capture = read_capture("reliable-fastdds-pub");
    let datagram = frame(&capture, 32);

    // 받는 참가자가 누구든 INFO_DST 뒤에는 목적지가 Cyclone의 참가자다.
    for local in [cyclone, somebody_else] {
        let (header, submessages) = Message::parse(&datagram.payload).unwrap();
        let mut receiver = Receiver::new(&header, local);
        assert_eq!(receiver.dest_guid_prefix, local);
        for submessage in submessages {
            let submessage = submessage.unwrap();
            receiver.apply(&submessage);
            if let Submessage::Data(data) = &submessage {
                assert_eq!(receiver.dest_guid_prefix, cyclone);
                assert_eq!(receiver.is_for_local_participant(), local == cyclone);
                assert_eq!(
                    format!("{:?}", receiver.source_guid(data.writer_id)),
                    "010fa785e101e69400000000:00000102"
                );
                // Wireshark: Oct 28, 2026 15:19:38.683235218 UTC
                let timestamp = receiver.timestamp.unwrap();
                assert_eq!(timestamp.seconds, 1_793_200_778);
                assert_eq!(timestamp.subsec_nanos(), 683_235_218);
            }
        }
    }

    // Cyclone은 INFO_DST를 붙이지 않는다. 목적지는 처음 값, 곧 받은 참가자다.
    let capture = read_capture("reliable-cyclone-pub");
    let (header, submessages) = Message::parse(&frame(&capture, 50).payload).unwrap();
    let mut receiver = Receiver::new(&header, somebody_else);
    for submessage in submessages {
        receiver.apply(&submessage.unwrap());
    }
    assert!(receiver.is_for_local_participant());
}

#[test]
fn dispose_carries_a_key_and_status_info_in_inline_qos() {
    // dispose-on-exit 프레임 268: DATA([_D]).
    let capture = read_capture("dispose-on-exit");
    let message = Message::decode(&frame(&capture, 268).payload).unwrap();
    let data = first_data(&message);
    assert_eq!(data.writer_sn, SequenceNumber(101));
    let status_info = data.inline_qos.as_ref().unwrap().get(PID_STATUS_INFO);
    assert_eq!(status_info.unwrap().value, [0x00, 0x00, 0x00, 0x01]);
    let Some(SerializedPayload::Key(payload)) = data.payload else {
        panic!("K 플래그가 있어야 한다");
    };
    let (header, rest) = EncapsulationHeader::split(payload).unwrap();
    assert_eq!(header.representation, RepresentationId::CDR_LE);
    assert_eq!(header.padding(), 3);
    assert_eq!(rest.len(), 12);
}

#[test]
fn spdp_payload_is_a_parameter_list_with_vendor_specific_ids() {
    // reliable-cyclone-pub 프레임 1: Fast DDS의 SPDP 공지.
    let capture = read_capture("reliable-cyclone-pub");
    let message = Message::decode(&frame(&capture, 1).payload).unwrap();
    let data = first_data(&message);
    assert_eq!(data.writer_id, EntityId::SPDP_BUILTIN_PARTICIPANT_ANNOUNCER);
    assert_eq!(data.reader_id, EntityId::SPDP_BUILTIN_PARTICIPANT_DETECTOR);

    let payload = data.payload.unwrap().bytes();
    let (list, endianness) = ParameterList::from_payload(payload).unwrap();
    assert_eq!(endianness, Endianness::Little);
    let ids: Vec<u16> = list.parameters.iter().map(|p| p.id.0).collect();
    assert_eq!(
        ids,
        [
            0x0015, 0x0016, 0x8000, 0x000f, 0x0050, 0x8007, 0x0032, 0x0031, 0x0031, 0x0002, 0x0058,
            0x0062, 0x0059
        ]
    );
    // 벤더 전용 id는 건너뛰면 된다. must-understand 비트가 있는 것은 없다.
    let vendor_specific: Vec<u16> = list
        .parameters
        .iter()
        .filter(|p| p.id.is_vendor_specific())
        .map(|p| p.id.0)
        .collect();
    assert_eq!(vendor_specific, [0x8000, 0x8007]);
    assert!(list.parameters.iter().all(|p| !p.id.must_understand()));

    // 같은 id가 두 번 나온다. 값은 값의 첫 바이트부터 정렬을 다시 세어 읽는다.
    let locators: Vec<Locator> = list
        .get_all(PID_DEFAULT_UNICAST_LOCATOR)
        .map(|p| p.read(endianness).unwrap())
        .collect();
    assert_eq!(locators.len(), 2);
    assert_eq!(locators[0].kind, 0x13);
    assert_eq!(
        locators[1],
        Locator::udpv4(Ipv4Addr::new(172, 28, 0, 11), 7411)
    );
}

#[test]
fn only_fastdds_acknacks_with_base_zero_fail_the_validity_rules() {
    let mut invalid_acknacks = 0;
    for (name, _) in CAPTURES {
        for datagram in rtps_messages(name) {
            let message = Message::decode(&datagram.payload).unwrap();
            for submessage in &message.submessages {
                let at = format!("{name} 프레임 {}", datagram.frame);
                match submessage {
                    Submessage::Data(data) => assert!(data.is_valid(), "{at}"),
                    Submessage::Heartbeat(heartbeat) => assert!(heartbeat.is_valid(), "{at}"),
                    Submessage::Gap(gap) => assert!(gap.is_valid(), "{at}"),
                    Submessage::AckNack(acknack) if !acknack.is_valid() => {
                        // RTPS 2.5 Sec. 9.4.2.6은 bitmapBase >= 1을 요구한다.
                        assert_eq!(message.header.vendor_id, FASTDDS, "{at}");
                        assert_eq!(acknack.reader_sn_state.to_string(), "0/0", "{at}");
                        invalid_acknacks += 1;
                    }
                    _ => {}
                }
            }
        }
    }
    assert_eq!(invalid_acknacks, 11);
}

#[test]
fn submessages_this_crate_does_not_interpret_are_kept_as_unknown() {
    let mut unknown: BTreeMap<(VendorId, u8), usize> = BTreeMap::new();
    for (name, _) in CAPTURES {
        for datagram in rtps_messages(name) {
            let message = Message::decode(&datagram.payload).unwrap();
            for submessage in &message.submessages {
                if let Submessage::Unknown(Unknown { id, .. }) = submessage {
                    *unknown.entry((message.header.vendor_id, *id)).or_default() += 1;
                }
            }
        }
    }
    assert_eq!(
        unknown.into_iter().collect::<Vec<_>>(),
        [
            ((FASTDDS, 0x80), 1035), // Fast DDS의 벤더 전용 서브메시지
            ((CYCLONE, 0x13), 196),  // HEARTBEAT_FRAG (chapter15)
            ((CYCLONE, 0x16), 224),  // DATA_FRAG (chapter15)
        ]
    );
}

#[test]
fn truncated_and_corrupted_messages_never_panic() {
    for datagram in rtps_messages("reliable-cyclone-pub") {
        let bytes = &datagram.payload;
        // 모든 길이로 자른다. 헤더가 남아 있으면 오류 앞의 서브메시지는 읽힌다.
        for len in 0..bytes.len() {
            if let Ok((_, submessages)) = Message::parse(&bytes[..len]) {
                let results: Vec<_> = submessages.collect();
                assert!(results.iter().rev().skip(1).all(Result::is_ok));
            }
        }
        // 바이트 하나씩 뒤집는다.
        for i in 0..bytes.len() {
            let mut corrupted = bytes.clone();
            corrupted[i] ^= 0xff;
            let _ = Message::decode(&corrupted);
        }
    }
}
