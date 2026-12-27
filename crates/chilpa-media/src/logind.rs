//! Whether the user is still logged in, as logind (on the system bus) says it.
//!
//! A player in the background outlives its terminal; it must not outlive its user. With Fedora's default
//! (`KillUserProcesses=no`) the player itself keeps the login's session in the state "closing" and the runtime
//! folder in place, so nothing else tells it that the user has gone. Here it asks logind: the user's sessions are
//! listed, and when none is left whose state is not "closing" (sessions of the classes "manager" and
//! "background" do not count: they are the system's, not somebody sitting there), the user is gone, unless the
//! user's `Linger` is true, which is the user's own wish for the music to stay.
//!
//! Nothing here ever says "gone" by mistake: no system bus, no logind, a refused or failed call, a session that
//! vanished between the list and the question, all say "unknown", and the caller does nothing then. A locked,
//! switched-away or sleeping session is still a session that is not closing.

use mpris_server::zbus::{self, zvariant::OwnedValue};
use std::sync::mpsc;
use std::time::Duration;

const DEST: &str = "org.freedesktop.login1";
const MANAGER_PATH: &str = "/org/freedesktop/login1";
const MANAGER: &str = "org.freedesktop.login1.Manager";
const USER: &str = "org.freedesktop.login1.User";
const SESSION: &str = "org.freedesktop.login1.Session";

/// What logind says about the user.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Presence {
    /// At least one session is there that is not closing.
    Here,
    /// No session is left that counts, and the user does not linger.
    Gone,
    /// The user's `Linger` is true: the music stays.
    Lingers,
}

/// One session of the user, as far as the decision goes.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Session {
    pub class: String,
    pub state: String,
}

impl Session {
    /// Somebody can be there: not closing, and not one of the system's own.
    fn counts(&self) -> bool {
        self.state != "closing"
            && !self.class.starts_with("manager")
            && !self.class.starts_with("background")
    }
}

/// The rule, apart from the bus.
pub fn decide(linger: bool, sessions: &[Session]) -> Presence {
    if linger {
        Presence::Lingers
    } else if sessions.iter().any(Session::counts) {
        Presence::Here
    } else {
        Presence::Gone
    }
}

/// How a look ended without an answer about the sessions.
#[derive(Debug)]
enum Unsure {
    /// logind does not know the user at all (no session, no linger).
    NoUser,
    /// Anything else.
    Failed,
}

impl From<zbus::Error> for Unsure {
    fn from(_: zbus::Error) -> Unsure {
        Unsure::Failed
    }
}

/// The uid of this process, without a library for it.
pub fn my_uid() -> Option<u32> {
    use std::os::unix::fs::MetadataExt;
    std::fs::metadata("/proc/self").ok().map(|m| m.uid())
}

async fn property(
    bus: &zbus::Connection,
    path: &str,
    interface: &str,
    name: &str,
) -> Result<OwnedValue, Unsure> {
    let props: zbus::Proxy<'_> = zbus::proxy::Builder::new(bus)
        .destination(DEST)?
        .path(path.to_owned())?
        .interface("org.freedesktop.DBus.Properties")?
        .cache_properties(zbus::proxy::CacheProperties::No)
        .build()
        .await?;
    Ok(props.call("Get", &(interface, name)).await?)
}

