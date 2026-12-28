//! Paths over the ground grid: A* over steps between the surfaces of cells, in frames. Each step costs
//! the frames it takes at the speed the caller gives for that place (swimming our ink, walking, wading
//! the enemy's), more near the water and where nobody has stood, plus what the forecast says of being
//! there at the frame it gets there. So moving things are planned around in time without a time axis
//! in the graph: a place counts by when it is reached.
//!
//! A cell's surface is a node. A step up is at most `STEP`, a drop anything to `DROP`, and no wall
//! may stand in the way at body height. A wall up to [`UP_MOST`] is a step too, with its own cost in
//! frames, [`up_cost`]: a jump where one gets up it, else paint and a swim. The brain's `WallMove` walks it.

use crate::geom::Hyp;
use crate::navtable::FxMap;
use crate::terrain::Grid;
use std::cell::RefCell;
use std::cmp::Ordering;
use std::collections::BinaryHeap;
use std::rc::Rc;

/// Highest a walker steps up
pub(crate) const STEP: f32 = 0.45;
/// Furthest it drops
pub const DROP: f32 = 12.0;
/// The highest wall that is a way up: paint reaches further, the swim takes longer than a way round
pub const UP_MOST: f32 = 6.5;
/// The most a jump gets the feet up, a held one
pub const JUMP_UP: f32 = 1.55;
/// The highest step a jump from the enemy's ink gets onto
pub const JUMP_UP_ENEMY: f32 = 0.95;
/// `GB_ROADS=<file>`, a tide's
pub(crate) fn roads_file(tide: u8) -> Option<String> {
    std::env::var("GB_ROADS")
        .ok()
        .map(|p| format!("{p}.{tide}"))
}

/// The stage's roads at a tide, read once from their file for the process and all its copies
pub(crate) fn roads_kept(tide: u8) -> Option<&'static Roads> {
    static KEPT: std::sync::OnceLock<(u8, Option<Roads>)> = std::sync::OnceLock::new();
    let of = KEPT.get_or_init(|| {
        (
            tide,
            roads_file(tide)
                .and_then(|p| std::fs::read(p).ok())
                .and_then(|b| Roads::read(&b)),
        )
    });
    of.1.as_ref().filter(|_| of.0 == tide)
}

/// Frames of a jump at a wall: the 30 up to its top and those to come down, some of which go on
const JUMP_FRAMES: f32 = 40.0;
/// The share of jumps up a wall the drive begins that are not on its top 60 frames later
const JUMP_MISSES: f32 = 0.35;
/// Frames a wall's paint takes: to aim and its rest at the top, and for each unit up ([`crate::walls`])
const UP_PAINT_FRAMES: f32 = 25.0;
const UP_PAINT_PER: f32 = 5.5;
/// Squid up a painted wall, units a frame ([`crate::walls::SWIM_UP`])
const WALL_SWIM: f32 = crate::walls::SWIM_UP;
/// The frames a walk takes over a cell, about: a climb's wait costs what that long a walk there would
const UP_RISK_FRAMES: f32 = 5.0;

/// What a wall of some height costs on the way, in frames: a jump, or paint and a swim
pub fn up_cost(height: f32) -> f32 {
    if height <= JUMP_UP {
        JUMP_FRAMES
    } else {
        UP_PAINT_FRAMES + height * UP_PAINT_PER + height / WALL_SWIM
    }
}
/// A swim jump, B at a swim's speed with ZL down through the air: how fast it rises and falls, and
/// goes along, a margin taken off what was seen
pub const JUMP_RISE: f32 = 0.119;
pub const JUMP_FALL: f32 = 0.0068;
pub const JUMP_ALONG: f32 = 0.145;
/// The ground behind a takeoff that makes the speed, units: top speed by frame 10 of a swim, at 1.2
/// units
pub const JUMP_RUN_UP: f32 = 1.5;
/// The ground a landing has beyond it, for one that comes down a little long
const JUMP_LAND_ROOM: f32 = 0.5;
/// The speed a swim jump takes off at the least, as the drive takes it: a swim's
pub const JUMP_SPEED_LEAST: f32 = 0.14;
/// The speed a jump over so far takes at its takeoff: what goes along is what it left with
pub fn jump_speed_for(reach: f32, drop: f32) -> f32 {
    (reach + JUMP_LAND_ROOM) / jump_frames(drop).max(1.0)
}

/// Frames in the air of a jump down to so far under the takeoff (above it, negative)
pub fn jump_frames(drop: f32) -> f32 {
    (JUMP_RISE
        + (JUMP_RISE * JUMP_RISE + 2.0 * JUMP_FALL * drop)
            .max(0.0)
            .sqrt())
        / JUMP_FALL
}

/// Under this above the water line, a place nobody stood on is not ground
const DRY_MARGIN: f32 = 0.3;
/// How far over the water line the ground a boss's eggs come down on from the water is, and how far
/// off its place it is looked for
const ASHORE_OVER: f32 = 2.0 * DRY_MARGIN;
const ASHORE_MOST: f32 = 10.0;
/// A place kept jobs stood on counts as ground this near the line
const WET_STOOD: f32 = 0.2;

#[derive(Clone, Copy, PartialEq)]
struct Open {
    cost: f32,
    node: u32,
}

impl Eq for Open {}
impl Ord for Open {
    fn cmp(&self, other: &Self) -> Ordering {
        other
            .cost
            .total_cmp(&self.cost)
            .then(self.node.cmp(&other.node))
    }
}
impl PartialOrd for Open {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

/// Adjacent surfaces in the order a spread considers them. Only plain steps
/// have a final terrain answer. All faces, including those whose foot is
/// walkable only by way of a climb, still consult the live state in order.
struct Step {
    to: u32,
    at: [f32; 3],
    diagonal: bool,
    clear: bool,
}

/// This belongs to the grid so replacing the stage replaces its steps too.
/// The private floor, visit and wall arrays are fixed in play. Check the
/// public grid dimensions and water at each spread, including direct writes.
#[derive(Default)]
pub(crate) struct SpreadSteps {
    key: Option<([usize; 3], [u32; 6])>,
    from: Vec<std::ops::Range<u32>>,
    exits: Vec<Step>,
}

/// The navigator of one stage at one water line
pub struct Nav {
    /// The ground
    pub grid: Grid,
    /// The water's height
    pub water: f32,
    /// Places found blocked by being stuck there, until a frame
    blocked: FxMap<u32, u64>,
    /// Nodes that can be walked to from the middle of the stage: what lies elsewhere is no goal
    connected: Vec<bool>,
    /// Cells within [`SHORE_REACH`] of where nothing stands above the water: a bite's knockback
    /// or a slope from there ends in the sea
    shore: Vec<bool>,
    /// Walls found not to go when tried, by the node on top, until a frame
    up_failed: FxMap<u32, u64>,
    /// Walls whose lane is painted to the top, by the node on top, until a frame: a swim and no more ([`Self::painted_up`])
    up_painted: FxMap<u32, u64>,
    /// A wall's top is a place on it that the swim up its face comes out onto, ground at its height on both sides along the face and past it
    /// ([`Nav::square_tops`]): the planner's map
    square: bool,
    /// The highest wall a flood goes up, for the one going ([`Nav::spread_up_to`])
    up_cap: f32,
    /// What [`Self::find_rounds`] found, and its cells' side in the grid's and the map's width
    rounds: Vec<bool>,
    rounds_of: (usize, usize),
    came: Vec<u32>,
    best: Vec<f32>,
    /// Route arrival time, or during a spread the speed of entry at a reached node (zero if unknown).
    time: Vec<f32>,
    stamp: Vec<u32>,
    /// Each spread drains its heap and leaves the space for the next one.
    spread_open: BinaryHeap<Open>,
    /// Where what chases is, by [`Self::spread_chased`], when the feet get to each place
    chase: Vec<[f32; 2]>,
    round: u32,
    /// The ways on from each place asked about, [`Self::ways_on`], kept: the ground does not change; and the flood's own marks, by node
    ways: RefCell<FxMap<u32, Rc<[WayOn]>>>,
    flood: RefCell<Flood>,
}

/// The ways a flood found, kept as they were when it ended ([`Nav::tree`])
pub struct Tree {
    came: Vec<u32>,
    stamp: Vec<u32>,
    round: u32,
}

/// What [`Nav::ways_on`]'s flood has got to, by node: the round it was got to in, from where and how far along
#[derive(Default)]
struct Flood {
    round: Vec<u32>,
    from: Vec<u32>,
    along: Vec<f32>,
    now: u32,
}

/// A place on the ground got to from another by its ways ([`Nav::ways_on`]): where it is, how far along the way, and which of the places
/// before it in the list it is got to from
#[derive(Clone, Copy)]
pub struct WayOn {
    pub at: [f32; 2],
    pub along: f32,
    pub from: u32,
}

/// How many places' ways on are kept before they are found again
const WAYS_KEPT: usize = 512;

const NONE: u32 = u32::MAX;
/// How far from the sea the ground counts as shore
const SHORE_REACH: f32 = 1.5;
/// A cell of the map of ways round, units, and how much of it has to be ground: about a walkway's
/// width, so that one is a chain of them
const ROUND_CELL: f32 = 6.0;
const ROUND_LAND: f32 = 0.3;

/// The way from each of a stage's places to every other ([`Nav::roads`])
pub struct Roads {
    /// The place a node goes by, `u16::MAX` for none
    of: Vec<u16>,
    pub at: Vec<[f32; 3]>,
    pub shore: Vec<bool>,
    /// By place, the others as the feet get to them, how long that takes and where the way there begins toward, in eighths of a unit
    order: Vec<u16>,
    frames: Vec<u16>,
    way: Vec<[i8; 2]>,
    /// By place, the one nearest from which an egg goes in by A, and the frames there: for the first basket asked for
    homes: std::sync::OnceLock<Homes>,
}

/// A basket, and each place's soonest by it with its frames
type Homes = ([f32; 3], Vec<(u16, f32)>);

impl Roads {
    /// From each place the one by a basket that is soonest got to, with its frames
    pub fn homes(&self, basket: [f32; 3]) -> Option<&[(u16, f32)]> {
        let by = |p: [f32; 3]| crate::geom::flat(p, basket) < 4.5 && (p[1] - basket[1]).abs() < 2.0;
        let of = self.homes.get_or_init(|| {
            let to = |i| {
                self.from(i)
                    .find(|(j, _)| by(self.at[*j]))
                    .map_or((u16::MAX, f32::INFINITY), |(j, t)| (j as u16, t))
            };
            (basket, (0..self.at.len()).map(to).collect())
        });
        (of.0 == basket).then_some(&of.1)
    }

