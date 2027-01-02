# `chilpa-chiltuipa-tui-settings`

Terminal crate. Draws the settings page, whose data is [`chilpa-chiltuipa-settings`](chilpa-chiltuipa-settings.md), and reads its keys. The connecting part is `crates/chiltuipa/src/app/settings.rs`; every write goes through `App::set` or the facade's `maintain`.
