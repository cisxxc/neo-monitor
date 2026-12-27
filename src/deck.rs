//! The Stream Deck Neo's USB protocol, as published by Elgato.

use crate::draw::{Canvas, Rgb};
use crate::jpeg::Encoder;

pub const KEYS: usize = 8;
pub const BUTTONS: usize = 10; // 8 keys, then the left and right touch points
pub const KEY_SIZE: usize = 96;
pub const BAR: (usize, usize) = (248, 58);
const REPORT: usize = 1024;

/// The USB connection: the real device, or a recorder in tests.
pub trait Port {
    fn write(&mut self, report: &[u8; REPORT]) -> Result<(), String>;
    fn feature(&mut self, report: &[u8; 32]) -> Result<(), String>;
}

/// Reusable buffers, so nothing is allocated while running.
pub struct Painter {
    pub canvas: Canvas,
    jpeg: Encoder,
}
impl Painter {
    pub fn new() -> Self {
        Painter { canvas: Canvas::new(), jpeg: Encoder::new() }
    }

    fn send(&mut self, port: &mut impl Port, command: u8, index: u8) -> Result<(), String> {
        self.jpeg.encode_rotated(self.canvas.w, self.canvas.h, &self.canvas.px);
        let mut report = [0u8; REPORT];
        let chunks = self.jpeg.out.chunks(REPORT - 8);
        let last = chunks.len() - 1;
        for (page, chunk) in chunks.enumerate() {
            let (len, page16) = ((chunk.len() as u16).to_le_bytes(), (page as u16).to_le_bytes());
            report[..8].copy_from_slice(&[2, command, index, (page == last) as u8, len[0], len[1], page16[0], page16[1]]);
            report[8..8 + chunk.len()].copy_from_slice(chunk);
            report[8 + chunk.len()..].fill(0);
            port.write(&report)?;
        }
        Ok(())
    }

    /// Sends the canvas to key 0-7, counted left to right, top to bottom.
    pub fn send_key(&mut self, port: &mut impl Port, key: usize) -> Result<(), String> {
        assert!(key < KEYS && self.canvas.w == KEY_SIZE && self.canvas.h == KEY_SIZE);
        self.send(port, 0x07, key as u8)
    }

    /// Sends the canvas to the info bar.
    pub fn send_bar(&mut self, port: &mut impl Port) -> Result<(), String> {
        assert!((self.canvas.w, self.canvas.h) == BAR);
        self.send(port, 0x0B, 0)
    }
}

fn feature(port: &mut impl Port, bytes: &[u8]) -> Result<(), String> {
    let mut r = [0u8; 32];
    r[..bytes.len()].copy_from_slice(bytes);
    port.feature(&r)
}
pub fn brightness(port: &mut impl Port, percent: u8) -> Result<(), String> {
    feature(port, &[3, 0x08, percent.min(100)])
}
/// `side` is 0 for the left touch point and 1 for the right.
pub fn touch_colour(port: &mut impl Port, side: usize, c: Rgb) -> Result<(), String> {
    feature(port, &[3, 0x06, (KEYS + side) as u8, c[0], c[1], c[2]])
}
/// Hands the screen back, showing Elgato's logo.
pub fn show_logo(port: &mut impl Port) -> Result<(), String> {
    feature(port, &[3, 0x02])
}

/// Reads a button report. None if it is some other kind of report.
pub fn parse_buttons(report: &[u8]) -> Option<[bool; BUTTONS]> {
    if report.len() < 4 + BUTTONS || report[..2] != [1, 0] {
        return None;
    }
    Some(std::array::from_fn(|i| report[4 + i] != 0))
}

#[cfg(test)]
pub mod tests {
    use super::*;

    /// Plays the part of the deck: rebuilds each picture from its packets.
    #[derive(Default)]
    pub struct Recorder {
        pub keys: [Vec<u8>; KEYS],
        pub bar: Vec<u8>,
        pub features: Vec<[u8; 32]>,
        pub pictures: usize,
        partial: Vec<u8>,
        pub unplugged: bool,
    }
    impl Port for Recorder {
        fn write(&mut self, r: &[u8; REPORT]) -> Result<(), String> {
            if self.unplugged {
                return Err("gone".into());
            }
            let len = u16::from_le_bytes([r[4], r[5]]) as usize;
            let page = u16::from_le_bytes([r[6], r[7]]) as usize;
            assert_eq!(r[0], 2);
            assert_eq!(self.partial.len(), page * 1016, "chunks arrive in order");
            self.partial.extend(&r[8..8 + len]);
            if r[3] == 1 {
                let done = std::mem::take(&mut self.partial);
                assert!(done.starts_with(&[0xFF, 0xD8]) && done.ends_with(&[0xFF, 0xD9]));
                match r[1] {
                    7 => self.keys[r[2] as usize] = done,
                    0x0B => self.bar = done,
                    c => panic!("unexpected command {c}"),
                }
                self.pictures += 1;
            }
            Ok(())
        }
        fn feature(&mut self, r: &[u8; 32]) -> Result<(), String> {
            if self.unplugged {
                return Err("gone".into());
            }
            self.features.push(*r);
            Ok(())
        }
    }

    #[test]
    fn button_reports() {
        let mut r = [0u8; 512];
        r[0] = 1;
        r[2] = 10;
        r[4 + 1] = 1;
        r[4 + 9] = 1;
        let b = parse_buttons(&r).unwrap();
        assert!(b[1] && b[9]);
        assert_eq!(b.iter().filter(|p| **p).count(), 2);
        assert!(parse_buttons(&r[..8]).is_none());
        r[1] = 3;
        assert!(parse_buttons(&r).is_none());
    }

    #[test]
    fn feature_bytes() {
        let mut r = Recorder::default();
        brightness(&mut r, 60).unwrap();
        touch_colour(&mut r, 1, [1, 2, 3]).unwrap();
        show_logo(&mut r).unwrap();
        assert_eq!(r.features[0][..3], [3, 8, 60]);
        assert_eq!(r.features[1][..6], [3, 6, 9, 1, 2, 3]);
        assert_eq!(r.features[2][..3], [3, 2, 0]);
    }
}
