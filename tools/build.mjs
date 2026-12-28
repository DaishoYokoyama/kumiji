// Builds the demo. Usage: node tools/build.mjs [--single out.html]
//
// Puts the wasm and the font in web/. With --single, also writes one HTML file with everything embedded.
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
const fontLicense = "IPA_Font_License_Agreement_v1.0.txt";
for (const name of ["aa-lattice-gothic.woff2", "glyphs.txt", fontLicense]) {
  await copyFile(`${root}fonts/${name}`, `${root}web/${name}`);
}

const single = process.argv.indexOf("--single");
if (single > 0) {
  const output = process.argv[single + 1];
  const read = (name, encoding) => readFile(`${root}web/${name}`, encoding);
  const files = ["kumiji.wasm", "aa-lattice-gothic.woff2", "glyphs.txt"];
  const contents = await Promise.all(files.map((name) => read(name, "base64")));
  const embedded = Object.fromEntries(files.map((name, i) => [`./${name}`, contents[i]]));
  const strip = (code) => code.replaceAll(/^import .*\n/gm, "").replaceAll(/^export /gm, "");
  const scope = async (name, names) => {
    const code = strip(await read(name, "utf8"));
    return `const ${names} = (() => {\n${code}\nreturn ${names.replace(/^\w+$/, "{ mona, solid, picture, movie }")};\n})();`;
  };
  const parts = await Promise.all(["engine.js", "pool.js", "worker.js"].map((name) => read(name, "utf8")));
  const worker = `const spawn = () => new Worker(URL.createObjectURL(new Blob([${JSON.stringify(strip(parts.join("\n")))}], { type: "text/javascript" })));`;
  const demo = strip(await read("demo.js", "utf8"))
    .replace(/async function bytes[^]*?\n}\n/, "const bytes = async (path) => Uint8Array.from(atob(embedded[path]), (c) => c.charCodeAt(0)).buffer;\n")
    .replace(/const spawn = .*/, () => worker)
    .replace(/const paintingUrl = .*/, `const paintingUrl = "data:image/jpeg;base64,${await read("crow.jpg", "base64")}";`);
  const script = [
    `const embedded = ${JSON.stringify(embedded)};`,
    await scope("engine.js", "{ AaEngine, DEFAULTS, sheetFromFont, toLines }"),
    await scope("pool.js", "{ AaPool, Race }"),
    await scope("scenes.js", "scenes"),
    demo,
  ].join("\n");
  let page = (await read("index.html", "utf8")).replace(
    '<script type="module" src="./demo.js"></script>',
    () => `<script type="module">\n${script}</script>`,
  );
  for (const name of [fontLicense, "licenses.txt"]) {
    const url = `data:text/plain;base64,${await read(name, "base64")}`;
    page = page.replace(`href="./${name}"`, `href="${url}" download="${name}"`);
  }
  await mkdir(dirname(output), { recursive: true });
  await writeFile(output, page);
  console.log(`${output} ${(page.length / 1024).toFixed(0)}KB`);
}
