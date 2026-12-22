//! Bounded cache shared by the adapter's emit and preload paths. The decoder
//! never starts a voice. A cache miss can therefore never replay an event
//! already handed to a game's live render stream.
use super::Clip;
use std::{
    collections::{HashMap, HashSet},
    sync::{
        Arc, OnceLock,
        mpsc::{Receiver, SyncSender, sync_channel},
    },
};

const CACHE: usize = 64 << 20;
const MAX_INPUT: usize = 4 << 20;
type Bytes = Arc<dyn AsRef<[u8]> + Send + Sync>;

/// A validated, immutable integer PCM mapping can be claimed before
/// conversion to floating point. Only the worker ever materializes it.
pub struct Asset {
    clip: OnceLock<Arc<Clip>>,
    source: Option<Bytes>,
    bytes: usize,
    repeats: bool,
}
impl Asset {
    pub fn ready(clip: Clip) -> Self {
        Self {
            bytes: clip.bytes(),
            repeats: clip.repeat.is_some(),
            clip: OnceLock::from(Arc::new(clip)),
            source: None,
        }
    }
    pub fn repeats(&self) -> bool {
        self.repeats
    }
    pub(crate) fn decoded(&self) -> &Arc<Clip> {
        self.clip.get_or_init(|| {
            // The mapping is retained and read-only. pcm_layout validated
            // this exact header, sample count, loop range and integer format.
            Arc::new(
                Clip::wav(self.source.as_deref().unwrap().as_ref()).expect("validated mapped PCM"),
            )
        })
    }
}
type Decoded = (u64, Option<Arc<Asset>>);
pub struct Cache {
    clips: HashMap<u64, Arc<Asset>>,
    waiting: HashSet<u64>,
    size: usize,
    work: SyncSender<(u64, Bytes)>,
    done: Receiver<Decoded>,
}
impl Default for Cache {
    fn default() -> Self {
        let (work, jobs) = sync_channel::<(u64, Bytes)>(8);
        let (results, done) = sync_channel(4);
        let _ = std::thread::Builder::new().name("audio decoder".into()).spawn(move || {
            while let Ok((id, bytes)) = jobs.recv() {
                let encoded = bytes.as_ref().as_ref().to_vec();
                let clip = std::panic::catch_unwind(|| Clip::decode(encoded))
                    .ok()
                    .flatten()
                    .map(Asset::ready)
                    .map(Arc::new);
                if results.send((id, clip)).is_err() {
                    break;
                }
            }
        });
        Self { clips: HashMap::new(), waiting: HashSet::new(), size: 0, work, done }
    }
}
impl Cache {
    fn insert(&mut self, id: u64, clip: Arc<Asset>) {
        if self.size + clip.bytes > CACHE || self.clips.len() >= 4096 {
            self.clips.retain(|_, c| Arc::strong_count(c) > 1);
            self.size = self.clips.values().map(|c| c.bytes).sum();
        }
        if self.size + clip.bytes <= CACHE && !self.clips.contains_key(&id) {
            self.size += clip.bytes;
            self.clips.insert(id, clip);
        }
    }

    pub fn get(&mut self, id: u64) -> Option<Arc<Asset>> {
        while let Ok((key, clip)) = self.done.try_recv() {
            if let Some(c) = clip {
                self.waiting.remove(&key);
                self.insert(key, c);
            }
            // Failed formats stay on the render path for this map.
        }
        self.clips.get(&id).cloned()
    }
    pub fn loading(&self, id: u64) -> bool {
        self.waiting.contains(&id)
    }
    /// The mapping must return the same immutable bytes for the lifetime
    /// of the asset. A decoder completion only warms the next request.
    pub fn mapped(&mut self, id: u64, bytes: Bytes) -> Option<Arc<Asset>> {
        let data = bytes.as_ref().as_ref();
        if data.is_empty() || data.len() > MAX_INPUT {
            return None;
        }
        if let Some((size, repeats)) = crate::clip::pcm_layout(data) {
            let asset = Arc::new(Asset {
                clip: OnceLock::new(),
                source: Some(bytes),
                bytes: size,
                repeats,
            });
            self.insert(id, asset.clone());
            return Some(asset);
        }
        if self.waiting.len() < 4096
            && !self.waiting.contains(&id)
            && self.work.try_send((id, bytes)).is_ok()
        {
            self.waiting.insert(id);
        }
        None
    }
}
