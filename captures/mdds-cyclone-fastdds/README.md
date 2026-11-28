# mdds <-> Cyclone DDS <-> Fast DDS 캡처

[chapter9 노트](../../docs-for-agent/notes/09-spdp.md) | [docker-network.md](../../docs/environment/docker-network.md)

mdds 예제 `spdp`와 두 벤더의 shape_main을 같은 도메인에서 실행해 잡은 패킷과 로그다. 참가자 디스커버리 (SPDP)만 있고 엔드포인트 디스커버리 (SEDP)는 아직 없다. 그래서 mdds와 벤더 사이에는 SPDP DATA만 오간다. chapter9 Lab 9-4에서 독자가 실행한 결과와 비교한다.

## 공통 조건
- 2026-11-28, Docker Desktop (Mac arm64. `docker info`: Server Version 29.9.3, Kernel Version 7.0.14-linuxkit). bridge `dds-net` 172.28.0.0/24.
- 주소: mdds1 172.28.0.20 (이미지 `mdds/tools`의 `spdp`, 브랜치 `chapter9-spdp`의 `crates/`로 빌드), cyclone 172.28.0.10, fastdds 172.28.0.11 (벤더 버전과 빌드 소스는 [docker/README.md](../../docker/README.md#빌드-소스와-버전)).
- mdds: vendorId 02 48, 도메인 0, lease 10초, 공지 주기 3초, SPDP 유니캐스트 7410, SPDP 멀티캐스트 239.255.0.1:7400. 공지는 멀티캐스트로만 보내고, 처음 보는 참가자에게 한 번 유니캐스트로 보낸다.
- Cyclone은 구독자 (`cyclone_shape -S -d 0 -t Square -x 1`), Fast DDS는 발행자 (`fastdds_shape -P -d 0 -t Square -c BLUE -x 1 --write-period 100`)다. 두 벤더끼리는 사용자 데이터도 주고받지만 mdds1에는 오지 않는다 (유니캐스트).
- Cyclone은 `CYCLONEDDS_URI='<Tracing><Category>discovery</Category><OutputFile>stdout</OutputFile></Tracing>'`로 discovery 트레이스를 shape_main 출력과 함께 `.cyclone.log`에 남긴다.
- 캡처는 mdds1의 `eth0`에서 `tcpdump "udp or igmp"`로 한다. mdds1이 보낸 멀티캐스트는 loopback 복사본 때문에 두 번씩 잡힌다 ([cyclone-fastdds와 같다](../cyclone-fastdds/README.md#공통-조건)).
- 다시 만들기: `docker/`에서 `docker compose build tools`, `docker compose up -d cyclone fastdds mdds1` 뒤 `./capture-spdp-scenario.ts <이름>` (기존 파일이 있으면 `--force`). 다시 만들면 프레임 번호, 시각, guidPrefix, Cyclone의 유니캐스트 포트가 바뀌므로 아래 그림과 chapter9 본문 5.2절을 함께 고친다.
- Wireshark 4.6.9 기준. 필터 `rtps`.

## 파일
| 시나리오 | 무엇을 | 캡처한 곳 |
|---|---|---|
| `spdp-leave` | 셋이 서로 발견한 뒤 mdds가 20초에 정상 종료하며 떠남을 알린다 | `spdp-leave.pcap` (mdds1) |
| `spdp-lease` | 셋이 서로 발견한 뒤 Cyclone을 약 12초에, mdds를 약 27초에 SIGKILL로 강제 종료한다 | `spdp-lease.pcap` (mdds1) |

`<시나리오>.mdds.log`는 `spdp`, `.cyclone.log`는 Cyclone (트레이스 포함), `.fastdds.log`는 Fast DDS의 출력이다. `spdp-lease.mdds.log`에는 강제 종료 때문에 마지막 `leaving` 줄이 없다.

## spdp-leave
```
mdds1:   spdp --interface 172.28.0.20 --seconds 20
cyclone: cyclone_shape -S -d 0 -t Square -x 1            (2초 뒤)
fastdds: fastdds_shape -P -d 0 -t Square -c BLUE -x 1 --write-period 100
         mdds가 끝나고 8초 뒤 두 벤더에 SIGINT
```

### 흐름
프레임 72개: SPDP DATA 56개 (mdds 20, 그 가운데 멀티캐스트 16은 복사본 포함. Cyclone 9. Fast DDS 27, 그 가운데 mdds로 온 유니캐스트 11), IGMP 16개. 실선은 유니캐스트, 점선은 멀티캐스트다. mdds의 주기 공지 (3초마다, 27-53)와 벤더의 주기 멀티캐스트 공지는 일부만 그렸다.

```mermaid
sequenceDiagram
    participant M as mdds1 (.20)
    participant C as cyclone (.10)
    participant F as fastdds (.11)

    M-->>C: 1-2 (0.00s) DATA(p) (+ 복사본)
    Note left of M: 3-6: IGMP join 239.255.0.1
    C-->>M: 8 (2.15s) DATA(p)
    M->>C: 9 (2.15s) DATA(p), 7411 -> 43158
    C->>M: 10 (2.15s) DATA(p), -> 7410
    F-->>M: 11 (2.22s) DATA(p)
    M->>F: 12 (2.22s) DATA(p), -> 7410
    loop 13-25: 0.1초 간격 6번
        F->>M: DATA(p), -> 7410
    end
    loop 30-32: 1초 간격 (3.15s, 4.15s, 5.16s)
        C->>M: DATA(p), -> 7410
    end
    loop 33-50: 3초 간격 (5.74s ... 17.75s)
        F->>M: DATA(p), -> 7410
    end
    M-->>C: 55-56 (20.00s) DATA(p[UD]) (+ 복사본)
    M->>F: 57 (20.00s) DATA(p[UD])
    M->>C: 58 (20.00s) DATA(p[UD])
    Note left of M: 59-62 (20.11s, 20.59s): IGMP leave
    F-->>M: 63, 64, 66, 69 (20.75s ... 29.76s) DATA(p)
    C-->>M: 65 (26.25s) DATA(p)
    F-->>M: 70 (29.81s) DATA(p[UD])
```

- `spdp-leave.cyclone.log`에 mdds 참가자 (`248ac1c:140000:310000:1c1`)의 `SPDP ST0 ... NEW` (Cyclone 시각 1795832518.864)와 `SPDP ST3 ... delete_proxy_participant` (1795832536.7215), `SPDP ST3 ... unknown not allowed` (1795832536.7227)가 있다. 프레임 55의 시각은 1795832536.7210 (`frame.time_epoch`)이다.
- Fast DDS가 mdds의 7410으로 보내던 유니캐스트는 50 (17.75s)이 마지막이다. 그 뒤 Fast DDS의 공지 (63-69)는 멀티캐스트뿐이다.
- `spdp-leave.mdds.log`는 2.168s에 Cyclone, 2.269s에 Fast DDS를 발견하고, 20.002s에 `leaving, 2 participant(s) known`이다.

### 질문
- Cyclone은 SIGINT로 끝날 때 DATA(p[UD])를 보내지 않았다. Fast DDS는 보냈다 (70). -> chapter9 (확인할 것)
- Cyclone은 처음 보는 mdds에게 1초 간격으로 유니캐스트를 네 번 (10, 30-32) 보내고 그 뒤로는 멀티캐스트만 보낸다. Fast DDS는 3초마다 유니캐스트를 계속 보낸다. -> chapter9 6절

## spdp-lease
```
mdds1:   spdp --interface 172.28.0.20 --seconds 60
cyclone: cyclone_shape -S -d 0 -t Square -x 1            (2초 뒤)
fastdds: fastdds_shape -P -d 0 -t Square -c BLUE -x 1 --write-period 100
         벤더를 시작하고 10초 뒤 cyclone_shape에, 25초 뒤 spdp에 SIGKILL
         mdds가 끝나고 15초 뒤 fastdds에 SIGINT
```

### 흐름
프레임 82개: SPDP DATA 66개 (mdds 22, Cyclone 7, Fast DDS 37), IGMP 16개. 1-45의 발견 흐름은 spdp-leave와 같은 모양이다 (프레임 번호도 거의 같다).

```mermaid
sequenceDiagram
    participant M as mdds1 (.20)
    participant C as cyclone (.10)
    participant F as fastdds (.11)

    Note over M,F: 1-40: spdp-leave의 1-40과 같은 발견
    C-->>M: 41 (10.24s) DATA(p) (Cyclone의 마지막 메시지)
    Note over C: 46-47 (12.35s, 12.90s): IGMP leave (SIGKILL)
    loop 48-64: 3초 간격 (14.75s ... 26.76s)
        F->>M: DATA(p), -> 7410
    end
    M-->>F: 66-67 (27.02s) DATA(p) (mdds의 마지막 메시지, + 복사본)
    Note left of M: 68-71 (27.48s, 27.99s): IGMP leave (SIGKILL)
    F->>M: 72, 74, 76 (29.76s, 32.77s, 35.77s) DATA(p), -> 7410
    F-->>M: 78, 79 (38.77s, 41.77s) DATA(p)
    F-->>M: 80 (42.86s) DATA(p[UD])
```

- `spdp-lease.mdds.log`의 `20.303s removed 01104ad609bb6f517163d7c6 (LeaseExpired)`가 Cyclone을 지운 때다. 41의 시각 + Cyclone이 알린 lease 10초 = 20.24s다.
- Fast DDS가 mdds의 7410으로 보내던 유니캐스트는 76 (35.77s)이 마지막이고, 38.77s (78)부터는 멀티캐스트뿐이다. 67의 시각 + mdds가 알린 lease 10초 = 37.02s다.
- `spdp-lease.fastdds.log`에는 Cyclone의 reader와 매칭되었다가 풀린 줄 (`matched readers 1`, `matched readers 0`)이 있다.

### 질문
- Fast DDS는 mdds를 지운 시각을 출력하지 않는다. 유니캐스트가 멈춘 것 말고 확인할 방법은? -> chapter11

## 세 구현의 차이 (이 캡처에서 확인한 것)
| 항목 | mdds | Cyclone | Fast DDS |
|---|---|---|---|
| 처음 보는 참가자에게 | 유니캐스트 한 번 (9, 12) | 1초 간격으로 유니캐스트 네 번 (10, 30-32) | 0.1초 간격 여섯 번 (13-25), 그 뒤 3초마다 |
| 주기 공지의 목적지 | 멀티캐스트만 | 멀티캐스트만 (8초 간격. 2.25s, 10.25s, 18.25s, 26.25s) | 멀티캐스트와 아는 참가자의 유니캐스트 |
| 정상 종료할 때 DATA(p[UD]) | 보낸다 (55-58) | 보내지 않았다 (spdp-leave) | 보낸다 (spdp-leave 70, spdp-lease 80) |
