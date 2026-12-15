//! Specter at work in a game: where in the game's frame its picture goes, and the thread that gets scenes ready.

use crate::{dxvk, trace, vtable};
use ash::vk;
use specter_core::game::Game;
use specter_core::say;
use specter_core::view;
use specter_render::{Gpu, QueueLock, Renderer, Shot, Target, View};
use std::ffi::c_void;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;

// Places in the function tables of Direct3D 9's objects, as Microsoft's d3d9.h orders them
const QUERY_INTERFACE: usize = 0;
const ADD_REF: usize = 1;
const RELEASE: usize = 2;
const SURFACE_GET_CONTAINER: usize = 11;
const SURFACE_GET_DESC: usize = 12;
const DEVICE_GET_BACK_BUFFER: usize = 18;
const DEVICE_CREATE_RENDER_TARGET: usize = 28;

// And in DXVK's ID3D9VkInteropDevice
const GET_SUBMISSION_QUEUE: usize = 4;
const FLUSH_RENDERING_COMMANDS: usize = 6;
const LOCK_SUBMISSION_QUEUE: usize = 7;
const RELEASE_SUBMISSION_QUEUE: usize = 8;

const A8R8G8B8: u32 = 21;

#[repr(C)]
struct Guid(u32, u16, u16, [u8; 8]);
const TEXTURE: Guid =
    Guid(0x85c31227, 0x3de5, 0x4f00, [0x9b, 0x3a, 0xf1, 0x1a, 0xc3, 0x8c, 0x18, 0xb5]);
const INTEROP_DEVICE: Guid =
    Guid(0x2eaa4b89, 0x0107, 0x4bdb, [0x87, 0xf7, 0x0f, 0x54, 0x1c, 0x49, 0x3c, 0xe0]);

type Unary<T> = unsafe extern "system" fn(*mut c_void) -> T;
type Ask = unsafe extern "system" fn(*mut c_void, *const Guid, *mut *mut c_void) -> i32;

/// A COM object, held only as long as whoever made this says.
#[derive(Clone, Copy)]
struct Com(*mut c_void);
// SAFETY: DXVK's objects may be used from any thread; what is called on them here guards itself.
unsafe impl Send for Com {}
// SAFETY: as above.
unsafe impl Sync for Com {}

impl Com {
    /// # Safety
    /// The object is live, and `F` is the signature of the function in that slot.
    unsafe fn function<F: Copy>(self, slot: usize) -> F {
        // SAFETY: by the caller's word; `F` is a function pointer, as large as any other.
        unsafe { std::mem::transmute_copy(&vtable::slot(self.0, slot)) }
    }

    /// # Safety
    /// The object is live, and this reference to it is the caller's to give back.
    unsafe fn release(self) -> u32 {
        // SAFETY: by the caller's word.
        unsafe { self.function::<Unary<u32>>(RELEASE)(self.0) }
    }

    /// Another face of the object, with a reference of its own.
    ///
    /// # Safety
    /// The object is live, and the function in that slot asks for an interface.
    unsafe fn ask(self, slot: usize, face: &Guid) -> Option<Com> {
        let mut found = std::ptr::null_mut();
        // SAFETY: by the caller's word.
        let result = unsafe { self.function::<Ask>(slot)(self.0, face, &mut found) };
        (result >= 0 && !found.is_null()).then_some(Com(found))
    }
}

/// What the game's thread, DXVK's and the loading one share.
struct Shared {
    renderer: Mutex<Option<Renderer>>,
    /// The scene on the card is the one the game is in.
    ready: AtomicBool,
}

impl Shared {
    fn with<T>(&self, act: impl FnOnce(&mut Renderer) -> T) -> Option<T> {
        self.renderer.lock().ok()?.as_mut().map(act)
    }
}

/// What Specter follows of one Direct3D 9 device.
pub struct Live {
    device: Com,
    interop: Com,
    game: Option<Arc<dyn Game>>,
    /// The constants that take the world to the picture start here.
    matrix_at: usize,
    matrix: [[f32; 4]; 4],
    /// The back buffer, by address only, and its size.
    back: usize,
    size: (u32, u32),
    /// What is drawn to now, by address only.
    target: usize,
    /// All of it, and all of its depth.
    whole: bool,
    /// Which channels are written.
    mask: u32,
    bound: [usize; 16],
    /// Textures holding a copy of this frame's picture, or something made from one.
    copies: Vec<usize>,
    /// The world was drawn with this, and Specter's picture of it is not down yet.
    world: Option<[[f32; 4]; 4]>,
    surface: Option<Com>,
    frame: u64,
    place: Option<String>,
    shared: Arc<Shared>,
    wishes: Option<Sender<Option<String>>>,
    loader: Option<JoinHandle<()>>,
    broken: bool,
}

/// One picture on its way through DXVK's command thread.
struct Job {
    shared: Arc<Shared>,
    shot: Shot,
    target: (u32, u32),
}

