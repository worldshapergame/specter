//! Frames made between the game's own by the card makers' Frame Generation, NVIDIA's DLSS or AMD's FSR, for the present
//! thread. They make them from the game's last two frames, so they show moments already past: the present thread shows
//! them first, the game's own frame after them, and turns each to the newest mouse input as it shows it (src/warp.rs).
//! Specter's own way of making frames between needs none of this: the warp carries the last frame on along its motion.

use crate::warp::{self, Img};
use ash::vk;
use specter_core::say;
use specter_core::scene::Camera;
use specter_vendor::fsr;
use specter_vendor::generation::{self, Between, Look};
use specter_vendor::reconstruction::{Card, Image};
use std::thread::JoinHandle;

/// Whose Frame Generation.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Kind {
    /// NVIDIA's DLSS, through NGX: RTX 40 and 50 cards.
    Dlss,
    /// AMD's FSR: any card with Vulkan (FSR 4's on the cards that have it).
    Fsr,
}

impl Kind {
    pub fn name(self) -> &'static str {
        match self {
            Kind::Dlss => "NVIDIA DLSS Frame Generation",
            Kind::Fsr => "AMD FSR Frame Generation",
        }
    }

    fn short(self) -> &'static str {
        match self {
            Kind::Dlss => "DLSS",
            Kind::Fsr => "FSR",
        }
    }
}

enum Session {
    Dlss(generation::Session),
    Fsr(fsr::Session),
}

impl Session {
    fn start(kind: Kind, card: &Card) -> Result<Session, String> {
        match kind {
            Kind::Dlss => generation::Session::start(card).map(Session::Dlss),
            Kind::Fsr => fsr::Session::start(card).map(Session::Fsr),
        }
    }

    fn most(&self) -> u32 {
        match self {
            Session::Dlss(session) => session.most(),
            Session::Fsr(session) => session.most(),
        }
    }
}

enum Feature {
    Dlss(generation::Feature),
    Fsr(fsr::Feature),
}

/// What a feature is made for: the screen's size and format, the traced size, and whether Specter's picture without the
/// game's panels is given.
#[derive(Clone, Copy, PartialEq, Eq)]
struct For {
    extent: vk::Extent2D,
    format: vk::Format,
    traced: [u32; 2],
    scene: bool,
}

enum State {
    /// Not started: not wanted yet, or not there on this device.
    Off,
    Starting(JoinHandle<Result<Session, String>>),
    On(Session),
}

/// What the game's newest frame is made of, for making frames before it.
pub(crate) struct Newest {
    /// The game's frame as it would be shown, and its format and size.
    pub frame: (vk::Image, vk::ImageView),
    pub format: vk::Format,
    pub extent: vk::Extent2D,
    /// Specter's picture in it, its motion and depth (the presenter's kept copies, in the general layout).
    pub picture: (vk::Image, vk::ImageView),
    pub motion: (vk::Image, vk::ImageView),
    pub depth: (vk::Image, vk::ImageView),
    pub shown: [u32; 2],
    pub traced: [u32; 2],
    pub camera: Camera,
    pub before: Option<Camera>,
    /// The renderer's number of it: frames that do not follow each other start it anew.
    pub number: u32,
    /// How far apart the game's frames come, in seconds.
    pub interval: f64,
}

/// Images the frames made after one of the game's are written in.
struct Set {
    images: Vec<Img>,
    extent: vk::Extent2D,
    format: vk::Format,
}

/// One card maker's Frame Generation, started where it is wanted.
pub(crate) struct Maker {
    kind: Kind,
    // (in this order they go: what was made with a session before the session)
    feature: Option<(For, Feature)>,
    state: State,
    /// Two sets, by turns: one is shown while the next is made.
    sets: [Option<Set>; 2],
    turn: usize,
    /// The number of the game's frame frames were last made before.
    last: u32,
    /// Why it does not run, where it cannot.
    failed: Option<String>,
}

/// Formats it writes into: those of the screen that can be written by a kernel.
fn writable(format: vk::Format) -> bool {
    matches!(
        format,
        vk::Format::R8G8B8A8_UNORM
            | vk::Format::B8G8R8A8_UNORM
            | vk::Format::A2B10G10R10_UNORM_PACK32
            | vk::Format::R16G16B16A16_SFLOAT
    )
}

const COLOR: vk::ImageSubresourceRange = vk::ImageSubresourceRange {
    aspect_mask: vk::ImageAspectFlags::COLOR,
    base_mip_level: 0,
    level_count: 1,
    base_array_layer: 0,
    layer_count: 1,
};

impl Maker {
    pub fn new(kind: Kind) -> Self {
        Maker {
            kind,
            feature: None,
            state: State::Off,
            sets: [None, None],
            turn: 0,
            last: 0,
            failed: None,
        }
    }

