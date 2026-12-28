//! A Fish Stick's fish's shots: each fish's clock, the launch from its place as it goes round,
//! and the flight, a player's shot's own ([`crate::shot::step_velocity`]) with a longer straight
//! start. The heights they start at bob by a phase a row does not have, so the middle is taken.

use crate::geom::Hyp;
use crate::geom::finite;
use crate::world::{Foe, KIND_PILLAR};

/// The Attack's behaviour state
const ATTACK: u8 = 9;
/// A fish's clock: the first's first shot, from fish to fish, and a fish's next
const FIRST: i32 = 56;
const FISH_APART: i32 = 7;
const SPAN: i32 = 56;
/// Where a shot is as first seen, off its fish along the radius out, up and along the turn, and its
/// velocity
const FROM: [f32; 3] = [0.444, 0.553, 1.320];
const VELOCITY: [f32; 3] = [-0.2776, -0.2667, 0.4617];
/// Straight updates from there
const STRAIGHT: u32 = 9;
/// Updates a shot is followed for
const AGES: usize = 56;
/// What a shot takes
pub const SHOT_HP: f32 = 100.0;
/// How near a shot passes the feet's body, a line from 0.3 to 1.1 over them, to take it
const REACH: f32 = 0.7;
const BODY: [f32; 2] = [0.3, 1.1];
/// The most shots a look follows: a bit each
pub const MOST: usize = 64;

/// How wide a shot's paint is where it meets the stage, half of it
const PAINT_HALF: f32 = 3.5;
/// Each fish's shot sheds splashes of its own
const SPLASH_HALF: f32 = 2.5;
/// Its depth factor by the launch's angle down to the contact
const DEPTH_DEGREES: [f32; 2] = [10.0, 35.0];
const DEPTH_SCALE: [f32; 2] = [2.4, 1.2];
/// A stamp of its sides' ratio from this is a long one, moved along the shot's way by half its
/// length less half its width
const LONG_STAMP: f32 = 1.3;
/// Of a stamp's request the game's map has the enemy's ink within this share of its semi-axes
const FOOTPRINT: f32 = 0.6;

/// Where a shot meets the stage, and the enemy's paint it lays there
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Landing {
    /// The look's frame it meets the stage at
    pub t: i32,
    /// The Fish Stick and launch frame when this landing came from a forecast shot.
    pub(crate) source: Option<((u16, u16), i32)>,
    /// Where it meets it
    pub at: [f32; 3],
    /// It went into the water first, which takes no paint
    pub wet: bool,
    /// Its stamp's middle, its way along the stage (a unit) and its painted semi-axes across and along that way
    pub(crate) centre: [f32; 2],
    pub(crate) way: [f32; 2],
    pub(crate) semi: [f32; 2],
}

impl Landing {
    /// A shot launched at `launch` that meets the stage at `at` going `way`
    pub fn new(t: i32, launch: [f32; 3], at: [f32; 3], way: [f32; 2]) -> Self {
        let h = (at[0] - launch[0]).hypot(at[2] - launch[2]);
        let s = if h <= 0.0 {
            1.0
        } else {
            let degrees = ((at[1] - launch[1]).abs() / h).atan().to_degrees();
            ((degrees - DEPTH_DEGREES[0]) / (DEPTH_DEGREES[1] - DEPTH_DEGREES[0])).clamp(0.0, 1.0)
        };
        let depth = (DEPTH_SCALE[0] + s * (DEPTH_SCALE[1] - DEPTH_SCALE[0])).clamp(1.0, 5.0);
        let (sr, qr) = (depth.sqrt(), depth.sqrt().sqrt());
        let size = [
            (PAINT_HALF + PAINT_HALF) / sr * qr,
            (PAINT_HALF + PAINT_HALF) * sr * qr,
        ];
        let ratio = size[1] / size[0];
        let ahead = if ratio >= LONG_STAMP {
            size[1] * ((ratio - 1.0) / (ratio + ratio))
        } else {
            0.0
        };
        Self {
            t,
            source: None,
            at,
            wet: false,
            centre: [at[0] + way[0] * ahead, at[2] + way[1] * ahead],
            way,
            semi: [size[0] / 2.0 * FOOTPRINT, size[1] / 2.0 * FOOTPRINT],
        }
    }
}

