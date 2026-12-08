//! Knowledge view of the Cuttlefish app: the `cuttlefish` crate's store
//!
//! The store (documents, chunk index, glossary) and the E5 embedder load
//! once, on the first request that needs them, and serve everything that
//! follows: searches, imports and the chat's knowledge (the chat lives in
//! the reviews, see [`crate::cuttlefish`]; this view manages the store). On
//! the Claude CLI the chat, the deep eval and an eval question asked again
//! let the model look the store up itself: the lab serves the knowledge
//! tools (`cuttlefish::tools`, a session per answer over the loaded store,
//! with the corpus and the sessions' markers kept in a
//! `cuttlefish::tools::Library`) on a socket for the length of the answer,
//! and the CLI starts this binary as `grizzco-lab mcp --socket`, their MCP
//! server; on the API they take the one-shot path.
//! The model client is made per request on the backend `[cuttlefish]
//! backend` names (`cuttlefish::llm::Backend`): the API with the key from
//! `ANTHROPIC_API_KEY`, the only place the key is read from, or the
//! logged-in Claude Code CLI on the user's subscription. The key is never
//! shown or logged; the page only learns which backend answers, if any.
//! Searching, the glossary and imports work without one.
//!
//! Imports run one at a time on a thread of their own, with a log the page
//! polls; web pages go through the crate's polite crawler (robots.txt, one
//! request per site every few seconds), and so do whole wiki topics and
//! sites (`cuttlefish::wiki`: a dry run counts what is in scope first; a
//! re-run fetches only what changed). The inbox (`<knowledge>/inbox/`,
//! see `cuttlefish::inbox`) takes files dropped there by hand or uploaded
//! from the page, and its import sorts them into documents, glossary terms
//! and the asset catalogue, with a report.
//!
//! Endpoints under `/api/cuttlefish/knowledge/`:
//!
//! - `GET stats`: documents per source kind, chunks, glossary, digest,
//!   embedder, the model backend (`api`, `claude-cli` or null) and whether
//!   `DISCORD_BOT_TOKEN` is set
//! - `GET model`: the model's name and backend, without loading the store
//!   (the chat asks before its first message)
//! - `GET overview`: what the store holds (documents by source and format,
//!   glossary terms by language, name tables, assets by folder), the inbox,
//!   the last import reports, and the old data folder once moved aside
//!   (`cuttlefish::store::migrate`); read from the files, without the model
//! - `GET search?q=&k=`: the `k` best chunks with their sources and scores
//! - `GET documents`: every document's metadata (no text)
//! - `POST delete` with `{"ids": [...]}`: deletes documents and their
//!   chunks
//! - `GET glossary?q=`: the term named `q`, or the terms mentioned in it
//!   (the Translate view shows a bare term's entry from it at once);
//!   `GET terms?q=`: terms with a name matching `q` (loosely, ignoring
//!   case, spaces and punctuation: `cuttlefish::glossary::Glossary::search`),
//!   for picking one as you type
//! - `GET slang`: the user glossary (`<knowledge>/glossary-user.toml`, see
//!   `cuttlefish::slang`): the aliases taught and suggested, newest first,
//!   with their terms' names, the new terms, the old aliases that could
//!   move to a new term (`moves`), how many suggestions wait and the
//!   auto-apply default; `POST slang/add` with `{"term", "text", "lang",
//!   "note"}` teaches an alias, `slang/edit` with `{"id", "term"?,
//!   "text"?, "lang"?, "note"?, "status"?}` changes one (approving or
//!   rejecting a suggestion sets its status), `slang/term` with `{"id",
//!   "status"}` approves or rejects a new term with its aliases,
//!   `slang/undo` with `{"id"}` rejects an alias or new term that was
//!   approved (auto-applied), `slang/move` with `{"id"}` or `{"all":
//!   true}` moves old aliases to their new terms, `slang/delete` with
//!   `{"id"}` removes an alias or a new term. `POST slang/suggest` with
//!   `{"dry_run", "all"?, "max_batches"?, "batch_chars"?, "sources"?,
//!   "language"?, "parallel"?, "auto_apply"?, "threshold"?}` tells what a
//!   run would read (documents, characters, batches) or starts one as a
//!   job: the model (the translator's client) reads community documents
//!   (with `all`, everything not read yet), a few batches at once, and
//!   proposes aliases and new terms; with auto-apply (`[cuttlefish]
//!   slang_auto_apply`, on by default) the sure ones are approved at once,
//!   the rest waits as pending. `POST slang/term-edit` with `{"id",
//!   "name"?, "kind"?, "definition"?, "relation"?: {"kind", "term"} | null}`
//!   edits a term (`cuttlefish::slang::UserGlossary::edit_term`): a new
//!   term of the user file in place, a term of the generated glossary as
//!   an override kept in the user file (`overrides` in `GET slang`);
//!   `slang/term-reset` with `{"id"}` drops such an override
//! - `GET notes`: the expert notes (`<knowledge>/notes/<id>.md`, see
//!   `cuttlefish::notes`), newest first; `GET note?id=` one; `POST
//!   notes/save` with `{"id"?, "question", "body", "tags"?, "terms"?,
//!   "era"?, "version"?, "question_id"?, "from"?, "eval"?: {"file", "id"}}`
//!   writes one (a new id from the date and the question when none),
//!   indexes it at once and, with `eval`, marks the answer it corrects
//!   wrong with its id ([`Knowledge::save_note`]: the note is kept once its
//!   file is written, a later step failing only warns); `POST
//!   notes/delete` with `{"id"}` removes it and its document. While a job
//!   of the lab holds the store's lock, notes are written through the same
//!   loaded store instead of waiting for it
//! - `GET questions`: the deep question bank (`cuttlefish::questions`),
//!   each question with the note that answers it as `reference`
//! - `POST eval/deep` with `{"lang"?, "parallel"?, "max"?, "only"?}` starts
//!   the deep eval as a job (`cuttlefish::deep_eval`: the bank's questions
//!   that need no video through the chat's backend, a few at a time, into
//!   `<knowledge>/eval/deep-<date>.jsonl`, each answer with the backend and
//!   model that gave it); only the player starts it. `GET eval` lists the
//!   eval files, `GET eval?file=` one file's entries; `POST eval/mark` with
//!   `{"file", "id", "verdict": "good" | "wrong" | null, "again"?, "note"?}`
//!   records the player's verdict on the first answer or the one asked
//!   again at index `again`, and the note made from the entry; `POST
//!   eval/ask` with `{"file", "id"}` asks that question again over the
//!   store as it is now (the notes written since first) and keeps the
//!   answer beside the first
//! - `GET assets?q=&folder=`: images and icons of the catalogue, with the
//!   names of their glossary terms; `GET thumb?id=` one's thumbnail
//! - `GET inbox`: files waiting in the inbox; `POST upload?path=` with the
//!   file as the body writes one there (at most [`MAX_UPLOAD`] bytes)
//! - `GET reports`, `GET report?id=`: inbox import reports
//! - `POST ingest` with an [`IngestRequest`] starts an import (`409` while
//!   a job runs); `GET jobs` lists this run's jobs (imports and slang
//!   suggestion runs); `POST cancel` stops the current one after its
//!   document or batch
//!
//! [`Knowledge::translate`] serves the Cuttlefish app's Translate view (`POST
//! /api/cuttlefish/translate`, see [`crate::cuttlefish`], which keeps the
//! history): the glossary terms a text uses, and the model's translation
//! when a backend is there.

use super::answers::Answers;
use super::kept::{self, Kept};
use crate::inspect::objects::write_atomic;
use alloc::collections::{BTreeMap, BTreeSet};
use alloc::sync::Arc;
use anyhow::{Context, Result, bail, ensure};
use core::sync::atomic::{AtomicBool, Ordering};
use core::time::Duration;
use cuttlefish::assets::{self, Catalogue};
use cuttlefish::crawl::Fetcher;
use cuttlefish::discord::Bot;
use cuttlefish::doc::{Document, SourceKind};
use cuttlefish::embed::E5Embedder;
use cuttlefish::glossary::AliasStatus;
use cuttlefish::glossary::{Glossary, Term};
use cuttlefish::google::{self, GoogleFile};
use cuttlefish::index::FlatIndex;
use cuttlefish::ingest::{self, Meta, Web};
use cuttlefish::llm::{Client, Settings};
use cuttlefish::notes::{self, Note};
use cuttlefish::review::{self, ChatReply, ChatRequest, Frame, KeyMoment, VideoContext};
use cuttlefish::slang::{self, AliasEdit, SuggestOptions, TermEdit, UserGlossary};
use cuttlefish::store::{self, Store};
use cuttlefish::tools::{Library, Session};
use cuttlefish::{deep_eval, inbox, leanny, lock, overfishing, questions, tables, usage, wiki};
use futures_util::StreamExt;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::HashMap;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, RwLock};
use std::time::{Instant, SystemTime};
use warp::filters::BoxedFilter;
use warp::http::{Response, StatusCode};
use warp::hyper::body::Buf;
use warp::{Filter, Stream};

/// Knowledge excerpts retrieved per question
const K: usize = 8;

/// Most search results
const MAX_K: usize = 50;

/// Log lines kept per import
const LOG_LINES: usize = 200;

/// Imported documents between two writes of the index (each write
/// replaces the whole index in a synced folder)
const SAVE_EVERY: usize = 50;

/// Largest file uploaded into the inbox from the page
pub const MAX_UPLOAD: u64 = 4 << 30;

/// Most assets listed at once
const MAX_ASSETS: usize = 300;

/// Import reports listed in the overview
const REPORTS_SHOWN: usize = 5;

/// Longest text translated at once
const MAX_TRANSLATED: usize = 4000;

/// Most terms a search as you type answers with
const MAX_TERMS_FOUND: usize = 12;

/// The glossary in the local cache ([`Glossaries`])
const GLOSSARY_FILE: &str = "glossary.json";

/// The Knowledge view's panels in the local cache ([`Panels`])
const PANELS_FILE: &str = "knowledge-panels.json";

/// How long the panels are answered as they are before they are made
/// again, on the next request
const PANELS_FRESH: Duration = Duration::from_secs(10);

/// The panels, as their endpoints name them
const PANELS: [&str; 4] = ["stats", "documents", "overview", "inbox"];

/// The glossary of the knowledge folder as every view reads it (the
/// Translate view, the Knowledge view's overview and assets, the slang
/// panel, the Studio's weapons and specials), kept ([`Kept`]): the folder's
/// own `glossary.toml` (or the seed) with the name tables of `terms/`
/// merged in and the user's `glossary-user.toml` applied, as
/// `Store::load_glossary` makes it, with that user glossary and the tables
/// merged. Building it takes a good part of a second, and more on a cold
/// mount; it is made again on a thread when the sizes or times of those
/// files change ([`glossary_files`]), and at once after the lab's own
/// changes to them.
#[derive(Serialize, Deserialize)]
pub struct Glossaries {
    pub glossary: Glossary,
    /// The user glossary it applies
    pub user: UserGlossary,
    /// The name tables merged in, as the overview lists them
    pub tables: Vec<TableInfo>,
}

/// A name table of the glossary, without its terms
#[derive(Serialize, Deserialize)]
pub struct TableInfo {
    /// The file, or the family of files
    pub source: String,
    /// Terms kept
    pub terms: usize,
    /// Languages of the kept terms
    pub languages: Vec<String>,
    /// Files read
    pub files: usize,
    /// What was kept and why, in words
    pub note: String,
}

/// The files the glossary is made from: `glossary.toml`, the user's
/// `glossary-user.toml` and every name table in `terms/`
pub fn glossary_files(root: &Path) -> Vec<PathBuf> {
    let mut files = vec![root.join("glossary.toml"), root.join(slang::FILE)];
    files.extend(kept::files_in(&tables::dir(root)));
    files
}

/// The glossary of the knowledge folder `root`, made from its files as
/// `Store::load_glossary` makes it, keeping the user glossary and the
/// tables' summaries
fn make_glossaries(root: &Path) -> Result<Glossaries> {
    let tables = tables::load_all(root);
    let mut glossary = Store::own_glossary(root)?;
    for table in &tables {
        glossary.merge(&table.terms);
    }
    let user = UserGlossary::load(root)?;
    user.apply(&mut glossary);
    let tables = tables
        .iter()
        .map(|t| TableInfo {
            source: t.source.clone(),
            terms: t.terms.len(),
            languages: t.languages.clone(),
            files: t.files.len(),
            note: t.note.clone(),
        })
        .collect();
    Ok(Glossaries {
        glossary,
        user,
        tables,
    })
}

/// The Knowledge view's panels that read many files of the knowledge
/// folder: `GET stats` and `documents` (every stored document, and the
/// index's chunks: the loaded store's, else its files, so the view never
/// loads the embedding model), `overview` (the documents, the glossary, the
/// inbox) and `inbox` (every file in it). They are made together on a
/// thread and kept in memory and in the local cache ([`PANELS_FILE`]), so
/// a request answers at once: with `refreshing` while a thread makes them
/// again (when asked for more than [`PANELS_FRESH`] after they were made,
/// or after the lab changed the folder, [`Knowledge::changed`]), and with
/// `202` while none was ever made on this machine, which the page asks
/// again. No request waits for the folder, which may be a network mount,
/// so the view never holds the browser's six connections to the lab.
struct Panels {
    /// The copy in the local cache
    file: PathBuf,
    state: Mutex<PanelsState>,
}

/// The index's chunks, for the panels: how many each document has, and the
/// embedder their vectors came from
#[derive(Default)]
struct Chunks {
    embedder: String,
    by_document: HashMap<String, usize>,
}

#[derive(Default)]
struct PanelsState {
    /// The local copy was read (on the first request)
    opened: bool,
    /// Each panel's answer as made last, or why it could not be made
    answers: BTreeMap<String, Result<Value, String>>,
    /// A thread makes the panels now
    running: bool,
    /// The panels it has not made yet
    making: BTreeSet<&'static str>,
    /// When the panels were made last, and the count of the lab's changes
    /// they saw
    made: Option<(Instant, u64)>,
    /// The lab's changes to the knowledge folder so far ([`Knowledge::changed`])
    changes: u64,
}

/// A translation: what the glossary knows of the text, and the model's part
/// when a backend is there
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Translation {
    /// The text as given
    pub text: String,
    /// Language code translated into (`en`, `zh`, `ja`, ...)
    pub target: String,
    /// The text is one glossary term (or one of its names)
    pub term: bool,
    /// That term, or the terms the text mentions, in order of mention
    pub terms: Vec<Term>,
    /// The translation: a bare term's name in `target` from the glossary,
    /// else the model's; none without a model backend
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub translation: Option<String>,
    /// For a bare term, the model's explanation: what it means and when a
    /// player says it
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub explanation: Option<String>,
    /// The model was needed and no backend is there (no
    /// `ANTHROPIC_API_KEY`, no logged-in Claude Code CLI)
    pub needs_key: bool,
}