    /// Where the feet go first from a place to get to another
    pub fn next(&self, i: usize, j: usize) -> [f32; 3] {
        if i == j {
            return self.at[j];
        }
        let [x, z] = self.way[i * self.at.len() + j].map(|v| f32::from(v) / 8.0);
        [self.at[i][0] + x, self.at[i][1], self.at[i][2] + z]
    }

    /// The place at a point
    pub fn place(&self, nav: &Nav, q: [f32; 3]) -> Option<usize> {
        self.of
            .get(nav.node_at(q)? as usize)
            .copied()
            .filter(|j| *j != u16::MAX)
            .map(usize::from)
    }

    /// The places from one, the nearest first, each with its frames
    pub fn from(&self, i: usize) -> impl Iterator<Item = (usize, f32)> + '_ {
        let n = self.at.len();
        self.order[i * n..][..n]
            .iter()
            .take_while(|j| **j != u16::MAX)
            .map(move |j| {
                (
                    usize::from(*j),
                    f32::from(self.frames[i * n + usize::from(*j)]),
                )
            })
    }

    pub fn frames(&self, i: usize, j: usize) -> Option<f32> {
        Some(self.frames[i * self.at.len() + j])
            .filter(|t| *t != u16::MAX)
            .map(f32::from)
    }

    /// Which way the feet begin from a point at a place to go to another
    pub fn way(&self, q: [f32; 3], i: usize, j: usize) -> [f32; 2] {
        if i == j {
            return crate::geom::toward(q, self.at[j]);
        }
        let [x, z] = self.way[i * self.at.len() + j].map(|v| f32::from(v) / 8.0);
        crate::geom::toward(q, [self.at[i][0] + x, 0.0, self.at[i][2] + z])
    }

    /// To and from a file: the counts of nodes and places (u32), then the fields in their order
    pub fn bytes(&self) -> Vec<u8> {
        let mut out: Vec<u8> = [self.of.len(), self.at.len()]
            .iter()
            .flat_map(|n| (*n as u32).to_le_bytes())
            .collect();
        out.extend(self.of.iter().flat_map(|v| v.to_le_bytes()));
        out.extend(self.at.iter().flatten().flat_map(|v| v.to_le_bytes()));
        out.extend(self.shore.iter().map(|v| u8::from(*v)));
        out.extend(
            self.order
                .iter()
                .chain(&self.frames)
                .flat_map(|v| v.to_le_bytes()),
        );
        out.extend(self.way.iter().flatten().map(|v| *v as u8));
        out
    }

    pub fn read(b: &[u8]) -> Option<Self> {
        let word =
            |k: usize| Some(u32::from_le_bytes(b.get(4 * k..4 * k + 4)?.try_into().ok()?) as usize);
        let (nodes, n) = (word(0)?, word(1)?);
        (b.len() == 8 + 2 * nodes + 13 * n + 6 * n * n).then_some(())?;
        let halves = |b: &[u8]| {
            b.as_chunks()
                .0
                .iter()
                .map(|c| u16::from_le_bytes(*c))
                .collect::<Vec<_>>()
        };
        let (of, rest) = b[8..].split_at(2 * nodes);
        let (at, rest) = rest.split_at(12 * n);
        let (shore, rest) = rest.split_at(n);
        let (order, rest) = rest.split_at(2 * n * n);
        let (frames, way) = rest.split_at(2 * n * n);
        Some(Self {
            of: halves(of),
            at: at
                .as_chunks::<12>()
                .0
                .iter()
                .map(|c| {
                    core::array::from_fn(|k| {
                        f32::from_le_bytes(core::array::from_fn(|j| c[4 * k + j]))
                    })
                })
                .collect(),
            shore: shore.iter().map(|v| *v != 0).collect(),
            order: halves(order),
            frames: halves(frames),
            way: way
                .as_chunks::<2>()
                .0
                .iter()
                .map(|c| c.map(|v| v as i8))
                .collect(),
            homes: std::sync::OnceLock::new(),
        })
    }
}

impl Nav {
    /// A navigator over a grid
    pub fn new(grid: Grid, water: f32) -> Self {
        let nodes = grid.nx * grid.nz * grid.layers;
        let shore = shore_of(&grid, water);
        Self {
            grid,
            water,
            blocked: FxMap::default(),
            connected: Vec::new(),
            shore,
            up_failed: FxMap::default(),
            up_painted: FxMap::default(),
            square: false,
            up_cap: UP_MOST,
            rounds: Vec::new(),
            rounds_of: (1, 1),
            came: vec![NONE; nodes],
            best: vec![0.0; nodes],
            time: vec![0.0; nodes],
            stamp: vec![0; nodes],
            spread_open: BinaryHeap::new(),
            chase: Vec::new(),
            round: 0,
            ways: RefCell::new(FxMap::default()),
            flood: RefCell::new(Flood::default()),
        }
    }

    /// A wall goes up only to a top the swim up its face comes out onto: the cells beside the top
    /// along the face and the one past it at the top's height
    pub fn square_tops(&mut self) {
        self.square = true;
    }

    /// Whether a wall's top cell, gone up to from the cell beside it, has ground at its height on both sides along the face and past it
    fn top_holds(&self, from: (usize, usize), to: (usize, usize), y: f32) -> bool {
        let (dx, dz) = (to.0 as i32 - from.0 as i32, to.1 as i32 - from.1 as i32);
        let level = |x: i32, z: i32| {
            x >= 0
                && z >= 0
                && (x as usize) < self.grid.nx
                && (z as usize) < self.grid.nz
                && (0..self.grid.layers)
                    .map(|l| self.grid.surface(x as usize, z as usize, l))
                    .take_while(|s| !s.is_nan())
                    .any(|s| (s - y).abs() <= STEP)
        };
        let (tx, tz) = (to.0 as i32, to.1 as i32);
        level(tx + dz, tz + dx) && level(tx - dz, tz - dx) && level(tx + dx, tz + dz)
    }

    /// Whether two points of a path, one after the other, are the two ends of a jump: no step goes further than a cell's diagonal
    pub fn jump_between(&self, a: [f32; 3], b: [f32; 3]) -> bool {
        crate::geom::flat(a, b) > self.grid.cell * 2.0
    }

    /// Another wave, another tide: the water's line, its shore, and what was found blocked goes with the basket
    pub fn set_water(&mut self, water: f32) {
        self.water = water;
        self.shore = shore_of(&self.grid, water);
        self.blocked.clear();
        self.up_failed.clear();
        self.up_painted.clear();
    }

    fn node(&self, ix: usize, iz: usize, layer: usize) -> u32 {
        ((iz * self.grid.nx + ix) * self.grid.layers + layer) as u32
    }

    fn unpack(&self, node: u32) -> (usize, usize, usize) {
        let n = node as usize;
        let layer = n % self.grid.layers;
        let cell = n / self.grid.layers;
        (cell % self.grid.nx, cell / self.grid.nx, layer)
    }

    /// The node under a point, or the nearest walkable one within two units
    pub fn node_at(&self, p: [f32; 3]) -> Option<u32> {
        let (ix, iz) = self.grid.cell_of(p[0], p[2])?;
        let good = |ix: usize, iz: usize| -> Option<u32> {
            let layer = self.grid.layer_at(ix, iz, p[1])?;
            self.walkable(ix, iz, layer)
                .then(|| self.node(ix, iz, layer))
        };
        if let Some(n) = good(ix, iz) {
            return Some(n);
        }
        for r in 1..=4i32 {
            for dz in -r..=r {
                for dx in -r..=r {
                    if dx.abs().max(dz.abs()) != r {
                        continue;
                    }
                    let (x, z) = (ix as i32 + dx, iz as i32 + dz);
                    if x < 0 || z < 0 || x >= self.grid.nx as i32 || z >= self.grid.nz as i32 {
                        continue;
                    }
                    if let Some(n) = good(x as usize, z as usize) {
                        return Some(n);
                    }
                }
            }
        }
        None
    }

    /// Whether one can stand on a cell's surface
    fn walkable(&self, ix: usize, iz: usize, layer: usize) -> bool {
        let y = self.grid.surface(ix, iz, layer);
        if y.is_nan() {
            return false;
        }
        y >= self.water + DRY_MARGIN
            || (self.grid.visits(ix, iz) > 0 && y >= self.water + WET_STOOD)
    }

    /// The step from a node to a cell's surface, its added cost, none if it can't be walked
    fn step_cost(&self, from_y: f32, ix: usize, iz: usize, layer: usize) -> Option<f32> {
        self.step_down_to(from_y, ix, iz, layer, DROP)
    }

    /// The same, for what goes down no more than `drop` from one cell to the next
    fn step_down_to(
        &self,
        from_y: f32,
        ix: usize,
        iz: usize,
        layer: usize,
        drop: f32,
    ) -> Option<f32> {
        if !self.walkable(ix, iz, layer) {
            return None;
        }
        let y = self.grid.surface(ix, iz, layer);
        if y - from_y > STEP || from_y - y > drop {
            return None;
        }
        let top = from_y.max(y);
        if self.grid.wall(ix, iz, top + 0.6, top + 1.4) && !(self.foot_of_climb(ix, iz, layer)) {
            return None;
        }
        let mut cost = 1.0;
        if self.grid.visits(ix, iz) == 0 {
            cost += 0.6;
        }
        if self.shore[iz * self.grid.nx + ix] {
            cost += 2.0;
        }
        Some(cost)
    }

    /// Whether a cell's face at body height over its floor is the face of a wall the feet go up
    /// from it: it rises from the floor in this cell, and a cell beside it along the grid is a top
    /// [`Nav::up_frames`] takes from here
    fn foot_of_climb(&self, ix: usize, iz: usize, layer: usize) -> bool {
        let y = self.grid.surface(ix, iz, layer);
        [(1i32, 0i32), (-1, 0), (0, 1), (0, -1)]
            .iter()
            .any(|(dx, dz)| {
                let (nx, nz) = (ix as i32 + dx, iz as i32 + dz);
                if nx < 0 || nz < 0 || nx >= self.grid.nx as i32 || nz >= self.grid.nz as i32 {
                    return false;
                }
                let (nx, nz) = (nx as usize, nz as usize);
                (0..self.grid.layers)
                    .take_while(|&l| !self.grid.surface(nx, nz, l).is_nan())
                    .any(|l| {
                        let top = self.grid.surface(nx, nz, l);
                        top > y + STEP
                            && self.grid.wall(ix, iz, y + 0.3, top - 0.1)
                            && self.up_frames(y, (ix, iz), (nx, nz), l).is_some()
                    })
            })
    }

