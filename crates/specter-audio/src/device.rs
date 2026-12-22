//! Windows shared-mode render endpoint. Only this thread touches COM or the audio buffer.
use crate::{BLOCK, Bus, Mixer, RATE, READY, Stats};
use std::sync::atomic::Ordering::{Acquire, Release};
use windows::{
    Win32::{
        Foundation::{CloseHandle, WAIT_OBJECT_0},
        Media::Audio::*,
        System::{
            Com::*,
            Threading::{CreateEventW, WaitForSingleObject},
        },
    },
    core::Result,
};

// Windows schedules this short event-driven job alongside the other audio
// clients. Registration is optional and is reverted on device failure too.
#[link(name = "avrt")]
unsafe extern "system" {
    fn AvSetMmThreadCharacteristicsW(task: *const u16, index: *mut u32) -> *mut std::ffi::c_void;
    fn AvRevertMmThreadCharacteristics(handle: *mut std::ffi::c_void) -> i32;
}
pub fn run(bus: Bus, stats: &Stats) {
    // SAFETY: this new thread owns the COM apartment and all its interfaces.
    let result = unsafe {
        let init = CoInitializeEx(None, COINIT_MULTITHREADED).ok();
        init.and_then(|_| {
            let mut index = 0;
            let mm = AvSetMmThreadCharacteristicsW(windows::core::w!("Audio").as_ptr(), &mut index);
            let result = render(bus, stats);
            if !mm.is_null() {
                AvRevertMmThreadCharacteristics(mm);
            }
            CoUninitialize();
            result
        })
    };
    READY.store(false, Release);
    if let Err(e) = result {
        specter_core::say!("audio: endpoint unavailable ({e}), leaving playback to the game");
    }
}

unsafe fn render(mut bus: Bus, stats: &Stats) -> Result<()> {
    // SAFETY: the format describes interleaved stereo f32 exactly. WASAPI owns
    // each acquired buffer until ReleaseBuffer. Events outlive the stream.
    unsafe {
        let enumerator: IMMDeviceEnumerator =
            CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL)?;
        let device = enumerator.GetDefaultAudioEndpoint(eRender, eConsole)?;
        let client: IAudioClient = device.Activate(CLSCTX_ALL, None)?;
        let fmt = WAVEFORMATEX {
            wFormatTag: 3,
            nChannels: 2,
            nSamplesPerSec: RATE as u32,
            nAvgBytesPerSec: RATE as u32 * 8,
            nBlockAlign: 8,
            wBitsPerSample: 32,
            cbSize: 0,
        };
        let flags = AUDCLNT_STREAMFLAGS_EVENTCALLBACK
            | AUDCLNT_STREAMFLAGS_AUTOCONVERTPCM
            | AUDCLNT_STREAMFLAGS_SRC_DEFAULT_QUALITY
            | AUDCLNT_STREAMFLAGS_NOPERSIST;
        client.Initialize(AUDCLNT_SHAREMODE_SHARED, flags, 300_000, 0, &fmt, None)?;
        let event = CreateEventW(None, false, false, None)?;
        let result = (|| -> Result<()> {
            client.SetEventHandle(event)?;
            let output: IAudioRenderClient = client.GetService()?;
            // Our own renderer was acquired before interception, so it never
            // feeds back into the process mix.
            crate::capture::install(&client);
            let capacity = client.GetBufferSize()?;
            let mut mixer = Mixer::new();
            output.GetBuffer(capacity)?;
            output.ReleaseBuffer(capacity, AUDCLNT_BUFFERFLAGS_SILENT.0 as _)?;
            // The first buffer was released as silence, outside Mixer::tick.
            // GetPosition includes it. Anchor device time to the QPC sample
            // returned by WASAPI, so the presenter can interpolate between wakes.
            let clock = client.GetService::<IAudioClock>().ok();
            let hz = clock.as_ref().and_then(|c| c.GetFrequency().ok()).unwrap_or(0);
            let latency = client.GetStreamLatency().unwrap_or_default();
            use windows::Win32::System::Performance::{
                QueryPerformanceCounter, QueryPerformanceFrequency,
            };
            let mut freq = 0;
            let _ = QueryPerformanceFrequency(&mut freq);
            specter_core::say!(
                "audio: endpoint clock={}Hz initial_silence={} stream_latency_ms={:.3}",
                hz,
                capacity,
                latency as f64 / 10000.
            );
            client.Start()?;
            specter_core::say!("audio: WASAPI stereo 48000 Hz, {capacity} frames queued");
            READY.store(true, Release);
            loop {
                if WaitForSingleObject(event, 1500) != WAIT_OBJECT_0 {
                    break;
                }
                let pending = client.GetCurrentPadding()?;
                let written = stats.now.load(Acquire);
                let mut played = written.saturating_sub(pending as u64);
                let (mut frame, mut at, mut qpc) = (0, 0, 0);
                if let Some(clock) = &clock
                    && hz > 0
                    && freq > 0
                    && clock.GetPosition(&mut frame, Some(&mut at)).is_ok()
                    && QueryPerformanceCounter(&mut qpc).is_ok()
                    && at != 0
                {
                    let elapsed = (qpc as f64 / freq as f64 - at as f64 * 1e-7).clamp(0., 0.050);
                    let pos = ((frame as f64 / hz as f64 + elapsed) * RATE as f64).round() as u64;
                    played = pos.saturating_sub(capacity as u64).min(written);
                }
                crate::volume::anchor(stats.wall(), played);
                if pending == 0 && stats.active.load(Acquire) > 0 {
                    stats.starved.fetch_add(1, Release);
                }
                let available = capacity.saturating_sub(pending);
                if available == 0 {
                    continue;
                }
                let at = output.GetBuffer(available)?;
                let samples =
                    std::slice::from_raw_parts_mut(at as *mut [f32; 2], available as usize);
                for part in samples.chunks_mut(BLOCK) {
                    mixer.fill(part, &mut bus, stats);
                }
                stats.align();
                output.ReleaseBuffer(available, 0)?;
            }
            client.Stop()
        })();
        drop(client);
        let _ = CloseHandle(event);
        result
    }
}
