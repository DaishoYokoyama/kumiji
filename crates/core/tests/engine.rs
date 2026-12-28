use kumiji::{Art, Engine, Glyph, Options, Placed, Sheet, SheetError, Style, luma_from_rgba};

const HEIGHT: usize = 8;
/// The value of the same name in `solve.rs`.
const PER_MARK: f32 = 0.4;

/// A small sheet that treats shapes of different widths as characters: vertical and horizontal
/// bars, diagonals, a solid block, and so on.
fn sheet(with_wide_space: bool) -> Sheet {
    type Shape = (char, usize, fn(usize, usize) -> bool);
    let shapes: [Shape; 8] = [
        (' ', 3, |_, _| false),
        ('\u{3000}', 8, |_, _| false),
        ('|', 3, |x, _| x == 1),
        ('-', 5, |_, y| y == 4),
        ('_', 6, |_, y| y == 7),
        ('/', 7, |x, y| x + y == 7),
        ('＼', 8, |x, y| x == y),
        ('■', 8, |_, _| true),
    ];
    let shapes = shapes.iter().filter(|(ch, ..)| with_wide_space || *ch != '\u{3000}');
    let mut glyphs = Vec::new();
    let mut coverage = Vec::new();
    for &(ch, advance, filled) in shapes {
        glyphs.push(Glyph { ch, advance: advance as u16 });
        coverage.extend(
            (0..advance * HEIGHT).map(|i| if filled(i % advance, i / advance) { 255 } else { 0 }),
        );
    }
    Sheet::new(HEIGHT, glyphs, &coverage).unwrap()
}

fn line() -> Options {
    Options { style: Style::Line, ..Options::default() }
}

fn noise(length: usize, mut seed: u32) -> Vec<u8> {
    let mut smooth = 128.0f32;
    (0..length)
        .map(|_| {
            seed ^= seed << 13;
            seed ^= seed >> 17;
            seed ^= seed << 5;
            smooth = smooth * 0.6 + (seed % 256) as f32 * 0.4;
            smooth as u8
        })
        .collect()
}

/// Computes the score of placing one character by adding up the pixels directly.
fn gain(sheet: &Sheet, glyph: usize, strip: &[f32], width: usize, x: usize) -> f32 {
    let advance = sheet.glyphs()[glyph].advance as usize;
    let shape = blurred(sheet.coverage(glyph), advance);
    (0..advance * HEIGHT)
        .map(|i| {
            let target = strip[i / advance * width + x + i % advance];
            shape[i] * (2.0 * target - shape[i])
        })
        .sum::<f32>()
        - if shape.iter().any(|&value| value > 0.0) { PER_MARK } else { 0.0 }
}

fn blurred(coverage: &[u8], advance: usize) -> Vec<f32> {
    let weights: Vec<f32> = (-3i32..=3).map(|d| (-(d * d) as f32 / 2.0).exp()).collect();
    let total: f32 = weights.iter().sum();
    let height = (coverage.len() / advance) as i32;
    let at = |x: i32, y: i32| {
        let inside = (0..advance as i32).contains(&x) && (0..height).contains(&y);
        if inside { coverage[y as usize * advance + x as usize] as f32 / 255.0 } else { 0.0 }
    };
    (0..coverage.len() as i32)
        .map(|i| {
            let (x, y) = (i % advance as i32, i / advance as i32);
            let mut sum = 0.0;
            for (dy, wy) in (-3..).zip(&weights) {
                for (dx, wx) in (-3..).zip(&weights) {
                    sum += at(x + dx, y + dy) * wx * wy;
                }
            }
            sum / (total * total)
        })
        .collect()
}

/// A sheet with only the half-width space has no spacing rule, so the result can be compared with
/// the best score among all sequences.
#[test]
fn finds_nearly_the_best_row_among_all_strings() {
    let width = 90;
    for seed in 1..=20 {
        let mut engine = Engine::new(sheet(false));
        let options = Options { style: Style::Tone, ..line() };
        let placed =
            engine.convert(&noise(width * HEIGHT, seed), width, &options).placed().to_vec();
        let sheet = engine.sheet();
        let strip = engine.target();
        let reached: f32 =
            placed.iter().map(|p| gain(sheet, p.glyph as usize, strip, width, p.x as usize)).sum();

        let mut best = vec![f32::NEG_INFINITY; width + 1];
        best[0] = 0.0;
        for x in 0..width {
            for (glyph, advance) in sheet.glyphs().iter().map(|g| g.advance as usize).enumerate() {
                if x + advance <= width {
                    let total = best[x] + gain(sheet, glyph, strip, width, x);
                    best[x + advance] = best[x + advance].max(total);
                }
            }
        }
        let highest = best.iter().copied().fold(0.0, f32::max);
        assert!(highest > 1.0, "nothing is drawn in the test picture");
        assert!(reached <= highest + 0.01, "seed {seed}: above the best {reached} > {highest}");
        assert!(reached >= highest * 0.97, "seed {seed}: {reached} / {highest}");
    }
}

