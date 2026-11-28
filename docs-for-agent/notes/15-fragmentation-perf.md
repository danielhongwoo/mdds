# 저자 노트: 단편화 + 성능

상태: 대기

[roadmap](../roadmap.md) | chapter: 15 ([목차](../../book/README.md#목차))

## 읽을 규격
- RTPS 2.5: 8.4.14 (단편화), DATA_FRAG / NACK_FRAG / HEARTBEAT_FRAG 레이아웃

## 확인할 것
- chapter7의 `Submessage`는 DATA_FRAG (0x16), HEARTBEAT_FRAG (0x13), NACK_FRAG (0x12)를 `Unknown`으로 읽는다. 이 chapter가 변이를 더하면 `tests/captures.rs`의 `submessages_this_crate_does_not_interpret_are_kept_as_unknown`이 기대하는 수 (Cyclone 0x13 196개, 0x16 224개)를 고친다. large-sample의 재인코딩 테스트가 그대로 통과해야 한다.
- DATA_FRAG의 마지막 조각은 길이가 4의 배수가 아닐 수 있다. chapter7의 `encode`는 4의 배수가 아닌 DATA 페이로드를 오류로 알리므로 조각에는 다른 규칙이 필요한지 본다 (Cyclone은 마지막이 아닌 서브메시지의 길이가 4의 배수가 아니면 메시지를 버린다. [research/vendor-rtps-messages.md](../research/vendor-rtps-messages.md)).
- `Message::encode`는 서브메시지마다 `Vec`을 하나 할당한다. 성능 측정에서 다시 본다.
- chapter8의 `StatelessWriter::produce_messages`는 `Message::encode`가 실패하면 앞서 만든 메시지를 버리고 highestSentChangeSN만 올린 채 끝난다 ([노트 8](08-best-effort-udp.md#확인할-것)). 메시지 크기 제한으로 encode가 실패할 수 있게 되면 고친다. chapter10의 드라이버 (`send_reliable`)도 encode 실패를 건너뛴다.

## 완료 기준
- 1MB 샘플 상호운용 성공
- `ddsperf`로 지연/처리량을 측정해 기준선을 기록한다.

## 진행 기록
- (날짜, 결정이나 막힌 점 한 줄, 근거 문서 링크. 규칙은 CLAUDE.md "문서 갱신 규칙")
