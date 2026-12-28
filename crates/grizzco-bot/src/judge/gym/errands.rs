//! One way of killing each kind of boss, a move at a time in the policy's own words. A look
//! tries them beside the net's moves ([`super::ahead`]) and plays them on for longer than those
//! go, so that a kill that takes four seconds of walking and waiting is seen whole.
use super::*;
use crate::bosslaw::{LID_CHARGE, LID_DOWN, LID_FALL, LID_LINEAR, LID_STANDBY, LID_STANDBY_START};
use crate::nav::Roads;
use crate::world::{
    Foe, KIND_DRIZZLER, KIND_EEL, KIND_FLIPPER, KIND_FLYFISH, KIND_LID, KIND_MAWS, KIND_PILLAR,
    KIND_SCRAPPER, KIND_SNATCHER, KIND_STEELHEAD, KIND_STINGER,
};

/// How long a look plays an errand on at the most, frames
pub(super) const LASTS: i32 = 240;

/// The ways of a tide's stage made and written to their file if they are not there yet: the next
/// process and its copies have them. Without them only the eggs have an errand
pub(super) fn prepare(world: &mut Brain, tide: u8, from: [f32; 3]) {
    if roads(tide).is_some() {
        return;
    }
    if let (Some(nav), Some(to)) = (world.nav.as_mut(), crate::nav::roads_file(tide)) {
        let made = nav.roads(from, 56.0).bytes();
        std::fs::write(&to, made).unwrap_or_else(|e| panic!("{to}: {e}"));
        eprintln!("ways written to {to}: start again");
    }
}

fn roads(tide: u8) -> Option<&'static Roads> {
    crate::nav::roads_kept(tide)
}

/// An errand under way: the boss, none for the eggs that lie, and where the feet were last sent, looked for anew only when that no longer does
#[derive(Clone, Copy, Debug)]
pub(super) struct Errand {
    pub key: Option<Key>,
    goal: Option<usize>,
}

/// What the feet and the gun are to do: a place to be at, or a move of the feet's own
enum Do {
    /// To a place by the roads, and there a stay
    At(usize),
    /// A way of the world's, as the crow flies
    Way([f32; 2]),
    Stay,
    Refill,
    /// A way over whatever is there, for a jump
    Jump([f32; 2]),
    /// The egg in the hands home
    Eggs,
}

impl Errand {
    pub(super) fn new(key: Key) -> Self {
        Self {
            key: Some(key),
            goal: None,
        }
    }

    /// Egg after egg home
    pub(super) fn eggs() -> Self {
        Self {
            key: None,
            goal: None,
        }
    }

    /// What a look tries at a moment: the eggs, the nearest Snatcher, and the bosses soonest dead, so many at the most
    pub(super) fn some(
        world: &Brain,
        scene: &Scene,
        at: &Mind,
        row: &World,
        most: usize,
    ) -> Vec<(Move, Self)> {
        let q = at.q();
        let near = |s: &&Foe| flat(s.pos, q);
        let thief = row
            .foes
            .iter()
            .filter(|s| s.alive() && s.raw.kind == KIND_SNATCHER && near(s) < 14.0)
            .min_by(|a, b| near(a).total_cmp(&near(b)));
        let mut all: Vec<_> = row
            .foes
            .iter()
            .filter(|s| s.alive() && !is_lesser(s.raw.kind) && s.raw.kind != KIND_SNATCHER)
            .filter_map(|s| Some((about(world, at, row, s)?, s.key())))
            .collect();
        all.sort_by(|a, b| a.0.total_cmp(&b.0));
        let kinds = [Self::eggs()]
            .into_iter()
            .chain(thief.map(|s| Self::new(s.key())))
            .chain(all.into_iter().map(|a| Self::new(a.1)));
        kinds
            .filter_map(|mut e| Some((e.next(world, scene, at, row)?, e)))
            .take(most)
            .collect()
    }

