//! The program in a pseudo-terminal, which tmux is: real SGR mouse reports go in as bytes, the
//! screen and the terminal's own mouse mode come out. tmux reports the mouse modes of the pane
//! (`mouse_any_flag` and the others), so "the terminal is put back" is read from the terminal.
#![cfg(unix)]

mod common;

use std::path::PathBuf;
use std::process::{Command, Output};
use std::time::{Duration, Instant};
use unicode_width::UnicodeWidthStr;

struct Pane {
    socket: PathBuf,
    root: PathBuf,
}

impl Pane {
    /// A window of 80 by 24 running the program with these arguments over the test library.
    fn start(name: &str, args: &str, config: Option<&str>) -> Pane {
        let root = std::env::temp_dir().join(format!("chiltuipa-mouse-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        common::library(&root.join("music"));
        if let Some(config) = config {
            std::fs::create_dir_all(root.join("config/chiltuipa")).unwrap();
            std::fs::write(root.join("config/chiltuipa/config"), config).unwrap();
        }
        let pane = Pane { socket: root.join("tmux"), root };
        let command = format!(
            "env -u DISPLAY -u WAYLAND_DISPLAY DBUS_SESSION_BUS_ADDRESS=unix:path=/dev/null CHILPA_DEV=1 CHILPA_CAPTURE_REALTIME=1 XDG_CONFIG_HOME={0}/config XDG_DATA_HOME={0}/data XDG_CACHE_HOME={0}/cache TMPDIR={0} {1} --add {0}/music --output file:capture --log {0}/log {2}; echo left with $?; sleep 60",
            pane.root.display(), env!("CARGO_BIN_EXE_chiltuipa"), args
        );
        let started = pane.tmux(&["-f", "/dev/null", "new-session", "-d", "-s", "chilpa", "-x", "80", "-y", "24", &command]);
        assert!(started.status.success(), "{}", String::from_utf8_lossy(&started.stderr));
        pane
    }

    fn tmux(&self, args: &[&str]) -> Output {
        Command::new("tmux").arg("-S").arg(&self.socket).args(args).output().expect("tmux is needed for this test")
    }

    fn keys(&self, keys: &[&str]) {
        let mut args = vec!["send-keys", "-t", "chilpa"];
        args.extend(keys);
        assert!(self.tmux(&args).status.success());
    }

    /// Bytes, as the terminal would send them.
    fn send(&self, bytes: &str) {
        assert!(self.tmux(&["send-keys", "-t", "chilpa", "-l", bytes]).status.success());
    }

    /// A press and its release at a cell (counted from 0).
    fn click(&self, x: u16, y: u16) -> String {
        format!("\x1b[<0;{};{}M\x1b[<0;{};{}m", x + 1, y + 1, x + 1, y + 1)
    }

    fn wheel(&self, down: bool, x: u16, y: u16) -> String {
        format!("\x1b[<{};{};{}M", if down { 65 } else { 64 }, x + 1, y + 1)
    }

    fn screen(&self) -> String {
        String::from_utf8_lossy(&self.tmux(&["capture-pane", "-p", "-t", "chilpa"]).stdout).into_owned()
    }

    fn ask(&self, what: &str) -> String {
        String::from_utf8_lossy(&self.tmux(&["display-message", "-p", "-t", "chilpa", what]).stdout).trim().to_string()
    }

    /// Which mouse modes the pane has on: "any standard button all sgr".
    fn modes(&self) -> String {
        self.ask("#{mouse_any_flag}#{mouse_standard_flag}#{mouse_button_flag}#{mouse_all_flag}#{mouse_sgr_flag}")
    }

    /// With `MOUSE_PROOF=1` and `--nocapture`: the screen as text at this point, for a pull request.
    fn show(&self, what: &str) {
        if std::env::var_os("MOUSE_PROOF").is_some() {
            let screen: Vec<String> = self.screen().lines().take(9).map(|l| l.chars().take(52).collect::<String>().trim_end().to_string()).collect();
            println!("--- {what} (terminal cursor on screen row {}, mouse modes {})\n{}", self.cursor_row(), self.modes(), screen.join("\n"));
        }
    }

    fn cursor_row(&self) -> u16 {
        self.ask("#{cursor_y}").parse().unwrap()
    }

    fn until(&self, what: &str, done: impl Fn(&Pane) -> bool) {
        let until = Instant::now() + Duration::from_secs(40);
        while !done(self) {
            assert!(Instant::now() < until, "never: {what}\n{}", self.screen());
            std::thread::sleep(Duration::from_millis(100));
        }
    }

    fn wait(&self, word: &str) -> String {
        self.until(word, |pane| pane.screen().contains(word));
        self.screen()
    }

    /// The program's own process, the child of the shell tmux started.
    fn pid(&self) -> String {
        let shell = self.ask("#{pane_pid}");
        String::from_utf8_lossy(&Command::new("pgrep").args(["-P", &shell]).output().unwrap().stdout).lines().next().unwrap_or_default().to_string()
    }

    fn signal(&self, name: &str) {
        assert!(Command::new("kill").args([&format!("-{name}"), &self.pid()]).status().unwrap().success());
    }

    /// The display column of `name` on the tab bar. tmux omits placeholder cells after wide signs.
    fn tab_column(&self, name: &str) -> u16 {
        let screen = self.screen();
        let line = screen.lines().next().unwrap();
        line[..line.find(name).unwrap()].width() as u16 + 1
    }

    /// Opens the Tracks tab by a click on its name.
    fn tracks(&self) {
        self.wait("Tracks");
        let at = self.tab_column("Tracks");
        self.send(&self.click(at, 0));
        self.wait("0:30");
    }
}

impl Drop for Pane {
    fn drop(&mut self) {
        self.tmux(&["kill-server"]);
        let _ = std::fs::remove_dir_all(&self.root);
    }
}


#[test]
fn clicks_the_wheel_tabs_and_the_progress_line_work_in_a_terminal_and_it_is_put_back() {
    let pane = Pane::start("use", "", Some("start = albums\n"));
    pane.wait("Morning Field");
    assert_eq!(pane.modes(), "11001", "reporting is on in the window: clicks and the wheel, in the SGR form");
    // A click on the name of a tab opens it.
    let at = pane.tab_column("Artists");
    pane.send(&pane.click(at, 0));
    pane.wait("1 album");
    pane.tracks();
    let first = pane.cursor_row();
    assert_eq!(first, 1, "the cursor is on the first row");
    // A click on the third row (screen row 3) selects row 3: the terminal's cursor is there.
    pane.send(&pane.click(12, 3));
    pane.until("the cursor on row 3", |pane| pane.cursor_row() == 3);
    pane.show("after a click on screen row 3");
    // The wheel moves three rows a notch, both ways.
    pane.send(&pane.wheel(true, 12, 3));
    pane.until("the wheel down", |pane| pane.cursor_row() == 6);
    pane.show("after one notch of the wheel down");
    pane.send(&pane.wheel(false, 12, 3));
    pane.until("the wheel up", |pane| pane.cursor_row() == 3);
    pane.show("after one notch of the wheel up");
    // A click far to the right in the row, as long as the list is wide.
    pane.send(&pane.click(44, 4));
    pane.until("a column at the right of the row", |pane| pane.cursor_row() == 4);

    // Reports that are not whole, not numbers or not on the screen change nothing, show nothing.
    for bad in ["\x1b[<0;99999999999;1M", "\x1b[<0;1M", "\x1b[<x;y;zM", "\x1b[<0;300;300M", "\x1b[<0;0;0M", "\x1b[<99;5;5M", "\x1b[<0;5;5X"] {
        pane.send(bad);
        std::thread::sleep(Duration::from_millis(150));
        let screen = pane.screen();
        assert!(screen.contains("Dew") && !screen.contains("[<") && !screen.contains('\u{1b}'), "{bad:?} shows:\n{screen}");
        assert_eq!(pane.cursor_row(), 4, "{bad:?} moved the cursor");
    }
    // A report cut short, finished by the next one, is read as a whole report or dropped: never as text.
    pane.send("\x1b[<0;5");
    std::thread::sleep(Duration::from_millis(150));
    pane.send(&pane.click(12, 2));
    std::thread::sleep(Duration::from_millis(300));
    assert!(!pane.screen().contains("[<"), "{}", pane.screen());

    // Two presses at once on a row play it; the click on the progress line then seeks.
    pane.send(&format!("{}{}", pane.click(12, 2), pane.click(12, 2)));
    pane.wait("Unchanged samples");
    pane.show("after a double click on screen row 2");
    assert!(pane.screen().contains("▶ Gate"), "the row at screen row 2 plays:\n{}", pane.screen());
    let screen = pane.screen();
    let (y, line) = screen.lines().enumerate().find(|(_, line)| line.contains("0:30") && line.contains('─')).unwrap();
    let chars: Vec<char> = line.chars().collect();
    let start = chars.iter().position(|c| *c == '━' || *c == '─').unwrap();
    let end = chars.iter().rposition(|c| *c == '─' || *c == '━').unwrap();
    pane.send(&pane.click(((start + end) / 2) as u16, y as u16));
    pane.until("the seek to about the middle", |pane| {
        let line = pane.screen().lines().find(|line| line.contains("0:30") && line.contains('─')).unwrap_or_default().to_string();
        line.split_whitespace().find_map(|word| word.strip_prefix("0:")).and_then(|s| s.parse::<u32>().ok()).is_some_and(|s| (12..24).contains(&s))
    });

    // Quit: the terminal reports no mouse mode.
    pane.keys(&["C-q"]);
    let last = pane.wait("left with 0");
    assert!(!last.contains("Dew"), "{last}");
    assert_eq!(pane.modes(), "00000", "the mouse modes are still on after quit");
}

#[test]
fn the_mouse_off_by_flag_by_setting_and_by_command_leaves_the_terminal_its_own() {
    // The flag.
    let pane = Pane::start("flag", "--no-mouse", Some("start = albums\n"));
    pane.wait("Morning Field");
    assert_eq!(pane.modes(), "00000");
    pane.send(&pane.click(12, 1));
    std::thread::sleep(Duration::from_millis(300));
    assert_eq!(pane.cursor_row(), 1);
    drop(pane);
    // The setting in the config file.
    let pane = Pane::start("setting", "", Some("start = albums\nmouse = off\n"));
    pane.wait("Morning Field");
    assert_eq!(pane.modes(), "00000");
    drop(pane);
    // The command, both ways, and the setting is kept.
    let pane = Pane::start("command", "", Some("start = albums\n"));
    pane.wait("Morning Field");
    assert_eq!(pane.modes(), "11001");
    pane.keys(&[":", "m", "o", "u", "s", "e", " ", "o", "f", "f", "Enter"]);
    pane.until("reporting off", |pane| pane.modes() == "00000");
    pane.keys(&[":", "m", "o", "u", "s", "e", " ", "o", "n", "Enter"]);
    pane.until("reporting on", |pane| pane.modes() == "11001");
    pane.keys(&[":", "m", "o", "u", "s", "e", " ", "o", "f", "f", "Enter"]);
    pane.until("off again", |pane| pane.modes() == "00000");
    let config = std::fs::read_to_string(pane.root.join("config/chiltuipa/config")).unwrap();
    assert!(config.contains("mouse = off"), "{config}");
}

#[test]
fn the_terminal_is_put_back_on_a_closed_terminal_a_stop_and_the_signals() {
    // SIGTERM and SIGHUP end the window in order.
    for signal in ["TERM", "HUP"] {
        let pane = Pane::start(&format!("sig{signal}"), "", Some("start = albums\n"));
        pane.wait("Morning Field");
        assert_eq!(pane.modes(), "11001");
        pane.signal(signal);
        pane.wait("left with 0");
        assert_eq!(pane.modes(), "00000", "SIG{signal} left the mouse on");
    }
    // A stop gives the terminal back before the process stops, and takes it again on continue.
    let pane = Pane::start("stop", "", Some("start = albums\n"));
    pane.wait("Morning Field");
    assert_eq!(pane.modes(), "11001");
    pane.signal("TSTP");
    pane.until("the mouse off while stopped", |pane| pane.modes() == "00000");
    pane.signal("CONT");
    pane.until("the mouse on again", |pane| pane.modes() == "11001");
    pane.wait("Morning Field");
    pane.send(&pane.click(12, 2));
    pane.until("a click after the continue", |pane| pane.cursor_row() == 2);
    pane.keys(&["C-q"]);
    pane.wait("left with 0");
    assert_eq!(pane.modes(), "00000");
}

/// A paste longer than one read of the terminal, in pieces, while kitty pictures are on their way and wait for their
/// second frame: it stays a paste, its line breaks press no Enter, and a mouse report behind it still counts.
#[test]
fn a_long_paste_in_pieces_and_a_mouse_report_survive_a_new_picture() {
    let pane = Pane::start("paste", "--art kitty", Some("start = albums\n"));
    pane.wait("Morning Field");
    pane.keys(&[":"]);
    // Each line would end the program if its break were read as Enter.
    let text = "quit\r".repeat(400);
    assert!(text.len() > 1024);
    pane.send("\x1b[200~");
    for piece in text.as_bytes().chunks(300) {
        pane.send(std::str::from_utf8(piece).unwrap());
        std::thread::sleep(Duration::from_millis(20));
    }
    pane.send("\x1b[201~");
    pane.wait("quitquitquit");
    std::thread::sleep(Duration::from_millis(500));
    let screen = pane.screen();
    assert!(!screen.contains("left with") && screen.contains("quitquitquit"), "a line break of the paste was a key:\n{screen}");
    pane.keys(&["Escape"]);
    pane.until("the command line closed", |pane| !pane.screen().contains("quitquit"));
    // Another row brings another picture; the click comes right behind it.
    pane.keys(&["Down"]);
    let at = pane.tab_column("Artists");
    pane.send(&pane.click(at, 0));
    pane.wait("1 album");
}
