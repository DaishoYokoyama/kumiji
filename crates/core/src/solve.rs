use std::ops::Range;

use crate::basis::{Basis, Class, DOWN, RANK, Twin, WEIGHT_ONE};
use crate::filter::larger;
use crate::number::{
    Column, LANES, Number, Row, Sum, add_products, apart, energy, real, round, shrink, transpose,
};
use crate::{Placed, Sheet};

const PER_GLYPH: f32 = 1e-3;
/// 絵の二乗和のうち、これから先の文字で点数に変えられる割合の見込み。
const GAIN: f32 = 0.8;
const MARGIN: f32 = 0.1;
/// これより文字の組が少ないと、位置を飛ばしたときに点数が大きく下がる。
const FEWEST_BLOCKS: usize = 16;
/// `tests/engine.rs` と `examples/optimality.rs` にも同じ値がある。
const PER_MARK: f32 = 0.4;
/// 変わっていないとみなす違い。絵の値そのものと、絵の値の最大に対する割合の、小さいほう。
const UNMOVED: f32 = 0.05;
const UNMOVED_SHARE: f32 = 0.15;
/// このフレーム数に1回は、どんなに小さい違いも写す。無視した違いを残し続けないため。
const REFRESH: usize = 32;
const AHEAD: usize = 16;

pub struct Solver {
    basis: Basis,
    grain: usize,
    /// 半角スペースの番号。掲示板は行頭と連続の半角スペースを消すので、別に扱う。
    lone_space: Option<usize>,
    /// 文字ごとの、組の番号と組の中の番号。空白は None。
    seats: Vec<Option<(u16, u8)>>,
    rows: Vec<Traced>,
    /// 列の整数の1が表す大きさ。
    unit: f32,
    brightest: f32,
    frame: usize,
    paths: Paths,
    products: [Products; 2],
    /// 送り幅の種類ごとの、送り幅と、白い所での点数。
    advances: Vec<usize>,
    blank_scores: Vec<f32>,
    mark_cost: f32,
    margin: f32,
}

/// 動的計画法の表。どれも、行の左端からの位置で引く。
#[derive(Default)]
struct Paths {
    /// 直前が半角スペースでないときと、半角スペースのときの最高点。
    best: [Vec<f32>; 2],
    from: [Vec<Step>; 2],
    /// そこまでの絵から取れたはずの点。
    cost: Vec<f32>,
    /// 最高点から `cost` を引いたもの。
    worth: Vec<f32>,
}

/// ある位置までの最高点を出した、最後の1文字。
#[derive(Clone, Copy, Default)]
struct Step {
    /// 文字の番号か、送り幅の種類の番号。種類のときは、いちばん合う文字をあとで選ぶ。
    which: u16,
    is_glyph: bool,
    state: u8,
}

impl Step {
    fn glyph(glyph: usize, state: usize) -> Self {
        Self { which: glyph as u16, is_glyph: true, state: state as u8 }
    }

    fn best(kind: usize, state: usize) -> Self {
        Self { which: kind as u16, is_glyph: false, state: state as u8 }
    }
}

#[derive(Default)]
struct Traced {
    columns: Vec<Column>,
    /// その列より左の、絵の二乗和。
    seen: Vec<f32>,
    /// その列より左にある、空でない列の数。
    filled: Vec<u32>,
    /// その列より左にある、1つ左と違う列の数。
    turns: Vec<u32>,
    /// `[位置 * 送り幅の種類 + 種類]`。種類ごとの、いちばん合う文字の点数。
    scores: Vec<f32>,
    ready: Vec<bool>,
}

/// ある列から先の絵と、全部の文字との内積。
#[derive(Default)]
struct Products {
    column: usize,
    sums: Vec<[Sum; LANES]>,
}

impl Solver {
    pub fn new(sheet: &Sheet) -> Self {
        let find = |ch| sheet.glyphs().iter().position(|glyph| glyph.ch == ch);
        let lone_space = find('\u{3000}').and(find(' '));
        let basis = Basis::new(sheet, lone_space);
        let mut seats = vec![None; sheet.glyphs().len()];
        for (index, block) in basis.blocks.iter().enumerate() {
            for (lane, &glyph) in block.glyphs.iter().enumerate() {
                seats[glyph as usize] = Some((index as u16, lane as u8));
            }
        }
        let advances = basis.classes.iter().map(|class| class.advance).collect();
        let margin = if basis.blocks.len() < FEWEST_BLOCKS { f32::INFINITY } else { MARGIN };
        Self {
            basis,
            grain: sheet.grain(),
            lone_space,
            seats,
            rows: Vec::new(),
            unit: 0.0,
            brightest: 0.0,
            frame: 0,
            paths: Paths::default(),
            products: Default::default(),
            advances,
            blank_scores: Vec::new(),
            mark_cost: PER_MARK,
            margin,
        }
    }

