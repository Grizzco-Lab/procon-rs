//! Paths over the ground grid: A* over steps between the surfaces of cells, in frames. Each step costs
//! the frames it takes at the speed the caller gives for that place (swimming our ink, walking, wading
//! the enemy's), more near the water and where nobody has stood, plus what the forecast says of being
//! there at the frame it gets there. So moving things are planned around in time without a time axis
//! in the graph: a place counts by when it is reached.
//!
//! A cell's surface is a node. A step up is at most `STEP`, a drop anything to `DROP`, and no wall
//! may stand in the way at body height. A wall up to [`UP_MOST`] is a step too, with its own cost in
//! frames, [`up_cost`]: a jump where one gets up it, else paint and a swim. The brain's `WallMove` walks it.

use crate::terrain::Grid;
use std::cmp::Ordering;
use std::collections::{BinaryHeap, HashMap};

/// Highest a walker steps up
const STEP: f32 = 0.45;
/// Furthest it drops
const DROP: f32 = 12.0;
/// The highest wall that is a way up: paint reaches further, the swim takes longer than a way round (G)
pub const UP_MOST: f32 = 6.5;
/// The most a jump gets the feet up, a held one (F: 1.73, less a margin)
pub const JUMP_UP: f32 = 1.55;
/// Frames of a jump at a wall: the 30 up to its top and those to come down, some of which go on (F)
const JUMP_FRAMES: f32 = 40.0;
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
/// A swim jump, B at a swim's speed with ZL down through the air: how fast it rises and falls, and goes along, a margin taken off
/// what was seen (F: the player's 20 with ZL all the way: 0.157 along from first to last, the top 1.07 at frame 16; on the level 34 to 41 frames and 5.0 to
/// 5.8 units, 0.3 to 1 lower 6, 2 to 3 lower 7.1 to 7.6 in 50, 7 lower 10.2 in 70; 0.085 was half of that, and the gaps it left on the map were 4 units and under)
pub const JUMP_RISE: f32 = 0.119;
pub const JUMP_FALL: f32 = 0.0068;
pub const JUMP_ALONG: f32 = 0.145;
/// How far a jump is looked for, and how far apart its landings
const JUMP_LOOK: f32 = 9.0;
const JUMP_LOOK_STEP: f32 = 0.5;
/// How many ways out of a place, and how many near the feet the look ahead takes
const JUMP_WAYS: usize = 16;
const JUMPS_NEAR: usize = 4;
/// The ground behind a takeoff that makes the speed, units: top speed by frame 10 of a swim, at 1.2 units (F)
pub const JUMP_RUN_UP: f32 = 1.5;
/// The most above the takeoff a landing can be (F: the top of the arc 1.0 to 1.1, a margin taken off)
const JUMP_LAND_UP: f32 = 0.6;
/// What lies this far under the takeoff, with ground on the far side at its level, is a gap to be got over (G)
pub const JUMP_TRENCH: f32 = 1.5;
/// The ground a landing has beyond it, for one that comes down a little long (G)
const JUMP_LAND_ROOM: f32 = 0.5;
/// Frames a jump's start takes on top of its air: the walk or a tap to its speed is the speed's (G)
const JUMP_TAKES: f32 = 4.0;
/// The speed that a walk's run-up is no good under: on the enemy's ink there is no swim to jump from
const JUMP_SPEED_LEAST: f32 = 0.06;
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

/// A way over a gap
#[derive(Clone, Copy, Debug)]
struct Jump {
    to: u32,
    frames: f32,
}

/// Under this above the water line, a place nobody stood on is not ground
const DRY_MARGIN: f32 = 0.3;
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

