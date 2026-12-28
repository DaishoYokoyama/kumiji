use crate::basis::MATCH_SIGMA;
use crate::filter::{blur, gaussian, larger};
use crate::lines::Lines;
use crate::{Options, Style};

const LINE_INK: f32 = 0.85;
/// If there are only characters with few strokes, filling to match their darkness puts every
/// character's score below 0.
const LEAST_SOLID: f32 = 0.4;

#[derive(Default)]
pub struct Target {
    map: Vec<f32>,
    ink: Vec<f32>,
    lines: Lines,
    fine: Vec<f32>,
    around: Vec<f32>,
    range: [f32; 2],
}

impl Target {
    pub fn map(&self) -> &[f32] {
        &self.map
    }

    pub fn clear(&mut self) {
        self.map.clear();
    }

    /// Set `settle` to true when converting right after a previous frame of the same size.
    /// Returns the largest value the target can take.
    pub fn prepare(
        &mut self,
        luma: &[u8],
        width: usize,
        grain: usize,
        options: &Options,
        densest_ink: f32,
        settle: bool,
    ) -> f32 {
        let ink = options.ink;
        let brightest = match options.style {
            Style::Line => {
                self.read(luma, options.invert);
                let lines = self.lines.trace(&self.ink, width, options, settle);
                (self.ink.iter_mut().zip(lines)).for_each(|(to, line)| *to = line * LINE_INK * ink);
                LINE_INK * ink
            }
            Style::Shade => {
                self.shade(luma, width, options, settle);
                let solid = densest_ink.max(LEAST_SOLID) * ink;
                self.ink.iter_mut().for_each(|value| *value *= solid);
                solid
            }
            Style::Tone => {
                self.read(luma, options.invert);
                let lines = self.lines.trace(&self.ink, width, options, settle);
                let tones = tones(contrast_range(luma), options).map(|tone| tone * densest_ink);
                let weight = LINE_INK * 0.5 * options.outline;
                (self.ink.iter_mut().zip(luma).zip(lines)).for_each(|((to, &value), line)| {
                    *to = (tones[value as usize] + line * weight) * ink;
                });
                (densest_ink + weight) * ink
            }
            Style::Ramp => {
                let tones = tones([0.0, 1.0], options).map(|tone| tone * densest_ink * ink);
                self.ink.clear();
                self.ink.extend(luma.iter().map(|&value| tones[value as usize]));
                densest_ink * ink
            }
        };
        let kernel = gaussian(MATCH_SIGMA / grain as f32);
        blur(&self.ink, width, &kernel, false, &mut self.map);
        brightest
    }

    fn read(&mut self, luma: &[u8], invert: bool) {
        let flip = if invert { 0 } else { 255 };
        self.ink.clear();
        self.ink.extend(luma.iter().map(|&value| (value ^ flip) as f32 * (1.0 / 255.0)));
    }

    fn shade(&mut self, luma: &[u8], width: usize, options: &Options, settle: bool) {
        const FINE: f32 = 0.6;
        const COARSE: f32 = 2.0;
        const LEAST: f32 = 0.5;
        const MOST: f32 = 0.65;
        const ADAPT: f32 = 0.4;
        let range = contrast_range(luma);
        let moved = |i: usize| (range[i] - self.range[i]).abs() > 0.02;
        if !settle || moved(0) || moved(1) {
            self.range = range;
        }
        let [dark, bright] = self.range;
        let gain = 3.0f32.min(1.0 / (bright - dark).max(1e-3));
        let levels: [f32; 256] = std::array::from_fn(|value| {
            let value = value as f32 / 255.0;
            let ink = if options.invert { value - dark } else { bright - value };
            (ink * gain).clamp(0.0, 1.0)
        });
        self.ink.clear();
        self.ink.extend(luma.iter().map(|&value| levels[value as usize]));
        blur(&self.ink, width, &gaussian(FINE), true, &mut self.fine);
        let rest = (COARSE * COARSE - FINE * FINE).sqrt();
        blur(&self.fine, width, &gaussian(rest), true, &mut self.around);

        let surround = Surround::new(&self.fine, width);
        let emphasis = options.detail * 2.0;
        let slope = options.contrast / (MOST - LEAST);
        let middle = (LEAST + MOST) / 2.0 + options.brightness * 0.3 - ADAPT / 2.0;
        let mut level = vec![0.0; width];
        let lines = self.fine.chunks_exact(width).zip(self.around.chunks_exact(width));
        for (y, (out, (fine, around))) in self.ink.chunks_exact_mut(width).zip(lines).enumerate() {
            surround.line(y, &mut level);
            for (((out, fine), around), level) in out.iter_mut().zip(fine).zip(around).zip(&level) {
                let ink = fine + (fine - around) * emphasis - level * ADAPT;
                let share = (ink - middle) * slope + 0.5;
                let share = larger(0.0, if share > 1.0 { 1.0 } else { share });
                *out = share * share * (3.0 - 2.0 * share);
            }
        }
    }
}

struct Surround {
    /// One line per row of cells, expanded to dot resolution horizontally only.
    bands: Vec<f32>,
    width: usize,
}

impl Surround {
    const TILE: usize = 16;

    fn new(ink: &[f32], width: usize) -> Self {
        let across = width.div_ceil(Self::TILE);
        let mut means = Vec::new();
        for band in ink.chunks(width * Self::TILE) {
            let start = means.len();
            means.resize(start + across, 0.0);
            for line in band.chunks_exact(width) {
                for (mean, part) in means[start..].iter_mut().zip(line.chunks(Self::TILE)) {
                    *mean += part.iter().sum::<f32>() / (part.len() * band.len() / width) as f32;
                }
            }
        }
        let mut smooth = Vec::new();
        blur(&means, across, &gaussian(30.0 / Self::TILE as f32), true, &mut smooth);
        let mut bands = Vec::with_capacity(smooth.len() * Self::TILE);
        for means in smooth.chunks_exact(across) {
            bands.extend((0..width).map(|x| {
                let (left, right, share) = Self::between(x, across);
                means[left] + (means[right] - means[left]) * share
            }));
        }
        Self { bands, width }
    }

    fn between(at: usize, tiles: usize) -> (usize, usize, f32) {
        let at = larger((at as f32 + 0.5) / Self::TILE as f32 - 0.5, 0.0);
        let near = (at as usize).min(tiles - 1);
        (near, (near + 1).min(tiles - 1), at - near as f32)
    }

    fn line(&self, y: usize, out: &mut [f32]) {
        let (above, below, share) = Self::between(y, self.bands.len() / self.width);
        let [above, below] = [above, below].map(|band| &self.bands[band * self.width..]);
        for ((out, above), below) in out.iter_mut().zip(above).zip(below) {
            *out = above + (below - above) * share;
        }
    }
}

fn contrast_range(luma: &[u8]) -> [f32; 2] {
    // Counting equal neighbors in one table would make each addition wait for the one before.
    let mut histograms = [[0u32; 256]; 4];
    let (groups, rest) = luma.as_chunks::<4>();
    for group in groups {
        for (histogram, &value) in histograms.iter_mut().zip(group) {
            histogram[value as usize] += 1;
        }
    }
    rest.iter().for_each(|&value| histograms[0][value as usize] += 1);
    let edge = |values: &mut dyn Iterator<Item = usize>| -> f32 {
        let mut passed = 0;
        for value in values {
            passed += histograms.iter().map(|counts| counts[value] as usize).sum::<usize>();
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
