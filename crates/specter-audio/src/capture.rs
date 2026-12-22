//! In-process Windows render capture. Wrap only a render service with a
//! successfully negotiated PCM format. No loopback, microphone or other
//! process, and no guessing the format from the device's preferred format.
use super::*;
use pcm::Format;
use specter_core::vtable;
use std::{
    collections::HashMap,
    ffi::c_void,
    sync::{
        LazyLock, Mutex,
        atomic::{AtomicPtr, AtomicU32},
    },
};
use windows::Win32::Media::Audio::*;
use windows_core::{GUID, HRESULT, Interface, Result, implement};

type Ptr = *mut c_void;
type Initialize = unsafe extern "system" fn(
    Ptr,
    AUDCLNT_SHAREMODE,
    u32,
    i64,
    i64,
    *const WAVEFORMATEX,
    *const GUID,
) -> HRESULT;
type Shared = unsafe extern "system" fn(Ptr, u32, u32, *const WAVEFORMATEX, *const GUID) -> HRESULT;
type Service = unsafe extern "system" fn(Ptr, *const GUID, *mut Ptr) -> HRESULT;
struct Original {
    init: Initialize,
    shared: Option<Shared>,
    service: Service,
}
static API: OnceLock<Original> = OnceLock::new();
static FORMATS: LazyLock<Mutex<HashMap<usize, Format>>> = LazyLock::new(Default::default);
static NUMBER: AtomicUsize = AtomicUsize::new(0);

pub fn install(client: &IAudioClient) {
    let v = client.vtable();
    let client3 = client.cast::<IAudioClient3>().ok().filter(|x| x.as_raw() == client.as_raw());
    let original = Original {
        init: v.Initialize,
        shared: client3.as_ref().map(|x| x.vtable().InitializeSharedAudioStream),
        service: v.GetService,
    };
    if API.set(original).is_err() {
        return;
    }
    // SAFETY: the live endpoint gave us these COM tables. Each replacement has
    // the corresponding SDK ABI; dispatch targets are published before use.
    unsafe {
        let obj = client.as_raw();
        let init = vtable::replace(obj, 3, initialize as _).is_some();
        let shared = client3.is_some() && vtable::replace(obj, 20, shared_init as _).is_some();
        let service = vtable::replace(obj, 14, get_service as _).is_some();
        say!("audio: process render capture init {init} shared {shared} service {service}");
    }
}

unsafe extern "system" fn initialize(
    this: Ptr,
    mode: AUDCLNT_SHAREMODE,
    flags: u32,
    duration: i64,
    period: i64,
    fmt: *const WAVEFORMATEX,
    guid: *const GUID,
) -> HRESULT {
    // SAFETY: pass the caller's arguments unmodified to WASAPI.
    unsafe {
        let hr = (API.get().unwrap().init)(this, mode, flags, duration, period, fmt, guid);
        if hr.is_ok() {
            remember(this, fmt);
        }
        hr
    }
}
unsafe extern "system" fn shared_init(
    this: Ptr,
    flags: u32,
    period: u32,
    fmt: *const WAVEFORMATEX,
    guid: *const GUID,
) -> HRESULT {
    // SAFETY: installed only when the IAudioClient3 entry exists.
    unsafe {
        let hr = (API.get().unwrap().shared.unwrap())(this, flags, period, fmt, guid);
        if hr.is_ok() {
            remember(this, fmt);
        }
        hr
    }
}
unsafe fn remember(this: Ptr, fmt: *const WAVEFORMATEX) {
    // SAFETY: Windows accepted the caller's format. Plain PCM may have no cbSize.
    let bytes = unsafe {
        let n = if (*fmt).wFormatTag == 0xfffe && (*fmt).cbSize >= 22 { 40 } else { 16 };
        std::slice::from_raw_parts(fmt.cast::<u8>(), n)
    };
    let mut formats = FORMATS.lock().unwrap_or_else(|e| e.into_inner());
    // Reinitialization at a reused address always replaces the old descriptor.
    formats.remove(&(this as usize));
    if let Some(format) = Format::parse(bytes) {
        if formats.len() >= 256 {
            formats.clear();
        }
        formats.insert(this as usize, format);
    }
}
unsafe extern "system" fn get_service(this: Ptr, iid: *const GUID, out: *mut Ptr) -> HRESULT {
    // SAFETY: a successful GetService transfers one counted interface to the
    // caller. The wrapper takes that reference and returns its own instead.
    unsafe {
        let hr = (API.get().unwrap().service)(this, iid, out);
        if hr.is_ok()
            && !iid.is_null()
            && *iid == IAudioRenderClient::IID
            && !out.is_null()
            && !(*out).is_null()
        {
            let format =
                FORMATS.lock().unwrap_or_else(|e| e.into_inner()).get(&(this as usize)).copied();
            if let Some(fmt) = format {
                let id = NUMBER.fetch_add(1, Relaxed) + 1;
                let wrapped: IAudioRenderClient = Renderer {
                    real: IAudioRenderClient::from_raw(*out),
                    buffer: AtomicPtr::new(std::ptr::null_mut()),
                    frames: AtomicUsize::new(0),
                    state: Mutex::new(State::new(id, fmt)),
                }
                .into();
                *out = wrapped.into_raw();
                say!("audio: process render stream {id} {fmt:?}");
            } else {
                say!("audio: render format unavailable, leaving this stream unchanged");
            }
        }
        hr
    }
}

