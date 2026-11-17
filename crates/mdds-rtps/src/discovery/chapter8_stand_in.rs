//! chapter8 (best-effort 전송과 UDP)이 맡는 것의 최소 대역.
//!
//! **merge 때 chapter8의 실제 API로 바꾸고 이 파일은 지운다.** chapter9는 chapter8과 동시에
//! 쓰여서 그 API를 볼 수 없었다. 여기에는 SPDP가 꼭 필요한 것만 둔다.
//! - UDP 포트 공식과 SPDP 기본 멀티캐스트 로케이터 (RTPS 2.5 Sec. 9.6.2): chapter8의 포트 모듈로.
//! - mdds의 vendorId: chapter8의 `MDDS_VENDOR_ID` 상수로.
//! - DATA 하나를 RTPS 메시지 하나로 감싸기: chapter8의 StatelessWriter (Sec. 8.4.8.1)가
//!   ReaderLocator마다 메시지를 만드는 경로로.
//!
//! 바깥 (테스트, 드라이버)은 이 파일의 이름을 직접 쓰지 않고 `discovery`가 다시 내보낸 것만 쓴다.

use core::net::Ipv4Addr;

use crate::message::{Header, Message, MessageError};
use crate::submessage::{Data, Submessage};
use crate::types::{GuidPrefix, Locator, ProtocolVersion, VendorId};

/// mdds의 vendorId {0x02, 0x48}. OMG가 배정한 값이 아니라 저자가 고른 값이다 (근거는 chapter8
/// 저자 노트). merge 때 chapter8의 `mdds_rtps::MDDS_VENDOR_ID`로 바꾼다.
///
/// RTPS 2.5 Sec. 9.3.1.5: mdds 참가자의 guidPrefix 앞 2바이트도 이 값이다.
pub const MDDS_VENDOR_ID: VendorId = VendorId([0x02, 0x48]);

/// UDP 포트 공식의 매개변수 (RTPS 2.5 Sec. 9.6.2.3). 기본값은 상호운용을 위해 반드시 써야 한다.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PortParameters {
    pub port_base: u32,
    pub domain_id_gain: u32,
    pub participant_id_gain: u32,
    pub d0: u32,
    pub d1: u32,
    pub d2: u32,
    pub d3: u32,
}

impl Default for PortParameters {
    fn default() -> Self {
        // RTPS 2.5 Sec. 9.6.2.3
        PortParameters {
            port_base: 7400,
            domain_id_gain: 250,
            participant_id_gain: 2,
            d0: 0,
            d1: 10,
            d2: 1,
            d3: 11,
        }
    }
}

impl PortParameters {
    /// SPDP_WELL_KNOWN_MULTICAST_PORT = PB + DG * domainId + d0 (Sec. 9.6.2.1 Table 9.15).
    pub const fn spdp_multicast_port(&self, domain_id: u32) -> u32 {
        self.port_base + self.domain_id_gain * domain_id + self.d0
    }

    /// SPDP_WELL_KNOWN_UNICAST_PORT = PB + DG * domainId + d1 + PG * participantId (Table 9.15).
    pub const fn spdp_unicast_port(&self, domain_id: u32, participant_id: u32) -> u32 {
        self.port_base
            + self.domain_id_gain * domain_id
            + self.d1
            + self.participant_id_gain * participant_id
    }
}

/// SPDP의 기본 멀티캐스트 주소 239.255.0.1 (RTPS 2.5 Sec. 9.6.2.4).
pub const SPDP_MULTICAST_ADDRESS: Ipv4Addr = Ipv4Addr::new(239, 255, 0, 1);

/// DefaultMulticastLocator = {UDPv4, 239.255.0.1, PB + DG * domainId + d0} (Sec. 9.6.2.4).
/// 모든 참가자가 이 주소로 공지하고 이 주소에서 듣는다.
pub fn spdp_default_multicast_locator(domain_id: u32) -> Locator {
    Locator::udpv4(
        SPDP_MULTICAST_ADDRESS,
        PortParameters::default().spdp_multicast_port(domain_id),
    )
}

/// DATA 서브메시지 하나를 담은 RTPS 메시지의 바이트.
///
/// INFO_TS는 붙이지 않는다. SPDP DATA에는 source timestamp가 필요 없다 (8.5.3의 어느 동작도
/// 시각을 쓰지 않는다). 시각을 붙일지는 chapter8의 writer가 정한다.
/// 헤더의 vendorId는 보내는 구현, 곧 mdds다 (RTPS 2.5 Sec. 8.3.3.1.3).
pub fn data_message(guid_prefix: GuidPrefix, data: Data<'_>) -> Result<Vec<u8>, MessageError> {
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

    #[test]
    fn default_ports_for_domain_zero() {
        let p = PortParameters::default();
        assert_eq!(p.spdp_multicast_port(0), 7400);
        assert_eq!(p.spdp_unicast_port(0, 0), 7410);
        assert_eq!(p.spdp_unicast_port(0, 1), 7412);
        assert_eq!(p.spdp_multicast_port(1), 7650);
        assert_eq!(
            spdp_default_multicast_locator(0).ipv4(),
            Some(SPDP_MULTICAST_ADDRESS)
        );
    }
}
