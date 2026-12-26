# AA Lattice Gothic

[IPA Pゴシック](https://moji.or.jp/ipafont/)（Ver.003.03）から、AAに使う文字だけを抜き出した派生フォントです。16pxで表示したときに送り幅がちょうど整数になるよう、幅を揃えています。

- **ライセンス:** [IPAフォントライセンスv1.0](IPA_Font_License_Agreement_v1.0.txt)。プログラム本体のライセンスとは別です。
- **元のフォントに戻す方法:** 上の配布元からIPA Pゴシックを入手し、`aa-lattice-gothic.ttf` という名前でこのフォルダに置きます。それを `fonttools` でwoff2に変換したものを `aa-lattice-gothic.woff2` として置き、ビルドし直してください。送り幅が整数でなくなるので、文字の並びは少しずれます。
- **再生成する方法:** `python3 fonts/build.py ipagp.ttf fonts` （`fonttools` と `brotli` が要ります）。使う文字は `charset.txt` で変えられます。
