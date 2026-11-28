//! Best-effort reader (RTPS 2.5 Sec. 8.4.10.1 ~ 8.4.10.2, 8.4.11.1, 8.4.12.1).
//!
//! best-effort reader는 받기만 하고 아무것도 보내지 않는다 (Sec. 8.4.2.3). 받은 DATA를
//! HistoryCache에 넣는 것이 전부다.
//!
//! 규격의 두 참조 구현 가운데 어느 쪽과도 같지 않고, 둘을 섞은 것이다 (Sec. 8.4.3이 허용한다).
//! - StatelessReader처럼 writer 목록 없이 어느 writer의 DATA든 받는다 (Sec. 8.4.11.1). 이
//!   chapter에는 디스커버리가 없어 어떤 writer가 있는지 미리 알 수 없기 때문이다.
//! - StatefulReader의 best-effort 동작처럼 writer마다 받은 가장 큰 번호를 기억하고, 그보다
//!   크지 않은 번호는 버린다 (Sec. 8.4.12.1.2 T2). 중복과 순서가 뒤바뀐 change를 응용에
//!   주지 않기 위해서다. writer 기록은 처음 DATA를 받을 때 만든다.

use std::collections::HashMap;

use crate::history::{CacheChange, ChangeKind, HistoryCache};
use crate::message::{Message, MessageError};
use crate::receiver::Receiver;
use crate::submessage::{Data, SerializedPayload, Submessage};
use crate::types::{EntityId, Guid, SequenceNumber};

/// DATA 하나를 받은 결과.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DataOutcome {
    /// HistoryCache에 넣었다. `lost`는 같은 writer에게서 받은 직전 번호와 이번 번호 사이에
    /// 빠진 번호의 수다 (Sec. 8.4.12.1.2 T2의 lost_changes_update). 그 writer에게서 처음
    /// 받은 DATA면 0이다.
    Accepted { lost: u64 },
    /// 이 reader에게 온 것이 아니다. INFO_DST가 다른 참가자를 가리키거나, readerId가
    /// ENTITYID_UNKNOWN도 이 reader도 아니다 (Sec. 8.3.4, 8.3.8.2). 내장 writer의 DATA도
    /// 여기에 든다.
    NotForThisReader,
    /// 그 writer에게서 이미 받은 번호 이하다. 중복이거나 순서가 뒤바뀐 것이라 버렸다
    /// (Sec. 8.4.12.1.2 T2).
    Old,
    /// 값 (D 플래그)이 없는 DATA다. key만 싣는 DATA (dispose 등)는 chapter13에서 다룬다.
    NoData,
    /// writerSN이 1보다 작아 유효하지 않은 서브메시지다 (Sec. 8.3.8.2.3). 무시했다.
    Invalid,
}

/// Best-effort reader.
#[derive(Debug, Clone)]
pub struct BestEffortReader {
    guid: Guid,
    reader_cache: HistoryCache,
    /// writer마다 받은 가장 큰 번호 (Sec. 8.4.10.4 WriterProxy의 available_changes_max에 해당).
    highest_received: HashMap<Guid, SequenceNumber>,
}

impl BestEffortReader {
    /// 새 reader (Sec. 8.4.10.1.2, 8.4.10.2.2). HistoryCache는 비어 있다.
    pub fn new(guid: Guid) -> Self {
        BestEffortReader {
            guid,
            reader_cache: HistoryCache::new(),
            highest_received: HashMap::new(),
        }
    }

    pub const fn guid(&self) -> Guid {
        self.guid
    }

    pub const fn reader_cache(&self) -> &HistoryCache {
        &self.reader_cache
    }

    /// DDS DataReader가 change를 가져가는 곳 (Sec. 8.2.10, 8.4.1.1의 11, 17단계).
    pub const fn reader_cache_mut(&mut self) -> &mut HistoryCache {
        &mut self.reader_cache
    }

    /// writer에게서 받은 가장 큰 번호. 아직 받은 적이 없으면 `None`.
    pub fn highest_received(&self, writer: Guid) -> Option<SequenceNumber> {
        self.highest_received.get(&writer).copied()
    }

