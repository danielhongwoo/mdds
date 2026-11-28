//! 임의의 바이트를 ParameterList로 읽는다. 어떤 입력에도 패닉하지 않아야 한다.
#![no_main]

use libfuzzer_sys::fuzz_target;
use mdds_cdr::{CdrWriter, Endianness, XcdrVersion};
use mdds_rtps::ParameterList;

fuzz_target!(|data: &[u8]| {
    for endianness in [Endianness::Little, Endianness::Big] {
        if let Ok((list, consumed)) = ParameterList::decode(data, endianness) {
            // sentinel의 길이 필드만 0으로 바뀌고 나머지는 같은 바이트여야 한다.
            let mut w = CdrWriter::new(endianness, XcdrVersion::V1);
            list.encode(&mut w).expect("읽은 목록은 다시 쓸 수 있다");
            let encoded = w.into_bytes();
            assert_eq!(encoded.len(), consumed);
            assert_eq!(encoded[..consumed - 2], data[..consumed - 2]);
        }
    }
    let _ = ParameterList::from_payload(data);
});
