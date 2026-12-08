//! Where a task can be done from, before going there: the feet are planned to a place, not to a thing. For a
//! column that is a place its side can be painted from: on its own level, as near as the aim can look up and as
//! far as a shot reaches, a lane to its foot that takes ink, the line of fire free, and how soon the feet are
//! there by the ink on the way, against what will be there by then. A place that does not go moves the plan to
//! another: the task stays (too near a column the view is narrowed, a thing to see coming and step back from).
//!
//! Of the places a thing can be done from, the one what chases the feet reaches last, then ground that is ours and a way
//! there that does not pass them: [`Brain::crowd_cost`], which every stand of a task goes by (for a Flyfish, where the lessers
//! are furthest off and a bomb still goes into its launcher).

use crate::brain::{Brain, SWIM, WADE_TAPPED, WALK};
use crate::danger::Forecast;
use crate::geom::{dist, finite, flat, toward, unit2};
use crate::gun;
use crate::navtable;
use crate::paint::Owner;
use crate::tactics::{
    CLIMB_LEVEL, FISH_RADIUS, FISH_UP, PILLAR_TOP, PILLAR_WIDTH, SCRAPPER_DOWNED, SCRAPPER_DRIVER,
    SCRAPPER_REAR, SCRAPPER_STOPPED, STEEL_WEAK_OFF, STEEL_WEAK_UP, column_states, landing_of,
};
use crate::walls;
use crate::world::{KIND_PILLAR, KIND_SCRAPPER, KIND_STEELHEAD, World};

/// How far the way round a gap of water is looked along, units, and how near a cell is to what stands on it
const GAP_LOOK: f32 = 40.0;
const GAP_SAME_PLACE: f32 = 1.5;
/// What walks after the feet from off their level: how far off it counts so, how near they it is looked for, how far its way is looked
/// along, and how near their height its way's end is theirs (G; 2.5 is the look ahead's height a bite reaches)
const WALK_OFF_LEVEL: f32 = 2.5;
const WALK_ROUND_NEAR: f32 = 30.0;
const WALK_ROUND_LOOK: f32 = 60.0;
/// What a walker the grid finds no way for in its look waits before it is on the feet's level, frames: the end of the look ahead's 5 s
const WALK_NONE_WAITS: f32 = 300.0;
const WALK_ON_LEVEL: f32 = 1.0;

/// A gap of water near the feet, and what going round it takes what chases them
#[derive(Clone, Debug)]
pub struct Gap {
    /// Where its jump comes down
    pub to: [f32; 3],
    /// Each chaser's record, and the frames its way round takes over its straight line
    pub rounds: Vec<(u16, f32)>,
}

/// A place to be, for the look ahead to weigh with the rest: not a thing to do there, only somewhere to be
#[derive(Clone, Copy, Debug)]
pub struct Place {
    pub at: [f32; 3],
    /// Frames to it by the map's way, walls and gaps included
    pub frames: f32,
    /// Its way goes up a wall
    pub up: bool,
    /// A place on a wall in our ink, where a squid stays: the wall, with the height held at
    pub wall: Option<walls::Up>,
}

/// How far places are looked for, frames; how often; how many of each sort, how far apart; how much over the feet is high ground; how much of it
/// has to be ours round about for a patch of ours (G: a few hundred looks a frame go; a look takes 12 us)
const PLACES_LOOK: f32 = 300.0;
const PLACES_EVERY: u64 = 15;
const PLACES_LEAST: f32 = 24.0;
const PLACES_EACH: usize = 3;
/// Under a salvo: how many ways round, and how far a place may be in frames: what is in the air and to come takes about this long
const SALVO_PLACES: usize = 8;
const SALVO_PLACE_FRAMES: f32 = 240.0;
const PLACES_APART: f32 = 6.0;
const PLACE_HIGH: f32 = 2.5;
const PATCH_ROUND: f32 = 2.0;
/// What a place's way costs over the plain flood's frames at the start of each wall: the flood counts paint and swim, this the going about
const NOTHING_NEAR_FOR_PLACES: f32 = 30.0;
/// The lattice of points near the feet: how far in frames (some 3 s), its cell in units across and in height
const POINTS_LOOK: f32 = 180.0;
const POINT_CELL: f32 = 1.5;
const POINT_LEVEL: f32 = 2.0;
/// A place on a wall: held at this far over its foot, the least over what walks under it that nothing hit in the jobs (F: 2,499 kept
/// jobs, a squid on a wall in our ink with a lesser under it: hit 5 times in 6 to 18 frames from 0.6 to 2.2 over it, never in 31
/// spells of up to 50 frames from 2.5 over), where our ink holds a little further up, on walls this much taller at the least, and
/// how many of them
const WALL_HOLD_UP: f32 = 2.6;
const WALL_HOLD_INK: f32 = 0.3;
const WALL_POINTS: usize = 12;

