//! 디스커버리 (RTPS 2.5 Sec. 8.5). 지금은 참가자 디스커버리 SPDP만 있다 (chapter9).
//!
//! - [`participant_data`]: SPDPdiscoveredParticipantData와 PID.
//! - [`spdp`]: 주기 공지, 발견한 참가자 목록, lease 만료. 시각은 바깥에서 받는다.

pub mod participant_data;
pub mod spdp;

pub use participant_data::{BuiltinEndpointSet, ParticipantData, ParticipantDataError};
pub use spdp::{
    DiscoveredParticipant, RemovalReason, Spdp, SpdpConfig, SpdpError, SpdpEvent, SpdpSample,
    Transmit, spdp_default_multicast_locator,
};
