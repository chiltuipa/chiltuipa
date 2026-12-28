//! Any bytes as a run of operations: the model keeps its promises and every mirror, started
//! from a snapshot taken at some point, ends equal to the player's state.
#![no_main]

use libfuzzer_sys::fuzz_target;

fuzz_target!(|data: &[u8]| {
    if let Err(e) = chilpa_chiltuipa_remote::script::run_ops(data) {
        panic!("{e}");
    }
});
