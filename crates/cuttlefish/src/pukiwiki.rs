//! PukiWiki sites (<https://pukiwiki.osdn.jp>): reading pages through the
//! JSON the site's own search box asks for, and turning PukiWiki's markup
//! into text with markdown headings ([`to_text`]).
//!
//! A wiki in safe mode (`PKWK_SAFE_MODE`) refuses `?cmd=source`, but the
//! core `search2` plugin (PukiWiki 1.5.3 on), which its search box calls
//! as `?cmd=search2&action=query`, answers with every matching page's whole
//! source and the time of its last edit (the page's `#author` line, else
//! its file's time). It reads 100 pages a request and says where to go on,
//! so a wiki of a hundred-odd pages takes two requests ([`Site::sweep`]).
//! Asked with `modified_since`, which the search box uses to refresh a
//! search it keeps, it answers with the pages edited since a time of the
//! server's clock ([`Site::changed_since`]). One page alone is a search for
//! its name limited to it by `base` ([`Site::page`]), and the names of
//! every page come from the page list, `?cmd=list` ([`Site::list`]), with
//! how long ago each was edited.
//!
//! A search matches a page by its name and its source, every word of the
//! query or, with `OR` between them, any; there is no query for every page,
//! so a caller asks for words nearly every page has and reads the pages
//! the list names but the search missed one by one.
//!
//! Requests go through [`Fetcher`]: the user's browser's `User-Agent`, the
//! site's `robots.txt` and a pause between requests.

use crate::crawl::{Fetcher, encode};
use alloc::string::String;
use alloc::vec::Vec;
use anyhow::{Context, Result, bail, ensure};
use core::time::Duration;
use scraper::{ElementRef, Html, Selector};
use serde::{Deserialize, Serialize};
use serde_json::Value;

/// A page with its source, as a search answers it
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Page {
    /// Its name (`バクダン`)
    pub name: String,
    /// When it was last edited, Unix seconds
    pub updated: i64,
    /// Its wiki source, the `#author` line included
    pub source: String,
}

/// What a search found
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Found {
    /// The pages it matched, each once
    pub pages: Vec<Page>,
    /// The pages it read: every page of the wiki, or for
    /// [`Site::changed_since`] those edited since
    pub page_count: usize,
    /// The server's clock when the search started, Unix seconds: the next
    /// [`Site::changed_since`] asks from here
    pub started: i64,
    /// Requests it took
    pub requests: usize,
}

/// A page of the page list
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Listed {
    pub name: String,
    /// How long ago it was edited, as the list rounds it down (minutes,
    /// hours or days)
    pub age: Option<Duration>,
}

/// Requests one search may take at most, a guard against a server that
/// never says it is done
const MAX_SEARCH_REQUESTS: usize = 20;

/// A PukiWiki site
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Site {
    /// `https://example.org`, without a trailing slash; pages are at
    /// `<origin>/<name>`
    pub origin: String,
}

impl Site {
    pub fn new(origin: &str) -> Self {
        Site {
            origin: String::from(origin.trim_end_matches('/')),
        }
    }

    /// The address of a page: its name percent-encoded after the site
    /// (`/` kept, as PukiWiki writes its links)
    pub fn page_url(&self, name: &str) -> String {
        alloc::format!("{}/{}", self.origin, encode(name).replace("%2F", "/"))
    }

    /// The search plugin's address for `query`, with more parameters
    /// (`&start=0`) after it, as the site's search box writes it
    fn search_url(&self, query: &str, more: &str) -> String {
        // The search box always sends a hint of the page's encoding
        alloc::format!(
            "{}/?cmd=search2&action=query&encode_hint={}&q={}{more}",
            self.origin,
            encode("\u{3077}"),
            encode(query)
        )
    }

    /// One answer of the search plugin
    fn search(&self, fetcher: &mut Fetcher, url: &str) -> Result<Answer> {
        let got = fetcher.fetch(url)?;
        ensure!(got.ok(), "GET {url}: HTTP {}", got.status);
        let v: Value = serde_json::from_slice(&got.body)
            .with_context(|| alloc::format!("{url}: not the search plugin's JSON"))?;
        Answer::read(&v).with_context(|| alloc::format!("in the answer of {url}"))
    }

    /// Every page whose name or source has the words of `query` (`a OR
    /// b` for either): the search box's search, followed from one answer
    /// to the next until the server says it is done
    pub fn sweep(&self, fetcher: &mut Fetcher, query: &str) -> Result<Found> {
        let mut found = Found::default();
        let mut start = 0;
        let mut started: Option<i64> = None;
        loop {
            ensure!(
                found.requests < MAX_SEARCH_REQUESTS,
                "the search did not end after {MAX_SEARCH_REQUESTS} requests"
            );
            let more = match started {
                Some(t) => alloc::format!("&start={start}&search_start_time={t}"),
                None => alloc::format!("&start={start}"),
            };
            let answer = self.search(fetcher, &self.search_url(query, &more))?;
            found.requests += 1;
            found.page_count = found.page_count.max(answer.page_count);
            let started = *started.get_or_insert(answer.started);
            found.started = started;
            found.add(answer.pages);
            match answer.next {
                Some(next) if !answer.done && next > start => start = next,
                _ => return Ok(found),
            }
        }
    }

