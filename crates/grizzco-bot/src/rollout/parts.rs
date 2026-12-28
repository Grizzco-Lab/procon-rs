//! What a shot meets: the parts of a boss that take a hit or stop one, each with its place and
//! its HP, and the shots on their way to them.

use super::{BossAt, BossShots, Brain, Look, State};
use crate::beam::pots::{Pots, RADII};
use crate::bosslaw::{self, Law};
use crate::geom::{along, flat, toward};
use crate::shot::{self, Body, Flight, SHOT_RADIUS};
use crate::world::{
    Foe, KIND_DRIZZLER, KIND_EEL, KIND_FLIPPER, KIND_LID, KIND_PILLAR, KIND_STEELHEAD, KIND_STINGER,
};
use gameplay_data::state::Entity;

type Key = (u16, u16);
type Point = [f32; 3];
type Hp = [i32; 8];

/// The kinds whose own law says when they can be hurt
pub(crate) fn opens(s: &Foe) -> bool {
    matches!(
        s.raw.kind,
        KIND_FLIPPER | KIND_LID | KIND_STEELHEAD | KIND_DRIZZLER
    ) && holders(s).is_some()
}

#[derive(Clone, Debug)]
pub(super) struct Parts {
    pub(super) key: Key,
    pub(super) hp: Hp,
    pub(super) pots: Option<Box<Pots>>,
    pending: Vec<Hit>,
}

#[derive(Clone, Copy, Debug)]
struct Hit {
    at: i32,
    slot: usize,
    damage: i32,
}

pub(crate) fn health(s: &Foe) -> Option<i32> {
    Some(holders(s)?.iter().sum())
}

fn holders(s: &Foe) -> Option<Hp> {
    let n = match s.raw.kind {
        KIND_STINGER => 7,
        KIND_PILLAR => 8,
        KIND_FLIPPER | KIND_LID | KIND_STEELHEAD | KIND_EEL => 1,
        KIND_DRIZZLER => 1,
        _ => return None,
    };
    let mut hp = [0; 8];
    for (h, x) in hp
        .iter_mut()
        .take(n)
        .zip(s.raw.hp.iter().chain(&s.raw.hp_past))
    {
        *h = (*x).max(0);
    }
    if s.raw.kind == KIND_FLIPPER
        && s.raw.behaviour_state == crate::danger::FLIPPER_DOWN
        && s.raw.state_time == 0.
        && hp[0] > 3000
    {
        hp[0] -= crate::ring::damage(hp[0]);
    }
    Some(hp)
}

impl Parts {
    /// Whether any of it is left
    pub(super) fn living(&self) -> bool {
        self.hp.iter().any(|h| *h > 0)
    }

    pub(super) fn eel(hp: i32) -> Self {
        let mut values = [0; 8];
        values[0] = hp;
        Self {
            key: super::SPAWNED_EEL,
            hp: values,
            pots: None,
            pending: vec![],
        }
    }

    pub(super) fn row(s: &Foe) -> Option<Self> {
        let hp = holders(s)?;
        Some(Self {
            key: s.key(),
            hp,
            pots: (s.raw.kind == KIND_STINGER).then(|| Box::new(Pots::from_row(s))),
            pending: vec![],
        })
    }

    pub(super) fn born(b: &BossAt) -> Option<Self> {
        if !matches!(b.kind, KIND_STINGER | KIND_LID | KIND_FLIPPER | KIND_PILLAR)
            && !(b.kind == KIND_STEELHEAD || (b.kind == KIND_DRIZZLER))
        {
            return None;
        }
        let (n, amount) = b.receivers()?;
        let mut hp = [0; 8];
        hp[..n].fill(amount);
        Some(Self {
            key: b.key,
            hp,
            pots: (b.kind == KIND_STINGER).then(|| Box::new(Pots::born(b.pos))),
            pending: vec![],
        })
    }

    pub(super) fn move_pots(&mut self, at: Point, t: i32) {
        let hp = self.hp_at(t);
        if let Some(p) = self.pots.as_mut() {
            p.step(at, &hp)
        }
    }

    pub(super) fn project(&self, r: &mut Entity) {
        let n = match r.kind {
            KIND_STINGER => 7,
            KIND_PILLAR => 8,
            _ => 1,
        };
        for (slot, h) in r.hp.iter_mut().chain(&mut r.hp_past).take(n).enumerate() {
            *h = self.hp[slot];
            if let Some(p) = self.pots.as_ref() {
                r.weak[slot] = p.centre(slot)
            }
        }
    }

    fn hp_at(&self, t: i32) -> Hp {
        let mut hp = self.hp;
        for h in &self.pending {
            if h.at <= t {
                hp[h.slot] = (hp[h.slot] - h.damage).max(0);
            }
        }
        hp
    }

    pub(super) fn land(&mut self, at: f32) -> Option<i32> {
        let index = self.pending.iter().position(|h| h.at == at as i32)?;
        let h = self.pending.remove(index);
        self.hp[h.slot] = (self.hp[h.slot] - h.damage).max(0);
        Some(self.hp.iter().sum())
    }