static GAIN: AtomicU32 = AtomicU32::new(1f32.to_bits());
static OWNERS: [AtomicU64; sight::STREAMS] = [const { AtomicU64::new(0) }; sight::STREAMS];
pub fn publish(gain: f32) {
    GAIN.store(gain.to_bits(), Release);
}
pub fn sources() -> impl Iterator<Item = (usize, u64)> {
    OWNERS.iter().enumerate().filter_map(|(i, owner)| {
        let id = owner.load(Acquire);
        (id != 0).then_some((sight::STREAM + i, id))
    })
}

#[implement(IAudioRenderClient)]
struct Renderer {
    real: IAudioRenderClient,
    buffer: AtomicPtr<u8>,
    frames: AtomicUsize,
    state: Mutex<State>,
}
impl IAudioRenderClient_Impl for Renderer_Impl {
    fn GetBuffer(&self, n: u32) -> Result<*mut u8> {
        // SAFETY: same COM thread and request. The client owns this range until ReleaseBuffer.
        let ptr = unsafe { self.real.GetBuffer(n)? };
        if n > 0 {
            self.frames.store(n as usize, Relaxed);
            self.buffer.store(ptr, Release);
        }
        Ok(ptr)
    }
    fn ReleaseBuffer(&self, n: u32, flags: u32) -> Result<()> {
        let ptr = self.buffer.swap(std::ptr::null_mut(), Acquire);
        if !ptr.is_null()
            && n > 0
            && n as usize <= self.frames.load(Relaxed)
            && let Ok(mut state) = self.state.try_lock()
        {
            if ready() && flags & AUDCLNT_BUFFERFLAGS_SILENT.0 as u32 == 0 {
                // SAFETY: paired with the successful GetBuffer above. Only
                // written frames in that exact render format are accessible.
                let bytes =
                    unsafe { std::slice::from_raw_parts_mut(ptr, n as usize * state.fmt.stride()) };
                state.process(bytes);
            } else {
                state.next = 0;
                state.phase = 0.;
            }
        }
        // SAFETY: exactly one release on the original stream. Never enqueue
        // a second direct copy on Specter's independent spatial endpoint.
        unsafe { self.real.ReleaseBuffer(n, flags) }
    }
}

