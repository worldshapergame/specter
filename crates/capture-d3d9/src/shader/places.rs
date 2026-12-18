//! Where a pixel shader reads its flat textures, and what those places are made of: where the pixel is in the picture,
//! what other textures say, how the surface faces the eye.

use super::{COLOR, Code, Meaning, Source, TEXCOORD, across, op, register};
use std::collections::HashMap;

/// One reading of a flat texture by a pixel shader.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Reading {
    pub sampler: usize,
    /// Its place is where the pixel is in the picture: the pixel's own position, or a value between the shaders over
    /// its own w.
    pub on_screen: bool,
    /// The textures whose colours move the place, a bit for each sampler.
    pub moved_by: u32,
    /// The place is made with the dot product of two things that change over the surface: how it faces the eye.
    pub facing: bool,
    /// The place is made of a constant less (or plus) something that changes over the surface, as the way from the
    /// surface to the eye is: that constant.
    pub apart: Option<u16>,
    /// The values between the shaders the place is made of, as [`Code::meanings`] takes them.
    pub inputs: u32,
}

/// What a value is made of, as far as places go.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
struct Roots {
    /// Textures read, a bit for each sampler.
    textures: u32,
    /// Something that changes from pixel to pixel: a value between the shaders, or where the pixel is.
    varying: bool,
    /// Where the pixel is in the picture.
    screen: bool,
    /// One over the w of a value between the shaders: what divides a place in the picture by its depth. (Games that
    /// hand over only x, y and w of that place put its w in z)
    over_w: bool,
    facing: bool,
    /// A constant was taken from, or added to, something that changes: that constant.
    apart: Option<u16>,
    /// Values between the shaders: a bit for each input register, from 16 those of model 2's texture places.
    inputs: u32,
}

impl Roots {
    fn and(self, other: Roots) -> Roots {
        Roots {
            textures: self.textures | other.textures,
            varying: self.varying || other.varying,
            screen: self.screen || other.screen,
            over_w: self.over_w || other.over_w,
            facing: self.facing || other.facing,
            apart: self.apart.or(other.apart),
            inputs: self.inputs | other.inputs,
        }
    }

    fn changes(&self) -> bool {
        self.varying || self.textures != 0
    }
}

fn texture_read(op: u32) -> bool {
    matches!(op, op::TEX | op::TEXLDD | op::TEXLDL)
}

/// `texld` divides its place by its w first.
const PROJECTED: u32 = 1;

/// The constant an addition or subtraction takes from, or adds to, something that `changes` says changes: as the eye's
/// place less the surface's.
fn apart(op: u32, sources: &[Source], changes: impl Fn(&Source) -> bool) -> Option<u16> {
    if !matches!(op, op::ADD | op::SUB) {
        return None;
    }
    let constant = |source: &Source| source.kind == register::CONSTANT && !source.onwards;
    let (a, b) = (sources.first()?, sources.get(1)?);
    let (fixed, other) = match (constant(a), constant(b)) {
        (true, false) => (a, b),
        (false, true) => (b, a),
        _ => return None,
    };
    changes(other).then_some(fixed.number as u16)
}

