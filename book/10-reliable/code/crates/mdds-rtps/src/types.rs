//! 서브메시지와 디스커버리 데이터에 나오는 RTPS 기본 타입 (RTPS 2.5 Sec. 9.3).
//!
//! 와이어 표현은 CDR을 따르므로 (Sec. 9.2.2) mdds-cdr의 `CdrSerialize` / `CdrDeserialize`를
//! 구현한다. 예외는 [`SequenceNumberSet`] 하나다 (Sec. 9.4.2.6).

use core::fmt;
use core::net::Ipv4Addr;

use mdds_cdr::{CdrDeserialize, CdrError, CdrReader, CdrSerialize, CdrWriter};

/// 바이트를 Wireshark처럼 붙여 쓴 16진수로 찍는다.
fn fmt_hex(bytes: &[u8], f: &mut fmt::Formatter<'_>) -> fmt::Result {
    bytes.iter().try_for_each(|b| write!(f, "{b:02x}"))
}

/// octet 배열 newtype에 CDR 구현과 16진수 `Debug`를 붙인다. octet은 정렬도 엔디안도 없다.
macro_rules! octet_array {
    ($name:ident, $n:literal) => {
        impl CdrSerialize for $name {
            fn serialize(&self, w: &mut CdrWriter) -> Result<(), CdrError> {
                w.write_bytes(&self.0);
                Ok(())
            }
        }

        impl CdrDeserialize for $name {
            fn deserialize(r: &mut CdrReader<'_>) -> Result<Self, CdrError> {
                Ok($name(r.read_array::<$n>()?))
            }
        }

        impl fmt::Debug for $name {
            fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                fmt_hex(&self.0, f)
            }
        }
    };
}

/// 참가자를 가리키는 12바이트. 한 참가자의 모든 엔티티가 같은 값을 쓴다 (Sec. 9.3.1.1).
///
/// 앞 2바이트는 벤더 ID와 같아야 한다 (Sec. 9.3.1.5).
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct GuidPrefix(pub [u8; 12]);

impl GuidPrefix {
    pub const UNKNOWN: Self = Self([0; 12]);
}

octet_array!(GuidPrefix, 12);

/// 참가자 안에서 엔티티를 가리키는 4바이트: entityKey 3 + entityKind 1 (Sec. 9.3.1.2).
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct EntityId(pub [u8; 4]);

impl EntityId {
    pub const UNKNOWN: Self = Self([0x00, 0x00, 0x00, 0x00]);

    // RTPS 2.5 Sec. 9.3.1.3 Table 9.2
    pub const PARTICIPANT: Self = Self([0x00, 0x00, 0x01, 0xc1]);
    pub const SEDP_BUILTIN_TOPICS_ANNOUNCER: Self = Self([0x00, 0x00, 0x02, 0xc2]);
    pub const SEDP_BUILTIN_TOPICS_DETECTOR: Self = Self([0x00, 0x00, 0x02, 0xc7]);
    pub const SEDP_BUILTIN_PUBLICATIONS_ANNOUNCER: Self = Self([0x00, 0x00, 0x03, 0xc2]);
    pub const SEDP_BUILTIN_PUBLICATIONS_DETECTOR: Self = Self([0x00, 0x00, 0x03, 0xc7]);
    pub const SEDP_BUILTIN_SUBSCRIPTIONS_ANNOUNCER: Self = Self([0x00, 0x00, 0x04, 0xc2]);
    pub const SEDP_BUILTIN_SUBSCRIPTIONS_DETECTOR: Self = Self([0x00, 0x00, 0x04, 0xc7]);
    pub const SPDP_BUILTIN_PARTICIPANT_ANNOUNCER: Self = Self([0x00, 0x01, 0x00, 0xc2]);
    pub const SPDP_BUILTIN_PARTICIPANT_DETECTOR: Self = Self([0x00, 0x01, 0x00, 0xc7]);
    pub const P2P_BUILTIN_PARTICIPANT_MESSAGE_WRITER: Self = Self([0x00, 0x02, 0x00, 0xc2]);
    pub const P2P_BUILTIN_PARTICIPANT_MESSAGE_READER: Self = Self([0x00, 0x02, 0x00, 0xc7]);