/// Translates `text` into `target` over `glossary`, with the model when a
/// `client` is given. A bare term is answered from the glossary alone (its
/// name in `target`), the model adding an explanation; a sentence gets the
/// terms it mentions and the model's translation.
fn translate_with(
    glossary: &Glossary,
    client: Option<&Client>,
    text: &str,
    target: &str,
) -> Result<Translation> {
    let text = text.trim();
    ensure!(!text.is_empty(), "type something to translate");
    ensure!(
        text.chars().count() <= MAX_TRANSLATED,
        "the text is too long: at most {MAX_TRANSLATED} characters at once"
    );
    let target = target.trim();
    ensure!(
        !target.is_empty()
            && target.len() <= 8
            && target
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || c == '-'),
        "bad target language {target:?}"
    );
    let lang_key = target.split('-').next().unwrap_or(target);
    let mut out = Translation {
        text: text.to_string(),
        target: target.to_string(),
        term: false,
        terms: Vec::new(),
        translation: None,
        explanation: None,
        needs_key: false,
    };
    if let Some(term) = glossary.lookup(text) {
        out.term = true;
        out.terms.push(term.clone());
        out.translation = term.name(lang_key).map(String::from);
        match client {
            Some(client) => {
                out.explanation = Some(review::explain(client, glossary, text, target)?);
                if out.translation.is_none() {
                    out.translation = Some(review::translate(client, glossary, text, target)?);
                }
            }
            None => out.needs_key = true,
        }
        return Ok(out);
    }
    out.terms = glossary.find_in(text).into_iter().cloned().collect();
    match client {
        Some(client) => {
            out.translation = Some(review::translate(client, glossary, text, target)?);
        }
        None => out.needs_key = true,
    }
    Ok(out)
}

/// An error with the status it answers with (`202`: not made yet, ask
/// again)
#[derive(Debug)]
pub struct Status(pub StatusCode, pub anyhow::Error);

impl From<anyhow::Error> for Status {
    fn from(e: anyhow::Error) -> Self {
        Status(StatusCode::BAD_REQUEST, e)
    }
}

/// The store and the embedder, loaded once
pub struct Loaded {
    pub store: RwLock<Store>,
    pub embedder: E5Embedder,
}

/// Whether an environment variable holds something; its value is never
/// read further
fn is_set(name: &str) -> bool {
    std::env::var_os(name).is_some_and(|v| !v.to_string_lossy().trim().is_empty())
}

/// What to import
#[derive(Clone, Debug, PartialEq, Deserialize)]
#[serde(tag = "kind", rename_all = "kebab-case")]
pub enum Source {
    /// Everything in the inbox; with `reimport`, one file, archive or
    /// family of files (a path as a report shows it) is forgotten first and
    /// read again
    Inbox {
        #[serde(default)]
        reimport: Option<String>,
    },
    /// Web pages or a sitemap
    Web(Web),
    /// A MediaWiki topic: start pages and categories, through the API
    Wiki(wiki::Wiki),
    /// A whole site from a start address, on its host only
    Site(wiki::Site),
    /// A YouTube video, playlist or channel's transcripts
    Youtube {
        url: String,
        /// Most videos; by default 50
        #[serde(default)]
        max: Option<usize>,
    },
    /// Local markdown, text, HTML or PDF files
    File {
        paths: Vec<PathBuf>,
        /// Url to cite for them
        #[serde(default)]
        url: Option<String>,
    },
    /// DiscordChatExporter JSON exports
    DiscordExport {
        paths: Vec<PathBuf>,
        /// One conversation per file (a thread or forum post)
        #[serde(default)]
        whole: bool,
    },
    /// Discord channels through the bot API (`DISCORD_BOT_TOKEN`)
    DiscordBot {
        channels: Vec<String>,
        /// Also their threads and forum posts
        #[serde(default = "yes")]
        threads: bool,
    },
    /// Lean's Splatoon 3 datamine as fact cards (`cuttlefish::leanny`)
    Leanny {
        /// List the files and what the copies fetched so far would give;
        /// fetch and store nothing
        #[serde(default)]
        dry_run: bool,
        /// Also the weapon parameter files
        #[serde(default = "yes")]
        weapons: bool,
    },
    /// The Overfishing Wiki's pages (`cuttlefish::overfishing`): the whole
    /// wiki the first time (and with `meta.refresh`), then those edited
    /// since
    Overfishing {
        /// Read the page list only and tell what a run would read; store
        /// nothing
        #[serde(default)]
        dry_run: bool,
    },
}

fn yes() -> bool {
    true
}

/// An import: its source and metadata overrides
#[derive(Clone, Debug, PartialEq, Deserialize)]
pub struct IngestRequest {
    #[serde(flatten)]
    pub source: Source,
    #[serde(default)]
    pub meta: Meta,
}

fn is_url(text: &str) -> bool {
    text.starts_with("https://") || text.starts_with("http://")
}

impl IngestRequest {
    /// Check the request, trimming what the page sent; answers with a short
    /// description for the job list
    pub fn check(&mut self) -> Result<String> {
        let trim = |list: &mut Vec<String>| {
            *list = list
                .iter()
                .map(|s| s.trim().to_string())
                .filter(|s| !s.is_empty())
                .collect();
        };
        let check_paths = |paths: &[PathBuf]| -> Result<String> {
            ensure!(!paths.is_empty(), "give at least one file");
            for path in paths {
                ensure!(path.is_absolute(), "give full paths ({})", path.display());
            }
            let names: Vec<String> = paths
                .iter()
                .map(|p| {
                    p.file_name()
                        .unwrap_or_default()
                        .to_string_lossy()
                        .into_owned()
                })
                .collect();
            Ok(names.join(", "))
        };
        match &mut self.source {
            Source::Inbox { reimport } => {
                *reimport = reimport
                    .as_deref()
                    .map(str::trim)
                    .filter(|r| !r.is_empty())
                    .map(String::from);
                Ok(match reimport {
                    Some(target) => format!("Inbox: {target} again"),
                    None => "Inbox".to_string(),
                })
            }
            Source::Web(web) => {
                trim(&mut web.urls);
                for url in web.urls.iter().chain(&web.sitemap) {
                    ensure!(is_url(url), "not a web address: {url}");
                }
                ensure!(
                    web.max_pages >= 1 && web.delay_s.is_finite(),
                    "bad page limit or delay"
                );
                Ok(match &web.sitemap {
                    Some(sitemap) => format!("Sitemap {sitemap}"),
                    None if web.urls.len() == 1 => format!("Page {}", web.urls[0]),
                    None => {
                        ensure!(!web.urls.is_empty(), "give a url or a sitemap");
                        format!("{} pages", web.urls.len())
                    }
                })
            }
            Source::Wiki(w) => {
                trim(&mut w.start);
                trim(&mut w.exclude);
                trim(&mut w.link_match);
                w.api = w
                    .api
                    .as_deref()
                    .map(str::trim)
                    .filter(|a| !a.is_empty())
                    .map(String::from);
                ensure!(!w.start.is_empty(), "give a start page or category");
                if let Some(api) = &w.api {
                    ensure!(is_url(api), "not a web address: {api}");
                } else {
                    ensure!(
                        w.start.iter().any(|s| is_url(s)),
                        "give the wiki's api.php, or a start page's address"
                    );
                }
                ensure!(
                    w.max_pages >= 1 && w.delay_s.is_finite(),
                    "bad page limit or delay"
                );
                Ok(format!(
                    "{}Wiki {}",
                    if w.dry_run { "Dry run: " } else { "" },
                    w.start.join(", ")
                ))
            }
            Source::Site(site) => {
                site.start = site.start.trim().to_string();
                trim(&mut site.skip);
                ensure!(is_url(&site.start), "give the site's address");
                ensure!(
                    site.max_pages >= 1 && site.delay_s.is_finite(),
                    "bad page limit or delay"
                );
                Ok(format!(
                    "{}Site {}",
                    if site.dry_run { "Dry run: " } else { "" },
                    site.start
                ))
            }
            Source::Youtube { url, .. } => {
                *url = url.trim().to_string();
                ensure!(is_url(url), "give a YouTube address");
                Ok(format!("YouTube {url}"))
            }
            Source::File { paths, url } => {
                if let Some(u) = url {
                    ensure!(is_url(u.trim()), "not a web address: {u}");
                }
                Ok(format!("Files {}", check_paths(paths)?))
            }
            Source::DiscordExport { paths, .. } => {
                Ok(format!("Discord export {}", check_paths(paths)?))
            }
            Source::DiscordBot { channels, .. } => {
                trim(channels);
                ensure!(!channels.is_empty(), "give a channel id");
                for id in channels.iter() {
                    ensure!(
                        id.chars().all(|c| c.is_ascii_digit()),
                        "a channel id is a number: {id}"
                    );
                }
                Ok(format!("Discord channels {}", channels.join(", ")))
            }
            Source::Leanny { dry_run, .. } => Ok(format!(
                "{}Game data (Lean's datamine)",
                if *dry_run { "Dry run: " } else { "" }
            )),
            Source::Overfishing { dry_run } => Ok(format!(
                "{}Overfishing Wiki ({})",
                if *dry_run { "Dry run: " } else { "" },
                overfishing::NAME
            )),
        }
    }
}

/// State of an import
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum JobState {
    Running,
    Done,
    Failed,
    Cancelled,
}

/// An import, as the page sees it
#[derive(Clone, Debug, Serialize)]
pub struct IngestJob {
    pub id: u64,
    /// What is imported, for the list
    pub what: String,
    pub state: JobState,
    /// Documents added (a slang run: suggestions)
    pub added: usize,
    /// Items handled and to handle, once known
    pub done: usize,
    pub total: Option<usize>,
    /// The last lines of its log
    pub lines: Vec<String>,
    pub error: Option<String>,
    pub started_ms: u64,
    pub finished_ms: Option<u64>,
    /// An inbox import's report id (see `GET report`) and summary
    pub report: Option<String>,
    pub summary: Option<String>,
    /// Told to stop (`POST cancel`); it ends after the item under way
    #[serde(default)]
    pub stopping: bool,
}

/// A document's format for the overview: the extension of its file;
/// for an address `google-doc`, `google-sheet` or `google-slides`,
/// `subtitles` (videos), `messages` (Discord), `card` (game data), `note`
/// (a Xiaohongshu note) or `html`; an expert note `note`; else `other`
fn format_of(d: &Document) -> String {
    if d.source == SourceKind::ExpertNote {
        return "note".to_string();
    }
    match (&d.path, &d.url) {
        (Some(path), _) => path
            .rsplit_once('.')
            .map(|(_, ext)| ext.to_lowercase())
            .filter(|ext| !ext.contains('/'))
            .unwrap_or_else(|| "file".to_string()),
        (None, Some(url)) => match (d.source, google::recognise(url)) {
            (SourceKind::Video, _) => "subtitles",
            (SourceKind::Discord | SourceKind::DiscordVodReview, _) => "messages",
            (SourceKind::X, _) => "posts",
            (SourceKind::GameData, _) => "card",
            (SourceKind::Rednote, _) => "note",
            (_, Some(GoogleFile::Doc(_))) => "google-doc",
            (_, Some(GoogleFile::Sheet { .. })) => "google-sheet",
            (_, Some(GoogleFile::Slides(_))) => "google-slides",
            (_, None) => "html",
        }
        .to_string(),
        (None, None) => "other".to_string(),
    }
}

/// Whom the store credits by name: Lean's datamine for the game-data
/// cards and the Overfishing Wiki for its pages, each with the number of
/// documents from it (`unit`: `cards` or `pages`), its address and its
/// terms; a source without documents is left out
fn credits(docs: &[Document]) -> Vec<Value> {
    let cards = docs
        .iter()
        .filter(|d| d.source == SourceKind::GameData)
        .count();
    let pages = docs
        .iter()
        .filter(|d| d.url.as_deref().is_some_and(overfishing::is_page))
        .count();
    let mut out = Vec::new();
    if cards > 0 {
        out.push(json!({
            "name": "Lean (@LeanYoshi)",
            "what": "Splatoon 3 datamine: Salmon Run data and Eggstra Work scenarios",
            "url": leanny::SITE,
            "documents": cards,
            "unit": "cards",
            "license": leanny::LICENSE,
        }));
    }
    if pages > 0 {
        out.push(json!({
            "name": overfishing::NAME,
            "what": "the Overfishing Wiki, Japanese Salmon Run Next Wave overfishing knowledge by high-level players",
            "url": format!("{}/", overfishing::SITE),
            "documents": pages,
            "unit": "pages",
            "license": overfishing::LICENSE,
        }));
    }
    out
}

/// Unix time in ms
pub(crate) fn now_ms() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_millis() as u64)
}

/// The knowledge store behind the Cuttlefish app
pub struct Knowledge {
    /// The crate's data folder
    root: PathBuf,
    /// This machine's cache (embedding model, thumbnails, unpacked
    /// archives)
    cache: PathBuf,
    /// Model settings for the chat
    settings: Settings,
    /// Model settings for the translator and the slang suggestions: the
    /// same at the lighter effort (`llm::LIGHT_EFFORT`), with its own model
    /// when one is configured
    translate: Settings,
    /// The usage log of this machine (every call of the API, `usage.jsonl`
    /// in the cache) summed per day, read on as it grows
    usage: Mutex<usage::Tally>,
    loaded: Mutex<Option<Arc<Loaded>>>,
    jobs: Mutex<Vec<IngestJob>>,
    cancel: AtomicBool,
    /// The asset catalogue as last read, with its file's time
    catalogue: Mutex<Option<(SystemTime, Arc<Catalogue>)>>,
    /// Held while the user glossary (`glossary-user.toml`) is read and
    /// written back
    slang: Mutex<()>,
    /// Held while an eval file is read and written back (a mark, a note's
    /// mark, an answer asked again), so one change never drops another
    eval: Mutex<()>,
    /// Whether slang suggestions are approved at once by default
    auto_apply: AutoApply,
    /// The glossary, kept
    glossaries: Arc<Kept<Glossaries>>,
    /// The view's panels, kept
    panels: Panels,
    /// What the knowledge tools read besides the store, kept between answers
    library: Library,
    /// The model's answers made on threads, which the page asks for
    answers: Arc<Answers>,
    /// Where the Overfishing Wiki import reads from (`[cuttlefish]
    /// overfishing_site`); none, and it is refused
    overfishing_site: Option<String>,
}

