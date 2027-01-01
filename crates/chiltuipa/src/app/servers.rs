//! The music servers page's seam: opens it, hands it the keys, and carries out
//! what it asks through the facade.
//!
//! Invariants: the page is `Some` exactly while it is open and then takes every
//! key but the global ones (`page_passes`); its questions are answered only through
//! `may_answer`, and a held key never answers or starts anything; every action goes through the facade
//! (`sync_server`, `set_server_enabled`, `remove_server`, `setup_*`), so Chilpa
//! alone writes the library and keeps the passwords, in its own store; the typed
//! password goes from the page into the facade's call and nowhere else (no log,
//! no message, no copy), and the setup is cancelled when the page closes; what is typed while the
//! server is being asked is dropped with the rest of its burst, so the second half of a password typed
//! ahead never lands in the user field, in an answer or on the list; the
//! notice says what the facade answered, not what was asked.

use super::App;
use chilpa_chiltuipa_serverlist::{Input, Mode, Model, Request};
use crossterm::event::{KeyEvent, KeyEventKind};
use std::time::{Duration, Instant};

/// Keys typed while the server is being asked are dropped, and so is what follows them until the hands rest this long.
pub(super) const REST: Duration = Duration::from_millis(700);

/// Keys that were dropped because they came too early.
#[derive(Clone, Copy, Debug)]
pub struct Ahead {
    last: Instant,
    /// The user was among them, up to the key that goes on to the password.
    past_user: bool,
}

/// What the notice says after `s`: the facade was asked, nothing is claimed about the outcome.
pub fn asked_to_sync(name: &str) -> String {
    chilpa_i18n::t_args("Asked to sync \"{}\".", &[name])
}

/// Overlays player-reported runtime sync/auth states onto facade server rows.
pub(super) fn overlay_server_states(servers: &mut [chilpa_api::ServerRow], states: &[chilpa_chiltuipa_remote::state::ServerState]) {
    for row in servers {
        if let Some(st) = states.iter().find(|s| s.id == row.id) {
            row.syncing = st.syncing;
            row.reachable = st.reachable;
            if !st.state.is_empty() {
                row.state = super::remote::clean(&st.state);
            }
        }
    }
}

impl App {
    pub(super) fn servers_rows(&mut self) -> Vec<chilpa_api::ServerRow> {
        let mut servers = self.api.servers();
        if let super::Playback::Remote(r) = &self.playback {
            overlay_server_states(&mut servers, &r.player.model().servers);
        }
        servers
    }

    /// Whether the library of a music server is being read, or waits for its turn, here or in the player of this window.
    pub fn reads_a_server(&mut self) -> bool {
        self.servers_rows().iter().any(|s| s.enabled && s.syncing)
    }

    pub fn open_servers(&mut self) {
        self.close_pages();
        if let super::Playback::Remote(r) = &mut self.playback {
            r.setup_pending = false;
            r.setup_begin = false;
            r.setup_refused = None;
        }
        let servers = self.servers_rows();
        self.servers_page = Some(Model::new(&servers));
        self.servers_ahead = None;
    }

    /// Closes the page and ends a setup that is under way; what was typed goes with it.
    pub(super) fn close_servers(&mut self) {
        let was_setup = self.servers_page.as_ref().is_some_and(|p| *p.mode() == Mode::Setup);
        self.servers_page = None;
        if self.is_remote() {
            if was_setup {
                self.send_server_setup(chilpa_chiltuipa_remote::ServerSetupCmd::Cancel);
            }
        } else {
            self.api.setup_cancel();
        }
    }

