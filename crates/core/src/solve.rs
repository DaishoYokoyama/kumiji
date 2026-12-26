use crate::basis::{Basis, Block, Class, DOWN, Guide, RANK, WEIGHT_ONE};
use crate::filter::larger;
use crate::number::{LANES, Number, Row, Sum, add_products, place, shrink};
use crate::{Placed, Sheet};

/// 組の中のいちばん合う文字が、組の平均より絵に近づく見込み。ばらつきに対する割合。
const SPREAD: f32 = 0.35;
const PER_GLYPH: f32 = 1e-3;
/// 絵の二乗和のうち、これから先の文字で点数に変えられる割合の見込み。
const GAIN: f32 = 0.8;
const MARGIN: f32 = 0.3;
/// これより文字の組が少ないと、位置を飛ばしたときに点数が大きく下がる。
const FEWEST_BLOCKS: usize = 16;
/// `tests/engine.rs` と `examples/optimality.rs` にも同じ値がある。
const PER_MARK: f32 = 0.4;

pub struct Solver {
    basis: Basis,
    /// 半角スペースの番号。掲示板は行頭と連続の半角スペースを消すので、別に扱う。
    lone_space: Option<usize>,
    columns: Vec<[f32; DOWN]>,
    /// `x` と `x + 2` の列を組にしたもの。
    joined: Vec<Row>,
    /// `joined` の整数の1が表す大きさ。
    unit: f32,
    filled: Vec<u32>,
    /// その列より左の、絵の二乗和。
    seen: Vec<f32>,
    /// 位置ごとの最良の点数。直前が半角スペースかどうかで2通り。
    best: Vec<[f32; 2]>,
    from: Vec<[(u16, u8); 2]>,
    /// [`Block`] ごとの、いちばん合う文字の点数の見込み。
    hopes: Vec<[f32; LANES]>,
    mark_cost: f32,
    margin: f32,
}

impl Solver {
    pub fn new(sheet: &Sheet) -> Self {
        let find = |ch| sheet.glyphs().iter().position(|glyph| glyph.ch == ch);
        let lone_space = find('\u{3000}').and(find(' '));
        let basis = Basis::new(sheet, lone_space);
        let margin = if basis.blocks.len() < FEWEST_BLOCKS { f32::INFINITY } else { MARGIN };
        Self {
            basis,
            lone_space,
            columns: Vec::new(),
            joined: Vec::new(),
            unit: 0.0,
            filled: Vec::new(),
            seen: Vec::new(),
            best: Vec::new(),
            from: Vec::new(),
            hopes: Vec::new(),
            mark_cost: PER_MARK,
            margin,
        }
    }

    pub fn set_whitespace(&mut self, whitespace: f32) {
        self.mark_cost = PER_MARK * whitespace;
    }

    pub fn basis(&self) -> &Basis {
        &self.basis
    }

