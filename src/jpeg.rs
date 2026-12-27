//! A minimal baseline JPEG encoder (full colour resolution, standard Huffman tables).

use crate::draw::Rgb;

#[rustfmt::skip]
const ZIGZAG: [u8; 64] = [
    0, 1, 8, 16, 9, 2, 3, 10, 17, 24, 32, 25, 18, 11, 4, 5, 12, 19, 26, 33, 40, 48, 41, 34, 27, 20, 13, 6, 7, 14, 21, 28,
    35, 42, 49, 56, 57, 50, 43, 36, 29, 22, 15, 23, 30, 37, 44, 51, 58, 59, 52, 45, 38, 31, 39, 46, 53, 60, 61, 54, 47, 55, 62, 63,
];
// Standard luminance quantisation table (row order), scaled for quality 92. Used for colour too,
// which keeps the thin coloured lines crisp.
#[rustfmt::skip]
const QUANT: [u8; 64] = [
    16, 11, 10, 16, 24, 40, 51, 61, 12, 12, 14, 19, 26, 58, 60, 55, 14, 13, 16, 24, 40, 57, 69, 56, 14, 17, 22, 29, 51, 87, 80, 62,
    18, 22, 37, 56, 68, 109, 103, 77, 24, 35, 55, 64, 81, 104, 113, 92, 49, 64, 78, 87, 103, 121, 120, 101, 72, 92, 95, 98, 112, 100, 103, 99,
];
const QUALITY: u32 = 92;

const DC_BITS: [u8; 16] = [0, 1, 5, 1, 1, 1, 1, 1, 1, 0, 0, 0, 0, 0, 0, 0];
const DC_VALUES: [u8; 12] = [0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11];
const AC_BITS: [u8; 16] = [0, 2, 1, 3, 3, 2, 4, 3, 5, 5, 4, 4, 0, 0, 1, 0x7D];
#[rustfmt::skip]
const AC_VALUES: [u8; 162] = [
    0x01, 0x02, 0x03, 0x00, 0x04, 0x11, 0x05, 0x12, 0x21, 0x31, 0x41, 0x06, 0x13, 0x51, 0x61, 0x07, 0x22, 0x71, 0x14, 0x32, 0x81, 0x91, 0xA1, 0x08,
    0x23, 0x42, 0xB1, 0xC1, 0x15, 0x52, 0xD1, 0xF0, 0x24, 0x33, 0x62, 0x72, 0x82, 0x09, 0x0A, 0x16, 0x17, 0x18, 0x19, 0x1A, 0x25, 0x26, 0x27, 0x28,
    0x29, 0x2A, 0x34, 0x35, 0x36, 0x37, 0x38, 0x39, 0x3A, 0x43, 0x44, 0x45, 0x46, 0x47, 0x48, 0x49, 0x4A, 0x53, 0x54, 0x55, 0x56, 0x57, 0x58, 0x59,
    0x5A, 0x63, 0x64, 0x65, 0x66, 0x67, 0x68, 0x69, 0x6A, 0x73, 0x74, 0x75, 0x76, 0x77, 0x78, 0x79, 0x7A, 0x83, 0x84, 0x85, 0x86, 0x87, 0x88, 0x89,
    0x8A, 0x92, 0x93, 0x94, 0x95, 0x96, 0x97, 0x98, 0x99, 0x9A, 0xA2, 0xA3, 0xA4, 0xA5, 0xA6, 0xA7, 0xA8, 0xA9, 0xAA, 0xB2, 0xB3, 0xB4, 0xB5, 0xB6,
    0xB7, 0xB8, 0xB9, 0xBA, 0xC2, 0xC3, 0xC4, 0xC5, 0xC6, 0xC7, 0xC8, 0xC9, 0xCA, 0xD2, 0xD3, 0xD4, 0xD5, 0xD6, 0xD7, 0xD8, 0xD9, 0xDA, 0xE1, 0xE2,
    0xE3, 0xE4, 0xE5, 0xE6, 0xE7, 0xE8, 0xE9, 0xEA, 0xF1, 0xF2, 0xF3, 0xF4, 0xF5, 0xF6, 0xF7, 0xF8, 0xF9, 0xFA,
];

