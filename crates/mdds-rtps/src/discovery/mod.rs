//! 디스커버리 (RTPS 2.5 Sec. 8.5). 지금은 참가자 디스커버리 SPDP만 있다 (chapter9).
//!
//! - [`participant_data`]: SPDPdiscoveredParticipantData와 PID.
//! - [`spdp`]: 주기 공지, 발견한 참가자 목록, lease 만료. 시각은 바깥에서 받는다.

mod chapter8_stand_in;
pub mod participant_data;
pub mod spdp;

// chapter8 merge 때 chapter8의 실제 API로 바꾼다 (chapter8_stand_in.rs 참고).
pub use chapter8_stand_in::{
    MDDS_VENDOR_ID, PortParameters, SPDP_MULTICAST_ADDRESS, spdp_default_multicast_locator,
};
pub use participant_data::{BuiltinEndpointSet, ParticipantData, ParticipantDataError};
pub use spdp::{
    DiscoveredParticipant, RemovalReason, Spdp, SpdpConfig, SpdpError, SpdpEvent, SpdpSample,
    Transmit,
};
