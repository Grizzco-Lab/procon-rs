// The Inkspector's Reward panel: what a recorded session earned by the RL loop's
// table (AgentZero's agentzero-session-reward, its reward.json in the session's
// folder): the total, each wave's running total against time in the wave (a chart
// per wave on one scale, events marked, the playhead on it, a click seeks), by wave
// and by event; the events as marks on the player's scrubber and the running total
// at the current frame. Compute runs on the lab's thread and is asked after while
// the app shows; asks only for a session with a state.bin.

(() => {
  const panel = $("p-reward");
  const note = $("i-reward-note");
  const run = $("i-reward-run");
  const waves = $("i-reward-waves");
  const tiles = $("i-reward-tiles");
  const tables = $("i-reward-tables");
  const tip = $("i-reward-tip");
  /** How often a run under way is asked after, ms */
  const ASK_EVERY_MS = 1000;
  /** Height of a wave's chart, CSS px */
  const CHART_HEIGHT = 92;
  /** A chart's plot within its canvas: left for the scale's labels, bottom for the time's */
  const PLOT = { left: 40, right: 8, top: 8, bottom: 16 };
  /** How far apart two labels of the scale must be to both show, px */
  const LABEL_CLEARS = 12;
  /** Half a mark's width, px */
  const MARK = 4;

  let session = null;
  /** The answer of `GET reward` for that session */
  let answer = null;
  let nextAsk = null;
  /** Each wave as drawn: the data and its scale, see draw */
  let drawn = [];

  const reward = () => answer?.reward ?? null;
  const signed = (value) =>
    `${value > 0 ? "+" : value < 0 ? "−" : ""}${Math.abs(value).toFixed(2)}`;
  const eventName = (name) => t(`rw.event.${name}`) || name;
  const color = (name) =>
    getComputedStyle(document.documentElement).getPropertyValue(name).trim();

  /** The marks of a video file on the player's scrubber */
  window.rewardTicks = (segment) =>
    (reward()?.marks ?? [])
      .filter((mark) => mark.segment === segment && mark.frame != null)
      .map((mark) => ({
        n: mark.frame,
        kind: mark.value >= 0 ? "reward-gain" : "reward-cost",
        short: Math.abs(mark.value) < 1,
        title: `${eventName(mark.event)} ${signed(mark.value)}`,
      }));

  /** The running total at frame n of the open video file */
  function totalAt(n) {
    const data = reward();
    if (!data || !inspector.info) return null;
    const segment = inspector.info.segment;
    const points = data.curve?.[segment];
    if (!points?.length) return null;
    let low = 0;
    let high = points.length - 1;
    if (n < points[0][0]) {
      // The total the files before this one came to
      const before = (data.segments ?? []).slice(
        0,
        data.segments.indexOf(segment),
      );
      const last = before.length
        ? data.curve[before[before.length - 1]]?.at(-1)
        : null;
      return last ? last[1] : 0;
    }
    while (low < high) {
      const middle = Math.ceil((low + high) / 2);
      if (points[middle][0] <= n) low = middle;
      else high = middle - 1;
    }
    return points[low][1];
  }

  /** Where frame n of the open file falls on a wave, `{wave, seconds, total}` or null */
  function placeOf(n) {
    const data = reward();
    if (!data || !inspector.info) return null;
    const segment = (data.segments ?? []).indexOf(inspector.info.segment);
    for (const entry of drawn) {
      const points = entry.points.filter(
        (point) => point[2] === segment && point[3] != null,
      );
      if (!points.length || n < points[0][3] || n > points.at(-1)[3]) continue;
      let at = points[0];
      for (const point of points) {
        if (point[3] > n) break;
        at = point;
      }
      return {
        entry,
        seconds: (at[0] - entry.first_f) / 60,
        total: at[1],
      };
    }
    return null;
  }

  /** The running total's tile and the playhead, as the frame changes */
  function follow() {
    if (panel.hidden || !reward()) return;
    const n = inspector.frame;
    const total = totalAt(n);
    const value = $("i-reward-now");
    if (value) value.textContent = total == null ? "–" : signed(total);
    const place = placeOf(n);
    for (const entry of drawn) {
      const head = entry.head;
      if (place?.entry === entry) {
        head.hidden = false;
        head.style.left = `${entry.x(place.seconds)}px`;
      } else {
        head.hidden = true;
      }
    }
    const where = $("i-reward-where");
    if (where) {
      where.textContent = place
        ? t("rw.where", {
            job: place.entry.job,
            wave: place.entry.wave,
            total: signed(place.total),
          })
        : t("rw.outside");
    }
  }

  /** One wave's chart: its curve, zero, the time, the events by their sign */
  function drawWave(entry, scale) {
    const canvas = entry.canvas;
    const dpr = window.devicePixelRatio || 1;
    const width = canvas.parentElement.clientWidth;
    if (!width) return;
    canvas.width = Math.round(width * dpr);
    canvas.height = Math.round(CHART_HEIGHT * dpr);
    canvas.style.height = `${CHART_HEIGHT}px`;
    const g = canvas.getContext("2d");
    g.scale(dpr, dpr);
    const plotWidth = width - PLOT.left - PLOT.right;
    const plotHeight = CHART_HEIGHT - PLOT.top - PLOT.bottom;
    entry.x = (seconds) => PLOT.left + (seconds / scale.seconds) * plotWidth;
    const y = (value) =>
      PLOT.top +
      ((scale.top - value) / (scale.top - scale.bottom)) * plotHeight;
    g.font = `10px ${color("--font-num") || "monospace"}`;
    g.textBaseline = "middle";
    // The grid, recessive, and the scale's labels
    g.lineWidth = 1;
    for (const value of [scale.top, 0, scale.bottom]) {
      g.strokeStyle = value === 0 ? color("--axis") : color("--grid");
      g.beginPath();
      g.moveTo(PLOT.left, y(value));
      g.lineTo(width - PLOT.right, y(value));
      g.stroke();
      // A limit's label only where it clears zero's
      if (value !== 0 && Math.abs(y(value) - y(0)) < LABEL_CLEARS) continue;
      g.fillStyle = color("--text-3");
      g.textAlign = "right";
      g.fillText(value === 0 ? "0" : signed(value), PLOT.left - 4, y(value));
    }
    g.textAlign = "center";
    g.textBaseline = "alphabetic";
    for (let at = 0; at <= scale.seconds; at += 20) {
      g.strokeStyle = color("--grid");
      g.beginPath();
      g.moveTo(entry.x(at), PLOT.top);
      g.lineTo(entry.x(at), PLOT.top + plotHeight);
      g.stroke();
      g.fillStyle = color("--text-3");
      g.fillText(`${at}s`, entry.x(at), CHART_HEIGHT - 3);
    }
    // The curve
    g.strokeStyle = color("--s1");
    g.lineWidth = 2;
    g.lineJoin = "round";
    g.beginPath();
    entry.points.forEach((point, i) => {
      const x = entry.x((point[0] - entry.first_f) / 60);
      if (i) g.lineTo(x, y(point[1]));
      else g.moveTo(x, y(point[1]));
    });
    g.stroke();
    // The events: a gain's triangle up, a cost's down, each with a ring of the surface
    for (const mark of entry.marks) {
      const x = entry.x((mark.f - entry.first_f) / 60);
      const at = y(mark.total);
      const up = mark.value >= 0;
      g.beginPath();
      g.moveTo(x, at + (up ? -MARK - 1 : MARK + 1));
      g.lineTo(x - MARK - 1, at + (up ? MARK : -MARK));
      g.lineTo(x + MARK + 1, at + (up ? MARK : -MARK));
      g.closePath();
      g.fillStyle = color(up ? "--good" : "--critical");
      g.strokeStyle = color("--panel");
      g.lineWidth = 2;
      g.stroke();
      g.fill();
    }
  }

  /** The nearest thing under the pointer in a chart: its point, and an event if one is close */
  function under(entry, event) {
    const box = entry.canvas.getBoundingClientRect();
    const px = event.clientX - box.left;
    let point = entry.points[0];
    for (const candidate of entry.points) {
      if (entry.x((candidate[0] - entry.first_f) / 60) > px) break;
      point = candidate;
    }
    const mark = entry.marks.find(
      (one) =>
        Math.abs(entry.x((one.f - entry.first_f) / 60) - px) <= MARK + 3,
    );
    return { point, mark, px };
  }

  /** Go to a place in the session, whichever of its video files shows it */
  function seek(segmentIndex, frame) {
    const segment = reward()?.segments?.[segmentIndex];
    if (segment == null || frame == null) return;
    if (segment === inspector.info.segment) go(frame);
    else navigate(viewUrl(inspector.info.session, segment, { n: frame }));
  }

  function chart(entry) {
    const box = document.createElement("div");
    box.className = "i-reward-wave";
    const label = document.createElement("div");
    label.className = "i-reward-wave-label";
    label.innerHTML = `<span>${escapeHtml(t("rw.waveOf", { job: entry.job, wave: entry.wave }))}</span><span class="num">${signed(entry.total)}</span>`;
    const plot = document.createElement("div");
    plot.className = "i-reward-plot";
    entry.canvas = document.createElement("canvas");
    entry.head = document.createElement("div");
    entry.head.className = "i-reward-head";
    entry.head.hidden = true;
    plot.append(entry.canvas, entry.head);
    box.append(label, plot);
    plot.addEventListener("pointermove", (event) => {
      const { point, mark } = under(entry, event);
      tip.hidden = false;
      tip.style.left = `${event.clientX + 12}px`;
      tip.style.top = `${event.clientY + 12}px`;
      const seconds = (point[0] - entry.first_f) / 60;
      tip.textContent = mark
        ? `${eventName(mark.event)} ${signed(mark.value)} · ${((mark.f - entry.first_f) / 60).toFixed(1)} s`
        : `${seconds.toFixed(1)} s · ${signed(point[1])}`;
    });
    plot.addEventListener("pointerleave", () => {
      tip.hidden = true;
    });
    plot.addEventListener("click", (event) => {
      const { point, mark } = under(entry, event);
      if (mark?.frame != null) {
        const index = reward().segments.indexOf(mark.segment);
        seek(index, mark.frame);
      } else {
        seek(point[2], point[3]);
      }
    });
    return box;
  }

  /** The value of a wave's curve at f, for an event's place on it */
  function valueAt(points, f) {
    let value = 0;
    for (const point of points) {
      if (point[0] > f) break;
      value = point[1];
    }
    return value;
  }

  /** Every chart again: a change of the data, the window's width, the theme */
  function drawCharts() {
    const data = reward();
    if (!data) return;
    const totals = drawn.flatMap((entry) => entry.points.map((p) => p[1]));
    const low = Math.min(0, ...totals);
    const high = Math.max(0, ...totals);
    const span = Math.max(high - low, 1);
    const scale = {
      top: high + span * 0.08,
      bottom: low - span * 0.08,
      seconds: Math.max(
        20,
        ...drawn.map((entry) => (entry.last_f - entry.first_f) / 60),
      ),
    };
    for (const entry of drawn) drawWave(entry, scale);
    follow();
  }

  function drawData() {
    const data = reward();
    const running = answer?.running;
    run.hidden = !answer?.state;
    run.disabled = Boolean(running);
    run.textContent = t(running ? "rw.running" : data ? "rw.again" : "rw.run");
    note.textContent = answer?.error
      ? t("rw.failed", { why: answer.error })
      : running
        ? t("rw.runningNote")
        : data
          ? t("rw.note", {
              table: data.table,
              input: data.input,
              jobs: data.jobs.length,
            })
          : answer?.state
            ? t("rw.notYet")
            : "";
    note.classList.toggle("is-error", Boolean(answer?.error));
    if (!data) {
      tiles.innerHTML = "";
      waves.innerHTML = "";
      tables.innerHTML = "";
      drawn = [];
      window.dispatchEvent(new CustomEvent("reward-marks"));
      return;
    }
    const tile = (label, value, tileNote, id = "") =>
      `<div class="tile"><span class="tile-label">${escapeHtml(label)}</span><span class="tile-value num"${id ? ` id="${id}"` : ""}>${escapeHtml(value)}</span><span class="tile-note"${id ? ` id="${id}-note"` : ""}>${escapeHtml(tileNote)}</span></div>`;
    const seconds = data.jobs.reduce((sum, job) => sum + job.seconds, 0);
    tiles.innerHTML = [
      tile(
        t("rw.total"),
        signed(data.total),
        t("rw.totalNote", { minutes: (seconds / 60).toFixed(1) }),
      ),
      tile(t("rw.now"), "–", "", "i-reward-now"),
      tile(
        t("rw.jobs"),
        String(data.jobs.length),
        t("rw.jobsNote", { waves: (data.waves ?? []).length }),
      ),
    ].join("");
    $("i-reward-now-note").id = "i-reward-where";

    drawn = (data.waves ?? []).map((wave) => {
      const entry = {
        ...wave,
        marks: (data.marks ?? [])
          .filter((mark) => mark.job === wave.job && mark.wave === wave.wave)
          .map((mark) => ({ ...mark, total: valueAt(wave.points, mark.f) })),
      };
      return entry;
    });
    waves.replaceChildren(...drawn.map(chart));
    drawCharts();

    const rows = (cells) =>
      cells
        .map(
          (row) =>
            `<tr>${row.map((cell, i) => `<td${i ? ' class="num"' : ""}>${escapeHtml(cell)}</td>`).join("")}</tr>`,
        )
        .join("");
    tables.innerHTML = `
      <table class="data-table">
        <thead><tr><th>${escapeHtml(t("rw.wave"))}</th><th>${escapeHtml(t("rw.sum"))}</th></tr></thead>
        <tbody>${rows(data.by_wave.map((wave) => [t("rw.waveOf", { job: wave.job, wave: wave.wave }), signed(wave.total)]))}</tbody>
      </table>
      <table class="data-table">
        <thead><tr><th>${escapeHtml(t("rw.event"))}</th><th>${escapeHtml(t("rw.count"))}</th><th>${escapeHtml(t("rw.sum"))}</th></tr></thead>
        <tbody>${rows(
          Object.entries(data.by_event)
            .sort(([, a], [, b]) => Math.abs(b.sum) - Math.abs(a.sum))
            .map(([name, event]) => [eventName(name), String(event.count), signed(event.sum)]),
        )}</tbody>
      </table>`;
    window.dispatchEvent(new CustomEvent("reward-marks"));
  }

  /** Ask for the session's answer, again while a run goes, as long as the app shows */
  async function ask() {
    clearTimeout(nextAsk);
    const asked = session;
    if (!asked) return;
    let data;
    try {
      const response = await fetch(
        `/api/inspect/reward?${new URLSearchParams({ s: asked })}`,
      );
      data = await response.json();
      if (!response.ok) throw new Error(data.error ?? response.statusText);
    } catch (error) {
      if (!isAbort(error) && asked === session) {
        note.textContent = error.message;
      }
      return;
    }
    if (asked !== session) return;
    const changed =
      JSON.stringify(data.reward?.computed_ms) !==
        JSON.stringify(answer?.reward?.computed_ms) ||
      data.running !== answer?.running ||
      data.state !== answer?.state ||
      data.error !== answer?.error;
    answer = data;
    panel.hidden = !answer.state && !answer.reward;
    if (changed) drawData();
    if (answer.running || answer.refreshing) {
      nextAsk = setTimeout(() => {
        if (inspector.shown && !document.hidden) ask();
      }, ASK_EVERY_MS);
    }
  }

  run.addEventListener("click", async () => {
    const response = await fetch("/api/inspect/reward", {
      method: "POST",
      headers: { "content-type": "application/json" },
      body: JSON.stringify({ s: session }),
    });
    if (!response.ok) {
      const data = await response.json();
      note.textContent = data.error;
      note.classList.add("is-error");
      return;
    }
    answer = { ...answer, running: true, error: null };
    drawData();
    ask();
  });

  window.addEventListener("inspect-open", () => {
    const name = inspector.info?.session ?? null;
    if (name !== session) {
      session = name;
      answer = null;
      panel.hidden = true;
      drawn = [];
      waves.innerHTML = "";
    }
    drawData();
    ask();
  });
  window.addEventListener("inspect-frame", follow);
  window.addEventListener("lang-change", () => {
    if (answer) drawData();
  });
  new ResizeObserver(() => {
    if (reward() && !panel.hidden) drawCharts();
  }).observe(waves);
})();
