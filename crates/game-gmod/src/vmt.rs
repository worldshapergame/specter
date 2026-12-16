//! Valve's material files: which textures a surface has and how the engine blends it. Only what the draw itself would
//! show is read here. What the surface is made of is never taken from a name or from `$surfaceprop`.

use crate::files::Files;
use crate::keyvalues::{Value, parse};
use specter_core::scene::Medium;

/// How the engine puts a surface over what is behind it.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub enum Blend {
    #[default]
    None,
    /// Texels with less alpha than this are holes.
    Cutout(f32),
    Alpha,
    Add,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Vmt {
    /// The engine's shader, in lower case.
    pub shader: String,
    pub base: Option<String>,
    /// The second texture of a surface that blends two by its vertices' alpha.
    pub base2: Option<String>,
    pub normal: Option<String>,
    pub normal2: Option<String>,
    /// Those say how much light comes from each of three sides, whatever their files say.
    pub sides: bool,
    /// Says where the second texture begins sooner or later.
    pub mixed: Option<String>,
    pub blend: Blend,
    pub two_sided: bool,
    /// It is made to lie on something else.
    pub lies_on: bool,
    pub color: [f32; 3],
    pub alpha: f32,
    /// The base texture's alpha says where it glows.
    pub self_lit: bool,
    /// Drawn at its texture's own brightness, light or no light.
    pub unlit: bool,
    pub invisible: bool,
    pub medium: Option<Medium>,
    /// How much of what the engine shows mirrored in it, at most; `None`: it shows nothing like that.
    pub mirrored: Option<f32>,
    /// And where, if not everywhere.
    pub mirrored_by: Option<Mirrored>,
    pub highlight: Option<Highlight>,
}

/// The engine draws the highlights of lamps on it.
#[derive(Debug, Clone, PartialEq)]
pub struct Highlight {
    /// As a cosine to this power, or to the one that the red of `powers` says.
    pub power: f32,
    pub powers: Option<String>,
    pub by: Mirrored,
}

/// What says where a surface shows mirrored things.
#[derive(Debug, Clone, PartialEq)]
pub enum Mirrored {
    BaseAlpha,
    /// What the base texture's alpha lacks.
    BaseAlphaLess,
    NormalAlpha,
    /// The colour of one of its own.
    Texture(String),
}

/// Reads `materials/<name>.vmt` and what it patches.
pub fn read(files: &Files, name: &str) -> Option<Vmt> {
    let (shader, pairs) = written(files, name)?;
    Some(understand(shader, &pairs))
}

/// The same file as it is written: the engine's shader and all the values it gets.
pub fn written(files: &Files, name: &str) -> Option<(String, Vec<(String, Value)>)> {
    let name = name.to_ascii_lowercase().replace('\\', "/");
    let name = name.strip_suffix(".vmt").unwrap_or(&name);
    let name = name.strip_prefix("materials/").unwrap_or(name);
    merged(files, &format!("materials/{name}.vmt"), 0)
}

fn merged(files: &Files, path: &str, depth: usize) -> Option<(String, Vec<(String, Value)>)> {
    let (shader, value) = parse(&files.read(path)?).into_iter().next()?;
    let Value::Block(pairs) = value else { return None };
    if shader != "patch" {
        return Some((shader, pairs));
    }
    // A patch takes another file and sets some of its values (a map's cubemaps and water come this way)
    let include = pairs.iter().find_map(|(key, value)| match value {
        Value::Text(text) if key == "include" => Some(text.clone()),
        _ => None,
    })?;
    if depth > 8 {
        return None;
    }
    let (shader, mut base) = merged(files, &include, depth + 1)?;
    for (key, value) in pairs {
        if let Value::Block(changes) = value
            && matches!(key.as_str(), "insert" | "replace")
        {
            for change in changes {
                base.retain(|(old, _)| *old != change.0);
                base.push(change);
            }
        }
    }
    Some((shader, base))
}

/// Numbers out of `.5`, `[1 .5 0]` (from 0 to 1) or `{255 128 0}` (from 0 to 255).
fn numbers(text: &str) -> Vec<f32> {
    let most = if text.trim_start().starts_with('{') { 255.0 } else { 1.0 };
    text.split(|c: char| c.is_whitespace() || "[]{}\"".contains(c))
        .filter_map(|part| part.parse::<f32>().ok())
        .filter(|value| value.is_finite())
        .map(|value| value / most)
        .collect()
}

