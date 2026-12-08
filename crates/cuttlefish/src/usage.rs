//! What the model's calls of the Messages API use and cost.
//!
//! Every call reports its `usage`: the input tokens read at the full price
//! (those after the last cache breakpoint), the input tokens read from and
//! written to the prompt cache, the output tokens (thinking included) and
//! the server tools' counts (web searches, pages read). [`Usage::of_message`]
//! reads one call's and prices it at Anthropic's list price ([`PRICES`],
//! [`WEB_SEARCH_USD`]); [`Usage::add`] sums the calls of an answer (its tool
//! loop and, for a long range, the first pass that picks the key moments).
//! An answer keeps its sum ([`crate::llm::AnsweredBy::usage`]: the chat's
//! messages, the deep eval's rows), and every call is appended to a local
//! log, one JSON line each ([`Line`], [`append`]: [`FILE`] in
//! [`crate::store::cache_dir`], never the synced store), which the lab sums
//! per local day ([`Tally`]) for the Knowledge view.
//!
//! The prices are per million tokens, from Anthropic's pricing page
//! (platform.claude.com/docs/en/about-claude/pricing, read on 2026-10-20),
//! for the global inference geography at standard speed, which is all
//! Cuttlefish asks for. A model the table does not name has no price: its
//! calls count their tokens but no cost (`cost_usd` is none). Claude Haiku
//! 5.5 is left out on purpose, since its prices depend on each prompt's
//! length. With server-side fallback the response lists every attempt
//! (`usage.iterations`), each priced at the rates of the model that ran it;
//! an attempt declined before any output is counted too, though Anthropic
//! bills such a decline only in some refusal categories, so the cost of a
//! fallen-back call is an upper bound.

use alloc::collections::BTreeMap;
use alloc::string::String;
use alloc::vec::Vec;
use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::io::{Read, Seek, SeekFrom, Write};
use std::os::unix::fs::MetadataExt;
use std::path::Path;

/// The log's file name in the local cache folder
pub const FILE: &str = "usage.jsonl";

/// One web search, in US dollars ($10 per 1,000 searches). Web fetch costs
/// nothing beyond its tokens, nor does the code execution behind the web
/// tools' dynamic filtering
pub const WEB_SEARCH_USD: f64 = 0.01;

/// A model's list prices, in US dollars per million tokens
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Price {
    /// The model's id; dated ids that start with it and a `-` count too
    pub model: &'static str,
    /// Input tokens at the full price
    pub input: f64,
    /// Input tokens written to the 5-minute cache
    pub cache_write_5m: f64,
    /// Input tokens written to the 1-hour cache
    pub cache_write_1h: f64,
    /// Input tokens read from the cache (hits and refreshes)
    pub cache_read: f64,
    /// Output tokens, thinking included
    pub output: f64,
}

/// Shorthand for the table
const fn price(
    model: &'static str,
    input: f64,
    cache_write_5m: f64,
    cache_write_1h: f64,
    cache_read: f64,
    output: f64,
) -> Price {
    Price {
        model,
        input,
        cache_write_5m,
        cache_write_1h,
        cache_read,
        output,
    }
}

/// The models Cuttlefish may run or fall back to, at list price
pub const PRICES: &[Price] = &[
    price("claude-fable-5-1", 10.0, 12.5, 20.0, 0.25, 50.0),
    price("claude-mythos-5-1", 10.0, 12.5, 20.0, 0.25, 50.0),
    price("claude-fable-5", 10.0, 12.5, 20.0, 1.0, 50.0),
    price("claude-mythos-5", 10.0, 12.5, 20.0, 1.0, 50.0),
    price("claude-opus-5-5", 4.0, 5.0, 8.0, 0.2, 20.0),
    price("claude-opus-5", 5.0, 6.25, 10.0, 0.5, 25.0),
    price("claude-opus-4-8", 5.0, 6.25, 10.0, 0.5, 25.0),
    price("claude-opus-4-7", 5.0, 6.25, 10.0, 0.5, 25.0),
    price("claude-opus-4-6", 5.0, 6.25, 10.0, 0.5, 25.0),
    price("claude-opus-4-5", 5.0, 6.25, 10.0, 0.5, 25.0),
    price("claude-sonnet-5-5", 2.0, 2.5, 4.0, 0.1, 10.0),
    price("claude-sonnet-5", 2.0, 2.5, 4.0, 0.2, 10.0),
    price("claude-sonnet-4-6", 3.0, 3.75, 6.0, 0.3, 15.0),
    price("claude-sonnet-4-5", 3.0, 3.75, 6.0, 0.3, 15.0),
    price("claude-haiku-4-5", 1.0, 1.25, 2.0, 0.1, 5.0),
];

