order: 360
risk: The lock screen or the media widget names Chilpa, or a media command does the wrong thing
test: `tests/media.rs` (names, command mapping, covers as percent-encoded local paths only, text with no control characters, the wiring against a recorder, and that `main` does not call `start_services` outside the upgrade run) and the private-bus test of `chilpa-chiltuipa-media` (needs `dbus-daemon`; installed by `.github/scripts/install-deps.sh`)
where: `ci.yml` test job
state: exists; the real lock screen is not tested
