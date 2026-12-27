use std::error::Error;

use ab_glyph::{Font, FontRef, ScaleFont};
use image::imageops::{FilterType, resize};
use kumiji::{Glyph, Sheet};

const FONT: &[u8] = include_bytes!("../../../fonts/aa-lattice-gothic.ttf");
const CHARSET: &str = include_str!("../../../fonts/glyphs.txt");

/// 行の高さ（ピクセル）。同梱のフォントは、この大きさで送り幅が整数になる。
pub const HEIGHT: usize = 16;

/// 画像を読み、`rows` 行ぶんの大きさの明るさの絵にして、幅と一緒に返す。
pub fn picture(path: &str, rows: usize, sheet: &Sheet) -> Result<(Vec<u8>, usize), Box<dyn Error>> {
    let source = image::open(path)?.to_luma8();
    let height = rows * sheet.dots();
    let width = (height * source.width() as usize / source.height() as usize).max(sheet.dots());
    let small = resize(&source, width as u32, height as u32, FilterType::Triangle);
    Ok((small.into_raw(), width))
}

/// 同梱のフォントから、変換に使う文字の見本を作る。
pub fn sheet() -> Result<Sheet, Box<dyn Error>> {
    let font = FontRef::try_from_slice(FONT)?;
    let scaled =
        font.as_scaled(font.pt_to_px_scale(HEIGHT as f32 * 0.75).ok_or("大きさのないフォント")?);
    let mut glyphs = Vec::new();
    let mut coverage = Vec::new();
    for ch in CHARSET.chars().filter(|ch| *ch != '\n') {
        let id = font.glyph_id(ch);
        if id.0 == 0 {
            continue;
        }
        let advance = scaled.h_advance(id).round() as usize;
        let start = coverage.len();
        coverage.resize(start + advance * HEIGHT, 0u8);
        let glyph =
            id.with_scale_and_position(scaled.scale(), ab_glyph::point(0.0, scaled.ascent()));
        if let Some(outline) = font.outline_glyph(glyph) {
            let origin = outline.px_bounds().min;
            outline.draw(|x, y, value| {
                let (x, y) = (x as i32 + origin.x as i32, y as i32 + origin.y as i32);
                if (0..advance as i32).contains(&x) && (0..HEIGHT as i32).contains(&y) {
                    coverage[start + y as usize * advance + x as usize] = (value * 255.0) as u8;
                }
            });
        }
        glyphs.push(Glyph { ch, advance: advance as u16 });
    }
    Ok(Sheet::new(HEIGHT, glyphs, &coverage)?)
}
