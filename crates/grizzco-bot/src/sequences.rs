//! Action sequences: what the feet and the gun might do for the next seconds, as data. One grammar
//! for all of it: a short list of parts, each a movement (along the map's way to a place, up a
//! wall, staying, off along a way, for eggs, a refill), with the gun's policy ([`Gun`]) and what
//! ends it ([`End`]).
//!
//! What is enumerated comes from the map (`Nav`'s flood and its walls), the boss windows
//! ([`crate::goals`]) and the Eel's geometry: its head's way over its own ground, its driver's as
//! it comes by.

use crate::brain::{Brain, SWIM, WALK};
use crate::danger::Forecast;
use crate::geom::{dist, flat};
use crate::goals::Key;
use crate::nav::{JUMP_UP, Nav};
use crate::paint::Owner;
use crate::walls::Up;
use crate::world::World;

/// What the gun is for in a part
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Gun {
    /// On its way somewhere the swim is a swim, and the gun meets only what would bite first
    Meet,
    /// Held fire on what comes in reach
    Comers,
    /// A boss's shots when they tell, what comes after it, what bites first before its kill is had
    Boss(Key),
    /// A boss's shots whenever they tell, whatever comes
    BossFirst(Key),
    /// As [`Gun::Meet`], and with the feet on the enemy's ink the way ahead painted, shots low along it at the gun's rate, and swum where
    /// they land: the player's crossing of it ("cross the enemy's ink painting ahead"), which the mind runs with the paint its shots lay
    /// (`rollout`'s `paint_ahead`) and the hands go as it does (`Proposal::paints_ahead`)
    PaintAhead,
    /// The fresh ground of this Flipper-Flopper's ring, after what would bite first
    Ring(Key),
    /// A bomb into this Flyfish's next launcher, or before this Maws as it comes up, the feet going on as a squid till R goes down; what would
    /// bite first is met ([`crate::rollout::lives`]'s lobs)
    Bomb(Key),
    /// The gun apart from the feet with a fork's choice: the part's own gun as its template gave it
    /// ([`Gun::own`]), and what was chosen of the gun's target for the rest of the part where it
    /// was contested
    Apart(Apart),
}

/// A part's gun with a fork's choice ([`Gun::Apart`]): its own gun by its word in [`Gun`]'s order
/// with its boss, and the choice
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Apart {
    own: u8,
    boss: Key,
    pub choice: Choice,
}

/// What a run's fork chose of the gun's target for the rest of its part
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Choice {
    /// Kept off this boss: what the gun was on goes on (where its shots began to count, or where it is the one taken up after a kill)
    Off(Key),
    /// This boss first of those whose shots count (where its shots began to count with the gun on another, or after a kill)
    First(Key),
}

impl Choice {
    /// In a few words
    pub fn says(self) -> String {
        match self {
            Choice::Off(k) => format!("the gun kept off the boss #{}", k.0),
            Choice::First(k) => format!("the boss #{} first", k.0),
        }
    }
}

impl Gun {
    /// The part's own gun as its template gave it: itself but for a fork's choice ([`Gun::Apart`])
    pub fn own(self) -> Gun {
        match self {
            Gun::Apart(a) => match a.own {
                0 => Gun::Meet,
                1 => Gun::Comers,
                2 => Gun::Boss(a.boss),
                3 => Gun::BossFirst(a.boss),
                6 => Gun::Ring(a.boss),
                7 => Gun::Bomb(a.boss),
                _ => Gun::PaintAhead,
            },
            g => g,
        }
    }

    /// The boss the part is for, as its template made it: its own gun's on a boss
    pub fn boss(self) -> Option<Key> {
        match self.own() {
            Gun::Boss(k) | Gun::BossFirst(k) => Some(k),
            _ => None,
        }
    }

    /// The choice a fork made of it, if any
    pub fn choice(self) -> Option<Choice> {
        match self {
            Gun::Apart(a) => Some(a.choice),
            _ => None,
        }
    }

    /// The part's own gun with a fork's choice ([`Gun::Apart`])
    pub fn chose(self, choice: Choice) -> Gun {
        let (own, boss) = match self.own() {
            Gun::Meet => (0, (0, 0)),
            Gun::Comers => (1, (0, 0)),
            Gun::Boss(k) => (2, k),
            Gun::BossFirst(k) => (3, k),
            Gun::Ring(k) => (6, k),
            Gun::Bomb(k) => (7, k),
            _ => (4, (0, 0)),
        };
        Gun::Apart(Apart { own, boss, choice })
    }
}

/// Whether the gun apart from the feet has its say in a part with this act
/// ([`crate::rollout::mind`]'s rule): a way, a run, a stay, a back-off, the eggs' way and a lure's
/// wait, where the feet go as they will and the gun goes free; not up a wall or a Fish Stick, a
/// wall's strip, a refill or a relay's throw, whose gun is their chain's
pub fn gun_free(act: &Act) -> bool {
    matches!(
        act,
        Act::Go(_) | Act::Run(_) | Act::Hold | Act::Flee | Act::Eggs
    )
}

