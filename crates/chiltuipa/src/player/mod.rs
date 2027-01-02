//! The player process's parts ([#38](https://github.com/chiltuipa/chiltuipa/issues/38)): the engine
//! the host of `chilpa-chiltuipa-tui-player` asks to play, on Chilpa's facade. The process itself, the window
//! as its client ([`client`]) and what lets a window go while its music plays on (`front`).

pub mod ask;
pub mod client;
pub mod engine;
#[cfg(target_os = "linux")]
pub mod front;
pub mod output_watch;
#[cfg(unix)]
pub mod process;
#[cfg(unix)]
pub mod start;
#[cfg(windows)]
pub mod windows;
#[cfg(target_os = "macos")]
pub mod macos;

/// Whether music can play on without a window on this system. It is a process with a socket and a way to find it
/// again; macOS and Windows stay off until the 100 rounds of leaving and coming back have run there (#328).
pub const AVAILABLE: bool = cfg!(target_os = "linux");

/// What every part that would start, find or leave the player says where it does not exist.
pub fn unavailable() -> String {
    crate::lang::t("Music that plays without a window is not available on this system yet: it stops when this window closes.")
}

/// The note printed when `--keep-playing` (or `background_player = on`) is asked for where no background player exists.
pub fn keep_playing_unavailable(wants_background: bool, plain: bool) -> Option<String> {
    (wants_background && !AVAILABLE && !plain).then(unavailable)
}

/// Whether a player of this profile runs now.
#[cfg(unix)]
pub fn running() -> bool {
    AVAILABLE && start::paths().is_ok_and(|p| start::player_runs(&p))
}

#[cfg(not(unix))]
pub fn running() -> bool {
    false
}

pub use client::RemotePlayer;
pub use engine::FacadeEngine;

/// The build and the protocol version this program says it is. With `CHILPA_DEV=1` the environment
/// can make a different pair (`CHILTUIPA_TEST_BUILD`, `CHILTUIPA_TEST_PROTOCOL` as `MAJOR.MINOR`), so that the
/// version rules can be tried with two real processes; without it the variables are not looked at.
pub fn identity() -> (String, chilpa_chiltuipa_remote::Version) {
    identity_from(|name| std::env::var(name).ok())
}

/// [`identity`] with the environment given, so that it can be tried without changing this process's own.
pub fn identity_from(var: impl Fn(&str) -> Option<String>) -> (String, chilpa_chiltuipa_remote::Version) {
    let mut build = env!("CHILTUIPA_VERSION").to_string();
    let mut protocol = chilpa_chiltuipa_remote::CURRENT;
    if var("CHILPA_DEV").as_deref() == Some("1") {
        if let Some(other) = var("CHILTUIPA_TEST_BUILD") {
            build = other;
        }
        if let Some((major, minor)) = var("CHILTUIPA_TEST_PROTOCOL").as_deref().and_then(|v| v.split_once('.')) {
            if let (Ok(major), Ok(minor)) = (major.parse(), minor.parse()) {
                protocol = chilpa_chiltuipa_remote::Version { major, minor };
            }
        }
    }
    (build, protocol)
}

/// The version of Chilpa's library this program works with: what a player says in `Welcome` and what a window
/// compares it with. With `CHILPA_DEV=1` the environment can make another one (`CHILTUIPA_TEST_LIBRARY` as a
/// number, or `none` for a player that does not say), so that the rule can be tried with two real processes;
/// without it the variable is not looked at.
pub fn library_version() -> Option<u32> {
    library_version_from(|name| std::env::var(name).ok())
}

/// [`library_version`] with the environment given.
pub fn library_version_from(var: impl Fn(&str) -> Option<String>) -> Option<u32> {
    if var("CHILPA_DEV").as_deref() == Some("1") {
        match var("CHILTUIPA_TEST_LIBRARY").as_deref() {
            Some("none") => return None,
            Some(number) => {
                if let Ok(number) = number.parse() {
                    return Some(number);
                }
            }
            None => {}
        }
    }
    Some(crate::overlay::SCHEMA_WE_NEED)
}

#[cfg(test)]
mod tests {
    use super::identity_from;

    fn with(pairs: &'static [(&'static str, &'static str)]) -> impl Fn(&str) -> Option<String> {
        move |name| pairs.iter().find(|(k, _)| *k == name).map(|(_, v)| v.to_string())
    }