/// The navigator of one stage at one water line
pub struct Nav {
    /// The ground
    pub grid: Grid,
    /// The water's height
    pub water: f32,
    /// Places found blocked by being stuck there, until a frame
    blocked: HashMap<u32, u64>,
    /// Nodes that can be walked to from the middle of the stage: what lies elsewhere is no goal
    connected: Vec<bool>,
    /// Cells within [`SHORE_REACH`] of where nothing stands above the water: a bite's knockback
    /// or a slope from there ends in the sea
    shore: Vec<bool>,
    /// Walls found not to go when tried, by the node on top, until a frame
    up_failed: HashMap<u32, u64>,
    /// The swim jumps out of each place that has one
    jumps: HashMap<u32, Vec<Jump>>,
    /// What [`Self::find_rounds`] found, and its cells' side in the grid's and the map's width
    rounds: Vec<bool>,
    rounds_of: (usize, usize),
    came: Vec<u32>,
    best: Vec<f32>,
    time: Vec<f32>,
    stamp: Vec<u32>,
    round: u32,
}

const NONE: u32 = u32::MAX;
/// How far from the sea the ground counts as shore
const SHORE_REACH: f32 = 1.5;
/// A cell of the map of ways round, units, and how much of it has to be ground: about a walkway's width,
/// so that one is a chain of them (G: on Spawning Grounds a pier goes and its ring stays)
const ROUND_CELL: f32 = 6.0;
const ROUND_LAND: f32 = 0.3;

impl Nav {
    /// A navigator over a grid
    pub fn new(grid: Grid, water: f32) -> Self {
        let nodes = grid.nx * grid.nz * grid.layers;
        let shore = shore_of(&grid, water);
        let mut nav = Self {
            grid,
            water,
            blocked: HashMap::new(),
            connected: Vec::new(),
            shore,
            up_failed: HashMap::new(),
            jumps: HashMap::new(),
            rounds: Vec::new(),
            rounds_of: (1, 1),
            came: vec![NONE; nodes],
            best: vec![0.0; nodes],
            time: vec![0.0; nodes],
            stamp: vec![0; nodes],
            round: 0,
        };
        nav.find_jumps();
        nav
    }

    /// Every gap a swim jump gets over: water, a drop with ground at this level beyond it, from a place with the ground behind it
    /// for a swim's speed, to the nearest place across, each way, with the arc free of the stage. What walking and swimming
    /// cannot join is joined so, as the player joins it
    fn find_jumps(&mut self) {
        let mut jumps: HashMap<u32, Vec<Jump>> = HashMap::new();
        let ways: Vec<[f32; 2]> = (0..JUMP_WAYS)
            .map(|k| {
                let a = k as f32 * core::f32::consts::TAU / JUMP_WAYS as f32;
                [a.cos(), a.sin()]
            })
            .collect();
        for iz in 0..self.grid.nz {
            for ix in 0..self.grid.nx {
                for layer in 0..self.grid.layers {
                    let y = self.grid.surface(ix, iz, layer);
                    if y.is_nan() {
                        break;
                    }
                    if !self.walkable(ix, iz, layer) {
                        continue;
                    }
                    let at = self.grid.centre(ix, iz, y);
                    for way in &ways {
                        if let Some(jump) = self.jump_from(at, *way) {
                            jumps
                                .entry(self.node(ix, iz, layer))
                                .or_default()
                                .push(jump);
                        }
                    }
                }
            }
        }
        self.jumps = jumps;
    }

    /// The ground at a place that a walker at this height could be on, not over `drop` under it
    fn ground_near(&self, x: f32, z: f32, y: f32, drop: f32) -> bool {
        self.grid.cell_of(x, z).is_some_and(|(ix, iz)| {
            (0..self.grid.layers).any(|l| {
                let h = self.grid.surface(ix, iz, l);
                !h.is_nan() && h <= y + STEP && y - h <= drop && self.walkable(ix, iz, l)
            })
        })
    }

