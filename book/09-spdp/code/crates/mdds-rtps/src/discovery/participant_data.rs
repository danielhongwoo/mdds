//! SPDPdiscoveredParticipantData: SPDP가 주고받는 참가자 정보 (RTPS 2.5 Sec. 8.5.3.2, 9.6.3.2).
//!
//! 와이어에서는 PL_CDR 페이로드다. 속성 하나가 파라미터 하나이고 (Table 9.18, 9.19),
//! 값은 파라미터마다 CDR로 쓴다 (Sec. 9.6.3.2). 이 모듈은 그 목록과 Rust 구조체 사이를 오간다.

use core::fmt;

use mdds_cdr::{
    CdrDeserialize, CdrError, CdrSerialize, CdrWriter, EncapsulationHeader, Endianness,
    RepresentationId, XcdrVersion,
};

use crate::duration::DurationT;
use crate::message::MessageError;
use crate::parameter::{Parameter, ParameterId, ParameterList, ParameterListError};
use crate::types::{EntityId, Guid, GuidPrefix, Locator, ProtocolVersion, VendorId};

/// SPDP와 그 DATA의 inlineQos가 쓰는 파라미터 id (RTPS 2.5 Sec. 9.6.3.2 Table 9.18, Sec. 9.6.4
/// Table 9.20). 이 crate가 값을 해석하는 것만 둔다.
pub mod pid {
    use crate::parameter::ParameterId;

    pub const PARTICIPANT_LEASE_DURATION: ParameterId = ParameterId(0x0002);
    pub const DOMAIN_ID: ParameterId = ParameterId(0x000f);
    pub const PROTOCOL_VERSION: ParameterId = ParameterId(0x0015);
    pub const VENDORID: ParameterId = ParameterId(0x0016);
    pub const USER_DATA: ParameterId = ParameterId(0x002c);
    pub const DEFAULT_UNICAST_LOCATOR: ParameterId = ParameterId(0x0031);
    pub const METATRAFFIC_UNICAST_LOCATOR: ParameterId = ParameterId(0x0032);
    pub const METATRAFFIC_MULTICAST_LOCATOR: ParameterId = ParameterId(0x0033);
    pub const PARTICIPANT_MANUAL_LIVELINESS_COUNT: ParameterId = ParameterId(0x0034);
    pub const EXPECTS_INLINE_QOS: ParameterId = ParameterId(0x0043);
    pub const DEFAULT_MULTICAST_LOCATOR: ParameterId = ParameterId(0x0048);
    pub const PARTICIPANT_GUID: ParameterId = ParameterId(0x0050);
    pub const BUILTIN_ENDPOINT_SET: ParameterId = ParameterId(0x0058);
    pub const BUILTIN_ENDPOINT_QOS: ParameterId = ParameterId(0x0077);
    /// must-understand 비트 (0x4000)가 있다. 모르면 DATA 전체를 버려야 하므로 해석한다.
    pub const DOMAIN_TAG: ParameterId = ParameterId(0x4014);

    // inlineQos (Table 9.20)
    pub const KEY_HASH: ParameterId = ParameterId(0x0070);
    pub const STATUS_INFO: ParameterId = ParameterId(0x0071);
}

/// 참가자가 가진 내장 엔드포인트의 집합 (RTPS 2.5 Sec. 9.3.2.12). 비트 위치가 엔드포인트다.
///
/// 모르는 비트 (XTypes, Security가 예약한 12-27 등)도 그대로 담아 둔다.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Default)]
pub struct BuiltinEndpointSet(pub u32);

