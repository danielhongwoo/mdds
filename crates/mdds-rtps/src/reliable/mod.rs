//! reliable 프로토콜: StatefulWriter와 StatefulReader (RTPS 2.5 Sec. 8.4.7 ~ 8.4.12, chapter10).
//!
//! I/O-free core다. 상태 머신은 소켓도 시계도 쓰지 않는다.
//! - 입력: 받은 서브메시지와 그 메시지의 [`Receiver`](crate::Receiver) 상태, 현재 시각 `now`,
//!   사용자 요청 (change 쓰기, 매칭 추가와 제거).
//! - 출력: 보낼 서브메시지와 목적지 ([`Transmit`]), 순서대로 전달할 change, 다음에 `poll`을
//!   불러야 하는 시각 (`next_deadline`).
//!
//! 시각은 드라이버가 정한 기준 시점부터 흐른 시간 ([`Duration`])으로 받는다. 기준 시점은
//! 상관없고 줄어들지만 않으면 된다. 테스트는 이 값을 손으로 넣어 타이머를 즉시 진행시킨다.

mod reader;
#[cfg(test)]
mod test_util;
mod writer;

use core::time::Duration;

pub use reader::{ReaderConfig, StatefulReader, WriterProxyConfig};
pub use writer::{ReaderDurability, ReaderProxyConfig, StatefulWriter, WriterConfig};

use crate::history::{CacheChange, HistoryCache};
use crate::message::{Header, Message};
use crate::submessage::{InfoDestination, Submessage};
use crate::types::{Count, Guid, Locator, SequenceNumber};
use mdds_cdr::Endianness;

/// StatefulWriter가 writer의 HistoryCache에 묻는 것 (RTPS 2.5 Sec. 8.4.7.5, 8.4.9.2).
///
/// writer는 HistoryCache를 갖지 않고 `poll`할 때 이 trait로 빌려 본다. writer의 HistoryCache에는
/// 그 writer의 change만 있으므로 번호만으로 찾는다.
pub trait WriterHistory {
    /// 번호가 `seq`인 change. 없거나 이미 지웠으면 `None`.
    fn get_change(&self, seq: SequenceNumber) -> Option<&CacheChange>;
    /// 가지고 있는 가장 작은 번호 (Sec. 8.2.2.4 get_seq_num_min).
    fn seq_num_min(&self) -> Option<SequenceNumber>;
    /// 가지고 있는 가장 큰 번호 (Sec. 8.2.2.5 get_seq_num_max).
    fn seq_num_max(&self) -> Option<SequenceNumber>;
    /// `seq`보다 큰 번호 가운데 가장 작은 것. ReaderProxy의 next_unsent_change에 쓴다
    /// (Sec. 8.4.7.5, 8.4.15.1).
    fn next_after(&self, seq: SequenceNumber) -> Option<SequenceNumber>;
}

/// chapter8의 HistoryCache. 찾기는 선형이다 (chapter8 4.2.3).
impl WriterHistory for HistoryCache {
    fn get_change(&self, seq: SequenceNumber) -> Option<&CacheChange> {
        self.changes().find(|c| c.sequence_number == seq)
    }

    fn seq_num_min(&self) -> Option<SequenceNumber> {
        HistoryCache::seq_num_min(self)
    }

    fn seq_num_max(&self) -> Option<SequenceNumber> {
        HistoryCache::seq_num_max(self)
    }

    fn next_after(&self, seq: SequenceNumber) -> Option<SequenceNumber> {
        self.changes()
            .map(|c| c.sequence_number)
            .filter(|s| *s > seq)
            .min()
    }
}

/// 상태 머신이 만드는 서브메시지는 모두 이 엔디안으로 쓴다.
pub(crate) const ENDIANNESS: Endianness = Endianness::Little;

