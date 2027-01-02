//! `chiltuipa`: a music player for your terminal.

use chilpa_api::Chilpa;
use chiltuipa::app::App;
use chiltuipa::player::front::Front;
use chiltuipa::player::process::settle_settings;
use chiltuipa::reader::{Reader, Wanted};
use chiltuipa::term;
use crossterm::event::{self, DisableBracketedPaste, EnableBracketedPaste, Event, KeyEventKind, KeyboardEnhancementFlags, PopKeyboardEnhancementFlags, PushKeyboardEnhancementFlags};
use crossterm::terminal::{disable_raw_mode, enable_raw_mode, EnterAlternateScreen, LeaveAlternateScreen};
use crossterm::{execute, queue};
use std::io::{stdin, stdout, IsTerminal, Write};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

/// How often the facade is asked what happened: the desktop's own tick.
const TICK: Duration = Duration::from_millis(250);
/// The same while a cover or a page is on its way.
const SOON: Duration = Duration::from_millis(20);

/// When a picture sent through tmux has arrived.
const SETTLED: Duration = Duration::from_millis(300);

/// How long after the start the servers wait for a library that another program writes to. A scan lets go of it for
/// moments only, which may never be seen from here; Chilpa then waits for one itself.
const SERVERS_PATIENCE: Duration = Duration::from_secs(30);

static LEAVE: AtomicBool = AtomicBool::new(false);
/// A stop (SIGTSTP) came in: the terminal is given back before the process stops.
static SUSPEND: AtomicBool = AtomicBool::new(false);
/// This window is a client of the player: it never drops its facade.
static CLIENT: AtomicBool = AtomicBool::new(false);

#[derive(Default)]
struct Options {
    add: Vec<PathBuf>,
    output: Option<String>,
    outputs: bool,
    art: term::Wanted,
    reader: Option<Wanted>,
    probe: bool,
    no_mouse: bool,
    keep_playing: bool,
    /// What was given to play: files and folders, or one link.
    open: Option<chilpa_chiltuipa_open::Target>,
    upgrade_library: bool,
    /// The words of `--play`, and those of `--swarm`.
    play: Option<String>,
    swarm: Option<String>,
    /// The address of `--radio`.
    radio: Option<String>,
    /// The files of `--import-playlist`.
    import: Vec<PathBuf>,
    #[cfg_attr(not(unix), allow(dead_code))]
    log: Option<PathBuf>,
}

/// Text that is read by another program (`man`, a shell, a package build): a short write is an error, a reader that
/// stops early (`| head`) is no reason to panic.
fn print_and_leave(text: &str) -> ! {
    let mut out = stdout();
    std::process::exit(i32::from(out.write_all(text.as_bytes()).and_then(|()| out.flush()).is_err()))
}

fn options(args: &[std::ffi::OsString]) -> Result<Options, String> {
    let mut found = Options::default();
    let mut args = args.iter().cloned();
    let mut words: Vec<String> = Vec::new();
    while let Some(arg) = args.next() {
        let mut value = || args.next().ok_or_else(|| format!("{} needs a value", chilpa_chiltuipa_open::plain(&arg.to_string_lossy().escape_debug().to_string(), 100)));
        match arg.to_str() {
            Some("--add") => found.add.push(value()?.into()),
            Some("--output") => found.output = Some(value()?.to_string_lossy().into_owned()),
            Some("--outputs") => found.outputs = true,
            Some("--art") => found.art = value()?.to_str().and_then(term::Wanted::named).ok_or("--art takes auto, kitty, iterm, sixel, cells or off")?,
            Some("--screen-reader") => found.reader = Some(value()?.to_str().and_then(Wanted::named).ok_or("--screen-reader takes auto, on or off")?),
            Some("--play") => found.play = Some(value()?.to_string_lossy().into_owned()),
            Some("--swarm") => found.swarm = Some(value()?.to_string_lossy().into_owned()),
            Some("--radio") => found.radio = Some(value()?.to_string_lossy().into_owned()),
            Some("--import-playlist") => found.import.push(value()?.into()),
            Some("--language") => {
                let _ = value()?;
            }
            Some("--probe") => found.probe = true,
            Some("--check-theme") => {
                let path = PathBuf::from(value()?);
                match chiltuipa::ui::theme_file::load_path(&path) {
                    Ok(tf) => print_and_leave(&tf.report(&path.display().to_string())),
                    Err(e) => {
                        eprintln!("{e}");
                        std::process::exit(1);
                    }
                }
            }
            Some("--no-mouse") => found.no_mouse = true,
            Some("--keep-playing") => found.keep_playing = true,
            Some("--headless") => {}
            Some("--upgrade-library") => found.upgrade_library = true,
            Some("--log") => found.log = Some(value()?.into()),
            // After "--" every word is a file, also one that looks like an option.
            Some("--") => {
                for rest in args.by_ref() {
                    words.push(rest.to_str().ok_or("a name that is not text cannot be opened")?.to_string());
                }
            }
            Some(word) if !word.starts_with('-') => words.push(word.to_string()),
            Some("--man") => { print_and_leave(&chiltuipa::cli::man(env!("CHILTUIPA_VERSION"))) }
            Some("--completion") => {
                let shell = value()?;
                match shell.to_str().and_then(chiltuipa::cli::completion) {
                    Some(text) => print_and_leave(&text),
                    None => return Err("--completion takes bash, zsh or fish".into()),
                }
            }
            Some("--help" | "-h") => { println!("{}{MISSING}", chiltuipa::cli::help()); std::process::exit(0) }
            Some("--version") => { println!("chiltuipa {} ({})", env!("CHILTUIPA_VERSION"), env!("CHILTUIPA_COMMIT")); std::process::exit(0) }
            _ => return Err(format!("unknown option {}\n\n{}", chilpa_chiltuipa_open::plain(&arg.to_string_lossy().escape_debug().to_string(), 100), chiltuipa::cli::help())),
        }
    }
    if !found.import.is_empty() {
        if found.play.is_some() || found.swarm.is_some() || found.radio.is_some() || !found.add.is_empty() {
            return Err(chiltuipa::lang::t("--import-playlist makes the playlists and leaves: give it no --add, --play, --swarm or --radio"));
        }
        // What a shell made of *.m3u8 are more files.
        found.import.extend(words.drain(..).map(PathBuf::from));
        return Ok(found);
    }
    if found.play.is_some() && !words.is_empty() {
        return Err("--play takes words, not files: give the words in one piece, for example --play \"hip hop christmas\"".into());
    }
    if found.swarm.is_some() && !words.is_empty() {
        return Err("--swarm takes words, not files: give the words in one piece, for example --swarm \"ball and biscuit\"".into());
    }
    if found.play.is_some() && found.swarm.is_some() {
        return Err("--play and --swarm do not go together: --play chooses what fits the words, --swarm always starts a Song Swarm".into());
    }
    if found.swarm.as_deref().is_some_and(|words| words.trim().is_empty()) {
        return Err("--swarm needs words to start from, for example --swarm \"ball and biscuit\"".into());
    }
    if found.radio.is_some() && !words.is_empty() {
        return Err("--radio takes a station address, not files".into());
    }
    if found.radio.is_some() && (found.play.is_some() || found.swarm.is_some()) {
        return Err("--radio does not go together with --play or --swarm".into());
    }
    if let Some(raw) = &found.radio {
        found.radio = Some(chiltuipa::radio::check_station_url(raw).map_err(|why| why.to_string())?);
    }
    found.open = given(&words)?;
    Ok(found)
}

