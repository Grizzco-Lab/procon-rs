//! Cuttlefish: an AI reviewer for Splatoon 3 Salmon Run gameplay, with a
//! knowledge store far larger than a model's context.
//!
//! Sources are imported as [`doc::Document`]s (web pages through [`crawl`]
//! and [`html`], whole wiki topics and sites through [`wiki`], the Japanese
//! Overfishing Wiki through [`overfishing`] (a PukiWiki, read by
//! [`pukiwiki`]), Google Docs, Sheets and Slides through
//! [`google`], YouTube transcripts through [`youtube`], Discord
//! conversations through [`discord`], X posts captured from the user's own
//! account through [`x`], Xiaohongshu notes with their comments through
//! [`rednote`], local files through [`mod@file`]), split
//! into chunks ([`chunk`]), embedded ([`embed`]) and indexed ([`index`],
//! with a BM25 keyword index beside it, [`keyword`], for hybrid search) in a
//! data folder ([`store`]); [`ingest`] runs the importers; [`eval`] measures
//! retrieval. A [`glossary`] maps jargon across
//! languages: official names and the slang players use, which the user teaches and approves
//! ([`slang`], with suggestions the model finds in the store). Every source
//! carries the game era it is about ([`game`]).
//! The [`inbox`] takes anything dropped into the data folder: prose becomes
//! documents, multilingual name tables become glossary terms ([`tables`];
//! message folders such as stat.ink's PHP ones through [`messages`] and
//! [`php`]), images an asset catalogue ([`assets`]); the images of the
//! fetched Discord channels are read into text by the model
//! ([`image_text`]), which joins their messages.
//! The #vod-review archive becomes a corpus of reviewed VODs ([`corpus`]),
//! their videos downloaded at 480p ([`corpus_videos`]) and each conversation
//! a review in the lab ([`corpus_reviews`]); each reviewer's comment is
//! a unit of retrieval of its own ([`expert`]), found for a moment through
//! a text summary of it ([`situation`]: controller input, HUD, objects).
//! Lean's Splatoon 3 datamine becomes fact cards of exact game numbers
//! ([`leanny`]), read by players in their units ([`stats`]), and the
//! Eggstra Work events table ([`eggstra`]), which tags the VODs played in
//! them.
//! [`review::Reviewer`] retrieves what is relevant to a moment or question
//! and asks the model through the Anthropic Messages API or the Claude Code
//! CLI ([`llm`], [`claude_cli`]), with the video frames [`sampling`] picks;
//! about a video, a first call writes down what the frames show ([`scene`]),
//! which the answer starts from and keeps.
//! Questions and chats let the model look things up itself instead:
//! read-only [`tools`] over the store (search, open, pedia, thread, names),
//! in the API's tool loop beside Anthropic's web search and web fetch, or
//! served to the CLI as an MCP server ([`mcp`]) by the process that has the
//! store loaded; what each call of the API used and cost is kept with the
//! answer and logged ([`usage`]). The player's own corrections are expert
//! notes ([`notes`]), the most trusted source; a bank of deep questions
//! ([`questions`]) is asked through [`deep_eval`] and the answers reviewed
//! into notes.
//!
//! See the crate README for the design and the `cuttlefish` CLI.

extern crate alloc;

pub mod assets;
pub mod chunk;
pub mod claude_cli;
pub mod corpus;
pub mod corpus_reviews;
pub mod corpus_videos;
pub mod crawl;
pub mod deep_eval;
pub mod discord;
pub mod doc;
pub mod eggstra;
pub mod embed;
pub mod env_file;
pub mod eval;
pub mod expert;
pub mod file;
pub mod game;
pub mod glossary;
pub mod google;
pub mod html;
pub mod image_text;
pub mod inbox;
pub mod index;
pub mod ingest;
pub mod keyword;
pub mod leanny;
pub mod llm;
pub mod lock;
pub mod mcp;
pub mod media;
pub mod messages;
pub mod moments;
pub mod notes;
pub mod overfishing;
pub mod pedia;
pub mod php;
pub mod pukiwiki;
pub mod questions;
pub mod rednote;
pub mod review;
pub mod sampling;
pub mod scene;
pub mod situation;
pub mod slang;
pub mod stats;
pub mod store;
pub mod tables;
pub mod tools;
pub mod usage;
pub mod wiki;
pub mod x;
pub mod youtube;
