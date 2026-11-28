//! Reliable StatefulWriter (RTPS 2.5 Sec. 8.4.7.4, 8.4.7.5, 8.4.9.2).
//!
//! 매칭된 reader마다 ReaderProxy 하나를 두고, 그 reader에게 무엇을 보냈고 (highestSentChangeSN),
//! 무엇을 확인받았고 (acknowledgedChanges), 무엇을 다시 보내 달라고 요청받았는지
//! (requestedChanges) 기억한다. Sec. 8.4.15.1의 권고대로 change마다 상태를 두지 않고 번호
//! 몇 개와 요청 집합으로 나타낸다.

use core::time::Duration;
use std::collections::{BTreeMap, BTreeSet};

use super::WriterHistory;
use super::{ENDIANNESS, Ignored, Transmit, count_is_newer, earliest, guid_key};
use crate::history::{CacheChange, ChangeKind};
use crate::receiver::Receiver;
use crate::submessage::{AckNack, Data, Gap, Heartbeat, SerializedPayload, Submessage};
use crate::types::Count;
use crate::types::{Guid, Locator, SequenceNumber, SequenceNumberSet};

/// writer의 시간 매개변수 (RTPS 2.5 Sec. 8.4.7.1 Table 8.53). Sec. 8.4.2.1은 이 값을 사용자가
/// 바꿀 수 있어야 한다고 요구하므로 모두 공개 필드다.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct WriterConfig {
    pub guid: Guid,
    /// 확인받지 못한 change가 있는 reader에게 HEARTBEAT를 보내는 주기.
    /// RTPS 2.5는 기본값을 정하지 않는다.
    pub heartbeat_period: Duration,
    /// ACKNACK로 요청받은 change를 다시 보내기 전에 기다리는 시간.
    pub nack_response_delay: Duration,
    /// change를 보낸 뒤 이 시간 안에 온 같은 번호의 재전송 요청은 무시한다.
    pub nack_suppression_duration: Duration,
}

impl WriterConfig {
    /// RTPS 2.5에 기본값이 없어서 mdds가 고른 값.
    pub const DEFAULT_HEARTBEAT_PERIOD: Duration = Duration::from_secs(1);
    /// RTPS 2.5 Sec. 8.4.7.1 "Default Timing-Related Values": 200 ms.
    pub const DEFAULT_NACK_RESPONSE_DELAY: Duration = Duration::from_millis(200);
    /// RTPS 2.5 Sec. 8.4.7.1 "Default Timing-Related Values": 0.
    pub const DEFAULT_NACK_SUPPRESSION_DURATION: Duration = Duration::ZERO;

    pub const fn new(guid: Guid) -> Self {
        WriterConfig {
            guid,
            heartbeat_period: Self::DEFAULT_HEARTBEAT_PERIOD,
            nack_response_delay: Self::DEFAULT_NACK_RESPONSE_DELAY,
            nack_suppression_duration: Self::DEFAULT_NACK_SUPPRESSION_DURATION,
        }
    }
}

/// 매칭 전에 쓴 change를 그 reader에게 보내는가. 매칭하는 쪽 (chapter11)이 writer와 reader의
/// DURABILITY QoS로 정해서 넘긴다.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ReaderDurability {
    /// 매칭 뒤에 쓴 change만 보낸다. DURABILITY의 기본값 VOLATILE이다 (DDS 1.4 Sec. 2.2.3 표,
    /// 2.2.3.4).
    Volatile,
    /// writer의 HistoryCache에 남은 change를 모두 보낸다. SEDP가 쓴다 (chapter11, 13).
    TransientLocal,
}

/// 디스커버리가 알려 주는 매칭된 reader의 정보 (RTPS 2.5 Sec. 8.4.9.2 Transition T1).
/// remoteGroupEntityId와 expectsInlineQos는 이 chapter에서 쓰지 않아 두지 않았다.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReaderProxyConfig {
    pub remote_reader_guid: Guid,
    pub unicast_locator_list: Vec<Locator>,
    pub multicast_locator_list: Vec<Locator>,
    pub durability: ReaderDurability,
}

