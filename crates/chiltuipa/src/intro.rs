//! First-start animation for a new release (#306).
//!
//! One small frame for every release animation: an animation receives the page
//! as it will look (`target`), the elapsed time and the size, and writes
//! characters and colours into `out`. It has no access to keys, files, the
//! network or the player, and never holds up the first frame.
//!
//! For 0.5.0 ("sharpen"), album covers on the home shelves sharpen in discrete
//! steps over 1.5 s (0.0 s grey characters, 0.4 s coloured characters, 0.8 s
//! coarse blocks, 1.2 s fine blocks, 1.5 s the real page), alongside one line
//! naming what changed and the changes page.

use crate::cells::{Cell, CellPicture, Depth, Shapes};
use ratatui::buffer::Buffer;
use ratatui::layout::Rect;
use ratatui::style::{Color, Modifier, Style};
use std::path::Path;
use std::time::Duration;

/// Where the listener reads what changed in a release.
pub const CHANGES_URL: &str = "https://github.com/chiltuipa/chiltuipa/blob/main/CHANGELOG.md";

/// How long any start animation lasts at most.
pub const DURATION: Duration = Duration::from_millis(1500);

/// Discrete step times (in milliseconds) for 0.5.0: at most three changes per second (WCAG 2.3.1).
pub const STEPS_MS: [u64; 5] = [0, 400, 800, 1200, 1500];

/// Characters from empty to full ink, matching ` @#*+. ` in #306.
const RAMP: [char; 6] = [' ', '.', '+', '*', '#', '@'];

/// One release entry. Only this table changes for a new release; older
/// entries stay so `:intro NAME` keeps playing them.
pub struct Release {
    pub version: &'static str,
    /// Animation name (`None` for a repair release such as 0.5.1).
    pub name: Option<&'static str>,
    headline: fn() -> String,
}

fn headline_050() -> String {
    crate::lang::t(":q closes the window, chiltuipa keeps running in the background. :qa ends it.")
}

/// All release intros, oldest first, newest last.
pub const RELEASES: &[Release] = &[
    Release {
        version: "0.5.0",
        name: Some("sharpen"),
        headline: headline_050,
    },
];

/// What the running build should show for its version.
pub struct CurrentRelease {
    pub version: String,
    pub release: Option<&'static Release>,
    pub repair: bool,
}

/// Splits `0.5.0`, `0.5.0~rc1` or `0.5.0.3` into `(major, minor, patch)`.
pub fn parse_base(version: &str) -> Option<(u32, u32, u32)> {
    let core = version.trim().split(['~', '-']).next()?;
    let mut parts = core.split('.');
    let major = parts.next()?.parse().ok()?;
    let minor = parts.next()?.parse().ok()?;
    let patch = parts.next()?.parse().ok()?;
    Some((major, minor, patch))
}

/// Picks the release metadata for `build_version` (from `CHILTUIPA_VERSION`).
/// Repair releases (`patch > 0`, e.g. `0.5.1`) show only their "New in ..." line.
/// Unpackaged development builds (`0.1.0` or `0.4.x`) use the newest release in `RELEASES`.
pub fn current_release(build_version: &str) -> CurrentRelease {
    let latest = RELEASES.last();
    if let Some((major, minor, patch)) = parse_base(build_version) {
        let base = format!("{major}.{minor}.{patch}");
        if let Some(found) = RELEASES.iter().find(|r| r.version == base) {
            return CurrentRelease { version: base, release: Some(found), repair: patch > 0 };
        }
        if let Some(top) = latest.and_then(|r| parse_base(r.version)) {
            if (major, minor, patch) > top && patch > 0 {
                return CurrentRelease { version: base, release: None, repair: true };
            }
        }
    }
    let version = latest.map_or_else(|| "0.5.0".into(), |r| r.version.to_string());
    CurrentRelease { version, release: latest, repair: false }
}

/// The one-line summary shown with the changes page address.
pub fn line_for(version: &str, release: Option<&Release>) -> String {
    let headline = release.map(|r| (r.headline)()).unwrap_or_default();
    let head = if headline.is_empty() {
        crate::lang::t_args("New in {}", &[version])
    } else {
        crate::lang::t_args("New in {}: {}", &[version, &headline])
    };
    format!("{head} · {CHANGES_URL}")
}

