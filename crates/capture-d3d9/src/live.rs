//! Specter at work in a game: where in the game's frame its picture goes, and the thread that gets scenes ready.

use crate::catch::{CONSTANTS, Call, Catcher, Haul, PIXEL_CONSTANTS, Seen, Textures};
use crate::com::{self, ADD_REF, Com, Guid, QUERY_INTERFACE, SURFACE_GET_DESC, Unary};
use crate::mean::Part;
use crate::scene::Scene;
use crate::sky::Sky;
use crate::spent::{self, On};
use crate::{dxvk, trace};
use ash::vk;
use specter_core::carried::Carried;
use specter_core::display::{self, Display};
use specter_core::game::{Drawing, Game};
use specter_core::known::Known;
use specter_core::say;
use specter_core::scene::Lamp;
use specter_core::view;
use specter_render::screen::{Tables, Viewing};
use specter_render::{Captured, Gpu, Options, QueueLock, Renderer, Shot, Target, View};
use std::ffi::c_void;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Arc, Mutex, Weak};
use std::thread::JoinHandle;

// Places in the function tables of Direct3D 9's objects, as Microsoft's d3d9.h orders them
const DEVICE_GET_CREATION_PARAMETERS: usize = 9;
const DEVICE_GET_SWAP_CHAIN: usize = 14;
const DEVICE_GET_BACK_BUFFER: usize = 18;
const DEVICE_CREATE_RENDER_TARGET: usize = 28;
const SWAP_CHAIN_GET_PRESENT_PARAMETERS: usize = 9;

// And in DXVK's ID3D9VkInteropDevice
const GET_SUBMISSION_QUEUE: usize = 4;
const FLUSH_RENDERING_COMMANDS: usize = 6;
const LOCK_SUBMISSION_QUEUE: usize = 7;
const RELEASE_SUBMISSION_QUEUE: usize = 8;

const A8R8G8B8: u32 = 21;

const INTEROP_DEVICE: Guid =
    Guid(0x2eaa4b89, 0x0107, 0x4bdb, [0x87, 0xf7, 0x0f, 0x54, 0x1c, 0x49, 0x3c, 0xe0]);

