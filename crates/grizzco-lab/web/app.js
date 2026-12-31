// Grizzco Lab's dashboard: live controller view, recording controls, stats
"use strict";

const $ = (id) => document.getElementById(id);

// ------------------------------------------------------------------ requests

// Every request of the page to the lab takes its turn in one queue. The
// page has six connections to the lab (HTTP/1.1), shared by every app: a
// few slow answers, or a burst of pictures, would hold every other request
// up, and the whole page with them. So at most REQUESTS_AT_ONCE run at a
// time, whole bodies included: changes (POST, PUT, DELETE) at once, then
// the open app's requests, its pictures (`priority: "low"`) after its data,
// then the rest; the last place is kept for the open app's data, so slow
// pictures never hold it up. A GET belongs to the app open when it was
// asked; leaving that app aborts it, queued or under way (one
// AbortController per app), so the next app never waits for the one left:
// its promise rejects with an AbortError (`isAbort`) and the app asks again
// when shown. The page's own requests (`keep: true`, such as the icons, or
// asked before an app is open) are never aborted. A GET the lab answers
// with 202 (still reading: it answers at once and works on a thread) is
// asked again every ASK_AGAIN_MS until it answers. A caller may add a
// signal of its own.

/** Requests to the lab running at once; the browser's other two
 * connections stay free for the video and what the page loads itself */
const REQUESTS_AT_ONCE = 4;
/** How soon a request the lab answered with 202 is asked again, in ms: a
 * 202 costs the lab nothing, and what it made waits half this on average */
const ASK_AGAIN_MS = 500;

const requests = {
  /** Running now */
  running: 0,
  /** Waiting: { change, low, app, signal, run } */
  queue: [],
  /** Each app's AbortController for its GETs */
  apps: new Map(),
};

/** The browser's own fetch */
const pageFetch = window.fetch.bind(window);

/** Whether an error is a request aborted: its app was left */
const isAbort = (error) => error?.name === "AbortError";

// A request aborted by leaving its app is expected, not an error to report
window.addEventListener("unhandledrejection", (event) => {
  if (isAbort(event.reason)) event.preventDefault();
});

/** The signal of `app`'s GETs */
function appSignal(app) {
  let controller = requests.apps.get(app);
  if (!controller) {
    controller = new AbortController();
    requests.apps.set(app, controller);
  }
  return controller.signal;
}

/** A request's turn: 0 a change, 1 the open app's data, 2 its pictures and
 * the page's own requests, 3 another app's */
function requestRank(job) {
  if (job.change) return 0;
  if (!job.app) return 2;
  if (job.app !== document.documentElement.dataset.app) return 3;
  return job.low ? 2 : 1;
}

/** Start waiting requests while there is room, the best turn first; a
 * change never waits, and only the open app's data takes the last place */
function nextRequests() {
  for (;;) {
    let best = -1;
    for (let i = 0; i < requests.queue.length; i++) {
      const job = requests.queue[i];
      if (job.signal?.aborted || job.change) {
        best = i;
        break;
      }
      if (best < 0 || requestRank(job) < requestRank(requests.queue[best]))
        best = i;
    }
    if (best < 0) return;
    const job = requests.queue[best];
    const places =
      requestRank(job) <= 1 ? REQUESTS_AT_ONCE : REQUESTS_AT_ONCE - 1;
    const room = requests.running < places;
    if (!room && !job.change && !job.signal?.aborted) return;
    requests.queue.splice(best, 1);
    job.run();
  }
}

window.fetch = function fetch(input, init = {}) {
  const method = String(init.method ?? input?.method ?? "GET").toUpperCase();
  const change = method !== "GET" && method !== "HEAD";
  // The app it belongs to: none for a change or the page's own request
  const app =
    change || init.keep ? "" : (document.documentElement.dataset.app ?? "");
  const own = init.signal;
  const signal = !app
    ? own
    : own && AbortSignal.any
      ? AbortSignal.any([own, appSignal(app)])
      : (own ?? appSignal(app));
  const job = { change, low: init.priority === "low", app, signal };
  return new Promise((resolve, reject) => {
    const attempt = () => {
      requests.queue.push({
        ...job,
        run: async () => {
          if (signal?.aborted) return reject(signal.reason);
          requests.running++;
          try {
            const response = await pageFetch(input, { ...init, signal });
            // The whole body, so the connection is free once counted out
            const empty = [204, 205, 304].includes(response.status);
            const body = empty ? null : await response.blob();
            const answer = new Response(body, {
              status: response.status,
              statusText: response.statusText,
              headers: response.headers,
            });
            if (response.status === 202 && !change)
              setTimeout(attempt, ASK_AGAIN_MS);
            else resolve(answer);
          } catch (error) {
            reject(error);
          } finally {
            requests.running--;
            nextRequests();
          }
        },
      });
      nextRequests();
    };
    attempt();
  });
};

// Leaving an app aborts its GETs; the new app's requests go first
window.addEventListener("app-route", ({ detail }) => {
  for (const [app, controller] of requests.apps) {
    if (app === detail.app) continue;
    controller.abort(new DOMException(`left ${app}`, "AbortError"));
    requests.apps.delete(app);
  }
  nextRequests();
});

/** An image of the lab through the queue (see above), as an object URL of
 * its bytes, for pictures that come in numbers (frames, thumbnails): they
 * take their turn after the app's data and stop when it is left. `signal`
 * may abort it sooner; the caller revokes the URL when done with it. */
async function imageUrl(url, signal) {
  const response = await fetch(url, { priority: "low", signal });
  if (!response.ok) throw new Error(`${response.status} ${url}`);
  return URL.createObjectURL(await response.blob());
}

/** The pictures of a list (`img[data-src]` in `root`) through the queue
 * (`imageUrl`), each once it comes into view, as `loading="lazy"` would
 * load it: a list of thumbnails never takes the page's connections. One
 * whose app is left meanwhile loads when seen again. Returns what lets
 * them go, for when the list is drawn again. */
function lazyImages(root) {
  const urls = [];
  const watch = new IntersectionObserver(
    (seen) => {
      for (const { target: img, isIntersecting } of seen) {
        if (!isIntersecting || img.dataset.loading) continue;
        img.dataset.loading = "1";
        imageUrl(img.dataset.src).then(
          (url) => {
            urls.push(url);
            watch.unobserve(img);
            img.src = url;
          },
          (error) => {
            delete img.dataset.loading;
            if (!isAbort(error)) watch.unobserve(img);
          },
        );
      }
    },
    // A little before they show
    { rootMargin: "200px 0px" },
  );
  for (const img of root.querySelectorAll("img[data-src]")) watch.observe(img);
  return () => {
    watch.disconnect();
    for (const url of urls) URL.revokeObjectURL(url);
  };
}

// ---------------------------------------------------------------- formatting

const UNITS = ["B", "KB", "MB", "GB", "TB"];

/** 1536 -> "1.5 KB" (decimal units, like `df -H`) */
function formatBytes(bytes) {
  let value = bytes;
  let unit = 0;
  while (value >= 1000 && unit < UNITS.length - 1) {
    value /= 1000;
    unit += 1;
  }
  const digits = unit === 0 || value >= 100 ? 0 : 1;
  return `${value.toFixed(digits)} ${UNITS[unit]}`;
}

/** 83000 -> "00:01:23" */
function formatClock(ms) {
  const total = Math.floor(ms / 1000);
  const pad = (n) => String(n).padStart(2, "0");
  return `${pad(Math.floor(total / 3600))}:${pad(Math.floor(total / 60) % 60)}:${pad(total % 60)}`;
}

/** Rough duration for "time left" notes */
function formatSpan(seconds) {
  if (seconds >= 2 * 86400) return `${Math.round(seconds / 86400)} days`;
  if (seconds >= 2 * 3600) return `${Math.round(seconds / 3600)} hours`;
  return `${Math.max(1, Math.round(seconds / 60))} min`;
}

/** Signed integer with a real minus sign, e.g. "−12" */
const signed = (n) => (n < 0 ? `−${Math.abs(n)}` : String(n));

// ------------------------------------------------------ style proposal picker

// Style and layout are remembered per browser, so a phone and a desktop can differ
const root = document.documentElement;

function setView(key, value) {
  root.dataset[key] = value;
  try {
    localStorage.setItem(`procon-${key}`, value);
  } catch {
    // Private windows may refuse storage; the choice still applies until reload
  }
  markView();
}

function markView() {
  for (const button of document.querySelectorAll("[data-pick]")) {
    button.setAttribute(
      "aria-pressed",
      String(button.dataset.pick === root.dataset.theme),
    );
  }
  for (const button of document.querySelectorAll("[data-pick-layout]")) {
    button.setAttribute(
      "aria-pressed",
      String(button.dataset.pickLayout === root.dataset.layout),
    );
  }
  for (const button of document.querySelectorAll("[data-pick-nav]")) {
    button.setAttribute(
      "aria-pressed",
      String(button.dataset.pickNav === root.dataset.nav),
    );
  }
  const expanded = root.dataset.rail === "expanded";
  for (const button of document.querySelectorAll("[data-pick-rail]")) {
    button.setAttribute(
      "aria-pressed",
      String((button.dataset.pickRail === "expanded") === expanded),
    );
  }
  for (const button of document.querySelectorAll("[data-toggle-rail]")) {
    button.title = t(expanded ? "view.rail.collapse" : "view.rail.expand");
    button.setAttribute("aria-expanded", String(expanded));
  }
}

for (const button of document.querySelectorAll("[data-pick]")) {
  button.addEventListener("click", () => setView("theme", button.dataset.pick));
}
for (const button of document.querySelectorAll("[data-pick-layout]")) {
  button.addEventListener("click", () =>
    setView("layout", button.dataset.pickLayout),
  );
}
for (const button of document.querySelectorAll("[data-pick-nav]")) {
  button.addEventListener("click", () =>
    setView("nav", button.dataset.pickNav),
  );
}
// The rail is compact (icons) or expanded (icons with names); the chevron
// at its foot flips it
for (const button of document.querySelectorAll("[data-pick-rail]")) {
  button.addEventListener("click", () =>
    setView("rail", button.dataset.pickRail),
  );
}
for (const button of document.querySelectorAll("[data-toggle-rail]")) {
  button.addEventListener("click", () =>
    setView("rail", root.dataset.rail === "expanded" ? "compact" : "expanded"),
  );
}
markView();

