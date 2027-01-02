//! For each check a change that has this fault and fails, and one just inside the limit that passes.
//!
//! All of them begin with the same good change, and one thing is made worse. A change with a fault must fail in that
//! check and in no other, so that every line of the verdict means something by itself.
//!
//! Every judged change goes through every check. Under `cargo llvm-cov`, where that is many times slower, a few of
//! them are enough to see which lines are reached; the others are ignored there and run in `cargo test`.
mod common;

use chilpa_chiltuipa_dj_judge::speech::{Recogniser, Word};
use chilpa_chiltuipa_dj_judge::{Check, Error, Hint, Take, Verdict};
use common::{judge, judge_with, ramp, take, Class, Ending, Gain, Map, Mix, Song, Voice, RATE};
use std::collections::BTreeMap;
use std::f64::consts::PI;
use std::sync::{Arc, Mutex, OnceLock, PoisonError};

const TEMPO: f64 = 110.0;
const BEAT: f64 = 60.0 / TEMPO;
const SECONDS: f64 = 26.0;
/// From when to when both songs are heard.
const BLEND: (f64, f64) = (8.0, 18.0);
const MIDDLE: f64 = 13.0;
/// The second of the old song at the beginning: the fourth bar.
const OLD_FROM: f64 = 12.0 * BEAT;

/// Mids and highs cross with constant power, the bass changes over in `handover` seconds.
fn blend(handover: f64) -> (Gain, Gain) {
    let way = move |t: f64, class: Class| match class {
        Class::Low => ramp(t, MIDDLE - handover / 2.0, MIDDLE + handover / 2.0),
        _ => ramp(t, BLEND.0, BLEND.1),
    };
    (Box::new(move |t, c| (way(t, c) * PI / 2.0).cos()), Box::new(move |t, c| (way(t, c) * PI / 2.0).sin()))
}

/// From one song to the next in 4 ms, too short to hear and too long to click.
fn cut(at: f64) -> (Gain, Gain) {
    (Box::new(move |t, _| 1.0 - ramp(t, at - 0.002, at + 0.002)), Box::new(move |t, _| ramp(t, at - 0.002, at + 0.002)))
}

/// Two songs with the same tempo and key and without voices, beat on beat and bar on bar.
fn good() -> Mix {
    let (old_gain, new_gain) = blend(0.1);
    // The new song begins on the beat of the old one that is nearest to the beginning of the blend.
    let begins = ((BLEND.0 + OLD_FROM) / (4.0 * BEAT)).round() * 4.0 * BEAT - OLD_FROM;
    Mix {
        seconds: SECONDS,
        old: Song::new(TEMPO, 1),
        new: Song::new(TEMPO, 2),
        old_map: Map::new(OLD_FROM, SECONDS, |_| 1.0),
        new_map: Map::new(-begins, SECONDS, |_| 1.0),
        old_gain,
        new_gain,
    }
}

fn new_from() -> f64 { good().new_map.place(0.0) }

/// The record of a song. Most changes here are made of the same two songs, so each record is calculated once.
fn record(song: &Song) -> Take {
    static MADE: Mutex<BTreeMap<String, Arc<OnceLock<Take>>>> = Mutex::new(BTreeMap::new());
    let made = Arc::clone(MADE.lock().unwrap_or_else(PoisonError::into_inner).entry(format!("{song:?}")).or_default());
    made.get_or_init(|| song.record()).clone()
}

fn verdict(mix: &Mix, change: Vec<f64>) -> Verdict {
    let verdict = judge(&take(change), &record(&mix.old), &record(&mix.new), None).expect("both songs are in it");
    let row: String = verdict.lines.iter().map(|l| format!(" {}{}", l.figure.map_or("-".into(), |f| format!("{f:.2}")), if l.passed() { "" } else { "!" })).collect();
    println!("old {:.3} new {:.3} both {:?}{row}", verdict.heading.old, verdict.heading.new, verdict.heading.both);
    verdict
}

fn ask(mix: &Mix) -> Verdict { verdict(mix, mix.render()) }