    pub fn basis(&self) -> &Basis {
        &self.basis
    }

    /// 1枚の変換を始める。`brightest` は、絵の値がとりうる最大。
    pub fn begin(&mut self, rows: usize, brightest: f32, whitespace: f32) {
        self.frame = self.frame.wrapping_add(1);
        let mark_cost = PER_MARK * whitespace;
        let longest = brightest.max(1e-6) * (self.basis.dots as f32).sqrt();
        let unit = longest / i16::MAX as f32;
        if self.rows.len() != rows || (self.unit, self.mark_cost) != (unit, mark_cost) {
            self.rows.clear();
            self.rows.resize_with(rows, Traced::default);
            (self.unit, self.mark_cost) = (unit, mark_cost);
            self.brightest = brightest;
            self.blank_scores = (self.basis.classes.iter())
                .map(|class| if class.blank.is_some() { mark_cost } else { -class.lightest })
                .collect();
        }
    }

    /// `strip` を `row` 行目の絵として覚える。前と変わっていれば true を返す。
    ///
    /// `settle` が true なら、わずかな違いは無視する。
    pub fn trace(&mut self, row: usize, strip: &[f32], dots: usize, settle: bool) -> bool {
        let Self { basis, rows, unit, brightest, frame, grain, .. } = self;
        let traced = &mut rows[row];
        let reach = basis.reach();
        let kinds = basis.classes.len();
        let known = traced.columns.len() == dots + reach;
        if !known {
            traced.columns.clear();
            traced.columns.resize(dots + reach, Default::default());
            traced.scores.clear();
            traced.scores.resize((dots + 1) * *grain * kinds, 0.0);
            traced.ready.clear();
            traced.ready.resize((dots + 1) * *grain, false);
        }
        let refresh = (row + *frame).is_multiple_of(REFRESH);
        let limit = if settle && known && !refresh {
            UNMOVED.min(*brightest * UNMOVED_SHARE) / *unit
        } else {
            0.0
        };
        let per_unit = 1.0 / *unit;
        let mut changed = !known;
        let blank = Column::default();
        let mut stale = 0;
        for (start, olds) in (0..dots).step_by(LANES).zip(traced.columns.chunks_mut(LANES)) {
            let news = basis.columns(strip, dots, start, per_unit);
            for ((x, new), old) in (start..dots).zip(&news).zip(olds) {
                // 白に戻った列は必ず写す。わずかな残りでも、文字が加点で居座る。
                let cleared = !apart(new, &blank, 0.0) && apart(old, &blank, 0.0);
                if cleared || apart(new, old, limit) {
                    *old = *new;
                    changed = true;
                    let first = (x.saturating_sub(reach) * *grain).max(stale);
                    stale = (x + 1) * *grain;
                    traced.ready[first..stale].fill(false);
                }
            }
        }
        if changed {
            let scale = *unit * *unit * *grain as f32;
            traced.seen.clear();
            traced.filled.clear();
            traced.turns.clear();
            let (mut seen, mut filled, mut turns) = (0.0, 0, 0);
            let mut left = Column::default();
            for column in &traced.columns {
                let squares = energy(column);
                traced.seen.push(seen);
                traced.filled.push(filled);
                turns += apart(column, &left, 0.0) as u32;
                traced.turns.push(turns);
                seen += squares * scale;
                filled += (squares > 0.0) as u32;
                left = *column;
            }
            traced.seen.push(seen);
            traced.filled.push(filled);
        }
        changed
    }

