//! Orders to the bot in words: a sentence typed in the Studio becomes an
//! [`Order`], the table of what the bot goes for and what it counts, and the
//! bot answers how it goes
//!
//! `[studio] orders` names the file the order is written to (whole, by
//! rename), which `grizzco-bot` reads before each look (`GB_ORDERS`); its
//! answers are the lines of `<file>.said`. A sentence is read by a small
//! grammar of our names first ([`grammar`], no network), and what that does
//! not understand whole by a small model ([`model`]); what neither
//! understands is said and never sent. A person may also set the table by
//! hand ([`Orders::set`]), the same order with nothing said.
//!
//! An order as the file has it:
//!
//! ```json
//! {"v":1, "id":"1767150000000", "said":"kill the fish stick and bring its eggs",
//!  "steps":[{"do":"kill","what":{"kind":"fishstick","which":"nearest"},"worth":4},
//!           {"do":"bring","what":{"eggs_of":"step1"},"worth":4}],
//!  "others":0.4, "until":{"done":true,"s":40}}
//! ```
//!
//! An answer: `{"id":"1767150000000","state":"doing","step":1,"what":"...","why":"..."}`,
//! the state one of `taken`, `doing`, `done`, `cannot` and `over`; `pay` in any
//! of them tells what each row of the bot's table is worth as usual, and `s`
//! how many seconds the bot thinks it still needs.

pub mod grammar;
pub mod model;

use alloc::collections::BTreeMap;
use alloc::sync::Arc;
use anyhow::{Context, Result, bail, ensure};
use core::sync::atomic::{AtomicU64, Ordering};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::fs::File;
use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::sync::{Mutex, PoisonError};
use std::time::{SystemTime, UNIX_EPOCH};

/// The form's version
const VERSION: u8 = 1;
/// The longest sentence read, in characters
const LONGEST: usize = 200;
/// Steps of an order at most
pub const MOST_STEPS: usize = 6;
/// What a boss or an egg that was ordered counts, times its usual price
const WORTH: f64 = 4.0;
/// What everybody else counts meanwhile, and when only this was wanted
const OTHERS: f64 = 0.4;
const OTHERS_LESS: f64 = 0.1;
/// An order with steps ends by itself after so many seconds, or so many for
/// each step
const SECONDS: u32 = 40;
const SECONDS_A_STEP: u32 = 20;
/// How far a row of the table is turned down and up
const FACTORS: core::ops::RangeInclusive<f64> = 0.25..=4.0;
/// How near a place is held
const HOLD_WITHIN: f64 = 8.0;
/// The bot's answers are looked for in this much of the file's end, bytes
const ANSWERS_TAIL: u64 = 64 * 1024;

/// What an order may be about
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Kind {
    Steelhead,
    Flyfish,
    Scrapper,
    Eel,
    Stinger,
    Maws,
    Drizzler,
    Fishstick,
    Flipper,
    Lid,
    Bigshot,
    Snatcher,
    Chum,
    Cohock,
    Smallfry,
    /// Chum, Cohocks and Smallfry together
    Lessers,
    /// Golden eggs
    Eggs,
}

impl Kind {
    /// Every kind, for the model's schema
    pub const ALL: [Kind; 17] = [
        Kind::Steelhead,
        Kind::Flyfish,
        Kind::Scrapper,
        Kind::Eel,
        Kind::Stinger,
        Kind::Maws,
        Kind::Drizzler,
        Kind::Fishstick,
        Kind::Flipper,
        Kind::Lid,
        Kind::Bigshot,
        Kind::Snatcher,
        Kind::Chum,
        Kind::Cohock,
        Kind::Smallfry,
        Kind::Lessers,
        Kind::Eggs,
    ];

    /// One of the Boss Salmonids, which leave golden eggs
    pub fn is_boss(self) -> bool {
        self < Kind::Snatcher
    }
}

/// Which one of several, or a place
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Spot {
    /// The nearest to the player
    Nearest,
    /// The farthest from the player
    Far,
    /// The nearest to the egg basket; as a place, the basket
    Basket,
    /// The nearest to the reticle: "that one"
    Aim,
    Left,
    Right,
    Ahead,
    /// The spawning grounds, by number
    Gate0,
    Gate1,
    Gate2,
    /// Where the player stands (a place only)
    Here,
    /// The nearest wall (a place only)
    Wall,
    /// Each of them (which only)
    All,
}

