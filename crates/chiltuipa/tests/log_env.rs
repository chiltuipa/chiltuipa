//! The log's place as the environment gives it. Alone in its own test program, because it sets the
//! process's environment, which tests in the same program would race with.
#![cfg(target_os = "linux")]

use std::path::PathBuf;

#[test]
fn the_place_comes_from_the_environment_of_the_process() {
    std::env::set_var("XDG_STATE_HOME", "/state");
    std::env::set_var("HOME", "/home/someone");
    std::env::set_var("XDG_RUNTIME_DIR", "/run/user/1");
    assert_eq!(chiltuipa::log::default_from_env(), Some(PathBuf::from("/state/chiltuipa/chiltuipa.log")));
    std::env::remove_var("XDG_STATE_HOME");
    assert_eq!(chiltuipa::log::default_from_env(), Some(PathBuf::from("/home/someone/.local/state/chiltuipa/chiltuipa.log")));
    std::env::remove_var("HOME");
    assert_eq!(chiltuipa::log::default_from_env(), Some(PathBuf::from("/run/user/1/chiltuipa/chiltuipa.log")));
    std::env::remove_var("XDG_RUNTIME_DIR");
    assert_eq!(chiltuipa::log::default_from_env(), None);
}
