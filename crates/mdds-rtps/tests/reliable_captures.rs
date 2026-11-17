//! 참고 캡처를 정답으로 reliable 상태 머신을 맞춰 본다 (chapter10 Lab 10-3).
//!
//! 한쪽 벤더가 보낸 서브메시지를 캡처 순서대로 mdds에 넣고, mdds가 보낼 것을 다른 벤더가
//! 실제로 보낸 것과 비교한다. 규격이 값을 정하는 것만 비교한다: reader의 ACKNACK
//! readerSNState (Sec. 8.4.12.2 T5), writer의 HEARTBEAT firstSN / lastSN (Sec. 8.3.8.6).
//! 시각은 비교하지 않는다. 응답 지연은 구현이 고르는 값이다.

mod common;

use core::time::Duration;

use common::{Datagram, ShapeType, read_capture};
use mdds_rtps::reliable::{
    HistoryCache, Ignored, ReaderConfig, ReaderDurability, ReaderProxyConfig, StatefulReader,
    StatefulWriter, WriterConfig, WriterHistory, WriterProxyConfig,
};
use mdds_rtps::{EntityId, Guid, GuidPrefix, Message, Receiver, SequenceNumber, Submessage};

/// 캡처의 사용자 writer / reader. 엔티티 ID는 captures/cyclone-fastdds/README.md.
struct Scenario {
    capture: &'static str,
    writer_id: EntityId,
    reader_id: EntityId,
}

const CYCLONE_PUB: Scenario = Scenario {
    capture: "reliable-cyclone-pub",
    writer_id: EntityId([0x00, 0x00, 0x02, 0x02]),
    reader_id: EntityId([0x00, 0x00, 0x01, 0x07]),
};

const FASTDDS_PUB: Scenario = Scenario {
    capture: "reliable-fastdds-pub",
    writer_id: EntityId([0x00, 0x00, 0x01, 0x02]),
    reader_id: EntityId([0x00, 0x00, 0x02, 0x07]),
};

/// 캡처의 RTPS 메시지를 프레임 순서대로 읽은 것.
fn messages(capture: &str) -> Vec<(usize, Vec<u8>)> {
    read_capture(capture)
        .into_iter()
        .filter(Datagram::is_rtps)
        .map(|d| (d.frame, d.payload))
        .collect()
}

/// 사용자 writer와 reader의 참가자 GuidPrefix. writer의 HEARTBEAT를 보낸 쪽과 그 writer에게
/// ACKNACK을 보낸 쪽이다.
fn participants(s: &Scenario, msgs: &[(usize, Vec<u8>)]) -> (GuidPrefix, GuidPrefix) {
    let mut writer = None;
    let mut reader = None;
    for (_, bytes) in msgs {
        let m = Message::decode(bytes).unwrap();
        for sub in &m.submessages {
            match sub {
                Submessage::Heartbeat(h) if h.writer_id == s.writer_id => {
                    writer = Some(m.header.guid_prefix)
                }
                Submessage::AckNack(a) if a.writer_id == s.writer_id => {
                    reader = Some(m.header.guid_prefix)
                }
                _ => {}
            }
        }
    }
    (writer.unwrap(), reader.unwrap())
}

/// 벤더 writer의 DATA / HEARTBEAT / GAP을 mdds reader에 넣고, mdds가 HEARTBEAT마다 보낼
/// ACKNACK과 벤더 reader가 실제로 보낸 ACKNACK을 나란히 모은다.
struct ReaderReplay {
    ours: Vec<String>,
    theirs: Vec<String>,
    delivered: Vec<(SequenceNumber, Vec<u8>)>,
}

fn replay_reader(s: &Scenario) -> ReaderReplay {
    let msgs = messages(s.capture);
    let (writer_prefix, reader_prefix) = participants(s, &msgs);
    let writer = Guid {
        prefix: writer_prefix,
        entity_id: s.writer_id,
    };
    let mut config = ReaderConfig::new(Guid {
        prefix: reader_prefix,
        entity_id: s.reader_id,
    });
    // 응답을 바로 만들게 한다. 비교하는 것은 내용이다.
    config.heartbeat_response_delay = Duration::ZERO;
    let mut reader = StatefulReader::new(config);
    reader.matched_writer_add(WriterProxyConfig {
        remote_writer_guid: writer,
        unicast_locator_list: Vec::new(),
        multicast_locator_list: Vec::new(),
    });

    let mut replay = ReaderReplay {
        ours: Vec::new(),
        theirs: Vec::new(),
        delivered: Vec::new(),
    };
    let mut seen_heartbeat = false;
    for (frame, bytes) in &msgs {
        let now = Duration::from_millis(*frame as u64);
        let m = Message::decode(bytes).unwrap();
        let mut rx = Receiver::new(&m.header, reader_prefix);
        for sub in &m.submessages {
            rx.apply(sub);
            if m.header.guid_prefix == reader_prefix {
                // 벤더 reader의 ACKNACK. 첫 HEARTBEAT 앞의 것은 매칭 직후의 ACKNACK이라 뺀다.
                if let Submessage::AckNack(a) = sub
                    && a.writer_id == s.writer_id
                    && seen_heartbeat
                {
                    replay.theirs.push(a.reader_sn_state.to_string());
                }
                continue;
            }
            let delivered = match sub {
                Submessage::Data(d) if d.writer_id == s.writer_id => reader.handle_data(&rx, d),
                Submessage::Gap(g) if g.writer_id == s.writer_id => reader.handle_gap(&rx, g),
                Submessage::Heartbeat(h) if h.writer_id == s.writer_id => {
                    seen_heartbeat = true;
                    reader.handle_heartbeat(now, &rx, h)
                }
                _ => continue,
            };
            let delivered = delivered.unwrap_or_else(|e| panic!("프레임 {frame}: {e:?}"));
            replay
                .delivered
                .extend(delivered.into_iter().map(|c| (c.sequence_number, c.data)));
        }
        for transmit in reader.poll(now) {
            for sub in transmit.submessages {
                if let Submessage::AckNack(a) = sub {
                    replay.ours.push(a.reader_sn_state.to_string());
                }
            }
        }
    }
    replay
}

