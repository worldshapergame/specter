//! The running game, asked through the interfaces its own DLLs hand out to each other.

use crate::files::Files;
use crate::notes::{self, Note, Rows};
use crate::{lights, world};
use specter_core::game::{Constants, Drawing, Game, SkyClock};
use specter_core::scene::{Lamp, Scene};
use specter_core::{say, view, vtable};
use std::ffi::{CStr, c_char, c_void};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicPtr, Ordering::Relaxed};
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};
use windows_sys::Win32::System::LibraryLoader::{GetModuleHandleW, GetProcAddress};

/// The folder that holds `garrysmod`, if the program running now is Garry's Mod.
fn root() -> Option<PathBuf> {
    let program = std::env::current_exe().ok()?;
    program
        .ancestors()
        .skip(1)
        .take(3)
        .find(|folder| folder.join("garrysmod/gameinfo.txt").exists())
        .map(PathBuf::from)
}

/// An object one of the game's DLLs gives out by name.
pub struct Interface(*mut c_void);
// SAFETY: the engine keeps these objects, at one place, until the process ends.
unsafe impl Send for Interface {}
// SAFETY: as above; only functions that read are called on them.
unsafe impl Sync for Interface {}

pub fn interface(module: &str, name: &CStr) -> Option<Interface> {
    type Create = unsafe extern "C" fn(*const c_char, *mut i32) -> *mut c_void;
    let wide: Vec<u16> = module.encode_utf16().chain([0]).collect();
    // SAFETY: every engine DLL exports CreateInterface with this signature; it gives null for a name it does not know.
    unsafe {
        let module = GetModuleHandleW(wide.as_ptr());
        if module.is_null() {
            return None;
        }
        let create = GetProcAddress(module, c"CreateInterface".as_ptr().cast())?;
        let create = std::mem::transmute::<unsafe extern "system" fn() -> isize, Create>(create);
        let object = create(name.as_ptr(), std::ptr::null_mut());
        (!object.is_null()).then_some(Interface(object))
    }
}

impl Interface {
    /// One that another gave out.
    ///
    /// # Safety
    /// The object lives for as long as this is used, and begins with the address of its function table.
    pub unsafe fn at(object: *mut c_void) -> Self {
        Interface(object)
    }

    pub fn object(&self) -> *mut c_void {
        self.0
    }

    /// A function of the object, by its place in the table.
    ///
    /// # Safety
    /// The table is that long, and `F` is the signature of the function there.
    pub unsafe fn function<F: Copy>(&self, place: usize) -> F {
        // SAFETY: by the caller's word; a function's address is as large as `F`, a function pointer.
        unsafe {
            let table = *self.0.cast::<*const *const c_void>();
            std::mem::transmute_copy(&*table.add(place))
        }
    }
}

