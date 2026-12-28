//! The simulation: one sequence ([`crate::sequences`]) run on the look's own models
//! ([`crate::rollout::mind`]) from the world as it stands to its own end, and what it comes to.
//!
//! A run is alive when no hit of any kind comes to all the HP and at its end the feet have a way
//! on.

pub mod gym;

use crate::brain::{Brain, Proposal};
use crate::danger::Forecast;
use crate::goals::{Goal, Key};
use crate::rollout::mind::{Aim, Leg, Mind, Scene, Walk, hit_name};
use crate::sequences::{Act, Gun, Part, Sequence};
use crate::world::{KIND_EEL, World};

/// How near is there, for the end of a way and of a climb
const THERE: f32 = 1.2;
pub(crate) const THERE_HIGH: f32 = 1.2;
/// The step of a run: fine as it begins and near anything, coarser on (the look's own: it goes fine by itself where something is close)
const STEP_AT: [(i32, i32); 3] = [(96, 6), (300, 12), (i32::MAX, 18)];

/// No step is longer than this in the jump onto a Slammin' Lid and on its top: by coarser ones a run does its pilot much less than a ride does
const RIDE_STEP: i32 = 3;

/// A run's first frames are where the feet are now, which no sequence chooses: the sea's knock
/// counts from this frame of a run on
const SEA_FROM: i32 = 18;
/// The mind's error of a foe's place an axis, now and more a frame, and how to what age it grows,
/// and how often one in reach bites, frames
const RISK_OFF: (f32, f32) = (0.25, 0.012);
const RISK_AGE: f32 = 90.0;

/// How many of a second's feet at so much HP are dead at its end, over those at full HP
fn dies_at(hp: f32) -> f32 {
    const AT: [(f32, f32); 7] = [
        (0.0, 0.28),
        (225.0, 0.27),
        (375.0, 0.16),
        (525.0, 0.06),
        (675.0, 0.04),
        (825.0, 0.005),
        (1000.0, 0.0),
    ];
    let k = AT
        .iter()
        .position(|(h, _)| hp <= *h)
        .unwrap_or(AT.len() - 1);
    let ((h0, d0), (h1, d1)) = (AT[k.max(1) - 1], AT[k.max(1)]);
    d0 + (d1 - d0) * ((hp - h0) / (h1 - h0)).clamp(0.0, 1.0)
}

/// What is left of that at a run's end, its HP still to heal at a kid's 2 a frame 0.54 of a death
/// from 200 HP.14 from 450.06 from 600
pub(crate) fn heals_by(hp: f32) -> f32 {
    if hp >= 1000.0 {
        return 0.0;
    }
    const STEP: f32 = 25.0;
    let mut h = hp.max(0.0) + STEP / 2.0;
    let mut sum = 0.0;
    while h < 1000.0 {
        sum += dies_at(h) * STEP / HEALS / 60.0;
        h += STEP;
    }
    sum
}
const HEALS: f32 = 2.0;

/// How far over the water that is, and what of a death a frame on it is
const SLIPS_UNDER: f32 = 0.18;
const SLIPS: f32 = 0.015;

/// How many frames of a run are kept of it for what the executor holds the world against
const SAMPLE_EVERY: i32 = 6;
/// How near its place a leg of a part is there, the swim's to a wall's foot or a Fish Stick's side,
/// and how far off a Fish Stick's axis its side is gone to
pub(crate) const PHASE_THERE: f32 = 0.7;
const COLUMN_SIDE_OFF: f32 = 1.3;
/// A wall painted in a run is the one a climb goes up, its top this near
const STRIP_SAME: f32 = 2.0;

/// A leg of a part in a run, to its own end: so many frames at the most, or at a place
struct Phase {
    leg: Leg,
    most: Option<i32>,
    till: Option<([f32; 3], f32)>,
}

impl Phase {
    /// Whether it is over where a run has got to, begun at a frame
    fn over(&self, at: &Mind, began: i32) -> bool {
        self.most.is_some_and(|m| at.t() - began >= m)
            || self
                .till
                .is_some_and(|(q, near)| crate::geom::flat(at.q(), q) <= near)
    }
}

/// The frames a swim to a wall's foot or a Fish Stick's side is given at the most: twice its way at
/// a walk's pace, and some
fn approach_frames(from: [f32; 3], to: [f32; 3]) -> i32 {
    (2.0 * crate::geom::flat(from, to) / crate::brain::WALK + 12.0).round() as i32
}

/// One hit a run takes
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Hit {
    /// Frames from the run's start
    pub at: i32,
    pub takes: f32,
    pub by: &'static str,
    /// The biter's record from the rollout. Anonymous hazards carry zero.
    pub record: u16,
}

/// A boss killed in a run
#[derive(Clone, Copy, Debug)]
pub struct Killed {
    pub key: Key,
    pub at: i32,
}

/// Where the feet are at a frame of a run, for the executor's tolerance
#[derive(Clone, Copy, Debug)]
pub struct Sample {
    pub t: i32,
    pub q: [f32; 3],
    pub hp: f32,
    /// An Eel's head then, if there is one
    pub head: Option<[f32; 3]>,
    /// The part it is in
    pub part: usize,
    /// The pace the mind's feet went at there, by its map and form (`plan.jsonl`'s track, to be held against the rows' ground)
    pub pace: crate::rollout::Pace,
    /// What its gun is on (a lesser's record, or [`crate::rollout::ON_BOSS`]) and the boss it is for
    pub gun: Option<(u16, Option<Key>)>,
}

/// What a sequence comes to
#[derive(Clone, Debug, Default)]
pub struct Verdict {
    /// The feet live to its end, by the model's own contacts
    pub alive: bool,
    pub hits: Vec<Hit>,
    pub hp: f32,
    pub kills: Vec<Killed>,
    /// The frame each part ended at
    pub part_ends: Vec<i32>,
}

#[cfg(test)]
impl Verdict {
    /// Frames it ran
    pub(crate) fn frames(&self) -> i32 {
        self.part_ends.last().copied().unwrap_or(0)
    }
}

/// Foes that go off their forecast as the game's do: each its own error of the forecast's velocity,
/// a normal draw an axis, another every [`Drift::HOLDS`] frames
#[derive(Clone)]
pub(crate) struct Drift {
    size: f32,
    rng: crate::spawner::Random,
    t: i32,
    of: Vec<(u16, i32, [f32; 2])>,
    /// How far off the feet get every [`Drift::STRAYS`] frames, units an axis, and when next
    feet: f32,
    next: i32,
    /// The share of the draws that are so many times as large: the forecast's few that go another way altogether
    tail: (f32, f32),
}

