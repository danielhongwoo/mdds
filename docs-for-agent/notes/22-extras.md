# 저자 노트: 기타 (선택)

상태: 대기

[roadmap](../roadmap.md) | chapter: 22 ([목차](../../book/README.md#목차))

## 후보
- ContentFilteredTopic / QueryCondition (DDS 1.4 Annex B SQL 서브셋)
- DDS-XML QoS 프로파일
- DDS-RPC
- 공유 메모리 전송
- RTPS 2.5에서 더해진 HeaderExtension (RTPS_HE: 메시지 길이, 송신 시각, 체크섬)과 HEARTBEAT / GAP의 그룹 정보 (G, F 플래그). chapter7의 `Submessage`는 RTPS_HE를 `Unknown`으로 읽고 그룹 정보 필드는 건너뛴다 ([노트 7](07-rtps-messages.md#범위)). 두 벤더의 캡처에는 나오지 않는다.

규모를 키우는 디스커버리 (중앙 서버, 정적 디스커버리)는 chapter19 ([19-discovery-extensions](19-discovery-extensions.md))로 옮겼다.

## 진행 기록
- (날짜, 결정이나 막힌 점 한 줄, 근거 문서 링크. 규칙은 CLAUDE.md "문서 갱신 규칙")
- 2026-10-30: chapter19 -> 22로 번호를 바꿈 (벤더 확장 chapter19-21이 앞에 들어옴)
