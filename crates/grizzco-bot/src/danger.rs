//! What is about to hit where, and what is coming: a forecast of the next seconds. Mostly read, not
//! guessed: a row holds each attack's state and landing point.
//!
//! Two kinds of thing. A [`Zone`] is a place that will be hit at a known time. A [`Chaser`] comes for
//! the player: whatever way the player goes, it cannot be further along than its speed lets it, so a
//! place reached at frame `t` is safe from it while `distance - speed * t > reach`. That test is exact
//! for a pursuer and needs no guess of where it will turn. Paths and plans ask both through
//! [`Forecast::risk`], in frames of cost; speeds and reaches measured in play.

use crate::geom::Hyp;
use crate::geom::{dist, finite, flat, unit2};
use crate::world::{
    Foe, KIND_CHUM, KIND_COHOCK, KIND_EEL, KIND_FLIPPER, KIND_LID, KIND_MAWS, KIND_PILLAR,
    KIND_SCRAPPER, KIND_SMALLFRY, KIND_STINGER, World, is_lesser,
};
use gameplay_data::state::{
    ATTACK_BOMB, ATTACK_EEL_POINT, ATTACK_MISSILE, ATTACK_RAIN_BOMB, ATTACK_RAIN_CLOUD,
    ATTACK_SHOCKWAVE, ATTACK_SHOT, Attack,
};

/// A Flipper-Flopper's ring, around its `aim`
pub const FLIPPER_RING: f32 = 6.0;
/// How far from its `aim` the strike splats: every strike seen within 5.86 of the feet killed and
/// none from 6.26 out, a few between them, so the forecast holds the furthest kill
pub const FLIPPER_STRIKE: f32 = 6.3;
/// Its states
pub const FLIPPER_THROW: u8 = 4;
/// It rises
pub const FLIPPER_JUMP: u8 = 5;
/// Above the ring, about to dive
pub const FLIPPER_DIVE_START: u8 = 6;
/// Falling
pub const FLIPPER_DIVE: u8 = 7;
/// The hit
pub const FLIPPER_ATTACK: u8 = 8;
/// On its side after hitting a painted ring
pub const FLIPPER_DOWN: u8 = 9;

/// A Maws' states about to bite
const MAWS_BITING: [u8; 2] = [5, 6];
/// A Maws comes up where it is when its rise begins and moves no more: its rise lasts this long,
/// and as it ends it takes what is within its reach then, lifting the feet into its mouth, the HP
/// going 32 frames on. A way out has to be made during the rise
pub(crate) const MAWS_RISES: f32 = 61.0;
/// What it takes as its rise ends
pub(crate) const MAWS_RADIUS: f32 = 3.5;
/// A missile's blast reaches 5 from its centre to the contact. The player's own width at the feet
/// comes on top. Eight come 20 frames apart, each landing 71 frames after its place is fixed, a
/// median of 1.3 and at most about 3 off where the player then was and no lead on the feet's way
pub(crate) const MISSILE_RADIUS: f32 = 5.0 + PLAYER_BODIES[0].0;
/// A landing this far off and more took nothing, and nearer than this took more than the least of
/// it
pub const MISSILE_SAFE: f32 = 5.8;
pub const MISSILE_NEAR: f32 = 2.1;
/// Its states and their frames: it comes over after the player, and its place is fixed as it turns
/// down
pub(crate) const MISSILE_APPROACH: u8 = 3;
pub(crate) const MISSILE_CURVE: u8 = 4;
pub(crate) const MISSILE_CHASE_START: u8 = 5;
pub(crate) const MISSILE_CHASE: u8 = 6;
const MISSILE_CURVE_FRAMES: f32 = 25.0;
const MISSILE_CHASE_START_FRAMES: f32 = 26.0;
const MISSILE_CHASE_FRAMES: f32 = 21.0;
/// How far into its coming over the feet count as under fire: 30 frames or so before its place is
/// fixed
const MISSILE_SOON: f32 = 50.0;
/// A Steelhead's bomb: 1800 within 5, 800 within 8, 300 within 10; frames thrown and landed
pub(crate) const BOMB_RADIUS: f32 = 9.5;
const BOMB_THROWN: f32 = 70.0;
pub(crate) const BOMB_LANDED: f32 = 100.0;
/// A Steelhead's bomb followed along its flight ([`Forecast::bombs_by_flight`]): the share of its
/// speed it keeps a frame, the frames from its release to its landing and from its landing to its
/// going off
pub const BOMB_DRAG: f32 = 0.98;
pub const BOMB_FLIGHT: f32 = 80.0;
pub const BOMB_LANDED_FRAMES: f32 = 101.0;
/// A Big Shot's shot where it lands
const SHOT_RADIUS: f32 = 3.0;
/// The cloud's damage volume. Its paint drops have their own reach.
pub(crate) const RAIN_RADIUS: f32 = 8.5;
/// A Slammin' Lid's fall reaches this far. Only the inner 3 kill at full HP.
pub const LID_FALL_RADIUS: f32 = 4.5;
/// Its states as it comes down, and the frames it charges for
const LID_CHARGE: u8 = 8;
const LID_FALL: u8 = 9;
const LID_CHARGE_FRAMES: f32 = 40.0;
/// A Scrapper's body, which the feet do not go through: as near its middle as feet went by it
/// unhurt, stopped and down
pub const SCRAPPER_BODY: f32 = 1.65;
const SCRAPPER_STOPPED_BODY: f32 = 0.8;
/// A Steel Eel's head and body, which hurt and take no damage: 2 and 1 wide. Its head bites what is
/// this near its front, its place 1.5 along its way, and nothing further: no margin, for 1 off it
/// is no harm until it bites
pub const EEL_HEAD_RADIUS: f32 = 1.6;
/// How far ahead of its centre its head is taken to be, along its way
pub const EEL_HEAD_AHEAD: f32 = 1.5;

/// What of the player a Salmonid's reach takes in, in round sizes: a wide part at the feet and a
/// slim one up to the head, each an upright capsule's radius and from where to where over the feet
pub const PLAYER_BODIES: [(f32, f32, f32); 2] = [(0.6, 0.0, 0.8), (0.4, 0.4, 1.2)];

/// How far the player's bodies over feet at `q` are from an upright box, the least of them, less
/// than 0 where one is in it: its origin `o`, its flat facing `fwd`, `across` either side of it,
/// from `up 0.0` to `up 0.1` over the origin and from `along 0.0` to `along 0.1` ahead of it
pub fn box_gap(
    q: [f32; 3],
    o: [f32; 3],
    fwd: [f32; 2],
    across: f32,
    up: (f32, f32),
    along: (f32, f32),
) -> f32 {
    let (dx, dz) = (q[0] - o[0], q[2] - o[2]);
    let a = dx * fwd[0] + dz * fwd[1];
    let side = -dx * fwd[1] + dz * fwd[0];
    let ex = (side.abs() - across).max(0.0);
    let ez = (along.0 - a).max(a - along.1).max(0.0);
    let flat = ex.hyp(ez);
    PLAYER_BODIES
        .iter()
        .map(|(r, from, to)| {
            let ey = (o[1] + up.0 - (q[1] + to))
                .max(q[1] + from - (o[1] + up.1))
                .max(0.0);
            flat.hyp(ey) - r
        })
        .fold(f32::INFINITY, f32::min)
}

/// A Steel Eel's head as a box standing on its place and ahead of it, in round sizes: half its width,
/// height and length
pub const EEL_HEAD_HALF: [f32; 3] = [1.0, 1.8, 1.0];
/// The same of each piece of its body, which is half as wide
pub const EEL_BODY_HALF: [f32; 3] = [0.5, 1.8, 1.0];

/// Whether the Eel's head is within reach. Only distances up to the reach matter here.
pub(crate) fn head_touches(q: [f32; 3], m: &[f32; 12], reach: f32) -> bool {
    let half = EEL_HEAD_HALF;
    gap_up_to(q, m, ([0.0, half[1], half[2]], half), reach) <= reach
}

