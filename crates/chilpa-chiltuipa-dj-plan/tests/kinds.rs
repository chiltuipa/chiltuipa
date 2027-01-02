//! Each kind of change where it fits, and the simpler one where a condition is not met.
mod common;
use common::{beats_apart, check, Made, FIRST};
use chilpa_chiltuipa_dj_plan::*;

fn between(old: &Song, new: &Song, history: &[Kind]) -> Plan {
    let set = plan(&[old.clone(), new.clone()], history);
    let plan = set.plans[0].clone();
    check(old, new, &plan.change, 0.0, 0.0);
    assert_eq!(plan.change.reason.split(". Another").next().unwrap().trim_end_matches('.'), plan.why.to_string().trim_end_matches('.'));
    plan
}

fn old() -> Made { Made::default() }
fn new() -> Made { Made { id: 2, bpm: 122.0, ..Made::default() } }

/// All that fits, best first: each kind that was taken is forbidden by the history the next time.
fn kinds(old: &Song, new: &Song) -> Vec<Kind> {
    let mut found = Vec::new();
    for last in [None, Some(Kind::LongBlend), Some(Kind::BassHandover), Some(Kind::CleanCut), Some(Kind::EchoAndDrop), Some(Kind::HalfOrDouble)] {
        let kind = between(old, new, last.as_slice()).change.kind;
        if !found.contains(&kind) { found.push(kind); }
    }
    found
}

#[test]
fn close_tempos_and_the_same_notes_play_together() {
    let (old, new) = (old().song(), new().song());
    let plan = between(&old, &new, &[]);
    assert!(matches!(plan.why, Reason::TogetherFor { .. }), "{plan:?}");
    assert!((plan.change.enter.speed[0].value - 122.0f64.recip() * 120.0).abs() < 0.04);
    let apart = beats_apart(&old, &new, &plan.change);
    assert!(apart.len() >= 16 && apart.iter().all(|a| *a < BEATS_APART), "{apart:?}");
    // The same kind does not come twice in a row.
    assert_ne!(between(&old, &new, &[plan.change.kind]).change.kind, plan.change.kind);
}

/// Both songs change between C and D flat with each bar: by the mean their notes are the same at any bar.
#[test]
fn two_songs_blend_where_their_chords_meet() {
    let chords = |made: Made, first: usize| {
        let mut song = made.song();
        let bar = |n: usize| {
            let root = (n + first) % 2;
            let strength = std::array::from_fn(|note| if [0, 4, 7].contains(&((note + 12 - root) % 12)) { 1.0 } else { 0.1 });
            Chroma { from: FIRST + n as f64 * made.bar(), to: FIRST + (n + 1) as f64 * made.bar(), strength, certainty: 0.9 }
        };
        song.notes.notes = Some((0..(made.last() / made.bar()) as usize).map(bar).collect());
        song
    };
    for first in [0, 1] {
        let (old, new) = (chords(old(), 0), chords(new(), first));
        let changes = [None, Some(Kind::CleanCut), Some(Kind::BassHandover), Some(Kind::LongBlend)].map(|last| between(&old, &new, last.as_slice()).change);
        let blends: Vec<&Change> = changes.iter().filter(|c| matches!(c.kind, Kind::LongBlend | Kind::BassHandover)).collect();
        assert!(!blends.is_empty(), "{changes:?}");
        for change in blends {
            let bar = ((change.leave.begin - FIRST) / Made::default().bar()).round() as usize;
            assert_eq!(bar % 2, first, "C over D flat: {change:?}");
            let rubs = rub(&old.notes, &new.notes, change, f64::MAX).unwrap();
            assert!(rubs <= NOTES_RUB, "{rubs}");
        }
    }
    // One bar of the next song in three: no bar of the old one fits them all.
    let (old, mut new) = (chords(old(), 0), chords(new(), 0));
    for (n, piece) in new.notes.notes.iter_mut().flatten().enumerate() {
        let root = n / 3 % 2;
        piece.strength = std::array::from_fn(|note| if [0, 4, 7].contains(&((note + 12 - root) % 12)) { 1.0 } else { 0.1 });
    }
    let found = kinds(&old, &new);
    assert!(!found.iter().any(|k| matches!(k, Kind::LongBlend | Kind::BassHandover)), "{found:?}");
}

