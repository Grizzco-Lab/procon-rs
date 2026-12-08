//! Where a shot goes, and whether it did anything.
//!
//! Measured on the game's own shots (`BulletShooterBase`, 2026-11-05, probe `throw1`, status F): a
//! Splattershot's shot starts [`MUZZLE_UP`] over the feet and [`MUZZLE_RIGHT`] to the right, along the
//! player's `aim` bearing, at an elevation of `5.0 + 72.89 * aim_pitch` degrees (`aim_pitch` is no sine:
//! [`elevation_of`]). It flies straight for [`STRAIGHT`] units in 4 frames, brakes hard, and then falls
//! at the same pace whatever its elevation ([`drop_at`], [`flight`]). No spread showed in 20 shots standing still.
//! The shots of the old bot, aimed by `asin(aim_pitch)` from a point over the feet, went 5 to 10 degrees
//! high, which is the slight miss the player saw.
//!
//! Other weapons, from a table of the game's parameters ([`Weapon`], [`load_table`]): the same laws at their own speeds, straight frames and
//! reach, as near as those laws go. Measured is the Splattershot only. The reach of shooters, dualies, blasters, splatlings and chargers
//! comes straight from their flight's parameters; rollers' from their damage's distances; brushes', sloshers', brellas', stringers' and
//! splatanas' are rougher. No class's spread or a blaster's blast or a slosher's arc is in the mind.

use crate::geom::flat;
use core::cell::Cell;
use std::collections::HashMap;
use std::sync::OnceLock;

/// How a weapon is fired
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Fire {
    /// ZR held is shots at its rate: shooters, dualies, blasters, sloshers
    Hold,
    /// ZR tapped is a swing or a shot, and ZR held does something else (a roller rolls, a brella opens): rollers, brushes, brellas
    Tap,
    /// ZR held charges, and letting go fires: chargers, stringers, splatanas, and splatlings, whose shots then go on by themselves
    Charge,
}

/// What a main weapon does, in the terms the decisions need. The table of them is derived from Lean's datamine by a script and kept
/// outside the repository (`--weapons`); without it every weapon reads as the Splattershot, which is also what its own row
/// always is, for that was measured (see the module's head)
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Weapon {
    /// How far along its line a shot is taken to reach
    pub reach: f32,
    /// A shot's damage, near
    pub damage: f32,
    /// And far, where it has fallen off to
    pub damage_min: f32,
    /// Frames from a shot to the next, a charge included
    pub shot_frames: f32,
    /// A shot's share of the tank
    pub ink: f32,
    /// How it is fired
    pub fire: Fire,
    /// Frames ZR is held for a full charge
    pub charge_frames: u64,
    /// Frames a splatling's shots go on after a charge let go
    pub burst_frames: u64,
    /// A shot's speed going straight, units a frame
    pub speed: f32,
    /// Its frames going straight
    pub straight_frames: u32,
    /// The cap on its speed as it starts to brake
    pub end_speed: f32,
}

impl Weapon {
    /// The Splattershot, as measured
    pub const SPLATTERSHOT: Self = Self {
        reach: REACH,
        damage: SHOT_DAMAGE,
        damage_min: SHOT_DAMAGE_MIN,
        shot_frames: SHOT_FRAMES,
        ink: SHOT_INK,
        fire: Fire::Hold,
        charge_frames: 0,
        burst_frames: 0,
        speed: SHOT_SPEED,
        straight_frames: STRAIGHT_FRAMES,
        end_speed: BRAKE_CAP,
    };

    /// A row of the weapons' table
    fn of_json(row: &serde_json::Value) -> Option<(u16, Self)> {
        let number = |name: &str| row[name].as_f64().map(|v| v as f32);
        Some((
            u16::try_from(row["id"].as_u64()?).ok()?,
            Self {
                reach: number("reach")?,
                damage: number("damage")?,
                damage_min: number("damage_min").or(number("damage"))?,
                shot_frames: number("shot_frames")?.max(1.0),
                ink: number("ink")?,
                fire: match row["fire"].as_str()? {
                    "hold" => Fire::Hold,
                    "tap" => Fire::Tap,
                    "charge" => Fire::Charge,
                    _ => return None,
                },
                charge_frames: row["charge_frames"].as_u64().unwrap_or(0),
                burst_frames: row["burst_frames"].as_u64().unwrap_or(0),
                speed: number("speed")?,
                straight_frames: row["straight_frames"].as_u64()? as u32,
                end_speed: number("end_speed")?,
            },
        ))
    }
}

/// The Splattershot's main id, whose row of the table gives way to what was measured
const SPLATTERSHOT_ID: u16 = 20040;
/// The weapons' table, by main id
static TABLE: OnceLock<HashMap<u16, Weapon>> = OnceLock::new();

std::thread_local! {
    /// The weapon of the player this thread plays: a room hands out one a wave, and a Brain and its look ahead go with one player
    static CURRENT: Cell<Weapon> = const { Cell::new(Weapon::SPLATTERSHOT) };
}

/// Load the weapons' table from its file; a later call changes nothing
pub fn load_table(path: &std::path::Path) -> anyhow::Result<usize> {
    let text = std::fs::read_to_string(path)?;
    let json: serde_json::Value = serde_json::from_str(&text)?;
    let table: HashMap<u16, Weapon> = json["weapons"]
        .as_array()
        .map(|rows| rows.iter().filter_map(Weapon::of_json).collect())
        .unwrap_or_default();
    let n = table.len();
    let _ = TABLE.set(table);
    Ok(n)
}

