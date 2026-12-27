order: 324
risk: `chiltuipa player` as a real process: two players on one profile, a stop that loses the queue or takes longer than 5 s, a hangup that ends it, a crash that loses the queue or leaves the socket as an obstacle, the lock freed before the facade has written the queue, a library that is too old or unreadable being touched
test: `crates/chiltuipa/tests/player_process.rs` with real processes (own XDG folders, file output, no session bus): eight starts at once give one player and seven exits with code 3; SIGTERM ends within 5 s with code 0 and a new player has the queue and place; after kill -9 a new player starts and has the queue; SIGHUP does nothing; the quiet period ends an idle player and not one that plays; the profile lock is held after the socket is gone and freed after the facade is dropped; a library too old or unreadable ends with code 1 and its bytes are unchanged
where: CI (`cargo test -p chiltuipa --test player_process --locked`)
state: exists
