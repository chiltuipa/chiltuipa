order: 351
risk: The plugins page lists something other than what the plugin centre lists, turns a plugin on without showing what it asks, removes one without a second yes, or lets a control character in a plugin's name reach the terminal
test: `chilpa-plugins` unit tests (review before enabling, review for another plugin ignored, no and Esc, removal asks twice, vanished plugin, short windows) and `crates/chiltuipa/tests/plugins.rs` against the real facade with two plugin folders on disk (listing, escape byte stripped, permissions shown, no leaves it off, removal)
where: CI (unit and integration tests)
state: exists; turning a plugin on after yes is not run in CI (a process plugin needs its runtime installed); installing from a catalog and the plugins' settings pages are later steps of #20