    /// The pages edited since `since` (the server's clock, as
    /// [`Found::started`] gave it) whose name or source has the words of
    /// `query`: one request
    pub fn changed_since(&self, fetcher: &mut Fetcher, query: &str, since: i64) -> Result<Found> {
        let more = alloc::format!("&modified_since={since}");
        let answer = self.search(fetcher, &self.search_url(query, &more))?;
        ensure!(
            answer.done,
            "the search of pages edited since then did not end in one answer"
        );
        let mut found = Found {
            page_count: answer.page_count,
            started: answer.started,
            requests: 1,
            ..Found::default()
        };
        found.add(answer.pages);
        Ok(found)
    }

    /// One page: a search for its name among the pages whose names start
    /// with it (`base`), which reads only those; `None` when there is no
    /// such page
    pub fn page(&self, fetcher: &mut Fetcher, name: &str) -> Result<Option<Page>> {
        let more = alloc::format!("&base={}&start=0", encode(name));
        let answer = self.search(fetcher, &self.search_url(name, &more))?;
        Ok(answer.pages.into_iter().find(|p| p.name == name))
    }

    /// The names in the page list, with their ages
    pub fn list(&self, fetcher: &mut Fetcher) -> Result<Vec<Listed>> {
        let url = alloc::format!("{}/?cmd=list", self.origin);
        let html = fetcher.get(&url)?;
        let listed = parse_list(&html);
        if listed.is_empty() {
            bail!("{url}: no pages in the list");
        }
        Ok(listed)
    }
}

impl Found {
    /// Adds pages not found before
    fn add(&mut self, pages: Vec<Page>) {
        for p in pages {
            if !self.pages.iter().any(|q| q.name == p.name) {
                self.pages.push(p);
            }
        }
    }
}

/// One answer of the search plugin
struct Answer {
    pages: Vec<Page>,
    page_count: usize,
    started: i64,
    done: bool,
    next: Option<usize>,
}

/// A number the plugin writes as a number or, when it was sent one, as a
/// string
fn number(v: &Value) -> Option<i64> {
    v.as_i64().or_else(|| v.as_str()?.trim().parse().ok())
}

impl Answer {
    fn read(v: &Value) -> Result<Answer> {
        let results = v["results"]
            .as_array()
            .context("no results in the answer")?;
        let pages = results
            .iter()
            // A page the visitor may not read comes without its source
            .filter(|r| r.get("pagename_only").is_none())
            .filter_map(|r| {
                Some(Page {
                    name: String::from(r["name"].as_str()?),
                    updated: number(&r["updated_time"])?,
                    source: String::from(r["body"].as_str()?),
                })
            })
            .collect();
        Ok(Answer {
            pages,
            page_count: number(&v["page_count"]).unwrap_or(0).max(0) as usize,
            started: number(&v["search_start_time"]).unwrap_or(0),
            done: v["search_done"].as_bool().unwrap_or(true),
            next: number(&v["next_start_index"]).map(|n| n.max(0) as usize),
        })
    }
}

/// An age as the page list writes it: `(12m)`, `(5h)`, `(3d)`
fn parse_age(text: &str) -> Option<Duration> {
    let inner = text.trim().strip_prefix('(')?.strip_suffix(')')?;
    let unit = inner.chars().last()?;
    let n: u64 = inner[..inner.len() - unit.len_utf8()].parse().ok()?;
    let seconds = match unit {
        'm' => 60,
        'h' => 3600,
        'd' => 86_400,
        _ => return None,
    };
    Some(Duration::from_secs(n * seconds))
}

/// The pages of a page list (`?cmd=list`): the items of its body whose
/// link goes to a page (not to a letter's head within the list), each
/// with the age after it
pub fn parse_list(html: &str) -> Vec<Listed> {
    let doc = Html::parse_document(html);
    let items = Selector::parse("#body li").expect("selector");
    let mut out: Vec<Listed> = Vec::new();
    for li in doc.select(&items) {
        let children: Vec<ElementRef> = li.children().filter_map(ElementRef::wrap).collect();
        let Some(a) = children.iter().find(|c| c.value().name() == "a") else {
            continue;
        };
        if !a.value().attr("href").unwrap_or_default().starts_with('/') {
            continue;
        }
        let name = a.text().collect::<String>().trim().to_string();
        if name.is_empty() || out.iter().any(|l| l.name == name) {
            continue;
        }
        let age = children
            .iter()
            .find(|c| c.value().name() == "small")
            .and_then(|s| parse_age(&s.text().collect::<String>()));
        out.push(Listed { name, age });
    }
    out
}