/// The player's main weapon is this one now: one without a row reads as it did, as does an id not read
pub fn hold_weapon(main: u16) {
    if main == SPLATTERSHOT_ID {
        CURRENT.set(Weapon::SPLATTERSHOT);
    } else if let Some(weapon) = TABLE.get().and_then(|t| t.get(&main)) {
        CURRENT.set(*weapon);
    }
}

/// The weapon held
pub fn weapon() -> Weapon {
    CURRENT.get()
}

/// A test's way to hold a weapon
#[cfg(test)]
pub(crate) fn hold_for_test(weapon: Weapon) {
    CURRENT.set(weapon);
}

/// How far along its line a shot of the weapon held reaches
pub fn reach() -> f32 {
    weapon().reach
}

/// How far it does its full damage
pub fn full_damage() -> f32 {
    reach() * FULL_DAMAGE / REACH
}

/// How far it flies straight
pub fn straight() -> f32 {
    let w = weapon();
    w.speed * w.straight_frames as f32
}

/// A shot's damage
pub fn shot_damage() -> f32 {
    weapon().damage
}

/// A shot's damage past where it does its full damage, as a share of that
pub fn far_damage_share() -> f32 {
    let w = weapon();
    (w.damage_min / w.damage.max(1.0)).clamp(0.0, 1.0)
}

/// Frames from a shot to the next
pub fn shot_frames() -> f32 {
    weapon().shot_frames
}

/// A shot's share of the tank
pub fn shot_ink() -> f32 {
    weapon().ink
}

/// A shot leaves this far over the feet (F)
pub const MUZZLE_UP: f32 = 1.10;
/// And this far to the right of them (F)
pub const MUZZLE_RIGHT: f32 = 0.24;
/// The elevation of a shot with `aim_pitch` 0, degrees (F)
pub const ELEVATION_AT_ZERO: f32 = 5.0;
/// Degrees of elevation per unit of `aim_pitch` (F, 20 shots from -0.06 to 0.41)
pub const ELEVATION_PER_PITCH: f32 = 72.89;
/// How far along its line a shot is taken to reach (F: it falls away quickly after this)
const REACH: f32 = 11.8;
/// The elevations a lob is looked for between, and in what steps, degrees
const LOB_LOWEST: f32 = -30.0;
const LOB_HIGHEST: f32 = 70.0;
const LOB_STEP: f32 = 1.0;
/// How far it does its full damage: past the straight part it falls off (read from the game's table)
const FULL_DAMAGE: f32 = 9.5;
/// A shot's damage at that and the frames between shots (F)
const SHOT_DAMAGE: f32 = 360.0;
/// And past it (S: the game's `ValueMin`)
const SHOT_DAMAGE_MIN: f32 = 300.0;
/// A shot's share of the tank (S: 0.92%, 10.87 s of held fire to a tank; 0.0098 was a fit)
const SHOT_INK: f32 = 0.0092;
const SHOT_FRAMES: f32 = 6.0;

/// Along the line of fire, the distance flown and how far it has fallen under that line (F, the same
/// at elevations 5 and 30): 0 frames on, 2 frames on, and so on from the straight part's end
const FALL: [(f32, f32); 9] = [
    (9.24, 0.0),
    (10.81, 0.19),
    (11.45, 0.49),
    (11.86, 0.85),
    (12.24, 1.25),
    (12.6, 1.7),
    (12.95, 2.23),
    (13.3, 2.77),
    (13.6, 3.36),
];

/// The elevation of a shot at an `aim_pitch`, degrees
pub fn elevation_of(pitch: f32) -> f32 {
    ELEVATION_AT_ZERO + ELEVATION_PER_PITCH * pitch
}

/// The `aim_pitch` of a shot at an elevation in degrees
pub fn pitch_of(elevation: f32) -> f32 {
    (elevation - ELEVATION_AT_ZERO) / ELEVATION_PER_PITCH
}

/// How far a shot has fallen under its line once it has flown this far along it
pub fn drop_at(along: f32) -> f32 {
    // Measured on the Splattershot, whose straight part it starts from: another's, from its own
    let along = along - (straight() - FALL[0].0);
    if along <= FALL[0].0 {
        return 0.0;
    }
    for w in FALL.windows(2) {
        if along <= w[1].0 {
            let t = (along - w[0].0) / (w[1].0 - w[0].0);
            return w[0].1 + t * (w[1].1 - w[0].1);
        }
    }
    FALL[FALL.len() - 1].1
}

/// Frames a shot takes to fly this far along its line
pub fn flight_frames(along: f32) -> f32 {
    let held = weapon();
    let frames = held.straight_frames as f32;
    if along <= straight() {
        return along / held.speed;
    }
    let along = along - (straight() - FALL[0].0);
    for (i, w) in FALL.windows(2).enumerate() {
        if along <= w[1].0 {
            let t = (along - w[0].0) / (w[1].0 - w[0].0);
            return frames + 2.0 * (i as f32 + t);
        }
    }
    frames + 2.0 * (FALL.len() - 1) as f32
}

/// A shot's speed along its line while it flies straight, units a frame (F: the game's asset says 2.266, what
/// was measured is what is used)
const SHOT_SPEED: f32 = 2.31;
/// The game's laws of a shot once it stops going straight (S, Codex's reading of `BulletSimple`, against [`FALL`]
/// within 0.05 at elevation 5 for its 20 frames): Brake's cap on the speed, its keep and gravity a frame, what
/// ends it, then Free's keep and gravity
const BRAKE_CAP: f32 = 1.493;
const BRAKE_KEEP: f32 = 0.64;
const BRAKE_GRAVITY: f32 = 0.07;
const BRAKE_ENDS_Y: f32 = -0.15;
const BRAKE_ENDS_ALONG: f32 = 0.2355;
const BRAKE_MOST: u32 = 4;
const FREE_KEEP: f32 = 0.98;
const FREE_GRAVITY: f32 = 0.016;
/// Frames of a shot's flight that are looked at
const FLIGHT_FRAMES: u32 = 60;
/// Its frames going straight (S, F)
const STRAIGHT_FRAMES: u32 = 4;