#[test]
fn glyphs_fill_the_row_without_gaps_or_overlap() {
    let width = 101;
    let mut engine = Engine::new(sheet(true));
    for style in [Style::Line, Style::Shade, Style::Tone, Style::Ramp] {
        let options = Options { style, stability: 0.5, ..line() };
        for seed in 1..=5 {
            engine.convert(&noise(width * HEIGHT * 3, seed), width, &options);
            assert_eq!(engine.art().rows().count(), 3);
            for row in engine.art().rows() {
                let mut x = 0;
                for placed in row {
                    assert_eq!(placed.x, x);
                    x += engine.sheet().glyphs()[placed.glyph as usize].advance as u32;
                }
                assert!(x as usize <= width);
            }
        }
    }
}

#[test]
fn never_leads_with_or_repeats_half_spaces() {
    let width = 120;
    let mut engine = Engine::new(sheet(true));
    let options = Options { style: Style::Tone, stability: 0.5, ..line() };
    let mut spaces = 0;
    for seed in 1..=30 {
        let sparse: Vec<u8> =
            noise(width * HEIGHT * 2, seed).iter().map(|&v| if v < 60 { 0 } else { 255 }).collect();
        engine.convert(&sparse, width, &options);
        for line in engine.text().lines() {
            assert!(!line.starts_with(' ') && !line.contains("  "), "{line:?}");
            spaces += line.matches(' ').count();
        }
    }
    assert!(spaces > 0, "no half-width space was used, so the rule was not checked");
}

#[test]
fn blank_picture_becomes_empty_rows() {
    let mut engine = Engine::new(sheet(true));
    for style in [Style::Line, Style::Shade, Style::Tone] {
        engine.convert(&[255; 64 * HEIGHT * 2], 64, &Options { style, ..line() });
        assert_eq!(engine.text(), "\n\n");
    }
}

#[test]
fn accepts_pictures_smaller_than_a_glyph() {
    let mut engine = Engine::new(sheet(true));
    for style in [Style::Line, Style::Shade, Style::Tone, Style::Ramp] {
        let options = Options { style, ..line() };
        assert_eq!(engine.convert(&[], 0, &options).rows().count(), 0);
        assert_eq!(engine.convert(&[0; 10 * (HEIGHT - 1)], 10, &options).rows().count(), 0);
        for width in 1..4 {
            assert_eq!(engine.convert(&vec![0; width * HEIGHT], width, &options).rows().count(), 1);
        }
    }
}

#[test]
fn stability_keeps_glyphs_under_noise_but_follows_a_new_picture() {
    let width = 160;
    let picture = |offset: usize| -> Vec<u8> {
        (0..width * HEIGHT * 2)
            .map(|i| if (i % width + i / width + offset) % 23 < 2 { 40 } else { 220 })
            .collect()
    };
    let options = Options { style: Style::Tone, stability: 0.5, ..line() };
    let mut engine = Engine::new(sheet(true));
    let first = engine.convert(&picture(0), width, &options).placed().to_vec();
    let shaken: Vec<u8> =
        picture(0).iter().zip(noise(width * HEIGHT * 2, 7)).map(|(p, n)| p + n % 5).collect();
    assert_eq!(engine.convert(&shaken, width, &options).placed(), first);

    let moved = engine.convert(&picture(11), width, &options).placed().to_vec();
    let mut fresh = Engine::new(sheet(true));
    fresh.convert(&picture(11), width, &options);
    assert_ne!(moved, first);
    // The bonus may move the result away from the picture, but the loss is at most the number of
    // kept characters times the bonus.
    let kept = moved.iter().filter(|placed| first.contains(placed)).count();
    let loss = total(&fresh, fresh.art(), width) - total(&fresh, engine.art(), width);
    assert!(loss <= kept as f32 * options.stability + 0.5, "{loss} / {kept} characters");
}

fn total(engine: &Engine, art: &Art, width: usize) -> f32 {
    let strips = engine.target().chunks_exact(width * HEIGHT);
    art.rows()
        .zip(strips)
        .flat_map(|(row, strip)| row.iter().map(move |placed| (placed, strip)))
        .map(|(p, strip)| gain(engine.sheet(), p.glyph as usize, strip, width, p.x as usize))
        .sum()
}

