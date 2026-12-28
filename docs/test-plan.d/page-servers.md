order: 361
risk: The servers page shows a password, keeps one, adds a server by the wrong steps, or removes a server without saying what goes
test: `chilpa-chiltuipa-serverlist` unit tests (fixed-size wiped password, no password in any request or Debug text, redacted addresses, bidi and zero-width characters stripped, the steps and their refusals, the removal question), `chilpa-chiltuipa-tui-serverlist` drawing tests (cursor, scroll, wrap, dots, 20x8), `crates/chiltuipa/tests/servers.rs` against the real facade (page opens, address step, failed address, close ends the setup), and `navidrome_live.rs` / `jellyfin_live.rs` against real Navidrome and Jellyfin containers
where: CI (unit and integration tests; live containers in `navidrome-live.yml`)
state: exists for the page and live Navidrome and Jellyfin setup and sync. Planned: Plex and DLNA, offline copies of albums