impl Spot {
    /// What `which` may be
    pub const WHICH: [Spot; 11] = [
        Spot::Nearest,
        Spot::Far,
        Spot::Basket,
        Spot::Aim,
        Spot::Left,
        Spot::Right,
        Spot::Ahead,
        Spot::Gate0,
        Spot::Gate1,
        Spot::Gate2,
        Spot::All,
    ];
    /// What `place` may be
    pub const PLACES: [Spot; 10] = [
        Spot::Basket,
        Spot::Aim,
        Spot::Left,
        Spot::Right,
        Spot::Ahead,
        Spot::Gate0,
        Spot::Gate1,
        Spot::Gate2,
        Spot::Here,
        Spot::Wall,
    ];
}

/// What a step does
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Act {
    Kill,
    /// Golden eggs to the basket
    Bring,
    /// A boss to the basket, and killed there
    Lure,
    /// Neither gone for nor shot at, as long as the order stands
    Leave,
    /// Stay within `r` of a place, as long as the order stands
    Hold,
    Paint,
    Special,
}

impl Act {
    /// Every act, for the model's schema
    pub const ALL: [Act; 7] = [
        Act::Kill,
        Act::Bring,
        Act::Lure,
        Act::Leave,
        Act::Hold,
        Act::Paint,
        Act::Special,
    ];

    /// It has no end of its own and holds up no step after it
    pub fn stands(self) -> bool {
        matches!(self, Act::Leave | Act::Hold)
    }
}

/// How a step is done
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum How {
    /// The eggs thrown
    Throw,
    /// The eggs carried
    Carry,
    /// There as a squid
    Swim,
    /// Not a shot on the way
    Quiet,
    /// No shot at lesser Salmonids
    NoLessers,
    Fast,
}

impl How {
    /// Every way, for the model's schema
    pub const ALL: [How; 6] = [
        How::Throw,
        How::Carry,
        How::Swim,
        How::Quiet,
        How::NoLessers,
        How::Fast,
    ];
}

/// What a step is about: Salmonids or eggs (`kind`, none for any boss, and
/// `which` of them), the eggs of a boss of an earlier step (`eggs_of`, such
/// as `step1`), or a `place`
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct What {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub kind: Option<Kind>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub which: Option<Spot>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub eggs_of: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub place: Option<Spot>,
}

/// One thing to do; steps run one after the other
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Step {
    #[serde(rename = "do")]
    pub act: Act,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub what: Option<What>,
    /// How many times its usual price it counts
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub worth: Option<f64>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub how: Vec<How>,
    /// How far from the place, for [`Act::Hold`]
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub r: Option<f64>,
    /// Together with the step before, not after it
    #[serde(default, skip_serializing_if = "core::ops::Not::not")]
    pub with: bool,
}

/// A row of the bot's reward table, by the names its look has for them
/// (`GB_LOOK_PAY`)
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Row {
    /// More for a boss that falls by the basket
    Close,
    /// A boss dead, wherever
    Kill,
    /// A living boss hurt
    Hurt,
    /// An egg home
    Egg,
    /// An egg held
    Held,
    /// An egg lying
    Lying,
    /// HP lost
    Hp,
    /// Dying
    Death,
    /// Each living boss, a second
    Boss,
    /// A bomb into a launcher
    Cup,
}

impl Row {
    /// Every row, for the model's schema
    pub const ALL: [Row; 10] = [
        Row::Close,
        Row::Kill,
        Row::Hurt,
        Row::Egg,
        Row::Held,
        Row::Lying,
        Row::Hp,
        Row::Death,
        Row::Boss,
        Row::Cup,
    ];
}

/// How to play on the whole: how many times its usual price each row counts,
/// within [`FACTORS`]; one not named is as usual
pub type Table = BTreeMap<Row, f64>;

/// When the order ends by itself; without one, with the next order
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Until {
    /// Once every step is done
    #[serde(default, skip_serializing_if = "core::ops::Not::not")]
    pub done: bool,
    /// After so many seconds
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub s: Option<u32>,
}