    /// A swim jump from a place along a way, if it has a gap right in front of it
    fn jump_from(&self, at: [f32; 3], way: [f32; 2]) -> Option<Jump> {
        let y = at[1];
        let along = |r: f32| (at[0] + way[0] * r, at[2] + way[1] * r);
        let (x, z) = along(self.grid.cell * 2.0);
        if self.ground_near(x, z, y, JUMP_TRENCH) {
            return None;
        }
        // The run-up
        let mut back = 0.5;
        while back <= JUMP_RUN_UP {
            let (x, z) = along(-back);
            let body = self
                .grid
                .cell_of(x, z)
                .is_some_and(|(ix, iz)| !self.grid.wall(ix, iz, y + 0.6, y + 1.4));
            if !body || !self.ground_near(x, z, y, STEP) {
                return None;
            }
            back += 0.5;
        }
        // The nearest landing it reaches
        let mut r = self.grid.cell * 3.0;
        let mut water = false;
        while r <= JUMP_LOOK {
            let (x, z) = along(r);
            r += JUMP_LOOK_STEP;
            let (ix, iz) = self.grid.cell_of(x, z)?;
            let over = !(0..self.grid.layers).any(|l| {
                let h = self.grid.surface(ix, iz, l);
                !h.is_nan() && h <= y + STEP && self.walkable(ix, iz, l)
            });
            water |= over;
            for l in 0..self.grid.layers {
                let h = self.grid.surface(ix, iz, l);
                if h.is_nan() {
                    break;
                }
                let drop = y - h;
                if !self.walkable(ix, iz, l) || !(-JUMP_LAND_UP..=DROP).contains(&drop) {
                    continue;
                }
                // Dropping to what a walk off the edge comes down on too is no gap
                if !water && drop > JUMP_TRENCH {
                    continue;
                }
                let frames = jump_frames(drop);
                let reach = r - JUMP_LOOK_STEP;
                if reach > frames * JUMP_ALONG {
                    continue;
                }
                let spot = self.grid.centre(ix, iz, h);
                let (past_x, past_z) = along(reach + JUMP_LAND_ROOM);
                if self.grid.grate(spot[0], spot[1], spot[2])
                    || self.shore[iz * self.grid.nx + ix]
                        && !self.ground_near(past_x, past_z, h, STEP)
                    || !self.ground_near(past_x, past_z, h, STEP)
                    || !self.arc_free(at, way, reach, frames)
                {
                    continue;
                }
                return Some(Jump {
                    to: self.node(ix, iz, l),
                    frames: frames + JUMP_TAKES,
                });
            }
        }
        None
    }

    /// Whether a jump's arc is free of the stage, a body's height over it
    pub fn arc_free(&self, at: [f32; 3], way: [f32; 2], reach: f32, frames: f32) -> bool {
        const STEPS: usize = 10;
        (1..STEPS).all(|k| {
            let s = k as f32 / STEPS as f32;
            let t = frames * s;
            let high = at[1] + JUMP_RISE * t - JUMP_FALL * t * t / 2.0;
            let q = [
                at[0] + way[0] * reach * s,
                high + 0.4,
                at[2] + way[1] * reach * s,
            ];
            self.grid.free_at(q)
        })
    }

    /// Whether two points of a path, one after the other, are the two ends of a jump: no step goes further than a cell's diagonal
    pub fn jump_between(&self, a: [f32; 3], b: [f32; 3]) -> bool {
        crate::geom::flat(a, b) > self.grid.cell * 2.0
    }

    /// Whether what lies between two places is the sea: nothing stands above the water at some point of the straight way
    pub fn over_water(&self, a: [f32; 3], b: [f32; 3]) -> bool {
        const STEPS: usize = 8;
        (1..STEPS).any(|k| {
            let s = k as f32 / STEPS as f32;
            let (x, z) = (a[0] + (b[0] - a[0]) * s, a[2] + (b[2] - a[2]) * s);
            self.grid
                .ground(x, a[1].max(b[1]) + STEP, z)
                .is_none_or(|g| g < self.water + DRY_MARGIN)
        })
    }