/// 매칭된 reader 하나에 대한 writer의 상태 (RTPS 2.5 Sec. 8.4.7.5).
#[derive(Debug, Clone)]
struct ReaderProxy {
    config: ReaderProxyConfig,
    /// 이 reader에게 의미가 있는 가장 작은 번호. VOLATILE이면 매칭 때 writer가 쓴 마지막
    /// 번호 + 1이다.
    first_relevant: SequenceNumber,
    /// highestSentChangeSN: 보낸 change 가운데 가장 큰 번호.
    highest_sent: SequenceNumber,
    /// acknowledgedChanges. 확인은 늘 "어떤 번호까지 모두"로 오므로 (Sec. 8.4.7.5
    /// acked_changes_set) 집합 대신 그 번호 하나로 둔다.
    acked: SequenceNumber,
    /// requestedChanges.
    requested: BTreeSet<SequenceNumber>,
    /// must_repair 상태에서 repairing으로 넘어갈 시각 (Sec. 8.4.9.2 T9, T11).
    repair_at: Option<Duration>,
    /// 다음 `poll`에서 보낼 HEARTBEAT가 있다. 값은 F 플래그로 쓸 수 있는가 (응답이 필요 없는
    /// HEARTBEAT인가).
    heartbeat_due: Option<bool>,
    /// 이 reader에게서 받은 마지막 ACKNACK의 Count.
    last_acknack_count: Option<Count>,
    /// nackSuppressionDuration을 지키기 위한 번호별 마지막 전송 시각. 그 값이 0이면 쓰지 않는다.
    last_sent: BTreeMap<SequenceNumber, Duration>,
}

impl ReaderProxy {
    /// Sec. 8.4.7.5 unacked_changes: 확인받지 못한 change가 있는가. writer가 쓴 가장 큰 번호와
    /// 비교한다. HistoryCache에서 지운 change도 reader가 "없다"는 것을 알 때까지는 확인받지
    /// 못한 것이다.
    fn unacked_changes(&self, last_change_sn: SequenceNumber) -> bool {
        last_change_sn > self.acked
    }

    fn locators(&self) -> Vec<Locator> {
        if self.config.unicast_locator_list.is_empty() {
            self.config.multicast_locator_list.clone()
        } else {
            self.config.unicast_locator_list.clone()
        }
    }
}

/// Reliable StatefulWriter (RTPS 2.5 Sec. 8.4.7.4, 동작은 Sec. 8.4.9.2).
///
/// HistoryCache는 가지지 않는다. change를 넣고 지우는 것은 호출한 쪽이 하고, `poll`에
/// [`WriterHistory`]로 빌려 준다.
#[derive(Debug, Clone)]
pub struct StatefulWriter {
    config: WriterConfig,
    /// lastChangeSequenceNumber (Sec. 8.4.7.1).
    last_change_sn: SequenceNumber,
    /// 마지막으로 보낸 HEARTBEAT의 Count. writer 하나에 하나를 두고 모든 reader가 함께 쓴다
    /// (Sec. 8.4.15.7은 reader마다 두어도, 함께 써도 된다고 한다).
    heartbeat_count: Count,
    matched_readers: BTreeMap<[u8; 16], ReaderProxy>,
    /// 다음 주기 HEARTBEAT 시각 (Sec. 8.4.9.2 T7). 확인받지 못한 reader가 없으면 `None`.
    next_heartbeat: Option<Duration>,
}

impl StatefulWriter {
    pub fn new(config: WriterConfig) -> Self {
        StatefulWriter {
            config,
            last_change_sn: SequenceNumber(0),
            heartbeat_count: 0,
            matched_readers: BTreeMap::new(),
            next_heartbeat: None,
        }
    }

    pub const fn config(&self) -> &WriterConfig {
        &self.config
    }

    pub const fn guid(&self) -> Guid {
        self.config.guid
    }

    /// writer가 쓴 가장 큰 번호 (lastChangeSequenceNumber).
    pub const fn last_change_sequence_number(&self) -> SequenceNumber {
        self.last_change_sn
    }

    /// 새 change를 만든다 (RTPS 2.5 Sec. 8.4.7.1 new_change). 번호는 앞 change + 1이다.
    /// 호출한 쪽이 HistoryCache에 넣은 뒤 `poll`하면 매칭된 reader에게 나간다 (T14, T4).
    pub fn new_change(&mut self, data: Vec<u8>) -> CacheChange {
        self.last_change_sn = SequenceNumber(self.last_change_sn.0 + 1);
        CacheChange::new(
            ChangeKind::Alive,
            self.config.guid,
            self.last_change_sn,
            data,
        )
    }

    /// 매칭된 reader를 더한다 (RTPS 2.5 Sec. 8.4.9.2 T1, Sec. 8.4.7.4 matched_reader_add).
    ///
    /// 다음 `poll`에서 그 reader에게 HEARTBEAT를 하나 보낸다. 규격은 가진 것이 없으면
    /// HEARTBEAT를 보내지 않아도 된다고 하지만 (Sec. 8.4.2.2), firstSN으로 "이보다 작은
    /// 번호는 기다리지 말라"를 바로 알릴 수 있다.
    pub fn matched_reader_add(&mut self, config: ReaderProxyConfig) {
        let (first_relevant, already) = match config.durability {
            ReaderDurability::Volatile => (
                SequenceNumber(self.last_change_sn.0 + 1),
                self.last_change_sn,
            ),
            ReaderDurability::TransientLocal => (SequenceNumber(1), SequenceNumber(0)),
        };
        let guid = config.remote_reader_guid;
        self.matched_readers.insert(
            guid_key(guid),
            ReaderProxy {
                config,
                first_relevant,
                highest_sent: already,
                acked: already,
                requested: BTreeSet::new(),
                repair_at: None,
                heartbeat_due: Some(false),
                last_acknack_count: None,
                last_sent: BTreeMap::new(),
            },
        );
    }

