# chilpa-chiltuipa-copies

The copies of an album as one entry, and the best copy of it. Plain rows in, plain data out: no terminal code, no I/O, no Chilpa crate. Named like Chilpa's core crates so that Chilpa could take it as it is; it is not Chilpa's and is not published (`publish = false`).

## What it does

`group(&[Track]) -> Vec<Album>`. Each `Album` holds its `Copy`s, best first. A copy is one folder in one format (or the folders of the discs of one set, or an SACD image with its extracted files). `pick(&album, remembered_id)` gives the copy the listener chose, or the best one when none was chosen or the chosen one is gone. Remembering the choice is the caller's: the copy `id` (folder and format) is what to store.

- Same album: title and credit compared with case, punctuation and apostrophes ignored, edition and format notes dropped (`Deluxe Edition`, `Remastered`, `[24-96]`, `[SACD]`, `(Disc 1)`), a leading year and "the" dropped. Live and remix notes are kept: another record. This mirrors `album_group` in `chilpa-library` (kept in step by hand) and adds disc markers and apostrophes.
- Album artist missing: the other files of the folder decide; a folder with several artists and no place twice is a compilation (`Various Artists`, `V.A.` and the like are one credit); a guest (`feat. ...`) is not part of the credit.
- One copy: one folder and one format. Formats in a folder that hold different places of the record (a bonus track, a second disc) are one copy; formats that hold the same place are separate copies. Disc folders (`CD1`, `Disc 2`, `Album CD2`) belong to the folder of the set. Parts in different folders that share no disc (disc 1 in FLAC, disc 2 in DSD) are one copy, as good as its weakest disc.
- SACD image: its tracks and the extracted files in or under its folder are one copy. The extracted file is in `tracks`; the image's track of the same song is in `also`. Every track is in exactly one of `tracks` or `also`.
- Best copy (`compare`, best first, each step only when the one before is level): not partial before partial (fewer than 3/4 of the tracks of the fullest copy); higher grade (tier DSD > hi-res > lossless > lossy > unknown, the order of Chilpa's quality icon; then bit depth; then sample rate; lossy files are their tier alone); more tracks; smaller id.

## What it does not cover

- What an output can play. DSD ranks over PCM here, as in Chilpa's tiers; a caller that knows its output cannot play DSD takes `copies` and picks by its own rule.
- Anything beyond what the tags and paths say: no fingerprints, no durations, no MusicBrainz. Two different albums spelled the same, by the same artist, in different folders are one album. A track with no album tag is one entry for each folder.
- Albums whose title differs by more than the notes above (a translated title, "&" against "and", a different Unicode form of the same letters).
- An extracted SACD in a folder that is neither the image's folder nor under it is its own copy.
- Reading the library or the files, the choice's storage, drawing, and the text a user reads (the crate returns data; there is no user-visible string, so no `chilpa_i18n`).

## Text in the answer

`Album.key` (the folder, for tracks with no album tag), the `format` of `Copy.quality` and `Copy.discs`, `Album.title`, `Album.artist`, `Copy.id` and `Copy.places` are tag text and paths as the files wrote them, not cleaned. The caller must strip control characters and cut them to the column width before drawing, as chiltuipa does with `ui::fit` for tags (architecture invariant 1). No call site exists yet; the terminal part must do it and test it.

## Cost

Work is linear in the number of tracks (with sorting): hash maps and a first-fit search instead of scans, so 100,000 tracks under one album key in any layout (many folders, one folder with many formats, many images) take a second or two. `tests/scale.rs` checks three such shapes against a time bound.

## Edges of the rules

- A guest (`feat.`, `ft.`, `featuring`) after the first word is cut from the credit; "with" is not. Two real artists joined by `feat.` count as the first one.
- Only the last ` - ` tail is taken as a note; `Stereo`, `Mono` and `Bonus` count as notes and are dropped, so a stereo and a mono record of one album are one album with two copies.
- A copy's quality is its weakest track; one low-rate bonus track makes a whole copy rank low.
- A first word that is a year (1900 to 2099) is dropped when more words follow.
- `Copy.id` is opaque (folder, format, bit depth, rate); compare it, do not parse it. An id changes when the folder or the format of the copy does, and the choice then falls back to the best copy.
- An image's extracted files are looked for up to 64 folders above them.

## A compilation a server tore apart

`compilations(&[Part]) -> Vec<Vec<i64>>` finds the albums a server made for each artist of one compilation (no album artist and no compilation tag in the files: 14 songs by 14 artists are 14 albums of one song). Parts are joined only when all of this holds: same title (as above) and year, at least three parts, each with another album artist (the same artist twice is a copy, not a part), a number on every song and no (disc, number) twice, the numbers together filling each disc from 1 with no gap, and one folder for all songs when the server names folders. "Various Artists" or no artist on a part, or a part in several folders, is never joined. Two artists' "Greatest Hits" stay two. The caller passes the albums of one server. Nothing is read or written but the rows.

## Needed from Chilpa

Nothing at build time. The terminal part reads `chilpa_api::TrackRow` and fills `Track` (`quality.tier` is `Tier` of `chilpa_api::Quality`, same order).

## How it is tested

`cargo test -p chilpa-chiltuipa-copies`: unit tests of the spelling and ranking rules (tables), fixtures of tag mess in `tests/fixtures`, and property tests (`proptest`): the answer does not depend on the order of the rows, every track is once in the answer, different albums are never merged, one album is never split, every copy is found and the order is `compare`'s. `proptest` is a dev-dependency Chilpa's lock does not have; it is only for the tests.
