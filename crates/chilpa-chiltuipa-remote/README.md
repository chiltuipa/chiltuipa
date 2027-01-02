# chilpa-chiltuipa-remote

The control protocol of the player process ([#38](https://github.com/chiltuipa/chiltuipa/issues/38)):
the messages a window and a player send each other, how they are cut into frames, the limits on
what a peer may send and the rule for which versions work together. Pure data and bytes: no
terminal and no Chilpa; the Unix socket transport and the per-client writer threads are in this crate.

- **Needs:** `serde`, `serde_json`, `base64` and, on Unix, `libc`, all in Chilpa's lock. Nothing from Chilpa.
- **Wire:** a 4-byte little-endian length and then one UTF-8 JSON object with a `type` field.
  `encode_frame` and `write_frame` write, `read_frame` reads from a blocking reader, `FrameDecoder`
  takes bytes in any pieces.
- **Limits** (checked on the way out as well as in): frame 1 MiB, string 4 KiB, list 5 000 entries,
  nesting 8. A string under a key named `data_b64` (at any depth) may be as long as a 256 KiB cover piece in
  base64; a cover chunk message is then checked as a real piece. Objects hold 5 000 entries at most
  and keys 4 KiB. A prefix above the cap
  is refused before anything is allocated. `FrameDecoder::push` has no cap of its own: push small
  pieces and drain with `next_message` after each. After an error the caller closes that connection.
- **Versions:** `[major, minor]`. The same major works at the lower minor; another major is
  `Refused`, with the player's version and build. Only `protocol` decides; `build` is for people.
  A reader ignores unknown fields and unknown messages, answers an unknown command with
  `unsupported`, and counts an unknown change (its `seq` is used, nothing else happens), so a 1.x
  peer can add fields, commands, changes and messages with a higher minor only.
- **The envelope rule for commands:** "unknown fields are ignored" holds for events and for purely descriptive
  data only. A field that changes what a command does ("only this copy", "without deleting") is never added to
  an existing command: an older player would ignore it and do the wider thing. It is a NEW command (an older
  player answers `unsupported`, does nothing, and the window says so: "The player cannot do that yet"), or the
  command names the minor it needs and is refused below it. Tested by `a_command_from_the_future_does_nothing_and_is_answered_unsupported`
  (`crates/chilpa-chiltuipa-tui-player/tests/host.rs`). The socket path and the lock file are fixed from the first release; the lock on
  the library and the output does not depend on the protocol's version.
- **Frozen from the first release:** the frame, `Hello`, `Welcome`, `Refused` and `Shutdown`, so
  that any version can end any other one. `Shutdown` is also accepted as the first message of a
  connection, without `Hello`. The player always saves; `save: false` no longer means "do not
  save" (the field stays). See the crate docs.
- **No paths, no secrets:** nothing the player sends holds a path. `AddLocal` carries one from a
  window and is honoured on the local socket only.
- **Tests:** `tests/roundtrip.rs` (every message round-trips, any cutting of the bytes gives the same
  messages, any bytes are a message or an error), `tests/limits.rs` (each limit both ways, unknown
  tags), `tests/golden.rs` with the files in `tests/fixtures/v1`, and `tests/snapshot.rs` (50 000
  queue entries as a snapshot, with the time printed; run it with `--release -- --nocapture`).
- **Fuzz:** `fuzz/` (own workspace): `remote_frame`, `remote_message`, `remote_cover` (and the ones named below), seeded from the
  fixtures. `cd crates/chilpa-chiltuipa-remote/fuzz && cargo +nightly fuzz run remote_message`.

- **Transport (`unix`, Unix only):** `$XDG_RUNTIME_DIR/chiltuipa/<profile>/player.sock`. On macOS,
  where that variable is unset, `TMPDIR` when the path still fits in `sockaddr_un`, otherwise
  `/tmp/chiltuipa-<uid>` (0700, this user). Directories
  0700, socket 0600, the peer's uid checked on every accept (`SO_PEERCRED`, `getpeereid`). A
  directory that is a symlink, not a directory, foreign or open to group or others is refused and
  left as it is. `Listener::bind` takes the held profile lock by value (`HoldsProfileLock`) and keeps it:
  dropping the listener removes its socket first and releases the lock after, so a successor never
  loses its socket. It binds `player.sock.<pid>`, sets the mode and renames it into place, so a client
  sees no socket, the old dead one or the finished new one; sockets a crash left behind are removed. `connect` and
  `connect_retry` are the window's side. Without `XDG_RUNTIME_DIR` or with a path past the
  `sockaddr_un` limit there is no transport (`TransportError`, no paths in it).
- **Transport (`pipe`, Windows only):** `\\.\pipe\chiltuipa-<sid>-<profile>`. The security
  descriptor allows that user only, remote clients are rejected, and the first instance takes
  the name so a squatter cannot. The peer is checked by process SID and, after the first bytes,
  by impersonation.
- **Writers (`writer`):** one thread per client. The command loop only queues (256 frames, never
  waits); the thread encodes, writes with a timeout, and builds snapshots from a function the caller
  gives, called on that thread, in chunks of at most 1000 entries. A full queue is replaced by a
  fresh snapshot, but only the changes and snapshot pieces in it are dropped: answers (`Done`, `Page`,
  `CoverChunk`), `Refused` and `Shutdown` stay, in order, and if those alone fill the queue the client
  is failed (`send` returns `Closed`). Changes the snapshot already holds are not written again. A
  window that leaves in the middle of a snapshot ends only its own thread. `finish_within(total)` ends
  a writer with one bound over all its writes.
- **Transport tests:** `tests/unix.rs` (modes, refusals, stale sockets, the peer check, a socket seen
  only whole, 8 windows at once for 100 rounds; `CHILPA_REMOTE_RACE_ROUNDS` changes the rounds),
  `tests/unix_peer.rs` (the cross-user refusal test, in its own binary so `sudo` subprocesses do not
  race with stale-socket probing across fork/exec),
  `tests/pipe.rs` on Windows (the same user talks, a bad profile is refused) and
  `tests/writer.rs`. Fuzz: `remote_stream` and `remote_socket_path`.

## State model and mirror (`state`, `mirror`, `script`)

The player's side is `state::State`: `apply(Op)` does one operation and returns the answer for the
sender and the changes with their `seq`. A window's side is `mirror::Mirror`: one snapshot
(`Begin`, `Chunk`s, `End`), then changes in order. A gap, a repeat or a change that does not fit is an
error; the mirror then takes nothing but a new snapshot and keeps the last good model for drawing.
`State::snapshot` is an immutable copy, cut by `Snapshot::updates(n)`, so it can be built on a
client's own thread. The stale-id rules (a gone id, or `Next { from }` for an entry that is no
longer current, answers `Stale` and changes nothing) are written at the top of `state.rs`.

**The model types are not the wire types.** They have the same names in places (`Change`,
`QueueItem`, `Transport`, `At`, `CmdResult`) and live only under `chilpa_chiltuipa_remote::state` and
`chilpa_chiltuipa_remote::mirror`; nothing of them is re-exported at the crate root, where the wire types are.
The model holds what is needed to keep the state equal, the wire carries what a window draws. The
conversion (later, in the player host and the window's connection) is:

| Wire (`message`) | Model (`state`) |
| --- | --- |
| `QueueItem { id, track, title, artist, album, duration_ms }` | `QueueItem { id, track }` in the queue; the text fields go to `NowPlaying` for the current entry and are fetched by the window for the others. `track` is text on the wire and `u64` in the model: a track id that is not a number is refused as bad request |
| `Transport { playing, paused, position_ms, rate_milli }` | `Transport { mode, position_ms, rate_milli }`: `playing` is `Playing`, `paused` is `Paused`, neither is `Stopped` (both is refused) |
| `Shuffle { on: bool }`, `Repeat { mode }` | `Change::Shuffle(bool)`, `Change::Repeat(Repeat)` (`off`, `all`, `one`). A repeat mode this build does not know is skipped like a change it does not know. Both are also in the snapshot (see below). Provisional like the rest |
| `Volume { volume: u16 }` | `u8` percent: the wire is in thousandths (0 to 1000, `VOLUME_MAX`), so the model takes the nearest tenth and the wire sends ten times the percent; more than 1000 is refused |
| `At::{Next, Later, After { id }}` | the same three; `Unknown` is answered `unsupported` before the model sees it |
| `Message::SnapshotBegin { seq, now_playing, transport, volume, outputs, library_rev, queue_len, current, shuffle, repeat }`, `QueueChunk`, `SnapshotEnd`, `Change { seq, change }` | `mirror::Update::{Begin, Chunk, End, Change}`. `SnapshotBegin` in the model also has `run` (from `Welcome.player_run`) and `current`. `run` comes from `Welcome.player_run`. `shuffle` and `repeat` are 1.x additions like `current`: a player without them is read as off (a repeat mode of a newer version too). `current` is the optional wire field `current` (a 1.x addition, since something can be current while stopped and `now_playing` is then empty); a player without it is read as "the entry that plays is the current one". `queue_len` is `u64` on the wire and `usize` here: use `usize::try_from`, and refuse what does not fit. The wire `outputs` the mirror does not hold yet |
| `NowPlaying { item: Option<QueueItem> }` (change and snapshot) | `NowPlaying { item, title, artist, album, duration_ms }` in `Option`: `duration_ms: Option<u64>` on the wire becomes `u64` (unknown is 0) |
| `Change::Unknown` | `Change::Unknown`: the mirror takes it, counts its `seq` and changes nothing, so it stays in step. A state never makes one |
| `Sound { muted, locked, source, output, route, status, summary, processing, trouble }` (every field has a default; also in `SnapshotBegin` as `sound` and as `Change::Sound`) | the same, texts cut to 4 KiB |
| `Mute { on }`, `Sleep { minutes }`, `Set { key, value }`, `SaveQueue { name }`, `SetOutput { id }` | commands the player's engine does; an engine that does not answers `unsupported` |
| `CmdResult::{Ok, Stale}`, `Err { code, args }` | `state::CmdResult`; `ErrCode::{Empty, Invalid, TooMany, TooLong}` become `Code::BadRequest`, `QueueFull` becomes `Code::Busy` |

Tests: `tests/model.rs` (the stale-id cases; generated runs where a mirror started from a snapshot
at any point plus the changes after it equals the state; a dropped or doubled change is always found;
any updates never panic). Fuzz: `remote_state` and `remote_updates` over the same checks (`script.rs`),
seeds in `fuzz/corpus/`.

## Observing an engine (`observe`) and the conversion (`convert`)

The player does not apply a window's command to the model first: the engine is the truth. `State::observe(&Observed, now)` compares what the engine reports (queue entries as a track and an optional stable key, the current index, mode, position, rate, volume, now-playing text) with the model and returns the smallest changes, each with its `seq`: removals, then moves (only the entries outside a longest run that is already in order), then insertions, then the current entry, now-playing text, transport, volume, shuffle and repeat. An entry that stays keeps its id, also when the queue is moved, shuffled or holds one track several times (an entry with an engine key is paired by that key alone, wherever it stands, so two entries of one track are never mixed up: queue `[A1, A2, B]` with `A1` removed keeps `A2`'s id. A key that shows twice in one observation counts once, and the second entry is paired like one without a key. Only entries without a key are paired by track, an entry still at its place first and the rest in order; that cannot tell twins apart, so an engine should give keys. A key that now stands for another track is a new entry). An ordinary advance is `QueueCurrent`, `NowPlaying` and the `Transport` anchor again, never a new queue. The position is an anchor: playing gives no change unless it differs from the expected place by more than a second (`POSITION_JUMP_MS`); the time is an argument, no clock is read. Values past the protocol's limits are cut before they become changes. Known limit: every move is applied one at a time, so a reordering of a queue of 100 000 entries costs as much as the mirror does (quadratic); sizes of a few thousand are instant.

`convert` holds the table above as functions: `SnapshotMessages` (a snapshot as wire messages, built one at a time from a shared copy), `event_to_wire`, `update_from_wire` (a window's side), the transport, volume, answer and `At` conversions. Tests: `tests/observe.rs` and the unit tests of `convert`.

## Limits on the values of a peer

The mirror (and `State` for what it is given) checks, besides the wire limits of `message`: a
position or duration up to 2^53 ms (so no float loses it), a rate up to 10 000 thousandths and not
0 while playing, volume up to 100, texts up to 4 KiB (`MAX_TEXT`), a notice with at most 16 arguments
(`MAX_ARGS`), at most 5 000 entries in one `QueueInsert` or ids in one `QueueRemove`
(`MAX_ENQUEUE`), a queue up to 100 000 (`MAX_QUEUE`), a snapshot `seq` below `u64::MAX`. A value past
a limit is an error, and the mirror then needs a snapshot. Clearing a long queue is therefore
several `QueueRemove` changes, each of at most 5 000 ids; a window that renders between them sees
a shorter queue, never a wrong one. Time math on a position uses saturating arithmetic.

## Rules for the sender and the transport

- A snapshot is cut at a `seq`. The sender holds the changes that happen while it is built and,
  after `End`, sends only those above that `seq`; the mirror refuses one at or below it as a repeat.
- `QueueInsert` and `QueueRemove` each build a set of the whole queue (up to 100 000 entries):
  bounded, but the transport must rate-limit a client (the design says 200 commands a second) and
  the player's own changes are as often as its commands.
- `Mirror::current` is never an id outside the queue: `QueueRemove` of the current entry clears it
  at once, and the `QueueCurrent` that follows sets the successor.

## Limits that this crate does not enforce

The transport accepts and writes; the player host (`chilpa-chiltuipa-tui-player`, #38 part 4) owns these.
This crate documents them on `Listener::accept` and does not duplicate them.

- At most 16 windows at once (`MAX_CLIENTS` in `host.rs`); the next gets `Refused` and is closed.
- A window has 5 s (`HELLO_TIMEOUT` in `clients.rs`) to send `Hello`; an accepted stream has no read
  timeout otherwise, and `read_frame` allocates up to 1 MiB per connection once a length is read.
- Accept errors other than `WrongPeer`, `Interrupted` and `ConnectionAborted` (no descriptors, no
  memory): logged once, then a pause of 100 ms doubling to 5 s, reset on a success; they never end
  the host.
- The rate of commands per window (200 a second).
- `WRITE_TIMEOUT` (10 s) is per write: a peer that takes a byte every few seconds keeps its thread,
  but not more than the queue's memory, and the host's cap bounds the threads. The thread shuts the
  connection down when it ends; its descriptors close when the `ClientWriter` is dropped or
  finished, so a caller polls `is_closed` and drops it.
- `Listener::bind` does not probe for a live player; the profile lock is what keeps two apart, and
  `HoldsProfileLock` is a marker that cannot be checked by the compiler. Only the last path
  component of the runtime directory is checked: the user's own environment is trusted.

## Ping and Pong

`Ping { n }` from a window, `Pong { n }` from the player with the same `n`. The player's **command loop** writes the answer, in
its order with the commands, never a reader or writer thread: a loop that is stuck inside the engine (or a process that is stopped)
does not answer although its sockets still accept and read. So a window that has had no `Pong` for a while knows that the player
does not answer, which a closed socket cannot tell it. A ping is not a command (no rate limit) and not activity: it does not
restart the quiet period.
What to do about silence is the window's business: this crate only carries the messages.

## Internal protocol, and what falls away when Chilpa has its own daemon

This protocol is internal to chiltuipa: its window and its player. No option, file or document promises it to other programs, nothing of it is kept on disk (only the socket in the runtime folder), and a window and a player of different major versions refuse each other in plain words ("version 9.0.0 (protocol 2.0) runs ... `[y/N]`"). It may change or go in any release. A listener sees only `chiltuipa`, `:detach` and the options, never a word of it.

Where Chilpa's own interface (`chilpa-api`) has a call, our command means the same, so that a daemon of Chilpa's can take the place of our player with one new implementation of the window's side. The player's side already is one seam: the `Engine` trait of `chilpa-chiltuipa-tui-player` (the host keeps no knowledge of chilpa-api). What the window reaches around (`RemotePlayer` and the types of this crate used directly in `app/remote.rs`, `app/playback.rs`, `main.rs`, `overlay.rs`, `player/start.rs`) is listed in the pull request that added this table.

| Ours (command, state) | Chilpa's call (`chilpa-api`, as `FacadeEngine` uses it) | When Chilpa has a daemon |
|---|---|---|
| `Play`, `Pause`, `Toggle`, `Stop` | `set_paused`, `listen_command("play", ..)`, `stop` | falls away |
| `Next`, `Previous` | `next_track`, `back_pressed` | falls away |
| `Seek`, `SeekBy` | `seek` | falls away |
| `SetVolume`, `Mute`, `Sleep` | `set_player_volume`, `set_player_muted`, `sleep_in_minutes` | falls away |
| `SetOutput`, `Set` (audio settings) | `use_output_as_chosen`, `adjust` | falls away |
| `Shuffle`, `Repeat` | `set_shuffle`, `set_repeat` | falls away |
| `Enqueue`, `PlayTracks`, `PlayFrom`, `Remove`, `Move`, `Clear`, `SaveQueue` | queue calls (`play_from`, `play_next`, `play_later`, `remove_from_queue`, `clear_queue`) | falls away |
| `Query`, `Cover`, `AddLocal` | library calls of the facade | falls away |
| State model, snapshot and changes (`state`, `mirror`) | `now_playing`, `player_volume`, `repeat`, `shuffle`, the queue | falls away |
| `Hello`, `Welcome`, `Refused`, versions | none | falls away |
| `Ping`, `Pong`, hung-player question | none (ours: a player that hangs) | stays only if Chilpa's daemon can hang |
| Coming back to the same page, the settings kept on every way out | none (ours) | stays, in the window |
| Plain-terminal questions on a player of another build or library version | none (ours) | stays while two builds can meet |

`Cmd::Station { url, name, public }` plays a built-in radio station: the player owns it (saved list, next and previous, joining again), and `Sound` says which (`station`, `station_name`, `station_public`, `station_said`). `public` says that the address came from a public directory; the player then opens no private address for it.

`Cmd::Found { act, rows }` (a window sends hits of a service: `act` is `play`, `queue`, `next` or `later`, at most `MAX_FOUND` = 100 rows, each a `FoundCard`) is part of 1.0: the protocol has not been in a release. A player that does not know the command answers `unsupported` (the tag decodes to `Cmd::Unknown`), and the window says so once and does not send it again.

`Cmd::SyncServer`, `Cmd::SetServerEnabled`, `Cmd::RemoveServer`, `Cmd::Rate`, `Cmd::SetFavorite`, `Cmd::AddToPlaylist`, `Cmd::DeletePlaylist`, `Cmd::SimilarArtists` (answered with `Message::Page` up to 64 cleaned names), and `Cmd::ServerSetup` (with `Change::ServerSetup`, `SnapshotBegin.server_setup`, `Change::Servers`, and `SnapshotBegin.servers`) route music-server management, server playlist additions and deletions, similar-artist lookups, and rating/favorite writes from an attached window to the player so one syncer, writer, watcher, and credential store remain in the player. Sign-in credentials in `ServerSetup` use `SecretText` (redacted in `Debug` and zeroed on drop), `encode_message` and `decode_message` zero their temporary `serde_json::Value` strings, and encoded frame/outbox buffers are zeroed on drop or after sending (`serde_json`'s own internal parser/serializer allocations may not be zeroed); credentials are honoured on the local UID-checked Unix socket only.
