//! Untrusted FLV container bytes: header framing, tag boundaries, AAC sequence
//! headers, HE-AAC/MP3 extraction, and buffer caps stay bounded and never panic.
#![no_main]

use chilpa_chiltuipa_radio::fuzz_relay_flv_stream;
use libfuzzer_sys::fuzz_target;

fuzz_target!(|data: &[u8]| {
    if data.is_empty() || data.len() > 128 * 1024 {
        return;
    }
    let _ = fuzz_relay_flv_stream(data);
});
