import { AaEngine, DEFAULTS, sheetFromFont } from "./engine.js";
import * as scenes from "./scenes.js";

const FONT = "AA Lattice Gothic";
const LINE_HEIGHT = 16;
const WIDEST = 1920;
const START = { ...DEFAULTS, rows: 30, stability: 0.3 };
const LEVELS = {
  rows: { label: "行数", min: 10, max: 60, step: 1 },
  detail: { label: "線の量", min: 0, max: 1, styles: ["line", "tone"] },
  prune: { label: "短い線を落とす強さ", min: 0, max: 4, styles: ["line", "tone"] },
  outline: { label: "重ねる線の濃さ", min: 0, max: 4, styles: ["tone"] },
  brightness: { label: "明るさ", min: -1, max: 1, styles: ["tone", "ramp"] },
  contrast: { label: "明暗の差", min: 0, max: 4, styles: ["tone", "ramp"] },
  ink: { label: "文字の濃さ", min: 0.3, max: 2.5 },
  whitespace: { label: "余白の多さ", min: 0, max: 6, styles: ["line", "tone"] },
  stability: { label: "ちらつきを抑える強さ", min: 0, max: 1, styles: ["line", "tone"], live: true },
};
const CHARSETS = {
  all: /./u,
  mark: /[^\p{L}\p{N}]/u,
  kana: /[\p{sc=Hira}\p{sc=Kana}ﾞﾟー]/u,
  kanji: /\p{sc=Han}/u,
  latin: /[!-~]/,
};
const BLANKS = [" ", "\u3000"];
const STEPS = { read: "絵の読み出し", pass: "wasmへ渡す", pick: "文字を選ぶ", show: "画面に描く" };

const $ = (id) => document.getElementById(id);
const paper = $("paper");
const stage = $("stage");
const work = document.createElement("canvas").getContext("2d", { willReadFrequently: true });
const layer = document.createElement("canvas").getContext("2d");
const settings = { style: "line", view: "aa", dark: false, paused: false };

let instance;
let charset;
let engine;
let baseline;
let source;
let title = "";
let result;
let dirty = false;
let clock = 0;
let lastTick = 0;
let samples = [];
let conversions = 0;
let videoFrames = { shown: 0, converted: 0, waiting: false };

const say = (text) => ($("status").textContent = text);

async function bytes(path) {
  const response = await fetch(path);
  if (!response.ok) throw new Error(`${path} を読み込めませんでした`);
  return response.arrayBuffer();
}

async function start() {
  const [wasm, font, glyphs] = await Promise.all([
    bytes("./kumiji.wasm"),
    bytes("./aa-lattice-gothic.woff2"),
    bytes("./glyphs.txt"),
  ]);
  const face = new FontFace(FONT, font);
  document.fonts.add(await face.load());
  ({ instance } = await WebAssembly.instantiate(wasm, {}));
  charset = [...new TextDecoder().decode(glyphs)].filter((ch) => ch !== "\n");
  useChars(charset);
  $("meter").replaceChildren(...Object.values(STEPS).concat("合計").map(meterRow));
  bind();
  await open(() => scenes.cat(), "動く線画", "cat");
  requestAnimationFrame(tick);
}

function useChars(chars) {
  const font = `${LINE_HEIGHT}px "${FONT}"`;
  const context = document.createElement("canvas").getContext("2d", { willReadFrequently: true });
  context.font = font;
  // 1行を1つの文字列として描くので、送り幅に端数がある文字を使うと後ろの文字がずれる。
  const aligned = [...new Set(chars)].filter((ch) => {
    const { width } = context.measureText(ch);
    return !BLANKS.includes(ch) && Math.abs(width - Math.round(width)) < 0.01;
  });
  const sheet = sheetFromFont(context, font, LINE_HEIGHT, [...BLANKS, ...aligned]);
  const used = sheet.glyphs.map(({ ch }) => ch).filter((ch) => !BLANKS.includes(ch));
  if (!used.length) return used;
  engine?.free();
  engine = AaEngine.create(instance, sheet);
  baseline = sheet.baseline;
  samples = [];
  dirty = true;
  return used;
}

function meterRow(name) {
  const row = document.createElement("div");
  const [label, bar, value] = ["dt", "dd", "dd"].map((tag) => document.createElement(tag));
  label.textContent = name;
  bar.className = "bar";
  bar.append(document.createElement("i"));
  row.append(label, bar, value);
  return row;
}

