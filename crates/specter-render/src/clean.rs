//! The network that makes a full picture without noise out of the traced one, once it is ready to: NVIDIA's Ray
//! Reconstruction where the card has it, or Anorix (specter_vendor::anorix) where chosen, on any card.

use crate::gpu::{Gpu, Image};
use crate::renderer::SLOTS;
use ash::vk;
use specter_core::say;
use specter_vendor::anorix::Session as Anorix;
use specter_vendor::anorix::{Ask, Choice, When};
use specter_vendor::reconstruction::{self as vendor, Feature, Inputs, Model, Session, Sizes};
use std::thread::JoinHandle;

enum State {
    /// There is none, or none is wanted.
    Off,
    Starting(JoinHandle<Result<Session, String>>),
    On(Session),
}

/// Anorix's helper: started on a thread of its own, which takes seconds the first time.
enum AnorixState {
    Off,
    Starting(JoinHandle<Result<Anorix, String>>),
    On(Anorix),
    /// It was tried, and does not work here.
    Failed,
}

pub struct Cleaner {
    // (in this order they go: what was made with a session before the session)
    feature: Option<(Sizes, Feature)>,
    /// Those for other sizes, and the last frame each may have been used in.
    old: Vec<(u32, Feature)>,
    state: State,
    model: Model,
    /// It was tried, and does not work here.
    failed: bool,
    /// Pictures are to be cleaned.
    wanted: bool,
    /// Anorix: its helper, what was chosen of it, and scratch and zero motion for repeated passes.
    anorix: AnorixState,
    choice: Choice,
    loaded: ([u32; 2], u32),
    pending: Option<(([u32; 2], u32), std::time::Instant)>,
    between: Vec<u8>,
    still: Vec<u8>,
}

impl Cleaner {
    /// Starts it on a thread of its own: it takes seconds.
    pub fn new(gpu: &Gpu, model: Option<Model>, choice: Choice, warm: [u32; 2]) -> Self {
        let state = match model {
            Some(_) => Self::start(gpu),
            None => State::Off,
        };
        let wanted = model.is_some();
        let model = model.unwrap_or(Model::Usual);
        let mut cleaner = Cleaner {
            feature: None,
            old: Vec::new(),
            state,
            model,
            failed: false,
            wanted,
            anorix: AnorixState::Off,
            choice,
            loaded: (warm, choice.mode),
            pending: None,
            between: Vec::new(),
            still: Vec::new(),
        };
        if cleaner.choice.when == When::On {
            cleaner.start_anorix(warm);
        }
        cleaner
    }

    fn start(gpu: &Gpu) -> State {
        match &gpu.vendor {
            Some(card) => {
                let card = *card;
                let start = move || Session::start(&card);
                let thread = std::thread::Builder::new().name("specter cleaning".into());
                thread.spawn(start).map_or(State::Off, State::Starting)
            }
            None => State::Off,
        }
    }

    fn start_anorix(&mut self, warm: [u32; 2]) {
        if matches!(self.anorix, AnorixState::Starting(_)) {
            return;
        }
        let mode = self.choice.mode;
        self.loaded = (warm, mode);
        // Never re-open a live bridge at a new size on the game's thread.
        // Destroy the previous helper before starting the next (one IPC name).
        let old = std::mem::replace(&mut self.anorix, AnorixState::Off);
        let thread = std::thread::Builder::new().name("specter anorix".into());
        let choice = self.choice;
        let start = move || {
            drop(old);
            let mut session = Anorix::start(mode)?;
            // Allocate the network and its shared images on the helper thread.
            // This input is private, never presented and never part of game history.
            if warm.iter().all(|n| (16..=4096).contains(n)) && warm[0] * warm[1] <= 3840 * 2160 {
                let pixels = (warm[0] * warm[1]) as usize;
                let ask = Ask { passes: 1, detail: choice.detail, colour: choice.colour, cut: true };
                session.tell(&ask);
                let input = vec![0u8; pixels * 8];
                let mut out = vec![0u8; pixels * 8];
                let began = std::time::Instant::now();
                let mut ready = false;
                for attempt in 0..96 {
                    let info = session.step(&input, &mut out, warm[0], warm[1], &input[..pixels * 4], 1)
                        .map_err(|error| format!("neural warmup failed: {error}"))?;
                    if info.status() > 1 {
                        return Err(format!("neural warmup failed: {}", info.text()));
                    }
                    // Older bridges have no shared textures. Do not spin on
                    // them or block the render thread on a new model.
                    let heard = session.tell(&Ask { passes: if ready { choice.passes } else { 1 }, ..ask });
                    #[cfg(windows)]
                    let shared = session.shared_id(warm, choice.passes).is_some();
                    #[cfg(not(windows))]
                    let shared = false;
                    if (shared && (ready || attempt >= 63))
                        || (!heard && attempt >= 1)
                        || began.elapsed() >= std::time::Duration::from_secs(2)
                    {
                        break;
                    }
                    ready = info.status() == 1;
                    if !ready {
                        std::thread::sleep(std::time::Duration::from_millis(6));
                    }
                }
                // A history cut on the first real frame excludes all warm-up input.
                session.tell(&Ask { passes: choice.passes, ..ask });
                say!("neural renderer warmed at {warm:?} in {} ms", began.elapsed().as_millis());
            }
            Ok(session)
        };
        self.anorix = match thread.spawn(start) {
            Ok(thread) => AnorixState::Starting(thread),
            Err(_) => AnorixState::Failed,
        };
    }

