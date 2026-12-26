use crate::basis::Basis;
use crate::{Placed, Sheet};

pub fn fill_row(
    sheet: &Sheet,
    basis: &Basis,
    strip: &[f32],
    width: usize,
    densest_ink: f32,
    out: &mut Vec<Placed>,
) {
    let cell = sheet.glyphs().last().map_or(1, |glyph| glyph.advance as usize);
    let first = sheet.glyphs().partition_point(|glyph| (glyph.advance as usize) < cell);
    for x in (0..width / cell).map(|column| column * cell) {
        let sum: f32 = strip.chunks_exact(width).flat_map(|line| &line[x..x + cell]).sum();
        let ink = (sum / (cell * sheet.height()) as f32).min(densest_ink);
        let glyph = (first..sheet.glyphs().len())
            .min_by(|&a, &b| (basis.ink(a) - ink).abs().total_cmp(&(basis.ink(b) - ink).abs()))
            .unwrap_or(first);
        out.push(Placed { glyph: glyph as u32, x: x as u32 });
    }
}
