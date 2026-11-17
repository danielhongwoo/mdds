//! HistoryCache와 CacheChange (RTPS 2.5 Sec. 8.2.2, 8.2.3).
//!
//! HistoryCache는 DDS 엔티티 (DataWriter / DataReader)와 RTPS 엔티티 (Writer / Reader)가
//! 함께 쓰는 change 목록이다. writer 쪽에서는 아직 필요한 change (보낼 것, 다시 보낼 것)를,
//! reader 쪽에서는 받았지만 응용이 아직 가져가지 않은 change를 담는다.
//!
//! 무엇을 언제 지울지는 이 타입이 정하지 않는다. DDS의 HISTORY QoS와 전달 상태를 아는
//! 위층이 [`HistoryCache::remove_change`]를 부른다 (Sec. 8.2.2.3, 8.4.1).

use crate::types::{Guid, SequenceNumber};

/// change의 종류 (Sec. 8.2.1.2 Table 8.2 ChangeKind_t).
///
/// 이 crate의 writer는 [`ChangeKind::Alive`]를 DATA의 D 플래그 (값)로, 나머지를 K 플래그
/// (key)로 보낸다. 인스턴스 상태를 알리는 PID_STATUS_INFO는 chapter13에서 더한다.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ChangeKind {
    Alive,
    AliveFiltered,
    NotAliveDisposed,
    NotAliveUnregistered,
}

/// HistoryCache에 든 change 하나 (Sec. 8.2.3 Table 8.5).
///
/// Table 8.5의 instanceHandle과 inlineQos는 아직 두지 않는다 (key 인스턴스는 chapter13).
/// 필드를 더해도 바깥 코드가 깨지지 않도록 생성은 [`CacheChange::new`]로만 한다.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub struct CacheChange {
    pub kind: ChangeKind,
    /// change를 만든 writer.
    pub writer_guid: Guid,
    /// writer가 붙인 번호. writer 안에서 1부터 하나씩 는다 (Sec. 8.4.7.1.3 new_change).
    pub sequence_number: SequenceNumber,
    /// 직렬화한 값. 캡슐화 헤더 4바이트로 시작하는 serializedPayload 그대로다 (RTPS 2.5
    /// Sec. 10). RTPS는 이 바이트를 해석하지 않는다.
    ///
    /// reader가 받은 change에서는 서브메시지 끝까지의 바이트다. 길이가 4의 배수가 아닌
    /// 페이로드는 보낼 때 0으로 채워지므로 (Sec. 9.4.1) 받은 쪽에서는 길어질 수 있다.
    /// 데이터의 끝은 캡슐화 헤더의 options가 알린다 (chapter6).
    pub data_value: Vec<u8>,
}

impl CacheChange {
    pub fn new(
        kind: ChangeKind,
        writer_guid: Guid,
        sequence_number: SequenceNumber,
        data_value: Vec<u8>,
    ) -> Self {
        CacheChange {
            kind,
            writer_guid,
            sequence_number,
            data_value,
        }
    }
}

/// change 목록 (Sec. 8.2.2 Table 8.3, 8.4).
///
/// 넣은 순서를 그대로 둔다. writer 쪽에서는 그것이 번호 순서이고 (Sec. 8.4.2.2 "Writers must
/// not send data out-of-order"), reader 쪽에서는 받은 순서다. change는 (writer GUID, 번호)로
/// 구별한다. reader 쪽 HistoryCache에는 여러 writer의 change가 섞이기 때문이다 (Sec. 8.2.2).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct HistoryCache {
    changes: Vec<CacheChange>,
}

impl HistoryCache {
    /// 빈 HistoryCache (Sec. 8.2.2.1).
    pub const fn new() -> Self {
        HistoryCache {
            changes: Vec::new(),
        }
    }

    /// change를 넣는다 (Sec. 8.2.2.2). 같은 (writer GUID, 번호)가 이미 있으면 바꿔 넣는다.
    ///
    /// 규격은 자원이 모자랄 때만 실패한다고 정한다. 이 타입은 크기 제한이 없으므로
    /// (RESOURCE_LIMITS는 chapter13) 실패하지 않는다.
    pub fn add_change(&mut self, change: CacheChange) {
        match self.position(change.writer_guid, change.sequence_number) {
            Some(index) => self.changes[index] = change,
            None => self.changes.push(change),
        }
    }

    /// change를 꺼낸다 (Sec. 8.2.2.3). 없으면 `None`.
    pub fn remove_change(
        &mut self,
        writer_guid: Guid,
        sequence_number: SequenceNumber,
    ) -> Option<CacheChange> {
        let index = self.position(writer_guid, sequence_number)?;
        Some(self.changes.remove(index))
    }

