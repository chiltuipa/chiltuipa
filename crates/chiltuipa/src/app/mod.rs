//! The state of the window in the terminal, and what each action does.
//!
//! The facade says which action a key or a command line is. What an action
//! does to the window is each frontend's own; the desktop's is in
//! `WindowActions.qml`, and this follows it, steps and all.

use crate::art::Gallery;
use crate::config::Config;
use crate::term::Terminal;
use chilpa_api::navigation::{Route, Screen, Tabs};
use chilpa_api::{Chilpa, Filter, Marks, QueryWorker, Repeat, VolumeView};
mod actions;
pub mod album_cover;
#[doc(hidden)]
pub mod command;
#[doc(hidden)]
pub mod short_command;
mod discover;
pub mod disk;
mod dj;
mod compilations;
mod focus;
mod ban;
mod blacklist;
mod find_playlist;
mod found;
mod folders;
mod hang;
mod help;
mod home_view;
mod info;
mod input;
pub(crate) mod intro;
mod lists;
mod lyricpage;
mod mix;
mod mix_alike;
mod mix_kept;
mod mix_read;
mod mix_service;
mod mix_recent;
mod mouse;
mod outputs;
#[doc(hidden)]
pub mod pagemouse;
mod open;
mod pages;
pub mod artist_cover;
pub mod play_words;
mod plugins;
mod queue_edit;
mod marking;
mod playlist_edit;
pub mod playlist_files;
mod playlist_tidy;
pub mod playlists;
mod playback;
pub mod radio;
pub mod radio_cover;
mod remote;
mod row_menu;
mod rating;
mod servers;
mod screens;
mod settings;
mod silent;
mod source_album;
mod standin;
pub mod start;
mod server_playlists;
mod smart_lists;
mod state;
mod tabsay;
mod source_show;
mod theme;
mod tick;
mod timers;
mod volume_start;

pub use focus::Focus;
pub(crate) use mix_alike::names_in as similar_names_in;
pub use pagemouse::{FullPage, ALL_PAGES, EXTRA_EVERYWHERE};
pub use outputs::explain_cast_load_error;
pub(crate) use server_playlists::change_pending;
pub use servers::asked_to_sync;
pub use tick::processing_words_of;
pub use playback::Playback;
pub(crate) use playback::{look_at_speaker, speaker_told};
pub use blacklist::{BlockMarks, Blocks, Entry as BlockedEntry};
pub use folders::{Folders, Line as FolderLine};
pub use found::place as found_place;
pub use help::{key_rows, KeyRow, NOT_HERE, NO_KEY_HERE};
pub use mouse::{area_of, Capture, Release};
pub(crate) use home_view::VIRTUAL_X;
pub use state::{CommandLine, Item, Menu, Page, Playing, Rows, Sheet, Verdict};

use std::collections::HashMap;
use std::sync::mpsc::{channel, Receiver, Sender};
use std::time::Instant;

/// The keymap a console starts with until the listener chooses one.
const KEYMAP: &str = "ui.keys.keymap";
/// The keys the listener gave to actions, in Chilpa or here.
const OWN_KEYS: &str = "ui.keys.own";
/// Rows read from the library at a time.
const PAGE: usize = 128;
/// The part of a record that is its whole disc in one file.
const WHOLE_DISC: usize = 1000;

type Loaded = (u64, Rows);