#[test]
fn candidates_put_the_matching_glyph_first() {
    let sheet_for_picture = sheet(true);
    let slash = sheet_for_picture.glyphs().iter().position(|glyph| glyph.ch == '/').unwrap();
    let mut picture = vec![255u8; 40 * HEIGHT];
    for (i, value) in sheet_for_picture.coverage(slash).iter().enumerate() {
        picture[i / 7 * 40 + 16 + i % 7] -= value;
    }
    let mut engine = Engine::new(sheet(true));
    engine.convert(&picture, 40, &Options { style: Style::Tone, ..line() });
    let best = engine.candidates(0, 16, 3);
    assert_eq!(best[0].0 as usize, slash);
    assert!(best[0].1 > best[1].1);
    assert!(engine.candidates(1, 0, 3).is_empty());
    assert!(engine.candidates(0, 40, 3).is_empty());
    let at_the_edge = engine.candidates(0, 35, 99);
    assert!(!at_the_edge.is_empty());
    let widest = at_the_edge.iter().map(|&(i, _)| engine.sheet().glyphs()[i as usize].advance);
    assert!(widest.max() <= Some(5));

    engine.convert(&[], 40, &line());
    assert!(engine.target().is_empty());
    assert!(engine.candidates(0, 16, 3).is_empty());
}

#[test]
fn rejects_broken_sheets() {
    let glyph = |ch, advance| Glyph { ch, advance };
    let error =
        |height, glyphs: Vec<Glyph>, bytes| Sheet::new(height, glyphs, &vec![0; bytes]).err();
    assert_eq!(error(8, vec![glyph('a', 4)], 32), Some(SheetError::NoSpace));
    assert_eq!(error(0, vec![glyph(' ', 4)], 0), Some(SheetError::BadHeight));
    assert_eq!(error(8, vec![glyph(' ', 0)], 0), Some(SheetError::BadAdvance(' ')));
    assert_eq!(
        error(8, vec![glyph(' ', 4)], 31),
        Some(SheetError::CoverageLength { expected: 32, actual: 31 })
    );
}

#[test]
fn transparent_pixels_count_as_white_paper() {
    let mut luma = Vec::new();
    luma_from_rgba(&[0, 0, 0, 0, 0, 0, 0, 255, 255, 255, 255, 255, 0, 0, 0, 128], &mut luma);
    assert_eq!(luma, [255, 0, 255, 127]);
}

fn band_and_line(width: usize, rows: usize) -> Vec<u8> {
    let line = width * 3 / 4;
    (0..width * rows * HEIGHT)
        .map(|i| match i % width {
            x if x < width / 4 => 150,
            x if x == line => 0,
            _ => 255,
        })
        .collect()
}

fn ink_in_columns(engine: &Engine, width: usize, columns: std::ops::Range<usize>) -> f32 {
    engine.target().chunks_exact(width).flat_map(|line| &line[columns.clone()]).sum()
}

#[test]
fn line_style_traces_edges_and_tone_style_keeps_shade() {
    let width = 80;
    let picture = band_and_line(width, 3);
    let mut engine = Engine::new(sheet(true));
    engine.convert(&picture, width, &line());
    assert!(ink_in_columns(&engine, width, 57..64) > 10.0, "the thin line was not kept");
    assert!(ink_in_columns(&engine, width, 14..24) > 10.0, "the band edge did not become a line");
    assert!(ink_in_columns(&engine, width, 2..10) < 0.1, "there is a line inside the band");

    engine.convert(&picture, width, &Options { style: Style::Tone, ..line() });
    assert!(ink_in_columns(&engine, width, 2..10) > 10.0, "the darkness of the band was not kept");
    assert!(ink_in_columns(&engine, width, 30..50) < 0.1, "there is ink in the white area");
}

#[test]
fn detail_adds_weaker_lines() {
    let width = 120;
    let picture: Vec<u8> = (0..width * HEIGHT * 4)
        .map(|i| 250 - if i % width % 8 == 4 { (i % width) as u8 } else { 0 })
        .collect();
    let mut engine = Engine::new(sheet(true));
    let mut ink = |detail| {
        engine.convert(&picture, width, &Options { detail, ..line() });
        engine.target().iter().sum::<f32>()
    };
    let (few, many) = (ink(0.0), ink(1.0));
    assert!(few > 1.0 && many > few * 1.8, "{few} / {many}");
}

#[test]
fn tone_settings_change_what_they_name() {
    let width = 80;
    let picture: Vec<u8> = (0..width * HEIGHT * 3)
        .map(|i| match i % width {
            0..20 => 60,
            20..40 => 180,
            60 => 200,
            _ => 255,
        })
        .collect();
    let mut engine = Engine::new(sheet(true));
    let mut ink = |options| {
        engine.convert(&picture, width, &Options { style: Style::Tone, ..options });
        [4..14, 25..34, 56..64].map(|columns| ink_in_columns(&engine, width, columns))
    };
    let standard = line();
    let [dark, pale, line] = ink(standard);

    let [darker, paler, _] = ink(Options { brightness: 1.0, ..standard });
    assert!(paler < pale * 0.7 && darker <= dark, "raising brightness does not lighten the tones");
    let [_, deeper, _] = ink(Options { brightness: -1.0, ..standard });
    assert!(deeper > pale * 1.2, "lowering brightness does not darken the tones");

    let [darker, paler, _] = ink(Options { contrast: 2.0, ..standard });
    assert!(darker / paler > dark / pale * 1.3, "contrast does not widen the difference");

    let [same_dark, _, no_line] = ink(Options { outline: 0.0, ..standard });
    assert!(no_line < line * 0.9 && same_dark == dark, "{no_line} / {line}, {same_dark} / {dark}");

    let halved = ink(Options { ink: 0.5, ..standard });
    for (half, full) in halved.into_iter().zip([dark, pale, line]) {
        assert!((half - full * 0.5).abs() < full * 1e-3, "{half} / {full}");
    }
}

