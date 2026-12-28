# How it works

| Brightness only | kumiji |
|---|---|
| <img src="crow-ramp.png" width="400" alt="ASCII art that picks each character by the brightness of its cell"> | <img src="crow.png" width="400" alt="ASCII art made with kumiji"> |

Most converters cut the picture into a grid and pick one character per cell. kumiji looks at the shapes of the characters and optimizes each row as a whole, mixing characters of different widths. The varying widths of characters like `／`, `i` and `｀` let it put lines where they belong.

## Steps

1. **Prepare the target.** Extract shade, lines or tone from the picture, depending on the style.
2. **Reduce each glyph to 24 numbers.** In the manner of principal component analysis, every glyph becomes a weighted sum of 24 basis images, so comparing a glyph with the picture is a dot product of 24 numbers. This is done once, when the engine is created.
3. **Solve each row.** The score of a character is how much it reduces the difference from the picture. Dynamic programming finds the sequence with the highest total. Characters can start at any pixel.
4. **Reduce flicker.** With `stability`, a character that stays where it was in the previous frame gets a bonus, solved together with step 3.

For speed, kumiji works at half the resolution of the font, skips unpromising positions, and reuses the previous frame where nothing changed. The 24-number reduction and the skipping are approximations. Compared with an exhaustive search at the same resolution without them, kumiji reaches 93 to 99% of the best score (line art and paintings at 24 rows, measured with `crates/cli/examples/optimality.rs`).

In step 3, each position depends on the answers before it, so kumiji uses CPU SIMD instead of the GPU. Rows are independent and can be split across threads.

## Speed

Median time to choose the characters, in milliseconds, on an Apple M5 with Node.js 24 and one thread. The whole picture scrolls sideways during the measurement. Pictures with a still background are faster, because the previous frame can be reused.

| Picture | 24 rows, shade | 24 rows, line | 24 rows, tone | 40 rows, shade | 40 rows, line | 40 rows, tone |
|---|---:|---:|---:|---:|---:|---:|
| Line art (square) | 0.6 | 0.7 | 0.7 | 1.5 | 1.5 | 1.6 |
| Crow painting (square) | 0.5 | 1.0 | 1.2 | 1.4 | 2.9 | 3.7 |
| Great Wave (3:2) | 1.4 | 1.9 | 2.4 | 3.5 | 4.7 | 6.5 |

To measure it yourself, build with `node tools/build.mjs`, then run the commands below. The first one needs [@napi-rs/canvas](https://www.npmjs.com/package/@napi-rs/canvas).

```sh
node tools/bench-wasm.mjs web/kumiji.wasm <path to @napi-rs/canvas> 40 web/crow.jpg
cargo run --release -p kumiji-cli --example measure -- 40 web/crow.jpg
```

## Compared with other libraries

| | Matches character shapes | Mixes character widths | Converts a live canvas every frame |
|---|---|---|---|
| Three.js AsciiEffect | × | × | ○ |
| [chafa-wasm](https://github.com/hectorm/chafa-wasm) | ○ | × | △ (21 frames per second, as measured by ascii-fx) |
| [ascii-fx](https://github.com/Amir-Abushanab/ascii-fx) | ○ | × | ○ |
| [libaaa](https://github.com/Ecspoo/libaaa) | ○ | ○ | △ (video on the command line only) |
| kumiji | ○ | ○ | ○ |

○ yes, △ partly, × no. Checked against each repository's code or README on December 26, 2026. If monospaced output is enough, ascii-fx is a good choice: it runs on the GPU and supports color. If you need color, or want to use it from Python or C, try libaaa.

## Research

- Xu et al., "Structure-based ASCII Art" (2010)
- Xu et al., "Texture-Aware ASCII Art Synthesis with Proportional Fonts" (2015)
- Chung and Kwon, "Fast Text Placement Scheme for ASCII Art Synthesis" (2022)
- Alex Harri, "ASCII characters are not pixels" (2026)

The 2010 paper has a US patent, US8457348. It covers comparing the cells of a picture with characters using log-polar histograms. kumiji does not use log-polar histograms. The patent expired on June 4, 2025 because its maintenance fee was not paid ([USPTO Official Gazette, week 30 of 2025](https://www.uspto.gov/web/offices/com/sol/og/2025/week30/TOC.htm#ref3)).