/// All registered animation implementations.
pub fn animations() -> Vec<&'static dyn Animation> {
    vec![&SHARPEN, &crate::intro_matrix::MATRIX]
}

/// Finds an animation by release name (`sharpen`), version (`0.5.0`), or demo name (`matrix`).
pub fn find_animation(query: &str) -> Option<(&'static Release, &'static dyn Animation)> {
    let query = query.trim();
    if query.eq_ignore_ascii_case("matrix") {
        let release = RELEASES.last()?;
        return Some((release, &crate::intro_matrix::MATRIX));
    }
    let release = if query.is_empty() {
        RELEASES.iter().rev().find(|r| r.name.is_some())?
    } else {
        RELEASES.iter().find(|r| {
            r.name.is_some_and(|n| n.eq_ignore_ascii_case(query)) || r.version == query
        })?
    };
    let name = release.name?;
    let anim = animations().into_iter().find(|a| a.name() == name)?;
    Some((release, anim))
}

/// Names of all available animations, for help and error messages.
pub fn animation_names() -> Vec<String> {
    let mut names: Vec<String> = RELEASES
        .iter()
        .filter_map(|r| r.name.map(|n| format!("{n} ({})", r.version)))
        .collect();
    names.push("matrix (demo)".to_string());
    names
}

/// Where a cover sits on the page as it will look, and its low-resolution cells if ready.
pub struct CoverSlot<'a> {
    pub area: Rect,
    /// Visible rows of this cover (clipped at the bottom of the body).
    pub lines: u16,
    pub cells: Option<&'a CellPicture>,
}

/// Everything an animation is allowed to see: no keys, no files, no network.
pub struct Context<'a> {
    pub elapsed: Duration,
    pub area: Rect,
    pub depth: Option<Depth>,
    pub shapes: Shapes,
    pub dark: bool,
    pub is_pictures: bool,
    pub covers: &'a [CoverSlot<'a>],
}

/// The frame every release animation implements.
pub trait Animation: Sync {
    fn name(&self) -> &'static str;
    fn duration(&self) -> Duration {
        DURATION
    }
    /// Discrete frame step times (in milliseconds) from `0` up to `duration()`.
    fn steps_ms(&self) -> &'static [u64] {
        &STEPS_MS
    }
    /// Whether this animation draws over the full body area even without cover slots.
    fn full_screen(&self) -> bool {
        false
    }
    /// Draws the animation frame at `ctx.elapsed` into `out`, which starts as a copy of `target`.
    fn draw(&self, ctx: &Context<'_>, target: &Buffer, out: &mut Buffer);
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Stage {
    GreyChars,
    ColourChars,
    CoarseBlocks,
    FineBlocks,
}

fn stage_at(elapsed: Duration) -> Option<Stage> {
    let ms = elapsed.as_millis();
    if ms < 400 {
        Some(Stage::GreyChars)
    } else if ms < 800 {
        Some(Stage::ColourChars)
    } else if ms < 1200 {
        Some(Stage::CoarseBlocks)
    } else if ms < 1500 {
        Some(Stage::FineBlocks)
    } else {
        None
    }
}

/// The 0.5.0 release animation: covers sharpen from grey characters into real pictures.
pub struct Sharpen;

pub static SHARPEN: Sharpen = Sharpen;

impl Animation for Sharpen {
    fn name(&self) -> &'static str {
        "sharpen"
    }

    fn draw(&self, ctx: &Context<'_>, target: &Buffer, out: &mut Buffer) {
        let Some(stage) = stage_at(ctx.elapsed) else {
            return;
        };
        for slot in ctx.covers {
            draw_cover(ctx, stage, slot, target, out);
        }
    }
}

