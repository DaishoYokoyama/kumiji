use std::cell::Cell;
use std::ops::Range;

use crate::basis::{Basis, Class, DOWN, MEMBERS, RANK, TWIN, Twin, WEIGHT_ONE};
use crate::filter::larger;
use crate::number::{
    Column, Group, LANES, Number, Row, Sum, add_products, apart, blend, energy, highest,
    highest_between, real, round, shrink, transpose, whole,
};
use crate::{Placed, Sheet};

const PER_GLYPH: f32 = 1e-3;
/// Expected share of the picture's sum of squares that later characters can turn into score.
const GAIN: f32 = 0.8;
const MARGIN: f32 = 0.1;
/// With fewer groups of up to 8 glyphs of the same width than this, skipping positions lowers the
/// score a lot.
const FEWEST_GROUPS: usize = 16;
/// `tests/engine.rs` and `examples/optimality.rs` have the same value too.
const PER_MARK: f32 = 0.4;
/// Differences up to this count as unchanged: `UNMOVED` as a picture value, or `UNMOVED_SHARE` of
/// the largest picture value, whichever is smaller.
const UNMOVED: f32 = 0.05;
const UNMOVED_SHARE: f32 = 0.15;
/// Once every this many frames, even the smallest difference is picked up, so that ignored
/// differences do not linger.
const REFRESH: usize = 32;

pub struct Solver {
    basis: Basis,
    grain: usize,
    /// How far features are shifted right to fit in an `i16`.
    shift: u32,
    /// Index of the half-width space. Message boards strip leading and repeated half-width spaces,
    /// so it is handled separately.
    lone_space: Option<usize>,
    /// Index of each glyph among the members of all blocks. None for blanks.
    seats: Vec<Option<u32>>,
    rows: Vec<Traced>,
    /// The magnitude that an integer 1 in a column stands for.
    unit: f32,
    /// The smallest `unit` that keeps `starts` within 2^26. Added to a product, which is at most
    /// 2^27, that still fits in an `i32` when weighted by [`Self::shares`].
    finest: f32,
    /// The sums of squares of the glyphs, negative and in the unit of [`Products`].
    starts: Vec<Sums>,
    brightest: f32,
    frame: usize,
    paths: Paths,
    products: [Products; 2],
    /// For each advance width class, the advance width and the score on white.
    advances: Vec<usize>,
    blank_scores: Vec<f32>,
    mark_cost: f32,
    margin: f32,
}

/// Dynamic programming tables, all indexed by position from the left edge of the row.
#[derive(Default)]
struct Paths {
    /// Best scores when the preceding character is not a half-width space, and when it is.
    best: [Vec<f32>; 2],
    from: [Vec<Step>; 2],
    /// Score that the picture up to here should have yielded.
    cost: Vec<f32>,
    /// The best score minus `cost`.
    worth: Worth,
}

#[derive(Default)]
struct Worth {
    values: Vec<f32>,
    /// The highest value right of the last position asked for, and where it is.
    top: (f32, usize),
}

impl Worth {
    fn clear(&mut self, length: usize) {
        self.values.clear();
        self.values.resize(length, f32::NEG_INFINITY);
        self.top = (f32::NEG_INFINITY, 0);
    }

    fn raise(&mut self, at: usize, value: f32) {
        self.values[at] = larger(self.values[at], value);
        if value >= self.top.0 {
            self.top = (value, at);
        }
    }

    /// The highest value among the `count` positions right of `x`. No value lies further right.
    fn highest_after(&mut self, x: usize, count: usize) -> f32 {
        if self.top.1 <= x {
            self.top = (f32::NEG_INFINITY, x);
            for at in x + 1..=x + count {
                self.raise(at, self.values[at]);
            }
        }
        self.top.0
    }
}

