//! Reads what a game's own shaders do to a surface's texture on its way to the picture. Constants that colour it are a
//! tint; what reaches the picture with nothing unknown on the way gives its own light; anything else it is multiplied
//! with is light that falls on it, or a texture of another kind.

use std::collections::HashMap;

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
    pub const M3X2: u32 = 24;
    pub const CALL: u32 = 25;
    pub const CALLNZ: u32 = 26;
    pub const LOOP: u32 = 27;
    pub const ENDLOOP: u32 = 29;
    pub const DCL: u32 = 31;
    pub const POW: u32 = 32;
    pub const ABS: u32 = 35;
    pub const REP: u32 = 38;
    pub const ENDREP: u32 = 39;
    pub const IF: u32 = 40;
    pub const IFC: u32 = 41;
    pub const ELSE: u32 = 42;
    pub const ENDIF: u32 = 43;
    pub const DEFB: u32 = 47;
    pub const DEFI: u32 = 48;
    pub const TEXKILL: u32 = 65;
    pub const TEX: u32 = 66;
    pub const CND: u32 = 80;
    pub const DEF: u32 = 81;
    pub const CMP: u32 = 88;
    pub const TEXLDD: u32 = 93;
    pub const TEXLDL: u32 = 95;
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
                    };
                    let writes = !matches!(
                        op,
                        op::CALL..=op::ENDLOOP | op::REP..=op::IFC | op::ELSE | op::ENDIF | op::TEXKILL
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
        Some(code)
    }

    /// The places it reads flat textures at.
    pub fn textures(&self) -> &[usize] {
        &self.flat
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
        Some(Matrices { picture: first, from_world, model: model.filter(|_| from_world) })
    }

    /// Which of a vertex shader's outputs are the colour a vertex was given, or the same all over: those that may come
    /// from its first colour, and know nothing of the way the surface faces or of light baked into its vertices. (That
    /// colour may be weaker here than there, as that of sparks is that go out far away.)
    pub fn paints(&self) -> Vec<Paint> {
        const PAINT: u8 = 1;
        const SHADE: u8 = 2;
        const OTHER: u8 = 4;
        let mut registers: HashMap<(u32, usize), [u8; 4]> = HashMap::new();
        for ((kind, number), meaning) in &self.inputs {
            let what = match meaning {
                (COLOR, 0) => PAINT,
                (COLOR | NORMAL | TANGENT | BINORMAL, _) => SHADE,
                _ => OTHER,
            };
            registers.insert((*kind, *number), [what; 4]);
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
            let color = colors & SHADE == 0 && (colors & PAINT != 0 || colors & OTHER == 0);
            let alpha = held[3] & SHADE == 0 && (held[3] & PAINT != 0 || color);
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
const DEGREES: usize = 4;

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
}

impl Value {
    fn paint(at: usize, alpha: bool) -> u32 {
        1 << (2 * at.min(15) + usize::from(alpha))
    }

    fn known(value: f32) -> Self {
        Value { known: Some(value), ..Value::default() }
    }

    fn scaled(self, by: f32) -> Self {
        if by == 0.0 {
            return Value::known(0.0);
        }
        Value {
            known: self.known.map(|known| known * by),
            part: self.part.map(|(which, share)| (which, share.map(|row| row.map(|n| n * by)))),
            paints: self.paints,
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
                const ALPHA: usize = 3;
                // A colour times the alpha beside it; a colour times itself stays one
                let by_alpha = usize::from((first == ALPHA) != (second == ALPHA));
                let mut share = [[0.0; DEGREES]; 2];
                for (i, j) in (0..2 * DEGREES).flat_map(|i| (0..2 * DEGREES).map(move |j| (i, j))) {
                    let row = (i / DEGREES + j / DEGREES + by_alpha).min(1);
                    let degree = (i % DEGREES + j % DEGREES).min(DEGREES - 1);
                    share[row][degree] += x[i / DEGREES][i % DEGREES] * y[j / DEGREES][j % DEGREES];
                }
                Some((if first == ALPHA { second } else { first }, share))
            }
        };
        Value { known: None, part, paints }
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
                Value { known: Some(a + b), part: None, paints: self.paints | other.paints }
            }
            (
                a @ Value { part: Some((which, x)), .. },
                b @ Value { part: Some((other, y)), .. },
            ) => {
                let share = match which == other {
                    true => std::array::from_fn(|k| std::array::from_fn(|i| x[k][i] + y[k][i])),
                    false => x,
                };
                Value { known: None, part: Some((which, share)), paints: a.paints | b.paints }
            }
            // What is added to the texture's part is light of another kind
            (a @ Value { part: Some(_), .. }, _) => a,
            (_, b @ Value { part: Some(_), .. }) => b,
            _ => Value::default(),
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
    /// Its texture only says how solid it is, or which way it faces, and nothing of its colour.
    pub shape: bool,
    /// Something else is laid over it, as far as that is solid.
    covered: bool,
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

/// Puts together what a pixel shader does, with the constants it is used with and the vertex colours it is given.
/// `None`: there is no telling.
pub fn look(code: &Code, constants: &[[f32; 4]], paints: &[Paint]) -> Option<Look> {
    if !code.pixel {
        return None;
    }
    let mut bound: Vec<usize> = code.flat.clone();
    bound.sort_unstable();
    let textured = bound.iter().find_map(|sampler| shown(code, constants, paints, Some(*sampler)));
    let shaped = || bound.iter().find_map(|sampler| shape(code, constants, paints, *sampler));
    let mut found = textured.or_else(shaped).or_else(|| shown(code, constants, paints, None))?;
    found.mirrored = mirrored(code, constants);
    Some(found)
}

/// How much of a picture of what is around a shader adds to what it shows.
fn mirrored(code: &Code, constants: &[[f32; 4]]) -> f32 {
    // Where something unknown has a say in it, that is mostly a texture which is dark in most places
    const PARTLY: f32 = 0.4;
    let most = |share: Share| {
        (0..3).map(|i| share.plain[i].max(share.plain[i] + share.by_alpha[i])).fold(0.0, f32::max)
    };
    let looks = code.around.iter().filter_map(|at| shown(code, constants, &[], Some(*at)));
    let each = looks.map(|look| most(look.glow).max(most(look.tint) * PARTLY));
    each.fold(0.0, f32::max).min(1.0)
}

/// A second texture that the same draw lays over the one in `under`, as solid as its own alpha says.
pub fn layer(code: &Code, constants: &[[f32; 4]], paints: &[Paint], under: &Look) -> Option<Look> {
    if !under.covered {
        return None;
    }
    let others = code.flat.iter().filter(|sampler| Some(**sampler) != under.texture);
    let mut looks = others.filter_map(|sampler| shown(code, constants, paints, Some(*sampler)));
    let solid = |share: Share| Share { plain: share.by_alpha, by_alpha: [0.0; 3] };
    looks
        .find(|look| look.place.is_some() && look.tint.is_layer() && look.glow == Share::default())
        .map(|look| Look { tint: solid(look.tint), alpha: Alpha::Texture(1.0), ..look })
}

/// One that gets only its shape from a texture, as smoke does that is drawn with a light and a side: lit matter in the
/// colour of its vertices.
fn shape(code: &Code, constants: &[[f32; 4]], paints: &[Paint], texture: usize) -> Option<Look> {
    if code.shows(texture, false) {
        return None;
    }
    let (out, place) = run(code, constants, paints, Some(texture))?;
    let Value { part: Some((3, _)), .. } = out[3] else { return None };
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
        shape: true,
        covered: false,
    })
}

