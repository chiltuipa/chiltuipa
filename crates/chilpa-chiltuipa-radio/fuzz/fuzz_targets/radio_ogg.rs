//! Untrusted Ogg stream bytes (Vorbis, Opus, FLAC chains): whatever a remote
//! station sends, page parsing, CRC verification, VorbisComment extraction,
//! decoding, FLAC framing, and ICY re-insertion stay bounded and never panic.
#![no_main]

use chilpa_chiltuipa_radio::fuzz_relay_ogg_stream;
use libfuzzer_sys::fuzz_target;

fuzz_target!(|data: &[u8]| {
    if data.is_empty() || data.len() > 128 * 1024 {
        return;
    }
    let _ = fuzz_relay_ogg_stream(data);
});