/// The prices of a model: the entry the name is, or starts with followed by
/// `-` (a dated id), the longest such (`claude-opus-5-5` before
/// `claude-opus-5`)
pub fn price_of(model: &str) -> Option<&'static Price> {
    PRICES
        .iter()
        .filter(|p| {
            model == p.model
                || model
                    .strip_prefix(p.model)
                    .is_some_and(|rest| rest.starts_with('-'))
        })
        .max_by_key(|p| p.model.len())
}

/// Dollars kept to a millionth, so sums do not show float noise
fn round(usd: f64) -> f64 {
    (usd * 1e6).round() / 1e6
}

/// What calls of the API used, summed
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Usage {
    /// Input tokens read at the full price
    #[serde(default)]
    pub input: u64,
    /// Output tokens, thinking included
    #[serde(default)]
    pub output: u64,
    /// Input tokens read from the prompt cache
    #[serde(default)]
    pub cache_read: u64,
    /// Input tokens written to the prompt cache
    #[serde(default)]
    pub cache_write: u64,
    /// Web searches
    #[serde(default, skip_serializing_if = "is_zero")]
    pub web_searches: u64,
    /// Pages read with web fetch
    #[serde(default, skip_serializing_if = "is_zero")]
    pub web_fetches: u64,
    /// Calls of the API summed; 0 for an answer of the Claude CLI, whose
    /// tokens count against the subscription, not the key
    #[serde(default)]
    pub calls: u32,
    /// What the calls cost at list price, in US dollars; none when a call's
    /// model has no price here
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cost_usd: Option<f64>,
}

fn is_zero(n: &u64) -> bool {
    *n == 0
}

/// A count of a usage object, 0 when missing
fn count(usage: &Value, key: &str) -> u64 {
    usage[key].as_u64().unwrap_or(0)
}

impl Usage {
    /// Adds the calls of `other`; the cost stays known while every call's
    /// is
    pub fn add(&mut self, other: &Usage) {
        self.cost_usd = match (self.cost_usd, other.cost_usd) {
            (Some(a), Some(b)) => Some(round(a + b)),
            (_, cost) if self.calls == 0 => cost,
            (cost, _) if other.calls == 0 => cost,
            _ => None,
        };
        self.input += other.input;
        self.output += other.output;
        self.cache_read += other.cache_read;
        self.cache_write += other.cache_write;
        self.web_searches += other.web_searches;
        self.web_fetches += other.web_fetches;
        self.calls += other.calls;
    }

    /// The usage of one response of the Messages API (a message as the
    /// non-streaming API returns it, or as [`crate::llm::message_of_stream`]
    /// puts it together), priced at the rates of the models that ran it
    pub fn of_message(message: &Value) -> Usage {
        let u = &message["usage"];
        let served = crate::llm::served_model(message);
        let mut out = Usage {
            web_searches: count(&u["server_tool_use"], "web_search_requests"),
            web_fetches: count(&u["server_tool_use"], "web_fetch_requests"),
            calls: 1,
            ..Usage::default()
        };
        let mut cost = Some(out.web_searches as f64 * WEB_SEARCH_USD);
        // With a fallback, every attempt is in `iterations` and the top
        // level holds only the one that answered
        let fell_back = u["iterations"]
            .as_array()
            .filter(|its| its.iter().any(|i| i["type"] == "fallback_message"));
        let attempts: Vec<(&str, &Value)> = match fell_back {
            Some(its) => its
                .iter()
                .map(|i| (i["model"].as_str().unwrap_or(served.as_str()), i))
                .collect(),
            None => alloc::vec![(served.as_str(), u)],
        };
        for (model, attempt) in attempts {
            let input = count(attempt, "input_tokens");
            let output = count(attempt, "output_tokens");
            let read = count(attempt, "cache_read_input_tokens");
            let written = count(attempt, "cache_creation_input_tokens");
            let hour = count(&attempt["cache_creation"], "ephemeral_1h_input_tokens").min(written);
            out.input += input;
            out.output += output;
            out.cache_read += read;
            out.cache_write += written;
            cost = cost.zip(price_of(model)).map(|(sum, p)| {
                sum + (input as f64 * p.input
                    + (written - hour) as f64 * p.cache_write_5m
                    + hour as f64 * p.cache_write_1h
                    + read as f64 * p.cache_read
                    + output as f64 * p.output)
                    / 1e6
            });
        }
        out.cost_usd = cost.map(round);
        out
    }