    /// 매칭을 끊는다 (Sec. 8.4.9.2 T16). 그런 reader가 없었으면 `false`.
    pub fn matched_reader_remove(&mut self, reader: Guid) -> bool {
        self.matched_readers.remove(&guid_key(reader)).is_some()
    }

    pub fn matched_readers(&self) -> impl Iterator<Item = Guid> + '_ {
        self.matched_readers
            .values()
            .map(|p| p.config.remote_reader_guid)
    }

    /// 모든 매칭된 reader가 `seq`를 확인했는가 (Sec. 8.4.7.4 is_acked_by_all).
    /// 그러면 호출한 쪽은 그 change를 HistoryCache에서 지워도 된다 (Sec. 8.4.2.3).
    pub fn is_acked_by_all(&self, seq: SequenceNumber) -> bool {
        self.matched_readers
            .values()
            .all(|proxy| proxy.acked >= seq)
    }

    /// 매칭된 reader가 받은 ACKNACK을 반영한다 (Sec. 8.4.9.2 T8, T10).
    ///
    /// `receiver`는 이 ACKNACK이 든 메시지의 Receiver 상태다. 보낸 reader는
    /// `{sourceGuidPrefix, readerId}`, 대상 writer는 `{destGuidPrefix, writerId}`다 (Sec. 8.3.8.1).
    pub fn handle_acknack(
        &mut self,
        now: Duration,
        receiver: &Receiver,
        acknack: &AckNack,
    ) -> Result<(), Ignored> {
        let state = reader_sn_state_for_interop(acknack).ok_or(Ignored::Invalid)?;
        if receiver.dest_guid(acknack.writer_id) != self.config.guid {
            return Err(Ignored::NotForThisEndpoint);
        }
        let last_change_sn = self.last_change_sn;
        let config = self.config;
        let proxy = self
            .matched_readers
            .get_mut(&guid_key(receiver.source_guid(acknack.reader_id)))
            .ok_or(Ignored::UnknownRemote)?;
        // RTPS 2.5 Sec. 8.4.15.7: Count가 커지지 않은 ACKNACK은 같은 ACKNACK의 중복이다.
        if !count_is_newer(acknack.count, proxy.last_acknack_count) {
            return Err(Ignored::OldCount);
        }
        proxy.last_acknack_count = Some(acknack.count);

        // T8: acked_changes_set(readerSNState.base - 1). 쓰지도 않은 번호까지 확인할 수는 없다.
        let state = &state;
        let acked = SequenceNumber((state.base().0 - 1).min(last_change_sn.0));
        if acked > proxy.acked {
            proxy.acked = acked;
            proxy.requested = proxy.requested.split_off(&SequenceNumber(acked.0 + 1));
            proxy.last_sent = proxy.last_sent.split_off(&SequenceNumber(acked.0 + 1));
        }
        // T8: requested_changes_set(readerSNState.set).
        for seq in state.iter() {
            if seq > last_change_sn || seq <= proxy.acked {
                continue;
            }
            let too_soon = proxy
                .last_sent
                .get(&seq)
                .is_some_and(|sent| now < *sent + config.nack_suppression_duration);
            if !too_soon {
                proxy.requested.insert(seq);
            }
        }
        // T9: 요청이 있으면 must_repair. 이미 must_repair면 T10이라 시각을 다시 잡지 않는다.
        if !proxy.requested.is_empty() && proxy.repair_at.is_none() {
            proxy.repair_at = Some(now + config.nack_response_delay);
        }
        // Sec. 8.3.8.1: F 플래그가 없으면 reader는 HEARTBEAT를 기다린다.
        if !acknack.final_flag && proxy.heartbeat_due.is_none() {
            proxy.heartbeat_due = Some(true);
        }
        Ok(())
    }

    /// 다음에 `poll`을 불러야 하는 시각. 이미 지났으면 (`Duration::ZERO` 포함) 바로 부른다.
    /// 할 일이 없으면 `None`.
    pub fn next_deadline(&self) -> Option<Duration> {
        let mut deadline = self.next_heartbeat;
        for proxy in self.matched_readers.values() {
            if proxy.heartbeat_due.is_some() || proxy.highest_sent < self.last_change_sn {
                return Some(Duration::ZERO);
            }
            deadline = earliest(deadline, proxy.repair_at);
        }
        deadline
    }

    /// `now`까지 할 일을 하고 보낼 서브메시지를 돌려준다. reader마다 [`Transmit`] 하나다.
    ///
    /// 한 reader에게 나가는 순서: 재전송 (T12, 요청받은 번호 순서의 DATA와 GAP), 새 change
    /// (T4), HEARTBEAT. DATA를 보냈으면 HEARTBEAT를 뒤에 붙여 확인을 요청한다
    /// (Sec. 8.4.15.4 piggyback).
    pub fn poll<'c, H: WriterHistory>(&mut self, now: Duration, cache: &'c H) -> Vec<Transmit<'c>> {
        let periodic_due = self.next_heartbeat.is_some_and(|at| at <= now);
        let mut transmits = Vec::new();
        let writer_id = self.config.guid.entity_id;
        let last_change_sn = self.last_change_sn;
        let suppression = self.config.nack_suppression_duration;

        for proxy in self.matched_readers.values_mut() {
            let reader_id = proxy.config.remote_reader_guid.entity_id;
            let mut out = Vec::new();
            let mut sent_data = false;

            // T11 -> T12: nackResponseDelay가 지났으면 요청받은 change를 다시 보낸다.
            if proxy.repair_at.is_some_and(|at| at <= now) {
                proxy.repair_at = None;
                let mut gap = GapRun::default();
                for seq in std::mem::take(&mut proxy.requested) {
                    let change = (seq >= proxy.first_relevant)
                        .then(|| cache.get_change(seq))
                        .flatten();
                    match change {
                        Some(change) => {
                            gap.flush(&mut out, reader_id, writer_id);
                            out.push(data(reader_id, writer_id, change));
                            if suppression > Duration::ZERO {
                                proxy.last_sent.insert(seq, now);
                            }
                        }
                        // HistoryCache에 없거나 이 reader와 상관없는 change는 GAP으로 알린다.
                        None => gap.push(seq, &mut out, reader_id, writer_id),
                    }
                }
                gap.flush(&mut out, reader_id, writer_id);
                // 재전송 뒤에는 HEARTBEAT로 다시 확인을 받는다.
                sent_data = true;
            }

            // T4: 아직 보내지 않은 change를 순서대로 보낸다.
            while let Some(seq) = cache
                .next_after(proxy.highest_sent)
                .filter(|seq| *seq <= last_change_sn)
            {
                if seq.0 > proxy.highest_sent.0 + 1 {
                    // 사이의 번호는 HistoryCache에서 이미 지웠다 (예: KEEP_LAST).
                    out.push(gap_range(
                        reader_id,
                        writer_id,
                        SequenceNumber(proxy.highest_sent.0 + 1),
                        SequenceNumber(seq.0 - 1),
                    ));
                }
                if let Some(change) = cache.get_change(seq) {
                    out.push(data(reader_id, writer_id, change));
                    if suppression > Duration::ZERO {
                        proxy.last_sent.insert(seq, now);
                    }
                    sent_data = true;
                }
                proxy.highest_sent = seq;
            }
            // 남은 번호는 HistoryCache에 없다. 보낼 것이 없으므로 보낸 것으로 친다.
            // reader는 HEARTBEAT의 firstSN이나 재전송 요청에 대한 GAP으로 알게 된다.
            proxy.highest_sent = proxy.highest_sent.max(last_change_sn);

            // HEARTBEAT: DATA 뒤 piggyback, 매칭 직후나 ACKNACK의 요청, 주기 (T7).
            let unacked = proxy.unacked_changes(last_change_sn);
            let wants_ack = sent_data || (periodic_due && unacked);
            let heartbeat = match (wants_ack, proxy.heartbeat_due.take()) {
                (true, _) => Some(false),
                (false, Some(may_be_final)) => Some(may_be_final && !unacked),
                (false, None) => None,
            };
            if let Some(final_flag) = heartbeat {
                self.heartbeat_count = self.heartbeat_count.wrapping_add(1);
                out.push(Submessage::Heartbeat(heartbeat_for(
                    proxy,
                    cache,
                    writer_id,
                    last_change_sn,
                    final_flag,
                    self.heartbeat_count,
                )));
            }

            if !out.is_empty() {
                transmits.push(Transmit {
                    to: proxy.config.remote_reader_guid,
                    locators: proxy.locators(),
                    submessages: out,
                });
            }
        }

        // T5 / T6 / T7: 확인받지 못한 reader가 있는 동안만 주기 HEARTBEAT를 건다.
        let any_unacked = self
            .matched_readers
            .values()
            .any(|proxy| proxy.unacked_changes(last_change_sn));
        self.next_heartbeat = match (any_unacked, self.next_heartbeat) {
            (false, _) => None,
            (true, Some(at)) if at > now => Some(at),
            (true, _) => Some(now + self.config.heartbeat_period),
        };
        transmits
    }
}

