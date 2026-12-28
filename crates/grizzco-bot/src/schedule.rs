//! The plan of the next half minute: what to kill, and where, and which eggs to get home, in what order. Twice a second or
//! so a small beam of orders of tasks is reckoned over the time left, each kill by when its window opens and what it takes,
//! each egg by the way to it and home or a throw, the ink by what each asks and what it can have got back by then, and the
//! order that banks the most eggs gives the task the feet go by. Boss cycles are known, so a plan is at a window before it
//! opens, never missing the first chance at a kill and then turning to the lessers, and what comes by itself can be brought home
//! and killed by the basket, its eggs landing where they bank quickly. Chums are no tasks: they are in the way of a route or
//! about to bite, managed around the kills and the eggs. [`crate::rollout`] has the last word on each step.
//!
//! With nothing due, the time goes to the ground: the plan's other task is paint, the bare ground
//! the map shows, by what it is worth, as far off as the time to the next boss allows (no standing
//! idle while ground is bare), the feet back with ink when it comes. Boss arrivals are the seed's
//! for a first wave and the fixed anchors for the others, how many a local table's, read at run
//! time.
//!
//! Constants are marked as in [`crate::tactics`]: F fitted on rows, R read, G a guess.

use crate::brain::{Feet, GunClass, Layer, Name, Proposal, SWIM, WADE_TAPPED, WALK};
use crate::geom::Hyp;
use crate::geom::{finite, flat, toward};
use crate::gun;
use crate::paint::Owner;
use crate::world::{
    Foe, KIND_BIG_SHOT, KIND_CHUM, KIND_COHOCK, KIND_DRIZZLER, KIND_EEL, KIND_FLIPPER,
    KIND_FLYFISH, KIND_LID, KIND_MAWS, KIND_PILLAR, KIND_SCRAPPER, KIND_SMALLFRY, KIND_SNATCHER,
    KIND_STEELHEAD, KIND_STINGER, World,
};
use gameplay_data::state::EGG_WAIT;
use std::collections::BTreeMap;

/// How often the plan is made again, how far it looks at most, how many orders are kept from step
/// to step and how many steps an order has
const EVERY: u64 = 30;
pub(crate) const LOOKS: f32 = 3600.0;
const BEAM: usize = 24;
const DEPTH: usize = 9;
/// How many eggs and things to kill are looked at from each place: the nearest
const EGGS_TRIED: usize = 4;
const KILLS_TRIED: usize = 5;
/// Another first task has to bank this many eggs more than the one it is at: a plan that swings is
/// none
const KEEP: f32 = 0.7;
/// The feet about: units a frame, over ink and bare ground alike, and how much longer the way is
/// than the straight line
const SPEED: f32 = 0.13;
const DETOUR: f32 = 1.2;
/// An egg carried, units a frame, a throw from this far with this much ink, what it takes
const CARRY: f32 = 0.13;
const THROW_FROM: f32 = 10.0;
const THROW_TILL: f32 = 25.0;
const THROW_INK: f32 = 0.7;
const THROW_TAKES: f32 = 60.0;
const BANK_NEAR: f32 = 4.2;
/// The tank: what it gets back a frame as a squid in our ink, moving or still alike, which is how
/// the plan's ways go (`SPEED`, a thunder step and its swims) and how a lack at a task is made up,
/// moving as well as sitting: the mind's [`crate::rollout::TANK_FILLS`], the game's full tank in
/// 180 frames, as measured
const INK_SWIM: f32 = crate::rollout::TANK_FILLS;
/// A bomb's ink
const BOMB_INK: f32 = 0.72;
/// R's hold for a bomb whose aim is on, frames (`tactics::BOMB_HOLD`)
const BOMB_HOLD: f32 = 6.0;
/// A Flyfish's window for a kill, frames from its launchers low at 60 of its Shot: its last release
/// at 370, a flight before the launchers go up at 400, and the flight's 112 on
const FLYFISH_KILL_LASTS: f32 = 370.0 + crate::rollout::BOMB_FLIES - 60.0;
/// A boss's eggs and what an egg not yet home counts for at the end of a plan, by how far it is
/// from the basket: all of this from nowhere, none from this far
const EGGS: f32 = 3.0;
const LYING: f32 = 0.5;
const LYING_FAR: f32 = 60.0;
/// A moment taken from a plan counts for this much, in eggs, between plans that bank the same
const TIME: f32 = 0.0001;
/// An egg banked later is worth less, by the chance of being there to bank it: frames a job lives
/// by its level, each boss group's time what the level comes down to
const LIFE_HIGH: f32 = 1800.0;
const LIFE_LOW: f32 = 9000.0;
/// How often a kill set out for comes off, what comes after it counting for that much: an egg in
/// reach is sure, and a boss across the stage is not
const KILL_ODDS_HIGH: f32 = 0.5;
const KILL_ODDS_LOW: f32 = 0.85;
const HIGH_QUOTA: i16 = 3;

/// Whether the wave is of the high hazard levels, by its quota: the bot is not told the level, and the quota goes with it (the game's: 4 at
/// hazard 100's first wave, 1 at the lowest)
pub(crate) fn high_hazard(w: &World) -> bool {
    w.quota >= HIGH_QUOTA + w.wave
}
/// Each Salmonid near the first way costs that many frames, to get by or shoot, how near, and which
/// are counted
const CROWD_FRAMES: f32 = 25.0;
const CROWD_NEAR: f32 = 6.0;
const CROWD_HIGH: f32 = 3.0;
/// Near enough, what was being brought home is killed
pub(crate) const LURE_DONE: f32 = 6.0;
/// How much later the plan is made from to price a delay of its first task, frames
const DELAY_PROBE: f32 = 60.0;
/// The plan's first task's ground is made again when its place moves this far or this many frames have gone, and looks this far (frames)
const PLAN_GROUND_SAME: f32 = 1.0;
const PLAN_GROUND_EVERY: u64 = 30;
const PLAN_GROUND_LOOK: f32 = 900.0;
/// A Scrapper brought home is home this near the basket's place: its stand and the lure's done
pub(crate) const LURE_STOPS: f32 = 8.0 + LURE_DONE;

/// Frames from GO over which a wave's boss anchors are spread, and a wave's on the timer
const BOSS_SPAN: u32 = 4320;
const WAVE_FRAMES: i32 = 6000;
/// What stands for the next boss with no table to go by: nothing is known, so not far
const NO_SCHEDULE: f32 = 600.0;
/// Frames from when a boss is due to when it is anything to the feet, at the least
const BOSS_COMES: f32 = 300.0;
/// Frames before GO a job and a wave give
const BEFORE_GO: f32 = 820.0;
/// What is worth going to paint for: time to spare, frames; the look ahead's range for it; what painting there is reckoned
/// to take; a block of ground, its side and height, and the least it has to hold to be gone to (a cell of 0.5, worth 1 to
/// 4 by the below; G)
const PAINT_SPARE_LEAST: f32 = 120.0;
/// A kill's stand is this far inside the gun's reach, at the most
const STAND_SHORT_OF_REACH: f32 = 1.0;
/// A Fish Stick's frames when it has to be climbed: the way up, each fish, the ink, and the stand a
/// plan takes for it
const PILLAR_CLIMB: f32 = 230.0;
const PILLAR_CLIMBED_FISH: f32 = 18.0;
const PILLAR_CLIMB_INK: f32 = 0.3;
const PILLAR_TOP_STAND: f32 = 5.0;
/// How far under a Fish Stick's top what is on it still counts as on it (as `tactics::column_under`)
const COLUMN_UNDER: f32 = 0.6;
/// A teammate this near a boss and this much nearer than this player is on it, and it is worth this
/// share to this player's plan
const MATE_ON_IT: f32 = 20.0;
const MATE_NEARER: f32 = 3.0;
const MATE_LEAVES: f32 = 0.5;
/// What the plan has next is kept in view from this far, the height of the look over its feet
const IN_VIEW_NEAR: f32 = 35.0;
const IN_VIEW_UP: f32 = 2.0;
const PAINT_LOOK_LEAST: f32 = 120.0;
const PAINT_LOOK_MOST: f32 = 900.0;
const PAINT_TAKES: f32 = 90.0;
const PAINT_BLOCK: f32 = 4.0;
const PAINT_BLOCK_HIGH: f32 = 3.0;
const PAINT_WORTH_LEAST: f32 = 30.0;
/// How often the place is looked at, frames; what the place in hand counts over another; how much
/// of its worth has to go in that time or it is left for a while, frames, since no shot gets there
/// from where the feet end up
const PAINT_EVERY: u64 = 45;
const PAINT_KEPT: f32 = 1.3;
const PAINT_GOES: f32 = 0.97;
const PAINT_LEFT_FOR: u64 = 600;
/// How much the ground is worth by the basket, how far that goes, on the ways round the stage, and
/// the enemy's ink over bare ground
const PAINT_BY_BASKET: f32 = 3.0;
const PAINT_BASKET_FAR: f32 = 45.0;
const PAINT_ON_A_ROUND: f32 = 1.0;
const PAINT_ENEMY_WORTH: f32 = 1.5;
/// Where the feet stop short of the place: on the way they fire too, and a walk puts the shots'
/// ends on new ground
pub(crate) const PAINT_ARRIVE: f32 = 2.5;

/// A place to wait for what goes to the basket by itself: how far from the basket, how many are looked at, and what is kept off its way
const LURE_OFF: f32 = 15.5;
const LURE_WAYS: usize = 16;
const LURE_MARGIN: f32 = 0.5;
/// The same for what walks after the feet: as far from the basket, and how far it is kept off
const LURE_OFF_WALKING: f32 = 22.0;
const LURE_WALKING_KEEPS: f32 = 25.5;

/// How far a place is off a stretch of ground between two others
pub(crate) fn off_segment(q: [f32; 3], a: [f32; 3], b: [f32; 3]) -> f32 {
    let (dx, dz) = (b[0] - a[0], b[2] - a[2]);
    let len2 = (dx * dx + dz * dz).max(1e-4);
    let s = (((q[0] - a[0]) * dx + (q[2] - a[2]) * dz) / len2).clamp(0.0, 1.0);
    (q[0] - a[0] - dx * s).hyp(q[2] - a[2] - dz * s)
}

/// A block of ground to paint: what it is worth, the frames to its nearest cell, and that cell
type Block = (f32, f32, [f32; 3]);

/// Painting, when nothing is due
#[derive(Clone, Copy, Debug)]
pub struct PaintTask {
    /// The middle of what is to be made ours
    pub at: [f32; 3],
    /// Until when there is time
    pub until: u64,
    /// When the place was looked at
    pub made_f: u64,
    /// What it held then
    pub worth: f32,
}

/// A job's boss arrivals: its seed, for a first wave's, and each wave's `WaveChangeNum` and `RareAppearNum` from the local
/// table (never in a repository)
#[derive(Clone, Debug, Default)]
pub struct Spawns {
    /// The job's four seed words
    pub seed: Option<[u32; 4]>,
    /// By wave
    pub waves: Vec<(u32, u32)>,
    /// What a wave is like by its hazard, from the local table too, for the bot's own world
    pub rules: Vec<crate::spawner::AtHazard>,
    /// The stage's lesser spawn points by tide and gate, from a local file (`GB_SPAWN_POINTS`, [`crate::spawner::Points`])
    pub points: Option<std::sync::Arc<crate::spawner::Points>>,
}

impl Spawns {
    /// A wave's frames from GO that a boss is due: all of them for the first, by the seed; for the others its anchors,
    /// which no seed moves. Their extras take a seed the row does not have
    pub fn frames(&self, wave: usize) -> Vec<u32> {
        let Some((change, rare)) = self.waves.get(wave).copied() else {
            return Vec::new();
        };
        match self.seed.filter(|_| wave == 0) {
            Some(seed) => boss_schedule(seed, change, rare),
            None => {
                let every = BOSS_SPAN / change.saturating_sub(1).max(1);
                (0..change).map(|i| i * every).collect()
            }
        }
    }
}

/// One step of the game's xorshift, its state and what it gives
fn xorshift(state: [u32; 4]) -> ([u32; 4], u32) {
    let [x, y, z, w] = state;
    let t = x ^ (x << 11);
    let out = w ^ (w >> 19) ^ t ^ (t >> 8);
    ([y, z, w, out], out)
}

/// The frames from GO of a wave's boss opportunities, from its seed words, the wave's
/// `WaveChangeNum` and `RareAppearNum`. Each is a chance of a boss, not a sure one, and says
/// nothing of its kind
pub fn boss_schedule(seed: [u32; 4], change: u32, rare: u32) -> Vec<u32> {
    if change < 2 || rare < change {
        return Vec::new();
    }
    let every = BOSS_SPAN / (change - 1);
    let mut frames: Vec<u32> = (0..change).map(|i| i * every).collect();
    let mut value = xorshift(seed).1.wrapping_add(0xE6DA_1C4B);
    let mut state = [0u32; 4];
    for (i, word) in state.iter_mut().enumerate() {
        value = (value ^ (value >> 30))
            .wrapping_mul(0x6C07_8965)
            .wrapping_add(i as u32 + 1);
        *word = value;
    }
    for i in 0..rare - change {
        let segment = (change - 2 + (change - 1) * i - i) % (change - 1);
        let (next, value) = xorshift(state);
        state = next;
        frames.push(segment * every + ((u64::from(value) * u64::from(every)) >> 32) as u32);
    }
    frames.sort_unstable();
    frames
}

/// A task of a plan
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Task {
    /// Go to it and kill it, by its window
    Kill((u16, u16)),
    /// Wait for it by the basket and kill it there
    Lure((u16, u16)),
    /// Get an egg lying at a place
    Fetch([f32; 3]),
    /// Home with what is on the back
    Bank,
}

/// The plan as it stands
#[derive(Clone, Debug, Default)]
pub struct Schedule {
    /// The tasks, first what the feet go by
    pub tasks: Vec<Task>,
    /// Eggs it banks in the time, counted as the plan counts
    pub eggs: f32,
    /// What it loses, in its own eggs, for each frame its first task is put off: the plan made
    /// again from a start that much later, every boss alive the longer and every egg the later, the
    /// wave's end cutting what is not banked by then
    pub delay_price: f32,
    /// When it was made
    pub made_f: u64,
    /// Eggs lying about when last looked
    pub lying: usize,
    /// With time to spare before its first task, the ground, which comes first
    pub paint: Option<PaintTask>,
    /// Places left for a while, no shot getting there
    pub paint_left: Vec<([f32; 3], u64)>,
}