#[test]
fn twice_the_tempo_counts_as_the_same() {
    for (one, two) in [(160.0, 80.0), (80.0, 160.0), (158.0, 80.0)] {
        let (old, new) = (Made { bpm: one, ..old() }.song(), Made { bpm: two, ..new() }.song());
        assert!(kinds(&old, &new).contains(&Kind::HalfOrDouble), "{one} to {two}");
    }
}

#[test]
fn a_live_drummer_is_not_matched() {
    let (mut old, new) = (old().song(), new().song());
    for (n, beat) in old.notes.beats.iter_mut().flatten().enumerate() { beat.time += if n % 3 == 0 { 0.035 } else { 0.0 }; }
    let found = kinds(&old, &new);
    assert!(!found.iter().any(|k| matches!(k, Kind::LongBlend | Kind::BassHandover | Kind::HalfOrDouble)), "{found:?}");
}

#[test]
fn beats_are_laid_over_each_other_only_where_the_whole_stretch_is_sure() {
    let together = |old: &Song, new: &Song| kinds(old, new).iter().any(|k| matches!(k, Kind::LongBlend | Kind::BassHandover | Kind::HalfOrDouble));
    let (sure, other) = (old().song(), new().song());
    assert!(together(&sure, &other));
    // Every beat claims 0.9 as before; only the stretches change.
    let but = |song: &Song, change: fn(&mut Option<Vec<Stretch>>)| {
        let mut song = song.clone();
        change(&mut song.notes.stretches);
        song
    };
    for change in [
        |s: &mut Option<Vec<Stretch>>| *s = None,
        |s: &mut Option<Vec<Stretch>>| *s = Some(Vec::new()),
        |s: &mut Option<Vec<Stretch>>| s.iter_mut().flatten().for_each(|s| s.certainty = 0.89),
        // One in 8 s is sure, and it is over before the next one begins: four bars and the beat after them are longer.
        |s: &mut Option<Vec<Stretch>>| s.iter_mut().flatten().for_each(|s| s.certainty = if s.from % 8.0 < 7.6 { 0.5 } else { 0.95 }),
    ] {
        assert!(!together(&but(&sure, change), &other), "the old song");
        assert!(!together(&sure, &but(&other, change)), "the new song");
    }
    // The first two stretches are enough for four bars; what is doubtful later in the song is no matter.
    let early = but(&other, |s| s.iter_mut().flatten().for_each(|s| s.certainty = if s.from < 1.0 { 0.9 } else { 0.1 }));
    assert!(together(&sure, &early));
}

#[test]
fn far_tempos_echo_and_drop() {
    let (old, new) = (Made { after_voice: 0, ..old() }.song(), Made { bpm: 90.0, key: 6, ..new() }.song());
    let plan = between(&old, &new, &[]);
    assert_eq!(plan.change.kind, Kind::EchoAndDrop, "{plan:?}");
    let echo = plan.change.repeats[0];
    // The beat of the next song is 0.667 s: too long a pause behind a piece of 0.5 s, so it comes twice in each.
    assert!((echo.to - echo.from - 0.5).abs() < 1e-6 && (echo.every - 1.0 / 3.0).abs() < 1e-6, "{echo:?}");
    assert!((echo.fade.powi(2) - 0.62).abs() < 1e-9 && echo.times == 16 && echo.without_bass);
    // One bar of the next song later, right after a line, on the first beat of a bar.
    assert!((plan.change.enter.after - 8.0 / 3.0).abs() < 1e-6);
    let cut = plan.change.leave.end;
    assert!(old.notes.voices.iter().flatten().any(|v| (0.0..0.5).contains(&(cut - v.to))));
    assert!(old.notes.beats.iter().flatten().any(|b| b.place == 1 && b.time == cut));
    // Rare: not when one of the last two changes was showy.
    for before in [[Kind::EchoAndDrop, Kind::LastHit], [Kind::HalfOrDouble, Kind::Fade], [Kind::Fade, Kind::EchoAndDrop]] {
        let plan = between(&old, &new, &before);
        assert_eq!((plan.change.kind, plan.why, plan.between), (Kind::Fade, Reason::JustUsed, false));
    }
}

