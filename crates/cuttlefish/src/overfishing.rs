//! The Overfishing Wiki: サーモンランNW乱獲Wiki (<https://nw.overfishing.wiki>),
//! the Japanese wiki of Salmon Run Next Wave "overfishing" (playing for
//! the most Golden Eggs rather than the quota), kept by high-level players:
//! the Salmonids' targeting and how to lure them, egg flow, the host, each
//! known occurrence, stage and weapon, and records.
//!
//! The wiki is a PukiWiki ([`crate::pukiwiki`]) whose `robots.txt` answers
//! 403 (no rules) and whose page sources are closed (`?cmd=source` in safe
//! mode). It allows private use only, so nothing here reads it by default:
//! a run reads it from the address it is given ([`Options::site`], the CLI's
//! `--site`, the lab's `[cuttlefish] overfishing_site`), while its documents
//! are named and credited by the wiki's own address ([`SITE`]). Its pages are
//! read through the search its own search box uses:
//! the page list (`?cmd=list`), then a search for words nearly every page
//! has ([`QUERY`], two requests for the whole wiki), the pages the list
//! names that the search missed one by one; a later run asks only for the
//! pages edited since the server's time of the last run (one request),
//! reads new pages the search misses one by one and drops the documents of
//! pages gone from the list. One request at a time, [`DEFAULT_DELAY_S`]
//! apart, with the user's browser's `User-Agent` ([`Fetcher`]).
//!
//! Each page's source is kept as received in `raw/overfishing/pages/` and
//! the state of the run in `raw/overfishing/state.json` (the server's time
//! to ask from, each page's edit time, hash and title), in the knowledge
//! folder, never in the repository. A page becomes a document of source
//! kind `wiki` ([`document`]): its text from the markup ([`to_text`]:
//! headings for the chunker, tables a line a row with their columns named,
//! struck-out text, which the wiki keeps for what no longer holds,
//! dropped), titled by the page's name and, when the glossary knows the
//! name, the official English and Chinese names (`バクダン (Steelhead,
//! 炸弹鱼)`), so it is found in every language. The wiki states no
//! licence: its text is used privately and credited by name and link
//! wherever it is cited ([`LICENSE`], [`ATTRIBUTION`]). The site's own
//! pages (menus, formatting rules, the sandbox, the privacy policy), its
//! table of names in other languages ([`SKIPPED`]) and pages without
//! Japanese (spam) are not stored.
//!
//! A document of an older text format ([`TEXT_FORMAT`]), whose title the
//! glossary changed or which the store lost is made again from its copy,
//! without a request.

use crate::crawl::Fetcher;
use crate::doc::{Document, SourceKind, doc_id};
use crate::game::Game;
use crate::glossary::{Glossary, Term};
use crate::ingest::{self, Meta, Sink};
use crate::leanny::content_hash;
use crate::pukiwiki::{Listed, Page, Site, to_text};
use alloc::collections::{BTreeMap, BTreeSet};
use alloc::string::String;
use alloc::vec::Vec;
use anyhow::Result;
use chrono::{DateTime, Utc};
use core::fmt;
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

/// The wiki's own address, which names its pages' documents and credits
/// them, wherever a run read them from ([`Options::site`])
pub const SITE: &str = "https://nw.overfishing.wiki";
/// The wiki's name, as its pages give it
pub const NAME: &str = "サーモンランNW乱獲Wiki";
/// Folder of the copies and the state below `raw/`
pub const RAW: &str = "overfishing";
/// The state file in it
pub const STATE_FILE: &str = "state.json";
/// The folder of the pages' copies in it, one file per page by its
/// document's id
pub const PAGES: &str = "pages";
/// What every document records as its terms of use
pub const LICENSE: &str = "No licence stated: text by the editors of サーモンランNW乱獲Wiki (nw.overfishing.wiki); private use only, credited";
/// Whom every document credits
pub const ATTRIBUTION: &str =
    "サーモンランNW乱獲Wiki (the Overfishing Wiki, nw.overfishing.wiki) editors";
