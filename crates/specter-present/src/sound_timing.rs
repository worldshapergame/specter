//! Feed measured presentation completion back to the acoustic clock.
//! This worker never holds the graphics queue or stalls a frame.
use ash::{khr::present_wait, vk};
use specter_audio::volume;
use specter_core::say;
use std::sync::{
    Arc,
    atomic::{AtomicU64, Ordering::*},
    mpsc::{SyncSender, sync_channel},
};
use std::thread::JoinHandle;

// Optional diagnostics. Reuse the slot fence already required by the
// presenter. Never issue WAIT or a queue idle to collect a measurement.
pub(super) struct GpuTimer {
    period: f64,
    mask: u64,
    pool: vk::QueryPool,
    used: Vec<bool>,
}
impl GpuTimer {
    pub fn new((period, bits): (f32, u32)) -> Option<Self> {
        if bits == 0 || bits > 64 || period <= 0. || std::env::var_os("SPECTER_FIELD_LOG").is_none()
        {
            return None;
        }
        Some(Self {
            period: period as f64,
            mask: u64::MAX >> (64 - bits),
            pool: vk::QueryPool::null(),
            used: Vec::new(),
        })
    }
    // SAFETY: the presenting queue supports graphics timestamps and its
    // slot is complete before the associated pair of queries is reused.
    pub unsafe fn begin(
        &mut self,
        d: &ash::Device,
        cmd: vk::CommandBuffer,
        slot: usize,
        slots: usize,
    ) {
        unsafe {
            if self.used.is_empty() {
                self.used.resize(slots, false);
                let desc = vk::QueryPoolCreateInfo::default()
                    .query_type(vk::QueryType::TIMESTAMP)
                    .query_count(2 * slots as u32);
                if let Ok(pool) = d.create_query_pool(&desc, None) {
                    self.pool = pool;
                }
            }
            if self.pool == vk::QueryPool::null() {
                return;
            }
            let base = 2 * slot as u32;
            if self.used[slot] {
                let mut t = [0u64; 2];
                if d.get_query_pool_results(self.pool, base, &mut t, vk::QueryResultFlags::TYPE_64)
                    .is_ok()
                {
                    say!(
                        "field: gpu_us={:.3}",
                        (t[1].wrapping_sub(t[0]) & self.mask) as f64 * self.period / 1000.
                    );
                }
            }
            d.cmd_reset_query_pool(cmd, self.pool, base, 2);
            d.cmd_write_timestamp(cmd, vk::PipelineStageFlags::BOTTOM_OF_PIPE, self.pool, base);
        }
    }
    pub unsafe fn end(&mut self, d: &ash::Device, cmd: vk::CommandBuffer, slot: usize) {
        if self.pool != vk::QueryPool::null() {
            unsafe {
                d.cmd_write_timestamp(
                    cmd,
                    vk::PipelineStageFlags::BOTTOM_OF_PIPE,
                    self.pool,
                    2 * slot as u32 + 1,
                );
            }
            self.used[slot] = true;
        }
    }
    pub unsafe fn free(self, d: &ash::Device) {
        if self.pool != vk::QueryPool::null() {
            unsafe {
                d.destroy_query_pool(self.pool, None);
            }
        }
    }
}

#[derive(Default)]
pub(crate) struct Feedback {
    pending: Option<SyncSender<(u64, u64, u64, u64)>>,
    thread: Option<JoinHandle<()>>,
    lead: Arc<AtomicU64>,
    last: u64,
    interval: f64,
    started: bool,
    pub sample: u64,
    pub planned: u64,
    pub painted: u64,
}
impl Feedback {
    pub fn plan(&mut self) -> u64 {
        let now = volume::clock();
        let delta = now.saturating_sub(self.last);
        if (120..9600).contains(&delta) {
            self.interval = if self.interval == 0. {
                delta as f64
            } else {
                self.interval + 0.25 * (delta as f64 - self.interval)
            };
        } else {
            self.interval = 0.;
        }
        self.last = now;
        self.sample = 0;
        self.painted = now;
        self.planned = now + self.lead.load(Acquire);
        let period = self.interval.round() as u64;
        // Present the nearest physical observation for each displayed
        // interval. The screen holds this sample until the following present.
        // Bound by the endpoint's write cursor, never extrapolate audio.
        let center = self.planned + period.min(4096) / 2;
        volume::forecast(center + period, period, now + period);
        center.min(volume::written().saturating_sub(1))
    }
    // SAFETY: this worker is private to one Screen. Its sender is dropped
    // and the thread joined before that Screen releases the swapchain.
    pub unsafe fn submitted(
        &mut self,
        wait: Option<&present_wait::Device>,
        chain: vk::SwapchainKHR,
        id: u64,
    ) {
        if self.painted == 0 {
            return;
        }
        let start = std::mem::take(&mut self.painted);
        if !self.started {
            self.started = true;
            let (send, recv) = sync_channel::<(u64, u64, u64, u64)>(8);
            let delay = self.lead.clone();
            let wait = wait.cloned();
            let log = std::env::var_os("SPECTER_FIELD_LOG").is_some();
            self.thread=std::thread::Builder::new().name("sound presentation feedback".into()).spawn(move||{
                let mut filtered=0.;
                let mut last=0;
                while let Ok((id,start,sample,planned))=recv.recv(){
                    let confirmed=wait.as_ref().is_some_and(|w|{
                        // SAFETY: successful present of this ID on this live chain.
                        unsafe{w.wait_for_present(chain,id,75_000_000)}.is_ok()
                    });
                    let at=volume::clock();
                    let elapsed=at.saturating_sub(start);
                    if elapsed<4800 {
                        filtered=if filtered==0.{elapsed as f64}else{filtered+0.2*(elapsed as f64-filtered)};
                        delay.store(filtered.round() as u64,Release);
                    }
                    if log {
                        say!("sound frame: id={} paint={} target={} sample={} completion={} interval={} confirmed={}",id,start,planned,sample,at,at.saturating_sub(last),confirmed);
                    }
                    last=at;
                }
            }).ok();
            self.pending = Some(send);
        }
        if let Some(send) = &self.pending {
            let _ = send.try_send((id, start, self.sample, self.planned));
        }
    }
    pub fn stop(&mut self) {
        self.pending.take();
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}
