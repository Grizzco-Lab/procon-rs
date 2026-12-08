// The next job's setup, beside the Studio's New job: stage, weapon, seed, each
// wave's tide and the hazard, which the lab keeps in its state file and hands to
// `tools/emulator/new_job.py` (`src/studio/job_setup.rs`). The page's own lists, never
// a native select. Each row says how far the choice is checked; the last line of New
// job says what the job really got.

(() => {
  /**
   * Flexlion's stages by the game's scene names, as the lab takes them, apart by
   * `IsBigRun` in Lean's `CoopSceneInfo` and in its `Id` order
   */
  const STAGE_GROUPS = [
    {
      label: "job.stage.regular",
      scenes: [
        "Cop_Shakeup",
        "Cop_Shakespiral",
        "Cop_Shakelift",
        "Cop_Shakeship",
        "Cop_Shakedent",
        "Cop_Shakehighway",
        "Cop_Shakerail",
      ],
    },
    {
      label: "job.stage.bigRun",
      scenes: [
        "Cop_Carousel",
        "Cop_Upland",
        "Cop_Temple",
        "Cop_Factory",
        "Cop_Section",
        "Cop_District00",
        "Cop_Manbou00",
      ],
    },
  ];
  /** The waves a tide is chosen for here; 4 and 5 are Eggstra Work's */
  const TIDE_WAVES = 3;
  /** What a job takes when pinned: the job's pool as read live and the rare list */
  const WEAPONS = [
    20000, 20010, 20020, 20030, 20040, 20050, 20060, 20070, 20080, 20090, 20200,
    20210, 20220, 20230, 20240, 20250, 20300, 20310, 20400, 21000, 21010, 21020,
    21030, 21100, 21110, 22000, 22010, 22030, 22050, 22060, 23000, 23010, 23020,
    23030, 23040, 24000, 24010, 24020, 24030, 24040, 25000, 25010, 25020, 25030,
    25040, 26000, 26010, 26020, 26030, 27000, 27010, 27020, 20900, 22900, 23900,
    26900, 27900,
  ];
  const DEFAULT_WEAPON = 20040;
  const DEFAULTS = {
    stage: "Cop_Shakeup",
    seed: null,
    weapon: DEFAULT_WEAPON,
    tides: ["any", "any", "any", "any", "any"],
    hazard: 0,
  };
  /** The hazards offered, in percent; the game's own range is 0 to 333 */
  const HAZARDS = [0, 20, 50, 100, 150, 200, 250, 300, 333];
  const TIDES = ["any", "low", "normal", "high"];

  const panel = $("job-setup");
  const error = $("job-error");
  const stageButton = $("job-stage-button");
  const stageList = $("job-stage-list");
  /** What the lab holds, as the last status said it */
  let setup = null;
  let last = "";
  /** The names by key, once read: stages by `Shakeup`, weapons by id */
  let stageNames = null;
  let weapons = null;
  /** Another weapon's list is open though the setup holds the default */
  let picking = false;
  /** The typed seed's input was asked for while the setup has none yet */
  let typing = false;

  const name = (names, fallback) =>
    names?.[i18nLang()] ?? names?.en ?? fallback;
  /** Lean's key of a scene: his names have `Manbou` for `Cop_Manbou00` */
  const stageKey = (scene) => scene.replace(/^Cop_/, "").replace(/00$/, "");
  /**
   * The store's glossary lacks these two, whose scene names are not Lean's keys:
   * their names are in the i18n tables, copied from his `CoopStageName`
   */
  const NAMED_HERE = ["District", "Manbou"];
  function stageLabel(scene) {
    const key = stageKey(scene);
    if (NAMED_HERE.includes(key)) return t(`job.stage.${key}`);
    return name(stageNames?.get(key), key);
  }
  const hazardLabel = (hazard) =>
    hazard ? `${hazard} %` : t("job.hazard.lowest");
  const weaponLabel = (id) => name(weapons?.get(id)?.names, String(id));

  /** The names, when the panel opens; a job setup works without them */
  function loadNames() {
    if (!stageNames) {
      stageNames = new Map();
      fetch("/api/cuttlefish/scene/stages")
        .then((r) =>
          r.ok ? r.json() : Promise.reject(new Error(r.statusText)),
        )
        .then((data) => {
          for (const s of data.stages ?? []) stageNames.set(s.key, s.names);
          render();
        })
        .catch(() => {
          stageNames = null;
        });
    }
    if (!weapons) {
      weapons = new Map();
      fetch("/api/cuttlefish/game-items")
        .then((r) =>
          r.ok ? r.json() : Promise.reject(new Error(r.statusText)),
        )
        .then((data) => {
          for (const item of data.items ?? []) {
            if (item.kind === "weapon") weapons.set(item.id, item);
          }
          render();
        })
        .catch(() => {
          weapons = null;
        });
    }
  }

  async function send(changed) {
    const next = { ...setup, ...changed };
    try {
      const response = await fetch("/api/command", {
        method: "POST",
        headers: { "Content-Type": "application/json" },
        body: JSON.stringify({ action: "job_setup", setup: next }),
      });
      const reply = await response.json();
      error.hidden = response.ok;
      error.textContent = response.ok ? "" : reply.error;
      if (response.ok) {
        setup = next;
        render();
      }
    } catch (failure) {
      if (!isAbort(failure)) console.warn(failure);
    }
  }

  function pressed(group, on) {
    for (const button of group.querySelectorAll("button")) {
      button.setAttribute("aria-pressed", String(on(button)));
    }
  }

  /** A button of the page's own list */
  function choice(label, active, onClick, className = "mode-toggle") {
    const button = document.createElement("button");
    button.type = "button";
    button.className = className;
    button.textContent = label;
    button.setAttribute("aria-pressed", String(active));
    button.addEventListener("click", onClick);
    return button;
  }

  function stageOption(scene) {
    const option = document.createElement("button");
    option.type = "button";
    option.className = "job-stage-option";
    option.setAttribute("role", "option");
    option.setAttribute("aria-selected", String(scene === setup.stage));
    option.textContent = stageLabel(scene);
    option.addEventListener("click", () => {
      showStages(false);
      stageButton.focus();
      send({ stage: scene });
    });
    return option;
  }

  function renderStages() {
    stageButton.textContent = stageLabel(setup.stage);
    stageList.replaceChildren(
      ...STAGE_GROUPS.map(({ label, scenes }) => {
        const group = document.createElement("div");
        group.setAttribute("role", "group");
        group.setAttribute("aria-label", t(label));
        const head = document.createElement("div");
        head.className = "job-stage-group";
        head.textContent = t(label);
        group.append(head, ...scenes.map(stageOption));
        return group;
      }),
    );
  }

  /** Opens or closes the stage list, the page's own: never a native select */
  function showStages(open) {
    stageList.hidden = !open;
    stageButton.setAttribute("aria-expanded", String(open));
    if (open) stageList.querySelector("[aria-selected=true]")?.focus();
  }

  function renderWeapons() {
    const mode =
      setup.weapon === null
        ? "game"
        : setup.weapon === DEFAULT_WEAPON && !picking
          ? "default"
          : "pick";
    pressed($("job-weapon-mode"), (b) => b.dataset.mode === mode);
    const list = $("job-weapons");
    list.hidden = mode !== "pick";
    if (list.hidden) return;
    list.replaceChildren(
      ...WEAPONS.map((id) => {
        const item = weapons?.get(id);
        const button = choice(
          item?.icon ? "" : String(id),
          id === setup.weapon,
          () => send({ weapon: id }),
          "job-weapon",
        );
        button.title = weaponLabel(id);
        if (item?.icon) {
          const image = document.createElement("img");
          image.alt = weaponLabel(id);
          image.loading = "lazy";
          image.src = `/api/cuttlefish/game-icon?path=${encodeURIComponent(item.icon)}`;
          button.append(image);
        }
        return button;
      }),
    );
  }

  function renderSeed() {
    const typed = setup.seed !== null || typing;
    pressed(
      $("job-seed-mode"),
      (b) => b.dataset.mode === (typed ? "typed" : "random"),
    );
    const input = $("job-seed");
    input.hidden = !typed;
    if (document.activeElement !== input) input.value = setup.seed ?? "";
  }

  function renderHazard() {
    $("job-hazards").replaceChildren(
      ...HAZARDS.map((hazard) =>
        choice(hazardLabel(hazard), hazard === setup.hazard, () =>
          // Tides go with the lowest hazard only
          send(hazard ? { hazard, tides: DEFAULTS.tides } : { hazard }),
        ),
      ),
    );
    $("job-event").textContent = t(
      setup.hazard ? "job.event.seed" : "job.event.day",
    );
    $("job-event-how").textContent = t(
      setup.hazard ? "job.event.drawn" : "job.event.how",
    );
  }

  function renderTides() {
    const typed = setup.seed !== null || typing;
    const locked = typed || setup.hazard > 0;
    $("job-tide-how").textContent = t(
      setup.hazard
        ? "job.tide.hazard"
        : typed
          ? "job.tide.typed"
          : "job.tide.how",
    );
    const rows = setup.tides.slice(0, TIDE_WAVES).map((tide, wave) => {
      const row = document.createElement("div");
      row.className = "job-tide";
      const label = document.createElement("span");
      label.textContent = t("job.tide.wave", { wave: wave + 1 });
      const group = document.createElement("div");
      group.className = "seg-switch";
      group.setAttribute("role", "group");
      group.append(
        ...TIDES.map((word) => {
          const button = choice(t(`job.tide.${word}`), word === tide, () => {
            const tides = [...setup.tides];
            tides.fill("any", TIDE_WAVES);
            tides[wave] = word;
            send({ tides });
          });
          button.disabled = locked;
          return button;
        }),
      );
      row.append(label, group);
      return row;
    });
    $("job-tides").replaceChildren(...rows);
  }

  function summary() {
    const asked = setup.tides.some((tide) => tide !== "any");
    return [
      stageLabel(setup.stage),
      setup.weapon === null ? t("job.game") : weaponLabel(setup.weapon),
      setup.seed ? t("job.typed", { seed: setup.seed }) : t("job.random"),
      ...(asked
        ? [
            t("job.tides", {
              tides: setup.tides
                .slice(0, TIDE_WAVES)
                .map((tide) => t(`job.tide.${tide}`))
                .join(", "),
            }),
          ]
        : []),
      ...(setup.hazard ? [t("job.hazard.at", { hazard: setup.hazard })] : []),
    ].join(" · ");
  }

  function render() {
    if (!setup) return;
    $("job-summary").textContent = summary();
    if (panel.open) {
      renderStages();
      renderWeapons();
      renderSeed();
      renderTides();
      renderHazard();
    }
    $("job-last").textContent = last || t("job.last.none");
  }

  window.addEventListener("job-setup", ({ detail }) => {
    panel.hidden = !detail.setup || !detail.newJob;
    if (panel.hidden) return;
    const text = detail.newJob.said ?? "";
    const changed =
      JSON.stringify(detail.setup) !== JSON.stringify(setup) || text !== last;
    setup = detail.setup;
    last = text;
    if (changed) render();
  });
  panel.addEventListener("toggle", () => {
    if (panel.open) loadNames();
    else showStages(false);
    render();
  });
  stageButton.addEventListener("click", () => showStages(stageList.hidden));
  document.addEventListener("click", ({ target }) => {
    if (!stageList.hidden && !$("job-stage").contains(target)) {
      showStages(false);
    }
  });
  document.addEventListener("keydown", (event) => {
    if (stageList.hidden) return;
    if (event.key === "Escape") {
      event.stopPropagation();
      showStages(false);
      stageButton.focus();
    } else if (event.key === "ArrowDown" || event.key === "ArrowUp") {
      event.preventDefault();
      const options = [...stageList.querySelectorAll("[role=option]")];
      const at = options.indexOf(document.activeElement);
      const step = event.key === "ArrowDown" ? 1 : -1;
      options[(at + step + options.length) % options.length].focus();
    }
  });
  $("job-weapon-mode").addEventListener("click", ({ target }) => {
    const { mode } = target.dataset;
    if (!mode) return;
    picking = mode === "pick";
    if (mode === "default") send({ weapon: DEFAULT_WEAPON });
    else if (mode === "game") send({ weapon: null });
    else render();
  });
  $("job-seed-mode").addEventListener("click", ({ target }) => {
    const { mode } = target.dataset;
    if (!mode) return;
    typing = mode === "typed";
    if (mode === "random") send({ seed: null });
    else if (setup.tides.some((tide) => tide !== "any")) {
      send({ tides: DEFAULTS.tides });
    } else render();
  });
  $("job-seed").addEventListener("change", ({ target }) => {
    const seed = target.value.trim();
    if (seed) send({ seed });
  });
  $("job-defaults").addEventListener("click", () => {
    picking = false;
    typing = false;
    send(DEFAULTS);
  });
  window.addEventListener("lang-change", render);
})();
