// Orders to the playing bot, under the Studio's picture (`[studio] orders`,
// `src/studio/orders.rs`): a sentence is sent as typed, the lab answers with the
// order it understood, drawn as chips, and the bot's answers to it are asked for
// while the Studio shows. The usual orders are sentences too, sent the same way.

(() => {
  /** How long after an answer it asks again, ms: soon while an order runs */
  const ASK_EVERY_MS = 500;
  const ASK_IDLE_MS = 2000;
  /** No word from the bot for this long after an order: it does not listen */
  const SILENT_MS = 5000;
  /** A sentence takes the model this long before the page says it is asked, ms */
  const THINKING_MS = 250;
  const USUAL = ["egg", "eggs", "boss", "lessers", "basket", "alive"];
  /** The bot's states an order does not come back from */
  const ENDED = ["done", "cannot", "over"];
  /** The bot's own reasons, by their words */
  const REASONS = {
    "nobody like that there": "nobody",
    "no road there": "road",
    "another order": "another",
    cancelled: "cancelled",
    "its time is up": "time",
  };

  /** The rows of the bot's reward table (`Row` in `orders.rs`); a cost is taken off */
  const ROWS = [
    { row: "kill" },
    { row: "close" },
    { row: "hurt" },
    { row: "egg" },
    { row: "held" },
    { row: "lying" },
    { row: "hp", cost: true },
    { row: "death", cost: true },
    { row: "boss", cost: true },
    { row: "cup" },
  ];
  /** Of two columns, as `.orders-rows` lays them out */
  const ROWS_A_COLUMN = 5;
  /** Rows a mood turns together, shown as one chip when they are alike */
  const MOODS = {
    eggs: ["egg", "held", "lying"],
    fights: ["close", "kill", "hurt"],
    life: ["hp", "death"],
  };
  /** How long a table set by hand stands, s; null until it is changed back */
  const LASTS = [10, 30, null];

  const box = $("orders");
  const form = $("orders-form");
  const input = $("orders-input");
  const cancel = $("orders-cancel");
  const now = $("orders-now");
  const chips = $("orders-chips");
  const stateLine = $("orders-state");
  const note = $("orders-note");

  let configured = false;
  /** The order in the file, the bot's answers to it, and its age in ms by the lab's clock */
  let order = null;
  let answers = [];
  let age = 0;
  /** What the bot's rows are worth as usual, when it told; and how long the sliders' next table stands */
  let pay = null;
  let lasts = 30;
  /** A slider being moved is left alone */
  let dragging = false;
  /** What the page says of the last sentence when it was not sent: a key of the tables and its values */
  let said = null;
  /** Sentences under way, and the timer that says so */
  let asking = false;
  let nextAsk = null;
  let sentence = 0;

  const shown = () => configured && studioShown();
  const last = () => answers.at(-1);
  /** Its time is up, though the bot said nothing of it */
  const late = () => order?.until?.s && age > (order.until.s + 1) * 1000;
  const ended = () => ENDED.includes(last()?.state) || Boolean(late());
  /** The table that counts now: nothing once its order is over */
  const table = () =>
    order && !order.cancel && !ended() ? (order.table ?? {}) : {};

  /** `×4`, without the noise of a float */
  const times = (x) => `×${Number(x.toFixed(2))}`;

  /** "Fish Stick (nearest)": what a step is about */
  function about(what, steps) {
    if (what.place) return t(`orders.place.${what.place}`);
    if (what.eggs_of) {
      const at = Number(what.eggs_of.replace("step", "")) - 1;
      const kind = steps[at]?.what?.kind;
      return kind && at < steps.length - 2
        ? t("orders.eggsOf", { kind: t(`orders.kind.${kind}`) })
        : t("orders.itsEggs");
    }
    return t("orders.which", {
      kind: t(`orders.kind.${what.kind ?? "any"}`),
      which: t(`orders.which.${what.which}`),
    });
  }

  function stepText(step, steps) {
    const what = step.what && about(step.what, steps);
    const key = step.do === "special" && what ? "specialAt" : step.do;
    const how = (step.how ?? []).map((h) => t(`orders.how.${h}`));
    return {
      text: [t(`orders.do.${key}`, { what }), ...how].join(t("orders.comma")),
      worth: step.worth,
    };
  }

  function chip(text, worth, className = "") {
    const el = document.createElement("li");
    el.className = `orders-chip ${className}`;
    el.textContent = text;
    if (worth !== undefined) {
      const b = document.createElement("b");
      b.textContent = times(worth);
      el.append(b);
    }
    return el;
  }

  /** The order as chips: its steps in their order, how to play, and when it ends */
  function drawChips() {
    const steps = order.steps ?? [];
    const at = last()?.step ?? 0;
    const parts = steps.map((step, i) => {
      const { text, worth } = stepText(step, steps);
      const running = !ended() && last()?.state === "doing";
      const el = chip(text, worth, running && i + 1 === at ? "is-now" : "");
      if (i > 0) el.dataset.tie = step.with ? "+" : "→";
      return el;
    });
    parts.push(
      ...moods(order.table ?? {}).map(([key, x]) =>
        chip(t(`orders.row.${key}`), x),
      ),
    );
    // The usual share of everybody else goes without saying
    if (order.others !== undefined && order.others !== 0.4) {
      parts.push(
        order.others === 0
          ? chip(t("orders.others.none"))
          : chip(t("orders.others"), order.others),
      );
    }
    const { done, s } = order.until ?? {};
    const end = [
      done ? t("orders.until.done") : null,
      s ? t("orders.until.s", { s }) : null,
    ].filter(Boolean);
    parts.push(
      chip(
        end.join(t("orders.comma")) || t("orders.until.next"),
        undefined,
        "is-end",
      ),
    );
    chips.replaceChildren(...parts);
  }

  /** The table's rows with how many times they count, a mood's as one */
  function moods(table) {
    const rest = { ...table };
    const out = [];
    for (const [mood, rows] of Object.entries(MOODS)) {
      const x = rest[rows[0]];
      if (x === undefined || !rows.every((row) => rest[row] === x)) continue;
      for (const row of rows) delete rest[row];
      out.push([mood, x]);
    }
    return [...out, ...Object.entries(rest)];
  }

  /** The sliders follow the order there is, whoever gave it */
  function drawTable() {
    const now = table();
    const left = Object.keys(now).length ? secondsLeft() : undefined;
    $("orders-turned").textContent = moods(now)
      .map(([key, x]) => `${t(`orders.row.${key}`)} ${times(x)}`)
      .join(t("orders.comma"));
    $("orders-left").textContent =
      left === undefined ? "" : t("orders.left", { s: left });
    for (const head of $("orders-rows").querySelectorAll(".orders-head")) {
      head.textContent = t(pay ? "orders.head.pay" : "orders.head");
    }
    $("orders-reset").disabled = !Object.keys(now).length;
    for (const button of $("orders-for").children) {
      button.setAttribute(
        "aria-pressed",
        String(button.dataset.s === String(lasts)),
      );
    }
    if (dragging) return;
    for (const { row } of ROWS) drawRow(row, now[row] ?? 1);
  }

  /** One row: its slider at `x` and the number it comes to */
  function drawRow(row, x) {
    const el = $("orders-rows").querySelector(`[data-row="${row}"]`);
    const slider = el.querySelector("input");
    const cost = ROWS.find((r) => r.row === row).cost;
    const worth = pay?.[row];
    slider.value = String(Math.log2(x));
    slider.setAttribute("aria-valuetext", times(x));
    // Times nothing is nothing
    slider.disabled = worth === 0;
    el.classList.toggle("is-turned", x !== 1);
    el.querySelector(".orders-times").textContent = times(x);
    el.querySelector(".orders-worth").textContent = Number.isFinite(worth)
      ? `${cost && worth ? "−" : ""}${Number((worth * x).toFixed(2))}`
      : "";
    el.title = worth === 0 ? t("orders.zero") : "";
  }

  /** Sends the table with one row changed, or for another time */
  function turn(row, x) {
    const rows = { ...table() };
    if (row) rows[row] = x;
    sendOrder({ table: rows, seconds: lasts });
  }

  /** Seconds the order has left; none for one without an end */
  const secondsLeft = () =>
    order?.until?.s
      ? Math.max(0, Math.ceil(order.until.s - age / 1000))
      : undefined;

  /** What the bot does with the order it took, and how long it still does */
  function doing(answer) {
    const left = secondsLeft();
    const { steps } = order;
    if (!steps) {
      return [
        t("orders.now.table"),
        left === undefined
          ? t("orders.until.next")
          : t("orders.now.back", { s: left }),
      ];
    }
    const at = Math.max(0, (answer.step ?? 1) - 1);
    // Beside a boss to leave alone there is the one it goes for
    const step =
      steps.slice(at).find((s) => s.do !== "leave") ?? steps[at] ?? steps[0];
    const { text } = stepText(step, steps);
    const off = /^record \d+, \w+, (\d+) off$/.exec(answer.what ?? "");
    return [
      step.do === "leave" ? text : t("orders.now", { step: text }),
      off ? t("orders.now.distance", { n: off[1] }) : answer.what,
      Number.isFinite(answer.s)
        ? t("orders.now.about", { s: Math.round(answer.s) })
        : left === undefined
          ? t("orders.until.next")
          : t("orders.now.left", { s: left }),
    ];
  }

  function drawState() {
    const answer = last();
    const timeUp = answer && !ENDED.includes(answer.state) && late();
    const state = timeUp
      ? "over"
      : (answer?.state ?? (age > SILENT_MS ? "silent" : "sent"));
    const reason = timeUp ? "time" : REASONS[answer?.why];
    const why = reason ? t(`orders.why.${reason}`) : answer?.why;
    stateLine.dataset.state = state;
    stateLine.textContent = (
      state === "taken" || state === "doing"
        ? [...doing(answer), why]
        : [
            I18N.en[`orders.state.${state}`]
              ? t(`orders.state.${state}`)
              : state,
            why,
          ]
    )
      .filter(Boolean)
      .join(" · ");
  }

  function render() {
    box.hidden = !configured;
    drawTable();
    note.hidden = !said;
    if (said) {
      note.textContent = t(said.key, said.values);
      note.classList.toggle("is-info", said.key !== "orders.failed");
    }
    // After a cancel nothing stands: the bot plays as it always does
    const stands = order && !order.cancel;
    now.hidden = !order;
    chips.hidden = !stands;
    cancel.hidden = !stands || ended();
    now.classList.toggle("is-over", Boolean(stands && ended()));
    if (stands) {
      drawChips();
      drawState();
    } else if (order) {
      stateLine.dataset.state = "over";
      stateLine.textContent = t("orders.cancelled");
    }
  }

  /** Sends a sentence; what was typed stays until it is understood */
  function say(text, typed) {
    return sendOrder({ said: text }, () => {
      if (typed && input.value.trim() === text) input.value = "";
    });
  }

  /** Sends a sentence or a table, and shows what came of it */
  async function sendOrder(what, understood) {
    const turn = ++sentence;
    said = null;
    const thinking = setTimeout(() => {
      if (turn !== sentence) return;
      said = { key: "orders.thinking" };
      render();
    }, THINKING_MS);
    render();
    try {
      const reply = await fetch("/api/studio/orders", {
        method: "POST",
        headers: { "Content-Type": "application/json" },
        body: JSON.stringify(what),
      });
      const answer = await reply.json().catch(() => ({}));
      if (turn !== sentence) return;
      said = null;
      if (reply.ok) {
        [order, answers, age] = [answer.order, [], 0];
        understood?.();
      } else if (answer.why) {
        said = { key: "orders.unmet", values: { why: answer.why } };
      } else if (answer.unclear) {
        said = {
          key: answer.silent ? "orders.unclear.silent" : "orders.unclear",
          values: { left: answer.unclear.join(t("orders.quoteJoin")) },
        };
      } else if (!answer.overtaken) {
        said = {
          key: "orders.failed",
          values: { error: answer.error ?? reply.statusText },
        };
      }
    } catch (error) {
      if (turn === sentence)
        said = { key: "orders.failed", values: { error: error.message } };
    } finally {
      clearTimeout(thinking);
      if (turn === sentence) {
        render();
        soon();
      }
    }
  }

  /** One chain of asks while the Studio shows */
  async function ask() {
    nextAsk = null;
    if (asking || !shown()) return;
    asking = true;
    const turn = sentence;
    try {
      const reply = await fetch("/api/studio/orders");
      // An answer asked for before a sentence was sent knows nothing of it
      if (reply.ok && turn === sentence) {
        const state = await reply.json();
        order = state.order;
        answers = state.answers;
        pay = state.pay;
        age = order ? state.now_ms - Number(order.id) : 0;
        render();
      }
    } catch (error) {
      if (!isAbort(error)) console.warn(error);
    } finally {
      asking = false;
      const runs = order && !order.cancel && !ended();
      if (shown() && nextAsk === null)
        nextAsk = setTimeout(ask, runs ? ASK_EVERY_MS : ASK_IDLE_MS);
    }
  }

  function soon() {
    clearTimeout(nextAsk);
    nextAsk = setTimeout(ask, ASK_EVERY_MS);
  }

  function wake() {
    if (nextAsk === null && !asking) ask();
  }

  form.addEventListener("submit", (event) => {
    event.preventDefault();
    const text = input.value.trim();
    if (text) say(text, true);
  });
  cancel.addEventListener("click", () => say(t("orders.cancelSaid")));
  $("orders-usual").append(
    ...USUAL.map((name) => {
      const button = document.createElement("button");
      button.type = "button";
      button.dataset.i18n = `orders.usual.${name}`;
      button.textContent = t(`orders.usual.${name}`);
      button.addEventListener("click", () => say(button.textContent));
      return button;
    }),
  );

  /** The head over the numbers, once for each column of rows */
  function head() {
    const el = document.createElement("div");
    el.className = "orders-head";
    return el;
  }
  $("orders-rows").append(
    ...ROWS.flatMap(({ row }, i) => {
      const label = document.createElement("label");
      label.className = "orders-row";
      label.dataset.row = row;
      const name = document.createElement("span");
      name.className = "orders-label";
      name.dataset.i18n = `orders.row.${row}`;
      name.textContent = t(`orders.row.${row}`);
      const slider = document.createElement("input");
      // From a quarter to four times, by halves of a doubling
      Object.assign(slider, {
        type: "range",
        min: "-2",
        max: "2",
        step: "0.5",
        value: "0",
      });
      const times = document.createElement("b");
      times.className = "orders-times";
      const worth = document.createElement("span");
      worth.className = "orders-worth";
      const factor = () => Number((2 ** Number(slider.value)).toFixed(2));
      slider.addEventListener("input", () => {
        dragging = true;
        drawRow(row, factor());
      });
      slider.addEventListener("change", () => {
        dragging = false;
        turn(row, factor());
      });
      label.append(name, slider, times, worth);
      return i % ROWS_A_COLUMN ? [label] : [head(), label];
    }),
  );
  $("orders-for").append(
    ...LASTS.map((s) => {
      const button = document.createElement("button");
      button.type = "button";
      button.className = "mode-toggle";
      button.dataset.s = String(s);
      button.dataset.i18n = s === null ? "orders.for.ever" : `orders.for.${s}`;
      button.textContent = t(button.dataset.i18n);
      button.addEventListener("click", () => {
        lasts = s;
        // The table there is, from now on for this long
        if (Object.keys(table()).length && !order.steps) turn();
        else render();
      });
      return button;
    }),
  );
  $("orders-reset").addEventListener("click", () =>
    sendOrder({ table: {}, seconds: null }),
  );
  const fold = $("orders-table");
  try {
    fold.open = localStorage.getItem("procon-orders-table") !== "false";
  } catch {
    // Storage may be unavailable; it stays open
  }
  fold.addEventListener("toggle", () => {
    try {
      localStorage.setItem("procon-orders-table", String(fold.open));
    } catch {
      // Keep the choice for this page only
    }
  });

  window.addEventListener("orders", ({ detail }) => {
    if (configured !== detail) {
      configured = detail;
      render();
    }
    wake();
  });
  window.addEventListener("app-route", wake);
  document.addEventListener("visibilitychange", wake);
  window.addEventListener("lang-change", render);
})();
