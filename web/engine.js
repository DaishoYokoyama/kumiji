// Rustのエンジンを呼ぶ薄いラッパー。canvasを使うのは sheetFromFont だけ。
//
// input、convert、target が返す配列はwasmのメモリを直接見ている。次にどれかのメソッドを呼ぶと無効になる
// ことがあるので、残すなら slice する。

export const STYLES = { line: 0, tone: 1, ramp: 2, shade: 3 };

export const DEFAULTS = {
  style: "shade",
  detail: 0.5,
  prune: 1,
  outline: 1,
  brightness: 0,
  contrast: 1,
  ink: 1,
  whitespace: 1,
  stability: 0,
  invert: false,
};

const LEVELS = [
  "detail", "prune", "outline", "brightness", "contrast", "ink", "whitespace", "stability",
];

export class AaEngine {
  #wasm;
  #session;

  constructor(wasm, session, count) {
    this.#wasm = wasm;
    this.#session = session;
    /** 渡す絵の、1行ぶんの高さ。 */
    this.dots = wasm.session_dots(session);
    /** 絵の1点が、文字の何ピクセルにあたるか。結果の位置はピクセルで返る。 */
    this.grain = wasm.session_grain(session);
    const pointer = wasm.allocate(count * 4);
    wasm.session_chars(session, pointer);
    const codes = new Uint32Array(wasm.memory.buffer, pointer, count);
    this.chars = Array.from(codes, (code) => String.fromCodePoint(code));
    wasm.release(pointer, count * 4);
  }

  /** sheet: { height, glyphs: [{ ch, advance }], coverage: Uint8Array } */
  static create(instance, sheet) {
    const wasm = instance.exports;
    const count = sheet.glyphs.length;
    const glyphs = wasm.allocate(count * 8);
    const coverage = wasm.allocate(sheet.coverage.length);
    new Uint32Array(wasm.memory.buffer, glyphs, count * 2).set(
      sheet.glyphs.flatMap(({ ch, advance }) => [ch.codePointAt(0), advance]),
    );
    new Uint8Array(wasm.memory.buffer, coverage, sheet.coverage.length).set(sheet.coverage);
    const session = wasm.session_new(sheet.height, glyphs, count, coverage, sheet.coverage.length);
    wasm.release(glyphs, count * 8);
    wasm.release(coverage, sheet.coverage.length);
    if (!session) throw new Error("文字の見本が正しくない");
    return new AaEngine(wasm, session, count);
  }

  /** RGBAの画素を入れる場所。高さは「行数 × dots」。変換のたびに受け取り直す。 */
  input(width, height) {
    const pointer = this.#wasm.session_input(this.#session, width, height);
    return new Uint8ClampedArray(this.#wasm.memory.buffer, pointer, width * height * 4);
  }

  /** part と parts を渡すと、parts 行ごとに part 行目だけを変換する。ほかの行は空になる。 */
  convert(options = {}, part = 0, parts = 1) {
    const wasm = this.#wasm;
    const session = this.#session;
    const pick = (name) => options[name] ?? DEFAULTS[name];
    new Float32Array(wasm.memory.buffer, wasm.session_levels(session), LEVELS.length).set(
      LEVELS.map(pick),
    );
    const style = STYLES[pick("style")];
    const count = wasm.session_convert(session, style, pick("invert"), part, parts);
    return {
      placed: new Uint32Array(wasm.memory.buffer, wasm.session_placed(session), count * 2),
      rowEnds: new Uint32Array(
        wasm.memory.buffer,
        wasm.session_row_ends(session),
        wasm.session_rows(session),
      ),
    };
  }

  /** 直前の変換で文字に写そうとした絵。高さは「行数 × dots」。 */
  target(width) {
    const wasm = this.#wasm;
    const pointer = wasm.session_target(this.#session);
    const length = width * wasm.session_rows(this.#session) * this.dots;
    return new Float32Array(wasm.memory.buffer, pointer, length);
  }

  /** 直前の変換の、row行目のxから置くのに向いている文字。点数の高い順。 */
  candidates(row, x, count) {
    const wasm = this.#wasm;
    const pointer = wasm.allocate(count * 8);
    const scores = pointer + count * 4;
    const found = wasm.session_candidates(this.#session, row, x, pointer, scores, count);
    const list = Array.from(new Uint32Array(wasm.memory.buffer, pointer, found), (glyph, i) => ({
      ch: this.chars[glyph],
      score: new Float32Array(wasm.memory.buffer, scores, found)[i],
    }));
    wasm.release(pointer, count * 8);
    return list;
  }

  /** 結果を行ごとの文字列にする。 */
  lines(result) {
    return toLines(this.chars, result);
  }

  free() {
    if (this.#session) this.#wasm.session_free(this.#session);
    this.#session = 0;
  }
}

export function toLines(chars, { placed, rowEnds }) {
  let start = 0;
  return Array.from(rowEnds, (end) => {
    let line = "";
    for (; start < end; start++) line += chars[placed[start * 2]];
    return line;
  });
}

/**
 * canvas に描けるフォントから文字の見本を作る。
 *
 * context の canvas は大きさを変えて使うので、専用のものを渡す。font は "16px 名前" の形で、
 * 行の高さと同じ大きさにする。
 */
export function sheetFromFont(context, font, height, chars) {
  const cell = height * 2;
  const { canvas } = context;
  canvas.width = canvas.height = cell;
  context.font = font;
  context.textBaseline = "alphabetic";
  context.fontKerning = "none";
  const { fontBoundingBoxAscent: ascent, fontBoundingBoxDescent: descent } = context.measureText("国");
  const baseline = Math.round((height - (ascent + descent)) / 2 + ascent);
  const glyphs = [];
  const coverage = [];
  for (const ch of chars) {
    const { width, actualBoundingBoxLeft: left, actualBoundingBoxRight: right } =
      context.measureText(ch);
    const advance = Math.round(width);
    // 送り幅からはみ出す文字は、隣と重なって見本どおりに見えないので使わない。
    if (advance < 1 || advance > cell || left > 1 || right > advance + 1) continue;
    context.fillStyle = "#fff";
    context.fillRect(0, 0, cell, cell);
    context.fillStyle = "#000";
    context.fillText(ch, 0, baseline);
    const { data } = context.getImageData(0, 0, advance, height);
    for (let i = 0; i < data.length; i += 4) coverage.push(255 - data[i]);
    glyphs.push({ ch, advance });
  }
  return { height, baseline, glyphs, coverage: Uint8Array.from(coverage) };
}
