//! The program itself in a Windows pseudo-console (ConPTY), as Windows Terminal starts it: the first
//! page, a song played to the file output bit for bit, and a clean terminal after `:q`.
//! The same as tests/end_to_end.rs, which needs tmux.
#![cfg(windows)]

mod common;

use std::io::{Read, Write};
use std::os::windows::io::FromRawHandle;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use windows_sys::Win32::Foundation::{CloseHandle, HANDLE, INVALID_HANDLE_VALUE, WAIT_OBJECT_0};
use windows_sys::Win32::System::Console::{ClosePseudoConsole, CreatePseudoConsole, COORD, HPCON};
use windows_sys::Win32::System::Pipes::CreatePipe;
use windows_sys::Win32::System::Threading::{
    CreateProcessW, GetExitCodeProcess, InitializeProcThreadAttributeList, TerminateProcess, UpdateProcThreadAttribute, WaitForSingleObject,
    EXTENDED_STARTUPINFO_PRESENT, PROCESS_INFORMATION, PROC_THREAD_ATTRIBUTE_PSEUDOCONSOLE, STARTF_USESTDHANDLES, STARTUPINFOEXW,
};

/// A program in a console of 80 by 24, and all it wrote.
struct Console {
    console: HPCON,
    process: HANDLE,
    keys: std::fs::File,
    said: Arc<Mutex<Vec<u8>>>,
}

/// The screen after all that was written: the console sends only what changed, so a word is seldom in it whole.
fn screen(said: &str) -> String {
    let mut cells = vec![vec![' '; 80]; 24];
    let (mut row, mut column) = (0usize, 0usize);
    let mut rest = said.chars().peekable();
    while let Some(c) = rest.next() {
        match c {
            '\r' => column = 0,
            '\n' => row = (row + 1).min(23),
            '\u{8}' => column = column.saturating_sub(1),
            '\u{1b}' => match rest.next() {
                Some('[') => {
                    let mut numbers = String::new();
                    let mut end = ' ';
                    for c in rest.by_ref() {
                        if c.is_ascii_alphabetic() {
                            end = c;
                            break;
                        }
                        numbers.push(c);
                    }
                    let number = |at: usize| numbers.split(';').nth(at).and_then(|n| n.parse::<usize>().ok()).unwrap_or(1).max(1);
                    match end {
                        'H' => (row, column) = ((number(0) - 1).min(23), (number(1) - 1).min(79)),
                        'C' => column = (column + number(0)).min(79),
                        'A' => row = row.saturating_sub(number(0)),
                        'B' => row = (row + number(0)).min(23),
                        'K' => cells[row][column.min(79)..].fill(' '),
                        'X' => (column..(column + number(0)).min(80)).for_each(|at| cells[row][at] = ' '),
                        'J' => cells.iter_mut().for_each(|line| line.fill(' ')),
                        _ => {}
                    }
                }
                // A title: up to its end.
                Some(']') => while rest.next().is_some_and(|c| c != '\u{7}' && c != '\\') {},
                _ => {}
            },
            c if !c.is_control() => {
                if column < 80 {
                    cells[row][column] = c;
                }
                column += unicode_width::UnicodeWidthChar::width(c).unwrap_or(0);
            }
            _ => {}
        }
    }
    cells.into_iter().map(|line| line.into_iter().collect::<String>().trim_end().to_string() + "\n").collect()
}

