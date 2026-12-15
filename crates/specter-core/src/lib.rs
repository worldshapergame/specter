//! What every part of Specter shares.

pub mod game;
pub mod home;
pub mod known;
pub mod log;
pub mod scene;
pub mod view;
#[cfg(windows)]
pub mod vtable;

pub const VERSION: &str = env!("CARGO_PKG_VERSION");