/// Makes an error text safe to print on a terminal: keeps newlines, escapes control characters and drops invisible direction marks.
fn safe_err(text: &str) -> String {
    text.split('\n').map(|line| {
        line.chars().filter(|c| !chilpa_chiltuipa_playlists::is_invisible(*c)).map(|c| {
            if c.is_control() { c.escape_debug().collect::<String>() } else { c.to_string() }
        }).collect::<String>()
    }).collect::<Vec<_>>().join("\n")
}

/// What this system does not have yet, said with the help instead of a silent nothing.
const MISSING: &str = if cfg!(target_os = "linux") { "" } else { "\n\nOn this system chiltuipa has no media keys and no lock screen controls yet." };

fn main() {
    let started = Instant::now();
    let remaining_args = match chiltuipa::shell::extract_language() {
        Ok(args) => args,
        Err((why, code)) => {
            eprintln!("{why}");
            std::process::exit(code);
        }
    };
    if remaining_args.first().is_some_and(|a| a == "player") {
        player_command(&remaining_args);
    }
    chiltuipa::shell::try_run(&remaining_args);
    #[cfg(all(target_os = "linux", target_env = "gnu"))]
    chilpa_api::heap_arenas::cap();
    let mut options = options(&remaining_args).unwrap_or_else(|why| {
        eprintln!("{}", safe_err(&why));
        std::process::exit(2);
    });
    if options.probe {
        let _ = enable_raw_mode();
        let terminal = term::probe(options.art);
        let every_key = crossterm::terminal::supports_keyboard_enhancement().unwrap_or(false);
        let _ = disable_raw_mode();
        println!("{} every_key={every_key}", terminal.said());
        return;
    }
    if !options.import.is_empty() {
        chiltuipa::shell::import_playlists(&options.import);
    }
    if !options.outputs && !(stdin().is_terminal() && stdout().is_terminal()) {
        eprintln!("{}", chiltuipa::lang::t("chiltuipa needs a terminal"));
        std::process::exit(2);
    }
    let config = chiltuipa::config::Config::load();
    options.keep_playing |= config.background_player;
    let plain = options.upgrade_library || options.outputs;
    // Music that plays in the background already is what this window is for; otherwise it starts
    // there only when that was asked for.
    let wants_background = options.keep_playing || config.background_player;
    if let Some(note) = chiltuipa::player::keep_playing_unavailable(wants_background, plain) {
        // Said in words, once; the window is the same as without the wish.
        println!("{note}");
        options.keep_playing = false;
    }
    let runs = !plain && chiltuipa::player::running();
    let client = runs || !plain && chiltuipa::player::AVAILABLE && wants_background;
    if client && options.output.is_some() {
        println!("{}", output_with_background());
        std::process::exit(2);
    }
    // A window that plays by itself has the waiting process in front of it, so that :detach can
    // give the shell back while the same process plays on. No thread is running yet.
    let front = if client || plain { None } else { chiltuipa::player::front::split() };
    // The facade and what it is built on write to stderr, which is the screen.
    // Refused with exit code 1 when it cannot be opened safely (see docs/guide.md).
    #[cfg(unix)]
    let (log, log_file) = {
        let own_folder = options.log.is_none();
        let Some(log) = options.log.clone().or_else(chiltuipa::log::default_from_env) else {
            eprintln!("chiltuipa: no private folder for the log; name one with --log FILE");
            std::process::exit(1);
        };
        match chiltuipa::log::open(&log, own_folder) {
            Ok(file) => (log, file),
            Err(why) => log_refused(&log, &why),
        }
    };
    #[cfg(windows)]
    {
        let own_folder = options.log.is_none();
        let Some(log) = options.log.clone().or_else(chiltuipa::log::default_from_env) else {
            eprintln!("chiltuipa: no private folder for the log; name one with --log FILE");
            std::process::exit(1);
        };
        if let Err(why) = stderr_to(&log, own_folder) {
            log_refused(&log, &why);
        }
    }
    // Chilpa itself may be open, in a window or in the tray: it is not asked
    // for anything. Two of these programs on one profile are one too many, so
    // the profile is locked first. A player holds it for as long as it runs, and its windows do not take it.
    // The library is not upgraded beside a player that has it open: it is asked to end first, and "no" changes nothing.
    if options.upgrade_library {
        end_player_first();
    }
    let mut remote = None;
    let mut waited = Vec::new();
    let mut lock = None;
    if client {
        match background(started) {
            Ok(Some((player, said))) => (remote, waited) = (Some(player), said),
            // The listener left while the player was starting.
            Ok(None) => std::process::exit(0),
            Err(text) => {
                println!("{text}");
                std::process::exit(1);
            }
        }
    } else {
        lock = Some(chiltuipa::overlay::enter_waiting().unwrap_or_else(|why| {
            println!("{}", safe_err(&why));
            std::process::exit(1);
        }));
    }
    // Only now: it starts a thread, and overlay::enter* has finished changing XDG_CONFIG_HOME.
    #[cfg(unix)]
    if let Err(why) = chiltuipa::log::redirect_without_addresses(log_file) {
        log_refused(&log, &why);
    }
    for line in waited {
        eprintln!("chiltuipa: {line}");
    }
    // Asked early and answered on a thread of its own, so the first page is already the right one and nothing waits.
    let asked = std::env::var("CHILTUIPA_SCREEN_READER").ok();
    let reader = Reader::new(chiltuipa::reader::resolve(options.reader, asked.as_deref(), config.screen_reader));
    // Chilpa's library is looked at before anything opens it, and is never
    // upgraded from here unless that was asked for.
    // (A window of the player did it before the player was started.)
    let upgrading = !client && chiltuipa::overlay::check_library(options.upgrade_library).unwrap_or_else(|text| {
        println!("{text}");
        std::process::exit(1);
    });
    chilpa_api::startup_chain::arm();
    let mut past_error = String::new();
    let mut api = if options.outputs {
        chiltuipa::services::new_facade()
    } else {
        on_signals();
        let data_dir = std::env::var_os("XDG_DATA_HOME").map(PathBuf::from).filter(|p| p.is_absolute()).or_else(chiltuipa::platform::data_base);
        let library = chiltuipa::overlay::existing_library();
        let refused = std::sync::Arc::new(AtomicBool::new(false));
        // The playlists of a music server count for the words of --play, so the servers are started before the window.
        // A window of a running player leaves servers to the player itself.
        let servers_first = options.play.is_some() && remote.is_none();
        let mut reasons = chiltuipa::startup_wait::Reasons::new(data_dir.as_deref(), library.clone(), refused.clone());
        let mut waiting_restore: Option<Restore> = None;
        let mut said = None;
        let facade = chiltuipa::startup_wait::wait_for_startup(
            move || {
                let (mut api, over) = chiltuipa::startup_wait::facade_with_library(library.as_deref(), &refused);
                if servers_first {
                    chiltuipa::startup_wait::start_servers_when_free(&mut api, library.as_deref());
                }
                (api, over)
            },
            || reasons.now(),
            chiltuipa::startup_wait::FIRST_SCREEN_AFTER,
            &LEAVE,
            |msg| {
                eprintln!("chiltuipa: waiting screen after {} ms: {msg}", started.elapsed().as_millis());
                if enable_raw_mode().is_ok() {
                    waiting_restore = Some(Restore);
                    let _ = execute!(stdout(), EnterAlternateScreen, crossterm::cursor::Hide);
                }
            },
            |waiting, cmd| {
                // The first one is in the line above.
                if said.replace(waiting.clone()).is_some_and(|before| before != *waiting) {
                    eprintln!("chiltuipa: {}", chiltuipa::startup_wait::waiting_message(waiting));
                }
                let _ = chiltuipa::startup_wait::draw_waiting(&mut stdout(), waiting, cmd);
            },
            chiltuipa::startup_wait::poll_event,
        );
        drop(waiting_restore);
        match facade {
            Some((api, over)) => {
                past_error = over;
                api
            }
            None => {
                chiltuipa::startup_wait::ended_by_the_listener();
                std::process::exit(0)
            }
        }
    };
    if options.outputs {
        let until = Instant::now() + Duration::from_secs(5);
        while !api.outputs_listed() && Instant::now() < until {
            std::thread::sleep(SOON);
        }
        for output in api.outputs() {
            println!("{}\t{}\t{}{}", output.id, output.label, output.detail, if output.bit_perfect { "\tbit-perfect" } else { "" });
        }
        chilpa_api::startup_chain::mark_healthy();
        return;
    }
    if upgrading {
        upgrade_and_leave(api);
    }
    // The library is open here (`facade_with_library`), before any thread of Chilpa starts.
    // Not start_services: it also starts Chilpa's own media controls, which call themselves Chilpa.
    // The library is current here (the gate above); each of these returns at once while the facade says the library is upgrading.
    // The words of --play are understood before the window opens, so that nothing that fits leaves the shell an error code.
    let begin = match (&options.play, &options.swarm) {
        (Some(words), _) => {
            // The playlists of a music server count: it was started with the library, and is waited for here.
            chiltuipa::app::play_words::wait_for_servers_on(&mut api, remote.as_ref(), |line| println!("chiltuipa: {line}"));
            Some(chiltuipa::app::play_words::understand(&mut api, words))
        }
        (None, Some(words)) => Some(chiltuipa::app::play_words::understand_swarm(&mut api, words)),
        _ => None,
    };
    if let Some(chiltuipa::app::play_words::Outcome::Nothing(why)) = &begin {
        chilpa_api::startup_chain::mark_healthy();
        println!("chiltuipa: {why}");
        std::process::exit(3);
    }
    api.start_plugins();
    let mut servers_later = None;
    if remote.is_none() {
        api.start_scrobbling();
        // Chilpa writes to the library for each server, on this thread. While another program holds it, that comes
        // after the first screen.
        servers_later = chiltuipa::overlay::existing_library().filter(|library| chiltuipa::library_user::held(library).is_some());
        if servers_later.is_none() {
            api.start_servers();
        }
    }
    if let Some(output) = &options.output {
        api.use_output(output, false);
        // The choice is written, and with it Chilpa puts its network switches back.
        chiltuipa::services::keep();
    }
    let ended = window(api, Plays { remote, lock, front, servers_later }, &options, reader, started, begin, past_error);
    settle_settings();
    if let Err(why) = ended {
        let _ = writeln!(stdout(), "chiltuipa: {why}");
        std::process::exit(1);
    }
}

