//! The mouse as it moves, read beside the game.
//!
//! A game reads the mouse its own way (raw input mostly), and a process can register for raw input only once, so
//! Specter does not: a low-level mouse hook on a thread of its own sees every move before any window does, and adds it
//! up. The counts are those the pointer would move by, which the fit in `follow` turns into the camera's turning.

use std::sync::atomic::{AtomicBool, AtomicI64, Ordering::Relaxed};

static X: AtomicI64 = AtomicI64::new(0);
static Y: AtomicI64 = AtomicI64::new(0);
static RUNS: AtomicBool = AtomicBool::new(false);

/// All the mouse has moved since it was first read, in counts; `None` where it cannot be read.
pub fn total() -> Option<[f64; 2]> {
    start();
    RUNS.load(Relaxed).then(|| [X.load(Relaxed) as f64, Y.load(Relaxed) as f64])
}

#[cfg(windows)]
fn start() {
    use specter_core::say;
    use std::sync::Once;
    use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        DispatchMessageW, GetMessageW, MSG, SetWindowsHookExW, TranslateMessage, WH_MOUSE_LL,
    };
    static STARTED: Once = Once::new();
    STARTED.call_once(|| {
        let thread = std::thread::Builder::new().name("specter mouse".into()).spawn(|| {
            // SAFETY: the hook is this module's function, alive as long as the process; the loop below keeps
            // the thread answering it.
            unsafe {
                let hook = SetWindowsHookExW(
                    WH_MOUSE_LL,
                    Some(moved),
                    GetModuleHandleW(std::ptr::null()),
                    0,
                );
                if hook.is_null() {
                    say!("the mouse cannot be read beside the game: no late warp");
                    return;
                }
                RUNS.store(true, Relaxed);
                let mut message: MSG = std::mem::zeroed();
                while GetMessageW(&mut message, std::ptr::null_mut(), 0, 0) > 0 {
                    TranslateMessage(&message);
                    DispatchMessageW(&message);
                }
                RUNS.store(false, Relaxed);
            }
        });
        if let Err(error) = thread {
            say!("the mouse's thread did not start ({error}): no late warp");
        }
    });
}

#[cfg(not(windows))]
fn start() {}

#[cfg(windows)]
unsafe extern "system" fn moved(
    code: i32,
    what: windows_sys::Win32::Foundation::WPARAM,
    info: windows_sys::Win32::Foundation::LPARAM,
) -> windows_sys::Win32::Foundation::LRESULT {
    use windows_sys::Win32::Foundation::POINT;
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        CallNextHookEx, GetCursorPos, HC_ACTION, MSLLHOOKSTRUCT, WM_MOUSEMOVE,
    };
    // SAFETY: as Windows calls a low-level mouse hook: `info` is its MSLLHOOKSTRUCT for HC_ACTION.
    unsafe {
        if code == HC_ACTION as i32 && what as u32 == WM_MOUSEMOVE {
            let info = &*(info as *const MSLLHOOKSTRUCT);
            // (where the pointer goes, less where it is: what this move is, however the game puts it back)
            let mut at = POINT { x: 0, y: 0 };
            if GetCursorPos(&mut at) != 0 {
                X.fetch_add(i64::from(info.pt.x - at.x), Relaxed);
                Y.fetch_add(i64::from(info.pt.y - at.y), Relaxed);
            }
        }
        CallNextHookEx(std::ptr::null_mut(), code, what, info)
    }
}

/// Whether the pointer is shown: a menu is open (the game's or Specter's), and the camera does not follow the mouse.
pub fn pointer_shown() -> bool {
    #[cfg(windows)]
    {
        use windows_sys::Win32::UI::WindowsAndMessaging::{
            CURSOR_SHOWING, CURSORINFO, GetCursorInfo,
        };
        // SAFETY: plain numbers and a handle, all of which may be nought; the struct is as large as it says.
        let known = unsafe {
            let mut info: CURSORINFO = std::mem::zeroed();
            info.cbSize = size_of::<CURSORINFO>() as u32;
            (GetCursorInfo(&mut info) != 0).then_some(info)
        };
        let Some(info) = known else { return false };
        info.flags & CURSOR_SHOWING != 0
    }
    #[cfg(not(windows))]
    {
        false
    }
}
