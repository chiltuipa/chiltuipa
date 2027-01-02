# Screen reader bench

A machine test of what a screen reader says while chiltuipa is used. It is the first test for [#26](https://github.com/chiltuipa/chiltuipa/issues/26) ("readable with a screen reader in the terminal"). It lives in `tools/tests/screen_reader/` and is not part of `cargo test`.

## What it is

One rootless podman container (Fedora 45, no network) holding:

- Xvfb, a virtual display;
- a session D-Bus and the AT-SPI bus (`at-spi2-core`);
- xfce4-terminal, a VTE terminal, running chiltuipa with a small library (`--art off`; `BENCH_ART=auto` for covers);
- Orca 51 as the screen reader;
- speech-dispatcher with a small module of our own (`conf/log-module.sh`) that appends every utterance to `/run/bench/speech.log`, so what would be spoken is a text file, and nothing needs a sound card. Its own `generic` module crashed under load and left the rest of a run silent. The module logs every utterance it is given, also those Orca would cancel by speaking the next one at once, so the log can hold more than a listener hears. Before the first check `run.sh` stops with a named reason when the session is not ready, Orca or speech-dispatcher is not running, the module is gone, or the log does not exist; the last check of a run needs the module alive, never asked to quit, and a log with text.

`xdotool` sends real key events to the terminal. After each key the driver waits until the speech log is quiet, takes what was added, and checks it. The terminal's own accessibility tree is read with `busctl` calls to `org.a11y.atspi` (the text caret and the line it is on), which is where a screen reader's cursor follows the program's cursor. Orca's key echo is turned off so only the program's output is judged. No Python is in our code (Orca itself is Python, in the container).

Files: `run.sh` (host entry, builds the image, runs everything, writes `report.md`), `session.sh` (starts the stack in the container), `lib.sh` (keys, waiting, assertions), `scenarios.sh` (the checks), `scenarios_background.sh` (music in the background: leaving and coming back, and the sentence about an output that went away; run it with `BENCH_CMD="bash --norc" BENCH_SCENARIOS=scenarios_background.sh`, because the program must be started from a shell that stays), `conf/` (speech-dispatcher), `Containerfile`.

## Run it

    tools/tests/screen_reader/run.sh

It builds chiltuipa in the builder image from `packaging/containers/ci.Containerfile`, or uses `CHILTUIPA_BIN` (a binary built on Fedora 45) with `CHILTUIPA_LIBRARY_BIN` (the `library` example, built the same way). The example writes the test music and runs in the bench's image, so the host needs podman and nothing else; when it fails the run stops with "the test music could not be made". The report is `target/screen-reader/report.md`; the raw speech is `speech.log` next to it. About 15 minutes. The nightly job is `.github/workflows/screen-reader.yml`.

The scenario "Sources in a search" (`sources.sh`, #244) runs only with `BENCH_SOURCES=1` (after the others) or `BENCH_SOURCES=only`: two source plugins answer a search, and with `:source icon`, `word` and `off` each row must name its source exactly once and nothing of a sign may be spoken. Chilpa runs plugins in a sandbox and never as root, so for this scenario the container runs as a plain user and may make namespaces. The image is tagged with the hash of the Containerfile, so a changed Containerfile builds a new image by itself.

A check marked `BUG=#N` in `scenarios.sh` is a known bug that is expected to fail. If it starts to pass the run fails, so the marker is removed with the fix. Any other failure fails the run. No marker exists today. `BUG=~#N` is for a fault that comes and goes ("observed only": it may pass or fail by timing and never fails the run).

Two runs show that the checks still see something, and both must fail: `BENCH_READER=off tools/tests/screen_reader/run.sh` (chiltuipa without its screen reader mode) and `BENCH_CMD="sleep 9999" tools/tests/screen_reader/run.sh` (a program that shows nothing).

## What it checks

The home page, the album list, an album page, search, the queue and its editing, help and the keys sheet (the cursor is on the first visible line, so each key speaks one line), the cover view (`z`: "Cover view" on entry, the row on leaving), the command line, settings, plugins, playlists with their picker, themes, the mouse switch, ratings, playing, lyrics, a list of 42 albums in a window of 30 lines,, the lists of songs that fit (each row says title, artist and reason once; the sentence of a short list and of a full one; `:swarm similar on` with what it does) and outputs. For each: the name of the page is spoken; the row under the cursor is spoken after `j`, `k`, Down and Up, and the end of a list is said; the terminal cursor is on that row; an action and an error are spoken as sentences; leaving the page says where one is; no drawing characters or the words a reader says for them; nothing is said when nothing is pressed (the check needs silence, not a short sentence). A check that a word is not spoken or that nothing is garbage fails when nothing was spoken at all; `said_once` demands exactly one match, for notices, page titles and questions.

## How Orca decides what to speak

Read in the source of Orca 51 (`scripts/terminal`, `ax_utilities_event.py`) and seen in its log; the screen reader mode (`crates/chiltuipa/src/reader.rs`) is built on it:

- The terminal reports one span of new text, from the first to the last character that differs. A sentence that shares letters with the one before arrives without them: "laying" where "Paused" becomes "Playing".
- After Up and Down the line the cursor went to is spoken. New text that ends exactly at the cursor is taken for the answer to the key: it is spoken, and the line of the cursor is not spoken again. With the cursor in front of the new text both are. So the cursor stands behind "End of list", unless the page above changed as well.
- After a letter all new text of more than one character is spoken, but only down to the line of the cursor.
- After Enter and Tab all new text is spoken.
- After any other key, or without one, new text is spoken only when it ends exactly at the cursor.
- Newer versions of at-spi2-core have no `ScreenReaderEnabled` any more. Orca itself is found by its name on the session bus, `org.gnome.Orca1.Service`.

## What it proves, and what it does not

It proves that, with Orca 51 in a VTE terminal, the checks above pass or fail as listed, and it keeps the passing ones from breaking. It does not cover: other screen readers (NVDA, VoiceOver, Narrator) or other terminals; braille; the sound of the speech, only its text; real people (a blind user may find problems a script cannot, and the other way round); contrast; the Flatpak. The outputs in the list are those of the machine, by name only: the container has no sound device. The first one, the system's output, leads to a sound card that does not exist (`session.sh`; not with `BENCH_PIPEWIRE=1`), so the check of an output that fails gives the same result with and without sound cards in the machine.

Music in the background (`scenarios_background.sh`, #38) runs with `BENCH_CMD="bash --norc" BENCH_SCENARIOS=scenarios_background.sh`. Its scenario "B4 the output went away" needs `BENCH_PIPEWIRE=1`: the container then runs PipeWire with a null sink `bench` (the output the player plays to) and a second one, `keep`, which stays as the default and gives the graph its clock. The scenario plays a song on `bench`, takes the sink away with `pactl unload-module`, and looks for "The output Bench is gone. Paused at M:SS." once, with the window open (B4a) and with a window that comes back after `:detach` (B4b). Without `BENCH_PIPEWIRE` B4 says "NOT RUN" and counts as failed. Scenario "Home: Discover after a play" plays a song first, because Discover needs at least one play.
