//! ParameterList: (id, 길이, 값)을 늘어놓은 목록 (RTPS 2.5 Sec. 9.4.2.11).
//!
//! 두 곳에서 쓰인다. DATA 서브메시지의 inlineQos (엔디안은 서브메시지의 E 플래그)와
//! 디스커버리 DATA의 페이로드 (엔디안은 캡슐화 식별자 PL_CDR_BE / PL_CDR_LE).
//!
//! 이 모듈은 목록을 나누기만 한다. 값은 바이트 그대로 두고, 어떤 id를 알고 어떻게
//! 해석하는지는 그 값을 쓰는 쪽이 정한다.

use mdds_cdr::{
    CdrDeserialize, CdrError, CdrReader, CdrWriter, EncapsulationHeader, Endianness,
    RepresentationId, XcdrVersion,
};

/// 파라미터 id. 16비트 가운데 상위 두 비트가 모르는 id를 만났을 때의 규칙을 정한다
/// (Sec. 9.4.2.11.2 Table 9.6).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct ParameterId(pub u16);

impl ParameterId {
    /// 다음 파라미터의 정렬을 맞추는 빈 칸. 값은 뜻이 없다.
    pub const PAD: Self = Self(0x0000);
    /// 목록의 끝. 길이 필드는 무시한다.
    pub const SENTINEL: Self = Self(0x0001);

    /// 0x8000 비트: 벤더 전용 id. 다른 벤더는 알아보지 못한다.
    pub const fn is_vendor_specific(self) -> bool {
        self.0 & 0x8000 != 0
    }

    /// 0x4000 비트: 이 id를 모르면 건너뛰지 말고 오류로 다뤄야 한다.
    ///
    /// 모르는 id에 이 비트가 있으면 그 서브메시지를 무시하고 다음 서브메시지로 간다.
    /// HeaderExtension 안이면 메시지 전체를 무시한다. 비트가 없으면 그 파라미터만 건너뛴다.
    pub const fn must_understand(self) -> bool {
        self.0 & 0x4000 != 0
    }
}

/// 파라미터 하나. 값은 받은 바이트 그대로이고 (끝의 패딩 포함) 길이는 4의 배수다.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Parameter<'a> {
    pub id: ParameterId,
    pub value: &'a [u8],
}

impl<'a> Parameter<'a> {
    /// 값을 `T`로 읽는다. 정렬은 값의 첫 바이트부터 다시 센다 (Sec. 9.4.2.11).
    pub fn read<T: CdrDeserialize>(&self, endianness: Endianness) -> Result<T, CdrError> {
        CdrReader::new(self.value, endianness, XcdrVersion::V1).read()
    }
}

/// ParameterList를 읽거나 쓰다 난 오류.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ParameterListError {
    /// PID_SENTINEL을 만나기 전에 바이트가 끝났거나, 파라미터가 목록 밖으로 나간다.
    Truncated(CdrError),
    /// 길이가 4의 배수가 아니다. 다음 id가 4바이트 경계에 오지 않는다.
    UnalignedLength { id: ParameterId, length: usize },
    /// 값이 길이 필드 (16비트)에 담기지 않는다.
    ValueTooLong { id: ParameterId, length: usize },
    /// 페이로드의 캡슐화 식별자가 PL_CDR_BE / PL_CDR_LE가 아니다.
    NotParameterList(RepresentationId),
}

impl core::fmt::Display for ParameterListError {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        match self {
            ParameterListError::Truncated(e) => write!(f, "parameter list is truncated: {e}"),
            ParameterListError::UnalignedLength { id, length } => write!(
                f,
                "parameter {:#06x} has length {length}, not a multiple of 4",
                id.0
            ),
            ParameterListError::ValueTooLong { id, length } => write!(
                f,
                "parameter {:#06x} has a {length}-byte value, more than 65535",
                id.0
            ),
            ParameterListError::NotParameterList(RepresentationId([hi, lo])) => write!(
                f,
                "representation identifier 0x{hi:02x}{lo:02x} is not PL_CDR"
            ),
        }
    }
}

impl std::error::Error for ParameterListError {}

/// 파라미터 목록. PID_SENTINEL은 담지 않는다 (읽을 때 떼고 쓸 때 붙인다).
///
/// 같은 id가 여러 번 나올 수 있다 (예: 로케이터 여러 개). 순서를 그대로 둔다.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct ParameterList<'a> {
    pub parameters: Vec<Parameter<'a>>,
}