/// What ends a part besides its frames: whichever comes first
#[derive(Clone, Debug, Default, PartialEq)]
pub struct End {
    /// It runs so long at the most
    pub frames: u32,
    /// The place it goes to is come to
    pub arrived: bool,
    /// The boss of its gun is dead
    pub dead: bool,
    /// The tank is at least so full
    pub ink: Option<f32>,
    /// An egg has been banked in it
    pub banked: bool,
    /// An egg is on the back
    pub taken: bool,
    /// With the feet on a Fish Stick's top, a lesser under them comes up within so many frames by
    /// its clock ([`crate::rollout::RISE_WAIT`]), or is coming up
    pub rise: Option<f32>,
}

impl End {
    pub fn frames(frames: u32) -> Self {
        Self {
            frames,
            ..Self::default()
        }
    }
}

/// A way over the stage to a place
#[derive(Clone, Debug, PartialEq)]
pub struct Route {
    pub to: [f32; 3],
    pub near: f32,
    /// The map's way, its points, and what it takes, frames
    pub points: Vec<[f32; 3]>,
    pub frames: f32,
}

/// What the feet do in a part
#[derive(Clone, Debug, PartialEq)]
pub enum Act {
    /// Along the map's way to a place
    Go(Route),
    /// Up a wall from its foot, in so many frames
    Climb { up: Up, frames: f32 },
    /// Stay here
    Hold,
    /// Off along a way
    Run([f32; 2]),
    /// Click once and walk this way through all three releases. Flights outlive the part.
    Special(Box<crate::special::Volley>),
    /// Off from what is near, its way found again as it goes
    Flee,
    /// To the nearest egg, and home with it
    Eggs,
    /// A squid at rest on our ink, the tank filling
    Refill,
    /// Up a Fish Stick's side, which the map knows nothing of, to its top: its strip painted from where the feet stand (`up` false: they stay
    /// there for it) or the swim up it (`up`), in about so many frames; what runs it is the brain's own climb for what lies up there
    /// (`Brain::climb_for_egg`)
    Column {
        axis: [f32; 3],
        top: f32,
        frames: f32,
        up: bool,
    },
    /// A jump toward a place with B held from its first frame, till the feet are down again: onto a Slammin' Lid's top ([`crate::lidtop`]), which no
    /// way of the map's goes to
    Leap { to: [f32; 3] },
}

/// One part of a sequence: what the feet do, what the gun does, what ends it
#[derive(Clone, Debug, PartialEq)]
pub struct Part {
    pub act: Act,
    pub gun: Gun,
    pub end: End,
}

impl Part {
    pub fn hold(frames: u32, gun: Gun) -> Self {
        Self {
            act: Act::Hold,
            gun,
            end: End {
                frames,
                dead: matches!(gun, Gun::Boss(_) | Gun::BossFirst(_)),
                ..End::default()
            },
        }
    }

    /// A straight move of so many frames
    pub fn run(way: [f32; 2], frames: u32, gun: Gun) -> Self {
        Self {
            act: Act::Run(way),
            gun,
            end: End::frames(frames),
        }
    }

    /// One part in a few words
    pub fn says(&self) -> String {
        let gun = match self.gun.own() {
            Gun::Meet | Gun::Apart(_) => String::new(),
            Gun::PaintAhead => ", painting the way ahead on the enemy's ink".into(),
            Gun::Ring(k) => format!(", painting the ring of #{}", k.0),
            Gun::Bomb(k) => format!(", a bomb for #{}", k.0),
            Gun::Comers => ", gun on what comes".into(),
            Gun::Boss(k) => format!(", gun on the boss #{}", k.0),
            Gun::BossFirst(k) => format!(", gun on the boss #{} first", k.0),
        };
        let gun = match self.gun.choice() {
            Some(c) => format!("{gun}, {}", c.says()),
            None => gun,
        };
        let end = &self.end;
        let mut until: Vec<String> = Vec::new();
        if end.arrived {
            until.push("there".into());
        }
        if end.dead {
            until.push("it is dead".into());
        }
        if let Some(x) = end.ink {
            until.push(format!("the tank is {x:.2}"));
        }
        if end.banked {
            until.push("an egg is banked".into());
        }
        if end.taken {
            until.push("an egg is held".into());
        }
        if let Some(m) = end.rise {
            until.push(format!("what stands under it comes up within {m:.0}"));
        }
        until.push(format!("{} frames", end.frames));
        let act = match &self.act {
            Act::Go(r) => format!(
                "go to ({:.1}, {:.1}, {:.1}) in about {:.0}",
                r.to[0], r.to[1], r.to[2], r.frames
            ),
            Act::Climb { up, frames } => format!(
                "up the wall from ({:.1}, {:.1}, {:.1}) to {:.1} at ({:.1}, {:.1}) in about {frames:.0}",
                up.base[0], up.base[1], up.base[2], up.top[1], up.top[0], up.top[2]
            ),
            Act::Hold => "stay".into(),
            Act::Run(d) => format!("run along ({:.2}, {:.2})", d[0], d[1]),
            Act::Special(v) => format!(
                "Triple Inkstrike at {:.1?}, walking along {:.2?}",
                v.targets, v.way
            ),
            Act::Flee => "off from what is near".into(),
            Act::Eggs => "to the nearest egg and home".into(),
            Act::Refill => "fill the tank here".into(),
            Act::Leap { to } => format!("jump toward ({:.1}, {:.1}, {:.1})", to[0], to[1], to[2]),
            Act::Column {
                axis,
                top,
                frames,
                up,
            } => format!(
                "{} the Fish Stick at ({:.1}, {:.1}, {:.1}) to {top:.1} in about {frames:.0}",
                if *up { "up" } else { "paint the side of" },
                axis[0],
                axis[1],
                axis[2]
            ),
        };
        format!("{act}{gun}, till {}", until.join(" or "))
    }
}