/// Seconds between requests, when the caller gives none
pub const DEFAULT_DELAY_S: f32 = 3.0;
/// The search for (nearly) every page: words of Japanese and English text,
/// any of them. The search matches a page's name and source, so only a
/// page with none of them (an emptied one) is missed, and read alone.
pub const QUERY: &str = "の OR ー OR a OR e OR i OR o OR u";
/// The conversion of the pages into documents ([`to_text`], [`document`]),
/// raised when it changes so that the next run makes every document again
/// from the copies
pub const TEXT_FORMAT: u32 = 1;
/// Kana a page's text has at least to be kept: the wiki is Japanese, and
/// the spam its open editing gets is not
const MIN_KANA: usize = 20;
/// Characters a page's text has at least to be kept
const MIN_CHARS: usize = 40;
/// Pages of the wiki itself, never stored, with why
pub const SKIPPED: [(&str, &str); 14] = [
    ("menu", "the site's menu"),
    ("MenuBar", "the site's menu"),
    ("RightBar", "the site's side bar"),
    ("SideBar", "the site's side bar"),
    ("ウィジェット", "the site's notices"),
    ("整形のルール", "PukiWiki's formatting rules"),
    ("FormattingRules", "PukiWiki's formatting rules"),
    ("Help", "PukiWiki's help"),
    ("編集-練習用", "the editing sandbox"),
    ("SandBox", "the editing sandbox"),
    ("プライバシーポリシー", "the privacy policy"),
    ("当wikiについて", "about the wiki"),
    ("RecentDeleted", "the list of deleted pages"),
    (
        "他言語 用語辞典",
        "a table of names in other languages, which answers never cite",
    ),
];
/// Names listed per line of a run's notes
const NAMES_PER_LINE: usize = 8;

/// The wiki as its documents name it
pub fn site() -> Site {
    Site::new(SITE)
}

/// Whether a link is a page of the wiki
pub fn is_page(url: &str) -> bool {
    url.strip_prefix(SITE)
        .is_some_and(|rest| rest.starts_with('/') && rest.len() > 1)
}

/// The name of the wiki's page at `url`
pub fn page_name(url: &str) -> Option<String> {
    let path = url.strip_prefix(SITE)?.strip_prefix('/')?;
    let path = path.split(['#', '?']).next()?;
    crate::crawl::decode(path).filter(|n| !n.is_empty())
}

/// Why a page of the wiki itself is not stored
pub fn skipped(name: &str) -> Option<&'static str> {
    SKIPPED
        .iter()
        .find(|(n, _)| *n == name)
        .map(|(_, why)| *why)
}

/// Whether a page is one PukiWiki hides from its list (`:config`,
/// `:RenameLog`)
fn hidden(name: &str) -> bool {
    name.starts_with(':')
}

/// The term the glossary has under a page's name (`バクダン`, the
/// Steelhead)
pub fn term<'a>(g: &'a Glossary, name: &str) -> Option<&'a Term> {
    g.lookup(name)
}

/// A page's title: its name, then the official English and Chinese names
/// of the term the glossary has under it (`バクダン (Steelhead, 炸弹鱼)`)
pub fn title(name: &str, g: &Glossary) -> String {
    let others: Vec<&str> = term(g, name)
        .map(|t| {
            ["en", "zh"]
                .iter()
                .filter_map(|lang| t.name(lang))
                .filter(|n| *n != name)
                .collect()
        })
        .unwrap_or_default();
    if others.is_empty() {
        String::from(name)
    } else {
        alloc::format!("{name} ({})", others.join(", "))
    }
}

/// A page as a document; why not, for a page of the site itself, spam or a
/// page without text
pub fn document(page: &Page, g: &Glossary) -> core::result::Result<Document, String> {
    if let Some(why) = skipped(&page.name) {
        return Err(String::from(why));
    }
    if hidden(&page.name) {
        return Err(String::from("a page the wiki keeps out of its list"));
    }
    let text = to_text(&page.source);
    if text.chars().count() < MIN_CHARS {
        return Err(String::from("no text"));
    }
    let kana = text
        .chars()
        .filter(|&c| matches!(c as u32, 0x3040..=0x30ff))
        .count();
    if kana < MIN_KANA {
        return Err(String::from("not in Japanese (spam)"));
    }
    let url = site().page_url(&page.name);
    let mut doc = Document::new(SourceKind::Wiki, &url, title(&page.name, g), text);
    doc.url = Some(url);
    doc.language = Some(String::from("ja"));
    doc.license = Some(String::from(LICENSE));
    doc.attribution = Some(String::from(ATTRIBUTION));
    // The wiki keeps no revision numbers: the time of the page's last edit
    doc.revision = Some(page.updated.max(0) as u64);
    doc.game = Some(Game::S3);
    Ok(doc)
}

// ------------------------------------------------------------- the state

/// What is known of a page read before
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct PageState {
    /// When it was last edited, Unix seconds
    pub updated: i64,
    /// Hash of its source ([`content_hash`])
    pub hash: String,
    /// The stored document's title; empty when the page is not stored
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub title: String,
    /// Why it is not stored
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub skipped: Option<String>,
}

/// The state of the wiki's reading
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct State {
    /// The server's clock, Unix seconds, when the search of the last whole
    /// run started: the next run asks for the pages edited since (0: no
    /// run ended yet, so the next reads the whole wiki)
    #[serde(default)]
    pub since: i64,
    /// The [`TEXT_FORMAT`] of the documents stored
    #[serde(default)]
    pub format: u32,
    /// Every page read, by name
    #[serde(default)]
    pub pages: BTreeMap<String, PageState>,
}

