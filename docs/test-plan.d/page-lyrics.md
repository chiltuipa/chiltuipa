order: 361
risk: The lyrics page shows the words of the song, marks the sung line with a sign, shows plain lyrics as numbered text, never panics on an odd answer, and redraws only when the line or the answer changes
test: `chilpa-lyricview` unit tests and fuzz target `lyricview_parse`; `tests/lyricpage.rs` (`:lyrics` opens and closes the page over a real library)
where: CI; the fuzz target by hand
state: partial
