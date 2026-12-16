//! Which of the game's draws stay the same from frame to frame. Those are made once, and need not be taken from the game
//! again for as long as nothing about them changes.

use crate::com::{ADD_REF, Com, Unary};
use specter_render::TEXTURES;
use std::collections::HashMap;
use std::ffi::c_void;
use std::ops::Range;

/// After so many frames in a row a draw is at rest.
const AT_REST: u32 = 24;
/// What was not drawn for so many frames is let go: it may be gone for good.
const FORGOTTEN: u32 = 2048;
/// No more things than that are kept, nor more vertices of them all together, unless all of them are seen at once.
const MOST: usize = 4096;
const MOST_VERTICES: u64 = 3 << 20;
/// And no more come to be kept in one frame: making them takes the card some time.
const MOST_AT_ONCE: u32 = 48;
const MOST_VERTICES_AT_ONCE: u64 = 1 << 17;

/// What is to be done with a draw.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Rest {
    /// It is taken from the game for this frame.
    Moves,
    /// The same, and kept under this number from now on.
    Keep(u32),
    /// It is kept under this number already.
    Kept(u32),
}

/// Numbers that a draw's looks and place are made from.
pub struct Rows<'a> {
    pub constants: &'a [[f32; 4]],
    /// Which of those count, and whether the last of each four is a way in the world.
    pub parts: &'a [(Range<usize>, bool)],
    /// Where it stands, if that is not among them.
    pub place: Option<[[f32; 4]; 3]>,
}

impl Rows<'_> {
    /// The part that is most likely another one comes first: where it stands.
    fn each(&self) -> impl Iterator<Item = (&[[f32; 4]], bool)> {
        let parts = self.parts.iter().rev();
        let parts = parts.map(|(rows, ways)| (&self.constants[rows.clone()], *ways));
        self.place.iter().map(|place| (&place[..], true)).chain(parts)
    }

    fn copy(&self, to: &mut Vec<[f32; 4]>) {
        to.clear();
        self.each().for_each(|(rows, _)| to.extend_from_slice(rows));
    }

    /// Whether they are what they were, but for less than could be seen: what lies on the ground in a game may tremble.
    fn same(&self, before: &[[f32; 4]]) -> bool {
        const SHARE: f32 = 1e-4;
        const WAY: f32 = 0.02;
        let mut before = before;
        for (rows, ways) in self.each() {
            let Some((first, rest)) = before.split_at_checked(rows.len()) else { return false };
            before = rest;
            let last = if ways { WAY } else { SHARE };
            let apart = rows.iter().zip(first).any(|(a, b)| {
                let far = |i: usize| (a[i] - b[i]).abs();
                // (what is not a number is not the same)
                !(far(0) <= SHARE && far(1) <= SHARE && far(2) <= SHARE && far(3) <= last)
            });
            if apart {
                return false;
            }
        }
        before.is_empty()
    }
}

struct Thing {
    /// What its numbers were when it came to stand there.
    rows: Vec<[f32; 4]>,
    /// For so many frames in a row it has been the same.
    since: u32,
    /// The last frame it was drawn in.
    last: u32,
    /// What it is kept under, and 0 while it is not.
    number: u32,
    vertices: u32,
    /// Each with a reference while it is kept: the game may let go of them.
    textures: [usize; TEXTURES],
}

/// Things that differ in nothing but those numbers.
#[derive(Default)]
struct Likes {
    things: Vec<Thing>,
    /// Where to look first: games draw the same things one after another each time.
    next: usize,
}

/// All there is to tell whether a draw rests.
#[derive(Default)]
pub struct Resting {
    /// By a hash of all that is the same or not.
    likes: HashMap<u64, Likes>,
    frame: u32,
    numbers: u32,
    kept: usize,
    vertices: u64,
    /// How many came to be kept in this frame, with how many vertices.
    new: (u32, u64),
    /// The numbers of what is not kept any more, until they are told on.
    gone: Vec<u32>,
    /// Its textures, which the card may be using for some frames more.
    leaving: Vec<Com>,
    /// Memory for the numbers of things to come.
    spare: Vec<Vec<[f32; 4]>>,
}

