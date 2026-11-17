//! 서브메시지: 4바이트 헤더와 내용 (RTPS 2.5 Sec. 8.3.8, 9.4.5).
//!
//! 여기서 하는 일은 바이트와 구조체 사이의 변환뿐이다. 서브메시지를 언제 보내고 받으면
//! 무엇을 하는지는 writer / reader의 상태 머신이 정한다 (chapter8, chapter10).

use mdds_cdr::{CdrError, CdrReader, CdrWriter, Endianness, XcdrVersion};

use crate::parameter::{ParameterList, ParameterListError};
use crate::types::{
    EntityId, GuidPrefix, ProtocolVersion, SequenceNumber, SequenceNumberSet, Time, VendorId,
};

/// 서브메시지 종류 (Sec. 9.4.5.1.1). 0x80 ~ 0xff는 벤더 전용이다.
pub mod id {
    pub const PAD: u8 = 0x01;
    pub const ACKNACK: u8 = 0x06;
    pub const HEARTBEAT: u8 = 0x07;
    pub const GAP: u8 = 0x08;
    pub const INFO_TS: u8 = 0x09;
    pub const INFO_SRC: u8 = 0x0c;
    pub const INFO_DST: u8 = 0x0e;
    pub const DATA: u8 = 0x15;
}

/// 모든 서브메시지의 flags 최하위 비트. 1이면 리틀 엔디안 (Sec. 9.4.5.1.2).
const FLAG_ENDIANNESS: u8 = 0x01;

/// writer / reader가 자주 주고받는 횟수 값. HEARTBEAT와 ACKNACK의 count (Sec. 9.4.2.13).
pub type Count = i32;

/// 서브메시지 하나의 내용을 읽다 난 오류.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SubmessageError {
    /// 내용이 고정 필드보다 짧거나 (Sec. 8.3.8의 "submessageLength is too small"),
    /// SequenceNumberSet의 numBits가 256을 넘는다.
    Truncated(CdrError),
    /// DATA의 D와 K 플래그가 함께 있다 (Sec. 9.4.5.4.1).
    DataAndKeyFlags,
    /// DATA의 octetsToInlineQos가 그 뒤 고정 필드 (16바이트)보다 작다.
    OctetsToInlineQos(u16),
    /// DATA의 inlineQos를 읽지 못했다.
    InlineQos(ParameterListError),
    /// 쓸 때: 페이로드의 길이가 4의 배수가 아니다. 다음 서브메시지가 4바이트 경계에
    /// 오지 않는다 (Sec. 9.4.1). 끝 패딩은 페이로드를 만드는 쪽이 넣는다.
    UnalignedPayload { len: usize },
}

impl core::fmt::Display for SubmessageError {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        match self {
            SubmessageError::Truncated(e) => write!(f, "submessage is too short: {e}"),
            SubmessageError::DataAndKeyFlags => write!(f, "DATA has both D and K flags"),
            SubmessageError::OctetsToInlineQos(n) => {
                write!(f, "octetsToInlineQos {n} is smaller than 16")
            }
            SubmessageError::InlineQos(e) => write!(f, "invalid inlineQos: {e}"),
            SubmessageError::UnalignedPayload { len } => {
                write!(f, "payload length {len} is not a multiple of 4")
            }
        }
    }
}

impl std::error::Error for SubmessageError {}

impl From<CdrError> for SubmessageError {
    fn from(e: CdrError) -> Self {
        SubmessageError::Truncated(e)
    }
}

/// 서브메시지 헤더 4바이트 (Sec. 9.4.5.1).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SubmessageHeader {
    pub id: u8,
    pub flags: u8,
    /// 내용의 첫 바이트부터 다음 서브메시지 헤더까지의 바이트 수.
    pub octets_to_next_header: u16,
}

impl SubmessageHeader {
    pub const LEN: usize = 4;

    /// 이 서브메시지의 엔디안. 길이 필드부터 이 엔디안으로 읽는다.
    pub const fn endianness(&self) -> Endianness {
        endianness_of(self.flags)
    }

    pub fn decode(bytes: [u8; 4]) -> Self {
        let [id, flags, l0, l1] = bytes;
        let octets_to_next_header = match endianness_of(flags) {
            Endianness::Big => u16::from_be_bytes([l0, l1]),
            Endianness::Little => u16::from_le_bytes([l0, l1]),
        };
        SubmessageHeader {
            id,
            flags,
            octets_to_next_header,
        }
    }

    pub fn encode(&self) -> [u8; 4] {
        let [l0, l1] = match self.endianness() {
            Endianness::Big => self.octets_to_next_header.to_be_bytes(),
            Endianness::Little => self.octets_to_next_header.to_le_bytes(),
        };
        [self.id, self.flags, l0, l1]
    }
}

