//! Adds an OpenSubsonic server to the profile in the environment and waits for
//! its first sync, before the program starts. Used by the daily-things test (`tools/tests/daily/daily.sh`, part B), not by the program.
//!
//! `add_server ADDRESS USER PASSWORD LABEL`
use chilpa_api::Chilpa;
use std::time::{Duration, Instant};

fn main() {
    let mut args = std::env::args().skip(1);
    let (address, user, secret, label) = (args.next().expect("an address"), args.next().expect("a user"), args.next().expect("a password"), args.next().expect("a label"));
    let mut api = Chilpa::new();
    api.start_services();
    api.setup_server("subsonic");
    api.setup_address(&address);
    wait(&mut api, "signin");
    api.setup_sign_in(&user, &secret, false);
    wait(&mut api, "libraries");
    let all: Vec<String> = api.server_setup().choices.iter().map(|(id, _, _)| id.clone()).collect();
    api.setup_label(&label);
    assert!(api.setup_finish(&all), "{}", api.server_setup().error);
    let until = Instant::now() + Duration::from_secs(120);
    loop {
        api.poll();
        let rows = api.servers();
        if rows.iter().any(|r| r.tracks > 0 && !r.syncing) {
            for r in rows {
                println!("server {} {} reachable={} tracks={} albums={}", r.name, r.address, r.reachable, r.tracks, r.albums);
            }
            return;
        }
        assert!(Instant::now() < until, "the first sync did not finish: {rows:?} {}", api.server_setup().error);
        std::thread::sleep(Duration::from_millis(200));
    }
}

fn wait(api: &mut Chilpa, step: &str) {
    let until = Instant::now() + Duration::from_secs(60);
    while api.server_setup().step != step {
        api.poll();
        let error = api.server_setup().error.clone();
        assert!(error.is_empty(), "setup at {:?}: {error}", api.server_setup().step);
        assert!(Instant::now() < until, "setup stuck at {:?}", api.server_setup().step);
        std::thread::sleep(Duration::from_millis(100));
    }
}