    /// 마지막 바이트. 상위 2비트가 사용자 정의 (00) / 내장 (11) / 벤더 전용 (01)을,
    /// 하위 6비트가 엔티티 종류를 나타낸다 (Sec. 9.3.1.2 Table 9.1).
    pub const fn entity_kind(self) -> u8 {
        self.0[3]
    }

    /// 규격이 미리 정한 내장 엔티티인가 (entityKind 상위 2비트가 11).
    pub const fn is_builtin(self) -> bool {
        self.0[3] & 0xc0 == 0xc0
    }
}

octet_array!(EntityId, 4);

/// 엔티티의 전역 식별자: 참가자 12바이트 + 엔티티 4바이트 (Sec. 9.3.1.5).
///
/// 서브메시지는 EntityId만 싣는다. 앞의 12바이트는 [`crate::Receiver`]의 상태에서 온다.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Guid {
    pub prefix: GuidPrefix,
    pub entity_id: EntityId,
}

impl Guid {
    pub const UNKNOWN: Self = Self {
        prefix: GuidPrefix::UNKNOWN,
        entity_id: EntityId::UNKNOWN,
    };
}

impl fmt::Debug for Guid {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{:?}:{:?}", self.prefix, self.entity_id)
    }
}

impl CdrSerialize for Guid {
    fn serialize(&self, w: &mut CdrWriter) -> Result<(), CdrError> {
        w.write(&self.prefix)?;
        w.write(&self.entity_id)
    }
}

impl CdrDeserialize for Guid {
    fn deserialize(r: &mut CdrReader<'_>) -> Result<Self, CdrError> {
        Ok(Guid {
            prefix: r.read()?,
            entity_id: r.read()?,
        })
    }
}

/// RTPS 프로토콜 버전. octet 둘이다 (Sec. 9.3.2.1).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub struct ProtocolVersion {
    pub major: u8,
    pub minor: u8,
}

impl ProtocolVersion {
    pub const V2_5: Self = Self { major: 2, minor: 5 };
}

impl CdrSerialize for ProtocolVersion {
    fn serialize(&self, w: &mut CdrWriter) -> Result<(), CdrError> {
        w.write_u8(self.major);
        w.write_u8(self.minor);
        Ok(())
    }
}

impl CdrDeserialize for ProtocolVersion {
    fn deserialize(r: &mut CdrReader<'_>) -> Result<Self, CdrError> {
        Ok(ProtocolVersion {
            major: r.read_u8()?,
            minor: r.read_u8()?,
        })
    }
}

/// 구현을 만든 벤더. OMG가 배정한다 (Sec. 8.3.3.1.3).
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct VendorId(pub [u8; 2]);

impl VendorId {
    pub const UNKNOWN: Self = Self([0, 0]);
}

octet_array!(VendorId, 2);

/// writer가 change마다 1부터 차례로 붙이는 64비트 번호 (Sec. 8.3.5.4).
///
/// 와이어에서는 high (int32)가 먼저, low (uint32)가 다음이다 (Sec. 9.3.2.10).
/// 리틀 엔디안이어도 이 순서는 바뀌지 않으므로 int64 하나로 읽으면 틀린다.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct SequenceNumber(pub i64);

impl SequenceNumber {
    /// high = -1, low = 0 (Sec. 9.3.2.1).
    pub const UNKNOWN: Self = Self(-(1 << 32));
}

impl CdrSerialize for SequenceNumber {
    fn serialize(&self, w: &mut CdrWriter) -> Result<(), CdrError> {
        w.write_i32((self.0 >> 32) as i32);
        w.write_u32(self.0 as u32);
        Ok(())
    }
}

impl CdrDeserialize for SequenceNumber {
    fn deserialize(r: &mut CdrReader<'_>) -> Result<Self, CdrError> {
        let high = r.read_i32()?;
        let low = r.read_u32()?;
        Ok(SequenceNumber((i64::from(high) << 32) | i64::from(low)))
    }
}

