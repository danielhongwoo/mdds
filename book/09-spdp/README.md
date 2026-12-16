# 9. 참가자 디스커버리 (SPDP)

[목차](../README.md) | 이전: [8 Best-effort 전송과 UDP](../08-best-effort-udp/README.md) | 다음: [10 Reliable 프로토콜](../10-reliable/README.md)

chapter3에서 두 벤더가 처음 만나는 장면을 보았다. 나중에 시작한 쪽이 멀티캐스트로 `DATA(p)`를 보내자, 먼저 시작해 있던 쪽이 그것을 받자마자 자기 `DATA(p)`를 유니캐스트로 돌려보냈다. chapter7에서는 그 DATA를 서브메시지와 ParameterList로 나누어 읽었다. 이 chapter는 그 안의 내용, 곧 참가자가 자기를 알리는 정보 (SPDPdiscoveredParticipantData)와 그것을 주고받는 규칙 [SPDP](../glossary.md#프로토콜) (Simple Participant Discovery Protocol)를 다룬다. 캡처의 `DATA(p)`를 파라미터 하나씩 읽고, 규격에서 각 파라미터와 lease 규칙을 확인한 뒤, 같은 정보를 쓰고 읽으며 참가자 목록을 유지하는 코드를 `mdds-rtps`에 쓴다.

끝나면 SPDP DATA의 파라미터를 참가자 정보의 필드에 대응시킬 수 있고, 상대가 떠났을 때와 말없이 사라졌을 때 각각 무엇이 일어나는지 설명할 수 있다. 코드로는 공지를 만들고, 받은 공지로 참가자 목록을 갱신하고, lease가 지난 참가자를 지우는 상태가 테스트와 함께 있다.

## 1. 왜 필요한가

chapter8의 두 mdds 프로세스는 서로의 주소를 직접 적어야 통신했다. 실제 시스템에서는 누가 어느 주소에 있는지 미리 알기 어렵다. 프로세스는 아무 순서로 시작하고 끝나며, 포트도 시작할 때 정해진다 (chapter4에서 본 Cyclone DDS의 유니캐스트 포트는 캡처마다 달랐다). 그래서 두 가지가 필요하다.
- **모르는 상대를 찾기.** 모두가 아는 주소 하나 (기본은 멀티캐스트 239.255.0.1)로 "나는 누구이고 어느 주소로 연락하면 된다"를 알리고, 같은 주소에서 다른 참가자의 알림을 듣는다.
- **사라진 상대를 알기.** 상대가 스스로 떠난다고 알리면 바로 안다. 강제 종료되거나 네트워크가 끊기면 알림이 오지 않으므로, 상대가 알려 준 기간 (lease) 동안 소식이 없으면 사라진 것으로 본다.

RTPS는 참가자를 찾는 일 (SPDP)과 그 참가자의 writer와 reader를 알아내는 일 (SEDP)을 나눈다 (RTPS 2.5 Sec. 8.5.1). 이 chapter는 앞의 것만 한다. SPDP로 찾은 참가자와 SEDP를 잇는 것은 chapter11이다.

비용도 적어 둔다. SPDP는 아무도 듣지 않아도 주기적으로 보낸다. chapter3의 reliable-cyclone-pub 캡처에서 SPDP는 RTPS 바이트의 약 37%를 차지했다 (RTPS 전체 55,760바이트 가운데 20,796바이트. [캡처 README](../../captures/cyclone-fastdds/README.md#묶음별-수)의 표이고, 자기 멀티캐스트의 복사본이 포함된 수다). 모든 참가자가 모든 참가자에게 알리므로 참가자가 늘면 주고받는 양이 빨리 늘고, 규격도 SPDP와 SEDP를 소~중규모 네트워크용이라고 기술한다 (RTPS 2.5 Sec. 8.5.1). 멀티캐스트를 쓸 수 없는 네트워크에서는 기본 동작만으로 서로를 찾지 못한다. 이런 경우의 대안 (정적 설정, 디스커버리 서버)은 chapter19에서 본다.

### 1.1 작업 디렉터리

chapter8의 `my-code/`에 이어서 쓴다. chapter8을 건너뛰었으면 프로젝트 디렉터리에서 chapter8의 완성 코드를 복사한다 (`my-code/`의 뜻은 chapter5 1.1).
```bash
cp -R book/08-best-effort-udp/code my-code
```
이 chapter는 `my-code/crates/mdds-rtps/src/`에 파일 `duration.rs`와 디렉터리 `discovery/`를, `my-code/crates/mdds-rtps/tests/`에 캡처 기반 테스트 하나를 새로 만들고, Lab 9-4에서 `my-code/crates/mdds/`의 드라이버를 고치고 예제 `spdp`를 더한다. 명령은 `my-code/`에서 실행한다 (`cd my-code`). 완성 코드는 이 chapter의 `code/`에 있고, 자기 코드와 견줄 때는 프로젝트 디렉터리에서 diff한다.
```bash
diff -r my-code/crates book/09-spdp/code/crates
```

## 2. 캡처에서 보기

### 2.1 Lab 9-1: SPDP DATA를 파라미터 단위로 읽기

#### 2.1.1 목표

두 벤더의 SPDP DATA를 파라미터 하나씩 읽어 무엇을 알리는지 표로 만들고, 공지가 언제 어디로 나가는지 시각 목록으로 본다. 상대가 떠날 때의 DATA (`DATA(p[UD])`) 두 개가 서로 다른 모양이라는 것까지 찾으면 성공이다.

#### 2.1.2 준비

[`reliable-cyclone-pub.pcap`](../../captures/cyclone-fastdds/README.md#reliable-cyclone-pub)을 Wireshark 4.6.9로 연다 (읽는 법은 [wireshark.md](../../docs/environment/wireshark.md)). 이 캡처는 Fast DDS (172.28.0.11) 컨테이너에서 잡은 것이고, Cyclone DDS (172.28.0.10)가 약 3.1초에 시작한다. SPDP의 writer는 entityId `0x000100c2`이므로 필터는 다음과 같다.
```
rtps.sm.wrEntityId == 0x000100c2
```
SPDP DATA의 페이로드는 chapter7에서 본 ParameterList다. 캡슐화 식별자가 `PL_CDR_LE`이고, 파라미터마다 id, 길이, 값이 이어진다. Wireshark는 파라미터마다 이름 (`PID_...`)을 붙여 보여 준다.

| 프레임 | 보낸 쪽 | 무엇 |
|---|---|---|
| 17 | Cyclone | 시작 직후의 멀티캐스트 공지 |
| 18 | Fast DDS | 17을 받은 직후 Cyclone에게 보낸 유니캐스트 공지 |
| 255 | Cyclone | 종료할 때의 `DATA(p[UD])` (멀티캐스트) |
| 263 | Fast DDS | 종료할 때의 `DATA(p[UD])` (멀티캐스트) |

#### 2.1.3 절차

1. 프레임 17을 열고 `serializedData` 아래의 파라미터를 위에서부터 적는다. 이름, 값, 길이를 적는 표를 만든다. 같은 이름이 여러 번 나오면 따로 적는다.
2. 프레임 18도 같은 표로 적는다. 두 표에서 같은 이름의 파라미터를 나란히 놓고, 한쪽에만 있는 것에 표시한다.
3. 파라미터 id만 빠르게 보려면 프로젝트 디렉터리에서 다음 명령을 실행한다.
   ```bash
   tshark -r captures/cyclone-fastdds/reliable-cyclone-pub.pcap -Y "frame.number == 17 || frame.number == 18" -T fields -e frame.number -e rtps.param.id
   ```
4. 프레임 255와 263을 연다. DATA 서브메시지의 `Flags`, `inlineQos`가 있는지, `serializedData`가 있는지 본다.
5. 공지가 언제 어디로 나가는지 본다. Cyclone이 시작한 3초부터 13초까지의 SPDP DATA만 시각, 보낸 주소, 받는 주소로 출력한다.
   ```bash
   tshark -r captures/cyclone-fastdds/reliable-cyclone-pub.pcap -Y "rtps.sm.wrEntityId == 0x000100c2 && frame.time_relative > 3 && frame.time_relative < 13" -T fields -e frame.number -e frame.time_relative -e ip.src -e ip.dst
   ```

#### 2.1.4 기대 결과

1, 2단계의 표는 다음과 같다. 값은 Wireshark가 해석해 보여 주는 것이다.

| 파라미터 (id) | Cyclone (17) | Fast DDS (18) |
|---|---|---|
| PID_PROTOCOL_VERSION (0x0015) | 2.5 | 2.2 |
| PID_VENDOR_ID (0x0016) | 01.16 (Eclipse Foundation - Cyclone DDS) | 01.15 (eProsima - Fast-RTPS) |
| PID_PARTICIPANT_GUID (0x0050) | `011004b1 5a0262c5 e77c016f 000001c1` | `010fa785 2b01332b 00000000 000001c1` |
| PID_DOMAIN_ID (0x000f) | 0 | 0 |
| PID_PARTICIPANT_LEASE_DURATION (0x0002) | 10초 | 20초 |
| PID_BUILTIN_ENDPOINT_SET (0x0058) | 0x0000fc3f | 0x00000c3f |
| PID_METATRAFFIC_UNICAST_LOCATOR (0x0032) | 172.28.0.10:44686 | 172.28.0.11:7410 |
| PID_METATRAFFIC_MULTICAST_LOCATOR (0x0033) | 239.255.0.1:7400 | 없음 |
| PID_DEFAULT_UNICAST_LOCATOR (0x0031) | 172.28.0.10:44686 | 두 개: kind 0x13 하나, 172.28.0.11:7411 |
| PID_DEFAULT_MULTICAST_LOCATOR (0x0048) | 239.255.0.1:7401 | 없음 |
| PID_PROPERTY_LIST (0x0059) | 프로세스 이름, PID, 호스트 이름 | 속성 4개 |
| PID_ENTITY_NAME (0x0062) | 없음 | 있음 |
| 벤더 전용 (0x8000 이상) | 0x8007, 0x8019 | 0x8000, 0x8007 |

3단계의 출력은 다음과 같다. 파라미터의 순서도 벤더마다 다르다 (Cyclone은 lease가 맨 앞이다). `0x0001`은 목록의 끝 PID_SENTINEL이다.
```
17	0x0002,0x0059,0x0015,0x0016,0x0050,0x0058,0x000f,0x0031,0x0048,0x0032,0x0033,0x8007,0x8019,0x0001
18	0x0015,0x0016,0x8000,0x000f,0x0050,0x8007,0x0032,0x0031,0x0031,0x0002,0x0058,0x0062,0x0059,0x0001
```

4단계에서 두 `DATA(p[UD])`는 모양이 다르다.
- 255 (Cyclone): Flags `0x0b` (Serialized Key, Inline QoS, Endianness). inlineQos에 PID_STATUS_INFO `0x00000003` (Unregistered, Disposed). `serializedData`에는 PID_PARTICIPANT_GUID 하나만 있다.
- 263 (Fast DDS): Flags `0x03` (Inline QoS, Endianness). inlineQos에 PID_KEY_HASH (값은 Fast DDS의 GUID 16바이트)와 PID_STATUS_INFO `0x00000003`. `serializedData`가 없다.

5단계의 출력은 다음과 같다 (줄을 그대로 옮겼다).
```
17	3.106869000	172.28.0.10	239.255.0.1
18	3.107016000	172.28.0.11	172.28.0.10
23	3.107277000	172.28.0.10	172.28.0.11
34	3.212192000	172.28.0.10	172.28.0.11
35	3.212334000	172.28.0.10	239.255.0.1
37	3.520773000	172.28.0.11	172.28.0.10
38	3.521087000	172.28.0.11	239.255.0.1
39	3.521177000	172.28.0.11	239.255.0.1
43	4.112273000	172.28.0.10	172.28.0.11
69	5.116278000	172.28.0.10	172.28.0.11
92	6.117188000	172.28.0.10	172.28.0.11
101	6.521189000	172.28.0.11	172.28.0.10
102	6.521241000	172.28.0.11	239.255.0.1
103	6.521269000	172.28.0.11	239.255.0.1
165	9.527682000	172.28.0.11	172.28.0.10
166	9.527799000	172.28.0.11	239.255.0.1
167	9.527844000	172.28.0.11	239.255.0.1
203	11.214568000	172.28.0.10	172.28.0.11
204	11.214760000	172.28.0.10	239.255.0.1
232	12.535812000	172.28.0.11	172.28.0.10
233	12.536336000	172.28.0.11	239.255.0.1
234	12.536364000	172.28.0.11	239.255.0.1
```
- Fast DDS는 약 3초마다 (3.52, 6.52, 9.53, 12.54초) Cyclone에게 유니캐스트 한 번, 멀티캐스트 한 번을 보낸다. 멀티캐스트가 두 줄인 것은 캡처한 컨테이너가 보낸 쪽이라 loopback 복사본이 함께 잡힌 것이다 ([캡처 README](../../captures/cyclone-fastdds/README.md#공통-조건)).
- Cyclone은 17 (멀티캐스트) 뒤에 23, 43, 69, 92로 Fast DDS에게 약 1초 간격 유니캐스트를 네 번 보내고, 그사이 34 / 35로 한 번 더 보낸 뒤, 11.21초 (203 / 204)에 유니캐스트와 멀티캐스트를 함께 보낸다. 3.21초부터 11.21초까지가 8초다.

#### 2.1.5 확인 질문

- 18의 PID_METATRAFFIC_UNICAST_LOCATOR는 172.28.0.11:7410이다. Cyclone이 이후 Fast DDS에게 보내는 유니캐스트 (23, 43 등)의 목적지 포트를 Wireshark의 UDP 헤더에서 확인하라. 같은가?

#### 2.1.6 이 chapter에서 답하지 않는 것

- PID_BUILTIN_ENDPOINT_SET의 비트가 알리는 엔드포인트와 SEDP를 잇는 일 -> chapter11
- Fast DDS의 기본 유니캐스트 로케이터 가운데 kind 0x13 (Fast DDS의 공유 메모리 전송)을 mdds가 어떻게 다루는가 -> chapter11
- PID_PROPERTY_LIST, PID_ENTITY_NAME과 벤더 전용 PID의 내용 -> 이 책은 해석하지 않는다 (3.4절에서 건너뛰는 규칙만 본다)

## 3. 규격 읽기

읽을 절은 RTPS 2.5의 Sec. 8.5.3 (SPDP의 동작)과 Sec. 9.6.2, 9.6.3 (UDP와 PL_CDR로 옮긴 것)이다.

### 3.1 SPDP의 모양

참가자마다 SPDP 내장 엔드포인트가 둘 있다. SPDPbuiltinParticipantWriter (entityId `0x000100c2`)와 SPDPbuiltinParticipantReader (`0x000100c7`)다 (RTPS 2.5 Sec. 8.5.3.1, 9.3.1.3).
- writer는 best-effort StatelessWriter다. 그 HistoryCache에는 SPDPdiscoveredParticipantData 하나만 있고, 참가자의 속성이 바뀌면 그 하나를 바꾼다 (Sec. 8.5.3.1). StatelessWriter는 상대를 GUID로 기억하지 않고 로케이터 목록으로만 보낸다 (chapter8).
- writer는 그 하나를 **미리 정한 로케이터 목록**으로 **주기적으로** 다시 보낸다. 목록에는 유니캐스트와 멀티캐스트가 모두 올 수 있고, 거기에 참가자가 실제로 있을 필요는 없다. 주기적으로 보내므로 참가자들이 어떤 순서로 시작해도 서로를 찾는다 (Sec. 8.5.3.1).
- 주기는 PSM이 정하는 기본값을 따르고, 공지에 싣는 leaseDuration보다 짧아야 한다 (Sec. 8.5.3.1). UDP PSM의 기본 주기는 30초다 (Sec. 9.6.2.4).
- reader는 받은 공지를 참가자 GUID를 key로 HistoryCache에 둔다. 처음 보는 GUID면 항목을 더한다 (Sec. 8.5.3.3).

규격이 "선택"이라고 적은 동작이 둘 있다 (Sec. 8.5.3.1). 처음 보는 참가자의 공지를 받으면 시작을 앞당기려고 곧바로 한 번 더 보낼 수 있고, 발견한 참가자의 로케이터를 공지 목록에 더할 수 있다. Lab 9-1에서 Fast DDS가 17을 받자마자 18을 보낸 것, 두 벤더가 상대의 유니캐스트 주소로도 보낸 것이 이 선택에 해당한다 (6절).

### 3.2 SPDPdiscoveredParticipantData와 PID

공지의 내용은 SPDPdiscoveredParticipantData다 (Sec. 8.5.3.2 Table 8.78). DDS의 ParticipantBuiltinTopicData (key와 user_data. DDS 1.4 Sec. 2.2.5)에 RTPS의 참가자 정보 (ParticipantProxy)와 leaseDuration을 더한 것이다 (Sec. 9.6.3.2). 와이어에서는 속성 하나가 파라미터 하나다. 값은 파라미터마다 CDR로 쓰고, 정렬은 값의 첫 바이트부터 다시 센다 (Sec. 9.6.3.2, 9.4.2.11).

| 속성 | PID | 타입 | 없을 때의 값 (Table 9.19) |
|---|---|---|---|
| key (참가자 GUID) | PID_PARTICIPANT_GUID 0x0050 | GUID_t | 없음 (필수) |
| protocolVersion | PID_PROTOCOL_VERSION 0x0015 | ProtocolVersion_t | 없음 |
| vendorId | PID_VENDORID 0x0016 | VendorId_t | 없음 |
| domainId | PID_DOMAIN_ID 0x000f | DomainId_t (unsigned long) | 받는 참가자 자신의 도메인 |
| domainTag | PID_DOMAIN_TAG 0x4014 | string | 빈 문자열 |
| expectsInlineQos | PID_EXPECTS_INLINE_QOS 0x0043 | boolean | FALSE |
| metatrafficUnicastLocatorList | PID_METATRAFFIC_UNICAST_LOCATOR 0x0032 | Locator_t (여러 번) | 없음 |
| metatrafficMulticastLocatorList | PID_METATRAFFIC_MULTICAST_LOCATOR 0x0033 | Locator_t (여러 번) | 없음 |
| defaultUnicastLocatorList | PID_DEFAULT_UNICAST_LOCATOR 0x0031 | Locator_t (여러 번) | 없음 |
| defaultMulticastLocatorList | PID_DEFAULT_MULTICAST_LOCATOR 0x0048 | Locator_t (여러 번) | 없음 |
| availableBuiltinEndpoints | PID_BUILTIN_ENDPOINT_SET 0x0058 | BuiltinEndpointSet_t | (비어 있음) |
| leaseDuration | PID_PARTICIPANT_LEASE_DURATION 0x0002 | Duration_t | {100, 0}, 곧 100초 |
| manualLivelinessCount | PID_PARTICIPANT_MANUAL_LIVELINESS_COUNT 0x0034 | Count_t (long) | 없음 |
| builtinEndpointQos | PID_BUILTIN_ENDPOINT_QOS 0x0077 | BuiltinEndpointQos_t | 없음 |
| user_data | PID_USER_DATA 0x002c | sequence\<octet\> | 빈 sequence (DDS 1.4) |

몇 가지를 짚는다.
- **로케이터는 두 종류다.** 메타트래픽 로케이터는 내장 엔드포인트 (SPDP, SEDP 등)에 보낼 주소이고, 기본 (default) 로케이터는 사용자 엔드포인트가 자기 주소를 따로 알리지 않을 때 쓸 주소다 (Table 8.78). 목록이라 같은 PID가 여러 번 나온다. Lab 9-1의 Fast DDS가 PID_DEFAULT_UNICAST_LOCATOR를 두 번 보낸 것이 그 예다.
- **guidPrefix는 따로 보내지 않는다.** 참가자 정보 안의 guidPrefix는 key (PID_PARTICIPANT_GUID)와 겹치므로 보내지 않고, 받는 쪽은 key에서 꺼낸다 (Sec. 9.6.3.2 Table 9.17). key의 entityId는 참가자 자신 (ENTITYID_PARTICIPANT `000001c1`)이다.
- **vendorId는 guidPrefix의 앞 2바이트이기도 하다** (Sec. 9.3.1.5). Lab 9-1의 Cyclone은 `01 10`, Fast DDS는 `01 0f`로 시작한다. mdds는 PID_VENDORID와 메시지 헤더, guidPrefix의 앞 2바이트에 `02 48`을 쓴다. OMG가 배정한 값이 아니라 이 책이 고른 값이다 (chapter8).
- **availableBuiltinEndpoints는 비트 집합이다** (Sec. 9.3.2.12). 비트 0과 1이 SPDP의 announcer / detector (writer / reader), 2 ~ 5가 SEDP의 publications / subscriptions, 10과 11이 참가자 메시지의 writer / reader, 28과 29가 topics다. 6 ~ 9는 2.4판에서 폐기되었고, 12 ~ 15는 DDS-XTypes, 16 ~ 27은 DDS-Security가 예약했다. Cyclone의 0x0000fc3f는 비트 0 ~ 5, 10 ~ 15이고 Fast DDS의 0x00000c3f는 비트 0 ~ 5, 10, 11이다. Cyclone이 더 알린 12 ~ 15는 XTypes의 엔드포인트 (Wireshark는 TypeLookup Service라고 표시한다)다.

### 3.3 Duration_t

leaseDuration의 타입 Duration_t는 초 (long, 부호 있음)와 2^-32초 단위의 분수 (unsigned long)다. 시간 = seconds + fraction / 2^32 (RTPS 2.5 Sec. 9.3.2.1, 9.3.2.3). 무한대는 {0x7fffffff, 0xffffffff}, 0은 {0, 0}이다. Lab 9-1의 10초는 {10, 0}이다.

chapter5의 `qos::Duration`은 DDS의 의미 (무한대를 변이로 가진 enum)이고, 이 타입은 와이어의 8바이트다. 같은 crate에 둘이 있으므로 와이어 쪽을 `DurationT`로 부르고 둘 사이를 변환한다 (4.1절). 0.5초는 분수 2^31 (0x80000000)이고, 0.1초처럼 2^-32의 배수가 아닌 값은 가까운 분수로 근사된다.

규격은 2.4 이전 판이 Duration_t의 표현을 정하지 않았으니, 받을 때 벤더와 프로토콜 버전을 고려하라고 기술한다 (Sec. 9.3.2.3). Lab 9-1의 Fast DDS는 RTPS 2.2를 알렸다. 받은 lease가 정수 초 (분수 0)라 이 캡처로는 어느 표현인지 가릴 수 없다.

### 3.4 모르는 PID와 must-understand

참가자 정보는 판이 올라가면서 파라미터가 늘어날 수 있고, 벤더도 자기 파라미터를 더한다. 받는 쪽 규칙은 PID의 상위 두 비트가 정한다 (RTPS 2.5 Sec. 9.4.2.11.2 Table 9.6, Sec. 9.6.3.2).
- 0x8000 비트: 벤더 전용 PID다. 다른 벤더의 구현은 알아보지 못한다. Lab 9-1에서 같은 0x8007을 Cyclone과 Fast DDS가 서로 다른 내용으로 보냈다 ([캡처 README](../../captures/cyclone-fastdds/README.md#두-벤더의-차이-지금까지-확인한-것)). 번호만 보고 해석하면 안 된다.
- 0x4000 비트 (must-understand): 모르는 PID에 이 비트가 없으면 그 파라미터만 건너뛴다. 이 비트가 있으면 그 서브메시지 전체를 무시한다.

PID_DOMAIN_TAG (0x4014)에는 must-understand 비트가 있다. domainTag를 모르는 구현은 domainTag가 실린 공지를 무시해야 하므로, 다른 tag의 참가자와 실수로 이어지지 않는다.

### 3.5 도메인과 domainTag

규격은 새 참가자를 찾았을 때 SEDP를 잇기 전에 두 가지를 검사한다 (RTPS 2.5 Sec. 8.5.5.1). 상대의 domainId가 자기와 다르면, 또는 domainTag가 다르면 그 참가자와 잇지 않는다. PID_DOMAIN_ID가 없으면 받는 쪽 자신의 도메인으로 본다 (Table 9.19). 기본 포트가 도메인마다 달라 (3.8절) 보통은 다른 도메인의 공지가 오지 않지만, 포트를 바꿔 설정하거나 유니캐스트 주소를 직접 적으면 올 수 있다.

### 3.6 lease와 지우기

**규격이 정한 것.** Table 8.78은 leaseDuration을 "How long a Participant should be considered alive every time an announcement is received from the Participant"라고 정의하고, 이어서 그 기간 안에 다음 공지 (announcement)를 보내지 않으면 사라진 것으로 볼 수 있다고 기술한다 (RTPS 2.5 Sec. 8.5.3.2 Table 8.78). reader 쪽은 주기적으로 HistoryCache를 보고 leaseDuration보다 오래 새로 고치지 않은 (not been refreshed) 항목을 지운다 (Sec. 8.5.3.3). 지운 뒤에는 그 참가자와 이은 SEDP 엔드포인트의 짝을 푼다 (Sec. 8.5.5.2. chapter11). 문언대로라면 lease를 새로 고치는 것은 SPDP 공지뿐이다.

**두 벤더가 하는 것.** 두 벤더는 그 참가자에게서 온 어떤 메시지든 받으면 새로 고친다. Cyclone DDS (`f2aaccb4`)는 DATA, HEARTBEAT, ACKNACK, GAP 등을 처리할 때마다 그 참가자의 lease를 갱신하고 (`src/core/ddsi/src/ddsi_receive.c`의 `ddsi_lease_renew` 호출), Fast DDS 3.6.1은 메시지 하나를 다 처리할 때마다 보낸 참가자의 마지막 수신 시각을 갱신해 그 시각 + lease로 만료를 판정한다 (`src/cpp/rtps/messages/MessageReceiver.cpp`의 `processCDRMsg`, `src/cpp/rtps/builtin/discovery/participant/PDP.cpp`의 `check_remote_participant_liveliness`). 이 차이는 [lease-expiry 캡처](../../captures/cyclone-fastdds/README.md#lease-expiry)에서 보인다. Cyclone이 SIGKILL로 강제 종료된 뒤의 시각이다.

| 시각 (초) | 일 |
|---|---|
| 11.22 | Cyclone의 마지막 SPDP 공지 (프레임 205, 206) |
| 14.26 | Cyclone의 마지막 메시지 (사용자 DATA, 프레임 270) |
| 21.53 | Fast DDS가 Cyclone에게 유니캐스트 SPDP를 보낸다 (프레임 280) |
| 24.53 | Fast DDS의 SPDP가 멀티캐스트로만 나간다 (프레임 283부터) |

Cyclone이 알린 lease는 10초다. 공지만 새로 고친다면 Fast DDS는 21.22초에 Cyclone을 지웠어야 하고 21.53초에는 유니캐스트를 보내지 않았을 것이다. 마지막 메시지 (14.26초) 기준이면 24.26초에 지우므로, 21.53초에는 보내고 24.53초에는 보내지 않은 관찰과 맞는다. Lab 9-3에서 이 캡처를 두 규칙으로 재생해 확인한다.

**mdds가 따르는 것.** mdds는 두 벤더를 따라 어떤 메시지든 lease를 새로 고친다. 이유는 상호운용이다. 공지만 새로 고치는 참가자는 벤더 참가자를 벤더끼리보다 일찍 지운다. Cyclone의 기본값 (공지 8초, lease 10초)이면 공지 하나만 잃어도, 데이터를 계속 보내고 있는 Cyclone을 지우게 된다. 대가는 둘이다. 규격 문언보다 넓은 규칙이고, SPDP writer는 멈췄지만 다른 트래픽은 계속 보내는 참가자를 살아 있다고 본다.

캡처 README의 질문 "Fast DDS는 언제, 무엇을 기준으로 Cyclone을 지웠나?"의 답은 이것이다. 지웠다는 사실은 와이어에 드러나지 않는다. 지운 참가자에게 유니캐스트를 더 보내지 않게 된 것만 보인다.

### 3.7 떠남을 알리는 DATA

참가자가 스스로 떠날 때는 lease를 기다리게 하지 않고 바로 알릴 수 있다. 일반 DATA와 같은 방법이다. inlineQos의 PID_STATUS_INFO에 D (Disposed)와 U (Unregistered) 비트를 세운다 (RTPS 2.5 Sec. 9.6.4.9). 4바이트 가운데 마지막 바이트의 최하위 비트가 D, 그다음 비트가 U다. Lab 9-1의 `0x00000003`은 둘 다 세운 것이다. D / U의 일반적인 뜻 (인스턴스의 상태)은 chapter13에서 다루고, SPDP에서는 "이 참가자가 떠난다"로 읽는다. SPDP 절 자체는 lease로 지우는 것만 적으므로 (Sec. 8.5.3.3), 떠남을 받으면 곧바로 지우는 것은 StatusInfo의 뜻에서 나온 구현의 동작이다. 두 벤더도 mdds도 곧바로 지운다.

떠남에는 값이 필요 없고 누구인지 (key)만 있으면 된다. 규격은 key만 싣는 SPDP DATA (K 플래그)의 페이로드에 PID_PARTICIPANT_GUID 하나만 두라고 정한다 (Sec. 9.6.3.2). Lab 9-1의 Cyclone 255가 이 모양이다.

Fast DDS 263은 페이로드가 없고 inlineQos의 PID_KEY_HASH로 누구인지 알린다. KeyHash는 key를 직렬화한 바이트가 16바이트 이하이면 그 바이트를 16바이트로 채운 것이다 (Sec. 9.6.4.8 Step 5.1). 참가자의 key는 GUID 16바이트이므로 KeyHash가 곧 GUID다. 두 모양 모두 규격 안의 표현이고, 받는 쪽은 둘 다 받아야 한다.

캡처 README의 다른 질문, Cyclone이 상대가 먼저 떠난 뒤 종료할 때 `DATA(p[UD])`를 보내지 않은 이유 (reliable-fastdds-pub, best-effort-fastdds-pub)는 확인하지 못했다. 규격은 떠남을 알리는 것을 요구하지 않으므로 (lease가 결국 정리한다) 규격 위반은 아니다.

### 3.8 기본 주소와 포트

미리 정한 로케이터 목록에는 기본 멀티캐스트 로케이터가 반드시 들어간다. UDPv4 239.255.0.1, 포트 PB + DG x domainId + d0이다. 모든 참가자가 이 주소로 공지하고 이 주소에서 듣는다 (RTPS 2.5 Sec. 9.6.2.4). SPDP의 유니캐스트 포트는 PB + DG x domainId + d1 + PG x participantId다 (Sec. 9.6.2.1 Table 9.15). 기본값 PB = 7400, DG = 250, PG = 2, d0 = 0, d1 = 10 (Sec. 9.6.2.3)이면 도메인 0의 멀티캐스트는 7400, participantId 0의 유니캐스트는 7410이다. 포트를 실제로 여는 일과 participantId를 고르는 일은 chapter8에서 했다.

## 4. 구현

### 4.1 설계

`mdds-rtps`에 모듈 둘을 더한다. 소켓, 시계, 타이머를 쓰지 않는다.

| 모듈 | 하는 일 |
|---|---|
| `duration` | 와이어의 `DurationT`와 `qos::Duration` 사이의 변환 |
| `discovery::participant_data` | PID 상수, `BuiltinEndpointSet`, `ParticipantData` (SPDPdiscoveredParticipantData)를 ParameterList와 오가기 |
| `discovery::spdp` | `Spdp`: 주기 공지, 받은 공지로 참가자 목록 갱신, lease 만료, 떠남 |

`Spdp`는 시각을 스스로 재지 않는다. 바깥의 드라이버 (chapter8의 UDP 드라이버)가 입력을 넘기고 출력을 가져간다. 드라이버에 연결하는 것은 Lab 9-4에서 한다.

| 방향 | 메서드 | 뜻 |
|---|---|---|
| 입력 | `handle_data(source, &Data, now)` | 받은 SPDP DATA와, 그 메시지를 보낸 참가자 (Receiver의 sourceGuidPrefix) |
| 입력 | `renew_lease(&GuidPrefix, now)` | 그 참가자에게서 SPDP가 아닌 메시지를 받았다 |
| 입력 | `handle_timeout(now)` | `next_timeout()`이 알려 준 시각이 되었다. 공지를 큐에 넣고 lease가 지난 참가자를 지운다 |
| 출력 | `poll_transmit()` | 보낼 메시지 바이트와 목적지 로케이터들 |
| 출력 | `next_timeout()` | 다음 공지와 가장 이른 lease 만료 가운데 이른 시각 |
| 출력 | `SpdpEvent` | `Discovered`, `Updated`, `Removed { reason: LeaseExpired / Left }` |

`now`는 `core::time::Duration`이고, 드라이버가 정한 기준 시각부터 흐른 단조 증가 시간이다 (벽시계 시각이 아니다). 시각을 밖에서 받으므로 테스트는 10초를 기다리지 않고 `secs(11)`을 넘겨 lease 만료를 바로 확인한다. 이것이 chapter8에서 코어와 드라이버를 나눈 이유다.

설계의 요점은 넷이다.
- **lease는 그 참가자의 어떤 메시지든 받으면 새로 고친다** (3.6절). SPDP DATA는 `handle_data`가, 그 밖의 메시지는 드라이버가 부르는 `renew_lease`가 새로 고친다.
- **공지 메시지는 미리 만들어 둔다.** 자기 정보는 바뀔 때만 다시 직렬화한다 (`set_local`). 바뀌면 writerSN이 하나 늘고 곧바로 한 번 공지한다. 하나뿐인 change를 새 change로 바꾸는 것이다 (Sec. 8.5.3.1).
- **처음 보는 참가자에게는 그 메타트래픽 유니캐스트 로케이터로 곧바로 한 번 보낸다** (Sec. 8.5.3.1의 선택 동작). 주기 공지는 미리 정한 로케이터 목록으로만 보낸다.
- **받는 쪽은 너그럽게, 보내는 쪽은 한 가지로.** 떠남은 두 모양 (3.7절)을 모두 받고, 보낼 때는 규격이 정의한 key만 싣는 DATA로 보낸다.

`ParticipantData`의 필드는 3.2절의 표를 그대로 옮긴 것이다. `domain_id`는 `Option<u32>`다. PID_DOMAIN_ID가 없을 때 (받는 쪽의 도메인)와 0이 실렸을 때를 구별해야 받은 값을 그대로 다시 쓸 수 있다.

오류는 둘로 나뉜다.

| 타입 | 변이 | 언제 |
|---|---|---|
| `ParticipantDataError` | `List`, `Value { id, error }` | 목록이 깨졌거나, 값을 그 타입으로 읽을 수 없다 |
| | `Missing(id)` | 필수 파라미터 (GUID, 프로토콜 버전, vendorId, BuiltinEndpointSet)가 없다 |
| | `MustUnderstand(id)` | 모르는 PID에 must-understand 비트가 있다 (3.4절) |
| | `NotParticipantGuid(guid)` | PID_PARTICIPANT_GUID의 entityId가 참가자가 아니다 |
| `SpdpError` | `NotSpdp`, `OwnParticipant` | SPDP writer의 DATA가 아니다. 자기 공지가 돌아왔다 (multicast loopback) |
| | `OtherDomain`, `OtherDomainTag` | 3.5절의 검사에 걸렸다 |
| | `SourceMismatch { source, key }` | 메시지를 보낸 참가자와 공지 안의 GUID가 다르다 |
| | `Invalid`, `MissingKey` | 내용을 읽을 수 없다. 떠남인데 누구인지 알 수 없다 |

`SourceMismatch`는 규격의 요구가 아니라 mdds의 선택이다. 참가자는 자기 정보만 공지하므로, 다른 참가자의 이름으로 온 공지는 받지 않는다. Cyclone도 같은 검사를 한다 (6절).

### 4.2 Lab 9-2: mdds-rtps에 SPDP 쓰기

#### 4.2.1 목표

4.1절의 설계를 `my-code/crates/mdds-rtps/src/`에 옮기고 단위 테스트로 확인한다.

#### 4.2.2 준비

1.1절대로 `my-code/`에서 `cargo test -p mdds-rtps`가 통과하는 상태다. chapter7의 `ParameterList`, `Data`, `Message`와 chapter8의 포트 공식을 쓴다.

#### 4.2.3 절차

1. `duration.rs`에 `DurationT { seconds: i32, fraction: u32 }`, 상수 `ZERO`, `INFINITE`, `MAX_FINITE` ({0x7fffffff, 0xfffffffe}), CDR 구현, `qos::Duration`과의 변환을 쓴다. 나노초를 분수로 바꿀 때 올림을 쓰면, 분수를 나노초로 내림해 되돌렸을 때 같은 나노초가 나온다.
   `code/crates/mdds-rtps/src/duration.rs`
   ```rust
   const fn nanos_to_fraction(nanos: u32) -> u32 {
       ((nanos as u64) << 32).div_ceil(1_000_000_000) as u32
   }
   ```
   999,999,999 나노초도 분수 0xfffffffc가 되어 무한대의 분수 0xffffffff와 겹치지 않는다. 2^31초를 넘는 유한 값은 `MAX_FINITE`로 줄이고, 음수 seconds는 `qos::Duration`으로 바꿀 때 오류다.
2. `discovery/participant_data.rs`에 PID 상수 (`pid` 모듈), `BuiltinEndpointSet(u32)`, `ParticipantData`를 쓴다. 읽기는 파라미터를 하나씩 보며 아는 id를 필드에 옮기고, 모르는 id는 3.4절대로 다룬다.
   `code/crates/mdds-rtps/src/discovery/participant_data.rs`
   ```rust
   pid::METATRAFFIC_UNICAST_LOCATOR => {
       data.metatraffic_unicast_locators.push(read(p, e)?);
   }
   // ...
   id if id.must_understand() => {
       return Err(ParticipantDataError::MustUnderstand(id));
   }
   // RTPS 2.5 Sec. 9.4.2.11.2 Table 9.6: 모르는 id는 건너뛴다.
   _ => {}
   ```
   쓰기는 파라미터마다 새 `CdrWriter`로 값을 쓰고 4의 배수까지 0을 채운다. 순서는 Table 8.78을 따르고, 기본값과 같은 선택 파라미터 (domainTag가 빈 문자열, expectsInlineQos가 false 등)는 쓰지 않는다. 페이로드는 `PL_CDR_LE` 또는 `PL_CDR_BE` 헤더 뒤에 chapter7의 `ParameterList::encode`로 쓴다.
3. `discovery/spdp.rs`에 `SpdpSample::from_data`를 쓴다. inlineQos의 PID_STATUS_INFO에 D나 U가 있으면 떠남이고, 누구인지는 페이로드의 PID_PARTICIPANT_GUID에서, 없으면 PID_KEY_HASH에서 꺼낸다. 아니면 페이로드를 `ParticipantData`로 읽는다.
4. 같은 파일에 `Spdp`를 쓴다. 참가자 목록은 `GuidPrefix`를 key로 하는 `BTreeMap`이고 (chapter7에서 `GuidPrefix`에 `Ord`를 붙였다), 항목마다 받은 정보와 마지막으로 새로 고친 시각을 둔다. lease 만료 시각은 그 둘에서 계산한다.
   `code/crates/mdds-rtps/src/discovery/spdp.rs`
   ```rust
   pub fn handle_timeout(&mut self, now: Duration) -> Vec<SpdpEvent> {
       if now >= self.next_announcement {
           self.transmits.push_back(Transmit {
               destinations: self.config.announcement_locators.clone(),
               message: self.announcement.clone(),
           });
           self.next_announcement = now + self.config.resend_period;
       }
       // RTPS 2.5 Sec. 8.5.3.3: leaseDuration보다 오래 새로 고치지 않은 항목을 지운다.
       // ... lease_expires_at() <= now인 참가자를 지우고 Removed { LeaseExpired }를 돌려준다
   }
   ```
   공지 메시지는 DATA 하나로 된 RTPS 메시지다. readerId는 ENTITYID_UNKNOWN (StatelessWriter의 DATA. Sec. 8.4.8.1), writerId는 SPDP writer, 페이로드는 2단계의 것이다.
5. 단계마다 테스트를 쓰고 실행한다.
   ```bash
   cargo fmt --check && cargo clippy --workspace --all-targets -- -D warnings && cargo test -p mdds-rtps --lib
   ```
   완성본의 테스트 가운데 이 chapter의 것이다.

   | 모듈 | 테스트가 확인하는 것 |
   |---|---|
   | `duration` (7) | 10초는 {10, 0}, 1.5초는 {1, 0x80000000}, 나노초 왕복, 무한대, 유한 값이 무한대가 되지 않음, 음수 거부, 바이트 배치 |
   | `participant_data` (10) | 두 엔디안 왕복, PL_CDR 헤더와 PID_SENTINEL, 없는 파라미터의 기본값, 필수 파라미터, 모르는 PID와 벤더 PID 건너뛰기, must-understand 거부, domainTag, 참가자가 아닌 GUID, 로케이터 순서, 잘린 값 |
   | `spdp` (13) | 첫 공지와 주기, 공지의 readerId / writerId, 발견과 유니캐스트 응답, 갱신과 writerSN, 자기 공지 무시, 다른 도메인 / tag 무시, lease 만료, 다른 메시지로 lease 갱신, 무한대 lease, 떠남 (두 모양), 출처 불일치, SPDP가 아닌 DATA |

#### 4.2.4 기대 결과

`cargo test -p mdds-rtps --lib`의 테스트가 모두 통과하고 clippy 경고가 없다. 테스트 수가 같을 필요는 없고 표의 항목이 있는지만 본다.

lease 만료 테스트는 다음과 같다. lease 10초인 참가자를 1초에 발견하면 3, 6, 9초의 타이머에서는 공지만 나가고, `next_timeout()`이 11초를 알리며, 11초에 `Removed`가 나온다.
```rust
deliver(&mut a, &announcement(&mut b, Duration::ZERO), secs(1)).unwrap();
assert_eq!(a.next_timeout(), secs(3));
for t in [3, 6, 9] {
    assert!(a.handle_timeout(secs(t)).is_empty());
}
assert_eq!(a.next_timeout(), secs(11));
```

#### 4.2.5 확인 질문

- 참가자 A의 lease가 10초이고 마지막 공지를 5초에 받았다. 7초에 A의 HEARTBEAT를 받았고 그 뒤로 아무것도 오지 않는다. mdds는 언제 A를 지우는가? 규격 문언대로 공지만 새로 고치는 구현은 언제 지우는가?

#### 4.2.6 실패하면

- 모르는 PID 테스트에 0x7fff 같은 값을 쓰면 must-understand 비트 (0x4000)가 있어 건너뛰지 않고 오류가 난다. 비트를 확인한다.
- 받은 공지를 다시 써서 비교하는 테스트가 엔디안 때문에 어긋나면, 파라미터 값을 읽을 때 페이로드 헤더가 알려 준 엔디안 (`ParameterList::from_payload`가 돌려준다)을 썼는지 본다.

### 4.3 설계 메모

- **왜 공지 주기와 lease의 기본값을 정하지 않았는가.** 규격의 기본 주기는 30초이고 (Sec. 9.6.2.4), 공지에 lease가 없을 때의 값은 100초다 (Table 9.19). 두 벤더의 기본값은 이보다 짧다 (Cyclone 8초 / 10초, Fast DDS 3초 / 20초. 6절). 짧으면 사라진 참가자를 빨리 알지만 공지 트래픽이 늘고, 하나만 잃어도 지울 위험이 커진다. 어느 값이 맞는지는 쓰임새가 정하므로 `SpdpConfig`와 `ParticipantData`로 받는다.
- **왜 공지를 chapter8의 StatelessWriter로 보내지 않는가.** 규격은 SPDP writer를 StatelessWriter로 두고 주기마다 `unsent_changes_reset`을 부르는 것으로 설명한다 (Sec. 8.5.3.1). 이 chapter는 change가 하나뿐이고 재전송이 없으므로 메시지를 직접 만든다. 같은 바이트가 나간다.
- **왜 메시지 전체가 아니라 파라미터마다 비교하는가 (Lab 9-3).** 벤더마다 파라미터 순서가 다르고, mdds가 해석하지 않는 파라미터 (PID_PROPERTY_LIST, 벤더 PID)는 다시 쓰지 않는다. 메시지 전체의 바이트 왕복은 chapter7의 테스트가 이미 확인한다.

## 5. 벤더와 맞춰 보기

### 5.1 Lab 9-3: 캡처의 SPDP를 정답으로

#### 5.1.1 목표

캡처 10개에 있는 두 벤더의 SPDP DATA를 모두 읽고, 다시 썼을 때 mdds가 해석하는 파라미터의 값 바이트가 벤더의 것과 같은지 확인한다. lease-expiry 캡처를 시각과 함께 재생해 3.6절의 두 lease 규칙이 각각 언제 Cyclone을 지우는지 계산한다.

#### 5.1.2 준비

Lab 9-2를 마친 `my-code/`에서 `crates/mdds-rtps/tests/spdp_captures.rs`를 새로 만든다. 캡처를 읽는 도구는 chapter7의 `tests/common/mod.rs`를 쓴다. 프레임마다의 시각이 필요하므로 그 파일에 `read_capture_times(name)`을 더한다. pcap의 레코드 헤더 (ts_sec 4바이트, ts_usec 4바이트, 저장 길이 4바이트, 원래 길이 4바이트)에서 시각을 읽어 첫 프레임 기준으로 빼면 Wireshark의 `frame.time_relative`와 같다.

#### 5.1.3 절차

1. 캡처마다 RTPS 메시지를 `Message::decode`로 읽고, writerId가 SPDP writer인 DATA를 모두 `SpdpSample::from_data`에 넣는다. 공지와 떠남의 수를 센다. 공지 안의 GUID가 메시지를 보낸 참가자 (헤더의 guidPrefix)와 같은지도 본다.
2. 공지마다 `ParticipantData::to_payload`로 다시 쓰고, 두 페이로드에서 mdds가 해석하는 파라미터만 (`ParticipantData::understands`) id 순으로 모아 비교한다.
3. reliable-cyclone-pub의 17, 18을 읽어 2.1.4절의 표와 같은 값인지 단언하고, 255와 263이 각각 Cyclone과 Fast DDS의 떠남으로 읽히는지 단언한다.
4. lease-expiry를 재생한다. 세 번째 참가자 (mdds)가 캡처의 모든 메시지를 받았다고 치고, 프레임의 시각을 `now`로 넘긴다. 메시지 사이에는 `next_timeout()`이 가리키는 시각마다 `handle_timeout`을 부른다. 한 번은 SPDP DATA만 넣고, 한 번은 모든 메시지마다 `renew_lease`도 부른다. 두 경우에 Cyclone이 `Removed { LeaseExpired }`로 지워진 시각을 비교한다.
   `code/crates/mdds-rtps/tests/spdp_captures.rs`
   ```rust
   let spdp_only = replay_lease_expiry(false);
   let any_message = replay_lease_expiry(true);
   assert_eq!(spdp_only, Duration::from_micros(21_224_263));
   assert_eq!(any_message, Duration::from_micros(24_260_325));
   ```
5. 실행한다.
   ```bash
   cargo test -p mdds-rtps --test spdp_captures
   ```

#### 5.1.4 기대 결과

테스트 6개가 통과한다.
- 1단계: 공지 374개, 떠남 34개다. 같은 수를 tshark로도 셀 수 있다 (필터 `rtps.sm.wrEntityId == 0x000100c2`, 떠남은 여기에 `&& rtps.param.id == 0x0071`을 더한다). 모두 GUID가 보낸 참가자와 같다.
- 2단계: 모든 공지에서 mdds가 해석하는 파라미터의 값이 바이트 단위로 같다. 두 벤더가 보낸 값을 mdds가 읽고 같은 바이트로 쓸 수 있다는 뜻이다.
- 4단계: 공지만 새로 고치면 21.224263초 (Cyclone의 마지막 공지 206 + 10초), 어떤 메시지든 새로 고치면 24.260325초 (마지막 메시지 270 + 10초)다. Fast DDS가 21.53초에 유니캐스트를 보내고 24.53초에 보내지 않은 것은 뒤의 규칙과 맞는다.

#### 5.1.5 확인 질문

- 4단계의 재생에서 mdds는 Cyclone이 Fast DDS에게 보낸 유니캐스트도 받았다고 쳤다. 실제 세 번째 참가자라면 무엇을 받지 못하는가? 그러면 "어떤 메시지든" 규칙의 만료 시각은 어떻게 되는가?

#### 5.1.6 실패하면

- 1단계에서 떠남이 하나도 없으면 PID_STATUS_INFO를 서브메시지의 엔디안으로 읽지 않았거나, 4바이트 가운데 다른 바이트를 본 것이다. D와 U는 마지막 바이트에 있다.
- 2단계에서 PID_PARTICIPANT_LEASE_DURATION만 다르면 seconds와 fraction의 순서, PID_BUILTIN_ENDPOINT_SET만 다르면 엔디안을 본다.
- 4단계의 시각이 마이크로초 단위로 다르면 pcap의 ts_usec를 나노초로 읽었는지 본다. 이 캡처는 마이크로초 해상도의 pcap이다.

### 5.2 Lab 9-4: 드라이버에 연결하고 벤더와 서로 발견하기

#### 5.2.1 목표

`Spdp`를 chapter8의 UDP 드라이버와 `Participant`에 연결하고, mdds 참가자를 Cyclone, Fast DDS의 shape_main과 같은 도메인에서 실행한다. 서로 상대를 발견하는지, 떠난다고 알린 참가자와 강제 종료된 참가자를 각각 언제 지우는지 본다.

#### 5.2.2 준비

Lab 9-3을 마친 `my-code/`다. 벤더 컨테이너 `cyclone`, `fastdds` (chapter1)와 mdds 컨테이너 `mdds1` (chapter8 4.3.2)을 쓴다. 엔드포인트 디스커버리 (SEDP, chapter11)가 없으므로 mdds와 벤더 사이에 사용자 데이터는 오가지 않는다. 이 lab에서 보는 것은 참가자 목록뿐이다.

#### 5.2.3 절차

1. `crates/mdds/src/udp.rs`에 메타트래픽 소켓 둘을 더한다. SPDP 유니캐스트 포트 (3.8절의 d1)는 사용자 유니캐스트 포트와 같은 participantId의 것이어야 하므로 둘을 함께 bind하고, 하나라도 쓰이고 있으면 다음 participantId로 넘어간다. SPDP 멀티캐스트 포트 (d0)는 사용자 멀티캐스트 포트처럼 재사용 옵션을 걸고 그룹에 가입한다 (chapter8 3.5절).
   `code/crates/mdds/src/udp.rs`
   ```rust
   let user = match bind_exclusive(user_port) {
       Ok(socket) => socket,
       Err(e) if e.kind() == io::ErrorKind::AddrInUse => continue,
       Err(e) => return Err(e),
   };
   match bind_exclusive(metatraffic_port) {
       Ok(metatraffic) => return Ok(BoundUnicast { participant_id, /* ... */ }),
       Err(e) if e.kind() == io::ErrorKind::AddrInUse => continue,
       Err(e) => return Err(e),
   }
   ```
2. `crates/mdds/src/participant.rs`의 `Participant`가 `Spdp`를 가진다.
   - 공지 내용: guidPrefix, vendorId `02 48`, 도메인, 메타트래픽 유니캐스트 / 멀티캐스트 로케이터, 사용자 유니캐스트 / 멀티캐스트 로케이터, BuiltinEndpointSet (SPDP의 두 엔드포인트뿐), lease. 설정은 `DiscoveryConfig`로 받는다: lease 10초, 공지 주기 3초, 기본 멀티캐스트 로케이터 말고도 공지를 보낼 유니캐스트 로케이터 `initial_peers` (기본은 없음).
   - 스레드를 더하지 않는다. `take`, `write`와 새 메서드 `run_for`가 부르는 `process_pending`이 도착한 데이터그램을 처리하고, `next_timeout()`이 지났으면 `handle_timeout`을 부르고, `poll_transmit`의 메시지를 보낸다. 데이터그램을 기다릴 때는 응용 프로그램이 준 시한과 `next_timeout()` 가운데 이른 시각까지만 기다린다.
   - 받은 메시지마다 SPDP writer의 DATA를 `handle_data`에 넘기고, 메시지를 보낸 참가자의 lease를 `renew_lease`로 새로 고친다 (3.6절).
   - 목적지 로케이터가 UDPv4가 아니면 건너뛴다. Fast DDS는 기본 유니캐스트 로케이터에 kind 0x13 로케이터도 싣는다 (캡처).
   - 참가자를 버릴 때 (`Drop`) `leave()`가 만든 떠남 DATA를 보낸다.

   `code/crates/mdds/src/participant.rs`
   ```rust
   for submessage in submessages {
       let Ok(submessage) = submessage else {
           break;
       };
       receiver.apply(&submessage);
       if let Submessage::Data(data) = &submessage
           && data.writer_id == EntityId::SPDP_BUILTIN_PARTICIPANT_ANNOUNCER
       {
           let source = receiver.source_guid(data.writer_id).prefix;
           // 자기 공지 (multicast loopback), 다른 도메인 등은 오류로 오고 무시한다.
           if let Ok(Some(event)) = self.spdp.handle_data(source, data, now) {
               self.events.push_back(event);
           }
       }
   }
   self.spdp.renew_lease(&header.guid_prefix, now);
   ```
3. `crates/mdds-rtps/src/best_effort_reader.rs`에서 내장 writer (entityKind의 상위 2비트가 11. Sec. 9.3.1.2)의 DATA는 `NotForThisReader`로 넘긴다. Cyclone은 멀티캐스트 SPDP DATA를 readerId ENTITYID_UNKNOWN으로 보내므로 (캡처), readerId만 보는 chapter8의 reader는 그 DATA를 사용자 샘플로 받는다. 사용자 reader와 짝지어지는 것은 사용자 writer뿐이다.

   | 테스트 | 확인하는 것 |
   |---|---|
   | `data_from_a_builtin_writer_is_not_taken` (`mdds-rtps`) | readerId UNKNOWN인 SPDP DATA는 `NotForThisReader` |
   | `participant_id_is_skipped_when_its_metatraffic_port_is_taken` (`mdds`) | participantId 0의 SPDP 유니캐스트 포트만 쓰이고 있어도 participantId 1이 된다 |
   | `second_participant_on_the_same_host_gets_the_next_participant_id` (`mdds`, chapter8에서 늘림) | 메타트래픽 포트도 participantId마다 2씩 커진다 |
   | `participants_discover_each_other_and_see_the_other_leave` (`mdds`) | 참가자 둘이 서로 발견하고, 하나를 버리면 다른 쪽이 `Removed { Left }`를 낸다 |

   마지막 테스트는 루프백에서 멀티캐스트 대신 `initial_peers`로 participantId 0, 1의 메타트래픽 유니캐스트 포트에 공지한다. 루프백의 멀티캐스트는 운영체제마다 다르기 때문이다 (Linux의 `lo`에는 MULTICAST 플래그가 없다. chapter8 저자 노트).
4. 예제 `crates/mdds/examples/spdp.rs`를 쓴다. 엔드포인트 없이 참가자 하나를 실행하고 발견, 갱신, 지움을 시각과 함께 출력한다. `--seconds`가 지나면 정상 종료하며 떠남을 알린다. 옵션은 `cargo run -p mdds --example spdp -- --help`로 본다.
5. `my-code/`에서 검사를 실행한 뒤, `docker/`에서 이미지를 다시 빌드하고 컨테이너를 시작한다.
   ```bash
   cargo fmt --check && cargo clippy --workspace --all-targets -- -D warnings && cargo test --workspace
   cd ../docker
   docker compose build --build-arg WORKSPACE=my-code tools
   docker compose up -d --force-recreate cyclone fastdds mdds1
   ```
6. 떠남. 터미널 셋을 쓰고 모두 `docker/`에서 실행한다. mdds를 먼저 시작하고, 2초 안에 두 벤더를 시작한다. Cyclone은 discovery 트레이스를 활성화하고 출력을 파일로 보낸다 (`my-` 파일은 커밋되지 않는다). mdds가 20초 뒤 끝나면 8초쯤 기다린 뒤 터미널 2, 3을 Ctrl+C로 끝낸다.
   ```bash
   # 터미널 1
   docker compose exec mdds1 spdp --interface 172.28.0.20 --seconds 20
   # 터미널 2
   docker compose exec -e CYCLONEDDS_URI='<Tracing><Category>discovery</Category><OutputFile>stdout</OutputFile></Tracing>' cyclone sh -c 'exec cyclone_shape -S -d 0 -t Square -x 1 > /captures/mdds-cyclone-fastdds/my-cyclone.log'
   # 터미널 3
   docker compose exec fastdds fastdds_shape -P -d 0 -t Square -c BLUE -x 1 --write-period 100
   ```
   끝난 뒤 프로젝트 디렉터리에서 Cyclone 트레이스의 mdds 줄을 찾는다. Cyclone은 guidPrefix를 32비트씩 앞의 0을 빼고 적으므로 mdds1의 참가자는 `248ac1c:14`로 시작한다.
   ```bash
   grep "SPDP ST.* 248ac1c:14" captures/mdds-cyclone-fastdds/my-cyclone.log
   ```
7. lease. 6단계와 같이 시작하되 터미널 1의 `--seconds`를 60으로 한다. 벤더를 시작하고 약 10초 뒤 Cyclone을, 터미널 1에 `removed`가 나온 뒤 mdds를 SIGKILL로 강제 종료한다. 강제 종료는 떠남을 알릴 기회가 없다. 15초쯤 더 기다린 뒤 터미널 3을 끝낸다.
   ```bash
   docker compose exec cyclone pkill -KILL -x cyclone_shape
   docker compose exec mdds1 pkill -KILL -x spdp
   ```

참고 캡처 [`spdp-leave`](../../captures/mdds-cyclone-fastdds/README.md#spdp-leave)와 [`spdp-lease`](../../captures/mdds-cyclone-fastdds/README.md#spdp-lease)는 6, 7단계를 `docker/capture-spdp-scenario.ts`로 실행해 mdds1에서 캡처한 것이다. 아래의 시각은 그 캡처의 시각 (캡처 시작 기준 초)이다.

#### 5.2.4 기대 결과

`cargo test --workspace`가 통과한다.

6단계에서 mdds는 두 벤더를 발견한다. 아래는 참고 캡처를 만들 때의 터미널 1 출력이다. 시각은 mdds가 시작한 때부터 잰 것이고, 캡처의 시각과 거의 같다 (mdds의 첫 공지가 캡처의 프레임 1이다). guidPrefix의 프로세스 ID 자리와 Cyclone의 유니캐스트 포트는 실행마다 다르다.
```
participantId 0, guidPrefix 0248ac1c0014000000310000, metatraffic 172.28.0.20:7410, lease 10s
  2.168s discovered 0110dcc0db173dc55950a223 vendor 0110, lease 10s, metatraffic [172.28.0.10:43158]
  2.269s discovered 010fa7852200695400000000 vendor 010f, lease 20s, metatraffic [172.28.0.11:7410]
 20.002s leaving, 2 participant(s) known
```
vendorId `01 10`은 Cyclone DDS, `01 0f`는 Fast DDS다 (chapter4). lease는 6절의 기본값 그대로이고, Cyclone의 메타트래픽 포트는 chapter8 6절에서 본 임의 포트다.

두 벤더도 mdds를 발견하고, 떠남을 받으면 지운다.
- Cyclone의 트레이스에 세 줄이 나온다 (앞의 시각과 줄 끝을 줄였다). `bes 3`은 mdds가 알린 BuiltinEndpointSet (SPDP의 두 엔드포인트)이고, `ST0`은 살아 있는 참가자의 공지, `ST3`은 D와 U가 모두 켜진 떠남이다. 지운 시각은 mdds가 떠남을 보낸 때 (프레임 55, 20.0022초)부터 1ms 안이다. mdds는 떠남을 멀티캐스트와 Cyclone의 유니캐스트 (프레임 58) 둘로 보내므로, 셋째 줄은 이미 지운 참가자의 떠남을 한 번 더 받은 때다.
  ```
  dq.builtin: SPDP ST0 248ac1c:140000:310000:1c1 bes 3 NEW (data udp/239.255.0.1:7401@11 udp/172.28.0.20:7411@11 meta ...
  dq.builtin: SPDP ST3 248ac1c:140000:310000:1c1ddsi_delete_proxy_participant_by_guid(248ac1c:140000:310000:1c1) - deleting
  dq.builtin: SPDP ST3 248ac1c:140000:310000:1c1 unknown not allowed
  ```
- Fast DDS는 참가자를 지웠다고 출력하지 않으므로 캡처로 본다. Fast DDS는 아는 참가자 모두에게 3초마다 유니캐스트로 공지한다 (6절). mdds의 7410으로 오던 공지가 17.75초 (프레임 50)를 끝으로 멈춘다. 20.75초에 올 차례였던 공지가 없다.

7단계에서 mdds는 Cyclone을 lease 만료로 지운다.
```
 20.303s removed 01104ad609bb6f517163d7c6 (LeaseExpired)
```
`spdp-lease` 캡처에서 Cyclone의 마지막 메시지는 10.24초의 멀티캐스트 공지 (프레임 41)이고, 강제 종료는 그 뒤 12.35초다 (프레임 46, 커널이 보낸 IGMP leave. chapter8 6절). 10.24초 + 10초 = 20.24초에 lease가 지났다. 출력이 약 0.06초 늦은 것은 예제가 100ms마다 사건을 꺼내 출력하기 때문이다. 지운 시각은 강제 종료 시각이 아니라 마지막으로 받은 메시지의 시각에서 정해진다.

Fast DDS도 강제 종료된 mdds를 lease로 지운다. mdds의 마지막 메시지는 27.02초 (프레임 67)이고, mdds가 알린 lease는 10초다. Fast DDS의 유니캐스트 공지는 35.77초 (프레임 76)까지 3초마다 이어지다가 38.77초의 차례에 멈춘다. lease가 지나는 37.02초가 그 사이에 있다.

#### 5.2.5 확인 질문

- 7단계에서 mdds가 Cyclone을 강제 종료 시각 (12.35초) + 10초가 아니라 더 이른 시각에 지운 이유는 무엇인가?
- mdds의 `resend_period`를 규격의 기본값 30초로 바꾸고 lease는 10초로 두면 Fast DDS는 mdds를 어떻게 다루게 되는가?

#### 5.2.6 실패하면

- 터미널 1에 `discovered`가 하나도 나오지 않으면 `--interface`를 빠뜨렸는지 본다. 기본값 `127.0.0.1`에서는 컨테이너 밖의 멀티캐스트를 받지 못한다 (chapter8 4.3.6).
- `spdp: executable file not found`면 이미지를 다시 빌드하지 않았거나 컨테이너를 다시 만들지 않은 것이다 (5단계).
- 벤더를 실행한 뒤 chapter8의 `shapes sub`가 받은 수 (`accepted`)가 샘플 없이 늘면 3단계의 검사가 빠진 것이다. Cyclone의 SPDP DATA가 사용자 reader에 들어간다.
- grep 결과에 `ST3` 줄이 없으면 터미널 2를 mdds가 끝나기 전에 끝낸 것이다. 터미널 1의 `leaving` 줄을 본 뒤에 끝낸다.

## 6. 두 벤더는 어떻게 하는가

두 벤더의 SPDP 코드를 고정한 커밋 (Cyclone DDS 11.0.1 `f2aaccb4`, Fast DDS 3.6.1 `4e81e8b7`)에서 읽은 결과다. 둘 다 기본 설정 기준이다.

| 항목 | Cyclone DDS | Fast DDS | mdds |
|---|---|---|---|
| lease 기본값 | 10초 (설정 `Discovery/LeaseDuration`) | 20초 (`leaseDuration`) | 받는다 (`ParticipantData`) |
| 공지 주기 | lease에서 계산한다. lease가 10초 미만이면 lease의 4/5, 아니면 lease - 2초, 상한 30초. 그래서 8초 (`spdp_intv`) | 3초 (`leaseDuration_announcementperiod`) | 받는다 (`SpdpConfig`) |
| 시작할 때 | 곧바로 한 번, 0.1초 뒤 한 번 | 0.1초 간격으로 여러 번 (`initial_announcements`, 기본 5회) | 곧바로 한 번 |
| 새 참가자의 공지를 받으면 | 목적지 없이 (멀티캐스트로) 온 공지에만, 그 참가자에게 1초 간격으로 4번 (`respond_to_spdp`) | 그 참가자에게 곧바로 한 번 | 그 참가자에게 곧바로 한 번 |
| 주기 공지의 목적지 | 멀티캐스트와 살아 있는 참가자의 유니캐스트 | 멀티캐스트와, 아는 참가자 모두의 유니캐스트 | 미리 정한 목록만 |
| lease를 새로 고치는 것 | 그 참가자의 DATA, HEARTBEAT, ACKNACK, GAP 등 받은 서브메시지마다 (`ddsi_lease_renew`) | 그 참가자에게서 온 메시지마다 (`MessageReceiver::processCDRMsg`) | 어떤 메시지든 (`renew_lease`) |
| 떠남을 보내는 모양 | K 플래그, inlineQos PID_STATUS_INFO, 페이로드에 PID_PARTICIPANT_GUID | 페이로드 없음, inlineQos PID_KEY_HASH와 PID_STATUS_INFO | Cyclone과 같은 모양 |
| 떠남을 받으면 | 곧바로 지운다 | 곧바로 지운다 | 곧바로 지운다 |
| 모르는 PID | 건너뛴다. must-understand 비트가 있으면 그 공지를 버린다 | 건너뛴다. must-understand 비트를 따로 보지 않는다 | 건너뛴다. must-understand 비트가 있으면 버린다 |
| 다른 벤더의 벤더 전용 PID | 해석하지 않는다 (자기 vendorId일 때만) | 해석하지 않는다 (자기 vendorId일 때만) | 해석하지 않는다 |
| PID_DOMAIN_ID가 없을 때 | 자기 도메인으로 본다 | 받는다 | 자기 도메인으로 본다 |
| 공지 안 GUID와 보낸 참가자가 다르면 | 무시한다 (`ddsi_handle_spdp`) | 확인하지 못함 | 무시한다 |

근거: Cyclone `src/core/ddsi/src/ddsi_spdp_schedule.c` (`spdp_intv`, `ddsi_spdp_register_participant`, `ddsi_spdp_force_republish`), `ddsi_discovery_spdp.c` (`ddsi_handle_spdp`, `respond_to_spdp`, `handle_spdp_dead`), `ddsi_receive.c` (lease 갱신), `ddsi_plist.c` (PID 처리). Fast DDS `include/fastdds/rtps/attributes/RTPSParticipantAttributes.hpp` (기본값), `src/cpp/rtps/builtin/discovery/participant/PDP.cpp` (`check_remote_participant_liveliness`), `simple/PDPStatelessWriter.cpp` (주기 공지), `src/cpp/rtps/messages/MessageReceiver.cpp` (lease 갱신), `src/cpp/rtps/messages/submessages/DataMsg.hpp` (떠남의 플래그). 줄 번호는 [저자 노트](../../docs-for-agent/notes/09-spdp.md#확인한-것-원문-2026-11-17)에 있다.

mdds에 적용하면 이렇다. lease 갱신은 두 벤더 모두 규격 문언보다 넓게 하고 있고, mdds도 그쪽을 따랐다. 떠남의 두 모양은 서로 다르지만 둘 다 규격 안의 표현이므로, 받는 쪽이 둘 다 이해해야 상호운용된다. 공지 주기와 응답 방식은 벤더마다 다르고 규격은 기본 주기 (30초)와 "선택" 동작만 정했으므로, 서로 다른 주기의 참가자가 섞여도 문제가 없다. Lab 9-1에서 8초와 3초의 참가자가 서로를 유지한 것이 그 예다.

## 7. 스스로 확인하기

명령이나 수치를 외웠는지가 아니라 동작의 원리를 이해했는지 확인하는 질문이다. 먼저 스스로 답해 본 뒤 "해설"을 펼쳐 비교해 보라.

1. 동료가 묻는다. "SPDP는 best-effort라 공지가 사라질 수 있다. 참가자 정보는 중요한데 왜 reliable로 보내지 않는가?"

   <details>
   <summary>해설</summary>

   reliable은 상대를 알아야 한다. writer가 reader마다 무엇을 받았는지 기억하고 ACKNACK를 받아야 하는데, SPDP는 바로 그 상대를 찾는 단계다. 그래서 SPDP는 상대를 모르는 채 로케이터 목록으로 보내는 best-effort StatelessWriter이고 (RTPS 2.5 Sec. 8.5.3.1), 유실은 재전송 대신 주기적인 반복으로 메운다. 공지 하나가 사라져도 다음 주기에 같은 내용이 다시 간다. lease를 주기보다 길게 잡는 것 (Sec. 8.5.3.1)도 몇 번의 유실을 견디기 위해서다. 찾은 뒤의 엔드포인트 정보 교환 (SEDP)은 상대를 알므로 reliable이다 (chapter11).

   </details>

2. 참가자 B가 SIGKILL로 강제 종료되었다. B가 알린 lease는 10초이고 공지 주기는 8초다. B는 강제 종료 직전까지 100ms마다 사용자 DATA를 보내고 있었다. 이 상황에서 mdds가 B를 지우는 시각은 무엇으로 정해지는가? B가 데이터를 보내지 않는 참가자였다면 무엇이 다른가?

   <details>
   <summary>해설</summary>

   mdds는 B에게서 온 어떤 메시지든 lease를 새로 고치므로, B의 마지막 메시지 (마지막 사용자 DATA) 시각 + 10초에 지운다. 데이터를 보내지 않는 참가자라면 마지막 메시지가 마지막 공지 (또는 SEDP 메시지 등)이므로 마지막 공지 + 10초 무렵이 된다. 어느 쪽이든 강제 종료 시각보다 늦게, 길어야 lease만큼 지나서 지운다. lease-expiry 캡처의 Fast DDS가 이 모습이다 (3.6절).

   </details>

3. 같은 네트워크에서 도메인 0과 도메인 1의 참가자가 동작한다. 서로의 SPDP 공지를 받는가? 받는다면 왜 서로 잇지 않는가?

   <details>
   <summary>해설</summary>

   기본 설정이면 받지 않는다. SPDP 멀티캐스트 포트가 PB + DG x domainId + d0이라 도메인 0은 7400, 도메인 1은 7650이다 (RTPS 2.5 Sec. 9.6.2). 포트를 바꾸거나 유니캐스트 주소를 직접 적어 공지가 오더라도, 공지의 PID_DOMAIN_ID가 자기 도메인과 다르므로 잇지 않는다 (Sec. 8.5.5.1). 포트로 나누고 내용으로 한 번 더 거르는 것이다.

   </details>

4. 어느 구현이 새 PID 0x4020을 공지에 넣기 시작했다. mdds는 이 공지를 받는가? 0x0020이었다면? 0x8020이었다면?

   <details>
   <summary>해설</summary>

   0x4020은 must-understand 비트 (0x4000)가 있고 mdds가 모르는 PID이므로 공지 전체를 버린다. 0x0020은 비트가 없으니 그 파라미터만 건너뛰고 나머지를 읽는다. 0x8020은 벤더 전용 (0x8000)이고 must-understand 비트가 없으므로 건너뛴다 (RTPS 2.5 Sec. 9.4.2.11.2 Table 9.6). 새 정보가 없으면 상대와 잘못 통신하게 되는 경우에만 must-understand 비트를 붙이므로, 이 비트가 있는 공지를 버리는 것이 안전한 쪽이다. 규격의 예가 PID_DOMAIN_TAG (0x4014)다.

   </details>

5. Cyclone과 Fast DDS는 떠날 때 서로 다른 모양의 DATA를 보낸다. mdds가 Cyclone의 모양만 이해한다면 Fast DDS가 정상 종료했을 때 무엇이 일어나는가?

   <details>
   <summary>해설</summary>

   Fast DDS의 떠남에는 페이로드가 없고 PID_KEY_HASH로만 누구인지 알린다. 이것을 이해하지 못하면 그 DATA를 버리고, Fast DDS 참가자는 lease (20초)가 지날 때까지 목록에 남는다. 그동안 mdds는 이미 없는 참가자에게 계속 보낸다. 통신이 깨지지는 않지만 정리가 늦어진다. lease는 떠남을 놓쳤을 때의 안전망이기도 하다.

   </details>

## 참고 자료

- [DDSI-RTPS 2.5 규격 (PDF)](https://www.omg.org/spec/DDSI-RTPS/2.5/PDF), Sec. 8.5.3 SPDP (Table 8.78 ~ 8.81), Sec. 9.6.2 기본 로케이터와 포트, Sec. 9.6.3.2 PID 표 9.18 / 9.19와 key만 싣는 DATA (3절)
- [Cyclone DDS `f2aaccb4` `ddsi_spdp_schedule.c`](https://github.com/eclipse-cyclonedds/cyclonedds/blob/f2aaccb4873c4bc33d59ee45c8568a4653900f78/src/core/ddsi/src/ddsi_spdp_schedule.c): 공지 주기 계산 `spdp_intv`와 공지를 보내는 경로 (6절)
- [Cyclone DDS `f2aaccb4` `ddsi_discovery_spdp.c`](https://github.com/eclipse-cyclonedds/cyclonedds/blob/f2aaccb4873c4bc33d59ee45c8568a4653900f78/src/core/ddsi/src/ddsi_discovery_spdp.c): 받은 공지의 처리, 새 참가자에게 응답, 떠남 처리 (6절)
- [Fast DDS `v3.6.1` `PDP.cpp`](https://github.com/eProsima/Fast-DDS/blob/v3.6.1/src/cpp/rtps/builtin/discovery/participant/PDP.cpp): 공지 간격과 `check_remote_participant_liveliness` (3.6절, 6절)
