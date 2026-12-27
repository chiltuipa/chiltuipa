//! One example of every message, and the generators of the property tests.
#![allow(dead_code)]

use chilpa_remote::*;
use proptest::prelude::*;

pub fn item(id: u64) -> QueueItem {
    QueueItem {
        id,
        track: format!("t{id}"),
        title: format!("Title {id}"),
        artist: "Artist".into(),
        album: "Album".into(),
        duration_ms: Some(200_000 + id),
    }
}

pub fn transport() -> Transport {
    Transport {
        playing: true,
        paused: false,
        position_ms: 12_345,
        rate_milli: 1000,
    }
}

/// Name of the golden file and the message it holds. Every variant of every enum that has a
/// shape of its own is in here at least once.
pub fn examples() -> Vec<(&'static str, Message)> {
    let v = Version { major: 1, minor: 0 };
    vec![
        (
            "hello",
            Message::Hello {
                protocol: v,
                build: "0.4.0+abc123".into(),
                client: ClientKind::Window,
            },
        ),
        (
            "welcome",
            Message::Welcome {
                protocol: v,
                build: "0.4.0+abc123".into(),
                player_run: u64::MAX,
                library: None,
            },
        ),
        (
            "refused",
            Message::Refused {
                reason: RefuseReason::LibraryNewer,
                player_protocol: v,
                player_build: "0.4.0".into(),
            },
        ),
        ("shutdown", Message::Shutdown { save: true }),
        ("ping", Message::Ping { n: 7 }),
        ("pong", Message::Pong { n: 7 }),
        (
            "subscribe",
            Message::Subscribe {
                topics: vec![Topic::Playback, Topic::Queue, Topic::Library],
            },
        ),
        (
            "snapshot_begin",
            Message::SnapshotBegin {
                seq: 7,
                now_playing: Some(item(41)),
                transport: transport(),
                volume: 800,
                outputs: vec![Output {
                    id: "default".into(),
                    name: "Built-in".into(),
                    current: true,
                }],
                library_rev: 3,
                queue_len: 2,
                current: Some(41),
                shuffle: true,
                repeat: RepeatMode::All,
                sound: sound(),
            },
        ),
        (
            "queue_chunk",
            Message::QueueChunk {
                items: vec![item(41), item(42)],
            },
        ),
        ("snapshot_end", Message::SnapshotEnd),
        (
            "change_transport",
            Message::Change {
                seq: 8,
                change: Change::Transport(transport()),
            },
        ),
        (
            "change_shuffle",
            Message::Change {
                seq: 9,
                change: Change::Shuffle { on: true },
            },
        ),
        (
            "change_repeat",
            Message::Change {
                seq: 10,
                change: Change::Repeat {
                    mode: RepeatMode::One,
                },
            },
        ),
        (
            "change_queue_insert",
            Message::Change {
                seq: 9,
                change: Change::QueueInsert {
                    after: Some(41),
                    items: vec![item(43)],
                },
            },
        ),
        (
            "change_sound",
            Message::Change {
                seq: 11,
                change: Change::Sound(sound()),
            },
        ),
        (
            "command_mute",
            Message::Command {
                req: 5,
                cmd: Cmd::Mute { on: true },
            },
        ),
        (
            "command_sleep",
            Message::Command {
                req: 6,
                cmd: Cmd::Sleep { minutes: 30 },
            },
        ),
        (
            "command_set",
            Message::Command {
                req: 7,
                cmd: Cmd::Set {
                    key: "playback.gapless".into(),
                    value: "true".into(),
                },
            },
        ),
        (
            "command_save_queue",
            Message::Command {
                req: 8,
                cmd: Cmd::SaveQueue {
                    name: "Evening".into(),
                },
            },
        ),
        (
            "change_notice",
            Message::Change {
                seq: 10,
                change: Change::Notice {
                    code: "output-lost".into(),
                    args: vec!["x".into()],
                },
            },
        ),
        (
            "command_next",
            Message::Command {
                req: 1,
                cmd: Cmd::Next { from: 41 },
            },
        ),
        (
            "command_enqueue",
            Message::Command {
                req: 2,
                cmd: Cmd::Enqueue {
                    tracks: vec!["t1".into()],
                    at: At::After { id: 41 },
                },
            },
        ),
        (
            "command_play_tracks",
            Message::Command {
                req: 4,
                cmd: Cmd::PlayTracks {
                    tracks: vec!["41".into(), "path:/m/a.flac".into()],
                    start: 1,
                },
            },
        ),
        (
            "command_query",
            Message::Command {
                req: 3,
                cmd: Cmd::Query {
                    what: What::Search {
                        text: "blue".into(),
                    },
                    order: Order::Name,
                    offset: 0,
                    limit: 100,
                },
            },
        ),
        (
            "done_stale",
            Message::Done {
                req: 1,
                result: CmdResult::Stale,
            },
        ),
        (
            "done_err",
            Message::Done {
                req: 2,
                result: CmdResult::Err {
                    code: Code::Unsupported,
                    args: vec![],
                },
            },
        ),
        (
            "page",
            Message::Page {
                req: 3,
                offset: 0,
                total: 1,
                rows: vec![Row {
                    id: "a1".into(),
                    label: "Album".into(),
                    detail: String::new(),
                }],
            },
        ),
        (
            "cover_chunk",
            Message::CoverChunk {
                req: 4,
                part: 0,
                of: 1,
                mime: "image/png".into(),
                data_b64: "iVBORw0KGgo=".into(),
            },
        ),
    ]
}

