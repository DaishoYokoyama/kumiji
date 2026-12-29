// Thin wrapper around the Rust engine. Only sheetFromFont uses a canvas.
//
// The arrays returned by input, convert and target are views into wasm memory. Any later call may
// invalidate them, so slice them to keep the contents.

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
    /** Height of one row of the input picture. */
    this.dots = wasm.session_dots(session);
    /** Font pixels per dot of the picture. Positions in results are in font pixels. */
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
    if (!session) throw new Error("Invalid glyph sheet");
    return new AaEngine(wasm, session, count);
  }

  /** Where to write the RGBA pixels. The height is rows × dots. Get it anew for every conversion. */
  input(width, height) {
    const pointer = this.#wasm.session_input(this.#session, width, height);
    return new Uint8ClampedArray(this.#wasm.memory.buffer, pointer, width * height * 4);
  }

  /** With part and parts, converts only row part of every parts rows. The others stay empty. */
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

  /** The target picture of the last conversion. The height is rows × dots. */
  target(width) {
    const wasm = this.#wasm;
    const pointer = wasm.session_target(this.#session);
    const length = width * wasm.session_rows(this.#session) * this.dots;
    return new Float32Array(wasm.memory.buffer, pointer, length);
  }

  /** The best characters to place at x in a row of the last conversion, highest score first. */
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

  /** Turns a result into one string per row. */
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
 * Builds a glyph sheet from any font the canvas can draw.
 *
 * Pass a dedicated context, because its canvas gets resized. font looks like "16px Name", and its
 * size must equal the row height.
 */
export function sheetFromFont(context, font, height, chars) {
  const cell = height * 2;
  const { canvas } = context;
  canvas.width = canvas.height = cell;
  context.font = font;
  context.textBaseline = "alphabetic";
  context.fontKerning = "none";
  const { fontBoundingBoxAscent: ascent, fontBoundingBoxDescent: descent } = context.measureText("国");
  // Safari on iOS rounds the ascent up. Rounding a half up too would push "_" out of the row, and the
  // engine would take it for a blank.
  const baseline = Math.ceil((height - (ascent + descent)) / 2 + ascent - 0.5);
  const glyphs = [];
  const coverage = [];
  for (const ch of chars) {
    const { width, actualBoundingBoxLeft: left, actualBoundingBoxRight: right } =
      context.measureText(ch);
    const advance = Math.round(width);
    // Skip glyphs that overflow their advance width: they would overlap their neighbors.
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