/// What a thing to kill is to a plan
#[derive(Clone, Copy, Debug)]
struct Kill {
    key: (u16, u16),
    place: [f32; 3],
    /// How fast it comes after the feet; none for what waits
    comes: f32,
    /// How far off it is shot from
    stand: f32,
    /// Frames from now its window opens, how often, for how long; `every` 0 is always
    opens: f32,
    every: f32,
    lasts: f32,
    /// Frames of its windows it takes, and that the feet have to be there before it opens (a Lid comes down when they come)
    needs: f32,
    /// Frames after the feet come before its window opens, for what opens to them
    after_arrival: f32,
    /// The place it is done from, when that is known: [`crate::brain::Brain::crowd_cost`]'s
    at: Option<[f32; 3]>,
    /// It can be brought home: it follows the feet and takes its time doing so
    follows: bool,
    /// It goes to the basket by itself, whatever the feet do so long as they keep off it, leaving in so many frames
    flies: Option<f32>,
    /// It throws its ring where the feet are, in so many frames, and its eggs come down there
    ring_in: Option<f32>,
    /// Frames before it comes after the feet at all: a downed Scrapper's window left, after which it gets up
    waits: f32,
    /// Frames from now before it can be met at the place it is done from, whatever the feet do meanwhile: what is still on its way there, an
    /// Eel's head to its stand ([`crate::brain::Brain::eel_arrives`])
    arrives: f32,
    /// Frames from now before it can be at the feet as they are, coming after them ([`harmless`]): a kill had sooner than that is worth
    /// nothing for being sooner
    harmless: f32,
    /// Its eggs come down on its own top, up off the ground: a Fish Stick's
    eggs_on_top: bool,
    ink: f32,
    eggs: f32,
    /// What it costs for being alive, in eggs a frame: a kill's worth is more the sooner it comes, so that each goes in its
    /// earliest cycle, the time between filled with what else there is
    threat: f32,
}

/// What the plan has first, as the look ahead weighs it
pub(crate) struct PlanFirst {
    /// Where the feet go for it
    pub place: [f32; 3],
    /// How near that counts as there
    pub near: f32,
    /// Eggs it is worth, what they still take counted in
    pub worth: f32,
    /// What the whole plan loses for each frame it is put off, eggs ([`Schedule::delay_price`])
    pub delay_price: f32,
    kill: Option<Kill>,
    /// Frames before which it can't be done, whatever the feet do: what is on its way home by itself
    not_before: f32,
    /// An egg on a Fish Stick's top: the Fish Stick's axis, the frames of its climb for feet not up
    /// there, and the ink its paint takes by when it begins
    top: Option<[f32; 3]>,
    climb: f32,
    climb_ink: Option<(f32, f32)>,
}

impl PlanFirst {
    /// What its place still takes over the ground's way to it from feet at a place: the climb to an
    /// egg on a Fish Stick's top, unless they are up there
    pub fn climb_from(&self, q: [f32; 3]) -> f32 {
        match self.top {
            Some(axis)
                if !(flat(axis, q) < crate::tactics::PILLAR_ON_TOP
                    && q[1] >= axis[1] + crate::tactics::PILLAR_TOP - COLUMN_UNDER) =>
            {
                self.climb
            }
            _ => 0.0,
        }
    }

    /// Frames from now until it is done, with the feet there at a frame
    pub fn done(&self, there: f32) -> f32 {
        let there = there.max(self.not_before);
        self.kill.as_ref().map_or(there, |k| done_at(k, there))
    }

    /// Frames from now until its kill is done, with the feet there at a frame, when its window is kept open until another by hits, so much of
    /// its shots done already: none when they come after that
    pub fn done_kept(&self, there: f32, until: f32, done: f32) -> Option<f32> {
        let k = self.kill.as_ref()?;
        (there <= until).then(|| there.max(self.not_before) + (k.needs - done).max(0.0))
    }

    /// What it kills, if it is a kill
    pub fn kills(&self) -> Option<(u16, u16)> {
        self.kill.as_ref().map(|k| k.key)
    }

    /// Whether its kill comes up under the feet wherever they are, its eggs there: a Maws
    pub fn comes_to_feet(&self) -> bool {
        self.kill.as_ref().is_some_and(|k| {
            k.follows && k.after_arrival > 0.0 && k.flies.is_none() && k.ring_in.is_none()
        })
    }

    /// Where its eggs come down: the kill's place, else where the feet go for it
    pub fn drops_at(&self) -> [f32; 3] {
        self.kill.as_ref().map_or(self.place, |k| k.place)
    }

    /// The tank its kill takes, or its climb, and by when: ink is a resource with a deadline, the
    /// plan's to see to; what a fight spends of a climb's is a climb put off
    pub fn ink_by(&self) -> Option<(f32, f32)> {
        self.kill
            .as_ref()
            .filter(|k| k.ink > 0.0)
            .map(|k| (k.ink.min(1.0), k.opens))
            .or(self.climb_ink)
    }
}

/// What a kill's eggs are worth while it is still to do, and an egg lying: they have to be got home
/// yet
const KILL_EGG_SHARE: f32 = 0.5;
/// What a kill brings that is no boss of the plan's, a Snatcher's egg, eggs
const KILL_ELSE: f32 = 0.2;

/// What a kill is worth in eggs, what they still take counted in: its eggs, and what it costs while it lives, its danger over the time it
/// has left in the wave, as far as `LIVE_FOR`
pub(crate) fn kill_worth(s: &Foe, w: &World) -> f32 {
    let left = (w.timer.max(0) as f32 / 60.0).min(LIVE_FOR) - harmless(s, w.pos()) / 60.0;
    kill_of(s).map_or(KILL_ELSE, |k| k.eggs * KILL_EGG_SHARE)
        + live_cost(s.raw.kind, w.tide) * left.max(0.0)
}

/// Frames before a boss can be at the feet where they are now, coming after them: what it costs
/// while it lives is its bites, which it gets in only there, so it costs nothing before then
/// (lure-home.md: a lure without attacks loses nothing)
pub(crate) fn harmless(s: &Foe, feet: [f32; 3]) -> f32 {
    if s.raw.kind != KIND_EEL {
        return 0.0;
    }
    (flat(s.pos, feet) - crate::danger::EEL_HEAD_RADIUS).max(0.0) / crate::danger::EEL_SPEED
}

/// What a lesser's kill is worth, eggs: its cost while it lives over the wave left, frames, as far
/// as `LIVE_FOR`, nothing as the wave ends. Measured as a boss's, with one within 5 of the feet,
/// its own share smaller for being among more of them (with every boss dead and every egg banked
/// the lessers are what is left to kill; and with a boss or eggs to go for it is a constraint)
pub(crate) fn lesser_worth(kind: u8, _tide: u8, left: f32) -> f32 {
    let (hp, deaths) = match kind {
        KIND_CHUM => (122.0, 0.085),
        KIND_COHOCK => (156.0, 0.035),
        KIND_SMALLFRY => (74.0, 0.018),
        _ => (0.0, 0.0),
    };
    (hp / LIVE_EGG_HP + deaths * LIVE_DEATH_EGGS) * LESSER_OWN_SHARE * (left / 60.0).min(LIVE_FOR)
}
/// Of what is lost with a lesser near, its own share
const LESSER_OWN_SHARE: f32 = 0.03;

/// The feet's HP lost and deaths a second while each boss lives, by what it dealt itself, by tide,
/// low, normal, high. A Stinger's beam and a Big Shot's shots are not in what the rows keep: the
/// set order gives them theirs (`live_cost`)
fn danger_of(kind: u8) -> [(f32, f32); 3] {
    match kind {
        KIND_STEELHEAD => [(10.3, 0.0084), (10.3, 0.0084), (10.3, 0.0084)],
        KIND_FLYFISH => [(4.2, 0.0048), (1.4, 0.0025), (4.2, 0.0048)],
        KIND_SCRAPPER => [(61.5, 0.034), (74.5, 0.046), (6.6, 0.0046)],
        KIND_EEL => [(30.7, 0.0335), (67.1, 0.0598), (38.4, 0.0297)],
        KIND_MAWS => [(48.5, 0.0479), (63.1, 0.0598), (18.9, 0.0141)],
        KIND_DRIZZLER => [(2.6, 0.0), (2.6, 0.0), (2.6, 0.0)],
        KIND_PILLAR => [(1.4, 0.0006), (2.6, 0.0028), (1.4, 0.0006)],
        KIND_FLIPPER => [(20.0, 0.0208), (25.4, 0.0186), (14.3, 0.0092)],
        KIND_LID => [(6.1, 0.0015), (6.1, 0.0015), (6.1, 0.0015)],
        _ => [(0.0, 0.0); 3],
    }
}

/// What a boss costs a second while it lives, in eggs: its HP lost as the look ahead counts HP
/// against an egg, a death as so many eggs
pub(crate) fn live_cost(kind: u8, tide: u8) -> f32 {
    let at = |k: u8| {
        let (hp, deaths) = danger_of(k)[(tide as usize).min(2)];
        hp / LIVE_EGG_HP + deaths * LIVE_DEATH_EGGS
    };
    let high_tide = tide == 2;
    let named = |k: u8| {
        matches!(k, KIND_FLYFISH | KIND_STINGER)
            || (k == KIND_BIG_SHOT && !high_tide)
            || (k == KIND_EEL && high_tide)
    };
    const KINDS: [u8; 11] = [
        KIND_STEELHEAD,
        KIND_FLYFISH,
        KIND_SCRAPPER,
        KIND_EEL,
        KIND_STINGER,
        KIND_MAWS,
        KIND_DRIZZLER,
        KIND_PILLAR,
        KIND_FLIPPER,
        KIND_BIG_SHOT,
        KIND_LID,
    ];
    let rest = KINDS
        .iter()
        .filter(|k| !named(**k))
        .map(|k| at(*k))
        .fold(0.0, f32::max);
    let shore = KINDS
        .iter()
        .filter(|k| named(**k) && **k != KIND_EEL)
        .map(|k| at(*k).max(rest * LIVE_HIGH_OVER))
        .fold(rest, f32::max);
    match kind {
        KIND_EEL if high_tide => at(kind).max(shore * LIVE_EEL_OVER),
        k if named(k) => at(k).max(rest * LIVE_HIGH_OVER),
        k => at(k),
    }
}
/// The look ahead's HP for an egg, a death in eggs, the time a boss's danger is counted for at the most, s, and how far the set order puts
/// the named ones over the rest and the Eel at high tide over those
const LIVE_EGG_HP: f32 = 450.0;
const LIVE_DEATH_EGGS: f32 = 3.0;
pub(crate) const LIVE_FOR: f32 = 15.0;
const LIVE_HIGH_OVER: f32 = 3.0;
const LIVE_EEL_OVER: f32 = 3.0;
/// What follows the feet: its speed, how near it stops, its eggs
pub(crate) fn follower(s: &Foe) -> Option<(f32, f32, f32)> {
    kill_of(s)
        .filter(|k| k.follows && k.comes > 0.0)
        .map(|k| (k.comes, k.stand, k.eggs))
}

/// Frames from one of its windows to the next, what a window missed puts it off by
pub(crate) fn cycle_of(s: &Foe) -> f32 {
    kill_of(s).map_or(0.0, |k| k.every.min(1000.0))
}

/// How near an egg counts as got
const FETCHED_FROM: f32 = 1.4;

/// A Flipper-Flopper's next throw: frames from setting off, from a fall, from first showing, and a
/// whole round of it
const FLIPPER_SETS_OFF: f32 = 151.0;
const FLIPPER_GETS_UP: f32 = 422.0;
const FLIPPER_SHOWS: f32 = 59.0;
const FLIPPER_ROUND: f32 = 476.0;
/// Where its ring is waited for: off the basket's middle, as near as a Lid's eggs come down, and
/// how near that counts as there
const RING_LURE_OFF: f32 = LID_ENDS_OFF;
const RING_LURE_NEAR: f32 = 1.5;

/// A Snatcher off with the eggs it took passes the basket on a straight line, its way back the same
/// as its way in. A Snatcher flying past the basket with eggs is killed right there, so that its
/// eggs come down by the basket
#[derive(Clone, Copy, Debug)]
pub struct SnatcherCut {
    /// Where on its line it is nearest the basket: where it dies and its eggs come down, cut there
    pub at: [f32; 3],
    /// The stand by the basket the gun reaches it from as it passes, on the basket's level
    pub stand: [f32; 3],
    /// Frames from now it is in the gun's reach from the stand, from and to
    pub from: f32,
    pub to: f32,
}

/// How near the basket a Snatcher's way off passes for it to be cut there, how far off the basket's
/// middle toward it its stand is at the nearest, and how far under the basket's place the feet
/// stand by it
const SNATCHER_CUT_NEAR: f32 = 16.0;
const SNATCHER_CUT_STAND: f32 = 2.5;
/// How far inside the gun's reach of its way the stand is, when it cannot be by the basket
const SNATCHER_CUT_MARGIN: f32 = 1.0;
const BASKET_OVER_FEET: f32 = 1.1;
/// The state a Snatcher flies off in with what it took
pub const SNATCHER_FLIES_OFF: u8 = 11;