/// How near and how far from its axis a stand is looked for: past that a shot does not reach
const STAND_NEAREST: f32 = 3.0;
const STAND_FURTHEST: f32 = 8.5;
/// What is kept of the band a shot allows: for the feet's slide, and for an aim that lags
const STAND_INSIDE: f32 = 0.4;
/// How far the feet are looked after, in frames of going, and how often the place is looked at again
const STAND_LOOK: f32 = 600.0;
const STAND_EVERY: u64 = 45;
/// Frames the place planned counts as nearer than it is: another has to be that much better
const STAND_KEPT: f32 = 40.0;
/// What each costs a place, in frames: something that gets there before the feet are on the wall (a shot's 18
/// frames and the turn to it), the enemy's ink underfoot (a tap), a Fish Stick's rain, which covers what is
/// painted there; and what our own ink gains, a tank's refill while it goes (all G)
const STAND_BITE: f32 = 35.0;
const STAND_ENEMY: f32 = 25.0;
const STAND_RAIN: f32 = 20.0;
const STAND_OURS: f32 = 10.0;
/// Over this elevation the aim goes slowly, and it costs this many frames a degree (F: 26 frames to halve what is
/// left near 70, job 223)
const STAND_STEEP: f32 = 50.0;
const STAND_STEEP_COST: f32 = 1.0;
/// A Fish Stick on its way: units a frame in the air, and frames from over its place to down (F: job 345, 29.6
/// units in 192 frames, 130 there)
const PILLAR_FLIES: f32 = 0.154;
const PILLAR_HANGS: f32 = 130.0;
/// Behind a downed Scrapper: how near and far from it, how far round from straight behind (the cosine; F: shots
/// land from within 60 degrees of its back), what is looked at in frames, how far off is best and what a unit off
/// that costs, frames
const REAR_NEAREST: f32 = 4.6;
const REAR_FURTHEST: f32 = 8.5;
const REAR_COS: f32 = 0.6;
const REAR_LOOK: f32 = 130.0;
const REAR_BEST: f32 = 6.0;
const REAR_OFF_COST: f32 = 3.0;
/// A Steelhead's stand: how near and far from its axis, how far along the line of fire its bomb may be (a shot's reach
/// less a margin), what is looked at in frames, how far off is best and what a unit off that costs in frames, and
/// what a unit of height over it is worth, up to how much (F, the table above; G the costs)
const FISH_STAND_LOOK: f32 = 300.0;
/// What a unit of height over a Fish Stick's foot is worth for a place to shoot its fish from, frames, up to how much (G: the reach is the wider for it; the player's 3.9 up)
const FISH_HIGH_WORTH: f32 = 12.0;
const FISH_HIGH_MOST: f32 = 5.0;
const STEEL_NEAREST: f32 = 9.5;
const STEEL_FURTHEST: f32 = 13.5;
const STEEL_ALONG: f32 = 10.0;
const STEEL_LOOK: f32 = 300.0;
const STEEL_BEST: f32 = 10.2;
const STEEL_OFF_COST: f32 = 6.0;
const STEEL_HIGH_WORTH: f32 = 12.0;
const STEEL_HIGH_MOST: f32 = 4.0;
/// A place that would not go is left for this long, frames (G), with what lies this near it
const STAND_FAILED_FOR: u64 = 900;
const STAND_FAILED_NEAR: f32 = 2.5;
/// Places that failed before a column is left
const STAND_TRIES: usize = 3;
/// Frames of finding no place for a column's paint before it is left
const NO_PLAN_FOR: u64 = 300;
/// How near the place the feet may be and start, and arrive
pub(crate) const STAND_NEAR: f32 = 1.5;
pub(crate) const STAND_ARRIVE: f32 = 0.7;

/// What a frame of Chums' way to a place is worth in frames of the feet's, and from how far off it is all the same (7 s:
/// 32 units at a Chum's 0.077; G)
const CROWD_WORTH: f32 = 3.0;
const CROWD_ENOUGH: f32 = 420.0;
/// What each near the straight way to a place costs, frames, and how near (G, as the plan's)
const CROWD_WAY_FRAMES: f32 = 25.0;
const CROWD_WAY_NEAR: f32 = 6.0;

/// A place a column's side is painted from, and what it was reckoned to take
#[derive(Clone, Copy, Debug)]
pub struct ColumnPlan {
    /// The column, on the ground
    pub axis: [f32; 3],
    /// The height of its top
    pub top: f32,
    /// Where the feet stand
    pub stand: [f32; 3],
    /// Where the strip meets the wall
    pub foot: [f32; 3],
    /// Frames to the stand, by the ink on the way
    pub walk: f32,
    /// When it was made
    pub made_f: u64,
}

impl ColumnPlan {
    /// Whether the paint can be fired from here, as [`walls`] will judge it
    pub fn in_band(&self, p: [f32; 3]) -> bool {
        let (least, most) = walls::paint_band(walls::paint_to(self.foot[1], self.top), p[1]);
        let far = flat(p, self.foot);
        far >= least && far <= most
    }
}

/// A place to shoot a downed Scrapper's driver from
#[derive(Clone, Copy, Debug)]
pub struct RearPlan {
    /// Which
    pub key: (u16, u16),
    /// Where the feet stand
    pub stand: [f32; 3],
    /// When it was made
    pub made_f: u64,
    /// Frames to it then by the map's way, walls and gaps included
    pub frames: f32,
}

/// A place to shoot a Fish Stick's fish from, off it
#[derive(Clone, Copy, Debug)]
pub struct FishStand {
    /// The column, on the ground
    pub axis: [f32; 3],
    /// Where the feet stand
    pub stand: [f32; 3],
    /// When it was made
    pub made_f: u64,
}

/// A place to shoot a Steelhead's bomb from
#[derive(Clone, Copy, Debug)]
pub struct SteelPlan {
    /// Made as it turned to throw, standing still for that long
    pub for_throw: bool,
    /// Which
    pub key: (u16, u16),
    /// Where the feet stand
    pub stand: [f32; 3],
    /// When it was made
    pub made_f: u64,
}