impl BuiltinEndpointSet {
    // RTPS 2.5 Sec. 9.3.2.12. 6-9는 2.4에서 폐기되었다.
    pub const PARTICIPANT_ANNOUNCER: u32 = 1 << 0;
    pub const PARTICIPANT_DETECTOR: u32 = 1 << 1;
    pub const PUBLICATIONS_ANNOUNCER: u32 = 1 << 2;
    pub const PUBLICATIONS_DETECTOR: u32 = 1 << 3;
    pub const SUBSCRIPTIONS_ANNOUNCER: u32 = 1 << 4;
    pub const SUBSCRIPTIONS_DETECTOR: u32 = 1 << 5;
    pub const PARTICIPANT_MESSAGE_DATA_WRITER: u32 = 1 << 10;
    pub const PARTICIPANT_MESSAGE_DATA_READER: u32 = 1 << 11;
    pub const TOPICS_ANNOUNCER: u32 = 1 << 28;
    pub const TOPICS_DETECTOR: u32 = 1 << 29;

    pub const fn contains(self, bits: u32) -> bool {
        self.0 & bits == bits
    }
}

impl fmt::Debug for BuiltinEndpointSet {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "BuiltinEndpointSet({:#010x})", self.0)
    }
}

impl CdrSerialize for BuiltinEndpointSet {
    fn serialize(&self, w: &mut CdrWriter) -> Result<(), CdrError> {
        w.write_u32(self.0);
        Ok(())
    }
}

impl CdrDeserialize for BuiltinEndpointSet {
    fn deserialize(r: &mut mdds_cdr::CdrReader<'_>) -> Result<Self, CdrError> {
        Ok(BuiltinEndpointSet(r.read_u32()?))
    }
}

/// SPDPdiscoveredParticipantData (RTPS 2.5 Sec. 8.5.3.2 Table 8.78, Sec. 9.6.3.2).
///
/// 필드의 기본값은 그 파라미터가 없을 때의 값이다 (Table 9.19).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ParticipantData {
    /// 참가자와 그 안의 모든 엔드포인트가 함께 쓰는 GuidPrefix. 와이어에서는 PID_PARTICIPANT_GUID
    /// (entityId = ENTITYID_PARTICIPANT)로 온다. 따로 guidPrefix 파라미터를 보내지 않는다
    /// (Sec. 9.6.3.2 Table 9.17).
    pub guid_prefix: GuidPrefix,
    /// 없으면 받는 참가자 자신의 도메인이다 (Table 9.19). 그래서 `Option`으로 둔다.
    pub domain_id: Option<u32>,
    /// 기본값은 빈 문자열 (Table 9.19).
    pub domain_tag: String,
    pub protocol_version: ProtocolVersion,
    pub vendor_id: VendorId,
    /// 기본값 false (Table 9.19).
    pub expects_inline_qos: bool,
    /// 내장 엔드포인트 (SPDP, SEDP 등)에 보낼 주소.
    pub metatraffic_unicast_locators: Vec<Locator>,
    pub metatraffic_multicast_locators: Vec<Locator>,
    /// 사용자 엔드포인트가 자기 주소를 따로 알리지 않을 때 쓸 주소.
    pub default_unicast_locators: Vec<Locator>,
    pub default_multicast_locators: Vec<Locator>,
    pub available_builtin_endpoints: BuiltinEndpointSet,
    /// 기본값 {100, 0} (Table 9.19).
    pub lease_duration: DurationT,
    pub manual_liveliness_count: Option<i32>,
    pub builtin_endpoint_qos: Option<u32>,
    /// DDS의 ParticipantBuiltinTopicData::user_data (DDS 1.4 Sec. 2.2.5). 기본값은 빈 sequence.
    pub user_data: Vec<u8>,
}

/// SPDPdiscoveredParticipantData를 읽거나 쓰다 난 오류.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ParticipantDataError {
    /// 페이로드가 ParameterList가 아니거나 목록이 깨졌다.
    List(ParameterListError),
    /// 파라미터 값을 그 타입으로 읽을 수 없다.
    Value { id: ParameterId, error: CdrError },
    /// 기본값이 없는 (Table 9.19의 N/A) 파라미터가 없다.
    Missing(ParameterId),
    /// 모르는 파라미터에 must-understand 비트가 있다. 이 DATA 전체를 무시해야 한다 (Table 9.6).
    MustUnderstand(ParameterId),
    /// PID_PARTICIPANT_GUID의 entityId가 ENTITYID_PARTICIPANT가 아니다.
    NotParticipantGuid(Guid),
    /// 공지를 RTPS 메시지로 쓸 수 없다. DATA 하나만 담으므로 실제로는 생기지 않는다.
    Message(MessageError),
}

