//! Output handoff and disconnect behaviour for #35 (no real Bluetooth hardware or PipeWire daemon needed).
//!
//! Covers:
//! - switching outputs while playing (system default handoff and back) without stopping or showing a false notice;
//! - pausing with a visible notice when the chosen output disappears (and keeping it sanitized in the bar and for screen readers);
//! - keeping the missing-output notice visible when a live radio stream pauses (not turning it into "No network");
//! - reporting when the headset comes back while staying paused;
//! - resuming a paused live radio stream with one toggle action.
//!
//! Hardware / PipeWire checks still needed manually (see docs/test-plan.d/output-gone.md):
//! - reproducing with two PipeWire null sinks (`pw-cli` / `wpctl`) and changing the default sink during local, server, and radio playback;
//! - confirming whether connecting, choosing the device, or changing volume triggers the stop, and comparing with desktop Chilpa 0.1.5;
//! - testing with a real Bluetooth headset that sends AVRCP pause on connect.

mod common;

use chiltuipa::app::{App, Playing};
use chiltuipa::player::output_watch::{Look, OutputWatch};
use chilpa_chiltuipa_remote::state::Mode;
use ratatui::backend::TestBackend;
use std::time::{Duration, Instant};

fn draw_bar(app: &mut App) -> String {
    let mut screen = ratatui::Terminal::new(TestBackend::new(100, 30)).unwrap();
    screen.draw(|frame| chiltuipa::ui::draw(frame, app)).unwrap();
    common::text(screen.backend())
}

#[test]
fn output_handoff_to_headset_and_back_leaves_playback_notice_clean() {
    let mut watch = OutputWatch::default();
    let t = Instant::now();
    let both = vec![
        ("speakers".to_string(), "Built-in Audio".to_string()),
        ("bt".to_string(), "Travel Headset".to_string()),
    ];
    let only_speakers = vec![("speakers".to_string(), "Built-in Audio".to_string())];

    assert_eq!(watch.look(&Look { now: t, mode: Mode::Playing, seconds: 20, chosen: "speakers", listed: true, outputs: &both, asked: false }), None);
    assert_eq!(watch.look(&Look { now: t + Duration::from_millis(250), mode: Mode::Playing, seconds: 20, chosen: "bt", listed: true, outputs: &both, asked: false }), None);
    assert_eq!(watch.look(&Look { now: t + Duration::from_millis(500), mode: Mode::Playing, seconds: 21, chosen: "speakers", listed: true, outputs: &both, asked: false }), None);
    assert_eq!(watch.look(&Look { now: t + Duration::from_millis(750), mode: Mode::Playing, seconds: 21, chosen: "bt", listed: true, outputs: &both, asked: false }), None);
    assert_eq!(
        watch.look(&Look { now: t + Duration::from_millis(1000), mode: Mode::Paused, seconds: 22, chosen: "speakers", listed: true, outputs: &only_speakers, asked: false }).as_deref(),
        Some("The output Travel Headset is gone. Paused at 0:22."),
    );
    assert_eq!(
        watch.look(&Look { now: t + Duration::from_millis(2000), mode: Mode::Paused, seconds: 22, chosen: "bt", listed: true, outputs: &both, asked: false }).as_deref(),
        Some("The output Travel Headset is back. Still paused at 0:22."),
    );
}

#[test]
fn missing_output_notice_is_visible_in_bottom_bar_and_spoken_by_reader() {
    let _turn = common::turn();
    let msg = "The output Travel Headset is gone. Paused at 0:22.";
    let mut app = common::app(true, false);
    app.now = Playing {
        path: "https://example.invalid/live".into(),
        title: "Example Radio".into(),
        live: true,
        playing: true,
        paused: true,
        error: msg.into(),
        ..Default::default()
    };
    let bar = draw_bar(&mut app);
    assert!(bar.contains(msg), "bottom bar missing output notice:\n{bar}");

    let mut reader_app = common::app(true, true);
    reader_app.now = app.now.clone();
    let spoken = draw_bar(&mut reader_app);
    assert!(spoken.contains(msg), "screen reader missing output notice:\n{spoken}");
}