    /// Damage from elsewhere, by what it has left of each part; what they have left together
    pub(super) fn left(&mut self, hp: &Hp) -> i32 {
        for (own, left) in self.hp.iter_mut().zip(hp) {
            *own = (*own).min((*left).max(0));
        }
        self.hp.iter().sum()
    }

    fn bottom(&self, t: i32) -> Option<Point> {
        let p = self.pots.as_ref()?;
        let hp = self.hp_at(t);
        (0..7)
            .filter(|&i| hp[i] > 0)
            .map(|i| p.centre(i))
            .min_by(|a, b| a[1].total_cmp(&b[1]))
    }
}

impl State {
    pub(super) fn parts_of(&self, key: Key) -> Option<&Parts> {
        self.parts.iter().find(|p| p.key == key)
    }
}

fn up(mut p: Point, y: f32) -> Point {
    p[1] += y;
    p
}

/// Whether a Steelhead's bomb takes shots: from the frame of its throw it swells at until it goes.
fn steel(a: Option<&BossAt>, foe: &Foe, t: i32) -> bool {
    if let Some(Law::Steelhead(l)) = a.map(|a| a.law) {
        return l.bare();
    }
    let s = &foe.raw;
    let age = s.state_time + t as f32;
    matches!(s.behaviour_state, 5 | 6)
        && age < 166.
        && (s.flags & 1 != 0 || (s.state_time < 79. && age >= 79.))
}

/// How long before its bomb goes a Steelhead's way is held, as an age of its throw (164.6 less 90)
const STEEL_HOLDS: f32 = 74.0;

/// Where the gun is to point on a Steelhead in its throw: over its weak place, its way the one to the feet until it is held
fn steel_aim(a: &BossAt, q: Point) -> Point {
    let Law::Steelhead(l) = a.law else {
        return up(a.pos, 7.5);
    };
    let fwd = if l.age >= STEEL_HOLDS {
        a.fwd
    } else {
        toward(a.pos, q)
    };
    up(bosslaw::steel_weak(a.pos, fwd, l.age.max(88.0)).0, 0.65)
}

/// A shot's step against a Steelhead's weak place and its head: none for neither, `Some(None)` for its head first, which ends the shot
fn steel_meets(a: &BossAt, p: Point, q: Point) -> Option<Option<f32>> {
    let Law::Steelhead(l) = a.law else {
        return None;
    };
    if !l.bare() {
        return None;
    }
    let (weak, head) = bosslaw::steel_weak(a.pos, a.fwd, l.age);
    // Which of the two its way comes to first: from three steps back, as the balls overlap
    let from = along(p, along(q, p, -1.), -3.);
    let first = |c, r| crate::fishlaw::point_meets(from, q, c, r + SHOT_RADIUS);
    let met = crate::fishlaw::point_meets(p, q, weak, 1. + SHOT_RADIUS);
    if first(head, bosslaw::STEEL_HEAD).is_some_and(|h| first(weak, 1.).is_none_or(|w| h < w)) {
        // Only one that comes to either of them now is over
        let now = crate::fishlaw::point_meets(p, q, head, bosslaw::STEEL_HEAD + SHOT_RADIUS);
        return (met.is_some() || now.is_some()).then_some(None);
    }
    met.map(Some)
}

fn head(look: &Look, b: &BossAt) -> Point {
    look.w
        .foes
        .iter()
        .find(|s| s.key() == b.key)
        .and_then(|s| s.weak(0).map(|p| along(b.pos, along(p, s.pos, -1.), 1.)))
        .unwrap_or_else(|| up(b.pos, crate::tactics::LID_HEAD_UP))
}

/// A Drizzler's inside while it is bare: a ball of radius [`RAIN_INSIDE`]
fn inside(b: &BossAt) -> Option<Point> {
    let Law::Drizzler(d) = b.law else { return None };
    d.inside().map(|h| up(b.pos, h))
}

/// Whether its umbrella stops a shot on its way to its inside: a hard ball of 1.5 some 1.75 over it
///, met first from over it and not from under it
fn umbrella(b: &BossAt, p: Point, q: Point, at: f32) -> bool {
    let (Law::Drizzler(d), Some(w)) = (b.law, inside(b)) else {
        return false;
    };
    d.covered()
        && crate::fishlaw::point_meets(p, q, up(w, 1.75), 1.5 + SHOT_RADIUS).is_some_and(|u| u < at)
}

const RAIN_INSIDE: f32 = 1.8;

fn dolphin(b: &BossAt) -> Option<Body> {
    let Law::Flipper(f) = b.law else { return None };
    // Back up again it cannot be hit
    if f.state == crate::danger::FLIPPER_DOWN && f.age >= 249. {
        return None;
    }
    // It takes shots as it comes up late in its wait and at the start of its throw, then again in
    // its jump, as measured.
    let emerging = (f.state == bosslaw::FLIP_WAIT && (130.0..151.).contains(&f.age))
        || (f.state == bosslaw::FLIP_THROW && f.age <= 20.);
    if !emerging
        && !matches!(
            f.state,
            bosslaw::FLIP_JUMP
                | bosslaw::FLIP_DIVE_START
                | bosslaw::FLIP_DIVE
                | crate::danger::FLIPPER_DOWN
        )
    {
        return None;
    }
    Some(Body {
        a: crate::beam::in_world(b.pos, b.fwd, [0., -0.463863, 2.128071]),
        b: crate::beam::in_world(b.pos, b.fwd, [0., 0., -1.]),
        r: 1.4,
        v: [0.; 3],
    })
}