/// Where a shot is frame by frame, `(along the ground, over the muzzle)`, at an elevation in degrees: straight for 4
/// frames, then braking, then falling with drag, so that from high up it comes down nearly straight
pub fn flight(elevation: f32) -> impl Iterator<Item = (f32, f32)> {
    let (sin, cos) = elevation.to_radians().sin_cos();
    let (mut x, mut y) = (0.0f32, 0.0f32);
    let held = weapon();
    let (mut vx, mut vy) = (held.speed * cos, held.speed * sin);
    // Brake's frames so far; none once it is falling free
    let mut brake = Some(0u32);
    (1..=FLIGHT_FRAMES).map(move |frame| {
        if frame > held.straight_frames {
            match brake {
                Some(k) => {
                    if k == 0 {
                        (vx, vy) = (held.end_speed * cos, held.end_speed * sin);
                    }
                    let (bx, by) = (vx * BRAKE_KEEP, vy * BRAKE_KEEP - BRAKE_GRAVITY);
                    if by < BRAKE_ENDS_Y && (bx < BRAKE_ENDS_ALONG || k >= BRAKE_MOST) {
                        // The update it ends in is Brake up to the last threshold crossed, Free after that
                        let on_y = if vy < BRAKE_ENDS_Y {
                            0.0
                        } else {
                            ((BRAKE_ENDS_Y - vy) / (by - vy)).min(1.0)
                        };
                        let on_x = if vx >= BRAKE_ENDS_ALONG {
                            ((BRAKE_ENDS_ALONG - vx) / (bx - vx)).min(1.0)
                        } else {
                            0.0
                        };
                        let t = on_y.max(if k > BRAKE_MOST { 0.0 } else { on_x });
                        let (mx, my) = (vx + (bx - vx) * t, vy + (by - vy) * t);
                        vx = mx + (mx * FREE_KEEP - mx) * (1.0 - t);
                        vy = my + (my * FREE_KEEP - FREE_GRAVITY - my) * (1.0 - t);
                        brake = None;
                    } else {
                        (vx, vy) = (bx, by);
                        brake = Some(k + 1);
                    }
                }
                None => {
                    vx *= FREE_KEEP;
                    vy = vy * FREE_KEEP - FREE_GRAVITY;
                }
            }
        }
        x += vx;
        y += vy;
        (x, y)
    })
}

/// How far along the ground a shot comes down at most from a muzzle this far over it, by the flight's law: higher up, the fall carries
/// it further
pub fn ground_reach(over: f32) -> f32 {
    reach_over(-over)
}

/// The heights over the muzzle [`reach_over`] keeps a reach for, and the step between them
const REACH_LOWEST: f32 = -30.0;
const REACH_HIGHEST: f32 = 15.0;
const REACH_STEP: f32 = 0.25;

std::thread_local! {
    /// [`reach_over`]'s table for the weapon it was made for
    static REACH_TABLE: core::cell::RefCell<Option<(Weapon, Vec<f32>)>> = const { core::cell::RefCell::new(None) };
}

/// How far along the ground a shot gets at most to a height this far over the muzzle, by the flight's law at any elevation a pitch
/// takes: where it comes down through that height. A shot does not stop at [`reach`]: past its straight part it falls, from high
/// ground further along (every shooter's ink truly lands a little past its listed range, and the range must at least be right).
/// Never less than [`reach`], which is how far the game's table has it going along its line
pub fn reach_over(up: f32) -> f32 {
    let held = weapon();
    REACH_TABLE.with(|t| {
        let mut t = t.borrow_mut();
        if t.as_ref().is_none_or(|(w, _)| *w != held) {
            let n = ((REACH_HIGHEST - REACH_LOWEST) / REACH_STEP) as usize + 1;
            let ups: Vec<f32> = (0..n)
                .map(|i| REACH_LOWEST + i as f32 * REACH_STEP)
                .collect();
            let mut most = vec![0.0f32; n];
            let (lo, hi) = (
                elevation_of(-1.0).ceil() as i32,
                elevation_of(1.0).floor() as i32,
            );
            for e in lo..=hi {
                let mut last = (0.0f32, 0.0f32);
                for (x, y) in flight(e as f32) {
                    // Every height this frame's stretch comes down through
                    if y < last.1 {
                        for (k, up) in ups.iter().enumerate() {
                            if *up <= last.1 && *up >= y {
                                let s = (last.1 - up) / (last.1 - y).max(1e-4);
                                most[k] = most[k].max(last.0 + (x - last.0) * s);
                            }
                        }
                    }
                    last = (x, y);
                }
            }
            *t = Some((held, most));
        }
        let most = &t.as_ref().expect("made").1;
        let at = ((up - REACH_LOWEST) / REACH_STEP).clamp(0.0, (most.len() - 1) as f32);
        let (i, s) = (at.floor() as usize, at.fract());
        let r = most[i] + (most[(i + 1).min(most.len() - 1)] - most[i]) * s;
        // The table's own reach along the line, on the ground under it, for what the law has short (a roller's, a brush's)
        r.max(flat_reach(held.reach, up))
    })
}

/// Whether a shot from feet here gets to a point, within a radius of it: by [`reach_over`] for its height
pub fn reaches(feet: [f32; 3], point: [f32; 3], radius: f32) -> bool {
    flat(feet, point) <= reach_over(point[1] - (feet[1] + MUZZLE_UP)) + radius
}

