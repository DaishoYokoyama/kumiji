use crate::Options;
use crate::filter::{blur, gaussian, larger};

const LINE_SIGMA: f32 = 0.7;
const SURROUND_SIGMA: f32 = 1.2;
const FAINTEST: f32 = 0.004;
const TILE: usize = 8;

#[derive(Default)]
pub struct Lines {
    response: Vec<f32>,
    surround: Vec<f32>,
    settled: Vec<f32>,
    settled_width: usize,
    peaks: Vec<Peak>,
    labels: Vec<u32>,
    strokes: Vec<Stroke>,
    map: Vec<f32>,
}

#[derive(Clone, Copy)]
struct Peak {
    x: u32,
    y: u32,
    strength: f32,
    label: u32,
}

/// A stroke whose `parent` is not itself has been merged into another stroke.
#[derive(Clone, Copy)]
struct Stroke {
    parent: u32,
    left: u32,
    right: u32,
    top: u32,
    bottom: u32,
    count: f32,
    strength: f32,
    crowd: f32,
}

impl Lines {
    /// Returns line strength from 0 to 1.
    /// If `settle` is true, smooths out noise where little has changed since the previous frame.
    pub fn trace(&mut self, ink: &[f32], width: usize, options: &Options, settle: bool) -> &[f32] {
        self.respond(ink, width);
        let settle = settle && (self.settled_width, self.settled.len()) == (width, ink.len());
        if settle {
            self.settle(width);
        } else {
            self.settled.clone_from(&self.response);
            self.settled_width = width;
        }
        self.thin(width);
        let threshold = self.threshold(ink.len(), options.detail);
        self.connect(width, threshold);
        self.keep_long(width, threshold, options.prune);
        &self.map
    }

    fn respond(&mut self, ink: &[f32], width: usize) {
        let rest = (SURROUND_SIGMA.powi(2) - LINE_SIGMA.powi(2)).sqrt();
        blur(ink, width, &gaussian(LINE_SIGMA), true, &mut self.response);
        blur(&self.response, width, &gaussian(rest), true, &mut self.surround);
        self.response.iter_mut().zip(&self.surround).for_each(|(line, around)| *line -= around);
    }

    /// Blending the previous frame into a cell that moved leaves ghosting, so the largest change
    /// within each cell decides the blend.
    fn settle(&mut self, width: usize) {
        const NOISE: f32 = 0.005;
        const LEAST: f32 = 0.1;
        let bands = self.response.chunks_mut(width * TILE);
        for (new, old) in bands.zip(self.settled.chunks_mut(width * TILE)) {
            let mut changes = vec![[0.0f32; TILE]; width.div_ceil(TILE)];
            for (new, old) in new.chunks_exact(width).zip(old.chunks_exact(width)) {
                let tiles = new.chunks(TILE).zip(old.chunks(TILE));
                for (most, (new, old)) in changes.iter_mut().zip(tiles) {
                    for ((most, new), old) in most.iter_mut().zip(new).zip(old) {
                        *most = larger(*most, (new - old).abs());
                    }
                }
            }
            for (new, old) in new.chunks_exact_mut(width).zip(old.chunks_exact_mut(width)) {
                let tiles = new.chunks_mut(TILE).zip(old.chunks_mut(TILE));
                for (most, (new, old)) in changes.iter().zip(tiles) {
                    let change = most.iter().copied().fold(0.0, f32::max);
                    let gain = (change / NOISE - 1.0).clamp(LEAST, 1.0);
                    for (new, old) in new.iter_mut().zip(old) {
                        *old += (*new - *old) * gain;
                        *new = *old;
                    }
                }
            }
        }
    }

