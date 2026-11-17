//! reliable writer와 reader를 손실, 중복, 재정렬이 있는 가짜 네트워크로 잇고, 모든 change가
//! 순서대로 한 번씩 전달되는지 본다 (chapter10 Lab 10-2).
//!
//! 시각은 시험이 정한다. 메시지는 실제로 바이트로 쓰고 다시 읽는다 (chapter7의 `Message`).
//! 난수는 시드를 정한 xorshift라 실패한 시드를 그대로 다시 돌릴 수 있다.

use core::time::Duration;
use std::collections::BTreeMap;

use mdds_rtps::reliable::{
    HistoryCache, Ignored, ReaderConfig, ReaderDurability, ReaderProxyConfig, StatefulReader,
    StatefulWriter, Transmit, WriterConfig, WriterProxyConfig,
};
use mdds_rtps::{
    EntityId, Guid, GuidPrefix, Header, Message, ProtocolVersion, Receiver, Submessage, VendorId,
};

const WRITER: Guid = Guid {
    prefix: GuidPrefix([1; 12]),
    entity_id: EntityId([0, 0, 1, 0x02]),
};
const READER: Guid = Guid {
    prefix: GuidPrefix([2; 12]),
    entity_id: EntityId([0, 0, 1, 0x07]),
};

/// 시드를 정한 xorshift64*. 시험 안에서만 쓰는 난수다.
struct Rng(u64);

impl Rng {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 >> 12;
        self.0 ^= self.0 << 25;
        self.0 ^= self.0 >> 27;
        self.0.wrapping_mul(0x2545_f491_4f6c_dd1d)
    }

    /// `p` (0.0 ~ 1.0)의 확률로 참.
    fn chance(&mut self, p: f64) -> bool {
        (self.next() >> 11) as f64 / (1u64 << 53) as f64 <= p
    }

    fn below(&mut self, n: u64) -> u64 {
        self.next() % n
    }
}

/// 네트워크의 성질. 메시지마다 독립적으로 적용한다.
#[derive(Debug, Clone, Copy)]
struct Network {
    loss: f64,
    duplicate: f64,
    /// 0 ~ 이 값 사이의 지연. 지연이 서로 달라 순서가 바뀐다.
    max_delay: Duration,
}

/// 보낸 쪽에서 받는 쪽으로 가는 중인 메시지. key는 (도착 시각, 보낸 순서).
type InFlight = BTreeMap<(Duration, u64), (Guid, Vec<u8>)>;

fn header(prefix: GuidPrefix) -> Header {
    Header {
        version: ProtocolVersion::V2_5,
        vendor_id: VendorId([0x01, 0x10]),
        guid_prefix: prefix,
    }
}

struct Sim {
    rng: Rng,
    net: Network,
    in_flight: InFlight,
    sent: u64,
}

impl Sim {
    fn send(&mut self, now: Duration, from: GuidPrefix, transmits: Vec<Transmit<'_>>) {
        for transmit in transmits {
            let bytes = transmit.to_message(header(from)).encode().unwrap();
            let copies = if self.rng.chance(self.net.loss) {
                0
            } else if self.rng.chance(self.net.duplicate) {
                2
            } else {
                1
            };
            for _ in 0..copies {
                let max = self.net.max_delay.as_micros() as u64 + 1;
                let delay = Duration::from_micros(self.rng.below(max));
                self.sent += 1;
                self.in_flight
                    .insert((now + delay, self.sent), (transmit.to, bytes.clone()));
            }
        }
    }
}

/// 한 번의 시험 결과: reader가 전달한 번호와 걸린 (시험 속) 시간.
struct Outcome {
    delivered: Vec<i64>,
    elapsed: Duration,
}

