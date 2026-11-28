//! 참가자 하나: UDP 드라이버와 mdds-rtps의 writer / reader, SPDP를 잇는다.
//!
//! chapter8의 최소 API에 chapter9의 참가자 디스커버리 (SPDP)와 chapter10의 reliable writer /
//! reader를 더했다. 엔드포인트 디스커버리 (SEDP)가 없으므로 best-effort writer가 보낼 곳
//! (로케이터)과 reliable 엔드포인트의 매칭 상대는 아직 응용이 직접 넣는다. 엔티티는 번호
//! (handle)로 가리킨다. DCPS의 DataWriter / DataReader API는 chapter11과 chapter14에서 만든다.
//!
//! 스레드를 따로 두지 않는다. 받은 데이터그램 처리, SPDP 공지와 lease 만료는 응용이
//! [`Participant::take`], [`Participant::write`], [`Participant::run_for`]를 부를 때 한다.

use std::collections::VecDeque;
use std::io;
use std::net::Ipv4Addr;
use std::time::{Duration, Instant};

use mdds_cdr::{CdrDeserialize, CdrSerialize, Endianness, from_payload, to_payload};
use mdds_rtps::discovery::{
    BuiltinEndpointSet, DiscoveredParticipant, ParticipantData, Spdp, SpdpConfig, SpdpEvent,
    Transmit, spdp_default_multicast_locator,
};
use mdds_rtps::reliable::{
    self, Ignored, ReaderConfig, ReaderProxyConfig, StatefulReader, StatefulWriter, WriterConfig,
    WriterProxyConfig,
};
use mdds_rtps::{
    BestEffortReader, CacheChange, ChangeKind, DataOutcome, EntityId, Guid, GuidPrefix, Header,
    HistoryCache, Locator, MDDS_VENDOR_ID, Message, OutgoingMessage, ProtocolVersion, Receiver,
    SequenceNumber, StatelessWriter, Submessage, qos,
};

use crate::udp::{UdpConfig, UdpTransport};

/// writer를 가리키는 번호.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct WriterHandle(usize);

/// reader를 가리키는 번호.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct ReaderHandle(usize);

/// reliable writer를 가리키는 번호 (chapter10).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct ReliableWriterHandle(usize);

/// reliable reader를 가리키는 번호 (chapter10).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct ReliableReaderHandle(usize);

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

/// 참가자 디스커버리 (SPDP) 설정 (chapter9).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DiscoveryConfig {
    /// 공지에 싣는 leaseDuration. 이 기간 동안 소식이 없으면 상대가 이 참가자를 지운다.
    pub lease_duration: Duration,
    /// 공지 주기. lease_duration보다 짧아야 한다 (RTPS 2.5 Sec. 8.5.3.1).
    pub resend_period: Duration,
    /// 기본 멀티캐스트 로케이터 말고도 공지를 보낼 유니캐스트 로케이터 (Sec. 8.5.3.1의 미리 정한
    /// 로케이터 목록). 멀티캐스트가 닿지 않는 상대의 메타트래픽 유니캐스트 로케이터를 적는다.
    pub initial_peers: Vec<Locator>,
}

impl Default for DiscoveryConfig {
    /// lease 10초, 공지 3초, 추가 로케이터 없음. 공지 하나를 잃어도 lease 안에 두 번 더 간다.
    fn default() -> Self {
        DiscoveryConfig {
            lease_duration: Duration::from_secs(10),
            resend_period: Duration::from_secs(3),
            initial_peers: Vec::new(),
        }
    }
}

/// 참가자.
#[derive(Debug)]
pub struct Participant {
    guid_prefix: GuidPrefix,
    transport: UdpTransport,
    writers: Vec<StatelessWriter>,
    readers: Vec<(BestEffortReader, ReaderStats)>,
    next_entity_key: u32,
    spdp: Spdp,
    /// `Spdp`에 넘기는 시각의 기준. `now`는 이때부터 흐른 시간이다.
    started: Instant,
    events: VecDeque<SpdpEvent>,
    /// reliable writer와 그 HistoryCache (chapter10). writer는 HistoryCache를 갖지 않는다.
    reliable_writers: Vec<(StatefulWriter, HistoryCache)>,
    /// reliable reader와, 순서대로 전달되어 응용이 아직 가져가지 않은 change.
    reliable_readers: Vec<(StatefulReader, VecDeque<CacheChange>)>,
}

