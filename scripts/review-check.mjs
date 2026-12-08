#!/usr/bin/env node
// Review page check: Cuttlefish's review page redraws with every frame
// while the video plays, every status of the lab's WebSocket and its own
// timers, and those redraws must leave the page's form controls alone
// unless something changed: a menu of one may be open meanwhile, and on
// X11 an open menu holds the pointer and keyboard, so a select whose
// options are written again while it is open can leave the whole desktop
// stuck (the spacing select of the neighbours strip did). Loads a test
// lab's review in headless Chrome (DevTools protocol over a WebSocket,
// Node 22+, no packages, as scripts/predictor-check.mjs does; software
// rendering only, never the GPU) and, paused and then playing, checks:
//
// - no redraw writes the value a form control, an option or a fieldset of
//   the Cuttlefish app already has, and no select gets its options again,
//   over several seconds with each select held open
// - a select opened by a click stays open meanwhile, and does not move
// - the strip's spacing (#cf-spacing) is the page's own segmented control,
//   never a native select (its popup is an X11 window of the browser's,
//   and one froze the desktop), and a click on one of its buttons takes
// - the page throws nothing
//
// Usage: node scripts/review-check.mjs <test lab url> <review id>
// e.g. node scripts/review-check.mjs http://127.0.0.1:8097 check-review
// The review should have a video of a few seconds and some comments. It
// only reads: nothing of the review is changed (playback and the menus
// are not saved). Exits 1 and lists every failure when a check fails.
import { spawn } from "node:child_process";
import { mkdtempSync, rmSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";

const [base, review] = process.argv.slice(2).filter((a) => !a.startsWith("--"));
if (!base || !review) {
  console.error(
    "usage: node scripts/review-check.mjs <test lab url> <review id>",
  );
  process.exit(2);
}
try {
  const response = await fetch(
    `${base.replace(/\/$/, "")}/api/cuttlefish/reviews/${review}`,
  );
  if (!response.ok) throw new Error(`${response.status}`);
} catch (error) {
  console.error(`No review ${review} at ${base} (${error.message})`);
  process.exit(2);
}
const lab = base.replace(/\/$/, "");

const sleep = (ms) => new Promise((resolve) => setTimeout(resolve, ms));

/** Seconds a select is held open while the page redraws */
const OPEN_S = 4;
/** The selects of the review page, by CSS selector */
const SELECTS = [
  "#cf-danmaku-style",
  "#cf-ctx",
  '#cf-player-controls [data-player="speed"]',
  '#cf-player-controls [data-player="overlay"]',
];

// ------------------------------------------------------------------ Chrome

const profile = mkdtempSync(join(tmpdir(), "procon-review-"));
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
    "--password-store=basic",
    "--autoplay-policy=no-user-gesture-required",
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
/** A click as a person's, at the middle of the first element `selector`
 * names */
async function click(selector) {
  const box = await evaluate(`(() => {
    const el = document.querySelector(${JSON.stringify(selector)});
    el.scrollIntoView({ block: "center" });
    const r = el.getBoundingClientRect();
    return { x: r.left + r.width / 2, y: r.top + r.height / 2 };
  })()`);
  for (const type of ["mousePressed", "mouseReleased"]) {
    await send("Input.dispatchMouseEvent", {
      type,
      x: box.x,
      y: box.y,
      button: "left",
      clickCount: 1,
    });
  }
}

// ------------------------------------------------------------- the writes

/** Runs in the page before its scripts: notes each write of the value a
 * form control, an option or a fieldset of the Cuttlefish app (or Stop
 * bot) already has, and each select given options again, while
 * `__checking`; the stored choices the page reads before it draws */
const WATCH = `(() => {
  try {
    localStorage.setItem("procon-lang", "en");
    localStorage.setItem("procon-guide-seen", "1");
  } catch {}
  window.__writes = [];
  window.__checking = false;
  const watched = (el) =>
    el instanceof Element &&
    el.matches("input, select, button, textarea, option, fieldset") &&
    Boolean(el.closest('[data-app-section="cuttlefish"], #bot-stop'));
  const name = (el) =>
    el.id ? "#" + el.id : el.localName + (el.dataset?.player ? "[data-player=" + el.dataset.player + "]" : el.value ? "[value=" + el.value + "]" : "");
  const note = (el, what) => {
    if (!window.__checking || !watched(el)) return;
    const where = new Error().stack.split("\\n").slice(3, 5)
      .map((line) => line.trim().replace(/^at /, "").replace(/\\(?https?:\\/\\/[^/]+\\//, "("))
      .join(" < ");
    window.__writes.push(name(el) + ": " + what + " (" + where + ")");
  };
  for (const [proto, prop] of [
    [HTMLInputElement.prototype, "checked"],
    [HTMLInputElement.prototype, "value"],
    [HTMLInputElement.prototype, "disabled"],
    [HTMLInputElement.prototype, "placeholder"],
    [HTMLSelectElement.prototype, "value"],
    [HTMLSelectElement.prototype, "selectedIndex"],
    [HTMLSelectElement.prototype, "disabled"],
    [HTMLButtonElement.prototype, "disabled"],
    [HTMLTextAreaElement.prototype, "value"],
    [HTMLTextAreaElement.prototype, "placeholder"],
    [HTMLFieldSetElement.prototype, "disabled"],
    [HTMLOptionElement.prototype, "selected"],
    [HTMLElement.prototype, "hidden"],
    [HTMLElement.prototype, "title"],
    [Node.prototype, "textContent"],
  ]) {
    const d = Object.getOwnPropertyDescriptor(proto, prop);
    Object.defineProperty(proto, prop, {
      ...d,
      set(value) {
        // A number given to a value is the same as its text
        const old = d.get.call(this);
        if (old === value || (prop === "value" && old === String(value)))
          note(this, prop + " = " + JSON.stringify(value) + " again");
        d.set.call(this, value);
      },
    });
  }
  const setAttribute = Element.prototype.setAttribute;
  Element.prototype.setAttribute = function (attr, value) {
    if (this.getAttribute(attr) === String(value)) note(this, attr + '="' + value + '" again');
    return setAttribute.call(this, attr, value);
  };
  for (const [proto, method] of [
    [Element.prototype, "replaceChildren"],
    [Element.prototype, "append"],
    [HTMLSelectElement.prototype, "add"],
  ]) {
    const f = proto[method];
    proto[method] = function (...args) {
      if (this instanceof HTMLSelectElement) note(this, method + "() of its options");
      return f.apply(this, args);
    };
  }
  const innerHTML = Object.getOwnPropertyDescriptor(Element.prototype, "innerHTML");
  Object.defineProperty(Element.prototype, "innerHTML", {
    ...innerHTML,
    set(value) {
      // A select, or a box holding one, rebuilt: its menu would close
      if (window.__checking && (this instanceof HTMLSelectElement || this.querySelector?.("select")))
        note(this.querySelector?.("select") ?? this, "innerHTML of a box with a select written");
      innerHTML.set.call(this, value);
    },
  });
})()`;

const errors = [];
handlers.set("Runtime.exceptionThrown", ({ exceptionDetails }) =>
  errors.push(exceptionDetails.exception?.description ?? exceptionDetails.text),
);
await send("Runtime.enable");
await send("Page.enable");
await send("Page.addScriptToEvaluateOnNewDocument", { source: WATCH });
await send("Emulation.setDeviceMetricsOverride", {
  width: 1440,
  height: 900,
  deviceScaleFactor: 1,
  mobile: false,
});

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

/** Wait until `expression` is true in the page, at most `ms` (the page may
 * still be loading: an error is a no) */
async function until(expression, ms = 15000) {
  for (const t0 = Date.now(); Date.now() - t0 < ms; await sleep(100)) {
    if (await evaluate(`Boolean(${expression})`).catch(() => false))
      return true;
  }
  return false;
}

/** Open each select by a click and hold it open while the page redraws:
 * it must stay open and in place, and nothing may be written again
 * meanwhile */
async function holdSelects(phase) {
  for (const selector of SELECTS) {
    const shown = await evaluate(
      `(() => { const el = document.querySelector(${JSON.stringify(selector)}); if (!el) return false; const r = el.getBoundingClientRect(); return r.width > 0 && r.height > 0 && !el.closest("[hidden]"); })()`,
    );
    const label = `${phase.padEnd(7)} ${selector} held open ${OPEN_S} s`;
    if (!shown) {
      // The overlay choice shows only for a video with labels
      console.log(`skip ${label}: not shown for this video`);
      continue;
    }
    await evaluate(
      `document.activeElement?.blur(); window.__writes = []; window.__checking = true`,
    );
    await click(selector);
    const at = await evaluate(
      `JSON.stringify(document.querySelector(${JSON.stringify(selector)}).getBoundingClientRect())`,
    );
    const found = [];
    const closed = [];
    const moved = [];
    for (let s = 0; s < OPEN_S * 4; s++) {
      await sleep(250);
      const state = await evaluate(
        `(() => { const el = document.querySelector(${JSON.stringify(selector)}); return [el.matches(":open"), JSON.stringify(el.getBoundingClientRect())]; })()`,
      );
      if (!state[0]) closed.push(s / 4);
      if (state[1] !== at) moved.push(s / 4);
    }
    if (closed.length) found.push(`closed after ${closed[0]} s of ${OPEN_S} s`);
    if (moved.length) found.push(`moved on the page after ${moved[0]} s`);
    const writes = await evaluate(
      "window.__checking = false; document.activeElement?.blur(); window.__writes",
    );
    // Each write once, with how often
    const counts = new Map();
    for (const w of writes) counts.set(w, (counts.get(w) ?? 0) + 1);
    for (const [w, n] of counts) found.push(`${n}x ${w}`);
    report(label, found);
    // Close the menu
    await send("Input.dispatchKeyEvent", {
      type: "keyDown",
      key: "Escape",
      code: "Escape",
      windowsVirtualKeyCode: 27,
    });
    await send("Input.dispatchKeyEvent", {
      type: "keyUp",
      key: "Escape",
      code: "Escape",
      windowsVirtualKeyCode: 27,
    });
    await sleep(200);
  }
}

// -------------------------------------------------------------------- run

await send("Page.navigate", { url: `${lab}/cuttlefish/review/${review}` });
const shown = await until(
  `!document.getElementById("cf-player").hidden && document.querySelector("#cf-player video")?.readyState >= 1`,
  20000,
);
report(
  "the review opens with its video",
  shown ? [] : ["the player did not show the video within 20 s"],
);
if (!shown) {
  console.log(errors.join("\n"));
  await finish(1);
}
// Let the page settle: the first status, the strip's thumbnails
await sleep(2000);

// The strip's spacing: the page's own control, and its buttons take
{
  const found = [];
  const native = await evaluate(
    `(() => { const el = document.getElementById("cf-spacing"); return !el ? "missing" : el.matches("select") || el.querySelector("select") ? "a native select" : el.querySelectorAll("[data-spacing]").length < 2 ? "fewer than two choices" : ""; })()`,
  );
  if (native) found.push(`#cf-spacing is ${native}`);
  else {
    const before = await evaluate(
      `JSON.stringify({ pressed: document.querySelector('#cf-spacing [aria-pressed="true"]')?.dataset.spacing ?? null, note: document.getElementById("cf-strip-note").textContent })`,
    );
    const was = JSON.parse(before);
    const other = was.pressed === "1" ? "2" : "1";
    await click(`#cf-spacing [data-spacing="${other}"]`);
    await sleep(500);
    const after = JSON.parse(
      await evaluate(
        `JSON.stringify({ pressed: document.querySelector('#cf-spacing [aria-pressed="true"]')?.dataset.spacing ?? null, note: document.getElementById("cf-strip-note").textContent })`,
      ),
    );
    if (after.pressed !== other)
      found.push(`clicking ${other} s left ${after.pressed} pressed`);
    if (after.note === was.note)
      found.push(
        `the strip note did not change from ${JSON.stringify(was.note)}`,
      );
    // Back to the spacing it had
    if (was.pressed) {
      await click(`#cf-spacing [data-spacing="${was.pressed}"]`);
      await sleep(300);
    }
  }
  report(
    "the strip's spacing is the page's own control and its buttons take",
    found,
  );
}

// Paused: the status and the timers redraw
await holdSelects("paused");
report("paused: the page threw nothing", errors.splice(0));

// Playing: every frame redraws too
await evaluate(
  `document.querySelector('#cf-player-controls [data-player="play"]').click()`,
);
const playing = await until(
  `!document.querySelector("#cf-player video").paused`,
  5000,
);
report(
  "the video plays",
  playing ? [] : ["the video did not start within 5 s"],
);
if (playing) {
  await holdSelects("playing");
  await evaluate(
    `document.querySelector('#cf-player-controls [data-player="play"]').click()`,
  );
}
report("playing: the page threw nothing", errors.splice(0));

ws.close();
if (failures.length) {
  console.error(`\n${failures.length} failure(s) in ${checked} checks:`);
  for (const text of failures) console.error(`  ${text}`);
  await finish(1);
}
console.log(`\nAll ${checked} checks pass.`);
await finish(0);
