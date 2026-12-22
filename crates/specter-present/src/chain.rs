//! The stand-in swapchain DXVK presents to, and the thread that shows its frames on the real one.
//!
//! DXVK's `vkQueuePresentKHR` hands in, on DXVK's own queue and inside its own call, a wait on what DXVK drew and a
//! signal of a timeline semaphore; the frame then goes to the present thread, which waits for that signal on the
//! presenter's own queue, copies the frame to an image of the real swapchain and presents it there. An image of the
//! stand-in is DXVK's again once that copy is handed in: the semaphore DXVK waits for when it next acquires it is
//! signalled later on the same queue, so after the copy. Anything the presenter does not know (a swapchain it did not
//! make, a device it was not started on) goes to the driver as it came.

use crate::film::Film;
use crate::follow::{self, Anchor, Fit, Follow};
use crate::generate::{Kind, Maker, Newest};
use crate::latency::{AntiLag, Stage};
use crate::warp::{self, Img, Inputs, Kept, Look, MARKS, Mapped, Params, RING, Warper};
use crate::{By, Choices, Generate, Keep, Made, Shared, bytes, mouse, pace};
use ash::vk::Handle;
use ash::{khr, nv, vk};
use specter_core::say;
use specter_core::scene::Camera;
use specter_vendor::reconstruction::Card;
use std::collections::{HashMap, VecDeque};
use std::ffi::c_char;
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering::Relaxed};
use std::sync::mpsc;
use std::sync::{Condvar, Mutex, MutexGuard};
use std::time::{Duration, Instant};

/// The presenter of the device the game draws with.
static PRESENTER: Mutex<Option<Shared<Presenter>>> = Mutex::new(None);

fn presenter() -> Option<Shared<Presenter>> {
    PRESENTER.lock().ok()?.clone()
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(|broken| broken.into_inner())
}

/// The driver's own functions behind the ones answered here, by name.
#[derive(Clone, Copy)]
enum Real {
    CreateSwapchain,
    DestroySwapchain,
    GetSwapchainImages,
    AcquireNextImage,
    AcquireNextImage2,
    QueuePresent,
    DeviceWaitIdle,
    DestroyDevice,
    EnumerateDeviceExtensions,
    CreateWin32Surface,
}

static REAL: [AtomicUsize; 10] = [const { AtomicUsize::new(0) }; 10];

/// The driver's function, as type `F`.
///
/// # Safety
/// `F` is the signature of the function `which` names, and it was found ([`device_proc`], [`instance_proc`]).
unsafe fn real<F: Copy>(which: Real) -> Option<F> {
    let at = REAL[which as usize].load(Relaxed);
    // SAFETY: by the caller's word; a function pointer is as large as a usize on every platform Specter runs on.
    (at != 0).then(|| unsafe { std::mem::transmute_copy::<usize, F>(&at) })
}

macro_rules! answer {
    ($which:expr, $real:expr, $ours:expr, $type:ty) => {{
        match $real {
            Some(found) => {
                REAL[$which as usize].store(found as usize, Relaxed);
                // SAFETY: Vulkan's functions are called through any function pointer type, and cast back by name.
                Some(unsafe { std::mem::transmute::<$type, unsafe extern "system" fn()>($ours) })
            }
            None => None,
        }
    }};
}

/// A device function as the presenter answers it; `None` for one it leaves alone. `real` is the loader's
/// `vkGetDeviceProcAddr`.
///
/// # Safety
/// As Vulkan asks of `vkGetDeviceProcAddr`.
pub unsafe fn device_proc(
    real: vk::PFN_vkGetDeviceProcAddr,
    device: vk::Device,
    name: *const c_char,
) -> Option<vk::PFN_vkVoidFunction> {
    // SAFETY: the caller's name, a C string.
    let said = unsafe { bytes(name) };
    if !crate::intercepts(said) {
        return None;
    }
    // SAFETY: as the caller.
    let found = unsafe { real(device, name) };
    Some(match said {
        b"vkCreateSwapchainKHR" => {
            answer!(Real::CreateSwapchain, found, create_swapchain, vk::PFN_vkCreateSwapchainKHR)
        }
        b"vkDestroySwapchainKHR" => {
            answer!(Real::DestroySwapchain, found, destroy_swapchain, vk::PFN_vkDestroySwapchainKHR)
        }
        b"vkGetSwapchainImagesKHR" => answer!(
            Real::GetSwapchainImages,
            found,
            get_swapchain_images,
            vk::PFN_vkGetSwapchainImagesKHR
        ),
        b"vkAcquireNextImageKHR" => answer!(
            Real::AcquireNextImage,
            found,
            acquire_next_image,
            vk::PFN_vkAcquireNextImageKHR
        ),
        b"vkAcquireNextImage2KHR" => answer!(
            Real::AcquireNextImage2,
            found,
            acquire_next_image2,
            vk::PFN_vkAcquireNextImage2KHR
        ),
        b"vkQueuePresentKHR" => {
            answer!(Real::QueuePresent, found, queue_present, vk::PFN_vkQueuePresentKHR)
        }
        b"vkDeviceWaitIdle" => {
            answer!(Real::DeviceWaitIdle, found, device_wait_idle, vk::PFN_vkDeviceWaitIdle)
        }
        b"vkDestroyDevice" => {
            answer!(Real::DestroyDevice, found, destroy_device, vk::PFN_vkDestroyDevice)
        }
        _ => return None,
    })
}

/// An instance function as the presenter answers it; `None` for one it leaves alone. `real` is the loader's
/// `vkGetInstanceProcAddr`.
///
/// # Safety
/// As Vulkan asks of `vkGetInstanceProcAddr`.
pub unsafe fn instance_proc(
    real: vk::PFN_vkGetInstanceProcAddr,
    instance: vk::Instance,
    name: *const c_char,
) -> Option<vk::PFN_vkVoidFunction> {
    if !crate::wanted() {
        return None;
    }
    // SAFETY: the caller's name, a C string.
    let said = unsafe { bytes(name) };
    // SAFETY: as the caller.
    let found = unsafe { real(instance, name) };
    Some(match said {
        b"vkEnumerateDeviceExtensionProperties" => answer!(
            Real::EnumerateDeviceExtensions,
            found,
            enumerate_device_extensions,
            vk::PFN_vkEnumerateDeviceExtensionProperties
        ),
        b"vkCreateWin32SurfaceKHR" => answer!(
            Real::CreateWin32Surface,
            found,
            create_win32_surface,
            vk::PFN_vkCreateWin32SurfaceKHR
        ),
        _ => return None,
    })
}

unsafe extern "system" fn enumerate_device_extensions(
    physical: vk::PhysicalDevice,
    layer: *const c_char,
    count: *mut u32,
    out: *mut vk::ExtensionProperties,
) -> vk::Result {
    // SAFETY: found when this was answered.
    let Some(real) = (unsafe {
        real::<vk::PFN_vkEnumerateDeviceExtensionProperties>(Real::EnumerateDeviceExtensions)
    }) else {
        return vk::Result::ERROR_INITIALIZATION_FAILED;
    };
    // SAFETY: the caller's arguments; all are read into a list of our own, which is then given out as Vulkan asks.
    unsafe {
        let mut all = 0u32;
        let result = real(physical, layer, &mut all, std::ptr::null_mut());
        if result != vk::Result::SUCCESS {
            return result;
        }
        let mut list = vec![vk::ExtensionProperties::default(); all as usize];
        let result = real(physical, layer, &mut all, list.as_mut_ptr());
        if result.as_raw() < 0 {
            return result;
        }
        list.truncate(all as usize);
        list.retain(|extension| {
            extension.extension_name_as_c_str().is_ok_and(|name| !crate::hidden(name))
        });
        if out.is_null() {
            *count = list.len() as u32;
            return vk::Result::SUCCESS;
        }
        let room = (*count as usize).min(list.len());
        std::ptr::copy_nonoverlapping(list.as_ptr(), out, room);
        *count = room as u32;
        if room < list.len() { vk::Result::INCOMPLETE } else { vk::Result::SUCCESS }
    }
}

unsafe extern "system" fn create_win32_surface(
    instance: vk::Instance,
    info: *const vk::Win32SurfaceCreateInfoKHR<'_>,
    allocator: *const vk::AllocationCallbacks<'_>,
    out: *mut vk::SurfaceKHR,
) -> vk::Result {
    // SAFETY: found when this was answered.
    let Some(real) = (unsafe { real::<vk::PFN_vkCreateWin32SurfaceKHR>(Real::CreateWin32Surface) })
    else {
        return vk::Result::ERROR_INITIALIZATION_FAILED;
    };
    // SAFETY: the caller's arguments, handed on; after success `out` holds the surface and `info` its window.
    unsafe {
        let result = real(instance, info, allocator, out);
        if result == vk::Result::SUCCESS && !info.is_null() {
            crate::surface_window(*out, (*info).hwnd);
        }
        result
    }
}

/// Where the presenter's images are kept, and the images themselves.
struct Owned {
    image: vk::Image,
    memory: vk::DeviceMemory,
    /// For the warp to read it by.
    view: vk::ImageView,
}

/// A stand-in swapchain: DXVK's to draw into, Specter's to show.
pub(crate) struct Chain {
    handle: u64,
    surface: vk::SurfaceKHR,
    format: vk::Format,
    color_space: vk::ColorSpaceKHR,
    extent: vk::Extent2D,
    images: Vec<Owned>,
    /// The images DXVK may acquire.
    free: Mutex<VecDeque<u32>>,
    freed: Condvar,
    /// The real swapchain went out of date: DXVK is told so, and makes a new stand-in.
    stale: AtomicBool,
}

impl Chain {
    fn give_back(&self, index: u32) {
        lock(&self.free).push_back(index);
        self.freed.notify_all();
    }

    /// An image for DXVK, waiting up to `timeout` nanoseconds for one.
    fn take(&self, timeout: u64) -> Option<u32> {
        let mut free = lock(&self.free);
        let until = Instant::now() + Duration::from_nanos(timeout.min(60_000_000_000));
        loop {
            if let Some(index) = free.pop_front() {
                return Some(index);
            }
            let now = Instant::now();
            if now >= until {
                return None;
            }
            free = self
                .freed
                .wait_timeout(free, until - now)
                .map_or_else(|broken| broken.into_inner().0, |(free, _)| free);
        }
    }
}

/// One of the game's frames, drawn by DXVK into a stand-in image.
#[derive(Clone)]
struct Frame {
    chain: Shared<Chain>,
    index: u32,
    /// The value of the timeline semaphore that says DXVK is done drawing it.
    made: u64,
    /// When DXVK handed it in.
    arrived: Instant,
}

enum Job {
    Frame(Frame),
    /// A stand-in goes: its real swapchain with it; then the sender is answered.
    Forget(u64, mpsc::Sender<()>),
    Stop,
}

#[derive(Default)]
struct Line {
    jobs: VecDeque<Job>,
    frames: usize,
}

/// What the game's thread knows of the real swapchain on screen, for Reflex.
struct Shown {
    swapchain: vk::SwapchainKHR,
    /// Low latency on, and the shortest interval, as last set on it.
    mode: Option<(bool, u32)>,
    present_mode: vk::PresentModeKHR,
}

/// For one-off work on the presenter's queue: images made ready for DXVK.
struct Once {
    pool: vk::CommandPool,
    commands: vk::CommandBuffer,
    fence: vk::Fence,
}

pub(crate) struct Presenter {
    physical: vk::PhysicalDevice,
    device: ash::Device,
    swapchain: khr::swapchain::Device,
    surface: khr::surface::Instance,
    present_wait: Option<khr::present_wait::Device>,
    low_latency: Option<nv::low_latency2::Device>,
    anti_lag: Option<AntiLag>,
    present_id: bool,
    memory: vk::PhysicalDeviceMemoryProperties,
    sound_stamp: (f32, u32),
    family: u32,
    /// The families the stand-in images are shared by: DXVK's, and the presenter's where it is another.
    sharing: Vec<u32>,
    /// The presenter's family draws, so it can scale with a blit.
    graphics: bool,
    queue: Mutex<vk::Queue>,
    /// Signalled by DXVK's queue as each frame is done.
    made: vk::Semaphore,
    made_count: AtomicU64,
    /// Signalled by the driver when Reflex lets the game's next frame start.
    sleep: vk::Semaphore,
    sleep_count: AtomicU64,
    /// Where the renderer's last command leaves the number of the pictures it kept (first), and each present's copy
    /// of it (after, `MARKS` of them), copied on DXVK's queue by `marks`.
    tags: Mapped,
    marks_pool: vk::CommandPool,
    marks: Vec<vk::CommandBuffer>,
    /// The renderer's pictures, and how the camera follows the mouse.
    ring: Mutex<Ring>,
    /// Signalled on the presenter's queue as the warps that read the ring are done.
    read: vk::Semaphore,
    read_count: AtomicU64,
    once: Mutex<Once>,
    chains: Mutex<HashMap<u64, Shared<Chain>>>,
    handles: AtomicU64,
    line: Mutex<Line>,
    moved: Condvar,
    shown: Mutex<Shown>,
    thread: Mutex<Option<std::thread::JoinHandle<()>>>,
    /// Something went wrong that cannot be put right: stand-ins are made no more, DXVK presents as before.
    broken: AtomicBool,
    /// The device, for the card makers' Frame Generation; and whether it has what NVIDIA's NGX needs.
    vendor: Card,
    ngx: bool,
    /// Who makes the frames between, and why not another, for the menu.
    making: Mutex<String>,
}

