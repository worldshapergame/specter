//! The passes that draw a frame, and the frames on their way to the screen.

use crate::caustics::{self, Caustics};
use crate::cells::{self, Cells};
use crate::clean::{Cleaner, resource};
use crate::clock::{Clock, Times};
use crate::closed::Closed;
use crate::geometry::{Placed, Top};
use crate::glow::{self, Glows};
use crate::gpu::{self, Buffer, Gpu, Held, Image, Work};
use crate::kept::{Kept, Resting};
use crate::kernel::Kernel;
use crate::light::{GpuLamp, Lamps};
use crate::moving::{Around, Drawn, Makers, Moving, Trail, write_glares};
use crate::screen::{self, Tables, Viewing};
use crate::sight::{self, Sight};
use crate::sky_sun::SkySun;
use crate::skylight::Skylight;
use crate::spare::Spare;
use crate::store::{Shown, Still, Store};
use crate::{Error, Light, Options, Result, learned, matter, reload};
use ash::vk;
use bytemuck::{Pod, Zeroable};
use gpu_allocator::MemoryLocation;
use specter_core::air;
use specter_core::appearance;
use specter_core::display::Display;
use specter_core::eye::{self, Viewer};
use specter_core::levels::{Outside, Upright, Usual, sunlight};
use specter_core::scene::{Beam, Camera, Lamp, SUN_RADIUS, Sun};
use specter_core::spectral::{self, Bands, brightness};
use specter_core::stars;
use specter_vendor::reconstruction::Inputs;
use std::sync::Arc;
use std::time::{Duration, Instant};

/// What the picture shows.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum View {
    /// What the eye sees.
    Color,
    Normal,
    /// A colour for each material.
    Material,
    /// The surfaces' own colour, without light.
    Plain,
}

/// A camera as the kernels read it: to the right and upwards as long as the tangents of half the picture.
#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct Eye {
    position: [f32; 3],
    forward: [f32; 3],
    right: [f32; 3],
    up: [f32; 3],
}

impl Eye {
    fn of(camera: &Camera) -> Self {
        Eye {
            position: camera.position,
            forward: camera.forward,
            right: camera.right.map(|value| value * camera.tangent[0]),
            up: camera.up.map(|value| value * camera.tangent[1]),
        }
    }
}

/// What the kernels know of a frame: `Frame` in shaders/scene.slang.
#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct Frame {
    eye: Eye,
    /// Where it was a frame ago.
    before: Eye,
    /// Of the traced picture, and of the one shown.
    size: [u32; 2],
    shown: [u32; 2],
    /// How far from the middle of its pixel each ray goes through the picture, in pixels.
    jitter: [f32; 2],
    units_per_meter: f32,
    /// Half the angle one shown pixel is wide, doubled: how much wider a ray gets with each unit of its way.
    spread: f32,
    instances: u64,
    materials: u64,
    sky: i32,
    view: u32,
    /// Not 0: the picture is taken from what was cleaned.
    cleaned: u32,
    number: u32,
    seen: u64,
    state: u64,
    sum: u64,
    summed: u32,
    flags: u32,
    lamps: u64,
    lamp_count: u32,
    sky_strength: f32,
    sun: Bands,
    sun_towards: [f32; 3],
    sun_radius: f32,
    sky_plain: Bands,
    cells: cells::Lists,
    counts: u64,
    later: u64,
    shines: u64,
    /// The lamps from there on come, go and move.
    lamps_fixed: u32,
    /// By how much of itself the sun was another a few frames ago.
    sun_fading: f32,
    /// How bright the light outside is, in lux: the sun's on what faces it, and the sky's on the ground.
    outdoor: f32,
    /// Where the brightest of the sky's picture was last seen, and half its brightness there: 0 where the middle of what
    /// is as bright is not looked for (shaders/sky_sun.slang).
    sky_sun_was: [f32; 3],
    sky_sun_half: f32,
    /// (so what follows stays on eight bytes)
    saturation: f32,
    /// What light is multiplied by to be shown, where 1 is white.
    exposure: f32,
    /// And what it is multiplied by in the traced picture.
    held: f32,
    /// How many triangles all glares have together.
    glare_count: u32,
    /// In seconds, since the renderer was made.
    time: f32,
    /// How much of the picture is how bright.
    meter: u64,
    shiners: u64,
    embers: u64,
    glows: u64,
    groups: u64,
    shiner_count: u32,
    ember_count: u32,
    /// How bright a flame is where the game shows it white, and whether it is as bright as one anywhere else.
    flame: f32,
    burns: u32,
    glares: u64,
    depths: u64,
    /// As `jitter` was a frame ago.
    jitter_before: [f32; 2],
    deeps: u64,
    dents: u64,
    grains: u64,
    /// For each texture, how often it was seen larger than it is: in frames that `LOOKING` is set for.
    looked: u64,
    /// How much deeper the reliefs of surfaces are than found.
    deeper: f32,
    network: u32,
    /// The sun's light that water and clear solids bend, or mirrors turn, where `CAUSTICS` says so.
    caustics: caustics::Lists,
    /// For how many frames back light is gathered into this picture, 0: none; and whether a camera gathers it.
    blur: f32,
    blur_by: u32,
    /// Where what each traced pixel shows was while light was gathered; the longest of that for each tile of the shown
    /// picture; and what the blur makes of each shown pixel.
    paths: u64,
    blur_tiles: u64,
    blurred: u64,
    /// The sky's light from the air, for where the sun is (`Slot::air`), or 0; which way is up for it; what its light is
    /// multiplied by to send down what the sky does, 0 where the sky's picture is kept; and the way to the sun it is for.
    air: u64,
    air_up: [f32; 3],
    air_fit: f32,
    air_sun: [f32; 3],
    lens: u32,
    /// The stars, and the cells of the sky they are listed in, then the lists (`Renderer::stars`), or 0; the ways in the
    /// world toward the equinox, right ascension 6 hours and the north celestial pole; how much they show; how wide each
    /// is seen, in radians; and what the air takes of starlight from straight up.
    stars: u64,
    star_cells: u64,
    stars_x: [f32; 3],
    stars_on: f32,
    stars_y: [f32; 3],
    stars_wide: f32,
    stars_z: [f32; 3],
    lens_width: f32,
    stars_depth: Bands,
    /// What the eye or the camera does to the picture: `Optics` in shaders/scene.slang, in `Slot::numbers` after this.
    optics: u64,
    /// How light looks, in the scene and then on the screen.
    seeing: Seeing,
    probes: u64,
    probe_count: u32,
    probe_white: f32,
    /// Film only local medium: centre xyz and density; half extents xyz and height falloff; albedo xyz and
    /// anisotropy; steps and unused (`volumeCenter` .. `volumeSteps` in shaders/light.slang).
    volume_center: [f32; 4],
    volume_half: [f32; 4],
    volume_albedo: [f32; 4],
    volume_steps: [f32; 4],
    // MoonFrame in shaders/moon.slang. Keep these out of the shared Frame ABI.
    lunar_towards: [f32; 3],
    lunar_radius: f32,
    lunar_pole: [f32; 3],
    lunar_air: f32,
    lunar_map: u64,
    lunar_day: f32,
    lunar_earth: f32,
}

// The shared shader Frame ends before the volume and lunar extensions.
const _: () = assert!(std::mem::offset_of!(Frame, volume_center) == 1056);
const _: () = assert!(size_of::<Frame>() == 1056 + 7 * 16);

/// `Viewing` in shaders/scene.slang: `appearance::Viewing`.
#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct Conditions {
    gains: [f32; 3],
    lit: f32,
    bright: f32,
    power: f32,
    white: f32,
    tint: f32,
    pale: f32,
    surround: f32,
}

impl From<appearance::Viewing> for Conditions {
    fn from(viewing: appearance::Viewing) -> Self {
        let appearance::Viewing { gains, lit, bright, power, white, tint, pale, surround } =
            viewing;
        Conditions { gains, lit, bright, power, white, tint, pale, surround }
    }
}

/// `Seeing` there: `appearance::Look`.
#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct Seeing {
    to_cones: [[f32; 3]; 3],
    scene: Conditions,
    screen: Conditions,
    from_cones: [[f32; 3]; 3],
    cones: f32,
    rods: [f32; 3],
    knee: f32,
    shown: f32,
}

impl From<appearance::Look> for Seeing {
    fn from(look: appearance::Look) -> Self {
        let appearance::Look { to_cones, scene, screen, from_cones, cones, rods, knee, shown } =
            look;
        Seeing {
            to_cones,
            scene: scene.into(),
            screen: screen.into(),
            from_cones,
            cones,
            rods,
            knee,
            shown,
        }
    }
}

/// Where in `State` the number of things that glow is.
const GLOWS: u64 = 44;

/// How much of a lamp's brightness in a frame goes into what it was lately.
const LATELY: f32 = 0.1;

/// For `Frame::flags`.
const CLOSED: u32 = 1;
const LOOKING: u32 = 2;
/// Nothing of a frame before is of this scene: what the card keeps for itself of the scene is not to be read.
const AFRESH: u32 = 4;
/// The sun's light that water and clear solids bend, or mirrors turn, comes by paths from the sun: `Frame::caustics`.
const CAUSTICS: u32 = 8;
/// The wavelengths of what is seen part where they go out of what bends them unlike each other (`Options::parts`).
const PARTS: u32 = 16;
/// Light is shown as it is, not as it looks (not `Options::tonemap`).
const AS_IT_IS: u32 = 32;
/// Colours are shown without the tables of the screen (not `Options::lut`).
const NO_TABLES: u32 = 64;
/// What was made of the frame before is not to be mixed with this one.
const CUT: u32 = 128;
const DIRECT_ONLY: u32 = 256;
/// Every so many frames, what is seen from near is counted.
const LOOK_EVERY: u32 = 8;
/// What that is counted in: a number for each texture.
const LOOKED: u64 = 4 * crate::textures::MOST as u64;

/// `Seen` in shaders/scene.slang: so many bytes for each pixel traced.
const SEEN: u64 = 48;
/// How far it is from the eye, in this frame and the last, and where it was then.
// Three depths, two shadow masks, incoming reflected light and two histories.
// Normals and held emission end at 23. Glass has two independent RGB
// transmission histories, with the corresponding reflected hit distance.
const DEPTHS: u64 = 31 * 4;
/// Those of `SEEN` that are for later: each pixel may ask for two.
const LATER: u64 = 2 * SEEN;
/// `Dented` there, for each of the three that may have one.
const DENTS: u64 = 3 * 16;
/// What `meter` in shaders/eye.slang counts in, and how many pixels, across and down, it looks at one of.
const METER: u64 = 4 * eye::METERED as u64;
const METERED: u32 = 4;
/// The brightness of the sky's picture, the first thing in `State`, is read back after that, then its brightest, then
/// how near what is in the middle of the picture is (`Sight::middle`), and then the middle of the sky's sun.
// Four indirect counts and the first twelve words of CausticWork. Piggyback
// on an existing, fenced readback only when pass timings are requested.
const PROFILE_AT: u64 = METER + 28;
const PROFILE_LIGHT: u64 = PROFILE_AT + 4 * cells::LATER;
const METERED_SIZE: u64 = PROFILE_LIGHT + 48;
/// Where `State.skySun` is.
const SKY_SUN: u64 = GLOWS + 4;
/// Where `State.skyMiddle` is, and what one is in it.
const SKY_MIDDLE: u64 = 316;
const MIDDLE_ONE: f32 = 1024.0;
/// In every so many frames the brightest of the sky's picture is looked for.
const SKY_SUN_EVERY: u32 = 4;
/// How low a sun the sky shows was last seen, at most, where it is taken to have set and is followed on under the
/// horizon: the sine of 6 degrees. (One that is gone from higher up jumped: the game set another time of day)
const SET: f32 = 0.1;
/// Where in `Slot::numbers` the optics' numbers are, after the frame's.
const OPTICS_AT: usize = size_of::<Frame>().next_multiple_of(64);
/// `SPOT_COUNT` in shaders/spots.slang: they come after that, twice two numbers for each.
const SPOTS: u32 = 32 * 18 * 16;
const SPOTTED: u64 = 8 * SPOTS as u64;
/// And what the slow way adds up there.
const SUM: u64 = 16;
/// Where what a pixel shows was while light was gathered, two pairs of floats; and the same for each tile, that the blur
/// makes of a pixel, and how many pixels a tile is wide and high.
const PATHS: u64 = 16;
const BLURRED: u64 = 16;
const BLUR_TILE: u32 = 16;
/// The blur goes back no further than so many frames, where frames come far sooner than light is gathered.
const BLUR_FRAMES: f32 = 2.0;
/// Where the sky sends less on level ground than so many lux and nothing tells where the sun is, it is night: the sky is
/// the air's own light at night, where its picture is plain.
const DARK: f32 = 1.0;
/// Where the sky's sun is higher than this sine (3 degrees), no star shows beside the sky's light, and none is looked for.
const STARS_UNDER: f32 = 0.05;
/// Where nothing tells how the sky turns: the pole so high (40 degrees), toward the world's second axis as far as that is
/// level (a guess: games tell no north), the sky turning as fast as the Earth does, in radians a second.
const STARS_POLE: f32 = 0.698;
const STARS_TURN: f32 = 7.292e-5;
/// How wide a star is seen, in traced pixels (the spread of its blur): as wide as the picture can show.
const STAR_WIDE: f32 = 0.6;
/// `State` there, with room to grow.
const STATE: u64 = 512;

/// A number below 1 that no earlier one is close to, for each number from 1: Halton's.
fn spread_out(mut number: u32, base: u32) -> f32 {
    let (mut value, mut part) = (0.0, 1.0);
    while number > 0 {
        part /= base as f32;
        value += part * (number % base) as f32;
        number /= base;
    }
    value
}

/// Where in their pixels the rays of a frame go: from -0.5 to 0.5.
fn jitter(number: u32, scale: f32) -> [f32; 2] {
    // (NVIDIA asks for at least 32 places, and for more the fewer pixels are traced)
    let places = ((8.0 / (scale * scale)).ceil() as u32).max(32);
    [2, 3].map(|base| spread_out(number % places + 1, base) - 0.5)
}

/// Where a finished picture goes: an image in the general layout.
#[derive(Clone, Copy)]
pub struct Target {
    pub image: vk::Image,
    pub width: u32,
    pub height: u32,
}

/// Where a finished picture is also left for the presenter's late warp and the frames it makes between (specter-
/// present's `Keep`): the picture and its motion, both in the general layout; the frame's last command writes `tag`,
/// four bytes, at the start of `tags`.
#[derive(Clone, Copy)]
pub struct Keep {
    pub picture: vk::Image,
    pub motion: vk::Image,
    pub depth: vk::Image,
    pub tags: vk::Buffer,
    pub tag: u32,
}

/// Gives a [`Keep`] for a picture of the shown size and of the traced one, if there is one.
pub type Keeper<'a> = &'a mut dyn FnMut([u32; 2], [u32; 2]) -> Option<Keep>;

/// One picture to draw.
#[derive(Clone, Copy)]
pub struct Shot {
    pub camera: Camera,
    pub width: u32,
    pub height: u32,
    pub view: View,
}

/// What the game drew for one picture.
#[derive(Clone, Copy, Default)]
pub struct Game<'a> {
    pub drawn: &'a [Drawn],
    /// What has not changed for some time, and is kept from now on under the number beside it.
    pub keep: &'a [(u32, Drawn)],
    /// What is seen in this frame of all that is kept, those new ones too.
    pub kept: &'a [Kept],
    /// What is not kept any longer.
    pub gone: &'a [u32],
    /// What else it drew, and is to be seen from now on, until the next time there is such a list.
    pub lasting: Option<&'a [Drawn]>,
    /// What it draws behind everything, all round: six pictures in one, as `skyAt` in shaders/scene.slang wants them.
    pub sky: Option<Shown>,
    /// The lamps that come, go and move.
    pub lamps: &'a [Lamp],
    /// How bright the lamps are that follow each of the game's flickers; 1 for those it does not say.
    pub flickers: &'a [f32],
    /// The way to the sun, where it was found from what the game drew; a sun its map tells of comes first.
    pub sun: Option<[f32; 3]>,
    /// All that the game asked of the card before this picture is on its way there, so that half of the picture may be
    /// sent after it by itself ([`Renderer::halves`]): what the game drew is not in the card's memory before that.
    pub sent: bool,
}