/// The last character of the best-scoring sequence up to a position.
#[derive(Clone, Copy, Default)]
struct Step {
    /// A glyph index or an advance width class index. For a class, the best matching glyph is
    /// chosen later.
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
    /// Sum of squares of the picture left of each column.
    seen: Vec<f32>,
    /// Number of non-empty columns left of each column.
    filled: Vec<u32>,
    /// Number of columns, up to and including each column, that differ from the one before.
    turns: Vec<u32>,
    /// `[position * class count + class]`. Score of the best matching glyph in each class.
    scores: Vec<f32>,
    ready: Vec<bool>,
    /// Features of the picture from each column on, once computed.
    features: Vec<Cell<Option<[Number; RANK]>>>,
}

/// Scores of the glyphs of one [`Twin`], in units of [`Solver::score_unit`].
type Sums = [[Sum; LANES]; 2];

/// Scores of all glyphs placed at `x`, before the penalty for non-blank characters.
#[derive(Default)]
struct Products {
    x: usize,
    sums: Vec<Sums>,
}

impl Solver {
    pub fn new(sheet: &Sheet) -> Self {
        let find = |ch| sheet.glyphs().iter().position(|glyph| glyph.ch == ch);
        let lone_space = find('\u{3000}').and(find(' '));
        let basis = Basis::new(sheet, lone_space);
        let mut seats = vec![None; sheet.glyphs().len()];
        for (seat, &glyph) in basis.blocks.iter().flat_map(|block| &block.glyphs).enumerate() {
            seats[glyph as usize] = Some(seat as u32);
        }
        let advances = basis.classes.iter().map(|class| class.advance).collect();
        // The basis images are rounded, which can make them slightly longer.
        let longest = 1.01 * WEIGHT_ONE * (basis.reach() as f32).sqrt();
        let shift = (longest.log2().ceil() as u32).max(15);
        let groups = basis.classes.iter().map(|class| class.blocks.len().div_ceil(8 / MEMBERS));
        let margin = if groups.sum::<usize>() < FEWEST_GROUPS { f32::INFINITY } else { MARGIN };
        let mut solver = Self {
            basis,
            grain: sheet.grain(),
            shift,
            lone_space,
            seats,
            rows: Vec::new(),
            unit: 1.0,
            finest: 0.0,
            starts: Vec::new(),
            brightest: 0.0,
            frame: 0,
            paths: Paths::default(),
            products: Default::default(),
            advances,
            blank_scores: Vec::new(),
            mark_cost: PER_MARK,
            margin,
        };
        let energies = solver.basis.blocks.iter().flat_map(|block| block.energy);
        let heaviest = energies.fold(0.0, f32::max);
        solver.finest = heaviest / solver.score_unit() / (1 << 26) as f32;
        solver
    }

    pub fn basis(&self) -> &Basis {
        &self.basis
    }

    /// Starts converting one picture. `brightest` is the largest value the picture can take.
    pub fn begin(&mut self, rows: usize, brightest: f32, whitespace: f32) {
        self.frame = self.frame.wrapping_add(1);
        self.brightest = brightest;
        let mark_cost = PER_MARK * whitespace;
        let longest = brightest.max(1e-6) * (self.basis.dots as f32).sqrt();
        let unit = (longest / i16::MAX as f32).max(self.finest);
        if self.rows.len() != rows || (self.unit, self.mark_cost) != (unit, mark_cost) {
            self.rows.clear();
            self.rows.resize_with(rows, Traced::default);
            (self.unit, self.mark_cost) = (unit, mark_cost);
            self.blank_scores = (self.basis.classes.iter())
                .map(|class| if class.blank.is_some() { mark_cost } else { -class.lightest })
                .collect();
            let score_unit = self.score_unit();
            self.starts = (self.basis.blocks.chunks(TWIN))
                .map(|blocks| {
                    let mut start = Sums::default();
                    let energies = blocks.iter().flat_map(|block| block.energy);
                    for (start, energy) in start.as_flattened_mut().iter_mut().zip(energies) {
                        *start = -whole(energy / score_unit);
                    }
                    start
                })
                .collect();
        }
    }