#[test]
fn ramp_follows_brightness_and_contrast() {
    let mut engine = Engine::new(sheet(true));
    let mut ink = |options| {
        engine.convert(&[180; 40 * HEIGHT], 40, &Options { style: Style::Ramp, ..options });
        engine.target().iter().sum::<f32>()
    };
    let standard = ink(line());
    assert!(ink(Options { brightness: 1.0, ..line() }) < standard * 0.9);
    assert!(ink(Options { contrast: 2.0, ..line() }) < standard * 0.9);
}

#[test]
fn parts_add_up_to_the_whole_picture() {
    let options = Options { style: Style::Tone, stability: 0.3, ..line() };
    let mut whole = Engine::new(sheet(true));
    let mut parts = [0, 1, 2].map(|_| Engine::new(sheet(true)));
    for seed in [5, 5, 6] {
        let picture = noise(60 * HEIGHT * 5, seed);
        let expected = whole.convert(&picture, 60, &options);
        for (part, engine) in parts.iter_mut().enumerate() {
            let art = engine.convert_part(&picture, 60, &options, part, 3);
            for (row, (found, expected)) in art.rows().zip(expected.rows()).enumerate() {
                assert_eq!(found, if row % 3 == part { expected } else { &[] }, "{row}");
            }
        }
    }
}

#[test]
fn more_whitespace_leaves_more_paper() {
    let picture = noise(120 * HEIGHT * 3, 5);
    let mut engine = Engine::new(sheet(true));
    let marks = [-1.0, 0.0, 1.0, 7.0, 1000.0].map(|whitespace| {
        let options = Options { style: Style::Tone, ink: 0.3, whitespace, ..line() };
        engine.convert(&picture, 120, &options);
        engine.text().chars().filter(|ch| !ch.is_whitespace()).count()
    });
    let [negative, zero, standard, high, highest] = marks;
    assert!(zero >= standard && standard > high && highest == 0, "{marks:?}");
    assert_eq!(negative, zero);
}

#[test]
fn settings_out_of_range_act_like_the_nearest_end() {
    type Set = fn(&mut Options, f32);
    let picture = noise(60 * HEIGHT * 2, 5);
    let next: Vec<u8> = picture.iter().map(|value| value ^ 1).collect();
    let convert = |style, set: Set, value| {
        let mut options = Options { style, stability: 0.3, ..line() };
        set(&mut options, value);
        let mut engine = Engine::new(sheet(true));
        engine.convert(&picture, 60, &options);
        let placed = engine.convert(&next, 60, &options).placed().to_vec();
        (placed, engine.target().to_vec())
    };
    let settings: [(Set, f32, Option<f32>); 8] = [
        (|options, value| options.detail = value, 0.0, Some(1.0)),
        (|options, value| options.prune = value, 0.0, None),
        (|options, value| options.outline = value, 0.0, None),
        (|options, value| options.brightness = value, -1.0, Some(1.0)),
        (|options, value| options.contrast = value, 0.0, None),
        (|options, value| options.ink = value, 0.0, None),
        (|options, value| options.whitespace = value, 0.0, None),
        (|options, value| options.stability = value, 0.0, None),
    ];
    for style in [Style::Line, Style::Shade, Style::Tone, Style::Ramp] {
        for (i, &(set, least, most)) in settings.iter().enumerate() {
            let below = convert(style, set, least - 3.0);
            assert!(below == convert(style, set, least), "{style:?} {i}");
            if let Some(most) = most {
                let above = convert(style, set, most + 3.0);
                assert!(above == convert(style, set, most), "{style:?} {i}");
            }
            for value in [f32::INFINITY, f32::NAN] {
                convert(style, set, value);
            }
        }
    }
}

#[test]
fn invert_swaps_paper_and_ink() {
    let width = 40;
    let picture = band_and_line(width, 2);
    let negative: Vec<u8> = picture.iter().map(|value| 255 - value).collect();
    for style in [Style::Line, Style::Shade, Style::Tone, Style::Ramp] {
        let options = Options { style, ..line() };
        let mut engine = Engine::new(sheet(true));
        let expected = engine.convert(&picture, width, &options).placed().to_vec();
        let options = Options { invert: true, ..options };
        assert_eq!(engine.convert(&negative, width, &options).placed(), expected, "{style:?}");
    }
}

