order: 56
risk: A live radio station without a picture shows a blank or broken cover area, overwrites a station's own artwork, leaves kitty picture cells behind when leaving or resizing, or leaks drawing characters to a screen reader
test: `crates/chiltuipa/src/ui/big_radio.rs` unit tests and `crates/chiltuipa/tests/big_radio.rs` (character sizes at 80x24, 129x29, 200x60 and none when too small; skipped for songs without covers and whenever an artwork path is set; kitty cached pixel picture per size and theme, character fallback under `NO_COLOR`/`:theme none`, whole kitty commands with no leftover placeholder cells on leave, resize or song switch; screen reader skips drawing and announces `Cover view`, station name and `Live`)
where: `cargo test --locked`
state: partial (only single `app.now.artwork` path exists; separate artist photo / station logo fields are not in `chilpa-radio` yet; `chiltuipa` compile/test blocked on host missing `libpipewire-0.3` dev headers)
