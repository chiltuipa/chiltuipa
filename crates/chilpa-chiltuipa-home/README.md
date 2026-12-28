# chilpa-chiltuipa-home

The data of the home page: which sections it has, in which order and size, what to ask `chilpa-api` for each, and which page the program opens on. No terminal code, no I/O, no Chilpa crate; the only dependency is `serde_json` (Chilpa's lock has it). Named like Chilpa's core crates so that Chilpa could take it as it is; it is not Chilpa's and is not published (`publish = false`).

## What chilpa-api offers at the pin (67dfb08)

- `Chilpa::home_section(kind, limit, revision, arrived)` for `recentlyPlayed`, `recentlyPlayedEverywhere`, `recentlyAdded` (rows `HomeRows::Albums`) and `mostPlayed` (`HomeRows::Tracks`): cached rows at once, a refresh later on a reader of its own, so a key press is never held up. At most 128 rows come back whatever size is asked.
- `Chilpa::recently_listened_playlists(all_sources, limit)`: recent playlists as JSON text (not used yet).
- `Chilpa::preference`: where the choice (`ui.home.sections`) is kept.

There is no plugin-shelf call and no "Home" call that returns the page whole, so the sections, their order and their sizes are the part that lives in the frontend, and is here.

## What it does

- `parse`: the choice as Chilpa writes it (`[{"id","enabled","size","mode"}]`), tolerant of anything else.
- `order(&choices) -> Vec<Section>`: the six sections in the order chosen (what the choice names first, then the rest in the default order), once each, with size and on or off. Same rule as Chilpa's `SectionChoices.order`.
- `Section::request(default_rows) -> Request`: the call to make, with the limit (the size chosen, or the default).
- `Start` (home or albums): the page the program opens on, kept in chiltuipa's own settings file.

Everything here is called by the page (`crates/chiltuipa/src/app/screens/home.rs`), the config and the `:start` command. What the page does not need yet (writing the choice, moving a section, cards and views, rows as plain cards, recent playlists) is not in the crate; it comes with the slice that uses it.

## Where the choice comes from

The choice is Chilpa's: chiltuipa starts from the line `ui.home.sections` in Chilpa's settings file and shows what the desktop keeps, on every start. A line `ui.home.sections` that the user puts into chiltuipa's own settings file wins over it. Nothing is ever written into Chilpa's settings, and this program does not write the choice itself. Changes made in the desktop while chiltuipa runs show at the next start of chiltuipa.

## What it does not cover

- Plugin shelves: no call in `chilpa-api` gives them.
- The sidebar and its choice (`navigation.sidebar`): its own crate.
- Fetching, caching and the refresh: the terminal part, over `Chilpa::home_section`.
- Drawing, covers, keys, mouse and the text the user reads (titles are msgids; the terminal part translates them).

## How it is tested

`cargo test -p chilpa-chiltuipa-home`: tables for the order of sections, parse and bad input, the requests asked, and the first page.

## Rows

- The layout of shelves in cells and the choice of view are terminal arithmetic: they are in `crates/chiltuipa/src/shelf_layout.rs` and `views.rs`, not here.
- `rows.rs`: albums, tracks and playlists as plain cards, `playlists` reads the facade's JSON, `compose` keeps the enabled non-empty sections in order.