/// How near a Fish Stick's axis a place is on its top, and how far under the top's height (the look's own, `rollout`'s)
const ON_TOP_NEAR: f32 = 3.0;
const ON_TOP_UNDER: f32 = 0.6;

/// Whether a place is on the top of a Fish Stick standing on this axis
pub(crate) fn on_top_of(axis: [f32; 3], q: [f32; 3]) -> bool {
    flat(axis, q) < ON_TOP_NEAR && q[1] >= axis[1] + crate::tactics::PILLAR_TOP - ON_TOP_UNDER
}

/// A sequence of parts
#[derive(Clone, Debug)]
pub struct Sequence {
    pub parts: Vec<Part>,
    /// The template it comes from, for the trace
    pub name: &'static str,
}

/// The most parts a sequence has, and what a sequence's frames may come to in all
pub const PARTS_MOST: usize = 6;

impl Sequence {
    pub fn new(name: &'static str, parts: Vec<Part>) -> Self {
        Self { parts, name }
    }
}

/// A place the map gets the feet to: by the flood's frames, over its level and its ink
#[derive(Clone, Copy, Debug)]
pub struct Spot {
    pub at: [f32; 3],
    pub frames: f32,
    /// Its way goes up a wall
    pub up: bool,
    /// Its neighbourhood is the sea's edge, where a knock goes in
    pub shore: bool,
}

/// How far spots are gathered, frames of the feet's own way; the lattice they are taken on, and how
/// far over the feet a spot is `up`
const SPOTS_WITHIN: f32 = 420.0;
/// How near a way keeps its head, coming after the feet, at the least
const HEAD_KEPT: f32 = 2.6;
const SPOT_CELL: f32 = 1.5;
const SPOT_LEVEL: f32 = 1.0;
const SPOT_UP: f32 = 1.2;
/// What a route search may take, frames
const ROUTE_WITHIN: f32 = 900.0;
/// How far a place is on a route's own way the feet are there
const ARRIVE_NEAR: f32 = 0.8;
/// A spot's lead of the head by its ground below which the head gets there first
const EEL_LEAD: f32 = 30.0;

/// The Eel's head's table the brain holds ([`Brain::plan_eel`]), the frames since it was made at
/// present `f`, and whether its flood got anywhere
fn head_table_of(brain: &Brain, f: u64) -> (Option<alloc::sync::Arc<Vec<f32>>>, f32, bool) {
    let Some((t, made)) = brain.eel_ground.as_ref() else {
        return (None, 0.0, false);
    };
    let heard = t.iter().any(|v| v.is_finite());
    (Some(t.clone()), f.saturating_sub(*made) as f32, heard)
}

/// A way out goes no less and no more frames than this by the flood, and how many of them are taken
const WAY_OUT_LEAST: f32 = 60.0;
const WAY_OUT_MOST: f32 = 330.0;
const WAYS_OUT: usize = 5;

/// A drop over a Step from the Steel Eel ([`Enumerator::step_drops`]): offered with its head this
/// near the feet, about its 3 s of way at its speed; from a ledge this near and this close to the
/// feet's height, down at least this much; how many, how far apart their ledges; and how far past
/// its foot the feet go
const STEP_DROP_HEAD: f32 = 16.0;
const STEP_DROP_REACH: f32 = 12.0;
const STEP_LEVEL: f32 = 1.0;
const STEP_DROP_LEAST: f32 = 1.0;
const STEP_DROPS: usize = 3;
const STEP_DROPS_APART: f32 = 3.0;
const STEP_PAST: f32 = 1.5;
/// How far over the water line a Step's foot is dry ground: the 15.5 ground east of the 19.5
/// platform at high tide's 15.0
const STEP_DRY: f32 = 0.3;

/// What enumeration needs of the world around the feet, found once for a decision
pub struct Ground {
    /// Every place the feet's flood gets to, one a lattice cell, the soonest first
    pub spots: Vec<Spot>,
    /// The Eel's head's frames to each cell of the grid, by the ground it goes by
    head_times: Option<alloc::sync::Arc<Vec<f32>>>,
    /// The frames since that table was made, at this decision, and whether its flood went anywhere ([`head_table_of`])
    head_age: f32,
    head_heard: bool,
    /// The flood these come from, whose ways there are kept ([`Nav::tree`]), and where it began
    tree: Option<crate::nav::Tree>,
    /// With an Eel, the flood that keeps ahead of its head as it comes straight for the feet, whose ways there are kept: where a place is
    /// got to ahead of it, and not by going past it
    chased: Option<crate::nav::Tree>,
    /// The floods that go up no wall over [`LOW_WALL`], and none that takes paint: the ways onto a high place by its low step and by its ramps,
    /// which [`routes`] offers beside the map's shortest where that goes up a wall
    low: Option<crate::nav::Tree>,
    ramps: Option<crate::nav::Tree>,
    from: [f32; 3],
    /// The frames from now its floods begin at: none for the feet's own, a run's for the ground where it leaves them ([`Ground::at`]); what
    /// a spot's frames are added to where they are held against what comes (the Eel's head, what chases, a boss's window)
    t0: f32,
    /// The Steel Eel's head as its floods begin, where there is one
    head: Option<[f32; 3]>,
}

