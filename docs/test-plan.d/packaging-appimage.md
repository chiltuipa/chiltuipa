order: 302
risk: The AppImage does not start, finds no sound library, uses an SQLite or PipeWire that is too old, or leaves files behind
test: Start in tmux, add music, play to a file (the first 2 seconds equal the source file), remove, with the AppImage on fresh containers of 13 systems; once through FUSE and once with `--appimage-extract-and-run`; the message when a sound library is missing
where: `packaging/proof/prove.sh appimage IMAGE`, run by hand before a release
state: partial: exists as a script, not a CI gate; the sound is a file, not a device; the plugin sandbox is tested where the container allows bubblewrap
