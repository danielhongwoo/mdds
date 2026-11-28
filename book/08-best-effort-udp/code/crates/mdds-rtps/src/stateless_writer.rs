//! Best-effort StatelessWriter (RTPS 2.5 Sec. 8.4.7.1 ~ 8.4.7.3, 8.4.8.1).
//!
//! StatelessWriter는 상대 reader를 하나하나 알지 못하고 보낼 곳 (ReaderLocator)의 목록만
//! 가진다. 로케이터마다 "어디까지 보냈는가" 하나만 기억하고, 그보다 큰 번호의 change를 차례로
//! 보낸다. 받았는지는 묻지 않는다 (best-effort). 같은 로케이터에 reader가 여럿 있어도
//! (멀티캐스트) 메시지는 하나다.
//!
//! I/O-free: 이 타입은 보낼 메시지의 바이트와 목적지 로케이터를 돌려줄 뿐이고, 실제로
//! 보내는 일은 드라이버가 한다.

use mdds_cdr::Endianness;

use crate::history::{CacheChange, ChangeKind, HistoryCache};
use crate::message::{Header, Message, MessageError};
use crate::submessage::{Data, Gap, SerializedPayload, Submessage};
use crate::types::{
    EntityId, Guid, Locator, ProtocolVersion, SequenceNumber, SequenceNumberSet, VendorId,
};

/// mdds가 메시지 헤더와 GuidPrefix 앞 2바이트에 쓰는 벤더 ID.
///
/// 벤더 ID는 OMG가 배정한다 (Sec. 8.3.3.1.3). 02 48은 OMG가 배정한 값이 아니라 이 책이
/// 고른 값이다. 배정된 값 (2026-11 현재 01 01 ~ 01 1E)과 겹치지 않는다. 다른 벤더의 값을
/// 빌려 쓰지 않는 것은, 받는 쪽 구현이 상대의 벤더 ID를 보고 동작을 바꾸기 때문이다.
pub const MDDS_VENDOR_ID: VendorId = VendorId([0x02, 0x48]);

/// 보낼 RTPS 메시지 하나와 그 목적지. UDP에서는 데이터그램 하나다 (Sec. 9.5).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OutgoingMessage {
    pub locator: Locator,
    pub bytes: Vec<u8>,
}

/// StatelessWriter가 메시지를 보내는 곳 하나 (Sec. 8.4.7.3 Table 8.57).
///
/// Table 8.57의 requestedChanges (reliable StatelessWriter용)와 expectsInlineQos는 두지 않는다.
/// 이 chapter의 writer는 best-effort이고, reader가 inline QoS를 요구하는지는 디스커버리
/// (chapter11)로 알게 된다.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReaderLocator {
    pub locator: Locator,
    highest_sent_change_sn: SequenceNumber,
}

impl ReaderLocator {
    /// 아직 아무것도 보내지 않은 로케이터.
    ///
    /// Sec. 8.4.7.3.2는 highestSentChangeSN의 처음 값을 SEQUENCE_NUMBER_INVALID로 적지만
    /// 그 상수는 규격 어디에도 정의되어 있지 않다. 같은 값을 되돌리는 unsent_changes_reset
    /// (Sec. 8.4.7.2.4)이 0을 쓰므로 0으로 둔다. 번호는 1부터이므로 "아무것도 보내지 않음"이다.
    pub const fn new(locator: Locator) -> Self {
        ReaderLocator {
            locator,
            highest_sent_change_sn: SequenceNumber(0),
        }
    }

    /// 이 로케이터로 보낸 가장 큰 번호. 0이면 아직 보내지 않았다.
    pub const fn highest_sent_change_sn(&self) -> SequenceNumber {
        self.highest_sent_change_sn
    }

    /// 아직 보내지 않은 change 가운데 가장 작은 번호 (Sec. 8.4.7.3.4 next_unsent_change).
    /// 없으면 `None` (규격의 SEQUENCE_NUMBER_INVALID).
    fn next_unsent_change(&self, writer: Guid, cache: &HistoryCache) -> Option<SequenceNumber> {
        cache
            .changes()
            .filter(|c| c.writer_guid == writer && c.sequence_number > self.highest_sent_change_sn)
            .map(|c| c.sequence_number)
            .min()
    }
}

/// Best-effort StatelessWriter (Sec. 8.4.7.2, 8.4.8.1).
#[derive(Debug, Clone)]
pub struct StatelessWriter {
    guid: Guid,
    last_change_sequence_number: SequenceNumber,
    writer_cache: HistoryCache,
    reader_locators: Vec<ReaderLocator>,
}

