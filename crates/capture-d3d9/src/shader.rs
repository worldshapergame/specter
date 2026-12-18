//! Reads what a game's own shaders do to a surface's texture on its way to the picture. Constants that colour it are a
//! tint; what reaches the picture with nothing unknown on the way gives its own light; anything else it is multiplied
//! with is light that falls on it, or a texture of another kind.

use specter_core::scene::{Leans, Says};
use std::collections::{HashMap, HashSet};
use std::ops::Range;

mod places;
pub use places::Reading;

/// What a value between the two shaders is for: `D3DDECLUSAGE`, and its number.
pub type Meaning = (u8, u8);

const NORMAL: u8 = 3;
const TEXCOORD: u8 = 5;
const TANGENT: u8 = 6;
const BINORMAL: u8 = 7;
const COLOR: u8 = 10;

/// Register types of Direct3D 9's shader code.
mod register {
    #[cfg(test)]
    pub const TEMPORARY: u32 = 0;
    pub const INPUT: u32 = 1;
    pub const CONSTANT: u32 = 2;
    /// An address in a vertex shader, a place on a texture in a pixel shader.
    pub const ADDRESS: u32 = 3;
    pub const POSITION_OUT: u32 = 4;
    pub const COLOR_OUT: u32 = 5;
    pub const OUTPUT: u32 = 6;
    pub const PIXEL_OUT: u32 = 8;
    pub const SAMPLER: u32 = 10;
    /// Where the pixel is in the picture (0), and which side of the triangle is seen (1).
    pub const MISC: u32 = 17;
    /// Whole numbers, yes and no, and how often a loop went round: none of them are followed here.
    pub const UNFOLLOWED: [u32; 3] = [7, 14, 15];
    pub const PREDICATE: u32 = 19;
}

/// Instructions of Direct3D 9's shader code.
mod op {
    pub const MOV: u32 = 1;
    pub const ADD: u32 = 2;
    pub const SUB: u32 = 3;
    pub const MAD: u32 = 4;
    pub const MUL: u32 = 5;
    pub const RCP: u32 = 6;
    pub const RSQ: u32 = 7;
    pub const DP3: u32 = 8;
    pub const DP4: u32 = 9;
    pub const MIN: u32 = 10;
    pub const MAX: u32 = 11;
    pub const EXP: u32 = 14;
    pub const LOG: u32 = 15;
    pub const LRP: u32 = 18;
    pub const FRC: u32 = 19;
    pub const M4X4: u32 = 20;
    pub const M3X3: u32 = 23;
    pub const M4X3: u32 = 21;
    pub const M3X4: u32 = 22;
    pub const M3X2: u32 = 24;
    pub const CALL: u32 = 25;
    pub const CALLNZ: u32 = 26;
    pub const LOOP: u32 = 27;
    pub const ENDLOOP: u32 = 29;
    pub const DCL: u32 = 31;
    pub const POW: u32 = 32;
    pub const ABS: u32 = 35;
    pub const NRM: u32 = 36;
    pub const REP: u32 = 38;
    pub const ENDREP: u32 = 39;
    pub const IF: u32 = 40;
    pub const IFC: u32 = 41;
    pub const ELSE: u32 = 42;
    pub const ENDIF: u32 = 43;
    pub const BREAKC: u32 = 45;
    pub const DEFB: u32 = 47;
    pub const DEFI: u32 = 48;
    pub const TEXKILL: u32 = 65;
    pub const TEX: u32 = 66;
    pub const CND: u32 = 80;
    pub const DEF: u32 = 81;
    pub const CMP: u32 = 88;
    pub const DP2ADD: u32 = 90;
    pub const TEXLDD: u32 = 93;
    pub const TEXLDL: u32 = 95;
    pub const BREAKP: u32 = 96;
    pub const COMMENT: u32 = 0xfffe;
    pub const END: u32 = 0xffff;
}

#[derive(Debug, Clone, Copy, PartialEq)]
struct Source {
    kind: u32,
    number: usize,
    /// Which component each of the four is read from.
    from: [usize; 4],
    negative: bool,
    absolute: bool,
    /// Its modifier is none of the plain ones, or its register is picked while the shader runs.
    odd: bool,
    /// The latter: it is this register or one after it.
    onwards: bool,
}

#[derive(Debug, Clone)]
struct Step {
    op: u32,
    kind: u32,
    number: usize,
    /// Which components are written.
    mask: [bool; 4],
    clamped: bool,
    sources: Vec<Source>,
    /// What its operation token says besides which it is: for `texld`, 1 where the place is divided by its w first.
    controls: u32,
}

/// Where a vertex shader has its matrices among the constants.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Matrices {
    /// The first of the four that give the place in the picture.
    pub picture: usize,
    /// Those start from places the shader moved before: places in the world. Otherwise from the model's own.
    pub from_world: bool,
    /// The first of the three that moved them there, if it was as simple as that.
    pub model: Option<usize>,
    /// Where the picture is made straight from the model's own places: the first of the three or four that take the very
    /// same places into the world beside it, for light, and how many. The camera is then the picture's matrix with those
    /// undone.
    pub world: Option<(usize, usize)>,
}

/// The constants that something a shader gives out is made from.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Made {
    /// Their numbers, in order.
    pub by: Vec<usize>,
    /// Those of them that are only where a row of constants starts, one of which is picked for each vertex.
    pub onwards: Vec<usize>,
    /// What of a vertex goes into it.
    pub inputs: Vec<Meaning>,
}

/// A set of constants, while a shader is followed.
#[derive(Debug, Clone, Copy, Default)]
struct Constants {
    by: [u64; 4],
    onwards: [u64; 4],
    /// The registers of what comes from the vertex, too.
    inputs: u32,
    /// And something that is not followed.
    other: bool,
}

impl Constants {
    fn and(mut self, more: Constants) -> Constants {
        for (a, b) in self.by.iter_mut().zip(more.by) {
            *a |= b;
        }
        for (a, b) in self.onwards.iter_mut().zip(more.onwards) {
            *a |= b;
        }
        self.inputs |= more.inputs;
        self.other |= more.other;
        self
    }

    fn one(number: usize, onwards: bool) -> Constants {
        let mut set = Constants::default();
        match set.by.get_mut(number / 64) {
            Some(part) => *part = 1 << (number % 64),
            None => set.other = true,
        }
        if onwards {
            set.onwards = set.by;
        }
        set
    }

    fn numbers(set: &[u64; 4]) -> Vec<usize> {
        (0..256).filter(|number| set[number / 64] >> (number % 64) & 1 != 0).collect()
    }
}

/// A shader, taken apart.
#[derive(Debug, Clone, Default)]
pub struct Code {
    pixel: bool,
    major: u32,
    steps: Vec<Step>,
    /// Constants written into the shader itself.
    own: HashMap<usize, [f32; 4]>,
    /// What its inputs and outputs are for, where it says so.
    inputs: HashMap<(u32, usize), Meaning>,
    outputs: HashMap<usize, Meaning>,
    /// Samplers of flat textures, and of pictures of all that is around.
    flat: Vec<usize>,
    around: Vec<usize>,
    /// The constants it reads, apart from its own.
    reads: Vec<usize>,
    mix: Option<Mix>,
}

/// One texture goes over into another by a number that each vertex has, as grass does into rock: only the first shows
/// where that is 0, and only the second where it is 1.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Mix {
    /// Where the second one is bound.
    pub texture: usize,
    /// The value between the shaders that the number is in, and which of its parts it is.
    pub by: Meaning,
    pub part: usize,
}

fn source(token: u32, relative: bool) -> Source {
    let swizzle = token >> 16 & 0xff;
    let modifier = token >> 24 & 15;
    Source {
        kind: kind(token),
        number: (token & 0x7ff) as usize,
        from: std::array::from_fn(|i| (swizzle >> (2 * i) & 3) as usize),
        negative: matches!(modifier, 1 | 12),
        absolute: matches!(modifier, 11 | 12),
        odd: relative || !matches!(modifier, 0 | 1 | 11 | 12),
        onwards: relative,
    }
}

/// Whether each number a step gives out is made of all that it reads, and not only of those beside it.
fn across(op: u32) -> bool {
    matches!(
        op,
        op::DP3 | op::DP4 | op::M4X4..=op::M3X2 | op::RCP | op::RSQ | 33 | 36 | 16 | 17 | 37
    )
}

fn kind(token: u32) -> u32 {
    token >> 28 & 7 | token >> 8 & 0x18
}

/// What a number in a register is made of, as far as where a texture is read goes.
#[derive(Debug, Clone, Copy, PartialEq)]
enum Laid {
    /// Constants alone.
    Constant,
    /// One of the values that the vertices give, by register kind and number, and constants.
    By(u32, usize),
    /// Anything else.
    Worked,
}

impl Laid {
    fn and(self, other: Laid) -> Laid {
        match (self, other) {
            (Laid::Constant, other) | (other, Laid::Constant) => other,
            (one, other) if one == other => one,
            _ => Laid::Worked,
        }
    }
}

impl Code {
    /// Takes a shader apart; `None` where it is not one of shader model 2 or 3, or not whole.
    pub fn read(tokens: &[u32]) -> Option<Code> {
        const RELATIVE: u32 = 1 << 13;
        const FLAT: u32 = 2;
        const AROUND: u32 = 3;
        let version = *tokens.first()?;
        let mut code = Code {
            pixel: match version >> 16 {
                0xffff => true,
                0xfffe => false,
                _ => return None,
            },
            major: version >> 8 & 0xff,
            ..Code::default()
        };
        if !(2..=3).contains(&code.major) {
            return None;
        }
        let mut at = 1;
        loop {
            let token = *tokens.get(at)?;
            at += 1;
            let op = token & 0xffff;
            if op == op::END {
                break;
            }
            let length = match op {
                op::COMMENT => token >> 16 & 0x7fff,
                _ => token >> 24 & 15,
            } as usize;
            let own = tokens.get(at..at + length)?;
            at += length;
            match op {
                op::COMMENT | op::DEFI | op::DEFB => {}
                op::DCL => {
                    let (&[usage, to], meaning) = (own.first_chunk::<2>()?, own[0] & 0x1f);
                    let meaning = (meaning as u8, (usage >> 16 & 15) as u8);
                    let number = (to & 0x7ff) as usize;
                    match kind(to) {
                        register::SAMPLER => match usage >> 27 & 15 {
                            FLAT => code.flat.push(number),
                            AROUND => code.around.push(number),
                            _ => {}
                        },
                        register::OUTPUT => {
                            code.outputs.insert(number, meaning);
                        }
                        // Pixel shaders before model 3 do not say; the register does
                        kind if !code.pixel || code.major >= 3 => {
                            code.inputs.insert((kind, number), meaning);
                        }
                        _ => {}
                    }
                }
                op::DEF => {
                    let &[to, a, b, c, d] = own.first_chunk::<5>()?;
                    code.own.insert((to & 0x7ff) as usize, [a, b, c, d].map(f32::from_bits));
                }
                _ => {
                    let mut sources = Vec::new();
                    let mut step = Step {
                        op,
                        kind: u32::MAX,
                        number: 0,
                        mask: [false; 4],
                        clamped: false,
                        sources: Vec::new(),
                        controls: token >> 16 & 0xff,
                    };
                    let writes = !matches!(
                        op,
                        op::CALL..=op::ENDLOOP
                            // (and break, 44)
                            | op::REP..=op::BREAKC
                            | op::BREAKP
                            | op::TEXKILL
                    );
                    let mut own = own.iter();
                    let mut first = writes;
                    while let Some(&token) = own.next() {
                        let relative = token & RELATIVE != 0 && own.next().is_some();
                        if std::mem::take(&mut first) {
                            step.kind = kind(token);
                            step.number = (token & 0x7ff) as usize;
                            step.mask = std::array::from_fn(|i| token >> (16 + i) & 1 != 0);
                            step.clamped = token >> 20 & 1 != 0;
                        } else {
                            sources.push(source(token, relative));
                        }
                    }
                    step.sources = sources;
                    code.steps.push(step);
                }
            }
        }
        let constants = code.steps.iter().flat_map(|step| &step.sources);
        let constants = constants.filter(|source| source.kind == register::CONSTANT);
        let mut reads: Vec<usize> = constants.map(|source| source.number).collect();
        reads.sort_unstable();
        reads.dedup();
        reads.retain(|number| !code.own.contains_key(number));
        code.reads = reads;
        code.mix = mix(&code);
        Some(code)
    }

    /// Its shader model: 2 or 3.
    pub fn model(&self) -> u32 {
        self.major
    }

    /// The second of its textures, where one goes over into another.
    pub fn mix(&self) -> Option<Mix> {
        self.mix
    }

    /// The places it reads flat textures at.
    pub fn textures(&self) -> &[usize] {
        &self.flat
    }

    /// The places of flat textures it reads where the vertices say: at a place of theirs, perhaps moved, turned or made
    /// larger by constants. Those are the ones that a surface's own colours can be in; not one read at a place worked
    /// out otherwise, as a noise where the pixel is in the picture, the depth there, or a picture of what is around.
    pub fn laid(&self) -> Vec<usize> {
        let mut held: HashMap<(u32, usize), [Laid; 4]> = HashMap::new();
        let mut laid = Vec::new();
        for step in &self.steps {
            let of = |source: &Source, i: usize| match source.kind {
                register::INPUT | register::ADDRESS => Laid::By(source.kind, source.number),
                register::CONSTANT => Laid::Constant,
                kind => held
                    .get(&(kind, source.number))
                    .map_or(Laid::Worked, |held| held[source.from[i]]),
            };
            let parts = |parts: usize| {
                let each =
                    step.sources.iter().flat_map(|source| (0..parts).map(move |i| (source, i)));
                each.map(|(source, i)| of(source, i)).fold(Laid::Constant, Laid::and)
            };
            if matches!(step.op, op::TEX | op::TEXLDD | op::TEXLDL)
                && let [at, sampler, ..] = step.sources[..]
                && matches!(of(&at, 0).and(of(&at, 1)), Laid::By(..))
            {
                laid.push(sampler.number);
            }
            if step.kind == u32::MAX {
                continue;
            }
            let what: [Laid; 4] = std::array::from_fn(|i| match step.op {
                op::MOV | op::ADD | op::SUB | op::MUL | op::MAD => {
                    step.sources.iter().map(|source| of(source, i)).fold(Laid::Constant, Laid::and)
                }
                op::DP3 => parts(3),
                op::DP4 => parts(4),
                _ => Laid::Worked,
            });
            let held = held.entry((step.kind, step.number)).or_insert([Laid::Worked; 4]);
            for i in (0..4).filter(|i| step.mask[*i]) {
                held[i] = what[i];
            }
        }
        laid.retain(|at| self.flat.contains(at));
        laid.sort_unstable();
        laid.dedup();
        laid
    }

    /// The constants the shader reads from the game.
    pub fn reads(&self) -> &[usize] {
        &self.reads
    }

    /// Whether the colours it gives out are made of those of the texture at `sampler`. `turned`: even if those first
    /// became one number, as a normal and a way to a light do.
    pub fn shows(&self, sampler: usize, turned: bool) -> bool {
        let mut registers: HashMap<(u32, usize), [bool; 4]> = HashMap::new();
        let mut depth = 0;
        for step in &self.steps {
            match step.op {
                op::IF | op::IFC | op::LOOP | op::REP => depth += 1,
                op::ENDIF | op::ENDLOOP | op::ENDREP => depth -= 1,
                // Code out of line: there is no telling
                op::CALL | op::CALLNZ => return true,
                _ => {}
            }
            if step.kind == u32::MAX {
                continue;
            }
            let of = |source: &Source, i: usize| {
                let held = registers.get(&(source.kind, source.number));
                held.is_some_and(|held| held[source.from[i]])
            };
            let what: [bool; 4] = std::array::from_fn(|i| match step.op {
                op::TEX | op::TEXLDD | op::TEXLDL => step
                    .sources
                    .get(1)
                    .is_some_and(|from| from.number == sampler && from.from[i] < 3),
                op if across(op) => {
                    turned && step.sources.iter().any(|source| (0..4).any(|i| of(source, i)))
                }
                _ => step.sources.iter().any(|source| of(source, i)),
            });
            let held = registers.entry((step.kind, step.number)).or_default();
            for i in (0..4).filter(|i| step.mask[*i]) {
                held[i] = what[i] || depth > 0 && held[i];
            }
        }
        registers.get(&(register::PIXEL_OUT, 0)).is_some_and(|out| out[..3].contains(&true))
    }

    fn meaning(&self, kind: u32, number: usize) -> Option<Meaning> {
        match (self.pixel && self.major < 3, kind) {
            (true, register::INPUT) => Some((COLOR, number as u8)),
            (true, register::ADDRESS) => Some((TEXCOORD, number as u8)),
            _ => self.inputs.get(&(kind, number)).copied(),
        }
    }

    /// The constants that a vertex shader makes its places in the picture from, and what else of `outputs` is named with
    /// its components. `none` says whether a component of a constant is 0 now: what is multiplied by that does not count.
    /// `None`: there is no telling.
    pub fn made(
        &self,
        outputs: &[(Meaning, Range<usize>)],
        mut none: impl FnMut(usize, usize) -> bool,
    ) -> Option<Made> {
        let mut registers: HashMap<(u32, usize), [Constants; 4]> = HashMap::new();
        // What it depends on whether the steps are done that come now
        let mut asked: Vec<Constants> = Vec::new();
        for step in &self.steps {
            let rows = match step.op {
                op::M4X4 | op::M3X4 => 4,
                op::M4X3 | op::M3X3 => 3,
                op::M3X2 => 2,
                _ => 1,
            };
            let of = |at: usize, source: &Source, i: usize| match source.kind {
                register::CONSTANT => {
                    let picked = registers
                        .iter()
                        .filter(|((kind, _), _)| source.onwards && *kind == register::ADDRESS);
                    let picked = picked.flat_map(|(_, held)| held).copied();
                    let rows = if at == 1 { rows } else { 1 };
                    let rows = (source.number..source.number + rows)
                        .filter(|number| source.onwards || !self.own.contains_key(number))
                        .map(|number| Constants::one(number, source.onwards));
                    picked.chain(rows).fold(Constants::default(), Constants::and)
                }
                kind if register::UNFOLLOWED.contains(&kind) => {
                    Constants { other: true, ..Constants::default() }
                }
                kind => match registers.get(&(kind, source.number)) {
                    None if kind == register::INPUT && source.number < 32 => {
                        Constants { inputs: 1 << source.number, ..Constants::default() }
                    }
                    held => held.map_or(Constants::default(), |held| held[source.from[i]]),
                },
            };
            let sources = || step.sources.iter().enumerate();
            let all = || {
                let each = sources().flat_map(|(at, source)| (0..4).map(move |i| (at, source, i)));
                each.map(|(at, source, i)| of(at, source, i))
                    .fold(Constants::default(), Constants::and)
            };
            match step.op {
                op::IF | op::IFC | op::LOOP | op::REP => asked.push(all()),
                op::ENDIF | op::ENDLOOP | op::ENDREP => drop(asked.pop()),
                // Code out of line: there is no telling
                op::CALL | op::CALLNZ => return None,
                _ => {}
            }
            if step.kind == u32::MAX {
                continue;
            }
            let read = matches!(step.op, op::TEX | op::TEXLDD | op::TEXLDL);
            // A factor that is 0 leaves nothing of the other
            let factor = |at: usize, i: usize| {
                let source =
                    step.sources.get(at).filter(|_| matches!(step.op, op::MUL | op::MAD))?;
                let plain = source.kind == register::CONSTANT && !source.onwards && !source.odd;
                plain.then(|| (at, source.number, source.from[i]))
            };
            let factors: [[Option<(usize, usize, usize)>; 2]; 4] =
                std::array::from_fn(|i| [factor(0, i), factor(1, i)]);
            let mut nothing = |(_, number, component): &(usize, usize, usize)| {
                let own = self.own.get(number).map(|own| own[*component] == 0.0);
                own.unwrap_or_else(|| none(*number, *component))
            };
            let empty: [Option<usize>; 4] = std::array::from_fn(|i| {
                let mut factors = factors[i].into_iter().flatten().filter(|_| step.mask[i]);
                factors.find(&mut nothing).map(|(at, ..)| at)
            });
            let what: [Constants; 4] = std::array::from_fn(|i| {
                let what = match across(step.op) {
                    true => all(),
                    false => {
                        let counts = |at: usize| at > 1 || empty[i].is_none_or(|none| at == none);
                        let each = sources().filter(|(at, _)| counts(*at));
                        let each = each.map(|(at, source)| of(at, source, i));
                        each.fold(Constants::default(), Constants::and)
                    }
                };
                let what = asked.iter().copied().fold(what, Constants::and);
                Constants { other: what.other || read, ..what }
            });
            let perhaps =
                !asked.is_empty() || step.sources.iter().any(|s| s.kind == register::PREDICATE);
            let held = registers.entry((step.kind, step.number)).or_default();
            for i in (0..4).filter(|i| step.mask[*i]) {
                held[i] = if perhaps { held[i].and(what[i]) } else { what[i] };
            }
        }
        const PLACE: Meaning = (0, 0);
        let given = |meaning: &Meaning| {
            let register = match (self.major, *meaning) {
                (2, PLACE) => (register::POSITION_OUT, 0),
                (2, (TEXCOORD, number)) => (register::OUTPUT, number.into()),
                (2, (COLOR, number)) => (register::COLOR_OUT, number.into()),
                (2, _) => return None,
                _ => {
                    let number = self.outputs.iter().find(|(_, to)| *to == meaning)?.0;
                    (register::OUTPUT, *number)
                }
            };
            registers.get(&register)
        };
        let mut made = given(&PLACE)?.iter().copied().fold(Constants::default(), Constants::and);
        // (one that is not given out has no constants either)
        for (held, components) in outputs.iter().map(|(meaning, some)| (given(meaning), some)) {
            let held = held.and_then(|held| held.get(components.clone()));
            made = held.into_iter().flatten().copied().fold(made, Constants::and);
        }
        let inputs = self.inputs.iter().filter(|((kind, number), _)| {
            *kind == register::INPUT && *number < 32 && made.inputs >> number & 1 != 0
        });
        let mut inputs: Vec<Meaning> = inputs.map(|(_, meaning)| *meaning).collect();
        inputs.sort_unstable();
        let told = inputs.len() == made.inputs.count_ones() as usize;
        (!self.pixel && !made.other && told).then(|| Made {
            by: Constants::numbers(&made.by),
            onwards: Constants::numbers(&made.onwards),
            inputs,
        })
    }