/// The renderer's pictures, kept for the warp.
#[derive(Default)]
struct Ring {
    kept: Vec<Option<Kept>>,
    next: usize,
    numbers: u32,
    before: Option<Camera>,
    follow: Follow,
    base_fov: f32,
}

/// What the present thread takes of a kept picture for one warp.
struct Taken {
    picture: vk::ImageView,
    motion: vk::ImageView,
    /// The images themselves, with their views: picture, motion, depth.
    images: [(vk::Image, vk::ImageView); 3],
    shown: [u32; 2],
    traced: [u32; 2],
    camera: Camera,
    zoom: [f32; 2],
    before: Option<Camera>,
    anchor: Option<Anchor>,
    fit: Option<Fit>,
    up: Option<[f32; 3]>,
}

/// The first handle given to a stand-in: never one the driver would give (they are addresses, or small numbers).
const FIRST_HANDLE: u64 = 0x5350_4543_0000_0001;

/// Starts the presenter on a device just made.
pub fn start(made: Made) {
    let Some((family, index)) = made.queue else {
        say!("no queue of its own for the presenter: DXVK presents, as before");
        return;
    };
    // SAFETY: the handles are live: the device was just made with this queue and these extensions.
    let presenter = unsafe { Presenter::new(&made, family, index) };
    match presenter {
        Ok(presenter) => {
            let presenter = Shared::new(presenter);
            let runs = presenter.clone();
            let thread = std::thread::Builder::new()
                .name("specter presenting".into())
                .spawn(move || Shower::run(runs));
            match thread {
                Ok(thread) => *lock(&presenter.thread) = Some(thread),
                Err(error) => {
                    say!("the presenter's thread did not start: {error}");
                    return;
                }
            }
            say!("Specter presents: queue {index} of family {family}, {:?}", made.have);
            *lock(&PRESENTER) = Some(presenter);
        }
        Err(error) => say!("the presenter did not start ({error}): DXVK presents, as before"),
    }
}

impl Presenter {
    /// # Safety
    /// The handles in `made` are live and the device has this queue.
    unsafe fn new(made: &Made, family: u32, index: u32) -> Result<Self, vk::Result> {
        // SAFETY: by the caller's word.
        unsafe {
            let entry =
                ash::Entry::from_static_fn(ash::StaticFn { get_instance_proc_addr: made.loader });
            let device = made.device.clone();
            let instance = made.instance.clone();
            let have = made.have;
            let queue = device.get_device_queue(family, index);
            let families = instance.get_physical_device_queue_family_properties(made.physical);
            let graphics = families
                .get(family as usize)
                .is_some_and(|f| f.queue_flags.contains(vk::QueueFlags::GRAPHICS));
            let mut sharing = vec![made.game_family];
            if family != made.game_family {
                sharing.push(family);
            }
            let timeline = || {
                let mut kind = vk::SemaphoreTypeCreateInfo::default()
                    .semaphore_type(vk::SemaphoreType::TIMELINE)
                    .initial_value(0);
                device.create_semaphore(
                    &vk::SemaphoreCreateInfo::default().push_next(&mut kind),
                    None,
                )
            };
            let made_semaphore = timeline()?;
            let sleep = timeline()?;
            let read = timeline()?;
            let memory = instance.get_physical_device_memory_properties(made.physical);
            let usage = vk::BufferUsageFlags::TRANSFER_SRC | vk::BufferUsageFlags::TRANSFER_DST;
            let tags = Mapped::new(&device, &memory, 4 + 4 * MARKS as u64, usage)?;
            let marks_pool = device.create_command_pool(
                &vk::CommandPoolCreateInfo::default().queue_family_index(made.game_family),
                None,
            )?;
            let marks = device.allocate_command_buffers(
                &vk::CommandBufferAllocateInfo::default()
                    .command_pool(marks_pool)
                    .command_buffer_count(MARKS as u32),
            )?;
            for (at, &commands) in marks.iter().enumerate() {
                record_mark(&device, commands, tags.buffer, at)?;
            }
            let pool = device.create_command_pool(
                &vk::CommandPoolCreateInfo::default()
                    .queue_family_index(family)
                    .flags(vk::CommandPoolCreateFlags::RESET_COMMAND_BUFFER),
                None,
            )?;
            let commands = device.allocate_command_buffers(
                &vk::CommandBufferAllocateInfo::default()
                    .command_pool(pool)
                    .command_buffer_count(1),
            )?[0];
            let fence = device.create_fence(&vk::FenceCreateInfo::default(), None)?;
            let low_latency = (have.low_latency && have.present_id)
                .then(|| nv::low_latency2::Device::new(&instance, &device));
            if let Some(low_latency) = &low_latency {
                // (the presenter's queue shows frames outside the game's own: Reflex is told so)
                let kind = vk::OutOfBandQueueTypeInfoNV::default()
                    .queue_type(vk::OutOfBandQueueTypeNV::PRESENT);
                low_latency.queue_notify_out_of_band(queue, &kind);
            }
            let anti_lag =
                if have.anti_lag { AntiLag::load(&instance, device.handle()) } else { None };
            let vendor = Card {
                instance: instance.handle(),
                physical: made.physical,
                device: device.handle(),
                get_instance: made.loader,
                get_device: instance.fp_v1_0().get_device_proc_addr,
            };
            Ok(Presenter {
                vendor,
                ngx: made.ngx,
                making: Mutex::new(String::new()),
                swapchain: khr::swapchain::Device::new(&instance, &device),
                surface: khr::surface::Instance::new(&entry, &instance),
                present_wait: (have.present_wait && have.present_id)
                    .then(|| khr::present_wait::Device::new(&instance, &device)),
                low_latency,
                anti_lag,
                present_id: have.present_id,
                memory,
                sound_stamp: (
                    instance.get_physical_device_properties(made.physical).limits.timestamp_period,
                    families.get(family as usize).map_or(0, |f| f.timestamp_valid_bits),
                ),
                physical: made.physical,
                family,
                sharing,
                graphics,
                queue: Mutex::new(queue),
                made: made_semaphore,
                made_count: AtomicU64::new(0),
                sleep,
                sleep_count: AtomicU64::new(0),
                tags,
                marks_pool,
                marks,
                ring: Mutex::new(Ring {
                    kept: (0..RING).map(|_| None).collect(),
                    ..Ring::default()
                }),
                read,
                read_count: AtomicU64::new(0),
                once: Mutex::new(Once { pool, commands, fence }),
                chains: Mutex::new(HashMap::new()),
                handles: AtomicU64::new(FIRST_HANDLE),
                line: Mutex::new(Line::default()),
                moved: Condvar::new(),
                shown: Mutex::new(Shown {
                    swapchain: vk::SwapchainKHR::null(),
                    mode: None,
                    present_mode: vk::PresentModeKHR::FIFO,
                }),
                thread: Mutex::new(None),
                broken: AtomicBool::new(false),
                device,
            })
        }
    }

    fn chain(&self, handle: vk::SwapchainKHR) -> Option<Shared<Chain>> {
        lock(&self.chains).get(&handle.as_raw()).cloned()
    }

    fn push(&self, job: Job) {
        let mut line = lock(&self.line);
        if matches!(job, Job::Frame(_)) {
            line.frames += 1;
        }
        line.jobs.push_back(job);
        self.moved.notify_all();
    }

    /// The next job, or `None` once `until` has come with none.
    fn next_job_until(&self, until: Option<Instant>) -> Option<Job> {
        let Some(until) = until else { return Some(self.next_job()) };
        let mut line = lock(&self.line);
        loop {
            if let Some(job) = line.jobs.pop_front() {
                if matches!(job, Job::Frame(_)) {
                    line.frames -= 1;
                    self.moved.notify_all();
                }
                return Some(job);
            }
            let now = Instant::now();
            if now >= until {
                return None;
            }
            let left = until - now;
            if left > Duration::from_millis(2) {
                // (waits like this one wake up to a millisecond late: the last of it is left to the timer)
                line = self
                    .moved
                    .wait_timeout(line, left - Duration::from_millis(1))
                    .map_or_else(|broken| broken.into_inner().0, |(line, _)| line);
            } else {
                drop(line);
                crate::timer::sleep_until(until);
                line = lock(&self.line);
                if line.jobs.is_empty() {
                    return None;
                }
            }
        }
    }

    fn next_job(&self) -> Job {
        let mut line = lock(&self.line);
        loop {
            if let Some(job) = line.jobs.pop_front() {
                if matches!(job, Job::Frame(_)) {
                    line.frames -= 1;
                    self.moved.notify_all();
                }
                return job;
            }
            line = self.moved.wait(line).unwrap_or_else(|broken| broken.into_inner());
        }
    }

    /// Waits while more than `most` frames wait to be shown.
    fn hold_back(&self, most: usize) {
        let mut line = lock(&self.line);
        let until = Instant::now() + Duration::from_millis(250);
        while line.frames > most {
            let now = Instant::now();
            if now >= until {
                return;
            }
            line = self
                .moved
                .wait_timeout(line, until - now)
                .map_or_else(|broken| broken.into_inner().0, |(line, _)| line);
        }
    }

    /// Hands work in on the presenter's queue.
    fn submit(&self, submits: &[vk::SubmitInfo], fence: vk::Fence) -> Result<(), vk::Result> {
        let queue = lock(&self.queue);
        // SAFETY: the queue is the presenter's, held here.
        unsafe { self.device.queue_submit(*queue, submits, fence) }
    }

    /// Records and runs work on the presenter's queue, and waits for it.
    fn once(&self, record: impl FnOnce(&ash::Device, vk::CommandBuffer)) -> Result<(), vk::Result> {
        let once = lock(&self.once);
        // SAFETY: the buffer and fence are this one's, used under its lock only.
        unsafe {
            let device = &self.device;
            device.reset_command_buffer(once.commands, vk::CommandBufferResetFlags::empty())?;
            device.begin_command_buffer(
                once.commands,
                &vk::CommandBufferBeginInfo::default()
                    .flags(vk::CommandBufferUsageFlags::ONE_TIME_SUBMIT),
            )?;
            record(device, once.commands);
            device.end_command_buffer(once.commands)?;
            let commands = [once.commands];
            self.submit(&[vk::SubmitInfo::default().command_buffers(&commands)], once.fence)?;
            device.wait_for_fences(&[once.fence], true, 5_000_000_000)?;
            device.reset_fences(&[once.fence])?;
        }
        Ok(())
    }

    fn memory_type(&self, bits: u32, wanted: vk::MemoryPropertyFlags) -> Option<u32> {
        (0..self.memory.memory_type_count).find(|&at| {
            bits & (1 << at) != 0
                && self.memory.memory_types[at as usize].property_flags.contains(wanted)
        })
    }