impl StatelessWriter {
    /// 새 writer (Sec. 8.4.7.1.2, 8.4.7.2.2). 로케이터는 없고 HistoryCache는 비어 있다.
    pub const fn new(guid: Guid) -> Self {
        StatelessWriter {
            guid,
            last_change_sequence_number: SequenceNumber(0),
            writer_cache: HistoryCache::new(),
            reader_locators: Vec::new(),
        }
    }

    pub const fn guid(&self) -> Guid {
        self.guid
    }

    /// 다음 번호를 붙인 change를 만든다 (Sec. 8.4.7.1.3 new_change). HistoryCache에 넣지는
    /// 않는다. 넣는 것은 DDS DataWriter의 일이다 (Sec. 8.4.1.1의 2 ~ 4단계).
    pub fn new_change(&mut self, kind: ChangeKind, data_value: Vec<u8>) -> CacheChange {
        self.last_change_sequence_number.0 += 1;
        CacheChange::new(
            kind,
            self.guid,
            self.last_change_sequence_number,
            data_value,
        )
    }

    pub const fn writer_cache(&self) -> &HistoryCache {
        &self.writer_cache
    }

    /// DDS DataWriter가 change를 넣고 지우는 곳 (Sec. 8.2.10, 8.4.1).
    pub const fn writer_cache_mut(&mut self) -> &mut HistoryCache {
        &mut self.writer_cache
    }

    /// 보낼 곳을 더한다 (Sec. 8.4.7.2.3, 8.4.8.1.1 T1). 이미 있는 로케이터면 아무것도 하지 않는다.
    pub fn reader_locator_add(&mut self, locator: Locator) {
        if !self.reader_locators.iter().any(|rl| rl.locator == locator) {
            self.reader_locators.push(ReaderLocator::new(locator));
        }
    }

    /// 보낼 곳을 뺀다 (Sec. 8.4.7.2.4, 8.4.8.1.5 T5).
    pub fn reader_locator_remove(&mut self, locator: &Locator) {
        self.reader_locators.retain(|rl| rl.locator != *locator);
    }

    pub fn reader_locators(&self) -> &[ReaderLocator] {
        &self.reader_locators
    }

    /// 모든 로케이터를 "아무것도 보내지 않음"으로 되돌린다 (Sec. 8.4.7.2.5). 주기적으로
    /// 부르면 HistoryCache의 change를 계속 다시 보낸다. SPDP의 주기 공지가 이렇게 한다.
    pub fn unsent_changes_reset(&mut self) {
        for rl in &mut self.reader_locators {
            rl.highest_sent_change_sn = SequenceNumber(0);
        }
    }

    /// 어느 로케이터에든 아직 보내지 않은 change가 있는가 (Sec. 8.4.7.3.7 unsent_changes).
    pub fn has_unsent_changes(&self) -> bool {
        self.reader_locators.iter().any(|rl| {
            rl.next_unsent_change(self.guid, &self.writer_cache)
                .is_some()
        })
    }

    /// 아직 보내지 않은 change를 모두 메시지로 만든다 (Sec. 8.4.8.1.4 T4를 되풀이).
    ///
    /// 로케이터마다, 번호 순서대로, change 하나에 메시지 하나다. 보낼 change 앞의 번호가
    /// HistoryCache에서 이미 빠졌으면 그 범위를 알리는 GAP을 DATA 앞에 붙인다. 메시지를
    /// 돌려준 change는 보낸 것으로 기록한다. 실제로 전달됐는지는 알 수 없다 (T3).
    ///
    /// GAP은 참조 구현 (Sec. 8.4.8.1의 T4)의 동작이다. 상호운용 요구사항 (Sec. 8.4.2.2)은
    /// best-effort writer에게 GAP을 요구하지 않으므로, GAP을 보내지 않는 구현도 규격을 지킨다.
    pub fn produce_messages(&mut self) -> Result<Vec<OutgoingMessage>, MessageError> {
        let mut out = Vec::new();
        for index in 0..self.reader_locators.len() {
            while let Some(seq) =
                self.reader_locators[index].next_unsent_change(self.guid, &self.writer_cache)
            {
                let rl = &mut self.reader_locators[index];
                let mut submessages = Vec::with_capacity(2);
                // RTPS 2.5 Sec. 8.4.8.1.4: 다음 change가 highestSent + 1이 아니면 그 사이를 GAP으로.
                if seq.0 > rl.highest_sent_change_sn.0 + 1 {
                    submessages.push(Submessage::Gap(gap(
                        self.guid.entity_id,
                        SequenceNumber(rl.highest_sent_change_sn.0 + 1),
                        seq,
                    )));
                }
                let Some(change) = self.writer_cache.get_change(self.guid, seq) else {
                    unreachable!("next_unsent_change는 HistoryCache에 있는 번호만 돌려준다");
                };
                submessages.push(Submessage::Data(data(change)));
                let bytes = Message {
                    header: header(self.guid),
                    submessages,
                }
                .encode()?;
                out.push(OutgoingMessage {
                    locator: rl.locator,
                    bytes,
                });
                rl.highest_sent_change_sn = seq;
            }
        }
        Ok(out)
    }
}