/// How much everybody counts that no step is about
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Others {
    #[default]
    Usual,
    /// Only this was wanted
    Less,
    /// Everything else is to be left
    None,
}

/// What a sentence asks for: steps, a mood ([`Table`]), or the end of the
/// order there is
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Asked {
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub steps: Vec<Step>,
    /// How many times its usual price everybody and every egg counts that no
    /// step is about
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub others: Option<f64>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub table: Table,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub until: Option<Until>,
    #[serde(default, skip_serializing_if = "core::ops::Not::not")]
    pub cancel: bool,
}

impl Asked {
    /// What was understood, with the prices and the end every order has, so
    /// that they are the same whoever read the sentence
    fn new(mut steps: Vec<Step>, table: Table, others: Others, seconds: Option<u32>) -> Self {
        let mut stands = false;
        for step in &mut steps {
            // Eggs are there only once their boss is dead
            let after = step.what.as_ref().is_some_and(|w| w.eggs_of.is_some());
            step.with = stands || (step.with && !after);
            stands = step.act.stands();
            step.worth = matches!(step.act, Act::Kill | Act::Lure | Act::Bring).then_some(WORTH);
            step.r = (step.act == Act::Hold).then_some(HOLD_WITHIN);
        }
        let ends = steps.iter().filter(|step| !step.act.stands()).count() as u32;
        let asked = Self {
            others: match others {
                Others::None => Some(0.0),
                Others::Less => Some(OTHERS_LESS),
                Others::Usual => Some(OTHERS),
            }
            .filter(|_| others == Others::None || steps.iter().any(|s| s.worth.is_some())),
            until: (ends > 0 || seconds.is_some()).then_some(Until {
                done: ends > 0,
                s: seconds.or(Some(SECONDS.max(ends * SECONDS_A_STEP))),
            }),
            steps,
            table,
            cancel: false,
        };
        if asked.is_nothing() {
            return Self::default();
        }
        asked
    }

    /// Neither steps nor prices
    fn is_nothing(&self) -> bool {
        self.steps.is_empty() && self.table.is_empty() && self.others.is_none()
    }

    /// Whether it is an order the game and the bot have a meaning for: what
    /// the schema cannot say
    pub fn check(&self) -> Result<()> {
        let within = |x: Option<f64>, name: &str, low: f64, high: f64| {
            ensure!(
                x.is_none_or(|x| (low..=high).contains(&x)),
                "{name} is not within {low} and {high}"
            );
            Ok(())
        };
        if self.cancel {
            ensure!(
                *self
                    == Asked {
                        cancel: true,
                        ..Asked::default()
                    },
                "a cancel asks for nothing else"
            );
            return Ok(());
        }
        ensure!(
            !self.steps.is_empty() || !self.table.is_empty() || self.others.is_some(),
            "it asks for nothing"
        );
        ensure!(
            self.steps.len() <= MOST_STEPS,
            "more than {MOST_STEPS} steps"
        );
        within(self.others, "others", 0.0, 5.0)?;
        for (row, x) in &self.table {
            ensure!(
                FACTORS.contains(x),
                "{row:?} times {x} is not within {FACTORS:?}"
            );
        }
        if let Some(until) = self.until {
            ensure!(until != Until::default(), "an empty until");
            ensure!(
                until.s.is_none_or(|s| (1..=600).contains(&s)),
                "until.s is not within 1 and 600"
            );
        }
        for (i, step) in self.steps.iter().enumerate() {
            self.check_step(i, step)
                .with_context(|| format!("step {}", i + 1))?;
            within(step.worth, "worth", 0.0, 10.0)?;
            within(step.r, "r", 1.0, 40.0)?;
        }
        Ok(())
    }

