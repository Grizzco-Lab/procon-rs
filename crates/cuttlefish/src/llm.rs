//! The model: the Anthropic Messages API over HTTPS, or the Claude Code CLI.
//!
//! A [`Client`] answers a [`Prompt`] through one of two backends. The API
//! is billed to the key read from `ANTHROPIC_API_KEY` only, never written or
//! logged. Requests are built by [`build_body`] (and [`tools_body`] for the
//! agentic path), streamed back as server-sent events and put together by
//! [`message_of_stream`], then read by [`reply_of`]: all pure, so they are
//! tested without the network; the [`Transport`] trait is the only part
//! that talks to the server. The CLI ([`crate::claude_cli`]) runs the
//! locally installed `claude -p` on the user's own Claude subscription
//! instead. [`Backend`] picks; `auto` takes the API when the key is set and
//! the CLI when `claude` is on PATH.
//!
//! Every request to the API asks for adaptive thinking at the configured
//! effort ([`DEFAULT_EFFORT`] for the reviewer, `max`; the scene call at its
//! own, [`SCENE_EFFORT`], through [`Client::send_at`]), streams (a turn at
//! `max` may think for many minutes, and a stream keeps the connection
//! busy) and opts into server-side fallback (`fallbacks: "default"`,
//! [`FALLBACK_BETA`]): a request a safety classifier declines is answered
//! in the same call by the model Anthropic recommends for the refusal's
//! category, and the reply names the model that answered
//! ([`served_model`]). Each call's usage is summed into the reply
//! ([`Usage`], priced at list price) and appended to a local log
//! ([`Settings::usage_log`], [`crate::usage`]).
//!
//! On the agentic path ([`Client::send_with_tools`]) the model looks things
//! up itself with the knowledge tools ([`crate::mcp::Tools`]). On the API
//! that is a tool loop: the tools' definitions (those the MCP server lists,
//! [`api_tool`]) go with the request, and Anthropic's server-side web
//! search and web fetch beside them ([`WEB_SEARCH`], [`WEB_FETCH`]); each
//! `tool_use` block is run through the tools and answered with a
//! `tool_result`, the assistant turn echoed back as it came (thinking
//! blocks with their signatures, search results with their encrypted
//! content; [`echo_content`] drops only what a fallback left behind), until
//! the model ends its turn or [`MAX_ROUNDS`] requests were made. A paused
//! turn (`pause_turn`) is sent back as it came, and the code execution
//! container the web tools' dynamic filtering used goes with the next
//! requests. Prompt caching marks the knowledge tools, the system prompt
//! and a chat's frames, and the request's automatic breakpoint follows the
//! loop's growing tail, so each request reads the one before from the
//! cache. What the server tools did is told to the tools
//! ([`crate::mcp::Tools::heard`]: the page lists it with their calls), and
//! the pages the answer's citations name come with the reply
//! ([`Reply::cited_web`]). The answer's shape, when it has one, is asked
//! for in words ([`schema_in_words`]): structured output does not go with
//! citations, which web results carry.
//!
//! On the CLI the same tools reach `claude -p` as an MCP server through a
//! relay ([`Settings::mcp_relay`]), without the web tools. When the API
//! fails for want of credit or from overload ([`ApiError::wants_cli`]) and
//! the CLI was on PATH, the answer is asked of the CLI instead, and the
//! reply names it.

use crate::claude_cli::Cli;
use crate::mcp::Tools;
use alloc::collections::BTreeMap;
use alloc::string::String;
use alloc::vec::Vec;
use anyhow::{Context, Result, bail, ensure};
use base64::Engine;
use core::str::FromStr;
use core::time::Duration;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::io::Read;
use std::path::PathBuf;

pub use crate::usage::Usage;

/// Messages endpoint
pub const API_URL: &str = "https://api.anthropic.com/v1/messages";
/// API version header
pub const API_VERSION: &str = "2023-06-01";
/// The beta of server-side fallback, which its `"default"` mode needs
pub const FALLBACK_BETA: &str = "server-side-fallback-2026-07-01";
/// Default model, on either backend: the CLI is always told which model to
/// run, so an answer never depends on the CLI's own default
pub const DEFAULT_MODEL: &str = "claude-opus-5-5";
/// Default effort (`low`, `medium`, `high`, `xhigh`, `max`): the player's
/// choice for the reviewer (the chat, questions, reviews of a stretch, the
/// deep eval)
pub const DEFAULT_EFFORT: &str = "max";
/// Effort of the translator (translate, explain) and of the jobs that read
/// community text and images by the hundred (slang suggestions, image
/// text): short tasks, which Claude Opus 5.5's own default level handles as
/// well, quicker and for a fraction of the cost
pub const LIGHT_EFFORT: &str = "medium";
/// Effort of the scene call ([`crate::scene`]), the first look at a video's
/// frames before an answer about them, unless configured
/// ([`Settings::scene_effort`]): `xhigh`, the user's choice (10-20), since
/// at the reviewer's `max` it thought through the whole of a 64K
/// [`MAX_TOKENS`] on 15 frames (2026-10-20: ten minutes, $1.35) and wrote
/// no scene at all
pub const SCENE_EFFORT: &str = "xhigh";
/// Output tokens of one request at most, thinking included: the API counts
/// thinking toward `max_tokens`, the hard ceiling on all a response
/// generates, so a long think leaves no room for the answer under a low
/// one. Claude Opus 5.5's own limit on the synchronous Messages API
/// (128K); only the tokens a response uses are billed
pub const MAX_TOKENS: u32 = 128_000;
/// Requests of one answer on the agentic path at most; the knowledge tools
/// tell the model to answer well before ([`crate::tools::MAX_CALLS`])
pub const MAX_ROUNDS: usize = 60;
/// Times one answer may continue a paused turn (`pause_turn`: a long loop
/// of the server tools)
pub const MAX_PAUSES: usize = 8;
/// Anthropic's web search tool, its newest version: dynamic filtering
/// (Claude filters the results with code before they reach its context)
pub const WEB_SEARCH: &str = "web_search_20260318";
/// Anthropic's web fetch tool, its newest version (dynamic filtering too)
pub const WEB_FETCH: &str = "web_fetch_20260318";
/// Retries of a call that failed with a rate limit, an overload, a server
/// error or a cut connection
const RETRIES: u32 = 2;
/// Longest wait to connect
const CONNECT_TIMEOUT: Duration = Duration::from_secs(30);
/// Longest wait for an answer's headers (a stream starts at once)
const RESPONSE_TIMEOUT: Duration = Duration::from_secs(300);
/// Longest call, its whole stream included: a turn at `max` effort may
/// think for many minutes
pub const CALL_TIMEOUT: Duration = Duration::from_secs(1800);

/// A piece of the user message
#[derive(Clone, Debug, PartialEq)]
pub enum Block {
    /// Text
    Text(String),
    /// A JPEG image
    Jpeg(Vec<u8>),
}

/// Who wrote a turn of a conversation
#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Role {
    /// The player
    User,
    /// The model
    Assistant,
}

/// An earlier turn of a conversation, text only
#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct Turn {
    pub role: Role,
    pub text: String,
}

/// One request: a system prompt (cached across requests), the opening
/// blocks (a chat's frames; cached too), the earlier turns of the
/// conversation, if any, and the user turn to answer
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Prompt {
    /// Stable instructions and reference material
    pub system: String,
    /// Blocks that open the conversation, before the earlier turns: a
    /// chat's frames, which stay the same across follow-up questions about
    /// the same moment, so the API reads them from its prompt cache (a
    /// breakpoint follows the last one)
    pub opening: Vec<Block>,
    /// Earlier turns, oldest first, alternating user and assistant
    pub history: Vec<Turn>,
    /// The user turn: knowledge, frames, the question
    pub user: Vec<Block>,
    /// JSON schema the answer must follow, if any: structured output on the
    /// one-shot path, asked for in words on the agentic one
    pub schema: Option<Value>,
}

/// What answers: the Messages API billed to `ANTHROPIC_API_KEY`, or the
/// Claude Code CLI (`claude -p`) on the user's Claude subscription
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Backend {
    /// The API when the key is set, else the CLI when `claude` is on PATH
    #[default]
    Auto,
    /// The Messages API
    Api,
    /// The Claude Code CLI
    ClaudeCli,
}

impl Backend {
    /// The name in configs and on the command line
    pub fn as_str(self) -> &'static str {
        match self {
            Backend::Auto => "auto",
            Backend::Api => "api",
            Backend::ClaudeCli => "claude-cli",
        }
    }
}

impl core::fmt::Display for Backend {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.write_str(self.as_str())
    }
}

impl FromStr for Backend {
    type Err = anyhow::Error;

    fn from_str(s: &str) -> Result<Self> {
        match s.trim() {
            "auto" => Ok(Backend::Auto),
            "api" => Ok(Backend::Api),
            "claude-cli" | "cli" => Ok(Backend::ClaudeCli),
            other => bail!("unknown model backend {other:?}: use auto, api or claude-cli"),
        }
    }
}

/// Model settings
#[derive(Clone, Debug, PartialEq)]
pub struct Settings {
    /// Model name; `None` for [`DEFAULT_MODEL`]
    pub model: Option<String>,
    /// Effort level
    pub effort: String,
    /// Effort of the scene call before an answer about a video
    /// ([`crate::scene`], [`Client::send_at`]); [`SCENE_EFFORT`] by default
    pub scene_effort: String,
    /// Output limit of one request, thinking included (the API only)
    pub max_tokens: u32,
    /// Which backend answers
    pub backend: Backend,
    /// The program the Claude CLI starts as the knowledge tools' MCP server,
    /// `<program> mcp --socket <path>` ([`crate::mcp::relay`]): the asking
    /// process's own binary (the lab's, or `cuttlefish`). `None`: no tools
    /// on the CLI, so questions and chats there take the one-shot path
    pub mcp_relay: Option<PathBuf>,
    /// Whether questions and chats may take the agentic path, the model
    /// looking things up with the knowledge tools ([`Client::has_tools`]);
    /// off, the excerpts retrieval picks go with the question
    pub tools: bool,
    /// Whether the agentic path on the API has Anthropic's web search and
    /// web fetch beside the knowledge tools
    pub web: bool,
    /// The local log each call of the API is appended to ([`crate::usage`]);
    /// none by default, so tests write nothing. The lab and the `cuttlefish`
    /// CLI log to [`crate::usage::FILE`] in [`crate::store::cache_dir`]
    pub usage_log: Option<PathBuf>,
}