// ------------------------------------------------------------- markup

/// PukiWiki's markup as text: `*` headings as markdown `#` headings (their
/// `[#anchor]` dropped), `-` and `+` lists as `- ` and numbered lines,
/// `:term|definition` as `term: definition`, quotes and alignment
/// (`CENTER:`) as plain lines, and each table row as a line of its cells
/// joined by ` | `, every cell after a header row named by its column's
/// head (`name | Damage: 45 | Range: 16`; `~` takes the cell above, an
/// image alone in a cell gives its file's name). Block plugins (`#contents`,
/// `#tweet`, `#author`) are dropped, those with a body in `{{ }}` (a folded
/// region) keep the body; comment lines (`//`) are dropped. Inline: links
/// keep their text, plugins with a body keep it (`&color(red){text};`),
/// those without are dropped (images) but `&br;` (a line break), and
/// struck-out text (`%%old%%`), which the wiki keeps for what no longer
/// holds, is dropped; bold, italics and underline keep their text,
/// footnotes `((note))` stay in parentheses and entities are decoded.
pub fn to_text(source: &str) -> String {
    let mut out = Text::default();
    let mut table: Option<Table> = None;
    for raw in source.lines() {
        let line = raw.trim_end_matches(['\r', ' ', '\t']);
        if line.starts_with('|') && line.len() > 1 {
            let table = table.get_or_insert_with(|| {
                out.paragraph();
                Table::default()
            });
            if let Some(row) = table.row(line) {
                out.line(&row);
            }
            continue;
        }
        if table.take().is_some() {
            out.paragraph();
        }
        out.block(line);
    }
    out.finish()
}

/// The text as it is written: paragraphs of lines, blank lines between
#[derive(Default)]
struct Text {
    out: String,
    /// The number of the next item of a numbered list at each level
    numbers: [usize; 3],
}

impl Text {
    /// Ends the paragraph under way
    fn paragraph(&mut self) {
        if !self.out.is_empty() && !self.out.ends_with("\n\n") {
            self.out.push('\n');
            if !self.out.ends_with("\n\n") {
                self.out.push('\n');
            }
        }
    }

    /// A line of the paragraph under way (its end trimmed); an empty one
    /// is left out
    fn line(&mut self, text: &str) {
        let text = text.trim_end();
        if text.trim().is_empty() {
            return;
        }
        if !self.out.is_empty() && !self.out.ends_with('\n') {
            self.out.push('\n');
        }
        self.out.push_str(text);
    }

    /// A line of the source outside tables
    fn block(&mut self, line: &str) {
        let numbered = line.starts_with('+');
        if !numbered {
            self.numbers = [0; 3];
        }
        if line.trim().is_empty() {
            return self.paragraph();
        }
        // A tilde first keeps the line from being read as a block
        if let Some(rest) = line.strip_prefix('~') {
            return self.line(inline(rest).trim());
        }
        if line.starts_with("//") || line.trim() == "}}" {
            return;
        }
        if line.starts_with('#') {
            // A block plugin; its body, if any, follows in `{{ }}` and is
            // read as wiki text
            if is_plugin_line(line) {
                return;
            }
            return self.line(inline(line).trim());
        }
        let level = line.chars().take_while(|&c| c == '*').count();
        if level > 0 {
            let heading = inline(drop_anchor(&line[level..]));
            let heading = heading.trim();
            if !heading.is_empty() {
                self.paragraph();
                self.out.push_str(&"#".repeat(level.min(6)));
                self.out.push(' ');
                self.out.push_str(heading);
                self.paragraph();
            }
            return;
        }
        let dashes = line.chars().take_while(|&c| c == '-').count();
        if dashes >= 4 {
            // A horizontal rule
            return self.paragraph();
        }
        if dashes > 0 {
            let text = inline(&line[dashes..]);
            return self.line(&alloc::format!(
                "{}- {}",
                "  ".repeat(dashes - 1),
                text.trim()
            ));
        }
        if numbered {
            let depth = line.chars().take_while(|&c| c == '+').count();
            let level = depth.min(3) - 1;
            self.numbers[level] += 1;
            for n in &mut self.numbers[level + 1..] {
                *n = 0;
            }
            let text = inline(&line[depth..]);
            return self.line(&alloc::format!(
                "{}{}. {}",
                "  ".repeat(level),
                self.numbers[level],
                text.trim()
            ));
        }
        if let Some(rest) = line.strip_prefix(':') {
            let (term, definition) = rest.split_once('|').unwrap_or((rest, ""));
            let (term, definition) = (inline(term), inline(definition));
            let text = match (term.trim(), definition.trim()) {
                (t, "") => String::from(t),
                ("", d) => String::from(d),
                (t, d) => alloc::format!("{t}: {d}"),
            };
            return self.line(&text);
        }
        if line.starts_with('>') {
            return self.line(inline(line.trim_start_matches('>')).trim());
        }
        if line.starts_with('<') && line.trim_start_matches('<').trim().is_empty() {
            return;
        }
        for align in ["LEFT:", "CENTER:", "RIGHT:"] {
            if let Some(rest) = line.strip_prefix(align) {
                // The alignment of the block that follows on the line
                return self.block(rest);
            }
        }
        // A leading space makes preformatted text (a data dump keeps its
        // indent after that space), which this wiki also uses as an indent
        match line.strip_prefix([' ', '\t']) {
            Some(pre) => self.line(&inline(pre)),
            None => self.line(inline(line).trim()),
        }
    }