/// Auto-apply of slang suggestions by default: suggestions the model is at
/// least `threshold` sure of are approved at once (`[cuttlefish]
/// slang_auto_apply`, `slang_threshold`); the page may choose otherwise per
/// run
#[derive(Clone, Copy, Debug, PartialEq, Serialize)]
pub struct AutoApply {
    pub on: bool,
    #[serde(serialize_with = "rounded")]
    pub threshold: f32,
}

/// A confidence as JSON: to two decimals (0.7, not 0.699999988)
fn rounded<S: serde::Serializer>(x: &f32, s: S) -> Result<S::Ok, S::Error> {
    s.serialize_f64((f64::from(*x) * 100.0).round() / 100.0)
}

impl Default for AutoApply {
    fn default() -> Self {
        AutoApply {
            on: true,
            threshold: slang::DEFAULT_THRESHOLD,
        }
    }
}

impl Knowledge {
    /// The knowledge folder `root`, with this machine's `cache` folder
    /// (`store::cache_dir()`), where the glossary and the view's panels are
    /// kept too
    pub fn new(
        root: PathBuf,
        cache: PathBuf,
        settings: Settings,
        translate_model: Option<String>,
    ) -> Self {
        let translate = Settings {
            model: translate_model.or_else(|| settings.model.clone()),
            effort: String::from(cuttlefish::llm::LIGHT_EFFORT),
            ..settings.clone()
        };
        Self {
            glossaries: Arc::new(Kept::new(
                "glossary",
                root.clone(),
                cache.join(GLOSSARY_FILE),
                glossary_files,
                Box::new(make_glossaries),
            )),
            panels: Panels {
                file: cache.join(PANELS_FILE),
                state: Mutex::default(),
            },
            library: Library::new(&root, None),
            answers: Arc::default(),
            root,
            cache,
            settings,
            translate,
            usage: Mutex::default(),
            loaded: Mutex::default(),
            jobs: Mutex::default(),
            cancel: AtomicBool::new(false),
            catalogue: Mutex::default(),
            slang: Mutex::default(),
            eval: Mutex::default(),
            auto_apply: AutoApply::default(),
            overfishing_site: None,
        }
    }

    /// The glossary, kept (see [`Glossaries`])
    pub fn glossaries(&self) -> &Arc<Kept<Glossaries>> {
        &self.glossaries
    }

    /// The glossary as kept, at once, and whether its files are being
    /// looked at again (see [`Kept::get`]); `202` while none was ever made
    /// on this machine (a thread makes it: ask again)
    fn glossary_kept(&self) -> Result<(Arc<Glossaries>, bool), Status> {
        match self.glossaries.get()? {
            Some(kept) => Ok(kept),
            None => Err(Status(
                StatusCode::ACCEPTED,
                anyhow::anyhow!("the glossary is being read; ask again"),
            )),
        }
    }

    /// With this auto-apply of slang suggestions by default
    pub fn with_auto_apply(self, auto_apply: AutoApply) -> Self {
        Self { auto_apply, ..self }
    }

    /// With the address the Overfishing Wiki import reads from (`[cuttlefish]
    /// overfishing_site`)
    pub fn with_overfishing_site(self, site: Option<String>) -> Self {
        Self {
            overfishing_site: site.filter(|s| !s.trim().is_empty()),
            ..self
        }
    }

    /// With the recorded sessions under `sessions` (the Inkspector's root),
    /// whose technique markers the Pedia tool gives as recorded examples
    pub fn with_sessions(self, sessions: PathBuf) -> Self {
        Self {
            library: Library::new(&self.root, Some(sessions)),
            ..self
        }
    }

    /// The model's answers made on threads (the chat, translations, eval
    /// questions asked again), which the page asks for
    pub fn answers(&self) -> &Arc<Answers> {
        &self.answers
    }

    /// The crate's data folder
    pub fn root(&self) -> &Path {
        &self.root
    }

    /// The store and embedder, loaded on first use (the first time ever,
    /// the embedding model is downloaded into the local cache); documents
    /// synced in from elsewhere are embedded then. An error is tried again
    /// on the next call.
    pub fn loaded(&self) -> Result<Arc<Loaded>> {
        let mut loaded = self.loaded.lock().unwrap();
        if let Some(loaded) = &*loaded {
            return Ok(Arc::clone(loaded));
        }
        log::info!("Loading the knowledge store in {}", self.root.display());
        let started = Instant::now();
        let embedder =
            E5Embedder::load(&store::models_dir()).context("cannot load the embedding model")?;
        let mut store = Store::open(&self.root, &embedder)?;
        let caught_up = store.catch_up(&embedder, &mut |line| self.catching_up(line))?;
        if caught_up.documents > 0 {
            log::info!(
                "Embedded {} documents the index lacked",
                caught_up.documents
            );
            store.save()?;
        }
        if caught_up.stopped {
            log::info!("Embedding stopped; the rest is embedded when the store opens next");
        }
        // The expert notes' files are the truth: one edited by hand or synced
        // in is indexed now
        match notes::sync(&mut store, &embedder) {
            Ok(synced) if synced.changed() => {
                log::info!(
                    "Expert notes: {} embedded, {} removed",
                    synced.embedded,
                    synced.removed
                );
                store.save()?;
            }
            Ok(_) => {}
            Err(e) => log::warn!("Expert notes not synced: {e:#}"),
        }
        log::info!(
            "Loaded the knowledge store ({} chunks) in {:.1} s",
            store.index().entries().len(),
            started.elapsed().as_secs_f64()
        );
        let opened = Arc::new(Loaded {
            store: RwLock::new(store),
            embedder,
        });
        *loaded = Some(Arc::clone(&opened));
        Ok(opened)
    }

    /// A line of the embedding done while the store opens: shown in the
    /// running import (a progress line replaces the one before) and logged;
    /// false once that import is cancelled, which stops the embedding
    fn catching_up(&self, line: &str) -> bool {
        let progress = line.contains(" chunks (");
        let running = {
            let jobs = self.jobs.lock().unwrap();
            jobs.iter()
                .find(|j| j.state == JobState::Running)
                .map(|j| j.id)
        };
        if !progress {
            log::info!("{line}");
        }
        let Some(id) = running else {
            return true;
        };
        self.update(id, |job| {
            if progress && job.lines.last().is_some_and(|l| l.contains(" chunks (")) {
                job.lines.pop();
            }
            job.lines.push(line.to_string());
        });
        !self.cancel.load(Ordering::Relaxed)
    }

    /// A model client for the chat on the configured backend (the API with
    /// the key from `ANTHROPIC_API_KEY`, or the Claude Code CLI); `501`
    /// without one
    pub fn client(&self) -> Result<Client, Status> {
        Client::from_env(self.settings.clone()).map_err(|e| Status(StatusCode::NOT_IMPLEMENTED, e))
    }

    /// The translator's client, with its own model when one is configured
    fn translate_client(&self) -> Result<Client, Status> {
        Client::from_env(self.translate.clone()).map_err(|e| Status(StatusCode::NOT_IMPLEMENTED, e))
    }

    /// Answer a chat message with knowledge from the store: the model looks
    /// it up itself ([`review::chat_with_tools`], its ids new to the
    /// conversation; on the API the web too), else, on a CLI without the
    /// relay, the retrieved excerpts go with the message ([`review::chat`])
    pub fn chat(&self, request: &ChatRequest) -> Result<ChatReply, Status> {
        let client = self.client()?;
        let loaded = self
            .loaded()
            .map_err(|e| Status(StatusCode::NOT_IMPLEMENTED, e))?;
        self.answer_chat(&client, &loaded, request)
    }

    /// A chat's answer on the path the client takes
    fn answer_chat(
        &self,
        client: &Client,
        loaded: &Loaded,
        request: &ChatRequest,
    ) -> Result<ChatReply, Status> {
        let answer = if client.has_tools() {
            let first = review::first_source_id(&request.history);
            let tools = Session::new(&loaded.store, &loaded.embedder, &self.library, first);
            review::chat_with_tools(&tools, client, request)
        } else {
            let store = loaded.store.read().unwrap();
            review::chat(&store, &loaded.embedder, client, K, request)
        };
        answer.map_err(|e| Status(StatusCode::BAD_GATEWAY, e))
    }

    /// Answer a chat message about a long range in two passes
    /// ([`review::chat_in_two_passes`]): `detail` gives the frames around
    /// the key moments the first pass picks, and `hints` adds the scene
    /// call's hints for them (the detector's boxes); the second pass takes
    /// the client's path, as [`Knowledge::chat`], its scene call on those
    /// frames
    pub fn chat_in_two_passes(
        &self,
        request: &ChatRequest,
        detail: &mut dyn FnMut(&[KeyMoment]) -> anyhow::Result<Vec<Frame>>,
        hints: &mut dyn FnMut(&mut VideoContext),
    ) -> Result<ChatReply, Status> {
        let client = self.client()?;
        let loaded = self
            .loaded()
            .map_err(|e| Status(StatusCode::NOT_IMPLEMENTED, e))?;
        let system = {
            let store = loaded.store.read().unwrap();
            review::system_prompt(store.digest().as_deref(), store.names())
        };
        let (mut second, scouted) = review::key_moments(&system, &client, request, detail)
            .map_err(|e| Status(StatusCode::BAD_GATEWAY, e))?;
        if let Some(video) = second.video.as_mut() {
            hints(video);
        }
        let mut answer = self.answer_chat(&client, &loaded, &second)?;
        answer.by.add_usage(&scouted);
        Ok(answer)
    }

    /// The model's name (null for the backend's default), its effort,
    /// whether the web tools are on and the backend that would answer now
    /// (`api`, `claude-cli` or null), without the store and without any
    /// secret
    pub fn model(&self) -> Value {
        json!({
            "model": self.settings.model,
            "effort": self.settings.effort,
            "web": self.settings.web,
            "backend": self.settings.detect(),
        })
    }

    /// Days the Knowledge view's spending panel shows at most
    const USAGE_DAYS: usize = 30;

    /// What this machine's calls of the API used and cost, per day (the
    /// last [`Knowledge::USAGE_DAYS`] with calls, newest first) and summed
    /// over them; the log is local and read on from where it was read last
    fn usage_days(&self) -> Result<Value> {
        let file = self.cache.join(usage::FILE);
        let days = self.usage.lock().unwrap().days(&file, Self::USAGE_DAYS)?;
        let mut total = usage::Usage::default();
        let mut cost = 0.0;
        let mut unpriced = 0;
        for day in &days {
            total.add(&day.usage);
            cost += day.usage.cost_usd.unwrap_or(0.0);
            unpriced += day.unpriced;
        }
        total.cost_usd = Some((cost * 1e6_f64).round() / 1e6);
        Ok(json!({
            "file": file,
            "days": days,
            "total": total,
            "unpriced": unpriced,
        }))
    }

    /// The stats panel: `docs` (every stored document) by source, the
    /// index's `chunks`, the glossary, digest, embedder, the model backend
    /// and whether the Discord token is set
    fn stats_of(&self, docs: &[Document], glossaries: &Glossaries, chunks: &Chunks) -> Value {
        // By source kind in the order they first come, as `Store::stats`
        let mut counts: Vec<(SourceKind, usize)> = Vec::new();
        for d in docs {
            match counts.iter_mut().find(|(kind, _)| *kind == d.source) {
                Some((_, n)) => *n += 1,
                None => counts.push((d.source, 1)),
            }
        }
        let sources: Vec<Value> = counts
            .iter()
            .map(|(kind, documents)| json!({ "source": kind, "documents": documents }))
            .collect();
        // As `Store::digest` reads it
        let digest = std::fs::read_to_string(self.root.join("digest.md"))
            .is_ok_and(|d| !d.trim().is_empty());
        json!({
            "data": self.root,
            "documents": docs.len(),
            "sources": sources,
            "chunks": chunks.by_document.values().sum::<usize>(),
            "glossary_terms": glossaries.glossary.terms.len(),
            "own_glossary": self.root.join("glossary.toml").is_file(),
            "digest": digest,
            "embedder": chunks.embedder,
            "model": self.settings.model,
            "effort": self.settings.effort,
            "web": self.settings.web,
            "backend": self.settings.detect(),
            "discord_token": is_set("DISCORD_BOT_TOKEN"),
        })
    }

    /// The index's chunks by document and the embedder they came from: the
    /// loaded store's, else read from the index's files (the panels do not
    /// load the embedding model, nor wait while it loads)
    fn chunks(&self) -> Result<Chunks> {
        let count = |index: &FlatIndex| {
            let mut by_document: HashMap<String, usize> = HashMap::new();
            for entry in index.entries() {
                *by_document.entry(entry.doc_id.clone()).or_default() += 1;
            }
            Chunks {
                embedder: index.embedder().to_string(),
                by_document,
            }
        };
        let loaded = self.loaded.try_lock().ok().and_then(|l| l.clone());
        Ok(match loaded {
            Some(loaded) => count(loaded.store.read().unwrap().index()),
            None => FlatIndex::load(&self.root.join("index"))?
                .map(|index| count(&index))
                .unwrap_or_default(),
        })
    }

    /// The `k` chunks nearest to a query among those the chat may be given
    /// (not the documents of a name source, `Store::is_evidence`)
    pub fn search(&self, query: &str, k: usize) -> Result<Value> {
        let query = query.trim();
        ensure!(!query.is_empty(), "type something to search for");
        let loaded = self.loaded()?;
        let store = loaded.store.read().unwrap();
        let hits = store.search_where(query, k.clamp(1, MAX_K), &loaded.embedder, &|e| {
            store.is_evidence(e)
        })?;
        Ok(json!({ "hits": hits }))
    }

    /// The documents panel: `docs` (every stored document) without their
    /// text, newest first, with their `chunks`
    fn documents_of(&self, docs: &[Document], chunks: &Chunks) -> Value {
        let chunks = &chunks.by_document;
        let mut documents: Vec<&Document> = docs.iter().collect();
        documents.sort_by_key(|d| core::cmp::Reverse(d.fetched_at));
        let documents: Vec<Value> = documents
            .iter()
            .map(|d| {
                json!({
                    "id": d.id,
                    "source": d.source,
                    "title": d.title,
                    "url": d.url,
                    "path": d.path,
                    "format": format_of(d),
                    "language": d.language,
                    "license": d.license,
                    "attribution": d.attribution,
                    "fetched_at": d.fetched_at,
                    "weight": d.weight,
                    "chunks": chunks.get(d.id.as_str()).copied().unwrap_or(0),
                    "chars": d.text.chars().count(),
                })
            })
            .collect();
        json!({ "documents": documents })
    }

    /// Deletes documents and their chunks, and writes the index
    pub fn delete(&self, ids: &[String]) -> Result<Value> {
        ensure!(!ids.is_empty(), "no documents given");
        let _lock = lock::acquire(&self.root, "grizzco-lab delete")?;
        let loaded = self.loaded()?;
        let mut store = loaded.store.write().unwrap();
        let mut deleted = Vec::new();
        for id in ids {
            if store.delete(id)? {
                deleted.push(id.clone());
            }
        }
        store.save()?;
        log::info!("Deleted {} documents", deleted.len());
        Ok(json!({ "deleted": deleted }))
    }

