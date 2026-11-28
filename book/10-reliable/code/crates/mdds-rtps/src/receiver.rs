//! 메시지 하나를 읽는 동안 유지하는 상태 (RTPS 2.5 Sec. 8.3.4).
//!
//! 서브메시지는 EntityId 4바이트만 싣는다. 누가 보냈고 누구에게 가는지 (GuidPrefix),
//! 언제 쓴 것인지 (timestamp)는 메시지 헤더와 앞선 INFO_* 서브메시지가 정한다.
//! 이 상태는 메시지마다 새로 만든다.

use crate::message::Header;
use crate::submessage::Submessage;
use crate::types::{EntityId, Guid, GuidPrefix, ProtocolVersion, Time, VendorId};

/// 메시지 수신 상태. Sec. 8.3.4 Table 8.17 가운데 이 crate가 해석하는 서브메시지가
/// 바꾸는 것만 둔다. 응답 로케이터 목록 (INFO_REPLY)과 HeaderExtension의 항목은 없다.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Receiver {
    pub source_version: ProtocolVersion,
    pub source_vendor_id: VendorId,
    /// 뒤따르는 서브메시지의 writer (DATA, HEARTBEAT, GAP) 또는 reader (ACKNACK)가
    /// 속한 참가자.
    pub source_guid_prefix: GuidPrefix,
    /// 뒤따르는 서브메시지가 향하는 참가자. 처음에는 메시지를 받은 참가자 자신이다.
    pub dest_guid_prefix: GuidPrefix,
    /// 뒤따르는 DATA의 source timestamp. INFO_TS가 없으면 `None`이다.
    pub timestamp: Option<Time>,
    /// 메시지를 받은 참가자. INFO_DST가 GUIDPREFIX_UNKNOWN일 때 되돌릴 값이다.
    local_guid_prefix: GuidPrefix,
}

impl Receiver {
    /// 새 메시지의 헤더로 상태를 만든다 (Sec. 8.3.4 Table 8.17, Sec. 8.3.6.4).
    pub const fn new(header: &Header, local_guid_prefix: GuidPrefix) -> Self {
        Receiver {
            source_version: header.version,
            source_vendor_id: header.vendor_id,
            source_guid_prefix: header.guid_prefix,
            dest_guid_prefix: local_guid_prefix,
            timestamp: None,
            local_guid_prefix,
        }
    }

    /// 서브메시지 하나를 반영한다. INFO_TS, INFO_DST, INFO_SRC만 상태를 바꾼다.
    pub fn apply(&mut self, submessage: &Submessage<'_>) {
        match submessage {
            // RTPS 2.5 Sec. 8.3.8.11.4
            Submessage::InfoTimestamp(info) => self.timestamp = info.timestamp,
            // RTPS 2.5 Sec. 8.3.8.8.4
            Submessage::InfoDestination(info) => {
                self.dest_guid_prefix = if info.guid_prefix == GuidPrefix::UNKNOWN {
                    self.local_guid_prefix
                } else {
                    info.guid_prefix
                };
            }
            // RTPS 2.5 Sec. 8.3.8.10.4
            Submessage::InfoSource(info) => {
                self.source_guid_prefix = info.guid_prefix;
                self.source_version = info.protocol_version;
                self.source_vendor_id = info.vendor_id;
                self.timestamp = None;
            }
            _ => {}
        }
    }

    /// 뒤따르는 서브메시지가 이 참가자에게 온 것인가.
    pub fn is_for_local_participant(&self) -> bool {
        self.dest_guid_prefix == self.local_guid_prefix
    }

    /// 보낸 쪽 엔티티의 GUID. DATA / HEARTBEAT / GAP의 writerId, ACKNACK의 readerId에 쓴다.
    pub const fn source_guid(&self, entity_id: EntityId) -> Guid {
        Guid {
            prefix: self.source_guid_prefix,
            entity_id,
        }
    }