/// How far over or under a point a shot fired at a pitch from a muzzle passes it, by its flight: what says whether the aim is on, for a shot
/// that falls passes a point the line of the aim does not (with the aim on what a shot would hit, the gun fires and does not hold back)
pub fn passes_off(muzzle: [f32; 3], point: [f32; 3], pitch: f32) -> f32 {
    let rho = (point[0] - muzzle[0]).hypot(point[2] - muzzle[2]);
    height_at(elevation_of(pitch), rho)
        .map_or(f32::INFINITY, |h| (h - (point[1] - muzzle[1])).abs())
}

/// How high over the muzzle a shot at an elevation is when it has come this far along the ground; None if it never gets that far
fn height_at(elevation: f32, along: f32) -> Option<f32> {
    let mut from = (0.0f32, 0.0f32);
    for to in flight(elevation) {
        if to.0 >= along {
            let t = (along - from.0) / (to.0 - from.0).max(1e-4);
            return Some(from.1 + t * (to.1 - from.1));
        }
        from = to;
    }
    None
}

/// The lowest elevation, of those a pitch takes, whose flight passes through a point this far along the ground and this far over the
/// muzzle, degrees, from a guess at it; else the elevation that passes nearest under it and by how much under
fn elevation_through(along: f32, up: f32, guess: f32) -> (f32, f32) {
    const STEP: f32 = 1.0;
    let (lo, hi) = (elevation_of(-1.0), elevation_of(1.0));
    let off = |e: f32| height_at(e, along).map_or(f32::NEG_INFINITY, |h| h - up);
    let mut e = guess.clamp(lo, hi);
    let mut at = off(e);
    // Down to the first that passes under, so that the crossing found is the low one
    while at >= 0.0 && e > lo {
        let next = (e - STEP).max(lo);
        let below = off(next);
        if below < 0.0 {
            let s = below / (below - at);
            return (next + (e - next) * s, 0.0);
        }
        (e, at) = (next, below);
    }
    if at >= 0.0 {
        return (e, 0.0);
    }
    // Up to the first that passes over, keeping the nearest under
    let mut best = (e, -at);
    while e < hi {
        let next = (e + STEP).min(hi);
        let above = off(next);
        if above >= 0.0 {
            let s = -at / (above - at).max(1e-4);
            return (e + (next - e) * s, 0.0);
        }
        if -above < best.1 {
            best = (next, -above);
        } else if above.is_finite() && at.is_finite() && above < at {
            // Past the flight's farthest: higher only falls shorter
            break;
        }
        (e, at) = (next, above);
    }
    best
}

/// The lowest elevation whose shot comes down on a point this far along the ground and this far over the muzzle,
/// through what `clear` lets by, `clear(from, to)` being a stretch of its flight in these same terms: for what a
/// straight line does not get to, over an edge or a step between, the gun raised. None if no shot does
pub fn lob(
    along: f32,
    up: f32,
    radius: f32,
    clear: &dyn Fn((f32, f32), (f32, f32)) -> bool,
) -> Option<f32> {
    let mut best: Option<(f32, f32)> = None;
    let mut elevation = (up.atan2(along).to_degrees() + LOB_STEP).max(LOB_LOWEST);
    while elevation <= LOB_HIGHEST {
        // How far off it passes, over or under, or, coming down steeply, to one side
        let off = landing(elevation, along, clear)
            .map(|at| (at - up).abs())
            .filter(|off| *off <= radius)
            .or_else(|| {
                coming_down(elevation, up, clear)
                    .map(|at| (at - along).abs())
                    .filter(|off| *off <= radius)
            });
        match off {
            Some(off) => {
                if best.is_none_or(|(b, _)| off < b) {
                    best = Some((off, elevation));
                }
            }
            // The first band that lands is the one: the next is a steeper way to the same place
            None if best.is_some() => break,
            None => {}
        }
        elevation += LOB_STEP;
    }
    best.map(|(_, elevation)| elevation)
}

/// How far along the ground a shot is when it comes down through a height over the muzzle, if it gets there: from high up
/// it falls nearly straight, a tenth of a unit along in the time it falls a unit and a half, so that a place is met by
/// where it comes down
fn coming_down(
    elevation: f32,
    up: f32,
    clear: &dyn Fn((f32, f32), (f32, f32)) -> bool,
) -> Option<f32> {
    let mut from = (0.0, 0.0);
    for to in flight(elevation) {
        if to.1 < from.1 && from.1 >= up && to.1 <= up {
            let t = (from.1 - up) / (from.1 - to.1).max(1e-3);
            let at = from.0 + t * (to.0 - from.0);
            return clear(from, (at, up)).then_some(at);
        }
        if !clear(from, to) {
            return None;
        }
        from = to;
    }
    None
}

/// How high over the muzzle a shot is when it has come so far along the ground, if it gets there
fn landing(
    elevation: f32,
    along: f32,
    clear: &dyn Fn((f32, f32), (f32, f32)) -> bool,
) -> Option<f32> {
    let mut from = (0.0, 0.0);
    for to in flight(elevation) {
        if to.0 >= along {
            let t = (along - from.0) / (to.0 - from.0).max(1e-3);
            let at = from.1 + t * (to.1 - from.1);
            return clear(from, (along, at)).then_some(at);
        }
        if !clear(from, to) {
            return None;
        }
        from = to;
    }
    None
}

/// How to hit a point from where the player is
#[derive(Clone, Copy, Debug)]
pub struct Solution {
    /// Degrees to turn right
    pub bearing: f32,
    /// The `aim_pitch` that hits it
    pub pitch: f32,
    /// How far along the line of fire it is
    pub along: f32,
    /// The muzzle
    pub muzzle: [f32; 3],
    /// Whether a shot gets there
    pub in_reach: bool,
    /// How far under the point the nearest flight passes, 0 for one through it
    pub short: f32,
}