/// The spot of a Fish Stick's circle a shot from a place would hold, as an angle round its axis, if there is one in reach: its near side, or round from there as far as the
/// aim has to be off straight up. None where a shot does not get there
pub(crate) fn fish_in_reach(axis: [f32; 3], q: [f32; 3]) -> Option<f32> {
    let up = axis[1] + FISH_UP - (q[1] + gun::MUZZLE_UP);
    if up <= 0.0 {
        return None;
    }
    let least = up / crate::walls::STEEPEST.to_radians().tan();
    let r = flat(q, axis).max(0.1);
    let from = toward(axis, q);
    let mut angle = from[1].atan2(from[0]);
    if (r - FISH_RADIUS).abs() < least {
        let cos = (r * r + FISH_RADIUS * FISH_RADIUS - least * least) / (2.0 * r * FISH_RADIUS);
        angle += cos.clamp(-1.0, 1.0).acos();
    }
    // By the same sums as the shot itself, a shot's fall and all: what a line's length alone calls in reach had the feet standing for
    // a shot the gun would not take (F: b165, job 14, a Stepper's 3-frame straight, 1764 of 2426 frames of it, along 14 against a reach of 12.6)
    let spot = [
        axis[0] + angle.cos() * FISH_RADIUS,
        axis[1] + FISH_UP,
        axis[2] + angle.sin() * FISH_RADIUS,
    ];
    gun::solve(q, toward(q, spot), spot)
        .in_reach
        .then_some(angle)
}

/// The one place a walker's way to the feet is found, its length along the ground, if it has one within the look. With the game's own
/// navigation data loaded ([`navtable`], `--navtable`), the game's way for its kind at the tide: a lesser Salmonid's table and the
/// search near the feet, a Scrapper's search; else, for a kind that does not walk the mesh, or where either end is off the game's
/// mesh, the grid's ([`grid_way`]). Nothing above is fitted to either
pub(crate) fn walker_way(
    nav: &mut crate::nav::Nav,
    from: [f32; 3],
    to: [f32; 3],
    kind: u8,
    stage: u8,
    tide: u8,
) -> Option<f32> {
    if let Some(table) = navtable::loaded(stage)
        && let Some(rules) = navtable::Rules::of(kind)
        && let Some(way) = table.way(from, to, tide, rules)
    {
        // However long: a long way is a late arrival, not none
        return Some(way.length);
    }
    grid_way(nav, from, to)
}

/// A walker's way by the grid's ground route, ramps and steps and no climbs, from where it stands to the feet's place on their level
pub fn grid_way(nav: &mut crate::nav::Nav, from: [f32; 3], to: [f32; 3]) -> Option<f32> {
    let mut way = f32::MAX;
    let mut visit = |q: [f32; 3], t: f32| {
        if t < way && flat(q, to) < GAP_SAME_PLACE && (q[1] - to[1]).abs() < WALK_ON_LEVEL {
            way = t;
        }
    };
    nav.spread(
        from,
        WALK_ROUND_LOOK,
        false,
        &|_| 1.0,
        &|_, _| true,
        &mut visit,
    );
    (way < f32::MAX).then_some(way)
}

impl Brain {
    /// What a place costs, in frames, for what comes and the ground: lower is better, with the frames to get there and
    /// what the task itself asks added by its caller. The later what chases the feet gets there the better, far more than
    /// the walk (a place closer to them never wins over a place further off as long as that is a few units' walk), up to
    /// [`CROWD_ENOUGH`]; each near the way there costs; and it takes in what is due to land, as [`Forecast::risk`]
    pub(crate) fn crowd_cost(&self, w: &World, fc: &Forecast, q: [f32; 3], t: f32) -> f32 {
        let p = w.pos();
        let (along, dir) = (flat(p, q), toward(p, q));
        let mut reached = CROWD_ENOUGH;
        let mut near_way = 0.0;
        for c in fc.chasers.iter().chain(fc.out_of_height.iter()) {
            reached = reached.min((flat(c.pos, q) - c.reach).max(0.0) / c.speed.max(0.01));
            let (dx, dz) = (c.pos[0] - p[0], c.pos[2] - p[2]);
            let on = (dx * dir[0] + dz * dir[1]).clamp(0.0, along);
            if (dx - dir[0] * on).hypot(dz - dir[1] * on) < CROWD_WAY_NEAR {
                near_way += CROWD_WAY_FRAMES;
            }
        }
        let ground = match self.paint.owner(q[0], q[2], w.f).0 {
            Owner::Ours => -STAND_OURS,
            Owner::Enemy => STAND_ENEMY,
            Owner::Neither => 0.0,
        };
        fc.risk(q, t) + near_way + ground - CROWD_WORTH * reached
    }

    /// The place for what is done from range and waits for no one, for the nearest of each kind, looked at every so often
    /// so that the feet, the plan and the shots have the same one: see [`Brain::crowd_cost`]
    pub(crate) fn plan_stands(&mut self, w: &World, fc: &Forecast) {
        if w.f < self.stands_made + STAND_EVERY {
            return;
        }
        self.stands_made = w.f;
        let flyfish = self.flyfish_place(w, fc);
        let drizzler = self.drizzler_place(w, fc);
        let stinger = self.stinger_place(w, fc);
        for (name, place) in [
            ("flyfish", flyfish),
            ("drizzler", drizzler),
            ("stinger", stinger),
        ] {
            match place {
                Some(q) => {
                    self.stands.insert(name, q);
                }
                None => {
                    self.stands.remove(name);
                }
            }
        }
    }

