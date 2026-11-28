//! 캡처의 SPDP DATA를 정답 데이터로 쓴다 (chapter9 Lab 9-2, 9-3).
//!
//! 입력은 `captures/cyclone-fastdds/`의 참고 캡처다. 프레임 번호는 Wireshark의 번호와 같다.
//! - 두 벤더의 SPDP DATA를 모두 읽는다.
//! - 읽은 값을 mdds가 다시 쓰면, mdds가 해석하는 파라미터마다 벤더의 값 바이트와 같다.
//! - lease-expiry 캡처를 시각과 함께 재생해 lease 규칙에 따라 언제 Cyclone이 지워지는지 본다.

mod common;

use std::net::Ipv4Addr;
use std::time::Duration;

use common::{Datagram, frame, read_capture, read_capture_times};
use mdds_cdr::Endianness;
use mdds_rtps::discovery::{
    BuiltinEndpointSet, ParticipantData, RemovalReason, Spdp, SpdpConfig, SpdpEvent, SpdpSample,
    spdp_default_multicast_locator,
};
use mdds_rtps::duration::DurationT;
use mdds_rtps::{
    Data, EntityId, GuidPrefix, Locator, MDDS_VENDOR_ID, Message, ParameterId, ParameterList,
    PortMapping, Submessage, VendorId,
};

const CAPTURES: [&str; 10] = [
    "best-effort-cyclone-pub",
    "best-effort-fastdds-pub",
    "dispose-on-exit",
    "large-sample",
    "lease-expiry",
    "partition-mismatch",
    "qos-mismatch",
    "reliable-cyclone-pub",
    "reliable-fastdds-pub",
    "xcdr2",
];

/// reliable-cyclone-pub의 두 참가자.
const CYCLONE: GuidPrefix = GuidPrefix([
    0x01, 0x10, 0x04, 0xb1, 0x5a, 0x02, 0x62, 0xc5, 0xe7, 0x7c, 0x01, 0x6f,
]);
const FASTDDS: GuidPrefix = GuidPrefix([
    0x01, 0x0f, 0xa7, 0x85, 0x2b, 0x01, 0x33, 0x2b, 0x00, 0x00, 0x00, 0x00,
]);

/// 데이터그램 안의 SPDP DATA들과 그 메시지를 보낸 참가자.
fn spdp_data(datagram: &Datagram) -> Vec<(GuidPrefix, Data<'_>)> {
    let Ok(message) = Message::decode(&datagram.payload) else {
        return Vec::new();
    };
    let source = message.header.guid_prefix;
    message
        .submessages
        .into_iter()
        .filter_map(|s| match s {
            Submessage::Data(data)
                if data.writer_id == EntityId::SPDP_BUILTIN_PARTICIPANT_ANNOUNCER =>
            {
                Some((source, data))
            }
            _ => None,
        })
        .collect()
}

fn the_spdp_data(datagram: &Datagram) -> Data<'_> {
    let mut all = spdp_data(datagram);
    assert_eq!(all.len(), 1, "프레임 {}", datagram.frame);
    all.remove(0).1
}

fn udpv4(a: [u8; 4], port: u32) -> Locator {
    Locator::udpv4(Ipv4Addr::from(a), port)
}

/// 페이로드의 파라미터를 (id, 값) 목록으로. mdds가 해석하는 id만 남긴다.
fn understood(payload: &[u8]) -> Vec<(ParameterId, Vec<u8>)> {
    let (list, _) = ParameterList::from_payload(payload).unwrap();
    list.parameters
        .iter()
        .filter(|p| ParticipantData::understands(p.id))
        .map(|p| (p.id, p.value.to_vec()))
        .collect()
}

/// 순서를 무시하고 비교하기 위해 id 순으로 (같은 id 안에서는 나온 순서를 지킨다).
fn sorted(mut values: Vec<(ParameterId, Vec<u8>)>) -> Vec<(ParameterId, Vec<u8>)> {
    values.sort_by_key(|(id, _)| id.0);
    values
}

