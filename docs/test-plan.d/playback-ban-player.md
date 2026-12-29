order: 54
risk: A song of a banned artist stays in the queue of the background player, or sounds there, because the ban only looked at the window's own queue: after a start from a window, when the ban is made while songs wait in the player, or when the window leaves a moment after the ban
test: `tests/ban_player.rs`: a real player and a window that is its client: a start leaves the banned songs out of the player's queue (and says so); a ban made while the player holds them takes them out and what sounds gives way; a ban made just before the window leaves is taken in as it leaves; the window's own facade queues nothing; `crates/chilpa-chiltuipa-ban/tests/names.rs` the lookup by first letters finds what comparing with every name found
where: `cargo test --locked`
state: exists; with no window open nothing looks at the player's queue (see known limits)
