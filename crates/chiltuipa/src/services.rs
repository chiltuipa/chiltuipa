//! No request to Chilpa's own online services (`api.chilpa.app`, `lyrics.chilpa.app`).
//!
//! Chilpa asks builds that are not its own to keep away from them: they refuse a build without their key, and each
//! refused request still counts against a daily limit meant for others. This build has no key, and Chilpa's two
//! switches for the services are on unless the listener turned them off. So this program turns them off for itself,
//! in its own process, and never writes that into the settings file, which a Chilpa installed beside it reads too.
//!
//! How: Chilpa keeps the listener's network choices in one process-wide value (`network::Policy`). Its facade sets it
//! from the settings file when it is made, and again at every change of a setting, whichever setting it is. `keep`
//! sets the two switches off in that value, and it runs right after the facade is made and before every call into
//! the facade that this program makes (the places are in `app`, `player` and `main`), so no request is started on a
//! value Chilpa has just put back. Only the two hosts are touched: offline mode, MusicBrainz, a listener's own
//! accounts, plugins, servers and lyrics from files, tags or a server go on as the settings say.
//!
//! Invariant: after `keep`, `proxy` is off, and `lyrics_service` is off unless the listener named a lyrics service of
//! their own in `CHILPA_LYRICS_SERVICE` (it then follows the saved switch).
//!
//! Limit: a request that a thread of Chilpa's own starts in the moments between its facade putting the value back
//! and our next `keep` is not held; no request this program asks for is.

use chilpa_stream::network::{self, Policy};

/// The variable that names another lyrics service; the one Chilpa reads when it makes its client.
pub const OWN_LYRICS_SERVICE: &str = "CHILPA_LYRICS_SERVICE";

/// Whether the listener named a lyrics service that is not Chilpa's own.
fn own_lyrics_service() -> bool {
    std::env::var(OWN_LYRICS_SERVICE).ok().map(|v| v.trim().to_string()).filter(|v| !v.is_empty()).is_some_and(|address| {
        // Chilpa's own hosts are told by the same decision it makes for every request.
        let off = Policy { proxy: false, lyrics_service: false, offline: false, ..Policy::default() };
        off.allows(&address)
    })
}

/// What `policy` has to be in this build.
pub fn wanted(policy: Policy, own_lyrics: bool) -> Policy {
    Policy { proxy: false, lyrics_service: policy.lyrics_service && own_lyrics, ..policy }
}

/// Puts the two switches off in this process if Chilpa has put them on. Cheap: one load and a compare.
pub fn keep() {
    let now = network::current();
    let next = wanted(now, own_lyrics_service());
    if next != now {
        network::configure(next);
    }
}

/// Runs `keep` now and again when it goes out of scope: held at the top of every way into the facade.
pub struct Keeping;

impl Keeping {
    pub fn new() -> Keeping {
        keep();
        Keeping
    }
}

impl Default for Keeping {
    fn default() -> Self {
        Keeping::new()
    }
}

impl Drop for Keeping {
    fn drop(&mut self) {
        keep();
    }
}

static LANGUAGE_OVERRIDE: std::sync::Mutex<Option<&'static str>> = std::sync::Mutex::new(None);

/// Validates a `--language CODE` value against `chilpa_i18n::languages()` plus chiltuipa's `ko` catalog.
pub fn parse_language_code(raw: &str) -> Result<&'static str, String> {
    if raw == crate::lang::CODE {
        return Ok(crate::lang::CODE);
    }
    let codes = chilpa_i18n::languages();
    if let Some(&code) = codes.iter().find(|&&c| c == raw) {
        return Ok(code);
    }
    let mut list = codes.to_vec();
    list.push(crate::lang::CODE);
    list.sort_unstable();
    Err(crate::lang::t_args("Unknown language \"{}\"; choose one of: {}.", &[&chilpa_chiltuipa_open::plain(raw, 40), &list.join(", ")]))
}

/// Remembers `--language CODE` for this run and applies it now (nothing saved).
pub fn set_language_override(code: &'static str) {
    crate::lang::register();
    if code == crate::lang::CODE {
        chilpa_i18n::set_language("en");
        crate::lang::set_korean(true);
    } else {
        crate::lang::set_korean(false);
        chilpa_i18n::set_language(code);
    }
    if let Ok(mut held) = LANGUAGE_OVERRIDE.lock() {
        *held = Some(code);
    }
}