/// The muzzle of a player at a place looking along a ground direction
pub fn muzzle(feet: [f32; 3], forward: [f32; 2]) -> [f32; 3] {
    let right = [-forward[1], forward[0]];
    [
        feet[0] + right[0] * MUZZLE_RIGHT,
        feet[1] + MUZZLE_UP,
        feet[2] + right[1] * MUZZLE_RIGHT,
    ]
}

/// The turn and pitch that put a shot on a point. `forward` is the aim's ground direction, unit
/// length, `(x, z)`, whose right is by the game's handedness
pub fn solve(feet: [f32; 3], forward: [f32; 2], point: [f32; 3]) -> Solution {
    let m = muzzle(feet, forward);
    let d = [point[0] - m[0], point[1] - m[1], point[2] - m[2]];
    let rho = (d[0] * d[0] + d[2] * d[2]).sqrt();
    // Bearing to the right: a right turn takes a look along +z towards -x
    let cross = forward[1] * d[0] - forward[0] * d[2];
    let dot = forward[0] * d[0] + forward[1] * d[2];
    let bearing = -cross.atan2(dot).to_degrees();
    let mut along = (rho * rho + d[1] * d[1]).sqrt();
    let mut elevation = d[1].atan2(rho);
    for _ in 0..2 {
        let up = d[1] + drop_at(along);
        elevation = up.atan2(rho);
        along = (rho * rho + up * up).sqrt();
    }
    // Within the straight part and the table's reach the drop table is the shot as measured; past it the flight's law says whether any
    // elevation gets there, and at which, for the shot goes on falling past the table's reach
    let pitch = pitch_of(elevation.to_degrees());
    if along <= reach() && (-1.0..=1.0).contains(&pitch) {
        return Solution {
            bearing,
            pitch,
            along,
            muzzle: m,
            in_reach: true,
            short: 0.0,
        };
    }
    let (e, short) = elevation_through(rho, d[1], elevation.to_degrees());
    Solution {
        bearing,
        pitch: pitch_of(e),
        along,
        muzzle: m,
        in_reach: short <= 0.0,
        short,
    }
}

/// A place a shot was asked to reach: whether it stays over the ground, which only matters from far
pub fn flat_reach(along: f32, up: f32) -> f32 {
    (along * along - up * up).max(0.0).sqrt()
}

/// What firing has done to one target: frames fired at it with the aim on and how long since its HP
/// last fell. Firing at nothing is seen here, and the target is then out of bounds from this place
#[derive(Clone, Copy, Debug, Default)]
pub struct FireLog {
    /// Frames of fire since its HP last fell
    pub fired: u32,
    /// Its HP over all its receivers when last seen
    pub hp: i64,
    /// The place this was fired from
    pub from: [f32; 3],
    /// Frame until which the target is not fired at from around `from`
    pub blocked_until: u64,
    /// When it last lost HP
    pub hit_f: u64,
}

/// Frames of fire with the aim on and no HP lost, before a target counts as out of reach from here:
/// five shots
pub const NO_EFFECT_FRAMES: u32 = 30;
/// Frames such a target is left alone from about the same place
pub const BLOCKED_FRAMES: u64 = 90;
/// How far moved counts as another place
pub const ANOTHER_PLACE: f32 = 2.0;

impl FireLog {
    /// Take in what this present says of it; returns whether its HP fell
    pub fn see(&mut self, hp: i64, f: u64) -> bool {
        let fell = hp < self.hp;
        if fell {
            self.fired = 0;
            self.blocked_until = 0;
            self.hit_f = f;
        }
        self.hp = hp;
        fell
    }

    /// A present of fire at it from a place, frames long, by shots that take `flight` frames more than a straight one
    /// to get there
    pub fn fired(&mut self, df: u64, from: [f32; 3], f: u64, flight: u32) {
        if flat(self.from, from) > ANOTHER_PLACE {
            self.fired = 0;
            self.from = from;
            self.blocked_until = 0;
        }
        self.fired += df as u32;
        // Five shots, of a slower gun too: a blaster's 30 frames are one, a charger's half of one
        let shots = (5.0 * shot_frames()) as u32;
        if self.fired >= NO_EFFECT_FRAMES.max(shots) + flight {
            self.fired = 0;
            self.blocked_until = f + BLOCKED_FRAMES;
        }
    }

    /// Whether it is out of bounds from a place now
    pub fn blocked(&self, from: [f32; 3], f: u64) -> bool {
        f < self.blocked_until && flat(self.from, from) <= ANOTHER_PLACE
    }
}

/// A Splat Bomb's flight (F on four throws, `v[k+1] = r * v[k] - g`, Codex's candidate holds): air
/// resistance and gravity per frame
const BOMB_KEEP: f32 = 1.0 - 0.05866;
const BOMB_GRAVITY: f32 = 0.016;
/// A lob this near the place on the ground will do
const BOMB_SOLVED: f32 = 0.1;