    /// `strip` を写す文字の並びを `out` の末尾に足す。
    ///
    /// `previous` と同じ位置に同じ文字を置くと `stability` だけ加点する。
    pub fn solve_row(
        &mut self,
        sheet: &Sheet,
        strip: &[f32],
        width: usize,
        previous: &[Placed],
        stability: f32,
        out: &mut Vec<Placed>,
    ) {
        self.project_columns(strip, width);
        let (mark_cost, margin) = (self.mark_cost, self.margin);
        let Self { basis, lone_space, joined, unit, filled, seen, best, from, hopes, .. } = self;
        let widest = basis.classes.last().map_or(0, |class| class.advance);
        let reach = basis.horizontal.len() * 4;

        best.clear();
        best.resize(width + 1, [f32::NEG_INFINITY; 2]);
        from.clear();
        from.resize(width + 1, [(0, 0); 2]);
        let start = lone_space.is_some() as usize;
        best[0][start] = 0.0;

        let mut previous = previous.iter().peekable();
        for x in 0..width {
            while previous.next_if(|placed| (placed.x as usize) < x).is_some() {}
            let [plain, after_space] = best[x];
            let (base, state) = if after_space > plain { (after_space, 1) } else { (plain, 0) };
            if base == f32::NEG_INFINITY {
                continue;
            }
            let reached = base + margin - GAIN * seen[x];
            let mut ahead = best[x + 1..].iter().zip(&seen[x + 1..]).take(widest);
            if ahead.any(|(best, seen)| larger(best[0], best[1]) - GAIN * seen > reached) {
                continue;
            }
            if let Some(space) = *lone_space {
                let end = x + sheet.glyphs()[space].advance as usize;
                if end <= width && plain - PER_GLYPH > best[end][1] {
                    best[end][1] = plain - PER_GLYPH;
                    from[end][1] = (space as u16, 0);
                }
            }

            let blank = filled[(x + reach).min(width)] == filled[x];
            let sketch = if blank { Sketch::BLANK } else { basis.sketch(&joined[x..], *unit) };
            if !blank {
                basis.guess(&sketch, mark_cost, hopes);
            }

            if let Some(kept) = previous.next_if(|placed| placed.x as usize == x) {
                let glyph = kept.glyph as usize;
                let end = x + sheet.glyphs()[glyph].advance as usize;
                if Some(glyph) == *lone_space {
                    if plain - PER_GLYPH + stability > best[end][1] {
                        best[end][1] = plain - PER_GLYPH + stability;
                        from[end][1] = (glyph as u16, 0);
                    }
                } else {
                    let total =
                        base + basis.score(glyph, &sketch, mark_cost) - PER_GLYPH + stability;
                    if total > best[end][0] {
                        best[end][0] = total;
                        from[end][0] = (glyph as u16, state);
                    }
                }
            }

            for class in &basis.classes {
                let end = x + class.advance;
                if end > width {
                    break;
                }
                let floor = best[end][0] - base + PER_GLYPH;
                let found = if blank {
                    class.lightest(mark_cost).filter(|(score, _)| *score > floor)
                } else {
                    basis.best_glyph(class, &sketch, hopes, mark_cost, floor)
                };
                if let Some((score, glyph)) = found {
                    best[end][0] = base + score - PER_GLYPH;
                    from[end][0] = (glyph, state);
                }
            }
        }

        let (mut x, mut state, mut top) = (0, start, 0.0);
        for (end, totals) in best.iter().enumerate() {
            for (end_state, &total) in totals.iter().enumerate() {
                if total > top {
                    (x, state, top) = (end, end_state, total);
                }
            }
        }
        let first = out.len();
        while x > 0 {
            let (glyph, before) = from[x][state];
            x -= sheet.glyphs()[glyph as usize].advance as usize;
            state = before as usize;
            out.push(Placed { glyph: glyph as u32, x: x as u32 });
        }
        out[first..].reverse();
    }

    pub fn candidates(
        &mut self,
        sheet: &Sheet,
        strip: &[f32],
        width: usize,
        x: usize,
        count: usize,
    ) -> Vec<(u32, f32)> {
        self.project_columns(strip, width);
        let sketch = self.basis.sketch(&self.joined[x..], self.unit);
        let mut scored: Vec<(u32, f32)> = (sheet.glyphs().iter().enumerate())
            .filter(|&(glyph, _)| Some(glyph) != self.lone_space)
            .filter(|(_, shape)| x + shape.advance as usize <= width)
            .map(|(glyph, _)| (glyph as u32, self.basis.score(glyph, &sketch, self.mark_cost)))
            .collect();
        scored.sort_by(|a, b| b.1.total_cmp(&a.1));
        scored.truncate(count);
        scored
    }

    /// 縦方向をまとめ、隣り合う2列の和にする。`filled` には、そこまでの空でない列の数を入れる。
    fn project_columns(&mut self, strip: &[f32], width: usize) {
        self.columns.clear();
        self.columns.resize(width, [0.0; DOWN]);
        const GROUP: usize = 4;
        for (group, columns) in self.columns.chunks_mut(GROUP).enumerate() {
            let mut sums = [[0.0; DOWN]; GROUP];
            for (line, weights) in strip.chunks_exact(width).zip(&self.basis.vertical) {
                for (sum, &value) in sums.iter_mut().zip(&line[group * GROUP..]) {
                    for (sum, weight) in sum.iter_mut().zip(weights) {
                        *sum += value * weight;
                    }
                }
            }
            columns.copy_from_slice(&sums[..columns.len()]);
        }
        self.filled.clear();
        self.filled.push(0);
        let mut count = 0;
        let mut largest = [1e-6; DOWN];
        self.seen.clear();
        self.seen.push(0.0);
        let mut seen = 0.0;
        for x in 0..width {
            seen += self.columns[x].iter().map(|value| value * value).sum::<f32>();
            self.seen.push(seen);
            count += self.columns[x].iter().any(|&value| value != 0.0) as u32;
            self.filled.push(count);
            let next = self.columns.get(x + 1).copied().unwrap_or_default();
            for ((value, next), most) in self.columns[x].iter_mut().zip(next).zip(&mut largest) {
                *value += next;
                *most = larger(*most, value.abs());
            }
        }

        self.unit = largest.into_iter().fold(0.0, larger) / i16::MAX as f32;
        let scale = 1.0 / self.unit;
        self.joined.clear();
        self.joined.resize(width + self.basis.horizontal.len() * 4, Row::default());
        for (x, column) in self.columns.iter().enumerate() {
            for (axis, value) in column.iter().enumerate() {
                let value = (value * scale) as i32 as Number;
                self.joined[x][place(axis, 0)] = value;
                if x >= 2 {
                    self.joined[x - 2][place(axis, 1)] = value;
                }
            }
        }
    }
}

