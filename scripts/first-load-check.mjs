#!/usr/bin/env node
// First-load check: the dashboard loaded against a lab that has just
// started, as a person reloading it after a restart sees it. The lab's
// startup threads read the sessions, reviews and knowledge folders, which
// may be a network mount (rclone on Dropbox), and the page must not wait
// for any of it: its layout shows at once, the status arrives within a
// moment, and every request the lab answers is answered at once (slow data
// is made on a thread and the page asks again, `202`).
//
// Loads a lab in headless Chrome (DevTools protocol over a WebSocket, Node
// 22+, no packages, as scripts/layout-check.mjs does; software rendering
// only, never the GPU) and records, from the moment the page is asked for:
//
// - every request with when the lab answered it (the wait for its head)
//   and when its body was in; a request of the lab answered later than
//   --budget-ms (300 by default, the lab's own SLOW_REQUEST) fails, a 202
//   does not (the page asks again)
// - the WebSocket's first status, and when the Studio's panels fill in:
//   the link's rate (the status rendered), the sessions' size (counted on
//   a thread of the lab; told, not failed), the Techniques panel's counts
// - the page's long tasks (over 50 ms on its main thread); one over
//   --task-ms (200 by default) fails
// - the page's own exceptions, which fail
//
// With --apps, every other app is then shown in turn and its requests are
// checked the same way. With --wait, Chrome is started first and the page
// asked for the moment the lab answers (start the check, then the lab: the
// load lands in the lab's first second, while its startup threads read the
// folders); times are then also given from when the lab first answered.
//
// Usage: node scripts/first-load-check.mjs <test lab url> [--wait]
//        [--apps] [--only inspect,cuttlefish] [--budget-ms 300] [--task-ms 200]
//        [--settle-ms 30000] [--app-ms 6000] [--checklist]
// e.g. node scripts/first-load-check.mjs http://127.0.0.1:8097 --wait --apps
// --checklist opens the Studio with the Techniques panel in its Checklist
// mode, which asks for every session's markers; --settle-ms is how long
// the Studio's panels get to fill in, --app-ms how long each other app
// gets for its requests, --only which other apps are shown.
// It only reads. Exits 1 and lists every failure when a check fails.
import { spawn } from "node:child_process";
import { mkdtempSync, rmSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";

const args = process.argv.slice(2);
const base = args.find((a) => !a.startsWith("--"))?.replace(/\/$/, "");
if (!base) {
  console.error("usage: node scripts/first-load-check.mjs <test lab url>");
  process.exit(2);
}
const option = (name, fallback) => {
  const at = args.indexOf(name);
  return at >= 0 ? args[at + 1] : fallback;
};
/** A request of the lab answered later than this fails, in ms */
const BUDGET_MS = Number(option("--budget-ms", 300));
/** A long task of the page over this fails, in ms */
const TASK_MS = Number(option("--task-ms", 200));
const APPS_TOO = args.includes("--apps") || args.includes("--only");
const CHECKLIST = args.includes("--checklist");
const WAIT = args.includes("--wait");
/** How long the lab gets to answer with --wait */
const WAIT_MS = 120000;
/** How long the Studio's panels get to fill in */
const SETTLE_MS = Number(option("--settle-ms", 30000));
/** How long another app gets to make its requests */
const APP_MS = Number(option("--app-ms", 6000));
const APPS = [
  "inspect",
  "cuttlefish",
  "vision",
  "predictor",
  "pipeline",
  "catalog",
].filter(
  (app) =>
    !args.includes("--only") || option("--only", "").split(",").includes(app),
);

const sleep = (ms) => new Promise((resolve) => setTimeout(resolve, ms));

/** Whether the lab answers */
async function labAnswers() {
  try {
    await fetch(`${base}/`);
    return true;
  } catch {
    return false;
  }
}
if (!WAIT && !(await labAnswers())) {
  console.error(`No lab at ${base}`);
  process.exit(2);
}

// ------------------------------------------------------------------ Chrome

const profile = mkdtempSync(join(tmpdir(), "procon-first-load-"));
const port = 9400 + Math.floor(Math.random() * 500);
const chrome = spawn(
  process.env.CHROME ?? "google-chrome-stable",
  [
    "--headless=new",
    // Software rendering only: the display's GPU is never touched
    "--disable-gpu",
    "--use-angle=swiftshader",
    "--enable-unsafe-swiftshader",
    "--hide-scrollbars",
    "--mute-audio",
    "--disable-notifications",
    "--no-first-run",
    // No Secret Service: without a keyring, a fresh profile's first request
    // waits on its activation for some 15 s
    "--password-store=basic",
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
/** Handlers of the protocol's events, by method */
const handlers = new Map();
ws.onmessage = (event) => {
  const message = JSON.parse(event.data);
  if (message.id && pending.has(message.id)) {
    pending.get(message.id)(message);
    pending.delete(message.id);
  } else if (handlers.has(message.method)) {
    handlers.get(message.method)(message.params);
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

// --------------------------------------------------------------- recording

/** Every request, by the protocol's id: url, method, type, the monotonic
 * times of its start, its answer's head and its end, status, failure */
const requests = new Map();
/** The first request's monotonic time and wall time, which place the rest */
let clock = null;
/** Monotonic protocol times of the page's events */
const events = { dom: null, load: null, status: null };
/** The page's own exceptions */
const errors = [];

const epochOf = (ts) => clock.wall * 1000 + (ts - clock.ts) * 1000;

handlers.set("Network.requestWillBeSent", (p) => {
  clock ??= { ts: p.timestamp, wall: p.wallTime };
  requests.set(p.requestId, {
    url: p.request.url,
    method: p.request.method,
    type: p.type,
    start: p.timestamp,
    app: currentApp,
  });
});
handlers.set("Network.responseReceived", (p) => {
  const r = requests.get(p.requestId);
  if (!r) return;
  r.head = p.timestamp;
  r.status = p.response.status;
  r.timing = p.response.timing;
});
handlers.set("Network.loadingFinished", (p) => {
  const r = requests.get(p.requestId);
  if (r) r.end = p.timestamp;
});
handlers.set("Network.loadingFailed", (p) => {
  const r = requests.get(p.requestId);
  if (!r) return;
  r.end = p.timestamp;
  r.failed = p.canceled ? "canceled" : p.errorText;
});
handlers.set("Network.webSocketFrameReceived", (p) => {
  const frame = p.response;
  if (
    events.status === null &&
    frame.opcode === 1 &&
    frame.payloadData.includes('"type":"status"')
  )
    events.status = p.timestamp;
});
handlers.set("Page.domContentEventFired", (p) => (events.dom = p.timestamp));
handlers.set("Page.loadEventFired", (p) => (events.load = p.timestamp));
handlers.set("Runtime.exceptionThrown", ({ exceptionDetails }) =>
  errors.push(exceptionDetails.exception?.description ?? exceptionDetails.text),
);

/** Runs in the page before its scripts: keeps its long tasks, and makes
 * the stored choices the page reads before it draws (the language, no
 * first-visit guide, the Techniques panel's mode) */
const WATCH = `(() => {
  window.__longTasks = [];
  new PerformanceObserver((list) => {
    for (const e of list.getEntries())
      window.__longTasks.push({ start: e.startTime, duration: e.duration });
  }).observe({ type: "longtask", buffered: true });
  try {
    localStorage.setItem("procon-lang", "en");
    localStorage.setItem("procon-guide-seen", "1");
    localStorage.setItem("procon-technique-mode", ${JSON.stringify(CHECKLIST ? "all" : "session")});
    // The flat controller: the 3D view's shaders compiled in software are
    // a cost of this renderer, not of the page
    localStorage.setItem("procon-3d", "false");
  } catch {}
})()`;

await send("Network.enable", { maxResourceBufferSize: 50_000_000 });
await send("Page.enable");
await send("Runtime.enable");
await send("Page.addScriptToEvaluateOnNewDocument", { source: WATCH });
await send("Emulation.setDeviceMetricsOverride", {
  width: 1440,
  height: 900,
  deviceScaleFactor: 1,
  mobile: false,
});

// -------------------------------------------------------------- reporting

const failures = [];
let checked = 0;
/** One check's outcome */
function report(label, found) {
  checked++;
  if (found.length) {
    for (const text of found) failures.push(`${label}: ${text}`);
    console.log(`FAIL ${label}\n       ${found.join("\n       ")}`);
  } else console.log(`ok   ${label}`);
}

const ms = (seconds) => (seconds * 1000).toFixed(0);
/** A request's path without the host, long queries cut short */
function pathOf(url) {
  const u = new URL(url);
  const path = u.pathname + u.search;
  return path.length > 70 ? `${path.slice(0, 67)}…` : path;
}
const ofLab = (r) => r.url.startsWith(base);

/** Print the requests of `list` as a table, from `t0` (monotonic) */
function table(list, t0) {
  const sorted = [...list].sort((a, b) => a.start - b.start);
  const head = labUp ? "  lab +s" : "";
  console.log(`${head}   +ms   wait    body  st  request`);
  for (const r of sorted) {
    const lab = labUp
      ? ((epochOf(r.start) - labUp) / 1000).toFixed(1).padStart(8)
      : "";
    const wait = r.head ? ms(r.head - r.start) : r.failed ? "fail" : "…";
    const body = r.end ? ms(r.end - r.start) : "…";
    const status = r.status ?? (r.failed ? "x" : "…");
    const slow =
      ofLab(r) &&
      r.head &&
      r.status !== 202 &&
      (r.head - r.start) * 1000 > BUDGET_MS
        ? `  SLOW${phases(r.timing)}`
        : "";
    console.log(
      `${lab} ${ms(r.start - t0).padStart(6)} ${wait.padStart(6)} ${body.padStart(7)}  ${String(status).padStart(3)}  ${r.method} ${pathOf(r.url)}${r.failed ? ` (${r.failed})` : ""}${slow}`,
    );
  }
}

/** Where a slow request's time went, from the browser's timing: before
 * the connection, connecting, and from the request sent to the answer's
 * head (the lab's own time) */
function phases(timing) {
  if (!timing) return "";
  const before = Math.max(timing.connectStart, 0);
  const connect =
    timing.connectEnd >= 0 ? timing.connectEnd - timing.connectStart : 0;
  const lab = timing.receiveHeadersEnd - timing.sendEnd;
  return ` (queued ${before.toFixed(0)} ms, connecting ${connect.toFixed(0)} ms, the lab ${lab.toFixed(0)} ms)`;
}

/** The failures among `list`: requests of the lab answered late */
function slowOnes(list) {
  return [...list]
    .filter(
      (r) =>
        ofLab(r) &&
        r.head &&
        r.status !== 202 &&
        (r.head - r.start) * 1000 > BUDGET_MS,
    )
    .map(
      (r) =>
        `${r.method} ${pathOf(r.url)} answered ${r.status} after ${ms(r.head - r.start)} ms`,
    );
}

/** Wait until `expression` is true in the page, at most `ms`; the
 * monotonic protocol time it first was, or null */
async function until(expression, limit) {
  for (const t0 = Date.now(); Date.now() - t0 < limit; await sleep(100)) {
    if (await evaluate(`Boolean(${expression})`).catch(() => false))
      return Date.now();
  }
  return null;
}

// -------------------------------------------------------------------- run

/** The app whose requests are being recorded */
let currentApp = "studio";

/** When the lab first answered (epoch ms), with --wait */
let labUp = null;
if (WAIT) {
  // The browser's network stack starts with its first request: one that
  // fails at once, so the page's own are not the first
  await send("Page.navigate", { url: "about:blank" });
  await evaluate(
    `fetch("http://127.0.0.1:1/").then(() => "answered", (e) => String(e))`,
  );
  const t0 = Date.now();
  while (!(await labAnswers())) {
    if (Date.now() - t0 > WAIT_MS) {
      console.error(`No lab at ${base} within ${WAIT_MS / 1000} s`);
      await finish(2);
    }
    await sleep(20);
  }
  labUp = Date.now();
}

const navigatedAt = Date.now();
await send("Page.navigate", { url: `${base}/studio` });
// The Studio's panels filling in, as wall-clock times
const filled = {};
const marks = {
  "status rendered": `document.getElementById("input-rate").textContent !== "No input"`,
  "sessions counted": `document.getElementById("size-all").textContent !== "Counting…"`,
  "techniques counted": `document.querySelector("#tech-list .tech-count") && ![...document.querySelectorAll("#tech-list .tech-count")].some((e) => e.textContent === "…")`,
};
const deadline = navigatedAt + SETTLE_MS;
while (
  Date.now() < deadline &&
  Object.keys(filled).length < Object.keys(marks).length
) {
  for (const [name, expression] of Object.entries(marks)) {
    if (filled[name]) continue;
    if (await evaluate(`Boolean(${expression})`).catch(() => false))
      filled[name] = Date.now();
  }
  await sleep(100);
}
// A moment more for requests still under way to end
await sleep(1000);

if (!clock) {
  console.error("The page made no request");
  await finish(2);
}
const t0 = clock.ts - (epochOf(clock.ts) - navigatedAt) / 1000;
console.log(
  `\nStudio, asked for ${labUp ? `${navigatedAt - labUp} ms after the lab first answered` : "first"}:`,
);
table(
  [...requests.values()].filter((r) => r.app === "studio"),
  t0,
);
const at = (ts) => (ts === null ? "never" : `${ms(ts - t0)} ms`);
console.log(
  `\nDOMContentLoaded ${at(events.dom)}, load ${at(events.load)}, first status ${at(events.status)}`,
);
for (const [name, when] of Object.entries(marks)) {
  console.log(
    `  ${name}: ${filled[name] ? `${filled[name] - navigatedAt} ms` : `not within ${SETTLE_MS / 1000} s`}`,
  );
}
const longTasks = (await evaluate("window.__longTasks")) ?? [];
const origin = await evaluate("performance.timeOrigin");
if (longTasks.length) {
  console.log("Long tasks:");
  for (const task of longTasks)
    console.log(
      `  +${(origin + task.start - navigatedAt).toFixed(0)} ms: ${task.duration.toFixed(0)} ms`,
    );
}

report(
  "studio: every request of the lab answered within the budget",
  slowOnes([...requests.values()].filter((r) => r.app === "studio")),
);
report(
  "studio: the status arrived and rendered within 3 s",
  [
    events.status === null
      ? "no status frame"
      : (events.status - t0) * 1000 > 3000
        ? `first status after ${at(events.status)}`
        : null,
    filled["status rendered"]
      ? filled["status rendered"] - navigatedAt > 3000
        ? `rendered after ${filled["status rendered"] - navigatedAt} ms`
        : null
      : "the link's rate never rendered",
  ].filter(Boolean),
);
report(
  `studio: no long task over ${TASK_MS} ms`,
  longTasks
    .filter((t) => t.duration > TASK_MS)
    .map(
      (t) =>
        `${t.duration.toFixed(0)} ms at +${(origin + t.start - navigatedAt).toFixed(0)} ms`,
    ),
);
report("studio: the page threw nothing", errors.splice(0));

if (APPS_TOO) {
  for (const app of APPS) {
    currentApp = app;
    const shownAt = Date.now();
    await evaluate(
      `document.querySelector('.app-nav a[data-app="${app}"]').click()`,
    );
    await sleep(APP_MS);
    const own = [...requests.values()].filter((r) => r.app === app);
    const tApp = clock.ts - (epochOf(clock.ts) - shownAt) / 1000;
    console.log(`\n${app}:`);
    table(own, tApp);
    report(
      `${app}: every request of the lab answered within the budget`,
      slowOnes(own),
    );
    report(`${app}: the page threw nothing`, errors.splice(0));
  }
}

ws.close();
if (failures.length) {
  console.error(`\n${failures.length} failure(s) in ${checked} checks:`);
  for (const text of failures) console.error(`  ${text}`);
  await finish(1);
}
console.log(`\nAll ${checked} checks pass.`);
await finish(0);