/// Who makes the sound for this window, and what that takes.
struct Plays {
    /// A player in another process.
    remote: Option<chiltuipa::player::RemotePlayer>,
    /// This process: the lock on the profile, and the process that waits in front of the window.
    lock: Option<chiltuipa::overlay::ProfileLock>,
    front: Option<Front>,
    /// The servers are not started yet, because another program was writing to this library.
    servers_later: Option<PathBuf>,
}

fn window(api: Chilpa, plays: Plays, options: &Options, reader: Reader, started: Instant, begin: Option<chiltuipa::app::play_words::Outcome>, past_error: String) -> std::io::Result<()> {
    on_signals();
    enable_raw_mode()?;
    let restore = Restore;
    let hook = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |panic| {
        if chiltuipa::source_icon::making() || chiltuipa::dj::at_work() { return; }
        put_back();
        hook(panic);
        if CLIENT.load(Ordering::Relaxed) {
            // A window of the player never drops its facade: that would write a session.
            std::process::exit(101);
        }
    }));
    let terminal = term::probe(options.art);
    let every_key = crossterm::terminal::supports_keyboard_enhancement().unwrap_or(false);
    eprintln!("chiltuipa: {} every_key={every_key}", terminal.said());
    execute!(stdout(), EnterAlternateScreen, EnableBracketedPaste)?;
    if every_key {
        execute!(stdout(), PushKeyboardEnhancementFlags(KeyboardEnhancementFlags::DISAMBIGUATE_ESCAPE_CODES))?;
    }
    // Each frame reaches the terminal in one write, so nobody sees or hears half of one.
    let whole = chiltuipa::whole::Whole::default();
    let mut out = chiltuipa::whole::terminal()?;
    let mut screen = ratatui::Terminal::new(ratatui::backend::CrosstermBackend::new(whole.clone()))?;
    let client = plays.remote.is_some();
    let mut servers_later = plays.servers_later;
    CLIENT.store(client, Ordering::Relaxed);
    let playback = plays.remote.map_or(chiltuipa::app::Playback::Own, chiltuipa::app::Playback::remote);
    let mut app = App::with_playback(api, terminal, every_key, playback);
    app.error_is_over(past_error);
    app.reader = reader;
    app.keep_player = options.keep_playing;
    if client && app.notice.is_empty() {
        app.notice = app.connected_words();
    }
    if app.reader.woke() || app.reader.on {
        app.gallery.renew(chiltuipa::art::Kind::Off);
    }
    app.pointer.refused = options.no_mouse;
    app.mouse_start();
    let started_with_media = begin.is_some() || options.radio.is_some() || options.open.is_some();
    if let Some(outcome) = begin {
        app.play_begin(outcome);
    } else if let Some(address) = &options.radio {
        if let Err(why) = app.radio_play_address(address, None) {
            app.notice = why;
        }
    } else if let Some(given) = &options.open {
        app.open_given(given);
    }
    app.arm_intro(started_with_media);
    // The player has the media keys; a window of it has none of its own.
    let mut media = if client { None } else { chiltuipa::media::start() };
    // The socket and what it needs, once :q or :detach found that the music can go on alone.
    let mut alone = None;
    let mut detach_line = None;
    let mut leave_note = None;
    let mut drawn = Vec::new();
    let mut draw = true;
    let mut first = true;
    let mut again = None;
    let mut picture_again = chiltuipa::whole::Again::default();
    let mut adding: std::collections::VecDeque<PathBuf> = options.add.iter().cloned().collect();
    let looped = (|| -> std::io::Result<()> {
        while !app.quit && !LEAVE.load(Ordering::Relaxed) {
            if draw {
                // A sixel or iTerm2 picture lies over the text until text is written over it: the cells
                // of a place that a picture left are written again, no other picture is sent for it (#281).
                chiltuipa::calm::draw(&mut screen, &mut app, &mut drawn)?;
                let carried = whole.send(&mut out)?;
                // kitty draws the cells of a new picture only when they are written once more.
                picture_again.sent(carried, Instant::now());
                // tmux may pass a picture on after the cells that show it, and
                // kitty looks for one only when it draws a cell.
                if app.gallery.kind().overtaken() && app.drawn != drawn {
                    drawn.clone_from(&app.drawn);
                    again = Some(Instant::now() + SETTLED);
                }
                if first {
                    first = false;
                    chilpa_api::startup_chain::mark_healthy();
                    eprintln!("chiltuipa: first frame after {} ms", started.elapsed().as_millis());
                }
            }
            if again.is_some_and(|at| Instant::now() >= at) {
                again = None;
                term::refresh_tmux();
            }
            draw = false;
            if servers_later.as_ref().is_some_and(|library| started.elapsed() >= SERVERS_PATIENCE || chiltuipa::library_user::held(library).is_none()) {
                servers_later = None;
                let _keep = chiltuipa::services::Keeping::new();
                app.api.start_servers();
                draw = true;
            }
            if picture_again.due(Instant::now()) {
                draw = true;
            }
            let mut size_changed = false;
            // Keys typed while the terminal was asked something were read by `term`.
            let replayed = chiltuipa::typed::replay(&mut app);
            draw |= replayed;
            let mut wait = if replayed { Duration::ZERO } else if app.busy() || app.pending_tune_waiting() || app.artist_picture_waiting() || picture_again.waiting() { SOON } else { TICK };
            if let Some(left) = app.intro_wait() {
                wait = wait.min(left);
            }
            // Every key that is waiting is taken before anything is drawn.
            // Waited for here and not in crossterm, which reads a terminal that
            // went away for ever.
            if !keys_within(wait) || LEAVE.load(Ordering::Relaxed) {
                break;
            }
            if SUSPEND.swap(false, Ordering::Relaxed) {
                suspend(every_key);
                app.icons.forget();
                app.radio_art.forget();
                app.mouse_resume();
                screen.clear()?;
                draw = true;
            }
            while event::poll(Duration::ZERO)? {
                match event::read()? {
                    Event::Key(key) if key.kind != KeyEventKind::Release => { draw = true; app.key(key) }
                    Event::Paste(text) => { draw = true; app.paste(&text) }
                    Event::Resize(w, _) => { draw = true; size_changed = true; app.columns = usize::from(w); }
                    // Only what the mouse changed is drawn: a report that does nothing wakes nothing.
                    Event::Mouse(report) => draw |= app.mouse(report),
                    _ => draw = true,
                }
                if app.quit {
                    break;
                }
            }
            draw |= app.wheel();
            if size_changed {
                resized(&mut app, options);
            }
            draw |= app.tick();
            if app.reader.woke() {
                app.gallery.renew(chiltuipa::art::Kind::Off);
                app.notice = app.api.t("Screen reader mode is on");
                draw = true;
            }
            if let Some(media) = media.as_mut() {
                media.sync(&mut app);
            }
            draw |= chiltuipa::adding::next(&mut app.api, &mut adding);
            if plays.front.as_ref().is_some_and(Front::gone) {
                break;
            }
            if std::mem::take(&mut app.detach) {
                match chiltuipa::player::process::prepare(plays.front.is_some(), plays.lock.clone()) {
                    Ok(ready) => {
                        detach_line = app.play_leave();
                        alone = Some(ready);
                        break;
                    }
                    Err(why) => app.notice = why,
                }
                draw = true;
            }
            let may_stay = !client && app.quit && !app.quit_player && !app.config.quit_stops_music;
            let plays_on = may_stay && app.playing_for_leave();
            // A music server that is being read is read to its end: closed halfway, the next start began at its first page (#466).
            if plays_on || may_stay && chiltuipa::player::AVAILABLE && app.reads_a_server() {
                if !chiltuipa::player::AVAILABLE {
                    leave_note = Some(chiltuipa::player::unavailable());
                    break;
                }
                match chiltuipa::player::process::prepare(plays.front.is_some(), plays.lock.clone()) {
                    Ok(ready) => {
                        if plays_on {
                            app.start_pending_tune();
                            detach_line = app.play_leave();
                        }
                        app.ban_leaving();
                        alone = Some(ready);
                        break;
                    }
                    // No music stops: only the reading ends with the window, and the line on the screen did not say so.
                    Err(_) if !plays_on => {
                        leave_note = Some(chiltuipa::lang::t("Your music server could not be read on in the background. The reading starts over next time."));
                        break;
                    }
                    Err(why) => {
                        leave_note = Some(why);
                        break;
                    }
                }
            }
        }
        Ok(())
    })();
    if first && looped.is_ok() {
        // Ended from outside before the window was shown.
        chiltuipa::startup_wait::ended_by_the_listener();
    }
    if alone.is_some() && servers_later.is_some() {
        // The music goes on without the window, and so do the servers.
        let _keep = chiltuipa::services::Keeping::new();
        app.api.start_servers();
    }
    if client {
        return leave_client(app, restore, looped);
    }
    if alone.is_none() {
        app.leave_station();
        app.leave_dj();
    }
    looped?;
    let _ = write!(stdout(), "{}", app.gallery.kind().farewell());
    let _ = stdout().flush();
    drop(restore);
    if let Some(note) = leave_note {
        println!("{note}");
    }
    if let Some(line) = detach_line.filter(|_| alone.is_some()) {
        println!("{line}");
    }
    if let (Some(ready), Some(front)) = (alone, plays.front) {
        // The window duplicated stdout so a frame is one write. That File would live on in this
        // process after the window, and an ssh session then hangs after `exit`. Drop it here.
        drop(out);
        drop(screen);
        let detached_radio = app.take_detached_radio();
        let dj = app.take_dj();
        chiltuipa::player::process::go_on(ready, app.into_api(), media, detached_radio, dj, front, &LEAVE);
    }
    settle_settings();
    // Closing waits for the player and the card; past three seconds the
    // process leaves anyway, as the desktop does.
    std::thread::spawn(|| {
        std::thread::sleep(Duration::from_secs(3));
        std::process::exit(0);
    });
    drop(app);
    Ok(())
}

