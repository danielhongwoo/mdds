# 조사 노트: 두 벤더가 받은 RTPS 메시지를 해석하는 방법

[roadmap](../roadmap.md) | 쓰는 chapter: 7 (메시지 계층), 9 (SPDP), 12 (상호운용 점검)

- 조사일: 2026-11-17. 고정 커밋의 소스를 직접 읽었다 (실행하지 않음). 실제 동작을 돌려 본 것이 아니라 코드를 읽고 쓴 것이므로, 표의 "동작"은 코드에서 따라간 경로다.
- 확인하지 못한 것은 "확인하지 못함"으로, 읽지 않고 이어 붙인 것은 `[추정]`으로 표시했다.
- Cyclone DDS 11.0.1 `f2aaccb4873c4bc33d59ee45c8568a4653900f78` (`git describe`: `11.0.1-121-gf2aaccb4`), Fast DDS `v3.6.1` (`4e81e8b71bcd6e7c5213c000503cba8e49d6022a`). 줄 번호는 그 커밋 기준이다. 고정한 값의 출처는 `docker/cyclone/Dockerfile`의 `CYCLONE_COMMIT`, `docker/fastdds/Dockerfile`의 `FASTDDS_TAG` / `FASTDDS_COMMIT`.
- Cyclone DDS 소스는 EPL-2.0이므로 코드를 옮기지 않고 동작과 위치만 적었다.

## 다시 가져오는 법

```
# Cyclone DDS (blob 없이 받고 고정 커밋을 checkout)
git clone --filter=blob:none --no-checkout https://github.com/eclipse-cyclonedds/cyclonedds.git cy
git -C cy checkout f2aaccb4873c4bc33d59ee45c8568a4653900f78
# Fast DDS
git clone --depth 1 -b v3.6.1 https://github.com/eProsima/Fast-DDS.git fd
git -C fd rev-parse HEAD   # 4e81e8b71bcd6e7c5213c000503cba8e49d6022a
```

이 조사에서 읽은 파일 (경로는 각 저장소 루트 기준):

| 벤더 | 파일 |
|---|---|
| Cyclone DDS | `src/core/ddsi/src/ddsi_receive.c`, `ddsi_plist.c`, `ddsi_serdata_plist.c`, `ddsi_xmsg.c`, `ddsi__protocol.h`, `ddsi__vendor.h`, `ddsi__cfgelems.h`, `ddsi_config.c`, `include/dds/ddsi/ddsi_protocol_version.h`, `src/core/ddsc/src/dds_serdata_default.c` |
| Fast DDS | `src/cpp/rtps/messages/MessageReceiver.cpp`, `CDRMessage.cpp`, `RTPSMessageCreator.cpp`, `RTPSMessageGroup_t.hpp`, `submessages/DataMsg.hpp`, `src/cpp/fastdds/core/policy/ParameterList.hpp` / `.cpp`, `src/cpp/rtps/builtin/data/ParticipantProxyData.cpp` / `WriterProxyData.cpp` / `ReaderProxyData.cpp`, `include/fastdds/rtps/common/Types.hpp`, `VendorId_t.hpp`, `CDRMessage_t.hpp`, `include/fastdds/dds/core/policy/ParameterTypes.hpp`, `CMakeLists.txt`, `src/cpp/source.cmake` |

## 비교 표

"rest dropped"는 그 submessage 뒤의 submessage를 처리하지 않고 메시지 처리를 끝낸다는 뜻이다. 이미 처리한 앞쪽 submessage의 효과는 되돌리지 않는다 (두 벤더 모두 메시지 단위 원자성이 없다).

