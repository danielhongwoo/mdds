//! RTPS 메시지: 헤더 20바이트와 서브메시지들 (RTPS 2.5 Sec. 8.3.3, 9.4.1, 9.4.4).
//!
//! 메시지의 길이는 메시지 안에 없다. UDP에서는 데이터그램의 페이로드 하나가 메시지 하나다
//! (Sec. 9.4.1, 9.5). 그래서 읽는 함수는 메시지 전체를 담은 슬라이스를 받는다.

use crate::submessage::{Submessage, SubmessageError, SubmessageHeader, id};
use crate::types::{GuidPrefix, ProtocolVersion, VendorId};

/// 메시지 맨 앞 4바이트 "RTPS" (Sec. 9.3.2.1 PROTOCOL_RTPS).
pub const PROTOCOL_RTPS: [u8; 4] = *b"RTPS";

/// 메시지를 읽거나 쓰다 난 오류. `offset`은 메시지 시작 기준이다.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MessageError {
    /// 헤더 20바이트가 안 된다 (Sec. 8.3.6.3).
    HeaderTooShort { len: usize },
    /// 처음 4바이트가 "RTPS"가 아니다 (Sec. 8.3.6.3).
    NotRtps,
    /// major 버전이 2가 아니다. 규격은 지원하는 것보다 큰 major만 무효로 정하지만
    /// (Sec. 8.3.6.3), 1.x는 와이어 형식이 달라 함께 거부한다.
    UnsupportedVersion(ProtocolVersion),
    /// 서브메시지 헤더 4바이트를 다 읽을 수 없다 (Sec. 8.3.4.1 규칙 1).
    SubmessageHeaderTruncated { offset: usize },
    /// octetsToNextHeader가 메시지의 끝을 넘는다 (Sec. 8.3.4.1 규칙 2).
    SubmessageLength {
        offset: usize,
        octets_to_next_header: u16,
        remaining: usize,
    },
    /// 아는 종류의 서브메시지인데 내용을 읽을 수 없다 (Sec. 8.3.4.1 규칙 6).
    InvalidSubmessage {
        offset: usize,
        id: u8,
        error: SubmessageError,
    },
    /// 쓸 때: 내용이 65535바이트를 넘는 서브메시지가 마지막이 아니다 (Sec. 9.4.5.1.3).
    SubmessageTooLong { index: usize, len: usize },
}

impl core::fmt::Display for MessageError {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        match self {
            MessageError::HeaderTooShort { len } => {
                write!(f, "message has {len} bytes, fewer than the 20-byte header")
            }
            MessageError::NotRtps => write!(f, "message does not start with \"RTPS\""),
            MessageError::UnsupportedVersion(v) => {
                write!(f, "unsupported protocol version {}.{}", v.major, v.minor)
            }
            MessageError::SubmessageHeaderTruncated { offset } => {
                write!(f, "submessage header at offset {offset} is truncated")
            }
            MessageError::SubmessageLength {
                offset,
                octets_to_next_header,
                remaining,
            } => write!(
                f,
                "submessage at offset {offset} claims {octets_to_next_header} bytes, \
                 {remaining} remaining"
            ),
            MessageError::InvalidSubmessage { offset, id, error } => {
                write!(f, "submessage {id:#04x} at offset {offset}: {error}")
            }
            MessageError::SubmessageTooLong { index, len } => write!(
                f,
                "submessage {index} has {len} bytes and is not the last one"
            ),
        }
    }
}

impl std::error::Error for MessageError {}

/// 메시지 헤더 (Sec. 9.4.4). 모두 octet이라 엔디안이 없다.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Header {
    pub version: ProtocolVersion,
    pub vendor_id: VendorId,
    /// 이 메시지를 보낸 참가자. 서브메시지의 writerId / readerId 앞에 붙는 기본 prefix다.
    pub guid_prefix: GuidPrefix,
}

impl Header {
    pub const LEN: usize = 20;

    /// 헤더를 읽고, 헤더와 그 뒤의 바이트를 돌려준다.
    pub fn decode(message: &[u8]) -> Result<(Self, &[u8]), MessageError> {
        let Some((header, rest)) = message.split_first_chunk::<{ Self::LEN }>() else {
            return Err(MessageError::HeaderTooShort { len: message.len() });
        };
        let [p0, p1, p2, p3, major, minor, v0, v1, prefix @ ..] = *header;
        if [p0, p1, p2, p3] != PROTOCOL_RTPS {
            return Err(MessageError::NotRtps);
        }
        let version = ProtocolVersion { major, minor };
        if major != 2 {
            return Err(MessageError::UnsupportedVersion(version));
        }
        Ok((
            Header {
                version,
                vendor_id: VendorId([v0, v1]),
                guid_prefix: GuidPrefix(prefix),
            },
            rest,
        ))
    }