/// Waits for the terminal to say something. False when it is gone.
#[cfg(unix)]
fn keys_within(wait: Duration) -> bool {
    let mut keys = libc::pollfd { fd: 0, events: libc::POLLIN, revents: 0 };
    // SAFETY: one pollfd, alive for the call. A signal ends the wait early.
    let ready = unsafe { libc::poll(&mut keys, 1, wait.as_millis() as i32) };
    #[cfg(target_os = "macos")]
    if ready > 0 {
        // macOS says that a terminal that went away can be read, and there is nothing in it.
        let mut waiting: libc::c_int = 0;
        // SAFETY: the answer is one int, alive for the call.
        if unsafe { libc::ioctl(0, libc::FIONREAD, &mut waiting) } < 0 || waiting == 0 {
            return false;
        }
    }
    ready <= 0 || keys.revents & (libc::POLLHUP | libc::POLLERR | libc::POLLNVAL) == 0
}

#[cfg(not(unix))]
fn keys_within(wait: Duration) -> bool {
    let _ = event::poll(wait);
    true
}

/// Another font size, or another screen: the covers are made for its pixels.
fn resized(app: &mut App, options: &Options) {
    let known = app.gallery.kind().cell();
    let now = match crossterm::terminal::window_size() {
        Ok(size) if size.width > 0 && size.columns > 0 && size.rows > 0 => (size.width / size.columns, size.height / size.rows),
        // Some terminals leave the pixels out, and have to be asked.
        _ => term::cell().unwrap_or(known),
    };
    // The window's padding is in some terminals' pixels: one off is the same.
    if now.0.abs_diff(known.0) > 1 || now.1.abs_diff(known.1) > 1 {
        app.terminal = term::probe(options.art);
        app.gallery.renew(if app.reader.on { chiltuipa::art::Kind::Off } else { app.terminal.art.clone() });
    }
}

