//! The Triple Inkstrike in a run: the three devices leave the hand one after the other while the
//! feet go on, as a kid and with no gun until the last is out. Each has its own flight and its
//! own time to open, and its columns take HP from all they stand on.

use super::{BossShots, Brain, Key, Leg, Mind, Move, MoveGun, Ring, Scene, Way};
use crate::geom::{along, finite, flat};
use crate::rollout::{self, Held, State};
use crate::special::{self, DURATION, LAUNCHES, PRESS, Volley};
use crate::world::*;
use crate::{fishlaw, gun, shot};
use alloc::sync::Arc;
use gameplay_data::state::{Entity, WEAK_POINTS};

type Point = [f32; 3];
const DEVICE: f32 = 0.5;
/// The frames from a device's landing to its column, as measured
const DELAY: u32 = 10 + 70;
/// The frames a column grows over, as measured
const LAST: u32 = 50;
/// The most HP one hit takes
const DAMAGE: i32 = 500;
/// Updates between two hits of the same attack on the same body
const REPEAT: u32 = 5;

#[derive(Clone, Copy, Debug)]
enum Bind {
    Lesser(u16),
    Boss(Key, usize),
    Eel(usize),
}

#[derive(Clone, Copy, Default)]
enum Marker {
    #[default]
    Ready,
    Fly(Point, Point),
    /// Landed, its column still to come. On a Salmonid it goes with it till then, and stays where
    /// it was when that one is gone.
    Stuck {
        at: Point,
        bind: Option<(Bind, Point)>,
        blast: u32,
    },
    Done(Option<Point>),
}

#[derive(Clone)]
struct Health {
    key: Key,
    hp: [i32; WEAK_POINTS],
    /// Last gun budget observed after accounting for column damage.
    left: Option<f32>,
    dead: Option<(u8, Point)>,
}

/// Each receiver keeps its own history. Keep partial HP across descents, even off the gun.
#[derive(Clone, Default)]
pub(in crate::rollout) struct Receivers {
    touched: Vec<(Key, Key, u8)>,
    health: Vec<Health>,
}

impl Receivers {
    pub(in crate::rollout) fn begin(&mut self, source: Key) {
        self.touched.retain(|h| h.0 != source);
    }

    pub(in crate::rollout) fn admit(&mut self, source: Key, target: Key, part: usize) -> bool {
        let hit = (source, target, part as u8);
        if self.touched.contains(&hit) {
            return false;
        }
        self.touched.push(hit);
        true
    }
}

#[derive(Clone)]
struct History {
    key: Key,
    part: usize,
    next: [u32; 3],
}

#[derive(Clone)]
pub(crate) struct Strike {
    volley: Volley,
    /// Updates since the click, and of the one the game takes it at
    age: u32,
    taken: u32,
    markers: [Marker; 3],
    hits: Vec<History>,
    kills: Vec<(i32, u16, u8)>,
}

impl Strike {
    fn new(volley: Volley) -> Self {
        Self {
            volley,
            age: 0,
            taken: PRESS,
            markers: [Marker::Ready; 3],
            hits: Vec::new(),
            kills: Vec::new(),
        }
    }

    fn launch(&self, i: usize) -> u32 {
        self.taken + LAUNCHES[i]
    }

    /// The gun's and the squid's again
    fn end(&self) -> u32 {
        self.taken + DURATION
    }

    /// The next device still in the hand
    fn next(&self) -> Option<usize> {
        (0..3).find(|&i| self.age < self.launch(i))
    }

    fn active(&self) -> bool {
        self.age < self.end() || self.markers.iter().any(|m| !matches!(m, Marker::Done(_)))
    }

    /// What a strike under way has hit until now, whose damage is in the row already: only when each
    /// was last hit, so that the next hit comes in its time.
    fn past_contacts(
        &mut self,
        st: &State,
        actors: &[Actor],
        sender: usize,
        at: Point,
        blast: u32,
        now: u32,
    ) {
        let age = now - blast;
        let mut remember = |key, part, centre, radius| {
            let inside = |t| overlaps(at, 0.01 + 7.69 * spread(t), centre, radius);
            if !inside(age) {
                return;
            }
            let (mut lo, mut hi) = (0, age);
            while lo < hi {
                let mid = (lo + hi) / 2;
                if inside(mid) {
                    hi = mid;
                } else {
                    lo = mid + 1;
                }
            }
            self.age = now - (age - lo) % REPEAT;
            self.admit(key, part, sender);
        };
        for c in st.comers.iter().filter(|c| is_lesser(c.kind) && c.hp > 0.) {
            if let Some((p, r)) = lesser(c, at) {
                remember((c.record, 0), 0, p, r);
            }
        }
        for a in actors {
            for (i, part) in a.parts.iter().enumerate() {
                if let Some((p, r)) = *part {
                    remember(a.key, i, p, r);
                }
            }
        }
    }

    fn admit(&mut self, key: Key, part: usize, sender: usize) -> bool {
        let k = self
            .hits
            .iter()
            .position(|h| h.key == key && h.part == part)
            .unwrap_or_else(|| {
                self.hits.push(History {
                    key,
                    part,
                    next: [0; 3],
                });
                self.hits.len() - 1
            });
        let next = &mut self.hits[k].next[sender];
        if self.age < *next {
            return false;
        }
        *next = self.age + REPEAT;
        true
    }
}

impl Mind {
    pub(crate) fn can_special(&self, scene: &Scene) -> bool {
        scene.look.w.me.special == 20014
            && self.spent < 2
            && self.st.t >= self.special_ready
            && !self.special_active()
            && !self.knocked()
            && self.st.hp > 0.0
            && !self.st.water
    }

    pub(crate) fn special_spent(&self) -> u8 {
        self.spent
    }

    pub(crate) fn special_active(&self) -> bool {
        self.special.as_ref().is_some_and(|s| s.active())
    }

    /// Devices still in the hand
    pub(crate) fn aims_special(&self) -> bool {
        self.special.as_ref().is_some_and(|s| s.next().is_some())
    }

    /// Frames from now to a device's column half open, after a short flight: the cast's with devices still in the hand, else one's
    /// pressed now
    pub(crate) fn special_opens(&self, i: usize) -> i32 {
        let left = self
            .special
            .as_ref()
            .filter(|s| s.next().is_some())
            .map_or(PRESS + LAUNCHES[i], |s| s.launch(i).saturating_sub(s.age));
        (left + 6 + DELAY + 20) as i32
    }

    /// In the motion the game takes a click with (343, 16 to 19 updates)
    pub(super) fn special_motion(&self) -> bool {
        self.special
            .as_ref()
            .is_some_and(|s| (s.taken..s.taken + 17).contains(&s.age))
    }

    /// New places for the devices still in the hand, false where there are none
    pub(crate) fn aim_special(&mut self, volley: &Volley) -> bool {
        let Some((s, i)) = self.special.as_mut().and_then(|s| s.next().map(|i| (s, i))) else {
            return false;
        };
        if s.volley.targets[i..] != volley.targets[i..] {
            Arc::make_mut(s).volley.targets[i..].copy_from_slice(&volley.targets[i..]);
        }
        true
    }

    pub(crate) fn special_kills(&self) -> &[(i32, u16, u8)] {
        self.special.as_ref().map_or(&[], |s| &s.kills)
    }

    pub(crate) fn special_drop(&self, key: Key) -> Option<(u8, Point)> {
        self.st
            .receivers
            .health
            .iter()
            .find_map(|h| (h.key == key).then_some(h.dead).flatten())
            .filter(|(kind, _)| *kind != KIND_SNATCHER)
    }

    pub(crate) fn special_places(&self) -> [Option<Point>; 3] {
        self.special.as_ref().map_or([None; 3], |s| {
            s.markers.map(|m| match m {
                Marker::Stuck { at, .. } => Some(at),
                Marker::Done(at) => at,
                _ => None,
            })
        })
    }

