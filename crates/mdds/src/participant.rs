//! 참가자 하나: UDP 드라이버와 mdds-rtps의 writer / reader를 잇는다.
//!
//! chapter8의 최소 API다. 디스커버리가 없으므로 writer가 보낼 곳 (로케이터)은 응용이 직접
//! 넣는다. 엔티티는 번호 (handle)로 가리킨다. DCPS의 DataWriter / DataReader API는
//! chapter11과 chapter14에서 만든다.

use std::io;
use std::net::Ipv4Addr;
use std::time::{Duration, Instant};

use mdds_cdr::{CdrDeserialize, CdrSerialize, Endianness, from_payload, to_payload};
use mdds_rtps::{
    BestEffortReader, ChangeKind, DataOutcome, EntityId, Guid, GuidPrefix, Locator, MDDS_VENDOR_ID,
    SequenceNumber, StatelessWriter,
};

use crate::udp::{UdpConfig, UdpTransport};

/// writer를 가리키는 번호.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct WriterHandle(usize);

/// reader를 가리키는 번호.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct ReaderHandle(usize);

/// 응용에 건네는 샘플 하나.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Sample<T> {
    pub writer: Guid,
    pub sequence_number: SequenceNumber,
    pub value: T,
}

/// reader가 지금까지 받은 DATA의 결과를 센 것.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct ReaderStats {
    /// HistoryCache에 넣은 DATA.
    pub accepted: u64,
    /// 번호가 건너뛰어 빠진 것으로 보이는 change의 수.
    pub lost: u64,
    /// 이미 받은 번호 이하라 버린 DATA (중복, 재정렬).
    pub old: u64,
    /// 다른 reader나 다른 참가자에게 간 DATA.
    pub not_for_this_reader: u64,
    /// 그 밖에 받지 않은 DATA (유효하지 않음, 값 없음, 역직렬화 실패).
    pub ignored: u64,
    /// RTPS 메시지로 읽을 수 없었던 데이터그램.
    pub malformed: u64,
}

/// 참가자.
#[derive(Debug)]
pub struct Participant {
    guid_prefix: GuidPrefix,
    transport: UdpTransport,
    writers: Vec<StatelessWriter>,
    readers: Vec<(BestEffortReader, ReaderStats)>,
    next_entity_key: u32,
}

impl Participant {
    /// UDP 소켓을 열고 참가자를 만든다.
    pub fn new(config: UdpConfig) -> io::Result<Self> {
        let transport = UdpTransport::open(config)?;
        let guid_prefix = guid_prefix(
            transport.config().interface,
            std::process::id(),
            transport.participant_id(),
        );
        Ok(Participant {
            guid_prefix,
            transport,
            writers: Vec::new(),
            readers: Vec::new(),
            next_entity_key: 1,
        })
    }

    pub fn guid_prefix(&self) -> GuidPrefix {
        self.guid_prefix
    }

    pub fn participant_id(&self) -> u32 {
        self.transport.participant_id()
    }

    pub fn unicast_locator(&self) -> Locator {
        self.transport.unicast_locator()
    }

    pub fn multicast_locator(&self) -> Option<Locator> {
        self.transport.multicast_locator()
    }

    /// best-effort writer를 만든다. 사용자 writer (key 있음, entityKind 0x02)다
    /// (RTPS 2.5 Sec. 9.3.1.2 Table 9.1).
    pub fn create_writer(&mut self) -> WriterHandle {
        let guid = self.next_guid(0x02);
        self.writers.push(StatelessWriter::new(guid));
        WriterHandle(self.writers.len() - 1)
    }

    /// best-effort reader를 만든다. 사용자 reader (key 있음, entityKind 0x07)다
    /// (RTPS 2.5 Sec. 9.3.1.2 Table 9.1).
    pub fn create_reader(&mut self) -> ReaderHandle {
        let guid = self.next_guid(0x07);
        self.readers
            .push((BestEffortReader::new(guid), ReaderStats::default()));
        ReaderHandle(self.readers.len() - 1)
    }

    pub fn writer_guid(&self, writer: WriterHandle) -> Guid {
        self.writers[writer.0].guid()
    }

    pub fn reader_guid(&self, reader: ReaderHandle) -> Guid {
        self.readers[reader.0].0.guid()
    }

    /// writer가 보낼 곳을 더한다. 디스커버리 (chapter9, chapter11) 대신 응용이 직접 넣는다.
    pub fn add_reader_locator(&mut self, writer: WriterHandle, locator: Locator) {
        self.writers[writer.0].reader_locator_add(locator);
    }

    /// 샘플 하나를 쓰고 바로 보낸다.
    ///
    /// HistoryCache에는 마지막 change 하나만 남긴다 (DDS HISTORY KEEP_LAST 1에 해당.
    /// HISTORY QoS는 chapter13). 보낸 뒤에 지우므로 그 사이에 들어온 로케이터는 다음 change부터
    /// 받고, 빠진 번호는 GAP으로 알게 된다.
    pub fn write<T: CdrSerialize + ?Sized>(
        &mut self,
        writer: WriterHandle,
        sample: &T,
    ) -> io::Result<SequenceNumber> {
        let payload = to_payload(sample, Endianness::Little).map_err(io::Error::other)?;
        let w = &mut self.writers[writer.0];
        let change = w.new_change(ChangeKind::Alive, payload);
        let seq = change.sequence_number;
        w.writer_cache_mut().add_change(change);
        let messages = w.produce_messages().map_err(io::Error::other)?;
        // KEEP_LAST 1: 방금 넣은 것보다 오래된 change를 지운다.
        let guid = w.guid();
        while let Some(min) = w.writer_cache().seq_num_min().filter(|min| *min < seq) {
            w.writer_cache_mut().remove_change(guid, min);
        }
        for message in &messages {
            self.transport.send(message)?;
        }
        Ok(seq)
    }