    /// Another model from the next frame on, or none: a session once started is kept, for being chosen again.
    pub fn choose(&mut self, gpu: &Gpu, model: Option<Model>, choice: Choice) {
        self.wanted = model.is_some();
        if let Some(model) = model {
            // (the feature is made anew for it when its sizes are next asked for)
            self.model = model;
            if matches!(self.state, State::Off) && !self.failed {
                self.state = Self::start(gpu);
            }
        }
        if self.choice.when == When::Off && choice.when == When::On
            && matches!(self.anorix, AnorixState::Failed)
        {
            self.anorix = AnorixState::Off;
        }
        if self.choice.passes != choice.passes {
            say!("neural passes changed to {} ({:?}), detail {}", choice.passes, choice.when, choice.detail);
        }
        self.choice = choice;
    }

    /// Keep a disabled session warm. Coalesce intermediate slider positions,
    /// using reconstruction alone until the final configuration is ready.
    pub fn prepare(&mut self, network: [u32; 2]) {
        let target = (network, self.choice.mode);
        if self.choice.when == When::Off
            || (self.loaded == target && !matches!(self.anorix, AnorixState::Off))
        {
            self.pending = None;
            return;
        }
        let now = std::time::Instant::now();
        match self.pending {
            Some((size, since)) if size == target => {
                if since.elapsed().as_millis() >= 350 && !matches!(self.anorix, AnorixState::Starting(_)) {
                    self.pending = None;
                    self.start_anorix(network);
                }
            }
            _ => self.pending = Some((target, now)),
        }
    }

    /// Whether the next frame goes through Anorix.
    pub fn anorix(&self) -> bool {
        self.choice.when == When::On && self.pending.is_none() && matches!(self.anorix, AnorixState::On(_))
    }

    /// Whether NVIDIA's Ray Reconstruction is ready to clean a picture (where it was not turned off: Anorix then
    /// runs over its clean picture instead of over the noisy traced one).
    pub fn ngx(&self) -> bool {
        matches!(self.state, State::On(_)) && !self.failed && self.wanted
    }

    /// Whether the next frame can be cleaned.
    pub fn ready(&mut self) -> bool {
        if let State::Starting(thread) = &self.state
            && thread.is_finished()
            && let State::Starting(thread) = std::mem::replace(&mut self.state, State::Off)
        {
            match thread.join() {
                Ok(Ok(session)) => {
                    say!("Ray Reconstruction is ready");
                    self.state = State::On(session);
                }
                Ok(Err(error)) => {
                    say!("no Ray Reconstruction: {error}");
                    self.failed = true;
                }
                Err(_) => {
                    say!("no Ray Reconstruction: its start broke");
                    self.failed = true;
                }
            }
        }
        if let AnorixState::Starting(thread) = &self.anorix
            && thread.is_finished()
            && let AnorixState::Starting(thread) =
                std::mem::replace(&mut self.anorix, AnorixState::Off)
        {
            match thread.join() {
                Ok(Ok(session)) => {
                    say!(
                        "Anorix is ready: {:?}, mode {}, {} pass(es)",
                        self.choice.when, self.choice.mode, self.choice.passes
                    );
                    self.anorix = AnorixState::On(session);
                }
                Ok(Err(error)) => {
                    say!("no Anorix: {error}");
                    self.anorix = AnorixState::Failed;
                }
                Err(_) => {
                    say!("no Anorix: its start broke");
                    self.anorix = AnorixState::Failed;
                }
            }
        }
        let ngx = self.ngx();
        self.anorix() || ngx
    }