impl State {
    fn path(dir: &Path) -> PathBuf {
        dir.join(STATE_FILE)
    }

    /// The state in `dir`, empty without one
    pub fn load(dir: &Path) -> State {
        std::fs::read(Self::path(dir))
            .ok()
            .and_then(|b| serde_json::from_slice(&b).ok())
            .unwrap_or_default()
    }

    fn save(&self, dir: &Path) -> Result<()> {
        crate::store::write_atomic(&Self::path(dir), &serde_json::to_vec_pretty(self)?)
    }
}

/// A page's copy as received, with when
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
struct Copy {
    #[serde(flatten)]
    page: Page,
    fetched_at: DateTime<Utc>,
}

/// The file of a page's copy
fn copy_path(dir: &Path, name: &str) -> PathBuf {
    dir.join(PAGES)
        .join(alloc::format!("{}.json", doc_id(&site().page_url(name))))
}

fn read_copy(dir: &Path, name: &str) -> Option<Copy> {
    let bytes = std::fs::read(copy_path(dir, name)).ok()?;
    serde_json::from_slice(&bytes).ok()
}

// ------------------------------------------------------------- a run

/// What to do
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Options {
    /// Read the page list only and tell what a run would read; store
    /// nothing
    pub dry_run: bool,
    /// Read the whole wiki and make every document again
    pub refresh: bool,
    /// Where to read the wiki from: its own address, or one serving the same
    /// pages. None is assumed: without it a run is refused
    pub site: String,
}

/// What a run did
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Summary {
    /// Pages in the page list
    pub listed: usize,
    /// Pages read
    pub read: usize,
    /// Requests to the wiki (the page list, searches, pages)
    pub requests: usize,
    /// Documents stored, new or changed
    pub stored: usize,
    /// Pages read whose documents were stored already as they are
    pub unchanged: usize,
    /// Documents made again from their copies (a new text format or title)
    pub rebuilt: usize,
    /// Pages not stored: the site's own, spam, without text
    pub skipped: usize,
    /// Documents removed: their page is gone or no longer kept
    pub removed: usize,
}

impl fmt::Display for Summary {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "{NAME}: {} pages listed, {} read in {} requests; {} documents stored, {} unchanged, {} made again from the copies, {} pages skipped, {} documents removed",
            self.listed,
            self.read,
            self.requests,
            self.stored,
            self.unchanged,
            self.rebuilt,
            self.skipped,
            self.removed
        )
    }
}

/// Notes names a few per line, after a label
fn note_names(sink: &mut dyn Sink, label: &str, names: &[&str]) {
    for (i, group) in names.chunks(NAMES_PER_LINE).enumerate() {
        let head = if i == 0 { label } else { "" };
        sink.note(&alloc::format!("{head} {}", group.join(" · ")));
    }
}

/// One run's work on the state and the store
struct Run<'a> {
    sink: &'a mut dyn Sink,
    meta: &'a Meta,
    glossary: Glossary,
    dir: PathBuf,
    state: State,
    refresh: bool,
    summary: Summary,
    /// Pages not stored this run, by why
    skipped: BTreeMap<String, Vec<String>>,
}

