//! What Cuttlefish sees before he answers about a moment of a video.
//!
//! A chat message about a moment or a range of a video (the frames
//! [`crate::sampling`] picks) is answered in two steps. First the scene call
//! ([`see`]): the frames and the hints the lab has for them go to the model
//! in a structured-output call whose answer is the [`Scene`], what is on
//! screen written down as JSON: the HUD (wave, timer, golden eggs, each with
//! where it came from), the player, the teammates, every Salmonid (a glossary
//! id, where on screen and on the stage, what it does, how much of a threat it
//! is, the frames it is on), the terrain that matters, the golden eggs lying
//! around, and what the model could not make out. Then the answer gets the
//! same frames with the scene in a `<scene>` block ([`block`]) and looks up
//! what it names first ([`crate::review::chat_with_tools`]). The scene is
//! kept with the answer ([`Record`]), so a wrong answer tells whether
//! Cuttlefish did not see (the scene is wrong) or did not know (the scene is
//! right). A person corrects it on the page and asks again with it, which
//! skips the scene call; corrected scenes beside the model's are data for
//! measuring how well he sees.
//!
//! The hints, each optional, so the call works on a plain video with none:
//!
//! - the moment block ([`crate::situation::Situation::block`]): the HUD
//!   reader's wave, timer and golden eggs (`gameplay-vision`'s template
//!   matching, the wave table when the video has one), the controller input
//!   (recorded, or the IDM's estimate with
//!   [`crate::situation::IDM_RELIABILITY`]) and objects a person labelled;
//! - the boxes of the Salmon Run detector on the frames ([`Detected`],
//!   [`Detector`], [`hints_block`]): AgentZero's trained network, good at big
//!   Salmonids and weak at small ones, so they are marked as hints.
//!
//! The schema ([`schema`]) is small and stable; values the model may use
//! are listed in the constants below, and [`Scene::tidy`] reads any answer
//! (or a person's edit) into them leniently:
//!
//! ```json
//! {"summary": "The player clings to a wall while a Flipper-Flopper locks on.",
//!  "stage": "marooners-bay",
//!  "hud": {"at_s": 104.6,
//!          "wave": {"value": 1, "extra": false, "from": "hud"},
//!          "timer_s": {"value": 58, "from": "hud"},
//!          "eggs": {"delivered": 21, "quota": 28, "from": "frames"}},
//!  "player": {"weapon": "splattershot", "special": null, "form": "wall",
//!             "place": "the wall left of the basket", "carrying_egg": false},
//!  "teammates": [{"place": "at the basket", "state": "alive, shooting"}],
//!  "salmonids": [{"id": "flipper-flopper", "count": 1, "side": "right",
//!                 "distance": "near", "place": null, "doing": "targeting the player",
//!                 "threat": "high", "seen_s": [104.6, 105.0, 105.4]}],
//!  "terrain": {"walls": ["inkable wall on the left"], "basket": "behind, near",
//!              "high_ground": []},
//!  "eggs_on_ground": [{"place": "by the left wall", "count": 3}],
//!  "unsure": ["a small Salmonid far right, too small to name"]}
//! ```

use crate::glossary::{Glossary, Term};
use crate::llm::{AnsweredBy, Block, Client, Prompt};
use crate::review::{ChatRequest, VideoContext, frame_blocks, json_object};
use alloc::collections::BTreeMap;
use alloc::string::String;
use alloc::vec::Vec;
use anyhow::{Context, Result};
use gameplay_vision::labels::ObjectBox;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

/// Where a value of the HUD came from: the HUD reader's reading (a hint the
/// frames bear out), the model's own reading of the frames, or a person's
/// correction
pub const ORIGINS: [&str; 3] = ["hud", "frames", "person"];
/// The player's form: kid form, squid form out of ink (mid-jump), swimming
/// in ink, on a wall, splatted (the lifesaver ring), or not to be told
pub const FORMS: [&str; 6] = ["kid", "squid", "swimming", "wall", "splatted", "unknown"];
/// Third of the screen a Salmonid is in
pub const SIDES: [&str; 3] = ["left", "centre", "right"];
/// How far a Salmonid is from the camera
pub const DISTANCES: [&str; 3] = ["near", "mid", "far"];
/// How much of a threat a Salmonid is to the player right now
pub const THREATS: [&str; 3] = ["low", "medium", "high"];
/// Seconds outside the frames' stretch a Salmonid's `seen_s` may name
const SEEN_SLACK_S: f64 = 0.5;
/// Where Lean's name table keeps the Salmonids' names
/// ([`crate::leanny::ENEMY_NAMES`]): their terms' origins start with it
fn enemy_origin() -> String {
    alloc::format!(
        "{}#{}/",
        crate::leanny::NAMES_SOURCE,
        crate::leanny::ENEMY_NAMES
    )
}

/// The wave on the HUD
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Wave {
    /// The wave's number, 1 to 5
    pub value: u8,
    /// The extra wave, the King Salmonid's (XTRAWAVE)
    pub extra: bool,
    /// One of [`ORIGINS`]
    pub from: String,
}

/// The wave's timer on the HUD
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Timer {
    /// Seconds left in the wave
    pub value: f64,
    /// One of [`ORIGINS`]
    pub from: String,
}

/// The golden egg counter on the HUD
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Eggs {
    /// Golden eggs delivered in the wave
    pub delivered: u16,
    /// The wave's quota
    pub quota: u16,
    /// One of [`ORIGINS`]
    pub from: String,
}

/// The HUD at one frame
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Hud {
    /// The frame's time in the video: the moment asked about, for a range
    /// its last frame that shows the HUD
    pub at_s: Option<f64>,
    pub wave: Option<Wave>,
    /// Seconds left
    pub timer_s: Option<Timer>,
    pub eggs: Option<Eggs>,
}