// Places in IVEngineClient's table, in the order of the public Source SDK
const GET_LOCAL_PLAYER: usize = 12;
const IS_IN_GAME: usize = 26;
const CULL_BOX: usize = 33;
const WORLD_TO_SCREEN: usize = 36;
const GET_LEVEL_NAME: usize = 51;
/// And in IVRenderView's.
const GET_VISIBLE_FOG_VOLUME: usize = 10;
const DRAW_WORLD_LISTS: usize = 13;
/// The first of three ways in IVEfx's to leave a mark on something.
const DECAL_SHOOT: usize = 1;
/// And in IClientEntityList's, IClientUnknown's and IClientRenderable's.
const GET_CLIENT_ENTITY: usize = 3;
const GET_CLIENT_RENDERABLE: usize = 5;
const DRAW_MODEL: usize = 10;
/// Sample only the current client transform, never retain an entity or a
/// borrowed vector. Source's IClientRenderable starts with GetIClientUnknown,
/// GetRenderOrigin and GetRenderAngles. Called on the client Lua thread.
pub(crate) fn audio_transform(id: i32) -> Option<([f32; 3], [f32; 3])> {
    type Entity = unsafe extern "C" fn(*mut c_void, i32) -> *mut c_void;
    type Renderable = unsafe extern "C" fn(*mut c_void) -> *mut c_void;
    type Read = unsafe extern "C" fn(*mut c_void) -> *const [f32; 3];
    static ENTITIES: OnceLock<Option<Interface>> = OnceLock::new();
    if !(1..4096).contains(&id) {
        return None;
    }
    let list =
        ENTITIES.get_or_init(|| interface("client.dll", c"VClientEntityList003")).as_ref()?;
    // SAFETY: IClientEntityList and IClientUnknown are the same interfaces
    // used for drawing the local player. Both vector getters return a const
    // reference, copied before returning control to the game.
    unsafe {
        let entity = list.function::<Entity>(GET_CLIENT_ENTITY)(list.0, id);
        if entity.is_null() {
            return None;
        }
        let render = Interface(entity).function::<Renderable>(GET_CLIENT_RENDERABLE)(entity);
        if render.is_null() {
            return None;
        }
        let at = *Interface(render).function::<Read>(1)(render).as_ref()?;
        let euler = *Interface(render).function::<Read>(2)(render).as_ref()?;
        at.into_iter().chain(euler).all(f32::is_finite).then_some((at, euler))
    }
}
/// And in ICvar's.
const FIND_VAR: usize = 12;
/// And in IBaseClientDLL's, with what it is told where a frame's pictures begin.
const FRAME_STAGE_NOTIFY: usize = 35;
const RENDER_START: i32 = 5;

/// Whether a box is out of sight: what the game asks of each thing before it draws it.
type CullBox = unsafe extern "C" fn(*mut c_void, *const [f32; 3], *const [f32; 3]) -> bool;
/// The last argument is not in the public SDK: a material to draw everything with, or null.
type DrawWorldLists = unsafe extern "C" fn(*mut c_void, *mut c_void, u32, f32, *mut c_void);
type FrameStage = unsafe extern "C" fn(*mut c_void, i32);
type GetVisibleFogVolume = unsafe extern "C" fn(*mut c_void, *const [f32; 3], *mut FogVolume);

/// What the engine says of the water an eye sees: VisibleFogVolumeInfo_t of the public SDK, and room to spare.
#[repr(C)]
struct FogVolume {
    volume: i32,
    leaf: i32,
    eye_in: u8,
    distance: f32,
    height: f32,
    material: *mut c_void,
    spare: [u8; 32],
}

static FOLLOWED: AtomicBool = AtomicBool::new(false);
/// Whether the engine took the eye of the last view of the world it drew to be in water.
static EYE_IN_WATER: AtomicBool = AtomicBool::new(false);
static REAL_CULL_BOX: OnceLock<CullBox> = OnceLock::new();
static REAL_DRAW_WORLD_LISTS: OnceLock<DrawWorldLists> = OnceLock::new();
static REAL_FRAME_STAGE: OnceLock<FrameStage> = OnceLock::new();
static ENGINE: OnceLock<Interface> = OnceLock::new();
static ROOT: OnceLock<PathBuf> = OnceLock::new();

unsafe extern "C" fn cull_box(
    engine: *mut c_void,
    least: *const [f32; 3],
    most: *const [f32; 3],
) -> bool {
    if FOLLOWED.load(Relaxed) {
        return false;
    }
    // SAFETY: the game's own arguments, handed on.
    REAL_CULL_BOX.get().is_some_and(|real| unsafe { real(engine, least, most) })
}

/// A mark was left on something since they were drawn last.
static MARKED: AtomicBool = AtomicBool::new(true);
static REAL_DECAL_SHOOT: [AtomicPtr<c_void>; 3] =
    [const { AtomicPtr::new(std::ptr::null_mut()) }; 3];

