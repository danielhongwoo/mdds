# 8. Best-effort 전송과 UDP

[목차](../README.md) | 이전: [7 RTPS 메시지](../07-rtps-messages/README.md) | 다음: [9 참가자 디스커버리 (SPDP)](../09-spdp/README.md)

chapter7에서 RTPS 메시지를 바이트로 읽고 쓰는 코드를 만들었다. 이 chapter는 그 메시지를 누가, 언제, 어디로 보내고, 받은 쪽은 무엇을 하는지를 다룬다. 가장 단순한 조합인 best-effort (받았는지 확인하지 않는 전송)의 writer와 reader를 만들고, 그 아래의 UDP (포트 번호를 정하는 공식, participantId, 멀티캐스트 가입)를 붙여, mdds 프로세스끼리 실제로 샘플을 주고받는다.

끝나면 mdds 프로세스 두 개가 UDP로 ShapeType 샘플을 주고받는다. 그 코드는 소켓 없이 시험할 수 있는 프로토콜 코어 (`mdds-rtps`)와 소켓을 다루는 얇은 드라이버 (`mdds`)로 나뉘어 있다.

## 1. 왜 필요한가

메시지를 만들 줄 안다고 통신이 되지는 않는다. writer는 샘플마다 번호를 붙이고, 어느 주소로 보낼지 알고, 이미 보낸 것을 다시 보내지 않아야 한다. reader는 받은 DATA가 자기에게 온 것인지 가리고, 같은 것이 두 번 오거나 순서가 바뀌어 와도 응용 프로그램에 옛 값을 주지 않아야 한다. RTPS 규격은 이것을 행동 모듈 (Behavior Module, RTPS 2.5 Sec. 8.4)로 정한다.

행동 모듈이 모든 구현에 요구하는 것은 많지 않다 (Sec. 8.4.2). 나머지는 규격이 "참조 구현" 두 가지 (Stateless, Stateful)로 보여 주고, 실제 구현은 그 사이에서 메모리, 대역폭, 규모를 저울질해 고른다 (Sec. 8.4.3). 이 chapter는 그 가운데 best-effort만 다룬다. writer가 보내기만 하고 reader가 아무것도 답하지 않으므로 상태가 가장 적다.

best-effort는 빠진 샘플을 다시 보내지 않는다. DDS 규격은 이것을 "새 값이 충분히 자주 생겨서 다시 보내거나 확인할 필요가 없는" 경우를 위한 것으로 설명한다 (DDS 1.4 Sec. 2.2.3의 QoS 표, RELIABILITY 행). 센서 값이나 위치처럼 최신 값이 곧 다음 값으로 덮이는 데이터가 그렇다. 대가는 분명하다. 네트워크에서 잃은 샘플은 그대로 없어지고, writer는 그 사실을 모른다. 명령이나 상태 변경처럼 하나도 빠지면 안 되는 데이터에는 reliable (chapter10)이 맞다. 대신 best-effort에도 지켜야 할 것이 하나 있다. 한 writer의 샘플은 쓴 순서대로 reader의 history에 들어가야 하고, reader가 새 값을 본 뒤에 옛 값을 보아서는 안 된다 (DDS 1.4 Sec. 2.2.3.14). 3.4절과 4절의 reader가 이것을 맡는다.

이 chapter에는 상대를 찾는 디스커버리가 없다. writer가 보낼 곳 (로케이터)은 응용 프로그램이 직접 적는다. 디스커버리가 그것을 대신하는 것은 chapter9 (참가자)와 chapter11 (엔드포인트)이다.

### 1.1 작업 디렉터리

chapter7의 `my-code/`에 이어서 쓴다. chapter7을 건너뛰었으면 프로젝트 디렉터리에서 chapter7의 완성 코드를 복사한다 (`my-code/`의 뜻은 chapter5 1.1).
```bash
cp -R book/07-rtps-messages/code my-code
```
이 chapter는 `my-code/crates/mdds-rtps/src/`에 파일 넷을, `my-code/crates/mdds/`에 드라이버와 예제를, `my-code/crates/mdds-rtps/tests/`에 캡처 기반 테스트 하나를 더한다. 명령은 `my-code/`에서 실행하고, 시작 상태는 `cargo test --workspace`가 chapter7의 테스트로 통과하는 것이다. 이 chapter의 완성 코드는 `book/08-best-effort-udp/code/`에 있고, 자기 코드와 견주어 읽을 때는 프로젝트 디렉터리에서 diff한다.
```bash
diff -r my-code/crates book/08-best-effort-udp/code/crates
```

## 2. 캡처에서 보기

### 2.1 Lab 8-1: best-effort의 사용자 DATA

#### 2.1.1 목표

chapter3의 Lab 3-3에서 본 best-effort 캡처와, 발행자와 구독자를 바꾼 같은 캡처에서 사용자 writer가 보낸 서브메시지만 골라 센다. 사용자 writer와 reader 사이에 DATA 말고는 아무것도 오가지 않는다는 것, 그리고 DATA가 어느 포트로 누구에게 가는지를 확인한다.

#### 2.1.2 준비