fn first_pot(p: Point, q: Point, before: &Pots, after: &Pots, hp: &Hp) -> Option<(f32, usize)> {
    RADII
        .iter()
        .enumerate()
        .filter(|(k, _)| hp[*k] > 0)
        .filter_map(|(k, &r)| {
            crate::fishlaw::point_meets(
                along(p, before.centre(k), -1.),
                along(q, after.centre(k), -1.),
                [0.; 3],
                r + SHOT_RADIUS,
            )
            .map(|u| (u, k))
        })
        .min_by(|a, b| a.0.total_cmp(&b.0))
}

/// Whether a shot is stopped by the curtain that hangs from a hovering Lid's rim to the ground.
fn barrier(p: Point, q: Point, centre: Point) -> bool {
    let r = 4.2 + SHOT_RADIUS;
    let project = |x: Point| [x[0] - centre[0], 0., x[2] - centre[2]];
    let a = project(p);
    let b = project(q);
    // Only a crossing from outside meets the outer face. A shot starting
    // inside the curtain can still hit an actor inside it.
    if a[0] * a[0] + a[2] * a[2] < r * r {
        return false;
    }
    crate::fishlaw::point_meets(a, b, [0.; 3], r).is_some_and(|u| {
        let y = p[1] + u * (q[1] - p[1]) - centre[1];
        (-40.5 - SHOT_RADIUS..=-0.5 + SHOT_RADIUS).contains(&y)
    })
}

/// Only test cover along the flight to a contact. Keep entry fractions on the
/// last segment so a wall behind a pot cannot absorb the shot.
fn covered(
    st: &State,
    mut f: Flight,
    age: u32,
    u: f32,
    solids: &[shot::Solid],
    grid: Option<&crate::terrain::Grid>,
) -> bool {
    let lids = st
        .bosses_at
        .iter()
        .filter(|a| matches!(a.law, Law::Lid(l) if l.state == bosslaw::LID_STANDBY));
    while f.age <= age {
        let a = f.age;
        let p = f.at;
        f.step();
        let q = if a == age {
            along(p, along(f.at, p, -1.), u)
        } else {
            f.at
        };
        if lids.clone().any(|a| barrier(p, q, a.pos))
            || grid.is_some_and(|g| shot::stage_meets(g, p, q).is_some())
            || solids
                .iter()
                .any(|s| shot::meets_solid_at(p, q, s, a as f32).is_some())
        {
            return true;
        }
        for c in &st.comers {
            if c.hp <= 0.
                || !crate::world::is_lesser(c.kind)
                || c.rising
                || (c.pos[0] - p[0]).abs() > 3. + c.speed * a as f32
                || (c.pos[2] - p[2]).abs() > 3. + c.speed * a as f32
            {
                continue;
            }
            if let Some(mut body) = Brain::comer_body(c, st.q) {
                body.a = along(body.a, body.v, a as f32);
                body.b = along(body.b, body.v, a as f32);
                if shot::meets_now(p, q, &body).is_some() {
                    return true;
                }
            }
        }
    }
    false
}

/// What of the bosses' bodies a shot's step meets first where they are now: how far along it, the boss and its holder. The Steel Eel's driver is
/// [`super::fly_given`]'s own
pub(super) fn step_meets(look: &Look, st: &State, p: Point, q: Point) -> Option<(f32, Key, usize)> {
    let ball = |c: Point, r: f32| crate::fishlaw::point_meets(p, q, c, r + SHOT_RADIUS);
    st.parts
        .iter()
        .filter_map(|parts| {
            let a = st.bosses_at.iter().find(|a| a.key == parts.key)?;
            if flat(a.pos, q) > 12.
                || parts.hp.iter().all(|h| *h <= 0)
                || st.boss_of(a.key).is_none()
            {
                return None;
            }
            let (at, slot) = match a.kind {
                KIND_STINGER => {
                    let pots = parts.pots.as_deref()?;
                    first_pot(p, q, pots, pots, &parts.hp)?
                }
                KIND_PILLAR => {
                    let fish = st.boss_of(a.key)?.0.fish?;
                    fish.meets_any(&parts.hp, st.t as f32, p, q)?
                }
                KIND_LID => {
                    if crate::lidtop::hides(a.pos, p, SHOT_RADIUS)
                        || crate::lidtop::hides(a.pos, q, SHOT_RADIUS)
                    {
                        return None;
                    }
                    (ball(head(look, a), 1.)?, 0)
                }
                KIND_FLIPPER => (shot::meets_now(p, q, &dolphin(a)?)?, 0),
                KIND_DRIZZLER => {
                    let at = ball(inside(a)?, RAIN_INSIDE)?;
                    if umbrella(a, p, q, at) {
                        return None;
                    }
                    (at, 0)
                }
                KIND_STEELHEAD => {
                    let Law::Steelhead(l) = a.law else {
                        return None;
                    };
                    if !l.bare() {
                        return None;
                    }
                    {
                        let (weak, head) = bosslaw::steel_weak(a.pos, a.fwd, l.age);
                        let at = ball(weak, 1.)?;
                        // Which of the two its way comes to first: from three steps back, as the balls overlap
                        let from = along(p, along(q, p, -1.), -3.);
                        let first = |c, r| crate::fishlaw::point_meets(from, q, c, r + SHOT_RADIUS);
                        if first(head, bosslaw::STEEL_HEAD)
                            .is_some_and(|h| first(weak, 1.).is_none_or(|w| h < w))
                        {
                            return None;
                        }
                        return (parts.hp[0] > 0).then_some((at, a.key, 0));
                    }
                }
                _ => return None,
            };
            (parts.hp[slot] > 0).then_some((at, a.key, slot))
        })
        .min_by(|a, b| a.0.total_cmp(&b.0))
}

