//! An ASCII art engine that takes pixels and returns rows of characters.
//!
//! For each row, dynamic programming picks the sequence of variable-width characters closest to the
//! target. The engine does not depend on a screen, a browser, or font loading.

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

/// Which aspect of the picture the characters reproduce.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Style {
    /// Fills only the dark areas and leaves the light areas white.
    Shade,
    /// Extracts outlines and picks characters that fit the shape of the lines.
    Line,
    /// Reproduces the tones as they are. Glyph shapes are used too.
    Tone,
    /// Picks by average darkness alone for each full-width cell. A simple method to compare the
    /// others against.
    Ramp,
}

/// Conversion settings. A value out of range is treated as the nearest end of the range.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Options {
    pub style: Style,
    /// How readily fine detail is picked up. 0 keeps only large shapes, 1 picks up even fine
    /// patterns. No effect on [`Style::Ramp`].
    pub detail: f32,
    /// How readily short lines are dropped, more so in crowded areas. 0 drops none, 1 is the
    /// default. Affects only [`Style::Line`] and [`Style::Tone`].
    pub prune: f32,
    /// Darkness of the lines over the tones in [`Style::Tone`]. 0 draws none, 1 is the default.
    pub outline: f32,
    /// Brightness of the picture, from -1 to 1. 0 is the default. No effect on [`Style::Line`].
    pub brightness: f32,
    /// Contrast multiplier, from 0 to 1000. 1 is the default. No effect on [`Style::Line`].
    pub contrast: f32,
    /// Darkness multiplier for the target. Larger values pick characters with more strokes.
    /// 0 or more, 1 is the default.
    pub ink: f32,
    /// How readily whitespace is kept. 0 places characters even in faint areas, 1 is the default.
    /// No effect on [`Style::Ramp`].
    pub whitespace: f32,
    /// Bonus for placing the same character at the same position as in the previous frame. With 0,
    /// every frame is chosen independently.
    pub stability: f32,
    /// True when the art is shown as light characters on a dark background.
    pub invert: bool,
}

impl Options {
    fn in_range(self) -> Self {
        Self {
            detail: self.detail.clamp(0.0, 1.0),
            prune: self.prune.max(0.0),
            outline: self.outline.max(0.0),
            brightness: self.brightness.clamp(-1.0, 1.0),
            contrast: self.contrast.clamp(0.0, 1e3),
            ink: self.ink.max(0.0),
            whitespace: self.whitespace.max(0.0),
            ..self
        }
    }
}

impl Default for Options {
    fn default() -> Self {
        Self {
            style: Style::Shade,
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

/// A placed character. `x` is its pixel position from the left edge of the row.
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Placed {
    /// Index into [`Sheet::glyphs`].
    pub glyph: u32,
    pub x: u32,
}

/// The result of a conversion. The row height equals [`Sheet::height`].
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

    /// Where each row ends in [`Art::placed`].
    pub fn row_ends(&self) -> &[usize] {
        &self.row_ends
    }
}

/// The converter. It holds the previous result, so keep using the same one for a video.
pub struct Engine {
    sheet: Sheet,
    solver: Solver,
    target: target::Target,
    art: Art,
    previous: Art,
    width: usize,
    last: Option<(Options, usize, usize)>,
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
            last: None,
        }
    }

    pub fn sheet(&self) -> &Sheet {
        &self.sheet
    }

    /// Converts a brightness image (0 is black, 255 is white) into characters.
    ///
    /// One dot of the picture covers a square of [`Sheet::grain`] font pixels on each side. The
    /// height is rounded down to a multiple of [`Sheet::dots`]. If the size is the same as last
    /// time, the previous result is kept as far as `stability` allows.
    pub fn convert(&mut self, luma: &[u8], width: usize, options: &Options) -> &Art {
        self.convert_part(luma, width, options, 0, 1)
    }

