//! Specter's presenter. DXVK draws the game's frames as before, but into a stand-in swapchain whose images are
//! Specter's; Specter's own thread shows them on the real one. That one seam is where the frame cap, vertical sync,
//! the late warp and frame generation all live, so they work together, on any card that has Vulkan, and under Wine.
//!
//! The game's thread is paced where its frames start ([`frame_done`], called once the game's Present returns): by
//! NVIDIA's Reflex where the driver has it, by AMD's Anti-Lag 2 where that is there, else by Specter's own timer.
//! `SPECTER_PRESENT=off` leaves presenting to DXVK, as before; the cap still holds then.

mod chain;
mod film;
pub mod follow;
mod generate;
mod latency;
mod mouse;
pub mod pace;
pub mod screen;
mod sound;
mod timer;
mod warp;

use ash::vk;
use specter_core::say;
use std::ffi::{CStr, c_char};
use std::sync::atomic::{AtomicIsize, AtomicU32, AtomicU64, Ordering::Relaxed};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};

pub use chain::{device_proc, instance_proc};
pub use latency::{ANTI_LAG, ANTI_LAG_FEATURES, AntiLagFeatures};

/// What the device was made with, for the presenter.
pub struct Made {
    pub instance: ash::Instance,
    pub physical: vk::PhysicalDevice,
    pub device: ash::Device,
    /// The Vulkan loader's own `vkGetInstanceProcAddr`.
    pub loader: vk::PFN_vkGetInstanceProcAddr,
    /// The family of the game's queue, which draws and presents.
    pub game_family: u32,
    /// The queue made for the presenter alone: its family and its place in it.
    pub queue: Option<(u32, u32)>,
    pub have: Have,
    /// The device has what NVIDIA's NGX needs (for DLSS Frame Generation).
    pub ngx: bool,
}

/// What the device was made able to do for presenting.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Have {
    pub present_id: bool,
    pub present_wait: bool,
    /// NVIDIA's Reflex.
    pub low_latency: bool,
    /// AMD's Anti-Lag 2.
    pub anti_lag: bool,
}

/// Extensions kept from the game (from DXVK): the presenter uses them itself, on the real swapchain, and DXVK's
/// stand-in has nothing they could do.
pub const HIDDEN: &[&CStr] = &[
    c"VK_KHR_present_id",
    c"VK_KHR_present_id2",
    c"VK_KHR_present_wait",
    c"VK_KHR_present_wait2",
    c"VK_KHR_swapchain_maintenance1",
    c"VK_EXT_swapchain_maintenance1",
    c"VK_EXT_present_timing",
    c"VK_GOOGLE_display_timing",
    c"VK_NV_low_latency2",
    c"VK_AMD_anti_lag",
    c"VK_EXT_full_screen_exclusive",
    c"VK_EXT_hdr_metadata",
    c"VK_KHR_incremental_present",
    c"VK_NV_present_barrier",
];

/// Whether Specter presents: read once, at the start, since it decides how the device is made.
pub fn wanted() -> bool {
    static WANTED: OnceLock<bool> = OnceLock::new();
    *WANTED.get_or_init(|| {
        let off = specter_settings::var("SPECTER_PRESENT").is_some_and(|value| value == "off");
        if off {
            say!("SPECTER_PRESENT=off: DXVK presents, as before");
        }
        !off
    })
}

/// Whether an extension is kept from the game.
pub fn hidden(name: &CStr) -> bool {
    wanted() && HIDDEN.contains(&name)
}

/// The device the game draws with was made; the presenter starts on it.
pub fn device_made(made: Made) {
    if !wanted() {
        return;
    }
    chain::start(made);
}

/// The window the game shows its frames in, where the game's side knows it first.
pub fn window(window: isize) {
    WINDOW.store(window, Relaxed);
}

static WINDOW: AtomicIsize = AtomicIsize::new(0);

fn surface_window(_surface: vk::SurfaceKHR, window: isize) {
    WINDOW.store(window, Relaxed);
}

/// Who makes the frames between the game's own.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum By {
    Auto,
    Dlss,
    Fsr,
    Specter,
}