/// The degrees a Fish Stick turns in the frame it comes to an Attack age (120 a second squared to
/// 180 a second)
fn turn_at(age: i32) -> f32 {
    (age as f32 / 30.0).clamp(0.0, 3.0)
}

/// The degrees turned from an Attack age to another
fn turned(from: i32, to: i32) -> f32 {
    if to >= from {
        (from + 1..=to).map(turn_at).sum()
    } else {
        -turned(to, from)
    }
}

/// A shot: the look's frame it is first seen at and its way from there, in the world
#[derive(Clone, Debug)]
pub struct Shot {
    pub seen: i32,
    key: (u16, u16),
    at: [f32; 3],
    out: [f32; 2],
}

impl Shot {
    fn launch(&self) -> [f32; 3] {
        let first = flight()[1];
        [
            self.at[0] - (self.out[0] * first[0] - self.out[1] * first[2]),
            self.at[1] - first[1],
            self.at[2] - (self.out[1] * first[0] + self.out[0] * first[2]),
        ]
    }

    /// Where a fish's shot comes down: thrown steeply down, with a share of the fish's own motion.
    /// Its exact pitch is not in a row, so the middle one stands for it.
    fn splash(&self, axis: [f32; 3], age: i32, nav: &crate::nav::Nav) -> Option<Landing> {
        let origin = self.launch();
        let (x, z) = (origin[0] - axis[0], origin[2] - axis[2]);
        let (sn, cs) = turn_at(age).to_radians().sin_cos();
        let (down, forward) = 65.0_f32.to_radians().sin_cos();
        let vel = [
            -self.out[1] * forward * 0.25 + 0.3 * (x - (x * cs + z * sn)),
            -down * 0.25,
            self.out[0] * forward * 0.25 + 0.3 * (z - (z * cs - x * sn)),
        ];
        let grid = &nav.grid;
        let (at, k) = crate::own_paint::fall(origin, vel, nav.water, |p, q| {
            crate::shot::stage_meets(grid, p, q)
        })?;
        Some(Landing {
            t: self.seen - 1 + k as i32,
            source: Some((self.key, self.seen - 1)),
            at,
            wet: false,
            centre: [at[0], at[2]],
            way: crate::geom::toward(origin, self.at),
            semi: [SPLASH_HALF * FOOTPRINT; 2],
        })
    }
}

/// A Fish Stick's shots in a look
#[derive(Clone, Debug, Default)]
pub struct Shots {
    shots: Vec<Shot>,
}

/// The flight from where a shot is seen, along the radius, up and along the turn
fn flight() -> &'static [[f32; 3]] {
    static WAY: std::sync::OnceLock<Vec<[f32; 3]>> = std::sync::OnceLock::new();
    WAY.get_or_init(|| {
        let (mut phase, mut k) = (0u8, 0u32);
        let (mut at, mut v) = ([0.0f32; 3], VELOCITY);
        let mut out = vec![at];
        for _ in 0..AGES {
            at = core::array::from_fn(|i| at[i] + v[i]);
            out.push(at);
            let done = if phase == 0 {
                k + 1 >= STRAIGHT
            } else {
                let (next, done) = crate::shot::step_velocity(phase, k, v);
                v = next;
                done
            };
            if done {
                phase = (phase + 1).min(2);
                k = 0;
            } else {
                k += 1;
            }
        }
        out
    })
}