| | Cyclone DDS | Fast DDS |
|---|---|---|
| a. 헤더 검사 | 길이가 헤더 크기 (20 byte) 미만이거나 "RTPS" magic이 다르면 조용히 버린다 (로그 없음). major != 2 이거나 minor < 1 이면 버린다 (trace 로그, 엄격 모드에서만 malformed 경고). vendor id는 검사하지 않고 저장만 한다 | 20 byte 미만이면 WARNING 로그 후 버린다. magic이 다르면 INFO 로그 후 버린다. major != 2 이면 WARNING 후 버린다. minor는 검사하지 않는다. vendor id는 검사하지 않고 저장만 한다 |
| b. 모르는 submessage id | 0x80 이상은 vendor id와 무관하게 trace 로그만 남기고 길이만큼 건너뛴다. 0x7f 이하의 모르는 id도 건너뛴다. 단, 보낸 쪽 version이 2.1 미만일 때만 malformed인데, 헤더 검사가 이미 2.1 미만을 거르므로 사실상 없다 | 모든 id에 대해 `default: break`로 로그 없이 건너뛴다. vendor id를 보지 않는다 |
| c. octetsToNextHeader == 0 | PAD와 INFO_TS는 헤더 4 byte만 (본문 0). 그 밖의 id는 메시지 끝까지를 본문으로 본다 | PAD와 INFO_TS는 본문 0. 그 밖의 id는 마지막 submessage로 보고 메시지 끝까지를 본문으로 본다 (이후 loop 종료) |
| d. 잘못된 known submessage | validator가 MALFORMED를 내면 rest dropped + 메시지 전체 malformed 경고. NOT_UNDERSTOOD (reader/writer entity id의 kind가 규격 밖)이면 그 submessage만 건너뛰고 계속한다 | handler가 false를 반환하면 무조건 rest dropped (WARNING 또는 INFO). 반환값이 false인 경우에는 규격상 정상인 것도 있다 (아래 상세). 대부분의 handler는 submessage 본문 길이를 검사하지 않는다 |
| e. INFO_DST | 수신자 상태의 `dst_guid_prefix`에 저장하고, 0이 아니면 그 prefix의 participant가 있는지 (삭제된 것 포함) 조회해 `forme`를 정한다. `forme`가 거짓이면 이후 DATA, DATA_FRAG, HEARTBEAT, HEARTBEAT_FRAG, GAP, ACKNACK, NACK_FRAG를 건너뛴다 (메시지는 계속). 0 prefix이면 기본 destination으로 되돌리고 `forme`=참. INFO_DST가 없으면 dst는 수신 소켓에 묶인 participant의 prefix (many-sockets 모드) 또는 0이고 `forme`=참 | `dest_guid_prefix_`에 저장한다. 0 (UNKNOWN) prefix는 무시하고 이전 값을 유지한다. DATA, DATA_FRAG, GAP, ACKNACK, NACK_FRAG, HEARTBEAT, HEARTBEAT_FRAG는 `dest_guid_prefix_`가 자기 participant의 prefix와 다르면 INFO 로그 후 건너뛴다 (메시지는 계속). INFO_DST가 없으면 메시지 시작 때 자기 participant prefix로 둔다 |
| f. INFO_TS / INFO_SRC | INFO_TS: 지역 변수 timestamp를 바꾼다 (invalidate 플래그이면 무효). 유효하지 않은 시각이면 MALFORMED. INFO_SRC: 수신자 상태의 source prefix, protocol version, vendor id를 바꾼다 | INFO_TS: `have_timestamp_`, `timestamp_`. INFO_SRC: source version, vendor id, source prefix. 본문 길이가 정확히 20이 아니면 false (rest dropped) |
| g. 정렬 | 모든 submessage는 `octetsToNextHeader`가 4의 배수여야 한다. 아니면 "메시지 끝까지 가는 마지막 submessage"일 때만 허용하고 그 밖에는 MALFORMED. 보낼 때는 payload를 serdata 단계에서 4 byte에 맞춰 0으로 채우고 (options 하위 2비트에 그 수를 적는다) xmsg 단계는 4의 배수를 assert한다 | 길이가 4의 배수가 아니어도 다음 submessage 위치를 4로 올림해서 계산하므로 오류가 아니다. 보낼 때 DATA는 `(4 - pos % 4) & 3` byte의 0을 payload 뒤에 붙이고 그것을 `octetsToNextHeader`에 포함한다 |
| h. DATA | `octetsToInlineQos`를 사용해 inline QoS 위치를 정한다 (4의 배수가 아니면 MALFORMED, 16보다 작은 값을 막는 검사는 못 찾음). D와 K가 모두 1이면 MALFORMED. 쓰지 않는 flag bit와 extraFlags는 검사하지 않는다 | 16보다 크면 초과분을 건너뛴다. 16 미만은 16으로 취급한다 (검사 없음). 4의 배수 검사 없음. D와 K가 모두 1이면 false (rest dropped). 쓰지 않는 flag bit와 extraFlags는 무시한다 |
| i. ParameterList | 아래 "PID 처리 비교" 표 | 아래 "PID 처리 비교" 표 |
| j. 보내는 version / vendor id | 2.5, `01.10`. 기본 설정값 `Compatibility/ProtocolVersion`이 "2.5"이고 vendor id는 `DDSI_VENDORID_ECLIPSE` 상수 | 2.2 (SECURITY 빌드 옵션이 꺼져 있을 때의 기본값. 켜면 2.3), `01.0f`. vendor id는 `c_VendorId_eProsima` 상수 |

### PID 처리 비교 (질문 i)