    fn thin(&mut self, width: usize) {
        let broad = Broad::new(&self.surround, width);
        self.peaks.clear();
        let height = self.response.len() / width;
        let inner = if width > 2 { 1..height.saturating_sub(1) } else { 0..0 };
        let mut found = vec![false; width.saturating_sub(2)];
        for y in inner {
            let at =
                |dx: usize, dy: usize| &self.response[(y + dy - 1) * width + dx..][..width - 2];
            let center = at(1, 1);
            let sides = [
                (at(0, 1), at(2, 1)),
                (at(1, 0), at(1, 2)),
                (at(0, 0), at(2, 2)),
                (at(2, 0), at(0, 2)),
            ];
            for (x, found) in found.iter_mut().enumerate() {
                let value = center[x];
                let peaks: u32 =
                    sides.iter().map(|(a, b)| ((value > a[x]) & (value >= b[x])) as u32).sum();
                *found = (value > FAINTEST) & (peaks >= 2);
            }
            for (x, _) in found.iter().enumerate().filter(|(_, found)| **found) {
                let value = center[x];
                let strength = (value * (value * broad.at(x + 1, y)).sqrt()).sqrt();
                self.peaks.push(Peak { x: x as u32 + 1, y: y as u32, strength, label: NONE });
            }
        }
    }

    fn threshold(&self, pixels: usize, detail: f32) -> f32 {
        const BINS: usize = 512;
        const SCALE: f32 = BINS as f32 * 2.0;
        let mut histogram = [0u32; BINS];
        for peak in &self.peaks {
            histogram[((peak.strength * SCALE) as usize).min(BINS - 1)] += 1;
        }
        let budget = pixels as f32 * (0.017 + 0.12 * detail.powi(2));
        let mut passed = 0;
        for (bin, count) in histogram.iter().enumerate().rev() {
            passed += count;
            if passed as f32 > budget {
                return FAINTEST.max((bin + 1) as f32 / SCALE);
            }
        }
        FAINTEST
    }

    fn connect(&mut self, width: usize, threshold: f32) {
        const REACH: usize = 2;
        self.peaks.retain(|peak| peak.strength > threshold * 0.5);
        self.labels.clear();
        self.labels.resize(self.response.len(), NONE);
        self.strokes.clear();
        for peak in &mut self.peaks {
            let (x, y) = (peak.x as usize, peak.y as usize);
            let near = x.saturating_sub(REACH)..(x + REACH + 1).min(width);
            for above in y.saturating_sub(REACH)..=y {
                for &other in &self.labels[above * width..][near.clone()] {
                    if other != NONE && other != peak.label {
                        peak.label = join(&mut self.strokes, peak.label, other);
                    }
                }
            }
            if peak.label == NONE {
                peak.label = self.strokes.len() as u32;
                self.strokes.push(Stroke {
                    parent: peak.label,
                    left: peak.x,
                    right: peak.x,
                    top: peak.y,
                    bottom: peak.y,
                    count: 0.0,
                    strength: 0.0,
                    crowd: 0.0,
                });
            }
            let stroke = &mut self.strokes[peak.label as usize];
            stroke.left = stroke.left.min(peak.x);
            stroke.right = stroke.right.max(peak.x);
            stroke.bottom = peak.y;
            self.labels[y * width + x] = peak.label;
        }
    }

    fn keep_long(&mut self, width: usize, threshold: f32, prune: f32) {
        const LENGTH: f32 = 4.0;
        const CROWD_LENGTH: f32 = 45.0;
        const CLEAR: f32 = 2.5;
        let columns = width.div_ceil(TILE) + 2;
        let rows = (self.response.len() / width).div_ceil(TILE) + 2;
        let mut tiles = vec![0.0f32; columns * rows];
        let corner = |peak: &Peak| peak.y as usize / TILE * columns + peak.x as usize / TILE;
        self.peaks.iter().for_each(|peak| tiles[corner(peak) + columns + 1] += 1.0);
        for peak in &mut self.peaks {
            let corner = corner(peak);
            let around = (0..3).flat_map(|row| &tiles[corner + row * columns..][..3]);
            peak.label = root(&mut self.strokes, peak.label);
            let stroke = &mut self.strokes[peak.label as usize];
            stroke.count += 1.0;
            stroke.strength += peak.strength;
            stroke.crowd += around.sum::<f32>() / (9 * TILE * TILE) as f32;
        }
        self.map.clear();
        self.map.resize(self.response.len(), 0.0);
        for i in 0..self.peaks.len() {
            let peak = self.peaks[i];
            let stroke = &self.strokes[peak.label as usize];
            let [across, down] = [stroke.right - stroke.left, stroke.bottom - stroke.top]
                .map(|length| (length + 1) as f32);
            let ratio = stroke.strength / (stroke.count * threshold);
            let needed = (LENGTH / ratio + CROWD_LENGTH * stroke.crowd / stroke.count)
                * (CLEAR / ratio).min(1.0)
                * prune;
            let long = ((across.hypot(down) / needed - 0.6) * (1.0 / 1.4)).clamp(0.0, 1.0);
            let strong = (peak.strength * (4.0 / threshold) - 2.0).clamp(0.0, 1.0);
            self.draw(peak, width, long * strong);
        }
    }
}

