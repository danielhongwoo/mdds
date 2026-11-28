//! SPDP (Simple Participant Discovery Protocol)의 상태 (RTPS 2.5 Sec. 8.5.3).
//!
//! 소켓, 시계, 타이머를 쓰지 않는다. 바깥의 드라이버가 다음을 넘긴다.
//! - 받은 SPDP DATA와 그것을 보낸 참가자 ([`Spdp::handle_data`])
//! - 지금 시각 `now`. 드라이버가 정한 기준 시각부터 흐른 단조 증가 시간이다 (벽시계가 아니다).
//!
//! 그리고 다음을 가져간다.
//! - 보낼 메시지와 목적지 ([`Spdp::poll_transmit`])
//! - 다음에 깨워야 할 시각 ([`Spdp::next_timeout`])와 그때 생긴 일 ([`Spdp::handle_timeout`])

use core::time::Duration;
use std::collections::{BTreeMap, VecDeque};

use mdds_cdr::Endianness;

use super::participant_data::{
    ParticipantData, ParticipantDataError, is_known as is_known_participant_pid,
    parameter_list_payload, pid, read_participant_guid,
};
use crate::message::{Header, Message, MessageError};
use crate::parameter::{Parameter, ParameterList};
use crate::port::{DEFAULT_MULTICAST_ADDRESS, PortMapping};
use crate::qos;
use crate::stateless_writer::MDDS_VENDOR_ID;
use crate::submessage::{Data, SerializedPayload, Submessage};
use crate::types::{EntityId, GuidPrefix, Locator, ProtocolVersion, SequenceNumber};

/// DefaultMulticastLocator = {UDPv4, 239.255.0.1, PB + DG * domainId + d0} (RTPS 2.5 Sec. 9.6.2.4).
/// 모든 참가자가 이 주소로 공지하고 이 주소에서 듣는다. 포트가 16비트를 넘으면 `None`.
pub fn spdp_default_multicast_locator(ports: &PortMapping, domain_id: u32) -> Option<Locator> {
    let port = ports.spdp_multicast_port(domain_id)?;
    Some(Locator::udpv4(DEFAULT_MULTICAST_ADDRESS, u32::from(port)))
}

/// SPDP를 시작할 때 정하는 값.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SpdpConfig {
    /// 이 참가자의 도메인. PID_DOMAIN_ID가 없는 공지는 이 도메인의 것으로 본다 (Table 9.19).
    pub domain_id: u32,
    /// 이 참가자의 domainTag. 다른 tag의 참가자는 무시한다 (Sec. 8.5.5.1).
    pub domain_tag: String,
    /// 공지 주기 (SPDPbuiltinParticipantWriter.resendPeriod). leaseDuration보다 짧아야 한다
    /// (Sec. 8.5.3.1). 규격의 기본값은 30초다 (Sec. 9.6.2.4).
    pub resend_period: Duration,
    /// 공지를 보낼 미리 정한 로케이터 목록 (Sec. 8.5.3.1). 기본 멀티캐스트 로케이터를
    /// 포함해야 한다 (Sec. 9.6.2.4).
    pub announcement_locators: Vec<Locator>,
}

/// 발견한 참가자 하나 (SPDPbuiltinParticipantReader의 HistoryCache 항목, Sec. 8.5.3.3).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DiscoveredParticipant {
    pub data: ParticipantData,
    /// 마지막으로 lease를 새로 고친 시각.
    pub last_refreshed: Duration,
}

impl DiscoveredParticipant {
    /// 이 시각이 지나면 사라진 것으로 본다. lease가 무한대거나 시각이 넘치면 `None`.
    pub fn lease_expires_at(&self) -> Option<Duration> {
        match qos::Duration::try_from(self.data.lease_duration) {
            Ok(qos::Duration::Finite(lease)) => self.last_refreshed.checked_add(lease),
            // 무한대는 만료되지 않는다. 음수는 뜻이 없으니 만료로 다루지 않고 그대로 둔다.
            Ok(qos::Duration::Infinite) | Err(_) => None,
        }
    }
}

