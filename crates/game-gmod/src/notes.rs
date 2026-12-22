//! What the engine's draws are, told to the thread they come to Direct3D on. That may be another one than the engine
//! thinks on: it then lines all calls up, and they are made while it is at the next frame already. So what is to be known
//! of them goes the same way: a note is a render state with a value no game gives one, sent between the engine's calls, and
//! taken out where it arrives.

use crate::live::{Interface, interface};
use specter_core::game::Drawing;
use specter_core::say;
use specter_core::scene::Lamp;
use std::collections::VecDeque;
use std::ffi::c_void;
use std::sync::atomic::{AtomicBool, AtomicU8, AtomicU32, Ordering::Relaxed};
use std::sync::{Mutex, OnceLock};
use windows_sys::Win32::System::Threading::GetCurrentThreadId;

pub type Rows = [[f32; 4]; 4];

pub enum Note {
    /// The draws from here on are these.
    Draws(Drawing),
    /// The world was looked at with this matrix.
    View(Rows),
    /// The lamps that come, go and move, and how bright the flickering ones are.
    Lamps(Vec<Lamp>, Vec<f32>),
}

/// Places in IMaterialSystem's table and in IMatRenderContext's.
const GET_RENDER_CONTEXT: usize = 98;
const SET_STENCIL_REFERENCE_VALUE: usize = 120;
/// Direct3D 9's number for what that sets.
const STENCIL_REFERENCE: u32 = 57;
/// What the upper half of it is in a note; the lower is the note's number.
const SIGN: u32 = 0x5bec_0000;
const SIGNED: u32 = 0xffff_0000;

/// The thread the game talks to Direct3D on.
static DRAWS: AtomicU32 = AtomicU32::new(0);
/// Notes do arrive there.
static ARRIVE: AtomicBool = AtomicBool::new(false);
/// Those on their way, each with its number.
static SENT: Mutex<(u32, VecDeque<(u32, Note)>)> = Mutex::new((0, VecDeque::new()));

// What the last ones said
static NOW: AtomicU8 = AtomicU8::new(Drawing::Usual as u8);
static VIEW: Mutex<Option<Rows>> = Mutex::new(None);
static LAMPS: Mutex<Option<(Vec<Lamp>, Vec<f32>)>> = Mutex::new(None);

/// This is the thread the game talks to Direct3D on.
pub fn draws_here() {
    // SAFETY: only asks Windows for a number.
    DRAWS.store(unsafe { GetCurrentThreadId() }, Relaxed);
}

/// Whether what is said now is heard at once.
pub fn here() -> bool {
    // SAFETY: as above.
    unsafe { GetCurrentThreadId() == DRAWS.load(Relaxed) }
}

/// Whether what is said now is heard at the right draw.
pub fn heard() -> bool {
    here() || ARRIVE.load(Relaxed)
}

/// # Safety
/// This is where the engine makes its own calls for a picture.
pub unsafe fn send(note: Note) {
    if here() {
        return read(note);
    }
    type RenderContext = unsafe extern "C" fn(*mut c_void) -> *mut c_void;
    type SetValue = unsafe extern "C" fn(*mut c_void, u32);
    static MATERIALS: OnceLock<Option<Interface>> = OnceLock::new();
    let materials =
        MATERIALS.get_or_init(|| interface("materialsystem.dll", c"VMaterialSystem080"));
    let Some(materials) = materials else { return };
    let Ok(mut sent) = SENT.lock() else { return };
    // (nobody takes them while Specter's picture is off)
    const MOST: usize = 1024;
    if sent.1.len() >= MOST {
        sent.1.clear();
    }
    let number = sent.0 & !SIGNED;
    sent.0 = number + 1;
    sent.1.push_back((number, note));
    drop(sent);
    // SAFETY: the engine's functions have these signatures. The second lines a call up, for the thread that draws.
    unsafe {
        let context = materials.function::<RenderContext>(GET_RENDER_CONTEXT)(materials.object());
        if !context.is_null() {
            let context = Interface::at(context);
            context.function::<SetValue>(SET_STENCIL_REFERENCE_VALUE)(
                context.object(),
                SIGN | number,
            );
        }
    }
}

/// The game sets a render state. True if that was a note, which is nothing to Direct3D.
pub fn arrives(state: u32, value: u32) -> bool {
    if state != STENCIL_REFERENCE || value & SIGNED != SIGN {
        return false;
    }
    if !ARRIVE.swap(true, Relaxed) {
        say!("the game draws on a thread of its own");
    }
    let number = value & !SIGNED;
    let Ok(mut sent) = SENT.lock() else { return true };
    // (one that was left out on the way was before it; and one that is set again, as after a reset, is not among them)
    if let Some(at) = sent.1.iter().position(|(other, _)| *other == number) {
        let notes: Vec<_> = sent.1.drain(..=at).map(|(_, note)| note).collect();
        drop(sent);
        notes.into_iter().for_each(read);
    }
    true
}

fn read(note: Note) {
    match note {
        Note::Draws(what) => NOW.store(what as u8, Relaxed),
        Note::View(matrix) => {
            if let Ok(mut view) = VIEW.lock() {
                *view = Some(matrix);
            }
        }
        Note::Lamps(mut lamps, flickers) => {
            if let Ok(mut last) = LAMPS.lock() {
                // Multiple views may arrive before the renderer consumes
                // the frame. Do not lose a point light that already expired.
                if let Some((earlier, _)) = last.as_ref() {
                    for (now, before) in lamps.iter_mut().zip(earlier) {
                        if now.strength == [0.0; 3] && before.strength != [0.0; 3]
                            && matches!(before.beam, specter_core::scene::Beam::AllRound)
                        {
                            *now = before.clone();
                        }
                    }
                }
                *last = Some((lamps, flickers));
            }
        }
    }
}

pub fn drawing() -> Drawing {
    match NOW.load(Relaxed) {
        now if now == Drawing::Lasting as u8 => Drawing::Lasting,
        now if now == Drawing::Own as u8 => Drawing::Own,
        _ => Drawing::Usual,
    }
}

/// Each is given once.
pub fn view() -> Option<Rows> {
    VIEW.lock().ok()?.take()
}

/// Those of the frame that is being drawn, if anybody said.
pub fn lamps() -> Option<(Vec<Lamp>, Vec<f32>)> {
    LAMPS.lock().ok()?.take()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn notes_come_in_order() {
        let view = [[7.0; 4]; 4];
        *SENT.lock().unwrap() = (
            3,
            VecDeque::from([
                (0, Note::View([[1.0; 4]; 4])),
                (1, Note::Draws(Drawing::Own)),
                (2, Note::View(view)),
            ]),
        );
        assert!(!arrives(STENCIL_REFERENCE, 1));
        assert!(!arrives(STENCIL_REFERENCE + 1, SIGN));
        // The first was lost; the second brings what it said too
        assert!(arrives(STENCIL_REFERENCE, SIGN | 1));
        assert_eq!(drawing(), Drawing::Own);
        assert!(super::view().is_some());
        assert!(arrives(STENCIL_REFERENCE, SIGN | 1));
        assert!(super::view().is_none());
        assert!(arrives(STENCIL_REFERENCE, SIGN | 2));
        assert_eq!(super::view(), Some(view));
    }
}
