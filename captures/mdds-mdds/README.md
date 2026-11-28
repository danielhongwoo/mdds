# mdds <-> mdds 캡처

[chapter8 노트](../../docs-for-agent/notes/08-best-effort-udp.md) | [chapter10 노트](../../docs-for-agent/notes/10-reliable.md) | [docker-network.md](../../docs/environment/docker-network.md)

mdds 예제를 mdds 컨테이너끼리 실행해 잡은 패킷과 로그다. 두 묶음이 있다.
- `unicast`, `multicast`: chapter8의 `shapes`. 디스커버리가 없는 best-effort 전송이고, 받는 쪽 로케이터는 명령행에 직접 적는다. chapter8 Lab 8-3에서 독자가 만든 캡처와 비교하고, `crates/mdds-rtps/tests/best_effort.rs`가 정답 데이터로 쓴다.
- `reliable`, `reliable-loss`: chapter10의 `reliable`. SPDP (chapter9)로 서로를 찾고, 예제의 임시 규칙으로 reliable writer와 reader를 매칭한다. chapter10 Lab 10-5에서 독자가 실행한 결과와 비교한다.

## 공통 조건
아래는 `unicast`, `multicast`의 조건이다. `reliable`, `reliable-loss`의 다른 점은 [그 절](#reliable)에 있다.
- 2026-11-17, Docker Desktop (Mac arm64. `docker info`: Server Version 29.9.3, Kernel Version 7.0.14-linuxkit). bridge `dds-net` 172.28.0.0/24.
- 주소: mdds1 172.28.0.20, mdds2 172.28.0.21, mdds3 172.28.0.22. 모두 이미지 `mdds/tools` ([docker/tools/Dockerfile](../../docker/tools/Dockerfile))의 `shapes`를 실행한다. 이미지는 브랜치 `chapter8-best-effort-udp`의 `crates/`로 빌드했다.
- `shapes`의 vendorId는 02 48 (OMG가 배정한 값이 아니다. chapter8 노트의 결정), 도메인 0, 사용자 유니캐스트 7411 + 2 * participantId, 사용자 멀티캐스트 239.255.0.1:7401. 발행은 10번, 100ms 간격이다.
- 캡처는 mdds1의 `eth0`에서 `tcpdump "udp or igmp"`로 한다. mdds1이 보낸 IGMP는 loopback 복사본 때문에 두 번씩 잡힌다 ([cyclone-fastdds와 같다](../cyclone-fastdds/README.md#공통-조건)).
- 다시 만들기: `docker/`에서 `docker compose build tools`, `docker compose up -d mdds1 mdds2 mdds3` 뒤 `./capture-mdds-scenario.ts <이름>` (기존 파일이 있으면 `--force`). 다시 만들면 프레임 번호, 시각, guidPrefix (프로세스 ID가 들어 있다)가 바뀌므로 아래 그림과 chapter8 본문을 함께 고친다.
- Wireshark 4.6.9 기준. 필터 `rtps`.

## 파일
| 시나리오 | 무엇을 | 구독 | 발행 | 캡처한 곳 |
|---|---|---|---|---|
| `unicast` | 유니캐스트 로케이터 하나로 보내기 | mdds1 (participantId 0) | mdds2, `--peer 172.28.0.20:7411` | `unicast.pcap` (mdds1) |
| `multicast` | 사용자 멀티캐스트 로케이터로 보내기 | mdds1에 둘 (participantId 0, 1), mdds3에 하나 | mdds2, `--multicast` | `multicast.pcap` (mdds1) |
| `reliable` | reliable로 번호 1-100 보내기 | mdds1, `reliable sub` | mdds2, `reliable pub` | `reliable.pcap` (mdds1) |
| `reliable-loss` | 같은 것을 mdds2에서 나가는 패킷 20%를 버리고 | mdds1, `reliable sub` | mdds2, `reliable pub` | `reliable-loss.pcap` (mdds1) |

`<시나리오>.pub.log`는 발행자, `.sub.log`는 첫 구독자의 출력이다. `multicast.sub2.log`는 mdds1의 둘째 구독자, `multicast.sub3.log`는 mdds3의 구독자다.

## unicast
```
mdds1: shapes sub --interface 172.28.0.20 --seconds 6
mdds2: shapes pub --interface 172.28.0.21 --peer 172.28.0.20:7411
```

### 흐름
프레임 22개: 사용자 DATA 10개, IGMP 12개. 실선은 유니캐스트다.

```mermaid
sequenceDiagram
    participant M1 as mdds1 (sub, .20)
    participant M2 as mdds2 (pub, .21)

    Note left of M1: 0.00s, 0.14s, 1-4: IGMP join 239.255.0.1 (2번 x 복사본)
    M2->>M1: 5 (1.64s) DATA seq 1, 7411 -> 7411
    Note right of M2: 6 (1.65s), 10 (2.00s): IGMP join 239.255.0.1
    loop 7-9, 11-16: seq 2-10, 100ms 간격
        M2->>M1: DATA
    end
    Note right of M2: 17-18 (2.69s, 3.60s): IGMP leave
    Note left of M1: 19-22 (6.04s, 6.47s): IGMP leave (구독자 종료)
```

### 질문
- 구독자는 DATA를 받기만 하고 아무것도 보내지 않는다. -> chapter8
- 발행자 (mdds2)도 239.255.0.1에 가입한다 (6, 10). 보내기만 하는 참가자도 가입해야 하나? -> chapter9
- DATA 앞에 INFO_TS가 없다. 벤더는 붙였다 (best-effort-cyclone-pub). -> chapter13

## multicast
```
mdds1: shapes sub --interface 172.28.0.20 --seconds 6     (두 번, 0.5초 간격)
mdds3: shapes sub --interface 172.28.0.22 --seconds 6
mdds2: shapes pub --interface 172.28.0.21 --multicast
```

### 흐름
프레임 26개: 사용자 DATA 10개, IGMP 16개. 점선은 멀티캐스트다.

```mermaid
sequenceDiagram
    participant M1 as mdds1 (sub x2, .20)
    participant M3 as mdds3 (sub, .22)
    participant M2 as mdds2 (pub, .21)

    Note left of M1: 0.00s, 0.20s, 1-4: IGMP join 239.255.0.1
    Note over M3: 5-6 (1.24s, 1.73s): IGMP join 239.255.0.1
    M2-->>M1: 7 (2.87s) DATA seq 1, 7411 -> 239.255.0.1:7401
    loop 9-16, 18: seq 2-10, 100ms 간격
        M2-->>M1: DATA
    end
    Note right of M2: 8, 17: IGMP join, 19-20 (4.03s, 4.62s): IGMP leave
    Note left of M1: 21-24 (6.64s, 6.89s): IGMP leave
    Note over M3: 25-26 (7.28s, 7.74s): IGMP leave
```

- 같은 멀티캐스트 데이터그램 하나를 mdds1의 두 구독자와 mdds3의 구독자가 모두 받았다 (세 로그 모두 `accepted 10, lost 0`).
- mdds1의 두 구독자는 participantId 0 (7411)과 1 (7413)이다. 둘 다 7401에서 받는다.

### 질문
- mdds1에서 구독자 둘이 그룹에 가입했는데 leave는 한 번 (21-24, 복사본과 재전송 포함)만 나간다. -> chapter8
- mdds3의 IGMP (5-6, 25-26)도 mdds1에서 보인다. 다른 컨테이너의 IGMP가 왜 보이나? -> chapter2

## reliable
```
mdds1: reliable sub --interface 172.28.0.20 --seconds 15
mdds2: reliable pub --interface 172.28.0.21 --count 100 --period-ms 20     (1초 뒤)
```
- 2026-11-28, Docker Desktop (Mac arm64. Server Version 29.9.3, Kernel Version 7.0.14-linuxkit). 이미지 `mdds/tools`를 브랜치 `chapter10-reliable`의 `crates/`로 빌드했다.
- 두 참가자는 SPDP (lease 10초, 공지 3초)로 서로를 찾는다. `reliable`은 SPDP로 발견한 mdds 참가자의 writer `00 00 01 02`, reader `00 00 01 07`과 매칭하고 상대의 기본 유니캐스트 로케이터 (7411)로 보낸다. 시간 매개변수는 mdds의 기본값 (heartbeatPeriod 1초, nackResponseDelay 200 ms, heartbeatResponseDelay 500 ms)이다.
- 다시 만들기: `docker/`에서 `docker compose build tools`, `docker compose up -d mdds1 mdds2` 뒤 `./capture-reliable-scenario.ts reliable` (기존 파일이 있으면 `--force`). 다시 만들면 프레임 번호, 시각, guidPrefix가 바뀌므로 아래와 chapter10 본문 5.2절을 함께 고친다.

### 흐름
프레임 136개: 사용자 writer의 메시지 102개 (DATA + HEARTBEAT 100, HEARTBEAT만 2), ACKNACK 5개, SPDP 17개, IGMP 12개. 실선은 유니캐스트, 점선은 멀티캐스트다.

```mermaid
sequenceDiagram
    participant S as mdds1 (sub, .20)
    participant P as mdds2 (pub, .21)

    S-->>P: 1-2 (0.00s) DATA(p) (+ 복사본)
    Note left of S: 3-6: IGMP join 239.255.0.1
    P-->>S: 7 (1.11s) DATA(p)
    S->>P: 8 (1.11s) DATA(p), -> 7410
    P->>S: 9 (1.11s) DATA(p), -> 7410
    P->>S: 11 (1.21s) INFO_DST, DATA 1, HB 1-1, 7411 -> 7411
    loop 12-119: 20 ms 간격
        P->>S: INFO_DST, DATA n, HB 1-n (뒤에서는 첫 번호가 는다)
    end
    S->>P: 35 (1.72s) ACKNACK 25/0
    P->>S: 61 HB 25-48
    S->>P: 62 (2.22s) ACKNACK 49/0
    S->>P: 88 (2.73s) ACKNACK 74/0
    P->>S: 113 HB 74-95
    S->>P: 115 (3.24s) ACKNACK 97/0
    S->>P: 120 (3.74s) ACKNACK 101/0
    P-->>S: 121-122 (3.74s) DATA(p[UD])
    S-->>P: 131-132 (15.00s) DATA(p[UD])
```

- DATA는 seq 1-100이 한 번씩 (11-119)이고 재전송은 없다. GAP도 없다.
- `reliable.sub.log`: `received 100, first Some(1), last Some(100), in order without gaps: true`. `reliable.pub.log`: 2.224s에 `wrote 100 samples, unacked 4`, 2.633s에 `unacked 0` (발행자의 시각).

### 질문
- ACKNACK은 HEARTBEAT 100개에 5개뿐이다. -> chapter10 5.2
- HEARTBEAT만 있는 메시지 (61, 113)는 왜 그 시각에 나가나? -> chapter10 3.5

## reliable-loss
```
mdds2: tc qdisc add dev eth0 root netem loss 20%
mdds1: reliable sub --interface 172.28.0.20 --seconds 15
mdds2: reliable pub --interface 172.28.0.21 --count 100 --period-ms 20     (1초 뒤)
mdds2: tc qdisc del dev eth0 root
```
- 조건은 [reliable](#reliable)과 같다. 손실은 mdds2의 eth0에서 나갈 때 일어나므로 버린 패킷은 이 캡처 (mdds1)에 없다. 버린 것은 mdds2의 DATA, HEARTBEAT, SPDP 모두다.

### 흐름
프레임 116개: 사용자 writer의 메시지 82개, ACKNACK 6개, SPDP 17개, IGMP 11개. 사용자 writer의 메시지 가운데 처음 보낸 DATA가 도착한 것은 75개이고, 나머지 25개는 재전송 메시지 다섯에 묶여 왔다.

```mermaid
sequenceDiagram
    participant S as mdds1 (sub, .20)
    participant P as mdds2 (pub, .21)

    Note over S,P: 1-10: reliable과 같은 SPDP 교환
    P->>S: 11 (1.24s) INFO_DST, DATA 1, HB 1-1
    loop 12-100: 20 ms 간격 (일부는 오지 않는다)
        P->>S: INFO_DST, DATA n, HB m-n
    end
    S->>P: 28 (1.75s) ACKNACK 8/14:...
    P->>S: 38 (1.95s) DATA 8, 10, 14, 17, 21, HB 8-31
    S->>P: 52 (2.25s) ACKNACK 35/8:...
    P->>S: 59 DATA 35, 42
    S->>P: 71 (2.81s) ACKNACK 45/16:...
    P->>S: 82 (3.01s) DATA 45, 46, 53, 55, 56, 59, 60, HB 45-77
    S->>P: 92 (3.33s) ACKNACK 69/21:...
    P->>S: 98 (3.53s) DATA 69, 80, 81, 82, 87, 89, HB 69-100
    S->>P: 99 (3.86s) ACKNACK 91/...
    P->>S: 100 (4.06s) DATA 91, 92, 95, 98, 100, HB 91-100
    S->>P: 101 (4.57s) ACKNACK 101/0
    P-->>S: 102-103 (4.57s) DATA(p[UD])
```

- 재전송 메시지는 38, 59, 82, 98, 100이다. 1-100이 캡처에 한 번씩 모두 나타난다. GAP은 없다.
- ACKNACK이 온 시각과 재전송 시각의 차이는 약 0.2초다 (28 -> 38, 71 -> 82, 92 -> 98, 99 -> 100).
- `reliable-loss.sub.log`: `received 100, ..., in order without gaps: true`. `reliable-loss.pub.log`: 2.410s에 `wrote 100 samples, unacked 32`, 3.431s에 `unacked 0`.

### 질문
- 재전송 메시지의 HEARTBEAT firstSN (8, 45, 69, 91)이 ACKNACK의 bitmapBase와 같다. -> chapter10 3.3

## 두 구현의 차이
같은 mdds끼리라 벤더 차이 표는 없다. 벤더와의 비교는 [cyclone-fastdds](../cyclone-fastdds/README.md#두-벤더의-차이-지금까지-확인한-것)를 본다.
