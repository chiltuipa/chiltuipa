order: 361
risk: The settings page changes something it should have asked about, or shows a setting wrongly
test: `chilpa-chiltuipa-settings` unit tests (every kind of row, Left on a toggle does nothing, `y` and any other key, search and an empty result, "Changed" and "Not saved" after a change, a key or token never drawn, cursor always on a row) and `crates/chiltuipa/tests/settings.rs` against the real facade (schema listed, a plain toggle changes and Left leaves it, a playback setting and a button ask first, "No setting matches." on the screen, every row changed there, opening its page or saying why not, the page opened with the cursor on the same server or plugin, Esc back to the same search and row, a typed token never on the screen, a sign-in address that no browser took shown whole at 80 and 40 columns, with a screen reader too)
where: CI (unit and integration tests)
state: exists
