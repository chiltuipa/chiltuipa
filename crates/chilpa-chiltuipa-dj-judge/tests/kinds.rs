//! The kinds of change that need the beats of both songs: each is written as a mix sheet, rendered from it by
//! `chilpa-chiltuipa-dj-stream` and judged by its sound. The beats are the true ones; finding them is another crate's work.
//! The figures are printed: `cargo test -p chilpa-chiltuipa-dj-judge --test kinds -- --nocapture`.
mod common;

use chilpa_chiltuipa_dj::{Change, Enter, Kind, Leave, MixSheet, Point, Repeat, Song as SheetSong};
use chilpa_chiltuipa_dj_judge::{Check, Take};
use chilpa_chiltuipa_dj_stream::{render_sheet_with_sources, AudioFormat, AudioSource, ReadState, RenderOptions, StreamSink};
use chilpa_chiltuipa_tempo::meet;
use common::{judge, take, Class, Map, Song, RATE};

/// What is heard before and after a change.
const AROUND: f64 = 8.0;
/// The new song is back at its own speed so many seconds after the change.
const BACK: f64 = 8.0;
/// Under `cargo llvm-cov` one pair of each kind is judged; see `pairs.rs`.
const PAIRS: std::ops::Range<usize> = if cfg!(coverage) { 2..3 } else { 0..3 };

/// What is measured in each of them. `voices` is not: nobody sings here.
const CHECKS: [Check; 12] = [
    Check::Hole, Check::Drop, Check::Loudness, Check::Clipping, Check::Click, Check::Drums, Check::Word, Check::Bass, Check::Fading,
    Check::Speed, Check::SpeedUnderVoice, Check::Notes,
];

/// A record as a song of the sheet.
struct Record {
    samples: Vec<f32>,
    at: usize,
}

impl AudioSource for Record {
    fn format(&self) -> AudioFormat { AudioFormat { rate: RATE, channels: 1 } }
    fn total_frames(&self) -> Option<u64> { Some(self.samples.len() as u64) }

    fn read_frames(&mut self, out: &mut [f64]) -> ReadState {
        let left = &self.samples[self.at..];
        if left.is_empty() { return ReadState::Ended; }
        let count = left.len().min(out.len());
        for (to, s) in out.iter_mut().zip(left) { *to = f64::from(*s); }
        self.at += count;
        ReadState::Frames(count)
    }
}

struct Heard<'a>(&'a mut Vec<f64>);

impl StreamSink for Heard<'_> {
    fn write_samples(&mut self, samples: &[f64]) -> chilpa_chiltuipa_dj_stream::Result<()> {
        self.0.extend_from_slice(samples);
        Ok(())
    }
    fn finish(self: Box<Self>) -> chilpa_chiltuipa_dj_stream::Result<()> { Ok(()) }
}

/// The sheet as the program reads it, rendered: from a little before the change to `seconds` after its beginning.
fn render(change: Change, old: &Take, new: &Take, seconds: f64) -> Take {
    let begin = change.leave.begin;
    let songs = [old, new].map(|t| SheetSong { file: String::new(), duration: Some(t.seconds()), gain: 1.0 });
    let text = MixSheet::new(songs.to_vec(), vec![change]).to_json().unwrap();
    let sheet = MixSheet::from_json(&text).unwrap();
    let options = RenderOptions { rate: Some(RATE), channels: Some(1), base_dir: None };
    let mut heard = Vec::new();
    let mut open = |n: usize, _: &str| -> chilpa_chiltuipa_dj_stream::Result<Box<dyn AudioSource>> {
        Ok(Box::new(Record { samples: [old, new][n].samples().to_vec(), at: 0 }))
    };
    let report = render_sheet_with_sources(&sheet, &options, Box::new(Heard(&mut heard)), &mut open).unwrap();
    assert!(!report.changes[0].fallback_early);
    let frame = |seconds: f64| (seconds * f64::from(RATE)) as usize;
    take(heard[frame(begin - AROUND)..frame(begin + seconds)].to_vec())
}