/// How many frames are made between the game's own.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Generate {
    /// As many as fill up to the cap.
    Auto,
    /// This many between each two of the game's (0: none).
    Fixed(u32),
}

/// What the player chose of the frames shown.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Choices {
    pub vsync: bool,
    pub cap: bool,
    /// Frames a second; `None`: the screen's rate.
    pub rate: Option<f64>,
    pub low_latency: bool,
    pub warp: bool,
    pub generate: Generate,
    pub by: By,
}

impl Choices {
    fn read() -> Self {
        Self::from(specter_settings::var)
    }

    /// As the knobs say, each read by `var`.
    fn from(var: impl Fn(&str) -> Option<String>) -> Self {
        let on = |name: &str| var(name).is_none_or(|value| value != "off");
        let rate = var("SPECTER_CAP_RATE")
            .and_then(|value| value.trim().parse::<f64>().ok())
            .filter(|rate| rate.is_finite() && *rate >= 1.0);
        let generate = match var("SPECTER_FRAMEGEN").as_deref().map(str::trim) {
            Some("off") => Generate::Fixed(0),
            Some(count) => match count.trim_end_matches('x').parse::<u32>() {
                Ok(times @ 2..=4) => Generate::Fixed(times - 1),
                _ => Generate::Auto,
            },
            None => Generate::Auto,
        };
        let by = match var("SPECTER_FRAMEGEN_BY").as_deref().map(str::trim) {
            Some("dlss") => By::Dlss,
            Some("fsr") => By::Fsr,
            Some("specter") => By::Specter,
            _ => By::Auto,
        };
        Choices {
            vsync: on("SPECTER_VSYNC"),
            cap: on("SPECTER_FRAMECAP"),
            rate,
            low_latency: on("SPECTER_LOW_LATENCY"),
            warp: var("SPECTER_WARP").is_some_and(|value| value != "off"),
            generate,
            by,
        }
    }

    /// As chosen now; read again only when a knob may have changed.
    pub fn now() -> Self {
        static KNOWN: Mutex<Option<(u64, Choices)>> = Mutex::new(None);
        let generation = specter_settings::generation();
        let mut known = KNOWN.lock().unwrap_or_else(|broken| broken.into_inner());
        match *known {
            Some((seen, choices)) if seen == generation => choices,
            _ => {
                let choices = Choices::read();
                if known.is_some_and(|(_, before)| before != choices) || known.is_none() {
                    say!("frames: {choices:?}");
                }
                *known = Some((generation, choices));
                choices
            }
        }
    }
}

/// The screen's rate as last read, and when.
struct Screen {
    rate: f64,
    read: Option<Instant>,
}

/// How often the screen's rate is read again: the window may move to another screen, or the mode change.
const REREAD: Duration = Duration::from_secs(2);

/// The refresh rate of the screen the game is on.
pub fn refresh() -> f64 {
    static SCREEN: Mutex<Screen> = Mutex::new(Screen { rate: screen::GUESS, read: None });
    let mut known = SCREEN.lock().unwrap_or_else(|broken| broken.into_inner());
    let now = Instant::now();
    if known.read.is_none_or(|read| now.duration_since(read) >= REREAD) {
        let (rate, source) = screen::refresh(WINDOW.load(Relaxed));
        if known.read.is_none() || (rate - known.rate).abs() > 0.001 {
            say!("the screen shows {rate:.3} frames a second ({source:?})");
        }
        *known = Screen { rate, read: Some(now) };
    }
    known.rate
}

/// Images for Specter's renderer to leave a frame's picture, motion and depth in, for the late warp and the frames made
/// between: all in the general layout. Its last command writes `tag`, four bytes, at the start of `tags`.
#[derive(Clone, Copy, Debug)]
pub struct Keep {
    pub picture: vk::Image,
    pub motion: vk::Image,
    pub depth: vk::Image,
    pub tags: vk::Buffer,
    pub tag: u32,
}

