//! The orders players say most, read without a network
//!
//! A sentence is cut into the words of `words.toml` (the longest that fits),
//! the words into clauses, about one verb each, and every clause into steps
//! or a mood. It is read whole or not at all: whatever has no meaning here
//! comes back as the pieces that were not understood, so that nobody's order
//! goes out half.

use super::{Act, Asked, How, Kind, Others, Row, Spot, Step, Table, What};
use alloc::collections::BTreeMap;
use serde::Deserialize;
use std::sync::LazyLock;

/// The rows of the table that are about eggs, fights and staying alive
const EGGS: &[Row] = &[Row::Egg, Row::Held, Row::Lying];
const FIGHTS: &[Row] = &[Row::Close, Row::Kill, Row::Hurt];
const LIFE: &[Row] = &[Row::Hp, Row::Death];
/// How many times their price more, less, and life first, are
const MORE: f64 = 2.0;
const LESS: f64 = 0.5;
const LIFE_FIRST: f64 = 3.0;
/// How long a wave is, seconds
const WAVE_SECONDS: u32 = 100;
/// "Two fish sticks" are two steps; more than this is no number of things
const MOST_OF_ONE: u32 = 4;

/// The verbs of `words.toml`
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Deserialize)]
#[serde(rename_all = "lowercase")]
enum Verb {
    Kill,
    Lure,
    Bring,
    Throw,
    Carry,
    Leave,
    Hold,
    Paint,
    Special,
    Avoid,
}

impl Verb {
    /// It is about golden eggs
    fn moves_eggs(self) -> bool {
        matches!(self, Verb::Bring | Verb::Throw | Verb::Carry)
    }
}

/// The small words of `words.toml`
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Deserialize)]
#[serde(rename_all = "lowercase")]
enum Small {
    Boss,
    It,
    Rest,
    All,
    Each,
    Not,
    More,
    Less,
    Only,
    Next,
    With,
    And,
    Comma,
    Take,
    Go,
    Back,
    Second,
    Wave,
    Cancel,
    Filler,
}

/// `words.toml`
#[derive(Deserialize)]
struct Words {
    kind: BTreeMap<Kind, Vec<String>>,
    verb: BTreeMap<Verb, Vec<String>>,
    spot: BTreeMap<Spot, Vec<String>>,
    how: BTreeMap<How, Vec<String>>,
    word: BTreeMap<Small, Vec<String>>,
    number: BTreeMap<String, u32>,
    mood: Vec<Mood>,
}

/// Words for how to play on the whole
#[derive(Deserialize)]
struct Mood {
    table: Table,
    words: Vec<String>,
}

