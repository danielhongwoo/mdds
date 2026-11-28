# 저자 노트: Best-effort 전송 + UDP

상태: 완료

[roadmap](../roadmap.md) | chapter: 8 ([목차](../../book/README.md#목차)) | 본문: [book/08-best-effort-udp/README.md](../../book/08-best-effort-udp/README.md)

## 범위
- 질문: chapter7의 메시지를 누가, 언제, 어디로 보내고, 받은 쪽은 무엇을 하는가. best-effort 한 쌍 (StatelessWriter, best-effort reader)과 그 아래의 UDP (포트 공식, participantId, 멀티캐스트 가입)를 만들어, 상대 로케이터를 직접 적은 mdds 프로세스끼리 샘플을 주고받는다.
- 읽을 규격
  - RTPS 2.5: 8.2.2 ~ 8.2.3 (HistoryCache, CacheChange), 8.4.1 ~ 8.4.6 (행동 모듈 개요, **8.4.2 상호운용 요구사항**, 8.4.3 두 참조 구현, 8.4.4 신뢰성 조합), 8.4.7.1 ~ 8.4.7.3 (Writer, StatelessWriter, ReaderLocator), 8.4.8.1 (best-effort StatelessWriter), 8.4.10.1 ~ 8.4.10.2, 8.4.11.1 (best-effort StatelessReader), 8.4.12.1 (best-effort StatefulReader의 T2), 8.4.15.3, 8.4.15.5 (구현 지침), 9.3.1.2 표 9.1 (entityKind), 9.3.1.5 (guidPrefix 앞 2바이트), 9.5 (데이터그램 하나 = 메시지 하나), 9.6.2 (포트 공식, 기본 멀티캐스트 주소)
  - DDS 1.4: 2.2.3.14 RELIABILITY (best-effort도 writer 하나의 샘플 순서는 지킨다)
- 구현: `mdds-rtps`에 `history`, `stateless_writer`, `best_effort_reader`, `port` (I/O-free core). `mdds`에 `udp` (드라이버)와 `participant` (최소 API), 예제 `examples/shapes.rs`.
- 미루는 것: 디스커버리로 상대 로케이터 알기 (9, 11), reliable (10), inline QoS와 expectsInlineQos (11, 13), key 인스턴스, PID_STATUS_INFO, HISTORY / RESOURCE_LIMITS (13), INFO_TS (source timestamp, 13 / 14), DATA_FRAG (15), 메시지 하나에 서브메시지 여러 개 모으기 (8.4.15.3, 15의 성능), UDP 밖의 전송 (20).

## 틀
1. 왜 필요한가. 메시지를 만들 줄 아는 것과 보내는 것의 차이 (행동 모듈), 8.4.2가 정하는 것은 최소한뿐이고 구현은 두 참조 구현 사이에서 고른다는 것, best-effort의 쓰임새와 대가 (DDS 1.4 2.2.3.14), 이 chapter의 범위 (상대 로케이터를 직접 적는다). 1.1 작업 디렉터리.
2. 캡처에서 보기. Lab 8-1 best-effort 사용자 DATA (best-effort-cyclone-pub, best-effort-fastdds-pub): HEARTBEAT / ACKNACK 없음, readerId, INFO_DST, 받는 포트 (7411과 임의 포트).
3. 규격 읽기. 3.1 상호운용 요구사항 (8.4.2), 3.2 HistoryCache와 CacheChange, 3.3 StatelessWriter와 ReaderLocator (T4와 GAP), 3.4 best-effort reader (StatelessReader와 StatefulReader의 T2, DDS의 순서 요구), 3.5 UDP 매핑 (포트 공식 표, participantId, 기본 멀티캐스트 주소, 포트를 함께 쓰는 소켓과 못 쓰는 소켓).
4. 구현. 4.1 설계 (core와 드라이버를 나누는 이유, 모듈 표, 공개 API 표). Lab 8-2 core (단계마다 테스트 표). Lab 8-3 UDP 드라이버와 두 프로세스 (완료 기준). 4.4 설계 메모.
5. 벤더와 맞춰 보기. Lab 8-4 캡처의 best-effort DATA를 reader에 넣기 (`tests/best_effort.rs`). 실시간 상호운용은 디스커버리 뒤 (벤더 reader는 매칭되지 않은 writer의 DATA를 버린다)라고 밝힌다.
6. 두 벤더는 어떻게 하는가. 표 한 장: best-effort writer의 HEARTBEAT / GAP, reader의 순서 검사와 모르는 writer, 포트와 participantId 정하기, 소켓 공유 옵션, 멀티캐스트 bind 주소와 가입 인터페이스.
7. 스스로 확인하기 (chapter6과 같다). 캡처 README의 chapter8 질문은 Lab 8-1과 3.5, 6절에서 답한다.

## 결정
- **core는 `mdds-rtps`, 소켓과 스레드는 `mdds`에만 둔다.** `StatelessWriter::produce_messages`는 `(로케이터, 바이트)` 목록을 돌려주고 `BestEffortReader::receive`는 바이트를 받는다. 왜: 캡처의 데이터그램을 그대로 넣어 시험하고 (Lab 8-4), 중복과 재정렬을 코드 한 줄로 결정적으로 만들 수 있다. 버린 대안: writer가 소켓을 직접 가지기. 시험마다 소켓이 필요하고 손실, 재정렬을 재현할 수 없다.
- **reader는 StatelessReader와 StatefulReader best-effort T2를 섞는다 (Sec. 8.4.3이 허용).** writer 목록 없이 어느 writer의 DATA든 받되, writer마다 받은 가장 큰 번호를 기억해 그 이하는 버린다 (`DataOutcome::Old`). 왜: 이 chapter에는 디스커버리가 없어 writer를 미리 알 수 없고, DDS 1.4 2.2.3.14가 best-effort에서도 writer 하나의 샘플 순서를 지키라고 요구한다 (StatelessReader만으로는 규격 8.4.11.1이 밝히듯 중복과 역순이 생긴다). writer 기록은 첫 DATA에서 만들고 그때 `lost`는 0이다 (늦게 합류한 reader가 앞 번호를 잃었다고 세지 않는다). 버린 대안: StatefulReader처럼 `matched_writer_add`가 있어야만 받기. 상대 GUID를 알려면 디스커버리가 있어야 한다. chapter11이 매칭된 writer만 받도록 바꾼다.
- **reader가 받는 DATA의 조건: readerId가 ENTITYID_UNKNOWN 또는 자기 entityId, Receiver의 destGuidPrefix가 자기 참가자 (INFO_DST), writerSN >= 1, D 플래그.** K 플래그 DATA는 `NoData`로 넘긴다 (chapter13). GAP과 HEARTBEAT는 무시한다 (best-effort reader는 수동적이다. Sec. 8.4.2.3).
- **writer는 best-effort StatelessWriter 참조 구현의 T4를 그대로 한다. HistoryCache에서 빠진 번호는 DATA 앞에 GAP으로 알린다 (Sec. 8.4.8.1.4, 4455-4486행).** 이것은 참조 구현의 동작이지 요구사항이 아니다. 규격은 하나의 구현을 강제하지 않고 8.4.2에 최소 요구사항만 두며, 8.4.7 ~ 8.4.12는 두 참조 구현의 모델이라고 밝힌다 (Sec. 8.4.1, 3467-3482행). 8.4.2.2 (3636-3678행)에서 GAP이 나오는 곳은 ACKNACK에 답하는 reliable writer (3663-3667)와 writer group 정보 (3673-3678)뿐이다. 그래서 GAP을 보내지 않는 두 벤더의 best-effort writer (6절)도 요구사항을 지킨다. 두 벤더가 보내지 않는 이유는 소스에 적혀 있지 않다. 왜 mdds는 보내는가: 참조 구현을 코드로 옮기는 것이 이 책의 방식이고, best-effort reader는 GAP을 무시해도 되므로 (StatelessReader에는 GAP 전이가 없다) 상호운용에 영향이 없다. HistoryCache가 비어 있지 않은 상태에서 늦게 더한 로케이터에서만 생긴다. 버린 대안: 벤더처럼 GAP을 빼기. 보낼 수 있는데 보내지 않을 근거가 규격에 없고, T4를 읽는 독자가 코드에서 같은 모양을 찾을 수 없게 된다.
- **highestSentChangeSN의 처음 값은 0이다.** Sec. 8.4.7.3.2는 SEQUENCE_NUMBER_INVALID라고 적지만 이 상수는 규격 어디에도 정의가 없다 (grep 결과 8.4.7.3과 8.4.7.5의 의사 코드에만 나온다). `unsent_changes_reset` (8.4.7.2.5)이 0으로 되돌리므로 0을 쓴다.
- **메시지 하나에 change 하나 (필요하면 GAP + DATA).** 8.4.15.3의 모으기는 성능 chapter (15)로 미룬다. INFO_TS는 붙이지 않는다 (source timestamp는 13 / 14).
- **CacheChange는 `#[non_exhaustive]`이고 `CacheChange::new`로만 만든다.** instanceHandle, inlineQos, source timestamp를 chapter13에서 더해도 다른 crate가 깨지지 않게 하기 위해서다. `ChangeKind`는 Table 8.2의 네 값을 모두 둔다. writer는 Alive를 D 플래그, 나머지를 K 플래그로 보낸다.
- **HistoryCache는 넣은 순서의 `Vec`이고 change는 (writer GUID, 번호)로 가린다.** reader 쪽에는 여러 writer의 change가 섞인다 (Sec. 8.2.2). 찾기는 선형이다. 크기 제한이 없으므로 `add_change`는 실패하지 않는다 (RESOURCE_LIMITS는 13). `drain`은 규격에 없지만 DataReader의 take + remove_change에 해당한다.
- **HistoryCache에서 무엇을 지울지는 위층이 정한다.** chapter8의 `Participant::write`는 보낸 뒤 마지막 change만 남긴다 (KEEP_LAST 1에 해당). HISTORY QoS는 chapter13.
- **포트 공식은 `mdds-rtps::port::PortMapping` (공개 필드, 기본값 `DEFAULT`)이다.** Sec. 9.6.2.3이 매개변수를 사용자에게 열라고 요구한다. 16비트를 넘으면 `None`. 도메인 번호와 participantId는 u32 (DomainId_t가 unsigned long).
- **participantId는 드라이버가 사용자 유니캐스트 포트를 0부터 bind해 보고 처음 성공한 번호로 정한다.** 유니캐스트 소켓에는 SO_REUSEADDR / SO_REUSEPORT를 걸지 않는다 (걸면 두 참가자가 같은 포트를 열어 bind 실패로 번호를 고를 수 없다). 멀티캐스트 소켓에는 둘 다 건다 (같은 호스트의 참가자가 같은 포트를 쓴다). 상한은 119 (Sec. 9.6.2.3의 "약 120"). chapter9가 메타트래픽 유니캐스트 포트 (d1)를 더하면 두 포트를 같은 participantId로 함께 bind해야 한다. 버린 대안: Fast DDS처럼 participantId는 프로세스 안에서만 고르고 포트가 겹치면 포트만 +2씩 옮기기 (6절). 포트와 participantId가 어긋나 공식으로 상대 포트를 알 수 없게 된다.
- **멀티캐스트 소켓은 INADDR_ANY:포트에 bind하고 설정한 인터페이스 하나에서 가입한다. 보내는 소켓은 유니캐스트 소켓이고 IP_MULTICAST_IF를 그 인터페이스로 둔다.** 두 벤더도 INADDR_ANY에 bind한다 (6절).
- **socket2 (0.6, feature `all`)를 의존성으로 더한다.** std `UdpSocket`은 bind 전에 SO_REUSEADDR / SO_REUSEPORT를 걸 수 없고 IP_MULTICAST_IF가 없다. 버린 대안: libc로 setsockopt를 직접 부르기 (unsafe 코드가 드라이버에 생긴다), std만 쓰기 (같은 호스트의 두 참가자가 멀티캐스트 포트를 함께 쓸 수 없다).
- **mdds의 vendorId는 `02 48`이다 (`mdds_rtps::MDDS_VENDOR_ID`).** 메시지 헤더와 guidPrefix 앞 2바이트 (Sec. 9.3.1.5)에 쓴다. guidPrefix = vendorId 2 + 인터페이스 IPv4 4 + 프로세스 ID 4 + participantId 2. 이 값은 저자가 고른 것이고 OMG가 배정한 것이 아니다. 그래서 ID를 신청해 배정받기 전까지 mdds는 Sec. 9.4.4 (8990-8992행)의 뜻으로 규격을 따르는 구현이 아니다. 배정된 목록 (https://www.dds-foundation.org/dds-rtps-vendor-and-product-ids/, 2026-11-17 확인)은 {0x01,0x01}부터 {0x01,0x1E}까지라 02 48은 지금 어느 것과도 겹치지 않는다. 배정된 ID를 빌려 쓰지 않는 이유: 상대 구현이 vendorId를 보고 동작을 바꾼다. Cyclone `f2aaccb4`의 `ddsi_receive.c` 171은 bitmapBase가 0인 ACKNACK를 eProsima / RTI / TwinOaks에게만 고쳐 받고, `ddsi_plist.c`는 보낸 쪽 vendorId로 벤더 PID 표를 고르며, 여러 경로가 `ddsi_vendor_is_eclipse`일 때만 켜진다. 버린 대안: VENDORID_UNKNOWN {0,0} (정직하지만 캡처와 로그에서 "벤더 없음"과 구별되지 않는다), 배정된 ID 빌려 쓰기 (위 이유). 비용: OMG가 나중에 02 48을 다른 곳에 배정하면 바꿔야 한다. 두 벤더가 이 ID의 참가자를 받아들이는지는 실시간 상호운용 (chapter9, chapter11) 전까지 확인하지 않았다 (확인할 것).
- **사용자 엔드포인트의 entityKind는 key가 있는 writer 0x02, reader 0x07 (Sec. 9.3.1.2 표 9.1). entityKey는 1부터 차례로.** ShapeType에 key가 있다. key 처리 자체는 chapter13.
- **`UdpConfig::interface`의 기본값은 127.0.0.1이고, 컨테이너에서는 `--interface`로 eth0 주소를 준다.** 기본값을 루프백으로 두면 설정 없이 실행한 프로그램의 멀티캐스트가 밖으로 나가지 않는다. 컨테이너에서 빠뜨리면 루프백에서 가입해 다른 컨테이너의 멀티캐스트를 받지 못한다 (2026-11-17 확인, `accepted 0`). 이것을 Lab 8-3의 "실패하면"에 둔다.
- **`ShapeType`은 예제 (`crates/mdds/examples/shapes.rs`)에 손으로 구현해 둔다.** chapter6의 확인할 것을 닫는다. 라이브러리에 두지 않는 이유: 응용의 타입이고, chapter14의 `tools/shape_main`이 자기 것을 가진다.
- **Lab 8-3은 mdds 컨테이너 `mdds1` / `mdds2` / `mdds3` (172.28.0.20 / .21 / .22, bridge `dds-net`)에서 한다.** 이미지는 chapter2의 `mdds/tools`에 예제 `shapes`와 tcpdump, iproute2, procps를 더한 것이고 (`docker/tools/Dockerfile`), 독자는 `--build-arg WORKSPACE=my-code`로 자기 코드를 빌드한다. 세 서비스는 compose profile `mdds`라 이름을 적어야 뜬다 (벤더 이미지 빌드 없이 쓸 수 있게). 참고 캡처는 `docker/capture-mdds-scenario.ts`가 `captures/mdds-mdds/`에 만든다. 왜: 프로젝트 원칙대로 DDS 트래픽이 bridge 안에만 머물고, macOS와 Ubuntu 독자가 같은 결과를 얻고, 컨테이너 안 tcpdump로 캡처할 수 있다. 같은 컨테이너에 구독자 둘을 띄워 participantId 1과 멀티캐스트 포트 공유를, 다른 컨테이너로 bridge를 건너는 멀티캐스트를 함께 본다. 버린 대안: 저장소가 있는 컴퓨터의 루프백에서 실행 (첫 초안). Mac 호스트가 DDS 통신에 참여해 환경 원칙과 어긋나고, Linux의 `lo`에는 MULTICAST 플래그가 없어 (v6.12 `drivers/net/loopback.c` 172) 운영체제마다 절차가 달라지며, 루프백 캡처에는 관리자 권한이 필요하다. 이미지를 새로 만들기 (`mdds/shapes`): 도구 이미지와 베이스, 빌드 방식이 같아 나눌 이유가 약하다. 비용: `WORKSPACE=my-code`로 빌드한 이미지에는 `mcast-check`가 없다 (`my-code`에 `tools/`가 없다).
- **실시간 벤더 상호운용은 이 chapter에서 하지 않는다.** 두 벤더의 reader는 매칭되지 않은 writer의 DATA를 버린다 (6절, 소스로 확인). Lab 8-4는 캡처를 reader에 넣는 것으로 대신한다.
- **스스로 확인하기를 둔다 (연습 문제 대신, chapter5, 6과 같다).**

## Lab
| Lab | 하는 일 | 기대 결과 |
|---|---|---|
| 8-1 | best-effort-cyclone-pub, best-effort-fastdds-pub에서 사용자 writer의 서브메시지를 센다 | Cyclone: 98 프레임 모두 `INFO_TS, DATA`, readerId 0, 받는 포트 7411. Fast DDS: 99 프레임 `INFO_DST, INFO_TS, DATA` (+ 0x80), readerId 0x00000207, 받는 포트 52099. 사용자 HEARTBEAT / ACKNACK 0 |
| 8-2 | `history`, `port`, `stateless_writer`, `best_effort_reader`를 쓴다 | `cargo test -p mdds-rtps --lib` 통과 (완성본은 chapter7의 83에 24를 더한 107: history 4, port 4, writer 8, reader 8) |
| 8-3 | `udp`, `participant`, 예제 `shapes`를 mdds 컨테이너에서: 유니캐스트 (mdds1 sub, mdds2 pub), 멀티캐스트 (mdds1 sub 둘, mdds3 sub, mdds2 pub) | 유니캐스트: 둘 다 participantId 0, sub가 seq 1-3을 받는다. 멀티캐스트: mdds1의 sub가 participantId 0 (7411), 1 (7413), `ip maddr`에 `239.255.0.1 users 2`, sub 셋 모두 `accepted 3, lost 0, old 0` |
| 8-4 | `tests/best_effort.rs`: 캡처의 데이터그램을 reader에 넣는다 | Cyclone 7411의 98개 모두 Accepted (seq 3-100, 첫 값 BLUE 135 134 20). 짝마다 바꾸고 두 번씩 넣으면 Accepted 49 (lost 0이 1, lost 1이 48), Old 147. Fast DDS의 99개는 entityId 0x00000207일 때만 받는다. 52099의 121개 가운데 DATA 111, 받는 것 99, 나머지 12는 내장 reader 앞. mdds-mdds 캡처의 메시지 10개씩은 vendorId 02 48, 디코드 뒤 같은 바이트, 모두 받는다 |

## 확인한 것 (원문, 2026-11-17)
- RTPS 2.5 (`omg-specs/ddsi-rtps-2.5.txt` 행 번호)
  - HistoryCache: 양쪽 역할 (913-932), 연산 new / add_change / remove_change / get_seq_num_min / max (978-1019), add_change는 자원이 모자랄 때만 실패 (987-990). CacheChange 속성 (1029-1053). ChangeKind_t 네 값 (860-864).
  - 8.4.1: writer와 reader가 함께 change를 전파할 책임 (3462-3463), DataWriter가 change를 지우며 RTPS Writer는 그 시점을 정하지 않는다 (3487-3496). 8.4.1.1의 예 (3515-3571)는 규격의 일부가 아니다 (3500-3501).
  - 8.4.2: 다른 벤더 사이에만 적용 (3595-3597), 일반 요구 네 가지 (3603-3634), writer는 순서대로 (3641-3643), inline QoS 요청을 따른다 (3645-3647), 주기 HEARTBEAT와 NACK 응답은 reliable만 (3649-3671), best-effort reader는 완전히 수동적 (3682-3683).
  - 8.4.3: 두 참조 구현, 섞어도 된다 (3742-3753), Stateless는 reader 쪽에서 순서가 어긋난 샘플을 버릴 수 없다 (3745-3748). 8.4.4: BEST_EFFORT writer는 BEST_EFFORT reader하고만 (3763-3768), Stateful writer와 Stateless reader도 통신한다 (3770-3772).
  - Writer 속성과 new_change (3854-3964), nackResponseDelay 기본 200ms (3929-3934). StatelessWriter 속성과 연산 (3970-4041), unsent_changes_reset은 0으로 (4037-4041). ReaderLocator 속성 (4046-4067), 처음 값 SEQUENCE_NUMBER_INVALID (4099-4104), next_unsent_change (4114-4123). SEQUENCE_NUMBER_INVALID의 정의는 없다 (`grep -n SEQUENCE_NUMBER_INVALID`: 4102, 4122, 4143, 4355, 4377뿐).
  - 8.4.8.1 best-effort StatelessWriter: 전이 표 (4405-4418), T4의 GAP과 DATA, readerId UNKNOWN (4455-4485), T5 (4497-4499).
  - Reader 속성, heartbeatResponseDelay 기본 500ms (5202-5268). StatelessReader는 Reader와 같다 (5272-5277). 8.4.11.1 T2: 중복과 역순이 응용에 갈 수 있다 (5648-5656), 의사 코드 (5658-5660). 8.4.11.2 reliable StatelessReader는 없다 (5671-5672). 8.4.12.1 T2의 expected_seq_num과 lost_changes_update (5723-5744), T4 GAP (5759-5764).
  - 8.4.15.1 highestSeqNumSent 하나로 구현 (6203-6211), 8.4.15.3 모으기 (6238-6254), 8.4.15.5 readerId UNKNOWN은 멀티캐스트에 필요 (6263-6267).
  - entityKind 표 9.1 (7766-7783), guidPrefix 앞 2바이트 = vendorId (7872-7885), VENDORID_UNKNOWN = {0, 0} (7921), 9.4.4 vendorId는 배정받은 것을 써야 한다 (8990-8992). 서브메시지는 32비트 경계 (8234). 9.5 데이터그램 하나 = 메시지 하나 (9679-9681).
  - 9.6.2: SPDP 포트 표 9.15 (9699-9711), 같은 노드의 참가자는 participantId가 달라야 하고 0부터 (9713-9721), 사용자 포트 표 9.16 (9736-9745), 기본값 PB 7400, DG 250, PG 2, d0 0, d1 10, d2 1, d3 11 (9757-9764), 약 230 도메인과 노드당 120 참가자 (9766-9767), 구현은 매개변수를 열어야 한다 (9755), 기본 멀티캐스트 239.255.0.1 (9775-9785), SPDP 기본 주기 30초 (9789-9790).
- DDS 1.4 (`dds-1.4.txt`): BEST_EFFORT는 다시 보내지 않아도 되는 경우 (5598-5604), best-effort도 writer 하나의 샘플은 그 순서로 history에 넣고 새 값에서 옛 값으로 바뀌지 않는다 (6145-6148).
- 캡처 (tshark 4.6.9): best-effort-cyclone-pub의 사용자 writer 0x00000202 프레임 98개가 모두 서브메시지 `0x09,0x15` (INFO_TS, DATA), readerId 0x00000000, 목적지 7411, seq 3-100. best-effort-fastdds-pub의 writer 0x00000102 프레임 99개가 모두 `0x0e,0x09,0x15,0x80`, readerId 0x00000207, 목적지 52099. 두 캡처 모두 사용자 writer의 entityId를 단 HEARTBEAT, ACKNACK 없음. lease-expiry의 IGMP: Cyclone (.10) leave 272 (14.30s), 273 (15.09s).
- mdds 실행 (2026-11-17, Docker Desktop, Mac arm64. `docker info`: Server Version 29.9.3, Kernel Version 7.0.14-linuxkit): Lab 8-3의 출력은 본문에 옮긴 그대로다 (스크립트로 실행해 `docker compose exec`에 `-T`를 붙였다. 본문의 명령은 터미널용이라 `-T`가 없다). 참고 캡처 `captures/mdds-mdds/unicast`, `multicast`는 `docker/capture-mdds-scenario.ts`로 만들었다. 이미지 빌드는 `WORKSPACE` 없이와 `WORKSPACE=my-code` (스냅샷처럼 `tools/`를 뺀 워크스페이스) 둘 다 성공했다.
- 벤더 소스 (2026-11-17, GitHub raw로 받은 고정 커밋. Cyclone `f2aaccb4`, Fast DDS `4e81e8b7` (v3.6.1). 행 번호는 그 커밋)
  - Cyclone: 포트 공식 `ddsi_portmapping.c` `ddsi_get_port_int` 20-81, 매개변수 기본값 `ddsi__cfgelems.h` 1793-1837. ParticipantIndex 기본 "default" (2086, 설명 2094-2102: none은 임의 포트를 쓰고 유니캐스트 디스커버리를 불가능하게 한다), `ddsi_init.c` 1083-1099 (모든 인터페이스가 SPDP 멀티캐스트이고 peer가 없으면 none, 아니면 auto), none이면 유니캐스트 포트 0 (`ddsi_portmapping.c` 38-58, OS가 고름), auto는 0부터 MaxAutoParticipantIndex (기본 99)까지 bind를 시도 (`ddsi_init.c` 1432-1467). `ddsrt_setsockreuse` (`src/ddsrt/src/sockets.c` 430-447)는 SO_REUSEPORT (있으면)와 SO_REUSEADDR. `ddsi_udp.c` 606-636: 받는 멀티캐스트 소켓만 reuse, 받는 유니캐스트는 아님, 둘 다 INADDR_ANY에 bind (649-650). 가입은 인터페이스마다 `IP_ADD_MEMBERSHIP` (`ddsi_udp.c` 781-822, `ddsi_mcgroup.c` 196-231). best-effort writer에는 HEARTBEAT 이벤트가 없고 (`ddsi_endpoint.c` 843, 922-927) piggyback도 없다 (`ddsi_transmit.c` 456). GAP을 만드는 곳은 ACKNACK 응답, 재전송, 필터뿐. best-effort proxy writer의 reorder mode는 MONOTONICALLY_INCREASING (`ddsi_proxy_endpoint.c` 253-264), `ddsi_radmin.c` 1932-1934, 1973-1979에서 next_seq보다 작으면 "too old"로 버린다. 모르는 writer의 DATA는 버린다 (`ddsi_receive.c` handle_regular 2340-2348).
  - Fast DDS: `PortParameters.hpp` 33-41 (기본값, offsetd4 = 2는 Discovery Server), 59-98 (공식, 65535를 넘으면 exit). participantID는 프로세스 안의 표에서 고른다 (`RTPSDomain.cpp` 755-790). 다른 프로세스와 포트가 겹치면 participantID는 그대로 두고 포트만 participantIDGain (2)씩 옮긴다 (`RTPSParticipantImpl.cpp` createReceiverResources 1977-2023, applyLocatorAdaptRule 258-272, mutation_tries 기본 100 `RTPSParticipantAttributes.hpp` 391). 사용자 유니캐스트 포트 = 메타트래픽 유니캐스트 + d3 - d1 (`RTPSParticipantImpl.cpp` 664), 기본으로 사용자 멀티캐스트 없음 (665-672). 받는 멀티캐스트 소켓은 SO_REUSEADDR만 (Linux, macOS. SO_REUSEPORT는 QNX만), 유니캐스트는 옵션 없음 (`UDPv4Transport.cpp` 390-433). 화이트리스트가 없으면 0.0.0.0에 bind하고 모든 IPv4 인터페이스에서 가입 (`UDPv4Transport.cpp` 504-524, 550-566). best-effort writer는 StatelessWriter (`RTPSParticipantImpl.cpp` 1273-1311), StatelessWriter.cpp에 HEARTBEAT / GAP 없음. best-effort reader는 StatelessReader (1318-1400), `process_data_msg` 589-710: 매칭된 writer만 (`acceptMsgFrom` 903-924), 이미 알린 번호 이하는 무시 (`thereIsUpperRecordOf` 926-930), HEARTBEAT와 GAP은 아무것도 하지 않는다 (882-901).
  - Linux v6.12: 프로세스가 끝나면 파일을 닫고 (`kernel/exit.c` 934, `fs/file.c` 418), 소켓의 release가 `inet_release` -> `ip_mc_drop_socket` (`net/ipv4/af_inet.c` 424, 주석 "Applications forget to leave groups before exiting") -> `ip_mc_dec_group` (`net/ipv4/igmp.c` 2693-2715), 그룹의 마지막 사용자가 나갈 때만 (`--i->users == 0`, 1687) IGMPv3 상태 변경 보고 (1324-1326, `igmpv3_send_cr`).

## 확인할 것
- Lab 8-3과 `captures/mdds-mdds/`를 Ubuntu (x86_64)에서 실행하지 않았다.
- vendorId 02 48인 참가자를 두 벤더가 받아들이는지 (chapter9의 SPDP, chapter11의 매칭에서 확인).
- Fast DDS의 SO_REUSEADDR만 건 멀티캐스트 소켓을 macOS에서 두 프로세스가 함께 bind할 수 있는지 (BSD에서 INADDR_ANY bind는 SO_REUSEPORT가 필요하다는 것이 일반적인 설명이다 [추정]). mdds는 둘 다 건다.
- Fast DDS의 participantId: 같은 호스트의 두 번째 Fast DDS 프로세스가 participantID 0을 그대로 쓰고 포트만 7412 / 7413으로 옮기는지 실행으로 확인 (소스만 읽었다. 생성자에서 setup_meta_traffic과 setup_user_traffic의 순서도 확인하지 않았다).
- Cyclone의 `ddsi_write_hb_liveliness`는 best-effort writer에서도 liveliness HEARTBEAT를 만들 수 있다 (응용이 assert_liveliness를 부를 때). chapter14에서 본다.
- `StatelessWriter::produce_messages`는 중간에 `Message::encode`가 실패하면 그때까지 만든 메시지를 돌려주지 않고 `Err`로 끝나는데, 앞 change의 highestSentChangeSN은 이미 올라가 있다 (보내지 않은 change를 보낸 것으로 친다). 지금은 실패할 수 있는 입력이 4의 배수가 아닌 페이로드뿐이고 `Participant`는 `to_payload`의 것만 넣으므로 생기지 않는다. 메시지 크기 제한이 생기는 chapter15 (단편화)에서 고친다 (2026-11-28, chapter10을 합치며 확인).
- IGMPv3 leave의 반복 횟수 (lease-expiry의 두 번)는 커널의 robustness 값으로 보인다 [추정]. 본문은 "커널이 보낸다"까지만 쓴다.

## 완료 기준
- 피어 로케이터를 하드코딩한 mdds 프로세스 두 개가 DATA를 주고받는다 (Lab 8-3, 2026-11-17 mdds 컨테이너에서 확인).
- `cargo fmt --check`, `cargo clippy --workspace --all-targets -- -D warnings`, `cargo test --workspace`가 통과한다.
- 캡처의 best-effort 사용자 DATA를 reader에 넣으면 모두 받고, 중복과 재정렬은 버린다 (`tests/best_effort.rs`). mdds끼리의 참고 캡처 (`captures/mdds-mdds/`)가 chapter7의 디코더로 읽히고 같은 바이트로 다시 써진다.
- 코드 스냅샷 `book/08-best-effort-udp/code/`에서 위의 검사가 통과한다.

## 진행 기록
- 2026-11-17: 범위와 결정 (core / 드라이버 경계, 섞은 reader, GAP, participantId 찾기, socket2, vendorId) -> [결정](#결정)
- 2026-11-17: 두 벤더와 Linux의 소스 확인 (best-effort writer / reader, 포트, 소켓 옵션, IGMP leave) -> [확인한 것](#확인한-것-원문-2026-11-17)
- 2026-11-17: `mdds-rtps` (history, port, stateless_writer, best_effort_reader), `mdds` (udp, participant, 예제) 구현, Lab 8-3을 Mac에서 실행 -> [본문](../../book/08-best-effort-udp/README.md)
- 2026-11-17: vendorId를 02 48로 정함, GAP은 참조 구현의 동작이라고 고쳐 씀, Lab 8-3을 mdds 컨테이너로 옮기고 참고 캡처 `captures/mdds-mdds/`를 만듦 -> [결정](#결정)
- 2026-11-28: 완료한 chapter7 위로 rebase. chapter7의 `UnalignedPayload`에 맞춰 테스트 페이로드를 4의 배수로, `read_mdds_capture`를 `read_capture`와 같은 찾기로 바꾸고 코드 스냅샷을 만듦 -> [본문 4.2.3](../../book/08-best-effort-udp/README.md#423-절차)
- 2026-11-28: chapter-review 점검 (규격 인용과 Lab 8-1 출력을 원문과 다시 대조, reliable 캡처의 HEARTBEAT 1개 추가, 말투와 이전 / 다음 링크). 완료 -> [완료 기준](#완료-기준)
