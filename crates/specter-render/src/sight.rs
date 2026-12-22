//! What the eye, or a camera, does to the picture: shaders/sight.slang and the kernels that import it, with the spread
//! that `specter_core::sight` works out of the optics of each.

use crate::Result;
use crate::gpu::{self, Buffer, Gpu, Held};
use crate::kernel::Kernel;
use crate::options::Options;
use ash::vk;
use bytemuck::{Pod, Zeroable};
use gpu_allocator::MemoryLocation;
use specter_core::eye::Viewer;
use specter_core::scene::Camera;
use specter_core::sight::{self, Focus, Spread};

/// The shaders, in the order `Sight::new` takes their kernels.
pub const SHADERS: [&str; 14] = [
    "sight_state",
    "psf",
    "psf_rows",
    "psf_columns",
    "glare_in",
    "fft_rows",
    "fft_columns",
    "fft_back",
    "sight_apply",
    "dof_tiles",
    "dof",
    "ghosts",
    "acuity_rows",
    "acuity",
];

/// As in shaders/sight.slang.
const GLARE: u32 = 1;
const CAMERA: u32 = 2;
const REMAKE: u32 = 4;
const FOCUS: u32 = 8;
const GRAIN: u32 = 16;
const SUN: u32 = 32;
const CORONA: u32 = 64;
const NIGHT: u32 = 128;
const GHOSTS: u32 = 256;
const VIGNETTE: u32 = 512;
const NEAR: [u32; 2] = [1024, 512];
const FAR: [u32; 2] = [512, 512];
/// Pixels a point is blurred over at most (radius): `dof` looks two 16 pixel squares around each.
const REACH: f32 = 32.0;
/// Near texels around a point that the near grid spreads its light to, with what it needs on each side.
const NEAR_ROOM: u32 = 128;
/// The light that a lens's ghosts take theirs from, a far texel to each of its texels at its finest: as in
/// shaders/sight.slang.
const GHOST_LIGHT: [u32; 2] = [256, 128];
/// Its levels, each averaged over squares twice as wide as the one before.
const GHOST_LEVELS: u32 = 4;
/// Less blur than this (pixels) is not worth a pass.
const LEAST_BLUR: f64 = 0.25;

/// Before `table`, `inner`, `sunDisc` and `ghosts`, `Optics` in shaders/scene.slang.
#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable, Default)]
pub struct Optics {
    near: u64,
    far: u64,
    near_kernel: u64,
    far_kernel: u64,
    state: u64,
    blurred: u64,
    before: u64,
    tiles: u64,
    ghost_light: u64,
    ghost_image: u64,
    over: u64,
    flags: u32,
    cell: u32,
    near_used: [u32; 2],
    far_used: [u32; 2],
    cell_angle: f32,
    white: f32,
    sun_within: f32,
    blades: u32,
    faces: f32,
    focus: f32,
    blur_at: f32,
    front_apart: f32,
    front: f32,
    iris: f32,
    blades_in: f32,
    reach: f32,
    away_pupil: f32,
    seed: u32,
    pupil: f32,
    acuity: f32,
    adapted: f32,
    ghost_count: u32,
    unused: [u32; 2],
    own: [f32; 4],
    electrons: [f32; 4],
    read_noise: [f32; 4],
    left_colour: [f32; 4],
}

/// How many bytes `Optics` takes in all, with its tables.
pub const SIZE: usize =
    size_of::<Optics>() + 16 * (sight::RADII + 16 + sight::SUN_STEPS + 2 * sight::GHOSTS);

/// What a spread was made for: made anew where any of it changes by more than a hundredth.
#[derive(Debug, Clone, Copy, PartialEq)]
struct For {
    viewer: Viewer,
    /// The pupil's width (m), or the lens's f-number.
    opening: f64,
    pupil: f64,
    shape: u32,
    corona: bool,
    cell: f64,
    age: f32,
    pigment: f32,
    sensor: usize,
    blades: u32,
    halo: bool,
    ghosts: bool,
    /// The sun's radius, an angle.
    sun: f64,
}