/// writer가 처리할 readerSNState. 처리하지 않을 ACKNACK이면 `None`.
///
/// RTPS 2.5 Sec. 8.3.5.5와 9.4.2.6은 bitmapBase >= 1을 요구하고, 그렇지 않은 ACKNACK은
/// 무효다 (Sec. 8.3.8.1). 이 규칙을 하나만 넓힌다: bitmapBase 0, numBits 0 (`0/0`)은
/// "아무것도 받지 않았고 아무것도 요청하지 않는다", 곧 `1/0`으로 읽는다.
/// 왜: Fast DDS 3.6.1 reader는 매칭 직후 ACKNACK을 `0/0`으로 보낸다
/// (WriterProxy.cpp 514 `SequenceNumberSet_t sns(SequenceNumber_t(0, 0))`). Cyclone DDS
/// `f2aaccb4`도 이것만 base 1로 고쳐 받는다 (ddsi_receive.c 165-174, eProsima / RTI /
/// TwinOaks가 보낸 것으로 한정). mdds는 벤더로 한정하지 않는다.
/// 그 밖의 무효 상태는 그대로 무시한다. bitmapBase 0에 비트가 있거나 bitmapBase가 음수인
/// 상태를 Cyclone은 malformed로 버리고 (같은 곳 173-174), 그런 상태를 보내는 구현을 확인하지
/// 못했다.
fn reader_sn_state_for_interop(acknack: &AckNack) -> Option<SequenceNumberSet> {
    let state = acknack.reader_sn_state;
    if acknack.is_valid() {
        Some(state)
    } else if state.base() == SequenceNumber(0) && state.num_bits() == 0 {
        Some(SequenceNumberSet::new(SequenceNumber(1)))
    } else {
        None
    }
}