/// A shot already in the air has met a boss's holder: due at once, for [`Brain::boss_shots_land`]
pub(super) fn given_hit(st: &mut State, key: Key, slot: usize, damage: f32) {
    let t = st.t;
    if let Some(parts) = st.parts.iter_mut().find(|p| p.key == key) {
        parts.pending.push(Hit {
            at: t,
            slot,
            damage: damage as i32,
        });
    }
    let due = (t as f32, damage);
    let (flights, n) = match st.held.iter_mut().find(|h| h.boss.key == key) {
        Some(h) => (&mut h.in_flight, &mut h.in_flight_n),
        None => (&mut st.in_flight, &mut st.in_flight_n),
    };
    if *n < super::SHOTS_IN_FLIGHT {
        flights[*n] = due;
        *n += 1;
    }
}

/// A place to hurt a boss from
#[derive(Clone, Copy, Debug)]
pub(crate) struct Stand {
    pub key: Key,
    pub at: Point,
    /// Where the feet go first: under a hovering Lid
    pub via: Option<Point>,
    /// When the feet are there, and from when to when the body is bare then, frames from now
    pub arrive: f32,
    pub opens: f32,
    pub shuts: f32,
    /// What there is to take
    pub hp: f32,
}

/// The frames between the times a boss's body is looked at for its stands
const LOOKS_EVERY: i32 = 6;
/// How much farther off a stand's shots still have to tell, and how far off its axis a Fish Stick
/// is shot from at the most
const SPARE: f32 = 0.8;
const FISH_FROM: f32 = 7.5;
/// Two stands against one boss this far apart
const STANDS_APART: f32 = 3.0;
const STANDS: usize = 2;
/// How near its axis the feet go under a Lid, just within its trigger of 4.5, and how long they
/// have to get out from under it before it is down ([`bosslaw`]'s charge 40 and fall 14). By a
/// place farther in, the way there had set it off 54 frames before the feet were
const UNDER: f32 = 4.3;
const OUT_BEFORE: f32 = 50.0;

