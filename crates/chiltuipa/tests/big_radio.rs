//! Big table radio drawn for live stations without a cover picture (#362).

mod common;

use chiltuipa::app::App;
use chiltuipa::art::Kind;
use chiltuipa::cells::Depth;
use chiltuipa::term::Terminal;
use chiltuipa::ui::big_radio::{render_plain, render_rgba, RadioColours, RadioSize};
use chiltuipa::ui::theme::Theme;
use common::{app, settle, turn};
use ratatui::backend::TestBackend;
use ratatui::layout::Rect;
use ratatui_image::picker::{Picker, ProtocolType};

fn draw(app: &mut App, width: u16, height: u16) -> String {
    let mut screen = ratatui::Terminal::new(TestBackend::new(width, height)).unwrap();
    screen.draw(|frame| chiltuipa::ui::draw(frame, app)).unwrap();
    common::text(screen.backend())
}

fn has_radio_art(screen: &str) -> bool {
    let has_box = screen.contains('╭') && screen.contains('╯');
    let has_braille = screen.chars().any(|c| ('\u{2800}'..='\u{28FF}').contains(&c));
    has_box && has_braille
}

fn set_live(app: &mut App, artwork: &str) {
    app.now.live = true;
    app.now.playing = true;
    app.now.title = "Harbor FM".into();
    app.now.artist = "Live radio".into();
    app.now.album.clear();
    app.now.artwork = artwork.into();
    app.now.path = "https://harbor.example/live".into();
    app.immersive = true;
}

#[test]
fn drawn_for_live_station_without_picture_and_not_for_song_without_cover() {
    let _turn = turn();
    let mut app = app(true, true);
    set_live(&mut app, "");

    let live_screen = draw(&mut app, 129, 29);
    assert!(has_radio_art(&live_screen), "live station without picture must show big radio:\n{live_screen}");
    assert!(!live_screen.contains("no cover"), "{live_screen}");

    // Queue page cover box also shows the big radio when a live station plays without a picture.
    app.immersive = false;
    app.queue = Some(chiltuipa::app::Page::default());
    let queue_live = draw(&mut app, 100, 30);
    assert!(has_radio_art(&queue_live), "queue page cover box must show big radio for live station:\n{queue_live}");
    assert!(!queue_live.contains("no cover"), "{queue_live}");

    // Regular song without a cover shows NO big radio (neither immersive nor queue page).
    app.now.live = false;
    app.now.title = "Quiet Track".into();
    app.now.artist = "Anna Bell".into();
    app.now.album = "Morning Field".into();
    app.now.artwork.clear();
    app.now.total = 180.0;
    app.immersive = true;
    let song_screen = draw(&mut app, 129, 29);
    assert!(!has_radio_art(&song_screen), "song without cover must not show big radio:\n{song_screen}");

    app.immersive = false;
    let queue_song = draw(&mut app, 100, 30);
    assert!(!has_radio_art(&queue_song), "queue page for song without cover must not show big radio:\n{queue_song}");
    assert!(queue_song.contains("no cover"), "queue page keeps 'no cover' for a song");
}