/// Where a Snatcher off with eggs is cut by the basket, by its line now ([`SnatcherCut`]): none while it is not off with eggs, is still to
/// turn, has passed the basket, passes further than [`SNATCHER_CUT_NEAR`] or out of the gun's reach from a stand by it
pub fn snatcher_cut(s: &Foe, basket: [f32; 3]) -> Option<SnatcherCut> {
    if s.raw.kind != KIND_SNATCHER || s.raw.behaviour_state != SNATCHER_FLIES_OFF || !s.alive() {
        return None;
    }
    let v = [s.vel[0], s.vel[2]];
    let speed = v[0].hyp(v[1]);
    if speed < 0.02 {
        return None;
    }
    let t = ((basket[0] - s.pos[0]) * v[0] + (basket[2] - s.pos[2]) * v[1]) / (speed * speed);
    if t <= 0.0 {
        return None;
    }
    // It flies level: its height as it passes is its height now
    let at = [s.pos[0] + v[0] * t, s.pos[1], s.pos[2] + v[1] * t];
    let off = flat(at, basket);
    if off > SNATCHER_CUT_NEAR {
        return None;
    }
    let side = if off > 0.1 {
        toward(basket, at)
    } else {
        [-v[1] / speed, v[0] / speed]
    };
    // By the basket, or as near it as the gun still reaches its way from: on the way from the basket to its nearest point, which is so the
    // stand's nearest point too
    let ground = basket[1] - BASKET_OVER_FEET;
    let up = at[1] + crate::tactics::BODY - (ground + gun::MUZZLE_UP);
    let reach = gun::flat_reach(gun::reach(), up);
    let off_basket = SNATCHER_CUT_STAND.max(off - (reach - SNATCHER_CUT_MARGIN));
    let stand = [
        basket[0] + side[0] * off_basket,
        ground,
        basket[2] + side[1] * off_basket,
    ];
    let across = flat(stand, at);
    if across >= reach {
        return None;
    }
    let half = (reach * reach - across * across).sqrt() / speed;
    Some(SnatcherCut {
        at,
        stand,
        from: (t - half).max(0.0),
        to: t + half,
    })
}

/// Start and end of the first usable firing window, in frames from now.
fn first_window(k: &Kill, there: f32) -> (f32, f32) {
    if k.every <= 0.0 {
        return (there + k.after_arrival, f32::INFINITY);
    }
    if k.after_arrival > 0.0 {
        let open = k.opens.max(there + k.after_arrival);
        return (open, open + k.lasts);
    }
    let mut at = k.opens;
    while at + k.lasts < there + SHOT_SETTLE {
        at += k.every;
    }
    (at.max(there), at + k.lasts)
}

/// Frames a kill is done in, from a frame the feet are there
fn done_at(k: &Kill, there: f32) -> f32 {
    let (mut end, mut window_end) = first_window(k, there);
    let mut left = k.needs;
    for _ in 0..8 {
        let fits = (window_end - end).max(0.0);
        if left <= fits {
            return end + left;
        }
        left -= fits;
        end = window_end - k.lasts + k.every;
        window_end = end + k.lasts;
    }
    end + left
}

/// Only the wait before the first burst is available for a detour. Time at
/// the stand to trigger an opening and gaps between bursts are already spoken for.
fn paint_before(k: &Kill, there: f32) -> f32 {
    let (open, close) = first_window(k, there);
    let by = if k.after_arrival > 0.0 {
        open - k.after_arrival
    } else {
        open.min(close - SHOT_SETTLE)
    };
    (by - there).max(0.0)
}

/// Frames to settle the aim on what is to be shot
const SHOT_SETTLE: f32 = 10.0;

/// A thing's time in its state
fn time_in(s: &Foe) -> f32 {
    if s.raw.state_time.is_finite() {
        s.raw.state_time.max(0.0)
    } else {
        0.0
    }
}

/// A Flyfish after the feet, on the whole: 291 frames of each 820 at 0.077
const FLYFISH_COMES: f32 = 0.027;
/// A Lid: its states going up and along its way, how long it goes up, how fast it gets nearer the
/// basket on its way, where it ends up off the basket, and how near feet stop it
const LID_UP: u8 = 0;
const LID_FLIES: u8 = 4;
const LID_UP_FRAMES: f32 = 116.0;
const LID_SPEED: f32 = 0.07;
pub(crate) const LID_ENDS_OFF: f32 = 3.5;
pub(crate) const LID_STOPS_AT: f32 = 14.0;

/// A boss's kill in plain numbers, frames from now and units, for [`crate::goals`]: what [`Kill`] has of it
#[derive(Clone, Copy, Debug)]
pub(crate) struct KillFacts {
    /// Where it is killed, and how far off it is shot from at the most
    pub place: [f32; 3],
    /// Its window from now: when it opens, how often it comes round (none: always open, or once), and how long it lasts
    pub opens: f32,
    pub lasts: f32,
    pub arrives: f32,
    /// Golden eggs its kill drops
    pub eggs: f32,
}

/// Frames of fire for one pot, bottom first.
pub(crate) fn pot_frames() -> f32 {
    2.0 * gun::shot_frames()
}

pub(crate) const FISH_OPENS: f32 = 30.0;

/// At the lowest hazard it is there some 50 frames sooner
fn fish_approach() -> [f32; 4] {
    [72.0, 130.0, 80.0, 58.0]
}

pub(crate) fn fish_state(mut age: f32) -> (u8, f32) {
    for (i, frames) in fish_approach()
        .into_iter()
        .chain([crate::fishlaw::LAND_FRAMES])
        .enumerate()
    {
        if age < frames {
            return (4 + i as u8, age);
        }
        age -= frames;
    }
    (9, age)
}

/// What a boss is to a plan, if it is one, by what it is doing now
fn kill_of(s: &Foe) -> Option<Kill> {
    let t = time_in(s);
    let beh = s.raw.behaviour_state;
    let shots = s.hp_all().max(0) as f32 / gun::shot_damage() * gun::shot_frames();
    let mut k = Kill {
        key: s.key(),
        place: s.pos,
        comes: 0.0,
        stand: 9.0,
        opens: 0.0,
        every: 0.0,
        lasts: 0.0,
        needs: shots + SHOT_SETTLE,
        after_arrival: 0.0,
        at: None,
        follows: false,
        flies: None,
        ring_in: None,
        waits: 0.0,
        arrives: 0.0,
        harmless: 0.0,
        eggs_on_top: s.raw.kind == KIND_PILLAR,
        ink: shots / gun::shot_frames() * gun::shot_ink(),
        eggs: EGGS,
        threat: live_cost(s.raw.kind, 1) / 60.0,
    };
    match s.raw.kind {
        KIND_STEELHEAD => {
            // It walks 194, then 234 of which its bomb can be shot from 68 to 164: 54 frames. Turned to throw it comes no further
            k.comes = 0.074;
            k.follows = !matches!(beh, 5 | 6);
            k.stand = 11.0;
            k.every = 428.0;
            k.lasts = 96.0;
            k.needs = 54.0 + SHOT_SETTLE;
            k.ink = 9.0 * gun::shot_ink();
            k.opens = match beh {
                5 | 6 if t < 68.0 => 68.0 - t,
                5 | 6 if t < 164.0 => 0.0,
                5 | 6 => 234.0 - t + 194.0 + 68.0,
                _ => (194.0 - t).max(0.0) + 68.0,
            };
        }
        KIND_FLYFISH => {
            // Each kill a flight after its release, the second's after the first's lock, the tank's
            // refill between them the plan's wait for their ink: so the window a kill is done in
            // runs on past the last release by the flight
            let launchers = [1, 2].iter().filter(|i| s.raw.hp[**i] > 0).count().max(1) as f32;
            k.stand = 12.5;
            k.comes = FLYFISH_COMES;
            k.follows = true;
            k.every = 709.0;
            k.lasts = FLYFISH_KILL_LASTS;
            k.needs = BOMB_HOLD * launchers
                + crate::rollout::BOMB_INK_LOCK * (launchers - 1.0)
                + crate::rollout::BOMB_FLIES;
            k.ink = BOMB_INK * launchers;
            k.opens = match beh {
                5 if t < 60.0 => 60.0 - t,
                5 => {
                    k.lasts = (FLYFISH_KILL_LASTS + 60.0 - t).max(1.0);
                    0.0
                }
                6 => (129.0 - t).max(0.0) + 180.0 + 60.0,
                _ => (180.0 - t).max(0.0) + 60.0,
            };
        }
        KIND_LID => {
            // It waits 14 from the feet and comes down 52 frames after they are under it, 100 frames, again every 261
            k.stand = 4.0;
            k.every = 261.0;
            k.lasts = 100.0;
            k.needs = shots + 6.0;
            match beh {
                10 => {
                    k.stand = 7.0;
                    k.opens = 0.0;
                    k.lasts = (100.0 - t).max(1.0);
                }
                8 | 9 => {
                    k.stand = 7.0;
                    k.opens = (52.0 - t).max(0.0);
                }
                _ => k.after_arrival = 52.0,
            }
            // Up from where it is, then along its way to the basket until feet come within 14 of
            // it: left alone it stands by the basket and its eggs land there. So it is brought home
            // by keeping off it, against going to it and carrying them from where it stops, and the
            // plan reckons both to the eggs banked
            if matches!(beh, LID_UP | LID_FLIES) {
                k.follows = true;
                k.comes = LID_SPEED;
                k.flies = Some(if beh == LID_UP {
                    (LID_UP_FRAMES - t).max(0.0)
                } else {
                    0.0
                });
            }
        }
        KIND_STINGER => {
            let pots = s.parts_left().max(1) as f32;
            k.stand = 9.0;
            k.needs = pots * pot_frames() + SHOT_SETTLE;
            k.ink = pots * 2.0 * gun::shot_ink();
        }
        KIND_PILLAR => {
            // Its fish from off it, one each 15 frames as they go by with the trigger held, and
            // shots that find no fish: a lap's ink at the most
            let fish = s.parts_left().max(1) as f32;
            k.stand = 8.0;
            k.needs = fish * 15.0 + SHOT_SETTLE;
            k.ink = 0.2;
            k.opens = match beh {
                4..=7 => {
                    let all = fish_approach();
                    let f = &all[usize::from(beh - 4)..];
                    f[1..].iter().fold((f[0] - t).max(0.0), |a, b| a + b) + FISH_OPENS
                }
                8 => (FISH_OPENS - t).max(0.0),
                _ => 0.0,
            };
            k.every = if beh == 5 { 1.0e6 } else { 0.0 };
            k.lasts = 1.0e6;
        }
        KIND_BIG_SHOT => {
            k.stand = 10.0;
            k.needs = shots + SHOT_SETTLE;
            k.ink = (shots / gun::shot_frames() * gun::shot_ink()).min(1.0);
        }
        KIND_SCRAPPER => {
            // Stopped from the front, gone round, its driver from behind
            k.comes = 0.125;
            k.follows = true;
            k.stand = 8.0;
            k.needs = 120.0 + shots;
            // Down, its window is open now for what it has left, and only its driver to kill, from
            // behind, the way round to there taken: missed, it gets up and is stopped again from
            // the front, a stop's frames later
            if beh == crate::tactics::SCRAPPER_DOWNED {
                let left = (crate::tactics::SCRAPPER_DOWN_FRAMES - t)
                    .max(crate::tactics::SCRAPPER_DOWN_MORE);
                let driver = s.raw.hp[0].max(0) as f32 / gun::shot_damage() * gun::shot_frames();
                k.opens = 0.0;
                k.lasts = left;
                k.every = left + 120.0 + crate::tactics::SCRAPPER_DOWN_FRAMES;
                k.needs = driver + SHOT_SETTLE + k.stand * crate::tactics::REAR_ROUND_ARC / SPEED;
                k.ink = driver / gun::shot_frames() * gun::shot_ink();
                k.waits = left;
            }
        }
        KIND_MAWS => {
            // After the feet under the ground, up within 60 frames of them: a bomb
            k.comes = 0.154;
            k.follows = true;
            k.stand = 4.0;
            k.after_arrival = 60.0;
            k.needs = 20.0;
            k.ink = BOMB_INK;
        }
        KIND_DRIZZLER => {
            // Its inside, bare all through each of its two shots a landing
            k.stand = 7.0;
            k.every = 386.0;
            (k.opens, k.lasts) = crate::bosslaw::Drizzler::of_row(beh, t).opens();
        }
        KIND_FLIPPER => {
            // Its ring painted, then down for 155: a round. Once its throw is under way the ring's place is fixed, and its eggs come down there
            k.comes = 0.05;
            k.follows = !matches!(beh, 4..=9);
            k.stand = 8.0;
            k.needs = 350.0;
            k.ink = 0.5;
            if matches!(beh, 4..=7) && finite(s.raw.aim) {
                k.place = s.raw.aim;
            }
            // Its throws keep time, wherever the feet are, and each ring is put down where they are
            // then
            k.ring_in = match beh {
                0 | 8 => Some((FLIPPER_SETS_OFF - t).max(0.0)),
                9 => Some((FLIPPER_GETS_UP - t).max(0.0)),
                255 => Some((FLIPPER_SHOWS - t).max(0.0)),
                _ => None,
            };
        }
        KIND_EEL => {
            // Round to its tail with its head after the feet
            k.comes = 0.05;
            k.follows = true;
            k.stand = 10.0;
            k.needs = 300.0 + shots;
        }
        KIND_SNATCHER => {
            k.comes = 0.09;
            k.stand = 8.0;
            k.needs = 3.0 * gun::shot_frames() + SHOT_SETTLE;
            k.ink = 3.0 * gun::shot_ink();
            // The eggs it took, which fall where it dies, and the one it is after while it has none
            k.eggs = f32::from(s.carries.max(1));
        }
        _ => return None,
    }
    // Its stand within what the gun held reaches
    k.stand = k.stand.min((gun::reach() - STAND_SHORT_OF_REACH).max(1.0));
    Some(k)
}

/// An order of tasks being reckoned
#[derive(Clone)]
struct Order {
    t: f32,
    at: [f32; 3],
    ink: f32,
    holding: bool,
    banked: f32,
    /// How likely it is to get this far: each kill on the way may be what ends it, or not come off
    odds: f32,
    killed: u32,
    taken: u32,
    /// Eggs a kill of it has brought down, where
    down: Vec<[f32; 3]>,
    tasks: Vec<Task>,
}

impl Order {
    /// What it is worth as it stands: what is banked, and what lies nearer home less than that
    fn worth(&self, basket: [f32; 3]) -> f32 {
        let lying = |q: [f32; 3]| LYING * (1.0 - flat(q, basket).min(LYING_FAR) / LYING_FAR);
        let mut worth = self.down.iter().map(|q| lying(*q)).sum::<f32>();
        if self.holding {
            worth += lying(self.at) + LYING * 0.5;
        }
        self.banked + worth * self.odds - self.t * TIME
    }
}