    /// The geometric checks of [`Nav::up_frames`], before the record of live climbs. A held strip can give the horizon a way up a face
    /// where every earlier attempt stood painting. A failed attempt in this job still closes it.
    fn wall_top(
        &self,
        from_y: f32,
        from: (usize, usize),
        to: (usize, usize),
        layer: usize,
    ) -> Option<[f32; 3]> {
        if !self.walkable(to.0, to.1, layer) {
            return None;
        }
        let y = self.grid.surface(to.0, to.1, layer);
        let height = y - from_y;
        if height <= STEP || height > UP_MOST.min(self.up_cap) {
            return None;
        }
        let face = |c: (usize, usize)| self.grid.wall(c.0, c.1, from_y + 0.3, y - 0.1);
        if !face(to) && !face(from) {
            return None;
        }
        if self.square && height > JUMP_UP && !self.top_holds(from, to, y) {
            return None;
        }
        if self.grid.wall(to.0, to.1, y + 0.6, y + 1.4) {
            return None;
        }
        let at = self.grid.centre(to.0, to.1, y);
        if self.grid.grate(at[0], at[1], at[2])
            || self.up_failed.contains_key(&self.node(to.0, to.1, layer))
        {
            return None;
        }
        Some(at)
    }

    /// A step up a wall from one cell's surface to the next's, by its frames: too high for a step, no
    /// higher than [`UP_MOST`], a steep face in one of the two cells between them (so no way up to a
    /// bridge overhead), room on top, and not a grate, which no squid stays on
    fn up_frames(
        &self,
        from_y: f32,
        from: (usize, usize),
        to: (usize, usize),
        layer: usize,
    ) -> Option<f32> {
        let at = self.wall_top(from_y, from, to, layer)?;
        let height = at[1] - from_y;
        // Painted already: the swim up it alone, the paint done
        let frames =
            if height > JUMP_UP && self.up_painted.contains_key(&self.node(to.0, to.1, layer)) {
                height / WALL_SWIM
            } else {
                up_cost(height)
            };
        // The hands seldom get up a face at body height in the foot's own cell
        if height > JUMP_UP && self.grid.wall(from.0, from.1, from_y + 0.6, from_y + 1.4) {
            return None;
        }
        Some(frames)
    }

    /// Those require a held strip.
    pub(crate) fn wall_faces(
        &self,
        p: [f32; 3],
        reach: f32,
        least: f32,
        record: bool,
    ) -> Vec<([f32; 3], [f32; 3])> {
        let mut out = Vec::new();
        let Some((cx, cz)) = self.grid.cell_of(p[0], p[2]) else {
            return out;
        };
        let cells = (reach / self.grid.cell).ceil() as i32;
        for dz in -cells..=cells {
            for dx in -cells..=cells {
                let (ix, iz) = (cx as i32 + dx, cz as i32 + dz);
                if ix < 0 || iz < 0 || ix >= self.grid.nx as i32 || iz >= self.grid.nz as i32 {
                    continue;
                }
                let (ix, iz) = (ix as usize, iz as usize);
                for layer in 0..self.grid.layers {
                    let y = self.grid.surface(ix, iz, layer);
                    if y.is_nan() {
                        break;
                    }
                    let base = self.grid.centre(ix, iz, y);
                    if !self.walkable(ix, iz, layer) || crate::geom::flat(base, p) > reach {
                        continue;
                    }
                    for (ax, az) in [(1i32, 0i32), (-1, 0), (0, 1), (0, -1)] {
                        let (nx, nz) = (ix as i32 + ax, iz as i32 + az);
                        if nx < 0
                            || nz < 0
                            || nx >= self.grid.nx as i32
                            || nz >= self.grid.nz as i32
                        {
                            continue;
                        }
                        let (nx, nz) = (nx as usize, nz as usize);
                        for l in 0..self.grid.layers {
                            let top_y = self.grid.surface(nx, nz, l);
                            if top_y.is_nan() {
                                break;
                            }
                            if top_y - y < least {
                                continue;
                            }
                            let clear = if record {
                                self.up_frames(y, (ix, iz), (nx, nz), l).is_some()
                            } else {
                                self.wall_top(y, (ix, iz), (nx, nz), l).is_some()
                            };
                            if clear {
                                out.push((base, self.grid.centre(nx, nz, top_y)));
                            }
                        }
                    }
                }
            }
        }
        out
    }

    /// Walls to go up near a place, from the ground at its level, at least so high: their foot and top
    pub fn walls_near(&self, p: [f32; 3], reach: f32, least: f32) -> Vec<([f32; 3], [f32; 3])> {
        let mut out = Vec::new();
        let Some((cx, cz)) = self.grid.cell_of(p[0], p[2]) else {
            return out;
        };
        let cells = (reach / self.grid.cell).ceil() as i32;
        for dz in -cells..=cells {
            for dx in -cells..=cells {
                let (ix, iz) = (cx as i32 + dx, cz as i32 + dz);
                if ix < 0 || iz < 0 || ix >= self.grid.nx as i32 || iz >= self.grid.nz as i32 {
                    continue;
                }
                let (ix, iz) = (ix as usize, iz as usize);
                let Some(layer) = self.grid.layer_at(ix, iz, p[1]) else {
                    continue;
                };
                let y = self.grid.surface(ix, iz, layer);
                if !self.walkable(ix, iz, layer) || (y - p[1]).abs() > 1.0 {
                    continue;
                }
                let base = self.grid.centre(ix, iz, y);
                if crate::geom::flat(base, p) > reach {
                    continue;
                }
                for (ax, az) in [(1i32, 0i32), (-1, 0), (0, 1), (0, -1)] {
                    let (nx, nz) = (ix as i32 + ax, iz as i32 + az);
                    if nx < 0 || nz < 0 || nx >= self.grid.nx as i32 || nz >= self.grid.nz as i32 {
                        continue;
                    }
                    let (nx, nz) = (nx as usize, nz as usize);
                    for l in 0..self.grid.layers {
                        let top_y = self.grid.surface(nx, nz, l);
                        if top_y.is_nan() {
                            break;
                        }
                        if top_y - y >= least && self.up_frames(y, (ix, iz), (nx, nz), l).is_some()
                        {
                            out.push((base, self.grid.centre(nx, nz, top_y)));
                        }
                    }
                }
            }
        }
        out
    }

    /// A wall did not go: it is left out of the ways until a frame A wall's lane painted to its
    /// top, as the feet left it (`walls::WallMove::painted_f`): its top's cell and those beside it
    /// along the face, the strip a shot's width, cost a swim up until a frame
    pub fn painted_up(&mut self, base: [f32; 3], top: [f32; 3], now_f: u64, until_f: u64) {
        self.up_painted.retain(|_, until| *until > now_f);
        let inward = crate::geom::toward(base, top);
        for k in [-0.5f32, 0.0, 0.5] {
            let (x, z) = (top[0] - inward[1] * k, top[2] + inward[0] * k);
            if let Some((ix, iz)) = self.grid.cell_of(x, z)
                && let Some(layer) = self.grid.layer_at(ix, iz, top[1])
            {
                let n = self.node(ix, iz, layer);
                let until = self.up_painted.get(&n).copied().unwrap_or(0).max(until_f);
                self.up_painted.insert(n, until);
            }
        }
    }

    pub fn fail_up(&mut self, top: [f32; 3], until_f: u64) {
        if let Some((ix, iz)) = self.grid.cell_of(top[0], top[2])
            && let Some(layer) = self.grid.layer_at(ix, iz, top[1])
        {
            let n = self.node(ix, iz, layer);
            self.up_failed.insert(n, until_f);
        }
    }

    /// The cells counted as shore, by `[z][x]`
    pub fn shore_mask(&self) -> Vec<bool> {
        self.shore.clone()
    }

    /// Whether a place counts as shore
    pub fn is_shore(&self, x: f32, z: f32) -> bool {
        self.grid
            .cell_of(x, z)
            .is_none_or(|(ix, iz)| self.shore[iz * self.grid.nx + ix])
    }

    /// Whether the ground at a place is above the water, for feet to stand on
    pub fn dry_at(&self, q: [f32; 3]) -> bool {
        q[1] >= self.water + DRY_MARGIN
    }

    /// Where the golden eggs of a boss killed at a place lie: there, where it is ground over the
    /// water line; from a place under it, on the first ground [`ASHORE_OVER`] over the line along a
    /// way from there (the boss's own forward, its way out of the water), the feet's height
    /// following the ground up, else on the nearest such ground round it, [`ASHORE_MOST`] off at
    /// the most; else where it was
    pub fn ashore(&self, at: [f32; 3], way: [f32; 2]) -> [f32; 3] {
        if self.dry_at(at) {
            return at;
        }
        let cell = self.grid.cell;
        let n = (ASHORE_MOST / cell).ceil() as i32;
        let over = |g: f32| g >= self.water + ASHORE_OVER;
        let mut y = at[1];
        for k in 1..=n {
            let (x, z) = (
                at[0] + way[0] * k as f32 * cell,
                at[2] + way[1] * k as f32 * cell,
            );
            let Some(g) = self.grid.ground(x, y, z) else {
                continue;
            };
            y = y.max(g);
            if over(g) {
                return [x, g, z];
            }
        }
        for r in 1..=n {
            let mut best: Option<(i32, [f32; 3])> = None;
            for dx in -r..=r {
                for dz in -r..=r {
                    if dx.abs().max(dz.abs()) != r {
                        continue;
                    }
                    let (x, z) = (at[0] + dx as f32 * cell, at[2] + dz as f32 * cell);
                    if let Some(g) = self.grid.ground(x, at[1], z).filter(|g| over(*g))
                        && best.is_none_or(|b| dx * dx + dz * dz < b.0)
                    {
                        best = Some((dx * dx + dz * dz, [x, g, z]));
                    }
                }
            }
            if let Some((_, q)) = best {
                return q;
            }
        }
        at
    }

    /// Like [`Self::dry_ahead`], and none of it on the shore
    pub fn safe_ahead(&self, from: [f32; 3], dir: [f32; 2], distance: f32) -> bool {
        let n = (distance / self.grid.cell).ceil() as usize;
        self.dry_ahead(from, dir, distance)
            && (1..=n).all(|i| {
                let d = i as f32 * self.grid.cell;
                !self.is_shore(from[0] + dir[0] * d, from[2] + dir[1] * d)
            })
    }

