# Tests of the window

Shared makers of fixtures live in `common/mod.rs` and are used with `turn_with(maker)` (only the first call of a
test program decides what the library holds).

- `editions`: one record in three editions.
- `untidy_covers`: records a real library has and a tidy fixture does not, one song each, generated. "Untidy None"
  has no picture at all, "Untidy Photos" only photos in subfolders, "Untidy Wide", "Tall" and "Tiny" odd pictures,
  "Untidy Broken" a `cover.jpg` that is not a picture, "Untidy Empty" an empty one, "Untidy Huge" 42 MB of nothing a
  decoder reads, "Untidy Locked" one that cannot be read.
  Use it for any page that draws covers; see `untidy_covers.rs` (Home and Albums) and `other_edition_cover.rs`.
- `untidy`: the whole "untidy" library, `untidy_covers` and more; see `untidy.rs`. Write it to a new folder for a look
  with the real program: `cargo run -p chiltuipa --example library -- NEW-FOLDER untidy`.
  - Covers: "Untidy Inside" has its picture only inside the audio file, in "Untidy Inside Broken" that one is no picture.
  - Editions: "Layers" as a CD, in 24 bit and in DSD. Only the CD has a cover, and the better ones hide it.
  - Tags: in "Untidy Titles" a song without a title, with an empty and a blank one, "Track 07", a file name as title and
    a title that cannot be read, all without year and genre; "Unnumbered"; "Loose Songs" without any artist;
    "Mixed Bag" (Various Artists) and "Uncredited Mix" (the same without the tag); "Spelling 1" to "3", one artist in
    three spellings.
  - Names (`untidy_names`), each as song, artist and record: Japanese, Hebrew, Arabic, joined emoji, broken letters,
    control characters, a mark that turns the text round, and two (`long_names`) longer than a window is wide.

Two more that go with it (#286):

- `late_server.rs` has a pretend OpenSubsonic server that can hold back any answer (`Server::hold`, `release`) and count
  how often each thing was asked for.
- `fixtures/library-chilpa-0.1.5.sql` is a library as Chilpa 0.1.5 left it, written by the released chiltuipa 0.2.0 over
  nine generated songs and dumped as SQL. `old_library.rs` makes a database of it with `sqlite3`. It is never edited; the
  library of another old version is another file.
- `fixtures/library-chilpa-0.1.6.sql` is that library as the released chiltuipa 0.5.1 raised it to version 72 (Chilpa 0.1.6).
