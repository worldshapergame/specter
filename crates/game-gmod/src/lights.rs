//! The running game's own lights: flashlights and other projectors, what flares up for a moment, and how lamps flicker.

use crate::files::Files;
use crate::live::{Interface, interface};
use crate::world;
use specter_core::scene::{Beam, HOLDER, Lamp, Texture};
use specter_core::{say, vtable};
use std::collections::HashMap;
use std::ffi::{CStr, c_char, c_void};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::Instant;

// Places in IShadowMgr's table, in the order of the public Source SDK
const DESTROY_SHADOW: usize = 1;
const UPDATE_FLASHLIGHT_STATE: usize = 16;
/// And in IVEngineEffects's.
const GET_ACTIVE_DLIGHTS: usize = 6;
/// And in INetworkStringTableContainer's and INetworkStringTable's.
const FIND_TABLE: usize = 3;
const GET_NUM_STRINGS: usize = 3;
const GET_STRING_USER_DATA: usize = 11;

type DestroyShadow = unsafe extern "C" fn(*mut c_void, u16);
type UpdateFlashlightState = unsafe extern "C" fn(*mut c_void, u16, *const Flashlight);

static REAL_DESTROY_SHADOW: OnceLock<DestroyShadow> = OnceLock::new();
static REAL_UPDATE_FLASHLIGHT_STATE: OnceLock<UpdateFlashlightState> = OnceLock::new();
static EFFECTS: OnceLock<Option<Interface>> = OnceLock::new();
static TABLES: OnceLock<Option<Interface>> = OnceLock::new();

/// The front of FlashlightState_t.
#[repr(C)]
#[derive(Debug, Clone, Copy)]
struct Flashlight {
    origin: [f32; 3],
    /// How it is turned: x, y, z and w of a quaternion.
    turned: [f32; 4],
    near: f32,
    far: f32,
    /// As wide and as high as it is, in degrees.
    wide: [f32; 2],
    /// What is left of it with the square of the distance, with the distance, and everywhere.
    square: f32,
    linear: f32,
    constant: f32,
    color: [f32; 4],
    texture: *mut c_void,
    /// Which of the texture's frames, if it has more than one.
    frame: i32,
}

/// dlight_t, as far as it is needed.
#[repr(C)]
struct Flare {
    flags: i32,
    origin: [f32; 3],
    radius: f32,
    color: [u8; 3],
    power: i8,
    die: f32,
    decay: f32,
    least: f32,
    key: i32,
    style: i32,
    along: [f32; 3],
    /// A spot's angles in degrees.
    inner: f32,
    outer: f32,
}

/// One projector, in the place it keeps while it is there.
struct Thrown {
    handle: u16,
    lamp: Lamp,
    picture: String,
    frame: usize,
}

static THROWN: Mutex<Vec<Option<Thrown>>> = Mutex::new(Vec::new());

unsafe extern "C" fn destroy_shadow(manager: *mut c_void, handle: u16) {
    if let Ok(mut thrown) = THROWN.lock() {
        for place in thrown.iter_mut() {
            if place.as_ref().is_some_and(|thrown| thrown.handle == handle) {
                *place = None;
            }
        }
    }
    if let Some(real) = REAL_DESTROY_SHADOW.get() {
        // SAFETY: the game's own arguments, handed on.
        unsafe { real(manager, handle) };
    }
}

unsafe extern "C" fn update_flashlight_state(
    manager: *mut c_void,
    handle: u16,
    state: *const Flashlight,
) {
    // SAFETY: the game hands over a state that lives until this returns, with a texture that does too.
    if let Some(state) = unsafe { state.as_ref() }
        && let Some((lamp, picture)) = unsafe { thrown(state) }
        && let Ok(mut all) = THROWN.lock()
    {
        let frame = usize::try_from(state.frame).unwrap_or(0);
        static MOVES: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
        if frame > 0 && !MOVES.swap(true, std::sync::atomic::Ordering::Relaxed) {
            say!("a projector shows frame {frame} of its picture");
        }
        let new = Some(Thrown { handle, lamp, picture, frame });
        let known = all
            .iter()
            .position(|place| place.as_ref().is_some_and(|thrown| thrown.handle == handle))
            .or_else(|| all.iter().position(Option::is_none));
        match known {
            Some(place) => all[place] = new,
            None => all.push(new),
        }
    }
    if let Some(real) = REAL_UPDATE_FLASHLIGHT_STATE.get() {
        // SAFETY: as above.
        unsafe { real(manager, handle, state) };
    }
}