impl Default for Settings {
    fn default() -> Self {
        Settings {
            model: None,
            effort: String::from(DEFAULT_EFFORT),
            scene_effort: String::from(SCENE_EFFORT),
            max_tokens: MAX_TOKENS,
            backend: Backend::Auto,
            mcp_relay: None,
            tools: true,
            web: true,
            usage_log: None,
        }
    }
}

impl Settings {
    /// The backend [`Client::from_env`] would use with the environment as
    /// it is: the API with the key set, the CLI with `claude` on PATH;
    /// `None` when the one asked for (or, with `auto`, either) is missing
    pub fn detect(&self) -> Option<Backend> {
        let key = api_key().is_some();
        match self.backend {
            Backend::Api => key.then_some(Backend::Api),
            Backend::ClaudeCli => Cli::find().is_some().then_some(Backend::ClaudeCli),
            Backend::Auto if key => Some(Backend::Api),
            Backend::Auto => Cli::find().is_some().then_some(Backend::ClaudeCli),
        }
    }
}

/// `ANTHROPIC_API_KEY`, when set to something
fn api_key() -> Option<String> {
    std::env::var("ANTHROPIC_API_KEY")
        .ok()
        .filter(|k| !k.trim().is_empty())
}

/// A block as the API takes it
pub fn block_json(block: &Block) -> Value {
    match block {
        Block::Text(t) => json!({"type": "text", "text": t}),
        Block::Jpeg(bytes) => json!({
            "type": "image",
            "source": {
                "type": "base64",
                "media_type": "image/jpeg",
                "data": base64::engine::general_purpose::STANDARD.encode(bytes),
            }
        }),
    }
}

/// An answer's shape asked for in words, where structured output is not
/// used (the Claude CLI, the agentic path on the API); the caller parses
/// the answer leniently
pub fn schema_in_words(schema: &Value) -> String {
    alloc::format!(
        "Answer with one JSON object that follows this JSON schema, and nothing else (no prose \
         around it, no code fence):\n{schema}"
    )
}

/// The request body for a prompt, one shot: adaptive thinking at the
/// settings' effort, streamed, with server-side fallback, the answer's
/// shape as structured output when the prompt has a schema. The system
/// prompt and the opening blocks end with a cache breakpoint each; the
/// opening blocks start the first user turn (before the earlier turns'
/// text, or the new turn's), so a follow-up with the same opening reads it
/// from the cache.
pub fn build_body(settings: &Settings, prompt: &Prompt) -> Value {
    let mut opening: Vec<Value> = prompt.opening.iter().map(block_json).collect();
    if let Some(last) = opening.last_mut() {
        last["cache_control"] = json!({"type": "ephemeral"});
    }
    let content: Vec<Value> = prompt.user.iter().map(block_json).collect();
    let mut output_config = json!({"effort": settings.effort});
    if let Some(schema) = &prompt.schema {
        output_config["format"] = json!({"type": "json_schema", "schema": schema});
    }
    let mut messages: Vec<Value> = prompt
        .history
        .iter()
        .map(|turn| json!({"role": turn.role, "content": [{"type": "text", "text": turn.text}]}))
        .collect();
    messages.push(json!({"role": "user", "content": content}));
    if !opening.is_empty() {
        if messages[0]["role"] == "user" {
            let first = messages[0]["content"].as_array_mut().expect("content");
            opening.append(first);
            messages[0]["content"] = Value::Array(opening);
        } else {
            messages.insert(0, json!({"role": "user", "content": opening}));
        }
    }
    json!({
        "model": settings.model.as_deref().unwrap_or(DEFAULT_MODEL),
        "max_tokens": settings.max_tokens,
        "stream": true,
        "thinking": {"type": "adaptive"},
        "fallbacks": "default",
        "system": [{
            "type": "text",
            "text": prompt.system,
            "cache_control": {"type": "ephemeral"},
        }],
        "messages": messages,
        "output_config": output_config,
    })
}

/// A tool as the MCP server lists it (`tools/list`), as the Messages API
/// takes it: its name, description and input schema
pub fn api_tool(definition: &Value) -> Value {
    json!({
        "name": definition["name"],
        "description": definition["description"],
        "input_schema": definition["inputSchema"],
    })
}

/// The request body of the agentic path: [`build_body`] with the knowledge
/// tools `tools` (as the MCP server lists them; a cache breakpoint after
/// the last, so a change of the system prompt keeps them cached), then,
/// with [`Settings::web`], Anthropic's web search and web fetch (citations
/// of the pages read on; server tools take no breakpoint of their own), and
/// automatic caching, whose breakpoint follows the growing loop. The
/// answer's shape, if any, is asked for in words at the end of the user
/// turn instead of as structured output, which does not go with the
/// citations web results carry.
pub fn tools_body(settings: &Settings, prompt: &Prompt, tools: &[Value]) -> Value {
    let mut body = build_body(settings, prompt);
    if let Some(schema) = &prompt.schema {
        if let Some(config) = body["output_config"].as_object_mut() {
            config.remove("format");
        }
        if let Some(content) = body["messages"]
            .as_array_mut()
            .and_then(|m| m.last_mut())
            .and_then(|m| m["content"].as_array_mut())
        {
            content.push(json!({"type": "text", "text": schema_in_words(schema)}));
        }
    }
    let mut definitions: Vec<Value> = tools.iter().map(api_tool).collect();
    if let Some(last) = definitions.last_mut() {
        last["cache_control"] = json!({"type": "ephemeral"});
    }
    if settings.web {
        definitions.push(json!({"type": WEB_SEARCH, "name": "web_search"}));
        definitions.push(json!({
            "type": WEB_FETCH,
            "name": "web_fetch",
            "citations": {"enabled": true},
        }));
    }
    body["tools"] = Value::Array(definitions);
    body["cache_control"] = json!({"type": "ephemeral"});
    body
}

/// An error the API answered with, before its stream or in it, or a call
/// that never got an answer
#[derive(Clone, Debug, PartialEq)]
pub struct ApiError {
    /// The HTTP status; for an error in a stream, the status its type
    /// stands for (529 for `overloaded_error`); 0 when no answer came (the
    /// connection failed, the stream was cut)
    pub status: u16,
    /// The error's type (`overloaded_error`, `invalid_request_error`, ...)
    pub kind: String,
    /// What the API said
    pub message: String,
}

impl core::fmt::Display for ApiError {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        if self.status == 0 {
            write!(f, "Anthropic API: {}: {}", self.kind, self.message)
        } else {
            write!(
                f,
                "Anthropic API HTTP {}: {}: {}",
                self.status, self.kind, self.message
            )
        }
    }
}

impl core::error::Error for ApiError {}

/// The HTTP status an error type stands for, for errors in a stream
fn status_of(kind: &str) -> u16 {
    match kind {
        "invalid_request_error" => 400,
        "authentication_error" => 401,
        "billing_error" => 402,
        "permission_error" => 403,
        "not_found_error" => 404,
        "request_too_large" => 413,
        "rate_limit_error" => 429,
        "timeout_error" => 504,
        "overloaded_error" => 529,
        _ => 500,
    }
}

impl ApiError {
    /// An error answer of the API, `{"type": "error", "error": {...}}`
    fn of(status: u16, v: &Value) -> Self {
        let kind = String::from(v["error"]["type"].as_str().unwrap_or("error"));
        ApiError {
            status: if status == 0 || (200..300).contains(&status) {
                status_of(&kind)
            } else {
                status
            },
            message: String::from(v["error"]["message"].as_str().unwrap_or("no message")),
            kind,
        }
    }

    /// A stream that could not be read to its end
    fn stream(message: String) -> Self {
        ApiError {
            status: 0,
            kind: String::from("stream"),
            message,
        }
    }

    /// Whether asking again may help: rate limits, overload, server
    /// errors, a call that got no answer
    pub fn retryable(&self) -> bool {
        self.status == 0 || self.status == 429 || self.status >= 500
    }

    /// Whether another backend should answer instead: no credit (a billing
    /// error, a spend limit reached, "credit balance is too low"), or the
    /// API still overloaded, rate limited or failing after the retries
    pub fn wants_cli(&self) -> bool {
        let said = self.message.to_lowercase();
        self.status == 402
            || self.status == 429
            || self.status >= 500
            || (self.status == 400 && (said.contains("credit balance") || said.contains("spend")))
    }
}

/// What one of the API's server tools did while the model answered
#[derive(Clone, Debug, PartialEq)]
pub enum ServerUse {
    /// A web search: what it searched for, the pages it found (link and
    /// title), or why it failed
    Search {
        query: String,
        found: Vec<(String, String)>,
        error: Option<String>,
    },
    /// A page read: its link and title, or why it failed
    Fetch {
        url: String,
        title: Option<String>,
        error: Option<String>,
    },
}

/// The model's answer
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Reply {
    /// The text blocks of the answer, joined (on the agentic path, those
    /// after the last tool results)
    pub text: String,
    /// Why generation stopped
    pub stop_reason: String,
    /// On the API, what its calls used (summed over a tool loop); on the
    /// CLI its token counts, with no calls of the API
    pub usage: Usage,
    /// The model that answered, as the backend names it (the API's
    /// `model`, the model a fallback handed over to, the CLI's main model
    /// in `modelUsage`); [`Client::send`] falls back on the configured one
    pub model: Option<String>,
    /// The backend that answered when it is not the client's own: the CLI
    /// standing in for an API that failed
    pub backend: Option<Backend>,
    /// The effort it was asked at when not the client's own
    /// ([`Client::send_at`])
    pub effort: Option<String>,
    /// The web pages the text cites through the API's citations (search
    /// results, pages read), link and title, each once
    pub cited_web: Vec<(String, String)>,
}