    fn finish(self) -> String {
        String::from(self.out.trim())
    }
}

/// Whether a line is a block plugin: `#` and a plugin's name
fn is_plugin_line(line: &str) -> bool {
    let name = line[1..]
        .split(|c: char| !(c.is_ascii_alphanumeric() || c == '_'))
        .next()
        .unwrap_or_default();
    name.starts_with(|c: char| c.is_ascii_alphabetic())
}

/// A heading's text without its `[#anchor]`
fn drop_anchor(text: &str) -> &str {
    let t = text.trim_end();
    match t.rfind("[#") {
        Some(i) if t.ends_with(']') => &t[..i],
        _ => t,
    }
}

/// A table: its head row, and the cells of the row before, which `~`
/// cells repeat
#[derive(Default)]
struct Table {
    head: Option<Vec<String>>,
    above: Vec<String>,
}

/// Formats a cell may start with (`CENTER:`, `BGCOLOR(#fff):`)
fn strip_cell_format(mut cell: &str) -> &str {
    loop {
        let before = cell;
        for word in ["LEFT:", "CENTER:", "RIGHT:", "BOLD:", "STICKY:"] {
            if let Some(rest) = cell.strip_prefix(word) {
                cell = rest;
            }
        }
        for word in ["BGCOLOR(", "COLOR(", "SIZE("] {
            if let Some(rest) = cell.strip_prefix(word)
                && let Some(end) = rest.find("):")
            {
                cell = &rest[end + 2..];
            }
        }
        if cell == before {
            return cell;
        }
    }
}

impl Table {
    /// A row as a line: `None` for a format row, the head row (kept for
    /// the rows after it) and a footer
    fn row(&mut self, line: &str) -> Option<String> {
        let end = line.rfind('|')?;
        let (body, kind) = (&line[1..end], &line[end + 1..]);
        let kind = kind.trim();
        if kind == "c" || kind == "f" {
            return None;
        }
        let mut cells: Vec<String> = Vec::new();
        for (i, raw) in body.split('|').enumerate() {
            let raw = strip_cell_format(raw.trim());
            let cell = match raw {
                // The cell above stretches down into this one
                "~" => self.above.get(i).cloned().unwrap_or_default(),
                // This cell joins the one to its right
                ">" => String::new(),
                _ => cell_text(raw.strip_prefix('~').unwrap_or(raw)),
            };
            cells.push(cell);
        }
        if kind == "h" {
            self.head = Some(cells);
            return None;
        }
        self.above = cells.clone();
        let named = self.head.as_ref().filter(|h| h.len() == cells.len());
        let parts: Vec<String> = cells
            .iter()
            .enumerate()
            .filter(|(_, c)| !c.is_empty())
            .map(|(i, c)| match named.map(|h| h[i].as_str()) {
                Some(head) if !head.is_empty() => alloc::format!("{head}: {c}"),
                _ => c.clone(),
            })
            .collect();
        (!parts.is_empty()).then(|| parts.join(" | "))
    }
}

/// A cell's text on one line (its line breaks joined, with a space only
/// beside Latin text); an image alone in it gives its file's name
/// (`&img(menu/バクダン.png,40w);` is `バクダン`)
fn cell_text(raw: &str) -> String {
    let mut text = String::new();
    for piece in inline(raw)
        .split('\n')
        .map(str::trim)
        .filter(|p| !p.is_empty())
    {
        let joined = text
            .chars()
            .next_back()
            .is_some_and(crate::glossary::is_cjk)
            && piece.chars().next().is_some_and(crate::glossary::is_cjk);
        if !text.is_empty() && !joined {
            text.push(' ');
        }
        text.push_str(piece);
    }
    if !text.is_empty() {
        return text;
    }
    image_name(raw).unwrap_or_default()
}

/// Extensions of image files, which a bare link shows as a picture
const IMAGES: [&str; 5] = [".png", ".jpg", ".jpeg", ".gif", ".webp"];

/// Whether a word is a link to an image
fn is_image_url(word: &str) -> bool {
    let lower = word.to_ascii_lowercase();
    (lower.starts_with("http://") || lower.starts_with("https://"))
        && IMAGES.iter().any(|e| lower.ends_with(e))
}