    /// A stand-in for the swapchain DXVK asks for.
    ///
    /// # Safety
    /// `info` is DXVK's, valid by Vulkan's rules.
    unsafe fn stand_in(&self, info: &vk::SwapchainCreateInfoKHR) -> Result<u64, vk::Result> {
        // SAFETY: by the caller's word; every object made is the presenter's, freed when the stand-in goes.
        unsafe {
            if !self
                .surface
                .get_physical_device_surface_support(self.physical, self.family, info.surface)
                .unwrap_or(false)
            {
                say!("the presenter's queue cannot show on this window");
                return Err(vk::Result::ERROR_SURFACE_LOST_KHR);
            }
            // The formats DXVK will view the images as, where it asked for more than one
            let mut views: Vec<vk::Format> = Vec::new();
            let mut at = info.p_next.cast::<vk::BaseInStructure>();
            while !at.is_null() {
                if (*at).s_type == vk::StructureType::IMAGE_FORMAT_LIST_CREATE_INFO {
                    let list = &*at.cast::<vk::ImageFormatListCreateInfo>();
                    if list.view_format_count > 0 {
                        views = std::slice::from_raw_parts(
                            list.p_view_formats,
                            list.view_format_count as usize,
                        )
                        .to_vec();
                    }
                }
                at = (*at).p_next;
            }
            let mutable = info.flags.contains(vk::SwapchainCreateFlagsKHR::MUTABLE_FORMAT);
            // (one shown, one waiting, one DXVK draws in, and one frames are made from)
            let count = info.min_image_count.max(4);
            let usage =
                info.image_usage | vk::ImageUsageFlags::TRANSFER_SRC | vk::ImageUsageFlags::SAMPLED;
            let mut images = Vec::new();
            let made = (|| {
                for _ in 0..count {
                    let mut list = vk::ImageFormatListCreateInfo::default().view_formats(&views);
                    let mut image_info = vk::ImageCreateInfo::default()
                        .image_type(vk::ImageType::TYPE_2D)
                        .format(info.image_format)
                        .extent(vk::Extent3D {
                            width: info.image_extent.width,
                            height: info.image_extent.height,
                            depth: 1,
                        })
                        .mip_levels(1)
                        .array_layers(info.image_array_layers.max(1))
                        .samples(vk::SampleCountFlags::TYPE_1)
                        .tiling(vk::ImageTiling::OPTIMAL)
                        .usage(usage)
                        .initial_layout(vk::ImageLayout::UNDEFINED);
                    image_info = if self.sharing.len() > 1 {
                        image_info
                            .sharing_mode(vk::SharingMode::CONCURRENT)
                            .queue_family_indices(&self.sharing)
                    } else {
                        image_info.sharing_mode(vk::SharingMode::EXCLUSIVE)
                    };
                    if mutable {
                        image_info = image_info.flags(vk::ImageCreateFlags::MUTABLE_FORMAT);
                        if !views.is_empty() {
                            image_info = image_info.push_next(&mut list);
                        }
                    }
                    let image = self.device.create_image(&image_info, None)?;
                    let needs = self.device.get_image_memory_requirements(image);
                    let Some(kind) = self
                        .memory_type(needs.memory_type_bits, vk::MemoryPropertyFlags::DEVICE_LOCAL)
                    else {
                        self.device.destroy_image(image, None);
                        return Err(vk::Result::ERROR_OUT_OF_DEVICE_MEMORY);
                    };
                    let mut alone = vk::MemoryDedicatedAllocateInfo::default().image(image);
                    let allocate = vk::MemoryAllocateInfo::default()
                        .allocation_size(needs.size)
                        .memory_type_index(kind)
                        .push_next(&mut alone);
                    let memory = match self.device.allocate_memory(&allocate, None) {
                        Ok(memory) => memory,
                        Err(error) => {
                            self.device.destroy_image(image, None);
                            return Err(error);
                        }
                    };
                    images.push(Owned { image, memory, view: vk::ImageView::null() });
                    self.device.bind_image_memory(image, memory, 0)?;
                    let view = self.device.create_image_view(
                        &vk::ImageViewCreateInfo::default()
                            .image(image)
                            .view_type(vk::ImageViewType::TYPE_2D)
                            .format(info.image_format)
                            .subresource_range(COLOR),
                        None,
                    )?;
                    if let Some(owned) = images.last_mut() {
                        owned.view = view;
                    }
                }
                // As DXVK finds an image it acquires: as if presented before
                self.once(|device, commands| {
                    let barriers: Vec<_> = images
                        .iter()
                        .map(|owned| {
                            vk::ImageMemoryBarrier::default()
                                .old_layout(vk::ImageLayout::UNDEFINED)
                                .new_layout(vk::ImageLayout::PRESENT_SRC_KHR)
                                .src_queue_family_index(vk::QUEUE_FAMILY_IGNORED)
                                .dst_queue_family_index(vk::QUEUE_FAMILY_IGNORED)
                                .image(owned.image)
                                .subresource_range(COLOR)
                        })
                        .collect();
                    device.cmd_pipeline_barrier(
                        commands,
                        vk::PipelineStageFlags::TOP_OF_PIPE,
                        vk::PipelineStageFlags::BOTTOM_OF_PIPE,
                        vk::DependencyFlags::empty(),
                        &[],
                        &[],
                        &barriers,
                    );
                })
            })();
            if let Err(error) = made {
                for owned in images {
                    self.free_image(owned);
                }
                return Err(error);
            }
            let handle = self.handles.fetch_add(1, Relaxed);
            let chain = Chain {
                handle,
                surface: info.surface,
                format: info.image_format,
                color_space: info.image_color_space,
                extent: info.image_extent,
                free: Mutex::new((0..images.len() as u32).collect()),
                images,
                freed: Condvar::new(),
                stale: AtomicBool::new(false),
            };
            say!(
                "stand-in swapchain {:#x}: {} images of {}x{} {:?}, {:?}",
                handle,
                chain.images.len(),
                chain.extent.width,
                chain.extent.height,
                chain.format,
                info.present_mode
            );
            lock(&self.chains).insert(handle, Shared::new(chain));
            Ok(handle)
        }
    }

    fn free_image(&self, owned: Owned) {
        // SAFETY: the image and its memory are the presenter's, no longer used.
        unsafe {
            self.device.destroy_image_view(owned.view, None);
            self.device.destroy_image(owned.image, None);
            self.device.free_memory(owned.memory, None);
        }
    }

    fn wait_idle(&self) {
        let queue = lock(&self.queue);
        // SAFETY: the queue is the presenter's, held here.
        let _ = unsafe { self.device.queue_wait_idle(*queue) };
    }

    /// Stops the thread and frees all that is the presenter's; the device is about to go.
    fn end(&self) {
        self.push(Job::Stop);
        if let Some(thread) = lock(&self.thread).take() {
            let _ = thread.join();
        }
        self.wait_idle();
        let chains: Vec<_> = lock(&self.chains).drain().map(|(_, chain)| chain).collect();
        for chain in chains {
            if let Ok(chain) = Shared::try_unwrap(chain) {
                for owned in chain.images {
                    self.free_image(owned);
                }
            }
        }
        // SAFETY: nothing of these is in use any more: the queue is idle and the thread gone.
        unsafe {
            let once = lock(&self.once);
            self.device.destroy_fence(once.fence, None);
            self.device.destroy_command_pool(once.pool, None);
            self.device.destroy_semaphore(self.made, None);
            self.device.destroy_semaphore(self.sleep, None);
            self.device.destroy_semaphore(self.read, None);
            self.device.destroy_command_pool(self.marks_pool, None);
            self.tags.free(&self.device);
            for kept in lock(&self.ring).kept.iter_mut().filter_map(Option::take) {
                kept.picture.free(&self.device);
                kept.motion.free(&self.device);
                kept.depth.free(&self.device);
            }
        }
    }

    /// Images for the renderer to leave this frame's picture and motion in, for the warp: `shown` and `traced` their
    /// sizes, `camera` the frame's, `mouse` as the game read it for the frame. `None` where none is free in time.
    fn keep(
        &self,
        shown: [u32; 2],
        traced: [u32; 2],
        camera: Camera,
        mouse: Option<[f64; 2]>,
        held: bool,
    ) -> Result<Option<Keep>, vk::Result> {
        // The oldest is taken: no warp is begun on it from now on, and the card finishes those that are
        let (at, until) = {
            let mut ring = lock(&self.ring);
            let at = ring.next;
            ring.next = (at + 1) % RING;
            let until = ring.kept[at].as_mut().map_or(0, |kept| {
                kept.number = 0;
                kept.read_until
            });
            (at, until)
        };
        if until > 0 {
            let semaphores = [self.read];
            let values = [until];
            let wait = vk::SemaphoreWaitInfo::default().semaphores(&semaphores).values(&values);
            // SAFETY: the semaphore is the presenter's.
            if unsafe { self.device.wait_semaphores(&wait, 100_000_000) }.is_err() {
                return Ok(None);
            }
        }
        let mut ring = lock(&self.ring);
        let fits =
            ring.kept[at].as_ref().is_some_and(|kept| kept.shown == shown && kept.traced == traced);
        if !fits {
            // SAFETY: the card is done with the old ones: read by warps waited for above, written frames ago.
            unsafe {
                if let Some(old) = ring.kept[at].take() {
                    old.picture.free(&self.device);
                    old.motion.free(&self.device);
                    old.depth.free(&self.device);
                }
                // (read by the warp, and by NVIDIA's and AMD's frame generation, which may read them as storage)
                let usage = vk::ImageUsageFlags::TRANSFER_DST
                    | vk::ImageUsageFlags::SAMPLED
                    | vk::ImageUsageFlags::STORAGE;
                let extent = |[width, height]: [u32; 2]| vk::Extent2D { width, height };
                let wanted = [
                    (extent(shown), vk::Format::R8G8B8A8_UNORM),
                    (extent(traced), vk::Format::R16G16_SFLOAT),
                    (extent(traced), vk::Format::R32_SFLOAT),
                ];
                let mut made = Vec::new();
                for size in wanted {
                    match warp::image(&self.device, &self.memory, &self.sharing, size, usage) {
                        Ok(image) => made.push(image),
                        Err(error) => {
                            for image in made {
                                image.free(&self.device);
                            }
                            return Err(error);
                        }
                    }
                }
                let images: Vec<vk::Image> = made.iter().map(|made| made.image).collect();
                // (all in the general layout from now on: the renderer copies into them so, the warp reads them so)
                let general = self.once(|device, commands| {
                    let barriers: Vec<_> = images
                        .iter()
                        .map(|&image| {
                            vk::ImageMemoryBarrier::default()
                                .old_layout(vk::ImageLayout::UNDEFINED)
                                .new_layout(vk::ImageLayout::GENERAL)
                                .src_queue_family_index(vk::QUEUE_FAMILY_IGNORED)
                                .dst_queue_family_index(vk::QUEUE_FAMILY_IGNORED)
                                .image(image)
                                .subresource_range(COLOR)
                        })
                        .collect();
                    device.cmd_pipeline_barrier(
                        commands,
                        vk::PipelineStageFlags::TOP_OF_PIPE,
                        vk::PipelineStageFlags::BOTTOM_OF_PIPE,
                        vk::DependencyFlags::empty(),
                        &[],
                        &[],
                        &barriers,
                    );
                });
                if let Err(error) = general {
                    for image in made {
                        image.free(&self.device);
                    }
                    return Err(error);
                }
                let [picture, motion, depth]: [Img; 3] =
                    made.try_into().unwrap_or_else(|_| unreachable!());
                ring.kept[at] = Some(Kept {
                    picture,
                    motion,
                    depth,
                    shown,
                    traced,
                    number: 0,
                    camera,
                    zoom: [1.; 2],
                    before: None,
                    anchor: None,
                    fit: None,
                    up: None,
                    read_until: 0,
                });
            }
        }
        ring.numbers = ring.numbers.wrapping_add(1).max(1);
        let number = ring.numbers;
        let before = ring.before.replace(camera);
        let anchor = mouse.and_then(|mouse| ring.follow.add(camera, mouse));
        let (fit, up) = (ring.follow.fit(), ring.follow.up());
        let tan = camera.tangent[0].abs().max(0.001);
        if ring.base_fov == 0. || (!held && tan > ring.base_fov) {
            ring.base_fov = tan;
        }
        let game_zoom = (tan / ring.base_fov).clamp(0.03, 1.);
        let zoom = if held { game_zoom.min(0.35) } else { game_zoom };
        let Some(kept) = ring.kept[at].as_mut() else { return Ok(None) };
        kept.zoom = [zoom, zoom / game_zoom];
        kept.number = number;
        kept.camera = camera;
        kept.before = before;
        kept.anchor = anchor;
        kept.fit = fit;
        kept.up = up;
        Ok(Some(Keep {
            picture: kept.picture.image,
            motion: kept.motion.image,
            depth: kept.depth.image,
            tags: self.tags.buffer,
            tag: number,
        }))
    }

    /// What a warp would need of the kept picture with this number, where it is still there.
    fn peek(&self, number: u32) -> Option<Taken> {
        self.taken(number, false).map(|(taken, _)| taken)
    }

    /// The same, kept from the renderer until the card has signalled the read semaphore with the value given.
    fn reserve(&self, number: u32) -> Option<(Taken, u64)> {
        self.taken(number, true)
    }

    fn taken(&self, number: u32, reserve: bool) -> Option<(Taken, u64)> {
        if number == 0 {
            return None;
        }
        let mut ring = lock(&self.ring);
        let kept = ring.kept.iter_mut().flatten().find(|kept| kept.number == number)?;
        let mut read = 0;
        if reserve {
            read = self.read_count.fetch_add(1, Relaxed) + 1;
            kept.read_until = read;
        }
        let taken = Taken {
            picture: kept.picture.view,
            motion: kept.motion.view,
            images: [&kept.picture, &kept.motion, &kept.depth].map(|made| (made.image, made.view)),
            shown: kept.shown,
            traced: kept.traced,
            camera: kept.camera,
            zoom: kept.zoom,
            before: kept.before,
            anchor: kept.anchor,
            fit: kept.fit,
            up: kept.up,
        };
        Some((taken, read))
    }
}