/// What a call used, beside the error of a call the API answered but that
/// stopped short of an answer (cut off at `max_tokens`, declined): the
/// tokens were spent all the same, so the caller can count them
/// ([`anyhow::Error::downcast_ref`])
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Spent(pub Usage);

impl core::fmt::Display for Spent {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        write!(f, "after {}", self.0.line())
    }
}

/// Who answered: the backend, the model it ran and the effort asked for,
/// and what the answer's calls of the API used, kept with every answer
/// (eval rows, chat messages) so an answer can be judged with its model
/// and its cost
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct AnsweredBy {
    /// `api` or `claude-cli`
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub backend: Option<Backend>,
    /// The model's name (`claude-opus-5-5`)
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub model: Option<String>,
    /// The effort asked for (`max`)
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub effort: Option<String>,
    /// What the answer's calls of the API used and cost; none for an
    /// answer the Claude CLI wrote alone, on the subscription
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub usage: Option<Usage>,
}

impl AnsweredBy {
    /// Adds the usage of more calls made for the same answer (the first
    /// pass over a long range)
    pub fn add_usage(&mut self, usage: &Usage) {
        if usage.calls == 0 {
            return;
        }
        let mut sum = self.usage.unwrap_or_default();
        sum.add(usage);
        self.usage = Some(sum);
    }
}

/// The model that wrote a message: the one the last fallback handed over
/// to, else the message's `model` (empty when it names none)
pub fn served_model(message: &Value) -> String {
    let handed = message["content"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|b| b["type"] == "fallback")
        .filter_map(|b| b["to"]["model"].as_str())
        .next_back();
    String::from(handed.or(message["model"].as_str()).unwrap_or_default())
}

/// Appends a delta's text to a block's field
fn append_text(block: &mut Value, field: &str, text: &Value) {
    let mut s = String::from(block[field].as_str().unwrap_or_default());
    s.push_str(text.as_str().unwrap_or_default());
    block[field] = Value::String(s);
}

/// The message a stream of server-sent events puts together, as the
/// non-streaming API would have answered it: `message_start`'s message,
/// each content block from its start and deltas (text, thinking, the
/// signature, a tool's input as JSON pieces, citations), and the top-level
/// changes of `message_delta` (stop reason, usage, which are cumulative,
/// the container). An `error` event is the API's error; a stream without
/// its `message_stop` was cut short.
pub fn message_of_stream(sse: &str) -> Result<Value, ApiError> {
    let mut message = Value::Null;
    let mut blocks: Vec<Value> = Vec::new();
    let mut inputs: BTreeMap<usize, String> = BTreeMap::new();
    let mut stopped = false;
    let mut data = String::new();
    // An event's `data:` lines end with a blank line
    for line in sse.lines().chain(core::iter::once("")) {
        let line = line.trim_end_matches('\r');
        if let Some(rest) = line.strip_prefix("data:") {
            if !data.is_empty() {
                data.push('\n');
            }
            data.push_str(rest.strip_prefix(' ').unwrap_or(rest));
            continue;
        }
        if !line.is_empty() || data.is_empty() {
            continue;
        }
        let event: Value = serde_json::from_str(&data)
            .map_err(|e| ApiError::stream(alloc::format!("an unreadable event: {e}")))?;
        data.clear();
        let index = event["index"].as_u64().unwrap_or(0) as usize;
        match event["type"].as_str().unwrap_or_default() {
            "message_start" => message = event["message"].clone(),
            "content_block_start" => {
                if blocks.len() <= index {
                    blocks.resize(index + 1, Value::Null);
                }
                blocks[index] = event["content_block"].clone();
            }
            "content_block_delta" => {
                let Some(block) = blocks.get_mut(index) else {
                    continue;
                };
                let delta = &event["delta"];
                match delta["type"].as_str().unwrap_or_default() {
                    "text_delta" => append_text(block, "text", &delta["text"]),
                    "thinking_delta" => append_text(block, "thinking", &delta["thinking"]),
                    "signature_delta" => block["signature"] = delta["signature"].clone(),
                    "input_json_delta" => inputs
                        .entry(index)
                        .or_default()
                        .push_str(delta["partial_json"].as_str().unwrap_or_default()),
                    "citations_delta" => {
                        if !block["citations"].is_array() {
                            block["citations"] = json!([]);
                        }
                        if let Some(list) = block["citations"].as_array_mut() {
                            list.push(delta["citation"].clone());
                        }
                    }
                    other => log::debug!("stream: a {other} delta left aside"),
                }
            }
            "content_block_stop" => {
                if let Some(json) = inputs.remove(&index)
                    && !json.trim().is_empty()
                    && let Some(block) = blocks.get_mut(index)
                {
                    match serde_json::from_str::<Value>(&json) {
                        Ok(input) => block["input"] = input,
                        // Cut off at max_tokens, which the stop reason says
                        Err(e) => log::warn!("stream: a tool input that does not read: {e}"),
                    }
                }
            }
            "message_delta" => {
                if let Some(delta) = event["delta"].as_object() {
                    for (key, value) in delta {
                        message[key.as_str()] = value.clone();
                    }
                }
                if let Some(usage) = event["usage"].as_object() {
                    for (key, value) in usage {
                        message["usage"][key.as_str()] = value.clone();
                    }
                }
            }
            "message_stop" => stopped = true,
            "error" => return Err(ApiError::of(0, &event)),
            // Pings, and events the API may add
            _ => {}
        }
    }
    if !stopped || !message.is_object() {
        return Err(ApiError::stream(String::from(
            "the answer's stream ended before the answer did",
        )));
    }
    message["content"] = Value::Array(blocks);
    Ok(message)
}

/// The text of a body, cut for an error message
fn excerpt(body: &str) -> String {
    let body = body.trim();
    match body.char_indices().nth(300) {
        Some((at, _)) => alloc::format!("{}…", &body[..at]),
        None => String::from(body),
    }
}

/// Reads a response of the Messages API: an error (JSON, with any status),
/// a message as JSON (a request that did not stream), or the event stream
/// of one that did ([`message_of_stream`])
pub fn parse_response(status: u16, body: &str) -> Result<Value, ApiError> {
    let ok = (200..300).contains(&status);
    let trimmed = body.trim_start();
    if !ok || trimmed.starts_with('{') {
        let v: Value = serde_json::from_str(trimmed).map_err(|_| ApiError {
            status: if ok { 0 } else { status },
            kind: String::from("unreadable answer"),
            message: excerpt(body),
        })?;
        if v["type"] == "error" || !ok {
            return Err(ApiError::of(status, &v));
        }
        return Ok(v);
    }
    message_of_stream(body)
}

/// An error for a message that stopped short of an answer: declined (with
/// the fallbacks, by every model of the chain), cut off at `max_tokens`,
/// or out of context
fn check_stop(message: &Value) -> Result<()> {
    match message["stop_reason"].as_str().unwrap_or_default() {
        "refusal" => bail!(
            "the model declined ({})",
            message["stop_details"]["category"]
                .as_str()
                .unwrap_or("no category")
        ),
        "max_tokens" => bail!("the answer was cut off at max_tokens; raise it"),
        "model_context_window_exceeded" => {
            bail!("the conversation outgrew the model's context window")
        }
        _ => Ok(()),
    }
}

/// The text blocks of a content list, joined
fn text_of(blocks: &[Value]) -> String {
    blocks
        .iter()
        .filter(|b| b["type"] == "text")
        .filter_map(|b| b["text"].as_str())
        .collect::<Vec<_>>()
        .join("")
}

/// The pages the citations of `blocks` name, link and title, each once: a
/// web search result by its own link; a passage of a page read
/// (`char_location` and the like) by the title of one of `pages`, the pages
/// read
fn cited_pages(blocks: &[Value], pages: &[(String, String)]) -> Vec<(String, String)> {
    let mut out: Vec<(String, String)> = Vec::new();
    let citations = blocks
        .iter()
        .flat_map(|b| b["citations"].as_array().into_iter().flatten());
    for c in citations {
        let page = match c["type"].as_str() {
            Some("web_search_result_location") => c["url"].as_str().map(|url| {
                (
                    String::from(url),
                    String::from(c["title"].as_str().unwrap_or(url)),
                )
            }),
            _ => c["document_title"]
                .as_str()
                .and_then(|title| pages.iter().find(|(_, t)| t == title).cloned()),
        };
        if let Some(page) = page
            && !out.iter().any(|(url, _)| *url == page.0)
        {
            out.push(page);
        }
    }
    out
}

/// Reads a message of the API (see [`parse_response`]) as a reply: its
/// text, why it stopped, its usage and the model that wrote it; an error
/// when it stopped short of an answer
pub fn reply_of(message: &Value) -> Result<Reply> {
    check_stop(message)?;
    let content: &[Value] = message["content"].as_array().map_or(&[], Vec::as_slice);
    let model = served_model(message);
    Ok(Reply {
        text: text_of(content),
        stop_reason: String::from(message["stop_reason"].as_str().unwrap_or_default()),
        usage: Usage::of_message(message),
        model: (!model.is_empty()).then_some(model),
        backend: None,
        effort: None,
        cited_web: cited_pages(content, &[]),
    })
}

/// Reads a Messages API response body (success or error) as a reply
pub fn parse_reply(status: u16, body: &str) -> Result<Reply> {
    reply_of(&parse_response(status, body)?)
}