/// DXVK's command thread is at the place in the game's frame where the picture goes.
unsafe extern "system" fn record(image: vk::Image, job: *mut c_void) -> vk::CommandBuffer {
    // SAFETY: `job` is the box handed to DXVK with this function, which it calls once.
    let job = unsafe { Box::from_raw(job.cast::<Job>()) };
    let drawn = catch_unwind(AssertUnwindSafe(|| {
        let target = Target { image, width: job.target.0, height: job.target.1 };
        job.shared.with(|renderer| {
            // The place may have changed since the game's thread looked
            renderer.has_scene().then(|| renderer.record(&job.shot, Some(target)))
        })
    }));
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
        };
        let game = adapter();
        let shared = Arc::new(Shared { renderer: Mutex::new(None), ready: AtomicBool::new(false) });
        let (wishes, wished) = channel();
        let loader = {
            let (shared, game) = (shared.clone(), game.clone());
            let work = move || {
                if let Err(error) = load(&shared, game.as_deref(), card, &wished) {
                    say!("no path tracing: {error}");
                }
            };
            std::thread::Builder::new().name("specter loading".into()).spawn(work).ok()?
        };
        let mut live = Live {
            device,
            interop,
            matrix_at: game.as_ref().map_or(0, |game| game.world_to_picture()),
            game,
            matrix: [[0.0; 4]; 4],
            back: 0,
            size: (0, 0),
            target: 0,
            whole: true,
            mask: 15,
            bound: [0; 16],
            copies: Vec::new(),
            world: None,
            surface: None,
            frame: 0,
            place: None,
            shared,
            wishes: Some(wishes),
            loader: Some(loader),
            broken: false,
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

    /// The references Specter itself keeps the device alive with.
    pub fn references(&self) -> u32 {
        1 + u32::from(self.surface.is_some())
    }

    /// The device is about to be reset: nothing in its own memory may be left.
    pub fn before_reset(&mut self) {
        if let Some(surface) = self.surface.take() {
            // SAFETY: the surface was made here, and its one reference kept.
            unsafe { surface.release() };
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
        self.whole = true;
        self.mask = 15;
        self.bound = [0; 16];
        self.world = None;
        self.copies.clear();
    }

    /// Vertex shader constants change.
    ///
    /// # Safety
    /// `values` is the address of `count` times four numbers.
    pub unsafe fn constants(&mut self, first: u32, values: *const [f32; 4], count: u32) {
        let (first, at) = (first as usize, self.matrix_at);
        for row in first.max(at)..(first + count as usize).min(at + 4) {
            // SAFETY: the row is one of those given.
            self.matrix[row - at] = unsafe { *values.add(row - first) };
        }
    }

    pub fn render_target(&mut self, index: u32, surface: *mut c_void) {
        if index == 0 {
            self.target = surface as usize;
            // Direct3D 9 opens the viewport to the whole of a new target
            self.whole = true;
        }
    }

    pub fn viewport(&mut self, area: [u32; 4], depth: [f32; 2]) {
        self.whole = area == [0, 0, self.size.0, self.size.1] && depth[1] - depth[0] > 0.5;
    }

    pub fn render_state(&mut self, state: u32, value: u32) {
        const COLOR_WRITE_ENABLE: u32 = 168;
        if state == COLOR_WRITE_ENABLE {
            self.mask = value;
        }
    }

    pub fn texture(&mut self, stage: u32, texture: *mut c_void) {
        if let Some(bound) = self.bound.get_mut(stage as usize) {
            *bound = texture as usize;
        }
    }

    /// What a surface is part of: its texture, or itself.
    fn whole_of(surface: usize) -> usize {
        // SAFETY: the surface is one the game handed to Direct3D just now; the texture's address alone is kept.
        unsafe {
            match Com(surface as *mut c_void).ask(SURFACE_GET_CONTAINER, &TEXTURE) {
                Some(texture) => {
                    texture.release();
                    texture.0 as usize
                }
                None => surface,
            }
        }
    }

    fn copied(&self, texture: usize) -> bool {
        texture != 0 && self.copies.contains(&texture)
    }

    fn mark(&mut self, surface: usize) {
        let whole = Self::whole_of(surface);
        if !self.copies.contains(&whole) {
            self.copies.push(whole);
        }
    }

    pub fn copy(&mut self, from: *mut c_void, to: *mut c_void) {
        let (from, to) = (from as usize, to as usize);
        if from == 0 || to == 0 || to == self.back {
            return;
        }
        if from == self.back || (!self.copies.is_empty() && self.copied(Self::whole_of(from))) {
            self.mark(to);
        }
    }

    /// The game is about to draw something.
    pub fn draw(&mut self) {
        if self.mask & 7 == 0 || self.back == 0 {
            return;
        }
        let from_copy = !self.copies.is_empty() && self.bound.iter().any(|at| self.copied(*at));
        if self.target != self.back {
            if from_copy {
                self.mark(self.target);
            }
            return;
        }
        let [.., w] = self.matrix;
        if w[..3] != [0.0; 3] {
            if self.whole {
                self.world = Some(self.matrix);
            }
        } else if self.world.is_some() && !from_copy {
            // The first flat thing after the world that is not made of the picture itself: the game's panels begin
            self.put_down();
        }
    }

    /// The game shows its frame.
    pub fn present(&mut self) {
        const LOOK_EVERY: u64 = 16;
        const TELL_EVERY: u64 = 2048;
        if self.target == self.back {
            self.put_down();
        }
        self.world = None;
        self.copies.clear();
        if self.frame.is_multiple_of(LOOK_EVERY)
            && let Some(game) = &self.game
        {
            let place = game.place();
            if place != self.place {
                self.shared.ready.store(false, Relaxed);
                if let Some(wishes) = &self.wishes {
                    let _ = wishes.send(place.clone());
                }
                self.place = place;
            }
        }
        if self.frame % TELL_EVERY == TELL_EVERY - 1
            && self.shared.ready.load(Relaxed)
            && let Some(time) = self.shared.with(|renderer| renderer.card_time())
        {
            say!("frame {}: {time:.2} ms on the card", self.frame);
        }
        self.frame += 1;
    }

    /// Puts Specter's picture over the game's, if the world was drawn since the last time.
    fn put_down(&mut self) {
        let Some(matrix) = self.world.take() else { return };
        if self.broken || !self.shared.ready.load(Relaxed) {
            return;
        }
        let Some(camera) = view::camera(&matrix) else { return };
        let (width, height) = self.size;
        let shot = Shot { camera, width, height, view: View::Color };
        trace::note(|| format!("Specter's picture, from {camera:?}"));
        if let Err(what) = self.draw_over(shot) {
            say!("Specter's picture cannot be put into the game's: {what}");
            self.broken = true;
        }
    }

    fn draw_over(&mut self, shot: Shot) -> Result<(), String> {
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
            unsafe extern "system" fn(vk::Image, *mut c_void) -> vk::CommandBuffer,
            *mut c_void,
        ) -> i32;
        const STRETCH_RECT: usize = 34;
        type StretchRect = unsafe extern "system" fn(
            *mut c_void,
            *mut c_void,
            *const c_void,
            *mut c_void,
            *const c_void,
            u32,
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
            let job = Job { shared: self.shared.clone(), shot, target: (width, height) };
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
            let none = std::ptr::null();
            let result = device.function::<StretchRect>(STRETCH_RECT)(
                device.0,
                surface.0,
                none,
                self.back as *mut c_void,
                none,
                0,
            );
            check(result, "no copy")
        }
    }
}

