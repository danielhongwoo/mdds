//! Lab 7-1에서 손으로 읽은 메시지 셋을 코드로 읽는다 (chapter7 Lab 7-2).
//!
//! 바이트는 본문의 hex 덤프를 그대로 옮긴 것이다. 테스트는 Lab 7-2의 단계 순서대로 놓았다.
//! 각 테스트의 기대값은 Lab 7-1에서 손으로 읽은 값이다. pcap 파일을 직접 읽는 테스트는
//! `captures.rs`에 있다 (Lab 7-3).

use mdds_cdr::Endianness;
use mdds_rtps::{
    EntityId, GuidPrefix, Message, ParameterId, ParameterList, ProtocolVersion, Receiver,
    SequenceNumber, SerializedPayload, Submessage, VendorId,
};

/// reliable-cyclone-pub 프레임 50: INFO_TS, DATA, HEARTBEAT. 120바이트.
const FRAME_50: &str = "
    52 54 50 53 02 05 01 10 01 10 04 b1 5a 02 62 c5
    e7 7c 01 6f 09 01 08 00 60 f0 e1 6a b8 f5 12 16
    15 05 34 00 00 00 10 00 00 00 00 00 00 00 02 02
    00 00 00 00 0c 00 00 00 00 01 00 00 05 00 00 00
    42 4c 55 45 00 00 00 00 a1 00 00 00 9c 00 00 00
    14 00 00 00 00 00 00 00 07 01 1c 00 00 00 00 00
    00 00 02 02 00 00 00 00 0c 00 00 00 00 00 00 00
    0c 00 00 00 02 00 00 00
";

/// reliable-cyclone-pub 프레임 44: INFO_DST, ACKNACK. 68바이트.
const FRAME_44: &str = "
    52 54 50 53 02 05 01 10 01 10 04 b1 5a 02 62 c5
    e7 7c 01 6f 0e 01 0c 00 01 0f a7 85 2b 01 33 2b
    00 00 00 00 06 03 1c 00 00 00 04 c7 00 00 04 c2
    00 00 00 00 01 00 00 00 01 00 00 00 00 00 00 80
    01 00 00 00
";

/// reliable-fastdds-pub 프레임 32: INFO_DST, INFO_TS, DATA, 벤더 전용 0x80. 188바이트.
const FRAME_32: &str = "
    52 54 50 53 02 02 01 0f 01 0f a7 85 e1 01 e6 94
    00 00 00 00 0e 01 0c 00 01 10 97 e1 a9 49 f1 82
    8e 72 ca 97 09 01 08 00 8a 12 e2 6a d5 80 e8 ae
    15 07 4c 00 00 00 10 00 00 00 02 07 00 00 01 02
    00 00 00 00 02 00 00 00 70 00 10 00 ca c2 17 c3
    18 36 3f 8e f1 16 0e ee de f9 e8 86 01 00 00 00
    00 01 00 00 05 00 00 00 42 4c 55 45 00 00 00 00
    c2 00 00 00 42 00 00 00 14 00 00 00 00 00 00 00
    80 01 38 00 01 00 00 00 6d be 00 00 00 00 00 00
    00 00 00 00 00 00 00 00 ac 1c 00 0a 8a 12 e2 6a
    e9 4e ea ae 0d 00 00 00 00 00 00 00 80 0a 00 00
    00 00 00 00 00 00 00 00 00 00 00 00
";

/// 프레임 50과 44를 보낸 Cyclone 참가자 (reliable-cyclone-pub).
const CYCLONE_A: GuidPrefix = GuidPrefix([
    0x01, 0x10, 0x04, 0xb1, 0x5a, 0x02, 0x62, 0xc5, 0xe7, 0x7c, 0x01, 0x6f,
]);
/// 프레임 44를 받는 Fast DDS 참가자 (reliable-cyclone-pub).
const FASTDDS_A: GuidPrefix = GuidPrefix([
    0x01, 0x0f, 0xa7, 0x85, 0x2b, 0x01, 0x33, 0x2b, 0x00, 0x00, 0x00, 0x00,
]);
/// 프레임 32를 보낸 Fast DDS 참가자 (reliable-fastdds-pub).
const FASTDDS_B: GuidPrefix = GuidPrefix([
    0x01, 0x0f, 0xa7, 0x85, 0xe1, 0x01, 0xe6, 0x94, 0x00, 0x00, 0x00, 0x00,
]);
/// 프레임 32를 받는 Cyclone 참가자 (reliable-fastdds-pub).
const CYCLONE_B: GuidPrefix = GuidPrefix([
    0x01, 0x10, 0x97, 0xe1, 0xa9, 0x49, 0xf1, 0x82, 0x8e, 0x72, 0xca, 0x97,
]);

/// hex 문자열 (공백 무시)을 바이트로. chapter6의 테스트에서 쓴 것과 같다.
fn hex(s: &str) -> Vec<u8> {
    let digits: Vec<u8> = s.bytes().filter(|b| !b.is_ascii_whitespace()).collect();
    assert!(digits.len().is_multiple_of(2), "hex 자릿수가 홀수다");
    digits
        .chunks(2)
        .map(|pair| u8::from_str_radix(core::str::from_utf8(pair).unwrap(), 16).unwrap())
        .collect()
}

