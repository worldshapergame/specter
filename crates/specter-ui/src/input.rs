//! The keyboard and the mouse, heard before the game hears them. Numpad 8 opens and closes the menu; while it is open, what
//! is pressed goes to the menu and not to the game. It works the same in any game, and from the bridge's host process for
//! 32-bit games, since low-level hooks hear the whole desktop: they only act while the game's window is in front.
//!
//! Numpad 8 is known by its place on the keyboard, scan code 0x48 without the extended flag: the same key with NumLock on
//! (VK_NUMPAD8) or off (VK_UP), and never the arrow key Up, which has the flag. While the menu is open, keys and buttons
//! going down are kept from the game, and those going up are let through, so that nothing stays held in it. Alt and the
//! Windows keys pass, and so does anything pressed with Alt (Alt+Tab).

use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, AtomicIsize, Ordering::Relaxed};

/// Something the menu was told.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Event {
    /// Numpad 8.
    Toggle,
    /// The mouse moved so far, in the desktop's pixels.
    Move(i32, i32),
    /// A button went down or up: 0 left, 1 right, 2 middle.
    Button(u8, bool),
    /// The wheel turned, in notches (up is more).
    Wheel(f32),
    /// A key went down, with the letter it types, if any.
    Key(u16, Option<char>),
}

/// The key that opens the menu, by where it is: scan code 0x48 without the extended flag.
pub fn is_menu_key(scan: u32, extended: bool) -> bool {
    scan == 0x48 && !extended
}

/// What the hooks share with the game's thread.
static OPEN: AtomicBool = AtomicBool::new(false);
/// While a value is being typed, numpad 8 types 8.
static TYPING: AtomicBool = AtomicBool::new(false);
static WINDOW: AtomicIsize = AtomicIsize::new(0);
static HELD: AtomicBool = AtomicBool::new(false);
static EVENTS: Mutex<Vec<Event>> = Mutex::new(Vec::new());
/// There are events: one load a frame while nothing happens.
static PENDING: AtomicBool = AtomicBool::new(false);

fn tell(event: Event) {
    if let Ok(mut events) = EVENTS.lock()
        && events.len() < 4096
    {
        events.push(event);
        PENDING.store(true, Relaxed);
    }
}

/// What happened since the last call.
pub fn events() -> Vec<Event> {
    if !PENDING.swap(false, Relaxed) {
        return Vec::new();
    }
    EVENTS.lock().map(|mut events| std::mem::take(&mut *events)).unwrap_or_default()
}

pub fn is_open() -> bool {
    OPEN.load(Relaxed)
}

pub fn set_open(open: bool) {
    OPEN.store(open, Relaxed);
}

pub fn set_typing(typing: bool) {
    TYPING.store(typing, Relaxed);
}