/// Records what is handed in beside each present on DXVK's queue: the number the renderer left (or nought) is
/// copied to the present's place, `at`, and cleared, for the present thread to read once the frame is done.
///
/// # Safety
/// The buffer is new, from a pool of DXVK's family; `tags` is as long as `MARKS` places and one.
unsafe fn record_mark(
    device: &ash::Device,
    commands: vk::CommandBuffer,
    tags: vk::Buffer,
    at: usize,
) -> Result<(), vk::Result> {
    let barrier = |src_stage, src, dst_stage, dst| {
        (
            src_stage,
            dst_stage,
            [vk::MemoryBarrier::default().src_access_mask(src).dst_access_mask(dst)],
        )
    };
    let transfer = vk::PipelineStageFlags::TRANSFER;
    let (read, write) = (vk::AccessFlags::TRANSFER_READ, vk::AccessFlags::TRANSFER_WRITE);
    // SAFETY: by the caller's word.
    unsafe {
        device.begin_command_buffer(commands, &vk::CommandBufferBeginInfo::default())?;
        let steps = [
            // (after all that came before on the queue: the renderer's own writing of the number)
            barrier(
                vk::PipelineStageFlags::ALL_COMMANDS,
                vk::AccessFlags::MEMORY_WRITE,
                transfer,
                read | write,
            ),
        ];
        for (src, dst, memory) in &steps {
            device.cmd_pipeline_barrier(
                commands,
                *src,
                *dst,
                vk::DependencyFlags::empty(),
                memory,
                &[],
                &[],
            );
        }
        let place = 4 + 4 * at as u64;
        device.cmd_copy_buffer(
            commands,
            tags,
            tags,
            &[vk::BufferCopy::default().src_offset(0).dst_offset(place).size(4)],
        );
        let (src, dst, memory) = barrier(transfer, read | write, transfer, write);
        device.cmd_pipeline_barrier(
            commands,
            src,
            dst,
            vk::DependencyFlags::empty(),
            &memory,
            &[],
            &[],
        );
        device.cmd_fill_buffer(commands, tags, 0, 4, 0);
        let (src, dst, memory) =
            barrier(transfer, write, vk::PipelineStageFlags::HOST, vk::AccessFlags::HOST_READ);
        device.cmd_pipeline_barrier(
            commands,
            src,
            dst,
            vk::DependencyFlags::empty(),
            &memory,
            &[],
            &[],
        );
        device.end_command_buffer(commands)
    }
}

const COLOR: vk::ImageSubresourceRange = vk::ImageSubresourceRange {
    aspect_mask: vk::ImageAspectFlags::COLOR,
    base_mip_level: 0,
    level_count: 1,
    base_array_layer: 0,
    layer_count: 1,
};

const LAYERS: vk::ImageSubresourceLayers = vk::ImageSubresourceLayers {
    aspect_mask: vk::ImageAspectFlags::COLOR,
    mip_level: 0,
    base_array_layer: 0,
    layer_count: 1,
};

fn ours(device: vk::Device) -> Option<Shared<Presenter>> {
    presenter().filter(|presenter| presenter.device.handle() == device)
}

unsafe extern "system" fn create_swapchain(
    device: vk::Device,
    info: *const vk::SwapchainCreateInfoKHR<'_>,
    allocator: *const vk::AllocationCallbacks<'_>,
    out: *mut vk::SwapchainKHR,
) -> vk::Result {
    // SAFETY: found when this was answered.
    let Some(real) = (unsafe { real::<vk::PFN_vkCreateSwapchainKHR>(Real::CreateSwapchain) })
    else {
        return vk::Result::ERROR_INITIALIZATION_FAILED;
    };
    // SAFETY: the caller's arguments, valid by Vulkan's rules.
    unsafe {
        if let Some(presenter) = ours(device).filter(|p| !p.broken.load(Relaxed)) {
            match presenter.stand_in(&*info) {
                Ok(handle) => {
                    *out = vk::SwapchainKHR::from_raw(handle);
                    return vk::Result::SUCCESS;
                }
                Err(error) => {
                    say!("no stand-in swapchain ({error}): DXVK presents, as before");
                    presenter.broken.store(true, Relaxed);
                }
            }
        }
        real(device, info, allocator, out)
    }
}

unsafe extern "system" fn destroy_swapchain(
    device: vk::Device,
    swapchain: vk::SwapchainKHR,
    allocator: *const vk::AllocationCallbacks<'_>,
) {
    if let Some(presenter) = ours(device) {
        let chain = lock(&presenter.chains).remove(&swapchain.as_raw());
        if let Some(chain) = chain {
            let (done, wait) = mpsc::channel();
            presenter.push(Job::Forget(chain.handle, done));
            let _ = wait.recv_timeout(Duration::from_secs(5));
            presenter.wait_idle();
            match Shared::try_unwrap(chain) {
                Ok(chain) => {
                    for owned in chain.images {
                        presenter.free_image(owned);
                    }
                }
                Err(_) => {
                    say!("a stand-in swapchain is still in use as it goes; its images are kept")
                }
            }
            return;
        }
    }
    // SAFETY: found when this was answered; the caller's arguments, handed on.
    if let Some(real) = unsafe { real::<vk::PFN_vkDestroySwapchainKHR>(Real::DestroySwapchain) } {
        unsafe { real(device, swapchain, allocator) }
    }
}

unsafe extern "system" fn get_swapchain_images(
    device: vk::Device,
    swapchain: vk::SwapchainKHR,
    count: *mut u32,
    out: *mut vk::Image,
) -> vk::Result {
    if let Some(chain) = ours(device).and_then(|presenter| presenter.chain(swapchain)) {
        // SAFETY: as Vulkan asks: `count` is valid, and `out` null or as long as it says.
        unsafe {
            if out.is_null() {
                *count = chain.images.len() as u32;
                return vk::Result::SUCCESS;
            }
            let room = (*count as usize).min(chain.images.len());
            for (at, owned) in chain.images.iter().take(room).enumerate() {
                *out.add(at) = owned.image;
            }
            *count = room as u32;
            return if room < chain.images.len() {
                vk::Result::INCOMPLETE
            } else {
                vk::Result::SUCCESS
            };
        }
    }
    // SAFETY: found when this was answered; the caller's arguments, handed on.
    match unsafe { real::<vk::PFN_vkGetSwapchainImagesKHR>(Real::GetSwapchainImages) } {
        Some(real) => unsafe { real(device, swapchain, count, out) },
        None => vk::Result::ERROR_INITIALIZATION_FAILED,
    }
}

/// An image of a stand-in for DXVK: `semaphore` and `fence` are signalled on the presenter's queue, after any copy
/// of the image handed in before.
fn acquire(
    presenter: &Presenter,
    chain: &Chain,
    timeout: u64,
    semaphore: vk::Semaphore,
    fence: vk::Fence,
) -> Result<u32, vk::Result> {
    if chain.stale.load(Relaxed) {
        return Err(vk::Result::ERROR_OUT_OF_DATE_KHR);
    }
    let Some(index) = chain.take(timeout) else {
        return Err(if timeout == 0 { vk::Result::NOT_READY } else { vk::Result::TIMEOUT });
    };
    if semaphore != vk::Semaphore::null() || fence != vk::Fence::null() {
        let signal = [semaphore];
        let mut submit = vk::SubmitInfo::default();
        if semaphore != vk::Semaphore::null() {
            submit = submit.signal_semaphores(&signal);
        }
        if let Err(error) = presenter.submit(&[submit], fence) {
            chain.give_back(index);
            return Err(error);
        }
    }
    Ok(index)
}

unsafe extern "system" fn acquire_next_image(
    device: vk::Device,
    swapchain: vk::SwapchainKHR,
    timeout: u64,
    semaphore: vk::Semaphore,
    fence: vk::Fence,
    index: *mut u32,
) -> vk::Result {
    if let Some(presenter) = ours(device)
        && let Some(chain) = presenter.chain(swapchain)
    {
        return match acquire(&presenter, &chain, timeout, semaphore, fence) {
            // SAFETY: the caller's place for the index.
            Ok(got) => unsafe {
                *index = got;
                vk::Result::SUCCESS
            },
            Err(error) => error,
        };
    }
    // SAFETY: found when this was answered; the caller's arguments, handed on.
    match unsafe { real::<vk::PFN_vkAcquireNextImageKHR>(Real::AcquireNextImage) } {
        Some(real) => unsafe { real(device, swapchain, timeout, semaphore, fence, index) },
        None => vk::Result::ERROR_INITIALIZATION_FAILED,
    }
}

unsafe extern "system" fn acquire_next_image2(
    device: vk::Device,
    info: *const vk::AcquireNextImageInfoKHR<'_>,
    index: *mut u32,
) -> vk::Result {
    // SAFETY: the caller's info, valid by Vulkan's rules.
    let asked = unsafe { &*info };
    if let Some(presenter) = ours(device)
        && let Some(chain) = presenter.chain(asked.swapchain)
    {
        return match acquire(&presenter, &chain, asked.timeout, asked.semaphore, asked.fence) {
            // SAFETY: the caller's place for the index.
            Ok(got) => unsafe {
                *index = got;
                vk::Result::SUCCESS
            },
            Err(error) => error,
        };
    }
    // SAFETY: found when this was answered; the caller's arguments, handed on.
    match unsafe { real::<vk::PFN_vkAcquireNextImage2KHR>(Real::AcquireNextImage2) } {
        Some(real) => unsafe { real(device, info, index) },
        None => vk::Result::ERROR_INITIALIZATION_FAILED,
    }
}

unsafe extern "system" fn queue_present(
    queue: vk::Queue,
    info: *const vk::PresentInfoKHR<'_>,
) -> vk::Result {
    // SAFETY: found when this was answered.
    let real = unsafe { real::<vk::PFN_vkQueuePresentKHR>(Real::QueuePresent) };
    let Some(presenter) = presenter() else {
        // SAFETY: the caller's arguments, handed on.
        return match real {
            Some(real) => unsafe { real(queue, info) },
            None => vk::Result::ERROR_INITIALIZATION_FAILED,
        };
    };
    // SAFETY: the caller's info, valid by Vulkan's rules; DXVK holds its queue for the length of this call, so work
    // handed in on it here is in order with its own.
    unsafe {
        let asked = &*info;
        let count = asked.swapchain_count as usize;
        let swapchains = std::slice::from_raw_parts(asked.p_swapchains, count);
        let indices = std::slice::from_raw_parts(asked.p_image_indices, count);
        let chains: Vec<_> =
            swapchains.iter().map(|&swapchain| presenter.chain(swapchain)).collect();
        if chains.iter().all(Option::is_none) {
            return match real {
                Some(real) => real(queue, info),
                None => vk::Result::ERROR_INITIALIZATION_FAILED,
            };
        }
        let made = presenter.made_count.fetch_add(1, Relaxed) + 1;
        let waits = match asked.wait_semaphore_count {
            0 => &[][..],
            count => std::slice::from_raw_parts(asked.p_wait_semaphores, count as usize),
        };
        let stages = vec![vk::PipelineStageFlags::ALL_COMMANDS; waits.len()];
        let signal = [presenter.made];
        let values = [made];
        let mut timeline =
            vk::TimelineSemaphoreSubmitInfo::default().signal_semaphore_values(&values);
        // The number of the renderer's picture for this frame goes to the present's place (its last use, `MARKS`
        // presents ago, is long done: waited for all the same)
        if let Some(earlier) = made.checked_sub(MARKS as u64).filter(|&earlier| earlier > 0) {
            let semaphores = [presenter.made];
            let values = [earlier];
            let wait = vk::SemaphoreWaitInfo::default().semaphores(&semaphores).values(&values);
            let _ = presenter.device.wait_semaphores(&wait, 1_000_000_000);
        }
        let mark = [presenter.marks[made as usize % MARKS]];
        let submit = vk::SubmitInfo::default()
            .wait_semaphores(waits)
            .wait_dst_stage_mask(&stages)
            .command_buffers(&mark)
            .signal_semaphores(&signal)
            .push_next(&mut timeline);
        let handed = presenter.device.queue_submit(queue, &[submit], vk::Fence::null());
        let mut result = vk::Result::SUCCESS;
        for (at, chain) in chains.into_iter().enumerate() {
            let one = match (&handed, chain) {
                (Err(error), _) => *error,
                (Ok(()), Some(chain)) => {
                    let stale = chain.stale.load(Relaxed);
                    presenter.push(Job::Frame(Frame {
                        chain,
                        index: indices[at],
                        made,
                        arrived: Instant::now(),
                    }));
                    if stale { vk::Result::SUBOPTIMAL_KHR } else { vk::Result::SUCCESS }
                }
                (Ok(()), None) => vk::Result::ERROR_SURFACE_LOST_KHR,
            };
            if !asked.p_results.is_null() {
                *asked.p_results.add(at) = one;
            }
            if one != vk::Result::SUCCESS && result == vk::Result::SUCCESS {
                result = one;
            }
        }
        // At most one frame waits while another is shown: more would only be seen later
        presenter.hold_back(1);
        result
    }
}

