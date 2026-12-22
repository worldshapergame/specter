//! The menu itself: what it shows, where, and what pressing on it does. It is drawn anew only when something on it
//! changed, and the frame times ten times a second; the cursor is drawn on the card, so moving it costs nothing here.
//!
//! How it looks and behaves follows WorldShaper's interface rules (docs/contracts/ui.md there): every mark is the
//! opposing ink at a coverage of a small fixed vocabulary, sections start folded and fold again when the menu opens
//! again, a press springs back over 0.34 s, the caret breathes once a second, the help of what is pointed at shows
//! after the pointer rests a third of a second, and a refusal is said in red for 2.5 s while the value stays as it was.
//! Any number may be typed: one past what makes a difference is taken as the nearest that does, and that is said.

mod catalog;

use catalog::{Item, pages};
use crate::canvas::{Canvas, Mark};
use crate::input::Event;
use crate::text::{Fonts, Style};
use crate::times::{self, Times};
use specter_settings::{self as settings, Effect, Kind, Knob, Values, knobs::short};
use std::collections::{BTreeSet, HashMap};
use std::time::{Duration, Instant};

const REST: Duration = Duration::from_millis(330);
const SAID_FOR: Duration = Duration::from_millis(2500);
const SPRING: Duration = Duration::from_millis(340);
const DOUBLE: Duration = Duration::from_millis(450);
const SEARCH_HEIGHT: f32 = 41.0;
const TIMES_EVERY: Duration = Duration::from_millis(100);

// How much the ink covers, for each kind of mark
const HOVER: f32 = 0.07;
const HELD: f32 = 0.16;
const SELECTED: f32 = 0.20;
const PANEL_EDGE: f32 = 0.45;
const TRACK: f32 = 0.30;
const FILL: f32 = 0.34;
/// A slider's track up to its value: set, and left as it usually is.
const TRACK_SET: f32 = 0.85;
const TRACK_USUAL: f32 = 0.55;
const HANDLE: f32 = 0.95;
const TOGGLE_TRACK: f32 = 0.12;
const TOGGLE_EDGE: f32 = 0.35;
const QUIET: f32 = 0.55;
const DISABLED: f32 = 0.35;
const DIVIDER: f32 = 0.22;
const HEADER: f32 = 0.10;
const THUMB: f32 = 0.30;
/// The ink over a knob's faces, to show its shape where nothing behind shows them.
const KNOB_VEIL: f32 = 0.25;

/// How far the panel's corners are cut off.
const CUT: f32 = 10.0;
/// How wide the plain panel's rim of faces is (menu.slang's RIM_OUTER and RIM_INNER): rows lie inside it.
const RIM: f32 = 10.0;
/// How wide the frame of the liquid and caustics looks is (menu.slang's frame): rows lie inside it.
const FRAME: f32 = 16.0;
/// How far a plate reaches round its words, and how far its corners are cut.
const PLATE_PAD: f32 = 4.0;
const PLATE_CUT: f32 = 3.0;
/// The small things cut in the crystal: how steeply their faces lean (sines: 30 degrees for plaques, 40 for knobs and
/// switches) and how wide their rings of faces are.
const PLAQUE_LEAN: f32 = 0.5;
const KNOB_LEAN: f32 = 0.642_787_6;
const PLAQUE_FACES: f32 = 2.0;
const KNOB_FACES: f32 = 2.0;

