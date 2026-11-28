//! UDP 포트 공식과 기본 멀티캐스트 주소 (RTPS 2.5 Sec. 9.6.2).
//!
//! 포트는 도메인 번호와 participantId로 정해진다. 같은 도메인의 참가자는 모두 같은
//! 멀티캐스트 포트를 쓰고, 같은 호스트의 참가자는 participantId로 유니캐스트 포트를 나눈다.
//! 이 모듈은 계산만 한다. 어느 participantId가 비어 있는지 찾는 일 (포트를 실제로 열어 보기)은
//! 드라이버가 한다.

use core::net::Ipv4Addr;

/// SPDP의 기본 멀티캐스트 주소 239.255.0.1 (Sec. 9.6.2.4 DefaultMulticastLocator).
pub const DEFAULT_MULTICAST_ADDRESS: Ipv4Addr = Ipv4Addr::new(239, 255, 0, 1);

/// 포트 공식의 매개변수 (Sec. 9.6.2.3).
///
/// 규격은 구현이 이 값을 사용자에게 열어 두라고 요구하므로 (Sec. 9.6.2.3 "Implementations
/// must expose these parameters") 필드를 공개한다. 상호운용을 위한 기본값은 [`Self::DEFAULT`]다.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PortMapping {
    /// PB: 포트 기준값.
    pub port_base: u16,
    /// DG: 도메인 번호 하나에 더하는 간격.
    pub domain_id_gain: u16,
    /// PG: participantId 하나에 더하는 간격.
    pub participant_id_gain: u16,
    /// d0: SPDP 멀티캐스트 (디스커버리).
    pub d0: u16,
    /// d1: SPDP 유니캐스트 (디스커버리).
    pub d1: u16,
    /// d2: 사용자 트래픽 멀티캐스트.
    pub d2: u16,
    /// d3: 사용자 트래픽 유니캐스트.
    pub d3: u16,
}

impl PortMapping {
    /// 규격의 기본값: PB 7400, DG 250, PG 2, d0 0, d1 10, d2 1, d3 11 (Sec. 9.6.2.3).
    pub const DEFAULT: Self = Self {
        port_base: 7400,
        domain_id_gain: 250,
        participant_id_gain: 2,
        d0: 0,
        d1: 10,
        d2: 1,
        d3: 11,
    };

    /// SPDP_WELL_KNOWN_MULTICAST_PORT = PB + DG * domainId + d0 (Sec. 9.6.2.1 Table 9.15).
    pub fn spdp_multicast_port(&self, domain_id: u32) -> Option<u16> {
        self.port(domain_id, self.d0, None)
    }

    /// SPDP_WELL_KNOWN_UNICAST_PORT = PB + DG * domainId + d1 + PG * participantId
    /// (Sec. 9.6.2.1 Table 9.15).
    pub fn spdp_unicast_port(&self, domain_id: u32, participant_id: u32) -> Option<u16> {
        self.port(domain_id, self.d1, Some(participant_id))
    }

    /// 사용자 트래픽 멀티캐스트 = PB + DG * domainId + d2 (Sec. 9.6.2.2 Table 9.16).
    pub fn user_multicast_port(&self, domain_id: u32) -> Option<u16> {
        self.port(domain_id, self.d2, None)
    }

    /// 사용자 트래픽 유니캐스트 = PB + DG * domainId + d3 + PG * participantId
    /// (Sec. 9.6.2.2 Table 9.16).
    pub fn user_unicast_port(&self, domain_id: u32, participant_id: u32) -> Option<u16> {
        self.port(domain_id, self.d3, Some(participant_id))
    }

    /// 공식을 u64로 계산하고 UDP 포트 (16비트)에 들어가지 않으면 `None`.
    fn port(&self, domain_id: u32, offset: u16, participant_id: Option<u32>) -> Option<u16> {
        let participant =
            participant_id.map_or(0, |id| u64::from(self.participant_id_gain) * u64::from(id));
        let port = u64::from(self.port_base)
            + u64::from(self.domain_id_gain) * u64::from(domain_id)
            + u64::from(offset)
            + participant;
        u16::try_from(port).ok()
    }
}

impl Default for PortMapping {
    fn default() -> Self {
        Self::DEFAULT
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const P: PortMapping = PortMapping::DEFAULT;

    #[test]
    fn domain_zero_ports_match_the_captures() {
        // cyclone-fastdds 캡처: SPDP 멀티캐스트 7400, Fast DDS의 유니캐스트 7410 / 7411.
        assert_eq!(P.spdp_multicast_port(0), Some(7400));
        assert_eq!(P.spdp_unicast_port(0, 0), Some(7410));
        assert_eq!(P.user_multicast_port(0), Some(7401));
        assert_eq!(P.user_unicast_port(0, 0), Some(7411));
    }

    #[test]
    fn participant_id_moves_unicast_ports_by_two() {
        assert_eq!(P.spdp_unicast_port(0, 1), Some(7412));
        assert_eq!(P.user_unicast_port(0, 1), Some(7413));
    }

    #[test]
    fn domain_id_moves_every_port_by_250() {
        assert_eq!(P.spdp_multicast_port(1), Some(7650));
        assert_eq!(P.user_unicast_port(1, 0), Some(7661));
    }

    #[test]
    fn ports_that_do_not_fit_in_16_bits_are_none() {
        // 7400 + 250 * 232 = 65400. 233은 65650으로 넘친다.
        assert_eq!(P.spdp_multicast_port(232), Some(65400));
        assert_eq!(P.spdp_multicast_port(233), None);
        // 도메인 232의 사용자 유니캐스트는 participantId 62까지 들어간다 (65411 + 2 * 62 = 65535).
        assert_eq!(P.user_unicast_port(232, 62), Some(65535));
        assert_eq!(P.user_unicast_port(232, 63), None);
        assert_eq!(P.user_unicast_port(u32::MAX, u32::MAX), None);
    }
}
