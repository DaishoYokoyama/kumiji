// 1枚の変換を複数のワーカーで分担する。ワーカーを作れない所では、呼び出し元のスレッドで同じように動く。
import { AaEngine, toLines } from "./engine.js";

export class Race {
  static #TRIALS = 8;
  #times;

  constructor(count) {
    this.#times = Array.from({ length: count }, () => []);
  }

  pick() {
    const untried = this.#times.findIndex((times) => times.length < Race.#TRIALS);
    if (untried >= 0) return untried;
    // 最初の数回は、wasmの最適化が済んでいないぶん遅い。
    const fastest = this.#times.map((times) => Math.min(...times));
    return fastest.indexOf(Math.min(...fastest));
  }

  record(way, time) {
    if (this.#times[way].length < Race.#TRIALS) this.#times[way].push(time);
  }
}

export function createWork() {
  let instance;
  let engine;
  return {
    async load({ wasm }) {
      ({ instance } = await WebAssembly.instantiate(wasm, {}));
    },
    use({ sheet }) {
      const next = AaEngine.create(instance, sheet);
      engine?.free();
      engine = next;
      return { chars: engine.chars };
    },
    convert({ pixels, width, height, options, part, parts, withTarget }) {
      const started = performance.now();
      engine.input(width, height).set(pixels);
      const { placed, rowEnds } = engine.convert(options, part, parts);
      return {
        pixels,
        placed: placed.slice(),
        rowEnds: rowEnds.slice(),
        target: withTarget ? engine.target(width).slice() : undefined,
        time: performance.now() - started,
      };
    },
    candidates: ({ row, x, count }) => engine.candidates(row, x, count),
  };
}

export class AaPool {
  #members;
  chars = [];
  #spare = [];
  #races = new Map();
  #shared = 1;

  constructor(members) {
    this.#members = members;
  }

  /** spawn: worker.js を動かす Worker を1つ作る関数。wasm: ファイルの中身。 */
  static async create({ wasm, sheet, spawn, size = defaultSize() }) {
    let members = [];
    try {
      members = Array.from({ length: size }, () => remote(spawn()));
      await Promise.all(members.map((member) => member.ask("load", { wasm })));
    } catch {
      members.forEach((member) => member.close());
      members = [local()];
      await members[0].ask("load", { wasm });
    }
    const pool = new AaPool(members);
    await pool.use(sheet);
    return pool;
  }

  get size() {
    return this.#members.length;
  }

  /** 文字の見本を替える。 */
  async use(sheet) {
    const answers = await Promise.all(this.#members.map((member) => member.ask("use", { sheet })));
    this.chars = answers[0].chars;
    this.#races.clear();
  }

  /**
   * pixels はRGBAの画素。options は AaEngine の convert と同じ。
   *
   * 前の結果を待たずに次を渡してもよい。渡した順に返る。
   */
  async convert(pixels, width, height, options = {}, withTarget = false) {
    const key = `${width}x${height} ${options.style}`;
    if (!this.#races.has(key)) this.#races.set(key, new Race(this.size));
    // 遅いコアに割り当てられると、分けるほど遅くなることがある。
    const race = this.#races.get(key);
    const parts = race.pick() + 1;
    this.#shared = parts;
    const answers = await Promise.all(
      this.#members.slice(0, parts).map((member, part) => {
        const copy = this.#copy(pixels);
        const input = { pixels: copy, width, height, options, part, parts };
        return member.ask("convert", { ...input, withTarget: withTarget && part === 0 }, [
          copy.buffer,
        ]);
      }),
    );
    this.#spare = answers.map((answer) => answer.pixels);
    const time = Math.max(...answers.map((answer) => answer.time));
    race.record(parts - 1, time);
    const result = merge(answers);
    return { ...result, lines: toLines(this.chars, result), target: answers[0].target, time, parts };
  }

  /** 最後に渡した絵の、row行目のxから置くのに向いている文字。 */
  candidates(row, x, count) {
    return this.#members[row % this.#shared].ask("candidates", { row, x, count });
  }

  close() {
    this.#members.forEach((member) => member.close());
  }

  #copy(pixels) {
    const spare = this.#spare.pop();
    if (spare?.length !== pixels.length) return pixels.slice();
    spare.set(pixels);
    return spare;
  }
}

function defaultSize() {
  return Math.max(1, Math.min(4, (navigator.hardwareConcurrency || 2) - 1));
}

function merge(answers) {
  const rowEnds = new Uint32Array(answers[0].rowEnds.length);
  const placed = new Uint32Array(answers.reduce((sum, answer) => sum + answer.placed.length, 0));
  let filled = 0;
  rowEnds.forEach((_, row) => {
    const answer = answers[row % answers.length];
    const start = row ? answer.rowEnds[row - 1] : 0;
    const glyphs = answer.placed.subarray(start * 2, answer.rowEnds[row] * 2);
    placed.set(glyphs, filled * 2);
    filled += glyphs.length / 2;
    rowEnds[row] = filled;
  });
  return { placed, rowEnds };
}

function local() {
  const work = createWork();
  return { ask: async (action, input) => work[action](input), close() {} };
}

function remote(worker) {
  const waiting = [];
  let broken;
  const fail = (error) => {
    broken = error;
    waiting.splice(0).forEach(({ reject }) => reject(error));
  };
  worker.onerror = (event) => fail(new Error(event.message || "ワーカーを動かせませんでした"));
  worker.onmessage = ({ data: { output, error } }) => {
    const { resolve, reject } = waiting.shift();
    if (error) reject(new Error(error));
    else resolve(output);
  };
  return {
    ask: (action, input, transfer = []) =>
      new Promise((resolve, reject) => {
        if (broken) {
          reject(broken);
          return;
        }
        waiting.push({ resolve, reject });
        worker.postMessage({ action, input }, transfer);
      }),
    close() {
      worker.terminate();
      fail(new Error("閉じたあとに使おうとした"));
    },
  };
}