// ---- generators ----

pub fn sound() -> Sound {
    Sound {
        muted: true,
        locked: "The device has its own volume knob".into(),
        source: "FLAC 24/96".into(),
        output: "Built-in".into(),
        route: "ALSA (plughw) · direct".into(),
        status: "unchanged".into(),
        summary: "Unchanged samples".into(),
        processing: "Unchanged".into(),
        trouble: String::new(),
        output_id: String::new(),
    }
}

fn sound_s() -> impl Strategy<Value = Sound> {
    (any::<bool>(), text(), text(), text(), text(), text()).prop_map(
        |(muted, locked, source, output, route, trouble)| Sound {
            muted,
            locked,
            source,
            output_id: output.clone(),
            output,
            route,
            trouble,
            ..Sound::default()
        },
    )
}

fn text() -> impl Strategy<Value = String> {
    prop_oneof![
        "[a-zA-Z0-9 ]{0,24}",
        // Any characters, including controls and quotes, kept well under the limit.
        proptest::collection::vec(any::<char>(), 0..40)
            .prop_map(|c| c.into_iter().collect::<String>()),
    ]
}

pub fn version() -> impl Strategy<Value = Version> {
    (any::<u16>(), any::<u16>()).prop_map(|(major, minor)| Version { major, minor })
}

pub fn queue_item() -> impl Strategy<Value = QueueItem> {
    (
        any::<u64>(),
        text(),
        text(),
        text(),
        text(),
        proptest::option::of(any::<u64>()),
    )
        .prop_map(|(id, track, title, artist, album, duration_ms)| QueueItem {
            id,
            track,
            title,
            artist,
            album,
            duration_ms,
        })
}

pub fn transport_s() -> impl Strategy<Value = Transport> {
    (any::<bool>(), any::<bool>(), any::<u64>(), 1u32..=4000).prop_map(
        |(playing, paused, position_ms, rate_milli)| Transport {
            playing,
            paused,
            position_ms,
            rate_milli,
        },
    )
}

fn items(max: usize) -> impl Strategy<Value = Vec<QueueItem>> {
    proptest::collection::vec(queue_item(), 0..max)
}

fn ids() -> impl Strategy<Value = Vec<u64>> {
    proptest::collection::vec(any::<u64>(), 0..30)
}

fn args() -> impl Strategy<Value = Vec<String>> {
    proptest::collection::vec(text(), 0..4)
}