impl Code {
    /// Its readings of flat textures, in order, and what their places are made of. Steps that are only done
    /// sometimes count as done.
    pub fn readings(&self) -> Vec<Reading> {
        let mut found = Vec::new();
        if !self.pixel {
            return found;
        }
        let mut registers: HashMap<(u32, usize), [Roots; 4]> = HashMap::new();
        let mut depth = 0;
        for step in &self.steps {
            match step.op {
                op::IF | op::IFC | op::LOOP | op::REP => depth += 1,
                op::ENDIF | op::ENDLOOP | op::ENDREP => depth -= 1,
                _ => {}
            }
            if step.kind == u32::MAX {
                continue;
            }
            let of = |source: &Source, i: usize| -> Roots {
                match source.kind {
                    register::INPUT | register::ADDRESS => {
                        let bit = if source.kind == register::INPUT { 0 } else { 16 };
                        let inputs = 1 << (bit + (source.number & 15));
                        Roots { varying: true, inputs, ..Roots::default() }
                    }
                    register::MISC => {
                        Roots { varying: true, screen: source.number == 0, ..Roots::default() }
                    }
                    register::CONSTANT | register::SAMPLER => Roots::default(),
                    kind => {
                        let held = registers.get(&(kind, source.number));
                        held.map_or(Roots::default(), |held| held[source.from[i]])
                    }
                }
            };
            let union = |source: Option<&Source>, parts: std::ops::Range<usize>| {
                let source = source.into_iter();
                source
                    .flat_map(|source| parts.clone().map(|i| of(source, i)))
                    .fold(Roots::default(), Roots::and)
            };
            let what: [Roots; 4] = match step.op {
                op if texture_read(op) => {
                    let sampler = step.sources.get(1).map_or(0, |sampler| sampler.number);
                    let projected = step.op == op::TEX && step.controls & PROJECTED != 0;
                    let mut place = union(step.sources.first(), 0..2);
                    if projected {
                        place = place.and(union(step.sources.first(), 3..4));
                    }
                    found.push(Reading {
                        sampler,
                        on_screen: place.screen || place.varying && (projected || place.over_w),
                        moved_by: place.textures,
                        facing: place.facing,
                        apart: place.apart,
                        inputs: place.inputs,
                    });
                    [Roots { textures: 1 << (sampler & 31), ..Roots::default() }; 4]
                }
                op::DP3 | op::DP4 => {
                    let parts = if step.op == op::DP3 { 0..3 } else { 0..4 };
                    let (a, b) = (
                        union(step.sources.first(), parts.clone()),
                        union(step.sources.get(1), parts),
                    );
                    let facing = step.op == op::DP3 && a.changes() && b.changes();
                    [Roots { facing: a.facing || b.facing || facing, ..a.and(b) }; 4]
                }
                op::DP2ADD => {
                    let made =
                        union(step.sources.first(), 0..2).and(union(step.sources.get(1), 0..2));
                    [made.and(union(step.sources.get(2), 0..1)); 4]
                }
                op::NRM => [union(step.sources.first(), 0..3); 4],
                op::M4X4..=op::M3X2 => [union(step.sources.first(), 0..4); 4],
                op::RCP | op::RSQ => {
                    let source = step.sources.first();
                    let made = union(source, 0..1);
                    let over_w = source.is_some_and(|source| {
                        matches!(source.from[0], 2 | 3)
                            && matches!(source.kind, register::INPUT | register::ADDRESS)
                    });
                    [Roots { over_w: made.over_w || over_w && step.op == op::RCP, ..made }; 4]
                }
                op => {
                    let apart =
                        apart(op, &step.sources, |source| (0..3).any(|i| of(source, i).varying));
                    std::array::from_fn(|i| {
                        let made = step.sources.iter().map(|source| of(source, i));
                        let made = made.fold(Roots::default(), Roots::and);
                        Roots { apart: made.apart.or(apart), ..made }
                    })
                }
            };
            let held = registers.entry((step.kind, step.number)).or_default();
            for i in (0..4).filter(|i| step.mask[*i]) {
                held[i] = if depth > 0 { held[i].and(what[i]) } else { what[i] };
            }
        }
        found
    }

    /// What the values between the shaders whose bits are in `inputs` are for, as [`Reading::inputs`] has them.
    pub fn meanings(&self, inputs: u32) -> Vec<Meaning> {
        let bits = (0..32).filter(|bit| inputs >> bit & 1 != 0);
        let kinds = bits.map(|bit| match bit < 16 {
            true => (register::INPUT, bit),
            false => (register::ADDRESS, bit - 16),
        });
        kinds.filter_map(|(kind, number)| self.meaning(kind, number)).collect()
    }

