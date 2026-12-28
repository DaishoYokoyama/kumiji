use std::ops::Range;

use crate::Sheet;
use crate::filter::{add_scaled, blur, gaussian};
use crate::number::{LANES, Number, Row, place};

/// Number of values that represent one picture column.
pub const DOWN: usize = LANES;
/// Number of values that represent a glyph shape. A multiple of [`LANES`].
pub const RANK: usize = 24;

/// Blur strength, in pixels, used when matching the glyph sheet.
pub const MATCH_SIGMA: f32 = 1.0;

/// All glyph shapes as weighted sums of a few basis images, at the same dot resolution as pictures.
pub struct Basis {
    /// Picture height of one row.
    pub dots: usize,
    /// Weights that reduce a picture column to [`DOWN`] values, as `[row][component]`. Empty when
    /// no reduction is needed.
    pub vertical: Vec<[f32; DOWN]>,
    /// Basis images, `[basis group][column * (DOWN / 2) + component pair]`. A weight of 1 is stored
    /// as [`WEIGHT_ONE`].
    pub pictures: [Vec<Row>; RANK / LANES],
    pub classes: Vec<Class>,
    pub blocks: Vec<Block>,
    /// `[i]` belongs to the [`Block`]s from number `i * TWIN` on.
    pub coefficients: Vec<Twin>,
    /// The integer that stands for a coefficient of 1.
    pub scale: f32,
    ink: Vec<f32>,
}

/// The glyphs that share an advance width.
pub struct Class {
    /// Advance width in pixels.
    pub advance: usize,
    pub blank: Option<u16>,
    /// The smallest sum of squares among the shapes of non-blank glyphs.
    pub lightest: f32,
    /// The non-blank glyphs.
    pub blocks: Range<usize>,
}

/// Number of glyphs in a [`Block`].
pub const MEMBERS: usize = LANES / 2;
/// Number of [`Block`]s in a [`Twin`].
pub const TWIN: usize = 4;

/// A block of glyphs with the same advance width. Unused slots repeat the last glyph.
pub struct Block {
    pub glyphs: [u16; MEMBERS],
    pub energy: [f32; MEMBERS],
}

/// Coefficients of [`TWIN`] [`Block`]s, `[component pair][first or last two]`.
pub type Twin = [[Row; 2]; RANK / 2];

struct Shape {
    glyph: u16,
    energy: f32,
    parts: [f32; RANK],
}