    /// How many constants further on each whole number in a vertex picks the next ones from, and which of what it has
    /// these numbers are, where that is plain.
    pub fn stride(&self) -> Option<(Meaning, usize)> {
        const MOVA: u32 = 46;
        // A byte comes either as it is or as a share of 255
        const BYTE: f32 = 255.0;
        let mut strides =
            self.steps.iter().filter(|step| step.kind == register::ADDRESS).map(|to| {
                let [from] = to.sources[..] else { return None };
                let at = self.steps.iter().rposition(|step| std::ptr::eq(step, to))?;
                let writes = |step: &&Step| (step.kind, step.number) == (from.kind, from.number);
                let step = self.steps[..at].iter().rev().find(writes)?;
                let [a, b] = step.sources[..] else { return None };
                let (read, by) = if a.kind == register::CONSTANT { (b, a) } else { (a, b) };
                let by =
                    self.own.get(&by.number).filter(|_| by.kind == register::CONSTANT)?[by.from[0]];
                let stride = if by >= BYTE { by / BYTE } else { by };
                let plain = to.op == MOVA && step.op == op::MUL && read.kind == register::INPUT;
                let meaning = *self.inputs.get(&(read.kind, read.number)).filter(|_| plain)?;
                ((stride - stride.round()).abs() < 0.01)
                    .then_some((meaning, stride.round() as usize))
            });
        let first = strides.next()??;
        strides.all(|other| other == Some(first)).then_some(first)
    }

    /// Whether each vertex picks the constants it is moved with, as those of a body do that bends; `None`: it picks some,
    /// but nothing plain says what for.
    pub fn bends(&self) -> Option<bool> {
        let mut sources = self.steps.iter().flat_map(|step| &step.sources);
        match sources.any(|source| source.onwards && source.kind == register::CONSTANT) {
            true => self.stride().map(|_| true),
            false => Some(false),
        }
    }

    /// Which constants a vertex shader takes places to the picture with.
    pub fn matrices(&self) -> Option<Matrices> {
        // What last wrote a component before a step, past plain copies
        let written = |mut kind: u32,
                       mut number: usize,
                       mut component: usize,
                       mut before: usize| {
            loop {
                let writes = |step: &Step| {
                    step.kind == kind && step.number == number && step.mask[component]
                };
                before = self.steps[..before].iter().rposition(writes)?;
                let step = &self.steps[before];
                match step.sources[..] {
                    [from]
                        if step.op == op::MOV && !from.odd && !from.negative && !from.absolute =>
                    {
                        (kind, number, component) = (from.kind, from.number, from.from[component]);
                    }
                    _ => return Some((before, component)),
                }
            }
        };
        // The constant a component is multiplied with, the register that is, and where
        let across = |kind: u32, number: usize, component: usize, before: usize| {
            let (at, component) = written(kind, number, component, before)?;
            let step = &self.steps[at];
            let [a, b] = step.sources[..] else { return None };
            let (place, row) = if a.kind == register::CONSTANT { (b, a) } else { (a, b) };
            let whole = row.kind == register::CONSTANT && !row.odd && row.from == [0, 1, 2, 3];
            match step.op {
                op::DP4 if whole => Some((row.number, place, at)),
                op::M4X4 if whole => Some((row.number + component, place, at)),
                _ => None,
            }
        };
        let (kind, number) = match self.major {
            2 => (register::POSITION_OUT, 0),
            _ => (register::OUTPUT, *self.outputs.iter().find(|(_, to)| **to == (0, 0))?.0),
        };
        let end = self.steps.len();
        let (first, place, at) = across(kind, number, 0, end)?;
        let last = across(kind, number, 3, end)?.0;
        if last != first + 3 || self.pixel {
            return None;
        }
        // Places in the world were made with a matrix too; the model's own may only have been unpacked
        let from_world = written(place.kind, place.number, 0, at).is_some_and(|(at, _)| {
            matches!(self.steps[at].op, op::DP3 | op::DP4 | op::M4X4..=op::M3X3)
        });
        let model = across(place.kind, place.number, 0, at).map(|(row, ..)| row);
        let world = (!from_world).then(|| self.world_beside(place, at, first, &written)).flatten();
        Some(Matrices { picture: first, from_world, model: model.filter(|_| from_world), world })
    }

    /// Where `place`, read at step `at` to make the picture with the four constants from `picture` on, is also taken
    /// somewhere with three or four more: the first of those and how many, if they are one register's x, y and z (and w)
    /// a row each, all made of the same place. More than one such, or rows that are partly the picture's, say nothing.
    fn world_beside(
        &self,
        place: Source,
        at: usize,
        picture: usize,
        written: &dyn Fn(u32, usize, usize, usize) -> Option<(usize, usize)>,
    ) -> Option<(usize, usize)> {
        let made_of =
            |before: usize| place.from.map(|from| written(place.kind, place.number, from, before));
        let place_now = made_of(at);
        let same = |source: &Source| {
            source.kind == place.kind
                && source.number == place.number
                && source.from == place.from
                && !source.odd
                && !source.negative
                && !source.absolute
        };
        // Each register written so, with the row for each of its components
        let mut rows: HashMap<(u32, usize), [Option<usize>; 4]> = HashMap::new();
        for (index, step) in self.steps.iter().enumerate() {
            let [a, b] = step.sources[..] else { continue };
            let (read, row) = if a.kind == register::CONSTANT { (b, a) } else { (a, b) };
            let whole = row.kind == register::CONSTANT && !row.odd && row.from == [0, 1, 2, 3];
            if !whole || !same(&read) || made_of(index) != place_now {
                continue;
            }
            let parts = match step.op {
                op::DP4 => 1,
                op::M4X3 => 3,
                op::M4X4 => 4,
                _ => continue,
            };
            let to = rows.entry((step.kind, step.number)).or_default();
            let written = (0..4).filter(|component| step.mask[*component]);
            for (k, component) in written.enumerate().take(parts) {
                let number = if parts == 1 { row.number } else { row.number + k };
                to[component] = Some(number);
            }
        }
        let mut found = rows.values().filter_map(|to| {
            let first = to[0]?;
            let follows = (1..3).all(|k| to[k] == Some(first + k));
            let last = to[3].is_none_or(|row| row == first + 3);
            let apart = first + 4 <= picture || picture + 4 <= first;
            (follows && last && apart).then_some((first, if to[3].is_some() { 4 } else { 3 }))
        });
        let first = found.next()?;
        found.all(|other| other == first).then_some(first)
    }

    /// Where a vertex shader gives out what means this.
    fn output_of(&self, meaning: Meaning) -> Option<(u32, usize)> {
        match (self.major < 3, meaning) {
            (true, (TEXCOORD, number)) => Some((register::OUTPUT, number.into())),
            (true, (COLOR, number)) => Some((register::COLOR_OUT, number.into())),
            (true, _) => None,
            (false, _) => {
                let number = self.outputs.iter().find(|(_, to)| **to == meaning)?.0;
                Some((register::OUTPUT, *number))
            }
        }
    }

    /// Of a vertex shader, only the steps that what it gives out as `meaning` is made from, and the constants they read
    /// apart from its own: so that can be worked out again quickly for each draw. `None`: it gives none such out, or it
    /// picks constants while it runs, loops or runs code out of line.
    pub fn slice_to(&self, meaning: Meaning) -> Option<(Code, Vec<usize>)> {
        let out = self.output_of(meaning).filter(|_| !self.pixel)?;
        let loops = [op::LOOP, op::REP, op::CALL, op::CALLNZ];
        if self.steps.iter().any(|step| loops.contains(&step.op)) {
            return None;
        }
        let mut needed = HashSet::from([out]);
        let mut kept = Vec::new();
        for step in self.steps.iter().rev() {
            if step.kind != u32::MAX && !needed.contains(&(step.kind, step.number)) {
                continue;
            }
            needed.extend(step.sources.iter().map(|source| (source.kind, source.number)));
            kept.push(step.clone());
        }
        kept.reverse();
        let sources = kept.iter().flat_map(|step| &step.sources);
        let constants: Vec<&Source> =
            sources.filter(|source| source.kind == register::CONSTANT).collect();
        if constants.iter().any(|source| source.odd) {
            return None;
        }
        let mut rows: Vec<usize> = constants.iter().map(|source| source.number).collect();
        rows.retain(|row| !self.own.contains_key(row));
        rows.sort_unstable();
        rows.dedup();
        Some((Code { steps: kept, ..self.clone() }, rows))
    }

    /// Which of a vertex shader's outputs are the colour a vertex was given, or the same all over: those that may come
    /// from its first colour, and know nothing of the way the surface faces or of light baked into its vertices. (That
    /// colour may be weaker here than there, as that of sparks is that go out far away.)
    pub fn paints(&self) -> Vec<Paint> {
        const PAINT: u8 = 1;
        const SHADE: u8 = 2;
        const OTHER: u8 = 4;
        const SOLID: u8 = 8;
        let mut registers: HashMap<(u32, usize), [u8; 4]> = HashMap::new();
        for ((kind, number), meaning) in &self.inputs {
            let what = match meaning {
                (COLOR, 0) => PAINT,
                (COLOR | NORMAL | TANGENT | BINORMAL, _) => SHADE,
                _ => OTHER,
            };
            // (the alpha beside a colour is none itself)
            let last = if what == PAINT { SOLID } else { what };
            registers.insert((*kind, *number), [what, what, what, last]);
        }
        let mut depth = 0;
        for step in &self.steps {
            match step.op {
                op::IF | op::IFC | op::LOOP | op::REP => depth += 1,
                op::ENDIF | op::ENDLOOP | op::ENDREP => depth -= 1,
                // Code out of line: there is no telling
                op::CALL | op::CALLNZ => return Vec::new(),
                _ => {}
            }
            if step.kind == u32::MAX {
                continue;
            }
            let across = across(step.op);
            let of = |source: &Source, i: usize| {
                let odd = if source.odd { OTHER } else { 0 };
                let held = registers.get(&(source.kind, source.number));
                odd | held.map_or(0, |held| held[source.from[i]])
            };
            let what: [u8; 4] = std::array::from_fn(|i| {
                let each = step.sources.iter().map(|source| match across {
                    true => (0..4).fold(0, |all, i| all | of(source, i)),
                    false => of(source, i),
                });
                each.fold(0, |all, one| all | one)
            });
            let held = registers.entry((step.kind, step.number)).or_default();
            for i in (0..4).filter(|i| step.mask[*i]) {
                held[i] = if depth > 0 { held[i] | what[i] } else { what[i] };
            }
        }
        let outputs = registers.iter().filter_map(|((kind, number), held)| {
            let meaning = match *kind {
                register::COLOR_OUT => (COLOR, *number as u8),
                register::OUTPUT if self.major < 3 => (TEXCOORD, *number as u8),
                register::OUTPUT => *self.outputs.get(number)?,
                _ => return None,
            };
            let colors = held[0] | held[1] | held[2];
            let color =
                colors & SHADE == 0 && (colors & PAINT != 0 || colors & (OTHER | SOLID) == 0);
            let alpha = held[3] & SHADE == 0 && (held[3] & (PAINT | SOLID) != 0 || color);
            (color || alpha).then_some(Paint { meaning, color, alpha })
        });
        let mut paints: Vec<Paint> = outputs.collect();
        paints.sort_unstable_by_key(|paint| paint.meaning);
        paints
    }
}

/// A value between the shaders that has the colour a vertex was given, its alpha, or both.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Paint {
    pub meaning: Meaning,
    pub color: bool,
    pub alpha: bool,
}

/// The first of them that has its colour, or its alpha, among the bits of [`Value::paints`].
fn first(paints: &[Paint], seen: u32, alpha: bool) -> Option<Meaning> {
    let mut all = paints.iter().enumerate();
    all.find(|(at, _)| seen & Value::paint(*at, alpha) != 0).map(|(_, paint)| paint.meaning)
}

/// How many things that are not known a value may have been multiplied with; more count as this many.
const DEGREES: usize = 6;

/// The component of a texture that is its alpha.
const ALPHA: usize = 3;

/// A number in a pixel shader, as far as it can be told without running it: known, or so many times one component of
/// the surface's texture, or neither.
#[derive(Debug, Clone, Copy, Default)]
struct Value {
    known: Option<f32>,
    /// How many times that component: by itself and times the texture's own alpha, and for each number of unknown
    /// things it was multiplied with.
    part: Option<(usize, [[f32; DEGREES]; 2])>,
    /// The vertex colours in it, as a bit for each, and the one above for its alpha; they count as white here.
    paints: u32,
    /// When it is neither known nor a part: the least and the most it can be, where that can be told.
    span: Option<(f32, f32)>,
    /// And what it is on the whole, where that can be told: so it is with a texture that is read somewhere not known.
    mean: Option<f32>,
    /// A colour the vertex shader worked out, as it is: one given to the vertices in some other way. Beside a mask it
    /// counts as white, as a vertex colour does.
    worked: bool,
}

/// How many times as much one end of a [`Value::between`] may be as the other for it to count as its middle. (Blends
/// of near colours by a mask texture plus a vertex colour can reach twice as far as the colours: a weight up to 2.)
const NEAR: f32 = 2.0;

impl Value {
    fn paint(at: usize, alpha: bool) -> u32 {
        1 << (2 * at.min(15) + usize::from(alpha))
    }

    fn known(value: f32) -> Self {
        Value { known: Some(value), ..Value::default() }
    }

    /// Somewhere from one to the other. One that is never nothing and at one end at most [`NEAR`] times as much as at
    /// the other is a colour of its own, as a blend of two near colours by a vertex colour or a mask, and not light: it
    /// counts as the middle.
    fn between(a: f32, b: f32) -> Self {
        Value::about(a, b, None)
    }

    /// As [`between`](Value::between), and `mean` on the whole, where that is known: then that is the colour.
    fn about(a: f32, b: f32, mean: Option<f32>) -> Self {
        let (least, most) = (a.min(b), a.max(b));
        let mean = mean.map(|mean| mean.clamp(least, most));
        match (least > 0.0 && most <= NEAR * least, mean) {
            (true, Some(mean)) => Value::known(mean),
            (true, None) => Value::known((least + most) / 2.0),
            (false, _) => Value { span: Some((least, most)), mean, ..Value::default() },
        }
    }

    /// What it is on the whole, where that is known.
    fn on_the_whole(&self) -> Option<f32> {
        self.known.filter(|_| self.part.is_none()).or(self.mean)
    }

    /// Just that component.
    fn whole(which: usize) -> Self {
        let mut share = [[0.0; DEGREES]; 2];
        share[0][0] = 1.0;
        Value { part: Some((which, share)), ..Value::default() }
    }

    fn scaled(self, by: f32) -> Self {
        if by == 0.0 {
            return Value::known(0.0);
        }
        if let Some((least, most)) = self.span {
            let mean = self.mean.map(|mean| mean * by);
            return Value { paints: self.paints, ..Value::about(least * by, most * by, mean) };
        }
        Value {
            known: self.known.map(|known| known * by),
            part: self.part.map(|(which, share)| (which, share.map(|row| row.map(|n| n * by)))),
            paints: self.paints,
            ..Value::default()
        }
    }

    fn times(self, other: Value) -> Value {
        let paints = self.paints | other.paints;
        let (a, b) = match (self.known, other.known) {
            (Some(known), _) => {
                return Value { paints: other.paints, ..other.scaled(known) }.with(self);
            }
            (_, Some(known)) => {
                return Value { paints: self.paints, ..self.scaled(known) }.with(other);
            }
            _ => (self, other),
        };
        if let (Some((p, q)), Some((r, s))) = (a.span, b.span) {
            let ends = [p * r, p * s, q * r, q * s];
            let (least, most) = (
                ends.iter().copied().fold(f32::MAX, f32::min),
                ends.iter().copied().fold(f32::MIN, f32::max),
            );
            // (a mask times a colour the vertex shader worked out is on the whole what the mask is)
            let mean = match (a.worked, b.worked) {
                (true, false) => b.mean,
                (false, true) => a.mean,
                _ => a.mean.zip(b.mean).map(|(a, b)| a * b),
            };
            return Value { paints, ..Value::about(least, most, mean) };
        }
        let part = match (a.part, b.part) {
            (None, None) => None,
            (Some((which, share)), None) | (None, Some((which, share))) => {
                let further = |row: [f32; DEGREES]| {
                    let mut to = [0.0; DEGREES];
                    for (i, n) in row.into_iter().enumerate() {
                        to[(i + 1).min(DEGREES - 1)] += n;
                    }
                    to
                };
                Some((which, share.map(further)))
            }
            (Some((first, x)), Some((second, y))) => {
                // A colour times the alpha beside it; a colour times itself stays one. A colour's second row has the
                // alpha in it, an alpha's first row is the alpha and its second what was added to it, which has none.
                let alphas = |which: usize, row: usize| if which == ALPHA { 1 - row } else { row };
                let both = first == ALPHA && second == ALPHA;
                let mut share = [[0.0; DEGREES]; 2];
                for (i, j) in (0..2 * DEGREES).flat_map(|i| (0..2 * DEGREES).map(move |j| (i, j))) {
                    let count = (alphas(first, i / DEGREES) + alphas(second, j / DEGREES)).min(1);
                    let row = if both { 1 - count } else { count };
                    let degree = (i % DEGREES + j % DEGREES).min(DEGREES - 1);
                    share[row][degree] += x[i / DEGREES][i % DEGREES] * y[j / DEGREES][j % DEGREES];
                }
                Some((if first == ALPHA { second } else { first }, share))
            }
        };
        Value { part, paints, ..Value::default() }
    }

    /// The vertex colours of a known factor count too, unless it was nothing.
    fn with(mut self, factor: Value) -> Value {
        if self.known != Some(0.0) {
            self.paints |= factor.paints;
        }
        self
    }

    fn plus(self, other: Value) -> Value {
        match (self, other) {
            (Value { known: Some(a), .. }, Value { known: Some(b), .. }) => {
                Value { known: Some(a + b), paints: Value::summed(self, other), ..Value::default() }
            }
            // A vertex colour added to what is not known is nothing there: it says how much where it multiplies,
            // and where it is added it moves a mask, which most vertices leave as it is
            (Value { known: Some(_), part: None, paints, .. }, b @ Value { span: Some(_), .. })
            | (b @ Value { span: Some(_), .. }, Value { known: Some(_), part: None, paints, .. })
                if paints != 0 =>
            {
                b
            }
            // So too a colour the vertex shader worked out
            (
                Value { span: Some(_), worked: true, .. },
                b @ Value { span: Some(_), worked: false, .. },
            )
            | (
                b @ Value { span: Some(_), worked: false, .. },
                Value { span: Some(_), worked: true, .. },
            ) => b,
            (
                a @ Value { known: Some(by), part: None, .. },
                b @ Value { span: Some((least, most)), mean, .. },
            )
            | (
                b @ Value { span: Some((least, most)), mean, .. },
                a @ Value { known: Some(by), part: None, .. },
            ) => Value {
                paints: Value::summed(a, b),
                ..Value::about(least + by, most + by, mean.map(|mean| mean + by))
            },
            (Value { span: Some((p, q)), .. }, Value { span: Some((r, s)), .. }) => {
                let mean = self.mean.zip(other.mean).map(|(a, b)| a + b);
                Value { paints: self.paints | other.paints, ..Value::about(p + r, q + s, mean) }
            }
            (
                a @ Value { part: Some((which, x)), .. },
                b @ Value { part: Some((other, y)), .. },
            ) => {
                // What the texture's alpha says where it is added to its colour is light of another kind too, as a
                // window's light by night where the alpha says the window is, or a picture of what is around where it
                // says the surface shines. (That light is lost here until surfaces can carry light of their own.)
                let (which, share) = match (which == other, which == ALPHA, other == ALPHA) {
                    (true, ..) => {
                        (which, std::array::from_fn(|k| std::array::from_fn(|i| x[k][i] + y[k][i])))
                    }
                    (false, true, false) => (other, y),
                    (false, ..) => (which, x),
                };
                Value {
                    part: Some((which, share)),
                    paints: a.paints | b.paints,
                    ..Value::default()
                }
            }
            // What is added to the texture's alpha is what it stands on, as in a blend of two colours by that alpha
            (
                a @ Value { part: Some((ALPHA, x)), .. },
                b @ Value { known: Some(base), part: None, .. },
            )
            | (
                b @ Value { known: Some(base), part: None, .. },
                a @ Value { part: Some((ALPHA, x)), .. },
            ) => {
                let mut share = x;
                share[1][0] += base;
                Value {
                    part: Some((ALPHA, share)),
                    paints: a.paints | b.paints,
                    ..Value::default()
                }
            }
            // What is added to the texture's colour is light of another kind
            (a @ Value { part: Some(_), .. }, _) => a,
            (_, b @ Value { part: Some(_), .. }) => b,
            _ => Value::default(),
        }
    }

    /// The vertex colours of a sum of known numbers: what is added to something painted that is not makes it no longer
    /// so many times that colour, as where a vertex's colour says how much of each of some colours there is. Nothing
    /// added changes nothing.
    fn summed(a: Value, b: Value) -> u32 {
        let something = |value: &Value| value.known.is_none_or(|known| known.abs() > LEAST);
        match (something(&a), something(&b)) {
            (true, true) => a.paints & b.paints,
            (true, false) => a.paints,
            (false, true) => b.paints,
            (false, false) => a.paints | b.paints,
        }
    }

