//! The player process of the terminal frontend ([#38](https://github.com/chiltuipa/chiltuipa/issues/38)):
//! one process owns sound and queue, and windows are clients on a Unix socket.
//!
//! This crate is the host and nothing else: it accepts windows, speaks the protocol of
//! `chilpa-chiltuipa-remote`, keeps the state model, and asks an [`Engine`] to do what the windows ask.
//! The engine is a trait because Chilpa's facade (`chilpa-api`) is put behind it by the
//! frontend crate (`chiltuipa`), not here: this crate does not depend on `chilpa-api`, and a fake
//! engine over real sockets is how it is tested. The engine is made on the loop thread by a factory
//! given to [`Host::start`], so it need not be `Send`. No terminal drawing, no user text.
//!
//! - [`host`]: the command loop, [`Host::start`] and the limits.
//! - [`clients`]: the list of windows, one reader thread each, the rate limit.
//! - [`idle`]: the quiet period, a pure timer.
//! - [`engine`]: the trait.

// The sockets are Unix sockets: where there are none (Windows) the engine trait is all there is.
#[cfg(unix)]
pub mod clients;
pub mod engine;
#[cfg(unix)]
pub mod host;
pub mod idle;

pub use engine::{Engine, EngineError, EnqueueAt, IntoEngine, PlayerCmd, QueueCmd};
#[cfg(unix)]
pub use host::{AcceptSource, Config, EndReason, Host, HostEnd, HostError, HostHandle};