    /// Every input token of the calls: read at the full price, from the
    /// cache, and written to it
    pub fn prompt(&self) -> u64 {
        self.input + self.cache_read + self.cache_write
    }

    /// One line for logs and the CLI: `3 calls, 41,200 input tokens (38,000
    /// from the cache, 1,200 written to it), 2,100 output, 2 web searches,
    /// $0.1234 at list price`
    pub fn line(&self) -> String {
        let mut out = alloc::format!(
            "{} call{}, {} input tokens ({} from the cache, {} written to it), {} output",
            self.calls,
            if self.calls == 1 { "" } else { "s" },
            self.prompt(),
            self.cache_read,
            self.cache_write,
            self.output
        );
        if self.web_searches > 0 {
            out.push_str(&alloc::format!(", {} web searches", self.web_searches));
        }
        if self.web_fetches > 0 {
            out.push_str(&alloc::format!(", {} pages read", self.web_fetches));
        }
        match self.cost_usd {
            Some(usd) => out.push_str(&alloc::format!(", ${usd:.4} at list price")),
            None => out.push_str(", no list price known"),
        }
        out
    }
}

/// One call in the log
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Line {
    /// When the call ended, in Unix ms
    pub t_ms: u64,
    /// The model that answered
    #[serde(default)]
    pub model: String,
    /// The effort asked for
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub effort: Option<String>,
    /// Why the model stopped (`end_turn`, `tool_use`, ...)
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub stop: Option<String>,
    /// What the call used
    #[serde(flatten)]
    pub usage: Usage,
}

/// Appends a call to the log at `path`, one line written at once
pub fn append(path: &Path, line: &Line) -> Result<()> {
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let mut text = serde_json::to_string(line)?;
    text.push('\n');
    std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(path)
        .and_then(|mut f| f.write_all(text.as_bytes()))
        .with_context(|| alloc::format!("writing {}", path.display()))
}

/// The calls of one local day
#[derive(Clone, Debug, Default, PartialEq, Serialize)]
pub struct Day {
    /// The day, `2026-10-20`, in this machine's time zone
    pub date: String,
    /// What its calls used; the cost is that of the calls with a price
    #[serde(flatten)]
    pub usage: Usage,
    /// Calls whose model has no price here: in the tokens, not the cost
    pub unpriced: u32,
}

impl Day {
    fn add(&mut self, usage: &Usage) {
        let cost = self.usage.cost_usd.unwrap_or(0.0) + usage.cost_usd.unwrap_or(0.0);
        self.usage.add(usage);
        self.usage.cost_usd = Some(round(cost));
        if usage.cost_usd.is_none() {
            self.unpriced += usage.calls;
        }
    }
}

/// The log summed per local day, read on from where it was read last: the
/// lab keeps one and asks it for the days whenever the page does, so the
/// log is read once however long it grows
#[derive(Debug, Default)]
pub struct Tally {
    /// The file read (device and inode) and how many of its bytes
    read: Option<((u64, u64), u64)>,
    days: BTreeMap<String, Day>,
}

/// A line's local day
fn day_of(t_ms: u64) -> String {
    use chrono::TimeZone;
    chrono::Local
        .timestamp_millis_opt(t_ms as i64)
        .single()
        .map_or_else(String::new, |t| t.format("%Y-%m-%d").to_string())
}

