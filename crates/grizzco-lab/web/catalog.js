// The Catalog (/catalog, /catalog/<file>): the user's own pages, the HTML
// files of the `catalog` folder in the local data folder, each in a frame as
// it is, and the folder's README.md (GET /api/catalog and
// /api/catalog/files/<file>, see src/catalog.rs). index.html opens first.
//
// A frame has an origin of its own (the lab sandboxes the files), so the page
// in it cannot reach the lab, nor the lab the page. The lab hands it its look:
// `theme`, light or dark, and the theme's own colors (COLORS), in the query of
// the address it is loaded with and as a message, the same names in one flat
// object, when the lab's theme changes. A page that takes them, and hides its
// own switch while framed, is part of the lab around it; one that does not is
// shown as it is.
"use strict";

(() => {
  const README = "README.md";
  const box = $("cat-frames");
  const readme = $("cat-readme");
  /** What GET /api/catalog told last */
  let catalog = { folder: "", pages: [], readme: false };
  /** The file on show, or "" */
  let shown = "";
  /** Each page's frame, made when it is first shown and kept, so that its
   * filters and its place are still there after another tab */
  const frames = new Map();

  /** The colors a page is handed, by the lab's own variables */
  const COLORS = {
    bg: "--bg",
    card: "--panel",
    text: "--text",
    muted: "--text-2",
    line: "--divider",
    accent: "--accent",
  };
  function look() {
    const style = getComputedStyle(root);
    const told = { theme: style.colorScheme === "light" ? "light" : "dark" };
    for (const [name, variable] of Object.entries(COLORS))
      told[name] = style.getPropertyValue(variable).trim();
    return told;
  }
  const fileUrl = (file) => `/api/catalog/files/${encodeURIComponent(file)}`;
  // The page has an origin of its own, which no target names
  const tell = (frame) => frame.contentWindow?.postMessage(look(), "*");

  function frameOf(page) {
    let frame = frames.get(page.file);
    if (!frame) {
      frame = document.createElement("iframe");
      frame.className = "cat-frame";
      frame.title = page.title;
      frame.addEventListener("load", () => tell(frame));
      frame.src = `${fileUrl(page.file)}?${new URLSearchParams(look())}`;
      frames.set(page.file, frame);
      box.append(frame);
    }
    return frame;
  }

  new MutationObserver(() => frames.forEach(tell)).observe(root, {
    attributes: true,
    attributeFilter: ["data-theme"],
  });

  // ---------------------------------------------------------------- README

  /** A line's `code`, **bold** and [links](url) as HTML; a link to a file of
   * the folder opens it here */
  function inlineHtml(text) {
    return text
      .split(/(`[^`]+`)/)
      .map((part) => {
        if (/^`.+`$/.test(part))
          return `<code>${escapeHtml(part.slice(1, -1))}</code>`;
        return escapeHtml(part)
          .replace(/\*\*(.+?)\*\*/g, "<b>$1</b>")
          .replace(/\[([^\]]+)\]\(([^)\s]+)\)/g, (match, label, url) => {
            if (/^https?:/.test(url))
              return `<a href="${url}" target="_blank" rel="noopener">${label}</a>`;
            return /^[\w.-]+$/.test(url)
              ? `<a href="/catalog/${url}">${label}</a>`
              : match;
          });
      })
      .join("");
  }

  /** Markdown as HTML: headings, paragraphs, lists and fenced code, which is
   * what a README like this holds */
  function markdownHtml(text) {
    let html = "";
    let list = "";
    let lines = [];
    /** End the paragraph or the list item being read */
    const flush = () => {
      if (lines.length) {
        const tag = list ? "li" : "p";
        html += `<${tag}>${inlineHtml(lines.join("\n"))}</${tag}>`;
      }
      lines = [];
    };
    const enter = (next) => {
      flush();
      if (list && list !== next) html += `</${list}>`;
      if (next && list !== next) html += `<${next}>`;
      list = next;
    };
    // Every other part is what stood between two fences
    text.split(/^```.*\n?/m).forEach((part, i) => {
      if (i % 2) {
        enter("");
        html += `<pre><code>${escapeHtml(part)}</code></pre>`;
        return;
      }
      for (const line of part.split("\n")) {
        const heading = /^(#{1,4}) +(.+)$/.exec(line);
        const item = /^(?:([-*])|\d+\.) +(.+)$/.exec(line);
        if (heading) {
          enter("");
          const tag = `h${heading[1].length}`;
          html += `<${tag}>${inlineHtml(heading[2])}</${tag}>`;
        } else if (item) {
          enter(item[1] ? "ul" : "ol");
          lines = [item[2]];
        } else if (!line.trim()) flush();
        else {
          // An indented line goes on with its item, another ends the list
          if (list && !/^\s/.test(line)) enter("");
          lines.push(line.trim());
        }
      }
    });
    enter("");
    return html;
  }

  async function showReadme() {
    const response = await fetch(fileUrl(README));
    if (response.ok) readme.innerHTML = markdownHtml(await response.text());
  }

  // ---------------------------------------------------------------- the app

  function draw() {
    const files = catalog.pages.map((page) => [page.file, page.title]);
    if (catalog.readme) files.push([README, t("cat.readme")]);
    $("cat-tabs").hidden = !files.length;
    $("cat-track").innerHTML = files
      .map(
        ([file, title]) =>
          `<a class="cf-view" href="/catalog/${encodeURIComponent(file)}"${file === shown ? ' aria-current="page"' : ""}>${escapeHtml(title)}</a>`,
      )
      .join("");
    const page = catalog.pages.find((page) => page.file === shown);
    $("cat-alone").hidden = !page;
    // The tabs may run past a phone's edge
    $("cat-track")
      .querySelector("[aria-current]")
      ?.scrollIntoView({ block: "nearest", inline: "nearest" });
    if (page) $("cat-alone").href = fileUrl(page.file);
    const frame = page && frameOf(page);
    for (const other of frames.values()) other.hidden = other !== frame;
    box.hidden = !page;
    readme.hidden = shown !== README;
    $("cat-empty").hidden = Boolean(files.length) || !catalog.folder;
    $("cat-empty").textContent = t("cat.empty", { folder: catalog.folder });
  }

  window.addEventListener("app-route", async ({ detail }) => {
    if (detail.app !== "catalog") return;
    try {
      const response = await fetch("/api/catalog");
      if (!response.ok) return;
      catalog = await response.json();
      const files = catalog.pages.map((page) => page.file);
      if (catalog.readme) files.push(README);
      const asked = detail.state.get("page") ?? shown;
      shown = files.includes(asked) ? asked : (files[0] ?? "");
      draw();
      if (shown === README) await showReadme();
    } catch (error) {
      if (!isAbort(error)) console.warn("Catalog:", error);
    }
  });

  window.addEventListener("lang-change", draw);
})();