fn fails_only(verdict: &Verdict, check: Check) { assert_eq!(verdict.failed(), [check], "{verdict}"); }

fn passes(verdict: &Verdict) { assert_eq!(verdict.failed(), [], "{verdict}"); }

fn figure(verdict: &Verdict, check: Check) -> f64 { verdict.line(check).and_then(|l| l.figure).expect("it was measured") }

#[test]
fn a_good_change_passes_and_the_songs_are_where_they_are() {
    let mix = good();
    let verdict = ask(&mix);
    passes(&verdict);
    assert!((verdict.heading.old - OLD_FROM).abs() < 0.005, "{verdict}");
    assert!((verdict.heading.new - mix.new_map.place(SECONDS)).abs() < 0.005, "{verdict}");
    let (from, to) = verdict.heading.both.unwrap();
    // A song that is a twentieth of the sound is no longer heard.
    assert!((from - BLEND.0).abs() < 2.5 && (to - BLEND.1).abs() < 2.5, "{verdict}");
    assert!(figure(&verdict, Check::Drums) < 4.0 && figure(&verdict, Check::Speed) < 0.3, "{verdict}");
}

/// Both songs `gain` times as loud from one time to another, with edges of 4 ms.
fn quieter(mix: &Mix, gain: f64, from: f64, to: f64) -> Vec<f64> {
    let mut change = mix.render();
    for (i, s) in change.iter_mut().enumerate() {
        let t = i as f64 / f64::from(RATE);
        *s *= 1.0 - (1.0 - gain) * (ramp(t, from, from + 0.004) - ramp(t, to - 0.004, to));
    }
    change
}

#[test]
#[cfg_attr(coverage, ignore = "many times slower under coverage")]
fn a_hole_is_found() {
    let mix = good();
    let bad = verdict(&mix, quieter(&mix, 0.0, 13.0, 13.35));
    // A hole is also a moment in which the level falls and comes back.
    assert_eq!(bad.failed(), [Check::Hole, Check::Drop], "{bad}");
    assert!((figure(&bad, Check::Hole) - 0.34).abs() < 0.03, "{bad}");
    passes(&verdict(&mix, quieter(&mix, 0.0, 13.0, 13.08)));
}

#[test]
fn a_hole_between_two_songs_is_no_silence_of_the_records() {
    // The old song has ended, and the new one begins half a second later. Both records are silent then.
    let mut mix = good();
    mix.old.seconds = OLD_FROM + MIDDLE;
    mix.old_gain = Box::new(|_, _| 1.0);
    mix.new_gain = Box::new(|_, _| 1.0);
    mix.new_map = Map::new(-MIDDLE - 0.5, SECONDS, |_| 1.0);
    let bad = ask(&mix);
    assert!(bad.failed().contains(&Check::Hole), "{bad}");
}

#[test]
#[cfg_attr(coverage, ignore = "many times slower under coverage")]
fn silence_on_the_record_is_the_song() {
    // The old record stops for half a second, long before the blend.
    let mix = good();
    let from = OLD_FROM + 4.0;
    let stop = |t: f64| 1.0 - ramp(t, from, from + 0.004) + ramp(t, from + 0.496, from + 0.5);
    let old: Vec<f64> = record(&mix.old).samples().iter().enumerate().map(|(i, s)| f64::from(*s) * stop(i as f64 / f64::from(RATE))).collect();
    let change = quieter(&mix, 0.0, 4.0, 4.5);
    let verdict = judge(&take(change), &take(old), &record(&mix.new), None).unwrap();
    passes(&verdict);
}

#[test]
#[cfg_attr(coverage, ignore = "many times slower under coverage")]
fn a_sudden_drop_is_found() {
    let mix = good();
    fails_only(&verdict(&mix, quieter(&mix, 0.16, 12.0, 12.6)), Check::Drop);
    passes(&verdict(&mix, quieter(&mix, 0.63, 12.0, 12.6)));
}