impl Tally {
    /// Reads what the log at `path` gained since the last look (all of it
    /// again when the file was replaced or cut) and gives the last `n` days
    /// with calls, newest first; none before the first call
    pub fn days(&mut self, path: &Path, n: usize) -> Result<Vec<Day>> {
        match std::fs::File::open(path) {
            Ok(mut file) => self.read_on(&mut file)?,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                *self = Tally::default();
            }
            Err(e) => return Err(e).with_context(|| alloc::format!("reading {}", path.display())),
        }
        Ok(self.days.values().rev().take(n).cloned().collect())
    }

    /// Reads the file on from the last complete line read
    fn read_on(&mut self, file: &mut std::fs::File) -> Result<()> {
        let meta = file.metadata()?;
        let id = (meta.dev(), meta.ino());
        let from = match self.read {
            Some((was, offset)) if was == id && offset <= meta.len() => offset,
            _ => {
                self.days.clear();
                0
            }
        };
        file.seek(SeekFrom::Start(from))?;
        let mut bytes = Vec::new();
        file.read_to_end(&mut bytes)?;
        // Only whole lines: one being written is read next time
        let whole = bytes.iter().rposition(|&b| b == b'\n').map_or(0, |i| i + 1);
        for line in String::from_utf8_lossy(&bytes[..whole]).lines() {
            let Ok(call) = serde_json::from_str::<Line>(line) else {
                continue;
            };
            let date = day_of(call.t_ms);
            let day = self.days.entry(date.clone()).or_insert_with(|| Day {
                date,
                ..Day::default()
            });
            day.add(&call.usage);
        }
        self.read = Some((id, from + whole as u64));
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn finds_prices_by_model() {
        assert_eq!(price_of("claude-opus-5-5").unwrap().output, 20.0);
        // A dated id, and the longest name winning over its prefix
        assert_eq!(price_of("claude-opus-5-5-20261001").unwrap().input, 4.0);
        assert_eq!(price_of("claude-opus-5").unwrap().input, 5.0);
        assert_eq!(price_of("claude-opus-5-20260401").unwrap().input, 5.0);
        assert!(price_of("claude-opus-50").is_none());
        assert!(price_of("claude-haiku-5-5").is_none());
        assert!(price_of("").is_none());
    }

    #[test]
    fn prices_a_call() {
        let message = json!({
            "model": "claude-opus-5-5",
            "usage": {
                "input_tokens": 1_000, "output_tokens": 2_000,
                "cache_read_input_tokens": 100_000, "cache_creation_input_tokens": 10_000,
                "cache_creation": {"ephemeral_5m_input_tokens": 8_000, "ephemeral_1h_input_tokens": 2_000},
                "server_tool_use": {"web_search_requests": 3, "web_fetch_requests": 1}
            }
        });
        let u = Usage::of_message(&message);
        assert_eq!(
            (u.input, u.output, u.cache_read, u.cache_write),
            (1_000, 2_000, 100_000, 10_000)
        );
        assert_eq!((u.web_searches, u.web_fetches, u.calls), (3, 1, 1));
        assert_eq!(u.prompt(), 111_000);
        // 1k × $4 + 8k × $5 + 2k × $8 + 100k × $0.20 + 2k × $20, per
        // million, and three searches at a cent
        let expected = (4_000.0 + 40_000.0 + 16_000.0 + 20_000.0 + 40_000.0) / 1e6 + 0.03;
        assert!((u.cost_usd.unwrap() - expected).abs() < 1e-9, "{u:?}");
        // A model without a price: tokens, no cost
        let unknown =
            Usage::of_message(&json!({"model": "claude-haiku-5-5", "usage": {"input_tokens": 5}}));
        assert_eq!(unknown.input, 5);
        assert_eq!(unknown.cost_usd, None);
        assert!(unknown.line().ends_with("no list price known"));
    }

    #[test]
    fn prices_every_attempt_of_a_fallback() {
        let message = json!({
            "model": "claude-opus-4-8",
            "content": [{"type": "fallback", "from": {"model": "claude-opus-5-5"}, "to": {"model": "claude-opus-4-8"}}],
            "usage": {
                "input_tokens": 400, "output_tokens": 100,
                "iterations": [
                    {"type": "message", "model": "claude-opus-5-5", "input_tokens": 500, "output_tokens": 0},
                    {"type": "fallback_message", "model": "claude-opus-4-8", "input_tokens": 400, "output_tokens": 100}
                ]
            }
        });
        let u = Usage::of_message(&message);
        assert_eq!((u.input, u.output), (900, 100));
        let expected = (500.0 * 4.0 + 400.0 * 5.0 + 100.0 * 25.0) / 1e6;
        assert!((u.cost_usd.unwrap() - expected).abs() < 1e-12, "{u:?}");
    }

    #[test]
    fn sums_calls() {
        let one = Usage {
            input: 10,
            output: 5,
            cache_read: 100,
            cache_write: 20,
            web_searches: 1,
            web_fetches: 0,
            calls: 1,
            cost_usd: Some(0.1),
        };
        let mut sum = Usage::default();
        sum.add(&one);
        assert_eq!(sum, one);
        sum.add(&one);
        assert_eq!((sum.input, sum.calls, sum.web_searches), (20, 2, 2));
        assert_eq!(sum.cost_usd, Some(0.2));
        // A call without a price makes the sum's cost unknown
        sum.add(&Usage {
            calls: 1,
            cost_usd: None,
            ..Usage::default()
        });
        assert_eq!(sum.cost_usd, None);
        assert_eq!(sum.calls, 3);
        // Adding nothing keeps it
        let mut kept = one;
        kept.add(&Usage::default());
        assert_eq!(kept, one);
        // As the files keep it: zero counts of server tools left out
        let written = serde_json::to_value(one).unwrap();
        assert_eq!(written["cost_usd"], 0.1);
        assert!(written.get("web_fetches").is_none());
        assert_eq!(serde_json::from_value::<Usage>(written).unwrap(), one);
    }

    #[test]
    fn logs_and_sums_days() {
        let dir =
            std::env::temp_dir().join(alloc::format!("cuttlefish-usage-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let path = dir.join(FILE);
        let mut tally = Tally::default();
        assert!(tally.days(&path, 30).unwrap().is_empty());
        let line = |t_ms: u64, cost: Option<f64>| Line {
            t_ms,
            model: String::from("claude-opus-5-5"),
            effort: Some(String::from("max")),
            stop: Some(String::from("end_turn")),
            usage: Usage {
                input: 100,
                output: 10,
                calls: 1,
                cost_usd: cost,
                ..Usage::default()
            },
        };
        // Two calls on one day, a third a day later
        let t = 1_790_000_000_000;
        append(&path, &line(t, Some(0.5))).unwrap();
        append(&path, &line(t + 60_000, Some(0.25))).unwrap();
        let days = tally.days(&path, 30).unwrap();
        assert_eq!(days.len(), 1);
        assert_eq!(days[0].usage.calls, 2);
        assert_eq!(days[0].usage.cost_usd, Some(0.75));
        append(&path, &line(t + 86_400_000, None)).unwrap();
        // Only the new line is read, and a torn last line waits
        let mut file = std::fs::OpenOptions::new()
            .append(true)
            .open(&path)
            .unwrap();
        file.write_all(b"{\"t_ms\": 1").unwrap();
        let days = tally.days(&path, 30).unwrap();
        assert_eq!(days.len(), 2);
        assert_eq!(days[0].usage.calls, 1);
        assert_eq!(days[0].unpriced, 1);
        assert_eq!(days[0].usage.cost_usd, Some(0.0));
        assert_eq!(days[1].usage.calls, 2);
        assert!(days[0].date > days[1].date);
        let raw = std::fs::read_to_string(&path).unwrap();
        assert!(
            raw.lines()
                .next()
                .unwrap()
                .contains("\"model\":\"claude-opus-5-5\"")
        );
        // A new file is read from its start
        std::fs::remove_file(&path).unwrap();
        append(&path, &line(t, Some(1.0))).unwrap();
        let days = tally.days(&path, 30).unwrap();
        assert_eq!(days.len(), 1);
        assert_eq!(days[0].usage.cost_usd, Some(1.0));
        assert_eq!(tally.days(&path, 0).unwrap().len(), 0);
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