impl Basis {
    /// Builds from the glyphs of `sheet` except `skip`.
    pub fn new(sheet: &Sheet, skip: Option<usize>) -> Self {
        let (height, grain) = (sheet.dots(), sheet.grain());
        let area = (grain * grain) as f32;
        let widest = sheet.glyphs().iter().map(|glyph| glyph.advance as usize).max().unwrap_or(1);
        let width = widest.div_ceil(grain);
        let kernel = gaussian(MATCH_SIGMA);
        let mut blurred = Vec::new();
        let mut ink = Vec::new();
        let shapes: Vec<Vec<f32>> = (sheet.glyphs().iter().enumerate())
            .map(|(index, glyph)| {
                let advance = glyph.advance as usize;
                let coverage: Vec<f32> =
                    sheet.coverage(index).iter().map(|&value| value as f32 / 255.0).collect();
                ink.push(coverage.iter().sum::<f32>() / coverage.len() as f32);
                blur(&coverage, advance, &kernel, false, &mut blurred);
                let mut dots = vec![0.0; height * width];
                for (i, value) in blurred.iter().enumerate() {
                    dots[i / advance / grain * width + i % advance / grain] += value / area;
                }
                dots
            })
            .collect();

        let columns = shapes.iter().flat_map(|shape| {
            (0..width).map(|x| (0..height).map(|y| shape[y * width + x]).collect())
        });
        let vertical = if height <= DOWN {
            (0..height).map(|y| (0..height).map(|i| (i == y) as u8 as f32).collect()).collect()
        } else {
            principal_axes(columns, height, DOWN)
        };
        let reduced: Vec<Vec<Vec<f32>>> = shapes
            .iter()
            .map(|shape| {
                let reduce = |axis: &Vec<f32>| {
                    let mut line = vec![0.0; width];
                    for (row, &weight) in shape.chunks_exact(width).zip(axis) {
                        add_scaled(&mut line, row, weight);
                    }
                    line
                };
                vertical.iter().map(reduce).collect()
            })
            .collect();
        const ACROSS: usize = 8;
        let horizontal = principal_axes(reduced.iter().flatten().cloned(), width, ACROSS);
        let small: Vec<Vec<f32>> = reduced
            .iter()
            .map(|lines| {
                let products = |axis: &Vec<f32>| lines.iter().map(|line| dot(axis, line)).collect();
                horizontal.iter().flat_map(|axis| -> Vec<f32> { products(axis) }).collect()
            })
            .collect();
        let axes = principal_axes(small.iter().cloned(), small[0].len(), RANK);
        let shapes = (small.iter().zip(&shapes).enumerate())
            .filter(|&(glyph, _)| Some(glyph) != skip)
            .map(|(glyph, (small, shape))| Shape {
                glyph: glyph as u16,
                energy: dot(shape, shape) * area,
                parts: std::array::from_fn(|i| axes.get(i).map_or(0.0, |axis| dot(axis, small))),
            });
        let mut shapes: Vec<Shape> = shapes.collect();
        let longest = shapes.iter().map(|shape| dot(&shape.parts, &shape.parts).sqrt());
        let scale = LONGEST / longest.fold(1e-6, f32::max);
        let at = |axes: &[Vec<f32>], axis: usize, i: usize| {
            axes.get(axis).and_then(|axis| axis.get(i)).copied().unwrap_or(0.0)
        };

        let picture = |rank: usize, x: usize, part: usize| -> f32 {
            let Some(axis) = axes.get(rank) else { return 0.0 };
            (horizontal.iter().zip(axis.chunks(vertical.len())))
                .map(|(line, parts)| line[x] * parts.get(part).copied().unwrap_or(0.0))
                .sum()
        };
        let pictures = std::array::from_fn(|group| {
            let rows = (0..width * DOWN / 2).map(|i| {
                let mut row = Row::default();
                for lane in 0..LANES {
                    for half in 0..2 {
                        let (x, part) = (i / (DOWN / 2), i % (DOWN / 2) * 2 + half);
                        let weight = picture(group * LANES + lane, x, part) * WEIGHT_ONE;
                        row[place(lane, half)] = weight.round() as Number;
                    }
                }
                row
            });
            rows.collect()
        });

        let advance = |shape: &Shape| sheet.glyphs()[shape.glyph as usize].advance as usize;
        shapes.sort_by(|a, b| advance(a).cmp(&advance(b)).then(a.energy.total_cmp(&b.energy)));
        let mut classes = Vec::new();
        let mut blocks = Vec::new();
        for class in shapes.chunk_by(|a, b| advance(a) == advance(b)) {
            let (blanks, marks) =
                class.split_at(class.partition_point(|shape| shape.energy <= 0.0));
            let start = blocks.len();
            blocks.extend(marks.chunks(MEMBERS).map(Block::new));
            classes.push(Class {
                advance: advance(&class[0]),
                blank: blanks.first().map(|shape| shape.glyph),
                lightest: marks.first().map_or(f32::INFINITY, |shape| shape.energy),
                blocks: start..blocks.len(),
            });
        }
        let mut parts = vec![[0.0; RANK]; sheet.glyphs().len()];
        shapes.iter().for_each(|shape| parts[shape.glyph as usize] = shape.parts);
        let coefficients = (blocks.chunks(TWIN))
            .map(|blocks| {
                let mut twin = [[Row::default(); 2]; RANK / 2];
                for (at, &glyph) in blocks.iter().flat_map(|block| &block.glyphs).enumerate() {
                    for (i, part) in parts[glyph as usize].iter().enumerate() {
                        twin[i / 2][at / LANES][place(at % LANES, i % 2)] =
                            (part * scale).round() as Number;
                    }
                }
                twin
            })
            .collect();
        Self {
            dots: height,
            vertical: (0..if height <= DOWN { 0 } else { height })
                .map(|y| std::array::from_fn(|axis| at(&vertical, axis, y)))
                .collect(),
            pictures,
            classes,
            blocks,
            coefficients,
            scale,
            ink,
        }
    }

    pub fn ink(&self, glyph: usize) -> f32 {
        self.ink[glyph]
    }

    pub fn densest_ink(&self) -> f32 {
        self.ink.iter().copied().fold(0.0, f32::max)
    }
}

/// The longest coefficient vector is scaled to this length in integers, so that its dot product
/// with a vector of [`RANK`] i16 values fits in an i32.
const LONGEST: f32 = 4096.0;
pub const WEIGHT_ONE: f32 = 4096.0;

impl Block {
    fn new(members: &[Shape]) -> Self {
        let at = |lane: usize| &members[lane.min(members.len() - 1)];
        Self {
            glyphs: std::array::from_fn(|lane| at(lane).glyph),
            energy: std::array::from_fn(|lane| at(lane).energy),
        }
    }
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

/// Eigendecomposition of a symmetric matrix by the Jacobi method. Eigenvectors are in the rows.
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