/// 참가자 목록이 바뀐 일.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SpdpEvent {
    /// 처음 보는 참가자다. SEDP를 그 참가자와 이을 때다 (Sec. 8.5.5.1, chapter11).
    Discovered(GuidPrefix),
    /// 아는 참가자가 다른 내용을 공지했다.
    Updated(GuidPrefix),
    /// 참가자를 목록에서 뺐다. 그 참가자와 이은 엔드포인트를 정리할 때다 (Sec. 8.5.5.2).
    Removed {
        guid_prefix: GuidPrefix,
        reason: RemovalReason,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RemovalReason {
    /// leaseDuration 안에 lease를 새로 고치지 않았다 (Sec. 8.5.3.3).
    LeaseExpired,
    /// 참가자가 스스로 떠난다고 알렸다 (PID_STATUS_INFO의 D 또는 U, Sec. 9.6.4.9).
    Left,
}

/// 받은 DATA를 SPDP 공지로 쓰지 않은 이유.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SpdpError {
    /// SPDP writer (ENTITYID_SPDP_BUILTIN_PARTICIPANT_WRITER)가 보낸 DATA가 아니다.
    NotSpdp(EntityId),
    /// 자기 자신의 공지다. 멀티캐스트는 보낸 쪽에도 돌아온다 (multicast loopback).
    OwnParticipant,
    /// 다른 도메인의 참가자다 (Sec. 8.5.5.1).
    OtherDomain(u32),
    /// 다른 domainTag의 참가자다 (Sec. 8.5.5.1).
    OtherDomainTag(String),
    /// 페이로드나 inlineQos를 읽을 수 없다.
    Invalid(ParticipantDataError),
    /// 떠남을 알리는 DATA인데 누구인지 (key) 알 수 없다.
    MissingKey,
    /// 메시지를 보낸 참가자와 공지 안의 참가자 GUID가 다르다.
    SourceMismatch { source: GuidPrefix, key: GuidPrefix },
}

impl From<ParticipantDataError> for SpdpError {
    fn from(e: ParticipantDataError) -> Self {
        SpdpError::Invalid(e)
    }
}

/// 보낼 메시지 하나와 그 목적지들.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Transmit {
    pub destinations: Vec<Locator>,
    pub message: Vec<u8>,
}

/// 받은 SPDP DATA의 내용.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SpdpSample {
    /// 살아 있는 참가자의 공지.
    Alive(ParticipantData),
    /// 참가자가 떠난다 (PID_STATUS_INFO의 D 또는 U 비트).
    NotAlive(GuidPrefix),
}

/// PID_STATUS_INFO의 DisposedFlag, UnregisteredFlag (RTPS 2.5 Sec. 9.6.4.9).
/// 4 octet을 그대로 옮긴 값이고, 마지막 octet의 하위 비트가 D, 그다음이 U다.
const STATUS_DISPOSED: u8 = 0x01;
const STATUS_UNREGISTERED: u8 = 0x02;

impl SpdpSample {
    /// SPDP DATA 하나를 읽는다.
    ///
    /// 떠남 (D 또는 U)은 두 모양으로 온다. key만 싣는 페이로드 (K 플래그, PID_PARTICIPANT_GUID
    /// 하나. Sec. 9.6.3.2)와, 페이로드 없이 inlineQos의 PID_KEY_HASH만 있는 것. 둘 다 받는다.
    pub fn from_data(data: &Data<'_>) -> Result<Self, SpdpError> {
        let mut status = 0u8;
        let mut key_hash = None;
        if let Some(inline_qos) = &data.inline_qos {
            for p in &inline_qos.parameters {
                match p.id {
                    pid::STATUS_INFO => {
                        let [_, _, _, flags] = p
                            .read::<[u8; 4]>(data.endianness)
                            .map_err(|error| ParticipantDataError::Value { id: p.id, error })?;
                        status = flags;
                    }
                    pid::KEY_HASH => key_hash = Some(p.value),
                    // RTPS 2.5 Sec. 9.4.2.11.2 Table 9.6: 모르는 must-understand id는 서브메시지를 버린다.
                    id if id.must_understand() => {
                        return Err(ParticipantDataError::MustUnderstand(id).into());
                    }
                    _ => {}
                }
            }
        }

        if status & (STATUS_DISPOSED | STATUS_UNREGISTERED) != 0 {
            return Ok(SpdpSample::NotAlive(Self::key_of(data, key_hash)?));
        }
        match data.payload {
            Some(SerializedPayload::Data(bytes)) => {
                Ok(SpdpSample::Alive(ParticipantData::from_payload(bytes)?))
            }
            _ => Err(SpdpError::MissingKey),
        }
    }

