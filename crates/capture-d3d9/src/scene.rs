//! Where a game draws its world into a picture of its own and makes the one it shows from that later, as games with
//! light of their own over the world do: that picture is a second back buffer for what is taken of the world. Of the
//! pictures the size of what is shown that many draws with a perspective went into, and whose frame comes to the back
//! buffer by copies and by draws that read them or what was made from them, it is the last: the one none of the others
//! is made from. A mirror's or the water's picture is made into the world's, so it is not that one; and where the last
//! is the back buffer itself, there is no picture of its own. Nothing of its size, kind or name decides it, and a second
//! picture drawn at the same time (how far away things are) is not looked at.

use specter_core::say;
use std::collections::{HashMap, HashSet};

/// For so many frames a picture stays chosen that was not found again, so the picture does not flicker between Specter's
/// and the game's.
const KEEP: u32 = 8;
/// So many draws with a perspective go into a picture before it may be the world's.
const AGREE: u32 = 3;
/// And at least this share of those of the picture the most went into: a few things drawn over the picture shown at
/// last, as a compass among the panels, are not a world.
const SHARE: u32 = 4;

#[derive(Default)]
pub struct Scene {
    /// This frame: what was made from what, by the whole textures or surfaces.
    made: HashSet<(usize, usize)>,
    /// This frame: the whole each surface drawn to is part of.
    wholes: HashMap<usize, usize>,
    /// This frame: how many draws with a perspective went into each surface the size of what is shown.
    seen: HashMap<usize, u32>,
    /// The surface the world is drawn into and its whole, and for how many frames more it is kept without being found.
    chosen: Option<(usize, usize, u32)>,
}

impl Scene {
    /// The game draws to `surface`, part of `whole`.
    pub fn target(&mut self, surface: usize, whole: usize) {
        if surface != 0 {
            self.wholes.insert(surface, whole);
        }
    }

    /// Something with a perspective is drawn into `surface`, of the size of what is shown; it may only add light to
    /// what is there. That makes no world of a picture: games draw their glow apart so, into a picture of its own or
    /// into the one shown before they make it anew from the world's, and their bloom takes it from there.
    pub fn seen(&mut self, surface: usize, adds: bool) {
        if surface != 0 && !adds {
            *self.seen.entry(surface).or_default() += 1;
        }
    }

    /// Something in `to` is made from `from`.
    pub fn made(&mut self, from: usize, to: usize) {
        if from != 0 && to != 0 && from != to {
            self.made.insert((from, to));
        }
    }

    /// Whether `surface` is the picture the world is drawn into.
    pub fn is(&self, surface: usize) -> bool {
        self.chosen.is_some_and(|(chosen, ..)| chosen == surface && surface != 0)
    }

    /// The whole of it, which what is made from it is a copy of.
    pub fn whole(&self) -> Option<usize> {
        self.chosen.map(|(_, whole, _)| whole)
    }

    /// The frame is shown in `back`.
    pub fn next(&mut self, back: usize) {
        let most = self.seen.values().copied().max().unwrap_or(0);
        let many =
            self.seen.iter().filter(|(_, draws)| **draws >= AGREE && **draws * SHARE >= most);
        let wholes = many
            .filter_map(|(surface, draws)| Some((*surface, *self.wholes.get(surface)?, *draws)));
        let shown: Vec<_> =
            wholes.filter(|(_, whole, _)| *whole == back || self.leads(*whole, back)).collect();
        let last = shown.iter().filter(|(_, whole, _)| {
            !shown.iter().any(|(_, other, _)| other != whole && self.leads(*whole, *other))
        });
        let last = last.max_by_key(|(.., draws)| *draws);
        let found = last
            .filter(|(surface, ..)| *surface != back)
            .map(|(surface, whole, _)| (*surface, *whole));
        let before = self.chosen.map(|(surface, ..)| surface);
        self.chosen = match (found, self.chosen) {
            (Some((surface, whole)), _) => Some((surface, whole, KEEP)),
            (None, Some((surface, whole, left))) if left > 1 => Some((surface, whole, left - 1)),
            (None, _) => None,
        };
        let now = self.chosen.map(|(surface, ..)| surface);
        if now != before {
            match now {
                Some(_) => say!(
                    "the world is drawn into a picture of its own, which the one shown is made from"
                ),
                None => say!("no picture of the world of its own any more"),
            }
        }
        self.made.clear();
        self.wholes.clear();
        self.seen.clear();
    }