impl Drift {
    const HOLDS: i32 = 60;
    const STRAYS: i32 = 12;

    /// From a run's start; `size` units a frame
    pub fn new(size: f32, seed: u32) -> Self {
        Self {
            size,
            rng: crate::spawner::Random::init32(seed),
            t: 0,
            of: Vec::new(),
            feet: 0.0,
            next: 0,
            tail: (0.0, 1.0),
        }
    }

    /// The feet off their way too
    pub fn with_feet(mut self, off: f32) -> Self {
        self.feet = off;
        self
    }

    /// From a frame of a run, each foe up to so far off its place already
    pub fn from(mut self, brain: &Brain, at: &mut Mind, off: f32) -> Self {
        self.t = at.t();
        self.next = self.t + Self::STRAYS;
        let rng = &mut self.rng;
        at.drift(brain, |_| crate::spawner::normals(rng).map(|x| x * off));
        self
    }

    fn go(&mut self, brain: &Brain, at: &mut Mind) {
        let (now, dt) = (at.t(), (at.t() - self.t) as f32);
        self.t = now;
        if self.feet > 0.0 && now >= self.next {
            self.next = now + Self::STRAYS;
            let off = crate::spawner::normals(&mut self.rng).map(|x| x * self.feet);
            at.shove(brain, off);
        }
        let (size, rng, of, tail) = (self.size, &mut self.rng, &mut self.of, self.tail);
        at.drift(brain, |record| {
            let k = of.iter().position(|e| e.0 == record).unwrap_or_else(|| {
                of.push((record, i32::MIN, [0.0; 2]));
                of.len() - 1
            });
            let e = &mut of[k];
            if now >= e.1 {
                e.1 = now + Self::HOLDS;
                let far = tail.0 > 0.0 && (rng.next() as f32 / 4_294_967_296.0) < tail.0;
                let size = if far { size * tail.1 } else { size };
                e.2 = crate::spawner::normals(rng).map(|x| x * size);
            }
            e.2.map(|v| v * dt)
        });
    }
}

/// A run in progress: where the mind has got to, and what has come about so far
#[derive(Clone)]
pub(crate) struct Running {
    pub at: Mind,
    /// The frame its steps are counted from ([`Judge::step_at`]): its start's, or where a search goes on from it
    pub since: i32,
    /// The HP the foes near its way would take of the feet were they a little nearer than the mind has them, summed along it: only where a
    /// search asks for it ([`Running::wary`])
    pub risk: f32,
    /// And the chances to die of one, summed
    pub fate: f32,
    pub wary: bool,
    /// It is the world itself and no forecast of it (the gym's)
    pub real: bool,
    /// The foes' own way off their forecast in it ([`Drift`]), none in the mind's own runs
    pub drift: Option<Box<Drift>>,
    t0: i32,
    seen_hits: usize,
    was_banked: u32,
    /// The frame each egg was banked at
    banks: Vec<i32>,
    hits: Vec<Hit>,
    kills: Vec<Killed>,
    part_ends: Vec<i32>,
    part: usize,
    last_sample: i32,
    /// The first frame something could knock the feet into the sea, and what
    sea: Option<(i32, u8, f32)>,
    track: Option<Vec<Sample>>,
    /// The walls painted in it: a climb of one after is a swim
    strips: Vec<crate::walls::Up>,
    /// It is dead or has gone as far as a run goes
    over: bool,
}

impl Running {
    #[cfg(test)]
    pub(crate) fn painted(&mut self, up: crate::walls::Up) {
        self.strips.push(up);
    }

    /// The frame it has got to, from its own start
    pub fn t(&self) -> i32 {
        self.at.t() - self.t0
    }

    /// Whether it goes on
    pub fn alive(&self) -> bool {
        !self.over
    }

    /// The frames its eggs were banked at
    pub fn banks(&self) -> &[i32] {
        &self.banks
    }
}

/// One sequence run on one decision's scene
pub struct Judge<'a> {
    brain: &'a Brain,
    scene: Scene<'a>,
    start: Mind,
    w: &'a World,
    goals: alloc::borrow::Cow<'a, [Goal]>,
    shots: Vec<(Key, crate::rollout::BossShots)>,
    horizon: i32,
}

impl<'a> Judge<'a> {
    /// A judge of sequences from the world as it stands, up to `horizon` frames; `all` the tactics' proposals, for the Eel's ways and the aims
    pub fn new(
        brain: &'a Brain,
        w: &'a World,
        fc: &'a Forecast,
        all: &[Proposal],
        goals: &'a [Goal],
        horizon: i32,
    ) -> Self {
        let scene = Scene::new(brain, w, fc, all, horizon);
        let mut start = Mind::now(brain, &scene);
        let mut shots = Vec::new();
        for g in goals {
            // One with a life of its own among what comes is shot as that, as one that came out in
            // the run is: by its goal a Maws under the ground was a target standing where the row
            // had it
            if crate::rollout::lives::goalless(g.kind) {
                continue;
            }
            if let Some(shot) = g.shot
                && let Some(b) = brain.boss_as_shot(&shot, w)
            {
                let b = if g.kind == KIND_EEL { b.on_trail() } else { b };
                shots.push((g.key, b));
            }
        }
        // The gun apart from the feet: every boss of the kill goals held by the runs, in the target
        // order by due
        start.hold_bosses(&shots, &target_order(brain, w, &shots));
        let horizon = scene.horizon();
        Self {
            brain,
            scene,
            start,
            w,
            goals: goals.into(),
            shots,
            horizon,
        }
    }

    /// A knock into the sea ends a run, including one whose own hands have yet to begin.
    fn knocked_out(&self, r: &mut Running, hits_before: usize) -> bool {
        // Where the head may come within its bite of feet by the sea a look's run is over. The gym's
        // world has the bite and the knock themselves, and a wary run reckons with their chance
        // ([`Mind::near_misses`])
        let by_rule = !(r.wary || r.real);
        if r.sea.is_none()
            && r.t() >= SEA_FROM
            && let Some((kind, d)) = by_rule
                .then(|| r.at.sea_knock(self.brain, &self.scene))
                .flatten()
                .or_else(|| r.at.sea_knock_by_bites(self.brain, hits_before))
        {
            r.sea = Some((r.t(), kind, d));
            return true;
        }
        false
    }