/// The player the camera follows
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Player {
    /// The main weapon: a glossary id where the glossary has it (Lean's
    /// weapons are in it), else its name as seen
    pub weapon: Option<String>,
    /// The special, likewise
    pub special: Option<String>,
    /// One of [`FORMS`]
    pub form: String,
    /// Where on the stage
    pub place: Option<String>,
    /// Whether they carry a golden egg
    pub carrying_egg: Option<bool>,
}

/// A teammate on screen
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Teammate {
    pub place: String,
    /// Alive, splatted waiting for a rescue, carrying an egg, ...
    pub state: String,
}

/// A Salmonid on screen, or a group of lesser ones of a kind in one place
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Salmonid {
    /// Its glossary term (`flipper-flopper`), else its name as seen
    pub id: String,
    /// How many, 1 for a boss
    pub count: u32,
    /// One of [`SIDES`]
    pub side: String,
    /// One of [`DISTANCES`]
    pub distance: String,
    /// Where on the stage, when the frames show it
    pub place: Option<String>,
    /// What it does: approaching, targeting the player, diving, ...
    pub doing: String,
    /// One of [`THREATS`]
    pub threat: String,
    /// The times of the frames it is on, seconds of the video
    pub seen_s: Vec<f64>,
}

/// The terrain that matters for the moment
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Terrain {
    /// Inkable walls nearby, where
    pub walls: Vec<String>,
    /// The egg basket's direction and distance
    pub basket: Option<String>,
    /// High ground nearby, where
    pub high_ground: Vec<String>,
}

/// Golden eggs lying in one place
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct GroundEggs {
    pub place: String,
    pub count: u32,
}

/// What is on screen at a moment or over a range of a video, as the scene
/// call writes it down (see the module docs)
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Scene {
    /// What happens, in a sentence or two, without advice
    pub summary: String,
    /// The Salmon Run stage: its glossary id, else its name as seen
    pub stage: Option<String>,
    pub hud: Hud,
    pub player: Player,
    pub teammates: Vec<Teammate>,
    pub salmonids: Vec<Salmonid>,
    pub terrain: Terrain,
    pub eggs_on_ground: Vec<GroundEggs>,
    /// What could not be made out, and hints the frames did not bear out
    pub unsure: Vec<String>,
}

/// Who wrote a scene
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum By {
    /// The scene call, from the frames and the hints
    #[default]
    Model,
    /// A person who corrected an earlier scene and asked again with it
    Person,
}

/// A scene as an answer keeps it (a chat message of `review.json`): the
/// scene it was given, who wrote it, the call that wrote it, and a person's
/// correction made afterwards
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Record {
    /// The scene the answer was given
    #[serde(default)]
    pub scene: Scene,
    /// Who wrote it
    #[serde(default)]
    pub by: By,
    /// What the scene call had besides the frames ([`hints_used`]): `hud`,
    /// `input`, `labels`, `detector`
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub hints: Vec<String>,
    /// The backend, model and effort of the scene call and what it used;
    /// nothing for a person's scene
    #[serde(flatten)]
    pub call: AnsweredBy,
    /// A person's correction of `scene`, made after the answer: beside the
    /// model's scene, data for measuring how well Cuttlefish sees
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub corrected: Option<Scene>,
    /// When it was corrected, Unix ms
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub corrected_ms: Option<u64>,
}

impl Record {
    /// A person's scene, to answer with as it is (no scene call)
    pub fn given(scene: Scene) -> Self {
        Record {
            scene,
            by: By::Person,
            ..Record::default()
        }
    }
}

/// One frame's boxes of the Salmon Run detector
#[derive(Clone, Debug, PartialEq)]
pub struct Detected {
    /// The frame's time in the video, seconds
    pub t_s: f64,
    /// Its boxes, in the label format (fractions of the frame)
    pub boxes: Vec<ObjectBox>,
}

/// The detector the boxes came from, as the hint describes it
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Detector {
    /// Its checkpoint and network (`runs/detect/best, D-FINE`)
    pub name: String,
    /// mAP50 on its held-out frames, when its training says
    pub map50: Option<f64>,
    /// AP50 per class on them
    pub ap50: BTreeMap<String, f64>,
    /// Lowest score of the boxes given
    pub min_score: f64,
}

/// A string of the schema, one of `values`
fn one_of(values: &[&str]) -> Value {
    json!({"type": "string", "enum": values})
}

/// A value of the schema, or null
fn maybe(schema: Value) -> Value {
    json!({"anyOf": [schema, {"type": "null"}]})
}

/// An object of the schema: every property required, no others
fn object(properties: Value) -> Value {
    let required: Vec<String> = properties
        .as_object()
        .map(|p| p.keys().cloned().collect())
        .unwrap_or_default();
    json!({
        "type": "object",
        "properties": properties,
        "required": required,
        "additionalProperties": false
    })
}

/// The scene's JSON schema, for the structured output of the scene call:
/// every field required, nullable where a value may be unknown (see the
/// module docs). HUD values come `from` the HUD reader or the frames; a
/// person's correction may also say `person`, which the model never does.
pub fn schema() -> Value {
    let text = json!({"type": "string"});
    let texts = json!({"type": "array", "items": {"type": "string"}});
    let integer = json!({"type": "integer"});
    let number = json!({"type": "number"});
    let from = one_of(&ORIGINS[..2]);
    object(json!({
        "summary": text,
        "stage": maybe(text.clone()),
        "hud": object(json!({
            "at_s": maybe(number.clone()),
            "wave": maybe(object(json!({
                "value": integer, "extra": {"type": "boolean"}, "from": from
            }))),
            "timer_s": maybe(object(json!({"value": number, "from": from}))),
            "eggs": maybe(object(json!({
                "delivered": integer, "quota": integer, "from": from
            }))),
        })),
        "player": object(json!({
            "weapon": maybe(text.clone()),
            "special": maybe(text.clone()),
            "form": one_of(&FORMS),
            "place": maybe(text.clone()),
            "carrying_egg": maybe(json!({"type": "boolean"})),
        })),
        "teammates": {"type": "array", "items": object(json!({"place": text, "state": text}))},
        "salmonids": {"type": "array", "items": object(json!({
            "id": text,
            "count": integer,
            "side": one_of(&SIDES),
            "distance": one_of(&DISTANCES),
            "place": maybe(text.clone()),
            "doing": text,
            "threat": one_of(&THREATS),
            "seen_s": {"type": "array", "items": number},
        }))},
        "terrain": object(json!({
            "walls": texts, "basket": maybe(text.clone()), "high_ground": texts
        })),
        "eggs_on_ground": {"type": "array", "items": object(json!({
            "place": text, "count": integer
        }))},
        "unsure": texts,
    }))
}