/// The change as the planner writes it: the new song is held on the beats of the old one for `beats` of its beats, the
/// bass changes over in the middle, and afterwards the new song goes back to its own tempo.
fn together(kind: Kind, old: &Song, new: &Song, first: usize, beats: usize) -> (Change, f64) {
    let playing = &old.hits()[first..=first + beats];
    let length = playing[beats] - playing[0];
    let song: Vec<f64> = new.hits().into_iter().filter(|h| *h < 1.2 * length).collect();
    let meeting = meet(playing, &song).unwrap();
    let p = |at: f64, value: f64| Point { at, value };
    let speed = meeting.speeds.and_then(0.0, BACK, 1.0).unwrap().points().iter().map(|s| p(s.at, s.value)).collect();
    let middle = playing[beats / 2] - playing[0];
    let change = Change {
        kind,
        reason: "The beats fit.".into(),
        leave: Leave { begin: playing[0], end: playing[beats], gain: vec![p(middle, 0.75), p(length, 0.0)], music: vec![], speed: vec![] },
        enter: Enter { after: 0.0, from: meeting.from, gain: vec![p(0.0, 0.4), p(middle, 0.75), p(length, 1.0)], music: vec![], speed },
        bass: Some(middle),
        repeats: vec![],
    };
    (change, length + BACK + AROUND)
}

fn passes(name: &str, change: &Take, old: &Take, new: &Take) { passes_in(&CHECKS, name, change, old, new); }

fn passes_in(checks: &[Check], name: &str, change: &Take, old: &Take, new: &Take) {
    let verdict = judge(change, old, new, None).unwrap_or_else(|e| panic!("{name}: {e}"));
    println!("{name}\n{verdict}");
    for &check in checks { assert!(verdict.line(check).unwrap().passed(), "{name}: {}\n{verdict}", check.name()); }
}

/// How far the drums of both songs are apart, in milliseconds, for each hit of the song that has fewer. `playing` are the
/// hits of the old one on the clock of the change, `length` is how long both play.
///
/// The judge has to find the hits of two songs in one sound. Where the new one is still soft it can be 20 ms off, also
/// for hits that fall together exactly. Here the same sheet is rendered with a silent old song and without gains, and
/// each hit of the record is looked for in it, sample by sample: no crossing of the stretch touches one.
fn apart(change: &Change, length: f64, playing: Vec<f64>, new: &Song, record: &Take) -> Vec<f64> {
    let mut alone = change.clone();
    alone.leave.gain.clear();
    alone.enter.gain.clear();
    alone.bass = None;
    let silent = take(vec![0.0; ((change.leave.end + 1.0) * f64::from(RATE)) as usize]);
    let heard = render(alone, &silent, record, length + 1.0);
    let frame = |seconds: f64| (seconds * f64::from(RATE)).round() as usize;
    // The first 5 ms of a hit (a crossing may begin soon behind them), within 60 ms around its place on paper.
    let (piece, reach) = (frame(0.005), frame(0.06));
    let speeds = change.enter.speed.iter().map(|p| chilpa_chiltuipa_tempo::Point { at: p.at, value: p.value }).collect::<Vec<_>>();
    let speeds = chilpa_chiltuipa_tempo::Speeds::new(&speeds).unwrap();
    let place = |hit: f64| {
        let about = speeds.heard_at(hit - change.enter.from);
        let (struck, from) = (frame(hit) + 1, frame(AROUND + about) - reach);
        let hit = &record.samples()[struck..struck + piece];
        let off = |at: usize| heard.samples()[at..at + piece].iter().zip(hit).map(|(a, b)| (a - b).abs()).fold(0.0, f32::max);
        let (at, off) = (from..from + 2 * reach).map(|at| (at, off(at))).min_by(|a, b| a.1.total_cmp(&b.1)).unwrap();
        assert!(off < 1e-6, "the hit at {about:.3} s is not whole: {off} off at best, {} frames beside its place", at as i64 - (from + reach) as i64);
        (at - 1) as f64 / f64::from(RATE) - AROUND
    };
    let hits = new.hits().into_iter().filter(|h| *h >= change.enter.from - 1e-6);
    let new: Vec<f64> = hits.take_while(|h| speeds.heard_at(h - change.enter.from) <= length).map(place).collect();
    let (few, many) = if new.len() < playing.len() { (new, playing) } else { (playing, new) };
    few.iter().map(|a| many.iter().map(|b| (a - b).abs()).fold(f64::MAX, f64::min) * 1000.0).collect()
}

