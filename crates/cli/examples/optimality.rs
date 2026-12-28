//! Measures how much score the speed approximations lose.
//!
//! An exhaustive dynamic programming search with no approximation or pruning finds the true best
//! score. The engine's output is scored with the same formula and compared with it.
//! Usage: cargo run --release --example optimality -- <rows> <image>...

use kumiji::{Engine, Options, Sheet, Style};
use kumiji_cli::{picture, sheet};

const SIGMA: f32 = 1.0;
const PER_MARK: f32 = 0.4;

/// Glyph shapes, blurred and reduced to the dot resolution of the picture given to the engine.
fn shapes(sheet: &Sheet) -> Vec<Vec<f32>> {
    let weight = |d: i32| (-((d * d) as f32) / (2.0 * SIGMA * SIGMA)).exp();
    let total: f32 = (-3..=3).map(weight).sum();
    let grain = sheet.grain();
    (0..sheet.glyphs().len())
        .map(|glyph| {
            let (coverage, w) = (sheet.coverage(glyph), sheet.glyphs()[glyph].advance as i32);
            let h = sheet.height() as i32;
            let across = (w as usize).div_ceil(grain);
            let mut dots = vec![0.0; across * sheet.dots()];
            for i in 0..w * h {
                let (x, y) = (i % w, i / w);
                let mut sum = 0.0;
                for dy in -3..=3 {
                    for dx in -3..=3 {
                        if (0..w).contains(&(x + dx)) && (0..h).contains(&(y + dy)) {
                            let value = coverage[((y + dy) * w + x + dx) as usize] as f32;
                            sum += value / 255.0 * weight(dx) * weight(dy);
                        }
                    }
                }
                dots[y as usize / grain * across + x as usize / grain] +=
                    sum / total / total / (grain * grain) as f32;
            }
            dots
        })
        .collect()
}

/// `x` is in pixels. Between dots, the two neighboring dots are blended.
fn gain(shape: &[f32], advance: usize, strip: &[f32], dots: usize, x: usize, grain: usize) -> f32 {
    let (left, share) = (x / grain, (x % grain) as f32 / grain as f32);
    let across = advance.div_ceil(grain);
    let mut sum = 0.0;
    for (shape, line) in shape.chunks_exact(across).zip(strip.chunks_exact(dots)) {
        let at = |x: usize| line.get(x).copied().unwrap_or(0.0);
        for (i, shape) in shape.iter().enumerate() {
            let target = at(left + i) * (1.0 - share) + at(left + i + 1) * share;
            sum += shape * (2.0 * target - shape);
        }
    }
    let mark = if shape.iter().any(|&value| value > 0.0) { PER_MARK } else { 0.0 };
    sum * (grain * grain) as f32 - mark
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut args = std::env::args().skip(1);
    let rows: usize = args.next().ok_or("missing row count")?.parse()?;
    let shapes = shapes(&sheet()?);
    let (grain, dots) = (sheet()?.grain(), sheet()?.dots());
    for path in args {
        let (luma, across) = picture(&path, rows, &sheet()?)?;
        let width = across * grain;
        for style in [Style::Line, Style::Shade, Style::Tone] {
            let mut engine = Engine::new(sheet()?);
            let art = engine.convert(&luma, across, &Options { style, ..Options::default() });
            let chosen: Vec<_> = art.rows().map(<[_]>::to_vec).collect();
            let glyphs = engine.sheet().glyphs();
            let (mut reached, mut highest, mut greedy) = (0.0, 0.0, 0.0);
            for (strip, placed) in engine.target().chunks_exact(across * dots).zip(&chosen) {
                reached += placed
                    .iter()
                    .map(|p| {
                        let glyph = p.glyph as usize;
                        gain(
                            &shapes[glyph],
                            glyphs[glyph].advance as usize,
                            strip,
                            across,
                            p.x as usize,
                            grain,
                        )
                    })
                    .sum::<f32>();
                let mut best = vec![f32::NEG_INFINITY; width + 1];
                best[0] = 0.0;
                let mut cursor = 0;
                for x in 0..width {
                    let mut pick = (f32::NEG_INFINITY, 1);
                    for (glyph, shape) in glyphs.iter().zip(&shapes) {
                        let advance = glyph.advance as usize;
                        if x + advance <= width {
                            let gain = gain(shape, advance, strip, across, x, grain);
                            best[x + advance] = best[x + advance].max(best[x] + gain);
                            let density = gain / advance as f32;
                            if density >= pick.0 {
                                pick = (density, advance);
                            }
                        }
                    }
                    if x == cursor && pick.0.is_finite() {
                        greedy += pick.0 * pick.1 as f32;
                        cursor += pick.1;
                    }
                }
                highest += best.iter().copied().fold(0.0, f32::max);
            }
            println!(
                "{path} {style:?}: engine {:.2}% / greedy left to right {:.2}% \
                 (exhaustive search best = 100%)",
                reached / highest * 100.0,
                greedy / highest * 100.0
            );
        }
    }
    Ok(())
}