/// The Salmonids a scene names by id: every term of the glossary with a
/// name from Lean's table of Salmonids, in the glossary's order, each once;
/// none before the Game data (Lean) import
pub fn salmonids(glossary: &Glossary) -> Vec<&Term> {
    let origin = enemy_origin();
    glossary
        .terms
        .iter()
        .filter(|t| t.from.iter().any(|f| f.starts_with(&origin)))
        .collect()
}

/// Lean's keys of a Salmonid's term, the game's own names of its kinds
/// (`SakelienStandard`), as its origins hold them
pub fn salmonid_keys(term: &Term) -> Vec<&str> {
    let origin = enemy_origin();
    term.from
        .iter()
        .filter_map(|f| f.strip_prefix(origin.as_str()))
        .collect()
}

/// The scene call's rules: what to look at, what to write, how far the
/// hints go
const PERSONA: &str = "\
You look at frames of a Splatoon 3 Salmon Run video and write down what they show, as JSON, \
before a coach answers the player's question about them with your notes and the same frames. \
You do not coach and do not answer: you report what is on screen, carefully, so that a mistake \
in seeing can be told apart from a mistake in knowing.

The frames come in time order, each after a caption with its time in the video and, for a \
question about a moment, how far it is from that moment. Look at every frame: a Salmonid may be \
on only a few of them, small or at the edge.

What to write:
- summary: what happens, in one or two sentences, without advice.
- stage: the Salmon Run stage, its id or official English name; null when you cannot tell.
- hud: the HUD at the moment asked about (for a range, at its last frame that shows the HUD), \
at_s being that frame's time: the wave (extra: true for the XTRAWAVE, the King Salmonid's), the \
timer (seconds left) and the golden eggs delivered with the quota. Each value says where it came \
from: hud when you took the HUD reader's reading and the frames agree with it, frames when you \
read it off the frames yourself. A value you cannot read is null and goes into unsure.
- player: the one the camera follows. weapon and special: ids or official English names, null \
when you cannot tell; form: kid, squid (squid form out of ink, mid-jump), swimming (in ink), wall \
(on a wall), splatted (the lifesaver ring) or unknown; place: where on the stage; carrying_egg: \
whether they carry a golden egg.
- teammates: each one you see: where, and their state (alive, splatted and waiting for a rescue, \
carrying an egg, ...).
- salmonids: every Salmonid you see, by its id from the salmonid_ids list; lesser Salmonids of one \
kind in one place are one entry with their count. side: the left, centre or right third of the \
screen; distance: near, mid or far; place: where on the stage, null when the frames do not show \
it; doing: what it does (approaching, targeting the player, diving, ...); threat: to the player \
right now, low, medium or high; seen_s: the times of the frames it is on.
- terrain: what matters for the moment: inkable walls nearby, the egg basket's direction and \
distance, high ground.
- eggs_on_ground: golden eggs lying around, where and how many.
- unsure: everything you could not make out (a Salmonid too small, blurred or hidden to name, a \
number you cannot read) and every hint the frames do not bear out. Never guess a name or a \
number: write it here instead.

Hints may come with the frames. They come from tools, not from you: check each against the \
frames. The moment block: the HUD reader's readings (the wave and timer from the video's wave \
table, the golden eggs read off the HUD's digits by template matching: right when it reads, which \
the frames confirm), the controller input (recorded from the controller, which is true, or \
estimated from the video, a rough hint), objects a person labelled on a frame (true). The \
detections: boxes of the Salmon Run detector, a network trained on a few hundred frames: good at \
big Salmonids, weak at small ones and eggs, and it misses things and mistakes others; a box tells \
you where to look, never what is there. A hint the frames do not bear out is wrong: leave it out \
and say so in unsure.";

/// The scene call's system prompt: its rules, the Salmonids' ids
/// ([`salmonids`]) and the official names of the reviewer's system prompt
/// (`names`, [`crate::review::names_block`]); the same for every call over
/// the same store, so the API caches it
pub fn system_prompt(names: &str, glossary: &Glossary) -> String {
    let mut out = String::from(PERSONA);
    let known = salmonids(glossary);
    if !known.is_empty() {
        out.push_str(
            "\n\n<salmonid_ids>\nThe ids of the Salmonids, each with its official English name: \
             write a Salmonid with its id.\n",
        );
        for t in known {
            out.push_str(&alloc::format!(
                "- {}: {}\n",
                t.id,
                t.name("en").unwrap_or(&t.id)
            ));
        }
        out.push_str("</salmonid_ids>");
    }
    if !names.is_empty() {
        out.push_str("\n\n");
        out.push_str(names.trim());
    }
    out
}

/// A detector class as the hint names it: its glossary term's id (the
/// detector writes `flipper_flopper`, the glossary `flipper-flopper`; the
/// basket is the label's "Egg Basket"), else the class in words
fn class_name(glossary: &Glossary, class: &str) -> String {
    let label = gameplay_vision::labels::STARTER_CLASSES
        .iter()
        .find(|(name, _, _)| *name == class)
        .map(|(_, label, _)| *label);
    glossary
        .lookup(&class.replace('_', "-"))
        .or_else(|| label.and_then(|l| glossary.lookup(l)))
        .map_or_else(|| class.replace('_', " "), |t| t.id.clone())
}

