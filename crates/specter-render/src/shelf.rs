//! Keeps on disk what the network made of textures, so that each has to be thought about only once. What a texture shows
//! names its file, together with all else it was judged by, and with what judged it: nothing has to be told apart by the
//! name a game gives it, and nothing old is ever taken for new.

use crate::gpu::{Buffer, Gpu, Work, full_barrier};
use crate::kernel::Kernel;
use crate::matter::Sources;
use crate::{Error, Result};
use ash::vk;
use bytemuck::{Pod, Zeroable};
use gpu_allocator::MemoryLocation;
use specter_core::{home, say};
use std::cell::OnceCell;
use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, Sender, TryRecvError, channel};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use std::time::SystemTime;

/// What a texture is called here.
pub type Name = u128;

/// FNV-1a with 128 bits.
fn named(so_far: Name, bytes: &[u8]) -> Name {
    const BY: Name = (1 << 88) + 0x13b;
    bytes.iter().fold(so_far, |name, byte| (name ^ Name::from(*byte)).wrapping_mul(BY))
}
const FIRST: Name = 0x6c62_272e_07bb_0142_62b8_2175_6295_c58d;

/// The name of all of these together.
pub fn name_of(all: &[&[u8]]) -> Name {
    all.iter().fold(FIRST, |name, bytes| named(name, bytes))
}

/// What is called so when it is drawn finer still by what `judge` names.
pub fn finest(name: Name, judge: Name) -> Name {
    named(named(name, b"finest"), &judge.to_le_bytes())
}

/// Files with more than so many bytes together are too many: the ones not used for longest go.
const ROOM: u64 = 12 << 30;
const ENDING: &str = "matter";

/// `Job` in shaders/peek.slang.
#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct Job {
    to: u64,
    texture: i32,
    which: u32,
}

/// So many bytes tell apart what one of the `Sources` shows.
pub const TOLD: u64 = 16;

/// Where it is kept: beside the program's own files. `SPECTER_SHELF` names another folder, or says `off`.
pub fn folder() -> Option<PathBuf> {
    match std::env::var("SPECTER_SHELF") {
        Ok(off) if off == "off" => None,
        Ok(path) => Some(path.into()),
        Err(_) => Some(home::dir().join("specter_matter")),
    }
}

pub struct Shelf {
    folder: PathBuf,
    /// Names what judges: files of anything else are of no use.
    judge: Name,
    there: Arc<Mutex<HashSet<Name>>>,
    orders: Option<Sender<Order>>,
    worker: Option<JoinHandle<()>>,
    layout: vk::PipelineLayout,
    kernel: Kernel,
}

enum Order {
    Keep(Name, Vec<u8>),
    Bring(Name, Sender<Option<Vec<u8>>>),
}

/// A file that is on its way.
pub struct Coming {
    from: Receiver<Option<Vec<u8>>>,
    here: OnceCell<Option<Vec<u8>>>,
}

impl Coming {
    pub fn came(&self) -> bool {
        let found = match self.from.try_recv() {
            Ok(found) => found,
            Err(TryRecvError::Empty) => return self.here.get().is_some(),
            Err(TryRecvError::Disconnected) => None,
        };
        // (what came first counts: nothing comes after it)
        let _ = self.here.set(found);
        true
    }

    /// What is in it, if it came and could be read.
    pub fn take(self) -> Option<Vec<u8>> {
        self.here.into_inner().flatten()
    }
}

fn file(folder: &Path, judge: Name, name: Name) -> PathBuf {
    folder.join(format!("{:08x}-{name:032x}.{ENDING}", judge as u32))
}

/// Brings a file, which counts as used from then on.
fn bring(path: &Path) -> Option<Vec<u8>> {
    let found = std::fs::read(path).ok()?;
    if let Ok(file) = std::fs::File::options().write(true).open(path) {
        let _ = file.set_modified(SystemTime::now());
    }
    Some(found)
}

/// Writes a file so that nobody ever finds half of it.
fn keep(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    let half = path.with_extension("half");
    std::fs::write(&half, bytes)?;
    std::fs::rename(&half, path)
}

