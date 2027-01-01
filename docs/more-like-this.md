# A playlist from one song

`chilpa-chiltuipa-mix` makes a list of songs that fit one song you pick (the seed), from your own library and your own listening, on your own computer. Nothing is sent anywhere unless you switch it on (`:swarm similar on`, see "Similar artists" below). Songs that live on a server take part with their tags and history like all others. This page is the written rule and what was measured. The page that shows it is called Song Swarm (`R` or `:swarm`, see the [guide](guide.md#song-swarm), [#143](https://github.com/chiltuipa/chiltuipa/issues/143)).

## What it reads

For each song: title, artist, album artist, album, genres, composers, label, whether it is spoken, silent or a fragment, whether you liked it, your rating (1 to 5), how often you played it, and how many hours ago it was last played. Beyond that: how often each other song was played in the seed's sessions, your own playlists, and what Chilpa knows of similar artists. Where the caller has no value, it leaves it empty, and that rule does not count.

Names are compared with case, spaces, punctuation and a leading "The" ignored. "A feat. B", "A; B" and "A • B" (as music servers join the artists of a duet) are by A and by B. "A & The Band", "A, B" and "A Quintet" are A, when the library also has A alone. "Clash, The" is "The Clash", "&" is "and", and accents do not count. "Various Artists", "[Unknown Artist]" and their like are no artist, and a song without an artist is in no list. A song belongs to its main artist and to the artist of its album: on many albums each song names the musicians, in changing order, and only the album names the artist. On a sampler or a soundtrack ("Various Artists", "Soundtrack") only the artist of the song counts. Of one tag the first 256 letters are read, of one field the first 32 names, of one artist the 32 genres most of its songs carry. "Rock Music" is "Rock". Tags that say nothing ("Other", "Unknown") are no genre.

**The year is not used.** Chilpa keeps the year of the release, not the year a song came out first, and on a reissue that is wrong by decades. It has no field for the original date (looked for in 0.1.6: tags, library and servers). Also a right year would be no reason: the roots of a song and its heirs can be fifty years apart.

## The points

| Rule | Points | Reason shown |
|---|---|---|
| An artist said to be similar to the seed's: 25 less for each place further down | 2000 to 1500 | Similar to The White Stripes (your music server) |
| An artist similar to a similar one; 400 less when its genres are known and are others | 900 to 250 | Similar to The Black Keys, who is similar to The White Stripes (your music server) |
| Genres: 1000 times how near the genres of the two songs are and how much they say, 0 to 1 | up to 1000 | Same genre (Punk): the seed or its artist has it too / Related genre (Ska) / Artist plays Punk / Similar artists play Punk too |
| Both artists are on a playlist of yours of at most 300 songs; short ones count more, and the songs on it twice as much as others of the artist | up to 500 | Both artists are on your playlist (its name) |
| The two artists are on one album of at most 30 artists (a compilation, a soundtrack); more albums and smaller ones count more | up to 500 | Artists share an album (its name) |
| Played in the seed's sessions: 120 for each time, up to 3 times | up to 360 | Played together 3 times (or: once) |
| Same artist (then not the rows on artists and not the composer) | 300 | Same artist |
| Same composer, unless it is one that a fiftieth of the library has, or both songs have an exact genre and these are not near | 200 | Same composer (name) |
| Same label | 100 | Same label (name) |

How near genres are, and what they say:
- A genre says all it can when a hundredth of the songs has it, less the more have it, and nothing from a fifth on. "Rock", "Pop", "Alternative", "World" and their like count as six times as many songs. A genre of fewer than 200 songs always counts in full. So "Rock Music" on a third of a library brings nobody in and is never shown as a reason.
- A song's genres are its own tags (0.4) and what the other songs of its artist carry (0.6). A genre that only one of ten records of an artist has says little about the others.
- Two artists can have one name. The records of a name are by one artist when they share a genre, when the one genre is a kind of the other ("Hard Rock" is "Rock"), or when most genres of the one are tied to the other by the rest of the library: at least two other artists, and a fifth of those who have the rarer genre, have both. "Rock" and "Metal" are tied like that in most libraries, "Rock" and "Rap" are not. Otherwise each part keeps its own genres, and a song of the one is not "Same artist" for the other. The limits still count the name. What it costs: an artist who plays two styles that nobody else in the library combines, and never tags both on one record, is taken for two; from the jazz record the funk record does not come in. A song without a genre on a record without one can be by either, and takes the genres of all.
- Genres that the same artists of this library have are related, at 0.4 of the weight.
- A song without a genre whose artist has none either takes the genres of the other songs on the albums of its album artist.
- When the seed and its artist have no genre that says anything, but similar artists are known, the genres that at least two of these play stand in for it, at 0.3 of the weight. Without them the guests of the artist can say it, see "A song without a genre" below. This is what finds the early blues records of a band and not its late ones, when the tags tell them apart.

A song needs at least 150 points from these. Then come small additions for songs that already fit: up to 150 for how often you played it, 150 for a song you liked, 100 for one you rated 4 or 5, up to 80 for an artist of whom you have many albums; 300 less for one you rated 1 or 2, 120 less for a live recording, a demo or a remix. At most two reasons are shown, the strongest first, then likes and ratings.

## Similar artists

Chilpa asks who sounds alike for its artist pages: first the music server that has the artist, then Last.fm through its own online service. This program keeps away from that service ([#319](https://github.com/chiltuipa/chiltuipa/issues/319)), so here only the music server is asked. Chilpa keeps the answers. Song Swarm reads what is kept, by a call that asks nobody (`artist_document`); most libraries have few answers kept at first. After `:swarm similar on` it has Chilpa ask (`artist_network`): the names of the song's artist and of up to five artists like it that you have go to your music server and MusicBrainz. The switch is off at first and is kept in this program's settings. Chilpa's own network switches stay above it. The page waits 8 seconds at most; what comes later is in the next list. What a desktop Chilpa kept while it asked Last.fm stands apart in its notes and is not read here yet ([#321](https://github.com/chiltuipa/chiltuipa/issues/321)): that needs Chilpa's notes crate as a direct dependency, and a read must never switch the network policy on, so it waits.

## The list

1. The seed comes first, with the reason "The song you started from" (it can be left out).
2. The others follow, most points first, but no artist twice in a row while another one is left. Equal points are ordered by a fixed mixing of the ids, not by the alphabet.
3. "Again": the caller passes another variation number. It moves every song by up to 150 points, so other songs that fit as well come in. The same number gives the same list.
3a. "Another list each time" (the draw, [#311](https://github.com/chiltuipa/chiltuipa/issues/311)): the program gives a seed for the dice and what the last swarms had. Of the songs that fit the seed, those with at least the points of the least of the best list make the pot, 100 to 150 of them, and no more than four songs of one artist and two of one album are in it. A song's weight is its points as a share of the best one's, to the fourth power, times a factor for the days since it was in a list: a song of an earlier swarm from the same song keeps 5 % of its weight on that day and all of it after 14 days; one from another song keeps 30 % and has all of it after 7 days. The songs are drawn by weight, without putting back, and then the rules of 4 and 5 are applied to the drawn order. When the pot gives too few under them, the songs it left out follow, best first, before a limit is lifted. One or two songs the listener never played are put in first (not when nothing at all was played yet) and say "Never played"; they may have up to 150 points less than the pot's floor, which is the points that playing gives. The first song is the one with the most points that is not by the seed's own artist; the others follow as they were drawn. When the pot is not larger than the list, the list is the same songs in another order. The same seed and the same input give the same list; the crate has no clock and no dice.
3b. Another source of nearness (a song's sound, for example): `Context::nearness` maps a song id to 1 to 1000; the nearest gives 600 points and is named "Sounds like it". Without it the points are as before.

4. Left out: spoken and silent tracks, those under 40 seconds, and intros, applause and announcements by their title; songs of nobody; songs played in the last 6 hours (changeable, 0 keeps all); songs the caller names to skip; the same song again, whatever the album or edition ("Song", "Song (2009 Remaster)", "Song - Live"); Christmas music, known by genre or title, unless the seed is Christmas music, and then nothing else; and more than 2 songs of one artist (main artist or album artist) or more than 1 of one album, the seed's own counted. Both limits can be changed or switched off.
5. When too few songs fit, one more song of each artist and album is allowed (can be switched off): 3 of an artist, 2 of an album. With `Options::widen` this comes only after the first three steps of 6 have no other artist left.
6. In `chilpa-chiltuipa-mix` with strict rules (`Options::default()`), the list ends when nothing more fits. When `Options::widen` is enabled (as in Song Swarm), a short list widens step by step: a shared genre (broad ones too), neighbouring genres, what you put together (a playlist, played together, artists alike, however little that says), then more by the same artist. Fit goes before length: no song comes for its decade alone or because the library has it, so the list can end short. The decade only puts songs of a genre in order, and is named beside it ("Same genre (Rock), from the 1990s"). In these steps a song's own exact genre counts before what else its artist plays, and a genre is a neighbour when its name shares a word or when at least two artists, and a fifth of those who play the rarer one, play both. The result says which step was reached and, for a short list, why (`Shortage`): the library has too few songs, the rest does not fit, songs that fit are over the limits of 4 and 5 (they stay out, and the sentence names the limit), or the starting song has no genre, not even through its artist, its album artist or similar artists. Then a genre tag helps, or `:swarm similar on`.

"Same genre (G)" says that G is a tag the seed or its artist carries; the song of the list has G on its own tags. When the seed carries G only through its artist's other songs (a seed tagged "Fusion" whose artist plays Jazz), the genre named is still the artist's, not the seed song's own.

## What was measured

### Do the songs fit? (25 December 2026)

The first version gave, for a raw blues rock song tagged "Rock Music" on a reissue, a list of soft rock from other reissues of the same year. So there is now a measure of that: `tests/fits.rs`, 25 seeds of many styles, each with artists that surely fit and artists that surely do not. The names come from ListenBrainz' similar artists (18 seeds) and from common knowledge of the style (the others); `tests/fit/seeds.txt` says which. The library is made up, about 25,000 songs with the faults of real tags: a third is "Rock" or "Rock Music", one song in seven has no genre, two artists in five have no exact genre at all, one exact genre in ten is wrong, every third record has the year of a reissue, artists come in three spellings, and there are live records, samplers, speeches and unknown artists. "Untrue" counts reasons that are false for the song, such as the year of a reissue. What is neither fit nor misfit is not judged.

| Seed | Before: songs | fit | misfit | untrue | Now, disk alone: songs | fit | misfit | untrue | Now, similar artists: songs | fit | misfit | untrue |
|---|---|---|---|---|---|---|---|---|---|---|---|---|
| The White Stripes | 25 | 3 | 22 | 24 | 2 | 2 | 0 | 0 | 25 | 22 | 0 | 0 |
| Howlin' Wolf | 25 | 25 | 0 | 17 | 25 | 25 | 0 | 0 | 25 | 25 | 0 | 0 |
| Led Zeppelin | 25 | 12 | 0 | 24 | 25 | 23 | 0 | 0 | 25 | 21 | 0 | 0 |
| Miles Davis | 25 | 25 | 0 | 11 | 25 | 25 | 0 | 0 | 25 | 25 | 0 | 0 |
| John Coltrane | 25 | 25 | 0 | 8 | 25 | 25 | 0 | 0 | 25 | 25 | 0 | 0 |
| Glenn Gould | 25 | 25 | 0 | 1 | 25 | 25 | 0 | 0 | 25 | 25 | 0 | 0 |
| Berliner Philharmoniker | 25 | 25 | 0 | 1 | 25 | 25 | 0 | 0 | 25 | 25 | 0 | 0 |
| Metallica | 25 | 25 | 0 | 15 | 25 | 25 | 0 | 0 | 25 | 25 | 0 | 0 |
| Black Sabbath | 25 | 16 | 0 | 24 | 25 | 15 | 0 | 0 | 25 | 25 | 0 | 0 |
| Napalm Death | 25 | 25 | 0 | 24 | 25 | 25 | 0 | 0 | 25 | 25 | 0 | 0 |
| Bob Marley & The Wailers | 25 | 25 | 0 | 8 | 25 | 25 | 0 | 0 | 25 | 25 | 0 | 0 |
| Fela Kuti | 25 | 10 | 0 | 15 | 25 | 13 | 0 | 0 | 25 | 13 | 0 | 0 |
| Kraftwerk | 25 | 14 | 0 | 24 | 25 | 13 | 1 | 0 | 25 | 22 | 1 | 0 |
| Aphex Twin | 25 | 13 | 0 | 19 | 25 | 21 | 0 | 0 | 25 | 23 | 0 | 0 |
| Daft Punk | 25 | 15 | 0 | 24 | 25 | 13 | 0 | 0 | 25 | 15 | 0 | 0 |
| Brian Eno | 25 | 16 | 0 | 17 | 25 | 22 | 0 | 0 | 25 | 24 | 0 | 0 |
| Public Enemy | 25 | 25 | 0 | 9 | 25 | 25 | 0 | 0 | 25 | 25 | 0 | 0 |
| Kendrick Lamar | 25 | 25 | 0 | 5 | 25 | 25 | 0 | 0 | 25 | 23 | 0 | 0 |
| Stevie Wonder | 25 | 25 | 0 | 6 | 25 | 25 | 0 | 0 | 25 | 25 | 0 | 0 |
| ABBA | 25 | 19 | 6 | 24 | 2 | 2 | 0 | 0 | 25 | 25 | 0 | 0 |
| Madonna | 25 | 25 | 0 | 15 | 25 | 25 | 0 | 0 | 25 | 25 | 0 | 0 |
| Johnny Cash | 25 | 25 | 0 | 7 | 25 | 25 | 0 | 0 | 25 | 19 | 0 | 0 |
| Nick Drake | 25 | 25 | 0 | 14 | 25 | 25 | 0 | 0 | 25 | 25 | 0 | 0 |
| Joy Division | 25 | 4 | 10 | 24 | 2 | 2 | 0 | 0 | 20 | 20 | 0 | 0 |
| The Clash | 25 | 9 | 0 | 24 | 25 | 25 | 0 | 0 | 25 | 25 | 0 | 0 |
| All | 625 | 481 | 38 | 384 | 556 | 501 | 1 | 0 | 620 | 577 | 1 | 0 |

What this does not show: the songs, tags and records are generated, so it says that the rules cope with such faults, not how good a list sounds. The third part uses ListenBrainz' answers in place of what Chilpa would have kept, and for 18 seeds the judge knows the same source: it proves names, order and the way to the second step, not that these artists fit. "Before" is the program of 0.3.0 on the same library.

### The first version

The tables from here on are of the first version, before the rules above changed; the year was still used.

The tables here are measurements made once, on a private library and with answers of ListenBrainz; they cannot be repeated from this repository. What can be repeated is `tests/quality.rs`, at the end of the first part.

On a copy of one real library: 93,263 songs of 3,767 artists, 197 genres, 79 % of the songs with a genre (39 % with "Rock"), 92 % with a year, no listening history. The weights were chosen with one half of the seeds; these numbers are from the other half. Lists of 24 songs under the same limits.

| Way to make the list | Own neighbours | Genre, hidden | Places filled |
|---|---|---|---|
| Chance | 0.03 | 0.14 | 24.0 |
| Same genre, shuffled | 0.08 | 0.13 | 18.2 |
| First version of this score (same genre, near year, fixed points) | 0.08 | 0.19 | 19.1 |
| **This score** | **0.14** | **0.45** | **24.0** |

- **Own neighbours**: for 88 songs of 11 well-known artists, the share of the list by the 30 artists that ListenBrainz calls nearest to the seed's artist, less the same share for the neighbours of the other artists. Without that second part the measure is worthless: a list of simply the most collected artists then scores best of all.
- **Genre, hidden**: for 111 songs of as many artists, all genre tags of the seed's artist are taken away; the share of the list that has one of the hidden genres.
- Reading lists found what the numbers do not show: one person under four spellings, and songs that only shared the year. The rules against both cost 0.01 of the first measure, less than it can tell apart with 11 artists.
- Likes, ratings and "played together" could not be measured without a history. Their points are careful guesses.
- The limits of 32 genres and names for a song, 32 genres for an artist and 256 characters for a text came after this measurement, and the numbers were not taken again.
- **Time**, 100,000 songs, release build: about 0.2 seconds to index the library, 3 milliseconds for each list.

**What the tests hold**: `tests/quality.rs` makes the same comparison on a made-up library with the same faults (chance 0.08, same genre 0.24, this score 0.71 of the places from the seed's scene; 0.98 of the songs by others that are listed) and fails below 0.68, 0.95 or twice "same genre". The first version filled 0.83 of the places, with more wrong songs among them: now a list ends early instead. `tests/scale.rs` has wide limits only, because tests run unoptimised on shared machines; it prints the times.

**By sound**: 493 songs of 15 genres, 60 seconds from the middle of each; timbre (mel bands), spectral contrast, chroma and rhythm, all from published papers. Nearest 10 songs by other artists.

| | Same genre | ListenBrainz neighbours |
|---|---|---|
| Chance | 0.11 | 0.13 |
| What `chilpa-analysis` gives (tempo, beat, level) | 0.15 | 0.16 |
| All sound features | 0.25 | 0.22 |
| Year only | 0.17 | 0.20 |
| Year and sound | 0.25 | 0.25 |
| Genre and year | (is the truth) | 0.37 |
| Genre, year and sound | (is the truth) | 0.33 to 0.36 |

So sound helps where a song has no genre, and adds nothing where it has one. In that library 5 % of the songs have no genre even through their artist. Reading and decoding took about 0.8 seconds a song from a network disk, the features 0.03. It is therefore a later step, for those songs only.

## Which songs of a large library are looked at

Song Swarm keeps no copy of the library and no index of its own ([#466](https://github.com/chiltuipa/chiltuipa/issues/466)). Each list asks Chilpa's database, through Chilpa's interface, for the songs that can fit, and forgets them after the draw. So a song can be in a list as soon as Chilpa has it, also while a music server is synced or a folder is scanned.

A library of up to 3,000 songs is read whole. Of a larger one come:

- the songs of everybody on the starting song and of the artist of its album (at most 1,500), and the other songs of these records (1,000);
- the songs of the artists said to be similar (1,500), and of those who are on a playlist of yours with the artist (1,000);
- what the composers of the song wrote (300 each), unless one wrote more than a fiftieth of the library;
- of up to eight genres of the song and its artist 1,200 songs together: the 50 most played ones of each, the others by chance, so another list looks at others. When there are fewer than 500, songs of genres that share a word with them come too;
- the same again for up to eight genres of the similar artists, when the song and its artist have no genre that says anything: none, only "Other" or "Unknown", or only broad ones such as "Rock";
- of up to three genres of the guests as much, when nothing else says what the song is;
- then the other songs of all artists found so far (at most 4,000), because what an artist plays is known only from all songs.

How much a genre says goes by the whole library, so the genres of these songs are counted there (`Census`, `Library::of_part`). Without that every genre would look common, because the songs were looked for by it. "The library has no more fitting music" is said of the whole library too. What this costs: in a genre with tens of thousands of songs one list sees a part of them, so a song you like but seldom play can be missing from it and be in the next.

The time and the memory for a list on 100,000 songs, beside those of the way before, are measured on every pull request (`swarm_scene` in `crates/chiltuipa/tests/memory_guard.rs`).

## A song without a genre

What is known is tried in this order: the genres of the other albums of its artist, then those that at least two similar artists play. When neither says anything, the guests do: everybody who is on a song or a record with the artist. A genre that at least two of them and at least half of them play, and that is no broad one such as "Pop", stands in for the missing one at 0.3 of the weight, and the guests who play it count as on one album with the artist. A guest who plays something else brings nothing in. When nothing is known the list has the songs of the artist and no others, and the line says that a genre tag would bring in more.

The Mood plugin of Chilpa makes playlists of what sounds alike. The one named "Like" and a song, which starts with that song, gives "Sounds like it" for a list from that song (up to 600 points). Chilpa makes it for the two songs you played most, and its interface has no call that says what sounds like any other song. The playlists by mood ("Calm", "Party") tie no two songs and are not used.

## A song of a streaming service

`R` on a song of a service, or while one plays, looks in the library only (a service is never asked): the same song by the same artist (what stands in brackets or after a dash is left out) is the seed. If the library has the artist but not the song, the list starts from a song of that artist and the line over the page says so. If it has neither, one sentence says that. The list itself is made of songs of the library. Not yet: similar artists that Chilpa or a music server know, and the service's own song at the head of the list (#325).

## What it does not do

It cannot tell a genre the tags do not name. A list follows the genres the tags name. Songs tagged only "Rock" or "Alternative" get other songs of these broad genres, or a short list: a blues song by a garage rock band does not lead to blues without similar artists, and with them only as far as the answer goes (no real answer was tested in the tests). It does not listen to the sound, and the crate reads no files and asks no server or database itself. Nothing is stored but the switch. It keeps no list of songs or artists that must never come, but asks one, if the caller has it (`Allow`).

What the crate can use and the page does not give it yet: when a song was last played (the interface of Chilpa does not pass it on, so songs of the last 6 hours are **not** left out), what was played in the same session, and the label. What sounds alike by Chilpa's analysis (`similar_to`) has a place in it too (`Context::sounds_like`): only Chilpa's infinite play can ask for it, its interface has no call that gives the songs. The playlists of the Mood plugin fill it for two songs, see "A song without a genre".