#[test]
#[cfg_attr(coverage, ignore = "many times slower under coverage")]
fn a_jump_in_loudness_is_found() {
    let louder = |decibels: f64| {
        let mut mix = good();
        (mix.old_gain, mix.new_gain) = cut(MIDDLE);
        let gain = 10f64.powf(decibels / 20.0);
        let new_gain = std::mem::replace(&mut mix.new_gain, Box::new(|_, _| 0.0));
        mix.new_gain = Box::new(move |t, c| gain * new_gain(t, c));
        // Quiet enough that the louder one does not clip.
        mix.old.level = 0.3;
        mix.new.level = 0.3;
        ask(&mix)
    };
    fails_only(&louder(7.0), Check::Loudness);
    passes(&louder(3.0));
}

#[test]
#[cfg_attr(coverage, ignore = "many times slower under coverage")]
fn clipping_is_found() {
    let mix = good();
    let change = mix.render();
    let peak = change.iter().fold(0.0f64, |p, s| p.max(s.abs()));
    let scaled = |to: f64| change.iter().map(|s| (s * to / peak).clamp(-1.0, 1.0)).collect::<Vec<f64>>();
    fails_only(&verdict(&mix, scaled(1.4)), Check::Clipping);
    passes(&verdict(&mix, scaled(0.995)));
}

#[test]
#[cfg_attr(coverage, ignore = "many times slower under coverage")]
fn clipping_on_the_record_is_the_song() {
    let mix = good();
    let loud = |t: &Take| take(t.samples().iter().map(|s| (f64::from(*s) * 2.6).clamp(-1.0, 1.0)).collect());
    let (old, new) = (loud(&record(&mix.old)), loud(&record(&mix.new)));
    // A plain cut between two records that are both clipped.
    let at = (MIDDLE * f64::from(RATE)) as usize;
    let shift = |place: f64| (place * f64::from(RATE)).round() as i64;
    let (a, b) = (shift(OLD_FROM), shift(new_from()));
    let sample = |t: &Take, i: i64| t.samples().get(usize::try_from(i).unwrap_or(usize::MAX)).map_or(0.0, |s| f64::from(*s));
    let count = (SECONDS * f64::from(RATE)) as usize;
    let change = (0..count).map(|i| if i < at { sample(&old, i as i64 + a) } else { sample(&new, i as i64 + b) }).collect();
    let verdict = judge(&take(change), &old, &new, None).unwrap();
    assert_eq!(verdict.line(Check::Clipping).unwrap().figure, Some(0.0), "{verdict}");
}

#[test]
fn a_click_is_found() {
    let mix = good();
    // Between two hits. The step dies away in 30 ms, so that it is one step and not two.
    let place = mix.old_map.time((OLD_FROM / BEAT).round() * BEAT + 20.25 * BEAT);
    let step = |size: f64| {
        let mut change = mix.render();
        let from = (place * f64::from(RATE)) as usize;
        for (i, s) in change[from..from + 3_000].iter_mut().enumerate() { *s += size * (-(i as f64) / 660.0).exp(); }
        verdict(&mix, change)
    };
    fails_only(&step(0.25), Check::Click);
    passes(&step(0.02));
}

#[test]
#[cfg_attr(coverage, ignore = "many times slower under coverage")]
fn drums_that_are_apart_are_found() {
    let late = |by: f64| {
        let mut mix = good();
        mix.new_map = Map::new(new_from() - by, SECONDS, |_| 1.0);
        ask(&mix)
    };
    for by in [0.055, -0.055] {
        let bad = late(by);
        fails_only(&bad, Check::Drums);
        assert!((figure(&bad, Check::Drums) - 55.0).abs() < 5.0, "{bad}");
    }
    let inside = late(0.032);
    passes(&inside);
    assert!((figure(&inside, Check::Drums) - 32.0).abs() < 5.0, "{inside}");
}

#[test]
#[cfg_attr(coverage, ignore = "many times slower under coverage")]
fn drums_that_run_apart_after_a_good_start_are_found() {
    let mut mix = good();
    // Together at the beginning of the blend and 1.2 % faster: 120 ms apart at its end.
    mix.new.tempo = Some(TEMPO * 1.012);
    let bad = ask(&mix);
    fails_only(&bad, Check::Drums);
}