    /// Starts it on a thread of its own (NGX takes seconds), where it is wanted, can be, and is not yet; `card` is
    /// `None` where the device was not made as it needs.
    pub fn want(&mut self, card: Option<Card>) {
        if !matches!(self.state, State::Off) || self.failed.is_some() {
            return;
        }
        let Some(card) = card else {
            self.failed = Some(match self.kind {
                Kind::Dlss => "the card has no NVIDIA NGX".into(),
                Kind::Fsr => "the device is not one it can use".into(),
            });
            return;
        };
        let kind = self.kind;
        let thread = std::thread::Builder::new().name("specter frame generation".into());
        match thread.spawn(move || Session::start(kind, &card)) {
            Ok(thread) => self.state = State::Starting(thread),
            Err(error) => self.failed = Some(error.to_string()),
        }
    }

    /// How many frames it can make between two of the game's now: 0 while it starts, or where it cannot.
    pub fn ready(&mut self) -> u32 {
        if let State::Starting(thread) = &self.state
            && thread.is_finished()
            && let State::Starting(thread) = std::mem::replace(&mut self.state, State::Off)
        {
            match thread.join() {
                Ok(Ok(session)) => {
                    say!(
                        "{} is ready: up to {} frames between two",
                        self.kind.name(),
                        session.most()
                    );
                    self.state = State::On(session);
                }
                Ok(Err(error)) => self.fail(&error),
                Err(_) => self.fail("its start broke"),
            }
        }
        match &self.state {
            State::On(session) if self.failed.is_none() => session.most().min(3),
            _ => 0,
        }
    }

    /// Why it does not run, where it cannot.
    pub fn why_not(&self) -> Option<&str> {
        self.failed.as_deref()
    }

    /// Whether it can make frames of the screen's format.
    pub fn fits(format: vk::Format) -> bool {
        writable(format)
    }

    fn fail(&mut self, why: &str) {
        say!("no {}: {why}", self.kind.name());
        self.failed = Some(why.into());
    }

    /// Its short name and why it does not run, for the menu.
    pub fn why_not_text(&self) -> Option<String> {
        self.why_not().map(|why| format!("no {}: {why}", self.kind.short()))
    }

