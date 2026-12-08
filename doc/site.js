// Grizzco Lab's pages: the theme picker, the language switch (the story's
// key, so a reader's language follows them from page to page) and the
// charts' hover layer. The page's <head> sets the theme and language before
// the first paint; this runs after the page is read.
(() => {
  const root = document.documentElement;
  const THEME_KEY = "grizzco-docs-theme";
  const LANG_KEY = "procon-story-lang";
  const store = {
    get(key) {
      try {
        return localStorage.getItem(key);
      } catch {
        return null;
      }
    },
    set(key, value) {
      try {
        localStorage.setItem(key, value);
      } catch {}
    },
  };

  // ------------------------------------------------------------ theme
  const dark = matchMedia("(prefers-color-scheme: dark)");
  const button = document.querySelector(".theme-button");
  const menu = document.querySelector(".theme-menu");
  function showTheme(theme) {
    root.dataset.theme = theme;
    for (const item of document.querySelectorAll("[data-pick-theme]"))
      item.setAttribute(
        "aria-checked",
        String(item.dataset.pickTheme === theme),
      );
  }
  showTheme(root.dataset.theme || (dark.matches ? "night" : "paper"));
  dark.addEventListener("change", () => {
    if (!store.get(THEME_KEY)) showTheme(dark.matches ? "night" : "paper");
  });
  function closeMenu() {
    if (!menu || menu.hidden) return;
    menu.hidden = true;
    button.setAttribute("aria-expanded", "false");
  }
  button?.addEventListener("click", (event) => {
    event.stopPropagation();
    menu.hidden = !menu.hidden;
    button.setAttribute("aria-expanded", String(!menu.hidden));
    if (!menu.hidden) menu.querySelector('[aria-checked="true"]')?.focus();
  });
  for (const item of document.querySelectorAll("[data-pick-theme]"))
    item.addEventListener("click", () => {
      showTheme(item.dataset.pickTheme);
      store.set(THEME_KEY, item.dataset.pickTheme);
      closeMenu();
      button.focus();
    });
  document.addEventListener("click", (event) => {
    if (menu && !menu.contains(event.target)) closeMenu();
  });
  document.addEventListener("keydown", (event) => {
    if (event.key === "Escape") closeMenu();
  });

  // --------------------------------------------------------- language
  function showLang(lang) {
    if (lang === "zh") root.dataset.show = "zh";
    else delete root.dataset.show;
    root.lang = lang === "zh" ? "zh-Hans" : "en";
    for (const b of document.querySelectorAll("[data-pick-lang]"))
      b.setAttribute("aria-pressed", String(b.dataset.pickLang === lang));
  }
  if (document.querySelector("[data-pick-lang]")) {
    showLang(store.get(LANG_KEY) === "zh" ? "zh" : "en");
    for (const b of document.querySelectorAll("[data-pick-lang]"))
      b.addEventListener("click", () => {
        showLang(b.dataset.pickLang);
        store.set(LANG_KEY, b.dataset.pickLang);
      });
  }
  const lang = () => (root.dataset.show === "zh" ? "zh" : "en");

  // ----------------------------------------------------- wide figures
  // A chart or drawing wider than its box (on a phone) scrolls sideways:
  // it gets is-wide, and at-start or at-end, for its edge fades, and a line
  // under it says it scrolls. One that fits is left as it is. The story's
  // diagrams and ledger tables are such boxes too.
  const wideBoxes = [
    ...document.querySelectorAll(
      ".chart-scroll, .hardware .scroll, .diagram > .scroll",
    ),
    ...[...document.querySelectorAll(".table-wrap")].filter((wrap) =>
      wrap.querySelector(":scope > table.ledger"),
    ),
  ];
  for (const box of wideBoxes) {
    const hint = document.createElement("p");
    hint.className = "scroll-hint";
    hint.setAttribute("aria-hidden", "true");
    hint.innerHTML =
      '<span data-lang="en">Scroll sideways to see all of it</span>' +
      '<span data-lang="zh" lang="zh-Hans">左右滑动，看完整张图</span>';
    box.after(hint);
    const mark = () => {
      const wide = box.scrollWidth > box.clientWidth + 1;
      box.classList.toggle("is-wide", wide);
      box.classList.toggle("at-start", box.scrollLeft <= 1);
      box.classList.toggle(
        "at-end",
        box.scrollLeft + box.clientWidth >= box.scrollWidth - 1,
      );
    };
    box.addEventListener("scroll", mark, { passive: true });
    new ResizeObserver(mark).observe(box);
    mark();
  }

  // ----------------------------------------------------------- charts
  // A mark with data-tip shows it on hover and focus: "en text|zh text",
  // the first line of either in bold. A line chart carries its series in
  // data-series and gets a crosshair that snaps to the nearest x.
  const tip = document.createElement("div");
  tip.className = "tip";
  tip.hidden = true;
  tip.setAttribute("role", "status");
  document.body.append(tip);
  function place(x, y) {
    const pad = 14;
    const w = tip.offsetWidth;
    const h = tip.offsetHeight;
    let left = x + pad;
    if (left + w > innerWidth - 8) left = x - pad - w;
    let top = y + pad;
    if (top + h > innerHeight - 8) top = y - pad - h;
    tip.style.left = `${Math.max(8, left)}px`;
    tip.style.top = `${Math.max(8, top)}px`;
  }
  function textTip(text) {
    const parts = text.split("|");
    const lines = (lang() === "zh" && parts[1] ? parts[1] : parts[0]).split(
      "\n",
    );
    tip.replaceChildren();
    lines.forEach((line, i) => {
      const el = document.createElement(i === 0 ? "strong" : "div");
      el.textContent = line;
      tip.append(el);
    });
    tip.hidden = false;
  }
  for (const mark of document.querySelectorAll("[data-tip]")) {
    // A chart its page draws itself (the story's) keeps its own tooltip
    if (mark.closest("[data-chart]")) continue;
    mark.setAttribute("tabindex", "0");
    mark.addEventListener("pointermove", (e) => {
      textTip(mark.dataset.tip);
      place(e.clientX, e.clientY);
    });
    mark.addEventListener("pointerleave", () => (tip.hidden = true));
    mark.addEventListener("focus", () => {
      textTip(mark.dataset.tip);
      const r = mark.getBoundingClientRect();
      place(r.right, r.top);
    });
    mark.addEventListener("blur", () => (tip.hidden = true));
  }
  for (const svg of document.querySelectorAll("svg[data-series]")) {
    const data = JSON.parse(svg.dataset.series);
    const hair = svg.querySelector(".hair");
    const area = svg.querySelector(".hit");
    if (!hair || !area) continue;
    const show = (clientX, clientY) => {
      const box = svg.getBoundingClientRect();
      const scale = svg.viewBox.baseVal.width / box.width;
      const x = (clientX - box.left) * scale;
      let best = 0;
      data.xs.forEach((px, i) => {
        if (Math.abs(px - x) < Math.abs(data.xs[best] - x)) best = i;
      });
      hair.setAttribute("x1", data.xs[best]);
      hair.setAttribute("x2", data.xs[best]);
      hair.style.visibility = "visible";
      tip.replaceChildren();
      const head = document.createElement("strong");
      head.textContent = data.label[lang()][best];
      tip.append(head);
      for (const s of data.series) {
        const v = s.values[best];
        if (v === null || v === undefined) continue;
        const row = document.createElement("div");
        row.className = "row";
        const key = document.createElement("i");
        key.style.background = `var(--${s.color})`;
        const text = document.createElement("span");
        text.textContent = `${s.fmt.replace("{v}", v)} · ${s.name[lang()]}`;
        row.append(key, text);
        tip.append(row);
      }
      tip.hidden = false;
      place(clientX, clientY);
    };
    area.addEventListener("pointermove", (e) => show(e.clientX, e.clientY));
    area.addEventListener("pointerleave", () => {
      tip.hidden = true;
      hair.style.visibility = "hidden";
    });
  }
})();