/// Puts the terminal back however the window ends.
struct Restore;

impl Drop for Restore {
    fn drop(&mut self) {
        put_back();
    }
}

fn put_back() {
    // Each for itself: the Windows console refuses some of them, and the others must still be done.
    let mut out = stdout();
    let _ = queue!(out, chiltuipa::app::Release);
    let _ = queue!(out, PopKeyboardEnhancementFlags);
    let _ = queue!(out, DisableBracketedPaste);
    let _ = queue!(out, LeaveAlternateScreen);
    let _ = queue!(out, crossterm::cursor::Show);
    let _ = out.flush();
    let _ = disable_raw_mode();
}

#[cfg(windows)]
fn stderr_to(path: &std::path::Path, own_folder: bool) -> std::io::Result<()> {
    chiltuipa::platform::stderr_to(chiltuipa::log::open(path, own_folder)?)
}

fn log_refused(log: &std::path::Path, why: &std::io::Error) -> ! {
    eprintln!("chiltuipa: {} cannot be written: {why}", log.to_string_lossy().escape_debug());
    std::process::exit(1)
}

/// A closed terminal or a stop from outside ends the window in order: the
/// queue is written down and the card given back.
#[cfg(unix)]
fn on_signals() {
    extern "C" fn leave(_: libc::c_int) {
        LEAVE.store(true, Ordering::Relaxed);
    }
    for signal in [libc::SIGTERM, libc::SIGHUP, libc::SIGINT] {
        // SAFETY: the handler only stores a flag.
        unsafe { libc::signal(signal, leave as *const () as libc::sighandler_t) };
    }
    extern "C" fn stop(_: libc::c_int) {
        SUSPEND.store(true, Ordering::Relaxed);
    }
    // SAFETY: the handler only stores a flag.
    unsafe { libc::signal(libc::SIGTSTP, stop as *const () as libc::sighandler_t) };
}