    /// Where to stand for a Steelhead: far and high, for near it its armoured body stands between the feet and the bomb
    /// on its head (F, per shot at the bomb: 33 HP from 6 to 8 off its axis, 129 from 8 to 10, 172 from 10 to 12, 284 from
    /// 12 to 14; from far and high its weak point is in plain view), the line free, and got to before its wind-up is over
    /// The places there are to be, as the map has them, walls and gaps and all at their cost: high ground the nearest first, patches of our ink,
    /// the feet's home. What the look ahead makes of them is its own; nothing here says which, so its search is blind to none of them
    /// Where the feet might be, for what chases them
    pub(crate) fn plan_places(&mut self, w: &World, fc: &Forecast) {
        if w.f < self.places_f + PLACES_EVERY {
            return;
        }
        self.places_f = w.f;
        self.places.clear();
        self.points.clear();
        let p = w.pos();
        if !w
            .foes
            .iter()
            .any(|s| s.alive() && flat(s.pos, p) < NOTHING_NEAR_FOR_PLACES)
        {
            return;
        }
        let (f, home) = (w.f, self.home);
        let paint = &self.paint;
        let Some(nav) = self.nav.as_mut() else {
            return;
        };
        let speed = |q: [f32; 3]| match paint.owner(q[0], q[2], f).0 {
            Owner::Ours => SWIM,
            Owner::Enemy => WADE_TAPPED,
            Owner::Neither => WALK,
        };
        let mut high: Vec<Place> = Vec::with_capacity(PLACES_EACH);
        let mut patches: Vec<Place> = Vec::with_capacity(PLACES_EACH);
        // Under a salvo, somewhere to go for all of it: the furthest there is each way, by what can be gone on, for each lands where the feet were 73 frames before and a way that
        // goes on leaves them all behind, while wandering about walks back into where the last ones came down
        let salvo = fc.salvo;
        let mut far: [Option<Place>; SALVO_PLACES] = [None; SALVO_PLACES];
        // Each cell of the lattice by the first the flood comes to in it, which is the soonest there
        let mut cells: alloc::collections::BTreeSet<(i32, i32, i32)> = Default::default();
        let mut points: Vec<Place> = Vec::new();
        let mut visit = |q: [f32; 3], t: f32| {
            if t < PLACES_LEAST {
                return;
            }
            if t <= POINTS_LOOK
                && cells.insert((
                    (q[0] / POINT_CELL).floor() as i32,
                    (q[2] / POINT_CELL).floor() as i32,
                    (q[1] / POINT_LEVEL).floor() as i32,
                ))
            {
                points.push(Place {
                    at: q,
                    frames: t,
                    up: q[1] >= p[1] + PLACE_HIGH,
                    wall: None,
                });
            }
            if salvo && t <= SALVO_PLACE_FRAMES && paint.owner(q[0], q[2], f).0 != Owner::Enemy {
                let a = (q[2] - p[2]).atan2(q[0] - p[0]) + core::f32::consts::PI;
                let k = (a / core::f32::consts::TAU * SALVO_PLACES as f32) as usize % SALVO_PLACES;
                if far[k].is_none_or(|d| t > d.frames) {
                    far[k] = Some(Place {
                        at: q,
                        frames: t,
                        up: false,
                        wall: None,
                    });
                }
            }
            let far_from = |from: &[Place]| from.iter().all(|d| flat(d.at, q) >= PLACES_APART);
            if q[1] >= p[1] + PLACE_HIGH {
                if high.len() < PLACES_EACH && far_from(&high) {
                    high.push(Place {
                        at: q,
                        frames: t,
                        up: true,
                        wall: None,
                    });
                }
            } else if patches.len() < PLACES_EACH
                && far_from(&patches)
                && flat(q, p) >= PLACES_APART
                && [
                    [0.0, 0.0],
                    [PATCH_ROUND, 0.0],
                    [-PATCH_ROUND, 0.0],
                    [0.0, PATCH_ROUND],
                    [0.0, -PATCH_ROUND],
                ]
                .iter()
                .all(|d| paint.owner(q[0] + d[0], q[2] + d[1], f).0 == Owner::Ours)
            {
                patches.push(Place {
                    at: q,
                    frames: t,
                    up: false,
                    wall: None,
                });
            }
        };
        nav.spread(p, PLACES_LOOK, true, &speed, &|_, _| true, &mut visit);
        self.places
            .extend(high.iter().filter(|d| !nav.is_shore(d.at[0], d.at[2])));
        self.places.extend(patches);
        self.places.extend(far.iter().flatten().copied());
        // On the walls at the foot of the lattice's places, where our ink holds high enough to stay as a squid: a place to be, out of
        // the lessers' reach for a while, though held too long they get to it
        let mut walls_at: Vec<Place> = Vec::new();
        for d in points.iter() {
            if walls_at.len() >= WALL_POINTS {
                break;
            }
            let q = d.at;
            for (ex, ez) in [(1.0f32, 0.0f32), (-1.0, 0.0), (0.0, 1.0), (0.0, -1.0)] {
                let (nx, nz) = (q[0] + ex, q[2] + ez);
                let Some(top) = nav
                    .grid
                    .ground(nx, q[1] + 2.0 * PLACE_HIGH + WALL_HOLD_UP, nz)
                else {
                    continue;
                };
                if top < q[1] + WALL_HOLD_UP + WALL_HOLD_INK + 0.5 {
                    continue;
                }
                let mut up = walls::Up::step(q, [nx, top, nz]);
                let hold = q[1] + WALL_HOLD_UP;
                let held = paint.wall_held(up.face, toward(up.top, up.base), q[1] + 0.5, top);
                if held.is_none_or(|h| h < hold + WALL_HOLD_INK) {
                    continue;
                }
                up.hold = Some(hold);
                let at = [up.face[0], hold, up.face[2]];
                if walls_at.iter().any(|o| flat(o.at, at) < PLACES_APART * 0.5) {
                    continue;
                }
                walls_at.push(Place {
                    at,
                    frames: d.frames + WALL_HOLD_UP / SWIM,
                    up: true,
                    wall: Some(up),
                });
                break;
            }
        }
        self.points = points
            .into_iter()
            .filter(|d| !nav.is_shore(d.at[0], d.at[2]))
            .chain(walls_at)
            .collect();
        // What chases has the way round a gap of water that the feet jump, and that is what the jump buys (never into the sea, but over it,
        // leaving the Salmonids and bosses after the feet behind): how far that is on the ground, for each of them, from each gap's far side
        let chasing: Vec<&crate::danger::Chaser> =
            fc.chasers.iter().chain(fc.out_of_height.iter()).collect();
        self.gaps.clear();
        if !chasing.is_empty() {
            for (from, to) in nav.jumps_near(p, crate::rollout::JUMPS_FROM) {
                if !nav.over_water(from, to) {
                    continue;
                }
                let mut route = vec![f32::MAX; chasing.len()];
                let mut visit = |q: [f32; 3], t: f32| {
                    for (r, c) in route.iter_mut().zip(&chasing) {
                        if t < *r && flat(q, c.pos) < GAP_SAME_PLACE {
                            *r = t;
                        }
                    }
                };
                nav.spread(to, GAP_LOOK, false, &|_| 1.0, &|_, _| true, &mut visit);
                let rounds = chasing
                    .iter()
                    .zip(&route)
                    .map(|(c, r)| {
                        let way = if *r == f32::MAX { GAP_LOOK } else { *r };
                        (
                            c.key.0,
                            (way - flat(c.pos, to)).max(0.0) / c.speed.max(0.01),
                        )
                    })
                    .collect();
                self.gaps.push(Gap { to, rounds });
            }
        }
        // What walks after the feet from off their level, up or down, by the ground's own way to them, ramps and steps and no climbs: how much
        // longer that is than straight. Up a wall only the feet go, so a place whose one way in is a long ramp is one they get to late, and up
        // and down it the feet get round them; with the game's own ways a way it has is a late arrival however long, and only one the grid
        // finds none for in its look is put at the end of the look, never at none (F: by the basket, the grid gave a lesser below the feet no way 87%
        // of the time, and the platform looked safer than it is)
        self.walk_rounds.clear();
        for c in chasing.iter().filter(|c| {
            (c.pos[1] - p[1]).abs() > WALK_OFF_LEVEL && flat(c.pos, p) < WALK_ROUND_NEAR
        }) {
            let wait = match walker_way(nav, c.pos, p, c.kind, w.stage, w.tide) {
                Some(way) => (way - flat(c.pos, p)).max(0.0) / c.speed.max(0.01),
                None => WALK_NONE_WAITS,
            };
            self.walk_rounds.push((c.key.0, wait));
        }
        if finite(home) && flat(home, p) >= PLACES_APART {
            self.places.push(Place {
                at: home,
                frames: flat(home, p) / SWIM,
                up: false,
                wall: None,
            });
        }
    }