let opening = 0;
async function open(make, name, scene) {
  const turn = ++opening;
  say(`${name}を読み込んでいます…`);
  let next;
  try {
    next = await make();
  } catch (error) {
    if (turn === opening) say(`${name}を開けませんでした。${error.message}`);
    return;
  }
  if (turn !== opening) {
    next.close?.();
    return;
  }
  source?.close?.();
  source = next;
  press("scenes", scene);
  showLevels();
  videoFrames = { shown: 0, converted: 0, waiting: false };
  clock = 0;
  if (next.video) {
    next.video.onerror = () => {
      if (turn === opening) say(`${name}の再生が途中で止まりました。${next.video.error?.message ?? ""}`);
    };
    if (next.video.requestVideoFrameCallback) watchVideo(next);
  }
  dirty = true;
  title = name;
  say(title);
  setPaused(false);
}

function watchVideo(movie) {
  let first;
  const next = (_, { presentedFrames }) => {
    if (source !== movie) return;
    first ??= presentedFrames - 1;
    videoFrames.shown = presentedFrames - first;
    videoFrames.waiting = true;
    dirty = true;
    movie.video.requestVideoFrameCallback(next);
  };
  movie.video.requestVideoFrameCallback(next);
}

function tick(now) {
  requestAnimationFrame(tick);
  const passed = Math.min(now - lastTick, 100) / 1000;
  lastTick = now;
  const waitsForVideo = source?.video?.requestVideoFrameCallback;
  if (source?.live && !settings.paused) {
    clock += passed;
    if (!waitsForVideo) dirty = true;
  }
  if (!source || !dirty) return;
  dirty = false;
  try {
    convert();
  } catch (error) {
    source.close?.();
    source = undefined;
    say(`変換できませんでした。${error.message}`);
  }
}

function convert() {
  const rows = Math.max(
    1,
    Math.min(level("rows"), Math.floor(WIDEST / source.aspect / LINE_HEIGHT)),
  );
  const height = rows * LINE_HEIGHT;
  const width = Math.min(WIDEST, Math.max(1, Math.round(height * source.aspect)));
  if (work.canvas.width !== width || work.canvas.height !== height) {
    work.canvas.width = width;
    work.canvas.height = height;
  }

  const marks = [performance.now()];
  source.draw(work, width, height, clock);
  const { data } = work.getImageData(0, 0, width, height);
  marks.push(performance.now());
  engine.input(width, height).set(data);
  marks.push(performance.now());
  const converted = engine.convert(options());
  marks.push(performance.now());
  result = {
    engine,
    lines: engine.lines(converted),
    placed: converted.placed.slice(),
    rowEnds: converted.rowEnds.slice(),
    width,
    height,
  };
  show();
  marks.push(performance.now());

  if (videoFrames.waiting) videoFrames.converted++;
  videoFrames.waiting = false;
  samples.push(marks);
  if (samples.length > 60) samples.shift();
  const watched = source.live && !settings.paused;
  if (!watched || samples.length === 1 || ++conversions % 15 === 0) report();
}

const level = (name) => Number($(name).value);

const applies = ({ styles, live }) =>
  (!styles || styles.includes(settings.style)) && (!live || Boolean(source?.live));

function options() {
  const { style, dark } = settings;
  const names = Object.keys(LEVELS).filter((name) => name in DEFAULTS && applies(LEVELS[name]));
  return {
    style,
    ...Object.fromEntries(names.map((name) => [name, level(name)])),
    invert: dark && style !== "line",
  };
}

function showLevels() {
  for (const name of Object.keys(LEVELS)) $(name).parentElement.hidden = !applies(LEVELS[name]);
}

function show() {
  const { width, height, placed, rowEnds } = result;
  const tallest = parseFloat(getComputedStyle(paper).maxHeight);
  const shown = Math.min(stage.clientWidth, (tallest * width) / height);
  const scale = (shown * Math.min(devicePixelRatio || 1, 3)) / width;
  const [w, h] = [Math.round(width * scale), Math.round(height * scale)];
  if (paper.width !== w || paper.height !== h) {
    paper.width = w;
    paper.height = h;
  }
  paper.style.width = `${shown}px`;
  const context = paper.getContext("2d");
  const [ink, ground] = settings.dark ? ["#fff", "#000"] : ["#000", "#fff"];
  context.setTransform(1, 0, 0, 1, 0, 0);
  context.fillStyle = ground;
  context.fillRect(0, 0, w, h);

  if (settings.view === "source") {
    context.drawImage(work.canvas, 0, 0, w, h);
    return;
  }
  if (settings.view === "target") {
    drawTarget(context, w, h);
    return;
  }

  if (settings.view === "cuts") {
    context.fillStyle = settings.dark ? "#333" : "#e4e4e4";
    let start = 0;
    rowEnds.forEach((end, row) => {
      for (let i = start; i + 1 < end; i += 2) {
        const [left, right] = [placed[i * 2 + 1], placed[i * 2 + 3]];
        context.fillRect(
          left * scale, row * LINE_HEIGHT * scale, (right - left) * scale, LINE_HEIGHT * scale,
        );
      }
      start = end;
    });
  }
  context.fillStyle = ink;
  context.font = `${LINE_HEIGHT * scale}px "${FONT}"`;
  context.fontKerning = "none";
  context.textRendering = "geometricPrecision";
  result.lines.forEach((line, row) => {
    context.fillText(line, 0, (row * LINE_HEIGHT + baseline) * scale);
  });
}