/// Stands in front of one of the engine's three functions, whatever that one takes.
#[unsafe(naked)]
unsafe extern "C" fn decal_shoot<const WHICH: usize>() {
    std::arch::naked_asm!(
        "mov byte ptr [rip + {marked}], 1",
        "jmp qword ptr [rip + {real} + {at}]",
        marked = sym MARKED,
        real = sym REAL_DECAL_SHOOT,
        at = const WHICH * size_of::<usize>(),
    )
}

/// When the marks on the map are drawn. The game draws them along with the whole map, which takes long; but they stay
/// where they are, so once is enough until there is another one, or others come into view.
struct Marks {
    /// When they were drawn last, and from where.
    drawn: Option<(Instant, [f32; 3])>,
    /// From where the map was drawn last. In a frame that is the world's own eye at the end; before it may come that of
    /// the surroundings.
    eye: [f32; 3],
    /// The same of the frame before.
    last_eye: [f32; 3],
    /// Whether they are in this frame.
    now: Option<bool>,
}
static MARKS: Mutex<Marks> =
    Mutex::new(Marks { drawn: None, eye: [0.0; 3], last_eye: [0.0; 3], now: None });

fn far(a: [f32; 3], b: [f32; 3], apart: f32) -> bool {
    a.iter().zip(b).map(|(a, b)| (a - b) * (a - b)).sum::<f32>() > apart * apart
}

impl Marks {
    fn next_frame(&mut self) {
        self.now = None;
        self.last_eye = self.eye;
    }

    fn due(&mut self) -> bool {
        // What takes marks away again tells nobody
        const AT_LEAST_EVERY: Duration = Duration::from_secs(1);
        const APART: f32 = 64.0;
        if let Some(now) = self.now {
            return now;
        }
        let due = MARKED.swap(false, Relaxed)
            || self.drawn.is_none_or(|(when, from)| {
                when.elapsed() > AT_LEAST_EVERY || far(from, self.last_eye, APART)
            });
        if due {
            self.drawn = Some((Instant::now(), self.last_eye));
        }
        *self.now.insert(due)
    }
}

unsafe extern "C" fn frame_stage(client: *mut c_void, stage: i32) {
    if stage == RENDER_START {
        if let Ok(mut marks) = MARKS.lock() {
            marks.next_frame();
        }
        refraction_follows_eye();
    }
    if let Some(real) = REAL_FRAME_STAGE.get() {
        // SAFETY: the engine's own arguments, handed on.
        unsafe { real(client, stage) };
    }
}

/// Draws the player's own body, which the game leaves out where the eye is in it.
///
/// # Safety
/// The game is drawing the world, on the thread it does everything on.
unsafe fn draw_body(engine: &Interface) {
    type LocalPlayer = unsafe extern "C" fn(*mut c_void) -> i32;
    type Entity = unsafe extern "C" fn(*mut c_void, i32) -> *mut c_void;
    type Renderable = unsafe extern "C" fn(*mut c_void) -> *mut c_void;
    type DrawModel = unsafe extern "C" fn(*mut c_void, i32) -> i32;
    const STUDIO_RENDER: i32 = 1;
    const RENDERABLE_AT: u32 = 8;
    static FOUND: OnceLock<Option<(Interface, DrawModel)>> = OnceLock::new();
    let found = FOUND.get_or_init(|| {
        // The player's own function says no, and then goes on to this one
        let table = vtable::of_class("client.dll", "C_BaseAnimating", RENDERABLE_AT);
        let entities = interface("client.dll", c"VClientEntityList003");
        if table.is_none() || entities.is_none() {
            say!("the player's own body stays unseen");
        }
        // SAFETY: the table is that of the class, which has that function there.
        Some((entities?, unsafe {
            std::mem::transmute::<*const c_void, DrawModel>(*table?.add(DRAW_MODEL))
        }))
    });
    let Some((entities, draw)) = found else { return };
    // SAFETY: the engine's functions have these signatures. A player is a C_BaseAnimating, whose face for being drawn is
    // the one its function table was looked up for.
    unsafe {
        let number = engine.function::<LocalPlayer>(GET_LOCAL_PLAYER)(engine.0);
        let player = entities.function::<Entity>(GET_CLIENT_ENTITY)(entities.0, number);
        if player.is_null() {
            return;
        }
        let shown = Interface(player).function::<Renderable>(GET_CLIENT_RENDERABLE)(player);
        if !shown.is_null() {
            notes::send(Note::Draws(Drawing::Own));
            draw(shown, STUDIO_RENDER);
            notes::send(Note::Draws(Drawing::Usual));
        }
    }
}