/// The third of the screen a box's centre is in
fn third(b: &ObjectBox) -> &'static str {
    let x = b.x + b.w / 2.0;
    if x < 1.0 / 3.0 {
        "left"
    } else if x > 2.0 / 3.0 {
        "right"
    } else {
        "centre"
    }
}

/// The `<detections>` block of the scene call: the detector, how well it
/// detects (mAP50, the AP50 of the classes it found), then each frame's
/// boxes as `name score (side, height)`; empty without detections
pub fn hints_block(v: &VideoContext, glossary: &Glossary) -> String {
    if v.detections.is_empty() {
        return String::new();
    }
    let detector = v.detector.clone().unwrap_or_default();
    let mut classes: Vec<&str> = Vec::new();
    let mut lines = String::new();
    for d in &v.detections {
        let mut boxes: Vec<&ObjectBox> = d.boxes.iter().collect();
        boxes.sort_by(|a, b| b.score.unwrap_or(0.0).total_cmp(&a.score.unwrap_or(0.0)));
        let listed: Vec<String> = boxes
            .iter()
            .map(|b| {
                if !classes.contains(&b.class.as_str()) {
                    classes.push(&b.class);
                }
                alloc::format!(
                    "{} {:.2} ({}, {:.0}% of the frame's height)",
                    class_name(glossary, &b.class),
                    b.score.unwrap_or(0.0),
                    third(b),
                    b.h * 100.0
                )
            })
            .collect();
        let listed = if listed.is_empty() {
            String::from("nothing")
        } else {
            listed.join(", ")
        };
        lines.push_str(&alloc::format!("- {:.2} s: {listed}\n", d.t_s));
    }
    let mut about = String::new();
    if let Some(map50) = detector.map50 {
        about.push_str(&alloc::format!("; mAP50 {map50:.2} on its held-out frames"));
    }
    let ap: Vec<String> = classes
        .iter()
        .filter_map(|c| {
            let ap50 = detector.ap50.get(*c)?;
            Some(alloc::format!("{} {ap50:.2}", class_name(glossary, c)))
        })
        .collect();
    if !ap.is_empty() {
        about.push_str(&alloc::format!(
            "; AP50 of the kinds below: {}",
            ap.join(", ")
        ));
    }
    let name = if detector.name.is_empty() {
        String::from("the Salmon Run detector")
    } else {
        alloc::format!("the Salmon Run detector, {}", detector.name)
    };
    alloc::format!(
        "<detections>\nBoxes of {name}{about}, scored {:.2} and up, on the frames at these times \
         (hints where to look, not facts):\n{lines}</detections>",
        detector.min_score
    )
}

/// The hints a scene call has besides the frames: `hud` (the HUD reader
/// read at the moment), `input` (controller input, recorded or estimated),
/// `labels` (objects a person labelled), `detector` (the detector's boxes)
pub fn hints_used(v: &VideoContext) -> Vec<String> {
    let mut out = Vec::new();
    if let Some(s) = &v.situation {
        if !s.hud.is_empty() {
            out.push(String::from("hud"));
        }
        if s.input.is_some() {
            out.push(String::from("input"));
        }
        if !s.labelled.is_empty() {
            out.push(String::from("labels"));
        }
    }
    if !v.detections.is_empty() {
        out.push(String::from("detector"));
    }
    out
}

/// The scene call's prompt: the frames as the answer gets them (the
/// opening, [`frame_blocks`]), then the hints (the moment block, the
/// detections) and the task, with the player's message so it knows what to
/// look at closely; the answer's shape is [`schema`]. `None` without a
/// video or frames.
pub fn prompt(system: &str, req: &ChatRequest, glossary: &Glossary) -> Option<Prompt> {
    let v = req.video.as_ref().filter(|v| !v.frames.is_empty())?;
    let mut user = Vec::new();
    if let Some(moment) = v.situation.as_ref().map(|s| s.block())
        && !moment.is_empty()
    {
        user.push(Block::Text(moment));
    }
    let detections = hints_block(v, glossary);
    if !detections.is_empty() {
        user.push(Block::Text(detections));
    }
    let about = match v.moment_s {
        Some(m) => alloc::format!("the moment at {m:.1} s"),
        None => alloc::format!("the range from {:.1} s to {:.1} s", v.start_s, v.end_s),
    };
    user.push(Block::Text(alloc::format!(
        "The player is watching {} (the frames at the start, from {:.1} s to {:.1} s) and asks \
         about {about}. Their message, so you know what to look at closely; do not answer it:\n\n\
         {}\n\nWrite down the scene of {about} as the JSON schema says.",
        v.video,
        v.start_s,
        v.end_s,
        req.message.trim()
    )));
    Some(Prompt {
        system: String::from(system),
        opening: frame_blocks(v),
        history: Vec::new(),
        user,
        schema: Some(schema()),
    })
}

/// The scene call: `prompt` ([`prompt`]) in one request of `client`
/// without tools, structured output on the API (the schema asked for in
/// words on the Claude CLI), at the scene's effort
/// ([`crate::llm::Settings::scene_effort`], [`crate::llm::SCENE_EFFORT`]:
/// at the reviewer's `max` it thought through its whole output limit on 15
/// frames and wrote nothing). The answer's text, to read with [`parse`],
/// and who wrote it with what the call used; a call that stopped short of
/// an answer fails with what it used ([`crate::llm::Spent`]).
pub fn see(client: &Client, prompt: &Prompt) -> Result<(String, AnsweredBy)> {
    let reply = client
        .send_at(&client.settings.scene_effort, prompt)
        .context("the scene call")?;
    let by = client.answered_by(&reply);
    Ok((reply.text, by))
}