/// The terminal is given back, the process stops until it is continued, and the terminal is taken
/// again: a shell that gets the terminal after a stop must not find the mouse still reporting.
#[cfg(unix)]
fn suspend(every_key: bool) {
    put_back();
    // SAFETY: raising a signal on this process; SIGSTOP cannot be caught.
    unsafe { libc::raise(libc::SIGSTOP) };
    // The same stop, handed on by the process in front, is not a second one.
    SUSPEND.store(false, Ordering::Relaxed);
    let _ = enable_raw_mode();
    let _ = execute!(stdout(), EnterAlternateScreen, EnableBracketedPaste);
    if every_key {
        let _ = execute!(stdout(), PushKeyboardEnhancementFlags(KeyboardEnhancementFlags::DISAMBIGUATE_ESCAPE_CODES));
    }
}

#[cfg(not(unix))]
fn suspend(_: bool) {}

#[cfg(windows)]
fn on_signals() {
    chiltuipa::platform::leave_on_close(&LEAVE);
}

/// The one run that upgrades an older library. The facade starts the upgrade only through
/// `start_services`, and at the end of an upgrade it starts its own media controls, under the name
/// Chilpa. So this run does the upgrade and leaves; the next start is a normal one.
fn upgrade_and_leave(mut api: Chilpa) -> ! {
    api.start_services();
    loop {
        let view: serde_json::Value = serde_json::from_str(&api.library_upgrade_view()).unwrap_or_default();
        if view["failed"] == true {
            println!("chiltuipa: the library upgrade failed: {}", view["message"].as_str().unwrap_or_default().escape_debug());
            let copy = chiltuipa::overlay::existing_library().map(|file| chiltuipa::overlay::before_upgrade(&file));
            println!("Nothing was lost: the library is as it was, or stopped at a step that chiltuipa carries on from. Free disk space (the upgrade needs room for a second copy of the library), then run `chiltuipa --upgrade-library` again.{}", copy.filter(|copy| copy.exists()).map(|copy| format!(" The copy from before the upgrade is at {}.", copy.display())).unwrap_or_default());
            std::process::exit(1);
        }
        if view["active"] != true {
            break;
        }
        std::thread::sleep(SOON);
    }
    chilpa_api::startup_chain::mark_healthy();
    println!("chiltuipa: the library is upgraded. Start chiltuipa again.");
    std::process::exit(0);
}

/// What the words that are no option ask for: one link, or files and folders. Checked here, before
/// the terminal changes, so a wrong word is said on the plain screen.
fn given(words: &[String]) -> Result<Option<chilpa_chiltuipa_open::Target>, String> {
    chiltuipa::shell::target_from_words(words)
}

