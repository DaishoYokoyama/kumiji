//! 速さを測る。変わらない所の計算は使い回されるので、絵を1点ずつ横にずらして測る。
//! 使い方: cargo run --release --example measure -- 行数 画像...

use std::time::Instant;

use kumiji::{Engine, Options, Style};
use kumiji_cli::{picture, sheet};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut args = std::env::args().skip(1);
    let rows: usize = args.next().ok_or("行数がない")?.parse()?;
    println!(
        "| 画像 | 大きさ | 文字数 | 影 ms | 線 ms | 濃淡 ms | 明るさだけ ms |\n|---|---|---:|---:|---:|---:|---:|"
    );
    for path in args {
        let mut engine = Engine::new(sheet()?);
        let (mut luma, width) = picture(&path, rows, engine.sheet())?;
        let mut cells = Vec::new();
        let mut glyphs = 0;
        for style in [Style::Shade, Style::Line, Style::Tone, Style::Ramp] {
            let options = Options { style, ..Options::default() };
            let mut times: Vec<f64> = (0..25)
                .map(|_| {
                    luma.chunks_exact_mut(width).for_each(|line| line.rotate_left(1));
                    let started = Instant::now();
                    glyphs = glyphs.max(engine.convert(&luma, width, &options).placed().len());
                    started.elapsed().as_secs_f64() * 1000.0
                })
                .collect();
            times.sort_by(f64::total_cmp);
            cells.push(format!("{:.1}", times[times.len() / 2]));
        }
        let name = path.rsplit('/').next().unwrap_or(&path);
        println!("| {name} | {width}x{} | {glyphs} | {} |", luma.len() / width, cells.join(" | "));
    }
    Ok(())
}
