# kumiji

画像や動画、動いているcanvasを、日本のアスキーアート（AA）に変えるエンジンです。幅の違う文字を組み合わせて、絵の線や影を写します。Rustで書き、ブラウザではWebAssemblyで動きます。

[デモをブラウザで開く](https://daishoyokoyama.github.io/kumiji/)（手元の画像や動画も試せます。ファイルはどこにも送りません）

![左が動く線画、右が毎フレーム変換したAA](docs/cat.gif)

| 元の写真 | 変換したAA |
|---|---|
| <img src="web/astronaut.jpg" width="400" alt="宇宙飛行士の写真"> | <img src="docs/astronaut.png" width="400" alt="写真を変換した40行のAA"> |

- **コマンド:** 画像を変換し、文字で出力します。PNGにも書き出せます。
- **ブラウザ:** canvas、`<video>`、WebGLの絵を毎フレーム変換します。
- **Rust:** 画素の明るさの列を渡すと、文字の並びを返します。

## ほかと違うところ

よくある変換は、絵を同じ大きさのマスに切り、マスごとに文字を選びます。このエンジンは、**幅の違う文字を1行ぶん並べる組み合わせ全体**を1つの最適化問題として毎フレーム解きます。日本のAAのように、`／` や `i` や `｀` の幅の違いを使って線の位置を合わせられます。

| | 文字の形を見る | 幅の違う文字を並べる | 動いているcanvasを毎フレーム変換 |
|---|---|---|---|
| Three.js の AsciiEffect | × | × | ○ |
| [chafa-wasm](https://github.com/hectorm/chafa-wasm) | ○ | × | △（ascii-fxの計測で毎秒21フレーム） |
| [ascii-fx](https://github.com/Amir-Abushanab/ascii-fx) | ○ | ×（マスの中央に置く） | ○（WebGPU。なければワーカーとWebGL2） |
| [libaaa](https://github.com/Ecspoo/libaaa) | ○ | ○ | △（コマンドで動画に対応。ブラウザは静止画とGIFなど） |
| このエンジン | ○ | ○ | ○ |

2026年12月26日に、各リポジトリのコードかREADMEを読んで確かめました。ほかのライブラリの速さは、このリポジトリでは測っていません。

- 等幅のマスで足りるなら、ascii-fxのほうが向いています。GPUで動き、色も付きます。
- libaaaには、色、好きなフォントの読み込み、カーニングの処理、PythonとCから使う機能があります。このエンジンにはありません。
- libaaaになくてこのエンジンにあるのは、次の3つです。
  - 絵から線画を取り出す処理
  - 16pxの日本語フォントを、1ピクセル刻みのすべての位置で照合する処理
  - ちらつきの抑制を、文字選びと同じ式の中で解く仕組み

## 仕組み

1. **写す絵を作る。** 描き方は次の3つから選びます。
   - **影（標準）:** 暗い所を塗り、明るい所を白く残します。どこからを暗いとするかは、まわりの明るさに合わせて動かします。目や輪郭のような細かい所は、まわりとの差を強めてから塗り分けます。
   - **線:** 輪郭と細い線を1点幅の点の列にし、近い点をつないで1本ずつの線にします。線が混み合う場所では、長い線と、とくにはっきりした線だけを残します。毛並みや草むらに、顔や輪郭が埋もれないようにするためです。
   - **濃淡:** 明るさそのものに、線を重ねます。
2. **絵を半分の細かさで扱う。** 16pxの文字に、1行の高さが8点の絵を合わせます。文字は1ピクセル刻みで置けます。点と点の間の位置では、両隣の点数の平均を使います。
3. **文字の形を分解する。** 主成分分析と同じ考え方で、全文字の形を24枚の基底画像の重み付き和にします。絵と文字の比較が、24個の数の内積で済みます。wasmでは、数を16ビットの整数に丸め、SIMDの1命令で8個ずつ掛けます。ほかでは `f32` で掛けます。
4. **1行を丸ごと解く。** 位置 `x` に文字を置いて、絵との差の二乗和がどれだけ減るかを点数にします。空白以外の文字は、1つにつき決まった点（標準は0.4）を引きます。余計な点を打たせないためです。左端から順に「そこまでの最高点」を更新する動的計画法で、合計が最大の並びを選びます。
5. **見込みのない位置を飛ばす。** 右のほうの位置がすでに高い点を取っていて、そこまでの絵を8割写しても追いつけない位置では、文字を調べません（使う文字が少ないときは、すべての位置を調べます）。
6. **前のフレームの計算を使い回す。** 絵が変わらない位置では、前に求めた点数をそのまま使います。1行まるごと変わらなければ、文字の並びも使い回します。
7. **ちらつきを抑える。** 前のフレームと同じ位置に同じ文字を置くと加点します。4の点数に混ぜて一緒に解きます。`stability` を使うときは、絵のごくわずかな変化を無視します。ずれが残り続けないよう、どの行も32フレームに1回は写し直します。

2と3と5は近似です。3と5の近似を使わない総当たりの最高点を100%とし、同じ式で採点すると、24行の線画と写真で94〜99%でした（`optimality`）。差には、掲示板で消える「行頭の半角スペース」と「続けて並べた半角スペース」を避けるぶんも含みます。左から順にいちばん良い文字を選ぶだけだと、`line` で65〜74%です。

4は、前の位置の答えを使って次の位置を解きます。5も、途中の最高点を使います。順番に依存する計算が中心なので、GPUではなくCPUのSIMDで速くしています。行どうしは独立なので、複数のスレッドで分担できます。

## 使い方

Rust 1.88以上が要ります。ブラウザ向けのビルドには、Node.jsも使います。

### コマンド

```sh
cargo run --release -p kumiji-cli -- web/astronaut.jpg --rows 40
```

`--style` は `shade`（影。標準）、`line`（線）、`tone`（濃淡）、`ramp`（明るさだけ。比較用）から選べます。`--png 出力.png` を付けると画像でも書き出します。[見た目の調整](#見た目の調整)もできます。

### ブラウザ

手元でデモを動かすには、次でビルドし、`http-server` が表示するURLを開きます。

```sh
rustup target add wasm32-unknown-unknown   # 初回だけ
node tools/build.mjs
npx http-server web
```

```js
import { AaEngine, sheetFromFont } from "./engine.js";

const { instance } = await WebAssembly.instantiateStreaming(fetch("./kumiji.wasm"));
const letters = document.createElement("canvas").getContext("2d");
const engine = AaEngine.create(instance, sheetFromFont(letters, "16px MyFont", 16, chars));

// 変換したい絵を context に描いておく。高さは「行数 × engine.dots」にする（16pxの文字なら、1行が8点）
const { data } = context.getImageData(0, 0, width, height);
engine.input(width, height).set(data);
const lines = engine.lines(engine.convert({ stability: 0.3 }));
```

動画では、複数のワーカーで行を分担する `AaPool` が使えます。描画のスレッドも空きます。何本に分けると速いかは、はじめの数十フレームで測って決めます。ワーカーを作れない所では、1本で同じように動きます。

```js
import { sheetFromFont } from "./engine.js";
import { AaPool } from "./pool.js";

const wasm = await (await fetch("./kumiji.wasm")).arrayBuffer();
const spawn = () => new Worker(new URL("./worker.js", import.meta.url), { type: "module" });
const pool = await AaPool.create({ wasm, sheet: sheetFromFont(letters, "16px MyFont", 16, chars), spawn });

const { lines } = await pool.convert(data, width, height, { stability: 0.3 });
```

WebGLのcanvasや `<video>` は、2Dのcanvasに `drawImage` で縮めてから渡します。結果の文字の位置は、文字の側のピクセルで返ります。絵の1点は `engine.grain` ピクセルです。

### Rust

crates.ioには出していないので、`Cargo.toml` でこのリポジトリを指定します。

```toml
[dependencies]
kumiji = { git = "https://github.com/DaishoYokoyama/kumiji" }
```

```rust
use kumiji::{Engine, Options};

let mut engine = Engine::new(sheet);
// luma の高さは「行数 × engine.sheet().dots()」
engine.convert(&luma, width, &Options::default());
println!("{}", engine.text());
```

`sheet` は `Sheet::new` で作ります。同梱のフォントから作る例は、`crates/cli/src/lib.rs` の `sheet` 関数にあります。

`kumiji` は、画素の列を受け取って文字の並びを返すだけです。依存するクレートはなく、画面にもフォントの読み込みにも触りません。

### 見た目の調整

どれも1フレームごとに変えられます。値を動かして確かめるには、デモの「調整」を使います。「設定をコピー」で、`engine.convert` に渡せる形になります。

| 名前 | コマンド | 標準 | 大きくすると |
|---|---|---:|---|
| `detail` | `--detail` | 0.5 | 細かい模様や弱い線も拾う（0〜1。`ramp` には効かない） |
| `prune` | `--prune` | 1 | 短い線を落とし、長い線だけを残す。混み合う場所ほど落ちやすい。0なら落とさない（`line` と `tone` だけ） |
| `ink` | `--ink` | 1 | 画数の多い文字を選ぶ |
| `whitespace` | `--whitespace` | 1 | 薄いところに文字を置かず、余白が増える（`ramp` には効かない） |
| `outline` | `--outline` | 1 | 濃淡に重ねる線が濃くなる（`tone` だけ） |
| `brightness` | `--brightness` | 0 | 絵が明るくなる。`shade` では塗る所が減る（-1〜1。`line` には効かない） |
| `contrast` | `--contrast` | 1 | 明暗の差が広がる。`shade` では塗る所と残す所の境目がはっきりする（`line` には効かない） |
| `stability` | なし | 0 | 前のフレームの文字を保つ。動く絵では0.3くらいから試す（`ramp` には効かない） |

名前はJavaScriptとRustで同じです。使う文字は、`sheetFromFont` に渡す文字で変えられます。

## 構成

| 場所 | 役割 |
|---|---|
| `crates/core` | 変換の本体。依存なし、`unsafe` なし |
| `crates/cli` | コマンドと、測定用の例 |
| `crates/wasm` | ブラウザ向けのバインディング |
| `web/engine.js` | wasmを呼ぶ薄いラッパーと、フォントから文字の見本を作る関数 |
| `web/pool.js`、`web/worker.js` | 1枚の変換を複数のワーカーで分担する部分 |
| `web/demo.js` | デモの画面 |
| `fonts` | 同梱のフォントと、その作り方 |
| `docs` | このREADMEの変換例 |

## 速さ

2.3GHzのXeon、Node.js 22、1スレッド、SIMDありで測った、文字を選ぶ時間の中央値（ミリ秒）です。変わらない所の計算は使い回されるので、絵全体を横に流し、毎フレームすべてを計算し直させました。

| 絵 | 24行 影 | 24行 線 | 24行 濃淡 | 40行 影 | 40行 線 | 40行 濃淡 |
|---|---:|---:|---:|---:|---:|---:|
| 線画（正方形） | 2 | 2 | 2 | 4 | 4 | 5 |
| 人物写真（正方形） | 2 | 3 | 4 | 6 | 8 | 11 |
| 3:2の写真 | 4 | 5 | 6 | 10 | 15 | 18 |

- **背景が動かない絵:** 動いた所だけを計算するので、短くなります。30行の人物写真で丸だけを動かすと、約1ミリ秒です。
- **SIMDなし:** 約3〜4倍の時間がかかります。
- **wasmへ画素を渡すコピー:** 0.1ミリ秒までです。

測り直すには、次を実行します。1つめには [@napi-rs/canvas](https://www.npmjs.com/package/@napi-rs/canvas) が要ります。

```sh
node tools/bench-wasm.mjs web/kumiji.wasm <@napi-rs/canvas の場所> 40 写真.png
cargo run --release -p kumiji-cli --example measure -- 40 写真.png
```

## 苦手な絵

- 「影」では、まわりと明るさの近いもの。色だけが違うと、背景に溶けます。
- 「線」では、毛並みや木の葉に囲まれた、淡い輪郭や小さい目鼻。まわりの模様を落とすとき、一緒に消えることがあります。
- 「線」では、木目や縞のように、長い線が並ぶ模様。輪郭と見分けられず、そのまま残ります。
- 動いている、ごく淡い線（まわりとの明るさの差が5%くらいまで）。`stability` を使うと、ノイズとみなして消すことがあります。
- 明るさの差が小さい写真の「線」。「影」のほうが向きます。
- 小さい顔。16px角の文字1つより細かい目や口は写せません。
- コピーした文字は、同梱のフォントで見たときだけきれいに並びます。MS Pゴシックやその互換フォントとは送り幅が違うので、掲示板に貼るとずれます。

## 元にした研究

- Xuほか「Structure-based ASCII Art」（2010）: 形で文字を選ぶ考え方
- Xuほか「Texture-Aware ASCII Art Synthesis with Proportional Fonts」（2015）: 幅の違う文字を動的計画法で並べる考え方
- Chung・Kwon「Fast Text Placement Scheme for ASCII Art Synthesis」（2022）
- Alex Harri「ASCII characters are not pixels」（2026）

2010年の論文には米国特許 US8457348 があります。対象は、マスに切った絵を対数極座標のヒストグラムで文字と比べる方法です。このエンジンは対数極座標のヒストグラムを使っていません。維持費の未納により、2025年6月4日に失効しています（[米国特許商標庁の公報 2025年第30週](https://www.uspto.gov/web/offices/com/sol/og/2025/week30/TOC.htm#ref3)）。

## ライセンス

プログラム本体は [MIT](LICENSE-MIT) と [Apache-2.0](LICENSE-APACHE) のどちらかを選んで使えます。同梱のフォントは [IPAフォントライセンス](fonts/README.md) です。`web/astronaut.jpg` はNASAの公開画像です。