    /// Of a vertex shader, the values it gives the pixel shader that are a constant less (or plus) something made of
    /// the vertex, as the way from a vertex to the eye is: what each is for, and that constant.
    pub fn apart_outputs(&self) -> Vec<(Meaning, u16)> {
        if self.pixel {
            return Vec::new();
        }
        // Whether a part is made of the vertex, and the constant it was taken apart from
        type Held = (bool, Option<u16>);
        let mut registers: HashMap<(u32, usize), [Held; 4]> = HashMap::new();
        let mut depth = 0;
        for step in &self.steps {
            match step.op {
                op::IF | op::IFC | op::LOOP | op::REP => depth += 1,
                op::ENDIF | op::ENDLOOP | op::ENDREP => depth -= 1,
                _ => {}
            }
            if step.kind == u32::MAX {
                continue;
            }
            let of = |source: &Source, i: usize| -> Held {
                match source.kind {
                    register::INPUT => (true, None),
                    register::CONSTANT => (false, None),
                    kind => registers
                        .get(&(kind, source.number))
                        .map_or((false, None), |held| held[source.from[i]]),
                }
            };
            let both = |a: Held, b: Held| (a.0 || b.0, a.1.or(b.1));
            let apart = apart(step.op, &step.sources, |source| (0..3).any(|i| of(source, i).0));
            let what: [Held; 4] = std::array::from_fn(|i| {
                let made = step.sources.iter().map(|source| match across(step.op) {
                    true => (0..4).map(|i| of(source, i)).fold((false, None), both),
                    false => of(source, i),
                });
                let (made, was) = made.fold((false, None), both);
                (made, was.or(apart))
            });
            let held = registers.entry((step.kind, step.number)).or_default();
            for i in (0..4).filter(|i| step.mask[*i]) {
                held[i] = if depth > 0 { both(held[i], what[i]) } else { what[i] };
            }
        }
        let outputs = registers.iter().filter_map(|((kind, number), held)| {
            let meaning = match *kind {
                register::COLOR_OUT => (COLOR, *number as u8),
                register::OUTPUT if self.major < 3 => (TEXCOORD, *number as u8),
                register::OUTPUT => *self.outputs.get(number)?,
                _ => return None,
            };
            Some((meaning, held[..3].iter().find_map(|(_, apart)| *apart)?))
        });
        let mut found: Vec<_> = outputs.collect();
        found.sort_unstable();
        found
    }