/// What a word means
#[derive(Clone, Copy, Debug, PartialEq)]
enum Means {
    Kind(Kind),
    Verb(Verb),
    Spot(Spot),
    How(How),
    Small(Small),
    Number(u32),
    Mood(&'static Table),
    /// Nothing we know
    Unknown,
}

/// A word of the sentence
#[derive(Clone, Debug, PartialEq)]
struct Token {
    means: Means,
    text: String,
}

/// `words.toml`, read once
static WORDS: LazyLock<Words> =
    LazyLock::new(|| toml::from_str(include_str!("words.toml")).expect("words.toml reads"));

/// Every word with its meaning, by its first character, the longest first
static LEXICON: LazyLock<BTreeMap<char, Vec<(&'static str, Means)>>> = LazyLock::new(|| {
    let words = &*WORDS;
    let mut all: Vec<(&'static str, Means)> = Vec::new();
    fn add<K: Copy>(
        all: &mut Vec<(&'static str, Means)>,
        lists: &'static BTreeMap<K, Vec<String>>,
        means: fn(K) -> Means,
    ) {
        for (&key, list) in lists {
            all.extend(list.iter().map(|word| (word.as_str(), means(key))));
        }
    }
    add(&mut all, &words.kind, Means::Kind);
    add(&mut all, &words.verb, Means::Verb);
    add(&mut all, &words.spot, Means::Spot);
    add(&mut all, &words.how, Means::How);
    add(&mut all, &words.word, Means::Small);
    for (word, &n) in &words.number {
        all.push((word, Means::Number(n)));
    }
    for mood in &words.mood {
        all.extend(
            mood.words
                .iter()
                .map(|w| (w.as_str(), Means::Mood(&mood.table))),
        );
    }
    let mut lexicon: BTreeMap<char, Vec<_>> = BTreeMap::new();
    for (word, means) in all {
        let first = word.chars().next().expect("no empty word");
        lexicon.entry(first).or_default().push((word, means));
    }
    for list in lexicon.values_mut() {
        list.sort_by_key(|(word, _)| core::cmp::Reverse(word.len()));
    }
    lexicon
});

/// What players call each kind, for the model: our words for it, the
/// official Chinese name first
pub fn names() -> impl Iterator<Item = (Kind, &'static [String])> {
    WORDS
        .kind
        .iter()
        .map(|(&kind, words)| (kind, words.as_slice()))
}

/// How much of `text` the word `word` takes at its start: an English word
/// ends at a word's end, with or without an "s"
fn fits(text: &str, word: &str) -> Option<usize> {
    let rest = text.strip_prefix(word)?;
    if !word.ends_with(|c: char| c.is_ascii_alphanumeric()) {
        return Some(word.len());
    }
    let ends = |rest: &str| !rest.starts_with(|c: char| c.is_ascii_alphanumeric());
    if ends(rest) || !word.is_ascii() {
        return Some(word.len());
    }
    rest.strip_prefix('s')
        .is_some_and(ends)
        .then_some(word.len() + 1)
}

/// The words of a sentence; characters that begin none are kept together
fn cut(said: &str) -> Vec<Token> {
    let said = said.to_lowercase().replace('\u{2019}', "'");
    let mut tokens: Vec<Token> = Vec::new();
    let mut rest = said.as_str();
    while let Some(first) = rest.chars().next() {
        let after_number = matches!(
            tokens.last(),
            Some(Token {
                means: Means::Number(_),
                ..
            })
        );
        let digits = rest.len() - rest.trim_start_matches(|c: char| c.is_ascii_digit()).len();
        let word = LEXICON
            .get(&first)
            .into_iter()
            .flatten()
            .filter_map(|&(word, means)| Some((fits(rest, word)?, means)))
            // After a number the second is one, not the verb of the same sign
            .max_by_key(|&(length, means)| {
                (
                    length,
                    after_number == (means == Means::Small(Small::Second)),
                )
            });
        let (length, means) = match word {
            // The sign for "only" also counts animals
            Some((length, Means::Small(Small::Only))) if after_number => {
                (length, Means::Small(Small::Filler))
            }
            Some(word) => word,
            None if digits > 0 => (
                digits,
                rest[..digits].parse().map_or(Means::Unknown, Means::Number),
            ),
            None if first.is_ascii_alphabetic() => (
                rest.find(|c: char| !c.is_ascii_alphanumeric())
                    .unwrap_or(rest.len()),
                Means::Unknown,
            ),
            None => (first.len_utf8(), Means::Unknown),
        };
        let text = &rest[..length];
        match tokens.last_mut() {
            Some(last) if last.means == Means::Unknown && means == Means::Unknown => {
                last.text.push_str(text);
            }
            _ => tokens.push(Token {
                means,
                text: text.into(),
            }),
        }
        rest = &rest[length..];
    }
    tokens.retain(|t| t.means != Means::Small(Small::Filler));
    tokens
}

/// Who a clause is about
#[derive(Clone, Copy, Debug, PartialEq)]
enum Who {
    Kind(Kind),
    /// Any boss
    Boss,
    /// The one spoken of
    It,
    /// Everybody else
    Rest,
}

/// One thing a clause is about
#[derive(Clone, Copy, Debug, PartialEq)]
struct Object {
    who: Who,
    which: Option<Spot>,
    count: Option<u32>,
}

/// How much of something is wanted
#[derive(Clone, Copy, Debug, PartialEq)]
enum Amount {
    More,
    Less,
}

/// A piece of the sentence with one verb at most
#[derive(Clone, Debug, Default)]
struct Clause {
    text: String,
    verb: Option<Verb>,
    not: bool,
    amount: Option<Amount>,
    objects: Vec<Object>,
    /// An object came before the verb
    turned: bool,
    /// Which one, said before the object it belongs to, and how many
    spot: Option<Spot>,
    count: Option<u32>,
    /// A place after the objects, or without any
    place: Option<Spot>,
    each: bool,
    how: Vec<How>,
    back: bool,
    with: bool,
    /// The last word parted two objects
    and: bool,
}

/// Of two words for which one, the one that says more: "that one on the
/// left" is the left one
fn sharper(a: Option<Spot>, b: Spot) -> Spot {
    let rank = |spot| match spot {
        Spot::Aim => 0,
        Spot::Nearest => 1,
        _ => 2,
    };
    match a {
        Some(a) if rank(a) >= rank(b) => a,
        _ => b,
    }
}

impl Clause {
    /// Nothing is in it yet but how it is tied to the one before
    fn is_empty(&self) -> bool {
        self.text.is_empty()
    }

    /// Something is still open: the verb has nobody
    fn wants_object(&self) -> bool {
        self.objects.is_empty() && self.place.is_none() && self.spot.is_none()
    }

    /// It names everybody the other clause does
    fn names(&self, other: &Clause) -> bool {
        let who = |clause: &Clause, who| clause.objects.iter().any(|o| o.who == who);
        other.objects.iter().all(|o| who(self, o.who))
    }

    fn object(&mut self, who: Who) {
        self.objects.push(Object {
            who,
            which: self.spot.take(),
            count: self.count.take(),
        });
        self.turned |= self.verb.is_none();
        self.and = false;
    }
}

/// The clauses of a sentence, with what stands for the whole of it
#[derive(Default)]
struct Sentence {
    clauses: Vec<Clause>,
    table: Table,
    only: bool,
    seconds: Option<u32>,
    cancel: bool,
    left: Vec<String>,
}

/// Whether a verb goes on with the clause's own, both about the same:
/// "lure it here and hit it", "pick it up and throw it"
fn goes_on(before: Verb, verb: Verb) -> bool {
    before == verb
        || (before == Verb::Lure && verb == Verb::Kill)
        || (before.moves_eggs() && verb.moves_eggs())
        || (before == Verb::Lure && verb.moves_eggs())
}

/// Cuts the words into clauses
fn clauses(tokens: &[Token]) -> Sentence {
    let mut out = Sentence::default();
    let mut now = Clause::default();
    /// Ends the clause, when there is something in it
    fn end(out: &mut Sentence, now: &mut Clause) {
        if !now.is_empty() {
            out.clauses.push(core::mem::take(now));
        }
    }
    for (i, token) in tokens.iter().enumerate() {
        let next = tokens[i + 1..].iter().map(|t| t.means).find(|m| {
            !matches!(
                m,
                Means::Small(Small::Go | Small::Each | Small::Back) | Means::How(_)
            )
        });
        // The next words are about somebody new
        let names_new = {
            let mut after = tokens[i + 1..].iter().map(|t| t.means).skip_while(|m| {
                matches!(
                    m,
                    Means::Spot(_)
                        | Means::Number(_)
                        | Means::Small(Small::Go | Small::All | Small::Back | Small::Take)
                )
            });
            matches!(
                after.next(),
                Some(Means::Kind(_) | Means::Small(Small::Boss | Small::Rest))
            )
        };
        match token.means {
            Means::Unknown => {
                out.left.push(token.text.trim().into());
                continue;
            }
            Means::Small(Small::Comma | Small::Next) => {
                end(&mut out, &mut now);
                continue;
            }
            Means::Small(Small::With) => {
                end(&mut out, &mut now);
                now.with = true;
                continue;
            }
            Means::Small(Small::And) => {
                if matches!(
                    next,
                    Some(
                        Means::Verb(_)
                            | Means::Mood(_)
                            | Means::Small(
                                Small::Not | Small::Take | Small::More | Small::Less | Small::Only
                            )
                    )
                ) {
                    end(&mut out, &mut now);
                } else {
                    now.and = true;
                }
                continue;
            }
            Means::Small(Small::Cancel) => {
                out.cancel = true;
                continue;
            }
            Means::Small(Small::Only) => {
                out.only = true;
                continue;
            }
            Means::Small(Small::Wave) => {
                out.seconds = Some(WAVE_SECONDS);
                continue;
            }
            Means::Mood(table) => {
                out.table.extend(table);
                continue;
            }
            Means::Small(Small::Second) => {
                match now.count.take() {
                    Some(n) => out.seconds = Some(n),
                    None => out.left.push(token.text.clone()),
                }
                continue;
            }
            Means::Small(Small::Take | Small::Not | Small::More | Small::Less)
                if now.verb.is_some() =>
            {
                end(&mut out, &mut now);
            }
            Means::Verb(verb) => {
                if now.verb == Some(Verb::Leave) && now.wants_object() {
                    // "Leave the fighting" is not to fight
                    now.not = !now.not;
                    now.verb = Some(verb);
                    now.text.push_str(&token.text);
                    continue;
                }
                if let Some(before) = now.verb {
                    if goes_on(before, verb) && (now.wants_object() || !names_new) {
                        // The way it is done is the later word's
                        if before.moves_eggs() && verb != Verb::Bring {
                            now.verb = Some(verb);
                        }
                        now.text.push_str(&token.text);
                        continue;
                    }
                    end(&mut out, &mut now);
                }
            }
            Means::Kind(_) | Means::Small(Small::Boss | Small::Rest)
                if now.verb.is_some() && now.turned && !now.and =>
            {
                let (spot, count) = (now.spot.take(), now.count.take());
                end(&mut out, &mut now);
                (now.spot, now.count) = (spot, count);
            }
            Means::Small(Small::Rest) if now.verb.is_some() && !now.objects.is_empty() => {
                end(&mut out, &mut now);
            }
            Means::Small(Small::Back)
                if !now.objects.is_empty()
                    && matches!(now.verb, Some(Verb::Kill | Verb::Leave | Verb::Special)) =>
            {
                end(&mut out, &mut now);
            }
            _ => {}
        }
        now.text.push_str(&token.text);
        match token.means {
            Means::Verb(verb) => now.verb = Some(verb),
            Means::Kind(kind) => now.object(Who::Kind(kind)),
            Means::Small(Small::Boss) => now.object(Who::Boss),
            Means::Small(Small::It) => now.object(Who::It),
            Means::Small(Small::Rest) => now.object(Who::Rest),
            Means::Spot(spot) => {
                let ahead = names_new
                    || matches!(next, Some(Means::Small(Small::It)))
                    || matches!(next, Some(Means::Spot(_)));
                if ahead {
                    now.spot = Some(sharper(now.spot, spot));
                } else if now.and && now.place.is_some() {
                    // Two of somebody, by their places alone
                    out.left.push(token.text.clone());
                } else {
                    let said = now.spot.take().or(now.place);
                    now.place = Some(sharper(said, spot));
                }
            }
            Means::Number(n) => now.count = Some(n),
            Means::How(how) => now.how.push(how),
            Means::Small(Small::All) => {
                if names_new {
                    now.spot = Some(Spot::All);
                } else {
                    now.each = true;
                }
            }
            Means::Small(Small::Each) => now.each = true,
            Means::Small(Small::Not) => now.not = true,
            Means::Small(Small::More) => now.amount = Some(Amount::More),
            Means::Small(Small::Less) => now.amount = Some(Amount::Less),
            Means::Small(Small::Back) => now.back = true,
            _ => {}
        }
    }
    end(&mut out, &mut now);
    out
}

/// The steps and prices the clauses add up to
#[derive(Default)]
struct Builder {
    steps: Vec<Step>,
    table: Table,
    others: Others,
    /// Ways said before the step they belong to
    how: Vec<How>,
    left: Vec<String>,
}

impl Builder {
    /// Every one of these rows counts so many times its price
    fn price(&mut self, rows: &[Row], times: f64) {
        self.table.extend(rows.iter().map(|&row| (row, times)));
    }

    /// A step the way the clause says
    fn step(&mut self, act: Act, what: Option<What>, clause: &Clause) -> &mut Step {
        let mut how = core::mem::take(&mut self.how);
        how.extend(&clause.how);
        how.dedup();
        self.steps.push(Step {
            act,
            what,
            how,
            with: clause.with && !self.steps.is_empty(),
            worth: None,
            r: None,
        });
        self.steps.last_mut().expect("just pushed")
    }

    /// The last step that leaves eggs, by its name in the order
    fn killed(&self, kind: Option<Kind>) -> Option<String> {
        self.steps
            .iter()
            .rposition(|step| {
                matches!(step.act, Act::Kill | Act::Lure)
                    && (kind.is_none() || step.what.as_ref().is_some_and(|w| w.kind == kind))
            })
            .map(|i| format!("step{}", i + 1))
    }

    /// A step for each of the clause's objects; false when one of them has
    /// no meaning for the act
    fn each(&mut self, act: Act, clause: &Clause) -> bool {
        let mut objects = clause.objects.clone();
        if objects.is_empty() {
            // "Hit the one on the left", "take them all out"
            let which = match (clause.place, clause.each) {
                (Some(place), _) if Spot::WHICH.contains(&place) => Some(place),
                (None, true) => Some(Spot::All),
                _ => return false,
            };
            objects.push(Object {
                who: Who::Boss,
                which,
                count: clause.count,
            });
        }
        let alone = objects.len() == 1;
        for object in objects {
            let kind = match object.who {
                Who::Kind(kind) => Some(kind),
                Who::Boss | Who::It => None,
                Who::Rest => return false,
            };
            let trailing = clause
                .place
                .filter(|place| act != Act::Lure && Spot::WHICH.contains(place));
            // A place that is none of them has no meaning here, but for the
            // basket, where a boss is lured to anyway
            if trailing.is_none()
                && clause
                    .place
                    .is_some_and(|p| !(act == Act::Lure && matches!(p, Spot::Basket | Spot::Aim)))
            {
                return false;
            }
            let which = match (object.which, trailing) {
                (Some(which), Some(place)) => Some(sharper(Some(which), place)),
                (which, place) => which.or(place),
            };
            let which = which.unwrap_or(match object.who {
                Who::It => Spot::Aim,
                _ if clause.each && alone && object.count.is_none() => Spot::All,
                _ if act == Act::Leave || kind == Some(Kind::Lessers) => Spot::All,
                _ => Spot::Nearest,
            });
            let count = object.count.unwrap_or(1);
            if !(1..=MOST_OF_ONE).contains(&count) {
                return false;
            }
            for _ in 0..count {
                let what = What {
                    kind,
                    which: Some(which),
                    ..What::default()
                };
                self.step(act, Some(what), clause);
            }
        }
        true
    }

    /// Eggs to the basket
    fn bring(&mut self, way: Option<How>, clause: &Clause) -> bool {
        // "Bring that egg, and throw it": the way of the step before
        if clause.objects.iter().all(|o| o.who == Who::It)
            && matches!(clause.place, None | Some(Spot::Basket))
            && clause.count.is_none()
            && let Some(before) = self.steps.last_mut().filter(|s| s.act == Act::Bring)
        {
            for how in way.iter().chain(&clause.how) {
                if !before.how.contains(how) {
                    before.how.push(*how);
                }
            }
            return true;
        }
        let eggs = clause
            .objects
            .iter()
            .find(|o| o.who == Who::Kind(Kind::Eggs));
        let owner = clause.objects.iter().find(|o| match o.who {
            Who::Kind(kind) => kind.is_boss(),
            Who::It | Who::Boss => true,
            Who::Rest => false,
        });
        let strange = clause.objects.iter().any(|o| {
            o.who == Who::Rest || matches!(o.who, Who::Kind(k) if !k.is_boss() && k != Kind::Eggs)
        });
        // "Pick up the stinger" is nothing, "pick up the stinger's eggs" is
        if strange || (eggs.is_none() && owner.is_some_and(|o| o.who != Who::It)) {
            return false;
        }
        let which = eggs.and_then(|o| o.which).or(clause
            .place
            .filter(|&p| p != Spot::Basket && Spot::WHICH.contains(&p)));
        let which = match which {
            None if clause.each => Some(Spot::All),
            which => which,
        };
        let count = eggs.and_then(|o| o.count).or(clause.count);
        if count.is_some_and(|n| !(1..=MOST_OF_ONE).contains(&n)) {
            return false;
        }
        let mut what = What {
            kind: Some(Kind::Eggs),
            which: Some(which.unwrap_or(Spot::Nearest)),
            ..What::default()
        };
        match owner.map(|o| o.who) {
            Some(Who::Kind(kind)) => {
                // Its eggs are there once it is dead
                let of = self.killed(Some(kind)).or_else(|| {
                    let kill = Clause {
                        objects: owner.copied().into_iter().collect(),
                        ..clause.clone()
                    };
                    self.each(
                        Act::Kill,
                        &Clause {
                            place: None,
                            ..kill
                        },
                    );
                    self.killed(Some(kind))
                });
                what = What {
                    eggs_of: of,
                    ..What::default()
                };
            }
            _ if which.is_none() && count.is_none() => {
                if let Some(of) = self.killed(None) {
                    what = What {
                        eggs_of: Some(of),
                        ..What::default()
                    };
                }
            }
            _ => {}
        }
        for _ in 0..count.unwrap_or(1) {
            let step = self.step(Act::Bring, Some(what.clone()), clause);
            step.how.extend(way);
        }
        true
    }

    /// A place to stay at
    fn hold(&mut self, place: Spot, clause: &Clause) -> bool {
        if !Spot::PLACES.contains(&place) {
            return false;
        }
        let what = What {
            place: Some(place),
            ..What::default()
        };
        self.step(Act::Hold, Some(what), clause);
        true
    }

    /// "More of this, less of that": prices, or for one kind a step
    fn amount(&mut self, amount: Amount, clause: &Clause) -> bool {
        let more = amount == Amount::More;
        let kind = clause.objects.first().map(|o| o.who);
        let times = if more { MORE } else { LESS };
        match (clause.verb, kind) {
            (
                Some(Verb::Bring | Verb::Throw | Verb::Carry | Verb::Lure) | None,
                Some(Who::Kind(Kind::Eggs)),
            )
            | (Some(Verb::Bring | Verb::Throw | Verb::Carry), None) => self.price(EGGS, times),
            (Some(Verb::Kill), None | Some(Who::Boss)) | (None, Some(Who::Boss)) => {
                self.price(FIGHTS, times);
            }
            (Some(Verb::Kill) | None, Some(Who::Kind(_))) => {
                let all = Clause {
                    each: true,
                    ..clause.clone()
                };
                return self.each(if more { Act::Kill } else { Act::Leave }, &all);
            }
            _ => return false,
        }
        true
    }

    /// What a clause asks for; false when it has no meaning here
    fn clause(&mut self, clause: &Clause) -> bool {
        if clause.count.is_some() && !clause.objects.is_empty() {
            return false;
        }
        if let Some(amount) = clause.amount {
            return !clause.not && self.amount(amount, clause);
        }
        let about = clause.objects.first().map(|o| o.who);
        let Some(verb) = clause.verb else {
            // "To the basket", "come back", or only the way it is done
            if clause.not || !clause.objects.is_empty() {
                return false;
            }
            return match clause.place {
                Some(place) if !matches!(place, Spot::Nearest | Spot::Far) => {
                    self.hold(place, clause)
                }
                Some(_) => false,
                None if clause.back => self.hold(Spot::Basket, clause),
                None => {
                    self.how.extend(&clause.how);
                    true
                }
            };
        };
        if about == Some(Who::Rest) {
            let leaves = (verb == Verb::Leave) != clause.not;
            if leaves {
                self.others = Others::None;
            }
            return leaves;
        }
        match (verb, clause.not) {
            (Verb::Throw, true) => self.bring(Some(How::Carry), clause),
            (Verb::Carry, true) => self.bring(Some(How::Throw), clause),
            (Verb::Kill, true) if clause.wants_object() => {
                self.price(FIGHTS, LESS);
                true
            }
            (Verb::Kill | Verb::Lure, true) => self.each(Act::Leave, clause),
            (Verb::Bring, true)
                if clause.objects.is_empty() || about == Some(Who::Kind(Kind::Eggs)) =>
            {
                let what = What {
                    kind: Some(Kind::Eggs),
                    which: Some(Spot::All),
                    ..What::default()
                };
                self.step(Act::Leave, Some(what), clause);
                true
            }
            (Verb::Leave, true) => self.each(Act::Kill, clause),
            (_, true) => false,
            (Verb::Kill, _) if about == Some(Who::Kind(Kind::Eggs)) => false,
            (Verb::Kill, _) => {
                let lured = self.steps.last().is_some_and(|s| s.act == Act::Lure);
                // To lure one is to kill it at the basket
                if lured && (clause.wants_object() || about == Some(Who::It)) {
                    return true;
                }
                self.each(Act::Kill, clause)
            }
            (Verb::Lure, _) if about == Some(Who::Kind(Kind::Eggs)) => self.bring(None, clause),
            (Verb::Lure, _) => {
                let lured = |o: &Object| match o.who {
                    Who::Kind(kind) => kind.is_boss(),
                    who => who != Who::Rest,
                };
                clause.objects.iter().all(lured) && self.each(Act::Lure, clause)
            }
            (Verb::Bring, _) => self.bring(None, clause),
            (Verb::Throw, _) => self.bring(Some(How::Throw), clause),
            (Verb::Carry, _) => self.bring(Some(How::Carry), clause),
            (Verb::Leave, _) => self.each(Act::Leave, clause),
            (Verb::Avoid, _) => {
                self.price(LIFE, LIFE_FIRST);
                clause.wants_object() || self.each(Act::Leave, clause)
            }
            (Verb::Hold, _) => {
                clause.objects.is_empty()
                    && self.hold(
                        clause.place.unwrap_or(if clause.back {
                            Spot::Basket
                        } else {
                            Spot::Here
                        }),
                        clause,
                    )
            }
            (Verb::Paint, _) => {
                let place = clause.place.unwrap_or(Spot::Here);
                let known = clause.objects.is_empty() && Spot::PLACES.contains(&place);
                if known {
                    let what = What {
                        place: Some(place),
                        ..What::default()
                    };
                    self.step(Act::Paint, Some(what), clause);
                }
                known
            }
            (Verb::Special, _) if clause.wants_object() => {
                self.step(Act::Special, None, clause);
                true
            }
            (Verb::Special, _) => {
                about != Some(Who::Kind(Kind::Eggs)) && self.each(Act::Special, clause)
            }
        }
    }
}

/// What a sentence asks for, or the pieces of it that were not understood
pub fn read(said: &str) -> Result<Asked, Vec<String>> {
    let Sentence {
        mut clauses,
        table,
        only,
        seconds,
        cancel,
        left,
    } = clauses(&cut(said));
    let mut out = Builder {
        table,
        left,
        ..Builder::default()
    };
    // Whoever a clause names without a verb goes with the next clause's, when
    // that has nobody, else with the verb of the clause before
    for i in 0..clauses.len() {
        let bare = clauses[i].verb.is_none()
            && clauses[i].amount.is_none()
            && !clauses[i].objects.is_empty();
        if !bare {
            continue;
        }
        let next = clauses.get(i + 1).filter(|next| next.verb.is_some());
        // "That one, get it": it is who was just named
        let takes = next.is_some_and(|next| {
            next.wants_object() || matches!(next.objects[..], [Object { who: Who::It, .. }])
        });
        let again = next.is_some_and(|next| next.names(&clauses[i]));
        if again {
            // "A snatcher! Get the snatcher"
            clauses[i] = Clause::default();
        } else if takes {
            let bare = clauses[i].clone();
            let next = &mut clauses[i + 1];
            next.objects = bare.objects;
            next.place = bare.place;
            next.each |= bare.each;
            next.text.insert_str(0, &bare.text);
            clauses[i] = Clause::default();
        } else if i > 0 && clauses[i - 1].amount.is_none() {
            (clauses[i].verb, clauses[i].not) = (clauses[i - 1].verb, clauses[i - 1].not);
        }
    }
    for clause in clauses.iter().filter(|clause| !clause.is_empty()) {
        if !out.clause(clause) {
            out.left.push(clause.text.clone());
        }
    }
    if only && out.others == Others::Usual {
        out.others = Others::Less;
    }
    let mut asked = Asked::new(out.steps, out.table, out.others, seconds);
    if asked.is_nothing() {
        asked.cancel = cancel;
        if !cancel && out.left.is_empty() {
            out.left.push(said.trim().into());
        }
    }
    if out.left.is_empty() && asked.check().is_err() {
        out.left.push(said.trim().into());
    }
    if out.left.is_empty() {
        Ok(asked)
    } else {
        Err(out.left)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A word has one meaning, or the first would silently win; the one sign
    /// that is a verb and the second is told apart by the number before it
    #[test]
    fn a_word_is_listed_once() {
        let mut twice: Vec<_> = LEXICON
            .values()
            .flat_map(|list| {
                list.iter().enumerate().filter_map(|(i, (word, means))| {
                    let again = list[..i].iter().any(|(w, _)| w == word);
                    (again
                        && *means != Means::Small(Small::Second)
                        && *means != Means::Verb(Verb::Kill))
                    .then_some(*word)
                })
            })
            .collect();
        twice.dedup();
        assert_eq!(twice, Vec::<&str>::new());
    }
}
