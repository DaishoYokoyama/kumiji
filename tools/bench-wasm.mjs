// wasm版の速さをNode.jsで測る。変わらない所の計算は使い回されるので、絵を少しずつ横に流して測る。
// 使い方: node tools/bench-wasm.mjs wasmファイル canvasパッケージの場所 行数 画像...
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
  const row = [path.split("/").at(-1), `${width}x${height}`, `準備 ${ready.toFixed(1)}`];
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
    row.push(`${style} ${median(converts).toFixed(1)}ms（コピー ${median(copies).toFixed(2)}ms、${count}文字）`);
  }
  engine.free();
  console.log(row.join(" | "));
}