    /// Where it reads each texture, in the order of [`readings`](Code::readings), worked out with these constants,
    /// every value between the shaders at `between`, the pixel at `pixel` and what each texture gives by its sampler.
    /// Steps are all done once, in order, whatever their conditions say: places that differ by numbers in the shader
    /// itself come out as they would. `None` where it does something not followed here.
    pub fn places(
        &self,
        constants: &[[f32; 4]],
        between: [f32; 4],
        pixel: [f32; 2],
        texel: impl Fn(usize) -> [f32; 4],
    ) -> Option<Vec<[f32; 2]>> {
        let mut registers: HashMap<(u32, usize), [f32; 4]> = HashMap::new();
        let mut found = Vec::new();
        for step in &self.steps {
            if step.kind == u32::MAX {
                continue;
            }
            let value = |source: &Source| -> [f32; 4] {
                let held = match source.kind {
                    register::INPUT | register::ADDRESS => between,
                    register::MISC => [pixel[0], pixel[1], 0.0, 0.0],
                    register::CONSTANT => self
                        .own
                        .get(&source.number)
                        .or_else(|| constants.get(source.number))
                        .copied()
                        .unwrap_or_default(),
                    register::SAMPLER => [0.0; 4],
                    kind => registers.get(&(kind, source.number)).copied().unwrap_or_default(),
                };
                std::array::from_fn(|i| {
                    let n = held[source.from[i]];
                    let n = if source.absolute { n.abs() } else { n };
                    if source.negative { -n } else { n }
                })
            };
            let at = |i: usize| step.sources.get(i).map(value).unwrap_or_default();
            let [a, b, c] = [at(0), at(1), at(2)];
            let each = |f: &dyn Fn(usize) -> f32| -> [f32; 4] { std::array::from_fn(f) };
            let dot = |n: usize| (0..n).map(|i| a[i] * b[i]).sum::<f32>();
            let what = match step.op {
                op if texture_read(op) => {
                    let sampler = step.sources.get(1).map_or(0, |sampler| sampler.number);
                    let projected = step.op == op::TEX && step.controls & PROJECTED != 0;
                    let w = if projected && a[3] != 0.0 { a[3] } else { 1.0 };
                    found.push([a[0] / w, a[1] / w]);
                    texel(sampler)
                }
                op::MOV => a,
                op::ADD => each(&|i| a[i] + b[i]),
                op::SUB => each(&|i| a[i] - b[i]),
                op::MAD => each(&|i| a[i] * b[i] + c[i]),
                op::MUL => each(&|i| a[i] * b[i]),
                op::RCP => [if a[0] == 0.0 { f32::MAX } else { 1.0 / a[0] }; 4],
                op::RSQ => [if a[0] == 0.0 { f32::MAX } else { 1.0 / a[0].abs().sqrt() }; 4],
                op::DP3 => [dot(3); 4],
                op::DP4 => [dot(4); 4],
                op::DP2ADD => [dot(2) + c[0]; 4],
                op::MIN => each(&|i| a[i].min(b[i])),
                op::MAX => each(&|i| a[i].max(b[i])),
                SLT => each(&|i| f32::from(u8::from(a[i] < b[i]))),
                SGE => each(&|i| f32::from(u8::from(a[i] >= b[i]))),
                op::EXP => [a[0].exp2(); 4],
                op::LOG => [if a[0] == 0.0 { f32::MIN } else { a[0].abs().log2() }; 4],
                op::POW => [a[0].abs().powf(b[0]); 4],
                op::LRP => each(&|i| a[i] * b[i] + (1.0 - a[i]) * c[i]),
                op::FRC => each(&|i| a[i] - a[i].floor()),
                op::ABS => each(&|i| a[i].abs()),
                op::NRM => {
                    let length = (0..3).map(|i| a[i] * a[i]).sum::<f32>().sqrt();
                    let by = if length == 0.0 { 0.0 } else { 1.0 / length };
                    each(&|i| a[i] * by)
                }
                op::CMP => each(&|i| if a[i] >= 0.0 { b[i] } else { c[i] }),
                op::CND => each(&|i| if a[i] > 0.5 { b[i] } else { c[i] }),
                SINCOS => [a[0].cos(), a[0].sin(), 0.0, 0.0],
                op::M4X4..=op::M3X2 => {
                    let rows = match step.op {
                        op::M4X4 | op::M3X4 => 4,
                        op::M4X3 | op::M3X3 => 3,
                        _ => 2,
                    };
                    let width = if matches!(step.op, op::M4X4 | op::M4X3) { 4 } else { 3 };
                    let first = step.sources.get(1)?;
                    each(&|row| {
                        if row >= rows {
                            return 0.0;
                        }
                        let matrix = Source { number: first.number + row, ..*first };
                        let matrix = value(&matrix);
                        (0..width).map(|i| a[i] * matrix[i]).sum()
                    })
                }
                // (derivatives across the screen, and what is not followed here, as nothing)
                DSX | DSY => [0.0; 4],
                op::CALL | op::CALLNZ => return None,
                _ => [0.0; 4],
            };
            let held = registers.entry((step.kind, step.number)).or_default();
            for i in (0..4).filter(|i| step.mask[*i]) {
                held[i] = if step.clamped { what[i].clamp(0.0, 1.0) } else { what[i] };
            }
        }
        Some(found)
    }
}

const SLT: u32 = 12;
const SGE: u32 = 13;
const SINCOS: u32 = 37;
const DSX: u32 = 91;
const DSY: u32 = 92;

#[cfg(test)]
mod tests {
    use super::super::tests::{from, shader, step, to};
    use super::*;