impl<'a> ParameterList<'a> {
    /// `bytes`의 처음부터 PID_SENTINEL까지 읽는다. 목록과 읽은 바이트 수를 돌려준다.
    ///
    /// 길이 필드를 믿지 않는다. 값이 `bytes` 밖으로 나가면 오류다.
    pub fn decode(
        bytes: &'a [u8],
        endianness: Endianness,
    ) -> Result<(Self, usize), ParameterListError> {
        // 각 파라미터는 목록의 시작을 기준으로 4바이트 경계에서 시작한다.
        let mut r = CdrReader::new(bytes, endianness, XcdrVersion::V1);
        let mut parameters = Vec::new();
        loop {
            let id = ParameterId(r.read_u16().map_err(ParameterListError::Truncated)?);
            let length = usize::from(r.read_u16().map_err(ParameterListError::Truncated)?);
            if id == ParameterId::SENTINEL {
                return Ok((ParameterList { parameters }, r.position()));
            }
            if !length.is_multiple_of(4) {
                return Err(ParameterListError::UnalignedLength { id, length });
            }
            let value = r
                .read_bytes(length)
                .map_err(ParameterListError::Truncated)?;
            parameters.push(Parameter { id, value });
        }
    }

    /// 파라미터들과 PID_SENTINEL을 `w`에 쓴다. `w`의 위치는 4의 배수여야 한다.
    pub fn encode(&self, w: &mut CdrWriter) -> Result<(), ParameterListError> {
        debug_assert!(w.position().is_multiple_of(4));
        for Parameter { id, value } in &self.parameters {
            let length = value.len();
            if !length.is_multiple_of(4) {
                return Err(ParameterListError::UnalignedLength { id: *id, length });
            }
            let Ok(length16) = u16::try_from(length) else {
                return Err(ParameterListError::ValueTooLong { id: *id, length });
            };
            w.write_u16(id.0);
            w.write_u16(length16);
            w.write_bytes(value);
        }
        w.write_u16(ParameterId::SENTINEL.0);
        w.write_u16(0);
        Ok(())
    }

    /// 디스커버리 DATA의 페이로드 (캡슐화 헤더 4바이트 + ParameterList)를 읽는다.
    /// 목록과 그 엔디안을 돌려준다. 값을 읽을 때 같은 엔디안을 쓴다.
    pub fn from_payload(payload: &'a [u8]) -> Result<(Self, Endianness), ParameterListError> {
        let (header, rest) =
            EncapsulationHeader::split(payload).map_err(ParameterListError::Truncated)?;
        let endianness = match header.representation {
            RepresentationId::PL_CDR_BE => Endianness::Big,
            RepresentationId::PL_CDR_LE => Endianness::Little,
            other => return Err(ParameterListError::NotParameterList(other)),
        };
        let (list, _) = Self::decode(rest, endianness)?;
        Ok((list, endianness))
    }