function drawTarget(context, w, h) {
  const { width, height } = result;
  layer.canvas.width = width;
  layer.canvas.height = height;
  const image = layer.createImageData(width, height);
  const pixels = new Uint32Array(image.data.buffer);
  const flip = settings.dark ? 0 : 255;
  engine.target(width).forEach((value, i) => {
    const shade = Math.min(255, value * 400) ^ flip;
    pixels[i] = 0xff000000 | (shade * 0x010101);
  });
  layer.putImageData(image, 0, 0);
  context.drawImage(layer.canvas, 0, 0, w, h);
}

function report() {
  const median = (values) => values.sort((a, b) => a - b)[values.length >> 1];
  const steps = Object.keys(STEPS).map((_, i) => median(samples.map((m) => m[i + 1] - m[i])));
  const total = median(samples.map((m) => m.at(-1) - m[0]));
  [...steps, total].forEach((time, i) => {
    const [, bar, value] = $("meter").children[i].children;
    bar.firstChild.style.width = `${Math.min(100, (time / Math.max(total, 1000 / 30)) * 100)}%`;
    value.textContent = `${time.toFixed(1)} ms`;
  });
  const parts = [`${result.width}×${result.height}の絵から${result.placed.length / 2}文字`];
  if (source.live && samples.length > 1) {
    const span = samples.at(-1)[0] - samples[0][0];
    parts.push(`1秒に${Math.round(((samples.length - 1) / span) * 1000)}フレーム`);
  }
  if (videoFrames.shown) {
    parts.push(`動画の${videoFrames.shown}フレームのうち${videoFrames.converted}フレームを変換`);
  }
  $("rate").textContent = parts.join("、");
}

function explain(event) {
  if (result?.engine !== engine) return;
  if (settings.style === "ramp") {
    $("why").textContent = "「明るさだけ」では、マスの平均の濃さしか見ていません。";
    $("choices").replaceChildren();
    return;
  }
  const box = paper.getBoundingClientRect();
  const x = ((event.clientX - box.left) / box.width) * result.width;
  const row = Math.floor(((event.clientY - box.top) / box.height) * result.rowEnds.length);
  const end = result.rowEnds[row];
  let index = -1;
  for (let i = row ? result.rowEnds[row - 1] : 0; i < end; i++) {
    if (result.placed[i * 2 + 1] <= x) index = i;
  }
  const last = index === end - 1;
  if (last && x > result.placed[index * 2 + 1] + LINE_HEIGHT) index = -1;
  if (index < 0) {
    $("why").textContent = "ここには文字がありません。";
    $("choices").replaceChildren();
    return;
  }
  setPaused(true);
  const chosen = engine.chars[result.placed[index * 2]];
  const list = engine.candidates(row, result.placed[index * 2 + 1], 6);
  const top = list[0];
  const spoken = (ch) => ({ " ": "半角スペース", "\u3000": "全角スペース" })[ch] ?? ch;
  $("why").textContent =
    top.ch === chosen
      ? `${row + 1}行目のこの位置では「${spoken(chosen)}」が1位で、行全体でもこれが選ばれました。`
      : `この位置だけなら「${spoken(top.ch)}」が1位ですが、行全体の合計では「${spoken(chosen)}」を使う並びが選ばれました。`;
  const best = Math.max(top.score, 0.01);
  $("choices").replaceChildren(
    ...list.map(({ ch, score }) => {
      const item = document.createElement("li");
      const [glyph, bar, value] = ["b", "span", "span"].map((tag) => document.createElement(tag));
      glyph.textContent = ch === "\u3000" ? "空" : ch;
      bar.className = "bar";
      const fill = document.createElement("i");
      fill.style.width = `${Math.max(0, (score / best) * 100)}%`;
      bar.append(fill);
      value.textContent = score.toFixed(2);
      if (ch === chosen) item.className = "chosen";
      item.append(glyph, bar, value);
      return item;
    }),
  );
}

function setPaused(paused) {
  settings.paused = paused;
  $("pause").setAttribute("aria-pressed", paused);
  $("pause").textContent = paused ? "動かす" : "止める";
  if (!paused) samples = [];
  if (!source?.video) return;
  if (paused) {
    source.video.pause();
    return;
  }
  const { video } = source;
  const turn = opening;
  const started = () => {
    if (turn === opening) say(title);
  };
  video.play().then(started, (error) => {
    // 再生が始まる前に止めたときの中断は、失敗ではない。
    if (error.name === "AbortError" || turn !== opening) return;
    setPaused(true);
    const refused = error.name === "NotAllowedError";
    say(
      refused
        ? "自動では再生できませんでした。「動かす」を押すと始まります。"
        : `${title}を再生できませんでした。${error.message}`,
    );
  });
}

