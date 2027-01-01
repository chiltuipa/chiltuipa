order: 360
risk: The media controls stop answering when several programs of the desktop ask at once (panel, lock screen, headset), until chiltuipa is started again
test: `crates/chilpa-chiltuipa-media/tests/busy.rs`: eight callers on a private bus read, introspect and press "next" at the same time while the song, the status and the volume change; every call is answered within its time limit and no press is lost (needs `dbus-daemon`)
where: `ci.yml` test job
state: exists