    const PIXEL: u32 = 0xffff_0300;
    const ALL: u32 = 0xf;
    const XY: u32 = 3;
    const PLAIN: u32 = 0xe4;
    const WWWW: u32 = 0xff;
    const ZZZZ: u32 = 0xaa;
    const ZWZW: u32 = 0xee;

    fn sampler(number: u32) -> Vec<u32> {
        step(op::DCL, &[1 << 31 | 2 << 27, to(register::SAMPLER, number, ALL)])
    }
    fn input(usage: u32, number: u32) -> Vec<u32> {
        step(op::DCL, &[1 << 31 | usage, to(register::INPUT, number, ALL)])
    }
    fn read(to_number: u32, place: u32, swizzle: u32, sampler: u32) -> Vec<u32> {
        use register::*;
        step(
            op::TEX,
            &[
                to(TEMPORARY, to_number, ALL),
                from(TEMPORARY, place, swizzle),
                from(SAMPLER, sampler, PLAIN),
            ],
        )
    }

    /// Water as games draw it: a map of how it leans moves where the copy of the picture behind it is read, at the
    /// pixel's place in the picture (the place in the picture over its w), and a reflection read the same way.
    #[test]
    fn a_copy_read_where_the_pixel_is_moved_by_a_bump_map_is_bent() {
        use register::*;
        let code = shader(
            PIXEL,
            &[
                input(5 /* TEXCOORD */, 0),
                input(5 | 1 << 16, 1),
                sampler(0),
                sampler(1),
                // The lean, from -1 to 1
                step(
                    op::TEX,
                    &[to(TEMPORARY, 0, ALL), from(INPUT, 0, PLAIN), from(SAMPLER, 0, PLAIN)],
                ),
                step(
                    op::MAD,
                    &[
                        to(TEMPORARY, 0, XY),
                        from(TEMPORARY, 0, PLAIN),
                        from(CONSTANT, 0, PLAIN),
                        from(CONSTANT, 1, PLAIN),
                    ],
                ),
                // The place in the picture, over its w
                step(op::RCP, &[to(TEMPORARY, 1, ALL), from(INPUT, 1, WWWW)]),
                step(
                    op::MUL,
                    &[to(TEMPORARY, 2, XY), from(INPUT, 1, PLAIN), from(TEMPORARY, 1, PLAIN)],
                ),
                // Moved by the lean times c2
                step(
                    op::MAD,
                    &[
                        to(TEMPORARY, 2, XY),
                        from(TEMPORARY, 0, PLAIN),
                        from(CONSTANT, 2, PLAIN),
                        from(TEMPORARY, 2, PLAIN),
                    ],
                ),
                read(3, 2, PLAIN, 1),
                step(op::MOV, &[to(PIXEL_OUT, 0, ALL), from(TEMPORARY, 3, PLAIN)]),
            ],
        );
        let readings = code.readings();
        assert_eq!(readings.len(), 2);
        assert_eq!(
            readings[0],
            Reading {
                sampler: 0,
                on_screen: false,
                moved_by: 0,
                facing: false,
                apart: None,
                inputs: 1
            }
        );
        assert_eq!(
            readings[1],
            Reading {
                sampler: 1,
                on_screen: true,
                moved_by: 1,
                facing: false,
                apart: None,
                inputs: 2
            }
        );
        // Unpacked as 2t - 1, moved by 0.05 of the picture: half way along the lean is no move, its ends the most
        let constants = [[2.0; 4], [-1.0; 4], [0.05; 4]];
        let place = |lean: f32| {
            let places = code.places(&constants, [0.25, 0.5, 0.0, 0.5], [0.0; 2], |at| {
                if at == 0 { [lean; 4] } else { [0.5; 4] }
            });
            places.expect("followed")[1]
        };
        let near =
            |a: [f32; 2], b: [f32; 2]| (a[0] - b[0]).abs() < 1e-6 && (a[1] - b[1]).abs() < 1e-6;
        assert!(near(place(0.5), [0.5, 1.0]), "{:?}", place(0.5));
        assert!(near(place(1.0), [0.55, 1.05]), "{:?}", place(1.0));
        assert!(near(place(0.0), [0.45, 0.95]), "{:?}", place(0.0));
        // Where the second is a copy of the picture, what is behind is seen bent by that much, once
        let behind = crate::through::behind(&code, &readings, &constants, &[(1, (512, 256))])
            .expect("behind");
        assert!(behind.bent && behind.taps == 1 && behind.spread == 0.0, "{behind:?}");
        assert!((behind.bend.expect("so far") - 0.05).abs() < 1e-6, "{behind:?}");
        // (where it is not, nothing)
        assert_eq!(crate::through::behind(&code, &readings, &constants, &[(0, (64, 64))]), None);
    }