/// [`super::mind::Mind::stands_against`]
pub(super) fn stands(
    brain: &Brain,
    look: &Look,
    st: &State,
    key: Key,
    spots: &[crate::sequences::Spot],
    frames: i32,
) -> Vec<Stand> {
    let Some((b, _, None)) = st.boss_of(key) else {
        return Vec::new();
    };
    let Some(i) = st.bosses_at.iter().position(|a| a.key == key) else {
        return Vec::new();
    };
    let hp: i32 = st.parts_of(key).map_or(0, |p| p.hp.iter().sum());
    let foe = look.w.foes.iter().find(|s| s.key() == key);
    let swim = crate::brain::SWIM;
    // The boss as its law has it with the feet at a place, every so many frames
    let along_its_law = |feet: Point, mut a: BossAt, from: i32| {
        let ground = |p: Point| brain.boss_ground(p);
        let ctx = bosslaw::Ctx {
            feet,
            ground: &ground,
            water: brain.nav.as_ref().map_or(0., |n| n.water),
            eggs: &[],
        };
        let mut out = Vec::new();
        for t in from..frames {
            if (t - from) % LOOKS_EVERY == 0 {
                out.push((t, a));
            }
            a.law.step(&mut a.pos, &ctx);
        }
        out
    };
    let bare = |t: i32, a: &BossAt| match a.kind {
        KIND_LID => matches!(a.law, Law::Lid(l) if l.state == bosslaw::LID_DOWN),
        KIND_FLIPPER => dolphin(a).is_some(),
        KIND_DRIZZLER => inside(a).is_some(),
        KIND_STEELHEAD => foe.is_some_and(|s| steel(Some(a), s, t)),
        _ => true,
    };
    let now = st.bosses_at[i];
    let mut poses = along_its_law(st.q, now, 0);
    let mut via = None;
    // A Lid that would not come down on the feet where they are does on feet gone under it
    if let Law::Lid(l) = now.law
        && !poses.iter().any(|(t, a)| bare(*t, a))
        && matches!(
            l.state,
            bosslaw::LID_STANDBY | bosslaw::LID_STANDBY_START | bosslaw::LID_LINEAR
        )
    {
        // The soonest place under it: it charges as the feet come within its trigger, and they are out again by the way they came
        let Some(s) = spots
            .iter()
            .filter(|s| flat(s.at, now.pos) <= UNDER && !s.up && s.at[1] < now.pos[1] - 2.0)
            .min_by(|a, b| a.frames.total_cmp(&b.frames))
        else {
            return Vec::new();
        };
        let there = s.frames.ceil() as i32;
        if there >= frames - 60 {
            return Vec::new();
        }
        let mut a = now;
        if let Some((_, p)) = poses.iter().rev().find(|(t, _)| *t <= there) {
            a = *p;
        }
        poses = along_its_law(s.at, a, there);
        via = Some((s.at, s.frames));
    }
    let times: Vec<(i32, BossAt)> = poses.into_iter().filter(|(t, a)| bare(*t, a)).collect();
    let (Some(&(_, first)), Some(&(last, _))) = (times.first(), times.last()) else {
        return Vec::new();
    };
    let reach = crate::gun::reach() + crate::fishlaw::CIRCLE + 2.;
    let mut at_it = st.clone();
    let mut out: Vec<Stand> = Vec::new();
    for s in spots {
        if out.len() >= STANDS {
            break;
        }
        let arrive = via.map_or(s.frames, |(from, t)| t + flat(from, s.at) / swim);
        if s.shore
            || flat(s.at, first.pos) > reach
            || (now.kind == KIND_PILLAR && flat(s.at, now.pos) > FISH_FROM)
            || arrive >= last as f32
            || via.is_some_and(|(from, _)| {
                flat(s.at, now.pos) < 5.0
                    || flat(from, s.at) / swim > OUT_BEFORE
                    || (from[1] - s.at[1]).abs() > 1.5
            })
            || out.iter().any(|o| flat(o.at, s.at) < STANDS_APART)
        {
            continue;
        }
        let Some(&(t, a)) = times.iter().find(|(t, _)| *t as f32 >= arrive) else {
            continue;
        };
        at_it.t = t;
        at_it.parts_t = t;
        at_it.bosses_at[i] = a;
        // And from a little farther off as well: the last of the reach is had by the straight shot alone, not by its spread
        let away = toward(a.pos, s.at);
        let mut hurts = |q: Point| {
            at_it.q = q;
            brain.counts_now(look, &at_it, &b, None)
        };
        if !hurts(s.at)
            || !hurts([
                s.at[0] + away[0] * SPARE,
                s.at[1],
                s.at[2] + away[1] * SPARE,
            ])
        {
            continue;
        }
        // Bare from then as long as it stays so
        let shuts = times
            .iter()
            .skip_while(|x| x.0 < t)
            .zip(t..)
            .take_while(|((at, _), k)| *at == t + (k - t) * LOOKS_EVERY)
            .last()
            .map_or(t, |((at, _), _)| *at + LOOKS_EVERY);
        out.push(Stand {
            key,
            at: s.at,
            via: via.map(|v| v.0),
            arrive,
            opens: t as f32,
            shuts: shuts as f32,
            hp: hp as f32,
        });
    }
    out
}

/// A Fish Stick's fish the gun goes for now, and the frames till it comes by ([`crate::fishlaw::led`]): none whose death is in the air
fn led(st: &State, b: &BossShots, parts: &Parts) -> Option<(Point, f32)> {
    let hp = parts.hp_at(st.t + shot::LOB_AGES as i32);
    crate::fishlaw::led(b.fish.as_ref()?, &hp, st.q, st.t as f32)
}

impl Brain {
    /// A non-Eel actor's point for aiming. All collision decisions below
    /// use the whole set of living parts, irrespective of this choice.
    pub(super) fn part_point(look: &Look, st: &State, b: &BossShots) -> Option<Point> {
        let parts = st.parts_of(b.key)?;
        let a = st.bosses_at.iter().find(|a| a.key == b.key)?;
        match a.kind {
            KIND_STINGER => parts.bottom(st.t),
            KIND_PILLAR => led(st, b, parts).map(|l| l.0),
            KIND_FLIPPER => dolphin(a).map(|body| along(body.a, along(body.b, body.a, -1.), 0.5)),
            KIND_LID => Some(up(head(look, a), crate::world::LID_OVER)),
            KIND_STEELHEAD => Some(steel_aim(a, st.q)),
            KIND_DRIZZLER => inside(a),
            _ => None,
        }
    }

