use std::ops::Range;

use crate::Sheet;
use crate::filter::{add_scaled, blur, gaussian};
use crate::solve::PER_MARK;
use crate::target::MATCH_SIGMA;

pub const VERTICAL_RANK: usize = 8;
pub const RANK: usize = 40;
pub const STEP: usize = 8;
pub const STEPS: usize = RANK / STEP;
pub const LANES: usize = 8;

/// 全文字の形を、少ない数の基底画像の重み付き和で表したもの。横は隣り合う2列をまとめて扱う。
pub struct Basis {
    /// `[行][縦の基底]`。
    pub vertical: Vec<[f32; VERTICAL_RANK]>,
    /// `[列の組 * VERTICAL_RANK + 縦の基底][基底]`。
    pub horizontal: Vec<[f32; RANK]>,
    pub classes: Vec<Class>,
    pub blocks: Vec<Block>,
    ink: Vec<f32>,
}

/// 送り幅が同じ文字の集まり。`blocks` は形の大きさ（二乗和の平方根）の順に並ぶ。
pub struct Class {
    pub advance: usize,
    pub blocks: Range<usize>,
}

pub struct Block {
    pub glyphs: [u16; LANES],
    /// 置くときの減点。形の二乗和に、空白でなければ [`PER_MARK`] を足したもの。
    pub cost: [f32; LANES],
    pub coefficients: [[f32; LANES]; RANK],
    /// `[i]` は、`(i + 1) * STEP` 番目から後ろの係数の、二乗和の平方根。
    pub rest: [[f32; LANES]; STEPS],
    pub smallest: f32,
    pub largest: f32,
}

struct Shape {
    glyph: usize,
    energy: f32,
    pairs: Vec<f32>,
}

impl Basis {
    /// `sheet` の文字のうち `skip` を除いたものから作る。
    pub fn new(sheet: &Sheet, skip: Option<usize>) -> Self {
        let height = sheet.height();
        let widest = sheet.glyphs().iter().map(|glyph| glyph.advance as usize).max().unwrap_or(1);
        let pairs = widest.div_ceil(2);
        let kernel = gaussian(MATCH_SIGMA);
        let mut blurred = Vec::new();
        let mut ink = Vec::new();
        let shapes: Vec<Shape> = sheet
            .glyphs()
            .iter()
            .enumerate()
            .map(|(index, glyph)| {
                let advance = glyph.advance as usize;
                let coverage: Vec<f32> =
                    sheet.coverage(index).iter().map(|&value| value as f32 / 255.0).collect();
                ink.push(coverage.iter().sum::<f32>() / coverage.len() as f32);
                blur(&coverage, advance, &kernel, false, &mut blurred);
                let mut shape = vec![0.0; height * pairs];
                for (from, to) in blurred.chunks_exact(advance).zip(shape.chunks_exact_mut(pairs)) {
                    for (pair, to) in from.chunks(2).zip(to) {
                        *to = pair.iter().sum::<f32>() * 0.5;
                    }
                }
                let energy = blurred.iter().map(|value| value * value).sum();
                Shape { glyph: index, energy, pairs: shape }
            })
            .collect();

        let columns = shapes.iter().flat_map(|shape| {
            (0..pairs).map(|x| (0..height).map(|y| shape.pairs[y * pairs + x]).collect())
        });
        let vertical = principal_axes(columns, height, VERTICAL_RANK);
        let reduced: Vec<Vec<f32>> = shapes
            .iter()
            .map(|shape| {
                let mut reduced = vec![0.0; pairs * VERTICAL_RANK];
                for (axis, out) in vertical.iter().zip(reduced.chunks_exact_mut(pairs)) {
                    for (line, &weight) in shape.pairs.chunks_exact(pairs).zip(axis) {
                        add_scaled(out, line, weight);
                    }
                }
                reduced
            })
            .collect();
        let axes = principal_axes(reduced.iter().cloned(), pairs * VERTICAL_RANK, RANK);

        let at = |axes: &[Vec<f32>], axis: usize, i: usize| axes.get(axis).map_or(0.0, |a| a[i]);
        let mut basis = Self {
            vertical: (0..height)
                .map(|y| std::array::from_fn(|axis| at(&vertical, axis, y)))
                .collect(),
            horizontal: (0..pairs * VERTICAL_RANK)
                .map(|i| {
                    let (pair, axis) = (i / VERTICAL_RANK, i % VERTICAL_RANK);
                    std::array::from_fn(|k| at(&axes, k, axis * pairs + pair))
                })
                .collect(),
            classes: Vec::new(),
            blocks: Vec::new(),
            ink,
        };
        let mut shapes: Vec<Shape> =
            shapes.into_iter().filter(|shape| Some(shape.glyph) != skip).collect();
        let advance = |shape: &Shape| sheet.glyphs()[shape.glyph].advance as usize;
        shapes.sort_by(|a, b| advance(a).cmp(&advance(b)).then(a.energy.total_cmp(&b.energy)));
        for class in shapes.chunk_by(|a, b| advance(a) == advance(b)) {
            let start = basis.blocks.len();
            for members in class.chunks(LANES) {
                let mut block = Block {
                    glyphs: [0; LANES],
                    cost: [f32::INFINITY; LANES],
                    coefficients: [[0.0; LANES]; RANK],
                    rest: [[0.0; LANES]; STEPS],
                    smallest: members[0].energy.sqrt(),
                    largest: members[members.len() - 1].energy.sqrt(),
                };
                for (lane, shape) in members.iter().enumerate() {
                    block.glyphs[lane] = shape.glyph as u16;
                    block.cost[lane] =
                        shape.energy + if shape.energy > 0.0 { PER_MARK } else { 0.0 };
                    for (axis, row) in axes.iter().zip(&mut block.coefficients) {
                        // 組の平均どうしの積は2列ぶんの積の半分になるので、絵の側は2列の和で持つ。
                        row[lane] = dot(axis, &reduced[shape.glyph]);
                    }
                    let lengths = rest_lengths(&block.coefficients.map(|row| row[lane]));
                    for (rest, length) in block.rest.iter_mut().zip(&lengths[1..]) {
                        rest[lane] = *length;
                    }
                }
                basis.blocks.push(block);
            }
            basis
                .classes
                .push(Class { advance: advance(&class[0]), blocks: start..basis.blocks.len() });
        }
        basis
    }