    /// The overview panel, what the store holds (the model need not be
    /// loaded): `docs` (every stored document) by source and format, the
    /// glossary's terms by language and its name tables, assets by folder
    /// and the last imports; the inbox (`inbox`, as `inbox::pending` lists
    /// it) is added once walked
    fn overview_of(&self, docs: &[Document], glossaries: &Glossaries) -> Result<Value> {
        let mut sources: BTreeMap<String, usize> = BTreeMap::new();
        let mut formats: BTreeMap<String, usize> = BTreeMap::new();
        for d in docs {
            let source = serde_json::to_value(d.source)?;
            *sources
                .entry(source.as_str().unwrap_or_default().to_string())
                .or_default() += 1;
            *formats.entry(format_of(d)).or_default() += 1;
        }
        let glossary = &glossaries.glossary;
        let catalogue = self.catalogue();
        let reports: Vec<Value> = inbox::reports(&self.root, REPORTS_SHOWN)
            .iter()
            .map(|r| {
                json!({
                    "id": r.id,
                    "started": r.started,
                    "files": r.files,
                    "summary": r.summary(),
                })
            })
            .collect();
        Ok(json!({
            "data": self.root,
            "documents": {
                "total": docs.len(),
                "sources": sources,
                "formats": formats,
            },
            "glossary": {
                "terms": glossary.terms.len(),
                "imported": glossary.terms.iter().filter(|t| !t.from.is_empty()).count(),
                "languages": glossary.languages(),
                "tables": glossaries.tables,
            },
            "assets": {
                "total": catalogue.assets.len(),
                "linked": catalogue.assets.iter().filter(|a| a.term.is_some()).count(),
                "folders": catalogue.folders(),
            },
            "reports": reports,
            "moved_aside": store::moved_aside(&store::legacy_root()),
            "credits": credits(docs),
        }))
    }

    /// Panel `name` of the view (see [`Panels`]): as made last, with
    /// `refreshing` while a thread makes it again, which starts here when
    /// the panels are older than [`PANELS_FRESH`] or the lab changed the
    /// folder since; `202` while it was never made
    fn panel(self: &Arc<Self>, name: &'static str) -> Result<Value, Status> {
        let mut state = self.panels.state.lock().unwrap();
        if !state.opened {
            state.opened = true;
            // The copy of an earlier run, when it is of this folder
            let copy = std::fs::read(&self.panels.file)
                .ok()
                .and_then(|bytes| serde_json::from_slice::<Value>(&bytes).ok())
                .filter(|copy| copy["root"] == json!(self.root));
            if let Some(Value::Object(answers)) = copy.map(|mut c| c["answers"].take()) {
                state.answers = answers.into_iter().map(|(k, v)| (k, Ok(v))).collect();
            }
        }
        let fresh = state
            .made
            .is_some_and(|(at, changes)| at.elapsed() < PANELS_FRESH && changes == state.changes);
        if !state.running && !fresh {
            state.running = true;
            state.making = PANELS.into_iter().collect();
            let knowledge = Arc::clone(self);
            let changes = state.changes;
            std::thread::spawn(move || knowledge.make_panels(changes));
        }
        let making = state.making.contains(name);
        match state.answers.get(name) {
            Some(Ok(answer)) => {
                let mut answer = answer.clone();
                answer["refreshing"] = json!(making);
                Ok(answer)
            }
            Some(Err(e)) if !making => Err(anyhow::anyhow!("{e}").into()),
            _ => Err(Status(
                StatusCode::ACCEPTED,
                anyhow::anyhow!("{name} is being read; ask again"),
            )),
        }
    }

    /// Makes the panels (on a thread of their own): the inbox listed from
    /// the start, the longest; meanwhile every stored document read once
    /// for the stats, the documents and the overview, with the glossary as
    /// the files are now and the index's chunks ([`Knowledge::chunks`]);
    /// each panel as soon as it is made, the overview once the inbox is,
    /// then all in the local cache. `changes` is the count of the lab's
    /// changes when it started.
    fn make_panels(&self, changes: u64) {
        let started = Instant::now();
        std::thread::scope(|scope| {
            let walk = scope.spawn(|| {
                let pending = inbox::pending(&self.root);
                self.publish("inbox", Ok(json!(pending)));
                pending
            });
            let read = store::read_documents(&self.root).map_err(|e| format!("{e:#}"));
            let docs = || read.as_ref().map_err(|e| anyhow::anyhow!("{e}"));
            let made = (|| {
                let docs = docs()?;
                let glossaries = self.glossaries.current()?;
                let chunks = self.chunks()?;
                Ok::<_, anyhow::Error>((
                    self.stats_of(docs, &glossaries, &chunks),
                    self.documents_of(docs, &chunks),
                ))
            })();
            match made {
                Ok((stats, documents)) => {
                    self.publish("stats", Ok(stats));
                    self.publish("documents", Ok(documents));
                }
                Err(e) => {
                    self.publish("stats", Err(format!("{e:#}")));
                    self.publish("documents", Err(format!("{e:#}")));
                }
            }
            let overview = (|| {
                let glossaries = self.glossaries.current()?;
                let mut overview = self.overview_of(docs()?, &glossaries)?;
                let pending = walk
                    .join()
                    .map_err(|_| anyhow::anyhow!("the inbox walk failed"))?;
                overview["inbox"] = json!(pending);
                Ok::<_, anyhow::Error>(overview)
            })();
            self.publish("overview", overview.map_err(|e| format!("{e:#}")));
        });
        let copy = {
            let state = self.panels.state.lock().unwrap();
            let answers: serde_json::Map<String, Value> = state
                .answers
                .iter()
                .filter_map(|(name, answer)| Some((name.clone(), answer.as_ref().ok()?.clone())))
                .collect();
            json!({ "root": self.root, "answers": answers })
        };
        if let Err(e) = write_atomic(&self.panels.file, copy.to_string().as_bytes()) {
            log::warn!("Could not keep the knowledge panels: {:#}", e);
        }
        let mut state = self.panels.state.lock().unwrap();
        state.made = Some((Instant::now(), changes));
        state.running = false;
        state.making.clear();
        log::debug!(
            "Knowledge panels made in {} ms",
            started.elapsed().as_millis()
        );
    }

    /// A panel made: its answer, or why it could not be made
    fn publish(&self, name: &'static str, answer: Result<Value, String>) {
        let mut state = self.panels.state.lock().unwrap();
        state.answers.insert(name.to_string(), answer);
        state.making.remove(name);
    }

    /// The lab changed what the knowledge folder holds (an import, a
    /// delete, a note, an upload, a glossary edit): the panels are made
    /// again when next asked for
    pub fn changed(&self) {
        self.panels.state.lock().unwrap().changes += 1;
    }

    /// The asset catalogue, read again when its file changed
    pub fn catalogue(&self) -> Arc<Catalogue> {
        let time = std::fs::metadata(self.root.join("assets.json"))
            .and_then(|m| m.modified())
            .unwrap_or(SystemTime::UNIX_EPOCH);
        let mut cached = self.catalogue.lock().unwrap();
        match &*cached {
            Some((t, c)) if *t == time => Arc::clone(c),
            _ => {
                let c = Arc::new(Catalogue::load(&self.root));
                *cached = Some((time, Arc::clone(&c)));
                c
            }
        }
    }

    /// Images and icons whose name, path or term matches `query`, in
    /// `folder` (and below) when given, with their term's names
    pub fn assets(&self, query: &str, folder: &str) -> Result<Value, Status> {
        let catalogue = self.catalogue();
        let (glossaries, _) = self.glossary_kept()?;
        let glossary = &glossaries.glossary;
        let query = query.trim().to_lowercase();
        let mut shown = Vec::new();
        let mut matching = 0;
        for a in &catalogue.assets {
            if !folder.is_empty()
                && a.folder != folder
                && !a.folder.starts_with(&format!("{folder}/"))
            {
                continue;
            }
            let term = a.term.as_deref().and_then(|id| glossary.lookup(id));
            let names = term.map(|t| &t.forms);
            if !query.is_empty() {
                let hay = format!(
                    "{} {} {}",
                    a.path,
                    a.term.as_deref().unwrap_or_default(),
                    names
                        .map(|n| n.values().flatten().cloned().collect::<Vec<_>>().join(" "))
                        .unwrap_or_default()
                )
                .to_lowercase();
                if !hay.contains(&query) {
                    continue;
                }
            }
            matching += 1;
            if shown.len() < MAX_ASSETS {
                shown.push(json!({
                    "id": a.id,
                    "path": a.path,
                    "name": a.name,
                    "folder": a.folder,
                    "format": a.format,
                    "bytes": a.bytes,
                    "width": a.width,
                    "height": a.height,
                    "term": a.term,
                    "names": names,
                }));
            }
        }
        Ok(json!({
            "total": catalogue.assets.len(),
            "matching": matching,
            "assets": shown,
            "folders": catalogue.folders(),
        }))
    }

    /// An asset's thumbnail and its media type
    pub fn thumbnail(&self, id: &str) -> Result<(Vec<u8>, &'static str), Status> {
        let catalogue = self.catalogue();
        let asset = catalogue
            .assets
            .iter()
            .find(|a| a.id == id)
            .ok_or_else(|| Status(StatusCode::NOT_FOUND, anyhow::anyhow!("no asset {id}")))?;
        Ok(assets::thumbnail(
            &self.root.join(inbox::INBOX),
            &self.cache,
            asset,
        )?)
    }

    /// Writes an upload into the inbox from its chunks (`None` at the end;
    /// without it, the upload was broken off and nothing is kept); returns
    /// the bytes written
    fn write_upload(
        &self,
        rel: &str,
        mut chunks: tokio::sync::mpsc::Receiver<Option<Vec<u8>>>,
    ) -> Result<u64> {
        let target = inbox::upload_path(&self.root, rel)?;
        let dir = target.parent().context("no folder")?;
        std::fs::create_dir_all(dir)?;
        let name = target.file_name().unwrap_or_default().to_string_lossy();
        let part = dir.join(format!(".{name}.upload"));
        let written = (|| -> Result<u64> {
            let mut file = std::fs::File::create(&part)?;
            let mut bytes = 0;
            loop {
                match chunks.blocking_recv() {
                    Some(Some(chunk)) => {
                        file.write_all(&chunk)?;
                        bytes += chunk.len() as u64;
                    }
                    Some(None) => break,
                    None => anyhow::bail!("the upload was broken off"),
                }
            }
            file.sync_all()?;
            std::fs::rename(&part, &target)?;
            Ok(bytes)
        })();
        if written.is_err() {
            let _ = std::fs::remove_file(&part);
        }
        written
    }

    /// The term named `query`, or else the terms a text mentions; from the
    /// data folder's glossary (or the seed) as kept, without loading the
    /// model
    pub fn glossary(&self, query: &str) -> Result<Value, Status> {
        let (glossaries, _) = self.glossary_kept()?;
        let glossary = &glossaries.glossary;
        let query = query.trim();
        let terms = match glossary.lookup(query) {
            Some(term) => vec![term],
            None if query.is_empty() => Vec::new(),
            None => glossary.find_in(query),
        };
        Ok(json!({ "terms": terms, "size": glossary.terms.len() }))
    }

    /// Translates `text` into `target` (see [`Translation`]): the glossary
    /// answers without the store or the model; the model's part needs a
    /// backend, and its failure is a `502`
    pub fn translate(&self, text: &str, target: &str) -> Result<Translation, Status> {
        // A change of the history, which may wait for the first glossary
        let glossaries = self.glossaries.wait()?;
        let client = self.translate_client().ok();
        translate_with(&glossaries.glossary, client.as_ref(), text, target).map_err(|e| {
            let status = if client.is_some() {
                StatusCode::BAD_GATEWAY
            } else {
                StatusCode::BAD_REQUEST
            };
            Status(status, e)
        })
    }

    /// This run's imports, newest first
    pub fn jobs(&self) -> Value {
        let jobs = self.jobs.lock().unwrap();
        json!({ "jobs": jobs.iter().rev().collect::<Vec<_>>() })
    }

    /// Start an import on a thread of its own
    pub fn ingest(self: &Arc<Self>, mut request: IngestRequest) -> Result<IngestJob, Status> {
        let what = request.check()?;
        let dry_run = match &request.source {
            Source::Wiki(w) => w.dry_run,
            Source::Site(s) => s.dry_run,
            Source::Overfishing { dry_run } => *dry_run,
            _ => false,
        };
        self.start_job(what, move |knowledge, id| {
            let added = knowledge.run_import(id, &request)?;
            Ok(if dry_run {
                "dry run done: nothing stored".to_string()
            } else {
                format!("done: {added} documents added")
            })
        })
    }

    /// Start a job (an import, a slang suggestion run, the reviews from
    /// #vod-review) on a thread of its own, one at a time; `run` answers
    /// the job's last line
    pub(crate) fn start_job(
        self: &Arc<Self>,
        what: String,
        run: impl FnOnce(&Knowledge, u64) -> Result<String> + Send + 'static,
    ) -> Result<IngestJob, Status> {
        let mut jobs = self.jobs.lock().unwrap();
        if jobs.iter().any(|j| j.state == JobState::Running) {
            return Err(Status(
                StatusCode::CONFLICT,
                anyhow::anyhow!("a job is running; wait for it or cancel it"),
            ));
        }
        let job = IngestJob {
            id: jobs.last().map_or(1, |j| j.id + 1),
            what,
            state: JobState::Running,
            added: 0,
            done: 0,
            total: None,
            lines: Vec::new(),
            error: None,
            started_ms: now_ms(),
            finished_ms: None,
            report: None,
            summary: None,
            stopping: false,
        };
        jobs.push(job.clone());
        drop(jobs);
        self.cancel.store(false, Ordering::Relaxed);
        let knowledge = Arc::clone(self);
        let id = job.id;
        std::thread::Builder::new()
            .name("knowledge-job".to_string())
            .spawn(move || {
                let result = run(&knowledge, id);
                if let Err(e) = &result {
                    log::warn!("Job failed: {:#}", e);
                }
                // Before the job shows as ended, which has the page read
                // the panels again: the glossary follows the name tables
                // it brought, and the panels are made again
                if let Err(e) = knowledge.glossaries.current() {
                    log::warn!("The glossary after the job: {:#}", e);
                }
                knowledge.changed();
                knowledge.update(id, |job| {
                    job.finished_ms = Some(now_ms());
                    match result {
                        Ok(last) => {
                            job.state = JobState::Done;
                            job.done = job.total.unwrap_or(job.done);
                            job.lines.push(last);
                        }
                        Err(e) if knowledge.cancel.load(Ordering::Relaxed) => {
                            job.state = JobState::Cancelled;
                            job.lines.push(format!("{e:#}"));
                        }
                        Err(e) => {
                            job.state = JobState::Failed;
                            job.error = Some(format!("{e:#}"));
                        }
                    }
                });
            })
            .context("cannot start the job")?;
        Ok(job)
    }

