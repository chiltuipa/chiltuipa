order: 362
risk: A build without Chilpa's key sends a request to api.chilpa.app or lyrics.chilpa.app (refused with 403, and counted against the daily limit meant for others), or the switches are turned off by writing them into the settings file that a Chilpa beside it reads, or the settings page shows a switch as on that is off
test: `crates/chiltuipa/tests/own_services.rs`: a proxy that records every CONNECT; the window with a song without lyrics, the lyrics page, the information page, Last.fm connect and an artist page; a player process; a one-shot `--play`; the settings page rows and the settings folder unchanged. Red on 0.4.0 (the window asked lyrics.chilpa.app and api.chilpa.app). `.cargo/config.toml` sends every HTTPS request of a test to a proxy that is not there
where: `cargo test --locked -p chiltuipa --test own_services`
state: exists
