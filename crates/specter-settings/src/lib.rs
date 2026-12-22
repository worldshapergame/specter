//! What can be chosen about Specter while it runs.
//!
//! Each knob has a name, which is also the environment variable that sets it. [`var`] answers as the environment did
//! before the menu existed, so whoever reads a knob reads it as it always has: the environment first, which wins
//! so that test runs stay the same, then what the menu set and kept in `specter_settings.txt` beside Specter's DLL.
//! The file is read again whenever it changes on disk, so another program can retune a game that runs. Readers look
//! at [`generation`] each frame, which costs one load, and read again when it has changed.

pub mod knobs;
pub mod store;

pub use knobs::{Effect, KNOBS, Kind, Knob, Refusal, knob};
pub use store::{Presets, Values, preset_name};

use specter_core::{home, say};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering::Relaxed};
use std::sync::{Mutex, MutexGuard, OnceLock};
use std::time::{Duration, Instant, SystemTime};

const FILE: &str = "specter_settings.txt";
const PRESETS: &str = "specter_presets";
/// A change is written so long after the last one, so that a slider being dragged is not written at every step.
const SETTLE: Duration = Duration::from_millis(500);
/// How often the file is looked at.
const LOOK: Duration = Duration::from_millis(250);

/// What was set, and how it stands with the file.
pub struct Settings {
    folder: PathBuf,
    values: Values,
    /// When the last change not yet written was made.
    unsaved: Option<Instant>,
    /// The file as it was when last read or written: when it was changed, and how long it is.
    seen: Option<(SystemTime, u64)>,
}

fn stamp(path: &Path) -> Option<(SystemTime, u64)> {
    let meta = std::fs::metadata(path).ok()?;
    Some((meta.modified().ok()?, meta.len()))
}

impl Settings {
    /// Reads what was kept in `folder`; gives what was left out of the file, and why.
    pub fn open(folder: PathBuf) -> (Self, Vec<String>) {
        let path = folder.join(FILE);
        let seen = stamp(&path);
        let (values, left) = if stamp(&path).is_none() { (defaults(), Vec::new()) } else { Values::read(&path) };
        (Settings { folder, values, unsaved: None, seen }, left)
    }

    pub fn path(&self) -> PathBuf {
        self.folder.join(FILE)
    }

    pub fn presets(&self) -> Presets {
        Presets { folder: self.folder.join(PRESETS) }
    }

    pub fn get(&self, name: &str) -> Option<&str> {
        self.values.0.get(name).map(String::as_str)
    }

    pub fn values(&self) -> &Values {
        &self.values
    }

    /// Sets a knob, or with `None` makes it as if never set. A knob the environment sets is not the menu's to change.
    pub fn set(
        &mut self,
        name: &str,
        value: Option<&str>,
        from_environment: impl Fn(&str) -> bool,
        now: Instant,
    ) -> Result<bool, Refusal> {
        if from_environment(name) {
            return Err(Refusal(format!("{name} is set by the environment, which wins")));
        }
        let value = match (value, knob(name)) {
            (None, _) => None,
            (Some(value), Some(knob)) => Some(knob.accept(value)?),
            (Some(value), None) => Some(value.trim().to_owned()),
        };
        let before = self.values.0.get(name).cloned();
        if before == value {
            return Ok(false);
        }
        match value {
            Some(value) => self.values.0.insert(name.to_owned(), value),
            None => self.values.0.remove(name),
        };
        self.unsaved = Some(now);
        Ok(true)
    }

    /// All of them at once, as a preset has them.
    pub fn replace(&mut self, values: Values, now: Instant) -> bool {
        if values == self.values {
            return false;
        }
        self.values = values;
        self.unsaved = Some(now);
        true
    }

    /// Writes what is not written yet, if the last change is `SETTLE` old or `at_once`.
    pub fn save(&mut self, now: Instant, at_once: bool) -> Result<bool, String> {
        let Some(when) = self.unsaved else { return Ok(false) };
        if !at_once && now.duration_since(when) < SETTLE {
            return Ok(false);
        }
        self.unsaved = None;
        let path = self.path();
        self.values.write(&path).map_err(|error| format!("{}: {error}", path.display()))?;
        self.seen = stamp(&path);
        Ok(true)
    }