    /// A held key moves in the list and types; it never starts, answers or changes anything.
    pub(super) fn servers_key(&mut self, event: KeyEvent) {
        let Some(input) = chilpa_chiltuipa_tui_serverlist::input(event) else { return };
        let Some(page) = &self.servers_page else { return };
        let held = if page.typing() { matches!(input, Input::Char(_) | Input::Backspace) } else { matches!(input, Input::Up | Input::Down | Input::PageUp | Input::PageDown | Input::Char('j' | 'k')) };
        if event.kind == KeyEventKind::Repeat && !held || input != Input::Esc && self.typed_ahead(matches!(input, Input::Tab | Input::Down)) {
            return;
        }
        self.past_the_user();
        let Some(mut page) = self.servers_page.take() else { return };
        let remote = self.is_remote();
        let said = match page.input(input) {
            Request::Nothing => None,
            Request::Close => {
                // The page was taken out above and stays out.
                if remote {
                    if *page.mode() == Mode::Setup {
                        self.send_server_setup(chilpa_chiltuipa_remote::ServerSetupCmd::Cancel);
                    }
                } else {
                    self.api.setup_cancel();
                }
                return;
            }
            Request::Sync(id) => {
                if remote {
                    self.tell(vec![chilpa_chiltuipa_remote::Cmd::SyncServer { id }]);
                } else {
                    self.api.sync_server(id);
                }
                Some(asked_to_sync(&page.name_of(id)))
            }
            Request::Enable(id, on) => {
                let name = page.name_of(id);
                let ok = if remote {
                    self.ask_player(vec![chilpa_chiltuipa_remote::Cmd::SetServerEnabled { id, on }])
                } else {
                    self.api.set_server_enabled(id, on)
                };
                Some(match (ok, on) {
                    (true, true) => chilpa_i18n::t_args("Turned \"{}\" on.", &[&name]),
                    (true, false) => chilpa_i18n::t_args("Turned \"{}\" off.", &[&name]),
                    (false, _) => chilpa_i18n::t_args("\"{}\" could not be turned on or off.", &[&name]),
                })
            }
            Request::AskRemoval(id) => {
                page.confirm_removal(id, &self.api.server_removal(id));
                None
            }
            Request::Remove(id) => {
                let name = page.name_of(id);
                let ok = if remote {
                    self.ask_player(vec![chilpa_chiltuipa_remote::Cmd::RemoveServer { id }])
                } else {
                    self.api.remove_server(id)
                };
                Some(if ok { chilpa_i18n::t_args("Removing \"{}\".", &[&name]) } else { chilpa_i18n::t_args("\"{}\" could not be removed now; another removal may be under way.", &[&name]) })
            }
            Request::Begin(provider) => {
                if remote {
                    self.send_server_setup(chilpa_chiltuipa_remote::ServerSetupCmd::Begin { provider: provider.into() });
                } else {
                    self.api.setup_server(provider);
                }
                None
            }
            Request::Address(address) => {
                if remote {
                    self.send_server_setup(chilpa_chiltuipa_remote::ServerSetupCmd::Address { address });
                } else {
                    self.api.setup_address(&address);
                }
                None
            }
            Request::SignIn { user, as_key } => {
                page.with_secret(|secret| {
                    if remote {
                        self.send_server_setup(chilpa_chiltuipa_remote::ServerSetupCmd::SignIn {
                            user,
                            secret: chilpa_chiltuipa_remote::SecretText::new(secret),
                            as_key,
                        });
                    } else {
                        self.api.setup_sign_in(&user, secret, as_key);
                    }
                });
                None
            }
            Request::SendPassword { user, only_here } => {
                page.with_secret(|secret| {
                    if remote {
                        self.send_server_setup(chilpa_chiltuipa_remote::ServerSetupCmd::SendPassword {
                            user,
                            secret: chilpa_chiltuipa_remote::SecretText::new(secret),
                            only_here,
                        });
                    } else {
                        self.api.setup_send_password(&user, secret, only_here);
                    }
                });
                None
            }
            Request::Pick(identity) => {
                if remote {
                    self.send_server_setup(chilpa_chiltuipa_remote::ServerSetupCmd::Pick { identity });
                } else {
                    self.api.setup_pick_server(&identity);
                }
                None
            }
            Request::Libraries(ids) => {
                if remote {
                    self.send_server_setup(chilpa_chiltuipa_remote::ServerSetupCmd::Finish { libraries: ids });
                } else {
                    self.api.setup_finish(&ids);
                }
                None
            }
            Request::CancelSetup => {
                if remote {
                    self.send_server_setup(chilpa_chiltuipa_remote::ServerSetupCmd::Cancel);
                } else {
                    self.api.setup_cancel();
                }
                None
            }
        };
        if let Some(said) = said {
            page.notice = said;
        }
        if !remote {
            page.follow(self.api.server_setup());
        }
        self.servers_page = Some(page);
    }

    /// Whether what was just typed or pasted came while the server was being asked, or right behind such keys.
    /// The page says that it was not used.
    fn typed_ahead(&mut self, goes_on: bool) -> bool {
        let Some(page) = &mut self.servers_page else { return false };
        let busy = *page.mode() == Mode::Setup && page.step.busy;
        let before = self.servers_ahead.filter(|ahead| busy || ahead.last.elapsed() < self.servers_rest);
        if !busy && before.is_none() {
            if self.servers_ahead.take().is_some() { page.notice.clear(); }
            return false;
        }
        page.notice = chilpa_i18n::t("Typed too early: that was not used. Type it again.");
        self.servers_ahead = Some(Ahead { last: Instant::now(), past_user: goes_on || before.is_some_and(|ahead| ahead.past_user) });
        true
    }

    /// Whoever typed ahead without looking and has left the user field behind types the password next: the cursor
    /// waits in the field that shows dots, not in the one that can be read.
    fn past_the_user(&mut self) {
        let (Some(page), Some(ahead)) = (&mut self.servers_page, &mut self.servers_ahead) else { return };
        // Only for the sign-in it was typed for: not after the setup was left, and not for another address.
        if *page.mode() != Mode::Setup || page.step.name == "address" && !page.step.busy {
            ahead.past_user = false;
        }
        if ahead.past_user && page.step.name == "signin" && !page.step.busy {
            ahead.past_user = false;
            page.focus = 1;
        }
    }

    /// Pasted text goes into the field that is being typed, up to its first line break, and nowhere else.
    pub(super) fn servers_paste(&mut self, text: &str) {
        self.past_the_user();
        if !self.servers_page.as_ref().is_some_and(Model::typing) || self.typed_ahead(false) {
            return;
        }
        let Some(page) = &mut self.servers_page else { return };
        for c in text.trim_start_matches(['\r', '\n']).chars().take_while(|c| !matches!(c, '\r' | '\n')) {
            page.input(Input::Char(c));
        }
    }

    /// The servers and the setup again, from the facade (or player), only while the page is open. True when what is drawn changed.
    pub fn servers_tick(&mut self) -> bool {
        if self.servers_page.is_none() {
            if let super::Playback::Remote(r) = &mut self.playback {
                if r.setup_pending && r.player.waiting() == 0 {
                    r.setup_pending = false;
                    r.setup_begin = false;
                    r.setup_refused = None;
                }
            }
            return false;
        }
        let servers = self.servers_rows();
        let remote = self.is_remote();
        let (setup, refused) = if remote {
            self.remote_server_setup()
        } else {
            (Some(self.api.server_setup().clone()), None)
        };
        let Some(page) = &mut self.servers_page else { return false };
        let rows = page.update(&servers);
        let mut changed = rows;
        if let Some(code) = refused {
            page.follow(&chilpa_api::ServerSetup { step: "idle".into(), ..Default::default() });
            page.notice = crate::player::client::code_text(code);
            changed = true;
        } else if let Some(setup) = setup.as_ref() {
            changed |= page.follow(setup);
        }
        self.past_the_user();
        changed
    }
}