/// Images to keep this frame's picture (`shown` large, R8G8B8A8_UNORM), motion and depth (`traced` large,
/// R16G16_SFLOAT and R32_SFLOAT) in,
/// for a frame seen by `camera` from input read as `input` says ([`frame_input`]); `None` where the presenter does
/// not run or has none free in time. Called on the thread that records the frame's commands.
pub fn keep(
    shown: [u32; 2],
    traced: [u32; 2],
    camera: &specter_core::scene::Camera,
    input: Option<[f64; 2]>,
) -> Option<Keep> {
    keep_with_zoom(shown, traced, camera, input, false)
}

/// Retain the optical zoom with the image so world overlays use its projection.
pub fn keep_with_zoom(
    shown: [u32; 2],
    traced: [u32; 2],
    camera: &specter_core::scene::Camera,
    input: Option<[f64; 2]>,
    zoom: bool,
) -> Option<Keep> {
    chain::keep(shown, traced, *camera, input, zoom)
}

/// The mouse as it was when the game's frame now being made began: hand it to [`keep`] with the frame's camera.
pub fn frame_input() -> Option<[f64; 2]> {
    *INPUT.lock().unwrap_or_else(|broken| broken.into_inner())
}

static INPUT: Mutex<Option<[f64; 2]>> = Mutex::new(None);

/// How many the presenter can make between two of the game's frames now (0: none).
pub(crate) fn can_make(most: u32) {
    MOST.store(most, Relaxed);
}

/// The game's frames, counted at its Present.
static FRAME: AtomicU64 = AtomicU64::new(0);
/// How many frames are made between two of the game's now, as the presenter makes them.
static BETWEEN: AtomicU32 = AtomicU32::new(0);
/// The most the generator in use can make between two (0: none runs).
static MOST: AtomicU32 = AtomicU32::new(0);
/// The game's own frames a second, uncapped, as `f64` bits.
static RATE: AtomicU64 = AtomicU64::new(0);
/// How the game's frames were last paced, as said in the log (0: not yet said).
static PACING_SAID: AtomicU32 = AtomicU32::new(0);

/// How many frames are made between two of the game's now.
pub fn between() -> u32 {
    BETWEEN.load(Relaxed)
}

/// The game's frames a second as it could make them, uncapped.
pub fn game_rate() -> f64 {
    f64::from_bits(RATE.load(Relaxed))
}

/// What paces the game's frames.
struct Pacing {
    limiter: pace::Limiter,
    work: pace::Smooth,
    auto: pace::Auto,
    /// When the game's frame began, after any wait.
    began: Option<Instant>,
    /// The game's recent frames: when each was handed on, its number, and the card's idle time then.
    recent: std::collections::VecDeque<(Instant, u64, u64)>,
}

/// How far back the card's time for each frame is followed.
const RECENT: Duration = Duration::from_millis(500);

/// The card's idle time so far, in microseconds, as DXVK counts it; `u64::MAX` while not told.
static CARD_IDLE: AtomicU64 = AtomicU64::new(u64::MAX);

/// How long the card has had nothing to do since it began, in microseconds, as DXVK counts it for its GPU load: told
/// once for each of the game's frames, so that what the game could make counts the card's time with its own.
pub fn card_idle(microseconds: u64) {
    CARD_IDLE.store(microseconds, Relaxed);
}

/// The card's busy time for each of the game's frames between two of them, each when it was handed on, its number and
/// the card's idle microseconds then; `None` where the card's idle time is not known or no frame came between.
fn card_time(first: (Instant, u64, u64), last: (Instant, u64, u64)) -> Option<f64> {
    let frames = last.1.checked_sub(first.1).filter(|&frames| frames > 0)?;
    if first.2 == u64::MAX || last.2 == u64::MAX {
        return None;
    }
    let idle = last.2.checked_sub(first.2)? as f64 / 1e6;
    let took = last.0.duration_since(first.0).as_secs_f64();
    Some((took - idle).max(0.0) / frames as f64)
}

static PACING: Mutex<Option<Pacing>> = Mutex::new(None);

/// The game's Present is about to be handed on: the frame's work is in.
pub fn frame_submitting() {
    let frame = FRAME.load(Relaxed);
    chain::marker(frame, vk::LatencyMarkerNV::SIMULATION_END);
    chain::marker(frame, vk::LatencyMarkerNV::RENDERSUBMIT_START);
}