#[cfg(unix)]
/// The window of a player: the library gate first (before this window's own facade opens the
/// library), then the player is found or started, then the window's own profile is made.
fn background(started: Instant) -> Result<Option<(chiltuipa::player::RemotePlayer, Vec<String>)>, String> {
    use chiltuipa::player::start::{paths, sentence, start_while, Limits, Outcome};
    chiltuipa::overlay::check_library(false)?;
    let exe = std::env::current_exe().map_err(|why| chiltuipa::lang::t_args("chiltuipa: {}", &[&why.to_string()]))?;
    let ours = chiltuipa::player::identity();
    // The window's own profile is made inside the start, after the player's welcome and before the first thread.
    let own = chiltuipa::player::library_version().unwrap_or(chiltuipa::overlay::SCHEMA_WE_NEED);
    let limits = Limits { before_threads: chiltuipa::overlay::enter_window_once, library: Some(own), ..Limits::DEFAULT };
    let mut waits = chiltuipa::startup_wait::Waits::new(started, chiltuipa::overlay::existing_library());
    let mut shown: Option<Restore> = None;
    let begun = start_while(&paths()?, &exe, &[], &ours.0, limits, Some(&mut || {
        let show = || {
            on_signals();
            if enable_raw_mode().is_ok() {
                shown = Some(Restore);
                let _ = execute!(stdout(), EnterAlternateScreen, crossterm::cursor::Hide);
            }
        };
        waits.look(&LEAVE, show, &mut stdout(), chiltuipa::startup_wait::poll_event)
    }));
    // What follows is said and asked on the plain terminal.
    drop(shown);
    let outcome = match begun {
        // A player of another major version: say which, ask, and leave the music alone unless the answer is yes.
        Outcome::Refused(refusal) if refusal.reason == chilpa_chiltuipa_remote::RefuseReason::Protocol => {
            print!("{}", chiltuipa::player::start::refusal_words(&refusal, &ours));
            let _ = stdout().flush();
            if !chiltuipa::player::start::confirm(&mut stdin().lock()) {
                return Err("The music was left alone.".into());
            }
            chiltuipa::player::start::replace(&paths()?, &exe, &[], &ours.0, limits)
        }
        // A player of another library version, or one that does not say: the library stays closed to this window.
        Outcome::Library(other) => {
            print!("{}", chiltuipa::player::start::library_words(&other, own));
            let _ = stdout().flush();
            if !chiltuipa::player::start::confirm(&mut stdin().lock()) {
                return Err(chiltuipa::lang::t("The music was left alone; the library was not opened.").to_string());
            }
            chiltuipa::player::start::replace(&paths()?, &exe, &[], &ours.0, limits)
        }
        // A player that is there and says nothing (stopped, or stuck in the engine): the same sentence and question as in a window.
        Outcome::Silent => silent_player(&exe, &ours, limits)?,
        other => other,
    };
    match outcome {
        Outcome::Player(player) => Ok(Some((player, waits.said))),
        Outcome::Left => Ok(None),
        other => Err(chiltuipa::overlay::window_error().unwrap_or_else(|| sentence(other))),
    }
}

#[cfg(unix)]
/// A player that takes the connection and says nothing: asked on the plain terminal. N goes on waiting for it and asks again after
/// a minute; Y ends it (it is given the chance to save) and starts a new one.
fn silent_player(exe: &std::path::Path, ours: &(String, chilpa_chiltuipa_remote::Version), limits: chiltuipa::player::start::Limits) -> Result<chiltuipa::player::start::Outcome, String> {
    use chiltuipa::player::start::{confirm, paths, replace, start, Limits, Outcome};
    let mut limits = limits;
    loop {
        print!("{} ", chiltuipa::player::start::silent());
        let _ = stdout().flush();
        if confirm(&mut stdin().lock()) {
            return Ok(replace(&paths()?, exe, &[], &ours.0, limits));
        }
        limits = Limits { silent: Duration::from_secs(60), total: Duration::from_secs(75), ..limits };
        match start(&paths()?, exe, &[], &ours.0, limits) {
            Outcome::Silent => {}
            other => return Ok(other),
        }
    }
}

