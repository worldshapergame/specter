//! CPU ray queries share the renderer's world coordinates and material IDs.
//! Static triangles are indexed once. Moving collision hulls arrive separately.
use super::*;
mod curve;
pub(super) use curve::Profiles;
pub const AIR: f32 = 343.;
pub const WATER: f32 = 1482.;
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum Surface {
    #[default]
    Stone,
    Metal,
    Wood,
    Glass,
    Fabric,
    Soil,
    Plastic,
    Water,
}
#[derive(Clone, Copy)]
pub struct Material {
    pub density: f32,
    pub speed: f32,
    pub loss: f32,
    pub absorption: V,
    pub thickness: f32,
}
impl Surface {
    /// Resolve a physical property, never a texture, model or entity name.
    /// Both scene construction and changed collision hulls use this table.
    pub fn from_property(property: &str) -> Option<Self> {
        let raw = property.trim();
        let lower;
        let s = if raw.bytes().any(|b| b.is_ascii_uppercase()) {
            lower = raw.to_ascii_lowercase();
            lower.as_str()
        } else {
            raw
        };
        let s = s.strip_prefix("bone_").unwrap_or(s);
        if matches!(s, "" | "default" | "default_silent") || s.starts_with('$') {
            return None;
        }
        let has = |parts: &[&str]| parts.iter().any(|p| s.contains(p));
        Some(if has(&["metal", "steel", "alumin", "brass", "copper", "iron"]) {
            Self::Metal
        } else if has(&["wood", "timber", "plywood"]) {
            Self::Wood
        } else if s.contains("glass") {
            Self::Glass
        } else if has(&["cloth", "carpet", "fabric", "flesh", "textile", "canvas"]) {
            Self::Fabric
        } else if has(&["plastic", "rubber"]) {
            Self::Plastic
        } else if has(&["dirt", "soil", "grass", "sand", "mud", "snow", "gravel"]) {
            Self::Soil
        } else {
            // Hard minerals and other explicit solids without a dedicated
            // profile keep the same default on a model and a world face.
            Self::Stone
        })
    }