#[test]
fn two_voices_at_once_are_found() {
    let voices = |old_ends: f64| {
        let mut mix = good();
        mix.old.voice = Some((Voice::Rap, OLD_FROM, OLD_FROM + old_ends, 0.12));
        mix.new.voice = Some((Voice::Rap, new_from() + 12.0, 40.0, 0.12));
        ask(&mix)
    };
    fails_only(&voices(16.0), Check::Voices);
    passes(&voices(12.0));
}

#[test]
#[cfg_attr(coverage, ignore = "many times slower under coverage")]
fn a_cut_inside_a_word_is_found() {
    let cut_at = |place: fn((f64, f64)) -> f64| {
        let mut mix = good();
        mix.old.voice = Some((Voice::Rap, OLD_FROM, 40.0, 0.12));
        // A long word near the middle.
        let word = mix.old.words().into_iter().filter(|w| w.1 - w.0 > 0.3).find(|w| w.0 > OLD_FROM + MIDDLE - 1.0).unwrap();
        (mix.old_gain, mix.new_gain) = cut(mix.old_map.time(place(word)));
        ask(&mix)
    };
    fails_only(&cut_at(|w| (w.0 + w.1) / 2.0), Check::Word);
    passes(&cut_at(|w| w.1 + 0.03));
    passes(&cut_at(|w| w.0 - 0.03));
}

#[test]
fn a_song_that_comes_in_inside_a_word_is_found() {
    let mut mix = good();
    mix.new.voice = Some((Voice::Rap, 0.0, 40.0, 0.12));
    let word = mix.new.words().into_iter().filter(|w| w.1 - w.0 > 0.3).find(|w| w.0 > new_from() + MIDDLE - 1.0).unwrap();
    (mix.old_gain, mix.new_gain) = cut(mix.new_map.time((word.0 + word.1) / 2.0));
    fails_only(&ask(&mix), Check::Word);
}

#[test]
#[cfg_attr(coverage, ignore = "many times slower under coverage")]
fn two_basses_are_found() {
    let handover = |seconds: f64| {
        let mut mix = good();
        (mix.old_gain, mix.new_gain) = blend(seconds);
        ask(&mix)
    };
    fails_only(&handover(8.0), Check::Bass);
    passes(&handover(0.5));
}

#[test]
#[cfg_attr(coverage, ignore = "many times slower under coverage")]
fn notes_that_rub_are_found() {
    let key = |half_tones: i32| {
        let mut mix = good();
        mix.new.key = half_tones;
        ask(&mix)
    };
    fails_only(&key(1), Check::Notes);
    // A fifth higher: the nearest key there is.
    passes(&key(7));
}

#[test]
#[cfg_attr(coverage, ignore = "many times slower under coverage")]
fn an_old_song_that_gets_quiet_by_itself_is_found() {
    let sinks = |decibels: f64| {
        let mut mix = good();
        // Until the blend begins, and it stays there while it should carry the sound.
        mix.old.ending = Ending::Sinks(OLD_FROM + 4.5, decibels);
        // Quieter too, so that its bass does not come in with a jump, which would be another fault.
        mix.new.level = 0.38;
        ask(&mix)
    };
    let bad = sinks(7.5);
    fails_only(&bad, Check::Fading);
    assert!((figure(&bad, Check::Fading) - 7.5).abs() < 1.0, "{bad}");
    passes(&sinks(4.5));
}

#[test]
#[cfg_attr(coverage, ignore = "many times slower under coverage")]
fn a_song_that_is_played_too_fast_is_found() {
    let fast = |speed: f64| {
        let mut mix = good();
        // Slower on the record, so that the beats are together at this speed.
        mix.new.tempo = Some(TEMPO / speed);
        mix.new_map = Map::new(new_from() * speed, SECONDS, move |_| speed);
        ask(&mix)
    };
    let bad = fast(1.08);
    fails_only(&bad, Check::Speed);
    assert!((figure(&bad, Check::Speed) - 8.0).abs() < 0.5, "{bad}");
    let inside = fast(1.045);
    passes(&inside);
    assert!((figure(&inside, Check::Speed) - 4.5).abs() < 0.5, "{inside}");
}