#[test]
fn the_echo_has_the_tempo_of_the_next_song() {
    // The tempo of the next song, how often the piece of 0.5 s comes in one of its beats.
    for (bpm, often) in [(132.0, 1), (110.0, 1), (150.0, 1), (90.0, 2), (75.0, 2)] {
        let (old, new) = (Made { after_voice: 0, ..old() }.song(), Made { bpm, key: 6, ..new() }.song());
        let change = between(&old, &new, &[]).change;
        assert_eq!(change.kind, Kind::EchoAndDrop, "{bpm}");
        let (echo, beat) = (change.repeats[0], 60.0 / bpm);
        assert!((echo.every * f64::from(often) - beat).abs() < 1e-6 && echo.times == 8 * often, "{bpm}: {echo:?}");
        // The first beat of the next song falls on a time of the echo.
        let times = change.enter.after / echo.every;
        assert!((times - times.round()).abs() < 1e-5 && times.round() as u32 == 4 * often, "{bpm}: {times}");
    }
}

/// Judged rough by ear: 5 % apart and notes that do not fit.
#[test]
fn a_clean_cut_needs_the_tempo_or_the_notes() {
    let cut = |bpm, key| {
        let old = Made { after_voice: 0, ..old() }.song();
        // It sings at once, so the two cannot play together.
        let new = Made { bpm, key, before_voice: 0, ..new() }.song();
        kinds(&old, &new).contains(&Kind::CleanCut)
    };
    assert!(cut(120.0, 0) && cut(122.0, 6) && cut(126.0, 0));
    assert!(!cut(126.0, 6));
}

#[test]
fn an_ending_worth_hearing_is_played() {
    for ending in [EndingKind::Hit, EndingKind::LongChord] {
        let made = Made { ending, ..old() };
        let plan = between(&made.song(), &new().song(), &[Kind::LastHit]);
        assert_eq!(plan.change.kind, Kind::LastHit);
        assert_eq!(plan.change.leave.end, made.last());
        assert!(plan.change.leave.gain.is_empty());
        if ending == EndingKind::Hit {
            assert_eq!(plan.why, Reason::LastHit);
            assert!((plan.change.leave.begin - made.stroke()).abs() < 1e-6, "{plan:?}");
        } else {
            assert_eq!(plan.why, Reason::LastChord);
            assert!(plan.change.leave.begin > made.stroke() + 2.0 && plan.change.leave.begin < made.last());
        }
    }
}

#[test]
fn a_short_breath_when_the_notes_clash() {
    let made = Made { ending: EndingKind::Hit, ..old() };
    let mut clash = Made { key: 6, ..new() }.song();
    let plan = between(&made.song(), &clash, &[]);
    assert_eq!(plan.why, Reason::Breath);
    assert!((plan.change.leave.begin - made.last() - BREATH).abs() < 1e-9 && plan.change.enter.after == 0.0);
    // The file is over too soon for a breath: what there is of a pause, and no word of a breath.
    for rest in [0.0, 0.2] {
        let mut short = made.song();
        short.length = made.last() + rest;
        let plan = between(&short, &clash, &[]);
        assert_eq!((plan.why, plan.change.leave.begin), (Reason::PlayedOut, short.length));
    }
    // Unknown notes do not clash.
    clash.notes.notes = None;
    assert_eq!(between(&made.song(), &clash, &[]).why, Reason::LastHit);
}

#[test]
fn a_soft_beginning_is_not_covered() {
    let made = Made { ending: EndingKind::Hit, ..old() };
    let mut soft = Made { bare_bars: 2, ..new() }.song();
    for level in soft.notes.level.iter_mut().flatten().take(40) { *level -= 8.0; }
    let hit = between(&made.song(), &soft, &[]);
    assert_eq!((hit.why, hit.change.leave.begin), (Reason::PlayedOut, made.last()));
    let fade = between(&Made { after_voice: 0, ..old() }.song(), &soft, &[]);
    assert_eq!(fade.change.kind, Kind::Fade);
    assert!((fade.change.enter.after - (fade.change.leave.end - fade.change.leave.begin)).abs() < 1e-9);
}

