// Measures the speed of the wasm build in Node.js. Unchanged areas are reused, so the picture scrolls sideways.
// Usage: node tools/bench-wasm.mjs <wasm file> <path to the canvas package> <rows> <image>...
import { readFile } from "node:fs/promises";
import { createRequire } from "node:module";
import { AaEngine, sheetFromFont } from "../web/engine.js";

const [wasmPath, canvasPath, rowsText, ...images] = process.argv.slice(2);
const { createCanvas, loadImage, GlobalFonts } = createRequire(import.meta.url)(canvasPath);
const root = new URL("..", import.meta.url).pathname;
GlobalFonts.registerFromPath(`${root}/fonts/aa-lattice-gothic.ttf`, "AA");
const chars = [...(await readFile(`${root}/fonts/glyphs.txt`, "utf8"))].filter((ch) => ch !== "\n");
const sheet = sheetFromFont(createCanvas(1, 1).getContext("2d"), "16px AA", 16, chars);
const { instance } = await WebAssembly.instantiate(await readFile(wasmPath), {});
const median = (values) => values.toSorted((a, b) => a - b)[values.length >> 1];

for (const path of images) {
  const started = performance.now();
  const engine = AaEngine.create(instance, sheet);
  const ready = performance.now() - started;
  const image = await loadImage(path);
  const height = Number(rowsText) * engine.dots;
  const width = Math.round((height * image.width) / image.height);
  const context = createCanvas(width, height).getContext("2d");
  const frames = Array.from({ length: 40 }, (_, i) => {
    context.drawImage(image, -i, 0, width + 40, height);
    return context.getImageData(0, 0, width, height).data;
  });
  const row = [path.split("/").at(-1), `${width}x${height}`, `setup ${ready.toFixed(1)}ms`];
  for (const style of ["shade", "line", "tone", "ramp"]) {
    const copies = [];
    const converts = [];
    let count = 0;
    for (const [i, pixels] of frames.entries()) {
      const a = performance.now();
      engine.input(width, height).set(pixels);
      const b = performance.now();
      count = engine.convert({ style }).placed.length / 2;
      const c = performance.now();
      if (i >= 10) copies.push(b - a), converts.push(c - b);
    }
    row.push(`${style} ${median(converts).toFixed(1)}ms (copy ${median(copies).toFixed(2)}ms, ${count} characters)`);
  }
  engine.free();
  console.log(row.join(" | "));
}