    /// Whether what was made from `from`, and what was made from that, comes to `to`.
    fn leads(&self, from: usize, to: usize) -> bool {
        let mut reached = HashSet::from([from]);
        let mut next = vec![from];
        while let Some(at) = next.pop() {
            for (_, made) in self.made.iter().filter(|(from, _)| *from == at) {
                if *made == to {
                    return true;
                }
                if reached.insert(*made) {
                    next.push(*made);
                }
            }
        }
        false
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const BACK: usize = 1;
    const WORLD: usize = 10;
    const WORLD_WHOLE: usize = 11;
    const DEPTH: usize = 20;
    const COPY: usize = 30;
    const MIRROR: usize = 40;

    fn seen(scene: &mut Scene, surface: usize, draws: u32) {
        (0..draws).for_each(|_| scene.seen(surface, false));
    }

    /// A frame like that of games with light of their own: the world goes into a picture of its own, the back buffer is
    /// made from it, copied, made something of and drawn back.
    fn frame(scene: &mut Scene, draws: u32) {
        scene.target(WORLD, WORLD_WHOLE);
        seen(scene, WORLD, draws);
        scene.target(DEPTH, DEPTH);
        scene.made(DEPTH, WORLD_WHOLE);
        scene.target(BACK, BACK);
        scene.made(WORLD_WHOLE, BACK);
        scene.made(BACK, COPY);
        scene.made(COPY, BACK);
        scene.next(BACK);
    }

    #[test]
    fn the_picture_the_world_is_drawn_into() {
        let mut scene = Scene::default();
        frame(&mut scene, AGREE);
        assert!(scene.is(WORLD) && scene.whole() == Some(WORLD_WHOLE));
        // Lost for a few frames, it is kept; then let go
        for _ in 1..KEEP {
            frame(&mut scene, AGREE - 1);
            assert!(scene.is(WORLD));
        }
        frame(&mut scene, 0);
        assert!(!scene.is(WORLD));
    }

    #[test]
    fn not_what_leads_nowhere_nor_the_back_buffer() {
        let mut scene = Scene::default();
        // Drawn into, but nothing shown is made from it, as a light's picture of its shadows
        scene.target(COPY + 1, COPY + 1);
        seen(&mut scene, COPY + 1, 10);
        scene.made(WORLD_WHOLE, BACK);
        scene.next(BACK);
        assert!(scene.whole().is_none());
        // Where the world goes into the back buffer itself, nothing else is needed
        scene.target(BACK, BACK);
        seen(&mut scene, BACK, 10);
        scene.next(BACK);
        assert!(scene.whole().is_none());
        // Nor what was not drawn to this frame
        scene.made(WORLD_WHOLE, BACK);
        seen(&mut scene, WORLD, 10);
        scene.next(BACK);
        assert!(scene.whole().is_none());
    }

    #[test]
    fn not_a_mirror_in_the_world() {
        let mut scene = Scene::default();
        // More is drawn into the mirror than into the world it is part of, and a few things over all that at last
        let mirror = |scene: &mut Scene, over: u32| {
            scene.target(MIRROR, MIRROR);
            seen(scene, MIRROR, 20);
            scene.made(MIRROR, WORLD_WHOLE);
            seen(scene, BACK, over);
        };
        mirror(&mut scene, AGREE);
        frame(&mut scene, 10);
        assert!(scene.is(WORLD));
        // Where the world goes into the back buffer itself, the mirror is no picture of it
        let mut scene = Scene::default();
        mirror(&mut scene, 10);
        scene.target(BACK, BACK);
        scene.made(MIRROR, BACK);
        scene.next(BACK);
        assert!(scene.whole().is_none());
    }

    #[test]
    fn not_where_only_glow_goes() {
        let mut scene = Scene::default();
        // Glow drawn into the back buffer, more than a quarter of the world, kept by a copy; the back buffer is then made
        // anew from the world's picture and that copy
        scene.target(WORLD, WORLD_WHOLE);
        seen(&mut scene, WORLD, 10);
        scene.target(BACK, BACK);
        (0..8).for_each(|_| scene.seen(BACK, true));
        scene.made(BACK, COPY);
        scene.made(WORLD_WHOLE, BACK);
        scene.made(COPY, BACK);
        scene.next(BACK);
        assert!(scene.is(WORLD));
        // Were they no glow, the back buffer would be the last picture the world is drawn into, and none of its own
        let mut scene = Scene::default();
        scene.target(WORLD, WORLD_WHOLE);
        seen(&mut scene, WORLD, 10);
        scene.target(BACK, BACK);
        seen(&mut scene, BACK, 8);
        scene.made(BACK, COPY);
        scene.made(WORLD_WHOLE, BACK);
        scene.made(COPY, BACK);
        scene.next(BACK);
        assert!(scene.whole().is_none());
    }
}