impl Shots {
    /// Every shot of the Fish Sticks in their Attack that flies in the next `horizon` frames, those in the air now with them
    pub fn of<'a>(foes: impl Iterator<Item = &'a Foe>, horizon: i32) -> Self {
        let mut shots = Self::default();
        for s in foes.filter(|s| {
            s.raw.kind == KIND_PILLAR
                && s.raw.behaviour_state == ATTACK
                && s.raw.state_time.is_finite()
                && finite(s.pos)
        }) {
            let now = s.raw.state_time.round() as i32;
            let hp = s.raw.hp.iter().chain(&s.raw.hp_past);
            shots.volley(
                s.key(),
                s.pos,
                now,
                horizon,
                MOST,
                hp.zip(s.raw.weak)
                    .map(|(&h, q)| (h > 0 && finite(q)).then_some(q)),
            );
        }
        shots
    }

    fn volley(
        &mut self,
        key: (u16, u16),
        axis: [f32; 3],
        now: i32,
        horizon: i32,
        limit: usize,
        fish: impl Iterator<Item = Option<[f32; 3]>>,
    ) {
        for (i, point) in fish.enumerate() {
            let Some(p) = point else { continue };
            let (x, z) = (p[0] - axis[0], p[2] - axis[2]);
            let (r, a) = (x.hyp(z), z.atan2(x));
            let first = FIRST + FISH_APART * i as i32;
            let k = ((now - AGES as i32 - first) as f32 / SPAN as f32)
                .ceil()
                .max(0.0) as i32;
            let mut tau = first + k * SPAN;
            while tau < now + horizon && self.shots.len() < limit {
                let seen = tau + 1;
                let (sin, cos) = (a + turned(now.max(0), seen).to_radians()).sin_cos();
                self.shots.push(Shot {
                    seen: seen - now,
                    key,
                    at: [
                        axis[0] + cos * (r + FROM[0]) - sin * FROM[2],
                        p[1] + FROM[1],
                        axis[2] + sin * (r + FROM[0]) + cos * FROM[2],
                    ],
                    out: [cos, sin],
                });
                tau += SPAN;
            }
        }
    }

    /// Paint has no per-hit bitset. Forecast the full run, including a Stick that
    /// has yet to land, once for all the plans starting here.
    pub(crate) fn paint(
        key: (u16, u16),
        fish: &crate::fishlaw::Fish,
        horizon: i32,
        nav: &crate::nav::Nav,
    ) -> Vec<Landing> {
        let now = fish.st.round() as i32;
        let mut shots = Self::default();
        let points = fish.hp.iter().enumerate().map(|(i, hp)| {
            (*hp > 0).then(|| crate::fishlaw::circle_point(fish.axis, fish.angle[i]))
        });
        shots.volley(key, fish.axis, now, horizon, usize::MAX, points);
        let mut out = shots.landings(&|p, q| crate::shot::stage_meets(&nav.grid, p, q), nav.water);
        out.extend(
            shots
                .shots
                .iter()
                .filter_map(|s| s.splash(fish.axis, now + s.seen - 1, nav)),
        );
        out.retain(|l| {
            !l.wet
                && l.t > 0
                && l.t <= horizon
                && nav.grid.takes_ink(l.at[0], l.at[1], l.at[2], nav.water)
        });
        out
    }

    pub fn is_empty(&self) -> bool {
        self.shots.is_empty()
    }

    /// Bits to mark spent in [`Self::hits`] when this Fish Stick dies. A shot first seen at t
    /// has already left the fish on the previous update and finishes its flight.
    pub(crate) fn cancelled_by(&self, key: (u16, u16), t: i32) -> u64 {
        self.shots
            .iter()
            .enumerate()
            .filter(|(_, s)| s.key == key && s.seen > t)
            .fold(0, |mask, (i, _)| mask | (1 << i))
    }

    /// Where a shot is at a look's frame, none before it is seen or past its flight
    fn at(s: &Shot, t: i32) -> Option<[f32; 3]> {
        let w = *flight().get(usize::try_from(t - s.seen).ok()?)?;
        Some([
            s.at[0] + s.out[0] * w[0] - s.out[1] * w[2],
            s.at[1] + w[1],
            s.at[2] + s.out[1] * w[0] + s.out[0] * w[2],
        ])
    }

    /// Where each shot meets the stage and the paint it lays, `meets` the share along an update's
    /// step from one place to the next at which a shot meets the stage, if it does (the look's own
    /// shots' test, [`crate::shot::stage_meets`]): there, its stamp's height that of the contact;
    /// or where it goes under `water` first, wet; launched an update before it is first seen
    pub fn landings(
        &self,
        meets: &dyn Fn([f32; 3], [f32; 3]) -> Option<f32>,
        water: f32,
    ) -> Vec<Landing> {
        let mut out = Vec::new();
        for s in &self.shots {
            let launch = s.launch();
            let mut before = s.at;
            for k in 1..=AGES as i32 {
                let Some(p) = Self::at(s, s.seen + k) else {
                    break;
                };
                let wet = (p[1] < water).then(|| (before[1] - water) / (before[1] - p[1]));
                let met = meets(before, p);
                if let Some(share) = match (met, wet) {
                    (Some(a), Some(b)) => Some(a.min(b)),
                    (a, b) => a.or(b),
                } {
                    let (dx, dz) = (p[0] - before[0], p[2] - before[2]);
                    let n = dx.hypot(dz);
                    let way = if n > 0.0 { [dx / n, dz / n] } else { s.out };
                    let at = core::array::from_fn(|i| before[i] + (p[i] - before[i]) * share);
                    let mut l = Landing::new(s.seen + k, launch, at, way);
                    l.source = Some((s.key, s.seen - 1));
                    l.wet = wet.is_some_and(|w| met.is_none_or(|m| w < m));
                    out.push(l);
                    break;
                }
                before = p;
            }
        }
        out
    }

    /// The shots that hit feet that stay at `q` in the frames after `from` to `to`, but those of `hit`, which takes them; `clear` whether nothing of the stage
    /// is at a place
    pub fn hits(
        &self,
        from: i32,
        to: i32,
        q: [f32; 3],
        hit: &mut u64,
        clear: &dyn Fn([f32; 3]) -> bool,
    ) -> u32 {
        let mut n = 0;
        for (i, s) in self.shots.iter().enumerate() {
            let bit = 1u64 << (i % MOST);
            if *hit & bit != 0 {
                continue;
            }
            // No shot goes further from where it is seen than this, in XZ
            let d = (s.at[0] - q[0]).hyp(s.at[2] - q[2]);
            if d > 14.0 {
                continue;
            }
            for t in from + 1..=to {
                let Some(p) = Self::at(s, t) else { continue };
                let up = p[1] - q[1];
                let dy = up - up.clamp(BODY[0], BODY[1]);
                let d = (p[0] - q[0]).hyp(p[2] - q[2]).hyp(dy);
                if d < REACH {
                    *hit |= bit;
                    n += 1;
                    break;
                }
                // Into the stage: no more of it
                if up < 4.0 && !clear(p) {
                    *hit |= bit;
                    break;
                }
            }
        }
        n
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_fish_sticks_shot_flies_out_round_and_down_where_the_rows_had_it() {
        let w = flight();
        // Straight for nine updates, then down: 16 under it 43 to 45 updates on, as the rows' ends
        assert!((w[9][1] - 9.0 * VELOCITY[1]).abs() < 1e-4);
        let land = w.iter().position(|p| p[1] < -11.5).expect("down");
        assert!((36..=44).contains(&land), "{land}");
        // Along the turn, and in past its fish's radius
        assert!(w[land][2] > 3.0 && w[land][0] < -2.0, "{:?}", w[land]);
        assert_eq!(turned(90, 100), 30.0);
        assert_eq!(turned(100, 90), -30.0);
    }

    #[test]
    fn killing_a_stick_cancels_only_its_unfired_shots() {
        use crate::world::Tracker;
        use crate::world::testing::{player, row, salmonid};

        let mut stick = salmonid(KIND_PILLAR, [0.0, 15.5, 0.0], 320);
        stick.behaviour_state = ATTACK;
        stick.weak[0] = [2.0, 28.0, 0.0];
        let mut other = stick;
        other.record += 1;
        let w = Tracker::default()
            .see(&row(1, player([5.0, 15.5, 0.0]), vec![stick, other]))
            .unwrap();
        let shots = Shots::of(w.foes.iter(), FIRST + SPAN + 1);
        assert_eq!(shots.shots.len(), 4);
        let key = w.foes[0].key();
        assert_eq!(shots.cancelled_by(key, FIRST), 0b0011);
        let mut hit = shots.cancelled_by(key, FIRST + 1);
        assert_eq!(hit, 0b0010);
        let [x, y, z] = shots.shots[0].at;
        assert_eq!(
            shots.hits(FIRST, FIRST + 1, [x, y - 0.5, z], &mut hit, &|_| true),
            2
        );
        let [x, y, z] = shots.shots[1].at;
        let t = FIRST + SPAN;
        assert_eq!(
            shots.hits(t, t + 1, [x, y - 0.5, z], &mut hit, &|_| true),
            1
        );
    }
}
