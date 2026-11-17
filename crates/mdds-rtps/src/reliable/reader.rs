//! Reliable StatefulReader (RTPS 2.5 Sec. 8.4.10.3, 8.4.10.4, 8.4.12.2).
//!
//! 매칭된 writer마다 WriterProxy 하나를 두고 그 writer의 번호마다 상태를 추적한다
//! (Sec. 8.4.10.5 ChangeFromWriter: UNKNOWN, MISSING, RECEIVED, NOT_AVAILABLE).
//! 모든 번호를 따로 저장하지 않고 다음처럼 나타낸다 (Sec. 8.4.15.1의 권고).
//! - `available_max` 이하: 모두 RECEIVED 또는 NOT_AVAILABLE. 이미 전달했다.
//! - `received`: `available_max`보다 큰데 먼저 도착한 change (순서를 기다린다).
//! - `not_available`: `available_max`보다 큰데 GAP으로 받지 않기로 한 번호의 구간.
//! - `last_available` 이하의 나머지: MISSING. 그보다 큰 나머지: UNKNOWN.

use core::time::Duration;
use std::collections::BTreeMap;

use super::chapter8_stand_in::CacheChange;
use super::{ENDIANNESS, Ignored, Transmit, count_is_newer, earliest, guid_key};
use crate::receiver::Receiver;
use crate::submessage::{AckNack, Count, Data, Gap, Heartbeat, Submessage};
use crate::types::{EntityId, Guid, Locator, SequenceNumber, SequenceNumberSet};

/// reader의 시간 매개변수 (RTPS 2.5 Sec. 8.4.10.1 Table 8.67).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ReaderConfig {
    pub guid: Guid,
    /// HEARTBEAT를 받고 ACKNACK을 보내기 전에 기다리는 시간.
    pub heartbeat_response_delay: Duration,
    /// 앞 HEARTBEAT를 받은 뒤 이 시간 안에 온 HEARTBEAT는 무시한다.
    pub heartbeat_suppression_duration: Duration,
}

impl ReaderConfig {
    /// RTPS 2.5 Sec. 8.4.10.1 "Default Timing-Related Values": 500 ms.
    pub const DEFAULT_HEARTBEAT_RESPONSE_DELAY: Duration = Duration::from_millis(500);
    /// RTPS 2.5 Sec. 8.4.10.1 "Default Timing-Related Values": 0.
    pub const DEFAULT_HEARTBEAT_SUPPRESSION_DURATION: Duration = Duration::ZERO;

    pub const fn new(guid: Guid) -> Self {
        ReaderConfig {
            guid,
            heartbeat_response_delay: Self::DEFAULT_HEARTBEAT_RESPONSE_DELAY,
            heartbeat_suppression_duration: Self::DEFAULT_HEARTBEAT_SUPPRESSION_DURATION,
        }
    }
}

/// 디스커버리가 알려 주는 매칭된 writer의 정보 (RTPS 2.5 Sec. 8.4.12.2 Transition T1).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WriterProxyConfig {
    pub remote_writer_guid: Guid,
    pub unicast_locator_list: Vec<Locator>,
    pub multicast_locator_list: Vec<Locator>,
}

/// 매칭된 writer 하나에 대한 reader의 상태 (RTPS 2.5 Sec. 8.4.10.4).
#[derive(Debug, Clone)]
struct WriterProxy {
    config: WriterProxyConfig,
    /// available_changes_max: 이 번호까지는 모두 RECEIVED 또는 NOT_AVAILABLE이다.
    available_max: SequenceNumber,
    /// HEARTBEAT의 lastSN 가운데 가장 큰 것. 이 번호까지는 writer가 썼다.
    last_available: SequenceNumber,
    /// RECEIVED이지만 앞 번호를 기다리는 change.
    received: BTreeMap<SequenceNumber, CacheChange>,
    /// NOT_AVAILABLE인 구간 `start -> end` (양 끝 포함). `available_max`보다 큰 것만 둔다.
    not_available: BTreeMap<SequenceNumber, SequenceNumber>,
    last_heartbeat_count: Option<Count>,
    last_heartbeat_at: Option<Duration>,
    /// must_send_ack 상태에서 ACKNACK을 보낼 시각 (Sec. 8.4.12.2 T5).
    ack_at: Option<Duration>,
    /// 이 writer에게 보낸 ACKNACK의 Count.
    acknack_count: Count,
}