#[test]
#[cfg_attr(coverage, ignore = "many times slower under coverage")]
fn a_song_with_a_voice_is_not_taken_for_a_voice_alone() {
    let fast = |voice: Voice, speed: f64| {
        let mut mix = good();
        mix.new.tempo = Some(TEMPO / speed);
        // Over chords, bass and drums, from the beginning to the end.
        mix.new.voice = Some((voice, 0.0, 48.0, 0.12));
        mix.new_map = Map::new(new_from() * speed, SECONDS, move |_| speed);
        ask(&mix)
    };
    for voice in [Voice::Rap, Voice::Sung] {
        let bad = fast(voice, 1.08);
        assert!(bad.failed().contains(&Check::Speed), "{bad}");
        assert!((figure(&bad, Check::Speed) - 8.0).abs() < 0.5, "{bad}");
        let inside = fast(voice, 1.045);
        assert!(!inside.failed().contains(&Check::Speed), "{inside}");
    }
}

#[test]
#[cfg_attr(coverage, ignore = "many times slower under coverage")]
fn drums_alone_may_be_bent_twice_as_far() {
    // Two songs of drums only, and 2 s in which they cross. Only the line for the speed is asked.
    let fast = |speed: f64, later: f64| {
        let mut mix = good();
        for song in [&mut mix.old, &mut mix.new] { (song.bass, song.chords) = (false, false); }
        mix.new.tempo = Some(TEMPO / speed);
        mix.new_map = Map::new(new_from() * speed, SECONDS, move |t| speed + (later - speed) * ramp(t, 14.0, 18.0));
        let way = |t: f64| ramp(t, 8.0, 10.0) * PI / 2.0;
        mix.old_gain = Box::new(move |t, _| way(t).cos());
        mix.new_gain = Box::new(move |t, _| way(t).sin());
        ask(&mix)
    };
    let inside = fast(1.08, 1.08);
    assert!(!inside.failed().contains(&Check::Speed), "{inside}");
    assert!((figure(&inside, Check::Speed) - 4.0).abs() < 0.3, "{inside}");
    // At its end it is slower again: a song that is 12 % too fast there is not found at all.
    let bad = fast(1.12, 1.08);
    assert!(bad.failed().contains(&Check::Speed), "{bad}");
    assert!((figure(&bad, Check::Speed) - 6.0).abs() < 0.4, "{bad}");
}

#[test]
fn a_sudden_change_of_speed_under_a_voice_is_found() {
    let bend = |from: f64, to: f64| {
        let mut mix = good();
        let speed = move |t: f64| 1.0 + 0.045 * ramp(t, from, to);
        mix.old.voice = Some((Voice::Rap, OLD_FROM, OLD_FROM + 8.0, 0.12));
        mix.old_map = Map::new(OLD_FROM, SECONDS, speed);
        // The new song has the tempo the old one ends up with, on its beat.
        mix.new.tempo = Some(TEMPO * 1.045);
        let bar = 4.0 * BEAT;
        let begins = mix.old_map.time((mix.old_map.place(BLEND.0) / bar).ceil() * bar);
        mix.new_map = Map::new(-begins, SECONDS, |_| 1.0);
        ask(&mix)
    };
    fails_only(&bend(4.0, 4.01), Check::SpeedUnderVoice);
    passes(&bend(1.0, 7.0));
}

/// A recogniser that knows what is said: in the change, and then on the record of the old song.
struct Knows {
    answers: Vec<Vec<Word>>,
    asked: Vec<f64>,
}

impl Recogniser for Knows {
    fn write_down(&mut self, sound: &Take) -> chilpa_chiltuipa_dj_judge::Result<Vec<Word>> {
        self.asked.push(sound.seconds());
        Ok(self.answers.remove(0))
    }
}

