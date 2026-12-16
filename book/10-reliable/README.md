# 10. Reliable 프로토콜

[목차](../README.md) | 이전: [9 참가자 디스커버리 (SPDP)](../09-spdp/README.md) | 다음: 11 엔드포인트 디스커버리와 매칭 (SEDP)

chapter3에서 RELIABLE 캡처와 BEST_EFFORT 캡처를 견주어, RELIABLE일 때만 사용자 writer와 reader 사이에 HEARTBEAT와 ACKNACK이 오간다는 것을 보았다. 이 chapter는 그 두 서브메시지와 GAP이 무엇을 알리는지, writer와 reader가 무엇을 기억해야 빠진 샘플을 다시 받을 수 있는지를 다룬다. 캡처의 `HB 12-11`과 `ACKNACK 12/0`을 읽고, RTPS 규격의 상태 머신을 확인한 뒤, 같은 일을 하는 코드를 `mdds-rtps`의 `reliable` 모듈에 쓰고, 손실과 중복과 재정렬을 넣은 시험과 참고 캡처로 확인한다.

끝나면 캡처의 HEARTBEAT와 ACKNACK 값을 보고 양쪽의 상태를 말할 수 있고, 네트워크가 샘플을 잃어도 순서대로 빠짐없이 전달하는 writer와 reader의 코어가 시험과 함께 있다.

## 1. 왜 필요한가

UDP는 데이터그램을 잃을 수 있고, 같은 것을 두 번 줄 수 있고, 보낸 순서와 다르게 줄 수 있다. chapter8의 best-effort writer와 reader는 이것을 고치지 않는다. reader는 받은 샘플만 넘기고, 순서가 뒤바뀐 것만 버린다. 주기적으로 같은 값을 다시 보내는 센서 값처럼 "가장 최근 값만 중요하고 빠진 것은 곧 다음 값으로 채워지는" 데이터에는 그것으로 충분하다.

빠지면 안 되는 데이터도 있다. 명령, 설정, 상태 변화가 그렇고, DDS 자신의 디스커버리가 그렇다. SEDP (chapter11)는 writer와 reader의 정보를 reliable로 주고받는다 (RTPS 2.5 Sec. 8.5.4.2). 정보 하나를 잃으면 그 엔드포인트와는 매칭되지 않기 때문이다. 그래서 디스커버리를 끝내려면 이 chapter가 먼저 있어야 한다.

reliable에는 비용이 따른다.
- writer는 매칭된 reader마다, reader는 매칭된 writer마다 상태를 기억한다 (3.3절, 3.4절).
- writer는 모든 reader가 받았다고 확인할 때까지 샘플을 지우지 못한다. 확인하지 않는 reader가 하나 있으면 그만큼 메모리를 붙잡는다.
- HEARTBEAT와 ACKNACK이 오가는 만큼 트래픽이 는다. Lab 10-1의 캡처에서는 사용자 DATA 89개에 HEARTBEAT 90개, ACKNACK 94개가 따라왔다.
- 샘플을 잃으면 다시 받을 때까지 그 뒤의 샘플도 응용 프로그램에 전달되지 않는다. 순서를 지키기 때문이다.

TCP도 데이터그램 손실을 다시 보내 메우는 프로토콜이다. 구조의 차이만 적는다. TCP는 연결 하나에 바이트 스트림 하나이고, 받는 쪽이 받은 바이트의 위치를 알린다. RTPS의 reliable은 샘플 번호 단위이고, writer 하나가 같은 메시지를 여러 reader에게 (멀티캐스트로도) 보내며, writer가 "이 번호는 보내지 않는다"고 알릴 수 있다 (GAP, 3.1절). 마지막 것이 있어서 writer가 오래된 샘플을 지워도 (HISTORY KEEP_LAST, chapter13) reader가 영원히 기다리지 않는다. TCP 위의 DDS 전송은 chapter20에서 다룬다.

### 1.1 작업 디렉터리

chapter9의 `my-code/`에 이어서 쓴다. chapter9를 건너뛰었으면 프로젝트 디렉터리에서 chapter9의 완성 코드를 복사한다.
```bash
cp -R book/09-spdp/code my-code
```
이 chapter는 `my-code/crates/mdds-rtps/src/`에 디렉터리 `reliable/`을, `my-code/crates/mdds-rtps/tests/`에 시험 둘을 새로 만들고, Lab 10-5에서 `my-code/crates/mdds/`의 `Participant`를 고치고 예제 `reliable`을 더한다. 명령은 `my-code/`에서 실행한다. 완성 코드는 이 chapter의 `code/`에 있고, 자기 코드와 견줄 때는 프로젝트 디렉터리에서 diff한다.
```bash
diff -r my-code/crates book/10-reliable/code/crates
```

## 2. 캡처에서 보기

### 2.1 Lab 10-1: HEARTBEAT와 ACKNACK 읽기

#### 2.1.1 목표

두 reliable 캡처에서 사용자 writer와 reader가 주고받은 서브메시지를 한 줄씩 읽고, 값의 모양을 표로 정리한다. 뜻은 3절에서 규격으로 확인한다.

#### 2.1.2 준비