const fn endianness_of(flags: u8) -> Endianness {
    if flags & FLAG_ENDIANNESS != 0 {
        Endianness::Little
    } else {
        Endianness::Big
    }
}

const fn endianness_flag(endianness: Endianness) -> u8 {
    match endianness {
        Endianness::Big => 0,
        Endianness::Little => FLAG_ENDIANNESS,
    }
}

const fn flag(set: bool, bit: u8) -> u8 {
    if set { bit } else { 0 }
}

/// DATA의 serializedPayload. D 플래그면 샘플의 값, K 플래그면 key다 (Sec. 9.4.5.4.1).
///
/// 바이트는 캡슐화 헤더 4바이트부터 서브메시지 끝까지다. 해석은 mdds-cdr이 한다.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SerializedPayload<'a> {
    Data(&'a [u8]),
    Key(&'a [u8]),
}

impl<'a> SerializedPayload<'a> {
    pub const fn bytes(&self) -> &'a [u8] {
        match self {
            SerializedPayload::Data(bytes) | SerializedPayload::Key(bytes) => bytes,
        }
    }
}

/// DATA: writer가 reader에게 change 하나를 전한다 (Sec. 8.3.8.2, 9.4.5.4).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Data<'a> {
    pub endianness: Endianness,
    /// N 플래그. 페이로드가 RTPS 2.5 Sec. 10의 형식이 아니다 (예: DDS-Security가 바꾼 것).
    pub non_standard_payload: bool,
    /// ENTITYID_UNKNOWN이면 그 writer와 매칭된 모든 reader가 대상이다.
    pub reader_id: EntityId,
    pub writer_id: EntityId,
    pub writer_sn: SequenceNumber,
    pub inline_qos: Option<ParameterList<'a>>,
    pub payload: Option<SerializedPayload<'a>>,
}

impl<'a> Data<'a> {
    const FLAG_INLINE_QOS: u8 = 0x02;
    const FLAG_DATA: u8 = 0x04;
    const FLAG_KEY: u8 = 0x08;
    const FLAG_NON_STANDARD_PAYLOAD: u8 = 0x10;
    /// octetsToInlineQos 뒤의 고정 필드: readerId 4 + writerId 4 + writerSN 8.
    const OCTETS_TO_INLINE_QOS: u16 = 16;

    fn decode(flags: u8, body: &'a [u8]) -> Result<Self, SubmessageError> {
        let endianness = endianness_of(flags);
        let has_data = flags & Self::FLAG_DATA != 0;
        let has_key = flags & Self::FLAG_KEY != 0;
        if has_data && has_key {
            return Err(SubmessageError::DataAndKeyFlags);
        }
        let mut r = CdrReader::new(body, endianness, XcdrVersion::V1);
        // extraFlags: 이 버전은 0으로 보내고 받는 쪽은 해석하지 않는다.
        let _extra_flags = r.read_u16()?;
        let octets_to_inline_qos = r.read_u16()?;
        if octets_to_inline_qos < Self::OCTETS_TO_INLINE_QOS {
            return Err(SubmessageError::OctetsToInlineQos(octets_to_inline_qos));
        }
        let reader_id = r.read()?;
        let writer_id = r.read()?;
        let writer_sn = r.read()?;
        // RTPS 2.5 Sec. 9.4.5.4.3: 뒤 버전이 고정 필드를 더해도 읽을 수 있도록, inlineQos의
        // 위치는 늘 octetsToInlineQos로 찾는다.
        r.read_bytes(usize::from(
            octets_to_inline_qos - Self::OCTETS_TO_INLINE_QOS,
        ))?;
        let mut rest = r.read_bytes(r.remaining())?;
        let inline_qos = if flags & Self::FLAG_INLINE_QOS != 0 {
            let (list, consumed) =
                ParameterList::decode(rest, endianness).map_err(SubmessageError::InlineQos)?;
            rest = &rest[consumed..];
            Some(list)
        } else {
            None
        };
        let payload = if has_data {
            Some(SerializedPayload::Data(rest))
        } else if has_key {
            Some(SerializedPayload::Key(rest))
        } else {
            None
        };
        Ok(Data {
            endianness,
            non_standard_payload: flags & Self::FLAG_NON_STANDARD_PAYLOAD != 0,
            reader_id,
            writer_id,
            writer_sn,
            inline_qos,
            payload,
        })
    }

    fn flags(&self) -> u8 {
        endianness_flag(self.endianness)
            | flag(self.inline_qos.is_some(), Self::FLAG_INLINE_QOS)
            | flag(
                matches!(self.payload, Some(SerializedPayload::Data(_))),
                Self::FLAG_DATA,
            )
            | flag(
                matches!(self.payload, Some(SerializedPayload::Key(_))),
                Self::FLAG_KEY,
            )
            | flag(self.non_standard_payload, Self::FLAG_NON_STANDARD_PAYLOAD)
    }