    /// Reads the file again if someone else changed it. Gives whether the values changed, and what was left out.
    pub fn look(&mut self) -> (bool, Vec<String>) {
        let path = self.path();
        let now = stamp(&path);
        // (while a change of the menu's waits to be written, the menu's is the newer)
        if now == self.seen || self.unsaved.is_some() {
            return (false, Vec::new());
        }
        self.seen = now;
        let (values, left) = if stamp(&path).is_none() { (defaults(), Vec::new()) } else { Values::read(&path) };
        let changed = values != self.values;
        self.values = values;
        (changed, left)
    }
}

static GENERATION: AtomicU64 = AtomicU64::new(0);

fn settings() -> MutexGuard<'static, Settings> {
    static SETTINGS: OnceLock<Mutex<Settings>> = OnceLock::new();
    let settings = SETTINGS.get_or_init(|| {
        let (settings, left) = Settings::open(home::dir().to_path_buf());
        for line in left {
            say!("{}: {line}", settings.path().display());
        }
        if !settings.values.0.is_empty() {
            say!("settings: {}", described(&settings.values));
        }
        let watch = std::thread::Builder::new().name("specter settings".into()).spawn(watch);
        if let Err(error) = watch {
            say!("the settings file is not watched: {error}");
        }
        Mutex::new(settings)
    });
    // (a reader that broke never leaves the values half changed: each change is whole)
    settings.lock().unwrap_or_else(|broken| broken.into_inner())
}

fn described(values: &Values) -> String {
    let all: Vec<String> = values.0.iter().map(|(name, value)| format!("{name}={value}")).collect();
    all.join(" ")
}

fn watch() {
    loop {
        std::thread::sleep(LOOK);
        let mut settings = settings();
        if let Err(error) = settings.save(Instant::now(), false) {
            say!("settings not kept: {error}");
        }
        let (changed, left) = settings.look();
        for line in left {
            say!("{}: {line}", settings.path().display());
        }
        if changed {
            say!("settings changed on disk: {}", described(&settings.values));
            GENERATION.fetch_add(1, Relaxed);
        }
    }
}

fn from_environment(name: &str) -> bool {
    std::env::var_os(name).is_some()
}

/// A knob's value as Specter reads it: the environment's, else the menu's, else none.
pub fn var(name: &str) -> Option<String> {
    if let Ok(value) = std::env::var(name) {
        return Some(value);
    }
    settings().get(name).map(str::to_owned)
}

/// Grows by one whenever a value may have changed.
pub fn generation() -> u64 {
    GENERATION.load(Relaxed)
}

/// Whether the environment sets this one, so the menu cannot.
pub fn locked(name: &str) -> bool {
    from_environment(name)
}

/// Sets a knob from the menu, or with `None` makes it as if never set.
pub fn set(name: &str, value: Option<&str>) -> Result<(), Refusal> {
    if settings().set(name, value, from_environment, Instant::now())? {
        GENERATION.fetch_add(1, Relaxed);
    }
    Ok(())
}

/// What the menu has set.
pub fn values() -> Values {
    settings().values().clone()
}

/// The built-in preset. Keep resets and the first launch identical.
pub fn defaults() -> Values {
    Values::parse(concat!(
        "SPECTER_ANORIX=on\n",
        "SPECTER_ANORIX_DETAIL=1\n",
        "SPECTER_ANORIX_MODE=1\n",
        "SPECTER_ANORIX_SCALE=1\n",
        "SPECTER_CAUSTICS=1048576\n",
        "SPECTER_DEPTH=2\n",
        "SPECTER_EYE_BRIGHTER=0.75\n",
        "SPECTER_EYE_DARKER=1.5\n",
        "SPECTER_FOV=150\n",
        "SPECTER_FRAMECAP=off\n",
        "SPECTER_FRAMEGEN=2x\n",
        "SPECTER_LENS=panini\n",
        "SPECTER_MENU_LOOK=plain\n",
        "SPECTER_NIGHT_COLOUR=1\n",
        "SPECTER_NOISE_MAX=0.0075\n",
        "SPECTER_PUPIL_CLOSES=0.5\n",
        "SPECTER_PUPIL_OPENS=1.5\n",
        "SPECTER_ROOM=dim\n",
        "SPECTER_SATURATION=1\n",
        "SPECTER_SCALE=1\n",
        "SPECTER_SHARPNESS=1\n",
        "SPECTER_VIEWER=both\n",
    )).0
}