    pub(crate) fn start_special(&mut self, volley: &Volley) -> bool {
        if self.spent >= 2 || self.special_active() || self.knocked() || self.st.hp <= 0.0 {
            return false;
        }
        self.spent += 1;
        self.special_ready = self.st.t + special::LOCK as i32;
        self.st.ink = 1.0;
        self.st.ink_locked = self.st.t as f32;
        self.st.spent_ago = rollout::TANK_LOCK;
        self.st.squid = false;
        self.st.on = None;
        let mut s = Strike::new(*volley);
        if let Some(previous) = self.special.take() {
            let old = Arc::unwrap_or_clone(previous);
            s.kills = old.kills;
        }
        self.special = Some(Arc::new(s));
        true
    }

    /// A pilot for the tree: the same feet, tank and gun through the
    /// last launch, with no hypothetical impacts of the devices to come to change their targets.
    pub(crate) fn preview_special(&mut self, volley: &Volley) {
        if (self.aims_special() || self.start_special(volley))
            && let Some(s) = &mut self.special
            && let Some(i) = s.next()
        {
            Arc::make_mut(s).markers[i..].fill(Marker::Done(None));
        }
    }

    /// Live rows lack device actors. Replay each launch so far against
    /// the visible scene to estimate the contact and remaining clock. Never
    /// apply past damage to the row again. The offline world can retain the
    /// actual device clock and contacts across its observation boundary.
    pub(super) fn resume_special(&mut self, brain: &Brain, scene: &Scene) {
        let live = &brain.special;
        self.spent = 2u8.saturating_sub(live.stock);
        self.special_ready = self.st.t + live.wait as i32;
        let Some(cast) = live.current.as_deref() else {
            return;
        };
        let since = |f: u64| f.saturating_sub(cast.first) as u32;
        let age = since(scene.look.w.f);
        let mut s = Strike::new(cast.volley);
        // A press under way counts as made here. The gauge is only spent once the game took it.
        if cast.confirmed {
            s.taken = since(cast.start);
        } else {
            s.taken = PRESS.max(age + 1);
            self.spent = (self.spent + 1).min(2);
            self.st.ink = 1.0;
        }
        let actors = self.actors(scene);
        let solids = rollout::eel_solids_in(&scene.look, &self.st);
        for (i, launch) in cast.launches.iter().enumerate() {
            let Some(r) = launch else { continue };
            let (p, v) = special::launch(r.q, r.velocity, r.aim, r.pitch);
            let mut m = Marker::Fly(p, v);
            for tick in since(r.f) + 1..=age {
                if !matches!(m, Marker::Fly(..)) {
                    break;
                }
                m = flight(brain, &self.st, &actors, &solids, tick, m);
            }
            if let Marker::Stuck { at, blast, .. } = m
                && age >= blast
            {
                m = if age >= blast + LAST {
                    Marker::Done(Some(at))
                } else {
                    s.past_contacts(&self.st, &actors, i, at, blast, age);
                    Marker::Stuck {
                        at,
                        blast,
                        bind: None,
                    }
                };
            }
            s.markers[i] = m;
        }
        s.age = age;
        if s.active() {
            self.special = Some(Arc::new(s));
        }
    }

    /// Everyone a column could hurt now
    pub(crate) fn special_marks(&self, scene: &Scene) -> Vec<Mark> {
        let lessers = self
            .st
            .comers
            .iter()
            .filter(|c| c.hp > 0. && is_lesser(c.kind))
            .filter_map(|c| {
                let (p, r) = lesser(c, c.pos)?;
                Some(Mark {
                    key: (c.record, u16::MAX),
                    kind: c.kind,
                    pos: c.pos,
                    parts: vec![(p, r, c.hp as i32)],
                })
            });
        let bosses = self
            .actors(scene)
            .into_iter()
            .filter(|a| !self.boss_dead(a.key))
            .map(|a| {
                let left = self
                    .st
                    .receivers
                    .health
                    .iter()
                    .find(|h| h.key == a.key)
                    .map_or(a.hp, |h| h.hp);
                let parts = a
                    .parts
                    .iter()
                    .zip(left)
                    .filter_map(|(p, hp)| p.filter(|_| hp > 0).map(|(p, r)| (p, r, hp)));
                Mark {
                    key: a.key,
                    kind: a.kind,
                    pos: a.pos,
                    parts: parts.collect(),
                }
            });
        lessers
            .chain(bosses)
            .filter(|m| !m.parts.is_empty())
            .collect()
    }

    /// The bosses alive now with a place a column can reach, each by its key
    pub(crate) fn special_targets(&self, scene: &Scene) -> Vec<(Key, u8, Point)> {
        self.actors(scene)
            .into_iter()
            .map(|a| (a.key, a.kind, a.pos))
            .collect()
    }

    /// A step of a run with the special out. The camera moves every frame; the walk goes by the
    /// run's steps, cut at the special's start, each throw and its end.
    pub(super) fn with_special(&mut self, brain: &Brain, scene: &Scene, leg: &Leg, step: i32) {
        let mut state = self.special.take().unwrap();
        let s = Arc::make_mut(&mut state);
        let end = (self.st.t + step).min(scene.horizon());
        while self.st.t < end && self.st.dead_at.is_none() {
            let from = self.st.t;
            if s.age < s.end() {
                let until = [s.taken, s.launch(0), s.launch(1), s.launch(2)]
                    .into_iter()
                    .find(|&t| t > s.age)
                    .unwrap_or(s.end());
                let dt = (end - from).min((until - s.age) as i32);
                self.walk_equipped(brain, scene, s, leg, dt);
            } else {
                // Outside the gym a close contact can force a six-frame
                // step. Do not overrun a deadline shorter than that.
                let left = end - from;
                let dt = if scene.look.play || left % 6 == 0 {
                    left
                } else {
                    (left / 6 * 6).max(1)
                };
                self.ordinary(brain, scene, leg, dt);
            }
            let dt = self.st.t - from;
            if dt <= 0 {
                break;
            }
            if s.active() {
                self.devices(brain, scene, s, dt);
            }
            if let Some(i) = (0..3).find(|&i| s.age == s.launch(i))
                && matches!(s.markers[i], Marker::Ready)
            {
                let a = self.st.aim_ahead.aim();
                let (p, v) = special::launch(
                    self.st.q,
                    self.velocity(),
                    [a[0], a[2]],
                    self.st.aim_ahead.aim_pitch(),
                );
                s.markers[i] = Marker::Fly(p, v);
            }
        }
        self.special = Some(state);
    }

    fn velocity(&self) -> Point {
        let st = &self.st;
        [
            st.vel_was[0] + st.vel_off[0],
            if st.in_air { -st.fall } else { 0.0 },
            st.vel_was[1] + st.vel_off[1],
        ]
    }