    /// 떠나는 참가자의 GuidPrefix. 페이로드의 PID_PARTICIPANT_GUID가 먼저이고, 없으면 KeyHash다.
    fn key_of(data: &Data<'_>, key_hash: Option<&[u8]>) -> Result<GuidPrefix, SpdpError> {
        if let Some(payload) = &data.payload {
            let (list, e) =
                ParameterList::from_payload(payload.bytes()).map_err(ParticipantDataError::List)?;
            for p in &list.parameters {
                match p.id {
                    pid::PARTICIPANT_GUID => return Ok(read_participant_guid(p, e)?),
                    id if id.must_understand() && !is_known_participant_pid(id) => {
                        return Err(ParticipantDataError::MustUnderstand(id).into());
                    }
                    _ => {}
                }
            }
        }
        // RTPS 2.5 Sec. 9.6.4.8: key (GUID_t, 16바이트)의 직렬화가 16바이트 이하이므로
        // KeyHash는 GUID 바이트 그대로다.
        match key_hash {
            Some([prefix @ .., 0x00, 0x00, 0x01, 0xc1]) => Ok(GuidPrefix(
                prefix.try_into().map_err(|_| SpdpError::MissingKey)?,
            )),
            _ => Err(SpdpError::MissingKey),
        }
    }
}

/// 한 참가자의 SPDP: 자기 공지와 발견한 참가자 목록.
#[derive(Debug, Clone)]
pub struct Spdp {
    config: SpdpConfig,
    local: ParticipantData,
    /// SPDPbuiltinParticipantWriter의 HistoryCache에 있는 하나의 change의 번호 (Sec. 8.5.3.1).
    /// 자기 정보가 바뀌면 change를 바꾸므로 번호가 하나 는다.
    sequence_number: SequenceNumber,
    /// 미리 만든 공지 메시지.
    announcement: Vec<u8>,
    next_announcement: Duration,
    participants: BTreeMap<GuidPrefix, DiscoveredParticipant>,
    transmits: VecDeque<Transmit>,
}

/// SPDP DATA는 리틀 엔디안으로 쓴다. 두 벤더도 그렇다 (캡처의 PL_CDR_LE).
const ENDIANNESS: Endianness = Endianness::Little;

impl Spdp {
    /// 첫 공지는 `now`에 나간다 ([`Self::handle_timeout`]).
    pub fn new(
        local: ParticipantData,
        config: SpdpConfig,
        now: Duration,
    ) -> Result<Self, ParticipantDataError> {
        let sequence_number = SequenceNumber(1);
        let announcement = Self::announcement_message(&local, sequence_number)?;
        Ok(Spdp {
            config,
            local,
            sequence_number,
            announcement,
            next_announcement: now,
            participants: BTreeMap::new(),
            transmits: VecDeque::new(),
        })
    }

    fn announcement_message(
        local: &ParticipantData,
        sequence_number: SequenceNumber,
    ) -> Result<Vec<u8>, ParticipantDataError> {
        let payload = local.to_payload(ENDIANNESS)?;
        let data = Data {
            endianness: ENDIANNESS,
            non_standard_payload: false,
            // RTPS 2.5 Sec. 8.4.8.1 (T4): StatelessWriter의 DATA는 readerId가 ENTITYID_UNKNOWN이다.
            reader_id: EntityId::UNKNOWN,
            writer_id: EntityId::SPDP_BUILTIN_PARTICIPANT_ANNOUNCER,
            writer_sn: sequence_number,
            inline_qos: None,
            payload: Some(SerializedPayload::Data(&payload)),
        };
        data_message(local.guid_prefix, data).map_err(message_error)
    }

    pub fn local(&self) -> &ParticipantData {
        &self.local
    }

    pub fn config(&self) -> &SpdpConfig {
        &self.config
    }

    /// 자기 정보를 바꾼다. 다음 공지부터 새 내용이 나가고, 곧바로 한 번 공지한다.
    pub fn set_local(
        &mut self,
        local: ParticipantData,
        now: Duration,
    ) -> Result<(), ParticipantDataError> {
        let sequence_number = SequenceNumber(self.sequence_number.0 + 1);
        self.announcement = Self::announcement_message(&local, sequence_number)?;
        self.local = local;
        self.sequence_number = sequence_number;
        self.next_announcement = now;
        Ok(())
    }

    /// 지금 아는 참가자들.
    pub fn participants(&self) -> impl Iterator<Item = &DiscoveredParticipant> {
        self.participants.values()
    }

    pub fn participant(&self, guid_prefix: &GuidPrefix) -> Option<&DiscoveredParticipant> {
        self.participants.get(guid_prefix)
    }