    /// The next least move of it; none when it is over or there is no way
    pub(super) fn next(
        &mut self,
        world: &Brain,
        scene: &Scene,
        at: &Mind,
        row: &World,
    ) -> Option<Move> {
        let Some(key) = self.key else {
            let some = at.holding() || !at.lying(scene).is_empty();
            return some.then_some(Move {
                way: ACTS - 1,
                gun: 0,
                long: 0,
            });
        };
        let r = roads(row.tide)?;
        let nav = world.nav.as_ref()?;
        let s = row.foes.iter().find(|s| s.key() == key && s.alive())?;
        let q = at.q();
        let told: Vec<Key> = bosses(row, q).iter().map(|s| s.key()).collect();
        // The gun has the five nearest for its first, a Snatcher by what comes
        let own = told.iter().position(|k| *k == key).map(|k| 3 + k);
        let gun = own.or((s.raw.kind == KIND_SNATCHER).then_some(1))?;
        let i = r.place(nav, q)?;
        let see = Sees {
            world,
            scene,
            at,
            row,
            r,
            i,
            q,
        };
        let (feet, on) = match s.raw.kind {
            KIND_MAWS => see.maws(s)?,
            KIND_FLYFISH => see.flyfish(s)?,
            KIND_LID => see.lid(s, &mut self.goal)?,
            KIND_SCRAPPER => see.scrapper(s)?,
            KIND_STEELHEAD => see.steelhead(s, &mut self.goal)?,
            KIND_FLIPPER => see.flipper(s, &mut self.goal)?,
            KIND_DRIZZLER => see.stand(s, s.pos, [4.5, 9.0], &mut self.goal, true)?,
            KIND_PILLAR => see.stand(s, s.pos, [7.2, 9.0], &mut self.goal, false)?,
            KIND_STINGER => see.stand(s, s.pos, [6.0, 9.8], &mut self.goal, false)?,
            KIND_EEL => see.eel(s)?,
            KIND_SNATCHER => see.stand(s, s.pos, [2.0, 9.0], &mut self.goal, false)?,
            _ => return None,
        };
        let way = match feet {
            Do::Refill => 1 + WAYS,
            Do::Stay => 0,
            Do::Way(d) => see.open(d),
            Do::Jump(d) => way_of(d),
            Do::Eggs => ACTS - 1,
            Do::At(j) => {
                self.goal = Some(j);
                if flat(q, r.at[j]) < 1.3 && (q[1] - r.at[j][1]).abs() < 1.5 {
                    0
                } else {
                    see.open(r.way(q, i, j))
                }
            }
        };
        let gun = if on {
            gun
        } else if (1..=WAYS).contains(&way) && see.unpainted(way) {
            2
        } else {
            0
        };
        Some(Move { way, gun, long: 0 })
    }
}

/// The nearest of the policy's ways to one of the world's
pub(super) fn way_of(d: [f32; 2]) -> usize {
    let k = d[0].atan2(d[1]).rem_euclid(core::f32::consts::TAU);
    1 + (k / core::f32::consts::TAU * WAYS as f32).round() as usize % WAYS
}

struct Sees<'a> {
    world: &'a Brain,
    scene: &'a Scene<'a>,
    at: &'a Mind,
    row: &'a World,
    r: &'static Roads,
    /// The place the feet are at
    i: usize,
    q: [f32; 3],
}