    /// Whether step `i` is about something its act has a meaning for
    fn check_step(&self, i: usize, step: &Step) -> Result<()> {
        ensure!(i > 0 || !step.with, "nothing comes before the first step");
        ensure!(
            step.act == Act::Bring
                || !step
                    .how
                    .iter()
                    .any(|h| matches!(h, How::Throw | How::Carry)),
            "only eggs are thrown or carried"
        );
        let Some(what) = &step.what else {
            ensure!(
                matches!(step.act, Act::Special | Act::Paint),
                "it does not say what"
            );
            return Ok(());
        };
        if let Some(place) = what.place {
            ensure!(Spot::PLACES.contains(&place), "{place:?} is no place");
            ensure!(
                matches!(step.act, Act::Hold | Act::Paint | Act::Special),
                "a place is held, painted or gets a special"
            );
            ensure!(
                what.kind.is_none() && what.which.is_none() && what.eggs_of.is_none(),
                "a place and something else"
            );
            return Ok(());
        }
        if let Some(of) = &what.eggs_of {
            ensure!(
                step.act == Act::Bring,
                "only bring takes the eggs of a step"
            );
            ensure!(
                what.kind.is_none() && what.which.is_none(),
                "eggs of two kinds"
            );
            let earlier = of
                .strip_prefix("step")
                .and_then(|n| n.parse::<usize>().ok())
                .and_then(|n| n.checked_sub(1))
                .filter(|&n| n < i)
                .context("eggs of no earlier step")?;
            ensure!(
                matches!(self.steps[earlier].act, Act::Kill | Act::Lure),
                "eggs of a step that kills nobody"
            );
            return Ok(());
        }
        let which = what.which.context("it does not say which")?;
        ensure!(Spot::WHICH.contains(&which), "{which:?} is no which");
        match (step.act, what.kind) {
            (Act::Bring, Some(Kind::Eggs)) => Ok(()),
            (Act::Bring, _) => bail!("only golden eggs are brought"),
            (Act::Leave, _) => Ok(()),
            (Act::Kill | Act::Special, Some(Kind::Eggs)) => bail!("eggs cannot be fought"),
            (Act::Kill | Act::Special, _) => Ok(()),
            (Act::Lure, None) => Ok(()),
            (Act::Lure, Some(kind)) if kind.is_boss() => Ok(()),
            (Act::Lure, Some(kind)) => bail!("a {kind:?} is not lured"),
            (Act::Hold | Act::Paint, _) => bail!("it takes a place"),
        }
    }
}

/// An order as the file has it
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Order {
    /// [`VERSION`]
    v: u8,
    /// When it was given, ms since 1970: a later order has a higher one, and
    /// a bot just started can tell an old one
    id: String,
    /// The sentence; empty for a table set by hand
    said: String,
    #[serde(flatten)]
    asked: Asked,
}

/// What became of a sentence
#[derive(Debug, PartialEq)]
pub enum Heard {
    /// Sent to the bot
    Sent {
        order: Order,
        /// Who understood it: `words` (the grammar) or `model`; `hand` for
        /// a table set by hand
        by: &'static str,
    },
    /// Nothing sent: the pieces the grammar did not understand, what the
    /// model says of them, and whether it was asked and gave no answer
    Unclear {
        left: Vec<String>,
        why: Option<String>,
        silent: bool,
    },
    /// Another sentence came while the model read this one
    Overtaken,
}

/// The way of orders to the bot
pub struct Orders {
    file: PathBuf,
    /// Reads what the grammar does not; none without an API key
    reader: Option<Box<dyn model::Reader>>,
    /// Sentences so far: only the newest may write
    count: AtomicU64,
    writing: Mutex<()>,
}

impl Orders {
    /// Orders written to `file`, what the grammar does not understand read by
    /// `reader`
    pub fn new(file: PathBuf, reader: Option<Box<dyn model::Reader>>) -> Arc<Self> {
        Arc::new(Self {
            file,
            reader,
            count: AtomicU64::new(0),
            writing: Mutex::new(()),
        })
    }

    /// A person's hand on the reward table: how many times its usual price
    /// each row counts, for so many seconds or until the next order. It takes
    /// the place of the order there was; every row as usual ends it
    pub fn set(&self, mut table: Table, seconds: Option<u32>) -> Result<Heard> {
        table.retain(|_, x| *x != 1.0);
        let asked = if table.is_empty() {
            Asked {
                cancel: true,
                ..Asked::default()
            }
        } else {
            Asked::new(Vec::new(), table, Others::Usual, seconds)
        };
        asked.check()?;
        let turn = self.count.fetch_add(1, Ordering::SeqCst) + 1;
        self.send(turn, "", asked, "hand")
    }

