//! 사용자 API와 UDP transport (chapter8부터)
//!
//! mdds-rtps (I/O-free core)가 계산한 메시지를 실제 소켓으로 보내고, 받은 바이트를 다시
//! 코어에 넘기는 드라이버다. 소켓과 스레드는 이 crate에만 있다.
//!
//! - [`udp`]: participantId 찾기, 유니캐스트 / 멀티캐스트 소켓, 받기 스레드 (chapter8).
//! - [`participant`]: 드라이버와 writer / reader를 잇는 최소 API (chapter8), SPDP (chapter9),
//!   reliable writer / reader (chapter10).

pub mod participant;
pub mod udp;

pub use participant::{
    DiscoveryConfig, Participant, ReaderHandle, ReaderStats, ReliableReaderHandle,
    ReliableWriterHandle, Sample, WriterHandle,
};
pub use udp::{Datagram, UdpConfig, UdpTransport};