/// A thrown egg against `aim_pitch`, thrown standing still (F: 28 throws of the bot's; above 0.22 the bomb's
/// launch below with 3 frames of its drag, which fits every throw measured): 2 frames after it shows, how far
/// off and how high over the feet it is, and its speeds along the ground and up
const EGG_LAUNCH: [(f32, f32, f32, f32, f32); 16] = [
    (-0.98, 1.15, 0.01, 0.158, -0.385),
    (-0.8, 1.43, -0.03, 0.279, -0.384),
    (-0.58, 2.2, 0.05, 0.567, -0.385),
    (-0.51, 2.81, 0.05, 0.774, -0.385),
    (-0.45, 3.2, 0.05, 0.9, -0.385),
    (-0.43, 3.35, 0.08, 0.96, -0.383),
    (-0.39, 3.38, 0.25, 0.972, -0.317),
    (-0.28, 3.44, 0.7, 1.005, -0.17),
    (-0.05, 3.38, 1.57, 1.002, 0.126),
    (-0.01, 3.36, 1.7, 0.994, 0.17),
    (0.22, 3.09, 2.54, 0.909, 0.42),
    (0.344, 2.96, 2.96, 0.86, 0.508),
    (0.473, 2.8, 3.43, 0.795, 0.6),
    (0.587, 2.67, 3.84, 0.734, 0.67),
    (0.704, 2.53, 4.27, 0.666, 0.734),
    (0.827, 2.39, 4.72, 0.592, 0.794),
];
/// A thrown egg's way at this `aim_pitch`: ground distance and height over the feet, frame by frame from its
/// second after it shows, with a bomb's drag and gravity, until `until` says enough
fn egg_way(pitch: f32, mut until: impl FnMut(f32, f32, u32) -> bool) {
    let at = EGG_LAUNCH
        .windows(2)
        .find(|w| pitch <= w[1].0)
        .unwrap_or(&EGG_LAUNCH[EGG_LAUNCH.len() - 2..]);
    let t = ((pitch - at[0].0) / (at[1].0 - at[0].0)).clamp(0.0, 1.0);
    let mix = |a: f32, b: f32| a + (b - a) * t;
    let (mut x, mut y) = (mix(at[0].1, at[1].1), mix(at[0].2, at[1].2));
    let (mut vh, mut vy) = (mix(at[0].3, at[1].3), mix(at[0].4, at[1].4));
    for frames in 0..EGG_FRAMES {
        if until(x, y, frames) {
            return;
        }
        vh *= BOMB_KEEP;
        vy = vy * BOMB_KEEP - BOMB_GRAVITY;
        x += vh;
        y += vy;
    }
}

/// Frames until an egg thrown at this `aim_pitch` is in a basket this far off on the ground, its height this
/// far over the feet, if it gets in
fn egg_in(pitch: f32, far: f32, up: f32, clear: &dyn Fn(f32, f32) -> bool) -> Option<u32> {
    let mut got = None;
    // From where it leaves the hand, about a shot's height over the feet, and in steps a wall can't slip between
    let mut from = (0.0, MUZZLE_UP);
    egg_way(pitch, |x, y, frames| {
        let steps = ((x - from.0).hypot(y - from.1) / EGG_LOOK_STEP)
            .ceil()
            .max(1.0) as u32;
        let free = (1..=steps).all(|k| {
            let t = k as f32 / steps as f32;
            clear(from.0 + (x - from.0) * t, from.1 + (y - from.1) * t)
        });
        from = (x, y);
        let inside = free
            && (x - far).abs() <= EGG_CATCH_ALONG
            && (up + EGG_CATCH_LOW..=up + EGG_CATCH_HIGH).contains(&y);
        if inside {
            got = Some(frames + 2);
        }
        inside || !free
    });
    got
}

/// A throw of an egg into a basket this far off on the ground, its height this far over the feet: the
/// `aim_pitch` and the frames until it is in. The lowest band of aims that get in with all their way clear,
/// `clear(along, over the feet)` being the stage's word on a point of it, a flat throw being there first, far enough
/// into the band that an aim off by [`EGG_AIM_OFF`] gets in too, or its middle if it is narrow; none if it is too
/// narrow to rely on
pub fn egg_solve(far: f32, up: f32, clear: &dyn Fn(f32, f32) -> bool) -> Option<(f32, u32)> {
    let least = EGG_LAUNCH[0].0;
    let most = EGG_LAUNCH[EGG_LAUNCH.len() - 1].0;
    let steps = ((most - least) / EGG_STEP) as u32;
    let aim = |k: u32| least + k as f32 * EGG_STEP;
    let first = (0..=steps).find(|k| egg_in(aim(*k), far, up, clear).is_some())?;
    let last = (first..=steps)
        .take_while(|k| egg_in(aim(*k), far, up, clear).is_some())
        .last()?;
    let (low, high) = (aim(first), aim(last));
    if high - low < EGG_BAND_LEAST {
        return None;
    }
    let pitch = (low + EGG_AIM_OFF).min((low + high) * 0.5);
    egg_in(pitch, far, up, clear).map(|frames| (pitch, frames))
}
/// The frames a thrown egg is followed for, the steps of aim a solution looks at, and how finely its way is looked
/// along for what is in it, units
const EGG_FRAMES: u32 = 80;
const EGG_STEP: f32 = 0.01;
const EGG_LOOK_STEP: f32 = 0.4;
/// The basket takes a thrown egg within this of its middle along the throw, and from this high to this high
/// over its height (F: gone at about 4.5 over it and 2.4 off; S: a cylinder of radius 2 and height 4), a margin kept
const EGG_CATCH_ALONG: f32 = 1.6;
const EGG_CATCH_LOW: f32 = 0.6;
const EGG_CATCH_HIGH: f32 = 4.2;
/// How far off an aim may be for the egg still to go in, and the narrowest band of aims worth a throw
const EGG_AIM_OFF: f32 = 0.04;
const EGG_BAND_LEAST: f32 = 0.03;

