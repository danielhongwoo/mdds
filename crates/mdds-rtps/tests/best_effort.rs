//! 벤더가 보낸 best-effort 사용자 DATA를 BestEffortReader에 그대로 넣어 본다 (chapter8 Lab 8-4).
//!
//! I/O-free core라서 소켓 없이 캡처의 데이터그램을 차례로 넣으면 된다. 순서를 바꾸거나
//! 같은 데이터그램을 두 번 넣는 것도 코드 한 줄이고, 결과는 매번 같다.

mod common;

use std::net::Ipv4Addr;

use common::{Datagram, ShapeType, read_capture, read_mdds_capture};
use mdds_cdr::from_payload;
use mdds_rtps::{
    BestEffortReader, DataOutcome, EntityId, Guid, GuidPrefix, MDDS_VENDOR_ID, Message,
};

const CYCLONE: Ipv4Addr = Ipv4Addr::new(172, 28, 0, 10);
const FASTDDS: Ipv4Addr = Ipv4Addr::new(172, 28, 0, 11);

/// 캡처에서 `dst:port`로 들어온 RTPS 데이터그램. 구독자의 소켓 하나가 받은 것과 같다.
fn received_at(name: &str, dst: Ipv4Addr, port: u16) -> Vec<Datagram> {
    read_capture(name)
        .into_iter()
        .filter(|d| d.is_rtps() && d.dst == dst && d.dst_port == port)
        .collect()
}

/// `src`가 보낸 첫 RTPS 메시지의 GuidPrefix. 그 참가자의 prefix다.
fn prefix_of(name: &str, src: Ipv4Addr) -> GuidPrefix {
    let datagram = read_capture(name)
        .into_iter()
        .find(|d| d.is_rtps() && d.src == src)
        .unwrap();
    Message::decode(&datagram.payload)
        .unwrap()
        .header
        .guid_prefix
}

fn feed(reader: &mut BestEffortReader, datagrams: &[Datagram]) -> Vec<DataOutcome> {
    datagrams
        .iter()
        .flat_map(|d| reader.receive(&d.payload).unwrap())
        .collect()
}

fn count(outcomes: &[DataOutcome], outcome: DataOutcome) -> usize {
    outcomes.iter().filter(|o| **o == outcome).count()
}

/// Cyclone 발행, Fast DDS 구독. 사용자 DATA는 Fast DDS의 사용자 유니캐스트 포트 7411로 온다.
#[test]
fn cyclone_user_data_on_port_7411_is_all_accepted_in_order() {
    let name = "best-effort-cyclone-pub";
    let datagrams = received_at(name, FASTDDS, 7411);
    assert_eq!(datagrams.len(), 98);

    // Fast DDS 사용자 reader 자리에 mdds reader를 둔다. Cyclone의 DATA는 readerId가
    // ENTITYID_UNKNOWN이고 INFO_DST가 없으므로 entityId는 무엇이어도 받는다.
    let mut reader = BestEffortReader::new(Guid {
        prefix: prefix_of(name, FASTDDS),
        entity_id: EntityId([0, 0, 1, 0x07]),
    });
    let outcomes = feed(&mut reader, &datagrams);
    assert_eq!(outcomes.len(), 98);
    assert_eq!(count(&outcomes, DataOutcome::Accepted { lost: 0 }), 98);

    let changes: Vec<_> = reader.reader_cache_mut().drain().collect();
    let seqs: Vec<i64> = changes.iter().map(|c| c.sequence_number.0).collect();
    assert_eq!(seqs, (3..=100).collect::<Vec<_>>());
    assert!(
        changes
            .iter()
            .all(|c| c.writer_guid.entity_id == EntityId([0, 0, 2, 0x02]))
    );
    // 프레임 35 (seq 3): BLUE 135 134 20.
    let first: ShapeType = from_payload(&changes[0].data_value).unwrap();
    assert_eq!(
        first,
        ShapeType {
            color: "BLUE".into(),
            x: 135,
            y: 134,
            shapesize: 20,
            additional_payload_size: vec![],
        }
    );
}

/// 같은 데이터그램을 두 번, 이웃끼리 순서를 바꿔 넣는다. UDP에서 일어날 수 있는 중복과 재정렬이다.
#[test]
fn duplicated_and_reordered_datagrams_are_dropped() {
    let name = "best-effort-cyclone-pub";
    let mut datagrams = received_at(name, FASTDDS, 7411);
    // seq 3, 4, 5, ...를 4, 3, 6, 5, ...로 (98개라 짝이 맞는다).
    for pair in datagrams.chunks_mut(2) {
        pair.swap(0, 1);
    }
    let doubled: Vec<Datagram> = datagrams
        .iter()
        .flat_map(|d| [d.clone(), d.clone()])
        .collect();

    let mut reader = BestEffortReader::new(Guid {
        prefix: prefix_of(name, FASTDDS),
        entity_id: EntityId([0, 0, 1, 0x07]),
    });
    let outcomes = feed(&mut reader, &doubled);
    assert_eq!(outcomes.len(), 196);
    // 짝의 첫째 (4, 6, ...)만 받는다. 첫 4는 처음 받는 것이라 lost 0, 그 뒤는 하나씩 건너뛴다.
    assert_eq!(count(&outcomes, DataOutcome::Accepted { lost: 0 }), 1);
    assert_eq!(count(&outcomes, DataOutcome::Accepted { lost: 1 }), 48);
    // 나머지 (같은 것의 두 번째, 짝의 둘째와 그 두 번째)는 버린다.
    assert_eq!(count(&outcomes, DataOutcome::Old), 147);
    let seqs: Vec<i64> = reader
        .reader_cache()
        .changes()
        .map(|c| c.sequence_number.0)
        .collect();
    assert_eq!(seqs, (4..=100).step_by(2).collect::<Vec<_>>());
}

