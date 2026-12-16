# 7. RTPS 메시지

[목차](../README.md) | 이전: [6 CDR 직렬화](../06-cdr/README.md) | 다음: [8 Best-effort 전송과 UDP](../08-best-effort-udp/README.md)

chapter6에서 샘플 하나가 페이로드 32바이트가 되는 규칙을 만들었다. 그 페이로드는 네트워크에 혼자 나가지 않는다. chapter3에서 Wireshark의 Info 열에 `INFO_TS, DATA, HEARTBEAT`로 보이던 것처럼, UDP 데이터그램 하나에 [RTPS 메시지](../glossary.md#프로토콜) 하나가 들어 있고 그 안에 서브메시지 여러 개가 이어진다. 이 chapter는 그 바이트 구조를 다룬다. 캡처의 메시지를 바이트로 읽고, 규격에서 배치와 받는 쪽의 규칙을 확인한 뒤, 메시지를 읽고 쓰는 코드를 `mdds-rtps` crate에 쓰고, 캡처의 메시지 전부를 읽었다가 다시 써서 같은 바이트가 되는지 본다.

끝나면 캡처의 어떤 RTPS 메시지든 헤더와 서브메시지로 나누어 설명할 수 있고, 그 일을 하는 코드가 테스트, fuzz 대상과 함께 있다. 서브메시지를 언제 보내고 받으면 무엇을 해야 하는지는 이 chapter의 범위가 아니다 (chapter8, chapter10).

## 1. 왜 필요한가

writer가 reader에게 전할 것은 샘플만이 아니다. 샘플을 쓴 시각, 몇 번째 샘플인지, 지금까지 몇 번부터 몇 번까지 보냈는지, 받는 쪽이라면 무엇을 받았고 무엇이 빠졌는지도 전해야 한다. RTPS는 이것을 종류별 서브메시지로 나누고, 한 번에 보낼 것들을 메시지 하나에 이어 붙인다. chapter3의 프레임 50은 "이 시각에 쓴 (INFO_TS) 12번 샘플 (DATA)이고, 내가 가진 것은 12번부터 12번까지다 (HEARTBEAT)"를 데이터그램 하나로 보낸 것이다.

이 구조에서 세 가지 성질이 나온다.
- **한 메시지에 여러 엔드포인트의 서브메시지가 섞인다.** 메시지 헤더는 보낸 참가자만 알리고, 어느 writer와 reader의 것인지는 서브메시지마다 4바이트 번호 (entityId)로 적는다.
- **앞의 서브메시지가 뒤의 서브메시지의 뜻을 바꾼다.** INFO_TS의 시각은 뒤따르는 DATA에 적용된다. 받는 쪽은 메시지 하나를 읽는 동안 이런 문맥을 상태로 유지해야 한다 (3.5절).
- **모르는 것은 건너뛸 수 있다.** 서브메시지마다 길이가 있어서, 받는 쪽이 모르는 종류를 만나도 그다음 서브메시지를 찾는다. 규격의 새 판이나 벤더가 서브메시지를 더해도 옛 구현이 나머지를 읽는 것은 이 때문이다 (3.7절).

비용도 있다. 메시지마다 헤더 20바이트, 서브메시지마다 헤더 4바이트가 붙고, 서브메시지 안에도 번호와 길이가 든다. 프레임 50은 데이터 28바이트를 싣는 RTPS 메시지가 120바이트다 (Lab 7-1에서 센다). 같은 크기의 샘플을 싣는 Fast DDS의 메시지 (reliable-fastdds-pub의 프레임 32)는 188바이트이고, 그 가운데 60바이트가 벤더 전용 서브메시지다. 문맥을 상태로 전하는 방식이라 서브메시지 하나만 떼어서는 뜻을 알 수 없다는 점도 비용이다. 고정된 헤더 하나에 필드를 모두 담는 프로토콜보다 읽는 코드가 길어진다.

### 1.1 작업 디렉터리

chapter6의 `my-code/`에 이어서 쓴다. `my-code/`가 없으면 (chapter6을 건너뛰었으면) 프로젝트 디렉터리에서 chapter6의 완성 코드를 복사한다 (`my-code/`의 뜻은 chapter5 1.1). 이미 있는 `my-code/`에 대고 실행하면 그 안에 `code/`가 한 겹 더 생기므로, 새로 시작하려면 먼저 지우거나 다른 이름으로 옮긴다.
```bash
cp -R book/06-cdr/code my-code
```
`my-code/crates/mdds-rtps`에는 chapter5의 `qos` 모듈만 있다. 이 chapter가 메시지 모듈을 더한다. 명령은 `my-code/`에서 실행하고 (`cd my-code`), 시작 상태는 다음 명령이 테스트 28개로 통과하는 것이다.
```bash
cargo test -p mdds-rtps
```
완성 코드는 [`code/`](code/)에 있다. 자기 코드와 견주어 읽을 때는 프로젝트 디렉터리에서 diff한다. 판정 기준은 `cargo test`가 통과하는 것이다.
```bash
diff -r my-code/crates book/07-rtps-messages/code/crates
```

## 2. 캡처에서 보기

### 2.1 Lab 7-1: 메시지 하나를 바이트로 읽기

#### 2.1.1 목표

RTPS 메시지 세 개를 Wireshark의 해석에 의존하지 않고 바이트에서 직접 나눈다. 어디까지가 메시지 헤더이고, 서브메시지가 어디서 시작해 어디서 끝나는지를 길이 필드만으로 찾는다.

#### 2.1.2 준비

[`reliable-cyclone-pub.pcap`](../../captures/cyclone-fastdds/README.md#reliable-cyclone-pub)과 [`reliable-fastdds-pub.pcap`](../../captures/cyclone-fastdds/README.md#reliable-fastdds-pub)을 Wireshark 4.6.9로 연다 (읽는 법은 [wireshark.md](../../docs/environment/wireshark.md)).

| 캡처 | 프레임 | Info 열 | 역할 |
|---|---|---|---|
| reliable-cyclone-pub | 50 | `INFO_TS, DATA, HEARTBEAT` | 규칙을 적용하며 따라 읽는다 |
| reliable-cyclone-pub | 44 | `INFO_DST, ACKNACK` | 비트맵 하나를 읽는다 |
| reliable-fastdds-pub | 32 | `INFO_DST, INFO_TS, DATA -> Square, Unknown[80]` | 규칙만으로 혼자 나눈다 |

상세 창에서 `Real-Time Publish-Subscribe Wire Protocol`을 고르면 바이트 창에서 RTPS 메시지에 해당하는 바이트가 강조된다. 그 첫 바이트를 0번으로 센다 (이더넷, IP, UDP 헤더 42바이트는 빼고 센다).

위치는 16진수로 적는다 (0x14는 십진수 20이다). 아래 절차에 실은 덤프는 RTPS 메시지만 잘라 낸 것이고, 왼쪽 열이 그 줄 첫 바이트의 위치다. Wireshark 바이트 창 왼쪽의 숫자는 프레임의 첫 바이트부터 센 것이라 이 책의 위치보다 0x2a (42) 크다.

tshark로는 프로젝트 디렉터리에서 다음 명령이 메시지의 바이트를 한 줄로 출력한다.
```bash
tshark -r captures/cyclone-fastdds/reliable-cyclone-pub.pcap -Y "frame.number == 50" -T fields -e udp.payload
```

읽는 법은 다섯 줄이다. 규격의 근거는 3절에서 본다.
1. 처음 20바이트는 메시지 헤더다: `RTPS` 4바이트, 프로토콜 버전 2바이트, vendorId 2바이트, 보낸 참가자를 가리키는 12바이트 (guidPrefix).
2. 그 뒤는 서브메시지의 연속이다. 서브메시지는 헤더 4바이트로 시작한다: 종류 (id) 1바이트, 플래그 1바이트 (비트마다 뜻이 있다), 길이 2바이트. 헤더 뒤의 바이트를 그 서브메시지의 내용이라고 부른다.
3. 플래그의 최하위 비트가 1이면 그 서브메시지는 리틀 엔디안이다. 길이 필드부터 그 엔디안으로 읽는다.
4. 길이는 내용의 바이트 수, 곧 헤더 4바이트 뒤부터 다음 서브메시지 헤더까지다. 다음 서브메시지는 "지금 위치 + 4 + 길이"에서 시작한다. 위치를 16진수로 적었으면 길이도 16진수 그대로 더한다.
5. 종류는 이 lab에 나오는 것만 적으면 `0x06` ACKNACK, `0x07` HEARTBEAT, `0x09` INFO_TS, `0x0e` INFO_DST, `0x15` DATA다.

#### 2.1.3 절차

1. 프레임 50의 메시지는 120바이트다.
   ```
   0000  52 54 50 53 02 05 01 10 01 10 04 b1 5a 02 62 c5
   0010  e7 7c 01 6f 09 01 08 00 60 f0 e1 6a b8 f5 12 16
   0020  15 05 34 00 00 00 10 00 00 00 00 00 00 00 02 02
   0030  00 00 00 00 0c 00 00 00 00 01 00 00 05 00 00 00
   0040  42 4c 55 45 00 00 00 00 a1 00 00 00 9c 00 00 00
   0050  14 00 00 00 00 00 00 00 07 01 1c 00 00 00 00 00
   0060  00 00 02 02 00 00 00 00 0c 00 00 00 00 00 00 00
   0070  0c 00 00 00 02 00 00 00
   ```
   읽는 법 1 ~ 4로 아래 표를 채운다. 서브메시지 헤더를 하나 읽을 때마다 다음 헤더의 위치를 계산한다.

   | 위치 | 크기 | 무엇 | 바이트 | 값 |
   |---|---|---|---|---|
   | 0x00 | 20 | 메시지 헤더 | `52 54 50 53` `02 05` `01 10` ... | `RTPS`, 버전 2.5, vendorId 01.10 |
   | 0x14 | 4 | 서브메시지 헤더 | `09 01 08 00` | INFO_TS, 리틀 엔디안, 길이 8 |
   | 0x18 | 8 | INFO_TS의 내용 | | |
   | | 4 | 서브메시지 헤더 | | |
   | | | 그 내용 | | |
   | | 4 | 서브메시지 헤더 | | |
   | | | 그 내용 | | |

   <details>
   <summary>해설</summary>

   | 위치 | 크기 | 무엇 | 바이트 | 값 |
   |---|---|---|---|---|
   | 0x00 | 20 | 메시지 헤더 | `52 54 50 53` `02 05` `01 10` `01 10 04 b1 5a 02 62 c5 e7 7c 01 6f` | `RTPS`, 버전 2.5, vendorId 01.10, guidPrefix |
   | 0x14 | 4 | 서브메시지 헤더 | `09 01 08 00` | INFO_TS, 리틀 엔디안, 길이 8 |
   | 0x18 | 8 | INFO_TS의 내용 | `60 f0 e1 6a` `b8 f5 12 16` | 시각 (초와 그 아래 분수) |
   | 0x20 | 4 | 서브메시지 헤더 | `15 05 34 00` | DATA, 리틀 엔디안, 길이 0x34 = 52 |
   | 0x24 | 52 | DATA의 내용 | `00 00 10 00` ... `00 00 00 00` | 아래 2단계 |
   | 0x58 | 4 | 서브메시지 헤더 | `07 01 1c 00` | HEARTBEAT, 리틀 엔디안, 길이 0x1c = 28 |
   | 0x5c | 28 | HEARTBEAT의 내용 | `00 00 00 00` ... `02 00 00 00` | 아래 3단계 |

   0x14 + 4 + 8 = 0x20, 0x20 + 4 + 0x34 = 0x58, 0x58 + 4 + 0x1c = 0x78이고, 0x78은 120이라 메시지의 끝과 맞는다 (십진수로는 20 + 12 = 32, 32 + 56 = 88, 88 + 32 = 120). 메시지의 전체 길이는 메시지 안에 없다. UDP 데이터그램의 길이가 곧 메시지의 길이다. guidPrefix의 앞 2바이트 `01 10`이 vendorId와 같다는 것도 본다 (3.3절).

   </details>
2. DATA의 내용 52바이트를 나눈다. 뒤쪽 32바이트는 chapter6에서 읽은 페이로드다.

   | 위치 | 크기 | 필드 | 바이트 | 값 |
   |---|---|---|---|---|
   | 0x24 | 2 | extraFlags | `00 00` | 0 |
   | 0x26 | 2 | octetsToInlineQos | `10 00` | 16. 이 필드 뒤부터 페이로드 (있으면 그 앞의 inline QoS)까지의 바이트 수 |
   | 0x28 | 4 | readerId | `00 00 00 00` | 특정 reader를 가리키지 않음 (3.5절) |
   | 0x2c | 4 | writerId | `00 00 02 02` | chapter3의 필터에 쓴 `0x00000202` |
   | 0x30 | 8 | writerSN | `00 00 00 00` `0c 00 00 00` | 12 |
   | 0x38 | 32 | serializedPayload | `00 01 00 00` + 데이터 28바이트 | 캡슐화 헤더 (CDR_LE)와 `BLUE 161 156 20` |

   페이로드가 0x38에서 시작한다는 것은 octetsToInlineQos로 계산한 것이다. 이 필드 바로 뒤 (0x28)에서 16 (0x10)바이트를 가면 0x38이다. 이 계산이 왜 필요한지는 5단계의 프레임 32에서 드러난다.

   두 가지를 더 본다. entityId 4바이트는 리틀 엔디안 서브메시지 안에서도 뒤집히지 않는다 (`00 00 02 02` 그대로). 바이트의 배열이지 정수가 아니기 때문이다. writerSN은 8바이트지만 64비트 정수 하나가 아니라 32비트 둘이다. 앞 4바이트가 상위 (0), 뒤 4바이트가 하위 (12)이고 각각이 리틀 엔디안이다. 64비트 리틀 엔디안 정수였다면 `0c 00 00 00 00 00 00 00`이었을 것이다.
3. HEARTBEAT의 내용 28바이트는 readerId `00 00 00 00`, writerId `00 00 02 02`, 번호 둘 `00 00 00 00 0c 00 00 00` (12)과 `00 00 00 00 0c 00 00 00` (12), 그리고 `02 00 00 00` (2)이다. 캡처 README는 HEARTBEAT를 `HB firstSN-lastSN`으로 적는다 ([표기](../../captures/cyclone-fastdds/README.md#흐름)). 이 메시지는 `HB 12-12`다. 마지막 값 2는 이 writer가 보낸 HEARTBEAT의 순번 (count)이다.
4. 프레임 44의 메시지는 68바이트다. 헤더 뒤에 INFO_DST (길이 12)와 ACKNACK (길이 28)이 있다.
   ```
   0000  52 54 50 53 02 05 01 10 01 10 04 b1 5a 02 62 c5
   0010  e7 7c 01 6f 0e 01 0c 00 01 0f a7 85 2b 01 33 2b
   0020  00 00 00 00 06 03 1c 00 00 00 04 c7 00 00 04 c2
   0030  00 00 00 00 01 00 00 00 01 00 00 00 00 00 00 80
   0040  01 00 00 00
   ```
   INFO_DST의 내용 12바이트 `01 0f a7 85 2b 01 33 2b 00 00 00 00`은 guidPrefix다. 이 메시지를 보낸 Cyclone의 것 (헤더의 `01 10 04 b1 ...`)이 아니라 받는 Fast DDS 참가자의 것이다 (앞 2바이트 `01 0f`가 Fast DDS의 vendorId다). ACKNACK의 내용은 다음과 같다.

   | 위치 | 크기 | 필드 | 바이트 | 값 |
   |---|---|---|---|---|
   | 0x28 | 4 | readerId | `00 00 04 c7` | Cyclone의 내장 reader. SEDP reader 정보를 받는다 |
   | 0x2c | 4 | writerId | `00 00 04 c2` | Fast DDS의 SEDP reader 정보 writer (chapter3 3.1의 `0x000004c2`) |
   | 0x30 | 8 | bitmapBase | `00 00 00 00` `01 00 00 00` | 1 |
   | 0x38 | 4 | numBits | `01 00 00 00` | 1 |
   | 0x3c | 4 | 비트맵 워드 | `00 00 00 80` | 0x80000000 |
   | 0x40 | 4 | count | `01 00 00 00` | 1 |

   비트맵 워드는 32비트 정수 하나이고 리틀 엔디안이므로 값은 0x80000000이다. 최상위 비트 하나만 1이다. 비트맵은 최상위 비트가 bitmapBase (1번), 그다음 비트가 2번, ... 을 가리킨다. numBits가 1이니 뜻이 있는 비트는 첫 비트 하나이고, 그것이 1이다. 캡처 README의 표기 `ACKNACK sub 1/1:1`은 "bitmapBase 1 / numBits 1 : 비트 1"이다 (`sub`는 README가 SEDP reader 정보 엔드포인트를 줄여 부르는 이름이다). 바이트 창에서 `80`이 워드의 맨 뒤에 보인다고 해서 마지막 비트로 읽으면 틀린다.

   README의 흐름에서 이 메시지의 앞뒤를 보면, 프레임 42에서 Fast DDS가 `HB sub 1-1`을 보냈고 프레임 47에서 1번 `DATA(r)`가 온다. 이 ACKNACK이 1번을 가리킨 것과 맞는다. 왜 이 순서로 오가는지는 chapter10에서 다룬다.
5. reliable-fastdds-pub의 프레임 32 (188바이트)를 같은 방법으로 혼자 나눈다. 서브메시지가 네 개다.
   ```
   0000  52 54 50 53 02 02 01 0f 01 0f a7 85 e1 01 e6 94
   0010  00 00 00 00 0e 01 0c 00 01 10 97 e1 a9 49 f1 82
   0020  8e 72 ca 97 09 01 08 00 8a 12 e2 6a d5 80 e8 ae
   0030  15 07 4c 00 00 00 10 00 00 00 02 07 00 00 01 02
   0040  00 00 00 00 02 00 00 00 70 00 10 00 ca c2 17 c3
   0050  18 36 3f 8e f1 16 0e ee de f9 e8 86 01 00 00 00
   0060  00 01 00 00 05 00 00 00 42 4c 55 45 00 00 00 00
   0070  c2 00 00 00 42 00 00 00 14 00 00 00 00 00 00 00
   0080  80 01 38 00 01 00 00 00 6d be 00 00 00 00 00 00
   0090  00 00 00 00 00 00 00 00 ac 1c 00 0a 8a 12 e2 6a
   00a0  e9 4e ea ae 0d 00 00 00 00 00 00 00 80 0a 00 00
   00b0  00 00 00 00 00 00 00 00 00 00 00 00
   ```

   <details>
   <summary>해설</summary>

   | 위치 | 크기 | 무엇 | 바이트 | 값 |
   |---|---|---|---|---|
   | 0x00 | 20 | 메시지 헤더 | `52 54 50 53` `02 02` `01 0f` ... | 버전 2.2, vendorId 01.0f |
   | 0x14 | 4 + 12 | INFO_DST | `0e 01 0c 00` + guidPrefix | 받는 Cyclone 참가자의 guidPrefix `01 10 97 e1 ...` |
   | 0x24 | 4 + 8 | INFO_TS | `09 01 08 00` + 시각 | |
   | 0x30 | 4 + 76 | DATA | `15 07 4c 00` ... | 플래그 0x07, 길이 0x4c = 76 |
   | 0x80 | 4 + 56 | 종류 0x80 | `80 01 38 00` ... | 길이 0x38 = 56 |

   20 + 16 + 12 + 80 + 60 = 188이다. DATA의 내용 76바이트는 프레임 50보다 24바이트 길다. 고정 필드 20바이트 (readerId가 이번에는 `00 00 02 07`로 정해져 있다) 뒤, 페이로드 `00 01 00 00 05 00 00 00 ...` 앞에 `70 00 10 00` + 16바이트 + `01 00 00 00`이 들어 있다. 플래그가 0x05가 아니라 0x07인 것이 이 24바이트가 있다는 표시다 (inline QoS. 3.4절과 3.6절). 종류 0x80은 읽는 법 5의 목록에 없다. 그래도 길이 56을 알므로 메시지의 끝까지 정확히 건너뛸 수 있다.

   </details>

#### 2.1.4 기대 결과

- 프레임 50은 헤더 20 + INFO_TS 12 + DATA 56 + HEARTBEAT 32 = 120바이트로 나뉜다. 데이터 28바이트를 싣는 데 RTPS가 더한 것이 92바이트다 (캡슐화 헤더 4바이트 포함).
- 프레임 44의 비트맵 워드 `00 00 00 80`은 1번 하나를 가리킨다.
- 프레임 32는 서브메시지 네 개로 나뉘고, 모르는 종류 0x80도 길이로 건너뛸 수 있다.
- 두 벤더의 메시지 헤더는 버전 (2.5와 2.2)과 vendorId (01.10과 01.0f)가 다르다. Wireshark는 vendorId를 `01.16`, `01.15`처럼 둘째 바이트를 십진수로 적는다.

#### 2.1.5 확인 질문

- 프레임 50에서 HEARTBEAT 헤더의 위치 0x58은 어느 필드의 값으로 계산했는가?
- 프레임 44의 비트맵 워드가 `00 00 00 c0`이었다면 표기는 무엇이고 (numBits는 2라고 하자) 어느 번호를 가리키는가?

#### 2.1.6 이 chapter에서 답하지 않는 것

- HEARTBEAT와 ACKNACK를 언제 보내고, 받으면 무엇을 하는가. count는 어디에 쓰는가 -> chapter10
- 프레임 32의 inline QoS에 든 16바이트 (`PID_KEY_HASH`)의 뜻 -> chapter13

## 3. 규격 읽기

읽는 곳은 RTPS 2.5의 두 부분이다. 8.3절이 메시지의 논리 구조와 받는 쪽의 규칙을, 9.3절과 9.4절이 UDP 위에서의 바이트 배치를 정한다.

### 3.1 메시지와 헤더

메시지는 헤더 하나와 서브메시지 0개 이상이다 (RTPS 2.5 Sec. 8.3.3). 메시지의 길이는 메시지 안에 없고 전송 수단이 알려 준다. UDP에서는 데이터그램의 페이로드 하나가 메시지 하나다 (Sec. 9.4.1, 9.5).

헤더는 20바이트이고 모두 바이트 단위의 값이라 엔디안이 없다 (Sec. 9.4.4).

| 위치 | 크기 | 필드 | 뜻 |
|---|---|---|---|
| 0 | 4 | protocol | `RTPS` 네 글자 |
| 4 | 2 | version | 프로토콜 버전 (major, minor) |
| 6 | 2 | vendorId | 구현을 만든 벤더. OMG가 배정한다 |
| 8 | 12 | guidPrefix | 보낸 참가자. 서브메시지에 나오는 entityId 앞에 붙는 기본값 |

헤더가 무효인 경우는 셋이다: 20바이트가 안 되거나, 처음이 `RTPS`가 아니거나, major 버전이 받는 구현이 지원하는 것보다 크다 (Sec. 8.3.6.3). minor 버전이 달라도 무효가 아니다. Lab 7-1의 두 벤더가 2.2와 2.5로 서로 통신하는 근거다. 헤더의 구조와 서브메시지 헤더의 구조는 major 버전 2 안에서 바뀌지 않는다고 규격이 명시한다 (Sec. 9.4.4, 9.4.5.1).

### 3.2 서브메시지 헤더

모든 서브메시지는 같은 4바이트 헤더로 시작한다 (Sec. 9.4.5.1).

| 위치 | 크기 | 필드 | 뜻 |
|---|---|---|---|
| 0 | 1 | submessageId | 종류. 0x00 ~ 0x7f는 규격의 것, 0x80 ~ 0xff는 벤더 전용 |
| 1 | 1 | flags | 최하위 비트 (E)가 엔디안. 나머지는 종류마다 다르다 |
| 2 | 2 | octetsToNextHeader | 내용의 첫 바이트부터 다음 서브메시지 헤더까지의 바이트 수 |

**엔디안은 서브메시지마다 정한다.** E = 0이면 빅 엔디안, E = 1이면 리틀 엔디안이다 (Sec. 9.4.5.1.2). 길이 필드도 그 엔디안으로 읽는다. 한 메시지 안에 엔디안이 다른 서브메시지가 섞여도 된다. chapter6의 페이로드는 자기 캡슐화 헤더로 엔디안을 따로 알리므로, 서브메시지의 엔디안과 페이로드의 엔디안은 서로 관계가 없다.

**길이는 세 경우로 읽는다** (Sec. 9.4.5.1.3).
- 0보다 크면 다음 헤더까지의 바이트 수다. 마지막 서브메시지라면 메시지의 남은 바이트 수다.
- 0이고 종류가 PAD나 INFO_TS가 아니면, 이 서브메시지가 마지막이고 메시지 끝까지가 내용이다. 길이 필드가 16비트라 65535바이트를 넘는 내용을 표현할 수 없어서 둔 예외다.
- 0이고 종류가 PAD나 INFO_TS이면 내용이 없다는 뜻이고, 바로 다음에 서브메시지가 이어질 수 있다.

서브메시지는 메시지의 시작을 기준으로 4바이트 경계에서 시작한다 (Sec. 9.4.1). 헤더가 20바이트이고 서브메시지 헤더가 4바이트이므로, 내용의 길이가 4의 배수이면 저절로 지켜진다. 길이가 자유로운 것은 DATA의 페이로드뿐이고, chapter6에서 페이로드 끝에 패딩을 넣어 4의 배수로 맞춘 이유가 이것이다.

쓰지 않는 플래그 비트는 보낼 때 0으로 두고 받을 때 무시한다 (Sec. 9.4.5.1.2).

### 3.3 기본 타입

서브메시지의 내용은 몇 가지 기본 타입의 나열이다. 규격은 이 타입들을 IDL로 정의하고, 와이어 표현은 CDR을 따른다고 정한다 (Sec. 9.2.2, 9.3.2). chapter6의 정렬과 엔디안 규칙이 그대로 쓰인다는 뜻이다. 예외가 하나 있다 (SequenceNumberSet).

| 타입 | 크기 | 배치 | 출처 |
|---|---|---|---|
| GuidPrefix | 12 | 바이트 12개. 엔디안 없음 | Sec. 9.3.1.1 |
| EntityId | 4 | entityKey 3바이트 + entityKind 1바이트. 엔디안 없음 | Sec. 9.3.1.2 |
| GUID | 16 | GuidPrefix + EntityId | Sec. 9.3.1.5 |
| SequenceNumber | 8 | high (int32) 다음 low (uint32). 값 = high * 2^32 + low | Sec. 9.3.2.10 |
| SequenceNumberSet | 12 + 4M | bitmapBase (SequenceNumber), numBits (uint32), 32비트 워드 M개 | Sec. 9.4.2.6 |
| Time | 8 | seconds (uint32), fraction (uint32). 시각 = seconds + fraction / 2^32 | Sec. 9.3.2.2 |
| Locator | 24 | kind (int32), port (uint32), address 16바이트 | Sec. 9.3.2.4 |
| Count | 4 | int32 | Sec. 9.4.2.13 |

**GUID.** 엔티티 (참가자, writer, reader)의 전역 식별자다. 한 참가자의 엔티티는 모두 같은 GuidPrefix를 쓰고, EntityId가 참가자 안에서 엔티티를 가린다. GuidPrefix의 앞 2바이트는 vendorId와 같아야 한다 (Sec. 9.3.1.5). 벤더마다 나머지 10바이트를 만드는 방법이 달라도 서로 겹치지 않게 하려는 것이다. EntityId의 마지막 바이트 entityKind는 상위 2비트가 사용자 정의 (00) / 내장 (11) / 벤더 전용 (01)을, 하위 6비트가 종류를 나타낸다 (Sec. 9.3.1.2 표 9.1). Lab 7-1의 `00 00 02 02`는 사용자 정의 writer (key 있음, 0x02), `00 00 04 c7`은 내장 reader (key 있음, 0xc7)다. 내장 엔티티의 EntityId는 규격이 값까지 정해 두었다 (Sec. 9.3.1.3 표 9.2). 그래서 처음 만난 참가자에게도 디스커버리 메시지를 어느 entityId로 보낼지 미리 안다.

**SequenceNumber.** writer는 샘플을 쓰거나 인스턴스를 지울 때마다 변경 (change) 하나를 만들고 1부터 차례로 번호를 붙인다. 그 64비트 번호가 SequenceNumber다 (Sec. 8.3.5.4). 와이어에서는 32비트 둘로 나뉘고 high가 먼저다. 엔디안이 바뀌면 각 32비트 안의 바이트 순서만 바뀌고 high와 low의 순서는 그대로다.

**SequenceNumberSet.** bitmapBase부터 최대 256개 범위 안에서 번호들의 집합을 비트맵으로 나타낸다. ACKNACK이 "못 받은 번호"를, GAP이 "보내지 않을 번호"를 적는 데 쓴다. numBits가 뜻이 있는 비트 수이고, 워드 수는 M = (numBits + 31) / 32다. 번호 n의 비트는 `d = n - bitmapBase`일 때 워드 `d / 32`의 `1 << (31 - d % 32)`다 (Sec. 9.4.2.6). 곧 bitmapBase의 비트가 첫 워드의 최상위 비트다. numBits 하나가 비트 수와 워드 수를 겸하므로 이 타입은 CDR의 sequence가 아니라고 규격이 따로 적어 두었다. 유효한 집합의 조건은 bitmapBase >= 1과 0 <= numBits <= 256이다.

**Time.** 초와 그 아래 분수로 나타낸다. fraction의 단위는 2^-32초이므로 0x80000000이 0.5초다. 규격은 이 표현이 NTP (RFC 1305)의 것이라고만 적고 어느 시점부터 세는지는 정하지 않았다. 캡처의 두 벤더는 1970-01-01 UTC부터 센 값을 싣는다. 프레임 32의 INFO_TS 1793200778초는 2026-10-28 15:19:38 UTC이고, 그 프레임이 캡처된 시각보다 약 50마이크로초 앞선다. 서브메시지에서는 INFO_TS에만 나온다.

**Locator.** 메시지를 보낼 곳이다. kind가 1 (UDPv4)이면 IPv4 주소 4바이트를 address 16바이트의 맨 뒤에 두고 앞 12바이트는 0이다 (Sec. 9.3.2.4). 이 chapter의 서브메시지에는 나오지 않고 디스커버리 데이터 안에 나온다 (Lab 7-3에서 하나를 읽는다).

### 3.4 서브메시지 여덟 가지

이 chapter에서 읽고 쓰는 서브메시지다. 필드는 내용 안의 순서대로 적었다. E 플래그 (0x01)는 모두에게 있으므로 뺐다.

| 서브메시지 | id | 플래그 | 내용 | 출처 |
|---|---|---|---|---|
| DATA | 0x15 | Q 0x02 (inline QoS 있음), D 0x04 (페이로드가 샘플의 값), K 0x08 (페이로드가 key), N 0x10 (표준이 아닌 페이로드) | extraFlags 2, octetsToInlineQos 2, readerId 4, writerId 4, writerSN 8, inlineQos (Q일 때), serializedPayload (D나 K일 때) | Sec. 9.4.5.4 |
| HEARTBEAT | 0x07 | F 0x02 (Final: reader가 답하지 않아도 된다), L 0x04 (Liveliness: writer의 liveliness를 갱신하라는 표시), G 0x08 (그룹 정보가 뒤에 붙는다) | readerId 4, writerId 4, firstSN 8, lastSN 8, count 4 | Sec. 9.4.5.7 |
| ACKNACK | 0x06 | F 0x02 (Final: writer의 HEARTBEAT를 요구하지 않는다) | readerId 4, writerId 4, readerSNState (SequenceNumberSet), count 4 | Sec. 9.4.5.3 |
| GAP | 0x08 | G 0x02 (그룹 정보가 뒤에 붙는다), F 0x04 (filteredCount가 뒤에 붙는다. HEARTBEAT의 F와 다른 플래그다) | readerId 4, writerId 4, gapStart 8, gapList (SequenceNumberSet) | Sec. 9.4.5.6 |
| INFO_TS | 0x09 | I 0x02 (Invalidate: 시각 없음) | timestamp 8 (I = 0일 때만) | Sec. 9.4.5.12 |
| INFO_DST | 0x0e | 없음 | guidPrefix 12 | Sec. 9.4.5.9 |
| INFO_SRC | 0x0c | 없음 | 쓰지 않는 4바이트, version 2, vendorId 2, guidPrefix 12 | Sec. 9.4.5.11 |
| PAD | 0x01 | 없음 | 뜻 없는 바이트 (길이만큼) | Sec. 9.4.5.13 |

플래그의 글자는 규격이 붙인 이름이다. GAP, INFO_SRC, PAD는 이 책의 캡처에 나오지 않는다 (Lab 7-3에서 센다).

앞의 넷은 writer와 reader 사이에 오가는 것이고 (엔티티 서브메시지), 뒤의 넷은 뒤따르는 서브메시지의 문맥을 바꾸거나 자리만 차지한다. 각각의 역할은 한 줄씩만 적는다. 언제 보내는지는 chapter8과 chapter10에서 다룬다.
- **DATA**: writer가 변경 하나를 전한다. D 플래그면 페이로드가 샘플의 값, K 플래그면 key다. 둘 다 있는 것은 무효이고, 둘 다 없으면 페이로드가 없다 (Sec. 9.4.5.4.1). N 플래그는 페이로드가 표준 형식이 아니라는 표시다 (DDS-Security가 바꾼 페이로드 등).
- **HEARTBEAT**: writer가 가지고 있는 번호의 범위 (firstSN ~ lastSN)를 알린다.
- **ACKNACK**: reader가 bitmapBase 앞까지는 모두 받았고 비트맵에 든 번호는 받지 못했다고 알린다. 범위 안에서 비트가 0인 번호는 받았다는 뜻이 아니다. 규격은 그런 번호를 받았는지 알 수 없는 것으로 정한다 (Sec. 8.3.8.1.2).
- **GAP**: writer가 gapStart부터 gapList의 bitmapBase 앞까지, 그리고 gapList에 든 번호는 보내지 않는다고 알린다.
- **INFO_TS**: 뒤따르는 DATA를 쓴 시각. I 플래그면 "시각 없음"으로 되돌린다.
- **INFO_DST**: 뒤따르는 서브메시지가 향하는 참가자.
- **INFO_SRC**: 뒤따르는 서브메시지의 출처 (참가자, 버전, vendorId)를 메시지 헤더의 것과 다른 값으로 바꾼다.
- **PAD**: 정렬을 맞추려고 넣는 빈 자리.

DATA의 `octetsToInlineQos`는 이 필드 바로 뒤부터 inlineQos까지의 바이트 수다. 지금 판에서는 늘 16 (readerId 4 + writerId 4 + writerSN 8)이다. 그런데도 필드로 둔 것은 뒤 판이 writerSN 뒤에 필드를 더할 수 있게 하기 위해서이고, 받는 쪽은 16이라고 가정하지 말고 늘 이 값으로 inlineQos의 위치를 찾아야 한다 (Sec. 9.4.5.4.3). `extraFlags`는 플래그 8비트가 모자랄 때를 위한 자리로, 지금은 0이다.

규격에는 이 밖에 DATA_FRAG, HEARTBEAT_FRAG, NACK_FRAG (큰 샘플의 조각. chapter15), INFO_REPLY, INFO_REPLY_IP4 (답을 보낼 주소), RTPS_HE (HeaderExtension)가 있다. HEARTBEAT의 G 플래그와 GAP의 G, F 플래그는 내용 뒤에 필드를 더 붙인다. 이 chapter의 코드는 이것들을 해석하지 않고 3.7절의 규칙대로 건너뛴다.

### 3.5 Receiver: 메시지를 읽는 동안의 상태

Lab 7-1에서 DATA는 writerId 4바이트만 실었다. GUID의 나머지 12바이트는 어디서 오는가. 규격은 받는 쪽이 메시지 하나를 읽는 동안 유지하는 상태를 Receiver라고 부르고, 그 상태에서 온다고 정한다 (Sec. 8.3.4). 상태는 메시지마다 새로 만든다. 이 chapter가 다루는 항목은 다음과 같다 (Sec. 8.3.4 표 8.17, Sec. 8.3.6.4).

| 항목 | 처음 값 | 바꾸는 것 |
|---|---|---|
| sourceGuidPrefix, sourceVersion, sourceVendorId | 메시지 헤더의 값 | INFO_SRC |
| destGuidPrefix | 메시지를 받은 참가자의 guidPrefix | INFO_DST |
| haveTimestamp, timestamp | 없음 | INFO_TS (INFO_SRC는 없음으로 되돌린다) |

엔티티 서브메시지의 GUID는 이 상태와 서브메시지의 entityId를 붙여 만든다 (Sec. 8.3.8.1.5, 8.3.8.2.5).
- DATA, HEARTBEAT, GAP: writer의 GUID = sourceGuidPrefix + writerId, reader의 GUID = destGuidPrefix + readerId.
- ACKNACK은 reader가 보내므로 반대다: reader의 GUID = sourceGuidPrefix + readerId, writer의 GUID = destGuidPrefix + writerId.

Lab 7-1의 프레임 44에 적용해 본다. ACKNACK이므로 reader의 GUID는 메시지 헤더의 guidPrefix `01 10 04 b1 5a 02 62 c5 e7 7c 01 6f`에 readerId `00 00 04 c7`을 붙인 것이고 (보낸 Cyclone 쪽), writer의 GUID는 INFO_DST가 알린 `01 0f a7 85 2b 01 33 2b 00 00 00 00`에 writerId `00 00 04 c2`를 붙인 것이다 (받는 Fast DDS 쪽).

DATA의 readerId가 ENTITYID_UNKNOWN (`00 00 00 00`)이면 destGuidPrefix의 참가자 안에서 그 writer와 이어진 모든 reader가 대상이다 (Sec. 8.3.8.2.5).

**INFO_DST가 있고 없음은 무엇을 바꾸는가.** Lab 7-1에서 Fast DDS는 사용자 DATA 앞에 INFO_DST를 붙였고 (프레임 32) Cyclone은 붙이지 않았다 (프레임 50). INFO_DST가 없으면 destGuidPrefix는 처음 값, 곧 "메시지를 받은 참가자"다. 누가 받든 자기에게 온 것으로 읽는다. INFO_DST가 있으면 destGuidPrefix가 그 값으로 바뀌어, 다른 참가자가 그 메시지를 받았을 때 (멀티캐스트이거나 같은 포트를 여러 참가자가 듣는 경우) 자기 것이 아님을 안다. INFO_DST의 guidPrefix가 전부 0 (GUIDPREFIX_UNKNOWN)이면 처음 값으로 되돌린다 (Sec. 8.3.8.8.4). 프레임 50처럼 받는 참가자가 하나뿐인 유니캐스트 주소로 보낼 때는 두 방식의 결과가 같다.

### 3.6 ParameterList

프레임 32의 DATA 안에 들어 있던 24바이트 (`70 00 10 00` + 16바이트 + `01 00 00 00`)는 ParameterList다. (id, 길이, 값)을 늘어놓은 목록으로, 두 곳에 쓰인다. 하나는 DATA의 inline QoS (필드 이름은 inlineQos)로, 그 샘플 하나에 붙는 부가 정보다 ([용어 정리](../glossary.md#프로토콜)). 다른 하나는 디스커버리 DATA의 페이로드다 (chapter3에서 펼쳐 본 `PID_TOPIC_NAME`이 그 안의 파라미터다).

| 위치 | 크기 | 필드 | 뜻 |
|---|---|---|---|
| 0 | 2 | parameterId | 파라미터의 종류 (PID) |
| 2 | 2 | length | 값의 바이트 수. 늘 4의 배수 |
| 4 | length | value | 값. CDR로 직렬화한 것 |

규칙은 다음과 같다 (Sec. 9.4.2.11).
- 각 파라미터는 목록의 시작을 기준으로 4바이트 경계에서 시작한다. 그래서 길이는 늘 4의 배수이고, 값이 그보다 짧으면 (문자열 등) 뒤를 채운다.
- 값의 정렬은 값의 첫 바이트부터 다시 센다. chapter6에서 캡슐화 헤더 뒤부터 다시 센 것과 같은 방식이다.
- 목록은 끝을 알리는 표시 `PID_SENTINEL` (id 1. 이 책은 줄여서 sentinel이라고 쓴다)로 끝난다. sentinel의 길이 필드는 무시한다. `PID_PAD` (id 0)는 자리만 차지한다.
- 같은 id가 여러 번 나올 수 있다. 로케이터 여러 개처럼 값이 여럿인 항목을 이렇게 싣는다.
- id와 길이의 엔디안은 목록이 놓인 곳이 정한다. inlineQos는 서브메시지의 E 플래그, 페이로드 안의 목록은 캡슐화 식별자 (chapter6 3.4의 `PL_CDR_BE` / `PL_CDR_LE`)다.

프레임 32의 `70 00 10 00`은 id 0x0070, 길이 16이고, `01 00 00 00`이 sentinel이다.

id 16비트 가운데 상위 두 비트는 모르는 id를 만났을 때의 규칙을 정한다 (Sec. 9.4.2.11.2 표 9.6).

| 비트 | 0일 때 | 1일 때 |
|---|---|---|
| 0x8000 | 규격이 정한 id | 벤더 전용 id. 다른 벤더는 알아보지 못한다 |
| 0x4000 | 모르는 id이면 그 파라미터만 건너뛴다 | 모르는 id이면 오류로 다룬다 (must-understand): 그 서브메시지를 무시하고 다음 서브메시지로 간다 |

벤더 전용 id의 뜻은 메시지 헤더의 vendorId가 정한다. chapter4에서 본 것처럼 같은 0x8007이 Cyclone에서는 버전 문자열이고 Fast DDS에서는 4바이트 값이다.

must-understand 규칙은 3.7절의 "무효"와 다른 규칙이다. 모르는 must-understand PID를 만나면 그 서브메시지 하나만 버리고 다음 서브메시지로 간다. 메시지의 나머지를 버리지 않는다.

### 3.7 받는 쪽의 규칙

메시지를 읽는 쪽이 따라야 하는 규칙은 여섯이다 (Sec. 8.3.4.1). 코드의 주석이 이 번호로 가리킨다.
1. 서브메시지 헤더 4바이트를 다 읽을 수 없으면 메시지의 나머지는 무효다.
2. 다음 서브메시지의 위치는 길이 필드가 정한다. 이 필드가 틀렸으면 (메시지의 끝을 넘는다) 나머지는 무효다.
3. 모르는 submessageId의 서브메시지는 무시하고 다음으로 간다. 모르는 벤더의 벤더 전용 id (0x80 ~ 0xff)도 같다.
4. 모르는 플래그는 무시한다.
5. 아는 종류의 서브메시지에서도 다음 서브메시지는 늘 길이 필드로 찾는다. 내용 뒤에 모르는 필드가 덧붙어 있어도 건너뛰기 위해서다.
6. 아는 종류인데 내용이 무효인 서브메시지는 메시지의 나머지를 무효로 한다.

3, 4, 5는 건너뛰는 규칙이고 1, 2, 6은 나머지를 버리는 규칙이다. 버리는 범위는 그 서브메시지와 그 뒤의 서브메시지 전부다. 그 앞에서 읽은 서브메시지는 유효하다.

"아는 종류인데 무효"의 조건은 서브메시지마다 정해져 있다 (Sec. 8.3.8의 각 Validity 항). 길이가 고정 필드보다 짧은 경우는 모두에게 해당하고, 그 밖에 다음이 있다.

| 서브메시지 | 무효인 경우 | 출처 |
|---|---|---|
| DATA | writerSN이 1보다 작다. inlineQos가 무효다 | Sec. 8.3.8.2.3 |
| HEARTBEAT | firstSN이 1보다 작다. lastSN이 0보다 작다. lastSN < firstSN - 1 | Sec. 8.3.8.6.3 |
| ACKNACK | readerSNState가 무효다 (3.3절의 조건) | Sec. 8.3.8.1.3 |
| GAP | gapStart가 1보다 작다. gapList가 무효다 | Sec. 8.3.8.4.3 |

DATA 행의 "inlineQos가 무효다"가 무엇인지는 규격이 따로 정의하지 않았다. 이 책은 목록을 나눌 수 없는 경우 (sentinel이 없다, 길이가 내용을 넘는다, 길이가 4의 배수가 아니다)로 읽는다.

HEARTBEAT의 `lastSN = firstSN - 1`은 유효하다. 캡처 README의 흐름에 나오는 `HB 12-11` (reliable-cyclone-pub의 프레임 48)이나 `HB pub 1-0` (프레임 19 ~ 21)이 이 경우이고, 뜻은 chapter10에서 다룬다.

## 4. 구현

### 4.1 설계

`mdds-rtps`는 이 chapter부터 `mdds-cdr`에 의존한다. 이 crate는 소켓, 시계, 스레드를 쓰지 않는다 ([I/O-free core](../glossary.md#설계)). 이 chapter의 코드가 하는 일은 받은 바이트를 구조체로, 구조체를 보낼 바이트로 바꾸는 것뿐이다. 실제로 UDP로 보내고 받는 코드와 이 둘을 나누는 이유는 chapter8에서 다룬다.

| 모듈 | 내용 |
|---|---|
| `types` | `GuidPrefix`, `EntityId`, `Guid`, `ProtocolVersion`, `VendorId`, `SequenceNumber`, `SequenceNumberSet`, `Time`, `Locator`, `Count` |
| `parameter` | `ParameterId`, `Parameter`, `ParameterList` |
| `submessage` | `SubmessageHeader`, `Submessage` (서브메시지 여덟 가지와 `Unknown`) |
| `message` | `Header`, `Message`, 서브메시지 반복자 `Submessages`, `MessageError` |
| `receiver` | `Receiver` |

설계의 요점은 다섯이다.
- **기본 타입은 chapter6의 `CdrSerialize` / `CdrDeserialize`를 구현한다.** 서브메시지의 내용은 "내용의 0번 바이트가 기준인 `CdrReader`"로 읽는다. 서브메시지가 4바이트 경계에서 시작하고 필드가 모두 4바이트 이하로 정렬되므로, 기준을 메시지의 시작으로 잡은 것과 결과가 같다.
- **읽기는 구조만 본다.** `Message::decode`가 거부하는 것은 읽을 수 없는 바이트뿐이다. 3.7절 표의 값 조건 (writerSN >= 1 등)은 `is_valid()` 메서드로 따로 둔다. 이유는 Lab 7-3에서 캡처가 보여 준다.
- **해석하지 않는 서브메시지는 `Unknown`으로 바이트를 그대로 둔다.** 규격에 없는 id, 벤더 전용 id, 이 chapter가 구현하지 않은 id가 모두 여기로 온다. 읽을 때는 길이로 건너뛴 셈이고, 다시 쓰면 같은 바이트가 된다.
- **페이로드와 파라미터 값은 입력 슬라이스를 빌린다 (`&'a [u8]`).** 메시지 층은 바이트를 복사하지 않는다. 그래서 `Message<'a>`, `Submessage<'a>`에 수명 매개변수가 붙는다.
- **쓰기는 구조체에 있는 것만 쓴다.** 바이트를 더하지 않는다. 4의 배수가 아닌 페이로드는 오류로 알린다 (끝 패딩은 chapter6의 `to_payload`가 넣는다).

공개 API의 뼈대는 다음과 같다. Lab 7-3과 Lab 7-4의 코드가 이 이름을 그대로 부른다.

| 항목 | 하는 일 |
|---|---|
| `Message::parse(bytes)` | 헤더를 읽고 `(Header, Submessages)`를 돌려준다. 받는 쪽의 기본 경로 |
| `Submessages` (반복자) | 서브메시지를 하나씩 `Result`로 낸다. 오류를 한 번 내면 끝난다 |
| `Message::decode(bytes)` | 메시지 전체를 읽는다. 하나라도 읽지 못하면 오류 |
| `Message::encode()` | 메시지를 바이트로 쓴다 |
| `Submessage::decode(id, flags, body)` | 헤더의 id, 플래그와 내용 바이트로 서브메시지 하나를 읽는다 |
| `Submessage::id()`, `flags()`, `encode_body()` | 쓸 때 헤더에 넣을 값과 내용 바이트 |
| `Receiver::new(&header, local)`, `apply(&submessage)` | 3.5절의 상태를 만들고 서브메시지를 반영한다 |
| `Receiver::source_guid(id)`, `dest_guid(id)` | 지금 상태로 GUID를 만든다 |
| `ParameterList::decode(bytes, endianness)` | 목록과 읽은 바이트 수를 돌려준다 |
| `ParameterList::encode(&mut CdrWriter)` | 파라미터들과 `PID_SENTINEL`을 쓴다 |
| `ParameterList::from_payload(payload)` | 캡슐화 헤더가 `PL_CDR_BE` / `PL_CDR_LE`인 페이로드를 읽는다 |
| `Parameter::read::<T>(endianness)` | 값을 `T`로 읽는다. 정렬은 값의 0번 바이트부터 |

오류는 세 층이다. `MessageError` (메시지와 서브메시지 헤더)가 `SubmessageError` (서브메시지 하나의 내용)를 감싸고, 그것이 `ParameterListError`나 chapter6의 `CdrError`를 감싼다. 변이는 Lab 7-2에서 그것을 만드는 단계에 적었다.

### 4.2 Lab 7-2: 메시지를 읽고 쓰는 코드

#### 4.2.1 목표

Lab 7-1에서 손으로 한 일을 코드로 한다. 먼저 길이만으로 메시지를 서브메시지로 나누고, 그 뒤 서브메시지를 한 종류씩 더하면서 손으로 읽은 값과 코드가 읽은 값을 맞춘다. 완성본은 [`code/crates/mdds-rtps/`](code/crates/mdds-rtps/)에 있다.

#### 4.2.2 준비

1.1절의 `my-code/`에서 `cargo test -p mdds-rtps`가 테스트 28개로 통과하는 상태에서 시작한다.

확인용 테스트 파일을 먼저 만든다. `my-code/crates/mdds-rtps/tests/frames.rs`에 Lab 7-1의 덤프 셋을 문자열 상수로 옮긴다 (왼쪽의 위치 열은 뺀다). 이름은 `FRAME_50`, `FRAME_44`, `FRAME_32`로 한다. 문자열을 바이트로 바꾸는 `hex` 도우미는 chapter6의 `mdds-cdr/tests/shape_type.rs`에 쓴 것을 복사한다. 완성본은 [`code/crates/mdds-rtps/tests/frames.rs`](code/crates/mdds-rtps/tests/frames.rs)다.

상수는 `const FRAME_44: &str = "52 54 50 53 02 05 ... 01 00 00 00";`처럼 덤프의 바이트를 사이에 공백을 두고 적은 문자열이다 (줄을 바꿔 적어도 된다. `hex`가 공백을 무시한다).

세 메시지에 나오는 참가자 넷의 guidPrefix도 상수로 둔다 (2단계에서 `GuidPrefix` 타입을 만든 뒤에 쓴다).

| 상수 | 값 | 누구 |
|---|---|---|
| `CYCLONE_A` | `01 10 04 b1 5a 02 62 c5 e7 7c 01 6f` | 프레임 50과 44를 보낸 Cyclone 참가자 |
| `FASTDDS_A` | `01 0f a7 85 2b 01 33 2b 00 00 00 00` | 프레임 44를 받는 Fast DDS 참가자 |
| `FASTDDS_B` | `01 0f a7 85 e1 01 e6 94 00 00 00 00` | 프레임 32를 보낸 Fast DDS 참가자 |
| `CYCLONE_B` | `01 10 97 e1 a9 49 f1 82 8e 72 ca 97` | 프레임 32를 받는 Cyclone 참가자 |

이 파일의 테스트는 단계마다 하나씩 더한다. 아래 각 단계 끝의 "확인"이 그 테스트이고, 기대값은 Lab 7-1에서 손으로 읽은 값이다. `tests/` 아래의 파일은 crate를 밖에서 쓰는 코드와 같아서 공개된 이름만 쓸 수 있다. 그래서 단계마다 새로 만든 타입을 `src/lib.rs`에서 `pub use`로 내보낸다 (예: `pub use message::{Header, Message, MessageError, Submessages};`).

#### 4.2.3 절차

코드 조각 위의 경로는 완성본의 위치다. 단계마다 "확인"의 프레임 테스트와 표의 단위 테스트를 쓰고 실행한다. 테스트 이름은 완성본의 것이다.
```bash
cargo test -p mdds-rtps --test frames
cargo test -p mdds-rtps --lib
```

1. 의존을 선언하고 `mdds-cdr`에 두 가지를 더한다. `my-code/crates/mdds-rtps/Cargo.toml`에 다음을 더한다.
   ```toml
   [dependencies]
   mdds-cdr = { path = "../mdds-cdr" }
   ```
   `mdds-cdr`의 `CdrReader`에는 바이트 배열을 한 번에 읽는 메서드를 더한다. GuidPrefix 12바이트, EntityId 4바이트 같은 값에 쓴다 (테스트는 `read_array_takes_exactly_n_octets_without_alignment`).

   `code/crates/mdds-cdr/src/reader.rs`
   ```rust
   pub fn read_array<const N: usize>(&mut self) -> Result<[u8; N], CdrError> {
       Ok(self
           .take(N)?
           .try_into()
           .expect("take는 요청한 길이를 돌려준다"))
   }
   ```
   `CdrError`에는 변이 `BoundExceeded { offset, len, bound }`를 더한다. "읽은 길이가 그 타입이 허용하는 상한을 넘는다"는 뜻이고, 3단계의 SequenceNumberSet이 numBits가 256을 넘을 때 쓴다. `Display`의 `match`에도 한 줄을 더한다.
2. 길이만으로 나눈다. Lab 7-1의 읽는 법 1 ~ 4를 코드로 옮기는 단계이고, 서브메시지의 내용은 아직 해석하지 않는다. 파일 셋을 만들고 `lib.rs`에 `pub mod types;`, `pub mod submessage;`, `pub mod message;`를 더한다.
   - `types.rs`에는 헤더가 쓰는 세 타입만 먼저 둔다: `ProtocolVersion { major, minor }` (상수 `V2_5`), `VendorId([u8; 2])`, `GuidPrefix([u8; 12])` (전부 0인 상수 `UNKNOWN`). `GuidPrefix`의 `Debug`를 16진수를 붙여 쓴 형태로 직접 구현해 두면 실패한 테스트의 출력을 Wireshark와 견주기 쉽다.
   - `submessage.rs`에는 서브메시지 헤더와 "해석하지 않는 서브메시지"를 둔다. `SubmessageHeader { id, flags, octets_to_next_header }`에 `LEN = 4`, `decode([u8; 4])`, `encode() -> [u8; 4]`, `endianness()`를 쓴다. 길이 2바이트는 플래그의 E 비트가 정한 엔디안으로 읽고 쓴다. `Unknown<'a> { id, flags, body: &'a [u8] }`는 받은 바이트를 그대로 가진다. `enum Submessage<'a>`는 지금은 `Unknown` 하나만 변이로 가진다. `Submessage::decode(id, flags, body)`는 어떤 id든 `Unknown`을 돌려주고, `id()`, `flags()`, `encode_body()`는 가진 값을 그대로 돌려준다. 4단계부터 종류마다 변이를 더한다. 오류 타입 `SubmessageError`도 변이 `Element(CdrError)` 하나로 만들어 두고 `impl From<CdrError>`를 붙인다 (뒤 단계에서 `r.read()?`가 컴파일되려면 필요하다).
   - `message.rs`에는 `Header { version, vendor_id, guid_prefix }` (`LEN = 20`, `decode`, `encode`)와 반복자 `Submessages<'a> { message, offset }`, 그리고 `Message { header, submessages }`를 쓴다. `Header::decode`는 20바이트를 떼어 `RTPS`와 major 버전을 검사한다. 반복자의 `next`가 3.2절의 길이 규칙과 3.7절의 규칙 1, 2, 6을 구현한다.

   `code/crates/mdds-rtps/src/message.rs`
   ```rust
   fn next(&mut self) -> Option<Self::Item> {
       let offset = self.offset;
       let rest = self.message.get(offset..).filter(|rest| !rest.is_empty())?;
       // 무슨 일이 있어도 다음 호출은 끝난 것으로 본다. 성공하면 아래에서 다시 정한다.
       self.offset = self.message.len();

       let Some((header, after_header)) = rest.split_first_chunk::<{ SubmessageHeader::LEN }>()
       else {
           return Some(Err(MessageError::SubmessageHeaderTruncated { offset }));
       };
       let header = SubmessageHeader::decode(*header);
       let len = usize::from(header.octets_to_next_header);
       // RTPS 2.5 Sec. 9.4.5.1.3: 길이 0은 "메시지 끝까지"다. PAD와 INFO_TS만 예외로
       // 내용이 없다는 뜻이다.
       let body = if len == 0 && !matches!(header.id, id::PAD | id::INFO_TS) {
           after_header
       } else {
           match after_header.get(..len) {
               Some(body) => body,
               None => {
                   return Some(Err(MessageError::SubmessageLength {
                       offset,
                       octets_to_next_header: header.octets_to_next_header,
                       remaining: after_header.len(),
                   }));
               }
           }
       };
       match Submessage::decode(header.id, header.flags, body) {
           Ok(submessage) => {
               self.offset = offset + SubmessageHeader::LEN + body.len();
               Some(Ok(submessage))
           }
           Err(error) => Some(Err(MessageError::InvalidSubmessage {
               offset,
               id: header.id,
               error,
           })),
       }
   }
   ```
   `id::PAD`와 `id::INFO_TS`는 `submessage.rs`에 둔 id 상수다 (`pub mod id { pub const PAD: u8 = 0x01; ... }`. 값은 3.4절 표). 읽기 위치를 먼저 메시지의 끝으로 옮겨 두고 성공했을 때만 되돌리므로, 어떤 오류든 한 번 나면 반복이 끝난다. `Message::parse`는 헤더를 읽고 이 반복자를 돌려주고, `Message::decode`는 반복자를 끝까지 모은다. `Message::encode`는 헤더 20바이트 뒤에 서브메시지마다 헤더 4바이트와 `encode_body()`의 결과를 붙인다. 길이 필드에는 내용의 실제 길이를 쓰고, 65535바이트를 넘는 내용은 마지막 서브메시지일 때만 0으로 쓴다.

   | `MessageError`의 변이 | 뜻 |
   |---|---|
   | `HeaderTooShort`, `NotRtps`, `UnsupportedVersion` | 헤더가 무효다 (3.1절). major 버전이 2가 아니면 거부한다. 규격이 무효로 정한 것은 "더 큰 major"뿐이지만 RTPS 1.x는 형식이 달라 함께 거부한다 (mdds의 선택) |
   | `SubmessageHeaderTruncated { offset }` | 서브메시지 헤더 4바이트가 다 있지 않다 |
   | `SubmessageLength { offset, .. }` | 길이가 메시지의 끝을 넘는다 |
   | `InvalidSubmessage { offset, id, error }` | 아는 종류인데 내용을 읽을 수 없다. `error`가 `SubmessageError`다 |
   | `SubmessageTooLong { index, len }` | 쓸 때: 65535바이트를 넘는 내용이 마지막 서브메시지가 아니다 |

   확인: 세 프레임이 Lab 7-1에서 나눈 대로 나뉘고, 다시 쓰면 같은 바이트다 (`frames_split_by_length_and_encode_to_the_same_bytes`).

   `code/crates/mdds-rtps/tests/frames.rs`
   ```rust
   /// 메시지의 서브메시지마다 (id, 내용의 길이).
   fn layout(message: &Message<'_>) -> Vec<(u8, usize)> {
       message
           .submessages
           .iter()
           .map(|submessage| (submessage.id(), submessage.encode_body().unwrap().len()))
           .collect()
   }
   ```
   ```rust
   let bytes = hex(FRAME_50);
   assert_eq!(bytes.len(), 120);
   let message = Message::decode(&bytes).unwrap();
   assert_eq!(message.header.version, ProtocolVersion::V2_5);
   assert_eq!(message.header.vendor_id, VendorId([0x01, 0x10]));
   assert_eq!(message.header.guid_prefix, CYCLONE_A);
   assert_eq!(layout(&message), [(0x09, 8), (0x15, 52), (0x07, 28)]);
   assert_eq!(message.encode().unwrap(), bytes);
   ```
   프레임 44는 `[(0x0e, 12), (0x06, 28)]`, 프레임 32는 `[(0x0e, 12), (0x09, 8), (0x15, 76), (0x80, 56)]`이다. 이 테스트는 뒤 단계에서 변이를 더해도 그대로 통과해야 한다. 서브메시지를 해석하게 된 뒤에도 다시 쓴 바이트가 같은지를 계속 지켜 준다.

   | 단위 테스트 | 확인하는 것 |
   |---|---|
   | `header_is_twenty_octets_starting_with_rtps`, `header_errors`, `newer_minor_version_is_accepted` | 헤더의 배치. 19바이트, major 3, `XTPS`는 오류. minor 9는 통과 |
   | `message_with_only_a_header_has_no_submessages` | 헤더만 있는 메시지는 유효하고 서브메시지가 0개 |
   | `submessage_header_length_follows_the_endianness_flag` | 길이 44가 리틀 엔디안 `2c 00`, 빅 엔디안 `00 2c` |
   | `unknown_submessage_keeps_its_bytes` | id 0x80인 서브메시지는 바이트 그대로 |
3. `types.rs`에 나머지 기본 타입을 쓴다 (3.3절). 다음 단계의 서브메시지가 쓸 재료다.
   - `EntityId([u8; 4])`와 `Guid { prefix, entity_id }`. 바이트 배열 타입은 `write_bytes` / `read_array`로 옮기기만 한다. `EntityId`에는 `UNKNOWN` (`00 00 00 00`)과 규격 표 9.2의 값을 상수로 둔다. 이 chapter의 테스트가 쓰는 것은 `PARTICIPANT` (`00 00 01 c1`), `SPDP_BUILTIN_PARTICIPANT_ANNOUNCER` / `DETECTOR` (`00 01 00 c2` / `c7`), `SEDP_BUILTIN_SUBSCRIPTIONS_ANNOUNCER` / `DETECTOR` (`00 00 04 c2` / `c7`)다. chapter3 3.1의 표에 있던 writer들과, 마지막 바이트만 `c7`인 그 짝 reader들이다. 표 9.2 전체는 완성본에 있다.
   - `SequenceNumber(i64)`. 32비트 둘로 나누어 쓰고 읽는다. 쓸 때는 `w.write_i32((self.0 >> 32) as i32)` 다음에 `w.write_u32(self.0 as u32)`이고, 읽을 때는 `r.read_i32()`와 `r.read_u32()`를 차례로 읽어 `(i64::from(high) << 32) | i64::from(low)`로 합친다. 정해지지 않은 번호를 뜻하는 `SequenceNumber::UNKNOWN`은 high = -1, low = 0이다 (빅 엔디안으로 `ff ff ff ff 00 00 00 00`).
   - `SequenceNumberSet`은 `base`, `num_bits`, 워드 여덟 개 (`[u32; 8]`)를 가진다. 번호를 넣는 메서드가 3.3절의 식 그대로다.

   `code/crates/mdds-rtps/src/types.rs`
   ```rust
   pub fn insert(&mut self, seq: SequenceNumber) -> bool {
       let Some(delta) = self.delta(seq) else {
           return false;
       };
       // RTPS 2.5 Sec. 9.4.2.6: bitmap[deltaN / 32] & (1 << (31 - deltaN % 32))
       self.bitmap[(delta / 32) as usize] |= 1 << (31 - delta % 32);
       self.num_bits = self.num_bits.max(delta + 1);
       true
   }
   ```
   `delta`는 `seq - base`가 0 이상 256 미만일 때만 값을 돌려주는 비공개 메서드다. 쓸 때는 base, num_bits, 그리고 워드를 `num_bits.div_ceil(32)`개만 쓴다. 읽을 때는 numBits를 믿기 전에 검사한다. 256을 넘으면 워드를 읽지 않고 1단계의 `CdrError::BoundExceeded`를 낸다. `contains`, `iter`, 그리고 유효 조건 (base >= 1)을 보는 `is_valid`를 함께 쓴다. `Display`는 Lab 7-1에서 본 표기 (`1/1:1`)로 구현한다. 규격의 예 `1234/12:00110`은 끝의 0들을 0 하나로 줄여 적은 것이고 (비트 12개는 `001100000000`), 이 책의 `Display`는 numBits개를 모두 적는다.
   - `Time { seconds: u32, fraction: u32 }`에는 분수를 나노초로 바꾸는 `subsec_nanos()` (fraction x 10^9 / 2^32, 내림)를 둔다. Wireshark가 보여 주는 시각과 견줄 때 쓴다. `Locator { kind, port, address }`는 필드를 순서대로 쓰고 읽는다. `Count`는 `i32`의 별칭이다.

   | 단위 테스트 | 확인하는 것 |
   |---|---|
   | `sequence_number_is_high_then_low_in_both_endiannesses`, `sequence_number_unknown_is_high_minus_one_low_zero` | 2^32 + 2가 리틀 엔디안에서 `01 00 00 00 02 00 00 00`이다. `UNKNOWN`의 바이트 |
   | `sequence_number_set_matches_the_example_in_the_specification` | 규격의 예 `1234/12:00110`이 1236과 1237이다 (Sec. 9.4.2.6 표 9.5) |
   | `sequence_number_set_bit_zero_is_the_msb_of_the_first_word` | 1번만 든 집합의 워드가 빅 엔디안 `80 00 00 00`, 리틀 엔디안 `00 00 00 80` |
   | `sequence_number_set_word_count_follows_num_bits` | numBits 0, 32, 33, 256일 때 12, 16, 20, 44바이트 |
   | `sequence_number_set_rejects_numbers_outside_the_window`, `sequence_number_set_with_more_than_256_bits_is_an_error`, `sequence_number_set_validity_needs_base_of_at_least_one` | 범위 밖의 번호는 넣지 않는다. numBits 257과 0xffffffff는 `BoundExceeded`. base 0은 `is_valid()`가 거짓 |
   | `time_fraction_is_in_units_of_two_to_the_minus_32_seconds` | fraction 0x80000000이 0.5초 |
   | `locator_udpv4_address_is_in_the_last_four_octets` | 239.255.0.1:7400의 24바이트 |
   | `guid_is_prefix_then_entity_id_without_byte_swapping`, `entity_kind_tells_builtin_from_user_defined` | GUID 16바이트는 엔디안과 무관하다. entityKind의 상위 2비트 |
4. 고정 필드만 있는 서브메시지를 더한다. 캡처에 나오는 넷 (HEARTBEAT, ACKNACK, INFO_TS, INFO_DST)부터 쓰고 프레임 테스트로 확인한 뒤, 캡처에 없는 셋 (GAP, INFO_SRC, PAD)을 3.4절의 배치만 보고 더한다. 종류마다 struct를 두고 `Submessage`의 변이로 더한다. 플래그는 비트가 아니라 뜻으로 가진다: E 플래그는 `endianness: Endianness`, HEARTBEAT와 ACKNACK의 F는 `final_flag: bool`, HEARTBEAT의 L은 `liveliness_flag: bool`, INFO_TS의 I는 `timestamp: Option<Time>`의 `None`이다. 읽기는 3.4절 표의 순서대로 `r.read()?`를 늘어놓으면 된다.

   `code/crates/mdds-rtps/src/submessage.rs`
   ```rust
   fn decode(flags: u8, body: &[u8]) -> Result<Self, SubmessageError> {
       let endianness = endianness_of(flags);
       let mut r = CdrReader::new(body, endianness, XcdrVersion::V1);
       Ok(Heartbeat {
           endianness,
           final_flag: flags & Self::FLAG_FINAL != 0,
           liveliness_flag: flags & Self::FLAG_LIVELINESS != 0,
           reader_id: r.read()?,
           writer_id: r.read()?,
           first_sn: r.read()?,
           last_sn: r.read()?,
           count: r.read()?,
       })
   }
   ```
   struct마다 이 `decode`와, 뜻을 다시 비트로 모으는 `flags()`, 필드를 같은 순서로 쓰는 `encode(&self, w: &mut CdrWriter)`를 둔다. `Submessage::decode`의 `match`에 id마다 갈래를 더하고, `id()`, `flags()`, `encode_body()`도 변이마다 채운다. 내용 뒤에 남는 바이트는 읽지 않고 둔다 (3.7절 규칙 5). PAD는 길이만 가지고, 쓸 때 그만큼 0을 쓴다. 3.7절 표의 값 조건은 `Heartbeat::is_valid()`, `AckNack::is_valid()`, `Gap::is_valid()`로 쓴다.

   확인: 프레임 50의 INFO_TS와 HEARTBEAT (`frame_50_carries_a_timestamp_and_heartbeat_12_12`). 시각은 0x6ae1f060초이고 분수를 나노초로 바꾸면 86226804다 (Wireshark의 `12:53:52.086226804 UTC`). HEARTBEAT는 writerId `00 00 02 02`, firstSN 12, lastSN 12, count 2이고 F 플래그가 없다. 그리고 프레임 44의 INFO_DST와 ACKNACK (`frame_44_acknack_asks_for_sequence_number_1`).

   `code/crates/mdds-rtps/tests/frames.rs`
   ```rust
   let Submessage::AckNack(acknack) = &message.submessages[1] else {
       panic!("둘째 서브메시지는 ACKNACK이다");
   };
   assert!(acknack.final_flag); // 플래그 0x03 = E + F
   assert_eq!(
       acknack.reader_id,
       EntityId::SEDP_BUILTIN_SUBSCRIPTIONS_DETECTOR
   );
   assert_eq!(
       acknack.writer_id,
       EntityId::SEDP_BUILTIN_SUBSCRIPTIONS_ANNOUNCER
   );
   // 워드 `00 00 00 80`은 리틀 엔디안으로 0x80000000이고 최상위 비트가 bitmapBase (1번)다.
   assert_eq!(acknack.reader_sn_state.to_string(), "1/1:1");
   assert!(acknack.reader_sn_state.contains(SequenceNumber(1)));
   assert_eq!(acknack.count, 1);
   ```
   2단계의 테스트도 다시 실행한다. 프레임 50과 44의 서브메시지가 이제 `Unknown`이 아닌데도 같은 바이트로 다시 써져야 한다.

   | 단위 테스트 | 확인하는 것 |
   |---|---|
   | `heartbeat_layout`, `heartbeat_validity` | 28바이트의 배치와 플래그 0x03. `1-0`과 `12-11`은 유효, `12-10`은 무효 |
   | `acknack_layout_and_final_flag`, `gap_round_trips_and_checks_gap_start` | 빅 엔디안 ACKNACK의 비트맵 `a0 00 00 00` (3번과 5번). GAP의 gapStart 0은 무효 |
   | `info_timestamp_with_and_without_a_timestamp`, `info_destination_and_info_source_layout` | I 플래그면 내용이 0바이트. INFO_SRC의 앞 4바이트는 쓰지 않는 자리 |
   | `unused_flags_are_ignored_and_extra_octets_are_skipped` | 플래그 0xf9이고 뒤에 24바이트가 더 붙은 HEARTBEAT도 같은 값으로 읽힌다 |
   | `pad_keeps_only_its_length` | PAD는 길이만. 길이 26도 그대로 26 |

   HEARTBEAT와 INFO_TS가 생겼으니 `message.rs`의 나머지 단위 테스트를 쓴다.

   | 단위 테스트 (`message.rs`) | 확인하는 것 |
   |---|---|
   | `each_submessage_carries_its_own_endianness` | 빅 엔디안과 리틀 엔디안 HEARTBEAT가 한 메시지에 있다 |
   | `unknown_submessage_is_skipped_by_its_length` | 모르는 id 0x7f 뒤의 HEARTBEAT가 읽힌다 |
   | `length_zero_means_up_to_the_end_of_the_message`, `length_zero_info_ts_is_empty_and_parsing_continues` | 길이 0의 두 뜻 |
   | `truncated_submessage_header_invalidates_the_rest`, `length_past_the_end_invalidates_the_rest`, `invalid_known_submessage_invalidates_the_rest_but_not_what_came_before` | 오류 앞의 서브메시지는 읽히고, 오류는 한 번만 난다 |
5. `parameter.rs`에 ParameterList를 쓰고 (3.6절) `lib.rs`에 `pub mod parameter;`를 더한다. 목록을 (id, 값 바이트)로 나누기만 하고 값은 해석하지 않는다. `CdrReader`를 목록의 첫 바이트부터 새로 만들면 "목록의 시작 기준 4바이트 경계"가 저절로 맞는다.

   `code/crates/mdds-rtps/src/parameter.rs`
   ```rust
   pub fn decode(
       bytes: &'a [u8],
       endianness: Endianness,
   ) -> Result<(Self, usize), ParameterListError> {
       // 각 파라미터는 목록의 시작을 기준으로 4바이트 경계에서 시작한다.
       let mut r = CdrReader::new(bytes, endianness, XcdrVersion::V1);
       let mut parameters = Vec::new();
       loop {
           let id = ParameterId(r.read_u16().map_err(ParameterListError::Truncated)?);
           let length = usize::from(r.read_u16().map_err(ParameterListError::Truncated)?);
           if id == ParameterId::SENTINEL {
               return Ok((ParameterList { parameters }, r.position()));
           }
           if !length.is_multiple_of(4) {
               return Err(ParameterListError::UnalignedLength { id, length });
           }
           let value = r
               .read_bytes(length)
               .map_err(ParameterListError::Truncated)?;
           parameters.push(Parameter { id, value });
       }
   }
   ```
   읽은 바이트 수를 함께 돌려주는 것은 DATA 안에서 inline QoS 뒤에 페이로드가 이어지기 때문이다. sentinel은 목록에 담지 않는다. `encode(&self, w: &mut CdrWriter)`는 파라미터마다 id, 길이, 값을 쓰고 끝에 sentinel을 길이 0으로 붙인다. `ParameterId(u16)`에는 `is_vendor_specific()` (0x8000)과 `must_understand()` (0x4000)를 둔다. 어느 id를 아는지는 값을 해석하는 쪽 (chapter9, 11, 13)이 정하므로, 이 모듈은 비트만 알려 준다. `Parameter::read::<T>(endianness)`는 값의 슬라이스 위에 새 `CdrReader`를 만들어 읽고, `from_payload`는 chapter6의 `EncapsulationHeader::split`으로 캡슐화 헤더를 뗀 뒤 `decode`를 부른다.

   | `ParameterListError`의 변이 | 뜻 |
   |---|---|
   | `Truncated(CdrError)` | sentinel을 만나기 전에 바이트가 끝났거나 값이 목록 밖으로 나간다 |
   | `UnalignedLength { id, length }` | 길이가 4의 배수가 아니다 |
   | `ValueTooLong { id, length }` | 쓸 때: 값이 65535바이트를 넘는다 |
   | `NotParameterList(RepresentationId)` | 페이로드의 캡슐화 식별자가 `PL_CDR_BE` / `PL_CDR_LE`가 아니다 |

   확인: 프레임 32의 위치 0x48부터 읽으면 파라미터가 하나 (id 0x0070, 값 16바이트)이고 읽은 바이트 수가 24다 (`frame_32_inline_qos_is_one_parameter_and_a_sentinel`). Lab 7-1에서 `70 00 10 00` + 16바이트 + `01 00 00 00`으로 읽은 그 24바이트다.

   | 단위 테스트 | 확인하는 것 |
   |---|---|
   | `list_ends_at_the_sentinel_and_reports_consumed_bytes` | sentinel까지 12바이트를 읽고, 뒤의 바이트는 건드리지 않는다 |
   | `id_and_length_follow_the_given_endianness`, `sentinel_length_is_ignored` | 빅 엔디안 목록. sentinel의 길이가 0xffff여도 끝난다 |
   | `same_id_may_repeat_and_order_is_kept` | 같은 id 둘을 순서대로 꺼낸다 |
   | `missing_sentinel_is_an_error`, `length_beyond_the_buffer_is_an_error_not_a_panic`, `length_that_is_not_a_multiple_of_four_is_an_error` | sentinel 없음, 길이가 버퍼를 넘음, 길이 3 |
   | `id_bits_tell_vendor_specific_and_must_understand`, `payload_needs_a_pl_cdr_header` | 0x8007과 0x4001의 비트. `CDR_LE` 페이로드는 `NotParameterList` |
6. DATA를 더한다. 페이로드는 `enum SerializedPayload<'a> { Data(&'a [u8]), Key(&'a [u8]) }` 하나로 D와 K 플래그를 담고, `Data<'a>`는 `payload: Option<SerializedPayload<'a>>`와 `inline_qos: Option<ParameterList<'a>>`를 가진다. 둘 다 `None`일 수 있다. N 플래그는 `non_standard_payload: bool`이다.

   `code/crates/mdds-rtps/src/submessage.rs`
   ```rust
   fn decode(flags: u8, body: &'a [u8]) -> Result<Self, SubmessageError> {
       let endianness = endianness_of(flags);
       let has_data = flags & Self::FLAG_DATA != 0;
       let has_key = flags & Self::FLAG_KEY != 0;
       if has_data && has_key {
           return Err(SubmessageError::DataAndKeyFlags);
       }
       let mut r = CdrReader::new(body, endianness, XcdrVersion::V1);
       // extraFlags: 이 버전은 0으로 보내고 받는 쪽은 해석하지 않는다.
       let _extra_flags = r.read_u16()?;
       let octets_to_inline_qos = r.read_u16()?;
       if octets_to_inline_qos < Self::OCTETS_TO_INLINE_QOS {
           return Err(SubmessageError::OctetsToInlineQos(octets_to_inline_qos));
       }
       let reader_id = r.read()?;
       let writer_id = r.read()?;
       let writer_sn = r.read()?;
       // RTPS 2.5 Sec. 9.4.5.4.3: 뒤 버전이 고정 필드를 더해도 읽을 수 있도록, inlineQos의
       // 위치는 늘 octetsToInlineQos로 찾는다.
       r.read_bytes(usize::from(
           octets_to_inline_qos - Self::OCTETS_TO_INLINE_QOS,
       ))?;
       let mut rest = r.read_bytes(r.remaining())?;
       let inline_qos = if flags & Self::FLAG_INLINE_QOS != 0 {
           let (list, consumed) =
               ParameterList::decode(rest, endianness).map_err(SubmessageError::InlineQos)?;
           rest = &rest[consumed..];
           Some(list)
       } else {
           None
       };
       let payload = if has_data {
           Some(SerializedPayload::Data(rest))
       } else if has_key {
           Some(SerializedPayload::Key(rest))
       } else {
           None
       };
       // (뒤는 Data { .. }를 만들어 돌려준다)
   ```
   페이로드는 inline QoS 뒤부터 서브메시지 끝까지다. 길이가 따로 없다. 쓸 때는 extraFlags 0, octetsToInlineQos 16을 쓰고, 플래그는 `inline_qos`와 `payload`가 무엇인지에서 정한다. 페이로드의 길이가 4의 배수가 아니면 쓰지 않고 오류를 낸다 (4.3절). `Data::is_valid()`는 writerSN >= 1을 본다.

   | `SubmessageError`의 변이 | 뜻 |
   |---|---|
   | `Element(CdrError)` | 내용의 필드를 읽지 못했다. 내용이 고정 필드보다 짧거나 numBits가 256을 넘는다 |
   | `DataAndKeyFlags` | DATA에 D와 K 플래그가 함께 있다 |
   | `OctetsToInlineQos(n)` | DATA의 octetsToInlineQos가 16보다 작다 |
   | `InlineQos(ParameterListError)` | DATA의 inline QoS를 나눌 수 없다 |
   | `UnalignedPayload { len }` | 쓸 때: 페이로드가 4의 배수가 아니다 |

   확인: 프레임 50의 DATA는 readerId가 `UNKNOWN`, writerId `00 00 02 02`, writerSN 12이고 inline QoS가 없으며 페이로드가 위치 0x38부터 32바이트다. 프레임 32의 DATA는 readerId `00 00 02 07`, writerId `00 00 01 02`, writerSN 2이고 inline QoS에 id 0x0070 (16바이트)이 있으며 페이로드가 위치 0x60부터 32바이트다 (`frames_50_and_32_carry_the_same_kind_of_sample`). 이제 세 프레임에서 `Unknown`으로 남는 것은 프레임 32의 0x80 하나다.

   | 단위 테스트 | 확인하는 것 |
   |---|---|
   | `data_with_payload_only`, `data_with_inline_qos_and_key`, `data_without_payload_has_neither_d_nor_k` | 플래그 0x05, 0x0b, 0x02와 내용의 길이 |
   | `data_inline_qos_is_found_through_octets_to_inline_qos` | octetsToInlineQos가 20인 DATA에서 모르는 4바이트를 건너뛴다 |
   | `data_errors`, `data_validity_needs_a_positive_sequence_number` | D와 K 동시, octetsToInlineQos 12, 잘린 내용. writerSN 0은 `is_valid()`가 거짓 |
   | `data_payload_that_is_not_a_multiple_of_four_is_read_but_not_written` | 5바이트 페이로드는 읽히지만 쓸 때 `UnalignedPayload` |
7. `receiver.rs`에 3.5절의 상태를 쓰고 `lib.rs`에 `pub mod receiver;`를 더한다. `Receiver::new(&header, local_guid_prefix)`가 처음 값을 정하고 `apply`가 서브메시지 하나를 반영한다.

   `code/crates/mdds-rtps/src/receiver.rs`
   ```rust
   pub fn apply(&mut self, submessage: &Submessage<'_>) {
       match submessage {
           // RTPS 2.5 Sec. 8.3.8.11.4
           Submessage::InfoTimestamp(info) => self.timestamp = info.timestamp,
           // RTPS 2.5 Sec. 8.3.8.8.4
           Submessage::InfoDestination(info) => {
               self.dest_guid_prefix = if info.guid_prefix == GuidPrefix::UNKNOWN {
                   self.local_guid_prefix
               } else {
                   info.guid_prefix
               };
           }
           // RTPS 2.5 Sec. 8.3.8.10.4
           Submessage::InfoSource(info) => {
               self.source_guid_prefix = info.guid_prefix;
               self.source_version = info.protocol_version;
               self.source_vendor_id = info.vendor_id;
               self.timestamp = None;
           }
           _ => {}
       }
   }
   ```
   `timestamp: Option<Time>` 하나가 규격의 haveTimestamp와 timestamp를 겸한다. `source_guid(entity_id)`와 `dest_guid(entity_id)`는 지금의 guidPrefix에 entityId를 붙인 `Guid`를 돌려준다. `Receiver`는 서브메시지를 걸러 내지 않는다. `is_for_local_participant()`로 목적지가 자기인지 알려 주기만 하고, 버릴지는 서브메시지를 엔드포인트로 넘기는 코드 (chapter8)가 정한다.

   확인: 3.5절에서 손으로 조합한 GUID가 그대로 나온다 (`receiver_gives_each_entity_id_its_guid_prefix`). 프레임 44를 `FASTDDS_A`가 받았다고 하면 ACKNACK의 reader는 `source_guid(reader_id)` = `011004b15a0262c5e77c016f:000004c7`, writer는 `dest_guid(writer_id)` = `010fa7852b01332b00000000:000004c2`다. 프레임 32는 받는 참가자를 `CYCLONE_B`로 주든 다른 값으로 주든 DATA에 이른 시점의 `dest_guid_prefix`가 `CYCLONE_B`이고, `is_for_local_participant()`만 다르다. 그 시점의 `timestamp`는 1793200778초, 683235218나노초다 (Wireshark의 `15:19:38.683235218 UTC`). 프레임 50은 INFO_DST가 없으므로 누가 받든 `is_for_local_participant()`가 참이다.

   | 단위 테스트 | 확인하는 것 |
   |---|---|
   | `initial_state_comes_from_the_header_and_the_local_participant` | 처음 값 |
   | `info_dst_changes_the_destination_and_unknown_restores_it` | INFO_DST와 GUIDPREFIX_UNKNOWN |
   | `info_ts_sets_and_clears_the_timestamp`, `info_src_replaces_the_source_and_drops_the_timestamp` | INFO_TS의 두 경우. INFO_SRC는 시각을 지운다 |
   | `guids_combine_the_current_prefixes_with_entity_ids` | `source_guid`와 `dest_guid` |
8. `lib.rs`의 `pub use`를 정리한다. Lab 7-3과 Lab 7-4의 코드가 crate 루트의 이름 (`mdds_rtps::Message`, `mdds_rtps::Receiver` 등)을 쓰므로, 이 chapter에서 만든 공개 타입을 모두 내보낸다 (완성본의 [`lib.rs`](code/crates/mdds-rtps/src/lib.rs)).

#### 4.2.4 기대 결과

`my-code/`에서 다음이 통과한다. 완성본은 `mdds-rtps`의 단위 테스트가 83개 (`qos` 28, `types` 12, `parameter` 9, `submessage` 17, `message` 12, `receiver` 5), 프레임 테스트가 6개다. 테스트 수가 같을 필요는 없다. 프레임 테스트 여섯이 통과하고 표의 항목이 있으면 된다.
```bash
cargo fmt --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test -p mdds-rtps --lib
cargo test -p mdds-rtps --test frames
```

#### 4.2.5 확인 질문

- `SequenceNumber`를 `r.read_i64()` 하나로 읽으면 프레임 50의 HEARTBEAT 테스트는 firstSN을 얼마로 읽고 실패하는가?
- 반복자가 `InvalidSubmessage`를 낸 뒤 다음 서브메시지의 헤더를 찾아 계속 읽게 만들면 3.7절의 어느 규칙을 어기는가?
- 프레임 32를 `Receiver::new(&header, somebody_else)`로 읽으면 DATA에서 `is_for_local_participant()`가 거짓이다. 프레임 50은 왜 누가 받아도 참인가?

#### 4.2.6 실패하면

- 2단계의 프레임 테스트에서 서브메시지의 수나 길이가 다르다: 다음 위치를 "지금 위치 + 4 + 길이"로 계산했는지, 길이를 E 플래그의 엔디안으로 읽었는지 본다.
- 비트맵 테스트가 `00 00 00 01`이나 `01 00 00 00`으로 실패한다: 비트 번호를 최하위 비트부터 셌다. 식은 `1 << (31 - d % 32)`다.
- DATA의 페이로드 앞에 4바이트가 더 붙는다: inline QoS의 sentinel을 읽은 바이트 수에 넣지 않았다.
- 길이 0 테스트에서 INFO_TS 뒤가 읽히지 않는다: PAD와 INFO_TS의 예외를 빠뜨렸다.
- 뒤 단계에서 2단계의 프레임 테스트가 실패하기 시작한다: 방금 더한 서브메시지의 `flags()`나 `encode`가 읽은 것과 다르게 쓴다.

### 4.3 설계 메모

**읽기와 유효성을 나눈 이유.** 규격을 글자대로 옮기면 `decode`가 3.7절 표의 값 조건까지 검사하고 무효이면 나머지를 버려야 한다. 이 책의 코드는 그 판단을 메시지 층 밖으로 뺐다. Lab 7-3에서 보듯 Fast DDS는 bitmapBase가 0인 ACKNACK을 보내고, 이것은 규격의 조건 (bitmapBase >= 1)으로는 무효다. 이런 메시지를 어떻게 다룰지는 reliable 프로토콜의 동작을 정하는 chapter10에서 벤더의 소스를 보고 정할 일이다. 메시지 층이 먼저 버리면 그 선택지가 없어진다. 비용은 엔드포인트 코드가 `is_valid()`를 직접 불러야 한다는 것이다.

**쓸 때 바이트를 더하지 않는 이유.** 서브메시지를 4바이트 경계에 맞추려고 `encode_body`에서 내용을 4의 배수까지 0으로 채우고 싶어진다. 그렇게 하면 길이 26인 PAD를 읽고 다시 쓸 때 길이가 28이 되어, 읽은 값과 다시 읽은 값이 달라진다. 4의 배수가 아닌 페이로드에서도 같은 일이 생긴다 (채운 0이 다음 읽기에서 페이로드의 일부가 된다). 그래서 구조체에 있는 것만 쓰고, 경계를 어기는 페이로드는 쓰는 쪽에 오류로 알린다. 이 결함은 눈으로 찾기 어렵고 Lab 7-4의 fuzz가 찾는 종류다. 저자의 처음 구현에 이 결함이 있었고 fuzz가 30초 만에 찾았다.

**플래그를 뜻으로 가진 비용.** 쓰지 않는 플래그 비트를 1로 보낸 메시지는 읽었다가 다시 쓰면 그 비트가 0이 된다. 규격이 받는 쪽에 "무시하라"고 한 비트이므로 뜻은 같지만 바이트는 다르다. HEARTBEAT의 G 플래그처럼 이 chapter가 해석하지 않는 플래그와 그 뒤의 필드도 다시 쓸 때 사라진다. 캡처의 두 벤더는 이런 비트를 쓰지 않는다 (Lab 7-3).

**정하지 않은 것.** INFO_REPLY를 받으면 `Unknown`으로 읽고 건너뛰므로, 그 서브메시지가 알리는 "답을 보낼 주소"를 쓰지 못한다. 캡처의 두 벤더는 INFO_REPLY를 보내지 않는다. mdds가 메시지를 보낼 때 헤더에 쓸 vendorId도 이 chapter에서는 정하지 않는다. 이 chapter의 테스트는 Cyclone의 `01 10`을 재료로 쓸 뿐이고, 값은 처음으로 메시지를 보내는 chapter8에서 정한다.

## 5. 벤더와 맞춰 보기

### 5.1 Lab 7-3: 캡처의 메시지를 읽고 다시 쓰기

#### 5.1.1 목표

[cyclone-fastdds 캡처](../../captures/cyclone-fastdds/README.md) 10개의 RTPS 메시지 전부를 `Message::decode`로 읽고 `encode`로 다시 써서 원래 바이트와 같은지 본다. 같다면 두 벤더가 실제로 보낸 모든 메시지에 대해 읽는 코드와 쓰는 코드가 서로의 역이다. 이어서 chapter6의 코드와 이어 붙여, 캡처의 DATA에서 샘플을 꺼낸다.

#### 5.1.2 준비

테스트가 pcap 파일을 직접 읽는다. pcap을 읽는 코드는 이 chapter의 주제가 아니므로 완성본에서 복사한다. 프로젝트 디렉터리에서 실행한다.
```bash
mkdir -p my-code/crates/mdds-rtps/tests && cp -R book/07-rtps-messages/code/crates/mdds-rtps/tests/common my-code/crates/mdds-rtps/tests/
```
[`tests/common/mod.rs`](code/crates/mdds-rtps/tests/common/mod.rs)는 의존 crate 없이 약 200줄이다. 하는 일은 다음과 같다.
- `read_capture(name)`: `captures/cyclone-fastdds/<name>.pcap`을 찾아 UDP 데이터그램의 목록을 돌려준다. 프레임마다 이더넷 헤더 14바이트, IP 헤더, UDP 헤더 8바이트를 벗긴다. 캡처 디렉터리는 crate에서 위로 올라가며 찾으므로 `my-code/`에서도 저장소의 캡처를 읽는다.
- 프레임 번호는 Wireshark와 같게 1부터 센다. `frame(&datagrams, 50)`으로 꺼낸다.
- IP 단편화를 다시 조립한다. large-sample은 2198 프레임 가운데 2100개가 IP 조각이다. 조립한 데이터그램은 Wireshark처럼 마지막 조각의 번호를 가진다.
- chapter6의 테스트에서 쓴 `ShapeType`의 손 구현이 함께 들어 있다.

#### 5.1.3 절차

`my-code/crates/mdds-rtps/tests/captures.rs`를 만들어 테스트를 쓴다. 파일 맨 위에 `mod common;`을 두고 `use common::{Datagram, ShapeType, frame, read_capture};`로 도우미를 가져온다. 완성본은 [`code/crates/mdds-rtps/tests/captures.rs`](code/crates/mdds-rtps/tests/captures.rs)다.

1. 캡처 이름과 RTPS 메시지 수의 표를 둔다. 수는 `tshark -r <캡처> -Y rtps | wc -l`로 센 것이고 합계가 2028이다. UDP 페이로드가 `RTPS`로 시작하는 데이터그램을 고르고, 수가 맞는지부터 확인한다.

   `code/crates/mdds-rtps/tests/captures.rs`
   ```rust
   const CAPTURES: [(&str, usize); 10] = [
       ("best-effort-cyclone-pub", 157),
       ("best-effort-fastdds-pub", 150),
       ("dispose-on-exit", 276),
       ("large-sample", 310),
       ("lease-expiry", 286),
       ("partition-mismatch", 59),
       ("qos-mismatch", 59),
       ("reliable-cyclone-pub", 256),
       ("reliable-fastdds-pub", 205),
       ("xcdr2", 270),
   ];
   ```
2. 메시지마다 읽고, 다시 쓰고, 견준다.
   ```rust
   let message = Message::decode(&datagram.payload)
       .unwrap_or_else(|e| panic!("{name} 프레임 {}: {e}", datagram.frame));
   let encoded = message
       .encode()
       .unwrap_or_else(|e| panic!("{name} 프레임 {}: {e}", datagram.frame));
   assert_eq!(
       encoded, datagram.payload,
       "{name} 프레임 {}: 다시 쓴 바이트가 다르다",
       datagram.frame
   );
   ```
   실패하면 메시지에 캡처 이름과 프레임 번호가 나온다. 그 프레임을 Wireshark로 열어 어느 서브메시지에서 달라지는지 본다.
3. 캡처에 어떤 서브메시지가 있는지 센다. 벤더 (헤더의 vendorId), 서브메시지 id, 플래그별로 수를 세어 출력하는 테스트를 `#[ignore]`로 두고 다음으로 실행한다.
   ```bash
   cargo test -p mdds-rtps --test captures census -- --ignored --nocapture
   ```
   ```
   vendor 010f id 0x06 flags 0x01: 27
   vendor 010f id 0x06 flags 0x03: 456
   vendor 010f id 0x07 flags 0x01: 93
   vendor 010f id 0x09 flags 0x01: 508
   vendor 010f id 0x0e flags 0x01: 737
   vendor 010f id 0x15 flags 0x03: 22
   vendor 010f id 0x15 flags 0x05: 288
   vendor 010f id 0x15 flags 0x07: 198
   vendor 010f id 0x80 flags 0x01: 1035
   vendor 0110 id 0x06 flags 0x01: 62
   vendor 0110 id 0x06 flags 0x03: 85
   vendor 0110 id 0x07 flags 0x01: 477
   vendor 0110 id 0x09 flags 0x01: 656
   vendor 0110 id 0x0e flags 0x01: 258
   vendor 0110 id 0x13 flags 0x01: 196
   vendor 0110 id 0x15 flags 0x05: 606
   vendor 0110 id 0x15 flags 0x0b: 22
   vendor 0110 id 0x16 flags 0x01: 224
   ```
   이 표에서 읽을 것은 5.1.4에 적었다.
4. chapter6과 잇는다. reliable-cyclone-pub의 프레임 50에서 DATA를 꺼내 페이로드를 `mdds_cdr::from_payload`로 읽는다. Lab 6-3에서 hex 리터럴로 옮겨 적었던 바이트를 이번에는 캡처 파일에서 직접 얻는다.
   ```rust
   let capture = read_capture("reliable-cyclone-pub");
   let message = Message::decode(&frame(&capture, 50).payload).unwrap();
   let data = first_data(&message);
   assert_eq!(data.writer_id, EntityId([0x00, 0x00, 0x02, 0x02]));
   assert_eq!(data.writer_sn, SequenceNumber(12));
   let Some(SerializedPayload::Data(payload)) = data.payload else {
       panic!("D 플래그가 있어야 한다");
   };
   assert_eq!(from_payload::<ShapeType>(payload), Ok(blue(161, 156)));
   ```
   `first_data`는 메시지의 첫 DATA를 돌려주고 `blue(x, y)`는 색이 `BLUE`이고 크기가 20인 `ShapeType`을 만드는 테스트 도우미다. 둘 다 이 파일에 쓴다.
5. 나머지 테스트를 쓴다.

   | 테스트 | 확인하는 것 |
   |---|---|
   | `every_message_in_every_capture_decodes_and_encodes_to_the_same_bytes` | 메시지 2028개가 읽히고 다시 쓴 바이트가 같다 |
   | `user_data_from_cyclone_deserializes_to_the_sample_in_the_subscriber_log` | 프레임 50: INFO_TS, DATA, HEARTBEAT. 샘플이 `BLUE 161 156 20` |
   | `user_data_from_fastdds_carries_info_dst_and_a_key_hash` | 프레임 32: INFO_DST, INFO_TS, DATA, 0x80. inlineQos에 id 0x0070 하나. 샘플이 `BLUE 194 66 20` |
   | `dispose_carries_a_key_and_status_info_in_inline_qos` | dispose-on-exit 268: K 플래그, inlineQos의 0x0071이 `00 00 00 01`, 끝 패딩 3 |
   | `spdp_payload_is_a_parameter_list_with_vendor_specific_ids` | reliable-cyclone-pub 1: 페이로드가 ParameterList. 벤더 전용 id 0x8000, 0x8007. id 0x0031 둘 가운데 뒤의 것이 UDPv4 172.28.0.11:7411 |
   | `only_fastdds_acknacks_with_base_zero_fail_the_validity_rules` | `is_valid()`가 거짓인 것은 Fast DDS의 ACKNACK 11개 (`0/0`)뿐 |
   | `submessages_this_crate_does_not_interpret_are_kept_as_unknown` | `Unknown`은 Fast DDS의 0x80 1035개, Cyclone의 0x13 196개와 0x16 224개 |
   | `truncated_and_corrupted_messages_never_panic` | reliable-cyclone-pub의 메시지를 모든 길이로 자르고 바이트를 하나씩 뒤집어도 패닉하지 않는다 |

#### 5.1.4 기대 결과

```bash
cargo test -p mdds-rtps --test captures
```
```
test result: ok. 8 passed; 0 failed; 1 ignored; 0 measured; 0 filtered out
```
(무시된 하나는 3단계의 `census`다. 완성본에는 Lab 7-4에서 쓰는 `write_fuzz_corpus`가 하나 더 있어 `2 ignored`로 나온다.)

- 메시지 2028개가 모두 같은 바이트로 다시 써진다. 두 벤더는 길이 필드에 늘 실제 길이를 쓰고, 쓰지 않는 플래그 비트를 0으로 두며, sentinel의 길이를 0으로 쓴다는 뜻이기도 하다. 하나라도 달랐다면 이 테스트가 실패했을 것이다.
- 3단계의 표에서: 모든 서브메시지가 리틀 엔디안이다 (플래그의 최하위 비트가 1). GAP (0x08), INFO_SRC (0x0c), PAD (0x01)는 캡처에 없다. 이 셋의 코드는 규격으로만 확인한 것이다. 0x13 (HEARTBEAT_FRAG)과 0x16 (DATA_FRAG)은 large-sample에만 나오고, 이 chapter에서는 `Unknown`으로 읽는다.
- DATA의 플래그에서: Fast DDS는 사용자 DATA마다 inlineQos를 붙인다 (0x07, 198개). Cyclone의 사용자 DATA에는 inlineQos가 없다 (0x05). Cyclone이 key와 inlineQos를 함께 싣는 22개 (0x0b)는 dispose 하나 (dispose-on-exit의 268)와, 종료할 때 디스커버리 writer가 보내는 `DATA(p[UD])`, `DATA(w[UD])`다. 같은 종료 메시지를 Fast DDS는 페이로드 없이 inlineQos만으로 보낸다 (0x03, 22개). D와 K 플래그가 둘 다 없는 DATA의 실제 예다.
- 유효성 조건을 글자대로 적용했을 때 무효가 되는 것은 Fast DDS의 ACKNACK 11개다. 모두 bitmapBase 0, numBits 0 (`0/0`)이다. 캡처 README가 "bitmapBase 0은 유효한 값인가?"라고 물은 그 메시지다. 규격의 조건으로는 무효이지만, 캡처에서 이 메시지 뒤에도 두 벤더의 통신은 정상으로 이어진다. 메시지 층이 이것을 버리지 않기로 한 근거다 (4.3절).

#### 5.1.5 확인 질문

- 재인코딩 테스트는 통과하는데 `census`에 `id 0x08`이 없다. GAP을 읽고 쓰는 코드가 맞다는 근거는 무엇이고, 무엇이 아직 확인되지 않았는가?
- `Unknown`으로 읽힌 서브메시지가 1455개 (1035 + 196 + 224)다. 이 서브메시지가 든 메시지도 재인코딩 테스트를 통과하는 이유는 무엇인가?

#### 5.1.6 실패하면

- `captures/cyclone-fastdds/...pcap을 찾을 수 없다`: `my-code/`가 프로젝트 디렉터리 바로 아래에 있는지 확인한다.
- 특정 프레임에서 다시 쓴 바이트가 다르다: 길이가 4 다르면 sentinel을, 플래그 바이트가 다르면 `flags()`를 본다.

#### 5.1.7 이 chapter에서 답하지 않는 것

- bitmapBase 0인 ACKNACK을 writer가 어떻게 다뤄야 하는가 -> chapter10
- SPDP 페이로드의 파라미터들의 뜻과 kind 0x13인 로케이터 -> chapter9
- DATA_FRAG와 HEARTBEAT_FRAG의 배치 -> chapter15

### 5.2 Lab 7-4: fuzz

#### 5.2.1 목표

네트워크에서 온 바이트는 믿을 수 없다. 손상됐을 수도, 다른 프로토콜의 것일 수도, 누군가 일부러 만든 것일 수도 있다. 읽는 코드는 어떤 입력에도 패닉하거나 멈추지 않고 오류를 돌려줘야 한다. 무작위로 변형한 입력을 계속 넣어 이것을 확인한다.

#### 5.2.2 준비

fuzz 도구는 [cargo-fuzz](https://rust-fuzz.github.io/book/cargo-fuzz.html)를 쓴다. 컴파일러의 sanitizer 기능을 쓰므로 nightly 툴체인이 필요하다. 이 책의 나머지는 stable만 쓴다.
```bash
rustup toolchain install nightly
cargo install cargo-fuzz
```
fuzz 대상은 완성본에서 복사한다. 프로젝트 디렉터리에서 실행한다.
```bash
cp -R book/07-rtps-messages/code/crates/mdds-rtps/fuzz my-code/crates/mdds-rtps/
```
시작 입력을 만드는 테스트도 완성본에서 가져온다. 완성본 [`tests/captures.rs`](code/crates/mdds-rtps/tests/captures.rs)의 `write_fuzz_corpus` 함수를 자기 `tests/captures.rs`에 복사한다. 캡처의 메시지 가운데 2KB 이하인 것을 `fuzz/corpus/message/`에, 디스커버리 DATA의 페이로드에서 캡슐화 헤더 4바이트를 뗀 ParameterList를 `fuzz/corpus/parameter_list/`에 파일로 쓰는 `#[ignore]` 테스트다. 이 함수는 Lab 7-3의 1단계에서 쓴 캡처 표 (`CAPTURES`)와 RTPS 메시지를 고르는 도우미 (`rtps_messages`)를 부른다. 자기 코드의 이름이 다르면 맞춘다.

[`fuzz/`](code/crates/mdds-rtps/fuzz/)는 워크스페이스에 속하지 않는 별도 패키지다 (stable로 하는 `cargo test --workspace`에 걸리지 않게 한다). 대상은 둘이다.
- `message`: 입력을 `Message::parse`로 읽어 `Receiver`에 반영한다. `Message::decode`가 성공하면 다시 쓰고, 그것을 또 읽은 값이 처음 읽은 값과 같은지 본다.
- `parameter_list`: 입력을 두 엔디안의 `ParameterList::decode`로 읽고, 성공하면 다시 쓴 바이트가 sentinel의 길이 필드를 빼고 입력과 같은지 본다.

복사한 두 대상은 4.1절 표의 이름을 crate 루트에서 부른다: `mdds_rtps::{GuidPrefix, Message, Receiver, ParameterList}`, `Message::parse` / `decode` / `encode`, `Receiver::new` / `apply`, `ParameterList::decode` / `encode` / `from_payload`. `Message`에는 `PartialEq`와 `Debug`가 있어야 한다. 자기 코드의 이름이나 시그니처가 다르면 `fuzz_targets/`의 두 파일을 자기 코드에 맞게 고친다.

`message` 대상이 견주는 것이 "원래 바이트"가 아니라 "읽은 값"이라는 점을 본다. 임의의 입력은 쓰지 않는 플래그나 내용 뒤의 남는 바이트를 가질 수 있고, 그런 것은 다시 쓸 때 정리되기 때문이다 (4.3절).

#### 5.2.3 절차

1. 시작 입력을 캡처에서 만든다. `my-code/`에서 실행한다. `fuzz/corpus/` 아래에 2KB 이하의 메시지 1804개와 디스커버리 페이로드의 ParameterList 415개가 파일로 생긴다. fuzz 도구는 이 입력을 조금씩 바꿔 가며 새 실행 경로를 찾는다. 아무것도 없이 시작하면 `RTPS` 네 글자를 맞히는 데부터 시간이 든다.
   ```bash
   cargo test -p mdds-rtps --test captures write_fuzz_corpus -- --ignored
   ```
   출력에 `test write_fuzz_corpus ... ok`가 있어야 한다. `running 0 tests`가 나오면 테스트를 복사하지 않았거나 이름이 다른 것이고, 그대로 진행하면 fuzz가 빈 입력에서 시작한다.
2. `my-code/crates/mdds-rtps`로 옮겨 각 대상을 60초씩 실행한다.
   ```bash
   cd crates/mdds-rtps
   cargo +nightly fuzz run message -- -max_total_time=60
   cargo +nightly fuzz run parameter_list -- -max_total_time=60
   ```

#### 5.2.4 기대 결과

끝에 다음과 같은 줄이 나오고 종료 코드가 0이다. 실행 횟수는 기계마다 다르다 (아래는 Apple M2 Pro에서 `message` 대상).
```
Done 3968503 runs in 61 second(s)
```
결함을 찾으면 fuzz 도구가 패닉 메시지와 함께 멈추고 그 입력을 `fuzz/artifacts/<대상>/crash-...` 파일로 남긴다. 그 파일을 인자로 주면 같은 입력을 다시 실행한다.
```bash
cargo +nightly fuzz run message fuzz/artifacts/message/crash-<해시>
```
4.3절의 PAD 결함은 이렇게 찾았다. 고친 뒤에는 그 입력을 단위 테스트 (`pad_keeps_only_its_length`)로 옮겨 stable 검사에서도 지키게 했다. fuzz가 찾은 입력을 보통 테스트로 옮기는 것이 fuzz 결과를 남기는 방법이다.

60초는 도구가 동작하는지 보는 길이다. 이 책의 코드는 두 대상을 각각 1시간 실행해 새 결함을 찾지 못했다. 시간을 늘린다고 결함이 없다는 증명이 되지는 않는다. fuzz가 보여 주는 것은 "이만큼 넣어 보았는데 찾지 못했다"까지다.

#### 5.2.5 실패하면

- `error: the option Z is only accepted on the nightly compiler`: `+nightly`를 빠뜨렸다.
- 프로젝트의 `rust-toolchain.toml`이 stable을 고정하고 있어도 `cargo +nightly`가 그 실행에만 nightly를 쓴다. 파일을 고칠 필요는 없다.
- 실행이 정한 시간보다 훨씬 오래 걸리고 `fuzz/artifacts/<대상>/slow-unit-...` 파일이 생겼다: 실행 도중 컴퓨터가 잠들었을 수 있다. fuzz 도구는 입력 하나를 처리하는 데 걸린 시간을 벽시계로 재므로, 잠든 시간을 느린 입력으로 기록한다. 그 파일을 인자로 주어 다시 실행했을 때 `Executed ... in 0 ms`로 끝나면 입력의 문제가 아니다. macOS에서는 명령 앞에 `caffeinate -i`를 붙이면 실행하는 동안 잠들지 않는다.

## 6. 두 벤더는 어떻게 하는가

두 벤더가 받은 메시지를 읽는 코드는 각각 파일 하나에 모여 있다. Cyclone DDS는 `src/core/ddsi/src/ddsi_receive.c`의 `handle_rtps_message` (헤더)와 `handle_submsg_sequence` (서브메시지 반복)이고, 서브메시지마다 `validate_*` 함수가 내용을 검사한 뒤 `handle_*` 함수가 처리한다. ParameterList는 `ddsi_plist.c`가 읽는다. Fast DDS는 `src/cpp/rtps/messages/MessageReceiver.cpp`의 `processCDRMsg`가 `checkRTPSHeader`, `readSubmessageHeader`를 부른 뒤 종류별 `proc_Submsg_*`로 넘기고, ParameterList는 `src/cpp/fastdds/core/policy/ParameterList.hpp`의 `readParameterListfromCDRMsg`가 읽는다.

아래 표는 이 책의 캡처를 만든 버전 (Cyclone DDS 커밋 `f2aaccb4`, Fast DDS v3.6.1)의 소스를 읽어 정리한 것이다. 실행해서 확인한 것이 아니라 코드의 경로를 따라간 것이다. mdds 열은 이 chapter의 코드다.

| 상황 | Cyclone DDS | Fast DDS | mdds |
|---|---|---|---|
| 헤더의 버전 | major가 2가 아니거나 minor가 1보다 작으면 버린다 | major가 2가 아니면 버린다 | major가 2가 아니면 오류 |
| 모르는 submessageId | 길이만큼 건너뛴다. vendorId는 보지 않는다 | 길이만큼 건너뛴다. vendorId는 보지 않는다 | `Unknown`으로 읽는다 |
| 길이가 4의 배수가 아닌 서브메시지 (마지막이 아닐 때) | 메시지의 나머지를 버린다 | 다음 위치를 4의 배수로 올려서 계속 읽는다 | 길이 그대로 계속 읽는다 |
| 아는 종류인데 내용이 무효 | 나머지를 버린다. entityId의 종류가 규격 밖일 때는 그 서브메시지만 건너뛴다 | 처리 함수가 실패하면 나머지를 버린다 | 읽을 수 없으면 나머지를 버린다. 값 조건은 `is_valid()`로 따로 |
| INFO_DST가 다른 참가자를 가리킴 | 뒤따르는 엔티티 서브메시지를 건너뛰고 메시지는 계속 읽는다 | 같다 | `is_for_local_participant()`가 거짓. 건너뛰는 일은 chapter8 |
| INFO_DST의 guidPrefix가 전부 0 | 처음 값으로 되돌린다 | 무시하고 앞의 값을 그대로 둔다 | 처음 값으로 되돌린다 |
| `octetsToInlineQos` | 그 값으로 inlineQos를 찾는다. 4의 배수가 아니면 무효 | 16보다 크면 남는 만큼 건너뛴다 | 그 값으로 찾는다. 16보다 작으면 오류 |
| 모르는 PID, must-understand 비트 있음 | 그 ParameterList 전체를 버린다 | 비트를 보지 않고 건너뛴다 | 비트를 알려 주기만 한다 (판단은 chapter9, 11, 13) |
| 길이가 4의 배수가 아닌 파라미터 | 그 ParameterList 전체를 버린다 | 다음 위치를 4의 배수로 올려서 계속 읽는다 | 오류 |
| 보낼 때 페이로드가 4의 배수가 아님 | 페이로드를 만드는 단계에서 0으로 채운다 | DATA를 쓸 때 0을 덧붙이고 길이에 포함한다 | 오류 (`to_payload`가 미리 채운다) |

세 가지를 적어 둔다.

**규격의 문장과 구현이 다른 곳이 있다.** Fast DDS는 must-understand 비트 (0x4000)를 보는 코드가 없다. 모르는 PID는 비트와 상관없이 건너뛴다. INFO_DST의 guidPrefix가 전부 0일 때도 규격은 처음 값으로 되돌리라고 하지만 (3.5절) Fast DDS는 아무것도 바꾸지 않는다. Fast DDS는 "무효"의 범위도 규격보다 넓다. 받을 reader가 없는 DATA를 만나면 그 메시지의 뒤쪽 서브메시지를 처리하지 않는다. 반대로 Cyclone은 규격이 무효라고 적지 않은 것 (길이가 4의 배수가 아닌 서브메시지)을 무효로 다룬다. 소스의 주석은 규격 9.4.1의 "32비트 경계" 문장을 근거로 든다. 상호운용 시험이 필요한 이유가 여기 있다. 규격을 따른 구현 둘이 같은 입력을 다르게 다룰 수 있고, 캡처의 정상 메시지만으로는 그 차이가 드러나지 않는다.

**mdds가 더 느슨한 곳과 더 엄격한 곳.** 4의 배수가 아닌 길이의 서브메시지를 mdds는 그대로 읽는다. 대신 쓸 때는 그런 메시지를 만들지 않는다 (페이로드가 4의 배수가 아니면 오류). 받는 것은 넓게, 보내는 것은 좁게 한 선택이다. Cyclone에게 보낼 메시지라면 이 조건을 지켜야 한다는 것을 위 표가 알려 준다.

**헤더의 버전은 구현이 지원하는 규격의 판을 알릴 뿐이다.** Cyclone은 설정의 기본값이 2.5이고, Fast DDS는 보안 기능 없이 빌드하면 2.2를 쓴다 (`include/fastdds/rtps/common/Types.hpp`의 `ProtocolVersion_t`). 이 책의 Fast DDS 이미지가 그렇게 빌드한 것이다. vendorId `01.0f`와 `01.10`은 DDS Foundation의 벤더 ID 목록 (참고 자료)에 각각 eProsima의 "FastRTPS, FastDDS"와 Eclipse Foundation의 "Eclipse Cyclone DDS"로 올라 있다.

## 7. 스스로 확인하기

1. 어떤 구현이 메시지 하나에 DATA는 리틀 엔디안으로, 바로 뒤의 HEARTBEAT는 빅 엔디안으로 써서 보냈다. 규격에 맞는 메시지인가? 받는 쪽은 HEARTBEAT의 길이 필드를 어떻게 읽어야 하는가?

   <details>
   <summary>해설</summary>

   맞는 메시지다. 엔디안은 메시지가 아니라 서브메시지마다 플래그의 최하위 비트로 정한다 (3.2절). 받는 쪽은 HEARTBEAT 헤더의 플래그를 먼저 보고, 길이 2바이트부터 빅 엔디안으로 읽는다. 플래그는 1바이트라 엔디안과 상관없이 읽을 수 있고, 그래서 길이보다 앞에 있다.

   </details>
2. 받은 메시지가 INFO_TS, 종류 0x42인 서브메시지, DATA 순서다. 0x42는 받는 구현이 모르는 종류다. DATA는 처리되는가? 0x42 대신 길이 필드가 8인 HEARTBEAT가 있었다면 어떤가?

   <details>
   <summary>해설</summary>

   모르는 종류는 길이만큼 건너뛰고 계속 읽으므로 DATA는 처리된다. INFO_TS의 시각도 그대로 DATA에 적용된다. 길이 8인 HEARTBEAT는 다르다. 아는 종류인데 내용 (고정 필드 28바이트)을 읽을 수 없으므로 무효이고, 거기서부터 메시지의 나머지가 무효다. DATA는 처리되지 않는다. 그 앞의 INFO_TS는 유효하지만 적용할 서브메시지가 남지 않는다 (3.7절). "모르는 것"과 "아는데 틀린 것"을 다르게 다루는 이유는, 앞의 것은 새 판이나 다른 벤더의 정상적인 확장일 수 있고 뒤의 것은 메시지가 손상됐다는 표시이기 때문이다.

   </details>
3. 리틀 엔디안 ACKNACK의 readerSNState가 `00 00 00 00 05 00 00 00 03 00 00 00 00 00 00 a0`이다. reader는 무엇을 받았고 무엇을 받지 못했다고 알리는가?

   <details>
   <summary>해설</summary>

   bitmapBase는 high 0, low 5로 5다. numBits는 3이다. 워드는 리틀 엔디안으로 0xa0000000이고, 이진수로 최상위부터 `101`이다. 최상위 비트가 bitmapBase이므로 5번과 7번이 집합에 들어 있다. 표기로는 `5/3:101`이다. ACKNACK의 뜻으로 읽으면 4번까지는 모두 받았고, 5번과 7번을 받지 못했으니 다시 보내 달라는 것이다. 6번은 비트가 0이지만 받았다는 뜻은 아니다. 규격은 범위 안에서 집합에 없는 번호를 받았는지 알 수 없는 것으로 정한다 (3.4절).

   </details>
4. 참가자 A와 B가 같은 멀티캐스트 그룹을 듣는다. 어떤 writer가 B의 reader에게만 해당하는 HEARTBEAT를 그 그룹으로 보내려 한다. HEARTBEAT에는 readerId 4바이트뿐인데, A가 자기 reader의 것으로 오해하지 않게 하려면 메시지를 어떻게 구성해야 하는가?

   <details>
   <summary>해설</summary>

   HEARTBEAT 앞에 B의 guidPrefix를 실은 INFO_DST를 둔다. A의 Receiver는 destGuidPrefix의 처음 값이 A 자신이지만, INFO_DST를 읽은 뒤에는 B가 된다. HEARTBEAT의 reader GUID는 destGuidPrefix + readerId이므로 B의 reader를 가리키고, A는 자기 것이 아님을 안다. INFO_DST가 없으면 A와 B가 각자 "받은 참가자 = 자기"로 읽으므로, 같은 readerId를 가진 A의 reader가 있다면 그것도 대상이 된다 (3.5절).

   </details>
5. RTPS 2.6이 나와 DATA의 writerSN 뒤에 4바이트 필드를 하나 더했다고 하자. 2.5만 아는 구현이 이 DATA의 페이로드를 제대로 읽으려면 무엇을 지키고 있어야 하는가?

   <details>
   <summary>해설</summary>

   inlineQos (없으면 페이로드)의 위치를 "고정 필드 16바이트 뒤"라고 가정하지 않고 `octetsToInlineQos`의 값으로 찾아야 한다. 2.6의 DATA는 이 값이 20일 것이고, 2.5 구현은 모르는 4바이트를 건너뛰고 그 뒤를 읽는다 (3.4절). 헤더와 서브메시지 헤더의 구조가 major 버전 안에서 바뀌지 않는다는 약속, 서브메시지마다 있는 길이, 이 필드가 함께 minor 버전 사이의 호환을 만든다.

   </details>
6. 디스커버리 데이터를 읽다가 모르는 파라미터 둘을 만났다. 하나는 id 0x8003, 다른 하나는 id 0x4abc다. 각각 어떻게 해야 하는가?

   <details>
   <summary>해설</summary>

   0x8003은 0x8000 비트가 있으니 벤더 전용이고 0x4000 비트가 없다. 다른 벤더의 확장이므로 길이만큼 건너뛰고 나머지 파라미터를 계속 읽는다. 0x4abc는 0x4000 비트 (must-understand)가 있다. 보낸 쪽이 "이것을 모르면 이 데이터를 제대로 해석할 수 없다"고 표시한 것이므로, 그 파라미터만 건너뛰어서는 안 되고 그 서브메시지 전체를 무시한 뒤 다음 서브메시지로 간다 (3.6절).

   </details>

## 참고 자료

- [RTPS 2.5 규격 (PDF)](https://www.omg.org/spec/DDSI-RTPS/2.5/PDF): 8.3절 (메시지의 구조와 Receiver), 9.4절 (바이트 배치)의 원문. 이 chapter의 표를 원문의 그림과 견주어 볼 때 읽는다.
- [DDS RTPS Vendor and Product IDs](https://www.dds-foundation.org/dds-rtps-vendor-and-product-ids/): 메시지 헤더의 vendorId가 어느 벤더인지 찾을 때 읽는다. RTPS 2.5 Sec. 8.3.3.1.3이 가리키는 목록이다.
- [Cyclone DDS `ddsi_receive.c` (f2aaccb4)](https://github.com/eclipse-cyclonedds/cyclonedds/blob/f2aaccb4873c4bc33d59ee45c8568a4653900f78/src/core/ddsi/src/ddsi_receive.c), [Fast DDS `MessageReceiver.cpp` (v3.6.1)](https://github.com/eProsima/Fast-DDS/blob/v3.6.1/src/cpp/rtps/messages/MessageReceiver.cpp): 6절의 표를 소스에서 직접 확인할 때 읽는다.
- [Wireshark RTPS 필드 목록](https://www.wireshark.org/docs/dfref/r/rtps.html): 서브메시지의 필드를 표시 필터나 tshark의 `-e`로 꺼낼 때 필드 이름을 찾는다.
- [The Rust Fuzz Book: cargo-fuzz](https://rust-fuzz.github.io/book/cargo-fuzz.html): fuzz 대상을 쓰는 법과 충돌 입력을 줄이고 다시 실행하는 법.
