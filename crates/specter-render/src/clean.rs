//! The network that makes a full picture without noise out of the traced one, once it is ready to: NVIDIA's Ray
//! Reconstruction where the card has it, or Anorix (specter_vendor::anorix) where chosen, on any card.

use crate::gpu::{Gpu, Image};
use crate::renderer::SLOTS;
use ash::vk;
use specter_core::say;
use specter_vendor::anorix::Session as Anorix;
use specter_vendor::anorix::{Choice, When};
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
    /// Anorix: its helper, what was chosen of it, and the zeroed picture its bridge takes beside each one.
    anorix: AnorixState,
    choice: Choice,
    aux: Vec<u16>,
}

impl Cleaner {
    /// Starts it on a thread of its own: it takes seconds.
    pub fn new(gpu: &Gpu, model: Option<Model>, choice: Choice) -> Self {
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
            aux: Vec::new(),
        };
        if cleaner.anorix_wanted(gpu) {
            cleaner.start_anorix();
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

    /// Whether Anorix is to be started now: when chosen, or when auto and NVIDIA's is not there to be had.
    fn anorix_wanted(&self, gpu: &Gpu) -> bool {
        match self.choice.when {
            When::Off => false,
            When::On => true,
            When::Auto => gpu.vendor.is_none() || self.failed || !self.wanted,
        }
    }

    fn start_anorix(&mut self) {
        if matches!(self.anorix, AnorixState::Starting(_)) {
            return;
        }
        let mode = self.choice.mode;
        let thread = std::thread::Builder::new().name("specter anorix".into());
        self.anorix = match thread.spawn(move || Anorix::start(mode)) {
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
        let changed = self.choice != choice;
        self.choice = choice;
        if choice.when == When::Off {
            self.anorix = AnorixState::Off;
            return;
        }
        if changed {
            // (chosen anew: let the last try go, and try again)
            if !matches!(self.anorix, AnorixState::Starting(_)) {
                self.anorix = AnorixState::Off;
            }
            if self.anorix_wanted(gpu) && matches!(self.anorix, AnorixState::Off) {
                self.start_anorix();
            }
        }
    }

    /// Whether the next frame goes through Anorix, or through NVIDIA's Ray Reconstruction.
    pub fn anorix(&self) -> bool {
        matches!(self.anorix, AnorixState::On(_)) && self.choice.when != When::Off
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
                    say!("Anorix is ready");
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
        // (where NVIDIA's cannot, or none was asked for: auto takes Anorix)
        let ngx_gave_up = self.failed || !self.wanted;
        if self.choice.when == When::Auto
            && matches!(self.anorix, AnorixState::Off)
            && ngx_gave_up
            && !matches!(self.state, State::Starting(_))
        {
            self.start_anorix();
        }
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

    /// Cleans one picture with Anorix: linear RGBA half floats, `width` by `height`, with `motion` (4 bytes a pixel:
    /// where each moved since the frame before), twice where twice was chosen. The bridge's flag is 1 (its queued
    /// "linear" path, the one that keeps time and composes the network's answer): the helper is started with
    /// `ANORIXNR_LINEAR_CPU_WAIT=1`, so that path waits on the CPU instead of signaling a shared fence through the
    /// driver.
    pub fn anorix_clean(
        &mut self,
        src: &[u8],
        motion: &[u8],
        width: u32,
        height: u32,
    ) -> Result<Vec<u8>, String> {
        let pixels = width as usize * height as usize;
        if self.aux.len() != pixels * 2 {
            self.aux = vec![0u16; pixels * 2];
        }
        let moved = pixels * 4;
        if motion.len() >= moved {
            for (into, pair) in self.aux.iter_mut().zip(motion[..moved].chunks_exact(2)) {
                *into = u16::from_le_bytes([pair[0], pair[1]]);
            }
        } else {
            self.aux.fill(0);
        }
        let passes = if self.choice.twice { 2 } else { 1 };
        let mut front = src.to_vec();
        let mut back = vec![0u8; pixels * 8];
        let mut outcome = Ok(());
        if let AnorixState::On(session) = &mut self.anorix {
            for _ in 0..passes {
                match session.step(&front, &mut back, width, height, &self.aux, 1) {
                    // (0: still loading its network, 1: running; both give back a whole picture)
                    Ok(info) if info.status() <= 1 => std::mem::swap(&mut front, &mut back),
                    Ok(info) => {
                        let words = info.text();
                        let why = if words.is_empty() {
                            format!("its runtime answered {}", info.status())
                        } else {
                            format!("its runtime says: {words}")
                        };
                        outcome = Err(why);
                        break;
                    }
                    Err(error) => {
                        outcome = Err(error);
                        break;
                    }
                }
            }
        } else {
            outcome = Err("it is not ready".into());
        }
        match outcome {
            Ok(()) => Ok(front),
            Err(why) => {
                self.give_up_anorix(&why);
                Err(why)
            }
        }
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
        let sizes = Sizes { from: inputs.color.size, to: inputs.out.size, model: self.model };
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