/// Clears any `--language` override (used in tests).
pub fn clear_language_override() {
    if let Ok(mut held) = LANGUAGE_OVERRIDE.lock() {
        *held = None;
    }
    crate::lang::set_korean(false);
}

/// Re-applies `--language CODE`, saved `ui.language = ko`, or system Korean locale after facade init.
pub fn apply_language_override(api: &chilpa_api::Chilpa) {
    crate::lang::register();
    let held = LANGUAGE_OVERRIDE.lock().ok().and_then(|g| *g);
    if let Some(code) = held {
        if code == crate::lang::CODE {
            chilpa_i18n::set_language("en");
            crate::lang::set_korean(true);
        } else {
            crate::lang::set_korean(false);
            chilpa_i18n::set_language(code);
        }
        return;
    }
    let pref = api.preference(crate::lang::PREF_KEY);
    let saved = api.settings().language;
    let ko = match (pref.as_deref(), saved.as_str()) {
        (Some(crate::lang::CODE), _) => true,
        (Some("") | None, "") => crate::lang::from_environment(),
        (None, crate::lang::CODE) => true,
        _ => false,
    };
    if ko {
        chilpa_i18n::set_language("en");
    }
    crate::lang::set_korean(ko);
}

/// Active display language code, returning `"ko"` when chiltuipa's Korean catalog is active.
pub fn current_language(api: &chilpa_api::Chilpa) -> &'static str {
    if crate::lang::is_korean() { crate::lang::CODE } else { api.language() }
}

/// Switches and saves the display language, supporting `"ko"` alongside Chilpa's nine catalogs.
pub fn choose_language(api: &mut chilpa_api::Chilpa, code: &str) -> Result<(), String> {
    if code == crate::lang::CODE {
        api.remember_preference_checked(crate::lang::PREF_KEY, crate::lang::CODE)?;
        chilpa_i18n::set_language("en");
        crate::lang::set_korean(true);
        if let Ok(mut held) = LANGUAGE_OVERRIDE.lock() {
            if held.is_some() {
                *held = Some(crate::lang::CODE);
            }
        }
        return Ok(());
    }
    if !code.is_empty() && !api.languages().contains(&code) {
        return Ok(());
    }
    if api.preference(crate::lang::PREF_KEY).is_some_and(|v| !v.is_empty()) {
        api.remember_preference_checked(crate::lang::PREF_KEY, "")?;
    }
    api.choose_language(code);
    let ko = code.is_empty() && crate::lang::from_environment();
    if ko {
        chilpa_i18n::set_language("en");
    }
    crate::lang::set_korean(ko);
    if let Ok(mut held) = LANGUAGE_OVERRIDE.lock() {
        if held.is_some() {
            *held = Some(api.language());
        }
    }
    Ok(())
}

/// Chilpa's facade, made the way every part of this program makes it. A program that was killed on a station has
/// left the address of its relay in the queue: it is taken out.
pub fn new_facade() -> chilpa_api::Chilpa {
    let mut api = chilpa_api::Chilpa::new();
    apply_language_override(&api);
    crate::player::engine::forget_relay(&mut api);
    keep();
    api
}

/// Whether the setting `key` is one of the two switches held off here.
pub fn held_off(key: &str) -> bool {
    key == "integrations.proxy.enabled" || (key == "integrations.lyrics.service" && !own_lyrics_service())
}

/// Why they are off, for the settings page.
pub fn reason() -> String {
    crate::lang::t("Off in this program: Chilpa's online services are meant for Chilpa's own builds. The setting in the file is not changed.")
}

/// Why `:set` does not change `key` here, if it does not: one of the two switches, or a setting of Chilpa's Moods. That
/// one is the desktop's (`overlay::MOODS`): switched on it would listen to the whole library from here too, and
/// switched off it would pause, in the shared library, what the desktop is at.
pub fn refused(key: &str) -> Option<String> {
    if key.starts_with(crate::overlay::MOODS) {
        return Some(crate::lang::t("Moods is switched on and set in the desktop Chilpa. This program does not run it, and nothing was changed."));
    }
    held_off(key).then(reason)
}