    /// Records the making of `count` frames between the game's frame before and `newest`, into images it gives back
    /// (they and the game's frame are left in the layout for presenting, the kept images in the general one).
    ///
    /// # Safety
    /// `commands` is recording and runs on `queue`'s queue after what the game drew; the images are live until the card
    /// has run them; `idle` waits until the queue is done with all handed in before.
    pub unsafe fn record(
        &mut self,
        device: &ash::Device,
        memory: &vk::PhysicalDeviceMemoryProperties,
        commands: vk::CommandBuffer,
        newest: &Newest,
        count: u32,
        idle: &dyn Fn(),
    ) -> Result<Vec<(vk::Image, vk::ImageView)>, String> {
        let State::On(session) = &self.state else { return Err("not ready".into()) };
        if !writable(newest.format) {
            return Err(format!("the screen's format {:?} is not one it writes", newest.format));
        }
        let extent = newest.extent;
        let count = count.clamp(1, session.most().clamp(1, 3));
        // SAFETY: by the caller's word; what is let go of here the card is done with (`idle`).
        unsafe {
            // The images, as large as the screen's frames: made anew where the size, format or count changed
            let at = self.turn % 2;
            self.turn += 1;
            let fits = self.sets[at].as_ref().is_some_and(|set| {
                set.extent == extent
                    && set.format == newest.format
                    && set.images.len() >= count as usize
            });
            if !fits {
                idle();
                if let Some(old) = self.sets[at].take() {
                    for image in old.images {
                        image.free(device);
                    }
                }
                let usage = vk::ImageUsageFlags::STORAGE
                    | vk::ImageUsageFlags::SAMPLED
                    | vk::ImageUsageFlags::TRANSFER_SRC;
                let mut images = Vec::new();
                for _ in 0..3 {
                    match warp::image(device, memory, &[], (extent, newest.format), usage) {
                        Ok(image) => images.push(image),
                        Err(error) => {
                            for image in images {
                                image.free(device);
                            }
                            return Err(format!("no images for it ({error})"));
                        }
                    }
                }
                self.sets[at] = Some(Set { images, extent, format: newest.format });
            }
            let Some(set) = &self.sets[at] else { unreachable!() };
            let outputs: Vec<_> = set.images[..count as usize]
                .iter()
                .map(|image| (image.image, image.view))
                .collect();

            // Into the layouts it reads and writes in
            let barrier = |image, old, new| {
                vk::ImageMemoryBarrier::default()
                    .old_layout(old)
                    .new_layout(new)
                    .src_access_mask(vk::AccessFlags::MEMORY_WRITE)
                    .dst_access_mask(vk::AccessFlags::MEMORY_READ | vk::AccessFlags::MEMORY_WRITE)
                    .src_queue_family_index(vk::QUEUE_FAMILY_IGNORED)
                    .dst_queue_family_index(vk::QUEUE_FAMILY_IGNORED)
                    .image(image)
                    .subresource_range(COLOR)
            };
            let (present, general, read) = (
                vk::ImageLayout::PRESENT_SRC_KHR,
                vk::ImageLayout::GENERAL,
                vk::ImageLayout::SHADER_READ_ONLY_OPTIMAL,
            );
            let kept = [newest.picture.0, newest.motion.0, newest.depth.0];
            let mut before = vec![barrier(newest.frame.0, present, read)];
            before.extend(kept.map(|image| barrier(image, general, read)));
            before.extend(
                outputs
                    .iter()
                    .map(|&(image, _)| barrier(image, vk::ImageLayout::UNDEFINED, general)),
            );
            let all = vk::PipelineStageFlags::ALL_COMMANDS;
            let flags = vk::DependencyFlags::empty();
            device.cmd_pipeline_barrier(commands, all, all, flags, &[], &[], &before);

            // It, made for the screen's size where it is not yet
            let screen = [extent.width, extent.height];
            // (Specter's picture is the frame without the game's panels only where it is as large)
            let with_scene = newest.shown == screen;
            let wanted =
                For { extent, format: newest.format, traced: newest.traced, scene: with_scene };
            let mut reset = newest.number != self.last.wrapping_add(1) || newest.before.is_none();
            if self.feature.as_ref().is_none_or(|(made, _)| *made != wanted) {
                if self.feature.is_some() {
                    idle();
                    self.feature = None;
                }
                let made = match session {
                    Session::Dlss(session) => {
                        session.make(commands, screen, newest.format).map(Feature::Dlss)
                    }
                    Session::Fsr(session) => {
                        let scene = if with_scene {
                            vk::Format::R8G8B8A8_UNORM
                        } else {
                            vk::Format::UNDEFINED
                        };
                        session.make(screen, newest.traced, newest.format, scene).map(Feature::Fsr)
                    }
                };
                match made {
                    Ok(feature) => {
                        let name = self.kind.name();
                        say!("{name} for {}x{} {:?}", extent.width, extent.height, newest.format);
                        self.feature = Some((wanted, feature));
                        reset = true;
                    }
                    Err(error) => {
                        let why = format!("none for {}x{} ({error})", extent.width, extent.height);
                        self.fail(&why);
                        // (the layouts as they were, for what is recorded after)
                        let back: Vec<_> = before
                            .iter()
                            .map(|b| barrier(b.image, b.new_layout, b.old_layout))
                            .collect();
                        device.cmd_pipeline_barrier(commands, all, all, flags, &[], &[], &back);
                        return Err(why);
                    }
                }
            }
            self.last = newest.number;
            let Some((_, feature)) = &mut self.feature else { unreachable!() };
            let image =
                |(image, view): (vk::Image, vk::ImageView), format, [width, height]: [u32; 2]| {
                    Image { image, view, format, size: [width, height] }
                };
            let look = Look::of(&newest.camera, &newest.before.unwrap_or(newest.camera))
                .unwrap_or_default();
            let scene = match with_scene {
                true => image(newest.picture, vk::Format::R8G8B8A8_UNORM, newest.shown),
                false => {
                    image((vk::Image::null(), vk::ImageView::null()), vk::Format::UNDEFINED, [0, 0])
                }
            };
            let mut failed = None;
            for (index, &out) in outputs.iter().enumerate() {
                let between = Between {
                    frame: image(newest.frame, newest.format, screen),
                    scene,
                    depth: image(newest.depth, vk::Format::R32_SFLOAT, newest.traced),
                    motion: image(newest.motion, vk::Format::R16G16_SFLOAT, newest.traced),
                    out: image(out, newest.format, screen),
                    look,
                    count,
                    index: index as u32 + 1,
                    reset: reset.into(),
                };
                let ran = match feature {
                    Feature::Dlss(feature) => feature.run(commands, &between),
                    Feature::Fsr(feature) => {
                        feature.run(commands, &between, (newest.interval * 1000.0) as f32)
                    }
                };
                if let Err(error) = ran {
                    failed = Some(error);
                    break;
                }
            }

            // Back: the game's frame and those made to be shown, the kept ones to the general layout
            let mut after = vec![barrier(newest.frame.0, read, present)];
            after.extend(kept.map(|image| barrier(image, read, general)));
            after.extend(outputs.iter().map(|&(image, _)| barrier(image, general, present)));
            device.cmd_pipeline_barrier(commands, all, all, flags, &[], &[], &after);
            match failed {
                Some(error) => {
                    self.fail(&error);
                    Err(error)
                }
                None => Ok(outputs),
            }
        }
    }

    /// Lets go of all of it.
    ///
    /// # Safety
    /// The card is done with everything recorded with it.
    pub unsafe fn free(&mut self, device: &ash::Device) {
        self.feature = None;
        for set in self.sets.iter_mut().filter_map(Option::take) {
            for image in set.images {
                // SAFETY: by the caller's word.
                unsafe { image.free(device) };
            }
        }
        self.state = State::Off;
    }
}