fn header(guid: Guid) -> Header {
    Header {
        version: ProtocolVersion::V2_5,
        vendor_id: MDDS_VENDOR_ID,
        guid_prefix: guid.prefix,
    }
}

/// change 하나를 DATA로 (Sec. 8.4.8.1.4 T4). readerId는 ENTITYID_UNKNOWN이다: 이 writer는
/// 로케이터 뒤에 어떤 reader가 있는지 모른다 (Sec. 8.4.15.5).
fn data(change: &CacheChange) -> Data<'_> {
    let payload = match change.kind {
        ChangeKind::Alive => SerializedPayload::Data(&change.data_value),
        _ => SerializedPayload::Key(&change.data_value),
    };
    Data {
        endianness: Endianness::Little,
        non_standard_payload: false,
        reader_id: EntityId::UNKNOWN,
        writer_id: change.writer_guid.entity_id,
        writer_sn: change.sequence_number,
        inline_qos: None,
        payload: Some(payload),
    }
}

/// `first`부터 `next - 1`까지를 알리는 GAP. gapList는 bitmapBase = `next`이고 비어 있다
/// (Sec. 8.3.8.4: 대상은 gapStart ~ gapList.base - 1과 gapList에 든 번호).
fn gap(writer_id: EntityId, first: SequenceNumber, next: SequenceNumber) -> Gap {
    Gap {
        endianness: Endianness::Little,
        reader_id: EntityId::UNKNOWN,
        writer_id,
        gap_start: first,
        gap_list: SequenceNumberSet::new(next),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::types::GuidPrefix;
    use core::net::Ipv4Addr;

    const GUID: Guid = Guid {
        prefix: GuidPrefix([0, 0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10]),
        entity_id: EntityId([0, 0, 1, 0x02]),
    };

    fn locator(port: u32) -> Locator {
        Locator::udpv4(Ipv4Addr::new(127, 0, 0, 1), port)
    }

    /// 쓰고 HistoryCache에 넣는다 (DDS DataWriter가 하는 일).
    fn write(w: &mut StatelessWriter, payload: &[u8]) -> SequenceNumber {
        let change = w.new_change(ChangeKind::Alive, payload.to_vec());
        let seq = change.sequence_number;
        w.writer_cache_mut().add_change(change);
        seq
    }

    fn decoded(message: &OutgoingMessage) -> Message<'_> {
        Message::decode(&message.bytes).unwrap()
    }

    fn data_sn(submessage: &Submessage<'_>) -> i64 {
        match submessage {
            Submessage::Data(d) => d.writer_sn.0,
            other => panic!("DATA가 아니다: {other:?}"),
        }
    }

    #[test]
    fn sequence_numbers_start_at_one_and_increase() {
        let mut w = StatelessWriter::new(GUID);
        assert_eq!(write(&mut w, b"aaaa"), SequenceNumber(1));
        assert_eq!(write(&mut w, b"bbbb"), SequenceNumber(2));
        assert_eq!(w.writer_cache().seq_num_max(), Some(SequenceNumber(2)));
    }

    #[test]
    fn without_reader_locators_nothing_is_sent() {
        let mut w = StatelessWriter::new(GUID);
        write(&mut w, b"aaaa");
        assert!(!w.has_unsent_changes());
        assert_eq!(w.produce_messages(), Ok(vec![]));
    }

    #[test]
    fn each_change_goes_once_to_each_locator_in_order() {
        let mut w = StatelessWriter::new(GUID);
        w.reader_locator_add(locator(7411));
        w.reader_locator_add(locator(7413));
        w.reader_locator_add(locator(7411));
        assert_eq!(w.reader_locators().len(), 2);
        write(&mut w, b"0001");
        write(&mut w, b"0002");
        assert!(w.has_unsent_changes());

        let out = w.produce_messages().unwrap();
        let sent: Vec<(u32, i64)> = out
            .iter()
            .map(|m| (m.locator.port, data_sn(&decoded(m).submessages[0])))
            .collect();
        assert_eq!(sent, [(7411, 1), (7411, 2), (7413, 1), (7413, 2)]);
        assert!(!w.has_unsent_changes());
        // 두 번째 호출은 보낼 것이 없다. best-effort writer는 다시 보내지 않는다.
        assert_eq!(w.produce_messages(), Ok(vec![]));
    }

    #[test]
    fn data_carries_the_change_with_reader_id_unknown() {
        let mut w = StatelessWriter::new(GUID);
        w.reader_locator_add(locator(7411));
        write(&mut w, &[0, 1, 0, 0, 0xaa, 0xbb, 0xcc, 0xdd]);
        let out = w.produce_messages().unwrap();
        let message = decoded(&out[0]);
        assert_eq!(message.header.vendor_id, MDDS_VENDOR_ID);
        assert_eq!(message.header.guid_prefix, GUID.prefix);
        assert_eq!(message.header.version, ProtocolVersion::V2_5);
        assert_eq!(message.submessages.len(), 1);
        let Submessage::Data(data) = &message.submessages[0] else {
            panic!("DATA가 아니다");
        };
        assert_eq!(data.reader_id, EntityId::UNKNOWN);
        assert_eq!(data.writer_id, GUID.entity_id);
        assert_eq!(data.writer_sn, SequenceNumber(1));
        assert_eq!(
            data.payload,
            Some(SerializedPayload::Data(&[
                0, 1, 0, 0, 0xaa, 0xbb, 0xcc, 0xdd
            ]))
        );
        assert!(data.is_valid());
    }

    #[test]
    fn removed_changes_are_announced_with_a_gap_before_the_next_data() {
        let mut w = StatelessWriter::new(GUID);
        for payload in [b"0001", b"0002", b"0003", b"0004"] {
            write(&mut w, payload);
        }
        // KEEP_LAST 1처럼 DataWriter가 앞의 셋을 지웠다.
        for seq in 1..=3 {
            w.writer_cache_mut()
                .remove_change(GUID, SequenceNumber(seq));
        }
        // 그 뒤에 reader가 생겼다.
        w.reader_locator_add(locator(7411));
        let out = w.produce_messages().unwrap();
        assert_eq!(out.len(), 1);
        let message = decoded(&out[0]);
        let Submessage::Gap(gap) = &message.submessages[0] else {
            panic!("GAP이 먼저 와야 한다");
        };
        assert_eq!(gap.gap_start, SequenceNumber(1));
        assert_eq!(gap.gap_list.base(), SequenceNumber(4));
        assert_eq!(gap.gap_list.num_bits(), 0);
        assert!(gap.is_valid());
        assert_eq!(data_sn(&message.submessages[1]), 4);
    }

    #[test]
    fn unsent_changes_reset_sends_the_cache_again() {
        let mut w = StatelessWriter::new(GUID);
        w.reader_locator_add(locator(7400));
        write(&mut w, b"announcement");
        assert_eq!(w.produce_messages().unwrap().len(), 1);
        assert_eq!(w.produce_messages().unwrap().len(), 0);
        w.unsent_changes_reset();
        let again = w.produce_messages().unwrap();
        assert_eq!(again.len(), 1);
        // 다시 보낼 때는 1부터라 GAP이 붙지 않는다.
        assert_eq!(decoded(&again[0]).submessages.len(), 1);
    }

    #[test]
    fn removed_locator_gets_nothing() {
        let mut w = StatelessWriter::new(GUID);
        w.reader_locator_add(locator(7411));
        w.reader_locator_add(locator(7413));
        w.reader_locator_remove(&locator(7411));
        write(&mut w, b"xxxx");
        let out = w.produce_messages().unwrap();
        assert_eq!(out.len(), 1);
        assert_eq!(out[0].locator, locator(7413));
    }

    #[test]
    fn non_alive_change_is_sent_with_the_key_flag() {
        let mut w = StatelessWriter::new(GUID);
        w.reader_locator_add(locator(7411));
        let change = w.new_change(ChangeKind::NotAliveDisposed, vec![0, 1, 0, 0]);
        w.writer_cache_mut().add_change(change);
        let out = w.produce_messages().unwrap();
        let message = decoded(&out[0]);
        let Submessage::Data(data) = &message.submessages[0] else {
            panic!("DATA가 아니다");
        };
        assert!(matches!(data.payload, Some(SerializedPayload::Key(_))));
    }
}