fn gap_up_to(q: [f32; 3], m: &[f32; 12], (centre, half): ([f32; 3], [f32; 3]), reach: f32) -> f32 {
    let local = |p: [f32; 3]| -> [f32; 3] {
        let d = [p[0] - m[3], p[1] - m[7], p[2] - m[11]];
        core::array::from_fn(|j| m[j] * d[0] + m[4 + j] * d[1] + m[8 + j] * d[2] - centre[j])
    };
    PLAYER_BODIES
        .iter()
        .map(|(r, from, to)| {
            let (a, b) = (
                local([q[0], q[1] + from, q[2]]),
                local([q[0], q[1] + to, q[2]]),
            );
            // Along the capsule the nearest place on each axis is at one of its ends: past the
            // reach there, it is past it all along
            if reach.is_finite()
                && (0..3).any(|i| {
                    let end = a[i] + (b[i] - a[i]);
                    let gap = if end.is_finite() && a[i] * end > 0.0 {
                        a[i].abs().min(end.abs()) - half[i]
                    } else {
                        return false;
                    };
                    gap > 0.0 && (gap * gap).sqrt() - r > reach
                })
            {
                return f32::INFINITY;
            }
            let at = |t: f32| -> f32 {
                (0..3)
                    .map(|i| {
                        ((a[i] + (b[i] - a[i]) * t).abs() - half[i])
                            .max(0.0)
                            .powi(2)
                    })
                    .sum::<f32>()
                    .sqrt()
            };
            let (mut lo, mut hi) = (0f32, 1f32);
            for _ in 0..24 {
                let (l, h) = (lo + (hi - lo) / 3.0, hi - (hi - lo) / 3.0);
                if at(l) <= at(h) {
                    hi = h;
                } else {
                    lo = l;
                }
            }
            at(0.5 * (lo + hi)).min(at(0.0)).min(at(1.0)) - r
        })
        .fold(f32::INFINITY, f32::min)
}

/// How far the player's bodies over feet at `q` are from a Steel Eel's head, less than 0 in it
pub fn eel_head_gap(actor: [f32; 3], fwd: [f32; 2], q: [f32; 3]) -> f32 {
    let [wide, high, long] = EEL_HEAD_HALF;
    box_gap(q, actor, fwd, wide, (0.0, 2.0 * high), (0.0, 2.0 * long))
}

/// How far the player's bodies over feet at `q` are from a sphere, the least of them, less than 0 where one is in it
pub fn sphere_gap(q: [f32; 3], centre: [f32; 3], radius: f32) -> f32 {
    PLAYER_BODIES
        .iter()
        .map(|(r, from, to)| {
            let y = centre[1].clamp(q[1] + from, q[1] + to);
            flat(q, centre).hyp(centre[1] - y) - r - radius
        })
        .fold(f32::INFINITY, f32::min)
}

/// The frame of a Steel Eel's head at `actor` facing `fwd` (flat): its columns right, up and forward, then its place
pub fn eel_head_frame(actor: [f32; 3], fwd: [f32; 2]) -> [f32; 12] {
    [
        fwd[1], 0.0, fwd[0], actor[0], 0.0, 1.0, 0.0, actor[1], -fwd[0], 0.0, fwd[1], actor[2],
    ]
}

/// The pieces of a Steel Eel's body behind its head
pub const EEL_BODIES: usize = 13;

/// How high over the ground the middle of a Steel Eel's body's piece `i` is: it arches, highest
/// some way behind the head and lowest at the tail
pub fn eel_body_up(i: usize) -> f32 {
    let from_top = i as f32 - 5.0;
    2.3 - 0.018 * from_top * from_top
}

/// How far the player's bodies over feet at `q` are from a Steel Eel's body's box `i`, less than 0
/// in it, and infinite where it has no facing
pub fn eel_body_gap(i: usize, at: [f32; 3], ahead: [f32; 3], q: [f32; 3]) -> f32 {
    let fwd = [ahead[0] - at[0], ahead[2] - at[2]];
    let n = fwd[0].hyp(fwd[1]);
    if n < 1e-4 || i >= EEL_BODIES {
        return f32::INFINITY;
    }
    let [wide, high, long] = EEL_BODY_HALF;
    let o = [at[0], at[1] + eel_body_up(i), at[2]];
    box_gap(
        q,
        o,
        [fwd[0] / n, fwd[1] / n],
        wide,
        (-high, high),
        (0.0, 2.0 * long),
    )
}
/// A Steel Eel killed at its driver is in this state till it is gone, and its head goes on along
/// its way meanwhile, slowing, and bites what it comes to: frames it goes on for, and its speed
/// over each tenth of them, units a frame
pub(crate) const EEL_DYING: u8 = 1;
const EEL_DYING_FRAMES: f32 = 73.0;
const EEL_DYING_SPEED: [f32; 7] = [0.111, 0.119, 0.098, 0.077, 0.056, 0.036, 0.020];
/// The frames apart its head's places are put down as zones
const EEL_DYING_STEP: f32 = 6.0;

/// How far a dying Eel's head has gone along its way so many frames into its dying
pub fn eel_slid(t: f32) -> f32 {
    let tenth = EEL_DYING_FRAMES / EEL_DYING_SPEED.len() as f32;
    let mut gone = 0.0;
    for (k, v) in EEL_DYING_SPEED.iter().enumerate() {
        let from = k as f32 * tenth;
        gone += v * (t.min(from + tenth) - from).max(0.0);
    }
    gone
}

/// A dying Eel's head ([`EEL_DYING`]) where it will be, as zones at their frames from now till it is gone
pub fn eel_dying(s: &Foe) -> impl Iterator<Item = Zone> + '_ {
    let since = if s.raw.behaviour_state == EEL_DYING && s.raw.state_time.is_finite() {
        s.raw.state_time
    } else {
        EEL_DYING_FRAMES
    };
    let way = unit2([s.raw.forward[0], s.raw.forward[2]]);
    let left = (EEL_DYING_FRAMES - since).max(0.0);
    (0..)
        .map(|k| k as f32 * EEL_DYING_STEP)
        .take_while(move |t| *t < left && finite(s.pos))
        .map(move |t| {
            let along = EEL_HEAD_AHEAD + eel_slid(since + t) - eel_slid(since);
            Zone {
                centre: [
                    s.pos[0] + way[0] * along,
                    s.pos[1],
                    s.pos[2] + way[1] * along,
                ],
                radius: EEL_HEAD_RADIUS,
                frames: t,
                name: "eel",
                hard: true,
            }
        })
}

/// Its body hurts on touch, over less than its old 2.2. The last of it round the driver, at the
/// tail, hurts nothing: no zone within this of the driver
pub const EEL_BODY_RADIUS: f32 = 1.0;
const EEL_TAIL_SAFE: f32 = 2.5;
/// Its head's speed along the track
pub const EEL_SPEED: f32 = 0.086;
/// Frames into its chase that a Steel Eel's tail stays where it rose: its body comes out of the
/// ground after its head that long, and only then does the tail follow
pub const EEL_TAIL_STILL: f32 = 258.0;
/// An Eel's states of its chase and its rise
pub(crate) const EEL_CHASE: u8 = 4;
pub(crate) const EEL_RISING: u8 = 0;

/// Frames before an Eel's tail moves at all: its body still coming out where it rose ([`EEL_TAIL_STILL`])
pub fn eel_tail_still(s: &Foe) -> f32 {
    match s.raw.behaviour_state {
        EEL_CHASE if s.raw.state_time.is_finite() => (EEL_TAIL_STILL - s.raw.state_time).max(0.0),
        EEL_RISING => EEL_TAIL_STILL,
        _ => 0.0,
    }
}

/// How long a Steel Eel's body is, along its points from its head's front, as its first chase
/// begins, and how much longer than its head's way since then it may be while it is still coming
/// out of the ground
const EEL_RISE_BODY: f32 = 1.5;
const EEL_RISE_SPARE: f32 = 3.0;

/// Whether a Steel Eel's body is still coming out where it rose: no longer, along its points
/// ([`EelNow::stretched`]), than its first chase has it by now; its rise as at
/// its chase's start
pub fn eel_tail_rising(s: &Foe, stretched: f32) -> bool {
    let chased = match s.raw.behaviour_state {
        EEL_CHASE if s.raw.state_time.is_finite() => s.raw.state_time.max(0.0),
        _ => 0.0,
    };
    stretched <= EEL_RISE_BODY + EEL_SPEED * chased + EEL_RISE_SPARE
}

