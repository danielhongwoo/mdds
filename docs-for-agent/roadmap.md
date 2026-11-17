# mdds 로드맵

목표: OMG DDS 표준을 **직접 구현하며 이해**하고, 그 과정을 다른 학습자가 따라올 수 있는 **교재** ([book/](../book/README.md))로 쓴다. chapter가 진행 단위다. chapter마다 "읽을 규격 -> 구현 -> 완료 기준(검증)"을 저자 노트에 두고, 작업을 마치면 그 결과로 본문을 쓴다 (규칙은 [conventions/book.md](conventions/book.md)).
최종 검증 기준은 **타 벤더(Cyclone DDS, Fast DDS)와의 상호운용**이다.

이 문서는 전체 지도다. chapter별 체크리스트, 확인할 것, 진행 기록은 [notes/](notes/) 아래 chapter의 book 디렉터리와 같은 이름의 파일 (`NN-<slug>.md`)에 둔다. 용어는 [glossary](../book/glossary.md), 규격 요약표와 조사 결과는 [research](research/)를 본다.

최초 조사일: 2026-10-27

---

## 1. chapter 현황

상태는 chapter의 작업 상태다: 대기 / 진행 중 / 완료. 저자 노트의 "상태:" 줄과 같게 유지한다. 본문이 있는 chapter는 [book/README.md 목차](../book/README.md#목차)에서 제목에 링크가 걸려 있다.

| chapter | 제목 | 저자 노트 | 상태 |
|---|---|---|---|
| 0 | 들어가며 (구현 없음) | [00-introduction](notes/00-introduction.md) | 완료 |
| 1 | 실습 환경 (구현 없음) | [01-environment](notes/01-environment.md) | 완료 |
| 2 | 멀티캐스트 (구현 없음) | [02-multicast](notes/02-multicast.md) | 완료 |
| 3 | 첫 DDS 통신 (구현 없음, 관찰) | [03-first-communication](notes/03-first-communication.md) | 완료 |
| 4 | 같은 규격, 다른 구현 (구현 없음, 관찰) | [04-vendor-differences](notes/04-vendor-differences.md) | 완료 |
| 5 | DCPS 개념 모델 | [05-dcps-concepts](notes/05-dcps-concepts.md) | 완료 |
| 6 | CDR 직렬화 (XCDR1) | [06-cdr](notes/06-cdr.md) | 완료 |
| 7 | RTPS 메시지 계층 | [07-rtps-messages](notes/07-rtps-messages.md) | 완료 |
| 8 | Best-effort 전송 + UDP | [08-best-effort-udp](notes/08-best-effort-udp.md) | 진행 중 |
| 9 | SPDP (참가자 디스커버리) | [09-spdp](notes/09-spdp.md) | 대기 |
| 10 | Reliable 프로토콜 | [10-reliable](notes/10-reliable.md) | 대기 |
| 11 | SEDP + 매칭 (첫 상호운용) | [11-sedp-matching](notes/11-sedp-matching.md) | 대기 |
| 12 | ROS 2 상호운용 (권장) | [12-ros2-interop](notes/12-ros2-interop.md) | 대기 |
| 13 | key 인스턴스와 수명주기 | [13-instances](notes/13-instances.md) | 대기 |
| 14 | DCPS API 완성 + OMG 상호운용 테스트 | [14-dcps-api](notes/14-dcps-api.md) | 대기 |
| 15 | 단편화 + 성능 | [15-fragmentation-perf](notes/15-fragmentation-perf.md) | 대기 |
| 16 | DDS-XTypes | [16-xtypes](notes/16-xtypes.md) | 대기 |
| 17 | IDL 4.2 컴파일러 | [17-idl-compiler](notes/17-idl-compiler.md) | 대기 |
| 18 | DDS-Security (선택) | [18-security](notes/18-security.md) | 대기 |
| 19 | 디스커버리 벤더 확장 (정적 디스커버리, Discovery Server) | [19-discovery-extensions](notes/19-discovery-extensions.md) | 대기 |
| 20 | TCP와 WAN 전송 (벤더 확장) | [20-tcp-wan](notes/20-tcp-wan.md) | 대기 |
| 21 | 중계와 브리지 (DDS Router, Zenoh 브리지) | [21-bridges](notes/21-bridges.md) | 대기 |
| 22 | 기타 (선택) | [22-extras](notes/22-extras.md) | 대기 |

---

## 2. 대상 규격 지도

| 규격 | 최신 정식판 | 역할 | 이 프로젝트에서 |
|---|---|---|---|
| DDS (DCPS) | 1.4 (2015) | API/엔티티/QoS 모델 | 핵심 |
| DDSI-RTPS | 2.5 (2022) | 와이어 프로토콜, 디스커버리, UDP 매핑 | 핵심 |
| CORBA CDR (CORBA 3.3 Part 2 Sec. 9.3) | 3.3 (2012) | 기본 직렬화 규칙 | 핵심 (XCDR1의 기반) |
| DDS-XTypes | 1.3 (2020), 1.4 beta 진행 중 | 타입 시스템, XCDR1/XCDR2, TypeObject | 후반 |
| IDL | 4.2 (2018) | 타입 정의 언어, 어노테이션 | 후반 (초기엔 손으로 쓴 trait 구현으로 대체) |
| DDS-Security | 1.2 (formal/25-03-06). 1.1은 2018 | 인증/접근제어/암호화 플러그인 | 선택 |
| DDS-XRCE | 1.0 (2020, formal/20-02-01) | 자원이 극히 제한된 기기를 Agent를 거쳐 DDS에 붙이는 프로토콜 | 비교 대상 (chapter0) |
| DDS-RPC 1.0, DDS-XML 1.0, DDS-TSN, DDS-WEB | - | 부가 규격 | 선택 |

- 로컬 사본: `omg-specs/` (git 제외). PDF와 `pdftotext -layout` 추출본이 있다.
- 규격 PDF: https://www.omg.org/spec/DDS/1.4/PDF , https://www.omg.org/spec/DDSI-RTPS/2.5/PDF , https://www.omg.org/spec/DDS-XTypes/1.3 , https://www.omg.org/spec/IDL/4.2/PDF , https://www.omg.org/spec/DDS-SECURITY/

### 규격 간 의존 (읽는 순서)

```
DDS 1.4 Ch.2 (개념, QoS) --> DDSI-RTPS 2.5 --> DDS-XTypes 1.3 --> DDS-Security
CDR (CORBA, XTypes Sec. 7.4 XCDR1) --> DDSI-RTPS 2.5, DDS-XTypes 1.3 에서 사용
IDL 4.2 (기본 타입, @key 정도만 먼저) --> IDL 컴파일러 chapter (17) 에서 본격적으로
```

### Rust 언어 매핑과 API 설계
- 공식 Rust PSM은 없다. OMG에서 "IDL4 -> Rust 언어 매핑" RFP(mars/2026-3-6)가 나와 있다. 참여 의향서(LoI) 마감은 2026-06-18, 1차 제안서 마감은 2026-08-17이었다. **아직 채택된 표준이 아니다.**
  - RFP는 "이런 표준을 만들 테니 제안해 달라"는 공모다. 이후 제안서 제출 -> 투표로 채택(beta) -> 확정 태스크포스(FTF) -> formal 순서로 진행되며, 보통 몇 년이 걸린다.
  - 범위는 IDL 4.2의 모든 구문을 Rust로 매핑하는 것(타입 매핑 중심)이다. RFP 문서에 DDS나 CORBA 언급은 없다. 즉 DDS의 Rust API(DCPS PSM) 자체를 정하는 규격이 아니다. 비슷한 선례로 IDL4 -> C++ 매핑, IDL4 -> Java 매핑이 있다.
- 이 프로젝트에서는 **API 설계를 자유롭게** 하되 DCPS PIM 개념은 그대로 따른다. chapter17 IDL 컴파일러를 만들 때 RFP 진행 상황을 다시 확인한다.

---

## 3. 저장소 구조

### 이름
**결정: 구현과 crate 접두사는 mdds (my DDS)를 쓴다.** 독자가 책을 따라 직접 만드는 자기만의 DDS라는 뜻이다.
- 왜: 이름을 바꾸는 비용이 없고 (crate, 코드, 문서 전체), "my DDS"가 독자가 직접 만든다는 책의 취지와 맞는다. crates.io에서도 비어 있다.
- 알고 쓰는 충돌: 같은 이름의 C++ 라이브러리 mdds (Multi-Dimensional Data Structure, LibreOffice가 의존)가 있다. 분야가 달라 혼동될 일은 적다.
- 버린 대안
  - sdds (Scratch-built DDS 또는 simple DDS): 2014년 무선 센서망용 DDS 연구 sDDS와 겹치고, "simple"은 책이 뒤에서 다루는 범위 (XTypes, 보안, 벤더 확장)를 좁혀 보이게 한다. 바꾸는 비용에 비해 더 낫다고 보기 어렵다.
  - ddsfs (DDS from scratch): 이름 끝의 fs가 file system (sshfs, s3fs, procfs)으로 읽힌다.
  - ddsfg (DDS from ground): "from ground"는 영어로 어색하다 (굳어진 표현은 "from the ground up").

### 처음 구성 (chapter1-12)
경계를 모르는 상태에서 crate를 미리 잘게 나누면 의존 정리에 시간이 든다. 세 개로 시작하고, 경계가 분명해지면 나눈다.

```
mdds/
  crates/
    mdds-cdr        # CDR / XCDR 직렬화. 자체 trait (serde 사용 안 함: XTypes의 멤버 정보와 key-only view를 serde 데이터 모델로 표현할 수 없고, 바이트를 직접 쓰는 것이 학습 목적)
    mdds-rtps       # RTPS 타입, 메시지 파서/인코더, Writer/Reader 상태 머신, 디스커버리 - I/O-free core. mdds-cdr에 의존 (chapter7부터)
    mdds            # 사용자 API + UDP transport (드라이버)
  tools/
    mcast-check     # 컨테이너 사이 멀티캐스트 전달 확인 도구 (chapter2)
    shape_main      # OMG 상호운용 테스트용 ShapeType 앱 (chapter14)
  captures/         # 캡처한 pcap과 로그 (관찰 자료이자 테스트의 정답 바이트). <누가-누구>/ 로 나눔 (cyclone-fastdds, mcast-check)
  docker/           # Cyclone DDS / Fast DDS 실행 환경과 캡처 스크립트 (chapter1에서 만들고 이후 계속 사용)
  docs/             # 독자도 보는 공용 참고
    environment/    # 실행 환경 문서 (벤더 빌드, Docker 실행 호스트와 네트워크)
  docs-for-agent/   # 저자와 agent용
    roadmap.md      # 이 문서
    notes/          # chapter별 저자 노트 (NN-<slug>.md, book 디렉터리와 같은 이름)
    research/       # 조사 노트 (규격 요약표, 생태계 조사)
    conventions/    # 프로젝트 규약 (Rust, TypeScript, Markdown, 캡처, 교재)
  book/             # 학습자용 교재. chapter마다 디렉터리 (NN-slug/README.md, code/)
    glossary.md     # 용어 정리
  omg-specs/        # OMG 규격 PDF와 텍스트 추출본 (git 제외: 재배포 조건 때문)
```

### 나중에 나눌 후보
- `mdds-derive`: derive 매크로. chapter6은 손으로 쓴 trait 구현으로 두었다 (노트 6 결정). 타입이 많아지는 chapter16에서 의존 없는 `macro_rules!`나 chapter17의 코드 생성으로 대신할지 정한다
- `mdds-discovery`, `mdds-transport`: mdds-rtps / mdds가 커지면 분리
- `mdds-xtypes` (chapter16), `mdds-idl` (chapter17), `mdds-security` (chapter18)

## 4. 설계 원칙
- **I/O-free core** (I/O 없는 프로토콜 코어): 프로토콜 상태 머신이 소켓, 시계, 스레드, async 런타임을 직접 쓰지 않는다. 입력(받은 바이트, 현재 시각, 사용자 요청)을 받아 상태를 바꾸고, 출력(보낼 패킷과 목적지, 다음 타이머 시각, 이벤트)을 돌려주기만 한다. 실제 송수신과 대기는 바깥의 얇은 드라이버(tokio, mio, 테스트 하네스 등)가 맡는다.
  - 장점: 시간을 직접 주입하므로 타이머와 lease 만료를 즉시 테스트할 수 있다. 패킷 손실/재정렬/중복을 결정적으로 재현할 수 있다. 런타임에 독립적이고 fuzz 테스트가 쉽다. 규격의 상태 머신(RTPS 8.4)이 코드에 그대로 대응한다.
  - 단점: 코어와 드라이버 두 계층이 필요하다. 코어 안에서 `await`로 기다릴 수 없어서 모든 대기를 명시적인 상태와 타이머로 표현해야 한다.
  - 참고 구현: quinn-proto(QUIC), str0m(WebRTC), rustls(TLS). 커뮤니티에서는 이 패턴을 "sans-IO"라고도 부르므로 자료를 찾을 때는 이 이름으로 검색한다. 더 일반적인 설계 원칙으로는 "functional core, imperative shell"이 같은 생각이다.
  - tokio는 가장자리(transport, dcps async API)에서만 쓴다.
- **골든 바이트 테스트**: Cyclone/Fast DDS가 실제로 보낸 패킷(pcap)을 테스트 픽스처로 저장해 디코드 <-> 인코드 결과가 같은지 확인한다.
- **cargo-fuzz**: 메시지 파서와 ParameterList 파서에 적용한다 (`crates/mdds-rtps/fuzz/`. nightly가 필요해 루트 워크스페이스 밖에 둔다. chapter7).

---

## 5. 참고 자료
- 상호운용 테스트: https://github.com/omg-dds/dds-rtps (shape_main 규약: stdout 문자열 형식 고정, 플래그 -P/-S/-d/-t/-r/-b/-D/-x/-k)
- Rust 구현: https://github.com/Atostek/RustDDS , https://github.com/s2e-systems/dust-dds
- C/C++ 구현: https://github.com/eclipse-cyclonedds/cyclonedds , https://github.com/eProsima/Fast-DDS , https://github.com/OpenDDS/OpenDDS
- Wireshark RTPS 필드: https://www.wireshark.org/docs/dfref/r/rtps.html