/// Whether the engine takes an eye at a place to be in water: what it picks its view from under water by.
///
/// # Safety
/// `view` is the engine's IVRenderView, and this runs on the thread the game draws on.
unsafe fn in_water(view: *mut c_void, eye: [f32; 3]) -> bool {
    let mut seen = FogVolume {
        volume: -1,
        leaf: -1,
        eye_in: 0,
        distance: 0.0,
        height: 0.0,
        material: std::ptr::null_mut(),
        spare: [0; 32],
    };
    // SAFETY: by the caller's word; the function is there with this signature, and only looks.
    unsafe {
        let look: GetVisibleFogVolume = Interface(view).function(GET_VISIBLE_FOG_VOLUME);
        look(view, &eye, &mut seen);
    }
    seen.eye_in != 0
}

/// Draws the map itself: of which only the sky is wanted, and what was left on the walls since.
unsafe extern "C" fn draw_world_lists(
    view: *mut c_void,
    lists: *mut c_void,
    mut flags: u32,
    water: f32,
    material: *mut c_void,
) {
    const SKY: u32 = 0x10 | 0x20;
    const OF_ANY_WATER: u32 = 0x1 | 0x2 | 0x4;
    const OF_ANOTHER_EYE: u32 = 0x40 | 0x80 | 0x100;
    let (mut body, mut lasting) = (None, false);
    if FOLLOWED.load(Relaxed) {
        let mut wanted = SKY;
        if flags & OF_ANOTHER_EYE == 0
            && let Some(engine) = ENGINE.get()
            && let Ok(mut marks) = MARKS.lock()
        {
            type WorldToScreen = unsafe extern "C" fn(*mut c_void) -> *const Rows;
            // SAFETY: the engine gives the address of its own matrix, set for what is being drawn now.
            let matrix = unsafe {
                let matrix = engine.function::<WorldToScreen>(WORLD_TO_SCREEN)(engine.0);
                matrix.as_ref().copied()
            };
            if let Some(matrix) = matrix {
                // SAFETY: this is the game's own call to draw the world.
                unsafe { notes::send(Note::View(matrix)) };
            }
            // Where nobody can tell which draws are of these lists, they are drawn each time
            let heard = notes::heard();
            let due = !heard || marks.due();
            if let Some(camera) = matrix.as_ref().and_then(view::camera) {
                marks.eye = camera.position;
                // SAFETY: the engine's own view, on the thread it draws on.
                EYE_IN_WATER.store(unsafe { in_water(view, camera.position) }, Relaxed);
                // Not in the surroundings. But in every picture from here: nothing tells which of them is the world's own,
                // and what comes twice is caught once
                const STILL_HERE: f32 = 200.0;
                if heard && !far(marks.eye, marks.last_eye, STILL_HERE) {
                    body = Some(engine);
                }
            }
            if due {
                wanted |= OF_ANY_WATER;
            }
            lasting = heard && due;
        }
        flags &= wanted;
    }
    // SAFETY: this is the game's own call to draw the world, its own arguments handed on, but for less to draw.
    unsafe {
        if lasting {
            notes::send(Note::Draws(Drawing::Lasting));
        }
        if let Some(real) = REAL_DRAW_WORLD_LISTS.get() {
            real(view, lists, flags, water, material);
        }
        if lasting {
            notes::send(Note::Draws(Drawing::Usual));
        }
        if let Some(engine) = body {
            draw_body(engine);
            // (by the time these draws are made, the lamps will be those of the next frame)
            if !notes::here()
                && let Some(root) = ROOT.get()
            {
                let (mut lamps, mut flickers) = (Vec::new(), Vec::new());
                lights::lamps(root, &mut lamps);
                lights::flickers(&mut flickers);
                notes::send(Note::Lamps(lamps, flickers));
            }
        }
    }
}