/// Reads the scene call's answer: the JSON object in it ([`json_object`]),
/// tidied ([`Scene::tidy`]) with the glossary's ids and the frames' stretch
pub fn parse(text: &str, glossary: &Glossary, span: (f64, f64)) -> Result<Scene> {
    let value = json_object(text).context("the scene call's answer")?;
    let scene: Scene =
        serde_json::from_value(value).context("the scene call's answer is no scene")?;
    Ok(scene.tidy(glossary, span))
}

/// A text trimmed; `None` when empty
fn trimmed(text: Option<String>) -> Option<String> {
    text.map(|t| String::from(t.trim()))
        .filter(|t| !t.is_empty())
}

/// Texts trimmed, the empty ones and repeats left out
fn tidy_texts(texts: Vec<String>) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for t in texts {
        let t = String::from(t.trim());
        if !t.is_empty() && !out.contains(&t) {
            out.push(t);
        }
    }
    out
}

/// A name or id as a glossary term's id when the glossary knows it (by id,
/// official name or approved alias, also with `_` for `-` as the detector
/// writes them), else as written
fn resolve(glossary: &Glossary, text: &str) -> String {
    let text = text.trim();
    glossary
        .lookup(text)
        .or_else(|| glossary.lookup(&text.replace('_', "-")))
        .map_or_else(|| String::from(text), |t| t.id.clone())
}

/// Spellings people use for the closed values, and the value each stands
/// for where it is one of the field's
const SPELLINGS: [(&str, &str); 14] = [
    ("center", "centre"),
    ("middle", "centre"),
    ("middle", "mid"),
    ("medium", "mid"),
    ("close", "near"),
    ("on a wall", "wall"),
    ("on the wall", "wall"),
    ("climbing", "wall"),
    ("squid form", "squid"),
    ("kid form", "kid"),
    ("dead", "splatted"),
    ("lifesaver", "splatted"),
    ("hud reader", "hud"),
    ("model", "frames"),
];

/// One of the known `values` (or `unknown`), lowercase, with the spellings
/// people use mapped ([`SPELLINGS`]); `default` when empty, anything else
/// kept as written
fn known(text: &str, values: &[&str], default: &str) -> String {
    let t = text.trim().to_lowercase();
    if t.is_empty() {
        return String::from(default);
    }
    if values.contains(&t.as_str()) || t == "unknown" {
        return t;
    }
    SPELLINGS
        .iter()
        .find(|(spelt, value)| *spelt == t && values.contains(value))
        .map_or_else(
            || String::from(text.trim()),
            |(_, value)| String::from(*value),
        )
}

impl Scene {
    /// The scene read leniently, as the model or a person wrote it: texts
    /// trimmed and empty entries left out; ids of Salmonids, the stage,
    /// weapon and special as the glossary's (by id or any of their names);
    /// the closed values ([`FORMS`], [`SIDES`], [`DISTANCES`], [`THREATS`],
    /// [`ORIGINS`]) lowercase with common spellings mapped, others kept as
    /// written; HUD numbers out of their range (a wave past 5, a timer past
    /// 120 s, a quota of 0) dropped; counts at least 1; `seen_s` sorted,
    /// once each, within half a second of `span`, the frames' stretch
    pub fn tidy(mut self, glossary: &Glossary, (start_s, end_s): (f64, f64)) -> Self {
        let from = |f: &str| known(f, &ORIGINS, "frames");
        self.summary = String::from(self.summary.trim());
        self.stage = trimmed(self.stage).map(|s| resolve(glossary, &s));
        let hud = &mut self.hud;
        hud.at_s = hud.at_s.filter(|t| t.is_finite());
        hud.wave = hud
            .wave
            .take()
            .filter(|w| w.extra || (1..=5).contains(&w.value))
            .map(|w| Wave {
                from: from(&w.from),
                ..w
            });
        hud.timer_s = hud
            .timer_s
            .take()
            .filter(|t| t.value.is_finite() && (0.0..=120.0).contains(&t.value))
            .map(|t| Timer {
                from: from(&t.from),
                ..t
            });
        hud.eggs = hud
            .eggs
            .take()
            .filter(|e| e.quota > 0 && e.delivered <= 999 && e.quota <= 999)
            .map(|e| Eggs {
                from: from(&e.from),
                ..e
            });
        let player = &mut self.player;
        player.weapon = trimmed(player.weapon.take()).map(|w| resolve(glossary, &w));
        player.special = trimmed(player.special.take()).map(|s| resolve(glossary, &s));
        player.form = known(&player.form, &FORMS, "unknown");
        player.place = trimmed(player.place.take());
        self.teammates = core::mem::take(&mut self.teammates)
            .into_iter()
            .map(|t| Teammate {
                place: String::from(t.place.trim()),
                state: String::from(t.state.trim()),
            })
            .filter(|t| !t.place.is_empty() || !t.state.is_empty())
            .collect();
        let (lo, hi) = (start_s.min(end_s), start_s.max(end_s));
        self.salmonids = core::mem::take(&mut self.salmonids)
            .into_iter()
            .filter(|s| !s.id.trim().is_empty())
            .map(|s| {
                let mut seen: Vec<f64> = s
                    .seen_s
                    .into_iter()
                    .filter(|t| t.is_finite() && *t >= lo - SEEN_SLACK_S && *t <= hi + SEEN_SLACK_S)
                    .map(|t| (t * 100.0).round() / 100.0)
                    .collect();
                seen.sort_by(f64::total_cmp);
                seen.dedup();
                Salmonid {
                    id: resolve(glossary, &s.id),
                    count: s.count.max(1),
                    side: known(&s.side, &SIDES, "unknown"),
                    distance: known(&s.distance, &DISTANCES, "unknown"),
                    place: trimmed(s.place),
                    doing: String::from(s.doing.trim()),
                    threat: known(&s.threat, &THREATS, "unknown"),
                    seen_s: seen,
                }
            })
            .collect();
        let terrain = &mut self.terrain;
        terrain.walls = tidy_texts(core::mem::take(&mut terrain.walls));
        terrain.basket = trimmed(terrain.basket.take());
        terrain.high_ground = tidy_texts(core::mem::take(&mut terrain.high_ground));
        self.eggs_on_ground = core::mem::take(&mut self.eggs_on_ground)
            .into_iter()
            .map(|e| GroundEggs {
                place: String::from(e.place.trim()),
                count: e.count.max(1),
            })
            .collect();
        self.unsure = tidy_texts(core::mem::take(&mut self.unsure));
        self
    }

