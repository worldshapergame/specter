//! The menu is a view over the registered knobs. Each knob gets one location.
//! Settings, presets and the environment continue to use the original names.

use specter_settings::{KNOBS, Knob};
use std::sync::OnceLock;

pub(super) struct Page {
    pub title: &'static str,
    pub summary: &'static str,
    pub groups: Vec<Group>,
}

pub(super) struct Group {
    pub title: &'static str,
    pub items: Vec<Item>,
}

pub(super) struct Item {
    pub knob: &'static Knob,
    pub page: &'static str,
    pub group: &'static str,
    pub path: String,
    label: String,
    words: String,
}

const GENERAL: &str = "General";
const PICTURE: &str = "Picture";
const LIGHT: &str = "Light";
const FRAMES: &str = "Frames";
const NEURAL: &str = "Neural renderer";
const VIEW: &str = "Eye & camera";
const SOUND: &str = "Sound";

const PAGES: &[(&str, &str)] = &[
    (GENERAL, "Specter, menu look and display profile"),
    (PICTURE, "Resolution, colour and surfaces"),
    (LIGHT, "Path tracing, reflections and caustics"),
    (FRAMES, "FPS, latency and frame generation"),
    (NEURAL, "Passes, resolution and detail"),
    (VIEW, "Field of view, glare, focus and noise"),
    (SOUND, "Playback, acoustics and fly-bys"),
];

// Unspecified knobs inherit their existing section. New sections still have
// a home under General until they warrant a separate page.
fn location(knob: &Knob) -> (&'static str, &'static str) {
    let name = knob.name;
    match knob.section {
        "Picture" => (PICTURE, match name {
            "SPECTER_SHARP" => "Surfaces",
            "SPECTER_SCREEN" | "SPECTER_ROOM" => "Display light",
            "SPECTER_TONEMAP" | "SPECTER_SATURATION" | "SPECTER_NIGHT_COLOUR"
            | "SPECTER_LUT" | "SPECTER_EXPOSURE" => "Tone & colour",
            _ => "Resolution & clarity",
        }),
        "Surfaces" => (PICTURE, "Surfaces"),
        "Light" => (LIGHT, match name {
            "SPECTER_SCREEN_PATHS" | "SPECTER_SCREEN_SIZE" | "SPECTER_SCREEN_REFLECTIONS"
            | "SPECTER_WORLD_SUN_SHADOWS" | "SPECTER_CUBEMAP_FILL" => "Screen space",
            "SPECTER_CAUSTICS" | "SPECTER_PARTS" => "Caustics",
            _ => "Tracing",
        }),
        "Frames" => (FRAMES, match name {
            "SPECTER_FRAMEGEN" | "SPECTER_FRAMEGEN_BY" | "SPECTER_WARP"
            | "SPECTER_PRESENT" => "Presentation",
            _ => "Timing & latency",
        }),
        "Neural renderer" => (NEURAL, ""),
        "Eye" | "Camera" => (VIEW, match name {
            "SPECTER_VIEWER" | "SPECTER_BLUR" | "SPECTER_WIDE" | "SPECTER_LENS"
            | "SPECTER_FOV" => "View & motion",
            "SPECTER_GLARE" | "SPECTER_GLARE_SHAPE" | "SPECTER_HALO"
            | "SPECTER_CORONA" => "Glare & halos",
            "SPECTER_SENSOR" | "SPECTER_NOISE" | "SPECTER_NOISE_MAX" => "Sensor",
            _ if knob.section == "Eye" => "Eye response",
            _ => "Lens & focus",
        }),
        "Sound" => (SOUND, match name {
            "SPECTER_AUDIO_ECHO" | "SPECTER_AUDIO_WAVES" | "SPECTER_AUDIO_HZ" => "Acoustics",
            "SPECTER_FLYBY" | "SPECTER_FLYBY_CAP" => "Fly-bys",
            _ => "Playback",
        }),
        _ => (GENERAL, ""),
    }
}

