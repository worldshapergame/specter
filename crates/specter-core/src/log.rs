//! `specter.log`, next to Specter's DLL. Written anew at each start; a write that fails is dropped, since a log must
//! never stop a game.

use std::fs::File;
use std::io::Write;
use std::sync::{Mutex, OnceLock};
use std::time::Instant;

struct Log {
    file: Mutex<Option<File>>,
    start: Instant,
}

fn log() -> &'static Log {
    static LOG: OnceLock<Log> = OnceLock::new();
    LOG.get_or_init(|| Log {
        file: Mutex::new(File::create(crate::home::dir().join("specter.log")).ok()),
        start: Instant::now(),
    })
}

pub fn line(text: std::fmt::Arguments) {
    let log = log();
    let seconds = log.start.elapsed().as_secs_f64();
    if let Ok(mut file) = log.file.lock()
        && let Some(file) = file.as_mut()
    {
        let _ = writeln!(file, "{seconds:9.3}  {text}");
    }
}

/// Writes one line to `specter.log`, with the seconds since the start.
#[macro_export]
macro_rules! say {
    ($($arg:tt)*) => { $crate::log::line(format_args!($($arg)*)) };
}