/// Every place the feet's flood from a place gets to within so many frames, by the ink as it is, one a lattice cell ([`SPOT_CELL`],
/// [`SPOT_LEVEL`]), the soonest first; `base` the ground the feet stand on, which a spot [`SPOT_UP`] over is up from
fn flood_spots(
    nav: &mut Nav,
    paint: &crate::paint::PaintMap,
    f: u64,
    from: [f32; 3],
    base: f32,
    within: f32,
) -> Vec<Spot> {
    let speed = |q: [f32; 3]| match paint.owner(q[0], q[2], f).0 {
        Owner::Ours => SWIM,
        Owner::Enemy => crate::brain::WADE_TAPPED,
        Owner::Neither => WALK,
    };
    let mut spots: Vec<Spot> = Vec::new();
    let mut seen: alloc::collections::BTreeSet<(i32, i32, i32)> = Default::default();
    let mut visit = |q: [f32; 3], t: f32| {
        let key = (
            (q[0] / SPOT_CELL).floor() as i32,
            (q[2] / SPOT_CELL).floor() as i32,
            (q[1] / SPOT_LEVEL).floor() as i32,
        );
        if seen.insert(key) {
            spots.push(Spot {
                at: q,
                frames: t,
                up: q[1] >= base + SPOT_UP,
                shore: false,
            });
        }
    };
    nav.spread(from, within, true, &speed, &|_, _| true, &mut visit);
    for s in spots.iter_mut() {
        s.shore = nav.is_shore(s.at[0], s.at[2]);
    }
    spots.sort_by(|a, b| a.frames.total_cmp(&b.frames));
    spots
}

/// The highest wall that is a low one: a way up it is offered beside one up a taller wall, and
/// taken before it where nothing else differs (`decide`'s rank)
pub const LOW_WALL: f32 = 3.0;

impl Ground {
    /// The places the feet get to from where they are, by the map
    pub fn new(brain: &mut Brain, w: &World, fc: &Forecast) -> Self {
        let head = fc.eel.as_ref().map(|e| e.head());
        Self::at(brain, w, fc, w.pos(), 0.0, head)
    }

    /// The places the feet get to from a place they are at `t0` frames from now, with the Eel's
    /// head at `head` then, by the map: the ground of the sequences that go on from where a run
    /// leaves the feet, its floods begun there
    pub fn at(
        brain: &mut Brain,
        w: &World,
        fc: &Forecast,
        p: [f32; 3],
        t0: f32,
        head: Option<[f32; 3]>,
    ) -> Self {
        let f = w.f;
        let (head_times, head_age, head_heard) = head_table_of(brain, f);
        // Over the ground under the feet, not the feet: a place over a jump's feet is no higher than the ground it left
        let base = brain
            .nav
            .as_ref()
            .and_then(|n| n.grid.ground(p[0], p[1] + 0.5, p[2]))
            .unwrap_or(p[1]);
        let paint = &brain.paint;
        let Some(nav) = brain.nav.as_mut() else {
            return Self {
                spots: Vec::new(),
                head_times,
                head_age,
                head_heard,
                tree: None,
                chased: None,
                low: None,
                ramps: None,
                from: p,
                t0,
                head,
            };
        };
        let speed = |q: [f32; 3]| match paint.owner(q[0], q[2], f).0 {
            Owner::Ours => SWIM,
            Owner::Enemy => crate::brain::WADE_TAPPED,
            Owner::Neither => WALK,
        };
        let spots = flood_spots(nav, paint, f, p, base, SPOTS_WITHIN);
        let tree = Some(nav.tree());
        // And the flood ahead of the Eel's head, coming straight after the feet: a place is got to this much ahead of it
        let chased = head.filter(|_| fc.eel.is_some()).map(|h| {
            let mut away = |_: [f32; 3], _: f32, _: f32| ();
            let allow = |_: [f32; 3], _: f32, off: f32| off > HEAD_KEPT;
            nav.spread_chased(
                p,
                SPOTS_WITHIN,
                true,
                &speed,
                (h, crate::danger::EEL_SPEED),
                &allow,
                &mut away,
            );
            nav.tree()
        });
        // And the ways that keep to low walls and to none, by the same ground
        let mut floods = [LOW_WALL, crate::nav::JUMP_UP].map(|most| {
            nav.spread_up_to(p, SPOTS_WITHIN, most, &speed, &mut |_, _| ());
            Some(nav.tree())
        });
        Self {
            spots,
            head_times,
            head_age,
            head_heard,
            tree,
            chased,
            low: floods[0].take(),
            ramps: floods[1].take(),
            from: p,
            t0,
            head,
        }
    }

    /// The frames an Eel's head takes to a place by its own ground: none where it has no way; its
    /// table read as the brain's own plan reads it ([`Ground::head_frames_read`])
    pub fn head_frames(&self, nav: &Nav, q: [f32; 3]) -> Option<f32> {
        self.head_frames_read(nav, q, true)
    }