impl Console {
    fn start(command: &str) -> Console {
        // SAFETY: every pointer is to a value that lives for its call; the handles made here are owned by
        // the value returned, the two ends the console took are closed.
        unsafe {
            let (mut their_in, mut our_in, mut our_out, mut their_out): (HANDLE, HANDLE, HANDLE, HANDLE) = std::mem::zeroed();
            assert!(CreatePipe(&mut their_in, &mut our_in, std::ptr::null(), 0) != 0 && CreatePipe(&mut our_out, &mut their_out, std::ptr::null(), 0) != 0);
            let mut console: HPCON = std::mem::zeroed();
            assert_eq!(CreatePseudoConsole(COORD { X: 80, Y: 24 }, their_in, their_out, 0, &mut console), 0);
            CloseHandle(their_in);
            CloseHandle(their_out);
            let mut size = 0;
            InitializeProcThreadAttributeList(std::ptr::null_mut(), 1, 0, &mut size);
            let mut list = vec![0usize; size.div_ceil(size_of::<usize>())];
            let mut startup: STARTUPINFOEXW = std::mem::zeroed();
            startup.StartupInfo.cb = size_of::<STARTUPINFOEXW>() as u32;
            // Or the program gets the redirected output of the test instead of the console's.
            startup.StartupInfo.dwFlags = STARTF_USESTDHANDLES;
            startup.StartupInfo.hStdInput = INVALID_HANDLE_VALUE;
            startup.StartupInfo.hStdOutput = INVALID_HANDLE_VALUE;
            startup.StartupInfo.hStdError = INVALID_HANDLE_VALUE;
            startup.lpAttributeList = list.as_mut_ptr().cast();
            assert!(InitializeProcThreadAttributeList(startup.lpAttributeList, 1, 0, &mut size) != 0);
            assert!(UpdateProcThreadAttribute(startup.lpAttributeList, 0, PROC_THREAD_ATTRIBUTE_PSEUDOCONSOLE as usize, console as *const _, size_of::<HPCON>(), std::ptr::null_mut(), std::ptr::null()) != 0);
            let mut line: Vec<u16> = command.encode_utf16().chain([0]).collect();
            let mut started: PROCESS_INFORMATION = std::mem::zeroed();
            let made = CreateProcessW(std::ptr::null(), line.as_mut_ptr(), std::ptr::null(), std::ptr::null(), 0, EXTENDED_STARTUPINFO_PRESENT, std::ptr::null(), std::ptr::null(), &startup.StartupInfo, &mut started);
            assert!(made != 0, "{}", std::io::Error::last_os_error());
            CloseHandle(started.hThread);
            let said = Arc::new(Mutex::new(Vec::new()));
            let (mut out, into) = (std::fs::File::from_raw_handle(our_out), said.clone());
            std::thread::spawn(move || {
                let mut some = [0u8; 4096];
                while let Ok(n @ 1..) = out.read(&mut some) {
                    into.lock().unwrap().extend_from_slice(&some[..n]);
                }
            });
            Console { console, process: started.hProcess, keys: std::fs::File::from_raw_handle(our_in), said }
        }
    }

    fn text(&self) -> String {
        String::from_utf8_lossy(&self.said.lock().unwrap()).into_owned()
    }

    fn keys(&mut self, keys: &str) {
        self.keys.write_all(keys.as_bytes()).unwrap();
        self.keys.flush().unwrap();
    }

    /// Waits for a word on the screen.
    fn wait(&self, word: &str) {
        let until = Instant::now() + Duration::from_secs(60);
        while !screen(&self.text()).contains(word) {
            assert!(Instant::now() < until, "{word:?} never came:\n{}", screen(&self.text()));
            std::thread::sleep(Duration::from_millis(100));
        }
    }

    /// What closing the window does.
    fn close(&mut self) {
        // SAFETY: the console belongs to this value and is closed once.
        unsafe { ClosePseudoConsole(std::mem::take(&mut self.console)) };
    }

    fn end(&self) -> u32 {
        self.end_within(Duration::from_secs(15))
    }

    fn end_within(&self, limit: Duration) -> u32 {
        let mut code = 0;
        // SAFETY: the process handle is open until this value is dropped.
        unsafe {
            assert_eq!(WaitForSingleObject(self.process, limit.as_millis() as u32), WAIT_OBJECT_0, "still running after {limit:?}: {:?}", self.text());
            GetExitCodeProcess(self.process, &mut code);
        }
        code
    }
}