    /// The scene for a retrieval query (the one-shot path): the Salmonids
    /// by their English names with what they do, the player's form and egg,
    /// and the summary, without times
    pub fn query(&self, glossary: &Glossary) -> String {
        let english = |id: &str| {
            glossary
                .lookup(id)
                .and_then(|t| t.name("en"))
                .map_or_else(|| String::from(id), String::from)
        };
        let mut parts: Vec<String> = Vec::new();
        if !self.salmonids.is_empty() {
            let seen: Vec<String> = self
                .salmonids
                .iter()
                .map(|s| {
                    if s.doing.is_empty() {
                        english(&s.id)
                    } else {
                        alloc::format!("{} ({})", english(&s.id), s.doing)
                    }
                })
                .collect();
            parts.push(alloc::format!("on screen: {}", seen.join(", ")));
        }
        let mut player: Vec<&str> = Vec::new();
        if !matches!(self.player.form.as_str(), "" | "unknown") {
            player.push(&self.player.form);
        }
        if self.player.carrying_egg == Some(true) {
            player.push("carrying a golden egg");
        }
        if !player.is_empty() {
            parts.push(alloc::format!("the player: {}", player.join(", ")));
        }
        if !self.summary.is_empty() {
            parts.push(self.summary.clone());
        }
        parts.join("\n")
    }
}