/// What a place's ground is worth painted, for later: by the basket, on the ways round the stage, and more for the enemy's ink over bare
pub(crate) fn ground_worth(
    nav: &crate::nav::Nav,
    q: [f32; 3],
    basket: [f32; 3],
    owner: Owner,
) -> f32 {
    let mut worth = 1.0 + PAINT_BY_BASKET * (1.0 - flat(q, basket) / PAINT_BASKET_FAR).max(0.0);
    if nav.on_a_round(q) {
        worth += PAINT_ON_A_ROUND;
    }
    if owner == Owner::Enemy {
        worth *= PAINT_ENEMY_WORTH;
    }
    worth
}

/// Frames along the ground between two places
fn way(a: [f32; 3], b: [f32; 3]) -> f32 {
    flat(a, b) * DETOUR / SPEED
}

/// What a plan knows of the world
struct Scene {
    basket: [f32; 3],
    home: [f32; 3],
    /// Where a ring thrown where the feet are is waited for
    ring_lure: [f32; 3],
    time: f32,
    kills: Vec<Kill>,
    /// Route estimates from `me`, indexed by kill, empty without navigation.
    eggs: Vec<[f32; 3]>,
    comers: Vec<[f32; 3]>,
    /// Fish Sticks' axes on the ground, which are no part of the map: what lies on one's top is got by its climb
    columns: Vec<[f32; 3]>,
    /// How much the first way costs on top, by where it goes
    me: [f32; 3],
    /// Frames a job lives at this level, for how much later counts for less
    life: f32,
    /// How often a kill set out for comes off at this level
    kill_odds: f32,
}

impl Scene {
    /// The Fish Stick whose top a place is on, if any
    fn top_of(&self, q: [f32; 3]) -> Option<[f32; 3]> {
        self.columns.iter().copied().find(|a| {
            flat(*a, q) < crate::tactics::PILLAR_ON_TOP
                && q[1] >= a[1] + crate::tactics::PILLAR_TOP - COLUMN_UNDER
        })
    }

    /// What getting an egg at a place takes over the way there, for feet at another: up a Fish
    /// Stick's top it is its climb, the paint's ink waited for at its foot, unless they are up
    /// there already. A frames and the tank after; the plan had the way to under it, and three eggs
    /// on a top were a walk away
    fn climb_to(&self, from: [f32; 3], e: [f32; 3], ink: f32) -> (f32, f32) {
        match self.top_of(e) {
            Some(axis) if self.top_of(from) != Some(axis) => {
                let wait = (crate::tactics::CLIMB_INK - ink).max(0.0) / INK_SWIM;
                (
                    wait + PILLAR_CLIMB,
                    (ink + wait * INK_SWIM - PILLAR_CLIMB_INK).max(0.0),
                )
            }
            _ => (0.0, ink),
        }
    }

    /// The crowd on the way from the feet to a place, in frames
    fn crowd_on(&self, to: [f32; 3]) -> f32 {
        let (a, along) = (self.me, flat(self.me, to));
        let dir = toward(a, to);
        self.comers
            .iter()
            .filter(|c| {
                let (dx, dz) = (c[0] - a[0], c[2] - a[2]);
                let on = (dx * dir[0] + dz * dir[1]).clamp(0.0, along);
                let (ax, az) = (dx - dir[0] * on, dz - dir[1] * on);
                ax.hyp(az) < CROWD_NEAR
            })
            .count() as f32
            * CROWD_FRAMES
    }

    /// An order with one task more. Replaying a proposed order must also reach
    /// targets that the ordinary beam drops by distance.
    fn go_on(&self, o: &Order, out: &mut Vec<Order>) {
        if o.holding {
            let mut n = o.clone();
            let off = flat(n.at, self.basket);
            let by_foot = (off - BANK_NEAR).max(0.0) * DETOUR / CARRY;
            let throws = (THROW_FROM..=THROW_TILL).contains(&off) && n.ink >= THROW_INK;
            let takes = if throws {
                THROW_TAKES.min(by_foot)
            } else {
                by_foot
            };
            if throws && THROW_TAKES < by_foot {
                n.ink -= THROW_INK;
            } else {
                // An in-range deposit leaves the route origin unchanged, even
                // when the basket's placement is above the player's feet.
                let to = toward(n.at, self.basket);
                let walked = (off - BANK_NEAR).max(0.0);
                n.at = [
                    n.at[0] + to[0] * walked,
                    self.basket[1],
                    n.at[2] + to[1] * walked,
                ];
            }
            n.t += takes;
            if n.t <= self.time {
                n.holding = false;
                n.banked += n.odds * (-n.t / self.life).exp();
                n.ink = (n.ink + takes * INK_SWIM).min(1.0);
                n.tasks.push(Task::Bank);
                out.push(n);
            }
            // A proposed kill can precede the bank. The egg stays on the
            // player's back throughout it and prevents another pickup.
            return;
        }
        // The nearest eggs, those there are and those a kill of this order has brought down
        let mut eggs: Vec<(f32, usize, [f32; 3], bool)> = self
            .eggs
            .iter()
            .enumerate()
            .filter(|(i, _)| o.taken & (1 << i) == 0)
            .map(|(i, e)| (way(o.at, *e), i, *e, false))
            .chain(
                o.down
                    .iter()
                    .enumerate()
                    .map(|(i, e)| (way(o.at, *e), i, *e, true)),
            )
            .collect();
        eggs.sort_by(|a, b| a.0.total_cmp(&b.0));
        let egg_limit = if o.holding { 0 } else { EGGS_TRIED };
        for (takes, i, e, down) in eggs.into_iter().take(egg_limit) {
            let mut n = o.clone();
            n.t += takes
                + if o.tasks.is_empty() {
                    self.crowd_on(e)
                } else {
                    0.0
                };
            n.ink = (n.ink + takes * INK_SWIM).min(1.0);
            let (climb, ink) = self.climb_to(o.at, e, n.ink);
            n.t += climb;
            n.ink = ink;
            n.at = e;
            n.holding = true;
            if down {
                n.down.remove(i);
            } else {
                n.taken |= 1 << i;
                n.tasks.push(Task::Fetch(e));
            }
            if down {
                n.tasks.push(Task::Fetch(e));
            }
            if n.t <= self.time {
                out.push(n);
            }
        }
        let mut kills: Vec<(f32, usize)> = self
            .kills
            .iter()
            .enumerate()
            .filter(|(i, _)| o.killed & (1 << i) == 0)
            .map(|(i, k)| (way(o.at, k.place), i))
            .collect();
        kills.sort_by(|a, b| a.0.total_cmp(&b.0));
        let kill_limit = KILLS_TRIED;
        for (_, i) in kills.into_iter().take(kill_limit) {
            let k = &self.kills[i];
            // What throws its ring where the feet are: killed where they are when it throws, or at the basket's edge if they are there by
            // then, or on the way there, its eggs down wherever that is (its next dive follows the feet, so they can be at the basket for it)
            if let Some(ring_in) = k.ring_in {
                let mut throw = ring_in;
                while throw < o.t {
                    throw += FLIPPER_ROUND;
                }
                self.killing(o, k, i, throw, Task::Kill(k.key), o.at, o.at, out, 0.0);
                let crowd = if o.tasks.is_empty() {
                    self.crowd_on(self.ring_lure)
                } else {
                    0.0
                };
                let walk = way(o.at, self.ring_lure) + crowd;
                let gone = ((throw - o.t) / walk.max(1.0)).min(1.0);
                let down = [
                    o.at[0] + (self.ring_lure[0] - o.at[0]) * gone,
                    o.at[1] + (self.ring_lure[1] - o.at[1]) * gone,
                    o.at[2] + (self.ring_lure[2] - o.at[2]) * gone,
                ];
                if flat(down, o.at) > 1.0 {
                    let walked = walk.min(throw - o.t);
                    self.killing(o, k, i, throw, Task::Lure(k.key), down, down, out, walked);
                }
                continue;
            }
            // Go to its place, or to it: it meets the feet part of the way if it comes
            let speed = SPEED / DETOUR;
            let (walk, to) = match k.at {
                Some(q) => (flat(o.at, q) / speed, q),
                None => (
                    (flat(o.at, k.place) - k.stand).max(0.0) / (speed + k.comes),
                    k.place,
                ),
            };
            let crowd = if o.tasks.is_empty() {
                self.crowd_on(to)
            } else {
                0.0
            };
            // Not before it is there to be met: what the feet do till then costs its kill nothing
            let there = (o.t + walk + crowd).max(k.arrives);
            self.killing(o, k, i, there, Task::Kill(k.key), k.place, o.at, out, walk);
            // Or wait for it by the basket, for what comes
            if k.follows && flat(k.place, self.home) > k.stand {
                let walk = way(o.at, self.home);
                let crowd = if o.tasks.is_empty() {
                    self.crowd_on(self.home)
                } else {
                    0.0
                };
                let its = k.waits + (flat(k.place, self.home) - k.stand).max(0.0) / k.comes;
                // What waits on a coming of its own, an Eel's driver, comes meanwhile, from now, whatever the order has first
                let there = if k.arrives > 0.0 {
                    (o.t + walk + crowd).max(its).max(k.arrives)
                } else {
                    o.t + (walk + crowd).max(its)
                };
                let to = toward(self.home, k.place);
                let place = [
                    self.home[0] + to[0] * k.stand,
                    self.home[1],
                    self.home[2] + to[1] * k.stand,
                ];
                // What goes there by itself goes there meanwhile, whatever the order has first, and it comes down by the basket
                let (there, place) = match k.flies {
                    Some(leaves) => {
                        let to = toward(self.basket, k.place);
                        let its =
                            leaves + (flat(k.place, self.basket) - LID_ENDS_OFF).max(0.0) / k.comes;
                        (
                            (o.t + walk + crowd).max(its),
                            [
                                self.basket[0] + to[0] * LID_ENDS_OFF,
                                self.basket[1],
                                self.basket[2] + to[1] * LID_ENDS_OFF,
                            ],
                        )
                    }
                    None => (there, place),
                };
                self.killing(
                    o,
                    k,
                    i,
                    there,
                    Task::Lure(k.key),
                    place,
                    self.home,
                    out,
                    walk,
                );
            }
        }
    }

    /// An order with a kill done, if it is done in the time and has the ink
    #[allow(clippy::too_many_arguments)]
    fn killing(
        &self,
        o: &Order,
        k: &Kill,
        i: usize,
        there: f32,
        task: Task,
        down_at: [f32; 3],
        from: [f32; 3],
        out: &mut Vec<Order>,
        walked: f32,
    ) {
        let mut ink = (o.ink + walked * INK_SWIM).min(1.0);
        // What the tank lacks still, made up in our ink at the same rate whether the feet go on or sit
        let wait = ((k.ink - ink).max(0.0)) / INK_SWIM;
        let done = done_at(k, there + wait);
        if done > self.time {
            return;
        }
        ink = (ink + wait * INK_SWIM - k.ink).clamp(0.0, 1.0);
        let mut n = o.clone();
        n.t = done;
        n.ink = ink;
        n.killed |= 1 << i;
        n.odds *= self.kill_odds;
        n.at = if let Some(q) = k.at.filter(|_| matches!(task, Task::Kill(_))) {
            q
        } else if flat(from, down_at) < k.stand {
            from
        } else {
            let to = toward(down_at, from);
            [
                down_at[0] + to[0] * k.stand,
                down_at[1],
                down_at[2] + to[1] * k.stand,
            ]
        };
        let eggs = k.eggs.round() as usize;
        // A Fish Stick's come down on its top, up off the ground, which the next fetch climbs to
        let down_at = if k.eggs_on_top {
            [
                down_at[0],
                down_at[1] + crate::tactics::PILLAR_TOP + crate::tactics::EGG_OVER_TOP,
                down_at[2],
            ]
        } else {
            down_at
        };
        n.down.extend(core::iter::repeat_n(down_at, eggs));
        if k.eggs < 1.0 {
            n.banked += k.eggs * n.odds;
        }
        // What it costs while it lives, from when it would be at the feet anyway: met sooner, out
        // where it is, it is had no sooner for that, its bites only beginning there
        let sooner = (k.harmless.min(self.time) - there).max(0.0);
        n.banked += k.threat * ((self.time - done).max(0.0) - sooner).max(0.0) * n.odds;
        n.tasks.push(task);
        out.push(n);
    }

    /// The best order of tasks there is, and the best with each first task
    fn best(&self, start: Order) -> (Order, Vec<(Task, f32)>) {
        let mut beam = vec![start.clone()];
        let mut best = start;
        let mut firsts: Vec<(Task, f32)> = Vec::new();
        let basket = self.basket;
        for _ in 0..DEPTH {
            let mut next = Vec::with_capacity(BEAM * 8);
            for o in &beam {
                self.go_on(o, &mut next);
            }
            // Score all prefixes by the same worth, including the value of
            // eggs actually dropped on a kill and any continuation to the bank.
            if next.is_empty() {
                break;
            }
            for o in &next {
                let worth = o.worth(basket);
                if worth > best.worth(basket) {
                    best = o.clone();
                }
                if let Some(first) = o.tasks.first() {
                    match firsts.iter_mut().find(|(t, _)| t == first) {
                        Some((_, w)) => *w = w.max(worth),
                        None => firsts.push((*first, worth)),
                    }
                }
            }
            // The best, and no more than half of them with one first task: a kill's eggs lying count for more at first
            // than one banked, and what starts with that would be gone before it had got anywhere
            next.sort_by(|a, b| b.worth(basket).total_cmp(&a.worth(basket)));
            let mut kept: Vec<Order> = Vec::with_capacity(BEAM);
            for o in next {
                let same = kept
                    .iter()
                    .filter(|k| k.tasks.first() == o.tasks.first())
                    .count();
                if same < BEAM / 2 {
                    kept.push(o);
                    if kept.len() == BEAM {
                        break;
                    }
                }
            }
            beam = kept;
        }
        (best, firsts)
    }
}

