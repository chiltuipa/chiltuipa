# chilpa-chiltuipa-mouse

What a mouse does in a terminal window, from where things were drawn. Plain data in, plain data out: no terminal code, no clock, no I/O, no Chilpa crate. Named like Chilpa's core crates so that Chilpa could take it as it is; it is not Chilpa's and is not published (`publish = false`).

## What it does

- `Map`: where the last frame drew the tabs, the rows of the list and the progress line. The terminal part rebuilds it on every draw; `Map::hit(x, y)` says what is at a cell (`Target::Tab`, `Target::Row`, `Target::Progress` as a thousandth of the line).
- `Mouse::handle(&map, pointer, now_ms)`: a plain left press on a row selects it (`Act::Select`), a second one on the same row within `double_ms` (400 by default; terminals send no double click) opens it (`Act::Open`); a press on a tab is `Act::Tab`, on the progress line `Act::Seek`.
- The wheel: `handle` adds the notches, `Mouse::scroll(limit)` gives the rows to move (three a notch, at most `limit`) and empties the sum, so a flood of events from a trackpad moves the list a screenful at most and does not run on.

## What it does not cover

- Reading the bytes of the terminal (crossterm does), switching mouse reporting on and off, drawing, and the actions themselves: that is `crates/chiltuipa/src/app/mouse.rs` and `main.rs`.
- Right click, the album grid, the lyrics, the buttons of the player and the volume: not yet (see the issue). A press with Shift, Ctrl or Alt held is never answered: terminals use those for their own text selection.
- Dragging (a press is the whole gesture for the progress line).

## Tests

Unit tests next to the code, property tests in `tests/properties.rs` (a hit is always inside what was drawn and names a row that exists; any stream of reports gives rows that exist and never panics; an open is exactly a second press on one row in time; the wheel never exceeds its limit), and a cargo-fuzz target in `fuzz/`.
