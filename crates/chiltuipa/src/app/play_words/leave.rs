//! Leaving a window while an endless play runs and the music stays on: the refill lives in the window's tick, so
//! what the window would have given in the next hours is given now, once, and what is needed to go on is kept in a
//! small file. A window that comes back reads it and goes on from there.

use super::{Outcome, Swarm, Theme};
use crate::app::App;
use std::collections::{HashSet, VecDeque};
use std::path::PathBuf;
use std::time::{Duration, Instant};

/// How many songs are queued on leaving: a day of songs of four minutes, and never more than 500.
const DAY: usize = 360;
const MOST: usize = 500;
/// A song is taken to last four minutes when the line says how many hours were queued.
const SONG_MINUTES: usize = 4;
/// What leaving may spend on a Song Swarm's lists (each one is a few milliseconds; a slow library stops here), and on
/// reading the songs they are drawn from before that.
const BUDGET: Duration = Duration::from_millis(300);
const READ: Duration = Duration::from_millis(1500);
/// What is kept of the songs that were given: more than any queue holds.
const KEPT: usize = 1500;

/// What a window that comes back needs to go on.
struct Saved {
    words: Option<String>,
    swarm: Option<(i64, u64, Vec<String>)>,
    line: String,
    given: Vec<String>,
}

fn file() -> Option<PathBuf> {
    crate::config::Config::path().map(|p| p.with_file_name("play-leave.json"))
}

/// The most the file may hold when it is read.
const MOST_BYTES: u64 = 4 << 20;

impl Saved {
    fn write(&self) {
        if let Some(path) = file() {
            self.write_to(&path);
        }
    }

    fn write_to(&self, path: &std::path::Path) {
        let swarm = self.swarm.as_ref().map(|(seed, variation, recent)| serde_json::json!({"seed": seed, "variation": variation, "recent": recent}));
        let text = serde_json::json!({"words": self.words, "swarm": swarm, "line": self.line, "given": self.given}).to_string();
        let new = path.with_extension("json.new");
        // Owner only: it holds what somebody listens to.
        let written = {
            use std::io::Write as _;
            let _ = std::fs::remove_file(&new);
            crate::platform::private_file(&new).and_then(|mut f| f.write_all(text.as_bytes()))
        };
        if written.is_ok() {
            let _ = std::fs::rename(new, path);
        }
    }

    fn read() -> Option<Saved> {
        Saved::read_from(&file()?)
    }

    fn read_from(path: &std::path::Path) -> Option<Saved> {
        // A file that is bigger than any this program writes is not ours: ignored and removed.
        if std::fs::metadata(path).ok()?.len() > MOST_BYTES {
            let _ = std::fs::remove_file(path);
            return None;
        }
        let value: serde_json::Value = serde_json::from_str(&std::fs::read_to_string(path).ok()?).ok()?;
        let strings = |v: &serde_json::Value| -> Vec<String> { v.as_array().map(|a| a.iter().filter_map(|s| s.as_str().map(String::from)).collect()).unwrap_or_default() };
        let swarm = value.get("swarm").filter(|s| s.is_object()).and_then(|s| Some((s["seed"].as_i64()?, s["variation"].as_u64()?, strings(&s["recent"]))));
        Some(Saved { words: value["words"].as_str().map(String::from), swarm, line: value["line"].as_str()?.to_string(), given: strings(&value["given"]) })
    }
}

impl App {
    /// What the window does when it goes and the music stays: the deck is filled, and then the ban's sweep goes over
    /// the player's queue, so that what the deck queued (a banned artist as a guest, or in another spelling) is out
    /// too. The other way round, such a song would play in the background hours later.
    pub fn leave_with_music(&mut self) -> Option<String> {
        let left = self.play_leave();
        // The player tells its window what it holds a moment after it was asked to hold it: the sweep waits until the
        // queue it sees has stopped growing (two seconds at most), or it would look at the queue as it was before.
        let (mut last, mut still) = (usize::MAX, 0);
        let end = Instant::now() + Duration::from_secs(2);
        while Instant::now() < end && still < 4 {
            std::thread::sleep(Duration::from_millis(40));
            let now = self.queue_length();
            still = if now == last { still + 1 } else { 0 };
            last = now;
        }
        self.ban_leaving();
        left
    }

