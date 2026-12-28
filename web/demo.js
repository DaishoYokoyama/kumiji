import { DEFAULTS, sheetFromFont } from "./engine.js";
import { AaPool, Race } from "./pool.js";
import * as scenes from "./scenes.js";

const FONT = "AA Lattice Gothic";
const LINE_HEIGHT = 16;
const WIDEST = 1920;
const START = { ...DEFAULTS, rows: 30, stability: 0.3 };
const LEVELS = {
  rows: { label: "Rows", min: 10, max: 100, step: 1 },
  detail: { label: "Detail", min: 0, max: 1, styles: ["shade", "line", "tone"] },
  prune: { label: "Drop short lines", min: 0, max: 6, styles: ["line", "tone"] },
  outline: { label: "Outline darkness", min: 0, max: 4, styles: ["tone"] },
  brightness: { label: "Brightness", min: -1, max: 1, styles: ["shade", "tone", "ramp"] },
  contrast: { label: "Contrast", min: 0, max: 4, styles: ["shade", "tone", "ramp"] },
  ink: { label: "Ink", min: 0.3, max: 2.5 },
  whitespace: { label: "Whitespace", min: 0, max: 6, styles: ["shade", "line", "tone"] },
  stability: { label: "Stability", min: 0, max: 1, styles: ["shade", "line", "tone"], live: true },
};
const CHARSETS = {
  all: /./u,
  mark: /[^\p{L}\p{N}]/u,
  kana: /[\p{sc=Hira}\p{sc=Kana}ﾞﾟー]/u,
  kanji: /\p{sc=Han}/u,
  latin: /[!-~]/,
};
const BLANKS = [" ", "\u3000"];
const STEPS = ["Read pixels", "Choose text", "Draw", "End to end"];
// With more than this, the output visibly lags behind the source.
const MOST_IN_FLIGHT = 2;

const $ = (id) => document.getElementById(id);
const paper = $("paper");
const stage = $("stage");
const readers = [true, false].map((willReadFrequently) =>
  document.createElement("canvas").getContext("2d", { willReadFrequently }),
);
const layer = document.createElement("canvas").getContext("2d");
const settings = { style: DEFAULTS.style, view: "aa", dark: false, paused: false };

let charset;
let pool;
let version = 0;
let inFlight = 0;
let drawn = {};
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
  if (!response.ok) throw new Error(`Could not load ${path}`);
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
  charset = [...new TextDecoder().decode(glyphs)].filter((ch) => ch !== "\n");
  const { sheet } = makeSheet(charset);
  baseline = sheet.baseline;
  pool = await AaPool.create({ wasm, sheet, spawn });
  $("meter").replaceChildren(...STEPS.map(meterRow));
  bind();
  await open(() => scenes.mona(), "Line art", "mona");
  requestAnimationFrame(tick);
}

function makeSheet(chars) {
  const font = `${LINE_HEIGHT}px "${FONT}"`;
  const context = document.createElement("canvas").getContext("2d", { willReadFrequently: true });
  context.font = font;
  // Each row is drawn as one string, so a fractional advance width would shift everything after it.
  const aligned = [...new Set(chars)].filter((ch) => {
    const { width } = context.measureText(ch);
    return !BLANKS.includes(ch) && Math.abs(width - Math.round(width)) < 0.01;
  });
  const sheet = sheetFromFont(context, font, LINE_HEIGHT, [...BLANKS, ...aligned]);
  return { sheet, used: sheet.glyphs.map(({ ch }) => ch).filter((ch) => !BLANKS.includes(ch)) };
}

