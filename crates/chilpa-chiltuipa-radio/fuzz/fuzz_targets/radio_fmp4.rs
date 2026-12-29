//! Untrusted HLS fragmented MP4 init and media segments (`moov`/`mp4a`/`fLaC`/
//! `moof`/`mdat`): whatever a remote station sends, box parsing, encryption
//! refusal, offset validation, and frame extraction stay bounded and never panic.
#![no_main]

use chilpa_chiltuipa_radio::fuzz_relay_fmp4_segment;
use libfuzzer_sys::fuzz_target;

fuzz_target!(|data: &[u8]| {
    if data.is_empty() || data.len() > 128 * 1024 {
        return;
    }
    let _ = fuzz_relay_fmp4_segment(data);
});