impl fmt::Display for ParticipantDataError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            ParticipantDataError::List(e) => write!(f, "{e}"),
            ParticipantDataError::Value { id, error } => {
                write!(f, "parameter {:#06x}: {error}", id.0)
            }
            ParticipantDataError::Missing(id) => {
                write!(f, "required parameter {:#06x} is missing", id.0)
            }
            ParticipantDataError::MustUnderstand(id) => write!(
                f,
                "unknown parameter {:#06x} has the must-understand bit",
                id.0
            ),
            ParticipantDataError::NotParticipantGuid(guid) => {
                write!(f, "{guid:?} is not a participant GUID")
            }
            ParticipantDataError::Message(e) => write!(f, "{e}"),
        }
    }
}

impl std::error::Error for ParticipantDataError {}

impl From<ParameterListError> for ParticipantDataError {
    fn from(e: ParameterListError) -> Self {
        ParticipantDataError::List(e)
    }
}

/// 이 모듈이 값을 해석하는 파라미터인가. 아니면 건너뛴다 (must-understand 비트가 없을 때).
pub(crate) fn is_known(id: ParameterId) -> bool {
    matches!(
        id,
        pid::PARTICIPANT_LEASE_DURATION
            | pid::DOMAIN_ID
            | pid::DOMAIN_TAG
            | pid::PROTOCOL_VERSION
            | pid::VENDORID
            | pid::USER_DATA
            | pid::DEFAULT_UNICAST_LOCATOR
            | pid::DEFAULT_MULTICAST_LOCATOR
            | pid::METATRAFFIC_UNICAST_LOCATOR
            | pid::METATRAFFIC_MULTICAST_LOCATOR
            | pid::PARTICIPANT_MANUAL_LIVELINESS_COUNT
            | pid::EXPECTS_INLINE_QOS
            | pid::PARTICIPANT_GUID
            | pid::BUILTIN_ENDPOINT_SET
            | pid::BUILTIN_ENDPOINT_QOS
    )
}

fn read<T: CdrDeserialize>(p: &Parameter<'_>, e: Endianness) -> Result<T, ParticipantDataError> {
    p.read(e)
        .map_err(|error| ParticipantDataError::Value { id: p.id, error })
}

/// PID_PARTICIPANT_GUID 값을 읽고 참가자의 GUID인지 확인한다.
pub(crate) fn read_participant_guid(
    p: &Parameter<'_>,
    e: Endianness,
) -> Result<GuidPrefix, ParticipantDataError> {
    let guid: Guid = read(p, e)?;
    if guid.entity_id != EntityId::PARTICIPANT {
        return Err(ParticipantDataError::NotParticipantGuid(guid));
    }
    Ok(guid.prefix)
}

impl ParticipantData {
    /// 기본값으로 채운 참가자 정보. 필수 필드만 받는다.
    pub fn new(guid_prefix: GuidPrefix, vendor_id: VendorId) -> Self {
        ParticipantData {
            guid_prefix,
            domain_id: None,
            domain_tag: String::new(),
            protocol_version: ProtocolVersion::V2_5,
            vendor_id,
            expects_inline_qos: false,
            metatraffic_unicast_locators: Vec::new(),
            metatraffic_multicast_locators: Vec::new(),
            default_unicast_locators: Vec::new(),
            default_multicast_locators: Vec::new(),
            available_builtin_endpoints: BuiltinEndpointSet::default(),
            lease_duration: DurationT::from_secs(100),
            manual_liveliness_count: None,
            builtin_endpoint_qos: None,
            user_data: Vec::new(),
        }
    }