    /// writer의 기록을 지운다. 그 writer가 사라졌을 때 (chapter9의 lease 만료, chapter11의
    /// 매칭 해제) 부른다. 다음 DATA는 처음 받는 것으로 본다.
    pub fn forget_writer(&mut self, writer: Guid) {
        self.highest_received.remove(&writer);
    }

    /// DATA 서브메시지 하나를 받는다 (Sec. 8.4.11.1.2 T2, 8.4.12.1.2 T2).
    ///
    /// `receiver`는 이 서브메시지 앞까지 반영한 메시지 수신 상태다 (Sec. 8.3.4).
    pub fn on_data(&mut self, receiver: &Receiver, data: &Data<'_>) -> DataOutcome {
        if !data.is_valid() {
            return DataOutcome::Invalid;
        }
        // 내장 writer (SPDP, SEDP 등)의 DATA는 readerId가 UNKNOWN이어도 사용자 reader의 것이
        // 아니다. 사용자 reader와 짝지어지는 것은 사용자 writer뿐이다 (chapter9에서 더함).
        if !receiver.is_for_local_participant()
            || data.writer_id.is_builtin()
            || (data.reader_id != EntityId::UNKNOWN && data.reader_id != self.guid.entity_id)
        {
            return DataOutcome::NotForThisReader;
        }
        let Some(SerializedPayload::Data(payload)) = data.payload else {
            return DataOutcome::NoData;
        };
        let writer = receiver.source_guid(data.writer_id);
        let seq = data.writer_sn;
        let lost = match self.highest_received.get(&writer) {
            // RTPS 2.5 Sec. 8.4.12.1.2: expected_seq_num = available_changes_max() + 1.
            // 이보다 작으면 버린다.
            Some(highest) if seq <= *highest => return DataOutcome::Old,
            Some(highest) => (seq.0 - highest.0 - 1) as u64,
            None => 0,
        };
        self.highest_received.insert(writer, seq);
        self.reader_cache.add_change(CacheChange::new(
            ChangeKind::Alive,
            writer,
            seq,
            payload.to_vec(),
        ));
        DataOutcome::Accepted { lost }
    }

    /// RTPS 메시지 하나 (UDP 데이터그램 하나)를 받는다.
    ///
    /// 서브메시지를 앞에서부터 읽으며 수신 상태를 고치고 (INFO_TS, INFO_DST, INFO_SRC),
    /// DATA마다 [`Self::on_data`]를 부른다. HEARTBEAT, GAP 같은 다른 서브메시지는 무시한다.
    /// best-effort reader는 답하지 않는다 (Sec. 8.4.2.3).
    ///
    /// 돌려주는 것은 DATA마다의 결과다. 메시지를 읽다 오류가 나면 `Err`이지만, 오류 앞의
    /// 서브메시지는 이미 처리되었다 (Sec. 8.3.4.1: 그 앞은 유효하다).
    pub fn receive(&mut self, message: &[u8]) -> Result<Vec<DataOutcome>, MessageError> {
        let (header, submessages) = Message::parse(message)?;
        let mut receiver = Receiver::new(&header, self.guid.prefix);
        let mut outcomes = Vec::new();
        for submessage in submessages {
            let submessage = submessage?;
            receiver.apply(&submessage);
            if let Submessage::Data(data) = &submessage {
                outcomes.push(self.on_data(&receiver, data));
            }
        }
        Ok(outcomes)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::message::Header;
    use crate::submessage::InfoDestination;
    use crate::types::{GuidPrefix, ProtocolVersion, VendorId};
    use mdds_cdr::Endianness;

    const WRITER_PREFIX: GuidPrefix = GuidPrefix([1; 12]);
    const LOCAL: Guid = Guid {
        prefix: GuidPrefix([2; 12]),
        entity_id: EntityId([0, 0, 1, 0x07]),
    };
    const WRITER_ID: EntityId = EntityId([0, 0, 1, 0x02]);

    fn data(reader_id: EntityId, seq: i64, payload: &[u8]) -> Submessage<'_> {
        Submessage::Data(Data {
            endianness: Endianness::Little,
            non_standard_payload: false,
            reader_id,
            writer_id: WRITER_ID,
            writer_sn: SequenceNumber(seq),
            inline_qos: None,
            payload: Some(SerializedPayload::Data(payload)),
        })
    }

