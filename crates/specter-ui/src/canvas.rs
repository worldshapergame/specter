//! What the menu draws, as the card takes it: four bytes to a pixel, each the coverage of one kind of mark. The colours
//! are decided on the card, from what lies behind each pixel; here there are only shapes and how much they cover.
//!
//! Beside the marks, the shape of the glass the panel is (its `relief`): for each pixel, how a face there leans and how
//! much of the pixel it covers, and how much of it is a frosted plate for words to lie on. Things shaped as stones
//! have a flat table in the middle and around it a ring of faces, each leaning away from the table towards its own edge
//! of the outline: cut flat (a gem), or rounding over (a bead), as `smooth` says.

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
    /// Four bytes to a pixel: how the face there leans across the screen, as the sine of its lean towards the side it
    /// falls away to (each of the two 128 and 127 times it), how much of the pixel is a plate, and how much of it the
    /// face covers.
    pub relief: Vec<u8>,
    /// Stones round over from their table to their outline, as beads, instead of being cut in flat faces.
    pub smooth: bool,
    /// Stones cover their tables too, with no lean there; else only their ring of faces.
    pub tables: bool,
    /// What may be drawn on now: left, top, right, bottom.
    clip: [f32; 4],
    /// The rows drawn anew since they were last taken.
    dirty: Option<(u32, u32)>,
}

const SQRT_HALF: f32 = std::f32::consts::FRAC_1_SQRT_2;

/// How far inside one edge of an outline a point is, and which way that edge faces out.
type Edge = (f32, [f32; 2]);

impl Canvas {
    pub fn new(width: u32, height: u32) -> Self {
        Canvas {
            width,
            height,
            pixels: vec![0; width as usize * height as usize * 4],
            relief: vec![0; width as usize * height as usize * 4],
            smooth: false,
            tables: false,
            clip: [0.0, 0.0, width as f32, height as f32],
            dirty: Some((0, height)),
        }
    }

