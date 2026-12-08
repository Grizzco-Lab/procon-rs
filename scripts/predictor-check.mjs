#!/usr/bin/env node
// Predictor check: while AgentZero runs, the Predictor renders its run with
// every poll (twice a second) and every socket status, and those renders
// must leave the form alone unless something changed: a menu of it may be
// open meanwhile. Loads a test lab in headless Chrome (DevTools
// protocol over a WebSocket, Node 22+, no packages, as
// scripts/layout-check.mjs does) with AgentZero shown running on the live
// capture: the lab's online status gets a run put in as the page reads it,
// and its checkpoint list the plan choice, so no AgentZero is needed; the
// rest is the lab's own. In the online model and in the IDM's it checks:
//
// - no render writes the value a form control, an option or a fieldset
//   already has, and no select gets its options again, over several polls
// - a select opened by a click stays open meanwhile
// - the page throws nothing
//
// and in the online setup, that how AgentZero follows its plans, "Record bot
// runs" and the d-pad mask show the lab's settings, a click on each saves it
// (the lab's status says so after the next poll), and the plan choice greys
// out for a checkpoint without plans.
//
// Usage: node scripts/predictor-check.mjs <test lab url>
// e.g. node scripts/predictor-check.mjs http://127.0.0.1:8097
// Never the lab in use: it changes those three settings, then sets them back.
// Exits 1 and lists every failure when a check fails.
import { spawn } from "node:child_process";
import { mkdtempSync, rmSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";

const base = process.argv
  .slice(2)
  .find((a) => !a.startsWith("--"))
  ?.replace(/\/$/, "");
if (!base) {
  console.error("usage: node scripts/predictor-check.mjs <test lab url>");
  process.exit(2);
}
/** The lab's own answer to a GET, read here (never through the page) */
async function lab(path) {
  const response = await fetch(`${base}${path}`);
  if (!response.ok) throw new Error(`${path}: ${response.status}`);
  return response.json();
}
let original;
try {
  original = await lab("/api/predictor/online/status");
} catch (error) {
  console.error(`No lab at ${base} (${error.message})`);
  process.exit(2);
}

const sleep = (ms) => new Promise((resolve) => setTimeout(resolve, ms));

/** Seconds a select is held open while the page polls */
const OPEN_S = 3;
/** The selects opened, per model */
const SELECTS = {
  policy: ["p-kind", "p-ckpt"],
  idm: ["p-kind", "p-ckpt", "p-span"],
};

// ------------------------------------------------------------------ Chrome

const profile = mkdtempSync(join(tmpdir(), "procon-predictor-"));
const port = 9400 + Math.floor(Math.random() * 500);
const chrome = spawn(
  process.env.CHROME ?? "google-chrome-stable",
  [
    "--headless=new",
    "--hide-scrollbars",
    "--mute-audio",
    "--disable-notifications",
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
/** A click as a person's, at the middle of the element with `id` */
async function click(id) {
  const box = await evaluate(`(() => {
    const el = document.getElementById(${JSON.stringify(id)});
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

// ------------------------------------------------ AgentZero, as if running

/** The checkpoints the check names: one with plans, one without */
let withPlans;
let withoutPlans;
/** The run's plan choice, as when it started */
const runPlan = original.plan?.choice ?? "commit";
let frames = 0;

/** The lab's online status with a run on the live capture put in */
function statusWithRun(data) {
  frames += 15;
  data.run = {
    id: "predictor-check",
    state: "running",
    live: true,
    loading: false,
    title: "Live capture",
    checkpoint: withPlans,
    device: "cpu",
    cpu: true,
    plan_choice: runPlan,
    frames,
    seen: frames,
    lead: 0,
    skipped: 0,
    direct: false,
    stopping: false,
    error: null,
    stored: null,
    command: "agentzero-play (scripts/predictor-check.mjs)",
    log: [`${frames} frames`],
    timings: {
      rate: 30,
      model: { median: 20 + (frames % 7), p99: 40 },
      total: { median: 40 + (frames % 5), p99: 80 },
    },
  };
  return data;
}

/** The lab's checkpoint list as agentzero-play with --select gives it */
function checkpointsWithPlans(data) {
  data.capabilities = {
    ...data.capabilities,
    error: null,
    json: true,
    shared: true,
    select: true,
  };
  data.input ||= "predictor-check";
  const list = (data.checkpoints ??= []);
  if (!list.some((c) => c.plans))
    list.unshift({ name: "check-plans", modified_ms: Date.now(), plans: 8 });
  if (!list.some((c) => !c.plans))
    list.push({ name: "check-flat", modified_ms: Date.now(), plans: null });
  withPlans ??= list.find((c) => c.plans).name;
  withoutPlans ??= list.find((c) => !c.plans).name;
  return data;
}
// Named before the page asks: its first status may come before the list
checkpointsWithPlans(await lab("/api/predictor/online/checkpoints"));

handlers.set(
  "Fetch.requestPaused",
  async ({ requestId, request, responseStatusCode, responseHeaders }) => {
    const reply = await send("Fetch.getResponseBody", { requestId });
    const { body, base64Encoded } = reply.result;
    let data = JSON.parse(
      base64Encoded ? Buffer.from(body, "base64").toString() : body,
    );
    data = new URL(request.url).pathname.endsWith("/status")
      ? statusWithRun(data)
      : checkpointsWithPlans(data);
    await send("Fetch.fulfillRequest", {
      requestId,
      responseCode: responseStatusCode,
      responseHeaders: responseHeaders.filter(
        (h) => !/^content-(length|encoding)$/i.test(h.name),
      ),
      body: Buffer.from(JSON.stringify(data)).toString("base64"),
    });
  },
);
await send("Fetch.enable", {
  patterns: ["status", "checkpoints*"].map((path) => ({
    urlPattern: `${base}/api/predictor/online/${path}`,
    requestStage: "Response",
  })),
});

// ------------------------------------------------------------- the writes

/** Runs in the page before its scripts: notes each write of the value a
 * form control, an option or a fieldset of the Predictor (or Stop bot)
 * already has, and each select given options again, while `__checking` */
const WATCH = `(() => {
  window.__writes = [];
  window.__checking = false;
  const watched = (el) =>
    el instanceof Element &&
    el.matches("input, select, button, textarea, option, fieldset") &&
    Boolean(el.closest('[data-app-section="predictor"], #bot-stop'));
  const name = (el) =>
    el.id ? "#" + el.id : el.localName + (el.value ? "[value=" + el.value + "]" : "");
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
    [HTMLSelectElement.prototype, "value"],
    [HTMLSelectElement.prototype, "selectedIndex"],
    [HTMLSelectElement.prototype, "disabled"],
    [HTMLButtonElement.prototype, "disabled"],
    [HTMLTextAreaElement.prototype, "value"],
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
async function until(expression, ms = 10000) {
  for (const t0 = Date.now(); Date.now() - t0 < ms; await sleep(100)) {
    if (await evaluate(`Boolean(${expression})`).catch(() => false))
      return true;
  }
  return false;
}

/** Open each select by a click and hold it open over the polls: it must
 * stay open, and nothing may be written again meanwhile */
async function holdSelects(model) {
  for (const id of SELECTS[model]) {
    await evaluate(
      `document.activeElement?.blur(); window.__writes = []; window.__checking = true`,
    );
    await click(id);
    const found = [];
    const closed = [];
    for (let s = 0; s < OPEN_S * 4; s++) {
      await sleep(250);
      if (
        !(await evaluate(`document.getElementById("${id}").matches(":open")`))
      )
        closed.push(s / 4);
    }
    if (closed.length)
      found.push(`closed after ${closed[0]} s of ${OPEN_S} s while polling`);
    const writes = await evaluate(
      "window.__checking = false; document.activeElement?.blur(); window.__writes",
    );
    // Each write once, with how often
    const counts = new Map();
    for (const w of writes) counts.set(w, (counts.get(w) ?? 0) + 1);
    for (const [w, n] of counts) found.push(`${n}x ${w}`);
    report(`${model.padEnd(6)} #${id} held open ${OPEN_S} s`, found);
  }
}

// -------------------------------------------------------------------- run

// The model is a stored choice; set it before the page reads it
await send("Page.navigate", { url: `${base}/icons/` });
await sleep(300);
await evaluate(
  `localStorage.setItem("procon-lang", "en");
   localStorage.setItem("procon-guide-seen", "1");
   localStorage.setItem("procon-predictor-model", "policy")`,
);
await send("Page.navigate", { url: `${base}/predictor/online` });
const shown = await until(
  `!document.getElementById("po-run").hidden && !document.getElementById("po-plans").hidden`,
);
report("policy AgentZero shown running, with the plan choice", [
  ...(shown ? [] : ["#po-run or #po-plans not shown within 10 s"]),
]);
await sleep(1500);

// AgentZero online: its form while the run polls
await holdSelects("policy");

// The setup shows the lab's settings and saves a click on each
const setup = `(() => {
  const plan = document.querySelector('#po-plans input[name="po-plan"]:checked')?.value;
  return { plan, record: document.getElementById("po-record").checked,
    dpad: document.getElementById("po-block-dpad").checked,
    plansDisabled: document.getElementById("po-plans").disabled,
    planNote: document.getElementById("po-plan-note").hidden ? "" : document.getElementById("po-plan-note").textContent };
})()`;
let now = await evaluate(setup);
let status = await lab("/api/predictor/online/status");
report("policy setup shows the lab's settings", [
  ...(now.plan === (status.plan?.choice ?? "commit")
    ? []
    : [`plan ${now.plan}, the lab's ${status.plan?.choice}`]),
  ...(now.record === (status.record?.enabled !== false)
    ? []
    : [`Record bot runs ${now.record}, the lab's ${status.record?.enabled}`]),
  ...(now.dpad === status.bot?.limits?.block_dpad
    ? []
    : [
        `d-pad blocked ${now.dpad}, the lab's ${status.bot?.limits?.block_dpad}`,
      ]),
]);

/** Click a control, then after two polls compare the page and the lab */
async function save(label, id, read) {
  const before = await evaluate(setup);
  await click(id);
  await sleep(1200);
  const after = await evaluate(setup);
  const lab_ = read(await lab("/api/predictor/online/status"));
  const page = read(after, true);
  const found = [];
  if (page === read(before, true)) found.push(`the page still shows ${page}`);
  if (lab_ !== page) found.push(`the page shows ${page}, the lab has ${lab_}`);
  report(`policy ${label} saved`, found);
  return after;
}
const otherPlan = now.plan === "smooth" ? "best" : "smooth";
await evaluate(
  `document.querySelector('#po-plans input[value="${otherPlan}"]').id = "check-plan"`,
);
now = await save("plan choice", "check-plan", (s, page) =>
  page ? s.plan : (s.plan?.choice ?? "commit"),
);
report("policy a plan choice for the next start is noted", [
  ...(now.planNote ? [] : ["no note while the run follows another plan"]),
]);
await save("Record bot runs", "po-record", (s, page) =>
  page ? s.record : s.record?.enabled !== false,
);
await save("d-pad mask", "po-block-dpad", (s, page) =>
  page ? s.dpad : s.bot?.limits?.block_dpad,
);

// Set back what the check changed (the page saves it as a click would)
await evaluate(`(async () => {
  const post = (path, body) => fetch("/api/predictor/online/" + path, {
    method: "POST", headers: { "content-type": "application/json" },
    body: JSON.stringify(body) }).then((r) => r.json());
  await post("plan", { choice: ${JSON.stringify(original.plan?.choice ?? "commit")} });
  await post("record", { enabled: ${JSON.stringify(original.record?.enabled !== false)} });
  await post("limits", ${JSON.stringify(original.bot?.limits ?? {})});
})()`);
status = await lab("/api/predictor/online/status");
report("policy the lab's settings set back", [
  ...(JSON.stringify([
    status.plan,
    status.record?.enabled,
    status.bot?.limits,
  ]) ===
  JSON.stringify([
    original.plan,
    original.record?.enabled,
    original.bot?.limits,
  ])
    ? []
    : ["plan, Record bot runs or the limits differ from before the check"]),
]);

// A checkpoint without plans: the choice stands, but greys out with a note
await evaluate(`(() => {
  const select = document.getElementById("p-ckpt");
  select.value = ${JSON.stringify(withoutPlans)};
  select.dispatchEvent(new Event("change"));
})()`);
await sleep(1500);
now = await evaluate(setup);
report(`policy a checkpoint without plans (${withoutPlans}) greys the choice`, [
  ...(now.plansDisabled ? [] : ["#po-plans not disabled"]),
  ...(now.planNote ? [] : ["no note"]),
]);

// The IDM's form while AgentZero's run still polls, once its checkpoints
// are in (agentzero-predict's --help may take seconds) and the form has
// opened what it names
await evaluate(`document.querySelector('[data-model="idm"]').click()`);
const idm = await until(
  `document.getElementById("p-ckpt").dataset.model === "idm"`,
  60000,
);
report("idm    its checkpoints listed", [
  ...(idm ? [] : ["no IDM checkpoints within 60 s"]),
]);
await sleep(2000);
await holdSelects("idm");

report("page threw nothing", errors);

ws.close();
if (failures.length) {
  console.error(`\n${failures.length} failure(s) in ${checked} checks:`);
  for (const text of failures) console.error(`  ${text}`);
  await finish(1);
}
console.log(`\nAll ${checked} checks pass.`);
await finish(0);
