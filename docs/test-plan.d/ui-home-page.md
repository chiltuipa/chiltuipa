order: 61
risk: The home page shows the wrong sections, order or size, loses a choice made in desktop Chilpa, or moves the cursor when a fresh answer arrives
test: `chilpa-home`: tables for parse, order, requests and the first page; `app/screens/home.rs` unit tests; `tests/home.rs` checks the exact rows, draws the page in 80x24, opens and plays from it, chooses the first page with `:start`, and says so when all sections are off; `tests/home_empty.rs` the four ways on an empty library, each key and one click, coming back, the screen reader text, `--help`, a scan of an empty folder that leaves the four ways, a folder and a local Subsonic server and a plugin fixture from an empty profile played to a file; radio calls `:radio` behind a check until that command is in the build; macOS and Windows first-sound runs are still planned
where: `cargo test --locked`
state: partial: radio playback and the same first-sound test on macOS and Windows wait for `:radio` (#340) and those runners