#[test]
fn a_voice_that_the_other_song_covers_is_found() {
    let mut mix = good();
    mix.old.voice = Some((Voice::Rap, OLD_FROM, 40.0, 0.12));
    let change = take(mix.render());
    let words: Vec<(f64, String)> = mix.old.words().into_iter().enumerate().map(|(n, w)| ((w.0 + w.1) / 2.0, format!("word{n}"))).collect();
    let said = |time: &dyn Fn(f64) -> f64, heard: &dyn Fn(f64) -> bool| -> Vec<Word> {
        let placed = words.iter().map(|(at, text)| Word { at: time(*at), text: text.clone(), ends: false });
        placed.filter(|w| w.at >= 0.0 && heard(w.at)).collect()
    };
    let ask = |heard: &dyn Fn(f64) -> bool| {
        // The judge keeps 6 s of the record before the change, and no more.
        let record = said(&|at| at - (OLD_FROM - 6.0), &|_| true);
        let mut knows = Knows { answers: vec![said(&|at| mix.old_map.time(at), heard), record], asked: Vec::new() };
        let verdict = judge_with(&change, &self::record(&mix.old), &self::record(&mix.new), &mut knows).unwrap();
        // The new song has no voice, so nobody was asked about it.
        assert!(knows.asked.len() == 2 && (knows.asked[0] - SECONDS).abs() < 0.01, "{:?}", knows.asked);
        verdict
    };
    // Both are heard from about 10.5 s on. Then the new song is so loud that three seconds of words are gone.
    let bad = ask(&|time| !(11.0..14.0).contains(&time));
    fails_only(&bad, Check::Understood);
    assert!((bad.line(Check::Understood).unwrap().at.unwrap() - 11.0).abs() < 1.0, "{bad}");
    // Every third word is missed, and what is lost when the old song has nearly gone is no fault.
    let third = |time: f64| time < 16.5 && words.iter().position(|(at, _)| (mix.old_map.time(*at) - time).abs() < 1e-6).is_none_or(|n| n % 3 != 0);
    let inside = ask(&third);
    passes(&inside);
    assert!(figure(&inside, Check::Understood) > 0.0, "{inside}");
}

#[test]
#[cfg_attr(coverage, ignore = "many times slower under coverage")]
fn a_voice_far_under_the_other_song_is_not_forgotten() {
    // The old song stays at half its loudness under a new one that is 14 dB louder than it is then.
    let mut mix = good();
    mix.old.voice = Some((Voice::Rap, OLD_FROM, 40.0, 0.12));
    (mix.old.level, mix.new.level) = (0.3, 0.75);
    mix.old_gain = Box::new(|t, _| (1.0 - 0.5 * ramp(t, BLEND.0, BLEND.0 + 1.0)) * (1.0 - ramp(t, BLEND.1, BLEND.1 + 1.0)));
    mix.new_gain = Box::new(|t, _| ramp(t, BLEND.0, BLEND.0 + 1.0));
    let record = mix.old.words().into_iter().map(|w| Word { at: (w.0 + w.1) / 2.0 - (OLD_FROM - 6.0), text: "word".into(), ends: false }).filter(|w| w.at >= 0.0).collect();
    // The recogniser hears nothing in the change.
    let mut knows = Knows { answers: vec![Vec::new(), record], asked: Vec::new() };
    let verdict = judge_with(&take(mix.render()), &self::record(&mix.old), &self::record(&mix.new), &mut knows).unwrap();
    assert_eq!(figure(&verdict, Check::Understood), 1.0, "{verdict}");
}

/// A recogniser that knows the words of the change and of both records, and tells them by their length.
struct KnowsAll(Vec<(f64, Vec<Word>)>);

impl Recogniser for KnowsAll {
    fn write_down(&mut self, sound: &Take) -> chilpa_chiltuipa_dj_judge::Result<Vec<Word>> {
        Ok(self.0.iter().find(|a| (a.0 - sound.seconds()).abs() < 0.05).expect("the change or a record").1.clone())
    }
}