    fn walk_equipped(&mut self, brain: &Brain, scene: &Scene, s: &Strike, leg: &Leg, dt: i32) {
        // From the special's start the program's part has the stick. Even on a path or
        // a wall approach it cannot fire, paint a strip or swim up a wall.
        let own = super::move_of(leg);
        let on = s.age >= s.taken;
        let (goes, way) = match leg.walk {
            _ if !on => (
                Way::Along(s.volley.way),
                (s.volley.way != [0.0; 2]).then_some(s.volley.way),
            ),
            super::Walk::Away => along_of(self.away_dir(brain, scene)),
            super::Walk::Wall(up, _) => along_of(crate::geom::toward(self.st.q, up.face)),
            super::Walk::Over(q, _) => along_of(crate::geom::toward(self.st.q, q)),
            _ => {
                let way = brain.way_at(&scene.look, &self.st, &own);
                (own.way, way)
            }
        };
        let v = self.velocity();
        let st = &mut self.st;
        if let Some(i) = s.next() {
            let (dir, pitch) = special::aim(st.q, v, s.volley.targets[i]);
            for _ in 0..dt {
                let bearing = st.aim_ahead.bearing_to(dir);
                st.aim_ahead.frame(bearing, crate::control::YAW_CAP, pitch);
            }
        }
        st.paint_ahead = false;
        st.refilling = false;
        st.squid = false;
        if st.boss.is_some_and(|b| b.bomb_from.is_some()) {
            st.take_up(None);
        }
        let mv = Move {
            way: way.map_or(Way::Stand, |_| goes),
            swim: false,
            gun: MoveGun::Chain,
            sheer: false,
            does_plan: false,
            ring: Ring::Free,
            then_over: None,
        };
        rollout::set_given(Some(crate::hands::Inputs {
            way,
            ..Default::default()
        }));
        let step = if scene.look.play || dt % 6 == 0 {
            dt
        } else {
            1
        };
        brain.advance(&scene.look, st, &mv, dt, step, false);
        rollout::set_given(None);
        self.land_held(brain, scene);
    }
}

fn along_of(way: [f32; 2]) -> (Way, Option<[f32; 2]>) {
    (Way::Along(way), Some(way))
}

/// Someone a column can hurt, as it stands when one opens ([`Mind::special_marks`])
#[derive(Clone)]
pub(crate) struct Mark {
    pub key: Key,
    pub kind: u8,
    pub pos: Point,
    /// Its places, how wide they are and the HP each has left
    parts: Vec<(Point, f32, i32)>,
}

impl Mark {
    fn dead(&self, hp: &[i32]) -> bool {
        match self.kind {
            KIND_PILLAR | KIND_STINGER => hp.iter().all(|h| *h <= 0),
            KIND_STEELHEAD => hp.iter().any(|h| *h <= 0),
            _ => hp.first().is_none_or(|h| *h <= 0),
        }
    }

    /// The HP its places have left after a column over a place
    fn after(&self, at: Point, hp: &[i32]) -> Vec<i32> {
        let hits = |p: Point, r: f32| {
            let first = (0..=LAST).find(|age| overlaps(at, 0.01 + 7.69 * spread(*age), p, r));
            first.map_or(0, |a| ((LAST - a) / REPEAT + 1) as i32)
        };
        self.parts
            .iter()
            .zip(hp)
            .map(|(&(p, r, _), h)| h - DAMAGE * hits(p, r))
            .collect()
    }
}

/// Where three devices do the most: `marks[i]` who stands where as the i-th column opens, each for the worth of its death; the first one goes to
/// `first` where it is told whom. A place is one with ground under it (`ground`), no farther than a throw goes
pub(crate) fn best_places(
    marks: &[Vec<Mark>; 3],
    q: Point,
    first: Option<Key>,
    worth: &dyn Fn(&Mark) -> f32,
    ground: &dyn Fn(Point) -> Option<Point>,
) -> [Option<Point>; 3] {
    let mut left: Vec<(Key, Vec<i32>)> = Vec::new();
    core::array::from_fn(|i| {
        let has = |m: &Mark, left: &[(Key, Vec<i32>)]| {
            left.iter()
                .find(|l| l.0 == m.key)
                .map_or_else(|| m.parts.iter().map(|p| p.2).collect(), |l| l.1.clone())
        };
        let gain = |at: Point| -> f32 {
            marks[i]
                .iter()
                .filter(|m| flat(m.pos, at) < 12.0)
                .map(|m| {
                    let was = has(m, &left);
                    if m.dead(&was) {
                        return 0.0;
                    }
                    let now = m.after(at, &was);
                    let sum = |hp: &[i32]| hp.iter().map(|h| (*h).max(0) as f32).sum::<f32>();
                    let share = 1.0 - sum(&now) / sum(&was).max(1.0);
                    worth(m) * (0.3 * share + if m.dead(&now) { 0.7 } else { 0.0 })
                })
                .sum()
        };
        let told = first.filter(|_| i == 0);
        let at = marks[i]
            .iter()
            .filter(|m| told.is_none_or(|k| k == m.key))
            .filter_map(|m| ground(m.pos))
            .filter(|p| flat(*p, q) <= SPECIAL_REACH)
            .map(|p| (gain(p), p))
            .max_by(|a, b| a.0.total_cmp(&b.0))
            .filter(|a| a.0 > 0.0)
            .map(|a| a.1)?;
        for m in &marks[i] {
            let now = m.after(at, &has(m, &left));
            left.retain(|l| l.0 != m.key);
            left.push((m.key, now));
        }
        Some(at)
    })
}

/// How far off a device is thrown
const SPECIAL_REACH: f32 = 34.0;

/// Someone a device or a column can meet: the places that take damage, each with its radius. An
/// Eel's armour and a Fish Stick's post only stop devices.
#[derive(Clone, Copy)]
struct Actor {
    key: Key,
    kind: u8,
    came: i32,
    pos: Point,
    parts: [Option<(Point, f32)>; WEAK_POINTS],
    hp: [i32; WEAK_POINTS],
}

fn up([x, y, z]: Point, h: f32) -> Point {
    [x, y + h, z]
}

fn initial(kind: u8) -> [i32; WEAK_POINTS] {
    let mut h = [0; WEAK_POINTS];
    match kind {
        KIND_STEELHEAD => h[..2].copy_from_slice(&[3000, 5000]),
        KIND_FLYFISH => h[..3].copy_from_slice(&[3600, 3000, 3000]),
        KIND_SCRAPPER => h[..2].copy_from_slice(&[5000, 6000]),
        KIND_STINGER => h[..crate::beam::POTS].fill(crate::beam::POT_HP),
        KIND_PILLAR => h.fill(fishlaw::HP),
        KIND_SNATCHER => h[0] = 1000,
        KIND_EEL | KIND_LID => h[0] = 5000,
        KIND_MAWS | KIND_BIG_SHOT | KIND_FLIPPER => h[0] = 12000,
        KIND_DRIZZLER => h[0] = 9000,
        _ => (),
    }
    h
}

/// Some arrivals have no gun target. Give them their receivers in a
/// projected observation too, so a later look can finish a partial hit.
pub(super) fn birth(r: &mut Entity) {
    let hp = initial(r.kind);
    let n = hp.iter().take_while(|n| **n > 0).count();
    r.receivers = n as u8;
    for ((hp, full), n) in
        r.hp.iter_mut()
            .chain(&mut r.hp_past)
            .zip(r.hp_max.iter_mut().chain(&mut r.hp_max_past))
            .zip(hp)
            .take(n)
    {
        *hp = n;
        *full = n;
    }
}

impl Mind {
    fn actors(&self, scene: &Scene) -> Vec<Actor> {
        self.st.actors(&scene.look)
    }
}

impl State {
    /// What a Lid coming down kills of the bosses under it: an Eel only at its driver, a Stinger at
    /// its pots.
    pub(in crate::rollout) fn lid_bosses(
        &mut self,
        brain: &Brain,
        look: &rollout::Look,
        source: Key,
        sweep: crate::bosslaw::Sweep,
    ) {
        for mut a in self.actors(look) {
            if a.key == source {
                continue;
            }
            if a.kind == KIND_STEELHEAD {
                // The top of Body's vertical capsule. Its second holder
                // is not the main gun's bomb HP.
                a.parts[1] = Some((up(a.pos, 3.6), 1.6));
            } else if a.kind == KIND_STINGER {
                let pots = self.parts_of(a.key).and_then(|p| p.pots.as_ref());
                for (i, r) in crate::beam::pots::RADII.into_iter().enumerate() {
                    if let Some((p, _)) = a.parts[i] {
                        a.parts[i] = Some((pots.map_or(p, |pots| pots.centre(i)), r));
                    }
                }
            }
            let mut mask = 0u8;
            for (i, part) in a.parts.iter().enumerate() {
                if let Some((p, r)) = part
                    && sweep.meets(*p, *r)
                    && self.receivers.admit(source, a.key, i)
                {
                    mask |= 1 << i;
                }
            }
            self.hit_parts(brain, look, &mut a, mask, sweep.damage());
        }
    }

