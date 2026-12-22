//! What Specter asks of a game it knows. Without an adapter there is none of this, and everything has to be learnt from
//! the game's draws alone.

use crate::scene::{Lamp, Scene};

/// Optional world-space solar and lunar directions and signed lunar
/// elongation in radians (zero at new moon, pi at full moon).
#[derive(Clone, Copy, Debug)]
pub struct SkyClock {
    pub sun: [f32; 3],
    pub moon: [f32; 3],
    pub elongation: f32,
}

/// Where a game keeps what among its shaders' constants.
#[derive(Debug, Clone, Copy)]
pub struct Constants {
    /// The first of the four vertex shader constants that take a place in the world to the picture, one for each of
    /// the picture's x, y, z and w.
    pub picture: usize,
    /// The first of the three that take a place on a model to the world.
    pub model: usize,
    /// Parts of pixel shader constants that make the whole picture brighter or darker, by number and part. They follow
    /// the game's own exposure, so they say nothing of the things in it.
    pub levels: &'static [(usize, usize)],
    /// Four bytes that hold a normal have it the way Source packs one into the first two.
    pub folded_normals: bool,
    /// Exponent the engine applies to the authored environment coefficient.
    pub environment_gamma: f32,
}

/// What a game's draws are, where it can say so.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
pub enum Drawing {
    Usual,
    /// It is there to stay, as marks on a wall are: it is kept as it is, and shown until the next time there is any.
    Lasting,
    /// The player's own body, which the game shows in mirrors only.
    Own,
}

pub trait Game: Send + Sync {
    /// For the log.
    fn name(&self) -> &str;

    fn constants(&self) -> Constants;

    /// The place being played in now, by a name [`Game::scene`] understands.
    fn place(&self) -> Option<String>;

    /// A world named during loading, before the game starts drawing it.
    fn loading_place(&self) -> Option<String> { None }
    fn sky_clock(&self, _place: &str) -> Option<SkyClock> { None }

    /// From now on Specter draws the game's world, or no longer does. What is out of the eye's sight still throws shadows
    /// and is seen in mirrors, so a game that leaves such things out has to be brought to draw them meanwhile; and what
    /// is in [`Game::scene`] it need not draw at all. Not said when the device goes: the game may be gone by then.
    fn follow(&self, on: bool);

    /// The matrix the world was last looked at with, for a frame in which the game drew nothing of it. Each is given once.
    fn view(&self) -> Option<[[f32; 4]; 4]>;

    /// Optional per-draw optical declaration. Adapters own the transport.
    fn crystal(&self, _range: [f32; 2]) -> Option<crate::glass::Crystal> {
        None
    }

    /// A game adapter may reserve a viewport depth range for invisible world attachments.
    fn character_pass(&self, _range: [f32; 2]) -> bool {
        false
    }

    /// What the game is drawing now. Asked at each draw.
    fn drawing(&self) -> Drawing {
        Drawing::Usual
    }

    /// The game sets a render state. True if that is only what the adapter had to say to itself, which Direct3D is not to
    /// get.
    fn notes(&self, state: u32, value: u32) -> bool {
        let _ = (state, value);
        false
    }

    /// The lamps that come, go and move. One that stays from frame to frame keeps its place in the list; a place where
    /// there is none now has no strength. And how bright the lamps are now that follow each of the game's flickers, 1
    /// being their own strength.
    fn lamps(&self, lamps: &mut Vec<Lamp>, flickers: &mut Vec<f32>) {
        let _ = (lamps, flickers);
    }

    /// Everything about a place that stands still. Slow: for a thread of its own.
    fn scene(&self, place: &str) -> Result<Scene, Box<dyn std::error::Error + Send + Sync>>;
}
