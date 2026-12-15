//! What every part of Specter shares.

pub mod game;
pub mod home;
pub mod log;
pub mod scene;
pub mod view;

pub const VERSION: &str = env!("CARGO_PKG_VERSION");