    fn actors(&self, look: &rollout::Look) -> Vec<Actor> {
        let mut actors = Vec::new();
        let st = self;
        let w = look.w;
        for foe in &w.foes {
            let k = foe.raw.kind;
            if is_lesser(k) || !foe.alive() {
                continue;
            }
            let b = st.bosses_at.iter().find(|b| b.key == foe.key());
            if let Some(a) = self.actor(
                look,
                foe.key(),
                k,
                b.map_or(foe.pos, |a| a.pos),
                Some(foe),
                b,
            ) {
                actors.push(a);
            }
        }
        for b in st.bosses_at.iter().filter(|b| b.came > 0 && b.came <= st.t) {
            if let Some(a) = self.actor(look, b.key, b.kind, b.pos, None, Some(b)) {
                actors.push(a);
            }
        }
        if let Some(e) = &st.eel_new
            && let Some(a) = self.actor(look, rollout::SPAWNED_EEL, KIND_EEL, e.head(), None, None)
        {
            actors.push(a);
        }
        actors
    }

    fn actor(
        &self,
        look: &rollout::Look,
        key: Key,
        kind: u8,
        mut pos: Point,
        row: Option<&Foe>,
        actor: Option<&rollout::BossAt>,
    ) -> Option<Actor> {
        if self.boss_of(key).is_some_and(|b| b.2.is_some()) || !finite(pos) {
            return None;
        }
        let st = self;
        let t = st.t;
        let mut hp = initial(kind);
        if hp[0] == 0 {
            return None;
        }
        if let Some(f) = row {
            for (h, &current) in hp.iter_mut().zip(f.raw.hp.iter().chain(&f.raw.hp_past)) {
                if current >= 0 {
                    *h = current;
                }
            }
        }
        let weak = |i| {
            let f = row?;
            let p = f.weak(i)?;
            Some(core::array::from_fn(|i| p[i] + pos[i] - f.pos[i]))
        };
        let mut parts = [None; WEAK_POINTS];
        let shot = st.boss_of(key).map(|s| s.0);
        match kind {
            KIND_EEL => {
                // Only the nearest Eel supplied the forecast's trail (Forecast::new).
                let trail = if key == rollout::SPAWNED_EEL {
                    st.eel_new.as_ref()
                } else {
                    look.fc.eel.as_ref().filter(|_| {
                        look.w
                            .nearest(|f| f.raw.kind == KIND_EEL)
                            .is_some_and(|f| f.key() == key)
                    })
                };
                pos = trail
                    .and_then(|e| rollout::eel_pose(e, st)?.0.driver)
                    .or_else(|| row.map(|r| r.raw.aim).filter(|p| finite(*p)))
                    .or_else(|| weak(0))?;
                parts[0] = Some((pos, 1.5));
            }
            KIND_PILLAR => {
                let fish = shot
                    .and_then(|b| b.fish)
                    .or_else(|| fishlaw::Fish::of(row?, shot.map_or(0., |b| b.from)))
                    .or_else(|| {
                        let b = actor?;
                        let (axis, fwd) = b.landing?;
                        let (phase, age) = crate::schedule::fish_state((t - b.came) as f32);
                        if phase < 8 {
                            return None;
                        }
                        let mut f = fishlaw::Fish::landing(axis, fwd);
                        f.st = age - if phase == 8 { fishlaw::LAND_FRAMES } else { 0. } - t as f32;
                        Some(f)
                    });
                if let Some(fish) = fish {
                    for (i, part) in parts.iter_mut().enumerate() {
                        *part = fish.at(i, t as f32).map(|p| (up(p, 0.2), fishlaw::BODY));
                    }
                    pos = fish.axis;
                } else {
                    for (i, part) in parts.iter_mut().enumerate() {
                        *part = weak(i).map(|p| (up(p, 0.2), fishlaw::BODY));
                    }
                }
                if parts.iter().all(Option::is_none) {
                    return None;
                }
            }
            KIND_STINGER => {
                let mut rank = 0;
                for i in 0..crate::beam::POTS {
                    if hp[i] <= 0 {
                        continue;
                    }
                    let p = weak(i).unwrap_or_else(|| up(pos, crate::beam::pot_up(rank)));
                    parts[i] = Some((p, 1.2));
                    rank += 1;
                }
            }
            KIND_STEELHEAD => {
                // Its body can always be hit, its bomb only while it is up.
                if let Some(b) = shot.filter(|b| (b.from..=b.until).contains(&(t as f32))) {
                    parts[0] = Some((b.at, 1.0));
                } else if row
                    .is_some_and(|f| matches!(f.raw.behaviour_state, 5 | 6) && f.raw.flags & 1 != 0)
                {
                    parts[0] = weak(0).map(|p| (p, 1.0));
                }
                parts[1] = Some((up(pos, 2.), 2.));
            }
            // Hard Body admits the column. No established rate for the
            // separate cup weak points in this action, so give no cup credit.
            KIND_FLYFISH => parts[0] = Some((up(pos, 1.), 1.3)),
            KIND_SCRAPPER => {
                let fwd = actor
                    .map(|b| b.fwd)
                    .or_else(|| row.map(|r| [r.raw.forward[0], r.raw.forward[2]]))
                    .unwrap_or([0., 1.]);
                let d = [fwd[0], 0., fwd[1]];
                parts[0] = Some((weak(0).unwrap_or_else(|| along(up(pos, 1.3), d, -1.)), 1.));
                parts[1] = Some((along(up(pos, 1.3), d, 0.7), 1.5));
            }
            KIND_LID => parts[0] = Some((up(pos, crate::tactics::LID_HEAD_UP), 1.)),
            KIND_SNATCHER => parts[0] = Some((up(pos, crate::tactics::BODY), 1.)),
            // A column hits a Drizzler once, its umbrella open or not, and a Maws under the ground
            // too.
            KIND_DRIZZLER => parts[0] = Some((up(pos, 1.5), 1.8)),
            KIND_MAWS | KIND_FLIPPER | KIND_BIG_SHOT => {
                parts[0] = Some((weak(0).unwrap_or_else(|| up(pos, 1.5)), 1.5));
            }
            _ => return None,
        }
        for (h, p) in hp.iter().zip(&mut parts) {
            if *h <= 0 {
                *p = None;
            }
        }
        let came = if key == rollout::SPAWNED_EEL {
            st.boss_log
                .iter()
                .find(|b| b.1 == KIND_EEL)
                .map_or(0, |b| b.0)
        } else {
            actor.map_or(0, |b| b.came)
        };
        Some(Actor {
            key,
            kind,
            came,
            pos,
            parts,
            hp,
        })
    }
}

impl Bind {
    fn at(self, st: &State, actors: &[Actor], solids: &[shot::Solid]) -> Option<Point> {
        match self {
            Self::Lesser(record) => st
                .comers
                .iter()
                .find(|c| c.record == record && c.hp > 0.)
                .map(|c| c.pos),
            Self::Boss(key, i) => Some(actors.iter().find(|a| a.key == key)?.parts[i]?.0),
            Self::Eel(i) => Some(solids.get(i)?.c),
        }
    }
}