struct State {
    fmt: Format,
    slot: Option<usize>,
    id: u64,
    next: u64,
    phase: f64,
    prev: [f32; 2],
    record: Option<pipe::Writer<Recording>>,
    tick: u64,
}
impl Drop for State {
    fn drop(&mut self) {
        if let Some(slot) = self.slot {
            OWNERS[slot - sight::STREAM].store(0, Release);
        }
        if let Some(stats) = STATS.get() {
            stats.streams.fetch_sub(1, Relaxed);
        }
    }
}
impl State {
    fn new(id: usize, fmt: Format) -> Self {
        if let Some(stats) = STATS.get() {
            stats.streams.fetch_add(1, Relaxed);
        }
        let key = id as u64 + 1;
        let slot = OWNERS
            .iter()
            .position(|o| o.compare_exchange(0, key, AcqRel, Relaxed).is_ok())
            .map(|i| sight::STREAM + i);
        if let Some(i) = slot {
            live::ensure(i);
        } else {
            say!("audio: all live stream slots occupied, preserving original client");
        }
        Self {
            fmt,
            slot,
            id: key,
            next: 0,
            phase: 0.,
            prev: [0.; 2],
            record: record_stream(id),
            tick: 0,
        }
    }
    fn process(&mut self, data: &mut [u8]) {
        let fmt = self.fmt;
        let gain = f32::from_bits(GAIN.load(Acquire));
        let now = volume::written();
        if self.next == 0 || self.next.abs_diff(now) > 4800 {
            self.next = now;
            self.phase = 0.;
            self.prev = [0.; 2];
        }
        let stride = fmt.stride();
        for part in data.chunks_mut(BLOCK * stride) {
            let start = Instant::now();
            let n = part.len() / stride;
            let mut wet = [[0.; 2]; BLOCK];
            let mut source = [[0.; 2]; BLOCK];
            let mut peak = 0f32;
            for (j, row) in part.chunks_exact_mut(stride).enumerate() {
                for (i, channel) in row.chunks_exact_mut(fmt.width).enumerate() {
                    let dry = fmt.read(channel);
                    let x = if dry.is_finite() { dry } else { 0. };
                    peak = peak.max(x.abs());
                    // Preserve native channel order and level. The spatial
                    // source uses a stereo fold of the pre-gain packet.
                    source[j][i % 2] += x.clamp(-4., 4.) / ((fmt.channels + 1 - i % 2) / 2) as f32;
                    if gain != 1. || !dry.is_finite() {
                        fmt.write(channel, x * gain);
                    }
                    if i < 2 {
                        wet[j][i] = x * gain;
                    }
                }
                if fmt.channels == 1 {
                    wet[j][1] = wet[j][0];
                    source[j][1] = source[j][0];
                }
            }
            if let Some(slot) = self.slot {
                let step = fmt.rate as f64 / RATE as f64;
                let count = ((n as f64 - self.phase) / step).ceil() as usize;
                live::write(slot, self.id, self.next, count, |j| {
                    let x = self.phase + j as f64 * step;
                    let k = (x as usize).min(n - 1);
                    let a = if k == 0 { self.prev } else { source[k - 1] };
                    let b = source[k];
                    std::array::from_fn(|e| a[e] + (b[e] - a[e]) * x.fract() as f32)
                });
                self.prev = source[n - 1];
                self.next += count as u64;
                self.phase = (self.phase + count as f64 * step - n as f64).max(0.);
            }
            if let Some(writer) = &mut self.record
                && writer.push(Recording { tick: self.tick, n, samples: wet }).is_err()
            {
                LOST.fetch_add(1, Relaxed);
            }
            self.tick += n as u64;
            let us = start.elapsed().as_micros() as u64;
            BLOCKS.fetch_add(1, Relaxed);
            if peak > 0.00001 {
                INPUT.fetch_add(1, Relaxed);
            }
            if self.slot.is_some() && peak > 0. {
                WET.fetch_add(1, Relaxed);
            }
            TIME.fetch_add(us, Relaxed);
            PEAK.fetch_max(us, Relaxed);
            if us >= 1000 {
                LATE.fetch_add(1, Relaxed);
            }
        }
    }
}
static BLOCKS: AtomicU64 = AtomicU64::new(0);
static INPUT: AtomicU64 = AtomicU64::new(0);
static WET: AtomicU64 = AtomicU64::new(0);
static TIME: AtomicU64 = AtomicU64::new(0);
static PEAK: AtomicU64 = AtomicU64::new(0);
static LATE: AtomicU64 = AtomicU64::new(0);
static LOST: AtomicU64 = AtomicU64::new(0);
pub fn report() {
    let count = BLOCKS.swap(0, Relaxed);
    say!(
        "audio: render {count} blocks input {} to_field {} mean {}us peak {}us over1ms {} record_lost {}",
        INPUT.swap(0, Relaxed),
        WET.swap(0, Relaxed),
        TIME.swap(0, Relaxed) / count.max(1),
        PEAK.swap(0, Relaxed),
        LATE.swap(0, Relaxed),
        LOST.load(Relaxed)
    );
}

fn record_stream(id: usize) -> Option<pipe::Writer<Recording>> {
    let mut path = std::path::PathBuf::from(std::env::var_os("SPECTER_AUDIO_RECORD")?);
    path.set_extension(format!("stream-{id}.raw"));
    let mut file = BufWriter::new(std::fs::File::create(path).ok()?);
    let (writer, mut reader) = pipe::ring::<Recording>(512);
    std::thread::Builder::new()
        .name("render probe".into())
        .spawn(move || {
            while reader.connected() {
                while let Some(rec) = reader.pop() {
                    rec.write(&mut file);
                }
                let _ = file.flush();
                std::thread::sleep(Duration::from_millis(50));
            }
            while let Some(rec) = reader.pop() {
                rec.write(&mut file);
            }
        })
        .ok()?;
    Some(writer)
}