    /// [`Self::from_parameters`]가 값을 해석하는 파라미터 id인가.
    pub fn understands(id: ParameterId) -> bool {
        is_known(id)
    }

    /// 참가자의 GUID (prefix + ENTITYID_PARTICIPANT). 내장 토픽의 key다 (Table 9.19).
    pub const fn guid(&self) -> Guid {
        Guid {
            prefix: self.guid_prefix,
            entity_id: EntityId::PARTICIPANT,
        }
    }

    /// ParameterList를 읽는다.
    ///
    /// 모르는 파라미터는 건너뛴다. 벤더 전용 id (0x8000 비트)도 모르는 것으로 본다. 같은
    /// 번호를 벤더마다 다른 뜻으로 쓰기 때문이다. 모르는 id에 must-understand 비트 (0x4000)가
    /// 있으면 오류다 (RTPS 2.5 Sec. 9.4.2.11.2 Table 9.6).
    pub fn from_parameters(
        list: &ParameterList<'_>,
        e: Endianness,
    ) -> Result<Self, ParticipantDataError> {
        let mut guid_prefix = None;
        let mut protocol_version = None;
        let mut vendor_id = None;
        let mut available_builtin_endpoints = None;
        let mut data = ParticipantData::new(GuidPrefix::UNKNOWN, VendorId::UNKNOWN);

        for p in &list.parameters {
            match p.id {
                pid::PARTICIPANT_GUID => guid_prefix = Some(read_participant_guid(p, e)?),
                pid::PROTOCOL_VERSION => protocol_version = Some(read(p, e)?),
                pid::VENDORID => vendor_id = Some(read(p, e)?),
                pid::BUILTIN_ENDPOINT_SET => available_builtin_endpoints = Some(read(p, e)?),
                pid::DOMAIN_ID => data.domain_id = Some(read(p, e)?),
                pid::DOMAIN_TAG => data.domain_tag = read(p, e)?,
                pid::EXPECTS_INLINE_QOS => data.expects_inline_qos = read(p, e)?,
                pid::METATRAFFIC_UNICAST_LOCATOR => {
                    data.metatraffic_unicast_locators.push(read(p, e)?);
                }
                pid::METATRAFFIC_MULTICAST_LOCATOR => {
                    data.metatraffic_multicast_locators.push(read(p, e)?);
                }
                pid::DEFAULT_UNICAST_LOCATOR => data.default_unicast_locators.push(read(p, e)?),
                pid::DEFAULT_MULTICAST_LOCATOR => {
                    data.default_multicast_locators.push(read(p, e)?);
                }
                pid::PARTICIPANT_LEASE_DURATION => data.lease_duration = read(p, e)?,
                pid::PARTICIPANT_MANUAL_LIVELINESS_COUNT => {
                    data.manual_liveliness_count = Some(read(p, e)?);
                }
                pid::BUILTIN_ENDPOINT_QOS => data.builtin_endpoint_qos = Some(read(p, e)?),
                pid::USER_DATA => data.user_data = read(p, e)?,
                id if id.must_understand() => {
                    return Err(ParticipantDataError::MustUnderstand(id));
                }
                // RTPS 2.5 Sec. 9.4.2.11.2 Table 9.6: 모르는 id는 건너뛴다.
                _ => {}
            }
        }

        // Table 9.19의 기본값이 N/A인 것 가운데 이 crate가 쓰는 것은 없으면 받지 않는다.
        data.guid_prefix =
            guid_prefix.ok_or(ParticipantDataError::Missing(pid::PARTICIPANT_GUID))?;
        data.protocol_version =
            protocol_version.ok_or(ParticipantDataError::Missing(pid::PROTOCOL_VERSION))?;
        data.vendor_id = vendor_id.ok_or(ParticipantDataError::Missing(pid::VENDORID))?;
        data.available_builtin_endpoints = available_builtin_endpoints
            .ok_or(ParticipantDataError::Missing(pid::BUILTIN_ENDPOINT_SET))?;
        Ok(data)
    }

