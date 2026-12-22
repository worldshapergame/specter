//! Everything the menu can change, in one table. A knob is known by the name of the environment variable that sets it
//! too, so a test run and the menu say the same thing in the same words. A knob that is not set has no value at all:
//! whoever reads it then does as it always did.

/// Upper stop shared by the menu, preset reader and runtime.
pub const MAX_NEURAL_PASSES: u32 = 16;

/// Snap Anorix to one stop per 16-pixel tile along the longer axis. The
/// last stop uses the native path, where the runtime aligns its own input.
/// Return a stable settings ratio plus the exact network dimensions for the UI.
pub fn anorix_grid(shown: [u32; 2], scale: f32) -> (f32, [u32; 2]) {
    if !shown.iter().all(|&n| (16..=65535).contains(&n)) {
        return (1.0, shown);
    }
    let long = shown[0].max(shown[1]);
    let tiles = |ratio: f32| ((long as f32 * ratio / 16.0).round() as u32).max(1);
    let step = tiles(scale.clamp(0.25, 1.0));
    if step >= long / 16 {
        return (1.0, shown.map(|n| n / 16 * 16));
    }
    // Prefer a whole percentage when it selects this tile, including the
    // existing 25%, 33% and 50% presets. Wider displays need fractional stops.
    let center = (step * 16) as f32 / long as f32;
    let percent = ((center * 100.0).round() / 100.0).clamp(0.25, 1.0);
    let ratio = if tiles(percent) == step { percent } else { center };
    let grid = shown.map(|n| ((n as f32 * ratio / 16.0).round() as u32).clamp(1, n / 16) * 16);
    (ratio, grid)
}

