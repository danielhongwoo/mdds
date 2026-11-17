# mdds <-> mdds 캡처

[chapter8 노트](../../docs-for-agent/notes/08-best-effort-udp.md) | [docker-network.md](../../docs/environment/docker-network.md)

mdds 예제 `shapes`를 mdds 컨테이너끼리 실행해 잡은 패킷과 로그다. 디스커버리가 없는 chapter8의 best-effort 전송이다. 받는 쪽 로케이터는 명령행에 직접 적는다. chapter8 Lab 8-3에서 독자가 만든 캡처와 비교하고, `crates/mdds-rtps/tests/best_effort.rs`가 정답 데이터로 쓴다.

## 공통 조건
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

## 두 구현의 차이
같은 mdds끼리라 벤더 차이 표는 없다. 벤더와의 비교는 [cyclone-fastdds](../cyclone-fastdds/README.md#두-벤더의-차이-지금까지-확인한-것)를 본다.