    /// What every run of it has in common, for a measure that steps a run of its own
    pub(crate) fn scene(&self) -> &Scene<'a> {
        &self.scene
    }

    pub(crate) fn brain(&self) -> &Brain {
        self.brain
    }

    /// How far a run goes at the most, frames
    pub fn horizon(&self) -> i32 {
        self.horizon
    }

    pub(crate) fn world(&self) -> &World {
        self.w
    }

    /// Frame of the observation
    pub(crate) fn row_f(&self) -> u64 {
        self.w.f
    }

    pub(crate) fn wall_ink(&self, r: &Running, up: &crate::walls::Up) -> crate::wall_ink::Strip {
        crate::wall_ink::in_run(&self.brain.paint, up, &r.strips)
    }

    /// The boss shots of a kill goal's key
    pub(crate) fn shot(&self, key: Key) -> Option<crate::rollout::BossShots> {
        self.shots.iter().find(|(k, _)| *k == key).map(|(_, b)| *b)
    }

    /// Where the shots at a boss go in a run, an Eel's at its driver where the run has it by then
    pub(crate) fn boss_place(&self, r: &Running, key: Key) -> Option<[f32; 3]> {
        Some(r.at.shot_point(
            &self.scene,
            &r.at.held_shot(key).or_else(|| self.shot(key))?,
        ))
    }

    /// The foes a step further off their forecast, in a run where they go off it
    fn drift(&self, r: &mut Running) {
        if let Some(mut d) = r.drift.take() {
            d.go(self.brain, &mut r.at);
            r.drift = Some(d);
        }
    }

    /// A step's share of [`Running::risk`] and [`Running::fate`]: the bites of what is near by the mind's error of a place at this age
    fn note_risk(&self, r: &mut Running, dt: i32) {
        let (hurt, kills) = r.at.near_misses(self.brain, Self::may_be_off(r));
        let beside = r.at.landed_beside();
        r.risk += hurt * dt as f32 + beside.0;
        r.fate += (kills + r.at.under_strikes(self.brain, &self.scene)) * dt as f32 + beside.1;
        r.fate += dies_at(r.at.hp()) * dt as f32 / 60.0;
        if !r.at.in_air() && r.at.q()[1] < self.brain.sea_level() + SLIPS_UNDER {
            r.fate += SLIPS * dt as f32;
        }
    }

    /// How far off a place of the mind's may be at a run's age now, units an axis
    fn may_be_off(r: &Running) -> f32 {
        let age = (r.at.t() - r.t0 - r.since).max(0) as f32;
        let (off, grows) = RISK_OFF;
        off + grows * age.min(RISK_AGE)
    }

    /// The share of a boss's kill still to go in a run, 1 all of it
    pub(crate) fn left_of(&self, r: &Running, key: Key) -> f32 {
        r.at.boss_left(key).map_or(1.0, |left| {
            if r.at.arrivals.iter().any(|a| a.key == key)
                && let Some(shot) = r.at.shot_of(key)
            {
                (left / shot.frames().max(1.0)).clamp(0.0, 1.0)
            } else {
                left_share(left, key, self)
            }
        })
    }

    /// The eggs that lie at a run's end, the scene's and those its kills or throws put down, not taken ([`Mind::lying`])
    pub(crate) fn lying(&self, r: &Running) -> Vec<[f32; 3]> {
        r.at.lying(&self.scene)
    }
}

/// The target order of the gun apart from the feet: the bosses of a judge's kill goals by their
/// dues ([`crate::rhythm::boss_dues`]), the goals' order between bosses due alike, one with no due
/// last
pub(crate) fn target_order(
    brain: &Brain,
    w: &World,
    shots: &[(Key, crate::rollout::BossShots)],
) -> Vec<Key> {
    let dues = crate::rhythm::boss_dues(brain, w);
    let mut keys: Vec<(i32, usize, Key)> = shots
        .iter()
        .enumerate()
        .filter(|(k, (key, _))| !shots[..*k].iter().any(|(o, _)| o == key))
        .map(|(k, (key, _))| {
            let due = dues
                .iter()
                .find(|(d, _)| d == key)
                .map_or(i32::MAX, |(_, due)| *due);
            (due, k, *key)
        })
        .collect();
    keys.sort_unstable();
    keys.into_iter().map(|(_, _, key)| key).collect()
}

/// A part as the mind's leg, its boss's shots the part's if it has one's: with none, the gun is on what comes. A fork's choice
/// ([`Gun::Apart`]) has the part's own gun's leg
pub(crate) fn leg_of(part: &Part, boss: Option<crate::rollout::BossShots>) -> Leg {
    let own = part.gun.own();
    let gun = match own {
        Gun::Meet | Gun::PaintAhead | Gun::Apart(_) => Aim::Meet,
        Gun::Ring(k) => Aim::Ring(k),
        Gun::Bomb(k) => Aim::Bomb(k),
        Gun::Comers => Aim::Comers,
        Gun::Boss(_) => boss.map_or(Aim::Comers, Aim::Boss),
        Gun::BossFirst(_) => boss.map_or(Aim::Comers, Aim::BossFirst),
    };
    let silent = matches!(
        own,
        Gun::Meet | Gun::PaintAhead | Gun::Ring(_) | Gun::Bomb(_)
    );
    let paint_ahead = matches!(own, Gun::PaintAhead);
    match &part.act {
        Act::Go(r) => Leg {
            walk: if r.points.len() >= 2 {
                Walk::Path(r.points.clone())
            } else {
                Walk::To(r.to, r.near)
            },
            swim: true,
            aim: gun,
            refill: false,
            paint_ahead,
        },
        Act::Climb { up, frames } => Leg {
            walk: Walk::Over(up.top, *frames),
            swim: true,
            aim: gun,
            refill: false,
            paint_ahead,
        },
        Act::Hold => Leg {
            walk: Walk::Stand,
            swim: silent,
            aim: gun,
            refill: false,
            paint_ahead,
        },
        Act::Run(d) => Leg {
            walk: Walk::Along(*d),
            swim: silent,
            aim: gun,
            refill: false,
            paint_ahead,
        },
        Act::Special(v) => Leg {
            walk: Walk::Along(v.way),
            swim: false,
            aim: Aim::Chain,
            refill: false,
            paint_ahead: false,
        },
        Act::Flee => Leg {
            walk: Walk::Away,
            swim: silent,
            aim: gun,
            refill: false,
            paint_ahead,
        },
        Act::Eggs => Leg {
            walk: Walk::Eggs,
            swim: true,
            aim: gun,
            refill: false,
            paint_ahead,
        },
        Act::Refill => Leg {
            walk: Walk::Stand,
            swim: true,
            aim: gun,
            refill: true,
            paint_ahead,
        },
        Act::Leap { to } => Leg {
            walk: Walk::Leap(*to),
            swim: true,
            aim: gun,
            refill: false,
            paint_ahead: false,
        },
        // A Fish Stick's side: the feet stand for its paint, then go up it in its frames to the
        // middle of its top, which is ground to the look (`ground_under`)
        Act::Column {
            axis,
            top,
            frames,
            up,
        } => Leg {
            walk: if *up {
                Walk::Over([axis[0], *top, axis[2]], *frames)
            } else {
                Walk::Stand
            },
            swim: *up,
            aim: if !*up { Aim::Strip } else { gun },
            refill: false,
            paint_ahead,
        },
    }
}

