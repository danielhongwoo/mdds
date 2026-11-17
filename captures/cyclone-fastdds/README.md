# Cyclone DDS <-> Fast DDS 캡처

[chapter3 노트](../../docs-for-agent/notes/03-first-communication.md) | [chapter4 노트](../../docs-for-agent/notes/04-vendor-differences.md) | [시나리오 표](../../docs-for-agent/notes/03-first-communication.md#시나리오-표) | [docker-network.md](../../docs/environment/docker-network.md)

Cyclone DDS와 Fast DDS의 shape_main을 통신시켜 잡은 패킷과 로그다. 이후 chapter에서 파서와 상태 머신을 검증하는 정답 데이터로 쓴다.

## 공통 조건
- 벤더와 빌드 소스: Cyclone DDS master `f2aaccb4` (11.0.1), Fast DDS 3.6.1, shape_main 소스 omg-dds/dds-rtps `526dc56`. 자세한 버전 표는 [docker/README.md](../../docker/README.md#빌드-소스와-버전).
- 주소: cyclone 172.28.0.10, fastdds 172.28.0.11 (bridge `dds-net`).
- 캡처는 구독자 컨테이너의 `eth0`에서 `tcpdump "udp or igmp"`로 한다. 자기가 보낸 멀티캐스트는 loopback 복사본 때문에 두 번씩 잡힌다 ([docker-network.md](../../docs/environment/docker-network.md#멀티캐스트가-컨테이너-사이를-넘어가는-원리)).
- 다시 만들기: `docker/`에서 `./capture-shape-scenario.ts <이름>` (기존 파일이 있으면 `--force`). 다시 만들면 프레임 번호, 시각, 임의 포트가 바뀌므로 아래 그림과 수를 고치고, 같은 번호를 인용하는 다음 문서도 함께 고친다: chapter3, 4, 5 본문 (표지 표, 수치 표), [wireshark.md](../../docs/environment/wireshark.md) (본문과 화면 두 장 `wireshark-packet-list.png`, `wireshark-detail-pane.png`는 `reliable-cyclone-pub`의 것), 9 / 10 / 11 / 13 노트, [discovery-scaling.md](../../docs-for-agent/research/discovery-scaling.md).
- Wireshark 4.6.9 기준. 필터 `rtps`.

## 파일
| 파일 | 내용 |
|---|---|
| [`../mcast-check/`](../mcast-check/) | 네트워크 검증 ([chapter2 노트](../../docs-for-agent/notes/02-multicast.md)). DDS 없이 멀티캐스트만. [docker-network.md "검증 명령"](../../docs/environment/docker-network.md#검증-명령) |
| `reliable-cyclone-pub.*` | Cyclone 발행 -> Fast DDS 구독, RELIABLE. 캡처는 fastdds |
| `reliable-fastdds-pub.*` | Fast DDS 발행 -> Cyclone 구독, RELIABLE. 캡처는 cyclone |
| `best-effort-cyclone-pub.*` | Cyclone 발행 -> Fast DDS 구독, BEST_EFFORT. 캡처는 fastdds |
| `best-effort-fastdds-pub.*` | Fast DDS 발행 -> Cyclone 구독, BEST_EFFORT. 캡처는 cyclone |
| `dispose-on-exit.*` | Cyclone 발행, 끝날 때 인스턴스 dispose (`PID_STATUS_INFO` Disposed). 캡처는 fastdds |
| `lease-expiry.*` | Cyclone 발행자를 SIGKILL. 참가자 제거 메시지 없이 lease 만료로 사라진다. 캡처는 fastdds |
| `large-sample.*` | Cyclone 발행, 샘플 약 100KB x 30회. DATA_FRAG (조각 1344바이트), HEARTBEAT_FRAG. 캡처는 fastdds |
| `xcdr2.*` | Cyclone 발행, XCDR2 (`D_CDR2_LE`, PID_DATA_REPRESENTATION XCDR2). 캡처는 fastdds |
| `qos-mismatch.*` | Cyclone 발행 BEST_EFFORT, Fast DDS 구독 RELIABLE. SEDP는 오가지만 사용자 DATA가 없고 양쪽 로그에 `11 (RELIABILITY)`. 캡처는 fastdds |
| `partition-mismatch.*` | Cyclone 발행 (파티션 없음), Fast DDS 구독 파티션 `A`. 사용자 DATA가 없고 로그에 알림도 없다. 캡처는 fastdds |

## reliable-cyclone-pub
```
fastdds: fastdds_shape -S -d 0 -t Square -x 1 -r
cyclone: cyclone_shape -P -d 0 -t Square -x 1 -r -c BLUE --write-period 100 --num-iterations 100
```

### 흐름
프레임 268개는 세 묶음이다: 사용자 데이터 184개 (DATA, HEARTBEAT, ACKNACK가 100ms마다 반복), 디스커버리 72개, IGMP 12개. 디스커버리 72개를 writer별로 나눈 수는 아래 "묶음별 수"에 있다. 반복을 걷어 내면 chapter3의 다섯 단계가 남는다. 메시지마다 앞에 프레임 번호와 시각 (캡처 시작 기준)을 붙였다. 실선은 유니캐스트, 점선은 멀티캐스트다.

```mermaid
sequenceDiagram
    participant F as Fast DDS (구독, .11)
    participant C as Cyclone (발행, .10)

    Note over F,C: [1] Fast DDS 혼자 시작
    Note left of F: 0.00s, 3-6: IGMP 가입 239.255.0.1<br/>0.00s, 1-16: SPDP DATA(p) x6<br/>0.1초 간격, 멀티캐스트 7400

    Note over F,C: [2] Cyclone 시작, SPDP 교환
    C-->>F: 17 (3.11s) SPDP DATA(p), 멀티캐스트 7400
    F->>C: 18 (3.11s) SPDP DATA(p), 유니캐스트 44686
    C->>F: 23 (3.11s) SPDP DATA(p), 유니캐스트 7410

    Note over F,C: [3] SEDP 교환
    F->>C: 19-21 (3.11s) HB x3: pub 1-0, sub 1-1, msg 1-0
    C->>F: 22 (3.11s) DATA(w) seq 1: Square writer
    C->>F: 24-25 (3.11s) HB x3
    C->>F: 27 (3.12s) ACKNACK x3: pub 1/0, sub 1/0, msg 1/0
    F->>C: 28-30 (3.12s) ACKNACK x3: sub 1/0, pub 2/0, msg 1/1:1
    C->>F: 31 (3.12s) DATA(m) seq 1 + HB
    F->>C: 33, 36, 40, 46 (3.18s-4.18s) ACKNACK 사용자 reader 0/0
    Note right of C: 33-46에 대한 응답 없음

    Note over F,C: Fast DDS가 HB를 다시 보낸 뒤에야 DATA(r)
    F->>C: 42 (4.11s) HB sub 1-1
    C->>F: 44 (4.11s) ACKNACK sub 1/1:1
    F->>C: 47 (4.21s) DATA(r) seq 1: Square reader

    Note over F,C: [4] 사용자 데이터 (RELIABLE, 100ms마다, Fast DDS 7411로)
    C->>F: 48 (4.21s) HB 12-11
    C->>F: 50 (4.25s) DATA seq 12 + HB 12-12
    F->>C: 51 (4.26s) ACKNACK 13/0
    loop 52-252: seq 13-100
        C->>F: DATA + HB
        F->>C: ACKNACK
    end
    Note over F,C: 그사이 SPDP는 계속: Fast DDS 3초, Cyclone 8초 주기

    Note over F,C: [5] 종료
    C->>F: 254 (13.55s) DATA(w[UD]) status_info Unregistered + Disposed
    C->>F: 255-256 (13.55s) SPDP DATA(p[UD]), 멀티캐스트와 유니캐스트
    Note right of C: 257-258: IGMP leave
    Note left of F: 19.46s, 263-268: SPDP DATA(p[UD]),<br/>IGMP leave (구독자 SIGINT)
```

- 표기: `HB a-b`는 HEARTBEAT의 firstAvailableSeqNumber a, lastSeqNumber b다. `ACKNACK b/n:bits`는 readerSNState의 bitmapBase/numBits:bitmap이다 (RTPS 2.5 Sec. 9.4.2.6의 표기). 값의 뜻은 chapter10에서 다룬다.
- 엔드포인트 (writerEntityId): SPDP `0x000100c2`, SEDP pub `0x000003c2` (DATA(w)), SEDP sub `0x000004c2` (DATA(r)), 참가자 메시지 `0x000200c2` (DATA(m), msg), 사용자 writer `0x00000202` (Cyclone의 Square). Fast DDS의 사용자 reader는 `0x00000107`이다 (내장 엔드포인트의 값은 RTPS 2.5 Sec. 9.3.1.3 표 9.2, 사용자 엔드포인트는 마지막 바이트의 종류만 Sec. 9.3.1.2 표 9.1).
- 포트: 7400은 멀티캐스트 메타트래픽, 7410/7411은 Fast DDS의 유니캐스트 메타트래픽과 사용자 데이터, 44686은 Cyclone의 유니캐스트 (둘 다). Cyclone이 보내는 출발 포트 43993은 받는 포트와 다르다.
- 1-16의 SPDP와 IGMP가 두 개씩인 것은 자기가 보낸 멀티캐스트의 loopback 복사본이다 ([공통 조건](#공통-조건)).

### 질문
캡처에서 보이지만 이 메모에서는 답하지 않는다. 화살표 뒤가 답을 찾을 chapter다.
- 사용자 seq가 12부터다. 1-11은 왜 오지 않았나? 48의 `HB 12-11`처럼 a > b인 HEARTBEAT는 무슨 뜻인가? -> chapter10, chapter11
- Fast DDS가 SEDP `HB sub 1-1`을 두 번 보냈다 (21, 42). Cyclone의 ACKNACK sub는 첫 번째 뒤에는 `1/0` (27), 두 번째 뒤에는 `1/1:1` (44)이다. 같은 HB에 왜 다르게 답했나? -> chapter11
- 양쪽은 언제 상대 엔드포인트와 매칭하나? 같은 순간인가? -> chapter11
- Fast DDS 사용자 reader의 ACKNACK (33, 36, 40, 46)는 Cyclone이 사용자 HB를 보내기 전에 나가고, Cyclone은 답하지 않는다. 무엇을 위한 ACKNACK인가? bitmapBase 0은 유효한 값인가? -> chapter10
- Cyclone은 사용자 DATA마다 HB를 붙인다. HB는 언제 보내야 하나? -> chapter10
- 종료 때 DATA(w[UD]) 다음 DATA(p[UD])가 온다. 구독 로그 끝의 `NOT_ALIVE_NO_WRITERS_INSTANCE_STATE`는 어느 메시지로 정해지나? -> chapter11, chapter13
- 구독 로그의 샘플은 84건으로, 전달된 사용자 DATA 89건보다 적다. -> chapter13 (history)

### 요약
| 항목 | 값 |
|---|---|
| 사용자 DATA seq | 12-100 (89건 모두 캡처됨, GAP 없음) |
| 구독 로그 샘플 수 | 84 |

### Wireshark에서 나눠 보기
- 디스커버리만 (72개): `rtps && !(rtps.sm.wrEntityId == 0x00000202)`
- 사용자 데이터만 (184개): `rtps.sm.wrEntityId == 0x00000202`

### 묶음별 수
Wireshark 4.6.9의 Statistics > Capture File Properties로 센 값이다 (필터는 chapter3 Lab 3-2). 바이트는 Ethernet, IP, UDP 헤더 (42바이트)를 포함한 프레임 길이다.

| 묶음 | 필터 | 프레임 | 바이트 |
|---|---|---|---|
| RTPS 전체 | `rtps` | 256 | 55,760 |
| 내장 엔드포인트 트래픽 전체 | `rtps && !(rtps.sm.wrEntityId == 0x00000202)` | 72 | 25,628 |
| 그 가운데 SPDP (`DATA(p)`) | `rtps.sm.wrEntityId == 0x000100c2` | 42 | 20,796 |
| 그 가운데 SEDP (writer / reader 정보와 그 HEARTBEAT, ACKNACK) | `rtps.sm.wrEntityId == 0x000003c2 \|\| rtps.sm.wrEntityId == 0x000004c2` | 24 | 3,828 |
| 그 가운데 참가자 메시지 (`DATA(m)`과 그 HEARTBEAT, ACKNACK)만 든 것 | 위 둘에 걸리지 않는 나머지 | 6 | 1,004 |
| 사용자 writer가 보낸 것 (DATA 89개와 HEARTBEAT) | `rtps.sm.wrEntityId == 0x00000202 && ip.src == 172.28.0.10` | 90 | 14,528 |
| 사용자 reader가 보낸 것 (ACKNACK) | `rtps.sm.wrEntityId == 0x00000202 && ip.src == 172.28.0.11` | 94 | 15,604 |

- SEDP 행의 24 프레임 가운데 12개에는 참가자 메시지의 `HEARTBEAT`나 `ACKNACK`가 같은 메시지에 묶여 있다. 세 행을 더하면 72가 된다. 사용자 두 행을 더한 184는 사용자 writer의 entityId가 든 프레임 수다.
- SEDP 24 프레임 가운데 reader 정보 (47)까지가 12개이고, 그 뒤에는 Fast DDS의 `HEARTBEAT` 하나 (68), Cyclone이 약 1초마다 보낸 `ACKNACK` 10개 (70-247), 종료의 `DATA(w[UD])` (254)로 12개가 더 있다. best-effort-cyclone-pub에서는 교환 뒤에 한 쌍만 더 오간다 -> chapter11
- SPDP 42 프레임 가운데 fastdds 자신의 멀티캐스트 26개 (`ip.src == 172.28.0.11 && ip.dst == 239.255.0.1`)는 같은 패킷이 두 번 보인 13쌍이다. 복사본을 빼면 실제로 나간 SPDP는 29 프레임 (14,006바이트)이다.

## reliable-fastdds-pub
```
cyclone: cyclone_shape -S -d 0 -t Square -x 1 -r
fastdds: fastdds_shape -P -d 0 -t Square -x 1 -r -c BLUE --write-period 100 --num-iterations 100
```

### 흐름
프레임 217개: 사용자 데이터 153개, 디스커버리 52개, IGMP 12개. 캡처는 구독자인 Cyclone 쪽이라 이번에는 Cyclone이 보낸 멀티캐스트가 두 개씩 잡힌다. 그림의 표기는 reliable-cyclone-pub과 같다.

```mermaid
sequenceDiagram
    participant C as Cyclone (구독, .10)
    participant F as Fast DDS (발행, .11)

    Note over C,F: [1] Cyclone 혼자 시작
    Note left of C: 0.00s, 3-4, 7-8: IGMP 가입 239.255.0.1<br/>0.00s, 1-2, 5-6: SPDP DATA(p) x2<br/>0.1초 간격, 멀티캐스트 7400

    Note over C,F: [2] Fast DDS 시작, SPDP 교환
    F-->>C: 9 (3.14s) SPDP DATA(p), 멀티캐스트 7400
    C->>F: 10 (3.14s) SPDP DATA(p), 유니캐스트 7410
    F->>C: 11 (3.14s) SPDP DATA(p), 유니캐스트 48749

    Note over C,F: [3] SEDP 교환
    F->>C: 12, 13, 15 (3.14s) HB x3: 모두 1-0
    C->>F: 14, 16 (3.14s) ACKNACK x3: 모두 1/0
    F->>C: 17 (3.14s) DATA(w) seq 1: Square writer
    C->>F: 18 (3.14s) HB x3: pub 1-0, sub 1-1, msg 1-1
    C->>F: 20 (3.15s) ACKNACK 사용자 reader 1/0
    F->>C: 21-22 (3.15s) ACKNACK x2: sub 1/1:1, pub 1/0
    C->>F: 23 (3.15s) DATA(r) seq 1: Square reader

    Note over C,F: [4] 사용자 데이터 (RELIABLE, 100ms마다, Cyclone 48749로)
    F->>C: 24 (3.15s) HB 2-1
    C->>F: 25 (3.15s) ACKNACK 2/0
    Note over C,F: 26-29: DATA(m)와 그 HB, ACKNACK
    F->>C: 32 (3.24s) DATA seq 2
    F->>C: 33 (3.35s) DATA seq 3 + HB 3-3
    C->>F: 36 (3.35s) ACKNACK 4/0
    loop 37-204: seq 4-100
        F->>C: DATA
        F->>C: DATA + HB
        C->>F: ACKNACK
    end
    Note over C,F: 그사이 SPDP는 계속: Fast DDS 3초, Cyclone 8초 주기

    Note over C,F: [5] 종료
    F->>C: 205 (13.44s) HB 100-100
    C->>F: 206 (13.44s) ACKNACK 101/0
    F->>C: 207 (13.44s) DATA(w[UD])
    F->>C: 208-209 (13.44s) SPDP DATA(p[UD]), 유니캐스트와 멀티캐스트
    Note right of F: 210-211: IGMP leave
    Note left of C: 19.63s, 214-217: IGMP leave (구독자 SIGINT)<br/>DATA(p[UD])는 없다
```

- 사용자 엔드포인트는 Fast DDS의 writer `0x00000102`, Cyclone의 reader `0x00000207`이다. 나머지 엔드포인트 ID는 reliable-cyclone-pub과 같다.
- 포트: Cyclone은 메타트래픽과 사용자 데이터를 모두 48749로 받는다. Fast DDS는 7410 (메타트래픽), 7411 (사용자 데이터)로 받는다.
- 12-16은 HB와 ACKNACK가 섞여 오갔다 (HB 12, 13, 15와 ACKNACK 14, 16). 18은 readerId가 0 (지정 안 함)인 HB 세 개를 한 메시지에 넣었다.

### 질문
- 이번에는 SEDP DATA(w)에서 DATA(r)까지 10ms 걸렸다 (reliable-cyclone-pub은 1.1초). 차이는 어디서 오나? -> chapter11
- seq 1이 오지 않았다. 24의 `HB 2-1`은 무엇을 알리나? -> chapter10
- Fast DDS는 HB를 사용자 DATA 두 번에 한 번 붙인다 (Cyclone은 매번). -> chapter10
- Fast DDS는 사용자 DATA 앞에 INFO_DST를 붙이고, Cyclone은 붙이지 않는다 (reliable-cyclone-pub의 50). INFO_DST가 있고 없음은 무엇을 바꾸나? -> chapter7
- 종료 때 Cyclone은 SPDP `DATA(p[UD])`를 보내지 않았다. reliable-cyclone-pub에서는 보냈다. -> chapter9

### 요약
| 항목 | 값 |
|---|---|
| 사용자 DATA seq | 2-100 (99건 모두 캡처됨, GAP 없음) |
| 구독 로그 샘플 수 | 99 |

### Wireshark에서 나눠 보기
- 디스커버리만 (52개): `rtps && !(rtps.sm.wrEntityId == 0x00000102)`
- 사용자 데이터만 (153개): `rtps.sm.wrEntityId == 0x00000102`

## best-effort-cyclone-pub
```
fastdds: fastdds_shape -S -d 0 -t Square -x 1 -b
cyclone: cyclone_shape -P -d 0 -t Square -x 1 -b -c BLUE --write-period 100 --num-iterations 100
```

### 흐름
프레임 169개: 사용자 데이터 98개, 디스커버리 59개, IGMP 12개. 표기는 reliable-cyclone-pub과 같다.

```mermaid
sequenceDiagram
    participant F as Fast DDS (구독, .11)
    participant C as Cyclone (발행, .10)

    Note left of F: 0.00s, 1-16: IGMP 가입, SPDP DATA(p) x6
    Note over F,C: SPDP 교환
    C-->>F: 17 (3.10s) SPDP DATA(p), 멀티캐스트 7400
    F->>C: 18 (3.10s) SPDP DATA(p), 유니캐스트 38485

    Note over F,C: SEDP 교환
    F->>C: 19-21 (3.10s) HB x3: msg 1-0, pub 1-0, sub 1-1
    C->>F: 22 (3.10s) ACKNACK x3: msg 1/0, pub 1/0, sub 1/1:1 + SPDP DATA(p)
    C->>F: 24 (3.10s) HB x3: pub 1-1, sub 1-0, msg 1-1
    F->>C: 25-26, 28 (3.11s) ACKNACK x3: sub 1/0, pub 1/1:1, msg 1/1:1
    C->>F: 27 (3.11s) DATA(w) seq 1: Square writer
    C->>F: 29 (3.11s) DATA(m) seq 1 + HB 1-1
    F->>C: 30-31 (3.12s) ACKNACK x2: pub 2/0, msg 2/0
    F->>C: 32 (3.20s) DATA(r) seq 1: Square reader

    Note over F,C: 사용자 데이터 (BEST_EFFORT, 100ms마다, Fast DDS 7411로)
    C->>F: 35 (3.30s) DATA seq 3
    loop 36-154: seq 4-100
        C->>F: DATA
    end
    Note over F,C: 사용자 writer / reader의 HB, ACKNACK는 없다

    Note over F,C: 종료
    C->>F: 155 (13.40s) DATA(w[UD]) status_info 0x3
    C->>F: 156-157 (13.41s) SPDP DATA(p[UD]), 멀티캐스트와 유니캐스트
    Note right of C: 158-159: IGMP leave
    Note left of F: 19.56s, 164-168: SPDP DATA(p[UD]),<br/>IGMP leave (구독자 SIGINT)
```

### 질문
- BEST_EFFORT에서는 사용자 writer / reader 사이에 HEARTBEAT와 ACKNACK가 하나도 없다. SEDP 쪽은 RELIABLE 때와 같이 주고받는다. -> chapter8, chapter10
- 사용자 seq가 3부터다 (1-2 없음). -> chapter10, chapter11
- Cyclone이 이번에는 Fast DDS의 첫 SEDP `HB sub 1-1` (21)에 `ACKNACK sub 1/1:1` (22)로 답했다. reliable-cyclone-pub과 lease-expiry에서는 `1/0`이었다. -> chapter11
- Fast DDS가 `ACKNACK sub 1/1:1` (22)을 받고 DATA(r) (32)를 보내기까지 100ms가 걸렸다. reliable-fastdds-pub에서 Cyclone은 0.2ms 만에 보냈다. -> chapter10
- 구독 로그 샘플 88건, 캡처된 사용자 DATA 98건. -> chapter13

## best-effort-fastdds-pub
```
cyclone: cyclone_shape -S -d 0 -t Square -x 1 -b
fastdds: fastdds_shape -P -d 0 -t Square -x 1 -b -c BLUE --write-period 100 --num-iterations 100
```

### 흐름
프레임 162개: 사용자 데이터 99개, 디스커버리 51개, IGMP 12개.

```mermaid
sequenceDiagram
    participant C as Cyclone (구독, .10)
    participant F as Fast DDS (발행, .11)

    Note left of C: 0.00s, 1-8: IGMP 가입, SPDP DATA(p) x2
    Note over C,F: SPDP 교환
    F-->>C: 9 (3.15s) SPDP DATA(p), 멀티캐스트 7400
    C->>F: 10 (3.15s) SPDP DATA(p), 유니캐스트 7410
    F->>C: 12 (3.15s) SPDP DATA(p), 유니캐스트 52099

    Note over C,F: SEDP 교환
    F->>C: 13-15 (3.15s) HB x3: 모두 1-0
    C->>F: 16 (3.15s) ACKNACK x3: 모두 1/0
    F->>C: 17 (3.15s) DATA(w) seq 1: Square writer
    C->>F: 18 (3.15s) HB x3: pub 1-0, sub 1-1, msg 1-1
    F->>C: 19-20 (3.16s) ACKNACK x2: sub 1/1:1, pub 1/0
    C->>F: 21 (3.16s) DATA(r) seq 1: Square reader
    Note over C,F: 22-25: DATA(m)와 그 HB, ACKNACK

    Note over C,F: 사용자 데이터 (BEST_EFFORT, 100ms마다, Cyclone 52099로)
    F->>C: 28 (3.25s) DATA seq 2
    loop 31-151: seq 3-100
        F->>C: DATA
    end
    F->>C: 47 (4.15s) SEDP HB pub 1-1
    C->>F: 48 (4.15s) ACKNACK pub 2/0

    Note over C,F: 종료
    F->>C: 152 (13.47s) DATA(w[UD]) status_info 0x3
    F->>C: 153-154 (13.47s) SPDP DATA(p[UD]), 유니캐스트와 멀티캐스트
    Note right of F: 155-156: IGMP leave
    Note left of C: 19.48s, 159-162: IGMP leave (구독자 SIGINT)<br/>DATA(p[UD])는 없다
```

### 질문
- 사용자 seq가 2부터다 (reliable-fastdds-pub과 같다). -> chapter10, chapter11
- Fast DDS의 SEDP pub writer는 DATA(w) (17)에 HB를 붙이지 않았고, 약 1초 뒤 `HB 1-1` (47)을 보낸 다음에야 ACKNACK `2/0` (48)을 받는다. -> chapter10
- Cyclone은 종료 때 이번에도 SPDP `DATA(p[UD])`를 보내지 않았다. -> chapter9

## dispose-on-exit
```
fastdds: fastdds_shape -S -d 0 -t Square -x 1 -r
cyclone: cyclone_shape -P -d 0 -t Square -x 1 -r -c BLUE --write-period 100 --num-iterations 100 --final-instance-state d
```

### 흐름
프레임 288개: 사용자 데이터 201개, 디스커버리 75개, IGMP 12개. 시작부터 사용자 데이터까지는 best-effort-cyclone-pub과 같은 순서라 줄였다. 이 캡처에서 볼 곳은 끝부분이다.

```mermaid
sequenceDiagram
    participant F as Fast DDS (구독, .11)
    participant C as Cyclone (발행, .10)

    Note over F,C: SPDP, SEDP 교환 (17-37)
    F->>C: 21 (3.12s) HB sub 1-1
    C->>F: 22 (3.12s) ACKNACK x2: pub 1/0, sub 1/1:1
    C->>F: 29 (3.14s) DATA(w) seq 1: Square writer
    F->>C: 34 (3.21s) ACKNACK 사용자 reader 0/0
    F->>C: 37 (3.23s) DATA(r) seq 1: Square reader

    Note over F,C: 사용자 데이터 (RELIABLE, 100ms마다)
    C->>F: 38 (3.23s) HB 3-2
    F->>C: 39 (3.24s) ACKNACK 3/0
    C->>F: 40 (3.33s) DATA seq 3 + HB 3-3
    loop 41-267: seq 4-100
        C->>F: DATA + HB
        F->>C: ACKNACK
    end

    Note over F,C: 종료 (dispose)
    C->>F: 268 (13.41s) DATA seq 101, 키만, status_info 0x1 (Disposed) + HB 101-101
    F->>C: 269 (13.41s) ACKNACK 102/0
    C->>F: 270 (13.41s) DATA(w[UD]) status_info 0x3
    C->>F: 271-272 (13.42s) SPDP DATA(p[UD]), 멀티캐스트와 유니캐스트
    Note right of C: 273-274: IGMP leave
    Note left of F: 24.59s, 283-288: SPDP DATA(p[UD]),<br/>IGMP leave (구독자 SIGINT)
```

### 질문
- 마지막 사용자 DATA (268)는 seq 101을 쓰고, 페이로드 대신 key만 싣고 `PID_STATUS_INFO` 0x1을 단다. 구독 로그 끝은 `NOT_ALIVE_DISPOSED_INSTANCE_STATE`다. reliable-cyclone-pub의 끝 (`NOT_ALIVE_NO_WRITERS`)과 무엇이 다른가? -> chapter13
- dispose 뒤에 오는 `DATA(w[UD])` (270)는 reliable-cyclone-pub의 끝과 같다. 두 상태는 어떻게 함께 정해지나? -> chapter11, chapter13
- 구독 로그 샘플 92건, 캡처된 사용자 DATA 99건 (dispose 포함). -> chapter13

## lease-expiry
```
fastdds: fastdds_shape -S -d 0 -t Square -x 1 -r
cyclone: cyclone_shape -P -d 0 -t Square -x 1 -r -c BLUE --write-period 100    (11초 뒤 SIGKILL)
```

### 흐름
프레임 298개: 사용자 데이터 202개, 디스커버리 84개, IGMP 12개.

```mermaid
sequenceDiagram
    participant F as Fast DDS (구독, .11)
    participant C as Cyclone (발행, .10)

    Note over F,C: SPDP, SEDP 교환 (17-33)
    F->>C: 21 (3.12s) HB sub 1-1
    C->>F: 23 (3.12s) DATA(w) seq 1: Square writer
    C->>F: 28 (3.13s) ACKNACK x2: sub 1/0, msg 1/0
    F->>C: 35, 38, 42, 47 (3.19s-4.18s) ACKNACK 사용자 reader 0/0
    Note right of C: 35-47에 대한 응답 없음
    F->>C: 43 (4.12s) HB sub 1-1
    C->>F: 45 (4.12s) ACKNACK sub 1/1:1
    F->>C: 48 (4.23s) DATA(r) seq 1: Square reader

    Note over F,C: 사용자 데이터 (RELIABLE, 100ms마다)
    C->>F: 49 (4.24s) HB 12-11
    C->>F: 51 (4.24s) DATA seq 12 + HB 12-12
    loop 52-270: seq 13-109
        C->>F: DATA + HB
        F->>C: ACKNACK
    end

    Note over F,C: Cyclone SIGKILL (14.26s 직후)
    Note right of C: 270 (14.26s): 마지막 DATA seq 109<br/>DATA(w[UD]), DATA(p[UD])는 없다<br/>272-273 (14.30s, 15.09s): IGMP leave
    F->>C: 274, 277, 280 (15.5s-21.5s) SPDP DATA(p), 유니캐스트 46914 (멀티캐스트도)
    Note left of F: 24.53s-36.54s, 283-292:<br/>SPDP는 멀티캐스트로만 나간다
    Note left of F: 39.46s, 293-298: SPDP DATA(p[UD]),<br/>IGMP leave (구독자 SIGINT)
```

### 질문
- 사용자 seq가 12부터다. reliable-cyclone-pub과 같이 Cyclone이 첫 SEDP `HB sub 1-1` (21)에 `1/0` (28)으로 답했고, 1초 뒤 HB (43)에 `1/1:1` (45)로 답했다. Cyclone이 발행한 캡처 6개 중 2개 (reliable-cyclone-pub, lease-expiry)가 이렇다. -> chapter11
- SIGKILL로 프로세스가 죽었는데 IGMP leave (272-273)가 나간다. 누가 보내나? -> chapter8
- Fast DDS는 21.53초까지 Cyclone에 유니캐스트 SPDP를 보내고, 24.53초부터는 보내지 않는다. Cyclone의 마지막 SPDP는 11.22초, 마지막 패킷은 14.26초, Cyclone이 알린 lease는 10초다. Fast DDS는 언제, 무엇을 기준으로 Cyclone을 지웠나? -> chapter9
- 구독 로그 끝은 정상 종료와 같은 `NOT_ALIVE_NO_WRITERS_INSTANCE_STATE`다. 캡처에는 이 판정을 알리는 패킷이 없다. -> chapter9, chapter11

## large-sample
```
fastdds: fastdds_shape -S -d 0 -t Square -x 1 -r
cyclone: cyclone_shape -P -d 0 -t Square -x 1 -r -c BLUE --write-period 100 --num-iterations 30 --additional-payload-size 100000
```

### 흐름
프레임 2198개: RTPS 메시지 322개 (사용자 데이터 260개, 디스커버리 50개, IGMP 12개)와 IP 조각 1876개. 사용자 RTPS 메시지 하나가 약 13.5KB라 IP 층에서 10개 안팎의 프레임으로 나뉜다. Wireshark는 마지막 조각 프레임에서 다시 합친 RTPS 메시지를 보여 준다.

```mermaid
sequenceDiagram
    participant F as Fast DDS (구독, .11)
    participant C as Cyclone (발행, .10)

    Note over F,C: SPDP, SEDP 교환 (17-37)
    F->>C: 21 (3.11s) HB sub 1-1
    C->>F: 24 (3.11s) ACKNACK sub 1/1:1
    F->>C: 37 (3.21s) DATA(r) seq 1: Square reader

    Note over F,C: 사용자 데이터 (RELIABLE, 샘플 100032바이트, 100ms마다 30번)
    C->>F: 38 (3.21s) HB 3-2
    F->>C: 39 (3.22s) ACKNACK 3/0
    C->>F: 50 (3.31s) DATA_FRAG seq 3, 조각 1-10 (조각 1344바이트) + HEARTBEAT_FRAG seq 3, 10까지
    C->>F: 60-110 (3.31s) DATA_FRAG seq 3, 조각 11-70, 메시지마다 10개 + HEARTBEAT_FRAG
    C->>F: 115 (3.31s) DATA_FRAG seq 3, 조각 71-75 + HB 3-3
    F->>C: 116 (3.32s) ACKNACK 4/0
    C->>F: 137 (3.42s) seq 4의 조각 사이에 HB 4-3
    loop 126-2182: seq 4-30
        C->>F: DATA_FRAG x8 (+ HEARTBEAT_FRAG x7, HB x1)
        F->>C: ACKNACK
    end

    Note over F,C: 종료
    C->>F: 2184 (6.25s) DATA(w[UD]) status_info 0x3
    C->>F: 2185-2186 (6.25s) SPDP DATA(p[UD])
    Note right of C: 2187, 2190: IGMP leave
    Note left of F: 11.60s, 2193-2198: SPDP DATA(p[UD]),<br/>IGMP leave (구독자 SIGINT)
```

### 질문
- 샘플 하나 (100032바이트)를 1344바이트 조각 75개로 나누고, RTPS 메시지 하나에 조각 10개씩 싣는다. 조각 크기와 메시지당 조각 수는 누가 어떻게 정하나? -> chapter15
- 메시지마다 HEARTBEAT_FRAG가 붙고, 샘플의 마지막 메시지에는 HEARTBEAT가 붙는다. 137의 `HB 4-3`은 seq 4의 조각을 보내는 도중에 나간다. -> chapter15
- NACK_FRAG는 없다 (조각 손실이 없었다). -> chapter15
- 사용자 seq가 3부터다. 구독 로그 샘플 28건 (seq 3-30과 같은 수). -> chapter10, chapter11

## xcdr2
```
fastdds: fastdds_shape -S -d 0 -t Square -x 2 -r
cyclone: cyclone_shape -P -d 0 -t Square -x 2 -r -c BLUE --write-period 100 --num-iterations 100
```

### 흐름
프레임 282개: 사용자 데이터 199개, 디스커버리 71개, IGMP 12개. 메시지 흐름은 dispose-on-exit의 사용자 데이터 구간까지와 같은 순서다 (SEDP 21-38, 사용자 DATA 41-266, seq 3-100). 다른 것은 바이트 안의 데이터 표현이다.

| 위치 | reliable-cyclone-pub (`-x 1`) | xcdr2 (`-x 2`) |
|---|---|---|
| 사용자 DATA의 encapsulation kind | `CDR_LE` (0x0001) | `D_CDR2_LE` (0x0009) |
| Fast DDS SEDP DATA(r)의 PID_DATA_REPRESENTATION | XCDR (0) | XCDR2 (2) |
| Cyclone SEDP DATA(w)의 PID_DATA_REPRESENTATION | Wireshark가 Malformed로 끊겨 보이지 않음 | XCDR2 (2) |

### 질문
- `-x 2`로 바뀐 것은 encapsulation kind와 SEDP의 PID_DATA_REPRESENTATION이다. 페이로드 바이트는 어떻게 달라졌나? XCDR1에서 appendable이 final과 같은 바이트인 이유 -> chapter6. DHEADER -> chapter16
- 양쪽의 PID_DATA_REPRESENTATION이 다르면 매칭되나? -> chapter16
- 구독 로그 샘플 97건, 캡처된 사용자 DATA 98건. -> chapter13

## qos-mismatch
```
fastdds: fastdds_shape -S -d 0 -t Square -x 1 -r
cyclone: cyclone_shape -P -d 0 -t Square -x 1 -b -c BLUE --write-period 100 --num-iterations 100
```
구독자는 RELIABLE을 요구하고 발행자는 BEST_EFFORT만 제공한다.

### 흐름
프레임 71개: 디스커버리 59개, IGMP 12개. 사용자 데이터는 0개다. SPDP와 SEDP는 reliable-cyclone-pub과 같은 순서로 오가고, 그 뒤에 사용자 writer의 DATA도 HEARTBEAT도 없다.

```mermaid
sequenceDiagram
    participant F as Fast DDS (구독, .11)
    participant C as Cyclone (발행, .10)

    Note over F,C: SPDP 교환 (3-18)
    F->>C: 20, 22 (3.08s) HB pub, HB sub
    C->>F: 23 (3.08s) ACKNACK x2
    C->>F: 25 (3.09s) HB x3
    C->>F: 28 (3.10s) DATA(w) seq 1: Square writer, PID_RELIABILITY BEST_EFFORT
    F->>C: 35 (3.19s) DATA(r) seq 1: Square reader, PID_RELIABILITY RELIABLE
    Note over F,C: 사용자 데이터 없음. SPDP와 참가자 메시지만 (41-56)
    C->>F: 57 (13.69s) DATA(w[UD]) status_info 0x3 (발행자 종료)
    C->>F: 58-59 (13.69s) SPDP DATA(p[UD])
    Note left of F: 19.03s, 66-67: SPDP DATA(p[UD]) (구독자 SIGINT)
```

로그 (원문 그대로):
```
cyclone (pub.log): on_offered_incompatible_qos() topic: 'Square'  type: 'ShapeType' : 11 (RELIABILITY)
fastdds (sub.log): on_requested_incompatible_qos() topic: 'Square'  type: 'ShapeType' : 11 (RELIABILITY)
```

### 질문
- 28의 writer 정보와 35의 reader 정보는 모두 상대에게 전달됐다 (각각 ACKNACK으로 확인됨). 그런데 사용자 DATA가 없다. 무엇이 전달을 막았나? -> chapter5
- 로그의 `11`은 무엇인가? -> chapter5
- 매칭되지 않은 reader에게 writer는 HEARTBEAT를 보내지 않는다. writer는 누구에게 HEARTBEAT를 보내는가? -> chapter10, chapter11

## partition-mismatch
```
fastdds: fastdds_shape -S -d 0 -t Square -x 1 -r -p A
cyclone: cyclone_shape -P -d 0 -t Square -x 1 -r -c BLUE --write-period 100 --num-iterations 100
```
구독자만 파티션 `A`에 있다. 발행자는 파티션 옵션이 없다.

### 흐름
프레임 71개: 디스커버리 59개, IGMP 12개. 사용자 데이터는 0개다. qos-mismatch와 같은 모양이다.

```mermaid
sequenceDiagram
    participant F as Fast DDS (구독, .11)
    participant C as Cyclone (발행, .10)

    Note over F,C: SPDP 교환 (1-18)
    F->>C: 19-21 (3.08s) HB x3
    C->>F: 22 (3.08s) ACKNACK x3
    C->>F: 23 (3.08s) DATA(w) seq 1: Square writer, PID_PARTITION 없음
    F->>C: 33 (3.18s) DATA(r) seq 1: Square reader, PID_PARTITION "A"
    Note over F,C: 사용자 데이터 없음. SPDP와 참가자 메시지만 (40-56)
    C->>F: 57 (13.63s) DATA(w[UD]) status_info 0x3 (발행자 종료)
    Note left of F: 19.02s, 66-67: SPDP DATA(p[UD]) (구독자 SIGINT)
```

로그: 양쪽 모두 `Create topic`, `Create writer` / `Create reader` 줄뿐이다. matched도 incompatible도 찍히지 않았다.

### 질문
- qos-mismatch에서는 양쪽 로그에 `incompatible_qos`가 찍혔는데 여기서는 아무것도 없다. 무엇이 다른가? -> chapter5
- 23의 writer 정보에는 PID_PARTITION이 없다. 발행자의 파티션은 무엇인가? -> chapter5

## 두 벤더의 차이 (지금까지 확인한 것)
독자용 정본은 [chapter4 Lab 4-1의 기대 결과](../../book/04-vendor-differences/README.md#214-기대-결과-두-벤더의-차이)다. 이 표는 그 원자료이고, 두 표를 함께 고친다.

| 항목 | Cyclone DDS | Fast DDS |
|---|---|---|
| vendorId | 0x0110 (Eclipse) | 0x010f (eProsima) |
| RTPS 헤더 프로토콜 버전 | 2.5 | 2.2 |
| SPDP lease duration | 10초 | 20초 |
| SPDP 멀티캐스트 주기 | 시작 때 2번 (0.1초 간격), 이후 8초 | 시작 때 6번 (0.1초 간격), 이후 3초 |
| 유니캐스트 포트 | 임의 (캡처마다 다름. 33690, 44686, 41822, 48749). 메타트래픽과 사용자 데이터가 같은 포트 | 7410 (메타트래픽), 7411 (사용자 데이터). 규격 기본 공식대로 |
| SPDP의 멀티캐스트 로케이터 | 메타트래픽 239.255.0.1:7400, 사용자 데이터 239.255.0.1:7401 | 광고하지 않음 |
| SPDP의 그 밖의 로케이터 | 없음 | kind 0x13의 사용자 데이터 로케이터. Fast DDS의 공유 메모리 전송 (`LOCATOR_KIND_SHM` = 16 + 메이저 버전 3. v3.6.1 `include/fastdds/rtps/common/Locator.hpp`) |
| 벤더 전용 PID (SPDP) | 0x8007: 길이 52, 문자열 `cyclone/11.0.1/Linux/Linux`를 포함. 0x8019: 길이 4 | 0x8000: 제품 버전 `03 6 1 00` (3.6.1.0). 0x8007: 길이 4, 값 1 |
| 벤더 전용 서브메시지 | 없음 | 모든 메시지 끝에 0x80 (헤더 4 + 내용 56). 통계 모듈의 `FASTDDS_STATISTICS_NETWORK_SUBMESSAGE` (v3.6.1 `src/cpp/statistics/rtps/messages/RTPSStatisticsMessages.hpp`. CMake 옵션 `FASTDDS_STATISTICS`의 기본값 ON) |
| SEDP의 PID_TYPE_INFORMATION | 있음 | 없음 |
| 사용자 DATA에 HEARTBEAT를 얹는 빈도 | DATA마다 | DATA 두 번에 한 번 |
| 사용자 DATA 앞의 INFO_DST | 없음 | 있음 |
| SPDP를 상대 유니캐스트 주소로도 보냄 | 예. 새 참가자를 발견하면 1초 간격으로 4번, 이후 8초 주기에 맞춰 | 예. 3초 주기의 멀티캐스트마다 함께 |

- 같은 벤더 전용 PID 번호가 벤더마다 다른 값을 싣는다. 0x8007이 Cyclone에서는 버전 문자열, Fast DDS에서는 4바이트 값이다. 해석 규칙은 [chapter7 "규칙"](../../docs-for-agent/notes/07-rtps-messages.md#규칙-rtps-25-원문으로-확인함).
- Fast DDS의 0x80 서브메시지는 통계 모듈이 붙인다 (v3.6.1 소스로 확인). 내용은 `StatisticsSubmessageData` 구조체다: 목적지 로케이터 (`Locator_t`, 24바이트), 시각 (`TimeStamp` 초 4 + 분수 4), 순번과 누적 바이트 (`Sequence`: sequence 8, bytes 8, bytes_high 2와 패딩). 합쳐 56바이트. `RTPSMessageGroup`이 메시지를 만들 때 빈 서브메시지를 붙이고 `OutputTrafficManager`가 보낼 때 채운다.
- Wireshark 4.6.9는 Cyclone의 SEDP DATA를 Malformed로 표시한다 (reliable-cyclone-pub 22, reliable-fastdds-pub 23). `PID_TYPE_INFORMATION`의 해석에서 깨진다. Fast DDS는 이 SEDP를 받고 정상적으로 사용자 데이터를 주고받았다. -> chapter16
- Fast DDS의 RTPS 헤더 버전 2.2는 SPDP의 `PID_PROTOCOL_VERSION`도 2.2다. Cyclone 2.5와 통신에 문제가 없었다.
