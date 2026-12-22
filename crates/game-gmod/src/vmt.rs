//! Valve's material files: which textures a surface has and how the engine blends it. Only what the draw itself would
//! show informs appearance. The physical surface is carried separately for acoustic transport.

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
    /// What is behind is multiplied by twice the colour, on the screen's curve: its middle grey lets all through.
    Twice,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Vmt {
    /// The engine's shader, in lower case.
    pub shader: String,
    /// Explicit physical property from the resolved material, including patch overrides.
    pub surface_property: Option<String>,
    pub base: Option<String>,
    /// The second texture of a surface that blends two by its vertices' alpha.
    pub base2: Option<String>,
    pub normal: Option<String>,
    pub normal2: Option<String>,
    /// Those say how much light comes from each of three sides, whatever their files say.
    pub sides: bool,
    /// Says where the second texture begins sooner or later.
    pub mixed: Option<String>,
    /// Lies over the textures, so often for each time that they do, and so much of it counts.
    pub detail: Option<(String, f32, f32)>,
    /// Where on its textures a place is, by where its vertices say it is: two rows, and then how far it is moved.
    pub placed: Option<[[f32; 3]; 2]>,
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
    /// Normal-incidence reflectance derived from the optical material.
    /// The cubemap tint is an artistic gain, not a Fresnel measurement.
    pub dielectric: Option<f32>,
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

/// A change of texture coordinates, written as `center .5 .5 scale 2 2 rotate 90 translate 0 0`; none if it changes
/// nothing.
fn placed(text: &str) -> Option<[[f32; 3]; 2]> {
    let words: Vec<&str> = text
        .split(|c: char| c.is_whitespace() || "[]\"".contains(c))
        .filter(|w| !w.is_empty())
        .collect();
    let after = |name: &str, other: [f32; 2]| -> [f32; 2] {
        let Some(at) = words.iter().position(|word| word.eq_ignore_ascii_case(name)) else {
            return other;
        };
        let mut values = words[at + 1..].iter().map_while(|word| word.parse::<f32>().ok());
        match (values.next(), values.next()) {
            (Some(a), b) if a.is_finite() => [a, b.filter(|b| b.is_finite()).unwrap_or(a)],
            _ => other,
        }
    };
    let (center, scale) = (after("center", [0.5; 2]), after("scale", [1.0; 2]));
    let (moved, angle) = (after("translate", [0.0; 2]), after("rotate", [0.0; 2])[0]);
    let (sin, cos) = angle.to_radians().sin_cos();
    let turned = [[cos * scale[0], -sin * scale[1]], [sin * scale[0], cos * scale[1]]];
    // It is scaled and turned around its center. (To move it by whole textures changes nothing)
    let rows = std::array::from_fn(|i| {
        let [u, v] = turned[i];
        [u, v, (center[i] + moved[i] - u * center[0] - v * center[1]).rem_euclid(1.0)]
    });
    (rows != [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0]]).then_some(rows)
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
    // A refracting shader may carry a colour texture as well as a normal map.
    // None of those textures is evidence of opaque coverage.
    let bends = shader == "refract";
    let filter = if bends { color("$refracttint") } else { [1.0; 3] };
    let blend = if bends {
        Blend::Alpha
    } else if shader == "decalmodulate" {
        Blend::Twice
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
    // With full contrast the engine shows the square of what is mirrored. Rooms are about a fourth as bright as white, so
    // all but lamps is hardly seen then: that is how plaster and rock are drawn, and nobody takes them for polished
    let contrast = number("$envmapcontrast").unwrap_or(0.0).clamp(0.0, 1.0);
    let mirrored = text("$envmap").map(|_| color("$envmaptint").into_iter().fold(0.0, f32::max));
    let mirrored = mirrored.map(|tint| tint * (1.0 - 0.75 * contrast));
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
    // Surface *class* and shader declarations, never asset or map names.
    let dielectric = text("$surfaceprop").is_some_and(|class| {
        let class = class.trim().to_ascii_lowercase();
        class.starts_with("glass") || class.starts_with("crystal")
    });
    let index = number("$ior")
        .filter(|n| (1.0..=3.0).contains(n))
        .or_else(|| (dielectric || bends).then_some(1.5));
    Vmt {
        surface_property: text("$surfaceprop").map(str::to_owned),
        medium,
        dielectric: index.map(|n| ((n - 1.0) / (n + 1.0)).powi(2)),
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
        // (there are other ways to lay it over, which hardly anyone uses)
        detail: texture("$detail")
            .filter(|_| number("$detailblendmode").unwrap_or(0.0) == 0.0)
            .map(|name| {
                let often = number("$detailscale").filter(|often| *often != 0.0).unwrap_or(4.0);
                (name, often, number("$detailblendfactor").unwrap_or(1.0))
            }),
        placed: text("$basetexturetransform").and_then(placed),
        highlight,
        blend,
        two_sided: on("$nocull"),
        lies_on: on("$decal"),
        color: std::array::from_fn(|i| one[i] * two[i] * filter[i]),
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
    fn where_textures_lie() {
        assert_eq!(placed("center .5 .5 scale 1 1 rotate 0 translate 3 -6"), None);
        assert_eq!(placed("nothing that is known"), None);
        let twice = placed("center 0 0 scale 2 2 rotate 0 translate 0 .25").expect("a change");
        assert_eq!(twice, [[2.0, 0.0, 0.0], [0.0, 2.0, 0.25]]);
        let around = placed("center .5 .5 scale 1.5 rotate 90 translate 0 0").expect("a change");
        let at = |[u, v]: [f32; 2]| around.map(|[a, b, c]| (a * u + b * v + c).rem_euclid(1.0));
        // The middle stays where it is
        assert!(at([0.5; 2]).iter().all(|place| (place - 0.5).abs() < 1e-5));
        assert!((at([0.7, 0.5])[0] - 0.5).abs() < 1e-5 && (at([0.7, 0.5])[1] - 0.8).abs() < 1e-5);
    }

    #[test]
    fn more_laid_over_a_texture() {
        let read = |pairs: &[(&str, &str)]| {
            let pairs = pairs
                .iter()
                .map(|(key, value)| ((*key).to_owned(), Value::Text((*value).to_owned())));
            understand("lightmappedgeneric".into(), &pairs.collect::<Vec<_>>()).detail
        };
        assert_eq!(read(&[("$detail", "Detail\\Noise")]), Some(("detail/noise".into(), 4.0, 1.0)));
        let all = [("$detail", "a"), ("$detailscale", ".12"), ("$detailblendfactor", "0.5")];
        assert_eq!(read(&all), Some(("a".into(), 0.12, 0.5)));
        assert_eq!(read(&[("$detail", "a"), ("$detailblendmode", "7")]), None);
    }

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
        let blood = read("DecalModulate { $basetexture \"decals/blood1\" $decal 1 }");
        assert_eq!((blood.blend, blood.lies_on), (Blend::Twice, true));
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