    pub(crate) fn plan_steel(&mut self, w: &World, fc: &Forecast) {
        let Some(s) = w.nearest(|s| s.raw.kind == KIND_STEELHEAD && s.dist < 40.0) else {
            self.steel_stand = None;
            return;
        };
        // It stands still through a throw, and so the place does: one made as it turned is kept to its end (seen, job 686: the place changed
        // twice in a throw, the feet out and back along their way, and 150 frames later still 14 off, neither going in nor backing off)
        let throwing = matches!(s.raw.behaviour_state, 5 | 6);
        if self.steel_stand.is_some_and(|r| {
            r.key == s.key() && (w.f < r.made_f + STAND_EVERY || (throwing && r.for_throw))
        }) {
            return;
        }
        let (key, pos, p, f) = (s.key(), s.pos, w.pos(), w.f);
        let kept = self.steel_stand.filter(|r| r.key == key).map(|r| r.stand);
        let paint = &self.paint;
        let Some(nav) = self.nav.as_mut() else {
            return;
        };
        let speed = |q: [f32; 3]| match paint.owner(q[0], q[2], f).0 {
            Owner::Ours => SWIM,
            Owner::Enemy => WADE_TAPPED,
            Owner::Neither => WALK,
        };
        let mut places: Vec<([f32; 3], f32)> = Vec::new();
        let mut visit = |q: [f32; 3], t: f32| {
            if (STEEL_NEAREST..=STEEL_FURTHEST).contains(&flat(q, pos)) {
                places.push((q, t));
            }
        };
        nav.spread(p, STEEL_LOOK, true, &speed, &|_, _| true, &mut visit);
        let Some(nav) = self.nav.as_ref() else {
            return;
        };
        let crowd_cost = |q: [f32; 3], t: f32| self.crowd_cost(w, fc, q, t);
        let mut best: Option<(f32, [f32; 3])> = None;
        for (q, t) in places {
            let side = toward(pos, q);
            let bomb = [
                pos[0] + side[0] * STEEL_WEAK_OFF,
                pos[1] + STEEL_WEAK_UP,
                pos[2] + side[1] * STEEL_WEAK_OFF,
            ];
            let muzzle = [q[0], q[1] + gun::MUZZLE_UP, q[2]];
            let (up, far) = (bomb[1] - muzzle[1], flat(q, bomb));
            if up * up + far * far > STEEL_ALONG * STEEL_ALONG
                || nav.is_shore(q[0], q[2])
                || !nav.grid.clear_line(muzzle, bomb)
            {
                continue;
            }
            let mut cost =
                t + crowd_cost(q, t) + (flat(q, pos) - STEEL_BEST).abs() * STEEL_OFF_COST
                    - (q[1] - pos[1]).clamp(0.0, STEEL_HIGH_MOST) * STEEL_HIGH_WORTH;
            if kept.is_some_and(|k| flat(k, q) < 1.0) {
                cost -= STAND_KEPT;
            }
            if best.is_none_or(|(c, _)| cost < c) {
                best = Some((cost, q));
            }
        }
        self.steel_stand = best.map(|(_, stand)| SteelPlan {
            for_throw: throwing,
            key,
            stand,
            made_f: f,
        });
    }

