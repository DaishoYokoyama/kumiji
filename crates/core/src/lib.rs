//! 画素を受け取り、文字の並びを返すアスキーアートの変換エンジン。
//!
//! 幅の違う文字を1行ぶん並べる組み合わせのうち、元の絵にいちばん近いものを動的計画法で選ぶ。
//! 画面やブラウザ、フォントの読み込みには依存しない。

#![forbid(unsafe_code)]

mod basis;
mod filter;
mod lines;
mod number;
mod ramp;
mod sheet;
mod solve;
mod target;

pub use sheet::{Glyph, Sheet, SheetError};

use solve::Solver;

/// 絵のどこを文字で写すか。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Style {
    /// 輪郭を取り出し、線の形に合う文字を選ぶ。
    Line,
    /// 濃淡をそのまま写す。文字の形も使う。
    Tone,
    /// 全角のマスごとに、平均の濃さだけで選ぶ。ほかの2つと比べるための単純な方式。
    Ramp,
}

/// 変換の設定。範囲の外の値は、範囲の端の値として扱う。
#[derive(Clone, Copy, Debug)]
pub struct Options {
    pub style: Style,
    /// 線の拾いやすさ。0で強い輪郭だけ、1で細かい模様まで拾う。
    pub detail: f32,
    /// 短い線の落としやすさ。混み合う場所ほど落ちやすい。0で落とさず、1が標準。
    pub prune: f32,
    /// [`Style::Tone`] で、濃淡に重ねる線の濃さ。0で重ねず、1が標準。
    pub outline: f32,
    /// 絵の明るさ。-1から1で、0が標準。[`Style::Line`] には効かない。
    pub brightness: f32,
    /// 明暗の差の倍率。0以上で、1が標準。[`Style::Line`] には効かない。
    pub contrast: f32,
    /// 写す絵の濃さの倍率。大きいほど画数の多い文字を選ぶ。0以上で、1が標準。
    pub ink: f32,
    /// 余白の残しやすさ。0で薄いところにも文字を置き、1が標準。[`Style::Ramp`] には効かない。
    pub whitespace: f32,
    /// 前のフレームと同じ文字を同じ位置に置くことへの加点。0なら毎回独立に選ぶ。
    pub stability: f32,
    /// 暗い背景に明るい文字で表示するとき true。
    pub invert: bool,
}

impl Options {
    fn in_range(self) -> Self {
        Self {
            detail: self.detail.clamp(0.0, 1.0),
            prune: self.prune.max(0.0),
            outline: self.outline.max(0.0),
            brightness: self.brightness.clamp(-1.0, 1.0),
            contrast: self.contrast.max(0.0),
            ink: self.ink.max(0.0),
            whitespace: self.whitespace.max(0.0),
            ..self
        }
    }
}

impl Default for Options {
    fn default() -> Self {
        Self {
            style: Style::Line,
            detail: 0.5,
            prune: 1.0,
            outline: 1.0,
            brightness: 0.0,
            contrast: 1.0,
            ink: 1.0,
            whitespace: 1.0,
            stability: 0.0,
            invert: false,
        }
    }
}

/// 置いた文字。`x` は行の左端からのピクセル位置。
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Placed {
    /// [`Sheet::glyphs`] での番号。
    pub glyph: u32,
    pub x: u32,
}

/// 変換の結果。行の高さは [`Sheet::height`] と同じ。
#[derive(Default)]
pub struct Art {
    placed: Vec<Placed>,
    row_ends: Vec<usize>,
}

impl Art {
    pub fn rows(&self) -> impl Iterator<Item = &[Placed]> {
        (0..self.row_ends.len()).map(|row| self.row(row))
    }

    fn row(&self, row: usize) -> &[Placed] {
        let start = if row == 0 { 0 } else { self.row_ends[row - 1] };
        &self.placed[start..self.row_ends[row]]
    }

    pub fn placed(&self) -> &[Placed] {
        &self.placed
    }

    /// 行ごとの、[`Art::placed`] での終わりの位置。
    pub fn row_ends(&self) -> &[usize] {
        &self.row_ends
    }
}

/// 変換の本体。前回の結果を持つので、動画では同じものを使い続ける。
pub struct Engine {
    sheet: Sheet,
    solver: Solver,
    target: target::Target,
    art: Art,
    previous: Art,
    width: usize,
}

impl Engine {
    pub fn new(sheet: Sheet) -> Self {
        let solver = Solver::new(&sheet);
        Self {
            sheet,
            solver,
            target: target::Target::default(),
            art: Art::default(),
            previous: Art::default(),
            width: 0,
        }
    }