impl<'a> Judge<'a> {
    /// Whether a part is done where a run has got to
    fn done(&self, part: &Part, at: &Mind, began_t: i32, banked: u32) -> bool {
        let end = &part.end;
        if at.t() - began_t >= end.frames as i32 {
            return true;
        }
        if let Act::Climb { up, .. } = &part.act
            && let Some(done) = at.wall_done(up)
        {
            return done;
        }
        if let Act::Leap { .. } = &part.act {
            return at.leapt() && !at.in_air();
        }
        if end.arrived {
            let q = at.q();
            let arrived = match &part.act {
                Act::Go(r) => {
                    crate::geom::flat(q, r.to) <= r.near.max(THERE)
                        && (q[1] - r.to[1]).abs() <= THERE_HIGH
                        && !at.in_air()
                }
                Act::Climb { up, .. } => {
                    crate::geom::flat(q, up.top) <= THERE && q[1] >= up.top[1] - 0.6
                }
                // The part's own top, of one down or on its way down there ([`Brain::top_under`])
                Act::Column {
                    axis,
                    top,
                    up: true,
                    ..
                } => self
                    .brain
                    .top_under(q)
                    .is_some_and(|a| crate::geom::flat(a, *axis) < 1.0 && q[1] >= top - 0.6),
                _ => false,
            };
            if arrived {
                return true;
            }
        }
        if end.dead
            && let Some(k) = part.gun.boss()
            && at.boss_dead(k)
        {
            return true;
        }
        if let Some(x) = end.ink
            && at.ink() >= x
        {
            return true;
        }
        if end.banked && at.banked() > banked {
            return true;
        }
        if end.taken && at.holding() {
            return true;
        }
        // On a Fish Stick's top, what stands under it about to come up
        if let Some(margin) = end.rise
            && at.rise_due(self.brain, margin)
        {
            return true;
        }
        false
    }

    /// How long a step of a run is at a frame
    fn step_at(t: i32) -> i32 {
        STEP_AT
            .iter()
            .find(|(till, _)| t < *till)
            .map_or(18, |(_, s)| *s)
    }

    /// A run begun from the world as it stands
    pub(crate) fn begin(&self) -> Running {
        self.brain.fresh_looks();
        self.begin_at(self.start.clone())
    }

    /// A run begun from a state of the mind's
    pub(crate) fn begin_at(&self, at: Mind) -> Running {
        Running {
            since: 0,
            risk: 0.0,
            fate: 0.0,
            wary: false,
            real: false,
            drift: None,
            t0: at.t(),
            seen_hits: at.hits().len(),
            was_banked: at.banked(),
            banks: Vec::new(),
            hits: Vec::new(),
            kills: Vec::new(),
            part_ends: Vec::new(),
            part: 0,
            last_sample: i32::MIN,
            sea: None,
            track: None,
            strips: self.brain.kept_strips.clone(),
            over: false,
            at,
        }
    }

    /// The legs a part runs as, one after the other: one for most
    fn phases(&self, part: &Part, r: &Running) -> Vec<Phase> {
        let q = r.at.q();
        let leg = leg_of(part, part.gun.boss().and_then(|k| self.shot(k)));
        let strips = &r.strips;
        let ink = match &part.act {
            Act::Climb { up, .. } if up.ink_wall() => Some(self.wall_ink(r, up)),
            _ => None,
        };
        let whole = |leg: Leg| Phase {
            leg,
            most: None,
            till: None,
        };
        // To a wall's foot first, where the feet are not at it
        let to_foot = |up: &crate::walls::Up, leg: &Leg| {
            (crate::geom::flat(q, up.base) > PHASE_THERE).then(|| Phase {
                leg: Leg {
                    walk: Walk::To(up.base, PHASE_THERE),
                    ..leg.clone()
                },
                most: Some(approach_frames(q, up.base)),
                till: Some((up.base, PHASE_THERE)),
            })
        };
        if let Act::Climb { up, .. } = &part.act
            && let Some(strip) = ink
            && (strip.any() || r.at.wall_done(up) == Some(false))
        {
            return vec![whole(Leg {
                walk: Walk::Wall(*up, strip),
                aim: Aim::Chain,
                ..leg
            })];
        }
        match &part.act {
            Act::Climb { up, .. } => {
                let height = (up.top[1] - up.base[1]).max(0.0);
                let mut out: Vec<Phase> = to_foot(up, &leg).into_iter().collect();
                // Its strip painted already in the run ([`Act::Strip`]): a swim up our ink, as the drive's chain goes straight to the
                // swim up a strip it keeps (`walls::WallMove::painted_again`)
                if ink.map_or_else(
                    || !strips.iter().any(|s| s.same(up, STRIP_SAME)),
                    |s| !s.held(),
                ) {
                    out.push(Phase {
                        leg: Leg {
                            walk: Walk::Stand,
                            swim: false,
                            aim: if crate::walls::sweep_priority(up) {
                                Aim::Strip
                            } else {
                                leg.aim
                            },
                            ..leg.clone()
                        },
                        most: Some(crate::walls::paint_frames_about(height).round() as i32),
                        till: None,
                    });
                }
                out.push(whole(Leg {
                    walk: Walk::Over(up.top, (height / crate::walls::SWIM_UP).max(1.0)),
                    ..leg
                }));
                out
            }
            Act::Column {
                axis,
                top,
                frames,
                up: true,
            } => {
                let way = crate::geom::toward(*axis, q);
                let side = [
                    axis[0] + way[0] * COLUMN_SIDE_OFF,
                    q[1],
                    axis[2] + way[1] * COLUMN_SIDE_OFF,
                ];
                let mut out = Vec::new();
                if crate::geom::flat(q, side) > PHASE_THERE {
                    // At a walk's pace: what the chain swims over off the side's strip is bare
                    // ground, walked. a squid's, as the drive's chain swims there: our ink at a
                    // swim's pace, the rest at a walk's
                    out.push(Phase {
                        leg: Leg {
                            walk: Walk::To(side, PHASE_THERE),
                            swim: crate::walls::strip_climb(),
                            aim: Aim::Chain,
                            ..leg.clone()
                        },
                        most: Some(approach_frames(q, side)),
                        till: Some((side, PHASE_THERE)),
                    });
                }
                // From part of the way up only what is left of it: a look a fifth of a second had the whole swim before it again each time, and the
                // feet never at its top
                let rise = (top - axis[1]).max(1.0);
                let left = crate::sequences::column_climb(rise, 1.0).1
                    * ((top - q[1]) / rise).clamp(0.0, 1.0);
                out.push(whole(Leg {
                    walk: Walk::Over([axis[0], *top, axis[2]], frames.min(left)),
                    aim: Aim::Chain,
                    ..leg
                }));
                out
            }
            _ => vec![whole(leg)],
        }
    }