#[test]
fn chooses_right_size_at_80x24_129x29_200x60_and_nothing_when_too_small() {
    let _turn = turn();
    let mut app = app(true, true);
    set_live(&mut app, "");

    // At 80x24 -> cover box is 46x23 -> Medium (40x17).
    let s80 = draw(&mut app, 80, 24);
    assert_eq!(RadioSize::choose(Rect::new(0, 0, 46, 23)), Some(RadioSize::Medium));
    assert!(has_radio_art(&s80), "80x24:\n{s80}");
    let top_width_80 = s80.lines().filter(|l| l.contains('╭') && l.contains('╮')).map(|l| {
        let a = l.find('╭').unwrap();
        let b = l.rfind('╮').unwrap();
        l[a..b + '╮'.len_utf8()].chars().count()
    }).max().unwrap_or(0);
    assert_eq!(top_width_80, 38, "Medium cabinet width (40-2=38):\n{s80}");

    // At 129x29 -> cover box is 56x28 -> Large (54x23).
    let s129 = draw(&mut app, 129, 29);
    assert_eq!(RadioSize::choose(Rect::new(0, 0, 56, 28)), Some(RadioSize::Large));
    assert!(has_radio_art(&s129), "129x29:\n{s129}");
    let top_width_129 = s129.lines().filter(|l| l.contains('╭') && l.contains('╮')).map(|l| {
        let a = l.find('╭').unwrap();
        let b = l.rfind('╮').unwrap();
        l[a..b + '╮'.len_utf8()].chars().count()
    }).max().unwrap_or(0);
    assert_eq!(top_width_129, 52, "Large cabinet width (54-2=52):\n{s129}");

    // At 200x60 -> cover box is 118x59 -> ExtraLarge (76x32).
    let s200 = draw(&mut app, 200, 60);
    assert_eq!(RadioSize::choose(Rect::new(0, 0, 118, 59)), Some(RadioSize::ExtraLarge));
    assert!(has_radio_art(&s200), "200x60:\n{s200}");
    let top_width_200 = s200.lines().filter(|l| l.contains('╭') && l.contains('╮')).map(|l| {
        let a = l.find('╭').unwrap();
        let b = l.rfind('╮').unwrap();
        l[a..b + '╮'.len_utf8()].chars().count()
    }).max().unwrap_or(0);
    assert_eq!(top_width_200, 74, "ExtraLarge cabinet width (76-2=74):\n{s200}");

    // Too small for Small (24x10): draws nothing at all.
    let tiny = draw(&mut app, 36, 12);
    assert!(!has_radio_art(&tiny), "tiny terminal must draw no radio:\n{tiny}");
}

#[test]
fn station_with_own_picture_wins_over_big_radio() {
    let _turn = turn();
    let mut app = app(true, true);
    let tmp = common::TempFile(std::env::temp_dir().join(format!("chiltuipa-station-art-{}.png", std::process::id())));
    image::RgbImage::from_pixel(200, 200, image::Rgb([30, 140, 220])).save(&tmp).unwrap();
    set_live(&mut app, tmp.to_str().unwrap());
    let screen = settle(&mut app, 129, 29);
    assert!(!has_radio_art(&screen), "station artwork must win over big radio:\n{screen}");
}

#[test]
fn screen_reader_says_nothing_about_the_drawing() {
    let _turn = turn();
    let mut app = app(true, true);
    app.reader.on = true;
    set_live(&mut app, "");
    let screen = draw(&mut app, 129, 29);
    assert!(!has_radio_art(&screen), "screen reader must not get the drawing:\n{screen}");
    assert!(!screen.chars().any(|c| ('\u{2800}'..='\u{28FF}').contains(&c)));
    assert!(screen.contains("Cover view"), "screen reader must announce Cover view:\n{screen}");
    assert!(screen.contains("Harbor FM"));
    assert!(screen.contains("Live"));
}

#[test]
fn non_empty_artwork_path_suppresses_big_radio_even_before_picture_loads() {
    let _turn = turn();
    let mut app = app(true, true);
    set_live(&mut app, "/does/not/exist/station-logo.png");
    let screen = draw(&mut app, 129, 29);
    assert!(!has_radio_art(&screen), "must not show big radio while station has an artwork path:\n{screen}");
    assert!(app.drawn.is_empty());
}

#[test]
fn kitty_with_no_color_or_theme_none_falls_back_to_characters() {
    let _turn = turn();
    for (colors, theme) in [(None, Theme::Dark), (Some(Depth::True), Theme::None)] {
        let mut picker = Picker::halfblocks();
        picker.set_protocol_type(ProtocolType::Kitty);
        let term = Terminal {
            name: "kitty".into(),
            tmux: false,
            colors,
            text: None,
            dark: true,
            art: Kind::Pictures(Box::new(picker)),
        };
        let mut api = chiltuipa::services::new_facade();
        api.clear_queue();
        let mut app = App::new(api, term, true);
        app.config.theme = theme;
        set_live(&mut app, "");

        let screen = draw(&mut app, 129, 29);
        assert_eq!(app.radio_art.renders, 0, "must not upload kitty picture for {colors:?}/{theme:?}");
        assert!(has_radio_art(&screen), "must fall back to character radio for {colors:?}/{theme:?}:\n{screen}");
    }
}

