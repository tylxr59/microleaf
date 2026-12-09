//! microleaf: a local-only Nanoleaf controller.
//!
//! Everything except [`gui`] is plain Rust with no GTK dependency, so the CLI
//! builds with `--no-default-features`.

pub mod api;
pub mod cli;
pub mod colors;
pub mod discovery;
pub mod geometry;
pub mod plugins;
pub mod store;

#[cfg(feature = "gui")]
pub mod gui;
