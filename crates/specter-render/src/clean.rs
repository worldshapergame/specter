//! The network that makes a full picture without noise out of the traced one, once it is ready to.

use crate::gpu::{Gpu, Image};
use crate::renderer::SLOTS;
use ash::vk;
use specter_core::say;
use specter_vendor::reconstruction::{self as vendor, Feature, Inputs, Model, Session, Sizes};
use std::thread::JoinHandle;

enum State {
    /// There is none, or none is wanted.
    Off,
    Starting(JoinHandle<Result<Session, String>>),
    On(Session),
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
}

impl Cleaner {
    /// Starts it on a thread of its own: it takes seconds.
    pub fn new(gpu: &Gpu, model: Option<Model>) -> Self {
        let state = match model {
            Some(_) => Self::start(gpu),
            None => State::Off,
        };
        let wanted = model.is_some();
        let model = model.unwrap_or(Model::Usual);
        Cleaner { feature: None, old: Vec::new(), state, model, failed: false, wanted }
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

    /// Another model from the next frame on, or none: a session once started is kept, for being chosen again.
    pub fn choose(&mut self, gpu: &Gpu, model: Option<Model>) {
        self.wanted = model.is_some();
        if let Some(model) = model {
            // (the feature is made anew for it when its sizes are next asked for)
            self.model = model;
            if matches!(self.state, State::Off) && !self.failed {
                self.state = Self::start(gpu);
            }
        }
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
                Ok(Err(error)) => say!("no Ray Reconstruction: {error}"),
                Err(_) => say!("no Ray Reconstruction: its start broke"),
            }
        }
        matches!(self.state, State::On(_)) && !self.failed && self.wanted
    }

    /// Waits for it to be ready, or not to be.
    pub fn settle(&mut self) -> bool {
        while matches!(self.state, State::Starting(_)) && !self.ready() {
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        self.ready()
    }

    /// Lets go of what no frame uses any more. `frame` is the one about to be recorded.
    pub fn tidy(&mut self, frame: u32) {
        self.old.retain(|(last, _)| frame.wrapping_sub(*last) <= SLOTS as u32);
    }

    /// Records the cleaning of `inputs`, which need not say whether it is the first frame of its size. Nothing is bound
    /// afterwards that was before. False where it cannot be done, now or ever again.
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