    pub fn ink(&self, glyph: usize) -> f32 {
        self.ink[glyph]
    }

    pub fn densest_ink(&self) -> f32 {
        self.ink.iter().copied().fold(0.0, f32::max)
    }
}

/// `[i]` は、`i * STEP` 番目から後ろの二乗和の平方根。
pub fn rest_lengths(values: &[f32; RANK]) -> [f32; STEPS + 1] {
    let mut lengths = [0.0; STEPS + 1];
    let mut sum = 0.0;
    for (length, step) in lengths.iter_mut().zip(values.as_chunks::<STEP>().0).rev() {
        sum += step.iter().map(|value| value * value).sum::<f32>();
        *length = sum.sqrt();
    }
    lengths
}

fn dot(a: &[f32], b: &[f32]) -> f32 {
    a.iter().zip(b).map(|(a, b)| a * b).sum()
}

fn principal_axes(
    samples: impl Iterator<Item = Vec<f32>>,
    size: usize,
    count: usize,
) -> Vec<Vec<f32>> {
    let mut gram = vec![0.0f64; size * size];
    for sample in samples {
        for (i, &a) in sample.iter().enumerate().filter(|(_, a)| **a != 0.0) {
            for (cell, &b) in gram[i * size..].iter_mut().zip(&sample) {
                *cell += a as f64 * b as f64;
            }
        }
    }
    let (values, vectors) = symmetric_eigen(gram, size);
    let mut order: Vec<usize> = (0..size).collect();
    order.sort_by(|&a, &b| values[b].total_cmp(&values[a]));
    order
        .into_iter()
        .take(count)
        .map(|axis| (0..size).map(|i| vectors[axis * size + i] as f32).collect())
        .collect()
}

/// ヤコビ法による対称行列の固有分解。固有ベクトルは行に入る。
fn symmetric_eigen(mut matrix: Vec<f64>, size: usize) -> (Vec<f64>, Vec<f64>) {
    let mut vectors = vec![0.0; size * size];
    (0..size).for_each(|i| vectors[i * size + i] = 1.0);
    let total: f64 = matrix.iter().map(|value| value * value).sum();
    for _ in 0..30 {
        let mut off = 0.0;
        for p in 0..size {
            for q in p + 1..size {
                let apq = matrix[p * size + q];
                off += 2.0 * apq * apq;
                if apq * apq <= total * 1e-24 {
                    continue;
                }
                let theta = (matrix[q * size + q] - matrix[p * size + p]) / (2.0 * apq);
                let t = theta.signum() / (theta.abs() + (theta * theta + 1.0).sqrt());
                let c = 1.0 / (t * t + 1.0).sqrt();
                let s = t * c;
                for k in 0..size {
                    let (a, b) = (matrix[k * size + p], matrix[k * size + q]);
                    matrix[k * size + p] = c * a - s * b;
                    matrix[k * size + q] = s * a + c * b;
                }
                rotate_rows(&mut matrix, size, p, q, c, s);
                rotate_rows(&mut vectors, size, p, q, c, s);
            }
        }
        if off <= total * 1e-14 {
            break;
        }
    }
    ((0..size).map(|i| matrix[i * size + i]).collect(), vectors)
}

fn rotate_rows(matrix: &mut [f64], size: usize, p: usize, q: usize, c: f64, s: f64) {
    let (head, tail) = matrix.split_at_mut(q * size);
    for (a, b) in head[p * size..][..size].iter_mut().zip(&mut tail[..size]) {
        (*a, *b) = (c * *a - s * *b, s * *a + c * *b);
    }
}
