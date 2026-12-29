order: 361
risk: The lyrics page shows the words of the song, marks the sung line with a sign, shows plain lyrics as numbered text, fits lines again when only the width changes, keeps the listener's place after scrolling by hand across line changes and resizes while starting a new song at the top until following is asked again (matching desktop Chilpa's `ui.lyrics.follow` and saying so in words), respects `f` bindings in other keymaps, and redraws only when the line, the answer or the size changes
test: `chilpa-chiltuipa-lyricview` unit tests and fuzz target `lyricview_parse`; `tests/lyricpage.rs` (exact full rows for timed, wide/long and track-change cases, width-only resize, manual scroll, song change to top, restart, key repeats, untimed lyrics, `f` in `letters`/custom/chord keymaps, `App::columns` without resize and on growth, screen reader announcements, remote window refusal, resume with `f` and `:lyrics follow`)
where: CI; the fuzz target by hand
state: partial