pub struct Encoder {
    quant: [u8; 64], // zigzag order
    /// What to multiply each transformed value by: scaling and quantisation in one step.
    factors: [f32; 64],
    dc: [(u16, u8); 256],
    ac: [(u16, u8); 256],
    pub out: Vec<u8>,
    bits: u32,
    held: u32,
}

fn codes(counts: &[u8; 16], values: &[u8]) -> [(u16, u8); 256] {
    let mut table = [(0, 0); 256];
    let (mut code, mut next) = (0u16, values.iter());
    for (i, n) in counts.iter().enumerate() {
        for v in next.by_ref().take(*n as usize) {
            table[*v as usize] = (code, i as u8 + 1);
            code += 1;
        }
        code <<= 1;
    }
    table
}

/// Eight-point fast cosine transform (Arai, Agui and Nakajima), in place.
fn transform(d: &mut [f32; 64], at: usize, step: usize) {
    let v: [f32; 8] = std::array::from_fn(|i| d[at + i * step]);
    let (s0, s1, s2, s3) = (v[0] + v[7], v[1] + v[6], v[2] + v[5], v[3] + v[4]);
    let (d0, d1, d2, d3) = (v[0] - v[7], v[1] - v[6], v[2] - v[5], v[3] - v[4]);

    let (a, b, c, e) = (s0 + s3, s1 + s2, s1 - s2, s0 - s3);
    let z = (c + e) * 0.707_106_77;
    let even = [a + b, e + z, a - b, e - z];

    let (a, b, c) = (d3 + d2, d2 + d1, d1 + d0);
    let z5 = (a - c) * 0.382_683_43;
    let z2 = 0.541_196_1 * a + z5;
    let z4 = 1.306_563 * c + z5;
    let z3 = b * 0.707_106_77;
    let (p, m) = (d0 + z3, d0 - z3);
    let odd = [p + z4, m - z2, m + z2, p - z4];

    for i in 0..4 {
        d[at + 2 * i * step] = even[i];
        d[at + (2 * i + 1) * step] = odd[i];
    }
}

impl Encoder {
    pub fn new() -> Self {
        let scale = 200 - 2 * QUALITY;
        let quant: [u8; 64] =
            std::array::from_fn(|i| ((QUANT[ZIGZAG[i] as usize] as u32 * scale + 50) / 100).max(1) as u8);
        // The fast transform leaves each row and column scaled by a known amount.
        let gain = |k: usize| match k {
            0 => 1.0,
            _ => (k as f32 * std::f32::consts::PI / 16.0).cos() * std::f32::consts::SQRT_2,
        };
        Encoder {
            quant,
            factors: std::array::from_fn(|i| {
                let k = ZIGZAG[i] as usize;
                1.0 / (gain(k / 8) * gain(k % 8) * 8.0 * quant[i] as f32)
            }),
            dc: codes(&DC_BITS, &DC_VALUES),
            ac: codes(&AC_BITS, &AC_VALUES),
            out: Vec::with_capacity(12 * 1024),
            bits: 0,
            held: 0,
        }
    }

    /// Encodes the picture turned by 180 degrees, which is how the Neo's screens are mounted.
    /// The result is left in `self.out`.
    pub fn encode_rotated(&mut self, w: usize, h: usize, px: &[Rgb]) {
        assert_eq!(px.len(), w * h);
        self.out.clear();
        (self.bits, self.held) = (0, 0);
        self.headers(w, h);

        let mut previous = [0i32; 3];
        let mut before = [0; 3];
        for by in (0..h).step_by(8) {
            for bx in (0..w).step_by(8) {
                let mut planes = [[0f32; 64]; 3];
                for i in 0..64 {
                    let (x, y) = ((bx + i % 8).min(w - 1), (by + i / 8).min(h - 1));
                    let p = px[w * h - 1 - (y * w + x)];
                    if i > 0 && p == before {
                        // Same colour as the last pixel, which is true of most of them.
                        planes.iter_mut().for_each(|c| c[i] = c[i - 1]);
                        continue;
                    }
                    before = p;
                    let [r, g, b] = p.map(f32::from);
                    planes[0][i] = 0.299 * r + 0.587 * g + 0.114 * b - 128.0;
                    planes[1][i] = -0.168736 * r - 0.331264 * g + 0.5 * b;
                    planes[2][i] = 0.5 * r - 0.418688 * g - 0.081312 * b;
                }
                for (plane, last) in planes.iter().zip(&mut previous) {
                    self.block(plane, last);
                }
            }
        }
        if self.held > 0 {
            self.put(0x7F, 7);
        }
        self.out.extend([0xFF, 0xD9]);
    }

