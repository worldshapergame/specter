//! What may be chosen about the picture.

use specter_core::appearance::Room;
use specter_core::eye::{Speeds, Viewer};
use specter_core::levels::Levels;
use specter_core::sight;
use specter_vendor::anorix::Choice;
use specter_vendor::reconstruction::Model;

/// How the light is found.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Light {
    Live,
    /// Slowly, with nothing kept, shared or guessed, all pictures from one place added up: what `Live` has to come out at.
    Truth,
}

/// A local participating medium in a box, for the film path: haze that scatters light from the sun, lamps and the
/// sky inside `center ± half`. Light is scattered once along each camera ray, shadowed by the scene's geometry.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Volume {
    pub center: [f32; 3],
    pub half: [f32; 3],
    /// Extinction in 1/m. Zero: no medium.
    pub density: f32,
    /// Scattering albedo per channel (0 to 1).
    pub albedo: [f32; 3],
    /// Henyey-Greenstein anisotropy: 0 even, toward 1 forward scattering.
    pub anisotropy: f32,
    /// Density falls off as exp(-falloff * height above the box floor). Zero: even.
    pub falloff: f32,
    /// March steps along each camera ray.
    pub steps: u32,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Options {
    /// Which network cleans the picture, where the card has one; `None`: none does.
    pub model: Option<Model>,
    /// Anorix: when it cleans the picture, and how many passes it runs.
    pub anorix: Choice,
    /// Scale each dimension of the enhancement pass alone, after native reconstruction.
    pub anorix_scale: f32,
    /// How many pixels are traced for each one shown, across and down. Only a picture that is cleaned can be smaller.
    pub scale: f32,
    pub light: Light,
    pub levels: Levels,
    /// Whether each picture is moved by a part of a pixel even if it is not cleaned, for adding many of them up.
    pub jitter: bool,
    /// What light is multiplied by to be shown, 1 being white; `None`: as the eye gets used to it.
    pub exposure: Option<f32>,
    /// How bright the screen's white is, in candela per square meter, and the light in the room around it: what one
    /// looking at it is used to.
    pub screen: f32,
    pub room: Room,
    /// How much of a texture counts as seen at once, as a share of a pixel that is shown: the less, the sharper it is.
    pub sharp: f32,
    /// How much deeper the reliefs of surfaces are than found: 1 as found, 0 flat.
    pub depth: f32,
    /// How many paths are sent from the sun and the nearest lamps in a frame for the light that water and clear solids
    /// bend and mirrors turn; 0: none, and that light goes straight through them.
    pub caustics: u32,
    /// Whether the wavelengths part where they go out of what bends them unlike each other (a prism, cut glass, waves):
    /// off, all of them go the way of the one the eye finds most.
    pub parts: bool,
    /// How fast the eye gets used to more light and to less.
    pub eye: Speeds,
    /// What looks at the scene.
    pub viewer: Viewer,
    /// Indirect surface transport. Direct light and specular visibility remain independent.
    pub path_tracing: bool,
    /// Use the camera's visible depth layers for secondary light transport.
    pub screen_paths: bool,
    /// Cap only the live screen-space grids. Keep both user sliders intact.
    pub screen_fast: bool,
    /// Force directional sun visibility through the world query in screen-space mode.
    pub world_sun_shadows: bool,
    /// Use the same layers for mirror and gloss rays, independently.
    pub screen_reflections: bool,
    /// Use the scene's reflection probes on uncovered screen-space rays.
    pub cubemap_fill: bool,
    /// 0 is the supplied camera. Other modes project rays onto a wide screen.
    pub lens: u32,
    pub fov: f32,
    /// Whether what moves while light is gathered streaks along the way it went.
    pub blur: bool,
    /// Whether light is spread as the eye or the lens spreads it (glare, bloom); off: the game's glare is drawn.
    pub glare: bool,
    /// Whether the eye's lens rings bright lights with its halo, and breaks their glare into needles (its corona).
    pub halo: bool,
    pub corona: bool,
    /// Whether the eye sees less detail in the dark.
    pub night: bool,
    /// Whether the lens draws ghosts of bright lights.
    pub ghosts: bool,
    /// The eye's age in years, and how dark its iris is (as `sight::cie_spread` has it).
    pub eye_age: f32,
    pub pigment: f32,
    /// The camera's sensor: one of `sight::SENSORS`.
    pub sensor: usize,
    /// Whether what is nearer or further than the lens is focused on is out of focus.
    pub dof: bool,
    /// How far the lens is focused, in meters; `None`: on what is in the middle of the picture.
    pub focus: Option<f32>,
    /// Colours go through the tables of the screen (shaders/screen.slang): its measured curve, and what it cannot show
    /// brought gently to its edge. Else sRGB's plain formula, and what it cannot show is cut off.
    pub lut: bool,
    /// Light is shown as it looks to someone standing in it (shaders/appearance.slang). Else as it is, times the
    /// exposure, and cut off at the screen's white.
    pub tonemap: bool,
    /// Perceived saturation relative to the colour appearance model.
    pub saturation: f32,
    pub sharpness: f32,
    /// Fraction of cone response retained in darkness.
    pub night_colour: f32,
    /// Camera lens f-number; lower values give a shallower depth of field.
    pub f_number: f32,
    /// The blades of the lens's iris.
    pub blades: u32,
    /// Whether the sensor counts light as it comes, with its noise.
    pub grain: bool,
    pub vignette: bool,
    pub noise_max: f32,
    pub glare_shape: u32,
    /// Local haze in the scene; `None`: clear air.
    pub volume: Option<Volume>,
}