// ------------------------------------------------------------------ apps

// One page, several apps, each at its own path (see appUrl): /studio (also
// /), /inspect, /cuttlefish, /vision, /predictor, /pipeline and /catalog, with the
// app's state after it. Switching only shows another section, so the socket, preview and
// capture keep running; the History API keeps the address, and back and
// forward move between app states. The server answers every app path with
// this page.
const APPS = [
  "studio",
  "inspect",
  "cuttlefish",
  "vision",
  "predictor",
  "pipeline",
  "catalog",
];

/** Cuttlefish's views besides the reviews, each at /cuttlefish/<view> */
const CUTTLEFISH_VIEWS = ["translate", "knowledge", "pedia"];

/**
 * The path of an app's state. `state` (URLSearchParams or an object) holds
 * the keys the apps read; those naming what is open go in the path, the rest
 * (a frame, a time, options) in the query:
 *
 * - `/studio`
 * - `/inspect`, `/inspect/<session>?seg=&n=&delay=&pred=&label=1` (`s`)
 * - `/cuttlefish`, `/cuttlefish/translate`, `/cuttlefish/knowledge`,
 *   `/cuttlefish/pedia` (`view`), `/cuttlefish/pedia/<term id>` (`view`,
 *   `term`), `/cuttlefish/review/<id>?t=` (`r`),
 *   `/cuttlefish/video?kind=&ref=&start_s=&end_s=&t=` (a video not reviewed
 *   yet)
 * - `/vision`, `/vision/<session>?seg=&n=` (`s`)
 * - `/predictor`, `/predictor/<video key>/<checkpoint>?t=` (`key`, `ckpt`),
 *   `/predictor/online` (`view`: AgentZero running online)
 * - `/pipeline`
 * - `/catalog`, `/catalog/<file>` (`page`)
 */
function appUrl(app, state = {}) {
  const query = new URLSearchParams(state);
  const take = (key) => {
    const value = query.get(key);
    query.delete(key);
    return value;
  };
  const segments = [app];
  if (app === "inspect" || app === "vision") {
    const session = take("s");
    if (session) segments.push(session);
  } else if (app === "catalog") {
    const page = take("page");
    if (page) segments.push(page);
  } else if (app === "predictor" && query.get("view") === "online") {
    segments.push(take("view"));
  } else if (app === "predictor" && query.get("key") && query.get("ckpt")) {
    segments.push(take("key"), take("ckpt"));
  } else if (app === "cuttlefish") {
    const view = take("view");
    const review = take("r");
    const term = view === "pedia" ? take("term") : null;
    if (review) segments.push("review", review);
    else if (CUTTLEFISH_VIEWS.includes(view)) segments.push(view);
    if (term) segments.push(term);
    else if (query.get("kind")) segments.push("video");
  }
  const search = query.toString();
  const path = segments.map(encodeURIComponent).join("/");
  return `/${path}${search ? `?${search}` : ""}`;
}

/** The app a URL (or `location`) shows and its state, the reverse of
 * appUrl */
function routeOf(url) {
  let parts;
  try {
    parts = url.pathname.split("/").filter(Boolean).map(decodeURIComponent);
  } catch {
    parts = [];
  }
  const app = APPS.includes(parts[0]) ? parts[0] : "studio";
  const state = new URLSearchParams(url.search);
  const rest = parts.slice(1);
  if (!rest.length) return { app, state };
  if (app === "inspect" || app === "vision") {
    state.set("s", rest.join("/"));
  } else if (app === "catalog") {
    state.set("page", rest.join("/"));
  } else if (app === "predictor" && rest.length === 1 && rest[0] === "online") {
    state.set("view", "online");
  } else if (app === "predictor" && rest.length > 1) {
    state.set("key", rest[0]);
    state.set("ckpt", rest.slice(1).join("/"));
  } else if (app === "cuttlefish") {
    if (rest[0] === "review" && rest.length > 1)
      state.set("r", rest.slice(1).join("/"));
    else if (CUTTLEFISH_VIEWS.includes(rest[0])) {
      state.set("view", rest[0]);
      if (rest[0] === "pedia" && rest.length > 1)
        state.set("term", rest.slice(1).join("/"));
    }
  }
  return { app, state };
}

/** A link from before paths (`#inspect/s=…&n=…`) as its path, or null; the
 * page's own query (`?theme=`) is kept */
function urlOfHash(hash) {
  const match = /^#([a-z]+)(?:\/(.*))?$/.exec(hash);
  if (!match || !APPS.includes(match[1])) return null;
  const state = new URLSearchParams(location.search);
  for (const [key, value] of new URLSearchParams(match[2] ?? "")) {
    state.set(key, value);
  }
  return appUrl(match[1], state);
}

/** Where an app's link leads: its view as the app stored it (a path, or a
 * hash from before paths), else the app's first page */
function storedView(app, stored) {
  const url = stored?.startsWith("#") ? urlOfHash(stored) : stored;
  if (!url?.startsWith("/")) return `/${app}`;
  return routeOf(new URL(url, location.origin)).app === app ? url : `/${app}`;
}

/** Show the app the address names and tell it the rest of its state */
function routeApp() {
  const { app, state } = routeOf(location);
  root.dataset.app = app;
  for (const section of document.querySelectorAll("[data-app-section]")) {
    section.hidden = section.dataset.appSection !== app;
  }
  for (const link of document.querySelectorAll(".app-nav [data-app]")) {
    if (link.dataset.app === app) link.setAttribute("aria-current", "page");
    else link.removeAttribute("aria-current");
  }
  window.dispatchEvent(
    new CustomEvent("app-route", { detail: { app, state } }),
  );
}

/** Go to an app path in the page, never reloading it: a new history entry,
 * or with `replace` in place of the current one */
function navigate(url, { replace = false } = {}) {
  const target = new URL(url, location.href);
  if (target.href === location.href) return;
  if (replace) history.replaceState(null, "", target);
  else history.pushState(null, "", target);
  routeApp();
}

/** Put an app's state in the address without a new history entry (the
 * frame while scrubbing, the playhead), only while that app is shown; the
 * path, for the app's link */
function replaceRoute(app, state) {
  const url = appUrl(app, state);
  if (root.dataset.app === app) history.replaceState(null, "", url);
  return url;
}

// Old links (#inspect/s=…) open at their paths
{
  const url = urlOfHash(location.hash);
  if (url) history.replaceState(null, "", url);
}

// Links into the apps navigate in the page on a plain left click; a middle
// click, a modifier key or copying the link work as for any link
document.addEventListener("click", (event) => {
  if (event.defaultPrevented || event.button !== 0) return;
  if (event.metaKey || event.ctrlKey || event.shiftKey || event.altKey) return;
  const link = event.target.closest?.("a[href]");
  const href = link?.getAttribute("href");
  if (!href || href.startsWith("#") || link.hasAttribute("download")) return;
  if (link.target && link.target !== "_self") return;
  const url = new URL(href, location.href);
  const first = url.pathname.split("/")[1];
  if (url.origin !== location.origin || (first && !APPS.includes(first)))
    return;
  event.preventDefault();
  navigate(url);
});

window.addEventListener("popstate", routeApp);
// An old link typed into the address bar of the open page
window.addEventListener("hashchange", () => {
  const url = urlOfHash(location.hash);
  if (url) navigate(url, { replace: true });
});

/** The Studio app is on screen, so its live views are worth drawing */
const studioShown = () => root.dataset.app === "studio" && !document.hidden;

/** The Studio's screen (the live preview with its input overlay), and where
 * it sits when at home */
const studioScreen = document.querySelector(
  '[data-app-section="studio"] .p-video .screen',
);
const studioScreenHome = studioScreen.parentElement;
let screenLent = false;

/**
 * Lend the Studio's screen to another app, which shows it in `host` (the
 * Predictor's live mode), or take it home (`null`). One live preview plays
 * wherever the screen is.
 */
function lendScreen(host) {
  screenLent = Boolean(host);
  const place = host ?? studioScreenHome;
  tellPreview();
  if (studioScreen.parentElement === place) return;
  // At home it follows the panel's head
  if (host) host.prepend(studioScreen);
  else studioScreenHome.append(studioScreen);
}

/** The live preview is on screen: in the Studio, or lent */
const previewShown = () =>
  (root.dataset.app === "studio" || screenLent) && !document.hidden;

// The lab reads the video input only while someone needs its picture, so
// it hears whether this page shows the preview, and a viewer's frames start
// when it does. It encodes the picture as large as the largest page shows it,
// so it hears that too.
let previewSocket = null;
let previewTold = null;
/** The picture's height on this screen in device pixels, `null` until laid out */
let previewPixels = null;
/** The screen's box in CSS pixels, the last time it was on the page */
let screenBox = null;
let previewSizeTimer = 0;
/** How long a size must rest before it is told: a dragged window has many */
const PREVIEW_SIZE_REST_MS = 250;

function tellPreview() {
  if (previewSocket?.readyState !== WebSocket.OPEN) return;
  const preview = previewShown();
  // Shown for the first time: its size comes with the next layout, and without
  // one the lab would make it as large as it goes first
  if (preview && previewPixels === null) return;
  const said = JSON.stringify({ preview, height: previewPixels ?? undefined });
  if (said === previewTold) return;
  previewTold = said;
  previewSocket.send(said);
}
window.addEventListener("app-route", tellPreview);
document.addEventListener("visibilitychange", tellPreview);

/** Measure the picture again: the first size at once, the rest once they rest */
function notePreviewSize() {
  // The picture is 16:9 within the screen's box, as `object-fit` keeps it
  const pixels = Math.ceil(
    Math.min(screenBox.height, (screenBox.width * 9) / 16) * devicePixelRatio,
  );
  clearTimeout(previewSizeTimer);
  previewSizeTimer = setTimeout(
    () => {
      previewPixels = pixels;
      tellPreview();
    },
    previewPixels === null ? 0 : PREVIEW_SIZE_REST_MS,
  );
}