pub struct App {
    /// Active radio playback and background resolution/search channel.
    /// Declared before `api` so `PlayRelay` and any speaker session shut down
    /// before `Chilpa` drops and joins its player thread.
    pub(super) radio: radio::RadioState,
    /// DJ mode of this window's own playback (`:dj`).
    pub(super) dj: crate::dj::Dj,
    pub api: Chilpa,
    /// Who makes the sound.
    pub playback: Playback,
    pub terminal: Terminal,
    pub gallery: Gallery,
    /// The pictures in front of search rows that say where each comes from; made once, sent once.
    pub icons: crate::source_icon::Icons,
    /// Cached kitty graphics for the big radio drawn when a live station has no cover picture.
    pub radio_art: crate::ui::big_radio::Cache,
    /// The sign each source was given, the same on every page.
    pub signs: crate::source_sign::Signs,
    album_froms: HashMap<i64, (crate::source_sign::Origin, Instant)>,
    playing_from: Option<(String, crate::source_sign::Origin)>,
    pub tabs: Tabs,
    pub pages: HashMap<u64, Page>,
    pub queue: Option<Page>,
    /// The edits of the queue page that can be taken back, newest last.
    pub(super) queue_edits: Vec<queue_edit::Edit>,
    /// A queue edit sent to a player that has not answered yet.
    pub(super) queue_held: Option<queue_edit::Held>,
    /// The edits of local playlists that can be taken back, newest last.
    pub(super) playlist_edits: chilpa_chiltuipa_playlists::History,
    /// The marked songs of the playlist that was marked last.
    pub(super) marked: chilpa_chiltuipa_playlists::Marks,
    /// The marked rows of the queue page.
    queue_marked: marking::QueueMarks,
    /// The songs copied last, to paste into a playlist or the queue.
    pub(super) copied: Vec<chilpa_api::TrackRow>,
    /// The folders page, while it is open.
    pub folders: Option<Folders>,
    /// The blacklist page, while it is open.
    pub blocklist: Option<Blocks>,
    /// The page of DJ mode, while it is open.
    pub dj_page: Option<dj::DjPage>,
    /// What the blacklist holds, for the marks on rows.
    pub blocked: BlockMarks,
    /// What Chilpa said of a change made here: our own notice says it with how to undo it, so this is not shown.
    pub(super) chilpa_said: String,
    /// Who is never played, as the list says it.
    pub(super) ban: ban::Ban,
    folders_seen: u64,
    /// The whole library is being read again, asked for on the folders page.
    rescanning: bool,
    /// The last key began a sequence of the keymap ("g" of "gT"): the next one belongs to it.
    chord: bool,
    pub lyrics: bool,
    /// The cover and nothing else: the immersive view.
    pub immersive: bool,
    /// Full-screen classic spreadsheet boss key overlay (`:boss`).
    pub boss: Option<crate::boss::Boss>,
    pub command: Option<CommandLine>,
    pub sheet: Option<Sheet>,
    pub menu: Option<Menu>,
    /// The outputs page while it is open; it takes every key.
    pub outputs: Option<chilpa_chiltuipa_outputs::Model>,
    /// Why Chilpa could not list the outputs, when it could not; drawn in the bar.
    pub outputs_trouble: String,
    /// Whether the facade was told to keep the outputs current: true exactly while the page is open.
    pub outputs_watched: bool,
    /// The settings page while it is open; it takes every key.
    pub settings: Option<chilpa_chiltuipa_settings::Model>,
    /// The settings page behind a page that one of its rows opened; Escape there brings it back.
    settings_behind: Option<chilpa_chiltuipa_settings::Model>,
    /// The section of the settings page that is read again for a while, because it changes by itself.
    settings_watched: Option<settings::Watch>,
    /// The lyrics page, while it is open.
    pub(super) lyricpage: Option<lyricpage::LyricPage>,
    /// Where tracks go (and which tracks): open while the listener chooses a playlist.
    pub picker: Option<(chilpa_chiltuipa_playlists::Picker, Vec<i64>)>,
    /// The question before a playlist is deleted.
    pub confirm: Option<chilpa_chiltuipa_playlists::Confirm>,
    /// Whether the open question was drawn since the last key: only then a key may say yes to it (`may_answer`).
    pub question_seen: bool,
    /// The track the information page is about, while it is open.
    pub(super) info: Option<info::Info>,
    /// The music servers page while it is open; it takes every key.
    pub servers_page: Option<chilpa_chiltuipa_serverlist::Model>,
    /// The `:radio` saved stations and directory search page while open.
    pub radio_page: Option<radio::RadioPage>,
    /// Saved radio stations loaded from `chiltuipa/stations.json`.
    pub stations: crate::radio::Stations,
    /// Cover, artist photo and station logo lookup for live radio (#375).
    pub radio_pictures: radio_cover::RadioPictures,
    /// Off-thread subfolder cover lookup and cache for records without a library cover (#300).
    pub album_covers: album_cover::AlbumCovers,
    /// Looks into the listener's folders, apart from the thread that reads the pages.
    pub disk: disk::DiskThread,
    /// Chosen picture, artist photo and credited album cover lookup for selected artists (#394).
    pub artist_pictures: artist_cover::ArtistPictures,
    /// Cursor dwell before requesting an online artist portrait.
    pub artist_dwell: std::time::Duration,
    /// Cursor dwell before starting the off-thread credited album lookup.
    pub artist_album_dwell: std::time::Duration,
    /// Station stepped to in immersive view, waiting briefly before connecting.
    pub(super) pending_tune: Option<radio::PendingTune>,
    /// Delay after the last immersive station-step key before connecting.
    pub immersive_tune_delay: std::time::Duration,
    /// When the last key came that was typed too early for the servers page (`servers.rs`).
    servers_ahead: Option<servers::Ahead>,
    /// Pages of a source's record that wait for its songs: (visit, record).
    source_waits: Vec<source_album::Wait>,
    /// How long such a page waits; a test shortens it.
    pub source_patience: std::time::Duration,
    source_seen: (i32, i32),
    source_polled: Instant,
    /// The pictures of the sources as last drawn, and when that was (`pictures_tick`).
    /// Covers of other editions standing in for an edition that has none (`standin`), by record.
    standins: std::collections::HashMap<i64, (Instant, String)>,
    /// How long such an answer is kept. A test sets it.
    pub standin_kept: std::time::Duration,
    pictures_seen: i32,
    pictures_drawn: Instant,
    /// The least time between two redraws for pictures that keep arriving. A test sets it.
    pub pictures_every: std::time::Duration,
    /// How long the hands rest before typing counts again after that. A test sets it.
    pub servers_rest: std::time::Duration,
    /// How long the hands rest before typing counts again on the plugins page.
    pub plugins_rest: std::time::Duration,
    /// Optional hook to open a sign-in URL in a browser without spawning a desktop process in tests.
    pub open_url: Option<UrlOpener>,
    /// Which server or choice each line of that page belongs to, as it was drawn last; for the mouse.
    pub(crate) servers_lines: Vec<Option<usize>>,
    pub now: Playing,
    pub verdict: Verdict,
    pub device: (String, String),
    pub volume: VolumeView,
    pub shuffle: bool,
    pub repeat: Repeat,
    pub lyric_lines: Vec<String>,
    pub lyric_at: i32,
    pub scan: String,
    pub notice: String,
    /// The screen reader mode: off in an app that was not told otherwise.
    pub reader: crate::reader::Reader,
    /// The question to a track's server that a play or add waits for.
    pub reach: crate::reach::Reach,
    /// Tracks repeated server failures so playback waits instead of burning the queue (#294).
    pub(super) server_watch: crate::server_watch::ServerWatch,
    /// The last remote track path seen playing or stopped (used to name the server on skip, #206).
    last_remote_path: String,
    /// Cached server sync progress line and when it was last refreshed (#296).
    servers_sync_at: Option<Instant>,
    servers_sync_line: String,
    pub filter_text: String,
    pub quit: bool,
    /// `:qa`: the player ends too, when there is one.
    pub quit_player: bool,
    /// `:detach` in a window of the player: only the window goes, whatever else ends the program ends the player too.
    pub window_only: bool,
    /// `--keep-playing` (or the setting) was given: the player stays when this window ends with nothing playing.
    pub keep_player: bool,
    /// `:detach`: the window goes and the music plays on, if it can.
    pub detach: bool,
    pub config: Config,
    /// Loaded drop-in JSON theme when active (avoids reading disk on every draw frame).
    pub(crate) theme_file: Option<crate::ui::theme_file::ThemeFile>,
    /// The sections of the home page and what arrived for them.
    home: screens::Home,
    /// The list of Discover on the home page.
    discover: discover::Discover,
    /// What the last frame drew of the home page's shelves, for the keys and the mouse.
    pub shelf: home_view::Drawn,
    ctrl_c: Option<Instant>,
    pending_z: bool,
    /// The terminal tells every key apart (the kitty keyboard protocol).
    pub every_key: bool,
    /// Rows the list had room for when it was last drawn.
    pub room: usize,
    /// Columns the sheet had room for when it was last drawn.
    pub columns: usize,
    /// Where pictures were drawn in the last frame, and which.
    pub drawn: Vec<(String, ratatui::layout::Rect)>,
    /// Where the last frame drew tabs, rows and the progress line, and the mouse's own state.
    pub pointer: mouse::State,
    filter: Filter,
    worker: Option<QueryWorker>,
    /// For each record shown as one entry: how many rows of the library it stands for.
    joined: HashMap<i64, usize>,
    /// How many folders of the record on the page were left out (the cap).
    more_folders: usize,
    /// Every album of the library, as the page of a record finds its other folders in them.
    every_album: Option<Vec<chilpa_api::Album>>,
    /// The compilations a server tore apart, as the ids of their parts; read with `every_album`.
    torn: Option<Vec<Vec<i64>>>,
    /// The reading that finds `torn` in slices between ticks, until it has met every group.
    hunt: Option<crate::torn::Hunt>,
    /// What the search page was made from (see `found`).
    searched: std::collections::HashMap<u64, found::View>,
    /// The words that narrow the list of playlists, whether they are being typed, and how many of how many show.
    playlist_find: String,
    playlists_checked: Option<std::time::Instant>,
    /// The playlists of servers and plugins whose deletion was sent and not seen done yet.
    deletions: server_playlists::Deletions,
    plugin_page: server_playlists::PluginPage,
    finding: bool,
    playlist_counts: (usize, usize),
    /// The search page that asked the sources last: they answer that one.
    asked_last: u64,
    /// How many times the line under the search field has been shown (it names its words the first few times).
    pub(crate) search_hints: u8,
    /// What that reading found so far. `torn` keeps the groups of the last reading until this one is
    /// done, so a library that changed does not tear every list apart for a while.
    fresh: Vec<Vec<i64>>,
    /// The library changed since `torn` was read.
    torn_old: bool,
    /// Compilations were found that the lists on show do not have yet, and when the lists were joined last.
    unjoined: bool,
    rejoined: Option<std::time::Instant>,
    /// The song rows that one tick of that reading may read.
    pub hunt_slice: usize,
    tell: Sender<Loaded>,
    told: Receiver<Loaded>,
    /// The listener's marks as last read; none after a change.
    marks: Option<Marks>,
    /// What `rating.rs` keeps between keys.
    rating: rating::RatingState,
    /// What `mix.rs` keeps: the list that is being made, and the lists seen.
    mix: mix::MixState,
    mix_asked: mix_alike::Asked,
    /// What `timers.rs` last put into words.
    timers: timers::Timers,
    art_revision: i32,
    lyrics_seen: u64,
    volume_seen: u64,
    outputs_seen: u64,
    /// Why the music of this window stopped when its output went away (the player says it itself for a window that is its client).
    pub(super) gone: crate::player::output_watch::OutputWatch,
    gone_list: (u64, Vec<(String, String)>),
    /// The last key or mouse press: a pause so soon after is the listener's.
    pub(super) last_input: Option<std::time::Instant>,
    gone_said: String,
    /// The choice made on the outputs page and the errors showing then, until the engine answers.
    outputs_asked: Option<outputs::OutputAsked>,
    /// Whether a speaker connection in `Own` mode was started and has not yet resolved or been withdrawn.
    cast_pending: bool,
    /// Whether speaker discovery is currently kept active by this window (`:outputs` or `:output NAME`).
    cast_watched: bool,
    /// Last `cast_json` seen in `Own` mode so incremental discovery updates refresh `:outputs`.
    cast_seen: String,
    /// Cached `(path, source, raw_error, explained)` for UPnP/DLNA load refusals so ticks do not rescan `queue_rows()`.
    cast_error_seen: Option<(String, String, String, String)>,
    /// Last `CastState` mirrored from the background player so `:outputs` refreshes in `Remote` mode.
    cast_remote_seen: Option<chilpa_chiltuipa_remote::state::CastState>,
    /// Pending `:output NAME` lookup waiting on network speaker discovery.
    output_lookup: Option<outputs::OutputLookup>,
    output_verdict: Option<Result<String, String>>,
    /// The plugins page while it is open; it takes every key.
    pub plugins: Option<chilpa_chiltuipa_plugins::Model>,
    /// The revision of the plugin centre's document the page last read.
    plugins_seen: Option<u64>,
    /// A document of the plugin centre with a list of plugins, or with an error, was read since the page was opened.
    plugins_known: bool,
    /// The same of its document about updates.
    plugins_updates: Option<u64>,
    /// When the last typed-ahead key arrived while the plugin centre was busy.
    plugins_ahead: Option<Instant>,
    /// Last time a background settings `wait` refresh was sent.
    plugins_wait_poll: Option<Instant>,
    /// Compatible catalog merged from Chilpa's three tabs, with the search text last asked.
    plugins_catalog: plugins::CatalogMerge,
    scan_seen: u64,
    /// The folder `:add` is reading, until the scan ends and the bar says so.
    reading: Option<std::path::PathBuf>,
    /// What `open.rs` keeps: files and links opened from outside.
    opening: open::Opening,
    /// A playlist file that is being read (`playlist_files.rs`).
    importing: Option<playlist_files::Importing>,
    /// The look for the files of a playlist, until all have answered (`playlist_tidy.rs`).
    gone_look: Option<playlist_tidy::GoneLook>,
    /// How long that look waits for the next answer of the disk. A test sets it.
    pub gone_patience: std::time::Duration,
    /// What `play_words.rs` keeps: the theme that plays, and the question about the words.
    pub(super) play: play_words::PlayWords,
    /// Active first-start animation (`0.5.0` "sharpen", or `:intro NAME`).
    pub intro: Option<crate::intro::Playing>,
    /// One-line "New in VERSION: ..." summary shown alongside the start animation.
    pub intro_line: String,
    /// Armed to start the animation on the first Home shelves draw if any cover exists.
    pub intro_armed: bool,
    /// Cover rectangles recorded during `shelves::draw` for the current frame.
    pub(crate) intro_slots: Vec<intro::IntroSlot>,
}