/// A content list as it goes back in the next request: as it came, but
/// for what a declined model left before the last `fallback` block (the
/// handover to another model), which the API wants left out: thinking,
/// redacted thinking and narration, client tool calls, and server tool
/// calls without their result
pub fn echo_content(content: &[Value]) -> Vec<Value> {
    let Some(boundary) = content.iter().rposition(|b| b["type"] == "fallback") else {
        return content.to_vec();
    };
    let answered = |id: &Value| content.iter().any(|b| b["tool_use_id"] == *id);
    content
        .iter()
        .enumerate()
        .filter(|(i, b)| {
            *i >= boundary
                || match b["type"].as_str().unwrap_or_default() {
                    "thinking" | "redacted_thinking" | "connector_text" | "tool_use" => false,
                    "server_tool_use" => answered(&b["id"]),
                    _ => true,
                }
        })
        .map(|(_, b)| b.clone())
        .collect()
}

/// The client tool calls of a content list to run: id, name and input of
/// each `tool_use` block after the last handover to another model
pub fn client_calls(content: &[Value]) -> Vec<(String, String, Value)> {
    let from = content
        .iter()
        .rposition(|b| b["type"] == "fallback")
        .map_or(0, |i| i + 1);
    content[from..]
        .iter()
        .filter(|b| b["type"] == "tool_use")
        .map(|b| {
            (
                String::from(b["id"].as_str().unwrap_or_default()),
                String::from(b["name"].as_str().unwrap_or_default()),
                b["input"].clone(),
            )
        })
        .collect()
}

/// The server tools' calls of an answer, each paired with its result as it
/// comes (a call made beside a client tool runs in the next request)
#[derive(Default)]
struct ServerCalls {
    /// Calls waiting for their result: name and input, by id
    pending: BTreeMap<String, (String, Value)>,
    /// The pages read: link and title
    pages: Vec<(String, String)>,
}

impl ServerCalls {
    /// Notes a response's server tool calls and their results; each web
    /// search or page read that finished is told to `tools`
    fn note(&mut self, content: &[Value], tools: &dyn Tools) {
        for block in content {
            let kind = block["type"].as_str().unwrap_or_default();
            if kind == "server_tool_use" {
                if let (Some(id), Some(name)) = (block["id"].as_str(), block["name"].as_str()) {
                    self.pending.insert(
                        String::from(id),
                        (String::from(name), block["input"].clone()),
                    );
                }
                continue;
            }
            if kind != "web_search_tool_result" && kind != "web_fetch_tool_result" {
                continue;
            }
            let Some((_, input)) = block["tool_use_id"]
                .as_str()
                .and_then(|id| self.pending.remove(id))
            else {
                continue;
            };
            let result = &block["content"];
            let error = result["error_code"].as_str().map(String::from);
            let used = if kind == "web_search_tool_result" {
                ServerUse::Search {
                    query: String::from(input["query"].as_str().unwrap_or_default()),
                    found: result
                        .as_array()
                        .into_iter()
                        .flatten()
                        .filter_map(|r| {
                            let url = r["url"].as_str()?;
                            Some((
                                String::from(url),
                                String::from(r["title"].as_str().unwrap_or(url)),
                            ))
                        })
                        .collect(),
                    error,
                }
            } else {
                let url = String::from(
                    result["url"]
                        .as_str()
                        .or(input["url"].as_str())
                        .unwrap_or_default(),
                );
                let title = result["content"]["title"].as_str().map(String::from);
                if error.is_none() {
                    self.pages
                        .push((url.clone(), title.clone().unwrap_or_else(|| url.clone())));
                }
                ServerUse::Fetch { url, title, error }
            };
            tools.heard(&used);
        }
    }
}

/// Appends a turn to a request's messages
fn push_turn(body: &mut Value, role: &str, content: Vec<Value>) {
    if let Some(messages) = body["messages"].as_array_mut() {
        messages.push(json!({"role": role, "content": content}));
    }
}

/// Sends a request body; (HTTP status, response body)
pub trait Transport: Send + Sync {
    /// POSTs `body` to the Messages API with the given API key and beta
    /// headers; the body of the answer is the event stream of a request
    /// that streamed and succeeded, else JSON
    fn post(&self, api_key: &str, betas: &[&str], body: &Value) -> Result<(u16, String)>;
}

/// HTTPS through ureq
pub struct Https {
    agent: ureq::Agent,
}

impl Default for Https {
    fn default() -> Self {
        Https::within(CALL_TIMEOUT)
    }
}

impl Https {
    /// With a longest call of its own, its connection and its whole stream
    /// included
    fn within(longest: Duration) -> Self {
        let agent = ureq::Agent::config_builder()
            .timeout_connect(Some(CONNECT_TIMEOUT.min(longest)))
            .timeout_recv_response(Some(RESPONSE_TIMEOUT.min(longest)))
            .timeout_global(Some(longest))
            .http_status_as_error(false)
            .build()
            .into();
        Https { agent }
    }
}

impl Transport for Https {
    fn post(&self, api_key: &str, betas: &[&str], body: &Value) -> Result<(u16, String)> {
        let mut request = self
            .agent
            .post(API_URL)
            .header("x-api-key", api_key)
            .header("anthropic-version", API_VERSION)
            .header("content-type", "application/json");
        if !betas.is_empty() {
            request = request.header("anthropic-beta", betas.join(","));
        }
        let mut resp = request
            .send_json(body)
            .context("calling the Anthropic API")?;
        let status = resp.status().as_u16();
        if !(200..300).contains(&status)
            && let Some(id) = resp.headers().get("request-id")
        {
            log::warn!("Anthropic API HTTP {status}, request {id:?}");
        }
        // The stream, read to its end however long (an answer's stream has
        // no size limit)
        let mut text = String::new();
        resp.body_mut()
            .as_reader()
            .read_to_string(&mut text)
            .context("reading the Anthropic API's answer")?;
        Ok((status, text))
    }
}

/// The backend a client runs on
enum Inner {
    /// The Messages API over a transport, with the key
    Api {
        transport: Box<dyn Transport>,
        api_key: String,
    },
    /// The Claude Code CLI
    Cli(Cli),
}

/// A model client
pub struct Client {
    inner: Inner,
    /// Model settings
    pub settings: Settings,
    /// The CLI that answers when the API cannot ([`ApiError::wants_cli`]):
    /// the one on PATH when the client was made
    fallback: Option<Cli>,
    /// How often a failed call is tried again ([`RETRIES`])
    retries: u32,
}

impl core::fmt::Debug for Client {
    /// Leaves the key out
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.debug_struct("Client")
            .field("backend", &self.backend())
            .field("settings", &self.settings)
            .finish_non_exhaustive()
    }
}

impl Client {
    /// A client on the backend the settings ask for, from the environment:
    /// the API with the key from `ANTHROPIC_API_KEY` (and the CLI on PATH,
    /// if any, to stand in when the API cannot answer), or the CLI found on
    /// PATH. A clear error names what is missing.
    pub fn from_env(settings: Settings) -> Result<Self> {
        let key = api_key();
        let inner = match (settings.backend, key) {
            (Backend::Api | Backend::Auto, Some(key)) => Inner::Api {
                transport: Box::new(Https::default()),
                api_key: key,
            },
            (Backend::Api, None) => {
                bail!("ANTHROPIC_API_KEY is not set; export it to use the model")
            }
            (Backend::ClaudeCli, _) => Inner::Cli(Cli::find().with_context(|| {
                alloc::format!(
                    "`{}` (the Claude Code CLI) is not on PATH; install it and log in",
                    crate::claude_cli::PROGRAM
                )
            })?),
            (Backend::Auto, None) => Inner::Cli(Cli::find().with_context(|| {
                alloc::format!(
                    "no model backend: export ANTHROPIC_API_KEY, or install `{}` (the Claude \
                     Code CLI) and log in",
                    crate::claude_cli::PROGRAM
                )
            })?),
        };
        let fallback = match inner {
            Inner::Api { .. } => Cli::find(),
            Inner::Cli(_) => None,
        };
        Ok(Client {
            inner,
            settings,
            fallback,
            retries: RETRIES,
        })
    }

    /// The same client for an answer that is of use at once or not at all:
    /// a call may take no longer than `longest`, is not tried again, and the
    /// CLI does not stand in
    pub fn at_once(self, longest: Duration) -> Self {
        let inner = match self.inner {
            Inner::Api { api_key, .. } => Inner::Api {
                transport: Box::new(Https::within(longest)),
                api_key,
            },
            cli => cli,
        };
        Client {
            inner,
            settings: self.settings,
            fallback: None,
            retries: 0,
        }
    }

    /// An API client over any transport (tests use a fake one), with no CLI
    /// to stand in
    pub fn with_transport(
        transport: Box<dyn Transport>,
        api_key: String,
        settings: Settings,
    ) -> Self {
        Client {
            inner: Inner::Api { transport, api_key },
            settings,
            fallback: None,
            retries: RETRIES,
        }
    }

    /// A client on a CLI (tests give it a fake runner)
    pub fn with_cli(cli: Cli, settings: Settings) -> Self {
        Client {
            inner: Inner::Cli(cli),
            settings,
            fallback: None,
            retries: RETRIES,
        }
    }

    /// With `cli` to answer when the API cannot (tests give it a fake one)
    pub fn with_fallback(self, cli: Cli) -> Self {
        Client {
            fallback: Some(cli),
            ..self
        }
    }

    /// Which backend answers
    pub fn backend(&self) -> Backend {
        match self.inner {
            Inner::Api { .. } => Backend::Api,
            Inner::Cli(_) => Backend::ClaudeCli,
        }
    }

    /// Who answered a reply of this client: its backend (the CLI when it
    /// stood in), the reply's model, the effort asked for and what the
    /// API's calls used
    pub fn answered_by(&self, reply: &Reply) -> AnsweredBy {
        AnsweredBy {
            backend: Some(reply.backend.unwrap_or(self.backend())),
            model: reply.model.clone(),
            effort: Some(
                reply
                    .effort
                    .clone()
                    .unwrap_or_else(|| self.settings.effort.clone()),
            ),
            usage: (reply.usage.calls > 0).then_some(reply.usage),
        }
    }