    /// Stop the running job after its item (a document, a page, a batch;
    /// the embedding while the store loads stops too); the job shows as
    /// stopping until it ends. What was done is kept, and running the
    /// import again continues where it stopped.
    pub fn cancel(&self) {
        self.cancel.store(true, Ordering::Relaxed);
        let mut jobs = self.jobs.lock().unwrap();
        for job in jobs.iter_mut().filter(|j| j.state == JobState::Running) {
            job.stopping = true;
        }
    }

    /// Whether the running job was told to stop
    pub(crate) fn cancelled(&self) -> bool {
        self.cancel.load(Ordering::Relaxed)
    }

    /// Adds a line to a job's log
    pub(crate) fn log(&self, id: u64, line: String) {
        self.update(id, |job| job.lines.push(line));
    }

    fn update(&self, id: u64, f: impl FnOnce(&mut IngestJob)) {
        let mut jobs = self.jobs.lock().unwrap();
        if let Some(job) = jobs.iter_mut().find(|j| j.id == id) {
            f(job);
            let extra = job.lines.len().saturating_sub(LOG_LINES);
            job.lines.drain(..extra);
        }
    }

    /// Take the store's write lock (not for a dry run, which stores
    /// nothing), load the store, import, and write the index even when
    /// stopped
    fn run_import(&self, id: u64, request: &IngestRequest) -> Result<usize> {
        let dry_run = matches!(&request.source, Source::Wiki(w) if w.dry_run)
            || matches!(&request.source, Source::Site(s) if s.dry_run)
            || matches!(&request.source, Source::Leanny { dry_run: true, .. })
            || matches!(&request.source, Source::Overfishing { dry_run: true });
        let _lock = if dry_run {
            None
        } else {
            Some(lock::acquire(&self.root, "grizzco-lab import")?)
        };
        self.update(id, |job| {
            job.lines.push("loading the knowledge store".to_string())
        });
        let loaded = self.loaded()?;
        let mut sink = JobSink {
            knowledge: self,
            loaded: &loaded,
            id,
            unsaved: 0,
        };
        let meta = &request.meta;
        let result = match &request.source {
            Source::Inbox { reimport } => {
                let result = match reimport {
                    Some(target) => {
                        inbox::reimport(&mut sink, &self.root, &self.cache, meta, target)
                    }
                    None => inbox::import(&mut sink, &self.root, &self.cache, meta),
                };
                loaded.store.write().unwrap().reload_glossary()?;
                result.and_then(|report| {
                    self.update(id, |job| {
                        job.report = Some(report.id.clone());
                        job.summary = Some(report.summary());
                    });
                    // Stopped by the user: the job ends as cancelled, with
                    // its report; the next import takes the rest
                    ensure!(
                        !report.cancelled,
                        "stopped after {} files; the next import continues with the rest",
                        report.files
                    );
                    Ok(report.count("document"))
                })
            }
            Source::Web(web) => ingest::web(&mut sink, web, meta),
            Source::Wiki(w) => wiki::wiki(&mut sink, w, meta),
            Source::Site(site) => wiki::site(&mut sink, site, meta),
            Source::Youtube { url, max } => {
                ingest::youtube(&mut sink, url, ingest::SUB_LANGS, max.unwrap_or(50), meta)
            }
            Source::File { paths, url } => {
                let url = url.as_deref().map(str::trim);
                let result = ingest::files(&mut sink, &self.root, &self.cache, paths, url, meta);
                // Folders and archives may have brought name tables
                loaded.store.write().unwrap().reload_glossary()?;
                result
            }
            Source::DiscordExport { paths, whole } => {
                ingest::discord_export(&mut sink, paths, *whole, meta)
            }
            Source::DiscordBot { channels, threads } => Bot::from_env()
                .and_then(|bot| ingest::discord_bot(&mut sink, &bot, channels, *threads, meta)),
            Source::Leanny { dry_run, weapons } => {
                let options = leanny::Options {
                    dry_run: *dry_run,
                    refresh: meta.refresh,
                    weapons: *weapons,
                };
                let mut fetcher = Fetcher::new(Duration::from_secs_f32(leanny::DEFAULT_DELAY_S))?;
                let result = leanny::ingest(&mut sink, &self.root, &mut fetcher, &options, meta);
                // The name table joins the glossary
                loaded.store.write().unwrap().reload_glossary()?;
                result.map(|summary| {
                    self.update(id, |job| job.summary = Some(summary.to_string()));
                    summary.cards
                })
            }
            Source::Overfishing { dry_run } => {
                let options = overfishing::Options {
                    dry_run: *dry_run,
                    refresh: meta.refresh,
                    site: self.overfishing_site.clone().unwrap_or_default(),
                };
                let mut fetcher =
                    Fetcher::new(Duration::from_secs_f32(overfishing::DEFAULT_DELAY_S))?;
                overfishing::ingest(&mut sink, &self.root, &mut fetcher, &options, meta).map(
                    |summary| {
                        self.update(id, |job| job.summary = Some(summary.to_string()));
                        summary.stored + summary.rebuilt
                    },
                )
            }
        };
        if sink.unsaved > 0 {
            loaded.store.read().unwrap().save()?;
        }
        result
    }
}

/// Imports into the loaded store, logging into a job
struct JobSink<'a> {
    knowledge: &'a Knowledge,
    loaded: &'a Loaded,
    id: u64,
    /// Documents added since the index was last written
    unsaved: usize,
}

impl ingest::Sink for JobSink<'_> {
    fn has(&self, key: &str) -> bool {
        self.loaded.store.read().unwrap().has(key)
    }

    fn has_id(&self, id: &str) -> bool {
        self.loaded.store.read().unwrap().has_id(id)
    }

    fn has_table(&self, key: &str) -> bool {
        tables::has(&self.knowledge.root, key)
    }

    fn revision(&self, key: &str) -> Option<u64> {
        self.loaded.store.read().unwrap().document(key)?.revision
    }

    fn add(&mut self, doc: &Document) -> Result<usize> {
        let mut store = self.loaded.store.write().unwrap();
        let chunks = store.add(doc, &self.loaded.embedder)?;
        self.unsaved += 1;
        if self.unsaved >= SAVE_EVERY {
            store.save()?;
            self.unsaved = 0;
        }
        self.knowledge.update(self.id, |job| job.added += 1);
        Ok(chunks)
    }

    fn delete(&mut self, id: &str) -> Result<bool> {
        let mut store = self.loaded.store.write().unwrap();
        let removed = store.delete(id)?;
        self.unsaved += removed as usize;
        Ok(removed)
    }

    fn raw_dir(&self, kind: &str) -> PathBuf {
        self.loaded.store.read().unwrap().raw_dir(kind)
    }

    fn add_table(&mut self, table: &tables::Table) -> Result<()> {
        let mut store = self.loaded.store.write().unwrap();
        tables::save(store.root(), table)?;
        store.reload_glossary()
    }

    fn note(&mut self, line: &str) {
        log::info!("Import: {line}");
        let line = line.chars().take(400).collect();
        self.knowledge.update(self.id, |job| job.lines.push(line));
    }

    fn progress(&mut self, done: usize, total: usize) {
        self.knowledge.update(self.id, |job| {
            job.done = done;
            job.total = Some(total);
        });
    }

    fn cancelled(&self) -> bool {
        self.knowledge.cancel.load(Ordering::Relaxed)
    }
}

// ----------------------------------------------------------------- slang

/// A slang suggestion run as the page asks for it: a dry run tells what it
/// would read; `auto_apply` and `threshold` override the configured
/// [`AutoApply`], `parallel` the batches sent at once
#[derive(Deserialize)]
struct SuggestRequest {
    #[serde(default)]
    dry_run: bool,
    #[serde(default)]
    auto_apply: Option<bool>,
    #[serde(default)]
    threshold: Option<f32>,
    #[serde(default)]
    parallel: Option<usize>,
    #[serde(flatten)]
    options: SuggestOptions,
}

impl Knowledge {
    /// The kept glossary is made again, and the loaded store reads its
    /// glossary again, after the user glossary changed
    fn glossary_changed(&self) -> Result<()> {
        self.glossaries.remake()?;
        let loaded = self.loaded.lock().unwrap().clone();
        if let Some(loaded) = loaded {
            loaded.store.write().unwrap().reload_glossary()?;
        }
        Ok(())
    }

    /// Terms whose names contain `query` (see `Glossary::search`), for
    /// picking one as you type
    pub fn terms(&self, query: &str) -> Result<Value, Status> {
        let (glossaries, _) = self.glossary_kept()?;
        Ok(json!({ "terms": glossaries.glossary.search(query, MAX_TERMS_FOUND) }))
    }

    /// The user glossary: every alias taught or suggested, newest first,
    /// each with its term's official names (`term_forms`, null when the
    /// term is gone; a new term's name while it waits) and, for a new
    /// term's alias, that term's status (`term_status`); the new terms,
    /// newest first; the old aliases that could move to a new term; how
    /// many suggestions wait; the auto-apply default. From the kept
    /// glossary, at once: a run of `cuttlefish` or a hand may have edited
    /// the user file, which shows once the files were looked at again
    /// (`refreshing` meanwhile, and the page asks again; see [`Kept::get`])
    pub fn slang(&self) -> Result<Value, Status> {
        let (glossaries, refreshing) = self.glossary_kept()?;
        let (glossary, user) = (&glossaries.glossary, &glossaries.user);
        let aliases: Vec<Value> = user
            .aliases
            .iter()
            .rev()
            .map(|a| {
                let term = a.find(glossary).map(|i| &glossary.terms[i]);
                let new = user.term(&a.term);
                let mut value = json!(a);
                value["term_forms"] = match (term, new) {
                    (Some(t), _) => json!(t.forms),
                    (None, Some(t)) => json!({ "en": [t.name] }),
                    (None, None) => Value::Null,
                };
                value["term_status"] = json!(new.map(|t| t.status));
                value
            })
            .collect();
        let terms: Vec<Value> = user
            .terms
            .iter()
            .rev()
            .map(|t| {
                let mut value = json!(t);
                value["aliases"] = json!(
                    user.aliases
                        .iter()
                        .filter(|a| a.term == t.id)
                        .map(|a| &a.text)
                        .collect::<Vec<_>>()
                );
                value
            })
            .collect();
        // Overrides of glossary terms, each with the term as it now reads
        let overrides: Vec<Value> = user
            .overrides
            .iter()
            .rev()
            .map(|o| {
                let mut value = json!(o);
                value["term_forms"] = json!(glossary.lookup(&o.term).map(|t| &t.forms));
                value
            })
            .collect();
        Ok(json!({
            "file": self.root.join(slang::FILE),
            "aliases": aliases,
            "terms": terms,
            "overrides": overrides,
            "moves": user.moves(),
            "pending": user.pending().count() + user.pending_terms().count(),
            "backend": self.translate.detect(),
            "auto_apply": self.auto_apply,
            "refreshing": refreshing,
        }))
    }

    /// Reads the user glossary, lets `change` edit it against the glossary
    /// and writes it back
    fn change_slang(
        &self,
        change: impl FnOnce(&Glossary, &mut UserGlossary) -> Result<Value>,
    ) -> Result<Value> {
        let answer = {
            let _held = self.slang.lock().unwrap();
            // The glossary as the files are now, whatever the kept one says
            let glossaries = self.glossaries.current()?;
            let mut user = UserGlossary::load(&self.root)?;
            let answer = change(&glossaries.glossary, &mut user)?;
            user.save(&self.root)?;
            answer
        };
        self.glossary_changed()?;
        Ok(answer)
    }

    /// `POST slang/add`, `slang/edit`, `slang/delete`, `slang/undo`,
    /// `slang/term`, `slang/move`
    fn post_slang(&self, action: &str, body: &Value) -> Result<Value> {
        let text = |key: &str| body[key].as_str().unwrap_or_default();
        match action {
            "add" => self.change_slang(|g, user| {
                let alias = user.add(
                    g,
                    text("term"),
                    text("text"),
                    text("lang"),
                    text("note"),
                    now_ms(),
                )?;
                log::info!("Slang: {} ({}) → {}", alias.text, alias.lang, alias.term);
                Ok(json!(alias))
            }),
            "edit" => {
                let edit: AliasEdit = serde_json::from_value(body.clone())
                    .map_err(|e| anyhow::anyhow!("bad edit: {e}"))?;
                self.change_slang(|g, user| Ok(json!(user.edit(g, text("id"), &edit)?)))
            }
            "delete" => self.change_slang(|_, user| {
                ensure!(user.remove(text("id")), "no alias or term {}", text("id"));
                Ok(json!({ "deleted": text("id") }))
            }),
            "undo" => self.change_slang(|_, user| {
                user.undo(text("id"))?;
                log::info!("Slang: {} undone", text("id"));
                Ok(json!({ "undone": text("id") }))
            }),
            "term" => {
                let status: AliasStatus = serde_json::from_value(body["status"].clone())
                    .map_err(|e| anyhow::anyhow!("bad status: {e}"))?;
                self.change_slang(|_, user| Ok(json!(user.set_term_status(text("id"), status)?)))
            }
            "term-edit" => {
                let edit: TermEdit = serde_json::from_value(body.clone())
                    .map_err(|e| anyhow::anyhow!("bad edit: {e}"))?;
                self.change_slang(|g, user| {
                    // The glossary as loaded has the user's terms and earlier
                    // overrides applied; the edit resolves against it
                    let (term, over) = user.edit_term(g, text("id"), &edit, now_ms())?;
                    log::info!(
                        "Glossary: {} edited{}",
                        term.id,
                        if over { " (override)" } else { "" }
                    );
                    Ok(json!({ "term": term, "override": over }))
                })
            }
            "term-reset" => self.change_slang(|g, user| {
                ensure!(
                    user.remove_override(g, text("id")),
                    "no edits of the glossary term {}",
                    text("id")
                );
                Ok(json!({ "reset": text("id") }))
            }),
            "move" => self.change_slang(|_, user| {
                let ids: Vec<String> = if body["all"].as_bool() == Some(true) {
                    user.moves().into_iter().map(|m| m.alias).collect()
                } else {
                    vec![text("id").to_string()]
                };
                let mut moved = Vec::new();
                for id in &ids {
                    let m = user.apply_move(id)?;
                    log::info!("Slang: {} moved from {} to {}", m.text, m.from, m.to);
                    moved.push(m);
                }
                Ok(json!({ "moved": moved }))
            }),
            _ => bail!("no endpoint POST knowledge/slang/{action}"),
        }
    }