    /// Wipes the rows from `top` to `bottom`, to be drawn anew; nothing outside them is drawn until the next call.
    pub fn begin(&mut self, top: u32, bottom: u32) {
        let (top, bottom) = (top.min(self.height), bottom.min(self.height));
        let row = self.width as usize * 4;
        self.pixels[top as usize * row..bottom as usize * row].fill(0);
        self.relief[top as usize * row..bottom as usize * row].fill(0);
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

    /// What lies between rows `from` and `to` (either way round) fades out towards `to`, in these marks only, and the
    /// faces cut there: what scrolls past an edge goes softly instead of being cut. Only rows that may be drawn on now
    /// are touched, so none fades twice.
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
            for pixel in self.relief[row..row + self.width as usize * 4].chunks_exact_mut(4) {
                for at in [2, 3] {
                    pixel[at] = (pixel[at] as f32 * kept + 0.5) as u8;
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

    /// The same for each of its eight edges, with the way each faces out.
    fn cut_edges(area: [f32; 4], cut: f32, x: f32, y: f32) -> [Edge; 8] {
        let (left, top, right, bottom) = (x - area[0], y - area[1], area[2] - x, area[3] - y);
        let corner = |a: f32, b: f32| (a + b - cut) * SQRT_HALF;
        let h = SQRT_HALF;
        [
            (left, [-1.0, 0.0]),
            (top, [0.0, -1.0]),
            (right, [1.0, 0.0]),
            (bottom, [0.0, 1.0]),
            (corner(left, top), [-h, -h]),
            (corner(right, top), [h, -h]),
            (corner(left, bottom), [-h, h]),
            (corner(right, bottom), [h, h]),
        ]
    }

    /// Covers a pixel with a polished face leaning `lean` (as `relief` keeps it), where less of it is covered already.
    fn lean(&mut self, x: i32, y: i32, lean: [f32; 2], amount: f32) {
        if amount <= 0.0 {
            return;
        }
        let at = (y as usize * self.width as usize + x as usize) * 4;
        let value = (amount.min(1.0) * 255.0 + 0.5) as u8;
        let pixel = &mut self.relief[at..at + 4];
        if value >= pixel[3] {
            let byte = |sine: f32| (128.0 + 127.0 * sine.clamp(-1.0, 1.0)).round() as u8;
            (pixel[0], pixel[1], pixel[3]) = (byte(lean[0]), byte(lean[1]), value);
        }
    }

    /// Cuts a stone within `area` whose outline `edges` gives for each point: a ring of faces `width` pixels wide inside
    /// the outline, each leaning so that the sine of its lean is `lean`, away from the table towards its own edge.
    /// Where two faces meet, a pixel takes some of each, by how close it is to the other. Smooth, each leans the more
    /// the nearer the outline, from none at the table.
    fn stone(
        &mut self,
        area: [f32; 4],
        edges: impl Fn(f32, f32) -> Vec<Edge>,
        width: f32,
        lean: f32,
        amount: f32,
    ) {
        let (columns, rows) = self.span(area);
        for y in rows {
            for x in columns.clone() {
                let all = edges(x as f32 + 0.5, y as f32 + 0.5);
                let (mut near, mut next) = ((f32::MAX, [0.0; 2]), (f32::MAX, [0.0; 2]));
                for edge in all {
                    if edge.0 < near.0 {
                        (next, near) = (near, edge);
                    } else if edge.0 < next.0 {
                        next = edge;
                    }
                }
                let inside = near.0;
                let whole = (inside + 0.5).clamp(0.0, 1.0);
                let ring = whole - (inside + 0.5 - width).clamp(0.0, 1.0);
                let band = if self.tables { whole } else { ring };
                if band <= 0.0 {
                    continue;
                }
                let mine = (0.5 + 0.5 * (next.0 - inside)).clamp(0.5, 1.0);
                let way: [f32; 2] =
                    std::array::from_fn(|i| mine * near.1[i] + (1.0 - mine) * next.1[i]);
                let steep = if self.smooth {
                    let over = ((width - inside) / width.max(1e-3)).clamp(0.0, 1.0);
                    lean * over.sqrt()
                } else {
                    lean
                };
                // (on the table, none)
                let steep = steep * ring / band;
                self.lean(x, y, way.map(|w| w * steep), amount * band);
            }
        }
    }

    /// A stone cut as a rectangle with its corners cut off (`cut_rect`'s outline): a step cut.
    pub fn cut_stone(&mut self, area: [f32; 4], cut: f32, width: f32, lean: f32, amount: f32) {
        self.stone(area, |x, y| Self::cut_edges(area, cut, x, y).to_vec(), width, lean, amount);
    }

    /// A stone cut as a regular polygon of `sides` sides around `centre`, `radius` from it to the middle of each side,
    /// the first side facing right.
    pub fn round_stone(
        &mut self,
        centre: (f32, f32),
        radius: f32,
        sides: u32,
        width: f32,
        lean: f32,
        amount: f32,
    ) {
        let reach = radius / (std::f32::consts::PI / sides as f32).cos();
        let area = [centre.0 - reach, centre.1 - reach, centre.0 + reach, centre.1 + reach];
        let ways: Vec<[f32; 2]> = (0..sides)
            .map(|side| {
                let angle = std::f32::consts::TAU * side as f32 / sides as f32;
                [angle.cos(), angle.sin()]
            })
            .collect();
        let edges = |x: f32, y: f32| {
            let (dx, dy) = (x - centre.0, y - centre.1);
            ways.iter().map(|way| (radius - dx * way[0] - dy * way[1], *way)).collect()
        };
        self.stone(area, edges, width, lean, amount);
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

    /// A frosted plate for words to lie on, as `cut_rect` outlines it.
    pub fn plate(&mut self, area: [f32; 4], cut: f32, amount: f32) {
        let (columns, rows) = self.span(area);
        for y in rows {
            for x in columns.clone() {
                let inside = Self::inside_cut(area, cut, x as f32 + 0.5, y as f32 + 0.5);
                let value = (amount * (inside + 0.5).clamp(0.0, 1.0) * 255.0 + 0.5) as u8;
                let at = (y as usize * self.width as usize + x as usize) * 4 + 2;
                self.relief[at] = self.relief[at].max(value);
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

    fn face(canvas: &Canvas, x: u32, y: u32) -> ([f32; 2], u8) {
        let at = ((y * canvas.width + x) * 4) as usize;
        let sine = |byte: u8| (f32::from(byte) - 128.0) / 127.0;
        let pixel = &canvas.relief[at..at + 4];
        ([sine(pixel[0]), sine(pixel[1])], pixel[3])
    }

    #[test]
    fn stones_lean_out() {
        let mut canvas = Canvas::new(40, 30);
        canvas.begin(0, 30);
        canvas.cut_stone([2.0, 2.0, 38.0, 28.0], 4.0, 3.0, 0.5, 1.0);
        // Each face of the ring leans out towards its own edge; the table and what is outside have none
        let (left, cover) = face(&canvas, 3, 15);
        assert_eq!(cover, 255);
        assert!((left[0] + 0.5).abs() < 0.01 && left[1].abs() < 0.01, "{left:?}");
        let (bottom, _) = face(&canvas, 20, 26);
        assert!(bottom[0].abs() < 0.01 && (bottom[1] - 0.5).abs() < 0.01, "{bottom:?}");
        assert_eq!(face(&canvas, 20, 15).1, 0);
        assert_eq!(face(&canvas, 1, 15).1, 0);
        // A cut corner leans both ways
        let (corner, _) = face(&canvas, 4, 4);
        assert!(corner[0] < -0.3 && corner[1] < -0.3, "{corner:?}");
        // An octagon's faces lean away from its middle
        canvas.begin(0, 30);
        canvas.round_stone((20.0, 15.0), 8.0, 8, 2.5, 0.6, 1.0);
        let (right, cover) = face(&canvas, 27, 15);
        assert!(cover > 200 && right[0] > 0.4, "{right:?} {cover}");
        assert_eq!(face(&canvas, 20, 15).1, 0);
        // The rows begun again lose their faces
        canvas.begin(0, 30);
        assert_eq!(face(&canvas, 27, 15).1, 0);
    }
}