/// The names of the files that there are. Those that something else judged go, and the oldest where there are too many.
fn tidied(folder: &Path, judge: Name) -> HashSet<Name> {
    let mine = format!("{:08x}-", judge as u32);
    let mut found = Vec::new();
    for entry in std::fs::read_dir(folder).into_iter().flatten().flatten() {
        let (path, Ok(about)) = (entry.path(), entry.metadata()) else { continue };
        let ending = path.extension().and_then(|ending| ending.to_str());
        if ending != Some(ENDING) && ending != Some("half") {
            continue;
        }
        let stem = path.file_stem().and_then(|stem| stem.to_str()).unwrap_or_default();
        let name = stem.strip_prefix(&mine).and_then(|name| Name::from_str_radix(name, 16).ok());
        match name.filter(|_| ending == Some(ENDING)) {
            Some(name) => {
                let used = about.modified().unwrap_or(SystemTime::UNIX_EPOCH);
                found.push((used, about.len(), name, path));
            }
            None => drop(std::fs::remove_file(path)),
        }
    }
    found.sort_by_key(|(used, ..)| std::cmp::Reverse(*used));
    let mut all = 0;
    let fits = |(_, bytes, name, path): (SystemTime, u64, Name, PathBuf)| {
        all += bytes;
        if all <= ROOM {
            return Some(name);
        }
        let _ = std::fs::remove_file(path);
        None
    };
    found.into_iter().filter_map(fits).collect()
}

impl Shelf {
    /// `judges`: all that what is kept depends on. `textures`: the layout of the store's list.
    pub fn new(
        gpu: &Gpu,
        textures: vk::DescriptorSetLayout,
        folder: PathBuf,
        judges: &[&[u8]],
    ) -> Result<Self> {
        let judge = judges.iter().fold(FIRST, |name, part| named(name, part));
        std::fs::create_dir_all(&folder)
            .map_err(|error| Error(format!("{}: {error}", folder.display())))?;
        let there = Arc::new(Mutex::new(tidied(&folder, judge)));
        let (orders, todo) = channel();
        let (place, known) = (folder.clone(), there.clone());
        let worker = std::thread::Builder::new().name("specter shelf".into()).spawn(move || {
            for order in todo {
                match order {
                    Order::Keep(name, bytes) => match keep(&file(&place, judge, name), &bytes) {
                        Ok(()) => drop(known.lock().map(|mut known| known.insert(name))),
                        Err(error) => {
                            say!("{} takes no more: {error}", place.display());
                            break;
                        }
                    },
                    // (who does not wait for it any more needs no answer)
                    Order::Bring(name, to) => {
                        drop(to.send(bring(&file(&place, judge, name))));
                    }
                }
            }
        });
        let worker = worker.map_err(|error| Error(format!("no thread: {error}")))?;
        let constants = vk::PushConstantRange::default()
            .stage_flags(vk::ShaderStageFlags::COMPUTE)
            .size(size_of::<Job>() as u32);
        let code = include_bytes!(concat!(env!("OUT_DIR"), "/peek.spv"));
        // SAFETY: made from the live device, and kept until `free`.
        let (layout, kernel) = unsafe {
            let layout = gpu.device.create_pipeline_layout(
                &vk::PipelineLayoutCreateInfo::default()
                    .set_layouts(&[textures])
                    .push_constant_ranges(&[constants]),
                None,
            )?;
            (layout, Kernel::new(&gpu.device, layout, code)?)
        };
        let (orders, worker) = (Some(orders), Some(worker));
        Ok(Shelf { folder, judge, there, orders, worker, layout, kernel })
    }

    /// Memory for what tells so many apart: where the card adds it up, and where the CPU finds it.
    pub fn room(&self, gpu: &Gpu, count: usize) -> Result<[Buffer; 2]> {
        use vk::BufferUsageFlags as Use;
        let size = count as u64 * TOLD;
        let usage = Use::STORAGE_BUFFER | Use::TRANSFER_SRC | Use::TRANSFER_DST;
        let sums = gpu.buffer("peeked", size, usage, MemoryLocation::GpuOnly)?;
        match gpu.buffer("peeked at", size, Use::TRANSFER_DST, MemoryLocation::GpuToCpu) {
            Ok(told) => Ok([sums, told]),
            Err(error) => {
                gpu.free(sums);
                Err(error)
            }
        }
    }