#[test]
fn kitty_big_radio_commands_are_whole_and_leave_no_cells_on_leave_or_resize() {
    use chiltuipa::whole::Whole;
    use ratatui::{backend::CrosstermBackend, TerminalOptions, Viewport};
    use std::collections::BTreeMap;

    const PIECE: char = '\u{10EEEE}';

    #[derive(Default)]
    struct Glass {
        cells: BTreeMap<(u16, u16), char>,
        at: (u16, u16),
        transmits: usize,
    }

    impl Glass {
        fn take(&mut self, bytes: &[u8]) {
            let text = std::str::from_utf8(bytes).expect("frame is UTF-8");
            assert_eq!(text.matches("_G").count(), text.matches("\x1b_G").count(), "picture command without ESC");
            let mut rest = text;
            while let Some(c) = rest.chars().next() {
                if let Some(cmd) = rest.strip_prefix("\x1b_") {
                    let end = cmd.find("\x1b\\").expect("picture command must terminate");
                    assert!(!cmd[..end].contains('\x1b'), "nested escape in picture command");
                    let head = cmd[..end].split(';').next().unwrap_or("");
                    if head.contains("a=t") || head.contains("a=T") {
                        self.transmits += 1;
                    }
                    rest = &cmd[end + 2..];
                } else if let Some(seq) = rest.strip_prefix("\x1b[") {
                    let end = seq.find(|ch: char| ('@'..='~').contains(&ch)).expect("CSI must terminate");
                    match &seq[end..=end] {
                        "H" => {
                            let (y, x) = seq[..end].split_once(';').expect("row;col");
                            self.at = (y.parse::<u16>().unwrap() - 1, x.parse::<u16>().unwrap() - 1);
                        }
                        "J" => self.cells.clear(),
                        _ => {}
                    }
                    rest = &seq[end + 1..];
                } else {
                    assert!(!c.is_control(), "stray control char {c:?}");
                    // A wide sign (the small radio in the player bar) covers two cells, as in a terminal.
                    let wide = if c == PIECE { 1 } else { ratatui::text::Span::raw(c.to_string()).width() as u16 };
                    for _ in 0..wide {
                        self.cells.insert(self.at, c);
                        self.at.1 += 1;
                    }
                    rest = &rest[c.len_utf8()..];
                }
            }
        }

        fn pieces(&self) -> Vec<(u16, u16)> {
            self.cells.iter().filter(|(_, c)| **c == PIECE).map(|(at, _)| *at).collect()
        }
    }

    let _turn = turn();
    let mut picker = Picker::halfblocks();
    picker.set_protocol_type(ProtocolType::Kitty);
    let term = Terminal {
        name: "kitty".into(),
        tmux: false,
        colors: Some(Depth::True),
        text: None,
        dark: true,
        art: Kind::Pictures(Box::new(picker)),
    };
    let mut api = chiltuipa::services::new_facade();
    api.clear_queue();
    let mut app = App::new(api, term, true);
    app.config.theme = Theme::Dark;
    set_live(&mut app, "");

    let whole = Whole::default();
    // A new size is a new screen here: `resize` asks a real terminal for its cursor, and there is none.
    let sized = |width, height| {
        let opts = TerminalOptions { viewport: Viewport::Fixed(Rect::new(0, 0, width, height)) };
        ratatui::Terminal::with_options(CrosstermBackend::new(whole.clone()), opts).unwrap()
    };
    let mut screen = sized(129, 29);
    let mut glass = Glass::default();
    let draw_frame = |screen: &mut ratatui::Terminal<CrosstermBackend<Whole>>, app: &mut App, glass: &mut Glass| {
        screen.draw(|frame| chiltuipa::ui::draw(frame, app)).unwrap();
        let mut bytes = Vec::new();
        whole.send(&mut bytes).unwrap();
        glass.take(&bytes);
        for (y, x) in glass.pieces() {
            assert!(app.drawn.iter().any(|(_, at)| at.contains((x, y).into())), "leftover picture cell at {x},{y}");
        }
    };

    // Drawn once, sent once.
    draw_frame(&mut screen, &mut app, &mut glass);
    assert!(!glass.pieces().is_empty(), "kitty big radio must emit placeholders");
    assert_eq!(glass.transmits, 1);
    draw_frame(&mut screen, &mut app, &mut glass);
    assert_eq!(glass.transmits, 1, "second frame must not re-transmit");

    // Leaving immersive clears every placeholder cell.
    app.immersive = false;
    draw_frame(&mut screen, &mut app, &mut glass);
    assert!(glass.pieces().is_empty(), "leaving immersive must leave no picture cells");

    // Resizing to another size forgets old cache and renders cleanly.
    app.immersive = true;
    screen = sized(80, 24);
    glass.cells.clear();
    draw_frame(&mut screen, &mut app, &mut glass);
    assert!(!glass.pieces().is_empty());
    assert_eq!(app.radio_art.renders, 2);

    // Resizing below minimum room leaves no picture cells behind.
    screen = sized(20, 8);
    glass.cells.clear();
    draw_frame(&mut screen, &mut app, &mut glass);
    assert!(glass.pieces().is_empty());
    assert!(app.drawn.is_empty());

    // Non-live song leaves no picture cells.
    screen = sized(129, 29);
    glass.cells.clear();
    app.now.live = false;
    draw_frame(&mut screen, &mut app, &mut glass);
    assert!(glass.pieces().is_empty());
    assert!(app.drawn.is_empty());
}

