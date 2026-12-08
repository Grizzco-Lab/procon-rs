// The reward overlay: a running RL job's `live.json` (`[video] rl_live`, through
// `GET /api/studio/rl-live`) drawn over the Studio's live preview, and a playing
// bot's predictions (`[video] bot_live`, `GET /api/studio/bot-live`) under it. It
// asks only while the preview shows and its toggle is on; a file that is absent or
// stale hides what it says.

(() => {
  /** How long after an answer it asks again, ms: about 4 times a second */
  const ASK_EVERY_MS = 250;
  /** A file not rewritten for this long says nothing of now, ms */
  const STALE_MS = 5000;
  /** An event has faded out at this age, s */
  const FADE_S = 8;
  /** Death in 4 s from these on is shown amber, then red */
  const DEATH_MID = 0.2;
  const DEATH_HIGH = 0.5;

  const box = $("rl-live");
  const toggle = $("rl-toggle");
  /** The status says a file is named */
  let configured = false;
  let botConfigured = false;
  let on = true;
  try {
    on = localStorage.getItem("procon-rl") !== "false";
  } catch {
    // Storage may be unavailable; use the default
  }
  /** The latest answers, and the one pending ask of the chain */
  let live = null;
  let bot = null;
  let asking = false;
  let nextAsk = null;

  const shown = () =>
    (configured || botConfigured) &&
    on &&
    studioShown() &&
    !$("video-player").hidden;

  /** A signed number, with a true minus */
  const signed = (x, digits) =>
    `${x > 0 ? "+" : x < 0 ? "−" : ""}${Math.abs(x).toFixed(digits)}`;
  const signClass = (x) => (x > 0 ? "is-gain" : x < 0 ? "is-cost" : "");
  /** A word of the page's language for the job's name, else the name itself */
  const word = (key, name) => (I18N.en[key] ? t(key) : name);

  const freshOf = (file) =>
    shown() && file && Date.now() - Number(file.updated_ms) <= STALE_MS;

  /** The bot's predictions on a line of the box; `~` on a number is an estimate, until it is calibrated */
  function renderBot() {
    const known = (x) => Number.isFinite(x);
    const mark = bot.calibrated ? "" : "~";
    const death = $("bot-death");
    death.textContent = known(bot.death_4s)
      ? `${mark}${Math.round(bot.death_4s * 100)}%`
      : "–";
    const level =
      bot.death_4s >= DEATH_HIGH
        ? "is-high"
        : bot.death_4s >= DEATH_MID
          ? "is-mid"
          : "is-low";
    death.className = `bot-percent ${known(bot.death_4s) ? level : ""}`;
    $("bot-build").textContent =
      typeof bot.build === "string" ? `· ${bot.build}` : "";
    const rest = [
      known(bot.eggs_total)
        ? t("rl.bot.eggs", { n: `${mark}${bot.eggs_total.toFixed(1)}` })
        : null,
      known(bot.clear)
        ? t("rl.bot.clear", { rate: `${mark}${Math.round(bot.clear * 100)}` })
        : null,
    ].filter(Boolean);
    $("bot-rest").textContent = rest.join(" · ");
    const plan = $("bot-plan");
    plan.textContent = typeof bot.plan === "string" ? bot.plan : "";
    plan.hidden = !plan.textContent;
  }

  /** Wave and time, whichever file says them, as the reward's row */
  function meta(file) {
    const known = (x) => Number.isFinite(x);
    return [
      known(file.t_s) ? `${file.t_s.toFixed(0)} s` : null,
      known(file.wave) ? t("rl.wave", { n: file.wave }) : null,
      known(file.speed_x) ? `×${file.speed_x.toFixed(1)}` : null,
    ]
      .filter(Boolean)
      .join(" · ");
  }

  function render() {
    const fresh = freshOf(live);
    const botFresh = freshOf(bot);
    box.hidden = !fresh && !botFresh;
    for (const id of ["rl-head", "rl-reward", "rl-events", "rl-foot"]) {
      $(id).hidden = !fresh;
    }
    $("bot-line").hidden = !botFresh;
    if (botFresh) renderBot();
    else $("bot-plan").hidden = true;
    // While the bot plays, its job is the one number shown: its kept jobs go by it, and the reward's own count of
    // episodes runs apart from it (14 behind on 11-08)
    const job =
      botFresh && Number.isFinite(bot.job)
        ? t("rl.bot.job", { n: bot.job })
        : null;
    if (!fresh) {
      if (botFresh)
        $("rl-meta").textContent = [job, meta(bot)].filter(Boolean).join(" · ");
      return;
    }
    const late = Math.max(0, Date.now() - live.updated_ms) / 1000;
    const known = (x) => Number.isFinite(x);

    $("rl-head").textContent = [
      word(`rl.phase.${live.phase}`, live.phase),
      job ??
        (known(live.episode) ? t("rl.episode", { n: live.episode }) : null),
    ]
      .filter(Boolean)
      .join(" · ");
    const reward = $("rl-reward");
    reward.textContent = known(live.reward) ? signed(live.reward, 2) : "–";
    reward.className = `rl-reward ${live.reward < 0 ? "is-cost" : ""}`;
    $("rl-meta").textContent = meta(live);
    $("rl-events").innerHTML = (Array.isArray(live.events) ? live.events : [])
      .map((event) => ({
        ...event,
        age: (Number(event.age_s) || 0) + late,
        value: Number(event.value) || 0,
      }))
      .filter((event) => event.age < FADE_S)
      .sort((a, b) => a.age - b.age)
      .map(
        (event) =>
          `<li class="${signClass(event.value)}" style="opacity:${(1 - event.age / FADE_S).toFixed(2)}"><span>${escapeHtml(String(word(`rl.event.${event.name}`, event.name ?? "")))}</span><b>${signed(event.value, 2)}</b></li>`,
      )
      .join("");
    $("rl-foot").textContent = [
      known(live.eval?.clear_rate)
        ? t("rl.clear", {
            rate: Math.round(live.eval.clear_rate * 100),
            jobs: live.eval.jobs ?? "–",
          })
        : null,
    ]
      .filter(Boolean)
      .join(" · ");
  }

  /** A file through the lab: null while it is absent */
  async function read(url) {
    const reply = await fetch(url);
    return reply.status === 200 ? reply.json() : null;
  }

  /** One chain of asks while it shows; a request left behind by leaving is nothing */
  async function ask() {
    nextAsk = null;
    if (asking || !shown()) {
      render();
      return;
    }
    asking = true;
    try {
      [live, bot] = await Promise.all([
        configured ? read("/api/studio/rl-live") : null,
        botConfigured ? read("/api/studio/bot-live") : null,
      ]);
    } catch (error) {
      live = null;
      bot = null;
      if (!isAbort(error)) console.warn(error);
    } finally {
      asking = false;
      render();
      if (shown()) nextAsk = setTimeout(ask, ASK_EVERY_MS);
    }
  }

  /** What may have started or stopped it: asks unless a chain is under way */
  function wake() {
    if (nextAsk === null) ask();
    else render();
  }

  toggle.addEventListener("click", () => {
    on = !on;
    toggle.setAttribute("aria-pressed", String(on));
    try {
      localStorage.setItem("procon-rl", String(on));
    } catch {
      // Keep the choice for this page only
    }
    wake();
  });
  toggle.setAttribute("aria-pressed", String(on));

  window.addEventListener("rl-live", ({ detail }) => {
    configured = detail;
    toggle.hidden = !configured && !botConfigured;
    wake();
  });
  window.addEventListener("bot-live", ({ detail }) => {
    botConfigured = detail;
    toggle.hidden = !configured && !botConfigured;
    wake();
  });
  window.addEventListener("app-route", wake);
  document.addEventListener("visibilitychange", wake);
  window.addEventListener("lang-change", render);
})();