// On the screen, not the video, which is hidden while nothing is live
new ResizeObserver(([entry]) => {
  const { width, height } = entry.contentRect;
  // Hidden with its app: this says nothing of where it shows
  if (!width || !height) return;
  screenBox = { width, height };
  notePreviewSize();
}).observe(studioScreen);

/** A window dragged to another monitor keeps its CSS size, not its pixels */
function watchPixelRatio() {
  matchMedia(`(resolution: ${devicePixelRatio}dppx)`).addEventListener(
    "change",
    () => {
      if (screenBox) notePreviewSize();
      watchPixelRatio();
    },
    { once: true },
  );
}
watchPixelRatio();

// ------------------------------------------------------------- app order

// The app links can be put in any order, as in an editor's activity bar:
// drag them, or move the focused one with Alt+arrows. The order is kept in
// localStorage (procon-app-order); apps it does not name go last. The
// default order comes back by dragging them back.
const appNav = document.querySelector(".app-nav");
const DEFAULT_ORDER = [...appNav.querySelectorAll("[data-app]")].map(
  (link) => link.dataset.app,
);

function saveAppOrder() {
  const order = [...appNav.querySelectorAll("[data-app]")].map(
    (link) => link.dataset.app,
  );
  try {
    if (order.join() === DEFAULT_ORDER.join())
      localStorage.removeItem("procon-app-order");
    else localStorage.setItem("procon-app-order", JSON.stringify(order));
  } catch {
    // Storage may be refused; the order holds until reload
  }
}

/** Put the app links in `order`; the others keep their places after it */
function orderApps(order) {
  const links = [...appNav.querySelectorAll("[data-app]")];
  const rank = (link) => {
    const i = order.indexOf(link.dataset.app);
    return i < 0 ? order.length + DEFAULT_ORDER.indexOf(link.dataset.app) : i;
  };
  links.sort((a, b) => rank(a) - rank(b));
  appNav.append(...links);
}

try {
  const stored = JSON.parse(localStorage.getItem("procon-app-order"));
  if (Array.isArray(stored)) orderApps(stored);
} catch {
  // No order kept yet, or storage refused
}

/** Whether the links run top to bottom (the rail) rather than left to right */
const navVertical = () =>
  getComputedStyle(appNav).flexDirection.startsWith("column");

let draggedApp = null;
for (const link of appNav.querySelectorAll("[data-app]")) {
  link.draggable = true;
  link.addEventListener("dragstart", (event) => {
    draggedApp = link;
    link.classList.add("is-dragged");
    event.dataTransfer.effectAllowed = "move";
    event.dataTransfer.setData("text/plain", link.dataset.app);
  });
  link.addEventListener("dragend", () => {
    link.classList.remove("is-dragged");
    draggedApp = null;
    saveAppOrder();
  });
  // Alt+arrow moves the focused app one place
  link.addEventListener("keydown", (event) => {
    if (!event.altKey) return;
    const back = ["ArrowUp", "ArrowLeft"].includes(event.key);
    const forward = ["ArrowDown", "ArrowRight"].includes(event.key);
    if (!back && !forward) return;
    event.preventDefault();
    const other = back
      ? link.previousElementSibling
      : link.nextElementSibling?.nextElementSibling;
    if (back && !other) return;
    appNav.insertBefore(link, other ?? null);
    link.focus();
    saveAppOrder();
  });
}

appNav.addEventListener("dragover", (event) => {
  if (!draggedApp) return;
  event.preventDefault();
  const target = event.target.closest?.("[data-app]");
  if (!target || target === draggedApp) return;
  const box = target.getBoundingClientRect();
  const after = navVertical()
    ? event.clientY > box.top + box.height / 2
    : event.clientX > box.left + box.width / 2;
  appNav.insertBefore(draggedApp, after ? target.nextSibling : target);
});
appNav.addEventListener("drop", (event) => event.preventDefault());

// Every app's script has run by then
document.addEventListener("DOMContentLoaded", routeApp);

/** Load the 3D controller (three.js from the CDN) when the Studio is first
 * shown, so other apps start without waiting for it, and only once the
 * Studio is painted and the page idle: the flat view shows meanwhile. It
 * announces itself with `procon3d-ready` */
let loading3d = false;
window.addEventListener("app-route", ({ detail }) => {
  if (loading3d || detail.app !== "studio") return;
  loading3d = true;
  const load = () =>
    import("/controller3d.js").catch((error) =>
      console.warn("3D view:", error),
    );
  requestAnimationFrame(() => {
    if (window.requestIdleCallback)
      requestIdleCallback(load, { timeout: 1000 });
    else setTimeout(load, 100);
  });
});

// ------------------------------------------------------------------ guide

// "How it fits together": the apps as one pipeline (a popover, so Escape or
// a click outside closes it). It opens by itself on a first visit
// (procon-guide-seen), then from the ? tool or the View menu. A step's link
// opens its app and closes the guide; the open app's step is marked.
const guide = $("guide");

for (const link of guide.querySelectorAll(".flow-step a")) {
  link.addEventListener("click", () => guide.hidePopover());
}

window.addEventListener("app-route", ({ detail }) => {
  for (const step of guide.querySelectorAll(".flow-step")) {
    const link = step.querySelector("a");
    if (step.dataset.step === detail.app)
      link.setAttribute("aria-current", "page");
    else link.removeAttribute("aria-current");
  }
});

try {
  if (!localStorage.getItem("procon-guide-seen")) {
    localStorage.setItem("procon-guide-seen", "1");
    document.addEventListener("DOMContentLoaded", () => guide.showPopover());
  }
} catch {
  // Storage refused: no first-visit guide, since it would open every time
}

// ----------------------------------------------------------- controller view

const procon = $("procon");
const buttonEls = new Map();
for (const el of procon.querySelectorAll("[data-btn]")) {
  const list = buttonEls.get(el.dataset.btn) ?? [];
  list.push(el);
  buttonEls.set(el.dataset.btn, list);
}

/** Raw 12-bit stick axis to -100..100, same scale as the console dumper */
const stickPercent = (raw) =>
  Math.max(-100, Math.min(100, Math.round(((raw - 2048) / 2048) * 100)));

/** Uncalibrated gyro raw units to degrees per second */
const GYRO_DPS = 0.07;

/** Max stick cap travel inside its well, in SVG units */
const STICK_TRAVEL = 24;

const BATTERY = ["Empty", "Critical", "Low", "Medium", "Full"];

// Controller view options, remembered per browser
const view = { splatoon: false, gain: 0, threeD: true, hud: false };
try {
  view.splatoon = localStorage.getItem("procon-splatoon") === "true";
  view.gain = Number(localStorage.getItem("procon-gain") ?? 0) || 0;
  view.threeD = localStorage.getItem("procon-3d") !== "false";
  view.hud = localStorage.getItem("procon-hud") === "true";
} catch {
  // Storage may be unavailable; use the defaults
}

function saveView() {
  try {
    localStorage.setItem("procon-splatoon", String(view.splatoon));
    localStorage.setItem("procon-gain", String(view.gain));
    localStorage.setItem("procon-3d", String(view.threeD));
    localStorage.setItem("procon-hud", String(view.hud));
  } catch {
    // Keep the choice for this page only
  }
}

function markControllerView() {
  $("splatoon-toggle").setAttribute("aria-pressed", String(view.splatoon));
  $("splatoon-hint").hidden = !view.splatoon;
  $("gain-control").hidden = !view.splatoon;
  $("splatoon-gain").value = String(view.gain);
  $("gain-value").textContent = signed(view.gain);
  // 3D needs three.js from the CDN; the SVG stays as the fallback
  const threeD = view.threeD && Boolean(window.procon3d);
  $("view-3d").setAttribute("aria-pressed", String(threeD));
  $("view-3d").disabled = !window.procon3d;
  $("procon-3d").hidden = !threeD;
  procon.classList.toggle("is-behind", threeD);
  $("hud-toggle").setAttribute("aria-pressed", String(view.hud));
}

$("splatoon-toggle").addEventListener("click", () => {
  view.splatoon = !view.splatoon;
  saveView();
  markControllerView();
});
$("splatoon-gain").addEventListener("input", (event) => {
  view.gain = Number(event.target.value);
  saveView();
  markControllerView();
});
$("hud-toggle").addEventListener("click", () => {
  view.hud = !view.hud;
  saveView();
  markControllerView();
});
$("view-3d").addEventListener("click", () => {
  view.threeD = !view.threeD;
  saveView();
  markControllerView();
});
window.addEventListener("procon3d-ready", markControllerView);
markControllerView();

/** Hamilton product of (w, x, y, z) quaternions */
function qmul([aw, ax, ay, az], [bw, bx, by, bz]) {
  return [
    aw * bw - ax * bx - ay * by - az * bz,
    aw * bx + ax * bw + ay * bz - az * by,
    aw * by - ax * bz + ay * bw + az * bx,
    aw * bz + ax * by - ay * bx + az * bw,
  ];
}

/** Rotation of `degrees` about a unit axis */
function qaxis(axis, degrees) {
  const half = (degrees * Math.PI) / 360;
  const s = Math.sin(half);
  return [Math.cos(half), axis[0] * s, axis[1] * s, axis[2] * s];
}

/** Same axis, angle multiplied by `factor` */
function qscale([w, x, y, z], factor) {
  const s = Math.sqrt(Math.max(0, 1 - w * w));
  if (s < 1e-6) return [1, 0, 0, 0];
  const angle = 2 * Math.acos(Math.min(1, Math.max(-1, w))) * factor;
  return qaxis([x / s, y / s, z / s], (angle * 180) / Math.PI);
}

/** CSS rotation for a (w, x, y, z) quaternion */
function rotation([w, x, y, z]) {
  const s = Math.sqrt(Math.max(0, 1 - w * w));
  if (s < 1e-6) return "none";
  const angle = 2 * Math.acos(Math.min(1, Math.max(-1, w)));
  return `rotate3d(${x / s}, ${y / s}, ${z / s}, ${angle}rad)`;
}

/**
 * How the controller view is turned, in the CSS frame
 *
 * Splatoon mode shows the tracked pose, scaled by the sensitivity setting
 * (each step is 2^(1/2.5), so -5..+5 is 1/4x..4x). Otherwise the view tilts
 * with angular velocity, as tuned on real hardware.
 */