    /// The jumps out of places near this one, a few and each another way: where it takes off and where it comes down
    pub fn jumps_near(&self, p: [f32; 3], reach: f32) -> Vec<([f32; 3], [f32; 3])> {
        let Some((cx, cz)) = self.grid.cell_of(p[0], p[2]) else {
            return Vec::new();
        };
        let r = (reach / self.grid.cell).ceil() as i32;
        let mut all: Vec<([f32; 3], [f32; 3])> = Vec::new();
        for dz in -r..=r {
            for dx in -r..=r {
                let (x, z) = (cx as i32 + dx, cz as i32 + dz);
                if x < 0 || z < 0 || x >= self.grid.nx as i32 || z >= self.grid.nz as i32 {
                    continue;
                }
                let (ix, iz) = (x as usize, z as usize);
                let Some(layer) = self.grid.layer_at(ix, iz, p[1]) else {
                    continue;
                };
                let Some(jumps) = self.jumps.get(&self.node(ix, iz, layer)) else {
                    continue;
                };
                let y = self.grid.surface(ix, iz, layer);
                if (y - p[1]).abs() > STEP {
                    continue;
                }
                let from = self.grid.centre(ix, iz, y);
                // Its takeoff has to be there to go straight to, as the mind goes: a kerb or a wall between is another way
                if !self.walk_clear(p, from) {
                    continue;
                }
                for jump in jumps {
                    if self.blocked.contains_key(&jump.to) {
                        continue;
                    }
                    let (jx, jz, jl) = self.unpack(jump.to);
                    all.push((
                        from,
                        self.grid.centre(jx, jz, self.grid.surface(jx, jz, jl)),
                    ));
                }
            }
        }
        // The nearest takeoff of each way, not the first the scan comes to (F: b172, one 6 off and another way from the feet with its like at 2)
        all.sort_by(|a, b| crate::geom::flat(p, a.0).total_cmp(&crate::geom::flat(p, b.0)));
        let mut out: Vec<([f32; 3], [f32; 3])> = Vec::new();
        for (from, to) in all {
            let way = crate::geom::toward(from, to);
            if out.iter().all(|(f, o)| {
                let w = crate::geom::toward(*f, *o);
                way[0] * w[0] + way[1] * w[1] < 0.7
            }) {
                out.push((from, to));
            }
        }
        out.truncate(JUMPS_NEAR);
        out
    }

    /// How many ways over a gap there are, for the log
    pub fn jump_count(&self) -> usize {
        self.jumps.values().map(Vec::len).sum()
    }

