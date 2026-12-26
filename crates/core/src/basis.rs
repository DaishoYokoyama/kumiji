use std::ops::Range;

use crate::Sheet;
use crate::filter::{add_scaled, blur, gaussian};
use crate::number::{LANES, Number, Row, place};
use crate::target::MATCH_SIGMA;

pub const DOWN: usize = 8;
pub const ACROSS: usize = 7;
pub const RANK: usize = DOWN * ACROSS;
const GUIDE_RANK: usize = DOWN * 4;

/// 全文字の形を、縦の基底と横の基底の積の重み付き和で表したもの。横は隣り合う2列をまとめて扱う。
pub struct Basis {
    /// `[行][縦の基底]`。
    pub vertical: Vec<[f32; DOWN]>,
    /// 横の基底。`[列の組 / 2][横の基底][列の組 % 2]`。1は [`WEIGHT_ONE`]。
    pub horizontal: Vec<[[Number; 2]; ACROSS]>,
    pub classes: Vec<Class>,
    pub blocks: Vec<Block>,
    /// `[i]` は、`i * LANES` 番目からの [`Block`] をまとめたもの。
    pub guides: Vec<Guide>,
    /// 係数の1を表す整数。
    pub scale: f32,
    ink: Vec<f32>,
}

/// 送り幅が同じ文字の集まり。
pub struct Class {
    pub advance: usize,
    pub blank: Option<u16>,
    /// 空白のほかで、形の二乗和がいちばん小さい文字。
    pub lightest: Option<(u16, f32)>,
    /// 空白のほかの文字。
    pub blocks: Range<usize>,
}

/// 送り幅が同じで、形の似た文字の組。足りない所には、最後の文字をくり返して入れる。
pub struct Block {
    pub glyphs: [u16; LANES],
    pub energy: [f32; LANES],
    pub coefficients: [Row; RANK / 2],
}

/// 文字の組ごとの、形の平均とばらつき。
pub struct Guide {
    pub coefficients: [Row; GUIDE_RANK / 2],
    /// 平均の形の二乗和。
    pub energy: [f32; LANES],
    /// 平均からいちばん離れた文字までの距離。
    pub radius: [f32; LANES],
    /// 基底で表せない分の二乗和の、組の中での最小。
    pub unseen: [f32; LANES],
}

#[derive(Clone, Copy)]
struct Shape {
    glyph: usize,
    energy: f32,
    /// `縦の基底 + 横の基底 * DOWN` の順。
    parts: [f32; RANK],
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
        let (energies, halves): (Vec<f32>, Vec<Vec<f32>>) = sheet
            .glyphs()
            .iter()
            .enumerate()
            .map(|(index, glyph)| {
                let advance = glyph.advance as usize;
                let coverage: Vec<f32> =
                    sheet.coverage(index).iter().map(|&value| value as f32 / 255.0).collect();
                ink.push(coverage.iter().sum::<f32>() / coverage.len() as f32);
                blur(&coverage, advance, &kernel, false, &mut blurred);
                let mut halved = vec![0.0; height * pairs];
                for (from, to) in blurred.chunks_exact(advance).zip(halved.chunks_exact_mut(pairs))
                {
                    for (pair, to) in from.chunks(2).zip(to) {
                        *to = pair.iter().sum::<f32>() * 0.5;
                    }
                }
                (blurred.iter().map(|value| value * value).sum::<f32>(), halved)
            })
            .unzip();

        let columns = halves.iter().flat_map(|half| {
            (0..pairs).map(|x| (0..height).map(|y| half[y * pairs + x]).collect())
        });
        let vertical = principal_axes(columns, height, DOWN);
        let reduced: Vec<Vec<Vec<f32>>> = halves
            .iter()
            .map(|half| {
                let reduce = |axis: &Vec<f32>| {
                    let mut line = vec![0.0; pairs];
                    for (row, &weight) in half.chunks_exact(pairs).zip(axis) {
                        add_scaled(&mut line, row, weight);
                    }
                    line
                };
                vertical.iter().map(reduce).collect()
            })
            .collect();
        let horizontal = principal_axes(reduced.iter().flatten().cloned(), pairs, ACROSS);