/// A throw's launch speed against `aim_pitch`: ground and up, a frame's drag undone (F: throws standing
/// still, in jobs up to 0.344 and in a probe to 0.827)
const BOMB_LAUNCH: [(f32, f32, f32); 10] = [
    (-0.021, 1.198, 0.228),
    (0.018, 1.179, 0.316),
    (0.144, 1.136, 0.453),
    (0.235, 1.089, 0.56),
    (0.303, 1.055, 0.623),
    (0.344, 1.031, 0.663),
    (0.473, 0.954, 0.772),
    (0.587, 0.88, 0.857),
    (0.704, 0.799, 0.934),
    (0.827, 0.71, 1.006),
];
/// The lowest and highest `aim_pitch` a throw is reckoned at: outside them nothing was measured
pub const BOMB_PITCH_LEAST: f32 = BOMB_LAUNCH[0].0;
/// See [`BOMB_PITCH_LEAST`]
pub const BOMB_PITCH_MOST: f32 = BOMB_LAUNCH[BOMB_LAUNCH.len() - 1].0;

/// A throw's launch speed, ground and up, at an `aim_pitch`
pub fn bomb_launch(pitch: f32) -> (f32, f32) {
    let pitch = pitch.clamp(BOMB_PITCH_LEAST, BOMB_PITCH_MOST);
    let at = BOMB_LAUNCH
        .windows(2)
        .find(|w| pitch <= w[1].0)
        .unwrap_or(&BOMB_LAUNCH[BOMB_LAUNCH.len() - 2..]);
    let t = (pitch - at[0].0) / (at[1].0 - at[0].0);
    (
        at[0].1 + (at[1].1 - at[0].1) * t,
        at[0].2 + (at[1].2 - at[0].2) * t,
    )
}

/// Where a bomb thrown at an `aim_pitch` is, by frames after it leaves: ground distance and height
/// over the muzzle
pub fn bomb_at(pitch: f32, frames: u32) -> (f32, f32) {
    let (mut vh, mut vy) = bomb_launch(pitch);
    let (mut x, mut y) = (0.0, 0.0);
    for _ in 0..frames {
        vh *= BOMB_KEEP;
        vy = vy * BOMB_KEEP - BOMB_GRAVITY;
        x += vh;
        y += vy;
    }
    (x, y)
}

/// A lob onto a place this far off on the ground and this far over the muzzle: the highest `aim_pitch`
/// whose bomb comes down through that height there, and frames until it does. Coming down steeply it
/// drops into what it is thrown at from above, the height matters little and nothing is in its way (only
/// a thrower who has mastered the arc gets a bomb in): a degree of pitch moves where it lands
/// by about 0.15 (F, [`BOMB_LAUNCH`])
pub fn bomb_solve(far: f32, up: f32) -> Option<(f32, u32)> {
    let steps = ((BOMB_PITCH_MOST - BOMB_PITCH_LEAST) / 0.005) as u32;
    (0..=steps).find_map(|k| {
        let pitch = BOMB_PITCH_MOST - k as f32 * 0.005;
        let (mut vh, mut vy) = bomb_launch(pitch);
        let (mut x, mut y) = (0.0f32, 0.0f32);
        for n in 1..=120u32 {
            vh *= BOMB_KEEP;
            vy = vy * BOMB_KEEP - BOMB_GRAVITY;
            x += vh;
            y += vy;
            if vy < 0.0 && y <= up {
                return ((x - far).abs() < BOMB_SOLVED).then_some((pitch, n));
            }
        }
        None
    })
}

#[cfg(test)]
mod egg_tests {
    use super::*;