#[test]
fn a_picture_of_another_width_starts_over() {
    let options = Options { style: Style::Tone, stability: 100.0, ..line() };
    let mut engine = Engine::new(sheet(true));
    engine.convert(&band_and_line(80, 2), 80, &options);
    let after = engine.convert(&band_and_line(60, 2), 60, &options).placed().to_vec();
    let mut fresh = Engine::new(sheet(true));
    assert_eq!(fresh.convert(&band_and_line(60, 2), 60, &options).placed(), after);
}

/// Draws 2-pixel-wide vertical lines, given as `(left, top, length, darkness)`, on white paper.
fn upright_lines(width: usize, height: usize, lines: &[(usize, usize, usize, u8)]) -> Vec<u8> {
    let mut picture = vec![255; width * height];
    for &(left, top, length, ink) in lines {
        for y in top..top + length {
            picture[y * width + left..][..2].fill(255 - ink);
        }
    }
    picture
}

#[test]
fn crowded_lines_go_unless_they_are_long_or_clear() {
    const LENGTH: usize = 12;
    let (width, height) = (160, 80);
    let mut lines = vec![(4, 4, 70, 90), (130, 30, LENGTH, 90), (100, 30, 5, 250)];
    for row in 0..5 {
        lines.extend((0..14).map(|i| (14 + i * 5, 2 + row * 15, LENGTH, 90)));
    }
    let picture = upright_lines(width, height, &lines);
    let mut engine = Engine::new(sheet(true));
    let mut kept = |prune| {
        engine.convert(&picture, width, &Options { prune, ..line() });
        [(0..9, 70), (120..142, LENGTH), (92..110, 5), (18..76, 5 * 12 * LENGTH)]
            .map(|(columns, length)| ink_in_columns(&engine, width, columns) / length as f32)
    };
    let [long, open, clear, crowd] = kept(2.5);
    assert!(long.min(open).min(clear) > 0.3 && crowd < 0.03, "{long} {open} {clear} {crowd}");
    let [.., crowd] = kept(0.0);
    assert!(crowd > 0.3, "short lines are dropped even at 0: {crowd}");
    let [long, open, ..] = kept(7.5);
    assert!(long > 0.15 && open < 0.03, "{long} {open}");
}

#[test]
fn faint_noise_settles_without_leaving_a_trail() {
    let (width, height) = (160, 64);
    let still = upright_lines(width, height, &[(40, 0, 64, 24), (100, 0, 64, 120)]);
    let shaken = |seed| -> Vec<u8> {
        still.iter().zip(noise(still.len(), seed)).map(|(&a, b)| a - 6 + b % 7).collect()
    };
    let options = Options { stability: 0.3, ..line() };
    let mut engine = Engine::new(sheet(true));
    let mut change = |stability| {
        let options = Options { stability, ..options };
        engine.convert(&shaken(1), width, &options);
        (2..12u32).fold(0.0, |sum: f32, seed| {
            let before = engine.target().to_vec();
            engine.convert(&shaken(seed), width, &options);
            sum + before.iter().zip(engine.target()).map(|(a, b)| (a - b).abs()).sum::<f32>()
        })
    };
    let (loose, settled) = (change(0.0), change(0.3));
    assert!(settled < loose * 0.6, "{settled} {loose}");

    let moved = upright_lines(width, height, &[(60, 0, 64, 24), (120, 0, 64, 120)]);
    engine.convert(&moved, width, &options);
    for old in [30..50, 90..110] {
        assert_eq!(ink_in_columns(&engine, width, old), 0.0);
    }
    assert!(ink_in_columns(&engine, width, 50..70) > 10.0);
}

#[test]
fn a_faint_line_stays_visible_while_it_moves() {
    let (width, height) = (160, 64);
    let options = Options { stability: 0.3, ..line() };
    for step in [1, 2, 8] {
        let mut engine = Engine::new(sheet(true));
        for left in (0..10).map(|i| 40 + i * step) {
            engine.convert(&upright_lines(width, height, &[(left, 0, 64, 12)]), width, &options);
            let here = ink_in_columns(&engine, width, left - 4..left + 6);
            assert!(here > 40.0, "{step} {left} {here}");
        }
    }
}

#[test]
fn a_ramp_frame_in_between_does_not_mix_two_shapes() {
    let picture = |width, height| upright_lines(width, height, &[(40, 0, height, 12)]);
    let options = |style| Options { style, stability: 0.3, ..line() };
    let mut engine = Engine::new(sheet(true));
    engine.convert(&picture(160, 64), 160, &options(Style::Line));
    engine.convert(&picture(64, 160), 64, &options(Style::Ramp));
    engine.convert(&picture(64, 160), 64, &options(Style::Line));
    let mut fresh = Engine::new(sheet(true));
    fresh.convert(&picture(64, 160), 64, &options(Style::Line));
    assert_eq!(engine.target(), fresh.target());
}