async fn look(bus: &zbus::Connection, uid: u32) -> Result<Presence, Unsure> {
    let manager: zbus::Proxy<'_> = zbus::proxy::Builder::new(bus)
        .destination(DEST)?
        .path(MANAGER_PATH)?
        .interface(MANAGER)?
        .cache_properties(zbus::proxy::CacheProperties::No)
        .build()
        .await?;
    let user: zbus::zvariant::OwnedObjectPath = match manager.call("GetUser", &(uid,)).await {
        Ok(p) => p,
        Err(zbus::Error::MethodError(name, _, _)) if name.as_str().ends_with("NoSuchUser") => {
            return Err(Unsure::NoUser)
        }
        Err(e) => return Err(e.into()),
    };
    let linger: bool = property(bus, user.as_str(), USER, "Linger")
        .await?
        .try_into()
        .map_err(|_| Unsure::Failed)?;
    if linger {
        return Ok(Presence::Lingers);
    }
    let listed: Vec<(String, zbus::zvariant::OwnedObjectPath)> =
        property(bus, user.as_str(), USER, "Sessions")
            .await?
            .try_into()
            .map_err(|_| Unsure::Failed)?;
    let mut sessions = Vec::new();
    for (_, path) in listed {
        let class: String = property(bus, path.as_str(), SESSION, "Class")
            .await?
            .try_into()
            .map_err(|_| Unsure::Failed)?;
        let state: String = property(bus, path.as_str(), SESSION, "State")
            .await?
            .try_into()
            .map_err(|_| Unsure::Failed)?;
        sessions.push(Session { class, state });
    }
    Ok(decide(false, &sessions))
}

/// One look at logind for this user; `None` when it cannot be said. Blocks for a moment at the most.
pub fn presence(uid: u32) -> Option<Presence> {
    let (tx, rx) = mpsc::channel();
    let _ = std::thread::Builder::new()
        .name("login-look".into())
        .spawn(move || {
            let said = pollster::block_on(async {
                let bus = zbus::Connection::system().await.ok()?;
                look(&bus, uid).await.ok()
            });
            let _ = tx.send(said);
        });
    rx.recv_timeout(Duration::from_secs(2)).ok().flatten()
}

/// True when this user's music ends with the login: logind answers and the user does not linger.
pub fn ends_with_login() -> bool {
    my_uid()
        .and_then(presence)
        .is_some_and(|p| p != Presence::Lingers)
}

/// Looks every `every` (a thread of its own, the caller never waits) and calls `ended` once, when the user has
/// no session left that counts and does not linger. `wanted` is asked before every look; false ends the thread.
/// A look that failed is as if it had not been: the next one decides.
pub fn when_login_ends(
    uid: u32,
    every: Duration,
    wanted: impl Fn() -> bool + Send + 'static,
    ended: impl FnOnce() + Send + 'static,
) {
    let _ = std::thread::Builder::new()
        .name("login-watch".into())
        .spawn(move || {
            let mut bus: Option<zbus::Connection> = None;
            // logind forgets a user that has no session and does not linger: that is "gone" only for a user it knew.
            let mut known = false;
            loop {
                std::thread::sleep(every);
                if !wanted() {
                    return;
                }
                if bus.is_none() {
                    bus = pollster::block_on(zbus::Connection::system()).ok();
                }
                let Some(conn) = &bus else { continue };
                match pollster::block_on(look(conn, uid)) {
                    Ok(Presence::Gone) => return ended(),
                    Ok(_) => known = true,
                    Err(Unsure::NoUser) if known => return ended(),
                    Err(Unsure::NoUser) => {}
                    Err(Unsure::Failed) => bus = None,
                }
            }
        });
}

#[cfg(test)]
mod tests {
    use super::*;

    fn s(class: &str, state: &str) -> Session {
        Session {
            class: class.into(),
            state: state.into(),
        }
    }

    #[test]
    fn an_active_online_or_lingering_session_is_somebody_there() {
        for state in ["active", "online"] {
            assert_eq!(decide(false, &[s("user", state)]), Presence::Here);
        }
    }

    #[test]
    fn only_closing_or_system_sessions_are_nobody() {
        assert_eq!(decide(false, &[]), Presence::Gone);
        assert_eq!(decide(false, &[s("user", "closing")]), Presence::Gone);
        assert_eq!(
            decide(
                false,
                &[
                    s("manager", "active"),
                    s("background", "online"),
                    s("user", "closing")
                ]
            ),
            Presence::Gone
        );
        assert_eq!(
            decide(false, &[s("user", "closing"), s("user", "active")]),
            Presence::Here
        );
    }

    #[test]
    fn linger_stays_whatever_the_sessions_say() {
        assert_eq!(decide(true, &[]), Presence::Lingers);
        assert_eq!(decide(true, &[s("user", "closing")]), Presence::Lingers);
    }
}