    /// A place found blocked: its surroundings are not walked until a frame
    pub fn block(&mut self, p: [f32; 3], until_f: u64) {
        let cell = self.grid.cell;
        for dz in -2i32..=2 {
            for dx in -2i32..=2 {
                let q = [p[0] + dx as f32 * cell, p[1], p[2] + dz as f32 * cell];
                if let Some((ix, iz)) = self.grid.cell_of(q[0], q[2])
                    && let Some(layer) = self.grid.layer_at(ix, iz, p[1])
                {
                    let n = self.node(ix, iz, layer);
                    self.blocked.insert(n, until_f);
                }
            }
        }
    }

    /// Also applies to a climb proposed directly, with no flood to its foot.
    pub(crate) fn blocked_at(&self, p: [f32; 3], f: u64) -> bool {
        !self.blocked.is_empty()
            && self
                .node_at(p)
                .is_some_and(|n| self.blocked.get(&n).is_some_and(|&until| f < until))
    }

    /// What being stuck marked is forgotten: marks round the feet can shut them in. What is blocked
    /// for good stays
    pub fn forget_marks(&mut self) {
        self.blocked.retain(|_, until| *until == u64::MAX);
    }

    /// A round place is not walked until a frame, on whatever level it has
    pub fn block_round(&mut self, p: [f32; 3], radius: f32, until_f: u64) {
        let reach = (radius / self.grid.cell).ceil() as i32;
        for dz in -reach..=reach {
            for dx in -reach..=reach {
                let (x, z) = (
                    p[0] + dx as f32 * self.grid.cell,
                    p[2] + dz as f32 * self.grid.cell,
                );
                if crate::geom::flat([x, 0.0, z], [p[0], 0.0, p[2]]) > radius {
                    continue;
                }
                let Some((ix, iz)) = self.grid.cell_of(x, z) else {
                    continue;
                };
                for layer in 0..self.grid.layers {
                    let n = self.node(ix, iz, layer);
                    self.blocked.insert(n, until_f);
                }
            }
        }
    }

    /// Whether a straight walk between two points goes by walkable steps alone
    pub fn walk_clear(&self, from: [f32; 3], to: [f32; 3]) -> bool {
        let d = crate::geom::flat(from, to);
        if d < 1e-3 {
            return true;
        }
        let dir = crate::geom::toward(from, to);
        self.dry_ahead(from, dir, d)
    }

    /// Mark what can be walked to from a place, for [`Self::reachable`]
    pub fn flood_from(&mut self, from: [f32; 3]) {
        let nodes = self.grid.nx * self.grid.nz * self.grid.layers;
        let mut seen = vec![false; nodes];
        let Some(start) = self.node_at(from) else {
            return;
        };
        seen[start as usize] = true;
        let mut work = vec![start];
        while let Some(node) = work.pop() {
            let (ix, iz, layer) = self.unpack(node);
            let y = self.grid.surface(ix, iz, layer);
            for (dx, dz) in [(1i32, 0i32), (-1, 0), (0, 1), (0, -1)] {
                let (nx, nz) = (ix as i32 + dx, iz as i32 + dz);
                if nx < 0 || nz < 0 || nx >= self.grid.nx as i32 || nz >= self.grid.nz as i32 {
                    continue;
                }
                let (nx, nz) = (nx as usize, nz as usize);
                for l in 0..self.grid.layers {
                    if self.grid.surface(nx, nz, l).is_nan() {
                        break;
                    }
                    if self.step_cost(y, nx, nz, l).is_some()
                        || self.up_frames(y, (ix, iz), (nx, nz), l).is_some()
                    {
                        let n = self.node(nx, nz, l);
                        if !seen[n as usize] {
                            seen[n as usize] = true;
                            work.push(n);
                        }
                    }
                }
            }
        }
        self.connected = seen;
    }

    /// Find which ground lies on a way round, once [`Self::flood_from`] has said what can be walked to:
    /// the walkable ground in cells of [`ROUND_CELL`], joined where a step leads across, less whatever
    /// hangs on by one join, again and again. A pier goes, the ring round a stage stays: a place to lead
    /// what chases the player, and not somewhere it ends
    pub fn find_rounds(&mut self) {
        let k = (ROUND_CELL / self.grid.cell).ceil() as usize;
        let (w, h) = (self.grid.nx / k + 1, self.grid.nz / k + 1);
        let mut count = vec![0u32; w * h];
        let mut joined = vec![[false; 4]; w * h];
        for iz in 0..self.grid.nz {
            for ix in 0..self.grid.nx {
                let mut any = false;
                for l in 0..self.grid.layers {
                    let y = self.grid.surface(ix, iz, l);
                    if y.is_nan() {
                        break;
                    }
                    if !self.connected.is_empty() && !self.connected[self.node(ix, iz, l) as usize]
                    {
                        continue;
                    }
                    any = true;
                    let a = iz / k * w + ix / k;
                    for (side, (dx, dz)) in [(1i32, 0i32), (0, 1)].into_iter().enumerate() {
                        let (nx, nz) = (ix as i32 + dx, iz as i32 + dz);
                        if nx >= self.grid.nx as i32 || nz >= self.grid.nz as i32 {
                            continue;
                        }
                        let (nx, nz) = (nx as usize, nz as usize);
                        let b = nz / k * w + nx / k;
                        if a != b
                            && (0..self.grid.layers).any(|m| {
                                !self.grid.surface(nx, nz, m).is_nan()
                                    && self.step_cost(y, nx, nz, m).is_some()
                            })
                        {
                            joined[a][side] = true;
                        }
                    }
                }
                if any {
                    count[iz / k * w + ix / k] += 1;
                }
            }
        }
        let full = (k * k) as f32 * ROUND_LAND;
        let mut on: Vec<bool> = count.iter().map(|c| *c as f32 >= full).collect();
        loop {
            let mut changed = false;
            for j in 0..h {
                for i in 0..w {
                    let a = j * w + i;
                    if !on[a] {
                        continue;
                    }
                    let mut n = 0;
                    if i + 1 < w && joined[a][0] && on[a + 1] {
                        n += 1;
                    }
                    if j + 1 < h && joined[a][1] && on[a + w] {
                        n += 1;
                    }
                    if i > 0 && joined[a - 1][0] && on[a - 1] {
                        n += 1;
                    }
                    if j > 0 && joined[a - w][1] && on[a - w] {
                        n += 1;
                    }
                    if n <= 1 {
                        on[a] = false;
                        changed = true;
                    }
                }
            }
            if !changed {
                break;
            }
        }
        self.rounds = on;
        self.rounds_of = (k, w);
    }

    /// Which ground is on a way round, for a plan to look at while it walks the map: a place's cell
    /// is `[iz / k * w + ix / k]`, and empty when none was found
    pub fn rounds(&self) -> (Vec<bool>, usize, usize) {
        (self.rounds.clone(), self.rounds_of.0, self.rounds_of.1)
    }

    /// Whether a place is on a way round, where a run does not end; yes before any are found
    pub fn on_a_round(&self, p: [f32; 3]) -> bool {
        let (k, width) = self.rounds_of;
        if k == 0 {
            return true;
        }
        self.grid.cell_of(p[0], p[2]).is_none_or(|(ix, iz)| {
            self.rounds
                .get(iz / k * width + ix / k)
                .copied()
                .unwrap_or(true)
        })
    }

    /// Whether a place can be walked to from the middle of the stage; yes before any flood
    pub fn reachable(&self, p: [f32; 3]) -> bool {
        self.connected.is_empty() || self.node_at(p).is_some_and(|n| self.connected[n as usize])
    }

    /// The cheapest way from a place until `done` says a place is the end, in frames: each step takes
    /// `distance / speed(place)` and costs that, more near water, plus `risk(place, frame it is reached)`.
    /// `heuristic` is a lower bound in frames to the end, 0 for Dijkstra's. At most `limit` frames are
    /// searched
    #[allow(clippy::too_many_arguments)]
    pub fn route(
        &mut self,
        from: [f32; 3],
        f: u64,
        limit: f32,
        speed: &dyn Fn([f32; 3]) -> f32,
        risk: &dyn Fn([f32; 3], f32) -> f32,
        done: &dyn Fn([f32; 3], f32) -> bool,
        heuristic: &dyn Fn([f32; 3]) -> f32,
    ) -> Option<(Vec<[f32; 3]>, f32)> {
        self.route_out(from, f, limit, speed, risk, &|_, _| 0.0, done, heuristic)
    }