fn draw_cover(ctx: &Context<'_>, stage: Stage, slot: &CoverSlot<'_>, target: &Buffer, out: &mut Buffer) {
    let clipped = Rect { height: slot.lines.min(slot.area.height), ..slot.area };
    let seen = clipped.intersection(ctx.area);
    if seen.is_empty() {
        return;
    }
    // Match `Picture::draw_top` centering when a `CellPicture` is smaller than `slot.area`.
    let (pic_w, pic_h, ox, oy) = match slot.cells {
        Some(pic) => {
            let w = pic.columns.min(slot.area.width);
            let h = pic.rows.min(slot.area.height);
            (w, h, (slot.area.width - w) / 2, (slot.area.height - h) / 2)
        }
        None => (slot.area.width, slot.area.height, 0, 0),
    };
    let pic_area = Rect::new(slot.area.x + ox, slot.area.y + oy, pic_w, pic_h);
    let draw_area = seen.intersection(pic_area);
    if draw_area.is_empty() {
        return;
    }
    let grey = match ctx.depth {
        Some(Depth::True) => Color::Rgb(168, 168, 168),
        Some(Depth::Indexed) => Color::Indexed(248),
        None => Color::Reset,
    };
    for y in draw_area.top()..draw_area.bottom() {
        for x in draw_area.left()..draw_area.right() {
            let px = x - pic_area.x;
            let py = y - pic_area.y;
            let bg = target.cell((x, y)).map_or(Color::Reset, |c| c.bg);
            let Some(out_cell) = out.cell_mut((x, y)) else { continue };
            match slot.cells {
                None => {
                    // Cover still loading on background thread: soft grey character pattern so frame 0 never waits.
                    let lum = loading_luma(px, py, pic_area.width, pic_area.height);
                    let ch = ramp_char(lum, ctx.dark);
                    out_cell.set_char(ch).set_style(Style::new().fg(grey).bg(bg));
                }
                Some(pic) => match stage {
                    Stage::GreyChars => {
                        let cell = pic.cells[usize::from(py) * usize::from(pic.columns) + usize::from(px)];
                        let rgb = cell_rgb(cell, pic_shapes(ctx));
                        let ch = ramp_char(luma(rgb), ctx.dark);
                        out_cell.set_char(ch).set_style(Style::new().fg(grey).bg(bg));
                    }
                    Stage::ColourChars => {
                        let cell = pic.cells[usize::from(py) * usize::from(pic.columns) + usize::from(px)];
                        let rgb = cell_rgb(cell, pic_shapes(ctx));
                        let ch = ramp_char(luma(rgb), ctx.dark);
                        let fg = depth_color(rgb, ctx.depth);
                        out_cell.set_char(ch).set_style(Style::new().fg(fg).bg(bg));
                    }
                    Stage::CoarseBlocks => {
                        // 2x1 macro-blocks (or 1x1 when only 1 column wide) for a distinct coarse step.
                        let avg = pair_rgb(pic, px, py, pic_shapes(ctx));
                        if ctx.depth.is_some() {
                            let block_bg = depth_color(avg, ctx.depth);
                            out_cell.set_char(' ').set_style(Style::new().bg(block_bg));
                        } else {
                            let ch = ramp_char(luma(avg), ctx.dark);
                            out_cell.set_char(ch).set_style(Style::new());
                        }
                    }
                    Stage::FineBlocks => {
                        if ctx.is_pictures {
                            // Terminal draws pixel pictures at 1.5s: show the block cell picture at 1.2s.
                            let cell = pic.cells[usize::from(py) * usize::from(pic.columns) + usize::from(px)];
                            out_cell.set_char(cell.sign).set_style(Style::new().fg(cell.front).bg(cell.back));
                        } else {
                            // Terminal draws block cells at 1.5s: 1x1 solid blocks at 1.2s are finer than 2x1 and coarser than sub-cells.
                            let cell = pic.cells[usize::from(py) * usize::from(pic.columns) + usize::from(px)];
                            let rgb = cell_rgb(cell, pic_shapes(ctx));
                            if ctx.depth.is_some() {
                                let block_bg = depth_color(rgb, ctx.depth);
                                out_cell.set_char(' ').set_style(Style::new().bg(block_bg));
                            } else {
                                let ch = ramp_char(luma(rgb), ctx.dark);
                                out_cell.set_char(ch).set_style(Style::new());
                            }
                        }
                    }
                },
            }
            out_cell.modifier = Modifier::empty();
        }
    }
}

fn pic_shapes(ctx: &Context<'_>) -> Shapes {
    if ctx.is_pictures && ctx.shapes == Shapes::Octants {
        Shapes::Octants
    } else if ctx.is_pictures {
        Shapes::Quadrants
    } else {
        ctx.shapes
    }
}

fn loading_luma(x: u16, y: u16, w: u16, h: u16) -> f32 {
    let nx = (f32::from(x) + 0.5) / f32::from(w.max(1));
    let ny = (f32::from(y) + 0.5) / f32::from(h.max(1));
    let dx = (nx - 0.5) * 2.0;
    let dy = (ny - 0.5) * 2.0;
    (1.0 - (dx * dx + dy * dy).sqrt() * 0.75).clamp(0.15, 0.95)
}