    /// Where to stand behind a downed Scrapper: its rear is all that takes a shot then, and for some 240 frames of which
    /// its driver's 14 shots take 84. Behind it by what the ground allows, not by a sum that may lie off a platform's
    /// edge (seen, job 345: down five times, each time 240 frames stood in front of it looking at a place with no
    /// way to it, not a shot)
    pub(crate) fn plan_rear(&mut self, w: &World, fc: &Forecast) {
        self.plan_front(w);
        let Some(s) = w.nearest(|s| {
            s.raw.kind == KIND_SCRAPPER && s.raw.behaviour_state == SCRAPPER_DOWNED && s.dist < 30.0
        }) else {
            self.rear_plan = None;
            return;
        };
        let p = w.pos();
        if self
            .rear_plan
            .is_some_and(|r| r.key == s.key() && w.f < r.made_f + STAND_EVERY)
        {
            return;
        }
        let (key, pos) = (s.key(), s.pos);
        let f = unit2([s.raw.forward[0], s.raw.forward[2]]);
        let rear = [
            pos[0] - f[0] * SCRAPPER_REAR,
            pos[1] + SCRAPPER_DRIVER,
            pos[2] - f[1] * SCRAPPER_REAR,
        ];
        let frame = w.f;
        let paint = &self.paint;
        let Some(nav) = self.nav.as_mut() else {
            return;
        };
        let speed = |q: [f32; 3]| match paint.owner(q[0], q[2], frame).0 {
            Owner::Ours => SWIM,
            Owner::Enemy => WADE_TAPPED,
            Owner::Neither => WALK,
        };
        let mut places: Vec<([f32; 3], f32)> = Vec::new();
        let mut visit = |q: [f32; 3], t: f32| {
            let r = flat(q, pos);
            let behind = toward(pos, q);
            if (REAR_NEAREST..=REAR_FURTHEST).contains(&r)
                && behind[0] * -f[0] + behind[1] * -f[1] >= REAR_COS
            {
                places.push((q, t));
            }
        };
        nav.spread(p, REAR_LOOK, true, &speed, &|_, _| true, &mut visit);
        let Some(nav) = self.nav.as_ref() else {
            return;
        };
        let mut best: Option<(f32, [f32; 3], f32)> = None;
        for (q, t) in places {
            let muzzle = [q[0], q[1] + gun::MUZZLE_UP, q[2]];
            if nav.is_shore(q[0], q[2]) || !nav.grid.clear_line(muzzle, rear) {
                continue;
            }
            let cost =
                t + self.crowd_cost(w, fc, q, t) + (flat(q, pos) - REAR_BEST).abs() * REAR_OFF_COST;
            if best.is_none_or(|(c, _, _)| cost < c) {
                best = Some((cost, q, t));
            }
        }
        self.rear_plan = best.map(|(_, stand, frames)| RearPlan {
            key,
            stand,
            made_f: frame,
            frames,
        });
    }

    /// Where to stand at a stopped Scrapper: its front follows the feet until it goes down and then stays (F: its
    /// forward to a degree on the way to the feet in state 6, not a degree of turn in 7), so its rear will point
    /// away from where they are then, and where its rear points is the feet's to choose. What is behind it from here has
    /// to be ground the feet can get to; if not, some place round it from which it is
    fn plan_front(&mut self, w: &World) {
        let Some(s) = w.nearest(|s| {
            s.raw.kind == KIND_SCRAPPER
                && s.raw.behaviour_state == SCRAPPER_STOPPED
                && s.dist < 30.0
        }) else {
            self.front_stand = None;
            return;
        };
        let (pos, p, f) = (s.pos, w.pos(), w.f);
        let paint = &self.paint;
        let Some(nav) = self.nav.as_mut() else {
            return;
        };
        let open = |nav: &crate::nav::Nav, from: [f32; 3]| {
            let away = toward(from, pos);
            let q = [
                pos[0] + away[0] * REAR_BEST,
                pos[1],
                pos[2] + away[1] * REAR_BEST,
            ];
            !nav.is_shore(q[0], q[2])
                && nav
                    .grid
                    .ground(q[0], pos[1] + CLIMB_LEVEL, q[2])
                    .is_some_and(|y| (y - pos[1]).abs() <= CLIMB_LEVEL)
        };
        if open(nav, p) {
            self.front_stand = None;
            return;
        }
        let speed = |q: [f32; 3]| match paint.owner(q[0], q[2], f).0 {
            Owner::Ours => SWIM,
            Owner::Enemy => WADE_TAPPED,
            Owner::Neither => WALK,
        };
        let mut places: Vec<([f32; 3], f32)> = Vec::new();
        let mut visit = |q: [f32; 3], t: f32| {
            if (REAR_NEAREST..=REAR_FURTHEST).contains(&flat(q, pos)) {
                places.push((q, t));
            }
        };
        nav.spread(p, REAR_LOOK, false, &speed, &|_, _| true, &mut visit);
        self.front_stand = places
            .into_iter()
            .filter(|(q, _)| open(nav, *q) && !nav.is_shore(q[0], q[2]))
            .min_by(|a, b| a.1.total_cmp(&b.1))
            .map(|(q, _)| q);
    }

