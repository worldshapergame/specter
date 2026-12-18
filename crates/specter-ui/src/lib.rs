//! Specter's menu, over the game on numpad 8: every knob of `specter-settings`, presets, and the frame times.
//!
//! The game's thread calls [`Menu::present`] once a frame, just before the game shows it. While the menu is closed that
//! costs a clock reading and one load. While it is open, it gives a [`Paint`]: the part of the back buffer to copy into
//! a surface of the menu's own, the job to hand DXVK with that surface (`specter_record` with [`record`]), and where to
//! copy the panel back. Copying through a surface of its own keeps the menu off the back buffer's format and samples.
//!
//! For tests without anyone at the keyboard: `SPECTER_UI=open` opens it at once, and `SPECTER_UI_SCRIPT` names a file
//! of steps it takes as if they were pressed, one line each (see [`Step`]). To time its parts, `SPECTER_UI_PARTS`
//! names those of the glass to draw, by commas: `frame`, `body` (what lies between the frame and the plates), `parts`
//! (knobs, switches and plaques), or `none`; all unless it says.

mod canvas;
pub mod input;
mod menu;
mod paint;
mod text;
mod times;

use ash::vk;
use paint::{Job, Painter};
use specter_core::say;
use std::collections::VecDeque;
use std::ffi::c_void;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::atomic::{AtomicU32, Ordering::Relaxed};
use std::sync::{Arc, Mutex};
use std::time::Instant;

pub use input::Event;

/// How far around the panel the game's picture is read, for the blur: 24 quarter pixels.
const REACH: i32 = 96;

/// One frame of the open menu, for the device's thread to hand on.
pub struct Paint {
    /// The part of the back buffer to copy into the menu's surface, at its top left: left, top, right, bottom.
    pub take: [i32; 4],
    /// The size of that surface (A8R8G8B8, a render target).
    pub size: (u32, u32),
    /// After the job: what of the surface goes back, and where on the back buffer.
    pub from: [i32; 4],
    pub to: [i32; 4],
    job: Box<Job>,
}

impl Paint {
    /// The job for `specter_record`, with [`record`]; given back with [`drop_job`] if DXVK does not take it.
    pub fn job(self) -> *mut c_void {
        Box::into_raw(self.job).cast()
    }
}

/// Frees a job that was never handed to [`record`].
///
/// # Safety
/// `job` came from [`Paint::job`] and was not given to [`record`].
pub unsafe fn drop_job(job: *mut c_void) {
    // SAFETY: by the caller's word.
    drop(unsafe { Box::from_raw(job.cast::<Job>()) });
}

/// DXVK's command thread is at the menu's place in the frame: records it over `image`, the menu's surface.
///
/// # Safety
/// `job` came from [`Paint::job`], and this is called once with it; `image` is in the general layout.
pub unsafe extern "system" fn record(
    image: vk::Image,
    _captured: *const specter_render::Captured,
    _count: u32,
    job: *mut c_void,
) -> vk::CommandBuffer {
    // SAFETY: by the caller's word.
    let mut job = unsafe { Box::from_raw(job.cast::<Job>()) };
    let painter = job.painter.clone();
    let recorded = catch_unwind(AssertUnwindSafe(|| {
        let mut painter = painter.lock().ok()?;
        Some(painter.record(image, &mut job))
    }));
    match recorded {
        Ok(Some(Ok(commands))) => commands,
        Ok(Some(Err(error))) => {
            say!("no menu: {error}");
            vk::CommandBuffer::null()
        }
        Ok(None) => vk::CommandBuffer::null(),
        Err(_) => {
            say!("the menu broke while it was recorded");
            vk::CommandBuffer::null()
        }
    }
}