#[cfg(unix)]
/// The end of a window that is a client: the screen is given back, one line says that the music
/// goes on, and the program leaves without dropping its facade. `:qa`, `Ctrl+Q` and double `Ctrl+C`
/// end the player; `:q` leaves it playing when something plays or another window is open, and ends
/// it when nothing plays, no music server is being read and no other window is open.
fn leave_client(mut app: App, restore: Restore, looped: std::io::Result<()>) -> std::io::Result<()> {
    let idle = matches!(app.remote_mode(), Some(chilpa_chiltuipa_remote::state::Mode::Stopped));
    let force_end = app.quit_player || (app.quit && !app.window_only && app.config.quit_stops_music);
    let asked_q = app.quit && !app.window_only && !app.quit_player && !app.config.quit_stops_music;
    let tuned = if !force_end && (asked_q || app.window_only) {
        app.start_pending_tune()
    } else {
        false
    };
    let ending = if force_end {
        app.end_player()
    } else if asked_q {
        !app.keep_player && app.leave_if_idle()
    } else {
        idle && !app.keep_player && app.leave_if_idle()
    };
    // The deck is filled and then the ban's sweep goes over the queue (in this order, see `leave_with_music`).
    let left = if ending { None } else { app.leave_with_music() };
    let playing = app.remote_playing();
    let paused = matches!(app.remote_mode(), Some(chilpa_chiltuipa_remote::state::Mode::Paused));
    let reading = !ending && app.remote_mode().is_some_and(|mode| mode != chilpa_chiltuipa_remote::state::Mode::Playing) && app.reads_a_server();
    let connecting = tuned || (!ending && !paused && !app.keep_player && app.remote_station_on());
    let _ = write!(stdout(), "{}", app.gallery.kind().farewell());
    let _ = stdout().flush();
    drop(restore);
    let mut code = 0;
    if let Err(why) = looped {
        let _ = writeln!(stdout(), "chiltuipa: {why}");
        code = 1;
    }
    if ending {
        use chiltuipa::player::start::{ensure_gone, paths, Stopped};
        match paths().map(|p| ensure_gone(&p, &chiltuipa::player::identity().0, Duration::from_secs(2), Duration::from_secs(5))) {
            Ok(Stopped::Nobody | Stopped::Gone) => {}
            Ok(Stopped::Terminated | Stopped::Killed) => {
                let _ = writeln!(stdout(), "{}", chiltuipa::lang::t("The music has stopped (the player did not answer and was ended)."));
            }
            Ok(Stopped::Still | Stopped::Failed(_)) | Err(_) => {
                let _ = writeln!(stdout(), "{}", chiltuipa::lang::t("chiltuipa: the player did not end within 5 seconds."));
            }
        }
    } else if reading && !connecting {
        let _ = writeln!(stdout(), "{}", chiltuipa::player::start::reads_on());
    } else if paused && !tuned {
        if app.window_only || app.keep_player {
            let _ = writeln!(stdout(), "{}", chiltuipa::player::start::paused_waits());
        }
    } else if playing || connecting {
        let _ = writeln!(stdout(), "{}", left.unwrap_or_else(chiltuipa::player::start::plays_on));
    } else if app.keep_player {
        let _ = writeln!(stdout(), "{}", chiltuipa::player::start::stays());
    }
    let _ = stdout().flush();
    chiltuipa::overlay::leave_window(app.into_api(), code)
}

#[cfg(unix)]
/// `--upgrade-library` with a player running: ask, end it when the answer is yes, leave everything as it is when not.
fn end_player_first() {
    use chiltuipa::player::start::{confirm, paths, player_runs, stop, upgrade_words, Stopped};
    let Ok(paths) = paths() else { return };
    if !player_runs(&paths) {
        return;
    }
    print!("{}", upgrade_words());
    let _ = stdout().flush();
    if !confirm(&mut stdin().lock()) {
        println!("{}", chiltuipa::lang::t("The music was left alone; the library was not changed."));
        std::process::exit(1);
    }
    match stop(&paths, &chiltuipa::player::identity().0, Duration::from_secs(8)) {
        Stopped::Nobody | Stopped::Gone | Stopped::Terminated | Stopped::Killed => {}
        Stopped::Still => {
            println!("{}", chiltuipa::lang::t("chiltuipa: the player did not end within 8 seconds; the library was not changed."));
            std::process::exit(1);
        }
        Stopped::Failed(why) => {
            println!("chiltuipa: {why}");
            std::process::exit(1);
        }
    }
}

#[cfg(unix)]
/// `chiltuipa player --stop`: the same end as `:qa`, without a window.
fn stop_player() -> ! {
    use chiltuipa::player::start::{nothing_playing, paths, stop, Stopped};
    let paths = paths().unwrap_or_else(|why| {
        println!("{why}");
        std::process::exit(1)
    });
    let (text, code) = match stop(&paths, &chiltuipa::player::identity().0, Duration::from_secs(5)) {
        Stopped::Nobody => (nothing_playing(), 0),
        Stopped::Gone => (chiltuipa::lang::t("The music has stopped."), 0),
        Stopped::Terminated | Stopped::Killed => (chiltuipa::lang::t("The music has stopped (the player did not answer and was ended)."), 0),
        Stopped::Still => (chiltuipa::lang::t("chiltuipa: the player did not end within 5 seconds."), 1),
        Stopped::Failed(why) => (chiltuipa::lang::t_args("chiltuipa: {}", &[&why.to_string()]), 1),
    };
    println!("{text}");
    std::process::exit(code)
}


#[cfg(unix)]
/// `chiltuipa player --status`: says whether a player runs and what it plays.
fn status_player() -> ! {
    use chiltuipa::player::start::{paths, status};
    let paths = paths().unwrap_or_else(|why| {
        println!("{why}");
        std::process::exit(1)
    });
    let (text, code) = status(&paths, &chiltuipa::player::identity().0);
    println!("{text}");
    std::process::exit(code)
}

/// `chiltuipa player ...`: the player without a window, where there is one; where there is none, one sentence and no failure of
/// the program (it is not something that went wrong).
fn player_command(args: &[std::ffi::OsString]) -> ! {
    if !chiltuipa::player::AVAILABLE {
        println!("{}", chiltuipa::player::unavailable());
        std::process::exit(0);
    }
    #[cfg(unix)]
    {
        let arg = args.get(1);
        if arg.is_some_and(|a| a == "--stop") {
            stop_player();
        } else if arg.is_some_and(|a| a == "--status") {
            status_player();
        } else {
            chiltuipa::player::process::main();
        }
    }
    #[cfg(not(unix))]
    {
        let _ = args;
        std::process::exit(0)
    }
}

#[cfg(unix)]
fn output_with_background() -> String {
    chiltuipa::player::start::no_output()
}

#[cfg(not(unix))]
fn output_with_background() -> String {
    String::new()
}

#[cfg(not(unix))]
fn background(_: Instant) -> Result<Option<(chiltuipa::player::RemotePlayer, Vec<String>)>, String> {
    Err(chiltuipa::player::unavailable())
}

#[cfg(not(unix))]
fn leave_client(_: App, _: Restore, looped: std::io::Result<()>) -> std::io::Result<()> {
    looped
}

#[cfg(not(unix))]
fn end_player_first() {}