/// Optional hook for opening a sign-in URL without spawning a local browser process.
pub type UrlOpener = Box<dyn FnMut(&str) -> Result<(), String>>;

fn route(screen: Screen, id: i64, key: &str) -> Route {
    Route { screen, id, key: key.to_string() }
}

/// The keys this window starts with. Changing them through the facade also writes them down, and the desktop
/// reads the same settings; what the listener chose is put back as it was.
fn start_keys(api: &mut Chilpa) {
    let chosen = api.preference(KEYMAP).unwrap_or_default();
    let own = api.preference(OWN_KEYS).unwrap_or_default();
    let given: HashMap<String, serde_json::Value> = serde_json::from_str(&own).unwrap_or_default();
    let without: Vec<&str> = NO_KEY_HERE.into_iter().filter(|id| given.contains_key(*id)).collect();
    // Vi unless the listener chose a keymap.
    if chosen.is_empty() {
        api.keys_command("keymap", "vi");
    }
    // A key given in the desktop to an action without a key here would take it from the action that has it here.
    for id in &without {
        api.keys_command("reset", id);
    }
    if chosen.is_empty() {
        api.remember_preference(KEYMAP, "");
    }
    if !without.is_empty() {
        api.remember_preference(OWN_KEYS, &own);
    }
}

