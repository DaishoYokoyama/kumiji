//! 速くするための近似で、どれだけ損をしているかを測る。
//!
//! 近似も枝刈りもしない総当たりの動的計画法で本当の最高点を出し、エンジンの並びを同じ式で採点して比べる。
//! 使い方: cargo run --release --example optimality -- 行数 画像...

use image::imageops::FilterType;
use kumiji::{Engine, Options, Sheet, Style};
use kumiji_cli::{HEIGHT, sheet};

const SIGMA: f32 = 1.0;
const PER_MARK: f32 = 0.4;

fn blurred_shapes(sheet: &Sheet) -> Vec<Vec<f32>> {
    let weight = |d: i32| (-((d * d) as f32) / (2.0 * SIGMA * SIGMA)).exp();
    let total: f32 = (-3..=3).map(weight).sum();
    (0..sheet.glyphs().len())
        .map(|glyph| {
            let (coverage, w) = (sheet.coverage(glyph), sheet.glyphs()[glyph].advance as i32);
            let h = sheet.height() as i32;
            (0..w * h)
                .map(|i| {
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
                    sum / total / total
                })
                .collect()
        })
        .collect()
}

fn gain(shape: &[f32], advance: usize, strip: &[f32], width: usize, x: usize) -> f32 {
    shape
        .chunks_exact(advance)
        .zip(strip.chunks_exact(width))
        .flat_map(|(shape, line)| shape.iter().zip(&line[x..x + advance]))
        .map(|(shape, target)| shape * (2.0 * target - shape))
        .sum::<f32>()
        - if shape.iter().any(|&value| value > 0.0) { PER_MARK } else { 0.0 }
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut args = std::env::args().skip(1);
    let rows: usize = args.next().ok_or("行数がない")?.parse()?;
    let shapes = blurred_shapes(&sheet()?);
    for path in args {
        let source = image::open(&path)?.to_luma8();
        let height = rows * HEIGHT;
        let width = height * source.width() as usize / source.height() as usize;
        let luma =
            image::imageops::resize(&source, width as u32, height as u32, FilterType::Triangle);
        for style in [Style::Line, Style::Tone] {
            let mut engine = Engine::new(sheet()?);
            let art = engine.convert(&luma, width, &Options { style, ..Options::default() });
            let chosen: Vec<_> = art.rows().map(<[_]>::to_vec).collect();
            let glyphs = engine.sheet().glyphs();
            let (mut reached, mut highest, mut greedy) = (0.0, 0.0, 0.0);
            for (strip, placed) in engine.target().chunks_exact(width * HEIGHT).zip(&chosen) {
                reached += placed
                    .iter()
                    .map(|p| {
                        let glyph = p.glyph as usize;
                        gain(
                            &shapes[glyph],
                            glyphs[glyph].advance as usize,
                            strip,
                            width,
                            p.x as usize,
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
                            let gain = gain(shape, advance, strip, width, x);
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
                "{path} {style:?}: エンジン {:.2}% / 左から順に選ぶだけ {:.2}%（総当たりの最高点を100%とする）",
                reached / highest * 100.0,
                greedy / highest * 100.0
            );
        }
    }
    Ok(())
}