    fn headers(&mut self, w: usize, h: usize) {
        let o = &mut self.out;
        o.extend([0xFF, 0xD8, 0xFF, 0xE0, 0, 16]);
        o.extend(b"JFIF\0\x01\x01\0\0\x01\0\x01\0\0");
        o.extend([0xFF, 0xDB, 0, 67, 0]);
        o.extend(self.quant);
        o.extend([0xFF, 0xC0, 0, 17, 8, (h >> 8) as u8, h as u8, (w >> 8) as u8, w as u8, 3]);
        o.extend([1, 0x11, 0, 2, 0x11, 0, 3, 0x11, 0]);
        o.extend([0xFF, 0xC4, 0, 19 + 12, 0x00]);
        o.extend(DC_BITS);
        o.extend(DC_VALUES);
        o.extend([0xFF, 0xC4, 0, 19 + 162, 0x10]);
        o.extend(AC_BITS);
        o.extend(AC_VALUES);
        o.extend([0xFF, 0xDA, 0, 12, 3, 1, 0, 2, 0, 3, 0, 0, 63, 0]);
    }

    fn put(&mut self, value: u32, len: u32) {
        self.bits = self.bits << len | (value & ((1 << len) - 1));
        self.held += len;
        while self.held >= 8 {
            let byte = (self.bits >> (self.held - 8)) as u8;
            self.out.push(byte);
            if byte == 0xFF {
                self.out.push(0);
            }
            self.held -= 8;
        }
    }

    fn number(&mut self, v: i32, size: u32) {
        if size > 0 {
            self.put(if v < 0 { (v - 1) as u32 } else { v as u32 }, size);
        }
    }

    fn block(&mut self, s: &[f32; 64], last_dc: &mut i32) {
        // Most of every picture is plain background: a flat block needs no transform at all.
        if s.iter().all(|v| *v == s[0]) {
            let dc = (s[0] * 8.0 / self.quant[0] as f32).round() as i32;
            return self.codes_for(&[dc], last_dc);
        }
        let mut t = *s;
        for row in 0..8 {
            transform(&mut t, row * 8, 1);
        }
        for column in 0..8 {
            transform(&mut t, column, 8);
        }
        let q: [i32; 64] = std::array::from_fn(|i| {
            let v = t[ZIGZAG[i] as usize] * self.factors[i];
            (v + if v < 0.0 { -0.5 } else { 0.5 }) as i32
        });
        self.codes_for(&q, last_dc);
    }

    /// Writes one block; anything beyond the end of `q` is zero.
    fn codes_for(&mut self, q: &[i32], last_dc: &mut i32) {
        let size = |v: i32| 32 - v.unsigned_abs().leading_zeros();

        let diff = q[0] - *last_dc;
        *last_dc = q[0];
        let n = size(diff);
        let (code, len) = self.dc[n as usize];
        self.put(code as u32, len as u32);
        self.number(diff, n);

        let mut zeros = 0;
        for v in &q[1..] {
            if *v == 0 {
                zeros += 1;
                continue;
            }
            while zeros >= 16 {
                let (code, len) = self.ac[0xF0];
                self.put(code as u32, len as u32);
                zeros -= 16;
            }
            let n = size(*v);
            let (code, len) = self.ac[(zeros << 4 | n) as usize];
            self.put(code as u32, len as u32);
            self.number(*v, n);
            zeros = 0;
        }
        if zeros > 0 || q.len() < 64 {
            let (code, len) = self.ac[0];
            self.put(code as u32, len as u32);
        }
    }
}