#[test]
fn kitty_draws_cached_real_picture_per_size_and_theme() {
    let _turn = turn();
    let mut picker = Picker::halfblocks();
    picker.set_protocol_type(ProtocolType::Kitty);
    let term = Terminal {
        name: "kitty".into(),
        tmux: false,
        colors: Some(Depth::True),
        text: None,
        dark: true,
        art: Kind::Pictures(Box::new(picker)),
    };
    let mut api = chiltuipa::services::new_facade();
    api.clear_queue();
    let mut app = App::new(api, term, true);
    app.config.theme = Theme::Dark;
    set_live(&mut app, "");

    let first = draw(&mut app, 129, 29);
    assert_eq!(app.radio_art.renders, 1);
    assert!(!has_radio_art(&first), "kitty must draw pixel picture, not character radio");
    assert!(app.drawn.iter().any(|(name, _)| name == "radio:big"));

    // Second draw at same size and theme reuses cache.
    let _second = draw(&mut app, 129, 29);
    assert_eq!(app.radio_art.renders, 1, "cache must reuse picture for same size and theme");

    // Different theme renders a new picture.
    app.config.theme = Theme::Light;
    let _third = draw(&mut app, 129, 29);
    assert_eq!(app.radio_art.renders, 2, "theme change must render a new picture");

    // Different size renders a new picture.
    let _fourth = draw(&mut app, 80, 24);
    assert_eq!(app.radio_art.renders, 3, "size change must render a new picture");

    // Two themes of Chilpa are two sets of colours, though both are the theme `chilpa` here.
    app.config.theme = Theme::Chilpa;
    for (n, slug) in ["nord", "dracula"].into_iter().enumerate() {
        app.config.chilpa_theme = slug.into();
        let _ = draw(&mut app, 80, 24);
        assert_eq!(app.radio_art.renders, 4 + n, "the picture has the colours of {slug}");
    }
}

#[test]
fn print_plain_129x29_and_save_1000px_pngs_if_requested() {
    let plain = render_plain(RadioSize::Large);
    assert!(plain.contains('╭') && plain.chars().any(|c| ('\u{2800}'..='\u{28FF}').contains(&c)));
    if std::env::var_os("CHILTUIPA_SAVE_RADIO_PNG").is_some() {
        let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../.git/radio-picture");
        std::fs::create_dir_all(&dir).unwrap();
        let dark = render_rgba(1000, 1000, RadioColours::for_theme(Theme::Dark, Some(Depth::True), true));
        dark.save(dir.join("dark-1000.png")).unwrap();
        let light = render_rgba(1000, 1000, RadioColours::for_theme(Theme::Light, Some(Depth::True), false));
        light.save(dir.join("light-1000.png")).unwrap();
        println!("--- 129x29 LARGE RADIO ---\n{plain}\n--- END ---");
    }
}