    /// 받은 SPDP DATA를 반영한다. `source`는 그 메시지를 보낸 참가자 (Receiver의
    /// sourceGuidPrefix)다.
    pub fn handle_data(
        &mut self,
        source: GuidPrefix,
        data: &Data<'_>,
        now: Duration,
    ) -> Result<Option<SpdpEvent>, SpdpError> {
        if data.writer_id != EntityId::SPDP_BUILTIN_PARTICIPANT_ANNOUNCER {
            return Err(SpdpError::NotSpdp(data.writer_id));
        }
        if source == self.local.guid_prefix {
            return Err(SpdpError::OwnParticipant);
        }
        let sample = SpdpSample::from_data(data)?;
        let key = match &sample {
            SpdpSample::Alive(participant) => participant.guid_prefix,
            SpdpSample::NotAlive(guid_prefix) => *guid_prefix,
        };
        // 참가자는 자기 정보만 공지한다. 다른 참가자의 이름으로 온 공지는 받지 않는다.
        // 규격의 요구는 아니고 mdds의 선택이다 (Cyclone도 같다. 저자 노트 9).
        if key != source {
            return Err(SpdpError::SourceMismatch { source, key });
        }
        match sample {
            SpdpSample::Alive(participant) => self.handle_alive(participant, now),
            SpdpSample::NotAlive(guid_prefix) => {
                Ok(self
                    .participants
                    .remove(&guid_prefix)
                    .map(|_| SpdpEvent::Removed {
                        guid_prefix,
                        reason: RemovalReason::Left,
                    }))
            }
        }
    }

    fn handle_alive(
        &mut self,
        data: ParticipantData,
        now: Duration,
    ) -> Result<Option<SpdpEvent>, SpdpError> {
        if data.guid_prefix == self.local.guid_prefix {
            return Err(SpdpError::OwnParticipant);
        }
        // RTPS 2.5 Sec. 8.5.5.1: 도메인과 domainTag가 다르면 그 참가자와 잇지 않는다.
        let domain_id = data.domain_id.unwrap_or(self.config.domain_id);
        if domain_id != self.config.domain_id {
            return Err(SpdpError::OtherDomain(domain_id));
        }
        if data.domain_tag != self.config.domain_tag {
            return Err(SpdpError::OtherDomainTag(data.domain_tag));
        }

        let guid_prefix = data.guid_prefix;
        let event = match self.participants.get_mut(&guid_prefix) {
            Some(known) => {
                known.last_refreshed = now;
                if known.data == data {
                    None
                } else {
                    known.data = data;
                    Some(SpdpEvent::Updated(guid_prefix))
                }
            }
            None => {
                // RTPS 2.5 Sec. 8.5.3.1: 처음 보는 참가자에게 곧바로 한 번 더 공지해 시작을
                // 앞당길 수 있다 (선택). 그 참가자의 메타트래픽 유니캐스트 주소로 보낸다.
                if !data.metatraffic_unicast_locators.is_empty() {
                    self.transmits.push_back(Transmit {
                        destinations: data.metatraffic_unicast_locators.clone(),
                        message: self.announcement.clone(),
                    });
                }
                self.participants.insert(
                    guid_prefix,
                    DiscoveredParticipant {
                        data,
                        last_refreshed: now,
                    },
                );
                Some(SpdpEvent::Discovered(guid_prefix))
            }
        };
        Ok(event)
    }

    /// `guid_prefix`의 참가자에게서 SPDP가 아닌 메시지를 받았을 때 lease를 새로 고친다.
    /// 아는 참가자면 `true`.
    ///
    /// 규격은 공지를 받을 때 새로 고친다고만 적는다 (Sec. 8.5.3.2 Table 8.78, Sec. 8.5.3.3).
    /// mdds는 그 참가자의 어떤 메시지든 살아 있다는 증거로 본다 (저자 노트 9 결정).
    pub fn renew_lease(&mut self, guid_prefix: &GuidPrefix, now: Duration) -> bool {
        match self.participants.get_mut(guid_prefix) {
            Some(known) => {
                known.last_refreshed = known.last_refreshed.max(now);
                true
            }
            None => false,
        }
    }

    /// 다음에 [`Self::handle_timeout`]을 불러야 할 시각: 다음 공지와 가장 이른 lease 만료 중
    /// 이른 것.
    pub fn next_timeout(&self) -> Duration {
        self.participants
            .values()
            .filter_map(DiscoveredParticipant::lease_expires_at)
            .fold(self.next_announcement, Duration::min)
    }

