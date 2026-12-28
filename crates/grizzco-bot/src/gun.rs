//! Where a shot goes, and whether it did anything.
//!
//! Measured on shots fired in the game: a Splattershot's shot starts [`MUZZLE_UP`] over the feet and [`MUZZLE_RIGHT`] to the right, along the
//! player's `aim` bearing, at an elevation of `5.0 + 72.89 * aim_pitch` degrees (`aim_pitch` is no sine:
//! [`elevation_of`]). It flies straight a few units in 4 frames, brakes hard, and then falls
//! at the same pace whatever its elevation ([`drop_at`], [`flight`]).
//!
//! Other weapons, from a table of the game's parameters ([`Weapon`], [`load_table`]): the same laws at their own speeds, straight frames and
//! reach, as near as those laws go. Measured is the Splattershot only. The reach of shooters, dualies, blasters, splatlings and chargers
//! comes straight from their flight's parameters; rollers' from their damage's distances; brushes', sloshers', brellas', stringers' and
//! splatanas' are rougher. No class's spread or a blaster's blast or a slosher's arc is in the mind.

use crate::geom::Hyp;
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

/// What a main weapon does, in the terms the decisions need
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
pub(crate) const SPLATTERSHOT_ID: u16 = 20040;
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

/// A shot leaves this far over the feet
pub const MUZZLE_UP: f32 = 1.10;
/// And this far to the right of them
pub const MUZZLE_RIGHT: f32 = 0.24;
/// The elevation of a shot with `aim_pitch` 0, degrees
pub const ELEVATION_AT_ZERO: f32 = 5.0;
/// Degrees of elevation per unit of `aim_pitch`
pub const ELEVATION_PER_PITCH: f32 = 72.89;
/// How far along its line a shot is taken to reach
const REACH: f32 = 11.8;
/// The elevations a lob is looked for between, and in what steps, degrees
const LOB_LOWEST: f32 = -30.0;
const LOB_HIGHEST: f32 = 70.0;
const LOB_STEP: f32 = 1.0;
/// How far it does its full damage: past the straight part it falls off (read from the game's table)
const FULL_DAMAGE: f32 = 9.5;
/// A shot's damage at that and the frames between shots
const SHOT_DAMAGE: f32 = 360.0;
/// And past it
const SHOT_DAMAGE_MIN: f32 = 300.0;
/// A shot's share of the tank
const SHOT_INK: f32 = 0.0092;
const SHOT_FRAMES: f32 = 6.0;

/// Along the line of fire, the distance flown and how far it has fallen under that line: 0 frames
/// on, 2 frames on, and so on from the straight part's end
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

/// A shot's speed along its line while it flies straight, units a frame
const SHOT_SPEED: f32 = 2.31;
/// The game's laws of a shot once it stops going straight: Brake's cap on the speed, its keep and
/// gravity a frame, what ends it, then Free's keep and gravity
pub(crate) const BRAKE_CAP: f32 = 1.493;
pub(crate) const BRAKE_KEEP: f32 = 0.64;
pub(crate) const BRAKE_GRAVITY: f32 = 0.07;
pub(crate) const BRAKE_ENDS_Y: f32 = -0.15;
pub(crate) const BRAKE_ENDS_ALONG: f32 = 0.2355;
pub(crate) const BRAKE_MOST: u32 = 4;
pub(crate) const FREE_KEEP: f32 = 0.98;
pub(crate) const FREE_GRAVITY: f32 = 0.016;
/// Frames of a shot's flight that are looked at
const FLIGHT_FRAMES: u32 = 60;
/// Its frames going straight
pub(crate) const STRAIGHT_FRAMES: u32 = 4;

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
    let rho = (point[0] - muzzle[0]).hyp(point[2] - muzzle[2]);
    height_at(elevation_of(pitch), rho)
        .map_or(f32::INFINITY, |h| (h - (point[1] - muzzle[1])).abs())
}

