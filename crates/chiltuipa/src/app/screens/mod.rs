//! One module for each page that is more than a list: a record and a search.

mod album;
mod home;
mod search;

pub(super) use home::{anchor_at, Home};