impl crate::brain::Brain {
    /// Make the plan again, when it is time or its first task has gone
    pub(crate) fn plan_schedule(&mut self, w: &World) {
        self.plan_tasks(w);
        self.plan_paint(w);
        self.plan_ground(w);
    }

    /// The ground's frames to the plan's first task's place, made again when the place moves or the ground's ink has had time to
    fn plan_ground(&mut self, w: &World) {
        let Some(place) = self.plan_first(w).map(|p| p.place) else {
            self.plan_ground = None;
            return;
        };
        if self.plan_ground.as_ref().is_some_and(|(_, q, f)| {
            flat(*q, place) < PLAN_GROUND_SAME && w.f < f + PLAN_GROUND_EVERY
        }) {
            return;
        }
        let f = w.f;
        let paint = &self.paint;
        let Some(nav) = self.nav.as_mut() else {
            return;
        };
        let (ox, oz, cell, nx, nz) = (
            nav.grid.ox,
            nav.grid.oz,
            nav.grid.cell,
            nav.grid.nx,
            nav.grid.nz,
        );
        let mut times = vec![f32::INFINITY; nx * nz];
        let speed = |q: [f32; 3]| match paint.owner(q[0], q[2], f).0 {
            crate::paint::Owner::Ours => crate::brain::SWIM,
            crate::paint::Owner::Enemy => crate::brain::WADE_TAPPED,
            crate::paint::Owner::Neither => crate::brain::WALK,
        };
        nav.spread(
            place,
            PLAN_GROUND_LOOK,
            true,
            &speed,
            &|_, _| true,
            &mut |q, t| {
                let (ix, iz) = (((q[0] - ox) / cell) as usize, ((q[2] - oz) / cell) as usize);
                if ix < nx && iz < nz {
                    let i = iz * nx + ix;
                    times[i] = times[i].min(t);
                }
            },
        );
        self.plan_ground = Some((alloc::sync::Arc::new(times), place, f));
    }

    /// Frames from a place to the plan's first task's, by [`Self::plan_ground`]: none where it was not reached
    pub(crate) fn to_plan(&self, q: [f32; 3]) -> Option<f32> {
        let (times, _, _) = self.plan_ground.as_ref()?;
        let nav = self.nav.as_ref()?;
        let (ix, iz) = nav.grid.cell_of(q[0], q[2])?;
        times
            .get(iz * nav.grid.nx + ix)
            .copied()
            .filter(|t| t.is_finite())
    }

    /// The next boss, in frames, as far as anything says: before GO, GO
    fn next_boss_in(&self, w: &World) -> f32 {
        if w.before_go() {
            let spent = self.first_f.map_or(0, |f0| w.f - f0) as f32;
            return (BEFORE_GO - spent).max(0.0);
        }
        let frames = self.spawns.frames(w.wave.max(0) as usize);
        if frames.is_empty() {
            return NO_SCHEDULE;
        }
        let gone = (WAVE_FRAMES - w.timer).max(0) as u32;
        frames
            .iter()
            .find(|a| **a > gone)
            .map_or(w.timer.max(0) as f32, |a| (*a - gone) as f32)
    }

    /// A boss as this player has it to do, by the gun in hand and who is nearer. A Fish Stick no
    /// shot gets to from off it is climbed, and left when it
    /// cannot be climbed either: a brush stood 970 frames under one's rain. What a teammate is
    /// nearer counts for less: two guns on one boss is one player not on the next, and it is still
    /// there to go to when nothing else is
    fn kill_from_here(&self, w: &World, s: &Foe) -> Option<Kill> {
        let mut k = kill_of(s)?;
        k.at = self.place_of(s);
        self.kept_down(w, s, &mut k);
        // The plan's kills go in that order of their own
        k.threat = live_cost(s.raw.kind, w.tide) / 60.0;
        // An Eel is had as its driver comes by the place it is shot from, its stand or the feet where it has none, and no sooner: then its
        // shots, the way round its body to its driver being that driver's coming
        if s.raw.kind == KIND_EEL {
            k.arrives = Self::eel_arrives(s, k.at.unwrap_or(w.pos()), k.stand);
            k.harmless = harmless(s, w.pos());
            k.needs =
                s.hp_all().max(0) as f32 / gun::shot_damage() * gun::shot_frames() + SHOT_SETTLE;
        }
        if s.raw.kind == KIND_PILLAR
            && !self
                .fish_stand
                .is_some_and(|c| flat(c.axis, crate::tactics::landing_of(s).unwrap_or(s.pos)) < 1.0)
        {
            // A place to paint it from, or a side that needs none
            let on_top = [s.pos[0], s.pos[1] + crate::tactics::PILLAR_TOP, s.pos[2]];
            let going = self.column_going(w, on_top);
            if going.is_none() {
                self.column_plan.filter(|c| flat(c.axis, s.pos) < 1.0)?;
            }
            k.at = k.at.or(going.map(|up| up.base));
            let fish = s.parts_left().max(1) as f32;
            k.stand = PILLAR_TOP_STAND;
            k.needs = PILLAR_CLIMB + fish * PILLAR_CLIMBED_FISH;
            k.ink = PILLAR_CLIMB_INK;
        }
        let mine = flat(s.pos, w.pos());
        if w.mates_up().any(|m| {
            let theirs = flat(s.pos, m.position);
            theirs < MATE_ON_IT && theirs + MATE_NEARER < mine
        }) {
            k.eggs *= MATE_LEAVES;
            k.threat *= MATE_LEAVES;
        }
        Some(k)
    }

    /// A boss's kill in plain numbers ([`KillFacts`]): as this player has it to do ([`Brain::kill_from_here`]), or as it stands where the
    /// plan has no way to it, its window and eggs the same
    ///
    /// [`Brain::kill_from_here`]: crate::brain::Brain
    pub(crate) fn kill_facts(&self, w: &World, s: &Foe) -> Option<KillFacts> {
        let k = self.kill_from_here(w, s).or_else(|| kill_of(s))?;
        Some(KillFacts {
            place: k.place,
            opens: k.opens,
            lasts: k.lasts,
            arrives: k.arrives,
            eggs: k.eggs,
        })
    }

    /// A downed Scrapper's window runs 240 frames from its last hit, and the feet there keep it
    /// down with a tap as long as the kill takes (`tactics::scrapper_down_left`,
    /// `SCRAPPER_TAP_AT`): got to before it runs out, the kill is done in it
    fn kept_down(&self, w: &World, s: &Foe, k: &mut Kill) {
        // A Snatcher off with eggs is cut as it passes the basket: shot from a stand by it in the frames it is in reach from there, once, its
        // eggs (as many as it took) coming down by the basket
        if let Some(cut) = w.basket.and_then(|b| snatcher_cut(s, b)) {
            k.place = cut.at;
            k.at = Some(cut.stand);
            k.comes = 0.0;
            k.stand = 1.0;
            k.arrives = cut.from;
            k.opens = cut.from;
            k.lasts = (cut.to - cut.from).max(1.0);
            k.every = 1.0e6;
            k.eggs = f32::from(s.carries.max(1));
        }
        if s.raw.kind == KIND_SCRAPPER && s.raw.behaviour_state == crate::tactics::SCRAPPER_DOWNED {
            let left = self.scrapper_down_left(w, s);
            k.lasts = left + k.needs;
            k.every = k.lasts + 120.0 + crate::tactics::SCRAPPER_DOWN_FRAMES;
            k.waits = left;
        }
    }

    /// Frames from now before an Eel's driver can be within so far of the place its kill is had
    /// from, whatever the feet do: its head's way there and the driver's way behind the head, as
    /// the crow flies, at the head's speed along its track, after its tail has stayed where it rose
    /// while its body comes out ([`crate::danger::eel_tail_still`])
    pub(crate) fn eel_arrives(s: &Foe, at: [f32; 3], within: f32) -> f32 {
        let behind = if finite(s.raw.aim) {
            flat(s.pos, s.raw.aim)
        } else {
            0.0
        };
        crate::danger::eel_tail_still(s)
            + ((flat(s.pos, at) - within).max(0.0) + behind) / crate::danger::EEL_SPEED
    }

    /// The place a boss is done from, where the place comes before the going: for a plan and a task to agree
    fn place_of(&self, s: &Foe) -> Option<[f32; 3]> {
        match s.raw.kind {
            KIND_FLYFISH => self.stands.get("flyfish").copied(),
            KIND_DRIZZLER => self.stands.get("drizzler").copied(),
            KIND_STINGER => self.stands.get("stinger").copied(),
            KIND_STEELHEAD => self
                .steel_stand
                .filter(|r| r.key == s.key())
                .map(|r| r.stand),
            KIND_PILLAR => self
                .fish_stand
                .filter(|c| flat(c.axis, crate::tactics::landing_of(s).unwrap_or(s.pos)) < 1.0)
                .map(|c| c.stand)
                .or_else(|| {
                    self.column_plan
                        .filter(|c| flat(c.axis, s.pos) < 1.0)
                        .map(|c| c.stand)
                }),
            KIND_EEL => self
                .eel_climb
                .as_ref()
                .map(|c| c.top)
                .or_else(|| self.eel_stand.map(|p| p.goal)),
            _ => None,
        }
    }

    /// The time to spare before the plan's first task has to start, frames
    fn time_to_spare(&self, w: &World) -> f32 {
        let due = self.next_boss_in(w);
        if w.before_go() {
            return due;
        }
        // Eggs coming down are the plan's next thing, though not yet in it
        let wait = EGG_WAIT;
        if w.eggs
            .iter()
            .any(|e| crate::geom::finite(e.position) && e.state != wait)
        {
            return 0.0;
        }
        let due = due + BOSS_COMES;
        let p = w.pos();
        let kill = |key: &(u16, u16)| {
            w.foes
                .iter()
                .find(|s| s.key() == *key)
                .and_then(|s| self.kill_from_here(w, s))
        };
        match self.schedule.tasks.first() {
            None => due,
            Some(Task::Kill(key)) => kill(key).map_or(0.0, |k| {
                let there = match k.at {
                    Some(q) => flat(p, q) / (SPEED / DETOUR),
                    None => (flat(p, k.place) - k.stand).max(0.0) / (SPEED / DETOUR + k.comes),
                };
                paint_before(&k, there).min(due.max(0.0))
            }),
            Some(Task::Lure(key)) => kill(key).map_or(0.0, |k| {
                if let Some(ring_in) = k.ring_in {
                    let to = self.ring_lure_place(w).unwrap_or(self.home);
                    return (ring_in - way(p, to)).clamp(0.0, due.max(0.0));
                }
                let its = k.flies.unwrap_or(0.0)
                    + (flat(k.place, self.home) - k.stand).max(0.0) / k.comes.max(0.01);
                (its - way(p, self.home)).clamp(0.0, due.max(0.0))
            }),
            _ => 0.0,
        }
    }

    /// Whether to paint, and where: see [`PaintTask`]
    fn plan_paint(&mut self, w: &World) {
        let spare = self.time_to_spare(w);
        if spare < PAINT_SPARE_LEAST || w.held > 0 || self.last_fill(w) {
            self.schedule.paint = None;
            return;
        }
        let until = w.f + spare as u64;
        let kept = self.schedule.paint;
        if let Some(task) = self.schedule.paint.as_mut()
            && w.f < task.made_f + PAINT_EVERY
        {
            task.until = until;
            return;
        }
        // Nothing has gone where it stood to paint: no shot gets there from where the feet end up
        let found = self.paint_place(w, spare, kept.map(|k| k.at));
        if let (Some(old), Some((at, worth))) = (kept, found)
            && flat(old.at, at) < 1.0
            && flat(old.at, w.pos()) <= PAINT_ARRIVE + 1.0
            && worth >= old.worth * PAINT_GOES
        {
            self.schedule
                .paint_left
                .push((old.at, w.f + PAINT_LEFT_FOR));
        }
        self.schedule.paint_left.retain(|(_, f)| w.f < *f);
        self.schedule.paint = found.map(|(at, worth)| PaintTask {
            at,
            until,
            made_f: w.f,
            worth,
        });
    }

    /// Where the ground most wants painting for the time to go there: by block, what is not ours among what the feet can
    /// get to and back from in the time, what lies round it counting too, since a shot goes 10 units and paints all its way
    fn paint_place(
        &mut self,
        w: &World,
        spare: f32,
        kept: Option<[f32; 3]>,
    ) -> Option<([f32; 3], f32)> {
        let basket = w.basket?;
        let (p, f) = (w.pos(), w.f);
        // A Lid on its way home by itself stops 14 from the feet, wherever they are: paint keeps
        // off its way
        let flying = self.schedule.tasks.iter().find_map(|t| match t {
            Task::Lure(key) => w
                .foes
                .iter()
                .find(|s| s.key() == *key && kill_of(s).is_some_and(|k| k.flies.is_some()))
                .map(|s| s.pos),
            _ => None,
        });
        let limit = ((spare - PAINT_TAKES) * 0.5).clamp(PAINT_LOOK_LEAST, PAINT_LOOK_MOST);
        let paint = &self.paint;
        let nav = self.nav.as_mut()?;
        let speed = |q: [f32; 3]| match paint.owner(q[0], q[2], f).0 {
            Owner::Ours => SWIM,
            Owner::Enemy => WADE_TAPPED,
            Owner::Neither => WALK,
        };
        let mut places: Vec<([f32; 3], f32)> = Vec::new();
        nav.spread(p, limit, false, &speed, &|_, _| true, &mut |q, t| {
            places.push((q, t))
        });
        let nav = self.nav.as_ref()?;
        // By block: what it holds, and the frames to the nearest of it and where that is
        let mut blocks: BTreeMap<(i32, i32, i32), Block> = BTreeMap::new();
        for (q, t) in places {
            if !nav.grid.takes_ink(q[0], q[1], q[2], nav.water)
                || nav.is_shore(q[0], q[2])
                || flying.is_some_and(|l| off_segment(q, l, basket) < LID_STOPS_AT + LURE_MARGIN)
            {
                continue;
            }
            let owner = paint.owner(q[0], q[2], f).0;
            if owner == Owner::Ours {
                continue;
            }
            let worth = ground_worth(nav, q, basket, owner);
            let key = (
                (q[0] / PAINT_BLOCK).floor() as i32,
                (q[2] / PAINT_BLOCK).floor() as i32,
                (q[1] / PAINT_BLOCK_HIGH).floor() as i32,
            );
            let block = blocks.entry(key).or_insert((0.0, f32::MAX, q));
            block.0 += worth;
            if t < block.1 {
                block.1 = t;
                block.2 = q;
            }
        }
        let mut best: Option<(f32, [f32; 3], f32)> = None;
        for (key, (worth, t, at)) in &blocks {
            if self
                .schedule
                .paint_left
                .iter()
                .any(|(q, until)| f < *until && flat(*q, *at) < PAINT_BLOCK)
            {
                continue;
            }
            let round: f32 = (-1..=1)
                .flat_map(|dx| (-1..=1).map(move |dz| (dx, dz)))
                .filter(|d| *d != (0, 0))
                .filter_map(|(dx, dz)| blocks.get(&(key.0 + dx, key.1 + dz, key.2)))
                .map(|b| b.0)
                .sum();
            let all = *worth + 0.5 * round;
            if all < PAINT_WORTH_LEAST {
                continue;
            }
            let mut score = all / (*t + PAINT_TAKES);
            if kept.is_some_and(|k| flat(k, *at) < PAINT_BLOCK) {
                score *= PAINT_KEPT;
            }
            if best.is_none_or(|b| score > b.0) {
                best = Some((score, *at, all));
            }
        }
        best.map(|(_, at, all)| (at, all))
    }

