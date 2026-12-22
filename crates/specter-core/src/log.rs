//! Write each line straight to disk. A game's log also has a private name until
//! its exit is accounted for, so a restart never truncates the previous crash.

use std::fs::{self, File};
use std::io::{self, Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};
use std::time::{Instant, SystemTime, UNIX_EPOCH};

struct Log {
    file: Mutex<Option<File>>,
    path: PathBuf,
    start: Instant,
}

static LOG: OnceLock<Log> = OnceLock::new();
const END: &[u8] = b"\nSpecter unloaded\n";

fn sessions() -> PathBuf {
    crate::home::dir().join("specter-sessions")
}

fn open(game: bool) -> Log {
    let start = Instant::now();
    let now = SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default();
    let latest = crate::home::dir().join("specter.log");
    let mut path = latest.clone();
    if game && fs::create_dir_all(sessions()).is_ok() {
        path = sessions().join(format!("{}-{}.log", std::process::id(), now.as_nanos()));
    }
    let mut options = File::options();
    options.write(true).create_new(true);
    // Allow snapshots, but never let recovery claim a still-running session.
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        options.share_mode(1 | 4); // FILE_SHARE_READ | FILE_SHARE_DELETE
    }
    // Unlink only the public name. An interrupted run still has its private name.
    let _ = fs::remove_file(&latest);
    let mut file = options.open(&path).ok();
    if let Some(file) = &mut file {
        let _ = writeln!(
            file,
            "    0.000  begun at {:.3}  Specter {}  pid {}",
            now.as_secs_f64(),
            crate::VERSION,
            std::process::id()
        );
        if path != latest {
            let _ = fs::hard_link(&path, latest);
        }
    }
    Log { file: Mutex::new(file), path, start }
}

fn log() -> &'static Log {
    LOG.get_or_init(|| open(false))
}

pub fn attach() {
    LOG.get_or_init(|| open(true));
}

pub fn detach() {
    // Never wait on another thread during process teardown.
    if let Some(log) = LOG.get()
        && let Ok(mut slot) = log.file.try_lock()
        && let Some(mut file) = slot.take()
    {
        let _ = file.write_all(END);
    }
}

pub fn start() {
    let log = log();
    std::panic::set_hook(Box::new(move |what| {
        // The panic might be inside a log write. Never re-enter the log mutex.
        let report = format!("Specter panicked: {what}\n");
        if let Ok(mut slot) = log.file.try_lock()
            && let Some(file) = slot.as_mut()
        {
            let _ = file.write_all(report.as_bytes());
        }
        let _ = fs::write(log.path.with_extension("txt"), &report);
        if snapshot(&log.path, Some(&report)).is_ok() {
            let _ = fs::write(log.path.with_extension("sent"), []);
        }
    }));
    crate::say!("Specter {} in {}", crate::VERSION, crate::home::dir().display());
    #[cfg(windows)]
    if let Some(name) = log.path.file_name().filter(|_| log.path.starts_with(sessions())) {
        use std::os::windows::process::CommandExt;
        use std::process::{Command, Stdio};
        let watcher = crate::home::dir().join("specter-watch.exe");
        if let Err(error) = Command::new(watcher)
            .arg(name)
            .creation_flags(0x08000000)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
        {
            crate::say!("Crash watcher unavailable ({error}), recovery at next start");
        }
    }
    // If even the watcher was interrupted, or the Desktop wasn't writable, retry.
    if let Ok(entries) = fs::read_dir(sessions()) {
        for entry in entries.flatten() {
            let path = entry.path();
            if path != log.path
                && path.file_name().and_then(|n| n.to_str()).and_then(session_pid).is_some()
                && entry.file_type().is_ok_and(|kind| kind.is_file())
                && let Ok(true) = finish(&path, None)
            {
                crate::say!("Recovered previous crash logs to Desktop/Specter crashes");
            }
        }
    }
}

fn desktop() -> io::Result<PathBuf> {
    // Also lets Proton's launcher supply the Linux user's actual Desktop.
    if let Some(path) =
        std::env::var_os("SPECTER_DESKTOP").map(PathBuf::from).filter(|p| p.is_absolute())
    {
        return Ok(path);
    }
    #[cfg(windows)]
    {
        use std::os::windows::ffi::OsStringExt;
        use windows_sys::Win32::UI::Shell::{CSIDL_DESKTOPDIRECTORY, SHGetFolderPathW};
        let mut path = [0u16; 260];
        // SAFETY: the shell gets a MAX_PATH buffer and the current user's token.
        if unsafe {
            SHGetFolderPathW(
                std::ptr::null_mut(),
                CSIDL_DESKTOPDIRECTORY as i32,
                std::ptr::null_mut(),
                0,
                path.as_mut_ptr(),
            )
        } == 0
            && let Some(end) = path.iter().position(|&c| c == 0).filter(|&n| n > 0)
        {
            return Ok(std::ffi::OsString::from_wide(&path[..end]).into());
        }
    }
    std::env::var_os(if cfg!(windows) { "USERPROFILE" } else { "HOME" })
        .map(|home| PathBuf::from(home).join("Desktop"))
        .ok_or_else(|| io::Error::other("Desktop not found"))
}