| 상황 | Cyclone DDS | Fast DDS |
|---|---|---|
| 모르는 PID, 0x4000 없음 | 건너뛴다 (목록의 다음 parameter로) | 건너뛴다 (handler의 `default: break`) |
| 모르는 PID, 0x4000 있음 | plist 전체 거부 (`PP_INCOMPATIBLE` + UNSUPPORTED). inline QoS이면 그 DATA를 버리고 경고를 남기지 않는다. discovery 데이터이면 그 데이터를 버린다 (경고 없음) | 0x4000을 보는 코드가 없다. 모르는 PID와 똑같이 건너뛴다 |
| 다른 벤더의 vendor-specific PID (0x8000) | 보낸 쪽 vendor id로 PID 표를 고른다. 그 vendor 표가 없으면 (eProsima 포함) "모르는 PID"와 같다: 0x4000 없으면 건너뛰고 있으면 거부 | PID 값을 직접 case로 비교한다. 자기 PID (예: 0x8000 `PID_PRODUCT_VERSION`)는 보낸 vendor id가 eProsima가 아니면 무시하고 (INFO 로그), 그 밖에는 `default`로 건너뛴다 |
| length가 4의 배수 아님 | 오류. 그 plist 전체를 버린다 (WARNING) | 오류 아님. 다음 parameter 위치를 4로 올림해서 계산한다 |
| PID_SENTINEL 없음 | 오류. 버린다 (WARNING "sentinel missing") | 오류. `false`를 반환한다. 로그는 못 찾음. 호출한 쪽이 데이터를 버린다 |
| PID_SENTINEL의 length가 0이 아님 | length를 무시하고 목록을 끝낸다 | length를 0으로 취급하고 목록을 끝낸다 |
| 0x3f02 | sentinel로 받아들인다 (`(pid & 0xbfff) == 0x3f02`) | sentinel이 아니다 (0x0001만 sentinel). 모르는 PID로 건너뛰므로 뒤의 바이트를 계속 읽는다 |

## Cyclone DDS 상세

수신 경로는 `ddsi_recv_thread` (3578) -> `do_packet` (3363) -> `handle_rtps_message` (3266) -> `handle_submsg_sequence` (2998) 순이다.