/// How many frames may be on their way at once; DXVK lets three wait.
pub const SLOTS: usize = 4;
/// About so many multiplications the networks do in a frame where nobody says what the card leaves unused.
const THOUGHTS: u64 = 600 << 20;
/// What the recogniser of materials and SPAN do in each frame at least, while there is something new to think about,
/// whether the card leaves room or not: with none at all (a game whose card is what it waits for, as the usual one at
/// full size) nothing would ever be recognised, and no surface would have depth or grain. Each texture is thought about
/// once and then kept on the shelf, so this costs only in the first frames something new is seen. Only DAT waits for
/// room the frames leave.
const THINKING: u64 = 256 << 20;
/// One frame may be the last to show what stayed before, and each one after it bring something else that stays.
pub const TURNS: u32 = SLOTS as u32 + 1;

/// What one frame on its way to the screen needs for itself.
struct Slot {
    pool: vk::CommandPool,
    commands: vk::CommandBuffer,
    set: vk::DescriptorSet,
    numbers: Buffer,
    clock: Clock,
    top: Top,
    moving: Moving,
    lamps: Lamps,
    held: Held,
    /// Which frame it was used for last; 0: none.
    frame: u32,
    /// How much of its picture was how bright.
    metered: Buffer,
    /// Which of the game's draws shine.
    shiners: Buffer,
    /// And which dazzle the eye.
    glares: Buffer,
    /// When that is of any use: how long after the frame before, in seconds, and whether that one was of something else.
    look: Option<(f32, bool)>,
    sampled_pixels: u32,
    /// What was seen from near, if it was counted in its frame.
    looked: Buffer,
    looking: bool,
    /// How many multiplications the network did in its frame.
    thought: u64,
    /// The sky's light from the air, and which of `Skylight`'s tables it holds.
    air: Buffer,
    air_made: Option<u32>,
}

/// The images a picture is made in, all as large as the traced one: its light, and what is known of the surface seen.
struct Traced {
    /// The light, what comes back evenly, what as from a mirror, the normal and roughness, the depth, the motion, and
    /// the motion of what is mirrored.
    images: [Image; 7],
    fresh: bool,
    /// What light falls on in each pixel.
    seen: Buffer,
    /// And where it comes from, if that is not known.
    later: Buffer,
    /// What mirrors in some pixels.
    shines: Buffer,
    /// How far from the eye what each shows is, and was.
    depths: Buffer,
    /// And where in the depth of a surface it lies.
    dents: Buffer,
    /// For the slow way, what it has come to so far.
    sum: Option<Buffer>,
    /// Two alternating native-size histories for the live fallback, never used by truth.
    history: Option<Buffer>,
    /// Where what each pixel shows was while light was gathered: half that time ago, and all of it.
    paths: Buffer,
}

/// What the blur makes of each shown pixel, and the longest way anything went in each tile.
struct Blurs {
    size: [u32; 2],
    blurred: Buffer,
    tiles: Buffer,
}

/// What goes to Anorix and comes back, which works on the CPU's side: the shown picture, how its pixels moved, and the
/// picture made of it. One of each is enough: the card is done with those of the frame before once it has come to the
/// middle of this one, and they are kept, as making them anew takes longer than filling them.
struct Crossing {
    size: [u32; 2],
    network: [u32; 2],
    down: Buffer,
    motion: Buffer,
    up: Buffer,
    history: Buffer,
    last: Option<(u32, specter_vendor::anorix::Choice)>,
    fence: vk::Fence,
    #[cfg(windows)]
    shared: Option<crate::shared::Pictures>,
    #[cfg(windows)]
    tried: Option<(u32,u32)>,
}

impl Crossing {
    fn new(gpu: &Gpu, size: [u32; 2], network: [u32; 2]) -> Result<Self> {
        let pixels = u64::from(network[0]) * u64::from(network[1]);
        let displayed = u64::from(size[0]) * u64::from(size[1]);
        specter_core::say!("Anorix processing {network:?} after reconstruction at {size:?}");
        // SAFETY: a plain fence.
        let fence = unsafe { gpu.device.create_fence(&vk::FenceCreateInfo::default(), None)? };
        let mut made = Crossing {
            size,
            network,
            #[cfg(windows)]
            shared: None,
            #[cfg(windows)]
            tried: None,
            down: Buffer::default(),
            motion: Buffer::default(),
            up: Buffer::default(),
            history: Buffer::default(),
            last: None,
            fence,
        };
        // (all three in memory the CPU reads fast: its own)
        let buffer = |name, size, usage| gpu.buffer(name, size, usage, MemoryLocation::GpuToCpu);
        let (to, from) = (vk::BufferUsageFlags::TRANSFER_DST, vk::BufferUsageFlags::TRANSFER_SRC);
        let mut fill = || -> Result<()> {
            made.down = buffer("anorix down", pixels * 8, to)?;
            made.motion = buffer("anorix motion", pixels * 4, to)?;
            made.up = buffer("anorix up", pixels * 8, from)?;
            made.history = gpu.buffer(
                "Anorix reference and result", displayed * 32,
                vk::BufferUsageFlags::STORAGE_BUFFER, MemoryLocation::GpuOnly,
            )?;
            Ok(())
        };
        match fill() {
            Ok(()) => Ok(made),
            Err(error) => {
                // SAFETY: nothing was asked of it yet.
                unsafe { gpu.device.destroy_fence(made.fence, None) };
                [made.down, made.motion, made.up, made.history].into_iter().for_each(|buffer| gpu.free(buffer));
                Err(error)
            }
        }
    }

    /// Its fence is waited for before anything else is done, so it is never in use here.
    fn retire(self, gpu: &Gpu, held: &mut Held) {
        // SAFETY: nothing waits for it any more.
        unsafe { gpu.device.destroy_fence(self.fence, None) };
        #[cfg(windows)]
        held.shared.extend(self.shared);
        held.buffers.extend([self.down, self.motion, self.up, self.history]);
    }
}

impl Traced {
    fn retire(self, held: &mut Held) {
        held.images.extend(self.images);
        held.buffers.extend([
            self.seen,
            self.later,
            self.shines,
            self.depths,
            self.dents,
            self.paths,
        ]);
        held.buffers.extend(self.sum);
        held.buffers.extend(self.history);
    }
}

const TRACED: [(&str, vk::Format); 7] = [
    ("light", vk::Format::R16G16B16A16_SFLOAT),
    ("diffuse", vk::Format::B10G11R11_UFLOAT_PACK32),
    ("specular", vk::Format::B10G11R11_UFLOAT_PACK32),
    ("normals", vk::Format::R16G16B16A16_SFLOAT),
    ("depth", vk::Format::R32_SFLOAT),
    ("motion", vk::Format::R16G16_SFLOAT),
    ("mirrored motion", vk::Format::R16G16_SFLOAT),
];
/// Where the table of what surfaces give back is bound, with its sampler behind it, and then those of their gloss and of
/// metals.
const SURFACES: u32 = 11;
/// Where shaders/screen.slang's tables are bound: the screen's edge, then its numbers.
const SCREEN: u32 = SURFACES + 6;
const CLEAN: vk::Format = vk::Format::R16G16B16A16_SFLOAT;

/// The renderer's kernels by the name of their shader, with the code built in.
macro_rules! built_in {
    ($($name:literal),* $(,)?) => {
        [$(($name, include_bytes!(concat!(env!("OUT_DIR"), "/", $name, ".spv")) as &[u8])),*]
    };
}
const KERNELS: [(&str, &[u8]); 51] = built_in![
    "sky",
    "sky_sun",
    "hand",
    "visible",
    "primary",
    "grip",
    "fresh",
    "temporal",
    "bounce",
    "keep",
    "learn",
    "shine",
    "later",
    "mirrored",
    "light",
    "glass_resolve",
    "truth",
    "glow",
    "gather",
    "dazzle",
    "glare",
    "blur_tiles",
    "blur",
    "blur_back",
    "moved",
    "stabilize",
    "eye",
    "spread",
    "finish",
    "moving_vertices",
    "moving_triangles",
    "caustics_plan",
    "caustics_list",
    "caustics",
    "caustics_screen",
    "caustics_keep",
    "caustics_resolve",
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

/// The code built in for the kernel NAME, which is one of `KERNELS`.
fn built(name: &str) -> &'static [u8] {
    KERNELS.iter().find(|(known, _)| *known == name).map_or(&[], |(_, code)| code)
}

/// The last frame's, for the next one.
struct Before {
    camera: Camera,
    jitter: [f32; 2],
    when: Instant,
}

pub struct Renderer {
    store: Arc<Store>,
    options: Options,
    set_layout: vk::DescriptorSetLayout,
    layout: vk::PipelineLayout,
    pool: vk::DescriptorPool,
    sky: Kernel,
    sky_sun: Kernel,
    hand: Kernel,
    visible: Kernel,
    primary: Kernel,
    grip: Kernel,
    fresh: Kernel,
    temporal: Kernel,
    bounce: Kernel,
    keep: Kernel,
    learn: Kernel,
    shine: Kernel,
    later: Kernel,
    mirrored: Kernel,
    light: Kernel,
    glass_resolve: Kernel,
    truth: Kernel,
    glow: Kernel,
    gather: Kernel,
    dazzle: Kernel,
    glare: Kernel,
    blur_tiles: Kernel,
    blur: Kernel,
    blur_back: Kernel,
    /// How far each shown pixel moved, for Anorix.
    moved: Kernel,
    stabilize: Kernel,
    meter: Kernel,
    spread: Kernel,
    finish: Kernel,
    cells: Cells,
    caustics: Caustics,
    sight: Sight,
    glows: Glows,
    /// How bright the lamps that follow each flicker were lately.
    flickers: Vec<f32>,
    /// What the card keeps for itself from frame to frame.
    state: Buffer,
    /// How many pictures the slow way has added up, and how the last one was taken.
    summed: (u32, Option<Camera>),
    summed_lamps: Vec<u8>,
    /// What came from outside in the last frame.
    outside: Outside,
    /// Which way is up in the game, as its camera shows ([`Upright`]).
    upright: Upright,
    /// How bright the sky's picture was on average, in the last frame the card is done with.
    sky_seen: f32,
    // A stationary sun can disappear when a game jumps straight to night.
    sky_day: bool,
    sky_night: bool,
    /// Its brightest, as shaders/sky_sun.slang keeps it, where it was looked for in that frame; and the sun it shows.
    sky_brightest: Option<(u32, Option<[f32; 3]>)>,
    /// Where the brightest of the sky's picture was last seen, and how bright it is there.
    sky_aim: Option<([f32; 3], f32)>,
    sun_in_sky: SkySun,
    /// The sky's light from the air.
    skylight: Skylight,
    /// The stars, then the cells they are listed in and the lists, from so far into it on; what the air takes of their
    /// light from straight up; and where they were last known to be, as `stars::among` has it, with how the sky turns
    /// and when that was.
    stars: Buffer,
    star_cells: u64,
    stars_depth: Bands,
    star_sky: Option<StarSky>,
    lunar_map: u64,
    lunar_pole: Option<[f32; 3]>,
    /// What the sun was last told to be in the log: from where, and how high.
    sun_said: (usize, i32),
    /// Frames since the air's table was last told of in the log.
    air_told: u32,
    makers: Makers,
    cleaner: Cleaner,
    eye: eye::Eye,
    /// The last frame it has seen.
    seen: u32,
    /// What light is multiplied by in the traced picture. It stays the same while the eye gets used to more or less light:
    /// Ray Reconstruction would take each change for one of the light, and is slow to follow where that gets brighter.
    held: f32,
    /// What the card counts the brightnesses in.
    meter_counts: Buffer,
    /// And what is seen from near.
    looked: Buffer,
    /// How much of the card's time is left over for work that can wait.
    spare: Spare,
    slots: Vec<Slot>,
    /// Times in the picture are counted from here.
    began: Instant,
    /// The number of the last frame the card finished, which the card writes itself.
    finished: Buffer,
    frame: u32,
    still: Option<Still>,
    /// What the game drew once, and stays.
    lasting: Moving,
    lasting_placed: Vec<Placed>,
    resting: Resting,
    /// Which of the game's draws of clear matter close round a solid.
    closed: Closed,
    /// What the textures of things that are drawn say of them besides their colours.
    maps: matter::Cache,
    /// The last frame was to show something that is not kept here.
    lost: bool,
    /// Which part of the store's lists is the next one for that.
    turn: u32,
    trail: Trail,
    before: Option<Before>,
    /// Generic keyboard zoom and reference FOV for game-driven zoom.
    pub zoom_held: bool,
    pub sky_clock: Option<specter_core::game::SkyClock>,
    base_fov: f32,
    zoom: f32,
    traced: Option<Traced>,
    /// The cleaned one, as large as what is shown, and whether it was never used.
    clean: Option<(Image, bool)>,
    /// What the blur needs, as large as what is shown.
    blurs: Option<Blurs>,
    crossing: Option<Crossing>,
    /// Since it was last told: the seconds light was gathered over, the brightness the eye was used to, and frames.
    gathered: (f32, f32, u32),
    times: Times,
    /// Each part of the last frame the card is done with, in milliseconds.
    last: Vec<(&'static str, f32)>,
    /// The last frame whose times are in there.
    timed: u32,
    /// Last sampled GPU endpoint. A gap is meaningful only on consecutive frames.
    gpu_end: Option<(u32, u64)>,
    picture: Option<Image>,
    /// shaders/screen.slang's tables, for the screen the picture is shown on: its edge and its numbers.
    screen: Vec<Image>,
    /// What left the scene since the last frame, held by the next one until it is done.
    leaving: Held,
    /// Which code each kernel was made from, for kernels that change while the game runs.
    live: reload::Seen,
    /// The numbers of kept things that are to be caught anew, as what was found of them changes how they are made.
    again: Vec<u32>,
}

impl Renderer {
    pub fn new(gpu: Gpu, options: Options) -> Result<Self> {
        Self::new_for_window(gpu, options, [0; 2])
    }