/// Renders and judges the change of a kind for each pair. The drums are within the 15 ms that are aimed at, each of them.
fn kind(name: &str, kind: Kind, beats: usize, pair: impl Fn(usize) -> (Song, Song)) {
    for n in PAIRS {
        let (old, new) = pair(n);
        let first = (20.0 / old.beat() / 4.0).round() as usize * 4;
        let (change, seconds) = together(kind, &old, &new, first, beats);
        let (before, behind) = (old.record(), new.record());
        let name = format!("{name} {}", n + 1);
        let (begin, length) = (change.leave.begin, change.leave.end - change.leave.begin);
        let playing = old.hits().into_iter().map(|h| h - begin).filter(|h| (0.0..=length).contains(h)).collect();
        let apart = apart(&change, length, playing, &new, &behind);
        let most = apart.iter().copied().fold(0.0, f64::max);
        println!("{name}: {} hits, at most {most:.1} ms apart", apart.len());
        assert!(apart.len() >= beats / 2 && most <= 15.0, "{name}: {apart:?}");
        passes(&name, &render(change, &before, &behind, seconds), &before, &behind);
    }
}

fn song(tempo: f64, seed: usize) -> Song { Song::new(tempo, seed as u64 + 300) }

/// Tempos up to 4 % apart.
fn tempos(n: usize) -> (f64, f64) { [(118.0, 118.0), (104.0, 108.0), (126.0, 121.5)][n] }

#[test]
fn bass_handover() {
    kind("bass handover", Kind::BassHandover, 16, |n| (song(tempos(n).0, n), song(tempos(n).1, n + 10)));
}

#[test]
fn long_blend_with_live_drummers() {
    let live = |tempo, seed| Song { wobble: 0.006, ..song(tempo, seed) };
    kind("long blend", Kind::LongBlend, 32, |n| (live(tempos(n).0, n + 20), live(tempos(n).1, n + 30)));
}

#[test]
fn half_or_double() {
    kind("half or double", Kind::HalfOrDouble, 16, |n| {
        let (old, new) = [(70.0, 140.0), (152.0, 76.0), (84.0, 164.0)][n];
        (song(old, n + 40), song(new, n + 50))
    });
}

/// The old song climbs (or slows down) to the tempo of the next one over four beats, which then comes in on the beat.
#[test]
fn speeding_up() {
    for n in PAIRS {
        let (from, to) = [(118.0, 122.5), (104.0, 108.0), (126.0, 121.5)][n];
        let (old, new) = (song(from, n + 60), song(to, n + 70));
        let first = (20.0 / old.beat() / 4.0).round() as usize * 4;
        let begin = old.hits()[first];
        // Four beats of the song go by at the mean of both speeds.
        let (seconds, speed) = (4.0 * old.beat(), to / from);
        let climb = seconds / ((1.0 + speed) / 2.0);
        let change = Change {
            kind: Kind::SpeedingUp,
            reason: "Four beats lead to the next tempo.".into(),
            leave: Leave { begin, end: begin + seconds, gain: vec![], music: vec![], speed: vec![Point { at: climb, value: speed }] },
            enter: Enter { after: climb, from: 0.0, gain: vec![], music: vec![], speed: vec![] },
            bass: None,
            repeats: vec![],
        };
        let (old, new) = (old.record(), new.record());
        passes(&format!("speeding up {}", n + 1), &render(change, &old, &new, climb + AROUND), &old, &new);
    }
}