#[cfg(windows)]
mod hooks {
    use super::*;
    use windows_sys::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, WPARAM};
    use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
    use windows_sys::Win32::System::Threading::GetCurrentThreadId;
    use windows_sys::Win32::UI::Input::KeyboardAndMouse::{
        GetAsyncKeyState, GetKeyState, GetKeyboardLayout, ToUnicodeEx, VK_CAPITAL, VK_CONTROL,
        VK_LMENU, VK_LWIN, VK_MENU, VK_RMENU, VK_RWIN, VK_SHIFT,
    };
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        CallNextHookEx, GA_ROOT, GetAncestor, GetCursorPos, GetForegroundWindow, GetMessageW,
        GetWindowThreadProcessId, HC_ACTION, KBDLLHOOKSTRUCT, LLKHF_ALTDOWN, LLKHF_EXTENDED, MSG,
        MSLLHOOKSTRUCT, SetWindowsHookExW, WH_KEYBOARD_LL, WH_MOUSE_LL, WM_KEYDOWN, WM_LBUTTONDOWN,
        WM_LBUTTONUP, WM_MBUTTONDOWN, WM_MBUTTONUP, WM_MOUSEHWHEEL, WM_MOUSEMOVE, WM_MOUSEWHEEL,
        WM_RBUTTONDOWN, WM_RBUTTONUP, WM_SYSKEYDOWN, WM_XBUTTONDOWN,
    };

    const PASS: LRESULT = 0;
    const KEEP: LRESULT = 1;

    pub fn zoom_held() -> bool {
        // SAFETY: only query the key while this window is in front.
        in_front() && !is_open() && unsafe { GetAsyncKeyState(i32::from(b'B')) < 0 }
    }

    fn in_front() -> bool {
        let window = WINDOW.load(Relaxed);
        // SAFETY: plain questions about windows, which may be gone: then they answer null.
        window != 0 && unsafe { GetAncestor(GetForegroundWindow(), GA_ROOT) } as isize == window
    }

    fn letter(virtual_key: u32, scan: u32) -> Option<char> {
        let mut state = [0u8; 256];
        // SAFETY: plain questions about the keyboard, with buffers of the sizes passed.
        unsafe {
            for key in [VK_SHIFT, VK_CONTROL, VK_MENU] {
                if GetAsyncKeyState(i32::from(key)) < 0 {
                    state[usize::from(key)] = 0x80;
                }
            }
            state[usize::from(VK_CAPITAL)] = (GetKeyState(i32::from(VK_CAPITAL)) & 1) as u8;
            let thread = GetWindowThreadProcessId(GetForegroundWindow(), std::ptr::null_mut());
            let mut typed = [0u16; 4];
            // (4: the keyboard's state is not changed, so dead keys stay as they were for the game)
            let count = ToUnicodeEx(
                virtual_key,
                scan,
                state.as_ptr(),
                typed.as_mut_ptr(),
                typed.len() as i32,
                4,
                GetKeyboardLayout(thread),
            );
            (count == 1)
                .then(|| char::from_u32(u32::from(typed[0])))
                .flatten()
                .filter(|c| !c.is_control())
        }
    }

    unsafe extern "system" fn keys(code: i32, kind: WPARAM, about: LPARAM) -> LRESULT {
        let answer = (|| {
            if code != HC_ACTION as i32 || !in_front() {
                return PASS;
            }
            // SAFETY: for HC_ACTION, `about` points at the key's description.
            let key = unsafe { &*(about as *const KBDLLHOOKSTRUCT) };
            let down = matches!(kind as u32, WM_KEYDOWN | WM_SYSKEYDOWN);
            let open = OPEN.load(Relaxed);
            if is_menu_key(key.scanCode, key.flags & LLKHF_EXTENDED != 0)
                && !(open && TYPING.load(Relaxed))
            {
                // (held down, the key repeats; it counts once)
                if down && !HELD.swap(true, Relaxed) {
                    tell(Event::Toggle);
                } else if !down {
                    HELD.store(false, Relaxed);
                }
                return KEEP;
            }
            let passes = [VK_MENU, VK_LMENU, VK_RMENU, VK_LWIN, VK_RWIN]
                .contains(&(key.vkCode as u16))
                || key.flags & LLKHF_ALTDOWN != 0;
            if !open || !down || passes {
                return PASS;
            }
            tell(Event::Key(key.vkCode as u16, letter(key.vkCode, key.scanCode)));
            KEEP
        })();
        if answer == KEEP {
            return KEEP;
        }
        // SAFETY: as the hook's own rules ask.
        unsafe { CallNextHookEx(std::ptr::null_mut(), code, kind, about) }
    }

    unsafe extern "system" fn mouse(code: i32, kind: WPARAM, about: LPARAM) -> LRESULT {
        let answer = (|| {
            if code != HC_ACTION as i32 || !OPEN.load(Relaxed) || !in_front() {
                return PASS;
            }
            // SAFETY: for HC_ACTION, `about` points at the mouse's description.
            let event = unsafe { &*(about as *const MSLLHOOKSTRUCT) };
            let notches = || f32::from((event.mouseData >> 16) as i16) / 120.0;
            match kind as u32 {
                WM_MOUSEMOVE => {
                    // The pointer stays where it is while the menu is open; how far it would have gone is the motion
                    let mut now = POINT { x: 0, y: 0 };
                    // SAFETY: a plain question with a place for the answer.
                    unsafe { GetCursorPos(&mut now) };
                    tell(Event::Move(event.pt.x - now.x, event.pt.y - now.y));
                    KEEP
                }
                WM_LBUTTONDOWN => (tell(Event::Button(0, true)), KEEP).1,
                WM_RBUTTONDOWN => (tell(Event::Button(1, true)), KEEP).1,
                WM_MBUTTONDOWN => (tell(Event::Button(2, true)), KEEP).1,
                WM_LBUTTONUP => (tell(Event::Button(0, false)), PASS).1,
                WM_RBUTTONUP => (tell(Event::Button(1, false)), PASS).1,
                WM_MBUTTONUP => (tell(Event::Button(2, false)), PASS).1,
                WM_MOUSEWHEEL => (tell(Event::Wheel(notches())), KEEP).1,
                WM_MOUSEHWHEEL | WM_XBUTTONDOWN => KEEP,
                _ => PASS,
            }
        })();
        if answer == KEEP {
            return KEEP;
        }
        // SAFETY: as the hook's own rules ask.
        unsafe { CallNextHookEx(std::ptr::null_mut(), code, kind, about) }
    }

    /// Starts hearing keys for `window` (any of the game's, its root is taken), on a thread of its own.
    pub fn listen(window: isize) {
        // SAFETY: a plain question about a window.
        let root = unsafe { GetAncestor(window as HWND, GA_ROOT) } as isize;
        WINDOW.store(if root != 0 { root } else { window }, Relaxed);
        static STARTED: AtomicBool = AtomicBool::new(false);
        if STARTED.swap(true, Relaxed) {
            return;
        }
        let work = || {
            // SAFETY: the hooks' functions live as long as the process; the loop below lets Windows call them.
            unsafe {
                let module = GetModuleHandleW(std::ptr::null());
                let keyboard = SetWindowsHookExW(WH_KEYBOARD_LL, Some(keys), module, 0);
                let pointer = SetWindowsHookExW(WH_MOUSE_LL, Some(mouse), module, 0);
                if keyboard.is_null() || pointer.is_null() {
                    specter_core::say!("the menu hears no keys (thread {})", GetCurrentThreadId());
                    return;
                }
                let mut message: MSG = std::mem::zeroed();
                while GetMessageW(&mut message, std::ptr::null_mut(), 0, 0) > 0 {}
            }
        };
        if let Err(error) = std::thread::Builder::new().name("specter menu keys".into()).spawn(work)
        {
            specter_core::say!("the menu hears no keys: {error}");
        }
    }
}

#[cfg(windows)]
pub use hooks::{listen, zoom_held};

#[cfg(not(windows))]
pub fn zoom_held() -> bool { false }

#[cfg(not(windows))]
pub fn listen(_window: isize) {}

/// Feeds events as if they were heard, for tests and for pictures of a game that is not in front.
pub fn feed(event: Event) {
    tell(event);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn numpad_8_not_up() {
        assert!(is_menu_key(0x48, false));
        assert!(!is_menu_key(0x48, true), "the arrow key Up");
        assert!(!is_menu_key(0x47, false), "numpad 7");
    }
}