| 질문 | 확인한 것 | 위치 (`ddsi_receive.c`) |
|---|---|---|
| a | `sz < DDSI_RTPS_MESSAGE_HEADER_SIZE` 또는 첫 4 byte가 "RTPS"가 아니면 빈 분기로 버린다 (주석: "discard packets that are really too small or don't have magic cookie"). 그 다음 `version.major != DDSI_RTPS_MAJOR` 또는 (major 같고) `minor < DDSI_RTPS_MINOR_MINIMUM`이면 버린다. 이때 trace 로그는 major가 같고 minor가 작을 때만 남기고, `standards_conformance`가 pedantic 이하일 때만 malformed 경고를 낸다. vendor id는 검사 없이 `rst->vendor`에 저장한다. 상수: MAJOR 2, MINOR_LATEST 5, MINOR_MINIMUM 1 (주석 "implements DDSI 2.5, accepts 2.1 and later") | 3272-3283, 3046-3047, `ddsi_protocol_version.h` 24-28. magic 정의는 `ddsi__protocol.h` 62-68 |
| b | `switch`의 `default`. id <= 0x7f 이면 `rst->protocol_version`이 2.1 미만일 때만 MALFORMED (주석: 0..0x7f의 다른 id는 미래 버전에서 추가될 수 있으므로 정의되지 않은 id는 구현한 버전에서 malformed). id >= 0x80이면 주석 "Ignore vendor-specific messages, including our own ones"와 함께 아무것도 하지 않는다. 둘 다 `submsg += submsg_size`로 길이만큼 넘어간다. PAD, INFO_REPLY, INFO_REPLY_IP4, ADLINK_MSG_LEN, ADLINK_ENTITY_ID, SEC_BODY, SEC_POSTFIX, SRTPS_PREFIX, SRTPS_POSTFIX는 이름만 trace에 남기고 건너뛴다 | 3210-3241, 3244 |
| c | `octetsToNextHeader != 0`이면 `submsg_size = 4 + octetsToNextHeader`. 0이면 PAD 또는 INFO_TS는 4, 그 밖에는 `end - submsg` (메시지 끝까지). `submsg_size > end - submsg`이면 loop를 빠져나가고, 이어서 `submsg != end`이므로 MALFORMED가 된다 | 3064-3102, 3247-3251 |
| d | `validation_result`는 MALFORMED / NOT_UNDERSTOOD / ACCEPT 세 값이다. loop는 MALFORMED일 때만 끝난다 (3057). validator 주석: reader/writer entity id 검사는 마지막에 한다. "NOT_UNDERSTOOD를 내더라도 그 전에 다른 이유로 malformed인 메시지는 전체를 버려야 하기 때문". 길이 부족, 잘못된 sequence number, 잘못된 bitmap 크기 등은 MALFORMED. 메시지 끝에 4 byte 미만의 자투리가 남아도 MALFORMED. MALFORMED이면 `malformed_packet_received`가 WARNING으로 요약 한 줄을 남기고 (전체 dump는 설정에 따라) -1을 반환한다 | 127-131, 133-150, 151-450, 3056-3057, 3247-3263, 2824-2973 |
| e | `rst`는 메시지마다 만들고 `forme = 1`, `dst_guid_prefix`는 `handle_submsg_sequence`의 인자 `dst_prefix`로 채운다. 이 인자는 `ddsi_recv_thread`에서 `do_packet(..., NULL, ...)` (소켓 하나로 받는 모드)이면 NULL이고 (rst는 0으로 초기화되므로 0 prefix), many-sockets 모드이면 그 소켓에 묶인 participant의 `guid_prefix`다. `handle_InfoDST`: prefix를 저장. 0 prefix이면 `dst_prefix` 인자로 되돌리고 `forme = 1`. 아니면 그 prefix + PARTICIPANT entity id의 participant를 `entity_index`에서 찾거나 삭제된 participant 목록에 있으면 `forme = 1`, 없으면 0. 각 handler가 시작 근처에서 `!rst->forme`를 보고 "not-for-me"를 trace에 남기고 return 1 (정상 처리로 치고 건너뜀) | 3029-3053, 1725-1744, `forme` 검사: ACKNACK 800, HEARTBEAT 1269, HEARTBEAT_FRAG 1457, NACK_FRAG 1613, GAP 1900, DATA 2632, DATA_FRAG 2702. `do_packet` 호출 3594, 3670-3672 |
| f | INFO_TS: `validate_InfoTS`는 invalidate 플래그가 있으면 길이 검사 없이 ACCEPT, 아니면 길이 부족 또는 유효하지 않은 시각 (2.3 이상은 `ddsi_is_valid_timestamp`, 그 미만은 2.2 형식)이면 MALFORMED. `handle_InfoTS`는 지역 `timestamp`를 바꾼다. 이 값은 다음 INFO_TS까지 유지된다 (DATA를 처리해도 지우지 않음). INFO_SRC: `handle_InfoSRC`가 `src_guid_prefix`, `protocol_version`, `vendor`를 바꾼다. 이후의 plist 해석과 vendor별 호환 처리가 이 값을 쓴다. INFO_SRC가 `dst_guid_prefix`나 timestamp를 되돌리는 코드는 못 찾음 | 239-263, 1756-1775, 3125-3139, 1746-1754 |
| g | 3066-3090의 주석: DDSI 2.5 9.4.1은 각 submessage를 메시지 시작 기준 32-bit 경계에 두라고 한다. `octetsToNextHeader % 4 == 0`이거나 `submsg_size == end - submsg` (마지막 submessage)가 아니면 "Following the tradition in Cyclone, we'll consider it malformed". 보낼 때: `dds_serdata_default.c`의 `ostream_add_to_serdata_default`가 4 byte 정렬까지 0으로 채우고 그 수를 `hdr.options`에 적는다. `ddsi_xmsg_submsg_setnext`와 `ddsi_xpack_addmsg`는 `msg->sz % 4`와 payload iov 길이 % 4를 assert만 한다 (padding을 더하지 않고 이미 정렬된 것을 전제) | 3064-3090, `dds_serdata_default.c` 632-643, `ddsi_xmsg.c` 481-490, 1481-1486 |
| h | `validate_Data`: 본문이 고정 필드 크기보다 작으면 MALFORMED. D=1 && K=1이면 MALFORMED (주석: "invalid in this version of the protocol"). `octetsToInlineQos % 4 != 0`이면 MALFORMED (주석: "Not quite clear whether this is actually required"). inline QoS는 `octetsToInlineQos` 필드 끝에서 그 값만큼 뒤에서 시작한다. 이 값이 16보다 작으면 막는 검사는 못 찾음. 필드 위치와 4 byte 헤더가 본문 안에 들어오는지만 검사한다. flag는 INLINE_QOS (Q), DATA (D), KEY (K)만 보고 나머지 bit, `extraFlags`는 읽지도 검사하지도 않는다. payload는 inline QoS 끝부터 submessage 끝까지 전부 (padding 포함)다. inline QoS는 `ddsi_plist_quickscan`으로 먼저 훑는다 | 355-450 (K+D 364-366, 4의 배수 373-376, 위치 390-404, payload 424-441). `validate_DataFrag`는 452-, 같은 규칙 |
| i | 아래 "ParameterList" 소절 | |
| j | 보낼 때 메시지 헤더는 `ddsi_xpack_new`에서 한 번 채운다: magic "RTPS", `version = gv->config.protocol_version`, `vendorid = DDSI_VENDORID_ECLIPSE`. 설정 항목 `Compatibility/ProtocolVersion`의 기본값은 문자열 "2.5"이고 허용값은 "2.1"과 "2.5" 둘이다. vendor id는 `DDSI_VENDORID(ECLIPSE)` = `{0x01, DDSI_VENDORID_MINOR_ECLIPSE (0x10)}`. INFO_SRC도 같은 값을 쓴다 (`ddsi_xmsg_allocnew`) | `ddsi_xmsg.c` 1090-1099, 250-275, `ddsi__cfgelems.h` 1110-1112, `ddsi_config.c` 1125-1140, `ddsi__vendor.h` 20-45 |

### ParameterList (Cyclone DDS)