    /// The plan's tasks, when it is time or the first has gone
    fn plan_tasks(&mut self, w: &World) {
        if w.before_go() {
            let (paint, paint_left) = (
                self.schedule.paint,
                core::mem::take(&mut self.schedule.paint_left),
            );
            self.schedule = Schedule {
                paint,
                paint_left,
                ..Schedule::default()
            };
            return;
        }
        let lying = w
            .eggs
            .iter()
            .filter(|e| crate::world::egg_to_get(e))
            .count();
        // More eggs than the plan was made with: they were not in it, and what was first may be no match for them
        let new_eggs = lying > self.schedule.lying;
        let gone = new_eggs
            || self.schedule.tasks.first().is_some_and(|t| match t {
                // Or down since the plan was made: it follows no more, and what was weighed against
                // luring it home is not what is there now
                Task::Kill(key) | Task::Lure(key) => !w.foes.iter().any(|s| {
                    s.alive()
                        && s.key() == *key
                        && !(s.raw.kind == KIND_SCRAPPER
                            && s.raw.behaviour_state == crate::tactics::SCRAPPER_DOWNED
                            && w.f.saturating_sub(time_in(s) as u64) > self.schedule.made_f)
                }),
                Task::Fetch(e) => !w.eggs.iter().any(|q| flat(q.position, *e) < 1.0) || w.held > 0,
                Task::Bank => w.held <= 0,
            });
        self.schedule.lying = lying;
        if !gone && self.schedule.made_f > 0 && w.f < self.schedule.made_f + EVERY {
            return;
        }
        let Some(basket) = w.basket else { return };
        let p = w.pos();
        let high = high_hazard(w);
        let scene = Scene {
            basket,
            home: if self.home[0].is_finite() {
                self.home
            } else {
                basket
            },
            ring_lure: self.ring_lure_place(w).unwrap_or(basket),
            time: (w.timer.max(0) as f32).min(LOOKS),
            kills: w
                .foes
                .iter()
                .filter(|s| s.alive())
                .filter_map(|s| self.kill_from_here(w, s))
                .take(16)
                .collect(),
            eggs: w
                .eggs
                .iter()
                .filter(|e| crate::geom::finite(e.position) && crate::world::egg_to_get(e))
                .map(|e| self.egg_at(e))
                .take(16)
                .collect(),
            // What is on the feet's level: a crowd under a Fish Stick's top is not on the way to an
            // egg on it
            comers: w
                .foes
                .iter()
                .filter(|s| {
                    s.alive()
                        && crate::world::is_lesser(s.raw.kind)
                        && (s.pos[1] - p[1]).abs() <= CROWD_HIGH
                })
                .map(|s| s.pos)
                .collect(),
            columns: self.pillars.clone(),
            me: p,
            life: if high { LIFE_HIGH } else { LIFE_LOW },
            kill_odds: if high { KILL_ODDS_HIGH } else { KILL_ODDS_LOW },
        };
        let start = Order {
            t: 0.0,
            at: p,
            ink: w.me.ink,
            holding: w.held > 0,
            banked: 0.0,
            odds: 1.0,
            killed: 0,
            taken: 0,
            down: Vec::new(),
            tasks: Vec::new(),
        };
        let (best, firsts) = scene.best(start.clone());
        let late = scene.best(Order {
            t: DELAY_PROBE,
            ..start
        });
        self.schedule.delay_price =
            ((best.worth(basket) - late.0.worth(basket)) / DELAY_PROBE).max(0.0);
        // Stays with what it is at unless another is plainly better
        let worth = best.worth(basket);
        if !gone
            && let Some(now) = self.schedule.tasks.first()
            && let Some((_, kept)) = firsts.iter().find(|(t, _)| same_task(t, now, w))
            && best.tasks.first().is_some_and(|t| !same_task(t, now, w))
            && worth < kept + KEEP
        {
            self.schedule.made_f = w.f;
            self.schedule.eggs = *kept;
            return;
        }
        self.schedule = Schedule {
            tasks: best.tasks,
            eggs: worth,
            made_f: w.f,
            lying,
            paint: self.schedule.paint,
            paint_left: core::mem::take(&mut self.schedule.paint_left),
            delay_price: self.schedule.delay_price,
        };
    }

    /// The plan's first task, over the tactics' own order of things: what it names goes first among what is work, what else
    /// would have the feet for work waits, and shots stay what they were
    pub(crate) fn apply_schedule(&self, w: &World, all: &mut Vec<Proposal>) {
        // Time to spare: the ground comes first, and its shots are the only ones at the ground
        if self.schedule.paint.is_some() {
            for p in all.iter_mut().filter(|p| p.name != "paint_ground") {
                if p.layer == Layer::Work && p.feet != Feet::None {
                    p.layer = Layer::Prepare;
                }
                if p.shot.is_some_and(|s| s.class == GunClass::Paint) {
                    p.shot = None;
                }
            }
            return;
        }
        let Some(task) = self.schedule.tasks.first().copied() else {
            return;
        };
        let mine: &[Name] = match task {
            Task::Bank => &["carry"],
            Task::Fetch(_) => &["fetch", "climb", "climb_top"],
            Task::Kill(key) | Task::Lure(key) => {
                let Some(s) = w.foes.iter().find(|s| s.key() == key) else {
                    return;
                };
                let its = kill_of(s);
                // Brought home, until it is here: a Steelhead until it turns to throw, whatever keeps off it having failed by then
                if matches!(task, Task::Lure(_))
                    && its.is_some_and(|k| k.follows)
                    && (its.is_some_and(|k| k.flies.is_some() || k.ring_in.is_some())
                        || (s.raw.kind != KIND_LID
                            && flat(s.pos, w.pos()) > its.map_or(0.0, |k| k.stand) + LURE_DONE))
                {
                    // Home, and the ground there made ours, until it is here
                    self.lure_home(w, s, all);
                    return;
                }
                names_of(s.raw.kind)
            }
        };
        let is_work = |p: &Proposal| matches!(p.layer, Layer::Work | Layer::Prepare | Layer::Fight);
        let mut found = false;
        for p in all.iter_mut() {
            if mine.contains(&p.name) {
                found = true;
                if is_work(p) {
                    p.layer = Layer::Work;
                    p.value += PLAN_VALUE;
                }
            } else if p.layer == Layer::Work && p.feet != Feet::None {
                // Its shots go on, its feet wait
                p.layer = Layer::Prepare;
            }
        }
        // Nothing of the task's own yet: toward it, for it is out of what its tactic looks at. What
        // puts its ring down where the feet are is not gone to
        if !found
            && let Task::Kill(key) = task
            && let Some(s) = w.foes.iter().find(|s| s.key() == key)
            && kill_of(s).is_none_or(|k| k.ring_in.is_none())
        {
            let stand = kill_of(s).map_or(9.0, |k| k.stand);
            // There already, it has nothing for the feet to do: what else there is has them
            if self
                .place_of(s)
                .map_or(flat(s.pos, w.pos()) <= stand, |q| flat(q, w.pos()) <= 1.0)
            {
                return;
            }
            let mut i = Proposal::new(
                Layer::Work,
                PLAN_VALUE,
                "to_it",
                format!("{} at {:.0}", s.raw.kind, s.dist),
            );
            i.feet = match self.place_of(s) {
                Some(q) => Feet::To(q, 1.0),
                None => Feet::To(s.pos, stand),
            };
            i.swim = w.me.under_feet == 0;
            all.push(i);
        }
    }

    /// Where the plan's first task is
    pub(crate) fn plan_place(&self, w: &World) -> Option<[f32; 3]> {
        if let Some(task) = self.schedule.paint {
            return Some(task.at);
        }
        match self.schedule.tasks.first()? {
            Task::Bank => w.basket,
            Task::Fetch(place) => Some(*place),
            Task::Kill(key) => w.foes.iter().find(|s| s.key() == *key).map(|s| s.pos),
            Task::Lure(key) => Some(w.foes.iter().find(|s| s.key() == *key).map_or(
                self.home,
                |s| {
                    if kill_of(s).is_some_and(|k| k.follows) {
                        self.lure_place(w, s)
                    } else {
                        s.pos
                    }
                },
            )),
        }
    }

    /// Whether a task's name is that of what the plan has first
    pub(crate) fn plans_own(&self, name: Name, w: &World) -> bool {
        match self.schedule.tasks.first() {
            Some(Task::Kill(key) | Task::Lure(key)) => w
                .foes
                .iter()
                .find(|s| s.key() == *key)
                .is_some_and(|s| names_of(s.raw.kind).contains(&name)),
            _ => false,
        }
    }

    /// What the plan has first, as the look ahead weighs it: where, how near counts as there, what it is worth, and when a kill
    /// is done from a frame the feet are there
    pub(crate) fn plan_first(&self, w: &World) -> Option<PlanFirst> {
        match self.schedule.tasks.first()? {
            Task::Kill(key) | Task::Lure(key) => {
                let s = w.foes.iter().find(|s| s.key() == *key)?;
                let mut k = kill_of(s)?;
                self.kept_down(w, s, &mut k);
                Some(PlanFirst {
                    place: if matches!(self.schedule.tasks.first(), Some(Task::Lure(_)))
                        && k.follows
                    {
                        self.lure_place(w, s)
                    } else {
                        self.place_of(s).or(k.at).unwrap_or(k.place)
                    },
                    near: if k.ring_in.is_some()
                        && matches!(self.schedule.tasks.first(), Some(Task::Lure(_)))
                    {
                        RING_LURE_NEAR
                    } else {
                        k.stand
                    },
                    worth: k.eggs * KILL_EGG_SHARE,
                    delay_price: self.schedule.delay_price,
                    not_before: match (self.schedule.tasks.first(), k.flies, w.basket) {
                        (Some(Task::Lure(_)), Some(leaves), Some(b)) => {
                            leaves + (flat(k.place, b) - LID_ENDS_OFF).max(0.0) / k.comes
                        }
                        _ => 0.0,
                    },
                    kill: Some(k),
                    top: None,
                    climb: 0.0,
                    climb_ink: None,
                })
            }
            Task::Fetch(place) => {
                // Up on a Fish Stick's top: its climb, and the paint's ink by when the feet are at its foot, but for feet up there
                let p = w.pos();
                let top = self.pillars.iter().copied().find(|a| {
                    flat(*a, *place) < crate::tactics::PILLAR_ON_TOP
                        && place[1] >= a[1] + crate::tactics::PILLAR_TOP - COLUMN_UNDER
                });
                let up_there = top.is_some_and(|a| self.column_under(w) == Some(a));
                let foot = top.map(|a| {
                    self.column_plan
                        .filter(|c| flat(c.axis, a) < 1.0)
                        .map_or(a, |c| c.stand)
                });
                Some(PlanFirst {
                    place: *place,
                    near: FETCHED_FROM,
                    worth: KILL_EGG_SHARE,
                    delay_price: self.schedule.delay_price,
                    not_before: 0.0,
                    kill: None,
                    top,
                    climb: if up_there { 0.0 } else { PILLAR_CLIMB },
                    climb_ink: foot.filter(|_| !up_there).map(|q| {
                        (
                            crate::tactics::CLIMB_INK,
                            flat(p, q) * DETOUR / crate::brain::SWIM,
                        )
                    }),
                })
            }
            Task::Bank => None,
        }
    }

    /// To where what is coming is waited for
    fn lure_home(&self, w: &World, s: &Foe, all: &mut Vec<Proposal>) {
        for p in all.iter_mut() {
            if p.layer == Layer::Work && p.feet != Feet::None {
                p.layer = Layer::Prepare;
            }
        }
        let mut i = Proposal::new(
            Layer::Work,
            PLAN_VALUE,
            "lure",
            "home with it after the feet",
        );
        let at = self.lure_place(w, s);
        i.feet = Feet::To(
            at,
            if at == self.home {
                crate::brain::HOME_ARRIVE
            } else {
                1.5
            },
        );
        // Facing it, backing away, as one who sees only the picture does: what the feet answer to
        // is in view
        i.look = Some([s.pos[0], s.pos[1] + IN_VIEW_UP, s.pos[2]]);
        all.push(i);
    }

    /// What the plan has next, for a camera with nothing else to look at: it is what the feet are
    /// answering to, and one with only the picture to go by would have it in view
    pub(crate) fn plan_in_view(&self, w: &World) -> Option<[f32; 3]> {
        let key = match self.schedule.tasks.first()? {
            Task::Kill(key) | Task::Lure(key) => *key,
            _ => return None,
        };
        let s = w.foes.iter().find(|s| s.key() == key)?;
        (flat(s.pos, w.pos()) <= IN_VIEW_NEAR).then_some([
            s.pos[0],
            s.pos[1] + IN_VIEW_UP,
            s.pos[2],
        ])
    }