/// 메시지의 서브메시지마다 (id, 내용의 길이).
fn layout(message: &Message<'_>) -> Vec<(u8, usize)> {
    message
        .submessages
        .iter()
        .map(|submessage| (submessage.id(), submessage.encode_body().unwrap().len()))
        .collect()
}

// 2단계: 길이만으로 나누기. 서브메시지의 내용을 해석하지 않아도 통과한다.
#[test]
fn frames_split_by_length_and_encode_to_the_same_bytes() {
    let bytes = hex(FRAME_50);
    assert_eq!(bytes.len(), 120);
    let message = Message::decode(&bytes).unwrap();
    assert_eq!(message.header.version, ProtocolVersion::V2_5);
    assert_eq!(message.header.vendor_id, VendorId([0x01, 0x10]));
    assert_eq!(message.header.guid_prefix, CYCLONE_A);
    assert_eq!(layout(&message), [(0x09, 8), (0x15, 52), (0x07, 28)]);
    assert_eq!(message.encode().unwrap(), bytes);

    let bytes = hex(FRAME_44);
    assert_eq!(bytes.len(), 68);
    let message = Message::decode(&bytes).unwrap();
    assert_eq!(layout(&message), [(0x0e, 12), (0x06, 28)]);
    assert_eq!(message.encode().unwrap(), bytes);

    let bytes = hex(FRAME_32);
    assert_eq!(bytes.len(), 188);
    let message = Message::decode(&bytes).unwrap();
    assert_eq!(
        message.header.version,
        ProtocolVersion { major: 2, minor: 2 }
    );
    assert_eq!(message.header.vendor_id, VendorId([0x01, 0x0f]));
    assert_eq!(
        layout(&message),
        [(0x0e, 12), (0x09, 8), (0x15, 76), (0x80, 56)]
    );
    assert_eq!(message.encode().unwrap(), bytes);
}

// 4단계: 고정 필드만 있는 서브메시지.
#[test]
fn frame_50_carries_a_timestamp_and_heartbeat_12_12() {
    let bytes = hex(FRAME_50);
    let message = Message::decode(&bytes).unwrap();

    let Submessage::InfoTimestamp(info_ts) = &message.submessages[0] else {
        panic!("첫 서브메시지는 INFO_TS다");
    };
    // 0x6ae1f060초. Wireshark는 이 시각을 12:53:52.086226804 UTC로 보여 준다.
    let timestamp = info_ts.timestamp.unwrap();
    assert_eq!(timestamp.seconds, 0x6ae1_f060);
    assert_eq!(timestamp.subsec_nanos(), 86_226_804);

    let Submessage::Heartbeat(heartbeat) = &message.submessages[2] else {
        panic!("셋째 서브메시지는 HEARTBEAT다");
    };
    assert_eq!(heartbeat.endianness, Endianness::Little);
    assert!(!heartbeat.final_flag);
    assert_eq!(heartbeat.reader_id, EntityId::UNKNOWN);
    assert_eq!(heartbeat.writer_id, EntityId([0x00, 0x00, 0x02, 0x02]));
    assert_eq!(heartbeat.first_sn, SequenceNumber(12));
    assert_eq!(heartbeat.last_sn, SequenceNumber(12));
    assert_eq!(heartbeat.count, 2);
}

#[test]
fn frame_44_acknack_asks_for_sequence_number_1() {
    let bytes = hex(FRAME_44);
    let message = Message::decode(&bytes).unwrap();

    let Submessage::InfoDestination(info_dst) = &message.submessages[0] else {
        panic!("첫 서브메시지는 INFO_DST다");
    };
    assert_eq!(info_dst.guid_prefix, FASTDDS_A);

    let Submessage::AckNack(acknack) = &message.submessages[1] else {
        panic!("둘째 서브메시지는 ACKNACK이다");
    };
    assert!(acknack.final_flag); // 플래그 0x03 = E + F
    assert_eq!(
        acknack.reader_id,
        EntityId::SEDP_BUILTIN_SUBSCRIPTIONS_DETECTOR
    );
    assert_eq!(
        acknack.writer_id,
        EntityId::SEDP_BUILTIN_SUBSCRIPTIONS_ANNOUNCER
    );
    // 워드 `00 00 00 80`은 리틀 엔디안으로 0x80000000이고 최상위 비트가 bitmapBase (1번)다.
    assert_eq!(acknack.reader_sn_state.to_string(), "1/1:1");
    assert!(acknack.reader_sn_state.contains(SequenceNumber(1)));
    assert_eq!(acknack.count, 1);
}

