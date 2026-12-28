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
use crate::geom::Hyp;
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

const GAP_SAME_PLACE: f32 = 1.5;
/// What walks after the feet from off their level: how far off it counts so, how near they it is
/// looked for, how far its way is looked along, and how near their height its way's end is theirs
const WALK_OFF_LEVEL: f32 = 2.5;
const WALK_ROUND_NEAR: f32 = 30.0;
const WALK_ROUND_LOOK: f32 = 60.0;
/// What a walker the grid finds no way for in its look waits before it is on the feet's level, frames: the end of the look ahead's 5 s
const WALK_NONE_WAITS: f32 = 300.0;
const WALK_ON_LEVEL: f32 = 1.0;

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

/// How far places are looked for, frames; how often; how many of each sort, how far apart; how much
/// over the feet is high ground; how much of it has to be ours round about for a patch of ours
const PLACES_LOOK: f32 = 300.0;
const PLACES_EVERY: u64 = 15;
const PLACES_LEAST: f32 = 24.0;
const PLACES_EACH: usize = 3;
/// Under a salvo: how many ways round, and how far a place may be in frames: what is in the air and to come takes about this long
const SALVO_PLACES: usize = 8;
const SALVO_PLACE_FRAMES: f32 = 240.0;
/// Under a salvo, the nearest ground out of every missile's zone too: how many, how far a place may
/// be in frames, how far apart, how far out of a zone's edge, and what being off our ink and having
/// a lesser there first count for, frames
const SALVO_OUT: usize = 6;
const SALVO_OUT_FRAMES: f32 = 150.0;
const SALVO_OUT_APART: f32 = 2.0;
const SALVO_OUT_MARGIN: f32 = 0.3;
const SALVO_OUT_NOT_OURS: f32 = 15.0;
const SALVO_OUT_CHASED: f32 = 60.0;
const PLACES_APART: f32 = 6.0;
const PLACE_HIGH: f32 = 2.5;
const PATCH_ROUND: f32 = 2.0;
/// What a place's way costs over the plain flood's frames at the start of each wall: the flood counts paint and swim, this the going about
const NOTHING_NEAR_FOR_PLACES: f32 = 30.0;
/// The lattice of points near the feet: how far in frames (some 3 s), its cell in units across and in height
const POINTS_LOOK: f32 = 180.0;
const POINT_CELL: f32 = 1.5;
const POINT_LEVEL: f32 = 2.0;
/// A place on a wall: held at this far over its foot, the least over what walks under it that
/// nothing hit in the jobs, where our ink holds a little further up, on walls this much taller at
/// the least, and how many of them
const WALL_HOLD_UP: f32 = 2.6;
const WALL_HOLD_INK: f32 = 0.3;
const WALL_POINTS: usize = 12;

/// What chases a column's stand costs it ([`Brain::plan_column`]), from what [`Brain::crowd_cost`]
/// says of the place and the frames from now to the feet's leaving it for the wall (`safe_at`:
/// there, the strip, the lane): what chases is worth its margin over that leaving, not its own way
/// alone, so that a stand left at once for a side ours to 7.5 is worth more than one further off
/// for a strip painted whole there with the Chums a second later; off, the crowd as it says
pub(crate) fn column_crowd(crowd: f32, safe_at: f32) -> f32 {
    crowd + CROWD_WORTH * safe_at.min(CROWD_ENOUGH)
}

/// How far round from a column's side a stand for that side's strip may stand, as the cosine of the
/// angle at the axis: a strip's shots go toward the axis (`walls::side_pitch` along the way to it),
/// so from 30 degrees round they meet the side within 0.6 of its middle, and from 45 at its edge,
/// off the lane a squid swims up from under them
const COLUMN_FACING: f32 = 0.866;

/// Whether a stand on the way `from` out of a column's axis faces the side whose way out is `side`
/// for its strip: within [`COLUMN_FACING`] of it; any place the side is the nearest to, off
pub(crate) fn faces_its_side(from: [f32; 2], side: [f32; 2]) -> bool {
    from[0] * side[0] + from[1] * side[1] >= COLUMN_FACING
}