    fn message(prefix: GuidPrefix, submessages: Vec<Submessage<'_>>) -> Vec<u8> {
        Message {
            header: Header {
                version: ProtocolVersion::V2_5,
                vendor_id: VendorId::UNKNOWN,
                guid_prefix: prefix,
            },
            submessages,
        }
        .encode()
        .unwrap()
    }

    fn receive_seq(reader: &mut BestEffortReader, seq: i64) -> DataOutcome {
        let bytes = message(WRITER_PREFIX, vec![data(EntityId::UNKNOWN, seq, b"xxxx")]);
        reader.receive(&bytes).unwrap()[0]
    }

    #[test]
    fn data_goes_into_the_reader_cache_with_the_writer_guid() {
        let mut reader = BestEffortReader::new(LOCAL);
        assert_eq!(
            receive_seq(&mut reader, 1),
            DataOutcome::Accepted { lost: 0 }
        );
        let writer = Guid {
            prefix: WRITER_PREFIX,
            entity_id: WRITER_ID,
        };
        let change = reader
            .reader_cache()
            .get_change(writer, SequenceNumber(1))
            .unwrap();
        assert_eq!(change.data_value, b"xxxx");
        assert_eq!(change.kind, ChangeKind::Alive);
        assert_eq!(reader.highest_received(writer), Some(SequenceNumber(1)));
    }

    #[test]
    fn duplicates_and_out_of_order_changes_are_dropped() {
        let mut reader = BestEffortReader::new(LOCAL);
        assert_eq!(
            receive_seq(&mut reader, 5),
            DataOutcome::Accepted { lost: 0 }
        );
        assert_eq!(receive_seq(&mut reader, 5), DataOutcome::Old);
        assert_eq!(receive_seq(&mut reader, 4), DataOutcome::Old);
        assert_eq!(
            receive_seq(&mut reader, 6),
            DataOutcome::Accepted { lost: 0 }
        );
        assert_eq!(reader.reader_cache().len(), 2);
    }

    #[test]
    fn a_jump_in_sequence_numbers_counts_lost_changes() {
        let mut reader = BestEffortReader::new(LOCAL);
        receive_seq(&mut reader, 1);
        assert_eq!(
            receive_seq(&mut reader, 4),
            DataOutcome::Accepted { lost: 2 }
        );
        // 늦게 온 2와 3은 이제 버린다.
        assert_eq!(receive_seq(&mut reader, 2), DataOutcome::Old);
    }

    #[test]
    fn writers_are_tracked_separately() {
        let mut reader = BestEffortReader::new(LOCAL);
        receive_seq(&mut reader, 10);
        let other = message(
            GuidPrefix([3; 12]),
            vec![data(EntityId::UNKNOWN, 1, b"yyyy")],
        );
        assert_eq!(
            reader.receive(&other).unwrap(),
            [DataOutcome::Accepted { lost: 0 }]
        );
    }

    #[test]
    fn forgetting_a_writer_accepts_its_numbers_again() {
        let mut reader = BestEffortReader::new(LOCAL);
        receive_seq(&mut reader, 10);
        reader.forget_writer(Guid {
            prefix: WRITER_PREFIX,
            entity_id: WRITER_ID,
        });
        assert_eq!(
            receive_seq(&mut reader, 1),
            DataOutcome::Accepted { lost: 0 }
        );
    }