/// Sweep to the first stage or body contact. Use the gun's capsules and
/// armoured Eel boxes enlarged from a shot's radius to the device's. Other
/// bosses use the same spheres as the column, plus the Stick's round post.
fn flight(
    brain: &Brain,
    st: &State,
    actors: &[Actor],
    solids: &[shot::Solid],
    age: u32,
    m: Marker,
) -> Marker {
    let Marker::Fly(p, v) = m else { return m };
    let q = along(p, v, 1.);
    let mut first = brain
        .nav
        .as_ref()
        .and_then(|n| shot::stage_meets_radius(&n.grid, p, q, DEVICE))
        .map(|t| (t, None));
    let mut take = |t: Option<f32>, bind| {
        if let Some(t) = t
            && first.is_none_or(|(old, _)| t < old)
        {
            first = Some((t, bind));
        }
    };
    for c in st.comers.iter().filter(|c| c.hp > 0. && is_lesser(c.kind)) {
        if let Some(mut body) = shot::lesser_body(c.kind, c.pos, c.fwd, [0.; 3]) {
            body.r += DEVICE - shot::SHOT_RADIUS;
            take(shot::meets_now(p, q, &body), Some(Bind::Lesser(c.record)));
        }
    }
    for (i, solid) in solids.iter().enumerate() {
        let mut body = *solid;
        body.h = body.h.map(|x| x + DEVICE - shot::SHOT_RADIUS);
        take(shot::meets_solid(p, q, &body), Some(Bind::Eel(i)));
    }
    for a in actors {
        if a.kind == KIND_PILLAR {
            take(fishlaw::column_round_meets(a.pos, p, q, DEVICE), None);
        }
        for (i, part) in a.parts.iter().enumerate() {
            if let Some((centre, r)) = part {
                take(
                    fishlaw::point_meets(p, q, *centre, DEVICE + r),
                    Some(Bind::Boss(a.key, i)),
                );
            }
        }
    }
    let water = brain.nav.as_ref().map_or(-10., |n| n.water);
    if let Some((t, bind)) = first {
        let at = along(p, v, t);
        if at[1] < water {
            return Marker::Done(None);
        }
        let bind = bind.and_then(|b| {
            let base = b.at(st, actors, solids)?;
            Some((b, core::array::from_fn(|i| at[i] - base[i])))
        });
        return Marker::Stuck {
            at,
            bind,
            blast: age + DELAY,
        };
    }
    if q[1] < water || age >= 360 {
        Marker::Done(None)
    } else {
        Marker::Fly(q, special::fly(v))
    }
}

/// Lesser capsules are vertical. Use their closest point in y.
fn lesser(c: &rollout::Comer, at: Point) -> Option<(Point, f32)> {
    let b = shot::lesser_body(c.kind, c.pos, c.fwd, [0.; 3])?;
    let p = [
        b.a[0],
        at[1].clamp(b.a[1].min(b.b[1]), b.a[1].max(b.b[1])),
        b.a[2],
    ];
    Some((p, b.r))
}

/// How wide the blast is at its age, half of it
fn spread(age: u32) -> f32 {
    (age as f32 / LAST as f32).min(1.).powf(-0.6f32.log2())
}

/// Whether a sphere meets a column, which goes so far down and up from where it opens.
fn overlaps(o: Point, r: f32, p: Point, radius: f32) -> bool {
    let dy = ((o[1] - 10.).max(-10.).min(o[1]) - p[1])
        .max(p[1] - (o[1] + 20.).min(55.).max(o[1]))
        .max(0.);
    let dx = (flat(o, p) - r).max(0.);
    dx * dx + dy * dy <= radius * radius
}

impl Mind {
    /// The devices over a step of the run, frame by frame, against the bodies as the step has
    /// them.
    fn devices(&mut self, brain: &Brain, scene: &Scene, s: &mut Strike, dt: i32) {
        let end = s.age + dt as u32;
        let flies = s.markers.iter().any(|m| matches!(m, Marker::Fly(..)));
        let wakes = s
            .markers
            .iter()
            .any(|m| matches!(m, Marker::Stuck { blast, .. } if *blast <= end));
        let bound = s
            .markers
            .iter()
            .any(|m| matches!(m, Marker::Stuck { bind: Some(_), .. }));
        if !(flies || wakes || bound) {
            s.age = end;
            return;
        }
        let mut actors = self.actors(scene);
        let solids = if flies
            || s.markers.iter().any(|m| {
                matches!(
                    m,
                    Marker::Stuck {
                        bind: Some((Bind::Eel(_), _)),
                        ..
                    }
                )
            }) {
            rollout::eel_solids_in(&scene.look, &self.st)
        } else {
            Vec::new()
        };
        while s.age < end {
            s.age += 1;
            let time = self.st.t - (end - s.age) as i32;
            for i in 0..3 {
                s.markers[i] = match s.markers[i] {
                    m @ Marker::Fly(..) => flight(brain, &self.st, &actors, &solids, s.age, m),
                    Marker::Stuck {
                        mut at,
                        mut bind,
                        blast,
                    } => {
                        if let Some((b, off)) = bind {
                            if let Some(p) = b.at(&self.st, &actors, &solids) {
                                at = along(p, off, 1.);
                            } else {
                                bind = None;
                            }
                        }
                        if s.age >= blast {
                            bind = None;
                            let age = s.age - blast;
                            if age <= LAST {
                                let u = spread(age);
                                if age.is_multiple_of(2) {
                                    self.strike_paint(brain, scene, time, at, 0.5 + 6.5 * u);
                                }
                                let hit = Column {
                                    sender: i,
                                    at,
                                    radius: 0.01 + 7.69 * u,
                                    time,
                                };
                                self.column(brain, scene, s, &mut actors, hit);
                            }
                        }
                        if s.age >= blast + LAST {
                            Marker::Done(Some(at))
                        } else {
                            Marker::Stuck { at, bind, blast }
                        }
                    }
                    m => m,
                }
            }
        }
    }

    fn strike_paint(
        &mut self,
        brain: &Brain,
        scene: &Scene,
        time: i32,
        mut at: Point,
        radius: f32,
    ) {
        // Approximate the rotating surface probes by the growing disk on
        // the paintable floor below the device, within its vertical extent.
        if let Some(nav) = &brain.nav {
            let [x, y, z] = at;
            let Some(floor) = nav.grid.ground(x, y, z) else {
                return;
            };
            if floor < y - 10. || floor > y + 20. || !nav.grid.takes_ink(x, floor, z, nav.water) {
                return;
            }
            at[1] = floor;
        }
        self.st
            .paint_run
            .get_or_insert_with(|| rollout::run_paint::RunPaint::new(brain, scene.look.w.f))
            .own_disk(time, at, radius);
    }

    fn column(
        &mut self,
        brain: &Brain,
        scene: &Scene,
        s: &mut Strike,
        actors: &mut [Actor],
        hit: Column,
    ) {
        let mut killed = false;
        for c in self
            .st
            .comers
            .iter_mut()
            .filter(|c| is_lesser(c.kind) && c.hp > 0.)
        {
            if flat(c.pos, hit.at) > hit.radius + 2. {
                continue;
            }
            if let Some(i) = c.record.checked_sub(scene.look.first_lesser)
                && self
                    .st
                    .spawn_log
                    .get(usize::from(i))
                    .is_some_and(|born| born.0 > hit.time)
            {
                continue;
            }
            let Some((p, r)) = lesser(c, hit.at) else {
                continue;
            };
            if overlaps(hit.at, hit.radius, p, r) && s.admit((c.record, 0), 0, hit.sender) {
                c.hp -= DAMAGE as f32;
                if c.hp <= 0. {
                    killed = true;
                    s.kills.push((hit.time, c.record, c.kind));
                } else if c.odds.is_some() {
                    c.odds = Some(shot::HpOdds::sure(c.hp));
                }
            }
        }
        if killed {
            rollout::count_kills(&scene.look, &mut self.st);
        }
        for a in actors {
            if a.came > hit.time || self.boss_dead(a.key) || flat(a.pos, hit.at) > hit.radius + 10.
            {
                continue;
            }
            let mut mask = 0u8;
            for (part, p) in a.parts.iter().enumerate() {
                if let Some((centre, r)) = p
                    && overlaps(hit.at, hit.radius, *centre, *r)
                    && s.admit(a.key, part, hit.sender)
                {
                    mask |= 1 << part;
                }
            }
            if self.st.hit_parts(brain, &scene.look, a, mask, DAMAGE) {
                s.kills.push((hit.time, a.key.0, a.kind));
            }
        }
    }
}