/// How bright the engine makes a projector, over its colour: measured in the game's own pictures, as the rest here is.
const THROWN_SCALE: f32 = 0.75;
/// How far from a projector the engine's numbers for its fall-off are taken at their word: from there its light goes on,
/// and gets less, as real light does.
const AT: f32 = 200.0;

/// A projector as a lamp, and the name of what it throws.
///
/// # Safety
/// The state's texture is a live one of the game's, or null.
unsafe fn thrown(state: &Flashlight) -> Option<(Lamp, String)> {
    type GetName = unsafe extern "C" fn(*mut c_void) -> *const c_char;
    let picture = if state.texture.is_null() {
        String::new()
    } else {
        // SAFETY: by the caller's word; the first of a texture's functions gives its name.
        unsafe {
            let texture = Interface::at(state.texture);
            let name = texture.function::<GetName>(0)(state.texture);
            (!name.is_null()).then(|| CStr::from_ptr(name))?.to_str().ok()?.to_owned()
        }
    };
    let [x, y, z, w] = state.turned;
    let along = [1.0 - 2.0 * (y * y + z * z), 2.0 * (x * y + z * w), 2.0 * (x * z - y * w)];
    let left = [2.0 * (x * y - z * w), 1.0 - 2.0 * (x * x + z * z), 2.0 * (y * z + x * w)];
    let up = [2.0 * (x * z + y * w), 2.0 * (y * z - x * w), 1.0 - 2.0 * (x * x + y * y)];
    let [across, down] = state.wide.map(|angle| (angle.to_radians() / 2.0).tan());
    // What the engine's shaders leave of it at the distance where lamps are taken at their word
    let left_there = (state.constant + state.linear / AT + state.square / (AT * AT)).min(1.0);
    let [red, green, blue, _] = state.color;
    let strength =
        [red, green, blue].map(|c| c * THROWN_SCALE * left_there * AT * AT * std::f32::consts::PI);
    let sound = |all: &[f32]| all.iter().all(|value| value.is_finite());
    if !sound(&state.origin) || !sound(&along) || !sound(&strength) || !sound(&[across, down]) {
        return None;
    }
    let lamp = Lamp {
        position: state.origin,
        strength,
        radius: world::BULB / 2.0,
        holder: state.near.clamp(1.0, 64.0),
        style: 0,
        beam: Beam::Picture {
            along,
            right: left.map(|part| -part * across),
            up: up.map(|part| part * down),
            picture: None,
        },
        ..Lamp::DARK
    };
    Some((lamp, picture))
}

/// Puts Specter's functions in front of the engine's, once.
pub fn step_in() {
    if REAL_DESTROY_SHADOW.get().is_some() {
        return;
    }
    let Some(manager) = interface("engine.dll", c"VEngineShadowMgr002") else { return };
    // SAFETY: the engine's object lives on, and its functions there have these signatures.
    unsafe {
        let _ = REAL_DESTROY_SHADOW.set(manager.function(DESTROY_SHADOW));
        let _ = REAL_UPDATE_FLASHLIGHT_STATE.set(manager.function(UPDATE_FLASHLIGHT_STATE));
        let object = manager.object();
        let new = destroy_shadow as DestroyShadow as *const c_void;
        vtable::replace(object, DESTROY_SHADOW, new);
        let new = update_flashlight_state as UpdateFlashlightState as *const c_void;
        vtable::replace(object, UPDATE_FLASHLIGHT_STATE, new);
    }
}