    #[test]
    fn an_egg_from_a_fish_sticks_top_goes_low_and_from_the_ground_flat() {
        // Off a Fish Stick, 10.4 off and 10 over the basket: F, -0.48 and -0.58 banked, -0.28 and -0.81 not
        let (pitch, frames) = egg_solve(10.4, -10.0, &|_, _| true).unwrap();
        assert!((-0.62..-0.5).contains(&pitch), "{pitch}");
        assert!(frames < 40, "{frames}");
        // From the low ground, the basket 2.5 over the feet: a little up; beyond a throw's reach, none
        let (pitch, _) = egg_solve(16.0, 2.5, &|_, _| true).unwrap();
        assert!((0.1..0.3).contains(&pitch), "{pitch}");
        assert!(egg_solve(19.0, 2.5, &|_, _| true).is_none());
        assert!(egg_solve(30.0, 2.0, &|_, _| true).is_none());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_elevation_is_a_line_in_the_pitch() {
        assert!((elevation_of(0.342) - 29.93).abs() < 0.1);
        assert!((pitch_of(elevation_of(-0.3)) + 0.3).abs() < 1e-4);
    }

    #[test]
    fn the_flight_is_what_was_measured_at_a_low_elevation() {
        let tan = 5f32.to_radians().tan();
        let path: Vec<(f32, f32)> = flight(5.0).collect();
        for (i, (along, drop)) in FALL.iter().enumerate() {
            let (x, y) = path[3 + 2 * i];
            assert!((x.hypot(y) - along).abs() < 0.2, "{i}: {x} {y}");
            assert!((x * tan - y - drop).abs() < 0.06, "{i}: {x} {y}");
        }
    }

    #[test]
    fn a_lob_goes_over_a_wall_between_and_comes_down_on_the_far_side() {
        // A wall 2 high at 9 to 10 along, the target on the ground 1.1 under the muzzle at 12
        let clear = |a: (f32, f32), b: (f32, f32)| {
            (0..=8).all(|k| {
                let t = k as f32 / 8.0;
                let (x, y) = (a.0 + (b.0 - a.0) * t, a.1 + (b.1 - a.1) * t);
                !((9.0..10.0).contains(&x) && y < 1.0)
            })
        };
        let e = lob(12.0, -0.6, 0.8, &clear).expect("a shot gets there");
        let path: Vec<(f32, f32)> = flight(e).collect();
        let over = path.iter().find(|q| q.0 >= 9.0).unwrap();
        assert!(over.1 >= 1.0, "{e}: {path:?}");
        // Over the muzzle by more than anything gets to: none
        assert!(lob(4.0, 25.0, 1.0, &clear).is_none());
    }

    #[test]
    fn the_fall_starts_after_the_straight_part() {
        assert_eq!(drop_at(5.0), 0.0);
        assert!((drop_at(10.81) - 0.19).abs() < 1e-4);
        assert!(flight_frames(4.62) < 2.1);
    }

    #[test]
    fn a_point_ahead_needs_no_turn_and_its_level_reads_true() {
        // Looking along +z: the muzzle sits to the right, -x
        let s = solve([0.0, 0.0, 0.0], [0.0, 1.0], [-0.24, 1.1, 8.0]);
        assert!(s.bearing.abs() < 0.1, "{}", s.bearing);
        assert!((s.pitch - pitch_of(0.0)).abs() < 0.01, "{}", s.pitch);
        assert!(s.in_reach);
    }

    #[test]
    fn a_point_to_the_right_turns_right() {
        let s = solve([0.0, 0.0, 0.0], [0.0, 1.0], [-5.0, 1.1, 5.0]);
        assert!(s.bearing > 30.0, "{}", s.bearing);
    }

    #[test]
    fn a_shot_at_nothing_for_long_blocks_the_target_from_there_only() {
        let mut log = FireLog::default();
        log.see(1000, 0);
        log.fired(40, [1.0, 0.0, 1.0], 100, 0);
        assert!(log.blocked([1.0, 0.0, 1.0], 120));
        assert!(!log.blocked([6.0, 0.0, 1.0], 120));
        log.see(640, 130);
        assert!(!log.blocked([1.0, 0.0, 1.0], 131));
    }

    #[test]
    fn from_a_jump_s_top_shots_come_down_further_along_the_ground() {
        let feet = ground_reach(MUZZLE_UP);
        let top = ground_reach(MUZZLE_UP + 1.2);
        assert!(feet > reach() && top > feet + 0.5, "{feet} {top}");
    }

    #[test]
    fn a_shot_goes_on_falling_past_the_table_s_reach_and_from_high_ground_further() {
        hold_for_test(Weapon::SPLATTERSHOT);
        for up in [3.0f32, 1.0, 0.0, -0.5, -1.1, -2.5, -4.0, -6.0] {
            eprintln!("up {up}: {:.2}", reach_over(up));
        }
        let level = reach_over(0.6 - MUZZLE_UP);
        let below = reach_over(0.6 - MUZZLE_UP - 3.0);
        assert!(level > reach() && below > level + 1.0, "{level} {below}");
        // From a platform 3 up a body 13 off on the ground below: no line of 11.72 gets there, the shot's fall does
        let s = solve([0.0, 3.0, 0.0], [0.0, 1.0], [-0.24, 0.6, 13.0]);
        assert!(s.in_reach && s.short == 0.0, "{s:?}");
        let h = height_at(
            elevation_of(s.pitch),
            flat([-0.24, 0.0, 0.0], [-0.24, 0.0, 13.0]),
        )
        .unwrap();
        assert!((h - (0.6 - 4.1)).abs() < 0.05, "{h}");
        // And on the level, far past it, nothing does
        let far = solve([0.0; 3], [0.0, 1.0], [-0.24, 0.6, 18.0]);
        assert!(!far.in_reach && far.short > 0.0, "{far:?}");
    }

    #[test]
    fn a_bomb_reaches_what_a_throw_asks() {
        let (pitch, frames) = bomb_solve(12.5, 3.0).unwrap();
        let (x, y) = bomb_at(pitch, frames);
        assert!((x - 12.5).abs() < 0.2, "{x}");
        assert!((y - 3.0).abs() < 0.4, "{y}");
        assert!(pitch > 0.5, "{pitch}");
    }

    #[test]
    fn a_row_of_the_table_reads_and_what_goes_by_it_follows() {
        let row = serde_json::json!({"id": 22010, "reach": 24.0, "damage": 3000, "shot_frames": 67, "ink": 0.18,
            "fire": "charge", "charge_frames": 60, "burst_frames": 0, "speed": 4.8, "straight_frames": 5, "end_speed": 0.0});
        let (id, charger) = Weapon::of_json(&row).unwrap();
        assert_eq!(id, 22010);
        assert_eq!(charger.fire, Fire::Charge);
        hold_for_test(charger);
        assert!(solve([0.0; 3], [0.0, 1.0], [0.0, 1.1, 20.0]).in_reach);
        assert!(!solve([0.0; 3], [0.0, 1.0], [0.0, 1.1, 30.0]).in_reach);
        assert_eq!(drop_at(20.0), 0.0);
        assert!((flight_frames(9.6) - 2.0).abs() < 0.01);
        hold_for_test(Weapon::SPLATTERSHOT);
        assert!(!solve([0.0; 3], [0.0, 1.0], [0.0, 1.1, 20.0]).in_reach);
    }

    #[test]
    fn five_shots_of_a_slow_gun_are_what_says_a_target_cannot_be_hit() {
        hold_for_test(Weapon {
            shot_frames: 50.0,
            ..Weapon::SPLATTERSHOT
        });
        let mut log = FireLog::default();
        log.fired(100, [0.0; 3], 100, 0);
        assert!(!log.blocked([0.0; 3], 101));
        log.fired(150, [0.0; 3], 250, 0);
        assert!(log.blocked([0.0; 3], 251));
        hold_for_test(Weapon::SPLATTERSHOT);
    }
}