/// They were a quarter of all the HP lost
pub(crate) fn head_bites(off: f32) -> f32 {
    const AT: [(f32, f32); 8] = [
        (2.5, 0.31),
        (3.5, 0.26),
        (4.5, 0.104),
        (5.5, 0.048),
        (6.5, 0.025),
        (7.5, 0.016),
        (9.0, 0.003),
        (10.0, 0.0),
    ];
    if off >= AT[7].0 {
        return 0.0;
    }
    let k = AT.iter().position(|a| off <= a.0).unwrap_or(7).max(1);
    let ((x0, y0), (x1, y1)) = (AT[k - 1], AT[k]);
    0.5 * (y0 + (y1 - y0) * ((off - x0) / (x1 - x0)).clamp(0.0, 1.0))
}

const CHUM_SPEED: f32 = 0.077;
const COHOCK_SPEED: f32 = 0.059;
const SMALLFRY_SPEED: f32 = 0.097;
const SCRAPPER_SPEED: f32 = 0.125;
/// Flat distance at which each starts to bite
pub(crate) const CHUM_REACH: f32 = 2.1;
const COHOCK_REACH: f32 = 4.6;
const SMALLFRY_REACH: f32 = 1.8;
/// A running Scrapper's hits of 300, as far from its middle as they came
const SCRAPPER_REACH: f32 = 1.6;
/// How near a running Scrapper can come before the shot that stops it has to be on its way: its
/// reach, and what it runs in the frames to a stop and the gun's on it (`tactics::SCRAPPER_GUN_UP`,
/// 12)
pub const SCRAPPER_STOP_AT: f32 = SCRAPPER_REACH + SCRAPPER_SPEED * (2.0 + 12.0);
/// How high over its tail's ground an Eel's driver is taken to be when it is not read
const DRIVER_UP: f32 = 1.5;
/// The name of a stopped or downed Scrapper's body: in the way, no harm
pub const SCRAPPER_STANDING: &str = "scrapper_body";
/// The name of a Maws's rise, from its rise: its swallow round where it comes up
pub const MAWS_ZONE: &str = "maws";
/// A downed Scrapper's front, which hits for 300 what stands ahead of it, on its level, and again
/// while it stays. Its sides and back are safe: the way round to the rear goes beside it
pub const SCRAPPER_DOWN_FRONT: &str = "scrapper_front_down";
pub const SCRAPPER_FRONT_AHEAD: f32 = 0.8;
pub const SCRAPPER_FRONT_REACH: f32 = 2.1;
pub const SCRAPPER_FRONT_EVERY: f32 = 45.0;
/// Frames in it before its first hit: the median of 13 first hits (1 to 34)
pub const SCRAPPER_FRONT_FIRST: f32 = 9.0;
/// How far over or under its level the front hits
pub const SCRAPPER_FRONT_HIGH: f32 = 1.5;
/// Frames from the start of a bite to its hit: Chum, Smallfry; a Cohock takes 58, reckoned from its
/// longer reach
const BITE_WINDUP: [f32; 3] = [16.0, 15.0, 30.0];
/// A Cohock's bite begun: its hit this many frames into its attack state
const COHOCK_ATTACK_HITS: f32 = 44.0;
/// A lesser Salmonid's bite's state
pub(crate) const LESSER_ATTACK: u8 = 5;
/// A Chum going up at what stands over it, and how fast, and from how far under the feet it bites
pub const LESSER_LEAP: u8 = 6;
const LEAP_SPEED: f32 = 0.16;
const LEAP_REACH: f32 = 2.2;
/// Zones are reckoned with this far ahead of their time in paths, frames
const ZONE_EARLY: f32 = 30.0;
/// How far from a Fish Stick its rain falls
pub const PILLAR_RAIN: f32 = 6.5;
/// What a hard zone's middle costs a path more than its rim, frames
const ZONE_DEEP: f32 = 120.0;
/// What a step inside a hard zone costs a path from this many frames before it lands, frames: the
/// hit
const ZONE_HITS_FROM: f32 = 10.0;
const ZONE_HIT: f32 = 400.0;
/// Chasers are believed this far ahead, frames: beyond it they will have gone elsewhere
const CHASER_HORIZON: f32 = 90.0;
/// Frames the gun takes onto a lesser met on a way before its first damage, the trigger not down
/// yet
const MEET_TURN: f32 = 40.0;
/// The Eel's head likewise
const EEL_HORIZON: f32 = 150.0;

/// A round place about to be hit
#[derive(Clone, Copy, Debug)]
pub struct Zone {
    /// Its centre on the ground, world `[x, y, z]`
    pub centre: [f32; 3],
    /// Its radius
    pub radius: f32,
    /// Game frames until the hit, at the soonest
    pub frames: f32,
    /// What it is
    pub name: &'static str,
    /// To be left at once when about to hit; if not it only weighs on paths
    pub hard: bool,
}

/// What a Fish Stick coming down on a place hits.
pub(crate) fn drill(centre: [f32; 3], frames: f32) -> Zone {
    Zone {
        centre,
        radius: 1.5 + PLAYER_BODIES[0].0,
        frames,
        name: "drill",
        hard: true,
    }
}

impl Zone {
    /// Whether a place is inside, with a margin
    pub fn holds(&self, p: [f32; 3], margin: f32) -> bool {
        if self.name == "drill" {
            return finite(p) && sphere_gap(p, self.centre, 1.5) <= margin;
        }
        flat(self.centre, p) < self.radius + margin
    }
}

/// What comes for the player
#[derive(Clone, Copy, Debug)]
pub struct Chaser {
    /// Its place
    pub pos: [f32; 3],
    /// Units a frame
    pub speed: f32,
    /// How near it must be to hit
    pub reach: f32,
    /// Its kind
    pub kind: u8,
    /// Frames until it could hit the player standing here
    pub t_bite: f32,
    /// Its record and activation
    pub key: (u16, u16),
    /// Frames the gun takes to kill it, onto it and its shots at its HP: what meeting it on a way costs (none for a Scrapper, which shots do
    /// not kill)
    pub kill: Option<f32>,
}

/// What is after a teammate counts for this player from this near, and from where this player is
/// this share of the way to the teammate: a Salmonid's target changes as it goes
const AFTER_MATE_NEAR: f32 = 5.0;
const AFTER_MATE_NEARER: f32 = 0.5;

/// A Steel Eel: its head side first, and where its driver is
#[derive(Clone, Debug)]
pub struct EelNow {
    /// Its body's points, the head side first, on the ground
    pub points: Vec<[f32; 3]>,
    /// The centre of its driver's hit sphere
    pub driver: Option<[f32; 3]>,
    /// Its driver's HP
    pub hp: i32,
    /// Frames before its tail moves at all ([`eel_tail_still`])
    pub still: f32,
}

impl EelNow {
    /// Its head
    pub fn head(&self) -> [f32; 3] {
        self.points[0]
    }

    /// Its tail's last point
    pub fn tail(&self) -> [f32; 3] {
        self.points[self.points.len() - 1]
    }

    /// How far a place is from the part of its body that hurts, over the ground: its segments behind the head, but for the last of it
    /// round the driver, which hurts nothing ([`EEL_TAIL_SAFE`]); what it passes over next is where its body is now, for it follows its own track
    pub fn body_off(&self, q: [f32; 3]) -> f32 {
        let hurts = |b: &[f32; 3]| self.driver.is_none_or(|d| flat(*b, d) >= EEL_TAIL_SAFE);
        self.points
            .windows(2)
            .skip(1)
            .filter(|w| hurts(&w[0]) || hurts(&w[1]))
            .map(|w| crate::schedule::off_segment(q, w[0], w[1]))
            .fold(f32::INFINITY, f32::min)
    }

    /// How far its tail is from its head along its body
    pub fn stretched(&self) -> f32 {
        self.points.windows(2).map(|w| flat(w[0], w[1])).sum()
    }

