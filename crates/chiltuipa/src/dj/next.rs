//! The key for the next song while DJ mode mixes: of the keyboard, the desktop's media controls and a window of the
//! background player.
//!
//! The first press asks for the change into the next song, as "now" on the page does, and the second one goes straight
//! over. The listener never waits longer than a few seconds: a change that cannot be there by then, or never, is
//! replaced by a short fade of the song that plays, and when that cannot be written either the next song just comes.
//!
//! The fade is a file of its own behind what plays. It is written from the file that sounds, so nothing has to be known
//! about either song, and by a thread of its own, because the one of DJ mode may be busy with a long look at a song.
//!
//! Back undoes the key: then nothing of this comes any more, and the song plays to its own end.

use super::words::into_words;
use super::{add, arrange, entry, own_place, sound_of, start_thread, take_out, upcoming, Dj, Mixed, Placed, Wish, STARTING, TRIES, WRITING};
use chilpa_api::{Chilpa, NowPlaying, TrackRow};
use chilpa_chiltuipa_dj_stream::set::{fade_out, Leaving, Made, Part};
use std::path::PathBuf;
use std::sync::mpsc::{channel, Receiver, TryRecvError};
use std::time::{Duration, Instant};

/// So many seconds after the key the next song comes in at the latest, when its change can be made by then.
const PATIENCE: f64 = 6.0;
/// After so many more something went wrong, or the listener jumped back in the song: the next song comes at once.
const LATEST: f64 = PATIENCE + 4.0;
/// How long the fade is, and the time it is given to be written in.
const FADE: f64 = 1.5;
const FADE_WRITING: f64 = 1.0;

/// What the key for the next song did.
#[derive(Debug, PartialEq)]
pub enum Next {
    /// The next song comes by itself. What the listener is told.
    Comes(Option<String>),
    /// Nothing: the caller goes to the next song.
    Over,
}

/// The listener waits for the next song.
pub(super) struct Going {
    /// The row that played when the key was pressed.
    from: usize,
    /// How long that was heard since, without the pauses, and when that was last looked at.
    waited: Duration,
    looked: Instant,
    pub(super) next: TrackRow,
    by: By,
}

/// What brings the next song.
enum By {
    /// The change that is being written, and then the jump into it.
    Change,
    /// What plays is over soon, or its change begins.
    Itself,
    Fade(Box<Fade>),
}

struct Fade {
    file: PathBuf,
    /// The second of the file that plays at which it goes on in this one.
    second: f64,
    /// The song that fades, and its length.
    row: TrackRow,
    length: f64,
    loudness: Option<f64>,
    written: Receiver<Option<Part>>,
    /// It is in the queue, or gone.
    done: bool,
}

impl Drop for Fade {
    fn drop(&mut self) {
        // While it is being written its thread removes it, which nobody listens to any more.
        if !self.done { let _ = std::fs::remove_file(&self.file); }
    }
}

fn sounds(now: &NowPlaying) -> bool { now.playing && !now.paused && !now.loading && !now.live && now.total_seconds > 0.0 }

impl Dj {
    /// The key for the next song.
    pub fn press_next(&mut self, api: &mut Chilpa) -> Next {
        let now = api.now_playing().clone();
        let asked = self.asked.as_ref().and_then(|asked| asked.again.as_ref()).is_some_and(|again| again.wish == Wish::Now);
        let again = self.going.take().is_some() || self.jump.is_some() || asked;
        let fades = self.mixed.iter().any(|m| m.fade.as_ref().is_some_and(|(row, _)| *row == now.index));
        if !self.on || again || fades || !sounds(&now) || self.is_last(api) { return self.straight_over(api); }
        // What plays is the next song's file already, and the song before is still heard out of it.
        if let Some(title) = self.mixed.iter().find(|m| m.still_before(now.index, now.seconds).is_some()).map(|m| m.row.title.clone()) {
            self.before_next(api);
            return Next::Comes(Some(into_words(&title)));
        }
        let Some((next, later)) = self.following(api, now.index) else { return self.straight_over(api) };
        // A later change or another one is not wanted any more.
        if self.asked.as_ref().is_some_and(|asked| asked.again.is_some()) { self.forget(); }
        let row = next.1.clone();
        self.going = Some(Going { from: now.index, waited: Duration::ZERO, looked: Instant::now(), next: row.clone(), by: By::Change });
        if self.comes_in(&now) <= PATIENCE {
            self.goes_by(By::Itself);
        } else {
            let (in_time, can_mix) = (self.has_patience(&now, 0), self.can_mix(&row.path));
            // One slow file is no reason to never try it again.
            if let Some(seconds) = self.rewriting.as_mut().filter(|_| can_mix && !in_time) { *seconds /= 2.0; }
            let comes = in_time && self.want_now(api, next, &later, 0).is_ok();
            if !comes && !self.begin_fade(api, &now) { return self.straight_over(api); }
        }
        Next::Comes(Some(into_words(&row.title)))
    }

    /// On to the next song at once: the rest of this one does not come then.
    fn straight_over(&mut self, api: &mut Chilpa) -> Next {
        self.give_up(api);
        if self.before_next(api) { Next::Comes(None) } else { Next::Over }
    }