    #[test]
    fn the_test_pair_works_only_with_chilpa_dev_1() {
        let own = identity_from(with(&[]));
        assert_eq!(own.0, env!("CHILTUIPA_VERSION"));
        assert_eq!(own.1, chilpa_chiltuipa_remote::CURRENT);
        let set = &[("CHILTUIPA_TEST_BUILD", "9.9.9"), ("CHILTUIPA_TEST_PROTOCOL", "7.3")];
        assert_eq!(identity_from(with(set)), own, "without CHILPA_DEV nothing changes");
        for off in ["0", "", "yes", "true"] {
            let pairs: &'static [(&str, &str)] = Box::leak(vec![("CHILPA_DEV", off), set[0], set[1]].into_boxed_slice());
            assert_eq!(identity_from(with(pairs)), own, "CHILPA_DEV={off}");
        }
        let on: &'static [(&str, &str)] = Box::leak(vec![("CHILPA_DEV", "1"), set[0], set[1]].into_boxed_slice());
        let got = identity_from(with(on));
        assert_eq!(got.0, "9.9.9");
        assert_eq!((got.1.major, got.1.minor), (7, 3));
    }

    #[test]
    fn the_library_version_can_be_made_up_only_with_chilpa_dev_1() {
        use super::library_version_from;
        let own = Some(crate::overlay::SCHEMA_WE_NEED);
        assert_eq!(library_version_from(with(&[])), own);
        assert_eq!(library_version_from(with(&[("CHILTUIPA_TEST_LIBRARY", "60")])), own, "without CHILPA_DEV nothing changes");
        assert_eq!(library_version_from(with(&[("CHILPA_DEV", "1"), ("CHILTUIPA_TEST_LIBRARY", "60")])), Some(60));
        assert_eq!(library_version_from(with(&[("CHILPA_DEV", "1"), ("CHILTUIPA_TEST_LIBRARY", "none")])), None);
        assert_eq!(library_version_from(with(&[("CHILPA_DEV", "1"), ("CHILTUIPA_TEST_LIBRARY", "sixty")])), own);
    }

    #[test]
    fn a_badly_written_protocol_is_ignored() {
        let pairs: &'static [(&str, &str)] = &[("CHILPA_DEV", "1"), ("CHILTUIPA_TEST_PROTOCOL", "two")];
        assert_eq!(identity_from(with(pairs)).1, chilpa_chiltuipa_remote::CURRENT);
    }

    #[test]
    fn music_without_a_window_says_so_where_it_is_not_there_yet() {
        assert_eq!(super::AVAILABLE, cfg!(target_os = "linux"));
        let said = super::unavailable();
        assert!(said.contains("not available on this system yet"), "{said}");
        assert!(said.contains("stops when this window closes"), "{said}");
    }
}

/// Where a window cannot leave its music behind by itself, there is no process in front of it.
#[cfg(not(target_os = "linux"))]
pub mod front {
    pub struct Front(std::convert::Infallible);

    pub fn split() -> Option<Front> {
        None
    }

    impl Front {
        pub fn gone(&self) -> bool {
            match self.0 {}
        }

        pub fn release(self, _: &str) {
            match self.0 {}
        }
    }
}

/// The player process does not exist here: its few names the window uses answer in words.
#[cfg(not(unix))]
pub mod process {
    use crate::overlay::ProfileLock;

    /// The profile name of the socket; matches the Unix player process.
    pub const PROFILE: &str = "default";

    pub struct Ready;

    pub fn request_stop() {}

    pub fn settle_settings() {}

    pub fn trim_heap() -> bool {
        false
    }

    pub fn prepare(_: bool, _: Option<ProfileLock>) -> Result<Ready, String> {
        Err(super::unavailable())
    }

    pub fn go_on(_: Ready, _: chilpa_api::Chilpa, _: Option<crate::media::Media>, _: crate::station::RadioState, _: crate::dj::Dj, _: super::front::Front, _: &std::sync::atomic::AtomicBool) -> ! {
        std::process::exit(2)
    }
}

#[cfg(not(unix))]
pub mod start {
    use super::client::RemotePlayer;

    pub fn connected() -> String {
        super::unavailable()
    }

    pub fn restart() -> Result<RemotePlayer, String> {
        Err(super::unavailable())
    }

    pub fn again() -> Result<RemotePlayer, String> {
        Err(super::unavailable())
    }
}