impl Drop for Live {
    fn drop(&mut self) {
        self.wishes = None;
        // SAFETY: the device is still live: the game's last reference is gone, but not yet Specter's own.
        unsafe { self.interop.function::<Unary<()>>(FLUSH_RENDERING_COMMANDS)(self.interop.0) };
        if let Some(loader) = self.loader.take() {
            let _ = loader.join();
        }
        if let Ok(mut renderer) = self.shared.renderer.lock() {
            *renderer = None;
        }
        self.before_reset();
        // SAFETY: the reference taken in `new`.
        unsafe { self.device.release() };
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

/// The loading thread: makes the renderer, then gets ready whatever place the game goes to.
fn load(
    shared: &Shared,
    game: Option<&dyn Game>,
    card: specter_render::Device,
    wished: &Receiver<Option<String>>,
) -> Result<(), Failed> {
    let start = std::time::Instant::now();
    let renderer = Renderer::new(Gpu::new(card)?)?;
    let store = renderer.store();
    *shared.renderer.lock().map_err(|_| "the renderer broke")? = Some(renderer);
    say!("renderer ready in {:.2} s", start.elapsed().as_secs_f32());
    while let Ok(mut wish) = wished.recv() {
        // Only the last one counts
        while let Ok(later) = wished.try_recv() {
            wish = later;
        }
        shared.with(|renderer| renderer.show(None));
        let (Some(place), Some(game)) = (wish, game) else { continue };
        let start = std::time::Instant::now();
        let scene = match game.scene(&place) {
            Ok(scene) => scene,
            Err(error) => {
                say!("{place}: {error}");
                continue;
            }
        };
        let read = start.elapsed().as_secs_f32();
        match store.load(&scene) {
            Ok(still) => {
                shared.with(|renderer| renderer.show(Some(still)));
                shared.ready.store(true, Relaxed);
                let all = start.elapsed().as_secs_f32();
                say!("{}: {place} ready in {all:.2} s, {read:.2} of them reading", game.name());
            }
            Err(error) => say!("{place}: {error}"),
        }
    }
    Ok(())
}