chapter3 Lab 3-2에서 본 [`reliable-cyclone-pub.pcap`](../../captures/cyclone-fastdds/README.md#reliable-cyclone-pub) (Cyclone 발행, Fast DDS 구독)과 [`reliable-fastdds-pub.pcap`](../../captures/cyclone-fastdds/README.md#reliable-fastdds-pub) (Fast DDS 발행, Cyclone 구독)을 쓴다. 사용자 writer의 entityId는 각각 `0x00000202`, `0x00000102`다.

읽는 법은 캡처 README의 표기를 따른다.
- `HB a-b`: HEARTBEAT의 firstSN a, lastSN b.
- `ACKNACK b/n:bits`: ACKNACK의 readerSNState. b는 bitmapBase, n은 비트 수 (numBits), bits는 b부터 차례로 한 비트씩이다. `13/0`은 비트가 없는 집합, `2/4:1011`은 2, 4, 5가 든 집합이다 (RTPS 2.5 Sec. 9.4.2.6).
- F: 서브메시지 헤더의 Final 플래그.

#### 2.1.3 절차

1. 프로젝트 디렉터리에서 reliable-cyclone-pub의 처음 부분을 출력한다. 열은 프레임 번호, 보낸 주소, 서브메시지, 번호 필드, ACKNACK의 numBits, F 플래그다. 번호 필드는 HEARTBEAT이면 firstSN, lastSN, ACKNACK이면 bitmapBase, DATA이면 그 샘플의 번호이고, 한 메시지에 여럿이면 쉼표로 이어진다.
   ```bash
   tshark -r captures/cyclone-fastdds/reliable-cyclone-pub.pcap -Y "rtps.sm.wrEntityId == 0x00000202 && frame.number <= 53" -T fields -e frame.number -e ip.src -e _ws.col.Info -e rtps.sm.seqNumber -e rtps.bitmap.num_bits -e rtps.flag.final
   ```
   ```
   33	172.28.0.11	INFO_DST, ACKNACK, Unknown[80]	0	0	False
   36	172.28.0.11	INFO_DST, ACKNACK, Unknown[80]	0	0	False
   40	172.28.0.11	INFO_DST, ACKNACK, Unknown[80]	0	0	False
   46	172.28.0.11	INFO_DST, ACKNACK, Unknown[80]	0	0	False
   48	172.28.0.10	INFO_DST, HEARTBEAT	12,11		False
   49	172.28.0.11	INFO_DST, ACKNACK, Unknown[80]	12	0	True
   50	172.28.0.10	INFO_TS, DATA, HEARTBEAT	12,12,12		False
   51	172.28.0.11	INFO_DST, ACKNACK, Unknown[80]	13	0	True
   52	172.28.0.10	INFO_TS, DATA, HEARTBEAT	13,13,13		False
   53	172.28.0.11	INFO_DST, ACKNACK, Unknown[80]	14	0	True
   ```
   .10이 Cyclone (writer), .11이 Fast DDS (reader)다. 아래 표를 채운다.

   | 프레임 | 누가 | 무엇 | 값 |
   |---|---|---|---|
   | 33-46 | | ACKNACK | |
   | 48 | | HEARTBEAT | |
   | 49 | | ACKNACK | |
   | 50 | | DATA, HEARTBEAT | |
   | 51 | | ACKNACK | |

   <details>
   <summary>해설</summary>

   | 프레임 | 누가 | 무엇 | 값 |
   |---|---|---|---|
   | 33-46 | Fast DDS reader | ACKNACK 4개 | `0/0`, F 없음. Cyclone은 답하지 않았다 |
   | 48 | Cyclone writer | HEARTBEAT | `HB 12-11`, F 없음. firstSN이 lastSN보다 크다 |
   | 49 | Fast DDS reader | ACKNACK | `12/0`, F |
   | 50 | Cyclone writer | DATA 12 + HEARTBEAT | `HB 12-12`, F 없음 |
   | 51 | Fast DDS reader | ACKNACK | `13/0`, F |

   이후 100 ms마다 DATA n + `HB n-n`, ACKNACK `n+1/0`이 되풀이된다. 사용자 DATA는 12부터다.

   </details>
2. reliable-fastdds-pub에서 같은 것을 본다.
   ```bash
   tshark -r captures/cyclone-fastdds/reliable-fastdds-pub.pcap -Y "rtps.sm.wrEntityId == 0x00000102 && frame.number <= 43" -T fields -e frame.number -e ip.src -e _ws.col.Info -e rtps.sm.seqNumber -e rtps.bitmap.num_bits -e rtps.flag.final
   ```
   ```
   20	172.28.0.10	INFO_DST, ACKNACK -> Square	1	0	False
   24	172.28.0.11	INFO_DST, HEARTBEAT -> Square, Unknown[80]	2,1		False
   25	172.28.0.10	INFO_DST, ACKNACK -> Square	2	0	True
   32	172.28.0.11	INFO_DST, INFO_TS, DATA -> Square, Unknown[80]	2		
   33	172.28.0.11	INFO_DST, INFO_TS, DATA -> Square, HEARTBEAT -> Square, Unknown[80]	3,3,3		False
   36	172.28.0.10	INFO_DST, ACKNACK -> Square	4	0	True
   39	172.28.0.11	INFO_DST, INFO_TS, DATA -> Square, Unknown[80]	4		
   42	172.28.0.11	INFO_DST, INFO_TS, DATA -> Square, HEARTBEAT -> Square, Unknown[80]	5,5,5		False
   43	172.28.0.10	INFO_DST, ACKNACK -> Square	6	0	True
   ```
   이번에는 .11 (Fast DDS)이 writer, .10 (Cyclone)이 reader다. 앞의 캡처와 무엇이 다른지 적는다.

   <details>
   <summary>해설</summary>

   - HEARTBEAT보다 먼저 나간 reader의 ACKNACK이 이번에는 `1/0`이다 (프레임 20). 앞의 캡처에서는 `0/0`이었다.
   - 매칭 직후의 HEARTBEAT `HB 2-1` (24)이 앞의 `HB 12-11`과 같은 모양이다. 사용자 DATA는 2부터다.
   - Fast DDS는 HEARTBEAT를 DATA 두 번에 한 번 붙인다 (32는 DATA만, 33은 DATA + HB). ACKNACK도 그만큼만 온다.
   - Fast DDS의 사용자 DATA 앞에는 INFO_DST가 있다 (chapter7).

   </details>

#### 2.1.4 기대 결과

- writer는 HEARTBEAT로 번호 두 개 (firstSN, lastSN)를 알리고, reader는 ACKNACK으로 bitmapBase 하나와 비트 집합을 알린다. 손실이 없는 이 캡처에서는 집합이 늘 비어 있다.
- 매칭 직후의 HEARTBEAT는 firstSN이 lastSN보다 1 크다 (`12-11`, `2-1`).
- HEARTBEAT보다 먼저 나가는 reader의 ACKNACK이 있다. Fast DDS는 `0/0`, Cyclone은 `1/0`이다.

#### 2.1.5 이 chapter에서 답하지 않는 것

- 1-11 (Cyclone), 1 (Fast DDS)을 매칭 전에 쓴 이유, 곧 매칭이 언제 일어나는가 -> chapter11
- 구독 로그의 샘플이 전달된 DATA보다 적은 것 (reliable-cyclone-pub 84건 / 89건) -> chapter13

## 3. 규격 읽기

읽을 곳은 RTPS 2.5의 두 부분이다. 서브메시지가 무엇을 뜻하는지는 Sec. 8.3.8 (Messages 모듈), writer와 reader가 언제 무엇을 보내는지는 Sec. 8.4 (Behavior 모듈)에 있다.

### 3.1 서브메시지 셋

| 서브메시지 | 보내는 쪽 | 싣는 것 | 뜻 |
|---|---|---|---|
| HEARTBEAT | writer | firstSN, lastSN, Count, F, L | "내게는 firstSN부터 lastSN까지가 있다" (Sec. 8.3.8.6) |
| ACKNACK | reader | readerSNState (base와 집합), Count, F | "base - 1까지 모두 받았고, 집합의 번호는 받지 못했다" (Sec. 8.3.8.1) |
| GAP | writer | gapStart, gapList (base와 집합) | "gapStart부터 gapList.base - 1까지와 집합의 번호는 보내지 않는다" (Sec. 8.3.8.4) |

HEARTBEAT의 두 번호는 정의가 정확해야 한다 (Sec. 8.3.8.6).
- firstSN: writer가 가진 가장 작은 번호. 가진 것이 없으면 "아직 쓰지 않은 가장 작은 번호".
- lastSN: writer가 지금까지 쓴 가장 큰 번호.

규격의 예 4가 Lab 10-1의 모양이다. 10개를 썼는데 지금 가진 것이 없으면 firstSN = 11, lastSN = 10이다. `HB 12-11`은 "11까지 썼고 지금 보낼 수 있는 것은 없다"는 뜻이다. HEARTBEAT의 유효 조건도 이것과 맞는다. lastSN >= firstSN - 1이면 유효하다.

F 플래그는 두 서브메시지에서 뜻이 다르다. HEARTBEAT의 F는 "답하지 않아도 된다"이고, ACKNACK의 F는 "writer의 HEARTBEAT를 기다리지 않는다"이다. L 플래그 (liveliness)는 chapter14에서 다룬다.

ACKNACK의 집합 (SequenceNumberSet)은 base부터 256개 범위 안의 번호만 담고, 유효하려면 가장 작은 번호가 1 이상이어야 한다 (Sec. 8.3.5.5). 와이어에서는 bitmapBase >= 1이다 (Sec. 9.4.2.6). 이 조건이 3.8절에서 다시 나온다.

### 3.2 반드시 지킬 것

Sec. 8.4는 writer와 reader의 상태 머신을 길게 설명하지만, 그것은 참조 구현이고 구현이 그대로 따를 필요는 없다 (Sec. 8.4.3). 상호운용을 위해 지켜야 하는 것은 Sec. 8.4.2의 요구사항뿐이다. reliable에 해당하는 것을 추리면 다음과 같다.

writer (Sec. 8.4.2.2):
- 샘플을 HistoryCache에 들어온 순서대로 보낸다.
- 매칭된 reliable reader에게 주기적으로 HEARTBEAT를 보낸다. 가진 샘플이 없으면 보내지 않아도 된다. 엄격한 reliable이라면 reader가 모두 확인하거나 사라질 때까지 계속 보낸다.
- 빠졌다는 ACKNACK을 받으면 결국 답한다. 샘플을 다시 보내거나, 그 샘플이 상관없으면 GAP을, 더는 없으면 HEARTBEAT를 보낸다. 즉시 답해도 되고 미루어도 되며, 여러 ACKNACK에 한 번에 답해도 된다.

reader (Sec. 8.4.2.3):
- F 없는 HEARTBEAT를 받으면 결국 ACKNACK으로 답한다. 빠진 것이 없어도 답한다.
- 빠진 샘플이 있음을 HEARTBEAT로 알게 되면 F와 상관없이 ACKNACK으로 답한다. 단 L과 F가 함께 설정된 HEARTBEAT (liveliness만 알리는 것)에는 답하지 않아도 된다.
- 한 번 받았다고 확인한 번호를 나중에 다시 빠졌다고 하지 않는다.
- 평소에는 HEARTBEAT에 답할 때만 ACKNACK을 보낸다. 예외는 3.8절.

best-effort reader는 아무것도 보내지 않는다 (Sec. 8.4.2.3 첫 문단). best-effort 캡처에 사용자 HEARTBEAT도 ACKNACK도 없는 이유다. 응답을 미루는 시간, HEARTBEAT 주기 같은 시간 특성은 사용자가 바꿀 수 있어야 한다 (Sec. 8.4.2.1).

### 3.3 writer: ReaderProxy

reliable writer는 매칭된 reader마다 ReaderProxy 하나를 둔다 (StatefulWriter, Sec. 8.4.7.4). 2.5 판의 ReaderProxy가 기억하는 것은 세 가지다 (Sec. 8.4.7.5).
- highestSentChangeSN: 그 reader에게 보낸 가장 큰 번호. 이보다 큰 번호가 HistoryCache에 있으면 아직 보내지 않은 것이다.
- acknowledgedChanges: reader가 받았다고 확인한 번호. ACKNACK은 늘 "base - 1까지 모두"를 확인하므로 사실상 번호 하나다.
- requestedChanges: reader가 다시 보내 달라고 한 번호의 집합.

표 8.52에는 ChangeForReaderStatusKind (UNSENT, UNACKNOWLEDGED, REQUESTED, ACKNOWLEDGED, UNDERWAY)라는 이름이 남아 있지만, 2.5의 ReaderProxy 속성 (표 8.61)에는 change마다의 상태가 없다. Sec. 8.4.15.1도 change마다 상태를 두지 말고 번호 몇 개로 나타내라고 권한다. 다른 자료에서 이 이름들을 보면 같은 것을 change마다 적은 것으로 읽으면 된다.

reader 하나에 대한 writer의 동작은 표 8.66의 전이 T1 ~ T16이다 (Sec. 8.4.9.2). 상태 이름으로 묶으면 세 갈래가 동시에 진행된다.
- 보내기: 보내지 않은 change가 있으면 (pushing) 다음 번호를 보낸다 (T4). 사이에 HistoryCache에서 지운 번호가 있으면 그 구간을 GAP으로 먼저 알린다.
- 알리기: 확인받지 못한 change가 있으면 (announcing) heartbeatPeriod마다 HEARTBEAT를 보낸다 (T7). 모두 확인받으면 멈춘다 (idle, T5).
- 고치기: ACKNACK을 받으면 확인된 번호와 요청을 기록한다 (T8). 요청이 있으면 must_repair에 들어가고, nackResponseDelay가 지나면 (T11) 요청받은 번호를 다시 보낸다. HistoryCache에 없는 번호는 GAP으로 답한다 (T12).

손실 하나가 메워지는 흐름은 다음과 같다.

```mermaid
sequenceDiagram
    participant W as writer
    participant R as reader
    W->>R: DATA 1
    W-xR: DATA 2 (손실)
    W->>R: DATA 3 + HB 1-3
    Note right of R: 2가 빠졌다<br/>heartbeatResponseDelay 뒤
    R->>W: ACKNACK 2/1:1
    Note left of W: 1까지 확인, 2 요청<br/>nackResponseDelay 뒤
    W->>R: DATA 2 + HB 1-3
    Note right of R: 2, 3을 순서대로 전달
    R->>W: ACKNACK 4/0
```

### 3.4 reader: WriterProxy와 번호의 네 상태

reliable reader는 매칭된 writer마다 WriterProxy 하나를 둔다 (StatefulReader, Sec. 8.4.10.3). reliable이면서 상태를 두지 않는 reader는 없다 (Sec. 8.4.11.2). WriterProxy는 그 writer의 번호마다 넷 가운데 하나의 상태를 둔다 (Sec. 8.4.10.5).

| 상태 | 뜻 | 들어가는 때 |
|---|---|---|
| UNKNOWN | writer에 있는지 모른다. 처음에는 모든 번호가 이 상태다 | 매칭 |
| MISSING | writer에 있는데 받지 못했다 | HEARTBEAT의 lastSN 이하 (missing_changes_update) |
| RECEIVED | 받았다 | DATA |
| NOT_AVAILABLE | 받지 않는다. writer가 걸렀거나 (NA_FILTERED) 지웠거나 (NA_REMOVED) 이유를 모른다 (NA_UNSPECIFIED) | GAP, 또는 HEARTBEAT의 firstSN 미만 (lost_changes_update) |

DataReader가 볼 수 있는 것은 그 번호와 그 앞의 모든 번호가 RECEIVED나 NOT_AVAILABLE인 change뿐이다. 그 가장 큰 번호가 available_changes_max다 (Sec. 8.4.10.4). 순서와 빠짐없음은 이 규칙에서 나온다.

reader의 동작은 표 8.77이다 (Sec. 8.4.12.2). HEARTBEAT를 받으면 상태를 고치고 (T7), F가 없거나 MISSING이 있으면 heartbeatResponseDelay 뒤에 ACKNACK을 보낸다 (T2 ~ T5). ACKNACK의 base는 available_changes_max + 1이고 집합은 MISSING인 번호다. 256개가 넘으면 작은 번호부터 담는다.

Lab 10-1의 `HB 12-11`을 받은 Fast DDS reader로 따라가 보면, lastSN 11까지가 MISSING이 되었다가 firstSN 12 미만이라 모두 NOT_AVAILABLE이 된다. available_changes_max는 11이고, 그래서 ACKNACK이 `12/0`이다.

### 3.5 시간 매개변수

| 매개변수 | 누가 | 뜻 | 규격의 기본값 |
|---|---|---|---|
| heartbeatPeriod | writer | 확인받지 못한 것이 있을 때 HEARTBEAT를 보내는 주기 | 없음 |
| nackResponseDelay | writer | ACKNACK의 요청에 답하기 전에 기다리는 시간 | 200 ms |
| nackSuppressionDuration | writer | 보낸 뒤 이 시간 안에 온 같은 번호의 요청은 무시 | 0 |
| heartbeatResponseDelay | reader | HEARTBEAT에 ACKNACK으로 답하기 전에 기다리는 시간 | 500 ms |
| heartbeatSuppressionDuration | reader | 앞 HEARTBEAT 뒤 이 시간 안에 온 HEARTBEAT는 무시 | 0 |

기본값은 Sec. 8.4.7.1과 8.4.10.1의 "Default Timing-Related Values"에 있다. 기다리는 이유는 응답을 모으기 위해서다. reader 여럿이 같은 HEARTBEAT에 한꺼번에 답하거나 같은 샘플을 요청할 때, 조금 기다리면 한 번에 답할 수 있다 (Sec. 8.4.2.2, 8.4.2.3의 "message storms"). 대가는 손실 뒤의 지연이다. 두 벤더가 고른 값은 6절에 있다.

### 3.6 Count

HEARTBEAT와 ACKNACK에는 Count가 있다. 경로가 둘인 네트워크에서 같은 서브메시지가 두 번 도착할 수 있고, 받는 쪽은 Count가 앞의 것보다 크지 않으면 같은 것으로 보고 버린다 (Sec. 8.3.8.1, 8.3.8.6, 8.4.15.7). Count를 writer 하나에 하나 둘지 reader마다 둘지는 구현이 정한다. 32비트 정수라 한 바퀴 돌 수 있으므로 비교는 modular arithmetic으로 한다 (Sec. 8.4.15.7). 곧 두 값의 차이를 부호 있는 수로 보고 양수면 새것이다.

### 3.7 매칭 전에 쓴 샘플

Lab 10-1에서 Cyclone은 1-11을 매칭 전에 썼고, 매칭 직후 `HB 12-11`을 보냈다. DURABILITY QoS가 기본값 VOLATILE이면 writer는 그때 모르던 reader를 위해 샘플을 보관하지 않아도 된다 (DDS 1.4 Sec. 2.2.3 표, 2.2.3.4). 그래서 새 reader에게는 매칭 뒤에 쓴 것만 보내고, HEARTBEAT의 firstSN으로 "그 앞은 기다리지 말라"를 알린다. reader 쪽에서는 3.4절의 lost_changes_update가 그 앞을 NOT_AVAILABLE로 만든다.

규격의 ReaderProxy는 highestSentChangeSN을 0에서 시작한다 (Sec. 8.4.7.5 new). 글자 그대로면 HistoryCache에 남은 모든 change를 새 reader에게 보낸다. 이것은 늦게 온 reader에게도 주는 DURABILITY TRANSIENT_LOCAL의 동작이고 (chapter13), VOLATILE reader에게는 매칭 시점의 마지막 번호에서 시작해야 한다. 두 벤더도 그렇게 한다 (6절).

### 3.8 HEARTBEAT 전의 ACKNACK과 bitmapBase 0

Lab 10-1의 두 캡처에서 reader는 HEARTBEAT를 받기 전에 ACKNACK을 보냈다. 규격은 reader가 writer를 처음 찾았을 때 최적화로 이렇게 할 수 있고, writer는 답하지 않아도 된다고 한다 (Sec. 8.4.2.3). pre-emptive ACKNACK이라고 부른다.

Fast DDS가 보낸 `0/0`은 bitmapBase가 0이다. 3.1절의 조건 (bitmapBase >= 1)을 어기므로 이 ACKNACK은 무효다 (Sec. 8.3.8.1). 규격은 무효인 서브메시지를 받으면 같은 메시지의 나머지도 무효로 보라고 한다 (Sec. 8.3.4.1 규칙 6). Cyclone의 `1/0`은 유효하다. "0까지 받았다", 곧 아무것도 확인하지 않고 아무것도 요청하지 않는다는 뜻이다.

reliable-cyclone-pub에서 Cyclone이 `0/0`에 답하지 않은 것은 bitmapBase 때문이 아니다. 그 ACKNACK들 (33-46)은 Fast DDS reader의 정보 (SEDP DATA(r))가 Cyclone에 도착한 47보다 앞이었고, Cyclone은 모르는 reader의 ACKNACK을 버린다 (6절). 두 경우 모두 writer는 답할 의무가 없다.

규격 문언대로라면 `0/0`은 버려야 하지만, 그러면 Fast DDS reader가 보내는 첫 ACKNACK이 늘 버려지고 같은 메시지의 뒤도 함께 버려진다. Cyclone도 이것을 받아들이도록 예외를 두었다 (6절). mdds도 `0/0` 하나만은 `1/0`과 같은 것, 곧 "아무것도 받지 않았고 아무것도 요청하지 않는다"로 읽는다 (4.1절). bitmapBase 0에 비트가 있거나 bitmapBase가 음수인 ACKNACK은 그대로 무효다.

## 4. 구현

### 4.1 설계

`reliable` 모듈은 chapter7의 메시지 계층 위에 있고, 소켓도 시계도 쓰지 않는다. 입력과 출력은 다음과 같다.

| 입력 | 출력 |
|---|---|
| 받은 ACKNACK / DATA / HEARTBEAT / GAP과 그 메시지의 `Receiver` 상태 (chapter7) | 무시했으면 그 이유 (`Ignored`) |
| 현재 시각 `now: Duration` (드라이버가 정한 기준 시점부터의 시간) | 보낼 서브메시지와 목적지 (`Transmit`) |
| 사용자 요청: change 쓰기, 매칭 추가와 제거 | 순서대로 전달할 change (reader) |
| | 다음에 `poll`을 불러야 하는 시각 (`next_deadline`) |

시각을 밖에서 받으므로 시험은 "200 ms가 지났다"를 기다리지 않고 값으로 넣는다. 타이머는 "언제 불러 달라"는 시각으로만 존재한다.

| 파일 | 타입 | 하는 일 |
|---|---|---|
| `writer.rs` | `StatefulWriter`, `WriterConfig`, `ReaderProxyConfig`, `ReaderDurability` | 3.3절. `new_change`, `matched_reader_add` / `remove`, `handle_acknack`, `poll`, `next_deadline`, `is_acked_by_all` |
| `reader.rs` | `StatefulReader`, `ReaderConfig`, `WriterProxyConfig` | 3.4절. `matched_writer_add` / `remove`, `handle_data`, `handle_heartbeat`, `handle_gap`, `poll`, `next_deadline` |
| `mod.rs` | `Transmit`, `Ignored` | 출력 묶음과 무시한 이유, Count 비교 |

writer는 HistoryCache를 갖지 않는다. change를 넣고 지우는 것은 호출하는 쪽이고, writer는 `poll`할 때 trait `WriterHistory` (번호로 change 찾기, 가장 작은 번호, 가장 큰 번호, 어떤 번호 다음 번호)로 빌려 본다. `mod.rs`가 chapter8의 `HistoryCache`에 이 trait를 구현한다. writer의 HistoryCache에는 그 writer의 change만 있으므로 번호만으로 찾는다. change는 chapter8의 `CacheChange`이고, reader가 전달하는 것도 같은 타입이다.

`Ignored`는 다음과 같다. `Invalid`일 때만 드라이버가 메시지의 나머지를 버린다 (3.8절).

| 변이 | 언제 |
|---|---|
| `Invalid` | Sec. 8.3.8의 유효 조건을 어겼다 (chapter7의 `is_valid()`). 단 ACKNACK `0/0`은 `1/0`으로 읽고 받아들인다 (3.8절) |
| `NotForThisEndpoint` | 다른 참가자나 다른 엔드포인트에게 온 것이다 |
| `UnknownRemote` | 매칭되지 않은 상대가 보냈다 |
| `OldCount` | Count가 앞의 것보다 크지 않다 |
| `Suppressed` | heartbeatSuppressionDuration 안에 온 HEARTBEAT다 |
| `Duplicate` | 이미 받았거나 기다리지 않는 번호의 DATA다 |

규격이 정하지 않아 mdds가 고른 것은 다음과 같다. 근거와 버린 대안은 [저자 노트](../../docs-for-agent/notes/10-reliable.md#결정)에 있다.
- HEARTBEAT는 reader마다 보내고 readerId에 그 reader를 적는다. VOLATILE reader는 매칭 시점에 따라 firstSN이 다르기 때문이다.
- 매칭하면 바로 그 reader에게 HEARTBEAT를 하나 보낸다. firstSN으로 "그 앞은 기다리지 말라"를 알린다 (두 벤더도 보낸다).
- DATA를 보내면 같은 메시지에 HEARTBEAT (F 없음)를 붙인다 (piggyback, Sec. 8.4.15.4). 확인을 빨리 받아 HistoryCache를 빨리 비우는 대신 ACKNACK이 DATA만큼 온다.
- heartbeatPeriod는 1초다. 나머지 시간 값은 3.5절의 규격 기본값이다. 모두 `WriterConfig`, `ReaderConfig`의 공개 필드라 바꿀 수 있다.
- reader의 ACKNACK은 늘 F를 설정한다. F 없는 ACKNACK을 받은 writer는 HEARTBEAT로 답한다.
- reader는 pre-emptive ACKNACK을 보내지 않고, 보내는 ACKNACK의 bitmapBase는 늘 1 이상이다. Cyclone은 `0/0`을 정해 둔 벤더에게서 온 것만 고쳐 받기 때문이다.
- writer는 ACKNACK `0/0` (Fast DDS의 매칭 직후 ACKNACK)을 `1/0`으로 읽어 받아들이고, 다른 ACKNACK과 같이 F가 없으면 HEARTBEAT로 답한다. 보낸 벤더로 가리지 않는다. 그 밖의 무효 ACKNACK은 `Invalid`로 무시한다.
- Count는 writer의 HEARTBEAT에 하나, reader의 ACKNACK에는 writer마다 하나를 두고, 차이의 부호로 비교한다.

### 4.2 Lab 10-2: 상태 머신 쓰기

#### 4.2.1 목표

4.1절의 설계를 `my-code/crates/mdds-rtps/src/reliable/`에 쓰고 단위 테스트로 확인한다.

#### 4.2.2 준비

1.1절의 `my-code/`. chapter7의 `Receiver`, `AckNack`, `Heartbeat`, `Gap`, `Data`, `SequenceNumberSet`을 쓴다.

#### 4.2.3 절차

1. `mod.rs`에 `Transmit`과 `Ignored`, Count 비교를 둔다. Count 비교는 한 줄이다.

   `crates/mdds-rtps/src/reliable/mod.rs`
   ```rust
   pub(crate) fn count_is_newer(new: Count, old: Option<Count>) -> bool {
       match old {
           None => true,
           Some(old) => new.wrapping_sub(old) > 0,
       }
   }
   ```
2. `writer.rs`에 ReaderProxy를 둔다. 3.3절의 세 속성에, 고치기 상태의 시각 (`repair_at`)과 다음 `poll`에서 보낼 HEARTBEAT 표시, 마지막 ACKNACK의 Count를 더한다. `handle_acknack`은 T8을 그대로 옮긴다.

   `crates/mdds-rtps/src/reliable/writer.rs`
   ```rust
   // T8: acked_changes_set(readerSNState.base - 1). 쓰지도 않은 번호까지 확인할 수는 없다.
   let state = &acknack.reader_sn_state;
   let acked = SequenceNumber((state.base().0 - 1).min(last_change_sn.0));
   if acked > proxy.acked {
       proxy.acked = acked;
       proxy.requested = proxy.requested.split_off(&SequenceNumber(acked.0 + 1));
       proxy.last_sent = proxy.last_sent.split_off(&SequenceNumber(acked.0 + 1));
   }
   ```
   그 앞에서 유효성 (`is_valid`), 목적지, 매칭 여부, Count를 차례로 보고 맞지 않으면 `Ignored`를 돌려준다.
3. `poll`은 reader마다 고치기 (T11, T12), 보내기 (T4), HEARTBEAT (piggyback, 매칭 직후, 주기 T7) 순서로 서브메시지를 모아 `Transmit` 하나로 돌려준다. HEARTBEAT의 firstSN은 그 reader에게 의미 있는 change 가운데 HistoryCache에 남은 가장 작은 번호, 없으면 lastSN + 1이다 (3.1절).
4. `reader.rs`에 WriterProxy를 둔다. 번호마다 상태를 저장하지 않고 다음처럼 나타낸다.
   - `available_max`: 이 번호까지는 RECEIVED 또는 NOT_AVAILABLE.
   - `received`: 그보다 큰데 먼저 도착한 change.
   - `not_available`: 그보다 큰 NOT_AVAILABLE 구간 (시작 -> 끝). GAP과 HEARTBEAT는 아주 넓은 범위를 알릴 수 있어 번호마다 저장하지 않는다.
   - `last_available`: HEARTBEAT lastSN의 최댓값. 나머지 가운데 이 이하는 MISSING, 그보다 크면 UNKNOWN.

   새 change가 들어오거나 구간이 생길 때마다 앞에서부터 꺼낸다.

   `crates/mdds-rtps/src/reliable/reader.rs`
   ```rust
   loop {
       let next = SequenceNumber(self.available_max.0 + 1);
       if let Some(change) = self.received.remove(&next) {
           out.push(change);
           self.available_max = next;
       } else if let Some(end) = self.is_not_available(next) {
           // 구간 안에 이미 받은 change가 있으면 그 앞까지만 건너뛴다.
           let stop = self
               .received
               .range(next..=end)
               .next()
               .map_or(end, |(seq, _)| SequenceNumber(seq.0 - 1));
           self.available_max = stop;
       } else {
           break;
       }
   }
   ```
5. 단위 테스트를 쓴다. 완성본의 테스트는 다음과 같다.

   | 대상 | 테스트 | 확인하는 것 |
   |---|---|---|
   | writer | `volatile_reader_gets_heartbeat_that_skips_changes_written_before_matching` | 11개를 쓴 뒤 매칭하면 `HB 12-11` |
   | writer | `transient_local_reader_gets_the_history` | TRANSIENT_LOCAL reader에게는 남은 change를 보낸다 |
   | writer | `new_change_is_pushed_with_a_piggybacked_heartbeat` | DATA 1 + HB 1-1, 그 뒤 주기 타이머 |
   | writer | `periodic_heartbeat_repeats_until_everything_is_acknowledged` | 주기 HEARTBEAT가 확인 뒤 멈춘다 |
   | writer | `requested_change_is_resent_after_nack_response_delay` | 요청은 nackResponseDelay 뒤에, 그 reader를 가리켜 다시 보낸다 |
   | writer | `requested_changes_no_longer_in_the_cache_become_one_gap` | 지운 2, 3의 요청은 GAP 2-3 하나로 |
   | writer | `changes_removed_before_sending_are_announced_with_a_gap` | 보내기 전에 지운 1, 2는 GAP으로 |
   | writer | `fast_dds_preemptive_acknack_0_0_is_read_as_1_0` | `0/0`은 받아들이고, F가 없으니 HEARTBEAT로 답한다 |
   | writer | `other_acknacks_with_invalid_bitmap_base_are_ignored` | bitmapBase 0에 비트가 있거나 음수이면 `Invalid` |
   | writer | `acknack_from_unknown_reader_or_for_another_writer_is_ignored`, `acknack_with_old_count_is_ignored` | 목적지, 매칭, Count |
   | writer | `non_final_acknack_is_answered_with_a_heartbeat` | F 없는 `1/0`에 F를 설정한 `HB 1-0` |
   | writer | `acknack_cannot_acknowledge_changes_not_yet_written`, `nack_suppression_ignores_requests_that_arrive_too_soon`, `removed_reader_no_longer_holds_back_acknowledgement` | 확인의 상한, nackSuppressionDuration, 매칭 제거 |
   | reader | `first_heartbeat_tells_the_reader_not_to_wait_for_older_changes` | `HB 12-11`에 heartbeatResponseDelay 뒤 `ACKNACK 12/0` |
   | reader | `acknack_bitmap_base_is_never_zero` | 아무것도 받지 않은 reader의 ACKNACK도 `1/0` |
   | reader | `data_is_delivered_in_order_and_once` | 2, 3, 1 순서로 와도 1, 2, 3 한 번씩 |
   | reader | `heartbeat_reveals_missing_changes_and_reader_asks_for_them` | F를 설정한 HEARTBEAT라도 빠진 것이 있으면 `2/4:1011` |
   | reader | `final_heartbeat_with_nothing_missing_needs_no_answer`, `liveliness_heartbeat_with_final_flag_needs_no_answer` | 답하지 않는 경우 |
   | reader | `gap_lets_delivery_skip_changes_the_writer_will_not_send`, `overlapping_gaps_are_merged` | GAP의 두 묶음, 구간 합치기 |
   | reader | `heartbeat_first_sn_marks_older_changes_lost` | firstSN 미만은 기다리지 않는다 |
   | reader | `heartbeat_with_old_count_or_too_soon_is_ignored`, `submessages_for_other_readers_or_from_unknown_writers_are_ignored`, `invalid_submessages_are_reported` | `Ignored`의 각 경우 |
   | reader | `acknack_carries_at_most_256_missing_changes_from_the_smallest`, `removed_writer_is_forgotten` | 256개 상한, 매칭 제거 |
6. 검사한다.
   ```bash
   cargo fmt --check && cargo clippy --workspace --all-targets -- -D warnings && cargo test -p mdds-rtps --lib reliable::
   ```

#### 4.2.4 기대 결과

`cargo test -p mdds-rtps --lib reliable::`의 마지막 줄이 다음과 같다 (완성본은 writer 15, reader 14, Count 비교 1). 테스트 수가 같을 필요는 없고 표의 항목이 있는지만 본다.
```
test result: ok. 30 passed; 0 failed; 0 ignored; 0 measured; 83 filtered out; finished in 0.00s
```

#### 4.2.5 확인 질문

- writer가 5까지 썼고 HistoryCache에 3, 4, 5가 남았다. 매칭된 TRANSIENT_LOCAL reader에게 보내는 HEARTBEAT의 firstSN과 lastSN은?
- reader가 1, 2, 4를 받았고 HEARTBEAT `1-6`을 받았다. ACKNACK의 readerSNState는?

#### 4.2.6 실패하면

- `Guid`에는 순서가 없어 `BTreeMap<Guid, _>`의 key로 쓸 수 없다. 완성본은 GUID 16바이트를 key로 쓴다. `HashMap`도 되지만 `poll`의 출력 순서가 실행마다 달라져 Lab 10-3의 시드 재현이 깨진다.
- HEARTBEAT의 lastSN을 HistoryCache의 가장 큰 번호로 쓰면, 지운 change가 있을 때 3.1절의 정의 (지금까지 쓴 가장 큰 번호)와 달라진다.
- ACKNACK 집합에 `insert`가 `false`를 돌려주면 base에서 256 이상 떨어진 번호다. 작은 번호부터 넣고 넘치는 것은 버린다 (3.4절).

### 4.3 Lab 10-3: 손실, 중복, 재정렬을 넣은 시험

#### 4.3.1 목표

writer와 reader를 가짜 네트워크로 잇고, 네트워크가 메시지를 잃고 겹치고 순서를 바꾸어도 reader가 1부터 N까지를 순서대로 한 번씩 전달하는지 본다.

#### 4.3.2 준비

시험은 [`crates/mdds-rtps/tests/reliable_lossy_network.rs`](../../crates/mdds-rtps/tests/reliable_lossy_network.rs)다. 시각을 시험이 정하므로 시험 속 수백 초가 실제로는 1초 안에 지나간다.

#### 4.3.3 절차

1. 시험의 구조를 읽는다.
   - 네트워크: 보낸 메시지마다 손실 확률, 중복 확률, 0부터 상한 사이의 지연을 정한다. 지연이 서로 달라 순서가 바뀐다. 메시지는 chapter7의 `Message::encode`로 바이트가 되었다가 `Message::decode`로 돌아온다.
   - 난수: 시드를 정한 xorshift다. 실패하면 메시지에 시드가 찍히고, 그 시드로 같은 실행을 되풀이할 수 있다.
   - 시각: 다음 쓰기, 다음 도착, `writer.next_deadline()`, `reader.next_deadline()` 가운데 가장 이른 것으로 건너뛴다.
   - writer 쪽은 모든 reader가 확인한 change를 HistoryCache에서 지운다 (`is_acked_by_all`).
2. 실행한다.
   ```bash
   cargo test -p mdds-rtps --test reliable_lossy_network
   ```
3. writer의 `handle_acknack`에서 요청을 기록하는 줄 (`proxy.requested.insert(seq)`)을 지우고 다시 실행해 본다. 시험이 실패해야 한다. 확인한 뒤 되돌린다.

#### 4.3.4 기대 결과

```
test perfect_network_delivers_everything_in_order ... ok
test default_timing_values_also_recover_from_loss ... ok
test lossy_duplicating_reordering_network_still_delivers_everything_in_order ... ok

test result: ok. 3 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.93s
```
시간은 저자의 Apple M2 Pro에서 debug 빌드로 잰 값이다. 셋째 시험은 시드 300개로 샘플 200개씩 보낸다 (손실 0-50%, 중복 0-20%, 지연 0-50 ms). 둘째 시험은 3.5절의 규격 기본 시간 값으로 시드 20개를 실행한다. 절차 3의 변경에서는 `seed 0: 전달 순서나 개수가 다르다`로 실패한다.

#### 4.3.5 확인 질문

- 이 시험에서 HEARTBEAT를 잃으면 무엇이 그것을 메우는가? 마지막 ACKNACK을 잃으면?

## 5. 벤더와 맞춰 보기

### 5.1 Lab 10-4: 캡처를 정답으로

#### 5.1.1 목표

Lab 10-1의 두 캡처에서 한쪽 벤더가 보낸 서브메시지를 mdds에 넣고, mdds가 보낼 것을 다른 벤더가 실제로 보낸 것과 비교한다. 규격이 값을 정하는 것만 비교한다. reader의 ACKNACK readerSNState (3.4절)와 writer의 HEARTBEAT firstSN, lastSN (3.1절)이다. 응답 시각은 구현마다 다르므로 비교하지 않는다.

#### 5.1.2 준비

시험은 [`crates/mdds-rtps/tests/reliable_captures.rs`](../../crates/mdds-rtps/tests/reliable_captures.rs)다. 캡처를 읽는 코드는 chapter7의 `tests/common/mod.rs`다.

#### 5.1.3 절차

1. 시험 넷을 읽는다.
   - `mdds_reader_acknowledges_cyclone_writer_like_fast_dds_does`: reliable-cyclone-pub에서 Cyclone writer의 DATA와 HEARTBEAT를 mdds reader (Fast DDS reader의 GUID)에 넣는다. HEARTBEAT마다 mdds가 만든 ACKNACK 상태를, 같은 HEARTBEAT 뒤에 Fast DDS reader가 보낸 것과 비교한다. 첫 HEARTBEAT 앞의 ACKNACK (33-46)은 뺀다. 전달된 첫 샘플을 chapter6의 ShapeType으로 읽는다.
   - `mdds_reader_acknowledges_fast_dds_writer_like_cyclone_does`: reliable-fastdds-pub에서 같은 것을 반대 방향으로 한다.
   - `mdds_writer_announces_the_same_ranges_as_cyclone`: Cyclone writer 자리에 mdds writer를 두고, 매칭 전에 11개를 쓰고, 프레임 47 (Fast DDS의 DATA(r))에서 Fast DDS reader와 매칭하고, 캡처의 DATA마다 하나씩 쓰며, Fast DDS reader의 ACKNACK을 넣는다. mdds가 내는 HEARTBEAT 범위를 Cyclone의 것과 비교한다.
   - `fast_dds_preemptive_acknacks_from_a_matched_reader_are_answered`: 같은 writer가 Fast DDS reader와 처음부터 매칭되어 있었다면, 33-46의 `0/0`을 받아들이고 HEARTBEAT로 답하는지 본다.
2. 실행한다.
   ```bash
   cargo test -p mdds-rtps --test reliable_captures
   ```

#### 5.1.4 기대 결과

```
test fast_dds_preemptive_acknacks_from_a_matched_reader_are_answered ... ok
test mdds_reader_acknowledges_fast_dds_writer_like_cyclone_does ... ok
test mdds_writer_announces_the_same_ranges_as_cyclone ... ok
test mdds_reader_acknowledges_cyclone_writer_like_fast_dds_does ... ok

test result: ok. 4 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.00s
```
- mdds reader의 ACKNACK은 Fast DDS reader의 것 (`12/0`부터 `101/0`까지)과, Cyclone reader의 것 (`2/0`부터)과 모두 같다. 전달된 샘플은 12-100, 2-100이 순서대로 한 번씩이고, 첫 샘플은 chapter6 Lab 6-1의 `BLUE 161 156 20`이다.
- mdds writer의 HEARTBEAT 90개 (`12-11`, `12-12`, `13-13`, ...)가 Cyclone의 것과 같다. Fast DDS의 `0/0` 네 개는 그 reader와 아직 매칭하지 않았으므로 `UnknownRemote`로 무시된다 (Cyclone과 같다).
- 그 reader와 미리 매칭해 두면 `0/0` 네 개를 모두 받아들이고, 프레임마다 F를 설정한 `HB 12-11`로 답한다. 확인받을 것이 없기 때문이다.

#### 5.1.5 확인 질문

- mdds writer는 DATA마다 HEARTBEAT를 붙인다. Fast DDS writer 자리에 두고 reliable-fastdds-pub과 비교하면 무엇이 같고 무엇이 다른가?

### 5.2 Lab 10-5: mdds 둘의 reliable 통신

#### 5.2.1 목표

`reliable` 모듈을 chapter8, 9의 UDP 드라이버 (`Participant`)에 연결하고, mdds 컨테이너 둘이 실제 UDP로 번호 1-100을 주고받는다. 발행자 쪽에서 나가는 패킷의 20%를 버려도 구독자가 순서대로 빠짐없이 받는지, 그때 캡처에 무엇이 보이는지 본다.

#### 5.2.2 준비

Lab 10-4를 마친 `my-code/`다. mdds 컨테이너 `mdds1`, `mdds2` (chapter8 4.3.2)를 쓴다. 손실은 Linux의 `tc netem`으로 넣는다. 컨테이너 안에서 `tc`를 쓰려면 NET_ADMIN 권한이 필요하고, `docker/compose.yaml`의 mdds 서비스에 들어 있다.

엔드포인트 디스커버리 (SEDP)는 chapter11이다. 그래서 이 lab의 예제는 임시 규칙으로 매칭한다. SPDP로 mdds 참가자 (vendorId 02 48)를 발견하면, 그 참가자의 첫 사용자 엔드포인트 (writer `00 00 01 02`, reader `00 00 01 07`)와 매칭하고 그 참가자의 기본 유니캐스트 로케이터로 보낸다. 참가자가 사라지면 매칭을 푼다. 이 규칙은 예제에만 있고 라이브러리에는 없다.

#### 5.2.3 절차

1. `crates/mdds/src/participant.rs`에 reliable 엔드포인트를 더한다.
   - `create_reliable_writer`, `create_reliable_reader`: `StatefulWriter`와 그 HistoryCache (chapter8의 `HistoryCache`), `StatefulReader`와 전달된 change의 큐를 둔다.
   - `match_remote_reader`, `match_remote_writer` (와 `unmatch_*`): SEDP 대신 응용 프로그램이 상대의 GUID와 로케이터를 넣는다.
   - `write_reliable`: `to_payload`, `new_change`, `add_change` 뒤 바로 처리한다. `take_reliable`: 전달된 change를 `from_payload`로 꺼내고, 없으면 기다린다. `unacked_changes`: 아직 확인받지 못한 change의 수.
   - 받은 메시지는 `Receiver`로 읽으며 ACKNACK을 writer에, DATA, HEARTBEAT, GAP을 reader에 넘긴다. 내장 writer의 DATA는 넘기지 않는다 (chapter9). 어느 엔드포인트든 `Ignored::Invalid`를 돌려주면 그 메시지의 나머지를 버린다 (3.8절).
   - chapter9의 `process_pending`이 SPDP 다음에 writer와 reader의 `next_deadline()`을 보고, 지났으면 `poll(now)`해 `Transmit::to_message`의 바이트를 `locators`로 보낸다. 그 뒤 모든 reader가 확인한 change를 HistoryCache에서 지운다 (KEEP_ALL에 해당. HISTORY는 chapter13). 기다릴 때는 SPDP와 reliable 엔드포인트의 다음 할 일 가운데 이른 시각까지 기다린다.

   `code/crates/mdds/src/participant.rs`
   ```rust
   for (writer, cache) in &mut self.reliable_writers {
       if writer.next_deadline().is_some_and(|at| at <= now) {
           let transmits = writer.poll(now, &*cache);
           send_reliable(&self.transport, header, &transmits);
       }
       while let Some(min) = cache.seq_num_min() {
           if !writer.is_acked_by_all(min) {
               break;
           }
           cache.remove_change(writer.guid(), min);
       }
   }
   ```
   시험 `reliable_samples_arrive_in_order_over_udp`는 같은 프로세스의 참가자 둘을 서로 매칭하고 루프백으로 20개를 보낸다. 20개가 순서대로 오고, 그 뒤 writer의 HistoryCache가 빈다.
2. 예제 `crates/mdds/examples/reliable.rs`를 쓴다. `sub`는 reliable reader를 만들고 받은 번호를 모은 뒤 끝날 때 몇 개를, 순서대로 빠짐없이 받았는지 출력한다. `pub`는 매칭된 reader가 생길 때까지 기다리고, 번호를 쓰고, 모두 확인받을 때까지 기다린 뒤 끝난다. 확인받기 전에 끝나면 잃은 샘플을 다시 보낼 수 없기 때문이다. 매칭은 5.2.2절의 임시 규칙이다.
3. `my-code/`에서 검사를 실행한 뒤, `docker/`에서 이미지를 다시 빌드하고 컨테이너를 시작한다.
   ```bash
   cargo fmt --check && cargo clippy --workspace --all-targets -- -D warnings && cargo test --workspace
   cd ../docker
   docker compose build --build-arg WORKSPACE=my-code tools
   docker compose up -d --force-recreate mdds1 mdds2
   ```
4. 손실 없이. 터미널 둘을 쓰고 모두 `docker/`에서 실행한다. 구독자를 먼저 시작한다.
   ```bash
   # 터미널 1
   docker compose exec mdds1 reliable sub --interface 172.28.0.20 --seconds 15
   # 터미널 2
   docker compose exec mdds2 reliable pub --interface 172.28.0.21 --count 100 --period-ms 20
   ```
5. 20% 손실. mdds2의 eth0에서 나가는 패킷의 20%를 버리고 4단계를 되풀이한 뒤, 손실을 지운다.
   ```bash
   docker compose exec mdds2 tc qdisc add dev eth0 root netem loss 20%
   # 4단계의 터미널 1, 2
   docker compose exec mdds2 tc qdisc del dev eth0 root
   ```
6. 비교. 손실을 다시 건 채로 chapter8의 best-effort 예제를 실행한다.
   ```bash
   # 터미널 1
   docker compose exec mdds1 shapes sub --interface 172.28.0.20 --seconds 6
   # 터미널 2
   docker compose exec mdds2 shapes pub --interface 172.28.0.21 --peer 172.28.0.20:7411 --count 100 --period-ms 20
   ```

참고 캡처 [`reliable`](../../captures/mdds-mdds/README.md#reliable)과 [`reliable-loss`](../../captures/mdds-mdds/README.md#reliable-loss)는 4, 5단계를 `docker/capture-reliable-scenario.ts`로 실행해 mdds1 (구독자)에서 캡처한 것이다. 손실은 mdds2에서 나갈 때 일어나므로, 버린 패킷은 캡처에 없다.

#### 5.2.4 기대 결과

`cargo test --workspace`가 통과한다.

4단계와 5단계 모두 구독자는 1-100을 순서대로 빠짐없이 받는다. 아래는 5단계 참고 캡처의 출력이다 (guidPrefix의 프로세스 ID 자리는 실행마다 다르다). 발행자는 마지막을 쓴 때 32개를 아직 확인받지 못했고, 약 1초 뒤 모두 확인받았다. 4단계에서는 같은 자리가 `unacked 4`, 0.4초 뒤 `unacked 0`이었다.
```
participantId 0, guidPrefix 0248ac1c00150000004e0000, unicast 172.28.0.21:7411
writer 0248ac1c00150000004e0000:00000102
  0.101s matched reader 0248ac1c00140000009b0000:00000107
  2.410s wrote 100 samples, unacked 32
  3.431s unacked 0
```
```
participantId 0, guidPrefix 0248ac1c00140000009b0000, unicast 172.28.0.20:7411
reader 0248ac1c00140000009b0000:00000107
  1.238s matched writer 0248ac1c00150000004e0000:00000102
  4.669s unmatched 0248ac1c00150000004e0000
received 100, first Some(1), last Some(100), in order without gaps: true
```
마지막 줄의 `unmatched`는 발행자가 끝나며 보낸 떠남 (chapter9)이다.

캡처에서 보이는 것 (자세한 흐름은 캡처 README):
- 손실 없을 때 (`reliable`, 136 프레임): DATA마다 HEARTBEAT가 붙고 (4.1절의 piggyback), ACKNACK은 5개뿐이다. reader는 HEARTBEAT를 받고 heartbeatResponseDelay (500 ms, 3.5절) 뒤에 답하므로, 20 ms마다 오는 HEARTBEAT에 ACKNACK은 약 0.5초마다 하나다 (1.72, 2.22, 2.73, 3.24, 3.74초). 모두 bitmap이 비어 있다 (`25/0`, `49/0`, ...).
- 20% 손실 (`reliable-loss`, 116 프레임): 처음 도착한 DATA는 75개다. 첫 ACKNACK (프레임 28, 1.745초)은 bitmapBase 8, numBits 14로 빠진 번호를 요청한다. 그 0.2초 뒤 (nackResponseDelay 200 ms) 프레임 38이 8, 10, 14, 17, 21을 DATA 다섯으로 한 메시지에 다시 보내고, 끝에 `HB 8-31`을 붙인다. firstSN이 8인 것은 7까지는 확인받아 HistoryCache에서 지웠기 때문이다. 재전송도 잃을 수 있으므로 같은 일이 네 번 더 일어나고 (프레임 59, 82, 98, 100), 1-100이 캡처에 한 번씩 모두 나타난다. GAP은 없다. 지운 change가 없기 때문이다.

6단계의 best-effort 구독자는 같은 손실에서 `accepted 81, lost 18`을 출력한다 (참고 캡처를 만들 때의 한 번 실행). 잃은 샘플은 그대로 없다. `not for this reader`는 발행자의 SPDP DATA다 (chapter9).

#### 5.2.5 확인 질문

- 5단계에서 발행자가 마지막 샘플을 쓰자마자 끝난다면 (2단계의 "모두 확인받을 때까지 기다린다"가 없다면) 구독자는 무엇을 받는가?
- 손실을 mdds2가 아니라 mdds1 (구독자)에서 나가는 패킷에 걸면 무엇이 사라지고, 발행자의 동작은 어떻게 달라지는가?

#### 5.2.6 실패하면

- 구독자가 `received 0`이거나 앞 번호가 빠졌다면 구독자를 발행자보다 먼저 시작했는지 본다. 발행자는 mdds 참가자를 하나 찾으면 쓰기 시작하고, 그 뒤에 매칭된 reader에게는 앞의 샘플을 보내지 않는다 (VOLATILE, 3.7절). 발행자가 `no mdds reader found`로 끝나면 구독자가 실행 중이 아니었거나 `--interface`를 빠뜨린 것이다 (chapter9 5.2.6).
- `tc`가 `Operation not permitted`면 컨테이너에 NET_ADMIN 권한이 없다. `docker compose up -d --force-recreate mdds1 mdds2`로 다시 만든다.
- `tc qdisc add`가 `File exists`면 앞의 손실을 지우지 않은 것이다. `tc qdisc del dev eth0 root`를 먼저 실행한다.

벤더와의 reliable 상호운용은 SEDP로 엔드포인트를 매칭하는 chapter11에서 처음 일어난다.

## 6. 두 벤더는 어떻게 하는가

두 벤더의 reliable 코드를 고정한 커밋 (Cyclone DDS 11.0.1 `f2aaccb4`, Fast DDS 3.6.1)에서 읽은 결과다. 시간 값은 사용자 엔드포인트의 기본값이다.

| 항목 | Cyclone DDS | Fast DDS | mdds |
|---|---|---|---|
| 매칭 직후 reader의 ACKNACK | `1/0`, Count 0. 매칭 10 ms 뒤, HEARTBEAT를 볼 때까지 1초 간격 (`make_preemptive_acknack`) | `0/0`, F 없음. 매칭 70 ms 뒤, HEARTBEAT를 볼 때까지 간격을 두 배씩 (`perform_initial_ack_nack`. 캡처의 간격 143, 285, 565 ms) | 보내지 않는다 |
| bitmapBase 0인 ACKNACK을 받으면 | strict 설정이 아니면 eProsima, RTI, TwinOaks가 보낸 `0/0`만 base 1로 고쳐 받는다. 그 밖의 무효 ACKNACK은 메시지 나머지와 함께 버린다 (`validate_AckNack`) | 받는다. 빈 집합에 F가 없으면 매칭 직후 ACKNACK으로 보고 HEARTBEAT로 바로 답한다 (`StatefulWriter::process_acknack`) | `1/0`으로 읽어 받는다. 보낸 벤더로 가리지 않는다. F가 없으면 HEARTBEAT로 답한다. bitmapBase 0에 비트가 있거나 음수이면 `Invalid`로 무시 |
| 모르는 reader의 ACKNACK | 버린다 (`handle_AckNack`) | 처리하지 않는다 | `UnknownRemote` |
| 매칭 직후 writer의 HEARTBEAT | 보낸다 (약 1 ms 뒤) | 보낸다 | 보낸다 |
| HistoryCache가 비었을 때의 HEARTBEAT | firstSN = lastSN + 1 | reader 하나에게 보낼 때 firstSN = 다음 번호, lastSN = 그 - 1. 여럿에게 한 번에 보낼 때는 보내지 않는다 | firstSN = lastSN + 1 |
| HEARTBEAT를 DATA에 붙이는 조건 | 앞 쓰기와 다른 패킷이고 앞 HEARTBEAT에서 100 us가 지났을 때. 띄엄띄엄 쓰면 DATA마다 (`ddsi_writer_hbcontrol_piggyback`) | history가 가득 찼거나, 모두 확인한 다음 번호가 HistoryCache의 가장 작은 번호보다 작을 때 (`send_heartbeat_piggyback_nts_`). 캡처에서는 두 번에 한 번 | DATA를 보낼 때마다 |
| 주기 HEARTBEAT | 100 ms에서 시작해 쓰기가 없으면 늘린다 (최대 8 s). 모두 확인하면 멈춘다 | 3 s (SEDP 1 s). 확인받지 못한 것이 없으면 멈춘다 | 1 s. 확인받지 못한 reader에게만 |
| 요청에 답하기까지 | 기다리지 않고 바로 다시 보낸다 | 5 ms (SEDP 100 ms) | 200 ms (규격 기본값) |
| HEARTBEAT에 답하기까지 | 새로 빠진 것이 있거나 확인할 번호가 늘었으면 바로, 아니면 10 ms 뒤 | 5 ms (SEDP 10 ms) | 500 ms (규격 기본값) |
| ACKNACK의 F | 늘 설정한다 | 빠진 것이 없을 때만 설정한다 | 늘 설정한다 |
| Count 비교 | 32비트 차이의 부호. 500 ms가 지나면 작은 Count도 받는다 | 32비트 부호 없는 크기 비교 (한 바퀴 돌면 어긋난다) | 32비트 차이의 부호 |
| 매칭 전 샘플 (VOLATILE) | reader가 없으면 보관하지 않는다. 새 reader는 매칭 시점의 번호에서 시작 | 새 reader는 매칭 시점에서 시작. HistoryCache에 남은 것은 GAP 하나로 알린다 | 새 reader는 매칭 시점에서 시작. HEARTBEAT firstSN으로 알린다 |
| GAP 묶기 | 연속 구간과 256개 안의 비트 집합 | 연속 구간과 256개 안의 비트 집합 (`RTPSGapBuilder`) | 연속 구간마다 GAP 하나 |

근거: Cyclone `src/core/ddsi/src/ddsi_receive.c`, `ddsi_acknack.c`, `ddsi_hbcontrol.c`, `src/core/ddsi/defconfig.c`. Fast DDS `src/cpp/rtps/writer/StatefulWriter.cpp`, `src/cpp/rtps/reader/WriterProxy.cpp`, `StatefulReader.cpp`, `include/fastdds/rtps/attributes/WriterAttributes.hpp`, `ReaderAttributes.hpp`, `src/cpp/rtps/builtin/discovery/endpoint/EDPSimple.cpp`. 함수와 줄 번호는 [저자 노트](../../docs-for-agent/notes/10-reliable.md#확인한-것-2026-11-17)에 있다.

캡처에서 본 것 가운데 이 표로 설명되는 것이 있다.
- best-effort-cyclone-pub에서 Fast DDS가 SEDP의 `ACKNACK 1/1:1` (22)을 받고 DATA(r) (32)를 보내기까지 100 ms가 걸린 것은 Fast DDS SEDP writer의 요청 응답 지연 100 ms와 맞는다. Cyclone은 기다리지 않고 바로 다시 보낸다.
- best-effort-fastdds-pub에서 Fast DDS의 SEDP writer는 DATA(w) (17)에 HEARTBEAT를 붙이지 않았고, 약 1초 뒤 (47) `HB 1-1`을 보내 그 확인 `2/0` (48)을 받았다. SEDP의 주기 1초와 맞는다.
- 두 벤더의 시간 값은 규격의 기본값보다 훨씬 짧다. 상호운용은 시간 값에 의존하지 않으므로 어느 값으로도 통신은 되고, 다른 것은 손실 뒤에 다시 받기까지의 지연이다.

## 7. 스스로 확인하기

명령이나 수치를 외웠는지가 아니라 동작의 원리를 이해했는지 확인하는 질문이다. 먼저 스스로 답해 본 뒤 "해설"을 펼쳐 비교해 보라.

1. 동료가 묻는다. "`HB 12-11`은 firstSN이 lastSN보다 크니 잘못된 HEARTBEAT 아닌가?"

   <details>
   <summary>해설</summary>

   유효한 HEARTBEAT다. 유효 조건은 lastSN >= firstSN - 1이고 (RTPS 2.5 Sec. 8.3.8.6), lastSN = firstSN - 1은 "가진 것이 없다"는 뜻이다. lastSN은 지금까지 쓴 가장 큰 번호 (11), firstSN은 가진 것이 없을 때 아직 쓰지 않은 가장 작은 번호 (12)다. 이 writer는 11까지 썼지만 이 reader에게 보낼 수 있는 것이 없다. reader는 이것을 받고 11 이하를 기다리지 않는다 (NOT_AVAILABLE). 그래서 ACKNACK이 `12/0`이다.

   </details>

2. reliable writer가 HEARTBEAT를 전혀 보내지 않고 DATA만 보낸다면 어떤 손실을 reader가 알아챌 수 없는가?

   <details>
   <summary>해설</summary>

   마지막 DATA들의 손실이다. 3을 잃고 4를 받으면 reader는 3이 빠졌음을 알 수 있지만, 마지막 5를 잃으면 뒤에 올 DATA가 없어 5가 있었다는 것조차 모른다. HEARTBEAT의 lastSN이 "여기까지 썼다"를 알려야 reader가 MISSING을 알고 요청한다. 그래서 규격은 확인받지 못한 것이 있는 동안 writer가 HEARTBEAT를 계속 보내라고 한다 (Sec. 8.4.2.2). 반대로 확인을 모두 받았으면 보낼 이유가 없어 멈춘다.

   </details>

3. reader가 5를 확인한 뒤 (`ACKNACK 6/0`), writer가 HistoryCache를 비웠다. 그 뒤 reader가 실수로 `ACKNACK 3/1:1` (3을 요청)을 보낸다면 규격상 무엇이 잘못인가? writer는 어떻게 답할 수 있는가?

   <details>
   <summary>해설</summary>

   reader가 규칙을 어겼다. 한 번 확인한 번호는 나중에 다시 빠졌다고 하지 않는다 (Sec. 8.4.2.3). writer가 이런 ACKNACK을 받았는데 그 샘플이 아직 있으면 보내라고 규격은 권하지만 (같은 절), 이미 지웠으면 GAP이나 HEARTBEAT로 "없다"고 알릴 수밖에 없다. 확인을 받은 뒤 지울 수 있다는 것이 writer가 메모리를 돌려받는 근거이고, 이 규칙이 그것을 보장한다. mdds writer는 이미 확인된 번호의 요청을 기록하지 않는다.

   </details>

4. 같은 참가자 안에 같은 토픽의 VOLATILE reader 둘이 있고 하나는 먼저, 하나는 writer가 20개를 쓴 뒤 매칭되었다. writer가 readerId를 ENTITYID_UNKNOWN으로 한 HEARTBEAT 하나 (`HB 1-20`)를 그 참가자에게 보내면 무엇이 문제인가?

   <details>
   <summary>해설</summary>

   readerId가 ENTITYID_UNKNOWN이면 그 참가자의 매칭된 reader 모두가 받는다 (Sec. 8.3.8.6). 늦게 매칭된 reader는 1-20이 writer에 있다고 알게 되어 (MISSING) 요청하고 기다린다. writer는 VOLATILE reader에게 매칭 전 샘플을 보내지 않으므로 GAP으로 답해야 하고, 그동안 그 reader의 전달이 멈춘다. reader마다 firstSN이 다르면 HEARTBEAT를 reader마다 readerId를 적어 보내는 편이 맞고, mdds는 그렇게 한다. 멀티캐스트로 한 번에 보내고 싶다면 GAP으로 매칭 전 구간을 먼저 알리는 방법 (Fast DDS)도 있다.

   </details>

5. 규격 기본값 (nackResponseDelay 200 ms, heartbeatResponseDelay 500 ms)과 두 벤더의 값 (5 ms 안팎)은 크게 다르다. 기다리는 시간을 길게 잡으면 무엇을 얻고 무엇을 잃는가?

   <details>
   <summary>해설</summary>

   얻는 것은 응답을 모을 시간이다. reader 여럿이 같은 HEARTBEAT에 답하거나 같은 샘플을 요청할 때 writer가 조금 기다리면 한 번의 재전송 (멀티캐스트라면 메시지 하나)으로 여러 요청에 답할 수 있고, ACKNACK이 한꺼번에 몰리는 것 (message storm)을 줄인다. 잃는 것은 손실 뒤의 지연이다. 샘플 하나를 잃으면 그 뒤의 샘플도 전달되지 않으므로 (3.4절), 두 지연을 합친 시간 (규격 기본값이면 0.7초 넘게)만큼 응용 프로그램이 기다린다. reader가 하나뿐이고 지연이 중요하면 짧게, reader가 많고 대역폭이 귀하면 길게 잡는다. 규격이 이 값을 사용자가 바꿀 수 있게 하라고 요구하는 이유다 (Sec. 8.4.2.1).

   </details>

## 참고 자료

- [DDSI-RTPS 2.5 규격 (PDF)](https://www.omg.org/spec/DDSI-RTPS/2.5/PDF), Sec. 8.3.8.1, 8.3.8.4, 8.3.8.6 (서브메시지의 뜻), Sec. 8.4.2 (상호운용 요구), Sec. 8.4.9.2, 8.4.12.2 (writer와 reader의 상태 머신과 그림 8.20, 8.24), Sec. 8.4.15 (구현 지침): 3절
- [DDS 1.4 규격 (PDF)](https://www.omg.org/spec/DDS/1.4/PDF), Sec. 2.2.3.4 DURABILITY: 매칭 전에 쓴 샘플 (3.7절)
- [Cyclone DDS `f2aaccb4` `ddsi_receive.c`](https://github.com/eclipse-cyclonedds/cyclonedds/blob/f2aaccb4/src/core/ddsi/src/ddsi_receive.c): `validate_AckNack`, `handle_AckNack`, `handle_Heartbeat` (6절)
- [Fast DDS `v3.6.1` `StatefulWriter.cpp`](https://github.com/eProsima/Fast-DDS/blob/v3.6.1/src/cpp/rtps/writer/StatefulWriter.cpp): `process_acknack`, `send_heartbeat_piggyback_nts_` (6절)
- [Fast DDS `v3.6.1` `WriterProxy.cpp`](https://github.com/eProsima/Fast-DDS/blob/v3.6.1/src/cpp/rtps/reader/WriterProxy.cpp): `perform_initial_ack_nack`, `process_heartbeat` (6절)