impl Class {
    fn lightest(&self, mark_cost: f32) -> Option<(f32, u16)> {
        let mark = || self.lightest.map(|(glyph, energy)| (-energy - mark_cost, glyph));
        self.blank.map(|glyph| (0.0, glyph)).or_else(mark)
    }
}

impl Basis {
    /// `joined` は、いちばん左の列から始める。
    #[allow(clippy::unnecessary_cast, reason = "Number はwasmでは整数")]
    fn sketch(&self, joined: &[Row], unit: f32) -> Sketch {
        // 送り幅が Sheet::MAX_SIDE 以下なら、和がi16に収まる。
        const SHIFT: u32 = 15;
        let mut features = [Number::default(); RANK];
        for (axis, line) in features.as_chunks_mut::<DOWN>().0.iter_mut().enumerate() {
            let mut sums = [Sum::default(); DOWN];
            for (columns, weights) in joined.iter().step_by(4).zip(&self.horizontal) {
                add_products(&mut sums, columns, weights[axis]);
            }
            *line = sums.map(|sum| shrink(sum, SHIFT));
        }
        let one = unit * (1 << SHIFT) as f32 / WEIGHT_ONE;
        let mut squares = [0.0; DOWN];
        for line in features.as_chunks::<DOWN>().0 {
            for (sum, &value) in squares.iter_mut().zip(line) {
                *sum += value as f32 * value as f32;
            }
        }
        Sketch {
            features,
            unit: 2.0 * one / self.scale,
            energy: squares.iter().sum::<f32>() * one * one / 2.0,
        }
    }

    fn guess(&self, sketch: &Sketch, mark_cost: f32, hopes: &mut Vec<[f32; LANES]>) {
        hopes.clear();
        hopes.extend(self.guides.iter().map(|guide| guide.hopes(sketch, mark_cost)));
    }

    fn score(&self, glyph: usize, sketch: &Sketch, mark_cost: f32) -> f32 {
        self.blocks
            .iter()
            .find_map(|block| {
                let lane = block.glyphs.iter().position(|&other| other as usize == glyph)?;
                Some(block.scores(sketch, mark_cost)[lane])
            })
            .unwrap_or(0.0)
    }

    fn best_glyph(
        &self,
        class: &Class,
        sketch: &Sketch,
        hopes: &[[f32; LANES]],
        mark_cost: f32,
        floor: f32,
    ) -> Option<(f32, u16)> {
        let mut found = (floor, u16::MAX);
        if let Some(glyph) = class.blank.filter(|_| floor < 0.0) {
            found = (0.0, glyph);
        }
        let blocks = &self.blocks[class.blocks.clone()];
        let hopes = &hopes.as_flattened()[class.blocks.clone()];
        let mut first = 0;
        for (block, hope) in hopes.iter().enumerate() {
            if *hope > hopes[first] {
                first = block;
            }
        }
        if hopes.get(first).is_some_and(|hope| *hope > found.0) {
            blocks[first].improve(sketch, mark_cost, &mut found);
            for (block, (members, hope)) in blocks.iter().zip(hopes).enumerate() {
                if *hope > found.0 && block != first {
                    members.improve(sketch, mark_cost, &mut found);
                }
            }
        }
        (found.0 > floor).then_some(found)
    }
}

/// ある位置から先の絵を基底に分解したもの。点数の式に合わせて、2倍してある。
struct Sketch {
    features: [Number; RANK],
    /// `features` と文字の係数の内積の1が表す点数。
    unit: f32,
    /// 基底で表せる分の、絵の二乗和。
    energy: f32,
}

impl Sketch {
    const BLANK: Self = Self { features: [0 as Number; RANK], unit: 0.0, energy: 0.0 };
}

#[allow(clippy::unnecessary_cast, reason = "Sum はwasmでは整数")]
fn products(rows: &[Row], sketch: &Sketch) -> [f32; LANES] {
    let mut sums = [Sum::default(); LANES];
    for (row, pair) in rows.iter().zip(sketch.features.as_chunks::<2>().0) {
        add_products(&mut sums, row, *pair);
    }
    sums.map(|sum| sum as f32 * sketch.unit)
}