/// The old song plays over the bare beginning, and is gone when the drums come in.
#[test]
fn a_bare_beginning_lies_under_the_end() {
    let next = Made { bare_bars: 4, bpm: 100.0, ..new() };
    let bare = 4.0 * next.bar();
    for ending in [EndingKind::Cut, EndingKind::Hit, EndingKind::LongChord] {
        let made = Made { ending, ..old() };
        let plan = between(&made.song(), &next.song(), &[]);
        assert_eq!(plan.why, Reason::BareBeginning { seconds: bare }, "{ending:?}");
        let drums = plan.change.leave.begin + bare;
        if ending == EndingKind::Cut {
            assert!((plan.change.leave.end - drums).abs() < 1e-6);
        } else {
            assert!((drums - made.stroke()).abs() < 1e-6 && plan.change.leave.end == made.last());
        }
    }
    // Not when the notes do not fit.
    let other = Made { key: 6, ..next };
    assert!(!matches!(between(&old().song(), &other.song(), &[]).why, Reason::BareBeginning { .. }));
}

/// Drums from the first sound on, a little quieter than the loud parts, whose place in the bar is not known: not in the
/// whole song, or only at its beginning. That is no bare beginning, and nothing may be laid over it as if it were one.
#[test]
fn drums_whose_first_beat_is_not_known_are_no_bare_beginning() {
    for unknown in [usize::MAX, 16] {
        let mut next = new().song();
        for level in next.notes.level.iter_mut().flatten().take(150) { *level -= 5.0; }
        for beat in next.notes.beats.iter_mut().flatten().take(unknown) { (beat.place, beat.certainty) = (0, 0.8); }
        for last in [None, Some(Kind::CleanCut), Some(Kind::BassHandover), Some(Kind::EchoAndDrop)] {
            let plan = between(&old().song(), &next, last.as_slice());
            assert!(!matches!(plan.why, Reason::BareBeginning { .. }), "{unknown}, {last:?}: {plan:?}");
        }
    }
}

#[test]
fn a_song_that_fades_out_does_it_by_itself() {
    let made = Made { ending: EndingKind::Fade, after_voice: 0, ..old() };
    let plan = between(&made.song(), &Made { bpm: 90.0, key: 6, ..new() }.song(), &[Kind::EchoAndDrop]);
    assert_eq!((plan.change.kind, plan.why), (Kind::Fade, Reason::FadesByItself));
    assert!(plan.change.leave.begin > made.last() - 11.0 && plan.change.enter.after == 0.0, "{plan:?}");
}

#[test]
fn an_album_stays_joined_and_some_music_is_left_alone() {
    let (mut one, mut two) = (old().song(), Made { loudness: -20.0, ..new() }.song());
    one.album = Some(Place { album: 5, number: 3 });
    two.album = Some(Place { album: 5, number: 4 });
    let set = plan(&[one.clone(), two.clone()], &[]);
    let change = &set.sheet.changes[0];
    assert_eq!((change.kind, change.leave.begin, change.leave.end, change.enter.from), (Kind::Joined, one.length, one.length, 0.0));
    assert_eq!(set.sheet.songs[0].gain, set.sheet.songs[1].gain);
    // Another order is not the record.
    assert_ne!(between(&two, &one, &[]).change.kind, Kind::Joined);
    two.album = None;
    two.as_is = true;
    assert_eq!(between(&one, &two, &[]).why, Reason::AsItIs);
    assert_eq!(between(&two, &one, &[]).change.leave.end, two.length);
}

#[test]
fn a_song_gets_its_time() {
    let next = new().song();
    // Without knowing the voices nothing is cut away.
    let mut unknown = old().song();
    unknown.notes.voices = None;
    assert!(between(&unknown, &next, &[]).change.leave.end >= old().last() - 0.01);
    // Two minutes: played to its end.
    let short = Made { seconds: 120.0, ..old() };
    assert!(between(&short.song(), &next, &[]).change.leave.end >= short.last() - 0.01);
    // The long outro is not all cut away.
    let long = Made { seconds: 400.0, after_voice: 80, ..old() };
    assert!(between(&long.song(), &next, &[]).change.leave.end >= long.last() - LOST_MOST);
}

#[test]
fn it_says_when_nothing_fits() {
    // Both known, far tempos, clashing notes, no line shortly before the end, and no strong start.
    let old = Made { after_voice: 40, ..old() }.song();
    let new = Made { bpm: 93.0, key: 6, bare_bars: 1, before_voice: 0, ..new() }.song();
    let plan = between(&old, &new, &[]);
    assert_eq!((plan.why, plan.between), (Reason::NothingFits, true));
    assert!(plan.change.reason.ends_with("Another song in between would fit better."));
}

