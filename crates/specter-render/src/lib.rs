//! Specter's renderer. It works on a Vulkan device someone else made: the game's, or a test's own.

mod caustics;
mod cells;
mod clean;
mod clock;
mod closed;
mod dat;
mod geometry;
mod glow;
mod gpu;
mod grain;
mod kept;
pub mod kernel;
mod learned;
mod light;
mod matter;
mod moving;
mod options;
mod reload;
mod renderer;
pub mod screen;
#[cfg(windows)]
mod shared;
mod shelf;
mod sight;
mod sky_sun;
mod skylight;
mod spare;
mod store;
mod textures;
mod through;

pub use gpu::{Device, Gpu, QueueLock};
pub use kept::Kept;
pub use learned::{Answers, Net};
pub use moving::{BASES, Captured, Drawn, FOLDED, Shape, TEXTURES};
pub use options::{Light, Options, Volume};
pub use renderer::{Game, Keep, Keeper, Renderer, Shot, Target, View};
pub use specter_core::eye::Viewer;
pub use specter_vendor::reconstruction::Model;
pub use store::{Finish, Shown, Still, Store, Told};
pub use through::{Behind, Fog, Ramp, Through};

/// Why something on the graphics card could not be done.
#[derive(Debug)]
pub struct Error(pub String);

impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}
impl std::error::Error for Error {}
impl From<ash::vk::Result> for Error {
    fn from(result: ash::vk::Result) -> Self {
        Error(format!("Vulkan: {result}"))
    }
}
impl From<gpu_allocator::AllocationError> for Error {
    fn from(error: gpu_allocator::AllocationError) -> Self {
        Error(format!("graphics memory: {error}"))
    }
}

pub type Result<T> = std::result::Result<T, Error>;