    /// 받은 데이터그램을 모든 reader에 나눠 주고, `reader`의 샘플을 꺼낸다.
    ///
    /// 샘플이 하나도 없으면 `timeout`까지 기다린다. 기다리는 동안 처음 도착한 데이터그램과
    /// 그때까지 쌓인 데이터그램을 모두 처리하고 돌아온다.
    pub fn take<T: CdrDeserialize>(
        &mut self,
        reader: ReaderHandle,
        timeout: Duration,
    ) -> Vec<Sample<T>> {
        let deadline = Instant::now() + timeout;
        loop {
            while let Some(datagram) = self.transport.try_recv() {
                self.dispatch(&datagram.bytes);
            }
            let samples = self.drain(reader);
            if !samples.is_empty() {
                return samples;
            }
            let now = Instant::now();
            if now >= deadline {
                return samples;
            }
            match self.transport.recv_timeout(deadline - now) {
                Some(datagram) => self.dispatch(&datagram.bytes),
                None => return Vec::new(),
            }
        }
    }

    pub fn reader_stats(&self, reader: ReaderHandle) -> ReaderStats {
        self.readers[reader.0].1
    }

    fn dispatch(&mut self, bytes: &[u8]) {
        for (reader, stats) in &mut self.readers {
            match reader.receive(bytes) {
                Ok(outcomes) => {
                    for outcome in outcomes {
                        match outcome {
                            DataOutcome::Accepted { lost } => {
                                stats.accepted += 1;
                                stats.lost += lost;
                            }
                            DataOutcome::Old => stats.old += 1,
                            DataOutcome::NotForThisReader => stats.not_for_this_reader += 1,
                            DataOutcome::NoData | DataOutcome::Invalid => stats.ignored += 1,
                        }
                    }
                }
                Err(_) => stats.malformed += 1,
            }
        }
    }

    fn drain<T: CdrDeserialize>(&mut self, reader: ReaderHandle) -> Vec<Sample<T>> {
        let (reader, stats) = &mut self.readers[reader.0];
        let mut samples = Vec::new();
        for change in reader.reader_cache_mut().drain() {
            match from_payload(&change.data_value) {
                Ok(value) => samples.push(Sample {
                    writer: change.writer_guid,
                    sequence_number: change.sequence_number,
                    value,
                }),
                Err(_) => stats.ignored += 1,
            }
        }
        samples
    }

    /// 사용자 엔티티의 GUID. entityKey는 1부터 차례로 붙인다 (Sec. 9.3.1.2: 참가자 안에서
    /// 겹치지만 않으면 구현이 정한다).
    fn next_guid(&mut self, entity_kind: u8) -> Guid {
        let [_, a, b, c] = self.next_entity_key.to_be_bytes();
        self.next_entity_key += 1;
        Guid {
            prefix: self.guid_prefix,
            entity_id: EntityId([a, b, c, entity_kind]),
        }
    }
}

/// GuidPrefix 12바이트: 벤더 ID 2 (Sec. 9.3.1.5) + IPv4 주소 4 + 프로세스 ID 4 + participantId 2.
///
/// 규격은 도메인 안에서 겹치지 않기만 하면 만드는 방법을 구현에 맡긴다 (Sec. 8.2.4.2, 9.3.1.5).
/// 같은 호스트에서는 프로세스 ID와 participantId가, 다른 호스트와는 주소가 가른다.
fn guid_prefix(interface: Ipv4Addr, process_id: u32, participant_id: u32) -> GuidPrefix {
    let mut prefix = [0; 12];
    prefix[..2].copy_from_slice(&MDDS_VENDOR_ID.0);
    prefix[2..6].copy_from_slice(&interface.octets());
    prefix[6..10].copy_from_slice(&process_id.to_be_bytes());
    prefix[10..].copy_from_slice(&(participant_id as u16).to_be_bytes());
    GuidPrefix(prefix)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn guid_prefix_layout() {
        let prefix = guid_prefix(Ipv4Addr::new(172, 28, 0, 20), 0x0102_0304, 1);
        assert_eq!(prefix.0, [0x02, 0x48, 172, 28, 0, 20, 1, 2, 3, 4, 0, 1]);
    }

    #[test]
    fn written_sample_is_taken_by_a_reader_in_another_participant() {
        let config = UdpConfig {
            domain_id: 204,
            multicast_group: None,
            ..UdpConfig::default()
        };
        let mut sub = Participant::new(config.clone()).unwrap();
        let reader = sub.create_reader();
        let mut publisher = Participant::new(config).unwrap();
        let writer = publisher.create_writer();
        publisher.add_reader_locator(writer, sub.unicast_locator());

        for value in 1..=3u32 {
            publisher.write(writer, &value).unwrap();
        }
        let mut values = Vec::new();
        while values.len() < 3 {
            let samples: Vec<Sample<u32>> = sub.take(reader, Duration::from_secs(2));
            assert!(!samples.is_empty(), "샘플이 오지 않았다");
            values.extend(samples.iter().map(|s| s.value));
        }
        assert_eq!(values, [1, 2, 3]);
        assert_eq!(sub.reader_stats(reader).accepted, 3);
        assert_eq!(
            publisher.writer_guid(writer).prefix,
            publisher.guid_prefix()
        );
    }
}
