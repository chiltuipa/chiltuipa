risk: A music server that is slow, syncing, or away leaves stale skip notices, hides unreachable notices, or burns through the queue
test: server_watch unit tests (name skipped server, sync progress line, other-source queue continues, wait and auto-resume on local listener); reach.rs stale-error suppression; Loading indicator in transport/reader
where: crates/chiltuipa/src/server_watch.rs, crates/chiltuipa/src/reach.rs
state: partial — waiting for upstream Chilpa buffering refill, resumable/pausable server sync, and player-core retry policy
