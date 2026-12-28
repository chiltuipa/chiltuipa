//! Untrusted radio stream bytes (direct HTTP ADTS + ICY or HLS demuxed
//! audio): whatever a remote station sends, detection, SBR/PS decoding, FLAC
//! framing, and ICY re-insertion stay bounded and never panic.
#![no_main]

use chilpa_chiltuipa_radio::fuzz_relay_audio_stream;
use libfuzzer_sys::fuzz_target;

fuzz_target!(|data: &[u8]| {
    if data.is_empty() || data.len() > 64 * 1024 {
        return;
    }
    let metaint = match data[0] {
        0..=127 => None,
        128..=191 => Some(usize::from(data[0]) * 8),
        _ => Some(usize::from(data[0]) * 16),
    };
    let _ = fuzz_relay_audio_stream(&data[1..], metaint);
});