/// Small replies from DXVK. The game must never wait for the renderer's
/// GPU fence or neural passes just to read these.
#[derive(Default)]
struct Replies {
    again: Vec<u32>,
    times: Option<(u32, Vec<(&'static str, f32)>)>,
}

/// What the game's thread, DXVK's and the loading one share.
struct Shared {
    renderer: Mutex<Option<Renderer>>,
    replies: Mutex<Replies>,
    /// The scene on the card is the one the game is in.
    ready: AtomicBool,
    /// What the renderer should have kept from earlier frames it does not have.
    lost: AtomicBool,
    /// The game has drawn its world since the last place was asked for, and had to show it as it was.
    waits: AtomicBool,
    /// The renderer sends its pictures to the card in two halves (`Renderer::halves`).
    halves: AtomicBool,
    /// What is in it, for telling it from all else the game draws.
    known: Mutex<Option<(String, Arc<Known>)>>,
    /// Nothing is known about the game, so there is no scene but what it draws.
    stranger: bool,
}

impl Shared {
    fn with<T>(&self, act: impl FnOnce(&mut Renderer) -> T) -> Option<T> {
        self.renderer.lock().ok()?.as_mut().map(act)
    }
}

/// Which part of a surface goes to which part of another, all of it without one.
#[derive(Clone, Copy, Default)]
pub struct Stretch {
    pub from: Option<[i32; 4]>,
    pub to: Option<[i32; 4]>,
    pub filter: u32,
}

/// What Specter follows of one Direct3D 9 device.
pub struct Live {
    device: Com,
    interop: Com,
    game: Option<Arc<dyn Game>>,
    catcher: Catcher,
    sky: Sky,
    known: Option<Arc<Known>>,
    /// This frame is one Specter draws.
    on: bool,
    /// The back buffer, by address only, and its size.
    back: usize,
    size: (u32, u32),
    /// What is drawn to now, by address only.
    target: usize,
    /// Everywhere in it.
    whole: bool,
    /// Before everything that is drawn at the usual depths.
    in_front: bool,
    character_pass: bool,
    crystal: Option<specter_core::glass::Crystal>,
    /// Behind it all, as a sky.
    at_back: bool,
    /// Whether the game was seen setting things with state blocks.
    applied: bool,
    /// And the texture it is, or itself.
    target_whole: usize,
    /// Whether what is drawn to is the size of the picture shown.
    target_full: bool,
    /// Where the world is drawn into a picture of its own first.
    scene: Scene,
    textures: Textures,
    /// Textures holding a copy of this frame's picture, or something made from one.
    copies: Vec<usize>,
    /// Surfaces this frame's picture was copied to straight from the back buffer, and how.
    straight: Vec<(usize, Stretch)>,
    /// The copies there were when the game wiped a picture of the world, and whether one was drawn back since.
    wiped: Option<(Vec<usize>, bool)>,
    /// This game wipes what it copied to draw the world itself after it, not to bring the copy back.
    starts_over: bool,
    /// The world was drawn with this, and Specter's picture of it is not down yet; and whether by a vertex shader known
    /// to make the picture with it.
    world: Option<([[f32; 4]; 4], bool)>,
    /// The picture is down; what follows is drawn over it.
    down: bool,
    carried: Carried,
    surface: Option<Com>,
    frame: u64,
    /// After how many frames the log says what they took.
    tell_every: u64,
    /// How many things the last picture had that were drawn anew, and how many that are kept.
    drew: (usize, usize),
    /// What became of all that the game drew since the log last said so.
    counted: Counted,
    place: Option<String>,
    incoming: Option<String>,
    requested: Option<String>,
    shared: Arc<Shared>,
    wishes: Option<Sender<Option<String>>>,
    loader: Option<JoinHandle<()>>,
    broken: bool,
    /// The settings as last taken (`specter_settings::generation`).
    tuned: u64,
    /// Specter's picture is wanted: its menu can switch it off, to compare with the game's own.
    wanted: bool,
    /// The menu on numpad 8, and the surface it is drawn on with its size.
    menu: Option<specter_ui::Menu>,
    menu_surface: Option<(Com, (u32, u32))>,
    /// The card's times for parts of a frame, as the log last said them.
    parts: Vec<(&'static str, f32)>,
}

/// One picture on its way through DXVK's command thread.
struct Job {
    shared: Arc<Shared>,
    shot: Shot,
    target: (u32, u32),
    haul: Haul,
    lamps: Vec<Lamp>,
    flickers: Vec<f32>,
    /// How many microseconds the card has had nothing to do, as DXVK counts them; not from a DXVK that does not.
    idle: Option<u64>,
    /// The mouse as the game read it for this frame (specter-present's `frame_input`).
    input: Option<[f64; 2]>,
    /// What the game drew before it is on its way to the card.
    sent: bool,
    zoom: bool,
    clock: Option<specter_core::game::SkyClock>,
    measure: bool,
}

/// DXVK's command thread is at the place in the game's frame where the picture goes.
unsafe extern "system" fn record(
    image: vk::Image,
    captured: *const Captured,
    count: u32,
    job: *mut c_void,
) -> vk::CommandBuffer {
    // SAFETY: `job` is the box handed to DXVK with this function, which it calls once, and there are `count` captured.
    let (job, captured) = unsafe {
        let captured = match count {
            0 => &[][..],
            _ => std::slice::from_raw_parts(captured, count as usize),
        };
        (Box::from_raw(job.cast::<Job>()), captured)
    };
    let drawn = catch_unwind(AssertUnwindSafe(|| {
        let target = Target { image, width: job.target.0, height: job.target.1 };
        let seen = job.haul.drawn(&job.shot.camera, captured).unwrap_or_else(|| {
            say!("{} draws were caught and {count} captured", job.haul.len());
            Seen::nothing()
        });
        job.shared.with(|renderer| {
            // The place may have changed since the game's thread looked
            let some = renderer.has_scene() || job.shared.stranger;
            // Bind inputs to their own frame even if another has been queued.
            renderer.zoom_held = job.zoom;
            renderer.sky_clock = job.clock;
            let seen = specter_render::Game {
                drawn: &seen.drawn,
                keep: &seen.keep,
                kept: &seen.kept,
                gone: &job.haul.gone,
                lasting: seen.lasting.as_deref(),
                sky: seen.sky,
                lamps: &job.lamps,
                flickers: &job.flickers,
                sun: job.haul.sun,
                sent: job.sent,
            };
            if let Some(idle) = job.idle {
                renderer.idle(idle);
            }
            let (camera, input) = (job.shot.camera, job.input);
            let mut keep = |shown, traced| {
                let keep = specter_present::keep_with_zoom(shown, traced, &camera, input, job.zoom)?;
                Some(specter_render::Keep {
                    picture: keep.picture,
                    motion: keep.motion,
                    depth: keep.depth,
                    tags: keep.tags,
                    tag: keep.tag,
                })
            };
            let recorded =
                some.then(|| renderer.record(&job.shot, seen, Some(target), Some(&mut keep)));
            if renderer.lost() {
                job.shared.lost.store(true, Relaxed);
            }
            job.shared.halves.store(renderer.halves(), Relaxed);
            let again = renderer.again();
            let times = job.measure.then(|| renderer.card_times());
            if (!again.is_empty() || times.is_some())
                && let Ok(mut replies) = job.shared.replies.lock()
            {
                replies.again.extend(again);
                if times.is_some() {
                    replies.times = times;
                }
            }
            recorded
        })
    }));
    if !matches!(drawn, Ok(Some(Some(Ok(_))))) {
        job.shared.lost.store(true, Relaxed);
    }
    match drawn {
        Ok(Some(Some(Ok(commands)))) => return commands,
        Ok(Some(Some(Err(error)))) => say!("no picture: {error}"),
        Ok(_) => return vk::CommandBuffer::null(),
        Err(_) => {}
    }
    job.shared.ready.store(false, Relaxed);
    vk::CommandBuffer::null()
}

impl Live {
    /// Starts on a device the game just made.
    ///
    /// # Safety
    /// `device` is a live IDirect3DDevice9 of DXVK's.
    pub unsafe fn new(device: *mut c_void) -> Option<Self> {
        let made = specter_vk::game_device().filter(|made| made.abilities.ray_query)?;
        let device = Com(device);
        // SAFETY: the device is live by the caller's word; its interop face lives in the device itself, so the
        // reference is given back at once and the game's count of references stays its own.
        let (interop, queue, family) = unsafe {
            let interop = device.ask(QUERY_INTERFACE, &INTEROP_DEVICE)?;
            interop.release();
            type Queue = unsafe extern "system" fn(*mut c_void, *mut vk::Queue, *mut u32, *mut u32);
            let (mut queue, mut index, mut family) = (vk::Queue::null(), 0, 0);
            let get = interop.function::<Queue>(GET_SUBMISSION_QUEUE);
            get(interop.0, &mut queue, &mut index, &mut family);
            (interop, queue, family)
        };
        let on_queue = move |slot: usize| {
            // SAFETY: the interop face lives as long as the device, which outlives the renderer.
            Box::new(move || unsafe { interop.function::<Unary<()>>(slot)(interop.0) })
        };
        let lock = QueueLock {
            take: on_queue(LOCK_SUBMISSION_QUEUE),
            give: on_queue(RELEASE_SUBMISSION_QUEUE),
        };
        let card = specter_render::Device {
            instance: made.instance,
            physical: made.physical,
            device: made.device,
            queue,
            family,
            lock,
            loader: made.loader,
            ngx: made.abilities.ngx,
            matrix: made.abilities.cooperative_matrix,
        };
        // SAFETY: the device is live by the caller's word.
        let (window, extent) = unsafe { focus_window(device) };
        specter_present::window(window);
        let menu =
            specter_ui::Menu::new(&card, window).map_err(|error| say!("no menu: {error}")).ok();
        let game = adapter();
        let shared = Arc::new(Shared {
            renderer: Mutex::new(None),
            replies: Mutex::new(Replies::default()),
            ready: AtomicBool::new(false),
            lost: AtomicBool::new(false),
            waits: AtomicBool::new(false),
            halves: AtomicBool::new(false),
            known: Mutex::new(None),
            stranger: game.is_none(),
        });
        {
            let shared = Arc::downgrade(&shared);
            let work = move || follow_screen(&shared, window);
            std::thread::Builder::new().name("specter screen".into()).spawn(work).ok()?;
        }
        let (wishes, wished) = channel();
        // A launcher may already know the next world. Prepare it while the
        // game loads, but never render it until the game confirms the name.
        let incoming = std::env::var("SPECTER_PRELOAD_WORLD").ok()
            .filter(|s| game.is_some() && !s.is_empty());
        if let Some(place) = incoming.clone() {
            let _ = wishes.send(Some(place));
        }
        let loader = {
            let (shared, game) = (shared.clone(), game.clone());
            let work = move || {
                if let Err(error) = load(&shared, game.as_deref(), card, extent, &wished) {
                    say!("no path tracing: {error}");
                }
            };
            std::thread::Builder::new().name("specter loading".into()).spawn(work).ok()?
        };
        let mut live = Live {
            device,
            interop,
            catcher: Catcher::new(device, game.as_deref().map(|game| game.constants())),
            sky: Sky::new(device),
            known: None,
            on: false,
            game,
            back: 0,
            size: (0, 0),
            target: 0,
            whole: true,
            in_front: false,
            character_pass: false,
            crystal: None,
            at_back: false,
            applied: false,
            target_whole: 0,
            target_full: true,
            scene: Scene::default(),
            textures: Textures::default(),
            copies: Vec::new(),
            straight: Vec::new(),
            wiped: None,
            starts_over: false,
            world: None,
            down: false,
            carried: Carried::default(),
            surface: None,
            frame: 0,
            tell_every: if std::env::var_os("SPECTER_TIMES").is_some() { 64 } else { 2048 },
            drew: (0, 0),
            counted: Counted::default(),
            place: None,
            requested: incoming.clone(),
            incoming,
            shared,
            wishes: Some(wishes),
            loader: Some(loader),
            broken: false,
            tuned: specter_settings::generation(),
            wanted: wanted(),
            menu,
            menu_surface: None,
            parts: Vec::new(),
        };
        live.after_reset();
        // Kept, so that the device cannot go before everything made on it
        // SAFETY: the device is live.
        unsafe { live.device.function::<Unary<u32>>(ADD_REF)(live.device.0) };
        Some(live)
    }

    pub fn is_of(&self, device: *mut c_void) -> bool {
        self.device.0 == device
    }

    pub fn device(&self) -> *mut c_void {
        self.device.0
    }

    /// The references Specter itself keeps the device alive with.
    pub fn references(&self) -> u32 {
        1 + u32::from(self.surface.is_some())
            + u32::from(self.menu_surface.is_some())
            + self.sky.references()
            + self.catcher.references()
    }

    /// The device is about to be reset: nothing in its own memory may be left.
    pub fn before_reset(&mut self) {
        if let Some(surface) = self.surface.take() {
            // SAFETY: the surface was made here, and its one reference kept.
            unsafe { surface.release() };
        }
        if let Some((surface, _)) = self.menu_surface.take() {
            // SAFETY: as above.
            unsafe { surface.release() };
        }
        self.sky.release();
        self.finish();
        self.catcher.release();
    }

    /// Waits until everything asked of the card so far is done.
    fn finish(&self) {
        // SAFETY: the device is live, and this face of it lives in it.
        unsafe { self.interop.function::<Unary<()>>(FLUSH_RENDERING_COMMANDS)(self.interop.0) };
        if let Some(Err(error)) = self.shared.with(|renderer| renderer.finish()) {
            say!("{error}");
        }
    }

    /// The device is as new.
    pub fn after_reset(&mut self) {
        type GetBackBuffer =
            unsafe extern "system" fn(*mut c_void, u32, u32, u32, *mut *mut c_void) -> i32;
        type GetDesc = unsafe extern "system" fn(*mut c_void, *mut [u32; 8]) -> i32;
        let mut back = std::ptr::null_mut();
        // SAFETY: the device is live; the back buffer belongs to it, so its address stays good without a reference.
        unsafe {
            let get = self.device.function::<GetBackBuffer>(DEVICE_GET_BACK_BUFFER);
            if get(self.device.0, 0, 0, 0, &mut back) < 0 || back.is_null() {
                self.back = 0;
                return;
            }
            let mut found = [0u32; 8];
            Com(back).function::<GetDesc>(SURFACE_GET_DESC)(back, &mut found);
            Com(back).release();
            self.size = (found[6], found[7]);
        }
        self.back = back as usize;
        self.target = self.back;
        self.target_full = true;
        self.whole = true;
        self.character_pass = false;
        self.crystal = None;
        self.in_front = false;
        self.at_back = false;
        self.world = None;
        self.copies.clear();
        self.straight.clear();
        self.wiped = None;
        self.textures = Textures::default();
        self.scene = Scene::default();
        self.catcher.reset();
    }

    /// Vertex shader constants change.
    ///
    /// # Safety
    /// `values` is the address of `count` times four numbers.
    pub unsafe fn constants(&mut self, first: u32, values: *const [f32; 4], count: u32) {
        // SAFETY: by the caller's word.
        unsafe { self.catcher.constants(first, values, count) };
    }

    /// Pixel shader constants change.
    ///
    /// # Safety
    /// `values` is the address of `count` times four numbers.
    pub unsafe fn pixel_constants(&mut self, first: u32, values: *const [f32; 4], count: u32) {
        // SAFETY: by the caller's word.
        unsafe { self.catcher.pixel_constants(first, values, count) };
    }

    /// The game made a shader.
    ///
    /// # Safety
    /// `code` is the address of a whole shader.
    pub unsafe fn made_shader(&mut self, shader: *mut c_void, code: *const u32) {
        // SAFETY: by the caller's word.
        unsafe { self.catcher.made_shader(shader as usize, code) };
    }

    pub fn vertex_shader(&mut self, shader: *mut c_void) {
        self.catcher.vertex_shader(shader as usize);
    }

    pub fn pixel_shader(&mut self, shader: *mut c_void) {
        self.catcher.pixel_shader(shader as usize);
    }

    pub fn stream(&mut self, number: u32, buffer: *mut c_void, offset: u32, stride: u32) {
        self.catcher.stream(number, buffer, offset, stride);
    }

    pub fn indices(&mut self, buffer: *mut c_void) {
        self.catcher.indices(buffer);
    }

    /// The game set many things at once with a state block, or made one: Direct3D sets what a block holds without the
    /// functions Specter is told of, and tells of what goes into a block as if it were set. So all that Specter
    /// follows is read back from the device.
    pub fn applied(&mut self) {
        // Those after the last are no render states
        const STATES: std::ops::RangeInclusive<u32> = 7..=209;
        // ADDRESSU, ADDRESSV
        const ADDRESSES: [u32; 2] = [1, 2];
        if !self.applied {
            say!("the game sets things with state blocks too; Specter reads them back after each");
            self.applied = true;
        }
        self.counted.blocks += 1;
        let device = self.device;
        // (what the block changed, for traces: they do not see it set)
        let mut changed = String::new();
        // SAFETY: the device is live, and these only read what is set on it.
        unsafe {
            for state in STATES {
                // (only Specter's own following: what a known game says with states it says with its own calls)
                if let Some(value) = device.state_if(state)
                    && self.catcher.state(state, value)
                {
                    let _ =
                        std::fmt::Write::write_fmt(&mut changed, format_args!(" {state}={value}"));
                }
            }
            trace::note(|| format!("state block, render states changed:{changed}"));
            for stage in 0..self.textures.bound.len() as u32 {
                self.texture(stage, device.texture(stage));
                for state in ADDRESSES {
                    self.sampler_state(stage, state, device.sampler_state(stage, state));
                }
            }
            let mut rows = [[0.0; 4]; CONSTANTS];
            device.vertex_constants(&mut rows);
            self.constants(0, rows.as_ptr(), CONSTANTS as u32);
            let mut rows = [[0.0; 4]; PIXEL_CONSTANTS];
            device.pixel_constants(&mut rows);
            self.pixel_constants(0, rows.as_ptr(), PIXEL_CONSTANTS as u32);
            self.vertex_shader(device.vertex_shader());
            self.pixel_shader(device.pixel_shader());
            let (buffer, offset, stride) = device.stream(0);
            self.stream(0, buffer, offset, stride);
            self.indices(device.indices());
            let viewport = device.viewport();
            self.viewport(viewport.area, viewport.depth);
        }
    }

    pub fn render_target(&mut self, index: u32, surface: *mut c_void) {
        if index == 0 {
            self.target = surface as usize;
            // Direct3D 9 opens the viewport to the whole of a new target
            self.whole = true;
            self.character_pass = false;
            self.crystal = None;
            self.in_front = false;
            self.at_back = false;
            // (only games nothing is known of need it, to tell the eye's camera from a light's)
            let stranger = self.game.is_none();
            self.target_full = self.target == self.back
                || (stranger && self.size_of(self.target) == Some(self.size));
            if self.target != self.back && self.target != 0 {
                self.target_whole = Self::whole_of(self.target);
                self.textures.painted.insert(self.target_whole);
            }
            if stranger {
                self.scene.target(self.target, self.whole_to());
            }
        }
    }

    /// The whole of what is drawn to now, as what is made from it knows it.
    fn whole_to(&self) -> usize {
        if self.target == self.back { self.back } else { self.target_whole }
    }

    pub fn viewport(&mut self, area: [u32; 4], depth: [f32; 2]) {
        self.whole = area == [0, 0, self.size.0, self.size.1];
        // (some games leave out the last column or row of the picture by rounding: theirs is the whole picture too)
        if self.game.is_none() {
            let [x, y, width, height] = area;
            let near = |a: u32, b: u32| a.abs_diff(b) <= 1;
            self.whole = x == 0 && y == 0 && near(width, self.size.0) && near(height, self.size.1);
        }
        // (a narrow range of depths at the front has things over everything, as what is held; at the back, under it all)
        let narrow = depth[1] - depth[0] <= 0.5;
        self.character_pass = self.game.as_ref().is_some_and(|game| game.character_pass(depth));
        self.crystal = self.game.as_ref().and_then(|game| game.crystal(depth));
        self.in_front = narrow && depth[0] < 0.5;
        self.at_back = narrow && depth[0] >= 0.5;
    }

    pub fn clip_plane(&mut self, index: u32, plane: [f32; 4]) {
        self.catcher.clip_plane(index, plane);
    }

    /// True where it is nothing to Direct3D.
    pub fn render_state(&mut self, state: u32, value: u32) -> bool {
        self.catcher.state(state, value);
        self.game.as_ref().is_some_and(|game| game.notes(state, value))
    }

    pub fn texture(&mut self, stage: u32, texture: *mut c_void) {
        if let Some(bound) = self.textures.bound.get_mut(stage as usize) {
            *bound = texture as usize;
        }
    }

    /// The game hands a texture's pictures from its own memory over to one on the card, or with `part` one picture to a
    /// surface on the card: the area of it, and where that goes, if not all of it.
    pub fn handed(&mut self, from: *mut c_void, to: *mut c_void, part: Option<Part>) {
        // SAFETY: textures, or surfaces, the game hands to Direct3D just now.
        unsafe { self.catcher.handed(from as usize, to as usize, part) };
    }

    pub fn sampler_state(&mut self, sampler: u32, state: u32, value: u32) {
        // ADDRESSU 1, ADDRESSV 2
        if let Some(addresses) = self.textures.addresses.get_mut(sampler as usize)
            && let Some(address) = addresses.get_mut((state as usize).wrapping_sub(1))
        {
            *address = value;
        }
    }

    /// How big a surface the game just handed over is.
    fn size_of(&self, surface: usize) -> Option<(u32, u32)> {
        type GetDesc = unsafe extern "system" fn(*mut c_void, *mut [u32; 8]) -> i32;
        if surface == 0 {
            return None;
        }
        let mut found = [0u32; 8];
        // SAFETY: the surface is one the game handed to Direct3D just now.
        let done = unsafe {
            Com(surface as *mut c_void).function::<GetDesc>(SURFACE_GET_DESC)(
                surface as *mut c_void,
                &mut found,
            )
        };
        (done >= 0).then_some((found[6], found[7]))
    }

    /// What a surface the game just handed over is part of: its texture, or itself.
    fn whole_of(surface: usize) -> usize {
        // SAFETY: the surface is one the game handed to Direct3D just now.
        unsafe { com::whole_of(surface) }
    }

    fn copied(&self, texture: usize) -> bool {
        texture != 0 && self.copies.contains(&texture)
    }

    /// Whether what is drawn now shows colours of a copy of the picture.
    fn shows_copy(&mut self) -> bool {
        let Self { textures, copies, catcher, .. } = self;
        let mut bound = textures.bound.iter().enumerate();
        bound.any(|(stage, at)| *at != 0 && copies.contains(at) && catcher.shows(stage))
    }

    fn mark(&mut self, surface: usize) {
        let whole = Self::whole_of(surface);
        if !self.copies.contains(&whole) {
            self.copies.push(whole);
        }
    }

    /// The game copies part of one surface to part of another.
    pub fn copy(&mut self, from: *mut c_void, to: *mut c_void, how: Stretch) {
        let (from, to) = (from as usize, to as usize);
        if from == 0 || to == 0 {
            return;
        }
        if self.game.is_none() {
            let whole = |surface: usize| {
                if surface == self.back { surface } else { Self::whole_of(surface) }
            };
            self.scene.made(whole(from), whole(to));
        }
        if to == self.back {
            return;
        }
        if from == self.back {
            self.straight.retain(|(made, _)| *made != to);
            self.straight.push((to, how));
            self.mark(to);
        } else if !self.copies.is_empty() && self.copied(Self::whole_of(from)) {
            self.mark(to);
        }
    }

    /// The game is about to read a surface back into its own memory, to save the picture or look at it.
    pub fn read(&mut self, from: *mut c_void) {
        if self.down || self.back == 0 {
            return;
        }
        // (or a copy of it, made before Specter's picture was in it)
        if from as usize == self.back || self.straight.iter().any(|(to, _)| *to == from as usize) {
            self.put_down();
        }
    }

    /// The game is about to wipe all colours of what it draws to. A picture of the world it has a copy of is to come back
    /// from there: between the two it draws an effect, such as the glow around a thing that is held. So the picture has
    /// to be whole by now, and in the copies too.
    /// The game wiped the whole of what it draws into with `color`. Where that is the picture its world goes into, before
    /// the world, it is what shows where nothing is drawn. Of a game nothing is known of.
    pub fn cleared(&mut self, color: u32) {
        let world = match self.scene.whole() {
            Some(_) => self.scene.is(self.target),
            None => self.target == self.back,
        };
        if self.game.is_none() && self.whole && self.world.is_none() && world {
            self.sky.wiped(color);
            trace::note(|| format!("wiped with {color:#010x}: behind the world"));
        }
    }

    pub fn wipe(&mut self) {
        if self.target != self.back || !self.whole || self.down || self.world.is_none() {
            return;
        }
        if self.straight.is_empty() {
            return;
        }
        self.wiped = Some((self.copies.clone(), false));
        if self.starts_over {
            self.catcher.forget();
            self.world = None;
            return;
        }
        self.put_down();
    }

    /// # Safety
    /// Both are live surfaces of the device's, and the copy is one Direct3D 9 allows.
    unsafe fn stretch(&self, from: usize, to: usize, how: Stretch) -> i32 {
        const STRETCH_RECT: usize = 34;
        type StretchRect = unsafe extern "system" fn(
            *mut c_void,
            *mut c_void,
            *const [i32; 4],
            *mut c_void,
            *const [i32; 4],
            u32,
        ) -> i32;
        let part = |area: &Option<[i32; 4]>| area.as_ref().map_or(std::ptr::null(), |area| area);
        // SAFETY: by the caller's word. Called from here, it is let through unseen.
        unsafe {
            self.device.function::<StretchRect>(STRETCH_RECT)(
                self.device.0,
                from as *mut c_void,
                part(&how.from),
                to as *mut c_void,
                part(&how.to),
                how.filter,
            )
        }
    }

    /// The game is about to draw something. Without a call, it is from memory of its own. True where the draw is for
    /// nothing: Specter's picture will hide it.
    pub fn draw(&mut self, call: Option<Call>) -> bool {
        // (what has no colours is drawn to ask how much of it can be seen, and the game waits for the answer; or for how
        // far things are, as from the sun for its shadows)
        if (!self.catcher.colors() && !self.character_pass) || self.back == 0 {
            if self.back != 0 && self.target != self.back && !self.scene.is(self.target) {
                self.catcher.depths(call.as_ref());
            }
            return false;
        }
        self.counted.all += 1;
        self.catcher.solve(self.target_full);
        if let Some(call) = &call {
            self.catcher.placed(call);
        }
        if self.game.is_none() {
            let to = self.whole_to();
            for at in self.textures.bound.iter().filter(|at| **at != 0) {
                self.scene.made(*at, to);
            }
            if self.target_full && self.catcher.perspective() {
                self.scene.seen(self.target, self.catcher.adds());
            }
        }
        let mut bound = self.textures.bound.iter();
        let from_copy = !self.copies.is_empty() && bound.any(|at| self.copied(*at));
        // (a picture the world is drawn into first is taken from as the back buffer is)
        let into_scene = self.scene.is(self.target);
        if self.target != self.back && !into_scene {
            self.counted.elsewhere += 1;
            // (shadows may be drawn as colours too: how far, from the sun, as one colour or spread over four)
            if self.catcher.keeps_depth() {
                self.catcher.depths(call.as_ref());
            }
            if from_copy {
                self.mark(self.target);
            }
            if self.on {
                spent::timed(On::Elsewhere, || {
                    self.textures.seen(self.target_whole, &self.catcher.matrix());
                    self.catcher.painted(&mut self.textures, self.target_whole);
                });
            }
            return false;
        }
        let matrix = self.catcher.matrix();
        if matrix[3][..3] == [0.0; 3] {
            self.counted.flat += 1;
            // (flat things there are the game's own light over its world, not its panels)
            if into_scene {
                return false;
            }
            if let Some((copies, back)) = &mut self.wiped {
                *back |= self.textures.bound.iter().any(|at| *at != 0 && copies.contains(at));
            }
            if !from_copy && !self.down {
                // The first flat thing after the world that is not made of the picture itself: the game's panels begin
                self.put_down();
            }
            return false;
        }
        if !self.whole || self.down {
            return false;
        }
        // (one not known to may only spread a picture over the screen, with what another left in its constants)
        let known = self.game.is_some() || self.catcher.perspective();
        if !self.in_front
            && !view::in_eye(&matrix)
            && (known || !self.world.is_some_and(|(_, known)| known))
        {
            self.world = Some((matrix, known));
        }
        if let Some(call) = call
            && self.on
        {
            // (what is drawn behind it all may mix with what is there, as clouds with the sky; what shows a copy of the
            // picture shows what lies behind it instead, and is caught as that or left out)
            let shows_copy = from_copy && self.shows_copy();
            // An attachment deliberately disables depth writes. That alone
            // would send it to the sky pass before it can join the character.
            if !self.character_pass && (self.catcher.behind() || self.at_back) && !self.in_front && !shows_copy {
                spent::timed(On::Sky, || self.draw_sky(&call, &matrix));
                return self.on;
            }
            let drawing = if self.character_pass {
                Drawing::Own
            } else {
                self.game.as_ref().map_or(Drawing::Usual, |game| game.drawing())
            };
            if drawing == Drawing::Lasting {
                self.catcher.renew();
            }
            let copied = self.textures.bound.iter().map(|at| self.copied(*at));
            let copied = copied
                .enumerate()
                .fold(0, |bits, (stage, copied)| bits | u32::from(copied) << stage);
            self.textures.copied = copied;
            self.textures.frame_size = self.size;
            let known = self.known.as_deref();
            let caught = spent::timed(On::Catching, || {
                self.catcher.catch(&call, known, &self.textures, self.in_front, drawing, self.crystal)
            });
            match caught {
                Ok(true) => {
                    self.counted.caught += 1;
                    trace::note(|| format!("caught {drawing:?}"));
                }
                Ok(false) => trace::note(|| format!("left out {drawing:?}")),
                Err(what) => {
                    say!("{what}");
                    (self.broken, self.on) = (true, false);
                }
            }
        }
        self.on
    }

    fn draw_sky(&mut self, call: &Call, matrix: &[[f32; 4]; 4]) {
        let levels = self.catcher.levels();
        let constants = self.catcher.vertex_constants();
        // SAFETY: this is one of the game's draws, and goes to the live back buffer.
        let combined = self.catcher.combined_world();
        let drawn =
            unsafe { self.sky.draw(call, self.target, constants, matrix, combined, levels) };
        match drawn {
            Ok(()) => trace::note(|| "the sky".into()),
            Err(what) => {
                say!("no sky: {what}");
                (self.broken, self.on) = (true, false);
            }
        }
    }

    /// The game shows its frame.
    pub fn present(&mut self) {
        const LOOK_EVERY: u64 = 4;
        if self.target == self.back && !self.down {
            self.put_down();
        }
        // Over all the game drew, its panels too
        self.draw_menu();
        if let Some((_, back)) = self.wiped.take() {
            self.starts_over = !back;
        }
        self.world = None;
        self.down = false;
        self.copies.clear();
        self.straight.clear();
        self.catcher.next();
        if self.game.is_none() {
            self.scene.next(self.back);
        }
        // What is made from the world's own picture is made of the picture as much as copies of the back buffer are
        if let Some(whole) = self.scene.whole() {
            self.copies.push(whole);
        }
        if self.shared.lost.swap(false, Relaxed) {
            self.catcher.start_over();
        }
        self.sky.next();
        self.textures.next();
        if self.frame.is_multiple_of(LOOK_EVERY)
            && let Some(game) = &self.game
        {
            let place = game.place();
            if place != self.place {
                self.sky.forget();
                self.catcher.start_over();
                self.known = None;
                if place.is_some() {
                    say!("world joined: {}", place.as_deref().unwrap_or_default());
                }
                self.place = place;
            }
            if self.place.is_some() {
                self.incoming = None;
            }
            let request = self.place.clone().or_else(|| game.loading_place()).or_else(|| self.incoming.clone());
            if request != self.requested {
                self.shared.ready.store(false, Relaxed);
                if let Some(wishes) = &self.wishes {
                    let _ = wishes.send(request.clone());
                }
                self.requested = request;
            }
        }
        let tuned = specter_settings::generation();
        if tuned != self.tuned {
            self.tuned = tuned;
            let wanted = wanted();
            if wanted && !self.wanted {
                // (what was caught before it was switched off is of another time)
                self.catcher.start_over();
            }
            self.wanted = wanted;
            let options = Options::chosen();
            self.shared.with(|renderer| renderer.retune(options));
        }
        self.on = !self.broken && self.wanted && self.shared.ready.load(Relaxed);
        if let Some(game) = &self.game {
            if self.on {
                let current = self.shared.known.lock().ok().and_then(|known| {
                    let (name, scene) = known.as_ref()?;
                    (Some(name) == self.place.as_ref()).then(|| scene.clone())
                });
                self.on = current.is_some();
                self.known = current;
            }
            game.follow(self.on);
        }
        self.counted.frames += 1;
        if self.frame % self.tell_every == self.tell_every - 1 {
            let frames = self.counted.frames;
            say!("{}", std::mem::take(&mut self.counted));
            if let Some(spent) = spent::told(u64::from(frames)) {
                say!("{spent}");
            }
        }
        let report = self.shared.replies.lock().ok().and_then(|mut r| r.times.take());
        if let Some((frames, parts)) = report
            && frames > 0
        {
            let shown = parts.clone();
            let all: f32 = parts.iter().map(|(_, time)| time).sum();
            let parts: Vec<_> =
                parts.iter().map(|(name, time)| format!("{name} {time:.3}")).collect();
            let (moving, kept) = self.drew;
            say!("on the card: {all:.3} ms over {frames} frames: {}", parts.join(", "));
            self.parts = shown;
            say!("things in the last picture: {moving} drawn anew, {kept} kept");
            // (for tests: how the paths from the sun went in the last frame; reading it back waits for the card)
            if std::env::var_os("SPECTER_CAUSTIC_COUNTS").is_some()
                && let Some(Ok([sent, laid, cells, lost, squares, explored])) =
                    self.shared.with(|renderer| renderer.caustic_counts())
            {
                say!(
                    "caustics: {sent} tiles sent paths ({squares} squares many, {explored} one), {laid} laid \
                     light down, {cells} patches, {lost} found no room"
                );
            }
        }
        self.frame += 1;
    }

    /// Puts Specter's picture over the game's, if the world was drawn since the last time.
    fn put_down(&mut self) {
        spent::timed(On::Picture, || self.laying());
    }

    fn laying(&mut self) {
        let seen = self.game.as_ref().filter(|_| self.on).and_then(|game| game.view());
        // (what was drawn last may have been the surroundings, with a camera of their own)
        let Some(matrix) = seen.or(self.world.map(|(matrix, _)| matrix)) else { return };
        self.down = true;
        if !self.on {
            // (switched off in the menu, the game's own picture is not a wait)
            self.shared.waits.store(self.wanted, Relaxed);
            return;
        }
        let Some(camera) = view::camera(&matrix) else { return };
        let (width, height) = self.size;
        let shot = Shot { camera, width, height, view: View::Color };
        // SAFETY: at one of the game's calls, and the target is the live one it draws into.
        if let Err(what) = unsafe { self.sky.backdrop(self.target) } {
            say!("nothing behind it all: {what}");
        }
        if let Some(sky) = self.sky.texture() {
            match self.catcher.catch_sky(sky) {
                Ok(()) => trace::note(|| "behind it all: the sky's pictures".into()),
                Err(what) => say!("{what}"),
            }
        }
        // (kept things the renderer has since found to be made otherwise: they go with this haul, and come anew)
        let zoom = specter_ui::input::zoom_held();
        let clock = self.game.as_ref().zip(self.place.as_deref())
            .and_then(|(game, place)| game.sky_clock(place));
        let receive_at = spent::hitch_clock();
        let again = self.shared.replies.lock().ok().map(|mut r| std::mem::take(&mut r.again));
        if let Some(again) = again {
            self.catcher.again(&again);
        }
        spent::handoff(receive_at, 0);
        let catch_at = spent::hitch_clock();
        let haul = self.catcher.haul();
        spent::handoff(catch_at, 1);
        self.drew = (haul.len(), haul.resting());
        trace::note(|| format!("Specter's picture, with {} caught, from {camera:?}", haul.len()));
        let send_at = spent::hitch_clock();
        if let Err(what) = self.draw_over(shot, haul, zoom, clock) {
            say!("Specter's picture cannot be put into the game's: {what}");
            self.broken = true;
            return;
        }
        spent::handoff(send_at, 2);
        // The copies the game made of its picture before Specter's was in it are made again: what reads them later, as
        // its panels do that show what is behind them, sees Specter's picture, not what was there before it
        for (to, how) in &self.straight {
            // SAFETY: the same copies the game made this frame, between the same live surfaces.
            unsafe { self.stretch(self.back, *to, *how) };
        }
    }

    /// The menu, if it is open: what it lies on goes through a surface of its own, so that the back buffer's format
    /// and samples are DXVK's business.
    fn draw_menu(&mut self) {
        if self.menu.is_some() {
            spent::timed(On::Menu, || self.menu_now());
        }
    }

    fn menu_now(&mut self) {
        let Some(menu) = &mut self.menu else { return };
        let Some(paint) = menu.present(self.size, &self.parts) else { return };
        if self.back == 0 {
            return;
        }
        // SAFETY: the device and the back buffer are live.
        if let Err(what) = unsafe { self.paint_menu(paint) } {
            say!("the menu cannot be drawn: {what}");
            self.menu = None;
        }
    }

    /// # Safety
    /// The device and the back buffer are live.
    unsafe fn paint_menu(&mut self, paint: specter_ui::Paint) -> Result<(), String> {
        type CreateRenderTarget = unsafe extern "system" fn(
            *mut c_void,
            u32,
            u32,
            u32,
            u32,
            u32,
            i32,
            *mut *mut c_void,
            *mut *mut c_void,
        ) -> i32;
        type Record = unsafe extern "system" fn(
            *mut c_void,
            *mut c_void,
            unsafe extern "system" fn(
                vk::Image,
                *const Captured,
                u32,
                *mut c_void,
            ) -> vk::CommandBuffer,
            *mut c_void,
        ) -> i32;
        let check = |result: i32, what: &str| {
            if result < 0 { Err(format!("{what}: {result:#010x}")) } else { Ok(()) }
        };
        let hand_in = dxvk::function("specter_record\0").ok_or("not Specter's DXVK")?;
        let device = self.device;
        let (width, height) = paint.size;
        // SAFETY: by the caller's word; the surface is kept until the next reset or another size, and the job until
        // DXVK has called the menu with it. The calls below that come back here are let through unseen.
        unsafe {
            if self.menu_surface.as_ref().is_some_and(|(_, size)| *size != paint.size)
                && let Some((old, _)) = self.menu_surface.take()
            {
                old.release();
            }
            let surface = match &self.menu_surface {
                Some((surface, _)) => *surface,
                None => {
                    let mut made = std::ptr::null_mut();
                    let create = device.function::<CreateRenderTarget>(DEVICE_CREATE_RENDER_TARGET);
                    let none = std::ptr::null_mut();
                    let result =
                        create(device.0, width, height, A8R8G8B8, 0, 0, 0, &mut made, none);
                    check(result, "no surface for the menu")?;
                    self.menu_surface = Some((Com(made), paint.size));
                    Com(made)
                }
            };
            let whole = [0, 0, width as i32, height as i32];
            let taken = Stretch { from: Some(paint.take), to: Some(whole), filter: 0 };
            check(self.stretch(self.back, surface.0 as usize, taken), "no copy for the menu")?;
            let (from, to) = (paint.from, paint.to);
            let job = paint.job();
            let result = std::mem::transmute::<*const c_void, Record>(hand_in)(
                device.0,
                surface.0,
                specter_ui::record,
                job,
            );
            if result < 0 {
                specter_ui::drop_job(job);
            }
            check(result, "DXVK takes no commands for the menu")?;
            let put = Stretch { from: Some(from), to: Some(to), filter: 0 };
            check(self.stretch(surface.0 as usize, self.back, put), "no copy back for the menu")
        }
    }

    fn draw_over(
        &mut self,
        shot: Shot,
        haul: Haul,
        zoom: bool,
        clock: Option<specter_core::game::SkyClock>,
    ) -> Result<(), String> {
        type CreateRenderTarget = unsafe extern "system" fn(
            *mut c_void,
            u32,
            u32,
            u32,
            u32,
            u32,
            i32,
            *mut *mut c_void,
            *mut *mut c_void,
        ) -> i32;
        type Record = unsafe extern "system" fn(
            *mut c_void,
            *mut c_void,
            unsafe extern "system" fn(
                vk::Image,
                *const Captured,
                u32,
                *mut c_void,
            ) -> vk::CommandBuffer,
            *mut c_void,
        ) -> i32;
        let (device, (width, height)) = (self.device, self.size);
        let check = |result: i32, what: &str| {
            if result < 0 { Err(format!("{what}: {result:#010x}")) } else { Ok(()) }
        };
        let hand_in = dxvk::function("specter_record\0").ok_or("not Specter's DXVK")?;
        // SAFETY: the device is live and these are its functions; the surface is kept until the next reset, and the job
        // until DXVK has called `record` with it. The calls below that come back here are the game's own no more, and
        // are let through unseen.
        unsafe {
            let surface = match self.surface {
                Some(surface) => surface,
                None => {
                    let mut made = std::ptr::null_mut();
                    let create = device.function::<CreateRenderTarget>(DEVICE_CREATE_RENDER_TARGET);
                    let none = std::ptr::null_mut();
                    let result =
                        create(device.0, width, height, A8R8G8B8, 0, 0, 0, &mut made, none);
                    check(result, "no surface")?;
                    *self.surface.insert(Com(made))
                }
            };
            let (mut lamps, mut flickers) = (Vec::new(), Vec::new());
            if let Some(game) = &self.game {
                game.lamps(&mut lamps, &mut flickers);
            }
            let meter = self.known.as_ref().map_or(1.0, |known| known.units_per_meter);
            self.carried.mark(&shot.camera, meter, &mut lamps);
            let shared = self.shared.clone();
            type Idle = unsafe extern "system" fn(*mut c_void) -> u64;
            let idle = dxvk::function("specter_gpu_idle\0")
                .map(|idle| std::mem::transmute::<*const c_void, Idle>(idle)(device.0));
            if let Some(idle) = idle {
                specter_present::card_idle(idle);
            }
            let input = specter_present::frame_input();
            let target = (width, height);
            // The first half of such a picture goes to the card before DXVK sends its own commands of this frame, which
            // put what the game drew into the card's memory: so those go first
            let sent = shared.halves.load(Relaxed);
            if sent {
                // Capture and record run FIFO on the same command thread.
                // Keep the full synchronization for older hosts and resets.
                if let Some(flush) = dxvk::function("specter_flush\0") {
                    std::mem::transmute::<*const c_void, Unary<()>>(flush)(device.0);
                } else {
                    self.interop.function::<Unary<()>>(FLUSH_RENDERING_COMMANDS)(self.interop.0);
                }
            }
            let measure = self.frame % self.tell_every == self.tell_every - 1;
            let job = Job {
                shared, shot, target, haul, lamps, flickers, idle, input, sent, zoom, clock, measure,
            };
            let job = Box::into_raw(Box::new(job));
            let result = std::mem::transmute::<*const c_void, Record>(hand_in)(
                device.0,
                surface.0,
                record,
                job.cast(),
            );
            if result < 0 {
                drop(Box::from_raw(job));
            }
            check(result, "DXVK takes no commands")?;
            let result = self.stretch(surface.0 as usize, self.back, Stretch::default());
            check(result, "no copy")
        }
    }
}

impl Drop for Live {
    fn drop(&mut self) {
        // The adapter is told nothing: a device mostly goes last of all, when there is no game left to set anything in
        self.wishes = None;
        // SAFETY: the device is still live: the game's last reference is gone, but not yet Specter's own.
        unsafe { self.interop.function::<Unary<()>>(FLUSH_RENDERING_COMMANDS)(self.interop.0) };
        if let Some(loader) = self.loader.take() {
            let _ = loader.join();
        }
        if let Ok(mut renderer) = self.shared.renderer.lock() {
            *renderer = None;
        }
        // (the menu's own Vulkan objects go while the device is still there)
        self.menu = None;
        self.before_reset();
        // SAFETY: the reference taken in `new`.
        unsafe { self.device.release() };
    }
}

/// The window the game made its device for, its root taken by the menu: the focus window, else the one its first
/// swap chain shows in (a game may name only that); 0 if neither is known.
///
/// # Safety
/// `device` is a live IDirect3DDevice9.
unsafe fn focus_window(device: Com) -> (isize, [u32; 2]) {
    // D3DDEVICE_CREATION_PARAMETERS: adapter, device type, focus window, behaviour flags
    #[repr(C)]
    struct Creation {
        adapter: u32,
        kind: u32,
        window: *mut c_void,
        flags: u32,
    }
    // D3DPRESENT_PARAMETERS, whole
    #[repr(C)]
    #[derive(Default)]
    struct Presenting {
        width: u32,
        height: u32,
        format: u32,
        count: u32,
        samples: u32,
        quality: u32,
        swap: u32,
        window: isize,
        windowed: i32,
        depth: i32,
        depth_format: u32,
        flags: u32,
        rate: u32,
        interval: u32,
    }
    type Get = unsafe extern "system" fn(*mut c_void, *mut Creation) -> i32;
    type GetSwapChain = unsafe extern "system" fn(*mut c_void, u32, *mut *mut c_void) -> i32;
    type GetPresenting = unsafe extern "system" fn(*mut c_void, *mut Presenting) -> i32;
    let mut creation = Creation { adapter: 0, kind: 0, window: std::ptr::null_mut(), flags: 0 };
    // SAFETY: by the caller's word; called from here, these are let through unseen. The swap chain's reference is
    // given back at once.
    unsafe {
        let result =
            device.function::<Get>(DEVICE_GET_CREATION_PARAMETERS)(device.0, &mut creation);
        let focus = if result >= 0 { creation.window as isize } else { 0 };
        let mut chain = std::ptr::null_mut();
        if device.function::<GetSwapChain>(DEVICE_GET_SWAP_CHAIN)(device.0, 0, &mut chain) < 0
            || chain.is_null()
        {
            return (focus, [0; 2]);
        }
        let chain = Com(chain);
        let mut presenting = Presenting::default();
        let result = chain.function::<GetPresenting>(SWAP_CHAIN_GET_PRESENT_PARAMETERS)(
            chain.0,
            &mut presenting,
        );
        chain.release();
        if result < 0 {
            (focus, [0; 2])
        } else {
            (if focus != 0 { focus } else { presenting.window }, [presenting.width, presenting.height])
        }
    }
}

/// What Specter knows about the running game, if it knows it. `SPECTER_GAME=none` plays the stranger.
fn adapter() -> Option<Arc<dyn Game>> {
    if std::env::var("SPECTER_GAME").is_ok_and(|name| name == "none") {
        return None;
    }
    game_gmod::live::Gmod::found().map(|game| Arc::new(game) as Arc<dyn Game>)
}

type Failed = Box<dyn std::error::Error + Send + Sync>;

/// What became of the draws of some frames: where none is caught, the log says why there is nothing to trace.
#[derive(Debug, Default)]
struct Counted {
    frames: u32,
    all: u32,
    caught: u32,
    /// They have no depth: panels, letters, the whole picture once more.
    flat: u32,
    /// They went into another picture than the one that is shown.
    elsewhere: u32,
    /// State blocks the game set things with, which were read back.
    blocks: u32,
}

impl std::fmt::Display for Counted {
    fn fmt(&self, to: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let each = |count: u32| count / self.frames.max(1);
        let Counted { frames, all, caught, flat, elsewhere, blocks } = *self;
        write!(
            to,
            "draws in each of {frames} frames: {}, of them caught {}, ",
            each(all),
            each(caught)
        )?;
        write!(to, "flat {}, into other pictures {}", each(flat), each(elsewhere))?;
        if blocks > 0 {
            write!(to, "; state blocks read back {}", each(blocks))?;
        }
        Ok(())
    }
}

/// Whether Specter's picture is wanted rather than the game's own (`SPECTER_ON=off`).
fn wanted() -> bool {
    specter_settings::var("SPECTER_ON").as_deref() != Some("off")
}

/// The screen the game's window is shown on, what `SPECTER_DISPLAY` asks, and how bright the screen and the room around
/// it are (`SPECTER_SCREEN`, `SPECTER_ROOM`): the renderer gets the tables for them (crates/specter-render/src/screen.rs)
/// once it is made, and again whenever any of them changes, looked at every second. (Here, not where frames are made:
/// the tables take a part of a second to work out.)
fn follow_screen(shared: &Weak<Shared>, window: isize) {
    let mut shown = None;
    loop {
        let Some(shared) = shared.upgrade() else { return };
        let options = Options::chosen();
        let now = (
            display::monitor(window),
            specter_settings::var("SPECTER_DISPLAY"),
            options.screen,
            options.room,
        );
        if shown.as_ref() != Some(&now) && shared.with(|_| ()).is_some() {
            let display = Display::chosen(window, now.1.as_deref());
            say!("{display}");
            let tables = Tables::new(&display, Viewing::of(options.screen, options.room));
            match shared.with(|renderer| renderer.show_on(&tables)) {
                Some(Ok(())) => shown = Some(now),
                Some(Err(error)) => {
                    say!("screen: {error}");
                    shown = Some(now);
                }
                None => {}
            }
        }
        drop(shared);
        std::thread::sleep(std::time::Duration::from_secs(1));
    }
}

/// The loading thread: makes the renderer, then gets ready whatever place the game goes to.
fn load(
    shared: &Shared,
    game: Option<&dyn Game>,
    card: specter_render::Device,
    extent: [u32; 2],
    wished: &Receiver<Option<String>>,
) -> Result<(), Failed> {
    let start = std::time::Instant::now();
    let renderer = Renderer::new_for_window(Gpu::new(card)?, Options::chosen(), extent)?;
    let store = renderer.store();
    *shared.renderer.lock().map_err(|_| "the renderer broke")? = Some(renderer);
    say!("renderer ready in {:.2} s", start.elapsed().as_secs_f32());
    if game.is_none() {
        shared.ready.store(true, Relaxed);
    }
    while let Ok(mut wish) = wished.recv() {
        // Only the last one counts
        while let Ok(later) = wished.try_recv() {
            wish = later;
        }
        specter_audio::unload();
        shared.with(|renderer| renderer.unload_scene()).transpose()?;
        if let Ok(mut replies) = shared.replies.lock() {
            *replies = Replies::default();
        }
        *shared.known.lock().map_err(|_| "the known scene broke")? = None;
        shared.waits.store(false, Relaxed);
        let (Some(place), Some(game)) = (wish, game) else { continue };
        let start = std::time::Instant::now();
        say!("preparing world: {place}");
        let scene = match game.scene(&place) {
            Ok(scene) => scene,
            Err(error) => {
                say!("{place}: {error}");
                continue;
            }
        };
        let read = start.elapsed().as_secs_f32();
        let known = Arc::new(Known::of(&scene));
        say!("{place}: read in {read:.2}s, indexed at {:.2}s, {} textures", start.elapsed().as_secs_f32(), scene.textures.len());
        match store.load(&scene) {
            Ok(mut still) => {
                specter_audio::install(scene, still.acoustic_kinds.clone());
                say!("{place}: static world uploaded at {:.2}s", start.elapsed().as_secs_f32());
                let found = store.recall(&mut still)?;
                if found > 0 {
                    say!("{found} textures were looked at before");
                }
                // Better now than later, but not while anyone waits
                let (loaded, all) = (start.elapsed(), still.open());
                // Leave optional refinements to the per-frame budget once the world is ready.
                store.think(&mut still, || !shared.waits.load(Relaxed)
                    && start.elapsed() - loaded < std::time::Duration::from_millis(12))?;
                if all > 0 {
                    let (seen, took) = (all - still.open(), start.elapsed() - loaded);
                    say!("{seen} of {all} textures looked at in {:.2} s", took.as_secs_f32());
                }
                shared.with(|renderer| renderer.show(Some(still)));
                *shared.known.lock().map_err(|_| "the known scene broke")? = Some((place.clone(), known));
                shared.ready.store(true, Relaxed);
                let all = start.elapsed().as_secs_f32();
                say!("{}: {place} ready in {all:.2} s, {read:.2} of them reading", game.name());
            }
            Err(error) => say!("{place}: {error}"),
        }
    }
    Ok(())
}