/// reader 하나에게 보내는 HEARTBEAT (Sec. 8.4.9.2 T7, Sec. 8.3.8.6).
///
/// firstSN은 그 reader에게 의미 있는 change 가운데 HistoryCache에 남은 가장 작은 번호다.
/// 남은 것이 없으면 다음에 쓸 번호 (lastSN + 1). lastSN은 writer가 쓴 가장 큰 번호다.
/// reader마다 firstSN이 다를 수 있어서 readerId에 그 reader를 적는다.
fn heartbeat_for<H: WriterHistory>(
    proxy: &ReaderProxy,
    cache: &H,
    writer_id: crate::types::EntityId,
    last_change_sn: SequenceNumber,
    final_flag: bool,
    count: Count,
) -> Heartbeat {
    let first_sn = cache
        .next_after(SequenceNumber(proxy.first_relevant.0 - 1))
        .filter(|seq| *seq <= last_change_sn)
        .unwrap_or(SequenceNumber(last_change_sn.0 + 1));
    Heartbeat {
        endianness: super::ENDIANNESS,
        final_flag,
        liveliness_flag: false,
        reader_id: proxy.config.remote_reader_guid.entity_id,
        writer_id,
        first_sn,
        last_sn: last_change_sn,
        count,
    }
}

fn data<'c>(
    reader_id: crate::types::EntityId,
    writer_id: crate::types::EntityId,
    change: &'c CacheChange,
) -> Submessage<'c> {
    Submessage::Data(Data {
        endianness: ENDIANNESS,
        non_standard_payload: false,
        reader_id,
        writer_id,
        writer_sn: change.sequence_number,
        inline_qos: None,
        payload: Some(SerializedPayload::Data(&change.data_value)),
    })
}

/// `first..=last`를 알리는 GAP 하나 (Sec. 8.3.8.4: gapStart부터 gapList.bitmapBase - 1까지).
fn gap_range<'c>(
    reader_id: crate::types::EntityId,
    writer_id: crate::types::EntityId,
    first: SequenceNumber,
    last: SequenceNumber,
) -> Submessage<'c> {
    Submessage::Gap(Gap {
        endianness: ENDIANNESS,
        reader_id,
        writer_id,
        gap_start: first,
        gap_list: SequenceNumberSet::new(SequenceNumber(last.0 + 1)),
    })
}

/// 연속한 번호를 GAP 하나로 묶는다 (Sec. 8.4.15.2).
#[derive(Default)]
struct GapRun {
    run: Option<(SequenceNumber, SequenceNumber)>,
}

