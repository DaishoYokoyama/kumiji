# 使い方

ビルドにはRust 1.88以上が要ります。

## コマンド

```sh
cargo run --release -p kumiji-cli -- web/astronaut.jpg --rows 60 --png 出力.png
```

`--style` で描き方を選びます。

| 描き方 | 写すもの |
|---|---|
| `shade`（影。標準） | 暗い所を塗り、明るい所を残す |
| `line`（線） | 輪郭と細い線 |
| `tone`（濃淡） | 明るさそのものと線 |
| `ramp` | マスごとの明るさだけ（比較用） |

暗い背景に表示するなら `--invert` を付けます。

## ブラウザ

Node.jsも使います。次でビルドし、`http-server` が表示するURLを開くとデモが動きます。

```sh
rustup target add wasm32-unknown-unknown   # 初回だけ
node tools/build.mjs
npx http-server web
```

npmには出していないので、`web/` の `engine.js`、`pool.js`、`worker.js` と、ビルドしてできる `kumiji.wasm` を自分のページに置きます。

動画では、行を複数のワーカーで分担する `AaPool` を使います。

```js
import { sheetFromFont } from "./engine.js";
import { AaPool } from "./pool.js";

const letters = document.createElement("canvas").getContext("2d");
// chars は使う文字の列。スペースを含める
const sheet = sheetFromFont(letters, "16px MyFont", 16, chars);
const wasm = await (await fetch("./kumiji.wasm")).arrayBuffer();
const spawn = () => new Worker(new URL("./worker.js", import.meta.url), { type: "module" });
const pool = await AaPool.create({ wasm, sheet, spawn });

// context の高さは「行数 × pool.dots」にする
const { data } = context.getImageData(0, 0, width, height);
const { lines } = await pool.convert(data, width, height, { stability: 0.3 });
```

ワーカーが要らなければ `AaEngine` を直接使います。`sheet` と `data` は上と同じで、高さは「行数 × `engine.dots`」にします。

```js
import { AaEngine } from "./engine.js";

const { instance } = await WebAssembly.instantiateStreaming(fetch("./kumiji.wasm"));
const engine = AaEngine.create(instance, sheet);
engine.input(width, height).set(data);
const lines = engine.lines(engine.convert({ stability: 0.3 }));
```

WebGLのcanvasや `<video>` は、2Dのcanvasに `drawImage` で縮めてから渡します。

## Rust

crates.ioには出していないので、`Cargo.toml` でこのリポジトリを指定します。

```toml
[dependencies]
kumiji = { git = "https://github.com/DaishoYokoyama/kumiji" }
```

```rust
use kumiji::{Engine, Options};

let mut engine = Engine::new(sheet);
// luma は画素の明るさの列。高さは「行数 × engine.sheet().dots()」にする
engine.convert(&luma, width, &Options::default());
println!("{}", engine.text());
```

`sheet` は `Sheet::new` で作ります。同梱のフォントから作る例は、`crates/cli/src/lib.rs` の `sheet` 関数にあります。

## 見た目の調整

名前はJavaScriptとRustで同じです。コマンドでは `--detail 0.5` のように渡します（`stability` を除く）。デモのつまみで試し、「設定をコピー」で持ち出せます。

| 名前 | 標準 | 大きくすると | 効く描き方 |
|---|---:|---|---|
| `detail` | 0.5 | 細かい模様や弱い線も拾う（0〜1） | `ramp` 以外 |
| `prune` | 1 | 短い線を落とす。0なら落とさない | `line`、`tone` |
| `ink` | 1 | 画数の多い文字を選ぶ | すべて |
| `whitespace` | 1 | 余白が増える | `ramp` 以外 |
| `outline` | 1 | 重ねる線が濃くなる | `tone` |
| `brightness` | 0 | 絵が明るくなる（-1〜1） | `line` 以外 |
| `contrast` | 1 | 明暗の差が広がる | `line` 以外 |
| `stability` | 0 | 前のフレームの文字を保つ。動く絵では0.3から試す | `ramp` 以外 |

## 苦手な絵

- 小さい顔。文字1つ（16px角）より細かい目や口は写せません。
- `shade` では、色だけが違い、明るさの近いもの。背景に溶けます。
- `line` では、毛並みや木の葉に囲まれた淡い輪郭は消えやすく、木目や縞は残ります。明暗の差が小さい写真には `shade` が向きます。
- `stability` を使うと、動くごく淡い線が消えることがあります。
- 文字をコピーして掲示板に貼るとずれます。同梱のフォントは、MS Pゴシックと送り幅が違います。