    /// A run goes on with a part, to its end: whether it can go on from there (it lives, and the horizon is not reached)
    pub(crate) fn push(&self, r: &mut Running, part: &Part) -> bool {
        self.push_until(r, part, self.horizon)
    }

    /// The same till a frame, even between two of the judge's usual steps: whether the run is not over
    pub(crate) fn push_to(&self, r: &mut Running, part: &Part, until: i32) -> bool {
        self.carry_to(r, part, until);
        !r.over
    }

    /// The same, and whether the part came to its own end: one cut before it neither finishes a strip nor lets go of a relay's egg
    pub(crate) fn carry_to(&self, r: &mut Running, part: &Part, until: i32) -> bool {
        self.push_until(r, part, until.min(self.horizon))
    }

    fn push_until(&self, r: &mut Running, part: &Part, until: i32) -> bool {
        self.brain.fresh_looks();
        if r.over {
            return false;
        }
        // A press, or with a pouch's devices still in the hand new places for them. A look can cut this part many times: its deadline
        // belongs to the program, the three launches and all contacts to the run.
        if let Act::Special(v) = &part.act
            && part.end.frames > 0
            && r.t() < until
            && !r.at.aim_special(v)
            && r.at.can_special(&self.scene)
        {
            r.at.start_special(v);
        }
        crate::rollout::set_envelope_held(true);
        let phases = self.phases(part, r);
        // The gun apart from the feet: the part's fork's choice, and whether its act lets the gun
        // go free
        r.at.gun_part(part.gun.choice(), crate::sequences::gun_free(&part.act));
        // A way to a place swum with the trigger held ([`crate::swimway`])
        r.at.way_part(part);
        let began_t = r.at.t();
        let banked_before = r.at.banked();
        // A Fish Stick's strip waits while the gun fires at what comes, and for the aim's way back
        // to it after: the frames of its part count only those the strip has the trigger, as the
        // drive's strip, whose gun clears what it meets first, counts them (`Brain::drive`)
        let strip = matches!(part.act, Act::Column { up: false, .. });
        let mut paused = 0;
        let mut was_firing = false;
        let mut clipped = false;
        'phases: for (k, phase) in phases.iter().enumerate() {
            let leg = &phase.leg;
            r.at.begin(leg);
            // A Fish Stick's strip takes the ink the brain's climb keeps for it; its shots' own, as
            // its frames go by: a look in the middle of it has only the rest of them to pay
            let strip_ink = match part.act {
                Act::Column {
                    up: false, frames, ..
                } if k == 0 => {
                    let whole = if crate::walls::strip_climb() {
                        crate::walls::strip_heights(
                            crate::walls::STRIP_FROM,
                            crate::walls::STRIP_TO,
                        )
                        .len() as f32
                            * crate::gun::shot_ink()
                    } else {
                        crate::tactics::CLIMB_INK
                    };
                    whole / frames.max(1.0)
                }
                _ => 0.0,
            };
            let phase_t = r.at.t();
            // A wall's strip counts its frames without those the gun fires in, and the aim's way back to it after ([`Phase::paints`])
            // A combat shot and the turn back to the face cost sweep time.
            // Only an explicit Strip should cache the wall for a later climb.
            let pause_paint =
                matches!(part.act, Act::Climb { .. }) && matches!(leg.aim, Aim::Strip);
            let mut strip_paused = 0;
            let mut strip_firing = false;
            while !self.done(part, &r.at, began_t + paused, banked_before)
                && !phase.over(&r.at, phase_t + strip_paused)
            {
                if r.t() >= until {
                    clipped = true;
                    break 'phases;
                }
                if r.t() >= self.horizon || r.at.dead_at().is_some() || r.at.drowned() {
                    r.over = true;
                    break;
                }
                let t = r.at.t() - r.t0;
                let rides = r.at.aboard() || matches!(part.act, Act::Leap { .. });
                let left = part.end.frames as i32 - (r.at.t() - began_t - paused);
                let step = Self::step_at(t - r.since)
                    .min(if rides { RIDE_STEP } else { i32::MAX })
                    .min(left)
                    .min(until - t);
                let step = if step > 1 {
                    r.at.event_step(step)
                } else {
                    step
                };
                if r.wary {
                    r.at.be_wary(Self::may_be_off(r));
                }
                r.at.spend(strip_ink * step as f32);
                let (ink0, left0) = (r.at.ink(), r.at.boss().map(|b| b.1));
                let hits_before = r.at.hits().len();
                r.at.go(self.brain, &self.scene, leg, step);
                let dt = r.at.t() - r.t0 - t;
                // A run that does not go on is over
                if dt <= 0 {
                    r.over = true;
                    break;
                }
                // A knock into the sea is the job's end, whatever the HP: a run that stands where
                // what bites would knock the feet into it is over there, as a death is
                if self.knocked_out(r, hits_before) {
                    r.over = true;
                    break;
                }
                let fired = r.at.ink() < ink0 - 1e-4
                    || r.at
                        .boss()
                        .map(|b| b.1)
                        .zip(left0)
                        .is_some_and(|(now, was)| now < was - 1e-3);
                if strip {
                    if fired {
                        paused += dt;
                    } else if was_firing {
                        paused += crate::walls::PAINT_AIM as i32;
                    }
                    was_firing = fired;
                }
                if pause_paint {
                    if fired {
                        strip_paused += dt;
                    } else if strip_firing {
                        strip_paused += crate::walls::PAINT_AIM as i32;
                    }
                    strip_firing = fired;
                }
                if let Some(up) = r.at.swept()
                    && !r.strips.contains(&up)
                {
                    r.strips.push(up);
                }
                self.note(r);
                self.drift(r);
                if r.wary {
                    self.note_risk(r, dt);
                }
            }
            if r.over {
                break;
            }
        }
        crate::rollout::set_envelope_held(false);
        r.part_ends.push(r.at.t() - r.t0);
        r.part += 1;
        if r.at.dead_at().is_some() {
            r.over = true;
        }
        !r.over && !clipped
    }

    /// What came about in a step of a run: eggs, kills, hits, goals met
    fn note(&self, r: &mut Running) {
        r.at.note_hurt();
        r.at.notice(self.brain, &self.scene);
        let now = r.at.t() - r.t0;
        for _ in r.was_banked..r.at.banked() {
            r.banks.push(now);
        }
        r.was_banked = r.at.banked();
        // Every boss dead in the run so far that is not had yet: the gun's, and with the gun apart from the feet each one held
        for (key, _, feet) in r.at.bosses_dead() {
            if r.kills.iter().any(|k| k.key == key) {
                continue;
            }
            r.kills.push(Killed { key, at: now });
            if let Some((kind, place)) = r.at.special_drop(key) {
                // A special can reach a boss with no main-weapon goal or
                // firing window. Its eggs still enter this branch's world.
                let top = kind == crate::world::KIND_PILLAR;
                let mut at = place;
                if top {
                    at[1] += crate::tactics::PILLAR_TOP + crate::tactics::EGG_OVER_TOP;
                } else {
                    at = self.ashore(place, key);
                }
                r.at.drop_eggs(&self.scene, self.brain, at, 3, top);
                continue;
            }
            // Use the actor at death, even when the last take still had it offshore.
            let coming = r.at.arrivals.iter().find(|a| a.key == key);
            if let Some(g) = coming
                .map(|a| a.goal.as_ref())
                .or_else(|| self.goals.iter().find(|g| g.key == key))
                && g.eggs >= 1.0
            {
                let kind = g.kind;
                let top = kind == crate::world::KIND_PILLAR;
                // A new Snatcher has not picked anything up. Its quarry is already lying.
                if kind == crate::world::KIND_SNATCHER && coming.is_some() {
                    continue;
                }
                let actor = r.at.bosses_at().iter().find(|b| b.key == key);
                let mut at = if kind == KIND_EEL {
                    r.at.boss_point_of(&self.scene, key).unwrap_or(feet)
                } else if top {
                    actor.map_or(g.drops, |b| b.pos)
                } else if let Some(b) = actor {
                    self.brain
                        .nav
                        .as_ref()
                        .map_or(b.pos, |n| n.ashore(b.pos, b.fwd))
                } else {
                    self.ashore(g.drops, key)
                };
                if top {
                    at[1] += crate::tactics::PILLAR_TOP + crate::tactics::EGG_OVER_TOP;
                }
                // A Snatcher the mind has lost (its place no number) drops what it has where the look knew it to: no number in a score sorts as
                // the best of all
                if !at.iter().all(|x| x.is_finite()) {
                    at = g.drops;
                }
                r.at.drop_eggs(&self.scene, self.brain, at, g.eggs.round() as usize, top);
            }
        }
        if r.at.hits().len() > r.seen_hits {
            for h in &r.at.hits()[r.seen_hits..] {
                r.hits.push(Hit {
                    at: h.at - r.t0,
                    takes: h.takes,
                    by: hit_name(h.kind),
                    record: h.record,
                });
            }
            r.seen_hits = r.at.hits().len();
        }
        if r.track.is_some()
            && (r.wary || now >= r.last_sample + SAMPLE_EVERY || r.last_sample == i32::MIN)
        {
            r.last_sample = now;
            let sample = Sample {
                t: now,
                q: r.at.q(),
                hp: r.at.hp(),
                head: r.at.eel_head().map(|(h, _)| h),
                part: r.part,
                pace: r.at.pace(),
                gun: r.at.gun_on(),
            };
            if let Some(track) = r.track.as_mut() {
                track.push(sample);
            }
        }
    }

    /// What a run has come to, so far
    pub(crate) fn verdict(&self, r: &Running) -> Verdict {
        self.brain.fresh_looks();
        let at = &r.at;
        Verdict {
            alive: at.dead_at().is_none() && !at.drowned() && r.sea.is_none(),
            hits: r.hits.clone(),
            hp: at.hp(),
            kills: r.kills.clone(),
            part_ends: r.part_ends.clone(),
        }
    }

    /// A sequence run from the world as it stands to its own end
    #[cfg(test)]
    pub(crate) fn run(&self, seq: &Sequence) -> (Verdict, Running) {
        let mut r = self.begin();
        self.note(&mut r);
        for part in &seq.parts {
            if !self.push(&mut r, part) {
                break;
            }
        }
        (self.verdict(&r), r)
    }

    /// The same with its track, to a frame of it where there is one
    pub(crate) fn tracked(&self, seq: &Sequence, until: Option<i32>) -> (Verdict, Vec<Sample>) {
        let mut r = self.begin();
        r.wary = until.is_some();
        r.track = Some(Vec::new());
        self.note(&mut r);
        for part in &seq.parts {
            if let Some(end) = until {
                if r.t() >= end || !self.push_to(&mut r, part, end) {
                    break;
                }
            } else if !self.push(&mut r, part) {
                break;
            }
        }
        (self.verdict(&r), r.track.take().unwrap_or_default())
    }

    /// Where a boss's eggs lie, killed at a place: on the first ground over the water up its own
    /// way out of it where the place is under the line, as the game puts them
    /// ([`crate::nav::Nav::ashore`]). In the water they were none of the basket's
    fn ashore(&self, at: [f32; 3], key: Key) -> [f32; 3] {
        ashore_of(self.brain, self.w, at, key)
    }
}

