//! Songs that are played faster or slower in a change, as the `speed` points of a sheet say.
mod common;

use chilpa_chiltuipa_dj::{Change, Enter, Kind, Leave, MixSheet, Point, Repeat, Song};
use chilpa_chiltuipa_dj_stream::{render_sheet_with_sources, sheet_from_plan, AudioSource, RenderOptions, RenderReport, Result};
use common::{goertzel_pair, max_step, stereo_sine, CaptureSink, FailingSource, MemSource, SlowSource};

const RATE: u32 = 44_100;

fn p(at: f64, value: f64) -> Point { Point { at, value } }

fn frame(seconds: f64) -> usize { (seconds * f64::from(RATE)).round() as usize * 2 }

/// From `leave` of one song into the beginning of the next, with the speeds of both.
fn change(leave: (f64, f64), leave_speed: Vec<Point>, enter_speed: Vec<Point>) -> Change {
    Change {
        kind: Kind::LongBlend,
        reason: "test".to_string(),
        leave: Leave { begin: leave.0, end: leave.1, gain: vec![], music: vec![], speed: leave_speed },
        enter: Enter { after: 0.0, from: 0.0, gain: vec![], music: vec![], speed: enter_speed },
        bass: None,
        repeats: vec![],
    }
}

fn sheet(changes: Vec<Change>) -> MixSheet { MixSheet::new((0..=changes.len()).map(|n| Song::new(format!("{n}"))).collect(), changes) }

fn render(sheet: &MixSheet, songs: &[Vec<f64>], wrap: impl Fn(usize, MemSource) -> Box<dyn AudioSource>) -> (Vec<f64>, RenderReport) {
    let mut heard = Vec::new();
    let mut open = |n: usize, _: &str| -> Result<Box<dyn AudioSource>> { Ok(wrap(n, MemSource::new(RATE, 2, songs[n].clone()))) };
    let options = RenderOptions { rate: Some(RATE), channels: Some(2), base_dir: None };
    let report = render_sheet_with_sources(sheet, &options, Box::new(CaptureSink(&mut heard)), &mut open).unwrap();
    (heard, report)
}

fn plain(_: usize, song: MemSource) -> Box<dyn AudioSource> { Box::new(song) }

/// A tone in samples as a 24-bit file has them.
fn tone(seconds: f64, hz: f64) -> Vec<f64> {
    stereo_sine(RATE, seconds, hz, 0.3).into_iter().map(|s| (s * 8_388_608.0).round() / 8_388_608.0).collect()
}

/// The new song is 4 % faster for 3 s and back at second 5; the old one leaves over 2 s.
fn blend() -> MixSheet {
    let mut blend = change((4.0, 6.0), vec![], vec![p(0.0, 1.04), p(3.0, 1.04), p(5.0, 1.0)]);
    blend.leave.gain = vec![p(2.0, 0.0)];
    blend.enter.gain = vec![p(0.0, 0.0), p(2.0, 1.0)];
    sheet(vec![blend])
}

#[test]
fn a_faster_song_keeps_its_pitch_and_comes_back_to_its_own_samples() {
    let songs = [tone(7.0, 330.0), tone(14.0, 500.0)];
    let (heard, report) = render(&blend(), &songs, plain);
    assert!(!report.changes[0].fallback_early && report.peak <= 1.0);
    assert!(heard[..frame(4.0)] == songs[0][..frame(4.0)], "the old song changed before the change");
    // While it is faster: the note of the record, and not the one it would have if the record were only turned faster.
    let (own, turned) = goertzel_pair(&heard[frame(6.2)..frame(7.0)], 2, f64::from(RATE), 500.0, 520.0);
    assert!(own > 100.0 * turned, "{own} {turned}");
    // The last seconds are the samples of the file, and 3.0 * 0.04 + 2.0 * 0.02 s are missing.
    assert!(heard[heard.len() - frame(8.0)..] == songs[1][songs[1].len() - frame(8.0)..]);
    let seconds = heard.len() as f64 / 2.0 / f64::from(RATE);
    assert!((seconds - (4.0 + 14.0 - 0.16)).abs() < 0.04, "{seconds}");
    assert!(max_step(&heard, 2, 1, heard.len() / 2) < 0.06);
}

#[test]
fn a_slow_source_gives_the_same_samples() {
    let songs = [tone(7.0, 330.0), tone(9.0, 500.0)];
    let (heard, _) = render(&blend(), &songs, plain);
    for (waits, frames) in [(2, 700), (1, 5_000)] {
        let (slow, _) = render(&blend(), &songs, |_, song| Box::new(SlowSource::new(song, waits, frames)));
        assert!(slow == heard, "{frames} frames at a time");
    }
}