fn run(seed: u64, net: Network, samples: i64, wc: WriterConfig, rc: ReaderConfig) -> Outcome {
    let mut sim = Sim {
        rng: Rng(seed.wrapping_mul(0x9e37_79b9_7f4a_7c15) | 1),
        net,
        in_flight: InFlight::new(),
        sent: 0,
    };
    let mut writer = StatefulWriter::new(wc);
    let mut cache = HistoryCache::new();
    let mut reader = StatefulReader::new(rc);
    writer.matched_reader_add(ReaderProxyConfig {
        remote_reader_guid: READER,
        unicast_locator_list: Vec::new(),
        multicast_locator_list: Vec::new(),
        durability: ReaderDurability::Volatile,
    });
    reader.matched_writer_add(WriterProxyConfig {
        remote_writer_guid: WRITER,
        unicast_locator_list: Vec::new(),
        multicast_locator_list: Vec::new(),
    });

    let write_period = Duration::from_millis(10);
    let limit = Duration::from_secs(600);
    let mut now = Duration::ZERO;
    let mut written = 0;
    let mut delivered = Vec::new();

    while delivered.len() < samples as usize && now < limit {
        // 1. 이 시각에 쓸 change
        if written < samples && now >= write_period * written as u32 {
            written += 1;
            let change = writer.new_change(written.to_le_bytes().to_vec());
            cache.add_change(change);
        }
        // 2. 이 시각까지 도착한 메시지
        while let Some(entry) = sim.in_flight.first_entry() {
            if entry.key().0 > now {
                break;
            }
            let (to, bytes) = entry.remove();
            let message = Message::decode(&bytes).unwrap();
            let mut receiver = Receiver::new(&message.header, to.prefix);
            for submessage in &message.submessages {
                receiver.apply(submessage);
                let result = match submessage {
                    Submessage::AckNack(a) => writer.handle_acknack(now, &receiver, a),
                    Submessage::Data(d) => reader.handle_data(&receiver, d).map(|changes| {
                        delivered.extend(changes.iter().map(|c| {
                            assert_eq!(c.data, c.sequence_number.0.to_le_bytes());
                            c.sequence_number.0
                        }))
                    }),
                    Submessage::Heartbeat(h) => {
                        reader.handle_heartbeat(now, &receiver, h).map(|changes| {
                            delivered.extend(changes.iter().map(|c| c.sequence_number.0))
                        })
                    }
                    Submessage::Gap(g) => reader.handle_gap(&receiver, g).map(|changes| {
                        delivered.extend(changes.iter().map(|c| c.sequence_number.0))
                    }),
                    _ => Ok(()),
                };
                // 이 시험의 메시지는 모두 유효하다. 중복과 지난 Count만 무시된다.
                if let Err(ignored) = result {
                    assert!(
                        matches!(ignored, Ignored::Duplicate | Ignored::OldCount),
                        "seed {seed}: {ignored:?}"
                    );
                }
            }
        }
        // 3. 타이머
        let out = writer.poll(now, &cache);
        sim.send(now, WRITER.prefix, out);
        let out = reader.poll(now);
        // mdds reader의 ACKNACK은 늘 유효하다 (bitmapBase >= 1). 0/0을 고쳐 받는 것은
        // Cyclone이 정한 벤더에게만 하므로 mdds가 보내면 안 된다.
        for submessage in out.iter().flat_map(|t| t.submessages.iter()) {
            if let Submessage::AckNack(a) = submessage {
                assert!(
                    a.is_valid() && a.reader_sn_state.base().0 >= 1,
                    "seed {seed}"
                );
            }
        }
        sim.send(now, READER.prefix, out);
        // 4. 모두가 확인한 change는 HistoryCache에서 지운다 (KEEP_ALL과 같은 동작).
        while let Some(seq) = cache_min(&cache) {
            if !writer.is_acked_by_all(seq) {
                break;
            }
            cache.remove_change(seq);
        }
        // 5. 다음 시각: 쓰기, 도착, 두 타이머 가운데 가장 이른 것.
        let mut next = limit;
        if written < samples {
            next = next.min(write_period * written as u32);
        }
        if let Some(((at, _), _)) = sim.in_flight.first_key_value() {
            next = next.min(*at);
        }
        for deadline in [writer.next_deadline(), reader.next_deadline()]
            .into_iter()
            .flatten()
        {
            next = next.min(deadline);
        }
        // 이미 지난 시각 (Duration::ZERO 포함)이면 지금 다시 처리한다.
        now = next.max(now);
    }
    Outcome {
        delivered,
        elapsed: now,
    }
}

fn cache_min(cache: &HistoryCache) -> Option<mdds_rtps::SequenceNumber> {
    use mdds_rtps::reliable::WriterHistory;
    cache.seq_num_min()
}

fn fast_config() -> (WriterConfig, ReaderConfig) {
    let mut wc = WriterConfig::new(WRITER);
    wc.heartbeat_period = Duration::from_millis(100);
    wc.nack_response_delay = Duration::from_millis(5);
    let mut rc = ReaderConfig::new(READER);
    rc.heartbeat_response_delay = Duration::from_millis(5);
    (wc, rc)
}

fn assert_all_in_order(seed: u64, outcome: &Outcome, samples: i64) {
    let expected: Vec<i64> = (1..=samples).collect();
    assert_eq!(
        outcome.delivered, expected,
        "seed {seed}: 전달 순서나 개수가 다르다 (시험 속 시간 {:?})",
        outcome.elapsed
    );
}

#[test]
fn perfect_network_delivers_everything_in_order() {
    let (wc, rc) = fast_config();
    let net = Network {
        loss: 0.0,
        duplicate: 0.0,
        max_delay: Duration::ZERO,
    };
    let outcome = run(1, net, 100, wc, rc);
    assert_all_in_order(1, &outcome, 100);
}

#[test]
fn lossy_duplicating_reordering_network_still_delivers_everything_in_order() {
    let (wc, rc) = fast_config();
    for seed in 0..300 {
        let mut rng = Rng(seed + 1);
        let net = Network {
            // 0% ~ 50% 손실, 0% ~ 20% 중복, 0 ~ 50 ms 지연
            loss: (rng.below(51) as f64) / 100.0,
            duplicate: (rng.below(21) as f64) / 100.0,
            max_delay: Duration::from_millis(rng.below(51)),
        };
        let outcome = run(seed, net, 200, wc, rc);
        assert_all_in_order(seed, &outcome, 200);
    }
}

#[test]
fn default_timing_values_also_recover_from_loss() {
    // 규격의 기본값 (nackResponseDelay 200 ms, heartbeatResponseDelay 500 ms)과
    // mdds의 heartbeatPeriod 1 s.
    let wc = WriterConfig::new(WRITER);
    let rc = ReaderConfig::new(READER);
    for seed in 0..20 {
        let net = Network {
            loss: 0.3,
            duplicate: 0.1,
            max_delay: Duration::from_millis(30),
        };
        let outcome = run(seed, net, 100, wc, rc);
        assert_all_in_order(seed, &outcome, 100);
    }
}
