// The Studio's map of the software console's game: the player with its facing,
// Salmonids by kind with their official names as tooltips, golden eggs, the
// basket, the wave and its timer, top down on the world's x and z. It draws what
// the recorder reads (`GET /api/studio/game-state`), kept in memory by the lab,
// and asks only while the Studio is shown, which is also what keeps the lab
// reading when no session records. Attacks too, so a person can check them against
// the picture: landing rings, bombs, missiles, shockwaves, a Steel Eel's body.
// On a regular stage the base is the stage's map at the row's tide, with the player,
// eggs and Salmonids as icons, all from the site `[video] stage_pictures` names, laid
// out as Salmon Learn NW's (credited under the map, fetched once by the lab,
// `src/studio/stage_pictures.rs`); without that site or a map, or until it has come,
// plain marks on nothing. Over the base, the ink: the game's own map
// (`GET /api/studio/ink`, about a second old, `src/studio/ink_layer.rs`), floors only,
// where the lab has the emulator's texture socket; its toggle says so.

(() => {
  /** How long after an answer it asks again, ms */
  const ASK_EVERY_MS = 100;
  /** The same for the ink: its map is read about once a second */
  const ASK_INK_EVERY_MS = 500;
  /** How much of the map the ink hides, of 255 */
  const INK_ALPHA = 195;
  /** Ours and the Salmonids' while the game holds no colours: its default green, and our orange */
  const INK_OURS = [255, 140, 30];
  const INK_ENEMY = [3, 100, 75];
  /** The smallest stretch of the world the map shows, in world units */
  const MIN_SPAN = 40;
  /** How near the pointer has to be for a tooltip, px */
  const HOVER_PX = 14;
  /** A lesser Salmonid's dot; a Boss's is bigger and in the accent colour */
  const LESSER = new Set([
    "SakelienStandard",
    "SakelienSmall",
    "SakelienLarge",
    "SakeFlyBagman",
  ]);

  /** The site's stages (the game's scene name without `Cop_`) and, by `row.tide`, tides */
  const MAP_STAGES = new Set([
    "Shakespiral",
    "Shakedent",
    "Shakeup",
    "Shakeship",
    "Shakelift",
    "Shakehighway",
    "Shakerail",
  ]);
  const MAP_TIDES = ["Low", "Mid", "High"];
  /** The world's square a map shows, centred on its origin, x right and z down: the
   * site's rule for placing the game's actors on them, checked against the walks */
  const WORLD = 240;
  /** A map's most pixels across, and at most this many per world unit */
  const MAP_PX = 1400;
  const MAP_PX_PER_UNIT = 14;
  /** The land shades and the sea behind it, so that icons and lines read on both */
  const LAND_SHADE = "rgba(58, 48, 92, 0.52)";
  const SEA = "#171d2b";
  /** The site's icon of each kind that has one; the others stay labelled marks */
  const ICON = {
    SakelienStandard: "Chum",
    SakelienLarge: "Cohock",
    SakelienSmall: "Smallfry",
    SakeFlyBagman: "Snatcher",
    SakelienBomber: "Steelhead",
    SakelienCupTwins: "Flyfish",
    SakelienShield: "Scrapper",
    SakelienSnake: "Steel_Eel",
    SakelienTower: "Stinger",
    Sakediver: "Maws",
    Sakerocket: "Drizzler",
    SakePillar: "Fish_Stick",
    SakeDolphin: "Flipper-Flopper",
    SakeArtillery: "Big_Shot",
    SakeSaucer: "Slammin'_Lid",
    SakelienGolden: "Goldie",
    Sakedozer: "Griller",
    SakeCopter: "Chinook",
    SakeBigMouth: "Mudmouth",
    SakeBigMouthGold: "Mudmouth_Golden",
    SakelienGiant: "Cohozuna",
    SakeRope: "Horrorboros",
    SakeJaw: "Megalodontia",
  };
  /** Sizes on the map, px */
  const SIZE = { player: 26, boss: 28, lesser: 17, egg: 30, largeEgg: 40 };
  /** An icon's pixels as kept, for drawing small and cheaply */
  const ICON_PX = 96;

  /** `Attack::kind`, as `gameplay_data::state` numbers them */
  const ATTACK = {
    RAIN_BOMB: 1,
    RAIN_CLOUD: 2,
    MISSILE: 3,
    MISSILE_BLAST: 4,
    BOMB: 5,
    BOMB_BLAST: 6,
    RAIN_BOMB_BLAST: 7,
    SHOT: 8,
    SHOCKWAVE: 9,
    CANNON: 10,
    EEL_POINT: 11,
    GOLDEN_SHOT: 12,
  };
  /** Sizes drawn, in world units: what was measured or the game's own tables */
  const RING = {
    /** A missile's ring, measured on one picture */
    missile: 0.9,
    /** The widest reach of a Steelhead bomb's blast */
    bomb: 10,
    /** Where a Big Shot's shot lands: only a mark */
    shot: 1.5,
    /** The drops seen farthest from the cloud's axis; the game's number was not found */
    rain: 4.3,
    /** A Maws' ring, measured on one picture */
    maws: 2.8,
  };

  const panel = $("p-game");
  const canvas = $("game-map");
  const note = $("game-note");
  const credit = $("game-credit");
  /** The status says a memory socket is named */
  const inkToggle = $("game-ink-toggle");
  let configured = false;
  /** The ink's toggle, remembered; the reading drawn; whether this lab has the ink, null until it answers */
  let inkOn = true;
  try {
    inkOn = localStorage.getItem("procon-game-ink") !== "false";
  } catch {
    // Browser storage is only a convenience
  }
  let inkShown = null;
  let inkHere = null;
  let askingInk = false;
  let nextInk = null;
  let asking = false;
  /** The next ask, so a status arriving between two does not start another chain */
  let nextAsk = null;
  /** The latest answer, and the world's stretch seen in this job */
  let view = null;
  let bounds = null;
  let inJob = false;
  /** The official names by the game's name of a kind, once read */
  let names = null;
  /** A player has no place of its own while the job's opening shows the stage: the
   * row then has the camera's flight, far over the sea */
  const placed = (player) => !player.motion?.startsWith("CoopStageView");
  /** Pictures by the site's path: `{ready, failed}`, each made once */
  const pictures = new Map();
  /** Where each thing was drawn: `{x, y, title}`, for the tooltip */
  let drawn = [];

  const shown = () =>
    configured &&
    document.documentElement.dataset.app === "studio" &&
    !document.hidden;

  /** A kind's official name in the page's language, else the game's own name */
  function kindName(kind) {
    const term = names?.get(kind);
    return term?.[i18nLang()] ?? term?.en ?? kind;
  }

  /** The names once; a failure is asked again when the Studio next shows */
  function loadNames() {
    if (names) return;
    names = new Map();
    fetch("/api/cuttlefish/scene/salmonids")
      .then((r) => (r.ok ? r.json() : Promise.reject(new Error(r.statusText))))
      .then((data) => {
        for (const s of data.salmonids ?? []) {
          for (const key of s.keys ?? []) names.set(key, s.names);
        }
      })
      .catch(() => {
        names = null;
      });
  }

  /** A picture when it is ready; until then asks the lab for it, once. `make` turns
   * the image into what is kept, off the image and its blob, which then go. */
  function picture(path, make) {
    let entry = pictures.get(path);
    if (!entry) {
      entry = {};
      pictures.set(path, entry);
      loadPicture(path, make, entry);
    }
    return entry.ready ?? null;
  }

  async function loadPicture(path, make, entry) {
    let url = null;
    try {
      url = await imageUrl(
        `/api/studio/stage-picture?path=${encodeURIComponent(path)}`,
      );
      const image = new Image();
      image.src = url;
      await image.decode();
      entry.ready = make(image);
      draw();
    } catch (error) {
      // Left for another app: asked again when drawn again
      if (isAbort(error)) pictures.delete(path);
      else entry.failed = true;
    } finally {
      if (url) URL.revokeObjectURL(url);
    }
  }

  /** A failed picture is asked for again at the next job */
  function forgetFailed() {
    for (const [path, entry] of pictures) {
      if (entry.failed) pictures.delete(path);
    }
  }

  /** The stage's land, shaded, cut to where it is, with that place in world units */
  function makeMap(image) {
    const small = document.createElement("canvas");
    small.width = small.height = WORLD * 2;
    const measure = small.getContext("2d", { willReadFrequently: true });
    measure.drawImage(image, 0, 0, small.width, small.height);
    const { data } = measure.getImageData(0, 0, small.width, small.height);
    let [minU, maxU, minV, maxV] = [small.width, -1, small.height, -1];
    for (let v = 0, at = 3; v < small.height; v++) {
      for (let u = 0; u < small.width; u++, at += 4) {
        if (data[at] > 40) {
          minU = Math.min(minU, u);
          maxU = Math.max(maxU, u);
          minV = Math.min(minV, v);
          maxV = Math.max(maxV, v);
        }
      }
    }
    if (maxU < 0) throw new Error("an empty map");
    const world = (at) => at / 2 - WORLD / 2;
    const box = {
      minX: world(minU),
      maxX: world(maxU + 1),
      minZ: world(minV),
      maxZ: world(maxV + 1),
    };
    const spanX = box.maxX - box.minX;
    const spanZ = box.maxZ - box.minZ;
    const px = Math.min(MAP_PX_PER_UNIT, MAP_PX / Math.max(spanX, spanZ));
    const land = document.createElement("canvas");
    land.width = Math.ceil(spanX * px);
    land.height = Math.ceil(spanZ * px);
    const paint = land.getContext("2d");
    paint.drawImage(
      image,
      (-WORLD / 2 - box.minX) * px,
      (-WORLD / 2 - box.minZ) * px,
      WORLD * px,
      WORLD * px,
    );
    paint.globalCompositeOperation = "source-atop";
    paint.fillStyle = LAND_SHADE;
    paint.fillRect(0, 0, land.width, land.height);
    return { ...box, land };
  }

  /** An icon kept small, so that each draw resamples little */
  function makeIcon(image) {
    const small = document.createElement("canvas");
    small.width = small.height = ICON_PX;
    const paint = small.getContext("2d");
    paint.imageSmoothingQuality = "high";
    paint.drawImage(image, 0, 0, ICON_PX, ICON_PX);
    return small;
  }

  const icon = (name) => picture(`icon/${name}.png`, makeIcon);

  /** The map of the row's stage and tide, once it has come */
  function stageMap() {
    const stage = view?.stage?.replace(/^Cop_/, "");
    const tide = MAP_TIDES[view?.tide];
    if (!view?.in_job || !MAP_STAGES.has(stage) || !tide) return null;
    return picture(`map/plain/${stage}_${tide}.svg`, makeMap);
  }

  function grow(x, z) {
    if (!Number.isFinite(x) || !Number.isFinite(z)) return;
    bounds ??= { minX: x, maxX: x, minZ: z, maxZ: z };
    bounds.minX = Math.min(bounds.minX, x);
    bounds.maxX = Math.max(bounds.maxX, x);
    bounds.minZ = Math.min(bounds.minZ, z);
    bounds.maxZ = Math.max(bounds.maxZ, z);
  }

  function draw() {
    const width = canvas.clientWidth;
    const height = canvas.clientHeight;
    if (!width || !height) return;
    const scale = window.devicePixelRatio || 1;
    if (canvas.width !== Math.round(width * scale))
      canvas.width = Math.round(width * scale);
    if (canvas.height !== Math.round(height * scale))
      canvas.height = Math.round(height * scale);
    const c = canvas.getContext("2d");
    c.setTransform(scale, 0, 0, scale, 0, 0);
    c.clearRect(0, 0, width, height);
    drawn = [];
    const base = stageMap();
    credit.hidden = !base;
    if (!view?.in_job) {
      c.fillStyle =
        getComputedStyle(canvas).getPropertyValue("--text-3") || "#888";
      c.font = "13px sans-serif";
      c.textAlign = "center";
      const words = view?.row == null ? "game.waiting" : "game.noJob";
      c.fillText(t(words), width / 2, height / 2);
      return;
    }
    const style = getComputedStyle(canvas);
    const color = (name, fallback) =>
      style.getPropertyValue(name).trim() || fallback;
    const ink = color("--text", "#eee");
    // On a map, one that reads on its land and its sea in every theme
    const muted = base ? "rgba(255, 255, 255, 0.8)" : color("--text-2", "#aaa");
    const accent = color("--accent", "#4d9bff");
    const gold = color("--warning", "#fab219");
    const danger = color("--danger", "#e5484d");
    let b = bounds ?? { minX: -20, maxX: 20, minZ: -20, maxZ: 20 };
    if (base) {
      b = {
        minX: Math.min(base.minX, bounds?.minX ?? base.minX),
        maxX: Math.max(base.maxX, bounds?.maxX ?? base.maxX),
        minZ: Math.min(base.minZ, bounds?.minZ ?? base.minZ),
        maxZ: Math.max(base.maxZ, bounds?.maxZ ?? base.maxZ),
      };
    }
    const span = Math.max(
      MIN_SPAN,
      b.maxX - b.minX,
      (b.maxZ - b.minZ) * (width / height),
    );
    const pxPerUnit = (width - 24) / span;
    const centreX = (b.minX + b.maxX) / 2;
    const centreZ = (b.minZ + b.maxZ) / 2;
    const at = (x, z) => [
      width / 2 + (x - centreX) * pxPerUnit,
      height / 2 + (z - centreZ) * pxPerUnit,
    ];
    if (base) {
      c.fillStyle = SEA;
      c.fillRect(0, 0, width, height);
      const [left, top] = at(base.minX, base.minZ);
      c.drawImage(
        base.land,
        left,
        top,
        (base.maxX - base.minX) * pxPerUnit,
        (base.maxZ - base.minZ) * pxPerUnit,
      );
    }
    if (inkOn && inkShown?.canvas) {
      const [left, top] = at(-inkShown.half, -inkShown.half);
      const size = 2 * inkShown.half * pxPerUnit;
      c.imageSmoothingEnabled = false;
      c.drawImage(inkShown.canvas, left, top, size, size);
      c.imageSmoothingEnabled = true;
    }
    /** An icon where the map has come and the icon too; false for the plain mark */
    const drawIcon = (name, px, py, size) => {
      const image = base && icon(name);
      if (!image) return false;
      c.drawImage(image, px - size / 2, py - size / 2, size, size);
      return true;
    };
    for (const [x, z] of view.baskets?.slice(0, 1) ?? []) {
      const [px, py] = at(x, z);
      c.strokeStyle = gold;
      c.lineWidth = 2;
      c.strokeRect(px - 7, py - 7, 14, 14);
      drawn.push({ x: px, y: py, title: t("game.basket") });
    }
    for (const egg of view.eggs ?? []) {
      if (egg.x == null || egg.z == null) continue;
      const [px, py] = at(egg.x, egg.z);
      const size = egg.kind === "GoldenIkuraLarge" ? SIZE.largeEgg : SIZE.egg;
      if (!drawIcon("Golden_Egg_1", px, py, size)) {
        c.fillStyle = gold;
        c.beginPath();
        c.moveTo(px, py - 4);
        c.lineTo(px + 4, py);
        c.lineTo(px, py + 4);
        c.lineTo(px - 4, py);
        c.fill();
      }
      drawn.push({ x: px, y: py, title: t("game.egg") });
    }
    const ring = (x, z, radius, stroke, width = 1.5) => {
      const [px, py] = at(x, z);
      c.strokeStyle = stroke;
      c.lineWidth = width;
      c.beginPath();
      c.arc(px, py, Math.max(radius * pxPerUnit, 2), 0, 2 * Math.PI);
      c.stroke();
    };
    const dot = (x, z, radius, fill) => {
      const [px, py] = at(x, z);
      c.fillStyle = fill;
      c.beginPath();
      c.arc(px, py, radius, 0, 2 * Math.PI);
      c.fill();
    };
    const line = (x0, z0, x1, z1, stroke) => {
      c.strokeStyle = stroke;
      c.lineWidth = 1;
      c.beginPath();
      c.moveTo(...at(x0, z0));
      c.lineTo(...at(x1, z1));
      c.stroke();
    };
    for (const salmonid of view.salmonids ?? []) {
      if (salmonid.x == null || salmonid.z == null) continue;
      const [px, py] = at(salmonid.x, salmonid.z);
      const lesser = LESSER.has(salmonid.kind);
      if (salmonid.kind === "Sakediver" && salmonid.behaviour === "PreAttack") {
        ring(salmonid.x, salmonid.z, RING.maws, danger, 2);
      }
      // Where it is going, but a Maws, whose aim is the player it follows
      if (salmonid.ax != null && salmonid.kind !== "Sakediver") {
        line(salmonid.x, salmonid.z, salmonid.ax, salmonid.az, muted);
        ring(salmonid.ax, salmonid.az, 1, muted, 1);
      }
      const name = ICON[salmonid.kind];
      const size = lesser ? SIZE.lesser : SIZE.boss;
      if (!name || !drawIcon(`Enm_${name}_icon`, px, py, size)) {
        c.fillStyle = lesser ? muted : accent;
        c.beginPath();
        c.arc(px, py, lesser ? 3.5 : 6, 0, 2 * Math.PI);
        c.fill();
        if (base && !name) {
          c.fillStyle = ink;
          c.font = "11px sans-serif";
          c.textAlign = "left";
          c.fillText(kindName(salmonid.kind), px + 8, py + 4);
        }
      }
      drawn.push({
        x: px,
        y: py,
        title:
          kindName(salmonid.kind) +
          (salmonid.behaviour ? ` · ${salmonid.behaviour}` : ""),
      });
    }
    for (const player of view.players ?? []) {
      if (player.x == null || player.z == null || !placed(player)) continue;
      const [px, py] = at(player.x, player.z);
      // The tip where its basis says it faces
      const angle = Math.atan2(player.fz ?? 0, player.fx ?? 1);
      const squid = drawIcon(
        `Player_Squid_${(player.slot % 7) + 1}`,
        px,
        py,
        SIZE.player,
      );
      c.save();
      c.translate(px, py);
      c.rotate(angle);
      c.fillStyle = squid ? "#fff" : ink;
      c.beginPath();
      if (squid) {
        // The icon has no way of facing: a tip outside it says where
        const tip = SIZE.player / 2;
        c.moveTo(tip + 8, 0);
        c.lineTo(tip + 1, 5);
        c.lineTo(tip + 1, -5);
        c.closePath();
        c.strokeStyle = SEA;
        c.lineWidth = 1;
        c.stroke();
      } else {
        c.moveTo(9, 0);
        c.lineTo(-5, 5);
        c.lineTo(-5, -5);
      }
      c.fill();
      c.restore();
      drawn.push({
        x: px,
        y: py,
        title: t("game.player", { slot: player.slot + 1 }),
      });
    }
    let eel = null;
    for (const attack of view.attacks ?? []) {
      const { kind, x, z, bx, bz, r, state } = attack;
      if (x == null || z == null) continue;
      const [px, py] = at(x, z);
      const title = t(`game.attack.${kind}`) + (state ? ` · ${state}` : "");
      drawn.push({ x: px, y: py, title });
      if (kind === ATTACK.MISSILE) {
        dot(x, z, 2.5, danger);
        if (bx != null) {
          ring(bx, bz, RING.missile, danger);
          line(x, z, bx, bz, muted);
        }
      } else if (kind === ATTACK.RAIN_BOMB) {
        dot(x, z, 4, danger);
      } else if (kind === ATTACK.RAIN_CLOUD) {
        ring(x, z, RING.rain, accent, 2);
        dot(x, z, 2.5, accent);
      } else if (kind === ATTACK.BOMB) {
        dot(x, z, 5, danger);
        if (state === "Landed") ring(x, z, RING.bomb, danger, 1);
      } else if (kind === ATTACK.SHOT) {
        dot(x, z, 4, danger);
        if (bx != null) {
          ring(bx, bz, RING.shot, danger);
          line(x, z, bx, bz, muted);
        }
      } else if (kind === ATTACK.SHOCKWAVE) {
        if (r != null) ring(x, z, r, danger, 2);
      } else if (kind === ATTACK.CANNON) {
        c.fillStyle = muted;
        c.fillRect(px - 4, py - 4, 8, 8);
      } else if (kind === ATTACK.EEL_POINT) {
        // Point 0 starts a body; the row has them in order
        if (attack.index === 0 || !eel) eel = null;
        if (eel) line(eel[0], eel[1], x, z, accent);
        eel = [x, z];
        dot(x, z, attack.index === 0 ? 4 : 2, accent);
      } else if (kind === ATTACK.GOLDEN_SHOT) {
        dot(x, z, 3.5, gold);
      } else {
        // A blast
        c.globalAlpha = 0.45;
        dot(x, z, 7, danger);
        c.globalAlpha = 1;
      }
    }
  }

  function render() {
    if (view?.in_job && !inJob) {
      bounds = null;
      forgetFailed();
    }
    inJob = Boolean(view?.in_job);
    if (inJob) {
      for (const list of [
        view.players?.filter(placed),
        view.salmonids,
        view.eggs,
        view.attacks,
      ]) {
        for (const item of list ?? []) grow(item.x, item.z);
      }
      for (const [x, z] of view.baskets?.slice(0, 1) ?? []) grow(x, z);
    }
    note.textContent =
      inJob && view.wave != null && view.timer_frames != null
        ? t("game.note", {
            wave: view.wave + 1,
            seconds: Math.max(0, Math.ceil(view.timer_frames / 60)),
            banked: view.banked ?? "–",
            quota: view.quota ?? "–",
          })
        : (view?.error ?? "");
    draw();
  }

  /** Asks while the Studio is shown; a request left behind by leaving is nothing */
  async function ask() {
    if (asking || !shown()) return;
    asking = true;
    clearTimeout(nextAsk);
    loadNames();
    try {
      const reply = await fetch("/api/studio/game-state");
      if (reply.ok) {
        view = await reply.json();
        render();
      }
    } catch (error) {
      if (!isAbort(error)) console.warn(error);
    } finally {
      asking = false;
      if (shown()) nextAsk = setTimeout(ask, ASK_EVERY_MS);
    }
  }

  /** A reading of the ink as a picture of its grid */
  function inkPicture(reading) {
    const side = reading.side;
    const pixels = new Uint8ClampedArray(side * side * 4);
    const paint = (runs, color) => {
      for (let i = 0; i < runs.length; i += 2) {
        for (let cell = runs[i]; cell < runs[i] + runs[i + 1]; cell++) {
          pixels.set(color, cell * 4);
        }
      }
    };
    const { ours = INK_OURS, enemy = INK_ENEMY } = reading.colours ?? {};
    paint(reading.ours, [...ours, INK_ALPHA]);
    paint(reading.enemy, [...enemy, INK_ALPHA]);
    const picture = document.createElement("canvas");
    picture.width = side;
    picture.height = side;
    picture
      .getContext("2d")
      .putImageData(new ImageData(pixels, side, side), 0, 0);
    return picture;
  }

  /** Asks for the ink while the map shows and its toggle is on; a lab without the socket answers 404 */
  async function askInk() {
    clearTimeout(nextInk);
    if (askingInk || inkHere === false || !shown()) return;
    if (!inkOn && inkHere) return;
    askingInk = true;
    try {
      const since = inkShown?.f == null ? "" : `?since=${inkShown.f}`;
      const reply = await fetch(`/api/studio/ink${since}`);
      if (reply.status === 404) {
        inkHere = false;
        inkToggle.hidden = true;
      } else if (reply.ok) {
        inkHere = true;
        inkToggle.hidden = false;
        const reading = await reply.json();
        if (reading.none) {
          inkShown = null;
          draw();
        } else if (!reading.same) {
          inkShown = {
            f: reading.f,
            half: reading.half,
            canvas: inkPicture(reading),
          };
          draw();
        }
      }
    } catch (error) {
      if (!isAbort(error)) console.warn(error);
    } finally {
      askingInk = false;
      if (inkOn && inkHere !== false && shown()) {
        nextInk = setTimeout(askInk, ASK_INK_EVERY_MS);
      }
    }
  }

  inkToggle.addEventListener("click", () => {
    inkOn = !inkOn;
    try {
      localStorage.setItem("procon-game-ink", String(inkOn));
    } catch {
      // The choice is only kept for this page's life
    }
    inkToggle.setAttribute("aria-pressed", String(inkOn));
    draw();
    askInk();
  });
  inkToggle.setAttribute("aria-pressed", String(inkOn));

  canvas.addEventListener("pointermove", (event) => {
    const box = canvas.getBoundingClientRect();
    const [x, y] = [event.clientX - box.left, event.clientY - box.top];
    let best = null;
    let nearest = HOVER_PX;
    for (const item of drawn) {
      const away = Math.hypot(item.x - x, item.y - y);
      if (away < nearest) {
        nearest = away;
        best = item;
      }
    }
    canvas.title = best?.title ?? "";
  });

  // A panel's new size draws at once; draw() takes the canvas's size from it
  new ResizeObserver(() => draw()).observe(canvas);

  window.addEventListener("game-state", ({ detail }) => {
    configured = Boolean(detail);
    panel.hidden = !configured;
    ask();
    askInk();
  });
  for (const again of [ask, askInk]) {
    window.addEventListener("app-route", again);
    document.addEventListener("visibilitychange", again);
  }
  window.addEventListener("lang-change", render);
})();