impl WriterProxy {
    fn new(config: WriterProxyConfig) -> Self {
        WriterProxy {
            config,
            available_max: SequenceNumber(0),
            last_available: SequenceNumber(0),
            received: BTreeMap::new(),
            not_available: BTreeMap::new(),
            last_heartbeat_count: None,
            last_heartbeat_at: None,
            ack_at: None,
            acknack_count: 0,
        }
    }

    fn is_not_available(&self, seq: SequenceNumber) -> Option<SequenceNumber> {
        self.not_available
            .range(..=seq)
            .next_back()
            .and_then(|(_, end)| (*end >= seq).then_some(*end))
    }

    /// Sec. 8.4.10.4 missing_changes: writer에 있다고 알려졌지만 받지 못한 번호.
    /// ACKNACK에 실을 수 있는 앞쪽 `limit`개 범위만 본다.
    fn missing_changes(&self, limit: u32) -> impl Iterator<Item = SequenceNumber> + '_ {
        let first = self.available_max.0 + 1;
        let last = self.last_available.0.min(first + i64::from(limit) - 1);
        (first..=last)
            .map(SequenceNumber)
            .filter(|seq| !self.received.contains_key(seq) && self.is_not_available(*seq).is_none())
    }

    fn has_missing_changes(&self) -> bool {
        self.missing_changes(SequenceNumberSet::MAX_BITS)
            .next()
            .is_some()
    }

    /// `first..=last`를 NOT_AVAILABLE로 둔다 (Sec. 8.4.10.4 not_available_change_set,
    /// lost_changes_update). 이미 받은 change는 RECEIVED로 남는다.
    fn mark_not_available(&mut self, first: SequenceNumber, last: SequenceNumber) {
        let first = first.max(SequenceNumber(self.available_max.0 + 1));
        if first > last {
            return;
        }
        // 구간들이 겹치거나 붙지 않게 유지한다: 겹치거나 붙는 구간을 모두 하나로 합친다.
        let (mut start, mut end) = (first, last);
        let touching: Vec<_> = self
            .not_available
            .range(..=SequenceNumber(last.0.saturating_add(1)))
            .filter(|(_, e)| e.0.saturating_add(1) >= first.0)
            .map(|(s, e)| (*s, *e))
            .collect();
        for (s, e) in touching {
            self.not_available.remove(&s);
            start = start.min(s);
            end = end.max(e);
        }
        self.not_available.insert(start, end);
    }

    /// 순서대로 전달할 수 있게 된 change를 꺼내고 `available_max`를 올린다.
    /// Sec. 8.4.10.4 available_changes_max의 조건: 그 번호와 앞 번호가 모두 RECEIVED 또는
    /// NOT_AVAILABLE이어야 DataReader가 볼 수 있다.
    fn deliver(&mut self, out: &mut Vec<CacheChange>) {
        loop {
            let next = SequenceNumber(self.available_max.0 + 1);
            if let Some(change) = self.received.remove(&next) {
                out.push(change);
                self.available_max = next;
            } else if let Some(end) = self.is_not_available(next) {
                // 구간 안에 이미 받은 change가 있으면 그 앞까지만 건너뛴다.
                let stop = self
                    .received
                    .range(next..=end)
                    .next()
                    .map_or(end, |(seq, _)| SequenceNumber(seq.0 - 1));
                self.available_max = stop;
            } else {
                break;
            }
        }
        let floor = SequenceNumber(self.available_max.0 + 1);
        // available_max 아래로 끝나는 구간은 지운다. 걸친 구간은 시작을 올린다.
        let keep = self.not_available.split_off(&floor);
        if let Some((_, end)) = self.not_available.iter().next_back()
            && *end >= floor
        {
            let end = *end;
            self.not_available = keep;
            self.not_available.insert(floor, end);
        } else {
            self.not_available = keep;
        }
        if self.last_available < self.available_max {
            self.last_available = self.available_max;
        }
    }

    fn locators(&self) -> Vec<Locator> {
        if self.config.unicast_locator_list.is_empty() {
            self.config.multicast_locator_list.clone()
        } else {
            self.config.unicast_locator_list.clone()
        }
    }
}

