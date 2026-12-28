# AA Lattice Gothic

A font derived from [IPA PGothic](https://moji.or.jp/ipafont/) (Ver.003.03). It contains only the characters used for ASCII art, with their advance widths adjusted to whole pixels at 16px.

- **License:** [IPA Font License v1.0](IPA_Font_License_Agreement_v1.0.txt). This is separate from the license of the program.
- **Going back to the original font:** Get IPA PGothic from the link above and place it in this folder as `aa-lattice-gothic.ttf`. Convert it to woff2 with `fonttools`, save that as `aa-lattice-gothic.woff2`, and rebuild. Its advance widths are not whole pixels, so the characters will be slightly out of place.
- **Regenerating the font:** Run `python3 fonts/build.py ipagp.ttf fonts` (requires `fonttools` and `brotli`). Edit `charset.txt` to change which characters are included.
