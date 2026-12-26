//! 速さを測る。使い方: cargo run --release --example measure -- 行数 画像...

use std::time::Instant;

use image::imageops::FilterType;
use kumiji::{Engine, Options, Style};
use kumiji_cli::{HEIGHT, sheet};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut args = std::env::args().skip(1);
    let rows: usize = args.next().ok_or("行数がない")?.parse()?;
    println!(
        "| 画像 | 大きさ | 文字数 | 線 ms | 濃淡 ms | 明るさだけ ms |\n|---|---|---:|---:|---:|---:|"
    );
    for path in args {
        let source = image::open(&path)?.to_luma8();
        let height = rows * HEIGHT;
        let width = height * source.width() as usize / source.height() as usize;
        let luma =
            image::imageops::resize(&source, width as u32, height as u32, FilterType::Triangle);
        let mut engine = Engine::new(sheet()?);
        let mut cells = Vec::new();
        let mut glyphs = 0;
        for style in [Style::Line, Style::Tone, Style::Ramp] {
            let options = Options { style, ..Options::default() };
            let mut times: Vec<f64> = (0..25)
                .map(|_| {
                    let started = Instant::now();
                    glyphs = glyphs.max(engine.convert(&luma, width, &options).placed().len());
                    started.elapsed().as_secs_f64() * 1000.0
                })
                .collect();
            times.sort_by(f64::total_cmp);
            cells.push(format!("{:.1}", times[times.len() / 2]));
        }
        let name = path.rsplit('/').next().unwrap_or(&path);
        println!("| {name} | {width}x{height} | {glyphs} | {} |", cells.join(" | "));
    }
    Ok(())
}