/// base부터 최대 256개 범위 안의 번호 집합. ACKNACK과 GAP이 쓴다 (Sec. 8.3.5.5, 9.4.2.6).
///
/// 와이어: bitmapBase (8) + numBits (4) + 32비트 워드 M개, M = (numBits + 31) / 32.
/// 비트 0 (bitmapBase)은 첫 워드의 최상위 비트다. numBits가 워드 수까지 정하므로
/// 이 타입은 CDR sequence가 아니다.
#[derive(Clone, Copy, PartialEq, Eq)]
pub struct SequenceNumberSet {
    base: SequenceNumber,
    num_bits: u32,
    /// 받은 워드를 그대로 둔다. numBits 밖의 비트는 뜻이 없지만 다시 쓸 때 같은 바이트가 된다.
    bitmap: [u32; 8],
}

impl SequenceNumberSet {
    pub const MAX_BITS: u32 = 256;

    /// 비어 있는 집합 (numBits = 0).
    pub const fn new(base: SequenceNumber) -> Self {
        SequenceNumberSet {
            base,
            num_bits: 0,
            bitmap: [0; 8],
        }
    }

    pub const fn base(&self) -> SequenceNumber {
        self.base
    }

    pub const fn num_bits(&self) -> u32 {
        self.num_bits
    }

    /// 와이어에 실리는 워드 수.
    const fn words(&self) -> usize {
        self.num_bits.div_ceil(32) as usize
    }

    /// `seq`의 비트 위치. base보다 작거나 256 이상 떨어져 있으면 `None`.
    fn delta(&self, seq: SequenceNumber) -> Option<u32> {
        let delta = seq.0.checked_sub(self.base.0)?;
        (0..i64::from(Self::MAX_BITS))
            .contains(&delta)
            .then_some(delta as u32)
    }

    /// 번호를 집합에 넣는다. base부터 256개 범위 밖이면 넣지 않고 `false`.
    pub fn insert(&mut self, seq: SequenceNumber) -> bool {
        let Some(delta) = self.delta(seq) else {
            return false;
        };
        // RTPS 2.5 Sec. 9.4.2.6: bitmap[deltaN / 32] & (1 << (31 - deltaN % 32))
        self.bitmap[(delta / 32) as usize] |= 1 << (31 - delta % 32);
        self.num_bits = self.num_bits.max(delta + 1);
        true
    }

    pub fn contains(&self, seq: SequenceNumber) -> bool {
        match self.delta(seq) {
            Some(delta) if delta < self.num_bits => {
                self.bitmap[(delta / 32) as usize] & (1 << (31 - delta % 32)) != 0
            }
            _ => false,
        }
    }

    /// 집합에 든 번호를 작은 것부터.
    pub fn iter(&self) -> impl Iterator<Item = SequenceNumber> + '_ {
        (0..self.num_bits)
            .map(|delta| SequenceNumber(self.base.0 + i64::from(delta)))
            .filter(|seq| self.contains(*seq))
    }

    /// Sec. 9.4.2.6의 조건: bitmapBase >= 1. numBits <= 256은 이 타입이 늘 지킨다.
    pub const fn is_valid(&self) -> bool {
        self.base.0 >= 1
    }
}

/// 규격의 표기 `bitmapBase/numBits:bitmap` (Sec. 9.4.2.6). 비트는 numBits개를 모두 적는다.
impl fmt::Display for SequenceNumberSet {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}/{}", self.base.0, self.num_bits)?;
        if self.num_bits > 0 {
            write!(f, ":")?;
            for delta in 0..self.num_bits {
                let seq = SequenceNumber(self.base.0 + i64::from(delta));
                write!(f, "{}", u8::from(self.contains(seq)))?;
            }
        }
        Ok(())
    }
}

impl fmt::Debug for SequenceNumberSet {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "SequenceNumberSet({self})")
    }
}

impl CdrSerialize for SequenceNumberSet {
    fn serialize(&self, w: &mut CdrWriter) -> Result<(), CdrError> {
        w.write(&self.base)?;
        w.write_u32(self.num_bits);
        for word in &self.bitmap[..self.words()] {
            w.write_u32(*word);
        }
        Ok(())
    }
}