    /// 디스커버리 DATA의 페이로드 (캡슐화 헤더 PL_CDR_BE / PL_CDR_LE + ParameterList)를 읽는다.
    pub fn from_payload(payload: &[u8]) -> Result<Self, ParticipantDataError> {
        let (list, e) = ParameterList::from_payload(payload)?;
        Self::from_parameters(&list, e)
    }

    /// 파라미터마다 (id, CDR로 쓴 값)을 만든다. 값은 4의 배수로 0을 채운다 (Sec. 9.4.2.11).
    ///
    /// 순서는 Table 8.78을 따른다. 기본값과 같은 선택 파라미터는 쓰지 않는다.
    pub fn to_parameter_values(
        &self,
        e: Endianness,
    ) -> Result<Vec<(ParameterId, Vec<u8>)>, ParticipantDataError> {
        let mut out = Vec::new();
        let mut put = |id: ParameterId, value: &dyn CdrSerialize| {
            let mut w = CdrWriter::new(e, XcdrVersion::V1);
            value
                .serialize(&mut w)
                .map_err(|error| ParticipantDataError::Value { id, error })?;
            let mut bytes = w.into_bytes();
            bytes.resize(bytes.len().next_multiple_of(4), 0);
            out.push((id, bytes));
            Ok::<(), ParticipantDataError>(())
        };

        if let Some(domain_id) = self.domain_id {
            put(pid::DOMAIN_ID, &domain_id)?;
        }
        if !self.domain_tag.is_empty() {
            put(pid::DOMAIN_TAG, &self.domain_tag)?;
        }
        put(pid::PROTOCOL_VERSION, &self.protocol_version)?;
        put(pid::PARTICIPANT_GUID, &self.guid())?;
        put(pid::VENDORID, &self.vendor_id)?;
        if self.expects_inline_qos {
            put(pid::EXPECTS_INLINE_QOS, &true)?;
        }
        for locator in &self.metatraffic_unicast_locators {
            put(pid::METATRAFFIC_UNICAST_LOCATOR, locator)?;
        }
        for locator in &self.metatraffic_multicast_locators {
            put(pid::METATRAFFIC_MULTICAST_LOCATOR, locator)?;
        }
        for locator in &self.default_unicast_locators {
            put(pid::DEFAULT_UNICAST_LOCATOR, locator)?;
        }
        for locator in &self.default_multicast_locators {
            put(pid::DEFAULT_MULTICAST_LOCATOR, locator)?;
        }
        put(pid::BUILTIN_ENDPOINT_SET, &self.available_builtin_endpoints)?;
        put(pid::PARTICIPANT_LEASE_DURATION, &self.lease_duration)?;
        if let Some(count) = self.manual_liveliness_count {
            put(pid::PARTICIPANT_MANUAL_LIVELINESS_COUNT, &count)?;
        }
        if let Some(qos) = self.builtin_endpoint_qos {
            put(pid::BUILTIN_ENDPOINT_QOS, &qos)?;
        }
        if !self.user_data.is_empty() {
            put(pid::USER_DATA, &self.user_data)?;
        }
        Ok(out)
    }

    /// 페이로드 (PL_CDR 캡슐화 헤더 + ParameterList + PID_SENTINEL)를 만든다.
    pub fn to_payload(&self, e: Endianness) -> Result<Vec<u8>, ParticipantDataError> {
        let values = self.to_parameter_values(e)?;
        parameter_list_payload(&values, e)
    }
}