unsafe extern "system" fn device_wait_idle(device: vk::Device) -> vk::Result {
    // SAFETY: found when this was answered.
    let Some(real) = (unsafe { real::<vk::PFN_vkDeviceWaitIdle>(Real::DeviceWaitIdle) }) else {
        return vk::Result::ERROR_INITIALIZATION_FAILED;
    };
    // (the device's queues are all to be held by whoever waits for it: the presenter's too)
    match ours(device) {
        Some(presenter) => {
            let _queue = lock(&presenter.queue);
            // SAFETY: the caller's device; the presenter's queue is held.
            unsafe { real(device) }
        }
        // SAFETY: the caller's device.
        None => unsafe { real(device) },
    }
}

unsafe extern "system" fn destroy_device(
    device: vk::Device,
    allocator: *const vk::AllocationCallbacks<'_>,
) {
    let gone = {
        let mut known = lock(&PRESENTER);
        if known.as_ref().is_some_and(|presenter| presenter.device.handle() == device) {
            known.take()
        } else {
            None
        }
    };
    if let Some(presenter) = gone {
        presenter.end();
        say!("the presenter is done");
    }
    // SAFETY: found when this was answered; the caller's arguments, handed on.
    if let Some(real) = unsafe { real::<vk::PFN_vkDestroyDevice>(Real::DestroyDevice) } {
        unsafe { real(device, allocator) }
    }
}

/// A real swapchain the presenter shows a stand-in's frames on.
struct Screenful {
    chain: u64,
    surface: vk::SurfaceKHR,
    swapchain: vk::SwapchainKHR,
    images: Vec<vk::Image>,
    /// Signalled when an image's copy is done, for its present to wait on.
    ready: Vec<vk::Semaphore>,
    extent: vk::Extent2D,
    mode: vk::PresentModeKHR,
    vsync: bool,
    /// The driver said it no longer fits the window: made anew at the next frame.
    stale: bool,
    /// Its images can be copied from, for `SPECTER_FILM_SHOWN`.
    filmable: bool,
    sound: crate::sound::Overlay,
}

/// What the present thread uses for one frame at a time.
struct Slot {
    pool: vk::CommandPool,
    commands: vk::CommandBuffer,
    fence: vk::Fence,
    acquired: vk::Semaphore,
    used: bool,
}

/// A frame of the game's that frames are made after (Specter's own way) or before (DLSS's), until all are shown.
struct Held {
    frame: Frame,
    /// The number of the renderer's picture of it.
    number: u32,
    /// How many have been shown of those made, of how many.
    made: u32,
    count: u32,
    /// When the first of them, or the game's frame, was shown.
    shown_at: Instant,
    way: Way,
}

/// How the frames between are made.
enum Way {
    /// By the warp, after the game's frame was shown, carrying it on along its motion.
    Own,
    /// By DLSS or FSR, into these images, before the game's frame, which is shown last.
    Before(Vec<(vk::Image, vk::ImageView)>),
}

/// Which image a frame is shown from.
#[derive(Clone, Copy)]
enum Source {
    /// The game's own frame.
    Game,
    /// One made between the game's frame before and this one, and how far it is from that one to this (0 to 1).
    Made((vk::Image, vk::ImageView), f32),
}

/// The camera part of the way from one to another.
fn camera_between(from: &Camera, to: &Camera, part: f32) -> Camera {
    let mix = |a: [f32; 3], b: [f32; 3]| std::array::from_fn(|k| a[k] + (b[k] - a[k]) * part);
    let unit = |v: [f32; 3]| {
        let length = (v[0] * v[0] + v[1] * v[1] + v[2] * v[2]).sqrt().max(1e-12);
        v.map(|x| x / length)
    };
    Camera {
        position: mix(from.position, to.position),
        forward: unit(mix(from.forward, to.forward)),
        right: unit(mix(from.right, to.right)),
        up: unit(mix(from.up, to.up)),
        tangent: std::array::from_fn(|k| {
            from.tangent[k] + (to.tangent[k] - from.tangent[k]) * part
        }),
    }
}

/// The present thread.
struct Shower {
    presenter: Shared<Presenter>,
    screens: Vec<Screenful>,
    slots: Vec<Slot>,
    turn: usize,
    /// The last present id given, and the swapchain it was given on.
    presented: Option<(vk::SwapchainKHR, u64)>,
    warper: Option<Warper>,
    /// What `SPECTER_FILM_SHOWN` asks: the frames shown saved, for tests.
    film: Option<Film>,
    dlss: Maker,
    fsr: Maker,
    held: Option<Held>,
    /// When the game's last frame came, and how far apart they come.
    arrived: Option<Instant>,
    apart: pace::Smooth,
    interval: f64,
    /// Frames shown since `counted`, of them made between, and turned to the mouse, for the log.
    shown: u32,
    made: u32,
    turned: u32,
    counted: Instant,
    tell_every: Duration,
}

const SLOTS: usize = 3;
/// How many frames Specter's own way makes between two of the game's at most.
const OWN_MOST: u32 = 3;

/// Whether a maker of frames between is wanted: the one chosen, or with `Auto` DLSS where the card has NGX and FSR
/// where DLSS is not (no NGX, or it failed). Specter's own way needs neither.
fn wants(generating: bool, by: By, kind: Kind, ngx: bool, dlss_failed: bool) -> bool {
    generating
        && match (by, kind) {
            (By::Auto, Kind::Dlss) | (By::Dlss, Kind::Dlss) | (By::Fsr, Kind::Fsr) => true,
            (By::Auto, Kind::Fsr) => dlss_failed || !ngx,
            _ => false,
        }
}

/// Who makes the frames between, of how many each maker that is ready can make (0: not ready), and whether Specter's
/// own way can; and the most frames between that can be made.
fn maker(dlss: u32, fsr: u32, own: bool) -> (Option<(Kind, u32)>, u32) {
    let by = match (dlss, fsr) {
        (1.., _) => Some((Kind::Dlss, dlss)),
        (0, 1..) => Some((Kind::Fsr, fsr)),
        _ => None,
    };
    let most = match (by, own) {
        (Some((_, most)), _) => most,
        (None, true) => OWN_MOST,
        (None, false) => 0,
    };
    (by, most)
}

impl Shower {
    fn run(presenter: Shared<Presenter>) {
        let shower = Shower::new(presenter.clone());
        let mut shower = match shower {
            Ok(shower) => shower,
            Err(error) => {
                say!("the present thread could not start ({error}): DXVK presents, as before");
                presenter.broken.store(true, Relaxed);
                for chain in lock(&presenter.chains).values() {
                    chain.stale.store(true, Relaxed);
                }
                // (frames still handed in are given back, so DXVK never waits for them)
                loop {
                    match presenter.next_job() {
                        Job::Frame(frame) => frame.chain.give_back(frame.index),
                        Job::Forget(_, done) => {
                            let _ = done.send(());
                        }
                        Job::Stop => return,
                    }
                }
            }
        };
        loop {
            match presenter.next_job_until(shower.next_made_at()) {
                Some(Job::Frame(frame)) => shower.show(frame),
                Some(Job::Forget(handle, done)) => {
                    shower.forget(handle);
                    let _ = done.send(());
                }
                Some(Job::Stop) => break,
                None => shower.make_between(),
            }
        }
        shower.end();
    }

    fn new(presenter: Shared<Presenter>) -> Result<Self, vk::Result> {
        let device = &presenter.device;
        let mut slots = Vec::new();
        // SAFETY: made on the live device, freed in `end`.
        unsafe {
            for _ in 0..SLOTS {
                let pool = device.create_command_pool(
                    &vk::CommandPoolCreateInfo::default()
                        .queue_family_index(presenter.family)
                        .flags(vk::CommandPoolCreateFlags::RESET_COMMAND_BUFFER),
                    None,
                )?;
                let commands = device.allocate_command_buffers(
                    &vk::CommandBufferAllocateInfo::default()
                        .command_pool(pool)
                        .command_buffer_count(1),
                )?[0];
                let fence = device.create_fence(&vk::FenceCreateInfo::default(), None)?;
                let acquired =
                    device.create_semaphore(&vk::SemaphoreCreateInfo::default(), None)?;
                slots.push(Slot { pool, commands, fence, acquired, used: false });
            }
        }
        let tell_every = if std::env::var_os("SPECTER_TIMES").is_some() {
            Duration::from_secs(2)
        } else {
            Duration::from_secs(60)
        };
        // SAFETY: made on the live device, freed in `end`.
        let warper = unsafe { Warper::new(device, &presenter.memory, SLOTS) };
        let warper = warper.map_err(|error| say!("no late warp ({error})")).ok();
        Ok(Shower {
            presenter,
            screens: Vec::new(),
            slots,
            turn: 0,
            presented: None,
            warper,
            film: Film::from_env(SLOTS),
            dlss: Maker::new(Kind::Dlss),
            fsr: Maker::new(Kind::Fsr),
            held: None,
            arrived: None,
            apart: pace::Smooth::default(),
            interval: 0.0,
            shown: 0,
            made: 0,
            turned: 0,
            counted: Instant::now(),
            tell_every,
        })
    }

    /// Waits until the card is done with every slot's work.
    fn settle(&mut self) {
        let device = &self.presenter.device;
        for (at, slot) in self.slots.iter_mut().enumerate() {
            if slot.used {
                // SAFETY: the fence is the slot's, handed in with its work.
                unsafe {
                    let _ = device.wait_for_fences(&[slot.fence], true, 5_000_000_000);
                    let _ = device.reset_fences(&[slot.fence]);
                }
                slot.used = false;
                if let Some(film) = &mut self.film {
                    film.write_out(at);
                }
            }
        }
    }

    fn drop_screen(&mut self, at: usize) {
        self.settle();
        let mut screen = self.screens.remove(at);
        let presenter = &self.presenter;
        let mut shown = lock(&presenter.shown);
        if shown.swapchain == screen.swapchain {
            shown.swapchain = vk::SwapchainKHR::null();
            shown.mode = None;
        }
        if self.presented.is_some_and(|(swapchain, _)| swapchain == screen.swapchain) {
            self.presented = None;
        }
        // SAFETY: the card is done with all of it (settled above), and no other thread uses it: the game's thread
        // reaches the swapchain only through `shown`, held here.
        unsafe {
            presenter.wait_idle();
            screen.sound.free(&presenter.device);
            for semaphore in screen.ready {
                presenter.device.destroy_semaphore(semaphore, None);
            }
            presenter.swapchain.destroy_swapchain(screen.swapchain, None);
        }
    }

    fn forget(&mut self, handle: u64) {
        if self.held.as_ref().is_some_and(|held| held.frame.chain.handle == handle) {
            self.let_go();
        }
        while let Some(at) = self.screens.iter().position(|screen| screen.chain == handle) {
            self.drop_screen(at);
        }
    }

    /// The present mode for a choice of vertical sync, among those the window has.
    fn mode(&self, surface: vk::SurfaceKHR, vsync: bool) -> vk::PresentModeKHR {
        let presenter = &self.presenter;
        // SAFETY: the surface is live: a stand-in of it is.
        let modes = unsafe {
            presenter.surface.get_physical_device_surface_present_modes(presenter.physical, surface)
        };
        let modes = modes.unwrap_or_default();
        if vsync {
            return vk::PresentModeKHR::FIFO;
        }
        [
            vk::PresentModeKHR::IMMEDIATE,
            vk::PresentModeKHR::MAILBOX,
            vk::PresentModeKHR::FIFO_RELAXED,
        ]
        .into_iter()
        .find(|mode| modes.contains(mode))
        .unwrap_or(vk::PresentModeKHR::FIFO)
    }