    /// The model asked for: the configured one, else [`DEFAULT_MODEL`]
    pub fn model(&self) -> &str {
        self.settings.model.as_deref().unwrap_or(DEFAULT_MODEL)
    }

    /// Whether a prompt may go with the knowledge tools
    /// ([`Client::send_with_tools`]): unless [`Settings::tools`] is off, on
    /// the API, and on the CLI with the program it starts as their MCP
    /// server ([`Settings::mcp_relay`])
    pub fn has_tools(&self) -> bool {
        self.settings.tools
            && match self.inner {
                Inner::Api { .. } => true,
                Inner::Cli(_) => self.settings.mcp_relay.is_some(),
            }
    }

    /// Whether Anthropic's web search and web fetch go with the knowledge
    /// tools: on the API, unless [`Settings::web`] is off
    pub fn has_web(&self) -> bool {
        self.has_tools() && self.settings.web && matches!(self.inner, Inner::Api { .. })
    }

    /// Sends a prompt. On the API, rate limits, overload, server errors and
    /// cut streams are retried twice, and when it still cannot answer for
    /// want of credit or from overload, the CLI on PATH answers; the CLI
    /// retries on its own. The reply names the model that answered: as the
    /// backend said, else the one asked for. A call the API answered short
    /// of an answer (cut off at `max_tokens`, declined) fails with what it
    /// used beside the error ([`Spent`]).
    pub fn send(&self, prompt: &Prompt) -> Result<Reply> {
        self.send_with(&self.settings, prompt)
    }

    /// Sends a prompt at `effort` instead of the client's (the scene call,
    /// [`Settings::scene_effort`]), as [`Client::send`] does otherwise; the
    /// reply names the effort it was asked at
    pub fn send_at(&self, effort: &str, prompt: &Prompt) -> Result<Reply> {
        let settings = Settings {
            effort: String::from(effort),
            ..self.settings.clone()
        };
        let mut reply = self.send_with(&settings, prompt)?;
        reply.effort = Some(String::from(effort));
        Ok(reply)
    }

    /// [`Client::send`] with these settings
    fn send_with(&self, settings: &Settings, prompt: &Prompt) -> Result<Reply> {
        let reply =
            match &self.inner {
                Inner::Api { transport, api_key } => {
                    let body = build_body(settings, prompt);
                    let answered = self.call(transport.as_ref(), api_key, &body).and_then(
                        |(message, used)| reply_of(&message).map_err(|e| e.context(Spent(used))),
                    );
                    match answered {
                        Ok(reply) => reply,
                        Err(e) => {
                            let cli = self.cli_instead(&e).ok_or(e)?;
                            let mut reply = cli.send(settings, prompt)?;
                            reply.backend = Some(Backend::ClaudeCli);
                            reply.usage = Usage::default();
                            reply
                        }
                    }
                }
                Inner::Cli(cli) => cli.send(settings, prompt)?,
            };
        Ok(self.answered(reply, &settings.effort))
    }

    /// Sends a prompt with the knowledge tools: the model may call them as
    /// often as it needs before it answers, on the API in the tool loop
    /// (see the module docs) with the web tools beside them, on the CLI
    /// through the relay ([`crate::claude_cli::Cli::send_with_tools`]).
    /// When the API cannot answer for want of credit or from overload, the
    /// CLI on PATH takes over with the same tools (and without the web);
    /// the reply then names it and keeps what the API's calls used before.
    /// Only with [`Client::has_tools`].
    pub fn send_with_tools(&self, prompt: &Prompt, tools: &dyn Tools) -> Result<Reply> {
        ensure!(
            self.has_tools(),
            "the knowledge tools are off, or the Claude CLI backend has no program to start as \
             their MCP server"
        );
        let reply = match &self.inner {
            Inner::Api { transport, api_key } => {
                let mut spent = Usage::default();
                match self.tool_loop(transport.as_ref(), api_key, prompt, tools, &mut spent) {
                    Ok(reply) => reply,
                    Err(e) => {
                        let cli = self
                            .cli_instead(&e)
                            .filter(|_| self.settings.mcp_relay.is_some())
                            .ok_or(e)?;
                        let mut reply = cli.send_with_tools(&self.settings, prompt, tools)?;
                        reply.backend = Some(Backend::ClaudeCli);
                        reply.usage = spent;
                        reply
                    }
                }
            }
            Inner::Cli(cli) => cli.send_with_tools(&self.settings, prompt, tools)?,
        };
        Ok(self.answered(reply, &self.settings.effort))
    }

    /// The CLI to ask instead when the API failed for want of credit or
    /// from overload, if there is one
    fn cli_instead(&self, error: &anyhow::Error) -> Option<&Cli> {
        let api = error.downcast_ref::<ApiError>()?;
        if !api.wants_cli() {
            return None;
        }
        let cli = self.fallback.as_ref()?;
        log::warn!("{api}; asking the Claude CLI instead");
        Some(cli)
    }

    /// A reply naming its model (as the backend said, else the one asked
    /// for), logged with the effort asked for and what it used
    fn answered(&self, mut reply: Reply, effort: &str) -> Reply {
        if reply.model.is_none() {
            reply.model = Some(String::from(self.model()));
        }
        let u = reply.usage;
        let backend = reply.backend.unwrap_or(self.backend());
        if u.calls > 0 {
            log::info!(
                "{} ({backend}, {effort}): {}",
                reply.model.as_deref().unwrap_or("default model"),
                u.line()
            );
        } else {
            log::info!(
                "{} ({backend}): {} input + {} cached + {} cache write, {} output tokens",
                reply.model.as_deref().unwrap_or("default model"),
                u.input,
                u.cache_read,
                u.cache_write,
                u.output
            );
        }
        reply
    }

    /// One call of the API with its retries: the message (naming the model
    /// asked for when it names none) and what it used, which goes to the
    /// usage log
    fn call(
        &self,
        transport: &dyn Transport,
        api_key: &str,
        body: &Value,
    ) -> Result<(Value, Usage)> {
        let mut attempt = 0;
        loop {
            let answered = transport
                .post(api_key, &[FALLBACK_BETA], body)
                .map_err(|e| ApiError {
                    status: 0,
                    kind: String::from("connection"),
                    message: alloc::format!("{e:#}"),
                })
                .and_then(|(status, text)| parse_response(status, &text));
            match answered {
                Ok(mut message) => {
                    // A message naming no model is the one asked for's
                    if message["model"].as_str().is_none_or(str::is_empty) {
                        message["model"] = body["model"].clone();
                    }
                    let usage = Usage::of_message(&message);
                    self.log_call(&message, &usage, body["output_config"]["effort"].as_str());
                    return Ok((message, usage));
                }
                Err(e) if e.retryable() && attempt < self.retries => {
                    attempt += 1;
                    log::warn!("{e}; retrying");
                    std::thread::sleep(Duration::from_secs(2u64.pow(attempt)));
                }
                Err(e) => return Err(e.into()),
            }
        }
    }

    /// Appends a call to the usage log, when there is one, with the effort
    /// it asked for (the client's when it says none)
    fn log_call(&self, message: &Value, usage: &Usage, effort: Option<&str>) {
        let Some(path) = &self.settings.usage_log else {
            return;
        };
        let line = crate::usage::Line {
            t_ms: std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map_or(0, |d| d.as_millis() as u64),
            model: served_model(message),
            effort: Some(String::from(effort.unwrap_or(&self.settings.effort))),
            stop: message["stop_reason"].as_str().map(String::from),
            usage: *usage,
        };
        if let Err(e) = crate::usage::append(path, &line) {
            log::warn!("Could not log what the call used: {e:#}");
        }
    }

