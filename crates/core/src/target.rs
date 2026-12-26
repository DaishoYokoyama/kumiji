use crate::filter::{blur, gaussian};
use crate::{Options, Style};

/// 文字の見本と絵の両方に、同じ値を使う。
pub const MATCH_SIGMA: f32 = 1.0;

const LINE_SIGMA: f32 = 1.4;
const SURROUND_SIGMA: f32 = 2.4;
const FAINTEST_LINE: f32 = 0.004;
const SUPPORT_SIGMA: f32 = 2.4;
const LINE_INK: f32 = 1.2;

#[derive(Default)]
pub struct Target {
    map: Vec<f32>,
    ink: Vec<f32>,
    fine: Vec<f32>,
    coarse: Vec<f32>,
    ridge: Vec<f32>,
}

impl Target {
    pub fn map(&self) -> &[f32] {
        &self.map
    }

    pub fn clear(&mut self) {
        self.map.clear();
    }

    pub fn prepare(&mut self, luma: &[u8], width: usize, options: &Options, densest_ink: f32) {
        let flip = if options.invert { 0 } else { 255 };
        self.ink.clear();
        self.ink.extend(luma.iter().map(|&value| (value ^ flip) as f32 * (1.0 / 255.0)));

        if options.style != Style::Ramp {
            self.trace_lines(width, options.detail);
        }
        if options.style == Style::Tone {
            self.stretch_contrast(luma, options.invert);
        }
        match options.style {
            Style::Line => {
                self.ink.iter_mut().zip(&self.ridge).for_each(|(ink, line)| *ink = *line)
            }
            Style::Tone => self
                .ink
                .iter_mut()
                .zip(&self.ridge)
                .for_each(|(ink, line)| *ink = *ink * densest_ink + line * 0.5),
            Style::Ramp => self.ink.iter_mut().for_each(|ink| *ink *= densest_ink),
        }
        blur(&self.ink, width, &gaussian(MATCH_SIGMA), false, &mut self.map);
    }

    fn stretch_contrast(&mut self, luma: &[u8], invert: bool) {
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
        self.ink.iter_mut().for_each(|ink| *ink = ((*ink - least) * gain).clamp(0.0, 1.0));
    }

    fn trace_lines(&mut self, width: usize, detail: f32) {
        blur(&self.ink, width, &gaussian(LINE_SIGMA), true, &mut self.fine);
        blur(
            &self.fine,
            width,
            &gaussian((SURROUND_SIGMA.powi(2) - LINE_SIGMA.powi(2)).sqrt()),
            true,
            &mut self.coarse,
        );
        self.fine.iter_mut().zip(&self.coarse).for_each(|(fine, coarse)| *fine -= coarse);

        const BINS: usize = 512;
        let mut histogram = [0u32; BINS];
        self.ridge.clear();
        self.ridge.resize(self.fine.len(), 0.0);
        let height = self.fine.len() / width;
        let inner = if width > 2 { 1..height.saturating_sub(1) } else { 0..0 };
        for y in inner {
            let at = |dx: usize, dy: usize| &self.fine[(y + dy - 1) * width + dx..][..width - 2];
            let center = at(1, 1);
            let sides = [
                (at(0, 1), at(2, 1)),
                (at(1, 0), at(1, 2)),
                (at(0, 0), at(2, 2)),
                (at(2, 0), at(0, 2)),
            ];
            let out = &mut self.ridge[y * width + 1..][..width - 2];
            for x in 0..out.len() {
                let value = center[x];
                let peaks: u32 =
                    sides.iter().map(|(a, b)| ((value > a[x]) & (value >= b[x])) as u32).sum();
                out[x] = if (value > FAINTEST_LINE) & (peaks >= 2) { value } else { 0.0 };
            }
            for value in out.iter().filter(|value| **value > 0.0) {
                histogram[((value * (BINS as f32 * 2.0)) as usize).min(BINS - 1)] += 1;
            }
        }

        let budget = self.ridge.len() as f32 * (0.01 + 0.07 * detail.clamp(0.0, 1.0).powi(2));
        let mut kept = 0;
        let mut threshold = FAINTEST_LINE;
        for (bin, count) in histogram.iter().enumerate().rev() {
            kept += count;
            if kept as f32 > budget {
                threshold = threshold.max((bin + 1) as f32 / (BINS as f32 * 2.0));
                break;
            }
        }
        for line in &mut self.ridge {
            *line = ((*line - threshold) * (2.0 / threshold)).clamp(0.0, 1.0);
        }
        blur(&self.ridge, width, &gaussian(SUPPORT_SIGMA), false, &mut self.coarse);
        for (line, support) in self.ridge.iter_mut().zip(&self.coarse) {
            *line *= LINE_INK * ((support - 0.055) * (1.0 / 0.05)).clamp(0.0, 1.0);
        }
    }
}