/// The game's Present returned: waits, where the cap or low latency ask it, before the next frame starts.
pub fn frame_done() {
    let frame = FRAME.fetch_add(1, Relaxed);
    chain::marker(frame, vk::LatencyMarkerNV::RENDERSUBMIT_END);
    let choices = Choices::now();
    let mut pacing = PACING.lock().unwrap_or_else(|broken| broken.into_inner());
    let pacing = pacing.get_or_insert_with(|| Pacing {
        limiter: pace::Limiter::default(),
        work: pace::Smooth::default(),
        auto: pace::Auto::default(),
        began: None,
        recent: std::collections::VecDeque::new(),
    });
    let now = Instant::now();
    // What the game could make uncapped: its own time for a frame (less the waits before it), or the card's where that
    // is longer. (Reflex holds the game back until the card is ready for its frame: its own time alone would say it
    // can make many times what the card can.)
    pacing.recent.push_back((now, frame, CARD_IDLE.load(Relaxed)));
    while pacing.recent.len() > 2 && now.duration_since(pacing.recent[0].0) > RECENT {
        pacing.recent.pop_front();
    }
    if let Some(began) = pacing.began {
        let work = pacing.work.add(now.duration_since(began).as_secs_f64(), 16.0);
        let card = match (pacing.recent.front(), pacing.recent.back()) {
            (Some(&first), Some(&last)) => card_time(first, last),
            _ => None,
        };
        let frame_time = card.map_or(work, |card| card.max(work));
        RATE.store((1.0 / frame_time.max(1e-4)).to_bits(), Relaxed);
    }
    let screen = refresh();
    let cap = choices.rate.unwrap_or(screen);
    // How many frames between: the knob's, or as many as fill to the cap (to the screen's rate where nothing caps)
    let most = MOST.load(Relaxed);
    let between = match choices.generate {
        Generate::Fixed(count) => count.min(most),
        Generate::Auto => {
            let target = if choices.cap { cap } else { screen };
            pacing.auto.follow(game_rate(), target, most, now)
        }
    };
    BETWEEN.store(between, Relaxed);
    // The game's own frames come at the cap's rate shared by those made between them
    let own = cap / f64::from(between + 1);
    let presenting = chain::presenting();
    // (where the screen itself sets the pace, a timer could only fall out of step with it)
    let screen_paces = presenting && choices.vsync && between == 0 && cap >= screen * 0.995;
    let interval = (choices.cap && !screen_paces).then(|| Duration::from_secs_f64(1.0 / own));
    let next = frame + 1;
    let reflex = chain::reflex(choices.low_latency, interval, next);
    if !reflex {
        match interval {
            Some(interval) => {
                let until = pacing.limiter.deadline(now, interval);
                timer::sleep_until(until);
            }
            None => pacing.limiter.reset(),
        }
    }
    chain::anti_lag(choices.low_latency, next);
    // (said again where it changes: the first frames come before the screen's swapchain, which Reflex needs)
    let (way, how) = match (reflex, interval) {
        (true, _) => (1, "NVIDIA Reflex"),
        (false, Some(_)) => (2, "Specter's timer"),
        (false, None) if screen_paces => (3, "the screen (vertical sync)"),
        (false, None) => (4, "nothing: the game's own pace"),
    };
    if PACING_SAID.swap(way, Relaxed) != way {
        say!("frames paced by {how}; the screen shows {screen:.3} a second");
    }
    chain::marker(next, vk::LatencyMarkerNV::SIMULATION_START);
    chain::marker(next, vk::LatencyMarkerNV::INPUT_SAMPLE);
    // The mouse as the game reads it for the frame that begins: how the camera follows it is learnt from that
    let input = (choices.warp && presenting).then(mouse::total).flatten();
    *INPUT.lock().unwrap_or_else(|broken| broken.into_inner()) = input;
    pacing.began = Some(Instant::now());
}

/// What the presenter tells of itself, for the menu.
pub fn status() -> String {
    chain::status()
}