#[test]
fn mdds_reader_acknowledges_cyclone_writer_like_fast_dds_does() {
    let replay = replay_reader(&CYCLONE_PUB);
    // HB 12-11 (48)에 12/0 (49), 그 뒤 DATA + HB마다 다음 번호.
    assert_eq!(replay.ours.first().map(String::as_str), Some("12/0"));
    assert_eq!(replay.ours.last().map(String::as_str), Some("101/0"));
    assert_eq!(replay.ours, replay.theirs);
    // seq 12-100 (89건)이 순서대로 한 번씩.
    let seqs: Vec<i64> = replay.delivered.iter().map(|(s, _)| s.0).collect();
    assert_eq!(seqs, (12..=100).collect::<Vec<_>>());
    // 첫 샘플은 chapter6 Lab 6-1에서 손으로 읽은 프레임 50의 값이다.
    let first: ShapeType = mdds_cdr::from_payload(&replay.delivered[0].1).unwrap();
    assert_eq!(
        (first.color.as_str(), first.x, first.y, first.shapesize),
        ("BLUE", 161, 156, 20)
    );
}

#[test]
fn mdds_reader_acknowledges_fast_dds_writer_like_cyclone_does() {
    let replay = replay_reader(&FASTDDS_PUB);
    // HB 2-1 (24)에 2/0 (25).
    assert_eq!(replay.ours.first().map(String::as_str), Some("2/0"));
    assert_eq!(replay.ours, replay.theirs);
    let seqs: Vec<i64> = replay.delivered.iter().map(|(s, _)| s.0).collect();
    assert_eq!(seqs, (2..=100).collect::<Vec<_>>());
}

/// Cyclone writer 자리에 mdds writer를 두고 같은 순서로 쓰고, Fast DDS reader의 ACKNACK을
/// 넣는다. mdds가 내는 HEARTBEAT의 firstSN / lastSN이 Cyclone의 것과 같아야 한다.
#[test]
fn mdds_writer_announces_the_same_ranges_as_cyclone() {
    let s = &CYCLONE_PUB;
    let msgs = messages(s.capture);
    let (writer_prefix, reader_prefix) = participants(s, &msgs);
    let reader = Guid {
        prefix: reader_prefix,
        entity_id: s.reader_id,
    };
    let mut writer = StatefulWriter::new(WriterConfig::new(Guid {
        prefix: writer_prefix,
        entity_id: s.writer_id,
    }));
    let mut cache = HistoryCache::new();

    // 매칭 전에 쓴 1-11. 매칭된 reader가 없으니 모두 확인된 것으로 보고 바로 지운다.
    for _ in 0..11 {
        let change = writer.new_change(Vec::new());
        cache.add_change(change);
    }
    reclaim(&writer, &mut cache);

    let mut ours = Vec::new();
    let mut theirs = Vec::new();
    let mut invalid = 0;
    for (frame, bytes) in &msgs {
        let now = Duration::from_millis(*frame as u64);
        let m = Message::decode(bytes).unwrap();
        let mut rx = Receiver::new(&m.header, writer_prefix);
        if m.header.guid_prefix == reader_prefix && *frame == 47 {
            // 47: Fast DDS의 DATA(r). 여기서 Cyclone이 reader를 안다 (SEDP는 chapter11).
            writer.matched_reader_add(ReaderProxyConfig {
                remote_reader_guid: reader,
                unicast_locator_list: Vec::new(),
                multicast_locator_list: Vec::new(),
                durability: ReaderDurability::Volatile,
            });
        }
        for sub in &m.submessages {
            rx.apply(sub);
            match sub {
                Submessage::AckNack(a) if a.writer_id == s.writer_id => {
                    match writer.handle_acknack(now, &rx, a) {
                        Ok(()) => {}
                        // 33, 36, 40, 46: bitmapBase 0
                        Err(Ignored::Invalid) => invalid += 1,
                        Err(e) => panic!("프레임 {frame}: {e:?}"),
                    }
                    reclaim(&writer, &mut cache);
                }
                Submessage::Data(d) if d.writer_id == s.writer_id => {
                    let payload = d.payload.unwrap().bytes().to_vec();
                    let change = writer.new_change(payload);
                    assert_eq!(change.sequence_number, d.writer_sn, "프레임 {frame}");
                    cache.add_change(change);
                }
                Submessage::Heartbeat(h) if h.writer_id == s.writer_id => {
                    theirs.push(format!("{}-{}", h.first_sn.0, h.last_sn.0));
                }
                _ => {}
            }
        }
        for transmit in writer.poll(now, &cache) {
            assert_eq!(transmit.to, reader);
            for sub in transmit.submessages {
                if let Submessage::Heartbeat(h) = sub {
                    ours.push(format!("{}-{}", h.first_sn.0, h.last_sn.0));
                }
            }
        }
    }
    assert_eq!(invalid, 4);
    assert_eq!(ours.first().map(String::as_str), Some("12-11"));
    assert_eq!(ours.len(), 90);
    assert_eq!(ours, theirs);
}

/// 모든 reader가 확인한 change를 지운다.
fn reclaim(writer: &StatefulWriter, cache: &mut HistoryCache) {
    while let Some(seq) = cache.seq_num_min() {
        if !writer.is_acked_by_all(seq) {
            break;
        }
        cache.remove_change(seq);
    }
}
