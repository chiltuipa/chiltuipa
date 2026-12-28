order: 361
risk: The servers page shows a password, keeps one, adds a server by the wrong steps, or removes a server without saying what goes
test: `chilpa-chiltuipa-serverlist` unit tests (fixed-size wiped password, no password in any request or Debug text, redacted addresses, bidi and zero-width characters stripped, the steps and their refusals, the removal question), `chilpa-chiltuipa-tui-serverlist` drawing tests (cursor, scroll, wrap, dots, 20x8) and `crates/chiltuipa/tests/servers.rs` against the real facade (page opens, address step, failed address, close ends the setup), and a run against the public Navidrome image in the pull request
where: CI (unit and integration tests)
state: exists for the page and the steps up to the address; the sign-in, libraries and sync steps are proved in the running program against a Navidrome with generated songs, not yet in CI. Planned: Jellyfin, Plex and DLNA, offline copies of albums