    pub fn new_for_window(gpu: Gpu, options: Options, extent: [u32; 2]) -> Result<Self> {
        let store = Arc::new(Store::new(gpu, options.levels, &learned::known())?);
        let gpu = &store.gpu;
        let device = &gpu.device;
        let warm = options.neural_grid(extent);
        let cleaner = Cleaner::new(gpu, options.model, options.anorix, warm);
        // Two kinds, then the picture, the traced images and the cleaned one
        let mut kinds =
            vec![vk::DescriptorType::ACCELERATION_STRUCTURE_KHR, vk::DescriptorType::SAMPLER];
        kinds.resize(2 + 1 + TRACED.len() + 1, vk::DescriptorType::STORAGE_IMAGE);
        kinds.extend([vk::DescriptorType::SAMPLED_IMAGE; 2]);
        kinds.push(vk::DescriptorType::SAMPLER);
        kinds.extend([vk::DescriptorType::SAMPLED_IMAGE; 3]);
        kinds.extend([vk::DescriptorType::SAMPLED_IMAGE; 2]);
        debug_assert_eq!(kinds.len(), SCREEN as usize + 2);
        // Bindings 19..21 are the neural input, motion and output.
        kinds.extend([vk::DescriptorType::STORAGE_IMAGE; 3]);
        let bindings: Vec<_> = (0..)
            .zip(&kinds)
            .map(|(number, kind)| {
                vk::DescriptorSetLayoutBinding::default()
                    .binding(number)
                    .descriptor_type(*kind)
                    .descriptor_count(1)
                    .stage_flags(vk::ShaderStageFlags::COMPUTE)
            })
            .collect();
        // SAFETY: everything made here is made from the live device and kept until the renderer is dropped.
        unsafe {
            let set_layout = device.create_descriptor_set_layout(
                &vk::DescriptorSetLayoutCreateInfo::default().bindings(&bindings),
                None,
            )?;
            let constants = vk::PushConstantRange::default()
                .stage_flags(vk::ShaderStageFlags::COMPUTE)
                .size(size_of::<u64>() as u32);
            let layout = device.create_pipeline_layout(
                &vk::PipelineLayoutCreateInfo::default()
                    .set_layouts(&[set_layout, store.texture_layout])
                    .push_constant_ranges(&[constants]),
                None,
            )?;
            let size = |ty: &_| vk::DescriptorPoolSize { ty: *ty, descriptor_count: SLOTS as u32 };
            let sizes: Vec<_> = kinds.iter().map(size).collect();
            const { assert!(2 + 1 + TRACED.len() + 1 == SURFACES as usize) };
            let pool = device.create_descriptor_pool(
                &vk::DescriptorPoolCreateInfo::default().max_sets(SLOTS as u32).pool_sizes(&sizes),
                None,
            )?;
            let sets = device.allocate_descriptor_sets(
                &vk::DescriptorSetAllocateInfo::default()
                    .descriptor_pool(pool)
                    .set_layouts(&[set_layout; SLOTS]),
            )?;
            Kernel::compile_together(device, layout, &KERNELS.map(|(_, code)| code));
            let sky = Kernel::new(device, layout, built("sky"))?;
            let sky_sun = Kernel::new(device, layout, built("sky_sun"))?;
            let hand = Kernel::new(device, layout, built("hand"))?;
            let visible = Kernel::new(device, layout, built("visible"))?;
            let primary = Kernel::new(device, layout, built("primary"))?;
            let grip = Kernel::new(device, layout, built("grip"))?;
            let fresh = Kernel::new(device, layout, built("fresh"))?;
            let temporal = Kernel::new(device, layout, built("temporal"))?;
            let bounce = Kernel::new(device, layout, built("bounce"))?;
            let keep = Kernel::new(device, layout, built("keep"))?;
            let learn = Kernel::new(device, layout, built("learn"))?;
            let shine = Kernel::new(device, layout, built("shine"))?;
            let later = Kernel::new(device, layout, built("later"))?;
            let mirrored = Kernel::new(device, layout, built("mirrored"))?;
            let light = Kernel::new(device, layout, built("light"))?;
            let glass_resolve = Kernel::new(device, layout, built("glass_resolve"))?;
            let truth = Kernel::new(device, layout, built("truth"))?;
            let glow = Kernel::new(device, layout, built("glow"))?;
            let gather = Kernel::new(device, layout, built("gather"))?;
            let dazzle = Kernel::new(device, layout, built("dazzle"))?;
            let glare = Kernel::new(device, layout, built("glare"))?;
            let blur_tiles = Kernel::new(device, layout, built("blur_tiles"))?;
            let blur = Kernel::new(device, layout, built("blur"))?;
            let blur_back = Kernel::new(device, layout, built("blur_back"))?;
            let moved = Kernel::new(device, layout, built("moved"))?;
            let stabilize = Kernel::new(device, layout, built("stabilize"))?;
            let meter = Kernel::new(device, layout, built("eye"))?;
            let spread = Kernel::new(device, layout, built("spread"))?;
            let finish = Kernel::new(device, layout, built("finish"))?;
            let caustics = Caustics::new(
                gpu,
                [
                    Kernel::new(device, layout, built("caustics_plan"))?,
                    Kernel::new(device, layout, built("caustics_list"))?,
                    Kernel::new(device, layout, built("caustics"))?,
                    Kernel::new(device, layout, built("caustics_screen"))?,
                    Kernel::new(device, layout, built("caustics_keep"))?,
                    Kernel::new(device, layout, built("caustics_resolve"))?,
                ],
            )?;
            let mut sights = Vec::new();
            for name in sight::SHADERS {
                sights.push(Kernel::new(device, layout, built(name))?);
            }
            let sight = Sight::new(
                gpu,
                sights.try_into().map_err(|_| Error("the optics' kernels".into()))?,
            )?;
            let makers = Makers {
                layout,
                vertices: Kernel::new(device, layout, built("moving_vertices"))?.pipeline,
                triangles: Kernel::new(device, layout, built("moving_triangles"))?.pipeline,
            };
            // (the screen the sRGB standard has in mind, until the one shown on is known)
            let viewing = Viewing::of(options.screen, options.room);
            let screen = screen::images(gpu, &Tables::new(&Display::assumed(), viewing))?;
            let mut slots = Vec::new();
            for set in sets {
                let image = |image: &Image| {
                    [vk::DescriptorImageInfo::default()
                        .image_view(image.view)
                        .image_layout(vk::ImageLayout::SHADER_READ_ONLY_OPTIMAL)]
                };
                let sampler = |one| [vk::DescriptorImageInfo::default().sampler(one)];
                let infos = [
                    (1, sampler(store.sampler)),
                    (SURFACES, image(&store.surfaces[0])),
                    (SURFACES + 1, image(&store.surfaces[1])),
                    (SURFACES + 2, sampler(store.within)),
                    (SURFACES + 3, image(&store.gloss)),
                    (SURFACES + 4, image(&store.metals[0])),
                    (SURFACES + 5, image(&store.metals[1])),
                ];
                let writes = infos.each_ref().map(|(binding, info)| {
                    vk::WriteDescriptorSet::default()
                        .dst_set(set)
                        .dst_binding(*binding)
                        .descriptor_type(kinds[*binding as usize])
                        .image_info(info)
                });
                device.update_descriptor_sets(&writes, &[]);
                slots.push(Slot::new(gpu, set)?);
            }
            let usage = vk::BufferUsageFlags::TRANSFER_DST;
            let mut finished = gpu.buffer("finished", 4, usage, MemoryLocation::GpuToCpu)?;
            finished.bytes().ok_or_else(|| Error("memory the CPU cannot reach".into()))?.fill(0);
            let usage = vk::BufferUsageFlags::STORAGE_BUFFER | vk::BufferUsageFlags::TRANSFER_DST;
            let both = usage | vk::BufferUsageFlags::TRANSFER_SRC;
            let state = gpu.buffer("state", STATE, both, MemoryLocation::GpuOnly)?;
            let size = METER + 2 * SPOTTED;
            let meter_counts = gpu.buffer("meter", size, both, MemoryLocation::GpuOnly)?;
            let looked = gpu.buffer("looked", LOOKED, both, MemoryLocation::GpuOnly)?;
            let (stars, star_cells, lunar_map) = star_table(gpu)?;
            gpu.once(|work| {
                device.cmd_fill_buffer(work.commands, state.raw, 0, vk::WHOLE_SIZE, 0);
                Ok(())
            })?;
            Ok(Renderer {
                set_layout,
                layout,
                pool,
                sky,
                sky_sun,
                hand,
                visible,
                primary,
                grip,
                fresh,
                temporal,
                bounce,
                keep,
                learn,
                shine,
                later,
                mirrored,
                light,
                glass_resolve,
                truth,
                glow,
                gather,
                dazzle,
                glare,
                blur_tiles,
                blur,
                blur_back,
                moved,
                stabilize,
                meter,
                spread,
                finish,
                cells: Cells::new(gpu)?,
                caustics,
                sight,
                glows: Glows::new(gpu)?,
                flickers: Vec::new(),
                state,
                summed: (0, None),
                summed_lamps: Vec::new(),
                outside: Outside::default(),
                upright: Upright::default(),
                sky_seen: 0.0,
                sky_day: false,
                sky_night: false,
                sky_brightest: None,
                sky_aim: None,
                sun_in_sky: SkySun::default(),
                skylight: Skylight::default(),
                stars,
                star_cells,
                stars_depth: stars::zenith_depth(),
                star_sky: None,
                lunar_map,
                lunar_pole: None,
                sun_said: (usize::MAX, 0),
                air_told: 0,
                makers,
                cleaner,
                eye: {
                    let mut eye = eye::Eye::default();
                    eye.speeds = options.eye;
                    eye
                },
                seen: 0,
                held: eye::EVERYDAY,
                meter_counts,
                looked,
                spare: Spare::default(),
                options,
                slots,
                began: Instant::now(),
                finished,
                frame: 0,
                still: None,
                lasting: Moving::default(),
                lasting_placed: Vec::new(),
                resting: Resting::default(),
                closed: Closed::default(),
                maps: matter::Cache::default(),
                lost: false,
                turn: 0,
                trail: Trail::default(),
                before: None,
                zoom_held: false,
                sky_clock: None,
                base_fov: 0.0,
                zoom: 1.0,
                traced: None,
                clean: None,
                blurs: None,
                crossing: None,
                gathered: (0.0, 0.0, 0),
                times: Times::default(),
                last: Vec::new(),
                timed: 0,
                gpu_end: None,
                picture: None,
                screen,
                leaving: Held::default(),
                live: reload::Seen::built(KERNELS.map(|(name, _)| name)),
                again: Vec::new(),
                store,
            })
        }
    }

    /// Shows the picture on this screen from the next frame on (shaders/screen.slang): what colours it shows, and what
    /// light its codes give. Waits while the tables go to the card.
    pub fn show_on(&mut self, tables: &Tables) -> Result<()> {
        let new = screen::images(&self.store.gpu, tables)?;
        let old = std::mem::replace(&mut self.screen, new);
        self.leaving.images.extend(old);
        Ok(())
    }

    /// What loads scenes, for a thread of its own.
    pub fn store(&self) -> Arc<Store> {
        self.store.clone()
    }

    /// Shows a scene in place of the one before, from the next frame on.
    pub fn show(&mut self, still: Option<Still>) {
        if let Some(old) = std::mem::replace(&mut self.still, still) {
            old.retire(&mut self.leaving);
        }
        self.maps.forget_still();
        self.before = None;
        self.cells.forget();
        self.caustics.forget();
        self.sun_in_sky.forget();
        self.base_fov = 0.0;
        self.sky_day = false;
        self.sky_night = false;
        self.sky_aim = None;
        self.sky_brightest = None;
        self.sky_seen = 0.0;
        self.star_sky = None;
        self.lunar_pole = None;
        self.summed = (0, None);
        // What stays does so in its own place only
        self.lasting.retire(&mut self.leaving);
        self.lasting_placed.clear();
        self.resting.retire(&mut self.leaving);
        self.closed.forget();
    }

    /// Whether something was to be shown that is not kept here: then nothing that is said to be kept can be relied on.
    pub fn lost(&mut self) -> bool {
        std::mem::take(&mut self.lost)
    }

    /// During a load there may be no new frames to retire the previous scene.
    /// Drain its deferred frees before allocating a second map's textures.
    pub fn unload_scene(&mut self) -> Result<()> {
        self.show(None);
        if self.frame != 0 {
            self.wait(self.frame)?;
        }
        self.store.free(&mut self.leaving);
        for slot in &mut self.slots {
            self.store.free(&mut slot.held);
        }
        Ok(())
    }

    pub fn has_scene(&self) -> bool {
        self.still.is_some()
    }

    /// Waits until Ray Reconstruction is ready, or found not to be there: for tests.
    pub fn settle(&mut self) -> bool {
        self.cleaner.settle()
    }

    /// Adds up the times of the frames that are finished.
    fn read_times(&mut self) {
        while self.timed != self.frame {
            let next = self.timed.wrapping_add(1).max(1);
            if !self.done(next) {
                return;
            }
            self.timed = next;
            let slot = &self.slots[next as usize % SLOTS];
            if slot.frame == next
                && let Some((start, end)) = slot.clock.read(&self.store.gpu, &mut self.last)
            {
                let times = &self.last;
                let ms = times.iter().map(|(_, v)| v).sum::<f32>();
                self.spare.rendered(ms);
                let previous = self.gpu_end.replace((next, end));
                let thinking = times.iter().find(|(name, _)| *name == "thinking");
                self.spare.did(slot.thought, thinking.map_or(0.0, |(_, time)| *time));
                if ms > slot.clock.hitch_ms {
                    if let Some((prior, last)) = previous
                        && prior.wrapping_add(1) == next
                    {
                        let gap = start.saturating_sub(last) as f32 * self.store.gpu.tick * 1e-6;
                        specter_core::say!("GPU frame {next} preceding gap {gap:.3} ms");
                    }
                    specter_core::say!("slow GPU frame {next} {ms:.2} ms: {times:.2?}");
                }
                self.times.add(times);
            }
            let slot = &mut self.slots[next as usize % SLOTS];
            if slot.frame == next
                && std::mem::take(&mut slot.looking)
                && let Some(bytes) = slot.looked.bytes()
            {
                self.maps.looked(next, bytemuck::cast_slice(&*bytes));
            }
        }
    }

    /// Shows the eye the pictures that are finished.
    fn look(&mut self) {
        while self.seen != self.frame {
            let next = self.seen.wrapping_add(1).max(1);
            if !self.done(next) {
                break;
            }
            self.seen = next;
            let slot = &mut self.slots[next as usize % SLOTS];
            if slot.frame != next {
                continue;
            }
            let Some((seconds, cut)) = slot.look.take() else { continue };
            let Some(counts) = slot.metered.bytes() else { continue };
            if slot.sampled_pixels != 0 {
                let profile = &counts[PROFILE_AT as usize..METERED_SIZE as usize];
                let items = |n: usize| bytemuck::pod_read_unaligned::<u32>(&profile[n * 4..n * 4 + 4]);
                specter_core::say!(
                    "transport {next}: pixels {}, learn {}, later {}, shine {}, mirrored {}, seeds {}, landings {}, explored {}, receivers {}, cumulative misses {}",
                    slot.sampled_pixels, items(3), items(7), items(11), items(15), items(24), items(23), items(25), items(26), items(27)
                );
            }
            let mut read = [0u32; eye::METERED];
            let (meter, sky) = counts.split_at(METER as usize);
            bytemuck::cast_slice_mut(&mut read).copy_from_slice(meter);
            self.sky_seen = bytemuck::pod_read_unaligned(&sky[..4]);
            let brightest: u32 = bytemuck::pod_read_unaligned(&sky[4..8]);
            self.sight.middle = bytemuck::pod_read_unaligned(&sky[8..12]);
            let middle: [i32; 4] = bytemuck::pod_read_unaligned(&sky[12..28]);
            // (0 where it was not looked for)
            if brightest != 0 {
                let way = (middle[3] > 0).then(|| {
                    let sum = [0, 1, 2].map(|i| middle[i] as f32 / MIDDLE_ONE);
                    let length = sum.iter().map(|x| x * x).sum::<f32>().sqrt();
                    sum.map(|x| x / length.max(1e-9))
                });
                self.sky_brightest = Some((brightest, way));
                self.sky_aim = crate::sky_sun::unfold(brightest);
            }
            if cut {
                self.eye.open();
            }
            self.eye.see(&read, seconds);
        }
    }

