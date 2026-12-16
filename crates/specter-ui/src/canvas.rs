//! What the menu draws, as the card takes it: four bytes to a pixel, each the coverage of one kind of mark. The colours
//! are decided on the card, from what lies behind each pixel; here there are only shapes and how much they cover.

/// The kinds of mark, by their byte in a pixel.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mark {
    /// The opposing ink: text, icons, handles, and in small amounts the washes under what is pointed at.
    Ink = 0,
    /// Ink of a stated hue: the refusal's red.
    Stated = 1,
    /// The glass's rim, which lies on the glass and takes no part in what the ink is.
    Rim = 2,
    /// The glass itself.
    Glass = 3,
}

pub struct Canvas {
    pub width: u32,
    pub height: u32,
    pub pixels: Vec<u8>,
    /// What may be drawn on now: left, top, right, bottom.
    clip: [f32; 4],
    /// The rows drawn anew since they were last taken.
    dirty: Option<(u32, u32)>,
}

const SQRT_HALF: f32 = std::f32::consts::FRAC_1_SQRT_2;

impl Canvas {
    pub fn new(width: u32, height: u32) -> Self {
        Canvas {
            width,
            height,
            pixels: vec![0; width as usize * height as usize * 4],
            clip: [0.0, 0.0, width as f32, height as f32],
            dirty: Some((0, height)),
        }
    }

    /// Wipes the rows from `top` to `bottom`, to be drawn anew; nothing outside them is drawn until the next call.
    pub fn begin(&mut self, top: u32, bottom: u32) {
        let (top, bottom) = (top.min(self.height), bottom.min(self.height));
        let row = self.width as usize * 4;
        self.pixels[top as usize * row..bottom as usize * row].fill(0);
        self.clip = [0.0, top as f32, self.width as f32, bottom as f32];
        self.dirty = match self.dirty {
            Some((from, to)) => Some((from.min(top), to.max(bottom))),
            None if top < bottom => Some((top, bottom)),
            None => None,
        };
    }

    /// The rows drawn anew since the last call.
    pub fn take_dirty(&mut self) -> Option<(u32, u32)> {
        self.dirty.take()
    }

    /// Draws only within `area` as well, until the returned clip is put back.
    pub fn clip(&mut self, area: [f32; 4]) -> [f32; 4] {
        let before = self.clip;
        self.clip = [
            before[0].max(area[0]),
            before[1].max(area[1]),
            before[2].min(area[2]),
            before[3].min(area[3]),
        ];
        before
    }

    pub fn unclip(&mut self, before: [f32; 4]) {
        self.clip = before;
    }

    /// Whether anything of this area can be drawn now.
    pub fn visible(&self, area: [f32; 4]) -> bool {
        area[0] < self.clip[2]
            && area[2] > self.clip[0]
            && area[1] < self.clip[3]
            && area[3] > self.clip[1]
    }

    /// The pixels of an area that may be drawn on now.
    fn span(&self, area: [f32; 4]) -> (std::ops::Range<i32>, std::ops::Range<i32>) {
        let left = area[0].max(self.clip[0]).floor() as i32;
        let right = area[2].min(self.clip[2]).ceil() as i32;
        let top = area[1].max(self.clip[1]).floor() as i32;
        let bottom = area[3].min(self.clip[3]).ceil() as i32;
        (left.max(0)..right.min(self.width as i32), top.max(0)..bottom.min(self.height as i32))
    }

    /// Covers a pixel this much more, where it is less covered already.
    pub fn cover(&mut self, x: i32, y: i32, mark: Mark, amount: f32) {
        if amount <= 0.0 {
            return;
        }
        let at = (y as usize * self.width as usize + x as usize) * 4 + mark as usize;
        let value = (amount.min(1.0) * 255.0 + 0.5) as u8;
        let pixel = &mut self.pixels[at];
        *pixel = (*pixel).max(value);
    }

    /// What lies between rows `from` and `to` (either way round) fades out towards `to`, in these marks only: what
    /// scrolls past an edge goes softly instead of being cut. Only rows that may be drawn on now are touched, so none
    /// fades twice.
    pub fn fade(&mut self, from: f32, to: f32, marks: &[Mark]) {
        let (_, rows) = self.span([0.0, from.min(to), self.width as f32, from.max(to)]);
        for y in rows {
            let y = y as u32;
            let along = ((y as f32 + 0.5 - to) / (from - to)).clamp(0.0, 1.0);
            let kept = along * along * (3.0 - 2.0 * along);
            let row = y as usize * self.width as usize * 4;
            for pixel in self.pixels[row..row + self.width as usize * 4].chunks_exact_mut(4) {
                for &mark in marks {
                    let value = &mut pixel[mark as usize];
                    *value = (*value as f32 * kept + 0.5) as u8;
                }
            }
        }
    }

    /// A rectangle, its edges softened by how much of each pixel they cover.
    pub fn rect(&mut self, area: [f32; 4], mark: Mark, amount: f32) {
        let (columns, rows) = self.span(area);
        let overlap = |low: f32, high: f32, at: i32| {
            let at = at as f32;
            (high.min(at + 1.0) - low.max(at)).clamp(0.0, 1.0)
        };
        for y in rows {
            let down = overlap(area[1], area[3], y);
            for x in columns.clone() {
                self.cover(x, y, mark, amount * down * overlap(area[0], area[2], x));
            }
        }
    }