impl Run<'_> {
    /// A page read: its copy kept, its document stored when it is new or
    /// changed (or removed when the page is no longer kept)
    fn page(&mut self, page: &Page) -> Result<()> {
        let hash = content_hash(page.source.as_bytes());
        let known = self.state.pages.get(&page.name).cloned();
        let same_source = known.as_ref().is_some_and(|k| k.hash == hash);
        let path = copy_path(&self.dir, &page.name);
        if !same_source || !path.exists() {
            let copy = Copy {
                page: page.clone(),
                fetched_at: Utc::now(),
            };
            crate::store::write_atomic(&path, &serde_json::to_vec_pretty(&copy)?)?;
        }
        let url = site().page_url(&page.name);
        match document(page, &self.glossary) {
            Ok(doc) => {
                let current = same_source
                    && !self.refresh
                    && self.state.format == TEXT_FORMAT
                    && known.as_ref().is_some_and(|k| k.title == doc.title)
                    && self.sink.has(&url);
                let title = doc.title.clone();
                if current {
                    self.summary.unchanged += 1;
                } else {
                    ingest::add(self.sink, doc, self.meta)?;
                    self.summary.stored += 1;
                }
                self.state.pages.insert(
                    page.name.clone(),
                    PageState {
                        updated: page.updated,
                        hash,
                        title,
                        skipped: None,
                    },
                );
            }
            Err(why) => {
                if known.as_ref().is_some_and(|k| !k.title.is_empty())
                    && self.sink.delete(&doc_id(&url))?
                {
                    self.summary.removed += 1;
                }
                self.summary.skipped += 1;
                self.skipped
                    .entry(why.clone())
                    .or_default()
                    .push(page.name.clone());
                self.state.pages.insert(
                    page.name.clone(),
                    PageState {
                        updated: page.updated,
                        hash,
                        title: String::new(),
                        skipped: Some(why),
                    },
                );
            }
        }
        Ok(())
    }

    /// A page gone from the list: its document and copy removed
    fn gone(&mut self, name: &str) -> Result<()> {
        let url = site().page_url(name);
        if self.sink.delete(&doc_id(&url))? {
            self.summary.removed += 1;
        }
        let _ = std::fs::remove_file(copy_path(&self.dir, name));
        self.state.pages.remove(name);
        Ok(())
    }

    /// The stored pages not read this run whose documents are of an older
    /// format, whose title the glossary changed, or which the store lost:
    /// made again from their copies
    fn remake(&mut self, read: &BTreeSet<String>) -> Result<()> {
        let names: Vec<String> = self
            .state
            .pages
            .iter()
            .filter(|(name, p)| !read.contains(*name) && !p.title.is_empty())
            .filter(|(name, p)| {
                self.state.format < TEXT_FORMAT
                    || title(name, &self.glossary) != p.title
                    || !self.sink.has(&site().page_url(name))
            })
            .map(|(name, _)| name.clone())
            .collect();
        for name in names {
            ingest::check(self.sink)?;
            let Some(copy) = read_copy(&self.dir, &name) else {
                self.sink.note(&alloc::format!(
                    "no copy of {name}: the next whole run reads it"
                ));
                continue;
            };
            match document(&copy.page, &self.glossary) {
                Ok(mut doc) => {
                    doc.fetched_at = copy.fetched_at;
                    let title = doc.title.clone();
                    ingest::add(self.sink, doc, self.meta)?;
                    self.summary.rebuilt += 1;
                    if let Some(p) = self.state.pages.get_mut(&name) {
                        p.title = title;
                    }
                }
                Err(why) => {
                    let url = site().page_url(&name);
                    if self.sink.delete(&doc_id(&url))? {
                        self.summary.removed += 1;
                    }
                    if let Some(p) = self.state.pages.get_mut(&name) {
                        p.title = String::new();
                        p.skipped = Some(why);
                    }
                }
            }
        }
        Ok(())
    }
}

/// Reads the wiki into `<knowledge>/raw/overfishing/` and stores its pages
/// as documents through `sink` (see the module docs): the whole wiki the
/// first time or with `refresh`, else the pages edited since the last run.
/// A dry run reads the page list only and tells what a run would read.
pub fn ingest(
    sink: &mut dyn Sink,
    knowledge: &Path,
    fetcher: &mut Fetcher,
    options: &Options,
    meta: &Meta,
) -> Result<Summary> {
    let address = options.site.trim();
    anyhow::ensure!(
        !address.is_empty(),
        "no address to read {NAME} from: give one (the CLI's --site, the lab's [cuttlefish] overfishing_site)"
    );
    let site = Site::new(address);
    let dir = knowledge.join("raw").join(RAW);
    let state = State::load(&dir);
    let refresh = options.refresh || meta.refresh;
    sink.note(&alloc::format!(
        "{NAME}, read from {}: the Japanese wiki of Salmon Run Next Wave overfishing, through its own search, one request every {:.0} s or more; {LICENSE}",
        site.origin,
        fetcher.pace(&site.origin).map_or(DEFAULT_DELAY_S, |d| d.as_secs_f32())
    ));
    let listed = site.list(fetcher)?;
    let summary = Summary {
        listed: listed.len(),
        requests: 1,
        ..Summary::default()
    };
    let names: BTreeSet<&str> = listed.iter().map(|l| l.name.as_str()).collect();
    let whole = refresh || state.since == 0;
    let new: Vec<&str> = listed
        .iter()
        .map(|l| l.name.as_str())
        .filter(|n| !state.pages.contains_key(*n))
        .collect();
    let gone: Vec<String> = state
        .pages
        .keys()
        .filter(|n| !hidden(n) && !names.contains(n.as_str()))
        .cloned()
        .collect();
    if options.dry_run {
        dry_run(sink, &state, &listed, &new, &gone, whole);
        return Ok(summary);
    }
    let glossary = crate::store::Store::load_glossary(knowledge).unwrap_or_else(|e| {
        log::warn!("the glossary: {e:#}; titles name only the pages");
        Glossary::seed()
    });
    let mut run = Run {
        sink,
        meta,
        glossary,
        dir,
        state,
        refresh,
        summary,
        skipped: BTreeMap::new(),
    };
    let result = read_and_store(&mut run, fetcher, &site, &listed, whole, &gone);
    // What was read is kept even when the run stopped; the time to ask
    // from moves on only with a whole run
    let saved = run.state.save(&run.dir);
    let summary = run.summary.clone();
    for (why, names) in &run.skipped {
        let names: Vec<&str> = names.iter().map(String::as_str).collect();
        note_names(run.sink, &alloc::format!("not stored ({why}):"), &names);
    }
    result?;
    saved?;
    Ok(summary)
}