- 두 함수가 있다. `ddsi_plist_init_frommsg` (전체 해석. discovery 데이터와, DATA를 처리 단계에서 해석할 때의 inline QoS가 쓴다)와 `ddsi_plist_quickscan` (수신 시점에 DATA의 inline QoS를 훑어 STATUSINFO, KEYHASH만 뽑고 끝 위치를 찾는다). quickscan은 "대부분의 오류를 못 잡는다"고 주석에 있고, 모르는 PID는 `complex_qos = 1`로 표시해 나중에 전체 해석으로 넘긴다.
- 반복 구조: 4 byte 헤더 (pid, length)를 읽고 `pid == SENTINEL (1)` 또는 `(pid & 0xbfff) == 0x3f02`이면 length를 보지 않고 끝낸다. 아니면 length가 남은 버퍼를 넘으면 오류, `length % 4 != 0`이면 오류 (주석 "DDSI 9.4.2.11"). 버퍼 끝까지 sentinel을 못 만나면 "sentinel missing" 오류.
- 오류이면 `ddsi_plist_fini` 후 BAD_PARAMETER를 반환하고 WARNING을 남긴다. 한 parameter의 해석 실패도 plist 전체 실패다.
- PID 표 선택 (`init_one_parameter`): 0x8000 bit가 없으면 OMG 표. 있으면 보낸 쪽 vendor id (major 1, minor가 표 범위 안, 해당 minor의 표가 있음)로 vendor 표 (Eclipse 또는 ADLink 계열)를 고른다. 표가 없거나 그 표에 PID가 없으면 `return_unrecognized_pid`로 간다.
- `return_unrecognized_pid`: PID에 0x4000 bit가 없으면 0 (건너뜀). 있으면 `PP_INCOMPATIBLE`을 표시하고 UNSUPPORTED를 반환해 plist 전체를 버린다. 0x4000 bit가 있는 PID가 표에 있는 값과 정확히 같지 않으면 (`pid != entry->pid`) 같은 경로로 간다. 즉 `DOMAIN_TAG` (0x4014)처럼 표에 flag가 포함된 PID만 그 값 그대로 받고, 표에 flag 없이 있는 PID를 flag를 켜서 보내면 "모르는 PID + must-understand"로 취급되어 plist가 버려진다. 이 마지막 동작은 코드에서 따라간 것이고 실행해 보지는 않았다.
- UNSUPPORTED는 경고를 남기지 않는다 (inline QoS 해석 쪽과 `serdata_plist` 쪽 모두 "UNSUPPORTED가 아닐 때만 경고"). 그래서 must-understand를 모르는 PID로 받은 DATA는 조용히 버려진다.
- `ddsi_plist_init_frommsg`의 구간: encoding 선택과 반복은 3310-3445, `init_one_parameter`는 3073-3131, `return_unrecognized_pid`는 3062-3071, `quickscan`은 3494-3594 (모두 `ddsi_plist.c`). 경고 처리: `ddsi_receive.c` 2250-2256, `ddsi_serdata_plist.c` 207-211. PID flag 정의: `ddsi__protocol.h` 232-236.
- 코드가 parameter 안쪽 값의 검증 (길이가 작은 값, 문자열 NUL 등)을 하는 방식은 이 조사에서 읽지 않았다 (확인하지 못함).

## Fast DDS 상세

수신 경로는 `MessageReceiver::processCDRMsg` (345-598)다. 앞부분은 header 검사, 중간은 submessage loop, 뒤는 `participant_->assert_remote_participant_liveliness`.