    /// The column a task wants to be up, on the ground, and in how many frames it will be there, if any: a Fish
    /// Stick, one on its way, else what an egg lies on
    fn column_wanted(&self, w: &World) -> Option<([f32; 3], f32)> {
        let p = w.pos();
        if let Some(s) = w.nearest(|s| s.raw.kind == KIND_PILLAR && column_states(s)) {
            return Some((s.pos, 0.0));
        }
        if let Some((q, s)) = w
            .foes
            .iter()
            .filter_map(|s| landing_of(s).map(|q| (q, s)))
            .min_by(|a, b| flat(a.0, p).total_cmp(&flat(b.0, p)))
        {
            return Some((q, flat(s.pos, q) / PILLAR_FLIES + PILLAR_HANGS));
        }
        if w.held > 0 {
            return None;
        }
        let e = w
            .eggs
            .iter()
            .filter(|e| finite(e.position) && self.up_high(e.position))
            .min_by(|a, b| dist(a.position, p).total_cmp(&dist(b.position, p)))
            .map(|e| e.position)?;
        self.column_of_egg(e).map(|axis| (axis, 0.0))
    }

    /// Where the fish of a Fish Stick that stands or is coming can be shot from, off it: the player's way, from a height or the level, the trigger held on one spot of their
    /// circle as they go by (F: 8 fish in 136 frames from 10 off and 3.9 up, one each 15, all dead 10 s after it showed; from 6.5 off on the level the same; the bot's by paint and
    /// climb 19 s, and its top is where what gathers bites)
    pub(crate) fn plan_fish_stand(&mut self, w: &World, fc: &Forecast) {
        #[cfg(test)]
        if self.fish_stands_off {
            self.fish_stand = None;
            return;
        }
        let Some((axis, _)) = self.column_wanted(w).filter(|_| self.fish_to_shoot(w)) else {
            self.fish_stand = None;
            return;
        };
        if self
            .fish_stand
            .is_some_and(|c| flat(c.axis, axis) < 1.0 && w.f < c.made_f + STAND_EVERY)
        {
            return;
        }
        let kept = self
            .fish_stand
            .filter(|c| flat(c.axis, axis) < 1.0)
            .map(|c| c.stand);
        let (p, f) = (w.pos(), w.f);
        let paint = &self.paint;
        let Some(nav) = self.nav.as_mut() else {
            return;
        };
        let speed = |q: [f32; 3]| match paint.owner(q[0], q[2], f).0 {
            Owner::Ours => SWIM,
            Owner::Enemy => WADE_TAPPED,
            Owner::Neither => WALK,
        };
        let mut places: Vec<([f32; 3], f32)> = Vec::new();
        let mut visit = |q: [f32; 3], t: f32| {
            if fish_in_reach(axis, q).is_some() {
                places.push((q, t));
            }
        };
        nav.spread(p, FISH_STAND_LOOK, true, &speed, &|_, _| true, &mut visit);
        let Some(nav) = self.nav.as_ref() else {
            return;
        };
        let crowd_cost = |q: [f32; 3], t: f32| self.crowd_cost(w, fc, q, t);
        let mut best: Option<(f32, [f32; 3])> = None;
        for (q, t) in places {
            let Some(angle) = fish_in_reach(axis, q) else {
                continue;
            };
            let spot = [
                axis[0] + angle.cos() * FISH_RADIUS,
                axis[1] + FISH_UP,
                axis[2] + angle.sin() * FISH_RADIUS,
            ];
            let muzzle = [q[0], q[1] + gun::MUZZLE_UP, q[2]];
            if nav.is_shore(q[0], q[2])
                || nav.grid.grate(q[0], q[1], q[2])
                || !nav.grid.clear_line(muzzle, spot)
            {
                continue;
            }
            let mut cost = t + crowd_cost(q, t)
                - (q[1] - axis[1]).clamp(0.0, FISH_HIGH_MOST) * FISH_HIGH_WORTH;
            if kept.is_some_and(|k| flat(k, q) < 1.0) {
                cost -= STAND_KEPT;
            }
            if best.is_none_or(|(c, _)| cost < c) {
                best = Some((cost, q));
            }
        }
        self.fish_stand = best.map(|(_, stand)| FishStand {
            axis,
            stand,
            made_f: f,
        });
    }

    /// Whether there are fish to shoot: a Fish Stick coming, or one standing with some left
    fn fish_to_shoot(&self, w: &World) -> bool {
        w.foes.iter().any(|s| {
            s.raw.kind == KIND_PILLAR && s.alive() && (landing_of(s).is_some() || column_states(s))
        })
    }

