//! What may be chosen about the picture.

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
}

impl Default for Options {
    fn default() -> Self {
        Options { model: Some(Model::Usual), scale: 2.0 / 3.0, light: Light::Live }
    }
}

impl Options {
    /// From `SPECTER_MODEL` (off, d, e or f), `SPECTER_SCALE` (0.33 to 1) and `SPECTER_LIGHT` (truth), for trying things
    /// out.
    pub fn from_env() -> Self {
        Self::read(|name| std::env::var(name).ok())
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
        // (what is true already is neither cleaned nor made larger)
        let model = model.filter(|_| light == Light::Live);
        Options { model, scale: scale.map_or(usual.scale, |scale| scale.clamp(0.33, 1.0)), light }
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
}