    /// What the key began is not wanted any more.
    fn give_up(&mut self, api: &mut Chilpa) {
        self.going = None;
        let playing = api.now_playing().index;
        self.drop_fade(api, playing);
    }

    /// The listener goes back to the start of what plays, or further: the next song does not come sooner than by itself. True
    /// when the song fades already, or is about to. The fade goes when the song plays again (`go_on`).
    pub(super) fn take_back(&mut self, api: &mut Chilpa) -> bool {
        self.going = None;
        if self.jump.is_some() {
            // What waits in the queue begins in the middle of the song.
            self.start_over(api);
        } else if self.asked.as_ref().and_then(|asked| asked.again.as_ref()).is_some_and(|again| again.wish == Wish::Now) {
            self.forget();
        }
        let playing = api.now_playing().index;
        self.mixed.iter().any(|m| m.is_at(playing) && m.fade.is_some())
    }

    fn goes_by(&mut self, by: By) {
        if let Some(going) = &mut self.going { going.by = by; }
    }

    /// In how many seconds the next song comes when nobody asks for it.
    fn comes_in(&self, now: &NowPlaying) -> f64 {
        let left = now.total_seconds - now.seconds;
        let rest = self.mixed.iter().find(|m| m.song == now.index && m.tail.is_some()).and_then(|m| m.made.tail.as_ref()).map_or(0.0, |tail| tail.seconds);
        let opening = self.mixed.iter().find(|m| !m.is_at(now.index) && m.change).and_then(|m| m.made.opening).map_or(0.0, |opening| opening.begin);
        left + rest + opening
    }

    /// A change that is asked for now is there before the listener has waited too long. Without the key there is no hurry.
    pub(super) fn has_patience(&self, now: &NowPlaying, late: u32) -> bool {
        let (place, from, _) = self.soonest(now, late);
        self.going.as_ref().is_none_or(|going| going.waited.as_secs_f64() + from - place <= PATIENCE)
    }

    /// Looks after the next song the listener waits for. True when the queue changed.
    pub(super) fn go_on(&mut self, api: &mut Chilpa) -> bool {
        let now = api.now_playing().clone();
        let Some(from) = self.going.as_ref().map(|going| going.from) else {
            // Nobody waits for the next song any more, and the fade has not begun or the song plays again.
            let left = self.mixed.iter().any(|m| m.is_at(now.index) && m.fade.as_ref().is_some_and(|(row, _)| *row != now.index));
            if left { self.start_over(api); }
            return left;
        };
        // The rest of a song is still that song.
        if now.index != from && !self.mixed.iter().any(|m| m.is_at(from) && m.is_at(now.index)) || !now.playing {
            self.going = None;
            return false;
        }
        if self.is_last(api) {
            self.going = None;
            self.start_over(api);
            return true;
        }
        let Some(going) = &mut self.going else { return false };
        let passed = std::mem::replace(&mut going.looked, Instant::now()).elapsed();
        if !sounds(&now) { return false; }
        going.waited += passed;
        let waited = going.waited.as_secs_f64();
        if waited > LATEST { return self.over_now(api); }
        match &mut going.by {
            By::Itself => false,
            By::Fade(fade) if fade.done => false,
            By::Fade(fade) => match fade.written.try_recv() {
                Ok(Some(part)) => {
                    let in_time = now.index == from && now.seconds < fade.second;
                    if in_time && self.queue_fade(api, part) { true } else { self.over_now(api) }
                }
                Err(TryRecvError::Empty) if now.seconds < fade.second => false,
                _ => self.over_now(api),
            },
            By::Change if self.jump.is_some() => false,
            // It is being written.
            By::Change if self.asked.is_some() && waited <= PATIENCE => false,
            By::Change => {
                if self.comes_in(&now) <= PATIENCE - waited.min(PATIENCE) + FADE {
                    self.goes_by(By::Itself);
                    return false;
                }
                if self.begin_fade(api, &now) { return false; }
                self.over_now(api)
            }
        }
    }

    fn over_now(&mut self, api: &mut Chilpa) -> bool {
        self.give_up(api);
        self.step_over(api);
        true
    }

    /// Has the next moments of what plays written as a fade. False when that cannot be.
    fn begin_fade(&mut self, api: &mut Chilpa, now: &NowPlaying) -> bool {
        let second = now.seconds + FADE_WRITING;
        if second + FADE > now.total_seconds || !self.can_mix(&now.path) { return false; }
        let (Some(folder), Some(sound), Some((row, length))) = (self.folder.clone(), sound_of(now), self.row_heard(api, now)) else { return false };
        let place = self.mixed.iter().find(|m| m.is_at(now.index)).map_or(second, |m| m.part(now.index).place(second));
        let loudness = self.mixed.first().map(|m| m.made.loudness);
        // The thread of DJ mode has nothing to do for it, and the processor is needed here.
        self.forget();
        let file = folder.path.join(format!("{}-fade.wav", self.number));
        let leaving = Leaving { entry: entry(now.index, &row), plays: PathBuf::from(&now.path), second, place, loudness };
        let (told, written) = channel();
        let target = file.clone();
        let started = start_thread(move || {
            // The folder of the run stays as long as the thread.
            let _folder = folder;
            let part = fade_out(&leaving, FADE, sound, target.clone()).ok();
            if told.send(part).is_err() { let _ = std::fs::remove_file(target); }
        });
        if started.is_err() { return false; }
        self.goes_by(By::Fade(Box::new(Fade { file, second, row, length, loudness, written, done: false })));
        true
    }

