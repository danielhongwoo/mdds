# 저자 노트: SPDP (참가자 디스커버리)

상태: 완료

[roadmap](../roadmap.md) | chapter: 9 ([목차](../../book/README.md#목차)) | 본문: [book/09-spdp/README.md](../../book/09-spdp/README.md)

## 범위
- 질문: 참가자는 서로를 어떻게 찾고, 상대가 사라진 것을 어떻게 아는가. chapter3, 4의 캡처에서 본 `DATA(p)`와 `DATA(p[UD])`를 PID 단위로 읽고, 같은 바이트를 내고 받는 코드를 쓴다.
- 읽을 규격
  - RTPS 2.5 Sec. 8.5.1 ~ 8.5.3 (SPDP 개요, SPDPdiscoveredParticipantData Table 8.78, 내장 엔드포인트 Table 8.79 / 8.80, lease로 지우기 8.5.3.3), 8.5.5 (새 참가자와 SEDP 잇기, 지우기. 도메인 / domainTag 검사), 8.4.8.1 (best-effort StatelessWriter의 DATA readerId)
  - RTPS 2.5 Sec. 9.3.2.1 / 9.3.2.3 (Duration_t), 9.3.2.12 (BuiltinEndpointSet_t), 9.3.1.5 (guidPrefix 앞 2바이트 = vendorId), 9.4.2.11.2 Table 9.6 (모르는 PID와 must-understand), 9.6.2 (포트 공식, 기본 멀티캐스트 주소, 기본 주기 30초), 9.6.3.2 (PL_CDR, Table 9.17 / 9.18 / 9.19, key만 싣는 DATA), 9.6.4.8 (KeyHash), 9.6.4.9 (StatusInfo)
- 구현: `crates/mdds-rtps`의 `duration` (와이어 `DurationT`)과 `discovery` (`participant_data`, `spdp`). 골든 테스트 `tests/spdp_captures.rs`. 드라이버 연결: `crates/mdds`의 `udp` (메타트래픽 소켓), `participant` (`Spdp`, `DiscoveryConfig`), 예제 `examples/spdp.rs`. `best_effort_reader`가 내장 writer의 DATA를 받지 않게 한다.
- 미루는 것: SEDP와 잇기 (chapter11. `SpdpEvent::Discovered`가 그 입구), 멀티캐스트 없는 디스커버리와 디스커버리 서버 (chapter19), DDS-Security의 SPDP 확장 (chapter18), 사용자 엔드포인트의 상태 정리 (chapter11, 13), StatusInfo의 일반 의미 (chapter13. 여기서는 D / U 비트만 읽는다), 참가자 메시지 (liveliness, chapter14).

## 틀
1. 왜 필요한가. chapter8은 상대 주소를 직접 적었다. 주소를 모르는 상대를 찾는 일과, 사라진 상대를 아는 일. 비용 (주기적 트래픽, 참가자 수의 제곱. [discovery-scaling.md](../research/discovery-scaling.md)는 단서로만). 1.1 작업 디렉터리.
2. 캡처에서 보기. Lab 9-1: reliable-cyclone-pub의 SPDP 프레임 17 (Cyclone), 18 (Fast DDS), 255 / 263 (떠남)을 PID 단위로 읽고, SPDP만 거른 시각 목록으로 주기를 본다.
3. 규격 읽기. 3.1 SPDP의 모양 (best-effort StatelessWriter, 미리 정한 로케이터, 주기), 3.2 SPDPdiscoveredParticipantData와 PID 표, 3.3 Duration_t, 3.4 모르는 PID와 must-understand, 3.5 도메인과 domainTag, 3.6 lease와 지우기, 3.7 떠남을 알리는 DATA (key만 싣는 DATA와 KeyHash), 3.8 기본 주소와 포트 (공식만. 바인딩은 chapter8).
4. 구현. 4.1 설계 (모듈, 입력과 출력, 공개 API 표, 오류 표). Lab 9-2 (단계마다 테스트). 4.3 설계 메모 (아래 결정의 요약).
5. 벤더와 맞춰 보기. Lab 9-3: 캡처 10개의 SPDP DATA 408개를 읽고 다시 쓰기, lease-expiry 재생. Lab 9-4: 드라이버에 연결하고 실제 벤더와 서로 발견하기 (떠남과 lease 만료. 참고 캡처 `captures/mdds-cyclone-fastdds/`).
6. 두 벤더는 어떻게 하는가. 표 한 장 (주기, 새 참가자 응답, lease 갱신, 떠남의 모양, 모르는 PID, 출처 검사). 함수와 줄 번호는 이 노트의 "확인한 것".
7. 스스로 확인하기 (chapter5, 6과 같다. 연습 문제 대신).

## 결정
- **lease는 그 참가자의 어떤 메시지든 받으면 새로 고친다 (`Spdp::renew_lease`, 드라이버가 받은 메시지마다 부른다). 두 벤더를 따른다 (저자 결정, 2026-11-17).**
  - 규격: Table 8.78은 leaseDuration을 "How long a Participant should be considered alive every time an announcement is received from the Participant"로 정의하고 (`ddsi-rtps-2.5.txt` 6502-6507), Sec. 8.5.3.3은 "not been refreshed for a period longer than their specified leaseDuration"인 항목을 지운다 (6607-6609). 문언으로는 공지만 새로 고친다.
  - 벤더: Cyclone `ddsi_receive.c`의 `ddsi_lease_renew` (ACKNACK 828, HEARTBEAT 1288, GAP 1919, DATA 2356), Fast DDS `MessageReceiver.cpp` 596 -> `ParticipantProxyData.cpp` 1177-1180 -> `PDP.cpp` 1451-1478. lease-expiry 캡처의 Fast DDS는 24.26초 (마지막 메시지 14.26초 + 10초)와 맞고 21.22초 (마지막 공지 + 10초)와 맞지 않는다 (Lab 9-3 재생 테스트).
  - 왜: 상호운용. 공지만 새로 고치는 참가자는 벤더 참가자를 벤더끼리보다 일찍 지운다. Cyclone 기본값 (공지 8초, lease 10초)이면 공지 하나만 잃어도 데이터를 보내는 Cyclone을 지운다.
  - 비용: 규격 문언보다 넓다. SPDP writer가 멈췄지만 다른 트래픽은 계속 보내는 참가자를 살아 있다고 본다.
  - 버린 대안: 규격 문언대로 SPDP 공지만 새로 고치기. 위의 이른 만료 때문이다. 둘을 설정으로 고르기: 쓸 곳이 없다.
- **`mdds-rtps`는 공지 주기와 lease의 기본값을 정하지 않고 `SpdpConfig.resend_period`와 `ParticipantData.lease_duration`으로 받는다.** `ParticipantData::new`의 lease는 PID가 없을 때의 값 {100, 0} (Table 9.19)이다. 규격의 기본 주기는 30초 (Sec. 9.6.2.4). 비교를 위해 본문에 세 값을 나란히 둔다: 규격 30초 / 100초, Cyclone 8초 / 10초, Fast DDS 3초 / 20초.
- **드라이버 (`mdds::DiscoveryConfig`)의 기본값은 lease 10초, 공지 3초다 (저자 결정, 2026-11-28).** 공지 하나를 잃어도 lease 안에 두 번 더 간다 (Sec. 8.5.3.1: 주기는 lease보다 짧아야 한다). lease 10초는 Cyclone의 기본값과 같아, Lab 9-4에서 강제 종료한 mdds를 벤더가 지우기까지 기다리는 시간이 짧다. 버린 대안: 규격의 30초 / 100초 (lab에서 100초를 기다려야 한다), Fast DDS의 3초 / 20초 (lab의 대기가 두 배).
- **처음 보는 참가자에게 곧바로 유니캐스트로 한 번 공지한다 (Sec. 8.5.3.1의 선택 동작).** 메타트래픽 유니캐스트 로케이터로 보낸다. 주기 공지는 미리 정한 로케이터 (`announcement_locators`)로만 보낸다. 발견한 참가자를 목록에 더하는 것 (Sec. 8.5.3.1의 다른 선택)은 하지 않는다. 버린 대안: Cyclone처럼 1초 간격 4번 (재전송 정책이 늘어난다), Fast DDS처럼 주기마다 아는 참가자 모두에게 유니캐스트 (참가자 수만큼 트래픽이 는다. 멀티캐스트가 없는 환경은 chapter19).
- **떠날 때는 Cyclone의 모양 (K 플래그, inlineQos PID_STATUS_INFO = D|U, 페이로드에 PID_PARTICIPANT_GUID 하나)으로 보낸다.** Sec. 9.6.3.2의 key만 싣는 DATA 정의를 그대로 따른다. 받을 때는 Fast DDS의 모양 (페이로드 없음, inlineQos PID_KEY_HASH)도 받는다. KeyHash는 GUID 16바이트 그대로다 (Sec. 9.6.4.8 Step 5.1: key 직렬화가 16바이트 이하). 버린 대안: KeyHash를 함께 싣기. 규격이 요구하지 않고 Cyclone도 싣지 않았다 (reliable-cyclone-pub 255).
- **떠남 (D 또는 U)을 받으면 그 참가자를 곧바로 지운다 (`RemovalReason::Left`).** SPDP 절은 lease로 지우는 것만 적고 (Sec. 8.5.3.3, 8.5.5.2), D / U의 뜻은 StatusInfo 일반 규칙이다 (Sec. 9.6.4.9). 두 벤더도 곧바로 지운다 (확인한 것). 모르는 참가자의 떠남은 아무 일도 아니다.
- **공지 안의 GUID가 메시지를 보낸 참가자 (헤더의 guidPrefix 또는 INFO_SRC)와 다르면 받지 않는다 (`SpdpError::SourceMismatch`).** 규격의 요구는 아니다. Cyclone이 같은 검사를 한다 (`ddsi_handle_spdp`). 캡처의 408개는 모두 같다 (Lab 9-3). 다른 참가자를 대신 알리는 중계 (chapter19, 21)를 다룰 때 다시 본다.
- **mdds의 vendorId는 `02 48`이다 (저자 결정, 2026-11-17).** 메시지 헤더, PID_VENDORID, mdds 참가자 guidPrefix의 앞 2바이트 (Sec. 9.3.1.5)에 쓴다. 상수는 chapter8의 `mdds_rtps::MDDS_VENDOR_ID`다. 배정받지 않은 저자의 값이고, 배정된 값 (지금 {0x01,0x01} ~ {0x01,0x1E})을 빌리지 않는 이유 (상대가 vendorId로 동작을 바꾼다)는 [노트 8](08-best-effort-udp.md)에 있다. 소스로 본, 보낸 쪽 vendorId에 따라 SPDP 처리가 갈리는 곳과 `02 48`이 받는 처리:
  - Cyclone `ddsi_discovery_spdp.c` 478-490: RTI vendorId일 때만 광고하지 않은 참가자 메시지 엔드포인트를 있다고 친다. `02 48`은 알린 BuiltinEndpointSet 그대로다.
  - Cyclone `ddsi_plist.c` 3114-3123: vendorId 첫 바이트가 1이 아니면 벤더 전용 PID를 모두 모르는 것으로 본다. mdds는 벤더 전용 PID를 보내지 않으므로 영향이 없다.
  - Cyclone `ddsi_receive.c` 166-174 (SPDP 밖, chapter10): bitmapBase 0인 ACKNACK를 고쳐 받는 것은 eProsima, RTI, RTI Micro, TwinOaks일 때만이다. `02 48`이 보내면 malformed로 버린다. mdds는 bitmapBase 0을 보내면 안 된다.
  - Fast DDS `ParticipantProxyData.cpp` 559 / 622 / 645: 벤더 전용 PID는 eProsima일 때만 해석한다. 501, 921: SafeDDS 서명 검사는 SafeDDS vendorId일 때만이다. `02 48`은 둘 다 해당하지 않는다. `PDPListener.cpp`, `PDPSimple.cpp`에서 다른 vendorId 분기는 찾지 못했다.
  - Fast DDS `PDPServerListener.cpp` 375: Discovery Server는 eProsima가 아닌 참가자를 받지 않는다 (chapter19).
- **필수 파라미터: PID_PARTICIPANT_GUID, PID_PROTOCOL_VERSION, PID_VENDORID, PID_BUILTIN_ENDPOINT_SET.** Table 9.19에서 기본값이 N/A이거나 비어 있는 것 가운데 mdds가 쓰는 것이다. Cyclone은 GUID와 BUILTIN_ENDPOINT_SET만 요구한다. 로케이터 목록은 비어도 받는다 (defaultUnicastLocatorList는 Table 8.78에서 1..*이지만, 쓰는 곳이 chapter11이라 거기서 검사한다).
- **모르는 PID는 건너뛰고, 모르는 PID에 must-understand 비트 (0x4000)가 있으면 그 DATA를 버린다 (Table 9.6). 벤더 전용 PID (0x8000)는 모두 모르는 것으로 본다.** 같은 번호가 벤더마다 다른 뜻이기 때문이다 (0x8007: Cyclone은 버전 문자열, Fast DDS는 4바이트 값). PID_DOMAIN_TAG (0x4014)는 must-understand 비트가 있으므로 해석한다. 버린 대안: 보낸 쪽 vendorId에 따라 벤더 PID를 해석. mdds가 쓸 벤더 PID가 없다. Fast DDS는 must-understand 비트를 일반 규칙으로 해석하지 않는다 (확인한 것).
- **PID_DOMAIN_ID가 없으면 자기 도메인으로 보고 (Table 9.19), 다르면 무시한다. domainTag도 다르면 무시한다 (Sec. 8.5.5.1).** `ParticipantData.domain_id`는 `Option<u32>`다. 받은 값을 그대로 다시 쓸 수 있어야 골든 테스트가 바이트로 맞는다.
- **와이어 `Duration_t`는 `duration::DurationT { seconds: i32, fraction: u32 }`이고 `qos::Duration`과 변환한다.** 무한대 {0x7fffffff, 0xffffffff} <-> `Infinite`. 나노초 -> 분수는 올림이라 되돌리면 같은 나노초다 (999,999,999 나노초의 분수는 0xfffffffc라 무한대와 겹치지 않는다). 음수 seconds는 `DurationError::Negative`. 2^31초를 넘는 유한 값은 {0x7fffffff, 0xfffffffe}로 줄인다. `types.rs`가 아니라 새 파일에 둔 것은 chapter7 파일과 merge 충돌을 피하려는 것이다. 버린 대안: `Time`을 함께 쓰기 (seconds의 부호가 다르고 무한대 값이 다르다).
- **SPDP DATA는 리틀 엔디안, readerId는 ENTITYID_UNKNOWN (Sec. 8.4.8.1 T4), INFO_TS는 붙이지 않는다.** Fast DDS는 readerId에 SPDP reader (0x000100c7)를 쓰고, Cyclone은 UNKNOWN을 쓴다. 둘 다 받았다 (캡처). INFO_TS는 SPDP 동작 어디에도 쓰이지 않는다.
- **파라미터 순서는 Table 8.78 순이고, 기본값과 같은 선택 파라미터는 쓰지 않는다.** 골든 테스트는 메시지 전체가 아니라 "mdds가 해석하는 파라미터마다 값 바이트가 같다"를 단언한다. 벤더마다 파라미터 순서가 다르고 (Cyclone은 lease가 맨 앞), 해석하지 않는 PID (PROPERTY_LIST, ENTITY_NAME, 벤더 PID)는 mdds가 다시 쓰지 않기 때문이다. 버린 대안: 원래 순서와 모르는 파라미터를 보관해 메시지 전체를 바이트로 맞추기. chapter7의 메시지 왕복 테스트가 이미 하는 일이다.
- **시각은 `core::time::Duration`으로 받는다. 드라이버가 정한 기준 시각부터 흐른 단조 시간이다.** chapter8에는 시각 타입이 없어 그대로 둔다. 드라이버는 `Participant`를 만든 `Instant`부터 잰다.
- **출력은 큐 (`poll_transmit`)와 `handle_timeout`이 돌려주는 이벤트, `next_timeout`이다 (quinn-proto 모양).**
- **공지는 chapter8의 StatelessWriter로 옮기지 않고 메시지 바이트를 직접 만든다 (2026-11-28, chapter8 위로 옮기며 결정).** change가 하나뿐이고 재전송이 없으며, 처음 보는 참가자에게만 한 번 유니캐스트로 보내는 일은 StatelessWriter의 ReaderLocator 목록으로 나타내기 어색하다 (로케이터를 더했다 뺐다 해야 한다). 나가는 바이트는 같다 (readerId UNKNOWN, writerSN은 바뀔 때만 는다). 메시지 감싸기는 `spdp.rs`의 비공개 `data_message`다. 버린 대안: HistoryCache의 change 하나 + 주기마다 `unsent_changes_reset` (Sec. 8.5.3.1의 설명 그대로). 본문 4.3절에 같은 이유를 적었다.
- **드라이버의 SPDP 유니캐스트 포트는 사용자 유니캐스트 포트와 같은 participantId로 함께 bind하고, 하나라도 쓰이고 있으면 다음 번호로 간다 (`udp::bind_unicast`).** 노트 8의 participantId 결정을 넓힌 것이다. SPDP 멀티캐스트 포트 (d0)는 사용자 멀티캐스트처럼 재사용 옵션을 건다. 보내는 소켓은 chapter8과 같이 사용자 유니캐스트 소켓 하나다.
- **드라이버에 스레드를 더하지 않는다.** `take`, `write`, `run_for`가 부르는 `process_pending`이 받은 데이터그램, `handle_timeout`, `poll_transmit`을 처리한다. 기다릴 때는 응용의 시한과 `next_timeout()` 가운데 이른 쪽까지만 기다린다. 비용: 응용이 이 메서드를 부르지 않으면 공지가 멈춘다 (chapter14의 DCPS API에서 다시 본다). 버린 대안: SPDP 전용 타이머 스레드. `Participant`를 스레드 사이에서 나눠야 하고, 이 chapter의 범위를 넘는다.
- **떠남은 `Participant`의 `Drop`에서 보낸다.** 정상 종료하면 응용이 따로 부르지 않아도 나간다. SIGKILL에서는 나가지 않는다 (Lab 9-4 spdp-lease).
- **목적지 로케이터가 UDPv4가 아니면 건너뛰고, 보내기 실패도 건너뛴다.** Fast DDS는 기본 유니캐스트에 kind 0x13 로케이터를 싣는다. 실패한 공지는 다음 주기에 다시 간다.
- **사용자 reader (`BestEffortReader`)는 내장 writer (entityKind 상위 2비트 11)의 DATA를 `NotForThisReader`로 넘긴다 (2026-11-28).** Cyclone은 멀티캐스트 SPDP DATA를 readerId UNKNOWN으로 보내므로 (reliable-cyclone-pub의 `0x000100c2` 멀티캐스트 4개가 모두 readerId 0), SPDP를 함께 받는 드라이버에서 사용자 reader가 SPDP DATA를 샘플로 받는다. chapter8 스냅샷은 그대로 두고 (book.md의 스냅샷 규칙) chapter9 본문 Lab 9-4 3단계에 적었다.
- **Lab 9-4는 mdds 예제 `spdp` (엔드포인트 없이 발견과 지움만 출력)와 벤더 shape_main으로 한다. 참고 캡처는 `docker/capture-spdp-scenario.ts`가 `captures/mdds-cyclone-fastdds/`에 만든다.** 벤더 쪽 근거로 Cyclone은 `Tracing/Category=discovery` 트레이스를, Fast DDS는 (참가자 로그가 없어) mdds로 오던 유니캐스트 공지가 멈춘 시각을 쓴다. 버린 대안: chapter8의 `shapes`에 발견 출력을 더하기. 두 기능이 한 예제에 섞이고, chapter8 Lab 8-3의 출력이 바뀐다.
- **스스로 확인하기를 둔다 (chapter5, 6과 같다).** 캡처 README의 chapter9 질문은 본문 (2.1.6, 3.6, 6절)에서 답한다.

## Lab
| Lab | 하는 일 | 기대 결과 |
|---|---|---|
| 9-1 | reliable-cyclone-pub의 SPDP를 PID 단위로 읽고 주기를 본다 | 17: lease 10초, 0x0000fc3f, 로케이터 4개. 18: lease 20초, 0x00000c3f, 메타트래픽 멀티캐스트 없음, kind 0x13 로케이터. 255: K 플래그, 페이로드에 GUID. 263: 페이로드 없음, PID_KEY_HASH. 주기 Cyclone 8초, Fast DDS 3초 |
| 9-2 | `duration`, `participant_data`, `spdp`를 쓴다 | `cargo test -p mdds-rtps --lib` 통과 (완성본의 chapter9 몫 30개: duration 7, participant_data 10, spdp 13) |
| 9-3 | 캡처 SPDP DATA 408개를 읽고 다시 쓰고, lease-expiry를 재생한다 | `cargo test -p mdds-rtps --test spdp_captures` 6개 통과. 374 / 34, 재생 만료 21.224263초 / 24.260325초 |
| 9-4 | 드라이버에 연결하고 mdds와 두 벤더가 서로 발견한다 | 테스트 추가 4 (mdds-rtps 1, mdds 3). spdp-leave: mdds가 2.17초 Cyclone, 2.27초 Fast DDS 발견, Cyclone 트레이스 `SPDP ST0 ... NEW`와 떠남 1ms 안의 `ST3 ... deleting`, Fast DDS의 7410 유니캐스트가 17.75초 뒤 멈춤. spdp-lease: Cyclone을 20.30초 LeaseExpired (마지막 메시지 10.24초 + 10초), Fast DDS 유니캐스트가 35.77초 뒤 멈춤 (mdds 마지막 27.02초 + 10초 = 37.02초) |

## 확인한 것 (원문, 2026-11-17)
- RTPS 2.5 (`omg-specs/ddsi-rtps-2.5.txt` 행 번호): 8.5.1 SPDP / SEDP는 필수, 소~중규모 (6336-6344), 8.5.3.1 best-effort StatelessWriter, 데이터 하나, 주기는 leaseDuration보다 짧게, 미리 정한 로케이터, 새 참가자에게 추가 공지는 선택, 로케이터 목록 확장도 선택 (6399-6431), Table 8.78 (6450-6516. leaseDuration "every time an announcement is received"), BuiltinEndpointSet 설명 (6523-6534), 8.5.3.3 Table 8.79 / 8.80, HistoryCache key = 참가자 GUID, stale 항목 제거 (6544-6609), Table 8.81 포트 (6611-6631), 8.5.5.1 도메인 / domainTag 검사 (6845-6862), 8.5.5.2 제거 (6926-6961), 8.4.8.1 T4 DATA.readerId := ENTITYID_UNKNOWN (4394, 4471), 9.3.1.5 guidPrefix 앞 2바이트 = vendorId (7861-7891), 9.3.2.1 IDL: DomainId_t unsigned long, Duration_t {long seconds, unsigned long fraction}, DURATION_INFINITE {0x7fffffff, 0xffffffff}, Count_t long, BuiltinEndpointSet_t, BuiltinEndpointQos_t (7904-8050), 9.3.2.3 2.4 이전 판은 Duration_t 표현을 정하지 않았다 (8079-8087), 9.3.2.12 비트 위치 (8190-8227), 9.4.4 벤더는 배정받은 vendorId를 써야 한다 (8990-8992), Table 9.6 (8629-8645), 9.6.2 포트 공식과 기본값, 239.255.0.1, 기본 주기 30초 (9690-9790), 9.6.3.2 PL_CDR, 모르는 PID는 Table 9.6, Table 9.17 guidPrefix 생략, key만 싣는 DATA는 PID_PARTICIPANT_GUID 하나 (9840-9915), Table 9.18 / 9.19 PID 값과 기본값 (PID_DOMAIN_ID 기본은 받는 쪽 도메인, domainTag "", expectsInlineQos FALSE, lease {100, 0}. 9925-10165), 9.6.4.8 KeyHash Step 5.1 (10426-10470), 9.6.4.9 StatusInfo D / U / F (10612-10660).
- DDS 1.4: ParticipantBuiltinTopicData {key, user_data} (`dds-1.4.txt` 7209, 8330-8333).
- 캡처 (tshark 4.6.9): reliable-cyclone-pub 17 (Cyclone SPDP: PID 순서 0x0002, 0x0059, 0x0015, 0x0016, 0x0050, 0x0058, 0x000f, 0x0031, 0x0048, 0x0032, 0x0033, 0x8007, 0x8019. INFO_DST (unknown) + INFO_TS + DATA, readerId UNKNOWN, lease 10초, 0x0000fc3f, 메타트래픽과 기본 유니캐스트 모두 172.28.0.10:44686, 멀티캐스트 239.255.0.1:7400 / 7401), 18 (Fast DDS: 0x0015, 0x0016, 0x8000, 0x000f, 0x0050, 0x8007, 0x0032, 0x0031 x2, 0x0002, 0x0058, 0x0062, 0x0059. RTPS 2.2, readerId 0x000100c7, lease 20초, 0x00000c3f, 메타트래픽 172.28.0.11:7410, 기본 유니캐스트 kind 0x13과 172.28.0.11:7411), 255 / 256 (Cyclone DATA(p[UD]): flags 0x0b, inlineQos PID_STATUS_INFO 0x00000003, 페이로드 PL_CDR_LE에 PID_PARTICIPANT_GUID 하나), 263 / 264 (Fast DDS: flags 0x03, inlineQos PID_KEY_HASH = GUID 16바이트, PID_STATUS_INFO 3, 페이로드 없음, writerSN 2. 공지는 writerSN 1 유지). lease-expiry: Cyclone의 마지막 SPDP 205 (11.224070초, 유니캐스트) / 206 (11.224263초, 멀티캐스트), 마지막 Cyclone 메시지 270 (14.260325초), Fast DDS의 Cyclone 행 유니캐스트 SPDP 274 / 277 / 280 (15.52, 18.52, 21.53초), 283 (24.53초)부터 멀티캐스트만. 10개 캡처의 SPDP DATA 프레임: 공지 374, 떠남 34 (`rtps.param.id == 0x0071`로 나눔).
- Cyclone DDS `f2aaccb4` (`src/core/ddsi/src/`, `git -C ~/practice/cyclonedds show f2aaccb4:<path>`): `ddsi__cfgelems.h` 2179-2184 LeaseDuration 기본 10초, 2123-2131 SPDPInterval 기본 "default", `ddsi_spdp_schedule.c` 739-766 `spdp_intv` (lease < 10초면 4/5, 아니면 lease - 2초, 상한 30초. 그래서 8초), 446-475 `ddsi_spdp_register_participant` (곧바로 한 번 + 100ms 뒤), 483-505 `ddsi_spdp_unregister_participant` -> `ddsi_spdp_force_republish` 810-832 (살아 있는 로케이터 모두로), `ddsi_discovery_spdp.c` 301-324 `respond_to_spdp` (nrepeats 4), 226-264 `ddsi_spdp_directed_xevent_cb` (1초마다), 640-649 (목적지 없는 SPDP에만 응답), 655-666 `ddsi_handle_spdp` (GUID와 RTPS 출처가 다르면 무시), 326-357 `handle_spdp_dead`, 575-588 도메인 검사, GUID와 BUILTIN_ENDPOINT_SET 필수, `ddsi_receive.c` 2350-2356 등 (ACKNACK 828, HEARTBEAT 1288, GAP 1919, DATA 2356에서 `ddsi_lease_renew`), `ddsi_lease.c` 211-262 만료 처리, `ddsi_discovery.c` 340-354 (K 플래그면 key, 아니면 KeyHash로 key 만들기), `ddsi_plist.c` 3062-3071 (모르는 PID 건너뜀), 3431-3436 (must-understand면 plist 전체 실패), 3114-3123 (벤더 PID는 Eclipse / ADLINK vendorId에서만 해석).
- Fast DDS `v3.6.1` (`4e81e8b7`): `include/fastdds/rtps/attributes/RTPSParticipantAttributes.hpp` 228-235 초기 공지 5회 100ms, 271 lease {20,0}, 277 주기 {3,0}, `src/cpp/rtps/builtin/discovery/participant/PDP.cpp` 1480-1492 `set_next_announcement_interval`, `simple/PDPStatelessWriter.cpp` 101-131 (주기마다 고정 로케이터와 매칭된 reader 모두에게), `MessageReceiver.cpp` 596 (메시지마다 `assert_remote_participant_liveliness`), `ParticipantProxyData.cpp` 1177-1180 (`last_received_message_tm_`), `PDP.cpp` 1451-1478 `check_remote_participant_liveliness` (now > 마지막 메시지 + lease면 DROPPED로 지움), `DataMsg.hpp` 44-51 (not-alive change는 inlineQos 플래그가 서고 D / K 플래그가 없다), 153-165 (KEY_HASH, STATUS_INFO), `PDPListener.cpp` 56-188 (떠남은 곧바로 REMOVED), `ParticipantProxyData.cpp` 934-937 (모르는 PID는 `default: break`), 559 / 622 / 645 (벤더 PID는 eProsima vendorId일 때만), `PDPListener.cpp` 288-297 (도메인 다르면 무시, 없으면 받음), `src/cpp/rtps/common/Time_t.cpp` 151-177 (분수는 2^-32 단위).
- 실행 (2026-11-28, Docker Desktop, Mac arm64. Server Version 29.9.3, Kernel 7.0.14-linuxkit): `captures/mdds-cyclone-fastdds/spdp-leave`, `spdp-lease` (스크립트 `docker/capture-spdp-scenario.ts`). 본문 5.2.3의 6단계 명령을 그대로 (`-T`와 `pkill -INT`로) 한 번 더 실행해 grep 결과 세 줄을 확인했다. 캡처 README에 프레임별 흐름이 있다.
- 위 벤더 소스 조사는 sonnet 서브에이전트가 읽고, `spdp_intv`, `ddsi_receive.c`의 lease 갱신, `ddsi_handle_spdp`의 출처 검사, Fast DDS 초기 공지 기본값을 직접 다시 확인했다.

## 확인할 것
- Cyclone이 상대가 먼저 떠난 뒤 종료할 때 `DATA(p[UD])`를 보내지 않는 이유 (reliable-fastdds-pub, best-effort-fastdds-pub, spdp-leave). 소스로 본 바로는 `ddsi_spdp_force_republish`가 멀티캐스트 로케이터 (만료되지 않는 live 로케이터)로도 보내야 한다. 보내는 쪽 큐를 비우기 전에 멈추는지 (`ddsi_xeventq_stop`이 `ddsi_init.c` 1785에서 먼저 불림) 등은 확인하지 못했다. spdp-leave의 discovery 트레이스에는 종료 때의 줄이 없다 (마지막 줄이 mdds를 지운 536.72초). 다른 category (`trace` 등)로 본다. 본문은 관찰만 적었다.
- Fast DDS가 mdds를 지운 시각은 Fast DDS 쪽 출력으로 보지 않았다. mdds의 7410으로 오던 유니캐스트 공지가 멈춘 것으로 판단했다 (Fast DDS는 주기마다 아는 참가자 모두에게 유니캐스트로 공지한다. `PDPStatelessWriter.cpp` 101-131). chapter11에서 매칭이 생기면 Fast DDS의 매칭 해제 출력으로 다시 확인한다.
- Fast DDS가 RTPS 2.2를 알리면서 Duration_t를 2^-32 분수로 쓰는가: Time_t.cpp로는 그렇다. 캡처의 lease는 정수 초라 분수로 구분되지 않는다. 받는 쪽 mdds는 버전과 상관없이 2^-32 분수로 읽는다 (Sec. 9.3.2.3이 이전 판에 대해 주의를 준다).
- Fast DDS의 기본 유니캐스트 로케이터 kind 0x13 (공유 메모리)은 chapter11에서 mdds가 고를 때 걸러야 한다 (UDPv4만 쓴다). 드라이버의 SPDP 송신은 이미 건너뛴다.
- Lab 9-4를 Ubuntu (x86_64)에서 실행하지 않았다. 드라이버 시험 `participants_discover_each_other_and_see_the_other_leave`는 루프백 멀티캐스트를 쓰지 않도록 만들었지만 Linux에서 돌려 보지 않았다.

## 완료 기준
- Lab 9-1을 끝낸 독자가 SPDP DATA의 PID를 ParticipantData의 필드에 대응시키고, 두 벤더의 떠남 DATA가 왜 다른 모양인데 같은 뜻인지 설명할 수 있다.
- `cargo fmt --check`, `cargo clippy --workspace --all-targets -- -D warnings`, `cargo test --workspace` 통과 (2026-11-28, chapter8 위에서 확인).
- 캡처 10개의 SPDP DATA 408개를 모두 읽고, 해석한 파라미터를 다시 써서 바이트가 같다 (확인).
- lease-expiry 재생에서 "어떤 메시지든" 규칙의 만료 시각이 Fast DDS의 관찰 (21.53초 < 만료 <= 24.53초)과 맞는다 (확인).
- Cyclone / Fast DDS가 mdds 참가자를 받아들이고, mdds도 상대 참가자 목록을 유지하며, 떠남과 lease 만료로 지운다 (Lab 9-4, 2026-11-28 확인. Cyclone은 트레이스, Fast DDS는 캡처).
- 코드 스냅샷 `book/09-spdp/code/`에서 위의 검사가 통과한다.

## 진행 기록
- 2026-11-17: chapter7 코드 (`dd0a21f`) 위에 브랜치 `chapter9-spdp`. chapter8과 병렬이라 포트와 메시지 감싸기는 대역 파일로 -> [확인할 것](#확인할-것)
- 2026-11-17: 두 벤더의 SPDP 소스 확인 (주기, 응답, lease 갱신, 떠남, PID 처리) -> [확인한 것](#확인한-것-원문-2026-11-17)
- 2026-11-17: lease는 어떤 메시지든 새로 고친다로 저자 결정 (두 벤더를 따름. 규격 문언보다 넓다는 것을 본문 3.6에 명시) -> [결정](#결정)
- 2026-11-17: mdds vendorId `02 48`로 저자 결정 (근거는 노트 8). SPDP의 vendorId 분기를 두 벤더 소스에서 확인 -> [결정](#결정)
- 2026-11-17: `duration`, `discovery` 구현과 골든 테스트, 본문 초안 -> [본문](../../book/09-spdp/README.md)
- 2026-11-28: 완료한 chapter8 위로 rebase. 대역 파일을 지우고 chapter8의 포트 공식, vendorId를 씀. 참가자 표 key를 `GuidPrefix`로. 공지는 StatelessWriter로 옮기지 않기로 결정 -> [결정](#결정)
- 2026-11-28: 드라이버 연결 (메타트래픽 소켓, `Participant`의 SPDP, 떠남), 사용자 reader가 내장 writer의 DATA를 받지 않게 함, 예제 `spdp` -> [결정](#결정)
- 2026-11-28: Lab 9-4 실행, 두 벤더가 vendorId 02 48의 mdds를 받아들임, 참고 캡처 `captures/mdds-cyclone-fastdds/` -> [본문 5.2](../../book/09-spdp/README.md#52-lab-9-4-드라이버에-연결하고-벤더와-서로-발견하기)
- 2026-11-28: chapter-review 점검 (Lab 9-4의 독자 명령을 그대로 다시 실행, 확인 질문이 본문 3.1, 3.6절로 답해지는지, 이전 / 다음 링크, 스냅샷). 완료 -> [완료 기준](#완료-기준)