impl GapRun {
    fn push<'c>(
        &mut self,
        seq: SequenceNumber,
        out: &mut Vec<Submessage<'c>>,
        reader_id: crate::types::EntityId,
        writer_id: crate::types::EntityId,
    ) {
        match &mut self.run {
            Some((_, last)) if last.0 + 1 == seq.0 => *last = seq,
            _ => {
                self.flush(out, reader_id, writer_id);
                self.run = Some((seq, seq));
            }
        }
    }

    fn flush<'c>(
        &mut self,
        out: &mut Vec<Submessage<'c>>,
        reader_id: crate::types::EntityId,
        writer_id: crate::types::EntityId,
    ) {
        if let Some((first, last)) = self.run.take() {
            out.push(gap_range(reader_id, writer_id, first, last));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::history::HistoryCache;
    use crate::reliable::test_util::{READER, READER_PREFIX, WRITER, WRITER_PREFIX, ms, receiver};

    fn writer() -> StatefulWriter {
        StatefulWriter::new(WriterConfig::new(WRITER))
    }

    fn proxy(durability: ReaderDurability) -> ReaderProxyConfig {
        ReaderProxyConfig {
            remote_reader_guid: READER,
            unicast_locator_list: vec![Locator::udpv4([172, 28, 0, 11].into(), 7411)],
            multicast_locator_list: Vec::new(),
            durability,
        }
    }

    fn write(w: &mut StatefulWriter, cache: &mut HistoryCache) -> SequenceNumber {
        let change = w.new_change(vec![0, 1, 0, 0]);
        let seq = change.sequence_number;
        cache.add_change(change);
        seq
    }

    fn acknack(base: i64, missing: &[i64], count: Count, final_flag: bool) -> AckNack {
        let mut set = SequenceNumberSet::new(SequenceNumber(base));
        for seq in missing {
            assert!(set.insert(SequenceNumber(*seq)));
        }
        AckNack {
            endianness: ENDIANNESS,
            final_flag,
            reader_id: READER.entity_id,
            writer_id: WRITER.entity_id,
            reader_sn_state: set,
            count,
        }
    }

    fn ack(w: &mut StatefulWriter, now: Duration, a: &AckNack) -> Result<(), Ignored> {
        w.handle_acknack(now, &receiver(READER_PREFIX, WRITER_PREFIX), a)
    }

    /// 보낸 서브메시지를 `DATA 3`, `GAP 1-2`, `HB 1-3 F`처럼 짧게 적는다.
    fn summary(transmits: &[Transmit<'_>]) -> Vec<String> {
        transmits
            .iter()
            .flat_map(|t| t.submessages.iter())
            .map(|s| match s {
                Submessage::Data(d) => format!("DATA {}", d.writer_sn.0),
                Submessage::Gap(g) => format!("GAP {}-{}", g.gap_start.0, g.gap_list.base().0 - 1),
                Submessage::Heartbeat(h) => format!(
                    "HB {}-{}{}",
                    h.first_sn.0,
                    h.last_sn.0,
                    if h.final_flag { " F" } else { "" }
                ),
                other => format!("{other:?}"),
            })
            .collect()
    }

    #[test]
    fn volatile_reader_gets_heartbeat_that_skips_changes_written_before_matching() {
        // reliable-cyclone-pub 48: seq 1-11을 쓴 뒤 매칭한 reader에게 HB 12-11.
        let mut w = writer();
        let mut cache = HistoryCache::new();
        for _ in 0..11 {
            write(&mut w, &mut cache);
        }
        w.matched_reader_add(proxy(ReaderDurability::Volatile));
        assert_eq!(w.next_deadline(), Some(Duration::ZERO));
        let out = w.poll(ms(0), &cache);
        assert_eq!(summary(&out), ["HB 12-11"]);
        assert_eq!(out[0].to, READER);
        assert_eq!(out[0].locators.len(), 1);
        // 확인받을 것이 없으므로 타이머도 없다.
        assert_eq!(w.next_deadline(), None);
    }

    #[test]
    fn transient_local_reader_gets_the_history() {
        let mut w = writer();
        let mut cache = HistoryCache::new();
        write(&mut w, &mut cache);
        write(&mut w, &mut cache);
        w.matched_reader_add(proxy(ReaderDurability::TransientLocal));
        assert_eq!(
            summary(&w.poll(ms(0), &cache)),
            ["DATA 1", "DATA 2", "HB 1-2"]
        );
    }

    #[test]
    fn new_change_is_pushed_with_a_piggybacked_heartbeat() {
        let mut w = writer();
        let mut cache = HistoryCache::new();
        w.matched_reader_add(proxy(ReaderDurability::Volatile));
        assert_eq!(summary(&w.poll(ms(0), &cache)), ["HB 1-0"]);
        write(&mut w, &mut cache);
        assert_eq!(w.next_deadline(), Some(Duration::ZERO));
        assert_eq!(summary(&w.poll(ms(1), &cache)), ["DATA 1", "HB 1-1"]);
        // 확인받지 못한 change가 있으니 주기 HEARTBEAT가 걸린다.
        assert_eq!(
            w.next_deadline(),
            Some(ms(1) + WriterConfig::DEFAULT_HEARTBEAT_PERIOD)
        );
    }

    #[test]
    fn periodic_heartbeat_repeats_until_everything_is_acknowledged() {
        let mut w = writer();
        let mut cache = HistoryCache::new();
        w.matched_reader_add(proxy(ReaderDurability::Volatile));
        write(&mut w, &mut cache);
        w.poll(ms(0), &cache);
        let period = WriterConfig::DEFAULT_HEARTBEAT_PERIOD;
        assert!(w.poll(period - ms(1), &cache).is_empty());
        assert_eq!(summary(&w.poll(period, &cache)), ["HB 1-1"]);
        assert_eq!(w.next_deadline(), Some(period * 2));
        assert_eq!(ack(&mut w, period, &acknack(2, &[], 1, true)), Ok(()));
        assert!(w.is_acked_by_all(SequenceNumber(1)));
        assert!(w.poll(period * 2, &cache).is_empty());
        assert_eq!(w.next_deadline(), None);
    }

    #[test]
    fn requested_change_is_resent_after_nack_response_delay() {
        let mut w = writer();
        let mut cache = HistoryCache::new();
        w.matched_reader_add(proxy(ReaderDurability::Volatile));
        for _ in 0..3 {
            write(&mut w, &mut cache);
        }
        w.poll(ms(0), &cache);
        // 2를 받지 못했다: 1까지 확인, 2 요청.
        assert_eq!(ack(&mut w, ms(10), &acknack(2, &[2], 1, true)), Ok(()));
        let delay = WriterConfig::DEFAULT_NACK_RESPONSE_DELAY;
        assert_eq!(w.next_deadline(), Some(ms(10) + delay));
        assert!(w.poll(ms(10) + delay - ms(1), &cache).is_empty());
        let out = w.poll(ms(10) + delay, &cache);
        assert_eq!(summary(&out), ["DATA 2", "HB 1-3"]);
        // 재전송 DATA는 그 reader를 가리킨다.
        let Submessage::Data(data) = &out[0].submessages[0] else {
            unreachable!()
        };
        assert_eq!(data.reader_id, READER.entity_id);
    }

    #[test]
    fn requested_changes_no_longer_in_the_cache_become_one_gap() {
        let mut w = writer();
        let mut cache = HistoryCache::new();
        w.matched_reader_add(proxy(ReaderDurability::Volatile));
        for _ in 0..5 {
            write(&mut w, &mut cache);
        }
        w.poll(ms(0), &cache);
        cache.remove_change(w.guid(), SequenceNumber(2));
        cache.remove_change(w.guid(), SequenceNumber(3));
        assert_eq!(ack(&mut w, ms(0), &acknack(2, &[2, 3, 4], 1, true)), Ok(()));
        let out = w.poll(WriterConfig::DEFAULT_NACK_RESPONSE_DELAY, &cache);
        assert_eq!(summary(&out), ["GAP 2-3", "DATA 4", "HB 1-5"]);
    }

    #[test]
    fn changes_removed_before_sending_are_announced_with_a_gap() {
        let mut w = writer();
        let mut cache = HistoryCache::new();
        w.matched_reader_add(proxy(ReaderDurability::Volatile));
        w.poll(ms(0), &cache);
        for _ in 0..3 {
            write(&mut w, &mut cache);
        }
        // KEEP_LAST 1이라면 1, 2는 보내기 전에 지워진다.
        cache.remove_change(w.guid(), SequenceNumber(1));
        cache.remove_change(w.guid(), SequenceNumber(2));
        assert_eq!(
            summary(&w.poll(ms(1), &cache)),
            ["GAP 1-2", "DATA 3", "HB 3-3"]
        );
    }

    #[test]
    fn fast_dds_preemptive_acknack_0_0_is_read_as_1_0() {
        // Fast DDS의 매칭 직후 ACKNACK (reliable-cyclone-pub 33): 0/0, F 없음.
        let mut w = writer();
        let mut cache = HistoryCache::new();
        write(&mut w, &mut cache);
        w.matched_reader_add(proxy(ReaderDurability::TransientLocal));
        w.poll(ms(0), &cache);
        assert_eq!(ack(&mut w, ms(1), &acknack(0, &[], 1, false)), Ok(()));
        // 아무것도 확인하지 않았다. F가 없으니 HEARTBEAT로 답한다.
        assert!(!w.is_acked_by_all(SequenceNumber(1)));
        assert_eq!(summary(&w.poll(ms(1), &cache)), ["HB 1-1"]);
    }

    #[test]
    fn other_acknacks_with_invalid_bitmap_base_are_ignored() {
        let mut w = writer();
        w.matched_reader_add(proxy(ReaderDurability::Volatile));
        // bitmapBase 0에 비트가 있는 것, bitmapBase가 음수인 것.
        assert_eq!(
            ack(&mut w, ms(0), &acknack(0, &[0], 1, false)),
            Err(Ignored::Invalid)
        );
        assert_eq!(
            ack(&mut w, ms(0), &acknack(-1, &[], 2, false)),
            Err(Ignored::Invalid)
        );
    }

    #[test]
    fn acknack_from_unknown_reader_or_for_another_writer_is_ignored() {
        let mut w = writer();
        assert_eq!(
            ack(&mut w, ms(0), &acknack(1, &[], 1, false)),
            Err(Ignored::UnknownRemote)
        );
        let mut other = acknack(1, &[], 1, false);
        other.writer_id = crate::types::EntityId([0, 0, 9, 0x02]);
        assert_eq!(ack(&mut w, ms(0), &other), Err(Ignored::NotForThisEndpoint));
    }

    #[test]
    fn acknack_with_old_count_is_ignored() {
        let mut w = writer();
        w.matched_reader_add(proxy(ReaderDurability::Volatile));
        assert_eq!(ack(&mut w, ms(0), &acknack(1, &[], 5, true)), Ok(()));
        assert_eq!(
            ack(&mut w, ms(0), &acknack(1, &[], 5, true)),
            Err(Ignored::OldCount)
        );
        assert_eq!(
            ack(&mut w, ms(0), &acknack(1, &[], 4, true)),
            Err(Ignored::OldCount)
        );
        assert_eq!(ack(&mut w, ms(0), &acknack(1, &[], 6, true)), Ok(()));
    }

    #[test]
    fn non_final_acknack_is_answered_with_a_heartbeat() {
        // Cyclone reader의 매칭 직후 ACKNACK (reliable-fastdds-pub 20): 1/0, F 없음.
        let mut w = writer();
        let cache = HistoryCache::new();
        w.matched_reader_add(proxy(ReaderDurability::Volatile));
        w.poll(ms(0), &cache);
        assert_eq!(ack(&mut w, ms(5), &acknack(1, &[], 0, false)), Ok(()));
        // 확인받을 것이 없으므로 응답이 필요 없는 HEARTBEAT (F)다.
        assert_eq!(summary(&w.poll(ms(5), &cache)), ["HB 1-0 F"]);
    }

    #[test]
    fn acknack_cannot_acknowledge_changes_not_yet_written() {
        let mut w = writer();
        let mut cache = HistoryCache::new();
        w.matched_reader_add(proxy(ReaderDurability::Volatile));
        write(&mut w, &mut cache);
        w.poll(ms(0), &cache);
        assert_eq!(ack(&mut w, ms(1), &acknack(100, &[], 1, true)), Ok(()));
        assert!(w.is_acked_by_all(SequenceNumber(1)));
        let seq = write(&mut w, &mut cache);
        assert!(!w.is_acked_by_all(seq));
    }

    #[test]
    fn nack_suppression_ignores_requests_that_arrive_too_soon() {
        let mut config = WriterConfig::new(WRITER);
        config.nack_suppression_duration = ms(50);
        let mut w = StatefulWriter::new(config);
        let mut cache = HistoryCache::new();
        w.matched_reader_add(proxy(ReaderDurability::Volatile));
        write(&mut w, &mut cache);
        w.poll(ms(0), &cache);
        assert_eq!(ack(&mut w, ms(10), &acknack(1, &[1], 1, true)), Ok(()));
        assert_eq!(
            w.next_deadline(),
            Some(WriterConfig::DEFAULT_HEARTBEAT_PERIOD)
        );
        assert_eq!(ack(&mut w, ms(60), &acknack(1, &[1], 2, true)), Ok(()));
        assert_eq!(w.next_deadline(), Some(ms(60) + config.nack_response_delay));
    }

    #[test]
    fn removed_reader_no_longer_holds_back_acknowledgement() {
        let mut w = writer();
        let mut cache = HistoryCache::new();
        w.matched_reader_add(proxy(ReaderDurability::Volatile));
        let seq = write(&mut w, &mut cache);
        assert!(!w.is_acked_by_all(seq));
        assert!(w.matched_reader_remove(READER));
        assert!(w.is_acked_by_all(seq));
        assert!(w.poll(ms(0), &cache).is_empty());
    }
}