    /// 覚えた `row` 行目を写す文字の並びを `out` の末尾に足す。
    ///
    /// `previous` と同じ位置に同じ文字を置くと `stability` だけ加点する。
    pub fn solve_row(
        &mut self,
        sheet: &Sheet,
        row: usize,
        width: usize,
        previous: &[Placed],
        stability: f32,
        out: &mut Vec<Placed>,
    ) {
        let (mark_cost, margin, grain) = (self.mark_cost, self.margin, self.grain);
        let mut traced = std::mem::take(&mut self.rows[row]);
        let kinds = self.basis.classes.len();
        let widest = self.basis.classes.last().map_or(0, |class| class.advance);
        self.products.iter_mut().for_each(|products| products.column = usize::MAX);

        let Paths { mut best, mut from, mut cost, mut worth } = std::mem::take(&mut self.paths);
        for (best, from) in best.iter_mut().zip(&mut from) {
            best.clear();
            best.resize(width + 1, f32::NEG_INFINITY);
            from.clear();
            from.resize(width + 1, Step::default());
        }
        let start = self.lone_space.is_some() as usize;
        best[start][0] = 0.0;
        cost.clear();
        for pair in traced.seen.windows(2).take(width / grain) {
            let step = (pair[1] - pair[0]) * GAIN;
            let left = pair[0] * (GAIN * grain as f32);
            cost.extend((0..grain).map(|within| left + step * within as f32));
        }
        cost.resize(width + 1, traced.seen[width / grain] * GAIN * grain as f32);
        worth.clear();
        let span = widest.next_multiple_of(AHEAD);
        worth.resize(width + 1 + span, f32::NEG_INFINITY);

        let mut previous = previous.iter().peekable();
        for x in 0..width {
            while previous.next_if(|placed| (placed.x as usize) < x).is_some() {}
            let [plain, after_space] = [best[0][x], best[1][x]];
            let (base, state) = if after_space > plain { (after_space, 1) } else { (plain, 0) };
            if base == f32::NEG_INFINITY {
                continue;
            }
            if beaten(&worth[x + 1..][..span], base + margin - cost[x]) {
                continue;
            }
            if let Some(space) = self.lone_space {
                let end = x + sheet.glyphs()[space].advance as usize;
                if end <= width && plain - PER_GLYPH > best[1][end] {
                    best[1][end] = plain - PER_GLYPH;
                    worth[end] = larger(worth[end], best[1][end] - cost[end]);
                    from[1][end] = Step::glyph(space, 0);
                }
            }

            if let Some(kept) = previous.next_if(|placed| placed.x as usize == x) {
                let glyph = kept.glyph as usize;
                let end = x + sheet.glyphs()[glyph].advance as usize;
                let space = (Some(glyph) == self.lone_space) as usize;
                let total =
                    if space == 1 { plain } else { base + self.score(&traced.columns, glyph, x) }
                        - PER_GLYPH
                        + stability;
                if total > best[space][end] {
                    best[space][end] = total;
                    worth[end] = larger(worth[end], total - cost[end]);
                    from[space][end] = Step::glyph(glyph, if space == 1 { 0 } else { state });
                }
            }

            if !traced.ready[x] {
                self.fill_scores(&mut traced, x);
            }
            let scores = &traced.scores[x * kinds..][..kinds];
            let base = base - mark_cost - PER_GLYPH;
            let (best, worth) = (&mut best[0][x..], &mut worth[x..]);
            let (cost, from) = (&cost[x..], &mut from[0][x..]);
            for (kind, (&advance, score)) in self.advances.iter().zip(scores).enumerate() {
                let Some(best) = best.get_mut(advance) else { break };
                let total = base + score;
                if total > *best {
                    *best = total;
                    worth[advance] = larger(worth[advance], total - cost[advance]);
                    from[advance] = Step::best(kind, state);
                }
            }
        }

        let (mut x, mut state, mut top) = (0, start, 0.0);
        for (end_state, totals) in best.iter().enumerate() {
            for (end, &total) in totals.iter().enumerate() {
                if total > top || total == top && end < x {
                    (x, state, top) = (end, end_state, total);
                }
            }
        }
        let first = out.len();
        while x > 0 {
            let step = from[state][x];
            let glyph = match step.is_glyph {
                true => step.which,
                false => {
                    let class = &self.basis.classes[step.which as usize];
                    self.best_glyph(&traced.columns, class, x - class.advance)
                }
            };
            x -= sheet.glyphs()[glyph as usize].advance as usize;
            state = step.state as usize;
            out.push(Placed { glyph: glyph as u32, x: x as u32 });
        }
        out[first..].reverse();
        self.paths = Paths { best, from, cost, worth };
        self.rows[row] = traced;
    }