impl Sees<'_> {
    /// The policy's way nearest to one of the world's that has ground for a step
    fn open(&self, d: [f32; 2]) -> usize {
        let k = way_of(d);
        let nav = self.world.nav.as_ref();
        let dry = |far: f32| {
            [0i32, 1, -1, 2, -2, 3, -3]
                .into_iter()
                .map(|o| 1 + (k as i32 - 1 + o).rem_euclid(WAYS as i32) as usize)
                .find(|k| {
                    let (x, z) = ((k - 1) as f32 * core::f32::consts::TAU / WAYS as f32).sin_cos();
                    nav.is_none_or(|n| n.dry_ahead(self.q, [x, z], far))
                })
        };
        // A squid at its pace is 4 on before it stands
        let v = self.row.me.velocity;
        let runs = self.at.squid() && v[0].hypot(v[2]) > 0.12;
        runs.then(|| dry(4.2))
            .flatten()
            .or_else(|| dry(1.7))
            .unwrap_or(k)
    }

    /// Whether a squid stands there: no grate
    fn solid(&self, p: [f32; 3]) -> bool {
        self.world.nav.as_ref().is_none_or(|n| {
            let [a, b] = [
                n.grid.ground(p[0], p[1] + 0.3, p[2]),
                n.grid.ground_of_squid(p[0], p[1] + 0.3, p[2]),
            ];
            a.zip(b).is_some_and(|(a, b)| a - b < 0.5)
        })
    }

    /// The tank filled where a squid can: here, or at the nearest such ground
    fn refill(&self) -> Option<Do> {
        let round = |r: f32| {
            (0..8).all(|k| {
                let (s, c) = (k as f32 * core::f32::consts::TAU / 8.0).sin_cos();
                self.solid([self.q[0] + r * s, self.q[1], self.q[2] + r * c])
            })
        };
        if self.solid(self.q) && round(0.7) && !self.r.shore[self.i] {
            return Some(Do::Refill);
        }
        self.soonest(200.0, |_| true, |_| 0.0).map(|b| Do::At(b.0))
    }

    /// Whether the ground along a way is not ours, a squid's pace gone there
    fn unpainted(&self, way: usize) -> bool {
        let (x, z) = ((way - 1) as f32 * core::f32::consts::TAU / WAYS as f32).sin_cos();
        [1.5, 3.0].iter().any(|r| {
            self.at.owner_at(
                self.world,
                self.scene,
                [self.q[0] + x * r, self.q[1], self.q[2] + z * r],
            ) != Owner::Ours
        })
    }

    fn sight(&self, from: [f32; 3], to: [f32; 3]) -> bool {
        let nav = self.world.nav.as_ref();
        let eye = [from[0], from[1] + 1.1, from[2]];
        // Short of what it is at, whose own body or ground is no wall
        let d = dist(eye, to).max(0.1);
        let short = (1.0 - 0.8 / d).max(0.1);
        let end = core::array::from_fn(|k| eye[k] + (to[k] - eye[k]) * short);
        nav.is_none_or(|n| crate::shot::stage_meets(&n.grid, eye, end).is_none())
    }

    /// The soonest place there is, by a cost of its own on top of the way's frames
    fn soonest(
        &self,
        most: f32,
        good: impl Fn([f32; 3]) -> bool,
        more: impl Fn([f32; 3]) -> f32,
    ) -> Option<(usize, f32)> {
        let mut best: Option<(usize, f32, f32)> = None;
        for (j, t) in self.r.from(self.i) {
            if t > most || best.is_some_and(|b| t >= b.1) {
                break;
            }
            let p = self.r.at[j];
            if (self.r.shore[j] && t > 8.0) || !good(p) || !self.solid(p) {
                continue;
            }
            let cost = t + more(p);
            if best.is_none_or(|b| cost < b.1) {
                best = Some((j, cost, t));
            }
        }
        best.map(|b| (b.0, b.2))
    }

    fn in_ring(p: [f32; 3], of: [f32; 3], ring: [f32; 2]) -> bool {
        (ring[0]..=ring[1]).contains(&flat(p, of))
    }

    /// Whether another place does as well still: the one it is on the way to
    fn keeps(&self, goal: Option<usize>, good: impl Fn([f32; 3]) -> bool) -> Option<usize> {
        goal.filter(|j| self.r.frames(self.i, *j).is_some() && good(self.r.at[*j]))
    }

    /// A stand so far off a boss with its point in sight, the gun on it from there
    fn stand(
        &self,
        s: &Foe,
        of: [f32; 3],
        ring: [f32; 2],
        goal: &mut Option<usize>,
        waits: bool,
    ) -> Option<(Do, bool)> {
        let point = self
            .at
            .boss_point_of(self.scene, s.key())
            .filter(|p| finite(*p))
            .unwrap_or([s.pos[0], s.pos[1] + 1.5, s.pos[2]]);
        let good = |p: [f32; 3]| Self::in_ring(p, of, ring) && self.sight(p, point);
        let here =
            Self::in_ring(self.q, of, [ring[0] - 0.7, ring[1] + 0.5]) && self.sight(self.q, point);
        let bare = self.at.hurtable(self.world, self.scene).contains(&s.key());
        if here || bare {
            // Nothing to shoot at yet: the tank filled the while
            let rests = waits && !bare && self.at.ink() < 0.9;
            return Some((
                if rests { self.refill()? } else { Do::Stay },
                bare || !waits,
            ));
        }
        if self.at.ink() < 0.25 && flat(self.q, of) > ring[1] {
            return Some((self.refill()?, false));
        }
        let j = self
            .keeps(*goal, good)
            .or_else(|| self.soonest(400.0, good, |_| 0.0).map(|b| b.0))?;
        Some((Do::At(j), false))
    }

    /// Bombed as it comes up: the tank full by then, and from its rise on the feet off its mouth, 4.5 to 6 from it, the gun on it
    fn maws(&self, s: &Foe) -> Option<(Do, bool)> {
        let age = s.raw.state_time;
        let home = self.row.basket?;
        match s.raw.behaviour_state {
            5 | 6 if age < 66.0 || s.raw.behaviour_state == 6 && age < 14.0 => {
                let far = flat(self.q, s.pos);
                // It comes up where it is: off it, not along the way it looks, and round when there is no ground
                let from = toward(s.pos, self.q);
                let round = |by: f32| {
                    let (sn, c) = by.sin_cos();
                    [from[0] * c - from[1] * sn, from[0] * sn + from[1] * c]
                };
                let nav = self.world.nav.as_ref()?;
                let want = 5.2;
                let feet = if (4.4..=6.2).contains(&far) {
                    Do::Stay
                } else if far > 6.2 {
                    Do::Way([-from[0], -from[1]])
                } else {
                    let off = [0.0f32, 0.4, -0.4, 0.8, -0.8, 1.2, -1.2]
                        .into_iter()
                        .map(round)
                        .find(|d| nav.dry_ahead(self.q, *d, want - far + 0.8));
                    Do::Way(off.unwrap_or(from))
                };
                Some((feet, self.at.ink() >= 0.72 && !self.at.holding()))
            }
            // Under ground after the feet: at the basket's level with the tank for a bomb
            _ if flat(self.q, home) > 8.0 || (self.q[1] - home[1]).abs() > 2.5 => {
                let (j, _) = self.soonest(
                    600.0,
                    |p| flat(p, home) < 7.0 && (p[1] - home[1]).abs() < 2.0,
                    |_| 0.0,
                )?;
                Some((Do::At(j), false))
            }
            _ if self.at.ink() < 0.85 => Some((self.refill()?, false)),
            _ => Some((Do::Stay, false)),
        }
    }

    /// In reach with the tank for a bomb by the time its launchers are low, one out of a jump from the swim, the tank filled
    /// again on the move for the other launcher in the same cycle. An egg in the hands goes home first, as R throws it
    fn flyfish(&self, s: &Foe) -> Option<(Do, bool)> {
        if self.at.holding() {
            return Some((Do::Eggs, false));
        }
        let (cup, [soonest, latest]) = self.at.lob_time(s.key())?;
        let nav = self.world.nav.as_ref()?;
        let to = toward(self.q, cup);
        if self.at.ink() >= 0.72 {
            if self.at.lob_here(s.key()).is_some_and(|l| l.1) {
                return Some((Do::Stay, true));
            }
            // The way nearest to straight at it a jump from here throws from
            let k = way_of(to) as i32 - 1;
            for o in [0i32, 1, -1, 2, -2, 3, -3, 4, -4, 5, -5, 6, -6] {
                let (x, z) = ((k + o) as f32 * core::f32::consts::TAU / WAYS as f32).sin_cos();
                if self.at.hop_now(self.world, s.key(), Some([x, z])).is_some() {
                    return Some((Do::Jump([x, z]), true));
                }
            }
        }
        // Where a jump toward it throws from and comes down on ground: the farther the launcher hangs over the feet the nearer
        let good = |p: [f32; 3]| {
            let far = flat(p, cup);
            (12.0..=24.0 - 0.7 * (cup[1] - p[1])).contains(&far)
                && nav.dry_ahead(p, toward(p, cup), 6.0)
        };
        let there = good(self.q);
        // Soon to be low, the tank for a bomb: at it, else on the move in reach of it
        if there && (self.at.ink() < 0.72 || soonest > 24 || latest < 0) {
            return Some((self.about_there(cup)?, false));
        }
        let (j, _) = self.soonest(700.0, good, |p| 3.0 * (flat(p, cup) - 17.0).abs())?;
        Some((Do::At(j), false))
    }

    /// On the move in reach of a launcher while the tank fills: on our ink, off what comes, on the way it goes; a fill where it is with none round it
    fn about_there(&self, cup: [f32; 3]) -> Option<Do> {
        let nav = self.world.nav.as_ref()?;
        let v = [self.row.me.velocity[0], self.row.me.velocity[2]];
        let pace = v[0].hypot(v[1]);
        let ink = |d: [f32; 2], r: f32| match self.at.owner_at(
            self.world,
            self.scene,
            [self.q[0] + d[0] * r, self.q[1], self.q[2] + d[1] * r],
        ) {
            Owner::Ours => 1.0,
            Owner::Enemy => -1.5,
            Owner::Neither => 0.0,
        };
        let mut best: Option<([f32; 2], f32)> = None;
        for k in 0..WAYS {
            let (x, z) = (k as f32 * core::f32::consts::TAU / WAYS as f32).sin_cos();
            let at = |r: f32| [self.q[0] + x * r, self.q[1], self.q[2] + z * r];
            if !nav.dry_ahead(self.q, [x, z], 5.0) || !self.solid(at(1.5)) || !self.solid(at(3.0)) {
                continue;
            }
            let ours = [1.2, 2.4, 3.6].map(|r| ink([x, z], r)).iter().sum::<f32>() / 3.0;
            if ours < 0.6 {
                continue;
            }
            let near = self.row.foes.iter().filter(|s| {
                s.alive() && is_lesser(s.raw.kind) && (s.pos[1] - self.q[1]).abs() < 4.0
            });
            let bites: f32 = near
                .map(|s| (6.0 - flat(s.pos, at(3.6))).max(0.0) * 0.4)
                .sum();
            let far = flat(at(3.6), cup);
            let out = (13.0 - far).max(far - 19.0).max(0.0) * 0.5;
            let on = if pace > 0.03 {
                0.5 * (v[0] * x + v[1] * z) / pace
            } else {
                0.0
            };
            let score = ours - bites - out + on;
            if best.is_none_or(|b| score > b.1) {
                best = Some(([x, z], score));
            }
        }
        best.map(|b| Do::Way(b.0)).or_else(|| self.refill())
    }

    /// Under it as it hovers, out from under it as it charges, and the gun on it once it is down
    fn lid(&self, s: &Foe, goal: &mut Option<usize>) -> Option<(Do, bool)> {
        let under = [s.pos[0], self.q[1], s.pos[2]];
        let far = flat(self.q, s.pos);
        match s.raw.behaviour_state {
            LID_DOWN => {
                let age = s.raw.state_time;
                if age > 86.0 && !self.at.hurtable(self.world, self.scene).contains(&s.key()) {
                    return None;
                }
                self.stand(s, s.pos, [4.6, 9.0], goal, false)
            }
            LID_CHARGE | LID_FALL => {
                let good = |p: [f32; 3]| {
                    (5.4..=7.8).contains(&flat(p, s.pos)) && (p[1] - self.q[1]).abs() < 1.6
                };
                if (5.2..9.0).contains(&far) {
                    return Some((Do::Stay, true));
                }
                let out = |p: [f32; 3]| {
                    14.0 * (1.0 - {
                        let (a, b) = (toward(s.pos, self.q), toward(s.pos, p));
                        a[0] * b[0] + a[1] * b[1]
                    })
                };
                let j = self
                    .keeps(*goal, good)
                    .or_else(|| self.soonest(120.0, good, out).map(|b| b.0))?;
                Some((Do::At(j), true))
            }
            LID_LINEAR | LID_STANDBY_START | LID_STANDBY => {
                if self.at.ink() < 0.35 && far > 6.0 {
                    return Some((self.refill()?, false));
                }
                // Its trigger is a circle of 4.5 with the feet more than one under it; out again there is to be ground to go to
                let good = |p: [f32; 3]| flat(p, under) <= 4.1 && p[1] < s.pos[1] - 2.0;
                let j = self
                    .keeps(*goal, good)
                    .or_else(|| self.soonest(420.0, good, |_| 0.0).map(|b| b.0))?;
                Some((Do::At(j), false))
            }
            _ => None,
        }
    }

    /// Its plates shot off from the front, where it turns with the feet, then its back while it is down
    fn scrapper(&self, s: &Foe) -> Option<(Do, bool)> {
        let f = [s.raw.forward[0], s.raw.forward[2]];
        let to = toward(s.pos, self.q);
        let ahead = f[0] * to[0] + f[1] * to[1];
        let far = flat(self.q, s.pos);
        let down = s.raw.behaviour_state == 7;
        let point = [s.pos[0], s.pos[1] + 1.2, s.pos[2]];
        if ahead < -0.55 && (3.0..=8.5).contains(&far) && self.sight(self.q, point) {
            return Some((Do::Stay, true));
        }
        if !down {
            // In front of it and in reach: it comes to the feet
            if far > 9.0 || !self.sight(self.q, point) {
                let good =
                    |p: [f32; 3]| (6.0..=9.0).contains(&flat(p, s.pos)) && self.sight(p, point);
                return Some((Do::At(self.soonest(400.0, good, |_| 0.0)?.0), true));
            }
            return Some((Do::Stay, true));
        }
        // Round it at arm's length to its back
        let back = |p: [f32; 3]| {
            let to = toward(s.pos, p);
            (3.4..=7.0).contains(&flat(p, s.pos))
                && f[0] * to[0] + f[1] * to[1] < -0.7
                && (p[1] - s.pos[1]).abs() < 2.5
        };
        let side = |p: [f32; 3]| if self.sight(p, point) { 0.0 } else { 60.0 };
        let (j, _) = self.soonest(260.0, back, side)?;
        if far < 3.2 {
            return Some((Do::Way(to), false));
        }
        // Not through its body
        let d = self.r.way(self.q, self.i, j);
        let near = -(d[0] * to[0] + d[1] * to[1]);
        if near > 0.6 && far < 5.5 {
            let across = [-to[1], to[0]];
            let k = if across[0] * d[0] + across[1] * d[1] >= 0.0 {
                1.0
            } else {
                -1.0
            };
            return Some((
                Do::Way([
                    across[0] * k * 0.95 + to[0] * 0.3,
                    across[1] * k * 0.95 + to[1] * 0.3,
                ]),
                false,
            ));
        }
        Some((Do::At(j), false))
    }

    /// Ten off it as its head opens, the gun on it till the bomb leaves
    fn steelhead(&self, s: &Foe, goal: &mut Option<usize>) -> Option<(Do, bool)> {
        let (state, age) = (s.raw.behaviour_state, s.raw.state_time);
        let throws = matches!(state, 5 | 6);
        if throws && age > 164.0 {
            return None;
        }
        let point = [s.pos[0], s.pos[1] + 7.6, s.pos[2]];
        let good = |p: [f32; 3]| Self::in_ring(p, s.pos, [8.4, 10.4]) && self.sight(p, point);
        let here = Self::in_ring(self.q, s.pos, [7.6, 10.8]) && self.sight(self.q, point);
        if here && !throws && self.at.ink() < 0.7 {
            return Some((self.refill()?, false));
        }
        if here {
            return Some((Do::Stay, throws && age > 40.0));
        }
        if self.at.ink() < 0.3 && !throws {
            return Some((self.refill()?, false));
        }
        let j = self.keeps(*goal, good).or_else(|| {
            self.soonest(400.0, good, |p| 8.0 * (flat(p, s.pos) - 9.6).abs())
                .map(|b| b.0)
        })?;
        Some((
            Do::At(j),
            throws && age > 60.0 && flat(self.q, s.pos) < 11.0,
        ))
    }

    /// In its ring with the gun on the ring, or on itself while it hangs
    fn flipper(&self, s: &Foe, goal: &mut Option<usize>) -> Option<(Do, bool)> {
        let f = self.at.rings().find(|r| r.0 == s.key()).map(|r| r.1);
        if let Some(f) = f {
            let aim = f.aim;
            let good =
                |p: [f32; 3]| (2.0..=6.5).contains(&flat(p, aim)) && (p[1] - aim[1]).abs() < 2.0;
            if good(self.q) {
                return Some((Do::Stay, true));
            }
            let j = self
                .keeps(*goal, good)
                .or_else(|| self.soonest(200.0, good, |_| 0.0).map(|b| b.0))?;
            return Some((Do::At(j), flat(self.q, aim) < 12.0));
        }
        self.stand(s, s.pos, [4.0, 9.5], goal, true)
    }

    /// By the driver at its tail, off its head and its curtain
    fn eel(&self, s: &Foe) -> Option<(Do, bool)> {
        let point = self
            .at
            .boss_point_of(self.scene, s.key())
            .filter(|p| finite(*p))?;
        let body: Vec<[f32; 3]> = self
            .row
            .attacks
            .iter()
            .filter(|a| a.kind == ATTACK_EEL_POINT && finite(a.position))
            .map(|a| a.position)
            .collect();
        let clear = |p: [f32; 3], by: f32| {
            body.iter()
                .all(|b| flat(*b, p) > by || (b[1] - p[1]).abs() > 3.5)
        };
        let bare = self.at.hurtable(self.world, self.scene).contains(&s.key());
        if bare && flat(self.q, s.pos) > 5.5 && clear(self.q, 1.8) {
            return Some((Do::Stay, true));
        }
        let good = |p: [f32; 3]| {
            Self::in_ring(p, point, [4.5, 9.0])
                && flat(p, s.pos) > 7.5
                && clear(p, 2.4)
                && self.sight(p, point)
        };
        // The way there not across its body nor by its head
        let more = |p: [f32; 3]| {
            let way = [0.25f32, 0.5, 0.75]
                .map(|k| core::array::from_fn(|i| self.q[i] + (p[i] - self.q[i]) * k));
            let n = way
                .iter()
                .filter(|w| !clear(**w, 2.0) || flat(**w, s.pos) < 4.0)
                .count();
            90.0 * n as f32
        };
        let (j, _) = self.soonest(360.0, good, more)?;
        Some((Do::At(j), bare))
    }
}

/// How soon a boss could be dead by its errand, frames: the way there and what its windows and HP take, about, for a player by rule and for which of
/// them a look tries
pub(super) fn about(world: &Brain, at: &Mind, row: &World, s: &Foe) -> Option<f32> {
    let r = roads(row.tide)?;
    let i = r.place(world.nav.as_ref()?, at.q())?;
    let reach = if s.raw.kind == KIND_FLYFISH {
        14.0
    } else {
        9.0
    };
    let point = if s.raw.kind == KIND_FLYFISH {
        at.lob_time(s.key())?.0
    } else {
        s.pos
    };
    let t = r.from(i).find(|(j, _)| flat(r.at[*j], point) < reach)?.1;
    let comes = match s.raw.kind {
        KIND_SCRAPPER | KIND_MAWS => 0.5,
        _ => 1.0,
    };
    let takes = match s.raw.kind {
        KIND_SNATCHER => 20.0,
        KIND_STINGER | KIND_PILLAR => 100.0,
        KIND_LID => 170.0,
        KIND_SCRAPPER => 200.0,
        KIND_FLIPPER | KIND_DRIZZLER => 260.0,
        _ => 200.0,
    };
    Some(t * comes + takes * left_of(s).max(0.2))
}