/// What a shader gives out, as far as it can be told, and the place it reads the texture at.
fn run(
    code: &Code,
    constants: &[[f32; 4]],
    paints: &[Paint],
    texture: Option<usize>,
) -> Option<([Value; 4], Option<Meaning>)> {
    let mut registers: HashMap<(u32, usize), [Value; 4]> = HashMap::new();
    let mut place = None;
    let mut depth = 0;
    for step in &code.steps {
        match step.op {
            op::IF | op::IFC => depth += 1,
            op::ENDIF => depth -= 1,
            op::ELSE | op::TEXKILL => {}
            op::CALL | op::CALLNZ | op::LOOP | op::REP => return None,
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
                    let own = code.own.get(&source.number);
                    let value = own.or_else(|| constants.get(source.number));
                    value.map_or(Value::default(), |value| Value::known(value[i]))
                }
                register::INPUT | register::ADDRESS => {
                    let meaning = code.meaning(source.kind, source.number);
                    let at = paints.iter().position(|paint| Some(paint.meaning) == meaning);
                    let has =
                        |at: &usize| if i == 3 { paints[*at].alpha } else { paints[*at].color };
                    at.filter(has).map_or(Value::default(), |at| Value {
                        known: Some(1.0),
                        part: None,
                        paints: Value::paint(at, i == 3),
                    })
                }
                kind => registers.get(&(kind, source.number)).map_or(Value::default(), |r| r[i]),
            };
            let value = match source.absolute {
                true => Value { known: value.known.map(f32::abs), ..value },
                false => value,
            };
            if source.negative { value.scaled(-1.0) } else { value }
        };
        let of = |n: usize, i: usize| step.sources.get(n).map_or(Value::default(), |s| read(s, i));
        let dot = |count: usize| {
            let parts = (0..count).map(|i| of(0, i).times(of(1, i)));
            let known: Option<f32> = parts.map(|part| part.known).sum();
            known.map_or(Value::default(), Value::known)
        };
        let value = |i: usize| match step.op {
            op::MOV => of(0, i),
            op::ADD => of(0, i).plus(of(1, i)),
            op::SUB => of(0, i).plus(of(1, i).scaled(-1.0)),
            op::MUL => of(0, i).times(of(1, i)),
            op::MAD => of(0, i).times(of(1, i)).plus(of(2, i)),
            op::LRP => {
                let rest = of(0, i).scaled(-1.0).plus(Value::known(1.0));
                match of(0, i).known {
                    Some(_) => of(0, i).times(of(1, i)).plus(rest.times(of(2, i))),
                    // a + w(b - a), with w not known
                    None => of(0, i).times(of(1, i).plus(of(2, i).scaled(-1.0))).plus(of(2, i)),
                }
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
                if from != texture || texture.is_none() {
                    return Value::default();
                }
                let mut share = [[0.0; DEGREES]; 2];
                share[0][0] = 1.0;
                let which = step.sources[1].from[i];
                Value { known: None, part: Some((which, share)), paints: 0 }
            }
            _ => Value::default(),
        };
        let mut values: [Value; 4] = std::array::from_fn(value);
        if step.clamped {
            values = values.map(|v| Value { known: v.known.map(|x| x.clamp(0.0, 1.0)), ..v });
        }
        if step.op == op::TEX
            && place.is_none()
            && let [at, sampler, ..] = step.sources[..]
            && Some(sampler.number) == texture
            && at.from[..2] == [0, 1]
        {
            place = code.meaning(at.kind, at.number);
        }
        let held = registers.entry((step.kind, step.number)).or_default();
        for i in (0..4).filter(|i| step.mask[*i]) {
            held[i] = if depth > 0 { values[i].or(held[i]) } else { values[i] };
        }
    }

    Some((*registers.get(&(register::PIXEL_OUT, 0))?, place))
}