impl Lines {
    fn draw(&mut self, peak: Peak, width: usize, strength: f32) {
        let at = peak.y as usize * width + peak.x as usize;
        let bend = |step: usize| {
            let [before, middle, after] = [at - step, at, at + step].map(|i| self.response[i]);
            (2.0 * middle - before - after, after - before)
        };
        let (across, down) = (bend(1), bend(width));
        let (step, (bend, slope)) = if across.0 > down.0 { (1, across) } else { (width, down) };
        let offset = (slope / (2.0 * bend).max(1e-6)).clamp(-0.5, 0.5);
        let beside = if offset < 0.0 { at - step } else { at + step };
        let share = offset.abs();
        self.map[at] = larger(self.map[at], strength * (1.0 - share));
        self.map[beside] = larger(self.map[beside], strength * share);
    }
}

const NONE: u32 = u32::MAX;

fn root(strokes: &mut [Stroke], mut label: u32) -> u32 {
    while strokes[label as usize].parent != label {
        let above = strokes[strokes[label as usize].parent as usize].parent;
        strokes[label as usize].parent = above;
        label = above;
    }
    label
}

/// `label` is either not set yet ([`NONE`]) or the stroke to merge into.
///
/// Labels are assigned from the top row down, so keeping the smaller one keeps `top` correct.
/// The caller then updates `bottom` to the current row.
fn join(strokes: &mut [Stroke], label: u32, other: u32) -> u32 {
    let other = root(strokes, other);
    if label == NONE || label == other {
        return other;
    }
    let (kept, gone) = (label.min(other), label.max(other));
    let from = strokes[gone as usize];
    strokes[gone as usize].parent = kept;
    let into = &mut strokes[kept as usize];
    into.left = into.left.min(from.left);
    into.right = into.right.max(from.right);
    kept
}

struct Broad {
    map: Vec<f32>,
    width: usize,
}

impl Broad {
    const SHRINK: usize = 2;

    /// `smooth` is the picture blurred with [`SURROUND_SIGMA`].
    fn new(smooth: &[f32], width: usize) -> Self {
        const SIGMA: f32 = 2.0;
        let shrink = Self::SHRINK as f32;
        let height = smooth.len() / width;
        let [across, down] = [width, height].map(|length| length.div_ceil(Self::SHRINK));
        let pick = |i: usize, length: usize| (i * Self::SHRINK + 1).min(length - 1);
        let small: Vec<f32> = (0..across * down)
            .map(|i| smooth[pick(i / across, height) * width + pick(i % across, width)])
            .collect();
        let (mut fine, mut coarse) = (Vec::new(), Vec::new());
        let rest = (SIGMA.powi(2) - SURROUND_SIGMA.powi(2)).sqrt() / shrink;
        blur(&small, across, &gaussian(rest), true, &mut fine);
        blur(&fine, across, &gaussian(SIGMA * 1.4 / shrink), true, &mut coarse);
        fine.iter_mut().zip(&coarse).for_each(|(fine, coarse)| *fine -= coarse);
        let mut beside = fine.clone();
        for (out, line) in beside.chunks_exact_mut(across).zip(fine.chunks_exact(across)) {
            out.iter_mut().zip(&line[1..]).for_each(|(out, right)| *out = larger(*out, *right));
            out[1..].iter_mut().zip(line).for_each(|(out, left)| *out = larger(*out, *left));
        }
        let mut map: Vec<f32> = beside.iter().map(|value| larger(*value, 0.0)).collect();
        if down > 1 {
            map.iter_mut()
                .zip(&beside[across..])
                .for_each(|(out, below)| *out = larger(*out, *below));
            (map[across..].iter_mut().zip(&beside))
                .for_each(|(out, above)| *out = larger(*out, *above));
        }
        Self { map, width: across }
    }

    fn at(&self, x: usize, y: usize) -> f32 {
        self.map[y / Self::SHRINK * self.width + x / Self::SHRINK]
    }
}