    pub fn candidates(
        &self,
        sheet: &Sheet,
        strip: &[f32],
        width: usize,
        x: usize,
        count: usize,
    ) -> Vec<(u32, f32)> {
        let dots = width / self.grain;
        let mut columns: Vec<Column> = (0..dots.next_multiple_of(LANES))
            .step_by(LANES)
            .flat_map(|start| self.basis.columns(strip, dots, start, 1.0 / self.unit))
            .collect();
        columns.truncate(dots);
        columns.resize(dots + self.basis.reach(), Column::default());
        let mut scored: Vec<(u32, f32)> = (sheet.glyphs().iter().enumerate())
            .filter(|&(glyph, _)| Some(glyph) != self.lone_space)
            .filter(|(_, shape)| x + shape.advance as usize <= width)
            .map(|(glyph, _)| (glyph as u32, self.score(&columns, glyph, x)))
            .collect();
        scored.sort_by(|a, b| b.1.total_cmp(&a.1));
        scored.truncate(count);
        scored
    }

    fn fill_scores(&mut self, traced: &mut Traced, x: usize) {
        let kinds = self.basis.classes.len();
        let (left, within) = (x / self.grain, x % self.grain);
        let reach = self.basis.reach();
        traced.ready[x] = true;
        let mark_cost = self.mark_cost;
        let or_blank = |class: &Class, score: f32| match class.blank {
            Some(_) => larger(score, mark_cost),
            None => score,
        };
        if x >= self.grain && traced.ready[x - self.grain] {
            let end = (left + reach).min(traced.turns.len() - 1);
            if traced.turns[end] == traced.turns[left - 1] {
                let from = (x - self.grain) * kinds;
                traced.scores.copy_within(from..from + kinds, x * kinds);
                return;
            }
        }
        let right = (left + reach + 1).min(traced.columns.len());
        let scores = &mut traced.scores[x * kinds..][..kinds];
        if traced.filled[right] == traced.filled[left] {
            scores.copy_from_slice(&self.blank_scores);
            return;
        }
        self.multiply(&traced.columns, left);
        let unit = self.score_unit();
        if within == 0 {
            let products = self.products_at(left);
            for (score, class) in scores.iter_mut().zip(&self.basis.classes) {
                let most = highest(class, |block| {
                    let energy = &self.basis.blocks[block].energy;
                    std::array::from_fn(|lane| real(products[block][lane]) * unit - energy[lane])
                });
                *score = or_blank(class, most);
            }
        } else {
            self.multiply(&traced.columns, left + 1);
            let [near, far] = [left, left + 1].map(|column| self.products_at(column));
            let share = within as f32 / self.grain as f32;
            let (near_unit, far_unit) = (unit * (1.0 - share), unit * share);
            for (score, class) in scores.iter_mut().zip(&self.basis.classes) {
                let most = highest(class, |block| {
                    let energy = &self.basis.blocks[block].energy;
                    std::array::from_fn(|lane| {
                        real(near[block][lane]) * near_unit + real(far[block][lane]) * far_unit
                            - energy[lane]
                    })
                });
                *score = or_blank(class, most);
            }
        }
    }

    fn products_at(&self, column: usize) -> &[[Sum; LANES]] {
        &self.products[column % 2].sums
    }

    /// `column` から先の絵と全部の文字との内積を、`products[column % 2]` に入れる。
    fn multiply(&mut self, columns: &[Column], column: usize) {
        let products = &mut self.products[column % 2];
        if products.column == column {
            return;
        }
        products.column = column;
        let features = self.basis.features(columns, column);
        products.sums.clear();
        products.sums.resize(self.basis.coefficients.len() * 2, [Sum::default(); LANES]);
        let sums = products.sums.as_chunks_mut::<2>().0;
        for (sums, twin) in sums.iter_mut().zip(&self.basis.coefficients) {
            *sums = multiply_twin(twin, &features);
        }
    }

    fn score_unit(&self) -> f32 {
        let area = (self.grain * self.grain) as f32;
        2.0 * area * self.unit * (1 << SHIFT) as f32 / WEIGHT_ONE / self.basis.scale
    }

