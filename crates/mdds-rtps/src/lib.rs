//! RTPS 메시지와 상태 머신, I/O-free core (chapter5부터)
//!
//! 이 crate는 소켓, 시계, 스레드를 쓰지 않는다. 받은 바이트를 구조체로, 구조체를 보낼
//! 바이트로 바꾸고 상태를 계산할 뿐이다. 실제 송수신은 바깥의 드라이버가 한다.
//!
//! - [`qos`]: 매칭 여부를 정하는 QoS 정책 (chapter5).
//! - [`types`]: GUID, SequenceNumber, SequenceNumberSet, Time, Locator (chapter7).
//! - [`message`], [`submessage`], [`parameter`]: 메시지를 읽고 쓰기 (chapter7).
//! - [`receiver`]: 메시지 하나를 읽는 동안의 상태 (chapter7).

pub mod message;
pub mod parameter;
pub mod qos;
pub mod receiver;
pub mod submessage;
pub mod types;

pub use message::{Header, Message, MessageError, Submessages};
pub use parameter::{Parameter, ParameterId, ParameterList, ParameterListError};
pub use receiver::Receiver;
pub use submessage::{
    AckNack, Data, Gap, Heartbeat, InfoDestination, InfoSource, InfoTimestamp, Pad,
    SerializedPayload, Submessage, SubmessageError, SubmessageHeader, Unknown,
};
pub use types::{
    Count, EntityId, Guid, GuidPrefix, Locator, ProtocolVersion, SequenceNumber, SequenceNumberSet,
    Time, VendorId,
};
