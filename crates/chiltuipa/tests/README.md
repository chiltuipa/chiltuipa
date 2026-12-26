# Tests of the window

Shared makers of fixtures live in `common/mod.rs` and are used with `turn_with(maker)` (only the first call of a
test program decides what the library holds).

- `editions`: one record in three editions.
- `untidy_covers`: records a real library has and a tidy fixture does not, one song each, generated. "Untidy None"
  has no picture at all, "Untidy Photos" only photos in subfolders, "Untidy Wide", "Tall" and "Tiny" odd pictures,
  "Untidy Broken" a `cover.jpg` that is not a picture, "Untidy Empty" an empty one, "Untidy Huge" 42 MB of nothing a
  decoder reads, "Untidy Locked" one that cannot be read. Not yet in it: a picture inside the audio file only.
  Use it for any page that draws covers; see `untidy_covers.rs` (Home and Albums) and `other_edition_cover.rs`.