/// One of the game's settings. Its place in memory is the engine's own, for as long as the process runs.
#[derive(Clone, Copy)]
struct Setting(*mut c_void);
// SAFETY: settings are whole numbers the engine itself reads and sets from several threads.
unsafe impl Send for Setting {}

impl Setting {
    fn named(name: &CStr) -> Option<Self> {
        type FindVar = unsafe extern "C" fn(*mut c_void, *const c_char) -> *mut c_void;
        let all = interface("vstdlib.dll", c"VEngineCvar004")?;
        // SAFETY: the function is there, with this signature, and only looks the name up.
        let found = unsafe { all.function::<FindVar>(FIND_VAR)(all.0, name.as_ptr()) };
        (!found.is_null()).then_some(Setting(found))
    }

    // A ConVar of the public SDK, as 64-bit code has it: its second function table at 0x30, what it stands for at 0x38,
    // and there the whole number at 0x58

    fn value(self) -> i32 {
        // SAFETY: the engine's own object, with that layout.
        unsafe { *(*self.0.byte_add(0x38).cast::<*const c_void>()).byte_add(0x58).cast::<i32>() }
    }

    fn set(self, value: i32) {
        type SetValue = unsafe extern "C" fn(*mut c_void, i32);
        // SAFETY: as above; the first function of the second table sets a whole number.
        unsafe {
            let face = Interface(self.0.byte_add(0x30));
            face.function::<SetValue>(0)(face.0, value);
        }
    }
}

/// Settings that keep the game from work that shows nowhere while Specter draws, each with its value for that: things
/// the scene already has, shadows, reflections and refraction of the game's own, and what is left out beside the eye's
/// view. (But for refraction where the eye is under water: `refraction_follows_eye`)
const SETTINGS: [(&CStr, i32); 6] = [
    (c"r_frustumcullworld", 0),
    (c"r_PortalTestEnts", 0),
    (c"r_drawstaticprops", 0),
    (c"r_shadows", 0),
    (c"r_WaterDrawReflection", 0),
    (REFRACTS, 0),
];
const REFRACTS: &CStr = c"r_WaterDrawRefraction";

/// The game's setting for refraction while Specter has it changed: the game's own value of it, and whether that is what
/// it is now.
struct Refraction {
    setting: Setting,
    game: i32,
    drawn: bool,
}
static REFRACTION: Mutex<Option<Refraction>> = Mutex::new(None);

/// Where the eye is under water, the game draws what is above it only into the picture it refracts there: so there the
/// setting is the game's own, and elsewhere what it does shows nowhere.
fn refraction_follows_eye() {
    let Ok(mut refraction) = REFRACTION.lock() else { return };
    let Some(refraction) = refraction.as_mut() else { return };
    let under = EYE_IN_WATER.load(Relaxed);
    if under == refraction.drawn {
        return;
    }
    refraction.drawn = under;
    refraction.setting.set(if under { refraction.game } else { 0 });
    if under {
        say!("the eye is under water: the game draws what it refracts, as its own setting says");
    } else {
        say!("the eye is out of the water: the game draws nothing it refracts");
    }
}

/// Settings that were changed, and what they were. Kept beyond the device they were changed for: the next one's adapter
/// finds them changed already.
static CHANGED: Mutex<Vec<(Setting, i32)>> = Mutex::new(Vec::new());

pub struct Gmod {
    root: PathBuf,
    crystals: Mutex<crate::crystals::Catalogue>,
}

impl Gmod {
    /// The adapter, if Garry's Mod is what is running.
    pub fn found() -> Option<Self> {
        let root = root()?;
        let _ = ROOT.set(root.clone());
        say!("the game is Garry's Mod, in {}", root.display());
        if let Ok(mut marks) = MARKS.lock() {
            marks.drawn = None;
        }
        Some(Gmod { root, crystals: Mutex::default() })
    }