/// Each picture's frames, one after another.
type Pictures = HashMap<String, Option<Vec<Arc<Texture>>>>;
static PICTURES: OnceLock<Mutex<Pictures>> = OnceLock::new();

/// What a projector throws: the frame of it that the game shows now, of a picture that moves. Read from the game's files
/// by a thread of its own, so it may take some frames to be there.
fn picture(root: &Path, name: &str, frame: usize) -> Option<Arc<Texture>> {
    let pictures = PICTURES.get_or_init(Mutex::default);
    let mut known = pictures.lock().ok()?;
    if let Some(frames) = known.get(name) {
        let frames = frames.as_ref()?;
        return frames.get(frame % frames.len().max(1)).cloned();
    }
    known.insert(name.to_owned(), None);
    let (root, name) = (PathBuf::from(root), name.to_owned());
    std::thread::spawn(move || {
        let files = Files::open(&root).ok();
        let read = files.map(|files| world::frames(&files, &name, true)).unwrap_or_default();
        if read.is_empty() {
            say!("a lamp throws {name}, which is not to be found");
        } else if let Some(mut known) = PICTURES.get().and_then(|known| known.lock().ok()) {
            if read.len() > 1 {
                say!("a lamp throws {name}, which moves: {} frames", read.len());
            }
            known.insert(name, Some(read.into_iter().map(Arc::new).collect()));
        }
    });
    None
}

/// The projectors and flares there are now. Each keeps its place in the list.
pub fn lamps(root: &Path, into: &mut Vec<Lamp>) {
    let first = into.len();
    into.resize(first + FLARES, Lamp::DARK);
    flares(&mut into[first..]);
    let Ok(thrown) = THROWN.lock() else { return };
    into.extend(thrown.iter().map(|place| {
        let Some(thrown) = place else { return Lamp::DARK };
        let mut lamp = thrown.lamp.clone();
        if let Beam::Picture { picture: shown, .. } = &mut lamp.beam {
            *shown = picture(root, &thrown.picture, thrown.frame);
        }
        lamp
    }));
}

/// So many flares the engine has room for.
const FLARES: usize = 32;

fn flares(into: &mut [Lamp]) {
    type GetActive = unsafe extern "C" fn(*mut c_void, *mut *const Flare) -> i32;
    /// Where the engine keeps the first of them, as far as is known yet.
    static FIRST: Mutex<usize> = Mutex::new(usize::MAX);
    let effects = EFFECTS.get_or_init(|| interface("engine.dll", c"VEngineEffects001"));
    let (Some(effects), Ok(mut first)) = (effects, FIRST.lock()) else { return };
    let mut list = [std::ptr::null(); FLARES];
    // SAFETY: the function fills in at most as many as there is room for, and gives their number; the engine keeps all of
    // them in one row until the process ends.
    let found = unsafe {
        let count =
            effects.function::<GetActive>(GET_ACTIVE_DLIGHTS)(effects.object(), list.as_mut_ptr());
        &list[..usize::try_from(count).unwrap_or(0).min(FLARES)]
    };
    for flare in found {
        *first = (*first).min(*flare as usize);
    }
    for flare in found {
        let place = (*flare as usize - *first) / size_of::<Flare>();
        // SAFETY: as above.
        if let (Some(into), Some(flare)) = (into.get_mut(place), unsafe { flare.as_ref() }) {
            *into = lamp(flare);
        }
    }
}

fn lamp(flare: &Flare) -> Lamp {
    // On a white surface the engine makes of it: its colour, by the square of how far it reaches over that of the distance,
    // less one, by 1/255. That it ends there is left out
    let bright = f32::from(flare.power).exp2() / 255.0 * std::f32::consts::PI / 255.0;
    let reach = flare.radius.max(0.0);
    let strength = flare.color.map(|c| f32::from(c) * bright * reach * reach);
    let beam = if flare.outer > 0.0 && flare.outer < 180.0 {
        let [inner, outer] = [flare.inner, flare.outer].map(|angle| angle.to_radians().cos());
        Beam::Cone { along: flare.along, inner, outer, power: 1.0 }
    } else {
        Beam::AllRound
    };
    Lamp {
        position: flare.origin,
        strength,
        radius: world::BULB,
        holder: HOLDER,
        style: u32::try_from(flare.style).unwrap_or(0),
        beam,
        ..Lamp::DARK
    }
}

