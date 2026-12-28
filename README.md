<p align="center">
  <a href="https://daishoyokoyama.github.io/kumiji/"><img src="docs/hero.gif" width="100%" alt="文字だけで描いた富士山と太陽。手前で海が波打つ"></a>
</p>

<h1 align="center">kumiji</h1>

<p align="center">絵を、文字で組む。</p>

<p align="center">
  <a href="https://daishoyokoyama.github.io/kumiji/">デモ</a>　／　<a href="docs/usage.md">使い方</a>　／　<a href="docs/how-it-works.md">仕組み</a>
</p>

<br>

<p align="center">
  <img src="docs/astronaut-gray.jpg" width="49%" alt="宇宙飛行士の写真">
  <img src="docs/astronaut.png" width="49%" alt="同じ写真を60行のAAに変換したもの">
</p>

画像も、動画も、動くcanvasも。日本のアスキーアートに、毎フレーム。

```sh
cargo run --release -p kumiji-cli -- web/astronaut.jpg --rows 60
```

Rust 1.88以上。ブラウザではWebAssemblyで動く。

---

[MIT](LICENSE-MIT) または [Apache-2.0](LICENSE-APACHE)。フォントは [IPAフォントライセンス](fonts/README.md)、写真はNASA。
