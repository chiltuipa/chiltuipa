//! The JSON of one frame: a message or an error. What decodes encodes again, to the same message.
#![no_main]

use chilpa_chiltuipa_remote::{decode_message, encode_message};
use libfuzzer_sys::fuzz_target;

fuzz_target!(|data: &[u8]| {
    if let Ok(m) = decode_message(data) {
        let bytes = encode_message(&m).expect("a decoded message encodes");
        assert_eq!(decode_message(&bytes).expect("and decodes again"), m);
    }
});
