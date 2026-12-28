<p align="center">
  <a href="https://daishoyokoyama.github.io/kumiji/"><img src="docs/hero.gif" width="100%" alt="Hokusai's Great Wave drawn entirely in text. It swells and ebbs like ink on paper"></a>
</p>

<h1 align="center">kumiji</h1>

<p align="center">Pictures, set in type.</p>

<p align="center">
  <a href="https://daishoyokoyama.github.io/kumiji/">Demo</a> · <a href="docs/usage.md">Docs</a> · <a href="docs/how-it-works.md">How it works</a>
</p>

<br>

## Introduction

Images, video, a live canvas. Japanese ASCII art, every frame.

kumiji matches the shapes of characters, not just their brightness, and optimizes each line as a whole, mixing characters of different widths. Written in Rust. Runs in the browser as WebAssembly.

<p align="center">
  <img src="web/crow.jpg" width="49%" alt="Ink painting of a crow on a branch in front of the moon, by Kawanabe Kyōsai">
  <img src="docs/crow.png" width="49%" alt="The same painting as 90 rows of ASCII art">
</p>

## Usage

Render a canvas as text:

```js
function frame(time) {
  draw(scene, time); // your own drawing, on a small offscreen canvas
  engine.input(width, height).set(scene.getImageData(0, 0, width, height).data);
  const lines = engine.lines(engine.convert({ stability: 0.3 }));

  screen.clearRect(0, 0, screen.canvas.width, screen.canvas.height);
  lines.forEach((line, row) => screen.fillText(line, 0, row * 16 + sheet.baseline));
  requestAnimationFrame(frame);
}
requestAnimationFrame(frame);
```

With three.js or any WebGL canvas, `draw` renders the scene, then copies it over with `scene.drawImage(renderer.domElement, 0, 0, width, height)`.

Command line, with Rust 1.88 or later:

```sh
cargo run --release -p kumiji-cli -- web/crow.jpg --rows 60
```

Rust:

```rust
let mut engine = Engine::new(sheet);
engine.convert(&luma, width, &Options::default());
println!("{}", engine.text());
```

Setup and options are in the [docs](docs/usage.md).

## License

[MIT](LICENSE-MIT) or [Apache-2.0](LICENSE-APACHE). The font is under the [IPA Font License](fonts/README.md). The wave is Hokusai's [*Under the Wave off Kanagawa*](https://www.metmuseum.org/art/collection/search/45434) and the crow is Kawanabe Kyōsai's [*Crow and the Moon*](https://www.metmuseum.org/art/collection/search/54631), both public domain images from The Met.

The demo also draws Mona, an ASCII art character from Japanese message boards whose author is unknown. The licenses above grant no rights in the character itself. If you hold rights in it and want it removed, please open an issue.