#[test]
fn every_spdp_data_in_every_capture_is_understood() {
    let mut alive = 0;
    let mut leaving = 0;
    for name in CAPTURES {
        for datagram in read_capture(name) {
            for (source, data) in spdp_data(&datagram) {
                let sample = SpdpSample::from_data(&data)
                    .unwrap_or_else(|e| panic!("{name} 프레임 {}: {e:?}", datagram.frame));
                let key = match sample {
                    SpdpSample::Alive(participant) => {
                        alive += 1;
                        participant.guid_prefix
                    }
                    SpdpSample::NotAlive(guid_prefix) => {
                        leaving += 1;
                        guid_prefix
                    }
                };
                // 참가자는 자기 정보만 공지한다.
                assert_eq!(key, source, "{name} 프레임 {}", datagram.frame);
            }
        }
    }
    // 10개 캡처의 합. 전체는 tshark 필터 `rtps.sm.wrEntityId == 0x000100c2`, 떠남은 여기에
    // `&& rtps.param.id == 0x0071` (PID_STATUS_INFO)을 더해 센 프레임 수다 (SPDP DATA는 프레임마다
    // 하나).
    assert_eq!((alive, leaving), (374, 34));
}

#[test]
fn reencoding_reproduces_every_understood_parameter_byte_for_byte() {
    for name in CAPTURES {
        for datagram in read_capture(name) {
            for (_, data) in spdp_data(&datagram) {
                let Ok(SpdpSample::Alive(participant)) = SpdpSample::from_data(&data) else {
                    continue;
                };
                let payload = data.payload.unwrap().bytes();
                let ours = participant.to_payload(Endianness::Little).unwrap();
                assert_eq!(
                    sorted(understood(&ours)),
                    sorted(understood(payload)),
                    "{name} 프레임 {}",
                    datagram.frame
                );
            }
        }
    }
}

#[test]
fn cyclone_announcement_frame_17() {
    let capture = read_capture("reliable-cyclone-pub");
    let data = the_spdp_data(frame(&capture, 17));
    let SpdpSample::Alive(p) = SpdpSample::from_data(&data).unwrap() else {
        panic!("frame 17");
    };
    assert_eq!(p.guid_prefix, CYCLONE);
    assert_eq!(p.vendor_id, VendorId([0x01, 0x10]));
    assert_eq!((p.protocol_version.major, p.protocol_version.minor), (2, 5));
    assert_eq!(p.domain_id, Some(0));
    assert_eq!(p.lease_duration, DurationT::from_secs(10));
    assert_eq!(
        p.available_builtin_endpoints,
        BuiltinEndpointSet(0x0000_fc3f)
    );
    assert_eq!(
        p.metatraffic_unicast_locators,
        [udpv4([172, 28, 0, 10], 44686)]
    );
    assert_eq!(
        p.metatraffic_multicast_locators,
        [udpv4([239, 255, 0, 1], 7400)]
    );
    assert_eq!(p.default_unicast_locators, [udpv4([172, 28, 0, 10], 44686)]);
    assert_eq!(
        p.default_multicast_locators,
        [udpv4([239, 255, 0, 1], 7401)]
    );
}

#[test]
fn fastdds_announcement_frame_18() {
    let capture = read_capture("reliable-cyclone-pub");
    let data = the_spdp_data(frame(&capture, 18));
    let SpdpSample::Alive(p) = SpdpSample::from_data(&data).unwrap() else {
        panic!("frame 18");
    };
    assert_eq!(p.guid_prefix, FASTDDS);
    assert_eq!(p.vendor_id, VendorId([0x01, 0x0f]));
    assert_eq!((p.protocol_version.major, p.protocol_version.minor), (2, 2));
    assert_eq!(p.lease_duration, DurationT::from_secs(20));
    assert_eq!(
        p.available_builtin_endpoints,
        BuiltinEndpointSet(0x0000_0c3f)
    );
    assert_eq!(
        p.metatraffic_unicast_locators,
        [udpv4([172, 28, 0, 11], 7410)]
    );
    // 멀티캐스트 로케이터는 알리지 않는다.
    assert!(p.metatraffic_multicast_locators.is_empty());
    // 첫째는 kind 0x13 (Fast DDS의 공유 메모리 전송), 둘째가 UDPv4다.
    assert_eq!(p.default_unicast_locators.len(), 2);
    assert_eq!(p.default_unicast_locators[0].kind, 0x13);
    assert_eq!(p.default_unicast_locators[1], udpv4([172, 28, 0, 11], 7411));
}

