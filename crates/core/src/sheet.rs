use std::fmt;

/// 1文字ぶんの情報。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Glyph {
    pub ch: char,
    /// 送り幅（ピクセル）。
    pub advance: u16,
}

/// 変換に使う文字の見本。送り幅の小さい順に並ぶ。
pub struct Sheet {
    height: usize,
    glyphs: Vec<Glyph>,
    coverage: Vec<u8>,
    offsets: Vec<usize>,
}

#[derive(Debug, PartialEq, Eq)]
pub enum SheetError {
    NoSpace,
    BadHeight,
    BadAdvance(char),
    CoverageLength { expected: usize, actual: usize },
    TooManyGlyphs,
}

impl fmt::Display for SheetError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NoSpace => write!(f, "半角スペースか全角スペースが要る"),
            Self::BadHeight => write!(f, "行の高さは1から{}まで", Sheet::MAX_SIDE),
            Self::BadAdvance(ch) => {
                write!(f, "{ch:?} の送り幅が1から{}の範囲にない", Sheet::MAX_SIDE)
            }
            Self::CoverageLength { expected, actual } => {
                write!(f, "文字の画像は{expected}バイト要るが{actual}バイトだった")
            }
            Self::TooManyGlyphs => write!(f, "文字は{}個まで", u16::MAX),
        }
    }
}

impl std::error::Error for SheetError {}

impl Sheet {
    pub const MAX_SIDE: usize = 64;

    /// `coverage` は、文字ごとに「送り幅 × 高さ」の塗り具合（0から255、行優先）を `glyphs` の順につなげたもの。
    pub fn new(height: usize, glyphs: Vec<Glyph>, coverage: &[u8]) -> Result<Self, SheetError> {
        if height == 0 || height > Self::MAX_SIDE {
            return Err(SheetError::BadHeight);
        }
        if glyphs.len() > u16::MAX as usize {
            return Err(SheetError::TooManyGlyphs);
        }
        if !glyphs.iter().any(|glyph| matches!(glyph.ch, ' ' | '\u{3000}')) {
            return Err(SheetError::NoSpace);
        }
        let mut sources = Vec::with_capacity(glyphs.len());
        let mut end = 0;
        for glyph in glyphs {
            if glyph.advance == 0 || glyph.advance as usize > Self::MAX_SIDE {
                return Err(SheetError::BadAdvance(glyph.ch));
            }
            sources.push((glyph, end));
            end += glyph.advance as usize * height;
        }
        if end != coverage.len() {
            return Err(SheetError::CoverageLength { expected: end, actual: coverage.len() });
        }
        sources.sort_by_key(|(glyph, _)| glyph.advance);

        let mut sheet = Self {
            height,
            glyphs: Vec::with_capacity(sources.len()),
            coverage: Vec::with_capacity(end),
            offsets: Vec::with_capacity(sources.len()),
        };
        for (glyph, start) in sources {
            sheet.offsets.push(sheet.coverage.len());
            sheet.coverage.extend(&coverage[start..start + glyph.advance as usize * height]);
            sheet.glyphs.push(glyph);
        }
        Ok(sheet)
    }

    pub fn height(&self) -> usize {
        self.height
    }

    /// 渡す絵の1点が、文字の見本の縦横何ピクセルにあたるか。
    pub fn grain(&self) -> usize {
        (1..=self.height / 8).rev().find(|grain| self.height.is_multiple_of(*grain)).unwrap_or(1)
    }

    /// 渡す絵の、1行ぶんの高さ。
    pub fn dots(&self) -> usize {
        self.height / self.grain()
    }

    pub fn glyphs(&self) -> &[Glyph] {
        &self.glyphs
    }

    /// 文字の画像。幅は送り幅、高さは [`Sheet::height`]。
    pub fn coverage(&self, glyph: usize) -> &[u8] {
        let start = self.offsets[glyph];
        &self.coverage[start..start + self.glyphs[glyph].advance as usize * self.height]
    }
}
