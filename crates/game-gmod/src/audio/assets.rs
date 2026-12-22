//! Resolve sound assets in the same order as the scene loader. The callback
//! only sees a completed bank, with loose and map effects already decoded and
//! VPK handles already mapped. Never wait for a map load on the game thread.
use crate::{files::Files, vpk::Vpk};
use specter_audio::{Asset, Cache, Clip};
use std::{
    collections::HashMap,
    path::Path,
    sync::{
        Arc, RwLock,
        atomic::{AtomicUsize, Ordering::*},
    },
};

const MAX_FILE: usize = 4 << 20;
const WARM: usize = 32 << 20;
static CURRENT: RwLock<Option<Bank>> = RwLock::new(None);
static GENERATION: AtomicUsize = AtomicUsize::new(0);

struct Bank {
    local: HashMap<String, Option<Arc<Asset>>>,
    archives: Vec<Arc<Vpk>>,
    size: usize,
}
impl Bank {
    // An override wins even if it is too large or uses an unknown codec.
    fn local(&mut self, name: String, size: usize, read: impl FnOnce() -> Option<Vec<u8>>) {
        if self.local.contains_key(&name) {
            return;
        }
        let clip = if size <= MAX_FILE && self.size < WARM {
            read().and_then(Clip::decode).filter(|c| self.size + c.bytes() <= WARM)
        } else {
            None
        };
        if let Some(c) = &clip {
            self.size += c.bytes();
        }
        self.local.insert(name, clip.map(Asset::ready).map(Arc::new));
    }

    fn loose(&mut self, root: &Path, dir: &Path, generation: usize) {
        for entry in std::fs::read_dir(dir).into_iter().flatten().flatten() {
            if GENERATION.load(Acquire) != generation {
                return;
            }
            let Ok(kind) = entry.file_type() else { continue };
            let path = entry.path();
            if kind.is_dir() {
                self.loose(root, &path, generation);
            } else if kind.is_file() {
                let Ok(rel) = path.strip_prefix(root) else { continue };
                let name = rel.to_string_lossy().replace('\\', "/").to_ascii_lowercase();
                let Ok(meta) = entry.metadata() else { continue };
                self.local(name, meta.len() as usize, || std::fs::read(path).ok());
            }
        }
    }
}

pub fn mount(files: Files) {
    let generation = GENERATION.fetch_add(1, AcqRel) + 1;
    let old = CURRENT.write().unwrap_or_else(|e| e.into_inner()).take();
    drop(old);
    if std::env::var("SPECTER_AUDIO").as_deref() == Ok("off") {
        return;
    }
    let _ = std::thread::Builder::new().name("sound index".into()).spawn(move || {
        let (map, folders, mut archives) = files.into_audio();
        for archive in &mut archives {
            archive.prepare_audio(MAX_FILE);
        }
        let mut bank = Bank {
            local: HashMap::new(),
            archives: archives.into_iter().map(Arc::new).collect(),
            size: 0,
        };
        for (name, file) in map {
            if GENERATION.load(Acquire) != generation {
                return;
            }
            bank.local(name, file.audio_size(), || file.read());
        }
        for root in folders {
            bank.loose(&root, &root.join("sound"), generation);
        }
        let count = bank.local.values().flatten().count();
        let size = bank.size;
        let mut out = CURRENT.write().unwrap_or_else(|e| e.into_inner());
        if GENERATION.load(Acquire) == generation {
            *out = Some(bank);
            drop(out);
            specter_core::say!("audio: sound index ready, {count} local clips ({size} bytes)");
        }
    });
}

pub fn find(cache: &mut Cache, asset: u64, name: &[u8]) -> Option<Arc<Asset>> {
    if let Some(clip) = cache.get(asset) {
        return Some(clip);
    }
    if cache.loading(asset) {
        return None;
    }
    let name = std::str::from_utf8(name).ok()?;
    let path = format!("sound/{}", name.replace('\\', "/"));
    let current = CURRENT.try_read().ok()?;
    let bank = current.as_ref()?;
    if let Some(clip) = bank.local.get(&path) {
        return clip.clone();
    }
    for archive in &bank.archives {
        if let Some(data) = archive.audio_view(&path) {
            return cache.mapped(asset, Arc::new(data));
        }
    }
    None
}
