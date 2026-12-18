//! What every part of Specter shares.

pub mod air;
pub mod appearance;
pub mod carried;
pub mod clues;
pub mod display;
pub mod eye;
pub mod game;
pub mod glass;
pub mod gloss;
pub mod home;
pub mod known;
pub mod levels;
pub mod log;
pub mod metals;
pub mod optics;
pub mod scene;
pub mod sight;
pub mod solid;
pub mod spectral;
pub mod stars;
pub mod view;
#[cfg(windows)]
pub mod vtable;

pub const VERSION: &str = env!("CARGO_PKG_VERSION");
