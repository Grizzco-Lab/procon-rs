//! What is about to hit where, and what is coming: a forecast of the next seconds. Mostly read, not
//! guessed: the game keeps its attacks' state names and landing points in memory.
//!
//! Two kinds of thing. A [`Zone`] is a place that will be hit at a known time. A [`Chaser`] comes for
//! the player: whatever way the player goes, it cannot be further along than its speed lets it, so a
//! place reached at frame `t` is safe from it while `distance - speed * t > reach`. That test is exact
//! for a pursuer and needs no guess of where it will turn. Paths and plans ask both through
//! [`Forecast::risk`], in frames of cost; speeds and reaches measured on the bot's jobs (`a_kinds.py`, F).

use crate::geom::{dist, finite, flat, unit2};
use crate::world::{
    Foe, KIND_CHUM, KIND_COHOCK, KIND_EEL, KIND_FLIPPER, KIND_LID, KIND_MAWS, KIND_PILLAR,
    KIND_SCRAPPER, KIND_SMALLFRY, KIND_STINGER, World, is_lesser,
};
use gameplay_data::state::{
    ATTACK_BOMB, ATTACK_EEL_POINT, ATTACK_MISSILE, ATTACK_RAIN_BOMB, ATTACK_RAIN_CLOUD,
    ATTACK_SHOCKWAVE, ATTACK_SHOT,
};

/// A Flipper-Flopper's ring, around its `aim`
pub const FLIPPER_RING: f32 = 6.0;
/// How far from its `aim` the strike splats: of the 136 strikes the jobs recorded within 7.2 of it (the feet's flat distance at the frame it begins),
/// every one within 5.86 killed and none from 6.26 out; between them 3 of 20 killed (6.06 and 6.25 the furthest), no centre
/// or shape in its own frame telling them apart, so the forecast holds the furthest kill
pub const FLIPPER_STRIKE: f32 = 6.3;
/// Its behaviour states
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

/// A Maws' behaviour states about to bite
const MAWS_BITING: [u8; 2] = [5, 6];
/// The bite's reach, with its lunge (F: 135 bites, from when it starts: within 3 off 9 of 10 hit, 3 to 4 off 4 of 10, past 4
/// off 8%, what else was about; seen, job 539: stopping 3.0 off it, at the zone's edge, 976 HP)
const MAWS_RADIUS: f32 = 4.0;
/// A missile's landing: 500 within 1.1, 300 within 2.1, 150 within 5 (read), and all of it counts: eight
/// come 20 frames apart, each landing 71 frames after its place is fixed, a median of 1.3 and at most about 3 off
/// where the player then was and no lead on the feet's way (F: 207 of them, b92 to b97; job 63, seven of 150 in a
/// row on bare ground took all its HP)
const MISSILE_RADIUS: f32 = 5.5;
/// A landing this far off and more took nothing (F: 71% hit at 5 to 5.5, 10% at 5.5 to 6, none of 93 past 6), and
/// nearer than this took more than the least of it (read)
pub const MISSILE_SAFE: f32 = 5.8;
pub const MISSILE_NEAR: f32 = 2.1;
/// Its states and their frames (F): `Approach` tracks the player, its place fixed as `Curve` begins
const MISSILE_APPROACH: u8 = 3;
const MISSILE_CURVE: u8 = 4;
const MISSILE_CHASE_START: u8 = 5;
const MISSILE_CURVE_FRAMES: f32 = 25.0;
const MISSILE_CHASE_START_FRAMES: f32 = 26.0;
const MISSILE_CHASE_FRAMES: f32 = 21.0;
/// How far into `Approach` the feet count as under fire: 30 frames or so before its place is fixed (G)
const MISSILE_SOON: f32 = 50.0;
/// A Steelhead's bomb: 1800 within 5, 800 within 8, 300 within 10 (read); frames thrown and landed (F)
const BOMB_RADIUS: f32 = 9.5;
const BOMB_THROWN: f32 = 70.0;
const BOMB_LANDED: f32 = 100.0;
/// A Big Shot's shot where it lands
const SHOT_RADIUS: f32 = 3.0;
/// How wide a rain cloud's rain is: drops fell within 4.34 of its axis (L)
const RAIN_RADIUS: f32 = 5.0;
/// A Slammin' Lid's fall reaches this far (`FallRadius`), and kills
pub const LID_FALL_RADIUS: f32 = 4.5;
/// Its behaviour states as it comes down, and its `ChargeFrame`
const LID_CHARGE: u8 = 8;
const LID_FALL: u8 = 9;
const LID_CHARGE_FRAMES: f32 = 40.0;
/// A Scrapper running people over, ahead of its middle; it also hurts close by, stopped or not
/// (hits of 300 at 2.3, F)
const SCRAPPER_RADIUS: f32 = 3.5;
const SCRAPPER_AHEAD: f32 = 1.5;
/// Anything nearer a Scrapper's middle than this gets hit
pub const SCRAPPER_BODY: f32 = 3.0;
/// A Steel Eel's head and body, which hurt and take no damage: its boxes are 2 and 1 wide (read). Its head is given room:
/// its bites came from a median of 2.48 off its centre, 2.37 of that ahead of it, at most 3.06 (F: 15 of them), and with a
/// margin, for it never stops coming and its box always understates it: its head is judged on the large side
pub const EEL_HEAD_RADIUS: f32 = 4.5;
/// How far ahead of its centre its head is taken to be, along its way
const EEL_HEAD_AHEAD: f32 = 1.5;
/// See [`EEL_HEAD_RADIUS`]
pub const EEL_BODY_RADIUS: f32 = 2.2;
/// How near a body point a shot is stopped: its box's half, 1 wide (read), and a shot's 0.2 (S); and how high over its
/// ground the body goes (F: its points 3.5 to 4 over the ground, and that box's half)
const EEL_BODY_IN_THE_WAY: f32 = 1.2;
const EEL_BODY_HIGH: f32 = 5.0;
/// Its head's speed along the track (F)
pub const EEL_SPEED: f32 = 0.086;