    /// The window leaves and the music stays: queues what an endless play would give in about a day, keeps what a
    /// window that comes back needs, and returns the line that says it (none when nothing was queued).
    pub fn play_leave(&mut self) -> Option<String> {
        let ahead = self.now.count.saturating_sub(self.now.index + 1);
        let words = {
            let origin = self.play.theme.as_ref()?.origin;
            origin.and_then(|id| {
                let lists: Vec<serde_json::Value> = serde_json::from_str(&self.api.smart_lists_json()).ok()?;
                let name = lists.iter().find(|l| l["id"].as_i64() == Some(id))?["name"].as_str()?.to_string();
                name.strip_prefix("Play: ").map(String::from)
            })
        };
        if self.play.theme.as_ref()?.swarm.as_ref().is_some_and(|s| s.fresh) || self.now.count == 0 {
            return None;
        }
        let missing = DAY.min(MOST).saturating_sub(ahead);
        let before = self.play.sent;
        let mut deck_added = 0;
        if missing > 0 {
            if self.play.theme.as_ref()?.swarm.is_some() {
                let (mut started, mut budget, drawn) = (Instant::now(), READ, self.play.draws);
                self.swarm_hold(true);
                while started.elapsed() < budget && self.play.draws - drawn < 40 {
                    if self.play.theme.is_none() {
                        break;
                    }
                    if self.play.sent - before >= missing {
                        break;
                    }
                    let draws = self.play.draws;
                    self.swarm_refill();
                    if self.play.draws == draws {
                        // The songs are still being read for the first list: the window's tick does not come any more.
                        self.mix_tick();
                        std::thread::sleep(Duration::from_millis(5));
                    } else if budget == READ {
                        (started, budget) = (Instant::now(), BUDGET);
                    }
                }
                self.swarm_hold(false);
                self.swarm_round(missing.saturating_sub(self.play.sent - before));
            } else {
                let theme = self.play.theme.as_mut()?;
                let more = theme.deck.take(missing);
                deck_added = more.len();
                theme.given.extend(more.iter().cloned());
                self.queue_paths(&more);
            }
        }
        let theme = self.play.theme.as_ref()?;
        let grown = if deck_added > 0 { deck_added } else { self.play.sent - before };
        let queued = ahead + grown;
        let given: Vec<String> = theme.given.iter().cloned().collect();
        let skip = given.len().saturating_sub(KEPT);
        Saved {
            words,
            swarm: theme.swarm.as_ref().map(|s| (s.seed, s.variation, s.recent.iter().cloned().collect())),
            line: theme.line.clone(),
            given: given.into_iter().skip(skip).collect(),
        }
        .write();
        let hours = queued * SONG_MINUTES / 60;
        if hours == 0 {
            return None;
        }
        Some(self.api.tf(
            "chiltuipa is still running in the background, with about {} hour of music left. To open it again, type chiltuipa. To stop it, type :qa there or chiltuipa player --stop.",
            "chiltuipa is still running in the background, with about {} hours of music left. To open it again, type chiltuipa. To stop it, type :qa there or chiltuipa player --stop.",
            hours as i64,
            &[&hours.to_string()],
        ))
    }

    /// Queues `short` songs that the time for leaving did not give new ones for: those of the Song Swarm go round, and
    /// before its first list those of the words. The music never ends after a few songs because the window went early.
    fn swarm_round(&mut self, short: usize) {
        let Some(theme) = self.play.theme.as_mut().filter(|_| short > 0) else { return };
        let recent = theme.swarm.as_ref().map(|s| &s.recent).filter(|r| !r.is_empty());
        let more: Vec<String> = match recent {
            Some(recent) => recent.iter().cycle().take(short).cloned().collect(),
            None => theme.deck.take(short),
        };
        theme.given.extend(more.iter().cloned());
        self.play.sent += more.len();
        self.queue_paths(&more);
    }

    /// An endless play runs in this window.
    pub fn play_running(&self) -> bool {
        self.play.theme.is_some()
    }

    /// A window that comes back to music queued by an earlier one: the theme is known again and goes on from the
    /// songs given before, with no new start. Looks once, as soon as it is known what plays.
    pub(in crate::app) fn play_resume(&mut self) {
        if !self.is_client() || self.play.theme.is_some() {
            self.play.looked = true;
            return;
        }
        if self.now.path.is_empty() {
            return;
        }
        self.play.looked = true;
        let Some(saved) = Saved::read() else { return };
        let given: HashSet<String> = saved.given.iter().cloned().collect();
        if !given.contains(&self.now.path) {
            // Other music plays: what was kept is of no use any more.
            if let Some(path) = file() {
                let _ = std::fs::remove_file(path);
            }
            return;
        }
        let theme = if let Some((seed, variation, recent)) = saved.swarm {
            let mut theme = Theme::swarm_only(seed, saved.line);
            theme.swarm = Some(Swarm { seed, variation, fresh: false, recent: VecDeque::from(recent), empty: 0, blocked: 0 });
            theme
        } else if let Some(words) = saved.words {
            match super::understand(&mut self.api, &words) {
                Outcome::Theme(mut theme) if theme.swarm.is_none() => {
                    theme.first = None;
                    theme.deck.mark_given(&given);
                    *theme
                }
                _ => return,
            }
        } else {
            return;
        };
        let mut theme = theme;
        theme.given = given;
        theme.started = true;
        self.play.theme = Some(theme);
    }
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;

    #[test]
    fn the_file_is_the_owners_alone_and_a_big_one_is_not_read() {
        use std::os::unix::fs::PermissionsExt as _;
        let dir = std::env::temp_dir().join(format!("chiltuipa-leave-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("play-leave.json");
        Saved { words: Some("jazz".into()), swarm: None, line: "jazz".into(), given: vec!["a".into()] }.write_to(&path);
        assert_eq!(std::fs::metadata(&path).unwrap().permissions().mode() & 0o777, 0o600);
        assert!(Saved::read_from(&path).is_some(), "what was written is read back");
        std::fs::write(&path, vec![b' '; (MOST_BYTES + 1) as usize]).unwrap();
        assert!(Saved::read_from(&path).is_none() && !path.exists(), "a file bigger than the cap is ignored and removed");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
