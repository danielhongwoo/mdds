//! chapter8이 만드는 HistoryCache / CacheChange의 임시 대역.
//!
//! **chapter8을 합칠 때 이 파일을 지우고 chapter8의 타입으로 바꾼다.** chapter10의 상태 머신은
//! 이 파일에서 [`CacheChange`]의 세 필드와 [`WriterHistory`] trait 네 메서드만 쓴다. chapter8의
//! HistoryCache에 이 trait를 구현하면 writer 코드는 그대로 둘 수 있다.
//!
//! 여기에 둔 것은 chapter10의 테스트를 돌리는 데 필요한 최소한이다. ChangeKind, InstanceHandle,
//! inline QoS (RTPS 2.5 Sec. 8.2.7)는 없다.

use std::collections::BTreeMap;

use crate::types::{Guid, SequenceNumber};

/// writer가 만든 change 하나 (RTPS 2.5 Sec. 8.2.7의 CacheChange 가운데 필요한 필드만).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CacheChange {
    pub writer_guid: Guid,
    pub sequence_number: SequenceNumber,
    /// serializedPayload 바이트 (캡슐화 헤더 4바이트부터).
    pub data: Vec<u8>,
}

/// StatefulWriter가 writer의 HistoryCache에 묻는 것 (RTPS 2.5 Sec. 8.4.7.5, 8.4.9.2).
pub trait WriterHistory {
    /// 번호가 `seq`인 change. 없거나 이미 지웠으면 `None`.
    fn get_change(&self, seq: SequenceNumber) -> Option<&CacheChange>;
    /// 가지고 있는 가장 작은 번호 (Sec. 8.2.8의 get_seq_num_min).
    fn seq_num_min(&self) -> Option<SequenceNumber>;
    /// 가지고 있는 가장 큰 번호 (Sec. 8.2.8의 get_seq_num_max).
    fn seq_num_max(&self) -> Option<SequenceNumber>;
    /// `seq`보다 큰 번호 가운데 가장 작은 것. ReaderProxy의 next_unsent_change에 쓴다
    /// (Sec. 8.4.7.5, 8.4.15.1).
    fn next_after(&self, seq: SequenceNumber) -> Option<SequenceNumber>;
}

/// 번호 순으로 change를 담는 가장 단순한 HistoryCache. 테스트와 예제용이다.
#[derive(Debug, Clone, Default)]
pub struct HistoryCache {
    changes: BTreeMap<SequenceNumber, CacheChange>,
}

impl HistoryCache {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn add_change(&mut self, change: CacheChange) {
        self.changes.insert(change.sequence_number, change);
    }

    pub fn remove_change(&mut self, seq: SequenceNumber) -> Option<CacheChange> {
        self.changes.remove(&seq)
    }

    pub fn len(&self) -> usize {
        self.changes.len()
    }

    pub fn is_empty(&self) -> bool {
        self.changes.is_empty()
    }
}

impl WriterHistory for HistoryCache {
    fn get_change(&self, seq: SequenceNumber) -> Option<&CacheChange> {
        self.changes.get(&seq)
    }

    fn seq_num_min(&self) -> Option<SequenceNumber> {
        self.changes.keys().next().copied()
    }

    fn seq_num_max(&self) -> Option<SequenceNumber> {
        self.changes.keys().next_back().copied()
    }

    fn next_after(&self, seq: SequenceNumber) -> Option<SequenceNumber> {
        self.changes
            .range(SequenceNumber(seq.0.saturating_add(1))..)
            .next()
            .map(|(seq, _)| *seq)
    }
}
