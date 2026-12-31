order: 52
risk: The sign of a source is blank, printed as text over the page, gone after a menu, a resize or `:theme`, alike for two sources, or read out by a screen reader
test: `tests/source_icon.rs`, unit tests in `source_sign.rs` and `ui/signs.rs` (contrast on every background); what is spoken: the scenario "Sources in a search" of the screen reader bench (`BENCH_SOURCES=1`)
where: `cargo test --locked`; the bench by hand before a release
state: exists
