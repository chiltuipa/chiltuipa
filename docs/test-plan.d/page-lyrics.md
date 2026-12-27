order: 361
risk: The lyrics page shows the words of the song, marks the sung line with a sign, shows plain lyrics as numbered text, fits lines again when only the width changes, keeps the listener's place after scrolling by hand until following is asked again (matching desktop Chilpa's `ui.lyrics.follow`), never panics on an odd answer, and redraws only when the line, the answer or the size changes
test: `chilpa-lyricview` unit tests and fuzz target `lyricview_parse`; `tests/lyricpage.rs` (exact full rows for timed, wide/long and track-change cases, width-only resize, manual scroll and resume with `f` and `:lyrics follow`)
where: CI; the fuzz target by hand
state: partial