    fn encode(&self, w: &mut CdrWriter) -> Result<(), SubmessageError> {
        w.write_u16(0);
        w.write_u16(Self::OCTETS_TO_INLINE_QOS);
        w.write(&self.reader_id)?;
        w.write(&self.writer_id)?;
        w.write(&self.writer_sn)?;
        if let Some(inline_qos) = &self.inline_qos {
            inline_qos.encode(w).map_err(SubmessageError::InlineQos)?;
        }
        if let Some(payload) = &self.payload {
            let len = payload.bytes().len();
            if !len.is_multiple_of(4) {
                return Err(SubmessageError::UnalignedPayload { len });
            }
            w.write_bytes(payload.bytes());
        }
        Ok(())
    }

    /// Sec. 8.3.8.2.3: writerSN은 1 이상이어야 한다.
    pub const fn is_valid(&self) -> bool {
        self.writer_sn.0 >= 1
    }
}

/// HEARTBEAT: writer가 가지고 있는 번호의 범위를 알린다 (Sec. 8.3.8.6, 9.4.5.7).
///
/// G 플래그 (그룹 정보 currentGSN / firstGSN / lastGSN)는 해석하지 않는다.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Heartbeat {
    pub endianness: Endianness,
    /// F 플래그. 1이면 reader가 답하지 않아도 된다.
    pub final_flag: bool,
    /// L 플래그. writer의 수동 liveliness를 갱신한다.
    pub liveliness_flag: bool,
    pub reader_id: EntityId,
    pub writer_id: EntityId,
    pub first_sn: SequenceNumber,
    pub last_sn: SequenceNumber,
    pub count: Count,
}

impl Heartbeat {
    const FLAG_FINAL: u8 = 0x02;
    const FLAG_LIVELINESS: u8 = 0x04;

    fn decode(flags: u8, body: &[u8]) -> Result<Self, SubmessageError> {
        let endianness = endianness_of(flags);
        let mut r = CdrReader::new(body, endianness, XcdrVersion::V1);
        Ok(Heartbeat {
            endianness,
            final_flag: flags & Self::FLAG_FINAL != 0,
            liveliness_flag: flags & Self::FLAG_LIVELINESS != 0,
            reader_id: r.read()?,
            writer_id: r.read()?,
            first_sn: r.read()?,
            last_sn: r.read()?,
            count: r.read()?,
        })
    }

    fn flags(&self) -> u8 {
        endianness_flag(self.endianness)
            | flag(self.final_flag, Self::FLAG_FINAL)
            | flag(self.liveliness_flag, Self::FLAG_LIVELINESS)
    }

    fn encode(&self, w: &mut CdrWriter) -> Result<(), SubmessageError> {
        w.write(&self.reader_id)?;
        w.write(&self.writer_id)?;
        w.write(&self.first_sn)?;
        w.write(&self.last_sn)?;
        w.write(&self.count)?;
        Ok(())
    }

    /// Sec. 8.3.8.6.3: firstSN >= 1, lastSN >= 0, lastSN >= firstSN - 1.
    /// lastSN = firstSN - 1은 "가진 것이 없다"는 뜻으로 쓰인다.
    pub const fn is_valid(&self) -> bool {
        self.first_sn.0 >= 1 && self.last_sn.0 >= 0 && self.last_sn.0 >= self.first_sn.0 - 1
    }
}

/// ACKNACK: reader가 받은 번호와 못 받은 번호를 알린다 (Sec. 8.3.8.1, 9.4.5.3).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AckNack {
    pub endianness: Endianness,
    /// F 플래그. 0이면 writer가 HEARTBEAT로 답해야 한다.
    pub final_flag: bool,
    pub reader_id: EntityId,
    pub writer_id: EntityId,
    /// bitmapBase 앞까지는 모두 받았고, 집합에 든 번호는 받지 못했다.
    pub reader_sn_state: SequenceNumberSet,
    pub count: Count,
}

impl AckNack {
    const FLAG_FINAL: u8 = 0x02;

    fn decode(flags: u8, body: &[u8]) -> Result<Self, SubmessageError> {
        let endianness = endianness_of(flags);
        let mut r = CdrReader::new(body, endianness, XcdrVersion::V1);
        Ok(AckNack {
            endianness,
            final_flag: flags & Self::FLAG_FINAL != 0,
            reader_id: r.read()?,
            writer_id: r.read()?,
            reader_sn_state: r.read()?,
            count: r.read()?,
        })
    }

    fn flags(&self) -> u8 {
        endianness_flag(self.endianness) | flag(self.final_flag, Self::FLAG_FINAL)
    }

    fn encode(&self, w: &mut CdrWriter) -> Result<(), SubmessageError> {
        w.write(&self.reader_id)?;
        w.write(&self.writer_id)?;
        w.write(&self.reader_sn_state)?;
        w.write(&self.count)?;
        Ok(())
    }