    /// `id`를 가진 첫 파라미터.
    pub fn get(&self, id: ParameterId) -> Option<&Parameter<'a>> {
        self.parameters.iter().find(|p| p.id == id)
    }

    /// `id`를 가진 파라미터 전부를 나온 순서대로.
    pub fn get_all(&self, id: ParameterId) -> impl Iterator<Item = &Parameter<'a>> {
        self.parameters.iter().filter(move |p| p.id == id)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn encode(list: &ParameterList<'_>, endianness: Endianness) -> Vec<u8> {
        let mut w = CdrWriter::new(endianness, XcdrVersion::V1);
        list.encode(&mut w).unwrap();
        w.into_bytes()
    }

    #[test]
    fn list_ends_at_the_sentinel_and_reports_consumed_bytes() {
        let bytes = [
            0x71, 0x00, 0x04, 0x00, 0x00, 0x00, 0x00, 0x01, // PID 0x0071, 길이 4
            0x01, 0x00, 0x00, 0x00, // PID_SENTINEL
            0xaa, 0xbb, // 목록 뒤의 바이트 (serializedPayload)
        ];
        let (list, consumed) = ParameterList::decode(&bytes, Endianness::Little).unwrap();
        assert_eq!(consumed, 12);
        assert_eq!(
            list.parameters,
            [Parameter {
                id: ParameterId(0x0071),
                value: &[0, 0, 0, 1]
            }]
        );
        assert_eq!(encode(&list, Endianness::Little), bytes[..12]);
    }

    #[test]
    fn id_and_length_follow_the_given_endianness() {
        let bytes = [0x00, 0x71, 0x00, 0x04, 0, 0, 0, 1, 0x00, 0x01, 0x00, 0x00];
        let (list, _) = ParameterList::decode(&bytes, Endianness::Big).unwrap();
        assert_eq!(list.parameters[0].id, ParameterId(0x0071));
        assert_eq!(encode(&list, Endianness::Big), bytes);
    }

    #[test]
    fn sentinel_length_is_ignored() {
        let bytes = [0x01, 0x00, 0xff, 0xff];
        let (list, consumed) = ParameterList::decode(&bytes, Endianness::Little).unwrap();
        assert!(list.parameters.is_empty());
        assert_eq!(consumed, 4);
    }

    #[test]
    fn same_id_may_repeat_and_order_is_kept() {
        let bytes = [
            0x31, 0x00, 0x04, 0x00, 1, 0, 0, 0, //
            0x31, 0x00, 0x04, 0x00, 2, 0, 0, 0, //
            0x01, 0x00, 0x00, 0x00,
        ];
        let (list, _) = ParameterList::decode(&bytes, Endianness::Little).unwrap();
        let values: Vec<u32> = list
            .get_all(ParameterId(0x0031))
            .map(|p| p.read(Endianness::Little).unwrap())
            .collect();
        assert_eq!(values, [1, 2]);
        assert_eq!(list.get(ParameterId(0x0031)).unwrap().value, [1, 0, 0, 0]);
        assert_eq!(list.get(ParameterId(0x0032)), None);
    }

    #[test]
    fn missing_sentinel_is_an_error() {
        let bytes = [0x71, 0x00, 0x04, 0x00, 0, 0, 0, 1];
        assert!(matches!(
            ParameterList::decode(&bytes, Endianness::Little),
            Err(ParameterListError::Truncated(_))
        ));
        assert!(matches!(
            ParameterList::decode(&[], Endianness::Little),
            Err(ParameterListError::Truncated(_))
        ));
    }

    #[test]
    fn length_beyond_the_buffer_is_an_error_not_a_panic() {
        let bytes = [0x71, 0x00, 0xfc, 0xff, 0, 0, 0, 1, 0x01, 0x00, 0x00, 0x00];
        assert!(matches!(
            ParameterList::decode(&bytes, Endianness::Little),
            Err(ParameterListError::Truncated(_))
        ));
    }

    #[test]
    fn length_that_is_not_a_multiple_of_four_is_an_error() {
        let bytes = [0x71, 0x00, 0x03, 0x00, 0, 0, 0, 0x01, 0x00, 0x00, 0x00];
        assert_eq!(
            ParameterList::decode(&bytes, Endianness::Little),
            Err(ParameterListError::UnalignedLength {
                id: ParameterId(0x0071),
                length: 3
            })
        );
        let list = ParameterList {
            parameters: vec![Parameter {
                id: ParameterId(0x0071),
                value: &[0, 0, 0],
            }],
        };
        let mut w = CdrWriter::new(Endianness::Little, XcdrVersion::V1);
        assert!(list.encode(&mut w).is_err());
    }

    #[test]
    fn id_bits_tell_vendor_specific_and_must_understand() {
        assert!(ParameterId(0x8007).is_vendor_specific());
        assert!(!ParameterId(0x0070).is_vendor_specific());
        assert!(ParameterId(0x4001).must_understand());
        assert!(ParameterId(0xc001).must_understand());
        assert!(!ParameterId(0x8007).must_understand());
    }

    #[test]
    fn payload_needs_a_pl_cdr_header() {
        let payload = [0x00, 0x03, 0x00, 0x00, 0x01, 0x00, 0x00, 0x00];
        let (list, endianness) = ParameterList::from_payload(&payload).unwrap();
        assert!(list.parameters.is_empty());
        assert_eq!(endianness, Endianness::Little);

        let plain = [0x00, 0x01, 0x00, 0x00, 0x01, 0x00, 0x00, 0x00];
        assert_eq!(
            ParameterList::from_payload(&plain),
            Err(ParameterListError::NotParameterList(
                RepresentationId::CDR_LE
            ))
        );
    }
}
