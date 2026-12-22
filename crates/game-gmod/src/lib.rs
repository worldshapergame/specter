//! What Specter knows about Garry's Mod and the Source engine's files. Written from the formats' public descriptions
//! (the Valve Developer Community wiki) and checked against the game's own files. The rest of Specter sees none of it.

#[cfg(windows)]
pub mod audio;
pub mod bsp;
pub mod bytes;
mod cubemaps;
pub mod files;
pub mod keyvalues;
#[cfg(windows)]
mod lights;
#[cfg(windows)]
pub mod live;
pub mod mdl;
#[cfg(windows)]
mod notes;
pub mod vmt;
pub mod vpk;
pub mod vtf;
pub mod world;
mod zip;

pub use bytes::{Error, Result};

#[cfg(windows)]
mod crystals;
