//! RTPS 메시지와 상태 머신, I/O-free core (chapter5부터)
//!
//! 이 crate는 소켓, 시계, 스레드를 쓰지 않는다. 받은 바이트를 구조체로, 구조체를 보낼
//! 바이트로 바꾸고 상태를 계산할 뿐이다. 실제 송수신은 바깥의 드라이버가 한다.
//!
//! - [`qos`]: 매칭 여부를 정하는 QoS 정책 (chapter5).
//! - [`types`]: GUID, SequenceNumber, SequenceNumberSet, Time, Locator (chapter7).
//! - [`message`], [`submessage`], [`parameter`]: 메시지를 읽고 쓰기 (chapter7).
//! - [`receiver`]: 메시지 하나를 읽는 동안의 상태 (chapter7).
//! - [`history`]: HistoryCache와 CacheChange (chapter8).
//! - [`stateless_writer`], [`best_effort_reader`]: best-effort로 보내고 받기 (chapter8).
//! - [`port`]: UDP 포트 공식과 기본 멀티캐스트 주소 (chapter8).
//! - [`duration`]: 와이어의 Duration_t (chapter9).
//! - [`discovery`]: 참가자 디스커버리 SPDP (chapter9).
//! - [`reliable`]: reliable writer와 reader의 상태 머신 (chapter10).

pub mod best_effort_reader;
pub mod discovery;
pub mod duration;
pub mod history;
pub mod message;
pub mod parameter;
pub mod port;
pub mod qos;
pub mod receiver;
pub mod reliable;
pub mod stateless_writer;
pub mod submessage;
pub mod types;

pub use best_effort_reader::{BestEffortReader, DataOutcome};
pub use history::{CacheChange, ChangeKind, HistoryCache};
pub use message::{Header, Message, MessageError, Submessages};
pub use parameter::{Parameter, ParameterId, ParameterList, ParameterListError};
pub use port::{DEFAULT_MULTICAST_ADDRESS, PortMapping};
pub use receiver::Receiver;
pub use stateless_writer::{MDDS_VENDOR_ID, OutgoingMessage, ReaderLocator, StatelessWriter};
pub use submessage::{
    AckNack, Data, Gap, Heartbeat, InfoDestination, InfoSource, InfoTimestamp, Pad,
    SerializedPayload, Submessage, SubmessageError, SubmessageHeader, Unknown,
};
pub use types::{
    Count, EntityId, Guid, GuidPrefix, Locator, ProtocolVersion, SequenceNumber, SequenceNumberSet,
    Time, VendorId,
};