/// That of a usual screen for an office or at home (sRGB has 80, and screens today are made for 250 to 350).
const SCREEN: f32 = 200.0;

/// The cleaning puts many pictures together, each moved by a part of a pixel, and finds more in them than one shows. So
/// textures can be sharper than for a picture that is shown as it is. None at all is the player's choice (2026-12-17,
/// after a quarter that morning), with every pixel traced: each pixel sees the finest of a texture, and what repeats as
/// finely as rows of bricks far away may change from one picture to the next (at a traced size of two thirds, twice as
/// sharp as three quarters moved a fifth of the light from pixel to pixel, where the plain game has 0.15%; three
/// quarters, 0.3%).
const SHARP: f32 = 0.0;

/// Dents and reliefs twice as deep as they are found: the player's choice (2026-12-18; four before).
const DEPTH: f32 = 2.0;

impl Default for Options {
    fn default() -> Self {
        Options {
            model: Some(Model::Usual),
            anorix: Choice::default(),
            anorix_scale: 1.0,
            // (half the pixels across and down: the accurate preset's choice, now the usual)
            scale: 0.5,
            light: Light::Live,
            levels: Levels::Real,
            jitter: false,
            exposure: None,
            screen: SCREEN,
            room: Room::Dark,
            sharp: SHARP,
            depth: DEPTH,
            caustics: 1 << 17,
            parts: true,
            eye: Speeds::default(),
            viewer: Viewer::Eye,
            path_tracing: true,
            screen_paths: false,
            screen_fast: true,
            world_sun_shadows: true,
            screen_reflections: false,
            cubemap_fill: true,
            lens: 0,
            fov: 190.0,
            blur: true,
            glare: true,
            halo: true,
            corona: true,
            night: true,
            ghosts: true,
            eye_age: 18.0,
            pigment: 0.0,
            sensor: 0,
            dof: true,
            focus: None,
            lut: true,
            tonemap: true,
            saturation: 1.0,
            sharpness: 0.6,
            night_colour: 0.35,
            f_number: sight::WIDEST as f32,
            blades: 9,
            grain: true,
            vignette: false,
            noise_max: 1.0,
            glare_shape: 0,
            volume: None,
        }
    }
}

impl Options {
    /// From `SPECTER_LEVELS` (game: lights as bright as the game has them), and for trying things out, `SPECTER_MODEL`
    /// (off, d, e or f), `SPECTER_SCALE` (0.33 to 1), `SPECTER_PATH_TRACING` (off), `SPECTER_LIGHT` (truth), `SPECTER_JITTER` (1),
    /// `SPECTER_EXPOSURE` (what light is multiplied by), `SPECTER_SCREEN` (its white, in candela per square meter),
    /// `SPECTER_ROOM` (dark, dim or average), `SPECTER_LUT` and `SPECTER_TONEMAP` (off: without them),
    /// `SPECTER_SHARP` (so much of a pixel sees a texture at once), and the eye's speeds in seconds:
    /// `SPECTER_EYE_BRIGHTER`, `SPECTER_EYE_DARKER`, `SPECTER_PUPIL_CLOSES`, `SPECTER_PUPIL_OPENS`.
    pub fn from_env() -> Self {
        Self::read(|name| std::env::var(name).ok())
    }