/// The name of the first image a cell shows (`&img(...)`, `&ref(...)` or a
/// bare link to one): its file name without folder, extension or a
/// trailing number (`狂シャケ2.png` is `狂シャケ`)
fn image_name(raw: &str) -> Option<String> {
    let file = match raw.find("&img(").or_else(|| raw.find("&ref(")) {
        Some(at) => String::from(raw[at + 5..].split([',', ')']).next()?.trim()),
        None => {
            // `https://.../?plugin=attach&refer=menu&openfile=%E3%83...png`
            let url = raw.split_whitespace().find(|w| is_image_url(w))?;
            let last = url.rsplit(['/', '=']).next()?;
            crate::crawl::decode(last).unwrap_or_else(|| String::from(last))
        }
    };
    let file = file.rsplit('/').next()?;
    let stem = file.rsplit_once('.').map_or(file, |(s, _)| s);
    let stem = stem.trim_end_matches(|c: char| c.is_ascii_digit() || c == '-' || c == '_');
    (!stem.is_empty()).then(|| String::from(stem))
}

/// The text without bare links to images, which the page shows as
/// pictures
fn drop_image_urls(text: &str) -> String {
    let mut out = String::new();
    let mut rest = text;
    while let Some(at) = rest.find("http") {
        let end = rest[at..]
            .find(|c: char| c.is_whitespace() || c == '|')
            .map_or(rest.len(), |e| at + e);
        out.push_str(&rest[..at]);
        if !is_image_url(&rest[at..end]) {
            out.push_str(&rest[at..end]);
        }
        rest = &rest[end..];
    }
    out.push_str(rest);
    out
}

/// Inline plugins dropped with what they hold: a link to edit a page
const DROPPED_WITH_BODY: [&str; 1] = ["edit"];

/// Inline markup as text (see [`to_text`])
pub fn inline(text: &str) -> String {
    let text = plugins(&drop_image_urls(text));
    let text = links(&text);
    let text = spans(&text, "%%%", false);
    let text = spans(&text, "%%", true);
    let text = text.replace("'''", "").replace("''", "");
    let text = footnotes(&text);
    let text = text.trim_end_matches('~');
    String::from(text)
}

/// The inline plugins and entities of a text: `&name(args){body};` as its
/// body, `&name(args);` dropped (`&br;` a line break), `&amp;` and
/// `&#38;` decoded
fn plugins(text: &str) -> String {
    let mut out = String::new();
    let mut rest = text;
    while let Some(at) = rest.find('&') {
        out.push_str(&rest[..at]);
        let after = &rest[at..];
        if let Some((decoded, len)) = entity(after) {
            out.push(decoded);
            rest = &after[len..];
        } else if let Some((name, args, body, len)) = plugin(after) {
            out.push_str(&plugin_text(name, args, body));
            rest = &after[len..];
        } else {
            out.push('&');
            rest = &after[1..];
        }
    }
    out.push_str(rest);
    out
}

/// What an inline plugin shows as text
fn plugin_text(name: &str, args: &str, body: Option<&str>) -> String {
    match (name, body) {
        ("br", _) => String::from("\n"),
        ("t", None) => String::from(" "),
        // A note: `&note{key:text};` defines it, `&note{key};` refers back
        ("note", Some(body)) => match body.split_once(':') {
            Some((_, note)) if !note.trim().is_empty() => {
                alloc::format!(" ({})", inline(note).trim())
            }
            _ => String::new(),
        },
        ("ruby", Some(body)) => alloc::format!("{}({})", inline(body), args.trim()),
        (name, Some(_)) if DROPPED_WITH_BODY.contains(&name) => String::new(),
        (_, Some(body)) => inline(body),
        (_, None) => String::new(),
    }
}

/// An entity at the start of `s` (`&amp;`, `&#38;`, `&#x26;`): the
/// character and the entity's length
fn entity(s: &str) -> Option<(char, usize)> {
    let end = s[1..].find(';')? + 1;
    let name = &s[1..end];
    let c = match name {
        "amp" => '&',
        "lt" => '<',
        "gt" => '>',
        "quot" => '"',
        "apos" => '\'',
        "nbsp" => ' ',
        _ => {
            let code = name.strip_prefix('#')?;
            let n = match code.strip_prefix(['x', 'X']) {
                Some(hex) => u32::from_str_radix(hex, 16).ok()?,
                None => code.parse().ok()?,
            };
            char::from_u32(n)?
        }
    };
    Some((c, end + 1))
}

/// The part of `s` (which starts with `open`) up to its matching `close`,
/// nested pairs counted: the inside and the length taken, the pair
/// included
fn balanced(s: &str, open: char, close: char) -> Option<(&str, usize)> {
    let mut depth = 0usize;
    for (i, c) in s.char_indices() {
        if c == open {
            depth += 1;
        } else if c == close {
            depth -= 1;
            if depth == 0 {
                return Some((&s[open.len_utf8()..i], i + close.len_utf8()));
            }
        }
    }
    None
}