fn ramp_char(lum: f32, dark: bool) -> char {
    let v = if dark { lum } else { 1.0 - lum };
    let idx = ((v.clamp(0.0, 1.0) * (RAMP.len() - 1) as f32).round() as usize).min(RAMP.len() - 1);
    RAMP[idx]
}

fn luma([r, g, b]: [u8; 3]) -> f32 {
    (0.2126 * f32::from(r) + 0.7152 * f32::from(g) + 0.0722 * f32::from(b)) / 255.0
}

fn color_rgb(color: Color) -> [u8; 3] {
    match color {
        Color::Rgb(r, g, b) => [r, g, b],
        Color::Indexed(index) => indexed_rgb(index),
        _ => [128, 128, 128],
    }
}

fn indexed_rgb(index: u8) -> [u8; 3] {
    if index < 16 {
        return match index {
            0 => [0, 0, 0],
            1 => [128, 0, 0],
            2 => [0, 128, 0],
            3 => [128, 128, 0],
            4 => [0, 0, 128],
            5 => [128, 0, 128],
            6 => [0, 128, 128],
            7 => [192, 192, 192],
            8 => [128, 128, 128],
            9 => [255, 0, 0],
            10 => [0, 255, 0],
            11 => [255, 255, 0],
            12 => [0, 0, 255],
            13 => [255, 0, 255],
            14 => [0, 255, 255],
            _ => [255, 255, 255],
        };
    }
    if index >= 232 {
        return [8 + 10 * (index - 232); 3];
    }
    let level = |v: u8| if v == 0 { 0 } else { 55 + 40 * v };
    let i = index - 16;
    [level(i / 36), level(i / 6 % 6), level(i % 6)]
}

fn coverage(sign: char, shapes: Shapes) -> f32 {
    if sign == ' ' {
        return 0.0;
    }
    if sign == '█' {
        return 1.0;
    }
    let (across, down) = shapes.grid();
    let total = across * down;
    let code = sign as u32;
    // Half blocks
    if sign == '▀' || sign == '▄' {
        return 0.5;
    }
    // Quadrants
    let q_bits = match sign {
        '▘' | '▝' | '▖' | '▗' => 1,
        '▌' | '▐' | '▞' | '▚' => 2,
        '▛' | '▜' | '▙' | '▟' => 3,
        _ => 0,
    };
    if q_bits > 0 && shapes == Shapes::Quadrants {
        return q_bits as f32 / 4.0;
    }
    if total == 8 && (0x1cd00..=0x1cde5).contains(&code) {
        return 0.5;
    }
    0.5
}

fn cell_rgb(cell: Cell, shapes: Shapes) -> [u8; 3] {
    let f = color_rgb(cell.front);
    let b = color_rgb(cell.back);
    let w = coverage(cell.sign, shapes);
    [
        ((1.0 - w) * f32::from(b[0]) + w * f32::from(f[0])).round() as u8,
        ((1.0 - w) * f32::from(b[1]) + w * f32::from(f[1])).round() as u8,
        ((1.0 - w) * f32::from(b[2]) + w * f32::from(f[2])).round() as u8,
    ]
}

fn pair_rgb(pic: &CellPicture, px: u16, py: u16, shapes: Shapes) -> [u8; 3] {
    let x0 = (px / 2) * 2;
    let x1 = (x0 + 1).min(pic.columns.saturating_sub(1));
    let c0 = cell_rgb(pic.cells[usize::from(py) * usize::from(pic.columns) + usize::from(x0)], shapes);
    let c1 = cell_rgb(pic.cells[usize::from(py) * usize::from(pic.columns) + usize::from(x1)], shapes);
    [
        ((u16::from(c0[0]) + u16::from(c1[0])) / 2) as u8,
        ((u16::from(c0[1]) + u16::from(c1[1])) / 2) as u8,
        ((u16::from(c0[2]) + u16::from(c1[2])) / 2) as u8,
    ]
}

fn depth_color(rgb: [u8; 3], depth: Option<Depth>) -> Color {
    match depth {
        Some(Depth::True) => Color::Rgb(rgb[0], rgb[1], rgb[2]),
        Some(Depth::Indexed) => Color::Indexed(16 + 36 * crate::ui::cube(rgb[0]) + 6 * crate::ui::cube(rgb[1]) + crate::ui::cube(rgb[2])),
        None => Color::Reset,
    }
}