/// A dry run's notes: the list against what was read before, and what a
/// run would read
fn dry_run(
    sink: &mut dyn Sink,
    state: &State,
    listed: &[Listed],
    new: &[&str],
    gone: &[String],
    whole: bool,
) {
    let new_kept: Vec<&str> = new
        .iter()
        .copied()
        .filter(|n| skipped(n).is_none())
        .collect();
    if state.pages.is_empty() {
        sink.note(&alloc::format!(
            "{} pages listed; none read yet",
            listed.len()
        ));
    } else {
        sink.note(&alloc::format!(
            "{} pages listed, {} new since the last run, {} gone",
            listed.len(),
            new_kept.len(),
            gone.len()
        ));
        note_names(sink, "new:", &new_kept);
        let gone: Vec<&str> = gone.iter().map(String::as_str).collect();
        note_names(sink, "gone:", &gone);
    }
    if whole {
        sink.note("a run reads the whole wiki: two searches of 100 pages each, then the pages they miss one by one; nothing stored");
        return;
    }
    // The list rounds each page's age down, so this is about
    let since = DateTime::from_timestamp(state.since, 0).unwrap_or_default();
    let since_s = (Utc::now() - since).num_seconds().max(0) as u64;
    let edited: Vec<&str> = listed
        .iter()
        .filter(|l| l.age.is_some_and(|a| a.as_secs() < since_s))
        .map(|l| l.name.as_str())
        .collect();
    note_names(
        sink,
        &alloc::format!(
            "edited since the last run ({}), by the list's ages:",
            since.format("%Y-%m-%d %H:%M UTC")
        ),
        &edited,
    );
    sink.note("a run asks for the pages edited since in one request, and for each new page it misses in one more; nothing stored");
}

/// The run itself: the pages read, stored, removed and made again
fn read_and_store(
    run: &mut Run,
    fetcher: &mut Fetcher,
    site: &Site,
    listed: &[Listed],
    whole: bool,
    gone: &[String],
) -> Result<()> {
    let found = if whole {
        site.sweep(fetcher, QUERY)?
    } else {
        site.changed_since(fetcher, QUERY, run.state.since)?
    };
    run.summary.requests += found.requests;
    let mut pages: Vec<Page> = found
        .pages
        .into_iter()
        .filter(|p| !hidden(&p.name))
        .collect();
    // The pages the list names that the search missed: every one in a
    // whole run, the new ones otherwise (those of the site itself are known
    // without reading them)
    let missed: Vec<&str> = listed
        .iter()
        .map(|l| l.name.as_str())
        .filter(|n| !pages.iter().any(|p| p.name == *n))
        .filter(|n| whole || !run.state.pages.contains_key(*n))
        .collect();
    for name in missed {
        ingest::check(run.sink)?;
        if let Some(why) = skipped(name) {
            // The site's own page is known without reading it
            run.summary.skipped += 1;
            run.skipped
                .entry(String::from(why))
                .or_default()
                .push(String::from(name));
            run.state.pages.insert(
                String::from(name),
                PageState {
                    skipped: Some(String::from(why)),
                    ..PageState::default()
                },
            );
            continue;
        }
        run.summary.requests += 1;
        match site.page(fetcher, name)? {
            Some(page) => pages.push(page),
            None => run.sink.note(&alloc::format!(
                "{name}: listed, but the search does not find it"
            )),
        }
    }
    run.summary.read = pages.len();
    if whole {
        run.sink.note(&alloc::format!("{} pages read", pages.len()));
    } else if pages.is_empty() {
        run.sink.note("no page edited since the last run");
    } else {
        let names: Vec<&str> = pages.iter().map(|p| p.name.as_str()).collect();
        note_names(run.sink, "edited since the last run:", &names);
    }
    let total = pages.len();
    for (i, page) in pages.iter().enumerate() {
        ingest::check(run.sink)?;
        run.sink.progress(i, total);
        run.page(page)?;
    }
    for name in gone {
        ingest::check(run.sink)?;
        run.gone(name)?;
    }
    if !gone.is_empty() {
        let names: Vec<&str> = gone.iter().map(String::as_str).collect();
        note_names(run.sink, "gone from the wiki:", &names);
    }
    let read: BTreeSet<String> = pages.into_iter().map(|p| p.name).collect();
    run.remake(&read)?;
    run.state.format = TEXT_FORMAT;
    if found.started > 0 {
        run.state.since = found.started;
    }
    Ok(())
}