    pub fn from_kind(k: u8) -> Self {
        // tools/matter/bake.py, KINDS. Ground and foliage are porous.
        match k {
            0 | 1 => Self::Metal,
            2 => Self::Wood,
            7 => Self::Glass,
            8 | 12 | 13 => Self::Fabric,
            9 => Self::Plastic,
            10 | 11 | 15 => Self::Soil,
            _ => Self::Stone,
        }
    }
    pub fn properties(self) -> Material {
        // Approximate bulk density (kg/m?), longitudinal speed (m/s),
        // damping, octave-group absorption and nominal sheet thickness (m).
        let (density, speed, loss, absorption, thickness) = match self {
            Self::Stone => (2250., 3500., 0.03, [0.02, 0.04, 0.07], 0.13),
            Self::Wood => (610., 3200., 0.08, [0.18, 0.12, 0.09], 0.032),
            Self::Metal => (7850., 5050., 0.008, [0.02, 0.025, 0.035], 0.003),
            Self::Glass => (2500., 5500., 0.012, [0.16, 0.055, 0.03], 0.006),
            Self::Plastic => (1050., 2100., 0.10, [0.14, 0.1, 0.1], 0.009),
            Self::Fabric => (90., 200., 0.65, [0.12, 0.52, 0.77], 0.012),
            Self::Soil => (1350., 850., 0.45, [0.23, 0.55, 0.76], 0.16),
            Self::Water => (998., WATER, 0.0001, [0.01; 3], 0.),
        };
        Material { density, speed, loss, absorption, thickness }
    }
}
/// Half axes of an oriented solid in world metres. Unit axes and half sizes
/// remain separate so rays can be transformed without inverting matrices.
#[derive(Clone, Copy, Default)]
pub struct Obstacle {
    pub center: V,
    pub axes: [V; 3],
    pub half: V,
    pub surface: Surface,
    pub id: i32,
}
#[derive(Clone, Copy, Default)]
struct Tri {
    a: V,
    b: V,
    c: V,
    mat: u32,
    object: u32,
}
#[derive(Clone, Copy, Default)]
struct Node {
    lo: V,
    hi: V,
    left: u32,
    right: u32,
    start: u32,
    end: u32,
}
#[derive(Default)]
pub struct World {
    wet: bool,
    far: Option<Box<World>>,
    portals: Option<Box<World>>,
    faces: Vec<Tri>,
    tree: Vec<Node>,
    // A physical declaration is authoritative even when an image prediction
    // arrives later. Only faces without one can use appearance inference.
    materials: Vec<(Surface, bool)>,
    kinds: Arc<[AtomicU8]>,
}
#[derive(Clone, Copy, Default)]
pub struct Hit {
    pub d: f32,
    pub n: V,
    pub surface: Surface,
    pub object: u32,
    pub key: u32,
}
#[derive(Clone, Copy)]
pub struct Crossings {
    pub list: [Hit; 24],
    pub n: usize,
}
impl Crossings {
    fn insert(&mut self, hit: Hit, first: bool, limit: &mut f32) {
        if first {
            self.list[0] = hit;
            self.n = 1;
            *limit = hit.d;
            return;
        }
        let at = self.list[..self.n].partition_point(|h| h.d < hit.d);
        if at >= self.list.len() {
            return;
        }
        if (at > 0 && hit.d - self.list[at - 1].d < 0.0005)
            || (at < self.n && self.list[at].d - hit.d < 0.0005)
        {
            return;
        }
        self.n = (self.n + 1).min(self.list.len());
        self.list.copy_within(at..self.n - 1, at + 1);
        self.list[at] = hit;
        if self.n == self.list.len() {
            *limit = self.list[self.n - 1].d
        }
    }
}
fn slab(origin: V, inv: V, lo: V, hi: V) -> (f32, f32) {
    let a = times(sub(lo, origin), inv);
    let b = times(sub(hi, origin), inv);
    (
        a[0].min(b[0]).max(a[1].min(b[1])).max(a[2].min(b[2])),
        a[0].max(b[0]).min(a[1].max(b[1])).min(a[2].max(b[2])),
    )
}
fn inverse(dir: V) -> V {
    dir.map(|v| if v.abs() < 1e-10 { 1e10f32.copysign(v) } else { v.recip() })
}
impl Obstacle {
    pub fn contains(&self, x: V) -> bool {
        (0..3).all(|i| dot(sub(x, self.center), self.axes[i]).abs() <= self.half[i] + 0.002)
    }
}
impl World {
    pub fn water(&self) -> bool {
        self.wet
    }
    pub fn domain(&self) -> (V, f32) {
        let Some(n) = self.tree.first() else { return ([0.; 3], 10.) };
        let (mut lo, mut hi) = (n.lo, n.hi);
        if let Some(b) = self.far.as_ref().and_then(|f| f.tree.first()) {
            for i in 0..3 {
                lo[i] = lo[i].min(b.lo[i]);
                hi[i] = hi[i].max(b.hi[i]);
            }
        }
        let d = sub(hi, lo);
        (mul(add(hi, lo), 0.5), (d[0].max(d[1]) / 19.).max(d[2] / 9.))
    }
    pub fn count(&self) -> usize {
        self.faces.len()
    }
    pub fn new(scene: Scene, kinds: Arc<[AtomicU8]>) -> Self {
        use specter_core::scene::{Blend, Layer};
        let report = std::env::var_os("SPECTER_FIELD_LOG").is_some();
        let materials = scene
            .materials
            .iter()
            .enumerate()
            .map(|(index, m)| {
                if m.medium.is_some() {
                    return (Surface::Water, true);
                }
                if let Some(raw) = scene.acoustic_properties.get(&(index as u32))
                    && let Some(surface) = Surface::from_property(raw)
                {
                    if report {
                        say!("audio: surface {} property={} class={:?}", m.name, raw, surface);
                    }
                    return (surface, true);
                }
                if m.gloss.metal > 0.45 {
                    (Surface::Metal, false)
                } else if matches!(m.blend, Blend::Alpha | Blend::Premultiplied) || m.alpha < 0.85 {
                    (Surface::Glass, true)
                } else {
                    (Surface::Stone, false)
                }
            })
            .collect();
        let mut world = Self { materials, kinds, ..Default::default() };
        world.wet = world.materials.contains(&(Surface::Water, true));
        let mut far = Vec::new();
        let mut portals = Vec::new();
        let scale = scene.units_per_meter.max(0.001).recip();
        for (i, inst) in scene.instances.iter().enumerate() {
            if !matches!(inst.layer, Layer::World | Layer::Opening | Layer::Far) {
                continue;
            }
            let mesh = &scene.meshes[inst.mesh as usize];
            let to = |k: u32| {
                let p = mesh.vertices[k as usize].position;
                inst.transform.map(|r| (r[0] * p[0] + r[1] * p[1] + r[2] * p[2] + r[3]) * scale)
            };
            for part in &mesh.parts {
                let m = &scene.materials[part.material as usize];
                if inst.layer == Layer::Far && m.opening
                    || matches!(m.blend, Blend::AddByAlpha | Blend::Add | Blend::Multiply(_))
                {
                    continue;
                }
                let at = part.first_index as usize;
                for t in mesh.indices[at..at + part.indices as usize].chunks_exact(3) {
                    let a = to(t[0]);
                    let b = sub(to(t[1]), a);
                    let c = sub(to(t[2]), a);
                    if len(cross(b, c)) > 0.00002 {
                        let dst = if inst.layer == Layer::Opening || m.opening {
                            &mut portals
                        } else if inst.layer == Layer::Far {
                            &mut far
                        } else {
                            &mut world.faces
                        };
                        dst.push(Tri { a, b, c, mat: part.material, object: i as u32 + 1 })
                    }
                }
            }
        }
        if !world.faces.is_empty() {
            world.build(0, world.faces.len());
        }
        // Far instance transforms already include sky_camera scale and origin.
        // Keep the two scenes disjoint. A sky cut is a portal, never a reflector.
        say!("audio: sky openings {} expanded far faces {}", portals.len(), far.len());
        let build_layer = |faces: Vec<Tri>| {
            if faces.is_empty() {
                return None;
            }
            let mut s = Box::new(World {
                faces,
                materials: world.materials.clone(),
                kinds: world.kinds.clone(),
                ..Default::default()
            });
            s.build(0, s.faces.len());
            Some(s)
        };
        world.far = build_layer(far);
        world.portals = build_layer(portals);
        world
    }
    fn build(&mut self, start: usize, end: usize) -> u32 {
        let mut lo = [f32::INFINITY; 3];
        let mut hi = [f32::NEG_INFINITY; 3];
        for t in &self.faces[start..end] {
            for p in [t.a, add(t.a, t.b), add(t.a, t.c)] {
                for i in 0..3 {
                    lo[i] = lo[i].min(p[i]);
                    hi[i] = hi[i].max(p[i]);
                }
            }
        }
        let idx = self.tree.len() as u32;
        self.tree.push(Node { lo, hi, start: start as u32, end: end as u32, ..Node::default() });
        if end - start > 6 {
            let d = sub(hi, lo);
            let axis = if d[0] > d[1] && d[0] > d[2] {
                0
            } else if d[1] > d[2] {
                1
            } else {
                2
            };
            let mid = (start + end) / 2;
            let key = |t: &Tri| t.a[axis] * 3. + t.b[axis] + t.c[axis];
            self.faces[start..end]
                .select_nth_unstable_by(mid - start, |u, v| key(u).total_cmp(&key(v)));
            let left = self.build(start, mid);
            let right = self.build(mid, end);
            self.tree[idx as usize].left = left;
            self.tree[idx as usize].right = right;
        }
        idx
    }
    pub fn recognized(&self) -> usize {
        self.kinds.iter().filter(|v| v.load(Relaxed) < 16).count()
    }
    pub fn cast(
        &self,
        objects: &[Obstacle],
        origin: V,
        dir: V,
        limit: f32,
        first: bool,
    ) -> Crossings {
        self.cast_from(objects, origin, dir, limit, first, false).0
    }
    pub fn cast_from(
        &self,
        objects: &[Obstacle],
        origin: V,
        dir: V,
        limit: f32,
        first: bool,
        outside: bool,
    ) -> (Crossings, bool) {
        let Some(portals) = &self.portals else {
            return (self.local(objects, origin, dir, limit, first), false);
        };
        let cut = portals.local(&[], origin, dir, limit, true);
        let boundary = if cut.n > 0 { cut.list[0].d } else { limit };
        let layer = |far: bool, x: V, d: f32| {
            if !far {
                self.local(objects, x, dir, d, first)
            } else if let Some(s) = &self.far {
                s.local(&[], x, dir, d, first)
            } else {
                Crossings { list: [Hit::default(); 24], n: 0 }
            }
        };
        let mut hits = layer(outside, origin, boundary);
        if cut.n == 0 || (first && hits.n != 0) {
            return (hits, outside);
        }
        let next = layer(!outside, add(origin, mul(dir, boundary)), limit - boundary);
        let mut end = limit;
        for &mut_hit in &next.list[..next.n] {
            let mut h = mut_hit;
            h.d += boundary;
            if !outside {
                h.key |= 0x40000000;
            }
            hits.insert(h, first, &mut end);
        }
        (hits, !outside)
    }
    fn local(
        &self,
        objects: &[Obstacle],
        origin: V,
        dir: V,
        mut limit: f32,
        first: bool,
    ) -> Crossings {
        const EPS: f32 = 0.003;
        let mut hits = Crossings { list: [Hit::default(); 24], n: 0 };
        let inv = inverse(dir);
        for b in objects {
            let o = b.axes.map(|a| dot(a, sub(origin, b.center)));
            let v = b.axes.map(|a| dot(a, dir));
            let (entry, exit) = slab(o, inverse(v), mul(b.half, -1.), b.half);
            if entry > exit || exit < EPS || entry > limit {
                continue;
            }
            for d in [entry, exit] {
                if d < EPS || d >= limit {
                    continue;
                }
                let p = add(o, mul(v, d));
                let gap = std::array::from_fn::<_, 3, _>(|i| (p[i].abs() - b.half[i]).abs());
                let i = if gap[0] < gap[1] && gap[0] < gap[2] {
                    0
                } else if gap[1] < gap[2] {
                    1
                } else {
                    2
                };
                let n = mul(b.axes[i], p[i].signum());
                let object = b.id as u32 | 0x80000000;
                hits.insert(
                    Hit {
                        n,
                        d,
                        surface: b.surface,
                        object,
                        key: object.wrapping_mul(8) + i as u32 * 2 + (p[i] > 0.) as u32,
                    },
                    first,
                    &mut limit,
                );
            }
        }
        let mut stack = [0u32; 48];
        let mut used = usize::from(!self.tree.is_empty());
        while used > 0 {
            used -= 1;
            let node = self.tree[stack[used] as usize];
            let (near, far) = slab(origin, inv, node.lo, node.hi);
            if near > far || near > limit || far < EPS {
                continue;
            }
            if node.left != 0 {
                stack[used] = node.left;
                stack[used + 1] = node.right;
                used += 2;
                continue;
            }
            for num in node.start..node.end {
                let tri = self.faces[num as usize];
                let p = cross(dir, tri.c);
                let det = dot(tri.b, p);
                if det.abs() < 1e-9 {
                    continue;
                }
                let t = sub(origin, tri.a);
                let u = dot(t, p) / det;
                if !(-0.000001..=1.000001).contains(&u) {
                    continue;
                }
                let q = cross(t, tri.b);
                let v = dot(dir, q) / det;
                if v < -0.000001 || u + v > 1.000001 {
                    continue;
                }
                let d = dot(tri.c, q) / det;
                if d < EPS || d >= limit {
                    continue;
                }
                let (mut surface, fixed) = self.materials[tri.mat as usize];
                if !fixed
                    && let Some(k) = self
                        .kinds
                        .get(tri.mat as usize)
                        .map(|v| v.load(Relaxed))
                        .filter(|&v| v < 16)
                {
                    surface = Surface::from_kind(k);
                }
                hits.insert(
                    Hit {
                        d,
                        n: norm(cross(tri.b, tri.c)),
                        surface,
                        object: tri.object,
                        key: num + 10,
                    },
                    first,
                    &mut limit,
                );
            }
        }
        hits
    }
}
