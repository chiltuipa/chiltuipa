//! A new profile has no library yet. Chilpa makes it in steps, and an opener that looks between two of them is
//! refused ("this library has to be updated first"), and the notice then stays on the bottom line. So the library
//! is opened by the start itself (`startup_wait::facade_with_library`, which is waited for) before Chilpa starts any
//! thread of its own that opens it too.

/// The line of the first `call` in a source of the program, comments left out.
fn line_of(file: &str, call: &str) -> usize {
    let source = std::fs::read_to_string(format!("{}/src/{file}", env!("CARGO_MANIFEST_DIR"))).unwrap();
    let at = source.lines().position(|line| !line.trim_start().starts_with("//") && line.contains(call));
    at.unwrap_or_else(|| panic!("{file} no longer has {call}"))
}

#[test]
fn the_library_is_opened_before_chilpas_threads_start() {
    let opened = line_of("main.rs", "startup_wait::facade_with_library(");
    for starts in ["api.start_plugins()", "api.start_scrobbling()", "api.start_servers()"] {
        assert!(opened < line_of("main.rs", starts), "facade_with_library opens the library and has to come before {starts}");
    }
}

#[test]
fn the_start_does_not_hand_the_facade_on_before_its_library_was_opened() {
    let begins = line_of("startup_wait.rs", "pub fn facade_with_library(");
    let opens = line_of("startup_wait.rs", "while api.query_worker().is_none()");
    let ends = line_of("startup_wait.rs", "(api, over)");
    assert!(begins < opens && opens < ends, "query_worker() is what opens the library: {begins} {opens} {ends}");
}