function viewRotation(gyro, orientation) {
  if (view.splatoon && orientation) {
    return qscale(orientation, 2 ** (view.gain / 2.5));
  }
  const scale = 0.05;
  return qmul(
    qmul(
      qaxis([1, 0, 0], gyro.gyro_y * scale),
      qaxis([0, 1, 0], gyro.gyro_x * scale),
    ),
    qaxis([0, 0, 1], -gyro.gyro_z * scale),
  );
}

function renderState(state, orientation) {
  for (const [name, els] of buttonEls) {
    const on = Boolean(state.buttons[name]);
    for (const el of els) el.classList.toggle("on", on);
  }

  for (const [side, stick] of [
    ["l", state.left_stick],
    ["r", state.right_stick],
  ]) {
    const x = stickPercent(stick.x);
    const y = stickPercent(stick.y);
    const dx = (x / 100) * STICK_TRAVEL;
    const dy = (-y / 100) * STICK_TRAVEL;
    $(`pc-stick-${side}`).setAttribute(
      "transform",
      `translate(${dx.toFixed(1)} ${dy.toFixed(1)})`,
    );
    $(`stick-${side}`).textContent = `x ${signed(x)} · y ${signed(y)}`;
  }

  const gyro = state.gyro[0] ?? { gyro_x: 0, gyro_y: 0, gyro_z: 0 };
  const turn = viewRotation(gyro, orientation);
  procon.style.transform = rotation(turn);
  if (!$("procon-3d").hidden) window.procon3d.update(state, turn);
  $("gyro-x").textContent = signed(Math.round(gyro.gyro_x * GYRO_DPS));
  $("gyro-y").textContent = signed(Math.round(gyro.gyro_y * GYRO_DPS));
  $("gyro-z").textContent = signed(Math.round(gyro.gyro_z * GYRO_DPS));

  // Upper bits are the level in steps of two, the lowest bit means charging
  const level = Math.min(4, state.battery_level >> 1);
  const charging = (state.battery_level & 1) === 1;
  const battery = $("battery");
  battery.dataset.level = String(level);
  battery.querySelector(".battery-text").textContent =
    BATTERY[level] + (charging ? " · charging" : "");
}

// ---------------------------------------------------------------- gyro chart

const chart = {
  svg: $("gyro-chart"),
  tip: $("gyro-tip"),
  windowMs: 5000,
  /** Samples of { t, v: [x, y, z] } in °/s, oldest first */
  samples: [],
  /** Pointer x in pixels while hovering, or null */
  hoverX: null,
};

const SVG_NS = "http://www.w3.org/2000/svg";
const svgEl = (tag, attrs) => {
  const el = document.createElementNS(SVG_NS, tag);
  for (const [key, value] of Object.entries(attrs)) el.setAttribute(key, value);
  return el;
};

// Static parts: gridlines, axis labels, one line per axis, crosshair
chart.grid = [0, 1, 2].map(() =>
  chart.svg.appendChild(svgEl("line", { class: "grid" })),
);
chart.ticks = [0, 1, 2].map(() =>
  chart.svg.appendChild(svgEl("text", { class: "tick" })),
);
chart.lines = [1, 2, 3].map((n) =>
  chart.svg.appendChild(svgEl("polyline", { class: `series s${n}` })),
);
chart.cross = chart.svg.appendChild(svgEl("line", { class: "crosshair" }));
chart.dots = [1, 2, 3].map((n) =>
  chart.svg.appendChild(svgEl("circle", { class: `dot s${n}`, r: 4 })),
);

chart.svg.addEventListener("pointermove", (event) => {
  chart.hoverX = event.clientX - chart.svg.getBoundingClientRect().left;
});
chart.svg.addEventListener("pointerleave", () => {
  chart.hoverX = null;
});

function pushGyro(now, gyro) {
  const { samples } = chart;
  const last = samples[samples.length - 1];
  // One sample per display frame is plenty
  if (last && now - last.t < 15) return;
  samples.push({
    t: now,
    v: [gyro.gyro_x * GYRO_DPS, gyro.gyro_y * GYRO_DPS, gyro.gyro_z * GYRO_DPS],
  });
  // Trim here too, not only when drawing: a hidden tab gets no animation
  // frames, and hours of samples would stall the page when it is shown again
  dropOldSamples(now);
}

/** Forget samples that have scrolled off the chart */
function dropOldSamples(now) {
  const { samples } = chart;
  while (samples.length && samples[0].t < now - chart.windowMs - 100)
    samples.shift();
}

/** Round a range up to 1, 2 or 5 times a power of ten */
function niceCeil(value) {
  const power = 10 ** Math.floor(Math.log10(value));
  return [1, 2, 5, 10].map((m) => m * power).find((step) => step >= value);
}

function drawChart(now) {
  const { svg, samples } = chart;
  const width = svg.clientWidth;
  const height = svg.clientHeight;
  if (!width || !height) return;
  svg.setAttribute("viewBox", `0 0 ${width} ${height}`);

  dropOldSamples(now);

  const labelWidth = 36;
  const plotWidth = width - labelWidth;
  const pad = 8;
  let peak = 50;
  for (const sample of samples)
    for (const v of sample.v) peak = Math.max(peak, Math.abs(v));
  const range = niceCeil(peak);
  const xOf = (t) =>
    labelWidth + ((t - (now - chart.windowMs)) / chart.windowMs) * plotWidth;
  const yOf = (v) => pad + ((range - v) / (2 * range)) * (height - 2 * pad);

  [range, 0, -range].forEach((value, i) => {
    const y = yOf(value).toFixed(1);
    chart.grid[i].setAttribute("x1", labelWidth);
    chart.grid[i].setAttribute("x2", width);
    chart.grid[i].setAttribute("y1", y);
    chart.grid[i].setAttribute("y2", y);
    chart.grid[i].classList.toggle("baseline", value === 0);
    chart.ticks[i].setAttribute("x", labelWidth - 6);
    chart.ticks[i].setAttribute("y", y);
    chart.ticks[i].textContent = signed(value);
  });

  chart.lines.forEach((line, axis) => {
    let points = "";
    for (const sample of samples) {
      points += `${xOf(sample.t).toFixed(1)},${yOf(sample.v[axis]).toFixed(1)} `;
    }
    line.setAttribute("points", points);
  });

  // Crosshair snaps to the sample nearest the pointer
  let hovered = null;
  if (chart.hoverX !== null && chart.hoverX > labelWidth && samples.length) {
    const t =
      now -
      chart.windowMs +
      ((chart.hoverX - labelWidth) / plotWidth) * chart.windowMs;
    hovered = samples.reduce((best, s) =>
      Math.abs(s.t - t) < Math.abs(best.t - t) ? s : best,
    );
  }
  chart.cross.style.display = hovered ? "" : "none";
  chart.dots.forEach((dot) => (dot.style.display = hovered ? "" : "none"));
  chart.tip.hidden = !hovered;
  if (hovered) {
    const x = xOf(hovered.t);
    chart.cross.setAttribute("x1", x);
    chart.cross.setAttribute("x2", x);
    chart.cross.setAttribute("y1", 0);
    chart.cross.setAttribute("y2", height);
    chart.dots.forEach((dot, axis) => {
      dot.setAttribute("cx", x);
      dot.setAttribute("cy", yOf(hovered.v[axis]));
    });
    const ago = ((now - hovered.t) / 1000).toFixed(1);
    chart.tip.replaceChildren(
      ...["X", "Y", "Z"].map((name, axis) => {
        const row = document.createElement("div");
        row.className = `tip-row s${axis + 1}`;
        const value = document.createElement("b");
        value.textContent = `${signed(Math.round(hovered.v[axis]))}°/s`;
        row.append(document.createElement("i"), value, ` ${name}`);
        return row;
      }),
      Object.assign(document.createElement("div"), {
        className: "tip-note",
        textContent: `${ago} s ago`,
      }),
    );
    const left = Math.min(x + 12, width - chart.tip.offsetWidth - 4);
    chart.tip.style.left = `${Math.max(labelWidth, left)}px`;
  }
}

// ------------------------------------------------------------------ recorder

const recorder = {
  state: "idle",
  /** Elapsed ms reported by the server and when it arrived, for a smooth clock */
  elapsedMs: 0,
  receivedAt: 0,
  busy: false,
};

const REC_LABEL = { idle: "Idle", recording: "Recording", paused: "Paused" };

function renderRecorder(status) {
  recorder.state = status.state;
  recorder.elapsedMs = status.elapsed_ms;
  recorder.receivedAt = performance.now();

  const badge = $("rec-badge");
  badge.dataset.state = status.state;
  badge.textContent = REC_LABEL[status.state];
  document.body.dataset.rec = status.state;

  setButtons();
  $("btn-pause-text").textContent =
    status.state === "paused" ? "Resume" : "Pause";

  // Keep what the user typed until it is applied; a running session shows its real prefix
  const active = status.state !== "idle";
  const input = $("dir-input");
  if (active) delete input.dataset.edited;
  if (!input.dataset.edited) input.value = status.prefix;

  // While idle, show the folder the next session gets
  const shown = active ? status.session : status.next;
  $("rec-file-label").textContent = active ? "Session folder" : "Next session";
  $("rec-file").textContent = `${shown}/`;
  $("rec-file").title = shown;

  if (status.error) showError(status.error);
  updateClock(performance.now());
}

function updateClock(now) {
  let elapsed = recorder.elapsedMs;
  if (recorder.state === "recording") elapsed += now - recorder.receivedAt;
  const text = formatClock(elapsed);
  const clock = $("rec-clock");
  if (clock.textContent !== text) clock.textContent = text;

  const chip = $("chip-rec");
  // Only on change: the chip is on screen in every app, and rewriting it on
  // every animation frame makes the browser repaint it every frame
  if (chip.dataset.state !== recorder.state) {
    chip.dataset.state = recorder.state;
    chip.title = t(`chip.rec.${recorder.state}Title`);
  }
  const chipText = t(`chip.rec.${recorder.state}`, { time: text });
  const chipLabel = chip.querySelector(".chip-text");
  if (chipLabel.textContent !== chipText) chipLabel.textContent = chipText;
}