    /// Sec. 8.3.8.1.3: readerSNState가 유효해야 한다 (bitmapBase >= 1).
    pub const fn is_valid(&self) -> bool {
        self.reader_sn_state.is_valid()
    }
}

/// GAP: writer가 더는 보내지 않을 번호를 알린다 (Sec. 8.3.8.4, 9.4.5.6).
///
/// gapStart부터 gapList.bitmapBase - 1까지와 gapList에 든 번호가 대상이다.
/// G / F 플래그 (gapStartGSN, gapEndGSN, filteredCount)는 해석하지 않는다.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Gap {
    pub endianness: Endianness,
    pub reader_id: EntityId,
    pub writer_id: EntityId,
    pub gap_start: SequenceNumber,
    pub gap_list: SequenceNumberSet,
}

impl Gap {
    fn decode(flags: u8, body: &[u8]) -> Result<Self, SubmessageError> {
        let endianness = endianness_of(flags);
        let mut r = CdrReader::new(body, endianness, XcdrVersion::V1);
        Ok(Gap {
            endianness,
            reader_id: r.read()?,
            writer_id: r.read()?,
            gap_start: r.read()?,
            gap_list: r.read()?,
        })
    }

    fn encode(&self, w: &mut CdrWriter) -> Result<(), SubmessageError> {
        w.write(&self.reader_id)?;
        w.write(&self.writer_id)?;
        w.write(&self.gap_start)?;
        w.write(&self.gap_list)?;
        Ok(())
    }

    /// Sec. 8.3.8.4.3: gapStart >= 1이고 gapList가 유효해야 한다.
    pub const fn is_valid(&self) -> bool {
        self.gap_start.0 >= 1 && self.gap_list.is_valid()
    }
}

/// INFO_TS: 뒤따르는 서브메시지의 source timestamp (Sec. 8.3.8.11, 9.4.5.12).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct InfoTimestamp {
    pub endianness: Endianness,
    /// `None`은 I 플래그다: 뒤따르는 서브메시지에 timestamp가 없다.
    pub timestamp: Option<Time>,
}

impl InfoTimestamp {
    const FLAG_INVALIDATE: u8 = 0x02;

    fn decode(flags: u8, body: &[u8]) -> Result<Self, SubmessageError> {
        let endianness = endianness_of(flags);
        let timestamp = if flags & Self::FLAG_INVALIDATE != 0 {
            None
        } else {
            Some(CdrReader::new(body, endianness, XcdrVersion::V1).read()?)
        };
        Ok(InfoTimestamp {
            endianness,
            timestamp,
        })
    }

    fn flags(&self) -> u8 {
        endianness_flag(self.endianness) | flag(self.timestamp.is_none(), Self::FLAG_INVALIDATE)
    }

    fn encode(&self, w: &mut CdrWriter) -> Result<(), SubmessageError> {
        if let Some(timestamp) = &self.timestamp {
            w.write(timestamp)?;
        }
        Ok(())
    }
}

/// INFO_DST: 뒤따르는 서브메시지가 향하는 참가자 (Sec. 8.3.8.8, 9.4.5.9).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct InfoDestination {
    pub endianness: Endianness,
    pub guid_prefix: GuidPrefix,
}

impl InfoDestination {
    fn decode(flags: u8, body: &[u8]) -> Result<Self, SubmessageError> {
        let endianness = endianness_of(flags);
        Ok(InfoDestination {
            endianness,
            guid_prefix: CdrReader::new(body, endianness, XcdrVersion::V1).read()?,
        })
    }

    fn encode(&self, w: &mut CdrWriter) -> Result<(), SubmessageError> {
        w.write(&self.guid_prefix)?;
        Ok(())
    }
}

/// INFO_SRC: 뒤따르는 서브메시지를 실제로 만든 참가자 (Sec. 8.3.8.10, 9.4.5.11).
/// 다른 참가자의 메시지를 대신 전할 때 쓴다.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct InfoSource {
    pub endianness: Endianness,
    pub protocol_version: ProtocolVersion,
    pub vendor_id: VendorId,
    pub guid_prefix: GuidPrefix,
}

impl InfoSource {
    fn decode(flags: u8, body: &[u8]) -> Result<Self, SubmessageError> {
        let endianness = endianness_of(flags);
        let mut r = CdrReader::new(body, endianness, XcdrVersion::V1);
        let _unused = r.read_u32()?;
        Ok(InfoSource {
            endianness,
            protocol_version: r.read()?,
            vendor_id: r.read()?,
            guid_prefix: r.read()?,
        })
    }

    fn encode(&self, w: &mut CdrWriter) -> Result<(), SubmessageError> {
        w.write_u32(0);
        w.write(&self.protocol_version)?;
        w.write(&self.vendor_id)?;
        w.write(&self.guid_prefix)?;
        Ok(())
    }
}