/// A device function as the presenter answers it, or `None` for those it leaves to the driver.
pub fn intercepts(name: &[u8]) -> bool {
    wanted()
        && matches!(
            name,
            b"vkCreateSwapchainKHR"
                | b"vkDestroySwapchainKHR"
                | b"vkGetSwapchainImagesKHR"
                | b"vkAcquireNextImageKHR"
                | b"vkAcquireNextImage2KHR"
                | b"vkQueuePresentKHR"
                | b"vkDeviceWaitIdle"
                | b"vkDestroyDevice"
        )
}

/// Reads a C string's bytes.
///
/// # Safety
/// `name` is a zero-ended string.
unsafe fn bytes<'a>(name: *const c_char) -> &'a [u8] {
    // SAFETY: by the caller's word.
    unsafe { CStr::from_ptr(name).to_bytes() }
}

/// Keeps a presenter alive across the threads that use it.
type Shared<T> = Arc<T>;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_cards_time_for_a_frame() {
        let start = Instant::now();
        let at =
            |ms: u64, frame: u64, idle_us: u64| (start + Duration::from_millis(ms), frame, idle_us);
        let near = |got: Option<f64>, want: f64| got.is_some_and(|got| (got - want).abs() < 1e-9);
        // Busy all along: 10 frames in 125 ms take 12.5 ms each
        assert!(near(card_time(at(0, 100, 5_000), at(125, 110, 5_000)), 0.0125));
        // Idle half the time
        assert!(near(card_time(at(0, 0, 0), at(100, 10, 50_000)), 0.005));
        // Not told, no frame between, or the count gone back: nothing known
        assert_eq!(card_time(at(0, 0, u64::MAX), at(100, 10, u64::MAX)), None);
        assert_eq!(card_time(at(0, 4, 0), at(100, 4, 0)), None);
        assert_eq!(card_time(at(0, 0, 9_000), at(100, 10, 1_000)), None);
        // Idler than the time passed (counts from different clocks): no time, not less than none
        assert_eq!(card_time(at(0, 0, 0), at(100, 10, 200_000)), Some(0.0));
    }

    #[test]
    fn choices_as_the_menu_writes_them() {
        let with = |pairs: &[(&str, &str)]| {
            let pairs: Vec<(String, String)> =
                pairs.iter().map(|(name, value)| (name.to_string(), value.to_string())).collect();
            Choices::from(move |name: &str| {
                pairs.iter().find(|(known, _)| known == name).map(|(_, value)| value.clone())
            })
        };
        // Nothing set: the defaults, vsync and the cap at the screen's rate, frames between to fill up to it, no warp
        let plain = with(&[]);
        assert!(plain.vsync && plain.cap && plain.low_latency && !plain.warp);
        assert!(with(&[("SPECTER_WARP", "on")]).warp && !with(&[("SPECTER_WARP", "off")]).warp);
        assert_eq!((plain.rate, plain.generate, plain.by), (None, Generate::Auto, By::Auto));
        let off = with(&[
            ("SPECTER_VSYNC", "off"),
            ("SPECTER_FRAMECAP", "off"),
            ("SPECTER_FRAMEGEN", "off"),
        ]);
        assert!(!off.vsync && !off.cap && off.generate == Generate::Fixed(0));
        for (value, between) in [("2x", 1), ("3x", 2), ("4x", 3), (" 3 ", 2)] {
            assert_eq!(
                with(&[("SPECTER_FRAMEGEN", value)]).generate,
                Generate::Fixed(between),
                "{value}"
            );
        }
        for value in ["5x", "1x", "lots"] {
            assert_eq!(with(&[("SPECTER_FRAMEGEN", value)]).generate, Generate::Auto, "{value}");
        }
        for (value, by) in
            [("dlss", By::Dlss), ("fsr", By::Fsr), ("specter", By::Specter), ("x", By::Auto)]
        {
            assert_eq!(with(&[("SPECTER_FRAMEGEN_BY", value)]).by, by, "{value}");
        }
        assert_eq!(with(&[("SPECTER_CAP_RATE", "144")]).rate, Some(144.0));
        for value in ["0", "NaN", "inf", "fast"] {
            assert_eq!(with(&[("SPECTER_CAP_RATE", value)]).rate, None, "{value}");
        }
    }
}