impl State {
    /// A column and a Lid can hit the same holder in either order, even
    /// when the main weapon has no target. Only sender history is separate.
    fn hit_parts(
        &mut self,
        brain: &Brain,
        look: &rollout::Look,
        a: &mut Actor,
        mask: u8,
        damage: i32,
    ) -> bool {
        if mask == 0 {
            return false;
        }
        let mut h = self
            .receivers
            .health
            .iter()
            .position(|h| h.key == a.key)
            .map(|i| self.receivers.health.swap_remove(i))
            .unwrap_or(Health {
                key: a.key,
                hp: a.hp,
                left: None,
                dead: None,
            });
        h.sync_gun(self, a.kind);
        let before = h.hp;
        for (part, hp) in h.hp.iter_mut().enumerate() {
            if mask & (1 << part) != 0 {
                *hp = (*hp - damage).max(0);
                if *hp == 0 {
                    a.parts[part] = None;
                }
            }
        }
        let dead = a.dead(&h.hp);
        if dead {
            h.dead = Some((a.kind, a.pos));
        }
        if dead || before != h.hp {
            self.apply_damage(brain, look, a, &mut h, before);
        }
        self.receivers.health.push(h);
        dead
    }

    /// A boss dead by what the run's own life of it took, its eggs where it fell
    pub(in crate::rollout) fn boss_falls(
        &mut self,
        brain: &Brain,
        look: &rollout::Look,
        key: Key,
        kind: u8,
        pos: Point,
    ) {
        let mut a = Actor {
            key,
            kind,
            came: 0,
            pos,
            parts: [None; WEAK_POINTS],
            hp: initial(kind),
        };
        self.hit_parts(brain, look, &mut a, u8::MAX, i32::MAX / 2);
    }

    /// Damage to a boss, whatever it came from: a death by any of them is the same one.
    fn apply_damage(
        &mut self,
        brain: &Brain,
        look: &rollout::Look,
        a: &Actor,
        h: &mut Health,
        before: [i32; WEAK_POINTS],
    ) {
        let st = self;
        if st.boss_of(a.key).is_none() {
            if h.dead.is_none() {
                if let Some(p) = st.parts.iter_mut().find(|p| p.key == a.key) {
                    p.left(&h.hp);
                }
                return;
            }
            // A boss can have a physical receiver but no aim or goal for
            // the main gun. Publish its death through the same held list.
            st.held.push(Held::fresh(a.no_shot()));
        }
        let prior = st.boss.map(|b| b.key);
        if prior != Some(a.key) {
            st.take_up(Some(a.key));
        }
        let b = st.boss.unwrap();
        // The gun's own count of the same parts
        let left = st
            .parts
            .iter_mut()
            .find(|p| p.key == a.key)
            .map(|p| p.left(&h.hp));
        if h.dead.is_none() && a.kind == KIND_PILLAR {
            st.fish_hp = Some((a.key, h.hp));
            st.fish_odds = Some((a.key, fishlaw::FishOdds::sure(h.hp)));
        }
        if h.dead.is_some() {
            st.boss_left = 0.;
        } else if let Some(hp) = left {
            st.boss_left = hp as f32 * gun::shot_frames() / gun::shot_damage();
        } else if a.kind == KIND_PILLAR {
            let total = fishlaw::Fish::alive(&a.hp).max(1);
            st.boss_left = b.frames * fishlaw::Fish::alive(&h.hp) as f32 / total as f32;
        } else if a.kind == KIND_STINGER {
            // Main shots work bottom up. A damaged pot with <= one full
            // shot remaining needs one shot rather than two.
            st.boss_left =
                h.hp.iter()
                    .map(|hp| (*hp as f32 / gun::shot_damage()).ceil())
                    .sum::<f32>()
                    * gun::shot_frames();
        } else if b.bomb_from.is_none() && before[0] > h.hp[0] {
            let frames = (before[0] - h.hp[0]) as f32 * gun::shot_frames() / gun::shot_damage();
            st.boss_left = (st.boss_left - frames).max(1.);
            st.boss_odds = Some((
                a.key,
                shot::HpOdds::sure(st.boss_left * gun::shot_damage() / gun::shot_frames()),
            ));
        }
        h.left = Some(st.boss_left);
        brain.boss_damage_lands(look, st, false);
        if prior != Some(a.key) {
            st.take_up(prior);
        }
    }
}

impl Mind {
    pub(super) fn special_row(&self, r: &mut Entity) {
        for h in self
            .st
            .receivers
            .health
            .iter()
            .filter(|h| h.key == (r.record, r.activation) && h.dead.is_none())
        {
            let mut h = h.clone();
            h.sync_gun(&self.st, r.kind);
            for (out, hp) in r.hp.iter_mut().chain(&mut r.hp_past).zip(h.hp) {
                if *out >= 0 {
                    *out = (*out).min(hp);
                }
            }
        }
    }
}

#[derive(Clone, Copy)]
struct Column {
    sender: usize,
    at: Point,
    radius: f32,
    time: i32,
}

impl Health {
    fn sync_gun(&mut self, st: &State, kind: u8) {
        let Some((b, left, _)) = st.boss_of(self.key) else {
            return;
        };
        let extra = (self.left.unwrap_or(b.frames) - left).max(0.);
        self.left = Some(left);
        if let Some(p) = st.parts_of(self.key) {
            // The Steelhead's gun target is Main. Body has its own HP.
            let n = if kind == KIND_STEELHEAD {
                1
            } else {
                WEAK_POINTS
            };
            for (hp, own) in self.hp[..n].iter_mut().zip(p.hp) {
                *hp = (*hp).min(own);
            }
            return;
        }
        if kind == KIND_PILLAR {
            let fish = st
                .fish_hp
                .iter()
                .chain(st.held.iter().filter_map(|h| h.fish_hp.as_ref()))
                .find(|(k, _)| *k == self.key);
            let odds = st
                .fish_odds
                .iter()
                .chain(st.held.iter().filter_map(|h| h.fish_odds.as_ref()))
                .find(|(k, _)| *k == self.key);
            for (i, hp) in self.hp.iter_mut().enumerate() {
                if let Some((_, hs)) = fish {
                    *hp = (*hp).min(hs[i]).max(0);
                }
                if odds.is_some_and(|(_, o)| o.alive_chance(i) <= 0.5) {
                    *hp = 0;
                }
            }
        } else if kind == KIND_STINGER {
            let mut shots = (extra / gun::shot_frames()).round() as i32;
            for h in &mut self.hp {
                while shots > 0 && *h > 0 {
                    *h = (*h - gun::shot_damage() as i32).max(0);
                    shots -= 1;
                }
            }
        } else if b.bomb_from.is_none() {
            self.hp[0] = (self.hp[0]
                - (extra * gun::shot_damage() / gun::shot_frames()).round() as i32)
                .max(1);
        }
    }
}

impl Actor {
    fn dead(&self, hp: &[i32; WEAK_POINTS]) -> bool {
        match self.kind {
            KIND_STEELHEAD => hp[0] == 0 || hp[1] == 0,
            KIND_PILLAR | KIND_STINGER => hp.iter().all(|h| *h <= 0),
            _ => hp[0] <= 0,
        }
    }

