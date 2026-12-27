order: 71
risk: The volume is lost at a restart, or a start is at full volume without the user's choice (#208)
test: `tests/volume_restart.rs`: starts on the same folders with a kept, a missing and a damaged value
where: `cargo test --locked`
state: exists