    /// The same as chosen in the game: the environment, then what Specter's menu set (`specter_settings`).
    pub fn chosen() -> Self {
        let mut options = Self::read(specter_settings::var);
        if specter_settings::var("SPECTER_WIDE").as_deref() != Some("off") {
            options.lens = match specter_settings::var("SPECTER_LENS").as_deref() {
                Some("panini") => 2,
                Some("cylinder") => 3,
                Some("stereo") => 4,
                _ => 1,
            };
        }
        options
    }

    fn read(find: impl Fn(&str) -> Option<String>) -> Self {
        let usual = Options::default();
        let model = match find("SPECTER_MODEL").as_deref() {
            Some("off") => None,
            Some("d") => Some(Model::D),
            Some("e") => Some(Model::E),
            Some("f") => Some(Model::F),
            _ => usual.model,
        };
        // Each number as near to what was asked as makes a difference, as the menu has it
        let number = |name: &str| {
            let number = find(name).and_then(|number| number.trim().parse::<f32>().ok());
            number.and_then(|number| specter_settings::knob(name)?.nearest(number))
        };
        let scale = number("SPECTER_SCALE");
        let path_tracing = find("SPECTER_PATH_TRACING").as_deref() != Some("off");
        let light = match find("SPECTER_LIGHT").as_deref() {
            Some("truth") if path_tracing => Light::Truth,
            _ => usual.light,
        };
        let levels = match find("SPECTER_LEVELS").as_deref() {
            Some("game") => Levels::Game,
            _ => usual.levels,
        };
        // (what is true already is neither cleaned nor made larger)
        let model = model.filter(|_| light == Light::Live);
        let jitter = find("SPECTER_JITTER").is_some_and(|jitter| jitter == "1");
        let anorix = Choice::from_words(&find);
        let sharpness = if find("SPECTER_SHARPEN").as_deref() == Some("off") {
            0.0
        } else {
            number("SPECTER_SHARPNESS").unwrap_or(usual.sharpness).clamp(0.0, 1.0)
        };
        // Disable the display filter and negative mip bias together. Neural
        // detail belongs to the network. Forcing it to zero bypasses inference.
        let mut sharp = number("SPECTER_SHARP").unwrap_or(usual.sharp);
        if sharpness == 0.0 {
            sharp = sharp.max(1.0);
        }
        let exposure = number("SPECTER_EXPOSURE");
        let seconds = |name, usual| number(name).unwrap_or(usual);
        let Speeds { nerves, pupil } = usual.eye;
        let eye = Speeds {
            nerves: [
                seconds("SPECTER_EYE_BRIGHTER", nerves[0]),
                seconds("SPECTER_EYE_DARKER", nerves[1]),
            ],
            pupil: [
                seconds("SPECTER_PUPIL_CLOSES", pupil[0]),
                seconds("SPECTER_PUPIL_OPENS", pupil[1]),
            ],
        };
        Options {
            sharp,
            depth: number("SPECTER_DEPTH").unwrap_or(usual.depth),
            caustics: number("SPECTER_CAUSTICS")
                .map_or(usual.caustics, |paths| paths.round() as u32),
            parts: find("SPECTER_PARTS").map_or(usual.parts, |parts| parts != "off"),
            screen: number("SPECTER_SCREEN").unwrap_or(usual.screen),
            room: find("SPECTER_ROOM").and_then(|room| Room::named(&room)).unwrap_or(usual.room),
            exposure,
            model,
            anorix,
            anorix_scale: number("SPECTER_ANORIX_SCALE").unwrap_or(usual.anorix_scale),
            scale: scale.unwrap_or(usual.scale),
            light,
            levels,
            jitter,
            eye,
            viewer: match find("SPECTER_VIEWER").as_deref() {
                Some("camera") => Viewer::Camera,
                Some("both") => Viewer::Both,
                _ => usual.viewer,
            },
            path_tracing,
            screen_paths: find("SPECTER_SCREEN_PATHS").as_deref() == Some("on"),
            screen_fast: find("SPECTER_SCREEN_SIZE").as_deref() != Some("custom"),
            world_sun_shadows: find("SPECTER_WORLD_SUN_SHADOWS").as_deref() != Some("off"),
            screen_reflections: find("SPECTER_SCREEN_REFLECTIONS").as_deref() == Some("on"),
            cubemap_fill: find("SPECTER_CUBEMAP_FILL").as_deref() != Some("off"),
            lens: usual.lens,
            fov: number("SPECTER_FOV").unwrap_or(usual.fov),
            blur: find("SPECTER_BLUR").map_or(usual.blur, |blur| blur != "off"),
            glare: find("SPECTER_GLARE").map_or(usual.glare, |glare| glare != "off"),
            halo: find("SPECTER_HALO").map_or(usual.halo, |halo| halo != "off"),
            corona: find("SPECTER_CORONA").map_or(usual.corona, |corona| corona != "off"),
            night: find("SPECTER_NIGHT_SIGHT").map_or(usual.night, |night| night != "off"),
            ghosts: find("SPECTER_GHOSTS").map_or(usual.ghosts, |ghosts| ghosts != "off"),
            eye_age: number("SPECTER_EYE_AGE").unwrap_or(usual.eye_age),
            pigment: find("SPECTER_EYE_COLOUR")
                .and_then(|colour| {
                    let named = |known: &str| known.replace(' ', "-") == colour;
                    sight::PIGMENTS.iter().find(|(known, _)| named(known)).map(|(_, p)| *p as f32)
                })
                .unwrap_or(usual.pigment),
            sensor: find("SPECTER_SENSOR")
                .and_then(|sensor| {
                    sight::SENSORS
                        .iter()
                        .position(|(name, _, _)| name.eq_ignore_ascii_case(&sensor))
                })
                .unwrap_or(usual.sensor),
            dof: find("SPECTER_DOF").map_or(usual.dof, |dof| dof != "off"),
            focus: number("SPECTER_FOCUS"),
            lut: find("SPECTER_LUT").map_or(usual.lut, |lut| lut != "off"),
            night_colour: number("SPECTER_NIGHT_COLOUR").unwrap_or(usual.night_colour),
            sharpness,
            saturation: number("SPECTER_SATURATION").unwrap_or(usual.saturation),
            tonemap: find("SPECTER_TONEMAP").map_or(usual.tonemap, |tonemap| tonemap != "off"),
            f_number: usual.f_number,
            blades: number("SPECTER_BLADES").map_or(usual.blades, |blades| blades.round() as u32),
            vignette: find("SPECTER_VIGNETTE").as_deref() == Some("on"),
            noise_max: number("SPECTER_NOISE_MAX").unwrap_or(usual.noise_max).clamp(0.0, 1.0),
            glare_shape: match find("SPECTER_GLARE_SHAPE").as_deref() {
                Some("round") => 1,
                Some(value) => value.parse().ok().filter(|n| matches!(*n, 4 | 6 | 8 | 10 | 14)).unwrap_or(0),
                None => 0,
            },
            grain: find("SPECTER_NOISE").map_or(usual.grain, |grain| grain != "off"),
            volume: usual.volume,
        }
    }