/// One step of a test's script.
#[derive(Clone, Debug, PartialEq)]
pub enum Step {
    /// `toggle`, `move DX DY`, `click`, `rclick`, `down`, `up`, `wheel N`, `key HEX`: as if pressed.
    Event(Event),
    /// `type TEXT`: each letter as if typed.
    Type(String),
    /// `to X Y`: the pointer to this place on the panel.
    To(f32, f32),
    /// `point NAME`: the pointer onto a knob's row or a section's head.
    Point(String),
    /// `unfold NAME`: opens a section.
    Unfold(String),
    /// `wait N`: N frames.
    Wait(u32),
}

impl Step {
    pub fn parse(line: &str) -> Option<Vec<Step>> {
        let mut words = line.split_whitespace();
        let first = words.next()?;
        let rest: Vec<&str> = words.collect();
        let number = |at: usize| rest.get(at).and_then(|word| word.parse::<f32>().ok());
        let event = |event| Some(vec![Step::Event(event)]);
        match first {
            "toggle" => event(Event::Toggle),
            "move" => event(Event::Move(number(0)? as i32, number(1)? as i32)),
            "click" => Some(vec![
                Step::Event(Event::Button(0, true)),
                Step::Event(Event::Button(0, false)),
            ]),
            "rclick" => Some(vec![
                Step::Event(Event::Button(1, true)),
                Step::Event(Event::Button(1, false)),
            ]),
            "down" => event(Event::Button(0, true)),
            "up" => event(Event::Button(0, false)),
            "wheel" => event(Event::Wheel(number(0)?)),
            "key" => event(Event::Key(u16::from_str_radix(rest.first()?, 16).ok()?, None)),
            "type" => Some(vec![Step::Type(line.trim_start()[4..].trim().to_owned())]),
            "to" => Some(vec![Step::To(number(0)?, number(1)?)]),
            "point" => Some(vec![Step::Point(rest.join(" "))]),
            "unfold" => Some(vec![Step::Unfold(rest.join(" "))]),
            "wait" => Some(vec![Step::Wait(number(0)? as u32)]),
            _ => None,
        }
    }
}

pub struct Menu {
    painter: Arc<Mutex<Painter>>,
    took: Arc<AtomicU32>,
    /// The mean brightness behind the panel, as the card last measured it.
    seen: Arc<AtomicU32>,
    /// The glass's way, 0 smoky to 1 milky, and when it was last eased.
    light: (f32, Instant),
    /// The menu's own times on the card since the log last had them: their sum, how many, since when.
    spent: (f32, u32, Instant),
    ui: Option<menu::Ui>,
    times: times::Times,
    open: bool,
    script: VecDeque<Step>,
    waiting: u32,
    broken: bool,
    /// Which parts of the glass are drawn (paint.rs's `Job::parts`).
    parts: u32,
    /// When the menu was last opened: its glass moves from then on.
    began: Instant,
    /// How the glass is tilted towards the pointer, each way -1 to 1, eased.
    tilt: (f32, f32),
    /// Where the pointer was at the last frame, on the panel, and how much it stirs the glass (0 to 1, eased).
    pointed: Option<(f32, f32)>,
    stir: f32,
    /// Where on the panel the pointer was last pressed, and when.
    splash: Option<((f32, f32), Instant)>,
}

/// Which parts of the glass `SPECTER_UI_PARTS` asks for: 1 the frame, 2 the body, 4 the small parts; all unless it
/// says otherwise.
fn parts(asked: Option<&str>) -> u32 {
    let Some(asked) = asked else { return 7 };
    asked.split(',').fold(0, |parts, word| {
        parts
            | match word.trim() {
                "frame" => 1,
                "body" => 2,
                "parts" => 4,
                "all" => 7,
                _ => 0,
            }
    })
}

/// How long the glass's tilt takes to go most of the way to the pointer.
const TILT_EASE: f32 = 0.35;
/// How fast the pointer goes, in pixels a second at the menu's usual size, to stir the glass most; and how long the stir
/// takes to go most of the way to how fast it goes.
const STIR_SPEED: f32 = 1500.0;
const STIR_EASE: f32 = 0.3;
/// How long a press's splash is shown, in seconds.
const SPLASH_LONG: f32 = 4.0;
/// The glass's clock goes back to 0 so often, so it keeps its precision.
const CLOCK_WRAP: f32 = 3600.0;