impl Participant {
    /// UDP 소켓을 열고 참가자를 만든다. 디스커버리는 [`DiscoveryConfig::default`]다.
    pub fn new(config: UdpConfig) -> io::Result<Self> {
        Self::with_discovery(config, DiscoveryConfig::default())
    }

    /// UDP 소켓을 열고 참가자를 만든다. 첫 SPDP 공지는 처음 `take`, `write`, `run_for`를 부를
    /// 때 나간다.
    pub fn with_discovery(config: UdpConfig, discovery: DiscoveryConfig) -> io::Result<Self> {
        let transport = UdpTransport::open(config)?;
        let guid_prefix = guid_prefix(
            transport.config().interface,
            std::process::id(),
            transport.participant_id(),
        );
        let (local, spdp_config) = spdp_setup(&transport, guid_prefix, discovery)?;
        let started = Instant::now();
        let spdp = Spdp::new(local, spdp_config, Duration::ZERO).map_err(io::Error::other)?;
        Ok(Participant {
            guid_prefix,
            transport,
            writers: Vec::new(),
            readers: Vec::new(),
            next_entity_key: 1,
            spdp,
            started,
            events: VecDeque::new(),
            reliable_writers: Vec::new(),
            reliable_readers: Vec::new(),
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

    pub fn metatraffic_unicast_locator(&self) -> Locator {
        self.transport.metatraffic_unicast_locator()
    }

    /// 지금 아는 다른 참가자들 (SPDP).
    pub fn discovered_participants(&self) -> impl Iterator<Item = &DiscoveredParticipant> {
        self.spdp.participants()
    }

    /// 마지막으로 부른 뒤에 참가자 목록에 생긴 일 (발견, 바뀜, 지움).
    pub fn take_discovery_events(&mut self) -> Vec<SpdpEvent> {
        self.events.drain(..).collect()
    }

    /// `duration` 동안 받은 데이터그램을 처리하고 SPDP 공지와 lease 만료를 챙긴다. 샘플은
    /// reader의 HistoryCache에 쌓이고 다음 `take`가 꺼낸다.
    pub fn run_for(&mut self, duration: Duration) {
        let deadline = Instant::now() + duration;
        loop {
            self.process_pending();
            let now = Instant::now();
            if now >= deadline {
                return;
            }
            if let Some(datagram) = self.transport.recv_timeout(self.wait_until(deadline) - now) {
                self.dispatch(&datagram.bytes);
            }
        }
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
        self.process_pending();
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
            self.process_pending();
            let samples = self.drain(reader);
            if !samples.is_empty() {
                return samples;
            }
            let now = Instant::now();
            if now >= deadline {
                return samples;
            }
            // SPDP의 다음 할 일 (공지, lease 만료)이 먼저 오면 그때 깨어난다.
            if let Some(datagram) = self.transport.recv_timeout(self.wait_until(deadline) - now) {
                self.dispatch(&datagram.bytes);
            }
        }
    }

    pub fn reader_stats(&self, reader: ReaderHandle) -> ReaderStats {
        self.readers[reader.0].1
    }

    /// reliable writer를 만든다 (chapter10). 사용자 writer (key 있음, entityKind 0x02)이고, 시간
    /// 매개변수는 [`WriterConfig::new`]의 기본값이다.
    pub fn create_reliable_writer(&mut self) -> ReliableWriterHandle {
        let guid = self.next_guid(0x02);
        self.reliable_writers.push((
            StatefulWriter::new(WriterConfig::new(guid)),
            HistoryCache::new(),
        ));
        ReliableWriterHandle(self.reliable_writers.len() - 1)
    }

    /// reliable reader를 만든다 (chapter10). 사용자 reader (key 있음, entityKind 0x07)다.
    pub fn create_reliable_reader(&mut self) -> ReliableReaderHandle {
        let guid = self.next_guid(0x07);
        self.reliable_readers.push((
            StatefulReader::new(ReaderConfig::new(guid)),
            VecDeque::new(),
        ));
        ReliableReaderHandle(self.reliable_readers.len() - 1)
    }

    pub fn reliable_writer_guid(&self, writer: ReliableWriterHandle) -> Guid {
        self.reliable_writers[writer.0].0.guid()
    }

    pub fn reliable_reader_guid(&self, reader: ReliableReaderHandle) -> Guid {
        self.reliable_readers[reader.0].0.guid()
    }

    /// writer에 원격 reader를 매칭한다 (RTPS 2.5 Sec. 8.4.9.2 T1). SEDP (chapter11) 대신 응용이
    /// 상대의 GUID와 로케이터를 넣는다.
    pub fn match_remote_reader(&mut self, writer: ReliableWriterHandle, reader: ReaderProxyConfig) {
        self.reliable_writers[writer.0].0.matched_reader_add(reader);
    }

    pub fn unmatch_remote_reader(&mut self, writer: ReliableWriterHandle, reader: Guid) -> bool {
        self.reliable_writers[writer.0]
            .0
            .matched_reader_remove(reader)
    }

    /// reader에 원격 writer를 매칭한다 (RTPS 2.5 Sec. 8.4.12.2 T1).
    pub fn match_remote_writer(&mut self, reader: ReliableReaderHandle, writer: WriterProxyConfig) {
        self.reliable_readers[reader.0].0.matched_writer_add(writer);
    }

    pub fn unmatch_remote_writer(&mut self, reader: ReliableReaderHandle, writer: Guid) -> bool {
        self.reliable_readers[reader.0]
            .0
            .matched_writer_remove(writer)
    }

    /// 샘플 하나를 reliable writer의 HistoryCache에 넣고 보낸다. 매칭된 reader가 모두 확인한
    /// change는 HistoryCache에서 지운다 (KEEP_ALL에 해당. HISTORY QoS는 chapter13).
    pub fn write_reliable<T: CdrSerialize + ?Sized>(
        &mut self,
        writer: ReliableWriterHandle,
        sample: &T,
    ) -> io::Result<SequenceNumber> {
        let payload = to_payload(sample, Endianness::Little).map_err(io::Error::other)?;
        let (w, cache) = &mut self.reliable_writers[writer.0];
        let change = w.new_change(payload);
        let seq = change.sequence_number;
        cache.add_change(change);
        self.process_pending();
        Ok(seq)
    }

    /// 아직 매칭된 reader 모두에게서 확인받지 못한 change의 수.
    pub fn unacked_changes(&self, writer: ReliableWriterHandle) -> usize {
        self.reliable_writers[writer.0].1.len()
    }

    /// reliable reader가 순서대로 받은 샘플을 꺼낸다. 없으면 `timeout`까지 기다린다.
    pub fn take_reliable<T: CdrDeserialize>(
        &mut self,
        reader: ReliableReaderHandle,
        timeout: Duration,
    ) -> Vec<Sample<T>> {
        let deadline = Instant::now() + timeout;
        loop {
            self.process_pending();
            let samples: Vec<Sample<T>> = self.reliable_readers[reader.0]
                .1
                .drain(..)
                .filter_map(|change| {
                    Some(Sample {
                        writer: change.writer_guid,
                        sequence_number: change.sequence_number,
                        value: from_payload(&change.data_value).ok()?,
                    })
                })
                .collect();
            if !samples.is_empty() {
                return samples;
            }
            let now = Instant::now();
            if now >= deadline {
                return samples;
            }
            if let Some(datagram) = self.transport.recv_timeout(self.wait_until(deadline) - now) {
                self.dispatch(&datagram.bytes);
            }
        }
    }

    /// 이미 도착한 데이터그램을 모두 처리하고, 시각이 된 SPDP 일을 하고, 보낼 것을 보낸다.
    fn process_pending(&mut self) {
        while let Some(datagram) = self.transport.try_recv() {
            self.dispatch(&datagram.bytes);
        }
        let now = self.now();
        if now >= self.spdp.next_timeout() {
            let events = self.spdp.handle_timeout(now);
            self.events.extend(events);
        }
        while let Some(transmit) = self.spdp.poll_transmit() {
            self.send_transmit(&transmit);
        }
        self.service_reliable(now);
    }

    /// 시각이 된 reliable writer / reader의 일 (HEARTBEAT, 재전송, ACKNACK)을 하고 보낸다.
    /// 모든 reader가 확인한 change는 writer의 HistoryCache에서 지운다.
    fn service_reliable(&mut self, now: Duration) {
        let header = self.header();
        for (writer, cache) in &mut self.reliable_writers {
            if writer.next_deadline().is_some_and(|at| at <= now) {
                let transmits = writer.poll(now, &*cache);
                send_reliable(&self.transport, header, &transmits);
            }
            while let Some(min) = cache.seq_num_min() {
                if !writer.is_acked_by_all(min) {
                    break;
                }
                cache.remove_change(writer.guid(), min);
            }
        }
        for (reader, _) in &mut self.reliable_readers {
            if reader.next_deadline().is_some_and(|at| at <= now) {
                let transmits = reader.poll(now);
                send_reliable(&self.transport, header, &transmits);
            }
        }
    }

    /// `deadline`, SPDP의 다음 할 일, reliable 엔드포인트의 다음 할 일 가운데 가장 이른 시각.
    fn wait_until(&self, deadline: Instant) -> Instant {
        let mut next = self.spdp.next_timeout();
        for (writer, _) in &self.reliable_writers {
            next = writer.next_deadline().map_or(next, |at| next.min(at));
        }
        for (reader, _) in &self.reliable_readers {
            next = reader.next_deadline().map_or(next, |at| next.min(at));
        }
        deadline.min(self.started + next)
    }

    /// 이 참가자가 보내는 메시지의 헤더.
    fn header(&self) -> Header {
        Header {
            version: ProtocolVersion::V2_5,
            vendor_id: MDDS_VENDOR_ID,
            guid_prefix: self.guid_prefix,
        }
    }

    fn now(&self) -> Duration {
        self.started.elapsed()
    }

    /// SPDP가 만든 메시지를 목적지마다 보낸다. UDPv4가 아닌 로케이터 (예: Fast DDS가 알리는
    /// 공유 메모리 로케이터)는 건너뛴다. 보내기 실패도 건너뛴다: 다음 공지가 다시 간다.
    fn send_transmit(&self, transmit: &Transmit) {
        for locator in &transmit.destinations {
            if locator.kind != Locator::KIND_UDPV4 {
                continue;
            }
            let _ = self.transport.send(&OutgoingMessage {
                locator: *locator,
                bytes: transmit.message.clone(),
            });
        }
    }

    fn dispatch(&mut self, bytes: &[u8]) {
        self.dispatch_discovery(bytes);
        self.dispatch_reliable(bytes);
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

    /// 받은 메시지에서 SPDP DATA를 `Spdp`에 넘기고, 보낸 참가자의 lease를 새로 고친다.
    ///
    /// lease는 그 참가자의 어떤 메시지든 받으면 새로 고친다 (chapter9 3.6절의 저자 결정).
    /// 읽을 수 없는 메시지와 SPDP DATA가 아닌 서브메시지는 여기서 무시한다.
    fn dispatch_discovery(&mut self, bytes: &[u8]) {
        let Ok((header, submessages)) = Message::parse(bytes) else {
            return;
        };
        let now = self.now();
        let mut receiver = Receiver::new(&header, self.guid_prefix);
        for submessage in submessages {
            let Ok(submessage) = submessage else {
                break;
            };
            receiver.apply(&submessage);
            if let Submessage::Data(data) = &submessage
                && data.writer_id == EntityId::SPDP_BUILTIN_PARTICIPANT_ANNOUNCER
            {
                let source = receiver.source_guid(data.writer_id).prefix;
                // 자기 공지 (multicast loopback), 다른 도메인 등은 오류로 오고 무시한다.
                if let Ok(Some(event)) = self.spdp.handle_data(source, data, now) {
                    self.events.push_back(event);
                }
            }
        }
        self.spdp.renew_lease(&header.guid_prefix, now);
    }

    /// 받은 메시지의 ACKNACK을 reliable writer에, DATA, HEARTBEAT, GAP을 reliable reader에
    /// 넘긴다. 어느 엔드포인트든 `Ignored::Invalid`를 돌려주면 그 메시지의 나머지는 버린다
    /// (RTPS 2.5 Sec. 8.3.4.1 규칙 6). 다른 `Ignored`는 그 엔드포인트의 것이 아니라는 뜻이다.
    fn dispatch_reliable(&mut self, bytes: &[u8]) {
        if self.reliable_writers.is_empty() && self.reliable_readers.is_empty() {
            return;
        }
        let Ok((header, submessages)) = Message::parse(bytes) else {
            return;
        };
        let now = self.now();
        let mut receiver = Receiver::new(&header, self.guid_prefix);
        for submessage in submessages {
            let Ok(submessage) = submessage else {
                return;
            };
            receiver.apply(&submessage);
            let invalid = match &submessage {
                Submessage::AckNack(acknack) => self.reliable_writers.iter_mut().any(|(w, _)| {
                    w.handle_acknack(now, &receiver, acknack) == Err(Ignored::Invalid)
                }),
                // 내장 writer (SPDP 등)의 DATA는 사용자 reader의 것이 아니다 (chapter9).
                Submessage::Data(data) if !data.writer_id.is_builtin() => {
                    deliver(&mut self.reliable_readers, |r| {
                        r.handle_data(&receiver, data)
                    })
                }
                Submessage::Heartbeat(heartbeat) => deliver(&mut self.reliable_readers, |r| {
                    r.handle_heartbeat(now, &receiver, heartbeat)
                }),
                Submessage::Gap(gap) => {
                    deliver(&mut self.reliable_readers, |r| r.handle_gap(&receiver, gap))
                }
                _ => false,
            };
            if invalid {
                return;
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

impl Drop for Participant {
    /// 떠난다고 알린다 (DATA(p[UD]), RTPS 2.5 Sec. 9.6.3.2). 상대는 lease를 기다리지 않고
    /// 이 참가자를 지운다.
    fn drop(&mut self) {
        if let Ok(transmit) = self.spdp.leave() {
            self.send_transmit(&transmit);
        }
    }
}

/// reliable reader마다 `handle`을 부르고 순서대로 전달된 change를 쌓는다. 어느 reader든
/// `Ignored::Invalid`면 `true`.
fn deliver(
    readers: &mut [(StatefulReader, VecDeque<CacheChange>)],
    mut handle: impl FnMut(&mut StatefulReader) -> Result<Vec<CacheChange>, Ignored>,
) -> bool {
    let mut invalid = false;
    for (reader, delivered) in readers {
        match handle(reader) {
            Ok(changes) => delivered.extend(changes),
            Err(Ignored::Invalid) => invalid = true,
            Err(_) => {}
        }
    }
    invalid
}

/// reliable 상태 머신이 만든 서브메시지를 메시지로 감싸 (INFO_DST를 앞에) 로케이터마다 보낸다.
/// UDPv4가 아닌 로케이터와 보내기 실패는 건너뛴다. 잃은 것은 HEARTBEAT / ACKNACK이 다시 메운다.
fn send_reliable(transport: &UdpTransport, header: Header, transmits: &[reliable::Transmit<'_>]) {
    for transmit in transmits {
        let Ok(bytes) = transmit.to_message(header).encode() else {
            continue;
        };
        for locator in &transmit.locators {
            if locator.kind != Locator::KIND_UDPV4 {
                continue;
            }
            let _ = transport.send(&OutgoingMessage {
                locator: *locator,
                bytes: bytes.clone(),
            });
        }
    }
}

/// 이 참가자의 SPDP 공지 내용 (SPDPdiscoveredParticipantData)과 SPDP 설정.
fn spdp_setup(
    transport: &UdpTransport,
    guid_prefix: GuidPrefix,
    discovery: DiscoveryConfig,
) -> io::Result<(ParticipantData, SpdpConfig)> {
    let config = transport.config();
    let mut local = ParticipantData::new(guid_prefix, MDDS_VENDOR_ID);
    local.domain_id = Some(config.domain_id);
    local.metatraffic_unicast_locators = vec![transport.metatraffic_unicast_locator()];
    local.metatraffic_multicast_locators = transport
        .metatraffic_multicast_locator()
        .into_iter()
        .collect();
    local.default_unicast_locators = vec![transport.unicast_locator()];
    local.default_multicast_locators = transport.multicast_locator().into_iter().collect();
    // SEDP는 chapter11이다. 지금은 SPDP의 두 엔드포인트만 있다.
    local.available_builtin_endpoints = BuiltinEndpointSet(
        BuiltinEndpointSet::PARTICIPANT_ANNOUNCER | BuiltinEndpointSet::PARTICIPANT_DETECTOR,
    );
    local.lease_duration = qos::Duration::Finite(discovery.lease_duration).into();

    // RTPS 2.5 Sec. 9.6.2.4: 미리 정한 로케이터 목록에는 기본 멀티캐스트 로케이터가 들어간다.
    // 멀티캐스트를 쓰지 않도록 설정했으면 (`multicast_group: None`) 뺀다.
    let mut announcement_locators = Vec::new();
    if config.multicast_group.is_some() {
        let default = spdp_default_multicast_locator(&config.ports, config.domain_id)
            .ok_or_else(|| io::Error::other("SPDP multicast port does not fit in 16 bits"))?;
        announcement_locators.push(default);
    }
    announcement_locators.extend(discovery.initial_peers);
    let spdp_config = SpdpConfig {
        domain_id: config.domain_id,
        domain_tag: String::new(),
        resend_period: discovery.resend_period,
        announcement_locators,
    };
    Ok((local, spdp_config))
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
        // 두 참가자가 주고받은 SPDP DATA는 사용자 reader가 받지 않는다.
        assert_eq!(sub.reader_stats(reader).ignored, 0);
    }

    #[test]
    fn reliable_samples_arrive_in_order_over_udp() {
        let config = UdpConfig {
            domain_id: 207,
            multicast_group: None,
            ..UdpConfig::default()
        };
        let mut sub = Participant::new(config.clone()).unwrap();
        let reader = sub.create_reliable_reader();
        let mut publisher = Participant::new(config).unwrap();
        let writer = publisher.create_reliable_writer();
        // SEDP 대신 서로의 GUID와 사용자 유니캐스트 로케이터를 직접 넣는다.
        publisher.match_remote_reader(
            writer,
            ReaderProxyConfig {
                remote_reader_guid: sub.reliable_reader_guid(reader),
                unicast_locator_list: vec![sub.unicast_locator()],
                multicast_locator_list: vec![],
                durability: mdds_rtps::reliable::ReaderDurability::Volatile,
            },
        );
        sub.match_remote_writer(
            reader,
            WriterProxyConfig {
                remote_writer_guid: publisher.reliable_writer_guid(writer),
                unicast_locator_list: vec![publisher.unicast_locator()],
                multicast_locator_list: vec![],
            },
        );

        for value in 1..=20u32 {
            publisher.write_reliable(writer, &value).unwrap();
        }
        let mut values = Vec::new();
        let deadline = Instant::now() + Duration::from_secs(5);
        while values.len() < 20 && Instant::now() < deadline {
            let samples: Vec<Sample<u32>> = sub.take_reliable(reader, Duration::from_millis(50));
            values.extend(samples.iter().map(|s| s.value));
            publisher.run_for(Duration::from_millis(10));
        }
        assert_eq!(values, (1..=20).collect::<Vec<_>>());
        // reader의 ACKNACK이 오면 writer의 HistoryCache가 빈다.
        let deadline = Instant::now() + Duration::from_secs(5);
        while publisher.unacked_changes(writer) > 0 && Instant::now() < deadline {
            publisher.run_for(Duration::from_millis(50));
            sub.run_for(Duration::from_millis(50));
        }
        assert_eq!(publisher.unacked_changes(writer), 0);
    }

    #[test]
    fn participants_discover_each_other_and_see_the_other_leave() {
        // 루프백의 멀티캐스트는 운영체제마다 다르므로 (Linux의 lo에는 MULTICAST 플래그가 없다)
        // 공지를 participantId 0, 1의 메타트래픽 유니캐스트 포트로 보낸다.
        // 7400 + 250 * 206 + 10 + 2 * participantId
        let peers = vec![
            Locator::udpv4(Ipv4Addr::LOCALHOST, 58910),
            Locator::udpv4(Ipv4Addr::LOCALHOST, 58912),
        ];
        let config = UdpConfig {
            domain_id: 206,
            multicast_group: None,
            ..UdpConfig::default()
        };
        let discovery = DiscoveryConfig {
            initial_peers: peers,
            ..DiscoveryConfig::default()
        };
        let mut a = Participant::with_discovery(config.clone(), discovery.clone()).unwrap();
        let mut b = Participant::with_discovery(config, discovery).unwrap();
        let (a_prefix, b_prefix) = (a.guid_prefix(), b.guid_prefix());

        let deadline = Instant::now() + Duration::from_secs(5);
        while Instant::now() < deadline
            && (a.discovered_participants().count() == 0
                || b.discovered_participants().count() == 0)
        {
            a.run_for(Duration::from_millis(50));
            b.run_for(Duration::from_millis(50));
        }
        assert_eq!(a.take_discovery_events(), [SpdpEvent::Discovered(b_prefix)]);
        assert_eq!(b.take_discovery_events(), [SpdpEvent::Discovered(a_prefix)]);
        let seen = b.discovered_participants().next().unwrap();
        assert_eq!(seen.data.vendor_id, MDDS_VENDOR_ID);
        assert_eq!(
            seen.data.metatraffic_unicast_locators,
            [a.metatraffic_unicast_locator()]
        );

        drop(a);
        let deadline = Instant::now() + Duration::from_secs(2);
        while Instant::now() < deadline && b.discovered_participants().count() > 0 {
            b.run_for(Duration::from_millis(50));
        }
        assert_eq!(
            b.take_discovery_events(),
            [SpdpEvent::Removed {
                guid_prefix: a_prefix,
                reason: mdds_rtps::discovery::RemovalReason::Left,
            }]
        );
    }
}