pub fn change() -> impl Strategy<Value = Change> {
    prop_oneof![
        proptest::option::of(queue_item()).prop_map(|item| Change::NowPlaying { item }),
        transport_s().prop_map(Change::Transport),
        (0u16..=1000).prop_map(|volume| Change::Volume { volume }),
        any::<bool>().prop_map(|on| Change::Shuffle { on }),
        prop_oneof![
            Just(RepeatMode::Off),
            Just(RepeatMode::All),
            Just(RepeatMode::One)
        ]
        .prop_map(|mode| Change::Repeat { mode }),
        (proptest::option::of(any::<u64>()), items(5))
            .prop_map(|(after, items)| Change::QueueInsert { after, items }),
        ids().prop_map(|ids| Change::QueueRemove { ids }),
        (any::<u64>(), proptest::option::of(any::<u64>()))
            .prop_map(|(id, after)| Change::QueueMove { id, after }),
        proptest::option::of(any::<u64>()).prop_map(|id| Change::QueueCurrent { id }),
        any::<u64>().prop_map(|rev| Change::LibraryChanged { rev }),
        (text(), args()).prop_map(|(code, args)| Change::Notice { code, args }),
        sound_s().prop_map(Change::Sound),
    ]
}

fn at() -> impl Strategy<Value = At> {
    prop_oneof![
        Just(At::Next),
        Just(At::Later),
        any::<u64>().prop_map(|id| At::After { id })
    ]
}

fn what() -> impl Strategy<Value = What> {
    prop_oneof![
        Just(What::Albums),
        Just(What::Artists),
        text().prop_map(|album| What::Tracks { album }),
        text().prop_map(|text| What::Search { text }),
    ]
}

fn cmd() -> impl Strategy<Value = Cmd> {
    let simple = prop_oneof![
        Just(Cmd::Play),
        Just(Cmd::Pause),
        Just(Cmd::Toggle),
        Just(Cmd::Stop),
        Just(Cmd::Clear)
    ];
    let transport = prop_oneof![
        any::<u64>().prop_map(|from| Cmd::Next { from }),
        any::<u64>().prop_map(|from| Cmd::Previous { from }),
        (any::<u64>(), any::<u64>()).prop_map(|(item, to_ms)| Cmd::Seek { item, to_ms }),
        (any::<u64>(), any::<i64>()).prop_map(|(item, by_ms)| Cmd::SeekBy { item, by_ms }),
        (0u16..=1000).prop_map(|volume| Cmd::SetVolume { volume }),
        text().prop_map(|id| Cmd::SetOutput { id }),
        any::<bool>().prop_map(|on| Cmd::Shuffle { on }),
        prop_oneof![
            Just(RepeatMode::Off),
            Just(RepeatMode::All),
            Just(RepeatMode::One)
        ]
        .prop_map(|mode| Cmd::Repeat { mode }),
    ];
    let queue = prop_oneof![
        (proptest::collection::vec(text(), 0..6), at())
            .prop_map(|(tracks, at)| Cmd::Enqueue { tracks, at }),
        (proptest::collection::vec(text(), 0..6), any::<u64>())
            .prop_map(|(tracks, start)| Cmd::PlayTracks { tracks, start }),
        any::<u64>().prop_map(|id| Cmd::PlayFrom { id }),
        ids().prop_map(|ids| Cmd::Remove { ids }),
        (any::<u64>(), proptest::option::of(any::<u64>()))
            .prop_map(|(id, after)| Cmd::Move { id, after }),
    ];
    let library = prop_oneof![
        (
            what(),
            prop_oneof![Just(Order::Name), Just(Order::Added)],
            any::<u64>(),
            1u32..=500
        )
            .prop_map(|(what, order, offset, limit)| Cmd::Query {
                what,
                order,
                offset,
                limit
            }),
        prop_oneof![
            text().prop_map(|id| CoverOf::Album { id }),
            any::<u64>().prop_map(|id| CoverOf::Item { id })
        ]
        .prop_map(|of| Cmd::Cover { of }),
        text().prop_map(|path| Cmd::AddLocal { path }),
        any::<bool>().prop_map(|on| Cmd::Mute { on }),
        (0u32..=MAX_SLEEP_MINUTES).prop_map(|minutes| Cmd::Sleep { minutes }),
        (text(), text()).prop_map(|(key, value)| Cmd::Set { key, value }),
        text().prop_map(|name| Cmd::SaveQueue { name }),
    ];
    prop_oneof![simple, transport, queue, library]
}