    /// Water that reads the copy where it is not moved too, to see whether the moved place is under it: bent, and
    /// read once as far as blur goes.
    #[test]
    fn a_copy_read_moved_and_where_it_is_is_no_blur() {
        use register::*;
        let code = shader(
            PIXEL,
            &[
                input(5, 0),
                input(5 | 1 << 16, 1),
                sampler(0),
                sampler(1),
                step(
                    op::TEX,
                    &[to(TEMPORARY, 0, ALL), from(INPUT, 0, PLAIN), from(SAMPLER, 0, PLAIN)],
                ),
                step(op::RCP, &[to(TEMPORARY, 1, ALL), from(INPUT, 1, WWWW)]),
                step(
                    op::MUL,
                    &[to(TEMPORARY, 2, XY), from(INPUT, 1, PLAIN), from(TEMPORARY, 1, PLAIN)],
                ),
                step(
                    op::MAD,
                    &[
                        to(TEMPORARY, 4, XY),
                        from(TEMPORARY, 0, PLAIN),
                        from(CONSTANT, 0, PLAIN),
                        from(TEMPORARY, 2, PLAIN),
                    ],
                ),
                read(3, 4, PLAIN, 1),
                read(5, 2, PLAIN, 1),
                step(
                    op::ADD,
                    &[to(PIXEL_OUT, 0, ALL), from(TEMPORARY, 3, PLAIN), from(TEMPORARY, 5, PLAIN)],
                ),
            ],
        );
        let readings = code.readings();
        assert_eq!(readings.iter().map(|it| it.moved_by).collect::<Vec<_>>(), [0, 1, 0]);
        let constants = [[0.05; 4]];
        let behind = crate::through::behind(&code, &readings, &constants, &[(1, (512, 512))]);
        let behind = behind.expect("behind");
        assert!(behind.bent && behind.taps == 1 && behind.spread == 0.0, "{behind:?}");
    }

