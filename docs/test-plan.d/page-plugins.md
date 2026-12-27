order: 351
risk: The plugins page lists something other than what the plugin centre lists, turns a plugin on or installs an expanded update without showing full permissions, leaks typed secrets to the screen or screen reader, launches a local browser over SSH, or fails to show missing host package notices before install
test: `chilpa-plugins` unit tests (permissions, secrets wiped with `zeroize`, catalog search, third-party and update permission prompts, system warnings), `chilpa-tui-plugins` tests (secret masking, unwrapped SSH URLs, typing mode keys), and `crates/chiltuipa/tests/plugins.rs` + `crates/chiltuipa/tests/plugins_center.rs` against Chilpa's facade (official/mock HTTP catalog, SHA-256 verification, ZIP install, repositories, updates, mock test-server settings form, browser and SSH sign-in, screen-reader speech)
where: CI (unit and integration tests)
state: exists