    /// One of two, and there is no telling which.
    fn or(self, other: Value) -> Value {
        match (self.part, other.part) {
            (None, None) if self.known.is_some() && self.known == other.known => self,
            (None, None) => Value::default(),
            (Some(_), _) => self,
            (None, _) => other,
        }
    }

    fn map(self, act: impl FnOnce(f32) -> f32) -> Value {
        match self.known {
            Some(known) => Value { known: Some(act(known)), ..self },
            None => Value::default(),
        }
    }
}

/// What a pixel shader makes of the alpha it gives out.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Alpha {
    /// So many times the texture's.
    Texture(f32),
    /// The same all over.
    Even(f32),
}

/// How a pixel shader shows a surface's texture.
#[derive(Debug, Clone, PartialEq)]
pub struct Look {
    /// Where its texture is bound; `None`: the surface has one colour.
    pub texture: Option<usize>,
    /// Which of the values between the shaders says the place on it.
    pub place: Option<Meaning>,
    /// Its share of the light that falls on it, over the texture's colour.
    pub tint: Share,
    /// The light it gives itself, over the texture's colour.
    pub glow: Share,
    pub alpha: Alpha,
    /// The values between the shaders that have the colour of the vertices, and how solid they are.
    pub paint: Option<Meaning>,
    pub paint_alpha: Option<Meaning>,
    /// How much of a picture of what is around it shows, from 0 to 1, where it shows most.
    pub mirrored: f32,
    /// The power of the sharpest highlight that lamps make on it.
    pub power: Option<f32>,
    /// Its texture only says how solid it is, or which way it faces, and nothing of its colour.
    pub shape: bool,
    /// Something else is laid over it, as far as that is solid.
    covered: bool,
    /// How solid it is, as the shader gives it out, is its texture's alpha.
    own_alpha: bool,
    /// Where the colours of its vertices (`paint`) say how much of each of three colours the shader blends, not how
    /// bright it is, as a dye by a mask: its tint with none of them, and with all of red, green or blue alone.
    pub dye: Option<[[f32; 3]; 4]>,
    /// Where the texture's red, green and blue show crossed, as a mask's that say how much of each of three colours
    /// there is: how much of each of them each colour it gives out has (by its share of the light that falls on it).
    pub crossed: Option<[[f32; 3]; 3]>,
}

impl Look {
    /// There is anything of it to see.
    fn shows(&self) -> bool {
        let shares = [self.tint, self.glow].map(|share| [share.plain, share.by_alpha]);
        shares.as_flattened().as_flattened().iter().any(|n| *n != 0.0)
    }
}

/// How much of each colour, where the texture's own alpha is nothing, and how much more where it is full.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Share {
    pub plain: [f32; 3],
    pub by_alpha: [f32; 3],
}

impl Share {
    /// It is nothing but where the texture is solid.
    fn is_layer(&self) -> bool {
        self.plain == [0.0; 3] && self.by_alpha.iter().any(|n| *n > 0.0)
    }
}

/// What a pixel shader is followed with.
#[derive(Clone, Copy)]
struct Given<'a> {
    constants: &'a [[f32; 4]],
    paints: &'a [Paint],
    /// One part of one of the values between the shaders, and what it is.
    part: Option<(Meaning, usize, f32)>,
    /// What every texture has all over that is not the one followed.
    others: Option<f32>,
    /// And what one of them has.
    known: Option<(usize, [f32; 4])>,
    /// What each texture has on the whole, by where it is bound, where that is known.
    means: &'a [Option<[f32; 4]>],
    /// What the red, green and blue of the vertices' colours are taken to be; `None`: full, as they are most.
    dye: Option<[f32; 3]>,
    /// Of the texture followed, only this one of its red, green and blue is; the others are nothing.
    channel: Option<usize>,
}

/// What a pixel shader is followed for.
#[derive(Debug, Clone, Copy, PartialEq)]
enum Followed {
    Nothing,
    /// The texture bound there.
    Texture(usize),
    /// What this step makes, which takes a number to a power.
    Highlight(usize),
}

/// What following one gave.
struct Ran {
    out: [Value; 4],
    /// The place it reads the texture at.
    place: Option<Meaning>,
    /// The steps that take something to a power, and which, if that is known.
    powers: Vec<(usize, Option<f32>)>,
    /// Which of the followed texture's colours, as a bit each, it multiplies with a constant that is nothing.
    zeroed: u32,
}

impl<'a> Given<'a> {
    /// As it is where the first shows of two textures that go over into each other.
    fn new(
        code: &Code,
        constants: &'a [[f32; 4]],
        paints: &'a [Paint],
        means: &'a [Option<[f32; 4]>],
    ) -> Self {
        let part = code.mix.map(|mix| (mix.by, mix.part, 0.0));
        Given {
            constants,
            paints,
            part,
            others: None,
            known: None,
            means,
            dye: None,
            channel: None,
        }
    }
}

/// Finds two textures of which one goes over into the other, by trying what is left of each at both ends.
fn mix(code: &Code) -> Option<Mix> {
    // (any that nothing comes out even with)
    const SOME: [[f32; 4]; 256] = [[0.37; 4]; 256];
    if !code.pixel || code.flat.len() < 2 {
        return None;
    }
    let mut flat = code.flat.clone();
    flat.sort_unstable();
    let sources = code.steps.iter().flat_map(|step| &step.sources);
    let alone = sources.filter(|source| {
        matches!(source.kind, register::INPUT | register::ADDRESS)
            && source.from.iter().all(|part| *part == source.from[0])
    });
    let mut numbers: Vec<(Meaning, usize)> =
        alone.filter_map(|one| Some((code.meaning(one.kind, one.number)?, one.from[0]))).collect();
    numbers.sort_unstable();
    numbers.dedup();
    numbers.into_iter().find_map(|(by, part)| {
        let seen = |texture: usize, at: f32| {
            // (another texture may say where it goes faster and where slower: in the middle, then)
            let (part, others) = (Some((by, part, at)), Some(0.5));
            let given = Given {
                constants: &SOME,
                paints: &[],
                part,
                others,
                known: None,
                means: &[],
                dye: None,
                channel: None,
            };
            shown(code, given, Some(texture)).filter(|look| look.shows())
        };
        let goes = |from: f32| {
            flat.iter().find_map(|texture| {
                seen(*texture, 1.0 - from).is_none().then(|| seen(*texture, from)).flatten()
            })
        };
        let (first, second) = (goes(0.0)?, goes(1.0)?);
        (first.place == second.place).then_some(Mix { texture: second.texture?, by, part })
    })
}

/// Puts together what a pixel shader does, with the constants it is used with and the vertex colours it is given.
/// `None`: there is no telling.
/// `means` are what each texture has on the whole, by where it is bound, where that is known; `traits` are its own.
pub fn look(
    code: &Code,
    constants: &[[f32; 4]],
    paints: &[Paint],
    means: &[Option<[f32; 4]>],
    traits: &Traits,
) -> Option<Look> {
    if !code.pixel {
        return None;
    }
    let given = Given::new(code, constants, paints, means);
    let mut bound: Vec<usize> = code.flat.clone();
    bound.sort_unstable();
    // Of the textures it shows, the surface's own is one whose place on the surface comes straight from the vertices,
    // not one whose place is worked out (fine detail laid over it many times, a shadow, a reflection), best one that
    // adds anything to see, and of those best the one whose alpha says how solid the surface is (and not a map of how
    // much light reaches each part of it, read at the same place)
    let textured: Vec<Look> =
        bound.iter().filter_map(|sampler| shown(code, given, Some(*sampler))).collect();
    let rank = |look: &Look| (look.place.is_some(), look.shows(), look.own_alpha);
    let best = textured.iter().map(rank).max();
    // and of those alike, best one whose colours it shows as they are, not crossed as a mask's (each one looked at is
    // the shader run three times more, so only until one is found)
    let alike = textured.into_iter().filter(|look| best == Some(rank(look)));
    let (mut textured, mut first_crossed) = (None, None);
    for mut one in alike {
        if !crossed(code, given, &mut one) {
            textured = Some(one);
            break;
        }
        first_crossed.get_or_insert(one);
    }
    let textured = textured.or(first_crossed);
    let shaped = || bound.iter().find_map(|sampler| shape(code, given, *sampler));
    let mut found = textured.or_else(shaped).or_else(|| shown(code, given, None))?;
    found.mirrored = mirrored(code, constants, traits.mirrored_by);
    // (worked out of the one chosen only: each dye is the shader run once more)
    if found.paint.is_some() && found.texture.is_some() && found.crossed.is_none() {
        found.dye = dyes(code, given, found.texture, &found);
    }
    Some(found)
}

/// The numbers among its constants that make all it shows of a texture brighter or darker alike, by constant and part.
/// `None`: it shows no texture.
pub fn scales(
    code: &Code,
    constants: &[[f32; 4]],
    paints: &[Paint],
    means: &[Option<[f32; 4]>],
) -> Option<Vec<(usize, usize)>> {
    let texture = look(code, constants, paints, means, &Traits::default())?.texture?;
    let mut changed = constants.to_vec();
    let mut numbers = Vec::new();
    for number in code.reads.iter().copied().filter(|number| *number < constants.len()) {
        for part in 0..4 {
            let mut with = |value: f32| {
                changed[number][part] = value;
                let look = shown(code, Given::new(code, &changed, paints, means), Some(texture))?;
                let shares = [look.tint, look.glow].map(|share| [share.plain, share.by_alpha]);
                Some(shares.as_flattened().as_flattened().to_vec())
            };
            if let (Some(one), Some(two)) = (with(1.0), with(2.0)) {
                let twice = |(a, b): (&f32, &f32)| (b - 2.0 * a).abs() <= 1e-3 * b.abs();
                // (of a texture in two colours or three: in one, a tint does the same)
                if one.iter().filter(|n| **n != 0.0).count() > 1 && one.iter().zip(&two).all(twice)
                {
                    numbers.push((number, part));
                }
            }
            changed[number][part] = constants[number][part];
        }
    }
    Some(numbers)
}

/// What a pixel shader does with textures that are not seen themselves. It is the same for all constants that are
/// [alike](alike).
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Traits {
    /// Where the one is bound that says which way the surface leans,
    pub bumps: Option<usize>,
    /// and how it says that: where it keeps its red, as the shader reads it.
    pub leans: Leans,
    /// What says where surroundings are mirrored in it.
    pub mirrored_by: Option<(usize, Says)>,
    /// And where there are highlights of lamps.
    pub lit_by: Option<(usize, Says)>,
    /// The one whose red says to which power those are taken, and that where it is nothing and where it is full.
    pub powers: Option<(usize, [f32; 2])>,
}

/// What of the constants that a shader reads decides its [`Traits`]: what is nothing, what leaves a number as it is, and
/// what is less than nothing.
pub fn alike(number: f32) -> u64 {
    match number {
        0.0 => 0,
        1.0 => 1,
        less if less < 0.0 => 2,
        _ => 3,
    }
}

/// What is taken to this or less is a curve, or how much more is mirrored from the side.
const HIGHLIGHT: f32 = 5.0;

/// The power of the sharpest highlight, and the step that makes it.
fn sharpest(powers: &[(usize, Option<f32>)]) -> Option<(usize, f32)> {
    let known = powers.iter().filter_map(|(step, power)| Some((*step, (*power)?)));
    known.filter(|(_, power)| *power > HIGHLIGHT).max_by(|a, b| a.1.total_cmp(&b.1))
}

impl Traits {
    pub fn of(code: &Code, constants: &[[f32; 4]]) -> Self {
        let mut found = Traits::default();
        if !code.pixel {
            return found;
        }
        let given = Given::new(code, constants, &[], &[]);
        if let Some((at, leans)) = bumps(code, constants) {
            (found.bumps, found.leans) = (Some(at), leans);
        }
        let mut flat = code.flat.clone();
        flat.sort_unstable();
        flat.dedup();
        let base = flat.iter().copied().find(|at| shown(code, given, Some(*at)).is_some());
        let by = |followed| says_where(code, given, followed, &flat, base);
        found.mirrored_by = code.around.iter().find_map(|at| by(Followed::Texture(*at)));
        let powers =
            |given| run(code, given, Followed::Nothing).map_or(Vec::new(), |ran| ran.powers);
        if let Some((step, _)) = sharpest(&powers(given)) {
            found.lit_by = by(Followed::Highlight(step));
            return found;
        }
        for at in flat.iter().copied() {
            let with =
                |red: f32| powers(Given { known: Some((at, [red, 0.0, 0.0, 0.0])), ..given });
            let Some((step, most)) = sharpest(&with(1.0)) else { continue };
            let least = with(0.0).into_iter().find(|(one, _)| *one == step);
            if let Some((_, Some(least))) = least
                && least < most
            {
                found.powers = Some((at, [least.max(0.0), most]));
                found.lit_by = by(Followed::Highlight(step));
                break;
            }
        }
        found
    }
}

/// Which texture says where there is anything of what is followed, if one does. `base` is the one that gives the surface
/// its colour.
fn says_where(
    code: &Code,
    given: Given,
    followed: Followed,
    flat: &[usize],
    base: Option<usize>,
) -> Option<(usize, Says)> {
    const NONE: f32 = 1e-3;
    let with = |at: usize, color: f32, alpha: f32| {
        let given = Given { known: Some((at, [color, color, color, alpha])), ..given };
        let out = run(code, given, followed).map_or([Value::default(); 4], |ran| ran.out);
        let parts = out[..3].iter().filter_map(|value| value.part);
        let each = parts.map(|(_, share)| share.as_flattened().iter().map(|n| n.abs()).sum());
        each.fold(0.0_f32, f32::max)
    };
    let others = || flat.iter().copied().filter(|at| Followed::Texture(*at) != followed);
    let by_alpha = others().find_map(|at| {
        let (full, empty) = (with(at, 1.0, 1.0), with(at, 1.0, 0.0));
        match (full > LEAST, empty > LEAST) {
            (true, _) if empty <= NONE * full => Some((at, Says::Alpha)),
            (_, true) if full <= NONE * empty => Some((at, Says::AlphaLess)),
            _ => None,
        }
    });
    let mut by_color = others().filter(|at| Some(*at) != base);
    by_alpha.or_else(|| {
        let dark = |at: &usize| {
            let full = with(*at, 1.0, 1.0);
            full > LEAST && with(*at, 0.0, 1.0) <= NONE * full
        };
        by_color.find(dark).map(|at| (at, Says::Color))
    })
}

/// Finds a texture that says which way the surface leans: its red and green go from -1 to 1 in place of from 0 to 1, and
/// then are turned into a way in the world, or are put together with one. And where it keeps its red.
fn bumps(code: &Code, constants: &[[f32; 4]]) -> Option<(usize, Leans)> {
    leaning(code, constants, None)
}

/// The same of a surface that moves where it reads the picture behind it by such a texture, among those of `movers`
/// (a bit for each sampler): what is seen through it bends by how it leans, though that is turned into no way. And
/// whether its red is in its alpha.
pub fn bends_by(code: &Code, constants: &[[f32; 4]], movers: u32) -> Option<(usize, bool)> {
    let found = leaning(code, constants, Some(movers));
    found.map(|(at, leans)| (at, matches!(leans, Leans::RedInAlpha | Leans::RedByAlpha)))
}

fn leaning(code: &Code, constants: &[[f32; 4]], movers: Option<u32>) -> Option<(usize, Leans)> {
    /// So many times a part of a texture, and so much more.
    type Line = Option<(usize, usize, f32, f32)>;
    /// In place of a part: its red times its alpha.
    const RED_BY_ALPHA: usize = 4;
    let mut lines: HashMap<(u32, usize), [Line; 4]> = HashMap::new();
    // Where there is something in a register of a texture that was taken to -1 to 1
    let mut held: HashMap<(u32, usize), [Option<usize>; 4]> = HashMap::new();
    let mut whole: HashMap<usize, [bool; 2]> = HashMap::new();
    let mut by_alpha = HashMap::new();
    let mut turned = HashSet::new();
    // Those read where the vertices say, as they say
    let mut laid = HashSet::new();
    for step in code.steps.iter().filter(|step| step.kind != u32::MAX) {
        if matches!(step.op, op::TEX | op::TEXLDD | op::TEXLDL)
            && let [at, sampler, ..] = step.sources[..]
            && matches!(at.kind, register::INPUT | register::ADDRESS)
        {
            laid.insert(sampler.number);
        }
        let constant = |source: &Source, i: usize| {
            let value = code.own.get(&source.number).or_else(|| constants.get(source.number))?;
            let value = value[source.from[i]];
            (source.kind == register::CONSTANT && !source.odd && !source.absolute)
                .then_some(if source.negative { -value } else { value })
        };
        let line = |source: &Source, i: usize| -> Line {
            let found = lines.get(&(source.kind, source.number))?[source.from[i]];
            let (at, part, by, more) = found.filter(|_| !source.odd && !source.absolute)?;
            let sign = if source.negative { -1.0 } else { 1.0 };
            Some((at, part, by * sign, more * sign))
        };
        let plus = |a: Line, b: Line| match (a, b) {
            (Some((at, part, x, y)), Some((other, same, z, w))) if (at, part) == (other, same) => {
                Some((at, part, x + z, y + w))
            }
            _ => None,
        };
        let more = |line: Line, by: f32| line.map(|(at, part, x, y)| (at, part, x, y + by));
        let times = |line: Line, by: f32| line.map(|(at, part, x, y)| (at, part, x * by, y * by));
        let product = |i: usize| {
            let (a, b) = (step.sources.first()?, step.sources.get(1)?);
            let other = || times(line(b, i), constant(a, i)?);
            // (one may keep its red in its alpha and leave the red full, or the other way round: its red times its
            // alpha is the red either way)
            let red = || match (line(a, i)?, line(b, i)?) {
                ((at, 0, x, 0.0), (other, ALPHA, y, 0.0))
                | ((at, ALPHA, x, 0.0), (other, 0, y, 0.0))
                    if at == other =>
                {
                    Some((at, RED_BY_ALPHA, x * y, 0.0))
                }
                _ => None,
            };
            constant(b, i).and_then(|by| times(line(a, i), by)).or_else(other).or_else(red)
        };
        let sum = |a: Line, (n, i): (usize, usize), sign: f32| {
            let b = step.sources.get(n)?;
            let both = || plus(a, times(line(b, i), sign));
            constant(b, i).and_then(|by| more(a, by * sign)).or_else(both)
        };
        let of = |n: usize, i: usize| step.sources.get(n).and_then(|source| line(source, i));
        let value = |i: usize| match step.op {
            op::TEX | op::TEXLDD | op::TEXLDL => {
                let from = step.sources.get(1)?;
                code.flat.contains(&from.number).then_some((from.number, from.from[i], 1.0, 0.0))
            }
            op::MOV => of(0, i),
            op::ADD => sum(of(0, i), (1, i), 1.0).or_else(|| sum(of(1, i), (0, i), 1.0)),
            op::SUB => sum(of(0, i), (1, i), -1.0),
            op::MUL => product(i),
            op::MAD => sum(product(i), (2, i), 1.0),
            _ => None,
        };
        let made: [Line; 4] = std::array::from_fn(value);
        let holds = |source: &Source, i: usize| {
            held.get(&(source.kind, source.number)).and_then(|held| held[source.from[i]])
        };
        let sees = |source: &Source| (0..3).find_map(|i| holds(source, i));
        let across =
            matches!(step.op, op::DP3 | op::DP4 | op::NRM | op::DP2ADD | op::M4X4..=op::M3X2);
        let by_way = matches!(step.op, op::MUL | op::MAD)
            && step.sources[..step.sources.len().min(2)]
                .iter()
                .any(|source| matches!(source.kind, register::INPUT | register::ADDRESS));
        if across || by_way {
            turned.extend(step.sources.iter().filter_map(sees));
        }
        let holding: [Option<usize>; 4] = std::array::from_fn(|i| match made[i] {
            Some((at, part, by, more))
                if step.mask[i] && by != 0.0 && (more / by + 0.5).abs() < 0.02 =>
            {
                // (an alpha that is taken so is the red, kept there)
                match part {
                    ALPHA => by_alpha.insert(at, Leans::RedInAlpha),
                    RED_BY_ALPHA => by_alpha.insert(at, Leans::RedByAlpha),
                    _ => None,
                };
                let part = if matches!(part, ALPHA | RED_BY_ALPHA) { 0 } else { part };
                if let Some(known) = whole.entry(at).or_default().get_mut(part) {
                    *known = true;
                }
                Some(at)
            }
            _ if across => step.sources.iter().find_map(sees),
            _ => step.sources.iter().find_map(|source| holds(source, i)),
        });
        let to = (step.kind, step.number);
        let (line, hold) = (lines.entry(to).or_default(), held.entry(to).or_default());
        for i in (0..4).filter(|i| step.mask[*i]) {
            (line[i], hold[i]) = (made[i], holding[i]);
        }
    }
    let used = |at: &usize| match movers {
        Some(bits) => bits >> (at & 31) & 1 != 0,
        None => turned.contains(at),
    };
    let found = whole.into_iter().filter(|(at, both)| *both == [true; 2] && used(at));
    // Only one laid on the surface, best as the vertices say: one read somewhere worked out otherwise, as a noise by
    // where in the picture it is, says nothing of the surface
    let on_it = code.laid();
    let found = found.map(|(at, _)| at).filter(|at| on_it.contains(at));
    let at = found.min_by_key(|at| (!laid.contains(at), *at))?;
    Some((at, by_alpha.get(&at).copied().unwrap_or_default()))
}