fn result() -> impl Strategy<Value = CmdResult> {
    prop_oneof![
        Just(CmdResult::Ok),
        Just(CmdResult::Stale),
        (
            prop_oneof![
                Just(Code::Unsupported),
                Just(Code::BadRequest),
                Just(Code::NotFound),
                Just(Code::Busy),
                Just(Code::RateLimited),
                Just(Code::Internal)
            ],
            args()
        )
            .prop_map(|(code, args)| CmdResult::Err { code, args }),
    ]
}

pub fn message() -> impl Strategy<Value = Message> {
    let envelope = prop_oneof![
        (
            version(),
            text(),
            prop_oneof![Just(ClientKind::Window), Just(ClientKind::Cli)]
        )
            .prop_map(|(protocol, build, client)| Message::Hello {
                protocol,
                build,
                client
            }),
        (
            version(),
            text(),
            any::<u64>(),
            proptest::option::of(any::<u32>())
        )
            .prop_map(|(protocol, build, player_run, library)| Message::Welcome {
                protocol,
                build,
                player_run,
                library
            }),
        (
            prop_oneof![
                Just(RefuseReason::Protocol),
                Just(RefuseReason::LibraryNewer),
                Just(RefuseReason::LibraryUnreadable)
            ],
            version(),
            text()
        )
            .prop_map(|(reason, player_protocol, player_build)| Message::Refused {
                reason,
                player_protocol,
                player_build
            }),
        any::<bool>().prop_map(|save| Message::Shutdown { save }),
        any::<u64>().prop_map(|n| Message::Ping { n }),
        any::<u64>().prop_map(|n| Message::Pong { n }),
    ];
    let state = prop_oneof![
        proptest::collection::vec(
            prop_oneof![
                Just(Topic::Playback),
                Just(Topic::Queue),
                Just(Topic::Library),
                Just(Topic::Notices)
            ],
            0..5
        )
        .prop_map(|topics| Message::Subscribe { topics }),
        (
            any::<u64>(),
            proptest::option::of(queue_item()),
            transport_s(),
            0u16..=1000,
            proptest::collection::vec(
                (text(), text(), any::<bool>()).prop_map(|(id, name, current)| Output {
                    id,
                    name,
                    current
                }),
                0..4
            ),
            any::<u64>(),
            any::<u64>(),
            proptest::option::of(any::<u64>()),
            any::<bool>(),
            prop_oneof![
                Just(RepeatMode::Off),
                Just(RepeatMode::All),
                Just(RepeatMode::One)
            ],
            sound_s(),
        )
            .prop_map(
                |(
                    seq,
                    now_playing,
                    transport,
                    volume,
                    outputs,
                    library_rev,
                    queue_len,
                    current,
                    shuffle,
                    repeat,
                    sound,
                )| Message::SnapshotBegin {
                    seq,
                    now_playing,
                    transport,
                    volume,
                    outputs,
                    library_rev,
                    queue_len,
                    current,
                    shuffle,
                    repeat,
                    sound,
                }
            ),
        items(8).prop_map(|items| Message::QueueChunk { items }),
        Just(Message::SnapshotEnd),
        (any::<u64>(), change()).prop_map(|(seq, change)| Message::Change { seq, change }),
    ];
    let talk = prop_oneof![
        (any::<u64>(), cmd()).prop_map(|(req, cmd)| Message::Command { req, cmd }),
        (any::<u64>(), result()).prop_map(|(req, result)| Message::Done { req, result }),
        (
            any::<u64>(),
            any::<u64>(),
            any::<u64>(),
            proptest::collection::vec(
                (text(), text(), text()).prop_map(|(id, label, detail)| Row { id, label, detail }),
                0..6
            )
        )
            .prop_map(|(req, offset, total, rows)| Message::Page {
                req,
                offset,
                total,
                rows
            }),
        (any::<u64>(), 1u32..=32, text(), "([A-Za-z0-9+/]{4}){0,16}").prop_flat_map(
            |(req, of, mime, data_b64)| {
                (0..of).prop_map(move |part| Message::CoverChunk {
                    req,
                    part,
                    of,
                    mime: mime.clone(),
                    data_b64: data_b64.clone(),
                })
            }
        ),
    ];
    prop_oneof![envelope, state, talk]
}