    /// Writes an order, unless a later one came first
    fn send(&self, turn: u64, said: &str, asked: Asked, by: &'static str) -> Result<Heard> {
        let _writing = self.writing.lock().unwrap_or_else(PoisonError::into_inner);
        if self.count.load(Ordering::SeqCst) != turn {
            return Ok(Heard::Overtaken);
        }
        let order = Order {
            v: VERSION,
            id: now_ms().to_string(),
            said: said.into(),
            asked,
        };
        write_whole(&self.file, &serde_json::to_vec(&order)?)
            .with_context(|| format!("writing {}", self.file.display()))?;
        Ok(Heard::Sent { order, by })
    }

    /// Reads a sentence and, when it is understood whole, sends the order.
    /// Blocks for as long as the model takes ([`model::PATIENCE`])
    pub fn say(&self, said: &str) -> Result<Heard> {
        let said = said.trim();
        ensure!(!said.is_empty(), "nothing was said");
        ensure!(
            said.chars().count() <= LONGEST,
            "more than {LONGEST} characters"
        );
        let turn = self.count.fetch_add(1, Ordering::SeqCst) + 1;
        let read = grammar::read(said);
        let (asked, by) = match (read, &self.reader) {
            (Ok(asked), _) => (asked, "words"),
            (Err(left), None) => {
                return Ok(Heard::Unclear {
                    left,
                    why: None,
                    silent: false,
                });
            }
            (Err(left), Some(reader)) => match reader.read(said) {
                Ok(model::Read::Asked(asked)) => (asked, "model"),
                Ok(model::Read::Unclear(why)) => {
                    return Ok(Heard::Unclear {
                        left,
                        why,
                        silent: false,
                    });
                }
                Err(e) => {
                    log::warn!("The model did not read the order: {e:#}");
                    return Ok(Heard::Unclear {
                        left,
                        why: None,
                        silent: true,
                    });
                }
            },
        };
        self.send(turn, said, asked, by)
    }

    /// The order in the file (null without one) and the bot's answers to it,
    /// oldest first, with the time now by the clock its `id` is from, and
    /// what each row of the bot's table is worth as usual, when it told
    /// (`pay` in the last answer that has it)
    pub fn state(&self) -> Value {
        let order: Value = std::fs::read(&self.file)
            .ok()
            .and_then(|text| serde_json::from_slice(&text).ok())
            .unwrap_or_default();
        let mut answers = answers(&self.said_file());
        let pay = answers.iter().rev().find_map(|a| a.get("pay").cloned());
        answers.retain(|answer| order["id"].is_string() && answer["id"] == order["id"]);
        json!({ "order": order, "answers": answers, "pay": pay, "now_ms": now_ms() })
    }

    /// The bot's answers: the orders' file with `.said` at its end
    fn said_file(&self) -> PathBuf {
        let mut name = self.file.clone().into_os_string();
        name.push(".said");
        name.into()
    }
}

/// Milliseconds since 1970
fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_millis() as u64)
}

/// A file as a whole: its reader sees the one before or this one
fn write_whole(file: &Path, text: &[u8]) -> Result<()> {
    let mut beside = file.as_os_str().to_os_string();
    beside.push(".new");
    std::fs::write(&beside, text)?;
    std::fs::rename(&beside, file)?;
    Ok(())
}

/// The bot's answers in `file`, from its end's [`ANSWERS_TAIL`]; a line half
/// written is left out
fn answers(file: &Path) -> Vec<Value> {
    let tail = || -> std::io::Result<Vec<u8>> {
        let mut file = File::open(file)?;
        let length = file.metadata()?.len();
        file.seek(SeekFrom::Start(length.saturating_sub(ANSWERS_TAIL)))?;
        let mut text = Vec::new();
        file.take(ANSWERS_TAIL).read_to_end(&mut text)?;
        Ok(text)
    };
    tail()
        .unwrap_or_default()
        .split(|&b| b == b'\n')
        .filter_map(|line| serde_json::from_slice::<Value>(line).ok())
        .collect()
}

#[cfg(test)]
mod tests;
