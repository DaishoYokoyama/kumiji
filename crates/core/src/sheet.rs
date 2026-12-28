use std::fmt;

/// Information about one character.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Glyph {
    pub ch: char,
    /// Advance width in pixels.
    pub advance: u16,
}

/// The glyph sheet used for conversion. Glyphs are sorted by advance width, narrowest first.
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
            Self::NoSpace => write!(f, "a half-width or full-width space is required"),
            Self::BadHeight => write!(f, "row height must be from 1 to {}", Sheet::MAX_SIDE),
            Self::BadAdvance(ch) => {
                write!(f, "advance width of {ch:?} is not in the range 1 to {}", Sheet::MAX_SIDE)
            }
            Self::CoverageLength { expected, actual } => {
                write!(f, "glyph images need {expected} bytes but got {actual}")
            }
            Self::TooManyGlyphs => write!(f, "at most {} characters are allowed", u16::MAX),
        }
    }
}

impl std::error::Error for SheetError {}

impl Sheet {
    pub const MAX_SIDE: usize = 64;

    /// `coverage` concatenates, in `glyphs` order, an advance width by height map for each
    /// character, row-major, with coverage from 0 to 255.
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

    /// How many glyph sheet pixels, across and down, one dot of the input picture covers.
    pub fn grain(&self) -> usize {
        (1..=self.height / 8).rev().find(|grain| self.height.is_multiple_of(*grain)).unwrap_or(1)
    }

    /// Height of one row of the input picture.
    pub fn dots(&self) -> usize {
        self.height / self.grain()
    }

    pub fn glyphs(&self) -> &[Glyph] {
        &self.glyphs
    }

    /// The glyph image. Its width is the advance width, and its height is [`Sheet::height`].
    pub fn coverage(&self, glyph: usize) -> &[u8] {
        let start = self.offsets[glyph];
        &self.coverage[start..start + self.glyphs[glyph].advance as usize * self.height]
    }
}
