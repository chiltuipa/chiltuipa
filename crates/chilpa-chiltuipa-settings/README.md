# chilpa-chiltuipa-settings

The settings page as data. `read(&mut Chilpa)` turns Chilpa's own schema (`settings_schema` and `settings_rows`) into `Entry` rows: group, title, explanation, value, how it is changed, and whether it touches playback or needs a restart. `Model` is the page's state machine: a key (`Input`) in, a `Request` out (search, set a value, run a button, close). A change that touches playback, needs a restart, or runs a button comes back only after the person answered `y` to a question that names it.

Nothing is written here; the program carries out a `Request` through the facade, which alone writes Chilpa's settings. No terminal code and no I/O beyond reading the facade. Named like Chilpa's core crates so that Chilpa could take it as it is; it is not Chilpa's and is not published (`publish = false`). The terminal part is `chilpa-chiltuipa-tui-settings`.