#[test]
fn songs_come_to_one_loudness() {
    let songs = [-8.0, -12.0, -30.0].map(|loudness| Made { loudness, ..old() }.song());
    let gains: Vec<f64> = plan(&songs, &[]).sheet.songs.iter().map(|s| s.gain).collect();
    assert!((gains[0] - 10f64.powf(-0.5)).abs() < 1e-9 && (gains[1] / gains[0] - 10f64.powf(0.2)).abs() < 1e-9);
    // Never raised: it could clip.
    assert_eq!(gains[2], 1.0);
    // The whole file, its silence at the start left out.
    assert_eq!(plan(&songs, &[]).sheet.changes[0].enter.from, FIRST);
}

#[test]
fn fade_and_last_hit_do_not_wait_in_near_silence() {
    let mut soft = Made { bare_bars: 2, ..new() }.song();
    for level in soft.notes.level.iter_mut().flatten().take(40) { *level -= 8.0; }
    let tail_drop = 216.0;
    for ending in [EndingKind::Fade, EndingKind::Hit] {
        let mut song = Made { ending, after_voice: 0, ..old() }.song();
        if ending == EndingKind::Fade {
            // Avoid a line ending after the audible sound so only the -55 LUFS tail remains.
            song.notes.voices = Some(vec![Voice { from: 10.0, to: 180.0, certainty: 0.9 }]);
        }
        for (i, level) in song.notes.level.iter_mut().flatten().enumerate() {
            let at = i as f64 * LEVEL_SECONDS;
            if (tail_drop..=219.5).contains(&at) { *level = -55.0; }
        }
        let plan = between(&song, &soft, &[]);
        if ending == EndingKind::Fade {
            assert_eq!(plan.change.kind, Kind::Fade);
            assert!(plan.change.leave.end <= tail_drop + 0.2, "fade waited in near silence: {plan:?}");
            assert!((plan.change.enter.after - (plan.change.leave.end - plan.change.leave.begin)).abs() < 1e-9);
        } else {
            assert_eq!((plan.change.kind, plan.why), (Kind::LastHit, Reason::PlayedOut));
            assert!(plan.change.leave.begin <= tail_drop + 0.2, "last hit waited in near silence: {plan:?}");
            assert_eq!(plan.change.leave.end, song.notes.marks.last_sound.unwrap().time);
        }
    }
}

#[test]
fn quiet_songs_keep_their_soft_coda() {
    let mut soft = Made { bare_bars: 2, ..new() }.song();
    for level in soft.notes.level.iter_mut().flatten().take(40) { *level -= 8.0; }
    let mut song = Made { ending: EndingKind::Hit, loudness: -24.0, ..old() }.song();
    // -54 LUFS is only 30 dB below a quiet -24 LUFS song, so it stays audible and is not skipped.
    for (i, level) in song.notes.level.iter_mut().flatten().enumerate() {
        let at = i as f64 * LEVEL_SECONDS;
        if (216.0..=219.5).contains(&at) { *level = -54.0; }
    }
    let plan = between(&song, &soft, &[]);
    assert_eq!((plan.change.kind, plan.why), (Kind::LastHit, Reason::PlayedOut));
    assert_eq!(plan.change.leave.begin, song.notes.marks.last_sound.unwrap().time);
}

#[test]
fn fade_keeps_last_sound_when_quiet_stretch_is_long() {
    let mut song = Made { ending: EndingKind::Cut, ..old() }.song();
    let last = song.notes.marks.last_sound.unwrap().time;
    song.notes.voices = None;
    for (i, level) in song.notes.level.iter_mut().flatten().enumerate() {
        let at = i as f64 * LEVEL_SECONDS;
        if (140.0..=last).contains(&at) { *level = -55.0; }
    }
    let plan = between(&song, &new().song(), &[]);
    assert_eq!(plan.change.kind, Kind::Fade);
    // `audible_end` keeps `last_sound` rather than cutting back to 140 s; `fades_from` then starts 20 s earlier and fades 4 s, as on `main`.
    assert!(plan.change.leave.end >= last - 20.0, "fade cut far past the quiet tail limit: {plan:?}");
}

#[test]
fn fade_keeps_last_sound_when_level_list_is_short() {
    let mut song = Made { ending: EndingKind::Cut, ..old() }.song();
    song.notes.voices = None;
    if let Some(level) = song.notes.level.as_mut() { level.truncate(1000); }
    let plan = between(&song, &new().song(), &[]);
    assert_eq!(plan.change.kind, Kind::Fade);
    assert_eq!(plan.change.leave.end, song.notes.marks.last_sound.unwrap().time);
}

