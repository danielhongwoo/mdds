//! 단위 테스트가 함께 쓰는 값.

use core::time::Duration;

use crate::message::Header;
use crate::receiver::Receiver;
use crate::types::{EntityId, Guid, GuidPrefix, ProtocolVersion, VendorId};

pub const WRITER_PREFIX: GuidPrefix = GuidPrefix([1; 12]);
pub const READER_PREFIX: GuidPrefix = GuidPrefix([2; 12]);

pub const WRITER: Guid = Guid {
    prefix: WRITER_PREFIX,
    entity_id: EntityId([0, 0, 1, 0x02]),
};
pub const READER: Guid = Guid {
    prefix: READER_PREFIX,
    entity_id: EntityId([0, 0, 1, 0x07]),
};

pub const fn ms(n: u64) -> Duration {
    Duration::from_millis(n)
}

/// `from` 참가자가 보낸 메시지를 `to` 참가자가 읽기 시작할 때의 Receiver 상태.
pub fn receiver(from: GuidPrefix, to: GuidPrefix) -> Receiver {
    let header = Header {
        version: ProtocolVersion::V2_5,
        vendor_id: VendorId([0x01, 0x10]),
        guid_prefix: from,
    };
    Receiver::new(&header, to)
}