    /// How far inside a rectangle with its corners cut off at 45 degrees a point is, in pixels; less than 0 outside.
    fn inside_cut(area: [f32; 4], cut: f32, x: f32, y: f32) -> f32 {
        let (left, top, right, bottom) = (x - area[0], y - area[1], area[2] - x, area[3] - y);
        let sides = left.min(top).min(right).min(bottom);
        let corners = (left + top).min(right + top).min(left + bottom).min(right + bottom);
        sides.min((corners - cut) * SQRT_HALF)
    }

    /// A rectangle with its corners cut off, as an emerald is cut.
    pub fn cut_rect(&mut self, area: [f32; 4], cut: f32, mark: Mark, amount: f32) {
        let (columns, rows) = self.span(area);
        for y in rows {
            for x in columns.clone() {
                let inside = Self::inside_cut(area, cut, x as f32 + 0.5, y as f32 + 0.5);
                self.cover(x, y, mark, amount * (inside + 0.5).clamp(0.0, 1.0));
            }
        }
    }

    /// The edge of such a rectangle, `width` pixels in from its outline.
    pub fn cut_edge(&mut self, area: [f32; 4], cut: f32, width: f32, mark: Mark, amount: f32) {
        let (columns, rows) = self.span(area);
        for y in rows {
            for x in columns.clone() {
                let inside = Self::inside_cut(area, cut, x as f32 + 0.5, y as f32 + 0.5);
                let band = (inside + 0.5).clamp(0.0, 1.0) - (inside + 0.5 - width).clamp(0.0, 1.0);
                self.cover(x, y, mark, amount * band);
            }
        }
    }

    pub fn disc(&mut self, centre: (f32, f32), radius: f32, mark: Mark, amount: f32) {
        let area = [centre.0 - radius, centre.1 - radius, centre.0 + radius, centre.1 + radius];
        let (columns, rows) = self.span(area);
        for y in rows {
            for x in columns.clone() {
                let (dx, dy) = (x as f32 + 0.5 - centre.0, y as f32 + 0.5 - centre.1);
                let inside = radius - (dx * dx + dy * dy).sqrt();
                self.cover(x, y, mark, amount * (inside + 0.5).clamp(0.0, 1.0));
            }
        }
    }

    /// A glyph's coverage, its top left at a whole pixel.
    pub fn glyph(
        &mut self,
        x: i32,
        y: i32,
        size: (usize, usize),
        bitmap: &[u8],
        mark: Mark,
        amount: f32,
    ) {
        let area = [x as f32, y as f32, (x + size.0 as i32) as f32, (y + size.1 as i32) as f32];
        let (columns, rows) = self.span(area);
        for row in rows {
            for column in columns.clone() {
                let at = (row - y) as usize * size.0 + (column - x) as usize;
                let coverage = f32::from(bitmap[at]) / 255.0;
                self.cover(column, row, mark, amount * coverage);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(canvas: &Canvas, x: u32, y: u32, mark: Mark) -> u8 {
        canvas.pixels[((y * canvas.width + x) * 4) as usize + mark as usize]
    }

    #[test]
    fn shapes_cover() {
        let mut canvas = Canvas::new(40, 30);
        canvas.begin(0, 30);
        canvas.rect([2.0, 2.0, 10.5, 6.0], Mark::Ink, 1.0);
        assert_eq!(at(&canvas, 5, 3, Mark::Ink), 255);
        assert_eq!(at(&canvas, 10, 3, Mark::Ink), 128);
        assert_eq!(at(&canvas, 11, 3, Mark::Ink), 0);
        assert_eq!(at(&canvas, 5, 3, Mark::Glass), 0);
        canvas.cut_rect([0.0, 0.0, 40.0, 30.0], 8.0, Mark::Glass, 1.0);
        assert_eq!(at(&canvas, 0, 0, Mark::Glass), 0);
        assert_eq!(at(&canvas, 20, 15, Mark::Glass), 255);
        assert_eq!(at(&canvas, 0, 15, Mark::Glass), 255);
        assert!(at(&canvas, 4, 4, Mark::Glass) > 200);
        canvas.cut_edge([0.0, 0.0, 40.0, 30.0], 8.0, 1.0, Mark::Rim, 1.0);
        assert_eq!(at(&canvas, 0, 15, Mark::Rim), 255);
        assert_eq!(at(&canvas, 1, 15, Mark::Rim), 0);
        // Only the rows begun are drawn on
        canvas.begin(10, 12);
        assert_eq!(at(&canvas, 5, 3, Mark::Ink), 255);
        assert_eq!(at(&canvas, 20, 11, Mark::Glass), 0);
        canvas.rect([0.0, 0.0, 40.0, 30.0], Mark::Ink, 0.5);
        assert_eq!(at(&canvas, 20, 9, Mark::Ink), 0);
        assert_eq!(at(&canvas, 20, 11, Mark::Ink), 128);
        assert_eq!(canvas.take_dirty(), Some((0, 30)));
        assert_eq!(canvas.take_dirty(), None);
    }
}