    /// The tool loop of [`Client::send_with_tools`] on the API (see the
    /// module docs); `spent` sums what its calls used, also when it fails
    fn tool_loop(
        &self,
        transport: &dyn Transport,
        api_key: &str,
        prompt: &Prompt,
        tools: &dyn Tools,
        spent: &mut Usage,
    ) -> Result<Reply> {
        let mut body = tools_body(&self.settings, prompt, &tools.list());
        let mut server = ServerCalls::default();
        // The text blocks since the last tool results: the answer
        let mut answer: Vec<Value> = Vec::new();
        let (mut rounds, mut pauses) = (0, 0);
        loop {
            let (message, used) = self.call(transport, api_key, &body)?;
            spent.add(&used);
            let content: Vec<Value> = message["content"].as_array().cloned().unwrap_or_default();
            server.note(&content, tools);
            // The web tools' dynamic filtering runs code in a container,
            // kept for the rest of the answer
            if let Some(id) = message["container"]["id"].as_str() {
                body["container"] = json!(id);
            }
            let echoed = echo_content(&content);
            let stop = String::from(message["stop_reason"].as_str().unwrap_or_default());
            match stop.as_str() {
                "tool_use" => {
                    let calls = client_calls(&content);
                    ensure!(
                        !calls.is_empty(),
                        "the model stopped for a tool but called none"
                    );
                    rounds += 1;
                    ensure!(
                        rounds < MAX_ROUNDS,
                        "the model was still looking things up after {MAX_ROUNDS} requests"
                    );
                    push_turn(&mut body, "assistant", echoed);
                    let results: Vec<Value> = calls
                        .into_iter()
                        .map(|(id, name, input)| {
                            let (text, failed) = tools.call(&name, &input);
                            let mut result =
                                json!({"type": "tool_result", "tool_use_id": id, "content": text});
                            if failed {
                                result["is_error"] = json!(true);
                            }
                            result
                        })
                        .collect();
                    push_turn(&mut body, "user", results);
                    answer.clear();
                }
                "pause_turn" => {
                    pauses += 1;
                    ensure!(
                        pauses <= MAX_PAUSES,
                        "the web tools paused the answer more than {MAX_PAUSES} times"
                    );
                    answer.extend(echoed.iter().filter(|b| b["type"] == "text").cloned());
                    push_turn(&mut body, "assistant", echoed);
                }
                _ => {
                    check_stop(&message)?;
                    answer.extend(echoed.into_iter().filter(|b| b["type"] == "text"));
                    let model = served_model(&message);
                    return Ok(Reply {
                        text: text_of(&answer),
                        stop_reason: stop,
                        usage: *spent,
                        model: (!model.is_empty()).then_some(model),
                        backend: None,
                        effort: None,
                        cited_web: cited_pages(&answer, &server.pages),
                    });
                }
            }
        }
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use std::sync::Mutex;

    /// Answers with canned responses and keeps the bodies it was sent
    pub struct Fake {
        pub replies: Mutex<Vec<(u16, String)>>,
        pub sent: std::sync::Arc<Mutex<Vec<Value>>>,
    }

    impl Transport for Fake {
        fn post(&self, api_key: &str, betas: &[&str], body: &Value) -> Result<(u16, String)> {
            assert_eq!(api_key, "test-key");
            assert_eq!(betas, [FALLBACK_BETA]);
            self.sent.lock().unwrap().push(body.clone());
            Ok(self.replies.lock().unwrap().remove(0))
        }
    }

    /// A successful response with one text block, as JSON
    pub fn ok(text: &str) -> (u16, String) {
        let v = json!({
            "id": "msg_1", "type": "message", "role": "assistant",
            "content": [{"type": "thinking", "thinking": ""}, {"type": "text", "text": text}],
            "stop_reason": "end_turn",
            "usage": {"input_tokens": 10, "output_tokens": 5, "cache_read_input_tokens": 100}
        });
        (200, v.to_string())
    }

    /// A message as the API streams it: `message_start` with the message
    /// emptied, each block from its start and deltas (text and thinking in
    /// two pieces, the signature, a tool's input in JSON pieces, the
    /// citations; result blocks whole at their start), `message_delta` with
    /// the stop reason and the usage, `message_stop`; pings between
    pub fn sse(message: &Value) -> String {
        let mut out = String::new();
        let mut event = |v: Value| {
            out.push_str(&alloc::format!(
                "event: {}\ndata: {v}\n\n",
                v["type"].as_str().unwrap()
            ))
        };
        let mut start = message.clone();
        start["content"] = json!([]);
        start["stop_reason"] = Value::Null;
        start["usage"] =
            json!({"input_tokens": message["usage"]["input_tokens"], "output_tokens": 1});
        event(json!({"type": "message_start", "message": start}));
        event(json!({"type": "ping"}));
        for (index, block) in message["content"].as_array().unwrap().iter().enumerate() {
            let delta =
                |d: Value| json!({"type": "content_block_delta", "index": index, "delta": d});
            let halves = |s: &str| {
                let at = s
                    .char_indices()
                    .nth(s.chars().count() / 2)
                    .map_or(s.len(), |(i, _)| i);
                (String::from(&s[..at]), String::from(&s[at..]))
            };
            match block["type"].as_str().unwrap() {
                "text" => {
                    event(json!({"type": "content_block_start", "index": index,
                                 "content_block": {"type": "text", "text": ""}}));
                    let (a, b) = halves(block["text"].as_str().unwrap());
                    event(delta(json!({"type": "text_delta", "text": a})));
                    event(delta(json!({"type": "text_delta", "text": b})));
                    for c in block["citations"].as_array().into_iter().flatten() {
                        event(delta(json!({"type": "citations_delta", "citation": c})));
                    }
                }
                "thinking" => {
                    event(json!({"type": "content_block_start", "index": index,
                                 "content_block": {"type": "thinking", "thinking": "", "signature": ""}}));
                    let (a, b) = halves(block["thinking"].as_str().unwrap());
                    event(delta(json!({"type": "thinking_delta", "thinking": a})));
                    event(delta(json!({"type": "thinking_delta", "thinking": b})));
                    event(delta(
                        json!({"type": "signature_delta", "signature": block["signature"]}),
                    ));
                }
                "tool_use" | "server_tool_use" => {
                    let mut empty = block.clone();
                    empty["input"] = json!({});
                    event(
                        json!({"type": "content_block_start", "index": index, "content_block": empty}),
                    );
                    let (a, b) = halves(&block["input"].to_string());
                    event(delta(
                        json!({"type": "input_json_delta", "partial_json": a}),
                    ));
                    event(delta(
                        json!({"type": "input_json_delta", "partial_json": b}),
                    ));
                }
                _ => event(
                    json!({"type": "content_block_start", "index": index, "content_block": block}),
                ),
            }
            event(json!({"type": "content_block_stop", "index": index}));
        }
        let mut finish = json!({"stop_reason": message["stop_reason"], "stop_sequence": null});
        if let Some(c) = message.get("container") {
            finish["container"] = c.clone();
        }
        event(json!({"type": "message_delta", "delta": finish, "usage": message["usage"]}));
        event(json!({"type": "message_stop"}));
        out
    }

    /// A streamed response of `content`, stopped for `stop`
    pub fn streamed(content: Value, stop: &str, usage: Value) -> (u16, String) {
        let message = json!({
            "id": "msg_x", "type": "message", "role": "assistant", "model": "claude-opus-5-5",
            "content": content, "stop_reason": stop, "stop_sequence": null, "usage": usage
        });
        (200, sse(&message))
    }

    #[test]
    fn builds_bodies() {
        let prompt = Prompt {
            system: String::from("sys"),
            opening: Vec::new(),
            history: alloc::vec![Turn {
                role: Role::Assistant,
                text: String::from("earlier")
            }],
            user: alloc::vec![
                Block::Text(String::from("hi")),
                Block::Jpeg(alloc::vec![1, 2, 3])
            ],
            schema: Some(json!({"type": "object"})),
        };
        let body = build_body(&Settings::default(), &prompt);
        assert_eq!(body["model"], "claude-opus-5-5");
        assert_eq!(body["max_tokens"], MAX_TOKENS);
        assert_eq!(body["system"][0]["cache_control"]["type"], "ephemeral");
        assert_eq!(body["messages"][0]["role"], "assistant");
        assert_eq!(body["messages"][0]["content"][0]["text"], "earlier");
        assert_eq!(body["messages"][1]["role"], "user");
        let content = &body["messages"][1]["content"];
        assert_eq!(content[0]["text"], "hi");
        assert_eq!(content[1]["source"]["media_type"], "image/jpeg");
        assert_eq!(content[1]["source"]["data"], "AQID");
        // Max effort, adaptive thinking, streamed, with the fallbacks
        assert_eq!(body["output_config"]["effort"], "max");
        assert_eq!(body["output_config"]["format"]["type"], "json_schema");
        assert_eq!(body["thinking"], json!({"type": "adaptive"}));
        assert_eq!(body["stream"], true);
        assert_eq!(body["fallbacks"], "default");
        assert!(body.get("temperature").is_none());
        assert!(body.get("tools").is_none());
        assert!(body.get("cache_control").is_none());
    }

    #[test]
    fn builds_tool_bodies() {
        let prompt = Prompt {
            system: String::from("sys"),
            opening: alloc::vec![Block::Jpeg(alloc::vec![1])],
            user: alloc::vec![Block::Text(String::from("Why?"))],
            schema: Some(json!({"type": "object"})),
            ..Default::default()
        };
        let tools = crate::mcp::tests::Echo.list();
        let body = tools_body(&Settings::default(), &prompt, &tools);
        let defs = body["tools"].as_array().unwrap();
        assert_eq!(defs.len(), 4);
        // The knowledge tools as the API takes them, cached up to the last
        assert_eq!(defs[0]["name"], "echo");
        assert_eq!(defs[0]["input_schema"], json!({"type": "object"}));
        assert!(defs[0].get("inputSchema").is_none());
        assert!(defs[0].get("cache_control").is_none());
        assert_eq!(defs[1]["cache_control"]["type"], "ephemeral");
        // Anthropic's web tools beside them, which take no breakpoint
        assert_eq!(
            defs[2],
            json!({"type": "web_search_20260318", "name": "web_search"})
        );
        assert_eq!(defs[3]["type"], "web_fetch_20260318");
        assert_eq!(defs[3]["name"], "web_fetch");
        assert_eq!(defs[3]["citations"]["enabled"], true);
        assert!(defs[2].get("cache_control").is_none());
        // Automatic caching for the loop's tail: with the tools', the
        // system prompt's and the frames' breakpoints, four in all
        assert_eq!(body["cache_control"]["type"], "ephemeral");
        let marks = body.to_string().matches("\"cache_control\"").count();
        assert_eq!(marks, 4);
        assert_eq!(body["thinking"]["type"], "adaptive");
        assert_eq!(body["output_config"], json!({"effort": "max"}));
        // The schema asked for in words, after the task
        let content = body["messages"][0]["content"].as_array().unwrap();
        let last = content.last().unwrap()["text"].as_str().unwrap();
        assert!(last.starts_with("Answer with one JSON object"), "{last}");
        assert!(last.contains("{\"type\":\"object\"}"));
        // Without the web, only the knowledge tools
        let settings = Settings {
            web: false,
            ..Settings::default()
        };
        let body = tools_body(&settings, &prompt, &tools);
        assert_eq!(body["tools"].as_array().unwrap().len(), 2);
    }

    #[test]
    fn opening_blocks_lead_the_conversation_with_a_cache_breakpoint() {
        let frames = alloc::vec![
            Block::Text(String::from("Frame at 1.00 s:")),
            Block::Jpeg(alloc::vec![1, 2, 3])
        ];
        let mut prompt = Prompt {
            system: String::from("sys"),
            opening: frames,
            user: alloc::vec![Block::Text(String::from("Why?"))],
            ..Default::default()
        };
        // Without history, the new turn starts with them
        let body = build_body(&Settings::default(), &prompt);
        let content = body["messages"][0]["content"].as_array().unwrap();
        assert_eq!(content.len(), 3);
        assert_eq!(content[0]["text"], "Frame at 1.00 s:");
        assert_eq!(content[1]["cache_control"]["type"], "ephemeral");
        assert!(content[2].get("cache_control").is_none());
        // With history, the first turn does, so a follow-up keeps the prefix
        prompt.history = alloc::vec![
            Turn {
                role: Role::User,
                text: String::from("Hi")
            },
            Turn {
                role: Role::Assistant,
                text: String::from("Hello")
            },
        ];
        prompt.user = alloc::vec![Block::Text(String::from("And then?"))];
        let follow_up = build_body(&Settings::default(), &prompt);
        let messages = follow_up["messages"].as_array().unwrap();
        assert_eq!(messages.len(), 3);
        assert_eq!(
            messages[0]["content"].as_array().unwrap()[..2],
            content[..2]
        );
        assert_eq!(messages[0]["content"][2]["text"], "Hi");
        assert_eq!(messages[2]["content"][0]["text"], "And then?");
        // A history opening with the model gets a user turn of its own first
        prompt.history.remove(0);
        let odd = build_body(&Settings::default(), &prompt);
        assert_eq!(odd["messages"][0]["role"], "user");
        assert_eq!(odd["messages"][1]["role"], "assistant");
    }

    #[test]
    fn parses_replies_and_errors() {
        let (s, b) = ok("answer");
        let r = parse_reply(s, &b).unwrap();
        assert_eq!(r.text, "answer");
        assert_eq!(r.usage.cache_read, 100);
        assert_eq!(r.usage.calls, 1);
        assert_eq!(r.model, None);
        // The model that answered, as the API names it
        let named = r#"{"model":"claude-opus-5-5-20260901","content":[{"type":"text","text":"x"}],"stop_reason":"end_turn","usage":{}}"#;
        assert_eq!(
            parse_reply(200, named).unwrap().model.as_deref(),
            Some("claude-opus-5-5-20260901")
        );
        let err = parse_reply(
            401,
            r#"{"type":"error","error":{"type":"authentication_error","message":"invalid x-api-key"}}"#,
        )
        .unwrap_err();
        assert!(err.to_string().contains("authentication_error"));
        let refusal = r#"{"content":[],"stop_reason":"refusal","stop_details":{"type":"refusal","category":"cyber"}}"#;
        assert!(
            parse_reply(200, refusal)
                .unwrap_err()
                .to_string()
                .contains("cyber")
        );
        // Errors tell whether to retry and whether the CLI should answer
        let api = |status, text: &str| parse_response(status, text).unwrap_err();
        let credit = api(
            400,
            r#"{"type":"error","error":{"type":"invalid_request_error","message":"Your credit balance is too low to access the Anthropic API."}}"#,
        );
        assert!(!credit.retryable() && credit.wants_cli());
        let bad = api(
            400,
            r#"{"type":"error","error":{"type":"invalid_request_error","message":"tools.0: bad"}}"#,
        );
        assert!(!bad.retryable() && !bad.wants_cli());
        let overloaded = api(
            529,
            r#"{"type":"error","error":{"type":"overloaded_error","message":"Overloaded"}}"#,
        );
        assert!(overloaded.retryable() && overloaded.wants_cli());
        assert_eq!(api(502, "<html>bad gateway</html>").status, 502);
    }

    #[test]
    fn puts_streams_together() {
        let content = json!([
            {"type": "thinking", "thinking": "", "signature": "sig-1"},
            {"type": "text", "text": "Claude Shannon was born in 1916",
             "citations": [{"type": "web_search_result_location", "url": "https://w.org/Shannon",
                            "title": "Claude Shannon", "encrypted_index": "Eo8", "cited_text": "born 1916"}]},
            {"type": "server_tool_use", "id": "srvtoolu_1", "name": "web_search", "input": {"query": "shannon"}},
            {"type": "web_search_tool_result", "tool_use_id": "srvtoolu_1",
             "content": [{"type": "web_search_result", "url": "https://w.org/Shannon", "title": "Claude Shannon",
                          "encrypted_content": "EqgfC", "page_age": null}]},
            {"type": "tool_use", "id": "toolu_1", "name": "search", "input": {"query": "炸弹鱼", "limit": 3}}
        ]);
        let usage = json!({"input_tokens": 50, "output_tokens": 70, "cache_read_input_tokens": 900,
                           "server_tool_use": {"web_search_requests": 1}});
        let (status, body) = streamed(content.clone(), "tool_use", usage.clone());
        let message = parse_response(status, &body).unwrap();
        assert_eq!(message["content"], content);
        assert_eq!(message["stop_reason"], "tool_use");
        assert_eq!(message["usage"], usage);
        assert_eq!(message["model"], "claude-opus-5-5");
        // An error in the stream, and a stream cut short
        let overloaded = "event: message_start\ndata: {\"type\":\"message_start\",\"message\":{\"content\":[]}}\n\n\
            event: error\ndata: {\"type\": \"error\", \"error\": {\"type\": \"overloaded_error\", \"message\": \"Overloaded\"}}\n\n";
        let e = parse_response(200, overloaded).unwrap_err();
        assert_eq!((e.status, e.kind.as_str()), (529, "overloaded_error"));
        assert!(e.retryable());
        let cut = &body[..body.find("event: message_delta").unwrap()];
        let e = parse_response(200, cut).unwrap_err();
        assert_eq!(e.status, 0);
        assert!(e.retryable() && !e.wants_cli());
        // CRLF line ends read the same
        let crlf = body.replace('\n', "\r\n");
        assert_eq!(parse_response(200, &crlf).unwrap()["content"], content);
    }

    #[test]
    fn retries_overload_then_succeeds() {
        let sent = std::sync::Arc::new(Mutex::new(Vec::new()));
        let fake = Fake {
            replies: Mutex::new(alloc::vec![(529, String::from("{}")), ok("fine")]),
            sent: sent.clone(),
        };
        let client = Client::with_transport(
            Box::new(fake),
            String::from("test-key"),
            Settings::default(),
        );
        let reply = client.send(&Prompt::default()).unwrap();
        assert_eq!(reply.text, "fine");
        assert_eq!(sent.lock().unwrap().len(), 2);
        assert_eq!(client.backend(), Backend::Api);
        // No model in the answer: the one the request named
        let by = client.answered_by(&reply);
        assert_eq!(by.backend, Some(Backend::Api));
        assert_eq!(by.model.as_deref(), Some(DEFAULT_MODEL));
        assert_eq!(by.effort.as_deref(), Some(DEFAULT_EFFORT));
        assert_eq!(by.usage.unwrap().calls, 1);
        assert!(!alloc::format!("{client:?}").contains("test-key"));
    }

    #[test]
    fn sends_at_another_effort_and_counts_what_falls_short() {
        let dir =
            std::env::temp_dir().join(alloc::format!("cuttlefish-effort-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let cut = streamed(
            json!([{"type": "text", "text": "{\"summ"}]),
            "max_tokens",
            json!({"input_tokens": 100, "output_tokens": 64000}),
        );
        let sent = std::sync::Arc::new(Mutex::new(Vec::new()));
        let fake = Fake {
            replies: Mutex::new(alloc::vec![ok("seen"), cut]),
            sent: sent.clone(),
        };
        let settings = Settings {
            usage_log: Some(dir.join(crate::usage::FILE)),
            ..Settings::default()
        };
        let client = Client::with_transport(Box::new(fake), String::from("test-key"), settings);
        let reply = client.send_at("high", &Prompt::default()).unwrap();
        assert_eq!(reply.effort.as_deref(), Some("high"));
        assert_eq!(client.answered_by(&reply).effort.as_deref(), Some("high"));
        assert_eq!(sent.lock().unwrap()[0]["output_config"]["effort"], "high");
        // The client's own effort stays for its other calls
        assert_eq!(client.settings.effort, DEFAULT_EFFORT);
        // Cut off at max_tokens: an error, with what the call used beside it
        let e = client.send_at("high", &Prompt::default()).unwrap_err();
        let spent = e.downcast_ref::<Spent>().expect("what it used");
        assert_eq!((spent.0.calls, spent.0.output), (1, 64000));
        assert!(
            alloc::format!("{e:#}").contains("cut off at max_tokens"),
            "{e:#}"
        );
        // Both calls logged at the effort asked for
        let log = std::fs::read_to_string(dir.join(crate::usage::FILE)).unwrap();
        let lines: Vec<crate::usage::Line> = log
            .lines()
            .map(|l| serde_json::from_str(l).unwrap())
            .collect();
        assert_eq!(lines.len(), 2);
        assert!(lines.iter().all(|l| l.effort.as_deref() == Some("high")));
        assert_eq!(lines[1].stop.as_deref(), Some("max_tokens"));
        std::fs::remove_dir_all(&dir).unwrap();
    }

    /// Tools that record what they were asked and what the server tools did
    #[derive(Default)]
    struct Recorder {
        calls: Mutex<Vec<(String, Value)>>,
        heard: Mutex<Vec<ServerUse>>,
    }

    impl Tools for Recorder {
        fn list(&self) -> Vec<Value> {
            crate::mcp::tests::Echo.list()
        }

        fn call(&self, name: &str, arguments: &Value) -> (String, bool) {
            self.calls
                .lock()
                .unwrap()
                .push((String::from(name), arguments.clone()));
            crate::mcp::tests::Echo.call(name, arguments)
        }

        fn heard(&self, used: &ServerUse) {
            self.heard.lock().unwrap().push(used.clone());
        }
    }

    #[test]
    fn runs_the_tool_loop() {
        let dir =
            std::env::temp_dir().join(alloc::format!("cuttlefish-loop-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let usage = |input: u64, read: u64| {
            json!({"input_tokens": input, "output_tokens": 100, "cache_read_input_tokens": read,
                   "cache_creation_input_tokens": 1000})
        };
        let thinking = json!({"type": "thinking", "thinking": "", "signature": "sig-1"});
        let sent = std::sync::Arc::new(Mutex::new(Vec::new()));
        let fake = Fake {
            replies: Mutex::new(alloc::vec![
                // Thinks, then calls two tools at once; a web search waits
                // beside them
                streamed(
                    json!([thinking,
                        {"type": "server_tool_use", "id": "srvtoolu_1", "name": "web_fetch",
                         "input": {"url": "https://splatoonwiki.org/wiki/Steelhead"}},
                        {"type": "tool_use", "id": "toolu_1", "name": "echo", "input": {"text": "Steelhead: 3 s"}},
                        {"type": "tool_use", "id": "toolu_2", "name": "fail", "input": {}}]),
                    "tool_use",
                    usage(2000, 0),
                ),
                // The page read begins the next response; the loop pauses
                streamed(
                    json!([{"type": "web_fetch_tool_result", "tool_use_id": "srvtoolu_1",
                            "content": {"type": "web_fetch_result", "url": "https://splatoonwiki.org/wiki/Steelhead",
                                        "content": {"type": "document", "title": "Steelhead - Inkipedia",
                                                    "source": {"type": "text", "media_type": "text/plain", "data": "..."}}}},
                           {"type": "text", "text": "The bomb "}]),
                    "pause_turn",
                    usage(300, 2000),
                ),
                // And ends, citing the page read
                streamed(
                    json!([{"type": "text", "text": "explodes 3 s after the throw.",
                            "citations": [{"type": "char_location", "document_index": 0,
                                           "document_title": "Steelhead - Inkipedia",
                                           "start_char_index": 0, "end_char_index": 3, "cited_text": "..."}]}]),
                    "end_turn",
                    usage(50, 2300),
                ),
            ]),
            sent: sent.clone(),
        };
        let settings = Settings {
            usage_log: Some(dir.join(crate::usage::FILE)),
            ..Settings::default()
        };
        let client = Client::with_transport(Box::new(fake), String::from("test-key"), settings);
        let tools = Recorder::default();
        let prompt = Prompt {
            system: String::from("sys"),
            user: alloc::vec![Block::Text(String::from("When does it explode?"))],
            ..Default::default()
        };
        let reply = client.send_with_tools(&prompt, &tools).unwrap();
        assert_eq!(reply.text, "The bomb explodes 3 s after the throw.");
        assert_eq!(reply.stop_reason, "end_turn");
        assert_eq!(
            reply.cited_web,
            [(
                String::from("https://splatoonwiki.org/wiki/Steelhead"),
                String::from("Steelhead - Inkipedia")
            )]
        );
        // Both tools ran, and the page read was heard
        let calls = tools.calls.lock().unwrap();
        assert_eq!(calls.len(), 2);
        assert_eq!(calls[0].1["text"], "Steelhead: 3 s");
        assert_eq!(
            *tools.heard.lock().unwrap(),
            [ServerUse::Fetch {
                url: String::from("https://splatoonwiki.org/wiki/Steelhead"),
                title: Some(String::from("Steelhead - Inkipedia")),
                error: None
            }]
        );
        let sent = sent.lock().unwrap();
        assert_eq!(sent.len(), 3);
        // The second request: the assistant turn as it came, thinking block
        // and its signature included, then the results alone
        let messages = sent[1]["messages"].as_array().unwrap();
        assert_eq!(messages.len(), 3);
        assert_eq!(messages[1]["role"], "assistant");
        assert_eq!(messages[1]["content"][0], thinking);
        assert_eq!(messages[1]["content"][1]["type"], "server_tool_use");
        assert_eq!(messages[2]["role"], "user");
        let results = messages[2]["content"].as_array().unwrap();
        assert_eq!(results.len(), 2);
        assert_eq!(results[0]["tool_use_id"], "toolu_1");
        assert_eq!(results[0]["content"], "Steelhead: 3 s");
        assert!(results[0].get("is_error").is_none());
        assert_eq!(results[1]["is_error"], true);
        // The first request stays the prefix of the next ones
        assert_eq!(sent[1]["messages"][0], sent[0]["messages"][0]);
        assert_eq!(sent[1]["tools"], sent[0]["tools"]);
        assert_eq!(sent[1]["system"], sent[0]["system"]);
        // After the pause, the paused turn goes back as it came
        let messages = sent[2]["messages"].as_array().unwrap();
        assert_eq!(messages.len(), 4);
        assert_eq!(messages[3]["role"], "assistant");
        assert_eq!(messages[3]["content"][1]["text"], "The bomb ");
        // Usage summed over the three calls, priced at Opus 5.5's list price
        let u = reply.usage;
        assert_eq!((u.calls, u.input, u.output), (3, 2350, 300));
        assert_eq!((u.cache_read, u.cache_write), (4300, 3000));
        let expected = (2350.0 * 4.0 + 3000.0 * 5.0 + 4300.0 * 0.2 + 300.0 * 20.0) / 1e6;
        assert!((u.cost_usd.unwrap() - expected).abs() < 1e-9, "{u:?}");
        assert_eq!(client.answered_by(&reply).usage, Some(u));
        // One line per call in the log
        let log = std::fs::read_to_string(dir.join(crate::usage::FILE)).unwrap();
        let lines: Vec<crate::usage::Line> = log
            .lines()
            .map(|l| serde_json::from_str(l).unwrap())
            .collect();
        assert_eq!(lines.len(), 3);
        assert_eq!(lines[0].stop.as_deref(), Some("tool_use"));
        assert_eq!(lines[2].model, "claude-opus-5-5");
        assert_eq!(lines[2].effort.as_deref(), Some("max"));
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn echoes_what_a_fallback_left() {
        let content = [
            json!({"type": "thinking", "thinking": "", "signature": "a"}),
            json!({"type": "text", "text": "Partial "}),
            json!({"type": "tool_use", "id": "toolu_old", "name": "echo", "input": {}}),
            json!({"type": "server_tool_use", "id": "srvtoolu_done", "name": "web_search", "input": {}}),
            json!({"type": "web_search_tool_result", "tool_use_id": "srvtoolu_done", "content": []}),
            json!({"type": "server_tool_use", "id": "srvtoolu_open", "name": "web_search", "input": {}}),
            json!({"type": "fallback", "from": {"model": "claude-opus-5-5"}, "to": {"model": "claude-opus-4-8"}}),
            json!({"type": "thinking", "thinking": "", "signature": "b"}),
            json!({"type": "tool_use", "id": "toolu_new", "name": "echo", "input": {"text": "x"}}),
        ];
        let echoed = echo_content(&content);
        let kinds: Vec<&str> = echoed.iter().map(|b| b["type"].as_str().unwrap()).collect();
        assert_eq!(
            kinds,
            [
                "text",
                "server_tool_use",
                "web_search_tool_result",
                "fallback",
                "thinking",
                "tool_use"
            ]
        );
        assert_eq!(echoed[1]["id"], "srvtoolu_done");
        // Only the calls after the handover run; the model is the new one
        let calls = client_calls(&content);
        assert_eq!(calls.len(), 1);
        assert_eq!(calls[0].0, "toolu_new");
        let message = json!({"model": "claude-opus-5-5", "content": content});
        assert_eq!(served_model(&message), "claude-opus-4-8");
        // Without a fallback, everything goes back
        assert_eq!(echo_content(&content[..5]), content[..5]);
    }

    #[test]
    fn the_cli_stands_in_when_the_api_has_no_credit() {
        use crate::claude_cli::tests::success;
        struct Canned(crate::claude_cli::Output);
        impl crate::claude_cli::Runner for Canned {
            fn run(
                &self,
                _: &mut std::process::Command,
                _: &str,
            ) -> Result<crate::claude_cli::Output> {
                Ok(self.0.clone())
            }
        }
        let credit = (
            400,
            String::from(
                r#"{"type":"error","error":{"type":"invalid_request_error","message":"Your credit balance is too low to access the Anthropic API."}}"#,
            ),
        );
        let sent = std::sync::Arc::new(Mutex::new(Vec::new()));
        let fake = Fake {
            replies: Mutex::new(alloc::vec![credit.clone()]),
            sent: sent.clone(),
        };
        let cli = Cli::with_runner(
            PathBuf::from("claude"),
            Box::new(Canned(success("From the CLI."))),
        );
        let client = Client::with_transport(
            Box::new(fake),
            String::from("test-key"),
            Settings::default(),
        )
        .with_fallback(cli);
        let reply = client.send(&Prompt::default()).unwrap();
        assert_eq!(reply.text, "From the CLI.");
        let by = client.answered_by(&reply);
        assert_eq!(by.backend, Some(Backend::ClaudeCli));
        assert_eq!(by.usage, None);
        // Not retried: one call
        assert_eq!(sent.lock().unwrap().len(), 1);
        // Without a CLI the error stands
        let fake = Fake {
            replies: Mutex::new(alloc::vec![credit]),
            sent,
        };
        let client = Client::with_transport(
            Box::new(fake),
            String::from("test-key"),
            Settings::default(),
        );
        let e = client.send(&Prompt::default()).unwrap_err();
        assert!(e.to_string().contains("credit balance"), "{e}");
    }

    #[test]
    fn backends_have_names() {
        assert_eq!("claude-cli".parse::<Backend>().unwrap(), Backend::ClaudeCli);
        assert_eq!(" api ".parse::<Backend>().unwrap(), Backend::Api);
        assert_eq!(Backend::default(), Backend::Auto);
        assert_eq!(Backend::ClaudeCli.to_string(), "claude-cli");
        assert_eq!(
            serde_json::to_value(Backend::ClaudeCli).unwrap(),
            json!("claude-cli")
        );
        assert!("openai".parse::<Backend>().is_err());
        assert_eq!(Settings::default().model, None);
    }
}