[`best-effort-cyclone-pub.pcap`](../../captures/cyclone-fastdds/README.md#best-effort-cyclone-pub) (Cyclone 발행, Fast DDS 구독)과 [`best-effort-fastdds-pub.pcap`](../../captures/cyclone-fastdds/README.md#best-effort-fastdds-pub) (Fast DDS 발행, Cyclone 구독)을 쓴다. 사용자 writer의 entityId는 Cyclone이 `0x00000202`, Fast DDS가 `0x00000102`다. 명령은 프로젝트 디렉터리에서 실행한다 (Wireshark로 같은 필터를 걸어도 된다. 읽는 법은 [wireshark.md](../../docs/environment/wireshark.md)).

#### 2.1.3 절차

1. Cyclone writer가 보낸 프레임마다 서브메시지 ID 목록을 출력하고 종류별로 센다. `0x09`는 INFO_TS, `0x15`는 DATA, `0x07`은 HEARTBEAT, `0x06`은 ACKNACK, `0x0e`는 INFO_DST다 (chapter7).
   ```bash
   tshark -r captures/cyclone-fastdds/best-effort-cyclone-pub.pcap -Y "rtps.sm.wrEntityId == 0x00000202" -T fields -e rtps.sm.id | sort | uniq -c
   ```
2. 같은 필터로 앞의 세 프레임의 목적지, readerId, writerSN을 본다.
   ```bash
   tshark -r captures/cyclone-fastdds/best-effort-cyclone-pub.pcap -Y "rtps.sm.wrEntityId == 0x00000202" -T fields -e frame.number -e ip.dst -e udp.dstport -e rtps.sm.rdEntityId -e rtps.sm.seqNumber | head -3
   ```
3. Fast DDS가 발행한 캡처에서 1, 2를 되풀이한다. 파일 이름을 `best-effort-fastdds-pub.pcap`으로, entityId를 `0x00000102`로 바꾼다.
4. 비교를 위해 reliable 캡처에서 1을 실행한다. 파일 이름만 `reliable-cyclone-pub.pcap`으로 바꾼다.

#### 2.1.4 기대 결과

- 1: `98 0x09,0x15`. Cyclone writer의 98개 프레임이 모두 INFO_TS와 DATA 하나씩이다. HEARTBEAT도, Fast DDS reader가 보낸 ACKNACK도 없다 (ACKNACK에도 writer의 entityId가 실리므로 있었다면 이 필터에 걸렸다).
- 2: 목적지는 `172.28.0.11`의 7411, readerId는 `0x00000000` (ENTITYID_UNKNOWN, 특정 reader를 가리키지 않음), writerSN은 3, 4, 5로 하나씩 는다.
  ```
  35	172.28.0.11	7411	0x00000000	3
  36	172.28.0.11	7411	0x00000000	4
  37	172.28.0.11	7411	0x00000000	5
  ```
- 3: `99 0x0e,0x09,0x15,0x80`. Fast DDS는 DATA 앞에 INFO_DST를 붙이고 (끝의 `0x80`은 chapter4에서 본 Fast DDS 전용 서브메시지), readerId에 Cyclone reader의 entityId `0x00000207`을 적는다. 목적지는 `172.28.0.10`의 52099다. 여기서도 HEARTBEAT와 ACKNACK는 없다.
  ```
  28	172.28.0.10	52099	0x00000207	2
  31	172.28.0.10	52099	0x00000207	3
  34	172.28.0.10	52099	0x00000207	4
  ```
- 4: reliable에서는 같은 writer에 `0x09,0x15,0x07` (DATA 뒤 HEARTBEAT) 89개와 `0x0e,0x06,0x80` (Fast DDS의 ACKNACK) 94개가 보인다. 그 밖에 INFO_DST를 붙인 HEARTBEAT (`0x0e,0x07`) 1개도 있다. best-effort에서 빠진 것이 바로 HEARTBEAT와 ACKNACK다.

#### 2.1.5 확인 질문

- 1의 결과만으로 Fast DDS reader가 받지 못한 DATA가 있었는지 알 수 있는가? writer는 알 수 있는가?

#### 2.1.6 이 chapter에서 답하지 않는 것

- 사용자 seq가 Cyclone은 3부터, Fast DDS는 2부터다. 앞 번호는 왜 오지 않았나 -> chapter10, chapter11
- 구독 로그의 샘플 수 (88건)가 캡처된 DATA (98건)보다 적다 -> chapter13
- 7411은 어떻게 정해졌고 52099는 왜 그런 번호인가 -> 3.5절과 6절

## 3. 규격 읽기

### 3.1 상호운용을 위한 행동 요구사항

RTPS 2.5 Sec. 8.4.2는 다른 벤더의 구현끼리 통신하려면 반드시 지켜야 하는 것을 모았다. 규격은 이 요구사항이 다른 벤더의 구현 사이에만 적용되고, 같은 벤더끼리는 따르지 않아도 된다고 밝힌다. best-effort에 걸리는 것만 추리면 다음과 같다.

| 대상 | 요구 | 규격 |
|---|---|---|
| 모든 엔티티 | RTPS 메시지만 쓴다. 메시지 수신 규칙 (Receiver, chapter7)을 구현한다 | Sec. 8.4.2.1 |
| 모든 엔티티 | 응답을 늦추거나 주기적으로 하는 동작의 시간 값은 사용자가 조정할 수 있어야 한다 | Sec. 8.4.2.1 |
| 모든 엔티티 | SPDP와 SEDP를 구현한다 (chapter9, chapter11) | Sec. 8.4.2.1 |
| writer | HistoryCache에 넣은 순서대로 보낸다 | Sec. 8.4.2.2 |
| writer | reader가 요청하면 inline QoS를 붙인다 (요청은 디스커버리로 온다. chapter11) | Sec. 8.4.2.2 |
| reader | best-effort reader는 받기만 하고 아무것도 보내지 않는다. 아래의 reader 요구사항은 모두 reliable reader의 것이다 | Sec. 8.4.2.3 |

주기적인 HEARTBEAT와 NACK에 대한 응답은 reliable writer만의 요구다 (Sec. 8.4.2.2). Lab 8-1에서 HEARTBEAT와 ACKNACK가 없었던 것은 이 표대로다. 또 best-effort writer는 best-effort reader하고만 짝지어지고, reliable writer는 두 종류의 reader 모두와 짝지어진다 (Sec. 8.4.4). DDS의 RELIABILITY QoS 호환 규칙 (chapter5)과 같은 말이다.

### 3.2 HistoryCache와 CacheChange

writer와 reader는 모두 HistoryCache를 가진다 (Sec. 8.2.2). writer 쪽에서는 아직 필요한 change (보낼 것, 다시 보낼 것)를, reader 쪽에서는 받았지만 응용 프로그램이 아직 가져가지 않은 change를 담는다. reader 쪽에는 여러 writer의 change가 섞인다. HistoryCache는 DDS와 RTPS가 만나는 자리다. DDS DataWriter가 `write`하면 RTPS Writer가 change를 만들고 DataWriter가 HistoryCache에 넣는다 (Sec. 8.4.1.1의 예). 무엇을 언제 지울지는 RTPS Writer가 아니라 DataWriter가 HISTORY QoS와 전달 상태를 보고 정한다 (Sec. 8.4.1). 예를 들어 KEEP_LAST, depth 1이면 새 change가 생길 때 앞의 것을 지워도 된다.

연산은 다섯 개다: new, add_change, remove_change, get_seq_num_min, get_seq_num_max (Sec. 8.2.2.1 ~ 8.2.2.5). change 하나 (CacheChange, Sec. 8.2.3 Table 8.5)는 종류 (kind), 만든 writer의 GUID, writer가 붙인 번호 (sequenceNumber), 값 (data_value), 인스턴스 (instanceHandle), inline QoS를 가진다. 종류는 ALIVE, ALIVE_FILTERED, NOT_ALIVE_DISPOSED, NOT_ALIVE_UNREGISTERED 넷이다 (Sec. 8.2.1.2 Table 8.2). 이 chapter가 보내고 받는 것은 ALIVE (값이 있는 보통의 샘플)뿐이고, 나머지와 인스턴스는 chapter13에서 다룬다.

### 3.3 StatelessWriter와 ReaderLocator

Stateless 참조 구현의 writer는 상대 reader를 하나하나 알지 못한다. 대신 보낼 곳 (ReaderLocator)의 목록을 가지고, 로케이터마다 "어디까지 보냈는가" (highestSentChangeSN) 하나만 기억한다 (Sec. 8.4.7.2, 8.4.7.3). 로케이터 하나가 멀티캐스트 주소면 그 뒤의 reader가 여럿이어도 메시지는 한 번 나간다. 규격은 이 writer가 쓸모 있는 경우로 HistoryCache가 작을 때, best-effort일 때, 멀티캐스트로 많은 reader에게 보낼 때를 든다 (Sec. 8.4.7.2).

best-effort StatelessWriter의 동작은 로케이터마다 상태 둘 (idle, pushing)과 전이 다섯 개다 (Sec. 8.4.8.1 Table 8.63). 핵심은 T4다. 로케이터에 보내지 않은 change가 있는 동안 되풀이한다.
1. 보내지 않은 change 가운데 가장 작은 번호를 고른다 (`next_unsent_change`).
2. 그 번호가 highestSentChangeSN + 1보다 크면 사이의 번호들은 HistoryCache에서 이미 지워진 것이다. 참조 구현은 그 범위를 GAP으로 알린다.
3. change를 DATA로 보낸다. readerId는 ENTITYID_UNKNOWN이다. 이 writer는 로케이터 뒤에 누가 있는지 모르기 때문이다. 멀티캐스트로 보낼 때는 이렇게 해야 하고, 유니캐스트에서도 한 참가자의 reader 여럿에게 메시지 하나로 닿는다 (Sec. 8.4.15.5).
4. highestSentChangeSN을 그 번호로 바꾼다.

보냈다는 것은 보내려고 시도했다는 뜻일 뿐 받았다는 뜻이 아니다 (T3의 설명). 이 동작은 참조 구현이지 모든 구현이 따라야 하는 요구가 아니다 (Sec. 8.4.1). 3.1절의 요구사항 (Sec. 8.4.2.2)에서 GAP이 나오는 곳은 ACKNACK에 답하는 reliable writer와 writer group 정보를 보내는 writer이고, HistoryCache에서 지운 번호를 GAP으로 알리라는 요구는 없다. 그래서 2의 GAP을 보내지 않는 best-effort writer도 규격을 지킨다. 그 밖의 연산은 로케이터 더하기와 빼기 (T1, T5. 디스커버리가 부른다), 그리고 모든 로케이터의 highestSentChangeSN을 0으로 되돌리는 `unsent_changes_reset`이다 (Sec. 8.4.7.2.5). 이것을 주기적으로 부르면 HistoryCache의 change를 계속 다시 보낸다. chapter9의 SPDP 공지가 이 방식이다.

규격에는 작은 빈틈이 하나 있다. ReaderLocator의 처음 highestSentChangeSN을 SEQUENCE_NUMBER_INVALID라고 적었지만 (Sec. 8.4.7.3.2) 이 상수의 값은 규격 어디에도 없다. mdds는 `unsent_changes_reset`과 같은 0을 쓴다. 번호는 1부터이므로 0은 "아무것도 보내지 않았다"는 뜻이 된다.

### 3.4 best-effort reader

Stateless 참조 구현의 reader (StatelessReader)는 어떤 writer도 기억하지 않는다. DATA를 받으면 change를 만들어 HistoryCache에 넣는 것이 전부다 (Sec. 8.4.11.1 T2). 규격은 이 reader의 한계를 직접 적었다. writer마다 받은 가장 큰 번호를 기억하지 않으므로 중복된 change나 순서가 바뀐 change가 응용 프로그램에 갈 수 있다 (Sec. 8.4.11.1.2). 1절에서 본 DDS의 요구 (새 값 뒤에 옛 값을 보지 않는다)를 이것만으로는 지킬 수 없다.

Stateful 참조 구현의 best-effort reader는 writer마다 WriterProxy를 두고, 받은 DATA의 번호가 그 writer에게서 받은 가장 큰 번호보다 클 때만 받는다 (Sec. 8.4.12.1 T2). 더 큰 번호로 건너뛰면 그 사이는 잃은 것으로 기록한다. 이 reader는 디스커버리가 WriterProxy를 만들어 주어야 한다 (T1).

mdds는 둘을 섞는다. 규격은 실제 구현이 두 참조 구현을 섞어도 된다고 하고, Stateless 구현이 순서 검사를 위해 상태를 조금 더 두는 경우를 예로 든다 (Sec. 8.4.3).
- StatelessReader처럼 writer 목록 없이 어느 writer의 DATA든 받는다. 이 chapter에는 디스커버리가 없기 때문이다.
- StatefulReader의 T2처럼 writer마다 받은 가장 큰 번호를 기억하고 그 이하의 번호는 버린다. 기록은 그 writer의 첫 DATA를 받을 때 만든다.

받기 전에는 그 DATA가 이 reader에게 온 것인지 먼저 가린다. 메시지 수신 상태 (chapter7의 Receiver)의 목적지 참가자가 자기 참가자여야 하고 (INFO_DST가 바꾼다), DATA의 readerId가 ENTITYID_UNKNOWN이거나 자기 entityId여야 한다. Lab 8-1의 Fast DDS DATA는 INFO_DST와 readerId로 Cyclone의 reader 하나를 가리켰다.

### 3.5 UDP 위의 RTPS

UDP에서는 데이터그램 하나가 RTPS 메시지 하나다 (Sec. 9.5). 남은 문제는 포트다. 상대가 어느 포트로 받는지 모르면 보낼 수 없고, 같은 호스트의 참가자 둘이 같은 포트를 열려 하면 부딪친다. 규격은 기본 포트를 공식으로 정한다 (Sec. 9.6.2.1 Table 9.15, Sec. 9.6.2.2 Table 9.16).

| 트래픽 | 공식 | 도메인 0, participantId 0 |
|---|---|---|
| 디스커버리 멀티캐스트 (SPDP) | PB + DG * domainId + d0 | 7400 |
| 디스커버리 유니캐스트 | PB + DG * domainId + d1 + PG * participantId | 7410 |
| 사용자 데이터 멀티캐스트 | PB + DG * domainId + d2 | 7401 |
| 사용자 데이터 유니캐스트 | PB + DG * domainId + d3 + PG * participantId | 7411 |

기본값은 PB = 7400, DG = 250, PG = 2, d0 = 0, d1 = 10, d2 = 1, d3 = 11이다 (Sec. 9.6.2.3). 구현은 이 매개변수를 사용자가 바꿀 수 있게 열어 두어야 한다. 기본값으로는 도메인 약 230개, 호스트 하나와 도메인 하나에 참가자 약 120개까지 16비트 포트에 들어간다 (Sec. 9.6.2.3). Lab 8-1의 Fast DDS가 받은 7411은 도메인 0, participantId 0의 사용자 유니캐스트 포트다.

participantId는 같은 호스트, 같은 도메인의 참가자를 가르는 번호다. 참가자마다 달라야 하고, 0부터 하나씩 늘려 쓰는 것이 좋다고 규격은 권한다 (Sec. 9.6.2.1). 그러면 다른 호스트의 참가자를 찾을 때 그 호스트의 participantId 0부터 N-1까지에 해당하는 포트로 알리면 된다. 규격은 번호를 어떻게 고르는지는 정하지 않는다. mdds는 사용자 유니캐스트 포트를 participantId 0부터 차례로 열어 보고 처음 성공한 번호를 쓴다.

멀티캐스트 포트는 공식에 participantId가 없다. 같은 도메인의 참가자는 모두 같은 포트 (7400, 7401)에서 받는다. 디스커버리의 기본 멀티캐스트 주소는 239.255.0.1이고 모든 참가자가 여기로 알리고 여기서 듣는다 (Sec. 9.6.2.4). 사용자 데이터의 멀티캐스트 주소는 규격이 정하지 않았다. mdds는 같은 239.255.0.1의 사용자 포트 (7401)를 쓴다.

그러면 한 호스트에서 두 참가자가 같은 7401을 어떻게 함께 여는가. 운영체제는 보통 이미 쓰이는 포트의 bind를 거부한다. bind 전에 소켓 옵션 SO_REUSEADDR (그리고 Linux와 macOS의 SO_REUSEPORT)를 걸면 같은 포트를 여러 소켓이 함께 열 수 있다. 여기서 유니캐스트와 멀티캐스트가 갈린다.
- 멀티캐스트 소켓에는 이 옵션을 건다. 같은 호스트의 참가자가 모두 같은 포트에서 받아야 하기 때문이다. 같은 그룹에 가입한 소켓은 모두 같은 데이터그램을 받는다 (Lab 8-3에서 확인한다).
- 유니캐스트 소켓에는 걸지 않는다. 걸면 두 번째 참가자도 7411을 열 수 있어 participantId가 겹치고, "bind가 실패하면 다음 번호"라는 방법이 동작하지 않는다.

## 4. 구현

### 4.1 설계

#### 4.1.1 프로토콜 코어와 드라이버를 나누는 이유

chapter7에서 `mdds-rtps`는 소켓, 시계, 스레드를 쓰지 않는 I/O-free core ([용어 정리](../glossary.md#설계))라고 했다. 이 chapter에서 처음으로 그 바깥, 실제로 소켓을 여는 드라이버가 생긴다. 경계는 이렇다.

```mermaid
flowchart LR
  subgraph mdds_rtps["mdds-rtps (I/O-free core)"]
    W[StatelessWriter]
    R[BestEffortReader]
    P[PortMapping]
  end
  subgraph mdds["mdds (driver)"]
    U[UdpTransport]
    PA[Participant]
  end
  APP[app] --> PA
  PA --> W
  PA --> R
  W -- "locator + bytes" --> U
  U -- "bytes" --> R
  P --> U
```

실선은 함수 호출이고, 화살표 위의 글은 넘기는 값이다. writer는 "어느 로케이터로 어떤 바이트를 보내라"를 돌려줄 뿐 보내지 않고, reader는 바이트를 받을 뿐 소켓에서 읽지 않는다. 그래서 코어는 네트워크 없이 시험할 수 있다. Lab 8-4는 캡처의 데이터그램을 그대로 reader에 넣고, 같은 데이터그램을 두 번 넣거나 순서를 바꾸는 것도 코드 한 줄로 한다. 실제 네트워크에서라면 언제 일어날지 모르는 중복과 재정렬을 매번 같은 결과로 재현한다. 대가는 계층이 둘이 되는 것이다. 드라이버가 코어의 출력을 소켓으로 옮기는 코드를 따로 가져야 한다.

#### 4.1.2 모듈과 공개 API

| crate | 모듈 | 하는 일 |
|---|---|---|
| `mdds-rtps` | `history` | `CacheChange`, `ChangeKind`, `HistoryCache` (3.2절) |
| `mdds-rtps` | `stateless_writer` | `StatelessWriter`, `ReaderLocator`, `OutgoingMessage` (3.3절), `MDDS_VENDOR_ID` |
| `mdds-rtps` | `best_effort_reader` | `BestEffortReader`, `DataOutcome` (3.4절) |
| `mdds-rtps` | `port` | `PortMapping`, `DEFAULT_MULTICAST_ADDRESS` (3.5절) |
| `mdds` | `udp` | `UdpTransport`, `UdpConfig`: participantId 찾기, 소켓, 받는 스레드 |
| `mdds` | `participant` | `Participant`: 드라이버와 writer / reader를 잇는 최소 API |

| 항목 | 시그니처 |
|---|---|
| change | `CacheChange { kind, writer_guid, sequence_number, data_value: Vec<u8> }` (`CacheChange::new`로 만든다), `enum ChangeKind { Alive, AliveFiltered, NotAliveDisposed, NotAliveUnregistered }` |
| HistoryCache | `new()`, `add_change(CacheChange)`, `remove_change(Guid, SequenceNumber) -> Option<CacheChange>`, `get_change(Guid, SequenceNumber) -> Option<&CacheChange>`, `seq_num_min() / seq_num_max() -> Option<SequenceNumber>`, `changes()`, `drain()`, `len()`, `is_empty()` |
| writer | `StatelessWriter::new(Guid)`, `guid()`, `new_change(ChangeKind, Vec<u8>) -> CacheChange`, `writer_cache()`, `writer_cache_mut()`, `reader_locator_add(Locator)`, `reader_locator_remove(&Locator)`, `reader_locators() -> &[ReaderLocator]`, `unsent_changes_reset()`, `has_unsent_changes() -> bool`, `produce_messages() -> Result<Vec<OutgoingMessage>, MessageError>` |
| 보낼 것 | `OutgoingMessage { locator: Locator, bytes: Vec<u8> }` |
| reader | `BestEffortReader::new(Guid)`, `guid()`, `reader_cache()`, `reader_cache_mut()`, `highest_received(Guid) -> Option<SequenceNumber>`, `forget_writer(Guid)`, `on_data(&Receiver, &Data) -> DataOutcome`, `receive(&[u8]) -> Result<Vec<DataOutcome>, MessageError>` |
| 받은 결과 | `enum DataOutcome { Accepted { lost: u64 }, NotForThisReader, Old, NoData, Invalid }` |
| 포트 | `PortMapping { port_base, domain_id_gain, participant_id_gain, d0, d1, d2, d3 }`, `PortMapping::DEFAULT`, `spdp_multicast_port(domain)`, `spdp_unicast_port(domain, participant_id)`, `user_multicast_port(domain)`, `user_unicast_port(domain, participant_id)` (모두 `-> Option<u16>`), `DEFAULT_MULTICAST_ADDRESS` |
| 드라이버 | `UdpTransport::open(UdpConfig) -> io::Result<Self>`, `participant_id()`, `unicast_locator()`, `multicast_locator()`, `send(&OutgoingMessage)`, `recv_timeout(Duration)`, `try_recv()` |
| 참가자 | `Participant::new(UdpConfig)`, `create_writer() -> WriterHandle`, `create_reader() -> ReaderHandle`, `add_reader_locator(WriterHandle, Locator)`, `write(WriterHandle, &T) -> io::Result<SequenceNumber>`, `take(ReaderHandle, Duration) -> Vec<Sample<T>>`, `reader_stats(ReaderHandle)` |

`DataOutcome`의 다섯 값은 reader가 DATA 하나에 내리는 판정이다.

| 값 | 언제 |
|---|---|
| `Accepted { lost }` | HistoryCache에 넣었다. `lost`는 같은 writer의 직전 번호와 사이에 빠진 번호의 수 (처음 받은 writer면 0) |
| `NotForThisReader` | INFO_DST가 다른 참가자를 가리키거나, readerId가 UNKNOWN도 이 reader도 아니다 |
| `Old` | 그 writer에게서 받은 가장 큰 번호 이하다. 중복이거나 늦게 온 것이다 |
| `NoData` | 값 (D 플래그) 없이 key만 싣는 DATA다 (chapter13) |
| `Invalid` | writerSN이 1보다 작다. 규격이 유효하지 않다고 정한 서브메시지다 (Sec. 8.3.8.2.3) |

### 4.2 Lab 8-2: 프로토콜 코어

#### 4.2.1 목표

3절의 HistoryCache, 포트 공식, StatelessWriter, best-effort reader를 `my-code/crates/mdds-rtps/src/`에 쓰고 단위 테스트로 확인한다. 소켓은 아직 쓰지 않는다.

#### 4.2.2 준비

1.1절대로 `my-code/`에서 `cargo test -p mdds-rtps`가 chapter7의 테스트로 통과하는 상태다. 새 파일 넷 (`history.rs`, `port.rs`, `stateless_writer.rs`, `best_effort_reader.rs`)을 `lib.rs`에 `pub mod`로 더하고, 4.1.2절의 이름을 `pub use`로 다시 내보낸다.

#### 4.2.3 절차

1. `history.rs`에 `ChangeKind`, `CacheChange`, `HistoryCache`를 쓴다. `HistoryCache`는 넣은 순서의 `Vec<CacheChange>`이고, change는 (writer GUID, 번호)로 찾는다. reader 쪽에 여러 writer의 change가 섞이기 때문이다. 크기 제한이 없으므로 `add_change`는 실패하지 않는다. `CacheChange`에는 `#[non_exhaustive]`를 붙여 다른 crate가 `CacheChange::new`로만 만들게 한다. chapter13에서 필드를 더해도 다른 코드가 깨지지 않는다.

   | 테스트 | 확인하는 것 |
   |---|---|
   | `new_cache_is_empty_and_has_no_min_or_max` | 빈 HistoryCache의 min / max는 `None` |
   | `min_and_max_follow_adds_and_removes` | 1, 2, 3을 넣고 1을 지우면 min이 2 |
   | `changes_are_identified_by_writer_and_number` | 다른 writer의 같은 번호는 다른 change. 같은 writer, 같은 번호는 바꿔 넣는다 |
   | `drain_returns_changes_in_insertion_order_and_empties_the_cache` | 넣은 순서대로 꺼내고 비운다 |
2. `port.rs`에 `PortMapping`을 쓴다. 공식 넷은 하나의 계산을 오프셋과 participantId만 바꿔 부른다. u64로 계산하고 16비트에 들어가지 않으면 `None`이다.
   `crates/mdds-rtps/src/port.rs`
   ```rust
   fn port(&self, domain_id: u32, offset: u16, participant_id: Option<u32>) -> Option<u16> {
       let participant =
           participant_id.map_or(0, |id| u64::from(self.participant_id_gain) * u64::from(id));
       let port = u64::from(self.port_base)
           + u64::from(self.domain_id_gain) * u64::from(domain_id)
           + u64::from(offset)
           + participant;
       u16::try_from(port).ok()
   }
   ```

   | 테스트 | 확인하는 것 |
   |---|---|
   | `domain_zero_ports_match_the_captures` | 도메인 0, participantId 0: 7400, 7410, 7401, 7411 |
   | `participant_id_moves_unicast_ports_by_two` | participantId 1: 7412, 7413 |
   | `domain_id_moves_every_port_by_250` | 도메인 1: 7650, 7661 |
   | `ports_that_do_not_fit_in_16_bits_are_none` | 도메인 232의 SPDP 멀티캐스트는 65400, 233은 `None`. 도메인 232의 사용자 유니캐스트는 participantId 62 (65535)까지 |
3. `stateless_writer.rs`에 `ReaderLocator`와 `StatelessWriter`를 쓴다. `new_change`는 번호를 하나 올려 change를 만들 뿐 HistoryCache에 넣지 않는다 (넣는 것은 DataWriter, 곧 4.3절의 `Participant`다). 핵심은 3.3절의 T4를 그대로 옮긴 `produce_messages`다.
   `crates/mdds-rtps/src/stateless_writer.rs`
   ```rust
   pub fn produce_messages(&mut self) -> Result<Vec<OutgoingMessage>, MessageError> {
       let mut out = Vec::new();
       for index in 0..self.reader_locators.len() {
           while let Some(seq) =
               self.reader_locators[index].next_unsent_change(self.guid, &self.writer_cache)
           {
               let rl = &mut self.reader_locators[index];
               let mut submessages = Vec::with_capacity(2);
               // RTPS 2.5 Sec. 8.4.8.1.4: 다음 change가 highestSent + 1이 아니면 그 사이를 GAP으로.
               if seq.0 > rl.highest_sent_change_sn.0 + 1 {
                   submessages.push(Submessage::Gap(gap(
                       self.guid.entity_id,
                       SequenceNumber(rl.highest_sent_change_sn.0 + 1),
                       seq,
                   )));
               }
               let Some(change) = self.writer_cache.get_change(self.guid, seq) else {
                   unreachable!("next_unsent_change는 HistoryCache에 있는 번호만 돌려준다");
               };
               submessages.push(Submessage::Data(data(change)));
               let bytes = Message {
                   header: header(self.guid),
                   submessages,
               }
               .encode()?;
               out.push(OutgoingMessage {
                   locator: rl.locator,
                   bytes,
               });
               rl.highest_sent_change_sn = seq;
           }
       }
       Ok(out)
   }
   ```
   change 하나에 메시지 하나다. 메시지 헤더의 vendorId는 `MDDS_VENDOR_ID` (`02 48`)다. 벤더 ID는 OMG가 배정하는 값인데 (RTPS 2.5 Sec. 8.3.3.1.3), 02 48은 배정받은 것이 아니라 이 책이 고른 값이다. 지금 배정된 어느 값과도 겹치지 않는다. 다른 벤더의 값을 빌려 쓰지 않는 것은 받는 쪽 구현이 상대의 vendorId를 보고 동작을 바꾸기 때문이다 (예: 벤더 전용 PID를 어느 벤더의 표로 해석할지). DATA는 `Alive`이면 D 플래그 (값), 그 밖이면 K 플래그 (key)로 싣고, GAP의 `gapList`는 bitmapBase가 다음 번호이고 비어 있다 (chapter7: GAP의 대상은 gapStart부터 bitmapBase - 1까지).

   | 테스트 | 확인하는 것 |
   |---|---|
   | `sequence_numbers_start_at_one_and_increase` | 번호는 1, 2, ... |
   | `without_reader_locators_nothing_is_sent` | 로케이터가 없으면 아무것도 보내지 않는다 |
   | `each_change_goes_once_to_each_locator_in_order` | 로케이터 둘에 change 둘이 번호 순서대로 한 번씩. 같은 로케이터를 두 번 더해도 하나. 두 번째 호출은 빈 목록 |
   | `data_carries_the_change_with_reader_id_unknown` | 헤더 (2.5, vendorId, guidPrefix)와 DATA (readerId UNKNOWN, writerId, writerSN 1, 페이로드) |
   | `removed_changes_are_announced_with_a_gap_before_the_next_data` | 1-3을 지운 뒤 더한 로케이터에는 GAP (gapStart 1, bitmapBase 4)과 DATA 4 |
   | `unsent_changes_reset_sends_the_cache_again` | 되돌리면 같은 change를 다시 보낸다 (GAP 없이) |
   | `removed_locator_gets_nothing` | 뺀 로케이터에는 보내지 않는다 |
   | `non_alive_change_is_sent_with_the_key_flag` | `NotAliveDisposed`는 K 플래그 |
4. `best_effort_reader.rs`에 `DataOutcome`과 `BestEffortReader`를 쓴다. writer마다 받은 가장 큰 번호는 `HashMap<Guid, SequenceNumber>`에 둔다. 판정은 3.4절의 순서 그대로다.
   `crates/mdds-rtps/src/best_effort_reader.rs`
   ```rust
   pub fn on_data(&mut self, receiver: &Receiver, data: &Data<'_>) -> DataOutcome {
       if !data.is_valid() {
           return DataOutcome::Invalid;
       }
       if !receiver.is_for_local_participant()
           || (data.reader_id != EntityId::UNKNOWN && data.reader_id != self.guid.entity_id)
       {
           return DataOutcome::NotForThisReader;
       }
       let Some(SerializedPayload::Data(payload)) = data.payload else {
           return DataOutcome::NoData;
       };
       let writer = receiver.source_guid(data.writer_id);
       let seq = data.writer_sn;
       let lost = match self.highest_received.get(&writer) {
           // RTPS 2.5 Sec. 8.4.12.1.2: expected_seq_num = available_changes_max() + 1.
           // 이보다 작으면 버린다.
           Some(highest) if seq <= *highest => return DataOutcome::Old,
           Some(highest) => (seq.0 - highest.0 - 1) as u64,
           None => 0,
       };
       self.highest_received.insert(writer, seq);
       self.reader_cache.add_change(CacheChange::new(
           ChangeKind::Alive,
           writer,
           seq,
           payload.to_vec(),
       ));
       DataOutcome::Accepted { lost }
   }
   ```
   `receive`는 메시지 하나를 chapter7의 `Message::parse`로 읽으며 `Receiver`에 INFO_* 서브메시지를 반영하고, DATA마다 `on_data`를 부른다. HEARTBEAT와 GAP은 무시한다. DATA의 페이로드는 길이가 4의 배수여야 쓸 수 있다. 서브메시지는 4바이트 경계에서 시작하므로 (Sec. 9.4.1) chapter7의 `encode`는 그렇지 않은 페이로드를 `UnalignedPayload`로 거절한다 (chapter7 4.3절). 실제 샘플은 chapter6의 `to_payload`가 끝을 채워 늘 맞으므로, 테스트에서 손으로 만드는 페이로드도 4의 배수 길이로 둔다.

   | 테스트 | 확인하는 것 |
   |---|---|
   | `data_goes_into_the_reader_cache_with_the_writer_guid` | 헤더의 guidPrefix와 writerId로 writer GUID를 만든다 |
   | `duplicates_and_out_of_order_changes_are_dropped` | 5, 5, 4, 6 -> 받음, Old, Old, 받음 |
   | `a_jump_in_sequence_numbers_counts_lost_changes` | 1 뒤의 4는 `lost: 2`. 그 뒤의 2는 Old |
   | `writers_are_tracked_separately` | 다른 writer의 1은 받는다 |
   | `forgetting_a_writer_accepts_its_numbers_again` | `forget_writer` 뒤에는 처음 받는 것으로 본다 |
   | `data_for_another_reader_or_participant_is_not_taken` | readerId와 INFO_DST로 가린다 |
   | `invalid_and_key_only_data_are_not_taken` | writerSN 0은 Invalid, K 플래그는 NoData |
   | `what_a_stateless_writer_sends_is_received` | writer가 만든 메시지를 reader에 넣으면 세 값이 순서대로 |
5. `my-code/`에서 검사를 실행한다.
   ```bash
   cargo fmt --check && cargo clippy --workspace --all-targets -- -D warnings && cargo test -p mdds-rtps --lib
   ```

#### 4.2.4 기대 결과

단위 테스트가 모두 통과한다. 완성본은 107개로, chapter7의 83개에 이 chapter의 24개 (history 4, port 4, writer 8, reader 8)가 더해진 것이다. 테스트 수가 같을 필요는 없고 표의 항목이 있는지만 본다.

#### 4.2.5 확인 질문

- writer의 HistoryCache에 1 ~ 5가 있고 로케이터 A의 highestSentChangeSN이 2일 때 DataWriter가 3과 4를 지웠다. 다음 `produce_messages`는 A에 무엇을 보내는가?
- 같은 reader에 seq 7, 9, 8, 10이 차례로 오면 각각의 `DataOutcome`은 무엇인가?

#### 4.2.6 실패하면

- `produce_messages`에서 `rl`을 잡은 채 `self.writer_cache`를 읽으면 빌림 검사기가 막을 것 같지만, 서로 다른 필드라서 된다. `self.next_unsent_change(...)`처럼 `self` 전체를 빌리는 메서드로 만들면 막힌다. 로케이터의 메서드가 HistoryCache를 인자로 받게 한다.
- `produce_messages`나 테스트의 메시지 만들기가 `UnalignedPayload`로 실패하면 테스트의 페이로드 길이가 4의 배수가 아닌 것이다 (4.2.3의 4단계).
- `lost` 계산에서 `seq.0 - highest.0 - 1`은 `seq > highest`일 때만 계산한다. 순서를 바꾸면 음수가 `u64`로 바뀌어 아주 큰 수가 된다.

### 4.3 Lab 8-3: UDP 드라이버와 두 프로세스

#### 4.3.1 목표

`mdds` crate에 UDP 드라이버를 쓰고, 상대 로케이터를 직접 적은 mdds 프로세스끼리 컨테이너 사이에서 샘플을 주고받는다. 유니캐스트 한 번, 멀티캐스트 한 번이다. 같은 컨테이너의 두 번째 참가자가 participantId 1을 갖는 것과, 두 구독자가 같은 멀티캐스트 포트를 함께 쓰는 것을 본다.

#### 4.3.2 준비

Lab 8-2를 마친 `my-code/`다. `crates/mdds/Cargo.toml`에 의존성을 더한다. socket2는 bind 전에 SO_REUSEADDR / SO_REUSEPORT를 걸고 멀티캐스트를 보낼 인터페이스 (IP_MULTICAST_IF)를 정하기 위해서다. 표준 라이브러리의 `UdpSocket`은 이 둘을 열어 두지 않는다.
```toml
[dependencies]
mdds-cdr = { path = "../mdds-cdr" }
mdds-rtps = { path = "../mdds-rtps" }
socket2 = { version = "0.6", features = ["all"] }
```
mdds 프로세스는 chapter1의 벤더 컨테이너와 같은 bridge `dds-net`에 붙은 mdds 컨테이너 셋에서 실행한다: `mdds1` (172.28.0.20), `mdds2` (172.28.0.21), `mdds3` (172.28.0.22). 벤더 컨테이너처럼 대기만 하고, 명령은 `docker compose exec`로 실행한다 ([docker/README.md](../../docker/README.md#4-mdds-컨테이너-chapter8부터)). 이 컴퓨터에서 바로 실행하지 않는 이유는 둘이다. DDS 트래픽이 컨테이너 사이의 bridge 안에만 머물고 (chapter1), macOS와 Ubuntu에서 같은 결과가 나온다. 컨테이너 안에서 tcpdump로 캡처할 수도 있다.

컨테이너의 이미지 `mdds/tools`는 chapter2의 `mcast-check`를 담은 그 이미지이고, 이 chapter부터 예제 `shapes`도 함께 빌드해 담는다. 독자의 코드로 빌드하려면 `docker/`에서 빌드 인자로 작업 디렉터리를 준다. 코드를 고칠 때마다 다시 빌드하고 컨테이너를 다시 만든다.
```bash
docker compose build --build-arg WORKSPACE=my-code tools
docker compose up -d --force-recreate mdds1 mdds2 mdds3
```
`my-code`에는 `tools/`가 없으므로 이렇게 빌드한 이미지에는 `mcast-check`가 빠진다. chapter2의 도구가 다시 필요하면 빌드 인자 없이 빌드한다 (저장소의 `crates/`와 `tools/`로 빌드한다).

#### 4.3.3 절차

1. `crates/mdds/src/udp.rs`에 `UdpConfig`와 `UdpTransport`를 쓴다. participantId는 사용자 유니캐스트 포트를 0부터 bind해 보고 정한다. 이 소켓에는 재사용 옵션을 걸지 않는다 (3.5절).
   `crates/mdds/src/udp.rs`
   ```rust
   fn bind_unicast(config: &UdpConfig) -> io::Result<(u32, u16, Socket)> {
       for participant_id in 0..=config.max_participant_id {
           let port = config
               .ports
               .user_unicast_port(config.domain_id, participant_id)
               .ok_or_else(|| port_overflow(config.domain_id))?;
           let socket = Socket::new(Domain::IPV4, Type::DGRAM, Some(Protocol::UDP))?;
           match socket.bind(&SockAddr::from(SocketAddrV4::new(Ipv4Addr::UNSPECIFIED, port))) {
               Ok(()) => return Ok((participant_id, port, socket)),
               Err(e) if e.kind() == io::ErrorKind::AddrInUse => continue,
               Err(e) => return Err(e),
           }
       }
       // ... participantId 0..=max가 모두 쓰이고 있다는 AddrInUse 오류
   }
   ```
   멀티캐스트 소켓은 반대로 bind 전에 두 옵션을 걸고, 모든 주소 (0.0.0.0)의 사용자 멀티캐스트 포트에 bind한 뒤 `interface`에서 그룹에 가입한다.
   ```rust
   fn bind_multicast(group: Ipv4Addr, port: u16, interface: Ipv4Addr) -> io::Result<UdpSocket> {
       let socket = Socket::new(Domain::IPV4, Type::DGRAM, Some(Protocol::UDP))?;
       socket.set_reuse_address(true)?;
       socket.set_reuse_port(true)?;
       socket.bind(&SockAddr::from(SocketAddrV4::new(Ipv4Addr::UNSPECIFIED, port)))?;
       socket.join_multicast_v4(&group, &interface)?;
       Ok(socket.into())
   }
   ```
   보내기는 유니캐스트 소켓 하나로 한다. 이 소켓에 IP_MULTICAST_IF를 `interface`로, multicast loopback ([용어 정리](../glossary.md#네트워크))을 활성화한다. 같은 호스트의 다른 참가자도 멀티캐스트를 받게 하기 위해서다. 받기는 소켓마다 스레드 하나가 `recv_from`으로 받아 채널에 넣고, `recv_timeout`이 채널에서 꺼낸다. 스레드는 소켓의 읽기 timeout (100ms)마다 멈출 때인지 확인한다.

   | 테스트 | 확인하는 것 |
   |---|---|
   | `second_participant_on_the_same_host_gets_the_next_participant_id` | 같은 도메인의 두 번째 참가자는 participantId가 하나 크고 유니캐스트 포트가 2 크다. 멀티캐스트 포트는 같다 |
   | `exhausted_participant_ids_are_an_error` | 상한까지 모두 쓰이면 `AddrInUse` |
   | `unicast_message_arrives` | 한 참가자가 보낸 데이터그램이 다른 참가자의 유니캐스트 로케이터에 도착한다 |

   테스트는 이 컴퓨터에서 `cargo test`로 실행하고 도메인 201 ~ 204를 쓴다. 같은 컴퓨터에서 실행 중인 다른 DDS 프로그램 (도메인 0)이나 다른 테스트와 포트가 겹치지 않게 하기 위해서다.
2. `crates/mdds/src/participant.rs`에 `Participant`를 쓴다. 디스커버리 대신 응용 프로그램이 로케이터를 넣는 최소 API다. 엔티티는 번호 (`WriterHandle`, `ReaderHandle`)로 가리킨다.
   - guidPrefix는 vendorId 2바이트 (규격은 앞 2바이트가 vendorId여야 한다고 정한다. Sec. 9.3.1.5), 인터페이스 IPv4 주소 4바이트, 프로세스 ID 4바이트, participantId 2바이트다. 나머지 10바이트를 만드는 방법은 도메인 안에서 겹치지만 않으면 구현이 정한다.
   - 사용자 writer의 entityId는 `00 00 01 02`, reader는 `00 00 01 07`이다. 마지막 바이트는 key가 있는 사용자 writer / reader의 종류다 (Sec. 9.3.1.2 표 9.1. ShapeType에는 key가 있다).
   - `write`는 mdds-cdr의 `to_payload`로 직렬화하고, `new_change`, `add_change`, `produce_messages`, `send` 순서로 부른다. 그 뒤 마지막 change만 HistoryCache에 남긴다 (KEEP_LAST 1에 해당. HISTORY QoS는 chapter13).
   - `take`는 도착한 데이터그램을 모든 reader의 `receive`에 넣고, 그 reader의 HistoryCache를 `drain`해 `from_payload`로 역직렬화한다. `DataOutcome`은 `ReaderStats`에 센다.

   | 테스트 | 확인하는 것 |
   |---|---|
   | `guid_prefix_layout` | guidPrefix의 바이트 배치 |
   | `written_sample_is_taken_by_a_reader_in_another_participant` | 참가자 둘을 만들어 `u32` 값 1, 2, 3을 보내면 같은 순서로 받는다 |
3. `crates/mdds/examples/shapes.rs`에 예제를 쓴다. `ShapeType`은 chapter6의 `tests/shape_type.rs`와 같은 손 구현을 예제 안에 둔다. `sub`는 reader를 만들어 받은 샘플과 마지막에 `ReaderStats`를 출력하고, `pub`는 `--peer IP:PORT` (여러 번 쓸 수 있다)나 `--multicast` (사용자 멀티캐스트 로케이터)를 writer의 로케이터로 더한 뒤 샘플을 100ms마다 보낸다. `--interface`에는 그 참가자의 주소를 준다. 로케이터에 싣는 주소이고, 멀티캐스트를 보내고 가입하는 인터페이스다. 기본값은 `127.0.0.1`이다. 옵션은 `cargo run -p mdds --example shapes -- --help`로 본다.
4. 유니캐스트. 터미널 둘을 열고 둘 다 `docker/`에서 실행한다. 구독자를 먼저 시작한다. 발행자의 `--peer`는 mdds1의 주소와 사용자 유니캐스트 포트다.
   ```bash
   # 터미널 1
   docker compose exec mdds1 shapes sub --interface 172.28.0.20 --seconds 10
   # 터미널 2 (터미널 1의 participantId 줄이 보인 뒤)
   docker compose exec mdds2 shapes pub --interface 172.28.0.21 --peer 172.28.0.20:7411 --count 3
   ```
5. 멀티캐스트. 터미널 넷을 쓴다. mdds1에 구독자 둘, mdds3에 구독자 하나를 먼저 시작하고, 구독자가 실행 중인 동안 mdds1의 그룹 가입을 본 뒤, mdds2에서 `--multicast`로 발행한다.
   ```bash
   # 터미널 1, 2
   docker compose exec mdds1 shapes sub --interface 172.28.0.20 --seconds 10
   # 터미널 3
   docker compose exec mdds3 shapes sub --interface 172.28.0.22 --seconds 10
   # 터미널 4
   docker compose exec mdds1 ip maddr show eth0
   docker compose exec mdds2 shapes pub --interface 172.28.0.21 --multicast --count 3
   ```
6. (선택) 4단계를 캡처한다. 구독자를 시작하기 전에 mdds1에서 tcpdump를 실행하고, 끝난 뒤 멈춘다. 파일은 프로젝트의 `captures/mdds-mdds/my-unicast.pcap`에 생긴다 (`my-` 파일은 커밋되지 않는다). 참고 캡처 [`unicast.pcap`](../../captures/mdds-mdds/README.md#unicast)과 비교한다.
   ```bash
   docker compose exec -d mdds1 tcpdump -i eth0 -U -Z root -w /captures/mdds-mdds/my-unicast.pcap "udp or igmp"
   # 4단계를 실행한 뒤
   docker compose exec mdds1 pkill -TERM -x tcpdump
   ```

#### 4.3.4 기대 결과

`cargo test -p mdds`의 테스트 다섯 개가 통과한다.

4단계에서 구독자와 발행자는 서로 다른 컨테이너 (네트워크 스택이 따로다)에 있으므로 둘 다 participantId 0이고 7411을 쓴다. 아래는 저자가 실행한 출력이다. guidPrefix는 02 48 (vendorId), 컨테이너의 IPv4 주소, 컨테이너 안의 프로세스 ID, participantId 순서라 프로세스 ID 자리는 실행마다 다르다.
```
participantId 0, guidPrefix 0248ac1c0014000000080000, unicast 172.28.0.20:7411, multicast 239.255.0.1:7401
reader 0248ac1c0014000000080000:00000107
seq 1 from 0248ac1c0015000000080000:00000102: BLUE 0 0 [20]
seq 2 from 0248ac1c0015000000080000:00000102: BLUE 10 5 [20]
seq 3 from 0248ac1c0015000000080000:00000102: BLUE 20 10 [20]
accepted 3, lost 0, old 0, not for this reader 0, ignored 0, malformed 0
```
```
participantId 0, guidPrefix 0248ac1c0015000000080000, unicast 172.28.0.21:7411, multicast 239.255.0.1:7401
writer 0248ac1c0015000000080000:00000102
write seq 1: BLUE 0 0 [20]
write seq 2: BLUE 10 5 [20]
write seq 3: BLUE 20 10 [20]
```
5단계에서 mdds1의 두 구독자는 participantId 0 (7411)과 1 (7413)이다. 같은 컨테이너에서 둘째가 7411의 bind에 실패하고 7413으로 넘어간 것이다. 두 구독자 모두 같은 멀티캐스트 로케이터 `239.255.0.1:7401`을 갖는다. `ip maddr`는 mdds1의 eth0에서 그룹 239.255.0.1에 가입한 소켓이 둘이라고 보여 준다.
```
	inet  239.255.0.1 users 2
```
발행자가 보낸 메시지 하나씩을 mdds1의 두 구독자와 mdds3의 구독자가 모두 받는다. mdds1의 둘째 구독자의 출력은 다음과 같다 (나머지 둘도 participantId, 유니캐스트 로케이터, guidPrefix만 다르다).
```
participantId 1, guidPrefix 0248ac1c0014000000180001, unicast 172.28.0.20:7413, multicast 239.255.0.1:7401
reader 0248ac1c0014000000180001:00000107
seq 1 from 0248ac1c0015000000100000:00000102: BLUE 0 0 [20]
seq 2 from 0248ac1c0015000000100000:00000102: BLUE 10 5 [20]
seq 3 from 0248ac1c0015000000100000:00000102: BLUE 20 10 [20]
accepted 3, lost 0, old 0, not for this reader 0, ignored 0, malformed 0
```
6단계의 캡처에는 172.28.0.21의 7411에서 172.28.0.20의 7411로 가는 `DATA` 세 개와 IGMP가 있다. 구독자는 아무것도 보내지 않는다. 참고 캡처의 흐름은 [captures/mdds-mdds/README.md](../../captures/mdds-mdds/README.md)에 있다.

#### 4.3.5 확인 질문

- 4단계의 발행자를 mdds2가 아니라 mdds1에서 실행하면 발행자의 participantId와 유니캐스트 포트는 무엇이 되는가? `--peer`는 바꾸어야 하는가?
- 5단계에서 mdds1의 구독자 둘이 모두 7401을 열 수 있었던 것은 무엇 때문인가? 유니캐스트 포트에도 같은 옵션을 걸면 둘째 구독자의 participantId는 어떻게 되는가?

#### 4.3.6 실패하면

- 출력의 guidPrefix가 `0248`로 시작하지 않거나 고친 코드가 반영되지 않으면, 이미지를 다시 빌드하지 않았거나 컨테이너를 다시 만들지 않은 것이다. 4.3.2의 두 명령을 다시 실행한다.
- `--interface`를 빠뜨리면 기본값 `127.0.0.1`이 쓰인다. 유니캐스트 로케이터가 `127.0.0.1:7411`로 출력되고, 그룹 가입도 컨테이너 안의 루프백 인터페이스에서 하므로 다른 컨테이너가 보낸 멀티캐스트를 받지 못한다 (`accepted 0`).
- `service "mdds1" is not running`이면 4.3.2의 `docker compose up -d ... mdds1 mdds2 mdds3`을 실행하지 않은 것이다. 세 서비스에는 compose profile이 있어서 `docker compose up -d`만으로는 시작되지 않는다.

### 4.4 설계 메모

- **왜 reader가 writer를 기억하는가.** StatelessReader는 기억하지 않는 대신 DDS의 순서 요구를 지킬 수 없다 (3.4절). 기억하는 양은 writer당 번호 하나다. 대가는 사라진 writer의 기록이 남는 것이다. `forget_writer`를 부를 근거 (lease 만료, 매칭 해제)는 chapter9와 chapter11에서 생긴다.
- **왜 GAP을 보내는가.** mdds는 이 부분에서 참조 구현 (best-effort StatelessWriter의 T4)을 그대로 따른다. 상호운용 요구사항은 best-effort writer에게 GAP을 요구하지 않으므로 (3.3절), 두 벤더처럼 보내지 않아도 규격을 지킨다 (6절). best-effort reader는 GAP을 무시해도 되므로 (StatelessReader에는 GAP 전이가 없다) GAP을 보내든 보내지 않든 상호운용에는 문제가 없다. mdds에서 GAP이 나가는 경우는 HistoryCache가 비어 있지 않을 때 로케이터를 늦게 더한 경우뿐이다.
- **왜 메시지 하나에 DATA 하나인가.** 메시지 하나에 서브메시지를 여러 개 모으면 헤더와 전송 횟수가 준다 (Sec. 8.4.15.3). 대신 메시지 크기와 지연을 따져야 하고, 그것은 성능을 다루는 chapter15의 몫이다. INFO_TS (source timestamp)도 아직 붙이지 않는다.
- **왜 participantId를 bind 실패로 찾는가.** 같은 호스트의 다른 참가자가 어떤 번호를 쓰는지 알 다른 방법이 없다. 포트 자체가 운영체제가 관리하는 공유 자원이라, bind의 성공과 실패가 곧 "그 번호가 비었는가"다. 벤더도 비슷하게 하지만 실패했을 때 무엇을 바꾸는지가 다르다 (6절).

## 5. 벤더와 맞춰 보기

### 5.1 Lab 8-4: 캡처의 best-effort DATA를 reader에 넣기

#### 5.1.1 목표

Lab 8-1의 두 캡처에서 벤더가 보낸 데이터그램을 mdds의 `BestEffortReader`에 그대로 넣는다. 소켓 없이 벤더의 바이트를 받는지, 중복과 재정렬을 버리는지, 다른 reader에게 간 DATA를 가리는지 확인한다.

#### 5.1.2 준비

`my-code/crates/mdds-rtps/tests/best_effort.rs`를 새로 만든다. pcap을 읽는 `tests/common/mod.rs` (chapter7)의 `read_capture`와 `ShapeType`을 쓴다. 데이터그램은 목적지 주소와 포트로 고른다. 구독자의 소켓 하나가 받은 것과 같게 하기 위해서다.
```rust
/// 캡처에서 `dst:port`로 들어온 RTPS 데이터그램. 구독자의 소켓 하나가 받은 것과 같다.
fn received_at(name: &str, dst: Ipv4Addr, port: u16) -> Vec<Datagram> {
    read_capture(name)
        .into_iter()
        .filter(|d| d.is_rtps() && d.dst == dst && d.dst_port == port)
        .collect()
}
```
reader의 guidPrefix는 캡처에서 구독자가 보낸 첫 메시지의 헤더에서 가져온다 (`prefix_of`). INFO_DST가 그 참가자를 가리키기 때문이다.

#### 5.1.3 절차

1. 테스트 다섯을 쓴다. 마지막 하나는 벤더가 아니라 Lab 8-3의 참고 캡처 (`captures/mdds-mdds/`)를 쓴다. 그 디렉터리를 읽는 `read_mdds_capture`를 `tests/common/mod.rs`에 더한다.

   | 테스트 | 넣는 것 | 단언 |
   |---|---|---|
   | `cyclone_user_data_on_port_7411_is_all_accepted_in_order` | best-effort-cyclone-pub에서 Fast DDS (172.28.0.11)의 7411로 온 데이터그램 98개 | 98개 모두 `Accepted { lost: 0 }`. 번호는 3 ~ 100, writer entityId는 `0x00000202`. 첫 change (프레임 35)는 `BLUE 135 134 20` |
   | `duplicated_and_reordered_datagrams_are_dropped` | 같은 98개를 둘씩 짝지어 순서를 바꾸고 (4, 3, 6, 5, ...) 각각 두 번씩, 196개 | `Accepted { lost: 0 }` 1 (첫 4), `Accepted { lost: 1 }` 48, `Old` 147. HistoryCache의 번호는 4, 6, ..., 100 |
   | `fastdds_user_data_is_addressed_to_one_reader` | best-effort-fastdds-pub에서 Cyclone의 52099로 온 것 가운데 Fast DDS 사용자 writer의 DATA가 든 데이터그램 99개 | Cyclone의 guidPrefix와 entityId `0x00000207`인 reader는 99개 모두 받는다. entityId `0x00000107`이면 99개 모두 `NotForThisReader`. guidPrefix가 다르면 (INFO_DST) 99개 모두 `NotForThisReader` |
   | `discovery_data_on_the_same_port_is_addressed_to_builtin_readers` | 52099로 온 데이터그램 전부 (121개) | DATA 111개 가운데 사용자 DATA 99개만 받고, 디스커버리 DATA 12개는 `NotForThisReader` |
   | `mdds_to_mdds_captures_decode_and_are_received` | `unicast.pcap`, `multicast.pcap`의 RTPS 메시지 각 10개 | vendorId와 guidPrefix 앞 2바이트가 02 48, `Message::decode` 뒤 다시 쓰면 같은 바이트, 10개 모두 받고 번호는 1 ~ 10 |
2. 실행한다.
   ```bash
   cargo test -p mdds-rtps --test best_effort
   ```

#### 5.1.4 기대 결과

다섯 테스트가 모두 통과한다. Cyclone과 Fast DDS가 보낸 best-effort DATA를 mdds reader가 그대로 받는다. 받는 데 필요한 것은 chapter7의 메시지 해석, Receiver, 그리고 3.4절의 판정뿐이다.

둘째 테스트는 UDP에서 생길 수 있는 중복과 재정렬을 흉내 낸 것이다. 짝의 둘째 (3, 5, ...)는 더 큰 번호를 받은 뒤에 왔으므로 버리고, 같은 데이터그램의 두 번째도 버린다. 응용 프로그램이 받는 번호는 늘 커지기만 한다. 대신 버린 3, 5, ...는 잃은 것으로 세어진다 (`lost: 1`). best-effort reader가 할 수 있는 것은 여기까지다. 다시 달라고 할 방법은 reliable (chapter10)에만 있다.

셋째와 넷째 테스트는 Cyclone이 디스커버리와 사용자 데이터를 같은 포트로 받는다는 점 (Lab 8-1의 52099)을 이용한다. 이 chapter의 reader는 writer를 가리지 않지만, 디스커버리 DATA는 readerId에 내장 reader의 entityId를 적어 오므로 걸러진다. 같은 포트로 사용자 DATA가 readerId UNKNOWN으로 오면 어느 writer의 것이든 받게 된다. 매칭된 writer의 DATA만 받는 것은 chapter11에서 한다.

#### 5.1.5 이 chapter에서 하지 않는 것

mdds와 벤더가 실시간으로 샘플을 주고받는 것은 디스커버리 뒤에 한다. 두 벤더의 best-effort reader는 매칭되지 않은 writer의 DATA를 버린다 (6절). mdds writer가 벤더 reader의 로케이터를 알아 보내도 벤더 쪽에서 매칭이 없으면 받지 않는다. 그 매칭에 필요한 SPDP와 SEDP가 chapter9와 chapter11이다.

## 6. 두 벤더는 어떻게 하는가

두 벤더의 소스를 고정한 커밋 (Cyclone DDS 11.0.1 `f2aaccb4`, Fast DDS 3.6.1)에서 읽은 결과다. 실행해서 확인한 것이 아니라 소스를 읽은 것이다.

| 항목 | Cyclone DDS | Fast DDS | mdds |
|---|---|---|---|
| best-effort writer의 HEARTBEAT / GAP | 보내지 않는다. HEARTBEAT 타이머를 reliable writer에만 만든다 (`ddsi_endpoint.c`) | 보내지 않는다. best-effort writer는 StatelessWriter이고, 이 클래스에는 HEARTBEAT와 GAP을 만드는 코드가 없다 | HEARTBEAT는 보내지 않는다. 지운 번호는 참조 구현 (T4)대로 GAP으로 알린다 |
| best-effort reader의 순서 검사 | proxy writer마다 다음 번호를 기억하고 그보다 작은 번호는 "too old"로 버린다. 더 큰 번호는 건너뛰어 받는다 (`ddsi_radmin.c` `ddsi_reorder_rsample`) | writer마다 마지막으로 응용 프로그램에 알린 번호를 기억하고 그 이하는 무시한다 (`StatelessReader::process_data_msg`, `thereIsUpperRecordOf`) | writer마다 받은 가장 큰 번호 이하는 `Old` |
| 모르는 writer의 DATA | 버린다. proxy writer를 찾지 못하면 처리하지 않는다 (`ddsi_receive.c` `handle_regular`) | 버린다. 매칭된 writer 목록에 없으면 받지 않는다 (`StatelessReader::acceptMsgFrom`) | 받는다 (디스커버리가 없으므로). chapter11에서 매칭된 writer만 받게 한다 |
| 포트 공식 | 규격과 같은 매개변수와 기본값 (`ddsi_portmapping.c`, 설정 `Discovery/Ports`) | 규격과 같은 매개변수와 기본값 (`PortParameters.hpp`) | 규격과 같다 (`PortMapping::DEFAULT`) |
| 유니캐스트 포트와 participantId | 설정 `ParticipantIndex`의 기본값 "default"는 모든 인터페이스에서 SPDP 멀티캐스트를 쓰고 peer가 없으면 "none"이 된다. none이면 유니캐스트 포트를 운영체제가 고르는 임의 포트로 연다 (Lab 8-1의 52099). peer를 설정하면 "auto": 0부터 99까지 bind를 시도한다 | participantID는 프로세스 안에서 쓰지 않은 가장 작은 번호다. 다른 프로세스와 포트가 겹쳐 bind가 실패하면 participantID는 그대로 두고 포트만 2씩 올려 다시 시도한다 (기본 100번) | 사용자 유니캐스트 포트를 participantId 0부터 bind해 보고, 성공한 번호를 participantId로 쓴다 (상한 119) |
| 포트를 함께 쓰는 옵션 | 받는 멀티캐스트 소켓에만 SO_REUSEPORT와 SO_REUSEADDR. 유니캐스트에는 없음 | 받는 멀티캐스트 소켓에 SO_REUSEADDR (SO_REUSEPORT는 QNX에서만). 유니캐스트에는 없음 | 멀티캐스트 소켓에만 SO_REUSEADDR와 SO_REUSEPORT |
| 멀티캐스트 소켓의 bind와 가입 | 0.0.0.0에 bind. 멀티캐스트를 허용한 인터페이스마다 가입 | 0.0.0.0에 bind. 인터페이스 목록을 정하지 않으면 모든 IPv4 인터페이스에서 가입 | 0.0.0.0에 bind. 설정한 인터페이스 하나에서 가입 |
| 사용자 데이터 멀티캐스트 | SPDP에 사용자 데이터 멀티캐스트 로케이터 239.255.0.1:7401을 알린다 (chapter4) | 기본으로 쓰지 않는다. 설정한 경우에만 연다 | `--multicast`로 쓴다 |

근거: Cyclone `src/core/ddsi/src/ddsi_endpoint.c`, `ddsi_transmit.c`, `ddsi_radmin.c`, `ddsi_receive.c`, `ddsi_proxy_endpoint.c`, `ddsi_portmapping.c`, `ddsi_init.c`, `ddsi_udp.c`, `ddsi__cfgelems.h`, `src/ddsrt/src/sockets.c`, Fast DDS `include/fastdds/rtps/common/PortParameters.hpp`, `src/cpp/rtps/participant/RTPSParticipantImpl.cpp`, `src/cpp/rtps/RTPSDomain.cpp`, `src/cpp/rtps/transport/UDPv4Transport.cpp`, `src/cpp/rtps/writer/StatelessWriter.cpp`, `src/cpp/rtps/reader/StatelessReader.cpp`. 함수와 줄 번호는 [저자 노트](../../docs-for-agent/notes/08-best-effort-udp.md#확인한-것-원문-2026-11-17)에 있다.

mdds에 적용하면 이렇다.
- 순서 검사는 세 구현이 같은 방향이다. 셋 가운데 규격의 StatelessReader 그대로 (writer를 기억하지 않음) 만든 것은 없다. 셋 모두 DDS의 순서 요구 (1절)를 지키는 쪽을 골랐다.
- best-effort writer의 GAP은 셋 가운데 mdds만 보낸다. 참조 구현의 동작이고 요구사항이 아니므로 (3.3절) 두 벤더도 규격을 지킨다. 받는 쪽이 무시해도 되므로 상호운용에는 영향이 없다. 두 벤더가 보내지 않는 이유는 소스에 적혀 있지 않다.
- Cyclone이 임의 포트를 쓰는 것은 규격 위반이 아니다. 기본과 다른 포트는 SPDP와 SEDP의 로케이터로 알리면 된다 (Sec. 9.6.2.1, 9.6.2.2). 대신 멀티캐스트 없이 상대 호스트의 주소만 알고 찾으려면 (유니캐스트 디스커버리) 포트를 공식으로 짐작할 수 없게 된다. Cyclone의 설정 설명도 none이 "유니캐스트 디스커버리를 불가능하게 한다"고 기술하고, peer를 설정하면 auto로 바꾼다. chapter4에서 남긴 질문 ("임의 포트를 쓰면 유니캐스트만으로 찾을 수 없게 되는 이유")의 답이 이것이다. 이 방식은 chapter19에서 다시 본다.
- Fast DDS는 participantID와 실제 포트가 어긋날 수 있다. 같은 호스트의 두 번째 프로세스도 participantID 0을 갖고 포트만 7412 / 7413으로 옮긴다는 것이 소스를 읽은 결과다 (실행으로는 확인하지 않았다). mdds는 participantId를 포트에서 정하므로 둘이 늘 맞는다.

같은 호스트에서 여러 참가자가 7400 (또는 7401)을 함께 쓸 수 있는가 (캡처 README의 질문)? 세 구현 모두 멀티캐스트 소켓에 재사용 옵션을 걸어 함께 쓴다. Lab 8-3의 5단계가 mdds로 이것을 보였다.

lease-expiry 캡처에서 SIGKILL로 끝난 Cyclone 컨테이너가 IGMP leave를 보낸 것 (프레임 272, 273. 캡처 README의 질문)은 Linux 커널이 한 일이다. 프로세스가 끝나면 커널이 그 프로세스의 파일을 닫고, IPv4 소켓을 닫을 때 그 소켓이 가입한 그룹에서 탈퇴시킨다 (Linux v6.12 `net/ipv4/af_inet.c`의 `inet_release`가 `ip_mc_drop_socket`을 부른다. 주석은 "응용 프로그램이 끝나기 전에 그룹을 떠나는 것을 잊기 때문"이라고 적었다). 같은 그룹에 가입한 소켓이 그 인터페이스에 더 남아 있지 않을 때만 IGMP 보고가 나간다 (`net/ipv4/igmp.c`의 `__ip_mc_dec_group`). 그래서 프로세스가 정상 종료하든 강제 종료되든 leave는 나간다. 같은 컨테이너에 같은 그룹에 가입한 참가자가 하나 더 있었다면 나가지 않았을 것이다.

## 7. 스스로 확인하기

명령이나 수치를 외웠는지가 아니라 동작의 원리를 이해했는지 확인하는 질문이다. 먼저 스스로 답해 본 뒤 "해설"을 펼쳐 비교해 보라.

1. 동료가 묻는다. "best-effort reader는 ACKNACK를 안 보내는데, 그러면 writer가 상대가 살아 있는지도 모르고 계속 보내는 것 아닌가?"

   <details>
   <summary>해설</summary>

   맞다. best-effort writer는 받았는지 묻지 않고, reader는 아무것도 보내지 않는다 (RTPS 2.5 Sec. 8.4.2.3). StatelessWriter는 로케이터 목록만 가지고 그리로 보낼 뿐이다. 상대가 사라졌는지는 전송 계층이 아니라 디스커버리가 알려 준다. SPDP의 lease가 만료되거나 SEDP가 reader가 없어졌다고 알리면 그때 로케이터를 뺀다 (T5, chapter9, chapter11). 그 사이에 보낸 메시지는 그대로 버려진다. 이것이 best-effort의 비용이고, 상태를 거의 두지 않는 대가다.

   </details>

2. writer가 seq 1 ~ 10을 보냈는데 네트워크에서 4와 7이 사라지고 9가 6보다 먼저 도착했다. mdds reader가 응용 프로그램에 주는 번호와 `lost`의 합은 얼마인가?

   <details>
   <summary>해설</summary>

   도착 순서가 1, 2, 3, 5, 9, 6, 8, 10이라고 하자. 1, 2, 3을 받고, 5는 `lost: 1` (4), 9는 `lost: 3` (6, 7, 8), 그 뒤의 6과 8은 9보다 작아 `Old`로 버리고, 10은 `lost: 0`이다. 응용 프로그램이 받는 번호는 1, 2, 3, 5, 9, 10이고 `lost`의 합은 4다. 실제로 사라진 것은 4와 7뿐인데 6과 8도 잃은 것으로 세어진다. 순서를 지키려면 늦게 온 것을 버려야 하기 때문이다 (DDS 1.4 Sec. 2.2.3.14). 순서와 완전성을 모두 원하면 reliable reader가 6과 8을 기다렸다가 4와 7을 다시 받아 순서대로 넘겨야 한다 (chapter10).

   </details>

3. 같은 호스트에서 mdds 참가자 셋을 차례로 시작했다. 셋째가 받는 사용자 유니캐스트 포트와 멀티캐스트 포트는 무엇인가? 둘째를 끝낸 뒤 넷째를 시작하면?

   <details>
   <summary>해설</summary>

   셋째는 participantId 2라서 유니캐스트 7400 + 11 + 2 * 2 = 7415, 멀티캐스트는 participantId와 무관하게 7401이다. 둘째를 끝내면 7413이 비므로 넷째는 0부터 시도해 7411에서 실패하고 7413에서 성공한다. participantId 1이다. 번호는 "지금 비어 있는 가장 작은 번호"이지 시작한 순서가 아니다. 그래서 다른 호스트의 참가자를 찾을 때 participantId 0부터 몇 개의 포트로 알리는 방법 (RTPS 2.5 Sec. 9.6.2.1)이 통한다. 번호가 앞에서부터 채워지기 때문이다.

   </details>

4. 왜 유니캐스트 소켓에는 SO_REUSEADDR / SO_REUSEPORT를 걸지 않는가? 걸면 무엇이 잘못되는가?

   <details>
   <summary>해설</summary>

   유니캐스트 포트는 참가자 하나의 주소다. 옵션을 걸면 둘째 참가자의 7411 bind도 성공하므로 두 참가자가 모두 participantId 0이 되고, 같은 포트를 연다. 그러면 7411로 온 데이터그램을 어느 소켓이 받을지 운영체제가 정한다. 상대 writer가 보낸 메시지가 엉뚱한 참가자에게 가거나 나뉘어 간다. 멀티캐스트 포트는 반대로 모든 참가자가 같은 그룹의 같은 데이터그램을 받아야 하므로 옵션을 건다. 두 벤더도 같은 구분을 한다 (6절).

   </details>

5. `mdds-rtps`의 writer와 reader는 소켓을 모른다. 이 설계 덕분에 Lab 8-4에서 할 수 있었던 일을 하나 들고, 소켓을 직접 쓰는 writer였다면 같은 시험을 어떻게 해야 했을지 비교하라.

   <details>
   <summary>해설</summary>

   캡처의 데이터그램을 순서를 바꾸고 두 번씩 reader에 넣어, 중복과 재정렬을 버리는지 매번 같은 결과로 확인했다. 소켓을 직접 쓰는 reader라면 실제 소켓으로 데이터그램을 보내야 하고, 순서를 바꾸려면 보내는 쪽에서 일부러 늦추거나 네트워크 장치로 지연을 넣어야 한다. 그러면 결과가 타이밍에 따라 달라질 수 있다. I/O-free core는 받은 바이트를 함수 인자로 받으므로 네트워크가 만들 수 있는 어떤 입력이든 시험 코드가 직접 만든다. 대가는 드라이버라는 계층이 하나 더 생기는 것이다 (4.1.1절).

   </details>

## 참고 자료

- [DDSI-RTPS 2.5 규격 (PDF)](https://www.omg.org/spec/DDSI-RTPS/2.5/PDF), Sec. 8.2.2 ~ 8.2.3 HistoryCache와 CacheChange, Sec. 8.4.2 상호운용 요구사항, Sec. 8.4.7 ~ 8.4.8 StatelessWriter, Sec. 8.4.11 ~ 8.4.12 best-effort reader, Sec. 9.6.2 포트 공식 (3절)
- [DDS 1.4 규격 (PDF)](https://www.omg.org/spec/DDS/1.4/PDF), Sec. 2.2.3.14 RELIABILITY: best-effort에서도 지켜야 하는 순서 (1절, 3.4절)
- [Cyclone DDS `f2aaccb4` `ddsi_portmapping.c`](https://github.com/eclipse-cyclonedds/cyclonedds/blob/f2aaccb4873c4bc33d59ee45c8568a4653900f78/src/core/ddsi/src/ddsi_portmapping.c): 포트 공식과 ParticipantIndex가 none일 때의 임의 포트 (6절)
- [Fast DDS `v3.6.1` `RTPSParticipantImpl.cpp`](https://github.com/eProsima/Fast-DDS/blob/v3.6.1/src/cpp/rtps/participant/RTPSParticipantImpl.cpp): 포트가 겹칠 때 포트를 옮기는 `applyLocatorAdaptRule`과 writer / reader 종류의 선택 (6절)
- [Linux v6.12 `net/ipv4/igmp.c`](https://github.com/torvalds/linux/blob/v6.12/net/ipv4/igmp.c): 소켓을 닫을 때의 그룹 탈퇴 `ip_mc_drop_socket` (6절)
- [socket2 0.6 `Socket::set_reuse_port`](https://docs.rs/socket2/0.6.5/socket2/struct.Socket.html#method.set_reuse_port): bind 전에 거는 소켓 옵션 (4.3절)