/// Restore the built-in preset.
pub fn usual() {
    if settings().replace(defaults(), Instant::now()) {
        GENERATION.fetch_add(1, Relaxed);
    }
}

/// Writes now what waits to be written.
pub fn flush() {
    if let Err(error) = settings().save(Instant::now(), true) {
        say!("settings not kept: {error}");
    }
}

pub fn preset_names() -> Vec<String> {
    settings().presets().names()
}

pub fn save_preset(name: &str) -> Result<(), String> {
    let settings = settings();
    settings.presets().save(name, settings.values())
}

pub fn load_preset(name: &str) -> Result<(), String> {
    let mut settings = settings();
    let (values, left) = settings.presets().load(name)?;
    for line in left {
        say!("preset {name}: {line}");
    }
    if settings.replace(values, Instant::now()) {
        GENERATION.fetch_add(1, Relaxed);
    }
    Ok(())
}

pub fn delete_preset(name: &str) -> Result<(), String> {
    settings().presets().delete(name)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn folder(name: &str) -> PathBuf {
        let folder =
            std::env::temp_dir().join(format!("specter-settings-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&folder);
        std::fs::create_dir_all(&folder).unwrap();
        folder
    }

    #[test]
    fn set_save_look() {
        let folder = folder("lib");
        let (mut settings, left) = Settings::open(folder.clone());
        assert!(left.is_empty());
        assert_eq!(settings.values(), &defaults());
        assert_eq!(settings.get("SPECTER_ANORIX"), Some("on"));
        assert_eq!(settings.get("SPECTER_ANORIX_STACK"), None); // two passes
        assert_eq!(settings.get("SPECTER_MENU_LOOK"), Some("plain"));
        let none = |_: &str| false;
        let start = Instant::now();
        assert_eq!(settings.set("SPECTER_SCALE", Some("0.5"), none, start), Ok(true));
        assert_eq!(settings.set("SPECTER_SCALE", Some("0.5"), none, start), Ok(false));
        // (a number past what makes a difference is the nearest that does; what is no number is refused)
        assert_eq!(settings.set("SPECTER_SCALE", Some("5"), none, start), Ok(true));
        assert_eq!(settings.get("SPECTER_SCALE"), Some("1"));
        assert!(settings.set("SPECTER_SCALE", Some("five"), none, start).is_err());
        let locked = |name: &str| name == "SPECTER_MODEL";
        assert!(settings.set("SPECTER_MODEL", Some("f"), locked, start).is_err());
        // Not written while it may still change, then written
        assert_eq!(settings.save(start, false), Ok(false));
        assert_eq!(settings.save(start + SETTLE, false), Ok(true));
        assert_eq!(settings.save(start + SETTLE, false), Ok(false));
        assert_eq!(settings.look(), (false, Vec::new()));
        // Someone else writes the file
        std::thread::sleep(Duration::from_millis(20));
        std::fs::write(settings.path(), "SPECTER_SCALE=0.75\nSPECTER_SCREEN=x\n").unwrap();
        let (changed, left) = settings.look();
        assert!(changed);
        assert_eq!(left.len(), 1);
        assert_eq!(settings.get("SPECTER_SCALE"), Some("0.75"));
        // Back to not set
        assert_eq!(settings.set("SPECTER_SCALE", None, none, start), Ok(true));
        assert_eq!(settings.get("SPECTER_SCALE"), None);
        // The menu's change that waits is newer than the file
        std::fs::write(settings.path(), "SPECTER_SCALE=0.4\n").unwrap();
        assert_eq!(settings.look(), (false, Vec::new()));
        assert_eq!(settings.save(start, true), Ok(true));
        assert_eq!(Settings::open(folder.clone()).0.values().0.len(), 0);
        let _ = std::fs::remove_dir_all(folder);
    }
}
