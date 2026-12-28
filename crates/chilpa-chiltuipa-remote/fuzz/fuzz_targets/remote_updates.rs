//! Any bytes as updates into a mirror: never a panic, an error always leaves it needing a snapshot.
#![no_main]

use libfuzzer_sys::fuzz_target;

fuzz_target!(|data: &[u8]| {
    if let Err(e) = chilpa_chiltuipa_remote::script::run_updates(data) {
        panic!("{e}");
    }
});