impl For {
    fn near(&self, other: &For) -> bool {
        let close = |a: f64, b: f64| (a / b - 1.0).abs() < 0.01;
        self.viewer == other.viewer
            && close(self.opening, other.opening)
            && close(self.pupil, other.pupil)
            && (self.shape, self.corona) == (other.shape, other.corona)
            && close(self.cell, other.cell)
            && close(self.sun.max(1e-9), other.sun.max(1e-9))
            && (self.age, self.pigment, self.sensor, self.blades, self.halo, self.ghosts)
                == (other.age, other.pigment, other.sensor, other.blades, other.halo, other.ghosts)
    }
}

/// A spread, and that of the sun's disc (`Spread::over_disc`).
type Made = (Spread, Vec<[f32; 4]>);

/// What the frame tells the optics.
pub struct Seen<'a> {
    pub options: &'a Options,
    pub camera: &'a Camera,
    pub lens_width: f32,
    /// Of the picture the optics work on, and of the traced one.
    pub size: [u32; 2],
    pub traced: [u32; 2],
    /// The pupil's width, in meters.
    pub pupil: f32,
    pub exposure: f32,
    pub held: f32,
    pub sun_radius: f32,
    pub sun: bool,
    pub number: u32,
    /// Seconds since the frame before.
    pub seconds: f32,
}

pub struct Sight {
    state: Kernel,
    psf: Kernel,
    psf_rows: Kernel,
    psf_columns: Kernel,
    glare_in: Kernel,
    fft_rows: Kernel,
    fft_columns: Kernel,
    fft_back: Kernel,
    apply: Kernel,
    dof_tiles: Kernel,
    dof: Kernel,
    ghosts: Kernel,
    acuity_rows: Kernel,
    acuity: Kernel,
    near: Buffer,
    far: Buffer,
    near_kernel: Buffer,
    far_kernel: Buffer,
    numbers: Buffer,
    /// The light a lens's ghosts are of, at its levels, and what they draw, a far texel to each texel.
    ghost_light: Buffer,
    ghost_image: Buffer,
    /// The light beyond what the traced picture holds, and how large that is.
    over: Option<(Buffer, [u32; 2])>,
    /// For a camera, or an eye that sees less in the dark, as large as the picture: what it was before the lens
    /// (`Optics::before`, or what the eye smears), what the lens blurred of it, and how far in each square of it
    /// (`blurred` and `tiles`); and how large.
    sized: Option<([Buffer; 3], [u32; 2])>,
    made: Option<For>,
    /// Frames since the spread was made.
    since: u32,
    spread: Option<Made>,
    /// A spread being made on another thread, so that the render thread never waits for it, and what it is for.
    making: Option<(For, std::sync::mpsc::Receiver<Made>)>,
    /// The lens's ghosts, as `Optics::ghosts` has them, for the f-number they are of.
    ghost_table: Option<(f64, Vec<[f32; 4]>)>,
    pub focus: Focus,
    /// 1 over how far what is in the middle of the picture is, in meters, as last seen.
    pub middle: f32,
    /// What the numbers of the frame now are.
    optics: Optics,
    flags: u32,
}

/// Where in `Optics::state` how near the middle of the picture is.
pub const MIDDLE: u64 = 4;

impl Sight {
    /// With the kernels made from `SHADERS`, in that order.
    pub fn new(gpu: &Gpu, kernels: [Kernel; 14]) -> Result<Self> {
        let [
            state,
            psf,
            psf_rows,
            psf_columns,
            glare_in,
            fft_rows,
            fft_columns,
            fft_back,
            apply,
            dof_tiles,
            dof,
            ghosts,
            acuity_rows,
            acuity,
        ] = kernels;
        let usage = vk::BufferUsageFlags::STORAGE_BUFFER
            | vk::BufferUsageFlags::TRANSFER_DST
            | vk::BufferUsageFlags::TRANSFER_SRC;
        // Two planes of complex numbers in each grid; the spread's waves, four numbers a texel
        let grid = |[wide, high]: [u32; 2]| 16 * u64::from(wide * high);
        let near = gpu.buffer("near light", grid(NEAR), usage, MemoryLocation::GpuOnly)?;
        let far = gpu.buffer("far light", grid(FAR), usage, MemoryLocation::GpuOnly)?;
        let near_kernel = gpu.buffer("near spread", grid(NEAR), usage, MemoryLocation::GpuOnly)?;
        let far_kernel = gpu.buffer("far spread", grid(FAR), usage, MemoryLocation::GpuOnly)?;
        let numbers = gpu.buffer("optics state", 16, usage, MemoryLocation::GpuOnly)?;
        let [wide, high] = GHOST_LIGHT;
        let levels: u64 =
            (0..GHOST_LEVELS).map(|level| u64::from((wide >> level) * (high >> level))).sum();
        let ghost_light =
            gpu.buffer("ghosts' light", 16 * levels, usage, MemoryLocation::GpuOnly)?;
        let ghost_image =
            gpu.buffer("ghosts", 16 * u64::from(wide * high), usage, MemoryLocation::GpuOnly)?;
        Ok(Sight {
            state,
            psf,
            psf_rows,
            psf_columns,
            glare_in,
            fft_rows,
            fft_columns,
            fft_back,
            apply,
            dof_tiles,
            dof,
            ghosts,
            acuity_rows,
            acuity,
            near,
            far,
            near_kernel,
            far_kernel,
            numbers,
            ghost_light,
            ghost_image,
            over: None,
            sized: None,
            made: None,
            since: 0,
            spread: None,
            making: None,
            ghost_table: None,
            focus: Focus::default(),
            middle: 0.0,
            optics: Optics::default(),
            flags: 0,
        })
    }