impl CdrDeserialize for SequenceNumberSet {
    fn deserialize(r: &mut CdrReader<'_>) -> Result<Self, CdrError> {
        let base = r.read()?;
        let offset = r.position();
        let num_bits = r.read_u32()?;
        if num_bits > Self::MAX_BITS {
            // 워드 수를 정하는 값이라 믿고 읽으면 안 된다. 워드를 읽기 전에 거부한다.
            return Err(CdrError::BoundExceeded {
                offset,
                len: num_bits as usize,
                bound: Self::MAX_BITS as usize,
            });
        }
        let mut set = SequenceNumberSet {
            base,
            num_bits,
            bitmap: [0; 8],
        };
        for word in &mut set.bitmap[..num_bits.div_ceil(32) as usize] {
            *word = r.read_u32()?;
        }
        Ok(set)
    }
}

/// writer / reader가 HEARTBEAT, ACKNACK을 보낼 때마다 올리는 순번 (Sec. 9.3.2.1, 9.4.2.13).
pub type Count = i32;

/// 시각. NTP처럼 초와 2^-32초 단위의 분수로 나타낸다 (Sec. 9.3.2.2).
///
/// Sec. 9.3.2.1의 IDL은 seconds를 unsigned long으로, Sec. 9.4.2.9의 그림은 long으로 적는다.
/// 비트는 같으므로 IDL을 따라 u32로 둔다.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub struct Time {
    pub seconds: u32,
    pub fraction: u32,
}

impl Time {
    pub const ZERO: Self = Self {
        seconds: 0,
        fraction: 0,
    };
    pub const INVALID: Self = Self {
        seconds: 0xffff_ffff,
        fraction: 0xffff_ffff,
    };
    pub const INFINITE: Self = Self {
        seconds: 0xffff_ffff,
        fraction: 0xffff_fffe,
    };

    /// 분수 부분을 나노초로 (내림). time = seconds + fraction / 2^32.
    pub const fn subsec_nanos(self) -> u32 {
        ((self.fraction as u64 * 1_000_000_000) >> 32) as u32
    }
}

impl CdrSerialize for Time {
    fn serialize(&self, w: &mut CdrWriter) -> Result<(), CdrError> {
        w.write_u32(self.seconds);
        w.write_u32(self.fraction);
        Ok(())
    }
}

impl CdrDeserialize for Time {
    fn deserialize(r: &mut CdrReader<'_>) -> Result<Self, CdrError> {
        Ok(Time {
            seconds: r.read_u32()?,
            fraction: r.read_u32()?,
        })
    }
}

/// 메시지를 보낼 수 있는 주소 하나: 전송 종류, 포트, 16바이트 주소 (Sec. 9.3.2.4).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Locator {
    pub kind: i32,
    pub port: u32,
    pub address: [u8; 16],
}

impl Locator {
    pub const KIND_INVALID: i32 = -1;
    pub const KIND_RESERVED: i32 = 0;
    pub const KIND_UDPV4: i32 = 1;
    pub const KIND_UDPV6: i32 = 2;
    pub const PORT_INVALID: u32 = 0;

    pub const INVALID: Self = Self {
        kind: Self::KIND_INVALID,
        port: Self::PORT_INVALID,
        address: [0; 16],
    };

    /// UDPv4 로케이터. IPv4 주소는 16바이트의 마지막 4바이트에 두고 앞 12바이트는 0이다.
    pub const fn udpv4(address: Ipv4Addr, port: u32) -> Self {
        let [a, b, c, d] = address.octets();
        Locator {
            kind: Self::KIND_UDPV4,
            port,
            address: [0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, a, b, c, d],
        }
    }

    /// UDPv4 로케이터면 IPv4 주소. 앞 12바이트는 검사하지 않는다.
    pub fn ipv4(&self) -> Option<Ipv4Addr> {
        let [.., a, b, c, d] = self.address;
        (self.kind == Self::KIND_UDPV4).then_some(Ipv4Addr::new(a, b, c, d))
    }
}

impl CdrSerialize for Locator {
    fn serialize(&self, w: &mut CdrWriter) -> Result<(), CdrError> {
        w.write_i32(self.kind);
        w.write_u32(self.port);
        w.write_bytes(&self.address);
        Ok(())
    }
}