    /// change를 찾는다. 규격의 writer 동작이 쓰는 get_change다 (Sec. 8.4.8.1.4).
    pub fn get_change(
        &self,
        writer_guid: Guid,
        sequence_number: SequenceNumber,
    ) -> Option<&CacheChange> {
        self.position(writer_guid, sequence_number)
            .map(|index| &self.changes[index])
    }

    /// 가장 작은 번호 (Sec. 8.2.2.4). 비어 있으면 `None`.
    pub fn seq_num_min(&self) -> Option<SequenceNumber> {
        self.changes.iter().map(|c| c.sequence_number).min()
    }

    /// 가장 큰 번호 (Sec. 8.2.2.5). 비어 있으면 `None`.
    pub fn seq_num_max(&self) -> Option<SequenceNumber> {
        self.changes.iter().map(|c| c.sequence_number).max()
    }

    /// 든 change를 넣은 순서대로.
    pub fn changes(&self) -> impl Iterator<Item = &CacheChange> {
        self.changes.iter()
    }

    /// 든 change를 넣은 순서대로 모두 꺼낸다. 응용이 reader의 change를 가져갈 때 쓴다
    /// (Sec. 8.4.1.1의 take와 remove_change를 한 번에 한 것).
    pub fn drain(&mut self) -> impl Iterator<Item = CacheChange> + '_ {
        self.changes.drain(..)
    }

    pub fn len(&self) -> usize {
        self.changes.len()
    }

    pub fn is_empty(&self) -> bool {
        self.changes.is_empty()
    }

    fn position(&self, writer_guid: Guid, sequence_number: SequenceNumber) -> Option<usize> {
        self.changes
            .iter()
            .position(|c| c.writer_guid == writer_guid && c.sequence_number == sequence_number)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::types::{EntityId, GuidPrefix};

    const WRITER_A: Guid = Guid {
        prefix: GuidPrefix([1; 12]),
        entity_id: EntityId([0, 0, 1, 0x02]),
    };
    const WRITER_B: Guid = Guid {
        prefix: GuidPrefix([2; 12]),
        entity_id: EntityId([0, 0, 1, 0x02]),
    };

    fn change(writer: Guid, seq: i64) -> CacheChange {
        CacheChange::new(
            ChangeKind::Alive,
            writer,
            SequenceNumber(seq),
            vec![0, 1, 0, 0, seq as u8],
        )
    }

    #[test]
    fn new_cache_is_empty_and_has_no_min_or_max() {
        let cache = HistoryCache::new();
        assert!(cache.is_empty());
        assert_eq!(cache.seq_num_min(), None);
        assert_eq!(cache.seq_num_max(), None);
    }

    #[test]
    fn min_and_max_follow_adds_and_removes() {
        let mut cache = HistoryCache::new();
        for seq in 1..=3 {
            cache.add_change(change(WRITER_A, seq));
        }
        assert_eq!(cache.seq_num_min(), Some(SequenceNumber(1)));
        assert_eq!(cache.seq_num_max(), Some(SequenceNumber(3)));
        assert_eq!(
            cache.remove_change(WRITER_A, SequenceNumber(1)),
            Some(change(WRITER_A, 1))
        );
        assert_eq!(cache.seq_num_min(), Some(SequenceNumber(2)));
        assert_eq!(cache.remove_change(WRITER_A, SequenceNumber(1)), None);
    }

    #[test]
    fn changes_are_identified_by_writer_and_number() {
        let mut cache = HistoryCache::new();
        cache.add_change(change(WRITER_A, 1));
        cache.add_change(change(WRITER_B, 1));
        assert_eq!(cache.len(), 2);
        assert!(cache.get_change(WRITER_B, SequenceNumber(1)).is_some());
        assert!(cache.get_change(WRITER_B, SequenceNumber(2)).is_none());
        // 같은 writer, 같은 번호는 바꿔 넣는다.
        let mut replaced = change(WRITER_A, 1);
        replaced.data_value = vec![9];
        cache.add_change(replaced.clone());
        assert_eq!(cache.len(), 2);
        assert_eq!(
            cache.get_change(WRITER_A, SequenceNumber(1)),
            Some(&replaced)
        );
    }

    #[test]
    fn drain_returns_changes_in_insertion_order_and_empties_the_cache() {
        let mut cache = HistoryCache::new();
        cache.add_change(change(WRITER_B, 7));
        cache.add_change(change(WRITER_A, 3));
        let drained: Vec<_> = cache.drain().map(|c| c.sequence_number.0).collect();
        assert_eq!(drained, [7, 3]);
        assert!(cache.is_empty());
    }
}