/// How far the feet move from where a column's plan was made before it is made again
/// ([`moved_since`]): as far as the feet may be from a stand and be at it ([`STAND_NEAR`]; C)
const STAND_MOVED: f32 = STAND_NEAR;

/// Whether the feet at `p` have moved [`STAND_MOVED`] from where a column's plan was made: its
/// stands' costs are walks from there, and a plan made from where the feet were a second before
/// kept its far stand for its 45 frames and then by its keep bias; off, never
fn moved_since(c: &ColumnPlan, p: [f32; 3]) -> bool {
    flat(c.from, p) > STAND_MOVED
}

/// How near and how far from its axis a stand is looked for: past that a shot does not reach
const STAND_NEAREST: f32 = 3.0;
const STAND_FURTHEST: f32 = 8.5;
/// What is kept of the band a shot allows: for the feet's slide, and for an aim that lags
const STAND_INSIDE: f32 = 0.4;
/// How far the feet are looked after, in frames of going, and how often the place is looked at again
const STAND_LOOK: f32 = 600.0;
const STAND_EVERY: u64 = 45;
/// How far the map's way to a stand is looked for, frames, and how near its end is the stand, flat
/// and in height
const STAND_WAY_LOOK: f32 = 1200.0;
const STAND_WAY_NEAR: f32 = 1.0;
const STAND_WAY_HIGH: f32 = 1.0;
/// Frames the place planned counts as nearer than it is: another has to be that much better
const STAND_KEPT: f32 = 40.0;
/// What each costs a place, in frames: something that gets there before the feet are on the wall (a shot's 18
/// frames and the turn to it), the enemy's ink underfoot (a tap), a Fish Stick's rain, which covers what is
/// painted there; and what our own ink gains, a tank's refill while it goes (all G)
const STAND_BITE: f32 = 35.0;
const STAND_ENEMY: f32 = 25.0;
const STAND_RAIN: f32 = 20.0;
const STAND_OURS: f32 = 10.0;
/// Over this elevation the aim goes slowly, and it costs this many frames a degree
const STAND_STEEP: f32 = 50.0;
const STAND_STEEP_COST: f32 = 1.0;
/// A Fish Stick on its way: units a frame in the air, and frames from over its place to down
const PILLAR_FLIES: f32 = 0.154;
const PILLAR_HANGS: f32 = 130.0;
/// A Fish Stick on its way by its behaviour state, frames: its rise (4) before it flies, its hang
/// over its place (6) and its drop (7) to down (8), each from the frames it has been in that state
/// (`state_time`)
const PILLAR_RISES: f32 = 72.0;
const PILLAR_HANGS_OVER: f32 = 72.0;
const PILLAR_DROPS: f32 = 59.0;

/// The frames until a Fish Stick on its way is down at its place ([`crate::tactics::landing_of`]'s), by its behaviour state and the frames
/// it has been in it: none for one that is not on its way. Before it has a state it is taken as rising from now
pub(crate) fn lands_in(s: &crate::world::Foe) -> Option<f32> {
    let to = crate::tactics::landing_of(s)?;
    let t = if s.raw.state_time.is_finite() {
        s.raw.state_time.max(0.0)
    } else {
        0.0
    };
    let flies = flat(s.pos, to) / PILLAR_FLIES;
    Some(match s.raw.behaviour_state {
        5 => flies + PILLAR_HANGS_OVER + PILLAR_DROPS,
        6 => (PILLAR_HANGS_OVER - t).max(0.0) + PILLAR_DROPS,
        7 => (PILLAR_DROPS - t).max(0.0),
        4 => (PILLAR_RISES - t).max(0.0) + flies + PILLAR_HANGS_OVER + PILLAR_DROPS,
        _ => PILLAR_RISES + flies + PILLAR_HANGS_OVER + PILLAR_DROPS,
    })
}
/// Behind a downed Scrapper: how near and far from it, how far round from straight behind (the
/// cosine; shots land from within 60 degrees of its back), what is looked at in frames, how far off
/// is best and what a unit off that costs, frames
const REAR_NEAREST: f32 = 4.6;
const REAR_FURTHEST: f32 = 8.5;
const REAR_COS: f32 = 0.6;
const REAR_LOOK: f32 = 130.0;
const REAR_BEST: f32 = 6.0;
const REAR_OFF_COST: f32 = 3.0;
/// A rear's stand by the sea: what of the lessers getting to it before the rear's kill is done
/// would knock the feet into it, by the share of their kind's knocks that go that far
/// (`rollout::knock_share`), costs this many frames for all of it: the window and more
const REAR_SEA_FRAMES: f32 = 600.0;
const REAR_KILL_FRAMES: f32 = 84.0;
/// A Steelhead's stand: how near and far from its axis, how far along the line of fire its bomb may
/// be (a shot's reach less a margin), what is looked at in frames, how far off is best and what a
/// unit off that costs in frames, and what a unit of height over it is worth, up to how much
const FISH_STAND_LOOK: f32 = 300.0;
/// What a unit of height over a Fish Stick's foot is worth for a place to shoot its fish from,
/// frames, up to how much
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
/// A place that would not go is left for this long, frames, with what lies this near it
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
/// What each near the straight way to a place costs, frames, and how near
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
    /// The frames its strip takes from the stand by what its side's texture held when it was made (`Brain::column_word`: only what is
    /// missing is painted, as the hands' strip paints it); none where not worked out
    pub paint: Option<f32>,
    /// Where the feet were when it was made: it is made again once they have moved [`STAND_MOVED`]
    /// from there
    pub from: [f32; 3],
}