impl Drop for Console {
    fn drop(&mut self) {
        // SAFETY: both handles belong to this value; a process that ended already refuses the call.
        unsafe {
            TerminateProcess(self.process, 1);
            CloseHandle(self.process);
            if self.console != 0 {
                ClosePseudoConsole(self.console);
            }
        }
    }
}

#[test]
fn from_an_empty_profile_to_the_right_samples_and_a_clean_terminal() {
    let root = std::env::temp_dir().join(format!("chiltuipa-conpty-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    common::library(&root.join("music"));
    for (name, folder) in [("XDG_CONFIG_HOME", "config"), ("XDG_DATA_HOME", "data"), ("XDG_CACHE_HOME", "cache"), ("TMP", ""), ("TEMP", ""), ("TMPDIR", "")] {
        std::env::set_var(name, root.join(folder));
    }
    std::env::set_var("CHILPA_DEV", "1");
    std::env::set_var("CHILPA_CAPTURE_REALTIME", "1");
    // A song given on the command line is opened without reading a library, so the page does not depend on what arrives when.
    let command = format!("\"{}\" --output file:capture --log \"{1}\\log\" \"{1}\\music\\Anna Bell\\Morning Field\\1 Dew.wav\"", env!("CARGO_BIN_EXE_chiltuipa"), root.display());
    let mut console = Console::start(&command);
    let log = || std::fs::read_to_string(root.join("log")).unwrap_or_default();

    console.wait("Dew");
    console.keys("\r");
    console.wait("Unchanged samples");
    console.wait("0:03");
    println!("{}", screen(&console.text()));
    // A second program on this profile is refused, and says why.
    let second = Console::start(&command);
    second.wait("already running");
    assert_eq!(second.end(), 1);

    console.keys(":q\r");
    assert_eq!(console.end(), 0, "{}", log());
    std::thread::sleep(Duration::from_millis(500));
    let last = console.text();
    assert!(last.contains("\x1b[?1049l"), "the other screen was not left: {last:?}");
    assert!(last.rfind("\x1b[?25h") > last.rfind("\x1b[?25l"), "the cursor is not shown: {last:?}");

    let captured = std::fs::read(root.join("chilpa-capture.raw")).expect("the capture");
    let file = std::fs::read(root.join("music/Anna Bell/Morning Field/1 Dew.wav")).unwrap();
    let at = file.windows(4).position(|w| w == b"data").unwrap() + 8;
    let seconds = 2 * 44_100 * 4;
    assert!(captured.len() > seconds, "{} bytes", captured.len());
    assert!(captured[..seconds] == file[at..at + seconds], "the samples are not the file's");
    assert!(log().contains("first frame after"), "{}", log());
    println!("{}", log().lines().filter(|line| line.contains("first frame")).collect::<String>());
    drop((console, second));

    // The window is closed while the program runs: it leaves in order within the five seconds Windows allows.
    let mut closed = Console::start(&command);
    closed.wait("Dew");
    closed.close();
    assert_eq!(closed.end_within(Duration::from_secs(5)), 0, "{}", log());

    // --keep-playing says background play is unavailable and still opens the window normally.
    let keep_command = format!("\"{}\" --keep-playing --output file:capture --log \"{1}\\log\" \"{1}\\music\\Anna Bell\\Morning Field\\1 Dew.wav\"", env!("CARGO_BIN_EXE_chiltuipa"), root.display());
    let mut kept = Console::start(&keep_command);
    kept.wait("Dew");
    let keep_out = kept.text();
    assert!(keep_out.contains("not available on this system yet"), "missing unavailable notice in {keep_out:?}");
    assert!(keep_out.contains("it stops when this window closes."), "missing stop notice in {keep_out:?}");
    kept.keys(":q\r");
    assert_eq!(kept.end(), 0, "{}", log());
    let _ = std::fs::remove_dir_all(&root);
}