    /// 받는 쪽 엔티티의 GUID. DATA / HEARTBEAT / GAP의 readerId, ACKNACK의 writerId에 쓴다.
    pub const fn dest_guid(&self, entity_id: EntityId) -> Guid {
        Guid {
            prefix: self.dest_guid_prefix,
            entity_id,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::submessage::{InfoDestination, InfoSource, InfoTimestamp};
    use mdds_cdr::Endianness;

    const SENDER: GuidPrefix = GuidPrefix([0x01, 0x0f, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1]);
    const LOCAL: GuidPrefix = GuidPrefix([0x01, 0x10, 2, 2, 2, 2, 2, 2, 2, 2, 2, 2]);
    const OTHER: GuidPrefix = GuidPrefix([0x01, 0x10, 3, 3, 3, 3, 3, 3, 3, 3, 3, 3]);

    fn receiver() -> Receiver {
        let header = Header {
            version: ProtocolVersion { major: 2, minor: 3 },
            vendor_id: VendorId([0x01, 0x0f]),
            guid_prefix: SENDER,
        };
        Receiver::new(&header, LOCAL)
    }

    fn info_dst(guid_prefix: GuidPrefix) -> Submessage<'static> {
        Submessage::InfoDestination(InfoDestination {
            endianness: Endianness::Little,
            guid_prefix,
        })
    }

    #[test]
    fn initial_state_comes_from_the_header_and_the_local_participant() {
        let receiver = receiver();
        assert_eq!(receiver.source_guid_prefix, SENDER);
        assert_eq!(receiver.source_vendor_id, VendorId([0x01, 0x0f]));
        assert_eq!(receiver.dest_guid_prefix, LOCAL);
        assert_eq!(receiver.timestamp, None);
        assert!(receiver.is_for_local_participant());
    }

    #[test]
    fn info_dst_changes_the_destination_and_unknown_restores_it() {
        let mut receiver = receiver();
        receiver.apply(&info_dst(OTHER));
        assert_eq!(receiver.dest_guid_prefix, OTHER);
        assert!(!receiver.is_for_local_participant());
        receiver.apply(&info_dst(GuidPrefix::UNKNOWN));
        assert!(receiver.is_for_local_participant());
    }

    #[test]
    fn info_ts_sets_and_clears_the_timestamp() {
        let mut receiver = receiver();
        let time = Time {
            seconds: 5,
            fraction: 0,
        };
        receiver.apply(&Submessage::InfoTimestamp(InfoTimestamp {
            endianness: Endianness::Little,
            timestamp: Some(time),
        }));
        assert_eq!(receiver.timestamp, Some(time));
        receiver.apply(&Submessage::InfoTimestamp(InfoTimestamp {
            endianness: Endianness::Little,
            timestamp: None,
        }));
        assert_eq!(receiver.timestamp, None);
    }

    #[test]
    fn info_src_replaces_the_source_and_drops_the_timestamp() {
        let mut receiver = receiver();
        receiver.timestamp = Some(Time::ZERO);
        receiver.apply(&Submessage::InfoSource(InfoSource {
            endianness: Endianness::Little,
            protocol_version: ProtocolVersion::V2_5,
            vendor_id: VendorId([0x01, 0x10]),
            guid_prefix: OTHER,
        }));
        assert_eq!(receiver.source_guid_prefix, OTHER);
        assert_eq!(receiver.source_version, ProtocolVersion::V2_5);
        assert_eq!(receiver.source_vendor_id, VendorId([0x01, 0x10]));
        assert_eq!(receiver.timestamp, None);
    }

    #[test]
    fn guids_combine_the_current_prefixes_with_entity_ids() {
        let mut receiver = receiver();
        receiver.apply(&info_dst(OTHER));
        let writer = EntityId([0, 0, 1, 2]);
        let reader = EntityId([0, 0, 1, 7]);
        assert_eq!(receiver.source_guid(writer).prefix, SENDER);
        assert_eq!(receiver.source_guid(writer).entity_id, writer);
        assert_eq!(receiver.dest_guid(reader).prefix, OTHER);
    }
}