    /// Where the feet go to get a column's side painted: looked at again every so often, by what is on the way
    /// and what will be there, and at once when a place failed
    pub(crate) fn plan_column(&mut self, w: &World, fc: &Forecast) {
        let Some((axis, lands_in)) = self.column_wanted(w) else {
            self.column_plan = None;
            return;
        };
        let top = axis[1] + PILLAR_TOP;
        let on_top = [axis[0], top, axis[2]];
        let p = w.pos();
        // On it, or on with it from a side it has begun or that holds our ink
        if self.column_going(w, on_top).is_some() || p[1] >= top - 0.6 {
            return;
        }
        if self.wall_left(on_top, w.f) {
            self.column_plan = None;
            return;
        }
        if self.column_plan.is_none()
            && self.no_plan_since.is_some()
            && w.f < self.no_plan_tried + STAND_EVERY
        {
            return;
        }
        let kept = self.column_plan.filter(|c| flat(c.axis, axis) < 1.0);
        // There, and it does not do from there: seen, job 343, at 18.5 under a platform at 19.5
        if let Some(c) = kept
            && flat(p, c.stand) <= STAND_ARRIVE
            && !c.in_band(p)
        {
            self.stand_failed(c.stand, w.f);
        }
        if let Some(c) = self.column_plan.filter(|c| flat(c.axis, axis) < 1.0)
            && w.f < c.made_f + STAND_EVERY
        {
            return;
        }
        let kept = self.column_plan.filter(|c| flat(c.axis, axis) < 1.0);
        let failed: Vec<[f32; 3]> = self
            .stands_failed
            .iter()
            .filter(|(_, until)| *until > w.f)
            .map(|(q, _)| *q)
            .collect();
        let f = w.f;
        let paint = &self.paint;
        let Some(nav) = self.nav.as_mut() else {
            return;
        };
        let speed = |q: [f32; 3]| match paint.owner(q[0], q[2], f).0 {
            Owner::Ours => SWIM,
            Owner::Enemy => WADE_TAPPED,
            Owner::Neither => WALK,
        };
        let mut places: Vec<([f32; 3], f32)> = Vec::new();
        let mut visit = |q: [f32; 3], t: f32| {
            let r = flat(q, axis);
            if (STAND_NEAREST..=STAND_FURTHEST).contains(&r)
                && (q[1] - axis[1]).abs() <= CLIMB_LEVEL
                && failed.iter().all(|x| flat(*x, q) > STAND_FAILED_NEAR)
            {
                places.push((q, t));
            }
        };
        nav.spread(p, STAND_LOOK, true, &speed, &|_, _| true, &mut visit);
        let mut best: Option<(f32, ColumnPlan)> = None;
        for (q, t) in places {
            let side = self.column_face(w, axis, toward(axis, q));
            let foot = self.on_ground(
                [
                    axis[0] + side[0] * PILLAR_WIDTH,
                    axis[1],
                    axis[2] + side[1] * PILLAR_WIDTH,
                ],
                axis[1],
            );
            let plan = ColumnPlan {
                axis,
                top,
                stand: q,
                foot,
                walk: t,
                made_f: f,
            };
            let to = walls::paint_to(foot[1], top);
            let (least, most) = walls::paint_band(to, q[1]);
            let far = flat(q, foot);
            if far < least + STAND_INSIDE || far > most - STAND_INSIDE {
                continue;
            }
            let Some(nav) = self.nav.as_ref() else {
                return;
            };
            let muzzle = [q[0], q[1] + gun::MUZZLE_UP, q[2]];
            if !nav.grid.takes_ink(q[0], q[1], q[2], nav.water)
                || !self.lane_clear(axis, side, flat(q, axis))
                || !nav
                    .grid
                    .clear_line(muzzle, [foot[0], foot[1] + 0.5, foot[2]])
                || !nav.grid.clear_line(muzzle, [foot[0], to, foot[2]])
            {
                continue;
            }
            // The feet are out of reach once on the wall. Before it is down, getting there sooner gains nothing
            let lane = far / SWIM;
            let begins = t.max(lands_in);
            // Only what its texture says is missing of that side gets painted
            let missing = self
                .column_word(
                    w,
                    walls::Up {
                        base: foot,
                        top: on_top,
                        face: foot,
                        hold: None,
                    },
                )
                .map_or(to - foot[1], |(from, to)| to - from);
            let paint_frames = walls::paint_frames_about(missing);
            let safe_at = begins + paint_frames + lane;
            let bites = fc
                .chasers
                .iter()
                .filter(|c| (flat(c.pos, q) - c.reach) / c.speed.max(0.01) < safe_at)
                .count();
            let steep = (to - (q[1] + gun::MUZZLE_UP)).atan2(far).to_degrees();
            let mut cost = begins
                + lane
                + paint_frames
                + bites as f32 * STAND_BITE
                + self.crowd_cost(w, fc, q, t)
                + (steep - STAND_STEEP).max(0.0) * STAND_STEEP_COST;
            if flat(q, axis) < crate::danger::PILLAR_RAIN {
                cost += STAND_RAIN;
            }
            if kept.is_some_and(|c| flat(c.stand, q) < 1.0) {
                cost -= STAND_KEPT;
            }
            if best.is_none_or(|(c, _)| cost < c) {
                best = Some((cost, plan));
            }
        }
        self.column_plan = best.map(|(_, plan)| plan);
        // Nowhere within reach near it, for as long as that goes on: it stays left for a while. A look that found nothing once is mostly the look: feet on the enemy's ink see little by
        // their speed, and feet on no cell of the map nothing at all (F: b175, job 20, frame 6803, no place from a slope, left for 1200 frames: its 8 fish shot from under it, its 3
        // eggs left up there for a Snatcher, the wave lost with none)
        if self.column_plan.is_some() {
            self.no_plan_since = None;
        } else {
            let since = *self.no_plan_since.get_or_insert(w.f);
            self.no_plan_tried = w.f;
            if w.f >= since + NO_PLAN_FOR && flat(axis, p) < STAND_FURTHEST * 2.0 {
                self.no_plan_since = None;
                self.leave_wall(on_top, w.f);
            }
        }
    }

    /// A place for a column's paint did not go: the next plan looks elsewhere, until too many have failed
    pub(crate) fn stand_failed(&mut self, at: [f32; 3], f: u64) {
        self.stands_failed.retain(|(_, until)| *until > f);
        self.stands_failed.push((at, f + STAND_FAILED_FOR));
        let Some(c) = self.column_plan.take() else {
            return;
        };
        let tried = self
            .stands_failed
            .iter()
            .filter(|(q, _)| flat(*q, c.axis) < STAND_FURTHEST * 2.0)
            .count();
        if tried >= STAND_TRIES {
            self.leave_wall([c.axis[0], c.top, c.axis[2]], f);
        }
    }
}