/// The rows of the settings page, told the truth about the two switches: off, and not to be changed here (a change
/// would be written into the file that a Chilpa beside this program reads). And the changelog is this program's own:
/// Chilpa's window shows its news in a dialog.
pub fn told(mut rows: Vec<chilpa_chiltuipa_settings::Entry>) -> Vec<chilpa_chiltuipa_settings::Entry> {
    for row in rows.iter_mut().filter(|row| row.key == "updates.changelog") {
        row.kind = chilpa_chiltuipa_settings::Kind::Web;
        row.value = crate::intro::CHANGES_URL.into();
    }
    for row in rows.iter_mut().filter(|row| row.key == "appearance.language") {
        if !row.values.iter().any(|v| v == crate::lang::CODE) {
            row.values.push(crate::lang::CODE.into());
            row.options.push(crate::lang::SELF_NAME.into());
        }
        if crate::lang::is_korean() {
            row.value = crate::lang::CODE.into();
        }
    }
    for row in rows.iter_mut().filter(|row| held_off(&row.key)) {
        row.kind = chilpa_chiltuipa_settings::Kind::Fixed;
        row.held = Some(reason());
        row.value = "false".into();
        row.caution = chilpa_chiltuipa_settings::Caution::None;
        row.options.clear();
        row.values.clear();
        row.description = format!("{} {}", row.description, reason());
    }
    rows
}

/// The lyrics page, when nothing was found and the reason is partly ours: said once, as a row of its own.
pub fn lyrics_note() -> Option<String> {
    held_off("integrations.lyrics.service").then(|| crate::lang::t("This program does not ask Chilpa's lyrics service"))
}

/// What Last.fm's "Connect" says here: it goes through Chilpa's online service, so nothing is sent.
pub fn lastfm_words() -> String {
    crate::lang::t("Last.fm needs Chilpa's online service, which this program does not use. Nothing was sent.")
}

/// An isolated profile directory held for the lifetime of a unit test.
/// `XDG_CONFIG_HOME`, `XDG_DATA_HOME` and `XDG_CACHE_HOME` take precedence in
/// `chilpa-dirs`, `config`, `radio` and `discover` on Linux, macOS and Windows.
/// Callers are serialized because environment variables are process-wide.
#[cfg(test)]
pub(crate) struct TestProfile {
    dir: std::path::PathBuf,
    saved: [(&'static str, Option<std::ffi::OsString>); 3],
    _turn: std::sync::MutexGuard<'static, ()>,
}

#[cfg(test)]
impl TestProfile {
    fn new() -> Self {
        use std::sync::atomic::{AtomicUsize, Ordering};
        use std::sync::Mutex;
        static TURN: Mutex<()> = Mutex::new(());
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        let turn = TURN.lock().unwrap_or_else(|e| e.into_inner());
        let dir = std::env::temp_dir().join(format!("chiltuipa-capture-{}-{}", std::process::id(), NEXT.fetch_add(1, Ordering::Relaxed)));
        let _ = std::fs::remove_dir_all(&dir);
        let vars = [("XDG_CONFIG_HOME", "config"), ("XDG_DATA_HOME", "data"), ("XDG_CACHE_HOME", "cache")];
        let saved = vars.map(|(var, _)| (var, std::env::var_os(var)));
        let profile = Self { dir, saved, _turn: turn };
        for (var, folder) in vars {
            let path = profile.dir.join(folder);
            std::fs::create_dir_all(&path).unwrap();
            std::env::set_var(var, path);
        }
        profile
    }
}

#[cfg(test)]
impl Drop for TestProfile {
    fn drop(&mut self) {
        // Chilpa writes kept settings from a thread of its own: let it finish
        // before removing the folder or putting the old environment back.
        chilpa_api::settle_preferences(std::time::Duration::from_secs(10));
        let _ = std::fs::remove_dir_all(&self.dir);
        for (var, old) in &mut self.saved {
            match old.take() {
                Some(value) => std::env::set_var(var, value),
                None => std::env::remove_var(var),
            }
        }
    }
}

/// A facade for unit tests with its own temporary profile that writes to a
/// file, never to a device. Keep the returned guard alive until after the
/// facade is dropped. Here because only `app/playback.rs` may choose an output
/// inside `app/`.
#[cfg(test)]
pub(crate) fn capture_facade() -> (chilpa_api::Chilpa, TestProfile) {
    let profile = TestProfile::new();
    let mut api = chilpa_api::Chilpa::with_listed(Vec::new(), Vec::new());
    api.use_output("file:capture", false);
    (api, profile)
}