    /// Where what is brought home is waited for. For what goes by itself, a place clear of its way: the nearest round the basket that is
    /// further than feet stop it from any of its way there
    pub(crate) fn lure_place(&self, w: &World, s: &Foe) -> [f32; 3] {
        if kill_of(s).is_some_and(|k| k.ring_in.is_some()) {
            return self.ring_lure_place(w).unwrap_or(self.home);
        }
        let flying = kill_of(s).is_some_and(|k| k.flies.is_some());
        let (Some(b), true) = (w.basket, flying || s.raw.kind == KIND_STEELHEAD) else {
            return self.home;
        };
        let p = w.pos();
        let mut best: Option<([f32; 3], f32)> = None;
        // What walks after the feet comes as far as it can with the feet further off than it turns
        // to throw from: past the basket from it that takes it to the basket
        let off = if flying { LURE_OFF } else { LURE_OFF_WALKING };
        for k in 0..LURE_WAYS {
            let a = k as f32 * core::f32::consts::TAU / LURE_WAYS as f32;
            let q = self.on_ground([b[0] + a.cos() * off, p[1], b[2] + a.sin() * off], p[1]);
            let clear = if flying {
                off_segment(q, s.pos, b) >= LID_STOPS_AT + LURE_MARGIN
            } else {
                flat(q, s.pos) >= LURE_WALKING_KEEPS
            };
            let dry = self
                .nav
                .as_ref()
                .is_none_or(|n| n.dry_at(q) && n.grid.takes_ink(q[0], q[1], q[2], n.water));
            if clear && dry && best.is_none_or(|c| flat(p, q) < c.1) {
                best = Some((q, flat(p, q)));
            }
        }
        best.map_or(self.home, |c| c.0)
    }

    /// Where a ring thrown where the feet are is waited for: the basket's edge nearest the feet, on dry ground that takes ink
    fn ring_lure_place(&self, w: &World) -> Option<[f32; 3]> {
        let b = w.basket?;
        let p = w.pos();
        (0..LURE_WAYS)
            .map(|k| {
                let a = k as f32 * core::f32::consts::TAU / LURE_WAYS as f32;
                self.on_ground(
                    [
                        b[0] + a.cos() * RING_LURE_OFF,
                        b[1],
                        b[2] + a.sin() * RING_LURE_OFF,
                    ],
                    b[1],
                )
            })
            .filter(|q| {
                (q[1] - b[1]).abs() < 1.0
                    && self
                        .nav
                        .as_ref()
                        .is_none_or(|n| n.dry_at(*q) && n.grid.takes_ink(q[0], q[1], q[2], n.water))
            })
            .min_by(|a, c| flat(p, *a).total_cmp(&flat(p, *c)))
    }

    /// The plan in a few words of English, for the overlay
    pub fn schedule_in_words(&self, w: &World) -> String {
        let name = |t: &Task| match t {
            Task::Kill(key) | Task::Lure(key) => {
                let kind = w
                    .foes
                    .iter()
                    .find(|s| s.key() == *key)
                    .map_or("something", |s| kind_name(s.raw.kind));
                if matches!(t, Task::Lure(_)) {
                    format!("bring {kind} home")
                } else {
                    format!("kill {kind}")
                }
            }
            Task::Fetch(_) => "get an egg".to_string(),
            Task::Bank => "bank".to_string(),
        };
        if w.before_go() {
            return "paint before the wave".to_string();
        }
        let mut words: Vec<String> = self.schedule.tasks.iter().take(2).map(name).collect();
        if self.schedule.paint.is_some() {
            words.insert(0, "paint the ground".to_string());
            words.truncate(2);
        }
        if words.is_empty() {
            return "hold the ground, nothing to go for yet".to_string();
        }
        words.join(", then ")
    }

    /// The plan in a few words, for the log
    pub(crate) fn schedule_says(&self, w: &World) -> String {
        let name = |t: &Task| match t {
            Task::Kill(key) | Task::Lure(key) => {
                let kind = w
                    .foes
                    .iter()
                    .find(|s| s.key() == *key)
                    .map_or(255, |s| s.raw.kind);
                let verb = if matches!(t, Task::Lure(_)) {
                    "lure"
                } else {
                    "kill"
                };
                format!("{verb} {kind}")
            }
            Task::Fetch(_) => "fetch".to_string(),
            Task::Bank => "bank".to_string(),
        };
        let mut tasks: Vec<String> = self.schedule.tasks.iter().take(5).map(name).collect();
        if self.schedule.paint.is_some() {
            tasks.insert(0, "paint".to_string());
        }
        format!("{:.1}: {}", self.schedule.eggs, tasks.join(" "))
    }
}

/// Whether two tasks are the same one, an egg by about its place
fn same_task(a: &Task, b: &Task, w: &World) -> bool {
    match (a, b) {
        (Task::Fetch(p), Task::Fetch(q)) => flat(*p, *q) < 1.0,
        // Its next ring waited for where the feet are or at the basket is the one task, done at the one time: where the eggs come down is
        // what the sums choose by
        (Task::Kill(x) | Task::Lure(x), Task::Kill(y) | Task::Lure(y)) if x == y => {
            a == b
                || w.foes
                    .iter()
                    .find(|s| s.key() == *x)
                    .and_then(kill_of)
                    .is_some_and(|k| k.ring_in.is_some())
        }
        _ => a == b,
    }
}

/// What a kind of boss is called
fn kind_name(kind: u8) -> &'static str {
    match kind {
        KIND_STEELHEAD => "Steelhead",
        KIND_FLYFISH => "Flyfish",
        KIND_LID => "Lid",
        KIND_STINGER => "Stinger",
        KIND_PILLAR => "Fish Stick",
        KIND_BIG_SHOT => "Big Shot",
        KIND_SCRAPPER => "Scrapper",
        KIND_MAWS => "Maws",
        KIND_DRIZZLER => "Drizzler",
        KIND_FLIPPER => "Flipper",
        KIND_EEL => "Eel",
        KIND_SNATCHER => "Snatcher",
        _ => "something",
    }
}

/// What the plan's first task adds to a proposal's value, over any tactic's
pub(crate) const PLAN_VALUE: f32 = 10.0;