    /// 시각이 되었을 때 할 일: 주기 공지와 lease가 지난 참가자 정리.
    pub fn handle_timeout(&mut self, now: Duration) -> Vec<SpdpEvent> {
        if now >= self.next_announcement {
            self.transmits.push_back(Transmit {
                destinations: self.config.announcement_locators.clone(),
                message: self.announcement.clone(),
            });
            self.next_announcement = now + self.config.resend_period;
        }

        // RTPS 2.5 Sec. 8.5.3.3: leaseDuration보다 오래 새로 고치지 않은 항목을 지운다.
        let expired: Vec<GuidPrefix> = self
            .participants
            .values()
            .filter(|p| p.lease_expires_at().is_some_and(|at| now >= at))
            .map(|p| p.data.guid_prefix)
            .collect();
        expired
            .into_iter()
            .map(|guid_prefix| {
                self.participants.remove(&guid_prefix);
                SpdpEvent::Removed {
                    guid_prefix,
                    reason: RemovalReason::LeaseExpired,
                }
            })
            .collect()
    }

    /// 보낼 메시지를 하나 꺼낸다.
    pub fn poll_transmit(&mut self) -> Option<Transmit> {
        self.transmits.pop_front()
    }

    /// 참가자가 떠날 때 보낼 DATA(p[UD])를 만든다.
    ///
    /// key만 싣는 DATA다: K 플래그, inlineQos의 PID_STATUS_INFO (D와 U), 페이로드에는
    /// PID_PARTICIPANT_GUID 하나 (RTPS 2.5 Sec. 9.6.3.2). 공지 로케이터와 아는 참가자 모두의
    /// 메타트래픽 유니캐스트 주소로 보낸다.
    pub fn leave(&mut self) -> Result<Transmit, ParticipantDataError> {
        let sequence_number = SequenceNumber(self.sequence_number.0 + 1);
        let mut guid = mdds_cdr::CdrWriter::new(ENDIANNESS, mdds_cdr::XcdrVersion::V1);
        guid.write(&self.local.guid())
            .map_err(|error| ParticipantDataError::Value {
                id: pid::PARTICIPANT_GUID,
                error,
            })?;
        let key =
            parameter_list_payload(&[(pid::PARTICIPANT_GUID, guid.into_bytes())], ENDIANNESS)?;
        let status = [0, 0, 0, STATUS_DISPOSED | STATUS_UNREGISTERED];
        let data = Data {
            endianness: ENDIANNESS,
            non_standard_payload: false,
            reader_id: EntityId::UNKNOWN,
            writer_id: EntityId::SPDP_BUILTIN_PARTICIPANT_ANNOUNCER,
            writer_sn: sequence_number,
            inline_qos: Some(ParameterList {
                parameters: vec![Parameter {
                    id: pid::STATUS_INFO,
                    value: &status,
                }],
            }),
            payload: Some(SerializedPayload::Key(&key)),
        };
        let message = data_message(self.local.guid_prefix, data).map_err(message_error)?;

        let mut destinations = self.config.announcement_locators.clone();
        for participant in self.participants.values() {
            for locator in &participant.data.metatraffic_unicast_locators {
                if !destinations.contains(locator) {
                    destinations.push(*locator);
                }
            }
        }
        self.sequence_number = sequence_number;
        Ok(Transmit {
            destinations,
            message,
        })
    }
}

fn message_error(e: MessageError) -> ParticipantDataError {
    ParticipantDataError::Message(e)
}