    pub fn encode(&self) -> [u8; Self::LEN] {
        let mut bytes = [0; Self::LEN];
        bytes[..4].copy_from_slice(&PROTOCOL_RTPS);
        bytes[4] = self.version.major;
        bytes[5] = self.version.minor;
        bytes[6..8].copy_from_slice(&self.vendor_id.0);
        bytes[8..].copy_from_slice(&self.guid_prefix.0);
        bytes
    }
}

/// 메시지의 서브메시지를 앞에서부터 하나씩 읽는 반복자.
///
/// 오류를 한 번 돌려준 뒤에는 끝난다. 규격은 읽을 수 없는 서브메시지부터 메시지의
/// 나머지를 무효로 하고, 그 앞에서 읽은 서브메시지는 유효하다고 정한다 (Sec. 8.3.4.1).
#[derive(Debug, Clone)]
pub struct Submessages<'a> {
    message: &'a [u8],
    offset: usize,
}

impl<'a> Iterator for Submessages<'a> {
    type Item = Result<Submessage<'a>, MessageError>;

    fn next(&mut self) -> Option<Self::Item> {
        let offset = self.offset;
        let rest = self.message.get(offset..).filter(|rest| !rest.is_empty())?;
        // 무슨 일이 있어도 다음 호출은 끝난 것으로 본다. 성공하면 아래에서 다시 정한다.
        self.offset = self.message.len();

        let Some((header, after_header)) = rest.split_first_chunk::<{ SubmessageHeader::LEN }>()
        else {
            return Some(Err(MessageError::SubmessageHeaderTruncated { offset }));
        };
        let header = SubmessageHeader::decode(*header);
        let len = usize::from(header.octets_to_next_header);
        // RTPS 2.5 Sec. 9.4.5.1.3: 길이 0은 "메시지 끝까지"다. PAD와 INFO_TS만 예외로
        // 내용이 없다는 뜻이다.
        let body = if len == 0 && !matches!(header.id, id::PAD | id::INFO_TS) {
            after_header
        } else {
            match after_header.get(..len) {
                Some(body) => body,
                None => {
                    return Some(Err(MessageError::SubmessageLength {
                        offset,
                        octets_to_next_header: header.octets_to_next_header,
                        remaining: after_header.len(),
                    }));
                }
            }
        };
        match Submessage::decode(header.id, header.flags, body) {
            Ok(submessage) => {
                self.offset = offset + SubmessageHeader::LEN + body.len();
                Some(Ok(submessage))
            }
            Err(error) => Some(Err(MessageError::InvalidSubmessage {
                offset,
                id: header.id,
                error,
            })),
        }
    }
}

/// 메시지 하나를 통째로 읽은 결과.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Message<'a> {
    pub header: Header,
    pub submessages: Vec<Submessage<'a>>,
}

impl<'a> Message<'a> {
    /// 헤더를 읽고 서브메시지 반복자를 돌려준다. 받는 쪽의 기본 경로다:
    /// 오류가 나기 전까지 읽은 서브메시지를 처리할 수 있다.
    pub fn parse(message: &'a [u8]) -> Result<(Header, Submessages<'a>), MessageError> {
        let (header, _) = Header::decode(message)?;
        Ok((
            header,
            Submessages {
                message,
                offset: Header::LEN,
            },
        ))
    }

    /// 메시지 전체를 읽는다. 서브메시지 하나라도 읽지 못하면 오류다.
    pub fn decode(message: &'a [u8]) -> Result<Self, MessageError> {
        let (header, submessages) = Self::parse(message)?;
        Ok(Message {
            header,
            submessages: submessages.collect::<Result<_, _>>()?,
        })
    }