    /// [`Nav::route`] for a way out of what is to land: a jump up a step misses as often as measured ([`JUMP_MISSES`]), and a miss leaves the
    /// feet at its foot for another jump's frames, which costs what `missed(foot, frame)` says of being there then
    #[allow(clippy::too_many_arguments)]
    pub fn route_out(
        &mut self,
        from: [f32; 3],
        f: u64,
        limit: f32,
        speed: &dyn Fn([f32; 3]) -> f32,
        risk: &dyn Fn([f32; 3], f32) -> f32,
        missed: &dyn Fn([f32; 3], f32) -> f32,
        done: &dyn Fn([f32; 3], f32) -> bool,
        heuristic: &dyn Fn([f32; 3]) -> f32,
    ) -> Option<(Vec<[f32; 3]>, f32)> {
        let start = self.node_at(from)?;
        self.round += 1;
        let round = self.round;
        self.blocked.retain(|_, until| *until > f);
        self.up_failed.retain(|_, until| *until > f);
        self.up_painted.retain(|_, until| *until > f);
        let mut open = BinaryHeap::new();
        self.best[start as usize] = 0.0;
        self.time[start as usize] = 0.0;
        self.came[start as usize] = NONE;
        self.stamp[start as usize] = round;
        open.push(Open {
            cost: 0.0,
            node: start,
        });
        while let Some(Open { node, cost }) = open.pop() {
            let (ix, iz, layer) = self.unpack(node);
            let y = self.grid.surface(ix, iz, layer);
            let p = self.grid.centre(ix, iz, y);
            let g = self.best[node as usize];
            if cost > g + heuristic(p) + 1e-3 {
                continue;
            }
            let t = self.time[node as usize];
            if done(p, t) {
                return Some((self.walk_back(node), t));
            }
            if t > limit {
                return None;
            }
            for (dx, dz, len) in [
                (1i32, 0i32, 1.0f32),
                (-1, 0, 1.0),
                (0, 1, 1.0),
                (0, -1, 1.0),
                (1, 1, 1.414),
                (-1, 1, 1.414),
                (1, -1, 1.414),
                (-1, -1, 1.414),
            ] {
                let (nx, nz) = (ix as i32 + dx, iz as i32 + dz);
                if nx < 0 || nz < 0 || nx >= self.grid.nx as i32 || nz >= self.grid.nz as i32 {
                    continue;
                }
                let (nx, nz) = (nx as usize, nz as usize);
                for l in 0..self.grid.layers {
                    if self.grid.surface(nx, nz, l).is_nan() {
                        break;
                    }
                    // A step, or straight up a wall
                    let (c, up) = match self.step_cost(y, nx, nz, l) {
                        Some(c) => (c, 0.0),
                        None if dx == 0 || dz == 0 => {
                            match self.up_frames(y, (ix, iz), (nx, nz), l) {
                                Some(up) => (1.0, up),
                                None => continue,
                            }
                        }
                        None => continue,
                    };
                    let n = self.node(nx, nz, l);
                    if self.blocked.contains_key(&n) {
                        continue;
                    }
                    let q = self.grid.centre(nx, nz, self.grid.surface(nx, nz, l));
                    let frames = len * self.grid.cell / speed(q).max(0.01) + up;
                    let nt = t + frames;
                    // A climb is that long at its foot: what gets there meanwhile counts for all of it, as
                    // it does for each step of a walk that long
                    let waits = if up > 0.0 {
                        risk(p, nt) * up / UP_RISK_FRAMES
                    } else {
                        0.0
                    };
                    let misses = if up == JUMP_FRAMES {
                        JUMP_MISSES * missed(p, nt + JUMP_FRAMES) * JUMP_FRAMES / UP_RISK_FRAMES
                    } else {
                        0.0
                    };
                    let ng = g + frames * c + risk(q, nt) + waits + misses;
                    let i = n as usize;
                    if self.stamp[i] != round || ng < self.best[i] {
                        self.stamp[i] = round;
                        self.best[i] = ng;
                        self.time[i] = nt;
                        self.came[i] = node;
                        open.push(Open {
                            cost: ng + heuristic(q),
                            node: n,
                        });
                    }
                }
            }
        }
        None
    }

    /// A place to stand for every square of a side over the map and every level of it, the nearest to its middle
    pub fn places(&self, side: f32) -> Vec<[f32; 3]> {
        const LEVEL: f32 = 1.5;
        let mut best = std::collections::BTreeMap::<[i32; 3], (f32, [f32; 3])>::new();
        for iz in 0..self.grid.nz {
            for ix in 0..self.grid.nx {
                for layer in 0..self.grid.layers {
                    let y = self.grid.surface(ix, iz, layer);
                    if y.is_nan() {
                        break;
                    }
                    if !self.walkable(ix, iz, layer) || y < self.water {
                        continue;
                    }
                    let q = self.grid.centre(ix, iz, y);
                    let [x, z] = [q[0], q[2]].map(|v| (v / side).floor());
                    let off = crate::geom::flat(q, [(x + 0.5) * side, y, (z + 0.5) * side]);
                    let of = [x as i32, z as i32, (y / LEVEL).round() as i32];
                    let had = best.entry(of).or_insert((off, q));
                    if off < had.0 {
                        *had = (off, q);
                    }
                }
            }
        }
        best.into_values().map(|b| b.1).collect()
    }

    /// Frames to every place from a place, up to `limit`, through what `allow(place, frame)` lets
    /// by, each place reached going to `visit(place, frame)`: what can be got to first, for a plan
    /// against a pursuer. Up walls too if it `climbs`, as a player does and an Eel does not.
    pub fn spread(
        &mut self,
        from: [f32; 3],
        limit: f32,
        climbs: bool,
        speed: &dyn Fn([f32; 3]) -> f32,
        allow: &dyn Fn([f32; 3], f32) -> bool,
        visit: &mut dyn FnMut([f32; 3], f32),
    ) {
        self.spread_with(
            from,
            limit,
            climbs,
            None,
            speed,
            None,
            &|q, t, _| allow(q, t),
            &mut |q, t, _| visit(q, t),
        );
    }

    /// The same, going up no wall higher than `most`: the ways that keep off a tall one ([`crate::sequences::Ground`])
    pub fn spread_up_to(
        &mut self,
        from: [f32; 3],
        limit: f32,
        most: f32,
        speed: &dyn Fn([f32; 3]) -> f32,
        visit: &mut dyn FnMut([f32; 3], f32),
    ) {
        self.up_cap = most;
        self.spread(from, limit, true, speed, &|_, _| true, visit);
        self.up_cap = UP_MOST;
    }

    /// The same for a walker that goes up no walls and down from one cell to the next no more than `drop` says for the cell it goes to, as
    /// an Eel's head goes by ramps but where it follows the feet off a ledge
    pub fn spread_on_ramps(
        &mut self,
        from: [f32; 3],
        limit: f32,
        drop: &dyn Fn([f32; 3]) -> f32,
        speed: &dyn Fn([f32; 3]) -> f32,
        visit: &mut dyn FnMut([f32; 3], f32),
    ) {
        self.spread_with(
            from,
            limit,
            false,
            Some(drop),
            speed,
            None,
            &|_, _, _| true,
            &mut |q, t, _| visit(q, t),
        );
    }

    /// The same, with something chasing the feet from a place at a speed: it goes, as the feet go
    /// each step of their way, toward where they are now, so that `allow` and `visit` have how far
    /// it is from them at each place they get to
    #[allow(clippy::too_many_arguments)]
    pub fn spread_chased(
        &mut self,
        from: [f32; 3],
        limit: f32,
        climbs: bool,
        speed: &dyn Fn([f32; 3]) -> f32,
        chaser: ([f32; 3], f32),
        allow: &dyn Fn([f32; 3], f32, f32) -> bool,
        visit: &mut dyn FnMut([f32; 3], f32, f32),
    ) {
        self.spread_with(from, limit, climbs, None, speed, Some(chaser), allow, visit);
    }

    fn prepare_steps(&mut self) {
        let g = &mut self.grid;
        let key = (
            [g.nx, g.nz, g.layers],
            [g.ox, g.oz, g.cell, g.slice, g.y_min, self.water].map(f32::to_bits),
        );
        if g.steps.key != Some(key) {
            g.steps.key = Some(key);
            g.steps.from.clear();
            g.steps.from.resize(self.best.len(), 0..0);
            g.steps.exits.clear();
        }
    }

    fn spread_steps(&mut self, node: u32, ix: usize, iz: usize, y: f32) -> std::ops::Range<usize> {
        let saved = &self.grid.steps.from[node as usize];
        if saved.end != 0 {
            return saved.start as usize..saved.end as usize;
        }
        let start = self.grid.steps.exits.len();
        for (dx, dz) in [
            (1i32, 0i32),
            (-1, 0),
            (0, 1),
            (0, -1),
            (1, 1),
            (-1, 1),
            (1, -1),
            (-1, -1),
        ] {
            let (nx, nz) = (ix as i32 + dx, iz as i32 + dz);
            if nx < 0 || nz < 0 || nx >= self.grid.nx as i32 || nz >= self.grid.nz as i32 {
                continue;
            }
            let (nx, nz) = (nx as usize, nz as usize);
            for l in 0..self.grid.layers {
                let height = self.grid.surface(nx, nz, l);
                if height.is_nan() {
                    break;
                }
                // Only the static part of step_down_to. In particular, never
                // populate the live climb cache ahead of the arrival check.
                let top = y.max(height);
                let clear = height - y <= STEP
                    && self.walkable(nx, nz, l)
                    && !self.grid.wall(nx, nz, top + 0.6, top + 1.4);
                let step = Step {
                    to: self.node(nx, nz, l),
                    at: self.grid.centre(nx, nz, height),
                    diagonal: dx != 0 && dz != 0,
                    clear,
                };
                self.grid.steps.exits.push(step);
            }
        }
        let end = self.grid.steps.exits.len();
        self.grid.steps.from[node as usize] =
            start as u32..u32::try_from(end).expect("grid too large");
        start..end
    }

    #[allow(clippy::too_many_arguments)]
    fn spread_with(
        &mut self,
        from: [f32; 3],
        limit: f32,
        climbs: bool,
        drop: Option<&dyn Fn([f32; 3]) -> f32>,
        speed: &dyn Fn([f32; 3]) -> f32,
        chaser: Option<([f32; 3], f32)>,
        allow: &dyn Fn([f32; 3], f32, f32) -> bool,
        visit: &mut dyn FnMut([f32; 3], f32, f32),
    ) {
        if chaser.is_some() && self.chase.len() != self.best.len() {
            self.chase = vec![[0.0; 2]; self.best.len()];
        }
        let chase_speed = chaser.map_or(0.0, |c| c.1);
        // Where it is when the feet get to a place by a step from another: it went toward them for the step's frames
        let moved = |at: [f32; 2], to: [f32; 3], frames: f32| {
            let (dx, dz) = (to[0] - at[0], to[2] - at[1]);
            let d = dx.hyp(dz);
            let go = (chase_speed * frames).min(d);
            if d < 1e-3 {
                at
            } else {
                [at[0] + dx / d * go, at[1] + dz / d * go]
            }
        };
        let off = |at: [f32; 2], q: [f32; 3]| (q[0] - at[0]).hyp(q[2] - at[1]);
        let Some(start) = self.node_at(from) else {
            return;
        };
        self.round += 1;
        let round = self.round;
        self.prepare_steps();
        self.spread_open.clear();
        self.best[start as usize] = 0.0;
        self.time[start as usize] = 0.0;
        self.stamp[start as usize] = round;
        self.came[start as usize] = NONE;
        if let Some((c, _)) = chaser {
            self.chase[start as usize] = [c[0], c[2]];
        }
        self.spread_open.push(Open {
            cost: 0.0,
            node: start,
        });
        while let Some(Open { node, cost }) = self.spread_open.pop() {
            if cost > self.best[node as usize] + 1e-3 {
                continue;
            }
            let (ix, iz, layer) = self.unpack(node);
            let y = self.grid.surface(ix, iz, layer);
            let here = self.grid.centre(ix, iz, y);
            let at = if chaser.is_some() {
                self.chase[node as usize]
            } else {
                [f32::INFINITY; 2]
            };
            let far = |q: [f32; 3]| {
                if chaser.is_some() {
                    off(at, q)
                } else {
                    f32::INFINITY
                }
            };
            visit(here, cost, far(here));
            let exits = self.spread_steps(node, ix, iz, y);
            for step in &self.grid.steps.exits[exits] {
                let (n, q) = (step.to, step.at);
                let i = n as usize;
                // Walking and climbing only add time. Keep tall climbs in order:
                // up_frames caches observations by foot cell, which can hold more than one floor.
                let reached = self.stamp[i] == round;
                if reached && self.best[i] <= cost && (!climbs || q[1] - y <= JUMP_UP) {
                    continue;
                }
                let down = drop.map_or(DROP, |limit| limit(q));
                let up = if step.clear && y - q[1] <= down {
                    0.0
                } else {
                    let (nx, nz, l) = self.unpack(n);
                    if self.step_down_to(y, nx, nz, l, down).is_some() {
                        0.0
                    } else if climbs && !step.diagonal {
                        match self.up_frames(y, (ix, iz), (nx, nz), l) {
                            Some(up) => up,
                            None => continue,
                        }
                    } else {
                        continue;
                    }
                };
                let len = if step.diagonal { 1.414 } else { 1.0 };
                if self.blocked.contains_key(&n) {
                    continue;
                }
                // The paint at q is the same whichever step gets there. A jump
                // can have reached it without ever asking for its speed.
                let pace = if reached && self.time[i] != 0.0 {
                    self.time[i]
                } else {
                    speed(q).max(0.01)
                };
                let t = cost + len * self.grid.cell / pace + up;
                // A wall is climbed from its foot: that has to stay free until the climb is done
                let next = if chaser.is_some() {
                    moved(at, q, t - cost)
                } else {
                    at
                };
                let foot_free = up == 0.0 || allow(here, t, far(here));
                if t <= limit
                    && foot_free
                    && (!reached || t < self.best[i])
                    && allow(
                        q,
                        t,
                        if chaser.is_some() {
                            off(next, q)
                        } else {
                            f32::INFINITY
                        },
                    )
                {
                    self.stamp[i] = round;
                    self.time[i] = pace;
                    self.best[i] = t;
                    self.came[i] = node;
                    if chaser.is_some() {
                        self.chase[i] = next;
                    }
                    self.spread_open.push(Open { cost: t, node: n });
                }
            }
        }
    }