    /// `POST slang/suggest`: what a run would read (`dry_run`), or the run
    /// started as a job
    pub fn suggest(self: &Arc<Self>, body: &[u8]) -> Result<Value, Status> {
        let request: SuggestRequest =
            serde_json::from_slice(body).map_err(|e| anyhow::anyhow!("bad request: {e}"))?;
        let docs = store::read_documents(&self.root)?;
        let plan = {
            let _held = self.slang.lock().unwrap();
            slang::plan(&docs, &UserGlossary::load(&self.root)?, &request.options)
        };
        let auto = request.auto_apply.unwrap_or(self.auto_apply.on);
        let threshold = request
            .threshold
            .unwrap_or(self.auto_apply.threshold)
            .clamp(0.0, 1.0);
        let run = slang::RunOptions {
            parallel: request
                .parallel
                .unwrap_or(slang::DEFAULT_PARALLEL)
                .clamp(1, slang::MAX_PARALLEL),
            auto_apply: auto.then_some(threshold),
        };
        let summary = json!({
            "documents": plan.documents,
            "chars": plan.chars,
            "batches_total": plan.batches_total,
            "batches": plan.batches.len(),
            "chars_run": plan.chars_run,
            "parallel": run.parallel,
            "auto_apply": run.auto_apply.map(|t| (f64::from(t) * 100.0).round() / 100.0),
            "backend": self.translate.detect(),
        });
        if request.dry_run {
            return Ok(summary);
        }
        if plan.batches.is_empty() {
            return Err(anyhow::anyhow!("no community text left to read").into());
        }
        let client = self.translate_client()?;
        let what = format!(
            "Slang suggestions: {} of {} batches",
            plan.batches.len(),
            plan.batches_total
        );
        let job = self.start_job(what, move |knowledge, id| {
            knowledge.run_suggest(id, &client, &plan.batches, run)
        })?;
        Ok(json!({ "plan": summary, "job": job }))
    }

    /// Sends the batches to the model, a few at once (`slang::run`); after
    /// each, its suggestions and what it read go into the user glossary.
    /// The loaded store reads the glossary again at the end.
    fn run_suggest(
        &self,
        id: u64,
        client: &Client,
        batches: &[slang::Batch],
        opts: slang::RunOptions,
    ) -> Result<String> {
        let total = batches.len();
        self.update(id, |job| job.total = Some(total));
        let result = slang::run(
            client,
            &self.root,
            batches,
            opts,
            &self.slang,
            &|| self.cancelled(),
            &|report, line| {
                self.update(id, |job| {
                    job.done = report.batches + report.failed;
                    job.added = report.suggestions();
                    job.lines.push(line.to_string());
                });
            },
        );
        self.glossary_changed()?;
        let report = result?;
        self.update(id, |job| job.summary = Some(report.to_string()));
        Ok(format!("done: {report}"))
    }
}

// ------------------------------------------------- notes, questions, eval

/// The deep eval as the page asks for it
#[derive(Deserialize)]
struct EvalRequest {
    #[serde(default)]
    lang: Option<String>,
    #[serde(default)]
    parallel: Option<usize>,
    #[serde(default)]
    max: Option<usize>,
    #[serde(default)]
    only: Vec<String>,
}

/// Whether an error is the store's lock held by this very process: an
/// import or other job of this lab, whose writes go through the same loaded
/// store as the page's, one at a time
fn held_here(e: &anyhow::Error) -> bool {
    e.downcast_ref::<lock::Busy>()
        .and_then(|busy| busy.holder.as_ref())
        .is_some_and(|h| h.pid == std::process::id() && h.host == lock::host_name())
}

impl Knowledge {
    /// The store's write lock for a small write the page asks for (a note):
    /// taken, or none needed while a job of this lab holds it (see
    /// [`held_here`]), so a note is saved during a long import; another
    /// writer holding it is an error that names it
    fn page_write_lock(&self, program: &str) -> Result<Option<lock::WriteLock>> {
        match lock::acquire(&self.root, program) {
            Ok(held) => Ok(Some(held)),
            Err(e) if held_here(&e) => Ok(None),
            Err(e) => Err(e),
        }
    }

    /// The expert notes, newest first
    pub fn notes(&self) -> Result<Value> {
        Ok(json!({ "dir": notes::dir(&self.root), "notes": notes::list(&self.root)? }))
    }

    /// Indexes a note's document at once and writes the index
    fn index_note(&self, note: &Note) -> Result<()> {
        let loaded = self.loaded()?;
        let mut store = loaded.store.write().unwrap();
        store.add(&note.document(), &loaded.embedder)?;
        store.save()
    }

    /// Writes a note (`POST notes/save`): a new one from the body, or the
    /// note `id` changed, its date today. The file is written first and is
    /// the note from then on; its document is then indexed at once, and with
    /// `"eval": {"file", "id"}` the eval answer it corrects is marked wrong
    /// with the note's id. Answers with the note, whether it was `indexed`,
    /// the eval `entry` as marked, and a `warning` when a step after the
    /// file failed (the note stays saved: `notes::sync` indexes it when the
    /// store loads next).
    pub fn save_note(&self, body: &Value) -> Result<Value> {
        let text = |key: &str| body[key].as_str().unwrap_or_default().trim();
        let list = |key: &str| -> Vec<String> {
            body[key]
                .as_array()
                .map(|a| {
                    a.iter()
                        .filter_map(Value::as_str)
                        .map(str::trim)
                        .filter(|s| !s.is_empty())
                        .map(String::from)
                        .collect()
                })
                .unwrap_or_default()
        };
        ensure!(!text("question").is_empty(), "the note needs a question");
        ensure!(!text("body").is_empty(), "the note needs a body");
        let mut note = match text("id") {
            "" => Note::new(text("question"), text("body")),
            id => {
                let mut note = notes::load(&self.root, id)?;
                note.question = text("question").to_string();
                note.body = text("body").to_string();
                note.date = chrono::Local::now().date_naive();
                note
            }
        };
        if body.get("tags").is_some() {
            note.tags = list("tags");
        }
        if body.get("terms").is_some() {
            note.terms = list("terms");
        }
        if let Some(era) = body.get("era").filter(|e| !e.is_null()) {
            note.era = serde_json::from_value(era.clone()).context("bad era")?;
        }
        for (key, field) in [
            ("version", &mut note.version),
            ("question_id", &mut note.question_id),
            ("from", &mut note.from),
        ] {
            if body.get(key).is_some() {
                *field = Some(text(key).to_string()).filter(|v| !v.is_empty());
            }
        }
        let target = body.get("eval").filter(|t| !t.is_null());
        let _lock = self.page_write_lock("grizzco-lab note")?;
        if note.id.is_empty() {
            note.id = notes::new_id(&self.root, &note.question, note.date);
        }
        notes::save(&self.root, &note)?;
        log::info!("Expert note {} saved", note.id);
        let mut answer = json!(note);
        let mut warnings = Vec::new();
        match self.index_note(&note) {
            Ok(()) => answer["indexed"] = json!(true),
            Err(e) => {
                log::warn!("Expert note {} not indexed: {e:#}", note.id);
                answer["indexed"] = json!(false);
                warnings.push(format!(
                    "not indexed yet ({e:#}); it is indexed when the store loads next"
                ));
            }
        }
        if let Some(target) = target {
            let text = |key: &str| target[key].as_str().unwrap_or_default();
            let marked = self.mark_eval(text("file"), text("id"), |entry| {
                entry.answered.verdict = Some(deep_eval::Verdict::Wrong);
                entry.note = Some(note.id.clone());
                Ok(())
            });
            match marked {
                Ok(entry) => answer["entry"] = json!(entry),
                Err(e) => warnings.push(format!("the answer was not marked ({e:#})")),
            }
        }
        if !warnings.is_empty() {
            answer["warning"] = json!(warnings.join("; "));
        }
        Ok(answer)
    }

    /// Removes a note and its document (`POST notes/delete`)
    pub fn delete_note(&self, id: &str) -> Result<Value> {
        let _lock = self.page_write_lock("grizzco-lab note")?;
        ensure!(notes::remove(&self.root, id)?, "no note {id}");
        let loaded = self.loaded()?;
        let mut store = loaded.store.write().unwrap();
        store.delete(&cuttlefish::doc::doc_id(&notes::doc_key(id)))?;
        store.save()?;
        log::info!("Expert note {id} deleted");
        Ok(json!({ "deleted": id }))
    }

    /// The deep question bank, with the notes that answer its questions
    pub fn questions(&self) -> Result<Value> {
        let bank = questions::Bank::seed().with_references(&notes::list(&self.root)?);
        Ok(json!({
            "categories": questions::CATEGORIES,
            "counts": bank.counts(),
            "questions": bank.questions,
        }))
    }

    /// Starts the deep eval as a job (`POST eval/deep`)
    pub fn eval_deep(self: &Arc<Self>, body: &[u8]) -> Result<Value, Status> {
        let request: EvalRequest =
            serde_json::from_slice(body).map_err(|e| anyhow::anyhow!("bad request: {e}"))?;
        let client = self.client()?;
        let opts = deep_eval::Options {
            lang: request
                .lang
                .filter(|l| l == "zh")
                .unwrap_or_else(|| "en".to_string()),
            parallel: request
                .parallel
                .unwrap_or(deep_eval::DEFAULT_PARALLEL)
                .clamp(1, deep_eval::MAX_PARALLEL),
            max: request.max,
            only: request.only,
            k: K,
        };
        let bank = questions::Bank::seed();
        let count = deep_eval::pick(&bank, &opts).len();
        if count == 0 {
            return Err(anyhow::anyhow!("no question to ask").into());
        }
        let out = deep_eval::new_file(&self.root, chrono::Utc::now());
        let file = out
            .file_name()
            .unwrap_or_default()
            .to_string_lossy()
            .into_owned();
        let what = format!("Deep questions: {count} in {}", opts.lang);
        let job = self.start_job(what, move |knowledge, id| {
            knowledge.log(id, "loading the knowledge store".to_string());
            let loaded = knowledge.loaded()?;
            knowledge.update(id, |job| job.total = Some(count));
            let summary = deep_eval::run(
                deep_eval::Asker {
                    store: &loaded.store,
                    embedder: &loaded.embedder,
                    client: &client,
                    library: &knowledge.library,
                },
                &bank,
                &opts,
                &out,
                &|| knowledge.cancelled(),
                &mut |done, _, entry| {
                    let answered = &entry.answered;
                    let line = match &answered.error {
                        Some(e) => format!("{}: failed: {e}", entry.id),
                        None => format!(
                            "{}: {}",
                            entry.id,
                            answered.answer.chars().take(160).collect::<String>()
                        ),
                    };
                    knowledge.update(id, |job| {
                        job.done = done;
                        job.added += answered.error.is_none() as usize;
                        job.lines.push(line);
                    });
                },
            )?;
            knowledge.update(id, |job| job.summary = Some(file.clone()));
            ensure!(
                !summary.stopped,
                "stopped: {summary}; the answers so far are in {file}"
            );
            Ok(format!("done: {summary}; answers in {file}"))
        })?;
        Ok(json!(job))
    }

    /// The eval files, or one file's entries (`GET eval`, `GET eval?file=`)
    pub fn eval(&self, file: &str) -> Result<Value> {
        if file.is_empty() {
            return Ok(
                json!({ "dir": deep_eval::dir(&self.root), "files": deep_eval::list(&self.root) }),
            );
        }
        deep_eval::check_file(file)?;
        let entries = deep_eval::read(&deep_eval::dir(&self.root).join(file))?;
        Ok(json!({ "file": file, "entries": entries }))
    }

    /// Changes an entry of an eval file under the eval lock
    /// (`deep_eval::update`)
    fn mark_eval(
        &self,
        file: &str,
        id: &str,
        change: impl FnOnce(&mut deep_eval::Entry) -> Result<()>,
    ) -> Result<deep_eval::Entry> {
        let _held = self.eval.lock().unwrap();
        deep_eval::update(&self.root, file, id, change)
    }

    /// Records a verdict on an eval answer (`POST eval/mark`): the first
    /// answer, or with `again` the answer asked again at that index
    pub fn eval_mark(&self, body: &Value) -> Result<Value> {
        let text = |key: &str| body[key].as_str().unwrap_or_default();
        let verdict = match body.get("verdict") {
            Some(v) if !v.is_null() => {
                Some(serde_json::from_value(v.clone()).context("verdict is good or wrong")?)
            }
            _ => None,
        };
        let again = body["again"].as_u64().map(|i| i as usize);
        let _held = self.eval.lock().unwrap();
        let entry = deep_eval::mark(
            &self.root,
            text("file"),
            text("id"),
            verdict,
            again,
            body["note"].as_str(),
        )?;
        Ok(json!(entry))
    }

    /// Starts asking an eval question again (`POST eval/ask` with `{"file",
    /// "id"}`) on a thread (`{"job"}`: the page asks `GET answer?job=`):
    /// the entry and a model backend are checked at once, the rest is
    /// [`Knowledge::ask_again`]
    pub fn eval_ask(self: &Arc<Self>, body: Value) -> Result<Value, Status> {
        let text = |key: &str| String::from(body[key].as_str().unwrap_or_default());
        let (file, id) = (text("file"), text("id"));
        deep_eval::entry(&self.root, &file, &id)?;
        self.client()?;
        let knowledge = Arc::clone(self);
        let what = format!("Cuttlefish asking {id} of {file} again");
        Ok(self
            .answers
            .start(what, move || knowledge.ask_again(&file, &id)))
    }

    /// Asks an eval question again, as it was asked, over the store as it is
    /// now, the expert notes first; the answer joins the entry's `again`
    /// and the entry is answered. The model is asked outside the eval lock.
    fn ask_again(&self, file: &str, id: &str) -> Result<Value, Status> {
        let entry = deep_eval::entry(&self.root, file, id)?;
        let client = self.client()?;
        let loaded = self.loaded()?;
        let asker = deep_eval::Asker {
            store: &loaded.store,
            embedder: &loaded.embedder,
            client: &client,
            library: &self.library,
        };
        let again = deep_eval::ask_again(asker, K, &entry);
        if let Some(e) = &again.error {
            log::warn!("Asking {id} again failed: {e}");
        }
        let entry = self.mark_eval(file, id, |entry| {
            entry.again.push(again);
            Ok(())
        })?;
        Ok(json!(entry))
    }
}

// ------------------------------------------------------------------ HTTP

