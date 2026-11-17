//! 임의의 바이트를 RTPS 메시지로 읽는다. 어떤 입력에도 패닉하지 않아야 한다.
//!
//! 읽힌 메시지는 다시 쓰고 또 읽어 같은 값인지 본다. 원래 바이트와 같을 필요는 없다
//! (쓰지 않는 플래그, 길이 0 표기, 내용 뒤의 남는 바이트는 다시 쓸 때 정리된다).
#![no_main]

use libfuzzer_sys::fuzz_target;
use mdds_rtps::{GuidPrefix, Message, Receiver};

fuzz_target!(|data: &[u8]| {
    // 받는 쪽의 기본 경로: 오류가 나기 전까지의 서브메시지를 Receiver에 반영한다.
    if let Ok((header, submessages)) = Message::parse(data) {
        let mut receiver = Receiver::new(&header, GuidPrefix([0xaa; 12]));
        for submessage in submessages.flatten() {
            receiver.apply(&submessage);
        }
    }

    if let Ok(message) = Message::decode(data) {
        // 읽은 값은 늘 다시 쓸 수 있어야 한다. 예외는 64KB를 넘는 내용이 마지막이 아닐 때다.
        if let Ok(encoded) = message.encode() {
            assert_eq!(Message::decode(&encoded).as_ref(), Ok(&message));
        }
    }
});