/// Inline plugins that show an image, dropped even when an author forgot
/// the closing `;`
const IMAGE_PLUGINS: [&str; 2] = ["img", "ref"];

/// An inline plugin at the start of `s`: `&name`, then `(args)`, then
/// `{body}`, each optional, then `;` (which authors forget after a body or
/// an image's arguments). Its name, arguments, body and the length taken.
fn plugin(s: &str) -> Option<(&str, &str, Option<&str>, usize)> {
    let name_len = s[1..]
        .find(|c: char| !(c.is_ascii_alphanumeric() || c == '_'))
        .unwrap_or(s.len() - 1);
    if name_len == 0 {
        return None;
    }
    let name = &s[1..1 + name_len];
    let mut at = 1 + name_len;
    let mut args = "";
    if s[at..].starts_with('(') {
        let (inside, len) = balanced(&s[at..], '(', ')')?;
        args = inside;
        at += len;
    }
    let mut body = None;
    if s[at..].starts_with('{') {
        let (inside, len) = balanced(&s[at..], '{', '}')?;
        body = Some(inside);
        at += len;
    }
    if s[at..].starts_with(';') {
        return Some((name, args, body, at + 1));
    }
    let image = IMAGE_PLUGINS.contains(&name) && at > 1 + name_len;
    (body.is_some() || image).then_some((name, args, body, at))
}

/// Bracket links as their text: `[[page]]`, `[[text>page#anchor]]`,
/// `[[text:https://...]]`, `[[page#anchor]]` (the page's name)
fn links(text: &str) -> String {
    let mut out = String::new();
    let mut rest = text;
    while let Some(at) = rest.find("[[") {
        out.push_str(&rest[..at]);
        let after = &rest[at + 2..];
        let Some(end) = after.find("]]") else {
            out.push_str(&rest[at..]);
            return out;
        };
        out.push_str(&link_text(&after[..end]));
        rest = &after[end + 2..];
    }
    out.push_str(rest);
    out
}

/// The text a bracket link shows
fn link_text(inside: &str) -> String {
    if let Some((text, _)) = inside.split_once('>') {
        return String::from(text);
    }
    if let Some((text, target)) = inside.split_once(':')
        && (target.starts_with("http://") || target.starts_with("https://"))
    {
        return String::from(text);
    }
    let page = inside.split('#').next().unwrap_or(inside);
    String::from(page)
}

/// Spans between two `marker`s: their text kept (`drop` false) or dropped
/// with them (`drop`); an unclosed marker stays as written
fn spans(text: &str, marker: &str, drop: bool) -> String {
    let mut out = String::new();
    let mut rest = text;
    while let Some(at) = rest.find(marker) {
        let after = &rest[at + marker.len()..];
        let Some(end) = after.find(marker) else {
            break;
        };
        out.push_str(&rest[..at]);
        if !drop {
            out.push_str(&after[..end]);
        }
        rest = &after[end + marker.len()..];
    }
    out.push_str(rest);
    out
}