/// How much of a picture of what is around a shader adds to what it shows, where that is most. `by` says where it is.
fn mirrored(code: &Code, constants: &[[f32; 4]], by: Option<(usize, Says)>) -> f32 {
    // Where something unknown has a say in it, that is mostly a texture which is dark in most places
    const PARTLY: f32 = 0.4;
    let most = |share: Share| {
        (0..3).map(|i| share.plain[i].max(share.plain[i] + share.by_alpha[i])).fold(0.0, f32::max)
    };
    let known = by.map(|(at, says)| match says {
        Says::AlphaLess => (at, [1.0, 1.0, 1.0, 0.0]),
        Says::Alpha | Says::Color | Says::Through => (at, [1.0; 4]),
    });
    let given = Given { known, ..Given::new(code, constants, &[], &[]) };
    let looks = code.around.iter().filter_map(|at| shown(code, given, Some(*at)));
    let each = looks.map(|look| most(look.glow).max(most(look.tint) * PARTLY));
    each.fold(0.0, f32::max).min(1.0)
}

/// A second texture that the same draw lays over the one in `under`, as solid as its own alpha says.
pub fn layer(
    code: &Code,
    constants: &[[f32; 4]],
    paints: &[Paint],
    means: &[Option<[f32; 4]>],
    under: &Look,
) -> Option<Look> {
    if !under.covered {
        return None;
    }
    let others = code.flat.iter().filter(|sampler| Some(**sampler) != under.texture);
    let given = Given::new(code, constants, paints, means);
    let mut looks = others.filter_map(|sampler| shown(code, given, Some(*sampler)));
    let solid = |share: Share| Share { plain: share.by_alpha, by_alpha: [0.0; 3] };
    looks
        .find(|look| look.place.is_some() && look.tint.is_layer() && look.glow == Share::default())
        .map(|look| Look { tint: solid(look.tint), alpha: Alpha::Texture(1.0), ..look })
}

/// One that gets only its shape from a texture, as smoke does that is drawn with a light and a side: lit matter in the
/// colour of its vertices.
fn shape(code: &Code, given: Given, texture: usize) -> Option<Look> {
    let paints = given.paints;
    if code.shows(texture, false) {
        return None;
    }
    let Ran { out, place, powers, .. } = run(code, given, Followed::Texture(texture))?;
    let Value { part: Some((ALPHA, _)), .. } = out[3] else { return None };
    // (how the light falls on it cannot be told, so its colour is any that is read at all)
    let read = |paint: &&Paint| {
        let mut sources = code.steps.iter().flat_map(|step| &step.sources);
        sources.any(|source| code.meaning(source.kind, source.number) == Some(paint.meaning))
    };
    Some(Look {
        texture: Some(texture),
        place,
        tint: Share { plain: [1.0; 3], by_alpha: [0.0; 3] },
        glow: Share::default(),
        alpha: solid(out[3]),
        paint: paints.iter().filter(|paint| paint.color).find(read).map(|paint| paint.meaning),
        paint_alpha: first(paints, out[3].paints, true),
        mirrored: 0.0,
        power: sharpest(&powers).map(|(_, power)| power),
        shape: true,
        covered: false,
        own_alpha: true,
        dye: None,
        crossed: None,
    })
}

/// What a shader gives out, as far as it can be told.
fn run(code: &Code, given: Given, followed: Followed) -> Option<Ran> {
    run_to(code, given, followed, (register::PIXEL_OUT, 0))
}

/// What a shader gives out in that register, as far as it can be told.
fn run_to(code: &Code, given: Given, followed: Followed, to: (u32, usize)) -> Option<Ran> {
    walk(code, given, followed, to, &mut |_, _| {})
}

/// As [`run_to`], and shows `seen` what each step makes, by its number.
fn walk(
    code: &Code,
    Given { constants, paints, part, others, known, means, dye, channel }: Given,
    followed: Followed,
    to: (u32, usize),
    seen: &mut dyn FnMut(usize, &[Value; 4]),
) -> Option<Ran> {
    let mut powers = Vec::new();
    // (few registers, each looked up for every part read: a list is quicker to look through than a map is to hash)
    let mut registers: Vec<((u32, usize), [Value; 4])> = Vec::with_capacity(16);
    fn held(registers: &[((u32, usize), [Value; 4])], at: (u32, usize)) -> Option<&[Value; 4]> {
        registers.iter().find(|(of, _)| *of == at).map(|(_, values)| values)
    }
    // (and its own constants, as few)
    let own: Vec<(usize, [f32; 4])> = code.own.iter().map(|(at, row)| (*at, *row)).collect();
    let mut place = None;
    let mut depth = 0;
    let mut zeroed = 0;
    for (number, step) in code.steps.iter().enumerate() {
        match step.op {
            // (what a loop does may be done or not, as in a branch: how often cannot be told)
            op::IF | op::IFC | op::LOOP | op::REP => depth += 1,
            op::ENDIF | op::ENDLOOP | op::ENDREP => depth -= 1,
            op::ELSE | op::TEXKILL => {}
            op::CALL | op::CALLNZ => return None,
            _ => {}
        }
        if step.kind == u32::MAX {
            continue;
        }
        let read = |source: &Source, i: usize| -> Value {
            let i = source.from[i];
            let value = match source.kind {
                _ if source.odd => Value::default(),
                register::CONSTANT => {
                    let own = own.iter().find(|(at, _)| *at == source.number).map(|(_, row)| row);
                    let value = own.or_else(|| constants.get(source.number));
                    value.map_or(Value::default(), |value| Value::known(value[i]))
                }
                register::INPUT | register::ADDRESS => {
                    let meaning = code.meaning(source.kind, source.number);
                    let told = part.filter(|(by, part, _)| Some(*by) == meaning && *part == i);
                    let at = paints.iter().position(|paint| Some(paint.meaning) == meaning);
                    let has =
                        |at: &usize| if i == 3 { paints[*at].alpha } else { paints[*at].color };
                    match (told, at.filter(has)) {
                        (Some((.., told)), _) => Value::known(told),
                        (None, Some(at)) => Value {
                            known: Some(if i < 3 { dye.map_or(1.0, |dye| dye[i]) } else { 1.0 }),
                            paints: Value::paint(at, i == 3),
                            ..Value::default()
                        },
                        // A colour the vertex shader worked out is still a colour, from nothing to full
                        (None, None) if matches!(meaning, Some((COLOR, _))) => {
                            Value { worked: true, ..Value::between(0.0, 1.0) }
                        }
                        (None, None) => Value::default(),
                    }
                }
                kind => held(&registers, (kind, source.number)).map_or(Value::default(), |r| r[i]),
            };
            let value = match (source.absolute, value.span) {
                (true, Some((least, most))) if most <= 0.0 => {
                    Value::about(-most, -least, value.mean.map(|mean| -mean))
                }
                (true, Some((least, most))) if least < 0.0 => Value::between(0.0, most.max(-least)),
                (true, _) => Value { known: value.known.map(f32::abs), ..value },
                (false, _) => value,
            };
            if source.negative { value.scaled(-1.0) } else { value }
        };
        let of = |n: usize, i: usize| step.sources.get(n).map_or(Value::default(), |s| read(s, i));
        let dot = |count: usize| {
            let parts = (0..count).map(|i| of(0, i).times(of(1, i)));
            let known: Option<f32> = parts.map(|part| part.known).sum();
            known.map_or(Value::default(), Value::known)
        };
        // (whether the second colour of a blend is something, in any of its parts: one without blue is no nothing)
        let from_something = step.op == op::LRP
            && (0..4).any(|i| of(2, i).known.is_some_and(|from| from.abs() > LEAST));
        let value = |i: usize| match step.op {
            op::MOV => of(0, i),
            op::ADD => of(0, i).plus(of(1, i)),
            op::SUB => of(0, i).plus(of(1, i).scaled(-1.0)),
            op::MUL => of(0, i).times(of(1, i)),
            op::MAD => of(0, i).times(of(1, i)).plus(of(2, i)),
            op::LRP => {
                let (weight, to, from) = (of(0, i), of(1, i), of(2, i));
                // A blend by a mask is on the whole the blend by what the mask is on the whole
                let weight = match weight.on_the_whole() {
                    Some(mean) => Value { known: Some(mean), span: None, mean: None, ..weight },
                    None => weight,
                };
                let rest = weight.scaled(-1.0).plus(Value::known(1.0));
                let mut blend = match weight.known {
                    Some(_) => weight.times(to).plus(rest.times(from)),
                    // a + w(b - a), with w not known
                    None => weight.times(to.plus(from.scaled(-1.0))).plus(from),
                };
                // A vertex colour that says how much of one known colour there is beside another is no colour of its
                // own: the blend is not so many times it, unless it is from nothing
                if from.known.is_some() && from_something {
                    blend.paints &= !(weight.paints & !(to.paints | from.paints));
                }
                blend
            }
            op::DP3 => dot(3),
            op::DP4 => dot(4),
            op::RCP => of(0, i).map(|x| 1.0 / x),
            op::RSQ => of(0, i).map(|x| 1.0 / x.abs().sqrt()),
            op::EXP => of(0, i).map(f32::exp2),
            op::LOG => of(0, i).map(|x| x.abs().log2()),
            op::FRC => of(0, i).map(|x| x - x.floor()),
            op::ABS => match of(0, i) {
                part @ Value { part: Some(_), .. } => part,
                other => other.map(f32::abs),
            },
            op::POW if followed == Followed::Highlight(number) => Value::whole(0),
            // A curve over the texture's colours is still the texture
            op::POW => match (of(0, i), of(1, i).known) {
                (part @ Value { part: Some(_), .. }, _) => part,
                (value, Some(power)) => value.map(|x| x.abs().powf(power)),
                _ => Value::default(),
            },
            op::MIN | op::MAX => match (of(0, i), of(1, i)) {
                (Value { known: Some(a), .. }, Value { known: Some(b), .. }) => {
                    Value::known(if step.op == op::MIN { a.min(b) } else { a.max(b) })
                }
                (a, b) => a.or(b),
            },
            op::CMP => match of(0, i).known {
                Some(which) => of(if which >= 0.0 { 1 } else { 2 }, i),
                None => of(1, i).or(of(2, i)),
            },
            op::CND => match of(0, i).known {
                Some(which) => of(if which > 0.5 { 1 } else { 2 }, i),
                None => of(1, i).or(of(2, i)),
            },
            op::TEX | op::TEXLDD | op::TEXLDL => {
                let from = step.sources.get(1).map(|source| source.number);
                let Some(from) = from else { return Value::default() };
                let which = step.sources[1].from[i];
                if Followed::Texture(from) == followed {
                    return match channel {
                        Some(only) if which != only && which < ALPHA => Value::known(0.0),
                        _ => Value::whole(which),
                    };
                }
                let known = known.filter(|(at, _)| *at == from).map(|(_, all)| all[which]);
                // (one not known is still a texture: from nothing to full, and what it has on the whole, if that is
                // known)
                let mean = means.get(from).copied().flatten().map(|mean| mean[which]);
                known.or(others).map_or(Value::about(0.0, 1.0, mean), Value::known)
            }
            _ => Value::default(),
        };
        // (only the parts it writes: no other is kept, nor looked at)
        let mut values: [Value; 4] =
            std::array::from_fn(|i| if step.mask[i] { value(i) } else { Value::default() });
        // A colour of the texture times a constant that is nothing: the shader shows none of that colour
        if matches!(step.op, op::MUL | op::MAD) {
            for i in (0..4).filter(|i| step.mask[*i]) {
                let (a, b) = (of(0, i), of(1, i));
                for (part, factor) in [(a, b), (b, a)] {
                    if let (Some((which, _)), Some(0.0)) = (part.part, factor.known)
                        && which < ALPHA
                    {
                        zeroed |= 1 << which;
                    }
                }
            }
        }
        if step.op == op::POW {
            powers.push((number, of(1, 0).known));
        }
        if step.clamped {
            let clamp = |x: f32| x.clamp(0.0, 1.0);
            values = values.map(|v| match v.span {
                Some((least, most)) => {
                    let (least, most, mean) = (clamp(least), clamp(most), v.mean.map(clamp));
                    Value { paints: v.paints, ..Value::about(least, most, mean) }
                }
                None => Value { known: v.known.map(clamp), ..v },
            });
        }
        if step.op == op::TEX
            && place.is_none()
            && let [at, sampler, ..] = step.sources[..]
            && Followed::Texture(sampler.number) == followed
            && at.from[..2] == [0, 1]
        {
            place = code.meaning(at.kind, at.number);
        }
        seen(number, &values);
        let at = (step.kind, step.number);
        let held = match registers.iter().position(|(of, _)| *of == at) {
            Some(found) => &mut registers[found].1,
            None => {
                registers.push((at, Default::default()));
                &mut registers.last_mut().expect("just pushed").1
            }
        };
        for i in (0..4).filter(|i| step.mask[*i]) {
            held[i] = if depth > 0 { values[i].or(held[i]) } else { values[i] };
        }
    }

    Some(Ran { out: *held(&registers, to)?, place, powers, zeroed })
}

/// How many times as small a number counts as none.
const LEAST: f32 = 1e-6;

fn solid(alpha: Value) -> Alpha {
    match alpha {
        Value { part: Some((ALPHA, share)), .. } => {
            let every = (0..DEGREES).map(|degree| share[0][degree]);
            Alpha::Texture(every.into_iter().find(|n| *n > LEAST).unwrap_or(1.0))
        }
        Value { known: Some(known), .. } => Alpha::Even(known),
        _ => Alpha::Texture(1.0),
    }
}

fn shown(code: &Code, given: Given, texture: Option<usize>) -> Option<Look> {
    let paints = given.paints;
    let followed = texture.map_or(Followed::Nothing, Followed::Texture);
    let Ran { out, place, powers, zeroed } = run(code, given, followed)?;
    let mut look = Look {
        texture,
        place,
        tint: Share::default(),
        glow: Share::default(),
        alpha: solid(out[3]),
        paint: None,
        paint_alpha: None,
        mirrored: 0.0,
        power: sharpest(&powers).map(|(_, power)| power),
        shape: false,
        covered: false,
        own_alpha: texture.is_some() && matches!(out[3].part, Some((ALPHA, _))),
        dye: None,
        crossed: None,
    };
    // A texture whose every colour it multiplies with nothing, and whose alpha says where the surface is, makes it
    // black there, whatever light or fog is added after
    let colour = |value: &Value| matches!(value.part, Some((which, _)) if which < ALPHA);
    // (only where none of its colours is left: a pure colour leaves some of them out, and a shader may also multiply
    // its texture with a tint of nothing it adds nothing of, as a glow it does not have)
    if look.own_alpha && zeroed & 0b111 == 0b111 && !out[..3].iter().any(colour) {
        look.paint_alpha = first(paints, out[3].paints, true);
        return Some(look);
    }
    let mut seen = false;
    for (i, value) in out[..3].iter().enumerate() {
        match (texture, value) {
            (Some(_), Value { part: Some((which, share)), .. }) if *which < 3 => {
                seen = true;
                // Something to see, either where the texture's alpha is nothing or where it is full
                let both = |degree: usize| {
                    let (plain, by_alpha) = (share[0][degree], share[1][degree]);
                    let near = |n: f32| if n.abs() > LEAST { n } else { 0.0 };
                    let (plain, by_alpha) = (near(plain), near(by_alpha));
                    (plain > 0.0 || plain + by_alpha > 0.0).then_some((plain, by_alpha))
                };
                if let Some((plain, by_alpha)) = both(0) {
                    (look.glow.plain[i], look.glow.by_alpha[i]) = (plain, by_alpha);
                }
                let any = |degree: &usize| share.iter().any(|row| row[*degree].abs() > LEAST);
                if let Some(degree) = (1..DEGREES).find(any)
                    && let Some((plain, by_alpha)) = both(degree)
                {
                    (look.tint.plain[i], look.tint.by_alpha[i]) = (plain, by_alpha);
                    look.covered |= share[0].get(degree + 1).is_some_and(|n| *n < -LEAST);
                }
            }
            (None, Value { known: Some(known), .. }) => {
                seen = true;
                look.glow.plain[i] = known.max(0.0);
            }
            // (a colour it makes nothing of, as a tint of pure blue makes of red, or a dye that leaves a colour out: the
            // texture's is nothing there; with one of the texture's colours alone, what does not have it has nothing
            // of it)
            (Some(_), Value { known: Some(known), .. })
                if known.abs() <= LEAST || given.channel.is_some() => {}
            // (and so where it adds something else to that nothing, as what is around mirrored in it: that is no
            // colour of the surface's own)
            (Some(_), Value { known: None, part: None, .. }) if zeroed & 1 << i != 0 => {}
            (Some(_), _) => return None,
            (None, _) => return None,
        }
    }
    if !seen {
        return None;
    }
    let colors = out[..3].iter().fold(0, |all, value| all | value.paints);
    look.paint = first(paints, colors, false);
    // A flame's colour may have its alpha in it already. Where its alpha cannot be told, it is likely beside the colour
    let told = out[3].known.is_some() || out[3].part.is_some();
    let own = look.paint.filter(|_| !told);
    look.paint_alpha = first(paints, out[3].paints, true).or(first(paints, colors, true)).or(own);
    Some(look)
}

/// Where a vertex shader makes the colour its vertices are given over into another, as from a mask whose red, green
/// and blue say how much of each of three colours there is: what it gives out as `meaning` where those are nothing, and
/// where each of them is full alone (best of the steps [`Code::slice_to`] leaves). `None`: where it gives them out as
/// they are, or each so many times as it is, or where that cannot be told.
pub fn vertex_dye(code: &Code, constants: &[[f32; 4]], meaning: Meaning) -> Option<[[f32; 3]; 4]> {
    let to = code.output_of(meaning).filter(|_| !code.pixel)?;
    let paints = [Paint { meaning: (COLOR, 0), color: true, alpha: true }];
    let made = |dye: [f32; 3]| -> Option<[f32; 3]> {
        let given = Given { dye: Some(dye), ..Given::new(code, constants, &paints, &[]) };
        let ran = run_to(code, given, Followed::Nothing, to)?;
        let known = |value: &Value| value.known.filter(|_| value.part.is_none());
        Some([known(&ran.out[0])?, known(&ran.out[1])?, known(&ran.out[2])?])
    };
    let corners =
        [made([0.0; 3])?, made([1.0, 0.0, 0.0])?, made([0.0, 1.0, 0.0])?, made([0.0, 0.0, 1.0])?];
    let none = |n: &f32| n.abs() <= 0.01;
    let plain = corners[0].iter().all(none)
        && (1..4).all(|at| (0..3).all(|i| i + 1 == at || none(&corners[at][i])));
    (!plain).then_some(corners)
}

/// The alpha a vertex shader gives out as `meaning` where it is the same for every vertex: made from its constants
/// alone, as a material's own see-through is that the engine hands the vertex shader. `None`: it is made from what each
/// vertex has, or cannot be told.
pub fn vertex_alpha(code: &Code, constants: &[[f32; 4]], meaning: Meaning) -> Option<f32> {
    let to = code.output_of(meaning).filter(|_| !code.pixel)?;
    let ran = run_to(code, Given::new(code, constants, &[], &[]), Followed::Nothing, to)?;
    let alpha = &ran.out[3];
    alpha.known.filter(|_| alpha.part.is_none())
}

/// What a clear surface's shader makes of how deep what is seen through it lies there.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Fade {
    /// Its own colour where that is deepest, on the curve the shader gives out on.
    pub color: [f32; 3],
    /// How deep half of what is behind is still seen through it, in the units the shader measures that in: those of
    /// the world, where its camera is not scaled.
    pub half: f32,
}

/// The number of a constant no game has: what a step is held at while a shader is followed.
const HELD: usize = 1 << 20;

/// The least share of the way to all its own colour a surface can be half seen through at.
const SHALLOWEST: f32 = 0.05;

/// How a shader fades what is seen through it by how deep that lies, as the face of water does: the game draws what is
/// behind first, and the shader reads how far that is at its own pixel from the picture at `sampler`. The weight is
/// the first number made from that which is clamped, so many times it and so much more (constants): from nothing to
/// all, as the depth grows. With the weight held at nothing and at all, the first colour that comes out known both
/// times and differs is its own, where deep; and how its alpha grows says how deep it hides half of what is behind.
/// `None`: where it does not, or that cannot be told.
pub fn fades(
    code: &Code,
    constants: &[[f32; 4]],
    paints: &[Paint],
    sampler: usize,
) -> Option<Fade> {
    let (at, scale, bias) = weight(code, constants, sampler)?;
    // (deeper is more of its own)
    if !(scale.is_finite() && scale > 0.0) {
        return None;
    }
    let given = Given::new(code, constants, paints, &[]);
    let known = |value: &Value| value.known.filter(|_| value.part.is_none());
    let held = |weight: f32| {
        let mut code = code.clone();
        let source = Source {
            kind: register::CONSTANT,
            number: HELD,
            from: [0, 1, 2, 3],
            negative: false,
            absolute: false,
            odd: false,
            onwards: false,
        };
        let step = &mut code.steps[at];
        (step.op, step.clamped, step.sources) = (op::MOV, false, vec![source]);
        code.own.insert(HELD, [weight; 4]);
        let mut made = vec![None; code.steps.len()];
        let ran =
            walk(&code, given, Followed::Nothing, (register::PIXEL_OUT, 0), &mut |n, values| {
                made[n] = Some(*values)
            });
        (made, ran.and_then(|ran| known(&ran.out[ALPHA])))
    };
    let ((thin, thin_alpha), (deep, deep_alpha)) = (held(0.0), held(1.0));
    let rgb = |values: &Option<[Value; 4]>| -> Option<[f32; 3]> {
        let values = values.as_ref()?;
        Some([known(&values[0])?, known(&values[1])?, known(&values[2])?])
    };
    let color = (at + 1..code.steps.len()).find_map(|number| {
        let all = code.steps[number].mask[..3].iter().all(|on| *on);
        let (thin, deep) = (rgb(&thin[number]).filter(|_| all)?, rgb(&deep[number])?);
        (0..3).any(|i| (thin[i] - deep[i]).abs() > LEAST).then_some(deep)
    })?;
    // (its alpha straight from thin to deep: half hidden where that is half)
    let weight = match (thin_alpha, deep_alpha) {
        (Some(thin), Some(deep)) if deep > thin + LEAST => {
            ((0.5 - thin) / (deep - thin)).clamp(SHALLOWEST, 1.0)
        }
        _ => 0.5,
    };
    let half = (weight - bias) / scale;
    (half.is_finite() && half > 0.0).then_some(Fade { color, half })
}

