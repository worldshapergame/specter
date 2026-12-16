//! Kernels that change while a game runs. Where the setting SPECTER_LIVE names a folder (beside the DLL, unless the path
//! is whole), a file NAME.spv there takes the place of the kernel built from shaders/NAME.slang. A thread looks at the
//! folder four times a second, and the renderer makes a file that came or changed into a new kernel before its next
//! frame, or goes back to the one built in where the file went. A file must arrive whole (written elsewhere, then
//! renamed), as tools/live/shaders.py does it. Without the setting no thread runs, and a frame costs one atomic load.

use specter_core::{home, say};
use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, SystemTime};

/// When a file was last written, and how long it is.
type Stamp = (SystemTime, u64);

struct Folder {
    path: PathBuf,
    /// The SPIR-V files there by name, as last seen.
    files: Mutex<BTreeMap<String, Stamp>>,
}

/// How many times what is in the folder has changed.
static CHANGES: AtomicU64 = AtomicU64::new(0);

fn folder() -> Option<&'static Folder> {
    static FOLDER: OnceLock<Option<Folder>> = OnceLock::new();
    FOLDER
        .get_or_init(|| {
            let named = specter_settings::var("SPECTER_LIVE")
                .filter(|named| !named.is_empty() && named != "off")?;
            let path = home::dir().join(named);
            let started =
                std::thread::Builder::new().name("specter live kernels".into()).spawn(watch);
            if let Err(error) = started {
                say!("no live kernels: {error}");
                return None;
            }
            say!("kernels from {} where there are any", path.display());
            Some(Folder { path, files: Mutex::default() })
        })
        .as_ref()
}

fn scan(path: &std::path::Path) -> BTreeMap<String, Stamp> {
    let Ok(entries) = std::fs::read_dir(path) else {
        return BTreeMap::new();
    };
    let spirv = |entry: std::fs::DirEntry| {
        let path = entry.path();
        if path.extension()? != "spv" {
            return None;
        }
        let about = entry.metadata().ok()?;
        Some((path.file_stem()?.to_str()?.to_owned(), (about.modified().ok()?, about.len())))
    };
    entries.flatten().filter_map(spirv).collect()
}

fn watch() {
    let Some(folder) = folder() else { return };
    loop {
        let files = scan(&folder.path);
        if let Ok(mut seen) = folder.files.lock()
            && *seen != files
        {
            *seen = files;
            CHANGES.fetch_add(1, Ordering::Release);
        }
        std::thread::sleep(Duration::from_millis(250));
    }
}

/// Whether `code` looks like SPIR-V at all: whole words, and the number every module starts with.
pub fn spirv(code: &[u8]) -> Result<(), String> {
    match code.first_chunk::<4>() {
        _ if !code.len().is_multiple_of(4) || code.len() < 20 => {
            Err(format!("{} bytes are no SPIR-V", code.len()))
        }
        Some(first) if u32::from_le_bytes(*first) == 0x0723_0203 => Ok(()),
        _ => Err("no SPIR-V: it does not start as one".into()),
    }
}

/// Which file each of a set of kernels was last made from.
pub struct Seen {
    changes: u64,
    made: BTreeMap<&'static str, Option<Stamp>>,
}

impl Seen {
    /// Kernels all made from what was built in. A file already in the folder counts as one that came.
    pub fn built(names: impl IntoIterator<Item = &'static str>) -> Self {
        folder();
        Seen { changes: 0, made: names.into_iter().map(|name| (name, None)).collect() }
    }

    /// The kernels whose file came, changed or went since they were made, with the file's code, or none for what was
    /// built in. Each counts as made from it from now on, so a file that fails is not tried again until it changes.
    pub fn changed(&mut self) -> Vec<(&'static str, Option<Vec<u8>>)> {
        let changes = CHANGES.load(Ordering::Acquire);
        if changes == self.changes {
            return Vec::new();
        }
        self.changes = changes;
        let Some(folder) = folder() else { return Vec::new() };
        let Ok(files) = folder.files.lock() else { return Vec::new() };
        let mut changed = Vec::new();
        for (name, made) in &mut self.made {
            let now = files.get(*name).copied();
            if now == *made {
                continue;
            }
            *made = now;
            let code = match now.map(|_| std::fs::read(folder.path.join(format!("{name}.spv")))) {
                None => None,
                Some(Ok(code)) => Some(code),
                Some(Err(error)) => {
                    say!("kernel {name} stays as it was: {error}");
                    continue;
                }
            };
            changed.push((*name, code));
        }
        changed
    }
}

#[cfg(test)]
mod tests {
    use super::spirv;

    #[test]
    fn knows_spirv() {
        let mut code = 0x0723_0203u32.to_le_bytes().to_vec();
        code.resize(20, 0);
        assert!(spirv(&code).is_ok());
        assert!(spirv(&code[..16]).is_err());
        code.push(0);
        assert!(spirv(&code).is_err());
        assert!(spirv(&[0; 20]).is_err());
    }
}