    /// The ways the last flood or route found, kept as they are ([`Tree`]). The places round one, a
    /// cell in four, that the feet get to from there over no more than a step's jump, with the way
    /// from each to every other
    pub fn roads(&mut self, middle: [f32; 3], far: f32) -> Roads {
        const SWIMS: f32 = 0.19;
        const LONGEST: f32 = 900.0;
        /// A way begins toward where it is after so many frames
        const FIRST: f32 = 14.0;
        let wet = self.water + DRY_MARGIN;
        let by_shore = self.shore.clone();
        let (nx, cell, ox, oz) = (self.grid.nx, self.grid.cell, self.grid.ox, self.grid.oz);
        let speed = move |q: [f32; 3]| {
            let (ix, iz) = (((q[0] - ox) / cell) as usize, ((q[2] - oz) / cell) as usize);
            if by_shore.get(iz * nx + ix).copied().unwrap_or(true) {
                SWIMS * 0.5
            } else {
                SWIMS
            }
        };
        let flood = |nav: &mut Self, from: [f32; 3]| {
            let mut out: Vec<([f32; 3], f32)> = Vec::new();
            nav.up_cap = 1.6;
            nav.spread_with(
                from,
                LONGEST,
                true,
                None,
                &speed,
                None,
                &|q, _, _| q[1] >= wet,
                &mut |q, t, _| out.push((q, t)),
            );
            nav.up_cap = UP_MOST;
            out
        };
        let mut of = vec![u16::MAX; self.best.len()];
        let (mut at, mut shore) = (Vec::new(), Vec::new());
        for (q, _) in flood(self, middle) {
            let Some(n) = self.node_at(q) else { continue };
            let (ix, iz, _) = self.unpack(n);
            if ix % 2 == 0
                && iz % 2 == 0
                && crate::geom::flat(q, middle) < far
                && of[n as usize] == u16::MAX
            {
                of[n as usize] = at.len() as u16;
                at.push(q);
                shore.push(self.is_shore(q[0], q[2]));
            }
        }
        let n = at.len();
        let (mut order, mut frames, mut way) = (
            vec![u16::MAX; n * n],
            vec![u16::MAX; n * n],
            vec![[0i8; 2]; n * n],
        );
        let mut first = vec![[0.0f32; 2]; self.best.len()];
        for (i, s) in at.iter().enumerate() {
            let mut k = 0;
            for (q, t) in flood(self, *s) {
                let Some(node) = self.node_at(q) else {
                    continue;
                };
                let came = self.came[node as usize];
                first[node as usize] = if t <= FIRST || came == NONE {
                    [q[0] - s[0], q[2] - s[2]]
                } else {
                    first[came as usize]
                };
                let j = of[node as usize];
                if j != u16::MAX && frames[i * n + j as usize] == u16::MAX {
                    frames[i * n + j as usize] = t as u16;
                    way[i * n + j as usize] =
                        first[node as usize].map(|v| (v * 8.0).round().clamp(-127.0, 127.0) as i8);
                    order[i * n + k] = j;
                    k += 1;
                }
            }
        }
        // A cell between them goes by the nearest on its level
        let own = of.clone();
        for node in 0..of.len() {
            if own[node] != u16::MAX {
                continue;
            }
            let (ix, iz, layer) = self.unpack(node as u32);
            let y = self.grid.surface(ix, iz, layer);
            if y.is_nan() {
                continue;
            }
            let mut best = (f32::INFINITY, u16::MAX);
            for (dx, dz) in (-2i32..=2).flat_map(|a| (-2i32..=2).map(move |b| (a, b))) {
                let (x, z) = (ix as i32 + dx, iz as i32 + dz);
                if x < 0 || z < 0 || x >= self.grid.nx as i32 || z >= self.grid.nz as i32 {
                    continue;
                }
                for l in 0..self.grid.layers {
                    let j = own[self.node(x as usize, z as usize, l) as usize];
                    if j != u16::MAX {
                        let off = (dx * dx + dz * dz) as f32 + 9.0 * (at[j as usize][1] - y).abs();
                        if off < best.0 && (at[j as usize][1] - y).abs() < 1.7 {
                            best = (off, j);
                        }
                    }
                }
            }
            of[node] = best.1;
        }
        Roads {
            of,
            at,
            shore,
            order,
            frames,
            way,
            homes: std::sync::OnceLock::new(),
        }
    }

    pub fn tree(&self) -> Tree {
        Tree {
            came: self.came.clone(),
            stamp: self.stamp.clone(),
            round: self.round,
        }
    }

    /// The way the flood a tree was kept of got to a place: its points from where it began, or none where it did not
    pub fn path_in(&self, tree: &Tree, q: [f32; 3]) -> Option<Vec<[f32; 3]>> {
        let mut node = self.node_at(q)?;
        if tree.stamp[node as usize] != tree.round {
            return None;
        }
        let mut out = Vec::new();
        while node != NONE {
            let (ix, iz, layer) = self.unpack(node);
            out.push(self.grid.centre(ix, iz, self.grid.surface(ix, iz, layer)));
            node = tree.came[node as usize];
        }
        out.reverse();
        Some(out)
    }

    fn walk_back(&self, mut node: u32) -> Vec<[f32; 3]> {
        let mut out = Vec::new();
        while node != NONE {
            let (ix, iz, layer) = self.unpack(node);
            out.push(self.grid.centre(ix, iz, self.grid.surface(ix, iz, layer)));
            node = self.came[node as usize];
        }
        out.reverse();
        out
    }

    /// How many of eight ways from a place go on for a distance: fewer than half and it is a corner
    pub fn open_ways(&self, from: [f32; 3], distance: f32) -> usize {
        (0..8)
            .filter(|k| {
                let a = *k as f32 * core::f32::consts::FRAC_PI_4;
                self.dry_ahead(from, [a.cos(), a.sin()], distance)
            })
            .count()
    }

    /// Whether a straight step from a point along a ground direction stays on walkable ground for
    /// a distance
    pub fn dry_ahead(&self, from: [f32; 3], dir: [f32; 2], distance: f32) -> bool {
        self.ahead_rising(from, dir, distance, 0.0)
    }

    /// Every place within a way's length of a place, by the ground's own ways: a walk, a drop, a jump up a step ([`JUMP_UP`]), in the order a
    /// flood gets to them, each after the place it is got to from. Kept for the place, since the ground does not change
    pub fn ways_on(&self, from: [f32; 3], distance: f32) -> Rc<[WayOn]> {
        // From the corner of the unit it is in, on its level, where that stands: the ways from a place and from its neighbour a cell off are
        // nearly the same, and the plans of a chase end all over
        let start = self
            .grid
            .cell_of(from[0], from[2])
            .and_then(|(ix, iz)| {
                let (ix, iz) = (ix & !1, iz & !1);
                let layer = self.grid.layer_at(ix, iz, from[1])?;
                self.walkable(ix, iz, layer)
                    .then(|| self.node(ix, iz, layer))
            })
            .or_else(|| self.node_at(from));
        let Some(start) = start else {
            return Rc::from(Vec::new());
        };
        if let Some(ways) = self.ways.borrow().get(&start) {
            return Rc::clone(ways);
        }
        let mut flood = self.flood.borrow_mut();
        let nodes = self.grid.nx * self.grid.nz * self.grid.layers;
        if flood.round.len() != nodes {
            *flood = Flood {
                round: vec![0; nodes],
                from: vec![NONE; nodes],
                along: vec![0.0; nodes],
                now: 0,
            };
        }
        flood.now += 1;
        let now = flood.now;
        let mut out: Vec<WayOn> = Vec::new();
        let mut open = BinaryHeap::new();
        flood.round[start as usize] = now;
        flood.from[start as usize] = NONE;
        flood.along[start as usize] = 0.0;
        open.push(Open {
            cost: 0.0,
            node: start,
        });
        while let Some(Open { node, cost }) = open.pop() {
            // What is got to points at where it was got from until it is taken, then at its own place in the list: a later, longer way to it
            // is passed by
            let (from_index, along) = (flood.from[node as usize], flood.along[node as usize]);
            if cost > along + 1e-3 {
                continue;
            }
            let (ix, iz, layer) = self.unpack(node);
            let y = self.grid.surface(ix, iz, layer);
            let here = self.grid.centre(ix, iz, y);
            let me = out.len() as u32;
            out.push(WayOn {
                at: [here[0], here[2]],
                along,
                from: from_index,
            });
            flood.from[node as usize] = me;
            for (dx, dz, len) in [
                (1i32, 0i32, 1.0f32),
                (-1, 0, 1.0),
                (0, 1, 1.0),
                (0, -1, 1.0),
                (1, 1, 1.414),
                (-1, 1, 1.414),
                (1, -1, 1.414),
                (-1, -1, 1.414),
            ] {
                let (nx, nz) = (ix as i32 + dx, iz as i32 + dz);
                if nx < 0 || nz < 0 || nx >= self.grid.nx as i32 || nz >= self.grid.nz as i32 {
                    continue;
                }
                let (nx, nz) = (nx as usize, nz as usize);
                let to_along = along + len * self.grid.cell;
                if to_along > distance {
                    continue;
                }
                for l in 0..self.grid.layers {
                    let top = self.grid.surface(nx, nz, l);
                    if top.is_nan() {
                        break;
                    }
                    let n = self.node(nx, nz, l) as usize;
                    if flood.round[n] == now && flood.along[n] <= to_along {
                        continue;
                    }
                    let jumped = || {
                        top - y <= JUMP_UP
                            && self.walkable(nx, nz, l)
                            && !self.grid.wall(nx, nz, top + 0.6, top + 1.4)
                    };
                    if (self.step_cost(y, nx, nz, l).is_none() && !jumped())
                        || self.blocked.contains_key(&(n as u32))
                    {
                        continue;
                    }
                    // Not got to yet: it points at the place it is got from, ahead of its own place in the list
                    flood.round[n] = now;
                    flood.from[n] = me;
                    flood.along[n] = to_along;
                    open.push(Open {
                        cost: to_along,
                        node: n as u32,
                    });
                }
            }
        }
        drop(flood);
        let ways: Rc<[WayOn]> = Rc::from(out);
        let mut kept = self.ways.borrow_mut();
        if kept.len() >= WAYS_KEPT {
            kept.clear();
        }
        kept.insert(start, Rc::clone(&ways));
        ways
    }