    /// The look uses the drawn projectile for part contacts. A mean over a
    /// fan of shots cannot choose which physical pot to remove or what falls.
    #[allow(clippy::too_many_arguments)]
    fn part_contact(
        &self,
        look: &Look,
        st: &State,
        b: &BossShots,
        body: &Body,
        launch: &mut Flight,
        t: i32,
        solids: &[shot::Solid],
    ) -> Option<(usize, u32)> {
        let parts = st.parts_of(b.key)?;
        let grid = self.nav.as_ref().map(|n| &n.grid);
        let mut a = st.bosses_at.iter().find(|a| a.key == b.key).copied();
        let kind = a.as_ref().map_or(KIND_EEL, |a| a.kind);
        let mut pots = parts.pots.as_deref().copied();
        let ctx = bosslaw::Ctx {
            feet: st.q,
            ground: &|p| self.boss_ground(p),
            water: self.nav.as_ref().map_or(0., |n| n.water),
            eggs: &[],
        };
        // The hands ask from the present pose. A shot in a multi-frame
        // step can be due between that pose and the world's next update.
        if let Some(actor) = &mut a
            && matches!(
                kind,
                KIND_STINGER | KIND_FLIPPER | KIND_LID | KIND_DRIZZLER | KIND_STEELHEAD
            )
        {
            let from = st.parts_t.max(actor.came);
            for frame in from..t {
                let old = actor.pos;
                actor.law.step(&mut actor.pos, &ctx);
                if let Some(p) = &mut pots {
                    if old != actor.pos {
                        actor.fwd = toward(old, actor.pos)
                    }
                    p.step(actor.pos, &parts.hp_at(frame));
                }
            }
        }
        let start = *launch;
        let mut f = start;
        let mut hp = parts.hp;
        let far = flat(f.at, body.a)
            + match kind {
                KIND_PILLAR => 2. * crate::fishlaw::CIRCLE + 2.,
                KIND_STINGER => 6.,
                _ => 4.,
            };
        let foe = look.w.foes.iter().find(|s| s.key() == b.key);
        while f.age < shot::LOB_AGES {
            let age = f.age;
            let now = t + age as i32;
            if !parts.pending.is_empty() {
                hp = parts.hp_at(now);
            }
            let p = f.at;
            f.step();
            let q = f.at;
            let met = match kind {
                KIND_STINGER => {
                    let a = a.as_mut()?;
                    let pots = pots.as_mut()?;
                    let before = *pots;
                    let old = a.pos;
                    a.law.step(&mut a.pos, &ctx);
                    if old != a.pos {
                        a.fwd = toward(old, a.pos)
                    }
                    pots.step(a.pos, &hp);
                    first_pot(p, q, &before, pots, &hp)
                }
                KIND_PILLAR => {
                    let fish = b.fish.as_ref()?;
                    let m = fish.meets_any(&hp, now as f32, p, q);
                    if crate::fishlaw::column_meets(fish.axis, fish.forward, p, q, SHOT_RADIUS)
                        .is_some_and(|u| m.is_none_or(|z| u <= z.0))
                    {
                        return None;
                    }
                    if m.is_none()
                        && f.vel[1] < 0.
                        && q[1] < fish.axis[1] + crate::fishlaw::HEIGHT - 2.1
                    {
                        return None;
                    }
                    m
                }
                KIND_LID | KIND_FLIPPER => {
                    let a = a.as_mut()?;
                    let old = a.pos;
                    a.law.step(&mut a.pos, &ctx);
                    let p = along(p, along(a.pos, old, -1.), 1.);
                    if kind == KIND_LID {
                        let centre = head(look, a);
                        if crate::lidtop::hides(a.pos, p, SHOT_RADIUS)
                            || crate::lidtop::hides(a.pos, q, SHOT_RADIUS)
                        {
                            return None;
                        }
                        crate::fishlaw::point_meets(p, q, centre, 1. + SHOT_RADIUS).map(|u| (u, 0))
                    } else {
                        dolphin(a)
                            .and_then(|b| shot::meets_now(p, q, &b))
                            .map(|u| (u, 0))
                    }
                }
                KIND_DRIZZLER => {
                    let a = a.as_mut()?;
                    a.law.step(&mut a.pos, &ctx);
                    let met = inside(a).and_then(|w| {
                        crate::fishlaw::point_meets(p, q, w, RAIN_INSIDE + SHOT_RADIUS)
                    });
                    if umbrella(a, p, q, met.unwrap_or(1.0)) {
                        return None;
                    }
                    inside(a)?;
                    met.map(|u| (u, 0))
                }
                KIND_STEELHEAD => {
                    // One that came out in the run has no row of its own, only its actor
                    let stands = a.as_ref().map(|a| a.pos).or(foe.map(|s| s.pos))?;
                    let hard = Body {
                        a: up(stands, 1.6),
                        b: up(stands, 3.6),
                        r: 1.6,
                        v: [0.; 3],
                    };
                    if shot::meets_now(p, q, &hard).is_some() {
                        return None;
                    }
                    if let Some(a) = a.as_mut() {
                        a.law.step(&mut a.pos, &ctx);
                    }
                    match (a.as_ref(), foe) {
                        (Some(a), _) => match steel_meets(a, p, q) {
                            Some(met) => Some((met?, 0)),
                            None => None,
                        },
                        (a, Some(s)) if steel(a, s, now) => {
                            crate::fishlaw::point_meets(p, q, b.at, 1. + SHOT_RADIUS)
                                .map(|u| (u, 0))
                        }
                        _ => None,
                    }
                }
                KIND_EEL => {
                    let a = along(body.a, body.v, age as f32);
                    crate::fishlaw::point_meets(p, along(q, body.v, -1.), a, body.r + SHOT_RADIUS)
                        .map(|u| (u, 0))
                }
                _ => return None,
            };
            if let Some((u, k)) = met {
                // The game's field sweep stops the shot centre one radius
                // above the sea. A submerged centre can still protrude.
                if self
                    .nav
                    .as_ref()
                    .is_some_and(|n| p[1] + u * (q[1] - p[1]) <= n.water + SHOT_RADIUS)
                {
                    return None;
                }
                return (hp[k] > 0 && !covered(st, start, age, u, solids, grid))
                    .then_some((k, age));
            }
            if flat(start.at, q) > far || (f.vel[1] < 0. && q[1] < ctx.water) {
                break;
            }
        }
        None
    }

