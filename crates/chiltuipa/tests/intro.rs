//! First-start animation tests (#306): fixed clock frames at 0, 0.4, 0.8, 1.2, 1.5 s,
//! Kitty single-upload guarantee, empty/no-cover libraries, 40 & 200 columns,
//! resize, key/mouse interruption, exclusions, and :intro / :intro NAME.

mod common;

use chiltuipa::app::App;
use chiltuipa::art::Kind;
use chiltuipa::cells::{Depth, Shapes};
use chiltuipa::config::Config;
use chiltuipa::intro::{current_release, line_for, reduced_motion_in, slow_line_in, CHANGES_URL};
use chiltuipa::whole::Whole;
use common::{app, turn_with};
use crossterm::event::{KeyCode, KeyEvent, KeyModifiers, MouseButton, MouseEvent, MouseEventKind};
use ratatui::buffer::Buffer;
use ratatui::{backend::CrosstermBackend, backend::TestBackend, layout::Rect, style::Color, Terminal, TerminalOptions, Viewport};
use ratatui_image::picker::{Picker, ProtocolType};
use std::path::Path;
use std::sync::Mutex;
use std::time::{Duration, Instant};

static SERIAL: Mutex<()> = Mutex::new(());

fn covered(root: &Path) {
    for n in 1..=6u8 {
        let artist = format!("Intro Artist {n}");
        let folder = root.join(&artist).join(format!("Sharpen Album {n}"));
        std::fs::create_dir_all(&folder).unwrap();
        image::RgbImage::from_fn(240, 240, |x, y| {
            let r = if (x + y) % 40 < 20 { 220u8 } else { 30u8 };
            let g = (n * 35) % 240 + 15;
            let b = ((x * 2) % 200) as u8 + 40;
            image::Rgb([r, g, b])
        })
        .save(folder.join("cover.png"))
        .unwrap();
        common::tiny_wav(
            &folder.join("1 Tone.wav"),
            &[
                ("TIT2", "Tone"),
                ("TPE1", &artist),
                ("TPE2", &artist),
                ("TALB", &format!("Sharpen Album {n}")),
                ("TRCK", "1"),
            ],
        );
    }
}