    /// Screen paths can use a smaller source without changing the displayed
    /// size. Reflection-only mode and the reference retain the original grids.
    pub(crate) fn fast_paths(&self) -> bool {
        self.light == Light::Live && self.screen_paths && self.screen_fast
    }

    pub(crate) fn trace_scale(&self) -> f32 {
        if self.fast_paths() { self.scale.min(7.0 / 16.0) } else { self.scale }
    }

    /// The helper sees a grid of whole 16-pixel tiles *after* reconstruction.
    /// Only its correction is interpolated back onto the full RR result.
    pub(crate) fn neural_grid(&self, shown: [u32; 2]) -> [u32; 2] {
        let scale = if self.fast_paths() { self.anorix_scale.min(0.33) } else { self.anorix_scale };
        let (scale, grid) = specter_settings::knobs::anorix_grid(shown, scale);
        if self.light != Light::Live {
            return shown;
        }
        if scale < 1.0 {
            return grid;
        }
        // The helper rounds *down* internally. Pad the input at the far
        // edges so that every display pixel has one distinct input texel.
        // Never exceed the bridge's limits or the motion scratch allocation.
        let padded = shown.map(|x| x.saturating_add(15) & !15);
        let count = u64::from(padded[0]) * u64::from(padded[1]);
        if padded.iter().all(|&x| (16..=4096).contains(&x))
            && count <= 3840 * 2160 && count <= 4 * u64::from(shown[0]) * u64::from(shown[1])
        {
            padded
        } else {
            shown
        }
    }