    #[allow(clippy::too_many_arguments)]
    pub(super) fn parts_shot(
        &self,
        look: &Look,
        st: &mut State,
        b: &BossShots,
        body: &Body,
        mut flight: Flight,
        shot_t: f32,
        solids: &[shot::Solid],
    ) -> f32 {
        let other;
        let solids = if solids.is_empty() {
            other = super::eel_solids_in(look, st);
            &other[..]
        } else {
            solids
        };
        let hit = self.part_contact(look, st, b, body, &mut flight, shot_t as i32, solids);
        self.own_fires(look, st, flight, hit.map(|(_, a)| a), shot_t);
        st.fired_age = hit.map_or(0., |(_, a)| a as f32);
        let Some((slot, age)) = hit else { return 0. };
        let at = shot_t as i32 + age as i32 + 1;
        let parts = st.parts.iter_mut().find(|p| p.key == b.key).unwrap();
        let damage = (shot::damage_at(age) as i32).min(parts.hp_at(at)[slot]);
        if damage > 0 && st.in_flight_n < super::SHOTS_IN_FLIGHT {
            parts.pending.push(Hit { at, slot, damage });
        }
        damage as f32
    }
}

impl Brain {
    pub(super) fn target_now(
        look: &Look,
        st: &State,
        b: &BossShots,
        t: f32,
        body: Option<&[Point]>,
    ) -> (Point, Body) {
        if let Some(at) = Self::part_point(look, st, b) {
            return (
                at,
                Body {
                    a: at,
                    b: at,
                    r: b.receiver,
                    v: [0.; 3],
                },
            );
        }
        let (at, mut target) = Self::boss_target(look, b, st.q, t, body);
        if st.parts_of(b.key).is_some()
            && let Some(e) = super::eel_of(look, st)
            && let Some(points) = body.filter(|p| p.len() >= 2)
            && (b.by_trail || b.key == super::SPAWNED_EEL)
        {
            let n = points.len();
            let tail = points[n - 1];
            let forward = toward(tail, points[n - 2]);
            if t >= e.still && flat(tail, points[n - 2]) > 0.01 {
                let speed = crate::danger::EEL_SPEED;
                target.v = [speed * forward[0], 0., speed * forward[1]];
            }
        }
        (at, target)
    }

    /// While turning, keep steering to the intended holder, but hold the
    /// trigger until the current launch would meet one. Spread is drawn
    /// once, only on release.
    pub(super) fn part_trigger(
        &self,
        look: &Look,
        st: &State,
        b: &BossShots,
        body: &Body,
        launch: shot::Launch,
        t: i32,
    ) -> bool {
        self.part_contact(
            look,
            st,
            b,
            body,
            &mut launch.flight(0.),
            t,
            &super::eel_solids_in(look, st),
        )
        .is_some()
    }