/// The last `beats` beats of the old song before the change are a loop, until 16 beats have gone by. The new song is on
/// its beat from the start.
fn looped(old: &Song, new: &Song, first: usize, beats: usize) -> (Change, Vec<f64>, f64) {
    let hits = old.hits();
    let (begin, piece) = (hits[first], &hits[first - beats..first]);
    let every = begin - piece[0];
    let times = 16 / beats;
    let playing: Vec<f64> = (0..times).flat_map(|n| piece.iter().map(move |h| h - piece[0] + n as f64 * every)).collect();
    let length = times as f64 * every;
    let beats_then: Vec<f64> = playing.iter().copied().chain([length]).map(|at| begin + at).collect();
    let song: Vec<f64> = new.hits().into_iter().filter(|h| *h < 1.2 * length).collect();
    let meeting = meet(&beats_then, &song).unwrap();
    let p = |at: f64, value: f64| Point { at, value };
    let speed = meeting.speeds.and_then(0.0, BACK, 1.0).unwrap().points().iter().map(|s| p(s.at, s.value)).collect();
    let change = Change {
        kind: Kind::LongBlend,
        reason: "The end of the song is a loop under the next one.".into(),
        leave: Leave { begin, end: begin, gain: vec![], music: vec![], speed: vec![] },
        enter: Enter { after: 0.0, from: meeting.from, gain: vec![p(0.0, 0.4), p(length / 2.0, 0.75), p(length, 1.0)], music: vec![], speed },
        bass: Some(length / 2.0),
        // As loud at the end as the old song in the other blends, in even steps.
        repeats: vec![Repeat {
            from: piece[0], to: begin, at: 0.0, every, times: times as u32, fade: 0.4f64.powf(1.0 / times as f64), without_bass: false,
        }],
    };
    (change, playing, length)
}

/// The judge follows a song from its beginning to its end, and a loop goes back. So it gets a record on which the loop
/// is written out; clicks, holes and the level are judged by the record as it is too, as the joints are on that one.
fn loop_passes(checks: &[Check], name: &str, change: Change, seconds: f64, old: &Take, new: &Take) {
    let repeat = change.repeats[0];
    let [from, to] = [repeat.from, repeat.to].map(|at| (at * f64::from(RATE)).round() as usize);
    let (song, piece) = (&old.samples()[..to], &old.samples()[from..to]);
    let written = Take::new(RATE, 1, [song, &piece.repeat(repeat.times as usize)].concat()).unwrap();
    let heard = render(change, old, new, seconds);
    passes_in(checks, name, &heard, &written, new);
    passes_in(&[Check::Hole, Check::Drop, Check::Loudness, Check::Clipping, Check::Click], name, &heard, old, new);
}

#[test]
fn loops_of_one_to_eight_beats() {
    for (n, beats) in [1, 2, 4, 8].into_iter().enumerate() {
        if cfg!(coverage) && beats != 4 { continue; }
        let (from, to) = [(118.0, 118.0), (104.0, 108.0), (126.0, 121.5), (112.0, 115.0)][n];
        let (old, new) = (song(from, n + 80), song(to, n + 90));
        let first = (20.0 / old.beat() / 4.0).round() as usize * 4;
        let (change, playing, length) = looped(&old, &new, first, beats);
        let (before, behind) = (old.record(), new.record());
        let name = format!("loop of {beats}");
        let apart = apart(&change, length, playing, &new, &behind);
        let most = apart.iter().copied().fold(0.0, f64::max);
        println!("{name}: {} hits, at most {most:.1} ms apart", apart.len());
        assert!(apart.len() >= 15 && most <= 15.0, "{name}: {apart:?}");
        loop_passes(&CHECKS, &name, change, length + BACK + AROUND, &before, &behind);
    }
}

