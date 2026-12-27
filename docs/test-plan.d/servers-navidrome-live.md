order: 280
risk: Server browsing, torn compilations, playlists or restart handling breaks against a real Navidrome
test: `crates/chiltuipa/tests/navidrome_live.rs` against the pinned Navidrome container image with generated music (`ND_ENABLEINSIGHTSCOLLECTOR=false`): albums, songs, compilation order, queue order, server playlists on `:playlists`, search, stop notice and restart playback
where: CI (`navidrome-live.yml`: pull requests touching `crates/chiltuipa/src/**`, `crates/chilpa-copies/**` or the test, nightly and by hand); `CHILTUIPA_NAVIDROME=1 cargo test --locked -p chiltuipa --test navidrome_live -- --ignored`
state: partial: Navidrome only with synthetic WAV files; Jellyfin, Plex and FLAC are not covered
