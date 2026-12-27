//! A player that does not answer (#38): the window asks whether to end it and start it again.
//!
//! The window pings the player (`player/client.rs`); when a ping has stood unanswered for 5 seconds of the window's own
//! time, `RemotePlayer::silent` is true and this module puts the question on the notice line, where a screen reader
//! reads it: y ends the player and starts a new one (queue and place from the last save, nothing plays by itself),
//! n (or Esc or Enter) goes on waiting. After n the question comes back after 60 seconds or on the first key after
//! 5 seconds, and goes away by itself when the player answers again. Nothing is ever done without the y.

use super::App;
use crate::player::client::State;
use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use std::time::{Duration, Instant};

/// After n, the question comes back after this long.
const ASK_AGAIN: Duration = Duration::from_secs(60);
/// After n, a key asks again, but not before this long.
const KEY_AGAIN: Duration = Duration::from_secs(5);

/// What the window keeps about the question.
#[derive(Default)]
pub(super) struct Hung {
    asking: bool,
    /// When n was answered.
    dismissed: Option<Instant>,
}

impl App {
    /// Whether the question about the silent player stands open.
    pub(super) fn hang_asks(&self) -> bool {
        matches!(&self.playback, super::Playback::Remote(r) if r.hung.asking)
    }

    fn hang_question(&self) -> String {
        self.api.t("The player does not answer. End it and start it again? [y/N]")
    }

    /// Every tick: the question is put up when the player is silent, kept on the line while it is open, and taken away
    /// when the player answers again.
    pub(super) fn hang_watch(&mut self) {
        let question = self.hang_question();
        let super::Playback::Remote(r) = &mut self.playback else { return };
        let silent = r.player.silent() && matches!(r.player.state(), State::Connected) && r.restart.is_none();
        if !silent {
            if std::mem::take(&mut r.hung.asking) && self.notice == question {
                self.notice.clear();
            }
            r.hung.dismissed = None;
            return;
        }
        if !r.hung.asking && r.hung.dismissed.is_none_or(|t| t.elapsed() >= ASK_AGAIN) {
            r.hung.asking = true;
            r.hung.dismissed = None;
        }
        if r.hung.asking {
            // Other things write the notice line too: the question stays until it is answered.
            self.notice = question;
        }
    }

    /// A key while the player is silent. True when it was the answer.
    pub(super) fn hang_key(&mut self, event: &KeyEvent) -> bool {
        let super::Playback::Remote(r) = &mut self.playback else { return false };
        if !r.hung.asking {
            // After n: a key asks again, once a few seconds have passed.
            if r.hung.dismissed.is_some_and(|t| t.elapsed() >= KEY_AGAIN) && r.player.silent() {
                r.hung.dismissed = None;
            }
            return false;
        }
        if event.modifiers.intersects(KeyModifiers::CONTROL | KeyModifiers::ALT) {
            return false;
        }
        match event.code {
            KeyCode::Char('y' | 'Y') => {
                r.hung.asking = false;
                self.notice.clear();
                // The same way as `:restart` (Shutdown, SIGTERM and SIGCONT, SIGKILL; then a normal start), and nothing plays by itself.
                self.restart_command();
                if let super::Playback::Remote(r) = &mut self.playback {
                    r.resume = false;
                }
                true
            }
            KeyCode::Char('n' | 'N') | KeyCode::Esc | KeyCode::Enter => {
                r.hung.asking = false;
                r.hung.dismissed = Some(Instant::now());
                self.notice.clear();
                true
            }
            _ => false,
        }
    }
}