/// PAD: 내용 없이 자리만 차지한다 (Sec. 8.3.8.13, 9.4.5.13).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Pad {
    pub endianness: Endianness,
    /// 헤더 뒤에 건너뛸 바이트 수. 쓸 때는 0으로 채운다.
    pub len: u16,
}

/// 이 crate가 해석하지 않는 서브메시지. 받은 바이트를 그대로 둔다.
///
/// 규격에 없는 id, 벤더 전용 id (0x80 이상), 아직 구현하지 않은 id (단편화, INFO_REPLY)가
/// 모두 여기로 온다. 받는 쪽은 길이만큼 건너뛰면 된다 (Sec. 8.3.4.1 규칙 3).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Unknown<'a> {
    pub id: u8,
    pub flags: u8,
    pub body: &'a [u8],
}

/// 서브메시지 하나.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Submessage<'a> {
    Data(Data<'a>),
    Heartbeat(Heartbeat),
    AckNack(AckNack),
    Gap(Gap),
    InfoTimestamp(InfoTimestamp),
    InfoDestination(InfoDestination),
    InfoSource(InfoSource),
    Pad(Pad),
    Unknown(Unknown<'a>),
}

impl<'a> Submessage<'a> {
    /// 헤더의 id와 flags, 그리고 내용 바이트로 서브메시지를 읽는다.
    ///
    /// 내용 뒤에 남는 바이트는 무시한다. 뒤 버전이 필드를 덧붙여도 다음 서브메시지는
    /// 헤더의 길이로 찾기 때문이다 (Sec. 8.3.4.1 규칙 5).
    pub fn decode(id: u8, flags: u8, body: &'a [u8]) -> Result<Self, SubmessageError> {
        Ok(match id {
            id::DATA => Submessage::Data(Data::decode(flags, body)?),
            id::HEARTBEAT => Submessage::Heartbeat(Heartbeat::decode(flags, body)?),
            id::ACKNACK => Submessage::AckNack(AckNack::decode(flags, body)?),
            id::GAP => Submessage::Gap(Gap::decode(flags, body)?),
            id::INFO_TS => Submessage::InfoTimestamp(InfoTimestamp::decode(flags, body)?),
            id::INFO_DST => Submessage::InfoDestination(InfoDestination::decode(flags, body)?),
            id::INFO_SRC => Submessage::InfoSource(InfoSource::decode(flags, body)?),
            id::PAD => Submessage::Pad(Pad {
                endianness: endianness_of(flags),
                // 내용의 길이는 헤더의 16비트 필드에서 왔거나 그보다 짧다.
                len: u16::try_from(body.len()).unwrap_or(u16::MAX),
            }),
            _ => Submessage::Unknown(Unknown { id, flags, body }),
        })
    }

    /// 헤더에 쓸 id.
    pub const fn id(&self) -> u8 {
        match self {
            Submessage::Data(_) => id::DATA,
            Submessage::Heartbeat(_) => id::HEARTBEAT,
            Submessage::AckNack(_) => id::ACKNACK,
            Submessage::Gap(_) => id::GAP,
            Submessage::InfoTimestamp(_) => id::INFO_TS,
            Submessage::InfoDestination(_) => id::INFO_DST,
            Submessage::InfoSource(_) => id::INFO_SRC,
            Submessage::Pad(_) => id::PAD,
            Submessage::Unknown(unknown) => unknown.id,
        }
    }

    /// 헤더에 쓸 flags. 이 버전이 쓰지 않는 비트는 0이다 (Sec. 9.4.5.1.2).
    pub fn flags(&self) -> u8 {
        match self {
            Submessage::Data(data) => data.flags(),
            Submessage::Heartbeat(heartbeat) => heartbeat.flags(),
            Submessage::AckNack(acknack) => acknack.flags(),
            Submessage::Gap(gap) => endianness_flag(gap.endianness),
            Submessage::InfoTimestamp(info) => info.flags(),
            Submessage::InfoDestination(info) => endianness_flag(info.endianness),
            Submessage::InfoSource(info) => endianness_flag(info.endianness),
            Submessage::Pad(pad) => endianness_flag(pad.endianness),
            Submessage::Unknown(unknown) => unknown.flags,
        }
    }

    /// 내용 바이트 (헤더 제외). 구조체에 있는 것만 쓰고 바이트를 더하지 않는다.
    ///
    /// 서브메시지는 메시지 시작 기준 4바이트 경계에서 시작해야 한다 (Sec. 9.4.1). 고정 필드는
    /// 모두 4의 배수라 저절로 맞고, 길이가 자유로운 DATA의 페이로드만 쓸 때 검사한다.
    pub fn encode_body(&self) -> Result<Vec<u8>, SubmessageError> {
        let mut w = CdrWriter::new(endianness_of(self.flags()), XcdrVersion::V1);
        match self {
            Submessage::Data(data) => data.encode(&mut w)?,
            Submessage::Heartbeat(heartbeat) => heartbeat.encode(&mut w)?,
            Submessage::AckNack(acknack) => acknack.encode(&mut w)?,
            Submessage::Gap(gap) => gap.encode(&mut w)?,
            Submessage::InfoTimestamp(info) => info.encode(&mut w)?,
            Submessage::InfoDestination(info) => info.encode(&mut w)?,
            Submessage::InfoSource(info) => info.encode(&mut w)?,
            Submessage::Pad(pad) => w.write_bytes(&vec![0; usize::from(pad.len)]),
            Submessage::Unknown(unknown) => return Ok(unknown.body.to_vec()),
        }
        Ok(w.into_bytes())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::parameter::{Parameter, ParameterId};

    const READER: EntityId = EntityId([0x00, 0x00, 0x01, 0x07]);
    const WRITER: EntityId = EntityId([0x00, 0x00, 0x01, 0x02]);

    /// 인코딩한 뒤 다시 읽으면 같은 값이어야 한다. 헤더의 (id, flags)와 내용을 돌려준다.
    fn round_trip(submessage: &Submessage<'_>) -> (u8, u8, Vec<u8>) {
        let body = submessage.encode_body().unwrap();
        let (id, flags) = (submessage.id(), submessage.flags());
        assert_eq!(
            Submessage::decode(id, flags, &body).as_ref(),
            Ok(submessage)
        );
        (id, flags, body)
    }

    #[test]
    fn heartbeat_layout() {
        let heartbeat = Submessage::Heartbeat(Heartbeat {
            endianness: Endianness::Little,
            final_flag: true,
            liveliness_flag: false,
            reader_id: READER,
            writer_id: WRITER,
            first_sn: SequenceNumber(1),
            last_sn: SequenceNumber(5),
            count: 3,
        });
        let (id, flags, body) = round_trip(&heartbeat);
        assert_eq!((id, flags), (0x07, 0x03));
        assert_eq!(
            body,
            [
                0x00, 0x00, 0x01, 0x07, // readerId
                0x00, 0x00, 0x01, 0x02, // writerId
                0, 0, 0, 0, 1, 0, 0, 0, // firstSN: high 0, low 1
                0, 0, 0, 0, 5, 0, 0, 0, // lastSN
                3, 0, 0, 0, // count
            ]
        );
    }

    #[test]
    fn heartbeat_validity() {
        let heartbeat = |first, last| Heartbeat {
            endianness: Endianness::Little,
            final_flag: false,
            liveliness_flag: false,
            reader_id: READER,
            writer_id: WRITER,
            first_sn: SequenceNumber(first),
            last_sn: SequenceNumber(last),
            count: 1,
        };
        assert!(heartbeat(1, 5).is_valid());
        // 가진 것이 없는 writer: lastSN = firstSN - 1.
        assert!(heartbeat(1, 0).is_valid());
        assert!(heartbeat(12, 11).is_valid());
        assert!(!heartbeat(0, 0).is_valid());
        assert!(!heartbeat(12, 10).is_valid());
    }

    #[test]
    fn acknack_layout_and_final_flag() {
        let mut state = SequenceNumberSet::new(SequenceNumber(3));
        state.insert(SequenceNumber(3));
        state.insert(SequenceNumber(5));
        let acknack = Submessage::AckNack(AckNack {
            endianness: Endianness::Big,
            final_flag: false,
            reader_id: READER,
            writer_id: WRITER,
            reader_sn_state: state,
            count: 7,
        });
        let (id, flags, body) = round_trip(&acknack);
        assert_eq!((id, flags), (0x06, 0x00));
        assert_eq!(
            body[8..],
            [
                0, 0, 0, 0, 0, 0, 0, 3, // bitmapBase
                0, 0, 0, 3, // numBits
                0xa0, 0, 0, 0, // 101
                0, 0, 0, 7, // count
            ]
        );
    }

    #[test]
    fn gap_round_trips_and_checks_gap_start() {
        let mut gap = Gap {
            endianness: Endianness::Little,
            reader_id: READER,
            writer_id: WRITER,
            gap_start: SequenceNumber(1),
            gap_list: SequenceNumberSet::new(SequenceNumber(12)),
        };
        let (id, flags, body) = round_trip(&Submessage::Gap(gap));
        assert_eq!((id, flags), (0x08, 0x01));
        assert_eq!(body.len(), 4 + 4 + 8 + 12);
        assert!(gap.is_valid());
        gap.gap_start = SequenceNumber(0);
        assert!(!gap.is_valid());
    }

    #[test]
    fn info_timestamp_with_and_without_a_timestamp() {
        let time = Time {
            seconds: 10,
            fraction: 0x8000_0000,
        };
        let (id, flags, body) = round_trip(&Submessage::InfoTimestamp(InfoTimestamp {
            endianness: Endianness::Little,
            timestamp: Some(time),
        }));
        assert_eq!((id, flags), (0x09, 0x01));
        assert_eq!(body, [10, 0, 0, 0, 0, 0, 0, 0x80]);

        let (_, flags, body) = round_trip(&Submessage::InfoTimestamp(InfoTimestamp {
            endianness: Endianness::Little,
            timestamp: None,
        }));
        assert_eq!(flags, 0x03);
        assert!(body.is_empty());
    }

    #[test]
    fn info_destination_and_info_source_layout() {
        let prefix = GuidPrefix([1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12]);
        let (id, _, body) = round_trip(&Submessage::InfoDestination(InfoDestination {
            endianness: Endianness::Little,
            guid_prefix: prefix,
        }));
        assert_eq!(id, 0x0e);
        assert_eq!(body, prefix.0);

        let (id, _, body) = round_trip(&Submessage::InfoSource(InfoSource {
            endianness: Endianness::Little,
            protocol_version: ProtocolVersion::V2_5,
            vendor_id: VendorId([0x01, 0x10]),
            guid_prefix: prefix,
        }));
        assert_eq!(id, 0x0c);
        assert_eq!(body[..8], [0, 0, 0, 0, 2, 5, 0x01, 0x10]);
        assert_eq!(body[8..], prefix.0);
    }

    #[test]
    fn data_with_payload_only() {
        let payload = [0x00, 0x01, 0x00, 0x00, 0xaa, 0xbb, 0xcc, 0xdd];
        let data = Submessage::Data(Data {
            endianness: Endianness::Little,
            non_standard_payload: false,
            reader_id: EntityId::UNKNOWN,
            writer_id: WRITER,
            writer_sn: SequenceNumber(12),
            inline_qos: None,
            payload: Some(SerializedPayload::Data(&payload)),
        });
        let (id, flags, body) = round_trip(&data);
        assert_eq!((id, flags), (0x15, 0x05));
        assert_eq!(body[..4], [0, 0, 16, 0]); // extraFlags 0, octetsToInlineQos 16
        assert_eq!(body[20..], payload);
    }

    #[test]
    fn data_with_inline_qos_and_key() {
        let status_info = [0, 0, 0, 1];
        let key = [0x00, 0x01, 0x00, 0x03, 0x01, 0x00, 0x00, 0x00];
        let data = Submessage::Data(Data {
            endianness: Endianness::Little,
            non_standard_payload: false,
            reader_id: EntityId::UNKNOWN,
            writer_id: WRITER,
            writer_sn: SequenceNumber(101),
            inline_qos: Some(ParameterList {
                parameters: vec![Parameter {
                    id: ParameterId(0x0071),
                    value: &status_info,
                }],
            }),
            payload: Some(SerializedPayload::Key(&key)),
        });
        let (_, flags, body) = round_trip(&data);
        assert_eq!(flags, 0x0b); // E + Q + K
        // 고정 20 + 파라미터 8 + sentinel 4 + key 8
        assert_eq!(body.len(), 40);
    }

    #[test]
    fn data_without_payload_has_neither_d_nor_k() {
        let data = Submessage::Data(Data {
            endianness: Endianness::Big,
            non_standard_payload: false,
            reader_id: READER,
            writer_id: WRITER,
            writer_sn: SequenceNumber(1),
            inline_qos: Some(ParameterList::default()),
            payload: None,
        });
        let (_, flags, body) = round_trip(&data);
        assert_eq!(flags, 0x02);
        assert_eq!(body.len(), 24);
    }

    #[test]
    fn data_inline_qos_is_found_through_octets_to_inline_qos() {
        // 뒤 버전이 writerSN 뒤에 4바이트 필드를 더했다고 하자: octetsToInlineQos = 20.
        let mut body = vec![0, 0, 20, 0];
        body.extend_from_slice(&READER.0);
        body.extend_from_slice(&WRITER.0);
        body.extend_from_slice(&[0, 0, 0, 0, 1, 0, 0, 0]);
        body.extend_from_slice(&[0xde, 0xad, 0xbe, 0xef]); // 모르는 필드
        body.extend_from_slice(&[0x01, 0x00, 0x00, 0x00]); // inlineQos: sentinel만
        body.extend_from_slice(&[0x00, 0x01, 0x00, 0x00]); // 페이로드
        let Ok(Submessage::Data(data)) = Submessage::decode(id::DATA, 0x07, &body) else {
            panic!("DATA로 읽혀야 한다");
        };
        assert_eq!(data.inline_qos, Some(ParameterList::default()));
        assert_eq!(
            data.payload,
            Some(SerializedPayload::Data(&[0x00, 0x01, 0x00, 0x00]))
        );
    }

    #[test]
    fn data_errors() {
        let mut body = vec![0, 0, 16, 0];
        body.extend_from_slice(&[0; 16]);
        assert_eq!(
            Submessage::decode(id::DATA, 0x0d, &body),
            Err(SubmessageError::DataAndKeyFlags)
        );
        body[2] = 12;
        assert_eq!(
            Submessage::decode(id::DATA, 0x01, &body),
            Err(SubmessageError::OctetsToInlineQos(12))
        );
        body[2] = 200;
        assert!(matches!(
            Submessage::decode(id::DATA, 0x01, &body),
            Err(SubmessageError::Truncated(_))
        ));
        body[2] = 16;
        assert!(matches!(
            Submessage::decode(id::DATA, 0x03, &body),
            Err(SubmessageError::InlineQos(_))
        ));
        assert!(matches!(
            Submessage::decode(id::DATA, 0x01, &body[..19]),
            Err(SubmessageError::Truncated(_))
        ));
    }

    #[test]
    fn data_validity_needs_a_positive_sequence_number() {
        let mut data = Data {
            endianness: Endianness::Little,
            non_standard_payload: false,
            reader_id: READER,
            writer_id: WRITER,
            writer_sn: SequenceNumber(1),
            inline_qos: None,
            payload: None,
        };
        assert!(data.is_valid());
        data.writer_sn = SequenceNumber(0);
        assert!(!data.is_valid());
        data.writer_sn = SequenceNumber::UNKNOWN;
        assert!(!data.is_valid());
    }

    #[test]
    fn unused_flags_are_ignored_and_extra_octets_are_skipped() {
        let heartbeat = Heartbeat {
            endianness: Endianness::Little,
            final_flag: false,
            liveliness_flag: false,
            reader_id: READER,
            writer_id: WRITER,
            first_sn: SequenceNumber(1),
            last_sn: SequenceNumber(1),
            count: 1,
        };
        let mut body = Submessage::Heartbeat(heartbeat).encode_body().unwrap();
        body.extend_from_slice(&[0xff; 24]); // G 플래그의 그룹 정보라고 하자
        assert_eq!(
            Submessage::decode(id::HEARTBEAT, 0xf9, &body),
            Ok(Submessage::Heartbeat(heartbeat))
        );
    }

    #[test]
    fn unknown_submessage_keeps_its_bytes() {
        let body = [1, 2, 3, 4, 5, 6, 7, 8];
        let unknown = Submessage::decode(0x80, 0x01, &body).unwrap();
        assert_eq!(
            unknown,
            Submessage::Unknown(Unknown {
                id: 0x80,
                flags: 0x01,
                body: &body
            })
        );
        assert_eq!(round_trip(&unknown), (0x80, 0x01, body.to_vec()));
    }

    #[test]
    fn pad_keeps_only_its_length() {
        let pad = Submessage::decode(id::PAD, 0x01, &[0xff; 8]).unwrap();
        assert_eq!(
            pad,
            Submessage::Pad(Pad {
                endianness: Endianness::Little,
                len: 8
            })
        );
        assert_eq!(pad.encode_body().unwrap(), [0; 8]);
        // 길이가 4의 배수가 아니어도 그대로 둔다 (fuzz가 찾은 경우).
        let odd = Submessage::decode(id::PAD, 0x00, &[0xff; 26]).unwrap();
        assert_eq!(round_trip(&odd).2.len(), 26);
    }

    #[test]
    fn data_payload_that_is_not_a_multiple_of_four_is_read_but_not_written() {
        let mut body = vec![0, 0, 16, 0];
        body.extend_from_slice(&[0; 8]);
        body.extend_from_slice(&[0, 0, 0, 0, 1, 0, 0, 0]);
        body.extend_from_slice(&[0x00, 0x01, 0x00, 0x00, 0xaa]);
        let data = Submessage::decode(id::DATA, 0x05, &body).unwrap();
        assert_eq!(
            data.encode_body(),
            Err(SubmessageError::UnalignedPayload { len: 5 })
        );
    }

    #[test]
    fn submessage_header_length_follows_the_endianness_flag() {
        let little = SubmessageHeader::decode([0x15, 0x05, 0x2c, 0x00]);
        assert_eq!(little.octets_to_next_header, 44);
        assert_eq!(little.endianness(), Endianness::Little);
        assert_eq!(little.encode(), [0x15, 0x05, 0x2c, 0x00]);

        let big = SubmessageHeader::decode([0x15, 0x04, 0x00, 0x2c]);
        assert_eq!(big.octets_to_next_header, 44);
        assert_eq!(big.endianness(), Endianness::Big);
        assert_eq!(big.encode(), [0x15, 0x04, 0x00, 0x2c]);
    }
}