function openFile(file) {
  if (!file) return;
  const url = URL.createObjectURL(file);
  const release = () => URL.revokeObjectURL(url);
  open(async () => {
    try {
      if (!file.type.startsWith("video/")) {
        const picture = await scenes.picture(url);
        release();
        return picture;
      }
      const movie = await scenes.movie(url);
      return { ...movie, close: () => (movie.close(), release()) };
    } catch (error) {
      release();
      throw error;
    }
  }, file.name);
}

function slider([name, { label, min, max, step = 0.05 }]) {
  const [row, text, value, input] = ["label", "span", "output", "input"].map((tag) =>
    document.createElement(tag),
  );
  row.className = "slide";
  Object.assign(input, { type: "range", id: name, min, max, step, value: START[name] });
  const update = () => {
    value.textContent = input.value;
    samples = [];
    dirty = true;
  };
  input.addEventListener("input", update);
  update();
  text.append(label, value);
  row.append(text, input);
  return row;
}

function press(group, value) {
  for (const button of $(group).children) {
    button.setAttribute("aria-pressed", button.dataset.value === value);
  }
}

function bind() {
  const choose = (group, value, apply) => {
    press(group, value);
    $(group).addEventListener("click", ({ target }) => {
      const picked = target.closest("button")?.dataset.value;
      if (!picked) return;
      press(group, picked);
      apply(picked, target.textContent);
      samples = [];
      dirty = true;
    });
  };
  $("scenes").addEventListener("click", ({ target }) => {
    const scene = target.closest("button")?.dataset.value;
    if (!scene) return;
    const make = () => (scene === "photo" ? scenes.picture(photoUrl) : scenes[scene]());
    open(make, target.textContent, scene);
  });
  choose("styles", settings.style, (value) => {
    settings.style = value;
    showLevels();
  });
  choose("views", settings.view, (value) => (settings.view = value));
  $("levels").replaceChildren(...Object.entries(LEVELS).map(slider));
  $("reset").addEventListener("click", () => {
    for (const name of Object.keys(LEVELS)) {
      $(name).value = START[name];
      $(name).dispatchEvent(new Event("input"));
    }
  });
  choose("charsets", "all", (value) => {
    $("chars").value = "";
    $("chars-note").textContent = "";
    useChars(charset.filter((ch) => CHARSETS[value].test(ch)));
  });
  $("chars").addEventListener("change", ({ target }) => {
    const typed = [...target.value].filter((ch) => ch.trim());
    const used = useChars(typed.length ? typed : charset);
    if (!used.length) {
      $("chars-note").textContent =
        "その文字は幅が合わず、使えませんでした。全角の文字を試してください。";
      return;
    }
    press("charsets", typed.length ? undefined : "all");
    $("chars-note").textContent = typed.length
      ? `使う文字は「${used.join("")}」です。絵が見えにくいときは、描き方の「濃淡と形」が向きます。`
      : "";
  });
  $("dark").addEventListener("click", () => {
    settings.dark = !settings.dark;
    $("dark").setAttribute("aria-pressed", settings.dark);
    stage.classList.toggle("dark", settings.dark);
    dirty = true;
  });
  $("pause").addEventListener("click", () => setPaused(!settings.paused));
  const copy = async (text, done) => {
    try {
      await navigator.clipboard.writeText(text);
      say(done);
    } catch (error) {
      say(`コピーできませんでした。${error.message}`);
    }
  };
  $("copy").addEventListener("click", () =>
    copy(
      result.lines.join("\n"),
      "コピーしました。このページと同じフォントで見たときに、いちばんきれいに並びます。",
    ),
  );
  $("copy-options").addEventListener("click", () =>
    copy(
      JSON.stringify(options(), null, 2),
      "いまの設定をコピーしました。engine.convert にそのまま渡せます。",
    ),
  );
  $("file").addEventListener("change", ({ target }) => {
    openFile(target.files[0]);
    target.value = "";
  });
  paper.addEventListener("click", explain);
  addEventListener("dragover", (event) => {
    event.preventDefault();
    stage.classList.add("over");
  });
  addEventListener("dragleave", () => stage.classList.remove("over"));
  addEventListener("drop", (event) => {
    event.preventDefault();
    stage.classList.remove("over");
    openFile(event.dataTransfer.files[0]);
  });
  addEventListener("paste", (event) => openFile(event.clipboardData.files[0]));
  addEventListener("resize", () => (dirty = true));
}

const photoUrl = new URL("./astronaut.jpg", import.meta.url).href;
start().catch((error) => say(`始められませんでした。${error.message}`));
