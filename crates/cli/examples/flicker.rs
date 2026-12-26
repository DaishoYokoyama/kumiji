//! 文字のちらつきを測る。同じ絵に、フレームごとに違うノイズを乗せ、前のフレームと同じ文字が同じ位置に残った割合を出す。
//! 使い方: cargo run --release --example flicker -- 行数 画像...

use std::collections::HashSet;

use image::imageops::FilterType;
use kumiji::{Engine, Options, Style};
use kumiji_cli::{HEIGHT, sheet};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut args = std::env::args().skip(1);
    let rows: usize = args.next().ok_or("行数がない")?.parse()?;
    for path in args {
        let source = image::open(&path)?.to_luma8();
        let height = rows * HEIGHT;
        let width = height * source.width() as usize / source.height() as usize;
        let clean =
            image::imageops::resize(&source, width as u32, height as u32, FilterType::Triangle);
        for style in [Style::Line, Style::Tone] {
            print!("{path} {style:?}:");
            for stability in [0.0, 0.1, 0.3, 0.5] {
                let mut engine = Engine::new(sheet()?);
                let options = Options { style, stability, ..Options::default() };
                let mut seed = 1u32;
                let (mut kept, mut total) = (0, 0);
                let mut previous = HashSet::new();
                for _ in 0..12 {
                    let noisy: Vec<u8> = clean
                        .iter()
                        .map(|&value| {
                            seed ^= seed << 13;
                            seed ^= seed >> 17;
                            seed ^= seed << 5;
                            (value as i32 + (seed % 9) as i32 - 4).clamp(0, 255) as u8
                        })
                        .collect();
                    let art = engine.convert(&noisy, width, &options);
                    let current: HashSet<_> = art
                        .rows()
                        .enumerate()
                        .flat_map(|(row, placed)| placed.iter().map(move |p| (row, p.x, p.glyph)))
                        .collect();
                    if !previous.is_empty() {
                        kept += current.intersection(&previous).count();
                        total += current.len();
                    }
                    previous = current;
                }
                print!("  加点{stability}: {:.0}%", kept as f64 / total as f64 * 100.0);
            }
            println!();
        }
    }
    Ok(())
}