    /// Puts the fade behind what plays, and the listener's next song behind that. False when it cannot be there.
    fn queue_fade(&mut self, api: &mut Chilpa, part: Part) -> bool {
        let playing = api.now_playing().index;
        // What was ready begins with a change out of a place that is not reached any more.
        let next = self.following(api, playing).map(|((place, _), _)| place);
        let back = self.start_over(api);
        if let Some(next) = next { self.bring_up(api, own_place(&back, next)); }
        let Some(Going { by: By::Fade(fade), .. }) = &mut self.going else { return false };
        fade.done = true;
        let (row, length, loudness, second, file) = (fade.row.clone(), fade.length, fade.loudness, fade.second, fade.file.display().to_string());
        self.write_down(std::slice::from_ref(&file), "");
        let Some(place) = add(api, &[file]) else {
            let _ = std::fs::remove_file(&part.file);
            return false;
        };
        arrange(api, &[place]);
        if let Some(current) = self.mixed.iter_mut().find(|m| m.is_at(playing)) {
            // The rest of the song does not come: the fade is its end.
            if let Some(rest) = current.tail.filter(|rest| *rest != playing) {
                take_out(api, rest);
                current.tail = None;
            }
            current.fade = Some((place, part));
        } else {
            let song = Part::whole(PathBuf::from(&row.path), length);
            let made = Made { id: playing as u64, song, tail: None, kind: None, opening: None, gain: 1.0, cut: None, length, loudness: loudness.unwrap_or_default() };
            self.mixed.push(Mixed { song: playing, tail: None, fade: Some((place, part)), own: true, made, row, next: None, behind: playing, change: false, before: None });
        }
        self.jump = Some((playing, second));
        true
    }

    /// Takes a fade that has not begun out of the queue. The song that plays goes on as it was.
    pub(super) fn drop_fade(&mut self, api: &mut Chilpa, playing: usize) {
        for mixed in &mut self.mixed {
            if let Some((row, _)) = mixed.fade.take_if(|(row, _)| *row != playing) { take_out(api, row); }
        }
        self.mixed.retain(|m| !m.own || m.fade.is_some());
    }

    /// To the place in a song that was just started, and to the next song's file where it goes on. True for the second.
    pub(super) fn jump(&mut self, api: &mut Chilpa) -> bool {
        let now = api.now_playing();
        let (playing, seconds, sounds) = (now.index, now.seconds, now.playing && !now.paused && !now.loading && now.total_seconds > 0.0);
        if let Some((index, second, since)) = self.start {
            let there = sounds && index == playing;
            if there || since.elapsed() > STARTING { self.start = None; }
            if there && second > 0.0 { api.seek(second); }
            return false;
        }
        let Some((index, second)) = self.jump else { return false };
        if index != playing {
            self.jump = None;
            return false;
        }
        if self.is_last(api) {
            // The file that is ready goes on from that place, and nobody goes to it any more.
            self.start_over(api);
            return true;
        }
        if !sounds || seconds < second { return false; }
        self.step_over(api);
        true
    }

    /// The song that comes next, ready or not, and those behind it.
    pub(super) fn following(&self, api: &mut Chilpa, playing: usize) -> Option<(Placed, Vec<Placed>)> {
        let ready = self.mixed.iter().find(|m| !m.is_at(playing)).map(|m| (m.song, m.row.clone()));
        let front = self.front(&api.queue_order(), playing);
        let mut later = front.map(|front| upcoming(api, front)).unwrap_or_default();
        let next = match ready {
            Some(ready) => ready,
            None if later.is_empty() => return None,
            None => later.remove(0),
        };
        Some((next, later))
    }

    /// How long a change that is asked for now will take to be written, with room to spare. The first file of a song can take
    /// longer, because the song is looked at then.
    fn rewriting(&self) -> f64 { self.rewriting.map_or_else(|| self.writing().min(WRITING), |seconds| seconds * 1.5 + 0.5) }

    /// The place in the song that is heard, the first one at which a change that is asked for now can begin, and its length.
    pub(super) fn soonest(&self, now: &NowPlaying, late: u32) -> (f64, f64, f64) {
        // Not before the change into the song that is heard is over.
        let over = self.mixed.first().filter(|m| m.is_at(now.index)).and_then(|m| Some(m.made.song.place(m.made.opening?.end))).unwrap_or(0.0);
        let heard = self.heard(now.index, now.seconds);
        let (place, total) = heard.map_or((now.seconds, now.total_seconds), |heard| (heard.seconds, heard.total));
        (place, (place + self.rewriting() * f64::from(1 << late.min(TRIES))).max(over), total)
    }
}