impl App {
    pub fn new(api: Chilpa, terminal: Terminal, every_key: bool) -> App {
        App::with_playback(api, terminal, every_key, Playback::Own)
    }

    pub fn with_playback(mut api: Chilpa, terminal: Terminal, every_key: bool, playback: Playback) -> App {
        let _keep = crate::services::Keeping::new();
        start_keys(&mut api);
        if matches!(playback, Playback::Own) {
            crate::dj::Dj::mend(&mut api);
        }
        let volume_notice = volume_start::check(&mut api);
        let config = Config::load();
        // Home first, unless the albums were chosen; the same tabs follow either way.
        let mut tabs = Tabs::at(Route::of(Screen::Home));
        for screen in [Screen::Albums, Screen::Artists, Screen::Tracks] {
            tabs.open(Route::of(screen));
        }
        tabs.activate(usize::from(config.start == chilpa_chiltuipa_home::Start::Albums));
        // A window of the player leaves what is remembered of the radio to the player.
        let own = matches!(playback, Playback::Own);
        let (tell, told) = channel();
        let gallery = Gallery::new(terminal.art.clone());
        let mut app = App {
            shuffle: api.shuffle(),
            repeat: api.repeat(),
            art_revision: api.artwork_rev(),
            pictures_seen: api.source_revisions().1,
            pictures_drawn: Instant::now(),
            pictures_every: source_album::PICTURES_EVERY,
            standins: Default::default(),
            standin_kept: standin::KEPT,
            shelf: Default::default(),
            api,
            playback,
            terminal,
            gallery,
            icons: Default::default(),
            radio_art: Default::default(),
            signs: Default::default(),
            album_froms: HashMap::new(),
            playing_from: None,
            tabs,
            pages: HashMap::new(),
            queue: None,
            queue_edits: Vec::new(),
            queue_held: None,
            playlist_edits: chilpa_chiltuipa_playlists::History::new(),
            marked: chilpa_chiltuipa_playlists::Marks::default(),
            queue_marked: marking::QueueMarks::default(),
            copied: Vec::new(),
            folders: None,
            dj_page: None,
            blocklist: None,
            blocked: BlockMarks::default(),
            chilpa_said: String::new(),
            ban: Default::default(),
            folders_seen: u64::MAX,
            rescanning: false,
            chord: false,
            lyrics: false,
            immersive: false,
            boss: None,
            command: None,
            sheet: None,
            menu: None,
            outputs: None,
            outputs_trouble: String::new(),
            outputs_watched: false,
            settings: None,
            settings_behind: None,
            settings_watched: None,
            lyricpage: None,
            picker: None,
            confirm: None,
            question_seen: false,
            info: None,
            servers_page: None,
            radio_page: None,
            stations: crate::radio::load_stations(),
            radio: if own { radio::RadioState::persisting() } else { radio::RadioState::default() },
            dj: Default::default(),
            radio_pictures: Default::default(),
            disk: disk::DiskThread::default(),
            album_covers: album_cover::AlbumCovers::new(if cfg!(test) { None } else { album_cover::default_store_path() }),
            artist_pictures: Default::default(),
            artist_dwell: artist_cover::PORTRAIT_DWELL,
            artist_album_dwell: artist_cover::ALBUM_DWELL,
            pending_tune: None,
            immersive_tune_delay: radio::IMMERSIVE_TUNE_DELAY,
            servers_ahead: None,
            source_waits: Vec::new(),
            source_patience: source_album::PATIENCE,
            source_seen: (0, 0),
            source_polled: Instant::now(),
            servers_rest: servers::REST,
            plugins_rest: servers::REST,
            open_url: None,
            servers_lines: Vec::new(),
            now: Playing::default(),
            verdict: Verdict::default(),
            device: Default::default(),
            volume: VolumeView::default(),
            lyric_lines: Vec::new(),
            lyric_at: -1,
            scan: String::new(),
            notice: String::new(),
            reader: Default::default(),
            reach: Default::default(),
            server_watch: Default::default(),
            last_remote_path: String::new(),
            servers_sync_at: None,
            servers_sync_line: String::new(),
            filter_text: String::new(),
            quit: false,
            quit_player: false,
            window_only: false,
            keep_player: false,
            detach: false,
            theme_file: if config.theme == crate::ui::theme::Theme::Chilpa && !config.chilpa_theme.is_empty() {
                crate::ui::theme_file::load_for_slug(&config.chilpa_theme).ok().flatten()
            } else {
                None
            },
            config,
            home: screens::Home::default(),
            discover: Default::default(),
            ctrl_c: None,
            pending_z: false,
            every_key,
            room: 20,
            columns: 0,
            drawn: Vec::new(),
            pointer: mouse::State::default(),
            filter: Filter::default(),
            worker: None,
            joined: HashMap::new(),
            more_folders: 0,
            every_album: None,
            torn: None,
            hunt: None,
            searched: Default::default(),
            playlist_find: String::new(),
            playlists_checked: None,
            deletions: Default::default(),
            plugin_page: Default::default(),
            finding: false,
            playlist_counts: (0, 0),
            asked_last: 0,
            search_hints: 0,
            fresh: Vec::new(),
            torn_old: false,
            unjoined: false,
            rejoined: None,
            hunt_slice: crate::torn::SLICE_SONGS,
            tell,
            told,
            marks: None,
            rating: Default::default(),
            mix: Default::default(),
            mix_asked: Default::default(),
            timers: Default::default(),
            lyrics_seen: 0,
            volume_seen: u64::MAX,
            outputs_seen: u64::MAX,
            gone: Default::default(),
            gone_list: (u64::MAX, Vec::new()),
            last_input: None,
            gone_said: String::new(),
            outputs_asked: None,
            cast_pending: false,
            cast_watched: false,
            cast_seen: String::new(),
            cast_error_seen: None,
            cast_remote_seen: None,
            output_lookup: None,
            output_verdict: None,
            plugins: None,
            plugins_seen: None,
            plugins_known: false,
            plugins_updates: None,
            plugins_ahead: None,
            plugins_wait_poll: None,
            plugins_catalog: plugins::CatalogMerge::default(),
            scan_seen: u64::MAX,
            reading: None,
            opening: Default::default(),
            importing: None,
            gone_look: None,
            gone_patience: playlist_tidy::PATIENCE,
            play: Default::default(),
            intro: None,
            intro_line: String::new(),
            intro_armed: false,
            intro_slots: Vec::new(),
        };
        if let Some(said) = volume_notice {
            app.notice = said;
        }
        app.blocked_read();
        app.load();
        app.tick();
        app
    }

    /// Chilpa keeps the text of an error until the next song starts. This one was about the start and is over (#469).
    pub fn error_is_over(&mut self, why: String) {
        if !why.is_empty() && self.now.error == why {
            self.now.error.clear();
        }
        self.chilpa_said = why;
    }


}
