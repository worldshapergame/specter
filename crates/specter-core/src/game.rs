//! What Specter asks of a game it knows. Without an adapter there is none of this, and everything has to be learnt from
//! the game's draws alone.

use crate::scene::Scene;

pub trait Game: Send + Sync {
    /// For the log.
    fn name(&self) -> &str;

    /// The first of the four vertex shader constants that take a place in the world to the picture, one for each of
    /// the picture's x, y, z and w.
    fn world_to_picture(&self) -> usize;

    /// The place being played in now, by a name [`Game::scene`] understands.
    fn place(&self) -> Option<String>;

    /// Everything about a place that stands still. Slow: for a thread of its own.
    fn scene(&self, place: &str) -> Result<Scene, Box<dyn std::error::Error + Send + Sync>>;
}