    /// `x` から置くときの、`block` 番目の組の点数を順に返す。空白以外の文字の減点は入れない。
    fn block_scores<'a>(
        &'a self,
        columns: &[Column],
        x: usize,
        blocks: Range<usize>,
    ) -> impl Iterator<Item = [f32; LANES]> + 'a {
        let left = x / self.grain;
        let share = (x % self.grain) as f32 / self.grain as f32;
        let unit = self.score_unit();
        let features = [left, left + 1].map(|column| self.basis.features(columns, column));
        let twins = blocks.start / 2..blocks.end.div_ceil(2);
        let skipped = blocks.start % 2;
        twins
            .flat_map(move |twin| {
                let twin = &self.basis.coefficients[twin];
                let [near, far] = [0, 1].map(|i| multiply_twin(twin, &features[i]));
                [0, 1].map(|side| {
                    std::array::from_fn(|lane| {
                        let (near, far) = (real(near[side][lane]), real(far[side][lane]));
                        (near * (1.0 - share) + far * share) * unit
                    })
                })
            })
            .skip(skipped)
            .zip(&self.basis.blocks[blocks])
            .map(|(products, block): ([f32; LANES], _)| {
                std::array::from_fn(|lane| products[lane] - block.energy[lane])
            })
    }

    fn score(&self, columns: &[Column], glyph: usize, x: usize) -> f32 {
        let Some((block, lane)) = self.seats[glyph] else { return 0.0 };
        let block = block as usize;
        let mut scores = self.block_scores(columns, x, block..block + 1);
        scores.next().map_or(0.0, |scores| scores[lane as usize]) - self.mark_cost
    }

    fn best_glyph(&self, columns: &[Column], class: &Class, x: usize) -> u16 {
        let mut found = class.blank.map_or((f32::NEG_INFINITY, 0), |blank| (self.mark_cost, blank));
        let blocks = &self.basis.blocks[class.blocks.clone()];
        for (scores, block) in self.block_scores(columns, x, class.blocks.clone()).zip(blocks) {
            for (score, glyph) in scores.into_iter().zip(block.glyphs) {
                if score > found.0 {
                    found = (score, glyph);
                }
            }
        }
        found.1
    }
}

/// `ahead` の長さは [`AHEAD`] の倍数。
fn beaten(ahead: &[f32], reached: f32) -> bool {
    ahead
        .as_chunks::<AHEAD>()
        .0
        .iter()
        .any(|ahead| ahead.iter().fold(false, |any, worth| any | (*worth > reached)))
}

const SHIFT: u32 = 15;

impl Basis {
    /// 1つの文字が覆う列の数の最大。
    fn reach(&self) -> usize {
        self.pictures[0].len() / (DOWN / 2)
    }

    /// 幅 `width` の絵の、`start` から先の [`LANES`] 列。絵の外は0。
    fn columns(&self, strip: &[f32], width: usize, start: usize, scale: f32) -> [Column; LANES] {
        let mut rows = [[0.0f32; LANES]; DOWN];
        let lines = strip.chunks_exact(width).map(|line| &line[start..]);
        if self.vertical.is_empty() {
            for (row, line) in rows.iter_mut().zip(lines) {
                match line.first_chunk() {
                    Some(line) => *row = *line,
                    None => row[..line.len()].copy_from_slice(line),
                }
            }
        } else {
            for (line, weights) in lines.zip(&self.vertical) {
                for (row, weight) in rows.iter_mut().zip(weights) {
                    row.iter_mut().zip(line).for_each(|(sum, value)| *sum += value * weight);
                }
            }
        }
        transpose(&rows.map(|row| round(&row, scale)))
    }

    fn features(&self, columns: &[Column], column: usize) -> [Number; RANK] {
        let window = columns[column..].as_flattened();
        let mut features = [Number::default(); RANK];
        for (features, rows) in features.as_chunks_mut::<LANES>().0.iter_mut().zip(&self.pictures) {
            *features = multiply(rows, window).map(|sum| shrink(sum, SHIFT));
        }
        features
    }
}

fn multiply(rows: &[Row], features: &[Number]) -> [Sum; LANES] {
    let mut sums = [Sum::default(); LANES];
    let steps = rows.as_chunks::<4>().0.iter().zip(features.as_chunks::<8>().0);
    for (rows, features) in steps {
        for (row, pair) in rows.iter().zip(features.as_chunks::<2>().0) {
            add_products(&mut sums, row, *pair);
        }
    }
    sums
}