#[test]
fn the_old_song_climbs_and_is_left_at_its_place() {
    // From 1 to 1.1 over 2 s, 2.1 s of the song. Then the next song, which begins at once.
    let mut climb = change((3.0, 5.1), vec![p(2.0, 1.1)], vec![]);
    climb.enter.after = 2.0;
    let songs = [tone(8.0, 330.0), tone(3.0, 500.0)];
    let (heard, _) = render(&sheet(vec![climb]), &songs, plain);
    assert!(heard[..frame(3.0)] == songs[0][..frame(3.0)]);
    assert!(heard[frame(5.0)..] == songs[1][..], "the next song does not come in after 2 s");
}

#[test]
fn a_change_behind_a_change_of_speed_begins_at_its_place() {
    // The second song leaves at second 9 of its file, where a cut to the third one is. Its last beat is repeated.
    let mut cut = change((9.0, 9.0), vec![], vec![]);
    cut.repeats = vec![Repeat { from: 8.5, to: 9.0, at: 0.0, every: 0.5, times: 1, fade: 0.5, without_bass: false }];
    let mut both = blend();
    both.songs.push(Song::new("2"));
    both.changes.push(cut);
    let songs = [tone(7.0, 330.0), tone(14.0, 500.0), vec![0.0; frame(1.0)]];
    let (heard, _) = render(&both, &songs, plain);
    let cut = heard.len() - frame(1.0);
    assert!(heard[cut - frame(2.0)..cut] == songs[1][frame(7.0)..frame(9.0)]);
    // The middle of the piece, away from its soft edges.
    for (h, s) in heard[cut + frame(0.1)..cut + frame(0.4)].iter().zip(&songs[1][frame(8.6)..]) { assert!((h - s / 2.0).abs() < 1e-12); }
}

#[test]
fn a_speed_that_is_kept_lasts_until_the_song_is_gone() {
    // 5 % slower from its first sample to its last.
    let changes = vec![change((2.0, 2.0), vec![], vec![p(0.0, 0.95)]), change((5.7, 5.7), vec![], vec![])];
    let songs = [tone(3.0, 330.0), tone(8.0, 500.0), tone(1.0, 700.0)];
    let (heard, _) = render(&sheet(changes), &songs, plain);
    assert!(heard[frame(8.0)..] == songs[2][..], "the third song does not come in after 2 s and 6 s");
}

#[test]
fn a_song_that_breaks_off_while_it_is_faster_leaves_no_gap() {
    let changes = vec![change((2.0, 2.0), vec![], vec![p(0.0, 1.05), p(6.0, 1.0)]), change((9.0, 9.0), vec![], vec![])];
    let songs = [tone(3.0, 330.0), tone(12.0, 500.0), tone(2.0, 700.0)];
    let (heard, report) = render(&sheet(changes), &songs, |n, song| if n == 1 { Box::new(FailingSource::new(song, 3 * RATE as usize)) } else { Box::new(song) });
    assert!(report.changes[1].fallback_early);
    assert!(common::has_no_long_silence(&heard, 2, 50));
    assert!(max_step(&heard, 2, 1, heard.len() / 2) < 0.08);
}

#[test]
fn six_channels_at_another_speed() {
    let mut heard = Vec::new();
    let songs = [tone(7.0, 330.0), tone(8.0, 500.0)];
    let mut open = |n: usize, _: &str| -> Result<Box<dyn AudioSource>> { Ok(Box::new(MemSource::new(RATE, 2, songs[n].clone()))) };
    let options = RenderOptions { rate: Some(RATE), channels: Some(6), base_dir: None };
    let report = render_sheet_with_sources(&blend(), &options, Box::new(CaptureSink(&mut heard)), &mut open).unwrap();
    assert_eq!((report.channels, heard.len() as u64), (6, report.total_frames * 6));
}

/// What the planner says about the speed of the next song is in the sheet.
#[test]
fn the_speeds_of_the_planner_are_kept() {
    use chilpa_chiltuipa_dj_plan as plan;
    let songs = ["a", "b"].map(|file| plan::SheetSong { file: file.into(), duration: Some(60.0), gain: 1.0 }).to_vec();
    let point = |at, value| plan::Point { at, value };
    let change = plan::Change {
        kind: plan::Kind::BassHandover,
        reason: "The beats fit.".into(),
        leave: plan::Leave { begin: 40.0, end: 48.0, gain: vec![point(8.0, 0.0)] },
        enter: plan::Enter { after: 0.0, from: 0.5, gain: vec![], speed: vec![point(0.0, 1.03), point(8.0, 1.03), point(24.0, 1.0)] },
        bass: Some(4.0),
        repeats: vec![],
    };
    let sheet = sheet_from_plan(&plan::MixSheet { songs, changes: vec![change] });
    sheet.check().unwrap();
    assert_eq!(sheet.changes[0].kind, Kind::BassHandover);
    assert_eq!(sheet.changes[0].enter.speed, [p(0.0, 1.03), p(8.0, 1.03), p(24.0, 1.0)]);
}