    /// The real swapchain a stand-in's frames are shown on, made where there is none fit.
    fn screen(&mut self, chain: &Chain, vsync: bool) -> Option<usize> {
        if let Some(at) = self.screens.iter().position(|screen| screen.chain == chain.handle) {
            let screen = &self.screens[at];
            if !screen.stale && screen.vsync == vsync {
                return Some(at);
            }
        }
        let presenter = self.presenter.clone();
        // SAFETY: the surface is live while a stand-in of it is; all made here is freed in `drop_screen`.
        unsafe {
            let caps = presenter
                .surface
                .get_physical_device_surface_capabilities(presenter.physical, chain.surface)
                .ok()?;
            let extent = if caps.current_extent.width == u32::MAX {
                chain.extent
            } else {
                caps.current_extent
            };
            if extent.width == 0 || extent.height == 0 {
                return None;
            }
            let mode = self.mode(chain.surface, vsync);
            let fifo = mode == vk::PresentModeKHR::FIFO;
            // (with vertical sync and no way to wait for a frame to be shown, two images keep the queue short)
            let wanted = if fifo && presenter.present_wait.is_none() { 2 } else { 3 };
            let mut count = wanted.max(caps.min_image_count);
            if caps.max_image_count > 0 {
                count = count.min(caps.max_image_count);
            }
            let alpha = [
                vk::CompositeAlphaFlagsKHR::OPAQUE,
                vk::CompositeAlphaFlagsKHR::INHERIT,
                vk::CompositeAlphaFlagsKHR::PRE_MULTIPLIED,
                vk::CompositeAlphaFlagsKHR::POST_MULTIPLIED,
            ]
            .into_iter()
            .find(|alpha| caps.supported_composite_alpha.contains(*alpha))
            .unwrap_or(vk::CompositeAlphaFlagsKHR::OPAQUE);
            let mut usage = vk::ImageUsageFlags::TRANSFER_DST;
            if caps.supported_usage_flags.contains(vk::ImageUsageFlags::COLOR_ATTACHMENT) {
                usage |= vk::ImageUsageFlags::COLOR_ATTACHMENT;
            }
            let filmable = self.film.is_some()
                && caps.supported_usage_flags.contains(vk::ImageUsageFlags::TRANSFER_SRC);
            if filmable {
                usage |= vk::ImageUsageFlags::TRANSFER_SRC;
            }
            // The one on the same window goes: the new one takes its place
            let old = self.screens.iter().position(|screen| screen.surface == chain.surface);
            let old_swapchain =
                old.map_or(vk::SwapchainKHR::null(), |at| self.screens[at].swapchain);
            self.settle();
            let mut latency = vk::SwapchainLatencyCreateInfoNV::default().latency_mode_enable(true);
            let mut info = vk::SwapchainCreateInfoKHR::default()
                .surface(chain.surface)
                .min_image_count(count)
                .image_format(chain.format)
                .image_color_space(chain.color_space)
                .image_extent(extent)
                .image_array_layers(1)
                .image_usage(usage)
                .image_sharing_mode(vk::SharingMode::EXCLUSIVE)
                .pre_transform(caps.current_transform)
                .composite_alpha(alpha)
                .present_mode(mode)
                .clipped(true)
                .old_swapchain(old_swapchain);
            if presenter.low_latency.is_some() {
                info = info.push_next(&mut latency);
            }
            let made = presenter.swapchain.create_swapchain(&info, None);
            if let Some(at) = old {
                self.drop_screen(at);
            }
            let swapchain = match made {
                Ok(swapchain) => swapchain,
                Err(error) => {
                    say!("no swapchain for the window ({error})");
                    return None;
                }
            };
            let images = presenter.swapchain.get_swapchain_images(swapchain).unwrap_or_default();
            let ready = images
                .iter()
                .filter_map(|_| {
                    presenter
                        .device
                        .create_semaphore(&vk::SemaphoreCreateInfo::default(), None)
                        .ok()
                })
                .collect::<Vec<_>>();
            say!(
                "showing on a swapchain of {} images, {}x{}, {:?}",
                images.len(),
                extent.width,
                extent.height,
                mode
            );
            {
                let mut shown = lock(&presenter.shown);
                shown.swapchain = swapchain;
                shown.mode = None;
                shown.present_mode = mode;
            }
            self.screens.push(Screenful {
                chain: chain.handle,
                surface: chain.surface,
                swapchain,
                images,
                ready,
                extent,
                mode,
                vsync,
                stale: false,
                sound: crate::sound::Overlay::new(
                    presenter.graphics && usage.contains(vk::ImageUsageFlags::COLOR_ATTACHMENT),
                    presenter.sound_stamp,
                ),
                filmable,
            });
            Some(self.screens.len() - 1)
        }
    }

    /// The next slot, once the card is done with what it held.
    fn slot(&mut self) -> usize {
        let at = self.turn % SLOTS;
        self.turn += 1;
        let slot = &mut self.slots[at];
        if slot.used {
            let device = &self.presenter.device;
            // SAFETY: the fence is the slot's, handed in with its work.
            unsafe {
                let _ = device.wait_for_fences(&[slot.fence], true, 5_000_000_000);
                let _ = device.reset_fences(&[slot.fence]);
            }
            slot.used = false;
            if let Some(film) = &mut self.film {
                film.write_out(at);
            }
        }
        at
    }

    /// The frame frames were made after goes back to DXVK.
    fn let_go(&mut self) {
        if let Some(held) = self.held.take() {
            held.frame.chain.give_back(held.frame.index);
        }
    }

    /// When the next of the frames held is to be shown, if one is.
    fn next_made_at(&self) -> Option<Instant> {
        let held = self.held.as_ref()?;
        if self.interval <= 0.0 {
            return None;
        }
        let steps = f64::from(held.count + 1);
        let at = |step: u32| {
            held.shown_at + Duration::from_secs_f64(self.interval * f64::from(step) / steps)
        };
        match held.way {
            Way::Own => (held.made < held.count).then(|| at(held.made + 1)),
            // (those made first, then the game's own: the next is that many steps on)
            Way::Before(_) => Some(at(held.made)),
        }
    }

    fn show(&mut self, frame: Frame) {
        if let Some(last) = self.arrived.replace(frame.arrived) {
            let apart = frame.arrived.duration_since(last).as_secs_f64();
            self.interval = self.apart.add(apart, 8.0);
        }
        let presenter = self.presenter.clone();
        // The frame is done on the card before its number is read and the mouse is: as late as can be. The game hands
        // its next frame in while the card still works on it, so the frames held from the one before are shown as they
        // fall due meanwhile, or none would ever be where the card sets the pace.
        let semaphores = [presenter.made];
        let values = [frame.made];
        let wait = vk::SemaphoreWaitInfo::default().semaphores(&semaphores).values(&values);
        let until = Instant::now() + Duration::from_secs(1);
        let done = loop {
            let due = self.next_made_at().map(|due| due.min(until)).unwrap_or(until);
            let left = due.saturating_duration_since(Instant::now()).as_nanos() as u64;
            // SAFETY: the semaphore is the presenter's.
            match unsafe { presenter.device.wait_semaphores(&wait, left) } {
                Ok(()) => break true,
                Err(vk::Result::TIMEOUT) if due < until => self.make_between(),
                Err(_) => break false,
            }
        };
        // The game's frame before, where the frames made before it are not all shown yet: it is shown now, they go
        let mut earlier = self.held.take();
        if let Some(held) = earlier.take_if(|held| matches!(held.way, Way::Before(_))) {
            self.present(&held.frame, held.number, 0.0, None, Source::Game);
            held.frame.chain.give_back(held.frame.index);
        }
        let place = 4 + 4 * (frame.made as usize % MARKS) as u64;
        let number = if done { presenter.tags.read_u32(place) } else { 0 };
        // Who makes frames between: DLSS where it is wanted and there, else FSR (where DLSS is not, by itself), else
        // Specter's own way where its picture is there and the screen's format is one the kernel writes
        let choices = Choices::now();
        let generating = choices.generate != Generate::Fixed(0);
        let wants_dlss = wants(generating, choices.by, Kind::Dlss, presenter.ngx, false);
        if wants_dlss {
            self.dlss.want(presenter.ngx.then_some(presenter.vendor));
        }
        let dlss_failed = self.dlss.why_not().is_some();
        let wants_fsr = wants(generating, choices.by, Kind::Fsr, presenter.ngx, dlss_failed);
        if wants_fsr {
            self.fsr.want(Some(presenter.vendor));
        }
        let fits = Maker::fits(frame.chain.format);
        let can = |maker: &mut Maker, wanted| {
            if wanted && fits && number != 0 { maker.ready() } else { 0 }
        };
        let (dlss, fsr) = (can(&mut self.dlss, wants_dlss), can(&mut self.fsr, wants_fsr));
        let own = self.warper.is_some()
            && warp::screen_bytes(frame.chain.format).is_some()
            && number != 0;
        let (by, most) = maker(dlss, fsr, own);
        crate::can_make(most);
        self.tell_making(&choices, by.map(|(kind, _)| kind), own, fits);
        let count = crate::between();
        if let Some((kind, _)) = by
            && count > 0
            && self.interval > 0.0
            && let Some(made) = self.make_before(kind, &frame, number, count)
        {
            // (as many as it made: FSR makes one)
            let count = made.len() as u32;
            let part = 1.0 / (count + 1) as f32;
            if self.present(&frame, number, 0.0, Some(0), Source::Made(made[0], part)) {
                self.made += 1;
            }
            if let Some(earlier) = earlier {
                earlier.frame.chain.give_back(earlier.frame.index);
            }
            let way = Way::Before(made);
            self.held = Some(Held { frame, number, made: 1, count, shown_at: Instant::now(), way });
            return;
        }
        let shown = self.present(&frame, number, 0.0, None, Source::Game);
        if let Some(earlier) = earlier {
            earlier.frame.chain.give_back(earlier.frame.index);
        }
        if shown && by.is_none() && own && count > 0 {
            let way = Way::Own;
            self.held = Some(Held { frame, number, made: 0, count, shown_at: Instant::now(), way });
        } else {
            frame.chain.give_back(frame.index);
        }
    }

    /// Says who makes the frames between, where that changed.
    fn tell_making(&mut self, choices: &Choices, by: Option<Kind>, own: bool, fits: bool) {
        let why_not = |makers: &[&Maker]| {
            let whys: Vec<_> = makers.iter().filter_map(|maker| maker.why_not_text()).collect();
            match (whys.is_empty(), fits) {
                (false, _) => format!(" ({})", whys.join("; ")),
                (true, false) => " (no DLSS or FSR for the screen's format)".into(),
                // (still starting)
                (true, true) => String::new(),
            }
        };
        let what = match (choices.generate, by, own) {
            (Generate::Fixed(0), _, _) => "off".to_string(),
            (_, Some(kind), _) => kind.name().into(),
            (_, None, own) => {
                let why = match choices.by {
                    By::Auto => why_not(&[&self.dlss, &self.fsr]),
                    By::Dlss => why_not(&[&self.dlss]),
                    By::Fsr => why_not(&[&self.fsr]),
                    By::Specter => String::new(),
                };
                match own {
                    true => format!("Specter's own{why}"),
                    false => format!(
                        "none: no picture of Specter's, or a screen format it does not write{why}"
                    ),
                }
            }
        };
        let mut making = lock(&self.presenter.making);
        if *making != what {
            say!("frames between: {what}");
            *making = what;
        }
    }

    /// Records and hands in the making of `count` frames by DLSS or FSR between the game's frame before and this one.
    fn make_before(
        &mut self,
        kind: Kind,
        frame: &Frame,
        number: u32,
        count: u32,
    ) -> Option<Vec<(vk::Image, vk::ImageView)>> {
        let presenter = self.presenter.clone();
        let (taken, read) = presenter.reserve(number)?;
        let chain = &frame.chain;
        let source = &chain.images[frame.index as usize];
        let newest = Newest {
            frame: (source.image, source.view),
            format: chain.format,
            extent: chain.extent,
            picture: taken.images[0],
            motion: taken.images[1],
            depth: taken.images[2],
            shown: taken.shown,
            traced: taken.traced,
            camera: taken.camera,
            before: taken.before,
            number,
            interval: self.interval,
        };
        let slot_at = self.slot();
        let commands = self.slots[slot_at].commands;
        let fence = self.slots[slot_at].fence;
        let device = &presenter.device;
        let idle = || presenter.wait_idle();
        let mut made = Err(String::new());
        // SAFETY: the buffer is the slot's, free (its fence waited for); the images are live while held.
        let handed = unsafe {
            (|| {
                device.reset_command_buffer(commands, vk::CommandBufferResetFlags::empty())?;
                device.begin_command_buffer(
                    commands,
                    &vk::CommandBufferBeginInfo::default()
                        .flags(vk::CommandBufferUsageFlags::ONE_TIME_SUBMIT),
                )?;
                let maker = match kind {
                    Kind::Dlss => &mut self.dlss,
                    Kind::Fsr => &mut self.fsr,
                };
                made = maker.record(device, &presenter.memory, commands, &newest, count, &idle);
                device.end_command_buffer(commands)?;
                // (handed in even where nothing was recorded: the kept images are let go of once it is done)
                let waits = [presenter.made];
                let values = [frame.made];
                let stages = [vk::PipelineStageFlags::ALL_COMMANDS];
                let signals = [presenter.read];
                let signal_values = [read];
                let buffers = [commands];
                let mut timeline = vk::TimelineSemaphoreSubmitInfo::default()
                    .wait_semaphore_values(&values)
                    .signal_semaphore_values(&signal_values);
                let submit = vk::SubmitInfo::default()
                    .wait_semaphores(&waits)
                    .wait_dst_stage_mask(&stages)
                    .command_buffers(&buffers)
                    .signal_semaphores(&signals)
                    .push_next(&mut timeline);
                presenter.submit(&[submit], fence)
            })()
        };
        match handed {
            Ok(()) => self.slots[slot_at].used = true,
            Err(error) => {
                say!("frames between were not made ({error})");
                return None;
            }
        }
        made.ok()
    }