| 질문 | 확인한 것 | 위치 (`MessageReceiver.cpp`) |
|---|---|---|
| a | `msg->length < RTPSMESSAGE_HEADER_SIZE (20)`이면 WARNING 후 return. `checkRTPSHeader`: 첫 4 byte가 "RTPS"가 아니면 INFO 로그 후 false. 그 다음 byte가 `c_ProtocolVersion.m_major`와 같으면 major, minor를 저장하고 다르면 WARNING "Major RTPS Version not supported" 후 false. minor는 검사하지 않는다. vendor id 2 byte와 guid prefix 12 byte를 저장만 한다. false이면 메시지 전체를 버린다 | 350-354, 600-636, `CDRMessage_t.hpp` 37 |
| b | `switch`의 `default: break;` (583-584). 로그 없음. id별 본문 길이는 `readSubmessageHeader`에서 이미 정해지고, loop 끝에서 `next_msg_pos`로 넘어간다. INFO_REPLY와 INFO_REPLY_IP4도 아무것도 하지 않는다. PAD는 WARNING "PAD messages not yet implemented, ignoring" 후 건너뛴다. vendor id는 이 판단에 쓰이지 않는다 | 455-585, 559-561, 579-584, 592 |
| c | `readSubmessageHeader`: `pos + length > msg->length`이면 WARNING "SubMsg of invalid length" 후 false (loop 종료). `length == 0`이고 id가 INFO_TS도 PAD도 아니면 `submessageLength = msg->length - msg->pos`, `is_last = true`. 그 밖에는 `submessageLength = length`. loop는 `!valid || is_last`에서 끝난다 | 638-678, 587-590 |
| d | 각 `proc_Submsg_*`가 false를 반환하면 loop를 `break`한다 (rest dropped). false를 반환하는 경우: DATA는 본문이 `RTPSMESSAGE_DATA_MIN_LENGTH (24)` 미만, D와 K 동시, sequence number <= 0, inline QoS 해석 실패, payload 길이 이상, 그리고 **받을 reader가 없을 때** (`willAReaderAcceptMsgDirectedTo`가 false면 WARNING 후 false). ACKNACK은 ackcount를 못 읽거나 받을 writer가 없을 때 (`Acknack msg to UNKNOWN writer`, INFO 로그). GAP은 `gapStart <= 0`. HEARTBEAT는 `firstSN <= 0` 또는 `lastSN < firstSN - 1`. INFO_SRC는 본문 길이가 20이 아닐 때. 즉 규격상 정상인 submessage (알 수 없는 reader를 향한 DATA 등)가 뒤 submessage를 막을 수 있다. 반대로 HEARTBEAT, GAP, INFO_TS, INFO_DST는 `submessageLength`를 검사하지 않고, 읽기는 submessage 끝이 아니라 메시지 끝 (`CDRMessage::check_available_data`)까지만 막는다 | 744-912 (DATA), 753-757, 763-767, 792-795, 814-818, 1142-1199 (ACKNACK), 1201-1247 (GAP), 1073-1140 (HEARTBEAT), 1306-1335 (INFO_SRC). `CDRMessage.cpp` 90-96 |
| e | `reset()`이 `dest_guid_prefix_`를 UNKNOWN으로 두고, 직후 `processCDRMsg`가 자기 participant prefix로 채운다. `proc_Submsg_InfoDST`는 읽은 prefix가 UNKNOWN (모두 0)이 아니면 `dest_guid_prefix_`를 바꾸고, UNKNOWN이면 이전 값을 유지한다. DATA, DATA_FRAG, GAP, ACKNACK, NACK_FRAG, HEARTBEAT, HEARTBEAT_FRAG는 `dest_guid_prefix_ != participantGuidPrefix`이면 INFO 로그만 남기고 건너뛴다 (valid는 참이라 loop는 계속). INFO_TS, INFO_SRC, INFO_DST, PAD는 destination과 무관하게 처리한다. HEARTBEAT와 GAP은 reader GUID의 prefix로, ACKNACK은 writer GUID의 prefix로 `dest_guid_prefix_`를 쓴다 | 335-343, 373-375, 457-558, 1279-1304, 1095, 1167, 1221 |
| f | INFO_TS: flag bit 1 (invalidate)가 꺼져 있으면 `have_timestamp_ = true`로 하고 8 byte를 `timestamp_`에 읽는다 (읽기 성공 여부는 보지 않는다). 켜져 있으면 `have_timestamp_ = false`. DATA는 `have_timestamp_`이면 `ch.sourceTimestamp`에 넣는다. 메시지 시작 (`checkRTPSHeader`)에서도 `have_timestamp_ = false`. INFO_SRC: 20 byte일 때 앞 4 byte (unused)를 건너뛰고 version, vendor id, guid prefix를 읽어 `source_*`를 바꾼다. 이어서 loop가 `ignore_submessages`를 다시 계산한다. dest와 timestamp는 건드리지 않는다 | 1249-1277, 889-892, 634, 1306-1335, 566-572 |
| g | 다음 submessage 위치는 `pos + ((submessageLength + 3) & ~3)` (4로 올림). 그래서 길이가 4의 배수가 아니어도 오류가 아니고, 건너뛰는 위치만 올림된다. 단 `pos + length > msg->length`는 올림 전 길이로 검사한다. 보낼 때 (`DataMsg.hpp`): DATA의 끝에서 `align = (4 - pos % 4) & 3`만큼 0 byte를 더한다 (복사 모드는 바로 쓰고, 아니면 `pending_padding`으로 별도 buffer를 보낸다). 그리고 padding을 포함한 `msg->pos - position_size_count_size`를 submessage 길이로 쓴다. payload 자체 (Fast-CDR이 쓴 부분)에는 padding을 넣지 않는다 | 447, 657-663, `DataMsg.hpp` 338-362, `RTPSMessageGroup.cpp` 143-151 |
| h | `octetsToInlineQos`를 읽고 (주석: "it should be 16 in this implementation"), 16 (`RTPSMESSAGE_OCTETSTOINLINEQOS_DATASUBMSG`)보다 크면 초과분을 건너뛴다 ("Jump ahead if more parameters are before inlineQos"). 이때 건너뛴 결과가 메시지 길이를 넘으면 false. 16 미만이면 16으로 취급한다 (검사 없음). 4의 배수 검사 없음. `extraFlags` 2 byte는 읽지 않고 건너뛴다 ("Extra flags don't matter now"). flag는 bit 0-3 (E, Q, D, K)만 본다. D와 K가 모두 켜져 있으면 WARNING 후 false. payload 길이는 `submessageLength - (4 + octetsToInlineQos + inlineQosSize)` | 744-886 (flag 759-767, extraFlags 779-780, 건너뛰기 823-833, payload 851-886), `CDRMessage_t.hpp` 39-44 |
| i | 아래 "ParameterList" 소절 | |
| j | 보내는 헤더: `RTPSMessageCreator::addHeader(msg, guidPrefix)`가 `c_ProtocolVersion`과 `c_VendorId_eProsima`를 쓴다. 메시지 buffer를 처음 만들 때 `RTPSMessageGroup_t::init`이 호출한다. `ProtocolVersion_t`의 기본 생성자는 `HAVE_SECURITY`가 참이면 2.3 ("As imposed by DDSSEC11-93"), 아니면 2.2다. `HAVE_SECURITY`는 CMake 옵션 `SECURITY` (기본 OFF)로 정해진다. 우리 Dockerfile은 이 옵션을 켜지 않으므로 2.2다. `c_VendorId_eProsima = {0x01, 0x0F}` | `RTPSMessageCreator.cpp` 32-60, `RTPSMessageGroup_t.hpp` 100-105, `Types.hpp` 101-119, 161, `CMakeLists.txt` 261, `source.cmake` 299-306, `VendorId_t.hpp` 35 |