fn understand(shader: String, pairs: &[(String, Value)]) -> Vmt {
    let text = |key: &str| {
        pairs.iter().rev().find_map(|(name, value)| match value {
            Value::Text(text) if name == key && !text.is_empty() => Some(text.as_str()),
            _ => None,
        })
    };
    let number = |key: &str| text(key).and_then(|text| numbers(text).first().copied());
    let on = |key: &str| number(key).is_some_and(|value| value != 0.0);
    let color = |key: &str| match text(key).map(numbers).as_deref() {
        Some([r, g, b, ..]) => [*r, *g, *b],
        Some([all]) => [*all; 3],
        _ => [1.0; 3],
    };
    let (one, two) = (color("$color"), color("$color2"));
    let texture = |key: &str| text(key).map(|name| name.to_ascii_lowercase().replace('\\', "/"));
    // It shows what is behind it, bent: as clear as glass is, until light is bent here too
    let bends = shader == "refract" && text("$basetexture").is_none();
    let blend = if bends {
        Blend::Alpha
    } else if on("$additive") {
        Blend::Add
    } else if on("$alphatest") {
        Blend::Cutout(number("$alphatestreference").filter(|value| *value > 0.0).unwrap_or(0.5))
    } else if on("$translucent") || number("$alpha").is_some_and(|alpha| alpha < 1.0) {
        Blend::Alpha
    } else {
        Blend::None
    };
    // The engine's fog under water grows evenly from start to end; light's way is by halves
    let half = match (number("$fogstart"), number("$fogend")) {
        (Some(start), Some(end)) if start + end > 2.0 => Some((start + end) / 2.0),
        _ => None,
    };
    let medium = half.filter(|_| shader == "water" && on("$fogenable")).map(|half| Medium {
        color: color("$fogcolor"),
        half,
        leaving: number("$abovewater") == Some(0.0),
    });
    let mirrored = text("$envmap").map(|_| color("$envmaptint").into_iter().fold(0.0, f32::max));
    let mirrored = if bends { Some(1.0) } else { mirrored };
    let power = number("$phongexponent").filter(|power| *power > 0.0);
    let highlight = on("$phong") && number("$phongboost") != Some(0.0);
    let highlight = highlight.then(|| Highlight {
        power: power.unwrap_or(5.0),
        powers: texture("$phongexponenttexture").filter(|_| power.is_none()),
        by: match on("$basemapalphaphongmask") {
            true => Mirrored::BaseAlpha,
            false => Mirrored::NormalAlpha,
        },
    });
    Vmt {
        medium,
        mirrored: mirrored.filter(|tint| *tint > 0.0),
        mirrored_by: match texture("$envmapmask") {
            Some(own) => Some(Mirrored::Texture(own)),
            None if on("$normalmapalphaenvmapmask") => Some(Mirrored::NormalAlpha),
            None => on("$basealphaenvmapmask").then_some(Mirrored::BaseAlphaLess),
        },
        base: texture("$basetexture"),
        base2: texture("$basetexture2"),
        normal: texture("$bumpmap").or_else(|| texture("$normalmap")),
        normal2: texture("$bumpmap2"),
        sides: on("$ssbump"),
        mixed: texture("$blendmodulatetexture"),
        highlight,
        blend,
        two_sided: on("$nocull"),
        lies_on: on("$decal"),
        color: std::array::from_fn(|i| one[i] * two[i]),
        alpha: if bends { 0.0 } else { number("$alpha").unwrap_or(1.0) },
        // (a picture of its own for that is not read yet)
        self_lit: on("$selfillum") && texture("$selfillummask").is_none(),
        unlit: shader.starts_with("unlit") || shader == "sky",
        invisible: on("$no_draw") || on("%compilenodraw"),
        shader,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn blend_and_color() {
        let read = |text: &str| {
            let (shader, value) = parse(text.as_bytes()).remove(0);
            let Value::Block(pairs) = value else { panic!() };
            understand(shader, &pairs)
        };
        let glass = read(
            "LightmappedGeneric { $basetexture \"Glass\\A\" $translucent 1 $color \"{255 0 51}\" }",
        );
        assert_eq!(glass.base.as_deref(), Some("glass/a"));
        assert_eq!(glass.blend, Blend::Alpha);
        assert_eq!(glass.color, [1.0, 0.0, 0.2]);
        assert_eq!(glass.mirrored, None);
        let pane = read("LightmappedGeneric { $envmap env_cubemap $envmaptint \"[.1 .3 .2]\" }");
        assert_eq!((pane.mirrored, pane.mirrored_by), (Some(0.3), None));
        let bent = read("Refract { $normalmap \"a/b\" $refractamount .1 }");
        assert_eq!((bent.blend, bent.alpha, bent.mirrored), (Blend::Alpha, 0.0, Some(1.0)));
        let fence = read("VertexLitGeneric { $alphatest 1 $alphatestreference .3 }");
        assert_eq!(fence.blend, Blend::Cutout(0.3));
        let lake = read(
            "Water { $abovewater 0 $fogenable 1 $fogcolor \"{51 0 255}\" $fogstart -100 $fogend 500 }",
        );
        let deep = Medium { color: [0.2, 0.0, 1.0], half: 200.0, leaving: true };
        assert_eq!(lake.medium, Some(deep));
        let gun = read("VertexLitGeneric { $bumpmap a/n $phong 1 $phongexponenttexture a/e }");
        let shines = gun.highlight.unwrap();
        assert_eq!((shines.powers.as_deref(), shines.by), (Some("a/e"), Mirrored::NormalAlpha));
        let coat = read("VertexLitGeneric { $phong 1 $phongexponent 30 $basemapalphaphongmask 1 }");
        let shines = coat.highlight.unwrap();
        assert_eq!((shines.power, shines.powers, shines.by), (30.0, None, Mirrored::BaseAlpha));
    }
}