    /// The numbers for a frame, as `Optics` and its tables, and whether the optics do anything in it. A larger picture
    /// than before for a camera needs room, and what it had is let go with `held`.
    pub fn numbers(&mut self, gpu: &Gpu, seen: &Seen, held: &mut Held) -> Result<Option<Vec<u8>>> {
        let options = seen.options;
        let camera = options.viewer != Viewer::Eye;
        let eye = options.viewer != Viewer::Camera;
        if !camera && !options.glare && !options.night {
            self.off();
            return Ok(None);
        }
        let [width, height] = seen.size;
        let cell =
            width.div_ceil(NEAR[0] - NEAR_ROOM).max(height.div_ceil(NEAR[1] - NEAR_ROOM)).max(1);
        let near_used = seen.size.map(|size| size.div_ceil(cell));
        let far_used = near_used.map(|size| size.div_ceil(4));
        let pixel = 2.0 * f64::from(seen.lens_width) / f64::from(width);
        let cell_angle = f64::from(cell) * pixel;
        let tangent = f64::from(seen.camera.tangent[0]);
        let (_, sensor, pixels) = sight::SENSORS[options.sensor.min(sight::SENSORS.len() - 1)];
        let lens = sight::Camera {
            sensor: sensor / 1000.0,
            pixels,
            f_number: f64::from(options.f_number.max(0.7)),
            blades: options.blades,
            ghosts: options.ghosts,
        };
        // Where the camera is focused, in 1 over meters
        let focus = match options.focus {
            Some(far) => 1.0 / f64::from(far.max(sight::NEAREST as f32)),
            None => {
                let middle = f64::from(self.middle);
                self.focus
                    .follow(if middle > 0.0 { 1.0 / middle } else { 1e6 }, f64::from(seen.seconds));
                self.focus.at
            }
        };
        let focused = 1.0 / focus.max(1e-6);
        let wanted = For {
            viewer: options.viewer,
            opening: if camera { lens.f_number } else { f64::from(seen.pupil) },
            pupil: if eye { f64::from(seen.pupil).max(1e-5) } else { 1.0 },
            shape: options.glare_shape,
            corona: eye && options.corona,
            cell: cell_angle,
            age: options.eye_age,
            pigment: options.pigment,
            sensor: options.sensor,
            blades: options.blades,
            halo: eye && options.halo,
            ghosts: camera && options.ghosts,
            sun: f64::from(seen.sun_radius),
        };
        self.since += 1;
        let mut remake = false;
        if let Some((made, receiver)) = &self.making {
            match receiver.try_recv() {
                Ok(spread) => {
                    if made.viewer == wanted.viewer {
                        self.spread = Some(spread);
                        self.made = Some(*made);
                        self.since = 0;
                        remake = true;
                    }
                    self.making = None;
                }
                Err(std::sync::mpsc::TryRecvError::Empty) => {}
                Err(std::sync::mpsc::TryRecvError::Disconnected) => self.making = None,
            }
        }
        let wants = match self.made {
            None => true,
            Some(made) => !made.near(&wanted) && (self.since >= 4 || made.viewer != wanted.viewer),
        };
        if wants && !remake {
            let pigment = f64::from(options.pigment);
            let age = f64::from(options.eye_age);
            let make = move || {
                let retina = || Spread::eye(
                    &sight::Eye { pupil: wanted.pupil, age, pigment, halo: wanted.halo }, cell_angle,
                );
                let spread = if camera {
                    let lens = Spread::camera(&lens, tangent, focused, cell_angle);
                    if eye { retina().combined(lens, cell_angle) } else { lens }
                } else {
                    retina()
                };
                let disc = spread.over_disc(wanted.sun.max(1e-6));
                (spread, disc)
            };
            // The first spread, or one for another viewer, is made at once; one that follows a pupil or a lens is made
            // aside (about 1.6 ms) and used from the frame after it is done
            if self.spread.is_none() || self.made.is_none_or(|made| made.viewer != wanted.viewer) {
                self.making = None;
                self.spread = Some(make());
                self.made = Some(wanted);
                self.since = 0;
                remake = true;
            } else if self.making.is_none() {
                let (sender, receiver) = std::sync::mpsc::channel();
                let aside = std::thread::Builder::new().name("specter spread".into());
                if aside.spawn(move || sender.send(make()).ok()).is_ok() {
                    self.making = Some((wanted, receiver));
                }
            }
        }
        let Some((spread, disc)) = &self.spread else { return Ok(None) };
        // An eye adapted to little light sees less finely: the rods see in the dark, and they are pooled
        let adapted = f64::from(specter_core::eye::adapting(seen.exposure));
        let acuity = sight::night_blur(adapted) / pixel;
        let night = eye && options.night && acuity > LEAST_BLUR;
        let small = |[wide, high]: [u32; 2]| wide < width || high < height;
        if (camera || night) && self.sized.as_ref().is_none_or(|(_, size)| small(*size)) {
            let usage = vk::BufferUsageFlags::STORAGE_BUFFER;
            let bytes = 16 * u64::from(width * height);
            // (and the picture averaged over 2, 4 and 8 pixels: `dofLevel` in shaders/sight.slang)
            let squares =
                16 * (1 + 2 * (64 + 16 + 4)) * u64::from(width.div_ceil(16) * height.div_ceil(16));
            let made = [
                gpu.buffer("before the lens", bytes, usage, MemoryLocation::GpuOnly)?,
                gpu.buffer("blurred by the lens", bytes, usage, MemoryLocation::GpuOnly)?,
                gpu.buffer("how far it blurs", squares, usage, MemoryLocation::GpuOnly)?,
            ];
            if let Some((old, _)) = self.sized.replace((made, seen.size)) {
                held.buffers.extend(old);
            }
        }
        let [traced_wide, traced_high] = seen.traced;
        if self
            .over
            .as_ref()
            .is_none_or(|(_, [wide, high])| *wide < traced_wide || *high < traced_high)
        {
            let bytes = 16 * u64::from(traced_wide * traced_high);
            let usage = vk::BufferUsageFlags::STORAGE_BUFFER;
            let over = gpu.buffer("light beyond held", bytes, usage, MemoryLocation::GpuOnly)?;
            if let Some((old, _)) = self.over.replace((over, seen.traced)) {
                held.buffers.push(old);
            }
        }
        let sized =
            |which: usize| self.sized.as_ref().map_or(0, |(buffers, _)| buffers[which].address);
        let iris = lens.iris();
        let round = lens.f_number <= sight::WIDEST;
        // The front opening, as wide as the iris at its widest, hides half of it from the picture's corners when it is
        // open that wide
        let corner = f64::from(seen.camera.tangent[0]).hypot(f64::from(seen.camera.tangent[1]));
        let (mut low, mut high) = (0.0, 2.0);
        for _ in 0..50 {
            let apart = (low + high) / 2.0;
            if sight::overlap(1.0, 1.0, apart) > 0.5 { low = apart } else { high = apart }
        }
        let front_apart = low / corner.max(1e-6);
        // (the shutter as the camera meters for itself, as motion blur has it)
        let metered =
            specter_core::eye::Camera::metered(specter_core::eye::adapting(seen.exposure));
        let grain = lens.grain(f64::from(width), f64::from(metered.shutter));
        let held_by = f64::from(seen.held.max(1e-12));
        let left = sight::left_colours();
        let own = spread.inner[0];
        let sun_within = (1.1 * f64::from(seen.sun_radius)).max(2.0 * pixel).cos();
        let flags = [
            (GLARE, options.glare),
            (CAMERA, camera),
            (REMAKE, remake),
            (FOCUS, camera && options.dof),
            (GRAIN, camera && options.grain && options.noise_max > 0.0),
            (SUN, options.glare && seen.sun),
            (CORONA, eye && options.glare && options.corona),
            (NIGHT, night),
            (GHOSTS, camera && options.ghosts),
            (VIGNETTE, camera && options.vignette),
        ]
        .into_iter()
        .filter(|&(_, on)| on)
        .fold(0, |flags, (flag, _)| flags | flag);
        self.flags = flags;
        self.optics = Optics {
            near: self.near.address,
            far: self.far.address,
            near_kernel: self.near_kernel.address,
            far_kernel: self.far_kernel.address,
            state: self.numbers.address,
            blurred: sized(1),
            before: sized(0),
            tiles: sized(2),
            ghost_light: self.ghost_light.address,
            ghost_image: self.ghost_image.address,
            over: self.over.as_ref().map_or(0, |(over, _)| over.address),
            flags,
            cell,
            near_used,
            far_used,
            cell_angle: cell_angle as f32,
            white: seen.held / seen.exposure.max(1e-12),
            sun_within: sun_within as f32,
            blades: if camera && !round { options.blades } else { 0 },
            faces: iris.faces() as f32,
            focus: focus as f32,
            blur_at: (lens.opening(tangent, focused) / 2.0 / pixel) as f32,
            front_apart: front_apart as f32,
            front: 1.0,
            iris: (sight::WIDEST / lens.f_number) as f32,
            blades_in: iris.inner as f32,
            reach: REACH,
            away_pupil: (1.0 / sight::EXIT_PUPIL) as f32,
            seed: seen.number,
            pupil: seen.pupil,
            acuity: acuity as f32,
            adapted: adapted as f32,
            ghost_count: if flags & GHOSTS != 0 { sight::GHOSTS as u32 } else { 0 },
            unused: [options.glare_shape, options.noise_max.to_bits()],
            own: [own[0], own[1], own[2], 0.0],
            electrons: [0, 1, 2, 0].map(|channel| (grain.electrons[channel] / held_by) as f32),
            read_noise: [0, 1, 2, 0].map(|channel| grain.read[channel] as f32),
            left_colour: [left[0] as f32, left[1] as f32, left[2] as f32, 0.0],
        };
        let mut bytes = Vec::with_capacity(SIZE);
        bytes.extend_from_slice(bytemuck::bytes_of(&self.optics));
        bytes.extend_from_slice(bytemuck::cast_slice(&spread.table));
        let mut inner = spread.inner.clone();
        inner.resize(16, [0.0; 4]);
        bytes.extend_from_slice(bytemuck::cast_slice(&inner));
        bytes.extend_from_slice(bytemuck::cast_slice(disc));
        if self.ghost_table.as_ref().is_none_or(|(f_number, _)| *f_number != lens.f_number) {
            let table = sight::ghosts(lens.f_number)
                .iter()
                .take(sight::GHOSTS)
                .flat_map(|ghost| {
                    let [r, g, b] = ghost.light.map(|light| light as f32);
                    [[ghost.scale as f32, ghost.radius as f32, 0.0, 0.0], [r, g, b, 0.0]]
                })
                .collect();
            self.ghost_table = Some((lens.f_number, table));
        }
        let mut ghosts =
            self.ghost_table.as_ref().map_or_else(Vec::new, |(_, table)| table.clone());
        ghosts.resize(2 * sight::GHOSTS, [0.0; 4]);
        bytes.extend_from_slice(bytemuck::cast_slice(&ghosts));
        Ok(Some(bytes))
    }