    /// Shows the next of the frames held: one made after the game's last one, or by DLSS or FSR before it, or that one.
    fn make_between(&mut self) {
        let Some(held) = self.held.as_mut() else { return };
        let steps = held.count + 1;
        match &held.way {
            Way::Own => {
                if held.made >= held.count {
                    return;
                }
                held.made += 1;
                let along = held.made as f32 / steps as f32;
                let (frame, number, made) = (held.frame.clone(), held.number, held.made);
                if self.present(&frame, number, along, Some(made - 1), Source::Game) {
                    self.made += 1;
                }
            }
            Way::Before(images) if held.made < held.count => {
                let image = images[held.made as usize];
                let part = (held.made + 1) as f32 / steps as f32;
                let (frame, number, made) = (held.frame.clone(), held.number, held.made);
                held.made += 1;
                if self.present(&frame, number, 0.0, Some(made), Source::Made(image, part)) {
                    self.made += 1;
                }
            }
            Way::Before(_) => {
                // (the game's own, last)
                if let Some(held) = self.held.take() {
                    self.present(&held.frame, held.number, 0.0, None, Source::Game);
                    held.frame.chain.give_back(held.frame.index);
                }
            }
        }
    }

    /// What the warp is to do with a frame: `None` where it is shown as it is.
    fn plan(
        &self,
        chain: &Chain,
        number: u32,
        along: f32,
        warp_on: bool,
        source: Source,
    ) -> Option<(Params, u32, Camera)> {
        self.warper.as_ref()?;
        let (swap, encode) = warp::screen_bytes(chain.format)?;
        let taken = self.presenter.peek(number)?;
        let mut flags = warp::SCENE;
        if swap {
            flags |= warp::SWAP;
        }
        if encode {
            flags |= warp::ENCODE;
        }
        if taken.before.is_some() {
            flags |= warp::MOTION;
        }
        // A frame made between shows the camera part of the way from the frame before
        let mut made = taken.camera;
        if let Source::Made(_, part) = source {
            flags |= warp::MADE;
            if let Some(before) = &taken.before {
                made = camera_between(before, &taken.camera, part);
            }
        }
        // Turned to where the mouse says the camera looks now, where how it follows the mouse is known
        let mut shown = taken.camera;
        if warp_on
            && !mouse::pointer_shown()
            && let (Some(fit), Some(anchor), Some(up)) = (taken.fit, taken.anchor, taken.up)
            && let Some(now) = mouse::total()
        {
            let by = follow::turn(&fit, &anchor, now);
            if by[0].abs() + by[1].abs() > 1e-5
                && let Some(turned) = follow::turned(&taken.camera, up, by)
            {
                shown = turned;
                flags |= warp::MOUSE;
            }
        }
        if along == 0.0 && flags & warp::MOUSE == 0 {
            return None;
        }
        let size = |[width, height]: [u32; 2]| [width as f32, height as f32];
        let [shown_w, shown_h] = size(taken.shown);
        let [traced_w, traced_h] = size(taken.traced);
        let params = Params {
            made: Look::of(&made),
            before: Look::of(&taken.before.unwrap_or(taken.camera)),
            shown: Look::of(&shown),
            sizes: [0.0, 0.0, chain.extent.width as f32, chain.extent.height as f32],
            sizes2: [shown_w, shown_h, traced_w, traced_h],
            along,
            flags,
            pad: [0; 2],
        };
        Some((params, number, shown))
    }

    /// Shows one frame: the game's (`made` `None`) or one made between with that index: by Specter's own way after it,
    /// `along` the way to the next, or from `source`. Gives whether it was handed in.
    fn present(
        &mut self,
        frame: &Frame,
        number: u32,
        along: f32,
        made: Option<u32>,
        source: Source,
    ) -> bool {
        let choices = Choices::now();
        let chain = frame.chain.clone();
        let Some(at) = self.screen(&chain, choices.vsync) else {
            return false;
        };
        let presenter = self.presenter.clone();
        let slot_at = self.slot();
        let (swapchain, extent) = (self.screens[at].swapchain, self.screens[at].extent);
        let acquired = self.slots[slot_at].acquired;
        static PROFILE: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
        let profile = *PROFILE.get_or_init(|| std::env::var_os("SPECTER_TIMELINE").is_some());
        let acquire_start = profile.then(Instant::now);
        // SAFETY: the swapchain is the presenter's, used on this thread only (Reflex reaches it through `shown`).
        let got = unsafe {
            presenter.swapchain.acquire_next_image(
                swapchain,
                250_000_000,
                acquired,
                vk::Fence::null(),
            )
        };
        let index = match got {
            Ok((index, suboptimal)) => {
                if suboptimal {
                    self.screens[at].stale = true;
                }
                index
            }
            Err(vk::Result::ERROR_OUT_OF_DATE_KHR) | Err(vk::Result::ERROR_SURFACE_LOST_KHR) => {
                self.screens[at].stale = true;
                chain.stale.store(true, Relaxed);
                return false;
            }
            Err(error) => {
                if error != vk::Result::TIMEOUT && error != vk::Result::NOT_READY {
                    say!("no image to show on ({error})");
                }
                return false;
            }
        };
        let acquired_at = profile.then(Instant::now);
        let planned = self.plan(&chain, number, along, choices.warp, source);
        // (what the warp reads of the renderer's picture is kept from it until the card is done)
        let reserved = planned.and_then(|(params, number, shown)| {
            presenter.reserve(number).map(|(taken, read)| (params, taken, read, shown))
        });
        // A field read needs the same depth lifetime as a warp. Share its
        // reservation when possible, and signal the read even on a silent frame.
        let mut sound_view = None;
        let mut sound_read = None;
        if specter_audio::sight::enabled() {
            let from_depth =
                |t: &Taken, camera: Camera| (camera, t.camera, t.zoom, t.traced, t.images[2].1);
            if let Some((_, taken, _, shown)) = &reserved {
                sound_view = Some(from_depth(taken, *shown));
            } else if let Some((taken, read)) = presenter.reserve(number) {
                let displayed = match (source, taken.before) {
                    (Source::Made(_, part), Some(prev)) => {
                        camera_between(&prev, &taken.camera, part)
                    }
                    _ => taken.camera,
                };
                sound_view = Some(from_depth(&taken, displayed));
                sound_read = Some(read);
            }
        }
        let screen = &mut self.screens[at];
        let (target, ready) = (screen.images[index as usize], screen.ready[index as usize]);
        let game = &chain.images[frame.index as usize];
        let (from, real) = match source {
            Source::Game => ((game.image, game.view), (game.image, game.view)),
            Source::Made(image, _) => (image, (game.image, game.view)),
        };
        let slot = &mut self.slots[slot_at];
        let device = &presenter.device;
        let mut read_value = sound_read;
        let mut warper = self.warper.take();
        let mut film = self.film.take();
        let filmable = screen.filmable;
        let film_kind = match (made, source) {
            (None, _) => "game".to_string(),
            (Some(made), Source::Made(_, part)) => format!("made{made}at{part:.2}"),
            (Some(made), Source::Game) => format!("own{made}at{along:.2}"),
        };
        let mut turned = false;
        // SAFETY: the buffer is the slot's, free (its fence waited for); the images are live.
        let handed = unsafe {
            (|| {
                device.reset_command_buffer(slot.commands, vk::CommandBufferResetFlags::empty())?;
                device.begin_command_buffer(
                    slot.commands,
                    &vk::CommandBufferBeginInfo::default()
                        .flags(vk::CommandBufferUsageFlags::ONE_TIME_SUBMIT),
                )?;
                match (reserved, warper.as_mut()) {
                    (Some((mut params, taken, read, _)), Some(warper)) => {
                        params.sizes[0] = extent.width as f32;
                        params.sizes[1] = extent.height as f32;
                        let inputs = Inputs {
                            frame: from,
                            real,
                            scene: taken.picture,
                            motion: taken.motion,
                            depth: taken.images[2].1,
                            target: (target, extent),
                            params,
                        };
                        warper.record(device, &presenter.memory, slot.commands, slot_at, inputs)?;
                        turned = params.flags & warp::MOUSE != 0;
                        read_value = Some(read);
                    }
                    _ => copy(
                        device,
                        slot.commands,
                        (from.0, chain.extent),
                        (target, extent),
                        presenter.graphics,
                    ),
                }
                if let Some((camera, recorded, zoom, traced, depth)) = sound_view {
                    screen.sound.record(
                        device,
                        &presenter.memory,
                        slot.commands,
                        slot_at,
                        SLOTS,
                        &screen.images,
                        index as usize,
                        chain.format,
                        extent,
                        camera,
                        recorded,
                        zoom,
                        traced,
                        depth,
                    );
                }
                if let Some(film) = film.as_mut()
                    && filmable
                    && film.wanted()
                {
                    let image = (target, extent, chain.format);
                    film.record(
                        device,
                        &presenter.memory,
                        slot.commands,
                        slot_at,
                        image,
                        film_kind,
                    )?;
                }
                device.end_command_buffer(slot.commands)?;
                let waits = [presenter.made, slot.acquired];
                let values = [frame.made, 0];
                let stages = [vk::PipelineStageFlags::ALL_COMMANDS; 2];
                let signals = [ready, presenter.read];
                let signal_values = [0, read_value.unwrap_or(0)];
                let signal_count = if read_value.is_some() { 2 } else { 1 };
                let commands = [slot.commands];
                let mut timeline = vk::TimelineSemaphoreSubmitInfo::default()
                    .wait_semaphore_values(&values)
                    .signal_semaphore_values(&signal_values[..signal_count]);
                let submit = vk::SubmitInfo::default()
                    .wait_semaphores(&waits)
                    .wait_dst_stage_mask(&stages)
                    .command_buffers(&commands)
                    .signal_semaphores(&signals[..signal_count])
                    .push_next(&mut timeline);
                presenter.submit(&[submit], slot.fence)
            })()
        };
        self.warper = warper;
        self.film = film;
        if let Err(error) = handed {
            say!("a frame was not shown ({error})");
            // (the slot's semaphore was waited for, or the next acquire would find it signalled: start it anew)
            return false;
        }
        self.slots[slot_at].used = true;
        self.turned += u32::from(turned);
        let number = frame.made;
        let real = made.is_none();
        let id = match (made, source) {
            (None, _) => present_id(number - 1, None),
            // (DLSS's come before the game's frame they were made before)
            (Some(made), Source::Made(..)) => present_id(number - 1, Some(made)),
            // (Specter's after the game's frame `number - 1`: its ids come before the next one's)
            (Some(made), Source::Game) => present_id(number, Some(made)),
        };
        if real {
            if let Some(anti_lag) = &presenter.anti_lag {
                anti_lag.mark(choices.low_latency, Stage::Present, number - 1);
            }
            marker(number - 1, vk::LatencyMarkerNV::PRESENT_START);
        }
        let ids = [id];
        let mut with_id = vk::PresentIdKHR::default().present_ids(&ids);
        let waits = [ready];
        let swapchains = [swapchain];
        let indices = [index];
        let mut info = vk::PresentInfoKHR::default()
            .wait_semaphores(&waits)
            .swapchains(&swapchains)
            .image_indices(&indices);
        if presenter.present_id {
            info = info.push_next(&mut with_id);
        }
        let present_start = profile.then(Instant::now);
        let result = {
            let queue = lock(&presenter.queue);
            // SAFETY: the queue is the presenter's, held here; the image was acquired above.
            unsafe { presenter.swapchain.queue_present(*queue, &info) }
        };
        if let (Some(a), Some(b), Some(c)) = (acquire_start, acquired_at, present_start) {
            let acquire = (b - a).as_secs_f64() * 1000.0;
            let record = (c - b).as_secs_f64() * 1000.0;
            let present = c.elapsed().as_secs_f64() * 1000.0;
            say!("present CPU {number} acquire {acquire:.4} submit {record:.4} present {present:.4} ms");
        }
        if result.is_ok() && specter_audio::sight::enabled() {
            // SAFETY: feedback waits only on submitted IDs and joins before screen destruction.
            unsafe {
                self.screens[at].sound.timing.submitted(
                    presenter.present_wait.as_ref(), swapchain, id,
                );
            }
        }
        if real {
            marker(number - 1, vk::LatencyMarkerNV::PRESENT_END);
        }
        match result {
            Ok(false) => {}
            Ok(true) => self.screens[at].stale = true,
            Err(vk::Result::ERROR_OUT_OF_DATE_KHR) => {
                self.screens[at].stale = true;
                chain.stale.store(true, Relaxed);
            }
            Err(error) => say!("a frame was not shown ({error})"),
        }
        // With vertical sync, the frame before has to be on screen before another is taken: no more than one waits
        if let (Some(wait), Some((before_on, before))) = (&presenter.present_wait, self.presented)
            && self.screens[at].mode == vk::PresentModeKHR::FIFO
            && before_on == swapchain
        {
            // SAFETY: the swapchain is live, and the id was presented on it.
            let _ = unsafe { wait.wait_for_present(swapchain, before, 100_000_000) };
        }
        if presenter.present_id {
            self.presented = Some((swapchain, id));
        }
        self.count();
        true
    }

