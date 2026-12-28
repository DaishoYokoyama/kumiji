# 仕組み

| 明るさだけで選ぶ | kumiji |
|---|---|
| <img src="astronaut-ramp.png" width="400" alt="マスごとの明るさだけで文字を選んだAA"> | <img src="astronaut.png" width="400" alt="kumijiで変換したAA"> |

よくある変換は、絵をマスに切り、マスごとに文字を選びます。kumijiは文字の形を見て、幅の違う文字の並びを1行まるごと最適化します。`／` や `i` や `｀` の幅の違いで、線の位置が合います。

## 変換の流れ

1. **写す絵を作る。** 描き方に合わせて、影、線、濃淡のどれかを取り出します。
2. **文字の形を24個の数にする。** 主成分分析と同じ考え方で、全文字の形を24枚の基底画像の重み付き和にします。絵と文字の比較が、24個の数の内積で済みます。この分解は、エンジンを作るときに一度だけします。
3. **1行を解く。** 文字を置いて絵との差がどれだけ減るかを点数にし、合計が最大の並びを動的計画法で選びます。位置は1ピクセル刻みです。
4. **ちらつきを抑える。** `stability` を指定すると、前のフレームと同じ位置の同じ文字に加点し、3と一緒に解きます。

速くするために、絵は文字の半分の細かさで扱い、見込みのない位置は飛ばし、変わらない所は前のフレームの結果を使います。24個の数への分解と、位置を飛ばすことは近似です。同じ細かさの絵を近似なしで総当たりした最高点に対して、94〜99%に届きます（24行の線画と写真。`crates/cli/examples/optimality.rs` で測定）。

3は前の位置の答えを使って次の位置を解くので、GPUではなくCPUのSIMDを使います。行どうしは独立で、スレッドで分担できます。

## 速さ

文字を選ぶ時間の中央値（ミリ秒）です。2.3GHzのXeon、Node.js 22、1スレッドで、絵全体を横に流して測りました。背景が動かない絵では、前のフレームの結果を使えるので、もっと短くなります。

| 絵 | 24行 影 | 24行 線 | 24行 濃淡 | 40行 影 | 40行 線 | 40行 濃淡 |
|---|---:|---:|---:|---:|---:|---:|
| 線画（正方形） | 2 | 2 | 2 | 4 | 4 | 5 |
| 人物写真（正方形） | 2 | 3 | 4 | 6 | 8 | 11 |
| 3:2の写真 | 4 | 5 | 6 | 10 | 15 | 18 |

測り直すには、`node tools/build.mjs` でビルドしてから次を実行します。1つめには [@napi-rs/canvas](https://www.npmjs.com/package/@napi-rs/canvas) が要ります。

```sh
node tools/bench-wasm.mjs web/kumiji.wasm <@napi-rs/canvas の場所> 40 web/astronaut.jpg
cargo run --release -p kumiji-cli --example measure -- 40 web/astronaut.jpg
```

## ほかのライブラリとの違い

| | 文字の形を見る | 幅の違う文字を並べる | 動いているcanvasを毎フレーム変換 |
|---|---|---|---|
| Three.js の AsciiEffect | × | × | ○ |
| [chafa-wasm](https://github.com/hectorm/chafa-wasm) | ○ | × | △（ascii-fxの計測で毎秒21フレーム） |
| [ascii-fx](https://github.com/Amir-Abushanab/ascii-fx) | ○ | × | ○ |
| [libaaa](https://github.com/Ecspoo/libaaa) | ○ | ○ | △（動画はコマンドだけ） |
| kumiji | ○ | ○ | ○ |

2026年12月26日に、各リポジトリのコードかREADMEで確かめました。等幅で足りるなら、GPUで動き、色も付くascii-fxが向いています。色や、PythonとCからの利用が要るなら、libaaaが向いています。

## 元にした研究

- Xuほか「Structure-based ASCII Art」（2010）
- Xuほか「Texture-Aware ASCII Art Synthesis with Proportional Fonts」（2015）
- Chung・Kwon「Fast Text Placement Scheme for ASCII Art Synthesis」（2022）
- Alex Harri「ASCII characters are not pixels」（2026）

2010年の論文には米国特許 US8457348 があります。対象は、マスに切った絵を対数極座標のヒストグラムで文字と比べる方法です。kumijiは対数極座標のヒストグラムを使っていません。特許は維持費の未納により、2025年6月4日に失効しています（[米国特許商標庁の公報 2025年第30週](https://www.uspto.gov/web/offices/com/sol/og/2025/week30/TOC.htm#ref3)）。