/// Active intro animation state in `App`. Dropped as soon as it ends or a key arrives.
pub struct Playing {
    pub animation: &'static dyn Animation,
    /// Fixed or wall clock; `elapsed` overrides real time when `Some`.
    pub fixed: Option<Duration>,
    pub started: std::time::Instant,
    /// Last rendered checkpoint step (`0..=3`), so `tick()` redraws only at step boundaries.
    pub step_seen: Option<usize>,
}

impl Playing {
    pub fn new(animation: &'static dyn Animation) -> Self {
        Playing {
            animation,
            fixed: None,
            started: std::time::Instant::now(),
            step_seen: Some(0),
        }
    }

    pub fn elapsed(&self) -> Duration {
        self.fixed.unwrap_or_else(|| self.started.elapsed())
    }

    pub fn finished(&self) -> bool {
        self.elapsed() >= self.animation.duration()
    }

    pub fn step(&self) -> Option<usize> {
        let elapsed = self.elapsed();
        if elapsed >= self.animation.duration() {
            return None;
        }
        let ms = elapsed.as_millis() as u64;
        self.animation.steps_ms().iter().rposition(|&s| s <= ms)
    }

    /// Time until the next animation checkpoint, for the event loop wait.
    pub fn next_wait(&self) -> Option<Duration> {
        let elapsed = self.elapsed();
        for ms in self.animation.steps_ms().iter().skip(1) {
            let at = Duration::from_millis(*ms);
            if elapsed < at {
                return Some(at - elapsed);
            }
        }
        None
    }
}

/// Whether the user or system asks for reduced motion. Fast: checks environment variables and local config files only.
pub fn reduced_motion() -> bool {
    let config_dir = crate::overlay::real_config_base()
        .map(Path::to_path_buf)
        .or_else(|| std::env::var_os("XDG_CONFIG_HOME").map(std::path::PathBuf::from).filter(|p| p.is_absolute()))
        .or_else(crate::platform::config_base);
    reduced_motion_in(|key| std::env::var(key).ok(), config_dir.as_deref())
}

/// Testable core of `reduced_motion`.
pub fn reduced_motion_in(env: impl Fn(&str) -> Option<String>, config_dir: Option<&Path>) -> bool {
    for key in ["CHILTUIPA_REDUCED_MOTION", "REDUCED_MOTION"] {
        if let Some(val) = env(key) {
            let v = val.trim().to_ascii_lowercase();
            if matches!(v.as_str(), "1" | "true" | "on" | "yes") {
                return true;
            }
            if matches!(v.as_str(), "0" | "false" | "off" | "no") {
                return false;
            }
        }
    }
    if env("GTK_ENABLE_ANIMATIONS").is_some_and(|val| matches!(val.trim().to_ascii_lowercase().as_str(), "0" | "false" | "off" | "no")) {
        return true;
    }
    let Some(dir) = config_dir else {
        return false;
    };
    for sub in ["gtk-3.0/settings.ini", "gtk-4.0/settings.ini"] {
        if std::fs::read_to_string(dir.join(sub)).is_ok_and(|text| gtk_animations_off(&text)) {
            return true;
        }
    }
    std::fs::read_to_string(dir.join("kdeglobals")).is_ok_and(|text| kde_animations_off(&text))
}

fn gtk_animations_off(text: &str) -> bool {
    text.lines().any(|line| {
        let line = line.trim();
        let Some((k, v)) = line.split_once('=') else { return false };
        k.trim() == "gtk-enable-animations" && matches!(v.trim().to_ascii_lowercase().as_str(), "0" | "false" | "off" | "no")
    })
}

fn kde_animations_off(text: &str) -> bool {
    let mut in_kde = false;
    for line in text.lines() {
        let line = line.trim();
        if line.starts_with('[') && line.ends_with(']') {
            in_kde = line == "[KDE]";
            continue;
        }
        if !in_kde {
            continue;
        }
        let Some((k, v)) = line.split_once('=') else { continue };
        if k.trim() == "AnimationDurationFactor" && v.trim().parse::<f32>().is_ok_and(|factor| factor <= 0.0) {
            return true;
        }
    }
    false
}

