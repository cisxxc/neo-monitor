//! A tiny software canvas: rectangles, dials and text, all smooth-edged.

pub type Rgb = [u8; 3];

static FONT: &[u8] = include_bytes!("../assets/font.bin");
const GLYPH: usize = 11;

/// Text sizes baked into the font file.
#[derive(Clone, Copy)]
pub enum Size {
    Small = 0,  // 13 px
    Medium = 1, // 14 px
    Dial = 2,   // 24 px
    Large = 3,  // 28 px
    Clock = 4,  // 33 px
    Date = 5,   // 17 px
    Day = 6,    // 20 px
}

#[derive(Clone, Copy)]
pub enum Align {
    Left,
    Centre,
    Right,
}

struct Glyph {
    advance: f32,
    left: i32,
    top: i32,
    w: usize,
    h: usize,
    pixels: &'static [u8],
}

fn glyph(size: Size, c: char) -> Option<Glyph> {
    // Walk the face headers to the requested one, then to the end to find the pixel data.
    let (mut at, mut table) = (1, &FONT[0..0]);
    for face in 0..FONT[0] as usize {
        let n = FONT[at + 1] as usize * GLYPH;
        if face == size as usize {
            table = &FONT[at + 2..at + 2 + n];
        }
        at += 2 + n;
    }
    let g = table.chunks_exact(GLYPH).find(|g| g[0] as u32 == c as u32)?;
    let (w, h) = (g[5] as usize, g[6] as usize);
    let start = at + u32::from_le_bytes([g[7], g[8], g[9], g[10]]) as usize;
    Some(Glyph {
        advance: u16::from_le_bytes([g[1], g[2]]) as f32 / 64.0,
        left: g[3] as i8 as i32,
        top: g[4] as i8 as i32,
        w,
        h,
        pixels: &FONT[start..start + w * h],
    })
}

pub fn text_width(size: Size, text: &str) -> f32 {
    text.chars().filter_map(|c| glyph(size, c)).map(|g| g.advance).sum()
}

pub struct Canvas {
    pub w: usize,
    pub h: usize,
    pub px: Vec<Rgb>,
}

impl Canvas {
    /// Room for the largest screen; `reset` changes the shape without allocating again.
    pub fn new() -> Self {
        Canvas { w: 0, h: 0, px: Vec::with_capacity(248 * 58) }
    }

    pub fn reset(&mut self, w: usize, h: usize, fill: Rgb) {
        (self.w, self.h) = (w, h);
        self.px.clear();
        self.px.resize(w * h, fill);
    }

    fn blend(&mut self, x: i32, y: i32, c: Rgb, alpha: f32) {
        if x < 0 || y < 0 || x >= self.w as i32 || y >= self.h as i32 || alpha <= 0.0 {
            return;
        }
        let p = &mut self.px[y as usize * self.w + x as usize];
        for i in 0..3 {
            p[i] = (p[i] as f32 + (c[i] as f32 - p[i] as f32) * alpha.min(1.0)).round() as u8;
        }
    }

    pub fn rect(&mut self, x: i32, y: i32, w: i32, h: i32, c: Rgb) {
        let clip = |v: i32, max: usize| v.clamp(0, max as i32) as usize;
        let (x0, x1) = (clip(x, self.w), clip(x + w, self.w));
        for row in clip(y, self.h)..clip(y + h, self.h) {
            self.px[row * self.w + x0..row * self.w + x1].fill(c);
        }
    }

    /// Three-quarter dial, open at the bottom. `part` is how much of it to draw, 0 to 1.
    pub fn dial(&mut self, cx: f32, cy: f32, radius: f32, thick: f32, part: f32, c: Rgb) {
        use std::f32::consts::PI;
        let start = 0.75 * PI;
        let sweep = 1.5 * PI * part.clamp(0.0, 1.0);
        let tip = |a: f32| (cx + radius * a.cos(), cy + radius * a.sin());
        let (first, last) = (tip(start), tip(start + sweep));
        let reach = (radius + thick) as i32 + 1;
        for y in cy as i32 - reach..=cy as i32 + reach {
            for x in cx as i32 - reach..=cx as i32 + reach {
                let (px, py) = (x as f32 + 0.5, y as f32 + 0.5);
                let (dx, dy) = (px - cx, py - cy);
                // Skip everything outside the ring before doing any trigonometry.
                let from_centre = dx.hypot(dy);
                if (from_centre - radius).abs() > thick / 2.0 + 0.5 {
                    continue;
                }
                let angle = (dy.atan2(dx) - start).rem_euclid(2.0 * PI);
                let distance = if angle <= sweep {
                    (from_centre - radius).abs()
                } else {
                    (px - first.0).hypot(py - first.1).min((px - last.0).hypot(py - last.1))
                };
                self.blend(x, y, c, thick / 2.0 + 0.5 - distance);
            }
        }
    }

    /// `y` is the line the letters sit on.
    pub fn text(&mut self, x: i32, y: i32, size: Size, align: Align, c: Rgb, text: &str) {
        let width = text_width(size, text);
        let mut pen = x as f32
            - match align {
                Align::Left => 0.0,
                Align::Centre => width / 2.0,
                Align::Right => width,
            };
        for g in text.chars().filter_map(|ch| glyph(size, ch)) {
            for (i, a) in g.pixels.iter().enumerate() {
                let gx = pen.round() as i32 + g.left + (i % g.w) as i32;
                let gy = y + g.top + (i / g.w) as i32;
                self.blend(gx, gy, c, *a as f32 / 255.0);
            }
            debug_assert_eq!(g.pixels.len(), g.w * g.h);
            pen += g.advance;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn digits_are_equal_width_in_every_size() {
        for s in [Size::Small, Size::Medium, Size::Dial, Size::Large, Size::Clock, Size::Date, Size::Day] {
            assert_eq!(text_width(s, "11:11"), text_width(s, "88:88"));
            assert!(text_width(s, "0") > 4.0);
        }
    }

    #[test]
    fn drawing_off_the_edge_is_safe() {
        let mut c = Canvas::new();
        c.reset(20, 10, [0; 3]);
        c.rect(-5, -5, 100, 100, [9; 3]);
        c.dial(0.0, 0.0, 30.0, 6.0, 1.0, [255; 3]);
        c.text(-10, 5, Size::Clock, Align::Left, [255; 3], "88:88 \u{1F600}");
        assert_eq!(c.px.len(), 200);
    }
}