    /// The frames from now an Eel's head takes to a place: `as_planned` as [`Brain::plan_eel`] and
    /// its looks read its table, the frames since the table was made taken off (what was the
    /// soonest from where the head was is the soonest from where it is now, less those), and where
    /// its ground has the head nowhere, its flood left in the sea as it rises or shut in where it
    /// starts, as the crow flies from where it is, but for a place well over it that the ground has
    /// no way up to
    fn head_frames_read(&self, nav: &Nav, q: [f32; 3], as_planned: bool) -> Option<f32> {
        let t = self.head_times.as_ref()?;
        let (ix, iz) = nav.grid.cell_of(q[0], q[2])?;
        let by_ground = t
            .get(iz * nav.grid.nx + ix)
            .copied()
            .filter(|v| v.is_finite());
        let Some(head) = self.head.filter(|_| as_planned) else {
            return by_ground;
        };
        match by_ground {
            Some(g) => Some((g - self.head_age).max(0.0)),
            None if self.head_heard && q[1] > head[1] + crate::tactics::EEL_OVER_HEAD => None,
            None => Some(self.t0 + flat(head, q) / crate::danger::EEL_SPEED),
        }
    }
}

/// The map's ways to a place, as parts, up to two: the way ahead of the Eel's head, coming after the feet, and the plain shortest (one way where
/// they are the same); along the ground, up a wall where one is in the way, and on. From another place than the feet's, a search for the one
/// way there
pub fn routes(
    brain: &mut Brain,
    w: &World,
    ground: &Ground,
    from: [f32; 3],
    to: [f32; 3],
    near: f32,
    gun: Gun,
) -> Vec<Vec<Part>> {
    if flat(ground.from, from) < 0.01
        && let Some(nav) = brain.nav.as_ref()
    {
        let mut out: Vec<Vec<Part>> = Vec::new();
        // The tallest wall of the ways so far: a way up no wall over the low one is offered where one of them goes up a taller, and one up no
        // painted wall where one of them goes up any
        let mut tallest = 0.0f32;
        for (k, tree) in [
            ground.chased.as_ref(),
            ground.tree.as_ref(),
            ground.low.as_ref(),
            ground.ramps.as_ref(),
        ]
        .into_iter()
        .enumerate()
        {
            let Some(tree) = tree else { continue };
            if (k == 2 && tallest <= LOW_WALL) || (k == 3 && tallest <= JUMP_UP) {
                continue;
            }
            let Some(mut points) = nav.path_in(tree, to) else {
                continue;
            };
            if points.len() < 2 {
                continue;
            }
            // What the place asks for and no more: the way's last points within its reach
            while points.len() > 2 && flat(points[points.len() - 2], to) < near {
                points.pop();
            }
            let parts = parts_of(nav, &points, near, gun);
            tallest = tallest.max(walls_of(&parts));
            // A way over the enemy's ink, the gun free, is crossed painting ahead too, the player's way of it: one more to weigh
            let painted = painted_ahead(brain, w, gun, &points, &parts);
            if !parts.is_empty() && !out.contains(&parts) {
                out.push(parts);
            }
            if let Some(painted) = painted.filter(|p| !out.contains(p)) {
                out.push(painted);
            }
        }
        return out;
    }
    route_parts(brain, w, from, to, near, gun)
        .map(|(p, _)| vec![p])
        .unwrap_or_default()
}

/// A way with so many of its points on the enemy's ink is also offered crossed painting ahead
const PAINT_AHEAD_FROM: usize = 2;

/// The same way's parts crossing the enemy's ink painting ahead ([`Gun::PaintAhead`]), where the gun is free on it ([`Gun::Meet`]) and
/// [`PAINT_AHEAD_FROM`] of its points or more are on the enemy's ink; none else
pub(crate) fn painted_ahead(
    brain: &Brain,
    w: &World,
    gun: Gun,
    points: &[[f32; 3]],
    parts: &[Part],
) -> Option<Vec<Part>> {
    let on_it = points
        .iter()
        .filter(|q| brain.paint.owner(q[0], q[2], w.f).0 == Owner::Enemy)
        .count();
    (gun == Gun::Meet && on_it >= PAINT_AHEAD_FROM).then(|| {
        parts
            .iter()
            .map(|p| match p.act {
                Act::Go(_) => Part {
                    gun: Gun::PaintAhead,
                    ..p.clone()
                },
                _ => p.clone(),
            })
            .collect()
    })
}

/// The tallest wall a sequence's parts go up, its foot to its top: none, 0
pub fn walls_of(parts: &[Part]) -> f32 {
    parts
        .iter()
        .filter_map(|p| match &p.act {
            Act::Climb { up, .. } => Some(up.top[1] - up.base[1]),
            _ => None,
        })
        .fold(0.0, f32::max)
}

/// The map's way to a place from another than the feet's, by a search, as parts
pub fn route_parts(
    brain: &mut Brain,
    w: &World,
    from: [f32; 3],
    to: [f32; 3],
    near: f32,
    gun: Gun,
) -> Option<(Vec<Part>, f32)> {
    let f = w.f;
    let paint = &brain.paint;
    let nav = brain.nav.as_mut()?;
    let speed = |q: [f32; 3]| match paint.owner(q[0], q[2], f).0 {
        Owner::Ours => SWIM,
        Owner::Enemy => crate::brain::WADE_TAPPED,
        Owner::Neither => WALK,
    };
    let on_ground = nav
        .grid
        .ground(to[0], to[1] + 0.5, to[2])
        .is_some_and(|g| (g - to[1]).abs() < 0.6);
    let done =
        move |q: [f32; 3], _: f32| flat(q, to) < near && (!on_ground || (q[1] - to[1]).abs() < 1.0);
    let h = |q: [f32; 3]| (flat(q, to) - near).max(0.0) / SWIM;
    if flat(from, to) < near && (!on_ground || (from[1] - to[1]).abs() < 1.0) {
        return Some((Vec::new(), 0.0));
    }
    let (points, frames) = nav.route(from, f, ROUTE_WITHIN, &speed, &|_, _| 0.0, &done, &h)?;
    Some((parts_of(nav, &points, near, gun), frames))
}

