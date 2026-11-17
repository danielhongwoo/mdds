# 저자 노트: RTPS 메시지 계층

상태: 완료

[roadmap](../roadmap.md) | chapter: 7 ([목차](../../book/README.md#목차)) | 본문: [book/07-rtps-messages/README.md](../../book/07-rtps-messages/README.md)

## 범위
- 질문: UDP 데이터그램 하나에 든 바이트는 어떤 구조인가. chapter3, 4에서 Wireshark가 풀어 보여 준 `INFO_TS`, `DATA`, `HEARTBEAT`를 바이트에서 직접 읽고, 같은 바이트를 읽고 쓰는 코드를 만든다. 서브메시지를 언제 보내는지는 다루지 않는다.
- 읽을 규격
  - RTPS 2.5 Sec. 8.3.3 (메시지 구조), 8.3.4 (Receiver, 규칙 8.3.4.1), 8.3.5.4 / 8.3.5.5 (SequenceNumber, SequenceNumberSet), 8.3.6 (헤더의 유효성), 8.3.8 (서브메시지별 내용, 유효성, Receiver 변화)
  - RTPS 2.5 Sec. 9.2 (IDL과 CDR, 비트 표기), 9.3.1 (GUID, EntityId 표 9.1 / 9.2), 9.3.2 (Time_t, Locator_t, SequenceNumber_t), 9.4.1 (4바이트 경계), 9.4.2.6 (SequenceNumberSet), 9.4.2.11 (ParameterList, 표 9.6), 9.4.4 (헤더), 9.4.5.1 (서브메시지 헤더, id, E 플래그, octetsToNextHeader), 9.4.5.3 ~ 9.4.5.13 (서브메시지별 배치)
  - 섹션 지도: [research/rtps-wire.md](../research/rtps-wire.md)
- 구현: `crates/mdds-rtps`의 `types`, `submessage`, `parameter`, `message`, `receiver` 모듈과 fuzz 대상 둘. `mdds-cdr`에 `CdrReader::read_array`.
- 미루는 것: 서브메시지를 언제 보내고 받으면 무엇을 하는가 (8, 10), DATA_FRAG / HEARTBEAT_FRAG / NACK_FRAG (15. 여기서는 모르는 서브메시지로 지나간다), 와이어 `Duration_t`와 디스커버리 PID의 해석 (9, 11), inlineQos의 PID_KEY_HASH / PID_STATUS_INFO의 뜻 (13), INFO_REPLY / INFO_REPLY_IP4와 응답 로케이터 (쓰는 벤더가 캡처에 나올 때), HeaderExtension (RTPS_HE)과 HEARTBEAT / GAP의 그룹 정보 (22), 보안 서브메시지 (18).

## 틀
1. 왜 필요한가. 메시지 하나에 여러 서브메시지를 싣는 이유, 이 형식의 비용 (서브메시지마다 헤더 4바이트, EntityId만 싣고 prefix는 상태로 전하는 간접성). 1.1 작업 디렉터리.
2. 캡처에서 보기. Lab 7-1 메시지 하나를 바이트로 읽기 (reliable-cyclone-pub 50을 따라 읽고, 44의 ACKNACK 비트맵을 읽고, reliable-fastdds-pub 32를 혼자 나눈다).
3. 규격 읽기. 3.1 메시지와 헤더, 3.2 서브메시지 헤더 (id, E 플래그, 길이의 세 경우), 3.3 기본 타입 (GUID, SequenceNumber, SequenceNumberSet, Time, Locator), 3.4 서브메시지 여덟 가지의 배치, 3.5 Receiver, 3.6 ParameterList, 3.7 받는 쪽의 규칙 (모르는 것 건너뛰기, 나머지 무효).
4. 구현. 4.1 설계 (모듈, 요점, 공개 API 표), Lab 7-2 (길이만으로 나누기 -> 기본 타입 -> 고정 필드 서브메시지 -> ParameterList -> DATA -> Receiver. 단계마다 Lab 7-1의 세 프레임으로 확인하고, 오류 변이는 그것을 만드는 단계에 적는다), 4.3 설계 메모.
5. 벤더와 맞춰 보기. Lab 7-3 캡처 전부를 읽고 다시 쓰기, Lab 7-4 fuzz.
6. 두 벤더는 어떻게 하는가.
7. 스스로 확인하기.

## 결정
- **읽기는 구조만 본다. 값의 유효성 (Sec. 8.3.8의 Validity)은 `is_valid()`로 따로 둔다.** `Message::decode`가 거부하는 것은 읽을 수 없는 것뿐이다: 헤더, 길이, 고정 필드 부족, numBits > 256, D와 K 플래그 동시, octetsToInlineQos < 16, inlineQos를 나눌 수 없음. writerSN >= 1, firstSN / lastSN의 관계, bitmapBase >= 1은 `Data::is_valid` 등으로 둔다. 왜: Fast DDS는 bitmapBase 0인 ACKNACK을 보낸다 (캡처 10개에 11개. `0/0`). 규격 문장대로면 무효이고 메시지의 나머지를 버려야 하는데, 이것을 메시지 층에서 정하면 chapter10이 벤더 소스를 보고 고를 여지가 없다. 메시지 층은 손실 없이 읽어 넘기고 판단은 받는 엔드포인트의 상태 머신이 한다. 버린 대안: decode에서 유효성까지 검사. 캡처의 메시지 11개를 읽지 못하고, 재인코딩 테스트가 그 메시지를 건너뛰어야 한다.
- **해석하지 않는 서브메시지는 `Unknown { id, flags, body }`로 바이트를 그대로 둔다.** 규격에 없는 id, 벤더 전용 id (Fast DDS의 0x80), 아직 구현하지 않은 id (DATA_FRAG 0x16, HEARTBEAT_FRAG 0x13, NACK_FRAG, INFO_REPLY)가 모두 이 변이다. 받는 쪽은 길이로 건너뛰고 (Sec. 8.3.4.1 규칙 3), 다시 쓰면 같은 바이트다. chapter15가 단편화 변이를 더하면 그 id가 `Unknown`에서 빠진다.
- **서브메시지는 플래그를 비트가 아니라 뜻으로 가진다 (`endianness`, `final_flag`, `Option`).** 쓰지 않는 비트는 읽을 때 버리고 쓸 때 0이다 (Sec. 9.4.5.1.2). `extraFlags`도 같다. 비용: 쓰지 않는 비트를 1로 보낸 메시지는 다시 쓰면 달라진다. 캡처에는 그런 메시지가 없다 (재인코딩 테스트). 버린 대안: 원래 flags 바이트를 함께 보관. 구조체의 불변식이 둘 (bool과 비트)로 갈린다.
- **`encode`는 구조체에 있는 것만 쓰고 바이트를 더하지 않는다. 4의 배수가 아닌 DATA 페이로드는 `UnalignedPayload` 오류다.** 처음에는 내용을 4의 배수까지 0으로 채웠는데, fuzz가 30초 만에 길이 26인 PAD를 읽고 다시 쓰면 28이 되는 것을 찾았다. 같은 문제가 페이로드에도 있었다 (채운 0이 다음 읽기에서 페이로드가 된다). 끝 패딩은 페이로드를 만드는 쪽 (`mdds_cdr::to_payload`)의 일이다. 버린 대안: 쓸 때 조용히 채우기. 읽기와 쓰기가 서로의 역이 아니게 된다.
- **octetsToNextHeader에는 실제 길이를 쓴다. 0은 내용이 65535바이트를 넘는 마지막 서브메시지에만 쓴다.** 읽을 때는 0을 "메시지 끝까지"로 받는다 (PAD, INFO_TS는 "내용 없음". Sec. 9.4.5.1.3). 캡처의 두 벤더는 0을 쓰지 않는다.
- **내용 뒤에 남는 바이트는 무시한다.** 다음 서브메시지는 늘 헤더의 길이로 찾는다 (규칙 5). HEARTBEAT의 G 플래그 (그룹 정보)나 뒤 버전이 덧붙인 필드를 만나도 고정 필드만 읽고 지나간다. DATA만 예외로, 고정 필드 뒤 전부가 inlineQos와 페이로드다.
- **`Submessages` 반복자는 오류를 한 번 내고 끝난다.** 규격은 읽을 수 없는 서브메시지부터 "나머지"를 무효로 하고 그 앞은 유효로 둔다 (Sec. 8.3.4.1 규칙 1, 2, 6). 받는 쪽의 기본 경로는 `Message::parse` (헤더 + 반복자)이고, `Message::decode`는 전부 읽히는 메시지만 받는 편의 함수다 (테스트와 재인코딩).
- **페이로드와 파라미터 값은 입력을 빌린다 (`&'a [u8]`).** 메시지 층은 복사하지 않는다. 보관이 필요한 쪽 (HistoryCache, chapter8)이 복사한다. 비용: 타입에 수명 매개변수가 붙는다. `CdrReader<'a>`와 같은 방식이다.
- **기본 타입은 mdds-cdr의 `CdrSerialize` / `CdrDeserialize`를 구현한다.** 서브메시지 요소는 CDR을 따른다 (Sec. 9.2.2). 서브메시지 내용은 "내용의 0번 바이트가 기준인 `CdrReader`"로 읽는다. 서브메시지가 4바이트 경계에서 시작하고 (Sec. 9.4.1) 요소가 모두 4바이트 이하로 정렬되므로 기준을 메시지 시작으로 잡은 것과 같다. `SequenceNumberSet`은 CDR이 아니지만 (numBits가 워드 수를 정한다) 같은 trait로 읽고 쓴다.
- **numBits > 256은 `CdrError::BoundExceeded { offset, len, bound }`로 알린다. 이 변이는 mdds-cdr에 더했다.** 규격의 IDL에서 비트맵은 `sequence<long, 8>`이고 (Sec. 9.4.2.6), 상한을 넘는 길이는 CDR 층의 개념이다 (chapter17의 bounded sequence / string도 쓸 수 있다). mdds-cdr의 읽기 함수는 상한을 모르므로 이 오류를 내지 않고, 상한을 아는 `CdrDeserialize` 구현이 낸다 (`InvalidEnum`과 같은 방식). 이에 맞춰 `SubmessageError`의 CDR 오류 변이 이름을 `Truncated`에서 `Element`로 바꿨다 (잘림만 싣지 않으므로). 버린 대안: `UnexpectedEnd`로 알리기 (처음 구현. 바이트가 충분히 남아 있어도 "모자란다"고 말하게 되어 독자 검토에서 지적됐다), SequenceNumberSet에 CDR trait 대신 전용 읽기 함수와 전용 오류 타입 두기 (독자가 볼 오류 타입이 하나 더 늘어난다).
- **`SequenceNumber`는 `i64` newtype이다.** 와이어는 high (int32) 뒤 low (uint32)이고 엔디안이 바뀌어도 순서는 그대로다. `SequenceNumberSet`은 받은 워드를 그대로 보관한다 (numBits 밖의 비트도. 다시 쓸 때 같은 바이트). `Display`는 규격과 캡처 README의 표기 `base/numBits:bits`다.
- **`Time`의 seconds는 `u32`다.** Sec. 9.3.2.1의 IDL은 unsigned long, Sec. 9.4.2.9의 그림은 long이다. 비트는 같으므로 IDL을 따른다. TIME_INVALID가 0xffffffff라는 점도 unsigned와 맞는다.
- **ParameterList는 `(id, 값 바이트)` 목록으로만 나눈다. 값의 해석과 "아는 id인가"의 판단은 쓰는 쪽 (9, 11, 13)이 한다.** 이 chapter는 규칙을 `ParameterId::is_vendor_specific` / `must_understand`와 본문으로 준다. sentinel은 담지 않고 (읽을 때 떼고 쓸 때 길이 0으로 붙인다), PID_PAD는 보통 파라미터로 둔다 (다시 쓸 때 같은 바이트). 길이가 4의 배수가 아니면 오류다 (Sec. 9.4.2.11.1 "always a multiple of four").
- **`Receiver`에는 이 chapter의 서브메시지가 바꾸는 상태만 둔다.** source (version, vendorId, prefix), dest prefix, timestamp (`Option<Time>`이 haveTimestamp와 timestamp를 겸한다). 응답 로케이터 목록 (INFO_REPLY)과 HeaderExtension 항목은 없다. Receiver는 서브메시지를 걸러 내지 않는다. `is_for_local_participant()`만 주고, 버릴지는 엔드포인트로 넘기는 쪽 (chapter8)이 정한다.
- **major 버전이 2가 아니면 거부한다.** 규격이 무효로 정한 것은 "지원하는 것보다 큰 major"뿐이지만 (Sec. 8.3.6.3) 1.x는 형식이 다르다. minor는 보지 않는다 (2.2인 Fast DDS와 2.5인 Cyclone이 서로 통신한다).
- **와이어 `Duration_t`는 chapter9로 넘긴다.** 서브메시지에는 나오지 않고 SPDP의 lease에서 처음 쓰인다 ([노트 9](09-spdp.md)). `Locator`는 목차에 있고 SPDP 페이로드의 값을 "파라미터 값은 자기 0번 바이트부터 정렬을 센다"의 예로 쓰므로 여기 둔다.
- **pcap은 테스트 코드가 직접 읽는다 (`tests/common/mod.rs`. 의존 crate 없음).** 리틀 엔디안 classic pcap, Ethernet, IPv4, UDP만 다루고 IP 단편화를 다시 조립한다 (large-sample의 2198 프레임 가운데 2100개가 IP 조각이다). 프레임 번호는 Wireshark와 같다 (조립한 데이터그램은 마지막 조각의 번호). 버린 대안: pcap crate. 형식이 단순하고, 캡처가 패킷으로 풀리는 과정을 독자가 볼 수 있다.
- **fuzz 대상은 `crates/mdds-rtps/fuzz/` (cargo-fuzz)에 두고 루트 워크스페이스에 넣지 않는다.** nightly가 필요하므로 stable 검사 (fmt, clippy, test)와 분리한다. 시작 입력은 캡처에서 만든다 (`write_fuzz_corpus`, 2KB 이하 메시지 1804개와 디스커버리 ParameterList 415개). corpus와 artifacts는 커밋하지 않는다. 같은 성질의 작은 검사 (모든 길이로 자르기, 바이트 하나씩 뒤집기)를 stable 테스트에도 둔다.
- **Lab 7-2는 모듈 순서가 아니라 "손으로 읽은 것을 코드로 확인하는" 순서로 쓴다.** Lab 7-1의 세 프레임을 hex 상수로 둔 `tests/frames.rs`를 먼저 만들고, 길이만으로 나누는 코드 (헤더, 서브메시지 헤더, `Unknown`, 반복자, `encode`)부터 써서 세 프레임이 Lab 7-1대로 나뉘는지 본다. 그 뒤 서브메시지를 종류별로 더할 때마다 손으로 읽은 값 (`HB 12-12` count 2, `1/1:1`, inline QoS 24바이트, GUID)과 맞춘다. 2단계의 테스트 (나누기와 재인코딩)는 뒤 단계에서도 계속 통과해야 하므로 쓰는 코드의 회귀 검사가 된다. 모든 서브메시지를 `Unknown`으로 읽는 상태에서 2단계 테스트가 통과하는 것을 확인했다. 왜: 독자 검토에서 처음 구성 (types -> parameter -> submessage -> message -> receiver를 다 쓴 뒤 Lab 7-3의 pcap으로 확인)은 실제 바이트와 처음 만나는 자리가 너무 늦고, 구현에 필요한 사실이 테스트 이름 표와 완성 코드에만 있다는 지적을 받았다. 버린 대안: 모듈 순서 그대로 두고 빠진 사실만 보충하기. 독자가 여섯 단계를 쓰는 동안 실행해 볼 것이 합성 값의 단위 테스트뿐이다. 이 결정으로 `tests/captures.rs`의 Receiver 테스트는 `frames.rs`로 옮겼다.
- **독자 검토 (2026-11-17)에서 반영하지 않은 지적은 하나다.** 4.3절에서 저자의 경위 (처음 구현의 PAD 결함을 fuzz가 찾았다)를 모두 빼라는 지적. 문단을 "빠지기 쉬운 함정"으로 고쳐 쓰되 한 문장은 남겼다. Lab 7-4의 fuzz가 실제 결함을 찾는다는 근거가 그 문장뿐이기 때문이다. 그 밖의 지적 (빠진 사실, 16진수 계산 표기, 플래그 글자의 뜻, 규칙 여섯 개의 번호, ACKNACK에서 비트가 0인 번호의 뜻, `write_fuzz_corpus`를 독자가 쓰지 않는 문제, 덜어낼 곳)은 본문과 코드에 반영했다.
- **스스로 확인하기를 둔다 (chapter5, 6과 같다).** 캡처 README의 chapter7 질문 (INFO_DST가 있고 없음)은 Lab 7-1과 3.5절에서 답한다.

## Lab
| Lab | 하는 일 | 기대 결과 |
|---|---|---|
| 7-1 | 메시지 세 개를 바이트로 읽는다 | reliable-cyclone-pub 50: 헤더 20 + INFO_TS 12 + DATA 56 + HEARTBEAT 32 = 120바이트. 44: ACKNACK의 비트맵 워드 `00 00 00 80`이 `1/1:1`. reliable-fastdds-pub 32: INFO_DST, INFO_TS, DATA (inlineQos 24바이트), 0x80 |
| 7-2 | 길이만으로 나누는 코드부터 쓰고 서브메시지를 종류별로 더한다. 단계마다 `tests/frames.rs` (Lab 7-1의 세 프레임)로 확인한다 | `cargo test -p mdds-rtps --lib` 통과 (완성본은 83: qos 28, types 12, parameter 9, submessage 17, message 12, receiver 5), `--test frames` 6개 통과 |
| 7-3 | 캡처 10개의 메시지를 읽고 다시 쓴다 | 2028개 모두 같은 바이트. 프레임 50이 `BLUE 161 156 20`으로 역직렬화된다. `--test captures`는 8개 + 무시 1 (`census`). 완성본은 Lab 7-4의 `write_fuzz_corpus`까지 무시 2 |
| 7-4 | 파서를 fuzz한다 | 독자는 60초. 저자는 1시간 (완료 기준) |

## 규칙 (RTPS 2.5 원문으로 확인함)
- 모르는 서브메시지 ID: 길이로 건너뛴다 (Sec. 8.3.4.1 규칙 3). 모르는 벤더의 벤더 전용 ID (0x80 ~ 0xff)도 같다.
- 모르는 PID: 건너뛴다 (Sec. 9.4.2.11.2 표 9.6).
- must-understand 비트 (0x4000)가 붙은 모르는 PID: 해당 서브메시지를 무시하고 다음 서브메시지로 간다. HeaderExtension 안이면 메시지 전체를 무시한다 (표 9.6).
- 0x8000 이상은 벤더 전용 PID다 (표 9.6). 뜻은 메시지 헤더의 vendorId가 정한다.
- `octetsToInlineQos`는 항상 따른다 (Sec. 9.4.5.4.3).
- 읽을 수 없는 서브메시지 (헤더가 잘림, 길이가 메시지를 넘음, 아는 종류인데 무효)부터 메시지의 나머지는 무효다. 그 앞은 유효하다 (Sec. 8.3.4.1 규칙 1, 2, 6).

## 확인한 것 (원문, 2026-11-17)
- RTPS 2.5 (`ddsi-rtps-2.5.txt`의 행 번호): 헤더 필드와 vendorId 목록의 위치 (Sec. 8.3.3.1, 1616-1672), submessageLength 0의 뜻 (8.3.3.3.3, 1840-1853), Receiver 초기 상태 표 8.17 (1873-1917), 규칙 1 ~ 6과 "Header, HeaderExtension, InfoSource, InfoReply, InfoDestination, InfoTimestamp만 상태를 바꾼다" (1919-1952), SequenceNumber는 1부터 (2020-2030), SequenceNumberSet의 유효 조건 (2043-2060), ParameterList의 제약 (2115-2148), 헤더가 무효인 조건 셋과 Receiver 변화 (8.3.6.3 / 8.3.6.4, 2295-2311), AckNack 유효성 (2526-2530), Data 유효성과 GUID 조합, readerId UNKNOWN의 뜻 (2619-2660), Gap 유효성 (2867-2878), Heartbeat 유효성 (3030-3045), InfoDestination의 상태 변화 (3184-3191), InfoSource (3283-3290), InfoTimestamp (3329-3340), Pad는 늘 유효 (3428-3440).
- RTPS 2.5 PSM: 서브메시지 요소는 CDR (9.2.2, 7690), 비트 표기 (9.2.3, 7693-7713), GuidPrefix / EntityId와 entityKind 표 9.1 (7721-7783), 미리 정한 EntityId 표 9.2 (7785-7818), guidPrefix 앞 2바이트 = vendorId (7873-7889), IDL (Time_t, SequenceNumber_t, Locator_t와 상수. 7904-7955), Time_t는 NTP 형식 (8073-8077), Locator의 IPv4 배치 (8089-8094), 메시지 그림과 "32비트 경계" (9.4.1, 8234), SequenceNumber 그림 (8338-8344), SequenceNumberSet (8346-8427. bit 0이 왼쪽, M = (numBits + 31) / 32, "CDR을 따르지 않는다"), Timestamp 그림은 `long seconds` (8493-8499. IDL 7910과 다르다), ParameterList (8539-8615), 표 9.6 (8629-8645), 헤더 그림 (8974-8988), 서브메시지 헤더와 id 목록 (8998-9055. GAP 줄의 `8x08`은 오타), E 플래그와 쓰지 않는 플래그 (9070-9085), octetsToNextHeader의 세 경우 (9087-9104), ACKNACK (9186-9214), DATA와 플래그, extraFlags, octetsToInlineQos (9216-9289), GAP (9348-9405), HEARTBEAT (9409-9471), INFO_DST (9503-9520), INFO_SRC (9551-9572), INFO_TS (9574-9596), PAD (9598-9613).
- 캡처 (tshark 4.6.9, 2026-11-17)
  - RTPS 메시지 수: best-effort-cyclone-pub 157, best-effort-fastdds-pub 150, dispose-on-exit 276, large-sample 310, lease-expiry 286, partition-mismatch 59, qos-mismatch 59, reliable-cyclone-pub 256, reliable-fastdds-pub 205, xcdr2 270. 합계 2028 (`tshark -r <캡처> -Y rtps | wc -l`).
  - 서브메시지 (id, flags)별 수 (`census` 테스트). Fast DDS (01.0f, 버전 2.2): ACKNACK 0x01 27 / 0x03 456, HEARTBEAT 0x01 93, INFO_TS 508, INFO_DST 737, DATA 0x03 22 / 0x05 288 / 0x07 198, 0x80 1035. Cyclone (01.10, 버전 2.5): ACKNACK 0x01 62 / 0x03 85, HEARTBEAT 0x01 477, INFO_TS 656, INFO_DST 258, DATA 0x05 606 / 0x0b 22, HEARTBEAT_FRAG 196, DATA_FRAG 224. GAP, INFO_SRC, PAD, 빅 엔디안 서브메시지, octetsToNextHeader 0은 없다.
  - reliable-cyclone-pub 50 (120바이트): INFO_TS `09 01 08 00`, DATA `15 05 34 00` (길이 52), HEARTBEAT `07 01 1c 00` (first 12, last 12, count 2). 44 (68바이트): INFO_DST + ACKNACK `06 03 1c 00`, bitmapBase 1, numBits 1, 워드 `00 00 00 80`. reliable-fastdds-pub 32 (188바이트): INFO_DST (Cyclone의 prefix `011097e1a949f1828e72ca97`), INFO_TS (1793200778초, Wireshark 15:19:38.683235218 UTC), DATA `15 07 4c 00` (readerId 0x00000207, writerId 0x00000102, seq 2, PID_KEY_HASH 16바이트), 0x80 `80 01 38 00`. dispose-on-exit 268: DATA flags 0x0b, PID_STATUS_INFO `00 00 00 01`, serializedKey.
  - reliable-cyclone-pub 1 (Fast DDS SPDP): PID 순서 0x0015, 0x0016, 0x8000, 0x000f, 0x0050, 0x8007, 0x0032, 0x0031, 0x0031, 0x0002, 0x0058, 0x0062, 0x0059, sentinel. PID_DEFAULT_UNICAST_LOCATOR 둘 (kind 0x13과 UDPv4 172.28.0.11:7411).
  - 유효성 규칙을 글자대로 적용하면 Fast DDS의 ACKNACK 11개 (`0/0`)만 무효다. DATA, HEARTBEAT는 모두 유효하다.
- fuzz (cargo-fuzz 0.13.2, nightly 1.102.0 2026-11-16, Apple M2 Pro): 첫 30초에 PAD 길이 결함 발견 -> 수정. 수정 뒤 두 대상을 각각 1시간 (`-max_total_time=3600`) 실행해 종료 코드 0, 새 충돌 없음. `message` 345,167,601회 (cov 757), `parameter_list` 467,326,097회 (cov 145). 이 실행 뒤 `crates/`에서 바뀐 것은 `types.rs`의 `Ord` 파생과 `submessage.rs`의 문서 주석 한 곳, 테스트 코드뿐이다 (읽고 쓰는 코드는 같다).
- 독자 검토 반영으로 코드가 바뀐 뒤 (numBits > 256의 오류 변이, `SubmessageError::Element`, `Count`의 위치. 읽고 쓰는 경로는 같다) 두 대상을 다시 120초씩 실행: `message` 11,130,622회, `parameter_list` 18,654,155회, 종료 코드 0, 새 충돌 없음. 이때 Mac이 실행 도중 잠들어 (전원 로그의 Maintenance Sleep 14:59, 15:05, 15:21) `parameter_list`의 첫 두 번 실행이 265초, 862초 걸리고 `slow-unit-` 파일 둘을 남겼다. 그 두 입력은 다시 실행하면 0ms다. `caffeinate -i`를 붙인 실행이 위의 수치다. 본문 Lab 7-4 "실패하면"에 적었다.
- 캡처의 DATA 플래그 (tshark): Fast DDS 0x07 198개는 모두 사용자 writer 0x00000102. Cyclone 0x0b 22개는 `DATA([_D])` 1, `DATA(p[UD])` 14, `DATA(w[UD])` 7. Fast DDS 0x03 22개는 `DATA(p[UD])` 20, `DATA(w[UD])` 2 (페이로드 없이 inlineQos만).

- 두 벤더의 수신 코드 (Cyclone `f2aaccb4` `ddsi_receive.c`, `ddsi_plist.c`. Fast DDS v3.6.1 `MessageReceiver.cpp`, `ParameterList.hpp`): [research/vendor-rtps-messages.md](../research/vendor-rtps-messages.md). 본문 6절의 표는 여기서 옮겼다. 표의 근거 가운데 다음은 소스를 직접 다시 읽어 확인했다 (2026-11-17): Cyclone의 길이 4의 배수 검사와 그 주석 (3064-3090행), 모르는 id의 `default` 분기 (3223-), `validate_Data`의 D / K 검사와 `octetsToInlineQos % 4` (362-376), Fast DDS의 `dest_guid_prefix_` 비교 (459-547), `proc_Submsg_InfoDST`가 UNKNOWN prefix를 무시하는 것 (1297-1302), reader가 없으면 `proc_Submsg_Data`가 false (792-795), `ProtocolVersion_t`의 2.2 / 2.3 (`Types.hpp` 106-119), must-understand를 다루는 코드가 `ParameterList.cpp` / `.hpp`에 없는 것. 나머지 줄 번호는 조사 노트의 것이다.
- 벤더 ID 목록: RTPS 2.5가 적은 `portals.omg.org/dds/dds-rtps-vendor-and-product-ids/`는 `www.dds-foundation.org/dds-rtps-vendor-and-product-ids/`로 넘어간다. `{0x01, 0x0F}` FastRTPS, FastDDS (eProsima), `{0x01, 0x10}` Eclipse Cyclone DDS (Eclipse Foundation) (조사 노트, 2026-11-17).
- INFO_TS의 기준 시점: 규격에는 epoch, 1970, 1900이라는 말이 없다 (본문 검색). 캡처에서 reliable-cyclone-pub 50의 INFO_TS는 1793192032.086226804이고 그 프레임의 pcap 시각은 1793192032.086313 (86마이크로초 뒤), reliable-fastdds-pub 32는 1793200778.683235218과 1793200778.683286 (51마이크로초 뒤)이다. 두 벤더 모두 1970-01-01 UTC부터 센 시각을 싣는다.
- 독자 절차: chapter6의 `code/`를 `my-code/`로 복사해 28개 통과, 완성본으로 바꾼 뒤 본문의 명령 (fmt, clippy, `--lib` 83, `--test captures` 9 + 무시 2, `census`, `write_fuzz_corpus` 1804 / 415, `cargo +nightly fuzz run`)을 `my-code/`에서 실행해 본문의 출력과 같음을 확인했다 (macOS arm64, 2026-11-17). `+nightly`를 빼면 본문의 오류 문구가 나온다.

## 확인할 것
- 두 벤더는 INFO_REPLY를 해석하지 않고 지나간다 (조사 노트 b). INFO_REPLY를 보내는 다른 벤더 (RTI 등)와 통신할 때 응답 로케이터가 필요한지는 그 벤더의 캡처가 생기면 본다.
- mdds는 4의 배수가 아닌 길이의 서브메시지를 그대로 읽는다 (Cyclone은 메시지를 버리고 Fast DDS는 4로 올린다). 더 엄격하게 할지는 chapter12의 상호운용 점검에서 정한다.
- Ubuntu에서 Lab 7-4 (cargo-fuzz)를 실행해 보지 않았다.
- Lab 7-1 준비의 "상세 창에서 `Real-Time Publish-Subscribe Wire Protocol`을 고르면 바이트 창에서 그 바이트가 강조된다"는 Wireshark GUI를 열어 확인하지 않았다 (바이트는 tshark의 `udp.payload`로 확인했다).
- 머지할 때 맞출 것 (다른 브랜치가 dd0a21f에서 갈라진 뒤 chapter7에서 바뀐 것): `Count`의 위치가 `submessage`에서 `types`로 (chapter10 브랜치가 `crate::submessage::Count`를 세 곳에서 가져온다), `SubmessageError::Truncated` -> `Element`, `CdrError::BoundExceeded` 추가, `encode`가 4의 배수가 아닌 페이로드를 채우지 않고 `UnalignedPayload`를 낸다, `GuidPrefix` / `EntityId` / `Guid` / `VendorId`에 `Ord`, `tests/common/mod.rs`의 `read_capture`가 캡처 디렉터리를 위로 올라가며 찾는다.
- chapter6 1.1의 `cp -R book/05-dcps-concepts/code my-code`도 `my-code/`가 이미 있으면 그 안에 `code/`가 한 겹 더 생긴다. chapter7 1.1에는 주의 문장을 넣었다. chapter6에도 같은 문장이 필요하다.
- chapter6 본문은 "엔디안"과 "엔디언"을 섞어 쓴다 (12회, 11회). 이 chapter와 코드 주석은 "엔디안"이다. 하나로 통일할 때 chapter6과 용어 정리를 함께 고친다.
- `Message::encode`가 서브메시지마다 `Vec`을 하나 할당한다. chapter15의 성능 측정에서 다시 본다 ([노트 15](15-fragmentation-perf.md)).

## 완료 기준
- cyclone-fastdds 캡처 전부를 파싱 -> 재인코딩해 바이트가 같다.
- 파서 fuzz 1시간 동안 패닉이 없다.
- 캡처의 사용자 DATA `serializedData`를 mdds-cdr의 `from_payload`로 역직렬화해 chapter6 Lab 6-3의 값과 같다 (end-to-end 테스트. Lab 6-3의 hex 리터럴은 바꾸지 않는다).
- `cargo fmt --check`, `cargo clippy --workspace --all-targets -- -D warnings`, `cargo test --workspace`가 통과하고, 스냅샷 `book/07-rtps-messages/code`에서도 통과한다.

## 진행 기록
- 2026-11-17: `mdds-rtps` 메시지 계층 구현, 캡처 10개 (메시지 2028개) 재인코딩 일치 -> [결정](#결정)
- 2026-11-17: fuzz가 PAD 길이 결함을 찾음. `encode`가 바이트를 더하지 않게 고침 -> [결정](#결정)
- 2026-11-17: 두 벤더의 수신 코드 확인 (must-understand, 길이 4의 배수, INFO_DST에서 규격과 다른 곳) -> [research/vendor-rtps-messages.md](../research/vendor-rtps-messages.md)
- 2026-11-17: 스냅샷 `book/07-rtps-messages/code`, 본문 초안 -> [본문](../../book/07-rtps-messages/README.md)
- 2026-11-17: fuzz 두 대상 각 1시간, 새 충돌 없음. 완료 기준을 모두 채움 -> [확인한 것](#확인한-것-원문-2026-11-17)
- 2026-11-17: 비전문가 독자 관점 검토를 반영. Lab 7-2를 Lab 7-1의 세 프레임으로 단계마다 확인하는 순서로 다시 씀, `tests/frames.rs`, `BoundExceeded`, 스스로 확인하기 3번 해설의 오류 (비트가 0인 번호는 "받았다"가 아니라 "알 수 없음") -> [결정](#결정)