    /// Where its tail will be in some frames with its head going on after feet at a place: along
    /// its body ahead of it, then on along its head's way from where it is now toward there, on its
    /// head's level, and no further than there. Its body follows its head's own track, and its head
    /// goes after the feet
    pub fn tail_toward(&self, frames: f32, feet: [f32; 3]) -> [f32; 3] {
        let along: f32 = self.points.windows(2).map(|w| flat(w[0], w[1])).sum();
        let left = (frames - self.still).max(0.0) * EEL_SPEED - along;
        if left <= 0.0 {
            return self.tail_in(frames);
        }
        let head = self.head();
        let to = flat(head, feet);
        if to < 0.01 {
            return head;
        }
        let share = (left / to).min(1.0);
        [
            head[0] + (feet[0] - head[0]) * share,
            head[1],
            head[2] + (feet[2] - head[2]) * share,
        ]
    }

    /// Where its tail will be in some frames: on toward a place past its head ([`Self::tail_toward`]), or with none along its body alone
    /// ([`Self::tail_in`])
    pub fn tail_at(&self, frames: f32, toward: Option<[f32; 3]>) -> [f32; 3] {
        toward.map_or_else(|| self.tail_in(frames), |to| self.tail_toward(frames, to))
    }

    /// Where the ground under its driver will be in some frames: the driver rides behind its tail's
    /// last point, and goes on along the same track, so first from where it is to that point and
    /// then on as the tail does ([`Self::tail_at`]) as much later
    pub fn under_driver(&self, frames: f32, toward: Option<[f32; 3]>) -> [f32; 3] {
        let tail = self.tail();
        let Some(d) = self.driver else {
            return self.tail_at(frames, toward);
        };
        let to_tail = flat(d, tail);
        let moved = (frames - self.still).max(0.0) * EEL_SPEED;
        if moved < to_tail {
            let s = moved / to_tail;
            return [
                d[0] + (tail[0] - d[0]) * s,
                tail[1],
                d[2] + (tail[2] - d[2]) * s,
            ];
        }
        self.tail_at(frames - to_tail / EEL_SPEED, toward)
    }

    /// Whether a shot from feet at a place gets to its driver where its tail is: the driver as high over the ground as it rides now, the reach
    /// by the shot's flight for that height
    pub fn driver_in_reach(&self, feet: [f32; 3], tail: [f32; 3]) -> bool {
        let at = self.driver_over(tail);
        flat(feet, tail) <= crate::gun::reach_over(at[1] - (feet[1] + crate::gun::MUZZLE_UP))
    }

    /// Where its driver is with its tail at a place: as high over the ground as it rides now
    pub fn driver_over(&self, tail: [f32; 3]) -> [f32; 3] {
        let up = self
            .driver
            .map_or(DRIVER_UP, |d| (d[1] - self.tail()[1]).max(0.0));
        [tail[0], tail[1] + up, tail[2]]
    }

    /// Where its tail will be in some frames, along the body ahead of it, up to where the head is now, once it moves at all
    pub fn tail_in(&self, frames: f32) -> [f32; 3] {
        let mut left = (frames - self.still).max(0.0) * EEL_SPEED;
        let mut at = self.tail();
        for w in self.points.windows(2).rev() {
            let d = flat(w[0], w[1]);
            if left <= d {
                let t = left / d.max(0.01);
                return core::array::from_fn(|i| w[1][i] + (w[0][i] - w[1][i]) * t);
            }
            left -= d;
            at = w[0];
        }
        at
    }

    /// Its body in some frames with nothing known of its head's way: its points from the head to where its tail will be
    /// ([`Self::tail_in`]), for what its tail has gone past is none of it then
    pub fn body_in(&self, frames: f32) -> Vec<[f32; 3]> {
        let mut left = (frames - self.still).max(0.0) * EEL_SPEED;
        let mut n = self.points.len();
        while n >= 2 {
            let d = flat(self.points[n - 2], self.points[n - 1]);
            if left < d {
                let (a, b) = (self.points[n - 1], self.points[n - 2]);
                let s = left / d.max(0.01);
                let mut out = self.points[..n].to_vec();
                out[n - 1] = core::array::from_fn(|i| a[i] + (b[i] - a[i]) * s);
                return out;
            }
            left -= d;
            n -= 1;
        }
        self.points[..1].to_vec()
    }

    /// Whether the body stands in a shot's way from feet at a place to a point, but for what is
    /// right by where it ends: the line over the ground crosses it and at that place is no higher
    /// than it stands.
    pub fn blocks(&self, from: [f32; 3], to: [f32; 3]) -> bool {
        body_blocks(&self.points, from, to)
    }
}

/// Whether a body at these points stands in a shot's way from feet at a place to a point, as [`EelNow::blocks`] has it: the body
/// where a look has it at a frame of its own, its points on its head's trail, where the start's points its tail has left behind are
/// none of it
pub fn body_blocks(points: &[[f32; 3]], from: [f32; 3], to: [f32; 3]) -> bool {
    // The straight line from the muzzle to the driver's centre, its height [`DRIVER_UP`] over `to`,
    // meets one of the Eel's boxes ([`crate::shot::eel_solids`]); the tail's last points are boxes
    // too
    let muzzle = [from[0], from[1] + crate::gun::MUZZLE_UP, from[2]];
    let centre = [to[0], to[1] + DRIVER_UP, to[2]];
    crate::shot::eel_solids(points)
        .iter()
        .any(|s| crate::shot::meets_solid(muzzle, centre, s).is_some())
}

/// The forecast of one present
#[derive(Clone, Debug, Default)]
pub struct Forecast {
    /// Places about to be hit
    pub zones: Vec<Zone>,
    /// Dives and slams still to come, by zone index. Two bosses may have the same landing place.
    pub(crate) zone_sources: Vec<(usize, (u16, u16))>,
    /// What comes for the player
    pub chasers: Vec<Chaser>,
    /// What is after a teammate on their feet, well off from this player: there to be shot, nothing to run from
    pub after_mate: Vec<Chaser>,
    /// The Steel Eel, if one is out
    pub eel: Option<EelNow>,
    /// A Flyfish's missile has its place fixed, or is about to: what is fixed then is where the feet are
    pub salvo: bool,
    /// Lesser Salmonids well above or below the feet, who cannot bite them there and would on the ground they drop to
    pub out_of_height: Vec<Chaser>,
}

/// Windup and raw HP.
pub fn bite_of(kind: u8) -> (f32, f32) {
    match kind {
        KIND_CHUM => (BITE_WINDUP[0], 400.0),
        KIND_SMALLFRY => (BITE_WINDUP[1], 250.0),
        KIND_COHOCK => (
            crate::rollout::LesserBite::of(KIND_COHOCK).map_or(BITE_WINDUP[2], |b| b.right.0.0),
            500.0,
        ),
        _ => (0.0, 300.0),
    }
}

/// Frames until a missile with its place fixed lands, from its state: a straight line from where it
/// is says 46 and 87 of the same one
pub(crate) fn missile_lands_in(state: u8, t: f32) -> f32 {
    match state {
        MISSILE_CURVE => {
            (MISSILE_CURVE_FRAMES - t).max(0.0) + MISSILE_CHASE_START_FRAMES + MISSILE_CHASE_FRAMES
        }
        MISSILE_CHASE_START => (MISSILE_CHASE_START_FRAMES - t).max(0.0) + MISSILE_CHASE_FRAMES,
        _ => (MISSILE_CHASE_FRAMES - t).max(0.0),
    }
}