/// A path's points as parts: a walk along the ground to each wall's foot, the wall, and on
fn parts_of(nav: &Nav, points: &[[f32; 3]], near: f32, gun: Gun) -> Vec<Part> {
    let mut parts = Vec::new();
    let mut start = 0usize;
    let frames_of = |from: usize, till: usize| -> f32 {
        points[from..=till]
            .windows(2)
            .map(|s| dist(s[0], s[1]) / WALK)
            .sum::<f32>()
    };
    let walk = |parts: &mut Vec<Part>, from: usize, till: usize, last: bool| {
        if till <= from {
            return;
        }
        let end = points[till];
        let frames = frames_of(from, till);
        parts.push(Part {
            act: Act::Go(Route {
                to: end,
                near: if last { near } else { ARRIVE_NEAR },
                points: points[from..=till].to_vec(),
                frames,
            }),
            gun,
            end: End {
                frames: (frames * 1.6 + 60.0) as u32,
                arrived: true,
                ..End::default()
            },
        });
    };
    for i in 0..points.len().saturating_sub(1) {
        let (a, b) = (points[i], points[i + 1]);
        if b[1] - a[1] > JUMP_UP && !nav.jump_between(a, b) {
            walk(&mut parts, start, i, false);
            let up = Up::step(a, b);
            let height = b[1] - a[1];
            let frames = crate::walls::paint_frames_about(height) + height / crate::walls::SWIM_UP;
            // The wall's strip takes the gun: a climb with the gun on a boss in its window had the
            // drive's paint and the boss's shots take turns at the trigger, and the strip was never
            // done, where the mind went up in 72
            parts.push(Part {
                act: Act::Climb { up, frames },
                gun: Gun::Meet,
                end: End {
                    frames: (frames * 1.8 + 40.0) as u32,
                    arrived: true,
                    ..End::default()
                },
            });
            start = i + 1;
        }
    }
    if points.len() >= 2 {
        walk(&mut parts, start, points.len() - 1, true);
    }
    parts
}

/// A Fish Stick's side takes this much longer to paint than `walls::paint_frames_about` has it, the
/// aim creeping up to its top (`walls`'s top wait, at most 30)
pub(crate) const COLUMN_TOP_WAIT: f32 = 14.0;

/// The frames of a Fish Stick's climb from its stand, a strip of `rise` up its side with the tank
/// at `ink`: the paint as the brain's climb has it (`Brain::climb`: the tank filled to what the
/// strip takes first, then the sweep, [`COLUMN_TOP_WAIT`] more for the column), and the swim up it
/// ([`crate::walls::SWIM_UP`])
pub(crate) fn column_climb(rise: f32, ink: f32) -> (f32, f32) {
    // The drive's own rule: the tank filled to what a strip takes, the aim to its first shot and
    // its shots' hold, no wait at the top; the swim up with B as it comes onto the side
    if crate::walls::strip_climb() {
        let fill = (crate::walls::STRIP_INK - ink).max(0.0) / crate::rollout::TANK_FILLS;
        let paint =
            crate::walls::strip_paint_mind(crate::walls::STRIP_FROM, crate::walls::STRIP_TO) + fill;
        return (
            paint,
            crate::walls::STRIP_WALL_RAMP + rise / crate::walls::SWIM_UP,
        );
    }
    let fill = (crate::tactics::CLIMB_INK - ink).max(0.0) / crate::rollout::TANK_FILLS;
    let paint = crate::walls::paint_frames_about(rise) + fill + COLUMN_TOP_WAIT;
    (paint, rise / crate::walls::SWIM_UP)
}

/// A Fish Stick's climb as the mind's parts: its strip painted from the stand for so many frames
/// (none, no such part), then the swim up its side in so many, over its top
pub(crate) fn column_parts(axis: [f32; 3], top: f32, paint: Option<f32>, swim: f32) -> Vec<Part> {
    let mut parts = Vec::new();
    if let Some(paint) = paint {
        parts.push(Part {
            act: Act::Column {
                axis,
                top,
                frames: paint,
                up: false,
            },
            gun: Gun::Meet,
            end: End::frames(paint.ceil().max(1.0) as u32),
        });
    }
    parts.push(Part {
        act: Act::Column {
            axis,
            top,
            frames: swim.max(1.0),
            up: true,
        },
        gun: Gun::Meet,
        end: End {
            frames: (swim * 1.8 + 40.0) as u32,
            arrived: true,
            ..End::default()
        },
    });
    parts
}

pub struct Enumerator<'a> {
    pub brain: &'a mut Brain,
    pub w: &'a World,
    pub fc: &'a Forecast,
    pub ground: &'a Ground,
}