impl Resting {
    pub fn meet(
        &mut self,
        hash: u64,
        rows: &Rows,
        vertices: u32,
        textures: [usize; TEXTURES],
    ) -> Rest {
        let frame = self.frame;
        let likes = self.likes.entry(hash).or_default();
        let count = likes.things.len();
        let found = (0..count).map(|i| (likes.next + i) % count).find(|at| {
            let thing = &likes.things[*at];
            // (two in one place are two)
            thing.last != frame && rows.same(&thing.rows)
        });
        let at = found.unwrap_or(count);
        likes.next = at + 1;
        if found.is_none() {
            let mut numbers = self.spare.pop().unwrap_or_default();
            rows.copy(&mut numbers);
            let rows = numbers;
            let last = frame.wrapping_sub(1);
            likes.things.push(Thing { rows, since: 0, last, number: 0, vertices, textures });
        }
        let thing = &mut likes.things[at];
        let ago = frame.wrapping_sub(thing.last);
        thing.last = frame;
        if thing.number != 0 {
            return Rest::Kept(thing.number);
        }
        thing.since = if ago == 1 { thing.since + 1 } else { 1 };
        let (things, all) = self.new;
        let full = things >= MOST_AT_ONCE
            || (all > 0 && all + u64::from(vertices) > MOST_VERTICES_AT_ONCE);
        if thing.since <= AT_REST || self.kept >= MOST || full {
            return Rest::Moves;
        }
        self.numbers = self.numbers.wrapping_add(1).max(1);
        thing.number = self.numbers;
        self.kept += 1;
        self.vertices += u64::from(vertices);
        self.new = (things + 1, all + u64::from(vertices));
        for texture in textures.into_iter().filter(|texture| *texture != 0) {
            let texture = Com(texture as *mut c_void);
            // SAFETY: the game has it bound now, so it is live.
            unsafe { texture.function::<Unary<u32>>(ADD_REF)(texture.0) };
        }
        Rest::Keep(self.numbers)
    }

    fn things(&self) -> impl Iterator<Item = &Thing> {
        self.likes.values().flat_map(|likes| &likes.things)
    }

    /// A frame is over. Gives the textures that are of no more use once the card is done with the frames on their way.
    pub fn next(&mut self) -> Vec<Com> {
        let frame = self.frame;
        self.let_go(|thing| frame.wrapping_sub(thing.last) > FORGOTTEN);
        if self.vertices > MOST_VERTICES || self.kept >= MOST {
            // Half of what is not seen now, the longest unseen first
            let unseen = self.things().filter(|thing| thing.number != 0);
            let unseen = unseen.map(|thing| frame.wrapping_sub(thing.last)).filter(|ago| *ago > 0);
            let mut unseen: Vec<u32> = unseen.collect();
            unseen.sort_unstable();
            if let Some(half) = unseen.get(unseen.len() / 2).copied() {
                self.let_go(|thing| frame.wrapping_sub(thing.last) >= half);
            }
        }
        let spare = &mut self.spare;
        self.likes.retain(|_, likes| {
            likes.things.retain_mut(|thing| {
                let stays = thing.number != 0 || thing.last == frame;
                if !stays {
                    spare.push(std::mem::take(&mut thing.rows));
                }
                stays
            });
            likes.next = 0;
            !likes.things.is_empty()
        });
        self.new = (0, 0);
        self.frame = frame.wrapping_add(1);
        std::mem::take(&mut self.leaving)
    }

    fn let_go(&mut self, which: impl Fn(&Thing) -> bool) {
        let things = self.likes.values_mut().flat_map(|likes| &mut likes.things);
        for thing in things.filter(|thing| thing.number != 0 && which(thing)) {
            self.gone.push(std::mem::take(&mut thing.number));
            self.kept -= 1;
            self.vertices -= u64::from(thing.vertices);
            let textures = thing.textures.into_iter().filter(|texture| *texture != 0);
            self.leaving.extend(textures.map(|texture| Com(texture as *mut c_void)));
            // (it may well be the same for some time more)
            thing.since = 0;
        }
    }

    /// Nothing is kept any more.
    pub fn clear(&mut self) {
        self.let_go(|_| true);
    }

    /// These never came to be kept.
    pub fn undo(&mut self, numbers: &[u32]) {
        if !numbers.is_empty() {
            self.let_go(|thing| numbers.contains(&thing.number));
        }
    }

    /// The numbers of what was let go since the last time.
    pub fn gone(&mut self) -> Vec<u32> {
        std::mem::take(&mut self.gone)
    }

    /// Those were not told on after all.
    pub fn not_told(&mut self, gone: Vec<u32>) {
        self.gone.extend(gone);
    }