    /// Ask whether the shot we can aim here meets a live holder. This is
    /// separate from the trigger check once the camera has actually turned.
    pub(super) fn counts_now(
        &self,
        look: &Look,
        st: &State,
        b: &BossShots,
        trail: Option<&[Point]>,
    ) -> bool {
        let Some(parts) = st.parts_of(b.key) else {
            return self.boss_tells(look, b, st.q, st.t as f32, trail);
        };
        let hp = parts.hp_at(st.t + shot::LOB_AGES as i32);
        if !hp.iter().any(|h| *h > 0) {
            return false;
        }
        let q = st.q;
        let Some(a) = st.bosses_at.iter().find(|a| a.key == b.key) else {
            // The driver is carried by the Eel trail, outside bosses_at.
            if !self.boss_tells(look, b, q, st.t as f32, trail) {
                return false;
            }
            let (point, body) = Self::target_now(look, st, b, st.t as f32, trail);
            let (to, pitch) = self.drives_aim(q, point, &body, b.radius, true, true);
            let mut f = shot::Launch::of(
                q,
                [st.vel_was[0], 0., st.vel_was[1]],
                [to[0], 0., to[1]],
                pitch,
            )
            .flight(0.);
            let solids = super::eel_solids_in(look, st);
            return self
                .part_contact(look, st, b, &body, &mut f, st.t, &solids)
                .is_some();
        };
        if flat(q, a.pos) > crate::gun::reach() + crate::fishlaw::CIRCLE + 2.
            && a.kind != KIND_PILLAR
        {
            return false;
        }
        // For a passing fish the lead gives both the aim and the wait.
        let mut at = st.t;
        let point = if a.kind == KIND_PILLAR {
            let Some((point, wait)) = b
                .fish
                .as_ref()
                .and_then(|fish| crate::fishlaw::led(fish, &hp, q, st.t as f32))
                .filter(|l| l.1 <= crate::fishlaw::WAITS)
            else {
                return false;
            };
            at += crate::fishlaw::LEAD + wait.ceil() as i32;
            point
        } else if let Some(point) = Self::part_point(look, st, b) {
            point
        } else {
            return false;
        };
        if a.kind != KIND_PILLAR && !crate::gun::reaches(q, point, b.receiver + SHOT_RADIUS) {
            return false;
        }
        let body = Body {
            a: point,
            b: point,
            r: b.receiver,
            v: [0.; 3],
        };
        let mut f = crate::fishlaw::aimed_flight(q, point);
        let solids = super::eel_solids_in(look, st);
        self.part_contact(look, st, b, &body, &mut f, at, &solids)
            .is_some()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::world::{Tracker, testing::*};

    fn seen(e: Entity) -> Foe {
        Tracker::default()
            .see(&row(1, player([0.; 3]), vec![e]))
            .unwrap()
            .foes
            .remove(0)
    }

    #[test]
    fn a_lid_spends_shots_below_it_without_turning_its_inside_solid() {
        let lid = [-7.01, 24.87, -5.04];
        assert!(barrier([-12.1, 18.2, -3.7], [-10.9, 19.1, -3.7], lid));
        assert!(!barrier([-12.1, 25., -3.7], [-10.9, 26., -3.7], lid));
        assert!(!barrier([-8., 18., -5.], [-7., 18., -5.], lid));
    }

    #[test]
    fn first_surface_wins_even_when_a_smaller_pot_has_the_nearer_centre() {
        let mut e = salmonid(KIND_STINGER, [0.; 3], 600);
        e.hp.fill(600);
        e.weak[0] = [0., 2., 5.2];
        e.weak[2] = [0., 2., 5.];
        let mut hp = [600, 0, 600, 0, 0, 0, 0, 0];
        let p = Pots::from_row(&seen(e));
        let hit = |hp: &Hp| first_pot([0., 2., 3.], [0., 2., 4.], &p, &p, hp).unwrap();
        assert_eq!(hit(&hp).1, 0);
        hp[0] = 0;
        assert_eq!(hit(&hp).1, 2);
    }

    #[test]
    fn pending_hits_are_local_to_the_slot_time_and_branch() {
        let mut e = salmonid(KIND_PILLAR, [0.; 3], 320);
        e.hp.fill(320);
        e.hp_past.fill(320);
        let mut p = Parts::row(&seen(e)).unwrap();
        let other = p.clone();
        p.pending.push(Hit {
            at: 11,
            slot: 7,
            damage: 320,
        });
        p.pending.push(Hit {
            at: 9,
            slot: 0,
            damage: 320,
        });
        assert_eq!(p.hp_at(8), [320; 8]);
        assert_eq!(p.hp_at(10), [0, 320, 320, 320, 320, 320, 320, 320]);
        assert_eq!(p.hp_at(11)[7], 0);
        assert_eq!(p.land(9.), Some(7 * 320));
        p.project(&mut e);
        assert_eq!(e.hp[0], 0);
        assert_eq!(e.hp_past[4], 320);
        assert_eq!(p.land(11.), Some(6 * 320));
        assert_eq!(p.land(11.), None);
        p.project(&mut e);
        assert_eq!(e.hp_past[4], 0);
        assert_eq!(other.hp_at(11), [320; 8]);
    }

    #[test]
    fn flipper_down_does_not_spend_a_future_capture_or_spend_it_twice() {
        let mut e = salmonid(KIND_FLIPPER, [0.; 3], 12000);
        assert_eq!(health(&seen(e)), Some(12000));
        e.behaviour_state = crate::danger::FLIPPER_DOWN;
        assert_eq!(health(&seen(e)), Some(3000));
        e.hp[0] = 3000;
        assert_eq!(health(&seen(e)), Some(3000));
    }

    #[test]
    fn steelhead_aiming_is_not_enough_to_enable_the_bomb() {
        let mut e = salmonid(KIND_STEELHEAD, [0.; 3], 3000);
        e.behaviour_state = 6;
        e.state_time = 60.;
        let s = seen(e);
        assert!(!steel(None, &s, 10));
        assert!(steel(None, &s, 20));
        assert!(!steel(None, &s, 110));
        e.state_time = 100.;
        assert!(!steel(None, &seen(e), 0));
        e.flags = 1;
        assert!(steel(None, &seen(e), 0));
    }
}