pub(crate) fn chaser_of(s: &Foe, me: [f32; 3]) -> Option<Chaser> {
    if s.raw.kind == KIND_COHOCK {
        return cohock_chaser(s, me);
    }
    let (speed, reach, windup) = match s.raw.kind {
        KIND_CHUM => (CHUM_SPEED, CHUM_REACH, BITE_WINDUP[0]),
        KIND_SMALLFRY => (SMALLFRY_SPEED, SMALLFRY_REACH, BITE_WINDUP[1]),
        KIND_COHOCK => (COHOCK_SPEED, COHOCK_REACH, BITE_WINDUP[2]),
        KIND_SCRAPPER if matches!(s.raw.behaviour_state, 4 | 5) => {
            (SCRAPPER_SPEED, SCRAPPER_REACH, 0.0)
        }
        _ => return None,
    };
    let leaping = s.raw.kind == KIND_CHUM && s.raw.behaviour_state == LESSER_LEAP;
    let distance = flat(s.pos, me);
    let mut t_bite = (distance - reach).max(0.0) / speed + windup;
    if leaping {
        t_bite = ((me[1] - s.pos[1] - LEAP_REACH).max(0.0) / LEAP_SPEED).min(t_bite);
    }
    if is_lesser(s.raw.kind) && s.raw.behaviour_state == LESSER_ATTACK {
        let hits = if s.raw.kind == KIND_COHOCK {
            COHOCK_ATTACK_HITS
        } else {
            windup
        };
        t_bite = (hits - s.raw.state_time.max(0.0)).max(0.0);
    }
    Some(Chaser {
        pos: s.pos,
        speed,
        reach,
        kind: s.raw.kind,
        t_bite,
        key: (s.raw.record, s.raw.activation),
        kill: is_lesser(s.raw.kind).then(|| {
            MEET_TURN
                + (s.hp.max(1) as f32 / crate::gun::shot_damage().max(1.0)).ceil()
                    * crate::gun::shot_frames()
        }),
    })
}

/// A Cohock's walk, as a look has it
fn cohock_chaser(s: &Foe, me: [f32; 3]) -> Option<Chaser> {
    let b = crate::rollout::LesserBite::of(KIND_COHOCK)?;
    let fwd = crate::geom::unit2([s.raw.forward[0], s.raw.forward[2]]);
    let left = crate::rollout::on_its_left(fwd, s.pos, me);
    let reach = b.reach_at(me[1] - s.pos[1]).unwrap_or(0.0);
    let attack = (s.raw.behaviour_state == LESSER_ATTACK).then(|| {
        let t = if s.raw.state_time.is_finite() {
            s.raw.state_time.max(0.0)
        } else {
            0.0
        };
        (t, left)
    });
    Some(Chaser {
        pos: s.pos,
        speed: b.walk,
        reach,
        kind: KIND_COHOCK,
        t_bite: b.strike_in(attack, left, flat(s.pos, me), reach),
        key: (s.raw.record, s.raw.activation),
        kill: Some(
            MEET_TURN
                + (s.hp.max(1) as f32 / crate::gun::shot_damage().max(1.0)).ceil()
                    * crate::gun::shot_frames(),
        ),
    })
}

/// Where a Steelhead's bomb comes down, on the ground under it or in the air, and the frames till
/// it goes off. In the air its ground speed held over [`BOMB_THROWN`]'s frames, or, `by_flight`,
/// its flight slowing over [`BOMB_FLIGHT`]'s ([`Forecast::bombs_by_flight`])
pub(crate) fn bomb_lands(a: &Attack, by_flight: bool) -> ([f32; 3], f32) {
    let t = if a.state_time.is_finite() {
        a.state_time
    } else {
        0.0
    };
    if a.state != 1 {
        return (a.position, (BOMB_LANDED - t).max(0.0));
    }
    if by_flight {
        let left = (BOMB_FLIGHT - t).max(0.0);
        let centre = if finite(a.a) {
            // The ground's part of the velocity, kept to BOMB_DRAG an update: the sum of the steps still to go, a sixtieth of it each
            let goes = BOMB_DRAG * (1.0 - BOMB_DRAG.powf(left)) / ((1.0 - BOMB_DRAG) * 60.0);
            [
                a.position[0] + a.a[0] * goes,
                a.position[1],
                a.position[2] + a.a[2] * goes,
            ]
        } else {
            a.position
        };
        return (centre, left + BOMB_LANDED_FRAMES);
    }
    let frames = (BOMB_THROWN - t).max(0.0) + BOMB_LANDED;
    // In the air, where it comes down: its ground speed holds, to 8% off
    let centre = if finite(a.a) {
        let flying = (BOMB_THROWN - t).max(0.0) / 60.0;
        [
            a.position[0] + a.a[0] * flying,
            a.position[1],
            a.position[2] + a.a[2] * flying,
        ]
    } else {
        a.position
    };
    (centre, frames)
}

impl Forecast {
    /// The Salmonid whose death cancels this zone. Shots already in flight have no such owner.
    pub(crate) fn zone_source(&self, i: usize) -> Option<(u16, u16)> {
        self.zone_sources
            .iter()
            .find_map(|&(index, key)| (index == i).then_some(key))
    }