impl Block {
    fn scores(&self, sketch: &Sketch, mark_cost: f32) -> [f32; LANES] {
        let mut scores = products(&self.coefficients, sketch);
        for (score, energy) in scores.iter_mut().zip(&self.energy) {
            *score -= energy + mark_cost;
        }
        scores
    }

    fn improve(&self, sketch: &Sketch, mark_cost: f32, found: &mut (f32, u16)) {
        let scores = self.scores(sketch, mark_cost);
        let better = scores.map(|score| score > found.0);
        if better.into_iter().fold(false, |any, better| any | better) {
            for (score, glyph) in scores.into_iter().zip(self.glyphs) {
                if score > found.0 {
                    *found = (score, glyph);
                }
            }
        }
    }
}

impl Guide {
    fn hopes(&self, sketch: &Sketch, mark_cost: f32) -> [f32; LANES] {
        let mut hopes = products(&self.coefficients, sketch);
        for lane in 0..LANES {
            let score = hopes[lane] - self.energy[lane];
            let distance = larger(sketch.energy - score, 0.0).sqrt();
            let nearer = SPREAD * self.radius[lane];
            hopes[lane] =
                score + nearer * (2.0 * distance - nearer) - self.unseen[lane] - mark_cost;
        }
        hopes
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Glyph;
    use crate::filter::{blur, gaussian};
    use crate::target::MATCH_SIGMA;

    struct Random(u32);

    impl Random {
        fn below(&mut self, limit: u32) -> u32 {
            self.0 ^= self.0 << 13;
            self.0 ^= self.0 >> 17;
            self.0 ^= self.0 << 5;
            self.0 % limit
        }

        fn unit(&mut self) -> f32 {
            self.below(1000) as f32 / 1000.0
        }
    }

    const HEIGHT: usize = 8;

    /// 1つの送り幅に、`LANES` より多くの文字が入る。
    fn sheet(random: &mut Random) -> Sheet {
        let blanks = [Glyph { ch: ' ', advance: 3 }, Glyph { ch: '\u{3000}', advance: 8 }];
        let marks = (0..40).map(|i| Glyph {
            ch: char::from_u32('A' as u32 + i).unwrap(),
            advance: [4, 5, 8, 8, 8][random.below(5) as usize],
        });
        let glyphs: Vec<Glyph> = blanks.into_iter().chain(marks).collect();
        let mut coverage = Vec::new();
        for glyph in &glyphs {
            let advance = glyph.advance as usize;
            let [left, right] = [0; 2].map(|_| random.below(advance as u32) as usize);
            let [top, bottom] = [0; 2].map(|_| random.below(HEIGHT as u32) as usize);
            coverage.extend((0..advance * HEIGHT).map(|i| {
                let across = (left.min(right)..=left.max(right)).contains(&(i % advance));
                let down = (top.min(bottom)..=top.max(bottom)).contains(&(i / advance));
                if !glyph.ch.is_whitespace() && across && down { 255 } else { 0 }
            }));
        }
        Sheet::new(HEIGHT, glyphs, &coverage).unwrap()
    }

    fn stamp_glyphs(sheet: &Sheet, strip: &mut Vec<f32>, width: usize, random: &mut Random) {
        strip.fill(0.0);
        let mut x = 0;
        loop {
            let glyph = random.below(sheet.glyphs().len() as u32) as usize;
            let advance = sheet.glyphs()[glyph].advance as usize;
            if x + advance > width {
                break;
            }
            let strength = 0.5 + random.unit();
            for (i, &value) in sheet.coverage(glyph).iter().enumerate() {
                strip[i / advance * width + x + i % advance] = value as f32 / 255.0 * strength;
            }
            x += advance + random.below(3) as usize;
        }
        blur(&strip.clone(), width, &gaussian(MATCH_SIGMA), false, strip);
    }

    fn highest(
        solver: &mut Solver,
        sheet: &Sheet,
        strip: &[f32],
        width: usize,
        kept: &[Placed],
        stability: f32,
    ) -> f32 {
        solver.project_columns(strip, width);
        let mut best = vec![[f32::NEG_INFINITY; 2]; width + 1];
        best[0][1] = 0.0;
        for x in 0..width {
            let sketch = solver.basis.sketch(&solver.joined[x..], solver.unit);
            for (glyph, advance) in sheet.glyphs().iter().map(|g| g.advance as usize).enumerate() {
                if x + advance > width {
                    continue;
                }
                let space = Some(glyph) == solver.lone_space;
                let base = if space { best[x][0] } else { best[x][0].max(best[x][1]) };
                let score =
                    if space { 0.0 } else { solver.basis.score(glyph, &sketch, solver.mark_cost) };
                let again = kept.contains(&Placed { glyph: glyph as u32, x: x as u32 });
                let total = base + score - PER_GLYPH + if again { stability } else { 0.0 };
                let slot = &mut best[x + advance][space as usize];
                *slot = slot.max(total);
            }
        }
        best.iter().flatten().copied().fold(0.0, f32::max)
    }

    fn reached(
        solver: &mut Solver,
        strip: &[f32],
        width: usize,
        row: &[Placed],
        kept: &[Placed],
        stability: f32,
    ) -> f32 {
        solver.project_columns(strip, width);
        row.iter()
            .map(|placed| {
                let sketch = solver.basis.sketch(&solver.joined[placed.x as usize..], solver.unit);
                let glyph = placed.glyph as usize;
                let space = Some(glyph) == solver.lone_space;
                let score =
                    if space { 0.0 } else { solver.basis.score(glyph, &sketch, solver.mark_cost) };
                score - PER_GLYPH + if kept.contains(placed) { stability } else { 0.0 }
            })
            .sum()
    }

    #[test]
    fn scores_match_the_plain_sum() {
        let mut random = Random(3);
        let sheet = sheet(&mut random);
        let mut solver = Solver::new(&sheet);
        let width = 16;
        let strip: Vec<f32> = (0..width / 2 * HEIGHT).flat_map(|_| [random.unit(); 2]).collect();
        solver.project_columns(&strip, width);
        for x in [0, 2, 6] {
            let sketch = solver.basis.sketch(&solver.joined[x..], solver.unit);
            for (glyph, shape) in sheet.glyphs().iter().enumerate() {
                let advance = shape.advance as usize;
                let coverage: Vec<f32> =
                    sheet.coverage(glyph).iter().map(|&value| value as f32 / 255.0).collect();
                let mut blurred = Vec::new();
                blur(&coverage, advance, &gaussian(MATCH_SIGMA), false, &mut blurred);
                let plain: f32 = (blurred.iter().enumerate())
                    .map(|(i, ink)| {
                        ink * (2.0 * strip[i / advance * width + x + i % advance] - ink)
                    })
                    .sum();
                let plain =
                    if blurred.iter().any(|&ink| ink > 0.0) { plain - PER_MARK } else { 0.0 };
                let score = solver.basis.score(glyph, &sketch, PER_MARK);
                assert!((score - plain).abs() < 0.03, "{score} / {plain}");
            }
        }
    }

    /// 総当たりの最高点に対する、エンジンの並びの点数の割合。
    fn share_of_highest(margin: f32) -> f32 {
        let mut random = Random(1);
        let (mut all, mut kept) = (0.0, 0.0);
        for _ in 0..40 {
            let sheet = sheet(&mut random);
            let mut solver = Solver::new(&sheet);
            solver.margin = margin;
            let mut previous = Vec::new();
            for _ in 0..12 {
                let width = 1 + random.below(120) as usize;
                let (ink, sparse) = (random.unit() * 0.9, random.below(10));
                let mut strip: Vec<f32> = (0..width * HEIGHT)
                    .map(|_| if random.below(10) < sparse { 0.0 } else { random.unit() * ink })
                    .collect();
                if random.below(2) == 0 {
                    stamp_glyphs(&sheet, &mut strip, width, &mut random);
                }
                let blank = random.below(width as u32 + 1) as usize;
                for line in strip.chunks_exact_mut(width) {
                    line[blank..(blank + 25).min(width)].fill(0.0);
                }
                previous.retain(|p: &Placed| {
                    (p.x + sheet.glyphs()[p.glyph as usize].advance as u32) as usize <= width
                });
                let stability = random.below(3) as f32 * 0.5;
                solver.set_whitespace(random.below(4) as f32);
                let mut row = Vec::new();
                solver.solve_row(&sheet, &strip, width, &previous, stability, &mut row);
                let highest = highest(&mut solver, &sheet, &strip, width, &previous, stability);
                let reached = reached(&mut solver, &strip, width, &row, &previous, stability);
                assert!(reached < highest + 2e-3, "{reached} / {highest}");
                (all, kept) = (all + highest, kept + reached);
                previous = row;
            }
        }
        kept / all
    }

    #[test]
    fn skipping_glyphs_hardly_loses_points() {
        let share = share_of_highest(f32::INFINITY);
        assert!(share > 0.995, "{share}");
    }

    #[test]
    fn skipping_positions_loses_few_points() {
        let share = share_of_highest(MARGIN);
        assert!(share > 0.97, "{share}");
    }
}