    /// 메시지를 바이트로 쓴다.
    ///
    /// octetsToNextHeader에는 내용의 실제 길이를 쓴다. 내용이 65535바이트를 넘으면
    /// 마지막 서브메시지일 때만 0 ("메시지 끝까지")을 쓸 수 있다.
    pub fn encode(&self) -> Result<Vec<u8>, MessageError> {
        let mut out = self.header.encode().to_vec();
        for (index, submessage) in self.submessages.iter().enumerate() {
            let offset = out.len();
            let body =
                submessage
                    .encode_body()
                    .map_err(|error| MessageError::InvalidSubmessage {
                        offset,
                        id: submessage.id(),
                        error,
                    })?;
            let octets_to_next_header = match u16::try_from(body.len()) {
                Ok(len) => len,
                Err(_) if index + 1 == self.submessages.len() => 0,
                Err(_) => {
                    return Err(MessageError::SubmessageTooLong {
                        index,
                        len: body.len(),
                    });
                }
            };
            let header = SubmessageHeader {
                id: submessage.id(),
                flags: submessage.flags(),
                octets_to_next_header,
            };
            out.extend_from_slice(&header.encode());
            out.extend_from_slice(&body);
        }
        Ok(out)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::submessage::{Data, Heartbeat, InfoTimestamp, SerializedPayload, Unknown};
    use crate::types::{EntityId, SequenceNumber, Time};
    use mdds_cdr::Endianness;

    const HEADER: Header = Header {
        version: ProtocolVersion::V2_5,
        vendor_id: VendorId([0x01, 0x10]),
        guid_prefix: GuidPrefix([0x01, 0x10, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12]),
    };

    fn heartbeat(endianness: Endianness) -> Submessage<'static> {
        Submessage::Heartbeat(Heartbeat {
            endianness,
            final_flag: false,
            liveliness_flag: false,
            reader_id: EntityId::UNKNOWN,
            writer_id: EntityId([0, 0, 1, 2]),
            first_sn: SequenceNumber(1),
            last_sn: SequenceNumber(2),
            count: 1,
        })
    }

