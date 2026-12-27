//! Whether the desktop says that a screen reader is running.
//!
//! It is here because this crate is the one with the session bus. Two things are asked: whether Orca (49 or
//! later) has its name on the bus, and the older `ScreenReaderEnabled` of `org.a11y.Status`, which newer
//! versions of at-spi2-core no longer have. The question runs on a thread of its own: the caller never
//! waits, nothing is started on the bus for it, and without a bus nothing happens.

use mpris_server::zbus::{self, proxy::MethodFlags, zvariant::OwnedValue};
use std::time::Duration;

/// How soon it is asked again: a screen reader may be started after the program.
const AGAIN: Duration = Duration::from_secs(10);
/// The name Orca takes on the session bus.
const ORCA: &str = "org.gnome.Orca1.Service";

/// Calls `found` once, when a screen reader is reported, now or later. `wanted` is asked before every
/// question; false ends the thread.
pub fn when_screen_reader(
    wanted: impl Fn() -> bool + Send + 'static,
    found: impl FnOnce() + Send + 'static,
) {
    let _ = std::thread::Builder::new()
        .name("screen-reader".into())
        .spawn(move || {
            // No session bus (a text console, ssh): nobody will ever report one.
            let Ok(bus) = pollster::block_on(zbus::Connection::session()) else {
                return;
            };
            while wanted() {
                if pollster::block_on(ask(&bus)).unwrap_or(false) {
                    return found();
                }
                std::thread::sleep(AGAIN);
            }
        });
}

async fn ask(bus: &zbus::Connection) -> zbus::Result<bool> {
    let names = zbus::fdo::DBusProxy::new(bus).await?;
    if names.name_has_owner(ORCA.try_into()?).await? {
        return Ok(true);
    }
    let status: zbus::Proxy<'_> = zbus::proxy::Builder::new(bus)
        .destination("org.a11y.Bus")?
        .path("/org/a11y/bus")?
        .interface("org.freedesktop.DBus.Properties")?
        .cache_properties(zbus::proxy::CacheProperties::No)
        .build()
        .await?;
    let answer: Option<OwnedValue> = status
        .call_with_flags(
            "Get",
            MethodFlags::NoAutoStart.into(),
            &("org.a11y.Status", "ScreenReaderEnabled"),
        )
        .await?;
    Ok(answer
        .and_then(|value| bool::try_from(value).ok())
        .unwrap_or(false))
}