    /// The textures that have a reference from here.
    pub fn textures(&self) -> impl Iterator<Item = usize> {
        let kept = self.things().filter(|thing| thing.number != 0);
        let kept = kept.flat_map(|thing| thing.textures).filter(|texture| *texture != 0);
        kept.chain(self.leaving.iter().map(|texture| texture.0 as usize))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn meet(resting: &mut Resting, hash: u64, at: f32, vertices: u32) -> Rest {
        let place = [[1.0, 0.0, 0.0, at], [0.0, 1.0, 0.0, 0.0], [0.0, 0.0, 1.0, 0.0]];
        let rows = Rows { constants: &[], parts: &[], place: Some(place) };
        resting.meet(hash, &rows, vertices, [0; TEXTURES])
    }

    #[test]
    fn what_stays_the_same_is_kept() {
        let mut resting = Resting::default();
        for frame in 0..AT_REST {
            // (trembling a little, and one more like it somewhere else)
            let tremble = 0.01 * (frame % 2) as f32;
            assert_eq!(meet(&mut resting, 7, 50.0 + tremble, 100), Rest::Moves);
            assert_eq!(meet(&mut resting, 7, 90.0 + frame as f32, 100), Rest::Moves);
            resting.next();
        }
        assert_eq!(meet(&mut resting, 7, 50.0, 100), Rest::Keep(1));
        // Another in the same place is not the same one
        assert_eq!(meet(&mut resting, 7, 50.0, 100), Rest::Moves);
        resting.next();
        assert_eq!(meet(&mut resting, 7, 50.0, 100), Rest::Kept(1));
        // Out of sight for a while
        for _ in 0..FORGOTTEN {
            resting.next();
        }
        assert_eq!(meet(&mut resting, 7, 50.0, 100), Rest::Kept(1));
        assert!(resting.gone().is_empty());
        for _ in 0..FORGOTTEN + 2 {
            resting.next();
        }
        assert_eq!(resting.gone(), [1]);
        assert_eq!(meet(&mut resting, 7, 50.0, 100), Rest::Moves);
    }

    #[test]
    fn what_changes_is_not() {
        let mut resting = Resting::default();
        for frame in 0..10 * u64::from(AT_REST) {
            assert_eq!(meet(&mut resting, frame, 0.0, 100), Rest::Moves);
            // Slowly on its way
            assert_eq!(meet(&mut resting, u64::MAX, 0.002 * frame as f32, 100), Rest::Moves);
            // Now and then there for one frame less than it takes
            if frame % u64::from(AT_REST) != 0 {
                assert_eq!(meet(&mut resting, u64::MAX - 1, 0.0, 100), Rest::Moves);
            }
            resting.next();
        }
        assert_eq!(resting.things().count(), 3);
    }

    #[test]
    fn not_too_many_at_once() {
        let mut resting = Resting::default();
        let mut kept = 0;
        for frame in 0..AT_REST + 3 {
            let all = (0..2 * u64::from(MOST_AT_ONCE)).map(|hash| meet(&mut resting, hash, 0.0, 9));
            let new = all.filter(|rest| matches!(rest, Rest::Keep(_))).count() as u32;
            assert_eq!(new, if (AT_REST..AT_REST + 2).contains(&frame) { MOST_AT_ONCE } else { 0 });
            kept += new;
            resting.next();
        }
        assert_eq!(kept, 2 * MOST_AT_ONCE);
    }

    #[test]
    fn what_takes_too_much_room_goes_when_unseen() {
        let mut resting = Resting::default();
        let large = (MOST_VERTICES / 3) as u32;
        for _ in 0..=AT_REST + 4 {
            for hash in 0..4 {
                meet(&mut resting, hash, 0.0, large);
            }
            resting.next();
        }
        // All are seen
        assert_eq!((resting.kept, resting.gone().len()), (4, 0));
        let Rest::Kept(number) = meet(&mut resting, 3, 0.0, large) else { panic!("not kept") };
        resting.next();
        assert!(resting.kept < 4 && resting.vertices <= MOST_VERTICES);
        assert_eq!(meet(&mut resting, 3, 0.0, large), Rest::Kept(number));
        // And all of it, when nobody has them any more
        resting.clear();
        assert_eq!((resting.kept, resting.vertices, resting.gone().len()), (0, 0, 4));
        assert_eq!(meet(&mut resting, 3, 0.0, large), Rest::Moves);
    }
}