    /// Like [`Engine::convert`], but converts only row `part` out of every `parts` rows. The other
    /// rows are left empty.
    ///
    /// Running engines with different `part` values on separate threads and collecting their rows
    /// gives the same result as converting with one engine. For a video, pass every frame to each
    /// engine without changing its `part` and `parts`.
    pub fn convert_part(
        &mut self,
        luma: &[u8],
        width: usize,
        options: &Options,
        part: usize,
        parts: usize,
    ) -> &Art {
        let options = options.in_range();
        let (grain, dots) = (self.sheet.grain(), self.sheet.dots());
        let rows = luma.len().checked_div(width * dots).unwrap_or(0);
        std::mem::swap(&mut self.art, &mut self.previous);
        self.art.placed.clear();
        self.art.row_ends.clear();
        if rows == 0 {
            self.target.clear();
            self.last = None;
            return &self.art;
        }
        let same_size = self.width == width && self.previous.row_ends.len() == rows;
        let keep = options.stability > 0.0 && same_size;
        let same = same_size && self.last == Some((options, part, parts));
        self.width = width;
        self.last = Some((options, part, parts));

        let ink = self.solver.basis().densest_ink();
        let luma = &luma[..width * dots * rows];
        let brightest = self.target.prepare(luma, width, grain, &options, ink, keep);
        self.solver.begin(rows, brightest, options.whitespace);
        for (row, strip) in self.target.map().chunks_exact(dots * width).enumerate() {
            if row % parts != part {
                self.art.row_ends.push(self.art.placed.len());
                continue;
            }
            let placed = &mut self.art.placed;
            if options.style == Style::Ramp {
                let basis = self.solver.basis();
                ramp::fill_row(&self.sheet, basis, strip, width * grain, ink, placed);
            } else {
                let changed = self.solver.trace(row, strip, width, keep);
                let previous = if same_size { self.previous.row(row) } else { &[] };
                if changed || !same {
                    let previous = if keep { previous } else { &[] };
                    let bonus = options.stability;
                    self.solver.solve_row(&self.sheet, row, width * grain, previous, bonus, placed);
                } else {
                    placed.extend_from_slice(previous);
                }
            }
            self.art.row_ends.push(self.art.placed.len());
        }
        &self.art
    }

    /// The result of the last conversion.
    pub fn art(&self) -> &Art {
        &self.art
    }

    /// The target of the last conversion. It is as wide as the input image, and its height is a
    /// multiple of [`Sheet::dots`].
    pub fn target(&self) -> &[f32] {
        self.target.map()
    }

    /// Returns the characters best suited to start at pixel `x` of row `row` in the last converted
    /// picture, highest score first.
    ///
    /// The score is how much the character reduces the sum of squared differences from the picture,
    /// minus the penalty that each non-blank character pays.
    pub fn candidates(&self, row: usize, x: usize, count: usize) -> Vec<(u32, f32)> {
        let width = self.width * self.sheet.grain();
        if row >= self.art.row_ends.len() || x >= width {
            return Vec::new();
        }
        let size = self.width * self.sheet.dots();
        let strip = &self.target.map()[row * size..][..size];
        self.solver.candidates(&self.sheet, strip, width, x, count)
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

/// Converts RGBA pixels to brightness in `luma`, laying transparent areas over white paper.
pub fn luma_from_rgba(rgba: &[u8], luma: &mut Vec<u8>) {
    luma.clear();
    luma.extend(rgba.as_chunks::<4>().0.iter().map(|pixel| {
        let pixel = u32::from_le_bytes(*pixel);
        let [r, g, b, a] = [0, 8, 16, 24].map(|shift| pixel >> shift & 255);
        let value = (r * 77 + g * 150 + b * 29) >> 8;
        let sum = value * a + 255 * (255 - a) + 127;
        // For numbers below 65535, this equals the quotient of division by 255.
        ((sum + 1 + (sum >> 8)) >> 8) as u8
    }));
}