/// Speeds, units a frame (F, median in their moving state): Chum, Cohock, Smallfry, Scrapper
const CHUM_SPEED: f32 = 0.077;
const COHOCK_SPEED: f32 = 0.059;
const SMALLFRY_SPEED: f32 = 0.097;
const SCRAPPER_SPEED: f32 = 0.125;
/// Flat distance at which each starts to bite (F, median entry to `Attack`, p90 a little more; a Cohock's
/// swing reaches further than its start says: it walks on as it swings, 0.056 a frame for 58 frames)
const CHUM_REACH: f32 = 2.1;
const COHOCK_REACH: f32 = 4.6;
const SMALLFRY_REACH: f32 = 1.8;
const SCRAPPER_REACH: f32 = 3.0;
/// Frames from the start of a bite to its hit (F, median): Chum, Smallfry; a Cohock takes 58, reckoned
/// from its longer reach
const BITE_WINDUP: [f32; 3] = [16.0, 15.0, 30.0];
/// A lesser Salmonid's bite's state
const LESSER_ATTACK: u8 = 5;
/// `AttackJump`: a Chum going up at what stands over it, and how fast, and from how far under the feet it bites
pub const LESSER_LEAP: u8 = 6;
const LEAP_SPEED: f32 = 0.16;
const LEAP_REACH: f32 = 2.2;
/// Zones are reckoned with this far ahead of their time in paths, frames
const ZONE_EARLY: f32 = 30.0;
/// How far from a Fish Stick its rain falls (F: about 5 to 6, a margin kept)
pub const PILLAR_RAIN: f32 = 6.5;
/// What a hard zone's middle costs a path more than its rim, frames
const ZONE_DEEP: f32 = 120.0;
/// Chasers are believed this far ahead, frames: beyond it they will have gone elsewhere
const CHASER_HORIZON: f32 = 90.0;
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

impl Zone {
    /// Whether a place is inside, with a margin
    pub fn holds(&self, p: [f32; 3], margin: f32) -> bool {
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
}

/// What is after a teammate counts for this player from this near, and from where this player is this share of the way to the teammate:
/// a Salmonid's target changes as it goes (F: of 1574 lesser Salmonids' rows of b165's job 15, 17% had the further player as their target)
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

    /// How far its tail is from its head along its body
    pub fn stretched(&self) -> f32 {
        self.points.windows(2).map(|w| flat(w[0], w[1])).sum()
    }