/// Footnotes `((note))` in parentheses where they stand
fn footnotes(text: &str) -> String {
    let mut out = String::new();
    let mut rest = text;
    while let Some(at) = rest.find("((") {
        let after = &rest[at + 2..];
        let Some(end) = after.find("))") else {
            break;
        };
        out.push_str(&rest[..at]);
        out.push_str(&alloc::format!(" ({})", after[..end].trim()));
        rest = &after[end + 2..];
    }
    out.push_str(rest);
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::crawl::{Fetched, Http};
    use alloc::rc::Rc;
    use core::cell::RefCell;

    #[test]
    fn headings_lists_and_paragraphs() {
        let source = "#author(\"2023-04-11T10:30:45+00:00\",\"\",\"\")\n#contents()\n\n\
            *見出しの一(例)とは [#u3454e1b]\nこれはテストの文です。\n2行目。\n\n\
            **見出しの二 [#e1b0cab0]\n-一つ目\n--入れ子\n----\n+手順のいち\n+手順のに\n\
            :用語|説明\n> 引用\n//コメント\nCENTER:&img(図2.jpg,300w);&img(図.jpg,300w);\n \
            字下げ\n~-リストではない";
        assert_eq!(
            to_text(source),
            "# 見出しの一(例)とは\n\nこれはテストの文です。\n2行目。\n\n\
             ## 見出しの二\n\n- 一つ目\n  - 入れ子\n\n1. 手順のいち\n2. 手順のに\n\
             用語: 説明\n引用\n字下げ\n-リストではない"
        );
    }

    #[test]
    fn inline_markup() {
        assert_eq!(
            inline("&font(#F54738,b){''色つきの太字''};の文"),
            "色つきの太字の文"
        );
        assert_eq!(
            inline("[[別名>用語集#def8e6e4]]や[[霧]]、[[外の名>https://x.com/a]]、[[用語集#a1]]"),
            "別名や霧、外の名、用語集"
        );
        // Struck-out text is what no longer holds; underline stays
        assert_eq!(
            inline("%%%下線の語%%%がある。%%古い話%%新しい話"),
            "下線の語がある。新しい話"
        );
        assert_eq!(inline("0.8%&br;(125発)"), "0.8%\n(125発)");
        assert_eq!(inline("&notranslate{&font(#F54738){''6,496''};};"), "6,496");
        assert_eq!(
            inline("語&note{keyword1:注のなかみ};と&note{keyword1};"),
            "語 (注のなかみ)と"
        );
        assert_eq!(
            inline("A &amp; B &#40;C&#41; &heart; 終わり~"),
            "A & B (C)  終わり"
        );
        assert_eq!(
            inline("注釈((注釈のサンプル))です"),
            "注釈 (注釈のサンプル)です"
        );
        assert_eq!(inline("&ruby(るび){ルビ};"), "ルビ(るび)");
        // An ampersand that is no markup stays
        assert_eq!(inline("a=1&b=2 & c"), "a=1&b=2 & c");
        assert_eq!(inline("50%と30%"), "50%と30%");
    }

    #[test]
    fn plugins_with_a_body_keep_it() {
        let source = "#region2(クリックして展開){{\n***[[見出し]] [#e219e1a6]\n折りたたまれた文。\n}}\n\
                      #tweet(https://twitter.com/a/status/1,center)\n#youtube_res(cG-npJFawKo,600,center)\n後";
        assert_eq!(to_text(source), "### 見出し\n\n折りたたまれた文。\n後");
    }

    #[test]
    fn tables_name_their_cells() {
        let source = "|CENTER:STICKY:BOLD:|CENTER:|CENTER:|c\n\
            ||重さ&br;の値|長さ|h\n\
            |&img(甲.png,30w);品目甲|&notranslate{45};|&notranslate{16};|\n\
            |&img(乙.png,30w);品目乙|&notranslate{28};||\n\
            ||重さ&br;の値|長さ|f\n\
            文\n\
            |&img(項目.png);|甲|100|\n|~|乙|40|";
        assert_eq!(
            to_text(source),
            "品目甲 | 重さの値: 45 | 長さ: 16\n\
             品目乙 | 重さの値: 28\n\n\
             文\n\n\
             項目 | 甲 | 100\n項目 | 乙 | 40"
        );
    }

    #[test]
    fn forgiving_markup() {
        // An alignment before a block plugin; a body or an image without
        // its closing semicolon; a bare link to an image
        assert_eq!(to_text("RIGHT:#region2(){{\n データ\n}}"), "データ");
        assert_eq!(inline("&font(11px){オススメ}"), "オススメ");
        assert_eq!(inline("順に｜&img(絵.png,26w)｜と並ぶ"), "順に｜｜と並ぶ");
        assert_eq!(
            inline("図 https://wiki.example/?plugin=attach&openfile=a.png と https://x.com/a"),
            "図  と https://x.com/a"
        );
        assert_eq!(
            to_text(
                "| https://wiki.example/?plugin=attach&refer=menu&openfile=%E3%83%86%E3%82%A4.png |ダメージ|"
            ),
            "テイ | ダメージ"
        );
    }

    #[test]
    fn image_names() {
        assert_eq!(image_name("&img(絵2.png);").as_deref(), Some("絵"));
        assert_eq!(
            image_name("&ref(menu/図形2-2.png,60w);").as_deref(),
            Some("図形")
        );
        assert_eq!(image_name("text"), None);
    }

    #[test]
    fn reads_the_page_list() {
        let html = r##"<html><body><div id="body"><div id="contentbody">
            <div id="top"><a id="top_1" href="#head_1"><strong>記号</strong></a></div>
            <ul><li><a id="head_1" href="#top_1"><strong>記号</strong></a>
              <ul><li><a href="/200%E4%BB%B6">200件</a> <small>(1274d)</small></li>
                  <li><a href="/">トップページ</a> <small>(5h)</small></li>
                  <li><a href="/Extra%20Wave">Extra Wave</a> <small>(12m)</small></li></ul></li></ul>
            </div></div><div id="footer"><a href="/Help">Help</a></div></body></html>"##;
        let listed = parse_list(html);
        let names: Vec<&str> = listed.iter().map(|l| l.name.as_str()).collect();
        assert_eq!(names, ["200件", "トップページ", "Extra Wave"]);
        assert_eq!(listed[0].age, Some(Duration::from_secs(1274 * 86_400)));
        assert_eq!(listed[1].age, Some(Duration::from_secs(5 * 3600)));
        assert_eq!(listed[2].age, Some(Duration::from_secs(12 * 60)));
    }

    /// A fake PukiWiki: answers searches from its pages, 2 pages a
    /// request, and the page list
    struct Fake {
        pages: Vec<(&'static str, i64, &'static str)>,
        seen: Rc<RefCell<Vec<String>>>,
    }

    fn param(url: &str, key: &str) -> Option<String> {
        let query = url.split_once('?')?.1;
        query.split('&').find_map(|kv| {
            let (k, v) = kv.split_once('=')?;
            (k == key).then(|| crate::crawl::decode(v).unwrap_or_default())
        })
    }

    impl Http for Fake {
        fn get(&mut self, url: &str) -> Result<Fetched> {
            self.seen.borrow_mut().push(String::from(url));
            let ok = |body: String, kind: &str| Fetched {
                status: 200,
                content_type: String::from(kind),
                file_name: None,
                etag: None,
                final_url: String::from(url),
                body: body.into_bytes(),
            };
            if url.ends_with("/robots.txt") {
                return Ok(Fetched {
                    status: 403,
                    ..ok(String::new(), "text/html")
                });
            }
            if url.ends_with("?cmd=list") {
                let items: String = self
                    .pages
                    .iter()
                    .map(|(n, _, _)| {
                        alloc::format!(
                            "<li><a href=\"/{}\">{n}</a> <small>(3d)</small></li>",
                            encode(n)
                        )
                    })
                    .collect();
                return Ok(ok(
                    alloc::format!("<div id=\"body\"><ul>{items}</ul></div>"),
                    "text/html",
                ));
            }
            let q = param(url, "q").unwrap_or_default();
            let words: Vec<&str> = q.split(" OR ").collect();
            let start: usize = param(url, "start")
                .and_then(|s| s.parse().ok())
                .unwrap_or(0);
            let base = param(url, "base").unwrap_or_default();
            let since: i64 = param(url, "modified_since")
                .and_then(|s| s.parse().ok())
                .unwrap_or(0);
            let scanned: Vec<&(&str, i64, &str)> = self
                .pages
                .iter()
                .filter(|(n, t, _)| n.starts_with(base.as_str()) && *t >= since)
                .collect();
            let end = if since > 0 {
                scanned.len()
            } else {
                (start + 2).min(scanned.len())
            };
            let results: Vec<Value> = scanned[start.min(end)..end]
                .iter()
                .filter(|(n, _, s)| words.iter().any(|w| n.contains(w) || s.contains(w)))
                .map(|(n, t, s)| serde_json::json!({"name": n, "url": "/x", "updated_at": "", "updated_time": t, "body": s}))
                .collect();
            let v = serde_json::json!({
                "page_count": scanned.len(),
                "search_done": end >= scanned.len(),
                "next_start_index": end,
                "search_start_time": if start > 0 { Value::from("1000") } else { Value::from(1000) },
                "results": results,
            });
            Ok(ok(v.to_string(), "application/json"))
        }
    }

    #[test]
    fn sweeps_follow_the_answers_and_pages_come_one_by_one() {
        let seen = Rc::new(RefCell::new(Vec::new()));
        let fake = Fake {
            pages: alloc::vec![
                ("ホスト", 10, "ホストの話"),
                ("霧", 20, "霧の話"),
                ("空", 30, "[[トップページ]]"),
                ("シャケ", 40, "シャケの話"),
                ("シャケ一覧", 50, "一覧の話"),
            ],
            seen: Rc::clone(&seen),
        };
        let mut fetcher = Fetcher::with_http(Box::new(fake), Duration::ZERO);
        let site = Site::new("https://wiki.example/");
        assert_eq!(
            site.page_url("Extra Wave"),
            "https://wiki.example/Extra%20Wave"
        );
        let listed = site.list(&mut fetcher).unwrap();
        assert_eq!(listed.len(), 5);
        let found = site.sweep(&mut fetcher, "の").unwrap();
        let names: Vec<&str> = found.pages.iter().map(|p| p.name.as_str()).collect();
        assert_eq!(names, ["ホスト", "霧", "シャケ", "シャケ一覧"]);
        assert_eq!(
            (found.page_count, found.started, found.requests),
            (5, 1000, 3)
        );
        // The second request goes on from where the first stopped, with
        // the server's start time
        assert!(seen.borrow()[3].contains("&start=2&search_start_time=1000"));
        let page = site.page(&mut fetcher, "シャケ").unwrap().unwrap();
        assert_eq!((page.updated, page.source.as_str()), (40, "シャケの話"));
        assert!(
            seen.borrow()
                .last()
                .unwrap()
                .contains("&base=%E3%82%B7%E3%83%A3%E3%82%B1")
        );
        assert_eq!(site.page(&mut fetcher, "無い").unwrap(), None);
        let changed = site.changed_since(&mut fetcher, "の", 25).unwrap();
        let names: Vec<&str> = changed.pages.iter().map(|p| p.name.as_str()).collect();
        assert_eq!(names, ["シャケ", "シャケ一覧"]);
        assert!(
            seen.borrow()
                .last()
                .unwrap()
                .ends_with("&modified_since=25")
        );
    }
}
