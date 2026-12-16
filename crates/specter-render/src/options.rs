//! What may be chosen about the picture.

use specter_core::eye::Speeds;
use specter_core::levels::Levels;
use specter_vendor::reconstruction::Model;

/// How the light is found.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Light {
    Live,
    /// Slowly, with nothing kept, shared or guessed, all pictures from one place added up: what `Live` has to come out at.
    Truth,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Options {
    /// Which network cleans the picture, where the card has one; `None`: none does.
    pub model: Option<Model>,
    /// How many pixels are traced for each one shown, across and down. Only a picture that is cleaned can be smaller.
    pub scale: f32,
    pub light: Light,
    pub levels: Levels,
    /// Whether each picture is moved by a part of a pixel even if it is not cleaned, for adding many of them up.
    pub jitter: bool,
    /// What light is multiplied by to be shown, 1 being white; `None`: as the eye gets used to it.
    pub exposure: Option<f32>,
    /// How much more contrast there is on the screen than in the light itself: the power to which it is taken.
    pub contrast: f32,
    /// How much of a texture counts as seen at once, as a share of a pixel that is shown: the less, the sharper it is.
    pub sharp: f32,
    /// How fast the eye gets used to more light and to less.
    pub eye: Speeds,
}

/// On a screen in a room, far darker than what it shows, a picture with the contrast of the light itself looks dull
/// (Bartleson and Breneman, 1967). Television is made with a power of 1.2, for a room with little light.
const CONTRAST: f32 = 1.15;

/// The cleaning puts many pictures together, each moved by a part of a pixel, and finds more in them than one shows. So
/// textures can be sharper than for a picture that is shown as it is, and shimmer no more than they did. Not twice: then
/// what repeats as finely as rows of bricks far away changes from one picture to the next, and the cleaning keeps
/// none of them (a fifth of the light from pixel to pixel, where the plain game has 0.15%; at three quarters, 0.3%).
const SHARP: f32 = 0.75;

impl Default for Options {
    fn default() -> Self {
        Options {
            model: Some(Model::Usual),
            scale: 2.0 / 3.0,
            light: Light::Live,
            levels: Levels::Real,
            jitter: false,
            exposure: None,
            contrast: CONTRAST,
            sharp: SHARP,
            eye: Speeds::default(),
        }
    }
}

impl Options {
    /// From `SPECTER_LEVELS` (game: lights as bright as the game has them), and for trying things out, `SPECTER_MODEL`
    /// (off, d, e or f), `SPECTER_SCALE` (0.33 to 1), `SPECTER_LIGHT` (truth), `SPECTER_JITTER` (1),
    /// `SPECTER_EXPOSURE` (what light is multiplied by), `SPECTER_CONTRAST` (1: that of the light itself),
    /// `SPECTER_SHARP` (so much of a pixel sees a texture at once), and the eye's speeds in seconds:
    /// `SPECTER_EYE_BRIGHTER`, `SPECTER_EYE_DARKER`, `SPECTER_PUPIL_CLOSES`, `SPECTER_PUPIL_OPENS`.
    pub fn from_env() -> Self {
        Self::read(|name| std::env::var(name).ok())
    }

    /// The same as chosen in the game: the environment, then what Specter's menu set (`specter_settings`).
    pub fn chosen() -> Self {
        Self::read(specter_settings::var)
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
        let scale = find("SPECTER_SCALE").and_then(|scale| scale.parse::<f32>().ok());
        let scale = scale.filter(|scale| scale.is_finite());
        let light = match find("SPECTER_LIGHT").as_deref() {
            Some("truth") => Light::Truth,
            _ => usual.light,
        };
        let levels = match find("SPECTER_LEVELS").as_deref() {
            Some("game") => Levels::Game,
            _ => usual.levels,
        };
        // (what is true already is neither cleaned nor made larger)
        let model = model.filter(|_| light == Light::Live);
        let jitter = find("SPECTER_JITTER").is_some_and(|jitter| jitter == "1");
        let exposure = find("SPECTER_EXPOSURE").and_then(|exposure| exposure.parse::<f32>().ok());
        let contrast = find("SPECTER_CONTRAST").and_then(|contrast| contrast.parse::<f32>().ok());
        let sharp = find("SPECTER_SHARP").and_then(|sharp| sharp.parse::<f32>().ok());
        let seconds = |name, usual| {
            let seconds = find(name).and_then(|seconds| seconds.parse::<f32>().ok());
            seconds.filter(|it| (0.01..=600.0).contains(it)).unwrap_or(usual)
        };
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
            sharp: sharp.filter(|it| (0.25..=2.0).contains(it)).unwrap_or(usual.sharp),
            contrast: contrast.filter(|it| (0.5..=2.0).contains(it)).unwrap_or(usual.contrast),
            exposure: exposure.filter(|exposure| exposure.is_normal() && *exposure > 0.0),
            model,
            scale: scale.map_or(usual.scale, |scale| scale.clamp(0.33, 1.0)),
            light,
            levels,
            jitter,
            eye,
        }
    }

    /// The size of the traced picture for one that is shown.
    pub fn traced(&self, shown: [u32; 2]) -> [u32; 2] {
        shown.map(|size| ((size as f32 * self.scale).round() as u32).clamp(1, size.max(1)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sizes() {
        let options = Options::default();
        assert_eq!(options.traced([1366, 768]), [911, 512]);
        assert_eq!(options.traced([1920, 1080]), [1280, 720]);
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

    /// The menu shows the values that are used where a knob is not set.
    #[test]
    fn menu_knows_the_usual() {
        let usual = Options::default();
        let shown = |name| specter_settings::knob(name).map(|knob| knob.usual);
        assert_eq!(shown("SPECTER_SCALE"), Some(usual.scale));
        assert_eq!(shown("SPECTER_SHARP"), Some(usual.sharp));
        assert_eq!(shown("SPECTER_CONTRAST"), Some(usual.contrast));
        assert_eq!(shown("SPECTER_EYE_BRIGHTER"), Some(usual.eye.nerves[0]));
        assert_eq!(shown("SPECTER_EYE_DARKER"), Some(usual.eye.nerves[1]));
        assert_eq!(shown("SPECTER_PUPIL_CLOSES"), Some(usual.eye.pupil[0]));
        assert_eq!(shown("SPECTER_PUPIL_OPENS"), Some(usual.eye.pupil[1]));
        // And what it lets be typed is what is taken here
        for knob in specter_settings::KNOBS {
            if let specter_settings::Kind::Number { limits, .. } = knob.kind {
                for value in [limits.0, limits.1] {
                    let accepted = knob.accept(&value.to_string()).unwrap();
                    let read = Options::read(|name| (name == knob.name).then(|| accepted.clone()));
                    assert_ne!(read, Options::default(), "{} {value} is not taken", knob.name);
                }
            }
        }
    }
}