    /// Where its tail will be in some frames, along the body ahead of it, up to where the head is now
    pub fn tail_in(&self, frames: f32) -> [f32; 3] {
        let mut left = frames * EEL_SPEED;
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

    /// Whether the body stands in a shot's way from feet at a place to a point, but for what is right by where it
    /// ends: the line over the ground crosses it and at that place is no higher than it stands. A height between is no
    /// body between (the player)
    pub fn blocks(&self, from: [f32; 3], to: [f32; 3]) -> bool {
        let up = from[1] + crate::gun::MUZZLE_UP;
        let (dx, dz) = (to[0] - from[0], to[2] - from[2]);
        let len2 = (dx * dx + dz * dz).max(1e-4);
        self.points.iter().filter(|q| flat(**q, to) > 3.0).any(|q| {
            let t = (((q[0] - from[0]) * dx + (q[2] - from[2]) * dz) / len2).clamp(0.0, 1.0);
            let (x, z) = (from[0] + dx * t - q[0], from[2] + dz * t - q[2]);
            let height = up + (to[1] - up) * t - q[1];
            x * x + z * z < EEL_BODY_IN_THE_WAY * EEL_BODY_IN_THE_WAY && height < EEL_BODY_HIGH
        })
    }
}

/// The forecast of one present
#[derive(Clone, Debug, Default)]
pub struct Forecast {
    /// Places about to be hit
    pub zones: Vec<Zone>,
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

/// What a bite of a kind is: frames from its start to its hit, and HP (F: Chum 400, Smallfry 250 to 350, Cohock 500,
/// a Scrapper's 300)
pub fn bite_of(kind: u8) -> (f32, f32) {
    match kind {
        KIND_CHUM => (BITE_WINDUP[0], 400.0),
        KIND_SMALLFRY => (BITE_WINDUP[1], 250.0),
        KIND_COHOCK => (BITE_WINDUP[2], 500.0),
        _ => (0.0, 300.0),
    }
}

/// Frames until a missile with its place fixed lands, from its state: a straight line from where it is
/// says 46 and 87 of the same one (F)
fn missile_lands_in(state: u8, t: f32) -> f32 {
    match state {
        MISSILE_CURVE => {
            (MISSILE_CURVE_FRAMES - t).max(0.0) + MISSILE_CHASE_START_FRAMES + MISSILE_CHASE_FRAMES
        }
        MISSILE_CHASE_START => (MISSILE_CHASE_START_FRAMES - t).max(0.0) + MISSILE_CHASE_FRAMES,
        _ => (MISSILE_CHASE_FRAMES - t).max(0.0),
    }
}

fn chaser_of(s: &Foe, me: [f32; 3]) -> Option<Chaser> {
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
        t_bite = (windup - s.raw.state_time.max(0.0)).max(0.0);
    }
    Some(Chaser {
        pos: s.pos,
        speed,
        reach,
        kind: s.raw.kind,
        t_bite,
        key: (s.raw.record, s.raw.activation),
    })
}

impl Forecast {
    /// The forecast from a world
    pub fn new(w: &World) -> Self {
        let mut out = Self::default();
        let me = w.pos();
        for s in &w.foes {
            if !s.alive() {
                continue;
            }
            let beh = s.raw.behaviour_state;
            let t = if s.raw.state_time.is_finite() {
                s.raw.state_time
            } else {
                0.0
            };
            if let Some(c) = chaser_of(s, me) {
                // Not a thing to reckon with through a wall of height: what is well above or below can't bite. But for
                // a Chum leaping at what stands over it: 6 units and more up a Fish Stick, at 0.16 a frame (F: job 243)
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
                    FLIPPER_ATTACK => 0.0,
                    _ => continue,
                };
                if finite(s.raw.aim) {
                    out.zones.push(Zone {
                        centre: s.raw.aim,
                        radius: FLIPPER_STRIKE,
                        frames,
                        name: "flipper",
                        hard: true,
                    });
                }
            } else if s.raw.kind == KIND_LID && matches!(beh, LID_CHARGE | LID_FALL) {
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
            } else if s.raw.kind == KIND_PILLAR && matches!(beh, 8 | 9) {
                // A Fish Stick's rain: no harm at once, but the ground round it does not stay ours, and a third of
                // the times our ink turned under still feet it was this (F: b57, b63)
                out.zones.push(Zone {
                    centre: s.pos,
                    radius: PILLAR_RAIN,
                    frames: 0.0,
                    name: "rain",
                    hard: false,
                });
            } else if s.raw.kind == KIND_SCRAPPER {
                // Its front is no place for anything while it runs; and close by it hurts anyway
                if matches!(beh, 4 | 5) {
                    let f = unit2([s.raw.forward[0], s.raw.forward[2]]);
                    out.zones.push(Zone {
                        centre: [
                            s.pos[0] + f[0] * SCRAPPER_AHEAD,
                            s.pos[1],
                            s.pos[2] + f[1] * SCRAPPER_AHEAD,
                        ],
                        radius: SCRAPPER_RADIUS,
                        frames: 0.0,
                        name: "scrapper",
                        hard: true,
                    });
                } else {
                    out.zones.push(Zone {
                        centre: s.pos,
                        radius: SCRAPPER_BODY,
                        frames: 0.0,
                        name: "scrapper",
                        hard: true,
                    });
                }
            } else if s.raw.kind == KIND_MAWS && MAWS_BITING.contains(&beh) {
                let frames = if beh == 5 { (60.0 - t).max(0.0) } else { 0.0 };
                out.zones.push(Zone {
                    centre: s.pos,
                    radius: MAWS_RADIUS,
                    frames,
                    name: "maws",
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
                let t = if a.state_time.is_finite() {
                    a.state_time
                } else {
                    0.0
                };
                let frames = if a.state == 1 {
                    (BOMB_THROWN - t).max(0.0) + BOMB_LANDED
                } else {
                    (BOMB_LANDED - t).max(0.0)
                };
                // In the air, where it comes down: its ground speed holds (L: to 8 %)
                let centre = if a.state == 1 && finite(a.a) {
                    let flying = (BOMB_THROWN - t).max(0.0) / 60.0;
                    [
                        a.position[0] + a.a[0] * flying,
                        a.position[1],
                        a.position[2] + a.a[2] * flying,
                    ]
                } else {
                    a.position
                };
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
                    hard: true,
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
            // Its head proper goes first: it runs about 1.4 ahead of its first point, and bites from
            // about 2.6 of it (F, job 64)
            let way = unit2([s.raw.forward[0], s.raw.forward[2]]);
            let front = [
                s.pos[0] + way[0] * EEL_HEAD_AHEAD,
                eel_points[0].1[1],
                s.pos[2] + way[1] * EEL_HEAD_AHEAD,
            ];
            out.eel = Some(EelNow {
                points: core::iter::once(front)
                    .chain(eel_points.iter().map(|p| p.1))
                    .collect(),
                driver: finite(s.raw.aim).then_some(s.raw.aim),
                hp: s.hp,
            });
        }
        if let Some(eel) = &out.eel {
            for (i, q) in eel.points.iter().enumerate() {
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

    /// The soonest bite of a lesser Salmonid or a running Scrapper on a player standing here
    pub fn next_bite(&self) -> Option<&Chaser> {
        self.chasers
            .iter()
            .min_by(|a, b| a.t_bite.total_cmp(&b.t_bite))
    }

    /// What it costs, in frames, to be at a place at a frame from now, by what is known to come. Used
    /// by paths and plans; it stays finite so that a walled-in player still gets the least bad way
    pub fn risk(&self, q: [f32; 3], t: f32) -> f32 {
        let mut cost = 0.0;
        for z in &self.zones {
            if z.holds(q, 0.6) && t + ZONE_EARLY >= z.frames {
                // Dearer toward its middle: the way out goes round the thing, not through it (seen, job
                // 249: at a stopped Scrapper's front, its nearest way clear through its body, 4 hits of 300)
                let deep = 1.0 - flat(z.centre, q) / (z.radius + 0.6);
                cost += if z.hard {
                    40.0 + ZONE_DEEP * deep.max(0.0)
                } else {
                    3.0
                };
            }
        }
        let ahead = t.min(CHASER_HORIZON);
        for c in &self.chasers {
            let gap = flat(c.pos, q) - c.reach - 0.5 - c.speed * ahead;
            if gap < 0.0 {
                let weight = if c.kind == KIND_SCRAPPER { 12.0 } else { 6.0 };
                cost += weight * (1.0 + (-gap).min(3.0));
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
        };
        let q = eel.tail_in(5.0 / EEL_SPEED);
        assert!((q[2] - 5.0).abs() < 1e-3, "{q:?}");
        assert!(eel.blocks([-5.0, 0.0, 10.0], [5.0, 0.0, 10.0]));
        assert!(!eel.blocks([-5.0, 0.0, -3.0], [5.0, 0.0, -3.0]));
    }
}
