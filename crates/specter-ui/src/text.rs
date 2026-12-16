//! Letters: Inter (SIL Open Font License 1.1, fonts/OFL.txt), drawn by fontdue at the exact size, each glyph at a whole
//! pixel so that it is as sharp as it can be.

use crate::canvas::{Canvas, Mark};
use fontdue::{Font, FontSettings};
use std::collections::HashMap;

static REGULAR: &[u8] = include_bytes!("../fonts/Inter-Regular.ttf");
static SEMIBOLD: &[u8] = include_bytes!("../fonts/Inter-SemiBold.ttf");

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Style {
    pub size: f32,
    pub bold: bool,
    /// Every figure as wide as the others, for numbers that change in place.
    pub tabular: bool,
}

impl Style {
    pub fn new(size: f32) -> Self {
        Style { size, bold: false, tabular: false }
    }

    pub fn bold(self) -> Self {
        Style { bold: true, ..self }
    }

    pub fn tabular(self) -> Self {
        Style { tabular: true, ..self }
    }
}

struct Glyph {
    left: i32,
    /// From the baseline down to the glyph's top; less than 0 above it.
    top: i32,
    size: (usize, usize),
    advance: f32,
    bitmap: Vec<u8>,
}

pub struct Fonts {
    faces: [Font; 2],
    glyphs: HashMap<(bool, char, u32), Glyph>,
}

impl Fonts {
    pub fn new() -> Result<Self, String> {
        let face = |bytes: &[u8]| {
            Font::from_bytes(bytes, FontSettings { scale: 40.0, ..Default::default() })
                .map_err(|error| format!("a font of the menu's: {error}"))
        };
        Ok(Fonts { faces: [face(REGULAR)?, face(SEMIBOLD)?], glyphs: HashMap::new() })
    }

    fn face(&self, style: Style) -> &Font {
        &self.faces[usize::from(style.bold)]
    }

    fn glyph(&mut self, style: Style, letter: char) -> &Glyph {
        let key = (style.bold, letter, style.size.to_bits());
        let face = &self.faces[usize::from(style.bold)];
        self.glyphs.entry(key).or_insert_with(|| {
            let (metrics, bitmap) = face.rasterize(letter, style.size);
            Glyph {
                left: metrics.xmin,
                top: -(metrics.ymin + metrics.height as i32),
                size: (metrics.width, metrics.height),
                advance: metrics.advance_width,
                bitmap,
            }
        })
    }

    /// How far a figure takes when all take the same.
    fn figure(&mut self, style: Style) -> f32 {
        self.glyph(style, '0').advance
    }

    pub fn width(&mut self, text: &str, style: Style) -> f32 {
        let mut pen = 0.0;
        let mut before = None;
        for letter in text.chars() {
            pen += self.step(style, before, letter);
            before = Some(letter);
        }
        pen
    }

    /// How far the pen goes for a letter after the one before.
    fn step(&mut self, style: Style, before: Option<char>, letter: char) -> f32 {
        let kern = before
            .filter(|_| !style.tabular)
            .and_then(|before| self.face(style).horizontal_kern(before, letter, style.size))
            .unwrap_or(0.0);
        let advance = if style.tabular && letter.is_ascii_digit() {
            self.figure(style)
        } else {
            self.glyph(style, letter).advance
        };
        kern + advance
    }

    /// Draws a line of text from `x` on the baseline at `y`, and says how wide it was.
    #[allow(clippy::too_many_arguments)]
    pub fn draw(
        &mut self,
        canvas: &mut Canvas,
        text: &str,
        (x, y): (f32, f32),
        style: Style,
        mark: Mark,
        amount: f32,
    ) -> f32 {
        let wide = self.width(text, style);
        if !canvas.visible([x, y - style.size * 1.2, x + wide, y + style.size * 0.5]) {
            return wide;
        }
        let mut pen = x;
        let mut before = None;
        for letter in text.chars() {
            let step = self.step(style, before, letter);
            let kern = step
                - if style.tabular && letter.is_ascii_digit() {
                    self.figure(style)
                } else {
                    self.glyph(style, letter).advance
                };
            pen += kern;
            // (a figure among others as wide is set in the middle of its room)
            let centred = if style.tabular && letter.is_ascii_digit() {
                (self.figure(style) - self.glyph(style, letter).advance) * 0.5
            } else {
                0.0
            };
            let glyph = self.glyph(style, letter);
            let left = (pen + centred).round() as i32 + glyph.left;
            let top = y.round() as i32 + glyph.top;
            canvas.glyph(left, top, glyph.size, &glyph.bitmap, mark, amount);
            pen += step - kern;
            before = Some(letter);
        }
        wide
    }

    /// The words of `text` in lines no wider than `width`.
    pub fn wrap(&mut self, text: &str, style: Style, width: f32) -> Vec<String> {
        let mut lines = Vec::new();
        let mut line = String::new();
        for word in text.split_whitespace() {
            let longer = if line.is_empty() { word.to_owned() } else { format!("{line} {word}") };
            if self.width(&longer, style) > width && !line.is_empty() {
                lines.push(std::mem::replace(&mut line, word.to_owned()));
            } else {
                line = longer;
            }
        }
        if !line.is_empty() {
            lines.push(line);
        }
        lines
    }

    /// The longest start of `text` that fits in `width`, with an ellipsis if it was cut.
    pub fn fit(&mut self, text: &str, style: Style, width: f32) -> String {
        if self.width(text, style) <= width {
            return text.to_owned();
        }
        let mut cut: String = text.to_owned();
        while !cut.is_empty() {
            cut.pop();
            let shorter = format!("{}…", cut.trim_end());
            if self.width(&shorter, style) <= width {
                return shorter;
            }
        }
        String::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn letters_are_drawn() {
        let mut fonts = Fonts::new().unwrap();
        let style = Style::new(13.0);
        let wide = fonts.width("Specter", style);
        assert!((35.0..70.0).contains(&wide), "{wide}");
        // Figures in a table all take the same room
        let tabular = style.tabular();
        assert_eq!(fonts.width("1111", tabular), fonts.width("8888", tabular));
        let mut canvas = Canvas::new(80, 20);
        canvas.begin(0, 20);
        fonts.draw(&mut canvas, "Specter", (2.0, 15.0), style, Mark::Ink, 1.0);
        let inked = canvas.pixels.chunks(4).filter(|pixel| pixel[0] > 128).count();
        assert!(inked > 40, "{inked}");
        assert!(canvas.pixels.chunks(4).all(|pixel| pixel[1] == 0 && pixel[3] == 0));
        let lines = fonts.wrap("one two three four five six seven", style, 60.0);
        assert!(lines.len() >= 3 && lines.iter().all(|line| fonts.width(line, style) <= 60.0));
        assert!(fonts.fit("a very long name indeed", style, 50.0).ends_with('…'));
        // Every letter the menu says is in the cut font
        for letter in "▶▼×…·–—←→‹›✓↺".chars() {
            assert_ne!(fonts.faces[0].lookup_glyph_index(letter), 0, "{letter}");
        }
    }
}