### ParameterList (Fast DDS)

- 공통 반복은 `ParameterList::readParameterListfromCDRMsg` (템플릿, `ParameterList.hpp` 73-150). encapsulation을 읽어야 하는 호출 (discovery 데이터)에서는 두 번째 byte가 `PL_CDR_BE` / `PL_CDR_LE`가 아니면 false.
- 매 반복: pid와 length를 읽는다 (읽기 실패면 `valid=false`). `pid == PID_SENTINEL (0x0001)`이면 length를 0으로 바꾸고 끝낸다 (주석: "PID_SENTINEL is always considered of length 0"). 다음 위치는 `4 + length`를 4로 올림해서 계산한다 (`qos_size`). `!valid` 또는 `pos + plength > msg.length`이면 false. 아니면 parameter 하나를 담은 작은 buffer로 handler를 부르고, handler가 false이면 false.
- 따라서 버퍼 끝까지 sentinel이 없으면 마지막 반복의 pid 읽기가 실패해서 false를 반환한다. 별도의 "sentinel missing" 로그는 못 찾았다. 호출한 쪽에서 DATA 또는 discovery 데이터를 버린다 (구체적인 후처리는 호출자마다 다르고 이 조사에서 끝까지 따라가지 않았다. 확인하지 못함).
- handler는 PID 값을 `switch`의 case로 정확히 비교한다. inline QoS handler는 KEY_HASH, RELATED_SAMPLE_IDENTITY (2종), RPC_MORE_REPLIES, ORIGINAL_WRITER_INFO, STATUS_INFO만 처리하고 `default: break` (`ParameterList.cpp` 42-165, 157-158). discovery handler (`ParticipantProxyData.cpp`, `WriterProxyData.cpp`, `ReaderProxyData.cpp`)도 마지막에 `default: break`로 모르는 PID를 건너뛴다 (예: `ParticipantProxyData.cpp` 934-937). `0x4000` (must-understand) 또는 0x3f02를 다루는 코드는 `src/cpp`와 `include/fastdds`에서 찾지 못했다 (`PID_DOMAIN_TAG = 0x4014`는 값 그대로 하나의 PID로만 있다).
- 다른 vendor가 보낸 자기 vendor-specific PID: eProsima가 만든 0x8000 계열 PID는 보낸 쪽 vendor id가 eProsima가 아니면 INFO 로그를 남기고 무시하는 case가 많다 (`ParticipantProxyData.cpp` 556-565, `WriterProxyData.cpp` 978-990 등). 그 밖의 vendor-specific PID는 case가 없으므로 건너뛰어진다.
- PID 안쪽 해석이 실패하면 (`read_from_cdr_message`가 false) handler가 false를 반환하고 목록 전체가 실패한다. 예: PARTICIPANT의 `PID_PROTOCOL_VERSION`은 major가 자기 major보다 작으면 false (`ParticipantProxyData.cpp` 535-538).
- 키 해시만 필요한 `readInstanceHandleFromCDRMsg`와 `read_guid_from_cdr_msg` (`ParameterList.cpp` 167-272)는 별도 반복이고 `PID_SENTINEL`만 끝으로 본다. 같은 4 올림 규칙으로 건너뛰고 끝을 넘으면 메시지 끝으로 자른다.

## OMG vendor id 목록

- 가져온 날짜: 2026-11-17.
- `https://www.omg.org/dds-rtps-vendor-and-product-ids/`는 404를 반환했다.
- `https://portals.omg.org/dds/dds-rtps-vendor-and-product-ids/` (RTPS 2.5가 인용한 주소)는 200이고 `https://www.dds-foundation.org/dds-rtps-vendor-and-product-ids/`로 이동해서 표를 줬다 (페이지 제목 "DDS RTPS Vendor and Product IDs", 열: RTPS Vendor ID, DDS / RTPS Product Name, Company).

