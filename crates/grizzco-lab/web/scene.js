// What Cuttlefish saw: the scene an answer about the video was given
// (cuttlefish::scene: the scene call's JSON, or one the player corrected;
// POST chat's `scene`, kept with the message in review.json), folded under
// the answer beside what it looked up and the usage line, as a short list:
// the HUD (each value with where it came from), the player, teammates, the
// Salmonids (named in the page's language from GET
// /api/cuttlefish/scene/salmonids), terrain, eggs on the ground and what it
// could not make out. "Correct the scene" opens the editor
// (#cf-scene-dialog in index.html): the HUD's values, a row per Salmonid
// (which, where, what it does, the threat, the frames it is on) and the
// whole scene as JSON for the rest. Saving keeps the correction beside
// Cuttlefish's own scene (`corrected`, `corrected_ms`: data for measuring
// how well he sees); "Ask again with this scene" also asks the question
// again with it, which skips the scene call. Shared as
// window.cuttlefishScene by cuttlefish.js; uses the helpers of i18n.js,
// app.js and player.js (t, i18nLang, $, escapeHtml) and source.js's usage
// line.
"use strict";

(() => {
  /** The closed values of a Salmonid, as the scene's schema has them */
  const SIDES = ["left", "centre", "right"];
  const DISTANCES = ["near", "mid", "far"];
  const THREATS = ["low", "medium", "high"];

  /** The Salmonids a scene names, `[{id, names}]`, once asked for */
  let known = null;
  /** The request for them under way */
  let asking = null;

  /** Asks the lab for the Salmonids once; an answer redraws the chat
   * (`cuttlefish-scene-names`), a failure is asked again next time */
  function loadSalmonids() {
    if (known || asking) return asking;
    asking = fetch("/api/cuttlefish/scene/salmonids")
      .then((r) => (r.ok ? r.json() : Promise.reject(new Error(r.statusText))))
      .then((data) => {
        known = data.salmonids ?? [];
        window.dispatchEvent(new CustomEvent("cuttlefish-scene-names"));
      })
      .catch(() => {})
      .finally(() => {
        asking = null;
      });
    return asking;
  }

  /** A Salmonid's name in the page's language, else English, else its id */
  function salmonidName(id) {
    const s = known?.find((x) => x.id === id);
    return s?.names?.[i18nLang()] ?? s?.names?.en ?? id;
  }

  /** A glossary id as words (`spawning-grounds` → Spawning grounds); any
   * other name as written */
  function pretty(id) {
    if (!/^[a-z0-9]+(-[a-z0-9]+)*$/.test(id ?? "")) return id ?? "";
    const words = id.replace(/-/g, " ");
    return words[0].toUpperCase() + words.slice(1);
  }

  /** A closed value in words: its key's text, else as written */
  function word(prefix, value) {
    const key = `${prefix}.${value}`;
    const text = t(key);
    return text === key ? value : text;
  }

  /** Where a HUD value came from, as a small tag */
  const origin = (from) =>
    from
      ? ` <span class="cf-kind">${escapeHtml(word("cf.scene.from", from))}</span>`
      : "";

  /** Seconds of the video, short */
  const at = (s) => `${Number(s).toFixed(1)} s`;

  /** The HUD's values with where they came from: one tag after them all
   * when they share it, else a tag after each */
  function hudHtml(hud) {
    const values = [];
    if (hud?.wave)
      values.push([
        hud.wave.extra
          ? t("cf.scene.xtra")
          : t("cf.scene.wave", { n: hud.wave.value }),
        hud.wave.from,
      ]);
    if (hud?.timer_s)
      values.push([
        t("cf.scene.timer", { s: Math.round(hud.timer_s.value) }),
        hud.timer_s.from,
      ]);
    if (hud?.eggs)
      values.push([
        t("cf.scene.eggs", {
          delivered: hud.eggs.delivered,
          quota: hud.eggs.quota,
        }),
        hud.eggs.from,
      ]);
    if (!values.length) return "";
    const shared = values.every(([, from]) => from === values[0][1]);
    if (shared)
      return (
        values.map(([text]) => escapeHtml(text)).join(" · ") +
        origin(values[0][1])
      );
    return values
      .map(([text, from]) => escapeHtml(text) + origin(from))
      .join(" · ");
  }

  /** One Salmonid as a line: which, how many, where, what it does, the
   * threat and the frames it is on */
  function salmonidHtml(s) {
    const where = [
      s.side && word("cf.scene.side", s.side),
      s.distance && word("cf.scene.distance", s.distance),
      s.place,
    ].filter((x) => x && x !== "unknown");
    const seen = s.seen_s ?? [];
    const times = seen.length
      ? t("cf.scene.seen", {
          times:
            seen.length > 2
              ? `${at(seen[0])}–${at(seen[seen.length - 1])}`
              : seen.map(at).join(", "),
        })
      : "";
    const parts = [
      ...where.map(escapeHtml),
      s.doing && escapeHtml(s.doing),
      s.threat &&
        `<span class="cf-threat" data-threat="${escapeHtml(s.threat)}">${escapeHtml(word("cf.scene.threat", s.threat))}</span>`,
      times && escapeHtml(times),
    ].filter(Boolean);
    const count = s.count > 1 ? ` ×${s.count}` : "";
    return `<li><b>${escapeHtml(salmonidName(s.id))}</b>${count}${parts.length ? ` · ${parts.join(" · ")}` : ""}</li>`;
  }

  /** A scene as a short list (nothing for a part it left empty) */
  function listHtml(scene) {
    const rows = [];
    const row = (key, html) => {
      if (html) rows.push(`<dt>${escapeHtml(t(key))}</dt><dd>${html}</dd>`);
    };
    const list = (items) =>
      items.length
        ? `<ul>${items.map((x) => `<li>${escapeHtml(x)}</li>`).join("")}</ul>`
        : "";
    row("cf.scene.hud", hudHtml(scene.hud));
    const p = scene.player ?? {};
    row(
      "cf.scene.player",
      escapeHtml(
        [
          p.weapon && pretty(p.weapon),
          p.special && pretty(p.special),
          p.form && p.form !== "unknown" && word("cf.scene.form", p.form),
          p.place,
          p.carrying_egg ? t("cf.scene.carrying") : "",
        ]
          .filter(Boolean)
          .join(" · "),
      ),
    );
    row(
      "cf.scene.teammates",
      list(
        (scene.teammates ?? []).map((m) =>
          [m.place, m.state].filter(Boolean).join(": "),
        ),
      ),
    );
    const salmonids = scene.salmonids ?? [];
    row(
      "cf.scene.salmonids",
      salmonids.length
        ? `<ul>${salmonids.map(salmonidHtml).join("")}</ul>`
        : "",
    );
    const terrain = scene.terrain ?? {};
    row(
      "cf.scene.terrain",
      list([
        ...(terrain.walls ?? []).map((w) => `${t("cf.scene.walls")}: ${w}`),
        ...(terrain.basket
          ? [`${t("cf.scene.basket")}: ${terrain.basket}`]
          : []),
        ...(terrain.high_ground ?? []).map(
          (h) => `${t("cf.scene.high")}: ${h}`,
        ),
      ]),
    );
    row(
      "cf.scene.eggsOnGround",
      list(
        (scene.eggs_on_ground ?? []).map((e) =>
          [e.count > 1 ? `×${e.count}` : "", e.place].filter(Boolean).join(" "),
        ),
      ),
    );
    row("cf.scene.unsure", list(scene.unsure ?? []));
    const summary = scene.summary
      ? `<p class="cf-scene-summary">${escapeHtml(scene.summary)}</p>`
      : "";
    if (!summary && !rows.length)
      return `<p class="panel-note">${escapeHtml(t("cf.scene.nothing"))}</p>`;
    return `${summary}${rows.length ? `<dl class="cf-scene-list">${rows.join("")}</dl>` : ""}`;
  }

  /** The scene an answer was given, folded under it: the player's
   * correction once made, else the scene itself; what the scene call had
   * and used; "Correct the scene". Why there is none when the scene call
   * failed; nothing for an answer without a video. */
  function html(message) {
    if (message.scene_error && !message.scene)
      return `<p class="cf-usage panel-note">${escapeHtml(t("cf.scene.failed", { error: message.scene_error }))}</p>`;
    const record = message.scene;
    if (!record?.scene) return "";
    if (!known) loadSalmonids();
    const shown = record.corrected ?? record.scene;
    const title =
      record.by === "person" ? t("cf.scene.titleYours") : t("cf.scene.title");
    const corrected = record.corrected
      ? ` <span class="cf-kind" title="${escapeHtml(
          t("cf.scene.correctedTitle", {
            time: new Date(record.corrected_ms ?? 0).toLocaleString(
              i18nLocale(),
            ),
          }),
        )}">${escapeHtml(t("cf.scene.corrected"))}</span>`
      : "";
    const hints = record.by === "person" ? null : (record.hints ?? []);
    const hintLine = hints
      ? `<p class="cf-usage panel-note">${escapeHtml(
          hints.length
            ? t("cf.scene.hints", {
                list: hints.map((h) => word("cf.scene.hint", h)).join(", "),
              })
            : t("cf.scene.noHints"),
        )}</p>`
      : "";
    const usage = window.cuttlefishSource?.usage(record) ?? "";
    return `<details class="cf-sources cf-scene"><summary>${escapeHtml(title)}${corrected}</summary>
      <div class="cf-scene-body">
        ${listHtml(shown)}
        ${hintLine}
        ${usage}
        <div class="cf-msg-tools"><button type="button" class="mode-toggle cf-mini" data-scene-edit>${escapeHtml(t("cf.scene.edit"))}</button></div>
      </div>
    </details>`;
  }

  // ------------------------------------------------------------ the editor

  /** The editor's state: the scene being edited, what it was opened with,
   * and what to do with it */
  const editor = {
    draft: null,
    opened: null,
    onSave: null,
    onAsk: null,
    /** JSON typed in the text box and not taken into the form yet */
    jsonTyped: false,
  };

  const dialog = () => $("cf-scene-dialog");

  function status(text, failed = false) {
    const line = $("cf-scene-status");
    line.textContent = text;
    line.classList.toggle("level-critical", failed);
  }

  /** `<option>`s of `values` in words, the current one selected; a value
   * not among them is offered too */
  function options(values, current, prefix, name = (v) => word(prefix, v)) {
    const all =
      current && !values.includes(current) ? [current, ...values] : values;
    return all
      .map(
        (v) =>
          `<option value="${escapeHtml(v)}"${v === current ? " selected" : ""}>${escapeHtml(name(v))}</option>`,
      )
      .join("");
  }

  /** A row of the Salmonids' list: which, how many, where, the threat and
   * the frames on one line, what it does on the next */
  function rowHtml(s, i) {
    const ids = (known ?? []).map((k) => k.id);
    const field = (label, inner, wide = false) =>
      `<label class="cf-alias-field${wide ? " cf-scene-doing" : ""}"><span>${escapeHtml(t(label))}</span>${inner}</label>`;
    return `<li class="cf-scene-row" data-row="${i}">
      ${field("cf.scene.kindLabel", `<select class="select" data-field="id">${options(ids, s.id, "", salmonidName)}</select>`)}
      ${field("cf.scene.countLabel", `<input class="select" type="number" min="1" data-field="count" value="${escapeHtml(s.count ?? 1)}">`)}
      ${field("cf.scene.sideLabel", `<select class="select" data-field="side">${options(SIDES, s.side, "cf.scene.side")}</select>`)}
      ${field("cf.scene.distanceLabel", `<select class="select" data-field="distance">${options(DISTANCES, s.distance, "cf.scene.distance")}</select>`)}
      ${field("cf.scene.threatLabel", `<select class="select" data-field="threat">${options(THREATS, s.threat, "cf.scene.threat")}</select>`)}
      ${field("cf.scene.seenLabel", `<input class="select" data-field="seen_s" value="${escapeHtml((s.seen_s ?? []).join(", "))}">`)}
      <button type="button" class="mode-toggle cf-mini" data-remove title="${escapeHtml(t("cf.scene.remove"))}" aria-label="${escapeHtml(t("cf.scene.remove"))}">×</button>
      ${field("cf.scene.doingLabel", `<input class="select" data-field="doing" value="${escapeHtml(s.doing ?? "")}">`, true)}
    </li>`;
  }

  /** The form from the draft: the HUD's values and a row per Salmonid */
  function fillForm() {
    const hud = editor.draft.hud ?? {};
    $("cf-scene-wave").value = hud.wave?.value ?? "";
    $("cf-scene-extra").checked = Boolean(hud.wave?.extra);
    $("cf-scene-timer").value =
      hud.timer_s?.value != null ? Math.round(hud.timer_s.value) : "";
    $("cf-scene-eggs").value = hud.eggs?.delivered ?? "";
    $("cf-scene-quota").value = hud.eggs?.quota ?? "";
    $("cf-scene-rows").innerHTML = (editor.draft.salmonids ?? [])
      .map(rowHtml)
      .join("");
  }

  /** The draft as JSON in the text box, unless it is being typed in */
  function showJson() {
    const box = $("cf-scene-json");
    if (document.activeElement !== box)
      box.value = JSON.stringify(editor.draft, null, 2);
  }

  /** A number typed, or null */
  const number = (id) => {
    const v = $(id).value.trim();
    return v === "" || !Number.isFinite(Number(v)) ? null : Number(v);
  };

  /** The draft from the form: the HUD's values (one left as the editor
   * opened it keeps its source, one changed is the player's, `from:
   * person`), the Salmonids' rows; the rest as it was */
  function readForm() {
    const draft = editor.draft;
    const was = editor.opened.hud ?? {};
    const hud = { ...(draft.hud ?? {}) };
    const wave = number("cf-scene-wave");
    const extra = $("cf-scene-extra").checked;
    hud.wave =
      wave == null && !extra
        ? null
        : was.wave &&
            wave === was.wave.value &&
            extra === Boolean(was.wave.extra)
          ? was.wave
          : { value: wave ?? 0, extra, from: "person" };
    const timer = number("cf-scene-timer");
    hud.timer_s =
      timer == null
        ? null
        : was.timer_s && timer === Math.round(was.timer_s.value)
          ? was.timer_s
          : { value: timer, from: "person" };
    const eggs = number("cf-scene-eggs");
    const quota = number("cf-scene-quota");
    hud.eggs =
      eggs == null || quota == null
        ? null
        : was.eggs && eggs === was.eggs.delivered && quota === was.eggs.quota
          ? was.eggs
          : { delivered: eggs, quota, from: "person" };
    draft.hud = hud;
    draft.salmonids = [...$("cf-scene-rows").children].map((row, i) => {
      const value = (key) =>
        row.querySelector(`[data-field="${key}"]`)?.value ?? "";
      const old = draft.salmonids?.[i] ?? {};
      return {
        ...old,
        id: value("id"),
        count: Math.max(1, parseInt(value("count"), 10) || 1),
        side: value("side"),
        distance: value("distance"),
        doing: value("doing").trim(),
        threat: value("threat"),
        seen_s: value("seen_s")
          .split(/[,\s]+/)
          .filter(Boolean)
          .map(Number)
          .filter(Number.isFinite),
      };
    });
  }

  /** The JSON typed, as the draft; false (and why, in the status) when it
   * is no scene */
  function takeJson() {
    try {
      const parsed = JSON.parse($("cf-scene-json").value);
      if (!parsed || typeof parsed !== "object" || Array.isArray(parsed))
        throw new Error(t("cf.scene.notObject"));
      editor.draft = parsed;
      status("");
      return true;
    } catch (error) {
      status(t("cf.scene.badJson", { error: error.message }), true);
      return false;
    }
  }

  /** Opens the editor on `message`'s scene (its correction once made):
   * `onSave(scene)` keeps a correction, `onAsk(scene)` asks again with it */
  async function edit(message, { onSave, onAsk }) {
    const record = message.scene;
    if (!record?.scene) return;
    const scene = structuredClone(record.corrected ?? record.scene);
    editor.draft = scene;
    editor.opened = structuredClone(scene);
    editor.onSave = onSave;
    editor.onAsk = onAsk;
    status("");
    fillForm();
    showJson();
    dialog().showModal();
    // The names of the Salmonids, when the list came only now
    if (!known) {
      await loadSalmonids();
      if (known && dialog().open) {
        readForm();
        fillForm();
      }
    }
  }

  /** The scene as the form and the text box have it, or null */
  function finished() {
    if (document.activeElement === $("cf-scene-json") || editor.jsonTyped) {
      editor.jsonTyped = false;
      if (!takeJson()) return null;
      fillForm();
    }
    readForm();
    return editor.draft;
  }

  document.addEventListener("DOMContentLoaded", () => {
    const form = $("cf-scene-form");
    if (!form) return;
    // A change in the form shows in the JSON; JSON typed replaces the form
    form.addEventListener("input", (event) => {
      if (event.target.id === "cf-scene-json") {
        editor.jsonTyped = true;
        return;
      }
      readForm();
      showJson();
    });
    $("cf-scene-json").addEventListener("change", () => {
      editor.jsonTyped = false;
      if (takeJson()) fillForm();
    });
    $("cf-scene-rows").addEventListener("click", (event) => {
      const remove = event.target.closest("[data-remove]");
      if (!remove) return;
      readForm();
      const i = Number(remove.closest("[data-row]").dataset.row);
      editor.draft.salmonids.splice(i, 1);
      fillForm();
      showJson();
    });
    $("cf-scene-add").addEventListener("click", () => {
      readForm();
      editor.draft.salmonids = [
        ...(editor.draft.salmonids ?? []),
        {
          id: known?.[0]?.id ?? "",
          count: 1,
          side: "centre",
          distance: "mid",
          place: null,
          doing: "",
          threat: "medium",
          seen_s: [],
        },
      ];
      fillForm();
      showJson();
      $("cf-scene-rows").lastElementChild?.querySelector("select")?.focus();
    });
    $("cf-scene-save").addEventListener("click", () => {
      const scene = finished();
      if (!scene) return;
      editor.onSave?.(scene);
      dialog().close();
    });
    form.addEventListener("submit", (event) => {
      event.preventDefault();
      const scene = finished();
      if (!scene) return;
      editor.onSave?.(scene);
      const asked = editor.onAsk?.(scene);
      if (asked === false) return status(t("cf.scene.busy"), true);
      dialog().close();
    });
    $("cf-scene-cancel").addEventListener("click", () => dialog().close());
  });

  window.cuttlefishScene = { html, edit };
})();
