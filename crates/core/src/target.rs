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

        let ink = options.ink;
        match options.style {
            Style::Line => {
                let lines = self.lines.trace(&self.ink, width, options, settle);
                (self.ink.iter_mut().zip(lines)).for_each(|(to, line)| *to = line * LINE_INK * ink);
            }
            Style::Tone => {
                let lines = self.lines.trace(&self.ink, width, options, settle);
                let tones = tones(contrast_range(luma), options).map(|tone| tone * densest_ink);
                let weight = LINE_INK * 0.5 * options.outline;
                (self.ink.iter_mut().zip(luma).zip(lines)).for_each(|((to, &value), line)| {
                    *to = (tones[value as usize] + line * weight) * ink;
                });
            }
            Style::Ramp => {
                let tones = tones([0.0, 1.0], options).map(|tone| tone * densest_ink * ink);
                (self.ink.iter_mut().zip(luma))
                    .for_each(|(to, &value)| *to = tones[value as usize]);
            }
        }
        blur(&self.ink, width, &gaussian(MATCH_SIGMA), false, &mut self.map);
    }
}

fn contrast_range(luma: &[u8]) -> [f32; 2] {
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
    [edge(&mut (0..256)), edge(&mut (0..256).rev())]
}

fn tones([dark, bright]: [f32; 2], options: &Options) -> [f32; 256] {
    const MOST: f32 = 3.0;
    let gain = MOST.min(1.0 / (bright - dark).max(1e-3));
    let gamma = (-options.brightness).exp2();
    std::array::from_fn(|value| {
        let value = value as f32 / 255.0;
        let light =
            if options.invert { (value - dark) * gain } else { 1.0 - (bright - value) * gain };
        let light = light.clamp(0.0, 1.0);
        let light = (light + (light - 0.5) * (options.contrast - 1.0)).clamp(0.0, 1.0);
        let light = light.powf(gamma);
        if options.invert { light } else { 1.0 - light }
    })
}