/// How the glass leans towards the pointer at `pointer` on a panel of this size, each way -1 to 1.
fn leaning((x, y): (f32, f32), (width, height): (f32, f32)) -> (f32, f32) {
    let way = |at: f32, size: f32| ((at - size * 0.5) / (size * 0.5).max(1.0)).clamp(-1.0, 1.0);
    (way(x, width), way(y, height))
}

impl Menu {
    /// Starts on the game's device; `window` is the game's window, 0 for none (no keys are heard then).
    pub fn new(card: &specter_render::Device, window: isize) -> Result<Self, String> {
        let painter = Painter::new(card)?;
        let took = painter.took.clone();
        let seen = painter.seen.clone();
        if window != 0 {
            input::listen(window);
        }
        let mut menu = Menu {
            painter: Arc::new(Mutex::new(painter)),
            took,
            seen,
            light: (0.0, Instant::now()),
            spent: (0.0, 0, Instant::now()),
            ui: None,
            times: times::Times::default(),
            open: false,
            script: VecDeque::new(),
            waiting: 0,
            broken: false,
            parts: parts(std::env::var("SPECTER_UI_PARTS").ok().as_deref()),
            began: Instant::now(),
            tilt: (0.0, 0.0),
            pointed: None,
            stir: 0.0,
            splash: None,
        };
        if std::env::var("SPECTER_UI").is_ok_and(|value| value == "open") {
            menu.script.push_back(Step::Event(Event::Toggle));
        }
        if let Ok(path) = std::env::var("SPECTER_UI_SCRIPT") {
            match std::fs::read_to_string(&path) {
                Ok(text) => menu.script(&text),
                Err(error) => say!("the menu's script {path}: {error}"),
            }
        }
        Ok(menu)
    }

    /// Takes these steps, one line each, from the next frame on.
    pub fn script(&mut self, text: &str) {
        for line in
            text.lines().map(str::trim).filter(|line| !line.is_empty() && !line.starts_with('#'))
        {
            match Step::parse(line) {
                Some(steps) => self.script.extend(steps),
                None => say!("the menu's script: {line:?} is no step"),
            }
        }
    }

    pub fn is_open(&self) -> bool {
        self.open
    }

    /// Milliseconds the last measured frame of the menu took on the card.
    pub fn card_time(&self) -> f32 {
        f32::from_bits(self.took.load(Relaxed))
    }

    /// Says in the log what the menu took on the card while open: every ten seconds, and when it closes.
    fn tell(&mut self, now: Instant, closing: bool) {
        let (sum, count, since) = self.spent;
        if count > 0 && (closing || now.duration_since(since) >= TELL_EVERY) {
            say!("the menu: {:.3} ms on the card over {count} frames", sum / count as f32);
            self.spent = (0.0, 0, now);
        }
    }

    fn toggle(&mut self, now: Instant, screen: (u32, u32)) {
        self.open = !self.open;
        input::set_open(self.open);
        if !self.open {
            self.tell(now, true);
            input::set_typing(false);
            specter_settings::flush();
            return;
        }
        if self.ui.is_none() {
            match menu::Ui::new(screen) {
                Ok(ui) => self.ui = Some(ui),
                Err(error) => {
                    say!("no menu: {error}");
                    (self.broken, self.open) = (true, false);
                    input::set_open(false);
                    return;
                }
            }
        }
        if let Some(ui) = &mut self.ui {
            ui.opened(now);
        }
        (self.began, self.tilt) = (now, (0.0, 0.0));
        (self.pointed, self.stir, self.splash) = (None, 0.0, None);
    }

    /// The steps of the script up to the next wait.
    fn scripted(&mut self, steps: &mut Vec<Step>) {
        if self.waiting > 0 {
            self.waiting -= 1;
            return;
        }
        while let Some(step) = self.script.pop_front() {
            if let Step::Wait(frames) = step {
                self.waiting = frames.saturating_sub(1);
                return;
            }
            steps.push(step);
        }
    }