    /// The forecast from a world
    pub fn new(w: &World) -> Self {
        let mut out = Self::default();
        let me = w.pos();
        for s in &w.foes {
            if !s.alive() {
                if s.raw.kind == KIND_EEL {
                    out.zones.extend(eel_dying(s));
                }
                continue;
            }
            let beh = s.raw.behaviour_state;
            let t = if s.raw.state_time.is_finite() {
                s.raw.state_time
            } else {
                0.0
            };
            if let Some(c) = chaser_of(s, me) {
                // Not a thing to reckon with through a wall of height: what is well above or below
                // can't bite. But for a Chum leaping at what stands over it: 6 units and more up a
                // Fish Stick, at 0.16 a frame
                let leaping = s.raw.kind == KIND_CHUM && beh == LESSER_LEAP;
                let mate = w
                    .mates_up()
                    .find(|m| i16::from(m.slot) == i16::from(s.raw.target));
                if let Some(mate) = mate
                    && is_lesser(s.raw.kind)
                    && flat(s.pos, me) > AFTER_MATE_NEAR
                    && flat(s.pos, me) > flat(s.pos, mate.position) * AFTER_MATE_NEARER
                {
                    out.after_mate.push(c);
                } else if (s.pos[1] - me[1]).abs() > 3.0 && !leaping {
                    out.out_of_height.push(c);
                } else {
                    out.chasers.push(c);
                }
            }
            if s.raw.kind == KIND_FLIPPER {
                let frames = match beh {
                    FLIPPER_THROW => (40.0 - t).max(0.0) + 288.0,
                    FLIPPER_JUMP => (160.0 - t).max(0.0) + 128.0,
                    FLIPPER_DIVE_START => (120.0 - t).max(0.0) + 8.0,
                    FLIPPER_DIVE => (8.0 - t).max(0.0),
                    FLIPPER_ATTACK if t < 1.0 => 0.0,
                    _ => continue,
                };
                if finite(s.raw.aim) {
                    out.zone_sources.push((out.zones.len(), s.key()));
                    out.zones.push(Zone {
                        centre: s.raw.aim,
                        radius: FLIPPER_STRIKE,
                        frames,
                        name: "flipper",
                        hard: true,
                    });
                }
            } else if s.raw.kind == KIND_LID && matches!(beh, LID_CHARGE | LID_FALL) {
                out.zone_sources.push((out.zones.len(), s.key()));
                out.zones.push(Zone {
                    centre: s.pos,
                    radius: LID_FALL_RADIUS,
                    frames: if beh == LID_CHARGE {
                        (LID_CHARGE_FRAMES - t).max(0.0) + 10.0
                    } else {
                        0.0
                    },
                    name: "lid",
                    hard: true,
                });
            } else if let Some(axis) = crate::tactics::landing_of(s)
                && let Some(frames) = crate::stands::lands_in(s)
            {
                out.zone_sources.push((out.zones.len(), s.key()));
                out.zones.push(drill(axis, frames.max(1.0)));
            } else if s.raw.kind == KIND_PILLAR && matches!(beh, 8 | 9) {
                // A Fish Stick's rain: no harm at once, but the ground round it does not stay ours,
                // and a third of the times our ink turned under still feet it was this
                out.zones.push(Zone {
                    centre: s.pos,
                    radius: PILLAR_RAIN,
                    frames: 0.0,
                    name: "rain",
                    hard: false,
                });
            } else if s.raw.kind == KIND_SCRAPPER {
                // Running, it hurts where it touches (`SCRAPPER_REACH`), and one shot stops it at
                // once; stopped or down its body is in the way and hurts nothing
                if matches!(beh, 4 | 5) {
                    out.zones.push(Zone {
                        centre: s.pos,
                        radius: SCRAPPER_REACH,
                        frames: 0.0,
                        name: "scrapper",
                        hard: true,
                    });
                } else {
                    if beh == crate::tactics::SCRAPPER_DOWNED {
                        let f = unit2([s.raw.forward[0], s.raw.forward[2]]);
                        out.zones.push(Zone {
                            centre: [
                                s.pos[0] + f[0] * SCRAPPER_FRONT_AHEAD,
                                s.pos[1],
                                s.pos[2] + f[1] * SCRAPPER_FRONT_AHEAD,
                            ],
                            radius: SCRAPPER_FRONT_REACH,
                            frames: 0.0,
                            name: SCRAPPER_DOWN_FRONT,
                            hard: true,
                        });
                    }
                    out.zones.push(Zone {
                        centre: s.pos,
                        radius: if beh == crate::tactics::SCRAPPER_DOWNED {
                            SCRAPPER_BODY
                        } else {
                            SCRAPPER_STOPPED_BODY
                        },
                        frames: 0.0,
                        name: SCRAPPER_STANDING,
                        hard: true,
                    });
                }
            } else if s.raw.kind == KIND_MAWS
                && MAWS_BITING.contains(&beh)
                && (beh != 6 || t < 32.0)
            {
                // When it bites, which is when the feet have to be gone; its bite over, it hurts no
                // more
                let frames = if beh == 5 {
                    (MAWS_RISES - t).max(0.0)
                } else {
                    0.0
                };
                out.zones.push(Zone {
                    centre: s.pos,
                    radius: MAWS_RADIUS,
                    frames,
                    name: MAWS_ZONE,
                    hard: true,
                });
            }
        }
        let mut eel_points: Vec<(u16, [f32; 3])> = Vec::new();
        for a in &w.attacks {
            if a.kind == ATTACK_EEL_POINT && finite(a.position) {
                let ground = if finite(a.a) { a.a } else { a.position };
                eel_points.push((a.index, [a.position[0], ground[1], a.position[2]]));
            } else if a.kind == ATTACK_MISSILE {
                let t = if a.state_time.is_finite() {
                    a.state_time
                } else {
                    0.0
                };
                out.salvo |= finite(a.b) || (a.state == MISSILE_APPROACH && t >= MISSILE_SOON);
                if finite(a.b) {
                    out.zones.push(Zone {
                        centre: a.b,
                        radius: MISSILE_RADIUS,
                        frames: missile_lands_in(a.state, t),
                        name: "missile",
                        hard: true,
                    });
                }
            } else if a.kind == ATTACK_BOMB && finite(a.position) && matches!(a.state, 1 | 2) {
                let (centre, frames) = bomb_lands(a, false);
                out.zones.push(Zone {
                    centre,
                    radius: BOMB_RADIUS,
                    frames,
                    name: "bomb",
                    hard: true,
                });
            } else if a.kind == ATTACK_SHOT && finite(a.b) && a.state == 0 {
                let t = if a.state_time.is_finite() {
                    a.state_time
                } else {
                    0.0
                };
                let frames = if a.r.is_finite() {
                    (a.r - t).max(0.0)
                } else {
                    0.0
                };
                out.zones.push(Zone {
                    centre: a.b,
                    radius: SHOT_RADIUS,
                    frames,
                    name: "shot",
                    // Each wave has its own HP contact.
                    hard: false,
                });
            } else if a.kind == ATTACK_RAIN_CLOUD && finite(a.position) {
                out.zones.push(Zone {
                    centre: a.position,
                    radius: RAIN_RADIUS,
                    frames: 0.0,
                    name: "rain",
                    hard: false,
                });
            } else if a.kind == ATTACK_RAIN_BOMB || a.kind == ATTACK_SHOCKWAVE {
                // Met by their own tactics: a rain bomb is shot, a shockwave jumped
            }
        }
        if !eel_points.is_empty()
            && let Some(s) = w.nearest(|s| s.raw.kind == KIND_EEL)
        {
            eel_points.sort_by_key(|p| p.0);
            // Its head proper goes first: it runs about 1.4 ahead of its first point, and bites
            // from about 2.6 of it
            let way = unit2([s.raw.forward[0], s.raw.forward[2]]);
            let front = [
                s.pos[0] + way[0] * EEL_HEAD_AHEAD,
                eel_points[0].1[1],
                s.pos[2] + way[1] * EEL_HEAD_AHEAD,
            ];
            let mut eel = EelNow {
                points: core::iter::once(front)
                    .chain(eel_points.iter().map(|p| p.1))
                    .collect(),
                driver: finite(s.raw.aim).then_some(s.raw.aim),
                hp: s.hp,
                still: eel_tail_still(s),
            };
            // Its tail waits only while its body is still coming out
            if !eel_tail_rising(s, eel.stretched()) {
                eel.still = 0.0;
            }
            out.eel = Some(eel);
        }
        if let Some(eel) = &out.eel {
            for (i, q) in eel.points.iter().enumerate() {
                if i > 0 && eel.driver.is_some_and(|d| flat(*q, d) < EEL_TAIL_SAFE) {
                    continue;
                }
                out.zones.push(Zone {
                    centre: *q,
                    radius: if i == 0 {
                        EEL_HEAD_RADIUS
                    } else {
                        EEL_BODY_RADIUS
                    },
                    frames: 0.0,
                    name: "eel",
                    hard: true,
                });
            }
        }
        // A Stinger's beam is met by its tactic: it follows the player
        let _ = (KIND_STINGER, me, dist(me, me));
        out
    }

    /// The soonest bite of a lesser Salmonid or a running Scrapper on a player standing here. The
    /// Steelhead's bombs in the air where their slowing flight takes them ([`bomb_lands`]), for the
    /// planner's mind
    pub fn bombs_by_flight(&mut self, w: &World) {
        for a in &w.attacks {
            if a.kind != ATTACK_BOMB || !finite(a.position) || a.state != 1 {
                continue;
            }
            let (held, frames) = bomb_lands(a, false);
            let (centre, by) = bomb_lands(a, true);
            if let Some(z) = self.zones.iter_mut().find(|z| {
                z.name == "bomb"
                    && z.frames.to_bits() == frames.to_bits()
                    && z.centre
                        .iter()
                        .zip(held)
                        .all(|(a, b)| a.to_bits() == b.to_bits())
            }) {
                z.centre = centre;
                z.frames = by;
            }
        }
    }

    pub fn next_bite(&self) -> Option<&Chaser> {
        self.chasers
            .iter()
            .min_by(|a, b| a.t_bite.total_cmp(&b.t_bite))
    }

    /// What it costs, in frames, to be at a place at a frame from now, by what is known to come. Used
    /// by paths and plans; it stays finite so that a walled-in player still gets the least bad way
    pub fn risk(&self, q: [f32; 3], t: f32) -> f32 {
        let mut cost = self.zones_and_eel(q, t);
        let ahead = t.min(CHASER_HORIZON);
        for c in &self.chasers {
            let gap = flat(c.pos, q) - c.reach - 0.5 - c.speed * ahead;
            if gap < 0.0 {
                let weight = if c.kind == KIND_SCRAPPER { 12.0 } else { 6.0 };
                cost += weight * (1.0 + (-gap).min(3.0));
            }
        }
        cost
    }

    /// What zones and an Eel's head cost a place at a frame from now, as [`Forecast::risk`] has them
    fn zones_and_eel(&self, q: [f32; 3], t: f32) -> f32 {
        let mut cost = 0.0;
        for z in &self.zones {
            // A stopped or downed Scrapper's body hurts nothing and is as wide as the feet went by
            // it unhurt (`SCRAPPER_BODY`): no margin round it, or with the basket on one side and a
            // step's edge on the other the way round to its rear went down the step and round by
            // the ramp, its window gone
            let margin = if z.name == SCRAPPER_STANDING {
                0.0
            } else {
                0.6
            };
            if z.holds(q, margin) && t + ZONE_EARLY >= z.frames {
                // Dearer toward its middle: the way out goes round the thing, not through it
                let deep = 1.0 - flat(z.centre, q) / (z.radius + margin);
                // And a step in it as it lands is the hit itself: dearer than any lesser's disc, or
                // a way out past three Chums went across a Flipper's ring onto its level as it
                // dived
                cost += if z.hard && z.holds(q, 0.0) && t + ZONE_HITS_FROM >= z.frames {
                    ZONE_HIT
                } else if z.hard {
                    40.0 + ZONE_DEEP * deep.max(0.0)
                } else {
                    3.0
                };
            }
        }
        if let Some(eel) = &self.eel {
            let gap = flat(eel.head(), q) - EEL_HEAD_RADIUS - 1.0 - EEL_SPEED * t.min(EEL_HORIZON);
            if gap < 0.0 {
                cost += 10.0 * (1.0 + (-gap).min(3.0));
            }
        }
        cost
    }

