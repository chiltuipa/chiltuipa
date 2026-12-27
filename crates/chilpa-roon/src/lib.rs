//! Roon's extension protocol, as pure data.
//!
//! This crate knows what a message to or from a Roon core looks like and nothing else: no socket,
//! no clock, no terminal. The caller owns the WebSocket and hands each binary frame to
//! [`parse`], and sends what [`encode`] returns. That keeps every input to the crate testable
//! with plain bytes, and keeps it free of the frontend so Chilpa can take it as it is.
pub mod error;
pub mod message;
pub mod registry;
pub mod text;

pub use error::{Error, Result};
pub use message::{encode, parse, Body, Limits, Message, Verb};
pub use text::display_text;
