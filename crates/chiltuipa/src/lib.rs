//! A music player for your terminal, on `chilpa-api` alone (ADR-001).
//!
//! The facade decides what plays, what each key means and what the output
//! did to the samples; this crate draws it in cells and turns the
//! terminal's keys into the ones the facade reads.

pub mod adding;
pub mod app;
pub mod art;
pub mod boss;
pub mod calm;
pub mod cells;
pub mod cli;
pub mod config;
pub mod copies;
pub mod dj;
pub mod editions;
pub mod intro;
pub mod intro_matrix;
pub mod keys;
pub mod lang;
pub mod library_user;
pub mod log;
pub mod media;
pub mod missing_artist;
pub mod overlay;
pub mod page_icons;
pub mod platform;
pub mod radio;
pub mod station;
pub mod station_cast;
pub mod reach;
pub mod reader;
pub mod scale;
pub mod server_watch;
pub mod services;
pub mod shell;
pub mod shield;
pub mod source_icon;
pub mod source_sign;
pub mod shelf_layout;
pub mod startup_wait;
pub mod term;
pub mod torn;
pub mod typed;
pub mod views;
pub mod player;
pub mod ui;
pub mod untitled;
pub mod whole;