    pub fn sheet(&self) -> &Sheet {
        &self.sheet
    }

    /// 明るさの画像（0が黒、255が白）を文字に変える。
    ///
    /// 高さは [`Sheet::height`] の倍数に切り捨てる。大きさが前回と同じなら、
    /// `stability` のぶんだけ前回の結果を保つ。
    pub fn convert(&mut self, luma: &[u8], width: usize, options: &Options) -> &Art {
        self.convert_part(luma, width, options, 0, 1)
    }

    /// [`Engine::convert`] のうち、`parts` 行ごとに `part` 行目だけを変換する。ほかの行は空にする。
    ///
    /// `part` を変えたエンジンを別々のスレッドで動かし、行を集めると、1つで変換したのと同じになる。
    /// 動画では、エンジンごとに `part` と `parts` を変えずに全部のフレームを渡す。
    pub fn convert_part(
        &mut self,
        luma: &[u8],
        width: usize,
        options: &Options,
        part: usize,
        parts: usize,
    ) -> &Art {
        let options = &options.in_range();
        let row_height = self.sheet.height();
        let rows = luma.len().checked_div(width * row_height).unwrap_or(0);
        let height = rows * row_height;
        std::mem::swap(&mut self.art, &mut self.previous);
        self.art.placed.clear();
        self.art.row_ends.clear();
        if rows == 0 {
            self.target.clear();
            return &self.art;
        }
        let keep =
            options.stability > 0.0 && self.width == width && self.previous.row_ends.len() == rows;
        self.width = width;
        self.solver.set_whitespace(options.whitespace);

        let ink = self.solver.basis().densest_ink();
        self.target.prepare(&luma[..width * height], width, options, ink, keep);
        for row in 0..rows {
            if row % parts != part {
                self.art.row_ends.push(self.art.placed.len());
                continue;
            }
            let strip = &self.target.map()[row * row_height * width..][..row_height * width];
            if options.style == Style::Ramp {
                ramp::fill_row(
                    &self.sheet,
                    self.solver.basis(),
                    strip,
                    width,
                    ink,
                    &mut self.art.placed,
                );
            } else {
                let previous = if keep { self.previous.row(row) } else { &[] };
                self.solver.solve_row(
                    &self.sheet,
                    strip,
                    width,
                    previous,
                    options.stability,
                    &mut self.art.placed,
                );
            }
            self.art.row_ends.push(self.art.placed.len());
        }
        &self.art
    }

    /// 直前の変換の結果。
    pub fn art(&self) -> &Art {
        &self.art
    }

    /// 直前の変換で文字に写そうとした絵。幅は渡した画像と同じ、高さは行の高さの倍数。
    pub fn target(&self) -> &[f32] {
        self.target.map()
    }

    /// 直前に変換した絵の、`row` 行目の `x` から置くのに向いている文字を、点数の高い順に返す。
    ///
    /// 点数は、絵との差の二乗和が減る量から、空白以外の文字1つぶんの減点を引いたもの。
    pub fn candidates(&mut self, row: usize, x: usize, count: usize) -> Vec<(u32, f32)> {
        let size = self.width * self.sheet.height();
        match self.target.map().chunks_exact(size.max(1)).nth(row) {
            Some(strip) if x < self.width => {
                self.solver.candidates(&self.sheet, strip, self.width, x, count)
            }
            _ => Vec::new(),
        }
    }

    pub fn text(&self) -> String {
        let mut text = String::new();
        for row in self.art.rows() {
            text.extend(row.iter().map(|placed| self.sheet.glyphs()[placed.glyph as usize].ch));
            text.push('\n');
        }
        text
    }
}

/// RGBAの画素を明るさに直して `luma` に入れる。透けた部分は白い紙に重ねたものとして扱う。
pub fn luma_from_rgba(rgba: &[u8], luma: &mut Vec<u8>) {
    luma.clear();
    luma.extend(rgba.as_chunks::<4>().0.iter().map(|pixel| {
        let pixel = u32::from_le_bytes(*pixel);
        let [r, g, b, a] = [0, 8, 16, 24].map(|shift| pixel >> shift & 255);
        let value = (r * 77 + g * 150 + b * 29) >> 8;
        let sum = value * a + 255 * (255 - a) + 127;
        // 65535より小さい数では、255で割った商と同じになる。
        ((sum + 1 + (sum >> 8)) >> 8) as u8
    }));
}