/// DATA 서브메시지 하나를 담은 RTPS 메시지의 바이트. 헤더의 vendorId는 보내는 구현, 곧
/// mdds다 (RTPS 2.5 Sec. 8.3.3.1.3).
///
/// INFO_TS는 붙이지 않는다. SPDP의 어느 동작도 source timestamp를 쓰지 않는다 (Sec. 8.5.3).
fn data_message(guid_prefix: GuidPrefix, data: Data<'_>) -> Result<Vec<u8>, MessageError> {
    Message {
        header: Header {
            version: ProtocolVersion::V2_5,
            vendor_id: MDDS_VENDOR_ID,
            guid_prefix,
        },
        submessages: vec![Submessage::Data(data)],
    }
    .encode()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::discovery::BuiltinEndpointSet;
    use crate::duration::DurationT;
    use crate::message::Message;
    use core::net::Ipv4Addr;

    // mdds 참가자 둘. guidPrefix 앞 2바이트는 vendorId다 (RTPS 2.5 Sec. 9.3.1.5).
    const A: GuidPrefix =
        GuidPrefix([0x02, 0x48, 0xa, 0xa, 0xa, 0xa, 0xa, 0xa, 0xa, 0xa, 0xa, 0xa]);
    const B: GuidPrefix =
        GuidPrefix([0x02, 0x48, 0xb, 0xb, 0xb, 0xb, 0xb, 0xb, 0xb, 0xb, 0xb, 0xb]);

    fn secs(s: u64) -> Duration {
        Duration::from_secs(s)
    }

    fn unicast(host: u8) -> Locator {
        Locator::udpv4(Ipv4Addr::new(10, 0, 0, host), 7410)
    }

    fn participant(prefix: GuidPrefix, host: u8, lease: i32) -> ParticipantData {
        let mut data = ParticipantData::new(prefix, MDDS_VENDOR_ID);
        data.metatraffic_unicast_locators = vec![unicast(host)];
        data.default_unicast_locators = vec![Locator::udpv4(Ipv4Addr::new(10, 0, 0, host), 7411)];
        data.available_builtin_endpoints = BuiltinEndpointSet(
            BuiltinEndpointSet::PARTICIPANT_ANNOUNCER | BuiltinEndpointSet::PARTICIPANT_DETECTOR,
        );
        data.lease_duration = DurationT::from_secs(lease);
        data
    }

    fn config() -> SpdpConfig {
        SpdpConfig {
            domain_id: 0,
            domain_tag: String::new(),
            resend_period: secs(3),
            announcement_locators: vec![
                spdp_default_multicast_locator(&PortMapping::DEFAULT, 0).unwrap(),
            ],
        }
    }

    fn spdp(prefix: GuidPrefix, host: u8, lease: i32) -> Spdp {
        Spdp::new(participant(prefix, host, lease), config(), Duration::ZERO).unwrap()
    }

    /// 메시지를 보낸 참가자와 그 안의 DATA를 `handle_data`에 넘긴다.
    fn deliver(
        to: &mut Spdp,
        message: &[u8],
        now: Duration,
    ) -> Result<Option<SpdpEvent>, SpdpError> {
        let message = Message::decode(message).unwrap();
        let data = message
            .submessages
            .iter()
            .find_map(|s| match s {
                Submessage::Data(data) => Some(data),
                _ => None,
            })
            .unwrap();
        to.handle_data(message.header.guid_prefix, data, now)
    }

    fn announcement(of: &mut Spdp, now: Duration) -> Vec<u8> {
        of.handle_timeout(now);
        of.poll_transmit().unwrap().message
    }

    #[test]
    fn first_announcement_goes_out_at_once_then_every_resend_period() {
        let mut a = spdp(A, 1, 20);
        assert_eq!(a.next_timeout(), Duration::ZERO);
        assert!(a.handle_timeout(Duration::ZERO).is_empty());
        let t = a.poll_transmit().unwrap();
        assert_eq!(
            t.destinations,
            [spdp_default_multicast_locator(&PortMapping::DEFAULT, 0).unwrap()]
        );
        assert!(a.poll_transmit().is_none());
        assert_eq!(a.next_timeout(), secs(3));
        a.handle_timeout(secs(2));
        assert!(a.poll_transmit().is_none());
        a.handle_timeout(secs(3));
        assert_eq!(a.poll_transmit().unwrap().message, t.message);
    }

    #[test]
    fn announcement_is_a_data_from_the_spdp_writer_to_any_reader() {
        let mut a = spdp(A, 1, 20);
        let bytes = announcement(&mut a, Duration::ZERO);
        let message = Message::decode(&bytes).unwrap();
        assert_eq!(message.header.guid_prefix, A);
        assert_eq!(message.header.vendor_id, MDDS_VENDOR_ID);
        assert_eq!(a.local().vendor_id, MDDS_VENDOR_ID);
        let [Submessage::Data(data)] = &message.submessages[..] else {
            panic!("{message:?}");
        };
        assert_eq!(data.reader_id, EntityId::UNKNOWN);
        assert_eq!(data.writer_id, EntityId::SPDP_BUILTIN_PARTICIPANT_ANNOUNCER);
        assert_eq!(data.writer_sn, SequenceNumber(1));
        assert_eq!(
            SpdpSample::from_data(data),
            Ok(SpdpSample::Alive(a.local().clone()))
        );
    }

    #[test]
    fn new_participant_is_discovered_and_answered_by_unicast() {
        let mut a = spdp(A, 1, 20);
        let mut b = spdp(B, 2, 20);
        a.handle_timeout(Duration::ZERO);
        a.poll_transmit();
        let from_b = announcement(&mut b, Duration::ZERO);

        assert_eq!(
            deliver(&mut a, &from_b, secs(1)),
            Ok(Some(SpdpEvent::Discovered(B)))
        );
        assert_eq!(a.participant(&B).unwrap().data, *b.local());
        // Sec. 8.5.3.1의 선택 동작: 새 참가자에게 곧바로 유니캐스트로 한 번.
        let reply = a.poll_transmit().unwrap();
        assert_eq!(reply.destinations, [unicast(2)]);
        // 같은 공지를 다시 받으면 lease만 새로 고친다.
        assert_eq!(deliver(&mut a, &from_b, secs(2)), Ok(None));
        assert_eq!(a.participant(&B).unwrap().last_refreshed, secs(2));
        assert!(a.poll_transmit().is_none());
    }

    #[test]
    fn changed_announcement_is_an_update_with_a_new_sequence_number() {
        let mut a = spdp(A, 1, 20);
        let mut b = spdp(B, 2, 20);
        deliver(
            &mut a,
            &announcement(&mut b, Duration::ZERO),
            Duration::ZERO,
        )
        .unwrap();
        let mut changed = b.local().clone();
        changed.user_data = b"hello".to_vec();
        b.set_local(changed, secs(1)).unwrap();
        let message = announcement(&mut b, secs(1));
        assert_eq!(
            deliver(&mut a, &message, secs(1)),
            Ok(Some(SpdpEvent::Updated(B)))
        );
        assert_eq!(a.participant(&B).unwrap().data.user_data, b"hello");
        let Submessage::Data(data) = &Message::decode(&message).unwrap().submessages[0] else {
            panic!();
        };
        assert_eq!(data.writer_sn, SequenceNumber(2));
    }

    #[test]
    fn own_announcement_coming_back_is_ignored() {
        let mut a = spdp(A, 1, 20);
        let own = announcement(&mut a, Duration::ZERO);
        assert_eq!(
            deliver(&mut a, &own, Duration::ZERO),
            Err(SpdpError::OwnParticipant)
        );
        assert_eq!(a.participants().count(), 0);
    }

    #[test]
    fn other_domain_and_domain_tag_are_ignored() {
        let mut a = spdp(A, 1, 20);
        let mut other = participant(B, 2, 20);
        other.domain_id = Some(1);
        let mut b = Spdp::new(other, config(), Duration::ZERO).unwrap();
        assert_eq!(
            deliver(
                &mut a,
                &announcement(&mut b, Duration::ZERO),
                Duration::ZERO
            ),
            Err(SpdpError::OtherDomain(1))
        );

        let mut tagged = participant(B, 2, 20);
        tagged.domain_tag = "lab".to_string();
        let mut b = Spdp::new(tagged, config(), Duration::ZERO).unwrap();
        assert_eq!(
            deliver(
                &mut a,
                &announcement(&mut b, Duration::ZERO),
                Duration::ZERO
            ),
            Err(SpdpError::OtherDomainTag("lab".to_string()))
        );
        assert_eq!(a.participants().count(), 0);
    }

    #[test]
    fn participant_is_removed_when_its_lease_runs_out() {
        let mut a = spdp(A, 1, 20);
        let mut b = spdp(B, 2, 10);
        a.handle_timeout(Duration::ZERO);
        a.poll_transmit();
        deliver(&mut a, &announcement(&mut b, Duration::ZERO), secs(1)).unwrap();
        // 다음 공지 (3초)가 lease 만료 (1 + 10초)보다 이르다.
        assert_eq!(a.next_timeout(), secs(3));
        for t in [3, 6, 9] {
            assert!(a.handle_timeout(secs(t)).is_empty());
        }
        assert_eq!(a.next_timeout(), secs(11));
        assert_eq!(
            a.handle_timeout(secs(11)),
            [SpdpEvent::Removed {
                guid_prefix: B,
                reason: RemovalReason::LeaseExpired
            }]
        );
        assert!(a.participant(&B).is_none());
    }

    #[test]
    fn any_message_from_the_participant_renews_its_lease() {
        let mut a = spdp(A, 1, 20);
        let mut b = spdp(B, 2, 10);
        deliver(
            &mut a,
            &announcement(&mut b, Duration::ZERO),
            Duration::ZERO,
        )
        .unwrap();
        assert!(a.renew_lease(&B, secs(8)));
        assert!(!a.renew_lease(&GuidPrefix::UNKNOWN, secs(8)));
        assert!(a.handle_timeout(secs(10)).is_empty());
        assert_eq!(a.handle_timeout(secs(18)).len(), 1);
    }

    #[test]
    fn infinite_lease_never_expires() {
        let mut a = spdp(A, 1, 20);
        let mut infinite = participant(B, 2, 0);
        infinite.lease_duration = DurationT::INFINITE;
        let mut b = Spdp::new(infinite, config(), Duration::ZERO).unwrap();
        deliver(
            &mut a,
            &announcement(&mut b, Duration::ZERO),
            Duration::ZERO,
        )
        .unwrap();
        assert!(a.handle_timeout(secs(1_000_000)).is_empty());
        assert!(a.participant(&B).is_some());
    }

    #[test]
    fn leaving_participant_is_removed_at_once() {
        let mut a = spdp(A, 1, 20);
        let mut b = spdp(B, 2, 20);
        deliver(
            &mut a,
            &announcement(&mut b, Duration::ZERO),
            Duration::ZERO,
        )
        .unwrap();
        deliver(
            &mut b,
            &announcement(&mut a, Duration::ZERO),
            Duration::ZERO,
        )
        .unwrap();

        let leave = b.leave().unwrap();
        // 멀티캐스트와, 아는 참가자 A의 유니캐스트로.
        assert_eq!(
            leave.destinations,
            [
                spdp_default_multicast_locator(&PortMapping::DEFAULT, 0).unwrap(),
                unicast(1)
            ]
        );
        let message = Message::decode(&leave.message).unwrap();
        let Submessage::Data(data) = &message.submessages[0] else {
            panic!();
        };
        assert!(matches!(data.payload, Some(SerializedPayload::Key(_))));
        assert_eq!(SpdpSample::from_data(data), Ok(SpdpSample::NotAlive(B)));
        assert_eq!(
            deliver(&mut a, &leave.message, secs(1)),
            Ok(Some(SpdpEvent::Removed {
                guid_prefix: B,
                reason: RemovalReason::Left
            }))
        );
        // 이미 지운 참가자의 떠남은 아무 일도 아니다.
        assert_eq!(deliver(&mut a, &leave.message, secs(1)), Ok(None));
    }

    #[test]
    fn leaving_with_only_a_key_hash_is_understood() {
        // Fast DDS의 모양: 페이로드 없이 inlineQos에 PID_KEY_HASH와 PID_STATUS_INFO.
        let mut key_hash = B.0.to_vec();
        key_hash.extend_from_slice(&[0, 0, 1, 0xc1]);
        let status = [0, 0, 0, 3];
        let data = Data {
            endianness: Endianness::Little,
            non_standard_payload: false,
            reader_id: EntityId::SPDP_BUILTIN_PARTICIPANT_DETECTOR,
            writer_id: EntityId::SPDP_BUILTIN_PARTICIPANT_ANNOUNCER,
            writer_sn: SequenceNumber(2),
            inline_qos: Some(ParameterList {
                parameters: vec![
                    Parameter {
                        id: pid::KEY_HASH,
                        value: &key_hash,
                    },
                    Parameter {
                        id: pid::STATUS_INFO,
                        value: &status,
                    },
                ],
            }),
            payload: None,
        };
        assert_eq!(SpdpSample::from_data(&data), Ok(SpdpSample::NotAlive(B)));
    }

    #[test]
    fn announcement_in_the_name_of_another_participant_is_rejected() {
        let mut a = spdp(A, 1, 20);
        let mut b = spdp(B, 2, 20);
        let bytes = announcement(&mut b, Duration::ZERO);
        let message = Message::decode(&bytes).unwrap();
        let Submessage::Data(data) = &message.submessages[0] else {
            panic!();
        };
        let other = GuidPrefix([9; 12]);
        assert_eq!(
            a.handle_data(other, data, Duration::ZERO),
            Err(SpdpError::SourceMismatch {
                source: other,
                key: B
            })
        );
    }

    #[test]
    fn data_from_another_writer_is_not_spdp() {
        let mut a = spdp(A, 1, 20);
        let data = Data {
            endianness: Endianness::Little,
            non_standard_payload: false,
            reader_id: EntityId::UNKNOWN,
            writer_id: EntityId::SEDP_BUILTIN_PUBLICATIONS_ANNOUNCER,
            writer_sn: SequenceNumber(1),
            inline_qos: None,
            payload: None,
        };
        assert_eq!(
            a.handle_data(B, &data, Duration::ZERO),
            Err(SpdpError::NotSpdp(
                EntityId::SEDP_BUILTIN_PUBLICATIONS_ANNOUNCER
            ))
        );
    }
}