    /// The size of the traced picture for one that is shown.
    pub fn traced(&self, shown: [u32; 2]) -> [u32; 2] {
        shown.map(|size| ((size as f32 * self.trace_scale()).round() as u32).clamp(1, size.max(1)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sizes() {
        let options = Options::default();
        assert_eq!(options.traced([1366, 768]), [683, 384]);
        let two_thirds = Options { scale: 2.0 / 3.0, ..options };
        assert_eq!(two_thirds.traced([1366, 768]), [911, 512]);
        assert_eq!(two_thirds.traced([1920, 1080]), [1280, 720]);
        assert_eq!(options.traced([0, 1]), [1, 1]);
    }

    #[test]
    fn words() {
        let with = |model: &'static str, scale: &'static str| {
            Options::read(move |name| match name {
                "SPECTER_MODEL" => Some(model.to_owned()),
                "SPECTER_SCALE" => Some(scale.to_owned()),
                _ => None,
            })
        };
        let usual = Options::default();
        assert_eq!(with("off", "0.5"), Options { model: None, scale: 0.5, ..usual });
        assert_eq!(with("e", "9"), Options { model: Some(Model::E), scale: 1.0, ..usual });
        assert_eq!(with("what", "NaN"), Options::default());
    }

    #[test]
    fn lut_and_tonemap() {
        let usual = Options::default();
        let with = |name: &'static str, value: &'static str| {
            Options::read(move |asked| (asked == name).then(|| value.to_owned()))
        };
        assert!(usual.lut && usual.tonemap);
        assert_eq!(with("SPECTER_LUT", "off"), Options { lut: false, ..usual });
        assert_eq!(with("SPECTER_TONEMAP", "off"), Options { tonemap: false, ..usual });
        assert_eq!(with("SPECTER_LUT", "on"), usual);
        for name in ["SPECTER_LUT", "SPECTER_TONEMAP"] {
            let knob = specter_settings::knob(name).unwrap();
            assert!(knob.is_on(None) && !knob.is_on(Some("off")), "{name}");
        }
    }

    /// The menu shows the values that are used where a knob is not set.
    #[test]
    fn menu_knows_the_usual() {
        let usual = Options::default();
        let shown = |name| specter_settings::knob(name).map(|knob| knob.usual);
        assert_eq!(shown("SPECTER_SCALE"), Some(usual.scale));
        assert_eq!(shown("SPECTER_SHARP"), Some(usual.sharp));
        assert_eq!(shown("SPECTER_DEPTH"), Some(usual.depth));
        assert_eq!(shown("SPECTER_CAUSTICS"), Some(usual.caustics as f32));
        assert_eq!(shown("SPECTER_SCREEN"), Some(usual.screen));
        assert_eq!(shown("SPECTER_EYE_BRIGHTER"), Some(usual.eye.nerves[0]));
        assert_eq!(shown("SPECTER_EYE_DARKER"), Some(usual.eye.nerves[1]));
        assert_eq!(shown("SPECTER_PUPIL_CLOSES"), Some(usual.eye.pupil[0]));
        assert_eq!(shown("SPECTER_PUPIL_OPENS"), Some(usual.eye.pupil[1]));
        assert_eq!(shown("SPECTER_BLUR"), Some(f32::from(u8::from(usual.blur))));
        let viewer = Options::read(|name| (name == "SPECTER_VIEWER").then(|| "camera".into()));
        assert_eq!(viewer, Options { viewer: Viewer::Camera, ..usual });
        let still = Options::read(|name| (name == "SPECTER_BLUR").then(|| "off".into()));
        assert_eq!(still, Options { blur: false, ..usual });
        assert_eq!(shown("SPECTER_EYE_AGE"), Some(usual.eye_age));
        assert_eq!(shown("SPECTER_BLADES"), Some(usual.blades as f32));
        // And what it lets be typed is what is taken here, and past that the nearest that is
        // (the frames section is read by the presenter, specter-present, not here)
        for knob in specter_settings::KNOBS.iter().filter(|knob| knob.section != "Frames") {
            if let specter_settings::Kind::Number { limits, .. } = knob.kind {
                for (value, past) in [(limits.0, limits.0 - 1.0), (limits.1, limits.1 * 2.0 + 1.0)]
                {
                    let accepted = knob.accept(&value.to_string()).unwrap();
                    let read = Options::read(|name| (name == knob.name).then(|| accepted.clone()));
                    // (where the usual is a limit itself, nothing tells that it was taken)
                    if value != knob.usual {
                        assert_ne!(read, Options::default(), "{} {value} is not taken", knob.name);
                    }
                    let beyond =
                        Options::read(|name| (name == knob.name).then(|| past.to_string()));
                    assert_eq!(beyond, read, "{} {past} is not taken as {value}", knob.name);
                }
            }
        }
    }
}