/** Enable only the actions that make sense in the current state */
function setButtons() {
  const active = recorder.state !== "idle";
  $("btn-record").disabled = recorder.busy || active;
  $("btn-pause").disabled = recorder.busy || !active;
  $("btn-stop").disabled = recorder.busy || !active;
  // The prefix and video input can only change between sessions
  const form = $("dir-form");
  form.elements.prefix.disabled = active;
  form.querySelector("button").disabled = recorder.busy || active;
  $("video-input").disabled = recorder.busy || active;
  $("video-height").disabled = recorder.busy || active;
  $("video-fps").disabled = recorder.busy || active;
  // The preview restarts on its own; the recording is not touched
  $("preview-match").disabled = recorder.busy;
  // Recorded once per session, so they change between sessions
  for (const field of $("game-settings").elements) {
    field.disabled = recorder.busy || active;
  }
}

function showError(message, id = "rec-error") {
  const notice = $(id);
  notice.hidden = !message;
  notice.textContent = message ?? "";
}

/** Send a dashboard command; errors show in the notice `errorId` */
async function sendCommand(body, errorId = "rec-error") {
  recorder.busy = true;
  setButtons();
  try {
    const response = await fetch("/api/command", {
      method: "POST",
      headers: { "content-type": "application/json" },
      body: JSON.stringify(body),
    });
    const text = await response.text();
    let reply;
    try {
      reply = JSON.parse(text);
    } catch {
      reply = { error: text || `HTTP ${response.status}` };
    }
    if (!response.ok) throw new Error(reply.error ?? `HTTP ${response.status}`);
    showError(null, errorId);
    renderRecorder(reply.recorder);
    renderReplay(reply.replay);
    // The Techniques panel (techniques.js)
    renderTechniques(reply.techniques);
    return true;
  } catch (error) {
    showError(error.message, errorId);
    return false;
  } finally {
    recorder.busy = false;
    setButtons();
  }
}

$("btn-record").addEventListener("click", () =>
  sendCommand({ action: "start" }),
);
$("btn-pause").addEventListener("click", () =>
  sendCommand({ action: recorder.state === "paused" ? "resume" : "pause" }),
);
$("btn-stop").addEventListener("click", () => sendCommand({ action: "stop" }));
$("dir-input").addEventListener("input", (event) => {
  event.target.dataset.edited = "true";
});
$("dir-form").addEventListener("submit", async (event) => {
  event.preventDefault();
  const input = $("dir-input");
  if (await sendCommand({ action: "set_prefix", prefix: input.value })) {
    delete input.dataset.edited;
    input.blur();
  }
});

// -------------------------------------------------------------------- replay

const replay = {
  playing: false,
  paused: false,
  positionMs: 0,
  durationMs: 0,
  receivedAt: 0,
};

function renderReplay(status) {
  replay.playing = status.playing;
  replay.paused = status.paused;
  replay.positionMs = status.position_ms;
  replay.durationMs = status.duration_ms;
  replay.receivedAt = performance.now();

  const loaded = status.path !== null;
  const badge = $("replay-badge");
  badge.dataset.state = status.paused
    ? "paused"
    : status.playing
      ? "playing"
      : "idle";
  badge.textContent = status.paused
    ? "Paused"
    : status.playing
      ? "Playing"
      : loaded
        ? "Loaded"
        : "Empty";
  $("btn-replay-play").disabled = !loaded || status.playing;
  const pause = $("btn-replay-pause");
  pause.disabled = !status.playing;
  pause.classList.toggle("is-resume", status.paused);
  $("btn-replay-pause-text").textContent = status.paused ? "Resume" : "Pause";
  $("btn-replay-stop").disabled = !status.playing;
  $("replay-form").querySelector("button").disabled = status.playing;

  const input = $("replay-input");
  if (!input.dataset.edited) input.value = status.path ?? "";
  $("replay-file").textContent = loaded
    ? `${status.actions} actions, ${formatClock(status.duration_ms)}`
    : "Nothing yet";
  $("replay-file").title = status.path ?? "";
  $("replay-mix").checked = status.mix;
  if (status.error) showError(status.error, "replay-error");
  updateReplayClock(performance.now());
}

function updateReplayClock(now) {
  let position = replay.positionMs;
  if (replay.playing && !replay.paused) position += now - replay.receivedAt;
  position = Math.min(position, replay.durationMs);
  const text = formatClock(position);
  const clock = $("replay-clock");
  if (clock.textContent !== text) clock.textContent = text;
  const share = replay.durationMs ? position / replay.durationMs : 0;
  $("replay-progress").style.width = `${(share * 100).toFixed(2)}%`;
}

$("btn-replay-play").addEventListener("click", () =>
  sendCommand({ action: "play_replay" }, "replay-error"),
);
$("btn-replay-pause").addEventListener("click", () =>
  sendCommand(
    { action: replay.paused ? "resume_replay" : "pause_replay" },
    "replay-error",
  ),
);
$("btn-replay-stop").addEventListener("click", () =>
  sendCommand({ action: "stop_replay" }, "replay-error"),
);
$("replay-input").addEventListener("input", (event) => {
  event.target.dataset.edited = "true";
});
$("replay-form").addEventListener("submit", async (event) => {
  event.preventDefault();
  const input = $("replay-input");
  const body = { action: "load_replay", path: input.value };
  if (await sendCommand(body, "replay-error")) {
    delete input.dataset.edited;
    input.blur();
  }
});
$("replay-mix").addEventListener("change", (event) =>
  sendCommand(
    { action: "set_replay_mix", enabled: event.target.checked },
    "replay-error",
  ),
);

// --------------------------------------------------------------------- video

/**
 * Live preview player: the server sends H.264 as fragmented MP4, an init
 * segment and then one small fragment per frame, which Media Source
 * Extensions feed to a <video> element
 */
const player = {
  el: $("video-player"),
  source: null,
  buffer: null,
  /** Fragments waiting for the buffer to finish its last append */
  queue: [],
  /** Seconds between the newest frame received and the one on screen */
  lag: null,
  /** Server's time to encode a frame, ms */
  encodeMs: null,
  /** Time from the capture card delivering a frame to the server reading it, ms */
  captureMs: null,
  shownAt: 0,
  /** Appended fragments not yet on screen: where each ends, when it arrived */
  fragments: [],
  /** When the fragment being appended arrived */
  appending: null,
  /** The last frames' times from arrival to display, ms */
  inPage: [],
};

/** Frames the page's own time is the median of: a second at the preview's rate */
const IN_PAGE_FRAMES = 60;
/** Longer than this in the page is a clock that does not fit, not a frame */
const MAX_IN_PAGE_MS = 10000;
/** When each fragment came off the socket */
const fragmentArrived = new WeakMap();

/**
 * Stay a frame or two behind the newest frame: play a little faster while
 * further behind, which catches up without visible jumps
 */
function keepLive(now) {
  const el = player.el;
  const ranges = el.buffered;
  if (!player.buffer || !ranges.length || el.paused) {
    player.lag = null;
  } else {
    player.lag = Math.max(0, ranges.end(ranges.length - 1) - el.currentTime);
    const rate =
      player.lag > 0.06 ? Math.min(1.5, 1 + (player.lag - 0.03) * 3) : 1;
    if (el.playbackRate !== rate) el.playbackRate = rate;
  }

  if (now - player.shownAt < 250) return;
  player.shownAt = now;
  const note = $("preview-delay");
  if (player.lag === null || player.encodeMs === null) {
    note.textContent = "";
    return;
  }
  const lagMs = player.lag * 1000;
  const captureMs = player.captureMs ?? 0;
  const pageMs = frameInPageMs();
  note.textContent = `Preview +${Math.round(captureMs + player.encodeMs + (pageMs ?? lagMs))} ms`;
  note.title =
    `Capture ${captureMs.toFixed(0)} ms + encoding ${player.encodeMs.toFixed(0)} ms + ` +
    (pageMs === null
      ? `player buffer ${lagMs.toFixed(0)} ms. `
      : `in this page ${pageMs.toFixed(0)} ms, from a frame's arrival to its turn on ` +
        `screen, its median over the last ${player.inPage.length} frames (of it, player ` +
        `buffer ${lagMs.toFixed(0)} ms). `) +
    `Not counted: the capture card itself and HDMI before it, the network (well ` +
    `under a millisecond on a LAN) and the screen.`;
}

/** The median of the frames' last times from arrival to display, `null` without any */
function frameInPageMs() {
  if (!player.inPage.length) return null;
  const sorted = player.inPage.toSorted((a, b) => a - b);
  return sorted[sorted.length >> 1];
}

/**
 * Time each frame in this page, in whatever browser it is: from its fragment's
 * arrival to the time the browser gives it on screen. A fragment holds one
 * frame, so the first one ending past a frame's time is its own.
 */
function timeFramesInPage() {
  if (!("requestVideoFrameCallback" in HTMLVideoElement.prototype)) return;
  const shown = (_, frame) => {
    const fragments = player.fragments;
    while (fragments.length && fragments[0].end <= frame.mediaTime + 1e-3)
      fragments.shift();
    if (fragments.length) {
      // Safari's expectedDisplayTime counts from elsewhere than the page's
      // clock: such a time says nothing, and the note falls back to the lag
      const inPage = frame.expectedDisplayTime - fragments[0].arrived;
      if (inPage >= 0 && inPage < MAX_IN_PAGE_MS) player.inPage.push(inPage);
      if (player.inPage.length > IN_PAGE_FRAMES) player.inPage.shift();
    }
    player.el.requestVideoFrameCallback(shown);
  };
  player.el.requestVideoFrameCallback(shown);
}
timeFramesInPage();

/** Codec string from the init segment's avcC box, e.g. "avc1.64002a" */
function avcCodec(init) {
  for (let i = 0; i + 8 < init.length; i++) {
    // "avcC", then version, profile, compatibility, level
    if (
      init[i] === 0x61 &&
      init[i + 1] === 0x76 &&
      init[i + 2] === 0x63 &&
      init[i + 3] === 0x43
    ) {
      const hex = (byte) => byte.toString(16).padStart(2, "0");
      return `avc1.${hex(init[i + 5])}${hex(init[i + 6])}${hex(init[i + 7])}`;
    }
  }
  return "avc1.640028";
}

