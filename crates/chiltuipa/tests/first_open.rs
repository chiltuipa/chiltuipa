//! A new profile has no library yet. Chilpa makes it in steps, and an opener that looks between two of them is
//! refused ("this library has to be updated first"), and the notice then stays on the bottom line. So the library
//! is opened on the main thread before Chilpa starts any thread of its own that opens it too.

#[test]
fn the_library_is_opened_before_chilpas_threads_start() {
    let main = std::fs::read_to_string(concat!(env!("CARGO_MANIFEST_DIR"), "/src/main.rs")).unwrap();
    let at = |call: &str| main.lines().position(|line| !line.trim_start().starts_with("//") && line.contains(call)).unwrap_or_else(|| panic!("main.rs no longer calls {call}"));
    let opened = at("api.stats()");
    for starts in ["api.start_plugins()", "api.start_scrobbling()", "api.start_servers()"] {
        assert!(opened < at(starts), "api.stats() opens the library and has to come before {starts}");
    }
}
