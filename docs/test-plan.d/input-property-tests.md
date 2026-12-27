order: 150
risk: Odd input from outside is handled: tag text, file names, key sequences, pasted text, terminal replies, cover pictures
test: Property tests (`crates/chiltuipa/tests/deep_pure.rs`, `deep_app.rs`, `deep_cli.rs`): any text, key, terminal answer, config file, cover picture and command line ends in a refusal or a drawing inside its room, never a panic; known faults are kept as ignored tests
where: `cargo test --locked -p chiltuipa --test deep_pure --test deep_app --test deep_cli`; every pull request (`deep.yml`), 5000 cases nightly (`nightly.yml`)
state: exists (no fuzzing or Miri yet)