    /// Stores `strip` as the picture of row `row`. Returns true if it has changed.
    ///
    /// If `settle` is true, slight differences are ignored.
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
            traced.features.clear();
            traced.features.resize(dots + 1, Cell::default());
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
                // Always pick up a column that went back to white. With even a slight remainder
                // left, the bonus would keep the character there.
                let cleared = !apart(new, &blank, 0.0) && apart(old, &blank, 0.0);
                if cleared || apart(new, old, limit) {
                    *old = *new;
                    changed = true;
                    let first = (x.saturating_sub(reach) * *grain).max(stale);
                    stale = (x + 1) * *grain;
                    traced.ready[first..stale].fill(false);
                    traced.features[first / *grain..=x].fill(Cell::default());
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

    /// Appends to `out` the characters that reproduce the stored row `row`.
    ///
    /// Placing the same character at the same position as in `previous` earns a `stability` bonus.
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
        self.products.iter_mut().for_each(|products| products.x = usize::MAX);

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
        worth.clear(width + 1 + widest);

        let mut previous = previous.iter().peekable();
        for x in 0..width {
            while previous.next_if(|placed| (placed.x as usize) < x).is_some() {}
            let [plain, after_space] = [best[0][x], best[1][x]];
            let (base, state) = if after_space > plain { (after_space, 1) } else { (plain, 0) };
            if base == f32::NEG_INFINITY {
                continue;
            }
            if worth.highest_after(x, widest) > base + margin - cost[x] {
                continue;
            }
            if let Some(space) = self.lone_space {
                let end = x + sheet.glyphs()[space].advance as usize;
                if end <= width && plain - PER_GLYPH > best[1][end] {
                    best[1][end] = plain - PER_GLYPH;
                    worth.raise(end, best[1][end] - cost[end]);
                    from[1][end] = Step::glyph(space, 0);
                }
            }

            if !traced.ready[x] {
                self.fill_scores(&mut traced, x);
            }
            if let Some(kept) = previous.next_if(|placed| placed.x as usize == x) {
                let glyph = kept.glyph as usize;
                let end = x + sheet.glyphs()[glyph].advance as usize;
                let space = (Some(glyph) == self.lone_space) as usize;
                let total =
                    if space == 1 { plain } else { base + self.kept_score(&traced, glyph, x) }
                        - PER_GLYPH
                        + stability;
                if total > best[space][end] {
                    best[space][end] = total;
                    worth.raise(end, total - cost[end]);
                    from[space][end] = Step::glyph(glyph, if space == 1 { 0 } else { state });
                }
            }

            let scores = &traced.scores[x * kinds..][..kinds];
            let base = base - mark_cost - PER_GLYPH;
            let (best, from, cost) = (&mut best[0][x..], &mut from[0][x..], &cost[x..]);
            for (kind, (&advance, score)) in self.advances.iter().zip(scores).enumerate() {
                let Some(best) = best.get_mut(advance) else { break };
                let total = base + score;
                if total > *best {
                    *best = total;
                    worth.raise(x + advance, total - cost[advance]);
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
                    let kind = step.which as usize;
                    let at = x - self.advances[kind];
                    self.best_glyph(&traced, kind, at, traced.scores[at * kinds + kind])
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
        let traced = Traced { columns, ..Traced::default() };
        let mut scored: Vec<(u32, f32)> = (sheet.glyphs().iter().enumerate())
            .filter(|&(glyph, _)| Some(glyph) != self.lone_space)
            .filter(|(_, shape)| x + shape.advance as usize <= width)
            .map(|(glyph, _)| (glyph as u32, self.score(&traced, glyph, x)))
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
        let kept = x * kinds..(x + 1) * kinds;
        if traced.filled[right] == traced.filled[left] {
            traced.scores[kept].copy_from_slice(&self.blank_scores);
            return;
        }
        let [near, next] = [x - within, x - within + self.grain];
        let between = within > 0 && self.products_at(near).is_some();
        self.multiply(traced, if between { next } else { x });
        let unit = self.score_unit();
        let classes = traced.scores[kept].iter_mut().zip(&self.basis.classes);
        if between {
            let shares = self.shares(x);
            let unit = unit / self.grain as f32;
            let [near, next] = [near, next].map(|x| self.products_at(x).unwrap_or_default());
            for (score, class) in classes {
                let [near, next] = [near, next].map(|products| &products[class.blocks.clone()]);
                *score = or_blank(class, real(highest_between(near, next, shares)) * unit);
            }
        } else {
            let products = self.products_at(x).unwrap_or_default();
            for (score, class) in classes {
                *score = or_blank(class, real(highest(&products[class.blocks.clone()])) * unit);
            }
        }
    }

    /// How much the columns left and right of position `x` count. The sum is [`Self::grain`].
    fn shares(&self, x: usize) -> [Sum; 2] {
        let within = x % self.grain;
        [self.grain - within, within].map(|share| share as Sum)
    }

    /// The score that 1 in the products stands for.
    fn score_unit(&self) -> f32 {
        let area = (self.grain * self.grain) as f32;
        2.0 * area * self.unit * (1 << self.shift) as f32 / WEIGHT_ONE / self.basis.scale
    }

    /// For each block, the scores at `x`, if they are among the last ones multiplied.
    fn products_at(&self, x: usize) -> Option<&[Group]> {
        let products = &self.products[x / self.grain % 2];
        (products.x == x)
            .then(|| products.sums.as_flattened().as_flattened().as_chunks::<MEMBERS>().0)
    }

    /// Prepares the products of all glyphs placed at `x`.
    fn multiply(&mut self, traced: &Traced, x: usize) {
        if self.products_at(x).is_some() {
            return;
        }
        let features = self.features_at(traced, x);
        let products = &mut self.products[x / self.grain % 2];
        products.x = x;
        products.sums.clear();
        let twins = self.basis.coefficients.iter().zip(&self.starts);
        let scores = twins.map(|(twin, start)| multiply_twin(twin, start, &features));
        products.sums.extend(scores);
    }

    fn features_from(&self, traced: &Traced, column: usize) -> [Number; RANK] {
        let compute = || self.basis.features(&traced.columns, column, self.shift);
        let Some(kept) = traced.features.get(column) else { return compute() };
        let features = kept.get().unwrap_or_else(compute);
        kept.set(Some(features));
        features
    }

    /// The features of the picture that a glyph placed at `x` is compared with.
    fn features_at(&self, traced: &Traced, x: usize) -> [Number; RANK] {
        let left = x / self.grain;
        let near = self.features_from(traced, left);
        if x.is_multiple_of(self.grain) {
            return near;
        }
        let far = self.features_from(traced, left + 1);
        blend(&near, &far, x % self.grain, self.grain)
    }

    fn twin_scores(&self, twin: usize, features: &[Number; RANK]) -> Sums {
        multiply_twin(&self.basis.coefficients[twin], &self.starts[twin], features)
    }

    /// Includes the penalty for non-blank characters.
    fn score(&self, traced: &Traced, glyph: usize, x: usize) -> f32 {
        let Some(seat) = self.seats[glyph] else { return 0.0 };
        let (twin, seat) = (seat as usize / (TWIN * MEMBERS), seat as usize % (TWIN * MEMBERS));
        let scores = self.twin_scores(twin, &self.features_at(traced, x));
        real(scores.as_flattened()[seat]) * self.score_unit() - self.mark_cost
    }

    /// Same as [`Self::score`], but in the row being solved, reads the products if they are there.
    fn kept_score(&self, traced: &Traced, glyph: usize, x: usize) -> f32 {
        let Some(seat) = self.seats[glyph] else { return 0.0 };
        let near = x - x % self.grain;
        let at = |x| Some(self.products_at(x)?.as_flattened()[seat as usize]);
        let between = || {
            let [left, right] = self.shares(x);
            Some(real(at(near)? * left + at(near + self.grain)? * right) / self.grain as f32)
        };
        match at(x).map(real).or_else(between) {
            Some(sum) => sum * self.score_unit() - self.mark_cost,
            None => self.score(traced, glyph, x),
        }
    }

    /// The glyph of class `kind` that scores `score` at `x`, or else the best one.
    fn best_glyph(&self, traced: &Traced, kind: usize, x: usize, score: f32) -> u16 {
        let class = &self.basis.classes[kind];
        if let Some(blank) = class.blank
            && score <= self.mark_cost
        {
            return blank;
        }
        let features = self.features_at(traced, x);
        let unit = self.score_unit();
        let mut found = (f32::NEG_INFINITY, 0);
        let Range { start, end } = class.blocks;
        for twin in start / TWIN..end.div_ceil(TWIN) {
            let scores = self.twin_scores(twin, &features);
            let blocks = (twin * TWIN..).zip(scores.as_flattened().as_chunks::<MEMBERS>().0);
            for (block, scores) in blocks.filter(|(block, _)| class.blocks.contains(block)) {
                for (sum, glyph) in scores.iter().zip(self.basis.blocks[block].glyphs) {
                    let value = real(*sum) * unit;
                    if value == score {
                        return glyph;
                    }
                    if value > found.0 {
                        found = (value, glyph);
                    }
                }
            }
        }
        found.1
    }
}

impl Basis {
    /// The maximum number of columns one glyph covers.
    fn reach(&self) -> usize {
        self.pictures[0].len() / (DOWN / 2)
    }

    /// [`LANES`] columns from `start` of a picture `width` wide. Outside the picture is 0.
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

    fn features(&self, columns: &[Column], column: usize, shift: u32) -> [Number; RANK] {
        let window = columns[column..].as_flattened();
        let mut features = [Number::default(); RANK];
        for (features, rows) in features.as_chunks_mut::<LANES>().0.iter_mut().zip(&self.pictures) {
            *features = multiply(rows, window).map(|sum| shrink(sum, shift));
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

fn multiply_twin(twin: &Twin, start: &Sums, features: &[Number; RANK]) -> Sums {
    let mut sums = *start;
    for (rows, pair) in twin.iter().zip(features.as_chunks::<2>().0) {
        for (sums, row) in sums.iter_mut().zip(rows) {
            add_products(sums, row, *pair);
        }
    }
    sums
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
                solver.products.iter_mut().for_each(|products| products.x = usize::MAX);
                for x in 0..DOTS * grain {
                    if frame % 3 == 0 && random(3) == 0 {
                        continue;
                    }
                    if !traced.ready[x] {
                        solver.fill_scores(&mut traced, x);
                    }
                    for (kind, class) in solver.basis.classes.iter().enumerate() {
                        let kept = traced.scores[x * solver.basis.classes.len() + kind];
                        let glyph = solver.best_glyph(&traced, kind, x, kept) as usize;
                        let stored = solver.kept_score(&traced, glyph, x);
                        let score = solver.score(&traced, glyph, x);
                        assert!((stored - score).abs() < 0.02, "{grain} {frame} {x} {glyph}");
                        for wanted in [kept, f32::INFINITY] {
                            let glyph = solver.best_glyph(&traced, kind, x, wanted);
                            let fresh = solver.score(&traced, glyph as usize, x) + PER_MARK;
                            let blank = class.blank.is_some();
                            let fresh = if blank { fresh.max(PER_MARK) } else { fresh };
                            assert!(
                                (kept - fresh).abs() < 0.02,
                                "{grain} {frame} {x}: {kept} / {fresh}"
                            );
                        }
                    }
                }
                solver.rows[0] = traced;
            }
        }
    }
}