/// How many times as small a number counts as none.
const LEAST: f32 = 1e-6;

fn solid(alpha: Value) -> Alpha {
    match alpha {
        Value { part: Some((3, share)), .. } => {
            let every = (0..DEGREES).map(|degree| share[0][degree].max(share[1][degree]));
            Alpha::Texture(every.into_iter().find(|n| *n > LEAST).unwrap_or(1.0))
        }
        Value { known: Some(known), .. } => Alpha::Even(known),
        _ => Alpha::Texture(1.0),
    }
}

fn shown(
    code: &Code,
    constants: &[[f32; 4]],
    paints: &[Paint],
    texture: Option<usize>,
) -> Option<Look> {
    let (out, place) = run(code, constants, paints, texture)?;
    let mut look = Look {
        texture,
        place,
        tint: Share::default(),
        glow: Share::default(),
        alpha: solid(out[3]),
        paint: None,
        paint_alpha: None,
        mirrored: 0.0,
        shape: false,
        covered: false,
    };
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

#[cfg(test)]
mod tests {
    use super::*;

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

    fn reg(kind: u32, number: u32) -> u32 {
        1 << 31 | (kind & 7) << 28 | (kind & 0x18) << 8 | number
    }
    fn to(kind: u32, number: u32, mask: u32) -> u32 {
        reg(kind, number) | mask << 16
    }
    fn from(kind: u32, number: u32, swizzle: u32) -> u32 {
        reg(kind, number) | swizzle << 16
    }
    fn step(op: u32, parts: &[u32]) -> Vec<u32> {
        [&[op | (parts.len() as u32) << 24], parts].concat()
    }
    fn shader(version: u32, steps: &[Vec<u32>]) -> Code {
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
        let lit = look(&code, &constants, &[]).expect("a look");
        assert_eq!((lit.tint, lit.glow), (plain([1.0, 0.25, 0.5]), Share::default()));
        assert_eq!((lit.alpha, lit.paint), (Alpha::Texture(0.75), None));
        assert_eq!((lit.texture, lit.place), (Some(0), Some((TEXCOORD, 0))));
        // The same, with the vertices' own colour where the light was
        let painted = look(&code, &constants, &[all((TEXCOORD, 2))]).expect("a look");
        assert_eq!((painted.tint, painted.glow), (Share::default(), plain([1.0, 0.25, 0.5])));
        assert_eq!(painted.paint, Some((TEXCOORD, 2)));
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
        let flame = look(&code, &[[3.0; 4]], &[all((COLOR, 0))]).expect("a look");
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
        let smoke = look(&code, &[], &[light, all((TEXCOORD, 2))]).expect("a look");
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
        let pane = look(&code(true), &constants, &[]).expect("a look");
        assert_eq!((pane.texture, pane.tint, pane.mirrored), (Some(0), plain([1.0; 3]), 0.5));
        let partly = look(&code(false), &constants, &[]).expect("a look");
        assert!((partly.mirrored - 0.2).abs() < 1e-6);
    }

    #[test]
    fn one_color() {
        use register::*;
        let code =
            shader(PIXEL, &[step(op::MOV, &[to(PIXEL_OUT, 0, ALL), from(CONSTANT, 3, PLAIN)])]);
        let even = look(&code, &[[0.5; 4]; 4], &[]).expect("a look");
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
        let coat = look(&code, &[[0.0; 4], [0.0, 0.25, 0.5, 1.0]], &[]).expect("a look");
        assert_eq!(coat.tint, Share { plain: [1.0; 3], by_alpha: [-1.0, -0.75, -0.5] });
        assert_eq!(coat.glow, Share::default());
        assert_eq!(layer(&code, &[], &[], &coat), None);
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
        let white = look(&code, &[], &[]).expect("a look");
        assert_eq!((white.texture, white.tint), (Some(0), plain([1.0; 3])));
        let iris = layer(&code, &[], &[], &white).expect("a layer");
        assert_eq!((iris.texture, iris.place), (Some(1), Some((TEXCOORD, 1))));
        assert_eq!((iris.tint, iris.alpha), (plain([1.0; 3]), Alpha::Texture(1.0)));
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
        let found = Matrices { picture: 8, from_world: true, model: Some(58) };
        assert_eq!(shader(VERTEX, &moved).matrices(), Some(found));
        let straight: Vec<_> = rows(POSITION_OUT, 0, INPUT, 4, 4).collect();
        let found = Matrices { picture: 4, from_world: false, model: None };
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
    }

    #[test]
    fn nothing_of_the_kind() {
        assert!(Code::read(&[]).is_none());
        assert!(Code::read(&[0xffff_0101, op::END]).is_none());
        assert!(Code::read(&[PIXEL, op::MOV | 9 << 24, 1]).is_none());
    }
}