/// Whether the terminal runs over a slow line (SSH or low serial baud rate).
pub fn slow_line() -> bool {
    slow_line_in(|key| std::env::var(key).ok()) || low_baud()
}

/// Testable environment check for `slow_line`.
pub fn slow_line_in(env: impl Fn(&str) -> Option<String>) -> bool {
    ["SSH_CONNECTION", "SSH_CLIENT", "SSH_TTY"]
        .into_iter()
        .any(|key| env(key).is_some_and(|v| !v.is_empty()))
}

#[cfg(unix)]
fn low_baud() -> bool {
    let mut termios = std::mem::MaybeUninit::<libc::termios>::uninit();
    // SAFETY: stdout fd 1; termios is initialised when tcgetattr returns 0.
    let ok = unsafe { libc::tcgetattr(1, termios.as_mut_ptr()) } == 0;
    if !ok {
        return false;
    }
    // SAFETY: tcgetattr succeeded above.
    let termios = unsafe { termios.assume_init() };
    // SAFETY: valid termios struct.
    let speed = unsafe { libc::cfgetospeed(&termios) };
    speed != 0 && speed < libc::B38400
}

#[cfg(not(unix))]
fn low_baud() -> bool {
    false
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::scale;
    use image::{Rgb, RgbImage};

    /// Checks every rule of the frame against every registered animation.
    #[test]
    fn every_animation_follows_the_frame_rules() {
        let img = RgbImage::from_fn(60, 60, |x, y| Rgb([(x * 4) as u8, (y * 4) as u8, 160]));
        let linear = scale::resize(&img, 24, 24);
        let pic = crate::cells::picture(&linear, Shapes::Quadrants, Depth::True);

        let all = animations();
        assert!(!all.is_empty());
        let mut seen_names = Vec::new();
        for anim in all {
            assert!(!anim.name().is_empty() && anim.name().chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-'));
            assert!(!seen_names.contains(&anim.name()), "duplicate animation name {}", anim.name());
            seen_names.push(anim.name());
            let max_dur = if anim.name() == "matrix" { 2200 } else { 1500 };
            assert!(anim.duration() <= Duration::from_millis(max_dur), "{}: duration {:?}", anim.name(), anim.duration());

            // Check at 40 columns and 200 columns, with true color, 256 colors, and missing cover cells.
            for (w, h) in [(40u16, 14u16), (200, 50), (20, 8)] {
                let area = Rect::new(0, 0, w, h);
                let mut target = Buffer::empty(area);
                for y in 0..h {
                    for x in 0..w {
                        target[(x, y)].set_char('t').set_fg(Color::Rgb(200, 200, 200)).set_bg(Color::Rgb(10, 10, 10));
                    }
                }
                let cover_rect = Rect::new(2, 2, 12.min(w.saturating_sub(2)), 6.min(h.saturating_sub(2)));
                let slots = [CoverSlot { area: cover_rect, lines: cover_rect.height, cells: Some(&pic) }];
                let empty_slots = [CoverSlot { area: cover_rect, lines: cover_rect.height, cells: None }];

                for depth in [Some(Depth::True), Some(Depth::Indexed), None] {
                    for cov in [&slots[..], &empty_slots[..]] {
                        for &ms in anim.steps_ms() {
                            let mut out = target.clone();
                            let ctx = Context {
                                elapsed: Duration::from_millis(ms),
                                area,
                                depth,
                                shapes: Shapes::Octants,
                                dark: true,
                                is_pictures: false,
                                covers: cov,
                            };
                            anim.draw(&ctx, &target, &mut out);
                            // Last picture is exactly the real page.
                            if Duration::from_millis(ms) >= anim.duration() {
                                assert_eq!(out, target, "{} at {ms}ms ({w}x{h})", anim.name());
                            }
                            // No control characters or kitty placeholder injected by the animation.
                            for cell in out.content() {
                                assert!(!cell.symbol().chars().any(|c| c.is_control() || c == '\u{10EEEE}'));
                            }
                        }
                    }
                }
            }
        }
    }

    #[test]
    fn sharpen_steps_differ_at_0_04_08_12_and_15_seconds() {
        let img = RgbImage::from_fn(60, 60, |x, y| Rgb([(x * 4) as u8, 200 - (y * 3) as u8, 80]));
        let linear = scale::resize(&img, 16, 16);
        let pic = crate::cells::picture(&linear, Shapes::Quadrants, Depth::True);
        let area = Rect::new(0, 0, 20, 12);
        let mut target = Buffer::empty(area);
        pic.draw(Rect::new(2, 1, 8, 8), &mut target);
        let slots = [CoverSlot { area: Rect::new(2, 1, 8, 8), lines: 8, cells: Some(&pic) }];
        let mut frames = Vec::new();
        for ms in STEPS_MS {
            let mut out = target.clone();
            let ctx = Context {
                elapsed: Duration::from_millis(ms),
                area,
                depth: Some(Depth::True),
                shapes: Shapes::Quadrants,
                dark: true,
                is_pictures: false,
                covers: &slots,
            };
            SHARPEN.draw(&ctx, &target, &mut out);
            frames.push(out);
        }
        // Step 0 uses only grey characters from RAMP.
        for y in 1..9 {
            for x in 2..10 {
                let c = frames[0][(x, y)].symbol().chars().next().unwrap();
                assert!(RAMP.contains(&c), "unexpected char at 0ms: {c:?}");
                assert_eq!(frames[0][(x, y)].fg, Color::Rgb(168, 168, 168));
            }
        }
        // Step 1 uses the same characters in cover colours.
        let mut colored = false;
        for y in 1..9 {
            for x in 2..10 {
                assert_eq!(frames[1][(x, y)].symbol(), frames[0][(x, y)].symbol());
                if frames[1][(x, y)].fg != Color::Rgb(168, 168, 168) {
                    colored = true;
                }
            }
        }
        assert!(colored, "0.4s step must carry cover colours");
        // Every consecutive step changes the buffer, and 1.5s matches target.
        for i in 0..4 {
            assert_ne!(frames[i], frames[i + 1], "step {} and {} did not differ", STEPS_MS[i], STEPS_MS[i + 1]);
        }
        assert_eq!(frames[4], target);
    }

    #[test]
    fn release_version_and_repair_rules_work() {
        let dev = current_release("0.1.0");
        assert_eq!(dev.version, "0.5.0");
        assert!(!dev.repair);
        assert!(dev.release.is_some());

        let rc = current_release("0.5.0~rc1");
        assert_eq!(rc.version, "0.5.0");
        assert!(!rc.repair);

        let repair = current_release("0.5.1");
        assert_eq!(repair.version, "0.5.1");
        assert!(repair.repair);

        let line = line_for(&dev.version, dev.release);
        assert!(line.starts_with("New in 0.5.0: :q closes the window, chiltuipa keeps running in the background. :qa ends it."));
        assert!(line.contains(CHANGES_URL));

        assert!(find_animation("").is_some());
        assert_eq!(find_animation("").unwrap().1.name(), "sharpen");
        assert!(find_animation("sharpen").is_some());
        assert!(find_animation("0.5.0").is_some());
        assert!(find_animation("matrix").is_some());
        assert_eq!(find_animation("matrix").unwrap().1.name(), "matrix");
        assert!(find_animation("unknown").is_none());
    }

    #[test]
    fn reduced_motion_and_slow_line_checks() {
        let no_env = |_: &str| None;
        assert!(!reduced_motion_in(no_env, None));
        assert!(reduced_motion_in(|k| (k == "CHILTUIPA_REDUCED_MOTION").then(|| "1".into()), None));
        assert!(reduced_motion_in(|k| (k == "GTK_ENABLE_ANIMATIONS").then(|| "0".into()), None));

        let root = std::env::temp_dir().join(format!("chiltuipa-rm-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(root.join("gtk-4.0")).unwrap();
        std::fs::write(root.join("gtk-4.0/settings.ini"), "[Settings]\ngtk-enable-animations=false\n").unwrap();
        assert!(reduced_motion_in(no_env, Some(&root)));
        let _ = std::fs::remove_dir_all(&root);

        let kde = std::env::temp_dir().join(format!("chiltuipa-kde-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&kde);
        std::fs::create_dir_all(&kde).unwrap();
        std::fs::write(kde.join("kdeglobals"), "[KDE]\nAnimationDurationFactor=0\n").unwrap();
        assert!(reduced_motion_in(no_env, Some(&kde)));
        let _ = std::fs::remove_dir_all(&kde);

        assert!(!slow_line_in(no_env));
        assert!(slow_line_in(|k| (k == "SSH_CONNECTION").then(|| "1.2.3.4 1 2 3".into())));
    }
}