/// How bright the lamps are now that follow each of the engine's patterns: letters, ten a second, `m` being their own
/// strength.
pub fn flickers(into: &mut Vec<f32>) {
    type FindTable = unsafe extern "C" fn(*mut c_void, *const c_char) -> *mut c_void;
    type Number = unsafe extern "C" fn(*mut c_void) -> i32;
    type UserData = unsafe extern "C" fn(*mut c_void, i32, *mut i32) -> *const u8;
    static START: OnceLock<Instant> = OnceLock::new();
    const A_SECOND: f32 = 10.0;
    let tables = TABLES.get_or_init(|| interface("engine.dll", c"VEngineClientStringTable001"));
    let Some(tables) = tables else { return };
    let now = (START.get_or_init(Instant::now).elapsed().as_secs_f32() * A_SECOND) as usize;
    // SAFETY: the engine's functions have these signatures; a pattern is as long as it says, and stays there until the
    // game changes it, which is on this thread.
    unsafe {
        let object = tables.object();
        let table = tables.function::<FindTable>(FIND_TABLE)(object, c"lightstyles".as_ptr());
        if table.is_null() {
            return;
        }
        let table = Interface::at(table);
        let count = table.function::<Number>(GET_NUM_STRINGS)(table.object()).clamp(0, 64);
        for number in 0..count {
            let mut length = 0;
            let data = table.function::<UserData>(GET_STRING_USER_DATA)(
                table.object(),
                number,
                &mut length,
            );
            let pattern = match usize::try_from(length) {
                Ok(length) if !data.is_null() => std::slice::from_raw_parts(data, length),
                _ => &[],
            };
            into.push(step(pattern, now));
        }
    }
}

fn step(pattern: &[u8], now: usize) -> f32 {
    let end = pattern.iter().position(|letter| *letter == 0).unwrap_or(pattern.len());
    match &pattern[..end] {
        [] => 1.0,
        letters => {
            let letter = letters[now % letters.len()];
            f32::from(letter.saturating_sub(b'a')) / f32::from(b'm' - b'a')
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn patterns_go_round() {
        assert_eq!(step(b"", 5), 1.0);
        assert_eq!(step(b"m\0", 5), 1.0);
        assert_eq!(step(b"amy", 3), 0.0);
        assert_eq!(step(b"amy\0zz", 5), 2.0);
    }

    #[test]
    fn a_projector_looks_where_it_is_turned() {
        // Half a turn around the axis up, then straight ahead
        for (turned, ahead) in
            [([0.0, 0.0, 1.0, 0.0], [-1.0, 0.0, 0.0]), ([0.0, 0.0, 0.0, 1.0], [1.0, 0.0, 0.0])]
        {
            let state = Flashlight {
                origin: [1.0, 2.0, 3.0],
                turned,
                near: 4.0,
                far: 750.0,
                wide: [90.0, 90.0],
                square: 0.0,
                linear: 100.0,
                constant: 0.0,
                color: [1.0; 4],
                texture: std::ptr::null_mut(),
                frame: 0,
            };
            // SAFETY: there is no texture.
            let (lamp, _) = unsafe { thrown(&state) }.unwrap();
            let Beam::Picture { along, right, up, .. } = lamp.beam else { panic!() };
            let near =
                |a: [f32; 3], b: [f32; 3]| a.iter().zip(b).all(|(a, b)| (a - b).abs() < 1e-5);
            assert!(near(along, ahead) && near(up, [0.0, 0.0, 1.0]));
            assert!(near(right, [0.0, -ahead[0], 0.0]));
        }
    }
}