    /// How sure the feet are to go on from a place by the ground's ways, ahead of what chases them,
    /// from none to one: of the places from `near` to `far` along a way, the one got to by the
    /// most, each by how far it is along, by how many frames of a lead the feet have there, each
    /// stretch of the way gone at the pace its own ground gives (`pace(place)`, units a frame),
    /// sure from a lead of `lead` and none behind by as much, and by the least lead on the way,
    /// none from `lead` behind it; what chases gets to a place in `chaser(place)` frames
    pub fn onward_of(
        &self,
        from: [f32; 3],
        pace: &dyn Fn([f32; 2]) -> f32,
        chaser: &dyn Fn([f32; 2]) -> f32,
        lead: f32,
        (near, far): (f32, f32),
    ) -> f32 {
        let ways = self.ways_on(from, far);
        let mut least = vec![0.0f32; ways.len()];
        let mut frames = vec![0.0f32; ways.len()];
        let mut best = 0.0f32;
        for (i, w) in ways.iter().enumerate() {
            // The frames to get there: each stretch at its own ground's pace, to the end of the stretch
            frames[i] = if w.from == NONE {
                w.along / pace(w.at)
            } else {
                let before = &ways[w.from as usize];
                frames[w.from as usize] + (w.along - before.along) / pace(w.at)
            };
            let ahead = chaser(w.at) - frames[i];
            least[i] = if w.from == NONE {
                ahead
            } else {
                ahead.min(least[w.from as usize])
            };
            // Sure of the place by its own lead, the way there by the least on it: the start's lead is how near it is now, which a way
            // straight off it leaves behind, and what is to be got past before it gets there is none
            let along = ((w.along - near) / (far - near)).clamp(0.0, 1.0);
            let there = (ahead / (2.0 * lead) + 0.5).clamp(0.0, 1.0);
            let way = (least[i] / lead + 1.0).clamp(0.0, 1.0);
            best = best.max(along * there * way);
        }
        best
    }

    fn ahead_rising(&self, from: [f32; 3], dir: [f32; 2], distance: f32, rise: f32) -> bool {
        let mut y = from[1];
        let n = (distance / (self.grid.cell * 0.5)).ceil() as usize;
        for i in 1..=n {
            let d = i as f32 * self.grid.cell * 0.5;
            let (x, z) = (from[0] + dir[0] * d, from[2] + dir[1] * d);
            let Some((ix, iz)) = self.grid.cell_of(x, z) else {
                return false;
            };
            let Some(layer) = self.grid.layer_at(ix, iz, y) else {
                return false;
            };
            let jumped = || {
                let top = self.grid.surface(ix, iz, layer);
                top - y <= rise
                    && self.walkable(ix, iz, layer)
                    && !self.grid.wall(ix, iz, top + 0.6, top + 1.4)
            };
            if (self.step_cost(y, ix, iz, layer).is_none() && !jumped())
                || self.blocked.contains_key(&self.node(ix, iz, layer))
            {
                return false;
            }
            // Off an edge the feet are in the air for these few units, over the face that stands in
            // the cells at its foot
            y = y.max(self.grid.surface(ix, iz, layer));
        }
        true
    }
}