/// The step that weighs a number made from what the picture at `sampler` says: clamped, so many times it and so much
/// more, both constants. Its number, and those two.
fn weight(code: &Code, constants: &[[f32; 4]], sampler: usize) -> Option<(usize, f32, f32)> {
    let constant = |source: &Source, i: usize| -> Option<f32> {
        if source.kind != register::CONSTANT || source.odd {
            return None;
        }
        let row = code.own.get(&source.number).or_else(|| constants.get(source.number))?;
        let n = row[source.from[i]];
        let n = if source.absolute { n.abs() } else { n };
        Some(if source.negative { -n } else { n })
    };
    // Which components of which registers are made from it
    let mut from: HashMap<(u32, usize), [bool; 4]> = HashMap::new();
    for (number, step) in code.steps.iter().enumerate() {
        if step.kind == u32::MAX {
            continue;
        }
        let across = across(step.op);
        let reads = |source: &Source, i: usize| {
            from.get(&(source.kind, source.number)).is_some_and(|held| match across {
                true => held.iter().any(|on| *on),
                false => held[source.from[i]],
            })
        };
        let texture = matches!(step.op, op::TEX | op::TEXLDD | op::TEXLDL)
            && step.sources.get(1).is_some_and(|source| source.number == sampler);
        let made: [bool; 4] =
            std::array::from_fn(|i| texture || step.sources.iter().any(|source| reads(source, i)));
        let weighs = step.clamped && matches!(step.op, op::MUL | op::MAD) && !texture;
        if let (true, Some(i), [a, b, ..]) =
            (weighs, (0..4).find(|i| step.mask[*i] && made[*i]), &step.sources[..])
        {
            let scale = match (reads(a, i), reads(b, i)) {
                (true, false) => constant(b, i),
                (false, true) => constant(a, i),
                _ => None,
            };
            let bias = match step.sources.get(2) {
                Some(more) => constant(more, i),
                None => Some(0.0),
            };
            if let (Some(scale), Some(bias)) = (scale, bias) {
                return Some((number, scale, bias));
            }
        }
        let held = from.entry((step.kind, step.number)).or_default();
        for i in (0..4).filter(|i| step.mask[*i]) {
            held[i] = made[i];
        }
    }
    None
}

/// How many times as much as the most of them one colour given out may have of another of the texture's colours than
/// its own, and the texture still count as showing its colours as they are (not crossed).
const CROSSING: f32 = 0.05;

/// How far apart a texture's red, green and blue may be on the whole for it to count as grey.
const GREY: f32 = 0.02;

/// Whether the shader shows the look's texture with its colours crossed, as a mask whose red, green and blue say how
/// much of each of three colours there is (and which is no colour to see as it is), worked out by following each of
/// them alone. Then the look is made over to what that shows: of a grey texture, so many times its own colours still
/// (they are all alike); of another, one colour all over, as the texture makes it on the whole, its texture saying
/// only how solid it is.
fn crossed(code: &Code, given: Given, look: &mut Look) -> bool {
    let Some(texture) = look.texture.filter(|_| !look.shape) else { return false };
    let alone = |only: usize| shown(code, Given { channel: Some(only), ..given }, Some(texture));
    let shares =
        |look: &Look| [look.tint.plain, look.tint.by_alpha, look.glow.plain, look.glow.by_alpha];
    // Of each share: for each colour it gives out, how much of each of the texture's it has
    let mut by = [[[0.0f32; 3]; 3]; 4];
    for (j, one) in [0, 1, 2].map(alone).iter().enumerate() {
        let Some(one) = one else { continue };
        for (k, share) in shares(one).into_iter().enumerate() {
            for (i, n) in share.into_iter().enumerate() {
                by[k][i][j] = n;
            }
        }
    }
    let most = by.as_flattened().as_flattened().iter().fold(0.0f32, |most, n| most.max(n.abs()));
    let across = |m: &[[f32; 3]; 3]| {
        (0..3).any(|i| (0..3).any(|j| i != j && m[i][j].abs() > CROSSING * most))
    };
    if most <= LEAST || !by.iter().any(across) {
        return false;
    }
    let mean = given.means.get(texture).copied().flatten();
    let grey = mean.is_some_and(|mean| {
        let rgb = &mean[..3];
        let (least, most) =
            rgb.iter().fold((f32::MAX, f32::MIN), |(least, most), n| (least.min(*n), most.max(*n)));
        most - least <= GREY
    });
    // (a texture not read yet counts as a third of each, as a mask that has one of three everywhere)
    let weights = match mean {
        _ if grey => [1.0; 3],
        Some(mean) => [mean[0], mean[1], mean[2]],
        None => [1.0 / 3.0; 3],
    };
    let mixed: [[f32; 3]; 4] =
        by.map(|m| std::array::from_fn(|i| (0..3).map(|j| m[i][j] * weights[j]).sum()));
    [look.tint.plain, look.tint.by_alpha, look.glow.plain, look.glow.by_alpha] = mixed;
    look.shape = !grey;
    look.crossed = Some(by[0]);
    true
}