// Also accept familiar names that are absent from the label or the storage key.
fn keywords(name: &str) -> &'static str {
    match name {
        "SPECTER_ON" => "enable disable compare original master game",
        "SPECTER_MENU_LOOK" => "appearance theme glass plain liquid caustics",
        "SPECTER_DISPLAY" => "monitor colour calibration profile gamma srgb icc",
        "SPECTER_LIVE" => "developer hot reload directory",
        "SPECTER_MODEL" => "nvidia dlss rr denoise denoiser reconstruction",
        "SPECTER_SCALE" => "trace scale render resolution native",
        "SPECTER_SHARP" => "texture mip bias",
        "SPECTER_SHARPEN" | "SPECTER_SHARPNESS" => "sharpener sharpening crisp edges",
        "SPECTER_SCREEN" => "brightness luminance nits monitor",
        "SPECTER_ROOM" => "brightness ambient monitor",
        "SPECTER_TONEMAP" | "SPECTER_EXPOSURE" => "brightness contrast hdr",
        "SPECTER_NIGHT_COLOUR" => "darkness saturation",
        "SPECTER_LUT" => "grading lookup",
        "SPECTER_JITTER" => "antialiasing aa temporal",
        "SPECTER_ANORIX" => "ai denoise denoiser",
        "SPECTER_ANORIX_STACK" => "iterations repeat count",
        "SPECTER_ANORIX_COLOUR" => "saturation",
        "SPECTER_ANORIX_MODE" => "preset",
        "SPECTER_FRAMEGEN" | "SPECTER_FRAMEGEN_BY" => "fg interpolation generated dlss fsr fps",
        "SPECTER_VSYNC" => "v sync tearing fps refresh",
        "SPECTER_FRAMECAP" | "SPECTER_CAP_RATE" => "fps limit frame rate refresh",
        "SPECTER_LOW_LATENCY" => "reflex input lag anti lag",
        "SPECTER_PRESENT" => "dxvk presenter",
        "SPECTER_WARP" => "mouse reprojection",
        "SPECTER_PATH_TRACING" => "pt indirect global illumination gi bounces",
        "SPECTER_SCREEN_PATHS" => "ssgi screenspace shadows indirect performance",
        "SPECTER_SCREEN_SIZE" => "fast custom screenspace resolution scale performance",
        "SPECTER_WORLD_SUN_SHADOWS" => "sunlight shadow world space ray traced screenspace fast offscreen",
        "SPECTER_SCREEN_REFLECTIONS" => "ssr screenspace mirror glass glossy",
        "SPECTER_CUBEMAP_FILL" => "ssr reflection reflections mirrors probes environment gaps offscreen",
        "SPECTER_LIGHT" => "lighting mode reference truth",
        "SPECTER_CAUSTICS" => "bent caustic rays photons prism water glass",
        "SPECTER_PARTS" => "dispersion splitting prism spectrum glass",
        "SPECTER_VIEWER" => "viewer both",
        "SPECTER_EYE_BRIGHTER" | "SPECTER_EYE_DARKER" => "adaptation exposure",
        "SPECTER_PUPIL_OPENS" | "SPECTER_PUPIL_CLOSES" => "adaptation iris",
        "SPECTER_FOV" | "SPECTER_WIDE" | "SPECTER_LENS" => "field of view fov panini widescreen",
        "SPECTER_DOF" | "SPECTER_FOCUS" => "blur bokeh depth of field",
        "SPECTER_BLADES" => "aperture",
        "SPECTER_GLARE" | "SPECTER_HALO" | "SPECTER_CORONA" => "bloom flare sun rays",
        "SPECTER_GHOSTS" => "flare reflection",
        "SPECTER_VIGNETTE" => "dark edges",
        "SPECTER_NOISE" | "SPECTER_NOISE_MAX" => "grain camera",
        "SPECTER_NET" => "recognizer identify material ai",
        "SPECTER_FINER" => "texture upscaling",
        "SPECTER_DEPTH" => "parallax height relief displacement",
        "SPECTER_AUDIO" => "mixer enable disable simulation",
        "SPECTER_SEE_SOUND" => "visualize visualise waves",
        "SPECTER_AUDIO_GAIN" => "volume loudness",
        "SPECTER_AUDIO_ECHO" => "echo room",
        "SPECTER_AUDIO_BINAURAL" => "headphones stereo spatial hrtf",
        "SPECTER_AUDIO_HZ" => "frequency rate",
        "SPECTER_FLYBY" | "SPECTER_FLYBY_CAP" => "flyby whoosh wind air",
        _ => "",
    }
}

fn normalized(text: &str) -> String {
    text.to_lowercase().replace("color", "colour")
        .replace(['_', '-', '&', '/'], " ")
        .split_whitespace().collect::<Vec<_>>().join(" ")
}

pub(super) fn pages() -> &'static [Page] {
    static ALL: OnceLock<Vec<Page>> = OnceLock::new();
    ALL.get_or_init(|| {
        let mut pages: Vec<_> = PAGES.iter().map(|&(title, summary)| Page {
            title, summary, groups: Vec::new(),
        }).collect();
        for knob in KNOBS {
            let (page, group) = location(knob);
            let groups = &mut pages.iter_mut().find(|p| p.title == page).unwrap().groups;
            if !groups.iter().any(|g| g.title == group) {
                groups.push(Group { title: group, items: Vec::new() });
            }
            let items = &mut groups.iter_mut().find(|g| g.title == group).unwrap().items;
            let path = if group.is_empty() { page.into() } else { format!("{page}  >  {group}") };
            let label = normalized(knob.label);
            let key = knob.name.trim_start_matches("SPECTER_");
            let words = normalized(&format!("{} {page} {group} {key} {label} {}", knob.section, keywords(knob.name)));
            items.push(Item { knob, page, group, path, label, words });
        }
        pages
    })
}

pub(super) fn search(text: &str) -> Vec<&'static Item> {
    let query = normalized(text);
    if query.is_empty() {
        return Vec::new();
    }
    let mut found = Vec::new();
    for item in pages().iter().flat_map(|p| &p.groups).flat_map(|g| &g.items) {
        let rank = if item.label == query || item.knob.name.eq_ignore_ascii_case(text.trim()) {
            0
        } else if item.label.starts_with(&query) {
            1
        } else if item.label.contains(&query) {
            2
        } else if query.split_whitespace().all(|word| item.words.contains(word)) {
            3
        } else {
            continue;
        };
        found.push((rank, item));
    }
    found.sort_by_key(|(rank, _)| *rank);
    found.into_iter().map(|(_, item)| item).collect()
}