/// The term a stored page of the wiki is about: the one the glossary has
/// under the page's name
pub fn term_of_url<'a>(g: &'a Glossary, url: &str) -> Option<&'a Term> {
    term(g, &page_name(url)?)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::crawl::{Fetched, Http, encode};
    use alloc::rc::Rc;
    use core::cell::RefCell;
    use core::time::Duration;
    use serde_json::{Value, json};

    /// A page of the fake wiki: name, edit time, source
    type FakePage = (String, i64, String);

    /// A fake of the wiki: the page list and the search plugin over its
    /// pages, every request recorded
    struct Fake {
        pages: Rc<RefCell<Vec<FakePage>>>,
        seen: Rc<RefCell<Vec<String>>>,
        /// The server's clock
        now: Rc<RefCell<i64>>,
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
            let answer = |status: u16, body: String| Fetched {
                status,
                content_type: String::from("text/html"),
                file_name: None,
                etag: None,
                final_url: String::from(url),
                body: body.into_bytes(),
            };
            if url.ends_with("/robots.txt") {
                return Ok(answer(403, String::new()));
            }
            let pages = self.pages.borrow();
            if url.ends_with("?cmd=list") {
                let items: String = pages
                    .iter()
                    .filter(|(n, _, _)| !n.starts_with(':'))
                    .map(|(n, _, _)| {
                        alloc::format!(
                            "<li><a href=\"/{}\">{n}</a> <small>(3d)</small></li>",
                            encode(n)
                        )
                    })
                    .collect();
                return Ok(answer(
                    200,
                    alloc::format!("<div id=\"body\"><ul>{items}</ul></div>"),
                ));
            }
            let q = param(url, "q").unwrap_or_default();
            let words: Vec<&str> = q.split(" OR ").collect();
            let base = param(url, "base").unwrap_or_default();
            let since: i64 = param(url, "modified_since")
                .and_then(|s| s.parse().ok())
                .unwrap_or(0);
            let start: usize = param(url, "start")
                .and_then(|s| s.parse().ok())
                .unwrap_or(0);
            let scanned: Vec<&FakePage> = pages
                .iter()
                .filter(|(n, t, _)| n.starts_with(base.as_str()) && *t >= since)
                .collect();
            // 3 pages a request, as the real one reads 100
            let end = if since > 0 {
                scanned.len()
            } else {
                (start + 3).min(scanned.len())
            };
            let results: Vec<Value> = scanned[start.min(end)..end]
                .iter()
                .filter(|(n, _, s)| words.iter().any(|w| n.contains(w) || s.contains(w)))
                .map(|(n, t, s)| json!({"name": n, "updated_time": t, "body": s}))
                .collect();
            let v = json!({
                "page_count": scanned.len(),
                "search_done": end >= scanned.len(),
                "next_start_index": end,
                "search_start_time": *self.now.borrow(),
                "results": results,
            });
            Ok(answer(200, v.to_string()))
        }

        fn sleep(&mut self, _: Duration) {}
    }

    /// Keeps documents in memory
    #[derive(Default)]
    struct Memory {
        docs: BTreeMap<String, Document>,
        added: Vec<String>,
        deleted: Vec<String>,
        notes: Vec<String>,
    }

    impl Sink for Memory {
        fn has(&self, key: &str) -> bool {
            self.docs.contains_key(&doc_id(key))
        }
        fn add(&mut self, doc: &Document) -> Result<usize> {
            self.added.push(doc.title.clone());
            self.docs.insert(doc.id.clone(), doc.clone());
            Ok(1)
        }
        fn delete(&mut self, id: &str) -> Result<bool> {
            self.deleted.push(String::from(id));
            Ok(self.docs.remove(id).is_some())
        }
        fn raw_dir(&self, kind: &str) -> PathBuf {
            PathBuf::from(kind)
        }
        fn note(&mut self, line: &str) {
            self.notes.push(String::from(line));
        }
    }

    /// Made-up pages of the fake wiki, Japanese enough to be kept
    const STEELHEAD: &str = "#author(\"2024-01-13T22:33:15+00:00\",\"\",\"\")\n#contents()\n\
        *基本の話 [#kd69674b]\nこれはテストのためにつくった文で、かながじゅうぶんにふくまれています。\n\
        **つぎの見出し [#o89a6c1c]\nふたつめの見出しのしたにも、みじかいテストの文をおきます。";
    const HOST: &str = "*ホストのページ [#u3454e1b]\nこのページもテストのためのもので、ことばはランダムにえらばれています。\n\
        %%古い話は消える%%あたらしい話はここにのこります。";

    /// Where the tests read the fake wiki from
    const READ_FROM: &str = "https://wiki.example";

    /// A run's options, reading from the stand-in address
    fn options() -> Options {
        Options {
            site: String::from(READ_FROM),
            ..Options::default()
        }
    }

    fn page(name: &str, t: i64, source: &str) -> FakePage {
        (String::from(name), t, String::from(source))
    }

    /// The fake wiki, its pages, the requests it saw and its clock shared
    /// with the test
    fn fake() -> Fake {
        Fake {
            pages: Rc::new(RefCell::new(alloc::vec![
                page("バクダン", 100, STEELHEAD),
                page("ホスト", 200, HOST),
                page("menu", 300, "-[[バクダン]]\n-[[ホスト]]"),
                page(
                    "Cheap Deals Online",
                    400,
                    "Buy cheap deals online today, the best offers in town and many more for you."
                ),
                // An emptied page, with none of the search's words
                page("慣性キャンセル", 500, "[[トップ]]"),
                page(":RenameLog", 600, "renamed things"),
            ])),
            seen: Rc::new(RefCell::new(Vec::new())),
            now: Rc::new(RefCell::new(1000)),
        }
    }

    fn knowledge(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(alloc::format!(
            "cuttlefish-overfishing-{name}-{}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn titles_name_the_terms_in_english_and_chinese() {
        let g = Glossary::seed();
        assert_eq!(title("バクダン", &g), "バクダン (Steelhead, 炸弹鱼)");
        assert_eq!(title("ホスト", &g), "ホスト");
        assert!(is_page(
            "https://nw.overfishing.wiki/%E3%83%9B%E3%82%B9%E3%83%88"
        ));
        assert!(!is_page("https://nw.overfishing.wiki/"));
        assert_eq!(
            page_name("https://nw.overfishing.wiki/Extra%20Wave#a1").as_deref(),
            Some("Extra Wave")
        );
        let url = site().page_url("バクダン");
        assert_eq!(
            term_of_url(&g, &url).map(|t| t.id.as_str()),
            Some("steelhead")
        );
    }

    #[test]
    fn documents_credit_the_wiki_and_skip_what_is_not_its_knowledge() {
        let g = Glossary::seed();
        let doc = document(
            &Page {
                name: String::from("バクダン"),
                updated: 1705185195,
                source: String::from(STEELHEAD),
            },
            &g,
        )
        .unwrap();
        assert_eq!(doc.source, SourceKind::Wiki);
        assert_eq!(
            doc.url.as_deref(),
            Some("https://nw.overfishing.wiki/%E3%83%90%E3%82%AF%E3%83%80%E3%83%B3")
        );
        assert_eq!(doc.license.as_deref(), Some(LICENSE));
        assert!(doc.attribution.as_deref().unwrap().contains(NAME));
        assert_eq!(doc.language.as_deref(), Some("ja"));
        assert_eq!((doc.revision, doc.game), (Some(1705185195), Some(Game::S3)));
        assert!(
            doc.text.starts_with("# 基本の話\n\nこれはテスト"),
            "{}",
            doc.text
        );
        assert!(doc.text.contains("## つぎの見出し"));
        let not = |name: &str, source: &str| {
            document(
                &Page {
                    name: String::from(name),
                    updated: 0,
                    source: String::from(source),
                },
                &g,
            )
            .unwrap_err()
        };
        assert_eq!(not("menu", "-[[バクダン]]"), "the site's menu");
        assert_eq!(
            not(
                "Deals",
                "Buy cheap deals online today, the best offers in town."
            ),
            "not in Japanese (spam)"
        );
        assert_eq!(not("慣性キャンセル", "[[トップページ]]"), "no text");
    }

    #[test]
    fn a_first_run_reads_the_whole_wiki_and_later_ones_what_changed() {
        let fake = fake();
        let (pages, seen, now) = (
            Rc::clone(&fake.pages),
            Rc::clone(&fake.seen),
            Rc::clone(&fake.now),
        );
        let root = knowledge("runs");
        let mut fetcher = Fetcher::with_http(Box::new(fake), Duration::ZERO);
        let mut sink = Memory::default();
        let options = options();
        let meta = Meta::default();

        let s = ingest(&mut sink, &root, &mut fetcher, &options, &meta).unwrap();
        // The list, two searches of three pages, then the emptied page the
        // search missed
        assert_eq!((s.listed, s.requests, s.read), (5, 4, 5), "{s}");
        assert_eq!((s.stored, s.skipped), (2, 3), "{s}");
        assert_eq!(sink.added, ["バクダン (Steelhead, 炸弹鱼)", "ホスト"]);
        let host = &sink.docs[&doc_id(&site().page_url("ホスト"))];
        assert!(host.text.contains("ランダムにえらばれ"));
        // Read from the address given, named by the wiki's own
        assert!(seen.borrow().iter().all(|u| u.starts_with(READ_FROM)));
        assert!(host.url.as_deref().unwrap().starts_with(SITE));
        assert!(!host.text.contains("古い話"), "struck-out text is dropped");
        assert!(seen.borrow().iter().any(|u| u.contains("&base=")));
        let state = State::load(&root.join("raw").join(RAW));
        assert_eq!((state.since, state.format), (1000, TEXT_FORMAT));
        assert_eq!(
            state.pages["menu"].skipped.as_deref(),
            Some("the site's menu")
        );
        assert!(copy_path(&root.join("raw").join(RAW), "ホスト").is_file());
        assert!(!state.pages.contains_key(":RenameLog"));

        // Nothing changed: the list and one search for what was edited
        let before = seen.borrow().len();
        let s = ingest(&mut sink, &root, &mut fetcher, &options, &meta).unwrap();
        assert_eq!((s.requests, s.read, s.stored), (2, 0, 0), "{s}");
        assert!(
            seen.borrow()[before..]
                .iter()
                .any(|u| u.ends_with("&modified_since=1000"))
        );

        // A page edited, one new, one gone
        *now.borrow_mut() = 2000;
        {
            let mut pages = pages.borrow_mut();
            pages.retain(|p| p.0 != "バクダン");
            pages[0] = page("ホスト", 1500, &HOST.replace("ランダム", "無作為"));
            pages.push(page(
                "霧",
                1600,
                "*霧 [#a]\n霧のページのテストの文で、かながにじゅうじよりおおくなるようにかいています。",
            ));
        }
        let s = ingest(&mut sink, &root, &mut fetcher, &options, &meta).unwrap();
        assert_eq!((s.read, s.stored, s.removed), (2, 2, 1), "{s}");
        assert!(
            sink.docs[&doc_id(&site().page_url("ホスト"))]
                .text
                .contains("無作為")
        );
        assert!(sink.docs.contains_key(&doc_id(&site().page_url("霧"))));
        assert!(
            !sink
                .docs
                .contains_key(&doc_id(&site().page_url("バクダン")))
        );
        let state = State::load(&root.join("raw").join(RAW));
        assert_eq!(state.since, 2000);
        assert!(!state.pages.contains_key("バクダン"));

        // A dry run reads the list only
        let before = seen.borrow().len();
        let dry = Options {
            dry_run: true,
            ..options.clone()
        };
        ingest(&mut sink, &root, &mut fetcher, &dry, &meta).unwrap();
        assert_eq!(seen.borrow().len(), before + 1);
        std::fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn a_run_without_an_address_to_read_from_is_refused() {
        let fake = fake();
        let seen = Rc::clone(&fake.seen);
        let root = knowledge("nowhere");
        let mut fetcher = Fetcher::with_http(Box::new(fake), Duration::ZERO);
        let mut sink = Memory::default();
        let error = ingest(
            &mut sink,
            &root,
            &mut fetcher,
            &Options::default(),
            &Meta::default(),
        )
        .unwrap_err();
        assert!(
            format!("{error:#}").contains("overfishing_site"),
            "{error:#}"
        );
        assert!(seen.borrow().is_empty());
        std::fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn an_older_text_format_is_made_again_from_the_copies() {
        let fake = fake();
        let seen = Rc::clone(&fake.seen);
        let root = knowledge("format");
        let mut fetcher = Fetcher::with_http(Box::new(fake), Duration::ZERO);
        let mut sink = Memory::default();
        ingest(&mut sink, &root, &mut fetcher, &options(), &Meta::default()).unwrap();
        let dir = root.join("raw").join(RAW);
        let mut state = State::load(&dir);
        state.format = 0;
        state.save(&dir).unwrap();
        sink.added.clear();
        let before = seen.borrow().len();
        let s = ingest(&mut sink, &root, &mut fetcher, &options(), &Meta::default()).unwrap();
        assert_eq!((s.rebuilt, s.requests), (2, 2), "{s}");
        assert_eq!(seen.borrow().len(), before + 2);
        assert_eq!(sink.added.len(), 2);
        assert_eq!(State::load(&dir).format, TEXT_FORMAT);
        // A document the store lost comes back from its copy too
        sink.docs.remove(&doc_id(&site().page_url("ホスト")));
        let s = ingest(&mut sink, &root, &mut fetcher, &options(), &Meta::default()).unwrap();
        assert_eq!(s.rebuilt, 1, "{s}");
        assert!(sink.docs.contains_key(&doc_id(&site().page_url("ホスト"))));
        std::fs::remove_dir_all(&root).unwrap();
    }
}