/** Start a fresh player for a new stream */
function startPlayer(init) {
  // iPhones only have the managed variant
  const MediaSourceClass = window.ManagedMediaSource ?? window.MediaSource;
  if (!MediaSourceClass) {
    $("video-message").textContent =
      "This browser cannot play the live preview";
    return;
  }
  const source = new MediaSourceClass();
  player.source = source;
  player.buffer = null;
  player.queue = [init];
  player.fragments = [];
  player.inPage = [];
  player.appending = null;
  player.el.disableRemotePlayback = true;
  player.el.src = URL.createObjectURL(source);
  source.addEventListener("sourceopen", () => {
    if (player.source !== source) return;
    URL.revokeObjectURL(player.el.src);
    player.buffer = source.addSourceBuffer(
      `video/mp4; codecs="${avcCodec(init)}"`,
    );
    player.buffer.addEventListener("updateend", () => {
      noteFragment();
      pump();
    });
    pump();
  });
}

/** The fragment just appended: where it ends in the video, for `timeFramesInPage` */
function noteFragment() {
  const ranges = player.el.buffered;
  if (player.appending === null || !ranges.length) return;
  player.fragments.push({
    end: ranges.end(ranges.length - 1),
    arrived: player.appending,
  });
  // A paused player shows no frames to clear them
  if (player.fragments.length > IN_PAGE_FRAMES * 4) player.fragments.shift();
  player.appending = null;
}

/** Append the next fragment, keep playback at the live edge, drop old video */
function pump() {
  const buffer = player.buffer;
  if (!buffer || buffer.updating) return;
  const ranges = player.el.buffered;
  if (ranges.length) {
    const end = ranges.end(ranges.length - 1);
    const behind = end - player.el.currentTime;
    // Jump only when far behind (a stall) or ahead of the video: a hidden tab
    // keeps the clock running without frames, and the picture would stay
    // frozen until the stream caught up. keepLive handles small lags.
    if (
      behind > 1 ||
      behind < -0.1 ||
      player.el.currentTime < ranges.start(ranges.length - 1)
    ) {
      player.el.currentTime = end - 0.02;
    }
    // Decoding the preview while nobody sees it costs a CPU core in browsers
    // without hardware decoding; keep buffering, and jump to live on return
    if (!previewShown()) {
      if (!player.el.paused) player.el.pause();
    } else if (player.el.paused) player.el.play().catch(() => {});
    if (end - ranges.start(0) > 30) {
      buffer.remove(0, end - 10);
      return;
    }
  }
  if (player.queue.length) {
    const fragment = player.queue.shift();
    player.appending = fragmentArrived.get(fragment) ?? null;
    buffer.appendBuffer(fragment);
  }
}

function onPreviewChunk(data) {
  const bytes = new Uint8Array(data);
  // "ftyp" opens an init segment: a new stream
  const init =
    bytes[4] === 0x66 &&
    bytes[5] === 0x74 &&
    bytes[6] === 0x79 &&
    bytes[7] === 0x70;
  if (init) {
    startPlayer(bytes);
    return;
  }
  if (!player.source) return;
  fragmentArrived.set(bytes, performance.now());
  player.queue.push(bytes);
  // Far behind (a hidden tab, say): the server resyncs at a keyframe anyway
  if (player.queue.length > 120)
    player.queue.splice(1, player.queue.length - 60);
  pump();
  // Here rather than per animation frame, which a hidden tab does not get
  keepLive(performance.now());
}

$("video-input").addEventListener("change", (event) =>
  sendCommand({ action: "set_video_input", input: event.target.value }),
);
$("video-look").addEventListener("click", () =>
  sendCommand({ action: "look_again" }),
);
// Game settings: any change sends them all; they apply from the next session
const gameForm = $("game-settings");
gameForm.addEventListener("change", () => {
  const field = gameForm.elements;
  sendCommand({
    action: "set_game_settings",
    settings: {
      motion_controls: field.motion_controls.checked,
      motion_sensitivity: Number(field.motion_sensitivity.value),
      stick_sensitivity: Number(field.stick_sensitivity.value),
      invert_y: field.invert_y.checked,
      invert_x: field.invert_x.checked,
    },
  });
});
gameForm.addEventListener("submit", (event) => event.preventDefault());

function renderGameSettings(settings) {
  const field = gameForm.elements;
  // Leave a field alone while it is being typed in
  if (gameForm.contains(document.activeElement)) return;
  field.motion_controls.checked = settings.motion_controls;
  field.motion_sensitivity.value = settings.motion_sensitivity;
  field.stick_sensitivity.value = settings.stick_sensitivity;
  field.invert_y.checked = settings.invert_y;
  field.invert_x.checked = settings.invert_x;
}

// Applies from the next video file, like the quality
$("record-audio").addEventListener("change", (event) =>
  sendCommand({ action: "set_record_audio", enabled: event.target.checked }),
);
$("preview-match").addEventListener("change", (event) =>
  sendCommand({
    action: "set_preview_matches_recording",
    enabled: event.target.checked,
  }),
);
// Smaller or slower recordings save disk; they apply from the next recording
for (const id of ["video-height", "video-fps"]) {
  $(id).addEventListener("change", () =>
    sendCommand({
      action: "set_video_quality",
      height: Number($("video-height").value),
      fps: Number($("video-fps").value),
    }),
  );
}

/**
 * The Pipeline's storage reading (GET /api/pipeline/state's `storage`, or
 * the status's while the pool runs low) in words: the watched pool's line,
 * when it was read or why not, the other disks and the thresholds, for the
 * top bar's chip and the Pipeline's banner
 */
function storageLines(storage) {
  const pool = storage.pools.find((p) => p.name === storage.watched);
  const time = (ms) =>
    new Date(ms).toLocaleTimeString(i18nLocale(), {
      hour: "2-digit",
      minute: "2-digit",
      hour12: false,
    });
  const disk = (name, { free, total }) =>
    t("pl.storage.disk", {
      name,
      free: formatBytes(free),
      size: formatBytes(total),
    });
  return [
    pool
      ? t("pl.storage.pool", {
          pool: pool.name,
          host: storage.host,
          free: formatBytes(pool.free),
          size: formatBytes(pool.size),
          cap: Math.round(pool.cap),
          frag: pool.frag ?? "–",
        })
      : t("pl.storage.noPool", { pool: storage.watched, host: storage.host }),
    storage.error
      ? t("pl.storage.error", { error: storage.error })
      : storage.pools_ms
        ? t("pl.storage.read", { time: time(storage.pools_ms) })
        : null,
    ...storage.pools
      .filter((p) => p !== pool)
      .map((p) =>
        disk(`${storage.host} ${p.name}`, { free: p.free, total: p.size }),
      ),
    storage.root ? disk(t("pl.storage.root"), storage.root) : null,
    storage.remote ? disk(t("pl.storage.remote"), storage.remote) : null,
    t("pl.storage.limits", {
      low: formatBytes(storage.low_free),
      cap: storage.low_cap,
      critical: formatBytes(storage.critical_free),
    }),
  ].filter(Boolean);
}

/** The storage alert last shown, for redrawing its chip in another language */
let shownStorage = null;

/**
 * The top bar's storage chip, in every app while the Proxmox pool every
 * VM's disk lives on runs low (the Pipeline watches it): amber when low or
 * not read, red when critical, the numbers in its title
 */
function renderStorageChip(storage = shownStorage) {
  shownStorage = storage;
  const chip = $("chip-storage");
  chip.hidden = !storage;
  if (!storage) return;
  const pool = storage.pools.find((p) => p.name === storage.watched);
  const level = pool ? storage.level : "unknown";
  setChip(
    "chip-storage",
    level === "critical" ? "critical" : "warning",
    t(`pl.storage.chip.${level}`, {
      pool: storage.watched,
      free: pool ? formatBytes(pool.free) : "",
    }),
    storageLines(storage).join("\n"),
  );
}

/** The video status last shown, for redrawing its chip in another language */
let shownVideo = null;

/** How long after the capture card lost a frame its chip stays amber */
const CAPTURE_LOSS_MS = 60 * 1000;

/** A Unix ms as the clock shows it: hours and minutes */
const clockTime = (ms) =>
  new Date(ms).toLocaleTimeString(i18nLocale(), {
    hour: "2-digit",
    minute: "2-digit",
    hour12: false,
  });

/**
 * The Studio's capture card chip, while the lab reads the card itself: the
 * frames skipped (corrupted or short) or dropped by its driver since the
 * reader started and in the file being recorded; amber while it loses
 * frames, or once the recording lost some. None of them reach a file: the
 * frame before stands in for each. Grey while the card rests: its picture
 * stood still, so neither it nor its sound is read.
 */
function renderCaptureChip(status = shownVideo) {
  shownVideo = status;
  const chip = $("s-capture-chip");
  const capture = status?.capture;
  const resting = status?.resting_since_ms;
  chip.hidden = !capture && !resting;
  // A look at a resting card is still the rest, not a reading
  if (resting) {
    setChip(
      "s-capture-chip",
      "idle",
      t("chip.capture.resting"),
      t("chip.capture.restingTitle", { time: clockTime(resting) }),
    );
    return;
  }
  if (!capture) return;
  const number = (n) => n.toLocaleString(i18nLocale());
  const counts = (c) => ({
    frames: number(c.frames),
    corrupted: number(c.corrupted),
    dropped: number(c.dropped),
  });
  const recording = capture.recording;
  const recorded = recording ? recording.corrupted + recording.dropped : 0;
  // A software console is read like a capture card, and named as itself
  const source = status.input?.startsWith("frames:") ? "console" : "capture";
  const losing =
    capture.last_loss_ms != null &&
    Date.now() - capture.last_loss_ms < CAPTURE_LOSS_MS;
  const time = clockTime(capture.started_ms);
  setChip(
    "s-capture-chip",
    recorded > 0 || losing ? "warning" : "good",
    recorded > 0
      ? t(`chip.${source}.lost`, { n: number(recorded) })
      : t(`chip.${source}.ok`),
    [
      t(`chip.${source}.title`, { input: status.input ?? "" }),
      t("chip.capture.since", { time, ...counts(capture.since_start) }),
      recording
        ? t("chip.capture.recording", {
            file: status.recording?.split("/").pop() ?? "",
            ...counts(recording),
          })
        : t("chip.capture.idle"),
      t(`chip.${source}.note`),
    ].join("\n"),
  );
}

