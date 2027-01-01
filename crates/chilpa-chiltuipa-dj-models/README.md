# chilpa-chiltuipa-dj-models

Finds and checks the packaged DJ model files so that DJ mode works right after installation without downloading anything.

## Search order

1. A folder the listener names (passed explicitly, or `CHILTUIPA_MODELS_DIR`).
2. The data folder of the package:
   - Linux and other Unix systems: `<program>/../share/chiltuipa/models` (covers Flatpak `/app/share/chiltuipa/models` and AppImage `$APPDIR/usr/share/chiltuipa/models`), then `/usr/share/chiltuipa/models`.
   - macOS: `<program>/../share/chiltuipa/models` (covers Homebrew and the `.pkg` installer under `/usr/local`).
   - Windows: `%ProgramData%\chiltuipa\models` when `ProgramData` is set.
3. Beside the program: on Linux `<program>/share/chiltuipa/models` (the unpacked plain archive), then `<program>/models`.

`<program>` is the folder of the program file.

If a model is missing, `Model::missing_message` gives one plain sentence naming the `chiltuipa-dj-models` package and saying how the DJ continues without that model.

This crate opens only the model file it is asked for, verifies its byte size and SHA-256 (bounded read), makes no network request, and carries no weights.