        let parts: Vec<[f32; RANK]> = reduced
            .iter()
            .map(|lines| {
                std::array::from_fn(|i| match (horizontal.get(i / DOWN), lines.get(i % DOWN)) {
                    (Some(axis), Some(line)) => dot(axis, line),
                    _ => 0.0,
                })
            })
            .collect();
        let longest = parts.iter().map(|part| dot(part, part).sqrt()).fold(0.0, f32::max);
        let scale = LONGEST / longest.max(1e-6);
        let at = |axes: &[Vec<f32>], axis: usize, i: usize| axes.get(axis).map_or(0.0, |a| a[i]);
        let mut basis = Self {
            vertical: (0..height)
                .map(|y| std::array::from_fn(|axis| at(&vertical, axis, y)))
                .collect(),
            horizontal: (0..pairs.div_ceil(2))
                .map(|two| {
                    std::array::from_fn(|axis| {
                        [0, 1].map(|side| {
                            let line = horizontal.get(axis);
                            let weight = line.and_then(|line| line.get(two * 2 + side));
                            (weight.copied().unwrap_or(0.0) * WEIGHT_ONE).round() as Number
                        })
                    })
                })
                .collect(),
            classes: Vec::new(),
            blocks: Vec::new(),
            guides: Vec::new(),
            scale,
            ink,
        };
        let mut shapes: Vec<Shape> = (energies.into_iter().zip(parts).enumerate())
            .map(|(glyph, (energy, parts))| Shape { glyph, energy, parts })
            .filter(|shape| Some(shape.glyph) != skip)
            .collect();
        let advance = |shape: &Shape| sheet.glyphs()[shape.glyph].advance as usize;
        shapes.sort_by(|a, b| advance(a).cmp(&advance(b)).then(a.energy.total_cmp(&b.energy)));
        let mut groups = Vec::new();
        for class in shapes.chunk_by(|a, b| advance(a) == advance(b)) {
            let (blanks, marks) =
                class.split_at(class.partition_point(|shape| shape.energy <= 0.0));
            let start = groups.len();
            groups.extend(alike(marks));
            basis.classes.push(Class {
                advance: advance(&class[0]),
                blank: blanks.first().map(|shape| shape.glyph as u16),
                lightest: marks.first().map(|shape| (shape.glyph as u16, shape.energy)),
                blocks: start..groups.len(),
            });
        }
        basis.blocks = groups.iter().map(|members| Block::new(members, scale)).collect();
        basis.guides = groups.chunks(LANES).map(|groups| Guide::new(groups, scale)).collect();
        basis
    }

    pub fn ink(&self, glyph: usize) -> f32 {
        self.ink[glyph]
    }

    pub fn densest_ink(&self) -> f32 {
        self.ink.iter().copied().fold(0.0, f32::max)
    }
}

/// 係数の列のいちばん長いものを、整数でこの長さにそろえる。i16 の列 [`RANK`] 個との内積が
/// i32 に収まる。
const LONGEST: f32 = 4096.0;
pub const WEIGHT_ONE: f32 = 4096.0;

fn quantize<const N: usize>(parts: [&[f32; RANK]; LANES], scale: f32) -> [Row; N] {
    std::array::from_fn(|pair| {
        let mut row = Row::default();
        for (lane, parts) in parts.iter().enumerate() {
            for half in 0..2 {
                row[place(lane, half)] = (parts[pair * 2 + half] * scale).round() as Number;
            }
        }
        row
    })
}

impl Block {
    fn new(members: &[Shape], scale: f32) -> Self {
        let members: [&Shape; LANES] =
            std::array::from_fn(|lane| &members[lane.min(members.len() - 1)]);
        Self {
            glyphs: members.map(|shape| shape.glyph as u16),
            energy: members.map(|shape| shape.energy),
            coefficients: quantize(members.map(|shape| &shape.parts), scale),
        }
    }
}

impl Guide {
    fn new(groups: &[Vec<Shape>], scale: f32) -> Self {
        let groups: [&Vec<Shape>; LANES] =
            std::array::from_fn(|lane| &groups[lane.min(groups.len() - 1)]);
        let means = groups.map(|group| mean(group));
        let far = |lane: usize| {
            let far = groups[lane].iter().map(|shape| distance(&shape.parts, &means[lane]));
            (2.0 * far.fold(0.0, f32::max)).sqrt()
        };
        let unseen = |group: &Vec<Shape>| {
            let unseen =
                group.iter().map(|shape| shape.energy - 2.0 * dot(&shape.parts, &shape.parts));
            unseen.fold(f32::INFINITY, f32::min)
        };
        Self {
            coefficients: quantize(std::array::from_fn(|lane| &means[lane]), scale),
            energy: std::array::from_fn(|lane| {
                2.0 * dot(&means[lane][..GUIDE_RANK], &means[lane][..GUIDE_RANK])
            }),
            radius: std::array::from_fn(far),
            unseen: groups.map(unseen),
        }
    }
}

fn alike(shapes: &[Shape]) -> Vec<Vec<Shape>> {
    let mut left = shapes.to_vec();
    let mut groups = Vec::new();
    while !left.is_empty() {
        let mut from = |center: [f32; RANK]| {
            left.sort_by(|a, b| {
                distance(&a.parts, &center).total_cmp(&distance(&b.parts, &center))
            });
            (left[0], left[left.len() - 1])
        };
        let center = mean(shapes);
        let (_, farthest) = from(center);
        from(farthest.parts);
        groups.push(left.drain(..left.len().min(LANES)).collect());
    }
    groups
}

fn mean(shapes: &[Shape]) -> [f32; RANK] {
    std::array::from_fn(|i| {
        shapes.iter().map(|shape| shape.parts[i]).sum::<f32>() / shapes.len() as f32
    })
}

fn distance(a: &[f32; RANK], b: &[f32; RANK]) -> f32 {
    a.iter().zip(b).map(|(a, b)| (a - b) * (a - b)).sum()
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