#[test]
#[cfg_attr(coverage, ignore = "many times slower under coverage")]
fn a_sentence_that_is_cut_at_a_breath_is_found() {
    // One song goes and the other comes in a moment, always where the singer breathes: no word is cut. Two lines are
    // one sentence, so every second breath is in the middle of one.
    let cut_in = |singer: usize, inside: bool| {
        let mut mix = good();
        let voice = Some((Voice::Rap, if singer == 0 { OLD_FROM } else { 0.0 }, 40.0, 0.12));
        if singer == 0 { mix.old.voice = voice } else { mix.new.voice = voice }
        // Quiet enough that the voice over the whole band does not clip.
        (mix.old.level, mix.new.level) = (0.4, 0.4);
        let (song, map) = if singer == 0 { (&mix.old, &mix.old_map) } else { (&mix.new, &mix.new_map) };
        let words = song.words();
        // The seconds from which to which there is breath behind a line.
        let breaths: Vec<(f64, f64)> = words.windows(2).filter(|w| w[1].0 - w[0].1 > 0.5).map(|w| (w[0].1, w[1].0)).collect();
        let mut said = Vec::new();
        for (n, w) in words.iter().enumerate() {
            let ends = breaths.iter().position(|b| b.0 == w.1).is_some_and(|n| n % 2 == 1);
            said.push(Word { at: (w.0 + w.1) / 2.0, text: format!("word{n}"), ends });
        }
        let (n, breath) = breaths.iter().enumerate().find(|(n, b)| (n % 2 == 0) == inside && map.time(b.0) > MIDDLE - 1.0).unwrap();
        let at = map.time((breath.0 + breath.1) / 2.0);
        println!("singer {singer}, breath {n} at {at:.2} s");
        let in_change = said.iter().map(|w| Word { at: map.time(w.at), ..w.clone() }).filter(|w| w.at > 0.0 && (w.at < at) == (singer == 0)).collect();
        // The judge keeps 6 s of a record before and after the change, and no more.
        let begin = (map.place(0.0) - 6.0).max(0.0);
        let length = (map.place(SECONDS) + 6.0).min(song.seconds) - begin;
        let on_record = said.iter().map(|w| Word { at: w.at - begin, ..w.clone() }).filter(|w| w.at > 0.0).collect();
        (mix.old_gain, mix.new_gain) = cut(at);
        let mut knows = KnowsAll(vec![(SECONDS, in_change), (length, on_record)]);
        let verdict = judge_with(&take(mix.render()), &record(&mix.old), &record(&mix.new), &mut knows).unwrap();
        (verdict, at)
    };
    for singer in [0, 1] {
        let (bad, at) = cut_in(singer, true);
        fails_only(&bad, Check::Sentence);
        assert!(figure(&bad, Check::Sentence) >= 2.0, "{bad}");
        assert!((bad.line(Check::Sentence).unwrap().at.unwrap() - at).abs() < 0.8, "{bad}");
        let (inside, _) = cut_in(singer, false);
        passes(&inside);
        assert_eq!(figure(&inside, Check::Sentence), 0.0, "{inside}");
    }
}

#[test]
fn a_sheet_says_where_to_look_and_is_not_believed() {
    let mut mix = good();
    mix.new_map = Map::new(new_from() - 0.055, SECONDS, |_| 1.0);
    let (change, old, new) = (take(mix.render()), record(&mix.old), record(&mix.new));
    // The sheet says that both songs are beat on beat. They are not.
    let hint = Hint { leave: (OLD_FROM + BLEND.0, OLD_FROM + BLEND.1), enter: 0.0 };
    fails_only(&judge(&change, &old, &new, Some(hint)).unwrap(), Check::Drums);
}

#[test]
fn a_song_that_is_not_in_the_change_is_told() {
    let mix = good();
    let (change, old, new) = (take(mix.render()), record(&mix.old), record(&mix.new));
    let other = Song::new(97.0, 9).record();
    assert_eq!(judge(&change, &other, &new, None), Err(Error::NotThere { song: "old", place: "beginning" }));
    assert_eq!(judge(&change, &old, &other, None), Err(Error::NotThere { song: "new", place: "end" }));
}