/// What a place on the menu does.
#[derive(Clone, Debug, PartialEq)]
pub enum Hit {
    Section(&'static str),
    Group(&'static str),
    Back,
    Search,
    Clear,
    Jump(&'static str),
    /// A knob's row: a toggle switches, a choice goes to the next one.
    Knob(&'static str),
    /// A number's track, to drag.
    Slider(&'static str),
    /// A value's text, to type.
    Value(&'static str),
    Preset(String),
    /// Deletes the preset.
    Forget(String),
    /// Everything back as if never set.
    Default,
    /// One knob back as if never set.
    Unset(&'static str),
    SaveAs,
    ExportLogs,
}

impl Hit {
    /// The knob this is a part of.
    fn knob(&self) -> Option<&'static str> {
        match *self {
            Hit::Knob(name) | Hit::Slider(name) | Hit::Value(name) | Hit::Unset(name) => Some(name),
            _ => None,
        }
    }
}

struct Spot {
    area: [f32; 4],
    hit: Hit,
}

#[derive(Clone, Debug, PartialEq)]
enum Typed {
    Search,
    Knob(&'static str),
    Preset,
}

struct Edit {
    what: Typed,
    text: String,
    /// In letters.
    caret: usize,
    /// Since the last key: the caret shows whole then.
    since: Instant,
}

/// Something the menu says for a while at its foot.
struct Said {
    text: String,
    refused: bool,
    when: Instant,
}

pub struct Ui {
    pub canvas: Canvas,
    fonts: Fonts,
    screen: (u32, u32),
    scale: f32,
    pointer: (f32, f32),
    /// Where the pointer last came to rest.
    rest: ((f32, f32), Instant),
    spots: Vec<Spot>,
    hover: Option<Hit>,
    held: Option<Hit>,
    dragging: Option<&'static Knob>,
    last_click: Option<(Hit, Instant)>,
    page: Option<&'static str>,
    unfolded: BTreeSet<&'static str>,
    query: String,
    matches: Vec<&'static Item>,
    browse_scroll: f32,
    highlight: Option<&'static str>,
    scroll: f32,
    /// How tall what scrolls is, and how tall the room for it.
    content: (f32, f32),
    editing: Option<Edit>,
    said: Option<Said>,
    preset: Option<String>,
    presets: Vec<String>,
    values: Values,
    generation: u64,
    /// When toggles were switched, for their spring.
    switched: HashMap<&'static str, Instant>,
    dirty: bool,
    moving: bool,
    help_shown: bool,
    times_drawn: Instant,
    /// The spots are being made anew.
    full: bool,
    /// As the look last drawn has them: the frame's width, how far words keep from the panel's sides, and how far
    /// the head is moved down from where the plain look has it.
    frame: f32,
    pad: f32,
    head: f32,
    /// Words lie on plates.
    plates: bool,
}

/// Where a value lies on a slider, 0 to 1.
pub fn place(value: f32, (low, high): (f32, f32), log: bool) -> f32 {
    let place =
        if log { (value / low).ln() / (high / low).ln() } else { (value - low) / (high - low) };
    if place.is_nan() { 0.0 } else { place.clamp(0.0, 1.0) }
}

/// The value at a place on a slider, to three figures.
pub fn value_at(place: f32, (low, high): (f32, f32), log: bool) -> f32 {
    let value = if log { low * (high / low).powf(place) } else { low + (high - low) * place };
    if value == 0.0 {
        return 0.0;
    }
    let figures = 10f32.powi(2 - value.abs().log10().floor() as i32);
    (value * figures).round() / figures
}

fn spring(since: Duration) -> f32 {
    let x = (since.as_secs_f32() / SPRING.as_secs_f32()).min(1.0) - 1.0;
    let back = 1.70158;
    1.0 + (back + 1.0) * x * x * x + back * x * x
}

impl Ui {
    pub fn new(screen: (u32, u32)) -> Result<Self, String> {
        let now = Instant::now();
        let mut ui = Ui {
            canvas: Canvas::new(1, 1),
            fonts: Fonts::new()?,
            screen: (0, 0),
            scale: 1.0,
            pointer: (0.0, 0.0),
            rest: ((0.0, 0.0), now),
            spots: Vec::new(),
            hover: None,
            held: None,
            dragging: None,
            last_click: None,
            page: None,
            unfolded: BTreeSet::new(),
            query: String::new(),
            matches: Vec::new(),
            browse_scroll: 0.0,
            highlight: None,
            scroll: 0.0,
            content: (0.0, 0.0),
            editing: None,
            said: None,
            preset: None,
            presets: Vec::new(),
            values: Values::default(),
            generation: u64::MAX,
            switched: HashMap::new(),
            dirty: true,
            moving: false,
            help_shown: false,
            times_drawn: now,
            full: false,
            frame: RIM,
            pad: 14.0,
            head: 0.0,
            plates: false,
        };
        ui.fit(screen);
        Ok(ui)
    }

    /// The panel on the screen: left, top, width, height.
    pub fn panel(&self) -> [u32; 4] {
        let (width, height) = self.screen;
        let s = self.scale;
        let wide = (width as f32 * 0.30).clamp(380.0 * s, 460.0 * s).min(width as f32 - 24.0 * s);
        let margin = (12.0 * s).round();
        [
            margin as u32,
            margin as u32,
            wide.round().max(64.0) as u32,
            (height as f32 - 2.0 * margin).max(64.0) as u32,
        ]
    }

    pub fn pointer(&self) -> (f32, f32) {
        self.pointer
    }

    pub fn scale(&self) -> f32 {
        self.scale
    }

    /// How far the panel's corners are cut off, in pixels.
    pub fn cut(&self) -> f32 {
        CUT * self.scale
    }

    /// The menu's own look (`SPECTER_MENU_LOOK`): 0 plain frosted glass, 1 liquid, 2 caustics.
    pub fn look(&self) -> u32 {
        match settings::knob("SPECTER_MENU_LOOK").and_then(|knob| self.value(knob)).as_deref() {
            Some("liquid") => 1,
            Some("caustics") => 2,
            _ => 0,
        }
    }

    /// How wide the panel's frame is, in pixels: rows lie inside it.
    pub fn frame_width(&self) -> f32 {
        (if self.look() == 0 { RIM } else { FRAME }) * self.scale
    }

    pub fn typing(&self) -> bool {
        // The menu key still closes search. It types a digit only in a value or preset.
        self.editing.as_ref().is_some_and(|e| e.what != Typed::Search)
    }

    fn fit(&mut self, screen: (u32, u32)) {
        if screen == self.screen {
            return;
        }
        self.screen = screen;
        self.scale = (screen.1 as f32 / 768.0).clamp(0.75, 3.0);
        let [_, _, width, height] = self.panel();
        self.canvas = Canvas::new(width, height);
        self.pointer = (width as f32 * 0.5, height as f32 * 0.3);
        self.dirty = true;
    }

    /// Puts the pointer at this place on the panel, as a test's script asks.
    pub fn place_pointer(&mut self, (x, y): (f32, f32), now: Instant) {
        let [_, _, width, height] = self.panel();
        self.pointer = (x.clamp(0.0, width as f32 - 1.0), y.clamp(0.0, height as f32 - 1.0));
        self.rest = (self.pointer, now);
        if let Some(knob) = self.dragging {
            self.drag(knob, now);
        }
        self.point();
        self.dirty = true;
    }

    /// Puts the pointer on a knob's row, a section's head or a preset, by name, as last drawn; `NAME value`,
    /// `NAME slider` and `NAME default` on those of a knob, `save as` and `default` on those chips.
    pub fn point_at(&mut self, name: &str, now: Instant) -> bool {
        let (name, part) = match name.rsplit_once(' ') {
            Some((name, part)) if ["value", "slider", "default", "as", "open"].contains(&part) => {
                (name, part)
            }
            _ => (name, ""),
        };
        let found = self.spots.iter().find(|spot| match (&spot.hit, part) {
            (Hit::Knob(knob) | Hit::Section(knob) | Hit::Group(knob), "") => *knob == name,
            (Hit::Search, "") => name == "search",
            (Hit::Clear, "") => name == "clear",
            (Hit::Back, "") => name == "back",
            (Hit::Jump(knob), "open") => *knob == name,
            (Hit::Value(knob), "value")
            | (Hit::Slider(knob), "slider")
            | (Hit::Unset(knob), "default") => *knob == name,
            (Hit::Preset(preset), "") => preset == name,
            (Hit::SaveAs, "as") => name == "save",
            (Hit::Default, "") => name == "default",
            (Hit::ExportLogs, "") => name == "export logs",
            _ => false,
        });
        let Some(area) = found.map(|spot| spot.area) else { return false };
        let x =
            if part.is_empty() { area[0] + 40.0 * self.scale } else { (area[0] + area[2]) * 0.5 };
        self.place_pointer((x.min(area[2] - 1.0), (area[1] + area[3]) * 0.5), now);
        true
    }

    /// Scripted navigation also accepts the old section names.
    pub fn unfold(&mut self, name: &str) {
        if let Some(page) = pages().iter().find(|p| p.title == name) {
            self.browse(Some(page.title));
            self.unfolded.extend(page.groups.iter().map(|g| g.title));
        } else if let Some(item) = pages().iter().flat_map(|p| &p.groups).flat_map(|g| &g.items)
            .find(|i| i.group == name || i.knob.section == name)
        {
            self.browse(Some(item.page));
            self.unfolded.insert(item.group);
        }
    }

    fn browse(&mut self, page: Option<&'static str>) {
        self.page = page;
        self.unfolded.clear();
        self.editing = None;
        self.highlight = None;
        self.query.clear();
        self.matches.clear();
        self.scroll = 0.0;
        self.dirty = true;
    }

    fn focus_search(&mut self, now: Instant) {
        self.editing = Some(Edit {
            what: Typed::Search,
            text: self.query.clone(),
            caret: self.query.chars().count(),
            since: now,
        });
        self.dirty = true;
    }

    // Search is a temporary view. Editing a match never loses the query or changes the tree.
    fn filter(&mut self, text: String) {
        if self.query == text {
            return;
        }
        if self.query.is_empty() {
            self.browse_scroll = self.scroll;
        }
        self.matches = catalog::search(&text);
        self.scroll = if text.is_empty() { self.browse_scroll } else { 0.0 };
        self.query = text;
        self.highlight = None;
        self.dirty = true;
    }

    fn jump(&mut self, item: &'static Item) {
        self.browse(Some(item.page));
        self.unfolded.insert(item.group);
        self.highlight = Some(item.knob.name);
        // Keep the selected group on screen even in short game windows.
        let preceding = pages().iter().find(|p| p.title == item.page)
            .and_then(|p| p.groups.iter().position(|g| g.title == item.group)).unwrap_or(0);
        self.scroll = preceding as f32 * 34.0 * self.scale;
    }

    /// The menu was opened: it starts as it was first seen.
    pub fn opened(&mut self, now: Instant) {
        self.browse(None);
        self.last_click = None;
        self.dragging = None;
        self.held = None;
        // (what was said is about the time before)
        self.said = None;
        self.presets = settings::preset_names();
        self.rest = (self.pointer, now);
        self.dirty = true;
    }

    fn say(&mut self, text: impl Into<String>, refused: bool, now: Instant) {
        self.said = Some(Said { text: text.into(), refused, when: now });
        self.dirty = true;
    }

    fn value(&self, knob: &Knob) -> Option<String> {
        if settings::locked(knob.name) {
            std::env::var(knob.name).ok()
        } else {
            self.values.0.get(knob.name).cloned()
        }
    }

    fn set(&mut self, knob: &'static Knob, value: Option<&str>, now: Instant) -> bool {
        match settings::set(knob.name, value) {
            Ok(()) => {
                self.values = settings::values();
                self.dirty = true;
                let later = match knob.effect {
                    Effect::Now => None,
                    Effect::NextMap => Some("on the next map"),
                    Effect::Restart => Some("when the game starts again"),
                };
                if let Some(later) = later {
                    self.say(format!("{} changes {later}", knob.label), false, now);
                }
                true
            }
            Err(settings::Refusal(why)) => {
                self.say(why, true, now);
                false
            }
        }
    }

    /// Takes one thing that happened. False: it asks the menu to close.
    pub fn take(&mut self, event: Event, now: Instant) -> bool {
        match event {
            Event::Toggle => {}
            Event::Move(dx, dy) => {
                let [_, _, width, height] = self.panel();
                self.pointer.0 = (self.pointer.0 + dx as f32).clamp(0.0, width as f32 - 1.0);
                self.pointer.1 = (self.pointer.1 + dy as f32).clamp(0.0, height as f32 - 1.0);
                let (x, y) = self.rest.0;
                if (self.pointer.0 - x).hypot(self.pointer.1 - y) > 3.0 {
                    self.rest = (self.pointer, now);
                    if self.help_shown {
                        self.dirty = true;
                    }
                }
                if let Some(knob) = self.dragging {
                    self.drag(knob, now);
                }
                self.point();
            }
            Event::Button(0, true) => {
                self.point();
                self.held = self.hover.clone();
                let double = matches!(&self.last_click, Some((hit, when))
                    if Some(hit) == self.hover.as_ref() && now.duration_since(*when) < DOUBLE);
                self.last_click = self.hover.clone().map(|hit| (hit, now));
                if self.editing.is_some() && (!matches!(self.hover, Some(Hit::Value(_))) || self.searching()) {
                    self.commit(now);
                }
                match self.hover.clone() {
                    Some(Hit::Slider(name) | Hit::Value(name)) if double => {
                        self.dragging = None;
                        self.edit(name, now);
                    }
                    Some(Hit::Slider(name)) => {
                        if let Some(knob) = settings::knob(name).filter(|_| !settings::locked(name))
                        {
                            self.dragging = Some(knob);
                            self.drag(knob, now);
                        }
                    }
                    _ => {}
                }
                self.dirty = true;
            }
            Event::Button(0, false) => {
                let held = self.held.take();
                self.point();
                let dragged = self.dragging.take().is_some();
                if !dragged
                    && let Some(held) = held
                    && self.hover.as_ref() == Some(&held)
                {
                    self.click(held, now);
                }
                self.dirty = true;
            }
            Event::Button(1, true) => {
                self.point();
                if let Some(name) = self.hover.as_ref().and_then(Hit::knob) {
                    self.unset(name, now);
                }
            }
            Event::Button(..) => {}
            Event::Wheel(notches) => {
                self.scroll -= notches * 60.0 * self.scale;
                self.clamp_scroll();
                self.dirty = true;
            }
            Event::Key(key, letter) => return self.key(key, letter, now),
        }
        true
    }

    fn clamp_scroll(&mut self) {
        let (content, room) = self.content;
        self.scroll = self.scroll.clamp(0.0, (content - room).max(0.0));
    }

    /// What is under the pointer, by the spots of the last drawing.
    fn point(&mut self) {
        let (x, y) = self.pointer;
        let hit = self
            .spots
            .iter()
            .rev()
            .find(|spot| {
                (spot.area[0]..spot.area[2]).contains(&x)
                    && (spot.area[1]..spot.area[3]).contains(&y)
            })
            .map(|spot| spot.hit.clone());
        if hit != self.hover {
            self.hover = hit;
            self.dirty = true;
        }
    }

    fn drag(&mut self, knob: &'static Knob, now: Instant) {
        let Kind::Number { slider, log, .. } = knob.kind else { return };
        let Some(track) = self.spots.iter().find(|spot| spot.hit == Hit::Slider(knob.name)) else {
            return;
        };
        let inset = 6.0 * self.scale;
        let (left, right) = (track.area[0] + inset, track.area[2] - inset);
        let at = ((self.pointer.0 - left) / (right - left).max(1.0)).clamp(0.0, 1.0);
        let value = if knob.name == "SPECTER_ANORIX_SCALE" {
            let ratio = slider.0 + at * (slider.1 - slider.0);
            settings::knobs::anorix_grid([self.screen.0, self.screen.1], ratio).0.to_string()
        } else if knob.name == "SPECTER_ANORIX_STACK" {
            value_at(at, slider, log).round().to_string()
        } else {
            short(value_at(at, slider, log))
        };
        if self.value(knob).as_deref() != Some(&value) {
            self.set(knob, Some(&value), now);
        }
    }

    /// A knob back as if never set, and what that means said.
    fn unset(&mut self, name: &'static str, now: Instant) {
        let Some(knob) = settings::knob(name).filter(|_| !settings::locked(name)) else { return };
        self.editing = None;
        if self.set(knob, None, now) {
            let said = match knob.kind {
                Kind::Number { unset: Some(meaning), .. } => format!("{}: {meaning}", knob.label),
                _ => format!("{} back to default", knob.label),
            };
            self.say(said, false, now);
        }
    }

    fn click(&mut self, hit: Hit, now: Instant) {
        match hit {
            Hit::Section(name) => self.browse(Some(name)),
            Hit::Back => self.browse(None),
            Hit::Search => self.focus_search(now),
            Hit::Clear => {
                self.filter(String::new());
                self.focus_search(now);
            }
            Hit::Jump(name) => {
                if let Some(&item) = self.matches.iter().find(|item| item.knob.name == name) {
                    self.jump(item);
                }
            }
            Hit::Group(name) => {
                self.highlight = None;
                if !self.unfolded.remove(name) {
                    self.unfolded.insert(name);
                }
            }
            Hit::Knob(name) | Hit::Value(name) => {
                let Some(knob) = settings::knob(name).filter(|_| !settings::locked(name)) else {
                    return;
                };
                let value = self.value(knob);
                match knob.kind {
                    Kind::Toggle { on, off } => {
                        let to = if knob.is_on(value.as_deref()) { off } else { on };
                        self.switched.insert(name, now);
                        self.set(knob, to, now);
                    }
                    Kind::Choice(choices) => {
                        let at = choices
                            .iter()
                            .position(|(word, _)| word.as_deref() == value.as_deref());
                        let next = choices[at.map_or(0, |at| (at + 1) % choices.len())].0;
                        self.set(knob, next, now);
                    }
                    Kind::Text => self.edit(name, now),
                    Kind::Number { .. } => {}
                }
            }
            Hit::Slider(_) => {}
            Hit::Preset(name) => match settings::load_preset(&name) {
                Ok(()) => {
                    self.values = settings::values();
                    self.say(format!("Preset {name}"), false, now);
                    self.preset = Some(name);
                }
                Err(error) => self.say(error, true, now),
            },
            Hit::Forget(name) => match settings::delete_preset(&name) {
                Ok(()) => {
                    self.presets = settings::preset_names();
                    if self.preset.as_ref() == Some(&name) {
                        self.preset = None;
                    }
                    self.say(format!("Preset {name} deleted"), false, now);
                }
                Err(error) => self.say(error, true, now),
            },
            Hit::Unset(name) => self.unset(name, now),
            Hit::Default => {
                settings::usual();
                self.values = settings::values();
                self.preset = None;
                self.say("Everything back to default", false, now);
            }
            Hit::ExportLogs => match specter_core::log::export() {
                Ok(()) => self.say("Specter logs saved to Desktop", false, now),
                Err(error) => {
                    specter_core::say!("Could not export logs: {error}");
                    self.say(format!("Could not save logs to Desktop: {error}"), true, now);
                }
            },
            Hit::SaveAs => {
                self.editing =
                    Some(Edit { what: Typed::Preset, text: String::new(), caret: 0, since: now });
            }
        }
        self.dirty = true;
    }

    fn edit(&mut self, name: &'static str, now: Instant) {
        let Some(knob) = settings::knob(name).filter(|_| !settings::locked(name)) else { return };
        let mut text = self.value(knob).unwrap_or_default();
        if let Kind::Number { unit: "%", .. } = knob.kind {
            if let Ok(value) = text.parse::<f32>() {
                text = short(value * 100.0);
            }
        }
        let caret = text.chars().count();
        self.editing = Some(Edit { what: Typed::Knob(name), text, caret, since: now });
        self.dirty = true;
    }

    /// What was typed is taken, or refused and the value stays as it was; a number is always taken.
    fn commit(&mut self, now: Instant) {
        let Some(edit) = self.editing.take() else { return };
        self.dirty = true;
        match edit.what {
            Typed::Search => {}
            Typed::Knob(name) => {
                let Some(knob) = settings::knob(name) else { return };
                let text = edit.text.trim();
                // Percentage controls display whole percents but store ratios, including in presets.
                let ratio = if let Kind::Number { unit: "%", .. } = knob.kind {
                    text.trim_end_matches('%').trim().parse::<f32>().ok().map(|n| (n / 100.0).to_string())
                } else {
                    None
                };
                let text = ratio.as_deref().unwrap_or(text);
                // Any number is taken: past what makes a difference, as the nearest that does, and the player is told
                let fitted = knob.fit(text).ok().filter(|_| !text.is_empty());
                let (text, said) =
                    fitted.map_or((text.to_owned(), None), |(kept, said)| (kept, said));
                let text = if name == "SPECTER_ANORIX_SCALE" && !text.is_empty() {
                    let ratio = text.parse().unwrap_or(knob.usual);
                    settings::knobs::anorix_grid([self.screen.0, self.screen.1], ratio).0.to_string()
                } else {
                    text
                };
                let value = (!text.is_empty()).then_some(text.as_str());
                let set = value == self.value(knob).as_deref() || self.set(knob, value, now);
                if let Some(said) = said.filter(|_| set) {
                    self.say(said, true, now);
                }
            }
            Typed::Preset => match settings::save_preset(&edit.text) {
                Ok(()) => {
                    let name = settings::preset_name(&edit.text).unwrap_or(edit.text);
                    self.presets = settings::preset_names();
                    self.say(format!("Preset {name} kept"), false, now);
                    self.preset = Some(name);
                }
                Err(error) => self.say(error, true, now),
            },
        }
    }

    fn searching(&self) -> bool {
        self.editing.as_ref().is_some_and(|e| e.what == Typed::Search)
    }

    fn key(&mut self, key: u16, letter: Option<char>, now: Instant) -> bool {
        const BACK: u16 = 0x08;
        const ENTER: u16 = 0x0D;
        const ESCAPE: u16 = 0x1B;
        const END: u16 = 0x23;
        const HOME: u16 = 0x24;
        const LEFT: u16 = 0x25;
        const RIGHT: u16 = 0x27;
        const DELETE: u16 = 0x2E;
        if self.editing.is_none() {
            if key == ESCAPE {
                if !self.query.is_empty() {
                    self.filter(String::new());
                } else if self.page.is_some() {
                    self.browse(None);
                } else {
                    return false;
                }
            } else if letter.is_some() || (!self.query.is_empty() && matches!(key, BACK | ENTER)) {
                self.focus_search(now);
            }
        }
        if self.searching() {
            if key == ESCAPE {
                self.editing = None;
                self.filter(String::new());
                self.dirty = true;
                return true;
            }
            if key == ENTER {
                if let Some(&first) = self.matches.first() {
                    self.jump(first);
                }
                return true;
            }
        }
        let Some(edit) = &mut self.editing else { return true };
        self.dirty = true;
        edit.since = now;
        let at = |text: &str, caret: usize| {
            text.char_indices().nth(caret).map_or(text.len(), |(at, _)| at)
        };
        match key {
            ENTER => self.commit(now),
            ESCAPE => self.editing = None,
            BACK if edit.caret > 0 => {
                edit.caret -= 1;
                let from = at(&edit.text, edit.caret);
                edit.text.remove(from);
            }
            DELETE if edit.caret < edit.text.chars().count() => {
                let from = at(&edit.text, edit.caret);
                edit.text.remove(from);
            }
            LEFT => edit.caret = edit.caret.saturating_sub(1),
            RIGHT => edit.caret = (edit.caret + 1).min(edit.text.chars().count()),
            HOME => edit.caret = 0,
            END => edit.caret = edit.text.chars().count(),
            _ => {
                if let Some(letter) = letter.filter(|_| edit.text.len() < 200) {
                    let from = at(&edit.text, edit.caret);
                    edit.text.insert(from, letter);
                    edit.caret += 1;
                }
            }
        }
        if self.searching() {
            if let Some(edit) = &self.editing {
                self.filter(edit.text.clone());
            }
        }
        true
    }

    /// One frame of the open menu: the rows of its picture drawn anew, from the first, if any were.
    pub fn frame(
        &mut self,
        now: Instant,
        screen: (u32, u32),
        times: &Times,
        parts: &[(&'static str, f32)],
        own: f32,
    ) -> Option<(u32, u32)> {
        self.fit(screen);
        let generation = settings::generation();
        if generation != self.generation {
            self.generation = generation;
            self.values = settings::values();
            self.dirty = true;
        }
        if self.said.as_ref().is_some_and(|said| now.duration_since(said.when) > SAID_FOR) {
            self.said = None;
            self.dirty = true;
        }
        let resting = now.duration_since(self.rest.1) >= REST;
        let shows = self.said.is_none() && resting && self.help().is_some();
        if shows != self.help_shown {
            self.dirty = true;
        }
        if self.moving || self.editing.is_some() {
            self.dirty = true;
        }
        if self.dirty {
            self.dirty = false;
            self.full = true;
            self.spots.clear();
            self.paint(now, (0, self.canvas.height), times, parts, own);
            self.full = false;
            self.times_drawn = now;
            let before = self.hover.clone();
            self.point();
            self.dirty |= self.hover != before;
        } else if now.duration_since(self.times_drawn) >= TIMES_EVERY {
            self.times_drawn = now;
            let band = self.times_band();
            self.paint(now, band, times, parts, own);
        }
        self.canvas.take_dirty()
    }

    fn times_band(&self) -> (u32, u32) {
        let s = self.scale;
        let top = self.head + SEARCH_HEIGHT * s;
        ((38.0 * s + top).floor() as u32, (114.0 * s + top).ceil() as u32)
    }

    fn spot(&mut self, area: [f32; 4], hit: Hit) {
        if self.full && self.canvas.visible(area) {
            let clipped = self.canvas.clip(area);
            self.canvas.unclip(clipped);
            // (only the part that can be seen can be pressed)
            let seen = [
                area[0].max(clipped[0]),
                area[1].max(clipped[1]),
                area[2].min(clipped[2]),
                area[3].min(clipped[3]),
            ];
            self.spots.push(Spot { area: seen, hit });
        }
    }

    fn write(&mut self, text: &str, at: (f32, f32), style: Style, amount: f32) -> f32 {
        let wide = self.fonts.draw(&mut self.canvas, text, at, style, Mark::Ink, amount);
        self.plate(at, wide, style);
        wide
    }

    /// The plate under words this wide from `at` on their baseline, in the looks that have them.
    fn plate(&mut self, (x, y): (f32, f32), wide: f32, style: Style) {
        if self.plates && wide > 0.0 {
            let s = self.scale;
            let (side, over) = (PLATE_PAD * s, PLATE_PAD * 0.75 * s);
            let area = [
                x - side,
                y - 0.78 * style.size - over,
                x + wide + side,
                y + 0.26 * style.size + over,
            ];
            self.canvas.plate(area, PLATE_CUT * s, 1.0);
        }
    }

    fn write_right(&mut self, text: &str, right: f32, y: f32, style: Style, amount: f32) -> f32 {
        let wide = self.fonts.width(text, style);
        self.write(text, (right - wide, y), style, amount)
    }

    fn paint(
        &mut self,
        now: Instant,
        band: (u32, u32),
        times: &Times,
        parts: &[(&'static str, f32)],
        own: f32,
    ) {
        self.canvas.begin(band.0, band.1);
        if self.full {
            self.moving = false;
        }
        let s = self.scale;
        let (width, height) = (self.canvas.width as f32, self.canvas.height as f32);
        // (the liquid and caustic looks have a thicker frame, and words on plates inside it)
        let look = self.look();
        let plain = look == 0;
        self.frame = self.frame_width();
        self.pad = if plain { 14.0 * s } else { self.frame + 7.0 * s };
        let (head, tail) = if plain { (0.0, 0.0) } else { (9.0 * s, 14.0 * s) };
        self.head = head;
        self.plates = !plain;
        self.canvas.smooth = look == 1;
        self.canvas.tables = !plain;
        let (pad, frame) = (self.pad, self.frame);
        let cut = self.cut();
        let small = Style::new(11.5 * s);
        self.canvas.cut_rect([0.0, 0.0, width, height], cut, Mark::Glass, 1.0);
        if plain {
            self.canvas.cut_edge([0.0, 0.0, width, height], cut, 1.0, Mark::Rim, PANEL_EDGE);
        }
        // The head
        self.write("Specter", (pad, 25.0 * s + head), Style::new(15.0 * s).bold(), 1.0);
        self.write_right("numpad 8 closes", width - pad, 25.0 * s + head, small, QUIET);
        let label = "Export logs";
        let wide = self.fonts.width(label, small);
        let x = (width - wide) * 0.5;
        let area = [x - 8.0 * s, head + 10.0 * s, x + wide + 8.0 * s, head + 32.0 * s];
        self.canvas.cut_stone(area, 4.0 * s, PLAQUE_FACES * s, PLAQUE_LEAN, 1.0);
        self.wash(area, 4.0 * s, &Hit::ExportLogs);
        self.canvas.cut_edge(area, 4.0 * s, 1.0, Mark::Ink, TOGGLE_EDGE);
        self.spot(area, Hit::ExportLogs);
        self.write(label, (x, 25.0 * s + head), small, 1.0);
        self.paint_search(now);
        self.paint_times(times, parts, own, pad);
        if !self.full {
            return;
        }
        let head = head + SEARCH_HEIGHT * s;
        let divider = |canvas: &mut Canvas, y: f32| {
            canvas.rect([pad, y, width - pad, y + 1.0], Mark::Ink, DIVIDER);
        };
        divider(&mut self.canvas, (114.0 * s + head).round());
        // What scrolls
        let foot = height - 58.0 * s - tail;
        let top = self.paint_heading(118.0 * s + head);
        self.content.1 = (foot - top).max(0.0);
        let outer = self.canvas.clip([0.0, top, width, foot]);
        let start = top - self.scroll;
        let y = self.paint_tree(start, now);
        self.canvas.unclip(outer);
        self.content.0 = y + 8.0 * s - start;
        let previous = self.scroll;
        self.clamp_scroll();
        self.dirty |= self.scroll != previous;
        let (content, room) = self.content;
        // What goes on past an edge fades into it
        let soft = 14.0 * s;
        let words = [Mark::Ink, Mark::Stated];
        if self.scroll > 0.5 {
            self.canvas.fade(top + soft, top, &words);
        }
        if content - self.scroll > room + 0.5 {
            self.canvas.fade(foot - soft, foot, &words);
        }
        if content > room {
            let tall = (room * room / content).max(24.0 * s);
            let from = top + (room - tall) * self.scroll / (content - room);
            self.canvas.rect(
                [width - frame - 2.5 * s, from, width - frame - 0.5 * s, from + tall],
                Mark::Ink,
                THUMB,
            );
        }
        // The foot: what was said, else the help of what is pointed at, else how the menu works
        divider(&mut self.canvas, foot.round());
        self.help_shown = false;
        let help = if let Some(said) = &self.said {
            Some((said.text.clone(), said.refused))
        } else if now.duration_since(self.rest.1) >= REST
            && let Some(help) = self.help()
        {
            self.help_shown = true;
            Some((help, false))
        } else {
            None
        };
        let (text, refused) = help.unwrap_or_else(|| {
            let hint = if !self.query.is_empty() {
                "Edit a result here or click its path to open it. Esc clears the search."
            } else if self.page.is_some() {
                "Double-click a value to type. Right-click to reset. Esc goes back."
            } else {
                "Type to search all settings or choose a category. Esc closes the menu."
            };
            (hint.to_owned(), false)
        });
        let lines = self.fonts.wrap(&text, small, width - 2.0 * pad);
        let mark = if refused { Mark::Stated } else { Mark::Ink };
        for (at, line) in lines.iter().take(3).enumerate() {
            let y = foot + (18.0 + 15.0 * at as f32) * s;
            let wide = self.fonts.draw(
                &mut self.canvas,
                line,
                (pad, y),
                small,
                mark,
                if refused { 1.0 } else { 0.8 },
            );
            self.plate((pad, y), wide, small);
        }
    }

    fn help(&self) -> Option<String> {
        let knob = match self.hover.as_ref()? {
            Hit::Knob(name) | Hit::Slider(name) | Hit::Value(name) => settings::knob(name)?,
            Hit::Section(_) | Hit::Group(_) => return None,
            Hit::Search => return Some("Search by name or keyword. Enter opens the first match.".into()),
            Hit::Clear => return Some("Clear the search and return to where you were.".into()),
            Hit::Back => return Some("Return to all categories.".into()),
            Hit::Jump(_) => return Some("Open this setting in its category.".into()),
            Hit::Preset(name) => {
                return Some(format!("Loads preset {name}: its values replace all set now."));
            }
            Hit::Forget(name) => return Some(format!("Deletes preset {name}.")),
            Hit::Unset(name) => {
                let knob = settings::knob(name)?;
                return Some(match knob.kind {
                    Kind::Number { unset: Some(meaning), .. } => {
                        format!("Back to the default: {meaning}.")
                    }
                    Kind::Number { unit: "%", .. } => {
                        format!("Back to the default, {}%.", short(knob.usual * 100.0))
                    }
                    Kind::Number { unit, .. } => {
                        let usual = format!("{} {unit}", short(knob.usual));
                        format!("Back to the default, {}.", usual.trim_end())
                    }
                    _ => "Back to the default.".into(),
                });
            }
            Hit::Default => {
                return Some("Restore the default picture, renderer and menu settings.".into());
            }
            Hit::ExportLogs => {
                return Some("Saves this session's log to a new folder on your Desktop.".into());
            }
            Hit::SaveAs => return Some("Keeps what is set now under a name you type.".into()),
        };
        Some(if settings::locked(knob.name) {
            format!(
                "Set by the environment ({}), which wins over the menu. {}",
                if knob.name.starts_with("SPECTER_ANORIX") { knob.label } else { knob.name }, knob.help
            )
        } else {
            knob.help.to_owned()
        })
    }

    fn paint_times(&mut self, times: &Times, parts: &[(&'static str, f32)], own: f32, pad: f32) {
        let s = self.scale;
        let width = self.canvas.width as f32;
        let number = Style::new(13.0 * s).bold().tabular();
        let small = Style::new(11.5 * s);
        let head = self.head + SEARCH_HEIGHT * s;
        // (one plate for all of it, the graph too)
        let plates = self.plates;
        if plates {
            let reach = PLATE_PAD * s;
            let area = [pad - reach, 40.0 * s + head, width - pad + reach, 112.0 * s + head];
            self.canvas.plate(area, PLATE_CUT * s, 1.0);
            self.plates = false;
        }
        let y = 54.0 * s + head;
        let mut x = pad;
        if times.count() > 1 {
            let mean = times.mean();
            for (value, label) in [
                (format!("{mean:.1}"), " ms mean    "),
                (format!("{:.1}", times.slowest()), " ms slowest 1%    "),
                (format!("{:.0}", times.fps()), " fps"),
            ] {
                x += self.write(&value, (x, y), number, 1.0);
                x += self.write(label, (x, y), small, QUIET);
            }
        } else {
            self.write("Counting frames…", (x, y), small, QUIET);
        }
        // The last frames, a column each, against the budget of 10 ms (100 fps; the slowest 1% within 12.5)
        let (top, bottom) = (61.0 * s + head, 92.0 * s + head);
        let (left, right) = (pad, width - pad);
        let most = 20.0;
        let height = |ms: f32| bottom - (ms / most).min(1.0) * (bottom - top);
        let column = (right - left) / times::DRAWN as f32;
        let recent: Vec<f32> = times.recent().collect();
        let start = right - column * recent.len() as f32;
        for (at, ms) in recent.iter().enumerate() {
            let x = start + column * at as f32;
            let amount = if *ms > 12.5 { QUIET } else { FILL };
            self.canvas.rect([x, height(*ms), x + column, bottom], Mark::Ink, amount);
        }
        for budget in [10.0, 16.7] {
            let y = height(budget).round();
            self.canvas.rect([left, y, right, y + 1.0], Mark::Ink, DIVIDER);
        }
        self.canvas.rect([left, bottom, right, bottom + 1.0], Mark::Ink, DIVIDER);
        let mut line = String::new();
        if !parts.is_empty() {
            let all: f32 = parts.iter().map(|(_, ms)| ms).sum();
            let each: Vec<String> =
                parts.iter().map(|&(name, ms)| {
                    let label = if name == "anorix" { "neural renderer" } else { name };
                    format!("{label} {ms:.2}")
                }).collect();
            line = format!("card {all:.2} ms: {}", each.join(", "));
        }
        let menu = format!("menu {own:.3} ms");
        let room = right - left - self.fonts.width(&menu, small) - 12.0 * s;
        let line = self.fonts.fit(&line, small, room);
        let y = 107.0 * s + head;
        self.write(&line, (left, y), small, QUIET);
        self.write_right(&menu, right, y, small, QUIET);
        self.plates = plates;
    }

    /// What is pointed at lies on a plaque cut in the crystal (its corners cut off so far), and is washed with ink;
    /// more while it is held.
    fn wash(&mut self, area: [f32; 4], cut: f32, hit: &Hit) {
        if self.hover.as_ref() == Some(hit) {
            let s = self.scale;
            self.canvas.cut_stone(area, cut, PLAQUE_FACES * s, PLAQUE_LEAN, 1.0);
        }
        if self.held.as_ref() == Some(hit) && self.hover.as_ref() == Some(hit) {
            self.canvas.cut_rect(area, cut, Mark::Ink, HELD);
        } else if self.hover.as_ref() == Some(hit) {
            self.canvas.cut_rect(area, cut, Mark::Ink, HOVER);
        }
    }

    fn paint_presets(&mut self, mut y: f32, pad: f32, now: Instant) -> f32 {
        let s = self.scale;
        let width = self.canvas.width as f32;
        let small = Style::new(11.5 * s);
        let body = Style::new(12.5 * s);
        self.write("Presets", (pad, y + 12.0 * s), small, QUIET);
        y += 20.0 * s;
        let tall = 24.0 * s;
        let gap = 6.0 * s;
        let mut x = pad;
        let mut chips: Vec<(String, Hit, bool)> = vec![("Default".into(), Hit::Default, false)];
        for name in self.presets.clone() {
            chips.push((name.clone(), Hit::Preset(name), true));
        }
        let typing = self.editing.as_ref().is_some_and(|edit| edit.what == Typed::Preset);
        chips.push((if typing { String::new() } else { "+ Save as…".into() }, Hit::SaveAs, false));
        let cross = 14.0 * s;
        for (label, hit, deletable) in chips {
            let typed = typing && hit == Hit::SaveAs;
            let text_wide = if typed {
                140.0 * s
            } else {
                let fitted = self.fonts.fit(&label, body, 160.0 * s);
                self.fonts.width(&fitted, body)
            };
            let wide = text_wide + 18.0 * s + if deletable { cross } else { 0.0 };
            if x + wide > width - pad && x > pad {
                x = pad;
                y += tall + gap;
            }
            let area = [x, y, x + wide, y + tall];
            let chosen = match &hit {
                Hit::Preset(name) => self.preset.as_ref() == Some(name),
                Hit::Default => self.preset.is_none() && self.values == settings::defaults(),
                _ => false,
            };
            self.canvas.cut_stone(area, 4.0 * s, PLAQUE_FACES * s, PLAQUE_LEAN, 1.0);
            if chosen {
                self.canvas.cut_rect(area, 4.0 * s, Mark::Ink, SELECTED);
            }
            self.wash(area, 4.0 * s, &hit);
            self.canvas.cut_edge(area, 4.0 * s, 1.0, Mark::Ink, TOGGLE_EDGE);
            self.spot(area, hit.clone());
            let baseline = y + 16.5 * s;
            if typed {
                self.paint_field(area, now);
            } else {
                let label = self.fonts.fit(&label, body, 160.0 * s);
                self.write(&label, (x + 9.0 * s, baseline), body, 1.0);
            }
            if let (true, Hit::Preset(name)) = (deletable, &hit) {
                let forget = Hit::Forget(name.clone());
                let area = [x + wide - cross - 4.0 * s, y, x + wide, y + tall];
                let amount = if self.hover.as_ref() == Some(&forget) { 1.0 } else { QUIET };
                self.spot(area, forget);
                self.write("×", (area[0] + 3.0 * s, baseline), body, amount);
            }
            x += wide + gap;
        }
        y + tall + 10.0 * s
    }

    /// The text being typed, in the box it is typed in.
    fn paint_field(&mut self, area: [f32; 4], now: Instant) {
        let s = self.scale;
        let Some(edit) = &self.editing else { return };
        let (text, caret, since) = (edit.text.clone(), edit.caret, edit.since);
        let body = Style::new(12.5 * s);
        self.canvas.rect(area, Mark::Ink, HEADER);
        let x = area[0] + 6.0 * s;
        let y = (area[1] + area[3]) * 0.5 + 4.5 * s;
        let before: String = text.chars().take(caret).collect();
        let at = x + self.fonts.width(&before, body);
        // (what is typed past the box's end moves left, so the caret stays in it)
        let shift = (at - (area[2] - 6.0 * s)).max(0.0);
        let inner = self.canvas.clip([area[0] + 2.0 * s, area[1], area[2] - 2.0 * s, area[3]]);
        self.write(&text, (x - shift, y), body, 1.0);
        let phase = now.duration_since(since).as_secs_f32();
        let breath = 0.35 + 0.65 * (0.5 + 0.5 * (std::f32::consts::TAU * phase).cos());
        let caret_x = (at - shift).round();
        self.canvas.rect([caret_x, y - 11.0 * s, caret_x + 1.0, y + 2.5 * s], Mark::Ink, breath);
        self.canvas.unclip(inner);
    }

    fn paint_search(&mut self, now: Instant) {
        let s = self.scale;
        let x = self.pad;
        let y = self.head + 40.0 * s;
        let right = self.canvas.width as f32 - x;
        let area = [x, y, right, y + 32.0 * s];
        let focus = self.searching();
        self.canvas.cut_stone(area, 5.0 * s, PLAQUE_FACES * s, PLAQUE_LEAN, 1.0);
        self.canvas.cut_rect(area, 5.0 * s, Mark::Ink, HOVER);
        self.canvas.cut_edge(area, 5.0 * s, 1.0, Mark::Ink, if focus { TRACK_SET } else { PANEL_EDGE });
        self.wash(area, 5.0 * s, &Hit::Search);
        self.spot(area, Hit::Search);
        let baseline = y + 20.5 * s;
        let body = Style::new(13.0 * s);
        self.write("Search", (x + 10.0 * s, baseline), body.bold(), 1.0);
        let split = x + 66.0 * s;
        self.canvas.rect([split, y + 7.0 * s, split + 1.0, y + 25.0 * s], Mark::Ink, TOGGLE_EDGE);
        let left = split + 4.0 * s;
        let end = if self.query.is_empty() { right - 4.0 * s } else { right - 33.0 * s };
        if focus {
            self.paint_field([left, y + 3.0 * s, end, y + 29.0 * s], now);
        } else {
            let empty = self.query.is_empty();
            let text = if empty { "Type a name or keyword" } else { &self.query };
            let shown = self.fonts.fit(text, body, end - left - 12.0 * s);
            self.write(&shown, (left + 6.0 * s, baseline), body, if empty { 0.72 } else { 1.0 });
        }
        if !self.query.is_empty() {
            let clear = [end, y + 1.0, right - 1.0, area[3] - 1.0];
            self.wash(clear, 4.0 * s, &Hit::Clear);
            self.spot(clear, Hit::Clear);
            self.write("\u{00d7}", (right - 22.0 * s, y + 22.0 * s), Style::new(17.0 * s), 1.0);
        }
    }

    /// The back button and search controls stay still while the rows scroll.
    fn paint_heading(&mut self, y: f32) -> f32 {
        let (s, pad) = (self.scale, self.pad);
        let right = self.canvas.width as f32 - pad;
        let base = y + 21.0 * s;
        let title = Style::new(14.0 * s).bold();
        let small = Style::new(12.0 * s);
        if !self.query.is_empty() {
            let n = self.matches.len();
            let heading = match n {
                0 => "No matches".to_owned(),
                1 => "1 result".to_owned(),
                _ => format!("{n} results"),
            };
            self.write(&heading, (pad, base), title, 1.0);
            if n > 0 {
                self.write_right("Click a path to open", right, base, small, 0.72);
            }
        } else if let Some(page) = self.page {
            let area = [pad, y + 1.0 * s, pad + 98.0 * s, y + 31.0 * s];
            self.wash(area, 4.0 * s, &Hit::Back);
            self.spot(area, Hit::Back);
            self.write("\u{2039}  All settings", (pad + 5.0 * s, base), small.bold(), 0.9);
            self.write_right(page, right, base, title, 1.0);
        } else {
            self.write("Settings", (pad, base), title, 1.0);
            let count = settings::KNOBS.len();
            self.write_right(&format!("{count} options"), right, base, small, 0.72);
        }
        y + 35.0 * s
    }

    fn paint_tree(&mut self, mut y: f32, now: Instant) -> f32 {
        let (s, pad) = (self.scale, self.pad);
        let right = self.canvas.width as f32 - pad;
        let small = Style::new(11.5 * s);
        if !self.query.is_empty() {
            if self.matches.is_empty() {
                self.write("Try a shorter word, like FPS or glare.", (pad, y + 23.0 * s), Style::new(13.0 * s), 0.8);
                return y + 40.0 * s;
            }
            for index in 0..self.matches.len() {
                let item = self.matches[index];
                let hit = Hit::Jump(item.knob.name);
                let path = [pad, y, right, y + 24.0 * s];
                if self.canvas.visible(path) {
                    self.wash(path, 3.0 * s, &hit);
                    self.spot(path, hit);
                    self.write(&item.path, (pad + 4.0 * s, y + 16.0 * s), small.bold(), 0.76);
                    self.write_right("Open  \u{203a}", right - 4.0 * s, y + 16.0 * s, small, 0.76);
                }
                y = self.paint_knob(item.knob, path[3], pad + 4.0 * s, now);
                self.canvas.rect([pad, y, right, y + 1.0], Mark::Ink, DIVIDER);
                y += 5.0 * s;
            }
        } else if let Some(page) = self.page.and_then(|name| pages().iter().find(|p| p.title == name)) {
            for group in &page.groups {
                let flat = group.title.is_empty();
                if !flat {
                    let set = group.items.iter().filter(|item| self.values.0.contains_key(item.knob.name)).count();
                    y = self.paint_group(group.title, y, set);
                    if !self.unfolded.contains(group.title) {
                        continue;
                    }
                }
                let left = pad + if flat { 0.0 } else { 14.0 * s };
                for item in &group.items {
                    y = self.paint_knob(item.knob, y, left, now);
                }
                y += 6.0 * s;
            }
        } else {
            for page in pages() {
                let tall = 51.0 * s;
                let hit = Hit::Section(page.title);
                let inside = self.frame + s;
                let area = [inside, y + s, self.canvas.width as f32 - inside, y + tall - 2.0 * s];
                self.canvas.cut_stone(area, 4.0 * s, PLAQUE_FACES * s, PLAQUE_LEAN, 1.0);
                self.wash(area, 4.0 * s, &hit);
                self.spot(area, hit);
                let x = pad + 6.0 * s;
                self.write(page.title, (x, y + 20.0 * s), Style::new(14.0 * s).bold(), 1.0);
                self.write(page.summary, (x, y + 37.0 * s), small, 0.76);
                let set = page.groups.iter().flat_map(|g| &g.items)
                    .filter(|item| self.values.0.contains_key(item.knob.name)).count();
                if set != 0 {
                    self.write_right(&format!("{set} set"), right - 26.0 * s, y + 20.0 * s, small, 0.7);
                }
                self.write_right("\u{203a}", right - 5.0 * s, y + 31.0 * s, Style::new(19.0 * s), 0.88);
                y += tall;
            }
            y = self.paint_presets(y + 12.0 * s, pad, now);
        }
        y
    }

    fn paint_group(&mut self, group: &'static str, y: f32, set: usize) -> f32 {
        let (s, pad) = (self.scale, self.pad);
        let width = self.canvas.width as f32;
        let tall = 34.0 * s;
        let open = self.unfolded.contains(group);
        let hit = Hit::Group(group);
        let inside = self.frame + s;
        let area = [inside, y + s, width - inside, y + tall - s];
        self.canvas.cut_stone(area, 4.0 * s, PLAQUE_FACES * s, PLAQUE_LEAN, 1.0);
        if open {
            self.canvas.cut_rect(area, 4.0 * s, Mark::Ink, HEADER);
        }
        self.wash(area, 4.0 * s, &hit);
        self.spot([area[0], y, area[2], y + tall], hit);
        let baseline = y + 22.0 * s;
        let fold = if open { "\u{25bc}" } else { "\u{25b6}" };
        self.write(fold, (pad + s, baseline - 1.5 * s), Style::new(8.0 * s), QUIET);
        self.write(group, (pad + 16.0 * s, baseline), Style::new(13.0 * s).bold(), 1.0);
        if set > 0 {
            self.write_right(&format!("{set} set"), width - pad, baseline, Style::new(11.5 * s), QUIET);
        }
        y + tall
    }

    fn paint_knob(&mut self, knob: &'static Knob, y: f32, left: f32, now: Instant) -> f32 {
        let s = self.scale;
        let width = self.canvas.width as f32;
        let right = width - self.pad;
        let body = Style::new(13.0 * s);
        let small = Style::new(11.5 * s);
        let locked = settings::locked(knob.name);
        let amount = if locked { DISABLED } else { 1.0 };
        let value = self.value(knob);
        let set = value.is_some();
        let tall = match knob.kind {
            Kind::Number { .. } => 50.0 * s,
            _ => 30.0 * s,
        };
        if !self.canvas.visible([0.0, y, width, y + tall]) {
            return y + tall;
        }
        let inside = self.frame + 1.0 * s;
        let row = [inside, y, width - inside, y + tall];
        let hit = Hit::Knob(knob.name);
        if self.highlight == Some(knob.name) {
            self.canvas.cut_rect(row, 4.0 * s, Mark::Ink, HEADER);
            self.canvas.rect([row[0], y + s, row[0] + 3.0 * s, row[3] - s], Mark::Ink, TRACK_SET);
        }
        if !locked {
            self.wash(row, 4.0 * s, &hit);
        }
        self.spot(row, hit);
        let baseline = y + 19.5 * s;
        let mut x = left + self.write(knob.label, (left, baseline), body, amount);
        let later = match knob.effect {
            Effect::Now => None,
            Effect::NextMap => Some("  next map"),
            Effect::Restart => Some("  restart"),
        };
        if let Some(later) = later {
            x += self.write(later, (x, baseline), small, QUIET * amount);
        }
        let room = (right - x - 12.0 * s).max(0.0);
        let editing = self.editing.as_ref().is_some_and(|edit| edit.what == Typed::Knob(knob.name));
        let field = |wide: f32| [right - wide, y + 4.0 * s, right, y + 26.0 * s];
        match knob.kind {
            Kind::Toggle { .. } => {
                let on = knob.is_on(value.as_deref());
                let (track_w, track_h) = (26.0 * s, 12.0 * s);
                let mid = y + 15.0 * s;
                let track = [right - track_w, mid - track_h * 0.5, right, mid + track_h * 0.5];
                let rounding = track_h * 0.5;
                let inside = (if on { FILL } else { TOGGLE_TRACK }) * amount;
                self.canvas.cut_stone(track, rounding * 0.6, 2.0 * s, PLAQUE_LEAN, 1.0);
                self.canvas.cut_rect(track, rounding * 0.6, Mark::Ink, inside);
                self.canvas.cut_edge(track, rounding * 0.6, 1.0, Mark::Ink, TOGGLE_EDGE * amount);
                let since = self.switched.get(knob.name).map(|when| now.duration_since(*when));
                let sprung = since.map_or(1.0, spring);
                if since.is_some_and(|since| since < SPRING) {
                    self.moving = true;
                }
                let (from, to) = if on { (0.0, 1.0) } else { (1.0, 0.0) };
                let place = from + (to - from) * sprung;
                let travel = track_w - track_h;
                let centre = (track[0] + track_h * 0.5 + travel * place, mid);
                // (an octagon cut as a stone, standing a little proud of the track: a ring of faces round an inked
                // table as large as the plain knob was)
                let radius = track_h * 0.5 + 0.5 * s;
                self.canvas.round_stone(centre, radius, 8, KNOB_FACES * s, KNOB_LEAN, 1.0);
                self.canvas.disc(centre, radius, Mark::Ink, KNOB_VEIL * amount);
                self.canvas.disc(centre, radius - KNOB_FACES * s, Mark::Ink, amount);
            }
            Kind::Choice(choices) => {
                let label = choices.iter().find(|(word, _)| *word == value.as_deref()).map_or_else(
                    || value.clone().unwrap_or_default(),
                    |(_, label)| (*label).to_owned(),
                );
                let shown = self.fonts.fit(&format!("{label}  ›"), body, room);
                self.write_right(
                    &shown,
                    right,
                    baseline,
                    body,
                    if set { amount } else { QUIET * amount },
                );
            }
            Kind::Text => {
                if editing {
                    self.paint_field(field(room.clamp(80.0 * s, 220.0 * s)), now);
                } else {
                    let shown = value.clone().unwrap_or_else(|| "not set".into());
                    let shown = self.fonts.fit(&shown, body, room);
                    let wide = self.write_right(
                        &shown,
                        right,
                        baseline,
                        body,
                        if set { amount } else { QUIET * amount },
                    );
                    self.spot(
                        [right - wide - 4.0 * s, y, right + 4.0 * s, y + 30.0 * s],
                        Hit::Value(knob.name),
                    );
                }
            }
            Kind::Number { slider, log, unit, unset, .. } => {
                let number = value.as_deref().and_then(|text| text.parse::<f32>().ok());
                let grid = (knob.name == "SPECTER_ANORIX_SCALE").then(|| {
                    settings::knobs::anorix_grid([self.screen.0, self.screen.1], number.unwrap_or(knob.usual))
                });
                let number = grid.map(|(ratio, _)| ratio).or(number);
                if editing {
                    self.paint_field(field(room.clamp(80.0 * s, 140.0 * s)), now);
                } else {
                    let shown = match (grid, &value, unset) {
                        (Some((ratio, [w, h])), _, _) => format!("{}%  {w}x{h}", short(ratio * 100.0)),
                        (_, _, _) if knob.name == "SPECTER_ANORIX_STACK" => {
                            let count = number.unwrap_or(knob.usual).round()
                                .clamp(slider.0, slider.1) as u32;
                            if count == 0 { "0 (off)".to_owned() } else { count.to_string() }
                        }
                        (_, Some(text), _) => format!("{text} {unit}"),
                        (_, None, Some(meaning)) => meaning.to_owned(),
                        (_, None, None) => format!("{} {unit}", short(knob.usual)),
                    };
                    let back = set && !locked;
                    let chip =
                        if back { self.fonts.width("Default", small) + 12.0 * s } else { 0.0 };
                    let room = if back { (room - chip - 8.0 * s).max(0.0) } else { room };
                    let shown = self.fonts.fit(&shown, body, room);
                    let amount = if set { amount } else { QUIET * amount };
                    let wide = self.write_right(&shown, right, baseline, body, amount);
                    self.spot(
                        [right - wide - 4.0 * s, y, right + 4.0 * s, y + 26.0 * s],
                        Hit::Value(knob.name),
                    );
                    if back {
                        let hit = Hit::Unset(knob.name);
                        let end = right - wide - 8.0 * s;
                        let area = [end - chip, y + 6.0 * s, end, y + 24.0 * s];
                        self.canvas.cut_stone(area, 3.0 * s, 1.5 * s, PLAQUE_LEAN, 1.0);
                        self.wash(area, 3.0 * s, &hit);
                        self.canvas.cut_edge(area, 3.0 * s, 1.0, Mark::Ink, TOGGLE_EDGE);
                        let lit = if self.hover.as_ref() == Some(&hit) { 1.0 } else { QUIET };
                        self.write("Default", (area[0] + 6.0 * s, y + 19.0 * s), small, lit);
                        self.spot(area, hit);
                    }
                }
                // The track, filled up to the value, and its handle
                let inset = 6.0 * s;
                let (start, end) = (left, right);
                let mid = (y + 38.0 * s).round();
                let at = place(number.unwrap_or(knob.usual), slider, log);
                let handle = start + inset + (end - start - 2.0 * inset) * at;
                // (on a plate of its own in the looks that have them, as words are, to stand out of the colours)
                let half = (1.5 * s).max(1.0);
                if self.plates {
                    let reach = 3.0 * s;
                    let area = [
                        start + inset - reach,
                        mid - half - reach,
                        end - inset + reach,
                        mid + half + reach,
                    ];
                    self.canvas.plate(area, PLATE_CUT * s, 1.0);
                }
                self.canvas.rect(
                    [start + inset, mid - half, end - inset, mid + half],
                    Mark::Ink,
                    TRACK * amount,
                );
                let fill = if set { TRACK_SET } else { TRACK_USUAL };
                self.canvas.rect(
                    [start + inset, mid - half, handle, mid + half],
                    Mark::Ink,
                    fill * amount,
                );
                // (cut as a stone: a ring of faces round an inked table)
                let handle_amount = if set { HANDLE } else { QUIET };
                let grip = [handle - 4.5 * s, mid - 7.5 * s, handle + 4.5 * s, mid + 7.5 * s];
                self.canvas.cut_stone(grip, 2.0 * s, KNOB_FACES * s, KNOB_LEAN, 1.0);
                self.canvas.cut_rect(grip, 2.0 * s, Mark::Ink, KNOB_VEIL * amount);
                let table = KNOB_FACES * s;
                self.canvas.rect(
                    [grip[0] + table, grip[1] + table, grip[2] - table, grip[3] - table],
                    Mark::Ink,
                    handle_amount * amount,
                );
                self.spot([start, y + 28.0 * s, end, y + tall], Hit::Slider(knob.name));
            }
        }
        y + tall
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sliders_go_both_ways() {
        for (range, log) in [((0.33, 1.0), false), ((1e-6, 10.0), true), ((0.1, 30.0), true)] {
            for step in 0..=20 {
                let at = step as f32 / 20.0;
                let value = value_at(at, range, log);
                assert!((range.0 * 0.99..=range.1 * 1.01).contains(&value), "{value}");
                assert!((place(value, range, log) - at).abs() < 0.01, "{range:?} {at} {value}");
            }
        }
        // Three figures, not more
        assert_eq!(value_at(0.5, (0.0, 1.0 / 3.0), false), 0.167);
        // Past the slider, the handle stays at its end
        assert_eq!(place(50.0, (0.1, 10.0), true), 1.0);
        assert_eq!(place(1e-9, (1e-6, 10.0), true), 0.0);
    }

    #[test]
    fn springs_settle() {
        assert!(spring(Duration::ZERO).abs() < 1e-6);
        assert!((spring(SPRING) - 1.0).abs() < 1e-6);
        // (it goes past its end once, as a spring does)
        assert!(spring(SPRING.mul_f32(0.7)) > 1.0);
    }
}