    /// The game is about to show its frame of this size; `parts` are the card's times for parts of the last ones.
    pub fn present(&mut self, screen: (u32, u32), parts: &[(&'static str, f32)]) -> Option<Paint> {
        let now = Instant::now();
        self.times.shown(now);
        if self.broken {
            return None;
        }
        let mut steps: Vec<Step> = input::events().into_iter().map(Step::Event).collect();
        if !self.script.is_empty() || self.waiting > 0 {
            self.scripted(&mut steps);
        }
        if steps.is_empty() && !self.open {
            return None;
        }
        for step in steps {
            if step == Step::Event(Event::Toggle) {
                self.toggle(now, screen);
                continue;
            }
            let Some(ui) = self.ui.as_mut().filter(|_| self.open) else { continue };
            let close = match step {
                Step::Event(event) => {
                    if event == Event::Button(0, true) {
                        self.splash = Some((ui.pointer(), now));
                    }
                    !ui.take(event, now)
                }
                Step::Type(text) => {
                    for letter in text.chars() {
                        ui.take(Event::Key(0, Some(letter)), now);
                    }
                    false
                }
                Step::To(x, y) => {
                    ui.place_pointer((x, y), now);
                    false
                }
                Step::Point(name) => {
                    if !ui.point_at(&name, now) {
                        say!("the menu's script: nothing called {name:?} is shown");
                    }
                    false
                }
                Step::Unfold(name) => {
                    ui.unfold(&name);
                    false
                }
                Step::Wait(_) => false,
            };
            if close {
                self.toggle(now, screen);
            }
        }
        if !self.open {
            return None;
        }
        let own = f32::from_bits(self.took.load(Relaxed));
        if own > 0.0 {
            self.spent.0 += own;
            self.spent.1 += 1;
        } else {
            self.spent.2 = now;
        }
        self.tell(now, false);
        let ui = self.ui.as_mut()?;
        input::set_typing(ui.typing());
        let rows = ui.frame(now, screen, &self.times, parts, own);
        let [left, top, wide, high] = ui.panel().map(|number| number as i32);
        let (width, height) = (screen.0 as i32, screen.1 as i32);
        let take = [
            (left - REACH).max(0),
            (top - REACH).max(0),
            (left + wide + REACH).min(width),
            (top + high + REACH).min(height),
        ];
        let size = ((take[2] - take[0]) as u32, (take[3] - take[1]) as u32);
        let corner = ((left - take[0]) as u32, (top - take[1]) as u32);
        let canvas = &ui.canvas;
        let row = canvas.width as usize * 4;
        let rows = rows.map(|(first, last)| {
            let rows = first as usize * row..last as usize * row;
            (first, canvas.pixels[rows.clone()].to_vec(), canvas.relief[rows].to_vec())
        });
        let pointer = ui.pointer();
        let seen = f32::from_bits(self.seen.load(Relaxed));
        let since = now.duration_since(self.light.1).as_secs_f32();
        self.light = (glass_way(self.light.0, seen, since), now);
        let want = leaning(pointer, (wide as f32, high as f32));
        let eased = 1.0 - (-since.min(0.25) / TILT_EASE).exp();
        self.tilt.0 += (want.0 - self.tilt.0) * eased;
        self.tilt.1 += (want.1 - self.tilt.1) * eased;
        let moved = self.pointed.map_or(0.0, |(x, y)| (pointer.0 - x).hypot(pointer.1 - y));
        self.pointed = Some(pointer);
        let speed = (moved / since.max(1e-3) / (STIR_SPEED * ui.scale())).min(1.0);
        self.stir += (speed - self.stir) * (1.0 - (-since.min(0.25) / STIR_EASE).exp());
        let splash = match self.splash {
            Some(((x, y), at)) if now.duration_since(at).as_secs_f32() < SPLASH_LONG => {
                [corner.0 as f32 + x, corner.1 as f32 + y, now.duration_since(at).as_secs_f32()]
            }
            _ => [0.0, 0.0, 1000.0],
        };
        let clock = now.duration_since(self.began).as_secs_f32() % CLOCK_WRAP;
        // (the eye is before the middle of the screen, as far from it as the screen is wide and a fifth)
        let eye = [
            screen.0 as f32 * 0.5 - take[0] as f32,
            screen.1 as f32 * 0.5 - take[1] as f32,
            screen.0 as f32 * 1.2,
        ];
        let job = Job {
            painter: self.painter.clone(),
            size,
            corner,
            panel: (wide as u32, high as u32),
            rows,
            cursor: (corner.0 as f32 + pointer.0, corner.1 as f32 + pointer.1),
            scale: ui.scale(),
            packing: 0,
            light: self.light.0,
            cut: ui.cut(),
            look: ui.look(),
            parts: self.parts,
            frame: ui.frame_width(),
            time: clock,
            eye,
            tilt: [self.tilt.0, self.tilt.1],
            stir: self.stir,
            splash,
        };
        let from =
            [corner.0 as i32, corner.1 as i32, corner.0 as i32 + wide, corner.1 as i32 + high];
        Some(Paint {
            take,
            size,
            from,
            to: [left, top, left + wide, top + high],
            job: Box::new(job),
        })
    }
}

/// How often the log hears the menu's times on the card while it is open.
const TELL_EVERY: std::time::Duration = std::time::Duration::from_secs(10);

/// How long the glass takes to go most of the way to its other side.
const WAY_EASE: f32 = 0.12;

/// The glass's way, 0 smoky with light ink to 1 milky with dark ink, `since` seconds on: towards the side the mean
/// brightness behind the panel is clearly on, and where it is near the middle, towards the nearer side; eased.
fn glass_way(way: f32, seen: f32, since: f32) -> f32 {
    let want = if seen.is_nan() {
        return way;
    } else if seen > 0.56 {
        1.0
    } else if seen < 0.44 {
        0.0
    } else {
        way.round()
    };
    way + (want - way) * (1.0 - (-since.min(0.25) / WAY_EASE).exp())
}

impl Drop for Menu {
    fn drop(&mut self) {
        input::set_open(false);
        input::set_typing(false);
    }
}

#[cfg(test)]
mod tests {
    use super::{glass_way, leaning, parts};

    #[test]
    fn parts_asked() {
        assert_eq!(parts(None), 7);
        assert_eq!(parts(Some("none")), 0);
        assert_eq!(parts(Some("frame")), 1);
        assert_eq!(parts(Some("body, parts")), 6);
        assert_eq!(parts(Some("all")), 7);
    }

    #[test]
    fn glass_leans_to_the_pointer() {
        assert_eq!(leaning((50.0, 100.0), (100.0, 200.0)), (0.0, 0.0));
        assert_eq!(leaning((0.0, 200.0), (100.0, 200.0)), (-1.0, 1.0));
        // (past the panel it leans no further)
        assert_eq!(leaning((500.0, -50.0), (100.0, 200.0)), (1.0, -1.0));
    }

    #[test]
    fn glass_turns_only_when_clear() {
        // Settles on the side the backdrop is clearly on, from either side
        let mut way = 0.0;
        for _ in 0..60 {
            way = glass_way(way, 0.8, 1.0 / 60.0);
        }
        assert!(way > 0.99);
        // Near the middle it stays where it is
        for seen in [0.5, 0.45, 0.55] {
            assert_eq!(glass_way(1.0, seen, 0.5), 1.0);
            assert_eq!(glass_way(0.0, seen, 0.5), 0.0);
        }
        // Nothing measured yet, or no time gone: no change
        assert_eq!(glass_way(0.3, f32::NAN, 1.0), 0.3);
        assert_eq!(glass_way(0.3, 0.1, 0.0), 0.3);
        // A long gap moves no further than a quarter of a second
        assert!(glass_way(1.0, 0.1, 10.0) > 0.1);
    }
}