/// Reliable StatefulReader (RTPS 2.5 Sec. 8.4.10.3, 동작은 Sec. 8.4.12.2).
///
/// `handle_*`는 순서대로 전달할 수 있게 된 change를 돌려준다. 같은 writer의 change는 번호
/// 순서대로, 빠짐없이 (받았거나 writer가 없다고 알린 번호를 건너뛰며) 한 번씩 나온다.
#[derive(Debug, Clone)]
pub struct StatefulReader {
    config: ReaderConfig,
    matched_writers: BTreeMap<[u8; 16], WriterProxy>,
}

impl StatefulReader {
    pub fn new(config: ReaderConfig) -> Self {
        StatefulReader {
            config,
            matched_writers: BTreeMap::new(),
        }
    }

    pub const fn config(&self) -> &ReaderConfig {
        &self.config
    }

    pub const fn guid(&self) -> Guid {
        self.config.guid
    }

    /// 매칭된 writer를 더한다 (Sec. 8.4.12.2 T1). 모든 번호는 UNKNOWN에서 시작한다
    /// (Sec. 8.4.10.4).
    pub fn matched_writer_add(&mut self, config: WriterProxyConfig) {
        self.matched_writers.insert(
            guid_key(config.remote_writer_guid),
            WriterProxy::new(config),
        );
    }

    /// 매칭을 끊는다 (Sec. 8.4.12.2 T10). 그런 writer가 없었으면 `false`.
    pub fn matched_writer_remove(&mut self, writer: Guid) -> bool {
        self.matched_writers.remove(&guid_key(writer)).is_some()
    }