#[test]
fn fade_waits_for_voice_ending_past_last_sound() {
    let mut soft = Made { bare_bars: 2, ..new() }.song();
    for level in soft.notes.level.iter_mut().flatten().take(40) { *level -= 8.0; }
    for ending in [EndingKind::Cut, EndingKind::Fade] {
        let mut song = Made { ending, ..old() }.song();
        let last = song.notes.marks.last_sound.unwrap().time;
        song.notes.voices = Some(vec![Voice { from: 210.0, to: last + 0.1, certainty: 0.9 }]);
        for (i, level) in song.notes.level.iter_mut().flatten().enumerate() {
            let at = i as f64 * LEVEL_SECONDS;
            if (216.0..=last).contains(&at) { *level = -55.0; }
        }
        let plan = between(&song, &soft, &[]);
        assert_eq!(plan.change.kind, Kind::Fade);
        assert_eq!(plan.change.leave.end, last, "{ending:?}: {plan:?}");
    }
}

#[test]
fn last_hit_with_voice_after_stroke_stops_at_near_silence() {
    let mut song = Made { ending: EndingKind::Hit, seconds: 217.0, ..old() }.song();
    let last = 216.0;
    song.notes.marks.last_sound = Some(Mark { time: last, certainty: 0.9 });
    // Put a clear last stroke at 210 s, voice ending at 211 s, audible tail ending at 212 s, near silence to 216 s.
    let stroke = 210.0;
    song.notes.beats = Some(vec![Beat { time: stroke, place: 1, certainty: 0.9 }]);
    song.notes.voices = Some(vec![Voice { from: 209.0, to: 211.0, certainty: 0.9 }]);
    for (i, level) in song.notes.level.iter_mut().flatten().enumerate() {
        let at = i as f64 * LEVEL_SECONDS;
        if at >= 209.5 && at < stroke { *level = -24.0; }
        else if at >= stroke && at < 212.0 { *level = -9.0; }
        else if at >= 212.0 && at <= last { *level = -55.0; }
    }
    let plan = between(&song, &new().song(), &[]);
    assert_eq!((plan.change.kind, plan.why), (Kind::LastHit, Reason::PlayedOut));
    assert!((plan.change.leave.begin - 212.0).abs() < 0.2, "expected entry at audible end: {plan:?}");
    assert_eq!(plan.change.leave.end, last);

    // If the voice continues past near silence, wait for the voice rather than cutting it.
    song.notes.voices = Some(vec![Voice { from: 209.0, to: 213.5, certainty: 0.9 }]);
    let plan = between(&song, &new().song(), &[]);
    assert_eq!((plan.change.kind, plan.why), (Kind::LastHit, Reason::PlayedOut));
    assert!((plan.change.leave.begin - 213.5).abs() < 1e-9, "expected entry after voice end: {plan:?}");
    assert_eq!(plan.change.leave.end, last);
}

#[test]
fn last_chord_does_not_wait_in_near_silence() {
    let mut song = Made { ending: EndingKind::LongChord, seconds: 215.0, ..old() }.song();
    let last = 214.0;
    let stroke = 200.0;
    song.notes.marks.last_sound = Some(Mark { time: last, certainty: 0.9 });
    song.notes.beats = Some(vec![Beat { time: stroke, place: 1, certainty: 0.9 }]);
    song.notes.voices = Some(vec![Voice { from: 10.0, to: 180.0, certainty: 0.9 }]);
    for (i, level) in song.notes.level.iter_mut().flatten().enumerate() {
        let at = i as f64 * LEVEL_SECONDS;
        if at >= 199.5 && at < stroke { *level = -24.0; }
        else if at >= stroke && at < 204.0 { *level = -9.0; }
        else if at >= 204.0 && at <= last { *level = -55.0; }
    }
    let plan = between(&song, &new().song(), &[]);
    assert_eq!((plan.change.kind, plan.why), (Kind::LastHit, Reason::LastChord));
    assert!((plan.change.leave.begin - 202.0).abs() < 0.2, "expected middle of stroke and audible end: {plan:?}");
    assert_eq!(plan.change.leave.end, last);
}