/// The answer's `<scene>` block: who wrote the scene and how far to trust
/// it, then the scene as JSON
pub fn block(record: &Record) -> String {
    let who = match record.by {
        By::Model => {
            "What a first look at these frames wrote down before this answer, as JSON: your own \
             reading of them. Where the frames show otherwise, the frames win: say so in the \
             answer."
        }
        By::Person => {
            "The scene of these frames as the player corrected it by hand, as JSON: they checked \
             it against the video, so follow it where your own reading of the frames differs."
        }
    };
    let json = serde_json::to_string(&record.scene).unwrap_or_default();
    alloc::format!("<scene>\n{who}\n{json}\n</scene>")
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::review::Frame;

    /// A glossary with Lean's Salmonids (two of them), a weapon and a stage
    pub fn glossary() -> Glossary {
        let mut g = Glossary::seed();
        let lean: crate::tables::Table = serde_json::from_value(json!({
            "id": "lean", "source": "leanny:names", "files": [],
            "languages": ["en", "ja", "zh"], "strings": 4, "note": "",
            "terms": [
                {"id": "flipper-flopper", "forms": {"en": ["Flipper-Flopper"], "ja": ["ダイバー"], "zh": ["潜水鱼"]},
                 "from": ["leanny:names#CommonMsg/Coop/CoopEnemy/SakeDolphin"]},
                {"id": "steelhead", "forms": {"en": ["Steelhead"], "ja": ["バクダン"], "zh": ["炸弹鱼"]},
                 "from": ["leanny:names#CommonMsg/Coop/CoopEnemy/SakelienBomber"]},
                {"id": "splattershot", "forms": {"en": ["Splattershot"]},
                 "from": ["leanny:names#CommonMsg/Weapon/WeaponName_Main/Shooter_Normal_Coop"]}
            ]
        }))
        .unwrap();
        g.merge(&lean.terms);
        g
    }

    /// A moment of a video at 30 s with three frames and nothing else known
    pub fn request(message: &str) -> ChatRequest {
        ChatRequest {
            message: String::from(message),
            video: Some(VideoContext {
                video: String::from("vod.mp4"),
                start_s: 26.0,
                end_s: 32.0,
                frames: [29.8, 30.0, 30.2]
                    .iter()
                    .map(|&t_s| Frame {
                        t_s,
                        jpeg: alloc::vec![0xff, 0xd8, 7],
                    })
                    .collect(),
                moment_s: Some(30.0),
                ..Default::default()
            }),
            ..Default::default()
        }
    }

    /// A scene as the model answers it
    pub fn answer() -> Value {
        json!({
            "summary": " The player clings to a wall while a Flipper-Flopper locks on. ",
            "stage": "Spawning Grounds",
            "hud": {"at_s": 30.0,
                    "wave": {"value": 2, "extra": false, "from": "hud"},
                    "timer_s": {"value": 43, "from": "hud"},
                    "eggs": {"delivered": 18, "quota": 24, "from": "frames"}},
            "player": {"weapon": "Splattershot", "special": null, "form": "wall",
                       "place": "left wall", "carrying_egg": false},
            "teammates": [{"place": "at the basket", "state": "alive"}, {"place": " ", "state": ""}],
            "salmonids": [{"id": "flipper_flopper", "count": 1, "side": "right", "distance": "near",
                           "place": null, "doing": "targeting the player", "threat": "high",
                           "seen_s": [30.2, 29.8, 30.2, 99.0]},
                          {"id": "Steelhead", "count": 0, "side": "center", "distance": "far",
                           "place": "on the shore", "doing": "approaching", "threat": "medium",
                           "seen_s": [30.0]}],
            "terrain": {"walls": ["inkable wall on the left", ""], "basket": "behind, near",
                        "high_ground": []},
            "eggs_on_ground": [{"place": "by the wall", "count": 3}],
            "unsure": ["a small Salmonid far right", "a small Salmonid far right"]
        })
    }

    #[test]
    fn the_schema_holds_every_field_and_no_other() {
        let s = schema();
        assert_eq!(s["additionalProperties"], false);
        let required: Vec<&str> = s["required"]
            .as_array()
            .unwrap()
            .iter()
            .map(|r| r.as_str().unwrap())
            .collect();
        for key in [
            "summary",
            "stage",
            "hud",
            "player",
            "teammates",
            "salmonids",
            "terrain",
            "eggs_on_ground",
            "unsure",
        ] {
            assert!(required.contains(&key), "{key}");
        }
        // Every object of it closed, every property required, as structured
        // output wants
        fn closed(v: &Value) {
            if let Some(o) = v.as_object() {
                if o.get("type") == Some(&json!("object")) {
                    assert_eq!(o["additionalProperties"], false, "{v}");
                    let props = o["properties"].as_object().unwrap();
                    assert_eq!(o["required"].as_array().unwrap().len(), props.len());
                }
                for value in o.values() {
                    closed(value);
                }
            } else if let Some(a) = v.as_array() {
                a.iter().for_each(closed);
            }
        }
        closed(&s);
        let salmonid = &s["properties"]["salmonids"]["items"]["properties"];
        assert_eq!(salmonid["side"]["enum"], json!(SIDES));
        assert_eq!(salmonid["threat"]["enum"], json!(THREATS));
        // The model says hud or frames; only a person says person
        let from = &s["properties"]["hud"]["properties"]["eggs"]["anyOf"][0]["properties"]["from"];
        assert_eq!(from["enum"], json!(["hud", "frames"]));
        // A model's answer reads as the schema's shape, and back
        let scene: Scene = serde_json::from_value(answer()).unwrap();
        let back = serde_json::to_value(&scene).unwrap();
        assert_eq!(
            back.as_object().unwrap().keys().collect::<Vec<_>>(),
            s["properties"]
                .as_object()
                .unwrap()
                .keys()
                .collect::<Vec<_>>()
        );
    }

    #[test]
    fn answers_are_read_with_the_glossarys_ids() {
        let g = glossary();
        let text = alloc::format!("Here it is:\n{}", answer());
        let scene = parse(&text, &g, (26.0, 32.0)).unwrap();
        assert_eq!(
            scene.summary,
            "The player clings to a wall while a Flipper-Flopper locks on."
        );
        assert_eq!(scene.stage.as_deref(), Some("spawning-grounds"));
        assert_eq!(scene.player.weapon.as_deref(), Some("splattershot"));
        assert_eq!(scene.player.form, "wall");
        assert_eq!(scene.hud.wave.as_ref().unwrap().value, 2);
        assert_eq!(scene.hud.eggs.as_ref().unwrap().from, "frames");
        // The detector's spelling and an English name both become ids
        let ids: Vec<&str> = scene.salmonids.iter().map(|s| s.id.as_str()).collect();
        assert_eq!(ids, ["flipper-flopper", "steelhead"]);
        // Times sorted, once, within the stretch; a count of at least one
        assert_eq!(scene.salmonids[0].seen_s, [29.8, 30.2]);
        assert_eq!(scene.salmonids[1].count, 1);
        assert_eq!(scene.salmonids[1].side, "centre");
        // Empty entries and repeats left out
        assert_eq!(scene.teammates.len(), 1);
        assert_eq!(scene.terrain.walls, ["inkable wall on the left"]);
        assert_eq!(scene.unsure.len(), 1);
        // Numbers out of their range are dropped, a strange word is kept
        let mut odd = answer();
        odd["hud"]["wave"]["value"] = json!(9);
        odd["hud"]["timer_s"]["value"] = json!(400);
        odd["hud"]["eggs"]["quota"] = json!(0);
        odd["player"]["form"] = json!("Riding a Big Shot cannon");
        let odd = parse(&odd.to_string(), &g, (26.0, 32.0)).unwrap();
        assert_eq!(odd.hud.wave, None);
        assert_eq!(odd.hud.timer_s, None);
        assert_eq!(odd.hud.eggs, None);
        assert_eq!(odd.player.form, "Riding a Big Shot cannon");
        // An extra wave keeps its number, whatever it is
        let mut xtra = answer();
        xtra["hud"]["wave"] = json!({"value": 0, "extra": true, "from": "hud"});
        assert!(
            parse(&xtra.to_string(), &g, (26.0, 32.0))
                .unwrap()
                .hud
                .wave
                .unwrap()
                .extra
        );
        // A partial answer reads with defaults; no JSON is an error
        let little = parse(r#"{"summary": "Nothing on screen."}"#, &g, (0.0, 1.0)).unwrap();
        assert!(little.salmonids.is_empty());
        assert_eq!(little.player.form, "unknown");
        assert!(parse("I see a Steelhead.", &g, (0.0, 1.0)).is_err());
        // The scene for a retrieval query, in English names
        assert_eq!(
            scene.query(&g),
            "on screen: Flipper-Flopper (targeting the player), Steelhead (approaching)\n\
             the player: wall\n\
             The player clings to a wall while a Flipper-Flopper locks on."
        );
    }

    #[test]
    fn prompts_with_hints_and_without() {
        let g = glossary();
        let system = system_prompt("<official_names>\n...\n</official_names>", &g);
        assert!(system.starts_with(PERSONA));
        assert!(system.contains(
            "<salmonid_ids>\nThe ids of the Salmonids, each with its official English name: write \
             a Salmonid with its id.\n- steelhead: Steelhead\n- flipper-flopper: Flipper-Flopper\n\
             </salmonid_ids>"
        ));
        assert!(system.ends_with("</official_names>"));
        assert!(!system.contains("splattershot"));
        // Before Lean's import, no ids to list
        assert!(!system_prompt("", &Glossary::seed()).contains("<salmonid_ids>"));
        // Without hints: the frames, then the task with the message
        let req = request("这段有什么问题？");
        let p = prompt(&system, &req, &g).unwrap();
        assert_eq!(p.schema, Some(schema()));
        assert!(p.history.is_empty());
        assert_eq!(
            p.opening
                .iter()
                .filter(|b| matches!(b, Block::Jpeg(_)))
                .count(),
            3
        );
        assert_eq!(p.opening, frame_blocks(req.video.as_ref().unwrap()));
        let [Block::Text(task)] = &p.user[..] else {
            panic!("{:?}", p.user)
        };
        assert!(task.contains("asks about the moment at 30.0 s"));
        assert!(task.contains("do not answer it:\n\n这段有什么问题？\n\n"));
        assert!(hints_used(req.video.as_ref().unwrap()).is_empty());
        // With the HUD reader, the input and the detector: their blocks first
        let mut req = req;
        let v = req.video.as_mut().unwrap();
        v.situation = Some(crate::situation::Situation {
            hud: alloc::vec![crate::situation::HudState {
                t_s: 30.0,
                wave: 2,
                extra: false,
                timer_s: 43,
                eggs: Some((18, 24)),
            }],
            input: Some(crate::situation::Input {
                source: crate::situation::InputSource::Recorded,
                start_s: 26.0,
                end_s: 32.0,
                lines: alloc::vec![String::from("29.0 s: ZL held (swimming)")],
                actions: alloc::vec![String::from("swimming")],
            }),
            ..Default::default()
        });
        v.detections = alloc::vec![
            Detected {
                t_s: 30.0,
                boxes: alloc::vec![
                    ObjectBox::model("steelhead", [0.05, 0.4, 0.1, 0.2], 0.55),
                    ObjectBox::model("flipper_flopper", [0.7, 0.3, 0.2, 0.25], 0.81),
                ],
            },
            Detected {
                t_s: 30.2,
                boxes: Vec::new(),
            },
        ];
        v.detector = Some(Detector {
            name: String::from("runs/detect/best, D-FINE"),
            map50: Some(0.452),
            ap50: [("flipper_flopper", 0.4908), ("steelhead", 0.754)]
                .into_iter()
                .map(|(c, a)| (String::from(c), a))
                .collect(),
            min_score: 0.4,
        });
        assert_eq!(
            hints_used(req.video.as_ref().unwrap()),
            ["hud", "input", "detector"]
        );
        let p = prompt(&system, &req, &g).unwrap();
        let [Block::Text(moment), Block::Text(boxes), Block::Text(_task)] = &p.user[..] else {
            panic!("{:?}", p.user)
        };
        assert!(moment.starts_with("<moment>\nHUD at 30.0 s: wave 2, 43 s left (W2 :43)"));
        assert_eq!(
            boxes,
            "<detections>\nBoxes of the Salmon Run detector, runs/detect/best, D-FINE; mAP50 0.45 \
             on its held-out frames; AP50 of the kinds below: flipper-flopper 0.49, steelhead \
             0.75, scored 0.40 and up, on the frames at these times (hints where to look, not \
             facts):\n\
             - 30.00 s: flipper-flopper 0.81 (right, 25% of the frame's height), steelhead 0.55 \
             (left, 20% of the frame's height)\n\
             - 30.20 s: nothing\n\
             </detections>"
        );
        // The same frames open both calls
        assert_eq!(p.opening, frame_blocks(req.video.as_ref().unwrap()));
        // No frames, no scene call
        let mut empty = request("?");
        empty.video.as_mut().unwrap().frames.clear();
        assert!(prompt(&system, &empty, &g).is_none());
        assert!(prompt(&system, &ChatRequest::default(), &g).is_none());
    }

    #[test]
    fn records_say_who_wrote_the_scene() {
        let g = glossary();
        let scene = parse(&answer().to_string(), &g, (26.0, 32.0)).unwrap();
        let mine = block(&Record {
            scene: scene.clone(),
            ..Record::default()
        });
        assert!(mine.starts_with("<scene>\nWhat a first look at these frames wrote down"));
        assert!(mine.contains("the frames win"));
        assert!(mine.contains("\"id\":\"flipper-flopper\""));
        assert!(mine.ends_with("\n</scene>"));
        let theirs = block(&Record::given(scene.clone()));
        assert!(theirs.contains("as the player corrected it by hand"));
        assert!(!theirs.contains("the frames win"));
        // As review.json keeps it: the call's model and usage beside the
        // scene, a person's correction later, nothing empty written
        let record = Record {
            scene: scene.clone(),
            hints: alloc::vec![String::from("hud")],
            call: AnsweredBy {
                backend: Some(crate::llm::Backend::Api),
                model: Some(String::from("claude-opus-5-5")),
                effort: Some(String::from("max")),
                usage: None,
            },
            ..Record::default()
        };
        let written = serde_json::to_value(&record).unwrap();
        assert_eq!(written["by"], "model");
        assert_eq!(written["model"], "claude-opus-5-5");
        assert_eq!(written["scene"]["salmonids"][0]["id"], "flipper-flopper");
        assert!(written.get("corrected").is_none());
        let read: Record = serde_json::from_value(written).unwrap();
        assert_eq!(read, record);
        let given = serde_json::to_value(Record::given(scene)).unwrap();
        assert_eq!(given["by"], "person");
        assert!(given.get("model").is_none() && given.get("hints").is_none());
        // A page's correction comes back as written
        let mut page = given;
        page["corrected"] = json!({"summary": "A Flipper-Flopper dives at me."});
        page["corrected_ms"] = json!(1_790_000_000_000_u64);
        let read: Record = serde_json::from_value(page).unwrap();
        assert_eq!(
            read.corrected.unwrap().summary,
            "A Flipper-Flopper dives at me."
        );
    }
}