/// (id, 값) 목록을 PL_CDR 페이로드로 만든다. key만 싣는 DATA도 같은 함수를 쓴다.
pub(crate) fn parameter_list_payload(
    values: &[(ParameterId, Vec<u8>)],
    e: Endianness,
) -> Result<Vec<u8>, ParticipantDataError> {
    let list = ParameterList {
        parameters: values
            .iter()
            .map(|(id, value)| Parameter { id: *id, value })
            .collect(),
    };
    let mut w = CdrWriter::new(e, XcdrVersion::V1);
    list.encode(&mut w)?;
    let body = w.into_bytes();
    let representation = match e {
        Endianness::Big => RepresentationId::PL_CDR_BE,
        Endianness::Little => RepresentationId::PL_CDR_LE,
    };
    // ParameterList는 늘 4의 배수 길이라 끝 패딩이 없다.
    let mut payload = EncapsulationHeader::for_data_len(representation, body.len())
        .to_bytes()
        .to_vec();
    payload.extend_from_slice(&body);
    Ok(payload)
}

#[cfg(test)]
mod tests {
    use super::*;
    use core::net::Ipv4Addr;

    const PREFIX: GuidPrefix = GuidPrefix([0x01, 0x0f, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10]);

    fn sample() -> ParticipantData {
        let mut data = ParticipantData::new(PREFIX, VendorId([0x01, 0x0f]));
        data.domain_id = Some(0);
        data.metatraffic_unicast_locators = vec![Locator::udpv4(Ipv4Addr::new(10, 0, 0, 1), 7410)];
        data.metatraffic_multicast_locators =
            vec![Locator::udpv4(Ipv4Addr::new(239, 255, 0, 1), 7400)];
        data.default_unicast_locators = vec![Locator::udpv4(Ipv4Addr::new(10, 0, 0, 1), 7411)];
        data.available_builtin_endpoints = BuiltinEndpointSet(
            BuiltinEndpointSet::PARTICIPANT_ANNOUNCER | BuiltinEndpointSet::PARTICIPANT_DETECTOR,
        );
        data.lease_duration = DurationT::from_secs(20);
        data
    }

    /// 파라미터 하나 (id, 길이, 값)를 리틀 엔디안 바이트로.
    fn param(id: u16, value: &[u8]) -> Vec<u8> {
        let mut out = id.to_le_bytes().to_vec();
        out.extend_from_slice(&(value.len() as u16).to_le_bytes());
        out.extend_from_slice(value);
        out
    }

    /// 필수 파라미터 넷과 `extra`, PID_SENTINEL로 된 PL_CDR_LE 페이로드.
    fn payload_with(extra: &[Vec<u8>]) -> Vec<u8> {
        let mut out = vec![0x00, 0x03, 0x00, 0x00];
        out.extend(param(0x0015, &[2, 5, 0, 0]));
        out.extend(param(0x0016, &[0x01, 0x0f, 0, 0]));
        let mut guid = PREFIX.0.to_vec();
        guid.extend_from_slice(&[0, 0, 1, 0xc1]);
        out.extend(param(0x0050, &guid));
        out.extend(param(0x0058, &[0x3f, 0x0c, 0, 0]));
        for p in extra {
            out.extend_from_slice(p);
        }
        out.extend(param(0x0001, &[]));
        out
    }

    #[test]
    fn round_trip_in_both_endiannesses() {
        let data = sample();
        for e in [Endianness::Little, Endianness::Big] {
            let payload = data.to_payload(e).unwrap();
            assert_eq!(ParticipantData::from_payload(&payload), Ok(data.clone()));
        }
    }

    #[test]
    fn payload_starts_with_pl_cdr_header_and_ends_with_sentinel() {
        let payload = sample().to_payload(Endianness::Little).unwrap();
        assert_eq!(payload[..4], [0x00, 0x03, 0x00, 0x00]);
        assert_eq!(payload[payload.len() - 4..], [0x01, 0x00, 0x00, 0x00]);
        let payload = sample().to_payload(Endianness::Big).unwrap();
        assert_eq!(payload[..4], [0x00, 0x02, 0x00, 0x00]);
    }