#[cfg(windows)]
fn stamp() -> String {
    let mut t = windows_sys::Win32::Foundation::SYSTEMTIME::default();
    // SAFETY: t is writable for the duration of this call.
    unsafe { windows_sys::Win32::System::SystemInformation::GetLocalTime(&mut t) };
    format!(
        "{:04}-{:02}-{:02} {:02}-{:02}-{:02}.{:03}",
        t.wYear, t.wMonth, t.wDay, t.wHour, t.wMinute, t.wSecond, t.wMilliseconds
    )
}

#[cfg(not(windows))]
fn stamp() -> String {
    SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default().as_millis().to_string()
}

fn snapshot(path: &Path, report: Option<&str>) -> io::Result<()> {
    let mut source = File::open(path)?;
    let len = source.metadata()?.len();
    let mut desktop = desktop()?;
    if report.is_some() {
        desktop.push("Specter crashes");
    }
    fs::create_dir_all(&desktop)?;
    let kind = if report.is_some() { "Specter crash" } else { "Specter logs" };
    let base = format!("{kind} {}", stamp());
    let mut dir = desktop.join(&base);
    for n in 2.. {
        match fs::create_dir(&dir) {
            Ok(()) => break,
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists => {
                dir = desktop.join(format!("{base} ({n})"))
            }
            Err(e) => return Err(e),
        }
    }
    let mut out = File::create(dir.join("specter.log"))?;
    io::copy(&mut (&mut source).take(len), &mut out)?;
    if let Some(report) = report {
        fs::write(dir.join("crash.txt"), report)?;
    }
    Ok(())
}

pub fn export() -> io::Result<()> {
    let log = log();
    crate::say!("Export logs pressed");
    snapshot(&log.path, None)?;
    crate::say!("Specter logs saved to Desktop");
    Ok(())
}

// Opening for write excludes live games and other recovery attempts. Keep the
// original until the entire copy (including its explanation) has succeeded.
fn finish(path: &Path, exit: Option<u32>) -> io::Result<bool> {
    let mut options = File::options();
    options.read(true).write(true);
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        options.share_mode(1 | 4); // FILE_SHARE_READ | FILE_SHARE_DELETE
    }
    let mut file = options.open(path)?;
    let mut tail = [0; END.len()];
    let unloaded = file.seek(SeekFrom::End(-(END.len() as i64))).is_ok()
        && file.read_exact(&mut tail).is_ok()
        && tail == END;
    let report = path.with_extension("txt");
    let sent = path.with_extension("sent");
    let crashed = !sent.exists() && (report.exists() || exit.map_or(!unloaded, |code| code != 0));
    if crashed {
        if !report.exists() {
            let reason = match exit {
                Some(code) => format!("The game exited with code 0x{code:08X}."),
                None => "The previous session ended without unloading Specter.".into(),
            };
            fs::write(&report, format!("{reason}\nSession: {}\n", path.display()))?;
        }
        snapshot(path, Some(&fs::read_to_string(&report)?))?;
    }
    fs::remove_file(path)?;
    let _ = fs::remove_file(report);
    let _ = fs::remove_file(sent);
    Ok(crashed)
}

fn session_pid(name: &str) -> Option<u32> {
    let (pid, at) = name.strip_suffix(".log")?.split_once('-')?;
    at.parse::<u128>().ok()?;
    pid.parse().ok()
}

#[cfg(windows)]
pub fn watch(name: &str) -> io::Result<()> {
    use windows_sys::Win32::Foundation::CloseHandle;
    use windows_sys::Win32::System::Threading::{
        GetExitCodeProcess, INFINITE, OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION,
        PROCESS_SYNCHRONIZE, WaitForSingleObject,
    };
    let pid = session_pid(name).ok_or_else(|| io::Error::other("bad session"))?;
    let path = sessions().join(name);
    if !path.is_file() {
        return Ok(());
    }
    // SAFETY: wait only on our own game handle and close it once.
    let exit = unsafe {
        let handle = OpenProcess(PROCESS_SYNCHRONIZE | PROCESS_QUERY_LIMITED_INFORMATION, 0, pid);
        if handle.is_null() {
            None
        } else {
            let mut code = 0;
            let known = WaitForSingleObject(handle, INFINITE) == 0
                && GetExitCodeProcess(handle, &mut code) != 0;
            CloseHandle(handle);
            known.then_some(code)
        }
    };
    finish(&path, exit)?;
    Ok(())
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