    /// What a step of a way to somewhere costs at a place and a frame from now, this long: as
    /// [`Forecast::risk`], but a lesser on the way the frames its kill takes over the whole of its
    /// reach, so that a way through it pays the gun's time once and a way round pays its own frames
    pub fn way_risk(&self, q: [f32; 3], t: f32, step: f32) -> f32 {
        let mut cost = self.zones_and_eel(q, t);
        let ahead = t.min(CHASER_HORIZON);
        for c in &self.chasers {
            let disc = c.reach + 0.5 + c.speed * ahead;
            let gap = flat(c.pos, q) - disc;
            if gap < 0.0 {
                cost += match c.kill {
                    Some(kill) => kill * step / (2.0 * disc),
                    None => 12.0 * (1.0 + (-gap).min(3.0)),
                };
            }
        }
        cost
    }

    /// What being at a place at a frame from now costs by the hard zones alone: the hit of each that lands on it by then
    pub fn zone_risk(&self, q: [f32; 3], t: f32) -> f32 {
        self.zones
            .iter()
            .filter(|z| z.hard && z.holds(q, 0.0) && t + ZONE_HITS_FROM >= z.frames)
            .count() as f32
            * ZONE_HIT
    }

    /// Whether a place stays free of hard zones for a while, with a margin
    pub fn clear(&self, q: [f32; 3], margin: f32) -> bool {
        self.zones.iter().all(|z| !z.hard || !z.holds(q, margin))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::world::Tracker;
    use crate::world::testing::*;

    /// A Steelhead's bomb two frames into its flight, at 24 a second west: by its ground speed held
    /// it comes down 27 west, slowing as it does 15.5, as such bombs do; and it goes off its
    /// flight's 78 frames and its landing's 101 on
    #[test]
    fn a_bomb_in_the_air_comes_down_where_its_flight_takes_it() {
        let me = player([-13.8, 15.8, -8.5]);
        let mut bomb = Attack::unknown(ATTACK_BOMB, 0);
        bomb.state = 1;
        bomb.state_time = 2.0;
        bomb.position = [-5.6, 23.3, -3.0];
        bomb.a = [-24.0, 17.0, 0.0];
        let mut r = row(10, me, vec![]);
        r.attacks = Some(vec![bomb]);
        let w = Tracker::default().see(&r).unwrap();
        let mut fc = Forecast::new(&w);
        let held = fc.zones.iter().find(|z| z.name == "bomb").copied().unwrap();
        assert!(
            (held.centre[0] - (-5.6 - 24.0 * 68.0 / 60.0)).abs() < 0.01,
            "{:?}",
            held.centre
        );
        fc.bombs_by_flight(&w);
        let flown = fc.zones.iter().find(|z| z.name == "bomb").copied().unwrap();
        let goes = 0.98 * (1.0 - 0.98f32.powf(78.0)) / (0.02 * 60.0);
        assert!(
            (flown.centre[0] - (-5.6 - 24.0 * goes)).abs() < 0.01,
            "{:?}",
            flown.centre
        );
        assert!((flown.centre[0] + 21.1).abs() < 0.2, "{:?}", flown.centre);
        assert_eq!(flown.frames, 78.0 + BOMB_LANDED_FRAMES);
        assert_eq!(fc.zones.len(), 1);
    }

    fn flipper_world(beh: u8, t: f32) -> World {
        let mut s = salmonid(KIND_FLIPPER, [5.0, 25.0, 5.0], 12000);
        s.behaviour_state = beh;
        s.state_time = t;
        s.aim = [5.0, 15.5, 5.0];
        Tracker::default()
            .see(&row(1, player([0.0, 15.5, 0.0]), vec![s]))
            .unwrap()
    }

    #[test]
    fn overlapping_dives_and_slams_keep_their_own_sources() {
        let mut w = flipper_world(FLIPPER_JUMP, 60.0);
        let mut lid = w.foes[0].clone();
        lid.raw.kind = KIND_LID;
        lid.raw.record += 1;
        lid.raw.behaviour_state = LID_CHARGE;
        lid.pos = w.foes[0].raw.aim;
        w.foes.push(lid);
        let mut bomb = Attack::unknown(ATTACK_BOMB, 0);
        bomb.state = 2;
        bomb.position = w.foes[1].pos;
        w.attacks.push(bomb);
        let fc = Forecast::new(&w);
        assert_eq!(fc.zones.len(), 3);
        assert_eq!(fc.zones[0].centre, fc.zones[1].centre);
        assert_eq!(fc.zone_source(0), Some(w.foes[0].key()));
        assert_eq!(fc.zone_source(1), Some(w.foes[1].key()));
        assert_eq!(fc.zone_source(2), None);
    }

    #[test]
    fn a_ring_counts_down_through_its_states() {
        let z = Forecast::new(&flipper_world(FLIPPER_THROW, 0.0)).zones;
        assert_eq!(
            (z.len(), z[0].frames, z[0].radius),
            (1, 328.0, FLIPPER_STRIKE)
        );
        let z = Forecast::new(&flipper_world(FLIPPER_JUMP, 60.0)).zones;
        assert_eq!(z[0].frames, 228.0);
        let z = Forecast::new(&flipper_world(FLIPPER_DIVE_START, 120.0)).zones;
        assert_eq!(z[0].frames, 8.0);
        let z = Forecast::new(&flipper_world(FLIPPER_DIVE, 8.0)).zones;
        assert_eq!(z[0].frames, 0.0);
        assert_eq!(
            Forecast::new(&flipper_world(FLIPPER_ATTACK, 0.0))
                .zones
                .len(),
            1
        );
        assert!(
            Forecast::new(&flipper_world(FLIPPER_ATTACK, 1.0))
                .zones
                .is_empty()
        );
    }

    /// A Steel Eel killed at its driver 10 frames ago: its head goes on along its way as zones at their frames, 1.5 ahead of its place now and
    /// on to some 5 more by its end, none past its 73 frames; a long dead one, or one dead in another state, none
    #[test]
    fn a_dying_eels_head_goes_on_along_its_way_as_zones() {
        let dying = |state: u8, t: f32| {
            let mut s = salmonid(KIND_EEL, [0.0, 15.5, 0.0], 5000);
            s.hp = [0, -1, -1];
            s.behaviour_state = state;
            s.state_time = t;
            s.forward = [1.0, 0.0, 0.0];
            let w = Tracker::default()
                .see(&row(1, player([0.0, 15.5, 20.0]), vec![s]))
                .unwrap();
            Forecast::new(&w).zones
        };
        let z = dying(EEL_DYING, 10.0);
        assert!(z.iter().all(|z| z.name == "eel" && z.hard), "{z:?}");
        assert_eq!(z.len(), 11);
        assert!((z[0].centre[0] - EEL_HEAD_AHEAD).abs() < 1e-3 && z[0].frames == 0.0);
        let last = z.last().unwrap();
        assert!(
            last.frames == 60.0 && last.centre[0] > 5.5 && last.centre[0] < 7.0,
            "{last:?}"
        );
        assert!(z.windows(2).all(|p| p[1].centre[0] > p[0].centre[0]));
        assert!(dying(EEL_DYING, 80.0).is_empty());
        assert!(dying(4, 10.0).is_empty());
    }

    #[test]
    fn a_flipper_waiting_or_down_has_no_ring() {
        assert!(Forecast::new(&flipper_world(0, 0.0)).zones.is_empty());
        assert!(
            Forecast::new(&flipper_world(FLIPPER_DOWN, 0.0))
                .zones
                .is_empty()
        );
    }

    #[test]
    fn inside_counts_the_margin() {
        let z = Forecast::new(&flipper_world(FLIPPER_THROW, 0.0)).zones[0];
        assert!(z.holds([1.0, 0.0, 1.0], 0.0));
        assert!(!z.holds([12.0, 0.0, 5.0], 0.5));
        assert!(z.holds([12.0, 0.0, 5.0], 1.5));
    }

    #[test]
    fn a_zone_alone_costs_its_hit_where_and_when_it_lands() {
        let f = Forecast::new(&flipper_world(FLIPPER_JUMP, 60.0));
        let dive = f.zones[0].frames;
        assert_eq!(f.zone_risk([5.0, 15.5, 5.0], dive), ZONE_HIT);
        assert_eq!(f.zone_risk([5.0, 15.5, 5.0], 0.0), 0.0);
        assert_eq!(f.zone_risk([20.0, 15.5, 5.0], dive), 0.0);
    }

    #[test]
    fn a_chaser_is_no_risk_where_the_player_gets_first() {
        let s = salmonid(KIND_CHUM, [0.0, 15.5, 10.0], 1000);
        let w = Tracker::default()
            .see(&row(1, player([0.0, 15.5, 0.0]), vec![s]))
            .unwrap();
        let f = Forecast::new(&w);
        // Away, at walking speed: the Chum is slower
        assert_eq!(f.risk([0.0, 15.5, -5.0], 52.0), 0.0);
        // Towards it, it gets there first
        assert!(f.risk([0.0, 15.5, 8.0], 60.0) > 0.0);
    }

    #[test]
    fn an_eels_body_under_a_shot_is_not_in_its_way() {
        let eel = EelNow {
            points: vec![[0.0, 10.0, 20.0], [0.0, 10.0, 5.0], [0.0, 10.0, 0.0]],
            driver: None,
            hp: 5000,
            still: 0.0,
        };
        // Level with it and across it: in the way. From well over it, the same line on the ground is not
        assert!(eel.blocks([-5.0, 8.9, 5.0], [5.0, 11.1, 5.0]));
        assert!(!eel.blocks([-5.0, 15.0, 5.0], [5.0, 16.0, 5.0]));
    }

    #[test]
    fn an_eels_tail_comes_along_its_body() {
        let eel = EelNow {
            points: vec![[0.0, 0.0, 10.0], [0.0, 0.0, 5.0], [0.0, 0.0, 0.0]],
            driver: None,
            hp: 5000,
            still: 0.0,
        };
        let q = eel.tail_in(5.0 / EEL_SPEED);
        assert!((q[2] - 5.0).abs() < 1e-3, "{q:?}");
        assert!(eel.blocks([-5.0, 0.0, 10.0], [5.0, 0.0, 10.0]));
        assert!(!eel.blocks([-5.0, 0.0, -3.0], [5.0, 0.0, -3.0]));
    }
    /// An Eel's body along z, its tail going on along it: the points its tail has gone past are
    /// none of its body, and a shot from behind the tail to its driver passes where they were. The
    /// body is in the way where the line from the muzzle to the driver's centre meets one of its
    /// boxes: an Eel bent back on itself (`shot`'s test's), from outside the bend; from behind its
    /// tail and from beside the tail's end, clear
    #[test]
    fn with_the_games_solids_the_eels_body_is_in_the_way_by_its_boxes() {
        let mut points: Vec<[f32; 3]> = vec![[0.0, 0.0, 22.0]];
        points.extend((0..6).map(|k| [0.0, 0.0, 20.0 - 1.7 * k as f32]));
        points.push([-1.5, 0.0, 10.2]);
        points.extend((0..6).map(|k| [-3.0, 0.0, 11.5 + 1.7 * k as f32]));
        // The ground under the driver, its centre 1.5 over it
        let tail = [-3.0, 0.0, 22.1];
        let outside = body_blocks(&points, [3.0, 0.0, 14.0], tail);
        let behind = body_blocks(&points, [-3.0, 0.0, 30.0], tail);
        let beside = body_blocks(&points, [-8.0, 0.0, 23.0], tail);
        assert!(outside && !behind && !beside);
    }

    /// Along its body its tail goes; past where its head is now it goes on along the head's way
    /// toward the feet, on the head's level, and stops at them: its head goes after them, and its
    /// body after its head
    #[test]
    fn an_eels_tail_goes_on_past_its_head_toward_the_feet() {
        let eel = EelNow {
            points: vec![[0.0, 15.5, 10.0], [0.0, 15.5, 5.0], [0.0, 15.5, 0.0]],
            driver: None,
            hp: 5000,
            still: 0.0,
        };
        let feet = [8.0, 19.5, 16.0];
        let on_body = eel.tail_toward(5.0 / EEL_SPEED, feet);
        assert!((on_body[2] - 5.0).abs() < 1e-3, "{on_body:?}");
        // Its body is 10 long: 15 along is 5 past the head, on toward the feet 10 off it
        let past = eel.tail_toward(15.0 / EEL_SPEED, feet);
        assert!(
            (past[0] - 4.0).abs() < 1e-2 && (past[2] - 13.0).abs() < 1e-2,
            "{past:?}"
        );
        assert_eq!(past[1], 15.5);
        let at_feet = eel.tail_toward(40.0 / EEL_SPEED, feet);
        assert!((at_feet[0] - 8.0).abs() < 1e-3 && (at_feet[2] - 16.0).abs() < 1e-3);
        assert!((eel.tail_in(15.0 / EEL_SPEED)[2] - 10.0).abs() < 1e-3);
    }

    /// An Eel 90 frames into its chase, its body 5 long: its tail stays where it rose for the 168
    /// frames its body takes to come out, and only then goes along the body and on after the feet
    #[test]
    fn a_young_eels_tail_stays_where_it_rose_till_its_body_is_out() {
        let mut s = Foe {
            raw: salmonid(KIND_EEL, [0.0, 15.5, 5.0], 5000),
            pos: [0.0, 15.5, 5.0],
            vel: [0.0; 3],
            turn: 0.0,
            hp: 5000,
            dist: 30.0,
            carries: 0,
        };
        s.raw.behaviour_state = EEL_CHASE;
        s.raw.state_time = 90.0;
        let still = eel_tail_still(&s);
        assert!((still - 168.0).abs() < 1e-3, "{still}");
        let eel = EelNow {
            points: vec![[0.0, 15.5, 5.0], [0.0, 15.5, 2.5], [0.0, 15.5, 0.0]],
            driver: None,
            hp: 5000,
            still,
        };
        let feet = [0.0, 15.5, 40.0];
        assert_eq!(eel.tail_in(150.0), [0.0, 15.5, 0.0]);
        assert_eq!(eel.tail_toward(160.0, feet), [0.0, 15.5, 0.0]);
        // 2 along its body after the wait, then 5 past its head toward the feet
        assert!((eel.tail_in(still + 2.0 / EEL_SPEED)[2] - 2.0).abs() < 1e-3);
        assert!((eel.tail_toward(still + 10.0 / EEL_SPEED, feet)[2] - 10.0).abs() < 1e-3);
        // Grown, it waits for nothing; rising, for all of it
        s.raw.state_time = 300.0;
        assert_eq!(eel_tail_still(&s), 0.0);
        s.raw.behaviour_state = EEL_RISING;
        assert_eq!(eel_tail_still(&s), EEL_TAIL_STILL);
    }

    /// A body still coming out has its tail wait; one out already, one waiting after its chase or a
    /// chase begun again, has it go on along its head's track
    #[test]
    fn an_eels_tail_waits_only_while_its_body_is_coming_out() {
        let mut s = Foe {
            raw: salmonid(KIND_EEL, [0.0, 15.5, 5.0], 5000),
            pos: [0.0, 15.5, 5.0],
            vel: [0.0; 3],
            turn: 0.0,
            hp: 5000,
            dist: 30.0,
            carries: 0,
        };
        // Its first chase, 179 frames in: a body of 14.9 is still coming out
        s.raw.behaviour_state = EEL_CHASE;
        s.raw.state_time = 179.0;
        assert!(eel_tail_rising(&s, 14.9));
        // A chase begun again 28 frames ago with a body of 13.8, and one of 20 waiting: out
        s.raw.state_time = 28.0;
        assert!(!eel_tail_rising(&s, 13.8));
        s.raw.behaviour_state = EEL_RISING;
        s.raw.state_time = 300.0;
        assert!(!eel_tail_rising(&s, 20.0));
        // Its rise at its birth, the body all at its root:
        assert!(eel_tail_rising(&s, 1.5));
    }
}