impl Enumerator<'_> {
    /// The map's ways out of here: of the flood's spots, by each eighth of the compass the one
    /// farthest that its head is not at before the feet (by its own ground, or where none of it
    /// comes; with no Eel, the farthest), the feet's way to it ([`routes`])
    pub fn ways_out(&mut self) -> Vec<Vec<Part>> {
        let p = self.ground.from;
        let mut best: [Option<(f32, [f32; 3])>; 8] = [None; 8];
        {
            let Some(nav) = self.brain.nav.as_ref() else {
                return Vec::new();
            };
            for s in &self.ground.spots {
                if s.shore || s.frames < WAY_OUT_LEAST || s.frames > WAY_OUT_MOST {
                    continue;
                }
                // Its frames from now: from where the ground's floods begin, and those
                let there = s.frames + self.ground.t0;
                let lead = match self.ground.head_frames(nav, s.at) {
                    Some(t) => t - there,
                    None if self.fc.eel.is_some() => 300.0,
                    None => 0.0,
                };
                if self.fc.eel.is_some() && lead < EEL_LEAD {
                    continue;
                }
                // What chases the feet on foot gets there later, by their pace
                let crowd = self
                    .fc
                    .chasers
                    .iter()
                    .map(|c| (flat(c.pos, s.at) - c.reach).max(0.0) / c.speed.max(0.01) - there)
                    .fold(f32::INFINITY, f32::min)
                    .min(200.0);
                let k = {
                    let a = (s.at[2] - p[2]).atan2(s.at[0] - p[0]);
                    (((a / core::f32::consts::FRAC_PI_4).round() as i32).rem_euclid(8)) as usize
                };
                let worth = lead.min(300.0) + crowd + s.frames * 0.5;
                if best[k].is_none_or(|b| worth > b.0) {
                    best[k] = Some((worth, s.at));
                }
            }
        }
        let mut ends: Vec<(f32, [f32; 3])> = best.into_iter().flatten().collect();
        ends.sort_by(|a, b| b.0.total_cmp(&a.0));
        let mut out: Vec<Vec<Part>> = Vec::new();
        for (_, at) in ends.into_iter().take(WAYS_OUT) {
            out.extend(routes(
                self.brain,
                self.w,
                self.ground,
                p,
                at,
                ARRIVE_NEAR,
                Gun::Meet,
            ));
        }
        out.retain(|w| !w.is_empty() && w.len() < PARTS_MOST);
        out
    }

    /// Down a Step the Steel Eel's head cannot take, with the head near: its rules close every
    /// Step, so it goes round by its own way while the feet, a kid's, walk off the ledge
    /// (steel-eel.md: away with the back turned, over ground the head must go round)
    pub fn step_drops(&mut self) -> Vec<Vec<Part>> {
        let Some(head) = self.ground.head.filter(|_| self.fc.eel.is_some()) else {
            return Vec::new();
        };
        let p = self.ground.from;
        if flat(head, p) > STEP_DROP_HEAD {
            return Vec::new();
        }
        let Some(t) = crate::navtable::loaded(self.w.stage) else {
            return Vec::new();
        };
        // Its foot out of the water: at high tide every Step off the 15.5 ground east of the 19.5
        // platform goes down to 13.1 to 14.4, into the sea at 15.0
        let water = self
            .brain
            .nav
            .as_ref()
            .map_or(f32::NEG_INFINITY, |n| n.water);
        let mut drops: Vec<(f32, [f32; 3], [f32; 3])> = t
            .steps()
            .into_iter()
            .filter(|(take, land)| {
                land[1] < take[1] - STEP_DROP_LEAST
                    && land[1] > water + STEP_DRY
                    && (take[1] - p[1]).abs() <= STEP_LEVEL
                    && flat(*take, p) <= STEP_DROP_REACH
                    && flat(*land, head) > flat(p, head)
            })
            .map(|(take, land)| (flat(take, p), take, land))
            .collect();
        drops.sort_by(|a, b| a.0.total_cmp(&b.0));
        let mut picked: Vec<([f32; 3], [f32; 3])> = Vec::new();
        for (_, take, land) in drops {
            if picked
                .iter()
                .all(|(t0, _)| flat(*t0, take) >= STEP_DROPS_APART)
            {
                picked.push((take, land));
            }
            if picked.len() >= STEP_DROPS {
                break;
            }
        }
        let mut out = Vec::new();
        for (take, land) in picked {
            let along = crate::geom::unit2([land[0] - take[0], land[2] - take[2]]);
            let past = [
                land[0] + along[0] * STEP_PAST,
                land[1],
                land[2] + along[1] * STEP_PAST,
            ];
            for mut parts in routes(
                self.brain,
                self.w,
                self.ground,
                p,
                past,
                ARRIVE_NEAR,
                Gun::Meet,
            ) {
                // Down there, off from what is near: the head goes round
                parts.push(Part {
                    act: Act::Flee,
                    gun: Gun::Meet,
                    end: End::frames(90),
                });
                if parts.len() <= PARTS_MOST && !out.contains(&parts) {
                    out.push(parts);
                }
            }
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    use crate::nav::Nav;
    use crate::terrain::Grid;
    use crate::world::Tracker;
    use crate::world::testing::*;

    /// The Eel's head's table read as the brain's own plan reads it: the frames since it was made
    /// off its frames, and where its flood got nowhere (in the sea as the Eel rises, or shut in
    /// where it starts) as the crow flies, but for a place well over a head whose flood went
    /// somewhere; read, the frames as they are and nowhere as never
    #[test]
    fn the_heads_table_is_read_as_the_plan_reads_it() {
        let nav = Nav::new(Grid::flat(40, 40, 15.5), 9.0);
        let cells = nav.grid.nx * nav.grid.nz;
        let at = |x: f32, z: f32| {
            let (ix, iz) = nav.grid.cell_of(x, z).unwrap();
            iz * nav.grid.nx + ix
        };
        let head = [2.0, 15.5, 2.0];
        let ground = |times: Vec<f32>, age: f32, heard: bool| Ground {
            spots: Vec::new(),
            head_times: Some(alloc::sync::Arc::new(times)),
            head_age: age,
            head_heard: heard,
            tree: None,
            chased: None,
            low: None,
            ramps: None,
            from: [0.0; 3],
            t0: 0.0,
            head: Some(head),
        };
        let q = [12.0, 15.5, 2.0];
        // A table made 30 frames ago: the head has gone on since
        let mut times = vec![f32::INFINITY; cells];
        times[at(q[0], q[2])] = 150.0;
        let g = ground(times, 30.0, true);
        assert_eq!(g.head_frames_read(&nav, q, false), Some(150.0));
        assert_eq!(g.head_frames_read(&nav, q, true), Some(120.0));
        // A flood that got nowhere: as the crow flies, 10 off at its pace
        let g = ground(vec![f32::INFINITY; cells], 0.0, false);
        assert_eq!(g.head_frames_read(&nav, q, false), None);
        let crow = g
            .head_frames_read(&nav, q, true)
            .expect("as the crow flies");
        assert!(
            (crow - 10.0 / crate::danger::EEL_SPEED).abs() < 1e-3,
            "{crow}"
        );
        // One shut in where it starts: the same on its level, and none well over it
        let mut times = vec![f32::INFINITY; cells];
        times[at(head[0], head[2])] = 0.0;
        let g = ground(times, 0.0, true);
        assert!(g.head_frames_read(&nav, q, true).is_some());
        assert_eq!(g.head_frames_read(&nav, [12.0, 20.0, 2.0], true), None);
    }

    /// Flat ground with a platform 3.0 over it in the middle, from x 4 to 12 and z 4 to 12
    fn brain() -> Brain {
        let mut grid = Grid::flat(240, 240, 15.5);
        grid.ox = -60.0;
        grid.oz = -60.0;
        let grid = grid.platform((128, 160), (128, 160), 19.0);
        Brain::new(Some(Nav::new(grid, 9.0)))
    }

    fn scene(me: [f32; 3], foes: Vec<gameplay_data::state::Entity>) -> (World, Forecast) {
        let r = row(10, player(me), foes);
        let w = Tracker::default().see(&r).unwrap();
        let fc = Forecast::new(&w);
        (w, fc)
    }

    /// A way to a place up a wall is the walk to its foot, the wall, and the walk on
    #[test]
    fn a_way_up_a_wall_is_a_walk_a_climb_and_a_walk() {
        let mut b = brain();
        let (w, _) = scene([0.0, 15.5, 0.0], vec![]);
        let (parts, _) = route_parts(
            &mut b,
            &w,
            [0.0, 15.5, 8.0],
            [10.0, 19.0, 8.0],
            1.0,
            Gun::Meet,
        )
        .expect("a way up");
        let climbs = parts
            .iter()
            .filter(|p| matches!(p.act, Act::Climb { .. }))
            .count();
        let goes = parts.iter().filter(|p| matches!(p.act, Act::Go(_))).count();
        assert_eq!(climbs, 1, "{parts:?}");
        assert!(goes >= 1, "{parts:?}");
        // Over flat ground there is nothing to climb
        let (flat_way, _) = route_parts(
            &mut b,
            &w,
            [0.0, 15.5, 8.0],
            [-20.0, 15.5, 8.0],
            1.0,
            Gun::Meet,
        )
        .unwrap();
        assert!(
            flat_way.iter().all(|p| matches!(p.act, Act::Go(_))),
            "{flat_way:?}"
        );
    }

    /// The mind's climb of a Fish Stick's side is the drive's strip: the aim's way to its first
    /// shot and the ramp of its 6 shots ([`crate::walls::strip_paint_frames`]), the tank filled to
    /// what a strip takes, no wait at the top; the swim up with B as it comes onto the side.
    /// Without, the sweep's frames
    #[test]
    fn the_minds_column_climb_under_the_strip_is_the_drives() {
        use crate::walls::{STRIP_FROM, STRIP_INK, STRIP_TO, STRIP_WALL_RAMP, SWIM_UP};
        let (paint, swim) = column_climb(10.0, 1.0);
        let strip = crate::walls::strip_paint_mind(STRIP_FROM, STRIP_TO);
        assert_eq!((paint, swim), (strip, STRIP_WALL_RAMP + 10.0 / SWIM_UP));
        // A low tank fills to what the strip takes, not to the sweep's 30 shots
        let (low, _) = column_climb(10.0, 0.05);
        assert!((low - strip - (STRIP_INK - 0.05) / crate::rollout::TANK_FILLS).abs() < 1e-3);
    }
}
