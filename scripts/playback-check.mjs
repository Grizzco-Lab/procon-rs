#!/usr/bin/env node
// Playback check: the Inkspector's picture while it plays, with sound that is
// slow to come. The lab copies a segment's sound out of the whole video the
// first time it is asked for, which over the rclone mount takes a minute or two
// for a session its cache lacks (a 1.9 GB file took 36 s), and for all that time
// the picture must play on. Loads a test lab's session in headless Chrome
// (DevTools protocol over a WebSocket, Node 22+, no packages, as
// scripts/predictor-check.mjs does; software rendering only, never the GPU),
// holds the sound's request back and counts the frames really drawn:
//
// - without sound: no gap between draws over 200 ms, about 30 fps
// - sound held back: the picture plays on, and once it comes the frame follows
//   the sound's clock, at the same rate, nothing playing twice as fast
// - paused while the sound is held back: it stays paused, sound still on
// - paused and played again meanwhile: one rate, not two loops at once
//
// Usage: node scripts/playback-check.mjs <test lab url> <session> [segment]
// The session needs a sound track and over 60 s of video. It only reads. Exits 1
// and lists every failure when a check fails.
import { spawn } from "node:child_process";
import { mkdtempSync, rmSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";

const [base, session, segment = "video-01.mkv"] = process.argv.slice(2);
if (!base || !session) {
  console.error(
    "usage: node scripts/playback-check.mjs <test lab url> <session> [segment]",
  );
  process.exit(2);
}
const lab = base.replace(/\/$/, "");
const sleep = (ms) => new Promise((resolve) => setTimeout(resolve, ms));

/** How long the sound is held back, in ms */
const HOLD_MS = 8000;
/** The recording's frames per second */
const FPS = 30;

const profile = mkdtempSync(join(tmpdir(), "procon-playback-"));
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
    "--no-first-run",
    "--password-store=basic",
    "--autoplay-policy=no-user-gesture-required",
    "--window-size=1500,1000",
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
const answers = new Map();
/** Until when the sound's requests wait */
let holdUntil = 0;
ws.onmessage = ({ data }) => {
  const message = JSON.parse(data);
  if (message.id) {
    answers.get(message.id)?.(message);
    answers.delete(message.id);
  } else if (message.method === "Fetch.requestPaused") {
    const { requestId } = message.params;
    setTimeout(
      () => send("Fetch.continueRequest", { requestId }),
      Math.max(0, holdUntil - Date.now()),
    );
  }
};
function send(method, params = {}) {
  return new Promise((resolve) => {
    const id = ++nextId;
    answers.set(id, resolve);
    ws.send(JSON.stringify({ id, method, params }));
  });
}
async function evaluate(expression) {
  const { result } = await send("Runtime.evaluate", {
    expression,
    returnByValue: true,
    awaitPromise: true,
  });
  if (result.exceptionDetails)
    throw new Error(result.exceptionDetails.exception?.description);
  return result.result.value;
}

await send("Page.enable");
await send("Runtime.enable");
await send("Network.enable");
await send("Network.setCacheDisabled", { cacheDisabled: true });
await send("Fetch.enable", {
  patterns: [{ urlPattern: "*/api/inspect/audio*" }],
});
await send("Page.addScriptToEvaluateOnNewDocument", {
  source: `window.draws = [];
    const drawImage = CanvasRenderingContext2D.prototype.drawImage;
    CanvasRenderingContext2D.prototype.drawImage = function (image, ...rest) {
      if (image instanceof HTMLImageElement && this.canvas.width >= 300)
        window.draws.push(performance.now());
      return drawImage.call(this, image, ...rest);
    };`,
});

const failures = [];
function check(name, ok, detail) {
  console.log(`${ok ? "ok  " : "FAIL"} ${name}: ${detail}`);
  if (!ok) failures.push(name);
}

/** Open the session at frame `n` with sound on or off, ready to play */
async function open(n, sound) {
  await send("Page.navigate", {
    url: `${lab}/inspect/${session}?seg=${segment}&n=${n}`,
  });
  for (let i = 0; i < 100; i++) {
    await sleep(100);
    if (
      await evaluate(
        "typeof framePlayer !== 'undefined' && framePlayer.frames > 0",
      )
    )
      break;
  }
  await sleep(1000);
  await evaluate(`framePlayer.sound = ${sound}; framePlayer.markSound(); 0`);
}

/** What was drawn over the last `ms`: draws, the longest gap in ms, frames moved */
async function watch(ms) {
  const start = await evaluate(
    "window.draws.length = 0; [performance.now(), framePlayer.frame]",
  );
  await sleep(ms);
  const [draws, now, frame] = await evaluate(
    "[window.draws, performance.now(), framePlayer.frame]",
  );
  const times = [start[0], ...draws, now];
  const gap = Math.max(...times.slice(1).map((t, i) => t - times[i]));
  const seconds = (now - start[0]) / 1000;
  return {
    fps: draws.length / seconds,
    moved: (frame - start[1]) / seconds,
    gap: Math.round(gap),
  };
}
const about = ({ fps, moved, gap }) =>
  `${fps.toFixed(1)} draws/s, ${moved.toFixed(1)} frames/s, longest gap ${gap} ms`;
const atRate = (rate) => rate > FPS * 0.8 && rate < FPS * 1.2;

// Without sound
await open(600, false);
await evaluate("framePlayer.play(); 0");
await sleep(1000);
let seen = await watch(10_000);
check("no sound", atRate(seen.fps) && seen.gap < 200, about(seen));

// The sound held back, then given
await open(1000, true);
holdUntil = Date.now() + HOLD_MS;
await evaluate("framePlayer.play(); 0");
seen = await watch(HOLD_MS - 1000);
check(
  "picture plays while the sound is held back",
  atRate(seen.moved) && seen.gap < 500,
  about(seen),
);
await sleep(2500);
seen = await watch(6000);
const [frame, heard, paused] = await evaluate(
  "[framePlayer.frame, framePlayer.audio.currentTime * framePlayer.fps, framePlayer.audio.paused]",
);
check("one rate once the sound came", atRate(seen.moved), about(seen));
check(
  "the frame follows the sound",
  !paused && Math.abs(frame - heard) < FPS / 2,
  `frame ${frame}, the sound at frame ${heard.toFixed(0)}, paused ${paused}`,
);

// Paused while the sound is held back
await open(1500, true);
holdUntil = Date.now() + 3000;
await evaluate("framePlayer.play(); 0");
await sleep(1000);
await evaluate("framePlayer.toggle(); 0");
await sleep(3500);
seen = await watch(1500);
const [playing, sound] = await evaluate(
  "[framePlayer.playing, framePlayer.sound]",
);
check(
  "stays paused with the sound on",
  !playing && sound && seen.moved === 0,
  `playing ${playing}, sound ${sound}, ${about(seen)}`,
);

// Paused and played again while the sound is held back
await open(2000, true);
holdUntil = Date.now() + 6000;
await evaluate("framePlayer.play(); 0");
await sleep(500);
await evaluate("framePlayer.toggle(); framePlayer.toggle(); 0");
await sleep(200);
seen = await watch(3000);
check("one rate after pause and play", atRate(seen.moved), about(seen));

console.log(
  failures.length ? `${failures.length} failed` : "playback check passed",
);
await finish(failures.length ? 1 : 0);