    fn engine(&self) -> Option<&Interface> {
        if ENGINE.get().is_none() {
            let _ = ENGINE.set(interface("engine.dll", c"VEngineClient013")?);
        }
        ENGINE.get()
    }

    /// Puts Specter's functions in front of the engine's, once.
    fn step_in(&self) {
        if REAL_CULL_BOX.get().is_some() {
            return;
        }
        let view = interface("engine.dll", c"VEngineRenderView014");
        let (Some(engine), Some(view)) = (self.engine(), view) else { return };
        // SAFETY: the engine's objects live on, and their functions there have these signatures.
        unsafe {
            let _ = REAL_DRAW_WORLD_LISTS.set(view.function(DRAW_WORLD_LISTS));
            let new = draw_world_lists as DrawWorldLists as *const c_void;
            vtable::replace(view.0, DRAW_WORLD_LISTS, new);
            let _ = REAL_CULL_BOX.set(engine.function(CULL_BOX));
            vtable::replace(engine.0, CULL_BOX, cull_box as CullBox as *const c_void);
        }
        if let Some(client) = interface("client.dll", c"VClient017") {
            // SAFETY: as above.
            unsafe {
                let _ = REAL_FRAME_STAGE.set(client.function(FRAME_STAGE_NOTIFY));
                let new = frame_stage as FrameStage as *const c_void;
                vtable::replace(client.0, FRAME_STAGE_NOTIFY, new);
            }
        }
        let Some(effects) = interface("engine.dll", c"VEngineEffects001") else { return };
        let new: [unsafe extern "C" fn(); 3] =
            [decal_shoot::<0>, decal_shoot::<1>, decal_shoot::<2>];
        for (number, (real, new)) in REAL_DECAL_SHOOT.iter().zip(new).enumerate() {
            // SAFETY: as above; the new ones hand everything on as it came, whatever the signature.
            unsafe {
                real.store(effects.function(DECAL_SHOOT + number), Relaxed);
                vtable::replace(effects.0, DECAL_SHOOT + number, new as *const c_void);
            }
        }
    }
}

impl Game for Gmod {
    fn name(&self) -> &str {
        "Garry's Mod"
    }

    fn constants(&self) -> Constants {
        Constants {
            picture: 8,
            model: 58,
            // cLightScale: the exposure, as it is for light and for a screen
            levels: &[(30, 0), (30, 3)],
            folded_normals: true,
            // The pixel constant holds pow($envmaptint, 2.2).
            environment_gamma: 2.2,
        }
    }

    fn place(&self) -> Option<String> {
        let engine = self.engine()?;
        // SAFETY: both functions only read the engine's state; the name is a string the engine keeps in one place.
        unsafe {
            type IsInGame = unsafe extern "C" fn(*mut c_void) -> bool;
            lights::step_in();
            if !engine.function::<IsInGame>(IS_IN_GAME)(engine.0) {
                return None;
            }
        }
        self.loading_place()
    }

    fn loading_place(&self) -> Option<String> {
        let engine = self.engine()?;
        // SAFETY: this reads the engine-owned name on the game thread.
        unsafe {
            type GetLevelName = unsafe extern "C" fn(*mut c_void) -> *const c_char;
            let name = engine.function::<GetLevelName>(GET_LEVEL_NAME)(engine.0);
            let name = (!name.is_null()).then(|| CStr::from_ptr(name))?.to_str().ok()?;
            let name = name.strip_prefix("maps/").unwrap_or(name);
            Some(name.strip_suffix(".bsp")?.to_owned())
        }
    }