/// How high over the muzzle a shot at an elevation is when it has come this far along the ground; None if it never gets that far
fn height_at(elevation: f32, along: f32) -> Option<f32> {
    // How many times its last frame's way a shot still goes at the most, by the frames left: past its straight ones no frame's way is more than
    // [`FREE_KEEP`] of the one before
    const REST: [f32; FLIGHT_FRAMES as usize] = {
        let mut rest = [0.0; FLIGHT_FRAMES as usize];
        let mut k = 1;
        while k < rest.len() {
            rest[k] = (rest[k - 1] + 1.0) * FREE_KEEP * 1.0001;
            k += 1;
        }
        rest
    };
    let slows = weapon().straight_frames as usize + 1;
    let mut from = (0.0f32, 0.0f32);
    for (k, to) in flight(elevation).enumerate() {
        if to.0 >= along {
            let t = (along - from.0) / (to.0 - from.0).max(1e-4);
            return Some(from.1 + t * (to.1 - from.1));
        }
        if k > slows && to.0 + (to.0 - from.0) * REST[REST.len() - 1 - k] + 1e-3 < along {
            return None;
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
    let mut free = Free { clear, stopped: 0 };
    let mut path = [(0.0, 0.0); FLIGHT_FRAMES as usize + 1];
    // The pitches since the best that land no nearer: whether the stage lets them by matters only once one after them does
    let mut worse: Vec<f32> = Vec::new();
    while elevation <= LOB_HIGHEST {
        let at = landings(elevation, along, up, radius, &mut path);
        let nearest = at.iter().flatten().map(|l| l.off).reduce(f32::min);
        match (nearest, best) {
            (None, None) => {}
            // The first band that lands is the one: the next is a steeper way to the same place
            (None, Some(_)) => break,
            (Some(off), Some((b, _))) if off >= b => worse.push(elevation),
            _ => {
                for e in worse.drain(..) {
                    let mut path = path;
                    let at = landings(e, along, up, radius, &mut path);
                    if free.first(&at, &path).is_none() {
                        return best.map(|(_, elevation)| elevation);
                    }
                }
                match free.first(&at, &path) {
                    Some(off) if best.is_none_or(|(b, _)| off < b) => best = Some((off, elevation)),
                    None if best.is_some() => break,
                    _ => {}
                }
            }
        }
        elevation += LOB_STEP;
    }
    best.map(|(_, elevation)| elevation)
}

/// Frames a shot at an elevation takes to come down through a height over the muzzle, if it gets
/// there: a lob's, which goes up first and so comes down later than a straight shot to the same
/// place; `flight_frames` is the straight shot's
pub fn lob_frames(elevation: f32, up: f32) -> Option<f32> {
    let mut from = (0.0f32, 0.0f32);
    for (k, to) in flight(elevation).enumerate() {
        if to.1 < from.1 && from.1 >= up && to.1 <= up {
            let t = (from.1 - up) / (from.1 - to.1).max(1e-3);
            return Some(k as f32 + t);
        }
        from = to;
    }
    None
}

/// Where a flight lands: how far off the point, the last frame of its path before it and its place there
#[derive(Clone, Copy)]
struct Landing {
    off: f32,
    k: usize,
    end: (f32, f32),
}

/// Where a flight goes over the point's place along the ground, and where it comes down through the point's height, each if it is within
/// the width of the point; its path by frames up to them
fn landings(
    elevation: f32,
    along: f32,
    up: f32,
    radius: f32,
    path: &mut [(f32, f32); FLIGHT_FRAMES as usize + 1],
) -> [Option<Landing>; 2] {
    let (mut over, mut down) = (None, None);
    let mut passed = false;
    // Over a rounding's worth
    let past = radius + 1e-3;
    for (k, to) in flight(elevation).enumerate() {
        let from = path[k];
        // It goes on along the ground, and down once it goes down: farther past the point, or under it, than the width it lands no more
        if passed && from.0 > along + past || !passed && to.1 < from.1 && from.1 < up - past {
            break;
        }
        if !passed && to.0 >= along {
            let t = (along - from.0) / (to.0 - from.0).max(1e-3);
            let at = from.1 + t * (to.1 - from.1);
            let off = (at - up).abs();
            over = (off <= radius).then_some(Landing {
                off,
                k,
                end: (along, at),
            });
            passed = true;
        }
        if down.is_none() && to.1 < from.1 && from.1 >= up && to.1 <= up {
            let t = (from.1 - up) / (from.1 - to.1).max(1e-3);
            let at = from.0 + t * (to.0 - from.0);
            down = Some(Landing {
                off: (at - along).abs(),
                k,
                end: (at, up),
            });
        }
        if passed && down.is_some() {
            break;
        }
        path[k + 1] = to;
    }
    [over, down.filter(|l| l.off <= radius)]
}

/// Whether the stage lets a flight by
struct Free<'a> {
    clear: &'a dyn Fn((f32, f32), (f32, f32)) -> bool,
    /// The stretch it stopped the last one in, looked at first: it mostly stops the next one too
    stopped: usize,
}

impl Free<'_> {
    /// How far off the point it lands at the first of its landings it gets to
    fn first(&mut self, at: &[Option<Landing>; 2], path: &[(f32, f32)]) -> Option<f32> {
        let mut on = at.iter().flatten();
        on.find(|l| self.to(&path[..=l.k], l.end)).map(|l| l.off)
    }

    fn to(&mut self, path: &[(f32, f32)], end: (f32, f32)) -> bool {
        let clear = |k: usize| (self.clear)(path[k], path.get(k + 1).copied().unwrap_or(end));
        if self.stopped < path.len() && !clear(self.stopped) {
            return false;
        }
        let stops = (0..path.len()).find(|k| *k != self.stopped && !clear(*k));
        if let Some(k) = stops {
            self.stopped = k;
        }
        stops.is_none()
    }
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

/// A Splat Bomb's flight (`v[k+1] = r * v[k] - g`): air
/// resistance and gravity per frame
pub(crate) const BOMB_KEEP: f32 = 1.0 - 0.05866;
pub(crate) const BOMB_GRAVITY: f32 = 0.016;
/// A lob this near the place on the ground will do
const BOMB_SOLVED: f32 = 0.1;

/// A thrown egg against `aim_pitch`, thrown standing still: 2 frames after it shows, how far off
/// and how high over the feet it is, and its speeds along the ground and up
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
/// How the feet go as A is pressed, for a throw on the move: their speed along the throw, the
/// height they rise by and their speed up as the egg leaves, and the ground they cover till then.
/// The feet go on as they were till the egg leaves, [`EGG_LEAVES`] frames after A, and the egg
/// takes their speed
#[derive(Clone, Copy, Debug, Default)]
pub struct Going {
    pub along: f32,
    pub rise: f32,
    pub up: f32,
    /// The speed along the egg takes from them, which the jump's slowing takes from `along`
    pub push: f32,
}

impl Going {
    /// A swim or a walk at a speed along the throw
    pub fn on(along: f32) -> Self {
        Self {
            along,
            push: along,
            ..Self::default()
        }
    }

    /// A swim's jump with A and B together, B held as the player holds it: 2 frames after it shows,
    /// the egg higher and faster up than a throw standing at that pitch, and slower along than the
    /// swim's speed at A
    pub fn jump(along: f32) -> Self {
        let along = along.max(crate::nav::JUMP_ALONG);
        Self {
            along,
            rise: JUMP_THROW_HIGHER - JUMP_THROW_FASTER * EGG_SHOWN,
            up: JUMP_THROW_FASTER,
            push: along - JUMP_THROW_SLOWER,
        }
    }
}

/// Frames from A to an egg leaving the hand, standing, and the two after it shows that
/// [`EGG_LAUNCH`] is at
pub(crate) const EGG_LEAVES: f32 = 11.0;
/// How much higher and faster up an egg thrown from a swim's jump is 2 frames after it shows than
/// one thrown standing, and how much slower along than the swim at A, units and units a frame
const JUMP_THROW_HIGHER: f32 = 1.69;
const JUMP_THROW_FASTER: f32 = 0.16;
const JUMP_THROW_SLOWER: f32 = 0.04;
const EGG_SHOWN: f32 = 2.0;

/// A thrown egg's way at this `aim_pitch`: ground distance and height over the feet where A was pressed, frame by frame from its
/// second after it shows, with a bomb's drag and gravity, until `until` says enough
fn egg_way(pitch: f32, going: Going, mut until: impl FnMut(f32, f32, u32) -> bool) {
    let at = EGG_LAUNCH
        .windows(2)
        .find(|w| pitch <= w[1].0)
        .unwrap_or(&EGG_LAUNCH[EGG_LAUNCH.len() - 2..]);
    let t = ((pitch - at[0].0) / (at[1].0 - at[0].0)).clamp(0.0, 1.0);
    let mix = |a: f32, b: f32| a + (b - a) * t;
    let (mut x, mut y) = (
        mix(at[0].1, at[1].1) + going.along * (EGG_LEAVES + EGG_SHOWN),
        mix(at[0].2, at[1].2) + going.rise + going.up * EGG_SHOWN,
    );
    let (mut vh, mut vy) = (
        mix(at[0].3, at[1].3) + going.push,
        mix(at[0].4, at[1].4) + going.up,
    );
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
fn egg_in(
    pitch: f32,
    going: Going,
    far: f32,
    up: f32,
    clear: &dyn Fn(f32, f32) -> bool,
) -> Option<u32> {
    // Most pitches miss even in the open. Only test the stage along a flight that
    // enters the basket, up to and including the same first frame that would catch it.
    let mut path = [(0.0, 0.0); EGG_FRAMES as usize];
    let mut caught = None;
    egg_way(pitch, going, |x, y, frames| {
        // A descending egg keeps descending. With a forward push it also
        // never comes back from beyond the basket.
        if (frames > 0 && y < up + EGG_CATCH_LOW && y < path[frames as usize - 1].1)
            || (going.push >= 0.0 && x - far > EGG_CATCH_ALONG)
        {
            return true;
        }
        path[frames as usize] = (x, y);
        if (x - far).abs() <= EGG_CATCH_ALONG
            && (up + EGG_CATCH_LOW..=up + EGG_CATCH_HIGH).contains(&y)
        {
            caught = Some(frames);
        }
        caught.is_some()
    });
    let frames = caught?;
    let mut from = (going.along * EGG_LEAVES, MUZZLE_UP + going.rise);
    for &(x, y) in &path[..=frames as usize] {
        let steps = ((x - from.0).hyp(y - from.1) / EGG_LOOK_STEP)
            .ceil()
            .max(1.0) as u32;
        for k in 1..=steps {
            let t = k as f32 / steps as f32;
            if !clear(from.0 + (x - from.0) * t, from.1 + (y - from.1) * t) {
                return None;
            }
        }
        from = (x, y);
    }
    Some(frames + 2)
}

/// A throw of an egg into a basket this far off on the ground, its height this far over the feet: the
/// `aim_pitch` and the frames until it is in. The lowest band of aims that get in with all their way clear,
/// `clear(along, over the feet)` being the stage's word on a point of it, a flat throw being there first, far enough
/// into the band that an aim off by [`EGG_AIM_OFF`] gets in too, or its middle if it is narrow; none if it is too
/// narrow to rely on
pub fn egg_solve(far: f32, up: f32, clear: &dyn Fn(f32, f32) -> bool) -> Option<(f32, u32)> {
    egg_solve_going(far, up, clear, Going::default())
}

/// The possible catch heights at each whole unit of distance, for the three
/// launches the planner tries at every place. Keep every sample that could
/// pass the horizontal test anywhere in [d, d+1]. Both endpoint comparisons
/// use the same subtraction as egg_in. No rounding of the throw itself.
fn egg_heights(going: Going, steps: u32, far: f32) -> Option<&'static [(f32, f32)]> {
    const RANGE: usize = 32;
    if !(0.0..RANGE as f32).contains(&far) {
        return None;
    }
    use crate::brain::SWIM;
    type Heights = Vec<Vec<(f32, f32)>>;
    static HEIGHTS: [OnceLock<Heights>; 3] = [const { OnceLock::new() }; 3];
    let bits = |g: Going| [g.along, g.push, g.rise, g.up].map(f32::to_bits);
    let k = [Going::default(), Going::on(SWIM), Going::jump(SWIM)]
        .iter()
        .position(|g| bits(*g) == bits(going))?;
    let rows = HEIGHTS[k].get_or_init(|| {
        let mut rows = vec![vec![(f32::INFINITY, f32::NEG_INFINITY); steps as usize + 1]; RANGE];
        for k in 0..=steps {
            egg_way(EGG_LAUNCH[0].0 + k as f32 * EGG_STEP, going, |x, y, _| {
                for (d, row) in rows.iter_mut().enumerate() {
                    if x - (d + 1) as f32 <= EGG_CATCH_ALONG && x - d as f32 >= -EGG_CATCH_ALONG {
                        let (lo, hi) = &mut row[k as usize];
                        *lo = lo.min(y);
                        *hi = hi.max(y);
                    }
                }
                false
            });
        }
        rows
    });
    Some(&rows[far as usize])
}

/// [`egg_solve`] for a throw with the feet going so as A is pressed
pub fn egg_solve_going(
    far: f32,
    up: f32,
    clear: &dyn Fn(f32, f32) -> bool,
    going: Going,
) -> Option<(f32, u32)> {
    let least = EGG_LAUNCH[0].0;
    let most = EGG_LAUNCH[EGG_LAUNCH.len() - 1].0;
    let steps = ((most - least) / EGG_STEP) as u32;
    let aim = |k: u32| least + k as f32 * EGG_STEP;
    let heights = egg_heights(going, steps, far);
    let first = (0..=steps).find(|&k| {
        if let Some(row) = heights {
            let (lo, hi) = row[k as usize];
            if hi < up + EGG_CATCH_LOW || lo > up + EGG_CATCH_HIGH {
                return false;
            }
        }
        egg_in(aim(k), going, far, up, clear).is_some()
    })?;
    // Once the low aim fits, a wider band can no longer change the pitch.
    let low = aim(first);
    let mut high = low;
    for k in first + 1..=steps {
        if high - low >= EGG_BAND_LEAST && (low + high) * 0.5 >= low + EGG_AIM_OFF {
            break;
        }
        if egg_in(aim(k), going, far, up, clear).is_none() {
            break;
        }
        high = aim(k);
    }
    if high - low < EGG_BAND_LEAST {
        return None;
    }
    let pitch = (low + EGG_AIM_OFF).min((low + high) * 0.5);
    egg_in(pitch, going, far, up, clear).map(|frames| (pitch, frames))
}
/// The frames a thrown egg is followed for, the steps of aim a solution looks at, and how finely its way is looked
/// along for what is in it, units
const EGG_FRAMES: u32 = 80;
const EGG_STEP: f32 = 0.01;
const EGG_LOOK_STEP: f32 = 0.4;
/// The basket takes a thrown egg within this of its middle along the throw, and from this high to
/// this high over its height, a margin kept
const EGG_CATCH_ALONG: f32 = 1.6;
const EGG_CATCH_LOW: f32 = 0.6;
const EGG_CATCH_HIGH: f32 = 4.2;
/// How far off an aim may be for the egg still to go in, and the narrowest band of aims worth a throw
const EGG_AIM_OFF: f32 = 0.04;
const EGG_BAND_LEAST: f32 = 0.03;

/// A throw's launch speed against `aim_pitch`: ground and up, a frame's drag undone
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

/// A lob onto a place this far off on the ground and this far over the muzzle: the highest
/// `aim_pitch` whose bomb comes down through that height there, and frames until it does. Coming
/// down steeply it drops into what it is thrown at from above, the height matters little and
/// nothing is in its way (only a thrower who has mastered the arc gets a bomb in): a degree of
/// pitch moves where it lands by about 0.15
pub fn bomb_solve(far: f32, up: f32) -> Option<(f32, u32)> {
    bomb_solve_going(far, up, 0.0, 0.0)
}

/// What the thrower's velocity at a bomb's launch adds to it, by the game's law: along the throw's
/// flat aim twice that speed, across it 1.6 times, and up four times a rising speed, at most 0.32;
/// falling adds nothing
pub const BOMB_ADD_ALONG: f32 = 2.0;
pub const BOMB_ADD_ACROSS: f32 = 1.6;
const BOMB_ADD_UP: f32 = 4.0;
const BOMB_ADD_UP_MOST: f32 = 0.32;

/// What the feet's speed up at a bomb's launch adds to its speed up
pub fn bomb_add_up(vy: f32) -> f32 {
    (BOMB_ADD_UP * vy.max(0.0)).min(BOMB_ADD_UP_MOST)
}

/// [`bomb_solve`] for a throw with the feet going at its launch, `along` their speed along the
/// throw and `vy` up: the game's addition on top of the standing launch ([`BOMB_LAUNCH`] keeps a
/// frame's drag undone, so the addition, which is to the first step's speed, is put in over that
/// drag)
pub fn bomb_solve_going(far: f32, up: f32, along: f32, vy: f32) -> Option<(f32, u32)> {
    let add = (
        BOMB_ADD_ALONG * along / BOMB_KEEP,
        bomb_add_up(vy) / BOMB_KEEP,
    );
    let steps = ((BOMB_PITCH_MOST - BOMB_PITCH_LEAST) / 0.005) as u32;
    (0..=steps).find_map(|k| {
        let pitch = BOMB_PITCH_MOST - k as f32 * 0.005;
        let (vh, vy) = bomb_launch(pitch);
        let (mut vh, mut vy) = (vh + add.0, vy + add.1);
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

/// How far a bomb's flat way turns off its flat aim `[x, z]`, radians, toward `[-z, x]`, with the feet going at `along` the aim and
/// `across` it toward `[-z, x]` as it leaves: the bomb takes 2.0 of the one and 1.6 of the other, so the aim is turned against it by as
/// much for the bomb's way to be on its target
pub fn bomb_lead(pitch: f32, along: f32, across: f32) -> f32 {
    let (vh, _) = bomb_launch(pitch);
    (BOMB_ADD_ACROSS * across).atan2(vh * BOMB_KEEP + BOMB_ADD_ALONG * along)
}

#[cfg(test)]
mod bomb_tests {
    use super::*;

    /// The farthest a bomb comes down 2 under where it leaves, over every pitch, with the feet going so along the throw at its launch
    fn farthest(along: f32, vy: f32) -> f32 {
        let steps = ((BOMB_PITCH_MOST - BOMB_PITCH_LEAST) / 0.001) as u32;
        (0..=steps)
            .map(|k| {
                let pitch = BOMB_PITCH_LEAST + k as f32 * 0.001;
                let (vh, v) = bomb_launch(pitch);
                let (mut vh, mut v) = (
                    vh + BOMB_ADD_ALONG * along / BOMB_KEEP,
                    v + bomb_add_up(vy) / BOMB_KEEP,
                );
                let (mut x, mut y) = (0.0f32, 0.0f32);
                for _ in 0..200 {
                    vh *= BOMB_KEEP;
                    v = v * BOMB_KEEP - BOMB_GRAVITY;
                    if v < 0.0 && y + v <= -2.0 {
                        return x + vh * (-2.0 - y) / v;
                    }
                    x += vh;
                    y += v;
                }
                x
            })
            .fold(0.0, f32::max)
    }

    /// A throw on the move goes as far as the game's law has it, and its solution lands where it is
    /// asked to
    #[test]
    fn a_moving_throw_goes_as_far_as_the_games_law_has_it() {
        for (along, vy, want) in [
            (0.0, 0.0, 17.25),
            (0.096, 0.0, 20.31),
            (0.192, 0.0, 23.39),
            (0.126, 0.14, 22.69),
        ] {
            let got = farthest(along, vy);
            assert!(
                (got - want).abs() < 0.5,
                "{along} {vy}: {got} against {want}"
            );
        }
        // 19 off and 1 under the muzzle: past a standing throw's reach, in a walking one's
        assert!(bomb_solve(19.0, -1.0).is_none());
        let (pitch, frames) = bomb_solve_going(19.0, -1.0, 0.1, 0.0).expect("a throw on the move");
        assert!(frames > 30 && pitch < 0.5, "{pitch} {frames}");
        // Going across at 0.1 the aim leads against it, by about 8 degrees at a lob's speed
        let lead = bomb_lead(pitch, 0.0, 0.1).to_degrees();
        assert!((5.0..12.0).contains(&lead), "{lead}");
    }
}

#[cfg(test)]
mod egg_tests {
    use super::*;

    /// Test every stretch even on a miss, and follow the first band all the way to its end.
    fn full_throw(
        far: f32,
        up: f32,
        going: Going,
        clear: &dyn Fn(f32, f32) -> bool,
    ) -> Option<(u32, u32)> {
        let caught = |pitch| {
            let mut got = None;
            let mut from = (going.along * EGG_LEAVES, MUZZLE_UP + going.rise);
            egg_way(pitch, going, |x, y, frame| {
                let n = ((x - from.0).hyp(y - from.1) / EGG_LOOK_STEP)
                    .ceil()
                    .max(1.0) as u32;
                for k in 1..=n {
                    let t = k as f32 / n as f32;
                    if !clear(from.0 + (x - from.0) * t, from.1 + (y - from.1) * t) {
                        return true;
                    }
                }
                from = (x, y);
                if (x - far).abs() <= EGG_CATCH_ALONG
                    && (up + EGG_CATCH_LOW..=up + EGG_CATCH_HIGH).contains(&y)
                {
                    got = Some(frame + 2);
                }
                got.is_some()
            });
            got
        };
        let least = EGG_LAUNCH[0].0;
        let steps = ((EGG_LAUNCH.last()?.0 - least) / EGG_STEP) as u32;
        let mut aims = (0..=steps).map(|k| least + k as f32 * EGG_STEP);
        let low = aims.find(|&a| caught(a).is_some())?;
        let high = aims
            .take_while(|&a| caught(a).is_some())
            .last()
            .unwrap_or(low);
        if high - low < EGG_BAND_LEAST {
            return None;
        }
        let pitch = (low + EGG_AIM_OFF).min((low + high) * 0.5);
        Some((pitch.to_bits(), caught(pitch)?))
    }

    #[test]
    fn stopping_a_throw_early_keeps_the_pitch_and_catch_frame() {
        for going in [
            Going::default(),
            Going::on(crate::brain::SWIM),
            Going::jump(crate::brain::SWIM),
            Going::jump(0.19),
            Going::on(0.1),
            Going::on(-0.3),
        ] {
            for far in [1.0, 4.0, 10.4, 16.0, 22.6, 30.0] {
                for up in [-10.0, 0.0, 2.5, 6.0] {
                    for wall in [0.0, 2.0, 5.0] {
                        let clear = |x, y| wall == 0.0 || !(4.0..5.0).contains(&x) || y > wall;
                        let got =
                            egg_solve_going(far, up, &clear, going).map(|(a, n)| (a.to_bits(), n));
                        assert_eq!(
                            got,
                            full_throw(far, up, going, &clear),
                            "{going:?} {far} {up} {wall}"
                        );
                    }
                }
            }
        }
    }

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

    #[test]
    fn an_egg_from_a_swims_jump_goes_as_far_as_the_players() {
        let clear = |_: f32, _: f32| true;
        assert!(egg_solve(22.6, 1.5, &clear).is_none());
        assert!(egg_solve_going(22.6, 1.5, &clear, Going::jump(0.19)).is_some());
        assert!(egg_solve_going(28.0, 1.5, &clear, Going::jump(0.19)).is_none());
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
            assert!((x.hyp(y) - along).abs() < 0.2, "{i}: {x} {y}");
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

    /// Every band's flight tried against the stage up to where it comes down, then whether that was
    /// within the width
    fn lob_trying_every_band(
        along: f32,
        up: f32,
        radius: f32,
        clear: &dyn Fn((f32, f32), (f32, f32)) -> bool,
    ) -> Option<f32> {
        let landing = |elevation: f32| {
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
        };
        let coming_down = |elevation: f32| {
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
        };
        let mut best: Option<(f32, f32)> = None;
        let mut elevation = (up.atan2(along).to_degrees() + LOB_STEP).max(LOB_LOWEST);
        while elevation <= LOB_HIGHEST {
            let off = landing(elevation)
                .map(|at| (at - up).abs())
                .filter(|off| *off <= radius)
                .or_else(|| {
                    coming_down(elevation)
                        .map(|at| (at - along).abs())
                        .filter(|off| *off <= radius)
                });
            match off {
                Some(off) => {
                    if best.is_none_or(|(b, _)| off < b) {
                        best = Some((off, elevation));
                    }
                }
                None if best.is_some() => break,
                None => {}
            }
            elevation += LOB_STEP;
        }
        best.map(|(_, elevation)| elevation)
    }

    /// A lob's search tries a band's flight against the stage only where it comes down within the
    /// width, and finds what trying every band found: the stage's cells a quarter unit apart along
    /// each flight were the costly part, a fifth to a third of a hazard-100 job's decisions
    #[test]
    fn a_lob_tries_the_stage_only_where_its_flight_comes_down_within_the_width_and_finds_the_same()
    {
        // Walls and ledges of all sorts across the way, a high one and a low one, each a stretch of `x` under a height
        let stages: [&[(f32, f32, f32)]; 4] = [
            &[],
            &[(9.0, 10.0, 1.0)],
            &[(3.0, 4.0, 3.5), (7.0, 7.5, -0.5)],
            &[(2.0, 2.6, 6.0), (5.0, 11.0, -2.0)],
        ];
        let (mut tried, mut tried_before) = (0usize, 0usize);
        for stage in stages {
            let blocked = |x: f32, y: f32| {
                stage
                    .iter()
                    .any(|(a, b, h)| (*a..*b).contains(&x) && y < *h)
            };
            let n = core::cell::Cell::new(0usize);
            let clear = |a: (f32, f32), b: (f32, f32)| {
                n.set(n.get() + 1);
                (0..=8).all(|k| {
                    let t = k as f32 / 8.0;
                    !blocked(a.0 + (b.0 - a.0) * t, a.1 + (b.1 - a.1) * t)
                })
            };
            for along in [1.5, 4.0, 7.5, 9.5, 12.0, 14.0, 17.0] {
                for up in [-6.0, -2.5, -0.6, 0.0, 1.2, 3.9, 8.0] {
                    for radius in [0.3, 0.8, 1.5] {
                        n.set(0);
                        let now = lob(along, up, radius, &clear);
                        tried += n.get();
                        n.set(0);
                        let before = lob_trying_every_band(along, up, radius, &clear);
                        tried_before += n.get();
                        assert_eq!(
                            now.map(f32::to_bits),
                            before.map(f32::to_bits),
                            "{stage:?} {along} {up} {radius}: {now:?} {before:?}"
                        );
                    }
                }
            }
        }
        assert!(tried * 5 < tried_before, "{tried} {tried_before}");
    }

    /// A lob over a wall comes down later than a straight shot gets as far: its frames are what a
    /// moving target is led by
    #[test]
    fn a_lob_comes_down_later_than_a_straight_shot_as_far() {
        let clear = |a: (f32, f32), b: (f32, f32)| {
            (0..=8).all(|k| {
                let t = k as f32 / 8.0;
                let (x, y) = (a.0 + (b.0 - a.0) * t, a.1 + (b.1 - a.1) * t);
                !((9.0..10.0).contains(&x) && y < 1.0)
            })
        };
        let e = lob(12.0, -0.6, 0.8, &clear).expect("a shot gets there");
        let frames = lob_frames(e, -0.6).expect("it comes down there");
        assert!(
            frames > flight_frames(12.0) + 3.0,
            "{frames} {}",
            flight_frames(12.0)
        );
        // And where it comes down is about where the lob was for
        let at: Vec<(f32, f32)> = flight(e).collect();
        let k = frames.floor() as usize;
        assert!(
            (at[k.min(at.len() - 1)].0 - 12.0).abs() < 1.0,
            "{:?}",
            at[k]
        );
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