// 5단계: ParameterList. 프레임 32의 DATA 안에 든 24바이트 (위치 0x48 ~ 0x5f)다.
#[test]
fn frame_32_inline_qos_is_one_parameter_and_a_sentinel() {
    let bytes = hex(FRAME_32);
    let (list, consumed) = ParameterList::decode(&bytes[0x48..], Endianness::Little).unwrap();
    assert_eq!(consumed, 24);
    assert_eq!(list.parameters.len(), 1);
    assert_eq!(list.parameters[0].id, ParameterId(0x0070));
    assert_eq!(list.parameters[0].value, &bytes[0x4c..0x5c]);
}

// 6단계: DATA.
#[test]
fn frames_50_and_32_carry_the_same_kind_of_sample() {
    let bytes = hex(FRAME_50);
    let message = Message::decode(&bytes).unwrap();
    let Submessage::Data(data) = &message.submessages[1] else {
        panic!("둘째 서브메시지는 DATA다");
    };
    assert_eq!(data.reader_id, EntityId::UNKNOWN);
    assert_eq!(data.writer_id, EntityId([0x00, 0x00, 0x02, 0x02]));
    assert_eq!(data.writer_sn, SequenceNumber(12));
    assert_eq!(data.inline_qos, None);
    // 페이로드는 0x38부터 끝 (0x58)까지 32바이트: 캡슐화 헤더 `00 01 00 00`과 데이터 28바이트.
    assert_eq!(
        data.payload,
        Some(SerializedPayload::Data(&bytes[0x38..0x58]))
    );

    let bytes = hex(FRAME_32);
    let message = Message::decode(&bytes).unwrap();
    let Submessage::Data(data) = &message.submessages[2] else {
        panic!("셋째 서브메시지는 DATA다");
    };
    assert_eq!(data.reader_id, EntityId([0x00, 0x00, 0x02, 0x07]));
    assert_eq!(data.writer_id, EntityId([0x00, 0x00, 0x01, 0x02]));
    assert_eq!(data.writer_sn, SequenceNumber(2));
    // 플래그 0x07 = E + Q + D. inline QoS 24바이트 뒤가 페이로드다.
    let inline_qos = data.inline_qos.as_ref().unwrap();
    assert_eq!(inline_qos.get(ParameterId(0x0070)).unwrap().value.len(), 16);
    assert_eq!(
        data.payload,
        Some(SerializedPayload::Data(&bytes[0x60..0x80]))
    );
}

// 7단계: Receiver. entityId 4바이트에 guidPrefix 12바이트를 붙인다.
#[test]
fn receiver_gives_each_entity_id_its_guid_prefix() {
    // 프레임 44: ACKNACK은 reader가 보낸다. reader는 보낸 쪽, writer는 받는 쪽 참가자에 있다.
    let bytes = hex(FRAME_44);
    let (header, submessages) = Message::parse(&bytes).unwrap();
    let mut receiver = Receiver::new(&header, FASTDDS_A);
    for submessage in submessages {
        let submessage = submessage.unwrap();
        receiver.apply(&submessage);
        if let Submessage::AckNack(acknack) = &submessage {
            assert_eq!(
                format!("{:?}", receiver.source_guid(acknack.reader_id)),
                "011004b15a0262c5e77c016f:000004c7"
            );
            assert_eq!(
                format!("{:?}", receiver.dest_guid(acknack.writer_id)),
                "010fa7852b01332b00000000:000004c2"
            );
            assert!(receiver.is_for_local_participant());
        }
    }

    // 프레임 32: 받는 참가자가 누구든 INFO_DST 뒤에는 목적지가 CYCLONE_B다.
    let somebody_else = GuidPrefix([0xee; 12]);
    let bytes = hex(FRAME_32);
    for local in [CYCLONE_B, somebody_else] {
        let (header, submessages) = Message::parse(&bytes).unwrap();
        let mut receiver = Receiver::new(&header, local);
        assert_eq!(receiver.dest_guid_prefix, local);
        for submessage in submessages {
            let submessage = submessage.unwrap();
            receiver.apply(&submessage);
            if let Submessage::Data(data) = &submessage {
                assert_eq!(receiver.source_guid(data.writer_id).prefix, FASTDDS_B);
                assert_eq!(receiver.dest_guid(data.reader_id).prefix, CYCLONE_B);
                assert_eq!(receiver.is_for_local_participant(), local == CYCLONE_B);
                // Wireshark: Oct 28, 2026 15:19:38.683235218 UTC
                let timestamp = receiver.timestamp.unwrap();
                assert_eq!(timestamp.seconds, 1_793_200_778);
                assert_eq!(timestamp.subsec_nanos(), 683_235_218);
            }
        }
    }

    // 프레임 50에는 INFO_DST가 없다. 목적지는 처음 값, 곧 메시지를 받은 참가자다.
    let bytes = hex(FRAME_50);
    let (header, submessages) = Message::parse(&bytes).unwrap();
    let mut receiver = Receiver::new(&header, somebody_else);
    for submessage in submessages {
        receiver.apply(&submessage.unwrap());
    }
    assert!(receiver.is_for_local_participant());
    assert_eq!(receiver.source_guid_prefix, CYCLONE_A);
}