impl Knowledge {
    /// Answer a `GET` under `/api/cuttlefish/knowledge/`
    pub fn get(
        self: &Arc<Self>,
        path: &str,
        query: &HashMap<String, String>,
    ) -> Result<Value, Status> {
        let text = |key: &str| query.get(key).map(String::as_str).unwrap_or_default();
        let k = || text("k").parse().unwrap_or(K);
        match path {
            "stats" => self.panel("stats"),
            "model" => Ok(self.model()),
            "usage" => Ok(self.usage_days()?),
            "search" => Ok(self.search(text("q"), k())?),
            "documents" => self.panel("documents"),
            "overview" => self.panel("overview"),
            "glossary" => self.glossary(text("q")),
            "terms" => self.terms(text("q")),
            "slang" => self.slang(),
            "assets" => self.assets(text("q"), text("folder")),
            "inbox" => self.panel("inbox"),
            "reports" => Ok(json!({ "reports": inbox::reports(&self.root, REPORTS_SHOWN) })),
            "report" => Ok(json!(inbox::report(&self.root, text("id"))?)),
            "jobs" => Ok(self.jobs()),
            "notes" => Ok(self.notes()?),
            "note" => Ok(json!(notes::load(&self.root, text("id"))?)),
            "questions" => Ok(self.questions()?),
            "eval" => Ok(self.eval(text("file"))?),
            _ => Err(Status(
                StatusCode::NOT_FOUND,
                anyhow::anyhow!("no endpoint knowledge/{path}"),
            )),
        }
    }

    /// Answer a `POST` under `/api/cuttlefish/knowledge/`
    pub fn post(self: &Arc<Self>, path: &str, body: &[u8]) -> Result<Value, Status> {
        let answer = self.post_change(path, body);
        // What the folder holds may have changed: the panels are made again
        // when next asked for
        self.changed();
        answer
    }

    /// A `POST` under `/api/cuttlefish/knowledge/`, as [`Knowledge::post`]
    /// answers it
    fn post_change(self: &Arc<Self>, path: &str, body: &[u8]) -> Result<Value, Status> {
        let json_body = || -> Result<Value, Status> {
            serde_json::from_slice(body).map_err(|e| anyhow::anyhow!("bad JSON: {e}").into())
        };
        match path {
            "ingest" => {
                let request: IngestRequest =
                    serde_json::from_slice(body).map_err(|e| anyhow::anyhow!("bad import: {e}"))?;
                Ok(json!(self.ingest(request)?))
            }
            "cancel" => {
                self.cancel();
                Ok(self.jobs())
            }
            "delete" => {
                let body = json_body()?;
                let ids: Vec<String> = serde_json::from_value(body["ids"].clone())
                    .map_err(|e| anyhow::anyhow!("bad ids: {e}"))?;
                Ok(self.delete(&ids)?)
            }
            "slang/suggest" => self.suggest(body),
            _ if path.starts_with("slang/") => {
                Ok(self.post_slang(&path["slang/".len()..], &json_body()?)?)
            }
            "notes/save" => Ok(self.save_note(&json_body()?)?),
            "notes/delete" => {
                let body = json_body()?;
                Ok(self.delete_note(body["id"].as_str().unwrap_or_default())?)
            }
            "eval/deep" => self.eval_deep(body),
            "eval/mark" => Ok(self.eval_mark(&json_body()?)?),
            "eval/ask" => self.eval_ask(json_body()?),
            _ => Err(Status(
                StatusCode::NOT_FOUND,
                anyhow::anyhow!("no endpoint POST knowledge/{path}"),
            )),
        }
    }
}

/// A JSON error answer
fn error_response(status: StatusCode, e: &anyhow::Error) -> Response<Vec<u8>> {
    Response::builder()
        .status(status)
        .header("content-type", "application/json")
        .body(
            json!({ "error": format!("{e:#}") })
                .to_string()
                .into_bytes(),
        )
        .unwrap()
}

/// Streams an upload's body to the writer thread
async fn upload(
    knowledge: Arc<Knowledge>,
    rel: String,
    mut body: impl Stream<Item = Result<impl Buf, warp::Error>> + Unpin,
) -> Response<Vec<u8>> {
    let (tx, rx) = tokio::sync::mpsc::channel(8);
    let path = rel.clone();
    // Named for the exit while the file is written
    let busy = crate::exit::Busy::new(format!("POST /api/cuttlefish/knowledge/upload?path={rel}"));
    let writer = tokio::task::spawn_blocking(move || {
        let _busy = busy;
        let written = knowledge.write_upload(&path, rx);
        // The inbox holds one more file
        if written.is_ok() {
            knowledge.changed();
        }
        written
    });
    let mut complete = true;
    while let Some(chunk) = body.next().await {
        let sent = match chunk {
            Ok(mut buf) => {
                tx.send(Some(buf.copy_to_bytes(buf.remaining()).to_vec()))
                    .await
            }
            Err(_) => {
                complete = false;
                break;
            }
        };
        if sent.is_err() {
            // The writer stopped; its error is the answer
            break;
        }
    }
    if complete {
        let _ = tx.send(None).await;
    }
    drop(tx);
    match writer.await {
        Ok(Ok(bytes)) => {
            log::info!("Uploaded {rel} into the inbox ({bytes} bytes)");
            Response::builder()
                .header("content-type", "application/json")
                .body(
                    json!({ "path": rel, "bytes": bytes })
                        .to_string()
                        .into_bytes(),
                )
                .unwrap()
        }
        Ok(Err(e)) => error_response(StatusCode::BAD_REQUEST, &e),
        Err(e) => error_response(StatusCode::INTERNAL_SERVER_ERROR, &anyhow::anyhow!("{e}")),
    }
}

