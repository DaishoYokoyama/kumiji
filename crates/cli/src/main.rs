use std::error::Error;
use std::time::Instant;

use image::{GrayImage, imageops::FilterType};
use kumiji::{Engine, Options, Style};
use kumiji_cli::{HEIGHT, sheet};

const USAGE: &str = "\
使い方: kumiji <画像> [--rows 40] [--style line|tone|ramp] [--invert] [--png 出力.png] [--time]
調整: [--detail 0.5] [--prune 1] [--outline 1] [--brightness 0] [--contrast 1] [--ink 1] [--whitespace 1]";

struct Args {
    input: String,
    rows: usize,
    options: Options,
    png: Option<String>,
    time: bool,
}

fn parse() -> Result<Args, Box<dyn Error>> {
    let mut args = std::env::args().skip(1);
    let mut parsed = Args {
        input: String::new(),
        rows: 40,
        options: Options::default(),
        png: None,
        time: false,
    };
    while let Some(arg) = args.next() {
        let mut value = || args.next().ok_or(format!("{arg} の値がない"));
        match arg.as_str() {
            "--rows" => parsed.rows = value()?.parse()?,
            "--detail" => parsed.options.detail = value()?.parse()?,
            "--prune" => parsed.options.prune = value()?.parse()?,
            "--outline" => parsed.options.outline = value()?.parse()?,
            "--brightness" => parsed.options.brightness = value()?.parse()?,
            "--contrast" => parsed.options.contrast = value()?.parse()?,
            "--ink" => parsed.options.ink = value()?.parse()?,
            "--whitespace" => parsed.options.whitespace = value()?.parse()?,
            "--style" => {
                parsed.options.style = match value()?.as_str() {
                    "line" => Style::Line,
                    "tone" => Style::Tone,
                    "ramp" => Style::Ramp,
                    other => {
                        return Err(format!(
                            "不明なスタイル: {other}（line、tone、ramp から選ぶ）"
                        )
                        .into());
                    }
                }
            }
            "--png" => parsed.png = Some(value()?),
            "--invert" => parsed.options.invert = true,
            "--time" => parsed.time = true,
            _ if arg.starts_with('-') => {
                return Err(format!("不明なオプション: {arg}\n{USAGE}").into());
            }
            _ => parsed.input = arg,
        }
    }
    if parsed.input.is_empty() || parsed.rows == 0 {
        return Err(USAGE.into());
    }
    Ok(parsed)
}

fn main() -> Result<(), Box<dyn Error>> {
    let args = parse()?;
    let source = image::open(&args.input)?.to_luma8();
    let height = args.rows * HEIGHT;
    let width = (height * source.width() as usize / source.height() as usize).max(HEIGHT);
    let luma = image::imageops::resize(&source, width as u32, height as u32, FilterType::Triangle);

    let started = Instant::now();
    let mut engine = Engine::new(sheet()?);
    let ready = started.elapsed();
    let started = Instant::now();
    engine.convert(&luma, width, &args.options);
    let converted = started.elapsed();
    print!("{}", engine.text());
    if args.time {
        eprintln!("{width}x{height}px 準備 {ready:.2?} 変換 {converted:.2?}");
    }

    if let Some(path) = args.png {
        let mut page = GrayImage::from_pixel(width as u32, height as u32, image::Luma([255]));
        for (row, placed) in engine.art().rows().enumerate() {
            for placed in placed {
                let glyph = placed.glyph as usize;
                let advance = engine.sheet().glyphs()[glyph].advance as usize;
                for (i, value) in engine.sheet().coverage(glyph).iter().enumerate() {
                    let (x, y) = (placed.x as usize + i % advance, row * HEIGHT + i / advance);
                    page.put_pixel(x as u32, y as u32, image::Luma([255 - value]));
                }
            }
        }
        if args.options.invert {
            image::imageops::invert(&mut page);
        }
        page.save(path)?;
    }
    Ok(())
}
