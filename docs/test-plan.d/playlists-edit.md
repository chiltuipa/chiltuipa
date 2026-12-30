order: 72
risk: A playlist edit moves or removes the wrong song, corrupts a sorted view, loses a local edit without undo, or sends a blind undo to a server playlist
test: `chilpa-chiltuipa-playlists::edit`: unit tests of move bounds, stamp-guarded undo, mismatch clearing, and depth cap; `tests/playlist_edit.rs`: move up/down with cursor tracking, remove and undo restoring original position, rename and undo, `:playlist rename`, `e` prefill, sorted-view refusal, external change clearing undo, and row menu entries
where: `cargo test --locked`
state: exists; server playlist edit responses are not in CI yet