/// Where a boss killed at a place has its eggs ([`Judge::ashore`]): on the first ground over the water up its forward where the place is under
/// the line
pub(crate) fn ashore_of(brain: &Brain, w: &World, at: [f32; 3], key: Key) -> [f32; 3] {
    // Its forward, the way it walks out of the water; none and only the ground round it is looked at
    let way = w
        .foes
        .iter()
        .find(|s| s.key() == key)
        .map(|s| crate::geom::unit2([s.raw.forward[0], s.raw.forward[2]]))
        .filter(|d| d[0].is_finite() && d[1].is_finite())
        .unwrap_or([0.0, 0.0]);
    brain.nav.as_ref().map_or(at, |nav| nav.ashore(at, way))
}

/// The share of a boss's frames of fire still to go
fn left_share(left: f32, key: Key, judge: &Judge) -> f32 {
    let all = judge.shot(key).map_or(1.0, |b| b.frames()).max(1.0);
    (left / all).clamp(0.0, 1.0)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::goals;
    use crate::nav::Nav;
    use crate::sequences::End;
    use crate::terrain::Grid;
    use crate::world::testing::*;
    use crate::world::{KIND_CHUM, KIND_STINGER, Tracker};
    use gameplay_data::state::Entity;

    fn brain() -> Brain {
        let mut grid = Grid::flat(240, 240, 15.5);
        grid.ox = -60.0;
        grid.oz = -60.0;
        Brain::new(Some(Nav::new(grid, 9.0)))
    }

    fn run_of(foes: Vec<Entity>, eggs: Vec<Entity>, seq: Sequence) -> (Vec<Goal>, Verdict) {
        let b = brain();
        let mut r = row(10, player([0.0, 15.5, 0.0]), foes);
        r.eggs = Some(eggs);
        let w = Tracker::default().see(&r).unwrap();
        let fc = Forecast::new(&w);
        let goals = goals::list(&b, &w, &fc);
        let judge = Judge::new(&b, &w, &fc, &[], &goals, 300);
        let (v, _) = judge.run(&seq);
        (goals, v)
    }

    /// A Chum at the feet's side bites a stand that does nothing: the hit is there with its cause, no death is left out by its age, and the
    /// envelope is no part of it
    #[test]
    fn a_bite_taken_is_in_the_verdict_with_its_cause() {
        let seq = Sequence::new(
            "t",
            vec![Part {
                act: Act::Hold,
                gun: Gun::Meet,
                end: End::frames(200),
            }],
        );
        let mut chum = salmonid(KIND_CHUM, [0.0, 15.5, 5.0], 1000);
        chum.forward = [0.0, 0.0, -1.0];
        let (_, v) = run_of(vec![chum], vec![], seq);
        assert!(
            v.hits.iter().any(|h| h.by == "Chum" && h.takes > 0.0),
            "{v:?}"
        );
        assert!(v.hp < 1000.0);
    }

    /// A boss that stands in reach is dead by its kill, the goal met at its frame, its eggs in what the sequence is worth
    #[test]
    fn a_boss_shot_down_meets_its_goal_at_its_frame() {
        let seq = Sequence::new("t", vec![Part::hold(200, Gun::Boss((1, 1)))]);
        let (_, v) = run_of(
            vec![salmonid(KIND_STINGER, [8.0, 15.5, 0.0], 60)],
            vec![],
            seq,
        );
        assert_eq!(v.kills.len(), 1);
        assert!(v.alive && v.frames() < 200, "it ends at the kill: {v:?}");
    }

    /// A run whose feet are in the water goes no further, and is over
    #[test]
    fn a_run_is_over_in_the_water_and_never_stuck() {
        let seq = Sequence::new(
            "t",
            vec![
                Part::run([1.0, 0.0], 300, Gun::Meet),
                Part::hold(60, Gun::Comers),
            ],
        );
        // Off the edge of the world's ground
        let mut grid = Grid::flat(240, 240, 15.5);
        grid.ox = -60.0;
        grid.oz = -60.0;
        let b = Brain::new(Some(Nav::new(grid, 9.0)));
        let w = Tracker::default()
            .see(&row(10, player([58.0, 15.5, 0.0]), vec![]))
            .unwrap();
        let fc = Forecast::new(&w);
        let goals = goals::list(&b, &w, &fc);
        let judge = Judge::new(&b, &w, &fc, &[], &goals, 300);
        let (v, _) = judge.run(&seq);
        assert!(v.frames() <= 400, "{v:?}");
    }

    /// A run on and on is its own end, and a sequence told twice is the same verdict twice
    /// A climb in the mind stands through its paint at the foot and then goes up, as the drive's chain does, and is on the top at its end
    #[test]
    fn a_climb_stands_through_its_paint_and_then_goes_up() {
        // A platform 4.0 up from x 2 on
        let mut grid = Grid::flat(240, 240, 15.5).platform((124, 160), (100, 140), 19.5);
        grid.ox = -60.0;
        grid.oz = -60.0;
        let b = Brain::new(Some(Nav::new(grid, 9.0)));
        let w = Tracker::default()
            .see(&row(10, player([1.6, 15.5, 0.0]), vec![]))
            .unwrap();
        let fc = Forecast::new(&w);
        let judge = Judge::new(&b, &w, &fc, &[], &[], 300);
        let up = crate::walls::Up::step([1.75, 15.5, 0.0], [2.25, 19.5, 0.0]);
        let seq = Sequence::new(
            "t",
            vec![Part {
                act: Act::Climb { up, frames: 77.0 },
                gun: Gun::Meet,
                end: End {
                    frames: 200,
                    arrived: true,
                    ..End::default()
                },
            }],
        );
        let (v, track) = judge.tracked(&seq, None);
        let paint = crate::walls::paint_frames_about(4.0) as i32;
        assert!(
            track
                .iter()
                .filter(|s| s.t < paint - 6)
                .all(|s| s.q[1] < 15.8),
            "{track:?}"
        );
        assert!(track.last().is_some_and(|s| s.q[1] >= 19.0), "{track:?}");
        assert!(v.frames() >= paint, "{} of {paint}", v.frames());
    }

    #[test]
    fn wall_fire_interrupts_only_the_standing_sweep_and_delays_the_ascent() {
        let run = |distance: f32| {
            let mut grid = Grid::flat(240, 240, 15.5).platform((124, 160), (100, 140), 19.5);
            grid.ox = -60.0;
            grid.oz = -60.0;
            let b = Brain::new(Some(Nav::new(grid, 9.0)));
            let mut chum = salmonid(KIND_CHUM, [1.6 - distance, 15.5, 0.0], 1000);
            chum.forward = [1.0, 0.0, 0.0];
            let w = Tracker::default()
                .see(&row(10, player([1.6, 15.5, 0.0]), vec![chum]))
                .unwrap();
            let fc = Forecast::new(&w);
            let judge = Judge::new(&b, &w, &fc, &[], &[], 300);
            let up = crate::walls::Up::step([1.75, 15.5, 0.0], [2.25, 19.5, 0.0]);
            let part = Part {
                act: Act::Climb { up, frames: 77.0 },
                gun: Gun::Meet,
                end: End {
                    frames: 220,
                    arrived: true,
                    ..End::default()
                },
            };
            let mut run = judge.begin();
            let phases = judge.phases(&part, &run);
            run.painted(up);
            let ready = judge.phases(&part, &run);
            let (_, track) = judge.tracked(&Sequence::new("climb", vec![part]), None);
            assert_eq!(phases.len(), 2);
            assert!(matches!(phases[0].leg.aim, Aim::Strip));
            assert_eq!(ready.len(), 1);
            assert!(!matches!(ready[0].leg.aim, Aim::Strip));
            track.iter().find(|s| s.q[1] > 15.8).expect("rise").t
        };
        assert!(run(3.0) > run(14.0), "the near Chum costs painting time");
    }

    /// From a Fish Stick's stand to its side and up it the mind's gun meets nothing, as the drive's
    /// while the chain swims: a Chum standing by the side bites the feet as they come to it
    #[test]
    fn up_a_fish_sticks_side_the_gun_meets_nothing() {
        let b = brain();
        let mut chum = salmonid(KIND_CHUM, [3.0, 15.5, 2.5], 1000);
        chum.forward = [0.0, 0.0, -1.0];
        let w = Tracker::default()
            .see(&row(10, player([0.0, 15.5, 0.0]), vec![chum]))
            .unwrap();
        let fc = Forecast::new(&w);
        let judge = Judge::new(&b, &w, &fc, &[], &[], 300);
        let seq = Sequence::new(
            "t",
            vec![Part {
                act: Act::Column {
                    axis: [4.6, 15.5, 0.0],
                    top: 25.5,
                    frames: 60.0,
                    up: true,
                },
                gun: Gun::Meet,
                end: End {
                    frames: 200,
                    arrived: true,
                    ..End::default()
                },
            }],
        );
        let (v, _) = judge.run(&seq);
        assert!(v.hits.iter().any(|h| h.by == "Chum"), "{v:?}");
        assert!(v.kills.is_empty(), "{v:?}");
    }

    #[test]
    fn a_run_is_the_same_each_time() {
        let seq = || {
            Sequence::new(
                "t",
                vec![
                    Part::run([1.0, 0.0], 60, Gun::Meet),
                    Part::hold(30, Gun::Comers),
                ],
            )
        };
        let (_, a) = run_of(
            vec![salmonid(KIND_CHUM, [0.0, 15.5, 12.0], 1000)],
            vec![],
            seq(),
        );
        let (_, b) = run_of(
            vec![salmonid(KIND_CHUM, [0.0, 15.5, 12.0], 1000)],
            vec![],
            seq(),
        );
        assert_eq!(a.hp, b.hp);
        assert_eq!(a.hits, b.hits);
        assert_eq!(a.part_ends.len(), 2);
    }

    /// A way across a band of the enemy's ink crossed painting ahead: in the mind its shots lay our
    /// ink along the way and the feet swim on it, so it gets there sooner with less HP lost to the
    /// ink; the plain wade crawls it
    #[test]
    fn a_band_of_the_enemys_ink_crossed_painting_ahead_is_swum_where_its_shots_land() {
        let run = |gun: Gun| {
            let mut b = brain();
            for x in -60..60 {
                for z in -60..60 {
                    let kind = if (2..9).contains(&z) { 2 } else { 0 };
                    b.paint.feet(x as f32, z as f32, kind, 1);
                }
            }
            let w = Tracker::default()
                .see(&row(10, player([0.0, 15.5, 0.0]), vec![]))
                .unwrap();
            let fc = Forecast::new(&w);
            let goals = goals::list(&b, &w, &fc);
            let judge = Judge::new(&b, &w, &fc, &[], &goals, 300);
            let go = Part {
                act: Act::Go(crate::sequences::Route {
                    to: [0.0, 15.5, 12.0],
                    near: 1.0,
                    points: (0..=24).map(|k| [0.0, 15.5, 0.5 * k as f32]).collect(),
                    frames: 120.0,
                }),
                gun,
                end: End {
                    frames: 300,
                    arrived: true,
                    ..End::default()
                },
            };
            let seq = Sequence::new("t", vec![go]);
            let (_, r) = judge.run(&seq);
            (r.part_ends[0], r.at.hp())
        };
        // Measured on this test: there at 96 frames with 928 HP, against the wade's 300 frames, 3.8 short, 578 HP; the tank filled again
        // on our ink past the band
        let (painted_t, painted_hp) = run(Gun::PaintAhead);
        let (waded_t, waded_hp) = run(Gun::Meet);
        assert!(painted_t + 20 < waded_t, "{painted_t} against {waded_t}");
        assert!(
            painted_hp > waded_hp + 20.0,
            "{painted_hp} against {waded_hp}"
        );
    }

    /// A Salmonid with a record of its own
    fn foe(kind: u8, at: [f32; 3], hp: i32, record: u16) -> Entity {
        let mut s = salmonid(kind, at, hp);
        s.record = record;
        s
    }

    /// The gun apart from the feet holds every boss and the gun goes on each whose shots count, its kill as far as it got: a stay with the
    /// gun on what comes kills two Stingers in reach one after the other, where with the part's own gun it shoots neither
    #[test]
    fn with_the_gun_apart_a_stay_kills_every_boss_in_reach_one_after_the_other() {
        let b = brain();
        let r = row(
            10,
            player([0.0, 15.5, 0.0]),
            vec![
                foe(KIND_STINGER, [8.0, 15.5, 0.0], 60, 1),
                foe(KIND_STINGER, [-8.0, 15.5, 0.0], 60, 2),
            ],
        );
        let w = Tracker::default().see(&r).unwrap();
        let fc = Forecast::new(&w);
        let goals = goals::list(&b, &w, &fc);
        let seq = Sequence::new("t", vec![Part::hold(300, Gun::Comers)]);
        let (v, _) = Judge::new(&b, &w, &fc, &[], &goals, 300).run(&seq);
        assert_eq!(v.kills.len(), 2, "{v:?}");
        assert!(v.kills[0].at < v.kills[1].at && v.alive);
    }
}
