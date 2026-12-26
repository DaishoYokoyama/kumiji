// デモをビルドする。使い方: node tools/build.mjs [--single 出力.html]
//
// ふつうは web/ にwasmとフォントを置く。--single を付けると、全部を1つのHTMLに埋め込んだものも作る。
import { execFileSync } from "node:child_process";
import { copyFile, mkdir, readFile, writeFile } from "node:fs/promises";
import { dirname } from "node:path";
import { fileURLToPath } from "node:url";

const root = fileURLToPath(new URL("..", import.meta.url));
execFileSync("cargo", ["build", "--release", "-p", "kumiji-wasm", "--target", "wasm32-unknown-unknown"], {
  cwd: root,
  stdio: "inherit",
  env: { ...process.env, CARGO_TARGET_DIR: `${root}target` },
});
await copyFile(`${root}target/wasm32-unknown-unknown/release/kumiji_wasm.wasm`, `${root}web/kumiji.wasm`);
for (const name of ["aa-lattice-gothic.woff2", "glyphs.txt"]) {
  await copyFile(`${root}fonts/${name}`, `${root}web/${name}`);
}

const single = process.argv.indexOf("--single");
if (single > 0) {
  const output = process.argv[single + 1];
  const read = (name, encoding) => readFile(`${root}web/${name}`, encoding);
  const files = ["kumiji.wasm", "aa-lattice-gothic.woff2", "glyphs.txt"];
  const contents = await Promise.all(files.map((name) => read(name, "base64")));
  const embedded = Object.fromEntries(files.map((name, i) => [`./${name}`, contents[i]]));
  const scope = async (name, names) => {
    const code = (await read(name, "utf8")).replaceAll(/^export /gm, "");
    return `const ${names} = (() => {\n${code}\nreturn ${names.replace(/^\w+$/, "{ cat, solid, picture, movie }")};\n})();`;
  };
  const demo = (await read("demo.js", "utf8"))
    .replaceAll(/^import .*\n/gm, "")
    .replace(/async function bytes[^]*?\n}\n/, "const bytes = async (path) => Uint8Array.from(atob(embedded[path]), (c) => c.charCodeAt(0)).buffer;\n")
    .replace(/const photoUrl = .*/, `const photoUrl = "data:image/jpeg;base64,${await read("astronaut.jpg", "base64")}";`);
  const script = [
    `const embedded = ${JSON.stringify(embedded)};`,
    await scope("engine.js", "{ AaEngine, DEFAULTS, sheetFromFont }"),
    await scope("scenes.js", "scenes"),
    demo,
  ].join("\n");
  const page = (await read("index.html", "utf8")).replace(
    '<script type="module" src="./demo.js"></script>',
    () => `<script type="module">\n${script}</script>`,
  );
  await mkdir(dirname(output), { recursive: true });
  await writeFile(output, page);
  console.log(`${output} ${(page.length / 1024).toFixed(0)}KB`);
}