/// When a change is seen.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Effect {
    /// From the next frame.
    Now,
    /// When the next map is loaded.
    NextMap,
    /// When the game starts again.
    Restart,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Kind {
    /// On or off. What each of the two is written as; `None`: not set.
    Toggle { on: Option<&'static str>, off: Option<&'static str> },
    /// A number. The handle goes over `slider`; a typed one may be anything within `limits`.
    Number {
        slider: (f32, f32),
        limits: (f32, f32),
        /// Steps on the slider are even on the logarithm.
        log: bool,
        unit: &'static str,
        /// What not setting it means, where that is something else than a number: the eye's own exposure, say.
        unset: Option<&'static str>,
    },
    /// One of a few; `None` as a value: not set.
    Choice(&'static [(Option<&'static str>, &'static str)]),
    /// A word or a path.
    Text,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Knob {
    /// Also the environment variable that sets it, which wins over the menu.
    pub name: &'static str,
    pub label: &'static str,
    pub section: &'static str,
    pub kind: Kind,
    /// What a number is where it is not set, for the slider; the one who reads the knob decides it.
    pub usual: f32,
    pub effect: Effect,
    /// One sentence for the tooltip.
    pub help: &'static str,
}

/// Why a value is not taken.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Refusal(pub String);

impl Knob {
    /// The value as it is to be kept, or why it cannot be.
    pub fn accept(&self, value: &str) -> Result<String, Refusal> {
        self.fit(value).map(|(kept, _)| kept)
    }

    /// As `accept`, but any number is taken: one past what makes a difference comes to the nearest that does, with a
    /// word on that for the player.
    pub fn fit(&self, value: &str) -> Result<(String, Option<String>), Refusal> {
        let value = value.trim();
        let kept = match self.kind {
            Kind::Toggle { on, off } => {
                let known = [on, off].into_iter().flatten().any(|word| word == value);
                if known {
                    value.to_owned()
                } else {
                    return Err(Refusal(format!("{} takes on or off", self.label)));
                }
            }
            Kind::Number { limits: (least, most), .. } => {
                let number = value.parse::<f32>().ok().filter(|number| number.is_finite());
                let Some(number) = number else {
                    return Err(Refusal(format!("{} takes a number", self.label)));
                };
                let number = if self.name == "SPECTER_ANORIX_STACK" { number.round() } else { number };
                let (end, limit) = match number {
                    _ if number < least => ("minimum", least),
                    _ if number > most => ("maximum", most),
                    _ => return Ok((number.to_string(), None)),
                };
                let bound = if matches!(self.kind, Kind::Number { unit: "%", .. }) {
                    format!("{}%", short(limit * 100.0))
                } else {
                    short(limit)
                };
                let said = format!("This value doesn't do anything, the {end} is {bound}");
                return Ok((limit.to_string(), Some(said)));
            }
            Kind::Choice(choices) => {
                if choices.iter().any(|(word, _)| *word == Some(value)) {
                    value.to_owned()
                } else {
                    let words: Vec<_> = choices.iter().map(|(_, label)| *label).collect();
                    return Err(Refusal(format!("{} takes {}", self.label, words.join(", "))));
                }
            }
            Kind::Text if value.contains(['\n', '\r']) => {
                return Err(Refusal(format!("{} takes one line", self.label)));
            }
            Kind::Text => value.to_owned(),
        };
        Ok((kept, None))
    }

    /// The nearest number to this that makes a difference; `None` for what is no number, or no knob that has one.
    pub fn nearest(&self, number: f32) -> Option<f32> {
        match self.kind {
            Kind::Number { limits: (least, most), .. } if number.is_finite() => {
                Some(number.clamp(least, most))
            }
            _ => None,
        }
    }

    /// Whether a toggle with this value (`None`: not set) is on. One that is on where it is not set is on with any value
    /// but the one that turns it off: `SPECTER_NET` may name a file of its own.
    pub fn is_on(&self, value: Option<&str>) -> bool {
        match self.kind {
            Kind::Toggle { on: Some(_), off: Some(_) } if value.is_none() => self.usual != 0.0,
            Kind::Toggle { on: None, off } => value != off,
            Kind::Toggle { on, .. } => value == on,
            _ => false,
        }
    }
}

/// A number as short as it can be said, to four figures: as a decimal from 0.0001 to below a million, else with
/// its power of ten.
pub fn short(number: f32) -> String {
    if number == 0.0 || !number.is_finite() {
        return format!("{number}");
    }
    let power = number.abs().log10().floor() as i32;
    let trim = |text: String| {
        if text.contains('.') {
            text.trim_end_matches('0').trim_end_matches('.').to_owned()
        } else {
            text
        }
    };
    if (-4..6).contains(&power) {
        let places = (3 - power).max(0) as usize;
        trim(format!("{number:.places$}"))
    } else {
        let text = format!("{number:.3e}");
        let (figures, power) = text.split_once('e').unwrap_or((&text, "0"));
        format!("{}e{power}", trim(figures.to_owned()))
    }
}

const OFF: Option<&str> = Some("off");

/// Seconds the eye takes: in less, all of it is done within the frame; and no game lasts longer.
const SOONEST: f32 = 0.001;
const LONGEST: f32 = 86_400.0;

/// The knobs, section by section, in the order the menu shows them.
pub static KNOBS: &[Knob] = &[
    Knob {
        name: "SPECTER_AUDIO", label: "Traced sound", section: "Sound",
        kind: Kind::Toggle { on: None, off: OFF }, usual: 1.0, effect: Effect::Now,
        help: "Trace positional sound through the scene. Off returns new sounds to the game's mixer.",
    },
    Knob {
        name: "SPECTER_SEE_SOUND", label: "See sound", section: "Sound",
        kind: Kind::Toggle { on: Some("on"), off: None }, usual: 0.0, effect: Effect::Now,
        help: "Show traced sound in the world. Warm waves are low notes, cool waves are high. Light marks show echoes and paths around edges.",
    },
    Knob {
        name: "SPECTER_AUDIO_GAIN", label: "Sound level", section: "Sound",
        kind: Kind::Number { slider: (0.0, 2.0), limits: (0.0, 2.0), log: false, unit: "", unset: None },
        usual: 1.0, effect: Effect::Now,
        help: "Level of traced sounds relative to the game's master volume.",
    },
    Knob {
        name: "SPECTER_AUDIO_ECHO", label: "Reflections and reverb", section: "Sound",
        kind: Kind::Toggle { on: None, off: OFF }, usual: 1.0, effect: Effect::Now,
        help: "Trace reflected sound paths and calculate the room's decay.",
    },
    Knob {
        name: "SPECTER_AUDIO_WAVES", label: "Diffraction", section: "Sound",
        kind: Kind::Toggle { on: None, off: OFF }, usual: 1.0, effect: Effect::Now,
        help: "Model waves around nearby obstacles and sound passing around edges.",
    },
    Knob {
        name: "SPECTER_AUDIO_BINAURAL", label: "Binaural hearing", section: "Sound",
        kind: Kind::Toggle { on: None, off: OFF }, usual: 1.0, effect: Effect::Now,
        help: "For headphones. Model the delay and acoustic shadow between ears. Off uses stereo panning.",
    },
    Knob {
        name: "SPECTER_FLYBY", label: "Air fly-bys", section: "Sound",
        kind: Kind::Toggle { on: None, off: OFF }, usual: 1.0, effect: Effect::Now,
        help: "Synthesize air noise from nearby moving and spinning objects.",
    },
    Knob {
        name: "SPECTER_FLYBY_CAP", label: "Individual fly-bys", section: "Sound",
        kind: Kind::Number { slider: (1.0, 64.0), limits: (1.0, 64.0), log: false, unit: "", unset: None },
        usual: 64.0, effect: Effect::Now,
        help: "Maximum individual air sounds. Further sources share a directional noise bed.",
    },
    Knob {
        name: "SPECTER_AUDIO_HZ", label: "Path updates", section: "Sound",
        kind: Kind::Number { slider: (30.0, 60.0), limits: (30.0, 60.0), log: false, unit: " Hz", unset: None },
        usual: 60.0, effect: Effect::Now,
        help: "How frequently moving sound paths are checked. Playback always runs at 48 kHz.",
    },
    Knob {
        name: "SPECTER_ON",
        label: "Specter",
        section: "Specter",
        kind: Kind::Toggle { on: None, off: OFF },
        usual: 1.0,
        effect: Effect::Now,
        help: "Off shows the game's own picture, to compare.",
    },
    // The menu's own glass, read by the menu alone
    Knob {
        name: "SPECTER_MENU_LOOK",
        label: "Menu look",
        section: "Specter",
        kind: Kind::Choice(&[
            (Some("plain"), "plain"),
            (Some("liquid"), "liquid"),
            (Some("caustics"), "caustics"),
        ]),
        usual: 0.0,
        effect: Effect::Now,
        help: "Liquid: glass with a rainbow film that flows; caustics: the game's own light gathered by rippling \
               glass, stirred by the pointer; plain: frosted glass that tilts towards the pointer.",
    },
    // The picture
    Knob {
        name: "SPECTER_MODEL",
        label: "Ray Reconstruction",
        section: "Picture",
        kind: Kind::Choice(&[
            (None, "NVIDIA's choice"),
            (Some("d"), "model D"),
            (Some("e"), "model E"),
            (Some("f"), "model F"),
            (OFF, "off"),
        ]),
        usual: 0.0,
        effect: Effect::Now,
        help: "The network that cleans the traced picture; off shows it as it is traced.",
    },
    Knob {
        name: "SPECTER_ANORIX",
        label: "Neural renderer",
        section: "Neural renderer",
        kind: Kind::Toggle { on: Some("on"), off: OFF },
        usual: 1.0,
        effect: Effect::Now,
        help: "Run the neural renderer after reconstruction. Switching it off leaves NVIDIA Ray Reconstruction unchanged.",
    },
    Knob {
        name: "SPECTER_ANORIX_STACK",
        label: "Passes",
        section: "Neural renderer",
        kind: Kind::Number {
            slider: (0.0, MAX_NEURAL_PASSES as f32),
            limits: (0.0, MAX_NEURAL_PASSES as f32),
            log: false,
            unit: "",
            unset: None,
        },
        usual: 2.0,
        effect: Effect::Now,
        help: "0 turns neural rendering off. Each whole step adds one pass over the same frame. Default 2. Higher counts cost more time.",
    },
    Knob {
        name: "SPECTER_ANORIX_SCALE",
        label: "Resolution",
        section: "Neural renderer",
        kind: Kind::Number {
            slider: (0.25, 1.0),
            limits: (0.25, 1.0),
            log: false,
            unit: "%",
            unset: None,
        },
        usual: 1.0,
        effect: Effect::Restart,
        help: "Resolution of neural detail after reconstruction. Fast screen-space paths cap it at 33%. Steps use whole tiles. Restart to apply.",
    },
    Knob {
        name: "SPECTER_ANORIX_DETAIL",
        label: "Detail",
        section: "Neural renderer",
        kind: Kind::Number {
            slider: (0.0, 1.0),
            limits: (0.0, 1.0),
            log: false,
            unit: "",
            unset: None,
        },
        usual: 1.0,
        effect: Effect::Now,
        help: "Control how much detail the neural renderer adds. At zero you see the traced detail alone.",
    },
    Knob {
        name: "SPECTER_ANORIX_COLOUR",
        label: "Colour",
        section: "Neural renderer",
        kind: Kind::Number {
            slider: (0.0, 2.0),
            limits: (0.0, 3.0),
            log: false,
            unit: "times",
            unset: None,
        },
        usual: 1.0,
        effect: Effect::Now,
        help: "Zero preserves the traced hue. One uses the neural renderer's colours. Higher values increase saturation.",
    },
    Knob {
        name: "SPECTER_ANORIX_MODE",
        label: "Mode",
        section: "Neural renderer",
        kind: Kind::Number {
            slider: (1.0, 8.0),
            limits: (1.0, 8.0),
            log: false,
            unit: "",
            unset: None,
        },
        usual: 1.0,
        effect: Effect::Now,
        help: "Select a neural renderer mode from 1 to 8. The default is 1.",
    },
    Knob {
        name: "SPECTER_SCALE",
        label: "Traced size",
        section: "Picture",
        kind: Kind::Number {
            slider: (0.33, 1.0),
            limits: (0.33, 1.0),
            log: false,
            unit: "of the screen",
            unset: None,
        },
        usual: 0.5,
        effect: Effect::Now,
        help: "Resolution relative to output. Screen-space paths on fast cap this at 44%. Smaller grids require Ray Reconstruction.",
    },
    Knob {
        name: "SPECTER_SHARP",
        label: "Texture sharpness",
        section: "Picture",
        kind: Kind::Number {
            slider: (0.1, 2.0),
            // (from nothing at all: then only the finest of a texture is seen)
            limits: (0.0, 100.0),
            log: true,
            unit: "pixel",
            unset: None,
        },
        usual: 0.0,
        effect: Effect::Now,
        help: "How much of a pixel sees a texture at once: the less, the sharper, and the more it shimmers.",
    },
    Knob {
        name: "SPECTER_SCREEN",
        label: "Screen white",
        section: "Picture",
        kind: Kind::Number {
            slider: (80.0, 500.0),
            limits: (10.0, 4000.0),
            log: true,
            unit: "cd/m²",
            unset: None,
        },
        usual: 200.0,
        effect: Effect::Now,
        help: "How bright the screen's white is, in candela per square meter: colours are shown as they look in the light at that.",
    },
    Knob {
        name: "SPECTER_ROOM",
        label: "Room light",
        section: "Picture",
        kind: Kind::Choice(&[
            (None, "dark"),
            (Some("dim"), "dim"),
            (Some("average"), "as bright as the screen"),
        ]),
        usual: 0.0,
        effect: Effect::Now,
        help: "The light around the screen: the darker, the more contrast a picture needs to look as the world does.",
    },
    Knob {
        name: "SPECTER_TONEMAP",
        label: "Tonemapping",
        section: "Picture",
        kind: Kind::Toggle { on: None, off: OFF },
        usual: 1.0,
        effect: Effect::Now,
        help: "On: light is fitted to the screen as it would look to the eye. Off: linear light is shown directly, times the exposure, and what is brighter than white is cut off.",
    },
    Knob {
        name: "SPECTER_SATURATION",
        label: "Tonemap saturation",
        section: "Picture",
        kind: Kind::Number {
            slider: (0.0, 1.5),
            limits: (0.0, 1.5),
            log: false,
            unit: "times",
            unset: None,
        },
        usual: 1.0,
        effect: Effect::Now,
        help: "With tonemapping, 1 uses CAM16 colour appearance. Lower values mute colours, higher values boost them.",
    },
    Knob {
        name: "SPECTER_NIGHT_COLOUR",
        label: "Night colour",
        section: "Picture",
        kind: Kind::Number {
            slider: (0.0, 1.0),
            limits: (0.0, 1.0),
            log: false,
            unit: "",
            unset: None,
        },
        usual: 0.35,
        effect: Effect::Now,
        help: "Colour retained as the eye adapts to darkness. Zero follows the eye model, one keeps daylight colour. Daylight is unchanged.",
    },
    Knob {
        name: "SPECTER_SHARPEN",
        label: "Adaptive sharpening",
        section: "Picture",
        kind: Kind::Toggle { on: None, off: OFF },
        usual: 1.0,
        effect: Effect::Now,
        help: "Off disables display and texture sharpening. Neural detail and pass count are independent.",
    },
    Knob {
        name: "SPECTER_SHARPNESS",
        label: "Sharpness",
        section: "Picture",
        kind: Kind::Number {
            slider: (0.0, 1.0), limits: (0.0, 1.0), log: false, unit: "", unset: None,
        },
        usual: 0.6,
        effect: Effect::Now,
        help: "Amount of local edge contrast. Lower it if fine lines look too strong.",
    },
    Knob {
        name: "SPECTER_LUT",
        label: "Colour tables (LUT)",
        section: "Picture",
        kind: Kind::Toggle { on: None, off: OFF },
        usual: 1.0,
        effect: Effect::Now,
        help: "Use your display tables with gentle midtone colour contrast and a smooth gamut limit. Off uses plain sRGB clipping.",
    },
    Knob {
        name: "SPECTER_EXPOSURE",
        label: "Exposure",
        section: "Picture",
        kind: Kind::Number {
            slider: (1e-6, 10.0),
            limits: (1e-12, 1e12),
            log: true,
            unit: "times",
            unset: Some("as the eye adapts"),
        },
        usual: 1.0 / 192.0,
        effect: Effect::Now,
        help: "What light is multiplied by to be shown, 1 being white; not set, the eye gets used to each place.",
    },
    Knob {
        name: "SPECTER_JITTER",
        label: "Jitter uncleaned",
        section: "Picture",
        kind: Kind::Toggle { on: Some("1"), off: None },
        usual: 0.0,
        effect: Effect::Now,
        help: "Moves each picture by part of a pixel even when it is not cleaned, for adding many up.",
    },
    // The frames shown
    Knob {
        name: "SPECTER_VSYNC",
        label: "Vertical sync",
        section: "Frames",
        kind: Kind::Toggle { on: None, off: OFF },
        usual: 1.0,
        effect: Effect::Now,
        help: "Each frame waits for the screen to be ready for it, so none is torn; off shows each as soon as it is done.",
    },
    Knob {
        name: "SPECTER_FRAMECAP",
        label: "Frame cap",
        section: "Frames",
        kind: Kind::Toggle { on: None, off: OFF },
        usual: 1.0,
        effect: Effect::Now,
        help: "No more frames are shown each second than the cap, so the card makes none that are never seen.",
    },
    Knob {
        name: "SPECTER_CAP_RATE",
        label: "Cap",
        section: "Frames",
        kind: Kind::Number {
            slider: (30.0, 360.0),
            limits: (1.0, 1000.0),
            log: true,
            unit: "frames a second",
            unset: Some("the screen's rate"),
        },
        usual: 60.0,
        effect: Effect::Now,
        help: "How many frames a second are shown at most; not set, as many as the screen shows.",
    },
    Knob {
        name: "SPECTER_LOW_LATENCY",
        label: "Low latency",
        section: "Frames",
        kind: Kind::Toggle { on: None, off: OFF },
        usual: 1.0,
        effect: Effect::Now,
        help: "Each frame starts as late as it is still done in time (NVIDIA Reflex, AMD Anti-Lag 2), so it shows the newest input.",
    },
    Knob {
        name: "SPECTER_WARP",
        label: "Frame warp",
        section: "Frames",
        kind: Kind::Toggle { on: Some("on"), off: None },
        usual: 0.0,
        effect: Effect::Now,
        help: "Each frame is turned to where the mouse points just before it is shown, so turning answers sooner.",
    },
    Knob {
        name: "SPECTER_FRAMEGEN",
        label: "Frame generation",
        section: "Frames",
        kind: Kind::Choice(&[
            (None, "auto: fill to the cap"),
            (OFF, "off"),
            (Some("2x"), "2x"),
            (Some("3x"), "3x"),
            (Some("4x"), "4x"),
        ]),
        usual: 0.0,
        effect: Effect::Now,
        help: "Frames made between the game's own; auto makes only as many as reach the cap, and none while the game does.",
    },
    Knob {
        name: "SPECTER_FRAMEGEN_BY",
        label: "Frames made by",
        section: "Frames",
        kind: Kind::Choice(&[
            (None, "auto"),
            (Some("dlss"), "NVIDIA DLSS"),
            (Some("fsr"), "AMD FSR"),
            (Some("specter"), "Specter's own"),
        ]),
        usual: 0.0,
        effect: Effect::Now,
        help: "Who makes the frames between: auto takes DLSS where the card has it, else FSR, else Specter's own.",
    },
    Knob {
        name: "SPECTER_PRESENT",
        label: "Specter presents",
        section: "Frames",
        kind: Kind::Toggle { on: None, off: OFF },
        usual: 1.0,
        effect: Effect::Restart,
        help: "Specter shows the frames itself, which the warp and frame generation need; off leaves it to DXVK.",
    },
    // The light
    Knob {
        name: "SPECTER_PATH_TRACING",
        label: "Path tracing",
        section: "Light",
        kind: Kind::Toggle { on: None, off: OFF },
        usual: 1.0,
        effect: Effect::Now,
        help: "Trace indirect light bouncing between surfaces. Off keeps direct light, sky, shadows, reflections and bent light. The slow reference requires path tracing.",
    },
    Knob {
        name: "SPECTER_SCREEN_PATHS",
        label: "Screen-space paths",
        section: "Light",
        kind: Kind::Toggle { on: Some("on"), off: None },
        usual: 0.0,
        effect: Effect::Now,
        help: "Trace lighting, shadows and caustics on visible surfaces. Light paths outside the view are lost. Fast size uses smaller internal grids. Live light only.",
    },
    Knob {
        name: "SPECTER_SCREEN_SIZE",
        label: "Screen-space size",
        section: "Light",
        kind: Kind::Choice(&[(None, "fast"), (Some("custom"), "as set")]),
        usual: 0.0,
        effect: Effect::Now,
        help: "For screen-space paths, fast caps tracing at 44% with RR and neural detail at 33%. Output stays full size. As set uses your two resolution sliders.",
    },
    Knob {
        name: "SPECTER_WORLD_SUN_SHADOWS",
        label: "World-space sun shadows",
        section: "Light",
        kind: Kind::Toggle { on: None, off: OFF },
        usual: 1.0,
        effect: Effect::Now,
        help: "Trace sunlight against scene geometry even with screen-space paths. Off allows visible triangles to block sunlight early. Full world tracing is unchanged.",
    },
    Knob {
        name: "SPECTER_SCREEN_REFLECTIONS",
        label: "Screen-space reflections",
        section: "Light",
        kind: Kind::Toggle { on: Some("on"), off: None },
        usual: 0.0,
        effect: Effect::Now,
        help: "Use visible surfaces for reflections too. Leave off for complete mirrors and objects behind you. Live light only.",
    },
    Knob {
        name: "SPECTER_CUBEMAP_FILL",
        label: "Cubemap fill",
        section: "Light",
        kind: Kind::Toggle { on: None, off: OFF },
        usual: 1.0,
        effect: Effect::Now,
        help: "Fill missing screen-space reflections from the game's baked cubemaps. Visible hits take priority. Requires screen-space reflections and a map with cubemaps.",
    },
    Knob {
        name: "SPECTER_LIGHT",
        label: "Light",
        section: "Light",
        kind: Kind::Choice(&[(None, "live"), (Some("truth"), "slow reference")]),
        usual: 0.0,
        effect: Effect::Now,
        help: "The slow reference keeps and guesses nothing: what live light has to come out at.",
    },
    Knob {
        name: "SPECTER_LEVELS",
        label: "Light levels",
        section: "Light",
        kind: Kind::Choice(&[(None, "real"), (Some("game"), "the game's")]),
        usual: 0.0,
        effect: Effect::Restart,
        help: "Real: the sun and lamps as strong as outside; the game's: the balance the map was made with.",
    },
    Knob {
        name: "SPECTER_CAUSTICS",
        label: "Bent light",
        section: "Light",
        kind: Kind::Number {
            slider: (0.0, 1_048_576.0),
            limits: (0.0, 16_777_216.0),
            log: false,
            unit: "paths",
            unset: None,
        },
        usual: 131_072.0,
        effect: Effect::Now,
        help: "Paths from the sun and lamps each frame, for the light water, glass and mirrors gather and spread; 0: none.",
    },
    Knob {
        name: "SPECTER_PARTS",
        label: "Colours that part",
        section: "Light",
        kind: Kind::Toggle { on: None, off: OFF },
        usual: 1.0,
        effect: Effect::Now,
        help: "Light that glass and water throw lands parted into its colours, as from a prism; off: all colours go one way.",
    },
    // The eye
    Knob {
        name: "SPECTER_VIEWER",
        label: "Seen by",
        section: "Eye",
        kind: Kind::Choice(&[(None, "an eye"), (Some("camera"), "a camera"), (Some("both"), "both")]),
        usual: 0.0,
        effect: Effect::Now,
        help: "Both combines eye adaptation, halo and needles with the camera lens, shutter and sensor.",
    },
    Knob {
        name: "SPECTER_BLUR",
        label: "Motion blur",
        section: "Eye",
        kind: Kind::Toggle { on: None, off: OFF },
        usual: 1.0,
        effect: Effect::Now,
        help: "What moves while the eye or camera gathers light streaks along the way it went, longer in the dark.",
    },
    Knob {
        name: "SPECTER_EYE_BRIGHTER",
        label: "Getting used to bright",
        section: "Eye",
        kind: Kind::Number {
            slider: (0.1, 10.0),
            limits: (SOONEST, LONGEST),
            log: true,
            unit: "s",
            unset: None,
        },
        usual: 1.5,
        effect: Effect::Now,
        help: "How long the eye's nerves take to get used to more light.",
    },
    Knob {
        name: "SPECTER_EYE_DARKER",
        label: "Getting used to dark",
        section: "Eye",
        kind: Kind::Number {
            slider: (0.1, 30.0),
            limits: (SOONEST, LONGEST),
            log: true,
            unit: "s",
            unset: None,
        },
        usual: 3.0,
        effect: Effect::Now,
        help: "How long the eye's nerves take to get used to less light.",
    },
    Knob {
        name: "SPECTER_PUPIL_CLOSES",
        label: "Pupil closing",
        section: "Eye",
        kind: Kind::Number {
            slider: (0.1, 10.0),
            limits: (SOONEST, LONGEST),
            log: true,
            unit: "s",
            unset: None,
        },
        usual: 1.0,
        effect: Effect::Now,
        help: "How long the pupil takes to close in bright light.",
    },
    Knob {
        name: "SPECTER_PUPIL_OPENS",
        label: "Pupil opening",
        section: "Eye",
        kind: Kind::Number {
            slider: (0.1, 30.0),
            limits: (SOONEST, LONGEST),
            log: true,
            unit: "s",
            unset: None,
        },
        usual: 3.0,
        effect: Effect::Now,
        help: "How long the pupil takes to open in the dark.",
    },
    Knob {
        name: "SPECTER_GLARE",
        label: "Glare",
        section: "Eye",
        kind: Kind::Toggle { on: None, off: OFF },
        usual: 1.0,
        effect: Effect::Now,
        help: "Light brighter than the screen can show spreads as the eye or the lens spreads it; off: the game's glare.",
    },
    Knob {
        name: "SPECTER_GLARE_SHAPE",
        label: "Glare shape",
        section: "Eye",
        kind: Kind::Choice(&[
            (None, "natural"), (Some("round"), "round"), (Some("4"), "4 rays"),
            (Some("6"), "6 rays"), (Some("8"), "8 rays"), (Some("10"), "10 rays"),
            (Some("14"), "14 rays"),
        ]),
        usual: 0.0,
        effect: Effect::Now,
        help: "Redistribute glare along diffraction spikes from an aperture. Natural follows the eye or lens blades.",
    },
    Knob {
        name: "SPECTER_HALO",
        label: "Halo",
        section: "Eye",
        kind: Kind::Toggle { on: None, off: OFF },
        usual: 1.0,
        effect: Effect::Now,
        help: "The eye's lens rings bright lights in the dark with a faint halo, red outside, as its fibres bend light.",
    },
    Knob {
        name: "SPECTER_CORONA",
        label: "Needles",
        section: "Eye",
        kind: Kind::Toggle { on: None, off: OFF },
        usual: 1.0,
        effect: Effect::Now,
        help: "Glare round a bright light breaks into fine needles, as the particles in the eye's lens spread it.",
    },
    Knob {
        name: "SPECTER_NIGHT_SIGHT",
        label: "Night sight",
        section: "Eye",
        kind: Kind::Toggle { on: None, off: OFF },
        usual: 1.0,
        effect: Effect::Now,
        help: "In the dark the eye sees less fine detail, as rods pool their light: blurrier the darker it is.",
    },
    Knob {
        name: "SPECTER_EYE_AGE",
        label: "Age of the eye",
        section: "Eye",
        kind: Kind::Number {
            slider: (10.0, 80.0),
            limits: (1.0, 100.0),
            log: false,
            unit: "years",
            unset: None,
        },
        usual: 18.0,
        effect: Effect::Now,
        help: "Older eyes scatter more light around what is bright.",
    },
    Knob {
        name: "SPECTER_EYE_COLOUR",
        label: "Colour of the eye",
        section: "Eye",
        kind: Kind::Choice(&[
            (None, "dark"),
            (Some("brown"), "brown"),
            (Some("blue-green"), "blue-green"),
            (Some("light-blue"), "light blue"),
        ]),
        usual: 0.0,
        effect: Effect::Now,
        help: "Lighter irises let more light through themselves and the back of the eye: more glare far around.",
    },
    // The camera
    Knob {
        name: "SPECTER_WIDE",
        label: "Wide vision",
        section: "Camera",
        kind: Kind::Toggle { on: None, off: OFF },
        usual: 1.0,
        effect: Effect::Now,
        help: "Trace a panoramic view before reconstruction and upscaling. Off restores the game's own perspective and FOV.",
    },
    Knob {
        name: "SPECTER_LENS",
        label: "Projection",
        section: "Camera",
        kind: Kind::Choice(&[(None, "natural"), (Some("panini"), "Panini"),
            (Some("cylinder"), "cylindrical"), (Some("stereo"), "fisheye")]),
        usual: 0.0,
        effect: Effect::Now,
        help: "Natural keeps verticals straight and compresses the periphery. Panini keeps lines through the centre straight.",
    },
    Knob {
        name: "SPECTER_FOV",
        label: "Horizontal FOV",
        section: "Camera",
        kind: Kind::Number {
            slider: (80.0, 200.0),
            limits: (80.0, 200.0),
            log: false,
            unit: "degrees",
            unset: None,
        },
        usual: 190.0,
        effect: Effect::Now,
        help: "Width of the panoramic view. Games can omit objects outside their original view.",
    },
    Knob {
        name: "SPECTER_SENSOR",
        label: "Sensor",
        section: "Camera",
        kind: Kind::Choice(&[
            (None, "full frame"),
            (Some("aps-c"), "APS-C"),
            (Some("1-inch"), "1-inch"),
            (Some("phone"), "phone"),
        ]),
        usual: 0.0,
        effect: Effect::Now,
        help: "Larger sensors blur more out of focus and count more light in each pixel: less noise.",
    },
    Knob {
        name: "SPECTER_DOF",
        label: "Depth of field",
        section: "Camera",
        kind: Kind::Toggle { on: None, off: OFF },
        usual: 1.0,
        effect: Effect::Now,
        help: "What is nearer or further than the lens is focused on is out of focus.",
    },
    Knob {
        name: "SPECTER_FOCUS",
        label: "Focus",
        section: "Camera",
        kind: Kind::Number {
            slider: (0.25, 100.0),
            limits: (0.25, 1e6),
            log: true,
            unit: "m",
            unset: Some("auto"),
        },
        // (where the slider starts when it is first moved; unset, the lens focuses itself)
        usual: 2.0,
        effect: Effect::Now,
        help: "How far the lens is focused; auto: on what is in the middle of the picture, as a camera does.",
    },
    Knob {
        name: "SPECTER_BLADES",
        label: "Iris blades",
        section: "Camera",
        kind: Kind::Number {
            slider: (5.0, 18.0),
            limits: (5.0, 18.0),
            log: false,
            unit: "",
            unset: None,
        },
        usual: 9.0,
        effect: Effect::Now,
        help: "How many blades the lens's iris has: stopped down, an odd number gives twice as many rays.",
    },
    Knob {
        name: "SPECTER_GHOSTS",
        label: "Lens ghosts",
        section: "Camera",
        kind: Kind::Toggle { on: None, off: OFF },
        usual: 1.0,
        effect: Effect::Now,
        help: "Light that reflects between the lens's glass surfaces draws faint coloured ghosts of bright lights.",
    },
    Knob {
        name: "SPECTER_VIGNETTE",
        label: "Vignette",
        section: "Camera",
        kind: Kind::Toggle { on: Some("on"), off: None },
        usual: 0.0,
        effect: Effect::Now,
        help: "Darken the edges of the lens in Camera and Both modes.",
    },
    Knob {
        name: "SPECTER_NOISE",
        label: "Sensor noise",
        section: "Camera",
        kind: Kind::Toggle { on: None, off: OFF },
        usual: 1.0,
        effect: Effect::Now,
        help: "The sensor counts light as electrons, never quite as many as came on average, and reading adds some.",
    },
    Knob {
        name: "SPECTER_NOISE_MAX",
        label: "Sensor noise max intensity",
        section: "Camera",
        kind: Kind::Number {
            slider: (0.0, 1.0), limits: (0.0, 1.0), log: false, unit: "", unset: None,
        },
        usual: 1.0,
        effect: Effect::Now,
        help: "Limit each channel's sensor noise to this fraction of exposed white. Zero removes sensor noise.",
    },
    // Surfaces
    Knob {
        name: "SPECTER_NET",
        label: "Material recogniser",
        section: "Surfaces",
        kind: Kind::Toggle { on: None, off: OFF },
        usual: 1.0,
        effect: Effect::Restart,
        help: "Specter's own network that tells what each surface is made of; off goes by what the game says.",
    },
    Knob {
        name: "SPECTER_FINER",
        label: "Finer textures",
        section: "Surfaces",
        kind: Kind::Toggle { on: None, off: OFF },
        usual: 1.0,
        effect: Effect::Restart,
        help: "The network that draws textures finer than the game has them.",
    },
    Knob {
        name: "SPECTER_DEPTH",
        label: "Surface depth",
        section: "Surfaces",
        kind: Kind::Number {
            slider: (0.0, 4.0),
            // (past that a relief would be deeper than its triangles are wide)
            limits: (0.0, 20.0),
            log: false,
            unit: "times",
            unset: None,
        },
        usual: 2.0,
        effect: Effect::Now,
        help: "How much deeper than found the dents and reliefs of surfaces are; 0 makes them flat.",
    },
    Knob {
        name: "SPECTER_GRAIN",
        label: "Endless detail",
        section: "Surfaces",
        kind: Kind::Toggle { on: None, off: OFF },
        usual: 1.0,
        effect: Effect::Restart,
        help: "Grain of real materials, finer and finer however close the eye comes.",
    },
    // The screen it is shown on
    Knob {
        name: "SPECTER_DISPLAY",
        label: "Screen",
        section: "Screen",
        kind: Kind::Text,
        usual: 0.0,
        effect: Effect::Now,
        help: "auto: as the screen's colour profile says, else as the screen says of itself; gamma2.2; piecewise (the sRGB curve, as before); or the path of a colour profile (.icc).",
    },
    // Changing Specter while it runs
    Knob {
        name: "SPECTER_LIVE",
        label: "Live shaders folder",
        section: "Live",
        kind: Kind::Text,
        usual: 0.0,
        effect: Effect::Restart,
        help: "Shaders compiled into this folder (tools/live/shaders.py) replace the built-in ones while the game runs.",
    },
];

/// The knob of this name.
pub fn knob(name: &str) -> Option<&'static Knob> {
    KNOBS.iter().find(|knob| knob.name == name)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_once() {
        for (at, knob) in KNOBS.iter().enumerate() {
            assert!(knob.name.starts_with("SPECTER_"), "{}", knob.name);
            assert!(
                knob.name
                    .bytes()
                    .all(|b| b.is_ascii_uppercase() || b.is_ascii_digit() || b == b'_')
            );
            assert!(KNOBS[at + 1..].iter().all(|other| other.name != knob.name), "{}", knob.name);
            assert!(!knob.help.is_empty() && knob.help.ends_with('.'), "{}", knob.name);
        }
    }

    #[test]
    fn numbers_fit() {
        for knob in KNOBS {
            if let Kind::Number { slider, limits, log, .. } = knob.kind {
                assert!(
                    limits.0 <= slider.0 && slider.0 < slider.1 && slider.1 <= limits.1,
                    "{}",
                    knob.name
                );
                assert!(!log || slider.0 > 0.0, "{}", knob.name);
                assert!(
                    (limits.0..=limits.1).contains(&knob.usual),
                    "{}: its usual value is out of its limits",
                    knob.name
                );
            }
        }
    }

    #[test]
    fn numbers_said_short() {
        for (number, said) in [
            (2.0 / 3.0, "0.6667"),
            (0.75, "0.75"),
            (1.15, "1.15"),
            (3.0, "3"),
            (1500.0, "1500"),
            (123456.0, "123456"),
            (1e-6, "1e-6"),
            (2.5e7, "2.5e7"),
            (-0.125, "-0.125"),
            (0.0, "0"),
        ] {
            assert_eq!(short(number), said);
        }
    }

    #[test]
    fn toggles_have_two_ways() {
        for knob in KNOBS {
            if let Kind::Toggle { on, off } = knob.kind {
                assert_ne!(on, off, "{}", knob.name);
            }
        }
    }

    #[test]
    fn accepting() {
        let scale = knob("SPECTER_SCALE").unwrap();
        assert_eq!(scale.accept(" 0.5 "), Ok("0.5".into()));
        // (any number is taken: past what makes a difference as the nearest that does, and the player is told)
        let past = |end: &str, limit: &str| {
            Some(format!("This value doesn't do anything, the {end} is {limit}"))
        };
        assert_eq!(scale.fit("2"), Ok(("1".into(), past("maximum", "1"))));
        assert_eq!(scale.fit("0.1"), Ok(("0.33".into(), past("minimum", "0.33"))));
        assert_eq!(scale.fit("0.75"), Ok(("0.75".into(), None)));
        assert_eq!(scale.accept("-3"), Ok("0.33".into()));
        assert!(scale.accept("NaN").is_err());
        assert!(scale.accept("half").is_err());
        let model = knob("SPECTER_MODEL").unwrap();
        assert_eq!(model.accept("f"), Ok("f".into()));
        assert!(model.accept("g").is_err());
        let net = knob("SPECTER_NET").unwrap();
        assert_eq!(net.accept("off"), Ok("off".into()));
        assert!(net.accept("on").is_err());
        assert!(net.is_on(None) && !net.is_on(Some("off")));
        // (another file of what it knows: it is on, with that)
        assert!(net.is_on(Some("C:/weights/net.bin")));
        let jitter = knob("SPECTER_JITTER").unwrap();
        assert!(jitter.is_on(Some("1")) && !jitter.is_on(None));
        assert!(knob("SPECTER_LIVE").unwrap().accept("a\nb").is_err());
        // The frames: on where not set, and turned off by the one word
        for name in ["SPECTER_VSYNC", "SPECTER_FRAMECAP", "SPECTER_LOW_LATENCY"] {
            let toggle = knob(name).unwrap();
            assert!(toggle.is_on(None) && !toggle.is_on(Some("off")), "{name}");
        }
        // (the frame warp is off where not set, and turned on by its one word)
        let warp = knob("SPECTER_WARP").unwrap();
        assert!(!warp.is_on(None) && warp.is_on(Some("on")));
        let generate = knob("SPECTER_FRAMEGEN").unwrap();
        assert_eq!(generate.accept("3x"), Ok("3x".into()));
        assert!(generate.accept("5x").is_err());
        assert_eq!(
            knob("SPECTER_CAP_RATE").unwrap().fit("2000"),
            Ok(("1000".into(), Some("This value doesn't do anything, the maximum is 1000".into())))
        );
    }
}