#[test]
fn a_line_that_joins_from_two_ends_counts_as_one() {
    let (width, height) = (80, 32);
    for tilt in [-0.05, 0.05] {
        let mut picture: Vec<u8> = (0..width * height)
            .map(|i| {
                let (x, y) = ((i % width) as f32 - 40.0, (i / width) as f32);
                let bottom = 14.0 + x * tilt - (x / 20.0).powi(2) * 7.0;
                if x.abs() < 20.0 && (y - bottom).abs() < 1.0 { 165 } else { 255 }
            })
            .collect();
        for i in 0..14 {
            for y in 18..30 {
                picture[y * width + 6 + i * 5..][..2].fill(165);
            }
        }
        let mut engine = Engine::new(sheet(true));
        engine.convert(&picture, width, &line());
        let ink = engine.target()[..width * 16].iter().sum::<f32>();
        assert!(ink > 25.0, "{tilt} {ink}");
    }
}

#[test]
fn any_size_converts_twice() {
    for width in [1, 2, 3, 4, 5, 15, 16, 17, 33] {
        for rows in [1, 2, 5] {
            let mut engine = Engine::new(sheet(true));
            for style in [Style::Line, Style::Shade, Style::Tone, Style::Ramp, Style::Line] {
                let options = Options { style, stability: 0.3, ..line() };
                let art = engine.convert(&noise(width * rows * HEIGHT, 7), width, &options);
                assert_eq!(art.rows().count(), rows);
                assert!(engine.target().iter().all(|value| value.is_finite()));
            }
        }
    }
}

#[test]
fn shade_fills_the_dark_side_and_clears_the_light_side() {
    let width = 160;
    let picture = |dark: u8, light: u8| -> Vec<u8> {
        (0..width * HEIGHT * 6)
            .map(|i| if i % width < 80 { dark } else { light - (i % 7) as u8 })
            .collect()
    };
    let options = Options::default();
    let mut engine = Engine::new(sheet(true));
    let mut ink = |picture: &[u8], options: Options| {
        engine.convert(picture, width, &options);
        [8..72, 88..152].map(|columns| ink_in_columns(&engine, width, columns) / (64 * 48) as f32)
    };
    for (dark, light) in [(20, 240), (90, 170), (20, 110)] {
        let [filled, paper] = ink(&picture(dark, light), options);
        assert!(filled > 0.9 && paper < 0.01, "{dark} {light}: {filled} {paper}");
    }

    let middle = picture(120, 255);
    let with_black: Vec<u8> =
        middle.iter().enumerate().map(|(i, &v)| if i % width < 2 { 0 } else { v }).collect();
    let [standard, _] = ink(&with_black, options);
    let [brighter, _] = ink(&with_black, Options { brightness: 1.0, ..options });
    assert!(brighter < standard * 0.5, "{brighter} / {standard}");
    let [_, all_dark] = ink(&with_black, Options { brightness: -1.0, ..options });
    let [_, soft] = ink(&with_black, Options { brightness: -1.0, contrast: 0.2, ..options });
    assert!(soft != all_dark, "contrast has no effect");
}

/// The same shapes, `grain` times as large both ways. One dot of the picture covers `grain`
/// pixels.
fn tall_sheet(with_wide_space: bool, grain: usize) -> Sheet {
    let small = sheet(with_wide_space);
    let mut glyphs = Vec::new();
    let mut coverage = Vec::new();
    for (index, glyph) in small.glyphs().iter().enumerate() {
        let across = glyph.advance as usize;
        let advance = across * grain - index % grain;
        glyphs.push(Glyph { ch: glyph.ch, advance: advance as u16 });
        for y in 0..HEIGHT * grain {
            let line = &small.coverage(index)[y / grain * across..];
            coverage.extend((0..advance).map(|x| line[x / grain]));
        }
    }
    Sheet::new(HEIGHT * grain, glyphs, &coverage).unwrap()
}

#[test]
fn a_tall_sheet_reads_coarser_pictures_but_places_glyphs_by_the_pixel() {
    let engine = Engine::new(tall_sheet(true, 2));
    assert_eq!((engine.sheet().grain(), engine.sheet().dots()), (2, HEIGHT));
    let width = 75;
    let options = Options { style: Style::Tone, ..line() };
    let mut engine = engine;
    engine.convert(&noise(width * HEIGHT * 2, 3), width, &options);
    let mut odd = 0;
    for row in engine.art().rows() {
        let mut x = 0;
        for placed in row {
            assert_eq!(placed.x, x);
            odd += x % 2;
            x += engine.sheet().glyphs()[placed.glyph as usize].advance as u32;
        }
        assert!(x > 130 && x <= 150, "{x}");
    }
    assert!(odd > 0);
}