    fn count(&mut self) {
        self.shown += 1;
        let now = Instant::now();
        let passed = now.duration_since(self.counted);
        if passed >= self.tell_every {
            let seconds = passed.as_secs_f64();
            let rate = f64::from(self.shown) / seconds;
            let made = f64::from(self.made) / seconds;
            let mode = lock(&self.presenter.shown).present_mode;
            say!(
                "shown {rate:.1} frames a second ({:?}), {made:.1} of them made between; the game's own {:.1} \
                 uncapped, {} made between each two; {} turned to the mouse",
                mode,
                crate::game_rate(),
                crate::between(),
                self.turned
            );
            self.shown = 0;
            self.made = 0;
            self.turned = 0;
            self.counted = now;
        }
    }

    fn end(&mut self) {
        self.let_go();
        while !self.screens.is_empty() {
            self.drop_screen(0);
        }
        self.settle();
        let device = &self.presenter.device;
        // SAFETY: settled: the card is done with all of the slots'.
        unsafe {
            if let Some(mut warper) = self.warper.take() {
                warper.free(device);
            }
            if let Some(mut film) = self.film.take() {
                film.free(device);
            }
            self.dlss.free(device);
            self.fsr.free(device);
            for slot in self.slots.drain(..) {
                device.destroy_semaphore(slot.acquired, None);
                device.destroy_fence(slot.fence, None);
                device.destroy_command_pool(slot.pool, None);
            }
        }
    }
}

/// Copies a stand-in image over an image of the real swapchain, scaling where they differ (on a queue that can).
///
/// # Safety
/// The buffer is recording; the stand-in image is as DXVK presented it, the target just acquired.
unsafe fn copy(
    device: &ash::Device,
    commands: vk::CommandBuffer,
    (source, from): (vk::Image, vk::Extent2D),
    (target, to): (vk::Image, vk::Extent2D),
    can_blit: bool,
) {
    let barrier = |image, old, new, src, dst| {
        vk::ImageMemoryBarrier::default()
            .old_layout(old)
            .new_layout(new)
            .src_access_mask(src)
            .dst_access_mask(dst)
            .src_queue_family_index(vk::QUEUE_FAMILY_IGNORED)
            .dst_queue_family_index(vk::QUEUE_FAMILY_IGNORED)
            .image(image)
            .subresource_range(COLOR)
    };
    let read = vk::AccessFlags::TRANSFER_READ;
    let write = vk::AccessFlags::TRANSFER_WRITE;
    let none = vk::AccessFlags::empty();
    let present = vk::ImageLayout::PRESENT_SRC_KHR;
    let (src, dst) = (vk::ImageLayout::TRANSFER_SRC_OPTIMAL, vk::ImageLayout::TRANSFER_DST_OPTIMAL);
    let transfer = vk::PipelineStageFlags::TRANSFER;
    // SAFETY: by the caller's word.
    unsafe {
        let before = [
            barrier(source, present, src, none, read),
            barrier(target, vk::ImageLayout::UNDEFINED, dst, none, write),
        ];
        device.cmd_pipeline_barrier(
            commands,
            transfer,
            transfer,
            vk::DependencyFlags::empty(),
            &[],
            &[],
            &before,
        );
        if from == to {
            let region = vk::ImageCopy::default()
                .src_subresource(LAYERS)
                .dst_subresource(LAYERS)
                .extent(vk::Extent3D { width: to.width, height: to.height, depth: 1 });
            device.cmd_copy_image(commands, source, src, target, dst, &[region]);
        } else if can_blit {
            let corners = |extent: vk::Extent2D| {
                [
                    vk::Offset3D::default(),
                    vk::Offset3D { x: extent.width as i32, y: extent.height as i32, z: 1 },
                ]
            };
            let blit = vk::ImageBlit::default()
                .src_subresource(LAYERS)
                .src_offsets(corners(from))
                .dst_subresource(LAYERS)
                .dst_offsets(corners(to));
            device.cmd_blit_image(commands, source, src, target, dst, &[blit], vk::Filter::LINEAR);
        } else {
            let black = vk::ClearColorValue { float32: [0.0, 0.0, 0.0, 1.0] };
            device.cmd_clear_color_image(commands, target, dst, &black, &[COLOR]);
        }
        let after =
            [barrier(source, src, present, read, none), barrier(target, dst, present, write, none)];
        device.cmd_pipeline_barrier(
            commands,
            transfer,
            vk::PipelineStageFlags::BOTTOM_OF_PIPE,
            vk::DependencyFlags::empty(),
            &[],
            &[],
            &after,
        );
    }
}

/// The present id of a game's frame (`slot` `None`) or of one made before it: the made ones come first, so ids rise.
pub(crate) fn present_id(frame: u64, slot: Option<u32>) -> u64 {
    frame * 8 + slot.map_or(7, u64::from).min(7) + 1
}

/// Images for the renderer to keep a frame's picture in, where the presenter runs ([`crate::keep`]).
pub(crate) fn keep(
    shown: [u32; 2],
    traced: [u32; 2],
    camera: Camera,
    input: Option<[f64; 2]>,
    held: bool,
) -> Option<Keep> {
    let presenter = presenter().filter(|presenter| !presenter.broken.load(Relaxed))?;
    match presenter.keep(shown, traced, camera, input, held) {
        Ok(keep) => keep,
        Err(error) => {
            say!("no picture kept for the warp ({error})");
            None
        }
    }
}

/// Whether the presenter shows the game's frames now.
pub fn presenting() -> bool {
    presenter().is_some_and(|presenter| {
        !presenter.broken.load(Relaxed) && !lock(&presenter.chains).is_empty()
    })
}

/// Tells Reflex where the game's frame is, where Reflex is there.
pub fn marker(frame: u64, marker: vk::LatencyMarkerNV) {
    let Some(presenter) = presenter() else { return };
    let Some(low_latency) = &presenter.low_latency else { return };
    let shown = lock(&presenter.shown);
    if shown.swapchain == vk::SwapchainKHR::null() {
        return;
    }
    let info =
        vk::SetLatencyMarkerInfoNV::default().present_id(present_id(frame, None)).marker(marker);
    // SAFETY: the swapchain is live while `shown` is held, and made with low latency on.
    unsafe { low_latency.set_latency_marker(shown.swapchain, &info) };
}

/// Lets NVIDIA's Reflex start the game's next frame, as late as it can and no sooner than `interval` after the last;
/// with `on` false, turns it off. Gives whether it waited.
pub fn reflex(on: bool, interval: Option<Duration>, frame: u64) -> bool {
    let Some(presenter) = presenter() else { return false };
    let Some(low_latency) = &presenter.low_latency else { return false };
    let value;
    {
        let mut shown = lock(&presenter.shown);
        if shown.swapchain == vk::SwapchainKHR::null() {
            return false;
        }
        let micros =
            interval.map_or(0, |interval| interval.as_micros().min(u128::from(u32::MAX)) as u32);
        let mode = (on, micros);
        if shown.mode != Some(mode) {
            let info = vk::LatencySleepModeInfoNV::default()
                .low_latency_mode(on)
                .low_latency_boost(false)
                .minimum_interval_us(micros);
            // SAFETY: the swapchain is live while `shown` is held, and made with low latency on.
            let set = unsafe { low_latency.set_latency_sleep_mode(shown.swapchain, Some(&info)) };
            if let Err(error) = set {
                say!("Reflex refused its mode ({error})");
                return false;
            }
            shown.mode = Some(mode);
        }
        if !on {
            return false;
        }
        value = presenter.sleep_count.fetch_add(1, Relaxed) + 1;
        let info = vk::LatencySleepInfoNV::default().signal_semaphore(presenter.sleep).value(value);
        // SAFETY: as above; the semaphore is the presenter's.
        if unsafe { low_latency.latency_sleep(shown.swapchain, &info) }.is_err() {
            return false;
        }
    }
    let _ = frame;
    let semaphores = [presenter.sleep];
    let values = [value];
    let wait = vk::SemaphoreWaitInfo::default().semaphores(&semaphores).values(&values);
    // SAFETY: the semaphore is the presenter's and live while it is.
    unsafe { presenter.device.wait_semaphores(&wait, 200_000_000) }.is_ok()
}

/// Tells AMD's Anti-Lag 2 the game's next frame starts, where it is there; it may wait.
pub fn anti_lag(on: bool, frame: u64) {
    if let Some(presenter) = presenter()
        && let Some(anti_lag) = &presenter.anti_lag
    {
        anti_lag.mark(on, Stage::Input, frame);
    }
}

/// What the presenter tells of itself.
pub fn status() -> String {
    let Some(presenter) = presenter() else {
        return "DXVK presents".into();
    };
    if presenter.broken.load(Relaxed) {
        return "DXVK presents (Specter's presenter could not)".into();
    }
    let mode = lock(&presenter.shown).present_mode;
    let latency = match (&presenter.low_latency, &presenter.anti_lag) {
        (Some(_), _) => "NVIDIA Reflex",
        (None, Some(_)) => "AMD Anti-Lag 2",
        (None, None) => "Specter's timer",
    };
    let making = lock(&presenter.making).clone();
    match making.is_empty() {
        true => format!("Specter presents ({mode:?}), paced by {latency}"),
        false => {
            format!("Specter presents ({mode:?}), paced by {latency}; frames between: {making}")
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn who_is_wanted_to_make_frames_between() {
        use Kind::{Dlss, Fsr};
        // (by, kind, ngx, DLSS failed): wanted
        let cases = [
            (By::Auto, Dlss, true, false, true),
            (By::Auto, Fsr, true, false, false),
            (By::Auto, Fsr, true, true, true),
            (By::Auto, Dlss, false, false, true),
            (By::Auto, Fsr, false, false, true),
            (By::Dlss, Dlss, true, false, true),
            (By::Dlss, Fsr, true, true, false),
            (By::Dlss, Fsr, false, false, false),
            (By::Fsr, Dlss, true, false, false),
            (By::Fsr, Fsr, true, false, true),
            (By::Specter, Dlss, true, false, false),
            (By::Specter, Fsr, false, false, false),
        ];
        for (by, kind, ngx, failed, wanted) in cases {
            assert_eq!(
                wants(true, by, kind, ngx, failed),
                wanted,
                "{by:?} {kind:?} ngx {ngx} failed {failed}"
            );
            assert!(!wants(false, by, kind, ngx, failed), "none while frames between are off");
        }
    }

    #[test]
    fn the_ready_maker_makes_them() {
        let kind = |made: (Option<(Kind, u32)>, u32)| (made.0.map(|(kind, _)| kind), made.1);
        assert_eq!(kind(maker(3, 1, true)), (Some(Kind::Dlss), 3));
        assert_eq!(kind(maker(1, 1, false)), (Some(Kind::Dlss), 1));
        assert_eq!(kind(maker(0, 1, true)), (Some(Kind::Fsr), 1));
        assert_eq!(kind(maker(0, 0, true)), (None, OWN_MOST));
        assert_eq!(kind(maker(0, 0, false)), (None, 0));
    }

    #[test]
    fn present_ids_rise() {
        let ids: Vec<u64> = (0..3u64)
            .flat_map(|frame| {
                [present_id(frame, Some(0)), present_id(frame, Some(2)), present_id(frame, None)]
            })
            .collect();
        assert!(ids.windows(2).all(|pair| pair[0] < pair[1]), "{ids:?}");
        assert!(ids[0] > 0);
    }
}