/**
 * The software console's Start and Stop, when `[video] console_command` is
 * set: what runs, how it last ended in the button's tooltip.
 */
function renderConsole(console) {
  const start = $("console-start");
  const stop = $("console-stop");
  start.hidden = !console || console.running;
  stop.hidden = !console?.running;
  if (!console) return;
  const title = console.ended
    ? t("console.ended", { how: console.ended, command: console.command })
    : console.command;
  start.title = title;
  stop.title = title;
}

/** When the wake signal was last sent, for the button to say so meanwhile */
let wokenAt = -Infinity;
/** How long the proxy sends it */
const WAKE_MS = 10000;

/**
 * Wake the console: shown while the input's proxy can (it was registered with
 * a Switch 2). Whether the console sleeps nobody can tell, so it stays usable
 */
function renderWake(link) {
  const button = $("console-wake");
  const sending = performance.now() - wokenAt < WAKE_MS;
  button.hidden = !(link.connected && link.can_wake);
  button.disabled = sending;
  const word = t(sending ? "wake.sending" : "wake.start");
  if (button.textContent !== word) button.textContent = word;
}

/**
 * A program's start and stop buttons: hidden when it is not configured, its
 * command and how it last ended in their tooltips.
 */
function renderProgram(program, startId, stopId) {
  const start = $(startId);
  const stop = $(stopId);
  start.hidden = !program || program.running;
  stop.hidden = !program?.running;
  if (!program) return null;
  const title = program.ended
    ? t("console.ended", { how: program.ended, command: program.command })
    : program.command;
  start.title = title;
  stop.title = title;
  return start;
}

/** The window's mute, while it is open with sound */
function renderWindowMute(view, muted) {
  const button = $("window-mute");
  button.hidden = !view?.running || !view.command.includes("--sound");
  button.setAttribute("aria-pressed", String(Boolean(muted)));
  const word = t(muted ? "window.unmute" : "window.mute");
  if (button.textContent !== word) button.textContent = word;
  button.title = t("window.muteTitle");
}

/**
 * The console's window and New job, which the bot and the Replay panel hold
 * back; under the panel's head why one of the programs failed, else what New
 * job is doing, else the console's last word (whose controller it follows)
 */
function renderConsolePrograms(status) {
  const { console: emulator, window: view, new_job: newJob } = status;
  renderProgram(view, "window-open", "window-close");
  renderWindowMute(view, status.window_muted);
  const job = renderProgram(newJob, "new-job", "new-job-stop");
  if (job) {
    const busy = status.bot?.playing
      ? "newJob.botPlays"
      : status.replay?.playing
        ? "newJob.replayPlays"
        : null;
    job.disabled = busy !== null;
    if (busy) job.title = t(busy);
  }
  const failed = [emulator, view, newJob].filter((program) => program?.failed);
  const shown = failed.length
    ? failed.map((program) => program.said ?? program.ended).join(" · ")
    : newJob?.running
      ? (newJob.said ?? "")
      : emulator?.running
        ? (emulator.said ?? "")
        : "";
  const note = $("console-note");
  note.hidden = !shown;
  note.classList.toggle("is-info", !failed.length);
  if (note.textContent !== shown) note.textContent = shown;
}

async function commandConsole(button, action) {
  const error = $("console-error");
  button.disabled = true;
  try {
    const response = await fetch("/api/command", {
      method: "POST",
      headers: { "Content-Type": "application/json" },
      body: JSON.stringify({ action }),
    });
    const reply = await response.json();
    error.hidden = response.ok;
    error.textContent = response.ok ? "" : reply.error;
    return response.ok;
  } catch (e) {
    error.hidden = false;
    error.textContent = String(e);
    return false;
  } finally {
    button.disabled = false;
  }
}

$("console-wake").addEventListener("click", async (event) => {
  if (await commandConsole(event.currentTarget, "wake_console")) {
    wokenAt = performance.now();
    renderWake(shownLink ?? {});
  }
});
$("console-start").addEventListener("click", (event) =>
  commandConsole(event.currentTarget, "console_start"),
);
$("console-stop").addEventListener("click", (event) =>
  commandConsole(event.currentTarget, "console_stop"),
);
$("window-mute").addEventListener("click", (event) =>
  commandConsole(
    event.currentTarget,
    event.currentTarget.getAttribute("aria-pressed") === "true"
      ? "window_unmute"
      : "window_mute",
  ),
);
for (const [id, action] of [
  ["window-open", "window_open"],
  ["window-close", "window_close"],
  ["new-job", "new_job_start"],
  ["new-job-stop", "new_job_stop"],
]) {
  $(id).addEventListener("click", (event) =>
    commandConsole(event.currentTarget, action),
  );
}

function renderVideo(status) {
  player.encodeMs = status.preview_encode_ms;
  player.captureMs = status.capture_ms;
  renderCaptureChip(status);
  // Rebuild the input list only when it changes, so an open menu stays open
  const select = $("video-input");
  const options = [{ id: "", name: "No video" }, ...status.inputs];
  const key = JSON.stringify(options);
  if (select.dataset.key !== key) {
    select.dataset.key = key;
    select.replaceChildren(
      ...options.map(({ id, name }) => new Option(name, id)),
    );
  }
  select.value = status.input ?? "";

  $("video-player").hidden = !status.live;
  $("preview-match").checked = status.preview_matches_recording;
  $("preview-note").textContent =
    `Preview ${status.preview_height}p · ${status.preview_fps} fps`;
  $("preview-note").title = status.preview_matches_recording
    ? ""
    : t("video.previewSize");
  $("record-audio").checked = status.record_audio && !!status.audio_input;
  $("record-audio").disabled = !status.audio_input;
  $("audio-note").textContent = !status.audio_input
    ? "No sound source in config.toml"
    : status.audio_live
      ? "Sound arriving"
      : "No sound arriving";
  $("audio-note").title = status.audio_input ?? "";
  $("no-signal").hidden = status.live;
  $("video-look").hidden = !status.resting_since_ms;
  if (!status.input) {
    $("video-title").textContent = "No video source";
    $("video-message").textContent = "Pick an input above";
  } else if (status.resting_since_ms) {
    $("video-title").textContent = t("video.resting", {
      time: clockTime(status.resting_since_ms),
    });
    $("video-message").textContent = t("video.restingNote");
  } else if (status.error) {
    $("video-title").textContent = "Video input unavailable";
    // A busy capture card is almost always OBS holding it
    $("video-message").textContent = status.error.includes("busy")
      ? "The device is busy. Close OBS or anything else using it."
      : status.error;
  } else {
    $("video-title").textContent = "Starting video…";
    $("video-message").textContent = status.input;
  }
  // Keep an open menu alone; only follow the server when not being edited
  for (const [id, value] of [
    ["video-height", status.record_height],
    ["video-fps", status.record_fps],
  ]) {
    const select = $(id);
    if (document.activeElement !== select) select.value = String(value);
  }
}

// ---------------------------------------------------------------- status tick

/** Meter severity by fraction used */
const levelOf = (used) =>
  used >= 0.95 ? "critical" : used >= 0.85 ? "warning" : "ok";

function renderMeter(id, used, text) {
  const meter = $(id);
  meter.dataset.level = levelOf(used);
  meter.querySelector(".meter-fill").style.width =
    `${(used * 100).toFixed(1)}%`;
  meter.querySelector(".meter-value").textContent = text;
}

function setChip(id, level, text, title = "") {
  const chip = $(id);
  chip.dataset.level = level;
  chip.title = title;
  chip.querySelector(".chip-text").textContent = text;
}

/** The link as the last status gave it: undefined before the first, null
 * while the dashboard is offline */
let shownLink;

/** The top bar's link chips: proxy, controller and latency */
function renderLinkChips(link = shownLink) {
  shownLink = link;
  if (link === undefined) {
    setChip("chip-link", "off", t("chip.connecting"));
    setChip("chip-controller", "off", t("chip.controller"));
    setChip("chip-latency", "off", t("chip.latencyUnknown"));
    return;
  }
  if (link === null) {
    setChip("chip-link", "off", t("chip.offline"));
    setChip("chip-controller", "off", t("chip.noControllerTitle"));
    setChip("chip-latency", "off", t("chip.latencyOff"));
    return;
  }
  const offset = `${link.clock_offset_ms >= 0 ? "+" : "−"}${Math.abs(link.clock_offset_ms)} ms`;
  setChip(
    "chip-link",
    link.connected ? "good" : "critical",
    t(link.connected ? "chip.proxy" : "chip.noProxy"),
    t(link.connected ? "chip.proxyTitle" : "chip.noProxyTitle", {
      address: link.address,
      offset,
    }),
  );
  const input = link.connected && link.input_rate > 0;
  setChip(
    "chip-controller",
    input ? "good" : "critical",
    t(input ? "chip.controller" : "chip.noController"),
    input
      ? t("chip.controllerTitle", { rate: link.input_rate.toFixed(1) })
      : t("chip.noControllerTitle"),
  );
  renderLatency(link.forward_us);
}