#[test]
fn both_shapes_of_leaving_name_the_participant() {
    let capture = read_capture("reliable-cyclone-pub");
    // Cyclone: K 플래그, 페이로드에 PID_PARTICIPANT_GUID 하나.
    for n in [255, 256] {
        let data = the_spdp_data(frame(&capture, n));
        assert!(data.payload.is_some(), "프레임 {n}");
        assert_eq!(
            SpdpSample::from_data(&data),
            Ok(SpdpSample::NotAlive(CYCLONE))
        );
    }
    // Fast DDS: 페이로드 없음, inlineQos에 PID_KEY_HASH.
    let data = the_spdp_data(frame(&capture, 263));
    assert!(data.payload.is_none());
    assert_eq!(
        SpdpSample::from_data(&data),
        Ok(SpdpSample::NotAlive(FASTDDS))
    );
}

/// lease-expiry 캡처를 세 번째 참가자 (mdds)가 모든 메시지를 받은 것처럼 재생한다.
/// `renew_on_any_message`가 참이면 SPDP가 아닌 메시지도 lease를 새로 고친다.
/// Cyclone이 목록에서 빠진 시각 (캡처 기준)을 돌려준다.
fn replay_lease_expiry(renew_on_any_message: bool) -> Duration {
    let capture = read_capture("lease-expiry");
    let times = read_capture_times("lease-expiry");
    let mut prefix = [0xaa; 12];
    prefix[..2].copy_from_slice(&MDDS_VENDOR_ID.0);
    let local = ParticipantData::new(GuidPrefix(prefix), MDDS_VENDOR_ID);
    let config = SpdpConfig {
        domain_id: 0,
        domain_tag: String::new(),
        resend_period: Duration::from_secs(30),
        announcement_locators: vec![
            spdp_default_multicast_locator(&PortMapping::DEFAULT, 0).unwrap(),
        ],
    };
    let mut spdp = Spdp::new(local, config, Duration::ZERO).unwrap();
    let mut cyclone = None;

    // 메시지 사이와 캡처 끝 뒤에도 시간을 흘려 lease를 검사한다.
    let mut events = Vec::new();
    let advance_to = |spdp: &mut Spdp, until: Duration, events: &mut Vec<_>| {
        while spdp.next_timeout() <= until {
            let at = spdp.next_timeout();
            events.extend(spdp.handle_timeout(at).into_iter().map(|e| (at, e)));
            while spdp.poll_transmit().is_some() {}
        }
    };

    for datagram in &capture {
        let now = times[datagram.frame - 1];
        advance_to(&mut spdp, now, &mut events);
        let Ok(message) = Message::decode(&datagram.payload) else {
            continue;
        };
        let source = message.header.guid_prefix;
        for (_, data) in spdp_data(datagram) {
            if let Ok(Some(SpdpEvent::Discovered(p))) = spdp.handle_data(source, &data, now)
                && p.0[..2] == [0x01, 0x10]
            {
                cyclone = Some(p);
            }
        }
        if renew_on_any_message {
            spdp.renew_lease(&source, now);
        }
    }
    advance_to(&mut spdp, Duration::from_secs(60), &mut events);

    let cyclone = cyclone.expect("Cyclone의 SPDP가 캡처에 있다");
    events
        .into_iter()
        .find_map(|(at, e)| {
            (e == SpdpEvent::Removed {
                guid_prefix: cyclone,
                reason: RemovalReason::LeaseExpired,
            })
            .then_some(at)
        })
        .expect("Cyclone이 lease 만료로 지워진다")
}

#[test]
fn lease_expiry_capture_replayed_with_both_renewal_rules() {
    // 캡처: Cyclone의 마지막 SPDP 11.224263초 (프레임 206, 멀티캐스트. 같은 내용의 유니캐스트
    // 205가 0.2ms 앞), 마지막 메시지 14.260325초 (프레임 270), Cyclone이 알린 lease 10초.
    // Fast DDS는 21.53초 (280)까지 Cyclone에 유니캐스트 SPDP를 보내고 24.53초 (283)부터
    // 보내지 않았다.
    let spdp_only = replay_lease_expiry(false);
    let any_message = replay_lease_expiry(true);
    assert_eq!(spdp_only, Duration::from_micros(21_224_263));
    assert_eq!(any_message, Duration::from_micros(24_260_325));
}
