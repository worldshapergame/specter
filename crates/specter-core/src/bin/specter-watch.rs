//! Wait asleep for the game. A native crash cannot run code in the game itself.
#![cfg_attr(windows, windows_subsystem = "windows")]

fn main() {
    #[cfg(windows)]
    if let Some(name) = std::env::args().nth(1) {
        let _ = specter_core::log::watch(&name);
    }
}
