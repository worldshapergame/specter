//! The running game, asked through the interfaces its own DLLs hand out to each other.

use crate::files::Files;
use crate::world;
use specter_core::game::Game;
use specter_core::say;
use specter_core::scene::Scene;
use std::ffi::{CStr, c_char, c_void};
use std::path::PathBuf;
use std::sync::OnceLock;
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
struct Interface(*mut c_void);
// SAFETY: the engine keeps these objects, at one place, until the process ends.
unsafe impl Send for Interface {}
// SAFETY: as above; only functions that read are called on them.
unsafe impl Sync for Interface {}

fn interface(module: &str, name: &CStr) -> Option<Interface> {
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
    /// A function of the object, by its place in the table.
    ///
    /// # Safety
    /// The table is that long, and `F` is the signature of the function there.
    unsafe fn function<F: Copy>(&self, place: usize) -> F {
        // SAFETY: by the caller's word; a function's address is as large as `F`, a function pointer.
        unsafe {
            let table = *self.0.cast::<*const *const c_void>();
            std::mem::transmute_copy(&*table.add(place))
        }
    }
}

// Places in IVEngineClient's table, in the order of the public Source SDK
const IS_IN_GAME: usize = 26;
const GET_LEVEL_NAME: usize = 51;

pub struct Gmod {
    root: PathBuf,
    engine: OnceLock<Interface>,
}

impl Gmod {
    /// The adapter, if Garry's Mod is what is running.
    pub fn found() -> Option<Self> {
        let root = root()?;
        say!("the game is Garry's Mod, in {}", root.display());
        Some(Gmod { root, engine: OnceLock::new() })
    }

    fn engine(&self) -> Option<&Interface> {
        if self.engine.get().is_none() {
            let _ = self.engine.set(interface("engine.dll", c"VEngineClient013")?);
        }
        self.engine.get()
    }
}

impl Game for Gmod {
    fn name(&self) -> &str {
        "Garry's Mod"
    }

    fn world_to_picture(&self) -> usize {
        8
    }

    fn place(&self) -> Option<String> {
        let engine = self.engine()?;
        // SAFETY: both functions only read the engine's state; the name is a string the engine keeps in one place.
        unsafe {
            type IsInGame = unsafe extern "C" fn(*mut c_void) -> bool;
            type GetLevelName = unsafe extern "C" fn(*mut c_void) -> *const c_char;
            if !engine.function::<IsInGame>(IS_IN_GAME)(engine.0) {
                return None;
            }
            let name = engine.function::<GetLevelName>(GET_LEVEL_NAME)(engine.0);
            let name = (!name.is_null()).then(|| CStr::from_ptr(name))?.to_str().ok()?;
            let name = name.strip_prefix("maps/").unwrap_or(name);
            Some(name.strip_suffix(".bsp")?.to_owned())
        }
    }

    fn scene(&self, place: &str) -> Result<Scene, Box<dyn std::error::Error + Send + Sync>> {
        let mut files = Files::open(&self.root).map_err(|error| error.to_string())?;
        let (scene, _) = world::build(&mut files, place).map_err(|error| error.to_string())?;
        Ok(scene)
    }
}