/// Of a surface whose vertices' colours its shader reads: its tint with none of their red, green and blue, and with all
/// of each alone, where they do more than make it as bright as they say (as a mask that picks the colours of a dye
/// does). The tint in between is then about what they blend from those (exactly where the shader blends straight).
fn dyes(code: &Code, given: Given, texture: Option<usize>, white: &Look) -> Option<[[f32; 3]; 4]> {
    let tint = |dye: [f32; 3]| {
        shown(code, Given { dye: Some(dye), ..given }, texture).map(|look| look.tint.plain)
    };
    // With none of them there may be nothing to see; where one alone cannot be worked out, neither can the dyes
    let (Some(red), Some(green), Some(blue)) =
        (tint([1.0, 0.0, 0.0]), tint([0.0, 1.0, 0.0]), tint([0.0, 0.0, 1.0]))
    else {
        return None;
    };
    let tints = [tint([0.0; 3]).unwrap_or_default(), red, green, blue];
    // (as bright as each says, from nothing: no dye)
    let full = white.tint.plain;
    let only = |at: usize, i: usize| if at == i + 1 { full[i] } else { 0.0 };
    let near = |a: f32, b: f32| (a - b).abs() <= LEAST.max(0.01 * b.abs());
    let plain =
        tints.iter().enumerate().all(|(at, tint)| (0..3).all(|i| near(tint[i], only(at, i))));
    (!plain).then_some(tints)
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    /// Places unpacked, taken to the picture by c4..c7 together, and into the world for light by c12..c15.
    pub(crate) fn lit() -> Code {
        use register::*;
        let rows = |to_number: u32, first: u32| {
            (0..4).map(move |i| {
                let matrix = from(CONSTANT, first + i, PLAIN);
                let to = to(TEMPORARY, to_number, 1 << i);
                step(op::DP4, &[to, from(TEMPORARY, 0, PLAIN), matrix])
            })
        };
        let given =
            |meaning: u32, number: u32| step(op::DCL, &[1 << 31 | meaning, to(INPUT, number, ALL)]);
        let unpacked = step(
            op::MAD,
            &[
                to(TEMPORARY, 0, ALL),
                from(INPUT, 1, PLAIN),
                from(CONSTANT, 3, 0),
                from(INPUT, 0, PLAIN),
            ],
        );
        let seen = step(op::MOV, &[to(POSITION_OUT, 0, ALL), from(TEMPORARY, 1, PLAIN)]);
        let steps: Vec<_> = [given(0, 0), given(1 << 16, 1), unpacked]
            .into_iter()
            .chain(rows(1, 4))
            .chain([seen])
            .chain(rows(2, 12))
            .collect();
        shader(VERTEX, &steps)
    }

    /// A value that has the colour of the vertices and their alpha.
    fn all(meaning: Meaning) -> Paint {
        Paint { meaning, color: true, alpha: true }
    }

    const PIXEL: u32 = 0xffff_0200;
    const VERTEX: u32 = 0xfffe_0200;
    const ALL: u32 = 0xf;
    const RGB: u32 = 7;
    const PLAIN: u32 = 0xe4;
    const W: u32 = 0xff;

    pub(crate) fn reg(kind: u32, number: u32) -> u32 {
        1 << 31 | (kind & 7) << 28 | (kind & 0x18) << 8 | number
    }
    pub(crate) fn to(kind: u32, number: u32, mask: u32) -> u32 {
        reg(kind, number) | mask << 16
    }
    pub(crate) fn from(kind: u32, number: u32, swizzle: u32) -> u32 {
        reg(kind, number) | swizzle << 16
    }
    pub(crate) fn step(op: u32, parts: &[u32]) -> Vec<u32> {
        [&[op | (parts.len() as u32) << 24], parts].concat()
    }
    pub(crate) fn shader(version: u32, steps: &[Vec<u32>]) -> Code {
        let tokens = [&[version], &steps.concat()[..], &[op::END]].concat();
        Code::read(&tokens).expect("a whole shader")
    }
    fn plain(plain: [f32; 3]) -> Share {
        Share { plain, by_alpha: [0.0; 3] }
    }
    fn texture() -> [Vec<u32>; 2] {
        use register::*;
        [
            step(op::DCL, &[1 << 31 | 2 << 27, to(SAMPLER, 0, ALL)]),
            step(
                op::TEX,
                &[to(TEMPORARY, 0, ALL), from(ADDRESS, 0, PLAIN), from(SAMPLER, 0, PLAIN)],
            ),
        ]
    }

    #[test]
    fn a_tint_under_light() {
        use register::*;
        let [declare, sample] = texture();
        let code = shader(
            PIXEL,
            &[
                declare,
                sample,
                step(
                    op::MUL,
                    &[to(TEMPORARY, 0, ALL), from(TEMPORARY, 0, PLAIN), from(CONSTANT, 1, PLAIN)],
                ),
                step(
                    op::MUL,
                    &[to(TEMPORARY, 0, RGB), from(TEMPORARY, 0, PLAIN), from(ADDRESS, 2, PLAIN)],
                ),
                // Fog: a little of a colour over it
                step(
                    op::LRP,
                    &[
                        to(TEMPORARY, 0, RGB),
                        from(ADDRESS, 3, W),
                        from(CONSTANT, 2, PLAIN),
                        from(TEMPORARY, 0, PLAIN),
                    ],
                ),
                step(op::MOV, &[to(PIXEL_OUT, 0, ALL), from(TEMPORARY, 0, PLAIN)]),
            ],
        );
        assert_eq!(code.reads(), [1, 2]);
        let constants = [[0.0; 4], [1.0, 0.25, 0.5, 0.75], [0.1, 0.2, 0.3, 0.0]];
        let lit = look(&code, &constants, &[], &[], &Traits::default()).expect("a look");
        assert_eq!((lit.tint, lit.glow), (plain([1.0, 0.25, 0.5]), Share::default()));
        assert_eq!((lit.alpha, lit.paint), (Alpha::Texture(0.75), None));
        assert_eq!((lit.texture, lit.place), (Some(0), Some((TEXCOORD, 0))));
        // The same, with the vertices' own colour where the light was
        let painted = look(&code, &constants, &[all((TEXCOORD, 2))], &[], &Traits::default())
            .expect("a look");
        assert_eq!((painted.tint, painted.glow), (Share::default(), plain([1.0, 0.25, 0.5])));
        assert_eq!(painted.paint, Some((TEXCOORD, 2)));
    }

    /// A texture tinted with a pure colour, which leaves some colours out altogether: it is that colour, not black,
    /// and not what cannot be told, even where the shader also multiplies its texture with a glow of nothing. (Glass of
    /// deep blue said so, and showed black)
    #[test]
    fn a_texture_tinted_with_a_pure_colour() {
        use register::*;
        let [declare, sample] = texture();
        let code = shader(
            PIXEL,
            &[
                declare,
                sample,
                // (a glow it does not have: its texture times a tint of nothing, added at the end)
                step(
                    op::MUL,
                    &[to(TEMPORARY, 1, RGB), from(TEMPORARY, 0, PLAIN), from(CONSTANT, 2, PLAIN)],
                ),
                step(
                    op::MUL,
                    &[to(TEMPORARY, 0, ALL), from(TEMPORARY, 0, PLAIN), from(CONSTANT, 1, PLAIN)],
                ),
                step(
                    op::MUL,
                    &[to(TEMPORARY, 0, RGB), from(TEMPORARY, 0, PLAIN), from(ADDRESS, 2, PLAIN)],
                ),
                step(
                    op::ADD,
                    &[to(TEMPORARY, 0, RGB), from(TEMPORARY, 0, PLAIN), from(TEMPORARY, 1, PLAIN)],
                ),
                // (and what is around mirrored in it, in a faint tint, added over all its colours: where the tint
                // leaves a colour out, that is all there is of it)
                step(op::DCL, &[1 << 31 | 3 << 27, to(SAMPLER, 1, ALL)]),
                step(
                    op::TEX,
                    &[to(TEMPORARY, 2, ALL), from(ADDRESS, 1, PLAIN), from(SAMPLER, 1, PLAIN)],
                ),
                step(
                    op::MAD,
                    &[
                        to(TEMPORARY, 0, RGB),
                        from(TEMPORARY, 2, PLAIN),
                        from(CONSTANT, 3, PLAIN),
                        from(TEMPORARY, 0, PLAIN),
                    ],
                ),
                step(op::MOV, &[to(PIXEL_OUT, 0, ALL), from(TEMPORARY, 0, PLAIN)]),
            ],
        );
        for color in [[0.0, 0.5, 1.0], [1.0, 0.0, 0.0], [0.0, 0.0, 0.8], [0.0, 0.07, 0.83]] {
            let constants = [[0.0; 4], [color[0], color[1], color[2], 0.9], [0.0; 4], [0.04; 4]];
            let seen = look(&code, &constants, &[], &[], &Traits::default()).expect("a look");
            assert_eq!((seen.tint, seen.glow), (plain(color), Share::default()), "{color:?}");
            assert_eq!((seen.texture, seen.alpha), (Some(0), Alpha::Texture(0.9)));
        }
    }

    /// A loop that adds light, left early on a texture's red: the texture is still what is seen.
    #[test]
    fn a_texture_beside_a_loop() {
        use register::*;
        const WHOLE: u32 = 7;
        let [declare, sample] = texture();
        let code = shader(
            PIXEL,
            &[
                declare,
                sample,
                step(op::MOV, &[to(TEMPORARY, 1, ALL), from(CONSTANT, 2, PLAIN)]),
                step(op::REP, &[from(WHOLE, 0, PLAIN)]),
                step(
                    op::ADD,
                    &[to(TEMPORARY, 1, ALL), from(TEMPORARY, 1, PLAIN), from(CONSTANT, 2, PLAIN)],
                ),
                // (greater than)
                step(op::BREAKC | 1 << 16, &[from(TEMPORARY, 0, W), from(CONSTANT, 2, W)]),
                step(op::ENDREP, &[]),
                step(
                    op::MUL,
                    &[to(TEMPORARY, 0, ALL), from(TEMPORARY, 0, PLAIN), from(CONSTANT, 1, PLAIN)],
                ),
                step(op::MOV, &[to(PIXEL_OUT, 0, ALL), from(TEMPORARY, 0, PLAIN)]),
            ],
        );
        let constants = [[0.0; 4], [1.0, 0.25, 0.5, 1.0], [0.1; 4]];
        let seen = look(&code, &constants, &[], &[], &Traits::default()).expect("a look");
        assert_eq!((seen.texture, seen.glow), (Some(0), plain([1.0, 0.25, 0.5])));
        assert_eq!((seen.tint, seen.alpha), (Share::default(), Alpha::Texture(1.0)));
    }

    /// A texture tinted with nothing, under light and fog that cannot be told: black where its alpha says.
    #[test]
    fn a_texture_tinted_with_nothing() {
        use register::*;
        let [declare, sample] = texture();
        let tinted = |alpha_from: u32| {
            shader(
                PIXEL,
                &[
                    declare.clone(),
                    sample.clone(),
                    step(
                        op::MUL,
                        &[
                            to(TEMPORARY, 0, ALL),
                            from(TEMPORARY, 0, PLAIN),
                            from(CONSTANT, 1, PLAIN),
                        ],
                    ),
                    step(op::MOV, &[to(TEMPORARY, 0, 8), from(alpha_from, 0, W)]),
                    step(
                        op::LRP,
                        &[
                            to(TEMPORARY, 0, RGB),
                            from(ADDRESS, 3, W),
                            from(CONSTANT, 2, PLAIN),
                            from(TEMPORARY, 0, PLAIN),
                        ],
                    ),
                    step(op::MOV, &[to(PIXEL_OUT, 0, ALL), from(TEMPORARY, 0, PLAIN)]),
                ],
            )
        };
        let constants = [[0.0; 4], [0.0, 0.0, 0.0, 1.0], [0.3, 0.3, 0.4, 0.0]];
        let black = look(&tinted(TEMPORARY), &constants, &[], &[], &Traits::default());
        let black = black.expect("a look");
        assert_eq!(
            (black.texture, black.tint, black.glow),
            (Some(0), Share::default(), Share::default())
        );
        assert_eq!(black.alpha, Alpha::Texture(1.0));
        // Not where the alpha is not the texture's: then there is no telling what it is
        assert!(look(&tinted(CONSTANT), &constants, &[], &[], &Traits::default()).is_none());
    }

    /// The vertices' colour says how much of each of three colours there is, one after the other, over a first one.
    #[test]
    fn a_vertex_colour_that_picks_colours() {
        use register::*;
        let [declare, sample] = texture();
        let weight = |swizzle| from(ADDRESS, 2, swizzle);
        let (x, y, z) = (0x00, 0x55, 0xaa);
        let code = shader(
            PIXEL,
            &[
                declare,
                sample,
                // c1 and the way from it to the second colour
                step(
                    op::MAD,
                    &[
                        to(TEMPORARY, 1, RGB),
                        weight(x),
                        from(CONSTANT, 2, PLAIN),
                        from(CONSTANT, 1, PLAIN),
                    ],
                ),
                step(
                    op::LRP,
                    &[
                        to(TEMPORARY, 2, RGB),
                        weight(y),
                        from(CONSTANT, 3, PLAIN),
                        from(TEMPORARY, 1, PLAIN),
                    ],
                ),
                step(
                    op::LRP,
                    &[
                        to(TEMPORARY, 1, RGB),
                        weight(z),
                        from(CONSTANT, 4, PLAIN),
                        from(TEMPORARY, 2, PLAIN),
                    ],
                ),
                step(
                    op::MUL,
                    &[to(TEMPORARY, 0, RGB), from(TEMPORARY, 0, PLAIN), from(TEMPORARY, 1, PLAIN)],
                ),
                step(op::MOV, &[to(PIXEL_OUT, 0, ALL), from(TEMPORARY, 0, PLAIN)]),
            ],
        );
        let constants =
            [[0.0; 4], [0.5; 4], [-0.1, -0.1, -0.1, 0.0], [0.4; 4], [0.2, 0.3, 0.4, 0.0]];
        let picked = look(&code, &constants, &[all((TEXCOORD, 2))], &[], &Traits::default())
            .expect("a look");
        // Where the vertex colour is white it is the last colour; elsewhere another, never so many times the vertex colour
        assert_eq!((picked.glow, picked.paint), (plain([0.2, 0.3, 0.4]), None));
        // Also where a colour between has nothing of one part, as a brown has no blue
        let constants = [
            [0.0; 4],
            [0.5; 4],
            [-0.1, -0.1, -0.1, 0.0],
            [0.3, 0.2, 0.0, 0.0],
            [0.2, 0.3, 0.4, 0.0],
        ];
        let picked = look(&code, &constants, &[all((TEXCOORD, 2))], &[], &Traits::default())
            .expect("a look");
        assert_eq!((picked.glow, picked.paint), (plain([0.2, 0.3, 0.4]), None));
    }

    #[test]
    fn bumps_with_their_red_in_their_alpha_beside_a_noise() {
        use register::*;
        let [declare, sample] = texture();
        let sampler = |number| step(op::DCL, &[1 << 31 | 2 << 27, to(SAMPLER, number, ALL)]);
        let own = |number, [a, b, c, d]: [f32; 4]| {
            let parts = [a, b, c, d].map(f32::to_bits);
            step(op::DEF, &[&[to(CONSTANT, number, ALL)], &parts[..]].concat())
        };
        let r = |n: u32| from(TEMPORARY, n, PLAIN);
        let (x, z, yx) = (0x00, 0xaa, 0xe1);
        let bumps = [
            // The bumps where the surface says, their red times their alpha, from 0 and 1 to -1 and 1, and
            // what is left of a whole way for the third
            step(
                op::TEX,
                &[to(TEMPORARY, 2, ALL), from(ADDRESS, 0, PLAIN), from(SAMPLER, 2, PLAIN)],
            ),
            step(op::MUL, &[to(TEMPORARY, 2, 1), from(TEMPORARY, 2, W), from(TEMPORARY, 2, x)]),
            step(op::ADD, &[to(TEMPORARY, 3, 3), r(2), from(CONSTANT, 9, x)]),
            step(op::ADD, &[to(TEMPORARY, 3, 3), r(3), r(3)]),
            step(op::DP2ADD, &[to(TEMPORARY, 4, 1), r(3), r(3) | 1 << 24, from(CONSTANT, 9, z)]),
        ];
        let rest = [
            // A noise where in the picture it is, turned the other way round
            step(op::MUL, &[to(TEMPORARY, 5, 3), from(MISC, 0, PLAIN), from(CONSTANT, 9, z)]),
            step(op::TEX, &[to(TEMPORARY, 1, ALL), r(5), from(SAMPLER, 1, PLAIN)]),
            step(op::ADD, &[to(TEMPORARY, 6, 3), from(TEMPORARY, 1, yx), from(CONSTANT, 9, x)]),
            step(
                op::DP2ADD,
                &[to(TEMPORARY, 7, 1), r(6), from(CONSTANT, 10, PLAIN), from(CONSTANT, 9, z)],
            ),
            step(op::MUL, &[to(TEMPORARY, 0, ALL), r(0), from(TEMPORARY, 4, x)]),
            step(op::MUL, &[to(TEMPORARY, 0, ALL), r(0), from(TEMPORARY, 7, x)]),
            step(op::MOV, &[to(PIXEL_OUT, 0, ALL), r(0)]),
        ];
        let start = [declare, sampler(1), sampler(2), own(9, [-0.5, 2.0, 1.0, 0.0]), sample];
        let constants = [[0.0; 4]; 11];
        let with = shader(PIXEL, &[&start[..], &bumps[..], &rest[..]].concat());
        let traits = Traits::of(&with, &constants);
        assert_eq!((traits.bumps, traits.leans), (Some(2), Leans::RedByAlpha));
        // The noise alone is no bumps of the surface's
        let without = shader(PIXEL, &[&start[..], &rest[..]].concat());
        assert_eq!(Traits::of(&without, &constants).bumps, None);
    }

    /// A surface that moves where it reads the picture behind it by a texture taken to -1 to 1: that is its bumps when
    /// asked of what moves the copy, though they are turned into no way of the world.
    #[test]
    fn bumps_that_bend_what_is_behind() {
        use register::*;
        let [declare, sample] = texture();
        let sampler = |number| step(op::DCL, &[1 << 31 | 2 << 27, to(SAMPLER, number, ALL)]);
        let own = |number, [a, b, c, d]: [f32; 4]| {
            let parts = [a, b, c, d].map(f32::to_bits);
            step(op::DEF, &[&[to(CONSTANT, number, ALL)], &parts[..]].concat())
        };
        let r = |n: u32| from(TEMPORARY, n, PLAIN);
        let (x, y) = (0x00, 0x55);
        let steps = [
            declare,
            sample,
            sampler(1),
            sampler(2),
            own(9, [-1.0, 2.0, 0.0, 0.0]),
            // The bumps where the surface says, from 0 and 1 to -1 and 1
            step(
                op::TEX,
                &[to(TEMPORARY, 2, ALL), from(ADDRESS, 0, PLAIN), from(SAMPLER, 2, PLAIN)],
            ),
            step(op::MAD, &[to(TEMPORARY, 3, 3), r(2), from(CONSTANT, 9, y), from(CONSTANT, 9, x)]),
            // moving where the copy behind is read, at the place in the picture
            step(op::ADD, &[to(TEMPORARY, 4, 3), r(3), from(ADDRESS, 1, PLAIN)]),
            step(op::TEX, &[to(TEMPORARY, 5, ALL), r(4), from(SAMPLER, 1, PLAIN)]),
            step(op::MOV, &[to(PIXEL_OUT, 0, ALL), r(5)]),
        ];
        let code = shader(PIXEL, &steps);
        let constants = [[0.0; 4]; 10];
        assert_eq!(Traits::of(&code, &constants).bumps, None);
        assert_eq!(bends_by(&code, &constants, 1 << 2), Some((2, false)));
        assert_eq!(bends_by(&code, &constants, 1 << 1), None);
    }

    /// Bumps keep their red where the shader reads it: in their red, in their alpha, or in the two times each other.
    #[test]
    fn bumps_keep_their_red_where_the_shader_reads_it() {
        use register::*;
        let [declare, sample] = texture();
        let sampler = step(op::DCL, &[1 << 31 | 2 << 27, to(SAMPLER, 2, ALL)]);
        let parts = [-0.5_f32, 2.0, 1.0, 0.0].map(f32::to_bits);
        let own = step(op::DEF, &[&[to(CONSTANT, 9, ALL)], &parts[..]].concat());
        let r = |n: u32| from(TEMPORARY, n, PLAIN);
        let (x, z) = (0x00, 0xaa);
        let read = step(
            op::TEX,
            &[to(TEMPORARY, 2, ALL), from(ADDRESS, 0, PLAIN), from(SAMPLER, 2, PLAIN)],
        );
        let lean = [
            // From 0 and 1 to -1 and 1, and what is left of a whole way for the third
            step(op::ADD, &[to(TEMPORARY, 3, 3), r(2), from(CONSTANT, 9, x)]),
            step(op::ADD, &[to(TEMPORARY, 3, 3), r(3), r(3)]),
            step(op::DP2ADD, &[to(TEMPORARY, 4, 1), r(3), r(3) | 1 << 24, from(CONSTANT, 9, z)]),
            step(op::MUL, &[to(TEMPORARY, 0, ALL), r(0), from(TEMPORARY, 4, x)]),
            step(op::MOV, &[to(PIXEL_OUT, 0, ALL), r(0)]),
        ];
        let start = [declare, sampler, own, sample, read];
        let traits = |red: &[Vec<u32>]| {
            let code = shader(PIXEL, &[&start[..], red, &lean[..]].concat());
            let traits = Traits::of(&code, &[[0.0; 4]; 10]);
            (traits.bumps, traits.leans)
        };
        assert_eq!(traits(&[]), (Some(2), Leans::Down));
        let alpha = step(op::MOV, &[to(TEMPORARY, 2, 1), from(TEMPORARY, 2, W)]);
        assert_eq!(traits(&[alpha]), (Some(2), Leans::RedInAlpha));
        let both =
            step(op::MUL, &[to(TEMPORARY, 2, 1), from(TEMPORARY, 2, W), from(TEMPORARY, 2, x)]);
        assert_eq!(traits(&[both]), (Some(2), Leans::RedByAlpha));
    }

    /// A texture's colours under light, and light of another kind where its alpha says, added to them: the surface is
    /// the texture's, whichever of the two the shader adds to the other.
    #[test]
    fn light_where_the_alpha_says_added_to_the_colour() {
        use register::*;
        let r = |n: u32| from(TEMPORARY, n, PLAIN);
        let light = from(ADDRESS, 1, PLAIN);
        for alpha_first in [true, false] {
            let [declare, sample] = texture();
            let mask = step(op::MUL, &[to(TEMPORARY, 1, ALL), from(TEMPORARY, 0, W), light]);
            let lit = step(op::MUL, &[to(TEMPORARY, 2, ALL), r(0), light]);
            let (first, second) = if alpha_first { (r(1), r(2)) } else { (r(2), r(1)) };
            let code = shader(
                PIXEL,
                &[
                    declare,
                    sample,
                    mask,
                    lit,
                    step(op::ADD, &[to(TEMPORARY, 3, ALL), first, second]),
                    step(op::MOV, &[to(PIXEL_OUT, 0, ALL), r(3)]),
                ],
            );
            let found = look(&code, &[], &[], &[], &Traits::default()).expect("a look");
            assert_eq!((found.texture, found.tint.plain), (Some(0), [1.0; 3]), "{alpha_first}");
        }
    }

    /// Of the textures a shader reads, those read where the vertices say are laid on the surface, even where constants
    /// move and turn that place: not a noise read where the pixel is in the picture, nor one read where that says.
    #[test]
    fn what_is_laid_on_a_surface() {
        use register::*;
        let [declare, sample] = texture();
        let sampler = |number| step(op::DCL, &[1 << 31 | 2 << 27, to(SAMPLER, number, ALL)]);
        let r = |n: u32| from(TEMPORARY, n, PLAIN);
        let c = |n: u32| from(CONSTANT, n, PLAIN);
        let code = shader(
            PIXEL,
            &[
                declare,
                sampler(1),
                sampler(2),
                sampler(3),
                sample,
                step(
                    op::TEX,
                    &[to(TEMPORARY, 1, ALL), from(MISC, 0, PLAIN), from(SAMPLER, 1, PLAIN)],
                ),
                step(op::ADD, &[to(TEMPORARY, 2, ALL), from(ADDRESS, 1, PLAIN), r(1)]),
                step(op::TEX, &[to(TEMPORARY, 2, ALL), r(2), from(SAMPLER, 2, PLAIN)]),
                step(op::MAD, &[to(TEMPORARY, 3, ALL), from(ADDRESS, 1, PLAIN), c(0), c(1)]),
                step(op::DP3, &[to(TEMPORARY, 4, 1), r(3), c(2)]),
                step(op::DP3, &[to(TEMPORARY, 4, 2), r(3), c(3)]),
                step(op::TEX, &[to(TEMPORARY, 4, ALL), r(4), from(SAMPLER, 3, PLAIN)]),
                step(op::MUL, &[to(TEMPORARY, 0, ALL), r(0), r(2)]),
                step(op::MUL, &[to(TEMPORARY, 0, ALL), r(0), r(4)]),
                step(op::MOV, &[to(PIXEL_OUT, 0, ALL), r(0)]),
            ],
        );
        assert_eq!(code.laid(), [0, 3]);
    }

    /// A surface with bumps, in which there is a picture of surroundings by the bumps' alpha, and highlights by the
    /// first texture's, to a power that a third one says or a constant.
    #[test]
    fn bumps_and_what_shines_on_them() {
        use register::*;
        let [declare, sample] = texture();
        let sampler =
            |number, kind: u32| step(op::DCL, &[1 << 31 | kind << 27, to(SAMPLER, number, ALL)]);
        let read = |number| {
            step(
                op::TEX,
                &[
                    to(TEMPORARY, number, ALL),
                    from(ADDRESS, 0, PLAIN),
                    from(SAMPLER, number, PLAIN),
                ],
            )
        };
        let (x, y, z) = (0x00, 0x55, 0xaa);
        let own = |number, [a, b, c, d]: [f32; 4]| {
            let parts = [a, b, c, d].map(f32::to_bits);
            step(op::DEF, &[&[to(CONSTANT, number, ALL)], &parts[..]].concat())
        };
        let code = shader(
            PIXEL,
            &[
                declare,
                sampler(1, 2),
                sampler(2, 2),
                sampler(3, 3),
                own(9, [2.0, -1.0, 149.0, 1.0]),
                sample,
                read(1),
                read(2),
                // From 0 and 1 to -1 and 1, then along a way
                step(
                    op::MAD,
                    &[
                        to(TEMPORARY, 4, RGB),
                        from(TEMPORARY, 1, PLAIN),
                        from(CONSTANT, 9, x),
                        from(CONSTANT, 9, y),
                    ],
                ),
                step(
                    op::DP3,
                    &[to(TEMPORARY, 5, ALL), from(TEMPORARY, 4, PLAIN), from(ADDRESS, 1, PLAIN)],
                ),
                // The power: the constant's, or if that is less than nothing, the third texture's
                step(
                    op::MAD,
                    &[
                        to(TEMPORARY, 6, ALL),
                        from(TEMPORARY, 2, x),
                        from(CONSTANT, 9, z),
                        from(CONSTANT, 9, W),
                    ],
                ),
                step(
                    op::CMP,
                    &[
                        to(TEMPORARY, 6, ALL),
                        from(CONSTANT, 1, x),
                        from(CONSTANT, 1, x),
                        from(TEMPORARY, 6, PLAIN),
                    ],
                ),
                step(op::POW, &[to(TEMPORARY, 5, 1), from(TEMPORARY, 5, x), from(TEMPORARY, 6, x)]),
                step(
                    op::MUL,
                    &[to(TEMPORARY, 5, RGB), from(TEMPORARY, 5, x), from(TEMPORARY, 0, W)],
                ),
                step(
                    op::TEX,
                    &[to(TEMPORARY, 7, ALL), from(ADDRESS, 2, PLAIN), from(SAMPLER, 3, PLAIN)],
                ),
                step(
                    op::MUL,
                    &[to(TEMPORARY, 7, RGB), from(TEMPORARY, 7, PLAIN), from(TEMPORARY, 1, W)],
                ),
                step(
                    op::MUL,
                    &[to(TEMPORARY, 7, RGB), from(TEMPORARY, 7, PLAIN), from(CONSTANT, 2, PLAIN)],
                ),
                // All of it together
                step(
                    op::MAD,
                    &[
                        to(TEMPORARY, 5, RGB),
                        from(TEMPORARY, 0, PLAIN),
                        from(ADDRESS, 3, PLAIN),
                        from(TEMPORARY, 5, PLAIN),
                    ],
                ),
                step(
                    op::ADD,
                    &[to(TEMPORARY, 0, RGB), from(TEMPORARY, 5, PLAIN), from(TEMPORARY, 7, PLAIN)],
                ),
                step(op::MOV, &[to(PIXEL_OUT, 0, ALL), from(TEMPORARY, 0, PLAIN)]),
            ],
        );
        let with = |power: f32| [[0.0; 4], [power, 0.0, 0.0, 0.0], [0.3, 0.2, 0.1, 0.0]];
        let mut right = Traits {
            bumps: Some(1),
            leans: Leans::Down,
            mirrored_by: Some((1, Says::Alpha)),
            lit_by: Some((0, Says::Alpha)),
            powers: None,
        };
        let traits = Traits::of(&code, &with(20.0));
        assert_eq!(traits, right);
        let seen = look(&code, &with(20.0), &[], &[], &traits).expect("a look");
        assert_eq!((seen.texture, seen.power, seen.mirrored), (Some(0), Some(20.0), 0.3));
        right.powers = Some((2, [1.0, 150.0]));
        assert_eq!(Traits::of(&code, &with(-1.0)), right);
    }

    #[test]
    fn a_game_s_own_exposure() {
        use register::*;
        let [declare, sample] = texture();
        const X: u32 = 0;
        let times = |by: [u32; 2]| {
            let [kind, swizzle] = by;
            let (number, kind) = (kind & 0xff, kind >> 8);
            let parts =
                [to(TEMPORARY, 0, RGB), from(TEMPORARY, 0, PLAIN), from(kind, number, swizzle)];
            step(op::MUL, &parts)
        };
        let code = shader(
            PIXEL,
            &[
                declare,
                sample,
                // a tint, light, and one number for all of it
                times([CONSTANT << 8 | 1, PLAIN]),
                times([ADDRESS << 8 | 2, PLAIN]),
                times([CONSTANT << 8 | 30, X]),
                step(op::MOV, &[to(PIXEL_OUT, 0, ALL), from(TEMPORARY, 0, PLAIN)]),
            ],
        );
        let mut constants = [[0.0; 4]; 32];
        (constants[1], constants[30]) = ([0.5, 1.0, 0.25, 1.0], [0.3, 16.0, 16.0, 2.0]);
        assert_eq!(scales(&code, &constants, &[], &[]), Some(vec![(30, 0)]));
    }

    #[test]
    fn a_flame() {
        use register::*;
        let [declare, sample] = texture();
        // Its colour times its own alpha, twice as bright, and that three times more where it is painted
        let code = shader(
            PIXEL,
            &[
                declare,
                sample,
                step(op::MUL, &[to(TEMPORARY, 0, 8), from(TEMPORARY, 0, W), from(INPUT, 0, W)]),
                step(
                    op::MUL,
                    &[to(TEMPORARY, 0, RGB), from(TEMPORARY, 0, W), from(TEMPORARY, 0, PLAIN)],
                ),
                step(op::MUL, &[to(TEMPORARY, 1, 8), from(CONSTANT, 0, 0), from(INPUT, 0, W)]),
                step(
                    op::MAD,
                    &[
                        to(TEMPORARY, 0, RGB),
                        from(TEMPORARY, 1, W),
                        from(TEMPORARY, 0, PLAIN),
                        from(TEMPORARY, 0, PLAIN),
                    ],
                ),
                step(op::MOV, &[to(PIXEL_OUT, 0, ALL), from(TEMPORARY, 0, PLAIN)]),
            ],
        );
        let flame =
            look(&code, &[[3.0; 4]], &[all((COLOR, 0))], &[], &Traits::default()).expect("a look");
        assert_eq!(flame.glow, Share { plain: [0.0; 3], by_alpha: [4.0; 3] });
        assert_eq!(flame.tint, Share::default());
        assert_eq!((flame.paint, flame.paint_alpha), (None, Some((COLOR, 0))));
        assert_eq!(flame.alpha, Alpha::Texture(1.0));
    }

    #[test]
    fn smoke() {
        use register::*;
        let [declare, sample] = texture();
        // A normal turned to a light, over the colour of the vertices. Their alpha is beside the light, and counts as
        // far as the picture is deep there
        let code = shader(
            PIXEL,
            &[
                declare,
                step(op::DCL, &[1 << 31 | 2 << 27, to(SAMPLER, 1, ALL)]),
                step(
                    op::TEX,
                    &[to(TEMPORARY, 1, ALL), from(ADDRESS, 3, PLAIN), from(SAMPLER, 1, PLAIN)],
                ),
                sample,
                step(
                    op::DP3,
                    &[to(TEMPORARY, 2, 8), from(TEMPORARY, 0, PLAIN), from(ADDRESS, 1, PLAIN)],
                ),
                step(
                    op::MAD,
                    &[
                        to(TEMPORARY, 0, RGB),
                        from(TEMPORARY, 2, W),
                        from(INPUT, 0, PLAIN),
                        from(ADDRESS, 2, PLAIN),
                    ],
                ),
                step(op::MUL, &[to(TEMPORARY, 0, 8), from(TEMPORARY, 0, W), from(INPUT, 0, W)]),
                step(op::MUL, &[to(TEMPORARY, 0, 8), from(TEMPORARY, 1, W), from(TEMPORARY, 0, W)]),
                step(op::MOV, &[to(PIXEL_OUT, 0, ALL), from(TEMPORARY, 0, PLAIN)]),
            ],
        );
        assert!(!code.shows(1, true) && code.shows(0, true) && !code.shows(0, false));
        let light = Paint { color: false, ..all((COLOR, 0)) };
        let smoke = look(&code, &[], &[light, all((TEXCOORD, 2))], &[], &Traits::default())
            .expect("a look");
        assert!(smoke.shape && smoke.texture == Some(0));
        assert_eq!((smoke.paint, smoke.paint_alpha), (Some((TEXCOORD, 2)), Some((COLOR, 0))));
        assert_eq!((smoke.tint, smoke.glow), (plain([1.0; 3]), Share::default()));
        assert_eq!(smoke.alpha, Alpha::Texture(1.0));
    }

    #[test]
    fn what_is_around() {
        use register::*;
        let [declare, sample] = texture();
        // The texture under light, and over it a picture of what is around in a tint, in places or everywhere
        let code = |everywhere: bool| {
            let by = if everywhere { from(CONSTANT, 2, PLAIN) } else { from(TEMPORARY, 0, W) };
            let [first, second] = [1, 2].map(|number| from(TEMPORARY, number, PLAIN));
            shader(
                PIXEL,
                &[
                    declare.clone(),
                    step(op::DCL, &[1 << 31 | 3 << 27, to(SAMPLER, 1, ALL)]),
                    sample.clone(),
                    step(
                        op::TEX,
                        &[to(TEMPORARY, 1, ALL), from(ADDRESS, 1, PLAIN), from(SAMPLER, 1, PLAIN)],
                    ),
                    step(op::MUL, &[to(TEMPORARY, 1, RGB), first, from(CONSTANT, 1, PLAIN)]),
                    step(op::MUL, &[to(TEMPORARY, 1, RGB), first, by]),
                    step(
                        op::MAD,
                        &[
                            to(TEMPORARY, 2, RGB),
                            from(TEMPORARY, 0, PLAIN),
                            from(ADDRESS, 2, PLAIN),
                            first,
                        ],
                    ),
                    step(op::MOV, &[to(PIXEL_OUT, 0, ALL), second]),
                ],
            )
        };
        let constants = [[0.0; 4], [0.5, 0.25, 0.25, 0.0], [1.0; 4]];
        let pane = look(&code(true), &constants, &[], &[], &Traits::default()).expect("a look");
        assert_eq!((pane.texture, pane.tint, pane.mirrored), (Some(0), plain([1.0; 3]), 0.5));
        let partly = look(&code(false), &constants, &[], &[], &Traits::default()).expect("a look");
        assert!((partly.mirrored - 0.2).abs() < 1e-6);
    }

    #[test]
    fn one_color() {
        use register::*;
        let code =
            shader(PIXEL, &[step(op::MOV, &[to(PIXEL_OUT, 0, ALL), from(CONSTANT, 3, PLAIN)])]);
        let even = look(&code, &[[0.5; 4]; 4], &[], &[], &Traits::default()).expect("a look");
        assert_eq!(
            (even.texture, even.glow, even.alpha),
            (None, plain([0.5; 3]), Alpha::Even(0.5))
        );
    }

    #[test]
    fn a_dye_by_alpha() {
        use register::*;
        let [declare, sample] = texture();
        // As much of the dye as the texture's alpha says, then light
        let code = shader(
            PIXEL,
            &[
                declare,
                sample,
                step(
                    op::MUL,
                    &[to(TEMPORARY, 1, RGB), from(TEMPORARY, 0, PLAIN), from(CONSTANT, 1, PLAIN)],
                ),
                step(
                    op::LRP,
                    &[
                        to(TEMPORARY, 2, RGB),
                        from(TEMPORARY, 0, W),
                        from(TEMPORARY, 1, PLAIN),
                        from(TEMPORARY, 0, PLAIN),
                    ],
                ),
                step(
                    op::MUL,
                    &[to(TEMPORARY, 2, RGB), from(TEMPORARY, 2, PLAIN), from(ADDRESS, 2, PLAIN)],
                ),
                step(op::MOV, &[to(PIXEL_OUT, 0, ALL), from(TEMPORARY, 2, PLAIN)]),
            ],
        );
        let coat = look(&code, &[[0.0; 4], [0.0, 0.25, 0.5, 1.0]], &[], &[], &Traits::default())
            .expect("a look");
        assert_eq!(coat.tint, Share { plain: [1.0; 3], by_alpha: [-1.0, -0.75, -0.5] });
        assert_eq!(coat.glow, Share::default());
        assert_eq!(layer(&code, &[], &[], &[], &coat), None);
    }

    #[test]
    fn one_texture_over_another() {
        use register::*;
        let [declare, sample] = texture();
        let code = shader(
            PIXEL,
            &[
                declare,
                step(op::DCL, &[1 << 31 | 2 << 27, to(SAMPLER, 1, ALL)]),
                sample,
                step(
                    op::TEX,
                    &[to(TEMPORARY, 1, ALL), from(ADDRESS, 1, PLAIN), from(SAMPLER, 1, PLAIN)],
                ),
                step(
                    op::LRP,
                    &[
                        to(TEMPORARY, 2, RGB),
                        from(TEMPORARY, 1, W),
                        from(TEMPORARY, 1, PLAIN),
                        from(TEMPORARY, 0, PLAIN),
                    ],
                ),
                step(
                    op::MUL,
                    &[to(TEMPORARY, 2, RGB), from(TEMPORARY, 2, PLAIN), from(ADDRESS, 2, PLAIN)],
                ),
                step(op::MOV, &[to(PIXEL_OUT, 0, ALL), from(TEMPORARY, 2, PLAIN)]),
            ],
        );
        let white = look(&code, &[], &[], &[], &Traits::default()).expect("a look");
        assert_eq!((white.texture, white.tint), (Some(0), plain([1.0; 3])));
        let iris = layer(&code, &[], &[], &[], &white).expect("a layer");
        assert_eq!((iris.texture, iris.place), (Some(1), Some((TEXCOORD, 1))));
        assert_eq!((iris.tint, iris.alpha), (plain([1.0; 3]), Alpha::Texture(1.0)));
    }

    #[test]
    fn the_texture_that_says_how_solid() {
        use register::*;
        let [declare, sample] = texture();
        let code = shader(
            PIXEL,
            &[
                declare,
                step(op::DCL, &[1 << 31 | 2 << 27, to(SAMPLER, 1, ALL)]),
                sample,
                step(
                    op::TEX,
                    &[to(TEMPORARY, 1, ALL), from(ADDRESS, 0, PLAIN), from(SAMPLER, 1, PLAIN)],
                ),
                // How much light reaches each part, times the colour, times c1; as solid as the colour's alpha
                step(
                    op::MUL,
                    &[to(TEMPORARY, 2, RGB), from(TEMPORARY, 0, PLAIN), from(TEMPORARY, 1, PLAIN)],
                ),
                step(
                    op::MUL,
                    &[to(TEMPORARY, 2, RGB), from(TEMPORARY, 2, PLAIN), from(CONSTANT, 1, PLAIN)],
                ),
                step(op::MOV, &[to(TEMPORARY, 2, 8), from(TEMPORARY, 1, W)]),
                step(op::MOV, &[to(PIXEL_OUT, 0, ALL), from(TEMPORARY, 2, PLAIN)]),
            ],
        );
        let picked =
            look(&code, &[[0.0; 4], [0.5; 4]], &[], &[], &Traits::default()).expect("a look");
        assert_eq!((picked.texture, picked.place), (Some(1), Some((TEXCOORD, 0))));
    }

    #[test]
    fn a_blend_of_two_colours_by_the_texture_s_alpha() {
        use register::*;
        const NEGATIVE: u32 = 1 << 24;
        // The colour times c0 + a(c1 - c0), with c1 the darker of the two
        let [declare, sample] = texture();
        let code = shader(
            PIXEL,
            &[
                declare,
                sample,
                step(
                    op::ADD,
                    &[
                        to(TEMPORARY, 1, ALL),
                        from(CONSTANT, 1, PLAIN),
                        from(CONSTANT, 0, PLAIN) | NEGATIVE,
                    ],
                ),
                step(
                    op::MAD,
                    &[
                        to(TEMPORARY, 1, ALL),
                        from(TEMPORARY, 0, W),
                        from(TEMPORARY, 1, PLAIN),
                        from(CONSTANT, 0, PLAIN),
                    ],
                ),
                step(
                    op::MUL,
                    &[to(TEMPORARY, 0, RGB), from(TEMPORARY, 0, PLAIN), from(TEMPORARY, 1, PLAIN)],
                ),
                // Lit by something not known
                step(
                    op::MUL,
                    &[to(TEMPORARY, 0, RGB), from(TEMPORARY, 0, PLAIN), from(INPUT, 0, PLAIN)],
                ),
                step(op::MOV, &[to(PIXEL_OUT, 0, ALL), from(TEMPORARY, 0, PLAIN)]),
            ],
        );
        let found =
            look(&code, &[[0.4; 4], [0.1; 4]], &[], &[], &Traits::default()).expect("a look");
        assert_eq!((found.texture, found.alpha), (Some(0), Alpha::Texture(1.0)));
        let near = |a: [f32; 3], b: f32| a.iter().all(|n| (n - b).abs() < 1e-5);
        assert!(near(found.tint.plain, 0.4) && near(found.tint.by_alpha, -0.3), "{:?}", found.tint);
    }

    /// The texture at t0 times what `light` leaves in r1, given out.
    fn lit_by(light: &[Vec<u32>]) -> Code {
        use register::*;
        let [declare, sample] = texture();
        let times = step(
            op::MUL,
            &[to(TEMPORARY, 0, RGB), from(TEMPORARY, 0, PLAIN), from(TEMPORARY, 1, PLAIN)],
        );
        let out = step(op::MOV, &[to(PIXEL_OUT, 0, ALL), from(TEMPORARY, 0, PLAIN)]);
        let steps: Vec<_> = [declare, sample]
            .into_iter()
            .chain(light.iter().cloned())
            .chain([times, out])
            .collect();
        shader(PIXEL, &steps)
    }

    #[test]
    fn a_colour_the_vertex_shader_works_out_is_light() {
        use register::*;
        let alone = lit_by(&[step(op::MOV, &[to(TEMPORARY, 1, ALL), from(INPUT, 0, PLAIN)])]);
        // Weak light that is always there, and more from the vertex shader
        let with_more = lit_by(&[step(
            op::MAD,
            &[
                to(TEMPORARY, 1, ALL),
                from(INPUT, 0, PLAIN),
                from(CONSTANT, 1, PLAIN),
                from(CONSTANT, 0, PLAIN),
            ],
        )]);
        for code in [alone, with_more] {
            let found =
                look(&code, &[[0.1; 4], [1.0; 4]], &[], &[], &Traits::default()).expect("a look");
            assert_eq!(
                (found.texture, found.tint, found.glow),
                (Some(0), plain([1.0; 3]), Share::default())
            );
        }
    }

    /// Twice the texture times c0 blended towards c1, c2 and c3 by a mask at sampler 1, whose weights a colour the
    /// vertex shader worked out moves, lit by something not known.
    fn blend_by_mask() -> Code {
        use register::*;
        const NEGATIVE: u32 = 1 << 24;
        let [declare, sample] = texture();
        let (x, y, z) = (0x00, 0x55, 0xaa);
        let constant = |n: u32| from(CONSTANT, n, PLAIN);
        let r = |n: u32| from(TEMPORARY, n, PLAIN);
        shader(
            PIXEL,
            &[
                declare,
                step(op::DCL, &[1 << 31 | 2 << 27, to(SAMPLER, 1, ALL)]),
                sample,
                // The mask, laid where c4 says, its weights moved by the vertex colour: from 0 to 2
                step(op::MUL, &[to(TEMPORARY, 2, ALL), from(ADDRESS, 0, PLAIN), constant(4)]),
                step(op::TEX, &[to(TEMPORARY, 3, ALL), r(2), from(SAMPLER, 1, PLAIN)]),
                step(
                    op::MAD,
                    &[to(TEMPORARY, 3, ALL), r(3), from(INPUT, 0, W), from(INPUT, 0, PLAIN)],
                ),
                // From c0 towards c1, c2 and c3 by them
                step(op::ADD, &[to(TEMPORARY, 4, ALL), constant(1), constant(0) | NEGATIVE]),
                step(op::MAD, &[to(TEMPORARY, 4, ALL), from(TEMPORARY, 3, x), r(4), constant(0)]),
                step(op::LRP, &[to(TEMPORARY, 4, ALL), from(TEMPORARY, 3, y), constant(2), r(4)]),
                step(op::LRP, &[to(TEMPORARY, 4, ALL), from(TEMPORARY, 3, z), constant(3), r(4)]),
                // Twice the texture times that, lit by something not known
                step(op::MUL, &[to(TEMPORARY, 0, RGB), r(0), r(4)]),
                step(op::ADD, &[to(TEMPORARY, 0, RGB), r(0), r(0)]),
                step(op::MUL, &[to(TEMPORARY, 0, RGB), r(0), from(ADDRESS, 1, PLAIN)]),
                step(op::MOV, &[to(PIXEL_OUT, 0, ALL), r(0)]),
            ],
        )
    }

    #[test]
    fn a_blend_of_near_colours_by_a_mask_is_the_surface_s_own() {
        let constants = [[0.5; 4], [0.4; 4], [0.4; 4], [0.4; 4], [1.0; 4]];
        let found =
            look(&blend_by_mask(), &constants, &[], &[], &Traits::default()).expect("a look");
        assert_eq!(found.texture, Some(0));
        assert!(found.tint.plain.iter().all(|n| (0.6..=1.0).contains(n)), "{:?}", found.tint);
        assert_eq!(found.glow, Share::default());
    }

    #[test]
    fn a_colour_the_vertex_shader_worked_out_moves_a_mask_no_further_than_its_colours() {
        // Greys from a half down to some three tenths: the mask's colours, not light
        let constants = [
            [0.5, 0.5, 0.5, 0.0],
            [0.44, 0.41, 0.33, 0.0],
            [0.43, 0.4, 0.37, 0.0],
            [0.34, 0.29, 0.29, 0.0],
            [1.0; 4],
        ];
        let found =
            look(&blend_by_mask(), &constants, &[], &[], &Traits::default()).expect("a look");
        assert_eq!(found.texture, Some(0));
        assert!(found.tint.plain.iter().all(|n| (0.5..=1.0).contains(n)), "{:?}", found.tint);
        assert_eq!(found.glow, Share::default());
        // A mask full everywhere is the last colour
        let means = [None, Some([1.0; 4])];
        let found =
            look(&blend_by_mask(), &constants, &[], &means, &Traits::default()).expect("a look");
        let last = constants[3].map(|n| 2.0 * n);
        let near = found.tint.plain.iter().zip(last).all(|(n, m)| (n - m).abs() < 1e-5);
        assert!(near, "{:?}", found.tint);
    }

    #[test]
    fn a_light_texture_over_light_that_is_always_there_stays_light() {
        use register::*;
        // A light map, given in 0..1, times a light far brighter than what is always there
        let code = lit_by(&[
            step(op::DCL, &[1 << 31 | 2 << 27, to(SAMPLER, 1, ALL)]),
            step(
                op::TEX,
                &[to(TEMPORARY, 1, ALL), from(ADDRESS, 1, PLAIN), from(SAMPLER, 1, PLAIN)],
            ),
            step(
                op::MAD,
                &[
                    to(TEMPORARY, 1, ALL),
                    from(TEMPORARY, 1, PLAIN),
                    from(CONSTANT, 1, PLAIN),
                    from(CONSTANT, 0, PLAIN),
                ],
            ),
        ]);
        let found =
            look(&code, &[[0.1; 4], [4.0; 4]], &[], &[], &Traits::default()).expect("a look");
        assert_eq!(
            (found.texture, found.tint, found.glow),
            (Some(0), plain([1.0; 3]), Share::default())
        );
    }

    #[test]
    fn a_blend_of_near_colours_by_vertex_colours_is_the_surface_s_own() {
        use register::*;
        const NEGATIVE: u32 = 1 << 24;
        let [declare, sample] = texture();
        let (x, y, z) = (0x00, 0x55, 0xaa);
        let constant = |n: u32| from(CONSTANT, n, PLAIN);
        let r = |n: u32| from(TEMPORARY, n, PLAIN);
        let code = shader(
            PIXEL,
            &[
                declare,
                step(op::DCL, &[1 << 31 | 2 << 27, to(SAMPLER, 1, ALL)]),
                sample,
                // Detail at a place worked out
                step(op::MUL, &[to(TEMPORARY, 2, ALL), from(ADDRESS, 0, PLAIN), constant(4)]),
                step(op::TEX, &[to(TEMPORARY, 3, ALL), r(2), from(SAMPLER, 1, PLAIN)]),
                // From c0 towards c1, c2 and c3 by the three parts of v0
                step(op::ADD, &[to(TEMPORARY, 4, ALL), constant(1), constant(0) | NEGATIVE]),
                step(op::MAD, &[to(TEMPORARY, 4, ALL), from(INPUT, 0, x), r(4), constant(0)]),
                step(op::LRP, &[to(TEMPORARY, 4, ALL), from(INPUT, 0, y), constant(2), r(4)]),
                step(op::LRP, &[to(TEMPORARY, 4, ALL), from(INPUT, 0, z), constant(3), r(4)]),
                // 2 (texture times that + detail - 1/2), lit by something not known
                step(op::MUL, &[to(TEMPORARY, 0, RGB), r(0), r(4)]),
                step(op::ADD, &[to(TEMPORARY, 0, RGB), r(0), r(3)]),
                step(op::ADD, &[to(TEMPORARY, 0, RGB), r(0), constant(5)]),
                step(op::ADD, &[to(TEMPORARY, 0, RGB), r(0), r(0)]),
                step(op::MUL, &[to(TEMPORARY, 0, RGB), r(0), from(ADDRESS, 1, PLAIN)]),
                step(op::MOV, &[to(PIXEL_OUT, 0, ALL), r(0)]),
            ],
        );
        let constants = [[0.5; 4], [0.4; 4], [0.4; 4], [0.4; 4], [60.0; 4], [-0.5; 4]];
        let found = look(&code, &constants, &[], &[], &Traits::default()).expect("a look");
        assert_eq!(found.texture, Some(0));
        assert!(found.tint.plain.iter().all(|n| (0.8..=1.0).contains(n)), "{:?}", found.tint);
        assert_eq!(found.glow, Share::default());
    }

    #[test]
    fn a_blend_of_far_colours_by_a_mask_is_the_blend_by_what_the_mask_has_on_the_whole() {
        use register::*;
        const NEGATIVE: u32 = 1 << 24;
        let [declare, sample] = texture();
        let (x, y, z) = (0x00, 0x55, 0xaa);
        let constant = |n: u32| from(CONSTANT, n, PLAIN);
        let r = |n: u32| from(TEMPORARY, n, PLAIN);
        let code = shader(
            PIXEL,
            &[
                declare,
                step(op::DCL, &[1 << 31 | 2 << 27, to(SAMPLER, 1, ALL)]),
                sample,
                // The mask, times the vertex's alpha and moved by its colour, as most vertices leave it
                step(
                    op::TEX,
                    &[to(TEMPORARY, 3, ALL), from(ADDRESS, 0, PLAIN), from(SAMPLER, 1, PLAIN)],
                ),
                step(
                    op::MAD,
                    &[to(TEMPORARY, 3, ALL), r(3), from(INPUT, 0, W), from(INPUT, 0, PLAIN)],
                ),
                // From a dark red towards another, a third and a grey by it
                step(op::ADD, &[to(TEMPORARY, 4, ALL), constant(1), constant(0) | NEGATIVE]),
                step(op::MAD, &[to(TEMPORARY, 4, ALL), from(TEMPORARY, 3, x), r(4), constant(0)]),
                step(op::LRP, &[to(TEMPORARY, 4, ALL), from(TEMPORARY, 3, y), constant(2), r(4)]),
                step(op::LRP, &[to(TEMPORARY, 4, ALL), from(TEMPORARY, 3, z), constant(3), r(4)]),
                // Twice the texture times that, lit by something not known
                step(op::MUL, &[to(TEMPORARY, 0, RGB), r(0), r(4)]),
                step(op::ADD, &[to(TEMPORARY, 0, RGB), r(0), r(0)]),
                step(op::MUL, &[to(TEMPORARY, 0, RGB), r(0), from(ADDRESS, 1, PLAIN)]),
                step(op::MOV, &[to(PIXEL_OUT, 0, ALL), r(0)]),
            ],
        );
        let constants = [
            [0.2, 0.05, 0.05, 0.0],
            [0.24, 0.06, 0.06, 0.0],
            [0.2, 0.05, 0.05, 0.0],
            [0.4, 0.4, 0.4, 0.0],
        ];
        let paints = [all((COLOR, 0))];
        let means = [None, Some([0.5, 0.25, 0.1, 1.0])];
        let found = look(&code, &constants, &paints, &means, &Traits::default()).expect("a look");
        let first = [0.22, 0.055, 0.055];
        let second = std::array::from_fn::<f32, 3, _>(|i| 0.25 * constants[2][i] + 0.75 * first[i]);
        let blend = second.map(|n| 2.0 * (0.1 * 0.4 + 0.9 * n));
        assert_eq!((found.texture, found.glow, found.paint), (Some(0), Share::default(), None));
        let near = found.tint.plain.iter().zip(blend).all(|(a, b)| (a - b).abs() < 1e-4);
        assert!(near && found.tint.by_alpha == [0.0; 3], "{:?} for {blend:?}", found.tint);
    }

    /// A vertex shader that makes its vertices' colours over, as a mask's: what it gives out with none of them and with
    /// each alone, from the steps that make it only; one that gives them out as they are makes nothing over.
    #[test]
    fn colours_a_vertex_shader_makes_over() {
        use register::*;
        let (x, y, z) = (0x00, 0x55, 0xaa);
        let colour = step(op::DCL, &[1 << 31 | 10, to(INPUT, 0, ALL)]);
        let r = |n: u32| from(TEMPORARY, n, PLAIN);
        let code = shader(
            VERTEX,
            &[
                colour.clone(),
                step(op::MOV, &[to(OUTPUT, 0, ALL), from(CONSTANT, 7, PLAIN)]),
                step(
                    op::MUL,
                    &[to(TEMPORARY, 0, ALL), from(INPUT, 0, x), from(CONSTANT, 1, PLAIN)],
                ),
                step(
                    op::MAD,
                    &[to(TEMPORARY, 0, ALL), from(INPUT, 0, y), from(CONSTANT, 2, PLAIN), r(0)],
                ),
                step(
                    op::MAD,
                    &[to(TEMPORARY, 0, ALL), from(INPUT, 0, z), from(CONSTANT, 3, PLAIN), r(0)],
                ),
                step(op::MOV, &[to(COLOR_OUT, 1, ALL), r(0)]),
            ],
        );
        let constants =
            [[0.0; 4], [0.6, 0.1, 0.1, 1.0], [0.1, 0.5, 0.1, 1.0], [0.2, 0.2, 0.4, 1.0]];
        let (sliced, rows) = code.slice_to((COLOR, 1)).expect("a slice");
        assert_eq!(rows, [1, 2, 3]);
        let corners = vertex_dye(&sliced, &constants, (COLOR, 1)).expect("a dye");
        assert_eq!(corners, [[0.0; 3], [0.6, 0.1, 0.1], [0.1, 0.5, 0.1], [0.2, 0.2, 0.4]]);
        let plain = shader(
            VERTEX,
            &[colour, step(op::MOV, &[to(COLOR_OUT, 1, ALL), from(INPUT, 0, PLAIN)])],
        );
        assert_eq!(vertex_dye(&plain, &constants, (COLOR, 1)), None);
    }

    /// A vertex shader whose colour's alpha is a constant gives every vertex the same; one that hands on the vertices'
    /// own alpha does not.
    #[test]
    fn an_alpha_a_vertex_shader_gives_all_its_vertices() {
        use register::*;
        let colour = step(op::DCL, &[1 << 31 | 10, to(INPUT, 0, ALL)]);
        let constants = [[0.0; 4], [0.2, 0.3, 0.4, 0.35]];
        let even = shader(
            VERTEX,
            &[
                colour.clone(),
                step(
                    op::MUL,
                    &[to(TEMPORARY, 0, ALL), from(INPUT, 0, PLAIN), from(CONSTANT, 1, PLAIN)],
                ),
                step(op::MOV, &[to(COLOR_OUT, 0, 0b0111), from(TEMPORARY, 0, PLAIN)]),
                step(op::MOV, &[to(COLOR_OUT, 0, 0b1000), from(CONSTANT, 1, PLAIN)]),
            ],
        );
        let (sliced, _) = even.slice_to((COLOR, 0)).expect("a slice");
        assert_eq!(vertex_alpha(&sliced, &constants, (COLOR, 0)), Some(0.35));
        let own = shader(
            VERTEX,
            &[
                colour,
                step(
                    op::MUL,
                    &[to(COLOR_OUT, 0, ALL), from(INPUT, 0, PLAIN), from(CONSTANT, 1, PLAIN)],
                ),
            ],
        );
        assert_eq!(vertex_alpha(&own, &constants, (COLOR, 0)), None);
    }

    /// Water drawn over what is behind it: it reads how far that is from the game's picture of it, and the deeper it is
    /// the more it hides it and the more of its deep colour it shows.
    #[test]
    fn water_that_fades_what_is_deep_in_it() {
        use register::*;
        const X: u32 = 1;
        const SATURATE: u32 = 1 << 20;
        let (r, c) = (|n: u32| from(TEMPORARY, n, 0), |n: u32| from(CONSTANT, n, 0));
        let code = shader(
            PIXEL,
            &[
                step(op::DCL, &[1 << 31 | 2 << 27, to(SAMPLER, 1, ALL)]),
                step(
                    op::TEX,
                    &[to(TEMPORARY, 0, ALL), from(ADDRESS, 0, PLAIN), from(SAMPLER, 1, PLAIN)],
                ),
                // (from what the picture holds to how deep, and so many times that, clamped)
                step(op::ADD, &[to(TEMPORARY, 1, X), r(0), c(0) | 1 << 24]),
                step(op::MUL, &[to(TEMPORARY, 2, X) | SATURATE, r(1), from(CONSTANT, 1, 0x55)]),
                step(
                    op::LRP,
                    &[
                        to(TEMPORARY, 3, ALL),
                        r(2),
                        from(CONSTANT, 3, PLAIN),
                        from(CONSTANT, 2, PLAIN),
                    ],
                ),
                step(
                    op::MAD,
                    &[to(TEMPORARY, 4, 8), r(2), from(CONSTANT, 4, 0), from(CONSTANT, 4, 0x55)],
                ),
                step(op::MOV, &[to(PIXEL_OUT, 0, RGB), from(TEMPORARY, 3, PLAIN)]),
                step(op::MOV, &[to(PIXEL_OUT, 0, 8), from(TEMPORARY, 4, W)]),
            ],
        );
        let constants = [
            [0.5; 4],
            [0.0, 0.25, 0.0, 0.0],
            [0.2, 0.18, 0.16, 0.0],
            [0.29, 0.3, 0.29, 0.0],
            [0.7, 0.3, 0.0, 0.0],
        ];
        let fade = fades(&code, &constants, &[], 1).expect("a fade");
        assert_eq!(fade.color, [0.29, 0.3, 0.29]);
        assert!((fade.half - 0.2 / 0.7 / 0.25).abs() < 1e-4, "{fade:?}");
        // (nothing fades by another picture)
        assert_eq!(fades(&code, &constants, &[], 0), None);
    }

    /// A texture whose red, green and blue say how much of each of three colours there is, lit: what is seen is those
    /// colours as the texture has them on the whole, all over; or of a grey texture, it times all three.
    #[test]
    fn a_mask_of_three_colours() {
        use register::*;
        let [declare, sample] = texture();
        let (x, y, z) = (0x00, 0x55, 0xaa);
        let constant = |n: u32| from(CONSTANT, n, PLAIN);
        let r = |n: u32| from(TEMPORARY, n, PLAIN);
        let code = shader(
            PIXEL,
            &[
                declare,
                sample,
                step(op::MUL, &[to(TEMPORARY, 1, RGB), from(TEMPORARY, 0, x), constant(1)]),
                step(op::MAD, &[to(TEMPORARY, 1, RGB), from(TEMPORARY, 0, y), constant(2), r(1)]),
                step(op::MAD, &[to(TEMPORARY, 1, RGB), from(TEMPORARY, 0, z), constant(3), r(1)]),
                step(op::MUL, &[to(TEMPORARY, 1, RGB), r(1), from(ADDRESS, 2, PLAIN)]),
                step(op::MOV, &[to(TEMPORARY, 1, 8), constant(0)]),
                step(op::MOV, &[to(PIXEL_OUT, 0, ALL), r(1)]),
            ],
        );
        let constants = [
            [0.0, 0.0, 0.0, 1.0],
            [0.6, 0.1, 0.1, 0.0],
            [0.1, 0.5, 0.1, 0.0],
            [0.2, 0.2, 0.4, 0.0],
        ];
        let near = |a: [f32; 3], b: [f32; 3]| a.iter().zip(b).all(|(a, b)| (a - b).abs() < 1e-4);
        let mean = [0.5, 0.3, 0.2];
        let found = look(
            &code,
            &constants,
            &[],
            &[Some([mean[0], mean[1], mean[2], 1.0])],
            &Traits::default(),
        )
        .expect("a look");
        let whole = std::array::from_fn(|i| (0..3).map(|j| mean[j] * constants[j + 1][i]).sum());
        assert!(found.shape && found.crossed.is_some(), "{found:?}");
        assert!(near(found.tint.plain, whole), "{:?} for {whole:?}", found.tint);
        assert_eq!((found.tint.by_alpha, found.glow), ([0.0; 3], Share::default()));
        let grey = look(&code, &constants, &[], &[Some([0.4, 0.4, 0.4, 1.0])], &Traits::default())
            .expect("a look");
        let all = std::array::from_fn(|i| (1..4).map(|j| constants[j][i]).sum());
        assert!(!grey.shape && near(grey.tint.plain, all), "{grey:?}");
    }

    #[test]
    fn a_light_texture_stays_light_when_what_it_has_on_the_whole_is_known() {
        use register::*;
        let code = lit_by(&[
            step(op::DCL, &[1 << 31 | 2 << 27, to(SAMPLER, 1, ALL)]),
            step(
                op::TEX,
                &[to(TEMPORARY, 1, ALL), from(ADDRESS, 1, PLAIN), from(SAMPLER, 1, PLAIN)],
            ),
            step(
                op::MAD,
                &[
                    to(TEMPORARY, 1, ALL),
                    from(TEMPORARY, 1, PLAIN),
                    from(CONSTANT, 1, PLAIN),
                    from(CONSTANT, 0, PLAIN),
                ],
            ),
        ]);
        let means = [None, Some([0.5; 4])];
        let found =
            look(&code, &[[0.1; 4], [4.0; 4]], &[], &means, &Traits::default()).expect("a look");
        assert_eq!(
            (found.texture, found.tint, found.glow),
            (Some(0), plain([1.0; 3]), Share::default())
        );
    }

    #[test]
    fn the_surface_s_own_texture_among_others() {
        use register::*;
        let declare = |n: u32| step(op::DCL, &[1 << 31 | 2 << 27, to(SAMPLER, n, ALL)]);
        let sample = |into: u32, place: u32, n: u32| {
            step(
                op::TEX,
                &[
                    to(TEMPORARY, into, ALL),
                    from(place >> 8, place & 0xff, PLAIN),
                    from(SAMPLER, n, PLAIN),
                ],
            )
        };
        let code = shader(
            PIXEL,
            &[
                declare(0),
                declare(1),
                declare(2),
                // Fine detail, laid over many times: its place is worked out
                step(
                    op::MUL,
                    &[to(TEMPORARY, 3, ALL), from(ADDRESS, 0, PLAIN), from(CONSTANT, 0, PLAIN)],
                ),
                sample(0, TEMPORARY << 8 | 3, 0),
                // The surface's own
                sample(1, ADDRESS << 8, 1),
                // And one that adds nothing now
                sample(4, ADDRESS << 8 | 1, 2),
                step(
                    op::MAD,
                    &[
                        to(TEMPORARY, 2, ALL),
                        from(TEMPORARY, 4, PLAIN),
                        from(CONSTANT, 1, PLAIN),
                        from(TEMPORARY, 1, PLAIN),
                    ],
                ),
                step(
                    op::ADD,
                    &[to(TEMPORARY, 2, ALL), from(TEMPORARY, 2, PLAIN), from(TEMPORARY, 0, PLAIN)],
                ),
                step(op::MOV, &[to(PIXEL_OUT, 0, ALL), from(TEMPORARY, 2, PLAIN)]),
            ],
        );
        let found =
            look(&code, &[[60.0; 4], [0.0; 4]], &[], &[], &Traits::default()).expect("a look");
        assert_eq!((found.texture, found.place), (Some(1), Some((TEXCOORD, 0))));
    }

    #[test]
    fn one_ground_goes_over_into_another() {
        use register::*;
        let declare =
            |usage: u32, index: u32, to: u32| step(op::DCL, &[1 << 31 | index << 16 | usage, to]);
        // Its colour is white; how much of the rock shows is the alpha beside the one its vertices have
        let vertices = shader(
            0xfffe_0300,
            &[
                declare(0, 0, to(INPUT, 0, ALL)),
                declare(COLOR.into(), 0, to(INPUT, 1, ALL)),
                declare(COLOR.into(), 0, to(OUTPUT, 6, ALL)),
                declare(COLOR.into(), 1, to(OUTPUT, 7, ALL)),
                step(op::DEF, &[to(CONSTANT, 0, ALL), 1.0_f32.to_bits(), 0, 0, 0]),
                step(op::MOV, &[to(OUTPUT, 6, ALL), from(CONSTANT, 0, 0)]),
                step(op::MOV, &[to(OUTPUT, 7, 1), from(INPUT, 1, W)]),
                step(op::MOV, &[to(OUTPUT, 7, 14), from(INPUT, 0, PLAIN)]),
            ],
        );
        let paints = vertices.paints();
        assert_eq!(paints, [all((COLOR, 0))]);

        let sampler = |number: u32| step(op::DCL, &[1 << 31 | 2 << 27, to(SAMPLER, number, ALL)]);
        let sample = |number: u32, place: u32, at: u32| {
            let at = [from(INPUT, place, PLAIN), from(SAMPLER, at, PLAIN)];
            step(op::TEX, &[to(TEMPORARY, number, ALL), at[0], at[1]])
        };
        let by = |number: u32, what: u32| {
            step(op::MUL, &[to(TEMPORARY, number, RGB), from(TEMPORARY, number, PLAIN), what])
        };
        let numbers = [[1.0; 4], [1.0; 4], [1.0; 4], [0.5; 4]];
        // The same as `lrp`, and as it is written out
        let fades = [
            vec![step(
                op::LRP,
                &[
                    to(TEMPORARY, 3, RGB),
                    from(INPUT, 5, 0),
                    from(TEMPORARY, 2, PLAIN),
                    from(TEMPORARY, 1, PLAIN),
                ],
            )],
            vec![
                step(
                    op::SUB,
                    &[to(TEMPORARY, 3, RGB), from(TEMPORARY, 2, PLAIN), from(TEMPORARY, 1, PLAIN)],
                ),
                step(
                    op::MAD,
                    &[
                        to(TEMPORARY, 3, RGB),
                        from(INPUT, 5, 0),
                        from(TEMPORARY, 3, PLAIN),
                        from(TEMPORARY, 1, PLAIN),
                    ],
                ),
            ],
        ];
        let masked = vec![
            sample(4, 0, 3),
            step(op::ADD, &[to(TEMPORARY, 5, 4), from(TEMPORARY, 4, 0), from(TEMPORARY, 4, 0x55)]),
            step(
                op::ADD,
                &[to(TEMPORARY, 5, 1), from(TEMPORARY, 4, 0) | 1 << 24, from(TEMPORARY, 4, 0x55)],
            ),
            step(
                op::ADD,
                &[to(TEMPORARY, 5, 2), from(TEMPORARY, 5, 0xaa), from(TEMPORARY, 5, 0) | 1 << 24],
            ),
            step(
                op::ADD,
                &[to(TEMPORARY, 5, 1), from(TEMPORARY, 5, 0) | 1 << 24, from(INPUT, 5, 0)],
            ),
            step(op::RCP, &[to(TEMPORARY, 5, 2), from(TEMPORARY, 5, 0x55)]),
            step(
                op::MUL,
                &[to(TEMPORARY, 5, 1) | 1 << 20, from(TEMPORARY, 5, 0), from(TEMPORARY, 5, 0x55)],
            ),
            step(
                op::LRP,
                &[
                    to(TEMPORARY, 3, RGB),
                    from(TEMPORARY, 5, 0),
                    from(TEMPORARY, 2, PLAIN),
                    from(TEMPORARY, 1, PLAIN),
                ],
            ),
        ];
        for fade in fades.into_iter().chain([masked]) {
            let mut steps = vec![
                declare(TEXCOORD.into(), 0, to(INPUT, 0, 3)),
                declare(TEXCOORD.into(), 2, to(INPUT, 2, 3)),
                declare(TEXCOORD.into(), 4, to(INPUT, 3, 8)),
                declare(COLOR.into(), 0, to(INPUT, 4, RGB)),
                declare(COLOR.into(), 1, to(INPUT, 5, 1)),
                sampler(0),
                sampler(1),
                sampler(3),
                sampler(7),
                sampler(12),
                sample(1, 0, 0),
                sample(2, 0, 7),
            ];
            steps.extend(fade);
            steps.extend([
                by(3, from(INPUT, 4, PLAIN)),
                // What is seen of it from near, and the light on it
                sample(1, 2, 12),
                by(3, from(TEMPORARY, 1, PLAIN)),
                sample(1, 2, 1),
                by(3, from(TEMPORARY, 1, PLAIN)),
                // So bright, and then the fog before it
                step(
                    op::MUL,
                    &[to(TEMPORARY, 1, RGB), from(TEMPORARY, 3, PLAIN), from(CONSTANT, 2, 0)],
                ),
                step(
                    op::MAD,
                    &[
                        to(TEMPORARY, 3, RGB),
                        from(TEMPORARY, 3, PLAIN),
                        from(CONSTANT, 2, 0) | 1 << 24,
                        from(CONSTANT, 3, PLAIN),
                    ],
                ),
                step(
                    op::MAD,
                    &[
                        to(PIXEL_OUT, 0, RGB),
                        from(INPUT, 3, W),
                        from(TEMPORARY, 3, PLAIN),
                        from(TEMPORARY, 1, PLAIN),
                    ],
                ),
            ]);
            let code = shader(0xffff_0300, &steps);
            assert_eq!(code.mix(), Some(Mix { texture: 7, by: (COLOR, 1), part: 0 }));
            let grass = look(&code, &numbers, &paints, &[], &Traits::default()).expect("a look");
            assert_eq!((grass.texture, grass.place), (Some(0), Some((TEXCOORD, 0))));
            assert_eq!((grass.tint, grass.paint), (plain([1.0; 3]), Some((COLOR, 0))));
            assert_eq!(layer(&code, &numbers, &paints, &[], &grass), None);
        }
    }

    #[test]
    fn colors_of_vertices() {
        use register::*;
        let declare = |usage: u32, index: u32, number: u32| {
            step(op::DCL, &[1 << 31 | index << 16 | usage, to(INPUT, number, ALL)])
        };
        let code = shader(
            VERTEX,
            &[
                declare(0, 0, 0),
                declare(COLOR.into(), 0, 1),
                declare(NORMAL.into(), 0, 2),
                step(
                    op::DP3,
                    &[to(TEMPORARY, 0, ALL), from(INPUT, 2, PLAIN), from(CONSTANT, 4, PLAIN)],
                ),
                step(
                    op::MUL,
                    &[to(OUTPUT, 1, ALL), from(INPUT, 1, PLAIN), from(TEMPORARY, 0, PLAIN)],
                ),
                step(
                    op::MUL,
                    &[to(OUTPUT, 2, ALL), from(INPUT, 1, PLAIN), from(CONSTANT, 4, PLAIN)],
                ),
                // Weaker, the further away it is
                step(op::MUL, &[to(OUTPUT, 3, ALL), from(INPUT, 1, PLAIN), from(INPUT, 0, PLAIN)]),
                step(op::MOV, &[to(OUTPUT, 0, 3), from(INPUT, 0, PLAIN)]),
            ],
        );
        assert_eq!(code.paints(), [(TEXCOORD, 2), (TEXCOORD, 3)].map(all));
        assert_eq!(code.matrices(), None);
    }

    #[test]
    fn places_of_matrices() {
        use register::*;
        let rows = |to_kind: u32, to_number: u32, from_kind: u32, first: u32, count: u32| {
            (0..count).map(move |i| {
                let matrix = from(CONSTANT, first + i, PLAIN);
                step(op::DP4, &[to(to_kind, to_number, 1 << i), from(from_kind, 0, PLAIN), matrix])
            })
        };
        let moved: Vec<_> = rows(TEMPORARY, 0, INPUT, 58, 3)
            .chain(rows(POSITION_OUT, 0, TEMPORARY, 8, 4))
            .collect();
        let found = Matrices { picture: 8, from_world: true, model: Some(58), world: None };
        assert_eq!(shader(VERTEX, &moved).matrices(), Some(found));
        let straight: Vec<_> = rows(POSITION_OUT, 0, INPUT, 4, 4).collect();
        let found = Matrices { picture: 4, from_world: false, model: None, world: None };
        assert_eq!(shader(VERTEX, &straight).matrices(), Some(found));
        // The same, with the places unpacked first and the picture's passed through a register
        let unpacked: Vec<_> = [step(
            op::MAD,
            &[
                to(TEMPORARY, 0, ALL),
                from(INPUT, 1, PLAIN),
                from(CONSTANT, 3, 0),
                from(INPUT, 0, PLAIN),
            ],
        )]
        .into_iter()
        .chain(rows(TEMPORARY, 1, TEMPORARY, 4, 4))
        .chain([step(op::MOV, &[to(POSITION_OUT, 0, ALL), from(TEMPORARY, 1, PLAIN)])])
        .collect();
        assert_eq!(shader(VERTEX, &unpacked).matrices(), Some(found));
        // The same unpacked places, also taken into the world for light: those rows are the world's
        let lit: Vec<_> =
            unpacked.iter().cloned().chain(rows(TEMPORARY, 2, TEMPORARY, 12, 4)).collect();
        let found = Matrices { world: Some((12, 4)), ..found };
        assert_eq!(shader(VERTEX, &lit).matrices(), Some(found));
        // But not where the place was changed in between, nor where two registers say otherwise
        let changed: Vec<_> = unpacked
            .iter()
            .cloned()
            .chain([step(op::MOV, &[to(TEMPORARY, 0, ALL), from(INPUT, 1, PLAIN)])])
            .chain(rows(TEMPORARY, 2, TEMPORARY, 12, 4))
            .collect();
        let none = Matrices { world: None, ..found };
        assert_eq!(shader(VERTEX, &changed).matrices(), Some(none));
        let two: Vec<_> = lit.iter().cloned().chain(rows(TEMPORARY, 3, TEMPORARY, 20, 3)).collect();
        assert_eq!(shader(VERTEX, &two).matrices(), Some(none));
    }

    #[test]
    fn what_places_are_made_from() {
        use register::*;
        const TEXCOORD_OUT: u32 = OUTPUT;
        const PICKED: u32 = 1 << 13;
        let rows = |to_kind: u32, from_kind: u32, first: u32, count: u32, picked: bool| {
            (0..count).map(move |i| {
                let matrix = from(CONSTANT, first + i, PLAIN);
                let mut parts = vec![to(to_kind, 0, 1 << i), from(from_kind, 0, PLAIN)];
                match picked {
                    true => parts.extend([matrix | PICKED, from(ADDRESS, 0, 0)]),
                    false => parts.push(matrix),
                }
                step(op::DP4, &parts)
            })
        };
        let light = step(
            op::MUL,
            &[to(COLOR_OUT, 0, ALL), from(INPUT, 2, PLAIN), from(CONSTANT, 30, PLAIN)],
        );
        let place = step(
            op::ADD,
            &[to(TEXCOORD_OUT, 0, 3), from(INPUT, 1, PLAIN), from(CONSTANT, 48, PLAIN)],
        );
        let given = |meaning: Meaning, number: u32| {
            let what = 1 << 31 | u32::from(meaning.1) << 16 | u32::from(meaning.0);
            step(op::DCL, &[what, to(INPUT, number, ALL)])
        };
        let steps = |picked| -> Vec<_> {
            let placed = rows(TEMPORARY, INPUT, 58, 3, picked);
            let seen = rows(POSITION_OUT, TEMPORARY, 8, 4, false);
            let meanings = [(0, 0), (TEXCOORD, 0), (2, 0)];
            let given =
                meanings.into_iter().zip(0..).map(|(meaning, number)| given(meaning, number));
            given.chain(placed).chain(seen).chain([light.clone(), place.clone()]).collect()
        };
        let plain = shader(VERTEX, &steps(false));
        let some = |_: usize, _: usize| false;
        let by = |outputs: &[(Meaning, Range<usize>)]| plain.made(outputs, some).expect("plain").by;
        assert_eq!(by(&[]), [8, 9, 10, 11, 58, 59, 60]);
        assert_eq!(by(&[((TEXCOORD, 0), 0..2)]), [8, 9, 10, 11, 48, 58, 59, 60]);
        assert_eq!(by(&[((TEXCOORD, 0), 2..4)]), [8, 9, 10, 11, 58, 59, 60]);
        assert_eq!(by(&[((COLOR, 0), 0..4)]), [8, 9, 10, 11, 30, 58, 59, 60]);
        // With a matrix picked for each vertex
        let scale = |by: f32| {
            let by = [by; 4].map(f32::to_bits);
            let own = step(op::DEF, &[&[to(CONSTANT, 1, ALL)], &by[..]].concat());
            let input = from(INPUT, 2, PLAIN);
            let times = step(op::MUL, &[to(TEMPORARY, 3, ALL), input, from(CONSTANT, 1, 0)]);
            [own, times, step(46, &[to(ADDRESS, 0, ALL), from(TEMPORARY, 3, PLAIN)])]
        };
        for (by, stride) in [(765.006, Some(3)), (4.0, Some(4)), (2.5, None)] {
            let picked = shader(VERTEX, &[&scale(by)[..], &steps(true)].concat());
            let made = picked.made(&[], some).expect("no more than was said");
            assert_eq!(made.by, [8, 9, 10, 11, 58, 59, 60]);
            assert_eq!(made.onwards, [58, 59, 60]);
            assert_eq!(made.inputs, [(0, 0), (2, 0)]);
            assert_eq!(picked.stride(), stride.map(|stride| ((2, 0), stride)));
        }
        // What is added to a place only as far as the game says
        let moved = step(
            op::MAD,
            &[
                to(TEMPORARY, 0, ALL),
                from(INPUT, 3, PLAIN),
                from(CONSTANT, 3, 0),
                from(INPUT, 0, PLAIN),
            ],
        );
        let seen = rows(POSITION_OUT, TEMPORARY, 8, 4, false);
        let adds = [given((0, 0), 0), given((0, 1), 3), moved];
        let moves = shader(VERTEX, &adds.into_iter().chain(seen).collect::<Vec<_>>());
        let [off, on] = [true, false].map(|none| moves.made(&[], |_, _| none).expect("plain"));
        assert_eq!((off.by, off.inputs), (vec![3, 8, 9, 10, 11], vec![(0, 0)]));
        assert_eq!((on.by, on.inputs), (vec![3, 8, 9, 10, 11], vec![(0, 0), (0, 1)]));
        // Whether the game says yes or no to this is not known here
        let asked = [step(op::IF, &[from(14, 0, 0)])];
        let asked: Vec<_> =
            asked.into_iter().chain(steps(false)).chain([step(op::ENDIF, &[])]).collect();
        assert_eq!(shader(VERTEX, &asked).made(&[], some), None);
    }

    #[test]
    fn nothing_of_the_kind() {
        assert!(Code::read(&[]).is_none());
        assert!(Code::read(&[0xffff_0101, op::END]).is_none());
        assert!(Code::read(&[PIXEL, op::MOV | 9 << 24, 1]).is_none());
    }
}
