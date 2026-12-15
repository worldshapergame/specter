//! Specter's renderer. It works on a Vulkan device someone else made: the game's, or a test's own.

mod cells;
mod clean;
mod clock;
mod geometry;
mod glow;
mod gpu;
mod kept;
mod kernel;
mod light;
mod moving;
mod options;
mod renderer;
mod store;
mod textures;

pub use gpu::{Device, Gpu, QueueLock};
pub use kept::Kept;
pub use moving::{Captured, Drawn, FOLDED, Shape};
pub use options::{Light, Options};
pub use renderer::{Game, Renderer, Shot, Target, View};
pub use specter_vendor::reconstruction::Model;
pub use store::{Finish, Shown, Still, Store};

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