| RTPS Vendor ID | DDS / RTPS Product Name | Company |
|---|---|---|
| `{0x01, 0x0F}` | FastRTPS, FastDDS | eProsima |
| `{0x01, 0x10}` | Eclipse Cyclone DDS | Eclipse Foundation |

참고로 같은 표의 이웃 항목: `{0x01, 0x15}` Safe DDS (eProsima), `{0x01, 0x01}` RTI Connext DDS, `{0x01, 0x03}` OpenDDS, `{0x01, 0x12}` RustDDS (Atostek). 표는 `{0x01, 0x1E}` Reserved까지였다. 이 값들은 두 벤더 소스의 상수와 같다: Cyclone `DDSI_VENDORID_MINOR_ECLIPSE 0x10`, `DDSI_VENDORID_MINOR_EPROSIMA 0x0f` (`ddsi__vendor.h` 35-36), Fast DDS `c_VendorId_eProsima = {0x01, 0x0F}`.

## 규격 설명과 다른 점 (chapter7 본문용)

규격 설명 세 가지 (모르는 submessage id는 길이로 건너뛴다, 모르는 PID는 must-understand bit가 없으면 건너뛴다, 잘못된 known submessage는 뒤를 무효로 한다)에 대해 소스에서 본 것:

1. 모르는 submessage id: 두 벤더 모두 길이로 건너뛰므로 일치한다. 차이는 Cyclone이 `octetsToNextHeader`가 4의 배수가 아니고 마지막도 아니면 (모르는 id 포함) 메시지를 malformed로 본다는 것이다. Fast DDS는 올림해서 넘어간다. 또 Cyclone은 0x7f 이하의 모르는 id를 "보낸 쪽 version이 2.1 미만일 때만" 오류로 본다.
2. 모르는 PID: Cyclone은 설명과 일치한다 (must-understand이면 plist를 버린다). 다만 (a) 표에 있는 PID를 flag를 켜서 보내도 버리고, (b) 길이가 4의 배수가 아닌 parameter를 오류로 보며, (c) 모르는 PID와 must-understand를 경고 없이 버린다. Fast DDS는 must-understand bit를 전혀 보지 않으므로 설명과 다르다. 모르는 PID는 flag와 관계없이 모두 건너뛴다.
3. 잘못된 submessage가 뒤를 무효로 하는가: Cyclone은 MALFORMED일 때만 무효로 하고 NOT_UNDERSTOOD (entity id kind가 규격 밖)는 그 submessage만 건너뛴다. Fast DDS는 handler가 false를 낼 때마다 뒤를 버리는데 false에는 규격상 정상인 경우 (받을 reader나 writer가 없음)가 섞여 있어, 규격보다 더 넓게 버린다. 반대로 길이를 검사하지 않는 submessage (HEARTBEAT, GAP 등)는 짧아도 잘못된 것으로 걸러지지 않는다. 두 벤더 모두 이미 처리한 앞의 submessage를 되돌리지는 않는다.

## 확인하지 못한 것

- Cyclone `octetsToInlineQos`가 16보다 작을 때 막는 검사: `validate_Data`에서 찾지 못했다. 규격이 이를 금지하는지는 별도로 확인하지 않았다.
- Fast DDS가 PID_SENTINEL 없이 끝난 parameter list를 받았을 때 호출한 쪽 (SPDP 수신, EDP 수신, inline QoS)이 정확히 무엇을 하는지, 로그를 남기는지: 반복 함수가 false를 반환하는 것까지만 읽었다.
- Cyclone이 parameter 값 안쪽 (예: 너무 짧은 locator, 문자열 NUL)을 어떻게 검증하는지: 이 조사에서 읽지 않았다.
- Cyclone의 `standards_conformance` 기본값 (pedantic / strict / lax): 헤더 버전 불일치의 malformed 경고가 기본으로 나오는지 확인하지 못했다. 기본값 설정 항목을 읽지 않았다.
- 실제 동작은 실행해서 확인하지 않았다 (소스 읽기만). 두 벤더에 일부러 깨뜨린 메시지를 보내 보면 위의 경로를 검증할 수 있다 [추정: chapter7의 fuzz 대상과 캡처 기반 테스트로 가능].
- Fast DDS의 DATA_FRAG, NACK_FRAG, HEARTBEAT_FRAG handler와 보안 submessage 경로 (`HAVE_SECURITY`)는 질문 범위 밖이라 읽지 않았다 (DATA_FRAG는 Cyclone만 `validate_DataFrag`의 개요를 봤다).
- `docs-for-agent/research/vendor-cdr-serialization.md`가 이미 다룬 payload 안쪽 (encapsulation 식별자, options 패딩 bit)은 여기서 다시 검증하지 않았다. 위 표의 padding 설명 (g, Cyclone `dds_serdata_default.c` 632-643)은 그 파일의 해당 줄을 다시 읽어 확인했다.