fn multiply_twin(twin: &Twin, features: &[Number; RANK]) -> [[Sum; LANES]; 2] {
    let mut sums = [[Sum::default(); LANES]; 2];
    for (rows, pair) in twin.iter().zip(features.as_chunks::<2>().0) {
        for (sums, row) in sums.iter_mut().zip(rows) {
            add_products(sums, row, *pair);
        }
    }
    sums
}

fn highest(class: &Class, scores: impl Fn(usize) -> [f32; LANES]) -> f32 {
    let mut most = [f32::NEG_INFINITY; LANES];
    for block in class.blocks.clone() {
        for (most, score) in most.iter_mut().zip(scores(block)) {
            *most = larger(*most, score);
        }
    }
    most.into_iter().fold(f32::NEG_INFINITY, larger)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Glyph;

    fn sheet(grain: usize) -> Sheet {
        let height = LANES * grain;
        let mut glyphs = vec![Glyph { ch: '\u{3000}', advance: height as u16 }];
        let mut coverage = vec![0; height * height];
        for i in 0..40 {
            let advance = [5, 8, 11, height][i % 4].min(height);
            glyphs.push(Glyph { ch: char::from(b'0' + i as u8), advance: advance as u16 });
            coverage.extend((0..advance * height).map(|at| {
                let (x, y) = (at % advance, at / advance);
                let filled = match i % 3 {
                    0 => x + 1 == advance && y >= i / 4,
                    1 => x == 0 && y >= i / 4,
                    _ => (x * 5 + y * 3) % 7 < 1 + i % 5,
                };
                if filled { 255 } else { 0 }
            }));
        }
        Sheet::new(height, glyphs, &coverage).unwrap()
    }

    #[test]
    fn ignored_changes_are_picked_up_later() {
        let mut solver = Solver::new(&sheet(1));
        let mut trace = |level: f32| {
            solver.begin(3, 1.0, 1.0);
            [0, 1, 2].map(|row| solver.trace(row, &[level; 16 * LANES], 16, true))
        };
        trace(0.5);
        let picked = (0..REFRESH).map(|_| trace(0.52));
        let counts = picked.fold([0; 3], |sum, now| [0, 1, 2].map(|i| sum[i] + now[i] as u32));
        assert_eq!(counts, [1; 3]);
    }

    #[test]
    fn scores_kept_from_earlier_frames_equal_fresh_ones() {
        const DOTS: usize = 40;
        for grain in 1..=3 {
            let sheet = sheet(grain);
            let mut solver = Solver::new(&sheet);
            solver.begin(1, 1.0, 1.0);
            let mut strip = vec![0.0; DOTS * LANES];
            let mut seed = 1u32;
            let mut random = |limit: usize| {
                seed ^= seed << 13;
                seed ^= seed >> 17;
                seed ^= seed << 5;
                seed as usize % limit
            };
            for frame in 0..200 {
                let (left, across) = (random(DOTS), 1 + random(4));
                let level = [0.0, 0.5, 1.0][random(3)];
                for line in strip.as_chunks_mut::<DOTS>().0 {
                    line[left..(left + across).min(DOTS)].fill(level);
                }
                solver.trace(0, &strip, DOTS, false);
                let mut traced = std::mem::take(&mut solver.rows[0]);
                solver.products.iter_mut().for_each(|products| products.column = usize::MAX);
                for x in 0..DOTS * grain {
                    if frame % 3 == 0 && random(3) == 0 {
                        continue;
                    }
                    if !traced.ready[x] {
                        solver.fill_scores(&mut traced, x);
                    }
                    for (kind, class) in solver.basis.classes.iter().enumerate() {
                        let kept = traced.scores[x * solver.basis.classes.len() + kind];
                        let glyph = solver.best_glyph(&traced.columns, class, x) as usize;
                        let fresh = solver.score(&traced.columns, glyph, x) + solver.mark_cost;
                        let fresh =
                            if class.blank == Some(glyph as u16) { PER_MARK } else { fresh };
                        assert!(
                            (kept - fresh).abs() < 0.02,
                            "{grain} {frame} {x}: {kept} / {fresh}"
                        );
                    }
                }
                solver.rows[0] = traced;
            }
        }
    }
}