    /// The optics do nothing in this frame.
    pub fn off(&mut self) {
        self.flags = 0;
    }

    /// Records the optics' work on the picture, after it was cleaned: `ready` binds a kernel.
    pub fn record(
        &self,
        device: &ash::Device,
        commands: vk::CommandBuffer,
        size: [u32; 2],
        ready: impl Fn(&Kernel),
        mut part: impl FnMut(&'static str),
    ) {
        let flags = self.flags;
        if flags & (GLARE | CAMERA | NIGHT) == 0 {
            return;
        }
        let o = &self.optics;
        // SAFETY: recorded into a command buffer that is being recorded, with what the frame's numbers point to.
        unsafe {
            let go = |kernel: &Kernel, groups: [u32; 2]| {
                ready(kernel);
                device.cmd_dispatch(commands, groups[0], groups[1], 1);
                gpu::full_barrier(device, commands);
            };
            go(&self.state, [1, 1]);
            if flags & REMAKE != 0 {
                go(&self.psf, [NEAR[0] / 8, (NEAR[1] + FAR[1]) / 8]);
                go(&self.psf_rows, [NEAR[1] + FAR[1], 1]);
                go(&self.psf_columns, [NEAR[0] + FAR[0], 1]);
                part("spread made");
            }
            if flags & FOCUS != 0 {
                go(&self.dof_tiles, size.map(|size| size.div_ceil(16)));
                go(&self.dof, size.map(|size| size.div_ceil(8)));
                part("depth of field");
            }
            if flags & (GLARE | CAMERA) != 0 {
                go(&self.glare_in, o.far_used.map(|used| used.div_ceil(8)));
                if flags & GLARE != 0 {
                    let rows = o.near_used[1] + o.far_used[1];
                    go(&self.fft_rows, [rows, 1]);
                    go(&self.fft_columns, [NEAR[0] / 2 + 1 + FAR[0] / 2 + 1, 1]);
                    go(&self.fft_back, [rows, 1]);
                }
                if flags & GHOSTS != 0 {
                    go(&self.ghosts, o.far_used.map(|used| used.div_ceil(8)));
                }
                go(&self.apply, size.map(|size| size.div_ceil(8)));
                part("optics");
            }
            if flags & NIGHT != 0 {
                go(&self.acuity_rows, size.map(|size| size.div_ceil(8)));
                go(&self.acuity, size.map(|size| size.div_ceil(8)));
                part("night sight");
            }
        }
    }

    /// Where the card keeps how near the middle of the picture is.
    pub fn middle_at(&self) -> (vk::Buffer, u64) {
        (self.numbers.raw, MIDDLE)
    }

    /// The kernel made from the shader NAME, if it is one of these.
    pub fn pipeline(&mut self, name: &str) -> Option<&mut vk::Pipeline> {
        Some(match name {
            "sight_state" => &mut self.state.pipeline,
            "psf" => &mut self.psf.pipeline,
            "psf_rows" => &mut self.psf_rows.pipeline,
            "psf_columns" => &mut self.psf_columns.pipeline,
            "glare_in" => &mut self.glare_in.pipeline,
            "fft_rows" => &mut self.fft_rows.pipeline,
            "fft_columns" => &mut self.fft_columns.pipeline,
            "fft_back" => &mut self.fft_back.pipeline,
            "sight_apply" => &mut self.apply.pipeline,
            "dof_tiles" => &mut self.dof_tiles.pipeline,
            "dof" => &mut self.dof.pipeline,
            "ghosts" => &mut self.ghosts.pipeline,
            "acuity_rows" => &mut self.acuity_rows.pipeline,
            "acuity" => &mut self.acuity.pipeline,
            _ => return None,
        })
    }

    pub fn pipelines(&self) -> [vk::Pipeline; 14] {
        [
            &self.state,
            &self.psf,
            &self.psf_rows,
            &self.psf_columns,
            &self.glare_in,
            &self.fft_rows,
            &self.fft_columns,
            &self.fft_back,
            &self.apply,
            &self.dof_tiles,
            &self.dof,
            &self.ghosts,
            &self.acuity_rows,
            &self.acuity,
        ]
        .map(|kernel| kernel.pipeline)
    }

    pub fn retire(&mut self) -> Vec<Buffer> {
        let mut all: Vec<Buffer> = [
            &mut self.near,
            &mut self.far,
            &mut self.near_kernel,
            &mut self.far_kernel,
            &mut self.numbers,
            &mut self.ghost_light,
            &mut self.ghost_image,
        ]
        .map(std::mem::take)
        .into();
        all.extend(self.sized.take().into_iter().flat_map(|(buffers, _)| buffers));
        all.extend(self.over.take().map(|(over, _)| over));
        all
    }
}
