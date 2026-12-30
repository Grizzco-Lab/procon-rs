#!/usr/bin/env node
// Layout regression check: loads a running lab in headless Chrome
// (DevTools protocol over a WebSocket, Node 22+, no packages) in every theme,
// in English and Chinese, at desktop width (apps in the top bar and in the
// rail) and phone width, and measures the boxes that broke before:
//
// - the Studio's 3D stage (or the SVG view without WebGL) fills its panel
// - the top bar is one row at 1440 px
// - the Cuttlefish chat bar sits at the bottom of the window
// - no app scrolls the page sideways
// - the guide (How it fits together) fits the window without sideways
//   scrolling, its steps in one row where it is wide
// - the Pipeline's panels line up, also at 820 to 2560 px (rail compact):
//   each row of panels (one across, or two side by side: the machines,
//   the queue and the results) spans the layout edge to edge within 1 px,
//   panels side by side are as tall as each other, and every split of two
//   (theirs and the GPU charts') falls at the same place; its buttons
//   keep their places: the queue's Start buttons in one column, alike, and
//   a running card's Pause at its head's end, on the head's first line
//
// Usage: node scripts/layout-check.mjs <lab url> [--only theme,...]
// e.g. node scripts/layout-check.mjs http://127.0.0.1:8073
// It only reads: the page is loaded, never clicked beyond the app links
// and the guide it opens.
// Exits 1 and lists every failure when a check fails.
import { spawn } from "node:child_process";
import { mkdtempSync, rmSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";

const args = process.argv.slice(2);
const base = args.find((a) => !a.startsWith("--"))?.replace(/\/$/, "");
if (!base) {
  console.error("usage: node scripts/layout-check.mjs <lab url>");
  process.exit(2);
}
try {
  await fetch(`${base}/`);
} catch {
  console.error(`No lab at ${base}`);
  process.exit(2);
}
const onlyAt = args.indexOf("--only");
const THEMES = ["studio", "joy", "telemetry", "salmon"].filter(
  (theme) => onlyAt < 0 || args[onlyAt + 1].split(",").includes(theme),
);
const LANGS = ["en", "zh"];
/** Window sizes and app placement: the one-row top bar is checked at 1440 */
const VIEWPORTS = [
  { name: "desktop-top", width: 1440, height: 900, nav: "top" },
  { name: "desktop-rail", width: 1440, height: 900, nav: "side" },
  { name: "phone", width: 390, height: 844, nav: "side", mobile: true },
];
const APPS = [
  "studio",
  "inspect",
  "cuttlefish",
  "vision",
  "predictor",
  "pipeline",
  "catalog",
];
/** Further window widths the Pipeline's panels are checked at (with the
 * rail compact; 390 and 1440 come with the viewports above) */
const PIPELINE_WIDTHS = [820, 1100, 1280, 1720, 1920, 2560];

const sleep = (ms) => new Promise((resolve) => setTimeout(resolve, ms));

// ------------------------------------------------------------------ Chrome

const profile = mkdtempSync(join(tmpdir(), "procon-layout-"));
const port = 9400 + Math.floor(Math.random() * 500);
const chrome = spawn(
  process.env.CHROME ?? "google-chrome-stable",
  [
    "--headless=new",
    "--use-angle=swiftshader",
    "--enable-unsafe-swiftshader",
    "--hide-scrollbars",
    "--mute-audio",
    `--remote-debugging-port=${port}`,
    `--user-data-dir=${profile}`,
    "about:blank",
  ],
  { stdio: "ignore" },
);

const chromeExited = new Promise((resolve) => chrome.on("exit", resolve));

/** Stop Chrome, remove its profile once it has exited, and exit with `code` */
async function finish(code) {
  chrome.kill();
  await Promise.race([chromeExited, sleep(5000)]);
  rmSync(profile, { recursive: true, force: true });
  process.exit(code);
}
for (const event of ["uncaughtException", "unhandledRejection"]) {
  process.on(event, (error) => {
    console.error(error);
    finish(2);
  });
}

let targets = [];
for (let i = 0; i < 100 && !targets.length; i++) {
  try {
    const list = await fetch(`http://127.0.0.1:${port}/json/list`);
    targets = (await list.json()).filter((t) => t.type === "page");
  } catch {
    // Not listening yet
  }
  await sleep(100);
}
if (!targets.length) {
  console.error("Chrome did not start (set CHROME to its binary)");
  await finish(2);
}
const ws = new WebSocket(targets[0].webSocketDebuggerUrl);
await new Promise((resolve, reject) => {
  ws.onopen = resolve;
  ws.onerror = reject;
});
let nextId = 0;
const pending = new Map();
ws.onmessage = (event) => {
  const message = JSON.parse(event.data);
  if (message.id && pending.has(message.id)) {
    pending.get(message.id)(message);
    pending.delete(message.id);
  }
};
/** One DevTools command */
const send = (method, params = {}) =>
  new Promise((resolve) => {
    const id = ++nextId;
    pending.set(id, resolve);
    ws.send(JSON.stringify({ id, method, params }));
  });
/** The value of `expression` in the page (awaited if a promise) */
async function evaluate(expression) {
  const reply = await send("Runtime.evaluate", {
    expression,
    returnByValue: true,
    awaitPromise: true,
  });
  if (reply.result?.exceptionDetails)
    throw new Error(reply.result.exceptionDetails.exception?.description);
  return reply.result?.result?.value;
}

// ---------------------------------------------------------------- measures

/** Runs in the page: the boxes of the open app, as plain numbers */
const MEASURE = `(() => {
  const box = (el) => {
    if (!el) return null;
    const r = el.getBoundingClientRect();
    const shown = r.width > 0 && r.height > 0 && getComputedStyle(el).visibility !== "hidden";
    return shown ? { x: r.left, y: r.top, w: r.width, h: r.height, b: r.bottom, r: r.right } : null;
  };
  const page = document.documentElement;
  const video = box(document.querySelector(".p-video"));
  const game = box(document.getElementById("p-game"));
  const bar = document.querySelector(".topbar");
  const barBox = box(bar);
  // The bar's own row: its children that are inside it (not the rail)
  const rows = [...bar.children]
    .map((el) => [el.className, box(el)])
    .filter(([, b]) => b && barBox && b.y >= barBox.y - 1 && b.b <= barBox.b + 1)
    .map(([name, b]) => ({ name: String(name), top: b.y, bottom: b.b }));
  const canvas = document.getElementById("procon-3d");
  const panelEl = document.querySelector(".p-controller");
  const panel = box(panelEl);
  if (panel) {
    const style = getComputedStyle(panelEl);
    panel.w -= parseFloat(style.paddingLeft) + parseFloat(style.paddingRight);
  }
  return {
    viewport: { w: innerWidth, h: innerHeight },
    scrollWidth: page.scrollWidth,
    bar: barBox,
    rows,
    panel,
    video,
    game,
    stage: box(document.querySelector(".p-controller .stage")),
    view: box(canvas && !canvas.hidden ? canvas : document.getElementById("procon")),
    threeD: !!(canvas && !canvas.hidden),
    chat: box(document.querySelector("#cf-library .p-cf-entry")),
  };
})()`;

/** Runs in the page: opens the guide and measures it, then closes it */
const GUIDE = `(() => {
  const guide = document.getElementById("guide");
  guide.showPopover();
  const r = guide.getBoundingClientRect();
  const tops = new Set([...guide.querySelectorAll(".flow-step")]
    .map((step) => Math.round(step.getBoundingClientRect().top)));
  const shown = r.width > 0 && r.height > 0;
  const m = { x: r.left, y: r.top, w: r.width, h: r.height, r: r.right, b: r.bottom,
    vw: innerWidth, vh: innerHeight, scrollWidth: guide.scrollWidth,
    clientWidth: guide.clientWidth, rows: tops.size };
  guide.hidePopover();
  return shown ? m : null;
})()`;

/** Runs in the page: resolves once the Pipeline has drawn its state (or
 * said it cannot), at most 10 s */
const PIPELINE_READY = `new Promise((resolve) => {
  const t0 = performance.now();
  (function wait() {
    const drawn = document.querySelector("#pl-history tr") &&
      document.querySelector("#pl-charts svg");
    const failed = !document.getElementById("pl-alert").hidden;
    if (drawn || failed || performance.now() - t0 > 10000) resolve(Boolean(drawn));
    else setTimeout(wait, 100);
  })();
})`;

/** Runs in the page: the Pipeline's panels, as rows of boxes (those
 * side by side share a row: the machines, the queue and the results), the
 * GPU charts and the layout's content box, as plain numbers */
const PIPELINE = `(() => {
  const box = (el) => {
    if (!el || el.hidden) return null;
    const r = el.getBoundingClientRect();
    return r.width > 0 && r.height > 0
      ? { l: r.left, r: r.right, t: r.top + scrollY, b: r.bottom + scrollY }
      : null;
  };
  const inner = (el) => {
    const b = box(el);
    if (!b) return null;
    const s = getComputedStyle(el);
    return { ...b,
      l: b.l + parseFloat(s.borderLeftWidth) + parseFloat(s.paddingLeft),
      r: b.r - parseFloat(s.borderRightWidth) - parseFloat(s.paddingRight) };
  };
  const layout = document.getElementById("pipeline-layout");
  const name = (el) => el.id || el.className.split(" ").pop();
  const panels = [document.getElementById("pl-storage"), ...layout.children]
    .flatMap((el) => el.id === "pl-machines" ? [...el.children] : [el])
    .map((el) => ({ name: name(el), box: box(el) }))
    .filter((p) => p.box);
  const rows = [];
  for (const p of panels) {
    const row = rows.find((r) => Math.abs(r[0].box.t - p.box.t) <= 2);
    if (row) row.push(p);
    else rows.push([p]);
  }
  return {
    vw: innerWidth,
    scrollWidth: document.documentElement.scrollWidth,
    content: inner(layout),
    rows: rows.map((row) => row.sort((a, b) => a.box.l - b.box.l)),
    timeline: inner(document.querySelector(".p-pl-timeline")),
    charts: [...document.querySelectorAll(".pl-chart")].map(box).filter(Boolean),
    starts: [...document.querySelectorAll(".pl-q > .pl-act")].map(box).filter(Boolean),
    pauses: [...document.querySelectorAll(".pl-run-head")]
      .map((head) => ({ head: box(head), pause: box(head.querySelector(":scope > .pl-act")) }))
      .filter((p) => p.head && p.pause),
  };
})()`;

/** Failures of the Pipeline's measured panels, as messages: every row
 * from the layout's left edge to its right, each split of two at the same
 * place, two side by side as tall as each other, no sideways scrolling */
function checkPipeline(p, width) {
  const failures = [];
  const fail = (text) => failures.push(text);
  const near = (a, b) => Math.abs(a - b) <= 1;
  const px = (v) => v.toFixed(1);
  if (p.scrollWidth > width + 1)
    fail(`page overflows sideways: ${p.scrollWidth} px wide in ${width} px`);
  const splits = [];
  for (const row of p.rows) {
    const first = row[0];
    const last = row[row.length - 1];
    if (!near(first.box.l, p.content.l))
      fail(
        `${first.name} starts at ${px(first.box.l)}, the layout at ${px(p.content.l)}`,
      );
    if (!near(last.box.r, p.content.r))
      fail(
        `${last.name} ends at ${px(last.box.r)}, the layout at ${px(p.content.r)}`,
      );
    if (row.length === 2) {
      splits.push({
        what: `${first.name} | ${last.name}`,
        at: [first.box.r, last.box.l],
      });
      if (!near(first.box.b, last.box.b))
        fail(
          `${first.name} ends ${px(first.box.b)} down, ${last.name} ${px(last.box.b)}`,
        );
    }
  }
  const [a, b] = p.charts;
  if (a && b && Math.abs(a.t - b.t) <= 2) {
    if (!near(a.l, p.timeline.l) || !near(b.r, p.timeline.r))
      fail(
        `GPU charts span ${px(a.l)}-${px(b.r)} in a panel of ${px(p.timeline.l)}-${px(p.timeline.r)}`,
      );
    splits.push({ what: "GPU charts", at: [a.r, b.l] });
  }
  for (const split of splits.slice(1))
    if (
      !near(split.at[0], splits[0].at[0]) ||
      !near(split.at[1], splits[0].at[1])
    )
      fail(
        `${split.what} split at ${px(split.at[0])}-${px(split.at[1])}, ${splits[0].what} at ${px(splits[0].at[0])}-${px(splits[0].at[1])}`,
      );
  // The queue's Start buttons end in one column and are of one height
  const ends = p.starts.map((s) => s.r);
  const heights = p.starts.map((s) => s.b - s.t);
  if (ends.length > 1 && Math.max(...ends) - Math.min(...ends) > 1)
    fail(
      `Start buttons end at ${px(Math.min(...ends))} to ${px(Math.max(...ends))}`,
    );
  if (heights.length > 1 && Math.max(...heights) - Math.min(...heights) > 1)
    fail(
      `Start buttons ${px(Math.min(...heights))} to ${px(Math.max(...heights))} px high`,
    );
  // A running card's Pause at its head's end, on the head's first line
  for (const { head, pause } of p.pauses) {
    if (!near(pause.r, head.r))
      fail(`Pause ends at ${px(pause.r)}, its card's head at ${px(head.r)}`);
    if (pause.t > head.t + 4)
      fail(`Pause ${px(pause.t - head.t)} px under its card's head's top`);
  }
  return failures;
}

/** Failures of one measured app, as messages */
function check(app, m, viewport) {
  const failures = [];
  const fail = (text) => failures.push(text);
  // A phone widens its layout viewport to the content, so compare with the
  // window asked for
  if (m.scrollWidth > viewport.width + 1)
    fail(
      `page overflows sideways: ${m.scrollWidth} px wide in ${viewport.width} px`,
    );
  if (app === "studio") {
    // With a game read, the picture and its map fit the first screen together
    if (
      m.game &&
      !viewport.mobile &&
      Math.max(m.video.b, m.game.b) > m.viewport.h
    )
      fail(
        `video ends at ${m.video.b.toFixed(0)} px, map at ${m.game.b.toFixed(0)} px, the window at ${m.viewport.h} px`,
      );
    if (!m.panel || !m.stage || !m.view)
      fail("Controller panel or stage not shown");
    else {
      const fill = m.stage.w / m.panel.w;
      if (fill < 0.9)
        fail(
          `stage ${m.stage.w.toFixed(0)} px wide in a ${m.panel.w.toFixed(0)} px panel (${(fill * 100).toFixed(0)}%)`,
        );
      if (m.stage.h < m.stage.w * 0.4)
        fail(
          `stage only ${m.stage.h.toFixed(0)} px high for ${m.stage.w.toFixed(0)} px`,
        );
      const view = m.view.w / m.stage.w;
      if (m.threeD && (view < 0.9 || m.view.h / m.stage.h < 0.9))
        fail(
          `3D view ${m.view.w.toFixed(0)}x${m.view.h.toFixed(0)} in a ${m.stage.w.toFixed(0)}x${m.stage.h.toFixed(0)} stage`,
        );
    }
  }
  if (app === "cuttlefish") {
    if (!m.chat) fail("chat bar not shown");
    else if (Math.abs(m.chat.b - m.viewport.h) > 2)
      fail(
        `chat bar ends at ${m.chat.b.toFixed(0)} px, the window at ${m.viewport.h} px`,
      );
  }
  if (viewport.width === 1440 && !viewport.mobile) {
    const tops = m.rows.map((row) => row.top);
    const bottoms = m.rows.map((row) => row.bottom);
    const spread = Math.max(...tops) - Math.min(...tops);
    const tallest = Math.max(...bottoms) - Math.min(...tops);
    if (spread > 12 || tallest > 80)
      fail(
        `top bar not one row: ${m.bar.h.toFixed(0)} px, ` +
          m.rows
            .map((row) => `${row.name.split(" ")[0]}@${row.top.toFixed(0)}`)
            .join(" "),
      );
  }
  return failures;
}

// -------------------------------------------------------------------- run

const failures = [];
let checked = 0;
for (const lang of LANGS) {
  for (const viewport of VIEWPORTS) {
    await send("Emulation.setDeviceMetricsOverride", {
      width: viewport.width,
      height: viewport.height,
      deviceScaleFactor: viewport.mobile ? 2 : 1,
      mobile: !!viewport.mobile,
    });
    for (const theme of THEMES) {
      const url = `${base}/studio?theme=${theme}&layout=auto&nav=${viewport.nav}&rail=compact`;
      // The language is a stored choice; set it before the page reads it
      await send("Page.navigate", { url: `${base}/icons/` });
      await sleep(300);
      await evaluate(
        `localStorage.setItem("procon-lang", "${lang}");
         localStorage.setItem("procon-guide-seen", "1")`,
      );
      await send("Page.navigate", { url });
      await evaluate(
        `new Promise((resolve) => { const done = () => document.fonts.ready.then(resolve);
          document.readyState === "complete" ? done() : addEventListener("load", done); })`,
      );
      // three.js comes from a CDN; give it a moment to replace the SVG
      await evaluate(
        `new Promise((resolve) => { const t0 = performance.now(); (function wait() {
          const c = document.getElementById("procon-3d");
          if ((c && !c.hidden) || performance.now() - t0 > 4000) resolve(); else setTimeout(wait, 100); })(); })`,
      );
      for (const app of APPS) {
        if (app !== "studio") {
          await evaluate(
            `document.querySelector('.app-nav a[data-app="${app}"]').click()`,
          );
        }
        await sleep(app === "studio" ? 300 : 700);
        if (app === "pipeline") await evaluate(PIPELINE_READY);
        const m = await evaluate(MEASURE);
        const label = `${theme.padEnd(9)} ${viewport.name.padEnd(12)} ${lang} ${app.padEnd(10)}`;
        const found = check(app, m, viewport);
        if (app === "pipeline")
          found.push(
            ...checkPipeline(await evaluate(PIPELINE), viewport.width),
          );
        checked++;
        if (found.length) {
          for (const text of found) failures.push(`${label} ${text}`);
          console.log(`FAIL ${label} ${found.join("; ")}`);
        } else {
          const note =
            app === "studio"
              ? `stage ${m.stage.w.toFixed(0)}x${m.stage.h.toFixed(0)} in ${m.panel.w.toFixed(0)}${m.threeD ? " (3D)" : " (SVG)"}`
              : app === "cuttlefish"
                ? `chat bar bottom ${m.chat.b.toFixed(0)}/${m.viewport.h}`
                : `width ${m.scrollWidth}/${viewport.width}`;
          console.log(
            `ok   ${label} ${note}${viewport.width === 1440 ? `, bar ${m.bar.h.toFixed(0)} px` : ""}`,
          );
        }
      }
      // The guide over the last app
      const g = await evaluate(GUIDE);
      const label = `${theme.padEnd(9)} ${viewport.name.padEnd(12)} ${lang} guide     `;
      const found = [];
      if (!g) found.push("guide not shown");
      else {
        if (g.x < 0 || g.y < 0 || g.r > g.vw + 1 || g.b > g.vh + 1)
          found.push(
            `guide ${g.w.toFixed(0)}x${g.h.toFixed(0)} at ${g.x.toFixed(0)},${g.y.toFixed(0)} outside ${g.vw}x${g.vh}`,
          );
        if (g.scrollWidth > g.clientWidth + 1)
          found.push(
            `guide scrolls sideways: ${g.scrollWidth}/${g.clientWidth}`,
          );
        if (!viewport.mobile && g.rows !== 1)
          found.push(`guide steps in ${g.rows} rows at ${viewport.width} px`);
      }
      checked++;
      if (found.length) {
        for (const text of found) failures.push(`${label} ${text}`);
        console.log(`FAIL ${label} ${found.join("; ")}`);
      } else {
        console.log(
          `ok   ${label} ${g.w.toFixed(0)}x${g.h.toFixed(0)}, ${g.rows} row(s)`,
        );
      }
    }
  }
}

// The Pipeline's panels at the further widths, the rail compact
for (const lang of LANGS) {
  for (const width of PIPELINE_WIDTHS) {
    await send("Emulation.setDeviceMetricsOverride", {
      width,
      height: 900,
      deviceScaleFactor: 1,
      mobile: false,
    });
    for (const theme of THEMES) {
      await send("Page.navigate", { url: `${base}/icons/` });
      await sleep(300);
      await evaluate(
        `localStorage.setItem("procon-lang", "${lang}");
         localStorage.setItem("procon-guide-seen", "1")`,
      );
      await send("Page.navigate", {
        url: `${base}/pipeline?theme=${theme}&layout=auto&nav=side&rail=compact`,
      });
      await evaluate(
        `new Promise((resolve) => { const done = () => document.fonts.ready.then(resolve);
          document.readyState === "complete" ? done() : addEventListener("load", done); })`,
      );
      const drawn = await evaluate(PIPELINE_READY);
      const p = await evaluate(PIPELINE);
      const label = `${theme.padEnd(9)} ${`${width} px`.padEnd(12)} ${lang} pipeline  `;
      const found = checkPipeline(p, width);
      checked++;
      if (found.length) {
        for (const text of found) failures.push(`${label} ${text}`);
        console.log(`FAIL ${label} ${found.join("; ")}`);
      } else {
        const rows = p.rows.map((row) => row.length).join("+");
        console.log(
          `ok   ${label} rows ${rows}${drawn ? "" : " (no state drawn)"}`,
        );
      }
    }
  }
}

ws.close();
if (failures.length) {
  console.error(`\n${failures.length} layout failure(s) in ${checked} views:`);
  for (const text of failures) console.error(`  ${text}`);
  await finish(1);
}
console.log(`\nAll ${checked} views pass.`);
await finish(0);