function renderStatus(status) {
  const link = status.link;
  renderLinkChips(link);
  renderStorageChip(status.storage ?? null);
  const offset = `${link.clock_offset_ms >= 0 ? "+" : "−"}${Math.abs(link.clock_offset_ms)} ms`;
  const input = link.connected && link.input_rate > 0;
  $("input-rate").textContent = input
    ? `${link.input_rate.toFixed(1)} Hz · clock ${offset}`
    : "No input";
  procon.classList.toggle("is-idle", !input);
  $("procon-3d").classList.toggle("is-idle", !input);

  renderRecorder(status.recorder);
  renderGameSettings(status.game_settings);
  renderReplay(status.replay);
  renderTechniques(status.techniques);
  renderVideo(status.video);
  renderWake(link);
  renderConsole(status.console);
  renderConsolePrograms(status);
  liveSound.render(status);
  // Live rate per second; per hour uses the session's average, which is far
  // steadier than the live rate (video bitrate swings with what is on screen)
  const { rates, sizes } = status;
  const recordedSecs = status.recorder.elapsed_ms / 1000;
  const perHour = (bytes) =>
    recordedSecs >= 5
      ? `${formatBytes((bytes / recordedSecs) * 3600)}/h avg`
      : "…/h";
  for (const stream of ["controller", "video"]) {
    $(`rate-${stream}`).textContent = `${formatBytes(rates[stream])}/s`;
    $(`note-${stream}`).textContent =
      `${perHour(sizes[stream])} · ${formatBytes(sizes[stream])} so far`;
  }
  const sessionBytes = sizes.controller + sizes.video;
  // Time left on disk only makes sense while writing
  const writeRate =
    status.recorder.state === "recording" && recordedSecs >= 5
      ? sessionBytes / recordedSecs
      : 0;
  $("size-session").textContent = formatBytes(sessionBytes);
  $("note-session").textContent =
    recordedSecs >= 5
      ? `${perHour(sessionBytes)} in total`
      : "controller and video";
  if (sizes.all_sessions !== null) {
    $("size-all").textContent = formatBytes(sizes.all_sessions);
  }
  $("dropped-note").textContent =
    link.dropped > 0
      ? `⚠ ${link.dropped.toLocaleString("en-US")} frames dropped`
      : "No frames dropped";

  const disk = status.disk;
  if (disk.total > 0) {
    const used = 1 - disk.free / disk.total;
    renderMeter(
      "meter-disk",
      used,
      `${formatBytes(disk.free)} free of ${formatBytes(disk.total)}`,
    );
    const level = levelOf(used);
    const left =
      writeRate > 0
        ? `Room for about ${formatSpan(disk.free / writeRate)} at this rate`
        : "";
    $("disk-note").textContent =
      level === "ok" ? left : `⚠ Low disk space. ${left}`;
  }

  const memory = status.memory;
  if (memory.total > 0) {
    renderMeter(
      "meter-mem",
      1 - memory.available / memory.total,
      `${formatBytes(memory.available)} free of ${formatBytes(memory.total)}`,
    );
  }
}

/** Time reports spend in the proxy, from reading them to the Switch taking them */
function renderLatency(forward) {
  if (!forward) {
    setChip(
      "chip-latency",
      "off",
      t("chip.latencyUnknown"),
      t("chip.latencyUnknownTitle"),
    );
    return;
  }
  const mean = forward.mean / 1000;
  const max = forward.max / 1000;
  setChip(
    "chip-latency",
    max < 4 ? "good" : max < 10 ? "warning" : "critical",
    `+${mean.toFixed(1)} ms`,
    t("chip.latencyTitle", { mean: mean.toFixed(2), max: max.toFixed(2) }),
  );
}

// ------------------------------------------------------------- input overlay

/** Button labels drawn on the video, in this order */
const HUD_KEYS = [
  ["zl", "ZL"],
  ["l", "L"],
  ["minus", "−"],
  ["l_stick", "LS"],
  ["up", "↑"],
  ["down", "↓"],
  ["left", "←"],
  ["right", "→"],
  ["y", "Y"],
  ["x", "X"],
  ["b", "B"],
  ["a", "A"],
  ["r_stick", "RS"],
  ["plus", "+"],
  ["r", "R"],
  ["zr", "ZR"],
  ["home", "HOME"],
  ["capture", "CAP"],
];

/** Recent states with their arrival time, to match the delayed picture */
const hud = { history: [] };

function pushHud(now, state) {
  hud.history.push({ t: now, state });
  while (hud.history.length && hud.history[0].t < now - 2000)
    hud.history.shift();
}

/**
 * Draw the inputs the Switch had when the frame on screen was sent: the
 * preview runs behind by its encoding plus player buffer, so pick the state
 * from that long ago
 */
function renderHud(now) {
  const svg = $("input-hud");
  const show = view.hud && !$("video-player").hidden && hud.history.length > 0;
  // An SVG element has no hidden property, only the attribute
  svg.toggleAttribute("hidden", !show);
  if (!show) return;
  const delay =
    (player.captureMs ?? 0) + (player.encodeMs ?? 0) + (player.lag ?? 0) * 1000;
  let entry = hud.history[0];
  for (const item of hud.history) {
    if (item.t > now - delay) break;
    entry = item;
  }
  const state = entry.state;
  const gyro = state.gyro[0] ?? { gyro_y: 0, gyro_z: 0 };
  drawInputHud(svg, {
    left: [stickPercent(state.left_stick.x), stickPercent(state.left_stick.y)],
    right: [
      stickPercent(state.right_stick.x),
      stickPercent(state.right_stick.y),
    ],
    pressed: new Set(
      Object.keys(state.buttons).filter((b) => state.buttons[b]),
    ),
    yaw: gyro.gyro_z * GYRO_DPS,
    pitch: gyro.gyro_y * GYRO_DPS,
  });
}

/**
 * Draw inputs on an input overlay SVG (the Studio's, or a copy): sticks as
 * [x, y] in -100..100, the set of pressed button names, and yaw and pitch
 * rates in °/s (a full bar is 360 °/s either way)
 */
function drawInputHud(svg, { left, right, pressed, yaw, pitch }) {
  const part = (name) => svg.querySelector(`[data-hud="${name}"]`);
  for (const [side, [x, y]] of [
    ["l", left],
    ["r", right],
  ]) {
    const dot = part(`stick-${side}`);
    dot.setAttribute("cx", ((x / 100) * 20).toFixed(1));
    dot.setAttribute("cy", ((-y / 100) * 20).toFixed(1));
  }

  // Pressed buttons as a centred row of keys; rebuilt only when they change
  const keys = HUD_KEYS.filter(([name]) => pressed.has(name));
  const names = keys.map(([name]) => name).join();
  if (names !== svg.dataset.keys) {
    svg.dataset.keys = names;
    const width = (label) => 12 + label.length * 7;
    const total = keys.reduce((sum, [, label]) => sum + width(label) + 4, -4);
    let x = -total / 2;
    part("buttons").replaceChildren(
      ...keys.map(([, label]) => {
        const key = svgEl("g", {
          class: "hud-key",
          transform: `translate(${x} -10)`,
        });
        key.append(
          svgEl("rect", { width: width(label), height: 20, rx: 4 }),
          Object.assign(
            svgEl("text", {
              x: width(label) / 2,
              y: 14,
              "text-anchor": "middle",
            }),
            {
              textContent: label,
            },
          ),
        );
        x += width(label) + 4;
        return key;
      }),
    );
  }

  for (const [name, dps] of [
    ["yaw", yaw],
    ["pitch", pitch],
  ]) {
    const share = Math.max(-1, Math.min(1, dps / 360));
    const bar = part(name);
    bar.setAttribute("x", String(94 + Math.min(0, share) * 60));
    bar.setAttribute("width", String(Math.abs(share) * 60));
  }
}

// ----------------------------------------------------------------- websocket

let latestState = null;
let latestOrientation = null;

function markOffline() {
  renderLinkChips(null);
  procon.classList.add("is-idle");
  $("procon-3d").classList.add("is-idle");
}

function connect() {
  const scheme = location.protocol === "https:" ? "wss" : "ws";
  const socket = new WebSocket(`${scheme}://${location.host}/ws`);
  socket.binaryType = "arraybuffer";
  socket.onopen = () => {
    previewSocket = socket;
    previewTold = null;
    tellPreview();
  };
  socket.onmessage = (event) => {
    // Binary messages are the video preview stream
    if (event.data instanceof ArrayBuffer) {
      onPreviewChunk(event.data);
      return;
    }
    const message = JSON.parse(event.data);
    if (message.type === "state") {
      latestState = message.state;
      latestOrientation = message.orientation;
      pushHud(performance.now(), message.state);
      if (latestState.gyro.length)
        pushGyro(performance.now(), latestState.gyro[0]);
    } else if (message.type === "status") {
      renderStatus(message);
      // AgentZero playing the Switch, for Stop bot over every app
      window.dispatchEvent(new CustomEvent("bot", { detail: message.bot }));
      // The software console's game, for the Studio's map
      window.dispatchEvent(
        new CustomEvent("game-state", { detail: message.game_state ?? null }),
      );
      window.dispatchEvent(
        new CustomEvent("job-setup", {
          detail: { setup: message.job_setup, newJob: message.new_job },
        }),
      );
      // A running RL job's reward, for the overlay over the preview
      window.dispatchEvent(
        new CustomEvent("rl-live", { detail: Boolean(message.rl_live) }),
      );
      // A playing bot's predictions, in the same overlay
      window.dispatchEvent(
        new CustomEvent("bot-live", { detail: Boolean(message.bot_live) }),
      );
      // Orders to the bot have a file to go to
      window.dispatchEvent(
        new CustomEvent("orders", { detail: Boolean(message.orders) }),
      );
    } else if (message.type === "agent") {
      // AgentZero's action, for the Predictor's online mode
      window.dispatchEvent(new CustomEvent("agent", { detail: message }));
    }
  };
  socket.onclose = () => {
    markOffline();
    setTimeout(connect, 1500);
  };
}

// Render at display rate no matter how fast reports arrive
function frame(now) {
  // The Studio's views only while it is shown; the newest state waits for it
  if (studioShown()) {
    if (latestState) {
      renderState(latestState, latestOrientation);
      latestState = null;
    }
    drawChart(now);
    updateReplayClock(now);
    renderHud(now);
  }
  updateClock(now);
  requestAnimationFrame(frame);
}

// The shell's words that scripts write: the rail's tooltip, the status chips
window.addEventListener("lang-change", () => {
  markView();
  renderLinkChips();
  renderCaptureChip();
  renderStorageChip();
  $("chip-rec").title = t(`chip.rec.${recorder.state}Title`);
});

renderLinkChips();
// A status goes to every app's script, and those after this one have not run yet
document.addEventListener("DOMContentLoaded", connect);
requestAnimationFrame(frame);
