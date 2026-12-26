use crate::filter::{blur, gaussian};
use crate::lines::Lines;
use crate::{Options, Style};

/// 文字の見本と絵の両方に、同じ値を使う。
pub const MATCH_SIGMA: f32 = 1.0;

const LINE_INK: f32 = 1.2;

#[derive(Default)]
pub struct Target {
    map: Vec<f32>,
    ink: Vec<f32>,
    lines: Lines,
}

impl Target {
    pub fn map(&self) -> &[f32] {
        &self.map
    }

    pub fn clear(&mut self) {
        self.map.clear();
    }

    /// `settle` は、同じ大きさの前のフレームに続けて変換するとき true にする。
    pub fn prepare(
        &mut self,
        luma: &[u8],
        width: usize,
        options: &Options,
        densest_ink: f32,
        settle: bool,
    ) {
        let flip = if options.invert { 0 } else { 255 };
        self.ink.clear();
        self.ink.extend(luma.iter().map(|&value| (value ^ flip) as f32 * (1.0 / 255.0)));

        match options.style {
            Style::Line => {
                let lines = self.lines.trace(&self.ink, width, options.detail, settle);
                (self.ink.iter_mut().zip(lines)).for_each(|(ink, line)| *ink = line * LINE_INK);
            }
            Style::Tone => {
                let lines = self.lines.trace(&self.ink, width, options.detail, settle);
                stretch_contrast(&mut self.ink, luma, options.invert);
                (self.ink.iter_mut().zip(lines))
                    .for_each(|(ink, line)| *ink = *ink * densest_ink + line * LINE_INK * 0.5);
            }
            Style::Ramp => self.ink.iter_mut().for_each(|ink| *ink *= densest_ink),
        }
        blur(&self.ink, width, &gaussian(MATCH_SIGMA), false, &mut self.map);
    }
}

fn stretch_contrast(ink: &mut [f32], luma: &[u8], invert: bool) {
    const MOST: f32 = 3.0;
    let mut histogram = [0usize; 256];
    luma.iter().for_each(|&value| histogram[value as usize] += 1);
    let edge = |values: &mut dyn Iterator<Item = usize>| -> f32 {
        let mut passed = 0;
        for value in values {
            passed += histogram[value];
            if passed * 100 >= luma.len() {
                return value as f32 / 255.0;
            }
        }
        0.0
    };
    let (dark, bright) = (edge(&mut (0..256)), edge(&mut (0..256).rev()));
    let least = if invert { dark } else { 1.0 - bright };
    let gain = MOST.min(1.0 / (bright - dark).max(1e-3));
    ink.iter_mut().for_each(|ink| *ink = ((*ink - least) * gain).clamp(0.0, 1.0));
}