impl CdrDeserialize for Locator {
    fn deserialize(r: &mut CdrReader<'_>) -> Result<Self, CdrError> {
        Ok(Locator {
            kind: r.read_i32()?,
            port: r.read_u32()?,
            address: r.read_array()?,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use mdds_cdr::{Endianness, XcdrVersion};

    fn to_bytes<T: CdrSerialize>(v: &T, endianness: Endianness) -> Vec<u8> {
        let mut w = CdrWriter::new(endianness, XcdrVersion::V1);
        w.write(v).unwrap();
        w.into_bytes()
    }

    fn from_bytes<T: CdrDeserialize>(bytes: &[u8], endianness: Endianness) -> Result<T, CdrError> {
        CdrReader::new(bytes, endianness, XcdrVersion::V1).read()
    }

    fn set_of(base: i64, seqs: &[i64]) -> SequenceNumberSet {
        let mut set = SequenceNumberSet::new(SequenceNumber(base));
        for seq in seqs {
            assert!(set.insert(SequenceNumber(*seq)));
        }
        set
    }

    #[test]
    fn sequence_number_is_high_then_low_in_both_endiannesses() {
        let seq = SequenceNumber(0x0000_0001_0000_0002);
        assert_eq!(
            to_bytes(&seq, Endianness::Little),
            [0x01, 0, 0, 0, 0x02, 0, 0, 0]
        );
        assert_eq!(
            to_bytes(&seq, Endianness::Big),
            [0, 0, 0, 0x01, 0, 0, 0, 0x02]
        );
        // int64 리틀 엔디안이었다면 02 00 00 00 01 00 00 00이다.
        assert_eq!(
            from_bytes::<SequenceNumber>(&[0x01, 0, 0, 0, 0x02, 0, 0, 0], Endianness::Little),
            Ok(seq)
        );
    }

    #[test]
    fn sequence_number_unknown_is_high_minus_one_low_zero() {
        assert_eq!(
            to_bytes(&SequenceNumber::UNKNOWN, Endianness::Big),
            [0xff, 0xff, 0xff, 0xff, 0, 0, 0, 0]
        );
    }

    #[test]
    fn sequence_number_set_matches_the_example_in_the_specification() {
        // RTPS 2.5 Sec. 9.4.2.6 Table 9.5: "1234/12:00110"은 1236과 1237이다.
        let mut set = set_of(1234, &[1236, 1237]);
        assert_eq!(set.to_string(), "1234/4:0011");
        // numBits를 12로 늘리려면 뒤쪽 번호를 넣었다 빼는 대신 와이어에서 읽는다.
        let wire = [
            0, 0, 0, 0, 0, 0, 0x04, 0xd2, // bitmapBase 1234
            0, 0, 0, 12, // numBits
            0x30, 0, 0, 0, // 0011 0000 ...
        ];
        set = from_bytes(&wire, Endianness::Big).unwrap();
        assert_eq!(set.to_string(), "1234/12:001100000000");
        assert_eq!(
            set.iter().collect::<Vec<_>>(),
            [SequenceNumber(1236), SequenceNumber(1237)]
        );
        assert_eq!(to_bytes(&set, Endianness::Big), wire);
    }

    #[test]
    fn sequence_number_set_bit_zero_is_the_msb_of_the_first_word() {
        let set = set_of(1, &[1]);
        assert_eq!(
            to_bytes(&set, Endianness::Big)[12..],
            [0x80, 0x00, 0x00, 0x00]
        );
        // 리틀 엔디안에서는 워드의 바이트 순서만 뒤집힌다. 비트 번호는 워드 값 기준이다.
        assert_eq!(
            to_bytes(&set, Endianness::Little)[12..],
            [0x00, 0x00, 0x00, 0x80]
        );
    }

    #[test]
    fn sequence_number_set_word_count_follows_num_bits() {
        assert_eq!(to_bytes(&set_of(1, &[]), Endianness::Little).len(), 12);
        assert_eq!(to_bytes(&set_of(1, &[32]), Endianness::Little).len(), 16);
        assert_eq!(to_bytes(&set_of(1, &[33]), Endianness::Little).len(), 20);
        assert_eq!(to_bytes(&set_of(1, &[256]), Endianness::Little).len(), 44);
    }

    #[test]
    fn sequence_number_set_rejects_numbers_outside_the_window() {
        let mut set = SequenceNumberSet::new(SequenceNumber(10));
        assert!(!set.insert(SequenceNumber(9)));
        assert!(!set.insert(SequenceNumber(266)));
        assert!(set.insert(SequenceNumber(265)));
        assert!(!set.contains(SequenceNumber(9)));
        assert!(!set.contains(SequenceNumber(i64::MAX)));
        assert!(!set.contains(SequenceNumber(i64::MIN)));
    }

    #[test]
    fn sequence_number_set_with_more_than_256_bits_is_an_error() {
        let mut wire = vec![0, 0, 0, 0, 0, 0, 0, 1];
        wire.extend_from_slice(&257u32.to_be_bytes());
        wire.extend_from_slice(&[0xff; 36]);
        assert_eq!(
            from_bytes::<SequenceNumberSet>(&wire, Endianness::Big),
            Err(CdrError::BoundExceeded {
                offset: 8,
                len: 257,
                bound: 256
            })
        );
        // numBits가 터무니없이 커도 그만큼 할당하거나 읽지 않는다.
        wire[8..12].copy_from_slice(&u32::MAX.to_be_bytes());
        assert!(matches!(
            from_bytes::<SequenceNumberSet>(&wire, Endianness::Big),
            Err(CdrError::BoundExceeded { .. })
        ));
    }

    #[test]
    fn sequence_number_set_validity_needs_base_of_at_least_one() {
        assert!(SequenceNumberSet::new(SequenceNumber(1)).is_valid());
        assert!(!SequenceNumberSet::new(SequenceNumber(0)).is_valid());
    }

    #[test]
    fn time_fraction_is_in_units_of_two_to_the_minus_32_seconds() {
        let half = Time {
            seconds: 1,
            fraction: 0x8000_0000,
        };
        assert_eq!(half.subsec_nanos(), 500_000_000);
        assert_eq!(
            to_bytes(&half, Endianness::Little),
            [1, 0, 0, 0, 0, 0, 0, 0x80]
        );
        assert_eq!(Time::INVALID.subsec_nanos(), 999_999_999);
    }

    #[test]
    fn locator_udpv4_address_is_in_the_last_four_octets() {
        let locator = Locator::udpv4(Ipv4Addr::new(239, 255, 0, 1), 7400);
        let bytes = to_bytes(&locator, Endianness::Little);
        assert_eq!(bytes.len(), 24);
        assert_eq!(bytes[..8], [1, 0, 0, 0, 0xe8, 0x1c, 0, 0]);
        assert_eq!(bytes[8..20], [0; 12]);
        assert_eq!(bytes[20..], [239, 255, 0, 1]);
        assert_eq!(
            from_bytes::<Locator>(&bytes, Endianness::Little),
            Ok(locator)
        );
        assert_eq!(locator.ipv4(), Some(Ipv4Addr::new(239, 255, 0, 1)));
        assert_eq!(Locator::INVALID.ipv4(), None);
    }

    #[test]
    fn guid_is_prefix_then_entity_id_without_byte_swapping() {
        let guid = Guid {
            prefix: GuidPrefix([1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12]),
            entity_id: EntityId::PARTICIPANT,
        };
        let expected = [1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 0, 0, 1, 0xc1];
        assert_eq!(to_bytes(&guid, Endianness::Little), expected);
        assert_eq!(to_bytes(&guid, Endianness::Big), expected);
        assert_eq!(format!("{guid:?}"), "0102030405060708090a0b0c:000001c1");
    }

    #[test]
    fn entity_kind_tells_builtin_from_user_defined() {
        assert!(EntityId::SPDP_BUILTIN_PARTICIPANT_ANNOUNCER.is_builtin());
        assert_eq!(
            EntityId::SPDP_BUILTIN_PARTICIPANT_ANNOUNCER.entity_kind(),
            0xc2
        );
        assert!(!EntityId([0x00, 0x00, 0x01, 0x02]).is_builtin());
        assert!(!EntityId::UNKNOWN.is_builtin());
    }
}