    /// Another wave, another tide: the water's line, its shore, and what was found blocked goes with the basket
    pub fn set_water(&mut self, water: f32) {
        self.water = water;
        self.shore = shore_of(&self.grid, water);
        self.blocked.clear();
        self.up_failed.clear();
        self.find_jumps();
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
        if !self.walkable(ix, iz, layer) {
            return None;
        }
        let y = self.grid.surface(ix, iz, layer);
        if y - from_y > STEP || from_y - y > DROP {
            return None;
        }
        let top = from_y.max(y);
        if self.grid.wall(ix, iz, top + 0.6, top + 1.4) {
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
        if !self.walkable(to.0, to.1, layer) {
            return None;
        }
        let y = self.grid.surface(to.0, to.1, layer);
        let height = y - from_y;
        if height <= STEP || height > UP_MOST {
            return None;
        }
        let face = |c: (usize, usize)| self.grid.wall(c.0, c.1, from_y + 0.3, y - 0.1);
        if !face(to) && !face(from) {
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
        Some(up_cost(height))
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

    /// A wall did not go: it is left out of the ways until a frame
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

    /// What being stuck marked is forgotten: marks round the feet can shut them in (seen, job 125: a bomb's
    /// blast waited for, no way out of the marks). What is blocked for good stays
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
            for jump in self.jumps.get(&node).into_iter().flatten() {
                if !seen[jump.to as usize] {
                    seen[jump.to as usize] = true;
                    work.push(jump.to);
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
        let start = self.node_at(from)?;
        self.round += 1;
        let round = self.round;
        self.blocked.retain(|_, until| *until > f);
        self.up_failed.retain(|_, until| *until > f);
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
                    let ng = g + frames * c + risk(q, nt) + waits;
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
            // Over a gap, from a place with a swim's speed to be had
            let jumps = self.jumps.get(&node).cloned().unwrap_or_default();
            if speed(p) >= JUMP_SPEED_LEAST {
                for jump in jumps {
                    if self.blocked.contains_key(&jump.to) {
                        continue;
                    }
                    let (jx, jz, jl) = self.unpack(jump.to);
                    let q = self.grid.centre(jx, jz, self.grid.surface(jx, jz, jl));
                    let nt = t + jump.frames;
                    let ng = g + jump.frames + risk(q, nt);
                    let i = jump.to as usize;
                    if self.stamp[i] != round || ng < self.best[i] {
                        self.stamp[i] = round;
                        self.best[i] = ng;
                        self.time[i] = nt;
                        self.came[i] = node;
                        open.push(Open {
                            cost: ng + heuristic(q),
                            node: jump.to,
                        });
                    }
                }
            }
        }
        None
    }

    /// Frames to every place from a place, up to `limit`, through what `allow(place, frame)` lets by, each
    /// place reached going to `visit(place, frame)`: what can be got to first, for a plan against a pursuer.
    /// Up walls too if it `climbs`, as a player does and an Eel does not
    pub fn spread(
        &mut self,
        from: [f32; 3],
        limit: f32,
        climbs: bool,
        speed: &dyn Fn([f32; 3]) -> f32,
        allow: &dyn Fn([f32; 3], f32) -> bool,
        visit: &mut dyn FnMut([f32; 3], f32),
    ) {
        let Some(start) = self.node_at(from) else {
            return;
        };
        self.round += 1;
        let round = self.round;
        let mut open = BinaryHeap::new();
        self.best[start as usize] = 0.0;
        self.stamp[start as usize] = round;
        open.push(Open {
            cost: 0.0,
            node: start,
        });
        while let Some(Open { node, cost }) = open.pop() {
            if cost > self.best[node as usize] + 1e-3 {
                continue;
            }
            let (ix, iz, layer) = self.unpack(node);
            let y = self.grid.surface(ix, iz, layer);
            visit(self.grid.centre(ix, iz, y), cost);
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
                    let n = self.node(nx, nz, l);
                    let i = n as usize;
                    // Walking and climbing only add time. Skip the terrain and ink
                    // queries when even a free step could not improve this arrival.
                    if self.stamp[i] == round && self.best[i] <= cost {
                        continue;
                    }
                    let up = if self.step_cost(y, nx, nz, l).is_some() {
                        0.0
                    } else if climbs && (dx == 0 || dz == 0) {
                        match self.up_frames(y, (ix, iz), (nx, nz), l) {
                            Some(up) => up,
                            None => continue,
                        }
                    } else {
                        continue;
                    };
                    if self.blocked.contains_key(&n) {
                        continue;
                    }
                    let q = self.grid.centre(nx, nz, self.grid.surface(nx, nz, l));
                    let t = cost + len * self.grid.cell / speed(q).max(0.01) + up;
                    // A wall is climbed from its foot: that has to stay free until the climb is done
                    let foot_free = up == 0.0 || allow(self.grid.centre(ix, iz, y), t);
                    if t <= limit
                        && foot_free
                        && (self.stamp[i] != round || t < self.best[i])
                        && allow(q, t)
                    {
                        self.stamp[i] = round;
                        self.best[i] = t;
                        open.push(Open { cost: t, node: n });
                    }
                }
            }
            // What climbs jumps too, and what chases does neither
            if climbs && speed(self.grid.centre(ix, iz, y)) >= JUMP_SPEED_LEAST {
                for jump in self.jumps.get(&node).cloned().unwrap_or_default() {
                    if self.blocked.contains_key(&jump.to) {
                        continue;
                    }
                    let (jx, jz, jl) = self.unpack(jump.to);
                    let q = self.grid.centre(jx, jz, self.grid.surface(jx, jz, jl));
                    let t = cost + jump.frames;
                    let i = jump.to as usize;
                    if t <= limit && (self.stamp[i] != round || t < self.best[i]) && allow(q, t) {
                        self.stamp[i] = round;
                        self.best[i] = t;
                        open.push(Open {
                            cost: t,
                            node: jump.to,
                        });
                    }
                }
            }
        }
    }

    /// A single bounded spread for the fixed stands in a new schedule. An
    /// unvisited stand is beyond the budget in this model. A missing grid
    /// node gives no estimate, including when the feet have left the map.
    pub(crate) fn stand_times(
        &mut self,
        from: [f32; 3],
        frame: u64,
        stands: &[Option<[f32; 3]>],
        limit: f32,
        speed: f32,
    ) -> Vec<Option<f32>> {
        if limit <= 0.0 || !stands.iter().any(Option::is_some) || self.node_at(from).is_none() {
            return Vec::new();
        }
        self.blocked.retain(|_, until| *until > frame);
        self.up_failed.retain(|_, until| *until > frame);
        self.spread(from, limit, true, &|_| speed, &|_, _| true, &mut |_, _| {});
        stands
            .iter()
            .map(|&stand| {
                let i = self.node_at(stand?)? as usize;
                Some(if self.stamp[i] == self.round {
                    self.best[i]
                } else {
                    limit
                })
            })
            .collect()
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
            if self.step_cost(y, ix, iz, layer).is_none()
                || self.blocked.contains_key(&self.node(ix, iz, layer))
            {
                return false;
            }
            // Off an edge the feet are in the air for these few units, over the face that stands in the cells at its
            // foot (seen, job 394: the way down off a platform stopped by its own face, the feet turning at its
            // edge for 35 frames with a Maws about to bite)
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
        let speed = |q| {
            assert_ne!(q, start, "a return to the origin cannot save time");
            if q == goal { 0.05 } else { 0.2 }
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

    #[test]
    fn stand_times_account_for_the_climb_and_do_not_reuse_an_old_spread() {
        let mut n = Nav::new(Grid::flat(40, 40, 15.5).raised(20, 19.5), 15.0);
        let start = [5.0, 15.5, 5.0];
        let stands = [None, Some([5.0, 19.5, 15.0])];
        let times = n.stand_times(start, 1, &stands, 500.0, 0.1);
        assert_eq!(times[0], None);
        assert!(times[1].unwrap() > 100.0);
        assert!(n.stand_times(start, 2, &[None], 100.0, 0.1).is_empty());
        assert_eq!(n.stand_times(start, 3, &stands, 80.0, 0.1)[1], Some(80.0));
        assert!(n.stand_times([-50.0; 3], 4, &stands, 500.0, 0.1).is_empty());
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
    fn a_gap_of_water_a_swim_jump_clears_joins_two_lands_and_a_wider_one_does_not() {
        // Land but for a channel of water across z from 30, so many cells wide
        let gap = |cells: usize| {
            let mut grid = Grid::flat(240, 240, 15.5).channel(180, 180 + cells, 14.0);
            grid.ox = -60.0;
            grid.oz = -60.0;
            Nav::new(grid, 15.0)
        };
        let across = |n: &mut Nav, past: f32| {
            n.route(
                [0.0, 15.5, 28.0],
                0,
                2000.0,
                &|_| 0.17,
                &|_, _| 0.0,
                &|q, _| q[2] > past,
                &|_| 0.0,
            )
        };
        // 2 units of water
        let mut n = gap(4);
        assert!(n.jump_count() > 0);
        let (path, frames) = across(&mut n, 33.0).expect("a way over");
        assert!(frames < 80.0, "{frames}");
        assert!(
            path.windows(2).any(|w| n.jump_between(w[0], w[1])),
            "{path:?}"
        );
        // 8 units of it are too wide
        let mut n = gap(16);
        assert!(across(&mut n, 39.0).is_none());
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