impl ColumnPlan {
    /// Whether the paint can be fired from here, as [`walls`] will judge it
    pub fn in_band(&self, p: [f32; 3]) -> bool {
        let (least, most) = walls::paint_band(
            walls::column_paint_to(self.foot[1], self.axis[1], self.top),
            p[1],
        );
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
    /// Frames to it then by the map's way, walls and gaps included, and where the feet were then
    pub frames: f32,
    pub from: [f32; 3],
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

/// Whether a stopped Scrapper, its front turned to feet at a place, would have ground behind it for a stand at its rear once down
pub(crate) fn rear_has_ground(nav: &crate::nav::Nav, pos: [f32; 3], feet: [f32; 3]) -> bool {
    let away = toward(feet, pos);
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
}

/// The spot of a Fish Stick's circle a shot from a place would hold, as an angle round its axis, if
/// there is one in reach: the game's law's ([`crate::fishlaw::spot`], the one place the drive, the
/// hands and the mind's runs aim at), else its sums ([`fish_in_reach_sums`])
pub(crate) fn fish_in_reach(axis: [f32; 3], q: [f32; 3]) -> Option<f32> {
    crate::fishlaw::spot(axis, q).map(|at| {
        let d = toward(axis, at);
        d[1].atan2(d[0])
    })
}

/// The spot of a Fish Stick's circle a shot from a place would hold by the sums, as an angle round its axis, if there is one in reach: its near
/// side, or round from there as far as the aim has to be off straight up. None where a shot does not get there
pub(crate) fn fish_in_reach_sums(axis: [f32; 3], q: [f32; 3]) -> Option<f32> {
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
    // By the same sums as the shot itself, a shot's fall and all: what a line's length alone calls
    // in reach had the feet standing for a shot the gun would not take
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
            if (dx - dir[0] * on).hyp(dz - dir[1] * on) < CROWD_WAY_NEAR {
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
        // The Flyfish's by the map's way, walls and ink and all, for the look's walk there: a
        // straight line in the mind stopped at a wall short of it, the window was lost there and so
        // was every move for it
        let f = w.f;
        let from = w.pos();
        let paint = &self.paint;
        self.flyfish_way = flyfish.and_then(|q| {
            let nav = self.nav.as_mut()?;
            let speed = |at: [f32; 3]| match paint.owner(at[0], at[2], f).0 {
                Owner::Ours => SWIM,
                Owner::Enemy => WADE_TAPPED,
                Owner::Neither => WALK,
            };
            let (_, frames) = nav.route(
                from,
                f,
                STAND_WAY_LOOK,
                &speed,
                &|_, _| 0.0,
                &|at, _| flat(at, q) < STAND_WAY_NEAR && (at[1] - q[1]).abs() < STAND_WAY_HIGH,
                &|at| flat(at, q) / SWIM,
            )?;
            Some((q, frames, f, from))
        });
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

    /// A place's frames from the feet where they are now: the flood's from where it began, by how
    /// far the feet now are from the place against how far they were
    pub(crate) fn frames_from_here(&self, place: &Place, now: [f32; 3]) -> f32 {
        let was = dist(self.places_from, place.at).max(1.0);
        (place.frames * dist(now, place.at) / was).max(1.0)
    }

    /// Where to stand for a Steelhead: far and high, for near it its armoured body stands between
    /// the feet and the bomb on its head, the line free, and got to before its wind-up is over. The
    /// places there are to be, as the map has them, walls and gaps and all at their cost: high
    /// ground the nearest first, patches of our ink, the feet's home. What the look ahead makes of
    /// them is its own; nothing here says which, so its search is blind to none of them. Where the
    /// feet might be, for what chases them
    pub(crate) fn plan_places(&mut self, w: &World, fc: &Forecast) {
        if w.f < self.places_f + PLACES_EVERY {
            return;
        }
        self.places_f = w.f;
        self.places_from = w.pos();
        self.places.clear();
        self.points.clear();
        let p = w.pos();
        if !fc.salvo
            && !w
                .foes
                .iter()
                .any(|s| s.alive() && flat(s.pos, p) < NOTHING_NEAR_FOR_PLACES)
        {
            return;
        }
        let (f, home) = (w.f, self.home);
        // With a Flyfish's course on, all of it within a bomb's range of that launcher: its
        // missiles follow the feet anywhere, and the furthest each way took them out of the next
        // throw's reach
        let ring = self.flyfish_ring(w);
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
        let in_range = |q: [f32; 3]| ring.is_none_or(|r| crate::tactics::into_ring(q, r).1 <= 0.0);
        let mut far: [Option<Place>; SALVO_PLACES] = [None; SALVO_PLACES];
        // And the nearest out of every missile's zone that is to land, each by what it costs to be at: its frames, off our ink, a lesser there first
        let landing: Vec<&crate::danger::Zone> =
            fc.zones.iter().filter(|z| z.name == "missile").collect();
        let chasers = &fc.chasers;
        let mut out: Vec<(f32, Place)> = Vec::new();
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
            if salvo
                && t <= SALVO_OUT_FRAMES
                && in_range(q)
                && !landing.is_empty()
                && landing
                    .iter()
                    .all(|z| flat(q, z.centre) >= crate::danger::MISSILE_SAFE + SALVO_OUT_MARGIN)
            {
                let mut cost = t;
                if paint.owner(q[0], q[2], f).0 != Owner::Ours {
                    cost += SALVO_OUT_NOT_OURS;
                }
                if chasers
                    .iter()
                    .any(|c| (flat(c.pos, q) - c.reach).max(0.0) / c.speed.max(0.01) < t)
                {
                    cost += SALVO_OUT_CHASED;
                }
                out.push((
                    cost,
                    Place {
                        at: q,
                        frames: t,
                        up: false,
                        wall: None,
                    },
                ));
            }
            if salvo
                && t <= SALVO_PLACE_FRAMES
                && in_range(q)
                && paint.owner(q[0], q[2], f).0 != Owner::Enemy
            {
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
        out.sort_by(|a, b| a.0.total_cmp(&b.0));
        let mut nearest: Vec<Place> = Vec::with_capacity(SALVO_OUT);
        for (_, d) in out {
            if nearest.len() >= SALVO_OUT {
                break;
            }
            if !nav.is_shore(d.at[0], d.at[2])
                && nearest.iter().all(|o| flat(o.at, d.at) >= SALVO_OUT_APART)
            {
                nearest.push(d);
            }
        }
        self.places.extend(nearest);
        // On the walls at the foot of the lattice's places, where our ink holds high enough to stay
        // as a squid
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
        // What walks after the feet from off their level, up or down, by the ground's own way to
        // them, ramps and steps and no climbs: how much longer that is than straight. Up a wall
        // only the feet go, so a place whose one way in is a long ramp is one they get to late, and
        // up and down it the feet get round them; with the game's own ways a way it has is a late
        // arrival however long, and only one the grid finds none for in its look is put at the end
        // of the look, never at none
        let chasing: Vec<&crate::danger::Chaser> =
            fc.chasers.iter().chain(fc.out_of_height.iter()).collect();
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
        // It stands still through a throw, and so the place does: one made as it turned is kept to
        // its end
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

    /// Where to stand behind a downed Scrapper: its rear is all that takes a shot then, and for
    /// some 240 frames of which its driver's 14 shots take 84. Behind it by what the ground allows,
    /// not by a sum that may lie off a platform's edge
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
            // What comes to it before the kill is done, and how much of its knocks would carry the feet over the sea from there
            let sea = fc
                .chasers
                .iter()
                .filter(|c| {
                    (flat(c.pos, q) - c.reach).max(0.0) / c.speed.max(0.01) <= t + REAR_KILL_FRAMES
                })
                .map(|c| {
                    self.sea_along(
                        q,
                        toward(c.pos, q),
                        crate::rollout::knock_reach(c.kind)[3] + 1.0,
                    )
                    .map_or(0.0, |d| crate::rollout::knock_share(c.kind, d))
                })
                .fold(0.0f32, f32::max);
            let cost = t
                + self.crowd_cost(w, fc, q, t)
                + (flat(q, pos) - REAR_BEST).abs() * REAR_OFF_COST
                + sea * REAR_SEA_FRAMES;
            if best.is_none_or(|(c, _, _)| cost < c) {
                best = Some((cost, q, t));
            }
        }
        // None found from here, the last one for it stays until one is, and the next frame looks
        // again: a roll's arc or a step off a ledge took the feet past what the search reaches, and
        // the rear's kill was no candidate for those frames
        let kept = self.rear_plan.filter(|r| r.key == key);
        self.rear_plan = best
            .map(|(_, stand, frames)| RearPlan {
                key,
                stand,
                made_f: frame,
                frames,
                from: p,
            })
            .or(kept);
    }

    /// Where to stand at a stopped Scrapper: its front follows the feet until it goes down and then
    /// stays, so its rear will point away from where they are then, and where its rear points is
    /// the feet's to choose. What is behind it from here has to be ground the feet can get to; if
    /// not, some place round it from which it is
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
        let open = |nav: &crate::nav::Nav, from: [f32; 3]| rear_has_ground(nav, pos, from);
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

    /// The Fish Stick whose fish are to be shot, from where the feet are: no search ([`Brain::plan_fish_stand`])
    pub(crate) fn fish_here(&mut self, w: &World) {
        self.fish_stand =
            self.column_wanted(w)
                .filter(|_| self.fish_to_shoot(w))
                .map(|(axis, _)| FishStand {
                    axis,
                    stand: w.pos(),
                    made_f: w.f,
                });
    }

    /// Where the fish of a Fish Stick that stands or is coming can be shot from, off it: the
    /// player's way, from a height or the level, the trigger held on one spot of their circle as
    /// they go by
    pub(crate) fn plan_fish_stand(&mut self, w: &World, fc: &Forecast) {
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
        let said_for = Some((axis, gun::weapon()));
        if self.fish_reach_for != said_for {
            self.fish_reach_for = said_for;
            self.fish_reach.clear();
        }
        let said = &mut self.fish_reach;
        let mut places: Vec<([f32; 3], f32, f32)> = Vec::new();
        let mut visit = |q: [f32; 3], t: f32| {
            let angle = *said
                .entry(q.map(f32::to_bits))
                .or_insert_with(|| fish_in_reach(axis, q));
            if let Some(angle) = angle {
                places.push((q, t, angle));
            }
        };
        nav.spread(p, FISH_STAND_LOOK, true, &speed, &|_, _| true, &mut visit);
        let Some(nav) = self.nav.as_ref() else {
            return;
        };
        let crowd_cost = |q: [f32; 3], t: f32| self.crowd_cost(w, fc, q, t);
        let mut scored: Vec<(f32, [f32; 3], f32)> = Vec::new();
        for (q, t, angle) in places {
            let spot = crate::tactics::fish_place(axis, angle);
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
            scored.push((cost, q, t));
        }
        // Under the game's law a stand's cost has its fish's kill from there too, the law's frames from its arrival
        // ([`crate::fishlaw::kill_frames`]): the stands soonest by the rest are tried first, none past the best's whole
        let fish = Some({
            w.foes
                .iter()
                .find(|s| {
                    s.raw.kind == KIND_PILLAR
                        && s.alive()
                        && flat(landing_of(s).unwrap_or(s.pos), axis) < 1.0
                })
                .and_then(|s| {
                    crate::fishlaw::Fish::of(s, self.kill_facts(w, s).map_or(0.0, |k| k.opens))
                })
        })
        .flatten();
        let mut best: Option<(f32, [f32; 3])> = None;
        if let Some(f) = fish {
            scored.sort_by(|a, b| a.0.total_cmp(&b.0));
            let most = crate::goals::FISH_KILL_MOST;
            let mut bound: Vec<(f32, usize, f32, [f32; 3], f32)> = scored
                .iter()
                .enumerate()
                .map(|(i, &(base, q, t))| {
                    let least = crate::fishlaw::kill_frames_least(&f, q, t, most, Some(&nav.grid))
                        .map_or(most, |l| l.min(most));
                    (base + least, i, base, q, t)
                })
                .collect();
            bound.sort_by(|a, b| a.0.total_cmp(&b.0).then(a.1.cmp(&b.1)));
            let mut won: Option<(f32, usize, [f32; 3])> = None;
            for (least, i, base, q, t) in bound {
                if won.is_some_and(|(c, _, _)| least > c) {
                    break;
                }
                let kill =
                    crate::fishlaw::kill_frames(&f, q, t, most, Some(&nav.grid)).unwrap_or(most);
                if won.is_none_or(|(c, j, _)| base + kill < c || (base + kill == c && i < j)) {
                    won = Some((base + kill, i, q));
                }
            }
            best = won.map(|(c, _, q)| (c, q));
        } else {
            for (cost, q, _) in scored {
                if best.is_none_or(|(c, _)| cost < c) {
                    best = Some((cost, q));
                }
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

    /// Where the feet go to get a column's side painted: looked at again every so often, by what is
    /// on the way and what will be there, and at once when a place failed. (a measure's) each place
    /// on stderr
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
        // There, and it does not do from there
        if let Some(c) = kept
            && flat(p, c.stand) <= STAND_ARRIVE
            && !c.in_band(p)
        {
            self.stand_failed(c.stand, w.f);
        }
        if let Some(c) = self.column_plan.filter(|c| flat(c.axis, axis) < 1.0)
            && w.f < c.made_f + STAND_EVERY
            && !moved_since(&c, p)
        {
            return;
        }
        // The place planned counts as nearer than it is, but not once the feet have moved from
        // where it was planned: its walk was from there
        let kept = self
            .column_plan
            .filter(|c| flat(c.axis, axis) < 1.0 && !moved_since(c, p));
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
            let mut plan = ColumnPlan {
                axis,
                top,
                stand: q,
                foot,
                walk: t,
                made_f: f,
                paint: None,
                from: p,
            };
            let to = walls::column_paint_to(foot[1], axis[1], top);
            let (least, most) = walls::paint_band(to, q[1]);
            let far = flat(q, foot);
            if far < least + STAND_INSIDE || far > most - STAND_INSIDE {
                continue;
            }
            if !faces_its_side(toward(axis, q), side) {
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
            let word = self.column_word(
                w,
                walls::Up {
                    base: foot,
                    top: on_top,
                    face: foot,
                    hold: None,
                },
            );
            let paint_frames = if walls::strip_climb() {
                // By its strip's shots from what its ours holds from the foot
                let held = word.map_or(walls::STRIP_FROM, |(from, _)| {
                    (from - axis[1]).max(walls::STRIP_FROM)
                });
                walls::strip_paint_mind(held, walls::STRIP_TO)
            } else {
                walls::paint_frames_about(word.map_or(to - foot[1], |(from, to)| to - from))
            };
            plan.paint = Some(paint_frames);
            let safe_at = begins + paint_frames + lane;
            let bites = fc
                .chasers
                .iter()
                .filter(|c| (flat(c.pos, q) - c.reach) / c.speed.max(0.01) < safe_at)
                .count();
            let steep = (to - (q[1] + gun::MUZZLE_UP)).atan2(far).to_degrees();
            let crowd = column_crowd(self.crowd_cost(w, fc, q, t), safe_at);
            let mut cost = begins
                + lane
                + paint_frames
                + bites as f32 * STAND_BITE
                + crowd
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
        // Nowhere within reach near it, for as long as that goes on: it stays left for a while. A
        // look that found nothing once is mostly the look: feet on the enemy's ink see little by
        // their speed, and feet on no cell of the map nothing at all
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::world::Tracker;
    use crate::world::testing::*;

    /// What chases a column's stand is counted by its margin over the feet's leaving it
    /// ([`column_crowd`]): of two stands whose chasers come 80 frames apart, the one left 100
    /// frames sooner costs less; off, the one the chasers get to later
    #[test]
    fn a_columns_stand_counts_what_chases_by_its_margin() {
        // Each stand: its frames to the feet's leaving it (there, the strip, the lane) and the frames what chases takes to get there
        let cost =
            |safe_at: f32, reached: f32| safe_at + column_crowd(-CROWD_WORTH * reached, safe_at);
        let (near, far) = ((120.0, 200.0), (220.0, 280.0));
        assert!(cost(near.0, near.1) < cost(far.0, far.1));
        // Past what counts at all, the leaving is all
        assert_eq!(column_crowd(-CROWD_WORTH * CROWD_ENOUGH, 500.0), 0.0);
    }

    /// A column's plan is made again once the feet have moved [`STAND_MOVED`] from where it was
    /// made ([`moved_since`]), within its 45 frames and without its keep bias; off, never by that
    #[test]
    fn a_columns_plan_is_made_again_once_the_feet_have_moved() {
        let plan = ColumnPlan {
            axis: [-31.75, 19.6, -2.0],
            top: 29.6,
            stand: [-24.25, 19.5, -1.25],
            foot: [-30.75, 19.5, -2.0],
            walk: 85.0,
            made_f: 100,
            paint: None,
            from: [-31.7, 17.3, 5.1],
        };
        assert!(!moved_since(&plan, [-31.6, 17.4, 4.6]));
        assert!(moved_since(&plan, [-30.2, 18.8, 2.2]));
    }

    /// A stand paints the side it faces from within 30 degrees of that side's way out
    /// ([`faces_its_side`]); off, any place whose nearest side it is
    #[test]
    fn a_columns_stand_faces_its_side() {
        let south = [0.0, 1.0];
        let at = |deg: f32| [deg.to_radians().cos(), deg.to_radians().sin()];
        assert!(faces_its_side(at(90.0), south));
        assert!(faces_its_side(at(65.0), south));
        assert!(!faces_its_side(at(47.0), south));
        assert!(!faces_its_side(at(130.0), south));
    }

    /// A Fish Stick on its way is down once it has risen, flown, hung and dropped, less the frames it has spent; one that is down or has no place is none
    #[test]
    fn a_fish_stick_on_its_way_is_down_by_its_states_clock() {
        let to = [-31.75, 19.52, -2.0];
        let at = |state: u8, t: f32, pos: [f32; 3]| {
            let mut s = salmonid(KIND_PILLAR, pos, 320);
            s.behaviour_state = state;
            s.state_time = t;
            s.aim = to;
            let w = Tracker::default()
                .see(&row(10, player([0.0, 15.5, 0.0]), vec![s]))
                .unwrap();
            lands_in(&w.foes[0])
        };
        let far = [-61.44, 20.99, 1.39];
        let flies = flat(far, to) / PILLAR_FLIES;
        let rising = at(4, 12.0, far).unwrap();
        assert!((rising - (60.0 + flies + 72.0 + 59.0)).abs() < 1e-3);
        assert!((rising - 382.0).abs() < 8.0, "{rising}");
        assert!((at(5, 40.0, far).unwrap() - (flies + 131.0)).abs() < 1e-3);
        assert!((at(6, 27.0, to).unwrap() - (45.0 + 59.0)).abs() < 1e-3);
        assert!((at(7, 36.0, to).unwrap() - 23.0).abs() < 1e-3);
        assert_eq!(at(7, 80.0, to), Some(0.0));
        assert_eq!(at(8, 0.0, to), None);
    }
}