    fn info_ts() -> Submessage<'static> {
        Submessage::InfoTimestamp(InfoTimestamp {
            endianness: Endianness::Little,
            timestamp: Some(Time {
                seconds: 1,
                fraction: 0,
            }),
        })
    }

    fn message_bytes(submessages: Vec<Submessage<'_>>) -> Vec<u8> {
        Message {
            header: HEADER,
            submessages,
        }
        .encode()
        .unwrap()
    }

    /// 반복자가 내는 것을 (성공한 서브메시지 수, 마지막 오류)로 줄인다.
    fn walk(bytes: &[u8]) -> (usize, Option<MessageError>) {
        let (_, submessages) = Message::parse(bytes).unwrap();
        let results: Vec<_> = submessages.collect();
        let ok = results.iter().filter(|r| r.is_ok()).count();
        // 오류는 많아야 하나이고 맨 끝에 있다.
        assert!(results.iter().rev().skip(1).all(|r| r.is_ok()));
        (ok, results.last().and_then(|r| r.clone().err()))
    }

    #[test]
    fn header_is_twenty_octets_starting_with_rtps() {
        let bytes = HEADER.encode();
        assert_eq!(bytes[..8], [b'R', b'T', b'P', b'S', 2, 5, 0x01, 0x10]);
        assert_eq!(bytes[8..], HEADER.guid_prefix.0);
        assert_eq!(Header::decode(&bytes), Ok((HEADER, &[][..])));
    }

    #[test]
    fn header_errors() {
        let mut bytes = HEADER.encode();
        assert_eq!(
            Header::decode(&bytes[..19]),
            Err(MessageError::HeaderTooShort { len: 19 })
        );
        bytes[4] = 3;
        assert_eq!(
            Header::decode(&bytes),
            Err(MessageError::UnsupportedVersion(ProtocolVersion {
                major: 3,
                minor: 5
            }))
        );
        bytes[0] = b'X';
        assert_eq!(Header::decode(&bytes), Err(MessageError::NotRtps));
    }

    #[test]
    fn newer_minor_version_is_accepted() {
        let mut bytes = HEADER.encode();
        bytes[5] = 9;
        assert!(Header::decode(&bytes).is_ok());
    }

    #[test]
    fn message_with_only_a_header_has_no_submessages() {
        let bytes = message_bytes(vec![]);
        assert_eq!(bytes.len(), 20);
        assert_eq!(walk(&bytes), (0, None));
    }

    #[test]
    fn each_submessage_carries_its_own_endianness() {
        let message = Message {
            header: HEADER,
            submessages: vec![
                info_ts(),
                heartbeat(Endianness::Big),
                heartbeat(Endianness::Little),
            ],
        };
        let bytes = message.encode().unwrap();
        // INFO_TS: 헤더 4 + 8. HEARTBEAT: 헤더 4 + 28.
        assert_eq!(bytes.len(), 20 + 12 + 32 + 32);
        assert_eq!(bytes[32..36], [0x07, 0x00, 0x00, 28]);
        assert_eq!(bytes[64..68], [0x07, 0x01, 28, 0x00]);
        assert_eq!(Message::decode(&bytes), Ok(message));
    }

    #[test]
    fn unknown_submessage_is_skipped_by_its_length() {
        let body = [0xaa; 8];
        let bytes = message_bytes(vec![
            Submessage::Unknown(Unknown {
                id: 0x7f,
                flags: 0x01,
                body: &body,
            }),
            heartbeat(Endianness::Little),
        ]);
        let message = Message::decode(&bytes).unwrap();
        assert!(matches!(message.submessages[0], Submessage::Unknown(_)));
        assert_eq!(message.submessages[1], heartbeat(Endianness::Little));
    }

    #[test]
    fn length_zero_means_up_to_the_end_of_the_message() {
        let mut bytes = message_bytes(vec![heartbeat(Endianness::Little)]);
        bytes[22..24].copy_from_slice(&[0, 0]);
        assert_eq!(
            Message::decode(&bytes).unwrap().submessages,
            [heartbeat(Endianness::Little)]
        );
    }

    #[test]
    fn length_zero_info_ts_is_empty_and_parsing_continues() {
        let bytes = message_bytes(vec![
            Submessage::InfoTimestamp(InfoTimestamp {
                endianness: Endianness::Little,
                timestamp: None,
            }),
            heartbeat(Endianness::Little),
        ]);
        assert_eq!(bytes[20..24], [0x09, 0x03, 0, 0]);
        assert_eq!(walk(&bytes), (2, None));
    }

    #[test]
    fn truncated_submessage_header_invalidates_the_rest() {
        let mut bytes = message_bytes(vec![heartbeat(Endianness::Little)]);
        bytes.extend_from_slice(&[0x07, 0x01, 28]);
        assert_eq!(
            walk(&bytes),
            (
                1,
                Some(MessageError::SubmessageHeaderTruncated { offset: 52 })
            )
        );
    }

    #[test]
    fn length_past_the_end_invalidates_the_rest() {
        let mut bytes = message_bytes(vec![info_ts(), heartbeat(Endianness::Little)]);
        bytes.truncate(bytes.len() - 1);
        assert_eq!(
            walk(&bytes),
            (
                1,
                Some(MessageError::SubmessageLength {
                    offset: 32,
                    octets_to_next_header: 28,
                    remaining: 27
                })
            )
        );
    }

    #[test]
    fn invalid_known_submessage_invalidates_the_rest_but_not_what_came_before() {
        let mut bytes = message_bytes(vec![
            info_ts(),
            heartbeat(Endianness::Little),
            heartbeat(Endianness::Little),
        ]);
        // 둘째 서브메시지의 길이를 줄여 HEARTBEAT의 고정 필드보다 짧게 만든다.
        bytes[34] = 8;
        let (ok, error) = walk(&bytes);
        assert_eq!(ok, 1);
        assert!(matches!(
            error,
            Some(MessageError::InvalidSubmessage {
                offset: 32,
                id: 0x07,
                ..
            })
        ));
        assert!(Message::decode(&bytes).is_err());
    }

    #[test]
    fn payload_is_padded_so_the_next_submessage_is_aligned() {
        let payload = [0x00, 0x01, 0x00, 0x00, 0xaa];
        let bytes = message_bytes(vec![
            Submessage::Data(Data {
                endianness: Endianness::Little,
                non_standard_payload: false,
                reader_id: EntityId::UNKNOWN,
                writer_id: EntityId([0, 0, 1, 2]),
                writer_sn: SequenceNumber(1),
                inline_qos: None,
                payload: Some(SerializedPayload::Data(&payload)),
            }),
            heartbeat(Endianness::Little),
        ]);
        // 고정 20 + 페이로드 5 + 0 채움 3 = 28
        assert_eq!(bytes[22..24], [28, 0]);
        assert_eq!(bytes[24 + 20..24 + 28], [0, 1, 0, 0, 0xaa, 0, 0, 0]);
        assert_eq!(walk(&bytes), (2, None));
    }

    #[test]
    fn submessage_over_64k_must_be_last_and_gets_length_zero() {
        let payload = vec![0; 70_000];
        let big = Submessage::Data(Data {
            endianness: Endianness::Little,
            non_standard_payload: false,
            reader_id: EntityId::UNKNOWN,
            writer_id: EntityId([0, 0, 1, 2]),
            writer_sn: SequenceNumber(1),
            inline_qos: None,
            payload: Some(SerializedPayload::Data(&payload)),
        });
        let last = Message {
            header: HEADER,
            submessages: vec![info_ts(), big.clone()],
        };
        let bytes = last.encode().unwrap();
        assert_eq!(bytes[34..36], [0, 0]);
        assert_eq!(Message::decode(&bytes), Ok(last));

        let not_last = Message {
            header: HEADER,
            submessages: vec![big, info_ts()],
        };
        assert_eq!(
            not_last.encode(),
            Err(MessageError::SubmessageTooLong {
                index: 0,
                len: 70_020
            })
        );
    }
}