#[test]
fn scores_match_the_plain_sum() {
    for sheet in [sheet(true), tall_sheet(true, 2), tall_sheet(true, 3)] {
        let (width, grain) = (40, sheet.grain());
        let mut engine = Engine::new(sheet);
        let options = Options { style: Style::Tone, ..line() };
        engine.convert(&noise(width * HEIGHT, 9), width, &options);
        let sheet = engine.sheet();
        for x in 0..width * grain {
            for (glyph, score) in engine.candidates(0, x, 99) {
                let shape = &sheet.glyphs()[glyph as usize];
                let advance = shape.advance as usize;
                let across = advance.div_ceil(grain);
                let mut dots = vec![0.0; across * HEIGHT];
                let blurred = blurred(sheet.coverage(glyph as usize), advance);
                for (i, value) in blurred.iter().enumerate() {
                    dots[i / advance / grain * across + i % advance / grain] += value;
                }
                let area = (grain * grain) as f32;
                let share = (x % grain) as f32 / grain as f32;
                let mut plain = if shape.ch.is_whitespace() { 0.0 } else { -PER_MARK };
                for (i, ink) in dots.iter().map(|ink| ink / area).enumerate() {
                    let line = &engine.target()[i / across * width..][..width];
                    let at = |x: usize| line.get(x + i % across).copied().unwrap_or(0.0);
                    let target = at(x / grain) * (1.0 - share) + at(x / grain + 1) * share;
                    plain += ink * (2.0 * target - ink) * area;
                }
                assert!((score - plain).abs() < 0.1, "{:?} {x}: {score} / {plain}", shape.ch);
            }
        }
    }
}

#[test]
fn frames_do_not_depend_on_the_ones_before() {
    let (width, rows) = (90, 3);
    let mut pictures: Vec<Vec<u8>> = vec![noise(width * HEIGHT * rows, 1)];
    for step in 0..24 {
        let mut next = pictures[step].clone();
        let fresh = noise(next.len(), step as u32 + 2);
        let (left, across) = (step * 37 % width, 1 + step * 5 % 20);
        for (i, value) in next.iter_mut().enumerate() {
            if (left..left + across).contains(&(i % width)) && i / width / HEIGHT != step % 4 {
                *value = fresh[i];
            }
        }
        pictures.push(next);
    }
    for style in [Style::Line, Style::Shade, Style::Tone] {
        for grain in 1..=3 {
            let mut engine = Engine::new(tall_sheet(true, grain));
            for (frame, picture) in pictures.iter().enumerate() {
                let whitespace = if frame > 20 { 2.0 } else { 1.0 };
                let options = Options { style, whitespace, ..line() };
                if frame % 7 == 3 {
                    engine.convert(picture, width, &options);
                    engine.convert(picture, width, &Options { style: Style::Ramp, ..options });
                }
                let placed = engine.convert(picture, width, &options).placed().to_vec();
                let mut fresh = Engine::new(tall_sheet(true, grain));
                assert_eq!(fresh.convert(picture, width, &options).placed(), placed, "{frame}");
            }
        }
    }
}

fn reached_and_highest(engine: &Engine, width: usize) -> (f32, f32) {
    let placed = engine.art().placed();
    let width = width * engine.sheet().grain();
    let mut reached = 0.0;
    let mut best = vec![f32::NEG_INFINITY; width + 1];
    best[0] = 0.0;
    for x in 0..width {
        for (glyph, score) in engine.candidates(0, x, usize::MAX) {
            let end = x + engine.sheet().glyphs()[glyph as usize].advance as usize;
            best[end] = best[end].max(best[x] + score);
            if placed.contains(&Placed { glyph, x: x as u32 }) {
                reached += score;
            }
        }
    }
    (reached, best.into_iter().fold(0.0, f32::max))
}

#[test]
fn few_glyphs_reach_the_best_total() {
    let width = 60;
    for grain in 1..=3 {
        let mut engine = Engine::new(tall_sheet(false, grain));
        for (seed, marks) in (1..=20).flat_map(|seed| [(seed, 3), (seed, 60)]) {
            let mut picture = vec![255; width * HEIGHT];
            for pair in noise(marks * 2, seed).chunks(2) {
                let (x, y) = (pair[0] as usize * 7 % width, pair[1] as usize % HEIGHT);
                picture[y * width + x] = 0;
            }
            for style in [Style::Tone, Style::Shade] {
                engine.convert(&picture, width, &Options { style, ..line() });
                let (reached, highest) = reached_and_highest(&engine, width);
                assert!((reached - highest).abs() < 0.1, "{grain} {seed}: {reached} / {highest}");
            }
        }
    }
}