/// Which cells are near where nothing stands above the water
fn shore_of(grid: &Grid, water: f32) -> Vec<bool> {
    let (nx, nz) = (grid.nx, grid.nz);
    let sea = |ix: usize, iz: usize| {
        let top = grid.surface(ix, iz, 0);
        top.is_nan() || top < water + DRY_MARGIN
    };
    let reach = (SHORE_REACH / grid.cell).ceil() as usize;
    let mut out = vec![false; nx * nz];
    for iz in 0..nz {
        for ix in 0..nx {
            if !sea(ix, iz) {
                continue;
            }
            for z in iz.saturating_sub(reach)..(iz + reach + 1).min(nz) {
                for x in ix.saturating_sub(reach)..(ix + reach + 1).min(nx) {
                    out[z * nx + x] = true;
                }
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn nav() -> Nav {
        Nav::new(Grid::flat(40, 40, 15.5), 15.0)
    }

    fn walk(_: [f32; 3]) -> f32 {
        0.1
    }

    fn free(_: [f32; 3], _: f32) -> f32 {
        0.0
    }

    #[test]
    fn spread_can_improve_a_slow_diagonal_and_start_a_new_search() {
        let mut n = nav();
        let start = n.grid.centre(10, 10, 15.5);
        let goal = n.grid.centre(11, 11, 15.5);
        let cell = n.grid.cell;
        // Entering the slow tile diagonally costs more than two axial steps.
        let asked = std::cell::Cell::new(false);
        let speed = |q| {
            assert_ne!(q, start, "a return to the origin cannot save time");
            if q == goal {
                assert!(
                    !asked.replace(true),
                    "the diagonal already priced this tile"
                );
                0.05
            } else {
                0.2
            }
        };
        let mut arrival = None;
        n.spread(start, 100.0, false, &speed, &|_, _| true, &mut |q, t| {
            if q == goal {
                arrival = Some(t);
            }
        });
        assert_eq!(arrival, Some(cell / 0.2 + cell / 0.05));

        // A zero arrival from the previous search must not block the return.
        let mut reached = false;
        n.spread(goal, 100.0, false, &walk, &|_, _| true, &mut |q, _| {
            reached |= q == start;
        });
        assert!(reached);
    }

    #[test]
    fn saved_steps_follow_the_tide_drop_limit_and_blocks() {
        let mut n = Nav::new(Grid::flat(1, 2, 16.0).channel(1, 2, 15.5), 15.0);
        let start = n.grid.centre(0, 0, 16.0);
        let goal = n.grid.centre(0, 1, 15.5);
        let reaches = |n: &mut Nav, drop| {
            let mut seen = false;
            n.spread_on_ramps(start, 20.0, &|_| drop, &walk, &mut |q, _| seen |= q == goal);
            seen
        };
        assert!(reaches(&mut n, DROP));
        assert!(!reaches(&mut n, 0.25));
        n.block(goal, 100);
        assert!(!reaches(&mut n, DROP));
        n.forget_marks();
        assert!(reaches(&mut n, DROP));
        n.set_water(15.4);
        assert!(!reaches(&mut n, DROP));
        n.set_water(15.0);
        assert!(reaches(&mut n, DROP));
        n.grid = Grid::flat(1, 2, 16.0);
        assert!(!reaches(&mut n, DROP));
    }

    #[test]
    fn cached_steps_match_full_terrain_checks_on_stacked_floors() {
        let grid = Grid::flat(14, 14, 15.5)
            .platform((3, 10), (4, 8), 18.5)
            .with_grate((5, 9), (9, 12), 17.0);
        let mut n = Nav::new(grid, 15.0);
        let start = n.grid.centre(2, 3, 15.5);
        let run = |n: &mut Nav| {
            let mut seen = Vec::new();
            n.spread(start, 250.0, true, &walk, &|_, _| true, &mut |q, t| {
                seen.push((q, t.to_bits()));
            });
            seen
        };
        let first = run(&mut n);
        assert!(first.iter().any(|(q, _)| q[1] == 18.5));
        assert_eq!(first, run(&mut n));
        for step in &mut n.grid.steps.exits {
            step.clear = false;
        }
        assert_eq!(first, run(&mut n));
    }

    #[test]
    fn a_path_goes_there_and_round_what_is_blocked() {
        let mut n = nav();
        let goal = [18.0, 15.5, 5.0];
        let near = |q: [f32; 3], _: f32| crate::geom::flat(q, goal) < 0.8;
        let h = |q: [f32; 3]| crate::geom::flat(q, goal) / 0.1;
        let (straight, frames) = n
            .route([2.0, 15.5, 5.0], 1, 1000.0, &walk, &free, &near, &h)
            .unwrap();
        assert!((frames - 155.0).abs() < 10.0, "{frames}");
        n.block([10.0, 15.5, 5.0], 1000);
        let (round, _) = n
            .route([2.0, 15.5, 5.0], 1, 1000.0, &walk, &free, &near, &h)
            .unwrap();
        assert!(round.len() >= straight.len());
        assert!(
            round
                .iter()
                .all(|q| crate::geom::flat(*q, [10.0, 15.5, 5.0]) > 0.9)
        );
    }

    #[test]
    fn a_block_runs_out() {
        let mut n = nav();
        n.block([10.0, 15.5, 5.0], 100);
        let goal = [10.0, 15.5, 5.0];
        let near = |q: [f32; 3], _: f32| crate::geom::flat(q, goal) < 0.5;
        let none = |_: [f32; 3]| 0.0;
        assert!(
            n.route([2.0, 15.5, 5.0], 50, 1000.0, &walk, &free, &near, &none)
                .is_none()
        );
        assert!(
            n.route([2.0, 15.5, 5.0], 200, 1000.0, &walk, &free, &near, &none)
                .is_some()
        );
    }

    #[test]
    fn a_moving_danger_counts_when_it_is_reached() {
        let mut n = nav();
        let goal = [18.0, 15.5, 5.0];
        let near = |q: [f32; 3], _: f32| crate::geom::flat(q, goal) < 0.8;
        let none = |_: [f32; 3]| 0.0;
        // The middle of the way is dangerous only until frame 40, long before it is reached
        let later = |q: [f32; 3], t: f32| {
            if crate::geom::flat(q, [10.0, 15.5, 5.0]) < 2.0 && t < 40.0 {
                100.0
            } else {
                0.0
            }
        };
        let (path, _) = n
            .route([2.0, 15.5, 5.0], 1, 1000.0, &walk, &later, &near, &none)
            .unwrap();
        // It goes straight through
        assert!(
            path.iter()
                .any(|q| crate::geom::flat(*q, [10.0, 15.5, 5.0]) < 0.8),
            "{path:?}"
        );
    }

    /// A way from below a wall to above it, by a stage whose every place is cut by it
    fn over(height: f32, n: &mut Nav) -> Option<(Vec<[f32; 3]>, f32)> {
        let goal = [5.0, 15.5 + height, 15.0];
        let near = |q: [f32; 3], _: f32| crate::geom::flat(q, goal) < 0.8 && q[1] > 15.6;
        let none = |_: [f32; 3]| 0.0;
        n.route([5.0, 15.5, 5.0], 1, 1000.0, &walk, &free, &near, &none)
    }

    /// A boss's eggs lie where it is killed on ground over the water line; killed under it, on the
    /// first ground over the line up its way out of the water, or the nearest such ground where its
    /// way goes into the sea
    #[test]
    fn eggs_from_the_water_lie_on_the_first_ground_up_the_bosss_way() {
        // Water at 15.0 over ground at 13.0 for z under 10, ground at 16.0 from there on
        let n = Nav::new(Grid::flat(40, 40, 13.0).raised(20, 16.0), 15.0);
        let dry = [5.0, 16.0, 12.0];
        assert_eq!(n.ashore(dry, [0.0, 1.0]), dry);
        let wet = [5.0, 13.0, 5.0];
        let up = n.ashore(wet, [0.0, 1.0]);
        assert_eq!(up[1], 16.0);
        assert!((up[2] - 10.0).abs() <= 0.5, "{up:?}");
        // Its way off out to sea: the nearest ground over the line round it, the same edge
        let round = n.ashore(wet, [0.0, -1.0]);
        assert_eq!(round[1], 16.0);
        assert!(
            (round[2] - 10.0).abs() <= 0.5 && (round[0] - 5.0).abs() <= 0.5,
            "{round:?}"
        );
        // Nothing over the line near: where it was
        let far = [5.0, 13.0, 0.5];
        let flooded = Nav::new(Grid::flat(40, 40, 13.0), 15.0);
        assert_eq!(flooded.ashore(far, [0.0, 1.0]), far);
    }

    #[test]
    fn a_wall_is_a_way_up_at_its_cost_and_too_high_a_one_is_none() {
        let mut low = Nav::new(Grid::flat(40, 40, 15.5).raised(20, 17.0), 15.0);
        let (path, frames) = over(1.5, &mut low).unwrap();
        assert!(path.windows(2).any(|s| s[1][1] - s[0][1] > 1.0), "{path:?}");
        assert!((frames - (100.0 + up_cost(1.5))).abs() < 15.0, "{frames}");
        let mut high = Nav::new(Grid::flat(40, 40, 15.5).raised(20, 19.5), 15.0);
        let (_, frames) = over(4.0, &mut high).unwrap();
        assert!((frames - (100.0 + up_cost(4.0))).abs() < 15.0, "{frames}");
        assert!(up_cost(4.0) > up_cost(1.5));
        let mut none = Nav::new(
            Grid::flat(40, 40, 15.5).raised(20, 15.5 + UP_MOST + 0.5),
            15.0,
        );
        assert!(over(UP_MOST + 0.5, &mut none).is_none());
    }

    /// A wall's lane once painted is a swim up it and no more: the place on top is that much
    /// nearer, so a climb half done is not left for a place no nearer
    #[test]
    fn a_painted_lane_up_a_wall_costs_its_swim_alone() {
        let mut n = Nav::new(Grid::flat(40, 40, 15.5).raised(20, 19.5), 15.0);
        let (path, before) = over(4.0, &mut n).unwrap();
        let up = path
            .windows(2)
            .find(|s| s[1][1] - s[0][1] > 2.0)
            .expect("a step up the wall");
        n.painted_up(up[0], up[1], 1, 1000);
        let (_, after) = over(4.0, &mut n).unwrap();
        let saved = up_cost(4.0) - 4.0 / WALL_SWIM;
        assert!((before - after - saved).abs() < 2.0, "{before} {after}");
    }

    /// On the planner's map a wall goes up to no corner of a platform's top, where the swim up the face beside it slides along it and falls
    /// back off the lip, but to the middle of a face; and a flood kept to low walls goes up none of it
    #[test]
    fn a_square_map_goes_up_a_face_and_not_its_corner() {
        // A platform 4.0 up, cells 10 to 19 each way, the feet off its corner
        let grid = || Grid::flat(40, 40, 15.5).platform((10, 20), (10, 20), 19.5);
        let goal = [7.5, 19.5, 7.5];
        let near = |q: [f32; 3], _: f32| crate::geom::flat(q, goal) < 0.8 && q[1] > 19.0;
        let none = |_: [f32; 3]| 0.0;
        let corners = [(10, 10), (19, 10), (10, 19), (19, 19)];
        let mut n = Nav::new(grid(), 15.0);
        n.square_tops();
        let (path, _) = n
            .route([10.8, 15.5, 4.6], 1, 2000.0, &walk, &free, &near, &none)
            .expect("a way up");
        let top = path
            .windows(2)
            .find(|s| s[1][1] - s[0][1] > 2.0)
            .expect("a wall")[1];
        let cell = ((top[0] / 0.5) as usize, (top[2] / 0.5) as usize);
        assert!(!corners.contains(&cell), "{cell:?} of {path:?}");
        // Nothing gets up a wall of 4.0 kept to walls of 3.0
        let mut up = false;
        n.spread_up_to([10.8, 15.5, 4.6], 2000.0, 3.0, &walk, &mut |q, _| {
            up |= q[1] > 19.0
        });
        assert!(!up);
    }

    #[test]
    fn a_step_without_a_face_is_no_wall() {
        // A bridge's edge overhead: as high, and nothing to swim up
        let mut grid = Grid::flat(40, 40, 15.5).raised(20, 17.5);
        grid.clear_walls();
        let mut n = Nav::new(grid, 15.0);
        assert!(over(2.0, &mut n).is_none());
    }

    #[test]
    fn a_wall_that_failed_is_left_out_until_its_time() {
        let mut n = Nav::new(Grid::flat(40, 40, 15.5).raised(20, 17.0), 15.0);
        let (path, _) = over(1.5, &mut n).unwrap();
        let top = path.windows(2).find(|s| s[1][1] - s[0][1] > 1.0).unwrap()[1];
        n.fail_up(top, 100);
        let (again, _) = over(1.5, &mut n).unwrap();
        let top_again = again.windows(2).find(|s| s[1][1] - s[0][1] > 1.0).unwrap()[1];
        assert_ne!(top, top_again);
        // Its time over, the way there is as it was
        let goal = [top[0], top[1], 15.0];
        let near = |q: [f32; 3], _: f32| crate::geom::flat(q, goal) < 0.3;
        let none = |_: [f32; 3]| 0.0;
        let (later, _) = n
            .route([top[0], 15.5, 5.0], 200, 1000.0, &walk, &free, &near, &none)
            .unwrap();
        assert!(
            later.iter().any(|q| crate::geom::flat(*q, top) < 0.3),
            "{later:?}"
        );
    }

    #[test]
    fn the_walls_near_a_place_are_found_by_height() {
        let n = Nav::new(Grid::flat(40, 40, 15.5).raised(20, 19.5), 15.0);
        // The face is at z 10; from z 8, a foot and a top on either side of it
        let walls = n.walls_near([5.0, 15.5, 8.0], 3.0, 2.5);
        assert!(!walls.is_empty());
        assert!(
            walls
                .iter()
                .all(|(a, b)| a[2] < 10.0 && b[2] > 10.0 && b[1] - a[1] > 3.9),
            "{walls:?}"
        );
        assert!(n.walls_near([5.0, 15.5, 8.0], 3.0, 4.5).is_empty());
        assert!(n.walls_near([5.0, 15.5, 3.0], 3.0, 2.5).is_empty());
    }

    #[test]
    fn under_the_water_is_no_ground() {
        let n = Nav::new(Grid::flat(40, 40, 14.0), 15.0);
        assert!(n.node_at([5.0, 14.0, 5.0]).is_none());
        assert!(!n.dry_ahead([5.0, 14.0, 5.0], [1.0, 0.0], 2.0));
    }

    #[test]
    fn the_map_edge_is_shore_and_the_middle_is_not() {
        let n = nav();
        assert!(!n.is_shore(10.0, 10.0));
        assert!(n.is_shore(500.0, 10.0));
    }

    #[test]
    fn a_way_off_an_edge_is_dry_whatever_face_stands_at_its_foot() {
        // Raised from row 20 on, with the face standing in the row below it
        let grid = Grid::flat(40, 40, 15.5)
            .raised(20, 19.5)
            .face_in_row(20, 30.0, 30.0)
            .face_in_row(19, 15.5, 19.5);
        let nav = Nav::new(grid, 15.0);
        assert!(nav.dry_ahead([10.0, 19.5, 10.4], [0.0, -1.0], 1.5));
    }

    #[test]
    fn a_straight_walk_on_flat_ground_is_clear() {
        let n = nav();
        assert!(n.walk_clear([2.0, 15.5, 2.0], [8.0, 15.5, 8.0]));
        assert!(!n.walk_clear([2.0, 15.5, 2.0], [80.0, 15.5, 8.0]));
    }

    #[test]
    fn what_a_wall_shuts_off_is_not_reachable() {
        let mut n = Nav::new(Grid::flat(40, 40, 15.5), 15.0);
        n.flood_from([2.0, 15.5, 2.0]);
        assert!(n.reachable([15.0, 15.5, 15.0]));
    }
}