    /// Records what tells these apart, for the places in `room` from `first` on. The textures must be ready to be read.
    pub fn peek(
        &self,
        work: &Work,
        textures: vk::DescriptorSet,
        all: &[Sources],
        [sums, told]: &[Buffer; 2],
        first: usize,
    ) {
        let (device, commands) = (&work.gpu.device, work.commands);
        let (from, size) = (first as u64 * TOLD, all.len() as u64 * TOLD);
        // SAFETY: the kernel and the list belong together, and who calls holds both buffers until the commands have run.
        unsafe {
            device.cmd_fill_buffer(commands, sums.raw, from, size, 0);
            full_barrier(device, commands);
            let point = vk::PipelineBindPoint::COMPUTE;
            device.cmd_bind_pipeline(commands, point, self.kernel.pipeline);
            device.cmd_bind_descriptor_sets(commands, point, self.layout, 0, &[textures], &[]);
            for (number, one) in all.iter().enumerate() {
                let to = sums.address + from + number as u64 * TOLD;
                let pictures = one.pictures().into_iter().zip(0..);
                for (texture, which) in pictures.filter_map(|(one, which)| Some((one?, which))) {
                    let job = Job { to, texture: texture as i32, which };
                    let (stage, bytes) = (vk::ShaderStageFlags::COMPUTE, bytemuck::bytes_of(&job));
                    device.cmd_push_constants(commands, self.layout, stage, 0, bytes);
                    const GROUPS: u32 = 512 / 8;
                    device.cmd_dispatch(commands, GROUPS, GROUPS, 1);
                }
            }
            full_barrier(device, commands);
            let copy = vk::BufferCopy { src_offset: from, dst_offset: from, size };
            device.cmd_copy_buffer(commands, sums.raw, told.raw, &[copy]);
            full_barrier(device, commands);
        }
    }

    /// What something is called whose pictures were told apart by this, once the commands have run.
    pub fn name<T: Copy>(
        &self,
        of: &Sources<T>,
        room: &mut [Buffer; 2],
        at: usize,
    ) -> Option<Name> {
        let from = at * TOLD as usize;
        let told = room[1].bytes()?.get(from..from + TOLD as usize)?;
        Some(named(named(self.judge, &of.but_pictures()), told))
    }

    pub fn has(&self, name: Name) -> bool {
        self.there.lock().is_ok_and(|there| there.contains(&name))
    }

    /// What was made of it, at once.
    pub fn read(&self, name: Name) -> Option<Vec<u8>> {
        self.has(name).then(|| bring(&file(&self.folder, self.judge, name)))?
    }

    /// The same when it is there.
    pub fn bring(&self, name: Name) -> Coming {
        let (to, from) = channel();
        if let Some(orders) = &self.orders {
            let _ = orders.send(Order::Bring(name, to));
        }
        Coming { from, here: OnceCell::new() }
    }

    /// Keeps it, in good time.
    pub fn keep(&self, name: Name, bytes: Vec<u8>) {
        if let Some(orders) = &self.orders {
            let _ = orders.send(Order::Keep(name, bytes));
        }
    }

    pub fn free(mut self, gpu: &Gpu) {
        // (what is still to be written is)
        drop(self.orders.take());
        if let Some(worker) = self.worker.take() {
            let _ = worker.join();
        }
        // SAFETY: the caller knows the card is done with all that was made with it.
        unsafe {
            gpu.device.destroy_pipeline(self.kernel.pipeline, None);
            gpu.device.destroy_pipeline_layout(self.layout, None);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names() {
        // (from the tables that its authors publish)
        assert_eq!(named(FIRST, b""), FIRST);
        assert_eq!(named(FIRST, b"a"), 0xd228_cb69_6f1a_8caf_7891_2b70_4e4a_8964);
    }

    #[test]
    fn files_come_and_go() {
        let folder = std::env::temp_dir().join(format!("specter-shelf-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        keep(&file(&folder, 7, 1), b"one").unwrap();
        keep(&file(&folder, 8, 2), b"two").unwrap();
        std::fs::write(folder.join("else.txt"), b"not ours").unwrap();
        assert_eq!(bring(&file(&folder, 7, 1)).as_deref(), Some(&b"one"[..]));
        assert_eq!(tidied(&folder, 7), HashSet::from([1]));
        assert!(!file(&folder, 8, 2).exists() && folder.join("else.txt").exists());
        std::fs::remove_dir_all(folder).unwrap();
    }
}