#[test]
fn skipping_positions_hardly_loses_points() {
    let mut random = noise(4000, 11).into_iter().map(usize::from);
    let mut below = |limit: usize| random.next().unwrap() * 7919 % 256 * limit / 256;
    let mut glyphs = vec![Glyph { ch: '\u{3000}', advance: 16 }];
    let mut coverage = vec![0; 256];
    for i in 0..160 {
        let advance = [5, 8, 11, 16, 16][below(5)];
        let (left, top) = (below(advance), below(16));
        let (right, bottom) = (left + below(advance) + 1, top + below(16) + 1);
        glyphs.push(Glyph { ch: char::from_u32(0x4e00 + i).unwrap(), advance: advance as u16 });
        coverage.extend((0..advance * 16).map(|i| {
            let inside =
                (left..right).contains(&(i % advance)) && (top..bottom).contains(&(i / advance));
            if inside { 255 } else { 0 }
        }));
    }
    let mut engine = Engine::new(Sheet::new(16, glyphs, &coverage).unwrap());
    let (width, mut reached, mut highest) = (60, 0.0, 0.0);
    for seed in 1..=12 {
        let picture = noise(width * HEIGHT, seed);
        let options = Options { style: Style::Tone, ..line() };
        engine.convert(&picture, width, &options);
        let (points, most) = reached_and_highest(&engine, width);
        reached += points;
        highest += most;
    }
    assert!(reached > highest * 0.97 && reached <= highest + 0.1, "{reached} / {highest}");
}

#[test]
fn shade_picks_up_faint_marks_as_detail_grows() {
    let width = 80;
    let picture: Vec<u8> = (0..width * HEIGHT * 6)
        .map(|i| match i % width {
            0..8 => 0,
            x if x % 8 == 4 => 130,
            _ => 230,
        })
        .collect();
    let mut engine = Engine::new(sheet(true));
    let mut ink = |detail| {
        engine.convert(&picture, width, &Options { detail, ..Options::default() });
        ink_in_columns(&engine, width, 16..72)
    };
    let (few, many) = (ink(0.0), ink(1.0));
    assert!(many > few + 50.0, "{few} / {many}");
}

#[test]
fn shade_follows_a_scene_whose_range_changes() {
    let width = 160;
    let scene = |[dark, bright]: [u8; 2]| -> Vec<u8> {
        (0..width * HEIGHT * 6).map(|i| if i % width < 80 { dark } else { bright }).collect()
    };
    let options = Options { stability: 0.3, ..Options::default() };
    for (before, after) in [([10, 250], [10, 90]), ([10, 250], [170, 250])] {
        let mut engine = Engine::new(sheet(true));
        engine.convert(&scene(before), width, &options);
        engine.convert(&scene(after), width, &options);
        let mut fresh = Engine::new(sheet(true));
        fresh.convert(&scene(after), width, &options);
        assert_eq!(engine.target(), fresh.target());
    }
}

#[test]
fn candidates_follow_the_last_picture_in_every_row_and_style() {
    let width = 40;
    let mut engine = Engine::new(sheet(true));
    engine.convert(&[0; 40 * HEIGHT * 4], width, &line());
    engine.convert(&band_and_line(width, 2), width, &Options { style: Style::Ramp, ..line() });
    assert_ne!(engine.candidates(0, 24, 9), engine.candidates(1, 24, 9));
    for style in [Style::Ramp, Style::Tone] {
        for (level, expected) in [(0, '■'), (255, '\u{3000}')] {
            let options = Options { style, ..line() };
            let picture: Vec<u8> = (0..width * HEIGHT * 4)
                .map(|i| if i % width < 30 { level } else { 255 - level })
                .collect();
            engine.convert_part(&picture, width, &options, 1, 2);
            for row in 0..4 {
                let glyph = engine.candidates(row, 8, 1)[0].0;
                assert_eq!(engine.sheet().glyphs()[glyph as usize].ch, expected, "{style:?} {row}");
            }
        }
    }
}

#[test]
fn shade_fills_dark_areas_even_with_a_faint_glyph_alone() {
    let glyphs = vec![Glyph { ch: ' ', advance: 8 }, Glyph { ch: '.', advance: 8 }];
    let mut coverage = vec![0; 8 * HEIGHT * 2];
    [27, 28, 35, 36].iter().for_each(|dot| coverage[8 * HEIGHT + dot] = 255);
    let mut engine = Engine::new(Sheet::new(HEIGHT, glyphs, &coverage).unwrap());
    let width = 80;
    let picture: Vec<u8> =
        (0..width * HEIGHT * 4).map(|i| if i % width < 40 { 20 } else { 240 }).collect();
    engine.convert(&picture, width, &Options::default());
    for line in engine.text().lines() {
        assert_eq!(line.trim_end(), ".....");
    }
}