    pub fn matched_writers(&self) -> impl Iterator<Item = Guid> + '_ {
        self.matched_writers
            .values()
            .map(|p| p.config.remote_writer_guid)
    }

    /// 그 writer에게서 전달을 마친 가장 큰 번호 (available_changes_max).
    pub fn available_changes_max(&self, writer: Guid) -> Option<SequenceNumber> {
        self.matched_writers
            .get(&guid_key(writer))
            .map(|proxy| proxy.available_max)
    }

    /// 서브메시지가 이 reader에게 왔는지 보고, 보낸 writer의 WriterProxy를 찾는다.
    /// writer는 `{sourceGuidPrefix, writerId}`, reader는 `{destGuidPrefix, readerId}`이고
    /// readerId가 ENTITYID_UNKNOWN이면 그 참가자의 매칭된 reader 모두다 (Sec. 8.3.8.2,
    /// 8.3.8.4, 8.3.8.6).
    fn proxy_for(
        &mut self,
        receiver: &Receiver,
        reader_id: EntityId,
        writer_id: EntityId,
    ) -> Result<&mut WriterProxy, Ignored> {
        let ours = self.config.guid;
        if !receiver.is_for_local_participant()
            || receiver.dest_guid_prefix != ours.prefix
            || (reader_id != EntityId::UNKNOWN && reader_id != ours.entity_id)
        {
            return Err(Ignored::NotForThisEndpoint);
        }
        self.matched_writers
            .get_mut(&guid_key(receiver.source_guid(writer_id)))
            .ok_or(Ignored::UnknownRemote)
    }

    /// DATA를 받는다 (Sec. 8.4.12.2 T8).
    pub fn handle_data(
        &mut self,
        receiver: &Receiver,
        data: &Data<'_>,
    ) -> Result<Vec<CacheChange>, Ignored> {
        // RTPS 2.5 Sec. 8.3.8.2.3
        if !data.is_valid() {
            return Err(Ignored::Invalid);
        }
        let writer_guid = receiver.source_guid(data.writer_id);
        let proxy = self.proxy_for(receiver, data.reader_id, data.writer_id)?;
        let seq = data.writer_sn;
        // 이미 받았거나 NOT_AVAILABLE로 정한 번호는 다시 받지 않는다.
        if seq <= proxy.available_max || proxy.received.contains_key(&seq) {
            return Err(Ignored::Duplicate);
        }
        // T8: received_change_set. key만 실린 DATA와 페이로드 없는 DATA도 change다.
        let bytes = data.payload.map(|p| p.bytes().to_vec()).unwrap_or_default();
        proxy.received.insert(
            seq,
            CacheChange {
                writer_guid,
                sequence_number: seq,
                data: bytes,
            },
        );
        let mut out = Vec::new();
        proxy.deliver(&mut out);
        Ok(out)
    }

    /// GAP을 받는다 (Sec. 8.4.12.2 T9, Sec. 8.4.10.4 not_available_change_set).
    pub fn handle_gap(
        &mut self,
        receiver: &Receiver,
        gap: &Gap,
    ) -> Result<Vec<CacheChange>, Ignored> {
        // RTPS 2.5 Sec. 8.3.8.4.3
        if !gap.is_valid() {
            return Err(Ignored::Invalid);
        }
        let proxy = self.proxy_for(receiver, gap.reader_id, gap.writer_id)?;
        // Gap::sequence_number_set: gapStart..=gapList.base - 1과 gapList에 든 번호.
        let before_base = SequenceNumber(gap.gap_list.base().0 - 1);
        proxy.mark_not_available(gap.gap_start, before_base);
        for seq in gap.gap_list.iter() {
            proxy.mark_not_available(seq, seq);
        }
        let mut out = Vec::new();
        proxy.deliver(&mut out);
        Ok(out)
    }

    /// HEARTBEAT를 받는다 (Sec. 8.4.12.2 T2 ~ T4, T7).
    pub fn handle_heartbeat(
        &mut self,
        now: Duration,
        receiver: &Receiver,
        heartbeat: &Heartbeat,
    ) -> Result<Vec<CacheChange>, Ignored> {
        // RTPS 2.5 Sec. 8.3.8.6.3
        if !heartbeat.is_valid() {
            return Err(Ignored::Invalid);
        }
        let config = self.config;
        let proxy = self.proxy_for(receiver, heartbeat.reader_id, heartbeat.writer_id)?;
        // RTPS 2.5 Sec. 8.4.15.7: Count가 커지지 않은 HEARTBEAT는 같은 HEARTBEAT다.
        if !count_is_newer(heartbeat.count, proxy.last_heartbeat_count) {
            return Err(Ignored::OldCount);
        }
        // RTPS 2.5 Sec. 8.4.10.1 heartbeatSuppressionDuration.
        if proxy
            .last_heartbeat_at
            .is_some_and(|at| now < at + config.heartbeat_suppression_duration)
        {
            return Err(Ignored::Suppressed);
        }
        proxy.last_heartbeat_count = Some(heartbeat.count);
        proxy.last_heartbeat_at = Some(now);

        // T7: missing_changes_update(lastSN), lost_changes_update(firstSN).
        proxy.last_available = proxy.last_available.max(heartbeat.last_sn);
        let lost_until = SequenceNumber(heartbeat.first_sn.0 - 1);
        proxy.mark_not_available(SequenceNumber(proxy.available_max.0 + 1), lost_until);
        let mut out = Vec::new();
        proxy.deliver(&mut out);

        // T2 -> must_send_ack 또는 may_send_ack (T3, T4).
        let must_send_ack = if !heartbeat.final_flag {
            true
        } else if !heartbeat.liveliness_flag {
            proxy.has_missing_changes()
        } else {
            false
        };
        if must_send_ack && proxy.ack_at.is_none() {
            proxy.ack_at = Some(now + config.heartbeat_response_delay);
        }
        Ok(out)
    }

    /// 다음에 `poll`을 불러야 하는 시각. 할 일이 없으면 `None`.
    pub fn next_deadline(&self) -> Option<Duration> {
        self.matched_writers
            .values()
            .fold(None, |deadline, proxy| earliest(deadline, proxy.ack_at))
    }

    /// `now`까지 할 일을 하고 보낼 ACKNACK을 돌려준다 (Sec. 8.4.12.2 T5).
    pub fn poll(&mut self, now: Duration) -> Vec<Transmit<'static>> {
        let reader_id = self.config.guid.entity_id;
        let mut transmits = Vec::new();
        for proxy in self.matched_writers.values_mut() {
            if !proxy.ack_at.is_some_and(|at| at <= now) {
                continue;
            }
            proxy.ack_at = None;
            // T5: base = available_changes_max + 1, 집합 = MISSING인 번호. 256개가 넘으면
            // 작은 번호부터 담는다.
            let mut state = SequenceNumberSet::new(SequenceNumber(proxy.available_max.0 + 1));
            for seq in proxy
                .missing_changes(SequenceNumberSet::MAX_BITS)
                .collect::<Vec<_>>()
            {
                state.insert(seq);
            }
            proxy.acknack_count = proxy.acknack_count.wrapping_add(1);
            transmits.push(Transmit {
                to: proxy.config.remote_writer_guid,
                locators: proxy.locators(),
                submessages: vec![Submessage::AckNack(AckNack {
                    endianness: ENDIANNESS,
                    // writer의 HEARTBEAT를 따로 요청하지 않는다.
                    final_flag: true,
                    reader_id,
                    writer_id: proxy.config.remote_writer_guid.entity_id,
                    reader_sn_state: state,
                    count: proxy.acknack_count,
                })],
            });
        }
        transmits
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::reliable::test_util::{READER, READER_PREFIX, WRITER, WRITER_PREFIX, ms, receiver};
    use crate::submessage::SerializedPayload;

    const DELAY: Duration = ReaderConfig::DEFAULT_HEARTBEAT_RESPONSE_DELAY;

    fn reader() -> StatefulReader {
        let mut r = StatefulReader::new(ReaderConfig::new(READER));
        r.matched_writer_add(WriterProxyConfig {
            remote_writer_guid: WRITER,
            unicast_locator_list: vec![Locator::udpv4([172, 28, 0, 10].into(), 7411)],
            multicast_locator_list: Vec::new(),
        });
        r
    }

    fn rx() -> Receiver {
        receiver(WRITER_PREFIX, READER_PREFIX)
    }

    const PAYLOAD: [u8; 4] = [0, 1, 0, 0];

    fn data(seq: i64) -> Data<'static> {
        Data {
            endianness: ENDIANNESS,
            non_standard_payload: false,
            reader_id: EntityId::UNKNOWN,
            writer_id: WRITER.entity_id,
            writer_sn: SequenceNumber(seq),
            inline_qos: None,
            payload: Some(SerializedPayload::Data(&PAYLOAD)),
        }
    }

    fn hb(first: i64, last: i64, count: Count, final_flag: bool) -> Heartbeat {
        Heartbeat {
            endianness: ENDIANNESS,
            final_flag,
            liveliness_flag: false,
            reader_id: EntityId::UNKNOWN,
            writer_id: WRITER.entity_id,
            first_sn: SequenceNumber(first),
            last_sn: SequenceNumber(last),
            count,
        }
    }

    fn gap(start: i64, base: i64, list: &[i64]) -> Gap {
        let mut gap_list = SequenceNumberSet::new(SequenceNumber(base));
        for seq in list {
            gap_list.insert(SequenceNumber(*seq));
        }
        Gap {
            endianness: ENDIANNESS,
            reader_id: EntityId::UNKNOWN,
            writer_id: WRITER.entity_id,
            gap_start: SequenceNumber(start),
            gap_list,
        }
    }

    fn seqs(changes: Result<Vec<CacheChange>, Ignored>) -> Vec<i64> {
        changes
            .unwrap()
            .iter()
            .map(|c| c.sequence_number.0)
            .collect()
    }

    /// 보낸 ACKNACK의 readerSNState를 규격 표기로 (`12/0`, `2/3:101`).
    fn acknacks(transmits: &[Transmit<'_>]) -> Vec<String> {
        transmits
            .iter()
            .flat_map(|t| t.submessages.iter())
            .map(|s| match s {
                Submessage::AckNack(a) => a.reader_sn_state.to_string(),
                other => format!("{other:?}"),
            })
            .collect()
    }

    #[test]
    fn first_heartbeat_tells_the_reader_not_to_wait_for_older_changes() {
        // reliable-cyclone-pub 48 -> 49: HB 12-11에 ACKNACK 12/0.
        let mut r = reader();
        assert_eq!(
            seqs(r.handle_heartbeat(ms(0), &rx(), &hb(12, 11, 1, false))),
            [0; 0]
        );
        assert_eq!(r.next_deadline(), Some(DELAY));
        assert!(r.poll(DELAY - ms(1)).is_empty());
        let out = r.poll(DELAY);
        assert_eq!(acknacks(&out), ["12/0"]);
        assert_eq!(out[0].to, WRITER);
        let Submessage::AckNack(a) = &out[0].submessages[0] else {
            unreachable!()
        };
        assert!(a.final_flag);
        assert_eq!(a.reader_id, READER.entity_id);
        assert_eq!(r.next_deadline(), None);
        // 그 뒤 첫 DATA 12는 바로 전달된다.
        assert_eq!(seqs(r.handle_data(&rx(), &data(12))), [12]);
    }

    #[test]
    fn acknack_bitmap_base_is_never_zero() {
        // 아무것도 받지 않은 reader의 ACKNACK도 1/0이다. 0/0을 보내면 Cyclone은 정해 둔
        // 벤더 (eProsima, RTI, TwinOaks)가 아닌 한 메시지의 나머지와 함께 버린다.
        let mut r = reader();
        r.handle_heartbeat(ms(0), &rx(), &hb(1, 0, 1, false))
            .unwrap();
        let out = r.poll(DELAY);
        let Submessage::AckNack(a) = &out[0].submessages[0] else {
            unreachable!()
        };
        assert_eq!(a.reader_sn_state.to_string(), "1/0");
        assert!(a.is_valid());
    }

    #[test]
    fn data_is_delivered_in_order_and_once() {
        let mut r = reader();
        r.handle_heartbeat(ms(0), &rx(), &hb(1, 0, 1, false))
            .unwrap();
        assert_eq!(seqs(r.handle_data(&rx(), &data(2))), [0; 0]);
        assert_eq!(seqs(r.handle_data(&rx(), &data(3))), [0; 0]);
        assert_eq!(seqs(r.handle_data(&rx(), &data(1))), [1, 2, 3]);
        assert_eq!(r.handle_data(&rx(), &data(2)), Err(Ignored::Duplicate));
        assert_eq!(r.available_changes_max(WRITER), Some(SequenceNumber(3)));
    }

    #[test]
    fn heartbeat_reveals_missing_changes_and_reader_asks_for_them() {
        let mut r = reader();
        r.handle_heartbeat(ms(0), &rx(), &hb(1, 0, 1, false))
            .unwrap();
        r.poll(DELAY);
        r.handle_data(&rx(), &data(1)).unwrap();
        r.handle_data(&rx(), &data(3)).unwrap();
        // F가 있어도 빠진 것이 있으면 답한다 (Sec. 8.4.2.3).
        r.handle_heartbeat(ms(1000), &rx(), &hb(1, 5, 2, true))
            .unwrap();
        assert_eq!(acknacks(&r.poll(ms(1000) + DELAY)), ["2/4:1011"]);
    }

    #[test]
    fn final_heartbeat_with_nothing_missing_needs_no_answer() {
        let mut r = reader();
        r.handle_heartbeat(ms(0), &rx(), &hb(1, 0, 1, true))
            .unwrap();
        assert_eq!(r.next_deadline(), None);
        r.handle_data(&rx(), &data(1)).unwrap();
        r.handle_heartbeat(ms(1), &rx(), &hb(1, 1, 2, true))
            .unwrap();
        assert_eq!(r.next_deadline(), None);
    }

    #[test]
    fn liveliness_heartbeat_with_final_flag_needs_no_answer() {
        let mut r = reader();
        let mut h = hb(1, 3, 1, true);
        h.liveliness_flag = true;
        r.handle_heartbeat(ms(0), &rx(), &h).unwrap();
        assert_eq!(r.next_deadline(), None);
    }

    #[test]
    fn gap_lets_delivery_skip_changes_the_writer_will_not_send() {
        let mut r = reader();
        r.handle_heartbeat(ms(0), &rx(), &hb(1, 0, 1, false))
            .unwrap();
        assert_eq!(seqs(r.handle_data(&rx(), &data(4))), [0; 0]);
        assert_eq!(seqs(r.handle_data(&rx(), &data(6))), [0; 0]);
        // 1-3 구간과 목록의 5.
        assert_eq!(seqs(r.handle_gap(&rx(), &gap(1, 4, &[5]))), [4, 6]);
    }

    #[test]
    fn overlapping_gaps_are_merged() {
        let mut r = reader();
        r.handle_heartbeat(ms(0), &rx(), &hb(1, 0, 1, false))
            .unwrap();
        assert_eq!(seqs(r.handle_data(&rx(), &data(12))), [0; 0]);
        r.handle_gap(&rx(), &gap(3, 5, &[])).unwrap();
        r.handle_gap(&rx(), &gap(6, 12, &[])).unwrap();
        r.handle_gap(&rx(), &gap(5, 6, &[])).unwrap();
        // 1, 2만 남았다. 2 구간을 덮는 큰 GAP이 와도 앞의 작은 구간과 합쳐진다.
        assert_eq!(seqs(r.handle_gap(&rx(), &gap(1, 8, &[]))), [12]);
    }

    #[test]
    fn heartbeat_first_sn_marks_older_changes_lost() {
        let mut r = reader();
        r.handle_heartbeat(ms(0), &rx(), &hb(1, 0, 1, false))
            .unwrap();
        r.handle_data(&rx(), &data(1)).unwrap();
        assert_eq!(seqs(r.handle_data(&rx(), &data(4))), [0; 0]);
        // writer에는 4부터만 남았다: 2, 3은 더 기다리지 않는다.
        assert_eq!(
            seqs(r.handle_heartbeat(ms(1), &rx(), &hb(4, 4, 2, false))),
            [4]
        );
        assert_eq!(acknacks(&r.poll(ms(1) + DELAY)), ["5/0"]);
    }

    #[test]
    fn heartbeat_with_old_count_or_too_soon_is_ignored() {
        let mut config = ReaderConfig::new(READER);
        config.heartbeat_suppression_duration = ms(100);
        let mut r = StatefulReader::new(config);
        r.matched_writer_add(WriterProxyConfig {
            remote_writer_guid: WRITER,
            unicast_locator_list: Vec::new(),
            multicast_locator_list: Vec::new(),
        });
        r.handle_heartbeat(ms(0), &rx(), &hb(1, 0, 3, false))
            .unwrap();
        assert_eq!(
            r.handle_heartbeat(ms(200), &rx(), &hb(1, 0, 3, false)),
            Err(Ignored::OldCount)
        );
        assert_eq!(
            r.handle_heartbeat(ms(50), &rx(), &hb(1, 0, 4, false)),
            Err(Ignored::Suppressed)
        );
        assert!(
            r.handle_heartbeat(ms(200), &rx(), &hb(1, 0, 4, false))
                .is_ok()
        );
    }

    #[test]
    fn submessages_for_other_readers_or_from_unknown_writers_are_ignored() {
        let mut r = reader();
        let mut other = data(1);
        other.reader_id = EntityId([0, 0, 9, 0x07]);
        assert_eq!(
            r.handle_data(&rx(), &other),
            Err(Ignored::NotForThisEndpoint)
        );
        let mut unknown = data(1);
        unknown.writer_id = EntityId([0, 0, 9, 0x02]);
        assert_eq!(r.handle_data(&rx(), &unknown), Err(Ignored::UnknownRemote));
        let elsewhere = receiver(WRITER_PREFIX, crate::types::GuidPrefix([3; 12]));
        assert_eq!(
            r.handle_data(&elsewhere, &data(1)),
            Err(Ignored::NotForThisEndpoint)
        );
    }

    #[test]
    fn invalid_submessages_are_reported() {
        let mut r = reader();
        assert_eq!(r.handle_data(&rx(), &data(0)), Err(Ignored::Invalid));
        assert_eq!(
            r.handle_heartbeat(ms(0), &rx(), &hb(0, 0, 1, false)),
            Err(Ignored::Invalid)
        );
        assert_eq!(r.handle_gap(&rx(), &gap(0, 1, &[])), Err(Ignored::Invalid));
    }

    #[test]
    fn acknack_carries_at_most_256_missing_changes_from_the_smallest() {
        let mut r = reader();
        r.handle_heartbeat(ms(0), &rx(), &hb(1, 1000, 1, false))
            .unwrap();
        let out = r.poll(DELAY);
        let Submessage::AckNack(a) = &out[0].submessages[0] else {
            unreachable!()
        };
        assert_eq!(a.reader_sn_state.base(), SequenceNumber(1));
        assert_eq!(a.reader_sn_state.num_bits(), 256);
        assert_eq!(a.count, 1);
    }

    #[test]
    fn removed_writer_is_forgotten() {
        let mut r = reader();
        r.handle_heartbeat(ms(0), &rx(), &hb(1, 3, 1, false))
            .unwrap();
        assert!(r.matched_writer_remove(WRITER));
        assert_eq!(r.next_deadline(), None);
        assert_eq!(r.handle_data(&rx(), &data(1)), Err(Ignored::UnknownRemote));
    }
}