    fn follow(&self, on: bool) {
        notes::draws_here();
        if let Ok(mut marks) = MARKS.lock() {
            if REAL_FRAME_STAGE.get().is_none() {
                marks.next_frame();
            }
            if !on {
                marks.drawn = None;
            }
        }
        if REAL_FRAME_STAGE.get().is_none() {
            refraction_follows_eye();
        }
        if FOLLOWED.swap(on, Relaxed) == on {
            return;
        }
        let Ok(mut changed) = CHANGED.lock() else { return };
        if on {
            self.step_in();
            for (name, value) in SETTINGS {
                match Setting::named(name) {
                    Some(setting) => {
                        let game = setting.value();
                        changed.push((setting, game));
                        setting.set(value);
                        if name == REFRACTS
                            && let Ok(mut refraction) = REFRACTION.lock()
                        {
                            *refraction = Some(Refraction { setting, game, drawn: false });
                        }
                    }
                    None => say!("the game has no {}", name.to_string_lossy()),
                }
            }
        } else {
            if let Ok(mut refraction) = REFRACTION.lock() {
                *refraction = None;
            }
            for (setting, value) in changed.drain(..) {
                setting.set(value);
            }
        }
    }

    fn sky_clock(&self, place: &str) -> Option<SkyClock> {
        // The addon describes the sky, including a stationary/obscured sun.
        // Never apply a stale sample from another world or play session.
        static LAST: Mutex<Option<(Instant, String, Option<SkyClock>)>> = Mutex::new(None);
        let mut last = LAST.lock().ok()?;
        if let Some((at, map, value)) = &*last
            && map == place
            && at.elapsed() < Duration::from_millis(100)
        {
            return *value;
        }
        let read = || {
            let path = self.root.join("garrysmod/data/specter_sky.txt");
            let meta = path.metadata().ok()?;
            if meta.len() > 256 || meta.modified().ok()?.elapsed().ok()? > Duration::from_secs(3) {
                return None;
            }
            let text = std::fs::read_to_string(path).ok()?;
            let mut fields = text.split_whitespace();
            if !fields.next()?.eq_ignore_ascii_case(place) {
                return None;
            }
            let mut number = || fields.next()?.parse::<f32>().ok().filter(|v| v.is_finite());
            let mut direction = || {
                let v = [number()?, number()?, number()?];
                let length = v.iter().map(|n| n * n).sum::<f32>().sqrt();
                (0.99..1.01).contains(&length).then(|| v.map(|n| n / length))
            };
            let (sun, moon) = (direction()?, direction()?);
            let elongation = number()?;
            (elongation.abs() <= 3.142).then_some(SkyClock { sun, moon, elongation })
        };
        let value = read();
        *last = Some((Instant::now(), place.to_owned(), value));
        value
    }

    fn view(&self) -> Option<Rows> {
        notes::view()
    }

    fn crystal(&self, range: [f32; 2]) -> Option<specter_core::glass::Crystal> {
        let token = crate::crystals::token(range)?;
        self.crystals.lock().ok()?.get(&self.root, token)
    }

    fn character_pass(&self, range: [f32; 2]) -> bool {
        // Reserved by the addon's invisible attachment pass. Exact binary fractions.
        range == [1.0 / 32.0, 31.0 / 32.0]
    }

    fn drawing(&self) -> Drawing {
        notes::drawing()
    }

    fn notes(&self, state: u32, value: u32) -> bool {
        notes::arrives(state, value)
    }

    fn lamps(&self, lamps: &mut Vec<Lamp>, flickers: &mut Vec<f32>) {
        if let Some((then, how)) = notes::lamps() {
            lamps.extend(then);
            flickers.extend(how);
        } else {
            lights::lamps(&self.root, lamps);
            lights::flickers(flickers);
        }
    }

    fn scene(&self, place: &str) -> Result<Scene, Box<dyn std::error::Error + Send + Sync>> {
        let mut files = Files::open(&self.root).map_err(|error| error.to_string())?;
        let (scene, _) = world::build(&mut files, place).map_err(|error| error.to_string())?;
        // Reuse the resolved mount order for sound without a game-thread file search.
        crate::audio::mount(files);
        Ok(scene)
    }
}