function useChars(chars) {
  const { sheet, used } = makeSheet(chars);
  if (!used.length) return used;
  version++;
  baseline = sheet.baseline;
  samples = [];
  dirty = true;
  pool.use(sheet).catch(giveUp);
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
  say(`Loading ${name}…`);
  let next;
  try {
    next = await make();
  } catch (error) {
    if (turn === opening) say(`Could not open ${name}. ${error.message}`);
    return;
  }
  if (turn !== opening) {
    next.close?.();
    return;
  }
  source?.close?.();
  source = next;
  if (scene) {
    START.rows = scene === "painting" ? 80 : 30;
    restore("rows");
  }
  press("scenes", scene);
  showLevels();
  videoFrames = { shown: 0, converted: 0, waiting: false };
  clock = 0;
  if (next.video) {
    next.video.onerror = () => {
      if (turn === opening) say(`${name} stopped playing. ${next.video.error?.message ?? ""}`);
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
  if (!source || !dirty || inFlight >= MOST_IN_FLIGHT) return;
  dirty = false;
  try {
    convert();
  } catch (error) {
    giveUp(error);
  }
}

function giveUp(error) {
  source?.close?.();
  source = undefined;
  say(`Could not convert. ${error.message}`);
}

function convert() {
  const rows = Math.max(
    1,
    Math.min(level("rows"), Math.floor(WIDEST / source.aspect / LINE_HEIGHT)),
  );
  const { dots, grain } = pool;
  const height = rows * dots;
  const width = Math.min(
    Math.floor(WIDEST / grain),
    Math.max(1, Math.round(height * source.aspect)),
  );
  source.race ??= new Race(source.live ? readers.length : 1);
  const reader = source.race.pick();
  const work = readers[reader];
  if (work.canvas.width !== width || work.canvas.height !== height) {
    work.canvas.width = width;
    work.canvas.height = height;
  }

  const started = performance.now();
  source.draw(work, width, height, clock);
  const { data } = work.getImageData(0, 0, width, height);
  const read = performance.now() - started;
  source.race.record(reader, read);
  const frame = { source, version };
  const isCurrent = () => frame.source === source && frame.version === version;
  if (videoFrames.waiting) videoFrames.converted++;
  videoFrames.waiting = false;

  inFlight++;
  pool
    .convert(data, width, height, options(), settings.view === "target")
    .then((converted) => {
      if (!isCurrent()) return;
      result = { ...converted, version, width: width * grain, height, across: width };
      const chosen = performance.now();
      show();
      const shown = performance.now();
      samples.push({ times: [read, converted.time, shown - chosen, shown - started], shown });
      if (samples.length > 60) samples.shift();
      const watched = source.live && !settings.paused;
      if (!watched || samples.length === 1 || ++conversions % 15 === 0) report();
    })
    .catch((error) => {
      if (isCurrent()) giveUp(error);
    })
    .finally(() => inFlight--);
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
  const { width, placed, rowEnds } = result;
  const tallest = parseFloat(getComputedStyle(paper).maxHeight);
  const shown = Math.min(stage.clientWidth, (tallest * width) / (rowEnds.length * LINE_HEIGHT));
  const sharpness = Math.min(devicePixelRatio || 1, source?.live && !settings.paused ? 2 : 3);
  // Keep the row height whole, so that redrawing single rows leaves no seams.
  const cell = Math.max(1, Math.round((shown * sharpness * LINE_HEIGHT) / width));
  const scale = cell / LINE_HEIGHT;
  const [w, h] = [Math.max(1, Math.round(width * scale)), rowEnds.length * cell];
  const resized = paper.width !== w || paper.height !== h;
  if (resized) {
    paper.width = w;
    paper.height = h;
  }
  paper.style.width = `${shown}px`;
  const context = paper.getContext("2d");
  const [ink, ground] = settings.dark ? ["#fff", "#000"] : ["#000", "#fff"];
  context.setTransform(1, 0, 0, 1, 0, 0);
  const kept = !resized && settings.view === "aa" && drawn.version === version;
  const before = kept && drawn.dark === settings.dark ? drawn.lines : [];
  drawn = settings.view === "aa" ? { lines: result.lines, version, dark: settings.dark } : {};
  context.fillStyle = ground;
  if (!before.length) context.fillRect(0, 0, w, h);

  if (settings.view === "source") {
    source.draw(context, w, h, clock);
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
          left * scale, row * cell, (right - left) * scale, cell,
        );
      }
      start = end;
    });
  }
  context.font = `${cell}px "${FONT}"`;
  context.fontKerning = "none";
  context.textRendering = "geometricPrecision";
  const { lines } = result;
  // Glyphs stick out of their row a little, so redraw the neighboring rows too.
  const spill = Math.ceil(cell / 4);
  for (let first = 0, last; first < lines.length; first = last + 1) {
    last = first;
    if (lines[first] === before[first]) continue;
    while (last + 1 < lines.length && lines[last + 1] !== before[last + 1]) last++;
    context.save();
    context.beginPath();
    context.rect(0, first * cell - spill, w, (last + 1 - first) * cell + spill * 2);
    context.clip();
    if (before.length) {
      context.fillStyle = ground;
      context.fillRect(0, 0, w, h);
    }
    context.fillStyle = ink;
    for (let row = Math.max(0, first - 1); row <= Math.min(last + 1, lines.length - 1); row++) {
      context.fillText(lines[row], 0, row * cell + baseline * scale);
    }
    context.restore();
  }
}

function drawTarget(context, w, h) {
  const { across: width, height, target } = result;
  if (!target) return;
  layer.canvas.width = width;
  layer.canvas.height = height;
  const image = layer.createImageData(width, height);
  const pixels = new Uint32Array(image.data.buffer);
  const flip = settings.dark ? 0 : 255;
  target.forEach((value, i) => {
    const shade = Math.min(255, value * 400) ^ flip;
    pixels[i] = 0xff000000 | (shade * 0x010101);
  });
  layer.putImageData(image, 0, 0);
  context.drawImage(layer.canvas, 0, 0, w, h);
}