    fn no_shot(&self) -> BossShots {
        BossShots {
            key: self.key,
            at: self.pos,
            radius: 0.,
            rim: None,
            bomb_from: None,
            arrive: 0.,
            second: None,
            cups: 0,
            ready: 0.,
            due: 0.,
            frames: 0.,
            worth: 0.,
            from: f32::MAX,
            until: 0.,
            back: None,
            kept_by_hits: None,
            tail_toward: None,
            receiver: 0.,
            by_trail: false,
            fish: None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::danger::Forecast;
    use crate::nav::Nav;
    use crate::rollout::mind::{Aim, Walk};
    use crate::terrain::Grid;
    use crate::world::testing::{player, row, salmonid};

    const Q: Point = [10., 15.5, 10.];
    const P: Point = [10., 15.5, 20.];
    const VOLLEY: Volley = Volley {
        way: [0., 0.],
        targets: [P; 3],
    };

    fn foe(kind: u8) -> Entity {
        let mut e = salmonid(
            kind,
            P,
            match kind {
                KIND_CHUM => 1000,
                KIND_SMALLFRY => 400,
                KIND_COHOCK => 4000,
                _ => initial(kind)[0],
            },
        );
        e.aim = P;
        if kind == KIND_PILLAR {
            e.behaviour_state = 9;
            e.receivers = 8;
            for (i, weak) in e.weak.iter_mut().enumerate() {
                *weak = fishlaw::circle_point(P, i as f32 * core::f32::consts::FRAC_PI_4);
            }
            e.hp.fill(fishlaw::HP);
            e.hp_past.fill(fishlaw::HP);
        }
        e
    }

    fn run(foes: Vec<Entity>, test: impl FnOnce(&Brain, &Scene, &mut Mind)) {
        let brain = Brain::new(Some(Nav::new(Grid::flat(96, 96, Q[1]), 9.)));
        let mut me = player(Q);
        me.special = 20014;
        me.ink = 0.13;
        let w = Tracker::default().see(&row(5, me, foes)).unwrap();
        let fc = Forecast::new(&w);
        let mut scene = Scene::new(&brain, &w, &fc, &[], 600);
        scene.job();
        test(&brain, &scene, &mut Mind::now(&brain, &scene));
    }

    #[test]
    fn a_lid_hits_individual_pots_and_can_finish_a_boss_off_the_gun() {
        let mut tower = foe(KIND_STINGER);
        tower.receivers = 7;
        tower.hp = [600; 3];
        tower.hp_past = [600, 600, 600, 600, -1];
        for (i, p) in tower.weak[..7].iter_mut().enumerate() {
            *p = up(P, 0.8 + i as f32 * 1.4);
        }
        run(vec![tower], |brain, scene, m| {
            let hit = |m: &mut Mind, y: f32| {
                m.st.lid_bosses(
                    brain,
                    &scene.look,
                    (152, 1),
                    crate::bosslaw::Sweep {
                        at: up(P, y),
                        from_y: P[1] + y + 0.67,
                        crash: false,
                        first: false,
                    },
                );
            };
            hit(m, 10.8);
            let hp = m.st.receivers.health[0].hp;
            assert_eq!(hp[6], 0);
            assert_eq!(hp[0], 600);
            assert!(!m.boss_dead((1, 1)));
            for i in (4..=16).rev() {
                hit(m, i as f32 * 0.65);
            }
            assert!(m.boss_dead((1, 1)));
            assert_eq!(m.special_drop((1, 1)), Some((KIND_STINGER, P)));
        });
    }

    #[test]
    fn columns_and_lids_share_partial_damage_in_either_order() {
        for first in [true, false] {
            run(vec![foe(KIND_DRIZZLER)], |brain, scene, m| {
                let mut s = Strike::new(VOLLEY);
                let slam = |m: &mut Mind| {
                    m.st.lid_bosses(
                        brain,
                        &scene.look,
                        (152, 1),
                        crate::bosslaw::Sweep {
                            at: up(P, 4.),
                            from_y: P[1] + 5.,
                            crash: false,
                            first: true,
                        },
                    )
                };
                if first {
                    slam(m);
                }
                column_at(m, brain, scene, &mut s, 0, 7.7);
                if !first {
                    slam(m);
                }
                assert_eq!(m.st.receivers.health[0].hp[0], 3500);
            });
        }
    }

    #[test]
    fn a_lid_needs_the_eels_driver_and_drops_eggs_there() {
        let mut eel = foe(KIND_EEL);
        eel.position[0] += 18.;
        eel.aim = up(P, 1.5);
        run(vec![eel], |brain, scene, m| {
            m.st.lid_bosses(
                brain,
                &scene.look,
                (152, 1),
                crate::bosslaw::Sweep {
                    at: up(P, 4.),
                    from_y: P[1] + 5.,
                    crash: false,
                    first: true,
                },
            );
            assert!(m.boss_dead((1, 1)));
            assert_eq!(m.special_drop((1, 1)), Some((KIND_EEL, eel.aim)));
        });
    }

    fn column_at(
        m: &mut Mind,
        brain: &Brain,
        scene: &Scene,
        s: &mut Strike,
        sender: usize,
        radius: f32,
    ) {
        let mut actors = m.actors(scene);
        let hit = Column {
            sender,
            at: P,
            radius,
            time: m.t(),
        };
        m.column(brain, scene, s, &mut actors, hit);
    }

    #[test]
    fn simultaneous_senders_pay_each_receiver_at_its_own_first_contact_then_five_later() {
        let mut s = Strike::new(VOLLEY);
        let key = (3, 1);
        s.age = 13;
        assert!(s.admit(key, 1, 0));
        assert!(s.admit(key, 1, 1));
        assert!(s.admit(key, 1, 2));
        assert!(s.admit(key, 2, 0));
        assert!(s.admit((3, 2), 1, 0));
        for age in 14..18 {
            s.age = age;
            assert!(!s.admit(key, 1, 0));
        }
        s.age = 18;
        assert!(s.admit(key, 1, 0));
    }

    #[test]
    fn the_column_grows_and_is_finite_above_and_below() {
        assert!((0.01 + 7.69 * spread(25) - 4.624).abs() < 0.001);
        assert!((0.5 + 6.5 * spread(40) - 6.014).abs() < 0.001);
        assert_eq!(spread(0), 0.);
        assert_eq!(spread(50), 1.);
        assert!(overlaps(P, 7.7, up(P, 21.), 1.));
        assert!(!overlaps(P, 7.7, up(P, 21.1), 1.));
        assert!(!overlaps(P, 7.7, up(P, -11.1), 1.));
        assert!(!overlaps(P, 7.7, [18.5, 36.3, 20.], 1.));
    }

    #[test]
    fn a_press_fills_the_tank_launches_on_time_and_paints_on_the_landing_clock() {
        run(vec![], |brain, scene, m| {
            let leg = Leg {
                walk: Walk::Stand,
                swim: false,
                aim: Aim::Chain,
                refill: false,
                paint_ahead: false,
            };
            assert!(m.start_special(&VOLLEY));
            assert_eq!(m.ink(), 1.);
            assert!(!m.start_special(&VOLLEY));
            for (i, launch) in LAUNCHES.into_iter().enumerate() {
                let at = (PRESS + launch) as i32;
                m.go(brain, scene, &leg, at - 1 - m.t());
                assert!(matches!(
                    m.special.as_ref().unwrap().markers[i],
                    Marker::Ready
                ));
                assert!(m.aims_special());
                m.go(brain, scene, &leg, 1);
                assert!(matches!(
                    m.special.as_ref().unwrap().markers[i],
                    Marker::Fly(..)
                ));
                assert!(!m.squid());
                assert_eq!(m.ink(), 1.);
            }
            assert!(!m.aims_special() && !m.aim_special(&VOLLEY));
            let Marker::Stuck { blast, at, .. } = m.special.as_ref().unwrap().markers[0] else {
                panic!("first did not meet floor")
            };
            let opens = PRESS + LAUNCHES[0] + DELAY;
            assert!((opens + 1..opens + 20).contains(&blast));
            assert!(flat(at, P) < 4., "{at:?}");
            m.go(brain, scene, &leg, blast as i32 - 1 - m.t());
            assert_ne!(
                m.st.paint_run.as_ref().unwrap().at(at, m.t()),
                Some(crate::paint::Owner::Ours)
            );
            m.go(brain, scene, &leg, 1);
            assert_eq!(
                m.st.paint_run.as_ref().unwrap().at(at, m.t()),
                Some(crate::paint::Owner::Ours)
            );
            assert!(m.special_active() && !m.start_special(&VOLLEY));
            m.go(brain, scene, &leg, 260 - m.t());
            assert!(!m.special_active());
            assert_eq!(m.special_places().iter().flatten().count(), 3);
            assert!(m.start_special(&VOLLEY));
            assert_eq!(m.special_spent(), 2);
        });
    }

    #[test]
    fn the_feet_are_the_programs_from_the_acceptance_and_the_gun_waits_for_the_actions_end() {
        run(vec![foe(KIND_CHUM)], |brain, scene, m| {
            let leg = Leg {
                walk: Walk::Along([1., 0.]),
                swim: true,
                aim: Aim::Comers,
                refill: false,
                paint_ahead: true,
            };
            assert!(m.start_special(&VOLLEY));
            m.go(brain, scene, &leg, PRESS as i32);
            let q = m.q();
            assert!(flat(q, Q) < 0.1);
            m.go(brain, scene, &leg, DURATION as i32 - 1);
            assert!(m.q()[0] > q[0] + 6.);
            assert!(!m.squid());
            assert_eq!(m.ink(), 1.);
        });
    }

    #[test]
    fn new_places_are_for_the_devices_in_the_hand_alone() {
        run(vec![], |brain, scene, m| {
            let leg = Leg {
                walk: Walk::Stand,
                swim: false,
                aim: Aim::Chain,
                refill: false,
                paint_ahead: false,
            };
            assert!(!m.aim_special(&VOLLEY));
            assert!(m.start_special(&VOLLEY));
            assert_eq!(
                m.special_opens(0),
                (PRESS + LAUNCHES[0] + DELAY + 26) as i32
            );
            m.go(brain, scene, &leg, (PRESS + LAUNCHES[0]) as i32 + 3);
            let to = [20., 15.5, 10.];
            assert!(m.aim_special(&Volley {
                targets: [to; 3],
                ..VOLLEY
            }));
            m.go(brain, scene, &leg, 130 - m.t());
            let at = m.special_places().map(Option::unwrap);
            assert!(flat(at[0], P) < 4.);
            assert!(flat(at[1], to) < 4. && flat(at[2], to) < 4., "{at:?}");
            assert_eq!(m.special_spent(), 1);
        });
    }

    #[test]
    fn a_first_contact_on_the_final_update_still_hurts_once() {
        run(vec![foe(KIND_CHUM)], |b, w, m| {
            let mut s = Strike::new(VOLLEY);
            let (mut at, r) = lesser(&m.st.comers[0], P).unwrap();
            at[0] += 7.66 + r;
            s.markers[0] = Marker::Stuck {
                at,
                bind: None,
                blast: 1,
            };
            m.st.t = 50;
            m.devices(b, w, &mut s, 50);
            assert_eq!(m.st.comers[0].hp, 1000.);
            m.st.t += 1;
            m.devices(b, w, &mut s, 1);
            assert_eq!(m.st.comers[0].hp, 500.);
            assert!(matches!(s.markers[0], Marker::Done(Some(_))));
        });
    }

    #[test]
    fn a_direct_hit_takes_the_table_count_on_every_kind() {
        for (kind, hits) in [
            (KIND_CHUM, 2),
            (KIND_COHOCK, 8),
            (KIND_SMALLFRY, 1),
            (KIND_SNATCHER, 2),
            (KIND_STEELHEAD, 10),
            (KIND_FLYFISH, 8),
            (KIND_SCRAPPER, 10),
            (KIND_EEL, 10),
            (KIND_STINGER, 2),
            (KIND_MAWS, 24),
            (KIND_DRIZZLER, 18),
            (KIND_PILLAR, 1),
            (KIND_FLIPPER, 24),
            (KIND_BIG_SHOT, 24),
            (KIND_LID, 10),
        ] {
            run(vec![foe(kind)], |brain, scene, m| {
                let mut s = Strike::new(VOLLEY);
                for i in 0..hits {
                    assert!(s.kills.is_empty(), "early death for kind {kind} after {i}");
                    s.age = (i / 3) * 5;
                    column_at(m, brain, scene, &mut s, (i % 3) as usize, 7.7);
                }
                assert_eq!(s.kills, [(0, 1, kind)], "kind {kind}");
                if is_lesser(kind) {
                    assert_eq!(m.lessers_died(), [(0, 1)]);
                } else {
                    assert!(m.boss_dead((1, 1)), "kind {kind}");
                }
            });
        }
    }

    #[test]
    fn a_steelhead_can_die_by_the_bomb_before_the_body_and_a_shield_is_separate() {
        let mut steel = foe(KIND_STEELHEAD);
        steel.behaviour_state = 5;
        steel.flags = 1;
        steel.weak[0] = up(P, 5.);
        run(vec![steel], |b, w, m| {
            let mut s = Strike::new(VOLLEY);
            for i in 0..6 {
                s.age = 5 * i;
                column_at(m, b, w, &mut s, 0, 7.7);
            }
            assert!(m.boss_dead((1, 1)));
            assert_eq!(&m.st.receivers.health[0].hp[..2], &[0, 2000]);
        });
        run(vec![foe(KIND_SCRAPPER)], |b, w, m| {
            let mut s = Strike::new(VOLLEY);
            column_at(m, b, w, &mut s, 0, 7.7);
            assert_eq!(&m.st.receivers.health[0].hp[..2], &[4500, 5500]);
        });
    }

    #[test]
    fn a_born_stinger_loses_each_pot_and_has_one_death_even_without_a_gun_goal() {
        run(vec![], |b, w, m| {
            let mut s = Strike::new(VOLLEY);
            m.bring_out(b, w, KIND_STINGER, P);
            let key = m.bosses_at()[0].key;
            assert_eq!(m.special_targets(w), vec![(key, KIND_STINGER, P)]);
            column_at(m, b, w, &mut s, 0, 7.7);
            assert_eq!(&m.st.receivers.health[0].hp[..7], &[100; 7]);
            column_at(m, b, w, &mut s, 1, 7.7);
            column_at(m, b, w, &mut s, 2, 7.7);
            assert_eq!(s.kills.len(), 1);
            assert!(m.boss_dead(m.bosses_at()[0].key));
            assert!(m.special_targets(w).is_empty());
        });
    }

    #[test]
    fn a_moving_body_catches_the_marker_but_the_blast_stays_put() {
        run(vec![foe(KIND_COHOCK)], |b, w, m| {
            let mut s = Strike::new(VOLLEY);
            s.age = 20;
            s.markers[0] = Marker::Fly([10., 16., 18.], [0., 0., 2.]);
            m.st.t = 21;
            m.devices(b, w, &mut s, 1);
            let Marker::Stuck {
                at,
                blast,
                bind: Some(_),
                ..
            } = s.markers[0]
            else {
                panic!("missed body")
            };
            assert_eq!(blast, 101);
            m.st.comers[0].pos[0] += 2.;
            m.st.t = 101;
            m.devices(b, w, &mut s, 80);
            let Marker::Stuck {
                at: centre,
                bind: None,
                ..
            } = s.markers[0]
            else {
                panic!("still attached")
            };
            assert_eq!(centre[0], at[0] + 2.);
            m.st.comers[0].pos[0] += 3.;
            m.st.t += 1;
            m.devices(b, w, &mut s, 1);
            assert!(matches!(s.markers[0],Marker::Stuck {at,..} if at==centre));
        });
    }
}
