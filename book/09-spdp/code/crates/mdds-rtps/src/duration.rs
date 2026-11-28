//! 와이어의 시간 길이 `Duration_t` (RTPS 2.5 Sec. 9.3.2.1, 9.3.2.3).
//!
//! DDS의 의미를 담는 [`crate::qos::Duration`] (무한대 변이가 있는 enum)과 다른 타입이다.
//! 이 타입은 와이어의 8바이트 그대로이고, 뜻을 따질 때 `qos::Duration`으로 바꾼다.

use core::fmt;

use mdds_cdr::{CdrDeserialize, CdrError, CdrReader, CdrSerialize, CdrWriter};

use crate::qos;

/// 초 (int32)와 2^-32초 단위의 분수 (uint32). time = seconds + fraction / 2^32 (Sec. 9.3.2.3).
///
/// [`crate::Time`]과 바이트 배치는 같지만 seconds가 부호 있는 정수다 (Sec. 9.3.2.1 IDL).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct DurationT {
    pub seconds: i32,
    pub fraction: u32,
}

/// 와이어 값이 DDS의 시간 길이로 뜻이 통하지 않는다.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DurationError {
    /// seconds가 음수다. 규격은 음수의 뜻을 정하지 않았다.
    Negative(DurationT),
}

impl fmt::Display for DurationError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            DurationError::Negative(d) => {
                write!(f, "negative duration {{{}, {:#x}}}", d.seconds, d.fraction)
            }
        }
    }
}

impl std::error::Error for DurationError {}

impl DurationT {
    // RTPS 2.5 Sec. 9.3.2.1: DURATION_ZERO, DURATION_INFINITE
    pub const ZERO: Self = Self {
        seconds: 0,
        fraction: 0,
    };
    pub const INFINITE: Self = Self {
        seconds: 0x7fff_ffff,
        fraction: 0xffff_ffff,
    };

    /// 무한대가 아닌 값 가운데 가장 큰 것. 이보다 긴 유한 길이는 이 값으로 줄인다.
    pub const MAX_FINITE: Self = Self {
        seconds: 0x7fff_ffff,
        fraction: 0xffff_fffe,
    };

    pub const fn from_secs(seconds: i32) -> Self {
        Self {
            seconds,
            fraction: 0,
        }
    }

    pub const fn is_infinite(self) -> bool {
        self.seconds == Self::INFINITE.seconds && self.fraction == Self::INFINITE.fraction
    }

    /// 나노초를 분수로. 올림이라 [`Self::subsec_nanos`]로 되돌리면 같은 나노초가 나온다.
    /// 999,999,999 나노초도 2^32보다 작은 분수가 된다.
    const fn nanos_to_fraction(nanos: u32) -> u32 {
        ((nanos as u64) << 32).div_ceil(1_000_000_000) as u32
    }

    /// 분수를 나노초로 (내림).
    pub const fn subsec_nanos(self) -> u32 {
        ((self.fraction as u64 * 1_000_000_000) >> 32) as u32
    }
}

impl From<qos::Duration> for DurationT {
    fn from(d: qos::Duration) -> Self {
        match d {
            qos::Duration::Infinite => DurationT::INFINITE,
            qos::Duration::Finite(d) => match i32::try_from(d.as_secs()) {
                // 분수는 많아야 0xffff_fffc라 무한대 {0x7fffffff, 0xffffffff}와 겹치지 않는다.
                Ok(seconds) => DurationT {
                    seconds,
                    fraction: DurationT::nanos_to_fraction(d.subsec_nanos()),
                },
                Err(_) => DurationT::MAX_FINITE,
            },
        }
    }
}

impl TryFrom<DurationT> for qos::Duration {
    type Error = DurationError;

    fn try_from(d: DurationT) -> Result<Self, Self::Error> {
        if d.is_infinite() {
            return Ok(qos::Duration::Infinite);
        }
        let Ok(seconds) = u64::try_from(d.seconds) else {
            return Err(DurationError::Negative(d));
        };
        Ok(qos::Duration::Finite(core::time::Duration::new(
            seconds,
            d.subsec_nanos(),
        )))
    }
}

impl CdrSerialize for DurationT {
    fn serialize(&self, w: &mut CdrWriter) -> Result<(), CdrError> {
        w.write_i32(self.seconds);
        w.write_u32(self.fraction);
        Ok(())
    }
}

impl CdrDeserialize for DurationT {
    fn deserialize(r: &mut CdrReader<'_>) -> Result<Self, CdrError> {
        Ok(DurationT {
            seconds: r.read_i32()?,
            fraction: r.read_u32()?,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use core::time::Duration;
    use mdds_cdr::{Endianness, XcdrVersion};

    fn to_wire(d: Duration) -> DurationT {
        qos::Duration::Finite(d).into()
    }

    fn from_wire(d: DurationT) -> qos::Duration {
        d.try_into().unwrap()
    }

    #[test]
    fn whole_seconds_have_zero_fraction() {
        // Cyclone이 알린 lease 10초 (캡처의 seconds 10, fraction 0).
        assert_eq!(to_wire(Duration::from_secs(10)), DurationT::from_secs(10));
        assert_eq!(
            from_wire(DurationT::from_secs(20)),
            qos::Duration::from_secs(20)
        );
    }

    #[test]
    fn half_a_second_is_two_to_the_31() {
        let d = to_wire(Duration::from_millis(1500));
        assert_eq!(
            d,
            DurationT {
                seconds: 1,
                fraction: 0x8000_0000
            }
        );
        assert_eq!(from_wire(d), qos::Duration::from_millis(1500));
    }

    #[test]
    fn nanoseconds_survive_the_round_trip() {
        for nanos in [1, 100_000_000, 123_456_789, 999_999_999] {
            let d = Duration::new(3, nanos);
            assert_eq!(from_wire(to_wire(d)), qos::Duration::Finite(d), "{nanos}");
        }
    }

    #[test]
    fn infinite_has_its_own_bit_pattern() {
        assert_eq!(
            DurationT::from(qos::Duration::Infinite),
            DurationT::INFINITE
        );
        assert_eq!(from_wire(DurationT::INFINITE), qos::Duration::Infinite);
        // 같은 seconds라도 분수가 다르면 유한 값이다.
        assert!(matches!(
            from_wire(DurationT::MAX_FINITE),
            qos::Duration::Finite(_)
        ));
    }

    #[test]
    fn finite_values_never_become_infinite() {
        let huge = Duration::new(u64::MAX, 999_999_999);
        assert_eq!(to_wire(huge), DurationT::MAX_FINITE);
        // 999,999,999 나노초의 분수는 0xffff_fffc라 무한대의 비트와 겹치지 않는다.
        let edge = to_wire(Duration::new(0x7fff_ffff, 999_999_999));
        assert_eq!(edge.fraction, 0xffff_fffc);
        assert!(!edge.is_infinite());
    }

    #[test]
    fn negative_seconds_are_rejected() {
        let d = DurationT {
            seconds: -1,
            fraction: 0,
        };
        assert_eq!(qos::Duration::try_from(d), Err(DurationError::Negative(d)));
    }

    #[test]
    fn wire_layout_is_seconds_then_fraction() {
        let mut w = CdrWriter::new(Endianness::Little, XcdrVersion::V1);
        w.write(&DurationT::INFINITE).unwrap();
        assert_eq!(
            w.into_bytes(),
            [0xff, 0xff, 0xff, 0x7f, 0xff, 0xff, 0xff, 0xff]
        );
    }
}