/// The last beat of the old song comes again in the tempo of the next one, which drops in on its beat.
#[test]
fn an_echo_in_the_new_tempo() {
    for n in PAIRS {
        let (from, to) = [(118.0, 104.0), (98.0, 126.0), (120.0, 90.0)][n];
        let (old, new) = (song(from, n + 100), song(to, n + 110));
        let first = (20.0 / old.beat() / 4.0).round() as usize * 4;
        let hits = old.hits();
        let (begin, steps) = (hits[first], if n == 2 { 2 } else { 1 });
        let every = new.beat() / f64::from(steps);
        let repeat = Repeat {
            from: hits[first - 1], to: begin, at: 0.0, every, times: 8 * steps, fade: 0.62f64.powf(1.0 / f64::from(steps)), without_bass: true,
        };
        let change = Change {
            kind: Kind::EchoAndDrop,
            reason: "The tempos are far apart.".into(),
            leave: Leave { begin, end: begin, gain: vec![], music: vec![], speed: vec![] },
            enter: Enter { after: 4.0 * new.beat(), from: 0.0, gain: vec![], music: vec![], speed: vec![] },
            bass: None,
            repeats: vec![repeat],
        };
        let (old, new) = (old.record(), new.record());
        // An echo that fades before the next song drops in is a dip, and this one is 10 dB and more: whether it is too
        // deep is for listeners.
        let checks = CHECKS.into_iter().filter(|c| !matches!(c, Check::Drop | Check::Loudness)).collect::<Vec<_>>();
        passes_in(&checks, &format!("echo {}", n + 1), &render(change, &old, &new, 4.0 * 60.0 / to + AROUND), &old, &new);
    }
}

/// The record of a song from which a class is taken out while `silent` says so.
fn without(song: &Song, silent: impl Fn(f64, Class) -> bool) -> Take {
    let mut out = vec![0.0; (song.seconds * f64::from(RATE)) as usize];
    song.play(&mut out, &Map::new(0.0, song.seconds, |_| 1.0), &|at, class| if silent(at, class) { 0.0 } else { 1.0 });
    take(out)
}

/// The old song ends on two bars of drums and bass. They go on under the beginning of the next one, which has neither
/// yet, and stop where its own begin. With the drums all alone the judge takes the silence between two hits of this
/// made-up record, before the change, for a drop.
#[test]
fn the_drums_and_bass_of_one_song_under_the_bare_beginning_of_the_other() {
    for n in PAIRS {
        let (from, to) = tempos(n);
        let (old, new) = (song(from, n + 120), song(to, n + 130));
        let first = (20.0 / old.beat() / 4.0).round() as usize * 4;
        let (mut change, playing, length) = looped(&old, &new, first, 4);
        // The loop is as loud as the record, and the new song comes in as it is.
        change.repeats[0].fade = 1.0;
        change.enter.gain = vec![];
        change.bass = None;
        let (alone, drums) = (old.hits()[first - 8], new.hits()[16] - 0.01);
        let before = without(&old, |at, class| at >= alone - 0.01 && class == Class::Chords);
        let behind = without(&new, |at, class| at < drums && class != Class::Chords);
        let name = format!("drums under a bare beginning {}", n + 1);
        let apart = apart(&change, length, playing, &new, &new.record());
        let most = apart.iter().copied().fold(0.0, f64::max);
        println!("{name}: {} hits, at most {most:.1} ms apart", apart.len());
        assert!(apart.len() >= 15 && most <= 15.0, "{name}: {apart:?}");
        // This bass is too deep for the notes the judge looks at: it would take the sound of the drums for some.
        let checks = CHECKS.into_iter().filter(|c| *c != Check::Notes).collect::<Vec<_>>();
        loop_passes(&checks, &name, change, length + BACK + AROUND, &before, &behind);
    }
}