    /// Frosted glass: the copy read a few times around the place, a pixel's width apart in the shader's own numbers.
    #[test]
    fn a_copy_read_around_one_place_is_read_so_many_times_so_far_apart() {
        use register::*;
        let code = shader(
            PIXEL,
            &[
                step(op::DCL, &[1 << 31, to(MISC, 0, XY)]),
                sampler(2),
                step(
                    op::MUL,
                    &[to(TEMPORARY, 0, XY), from(MISC, 0, PLAIN), from(CONSTANT, 0, PLAIN)],
                ),
                step(
                    op::ADD,
                    &[to(TEMPORARY, 1, XY), from(TEMPORARY, 0, PLAIN), from(CONSTANT, 1, PLAIN)],
                ),
                step(
                    op::ADD,
                    &[to(TEMPORARY, 2, XY), from(TEMPORARY, 0, PLAIN), from(CONSTANT, 1, ZWZW)],
                ),
                read(3, 1, PLAIN, 2),
                read(4, 2, PLAIN, 2),
                read(5, 0, PLAIN, 2),
                step(
                    op::ADD,
                    &[to(TEMPORARY, 3, ALL), from(TEMPORARY, 3, PLAIN), from(TEMPORARY, 4, PLAIN)],
                ),
                step(
                    op::ADD,
                    &[to(PIXEL_OUT, 0, ALL), from(TEMPORARY, 3, PLAIN), from(TEMPORARY, 5, PLAIN)],
                ),
            ],
        );
        let readings = code.readings();
        assert_eq!(readings.len(), 3);
        assert!(readings.iter().all(|it| it.sampler == 2 && it.on_screen && it.moved_by == 0));
        let size = 1.0 / 512.0;
        let constants = [[size; 4], [-2.0 * size, 0.0, 2.0 * size, 0.0]];
        let places =
            code.places(&constants, [0.0; 4], [100.0, 50.0], |_| [0.5; 4]).expect("followed");
        assert_eq!(places.len(), 3);
        assert!((places[1][0] - places[0][0] - 4.0 * size).abs() < 1e-7);
        assert_eq!(places[2], [100.0 * size, 50.0 * size]);
        // Read three times, the two furthest four of the copy's 512 pixels apart: blurred, not bent
        let behind = crate::through::behind(&code, &readings, &constants, &[(2, (512, 512))])
            .expect("behind");
        assert!(!behind.bent && behind.bend.is_none() && behind.taps == 3, "{behind:?}");
        assert!((behind.spread - 4.0 * size).abs() < 1e-7, "{behind:?}");
        // (in shares of the width: a share of the height of a copy half as high is half as far)
        let constants = [[size; 4], [0.0, -2.0 * size, 0.0, 2.0 * size]];
        let behind = crate::through::behind(&code, &readings, &constants, &[(2, (512, 256))])
            .expect("behind");
        assert!((behind.spread - 2.0 * size).abs() < 1e-7, "{behind:?}");
    }

    /// Glass that bends what is behind it, as games draw it: the place in the picture handed over as x, y and w alone,
    /// with w in z, over that w, moved by a bump map.
    #[test]
    fn a_copy_read_over_a_w_handed_in_z_is_behind() {
        use register::*;
        let code = shader(
            PIXEL,
            &[
                input(5 /* TEXCOORD */, 0),
                input(5 | 1 << 16, 1),
                sampler(0),
                sampler(1),
                step(
                    op::TEX,
                    &[to(TEMPORARY, 0, ALL), from(INPUT, 0, PLAIN), from(SAMPLER, 0, PLAIN)],
                ),
                step(op::RCP, &[to(TEMPORARY, 1, ALL), from(INPUT, 1, ZZZZ)]),
                step(
                    op::MUL,
                    &[to(TEMPORARY, 2, XY), from(INPUT, 1, PLAIN), from(TEMPORARY, 1, PLAIN)],
                ),
                step(
                    op::MAD,
                    &[
                        to(TEMPORARY, 2, XY),
                        from(TEMPORARY, 0, PLAIN),
                        from(CONSTANT, 2, PLAIN),
                        from(TEMPORARY, 2, PLAIN),
                    ],
                ),
                read(3, 2, PLAIN, 1),
                step(op::MOV, &[to(PIXEL_OUT, 0, ALL), from(TEMPORARY, 3, PLAIN)]),
            ],
        );
        let readings = code.readings();
        assert_eq!(readings.len(), 2);
        assert!(!readings[0].on_screen);
        assert!(readings[1].on_screen && readings[1].moved_by == 1, "{readings:?}");
        let constants = [[0.0; 4], [0.0; 4], [0.05; 4]];
        let behind = crate::through::behind(&code, &readings, &constants, &[(1, (512, 512))])
            .expect("behind");
        assert!(behind.bent, "{behind:?}");
    }

