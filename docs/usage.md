# Usage

Building requires Rust 1.88 or later.

## Command line

```sh
cargo run --release -p kumiji-cli -- web/crow.jpg --rows 60 --png out.png
```

Pick a style with `--style`.

| Style | What it draws |
|---|---|
| `shade` (default) | Fills dark areas and leaves light areas blank |
| `line` | Outlines and thin lines |
| `tone` | Brightness itself, plus lines |
| `ramp` | Only the brightness of each cell, for comparison |

Add `--invert` when showing the result on a dark background.

## Browser

You also need Node.js. Build the demo, then open the URL that `http-server` prints.

```sh
rustup target add wasm32-unknown-unknown   # first time only
node tools/build.mjs
npx http-server web
```

kumiji is not on npm. Copy `engine.js`, `pool.js` and `worker.js` from `web/`, along with the built `kumiji.wasm`, into your site. When you publish them, include `licenses.txt`. The bundled font also needs `IPA_Font_License_Agreement_v1.0.txt` and a link to [how to go back to the original font](../fonts/README.md).

### Render a canvas as text

A complete page. It also needs `aa-lattice-gothic.woff2` and `glyphs.txt` from `web/`. Replace `draw` with your own drawing.

```html
<!DOCTYPE html>
<canvas id="screen"></canvas>
<script type="module">
import { AaEngine, sheetFromFont } from "./engine.js";

const face = new FontFace("AA Lattice Gothic", "url(./aa-lattice-gothic.woff2)");
document.fonts.add(await face.load());
const font = "16px 'AA Lattice Gothic'";
const glyphs = await (await fetch("./glyphs.txt")).text();
const chars = new Set(glyphs.replaceAll("\n", ""));
const sheet = sheetFromFont(document.createElement("canvas").getContext("2d"), font, 16, chars);
const { instance } = await WebAssembly.instantiateStreaming(fetch("./kumiji.wasm"));
const engine = AaEngine.create(instance, sheet);

const height = 30 * engine.dots; // 30 rows
const width = height * 2;
const scene = new OffscreenCanvas(width, height).getContext("2d", { willReadFrequently: true });
const screen = document.getElementById("screen").getContext("2d");
screen.canvas.width = width * engine.grain;
screen.canvas.height = 30 * 16;
screen.font = font;
screen.fontKerning = "none";

function draw(scene, time) {
  scene.clearRect(0, 0, width, height);
  scene.beginPath();
  scene.arc(width / 2 + Math.sin(time / 900) * width / 4, height / 2, height / 3, 0, Math.PI * 2);
  scene.fill();
}

function frame(time) {
  draw(scene, time); // your own drawing, on a small offscreen canvas
  engine.input(width, height).set(scene.getImageData(0, 0, width, height).data);
  const lines = engine.lines(engine.convert({ stability: 0.3 }));

  screen.clearRect(0, 0, screen.canvas.width, screen.canvas.height);
  lines.forEach((line, row) => screen.fillText(line, 0, row * 16 + sheet.baseline));
  requestAnimationFrame(frame);
}
requestAnimationFrame(frame);
</script>
```

For a WebGL canvas, including three.js, render inside `draw` and copy the result in the same call. Otherwise the canvas may already be blank.

```js
function draw(scene, time) {
  renderer.render(world, camera);
  scene.drawImage(renderer.domElement, 0, 0, width, height);
}
```

Dark areas become dense characters. For light text on a dark page, pass `invert: true` to `convert` and set `screen.fillStyle` to a light color.

### Use workers

For video or large pictures, use `AaPool`, which splits the rows across workers.

```js
import { sheetFromFont } from "./engine.js";
import { AaPool } from "./pool.js";

const letters = document.createElement("canvas").getContext("2d");
// chars: the characters to use, including a space
const sheet = sheetFromFont(letters, "16px MyFont", 16, chars);
const wasm = await (await fetch("./kumiji.wasm")).arrayBuffer();
const spawn = () => new Worker(new URL("./worker.js", import.meta.url), { type: "module" });
const pool = await AaPool.create({ wasm, sheet, spawn });

// The height of context must be rows × pool.dots
const { data } = context.getImageData(0, 0, width, height);
const { lines } = await pool.convert(data, width, height, { stability: 0.3 });
```

For a `<video>`, first scale it down onto a 2D canvas with `drawImage`.

## Rust

kumiji is not on crates.io. Point `Cargo.toml` at this repository.

```toml
[dependencies]
kumiji = { git = "https://github.com/DaishoYokoyama/kumiji" }
```

```rust
use kumiji::{Engine, Options};

let mut engine = Engine::new(sheet);
// luma: the brightness of each pixel. The height must be rows × engine.sheet().dots()
engine.convert(&luma, width, &Options::default());
println!("{}", engine.text());
```

Create `sheet` with `Sheet::new`. For an example that uses the bundled font, see the `sheet` function in `crates/cli/src/lib.rs`.

## Tuning

The names are the same in JavaScript and Rust. On the command line, pass them as `--detail 0.5` (all except `stability`). You can try them with the sliders in the demo and take the values with "Copy settings".

| Name | Default | Higher values | Styles |
|---|---:|---|---|
| `detail` | 0.5 | Pick up finer patterns and weaker lines (0 to 1) | all but `ramp` |
| `prune` | 1 | Drop more short lines; 0 keeps them all | `line`, `tone` |
| `ink` | 1 | Choose denser characters | all |
| `whitespace` | 1 | Leave more blank space | all but `ramp` |
| `outline` | 1 | Darken the lines drawn on top | `tone` |
| `brightness` | 0 | Lighten the picture (-1 to 1) | all but `line` |
| `contrast` | 1 | Widen the gap between light and dark | all but `line` |
| `stability` | 0 | Keep the characters of the previous frame; start at 0.3 for moving pictures | all but `ramp` |

## Limitations

- Small faces. Eyes and mouths smaller than one character (16px square) can't be drawn.
- With `shade`, things that differ in color but not in brightness blend into the background.
- With `line`, faint outlines surrounded by fur or leaves tend to disappear, while wood grain and stripes stay. For low-contrast photos, use `shade`.
- With `stability`, very faint moving lines may disappear.
- Text pasted into a message board will be misaligned, because the bundled font's character widths differ from those of MS PGothic.