    #[test]
    fn data_for_another_reader_or_participant_is_not_taken() {
        let mut reader = BestEffortReader::new(LOCAL);
        let to_other_reader = message(
            WRITER_PREFIX,
            vec![data(EntityId([0, 0, 2, 0x07]), 1, b"xxxx")],
        );
        assert_eq!(
            reader.receive(&to_other_reader).unwrap(),
            [DataOutcome::NotForThisReader]
        );
        let to_this_reader = message(WRITER_PREFIX, vec![data(LOCAL.entity_id, 1, b"xxxx")]);
        assert_eq!(
            reader.receive(&to_this_reader).unwrap(),
            [DataOutcome::Accepted { lost: 0 }]
        );
        let info_dst = |prefix| {
            Submessage::InfoDestination(InfoDestination {
                endianness: Endianness::Little,
                guid_prefix: prefix,
            })
        };
        let to_other_participant = message(
            WRITER_PREFIX,
            vec![
                info_dst(GuidPrefix([9; 12])),
                data(EntityId::UNKNOWN, 2, b"xxxx"),
            ],
        );
        assert_eq!(
            reader.receive(&to_other_participant).unwrap(),
            [DataOutcome::NotForThisReader]
        );
        let to_this_participant = message(
            WRITER_PREFIX,
            vec![info_dst(LOCAL.prefix), data(EntityId::UNKNOWN, 2, b"xxxx")],
        );
        assert_eq!(
            reader.receive(&to_this_participant).unwrap(),
            [DataOutcome::Accepted { lost: 0 }]
        );
    }

    #[test]
    fn data_from_a_builtin_writer_is_not_taken() {
        let mut reader = BestEffortReader::new(LOCAL);
        // Cyclone은 멀티캐스트 SPDP DATA를 readerId UNKNOWN으로 보낸다 (chapter9).
        let Submessage::Data(mut spdp) = data(EntityId::UNKNOWN, 1, b"xxxx") else {
            unreachable!()
        };
        spdp.writer_id = EntityId::SPDP_BUILTIN_PARTICIPANT_ANNOUNCER;
        let bytes = message(WRITER_PREFIX, vec![Submessage::Data(spdp)]);
        assert_eq!(
            reader.receive(&bytes).unwrap(),
            [DataOutcome::NotForThisReader]
        );
        assert!(reader.reader_cache().is_empty());
    }

    #[test]
    fn invalid_and_key_only_data_are_not_taken() {
        let mut reader = BestEffortReader::new(LOCAL);
        assert_eq!(receive_seq(&mut reader, 0), DataOutcome::Invalid);
        let key_only = Submessage::Data(Data {
            endianness: Endianness::Little,
            non_standard_payload: false,
            reader_id: EntityId::UNKNOWN,
            writer_id: WRITER_ID,
            writer_sn: SequenceNumber(1),
            inline_qos: None,
            payload: Some(SerializedPayload::Key(b"kkkk")),
        });
        assert_eq!(
            reader
                .receive(&message(WRITER_PREFIX, vec![key_only]))
                .unwrap(),
            [DataOutcome::NoData]
        );
        assert!(reader.reader_cache().is_empty());
    }

    #[test]
    fn what_a_stateless_writer_sends_is_received() {
        use crate::stateless_writer::StatelessWriter;
        use crate::types::Locator;
        use core::net::Ipv4Addr;

        let writer_guid = Guid {
            prefix: WRITER_PREFIX,
            entity_id: WRITER_ID,
        };
        let mut writer = StatelessWriter::new(writer_guid);
        writer.reader_locator_add(Locator::udpv4(Ipv4Addr::LOCALHOST, 7411));
        for payload in [&b"aaaa"[..], b"bbbb", b"cccc"] {
            let change = writer.new_change(ChangeKind::Alive, payload.to_vec());
            writer.writer_cache_mut().add_change(change);
        }
        let mut reader = BestEffortReader::new(LOCAL);
        for out in writer.produce_messages().unwrap() {
            reader.receive(&out.bytes).unwrap();
        }
        let received: Vec<Vec<u8>> = reader
            .reader_cache_mut()
            .drain()
            .map(|c| c.data_value)
            .collect();
        assert_eq!(
            received,
            [b"aaaa".to_vec(), b"bbbb".to_vec(), b"cccc".to_vec()]
        );
    }
}