    /// A thin film: a strip read by the dot product of the normal and the way to the eye.
    #[test]
    fn a_place_made_by_how_the_surface_faces_the_eye_says_so() {
        use register::*;
        let code = shader(
            PIXEL,
            &[
                input(3 /* NORMAL */, 0),
                input(5, 1),
                sampler(0),
                step(op::NRM, &[to(TEMPORARY, 0, 7), from(INPUT, 0, PLAIN)]),
                step(op::NRM, &[to(TEMPORARY, 1, 7), from(INPUT, 1, PLAIN)]),
                step(
                    op::DP3,
                    &[to(TEMPORARY, 2, 1), from(TEMPORARY, 0, PLAIN), from(TEMPORARY, 1, PLAIN)],
                ),
                step(op::MOV, &[to(TEMPORARY, 2, 2), from(CONSTANT, 0, PLAIN)]),
                read(3, 2, PLAIN, 0),
                step(op::MOV, &[to(PIXEL_OUT, 0, ALL), from(TEMPORARY, 3, PLAIN)]),
            ],
        );
        let readings = code.readings();
        let film = Reading {
            sampler: 0,
            on_screen: false,
            moved_by: 0,
            facing: true,
            apart: None,
            inputs: 3,
        };
        assert_eq!(readings, [film]);
        assert_eq!(code.meanings(readings[0].inputs), [(3, 0), (5, 0)]);
        // (a normal and a lean from constants is no facing)
        let flat = shader(
            PIXEL,
            &[
                input(3, 0),
                sampler(0),
                step(
                    op::DP3,
                    &[to(TEMPORARY, 2, 1), from(INPUT, 0, PLAIN), from(CONSTANT, 1, PLAIN)],
                ),
                read(3, 2, PLAIN, 0),
                step(op::MOV, &[to(PIXEL_OUT, 0, ALL), from(TEMPORARY, 3, PLAIN)]),
            ],
        );
        assert!(!flat.readings()[0].facing);
    }

    /// The way to the eye: a constant (the eye's place) less where the surface is, in the pixel shader or in the vertex
    /// shader before it.
    #[test]
    fn a_place_made_by_the_way_to_a_constant_says_which() {
        use register::*;
        const NEGATIVE: u32 = 1 << 24;
        let code = shader(
            PIXEL,
            &[
                input(3, 0),
                input(5 | 1 << 16, 1),
                sampler(0),
                step(
                    op::ADD,
                    &[
                        to(TEMPORARY, 1, 7),
                        from(CONSTANT, 4, PLAIN),
                        from(INPUT, 1, PLAIN) | NEGATIVE,
                    ],
                ),
                step(op::NRM, &[to(TEMPORARY, 1, 7), from(TEMPORARY, 1, PLAIN)]),
                step(
                    op::DP3,
                    &[to(TEMPORARY, 2, 1), from(INPUT, 0, PLAIN), from(TEMPORARY, 1, PLAIN)],
                ),
                read(3, 2, PLAIN, 0),
                step(op::MOV, &[to(PIXEL_OUT, 0, ALL), from(TEMPORARY, 3, PLAIN)]),
            ],
        );
        let readings = code.readings();
        assert_eq!(readings.len(), 1);
        assert!(readings[0].facing && readings[0].apart == Some(4), "{readings:?}");
        // In the vertex shader: the vertex into the world by c0 to c3, taken from c8 into the second texture place
        let vertex = shader(
            0xfffe_0200,
            &[
                step(op::DCL, &[1 << 31, to(INPUT, 0, ALL)]),
                step(
                    op::M4X4,
                    &[to(TEMPORARY, 0, ALL), from(INPUT, 0, PLAIN), from(CONSTANT, 0, PLAIN)],
                ),
                step(op::MOV, &[to(POSITION_OUT, 0, ALL), from(TEMPORARY, 0, PLAIN)]),
                step(
                    op::ADD,
                    &[
                        to(OUTPUT, 2, 7),
                        from(CONSTANT, 8, PLAIN),
                        from(TEMPORARY, 0, PLAIN) | NEGATIVE,
                    ],
                ),
                step(op::ADD, &[to(OUTPUT, 3, 3), from(INPUT, 0, PLAIN), from(CONSTANT, 9, PLAIN)]),
                step(op::MOV, &[to(OUTPUT, 1, ALL), from(CONSTANT, 10, PLAIN)]),
            ],
        );
        assert_eq!(vertex.apart_outputs(), [((5, 2), 8), ((5, 3), 9)]);
        assert!(code.apart_outputs().is_empty());
    }
}