    /// Each part of the last frame the card is done with, in milliseconds; asking takes nothing from `card_times`.
    pub fn last_times(&self) -> &[(&'static str, f32)] {
        &self.last
    }

    /// How wide the eye's pupil is open now, in meters.
    pub fn pupil(&self) -> f32 {
        self.eye.pupil()
    }

    pub fn options(&self) -> &Options {
        &self.options
    }

    /// Takes what was chosen anew, from the next frame on. The strength of lights (`levels`) is taken with the next
    /// scene only.
    pub fn retune(&mut self, options: Options) {
        if (options.lens, options.fov) != (self.options.lens, self.options.fov) {
            self.before = None;
            self.summed = (0, None);
        }
        if options.cubemap_fill != self.options.cubemap_fill && options.screen_reflections {
            self.before = None;
            specter_core::say!("screen reflection cubemap fill {}", options.cubemap_fill);
        }
        let sun_changed = options.screen_paths && options.light == Light::Live
            && options.world_sun_shadows != self.options.world_sun_shadows;
        if sun_changed {
            specter_core::say!("world-space sun shadows {}", options.world_sun_shadows);
        }
        let visibility_changed = sun_changed || options.screen_paths != self.options.screen_paths
            || options.screen_reflections != self.options.screen_reflections
            || options.fast_paths() != self.options.fast_paths();
        if visibility_changed || options.path_tracing != self.options.path_tracing {
            self.caustics.forget();
            // Neither the denoiser nor the lighting cache may carry the old transport mode across a switch.
            self.before = None;
            self.cells.forget();
            self.summed = (0, None);
            specter_core::say!("path tracing {}", if options.path_tracing { "on" } else { "off" });
        }
        if (options.light != self.options.light
            || (options.screen_paths || options.screen_reflections)
                != (self.options.screen_paths || self.options.screen_reflections))
            && let Some(old) = self.traced.take()
        {
            // (the slow way adds up in images of its own)
            old.retire(&mut self.leaving);
        }
        self.cleaner.choose(&self.store.gpu, options.model, options.anorix);
        self.eye.speeds = options.eye;
        self.options = options;
    }

    /// The kept things to be let go and caught anew, as the game draws them next (each said once).
    pub fn again(&mut self) -> Vec<u32> {
        std::mem::take(&mut self.again)
    }

    /// The card has done nothing in so many microseconds since it began, as whoever hands it its work counts that: said
    /// once for each frame shown. Work that can wait then gets only the room frames leave (spare.rs); without it, a
    /// small share of each frame.
    pub fn idle(&mut self, microseconds: u64) {
        self.spare.frame(microseconds, self.began.elapsed().as_secs_f64());
    }

    /// The card's mean time for each part of a frame, in milliseconds, since this was asked last, and for how many frames.
    pub fn card_times(&mut self) -> (u32, Vec<(&'static str, f32)>) {
        self.read_times();
        self.times.take()
    }

    fn done(&mut self, frame: u32) -> bool {
        // SAFETY: the card writes the whole number at once; it is read anew each time.
        let finished = self
            .finished
            .bytes()
            .map_or(0, |bytes| unsafe { bytes.as_ptr().cast::<u32>().read_volatile() });
        finished.wrapping_sub(frame) as i32 >= 0
    }

    /// Waits until the card is done with everything recorded so far.
    pub fn finish(&mut self) -> Result<()> {
        if self.frame == 0 { Ok(()) } else { self.wait(self.frame) }
    }

    /// Waits until the card is done with a frame.
    fn wait(&mut self, frame: u32) -> Result<()> {
        let start = Instant::now();
        while !self.done(frame) {
            if start.elapsed() > Duration::from_secs(5) {
                let newest = self.frame;
                let mut ago = (0..SLOTS as u32).rev().map(|ago| newest.wrapping_sub(ago));
                let oldest = ago.find(|&frame| frame != 0 && !self.done(frame));
                let part = oldest.and_then(|frame| self.slots[frame as usize % SLOTS].clock.at());
                let part =
                    part.map_or(String::new(), |part| format!(", it stands still at {part}"));
                return Err(Error(format!("the card does not finish{part}")));
            }
            std::thread::sleep(Duration::from_micros(50));
        }
        Ok(())
    }

    /// Makes the images for a picture of these sizes, where those there are for others.
    fn make_images(
        &mut self,
        traced: [u32; 2],
        shown: [u32; 2],
        cleaned: bool,
        crossing: bool,
    ) -> Result<()> {
        let gpu = &self.store.gpu;
        let of = |[width, height]: [u32; 2]| vk::Extent2D { width, height };
        let both = vk::ImageUsageFlags::STORAGE
            | vk::ImageUsageFlags::SAMPLED
            | vk::ImageUsageFlags::TRANSFER_SRC;
        if self.picture.as_ref().is_none_or(|picture| picture.extent != of(shown)) {
            self.leaving.images.extend(self.picture.take());
            let usage = vk::ImageUsageFlags::STORAGE | vk::ImageUsageFlags::TRANSFER_SRC;
            let format = vk::Format::R8G8B8A8_UNORM;
            self.picture = Some(gpu.image("picture", of(shown), format, 1, usage)?);
        }
        // The light image doubles as the network's input and output after RR.
        // Its backing allocation may be larger than the render subrect.
        let network = self.options.neural_grid(shown);
        // Reserve the guard band before the async helper comes online.
        let reserve_net = cleaned && self.options.anorix.when == specter_vendor::anorix::When::On;
        let light_size = if network != shown && (crossing || reserve_net) {
            [network[0].max(traced[0]), network[1].max(traced[1])]
        } else { traced };
        if self.traced.as_ref().is_none_or(|old| old.images[1].extent != of(traced)
            || old.images[0].extent != of(light_size)) {
            if let Some(old) = self.traced.take() {
                old.retire(&mut self.leaving);
            }
            self.summed.0 = 0;
            let pixels = u64::from(traced[0]) * u64::from(traced[1]);
            let storage = vk::BufferUsageFlags::STORAGE_BUFFER;
            let buffer =
                |name, size| gpu.buffer(name, pixels * size, storage, MemoryLocation::GpuOnly);
            let [seen, later] = [buffer("seen", SEEN)?, buffer("later", LATER)?];
            let screen = self.options.light == Light::Live
                && (self.options.screen_paths || self.options.screen_reflections);
            // Six words per layer plus exact barycentrics for the first camera hit.
            let stride = DEPTHS + if screen { (3 * 6 + 2) * 4 } else { 0 };
            let [shines, depths] = [buffer("shines", SEEN)?, buffer("depths", stride)?];
            specter_core::say!(
                "screen-space paths {}, reflections {}, trace {}x{}, output {}x{}, fast {}, neural grid {}x{}, world-space sun shadows {}",
                screen && self.options.screen_paths, screen && self.options.screen_reflections,
                traced[0], traced[1], shown[0], shown[1], self.options.fast_paths(), network[0], network[1],
                !screen || !self.options.screen_paths || self.options.world_sun_shadows
            );
            let dents = buffer("dents", DENTS)?;
            let paths = buffer("paths", PATHS)?;
            let slow = self.options.light == Light::Truth;
            let sum = slow.then(|| buffer("sum", SUM)).transpose()?;
            let mut images = Vec::new();
            for (name, format) in TRACED {
                let usage = if name == "light" { both | vk::ImageUsageFlags::TRANSFER_DST } else { both };
                match gpu.image(name, of(if name == "light" { light_size } else { traced }), format, 1, usage) {
                    Ok(image) => images.push(image),
                    Err(error) => {
                        images.drain(..).for_each(|image| gpu.free_image(image));
                        return Err(error);
                    }
                }
            }
            if let Ok(images) = images.try_into() {
                let fresh = true;
                self.traced =
                    Some(Traced { images, fresh, seen, later, shines, depths, dents, sum, history: None, paths });
            }
        }
        if self.blurs.as_ref().is_none_or(|blurs| blurs.size != shown) {
            if let Some(old) = self.blurs.take() {
                self.leaving.buffers.extend([old.blurred, old.tiles]);
            }
            let storage = vk::BufferUsageFlags::STORAGE_BUFFER;
            let pixels = u64::from(shown[0]) * u64::from(shown[1]);
            let tiles = shown.map(|size| u64::from(size.div_ceil(BLUR_TILE)));
            // (what is told of how pixels moved is taken from it)
            let both = storage | vk::BufferUsageFlags::TRANSFER_SRC;
            let blurred =
                gpu.buffer("blurred", pixels * BLURRED, both, MemoryLocation::GpuOnly)?;
            let tiles = gpu.buffer(
                "blur tiles",
                tiles[0] * tiles[1] * PATHS,
                storage,
                MemoryLocation::GpuOnly,
            );
            let tiles = match tiles {
                Ok(tiles) => tiles,
                Err(error) => {
                    gpu.free(blurred);
                    return Err(error);
                }
            };
            self.blurs = Some(Blurs { size: shown, blurred, tiles });
        }
        // (without a cleaner there is still something to name in its place, as small as can be)
        let size = of(if cleaned { shown } else { [1, 1] });
        if self.clean.as_ref().is_none_or(|(clean, _)| clean.extent != size) {
            self.leaving.images.extend(self.clean.take().map(|(clean, _)| clean));
            let usage = both | vk::ImageUsageFlags::TRANSFER_DST;
            self.clean = Some((gpu.image("clean", size, CLEAN, 1, usage)?, true));
        }
        let wanted = crossing.then_some((shown, network));
        if self.crossing.as_ref().map(|c| (c.size, c.network)) != wanted {
            if let Some(old) = self.crossing.take() {
                old.retire(gpu, &mut self.leaving);
            }
            self.crossing = wanted.map(|(size, network)| Crossing::new(gpu, size, network)).transpose()?;
        }
        Ok(())
    }

    /// Whether nothing of the frame before is to be seen in one from this camera.
    fn cut(&self, camera: &Camera) -> bool {
        const FURTHEST: f32 = 300.0;
        self.before.as_ref().is_none_or(|Before { camera: before, .. }| {
            let sum =
                |a: [f32; 3], b: [f32; 3]| -> f32 { a.iter().zip(b).map(|(a, b)| a * b).sum() };
            let apart = std::array::from_fn(|i| camera.position[i] - before.position[i]);
            sum(apart, apart) > FURTHEST * FURTHEST || sum(camera.forward, before.forward) < 0.3
        })
    }

    /// Makes the kernels whose code changed in the live folder anew; one that cannot be made stays as it was.
    fn reload(&mut self) {
        for (name, code) in self.live.changed() {
            let code = code.as_deref().unwrap_or(built(name));
            let device = &self.store.gpu.device;
            let made = reload::spirv(code).and_then(|()| {
                Kernel::new(device, self.layout, code).map_err(|error| error.to_string())
            });
            match (made, self.pipeline(name)) {
                (Ok(kernel), Some(pipeline)) => {
                    let old = std::mem::replace(pipeline, kernel.pipeline);
                    self.leaving.pipelines.push(old);
                    specter_core::say!("kernel {name} made anew");
                }
                (Ok(_), None) => unreachable!("a kernel not in KERNELS"),
                (Err(error), _) => specter_core::say!("kernel {name} stays as it was: {error}"),
            }
        }
    }

    /// The kernel made from the shader NAME.
    fn pipeline(&mut self, name: &str) -> Option<&mut vk::Pipeline> {
        Some(match name {
            "sky" => &mut self.sky.pipeline,
            "sky_sun" => &mut self.sky_sun.pipeline,
            "hand" => &mut self.hand.pipeline,
            "visible" => &mut self.visible.pipeline,
            "primary" => &mut self.primary.pipeline,
            "grip" => &mut self.grip.pipeline,
            "fresh" => &mut self.fresh.pipeline,
            "temporal" => &mut self.temporal.pipeline,
            "bounce" => &mut self.bounce.pipeline,
            "keep" => &mut self.keep.pipeline,
            "learn" => &mut self.learn.pipeline,
            "shine" => &mut self.shine.pipeline,
            "later" => &mut self.later.pipeline,
            "mirrored" => &mut self.mirrored.pipeline,
            "light" => &mut self.light.pipeline,
            "glass_resolve" => &mut self.glass_resolve.pipeline,
            "truth" => &mut self.truth.pipeline,
            "glow" => &mut self.glow.pipeline,
            "gather" => &mut self.gather.pipeline,
            "dazzle" => &mut self.dazzle.pipeline,
            "glare" => &mut self.glare.pipeline,
            "blur_tiles" => &mut self.blur_tiles.pipeline,
            "blur" => &mut self.blur.pipeline,
            "blur_back" => &mut self.blur_back.pipeline,
            "moved" => &mut self.moved.pipeline,
            "stabilize" => &mut self.stabilize.pipeline,
            "eye" => &mut self.meter.pipeline,
            "spread" => &mut self.spread.pipeline,
            "finish" => &mut self.finish.pipeline,
            "moving_vertices" => &mut self.makers.vertices,
            "moving_triangles" => &mut self.makers.triangles,
            _ => match self.sight.pipeline(name) {
                Some(pipeline) => pipeline,
                None => return self.caustics.pipeline(name),
            },
        })
    }

    /// Whether the next pictures are sent to the card in two halves, with Anorix's work on the CPU in between. That
    /// needs [`Game::sent`]; without it Ray Reconstruction cleans alone.
    pub fn halves(&self) -> bool {
        self.cleaner.anorix()
    }

    /// Records one picture of the scene and everything the game drew, and its copy to `target` if there is one, and
    /// to what `keep` gives. What comes back has to be handed to the card, and in the order it was recorded.
    pub fn record(
        &mut self,
        shot: &Shot,
        game: Game,
        target: Option<Target>,
        keep: Option<Keeper>,
    ) -> Result<vk::CommandBuffer> {
        let number = self.frame.wrapping_add(1).max(1);
        let at = number as usize % SLOTS;
        let hitch = self.slots[at].clock.hitch_ms;
        let entered = hitch.is_finite().then(Instant::now);
        let mut gpu_wait = 0.0;
        let mut neural_wait = 0.0;
        let mut geometry_ms = 0.0;
        if self.slots[at].frame != 0 {
            self.wait(self.slots[at].frame)?;
        }
        self.read_times();
        self.look();
        self.reload();
        self.cleaner.tidy(number);
        // Without a scene of its own, everything there is was drawn by the game
        let (units_per_meter, far_scale, still_number) = self
            .still
            .as_ref()
            .map_or((1.0, 1.0, 0), |still| (still.units_per_meter, still.far_scale, still.number));
        let shown = [shot.width.max(1), shot.height.max(1)];
        self.cleaner.prepare(self.options.neural_grid(shown));
        let ready = shot.view == View::Color && self.cleaner.ready();
        let ngx = ready && self.cleaner.ngx();
        // Anorix enhances a complete picture. Give it denoised native light, including
        // during helper warm-up, unless NGX already produces the display-size image.
        let temporal = !ngx
            && shot.view == View::Color
            && self.options.light == Light::Live
            && (ready || (target.is_some()
                && self.options.anorix.when != specter_vendor::anorix::When::Off));
        let cleaned = ready || temporal;
        // The helper and the split submission must both be ready. Only start
        // after a complete frame at this size. Cuts also clear the helper history.
        let has_picture = self.before.is_some()
            && self.picture.as_ref().is_some_and(|p| [p.extent.width, p.extent.height] == shown);
        let anorix_now = cleaned && game.sent && self.cleaner.anorix() && has_picture;
        // (Anorix gives back the size it is given: where Ray Reconstruction does not make the shown picture first, every
        // pixel of it is traced)
        let traced = if ngx { self.options.traced(shown) } else { shown };
        self.make_images(traced, shown, cleaned, anorix_now)?;
        if self.summed.1 != Some(shot.camera) {
            self.summed = (0, Some(shot.camera));
        }
        self.summed.0 += 1;
        let tangent = shot.camera.tangent[0].abs().max(0.001);
        if self.base_fov == 0.0 || (!self.zoom_held && tangent > self.base_fov) {
            self.base_fov = tangent;
        }
        // Wide projections normalise the camera axes, so preserve the
        // engine's optical magnification separately. Don't multiply it by B.
        let game_zoom = (tangent / self.base_fov).clamp(0.03, 1.0);
        let zoom = if self.zoom_held { game_zoom.min(0.35) } else { game_zoom };
        let zoom_cut = (zoom - self.zoom).abs() > 0.03;
        self.zoom = zoom;
        let cut = self.cut(&shot.camera) || zoom_cut;
        if cut {
            specter_core::say!("projection {} horizontal FOV {} (0 uses game camera)", self.options.lens, self.options.fov);
        }
        let exposure = match shot.view {
            View::Color => self.options.exposure.unwrap_or_else(|| self.eye.exposure()),
            _ => 1.0,
        };
        // How it looks: to an eye used to the white of the light it sees, as bright as `exposure` says
        let seeing = match shot.view {
            View::Color => {
                let white = eye::white(exposure);
                let colour = self.eye.white().map(|part| part * white);
                let look = appearance::look_with_night_colour(
                    colour,
                    eye::adapting(exposure),
                    self.options.screen,
                    self.options.room,
                    self.options.night_colour,
                );
                look.into()
            }
            _ => Seeing::zeroed(),
        };
        let (flame, burns) = self.store.levels.flame();
        // (what the light there is asks for, not yet the eye: so if this changes, it does with the light itself)
        let held = eye::scale(self.held, self.options.exposure.unwrap_or_else(|| self.eye.used()));
        let rescaled = held != std::mem::replace(&mut self.held, held);
        let store = self.store.clone();
        let gpu = &store.gpu;
        let device = &gpu.device;
        let slot = &mut self.slots[at];
        store.free(&mut slot.held);
        std::mem::swap(&mut slot.held, &mut self.leaving);
        let commands = slot.commands;
        let (Some(picture), Some(images), Some((clean, clean_fresh))) =
            (&self.picture, &mut self.traced, &mut self.clean)
        else {
            return Err(Error("no picture".into()));
        };
        let reset_history = temporal != images.history.is_some();
        if temporal && images.history.is_none() {
            let pixels = u64::from(shown[0]) * u64::from(shown[1]);
            images.history = Some(gpu.buffer(
                "temporal history", 2 * pixels * SUM, vk::BufferUsageFlags::STORAGE_BUFFER,
                MemoryLocation::GpuOnly,
            )?);
            specter_core::say!("Native temporal denoising at {shown:?} with motion and depth");
        } else if !temporal {
            slot.held.buffers.extend(images.history.take());
        }
        let mut other = !has_picture || cut || rescaled || images.fresh || reset_history;
        let now = Instant::now();
        let time = now.duration_since(self.began).as_secs_f32();
        let moved = cleaned || self.options.jitter;
        let jitter = if moved { jitter(number, if ngx { self.options.trace_scale() } else { 1.0 }) } else { [0.0; 2] };
        // SAFETY: the slot's last frame is finished, so nothing of it is in use but its vertices, by the frame after it,
        // which only goes before this one on the card; everything else recorded here lives until this frame is
        // finished too.
        unsafe {
            device.reset_command_pool(slot.pool, vk::CommandPoolResetFlags::empty())?;
            let begin = vk::CommandBufferBeginInfo::default()
                .flags(vk::CommandBufferUsageFlags::ONE_TIME_SUBMIT);
            device.begin_command_buffer(commands, &begin)?;
            slot.clock.start(gpu, commands, number, target.is_some());
            let mut work = Work { gpu, commands, held: &mut slot.held };
            let around = Around {
                camera: shot.camera, far_scale, units_per_meter, exposure,
                coatings: self.still.as_ref().map_or(&[][..], |still| &still.coatings),
            };
            let (trail, maps) = (&mut self.trail, &mut self.maps);
            let looking = shot.view == View::Color && number.is_multiple_of(LOOK_EVERY);
            maps.begin(number, time, looking);
            let part = (&*store, at as u32, &mut *maps);
            // (what the card was asked in this slot's last frame, which it has finished)
            self.closed.read(at)?;
            let geometry_begin = entered.map(|_| Instant::now());
            let drawn = (game.drawn, &mut self.closed);
            let mut moving =
                slot.moving.make(&mut work, &self.makers, part, drawn, &around, trail)?;
            if let Some(drawn) = game.lasting {
                self.lasting.retire(work.held);
                self.lasting_placed.clear();
                let part = (&*store, SLOTS as u32 + self.turn, &mut *maps);
                self.turn = (self.turn + 1) % TURNS;
                let trail = &mut Trail::default();
                let drawn = (drawn, &mut self.closed);
                self.lasting_placed =
                    self.lasting.make(&mut work, &self.makers, part, drawn, &around, trail)?;
            }
            self.resting.let_go(game.gone, work.held);
            let asking = (&mut *maps, &mut self.closed, at);
            self.resting.make(
                &mut work,
                &self.makers,
                &store,
                asking,
                game.keep,
                units_per_meter,
            )?;
            self.again.extend(self.resting.again(&self.closed));
            let mut resting = Vec::new();
            let both = (&*store, &mut *maps);
            let all =
                self.resting.show(number, game.kept, &around, &mut moving, &mut resting, both);
            if let Some(start) = geometry_begin {
                geometry_ms = start.elapsed().as_secs_f32() * 1e3;
            }
            slot.clock.part(gpu, commands, "moving");
            let budget = if self.spare.told() {
                // The external neural queue can be busy while DXVK reports an
                // idle graphics queue. Keep recognition and first-use material
                // work, but pace optional refinements across frames.
                let spare = if self.options.light == Light::Live && self.options.screen_paths {
                    self.spare.limited(0.10)
                } else if self.options.light == Light::Live && self.spare.busy() {
                    // Start above Spare::did's 64 Mi multiply threshold even
                    // at the conservative initial rate. Smaller slices never
                    // learn the throughput and starve uncached DAT textures.
                    self.spare.limited(0.25)
                } else {
                    self.spare.multiplications()
                };
                (THINKING + spare, spare, true)
            } else {
                (THOUGHTS, THOUGHTS, false)
            };
            let paced = self.options.screen_paths && self.options.light == Light::Live;
            slot.thought = maps.make(&mut work, &store, at as u32, self.still.as_mut(), budget, paced)?;
            self.lost |= !all;
            slot.clock.part(gpu, commands, "thinking");
            moving.extend_from_slice(&self.lasting_placed);
            let sky = game.sky.map(|sky| store.name_sky(at as u32, sky)).transpose()?;
            let placed = self.still.as_ref().map_or(&[][..], |still| &still.placed);
            // The acceleration structure is the authority for which layers
            // can be hit, including meshes retained across game frames.
            let layers = placed.iter().chain(&moving).fold(0u8, |bits, item| bits | item.visibility());
            let (top, instances) = slot.top.build(&mut work, (placed, still_number), &moving)?;
            slot.clock.part(gpu, commands, "top");
            let lights = self.still.as_ref().map(|still| &still.lights);
            let flicker = |style: u32| game.flickers.get(style as usize).copied().unwrap_or(1.0);
            self.flickers.resize(game.flickers.len().max(self.flickers.len()), 1.0);
            for (style, lately) in (0..).zip(&mut self.flickers) {
                *lately += (flicker(style) - *lately) * LATELY;
            }
            let lately = |style: u32| self.flickers.get(style as usize).copied().unwrap_or(1.0);
            let of_map = lights.map_or(&[][..], |lights| &lights.lamps);
            let lamps = of_map
                .iter()
                .map(|(lamp, style)| lamp.dimmed(flicker(*style)).after(lately(*style)));
            let mut work = Work { gpu, commands, held: &mut slot.held };
            let lamps_by = lights.map_or(1.0, |lights| lights.lamps_by);
            let mut moving = Vec::with_capacity(game.lamps.len());
            for (number, lamp) in game.lamps.iter().enumerate() {
                let picture = match &lamp.beam {
                    Beam::Picture { picture: Some(picture), .. } => {
                        store.picture(&mut work, picture)
                    }
                    _ => None,
                };
                let lamp_now = GpuLamp::new(lamp, picture).numbered(number).stronger(lamps_by);
                moving.push(lamp_now.dimmed(flicker(lamp.style)));
            }
            moving.retain(GpuLamp::shines);
            if std::env::var_os("SPECTER_LIGHT_TRACE").is_some() {
                for lamp in game.lamps.iter().filter(|l| l.strength != [0.0; 3]) {
                    specter_core::say!("dynamic {number} at {:?}, strength {:?}, scale {lamps_by}, style {}", lamp.position, lamp.strength, lamp.style);
                }
                for d in game.drawn.iter().filter(|d| d.on_top || d.glare || d.finish.mirror || d.shines() || !matches!(d.blend, specter_core::scene::Blend::None)) {
                    specter_core::say!("surface {number} {:?} {:?} overlay {} glare {} image {} triangles {} tint {:?} glow {:?} alpha {} even {} gloss {} mirror {} emits {}", d.layer, d.blend, d.on_top, d.glare, d.captured.images[0], d.triangles(), d.finish.tint, d.finish.glow, d.finish.alpha, d.finish.even, d.finish.gloss.reflects, d.finish.mirror, d.shines());
                }
            }
            let shiners = slot.moving.shiners().iter().chain(self.lasting.shiners());
            let shiners = shiners.chain(&resting).copied();
            let shiners = self.glows.write(&mut work, &mut slot.shiners, shiners)?;
            let glares = slot.moving.glares().iter().chain(self.lasting.glares());
            let (glares, glare_count) = write_glares(&mut work, &mut slot.glares, glares)?;
            let (lamps, lamp_count) = slot.lamps.write(&mut work, lamps.chain(moving))?;
            if number.is_multiple_of(64) && std::env::var_os("SPECTER_TIMES").is_some() {
                let mut layers = [(0u32, 0u32, 0u32); 4];
                for draw in game.drawn {
                    let i = match draw.layer { specter_core::scene::Layer::World => 0, specter_core::scene::Layer::Held => 1, specter_core::scene::Layer::Far => 2, _ => 3 };
                    layers[i].0 += 1;
                    layers[i].1 += draw.captured.vertices;
                    layers[i].2 += draw.triangles();
                }
                specter_core::say!("geometry (draws, vertices, triangles) world/held/far/other {layers:?}, new {}, dropped {}, kept {}, complete {all}, lamps {}/{lamp_count}", game.keep.len(), game.gone.len(), game.kept.len(), of_map.len());
            }
            if images.sum.is_some() {
                let now: &[u8] = bytemuck::cast_slice(slot.lamps.list());
                if self.summed_lamps != now {
                    self.summed_lamps = now.to_vec();
                    self.summed.0 = 1;
                }
            }
            let usual = lights.map_or(Usual::default(), |lights| lights.usual);
            // (one found as plain as the usual sun: nothing tells how bright it is)
            // A sun found from what the game drew is told in the game's world, whose up is learned from its camera; one
            // the scene tells of, in the scene's, whose up is z. A found one is as strong as the usual sun of a clear day,
            // and of the colour of sunlight that comes so high through clear air
            self.upright.learn(&shot.camera);
            let up = if lights.is_some_and(|l| l.sun.is_some()) {
                [0.0, 0.0, 1.0]
            } else {
                self.upright.up(&shot.camera)
            };
            let found = game.sun.map(|towards| {
                let height = (0..3).map(|i| towards[i] * up[i]).sum::<f32>();
                let strength = sunlight(height).map(|part| part * usual.sun);
                Sun { towards, strength, radius: SUN_RADIUS, style: 0 }
            });
            let told = lights.and_then(|lights| lights.sun.as_ref());
            // The sun the sky shows, where it is seen to be the sun: as strong as the scene's, or as the usual one
            if let Some((brightest, middle)) = self.sky_brightest.take() {
                let seconds = self.began.elapsed().as_secs_f64();
                self.sun_in_sky.upright(up);
                let told = told.map(|sun| sun.towards);
                // Require a previously bright dome. A permanently dim skybox
                // alone says nothing about a scene's authored light.
                if sky.is_some() && self.sky_seen > 0.0 {
                    self.sky_day |= self.sky_seen > 0.15;
                    let threshold = if self.sky_night { 0.08 } else { 0.025 };
                    let night = self.sky_day && self.sky_seen < threshold;
                    if night != self.sky_night {
                        self.sky_night = night;
                        self.sun_in_sky.forget();
                        self.sun_in_sky.upright(up);
                    }
                }
                if !self.sky_night {
                    self.sun_in_sky.saw(brightest, middle, self.sky_seen, told, seconds);
                }
            }
            let seconds = self.began.elapsed().as_secs_f64();
            // (a sun the sky showed going down, followed on under the horizon: where it was last seen low, so it set
            // there, and did not jump)
            let height = |way: [f32; 3]| (0..3).map(|i| way[i] * up[i]).sum::<f32>();
            let under_way = self
                .sun_in_sky
                .went(seconds)
                .and_then(|(way, last)| (height(last) < SET && height(way) < 0.0).then_some(way));
            let under_way = if self.sky_night { Some(up.map(|v| -v)) } else { under_way };
            let under_way = self.sky_clock.map_or(under_way, |sky| {
                (height(sky.sun) <= 0.0).then_some(sky.sun)
            });
            let under = under_way.map(height);
            let in_sky = self.sun_in_sky.sun(seconds).map(|way| {
                way.map(|towards| match told {
                    Some(told) => Sun { towards, ..*told },
                    None => {
                        let height = (0..3).map(|i| towards[i] * up[i]).sum::<f32>();
                        let strength = sunlight(height).map(|part| part * usual.sun);
                        Sun { towards, strength, radius: SUN_RADIUS, style: 0 }
                    }
                })
            });
            let in_sky = if self.sky_night { Some(None) } else { in_sky };
            let in_sky = self.sky_clock.map_or(in_sky, |sky| {
                Some((height(sky.sun) > 0.0).then(|| Sun {
                    towards: sky.sun,
                    strength: sunlight(height(sky.sun)).map(|part| part * usual.sun),
                    radius: SUN_RADIUS, style: 0,
                }))
            });
            let sun = match &in_sky {
                Some(in_sky) => in_sky.as_ref(),
                None => told.or(found.as_ref()),
            };
            let bright = if sky.is_some() { self.sky_seen } else { 0.0 };
            let stated = lights.and_then(|lights| lights.sky);
            let mut outside = store.levels.outside(sun, under, stated, bright, &usual, up);
            // The body can be visible in daylight too. Only the night light borrows the
            // renderer's directional light slot. The sun remains at its true position.
            let body = self.sky_clock.filter(|clock| {
                height(clock.moon) > -0.00452 && clock.elongation.abs() > 0.01
            });
            if let Some(clock) = self.sky_clock {
                // Both directions lie in the same orbital plane. Keep its pole through
                // conjunction and opposition where their cross product is singular.
                let axis = cross3(clock.sun, clock.moon);
                let length = axis.iter().map(|x| x * x).sum::<f32>().sqrt();
                if length > 0.01 {
                    self.lunar_pole = Some(axis.map(|x| x * clock.elongation.signum() / length));
                }
            }
            let lunar_air = body.map_or(0.0, |clock| {
                let h = height(clock.moon).clamp(0.0, 1.0);
                let mass = 1.0 / (h + 0.50572 * (h.asin().to_degrees() + 6.07995).powf(-1.6364));
                (-0.21 * (mass - 1.0)).exp().min(1.0)
            });
            // Allen/Schaefer phase law in magnitudes. Calibrate to 0.19
            // lux at the zenith, with extinction at low elevations.
            let moon = body.filter(|clock| {
                sun.is_none() && height(clock.moon) > 0.0
            }).map(|clock| {
                let alpha = 180.0 - clock.elongation.abs().to_degrees();
                let mag = 0.026 * alpha + 4e-9 * alpha.powi(4);
                let altitude = height(clock.moon);
                let lux = 0.19 * 10_f32.powf(-0.4 * mag)
                    * lunar_air;
                outside.sun = [1.035 * lux, lux, 0.90 * lux];
                let fill = 0.09 * lux * altitude / std::f32::consts::PI;
                outside.sky = outside.sky.map(|c| c + fill);
                Sun { towards: clock.moon, strength: outside.sun, radius: 0.00452, style: 0 }
            });
            // (what the sun is taken to be, told as it changes: from where, and how high, in steps of five degrees)
            let said = match (&in_sky, sun, under) {
                (Some(Some(_)), _, _) => 1,
                (_, Some(_), _) => 2,
                (_, None, Some(_)) => 3,
                _ => 0,
            };
            let degrees = sun.map(|sun| sun.towards).or(under_way).map_or(0, |way| {
                (height(way).clamp(-1.0, 1.0).asin().to_degrees() / 5.0).round() as i32 * 5
            });
            if std::mem::replace(&mut self.sun_said, (said, degrees)) != (said, degrees) {
                let from =
                    ["none", "seen in the sky", "told or found", "followed under the horizon"];
                specter_core::say!(
                    "sun: {} at {degrees} degrees; its light {:.1} lux, the sky's {:.5} cd/m²",
                    from[said],
                    if moon.is_some() { 0.0 } else { brightness(outside.sun) },
                    brightness(outside.sky)
                );
            }
            // The sky's light from the air: for the sun where it is, also followed under the horizon; on a night that
            // nothing tells the sun of, for one far under it, where only the night's own light is left
            let strength = brightness(outside.sky);
            let dark = strength * std::f32::consts::PI < DARK;
            let air_sun =
                sun.map(|sun| sun.towards).or(under_way).or_else(|| dark.then(|| up.map(|x| -x)));
            let air_fit = air_sun.map_or(0.0, |towards| {
                self.skylight.follow((0..3).map(|i| towards[i] * up[i]).sum());
                self.skylight.sky.as_ref().map_or(0.0, |sky| strength / sky.mean.max(1e-12))
            });
            // (told now and then: for which sun the air's table is, and which it is asked for)
            self.air_told = (self.air_told + 1) % 300;
            if self.air_told == 0 {
                let degrees = |sine: f32| sine.clamp(-1.0, 1.0).asin().to_degrees();
                specter_core::say!(
                    "air: for a sun at {:.1} degrees, its table made for {:.1}, fit {:.3e}",
                    air_sun.map_or(f32::NAN, |way| degrees(height(way))),
                    self.skylight.sky.as_ref().map_or(f32::NAN, |sky| degrees(sky.height)),
                    air_fit
                );
            }
            // Where the stars are: from how the sky turns and where the sun is on it, while that is known; then turned on
            // as it turned; and where nothing ever told, as `STARS_TURN` guesses
            let star_axes =
                match (sun.map(|sun| sun.towards).or(under_way), self.sun_in_sky.turning()) {
                    (Some(towards), Some((axis, rate))) => {
                        let axes = stars::among(axis, towards);
                        self.star_sky = Some((axes, axis, rate, seconds));
                        axes
                    }
                    _ => {
                        let (axes, axis, rate, when) = self.star_sky.unwrap_or_else(|| {
                            let north: [f32; 3] = [0.0, 1.0, 0.0];
                            let flat =
                                normalized(std::array::from_fn(|i| north[i] - north[1] * up[i]));
                            let (sin, cos) = STARS_POLE.sin_cos();
                            let pole: [f32; 3] =
                                std::array::from_fn(|i| up[i] * sin + flat[i] * cos);
                            let axis = pole.map(|x| -x);
                            let east = normalized(cross3(pole, up));
                            (stars::among(axis, east), axis, STARS_TURN, 0.0)
                        });
                        let angle = rate * (seconds - when) as f32;
                        axes.map(|way| turned(way, axis, angle))
                    }
                };
            let star_height =
                air_sun.map_or(-1.0, |towards| (0..3).map(|i| towards[i] * up[i]).sum::<f32>());
            let stars_on =
                if self.stars.address != 0 && star_height < STARS_UNDER { 1.0 } else { 0.0 };
            if let Some(sky) = self.skylight.sky.as_ref().filter(|_| air_fit > 0.0)
                && slot.air_made != Some(self.skylight.made)
            {
                let bytes: &[u8] = bytemuck::cast_slice(&sky.table);
                match slot.air.bytes() {
                    Some(to) => to[..bytes.len()].copy_from_slice(bytes),
                    None => return Err(Error("memory the CPU cannot reach".into())),
                }
                slot.air_made = Some(self.skylight.made);
            }
            // The radiance cache and caustic tiles can outlive a camera cut. Discard
            // pre-transition light even in cells that won't be visited this frame.
            let lux = |o: Outside| brightness(o.sun) + std::f32::consts::PI * brightness(o.sky);
            let (old, new) = (lux(self.outside), lux(outside));
            let lighting_jump = old.max(new) > 2.0 * old.min(new) + 0.001
                || (brightness(self.outside.sun) > 0.0) != (brightness(outside.sun) > 0.0);
            if lighting_jump {
                self.cells.forget();
                self.caustics.forget();
                other = true;
                specter_core::say!("lighting reset: {old:.4} to {new:.4} lux, moon {:.4} lux",
                    moon.as_ref().map_or(0.0, |m| brightness(m.strength)));
            }
            if std::mem::replace(&mut self.outside, outside) != outside {
                self.summed.0 = 1;
            }

            // Paths from the sun and the lamps through what bends their light, where there is a sun or a lamp and a
            // picture with light (and while nothing near the eye bends or mirrors it, only in some frames). Without a
            // sun, its tiles keep the way they last had
            let sun = sun.or(moon.as_ref());
            let truth = images.sum.is_some() && shot.view == View::Color;
            let screen_paths = self.options.light == Light::Live && self.options.screen_paths;
            let screen_reflections = self.options.light == Light::Live && self.options.screen_reflections;
            let probes = self.still.as_ref().and_then(|scene| scene.probes.as_ref())
                .filter(|_| screen_reflections && self.options.cubemap_fill && shot.view == View::Color);
            let caustic = self.options.caustics > 0
                && shot.view == View::Color
                && (sun.is_some() || lamp_count > 0)
                && (screen_paths || self.caustics.wanted(number, at, truth));
            if caustic {
                self.caustics.begin(gpu, commands, sun.map(|sun| sun.towards));
            }

            let camera = &shot.camera;
            let before = self.before.as_ref().filter(|_| !cut).map_or(camera, |last| &last.camera);
            // For how many frames back light is gathered: as long as the eye or camera gathers it, in frames as long as
            // the last one took
            let gathered = self.options.blur && shot.view == View::Color && !truth && !cut;
            let blur = self.before.as_ref().filter(|_| gathered).map_or(0.0, |last| {
                let seconds = (now - last.when).as_secs_f32().max(1e-4);
                let gathers = eye::gathers(self.options.viewer, exposure, seconds);
                let told = &mut self.gathered;
                *told = (told.0 + gathers, told.1 + eye::adapting(exposure), told.2 + 1);
                if told.2 == 600 {
                    specter_core::say!(
                        "motion blur: light gathered over {:.1} ms by {}, used to {:.3} cd/m²",
                        1000.0 * told.0 / told.2 as f32,
                        match self.options.viewer { Viewer::Both => "eye and camera", Viewer::Camera => "a camera", Viewer::Eye => "an eye" },
                        told.1 / told.2 as f32
                    );
                    *told = (0.0, 0.0, 0);
                }
                (gathers / seconds).min(BLUR_FRAMES)
            });
            let angle = self.options.fov.to_radians() * 0.5;
            let lens_width = match self.options.lens {
                0 => camera.tangent[0] * (zoom / game_zoom),
                3 => angle * zoom,
                _ => 2.0 * (angle * 0.5).tan() * zoom,
            };
            let project = |camera: &Camera| {
                let mut eye = Eye::of(camera);
                if self.options.lens == 0 && zoom < game_zoom {
                    eye.right = eye.right.map(|v| v * zoom / game_zoom);
                    eye.up = eye.up.map(|v| v * zoom / game_zoom);
                }
                eye
            };
            let pixel_angle = 2.0 * lens_width / shown[0] as f32;
            let mut frame = Frame {
                eye: project(camera),
                before: project(before),
                size: traced,
                shown,
                jitter,
                units_per_meter,
                spread: self.options.sharp * pixel_angle,
                instances,
                materials: store.materials_address,
                sky: sky.map_or(-1, |number| number as i32),
                view: shot.view as u32,
                cleaned: 0,
                number,
                seen: images.seen.address,
                state: self.state.address,
                sum: images.sum.as_ref().or(images.history.as_ref()).map_or(0, |sum| sum.address),
                summed: self.summed.0,
                flags: if lights.is_some_and(|lights| lights.closed) { CLOSED } else { 0 }
                    | (u32::from(layers) << 24)
                    | if looking { LOOKING } else { 0 }
                    | if self.before.is_none() || lighting_jump { AFRESH } else { 0 }
                    | if caustic { CAUSTICS } else { 0 }
                    | if self.options.parts { PARTS } else { 0 }
                    | if moon.is_some() { 4096 } else { 0 }
                    | if body.is_some() { 8192 } else { 0 }
                    | if self.sky_clock.is_some() && stars_on > 0.0 { 16384 } else { 0 }
                    | if screen_paths { 1024 } else { 0 }
                    | if screen_reflections { 2048 } else { 0 }
                    | if screen_paths && self.options.world_sun_shadows { 0x4000_0000 } else { 0 }
                    // Layers occupy bits 24..29. Bit 15 belongs to the neural grid.
                    | if screen_reflections && self.options.cubemap_fill { 0x8000_0000 } else { 0 }
                    | if self.options.tonemap { 0 } else { AS_IT_IS }
                    | if self.options.lut { 0 } else { NO_TABLES }
                    | if self.options.path_tracing { 0 } else { DIRECT_ONLY }
                    | if self.options.light == Light::Live {
                        // Bit 9 enables reflected-light history. Bits 16..23 are display sharpening.
                        512 | (((self.options.sharpness * 255.0).round() as u32) << 16)
                    } else { 0 }
                    | if other { CUT } else { 0 },
                lamps,
                lamp_count,
                sky_strength: brightness(outside.sky),
                sun: sun.map_or([0.0; 8], |sun| {
                    let now = flicker(sun.style);
                    spectral::light(outside.sun).map(|band| band * now)
                }),
                sun_towards: sun.map_or([0.0, 0.0, 1.0], |sun| sun.towards),
                sun_radius: sun.map_or(0.0, |sun| sun.radius),
                sky_plain: spectral::light(outside.sky),
                cells: self.cells.lists(),
                counts: self.cells.counts.address,
                later: images.later.address,
                shines: images.shines.address,
                lamps_fixed: of_map.len() as u32,
                sun_fading: sun.map_or(0.0, |sun| {
                    (lately(sun.style) - flicker(sun.style)).abs() / flicker(sun.style).max(0.01)
                }),
                outdoor: brightness(outside.sun) + std::f32::consts::PI * brightness(outside.sky),
                sky_sun_was: self.sky_aim.map_or([0.0; 3], |(way, _)| way),
                sky_sun_half: self.sky_aim.map_or(0.0, |(_, light)| light * 0.5),
                saturation: self.options.saturation,
                exposure,
                held: self.held,
                glare_count,
                time,
                meter: self.meter_counts.address,
                shiners: shiners.shiners,
                embers: shiners.embers,
                glows: shiners.glows,
                groups: shiners.groups,
                shiner_count: shiners.shiner_count,
                ember_count: shiners.ember_count,
                flame,
                burns: burns.into(),
                glares,
                depths: images.depths.address,
                jitter_before: self.before.as_ref().map_or([0.0; 2], |last| last.jitter),
                deeps: store.deeps.address,
                dents: images.dents.address,
                grains: store.grains.as_ref().map_or(0, |grains| grains.address()),
                looked: self.looked.address,
                deeper: self.options.depth,
                network: 0,
                caustics: self.caustics.lists(self.options.caustics, truth),
                blur,
                blur_by: (self.options.viewer != Viewer::Eye).into(),
                paths: images.paths.address,
                blur_tiles: self.blurs.as_ref().map_or(0, |blurs| blurs.tiles.address),
                blurred: self.blurs.as_ref().map_or(0, |blurs| blurs.blurred.address),
                air: if air_fit > 0.0 { slot.air.address } else { 0 },
                air_up: up,
                air_fit,
                air_sun: air_sun.unwrap_or(up),
                lens: self.options.lens,
                stars: self.stars.address,
                star_cells: self.star_cells,
                stars_x: star_axes[0],
                stars_on,
                stars_y: star_axes[1],
                stars_wide: STAR_WIDE * 2.0 * camera.tangent[1] / traced[1] as f32,
                stars_z: star_axes[2],
                lens_width,
                stars_depth: self.stars_depth,
                optics: 0,
                seeing,
                probes: probes.map_or(0, |(table, _)| table.address),
                probe_count: probes.map_or(0, |(_, count)| *count),
                // A white diffuse surface under the current daylight. Baked
                // daylight must also fade with the sun instead of glowing at night.
                probe_white: brightness(outside.sky)
                    + brightness(outside.sun) * sun.map_or(0.0, |s| height(s.towards).max(0.0))
                        / std::f32::consts::PI,
                volume_center: {
                    let volume = self.options.volume.unwrap_or_default();
                    [volume.center[0], volume.center[1], volume.center[2], volume.density]
                },
                volume_half: {
                    let volume = self.options.volume.unwrap_or_default();
                    [volume.half[0], volume.half[1], volume.half[2], volume.falloff]
                },
                volume_albedo: {
                    let volume = self.options.volume.unwrap_or_default();
                    [volume.albedo[0], volume.albedo[1], volume.albedo[2], volume.anisotropy]
                },
                volume_steps: [
                    self.options.volume.map_or(0.0, |volume| volume.steps as f32),
                    0.0, 0.0, 0.0,
                ],
                lunar_towards: body.map_or(up, |clock| clock.moon),
                lunar_radius: 0.00452,
                lunar_pole: self.lunar_pole.unwrap_or(up),
                lunar_air,
                lunar_map: self.lunar_map,
                lunar_day: body.map_or(0.0, |c| ((height(c.sun) + 0.12) / 0.22).clamp(0.0, 1.0)),
                lunar_earth: body.map_or(0.0, |c| 0.5 * (1.0 + c.elongation.cos())),
            };
            let general = vk::ImageLayout::GENERAL;
            let views = std::iter::once(picture).chain(&images.images).chain([&*clean]);
            let infos: Vec<_> = views
                .map(|image| {
                    vk::DescriptorImageInfo::default().image_view(image.view).image_layout(general)
                })
                .collect();
            let tops = [top];
            let mut tops = vk::WriteDescriptorSetAccelerationStructureKHR::default()
                .acceleration_structures(&tops);
            let mut writes = vec![
                vk::WriteDescriptorSet::default()
                    .dst_set(slot.set)
                    .dst_binding(0)
                    .descriptor_type(vk::DescriptorType::ACCELERATION_STRUCTURE_KHR)
                    .descriptor_count(1)
                    .push_next(&mut tops),
            ];
            for (binding, info) in (2..).zip(infos.chunks(1)) {
                writes.push(
                    vk::WriteDescriptorSet::default()
                        .dst_set(slot.set)
                        .dst_binding(binding)
                        .descriptor_type(vk::DescriptorType::STORAGE_IMAGE)
                        .image_info(info),
                );
            }
            let read = vk::ImageLayout::SHADER_READ_ONLY_OPTIMAL;
            let tables: Vec<_> = self
                .screen
                .iter()
                .map(|image| {
                    [vk::DescriptorImageInfo::default().image_view(image.view).image_layout(read)]
                })
                .collect();
            for (binding, info) in (SCREEN..).zip(&tables) {
                writes.push(
                    vk::WriteDescriptorSet::default()
                        .dst_set(slot.set)
                        .dst_binding(binding)
                        .descriptor_type(vk::DescriptorType::SAMPLED_IMAGE)
                        .image_info(info),
                );
            }
            // Keep both passes and all three pictures on the GPU once the helper has
            // warmed up. Older helpers and incompatible devices use the host buffers.
            #[cfg(windows)]
            if let Some(crossing) = &mut self.crossing {
                let network = crossing.network;
                let helper = self.cleaner.helper();
                let id = helper.as_ref().and_then(|session| session.shared_id(network, self.options.anorix.passes));
                if crossing.shared.as_ref().map(|p| p.id) != id {
                    slot.held.shared.extend(crossing.shared.take());
                }
                if id != crossing.tried {
                    crossing.tried = id;
                    if let (Some(key), Some(session)) = (id, helper) {
                        match crate::shared::Pictures::open(gpu, session, network, key) {
                            Ok(pictures) => crossing.shared = Some(pictures),
                            Err(why) => specter_core::say!("Anorix using host transfers: {why}"),
                        }
                    }
                }
            }
            // Descriptor sets cannot change between dispatches that refer
            // to them. Import once before recording, retire with the slot.
            let dummy = [clean.view, images.images[5].view, clean.view];
            #[cfg(windows)]
            let views = self.crossing.as_ref().and_then(|c| c.shared.as_ref())
                .map_or(dummy, |p| p.views);
            #[cfg(not(windows))]
            let views = dummy;
            let interop = views.map(|view| {
                [vk::DescriptorImageInfo::default().image_view(view).image_layout(general)]
            });
            for (binding, info) in (19..).zip(&interop) {
                writes.push(vk::WriteDescriptorSet::default()
                    .dst_set(slot.set)
                    .dst_binding(binding)
                    .descriptor_type(vk::DescriptorType::STORAGE_IMAGE)
                    .image_info(info));
            }
            device.update_descriptor_sets(&writes, &[]);

            let new = vk::ImageLayout::UNDEFINED;
            // Only finish writes the output. No material samples a previous presentation.
            gpu::transition(device, commands, picture.raw, 1, new, general);
            let list = images.images.each_ref().map(|image| (image.raw, 1));
            if std::mem::take(&mut images.fresh) {
                gpu::transitions(device, commands, &list, new, general);
            }
            if std::mem::take(clean_fresh) {
                gpu::transition(device, commands, clean.raw, 1, new, general);
            }
            let sets = [slot.set, store.texture_set];
            let address = slot.numbers.address.to_le_bytes();
            // All frame kernels share the same sets, layout and frame pointer.
            // Rebind after NGX or a command-buffer restart, not every dispatch.
            let bound = std::cell::Cell::new(false);
            let ready = |kernel: &Kernel| {
                let compute = vk::PipelineBindPoint::COMPUTE;
                if !bound.replace(true) {
                    device.cmd_bind_descriptor_sets(commands, compute, self.layout, 0, &sets, &[]);
                    let stages = vk::ShaderStageFlags::COMPUTE;
                    device.cmd_push_constants(commands, self.layout, stages, 0, &address);
                }
                device.cmd_bind_pipeline(commands, compute, kernel.pipeline);
            };
            let run = |kernel: &Kernel, [width, height]: [u32; 2]| {
                ready(kernel);
                device.cmd_dispatch(commands, width.div_ceil(8), height.div_ceil(8), 1);
                gpu::full_barrier(device, commands);
            };
            let counts = self.cells.counts.raw;
            let run_counted = |kernel: &Kernel, count: u64| {
                ready(kernel);
                device.cmd_dispatch_indirect(commands, counts, count);
                gpu::full_barrier(device, commands);
            };
            self.cells.begin(gpu, commands);
            // (how many patches were asked for in this frame: after `skyMean`)
            device.cmd_fill_buffer(commands, self.state.raw, 4 + 4 * u64::from(number & 1), 4, 0);
            device.cmd_fill_buffer(commands, self.state.raw, GLOWS, 4, 0);
            device.cmd_fill_buffer(commands, self.state.raw, SKY_SUN, 4, 0);
            device.cmd_fill_buffer(commands, self.state.raw, SKY_MIDDLE, 16, 0);
            device.cmd_fill_buffer(commands, self.meter_counts.raw, 0, METER + SPOTTED, 0);
            if looking {
                device.cmd_fill_buffer(commands, self.looked.raw, 0, LOOKED, 0);
            }
            gpu::full_barrier(device, commands);
            if sky.is_some() {
                run(&self.sky, [1, 1]);
                if number.is_multiple_of(SKY_SUN_EVERY) {
                    // (a look at every square of four by four texels of its six pictures, of 1024 by 1024 each)
                    run(&self.sky_sun, [3 * 256, 2 * 256]);
                }
            }
            // The lamps the viewer holds, which what follows reads, and what the eye is in, which only primary and those
            // after it read: without such lamps nothing waits for it here, and it runs beside what follows until a
            // barrier before primary
            let carried = game.lamps.iter().any(|lamp| lamp.carried);
            ready(&self.hand);
            device.cmd_dispatch(commands, 1, 1, 1);
            if carried || screen_paths || screen_reflections {
                gpu::full_barrier(device, commands);
            }
            if screen_paths || screen_reflections {
                run(&self.visible, traced);
                slot.clock.part(gpu, commands, "visible");
            }
            if shiners.ember_count > 0 {
                for (kernel, count) in
                    [(&self.glow, shiners.ember_count), (&self.gather, glow::GROUPS)]
                {
                    ready(kernel);
                    device.cmd_dispatch(commands, count.div_ceil(64), 1, 1);
                    gpu::full_barrier(device, commands);
                }
                slot.clock.part(gpu, commands, "glow");
            }
            // (the game's glare is its painted picture of what the eye's or a lens's spread does: not while that is)
            let game_glare = !self.options.glare || shot.view != View::Color;
            if glare_count > 0 && game_glare {
                ready(&self.dazzle);
                device.cmd_dispatch(commands, glare_count.div_ceil(8), 1, 1);
                gpu::full_barrier(device, commands);
                slot.clock.part(gpu, commands, "dazzle");
            }
            // Every route needs one dependency after the last producer, including
            // a lone hand dispatch. The visibility pass already ends with one.
            if !carried && !screen_paths && !screen_reflections
                && shiners.ember_count == 0 && (glare_count == 0 || !game_glare)
            {
                gpu::full_barrier(device, commands);
            }
            if caustic {
                // (what came since the last mark is not theirs)
                slot.clock.part(gpu, commands, "before caustics");
                let clock = &mut slot.clock;
                let now = (number, at, screen_paths);
                self.caustics
                    .record(device, commands, now, ready, |part| clock.part(gpu, commands, part));
            }
            if truth {
                run(&self.truth, traced);
                slot.clock.part(gpu, commands, "truth");
            } else {
                run(&self.primary, traced);
                if looking {
                    let all = [vk::BufferCopy::default().size(LOOKED)];
                    device.cmd_copy_buffer(commands, self.looked.raw, slot.looked.raw, &all);
                    slot.looking = true;
                }
                slot.clock.part(gpu, commands, "first");
                if cleaned && !other {
                    run(&self.fresh, traced);
                    slot.clock.part(gpu, commands, "fresh");
                }
                if shot.view == View::Color {
                    if game.drawn.iter().any(|d| {
                        use specter_core::scene::Layer;
                        matches!(d.layer, Layer::Held | Layer::Own)
                    }) {
                        run(&self.grip, traced);
                        slot.clock.part(gpu, commands, "grip");
                    }
                    run(&self.bounce, traced);
                    slot.clock.part(gpu, commands, "bounce");
                    run_counted(&self.shine, cells::SHINE);
                    slot.clock.part(gpu, commands, "shine");
                    ready(&self.keep);
                    device.cmd_dispatch(commands, cells::GROUPS, 1, 1);
                    gpu::full_barrier(device, commands);
                    slot.clock.part(gpu, commands, "keep");
                    run_counted(&self.learn, cells::LEARN);
                    slot.clock.part(gpu, commands, "learn");
                    if self.options.path_tracing {
                        run_counted(&self.later, cells::LATER);
                        slot.clock.part(gpu, commands, "later");
                    }
                    run_counted(&self.mirrored, cells::MIRRORED);
                    slot.clock.part(gpu, commands, "mirrored");
                    // Resolve only after all lighting for the transmitted path is
                    // available. Keep shadow rays independent of history filtering.
                    if self.options.light == Light::Live {
                        run(&self.light, traced);
                        slot.clock.part(gpu, commands, "light");
                        run(&self.glass_resolve, traced);
                        slot.clock.part(gpu, commands, "glass");
                    } else {
                        if ngx {
                            ready(&self.light);
                            device.cmd_dispatch(commands, traced[0].div_ceil(8), traced[1].div_ceil(8), 1);
                        } else {
                            run(&self.light, traced);
                        }
                        slot.clock.part(gpu, commands, "light");
                    }
                }
            }
            // Where NVIDIA's Ray Reconstruction is ready, it cleans the traced picture first and Anorix's network then
            // renders over that clean picture: the network is an enhancement stage and does not take the noise of a
            // single traced sample out by itself.
            if temporal {
                run(&self.temporal, traced);
                frame.cleaned = 1;
                slot.clock.part(gpu, commands, "temporal");
            } else if ngx {
                let read = vk::ImageLayout::SHADER_READ_ONLY_OPTIMAL;
                gpu::transitions(device, commands, &list, general, read);
                let [color, diffuse, specular, normals, depth, motion, mirrored] =
                    images.images.each_ref().map(resource);
                let before = self.before.as_ref().map_or(now, |before| before.when);
                let inputs = Inputs {
                    color,
                    diffuse,
                    specular,
                    normals,
                    depth,
                    motion,
                    mirrored,
                    out: resource(clean),
                    // (it asks how far the picture was moved, which is the other way round)
                    jitter: jitter.map(|part| -part),
                    reset: other.into(),
                    milliseconds: (now - before).as_secs_f32() * 1e3,
                };
                frame.cleaned = self.cleaner.run(commands, number, inputs).into();
                bound.set(false);
                if frame.cleaned != 0 && (number <= 2 || number.is_multiple_of(300)) {
                    specter_core::say!("RR frame {number}: {traced:?} to {shown:?}, jitter {jitter:?}, reset {other}");
                }
                gpu::transitions(device, commands, &list, read, general);
                gpu::full_barrier(device, commands);
                slot.clock.part(gpu, commands, "cleaning");
            }
            let passed = self.before.as_ref().map_or(now, |before| before.when);
            let picture_size = if frame.cleaned != 0 { shown } else { traced };
            let optics = if shot.view == View::Color {
                let seen = sight::Seen {
                    options: &self.options,
                    camera,
                    size: picture_size,
                    lens_width: frame.lens_width,
                    traced,
                    pupil: self.eye.pupil(),
                    exposure,
                    held: self.held,
                    sun_radius: frame.sun_radius,
                    sun: sun.is_some() && moon.is_none(),
                    number,
                    seconds: (now - passed).as_secs_f32(),
                };
                self.sight.numbers(gpu, &seen, &mut slot.held)?
            } else {
                self.sight.off();
                None
            };
            if optics.is_some() {
                frame.optics = slot.numbers.address + OPTICS_AT as u64;
            }
            // Keep grid dimensions out of flags. Bit 8 selects direct-only lighting.
            if let Some(c) = self.crossing.as_ref().filter(|c| frame.cleaned != 0 && c.network != shown) {
                frame.network = c.network[0] | c.network[1] << 16;
            }
            #[cfg(windows)]
            if frame.cleaned != 0 && self.crossing.as_ref().is_some_and(|c| c.shared.is_some()) {
                frame.flags |= 32768;
            }
            let numbers = slot.numbers.bytes();
            let numbers = numbers.ok_or_else(|| Error("memory the CPU cannot reach".into()))?;
            // (all of it before Anorix, which sends what is recorded so far to the card: that half reads them too)
            numbers[..size_of::<Frame>()].copy_from_slice(bytemuck::bytes_of(&frame));
            if let Some(optics) = &optics {
                numbers[OPTICS_AT..OPTICS_AT + optics.len()].copy_from_slice(optics);
            }
            // (unless Ray Reconstruction gave up in this very frame: the picture is not as large as the shown one yet)
            let moved = self.blurs.as_ref().map(|blurs| blurs.blurred.raw);
            if let (Some(crossing), Some(moved)) = (&mut self.crossing, moved)
                && (frame.cleaned != 0 || (traced == shown && crossing.network == shown))
            {
                let network = crossing.network;
                let small = network != shown;
                #[cfg(windows)]
                let mut direct = crossing.shared.as_mut().filter(|_| frame.cleaned != 0);
                #[cfg(windows)]
                let host = direct.is_none();
                #[cfg(not(windows))]
                let host = true;
                let [width, height] = network;
                let bytes = u64::from(width) * u64::from(height) * 8;
                let source = vk::ImageLayout::TRANSFER_SRC_OPTIMAL;
                let destination = vk::ImageLayout::TRANSFER_DST_OPTIMAL;
                // After RR, the traced light image is free scratch. For a smaller
                // network keep clean untouched and transfer only the enhancement.
                let given = if frame.cleaned != 0 && !small { clean.raw } else { images.images[0].raw };
                let returned = if small { images.images[0].raw } else { clean.raw };
                // (where each pixel moved since the frame before: Anorix follows the picture in time with it)
                #[cfg(windows)]
                if let Some(pictures) = direct.as_deref_mut() {
                    pictures.inputs(commands, gpu.family, true);
                }
                run(&self.moved, network);
                #[cfg(windows)]
                if let Some(pictures) = direct {
                    pictures.inputs(commands, gpu.family, false);
                }
                let copy = vk::BufferImageCopy::default()
                    .image_subresource(LAYERS)
                    .image_extent(vk::Extent3D { width, height, depth: 1 });
                if host {
                    gpu::transition(device, commands, given, 1, general, source);
                    // SAFETY: host buffers are sized for a complete image and motion field.
                    device.cmd_copy_image_to_buffer(commands, given, source, crossing.down.raw, &[copy]);
                    let all = [vk::BufferCopy::default().size(bytes / 2)];
                    device.cmd_copy_buffer(commands, moved, crossing.motion.raw, &all);
                    gpu::to_the_cpu(device, commands);
                    gpu::transition(device, commands, given, 1, source, general);
                }
                slot.clock.part(gpu, commands, "down");
                device.end_command_buffer(commands)?;
                let work =
                    vk::SubmitInfo::default().command_buffers(std::slice::from_ref(&commands));
                device.reset_fences(&[crossing.fence])?;
                let sent = entered.map(|_| Instant::now());
                gpu.submit(&work, crossing.fence)?;
                device.wait_for_fences(&[crossing.fence], true, u64::MAX)?;
                let begin = vk::CommandBufferBeginInfo::default()
                    .flags(vk::CommandBufferUsageFlags::ONE_TIME_SUBMIT);
                device.begin_command_buffer(commands, &begin)?;
                bound.set(false);
                // (no frame before this one still reads them: the fence waits for all that was sent before it)
                let neural_start = sent.map(|at| {
                    gpu_wait = at.elapsed().as_secs_f32() * 1e3;
                    Instant::now()
                });
                // Reset both histories at a discontinuity, including a live pass-count change.
                let other = other || crossing.last != Some((number.wrapping_sub(1), self.options.anorix));
                let cleaned = if host {
                    match (crossing.down.bytes(), crossing.motion.bytes(), crossing.up.bytes()) {
                        (Some(down), Some(motion), Some(up)) => self.cleaner
                            .anorix_clean(down, motion, up, width, height, other).is_ok(),
                        _ => false,
                    }
                } else {
                    #[cfg(windows)]
                    { crossing.shared.as_ref().is_some_and(|p| self.cleaner.shared_step(p, other)) }
                    #[cfg(not(windows))]
                    { false }
                };
                if let Some(at) = neural_start {
                    neural_wait = at.elapsed().as_secs_f32() * 1e3;
                }
                slot.clock.part(gpu, commands, "neural wait");
                if cleaned {
                    #[cfg(windows)]
                    if let Some(pictures) = crossing.shared.as_ref().filter(|_| !host) {
                        pictures.output(commands, gpu.family, true);
                    }
                    if host {
                        gpu::transition(device, commands, returned, 1, general, destination);
                        device.cmd_copy_buffer_to_image(commands, crossing.up.raw, returned, destination, &[copy]);
                        gpu::transition(device, commands, returned, 1, destination, general);
                    }
                    // The fence above finished all users of sum (including the fallback
                    // denoiser). Reuse its address slot without changing the shader ABI.
                    let stabilize = frame.cleaned != 0;
                    frame.cleaned = 1;
                    if stabilize {
                        let last = crossing.last.replace((number, self.options.anorix));
                        if last != Some((number.wrapping_sub(1), self.options.anorix)) {
                            frame.flags |= CUT;
                            specter_core::say!("Anorix colour history started at {shown:?}");
                        }
                        frame.sum = crossing.history.address;
                    }
                    numbers[..size_of::<Frame>()].copy_from_slice(bytemuck::bytes_of(&frame));
                    if stabilize {
                        run(&self.stabilize, shown);
                    }
                    #[cfg(windows)]
                    if let Some(pictures) = crossing.shared.as_ref().filter(|_| !host) {
                        pictures.output(commands, gpu.family, false);
                    }
                }
                slot.clock.part(gpu, commands, "stabilize");
            }
            if blur > 0.0 {
                run(&self.blur_tiles, shown.map(|size| size.div_ceil(BLUR_TILE)));
                run(&self.blur, shown);
                run(&self.blur_back, shown);
                slot.clock.part(gpu, commands, "blur");
            }
            if optics.is_some() {
                self.sight.record(device, commands, picture_size, ready, |name| {
                    slot.clock.part(gpu, commands, name)
                });
            }
            slot.look = (shot.view == View::Color).then(|| ((now - passed).as_secs_f32(), cut));
            if slot.look.is_some() {
                let size = if frame.cleaned != 0 { shown } else { traced };
                run(&self.meter, size.map(|size| size / METERED));
                let all = [vk::BufferCopy::default().size(METER)];
                device.cmd_copy_buffer(commands, self.meter_counts.raw, slot.metered.raw, &all);
                let exposure = [
                    vk::BufferCopy::default().dst_offset(METER).size(4),
                    vk::BufferCopy::default().src_offset(SKY_SUN).dst_offset(METER + 4).size(4),
                    vk::BufferCopy::default().src_offset(SKY_MIDDLE).dst_offset(METER + 12).size(16),
                ];
                device.cmd_copy_buffer(commands, self.state.raw, slot.metered.raw, &exposure);
                let (middle, from) = self.sight.middle_at();
                let middle_copy =
                    [vk::BufferCopy::default().src_offset(from).dst_offset(METER + 8).size(4)];
                device.cmd_copy_buffer(commands, middle, slot.metered.raw, &middle_copy);
                slot.sampled_pixels = 0;
                if caustic && number.is_multiple_of(64)
                    && std::env::var_os("SPECTER_TIMES").is_some()
                {
                    slot.sampled_pixels = traced[0] * traced[1];
                    let lights = [vk::BufferCopy::default().dst_offset(PROFILE_AT).size(4 * cells::LATER)];
                    let work = [vk::BufferCopy::default().dst_offset(PROFILE_LIGHT).size(48)];
                    device.cmd_copy_buffer(commands, counts, slot.metered.raw, &lights);
                    device.cmd_copy_buffer(commands, self.caustics.work.raw, slot.metered.raw, &work);
                }
                ready(&self.spread);
                device.cmd_dispatch(commands, SPOTS.div_ceil(64), 1, 1);
                gpu::full_barrier(device, commands);
            }
            if glare_count > 0 && shot.view == View::Color && game_glare {
                run(&self.glare, if frame.cleaned != 0 { shown } else { traced });
                slot.clock.part(gpu, commands, "glare");
            }
            slot.clock.part(gpu, commands, "meter");
            run(&self.finish, shown);
            slot.clock.part(gpu, commands, "tone");
            if let Some(target) = target {
                copy_over(device, commands, (picture.raw, shown[0], shown[1]), target);
                gpu::full_barrier(device, commands);
            }
            // The picture without what the game draws over it, how things moved and how far they are, for the presenter
            if let Some(keep) = keep.and_then(|keep| keep(shown, traced)) {
                let general = vk::ImageLayout::GENERAL;
                let whole = |[width, height]: [u32; 2]| {
                    [vk::ImageCopy::default()
                        .src_subresource(LAYERS)
                        .dst_subresource(LAYERS)
                        .extent(vk::Extent3D { width, height, depth: 1 })]
                };
                let (motion, depth) = (images.images[5].raw, images.images[4].raw);
                device.cmd_copy_image(
                    commands,
                    picture.raw,
                    general,
                    keep.picture,
                    general,
                    &whole(shown),
                );
                for (from, to) in [(motion, keep.motion), (depth, keep.depth)] {
                    device.cmd_copy_image(commands, from, general, to, general, &whole(traced));
                }
                gpu::full_barrier(device, commands);
                device.cmd_fill_buffer(commands, keep.tags, 0, 4, keep.tag);
            }
            slot.clock.part(gpu, commands, "finish");
            device.cmd_fill_buffer(commands, self.finished.raw, 0, 4, number);
            let seen = [vk::MemoryBarrier2::default()
                .src_stage_mask(vk::PipelineStageFlags2::ALL_COMMANDS)
                .src_access_mask(vk::AccessFlags2::MEMORY_WRITE)
                .dst_stage_mask(vk::PipelineStageFlags2::HOST)
                .dst_access_mask(vk::AccessFlags2::HOST_READ)];
            let seen = vk::DependencyInfo::default().memory_barriers(&seen);
            device.cmd_pipeline_barrier2(commands, &seen);
            device.end_command_buffer(commands)?;
        }
        // Only now: a frame that failed on the way is never waited for
        slot.frame = number;
        self.frame = number;
        if let Some(start) = entered {
            let duration = start.elapsed().as_secs_f32() * 1e3;
            let interval = self.before.as_ref().map_or(0.0, |b| (now - b.when).as_secs_f32() * 1e3);
            if duration > hitch || interval > hitch {
                specter_core::say!("slow frame {number} interval {interval:.3} ms record {duration:.3} ms gpu wait {gpu_wait:.3} ms neural {neural_wait:.3} ms geometry {geometry_ms:.3} ms");
            }
        }
        self.before = Some(Before { camera: shot.camera, jitter, when: now });
        Ok(commands)
    }

    /// Draws one picture and brings it back: rows from the top, four bytes to a pixel. For tests; a game's frame never
    /// waits for the card like this.
    pub fn still(&mut self, shot: &Shot, game: Game) -> Result<Vec<u8>> {
        let commands = [self.record(shot, Game { sent: true, ..game }, None, None)?];
        let work = vk::SubmitInfo::default().command_buffers(&commands);
        self.store.gpu.submit(&work, vk::Fence::null())?;
        self.wait(self.frame)?;
        let Some(picture) = &self.picture else { return Err(Error("no picture".into())) };
        self.bring_back(picture, 4)
    }

    /// What the passes that send paths from the sun found in the last frame: how many tiles were sent paths, how many
    /// paths laid their light down, how many patches of light are taken, how often one found no room, ever, and how many
    /// squares of tiles were sent many paths and how many one. For tests.
    pub fn caustic_counts(&mut self) -> Result<[u32; 6]> {
        self.finish()?;
        self.caustics.counts(&self.store.gpu)
    }

    /// The light of the last picture before it is made fit for a screen, with its width: red, green and blue, each 1 in
    /// white of a candela per square meter, and one more for each pixel. For tests.
    pub fn light(&self) -> Result<(u32, Vec<[f32; 4]>)> {
        let traced = self.traced.as_ref().map(|traced| &traced.images[0]);
        let clean = self.clean.as_ref().map(|(clean, _)| clean);
        let image = clean.filter(|clean| clean.extent.width > 1).or(traced);
        let image = image.ok_or_else(|| Error("no picture".into()))?;
        let bytes = self.bring_back(image, 8)?;
        let pixels = bytes.as_chunks::<8>().0.iter();
        let pixels = pixels.map(|pixel| {
            let halves = pixel.as_chunks::<2>().0;
            let wide: [f32; 4] = std::array::from_fn(|i| gpu::from_half(halves[i]) / self.held);
            // As `narrow` in shaders/scene.slang
            let of = |by: [f32; 3]| by.iter().zip(wide).map(|(by, wide)| by * wide).sum();
            [
                of([1.660491, -0.587641, -0.072850]),
                of([-0.124550, 1.1329, -0.008349]),
                of([-0.018151, -0.100579, 1.11873]),
                wide[3],
            ]
        });
        Ok((image.extent.width, pixels.collect()))
    }

    /// The bytes of an image in the general layout, `each` for a pixel.
    fn bring_back(&self, image: &Image, each: u64) -> Result<Vec<u8>> {
        let gpu = &self.store.gpu;
        let size = u64::from(image.extent.width) * u64::from(image.extent.height) * each;
        let usage = vk::BufferUsageFlags::TRANSFER_DST;
        let mut back = gpu.buffer("picture back", size, usage, MemoryLocation::GpuToCpu)?;
        gpu.once(|work| {
            let copy = vk::BufferImageCopy::default()
                .image_subresource(LAYERS)
                .image_extent(image.extent.into());
            let general = vk::ImageLayout::GENERAL;
            gpu::full_barrier(&gpu.device, work.commands);
            // SAFETY: the buffer holds the whole picture, and both live until `once` returns.
            unsafe {
                gpu.device.cmd_copy_image_to_buffer(
                    work.commands,
                    image.raw,
                    general,
                    back.raw,
                    &[copy],
                );
            }
            gpu::full_barrier(&gpu.device, work.commands);
            Ok(())
        })?;
        let bytes = back.bytes().map(|bytes| bytes[..size as usize].to_vec());
        gpu.free(back);
        bytes.ok_or_else(|| Error("memory the CPU cannot reach".into()))
    }
}

/// The one layer of a plain colour image.
const LAYERS: vk::ImageSubresourceLayers = vk::ImageSubresourceLayers {
    aspect_mask: vk::ImageAspectFlags::COLOR,
    mip_level: 0,
    base_array_layer: 0,
    layer_count: 1,
};

/// Copies a picture over the target, stretched if the two differ in size.
///
/// # Safety
/// The commands are being recorded, and both images live until the card has run them.
unsafe fn copy_over(
    device: &ash::Device,
    commands: vk::CommandBuffer,
    (picture, width, height): (vk::Image, u32, u32),
    target: Target,
) {
    let corners = |width: u32, height: u32| {
        [vk::Offset3D::default(), vk::Offset3D { x: width as i32, y: height as i32, z: 1 }]
    };
    let blit = vk::ImageBlit::default()
        .src_subresource(LAYERS)
        .src_offsets(corners(width, height))
        .dst_subresource(LAYERS)
        .dst_offsets(corners(target.width, target.height));
    let same = (width, height) == (target.width, target.height);
    let filter = if same { vk::Filter::NEAREST } else { vk::Filter::LINEAR };
    let general = vk::ImageLayout::GENERAL;
    // SAFETY: by the caller's word.
    unsafe {
        device.cmd_blit_image(commands, picture, general, target.image, general, &[blit], filter);
    }
}

impl Slot {
    fn new(gpu: &Gpu, set: vk::DescriptorSet) -> Result<Self> {
        let device = &gpu.device;
        // SAFETY: made from the live device, freed with the renderer.
        unsafe {
            let family = vk::CommandPoolCreateInfo::default().queue_family_index(gpu.family);
            let pool = device.create_command_pool(&family, None)?;
            let commands =
                vk::CommandBufferAllocateInfo::default().command_pool(pool).command_buffer_count(1);
            let commands = device.allocate_command_buffers(&commands)?[0];
            let clock = Clock::new(gpu)?;
            let size = (OPTICS_AT + sight::SIZE) as u64;
            let usage = vk::BufferUsageFlags::STORAGE_BUFFER;
            let numbers = gpu.buffer("frame", size, usage, MemoryLocation::CpuToGpu)?;
            let usage = vk::BufferUsageFlags::TRANSFER_DST;
            let metered = gpu.buffer("metered", METERED_SIZE, usage, MemoryLocation::GpuToCpu)?;
            let looked = gpu.buffer("looked", LOOKED, usage, MemoryLocation::GpuToCpu)?;
            let size = (air::ROWS * air::COLUMNS * air::EACH * 4) as u64;
            let usage = vk::BufferUsageFlags::STORAGE_BUFFER;
            let air = gpu.buffer("air", size, usage, MemoryLocation::CpuToGpu)?;
            Ok(Slot {
                pool,
                commands,
                set,
                numbers,
                clock,
                top: Top::default(),
                moving: Moving::default(),
                lamps: Lamps::default(),
                held: Held::default(),
                frame: 0,
                metered,
                shiners: Buffer::default(),
                glares: Buffer::default(),
                look: None,
                sampled_pixels: 0,
                looked,
                looking: false,
                thought: 0,
                air,
                air_made: None,
            })
        }
    }
}

impl Drop for Renderer {
    fn drop(&mut self) {
        if self.frame != 0 && self.wait(self.frame).is_err() {
            // What the card may still use is never freed; a card that hangs is beyond tidying
            std::mem::forget(self.store.clone());
            return;
        }
        self.show(None);
        self.maps.retire(&mut self.leaving);
        self.glows.retire(&mut self.leaving);
        self.closed.retire(&mut self.leaving);
        self.leaving.images.extend(self.picture.take());
        self.leaving.images.append(&mut self.screen);
        if let Some(traced) = self.traced.take() {
            traced.retire(&mut self.leaving);
        }
        self.leaving.images.extend(self.clean.take().map(|(clean, _)| clean));
        if let Some(crossing) = self.crossing.take() {
            crossing.retire(&self.store.gpu, &mut self.leaving);
        }
        if let Some(blurs) = self.blurs.take() {
            self.leaving.buffers.extend([blurs.blurred, blurs.tiles]);
        }
        let store = self.store.clone();
        let gpu = &store.gpu;
        store.free(&mut self.leaving);
        for mut slot in self.slots.drain(..) {
            slot.top.retire(&mut slot.held);
            slot.moving.retire(&mut slot.held);
            slot.held.buffers.extend([
                slot.numbers,
                slot.metered,
                slot.shiners,
                slot.glares,
                slot.looked,
                slot.air,
            ]);
            slot.held.buffers.extend(slot.lamps.retire());
            store.free(&mut slot.held);
            // SAFETY: the card is done with every frame.
            unsafe {
                gpu.device.destroy_command_pool(slot.pool, None);
            }
            slot.clock.free(gpu);
        }
        gpu.free(std::mem::take(&mut self.finished));
        gpu.free(std::mem::take(&mut self.state));
        gpu.free(std::mem::take(&mut self.meter_counts));
        gpu.free(std::mem::take(&mut self.looked));
        gpu.free(std::mem::take(&mut self.stars));
        let retired = self.cells.retire().into_iter().chain(self.caustics.retire());
        for buffer in retired.chain(self.sight.retire()) {
            gpu.free(buffer);
        }
        // SAFETY: as above; nothing made here is used after this.
        unsafe {
            let device = &gpu.device;
            let kernels = [
                &self.sky,
                &self.sky_sun,
                &self.hand,
                &self.visible,
                &self.primary,
                &self.bounce,
                &self.keep,
                &self.learn,
                &self.shine,
                &self.later,
                &self.mirrored,
                &self.grip,
                &self.fresh,
                &self.temporal,
                &self.moved,
                &self.stabilize,
                &self.light,
                &self.glass_resolve,
                &self.truth,
                &self.glow,
                &self.gather,
                &self.dazzle,
                &self.glare,
                &self.meter,
                &self.spread,
                &self.finish,
            ];
            let kernels = kernels.map(|kernel| kernel.pipeline);
            let others = [self.makers.vertices, self.makers.triangles];
            let all = kernels.into_iter().chain(others).chain(self.caustics.pipelines());
            for pipeline in all.chain(self.sight.pipelines()) {
                device.destroy_pipeline(pipeline, None);
            }
            device.destroy_pipeline_layout(self.layout, None);
            device.destroy_descriptor_pool(self.pool, None);
            device.destroy_descriptor_set_layout(self.set_layout, None);
        }
    }
}

/// Where the stars were last known to be (`stars::among`), the axis the sky turns about, how fast, and when.
type StarSky = ([[f32; 3]; 3], [f32; 3], f32, f64);

/// The stars and their cells on the card, in memory the CPU wrote once: the buffer, and where the cells begin in it.
fn star_table(gpu: &Gpu) -> Result<(Buffer, u64, u64)> {
    // The maps share the read-only sky allocation, uploaded once. See assets/README.md.
    const ALBEDO: &[u8; 2048 * 1024] = include_bytes!("../assets/lroc_2k.r8");
    const HEIGHT: &[u8; 1440 * 720 * 2] = include_bytes!("../assets/lola_4.r16");
    let all = stars::stars();
    let list: Vec<f32> = all
        .stars
        .iter()
        .flat_map(|star| star.way.into_iter().chain([star.unused]).chain(star.light))
        .collect();
    let (first, then): (&[u8], &[u8]) =
        (bytemuck::cast_slice(&list), bytemuck::cast_slice(&all.cells));
    let usage = vk::BufferUsageFlags::STORAGE_BUFFER;
    let moon = (first.len() + then.len()).next_multiple_of(16);
    let size = (moon + ALBEDO.len() + HEIGHT.len()) as u64;
    let mut buffer = gpu.buffer("stars", size, usage, MemoryLocation::CpuToGpu)?;
    let address = buffer.address;
    match buffer.bytes() {
        Some(to) => {
            to[..first.len()].copy_from_slice(first);
            to[first.len()..first.len() + then.len()].copy_from_slice(then);
            to[moon..moon + ALBEDO.len()].copy_from_slice(ALBEDO);
            to[moon + ALBEDO.len()..].copy_from_slice(HEIGHT);
        }
        None => return Err(Error("memory the CPU cannot reach".into())),
    }
    Ok((buffer, address + first.len() as u64, address + moon as u64))
}

/// `way` turned by `angle` about `axis` by the right hand (Rodrigues).
fn turned(way: [f32; 3], axis: [f32; 3], angle: f32) -> [f32; 3] {
    let (sin, cos) = angle.sin_cos();
    let along = (0..3).map(|i| way[i] * axis[i]).sum::<f32>();
    let across = cross3(axis, way);
    std::array::from_fn(|i| way[i] * cos + across[i] * sin + axis[i] * along * (1.0 - cos))
}

fn cross3(a: [f32; 3], b: [f32; 3]) -> [f32; 3] {
    [a[1] * b[2] - a[2] * b[1], a[2] * b[0] - a[0] * b[2], a[0] * b[1] - a[1] * b[0]]
}

fn normalized(a: [f32; 3]) -> [f32; 3] {
    let length = (0..3).map(|i| a[i] * a[i]).sum::<f32>().sqrt();
    if length > 1e-6 { a.map(|x| x / length) } else { [1.0, 0.0, 0.0] }
}