/// Routes that do not answer JSON from whole bodies: `POST upload?path=`
/// (streamed into the inbox) and `GET thumb?id=` (an image)
pub fn routes(knowledge: Arc<Knowledge>) -> BoxedFilter<(Response<Vec<u8>>,)> {
    let base = || {
        warp::path("api")
            .and(warp::path("cuttlefish"))
            .and(warp::path("knowledge"))
    };
    let uploader = Arc::clone(&knowledge);
    let upload = warp::post()
        .and(base())
        .and(warp::path("upload"))
        .and(warp::path::end())
        .and(warp::query::<HashMap<String, String>>())
        .and(warp::body::content_length_limit(MAX_UPLOAD))
        .and(warp::body::stream())
        .then(move |query: HashMap<String, String>, body| {
            let knowledge = Arc::clone(&uploader);
            let rel = query.get("path").cloned().unwrap_or_default();
            async move { upload(knowledge, rel, Box::pin(body)).await }
        });
    let thumb = warp::get()
        .and(base())
        .and(warp::path("thumb"))
        .and(warp::path::end())
        .and(warp::query::<HashMap<String, String>>())
        .then(move |query: HashMap<String, String>| {
            let knowledge = Arc::clone(&knowledge);
            async move {
                let id = query.get("id").cloned().unwrap_or_default();
                let what = format!("GET /api/cuttlefish/knowledge/thumb?id={id}");
                let made = crate::exit::blocking(what, move || knowledge.thumbnail(&id)).await;
                match made {
                    Ok(Ok((bytes, media_type))) => Response::builder()
                        .header("content-type", media_type)
                        .header("cache-control", "private, max-age=86400")
                        // An SVG opened on its own runs no scripts
                        .header(
                            "content-security-policy",
                            "default-src 'none'; style-src 'unsafe-inline'",
                        )
                        .body(bytes)
                        .unwrap(),
                    Ok(Err(Status(status, e))) => error_response(status, &e),
                    Err(e) => {
                        error_response(StatusCode::INTERNAL_SERVER_ERROR, &anyhow::anyhow!("{e}"))
                    }
                }
            }
        });
    upload.or(thumb).unify().boxed()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn request(json: &str) -> Result<IngestRequest> {
        Ok(serde_json::from_str(json)?)
    }

    #[test]
    fn ingest_requests() {
        let mut r = request(
            r#"{"kind": "web", "urls": [" https://a.example/x ", ""], "meta": {"source": "guide", "license": "CC BY"}}"#,
        )
        .unwrap();
        assert_eq!(r.check().unwrap(), "Page https://a.example/x");
        let Source::Web(web) = &r.source else {
            panic!("not web")
        };
        assert_eq!(web.urls, ["https://a.example/x"]);
        assert_eq!(web.max_pages, 200);
        assert_eq!(r.meta.license.as_deref(), Some("CC BY"));

        let mut w = request(
            r#"{"kind": "wiki", "start": [" https://wiki.example/wiki/Category:Salmon_Run ", ""], "depth": 1, "exclude": ["Category:Mechanics"], "dry_run": true}"#,
        )
        .unwrap();
        assert_eq!(
            w.check().unwrap(),
            "Dry run: Wiki https://wiki.example/wiki/Category:Salmon_Run"
        );
        let Source::Wiki(spec) = &w.source else {
            panic!("not a wiki")
        };
        assert_eq!((spec.depth, spec.max_pages), (1, 500));
        // A title alone needs the api
        assert!(
            request(r#"{"kind": "wiki", "start": ["Category:Salmon Run"]}"#)
                .unwrap()
                .check()
                .is_err()
        );
        assert!(
            request(
                r#"{"kind": "wiki", "start": ["Salmon Run"], "api": "https://w.example/w/api.php"}"#
            )
            .unwrap()
            .check()
            .is_ok()
        );
        let mut site = request(
            r#"{"kind": "site", "start": "https://s.example/", "skip": ["/map/", " "], "max_pages": 30}"#,
        )
        .unwrap();
        assert_eq!(site.check().unwrap(), "Site https://s.example/");
        let Source::Site(spec) = &site.source else {
            panic!("not a site")
        };
        assert_eq!(spec.skip, ["/map/"]);
        assert!(
            request(r#"{"kind": "site", "start": "s.example"}"#)
                .unwrap()
                .check()
                .is_err()
        );
        assert!(request(r#"{"kind": "web"}"#).unwrap().check().is_err());
        let mut lean = request(r#"{"kind": "leanny", "dry_run": true}"#).unwrap();
        assert_eq!(
            lean.check().unwrap(),
            "Dry run: Game data (Lean's datamine)"
        );
        assert!(matches!(
            lean.source,
            Source::Leanny {
                dry_run: true,
                weapons: true
            }
        ));
        let mut lean = request(r#"{"kind": "leanny", "weapons": false}"#).unwrap();
        assert_eq!(lean.check().unwrap(), "Game data (Lean's datamine)");
        let mut wiki = request(r#"{"kind": "overfishing", "dry_run": true}"#).unwrap();
        assert_eq!(
            wiki.check().unwrap(),
            "Dry run: Overfishing Wiki (サーモンランNW乱獲Wiki)"
        );
        assert_eq!(wiki.source, Source::Overfishing { dry_run: true });
        let wiki = request(r#"{"kind": "overfishing"}"#).unwrap();
        assert_eq!(wiki.source, Source::Overfishing { dry_run: false });
        assert!(
            request(r#"{"kind": "web", "urls": ["file:///etc/passwd"]}"#)
                .unwrap()
                .check()
                .is_err()
        );

        let mut yt = request(r#"{"kind": "youtube", "url": "https://youtu.be/x"}"#).unwrap();
        assert_eq!(yt.check().unwrap(), "YouTube https://youtu.be/x");
        assert_eq!(
            yt.source,
            Source::Youtube {
                url: "https://youtu.be/x".into(),
                max: None
            }
        );

        let mut files = request(r#"{"kind": "file", "paths": ["/a/guide.md"]}"#).unwrap();
        assert_eq!(files.check().unwrap(), "Files guide.md");
        assert!(
            request(r#"{"kind": "file", "paths": ["guide.md"]}"#)
                .unwrap()
                .check()
                .is_err()
        );
        let mut export =
            request(r#"{"kind": "discord-export", "paths": ["/x/vod.json"], "whole": true}"#)
                .unwrap();
        assert!(export.check().is_ok());

        let mut bot = request(r#"{"kind": "discord-bot", "channels": ["123", " "]}"#).unwrap();
        assert!(bot.check().is_ok());
        assert_eq!(
            bot.source,
            Source::DiscordBot {
                channels: vec!["123".into()],
                threads: true
            }
        );
        assert!(
            request(r#"{"kind": "discord-bot", "channels": ["abc"]}"#)
                .unwrap()
                .check()
                .is_err()
        );
        assert!(request(r#"{"kind": "twitter"}"#).is_err());
    }

    #[test]
    fn glossary_without_the_model() {
        let dir = std::env::temp_dir().join(format!("procon-knowledge-{}", std::process::id()));
        let cache =
            std::env::temp_dir().join(format!("procon-knowledge-cache-{}", std::process::id()));
        let knowledge = Knowledge::new(dir.clone(), cache.clone(), Settings::default(), None);
        // None kept yet: 202 while a thread makes it
        let first = knowledge.glossary("Steelhead").err().map(|s| s.0);
        assert_eq!(first, Some(StatusCode::ACCEPTED));
        knowledge.glossaries().wait().unwrap();
        let found = knowledge.glossary("Steelhead").unwrap();
        assert_eq!(found["terms"][0]["id"], "steelhead");
        assert!(found["size"].as_u64().unwrap() > 10);
        let mentioned = knowledge.glossary("the Steelhead and the Stinger").unwrap();
        assert_eq!(mentioned["terms"].as_array().unwrap().len(), 2);
        assert_eq!(knowledge.glossary("").unwrap()["terms"], json!([]));
        // Nothing was written into the knowledge folder; the glossary is
        // kept in the local cache
        assert!(!dir.exists());
        assert!(cache.join(GLOSSARY_FILE).is_file());
        std::fs::remove_dir_all(&cache).unwrap();
    }

    #[test]
    fn the_glossary_is_kept_and_made_again_after_changes() {
        let dir = std::env::temp_dir().join(format!("procon-glossaries-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let root = dir.join("knowledge");
        std::fs::create_dir_all(&root).unwrap();
        let knowledge = Knowledge::new(root.clone(), dir.join("cache"), Settings::default(), None);
        let seed = knowledge.glossaries().wait().unwrap().glossary.terms.len();
        // An alias taught by hand in the user file: seen once the files are
        // looked at again
        std::fs::write(
            root.join(slang::FILE),
            "[[alias]]\nid = \"a1\"\nterm = \"maws\"\nterm_name = \"Maws\"\ntext = \"shark\"\nlang = \"en\"\nstatus = \"approved\"\nsource = \"user\"\ncreated_ms = 1\n",
        )
        .unwrap();
        let now = knowledge.glossaries().current().unwrap();
        assert_eq!(now.glossary.lookup("shark").unwrap().id, "maws");
        assert_eq!(now.user.aliases.len(), 1);
        assert_eq!(now.glossary.terms.len(), seed);
        // A later run answers with the local copy, the same glossary
        let again = Knowledge::new(root.clone(), dir.join("cache"), Settings::default(), None);
        let (kept, _) = again.glossary_kept().unwrap();
        assert_eq!(kept.glossary, now.glossary);
        assert_eq!(kept.user, now.user);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn panels_answer_at_once_and_are_made_again_after_changes() {
        let dir = std::env::temp_dir().join(format!("procon-panels-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let root = dir.join("knowledge");
        std::fs::create_dir_all(root.join(inbox::INBOX)).unwrap();
        std::fs::write(root.join(inbox::INBOX).join("eggs.md"), "# Eggs").unwrap();
        let open = || {
            Arc::new(Knowledge::new(
                root.clone(),
                dir.join("cache"),
                Settings::default(),
                None,
            ))
        };
        // The panel as made, once its thread is done
        let settled = |knowledge: &Arc<Knowledge>, name| {
            let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
            loop {
                let idle = !knowledge.panels.state.lock().unwrap().running;
                if idle && let Ok(answer) = knowledge.panel(name) {
                    return answer;
                }
                assert!(std::time::Instant::now() < deadline, "never made");
                std::thread::sleep(std::time::Duration::from_millis(10));
            }
        };
        let knowledge = open();
        // None made yet: 202 at once, while a thread makes them
        let first = knowledge.panel("inbox").err().map(|s| s.0);
        assert_eq!(first, Some(StatusCode::ACCEPTED));
        let inbox = settled(&knowledge, "inbox");
        assert_eq!(
            (inbox["files"].as_u64(), inbox["refreshing"].as_bool()),
            (Some(1), Some(false))
        );
        let stats = settled(&knowledge, "stats");
        assert_eq!(
            (stats["documents"].as_u64(), stats["chunks"].as_u64()),
            (Some(0), Some(0))
        );
        assert!(stats["glossary_terms"].as_u64().unwrap() > 10);
        assert!(
            settled(&knowledge, "overview")["glossary"]["terms"]
                .as_u64()
                .unwrap()
                > 10
        );
        // A change by the lab: the panel as kept at once, then made again
        std::fs::write(root.join(inbox::INBOX).join("waves.md"), "# Waves").unwrap();
        knowledge.changed();
        let kept = knowledge.panel("inbox").ok().unwrap();
        assert_eq!(
            (kept["files"].as_u64(), kept["refreshing"].as_bool()),
            (Some(1), Some(true))
        );
        assert_eq!(settled(&knowledge, "inbox")["files"], 2);
        // A later run answers with the local copy at once, and reads again
        let again = open();
        let copy = again.panel("inbox").ok().unwrap();
        assert_eq!(
            (copy["files"].as_u64(), copy["refreshing"].as_bool()),
            (Some(2), Some(true))
        );
        assert_eq!(settled(&again, "inbox")["files"], 2);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn slang_is_taught_edited_and_planned() {
        let dir = std::env::temp_dir().join(format!("procon-slang-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let knowledge = Arc::new(Knowledge::new(
            dir.clone(),
            dir.join("cache"),
            Settings::default(),
            None,
        ));
        let post = |path: &str, body: Value| knowledge.post(path, body.to_string().as_bytes());
        let added = post(
            "slang/add",
            json!({"term": "Maws", "text": "shark", "lang": "en", "note": "its fin"}),
        )
        .ok()
        .unwrap();
        let id = added["id"].as_str().unwrap().to_string();
        assert_eq!(added["source"], "user");
        // Looked up, found in sentences and searched from now on
        assert_eq!(
            knowledge.glossary("shark").unwrap()["terms"][0]["id"],
            "maws"
        );
        assert_eq!(
            knowledge.glossary("the shark again").unwrap()["terms"][0]["id"],
            "maws"
        );
        assert_eq!(knowledge.terms("shar").unwrap()["terms"][0]["id"], "maws");
        let listed = knowledge.slang().unwrap();
        assert_eq!(listed["aliases"][0]["term_forms"]["en"][0], "Maws");
        assert_eq!(listed["pending"], 0);
        // Errors answer 400
        let bad = post(
            "slang/add",
            json!({"term": "Maws", "text": "Maws", "lang": "en"}),
        );
        assert_eq!(bad.err().map(|s| s.0), Some(StatusCode::BAD_REQUEST));
        let edited = post("slang/edit", json!({"id": id, "note": "fin"}))
            .ok()
            .unwrap();
        assert_eq!(edited["note"], "fin");
        assert!(dir.join(slang::FILE).is_file());
        post("slang/delete", json!({"id": id})).ok().unwrap();
        assert!(knowledge.glossary("shark").unwrap()["terms"][0].is_null());
        // A dry run over a store without documents reads nothing
        let dry = post("slang/suggest", json!({"dry_run": true, "all": true}))
            .ok()
            .unwrap();
        assert_eq!(
            (dry["documents"].as_u64(), dry["batches"].as_u64()),
            (Some(0), Some(0))
        );
        assert_eq!(
            (dry["parallel"].as_u64(), dry["auto_apply"].as_f64()),
            (Some(3), Some(0.6))
        );

        // A new term claims an alias approved for the Flyfish: it moves
        post(
            "slang/add",
            json!({"term": "Flyfish", "text": "missiles", "lang": "en"}),
        )
        .ok()
        .unwrap();
        let mut user = UserGlossary::load(&dir).unwrap();
        user.terms.push(slang::UserTerm {
            id: "flyfish-missiles".into(),
            name: "Flyfish missiles".into(),
            status: AliasStatus::Pending,
            ..slang::UserTerm::default()
        });
        user.aliases.push(slang::UserAlias {
            id: "s1".into(),
            term: "flyfish-missiles".into(),
            term_name: "Flyfish missiles".into(),
            lang: "en".into(),
            text: "missiles".into(),
            status: AliasStatus::Pending,
            ..slang::UserAlias::default()
        });
        user.save(&dir).unwrap();
        // An edit from outside shows once the lab looked at the files again
        // (on a request, at most every 10 s); here at once
        knowledge.glossaries().current().unwrap();
        let listed = knowledge.slang().unwrap();
        assert_eq!(listed["pending"], 2);
        assert_eq!(listed["terms"][0]["aliases"], json!(["missiles"]));
        assert_eq!(
            listed["aliases"][0]["term_forms"]["en"][0],
            "Flyfish missiles"
        );
        assert_eq!(listed["aliases"][0]["term_status"], "pending");
        // Offered once the new term is approved
        assert_eq!(listed["moves"], json!([]));
        post(
            "slang/term",
            json!({"id": "flyfish-missiles", "status": "approved"}),
        )
        .ok()
        .unwrap();
        assert_eq!(
            knowledge.slang().unwrap()["moves"][0]["to"],
            "flyfish-missiles"
        );
        let moved = post("slang/move", json!({"all": true})).ok().unwrap();
        assert_eq!(moved["moved"][0]["from"], "flyfish");
        assert_eq!(
            knowledge.glossary("missiles").unwrap()["terms"][0]["id"],
            "flyfish-missiles"
        );
        // Undone: rejected, no longer a name
        post("slang/undo", json!({"id": "flyfish-missiles"}))
            .ok()
            .unwrap();
        assert!(knowledge.glossary("missiles").unwrap()["terms"][0].is_null());
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn translates_from_the_glossary_without_a_key() {
        let g = Glossary::seed();
        // A bare term: its entry and its name in the target language
        let t = translate_with(&g, None, " 熊刷 ", "en").unwrap();
        assert!(t.term);
        assert_eq!(t.terms[0].id, "grizzco-roller");
        assert_eq!(t.translation.as_deref(), Some("Grizzco Roller"));
        assert_eq!(t.explanation, None);
        assert!(t.needs_key);
        // The glossary has no Chinese name for it: nothing without the model
        let t = translate_with(&g, None, "shore run", "zh").unwrap();
        assert!(t.term);
        assert_eq!(t.translation, None);
        // A sentence: the terms it mentions, the translation left to the model
        let t = translate_with(&g, None, "我刚拿的熊刷，不应该上柱子拍的", "en").unwrap();
        assert!(!t.term);
        let ids: Vec<_> = t.terms.iter().map(|t| t.id.as_str()).collect();
        assert_eq!(ids, ["grizzco-roller", "fish-stick"]);
        assert_eq!(t.translation, None);
        assert!(t.needs_key);
        let written = serde_json::to_value(&t).unwrap();
        assert!(written.get("translation").is_none());
        assert!(translate_with(&g, None, "  ", "en").is_err());
        assert!(translate_with(&g, None, "x", "en/../").is_err());
    }

    #[test]
    fn imports_wait_for_the_store_lock() {
        let root =
            std::env::temp_dir().join(format!("procon-knowledge-lock-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let held = lock::acquire(&root, "cuttlefish ingest").unwrap();
        let knowledge = Arc::new(Knowledge::new(
            root.clone(),
            root.join("cache"),
            Settings::default(),
            None,
        ));
        let job = knowledge
            .ingest(request(r#"{"kind": "youtube", "url": "https://youtu.be/x"}"#).unwrap())
            .expect("the job starts");
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
        let error = loop {
            let jobs = knowledge.jobs.lock().unwrap().clone();
            let j = jobs.iter().find(|j| j.id == job.id).unwrap();
            if j.state != JobState::Running {
                assert_eq!(j.state, JobState::Failed);
                break j.error.clone().unwrap();
            }
            assert!(std::time::Instant::now() < deadline, "the job never ended");
            std::thread::sleep(std::time::Duration::from_millis(20));
        };
        assert!(
            error.starts_with("the knowledge store is being written by cuttlefish ingest pid "),
            "{error}"
        );
        assert!(error.contains("delete "), "{error}");
        // Deleting waits the same
        let e = knowledge.delete(&["x".to_string()]).unwrap_err();
        assert!(e.to_string().contains("being written by"), "{e}");
        // A note does not wait for a job of this lab: the lock is held
        // here, and the note goes through the same loaded store
        assert!(held_here(&lock::acquire(&root, "x").unwrap_err()));
        assert!(
            knowledge
                .page_write_lock("grizzco-lab note")
                .unwrap()
                .is_none()
        );
        // Another machine's writer it waits for, and says who
        drop(held);
        std::fs::write(
            root.join(lock::FILE),
            serde_json::to_vec(&lock::Holder {
                pid: 1,
                program: "cuttlefish ingest".into(),
                host: "laptop-elsewhere".into(),
                since: chrono::Utc::now(),
            })
            .unwrap(),
        )
        .unwrap();
        let e = knowledge.page_write_lock("grizzco-lab note").unwrap_err();
        assert!(!held_here(&e));
        assert!(e.to_string().contains("on laptop-elsewhere"), "{e}");
        std::fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn jobs_run_one_at_a_time() {
        let knowledge = Knowledge::new(
            PathBuf::from("/nonexistent"),
            PathBuf::from("/nonexistent/cache"),
            Settings::default(),
            None,
        );
        knowledge.jobs.lock().unwrap().push(IngestJob {
            id: 1,
            what: "x".into(),
            state: JobState::Running,
            added: 0,
            done: 0,
            total: None,
            lines: Vec::new(),
            error: None,
            started_ms: 0,
            finished_ms: None,
            report: None,
            summary: None,
            stopping: false,
        });
        let knowledge = Arc::new(knowledge);
        let started = knowledge
            .ingest(request(r#"{"kind": "youtube", "url": "https://youtu.be/x"}"#).unwrap());
        assert_eq!(started.err().map(|s| s.0), Some(StatusCode::CONFLICT));
        knowledge.update(1, |job| {
            job.lines = (0..LOG_LINES + 5).map(|i| i.to_string()).collect()
        });
        let jobs = knowledge.jobs();
        assert_eq!(
            jobs["jobs"][0]["lines"].as_array().unwrap().len(),
            LOG_LINES
        );
        assert_eq!(jobs["jobs"][0]["lines"][0], "5");
    }

    #[test]
    fn credits_name_lean_and_the_overfishing_wiki() {
        let doc = |source: SourceKind, url: &str| {
            let mut d = Document::new(source, url, "x".to_string(), "text".to_string());
            d.url = Some(url.to_string());
            d
        };
        assert!(credits(&[doc(SourceKind::Wiki, "https://splatoonwiki.org/wiki/X")]).is_empty());
        let docs = [
            doc(SourceKind::GameData, "leanny:enemy/x"),
            doc(SourceKind::Wiki, "https://nw.overfishing.wiki/%E3%83%9B"),
            doc(SourceKind::Wiki, "https://nw.overfishing.wiki/%E3%83%90"),
        ];
        let c = credits(&docs);
        assert_eq!(c.len(), 2);
        assert_eq!(
            (c[0]["unit"].as_str(), c[0]["documents"].as_u64()),
            (Some("cards"), Some(1))
        );
        assert_eq!(c[1]["name"], overfishing::NAME);
        assert_eq!(
            (c[1]["unit"].as_str(), c[1]["documents"].as_u64()),
            (Some("pages"), Some(2))
        );
        assert_eq!(c[1]["url"], "https://nw.overfishing.wiki/");
    }

    #[test]
    fn spending_is_summed_per_day_from_the_local_log() {
        let dir = std::env::temp_dir().join(format!("procon-usage-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let cache = dir.join("cache");
        let knowledge = Arc::new(Knowledge::new(
            dir.join("knowledge"),
            cache.clone(),
            Settings::default(),
            None,
        ));
        // The chat at max effort with the web, the translator lighter
        let model = knowledge.model();
        assert_eq!(model["effort"], "max");
        assert_eq!(model["web"], true);
        assert_eq!(knowledge.translate.effort, cuttlefish::llm::LIGHT_EFFORT);
        let none = knowledge.get("usage", &HashMap::new()).unwrap();
        assert_eq!(none["days"], json!([]));
        let call = |t_ms: u64, cost: Option<f64>| usage::Line {
            t_ms,
            model: String::from("claude-opus-5-5"),
            effort: Some(String::from("max")),
            stop: Some(String::from("end_turn")),
            usage: usage::Usage {
                input: 100,
                output: 20,
                cache_read: 1000,
                calls: 1,
                cost_usd: cost,
                ..usage::Usage::default()
            },
        };
        let file = cache.join(usage::FILE);
        usage::append(&file, &call(1_790_000_000_000, Some(0.25))).unwrap();
        usage::append(&file, &call(1_790_000_060_000, None)).unwrap();
        let days = knowledge.get("usage", &HashMap::new()).unwrap();
        assert_eq!(days["days"].as_array().unwrap().len(), 1);
        assert_eq!(days["days"][0]["calls"], 2);
        assert_eq!(days["days"][0]["unpriced"], 1);
        assert_eq!(days["total"]["cost_usd"], 0.25);
        assert_eq!(days["total"]["cache_read"], 2000);
        assert_eq!(days["unpriced"], 1);
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
