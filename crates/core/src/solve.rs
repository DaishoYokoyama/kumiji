use crate::basis::{Basis, Block, LANES, RANK, STEP, STEPS, VERTICAL_RANK, rest_lengths};
use crate::{Placed, Sheet};

const PER_GLYPH: f32 = 1e-3;
/// `tests/engine.rs` と `examples/optimality.rs` にも同じ値がある。
const PER_MARK: f32 = 0.4;

pub struct Solver {
    basis: Basis,
    /// 半角スペースの番号。掲示板は行頭と連続の半角スペースを消すので、別に扱う。
    lone_space: Option<usize>,
    columns: Vec<[f32; VERTICAL_RANK]>,
    filled: Vec<u32>,
    /// 位置ごとの最良の点数。直前が半角スペースかどうかで2通り。
    best: Vec<[f32; 2]>,
    from: Vec<[(u16, u8); 2]>,
    mark_cost: f32,
}

impl Solver {
    pub fn new(sheet: &Sheet) -> Self {
        let find = |ch| sheet.glyphs().iter().position(|glyph| glyph.ch == ch);
        let lone_space = find('\u{3000}').and(find(' '));
        Self {
            basis: Basis::new(sheet, lone_space),
            lone_space,
            columns: Vec::new(),
            filled: Vec::new(),
            best: Vec::new(),
            from: Vec::new(),
            mark_cost: PER_MARK,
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
        let mark_cost = self.mark_cost;
        let Self { basis, lone_space, columns, filled, best, from, .. } = self;
        let reach = basis.horizontal.len() / VERTICAL_RANK * 2;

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
            if let Some(space) = *lone_space {
                let end = x + sheet.glyphs()[space].advance as usize;
                if end <= width && plain - PER_GLYPH > best[end][1] {
                    best[end][1] = plain - PER_GLYPH;
                    from[end][1] = (space as u16, 0);
                }
            }

            let blank = filled[(x + reach).min(width)] == filled[x];
            let sketch =
                if blank { Sketch::BLANK } else { Sketch::new(basis.features(&columns[x..])) };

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
                let blocks = &basis.blocks[class.blocks.clone()];
                let found = if blank {
                    let lightest = -blocks[0].costs(mark_cost)[0];
                    (lightest > floor).then_some((lightest, blocks[0].glyphs[0]))
                } else {
                    best_glyph(blocks, &sketch, mark_cost, floor)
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
        let sketch = Sketch::new(self.basis.features(&self.columns[x..]));
        let mut scored: Vec<(u32, f32)> = (self.basis.blocks.iter())
            .filter_map(|block| {
                Some((block, block.scores(&sketch, self.mark_cost, f32::NEG_INFINITY)?))
            })
            .flat_map(|(block, scores)| block.glyphs.into_iter().zip(scores))
            .filter(|(_, score)| score.is_finite())
            .filter(|&(glyph, _)| x + sheet.glyphs()[glyph as usize].advance as usize <= width)
            .map(|(glyph, score)| (glyph as u32, score))
            .collect();
        scored.sort_by(|a, b| b.1.total_cmp(&a.1));
        scored.truncate(count);
        scored
    }

    /// 縦方向をまとめ、隣り合う2列の和にする。`filled` には、そこまでの空でない列の数を入れる。
    fn project_columns(&mut self, strip: &[f32], width: usize) {
        let reach = self.basis.horizontal.len() / VERTICAL_RANK * 2;
        self.columns.clear();
        self.columns.resize(width + reach, [0.0; VERTICAL_RANK]);
        const GROUP: usize = 4;
        for (group, columns) in self.columns[..width].chunks_mut(GROUP).enumerate() {
            let mut sums = [[0.0; VERTICAL_RANK]; GROUP];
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
        for x in 0..width {
            count += self.columns[x].iter().any(|&value| value != 0.0) as u32;
            self.filled.push(count);
            let next = self.columns[x + 1];
            self.columns[x].iter_mut().zip(next).for_each(|(value, next)| *value += next);
        }
    }
}

impl Basis {
    fn features(&self, columns: &[[f32; VERTICAL_RANK]]) -> [f32; RANK] {
        let mut features = [0.0; RANK];
        for (column, weights) in
            columns.iter().step_by(2).zip(self.horizontal.as_chunks::<VERTICAL_RANK>().0)
        {
            if column.iter().fold(true, |blank, &value| blank & (value == 0.0)) {
                continue;
            }
            for (&value, weights) in column.iter().zip(weights) {
                for (feature, weight) in features.iter_mut().zip(weights) {
                    *feature += value * weight;
                }
            }
        }
        features
    }

    fn score(&self, glyph: usize, sketch: &Sketch, mark_cost: f32) -> f32 {
        self.blocks
            .iter()
            .find_map(|block| {
                let lane = (0..LANES).find(|&lane| {
                    block.glyphs[lane] as usize == glyph && block.energy[lane].is_finite()
                })?;
                block.scores(sketch, mark_cost, f32::NEG_INFINITY).map(|scores| scores[lane])
            })
            .unwrap_or(f32::NEG_INFINITY)
    }
}

/// ある位置から先の絵を基底に分解したもの。点数の式に合わせて、どれも2倍してある。
struct Sketch {
    doubled: [f32; RANK],
    /// `[i]` は、`i * STEP` 番目から後ろの成分の大きさ。
    rest: [f32; STEPS + 1],
}

impl Sketch {
    const BLANK: Self = Self { doubled: [0.0; RANK], rest: [0.0; STEPS + 1] };

    fn new(features: [f32; RANK]) -> Self {
        let doubled = features.map(|feature| 2.0 * feature);
        Self { doubled, rest: rest_lengths(&doubled) }
    }
}

impl Block {
    fn costs(&self, mark_cost: f32) -> [f32; LANES] {
        std::array::from_fn(|lane| self.energy[lane] + self.marks[lane] * mark_cost)
    }

    /// 組の全文字の点数。どれも `floor` を超えられないと途中で分かれば None。
    fn scores(&self, sketch: &Sketch, mark_cost: f32, floor: f32) -> Option<[f32; LANES]> {
        let mut scores = self.costs(mark_cost).map(|cost| -cost);
        let steps = self
            .coefficients
            .as_chunks::<STEP>()
            .0
            .iter()
            .zip(sketch.doubled.as_chunks::<STEP>().0);
        for ((rows, features), (lengths, rest)) in
            steps.zip(self.rest.iter().zip(&sketch.rest[1..]))
        {
            for (row, feature) in rows.iter().zip(features) {
                for lane in 0..LANES {
                    scores[lane] += row[lane] * feature;
                }
            }
            let hopeful = (0..LANES)
                .fold(false, |any, lane| any | (scores[lane] + lengths[lane] * rest > floor));
            if !hopeful {
                return None;
            }
        }
        Some(scores)
    }

    /// この組の点数の上限。重なりは、絵と文字の大きさの積を超えない。
    fn limit(&self, size: f32, mark_cost: f32) -> f32 {
        let size = size * 0.5;
        let nearest = size.clamp(self.smallest, self.largest);
        (2.0 * size - nearest) * nearest - if self.smallest > 0.0 { mark_cost } else { 0.0 }
    }
}

/// `blocks` は形の大きさの順に並んでいること。上限が届かなくなった組で打ち切る。
fn best_glyph(
    blocks: &[Block],
    sketch: &Sketch,
    mark_cost: f32,
    mut floor: f32,
) -> Option<(f32, u16)> {
    let mut found = None;
    // 文字の側は2列の平均なので、大きさは元の形の √½ 倍を超えない。
    let size = sketch.rest[0] * std::f32::consts::FRAC_1_SQRT_2;
    let middle = blocks.partition_point(|block| block.largest * 2.0 < size);
    let mut visit = |block: &Block| {
        if block.limit(size, mark_cost) <= floor {
            return false;
        }
        let Some(scores) = block.scores(sketch, mark_cost, floor) else {
            return true;
        };
        for (score, &glyph) in scores.into_iter().zip(&block.glyphs) {
            if score > floor {
                floor = score;
                found = Some((score, glyph));
            }
        }
        true
    };
    for block in &blocks[middle..] {
        if !visit(block) {
            break;
        }
    }
    // 空白を含む組だけは減点がないので、途中の組が届かなくても最後まで見る。
    for block in blocks[..middle].iter().rev() {
        visit(block);
    }
    found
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

    /// 文字そのものを絵にする。点数が上限に近くなり、上限の見積もりの誤りが表に出る。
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
            let sketch = Sketch::new(solver.basis.features(&solver.columns[x..]));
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
                let sketch =
                    Sketch::new(solver.basis.features(&solver.columns[placed.x as usize..]));
                let glyph = placed.glyph as usize;
                let space = Some(glyph) == solver.lone_space;
                let score =
                    if space { 0.0 } else { solver.basis.score(glyph, &sketch, solver.mark_cost) };
                score - PER_GLYPH + if kept.contains(placed) { stability } else { 0.0 }
            })
            .sum()
    }

    #[test]
    fn skipping_glyphs_never_loses_the_best_row() {
        let mut random = Random(1);
        for _ in 0..40 {
            let sheet = sheet(&mut random);
            let mut solver = Solver::new(&sheet);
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
                assert!((highest - reached).abs() < 2e-3, "{reached} / {highest}");
                previous = row;
            }
        }
    }
}