function report() {
  const median = (values) => values.sort((a, b) => a - b)[values.length >> 1];
  const steps = STEPS.map((_, i) => median(samples.map(({ times }) => times[i])));
  const total = steps.at(-1);
  steps.forEach((time, i) => {
    const [, bar, value] = $("meter").children[i].children;
    bar.firstChild.style.width = `${Math.min(100, (time / Math.max(total, 1000 / 30)) * 100)}%`;
    value.textContent = `${time.toFixed(1)} ms`;
  });
  const size = `${result.across}×${result.height}`;
  const parts = [`${result.placed.length / 2} characters from ${size} pixels`];
  if (source.live && samples.length > 1) {
    const span = samples.at(-1).shown - samples[0].shown;
    parts.push(`${Math.round(((samples.length - 1) / span) * 1000)} frames per second`);
  }
  if (result.parts > 1) parts.push(`split into ${result.parts} parts`);
  if (videoFrames.shown) {
    parts.push(`${videoFrames.converted} of ${videoFrames.shown} video frames converted`);
  }
  $("rate").textContent = parts.join(", ");
}

async function explain(event) {
  if (result?.version !== version) return;
  if (settings.style === "ramp") {
    $("why").textContent = "This style looks only at the average darkness of each cell.";
    $("choices").replaceChildren();
    return;
  }
  const box = paper.getBoundingClientRect();
  const [across, down] = [event.clientX - box.left, event.clientY - box.top];
  setPaused(true);
  while (source && (inFlight || dirty)) await new Promise(requestAnimationFrame);
  if (!source || result?.version !== version) return;
  const x = (across / box.width) * result.width;
  const row = Math.floor((down / box.height) * result.rowEnds.length);
  const end = result.rowEnds[row];
  let index = -1;
  for (let i = row ? result.rowEnds[row - 1] : 0; i < end; i++) {
    if (result.placed[i * 2 + 1] <= x) index = i;
  }
  const last = index === end - 1;
  if (last && x > result.placed[index * 2 + 1] + LINE_HEIGHT) index = -1;
  if (index < 0) {
    $("why").textContent = "There is no character here.";
    $("choices").replaceChildren();
    return;
  }
  const chosen = pool.chars[result.placed[index * 2]];
  let list;
  try {
    list = await pool.candidates(row, result.placed[index * 2 + 1], 6);
  } catch (error) {
    $("why").textContent = `Could not look up the candidates. ${error.message}`;
    $("choices").replaceChildren();
    return;
  }
  const top = list[0];
  const spoken = (ch) => ({ " ": "half-width space", "\u3000": "full-width space" })[ch] ?? ch;
  $("why").textContent =
    top.ch === chosen
      ? `Row ${row + 1}: “${spoken(chosen)}” scores highest here, and the best row uses it too.`
      : `“${spoken(top.ch)}” scores highest here, but the best row uses “${spoken(chosen)}”.`;
  const best = Math.max(top.score, 0.01);
  $("choices").replaceChildren(
    ...list.map(({ ch, score }) => {
      const item = document.createElement("li");
      const [glyph, bar, value] = ["b", "span", "span"].map((tag) => document.createElement(tag));
      glyph.textContent = ch === "\u3000" ? "␣" : ch;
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
  $("pause").textContent = paused ? "Play" : "Pause";
  if (!paused) samples = [];
  if (paused && result?.version === version) show();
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
    // Pausing before playback starts aborts play(), which is not a failure.
    if (error.name === "AbortError" || turn !== opening) return;
    setPaused(true);
    const refused = error.name === "NotAllowedError";
    say(
      refused
        ? "Could not start automatically. Press Play to begin."
        : `Could not play ${title}. ${error.message}`,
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

function restore(name) {
  $(name).value = START[name];
  $(name).dispatchEvent(new Event("input"));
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
    const make = () => (scene === "painting" ? scenes.picture(paintingUrl) : scenes[scene]());
    open(make, target.textContent, scene);
  });
  choose("styles", settings.style, (value) => {
    settings.style = value;
    showLevels();
  });
  choose("views", settings.view, (value) => (settings.view = value));
  $("levels").replaceChildren(...Object.entries(LEVELS).map(slider));
  $("reset").addEventListener("click", () => Object.keys(LEVELS).forEach(restore));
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
        "The widths of those characters do not fit. Try full-width ones.";
      return;
    }
    press("charsets", typed.length ? undefined : "all");
    $("chars-note").textContent = typed.length
      ? `Using “${used.join("")}”. If the picture is hard to see, raise Ink.`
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
      say(`Could not copy. ${error.message}`);
    }
  };
  $("copy").addEventListener("click", () =>
    copy(
      result.lines.join("\n"),
      "Copied. It lines up best in the font this page uses.",
    ),
  );
  $("copy-options").addEventListener("click", () =>
    copy(
      JSON.stringify(options(), null, 2),
      "Copied the current settings. You can pass them to engine.convert as they are.",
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

const spawn = () => new Worker(new URL("./worker.js", import.meta.url), { type: "module" });
const paintingUrl = new URL("./crow.jpg", import.meta.url).href;
start().catch((error) => say(`Could not start. ${error.message}`));