/// Fast DDS 발행, Cyclone 구독. Fast DDS는 사용자 DATA 앞에 INFO_DST를 붙이고 readerId에
/// Cyclone reader의 entityId (0x00000207)를 적는다.
#[test]
fn fastdds_user_data_is_addressed_to_one_reader() {
    let name = "best-effort-fastdds-pub";
    let cyclone_prefix = prefix_of(name, CYCLONE);
    let user_data: Vec<Datagram> = received_at(name, CYCLONE, 52099)
        .into_iter()
        .filter(|d| {
            Message::decode(&d.payload)
                .unwrap()
                .submessages
                .iter()
                .any(|s| matches!(s, mdds_rtps::Submessage::Data(data) if data.writer_id == EntityId([0, 0, 1, 0x02])))
        })
        .collect();
    assert_eq!(user_data.len(), 99);

    let as_cyclone_reader = |entity_id| {
        let mut reader = BestEffortReader::new(Guid {
            prefix: cyclone_prefix,
            entity_id,
        });
        feed(&mut reader, &user_data)
    };
    let to_0207 = as_cyclone_reader(EntityId([0, 0, 2, 0x07]));
    assert_eq!(count(&to_0207, DataOutcome::Accepted { lost: 0 }), 99);
    let to_0107 = as_cyclone_reader(EntityId([0, 0, 1, 0x07]));
    assert_eq!(count(&to_0107, DataOutcome::NotForThisReader), 99);

    // 다른 참가자라면 INFO_DST에서 걸러진다.
    let mut elsewhere = BestEffortReader::new(Guid {
        prefix: GuidPrefix([0; 12]),
        entity_id: EntityId([0, 0, 2, 0x07]),
    });
    let outcomes = feed(&mut elsewhere, &user_data);
    assert_eq!(count(&outcomes, DataOutcome::NotForThisReader), 99);
}

/// Cyclone은 디스커버리와 사용자 데이터를 같은 포트로 받는다. 그 포트의 데이터그램을 모두
/// 넣어도 이 reader는 사용자 writer의 DATA만 받는다. 디스커버리 DATA는 readerId에 내장
/// reader의 entityId를 적어 오기 때문이다.
#[test]
fn discovery_data_on_the_same_port_is_addressed_to_builtin_readers() {
    let name = "best-effort-fastdds-pub";
    let datagrams = received_at(name, CYCLONE, 52099);
    let mut reader = BestEffortReader::new(Guid {
        prefix: prefix_of(name, CYCLONE),
        entity_id: EntityId([0, 0, 2, 0x07]),
    });
    let outcomes = feed(&mut reader, &datagrams);
    // 데이터그램 121개 가운데 DATA는 111개: 사용자 99, 디스커버리 12.
    assert_eq!(datagrams.len(), 121);
    assert_eq!(outcomes.len(), 111);
    assert_eq!(count(&outcomes, DataOutcome::NotForThisReader), 12);
    assert!(
        reader
            .reader_cache()
            .changes()
            .all(|c| c.writer_guid.entity_id == EntityId([0, 0, 1, 0x02]))
    );
    assert_eq!(count(&outcomes, DataOutcome::Accepted { lost: 0 }), 99);
}

/// mdds끼리 주고받은 캡처 (captures/mdds-mdds, Lab 8-3). mdds가 보낸 메시지는 chapter7의
/// 디코더로 읽히고 다시 쓰면 같은 바이트이며, 다른 mdds reader가 모두 받는다.
#[test]
fn mdds_to_mdds_captures_decode_and_are_received() {
    for (name, port) in [("unicast", 7411), ("multicast", 7401)] {
        let datagrams: Vec<Datagram> = read_mdds_capture(name)
            .into_iter()
            .filter(|d| d.is_rtps())
            .collect();
        assert_eq!(datagrams.len(), 10, "{name}");
        for d in &datagrams {
            assert_eq!(d.dst_port, port, "{name}");
            let message = Message::decode(&d.payload).unwrap();
            assert_eq!(message.header.vendor_id, MDDS_VENDOR_ID);
            assert_eq!(message.header.guid_prefix.0[..2], MDDS_VENDOR_ID.0);
            assert_eq!(message.encode().unwrap(), d.payload);
        }
        let mut reader = BestEffortReader::new(Guid {
            prefix: GuidPrefix([0x02, 0x48, 172, 28, 0, 20, 0, 0, 0, 1, 0, 0]),
            entity_id: EntityId([0, 0, 1, 0x07]),
        });
        let outcomes = feed(&mut reader, &datagrams);
        assert_eq!(count(&outcomes, DataOutcome::Accepted { lost: 0 }), 10);
        let changes: Vec<_> = reader.reader_cache_mut().drain().collect();
        let seqs: Vec<i64> = changes.iter().map(|c| c.sequence_number.0).collect();
        assert_eq!(seqs, (1..=10).collect::<Vec<_>>());
        let first: ShapeType = from_payload(&changes[0].data_value).unwrap();
        assert_eq!((first.color.as_str(), first.x, first.y), ("BLUE", 0, 0));
    }
}