    #[test]
    fn missing_optional_parameters_take_the_table_9_19_defaults() {
        let data = ParticipantData::from_payload(&payload_with(&[])).unwrap();
        assert_eq!(data.domain_id, None);
        assert_eq!(data.domain_tag, "");
        assert!(!data.expects_inline_qos);
        assert_eq!(data.lease_duration, DurationT::from_secs(100));
        assert!(data.metatraffic_unicast_locators.is_empty());
        assert_eq!(data.available_builtin_endpoints, BuiltinEndpointSet(0x0c3f));
        assert!(
            data.available_builtin_endpoints
                .contains(BuiltinEndpointSet::PARTICIPANT_MESSAGE_DATA_READER)
        );
    }

    #[test]
    fn required_parameters_must_be_present() {
        let payload = [0x00, 0x03, 0x00, 0x00, 0x01, 0x00, 0x00, 0x00];
        assert_eq!(
            ParticipantData::from_payload(&payload),
            Err(ParticipantDataError::Missing(pid::PARTICIPANT_GUID))
        );
    }

    #[test]
    fn unknown_and_vendor_specific_parameters_are_skipped() {
        let payload = payload_with(&[
            param(0x0062, &[3, 0, 0, 0, b'a', b'b', 0, 0]), // PID_ENTITY_NAME: 해석하지 않는다
            param(0x8007, &[1, 0, 0, 0]),                   // 벤더 전용
            param(0x3fff, &[]),                             // 이 판에 없는 id
        ]);
        assert!(ParticipantData::from_payload(&payload).is_ok());
    }

    #[test]
    fn unknown_must_understand_parameter_rejects_the_whole_data() {
        let payload = payload_with(&[param(0x4fff, &[0, 0, 0, 0])]);
        assert_eq!(
            ParticipantData::from_payload(&payload),
            Err(ParticipantDataError::MustUnderstand(ParameterId(0x4fff)))
        );
        // 벤더 전용이어도 must-understand 비트가 있으면 같다.
        let payload = payload_with(&[param(0xc001, &[0, 0, 0, 0])]);
        assert_eq!(
            ParticipantData::from_payload(&payload),
            Err(ParticipantDataError::MustUnderstand(ParameterId(0xc001)))
        );
    }

    #[test]
    fn domain_tag_has_the_must_understand_bit_and_is_understood() {
        assert!(pid::DOMAIN_TAG.must_understand());
        let payload = payload_with(&[param(0x4014, &[2, 0, 0, 0, b'A', 0, 0, 0])]);
        let data = ParticipantData::from_payload(&payload).unwrap();
        assert_eq!(data.domain_tag, "A");
    }

    #[test]
    fn participant_guid_must_name_the_participant_entity() {
        let mut payload = payload_with(&[]);
        // 셋째 파라미터 (GUID)의 entityKind를 0xc1에서 0xc2로 바꾼다.
        let at = 4 + 8 + 8 + 4 + 15;
        assert_eq!(payload[at], 0xc1);
        payload[at] = 0xc2;
        assert!(matches!(
            ParticipantData::from_payload(&payload),
            Err(ParticipantDataError::NotParticipantGuid(_))
        ));
    }

    #[test]
    fn locators_keep_their_order_and_may_repeat() {
        let a = Locator::udpv4(Ipv4Addr::new(10, 0, 0, 1), 1);
        let b = Locator::udpv4(Ipv4Addr::new(10, 0, 0, 2), 2);
        let mut data = sample();
        data.default_unicast_locators = vec![a, b];
        let payload = data.to_payload(Endianness::Little).unwrap();
        let back = ParticipantData::from_payload(&payload).unwrap();
        assert_eq!(back.default_unicast_locators, [a, b]);
    }

    #[test]
    fn truncated_value_is_an_error_not_a_panic() {
        // PID_PARTICIPANT_LEASE_DURATION에 4바이트만 싣는다.
        let payload = payload_with(&[param(0x0002, &[10, 0, 0, 0])]);
        assert!(matches!(
            ParticipantData::from_payload(&payload),
            Err(ParticipantDataError::Value {
                id: pid::PARTICIPANT_LEASE_DURATION,
                ..
            })
        ));
    }
}