/// 원격 엔드포인트 하나에게 보낼 서브메시지 묶음.
///
/// `submessages`에는 INFO_DST가 없다. 받는 쪽 참가자는 `to.prefix`이고, 드라이버는
/// [`Transmit::to_message`]처럼 INFO_DST를 앞에 붙여 `locators`로 보낸다
/// (RTPS 2.5 Sec. 8.4.2.1: 엔드포인트 서브메시지에 필요한 해석 서브메시지를 앞세운다).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Transmit<'a> {
    /// 받는 엔드포인트 (writer라면 ReaderProxy의 reader, reader라면 WriterProxy의 writer).
    pub to: Guid,
    /// 그 엔드포인트의 로케이터. 매칭할 때 받은 유니캐스트 목록, 비어 있으면 멀티캐스트 목록.
    pub locators: Vec<Locator>,
    pub submessages: Vec<Submessage<'a>>,
}

impl<'a> Transmit<'a> {
    /// RTPS 메시지 하나로 만든다: 헤더, INFO_DST (`to.prefix`), 서브메시지.
    pub fn to_message(&self, header: Header) -> Message<'a> {
        let mut submessages = Vec::with_capacity(self.submessages.len() + 1);
        submessages.push(Submessage::InfoDestination(InfoDestination {
            endianness: ENDIANNESS,
            guid_prefix: self.to.prefix,
        }));
        submessages.extend(self.submessages.iter().cloned());
        Message {
            header,
            submessages,
        }
    }
}

/// 받은 서브메시지를 상태에 반영하지 않은 이유.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Ignored {
    /// RTPS 2.5 Sec. 8.3.8의 유효성 조건을 어겼다. Sec. 8.3.4.1 규칙 6에 따라 호출한 쪽은
    /// 같은 메시지의 나머지 서브메시지도 버린다.
    Invalid,
    /// 이 엔드포인트에게 온 것이 아니다 (다른 참가자, 다른 엔드포인트).
    NotForThisEndpoint,
    /// 매칭되지 않은 원격 엔드포인트가 보냈다.
    UnknownRemote,
    /// Count가 앞서 받은 것보다 크지 않다 (Sec. 8.4.15.7).
    OldCount,
    /// heartbeatSuppressionDuration 안에 다시 온 HEARTBEAT다 (Sec. 8.4.10.1).
    Suppressed,
    /// 이미 받았거나 더는 기다리지 않는 번호의 DATA다 (Sec. 8.4.12.1의 중복 검사).
    Duplicate,
}

/// `new`가 `old`보다 나중의 Count인가. 32비트에서 한 바퀴 돌아도 비교되도록 차이의 부호로
/// 본다 (RTPS 2.5 Sec. 8.4.15.7: modular arithmetic).
pub(crate) fn count_is_newer(new: Count, old: Option<Count>) -> bool {
    match old {
        None => true,
        Some(old) => new.wrapping_sub(old) > 0,
    }
}

/// 매칭 목록의 key. `Guid`에는 순서가 없어서 바이트 16개로 정렬한다. 순서가 정해져 있어야
/// `poll`의 출력 순서가 실행마다 같고, 손실을 넣은 시험이 결정적으로 재현된다.
pub(crate) fn guid_key(guid: Guid) -> [u8; 16] {
    let mut key = [0; 16];
    key[..12].copy_from_slice(&guid.prefix.0);
    key[12..].copy_from_slice(&guid.entity_id.0);
    key
}

/// 가장 이른 시각.
pub(crate) fn earliest(a: Option<Duration>, b: Option<Duration>) -> Option<Duration> {
    match (a, b) {
        (Some(a), Some(b)) => Some(a.min(b)),
        (a, None) => a,
        (None, b) => b,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn count_comparison_wraps_around() {
        assert!(count_is_newer(1, None));
        assert!(count_is_newer(2, Some(1)));
        assert!(!count_is_newer(1, Some(1)));
        assert!(!count_is_newer(0, Some(1)));
        assert!(count_is_newer(i32::MIN, Some(i32::MAX)));
    }
}