    /// Waits for it to be ready, or not to be.
    pub fn settle(&mut self) -> bool {
        while (matches!(self.state, State::Starting(_))
            || matches!(self.anorix, AnorixState::Starting(_)))
            && !self.ready()
        {
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        self.ready()
    }

    /// Lets go of what no frame uses any more. `frame` is the one about to be recorded.
    pub fn tidy(&mut self, frame: u32) {
        self.old.retain(|(last, _)| frame.wrapping_sub(*last) <= SLOTS as u32);
    }

    /// Cleans one picture with Anorix into `out`: linear RGBA half floats, `width` by `height`, with `motion` (two half
    /// floats a pixel: where each moved from since the frame before), repeated for the chosen pass count. `cut`: nothing of the
    /// frame before is to be mixed with it.
    #[cfg(windows)]
    pub(crate) fn helper(&mut self) -> Option<&mut Anorix> {
        match &mut self.anorix {
            AnorixState::On(session) => Some(session),
            _ => None,
        }
    }

    #[cfg(windows)]
    pub(crate) fn shared_step(&mut self, pictures: &crate::shared::Pictures, cut: bool) -> bool {
        let Choice { passes, detail, colour, .. } = self.choice;
        let ask = Ask { passes, detail, colour, cut };
        match self.helper().and_then(|session| session.shared_step(&pictures.events, &ask)) {
            Some(n) => {
                if n == 1 || n % 300 == 0 {
                    say!("Anorix shared frame {n}: {} pass(es) completed", passes);
                }
                true
            }
            None => {
                self.give_up_anorix("shared request failed or timed out");
                false
            }
        }
    }

    pub fn anorix_clean(
        &mut self,
        src: &[u8],
        motion: &[u8],
        out: &mut [u8],
        width: u32,
        height: u32,
        cut: bool,
    ) -> Result<(), String> {
        let AnorixState::On(session) = &mut self.anorix else {
            return Err("it is not ready".into());
        };
        let size = [width, height];
        let Choice { passes, detail, colour, .. } = self.choice;
        let heard = session.tell(&Ask { passes, detail, colour, cut });
        let outcome = if heard || passes == 1 {
            session.clean(src, out, size, motion)
        } else {
            // Legacy single-step bridge. Alternate the same two images so the last
            // pass lands in out. Only the first pass advances scene motion.
            self.between.resize(src.len(), 0);
            self.still.resize(motion.len(), 0);
            (0..passes).try_for_each(|i| {
                let to_out = (passes - i) % 2 == 1;
                let strength = if i + 1 == passes { colour } else { colour.min(1.0) };
                session.tell(&Ask { passes: 1, detail, colour: strength, cut: cut && i == 0 });
                let mv = if i == 0 { motion } else { &self.still };
                if to_out {
                    session.clean(if i == 0 { src } else { &self.between }, out, size, mv)
                } else {
                    session.clean(if i == 0 { src } else { &*out }, &mut self.between, size, mv)
                }
            })
        };
        if let Err(why) = &outcome {
            self.give_up_anorix(why);
        }
        outcome
    }

    fn give_up_anorix(&mut self, why: &str) {
        say!("no more Anorix: {why}");
        self.anorix = AnorixState::Failed;
    }

    /// Records the cleaning of `inputs`, which need not say whether it is the first frame of its size. Nothing is bound
    /// afterwards that was before. False where it cannot be done, now or ever again. Anorix's is done on the CPU:
    /// `anorix_clean`, by the caller.
    ///
    /// # Safety
    /// `commands` is being recorded as `frame`, and the images live until the card has run them.
    pub unsafe fn run(
        &mut self,
        commands: vk::CommandBuffer,
        frame: u32,
        mut inputs: Inputs,
    ) -> bool {
        let State::On(session) = &self.state else { return false };
        let sizes = Sizes { from: inputs.diffuse.size, to: inputs.out.size, model: self.model };
        if self.feature.as_ref().is_none_or(|(made_for, _)| *made_for != sizes) {
            self.old.extend(self.feature.take().map(|(_, old)| (frame, old)));
            // SAFETY: the commands it records into run before what is recorded below.
            match unsafe { session.make(commands, &sizes) } {
                Ok(feature) => {
                    say!("Ray Reconstruction from {:?} to {:?}", sizes.from, sizes.to);
                    self.feature = Some((sizes, feature));
                    inputs.reset = 1;
                }
                Err(error) => return self.give_up(&format!("none for {sizes:?}: {error}")),
            }
        }
        let Some((_, feature)) = &mut self.feature else { return false };
        // SAFETY: by the caller's word.
        match unsafe { feature.run(commands, &inputs) } {
            Ok(()) => true,
            Err(error) => self.give_up(&error),
        }
    }

    fn give_up(&mut self, why: &str) -> bool {
        say!("no more Ray Reconstruction: {why}");
        self.failed = true;
        false
    }
}

/// An image as the library wants it.
pub fn resource(image: &Image) -> vendor::Image {
    vendor::Image {
        image: image.raw,
        view: image.view,
        format: image.format,
        size: [image.extent.width, image.extent.height],
    }
}