/// The proposals of a kind of boss
pub(crate) fn names_of(kind: u8) -> &'static [Name] {
    match kind {
        KIND_STEELHEAD => &["steelhead", "steelhead_bomb"],
        KIND_FLYFISH => &["flyfish", "flyfish_wait"],
        KIND_LID => &["lid_lure", "lid_ready", "lid_head", "lid_off"],
        KIND_STINGER => &["stinger", "stinger_beam"],
        KIND_PILLAR => &[
            "pillar",
            "pillar_shot",
            "pillar_coming",
            "pillar_top",
            "climb",
            "climb_top",
            "hunt",
        ],
        KIND_BIG_SHOT => &["big_shot"],
        KIND_SCRAPPER => &["scrapper_front", "scrapper_rear"],
        KIND_MAWS => &["maws_bomb", "maws_shot", "bomb"],
        KIND_DRIZZLER => &["drizzler_away", "rain_bomb"],
        KIND_FLIPPER => &["flipper_down", "paint_ring", "ring_done", "hunt"],
        KIND_EEL => &["eel", "eel_lead", "eel_climb"],
        KIND_SNATCHER => &["snatcher"],
        _ => &[],
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn lid_kill(place: [f32; 3]) -> Kill {
        Kill {
            key: (1, 1),
            place,
            comes: 0.0,
            stand: 4.0,
            opens: 0.0,
            every: 261.0,
            lasts: 100.0,
            needs: 90.0,
            after_arrival: 52.0,
            at: None,
            follows: false,
            flies: None,
            ring_in: None,
            waits: 0.0,
            arrives: 0.0,
            harmless: 0.0,
            eggs_on_top: false,
            ink: 0.14,
            eggs: EGGS,
            threat: 0.0,
        }
    }

    fn start(at: [f32; 3]) -> Order {
        Order {
            t: 0.0,
            at,
            ink: 1.0,
            holding: false,
            banked: 0.0,
            odds: 1.0,
            killed: 0,
            taken: 0,
            down: Vec::new(),
            tasks: Vec::new(),
        }
    }

    fn scene(me: [f32; 3], kills: Vec<Kill>, eggs: Vec<[f32; 3]>) -> Scene {
        Scene {
            basket: [0.0, 15.5, 0.0],
            home: [5.0, 15.5, 0.0],
            ring_lure: [3.5, 15.5, 0.0],
            time: 3000.0,
            kills,
            eggs,
            comers: Vec::new(),
            columns: Vec::new(),
            me,
            life: LIFE_LOW,
            kill_odds: KILL_ODDS_LOW,
        }
    }

    #[test]
    fn boss_opportunities_are_the_ones_the_seed_gives() {
        // At the lowest level: the anchors alone
        let seed = [0x2edc_b93a, 0x2a92_4177, 0xe4da_62d2, 0xf742_b1ef];
        assert_eq!(boss_schedule(seed, 3, 3), vec![0, 2160, 4320]);
        // With extras: one in each stretch, and the same each time
        let high = boss_schedule(seed, 6, 11);
        assert_eq!(high.len(), 11);
        for k in 0..5 {
            let (from, to) = (k * 864, (k + 1) * 864);
            assert_eq!(
                high.iter().filter(|f| (from..to).contains(*f)).count(),
                2,
                "{high:?}"
            );
        }
        // A later wave has its anchors only
        let spawns = Spawns {
            seed: Some(seed),
            waves: vec![(6, 11), (6, 13)],
            ..Spawns::default()
        };
        assert_eq!(spawns.frames(1), vec![0, 864, 1728, 2592, 3456, 4320]);
        assert!(spawns.frames(2).is_empty());
    }

    #[test]
    fn a_window_is_met_when_it_opens_and_not_before_and_a_late_one_waits_for_the_next() {
        let steel = Kill {
            opens: 100.0,
            every: 428.0,
            lasts: 96.0,
            needs: 64.0,
            after_arrival: 0.0,
            ..lid_kill([0.0; 3])
        };
        assert_eq!(done_at(&steel, 50.0), 164.0);
        // There as it is about to close: the next one
        assert_eq!(done_at(&steel, 195.0), 100.0 + 428.0 + 64.0);
        // Always open
        let open = Kill {
            every: 0.0,
            after_arrival: 0.0,
            ..steel
        };
        assert_eq!(done_at(&open, 40.0), 104.0);
    }

    #[test]
    fn a_gap_between_bursts_cannot_pay_for_paint_before_the_first_shot() {
        let target = Kill {
            opens: 0.0,
            every: 428.0,
            lasts: 40.0,
            needs: 64.0,
            after_arrival: 0.0,
            ..lid_kill([0.0; 3])
        };
        assert_eq!(done_at(&target, 0.0), 452.0);
        assert_eq!(done_at(&target, PAINT_SPARE_LEAST), 880.0);
        assert_eq!(paint_before(&target, 0.0), 0.0);
        assert_eq!(paint_before(&target, 40.0 - SHOT_SETTLE), 0.0);
        // Too late to settle on this pass, so the next opening is free to wait for.
        assert_eq!(paint_before(&target, 31.0), 397.0);
        let later = Kill {
            opens: 190.0,
            ..target
        };
        assert_eq!(paint_before(&later, 20.0), 170.0);
    }

    #[test]
    fn mandatory_time_at_the_stand_cannot_be_spent_elsewhere() {
        let mut target = lid_kill([0.0; 3]);
        target.opens = 0.0;
        assert_eq!(paint_before(&target, 10.0), 0.0);
        target.opens = 250.0;
        assert_eq!(paint_before(&target, 10.0), 240.0 - target.after_arrival);
        target.every = 0.0;
        assert_eq!(paint_before(&target, 10.0), 0.0);
    }

    #[test]
    fn spending_the_whole_paint_budget_preserves_the_first_burst() {
        for lasts in [3.0, SHOT_SETTLE, 96.0] {
            let target = Kill {
                opens: 200.0,
                every: 428.0,
                lasts,
                needs: 64.0,
                after_arrival: 0.0,
                ..lid_kill([0.0; 3])
            };
            for arrival in [0.0, 190.0, 200.0, 286.0, 290.0, 627.0] {
                let delayed = arrival + paint_before(&target, arrival);
                assert_eq!(
                    first_window(&target, arrival),
                    first_window(&target, delayed)
                );
                assert_eq!(done_at(&target, arrival), done_at(&target, delayed));
            }
        }
    }

    #[test]
    fn a_kill_nearly_done_comes_before_a_long_walk_and_three_eggs_come_home_after_it() {
        let s = scene([20.0, 15.5, 0.0], vec![lid_kill([25.0, 15.5, 0.0])], vec![]);
        let (best, _) = s.best(start(s.me));
        assert!(matches!(best.tasks[0], Task::Kill(_)), "{:?}", best.tasks);
        assert!(best.banked >= 2.0, "{:?} {}", best.tasks, best.banked);
    }

    #[test]
    fn an_egg_on_the_back_goes_home_first() {
        let s = scene([20.0, 15.5, 0.0], vec![lid_kill([25.0, 15.5, 0.0])], vec![]);
        let mut o = start(s.me);
        o.holding = true;
        let (best, _) = s.best(o);
        assert_eq!(best.tasks[0], Task::Bank);
    }

    #[test]
    fn at_hazard_100_an_egg_at_the_feet_comes_before_a_boss_across_the_stage() {
        let mut s = scene(
            [20.0, 15.5, 0.0],
            vec![lid_kill([20.0, 15.5, 44.0])],
            vec![[21.5, 15.5, 0.0]],
        );
        s.life = LIFE_HIGH;
        s.kill_odds = KILL_ODDS_HIGH;
        let (best, _) = s.best(start(s.me));
        assert!(matches!(best.tasks[0], Task::Fetch(_)), "{:?}", best.tasks);
    }

    #[test]
    fn with_too_little_time_left_for_a_kill_it_is_eggs_only() {
        let mut s = scene(
            [20.0, 15.5, 0.0],
            vec![lid_kill([25.0, 15.5, 0.0])],
            vec![[15.0, 15.5, 0.0]],
        );
        s.time = 120.0;
        let (best, _) = s.best(start(s.me));
        assert!(matches!(best.tasks[0], Task::Fetch(_)), "{:?}", best.tasks);
    }

    #[test]
    fn a_lid_on_its_way_is_left_to_come_home_for_its_eggs_are_then_banked_at_once_unless_going_is_quicker()
     {
        let flying = |at: [f32; 3]| Kill {
            comes: LID_SPEED,
            follows: true,
            flies: Some(0.0),
            ..lid_kill(at)
        };
        // Far off, the feet by the basket: it comes, and its eggs land by the basket
        let s = scene([8.0, 15.5, 0.0], vec![flying([40.0, 15.5, 0.0])], vec![]);
        let (best, _) = s.best(start(s.me));
        assert!(matches!(best.tasks[0], Task::Lure(_)), "{:?}", best.tasks);
        // With an egg to fetch meanwhile: that first, it comes all the same
        let s = scene(
            [8.0, 15.5, 0.0],
            vec![flying([40.0, 15.5, 0.0])],
            vec![[12.0, 15.5, 6.0]],
        );
        let (best, _) = s.best(start(s.me));
        assert!(matches!(best.tasks[0], Task::Fetch(_)), "{:?}", best.tasks);
        assert!(
            best.tasks.iter().any(|t| matches!(t, Task::Lure(_))),
            "{:?}",
            best.tasks
        );
    }

    #[test]
    fn a_flipper_s_next_ring_is_waited_for_at_the_basket_when_the_feet_get_there_before_its_throw()
    {
        let ring = |ring_in: f32| Kill {
            comes: 0.05,
            follows: true,
            stand: 8.0,
            every: 0.0,
            after_arrival: 0.0,
            needs: 350.0,
            ink: 0.5,
            ring_in: Some(ring_in),
            ..lid_kill([30.0, 15.5, 0.0])
        };
        // The feet 20 off the basket with its throw 150 frames off: to the basket's edge, and its eggs come down there
        let s = scene([20.0, 15.5, 0.0], vec![ring(150.0)], vec![]);
        let (best, _) = s.best(start(s.me));
        assert!(matches!(best.tasks[0], Task::Lure(_)), "{:?}", best.tasks);
        // Already at the basket's edge, nothing to go for: killed where the feet are
        let s = scene([3.5, 15.5, 0.0], vec![ring(150.0)], vec![]);
        let (best, _) = s.best(start(s.me));
        assert!(matches!(best.tasks[0], Task::Kill(_)), "{:?}", best.tasks);
    }

    #[test]
    fn a_tank_short_of_a_bombs_ink_fills_on_the_way_and_waits_no_longer_than_the_swim_refills() {
        let bomb = Kill {
            ink: BOMB_INK,
            every: 0.0,
            after_arrival: 0.0,
            // Its throw's frames
            needs: 45.0,
            ..lid_kill([30.0, 15.5, 0.0])
        };
        let s = scene([0.0, 15.5, 0.0], vec![bomb], vec![]);
        let done = |ink: f32| {
            let mut out = Vec::new();
            s.go_on(&Order { ink, ..start(s.me) }, &mut out);
            out.iter()
                .find(|o| o.tasks == [Task::Kill((1, 1))])
                .map(|o| o.t)
                .expect("the kill")
        };
        assert!(
            (done(0.1) - done(1.0)).abs() < 0.5,
            "{} {}",
            done(0.1),
            done(1.0)
        );
        // At its place with nothing in the tank: what it lacks at the swim's rate, the feet going on or sitting alike
        let s = scene([26.0, 15.5, 0.0], vec![bomb], vec![]);
        let done = |ink: f32| {
            let mut out = Vec::new();
            s.go_on(&Order { ink, ..start(s.me) }, &mut out);
            out.iter()
                .find(|o| o.tasks == [Task::Kill((1, 1))])
                .map(|o| o.t)
                .expect("the kill")
        };
        let waited = done(0.0) - done(1.0);
        assert!((waited - BOMB_INK * 180.0).abs() < 1.0, "{waited}");
    }

    #[test]
    fn what_comes_after_the_feet_from_far_is_brought_home_and_what_waits_is_not() {
        let comes = Kill {
            comes: 0.15,
            follows: true,
            stand: 8.0,
            every: 0.0,
            after_arrival: 0.0,
            needs: 100.0,
            ..lid_kill([55.0, 15.5, 0.0])
        };
        let s = scene([8.0, 15.5, 0.0], vec![comes], vec![]);
        let (best, _) = s.best(start(s.me));
        assert!(matches!(best.tasks[0], Task::Lure(_)), "{:?}", best.tasks);
        let waits = Kill {
            comes: 0.0,
            every: 0.0,
            after_arrival: 0.0,
            needs: 100.0,
            ..lid_kill([55.0, 15.5, 0.0])
        };
        let s = scene([8.0, 15.5, 0.0], vec![waits], vec![]);
        let (best, _) = s.best(start(s.me));
        assert!(matches!(best.tasks[0], Task::Kill(_)), "{:?}", best.tasks);
    }

    /// A Snatcher off with two eggs past the basket is a kill by the basket worth both of them,
    /// from the cut's stand once it is in reach of it, and no sooner
    #[test]
    fn a_snatcher_off_with_two_eggs_is_a_kill_by_the_basket_worth_both() {
        if !crate::world::testing::tables_here() {
            return;
        }
        use crate::world::testing::*;
        let mut grid = crate::terrain::Grid::flat(240, 240, 15.5);
        grid.ox = -120.0;
        grid.oz = -120.0;
        let b = crate::brain::Brain::new(Some(crate::nav::Nav::new(grid, 15.0)));
        let mut tracker = crate::world::Tracker::default();
        let mut w = None;
        for f in 10..=30u64 {
            let mut s = salmonid(
                KIND_SNATCHER,
                [-31.0, 24.5, -20.0 + 0.09 * (f - 10) as f32],
                1000,
            );
            s.behaviour_state = SNATCHER_FLIES_OFF;
            w = tracker.see(&row(f, player([-20.0, 15.5, -5.0]), vec![s]));
        }
        let mut w = w.unwrap();
        w.foes[0].carries = 2;
        let basket = w.basket.unwrap();
        let k = b.kill_from_here(&w, &w.foes[0]).expect("its kill");
        assert!(flat(k.place, basket) < 6.0, "{:?}", k.place);
        assert!(k.at.is_some_and(|q| flat(q, basket) < 3.0), "{:?}", k.at);
        assert_eq!(k.eggs, 2.0);
        assert!(
            k.arrives > 100.0 && k.comes == 0.0,
            "{} {}",
            k.arrives,
            k.comes
        );
    }

    /// The Flyfish just killed, its three eggs 17 off, a new Eel's head 24 off
    /// running on along its track and its driver 23 behind it
    #[test]
    fn eggs_lying_come_before_an_eel_whose_driver_is_far_behind_its_head() {
        if !crate::world::testing::tables_here() {
            return;
        }
        use crate::world::testing::*;
        let mut grid = crate::terrain::Grid::flat(240, 240, 15.5);
        grid.ox = -120.0;
        grid.oz = -120.0;
        let mut b = crate::brain::Brain::new(Some(crate::nav::Nav::new(grid, 15.0)));
        let me = player([-14.0, 15.5, -3.5]);
        let mut eel = salmonid(KIND_EEL, [-37.3, 15.5, -12.2], 5000);
        // Grown: its tail follows its head (`danger::EEL_TAIL_STILL`)
        eel.state_time = 600.0;
        eel.aim = [-59.8, 17.0, -9.8];
        eel.forward = [1.0, 0.0, 0.0];
        eel.record = 125;
        let wait = gameplay_data::state::EGG_WAIT;
        let eggs = [[2.6, 15.5, -10.1], [3.2, 15.5, -9.0], [2.6, 15.5, -11.5]]
            .iter()
            .enumerate()
            .map(|(k, q)| {
                let mut e = salmonid(0, *q, 0);
                e.record = 60 + k as u16;
                e.state = wait;
                e
            })
            .collect();
        let mut r = row(90584, me, vec![eel]);
        r.wave = 1;
        r.timer_frames = 1279;
        r.eggs = Some(eggs);
        let w = crate::world::Tracker::default().see(&r).unwrap();
        b.plan_tasks(&w);
        assert!(
            matches!(b.schedule.tasks.first(), Some(Task::Fetch(_))),
            "{:?}",
            b.schedule.tasks
        );
        // With its driver come by the feet, its kill is what comes first
        let mut close = eel;
        close.position = [-17.0, 15.5, -6.0];
        close.aim = [-20.0, 17.0, -9.0];
        let mut r = r.clone();
        r.salmonids = Some(vec![close]);
        let w = crate::world::Tracker::default().see(&r).unwrap();
        let mut b = crate::brain::Brain::new(None);
        b.plan_tasks(&w);
        assert!(
            matches!(
                b.schedule.tasks.first(),
                Some(Task::Kill(_) | Task::Lure(_))
            ),
            "{:?}",
            b.schedule.tasks
        );
    }

    /// The Flyfish just killed, two of its eggs 8 off the feet and 37 off the
    /// basket, a new Eel's head 55 off the feet on the stage's far side and its kill had from a
    /// step's top 33 off them, which its driver comes by in 278 frames
    #[test]
    fn an_eel_coming_from_far_off_is_killed_when_it_gets_home_and_the_eggs_lying_are_banked_meanwhile()
     {
        let me = [30.0, 15.5, -3.0];
        let head = [-29.0, 15.5, -10.0];
        let eel = |head: [f32; 3], arrives: f32| Kill {
            key: (125, 1),
            place: head,
            comes: 0.05,
            stand: 10.0,
            opens: 0.0,
            every: 0.0,
            lasts: 0.0,
            needs: 93.0,
            after_arrival: 0.0,
            at: Some([-2.0, 15.5, -18.0]),
            follows: true,
            flies: None,
            ring_in: None,
            waits: 0.0,
            arrives,
            harmless: (flat(head, me) - crate::danger::EEL_HEAD_RADIUS) / crate::danger::EEL_SPEED,
            eggs_on_top: false,
            ink: 0.5,
            eggs: EGGS,
            threat: live_cost(KIND_EEL, 2) / 60.0,
        };
        let eggs = vec![[37.0, 15.5, -8.0], [37.0, 15.5, -5.0]];
        let mut far = scene(me, vec![eel(head, 278.0)], eggs.clone());
        far.time = 1532.0;
        let (best, firsts) = far.best(start(me));
        assert!(
            matches!(best.tasks.first(), Some(Task::Fetch(_))),
            "{:?} {firsts:?}",
            best.tasks
        );
        // Come to the feet, it is killed first
        let near = [18.0, 15.5, -3.0];
        let mut close = scene(me, vec![eel(near, 60.0)], eggs);
        close.time = 1532.0;
        let (best, firsts) = close.best(start(me));
        assert!(
            matches!(best.tasks.first(), Some(Task::Kill(_) | Task::Lure(_))),
            "{:?} {firsts:?}",
            best.tasks
        );
    }

    /// An egg on a Fish Stick's top is had by its climb, the paint's ink waited for at its foot,
    /// and the next on the same top with no climb again: the plan had the way to under it
    #[test]
    fn an_egg_on_a_fish_sticks_top_is_had_by_its_climb_and_the_ink_its_paint_takes() {
        let axis = [20.0, 15.5, 0.0];
        let top = 15.5 + crate::tactics::PILLAR_TOP + crate::tactics::EGG_OVER_TOP;
        let (first, second) = ([20.5, top, 0.0], [19.5, top, 0.5]);
        let mut s = scene([15.0, 15.5, 0.0], vec![], vec![first, second]);
        s.columns = vec![axis];
        let mut out = Vec::new();
        s.go_on(
            &Order {
                ink: 0.0,
                ..start(s.me)
            },
            &mut out,
        );
        let o = out
            .iter()
            .find(|o| o.tasks == [Task::Fetch(first)])
            .expect("the fetch");
        let walk = way(s.me, first);
        let wait = (crate::tactics::CLIMB_INK - walk * INK_SWIM) / INK_SWIM;
        assert!(wait > 5.0, "{wait}");
        assert!(
            (o.t - (walk + wait + PILLAR_CLIMB)).abs() < 1.0,
            "{} against {}",
            o.t,
            walk + wait + PILLAR_CLIMB
        );
        // From its top, after a throw, the other one up there is a step away
        let mut from_top = o.clone();
        from_top.holding = false;
        let mut out = Vec::new();
        s.go_on(&from_top, &mut out);
        let next = out
            .iter()
            .find(|n| n.tasks.last() == Some(&Task::Fetch(second)))
            .expect("the next fetch");
        assert!(next.t - from_top.t < 20.0, "{}", next.t - from_top.t);
        // A Fish Stick's own kill brings its eggs down on its top
        let pillar = Kill {
            eggs_on_top: true,
            every: 0.0,
            after_arrival: 0.0,
            ..lid_kill(axis)
        };
        let mut s = scene([15.0, 15.5, 0.0], vec![pillar], vec![]);
        s.columns = vec![axis];
        let mut out = Vec::new();
        s.go_on(&start(s.me), &mut out);
        let killed = out
            .iter()
            .find(|o| matches!(o.tasks.as_slice(), [Task::Kill(_)]))
            .expect("the kill");
        assert!(
            killed.down.iter().all(|q| s.top_of(*q) == Some(axis)),
            "{:?}",
            killed.down
        );
    }

    #[test]
    fn a_crowd_on_the_way_makes_the_other_of_two_equal_kills_the_first() {
        let mut s = scene(
            [0.0, 15.5, 0.0],
            vec![
                lid_kill([20.0, 15.5, 0.0]),
                Kill {
                    key: (2, 1),
                    ..lid_kill([-20.0, 15.5, 0.0])
                },
            ],
            vec![],
        );
        s.comers = (0..8).map(|k| [8.0 + k as f32, 15.5, 0.0]).collect();
        let (best, _) = s.best(start(s.me));
        assert_eq!(best.tasks[0], Task::Kill((2, 1)), "{:?}", best.tasks);
    }
}