struct EnvRestore(Vec<(&'static str, Option<std::ffi::OsString>)>);

impl EnvRestore {
    fn save(keys: &[&'static str]) -> Self {
        EnvRestore(keys.iter().map(|k| (*k, std::env::var_os(k))).collect())
    }
}

impl Drop for EnvRestore {
    fn drop(&mut self) {
        for (k, v) in self.0.drain(..) {
            match v {
                Some(val) => std::env::set_var(k, val),
                None => std::env::remove_var(k),
            }
        }
    }
}

fn wait_home_ready(app: &mut App) {
    let until = Instant::now() + Duration::from_secs(10);
    while Instant::now() < until {
        app.tick();
        if !app.busy() {
            return;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    panic!("app stayed busy");
}

/// Holds the animation at its start while covers load: a slow machine needs longer for them than the animation lasts.
fn hold_clock(app: &mut App) {
    if app.intro.as_ref().is_some_and(|p| p.fixed.is_none()) {
        app.intro_at(Duration::ZERO);
    }
}

fn draw_test(app: &mut App, width: u16, height: u16) -> Buffer {
    let mut screen = Terminal::new(TestBackend::new(width, height)).unwrap();
    screen.draw(|frame| chiltuipa::ui::draw(frame, app)).unwrap();
    screen.backend().buffer().clone()
}

fn wait_previews_and_draw(app: &mut App, width: u16, height: u16) -> Buffer {
    let until = Instant::now() + Duration::from_secs(10);
    loop {
        app.tick();
        let buf = draw_test(app, width, height);
        hold_clock(app);
        if !app.gallery.waiting() {
            return buf;
        }
        assert!(Instant::now() < until, "gallery previews never finished");
        std::thread::sleep(Duration::from_millis(10));
    }
}

fn cells_app(home_config: &str) -> App {
    std::fs::write(Config::path().expect("config path"), home_config).unwrap();
    let mut app = app(true, true);
    app.gallery.renew(Kind::Cells { shapes: Shapes::Quadrants, depth: Depth::True, cell: (10, 20) });
    app.terminal.art = app.gallery.kind().clone();
    app.terminal.colors = Some(Depth::True);
    app.terminal.dark = true;
    wait_home_ready(&mut app);
    app
}

fn buffer_text(buf: &Buffer) -> String {
    let mut out = String::new();
    for y in 0..buf.area.height {
        for x in 0..buf.area.width {
            out.push_str(buf[(x, y)].symbol());
        }
        out.push('\n');
    }
    out
}

#[test]
fn sharpen_steps_progress_at_fixed_clock_and_release_no_memory_afterwards() {
    let _g = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    let _turn = turn_with(covered);
    let mut app = cells_app("ui.home.discover = off\n");
    app.arm_intro(false);
    assert!(app.intro_armed);

    // Draw once to transition armed -> playing and start single-decode previews.
    let f0 = wait_previews_and_draw(&mut app, 120, 34);
    assert!(app.intro.is_some(), "animation starts on first home shelves draw");
    assert_eq!(Config::load().intro_seen, "0.5.0");
    assert!(buffer_text(&f0).contains("New in 0.5.0: :q closes the window, chiltuipa keeps running in the background. :qa ends it."), "release line should be shown");
    assert!(buffer_text(&f0).contains("https://github.co"));
    let wide = draw_test(&mut app, 200, 34);
    assert!(buffer_text(&wide).contains(CHANGES_URL), "full changes URL visible at 200 cols");

    // Frame at 0.0 s: grey characters only inside cover slots.
    app.intro_at(Duration::from_millis(0));
    let buf_0 = draw_test(&mut app, 120, 34);

    // Frame at 0.4 s: coloured characters in cover slots.
    app.intro_at(Duration::from_millis(400));
    let buf_400 = draw_test(&mut app, 120, 34);
    assert_ne!(buf_0, buf_400, "0.4 s frame differs from 0.0 s");

    // Frame at 0.8 s: coarse blocks.
    app.intro_at(Duration::from_millis(800));
    let buf_800 = draw_test(&mut app, 120, 34);
    assert_ne!(buf_400, buf_800, "0.8 s frame differs from 0.4 s");

    // Frame at 1.2 s: finer blocks.
    app.intro_at(Duration::from_millis(1200));
    let buf_1200 = draw_test(&mut app, 120, 34);
    assert_ne!(buf_800, buf_1200, "1.2 s frame differs from 0.8 s");

    // In 0.0 s every animated cover cell uses grey fg (168,168,168); in 0.4 s the same characters appear in cover colours.
    let mut saw_grey = false;
    let mut saw_coloured_char = false;
    for y in 2..28u16 {
        for x in 2..118u16 {
            let c0 = &buf_0[(x, y)];
            let c1 = &buf_400[(x, y)];
            if c0.fg == Color::Rgb(168, 168, 168) && " .+*#@".contains(c0.symbol()) {
                assert_eq!(c0.symbol(), c1.symbol(), "0.4 s step keeps the same character at ({x},{y})");
                if c0.symbol() != " " {
                    saw_grey = true;
                }
            }
            if matches!(c1.fg, Color::Rgb(r, g, b) if !(r == g && g == b)) && " .+*#@".contains(c1.symbol()) {
                saw_coloured_char = true;
            }
        }
    }
    assert!(saw_grey, "expected grey ramp characters at 0.0 s");
    assert!(saw_coloured_char, "expected coloured characters at 0.4 s");

    // Frame at 1.5 s: animation ends, temporary preview state dropped, exact real page drawn.
    app.intro_at(Duration::from_millis(1500));
    assert!(app.intro.is_none(), "animation finished at 1.5 s");
    let buf_1500 = draw_test(&mut app, 120, 34);
    assert_ne!(buf_1200, buf_1500, "1.5 s real page differs from 1.2 s");

    let text = buffer_text(&buf_1500);
    assert!(text.contains("New in 0.5.0"), "release line stays visible after 1.5 s until input");

    // Press a key: release line clears and settled page has the exact same covers (no leftover preview).
    app.key(KeyEvent::new(KeyCode::Char('l'), KeyModifiers::NONE));
    assert!(app.intro_line.is_empty());
    app.key(KeyEvent::new(KeyCode::Char('h'), KeyModifiers::NONE));
    let settled = draw_test(&mut app, 120, 34);
    assert_eq!(buf_1500.area, settled.area);
    for y in 0..24u16 {
        for x in 0..120u16 {
            assert_eq!(buf_1500[(x, y)], settled[(x, y)], "cover/body cell at ({x},{y}) at 1.5 s matches real page");
        }
    }
}

#[derive(Default)]
struct KittyGlass {
    commands: Vec<String>,
}

impl KittyGlass {
    fn take(&mut self, bytes: &[u8]) {
        let text = std::str::from_utf8(bytes).expect("utf-8");
        let mut rest = text;
        while let Some(pos) = rest.find("\x1b_") {
            let after = &rest[pos + 2..];
            let end = after.find("\x1b\\").expect("terminated kitty command");
            self.commands.push(after[..end].to_string());
            rest = &after[end + 2..];
        }
    }

    fn uploads(&self) -> Vec<String> {
        let key = |command: &str, name: &str| {
            command
                .split(';')
                .next()
                .unwrap_or("")
                .trim_start_matches('G')
                .split(',')
                .find_map(|k| k.strip_prefix(name).map(str::to_string))
        };
        self.commands
            .iter()
            .filter(|c| key(c, "a=").is_some_and(|a| a.eq_ignore_ascii_case("t")))
            .filter_map(|c| key(c, "i="))
            .collect()
    }
}

#[test]
fn kitty_sends_zero_pictures_during_steps_and_uploads_each_cover_once_at_1_5s() {
    let _g = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    let _turn = turn_with(covered);
    std::fs::write(Config::path().expect("config path"), "ui.home.discover = off\n").unwrap();
    let mut app = app(true, true);
    let mut picker = Picker::halfblocks();
    picker.set_protocol_type(ProtocolType::Kitty);
    app.gallery.renew(Kind::Pictures(Box::new(picker)));
    app.terminal.art = app.gallery.kind().clone();
    app.terminal.colors = Some(Depth::True);
    app.terminal.dark = true;
    wait_home_ready(&mut app);

    let whole = Whole::default();
    let options = TerminalOptions { viewport: Viewport::Fixed(Rect::new(0, 0, 120, 34)) };
    let mut screen = Terminal::with_options(CrosstermBackend::new(whole.clone()), options).unwrap();
    let mut glass = KittyGlass::default();

    app.arm_intro(false);
    // Draw at 0.0 s and let worker build protocol + preview cells without uploading.
    let until = Instant::now() + Duration::from_secs(10);
    loop {
        app.tick();
        screen.draw(|frame| chiltuipa::ui::draw(frame, &mut app)).unwrap();
        hold_clock(&mut app);
        let mut bytes = Vec::new();
        whole.send(&mut bytes).unwrap();
        glass.take(&bytes);
        if !app.gallery.waiting() {
            break;
        }
        assert!(Instant::now() < until);
        std::thread::sleep(Duration::from_millis(10));
    }

    for ms in [0u64, 400, 800, 1200] {
        app.intro_at(Duration::from_millis(ms));
        screen.draw(|frame| chiltuipa::ui::draw(frame, &mut app)).unwrap();
        let mut bytes = Vec::new();
        whole.send(&mut bytes).unwrap();
        glass.take(&bytes);
        assert!(glass.uploads().is_empty(), "kitty picture must not upload at {ms} ms: {:?}", glass.uploads());
        assert!(app.drawn.is_empty(), "no kitty drawn rects during step at {ms} ms");
    }

    // At 1.5 s, animation ends, previews are freed, and each visible cover uploads once.
    app.intro_at(Duration::from_millis(1500));
    assert!(app.intro.is_none());
    screen.draw(|frame| chiltuipa::ui::draw(frame, &mut app)).unwrap();
    let mut bytes = Vec::new();
    whole.send(&mut bytes).unwrap();
    glass.take(&bytes);

    let sent = glass.uploads();
    assert!(!sent.is_empty(), "covers must upload once at 1.5 s");
    let mut dedup = sent.clone();
    dedup.sort();
    dedup.dedup();
    assert_eq!(sent.len(), dedup.len(), "each cover uploaded only once: {sent:?}");
}

#[test]
fn sixel_sends_zero_pictures_during_steps_and_uploads_each_cover_once_at_1_5s() {
    let _g = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    let _turn = turn_with(covered);
    std::fs::write(Config::path().expect("config path"), "ui.home.discover = off\n").unwrap();
    let mut app = app(true, true);
    let mut picker = Picker::halfblocks();
    picker.set_protocol_type(ProtocolType::Sixel);
    app.gallery.renew(Kind::Pictures(Box::new(picker)));
    app.terminal.art = app.gallery.kind().clone();
    app.terminal.colors = Some(Depth::True);
    app.terminal.dark = true;
    wait_home_ready(&mut app);

    let whole = Whole::default();
    let options = TerminalOptions { viewport: Viewport::Fixed(Rect::new(0, 0, 120, 34)) };
    let mut screen = Terminal::with_options(CrosstermBackend::new(whole.clone()), options).unwrap();
    let mut drawn = Vec::new();
    let mut sixel_count = 0usize;

    app.arm_intro(false);
    let until = Instant::now() + Duration::from_secs(10);
    loop {
        app.tick();
        chiltuipa::calm::draw(&mut screen, &mut app, &mut drawn).unwrap();
        hold_clock(&mut app);
        let mut bytes = Vec::new();
        whole.send(&mut bytes).unwrap();
        sixel_count += std::str::from_utf8(&bytes).unwrap_or("").matches("\x1bP").count();
        if !app.gallery.waiting() {
            break;
        }
        assert!(Instant::now() < until);
        std::thread::sleep(Duration::from_millis(10));
    }
    assert_eq!(sixel_count, 0, "no sixel picture at 0.0 s");

    for ms in [0u64, 400, 800, 1200] {
        app.intro_at(Duration::from_millis(ms));
        chiltuipa::calm::draw(&mut screen, &mut app, &mut drawn).unwrap();
        let mut bytes = Vec::new();
        whole.send(&mut bytes).unwrap();
        let count = std::str::from_utf8(&bytes).unwrap_or("").matches("\x1bP").count();
        assert_eq!(count, 0, "sixel picture must not be sent at {ms} ms");
        assert!(app.drawn.is_empty(), "no sixel drawn rects at {ms} ms");
    }

    app.intro_at(Duration::from_millis(1500));
    assert!(app.intro.is_none());
    chiltuipa::calm::draw(&mut screen, &mut app, &mut drawn).unwrap();
    let mut bytes = Vec::new();
    whole.send(&mut bytes).unwrap();
    let at_end = std::str::from_utf8(&bytes).unwrap_or("").matches("\x1bP").count();
    assert_eq!(at_end, app.drawn.len(), "each visible cover sent once as sixel at 1.5 s");
    assert!(at_end > 0);
}

#[test]
fn handles_40_and_200_columns_and_resize_and_key_and_mouse_in_the_middle() {
    let _g = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    let _turn = turn_with(covered);

    // 40 columns and 200 columns across all 5 timestamps.
    for (w, h) in [(40u16, 18u16), (200, 52)] {
        let mut app = cells_app("ui.home.discover = off\n");
        app.arm_intro(false);
        wait_previews_and_draw(&mut app, w, h);
        for ms in [0u64, 400, 800, 1200, 1500] {
            app.intro_at(Duration::from_millis(ms));
            draw_test(&mut app, w, h);
        }
        assert!(app.intro.is_none());
    }

    // Resize in the middle (120x34 -> 72x22 -> 160x44 -> 1.5 s).
    let mut app = cells_app("ui.home.discover = off\n");
    app.arm_intro(false);
    wait_previews_and_draw(&mut app, 120, 34);
    app.intro_at(Duration::from_millis(400));
    draw_test(&mut app, 72, 22);
    app.intro_at(Duration::from_millis(800));
    draw_test(&mut app, 160, 44);
    app.intro_at(Duration::from_millis(1200));
    draw_test(&mut app, 160, 44);
    app.intro_at(Duration::from_millis(1500));
    draw_test(&mut app, 160, 44);
    assert!(app.intro.is_none());

    // Key press in the middle stops animation immediately AND performs its normal action.
    let mut app = cells_app("ui.home.discover = off\n");
    app.arm_intro(false);
    wait_previews_and_draw(&mut app, 120, 34);
    app.intro_at(Duration::from_millis(400));
    assert!(app.intro.is_some());
    let before = app.page().cursor;
    app.key(KeyEvent::new(KeyCode::Right, KeyModifiers::NONE));
    assert!(app.intro.is_none(), "key stops intro at once");
    assert!(app.intro_line.is_empty(), "key dismisses release line");
    assert_eq!(app.page().cursor, before + 1, "key still moves cursor right");

    // Mouse click in the middle stops animation immediately AND selects the clicked row.
    let mut app = cells_app("ui.home.discover = off\n");
    app.arm_intro(false);
    wait_previews_and_draw(&mut app, 120, 34);
    app.intro_at(Duration::from_millis(800));
    assert!(app.intro.is_some());
    let second = *app.shelf.placed.iter().find(|p| !p.heading && p.row > before).expect("a second tile");
    let col = app.shelf.area.x + second.x + 1;
    let row = app.shelf.area.y + second.y + 1;
    app.mouse(MouseEvent { kind: MouseEventKind::Down(MouseButton::Left), column: col, row, modifiers: KeyModifiers::NONE });
    app.mouse(MouseEvent { kind: MouseEventKind::Up(MouseButton::Left), column: col, row, modifiers: KeyModifiers::NONE });
    assert!(app.intro.is_none(), "mouse click stops intro at once");
    assert_eq!(app.page().cursor, second.row, "click still selects the tile");
}

#[test]
fn skips_empty_library_and_library_without_covers_and_a_new_profile_has_seen_its_version() {
    let _g = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    let _env = EnvRestore::save(&["XDG_CONFIG_HOME", "XDG_DATA_HOME", "XDG_CACHE_HOME"]);

    // 1) Empty library: first-start page has priority, no animation, no release line.
    let empty_dir = common::TempDir::new(common::base_temp().join(format!("ct-intro-empty-{}", std::process::id())));
    common::set_profile(&empty_dir);
    for folder in ["config", "data", "cache"] {
        std::fs::create_dir_all(empty_dir.join(folder)).unwrap();
    }
    let empty_cfg = Config::path().unwrap();
    std::fs::create_dir_all(empty_cfg.parent().unwrap()).unwrap();
    std::fs::write(&empty_cfg, "").unwrap();
    let mut app = app(false, false);
    app.gallery.renew(Kind::Cells { shapes: Shapes::Quadrants, depth: Depth::True, cell: (10, 20) });
    app.terminal.art = app.gallery.kind().clone();
    app.terminal.colors = Some(Depth::True);
    wait_home_ready(&mut app);
    app.arm_intro(false);
    let buf = draw_test(&mut app, 120, 34);
    assert!(!app.intro_armed && app.intro.is_none());
    assert!(app.intro_line.is_empty());
    assert!(!buffer_text(&buf).contains("New in "));
    let first = Config::load().intro_seen;
    assert!(!first.is_empty(), "nothing is new to a new profile, also not at its second start");
    app.arm_intro(false);
    assert!(app.intro_line.is_empty() && !app.intro_armed, "the second start says nothing");
    // After an update the version stays unseen until there is music to show it over.
    app.config.intro_seen = "0.4.4".into();
    app.config.save().unwrap();
    app.arm_intro(false);
    assert!(app.intro_line.is_empty() && !app.intro_armed);
    assert_eq!(Config::load().intro_seen, "0.4.4", "an update is not marked seen on an empty library");

    // 2) Library with albums, zero covers: no crash, animation skipped cleanly.
    let nocover_dir = common::TempDir::new(common::base_temp().join(format!("ct-intro-nocover-{}", std::process::id())));
    common::set_profile(&nocover_dir);
    for folder in ["config", "data", "cache"] {
        std::fs::create_dir_all(nocover_dir.join(folder)).unwrap();
    }
    let folder = nocover_dir.join("music").join("Plain Artist").join("Plain Record");
    std::fs::create_dir_all(&folder).unwrap();
    common::tiny_wav(&folder.join("1 Plain.wav"), &[("TIT2", "Plain"), ("TPE1", "Plain Artist"), ("TPE2", "Plain Artist"), ("TALB", "Plain Record"), ("TRCK", "1")]);
    {
        let mut api = chiltuipa::services::new_facade();
        assert!(api.start_scan(&nocover_dir.join("music")));
        while api.scan_status().running {
            api.poll();
            std::thread::sleep(Duration::from_millis(10));
        }
        api.use_output("file:capture", false);
    }
    let nocover_cfg = Config::path().unwrap();
    std::fs::create_dir_all(nocover_cfg.parent().unwrap()).unwrap();
    std::fs::write(nocover_cfg, "ui.home.discover = off\n").unwrap();
    let mut app = common::app(false, false);
    app.gallery.renew(Kind::Cells { shapes: Shapes::Quadrants, depth: Depth::True, cell: (10, 20) });
    app.terminal.art = app.gallery.kind().clone();
    app.terminal.colors = Some(Depth::True);
    wait_home_ready(&mut app);
    app.arm_intro(false);
    let buf = draw_test(&mut app, 120, 34);
    assert!(app.intro.is_none(), "no covers means no cover animation");
    assert!(!app.intro_armed);
    assert!(buffer_text(&buf).contains("Plain Record"));
}

#[test]
fn exclusions_and_intro_commands_work_as_specified() {
    let _g = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    let _turn = turn_with(covered);
    let _env = EnvRestore::save(&["CHILTUIPA_REDUCED_MOTION", "SSH_CONNECTION", "NO_COLOR"]);

    // intro = off
    let mut app = cells_app("ui.home.discover = off\nintro = off\n");
    app.arm_intro(false);
    assert!(!app.intro_armed && app.intro.is_none() && app.intro_line.is_empty());

    // Already seen version
    let mut app = cells_app("ui.home.discover = off\nintro_seen = 0.5.0\n");
    app.arm_intro(false);
    assert!(!app.intro_armed && app.intro.is_none() && app.intro_line.is_empty());

    // start = albums -> records version and shows notice, no shelf animation
    let mut app = cells_app("ui.home.discover = off\nstart = albums\n");
    app.arm_intro(false);
    assert!(!app.intro_armed && app.intro.is_none());
    assert!(!app.intro_line.is_empty());

    // Started to play / radio / open media -> skipped, does not burn intro_seen
    let mut app = cells_app("ui.home.discover = off\n");
    app.arm_intro(true);
    assert!(!app.intro_armed && app.intro.is_none());
    assert_eq!(Config::load().intro_seen, "");

    // NO_COLOR -> skipped
    let mut app = cells_app("ui.home.discover = off\n");
    app.terminal.colors = None;
    app.arm_intro(false);
    assert!(!app.intro_armed && app.intro.is_none());

    // --art off -> skipped
    let mut app = cells_app("ui.home.discover = off\n");
    app.gallery.renew(Kind::Off);
    app.terminal.art = Kind::Off;
    app.arm_intro(false);
    assert!(!app.intro_armed && app.intro.is_none());

    // Screen reader on -> skipped, release line goes into notice
    let mut app = cells_app("ui.home.discover = off\nscreen_reader = on\n");
    app.reader.on = true;
    app.arm_intro(false);
    assert!(!app.intro_armed && app.intro.is_none());
    assert!(app.notice.contains("New in 0.5.0"), "reader notice: {}", app.notice);

    // Reduced motion / slow line unit checks
    assert!(reduced_motion_in(|k| (k == "CHILTUIPA_REDUCED_MOTION").then(|| "1".into()), None));
    assert!(slow_line_in(|k| (k == "SSH_CONNECTION").then(|| "1.2.3.4 1 2 3".into())));

    // Repair release (0.5.1): line only, no animation name
    let repair = current_release("0.5.1");
    assert!(repair.repair);
    assert!(repair.release.is_none());
    let repair_line = line_for(&repair.version, repair.release);
    assert!(repair_line.contains("New in 0.5.1") && repair_line.contains(CHANGES_URL));

    // :intro and :intro sharpen from another tab (e.g. start = albums) replay on Home shelves!
    let mut app = cells_app("ui.home.discover = off\nstart = albums\n");
    app.key(KeyEvent::new(KeyCode::Char(':'), KeyModifiers::NONE));
    for c in "intro sharpen".chars() {
        app.key(KeyEvent::new(KeyCode::Char(c), KeyModifiers::NONE));
    }
    app.key(KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE));
    assert!(app.intro.is_some(), ":intro sharpen replays animation");
    assert!(app.intro_line.contains("0.5.0"));
    draw_test(&mut app, 120, 34);
    app.intro_at(Duration::from_millis(1500));
    assert!(app.intro.is_none());

    // :intro without argument replays newest animation too
    app.key(KeyEvent::new(KeyCode::Char(':'), KeyModifiers::NONE));
    for c in "intro".chars() {
        app.key(KeyEvent::new(KeyCode::Char(c), KeyModifiers::NONE));
    }
    app.key(KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE));
    assert!(app.intro.is_some(), ":intro replays newest animation");
    app.stop_intro();

    // Unknown intro does not crash and gives a non-empty command error when submitted via command line
    app.key(KeyEvent::new(KeyCode::Char(':'), KeyModifiers::NONE));
    for c in "intro doesnotexist".chars() {
        app.key(KeyEvent::new(KeyCode::Char(c), KeyModifiers::NONE));
    }
    app.key(KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE));
    assert!(app.intro.is_none());
    assert!(app.command.as_ref().is_some_and(|l| l.error.contains("sharpen")), "error lists sharpen: {:?}", app.command.as_ref().map(|l| &l.error));
}

#[test]
fn starts_with_default_config_when_first_frame_draws_before_shelves_arrive() {
    let _g = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    let _turn = turn_with(covered);
    // Default config: ui.home.discover is on and recentPlaylists answers at once,
    // so the first frame draws before the album shelves arrive.
    std::fs::write(Config::path().expect("config path"), "").unwrap();
    let mut api = chiltuipa::services::new_facade();
    api.clear_queue();
    let mut app = App::new(api, common::terminal(true, true), true);
    app.discover_pace(Duration::ZERO, Duration::ZERO);
    app.arm_intro(false);
    assert!(app.intro_armed);

    // Draw the first frame immediately without settling; intro must either stay armed
    // while the page is still waiting or already be playing if shelves answered.
    draw_test(&mut app, 120, 34);
    assert!(app.intro_armed || app.intro.is_some(), "must not disarm while shelves are still loading");
    hold_clock(&mut app);

    // Tick until the shelves arrive, then draw again; the animation must start.
    wait_home_ready(&mut app);
    draw_test(&mut app, 120, 34);
    assert!(app.intro.is_some(), "intro animation must start once shelves arrive");
}

#[test]
fn unreadable_config_is_not_overwritten_by_arm_intro() {
    let _g = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    let _turn = turn_with(covered);
    let path = Config::path().expect("config path");
    std::fs::write(&path, b"\xff\xfeinvalid-utf8").unwrap();
    let mut app = App::new(chiltuipa::services::new_facade(), common::terminal(true, true), true);
    wait_home_ready(&mut app);
    app.arm_intro(false);
    assert_eq!(std::fs::read(&path).unwrap(), b"\xff\xfeinvalid-utf8");
}

#[test]
fn matrix_intro_command_runs_phases_skips_on_key_and_mouse_and_respects_guards() {
    let _g = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    let _turn = turn_with(covered);
    let _env = EnvRestore::save(&["CHILTUIPA_REDUCED_MOTION", "SSH_CONNECTION", "NO_COLOR"]);
    std::env::remove_var("CHILTUIPA_REDUCED_MOTION");
    std::env::remove_var("SSH_CONNECTION");
    std::env::remove_var("NO_COLOR");

    let run_cmd = |app: &mut App, cmd: &str| {
        app.key(KeyEvent::new(KeyCode::Char(':'), KeyModifiers::NONE));
        for c in cmd.chars() {
            app.key(KeyEvent::new(KeyCode::Char(c), KeyModifiers::NONE));
        }
        app.key(KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE));
    };

    // Happy path: all 4 phases and clean completion at 2.0 s.
    let mut app = cells_app("ui.home.discover = off\n");
    run_cmd(&mut app, "intro matrix");
    assert!(app.intro.is_some(), ":intro matrix starts");
    assert_eq!(app.intro.as_ref().unwrap().animation.name(), "matrix");
    assert_eq!(app.intro.as_ref().unwrap().animation.duration(), Duration::from_millis(2000));

    app.intro_at(Duration::from_millis(150));
    let p1 = draw_test(&mut app, 100, 30);

    app.intro_at(Duration::from_millis(600));
    let p2 = draw_test(&mut app, 100, 30);
    assert_ne!(p1, p2, "rain phase differs from tint phase");

    app.intro_at(Duration::from_millis(1300));
    let p3 = draw_test(&mut app, 100, 30);
    assert!(buffer_text(&p3).contains("Welcome to Chiltuipa"), "welcome banner visible in phase 3");

    app.intro_at(Duration::from_millis(1800));
    let p4 = draw_test(&mut app, 100, 30);
    assert!(!buffer_text(&p4).contains("Welcome to Chiltuipa"), "banner gone in phase 4");

    app.intro_at(Duration::from_millis(2000));
    assert!(app.intro.is_none(), "matrix intro finishes at 2.0 s");

    // Key skips immediately.
    run_cmd(&mut app, "intro matrix");
    assert!(app.intro.is_some());
    app.key(KeyEvent::new(KeyCode::Char(' '), KeyModifiers::NONE));
    assert!(app.intro.is_none(), "key skips matrix intro instantly");

    // Mouse click skips immediately.
    run_cmd(&mut app, "intro matrix");
    assert!(app.intro.is_some());
    app.mouse(MouseEvent { kind: MouseEventKind::Down(MouseButton::Left), column: 10, row: 10, modifiers: KeyModifiers::NONE });
    app.mouse(MouseEvent { kind: MouseEventKind::Up(MouseButton::Left), column: 10, row: 10, modifiers: KeyModifiers::NONE });
    assert!(app.intro.is_none(), "mouse click skips matrix intro instantly");

    // Guard: intro = off.
    let mut off_app = cells_app("ui.home.discover = off\nintro = off\n");
    run_cmd(&mut off_app, "intro matrix");
    assert!(off_app.intro.is_none(), "intro = off blocks matrix");
    assert!(off_app.command.as_ref().is_some_and(|l| !l.error.is_empty()));

    // Guard: screen reader.
    let mut sr_app = cells_app("ui.home.discover = off\nscreen_reader = on\n");
    sr_app.reader.on = true;
    run_cmd(&mut sr_app, "intro matrix");
    assert!(sr_app.intro.is_none(), "screen reader blocks matrix");

    // Guard: NO_COLOR / no terminal colors.
    let mut nc_app = cells_app("ui.home.discover = off\n");
    nc_app.terminal.colors = None;
    run_cmd(&mut nc_app, "intro matrix");
    assert!(nc_app.intro.is_none(), "missing colors blocks matrix");

    // Guard: REDUCED_MOTION.
    std::env::set_var("CHILTUIPA_REDUCED_MOTION", "1");
    let mut rm_app = cells_app("ui.home.discover = off\n");
    run_cmd(&mut rm_app, "intro matrix");
    assert!(rm_app.intro.is_none(), "REDUCED_MOTION blocks matrix");
    std::env::remove_var("CHILTUIPA_REDUCED_MOTION");

    // Guard: slow line (SSH_CONNECTION).
    std::env::set_var("SSH_CONNECTION", "1.2.3.4 1 2 3");
    let mut sl_app = cells_app("ui.home.discover = off\n");
    run_cmd(&mut sl_app, "intro matrix");
    assert!(sl_app.intro.is_none(), "slow line blocks matrix");
    std::env::remove_var("SSH_CONNECTION");
}
