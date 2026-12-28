//! The way of what walks after the feet, from a local file of the stage's navigation data: a mesh of
//! the ground and a table of ways for each tide.
//!
//! A lesser Salmonid (Chum, Cohock, Smallfry) walks by the tide's table: the face it stands on and
//! the face its goal stands on give a prefix of at most [`TABLE_POINTS`] points (its first left out
//! where the second is straight on), walked to the last and then looked up again from there; within
//! [`NEAR_GOAL`] of the goal in XZ, or where the table has no usable prefix, a search over the mesh
//! takes over. The rest that walk go by that search alone. The search is our own: an A* over the
//! mesh's faces through their shared edges' midpoints, the off-mesh links one way, ground under the
//! tide's water counting [`FLOODED_COST`] times, and the way pulled straight through the edges.
//!
//! The file is derived from the game and never in a repository. Without it the bot goes by the grid
//! ([`stands::walker_way`](crate::stands::walker_way)).

use crate::geom::Hyp;
use crate::geom::{dist, flat};
use alloc::collections::BinaryHeap;
use alloc::sync::Arc;
use anyhow::{Context, Result, bail, ensure};
use core::cmp::Ordering;
use std::collections::HashMap;
use std::sync::OnceLock;

/// A table's prefix has at most this many points
pub const TABLE_POINTS: usize = 5;
/// Within this of the goal in XZ, and the goal at or above the water less [`NEAR_WATER`], the
/// walker goes by the search, not the table
pub const NEAR_GOAL: f32 = 15.0;
pub const NEAR_WATER: f32 = 1.0;
/// A face's length counts this many times while the tide's water covers it: so the search's ways
/// agree best with the tables'
pub const FLOODED_COST: f32 = 100.0;
/// The faces under water at low, mid and high tide, by their marks in the file: at low and mid
/// those below 6.2 high, at high those below 14.8
const FLOODED: [u32; 3] = [1 << 27, 1 << 27, 1 << 26];
/// A point is on a face within this much of it
pub const FACE_NEAR: f32 = 2.0;
/// How many table lookups one way may take before the search finishes it
const LOOKUPS: usize = 40;
/// An edge's marks in the file: a link off the mesh, and one closed
const EDGE_USER: u8 = 0x10;
const EDGE_BLOCKED: u8 = 0x20;
const NONE: u32 = u32::MAX;
/// How far off a wall a lesser's ways keep its middle, and how much further its ways' ends are put
const LESSER_RADIUS: f32 = 1.0;
const LESSER_CLEARS: f32 = 0.04;
/// The side of a cell of the faces' index, units
const CELL: f32 = 2.0;

/// The loaded file, one stage's
static LOADED: OnceLock<NavTable> = OnceLock::new();

/// Load the nav file once for the process; a later call changes nothing. Says what it holds
pub fn load(path: &std::path::Path) -> Result<String> {
    let bytes = std::fs::read(path).with_context(|| format!("reading {}", path.display()))?;
    let table = NavTable::parse(&bytes).with_context(|| format!("reading {}", path.display()))?;
    let said = format!(
        "{}: {} faces, {} links, tables for tides {:?}",
        table.stage,
        table.faces.len(),
        table.links(),
        table.tables.iter().map(|t| t.tides).collect::<Vec<_>>()
    );
    let mut table = table;
    table.exact = true;
    table.kept = true;
    let _ = LOADED.set(table);
    Ok(said)
}

/// The loaded file, whatever its stage (a measure's)
pub fn loaded_any_stage() -> Option<&'static NavTable> {
    LOADED.get()
}

/// The loaded file when it is of this stage, by `state::STAGES`
pub fn loaded(stage: u8) -> Option<&'static NavTable> {
    let t = LOADED.get()?;
    (gameplay_data::state::stages().get(usize::from(stage)) == Some(&t.stage.as_str())).then_some(t)
}

/// Whether a kind walks by the tables: Chum, Cohock and Smallfry
pub fn uses_table(kind: u8) -> bool {
    kind <= 2
}

/// Whether a kind walks the mesh, as its ways over the bot's kept jobs say
pub fn walks_the_mesh(kind: u8) -> bool {
    uses_table(kind)
        || matches!(
            kind,
            crate::world::KIND_STEELHEAD | crate::world::KIND_SCRAPPER
        )
}

/// What a way is found by
#[derive(Clone, Copy, Debug)]
pub struct Rules {
    /// Lesser Salmonids' tables, else the search alone
    pub table: bool,
    /// Faces under water at [`FLOODED_COST`]
    pub flooded: bool,
    /// The off-mesh links
    pub links: bool,
    /// A large enemy's: the faces closed to large ones are not entered from another
    pub large: bool,
    /// Where the goal cannot be reached, the way to the face the search found nearest it, to the
    /// middle of the edge it came in by
    pub partial: bool,
}

impl Rules {
    /// For a kind, none for one that does not walk the mesh
    pub fn of(kind: u8) -> Option<Self> {
        walks_the_mesh(kind).then_some(Rules {
            table: uses_table(kind),
            flooded: true,
            links: true,
            large: false,
            partial: false,
        })
    }
}

/// A walker's way to its goal
#[derive(Clone, Debug, Default)]
pub struct Way {
    /// The points it walks through, from its first after where it stands to the goal
    pub points: Vec<[f32; 3]>,
    /// The length of it all, units, from where it stands
    pub length: f32,
    /// Prefixes of the table taken
    pub lookups: u8,
}

#[derive(Clone, Copy, Debug)]
struct Face {
    first: u32,
    edges: u16,
    first_user: u32,
    users: u16,
    data: u32,
    /// Wound counterclockwise by [`cross`], so that leaving through an edge `a` to `b`, `b` is on the left
    ccw: bool,
}

#[derive(Clone, Copy, Debug)]
struct Edge {
    a: u32,
    b: u32,
    opposite_edge: u32,
    opposite_face: u32,
    flags: u8,
    cost: f32,
}

/// One tide's table as the file has it: a u32 the mesh's size, a u32 `n`, `n` face ids, `n * n`
/// scores, `n * n` counts, then each pair's points in pair order, 9 bytes a point: per axis two
/// bytes of magnitude and one of sign, `sign * m / 65535 * 256`
struct Table {
    /// Bit 0 low, 1 mid, 2 high
    tides: u8,
    raw: Vec<u8>,
    n: usize,
    /// Each face's first slot, [`u16::MAX`] for none
    slot: Vec<u16>,
    /// Each pair's first point, by pair, and one past the last
    start: Vec<u32>,
    points_at: usize,
}

impl Table {
    fn parse(tides: u8, raw: Vec<u8>, faces: usize) -> Result<Self> {
        ensure!(raw.len() >= 8, "a table too short");
        let n = u32::from_le_bytes(raw[4..8].try_into()?) as usize;
        let counts_at = 8 + 2 * n + 4 * n * n;
        let points_at = counts_at + n * n;
        ensure!(raw.len() >= points_at, "a table's counts cut off");
        let mut slot = vec![u16::MAX; faces];
        for i in 0..n {
            let face = u16::from_le_bytes([raw[8 + 2 * i], raw[9 + 2 * i]]) as usize;
            ensure!(
                face < faces,
                "a table's face {face} past the mesh's {faces}"
            );
            if slot[face] == u16::MAX {
                slot[face] = i as u16;
            }
        }
        let mut start = Vec::with_capacity(n * n + 1);
        let mut at = 0u32;
        for &c in &raw[counts_at..points_at] {
            start.push(at);
            at += u32::from(c);
        }
        start.push(at);
        ensure!(
            raw.len() == points_at + 9 * at as usize,
            "a table's points do not fill it"
        );
        Ok(Table {
            tides,
            raw,
            n,
            slot,
            start,
            points_at,
        })
    }

    /// The prefix from one face to another, none where either has no slot
    fn prefix(&self, from: u32, to: u32, out: &mut Vec<[f32; 3]>) -> bool {
        out.clear();
        let (Some(&a), Some(&b)) = (self.slot.get(from as usize), self.slot.get(to as usize))
        else {
            return false;
        };
        if a == u16::MAX || b == u16::MAX {
            return false;
        }
        let pair = usize::from(a) * self.n + usize::from(b);
        for k in self.start[pair]..self.start[pair + 1] {
            let at = self.points_at + 9 * k as usize;
            let mut p = [0.0f32; 3];
            for (axis, v) in p.iter_mut().enumerate() {
                let w = &self.raw[at + 3 * axis..at + 3 * axis + 3];
                let m = f32::from(u16::from_le_bytes([w[0], w[1]]));
                *v = m / 65535.0 * 256.0 * if w[2] == 1 { -1.0 } else { 1.0 };
            }
            out.push(p);
        }
        true
    }
}

/// A stage's navmesh and tables
pub struct NavTable {
    /// The stage's name, as `state::stages` has it
    pub stage: String,
    verts: Vec<[f32; 3]>,
    faces: Vec<Face>,
    edges: Vec<Edge>,
    /// The vertices on the mesh's border: an edge of theirs opens on no face
    border: Vec<bool>,
    /// Triangles of the faces, a fan each: the face and three vertices
    tris: Vec<(u32, [u32; 3])>,
    /// Each face's first triangle, and one past the last
    tri_start: Vec<u32>,
    /// The triangles by XZ cell, `cell_start` into `cell_tris`
    x0: f32,
    z0: f32,
    nx: usize,
    nz: usize,
    cell_start: Vec<u32>,
    cell_tris: Vec<u32>,
    /// The same index with the eight neighbouring cells included, for the chasers' point's closest point
    nearby: Vec<Vec<u32>>,
    /// Each triangle's box, its least corner and its greatest
    boxes: Vec<[[f32; 3]; 2]>,
    tables: Vec<Table>,
    /// Its kept searches go by their ends' own places too ([`ChainKey`])
    pub exact: bool,
    /// Its faces of places and its ways are kept by their inputs' bits on each thread ([`FACES`], [`WAYS`]): the loaded table's, the one
    /// table a process has, which nothing changes once it is loaded
    kept: bool,
    /// Each edge's way out of its face, worked out once ([`NavTable::exit_of`]), by the edge's index: none for an edge a search does not
    /// go out by
    exits: Vec<Option<Exit>>,
    /// Connected pieces with even one-way links taken both ways. A search cannot leave its piece.
    piece: Vec<usize>,
    /// All possible entries by increasing x, for ruling out a nearer partial goal
    entries: Vec<([f32; 3], u32)>,
}

/// Where a search goes out of a face by an edge ([`NavTable::ways_out`]): the face it leads to, the middle of the edge, where that face is
/// come into (the same, or a link's other end) and what the link adds to the way's cost (none for a shared edge)
#[derive(Clone, Copy, Debug, PartialEq)]
struct Exit {
    to: u32,
    at: [f32; 3],
    land: [f32; 3],
    hop: f32,
}

/// The cross product in XZ, positive when `v` is counterclockwise of `u`
fn cross(u: [f32; 3], v: [f32; 3]) -> f32 {
    u[0] * v[2] - u[2] * v[0]
}

fn sub(a: [f32; 3], b: [f32; 3]) -> [f32; 3] {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}

fn mid(a: [f32; 3], b: [f32; 3]) -> [f32; 3] {
    [
        (a[0] + b[0]) / 2.0,
        (a[1] + b[1]) / 2.0,
        (a[2] + b[2]) / 2.0,
    ]
}

/// The nearest point of a segment to a point, in 3D
fn nearest_on(a: [f32; 3], b: [f32; 3], p: [f32; 3]) -> [f32; 3] {
    let d = sub(b, a);
    let len = d[0] * d[0] + d[1] * d[1] + d[2] * d[2];
    let t = if len > 1e-9 {
        let o = sub(p, a);
        ((o[0] * d[0] + o[1] * d[1] + o[2] * d[2]) / len).clamp(0.0, 1.0)
    } else {
        0.0
    };
    [a[0] + d[0] * t, a[1] + d[1] * t, a[2] + d[2] * t]
}

/// What the feet stand on, as the chasers' point has it ([`NavTable::chase_point_law`])
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Support {
    /// In the air
    pub air: bool,
    /// A squid swimming up a wall
    pub wall: bool,
    /// The way out from that wall, flat, a unit; none known at [0, 0]
    pub out: [f32; 2],
    /// On a moving body (a Fish Stick's top)
    pub dynamic: bool,
}

impl Support {
    /// Whether the feet are still on a moving body as the chasers' point has it: standing on a
    /// Fish Stick's top they are, and in the air they stay as they were, until they stand elsewhere
    /// or swim up a wall
    pub fn on_body(was: bool, air: bool, wall: bool, on_top: bool) -> bool {
        if wall {
            false
        } else if air {
            was || on_top
        } else {
            on_top
        }
    }
}

/// How far over the face under them feet on a moving body stand when the chasers' point raises its point
/// and marks them, and by how much it raises it
const CHASE_HIGH: f32 = 3.0;
const CHASE_RAISED: f32 = 20.0;

/// The nearest point of a triangle to a point, in 3D: its projection where that is inside, else the nearest of its edges'
fn nearest_on_triangle(a: [f32; 3], b: [f32; 3], c: [f32; 3], p: [f32; 3]) -> [f32; 3] {
    let dot = |u: [f32; 3], v: [f32; 3]| u[0] * v[0] + u[1] * v[1] + u[2] * v[2];
    let (ab, ac, ap) = (sub(b, a), sub(c, a), sub(p, a));
    let (d00, d01, d11) = (dot(ab, ab), dot(ab, ac), dot(ac, ac));
    let (d20, d21) = (dot(ap, ab), dot(ap, ac));
    let den = d00 * d11 - d01 * d01;
    if den.abs() > 1e-12 {
        let v = (d11 * d20 - d01 * d21) / den;
        let w = (d00 * d21 - d01 * d20) / den;
        if v >= 0.0 && w >= 0.0 && v + w <= 1.0 {
            return [
                a[0] + ab[0] * v + ac[0] * w,
                a[1] + ab[1] * v + ac[1] * w,
                a[2] + ab[2] * v + ac[2] * w,
            ];
        }
    }
    [
        nearest_on(a, b, p),
        nearest_on(b, c, p),
        nearest_on(c, a, p),
    ]
    .into_iter()
    .min_by(|m, n| dist(*m, p).total_cmp(&dist(*n, p)))
    .unwrap_or(a)
}

/// How far over or under a point the pieces of the mesh [`NavTable::clear_at`] looks at are
const CLEAR_RANGE: f32 = 4.0;
/// What a point may be short of its clearance by
const CLEAR_EPS: f32 = 1e-3;

/// How near in height a face under or over a point is taken at once
const FACE_AT_ONCE: f32 = 0.3;

/// The A* search's open entry, lowest first
struct Open {
    score: f32,
    face: u32,
}

impl PartialEq for Open {
    fn eq(&self, o: &Self) -> bool {
        self.score == o.score
    }
}
impl Eq for Open {}
impl PartialOrd for Open {
    fn partial_cmp(&self, o: &Self) -> Option<Ordering> {
        Some(self.cmp(o))
    }
}
impl Ord for Open {
    fn cmp(&self, o: &Self) -> Ordering {
        o.score.total_cmp(&self.score)
    }
}

/// How a face was entered on the search's way: by a shared edge or a link, as an edge's index
#[derive(Clone, Copy, Debug)]
struct Came {
    face: u32,
    edge: u32,
}

impl Came {
    /// Not come into: the start's, and every face's before the search gets to it
    const NOWHERE: Came = Came {
        face: NONE,
        edge: NONE,
    };
}

/// A search's arrays by face, kept on the thread from one search to the next so that a search fills
/// in only the faces it gets to: a face's cost so far, the place it is come into at and how, each
/// this search's where the face's stamp is the search's own, and else what a fresh set has, the
/// most, nowhere and [`Came::NOWHERE`]
#[derive(Default)]
struct Search {
    stamp: Vec<u32>,
    now: u32,
    g: Vec<f32>,
    entry: Vec<[f32; 3]>,
    came: Vec<Came>,
    open: BinaryHeap<Open>,
}

impl Search {
    /// A new search over a mesh of `n` faces: every face not got to yet
    fn begin(&mut self, n: usize) {
        if self.stamp.len() < n {
            self.stamp.resize(n, 0);
            self.g.resize(n, f32::MAX);
            self.entry.resize(n, [0.0; 3]);
            self.came.resize(n, Came::NOWHERE);
        }
        self.now = self.now.wrapping_add(1);
        if self.now == 0 {
            // Once in four billion searches the stamps begin again, none of them left to be taken for this search's
            self.stamp.fill(0);
            self.now = 1;
        }
        self.open.clear();
    }

    /// A face's cost so far
    fn g(&self, face: usize) -> f32 {
        if self.stamp[face] == self.now {
            self.g[face]
        } else {
            f32::MAX
        }
    }

    /// Where a face was come into
    fn entry(&self, face: usize) -> [f32; 3] {
        if self.stamp[face] == self.now {
            self.entry[face]
        } else {
            [0.0; 3]
        }
    }

    /// How a face was come into
    fn came(&self, face: usize) -> Came {
        if self.stamp[face] == self.now {
            self.came[face]
        } else {
            Came::NOWHERE
        }
    }

    /// A face come into, at a cost, a place and by a way
    fn set(&mut self, face: usize, g: f32, entry: [f32; 3], came: Came) {
        self.stamp[face] = self.now;
        self.g[face] = g;
        self.entry[face] = entry;
        self.came[face] = came;
    }
}

std::thread_local! {
    /// This thread's search arrays ([`Search`])
    static SEARCHES: core::cell::RefCell<Search> = core::cell::RefCell::new(Search::default());
}

impl NavTable {
    /// The file `derive_navtable.py` writes
    pub fn parse(b: &[u8]) -> Result<Self> {
        let mut at = 0usize;
        let mut take = |n: usize| -> Result<&[u8]> {
            ensure!(at + n <= b.len(), "cut off at {at}");
            at += n;
            Ok(&b[at - n..at])
        };
        fn u32_of(s: &[u8], i: usize) -> u32 {
            u32::from_le_bytes(s[i..i + 4].try_into().unwrap())
        }
        fn f32_of(s: &[u8], i: usize) -> f32 {
            f32::from_le_bytes(s[i..i + 4].try_into().unwrap())
        }
        if take(4)? != b"GNAV" {
            bail!("not a nav file");
        }
        let version = u32_of(take(4)?, 0);
        ensure!(version == 1, "nav file version {version}");
        let name_len = usize::from(take(1)?[0]);
        let stage = String::from_utf8(take(name_len)?.to_vec())?;
        let n = u32_of(take(4)?, 0) as usize;
        let s = take(12 * n)?;
        let verts: Vec<[f32; 3]> = (0..n)
            .map(|i| {
                [
                    f32_of(s, 12 * i),
                    f32_of(s, 12 * i + 4),
                    f32_of(s, 12 * i + 8),
                ]
            })
            .collect();
        let n = u32_of(take(4)?, 0) as usize;
        let s = take(16 * n)?;
        let mut faces: Vec<Face> = (0..n)
            .map(|i| {
                let o = 16 * i;
                Face {
                    first: u32_of(s, o),
                    edges: u16::from_le_bytes([s[o + 4], s[o + 5]]),
                    users: u16::from_le_bytes([s[o + 6], s[o + 7]]),
                    first_user: u32_of(s, o + 8),
                    data: u32_of(s, o + 12),
                    ccw: true,
                }
            })
            .collect();
        let n = u32_of(take(4)?, 0) as usize;
        let s = take(24 * n)?;
        let edges: Vec<Edge> = (0..n)
            .map(|i| {
                let o = 24 * i;
                Edge {
                    a: u32_of(s, o),
                    b: u32_of(s, o + 4),
                    opposite_edge: u32_of(s, o + 8),
                    opposite_face: u32_of(s, o + 12),
                    flags: s[o + 16],
                    cost: f32_of(s, o + 20),
                }
            })
            .collect();
        for f in &faces {
            ensure!(
                (f.first + u32::from(f.edges)) as usize <= edges.len()
                    && (f.users == 0
                        || (f.first_user + u32::from(f.users)) as usize <= edges.len()),
                "a face's edges past the mesh's"
            );
        }
        for e in &edges {
            ensure!(
                (e.a as usize) < verts.len() && (e.b as usize) < verts.len(),
                "an edge's vertex past the mesh's"
            );
            ensure!(
                e.opposite_face == NONE || (e.opposite_face as usize) < faces.len(),
                "an edge's face past the mesh's"
            );
        }
        let tables_n = u32_of(take(4)?, 0) as usize;
        let mut tables = Vec::new();
        for _ in 0..tables_n {
            let h = take(8)?;
            let tides = h[0];
            let len = u32_of(h, 4) as usize;
            let raw = take(len)?.to_vec();
            tables.push(Table::parse(tides, raw, faces.len())?);
        }
        let mut t = NavTable {
            border: Vec::new(),
            stage,
            verts,
            faces: Vec::new(),
            edges,
            tris: Vec::new(),
            tri_start: Vec::new(),
            x0: 0.0,
            z0: 0.0,
            nx: 0,
            nz: 0,
            cell_start: Vec::new(),
            cell_tris: Vec::new(),
            nearby: Vec::new(),
            boxes: Vec::new(),
            tables,
            exact: false,
            kept: false,
            exits: Vec::new(),
            piece: Vec::new(),
            entries: Vec::new(),
        };
        for f in faces.iter_mut() {
            let ring: Vec<[f32; 3]> = (f.first..f.first + u32::from(f.edges))
                .map(|k| t.verts[t.edges[k as usize].a as usize])
                .collect();
            let area: f32 = (0..ring.len())
                .map(|i| cross(ring[i], ring[(i + 1) % ring.len()]))
                .sum();
            f.ccw = area > 0.0;
        }
        t.faces = faces;
        t.index();
        Ok(t)
    }

    /// The faces as fans of triangles, and those by XZ cell
    fn index(&mut self) {
        self.tris.clear();
        self.tri_start.clear();
        self.border = vec![false; self.verts.len()];
        for f in &self.faces {
            for k in f.first..f.first + u32::from(f.edges) {
                let e = self.edges[k as usize];
                // A step's edge is a wall to a walker, as no face is
                if e.opposite_face == NONE || e.flags & EDGE_BLOCKED != 0 {
                    self.border[e.a as usize] = true;
                    self.border[e.b as usize] = true;
                }
            }
        }
        for (i, f) in self.faces.iter().enumerate() {
            self.tri_start.push(self.tris.len() as u32);
            let v: Vec<u32> = (f.first..f.first + u32::from(f.edges))
                .map(|k| self.edges[k as usize].a)
                .collect();
            for k in 1..v.len().saturating_sub(1) {
                self.tris.push((i as u32, [v[0], v[k], v[k + 1]]));
            }
        }
        self.tri_start.push(self.tris.len() as u32);
        self.boxes = (self.tris.iter())
            .map(|(_, v)| {
                let [a, b, c] = v.map(|k| self.verts[k as usize]);
                [
                    core::array::from_fn(|i| a[i].min(b[i]).min(c[i])),
                    core::array::from_fn(|i| a[i].max(b[i]).max(c[i])),
                ]
            })
            .collect();
        let (mut lo, mut hi) = ([f32::MAX; 2], [f32::MIN; 2]);
        for v in &self.verts {
            lo = [lo[0].min(v[0]), lo[1].min(v[2])];
            hi = [hi[0].max(v[0]), hi[1].max(v[2])];
        }
        self.x0 = lo[0] - CELL;
        self.z0 = lo[1] - CELL;
        self.nx = ((hi[0] - self.x0) / CELL) as usize + 2;
        self.nz = ((hi[1] - self.z0) / CELL) as usize + 2;
        let mut lists = vec![Vec::new(); self.nx * self.nz];
        for (i, (_, v)) in self.tris.iter().enumerate() {
            let p = v.map(|k| self.verts[k as usize]);
            let (a, b) = self.cell_of([
                p.iter().map(|q| q[0]).fold(f32::MAX, f32::min) - FACE_NEAR,
                0.0,
                p.iter().map(|q| q[2]).fold(f32::MAX, f32::min) - FACE_NEAR,
            ]);
            let (c, d) = self.cell_of([
                p.iter().map(|q| q[0]).fold(f32::MIN, f32::max) + FACE_NEAR,
                0.0,
                p.iter().map(|q| q[2]).fold(f32::MIN, f32::max) + FACE_NEAR,
            ]);
            for x in a..=c {
                for z in b..=d {
                    lists[z * self.nx + x].push(i as u32);
                }
            }
        }
        // A triangle already extends FACE_NEAR into the cells around it. Keep just its first
        // visit in the nine cells, in the order nearest breaks ties by (row, column, triangle).
        let mut seen = vec![usize::MAX; self.tris.len()];
        self.nearby = vec![Vec::new(); lists.len()];
        for (cell, near) in self.nearby.iter_mut().enumerate() {
            let (cx, cz) = (cell % self.nx, cell / self.nx);
            for z in cz.saturating_sub(1)..=(cz + 1).min(self.nz - 1) {
                for x in cx.saturating_sub(1)..=(cx + 1).min(self.nx - 1) {
                    for &i in &lists[z * self.nx + x] {
                        if seen[i as usize] != cell {
                            seen[i as usize] = cell;
                            near.push(i);
                        }
                    }
                }
            }
        }
        self.cell_start = Vec::with_capacity(lists.len() + 1);
        self.cell_tris.clear();
        for l in &lists {
            self.cell_start.push(self.cell_tris.len() as u32);
            self.cell_tris.extend_from_slice(l);
        }
        self.cell_start.push(self.cell_tris.len() as u32);
        self.exits = (0..self.edges.len() as u32)
            .map(|k| self.exit_of(k))
            .collect();
        self.piece = self.pieces();
        self.entries = self
            .exits
            .iter()
            .flatten()
            .filter(|e| e.land[0].is_finite())
            .map(|e| (e.land, e.to))
            .collect();
        self.entries
            .sort_unstable_by(|a, b| a.0[0].total_cmp(&b.0[0]));
    }

    fn pieces(&self) -> Vec<usize> {
        let mut neighbours = vec![Vec::new(); self.faces.len()];
        for (i, f) in self.faces.iter().enumerate() {
            let edges = f.first..f.first + u32::from(f.edges);
            let links = f.first_user..f.first_user + u32::from(f.users);
            for k in edges.chain(links) {
                if let Some(exit) = self.exits[k as usize] {
                    let j = exit.to as usize;
                    neighbours[i].push(j);
                    neighbours[j].push(i);
                }
            }
        }
        let mut piece = vec![usize::MAX; self.faces.len()];
        let mut stack = Vec::new();
        for i in 0..piece.len() {
            if piece[i] == usize::MAX {
                piece[i] = i;
                stack.push(i);
                while let Some(j) = stack.pop() {
                    for &k in &neighbours[j] {
                        if piece[k] == usize::MAX {
                            piece[k] = i;
                            stack.push(k);
                        }
                    }
                }
            }
        }
        piece
    }

    /// An edge's way out of its face, as a search goes by it: none for one on no face, blocked, or a link with no other end
    fn exit_of(&self, k: u32) -> Option<Exit> {
        let e = self.edges[k as usize];
        if e.opposite_face == NONE || e.flags & EDGE_BLOCKED != 0 {
            return None;
        }
        let at = mid(self.verts[e.a as usize], self.verts[e.b as usize]);
        let (land, hop) = if e.flags & EDGE_USER != 0 {
            let back = self.edges.get(e.opposite_edge as usize)?;
            let land = mid(self.verts[back.a as usize], self.verts[back.b as usize]);
            let hop = dist(at, land);
            (
                land,
                if e.cost.is_finite() {
                    e.cost.max(hop)
                } else {
                    hop
                },
            )
        } else {
            (at, 0.0)
        };
        Some(Exit {
            to: e.opposite_face,
            at,
            land,
            hop,
        })
    }

    fn cell_of(&self, p: [f32; 3]) -> (usize, usize) {
        let x = ((p[0] - self.x0) / CELL).max(0.0) as usize;
        let z = ((p[2] - self.z0) / CELL).max(0.0) as usize;
        (x.min(self.nx - 1), z.min(self.nz - 1))
    }

    /// The mesh's Steps, each way they go: the middle of a ledge's edge on one face and of the edge
    /// it leads to on the other
    pub fn steps(&self) -> Vec<([f32; 3], [f32; 3])> {
        let mut out = Vec::new();
        for f in &self.faces {
            for k in f.first_user..f.first_user + u32::from(f.users) {
                let Some(e) = self.edges.get(k as usize) else {
                    continue;
                };
                if e.flags & EDGE_USER == 0 || e.opposite_face == NONE {
                    continue;
                }
                let Some(back) = self.edges.get(e.opposite_edge as usize) else {
                    continue;
                };
                out.push((
                    mid(self.verts[e.a as usize], self.verts[e.b as usize]),
                    mid(self.verts[back.a as usize], self.verts[back.b as usize]),
                ));
            }
        }
        out
    }

    fn links(&self) -> usize {
        self.edges
            .iter()
            .filter(|e| e.flags & EDGE_USER != 0 && e.flags & EDGE_BLOCKED == 0)
            .count()
    }

    /// The face a point is on, with its nearest point of it: the face under or over it in XZ nearest in height, else the nearest
    /// edge in 3D, within [`FACE_NEAR`]
    pub fn face_at(&self, p: [f32; 3]) -> Option<(u32, [f32; 3])> {
        self.point_at(p, &FACES, Self::face_worked)
    }

    /// A place on the loaded mesh, kept by all three coordinates. Each kind of question has its own slots.
    fn point_at(
        &self,
        p: [f32; 3],
        slots: &'static std::thread::LocalKey<core::cell::RefCell<Vec<FaceSlot>>>,
        work: impl FnOnce(&Self, [f32; 3]) -> Option<(u32, [f32; 3])>,
    ) -> Option<(u32, [f32; 3])> {
        if !p.iter().all(|v| v.is_finite()) {
            return None;
        }
        if !self.kept {
            return work(self, p);
        }
        let key = p.map(f32::to_bits);
        let slot = FaceSlot::of(key);
        if let Some(found) = slots.with(|f| {
            f.borrow()
                .get(slot)
                .filter(|s| s.key == key)
                .map(|s| s.found)
        }) {
            return found;
        }
        let found = work(self, p);
        slots.with(|f| {
            let mut f = f.borrow_mut();
            if f.is_empty() {
                f.resize(FACES_KEPT, FaceSlot::EMPTY);
            }
            f[slot] = FaceSlot { key, found };
        });
        found
    }

    /// [`NavTable::face_at`] worked out
    fn face_worked(&self, p: [f32; 3]) -> Option<(u32, [f32; 3])> {
        self.face_below(p, f32::INFINITY)
    }

    /// Like face_at, excluding projections above the walker's step.
    /// Halfway down a drop the upper rim can still be closer in XYZ.
    pub(crate) fn face_below(&self, p: [f32; 3], ceiling: f32) -> Option<(u32, [f32; 3])> {
        let (x, z) = self.cell_of(p);
        let cell = z * self.nx + x;
        let mut best: Option<(f32, u32, [f32; 3])> = None;
        let tris =
            &self.cell_tris[self.cell_start[cell] as usize..self.cell_start[cell + 1] as usize];
        // Right over or under one, near in height: that one, with no nearest places worked out (a nearer one could only be beside it)
        for &i in tris {
            let (face, v) = self.tris[i as usize];
            let [a, b, c] = v.map(|k| self.verts[k as usize]);
            let (ab, ac, ap) = (sub(b, a), sub(c, a), sub(p, a));
            let det = cross(ab, ac);
            if det.abs() <= 1e-9 {
                continue;
            }
            let u = cross(ap, ac) / det;
            let w = cross(ab, ap) / det;
            if u >= 0.0 && w >= 0.0 && u + w <= 1.0 {
                let y = a[1] + u * ab[1] + w * ac[1];
                let d = (y - p[1]).abs();
                if y <= ceiling && d <= FACE_AT_ONCE && best.is_none_or(|b| d < b.0) {
                    best = Some((d, face, [p[0], y, p[2]]));
                }
            }
        }
        if let Some((_, f, q)) = best {
            return Some((f, q));
        }
        for &i in tris {
            let (face, v) = self.tris[i as usize];
            let [a, b, c] = v.map(|k| self.verts[k as usize]);
            let (ab, ac, ap) = (sub(b, a), sub(c, a), sub(p, a));
            let det = cross(ab, ac);
            let q = if det.abs() > 1e-9 {
                let u = cross(ap, ac) / det;
                let w = cross(ab, ap) / det;
                if u >= 0.0 && w >= 0.0 && u + w <= 1.0 {
                    Some([p[0], a[1] + u * ab[1] + w * ac[1], p[2]])
                } else {
                    None
                }
            } else {
                None
            };
            let q = q.unwrap_or_else(|| {
                [
                    nearest_on(a, b, p),
                    nearest_on(b, c, p),
                    nearest_on(c, a, p),
                ]
                .into_iter()
                .min_by(|m, n| dist(*m, p).total_cmp(&dist(*n, p)))
                .unwrap()
            });
            let d = dist(q, p);
            if q[1] <= ceiling && d <= FACE_NEAR && best.is_none_or(|b| d < b.0) {
                best = Some((d, face, q));
            }
        }
        best.map(|(_, f, q)| (f, q))
    }

    /// The nearest point of the mesh to a point in 3D, and its face, among the triangles of the index's cells within one cell of the
    /// point's (so within [`CELL`] at least): what the chasers' point takes for the feet ([`NavTable::chase_point_law`])
    pub fn nearest(&self, p: [f32; 3]) -> Option<(u32, [f32; 3])> {
        self.point_at(p, &NEAREST, Self::nearest_worked)
    }

    fn nearest_worked(&self, p: [f32; 3]) -> Option<(u32, [f32; 3])> {
        let (cx, cz) = self.cell_of(p);
        let mut best: Option<(f32, u32, [f32; 3])> = None;
        // The square of the farthest a box may be to have a nearer point in it, by more than the rounding
        let mut within = f32::INFINITY;
        for &i in &self.nearby[cz * self.nx + cx] {
            let [lo, hi] = self.boxes[i as usize];
            let off: [f32; 3] = core::array::from_fn(|i| (lo[i] - p[i]).max(p[i] - hi[i]).max(0.0));
            if off[0] * off[0] + off[1] * off[1] + off[2] * off[2] > within {
                continue;
            }
            let (face, v) = self.tris[i as usize];
            let [a, b, c] = v.map(|k| self.verts[k as usize]);
            let q = nearest_on_triangle(a, b, c, p);
            let d = dist(q, p);
            if best.is_none_or(|b| d < b.0) {
                within = (d + 1e-3) * (d + 1e-3);
                best = Some((d, face, q));
            }
        }
        best.map(|(_, f, q)| (f, q))
    }

    /// Every face over or under a point in XZ, with its place there, the highest first
    pub fn faces_over(&self, p: [f32; 3]) -> Vec<(u32, [f32; 3])> {
        let mut out = Vec::new();
        self.visit_faces(p, |face, y| out.push((face, [p[0], y, p[2]])));
        out.sort_by(|a, b| b.1[1].total_cmp(&a.1[1]));
        out
    }

    fn visit_faces(&self, p: [f32; 3], mut visit: impl FnMut(u32, f32)) {
        if !p.iter().all(|v| v.is_finite()) {
            return;
        }
        let (x, z) = self.cell_of(p);
        let cell = z * self.nx + x;
        for &i in
            &self.cell_tris[self.cell_start[cell] as usize..self.cell_start[cell + 1] as usize]
        {
            let (face, v) = self.tris[i as usize];
            let [a, b, c] = v.map(|k| self.verts[k as usize]);
            let (ab, ac, ap) = (sub(b, a), sub(c, a), sub(p, a));
            let det = cross(ab, ac);
            if det.abs() <= 1e-9 {
                continue;
            }
            let u = cross(ap, ac) / det;
            let w = cross(ab, ap) / det;
            if u >= 0.0 && w >= 0.0 && u + w <= 1.0 {
                visit(face, a[1] + u * ab[1] + w * ac[1]);
            }
        }
    }

    /// Whether there is any face in the column, and its highest floor in range.
    /// A walker treats a column with only higher floors as a wall.
    pub(crate) fn floor_between(&self, p: [f32; 3], low: f32, high: f32) -> (bool, Option<f32>) {
        let mut any = false;
        let mut best = None;
        self.visit_faces(p, |_, y| {
            any = true;
            if y <= high && y >= low && best.is_none_or(|h| y.total_cmp(&h).is_gt()) {
                best = Some(y);
            }
        });
        (any, best)
    }

    fn chase_floor(&self, feet: [f32; 3]) -> Option<[f32; 3]> {
        self.floor_between(feet, feet[1] - 20.0, feet[1] + 0.5)
            .1
            .map(|y| [feet[0], y, feet[2]])
    }

    /// The point of the mesh nearest one that is `r` off its border, in XZ, and the face it is on:
    /// where a search of a character of that radius begins and ends
    ///
    /// Worked out at the nearest point of a grid of [`CLEAR_GRID`] and kept, as a decision's looks
    /// ask for the same places over and over
    pub fn clear_at(&self, p: [f32; 3], r: f32) -> Option<(u32, [f32; 3])> {
        if !p.iter().all(|v| v.is_finite()) {
            return None;
        }
        let k = p.map(|v| (v / CLEAR_GRID).round() as i32);
        let key = (k, r.to_bits());
        if let Some(found) = CLEARS.with(|c| c.borrow().get(&key).copied()) {
            return found;
        }
        let found = CLEAR_WORK.with(|work| {
            self.clear_worked(k.map(|v| v as f32 * CLEAR_GRID), r, &mut work.borrow_mut())
        });
        CLEARS.with(|c| {
            let mut c = c.borrow_mut();
            if c.len() >= CHAINS_KEPT {
                c.clear();
            }
            c.insert(key, found);
        });
        found
    }

    fn clear_worked(&self, p: [f32; 3], r: f32, work: &mut ClearWork) -> Option<(u32, [f32; 3])> {
        let mut h = 2.0 * r;
        for last in [false, false, true] {
            // Each of the pieces of the mesh in the box on its own, the nearest in XYZ of what they give
            work.seen.clear();
            let mut best: Option<(f32, u32, [f32; 3])> = None;
            let (x, z) = self.cell_of(p);
            let cell = z * self.nx + x;
            for &i in
                &self.cell_tris[self.cell_start[cell] as usize..self.cell_start[cell + 1] as usize]
            {
                let (f, v) = self.tris[i as usize];
                if work.seen.contains(&f)
                    || v.iter()
                        .map(|k| (self.verts[*k as usize][1] - p[1]).abs())
                        .fold(f32::MAX, f32::min)
                        > CLEAR_RANGE
                {
                    continue;
                }
                if let Some((f, q)) = self.clear_within(f, p, r, h, work) {
                    let d = dist(q, p);
                    if best.is_none_or(|b| d < b.0) {
                        best = Some((d, f, q));
                    }
                }
            }
            if let Some((d, f, q)) = best
                && (last || d < h)
            {
                return Some((f, q));
            }
            h += h;
        }
        self.face_at(p)
    }

    /// [`NavTable::clear_at`] among the faces joined to one within `h` of a point in XZ
    fn clear_within(
        &self,
        f0: u32,
        p: [f32; 3],
        r: f32,
        h: f32,
        work: &mut ClearWork,
    ) -> Option<(u32, [f32; 3])> {
        let x = [p[0], p[2]];
        let of = |v: u32| {
            let q = self.verts[v as usize];
            [q[0], q[2]]
        };
        let off = |a: [f32; 2], b: [f32; 2], q: [f32; 2]| -> ([f32; 2], f32) {
            let d = [b[0] - a[0], b[1] - a[1]];
            let n = (d[0] * d[0] + d[1] * d[1]).max(1e-12);
            let t = (((q[0] - a[0]) * d[0] + (q[1] - a[1]) * d[1]) / n).clamp(0.0, 1.0);
            let on = [a[0] + d[0] * t, a[1] + d[1] * t];
            (on, (on[0] - q[0]).hyp(on[1] - q[1]))
        };
        let ClearWork {
            seen,
            faces,
            border,
            lines,
            rounds,
        } = work;
        faces.clear();
        faces.push(f0);
        border.clear();
        let mut i = 0;
        while i < faces.len() {
            let f = self.faces[faces[i] as usize];
            i += 1;
            for k in f.first..f.first + u32::from(f.edges) {
                let e = self.edges[k as usize];
                let (a, b) = (of(e.a), of(e.b));
                if off(a, b, x).1 > h + r {
                    continue;
                }
                if e.opposite_face == NONE || e.flags & EDGE_BLOCKED != 0 {
                    border.push((a, b));
                } else if !faces.contains(&e.opposite_face) {
                    faces.push(e.opposite_face);
                }
            }
        }
        seen.extend_from_slice(faces);
        let good = |q: [f32; 2]| -> Option<u32> {
            if border.iter().any(|(a, b)| off(*a, *b, q).1 < r - CLEAR_EPS) {
                return None;
            }
            faces
                .iter()
                .copied()
                .find(|f| self.inside(*f, [q[0], 0.0, q[1]]))
        };
        let mut best: Option<(f32, u32, [f32; 2])> = None;
        let mut take = |q: [f32; 2]| {
            let d = (q[0] - x[0]).hyp(q[1] - x[1]);
            if best.is_none_or(|b| d < b.0)
                && let Some(f) = good(q)
            {
                best = Some((d, f, q));
            }
        };
        // Where it is clear itself, that is the one
        if let Some(f) = good(x) {
            return Some((f, [x[0], self.height(f, x)?, x[1]]));
        } else {
            // The border moved in: its edges both ways, the side that is in the mesh is the good one, and the rounds about its corners
            lines.clear();
            lines.reserve(2 * border.len());
            rounds.clear();
            for (a, b) in border.iter() {
                let n = unit([a[1] - b[1], b[0] - a[0]]);
                for side in [r, -r] {
                    lines.push((
                        [a[0] + n[0] * side, a[1] + n[1] * side],
                        [b[0] + n[0] * side, b[1] + n[1] * side],
                    ));
                }
                for c in [*a, *b] {
                    if !rounds.iter().any(|o| (o[0] - c[0]).hyp(o[1] - c[1]) < 1e-4) {
                        rounds.push(c);
                    }
                }
            }
            for (a, b) in lines.iter() {
                take(off(*a, *b, x).0);
            }
            for c in rounds.iter() {
                let d = unit([x[0] - c[0], x[1] - c[1]]);
                take([c[0] + d[0] * r, c[1] + d[1] * r]);
            }
            for (i, (a, b)) in lines.iter().enumerate() {
                let d = [b[0] - a[0], b[1] - a[1]];
                for (c, e) in &lines[i + 1..] {
                    let g = [e[0] - c[0], e[1] - c[1]];
                    let det = d[0] * g[1] - d[1] * g[0];
                    if det.abs() < 1e-9 {
                        continue;
                    }
                    let t = ((c[0] - a[0]) * g[1] - (c[1] - a[1]) * g[0]) / det;
                    let u = ((c[0] - a[0]) * d[1] - (c[1] - a[1]) * d[0]) / det;
                    if (0.0..=1.0).contains(&t) && (0.0..=1.0).contains(&u) {
                        take([a[0] + d[0] * t, a[1] + d[1] * t]);
                    }
                }
                for c in rounds.iter() {
                    // The line through a round
                    let len = d[0].hyp(d[1]).max(1e-9);
                    let t0 = ((c[0] - a[0]) * d[0] + (c[1] - a[1]) * d[1]) / len;
                    let m = [a[0] + d[0] / len * t0, a[1] + d[1] / len * t0];
                    let o = (m[0] - c[0]).hyp(m[1] - c[1]);
                    if o < r {
                        let s = (r * r - o * o).sqrt();
                        for t in [t0 - s, t0 + s] {
                            if (0.0..=len).contains(&t) {
                                take([a[0] + d[0] / len * t, a[1] + d[1] / len * t]);
                            }
                        }
                    }
                }
            }
            for (i, a) in rounds.iter().enumerate() {
                for b in &rounds[i + 1..] {
                    let d = [b[0] - a[0], b[1] - a[1]];
                    let len = d[0].hyp(d[1]);
                    if len > 2.0 * r || len < 1e-4 {
                        continue;
                    }
                    let s = (r * r - len * len / 4.0).max(0.0).sqrt();
                    let m = [a[0] + d[0] / 2.0, a[1] + d[1] / 2.0];
                    let n = [-d[1] / len, d[0] / len];
                    take([m[0] + n[0] * s, m[1] + n[1] * s]);
                    take([m[0] - n[0] * s, m[1] - n[1] * s]);
                }
            }
        }
        let (_, f, q) = best?;
        let y = self.height(f, q)?;
        Some((f, [q[0], y, q[1]]))
    }

    /// A face's height at a point in XZ on it, or by its nearest triangle's plane
    fn height(&self, face: u32, q: [f32; 2]) -> Option<f32> {
        let (a, b) = (
            self.tri_start[face as usize] as usize,
            self.tri_start[face as usize + 1] as usize,
        );
        self.tris[a..b]
            .iter()
            .filter_map(|(_, v)| {
                let [a, b, c] = v.map(|k| self.verts[k as usize]);
                let (ab, ac, ap) = (sub(b, a), sub(c, a), sub([q[0], 0.0, q[1]], a));
                let det = cross(ab, ac);
                (det.abs() > 1e-9).then(|| {
                    let u = cross(ap, ac) / det;
                    let w = cross(ab, ap) / det;
                    let out = (-u).max(-w).max(u + w - 1.0).max(0.0);
                    (out, a[1] + u * ab[1] + w * ac[1])
                })
            })
            .min_by(|a, b| a.0.total_cmp(&b.0))
            .map(|x| x.1)
    }

    /// The point the chasers go for, a tick on, from what it was
    pub fn chase_point(&self, old: Option<[f32; 3]>, feet: [f32; 3]) -> Option<[f32; 3]> {
        let hit = self.chase_floor(feet);
        match (hit, old) {
            (Some(h), Some(o)) if o[1] - h[1] > 0.4 && o[1] - feet[1] < 0.05 => Some(o),
            (Some(h), _) => Some(h),
            (None, o) => o,
        }
    }

    /// The point the chasers go for, a tick on by its branches as the feet stand
    /// ([`Support`]), and whether it marks the player as one standing high on a moving body
    /// - on a moving body's top: the first face of the mesh down from half a unit over the feet, to
    ///   20 under them; more than 3 under them, that face 20 higher and marked; none, the old
    ///   stays, marked;
    /// - on the ground otherwise: the mesh's nearest point with the feet's own height; none, the old stays;
    /// - in the air: that first face down, with nothing kept back; none, the old stays;
    /// - swimming up a wall: [`NavTable::chase_point`]
    pub fn chase_point_law(
        &self,
        old: Option<[f32; 3]>,
        feet: [f32; 3],
        on: Support,
    ) -> (Option<[f32; 3]>, bool) {
        if on.wall && on.out != [0.0, 0.0] {
            return (self.chase_off_wall(old, feet, on.out), false);
        }
        let hit = || self.chase_floor(feet);
        if on.dynamic && !on.wall {
            return match hit() {
                Some(h) if feet[1] - h[1] > CHASE_HIGH => {
                    (Some([h[0], h[1] + CHASE_RAISED, h[2]]), true)
                }
                Some(h) => (Some(h), false),
                // No face down: the old stays, marked too
                None => (old, true),
            };
        }
        if on.air {
            return (hit().or(old), false);
        }
        if !on.wall {
            return (
                self.nearest(feet)
                    .map(|(_, q)| [q[0], feet[1], q[2]])
                    .or(old),
                false,
            );
        }
        (self.chase_point(old, feet), false)
    }

    /// [`NavTable::chase_point`] for feet swimming up a wall: the ray goes down a little out
    /// from it, and with no face there farther out
    fn chase_off_wall(
        &self,
        old: Option<[f32; 3]>,
        feet: [f32; 3],
        out: [f32; 2],
    ) -> Option<[f32; 3]> {
        const WALL_OUT: f32 = 0.2;
        const WALL_RETRY: f32 = 1.5;
        let at = |by: f32| [feet[0] + out[0] * by, feet[1], feet[2] + out[1] * by];
        let near = at(WALL_OUT);
        if self.chase_point(None, near).is_some() {
            self.chase_point(old, near)
        } else {
            self.chase_point(old, at(WALL_OUT + WALL_RETRY))
        }
    }

    /// The point of the lessers' destination: [`NavTable::chase_point_law`], but
    /// feet in the air off any moving body go by what is under them, the last point held a while
    /// ([`NavTable::chase_point`]: the old point kept while the face down is over 0.4 under it and the
    /// feet no more than 0.05 under it)
    pub fn chase_point_held(
        &self,
        old: Option<[f32; 3]>,
        feet: [f32; 3],
        on: Support,
    ) -> (Option<[f32; 3]>, bool) {
        if on.air && !on.dynamic && !on.wall {
            return (self.chase_point(old, feet), false);
        }
        self.chase_point_law(old, feet, on)
    }

    /// Whether a point is inside a face, in XZ
    fn inside(&self, face: u32, p: [f32; 3]) -> bool {
        let (a, b) = (
            self.tri_start[face as usize] as usize,
            self.tri_start[face as usize + 1] as usize,
        );
        self.tris[a..b].iter().any(|(_, v)| {
            let [a, b, c] = v.map(|k| self.verts[k as usize]);
            let (ab, ac, ap) = (sub(b, a), sub(c, a), sub(p, a));
            let det = cross(ab, ac);
            if det.abs() <= 1e-9 {
                return false;
            }
            let u = cross(ap, ac) / det;
            let w = cross(ab, ap) / det;
            u >= -1e-4 && w >= -1e-4 && u + w <= 1.0 + 1e-4
        })
    }

    /// Whether a straight line in XZ from a point on a face to a point stays on the mesh, from face to face through their shared
    /// edges: a ray cast over the mesh
    pub fn straight(&self, face: u32, from: [f32; 3], to: [f32; 3]) -> bool {
        let d = sub(to, from);
        let mut face = face;
        let mut came = NONE;
        for _ in 0..self.faces.len() {
            if self.inside(face, to) {
                return true;
            }
            let f = self.faces[face as usize];
            let mut next = None;
            for k in f.first..f.first + u32::from(f.edges) {
                if k == came {
                    continue;
                }
                let e = self.edges[k as usize];
                let (a, b) = (self.verts[e.a as usize], self.verts[e.b as usize]);
                // The line crosses the edge where both sides of each straddle the other
                let (sa, sb) = (cross(d, sub(a, from)), cross(d, sub(b, from)));
                let (e_d, ef, et) = (sub(b, a), sub(from, a), sub(to, a));
                if sa * sb <= 0.0 && cross(e_d, ef) * cross(e_d, et) <= 0.0 {
                    next = Some(e);
                    break;
                }
            }
            let Some(e) = next else { return false };
            if e.opposite_face == NONE || e.flags & EDGE_BLOCKED != 0 {
                return false;
            }
            face = e.opposite_face;
            came = e.opposite_edge;
        }
        false
    }

    /// The table of a tide, 0 low, 1 mid, 2 high
    fn table(&self, tide: u8) -> Option<&Table> {
        self.tables
            .iter()
            .find(|t| t.tides & (1 << tide.min(7)) != 0)
    }

    /// A walker's way from where it stands to its goal at a tide, the table's prefixes while far,
    /// the search near and where the table has none. None where either end is off the mesh or the
    /// search finds no way
    pub fn way(&self, from: [f32; 3], to: [f32; 3], tide: u8, rules: Rules) -> Option<Way> {
        self.way_to(from, to, tide, rules, true)
    }

    /// A lesser's way by its tables alone, to where the search would finish it, and straight on
    /// from there: for one that will be near enough for the search by then. None where the tables
    /// have nothing for it
    pub fn way_by_table(
        &self,
        from: [f32; 3],
        to: [f32; 3],
        tide: u8,
        rules: Rules,
    ) -> Option<Way> {
        self.way_to(from, to, tide, rules, false)
    }

    /// The active prefix alone. The next one is looked up from the face it stands on when it
    /// reaches the last point, which can be two units short of it.
    pub(crate) fn lesser_prefix(&self, at: [f32; 3], goal: u32, tide: u8) -> Option<Vec<[f32; 3]>> {
        let (face, _) = self.face_at(at)?;
        let mut points = Vec::with_capacity(TABLE_POINTS);
        if !self.table(tide)?.prefix(face, goal, &mut points) || points.is_empty() {
            return None;
        }
        if points.len() > 1 {
            let length: f32 = points.windows(2).map(|w| dist(w[0], w[1])).sum();
            if length < 2.0 * (points.len() - 1) as f32 {
                return None;
            }
        }
        Some(points)
    }

    fn way_to(
        &self,
        from: [f32; 3],
        to: [f32; 3],
        tide: u8,
        rules: Rules,
        finish: bool,
    ) -> Option<Way> {
        if !self.kept {
            return self.way_worked(from, to, tide, rules, finish);
        }
        let key = WayKey {
            ends: [from.map(f32::to_bits), to.map(f32::to_bits)],
            tide,
            rules: u8::from(rules.table)
                | u8::from(rules.flooded) << 1
                | u8::from(rules.links) << 2
                | u8::from(rules.large) << 4
                | u8::from(rules.partial) << 5,
            finish,
        };
        if let Some(found) = WAYS.with(|w| w.borrow().get(&key).cloned()) {
            return found;
        }
        let found = self.way_worked(from, to, tide, rules, finish);
        WAYS.with(|w| {
            let mut w = w.borrow_mut();
            if w.len() >= WAYS_KEPT {
                w.clear();
            }
            w.insert(key, found.clone());
        });
        found
    }

    /// [`NavTable::way_to`] worked out
    fn way_worked(
        &self,
        from: [f32; 3],
        to: [f32; 3],
        tide: u8,
        rules: Rules,
        finish: bool,
    ) -> Option<Way> {
        let (goal_face, goal) = self.face_at(to)?;
        let water = crate::job::water_line(tide);
        let mut way = Way::default();
        let mut at = from;
        let mut prefix = Vec::with_capacity(TABLE_POINTS);
        let table = rules.table.then(|| self.table(tide)).flatten();
        if let Some(table) = table {
            for _ in 0..LOOKUPS {
                if flat(at, to) <= NEAR_GOAL && to[1] >= water - NEAR_WATER {
                    break;
                }
                let (face, _) = self.face_at(at)?;
                // The same face: the goal itself
                if face == goal_face {
                    way.length += dist(at, to);
                    way.points.push(to);
                    return Some(way);
                }
                if !table.prefix(face, goal_face, &mut prefix) || prefix.is_empty() {
                    break;
                }
                // A prefix shorter than twice its segments is not taken
                let segments = prefix.len() - 1;
                let along: f32 = prefix.windows(2).map(|w| dist(w[0], w[1])).sum();
                if segments > 0 && along < 2.0 * segments as f32 {
                    break;
                }
                let end = *prefix.last().unwrap();
                // A prefix that brings the walker nowhere is the search's to finish
                if dist(end, at) < 0.5 {
                    break;
                }
                // Where the second point is straight on from where it stands, the first is not gone
                // to
                let skip = prefix.len() >= 2 && self.straight(face, at, prefix[1]);
                for &p in &prefix[usize::from(skip)..] {
                    way.length += dist(at, p);
                    way.points.push(p);
                    at = p;
                }
                way.lookups += 1;
            }
        }
        if !finish && way.lookups == 0 {
            return None;
        }
        if !finish {
            way.length += dist(at, to);
            way.points.push(to);
            return Some(way);
        }
        let (start_face, start) = self.face_at(at)?;
        let before = way.points.len();
        let searched = self.search(
            start_face,
            start,
            goal_face,
            goal,
            tide,
            rules,
            &mut way.points,
        )?;
        way.length += dist(at, start) + searched;
        if way.points.len() == before {
            way.points.push(goal);
        }
        Some(way)
    }

    /// The points of a lesser's cached route at a tide, by the faces it was looked up from and to ([`gameplay_data::state::Entity::route_faces`]);
    /// none where the table has none
    pub fn route(&self, tide: u8, faces: [i32; 2]) -> Vec<[f32; 3]> {
        let mut out = Vec::new();
        if let (Ok(a), Ok(b), Some(t)) = (
            u32::try_from(faces[0]),
            u32::try_from(faces[1]),
            self.table(tide),
        ) {
            t.prefix(a, b, &mut out);
        }
        out
    }

    /// A face's cost for each unit along it at a tide
    fn face_cost(&self, face: u32, tide: u8, rules: Rules) -> f32 {
        let flooded = FLOODED[usize::from(tide.min(2))];
        if rules.flooded && self.faces[face as usize].data & flooded != 0 {
            FLOODED_COST
        } else {
            1.0
        }
    }

    /// The search over the mesh, from a point on a face to a point on a face: its corners after the start, the goal last, pushed to
    /// `out`, and the length of it all, units. A* by the faces' entry points, the edges' midpoints, then the funnel through them
    #[allow(clippy::too_many_arguments)]
    fn search(
        &self,
        from_face: u32,
        from: [f32; 3],
        to_face: u32,
        to: [f32; 3],
        tide: u8,
        rules: Rules,
        out: &mut Vec<[f32; 3]>,
    ) -> Option<f32> {
        let (chain, to) = self.chain(from_face, from, to_face, to, tide, rules)?;
        Some(self.pulled(from_face, from, &chain, to, out))
    }

    /// The funnel pulled through a search's edges from a place on a face to a place: its corners after the start, the end last, pushed to
    /// `out`, and the length of it all, units; at a link from the middle of its edge to the middle of the one it leads to
    fn pulled(
        &self,
        from_face: u32,
        from: [f32; 3],
        chain: &[u32],
        to: [f32; 3],
        out: &mut Vec<[f32; 3]>,
    ) -> f32 {
        let first = out.len();
        let mut start = from;
        let mut portals: Vec<([f32; 3], [f32; 3])> = Vec::new();
        let mut face = from_face;
        for &k in chain {
            let e = self.edges[k as usize];
            let (a, b) = (self.verts[e.a as usize], self.verts[e.b as usize]);
            if e.flags & EDGE_USER != 0 {
                let at = mid(a, b);
                portals.push((at, at));
                funnel(start, &portals, out);
                let back = self.edges[e.opposite_edge as usize];
                start = mid(self.verts[back.a as usize], self.verts[back.b as usize]);
                out.push(start);
                portals.clear();
            } else if self.faces[face as usize].ccw {
                portals.push((b, a));
            } else {
                portals.push((a, b));
            }
            face = e.opposite_face;
        }
        portals.push((to, to));
        funnel(start, &portals, out);
        let mut length = 0.0;
        let mut last = from;
        for &p in &out[first..] {
            length += dist(last, p);
            last = p;
        }
        length
    }

    /// Each way a search goes out of a face by: the edge's index, the face it leads to, the middle
    /// of the edge, where the face it leads to is come into (the same, or a link's other end) and
    /// what the link adds to the way's cost (none for a shared edge)
    fn ways_out(
        &self,
        face: u32,
        rules: Rules,
        mut each: impl FnMut(u32, usize, [f32; 3], [f32; 3], f32),
    ) {
        let material = |data: u32| if (data >> 27) < 3 { data >> 26 } else { 0 };
        let f = self.faces[face as usize];
        let users = if rules.links {
            f.first_user..f.first_user + u32::from(f.users)
        } else {
            0..0
        };
        // The exits as worked out once, unless the mesh has edges they were not worked out for (a test's, changed after it was made)
        let kept = self.exits.len() == self.edges.len();
        for k in (f.first..f.first + u32::from(f.edges)).chain(users) {
            let exit = if kept {
                self.exits[k as usize]
            } else {
                self.exit_of(k)
            };
            let Some(Exit { to, at, land, hop }) = exit else {
                continue;
            };
            let o = to as usize;
            if rules.large && material(self.faces[o].data) == 5 && material(f.data) != 5 {
                continue;
            }
            each(k, o, at, land, hop);
        }
    }

    /// The edges the search goes out of its faces by, from its start's to its end's, and where it ends: the goal, or where it cannot be
    /// reached the middle of the edge the face nearest it was come in by
    fn chain(
        &self,
        from_face: u32,
        from: [f32; 3],
        to_face: u32,
        to: [f32; 3],
        tide: u8,
        rules: Rules,
    ) -> Option<(Vec<u32>, [f32; 3])> {
        let piece = self.piece[from_face as usize];
        let apart = self.exits.len() == self.edges.len()
            && self
                .piece
                .get(to_face as usize)
                .is_some_and(|&p| p != piece);
        if apart && !rules.partial {
            return None;
        }
        // The arrays by face are the thread's, filled only where this search gets to ([`Search`])
        SEARCHES.with(|s| {
            let s = &mut *s.borrow_mut();
            s.begin(self.faces.len());
            s.set(from_face as usize, 0.0, from, Came::NOWHERE);
            s.open.push(Open {
                score: dist(from, to),
                face: from_face,
            });
            let mut best = f32::MAX;
            // The face nearest the goal the search came to, by its entry's distance from it: where a way that fails ends
            let mut nearest = (dist(from, to), from_face);
            let mut expanded = 0;
            while let Some(Open { score, face }) = s.open.pop() {
                if score >= best {
                    break;
                }
                let fi = face as usize;
                let here = s.entry(fi);
                if score > s.g(fi) + dist(here, to) + 1e-3 {
                    continue;
                }
                let cost = self.face_cost(face, tide, rules);
                if face == to_face {
                    best = best.min(s.g(fi) + dist(here, to) * cost);
                    continue;
                }
                self.ways_out(face, rules, |k, o, at, land, hop| {
                    let t = s.g(fi) + dist(here, at) * cost + hop;
                    if t < s.g(o) {
                        s.set(o, t, land, Came { face, edge: k });
                        if dist(land, to) < nearest.0 {
                            nearest = (dist(land, to), o as u32);
                        }
                        s.open.push(Open {
                            score: t + dist(land, to),
                            face: o as u32,
                        });
                    }
                });
                if apart {
                    expanded += 1;
                    if matches!(expanded, 12 | 48 | 128 | 256)
                        && self.partial_done(s, piece, to, nearest)
                    {
                        break;
                    }
                }
            }
            // Unreached: none, or the way to the face nearest it, ending in the middle of the edge it came in by
            let (end_face, to) = if best < f32::MAX {
                (to_face, to)
            } else if rules.partial && nearest.1 != from_face {
                (nearest.1, s.entry(nearest.1 as usize))
            } else {
                return None;
            };
            // The faces' chain back from the goal, then the funnel through its edges, broken at each link
            let mut chain = Vec::new();
            let mut face = end_face;
            while face != from_face {
                let c = s.came(face as usize);
                chain.push(c.edge);
                face = c.face;
            }
            chain.reverse();
            Some((chain, to))
        })
    }

    /// On a separate piece the goal cannot be reached. The lowest cost still open bounds every
    /// future cost from below, since each step adds only nonnegative terms. Once the nearest face
    /// costs no more, neither it nor any parent can change.
    fn partial_done(&self, s: &Search, piece: usize, to: [f32; 3], nearest: (f32, u32)) -> bool {
        let left = s
            .open
            .iter()
            .map(|o| s.g(o.face as usize))
            .fold(f32::MAX, f32::min);
        if s.g(nearest.1 as usize) > left {
            return false;
        }
        // Bound with the x term of dist itself, so even a rounded tie is harmless.
        let far = |dx: f32| dx > 0.0 && (dx * dx).sqrt() >= nearest.0;
        let start = self.entries.partition_point(|(p, _)| far(to[0] - p[0]));
        let end = self.entries.partition_point(|(p, _)| !far(p[0] - to[0]));
        self.entries[start..end].iter().all(|&(p, face)| {
            let i = face as usize;
            self.piece[i] != piece || s.g(i) <= left || dist(p, to) >= nearest.0
        })
    }

    /// The search from a place on a face to every face of the mesh at once: [`NavTable::chain`]'s
    /// without a goal, by the same entries (the edges' middles), costs and rules, each face's least
    /// cost from the start and the edge it was come into by, so that the ways from one place to
    /// many are found in one go ([`Flood::length_to`])
    pub fn flood(
        &self,
        (from_face, from): (u32, [f32; 3]),
        tide: u8,
        rules: Rules,
        most: f32,
    ) -> Flood {
        let n = self.faces.len();
        let mut g = vec![f32::MAX; n];
        let mut entry = vec![[0.0f32; 3]; n];
        let mut came = vec![
            Came {
                face: NONE,
                edge: NONE
            };
            n
        ];
        let mut open = BinaryHeap::new();
        if (from_face as usize) < n {
            g[from_face as usize] = 0.0;
            entry[from_face as usize] = from;
            open.push(Open {
                score: 0.0,
                face: from_face,
            });
        }
        while let Some(Open { score, face }) = open.pop() {
            let fi = face as usize;
            if score > g[fi] || score > most {
                continue;
            }
            let here = entry[fi];
            let cost = self.face_cost(face, tide, rules);
            self.ways_out(face, rules, |k, o, at, land, hop| {
                let t = g[fi] + dist(here, at) * cost + hop;
                if t < g[o] {
                    g[o] = t;
                    entry[o] = land;
                    came[o] = Came { face, edge: k };
                    open.push(Open {
                        score: t,
                        face: o as u32,
                    });
                }
            });
        }
        Flood {
            from_face,
            from,
            g,
            came,
        }
    }

    /// The corridor to a place whose face is known
    pub fn corridor_to(
        &self,
        from: [f32; 3],
        goal: (u32, [f32; 3]),
        tide: u8,
        rules: Rules,
        radius: f32,
    ) -> Option<Corridor> {
        self.corridor_between(self.face_at(from)?, goal, tide, rules, radius)
    }

    /// The corridor between places whose faces are known
    pub fn corridor_between(
        &self,
        (from_face, start): (u32, [f32; 3]),
        (goal_face, goal): (u32, [f32; 3]),
        tide: u8,
        rules: Rules,
        radius: f32,
    ) -> Option<Corridor> {
        self.cached_corridor(
            (from_face, start),
            (goal_face, goal),
            tide,
            rules,
            radius,
            false,
        )
    }

    /// The two ends of a lesser request are projected independently of the faces used for the table.
    /// A kerb can put the cleared point on a different face from the chasers' point's point.
    pub(crate) fn lesser_corridor(
        &self,
        from: [f32; 3],
        to: [f32; 3],
        tide: u8,
    ) -> Option<Corridor> {
        let radius = LESSER_RADIUS;
        let r = radius + LESSER_CLEARS;
        let rules = Rules {
            table: false,
            partial: true,
            flooded: to[1] >= crate::job::water_line(tide) - NEAR_WATER,
            ..Rules::of(crate::world::KIND_CHUM)?
        };
        let mut start = self.clear_at(from, r)?;
        // Try the lip's component too, with the same clearance and cost test.
        if from[1] - start.1[1] > FACE_NEAR
            && let Some((_, lip)) = self.face_at(from)
            && let Some(other) = self.clear_at(lip, r)
            && dist(from, other.1) < dist(from, start.1)
        {
            start = other;
        }
        self.cached_corridor(start, self.clear_at(to, r)?, tide, rules, radius, true)
    }

    fn cached_corridor(
        &self,
        (from_face, start): (u32, [f32; 3]),
        (goal_face, goal): (u32, [f32; 3]),
        tide: u8,
        rules: Rules,
        radius: f32,
        lesser: bool,
    ) -> Option<Corridor> {
        let key = ChainKey {
            faces: [from_face, goal_face],
            ends: if lesser {
                [start, goal].map(|p| p.map(|v| (v / WAY_CELLS).round() as i32 as u32))
            } else if self.exact {
                [start.map(f32::to_bits), goal.map(f32::to_bits)]
            } else {
                [[0; 3]; 2]
            },
            tide,
            rules: u8::from(rules.flooded)
                | u8::from(rules.links) << 1
                | u8::from(rules.large) << 2
                | u8::from(rules.partial) << 3
                | u8::from(lesser) << 4,
            radius: radius.to_bits(),
        };
        let kept = CHAINS.with(|c| c.borrow().get(&key).cloned());
        let found = match kept {
            Some(found) => found,
            None => {
                let chain = self.chain(from_face, start, goal_face, goal, tide, rules);
                let found = chain.map(|(chain, end)| {
                    (
                        self.portals(from_face, &chain, radius, lesser).into(),
                        end == goal,
                    )
                });
                CHAINS.with(|c| {
                    let mut c = c.borrow_mut();
                    if c.len() >= CHAINS_KEPT {
                        c.clear();
                    }
                    c.insert(key, found.clone());
                });
                found
            }
        };
        let (portals, reached) = found?;
        Some(Corridor {
            portals,
            at: 0,
            // The reached goal is the last portal; a partial way's is not added to it
            goal: reached.then_some(goal),
            goal_face,
        })
    }

    /// A search's edges as portals
    fn portals(&self, from_face: u32, chain: &[u32], radius: f32, lesser: bool) -> Vec<Portal> {
        let of = |v: u32| if self.border[v as usize] { 0.0 } else { radius };
        let portal = |l: u32, r: u32, step: bool| {
            let (left, right) = (self.verts[l as usize], self.verts[r as usize]);
            let (a, b) = (of(l), of(r));
            let mut radii = [(radius - a).max(0.0), (radius - b).max(0.0)];
            if lesser {
                let length = dist(left, right);
                if step {
                    radii = [0.0; 2];
                } else if radii[0] + radii[1] > length {
                    radii = if a == b {
                        [0.5 * length; 2]
                    } else {
                        [b * length / (a + b), a * length / (a + b)]
                    };
                }
            }
            Portal {
                left,
                right,
                radii,
                step: false,
            }
        };
        let step = |k: u32, face: u32| {
            let e = self.edges[k as usize];
            let user = e.flags & EDGE_USER != 0;
            let mut entry = if self.faces[face as usize].ccw {
                portal(e.b, e.a, user)
            } else {
                portal(e.a, e.b, user)
            };
            if !user {
                return (entry, None);
            }
            let back = self.edges[e.opposite_edge as usize];
            let mut exit = if self.faces[e.opposite_face as usize].ccw {
                portal(back.a, back.b, true)
            } else {
                portal(back.b, back.a, true)
            };
            if lesser {
                // Orient both ends along the crossing.
                entry.step = true;
                let travel = sub(mid(exit.left, exit.right), mid(entry.left, entry.right));
                for p in [&mut entry, &mut exit] {
                    if cross(sub(p.right, p.left), travel) < 0.0 {
                        std::mem::swap(&mut p.left, &mut p.right);
                    }
                }
            }
            (entry, Some(exit))
        };
        let faces = core::iter::once(from_face)
            .chain(chain.iter().map(|k| self.edges[*k as usize].opposite_face));
        // The loaded mesh's for the lessers' one radius, by the edge
        type Crossing = Option<(Portal, Option<Portal>)>;
        static KEPT: OnceLock<Vec<Crossing>> = OnceLock::new();
        let kept = (self.kept && lesser && radius == LESSER_RADIUS).then(|| {
            KEPT.get_or_init(|| {
                let mut kept = vec![None; self.edges.len()];
                for (i, f) in (0u32..).zip(&self.faces) {
                    let links = f.first_user..f.first_user + u32::from(f.users);
                    for k in (f.first..f.first + u32::from(f.edges)).chain(links) {
                        let e = self.edges[k as usize];
                        if e.opposite_face != NONE && e.opposite_edge != NONE {
                            kept[k as usize] = Some(step(k, i));
                        }
                    }
                }
                kept
            })
        });
        let mut portals = Vec::with_capacity(chain.len() + 1);
        for (&k, face) in chain.iter().zip(faces) {
            let (entry, exit) = kept
                .and_then(|kept| kept[k as usize])
                .unwrap_or_else(|| step(k, face));
            portals.push(entry);
            portals.extend(exit);
        }
        portals
    }
}

/// One search from a place to every face ([`NavTable::flood`])
#[derive(Clone, Debug)]
pub struct Flood {
    from_face: u32,
    from: [f32; 3],
    /// Each face's least cost from the start, `f32::MAX` where the search did not get to it, and how it was come into
    g: Vec<f32>,
    came: Vec<Came>,
}

impl Flood {
    /// The way from the start to a place on a face: the funnel pulled through the edges the search came into the face by, as
    /// [`NavTable::search`]'s from the same place to it is, its corners after the start with the place last, and its length, units; none
    /// where the search did not get to the face
    pub fn way_to(
        &self,
        t: &NavTable,
        (face, to): (u32, [f32; 3]),
    ) -> Option<(Vec<[f32; 3]>, f32)> {
        if self.g.get(face as usize).is_none_or(|g| *g == f32::MAX) {
            return None;
        }
        let mut chain = Vec::new();
        let mut at = face;
        while at != self.from_face {
            let c = self.came[at as usize];
            chain.push(c.edge);
            at = c.face;
        }
        chain.reverse();
        let mut out = Vec::new();
        let length = t.pulled(self.from_face, self.from, &chain, to, &mut out);
        Some((out, length))
    }

    /// [`Flood::way_to`]'s length alone
    pub fn length_to(&self, t: &NavTable, goal: (u32, [f32; 3])) -> Option<f32> {
        self.way_to(t, goal).map(|w| w.1)
    }

    /// Where the search starts
    pub fn start(&self) -> (u32, [f32; 3]) {
        (self.from_face, self.from)
    }
}

/// The hash of the kept searches' and places' keys ([`CHAINS`], [`CLEARS`], [`WAYS`], and the
/// brain's of a decision): a word at a time, turned, crossed in and multiplied (rustc's FxHash), so
/// that a lookup costs a few multiplications and not SipHash's rounds
#[derive(Clone, Copy, Default)]
pub(crate) struct FxHasher(u64);

impl FxHasher {
    fn add(&mut self, word: u64) {
        self.0 = (self.0.rotate_left(5) ^ word).wrapping_mul(0x517c_c1b7_2722_0a95);
    }
}

impl core::hash::Hasher for FxHasher {
    fn write(&mut self, bytes: &[u8]) {
        let (words, rest) = bytes.as_chunks();
        for w in words {
            self.add(u64::from_le_bytes(*w));
        }
        if !rest.is_empty() {
            let mut w = [0u8; 8];
            w[..rest.len()].copy_from_slice(rest);
            self.add(u64::from_le_bytes(w));
        }
    }

    fn write_u8(&mut self, v: u8) {
        self.add(u64::from(v));
    }

    fn write_u16(&mut self, v: u16) {
        self.add(u64::from(v));
    }

    fn write_u32(&mut self, v: u32) {
        self.add(u64::from(v));
    }

    fn write_u64(&mut self, v: u64) {
        self.add(v);
    }

    fn write_usize(&mut self, v: usize) {
        self.add(v as u64);
    }

    fn finish(&self) -> u64 {
        self.0
    }
}

/// A table by [`FxHasher`]
pub(crate) type FxMap<K, V> = HashMap<K, V, core::hash::BuildHasherDefault<FxHasher>>;

/// A kept search: its portals and whether it gets to the goal
type Chain = Option<(Arc<[Portal]>, bool)>;

/// A lesser's search is kept by its ends' faces and cells of this many units of them, and not by
/// the ends to the bit: a run's feet are never twice in the same place, so that nearly every
/// lesser's request would be a search of its own
const WAY_CELLS: f32 = 0.5;

/// What a kept search is kept by: its faces, the places within them it goes from and to, and the
/// rules
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
struct ChainKey {
    faces: [u32; 2],
    ends: [[u32; 3]; 2],
    tide: u8,
    rules: u8,
    radius: u32,
}

/// A place's clear point kept by its grid point and the radius
type Clears = FxMap<([i32; 3], u32), Option<(u32, [f32; 3])>>;

/// The grid of places [`NavTable::clear_at`] works out
const CLEAR_GRID: f32 = 1.0 / 32.0;

/// Scratch for evaluating the components in one place's clearance.
#[derive(Default)]
struct ClearWork {
    seen: Vec<u32>,
    faces: Vec<u32>,
    border: Vec<([f32; 2], [f32; 2])>,
    lines: Vec<([f32; 2], [f32; 2])>,
    rounds: Vec<[f32; 2]>,
}

std::thread_local! {
    static CLEAR_WORK: core::cell::RefCell<ClearWork> = core::cell::RefCell::new(ClearWork::default());
    /// This thread's clear points so far, of the one stage loaded ([`NavTable::clear_at`])
    static CLEARS: core::cell::RefCell<Clears> = core::cell::RefCell::new(FxMap::default());
}

/// The most searches kept
const CHAINS_KEPT: usize = 20_000;

/// A place's face kept by the place's bits ([`NavTable::face_at`]): a slot a place, by a hash of
/// its bits, the last one asked for in it. Of a long decision's 83,000 faces asked for, 84% were
/// asked for already in it
#[derive(Clone, Copy)]
struct FaceSlot {
    key: [u32; 3],
    found: Option<(u32, [f32; 3])>,
}

impl FaceSlot {
    /// A slot with nothing in it: its key a place no face is asked for, with a NaN for each of its coordinates
    const EMPTY: FaceSlot = FaceSlot {
        key: [u32::MAX; 3],
        found: None,
    };

    /// The slot of a place's bits
    fn of(key: [u32; 3]) -> usize {
        let h = (u64::from(key[0]).wrapping_mul(0x9e37_79b9_7f4a_7c15)
            ^ u64::from(key[1]).wrapping_mul(0xc2b2_ae3d_27d4_eb4f)
            ^ u64::from(key[2]).wrapping_mul(0x1656_67b1_9e37_79f9))
        .wrapping_mul(0x9e37_79b9_7f4a_7c15);
        (h >> 32) as usize & (FACES_KEPT - 1)
    }
}

/// How many places' faces are kept, a power of two
const FACES_KEPT: usize = 1 << 13;

std::thread_local! {
    /// This thread's faces of places, of the one table loaded ([`FaceSlot`])
    static NEAREST: core::cell::RefCell<Vec<FaceSlot>> = const { core::cell::RefCell::new(Vec::new()) };
    static FACES: core::cell::RefCell<Vec<FaceSlot>> = const { core::cell::RefCell::new(Vec::new()) };
}

/// What a kept way is kept by: its ends' bits, the tide, the rules and whether the search finishes
/// it
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
struct WayKey {
    ends: [[u32; 3]; 2],
    tide: u8,
    rules: u8,
    finish: bool,
}

/// The most ways kept
const WAYS_KEPT: usize = 20_000;

std::thread_local! {
    /// This thread's ways so far, of the one table loaded ([`NavTable::way_to`])
    static WAYS: core::cell::RefCell<FxMap<WayKey, Option<Way>>> = core::cell::RefCell::new(FxMap::default());
}

std::thread_local! {
    /// This thread's searches so far, of the one stage loaded ([`NavTable::corridor`])
    static CHAINS: core::cell::RefCell<FxMap<ChainKey, Chain>> = core::cell::RefCell::new(FxMap::default());
}

/// An edge a corridor goes through: its ends as one goes, and how far a follower keeps off each
#[derive(Clone, Copy, Debug)]
pub struct Portal {
    pub left: [f32; 3],
    pub right: [f32; 3],
    pub radii: [f32; 2],
    /// The near edge of a Step. The landing edge follows it.
    pub step: bool,
}

/// A search's corridor, its portals in order, the first of them not yet gone through, and the goal where it gets there
#[derive(Clone, Debug)]
pub struct Corridor {
    portals: Arc<[Portal]>,
    at: usize,
    pub goal: Option<[f32; 3]>,
    pub goal_face: u32,
}

impl Corridor {
    /// Its portals not yet gone through
    pub fn portals(&self) -> &[Portal] {
        &self.portals[self.at.min(self.portals.len())..]
    }

    /// Whether it stands between the two edges of a link, the near one gone through and the landing still ahead
    pub(crate) fn crossing_step(&self) -> bool {
        self.at > 0 && self.portals[self.at - 1].step
    }

    /// Whether a drop over a link is done, the feet at a height down on the landing's level: its line may never be crossed on the flat
    pub(crate) fn landed(&self, y: f32, step_up: f32) -> bool {
        let Some(exit) = self.portals.get(self.at).filter(|_| self.crossing_step()) else {
            return false;
        };
        let entry = &self.portals[self.at - 1];
        let floor = exit.left[1].max(exit.right[1]);
        floor + step_up < entry.left[1].min(entry.right[1]) && y <= floor + step_up
    }

    /// Where a follower of the corridor goes from a place now, a flat unit vector: the first side
    /// it has to keep off, by the tangents to the portals' ends at their radii, or straight for the
    /// last portal seen
    pub fn heading(&mut self, at: [f32; 3]) -> Option<[f32; 2]> {
        self.heading_to(at).map(|(h, _)| h)
    }

    /// [`Corridor::heading`] and the place it is toward: the portal's end whose side it keeps off,
    /// the middle of a portal narrower than the follower, or the last portal's middle when it goes
    /// straight
    pub fn heading_to(&mut self, at: [f32; 3]) -> Option<([f32; 2], [f32; 3])> {
        // Gone through: past a portal's line
        while let Some(p) = self.portals.get(self.at) {
            if cross(sub(p.left, p.right), sub(at, p.right)) > 0.0 {
                break;
            }
            self.at += 1;
        }
        let tangent = |e: [f32; 3], r: f32, side: f32| -> [f32; 2] {
            let d = [e[0] - at[0], e[2] - at[2]];
            let len = d[0].hyp(d[1]).max(1e-6);
            // Off it by its radius on its inside: a left end's tangent turned to the right
            let sn = (r / len).min(1.0);
            let cs = (1.0 - sn * sn).sqrt();
            let sn = sn * side;
            [(d[0] * cs - d[1] * sn) / len, (d[0] * sn + d[1] * cs) / len]
        };
        let turn = |a: [f32; 2], b: [f32; 2]| a[0] * b[1] - a[1] * b[0];
        let (mut left, mut right): (Option<Toward>, Option<Toward>) = (None, None);
        let mid =
            |p: &Portal| -> [f32; 3] { core::array::from_fn(|i| (p.left[i] + p.right[i]) * 0.5) };
        let goal = self.goal.map(|g| Portal {
            left: g,
            right: g,
            radii: [0.0; 2],
            step: false,
        });
        for p in self.portals[self.at..].iter().chain(goal.as_ref()) {
            let l = tangent(p.left, p.radii[0], -1.0);
            let r = tangent(p.right, p.radii[1], 1.0);
            // A side past the other one, ahead of it: the way bends round that one, whatever the
            // sides gone by before are (a side looked at along the edges it is at the end of is
            // over half a turn from the one before: one 1 off a step's foot going along it to its
            // ramp goes for the ramp's far end)
            let past =
                |x: [f32; 2], y: [f32; 2]| turn(x, y) > 0.0 && x[0] * y[0] + x[1] * y[1] > 0.0;
            let own = left.is_none() && right.is_none() && past(l, r);
            if own && p.left != p.right {
                // Narrower than the follower where both are this portal's own
                return Some((unit([l[0] + r[0], l[1] + r[1]]), mid(p)));
            }
            if let Some(x) = left
                && past(x.0, r)
            {
                return Some(x);
            }
            if right.is_none_or(|x| turn(x.0, r) >= 0.0) {
                right = Some((r, p.right));
            }
            if let Some(x) = right
                && past(l, x.0)
            {
                return Some(x);
            }
            if left.is_none_or(|x| turn(x.0, l) <= 0.0) {
                left = Some((l, p.left));
            }
        }
        let last = self.portals.last().map(mid).unwrap_or(at);
        match (left, right) {
            (Some(l), Some(r)) => Some((
                unit([l.0[0] + r.0[0], l.0[1] + r.0[1]]),
                self.goal.unwrap_or(last),
            )),
            (x, y) => x.or(y),
        }
    }
}

/// A follower's way and the place it is toward ([`Corridor::heading_to`])
type Toward = ([f32; 2], [f32; 3]);

/// A flat vector at length 1
fn unit(v: [f32; 2]) -> [f32; 2] {
    let n = v[0].hyp(v[1]).max(1e-9);
    [v[0] / n, v[1] / n]
}

/// The funnel pulled through portals, each its left and right end as one goes, the last the goal twice: the corners after the
/// start, the goal last, pushed to `out` (the simple stupid funnel, in XZ)
fn funnel(start: [f32; 3], portals: &[([f32; 3], [f32; 3])], out: &mut Vec<[f32; 3]>) {
    let same = |a: [f32; 3], b: [f32; 3]| (a[0] - b[0]).abs() < 1e-5 && (a[2] - b[2]).abs() < 1e-5;
    let (mut apex, mut left, mut right) = (start, start, start);
    let (mut li, mut ri) = (0usize, 0usize);
    let mut i = 0;
    while i < portals.len() {
        let (l, r) = portals[i];
        if cross(sub(right, apex), sub(r, apex)) >= 0.0 {
            if same(apex, right) || cross(sub(left, apex), sub(r, apex)) < 0.0 {
                right = r;
                ri = i;
            } else {
                apex = left;
                out.push(apex);
                right = apex;
                ri = li;
                i = li + 1;
                continue;
            }
        }
        if cross(sub(left, apex), sub(l, apex)) <= 0.0 {
            if same(apex, left) || cross(sub(right, apex), sub(l, apex)) > 0.0 {
                left = l;
                li = i;
            } else {
                apex = right;
                out.push(apex);
                left = apex;
                li = ri;
                i = ri + 1;
                continue;
            }
        }
        i += 1;
    }
    if let Some(&(goal, _)) = portals.last()
        && out.last().is_none_or(|&p| !same(p, goal))
    {
        out.push(goal);
    }
}

/// A hand-made mesh for this crate's tests
#[cfg(test)]
pub(crate) mod testing {
    use super::*;

    /// A mesh of squares on a grid of `cells` (x, z), each a face, no tables
    pub fn squares(cells: &[(i32, i32)]) -> NavTable {
        squares_at(cells, 0.0)
    }

    /// The same at a height
    pub fn squares_at(cells: &[(i32, i32)], y: f32) -> NavTable {
        let cells: Vec<(i32, i32, f32)> = cells.iter().map(|&(x, z)| (x, z, y)).collect();
        squares_layered(&cells)
    }

    /// A mesh of squares each at its own height (x, z, y): those of a height joined, one over another apart, as the grates are over
    /// the sea floor
    pub fn squares_layered(cells: &[(i32, i32, f32)]) -> NavTable {
        let mut verts = Vec::new();
        let mut index = std::collections::HashMap::new();
        let mut vert = |x: i32, z: i32, y: f32, verts: &mut Vec<[f32; 3]>| {
            *index.entry((x, z, y.to_bits())).or_insert_with(|| {
                verts.push([x as f32, y, z as f32]);
                (verts.len() - 1) as u32
            })
        };
        let mut faces = Vec::new();
        let mut edges: Vec<Edge> = Vec::new();
        for &(x, z, y) in cells {
            let ring = [(x, z), (x + 1, z), (x + 1, z + 1), (x, z + 1)];
            let first = edges.len() as u32;
            for k in 0..4 {
                let (a, b) = (ring[k], ring[(k + 1) % 4]);
                edges.push(Edge {
                    a: vert(a.0, a.1, y, &mut verts),
                    b: vert(b.0, b.1, y, &mut verts),
                    opposite_edge: NONE,
                    opposite_face: NONE,
                    flags: 4,
                    cost: 0.0,
                });
            }
            faces.push(Face {
                first,
                edges: 4,
                first_user: NONE,
                users: 0,
                data: 0,
                ccw: true,
            });
        }
        for i in 0..edges.len() {
            for j in 0..edges.len() {
                if edges[i].a == edges[j].b && edges[i].b == edges[j].a {
                    edges[i].opposite_face = (j / 4) as u32;
                    edges[i].opposite_edge = j as u32;
                }
            }
        }
        let mut t = NavTable {
            border: Vec::new(),
            stage: "test".into(),
            verts,
            faces,
            edges,
            tris: Vec::new(),
            tri_start: Vec::new(),
            x0: 0.0,
            z0: 0.0,
            nx: 0,
            nz: 0,
            cell_start: Vec::new(),
            cell_tris: Vec::new(),
            nearby: Vec::new(),
            boxes: Vec::new(),
            tables: Vec::new(),
            exact: false,
            kept: false,
            exits: Vec::new(),
            piece: Vec::new(),
            entries: Vec::new(),
        };
        for k in 0..t.faces.len() {
            let f = t.faces[k];
            let ring: Vec<[f32; 3]> = (f.first..f.first + 4)
                .map(|e| t.verts[t.edges[e as usize].a as usize])
                .collect();
            t.faces[k].ccw = (0..4)
                .map(|i| cross(ring[i], ring[(i + 1) % 4]))
                .sum::<f32>()
                > 0.0;
        }
        t.index();
        t
    }
}

#[cfg(test)]
mod tests {
    use super::testing::squares;
    use super::*;

    /// A Step goes from the middle of its ledge's edge on one face to the middle of the edge it leads to on the other, and a face with no
    /// user edge has none
    #[test]
    fn a_step_goes_from_its_ledge_to_where_it_leads() {
        let mut t = super::testing::squares_at(&[(0, 0), (3, 0)], 15.5);
        for k in 4..8 {
            let a = t.edges[k].a as usize;
            t.verts[a][1] = 12.5;
        }
        // Face 0's side at x 1 down to face 1's at x 3
        let ledge = t.edges[1];
        t.edges.push(Edge {
            a: ledge.a,
            b: ledge.b,
            opposite_edge: 7,
            opposite_face: 1,
            flags: EDGE_USER,
            cost: f32::INFINITY,
        });
        t.faces[0].first_user = 8;
        t.faces[0].users = 1;
        assert_eq!(t.steps(), vec![([1.0, 15.5, 0.5], [3.0, 12.5, 0.5])]);
    }

    const SEARCH: Rules = Rules {
        large: false,
        partial: false,
        table: false,
        flooded: true,
        links: true,
    };

    /// A goal the search cannot reach: none, or with the failure prefix the way to the face it came
    /// nearest the goal on, ending in the middle of the edge it came in by
    #[test]
    fn an_unreachable_goal_has_the_way_to_the_nearest_face_the_search_came_to() {
        // A corridor along x to 2, and the goal's face apart at x 5
        let t = squares(&[(0, 0), (1, 0), (2, 0), (5, 0)]);
        assert!(t.way([0.5, 0.0, 0.5], [5.5, 0.0, 0.5], 0, SEARCH).is_none());
        let partial = Rules {
            partial: true,
            ..SEARCH
        };
        let w = t.way([0.5, 0.0, 0.5], [5.5, 0.0, 0.5], 0, partial).unwrap();
        let end = *w.points.last().unwrap();
        assert!(dist(end, [2.0, 0.0, 0.5]) < 1e-4, "{w:?}");
        // Face 2 a large enemy's keep-out: it stops at face 1's way in
        let mut t = squares(&[(0, 0), (1, 0), (2, 0), (3, 0)]);
        t.faces[2].data = 5 << 26;
        let large = Rules {
            large: true,
            ..partial
        };
        let w = t.way([0.5, 0.0, 0.5], [3.5, 0.0, 0.5], 0, large).unwrap();
        assert!(
            dist(*w.points.last().unwrap(), [1.0, 0.0, 0.5]) < 1e-4,
            "{w:?}"
        );
        assert!(
            t.way([0.5, 0.0, 0.5], [3.5, 0.0, 0.5], 0, partial)
                .unwrap()
                .length
                > 2.9
        );
    }

    #[test]
    fn a_straight_corridor_is_a_straight_line() {
        let t = squares(&[(0, 0), (1, 0), (2, 0), (3, 0)]);
        let w = t.way([0.5, 0.0, 0.5], [3.5, 0.0, 0.5], 0, SEARCH).unwrap();
        assert!((w.length - 3.0).abs() < 1e-4, "{w:?}");
        assert_eq!(w.points.len(), 1);
    }

    #[test]
    fn a_corner_is_gone_round_at_its_inside() {
        // An L: along x, then up z; the way bends at the inside corner (1, 1)
        for winding in [false, true] {
            let mut t = squares(&[(0, 0), (1, 0), (1, 1), (1, 2)]);
            if winding {
                // The same faces wound the other way round
                for f in t.faces.iter_mut() {
                    f.ccw = !f.ccw;
                }
                for e in t.edges.iter_mut() {
                    core::mem::swap(&mut e.a, &mut e.b);
                }
            }
            let w = t.way([0.2, 0.0, 0.5], [1.5, 0.0, 2.8], 0, SEARCH).unwrap();
            let want =
                dist([0.2, 0.0, 0.5], [1.0, 0.0, 1.0]) + dist([1.0, 0.0, 1.0], [1.5, 0.0, 2.8]);
            assert!((w.length - want).abs() < 1e-3, "{winding} {w:?} {want}");
        }
    }

    /// A search's end is moved off the mesh's border by the radius and no further, in a corner off both its sides; and the chasers' point of
    /// the feet stays over a drop until they are under it
    #[test]
    fn a_searchs_end_is_clear_of_the_border_and_the_chasers_point_keeps_the_ground_gone_off() {
        let cells: Vec<(i32, i32)> = (0..6).flat_map(|x| (0..6).map(move |z| (x, z))).collect();
        let t = squares(&cells);
        let near = |p: [f32; 3], want: [f32; 2]| {
            let (_, q) = t.clear_at(p, 1.2).expect("a place");
            assert!(
                (q[0] - want[0]).abs() < 1e-2 && (q[2] - want[1]).abs() < 1e-2,
                "{p:?} {q:?}"
            );
        };
        near([3.0, 0.0, 3.0], [3.0, 3.0]);
        near([0.3, 0.0, 3.0], [1.2, 3.0]);
        near([0.3, 0.0, 5.5], [1.2, 4.8]);
        near([-0.5, 0.0, 3.0], [1.2, 3.0]);
        let on = t.chase_point(None, [3.0, 0.0, 3.0]);
        assert_eq!(on, Some([3.0, 0.0, 3.0]));
        // Off the mesh: none under, the old stays
        assert_eq!(t.chase_point(on, [9.0, 0.0, 3.0]), on);
        // Over ground far under, level with the old: it stays; under it by more than 0.05: the ground is it
        let high = Some([3.0, 2.0, 3.0]);
        assert_eq!(t.chase_point(high, [3.5, 2.0, 3.0]), high);
        assert_eq!(t.chase_point(high, [3.5, 1.9, 3.0]), Some([3.5, 0.0, 3.0]));
    }

    /// The chasers' point by how the feet stand: on the ground the mesh's nearest point at the
    /// feet's own height, off its border too; in the air the first face down, nothing kept back; on
    /// a moving body's top more than 3 over the face under, that face 20 higher and marked, and
    /// within 3 the face itself, unmarked; a wall's swim
    #[test]
    fn the_chasers_point_goes_by_how_the_feet_stand() {
        use super::Support;
        let cells: Vec<(i32, i32)> = (0..6).flat_map(|x| (0..6).map(move |z| (x, z))).collect();
        let t = squares(&cells);
        let ground = Support::default();
        let air = Support {
            air: true,
            ..Support::default()
        };
        let top = Support {
            dynamic: true,
            ..Support::default()
        };
        // Standing off the mesh's border, on a step it does not have: the nearest point at the feet's height
        let (q, marked) = t.chase_point_law(None, [6.3, 1.5, 3.0], ground);
        assert!(!marked);
        let q = q.expect("a point");
        assert!(
            (q[0] - 6.0).abs() < 1e-3 && (q[1] - 1.5).abs() < 1e-6 && (q[2] - 3.0).abs() < 1e-3,
            "{q:?}"
        );
        // In the air over the mesh: the face under, whatever was kept
        assert_eq!(
            t.chase_point_law(Some([3.0, 2.0, 3.0]), [3.5, 1.9, 3.0], air)
                .0,
            Some([3.5, 0.0, 3.0])
        );
        // In the air off it: the old
        assert_eq!(
            t.chase_point_law(Some([3.0, 0.0, 3.0]), [9.0, 4.0, 3.0], air)
                .0,
            Some([3.0, 0.0, 3.0])
        );
        // On a moving body's top 9.6 over the face: raised 20 and marked; 2.4 over it: the face, unmarked
        assert_eq!(
            t.chase_point_law(None, [3.0, 9.6, 3.0], top),
            (Some([3.0, 20.0, 3.0]), true)
        );
        assert_eq!(
            t.chase_point_law(None, [3.0, 2.4, 3.0], top),
            (Some([3.0, 0.0, 3.0]), false)
        );
        // Over no face: the old, marked
        let old = Some([1.0, 0.0, 1.0]);
        assert_eq!(t.chase_point_law(old, [9.0, 9.6, 3.0], top), (old, true));
        // On a wall: as the ordinary branch, from 0.2 out of it, or 1.7 where the mesh ends short
        // of that
        let wall = Support {
            wall: true,
            dynamic: true,
            ..Support::default()
        };
        assert_eq!(
            t.chase_point_law(None, [3.0, 9.6, 3.0], wall),
            (t.chase_point(None, [3.0, 9.6, 3.0]), false)
        );
        let west = Support {
            out: [-1.0, 0.0],
            air: true,
            ..wall
        };
        let at = |x: f32| t.chase_point_law(None, [x, 9.6, 3.0], west).0.unwrap();
        assert!((at(6.1)[0] - 5.9).abs() < 1e-5 && (at(6.5)[0] - 4.8).abs() < 1e-5);
    }

    /// The lessers' point: in the air off any moving body the old point is held while the feet
    /// are no more than 0.05 under it, where `chase_point_law` takes the face under at once; on a
    /// moving body's top it marks the feet as the law does
    #[test]
    fn the_lessers_point_holds_the_old_point_while_the_feet_are_level_with_it_in_the_air() {
        use super::Support;
        let cells: Vec<(i32, i32)> = (0..6).flat_map(|x| (0..6).map(move |z| (x, z))).collect();
        let t = squares(&cells);
        let air = Support {
            air: true,
            ..Support::default()
        };
        let top = Support {
            dynamic: true,
            ..Support::default()
        };
        let high = Some([3.0, 2.0, 3.0]);
        assert_eq!(
            t.chase_point_held(high, [3.5, 2.02, 3.0], air),
            (high, false)
        );
        assert_eq!(
            t.chase_point_held(high, [3.5, 1.9, 3.0], air),
            (Some([3.5, 0.0, 3.0]), false)
        );
        assert_eq!(
            t.chase_point_law(high, [3.5, 2.02, 3.0], air).0,
            Some([3.5, 0.0, 3.0])
        );
        assert_eq!(
            t.chase_point_held(None, [3.0, 9.6, 3.0], top),
            t.chase_point_law(None, [3.0, 9.6, 3.0], top)
        );
    }

    /// The feet are on a moving body standing on its top, stay so through the air, and are not once they stand elsewhere or swim a wall
    #[test]
    fn the_feet_stay_on_a_moving_body_through_the_air_till_they_stand_elsewhere() {
        use super::Support;
        assert!(Support::on_body(false, false, false, true));
        assert!(Support::on_body(true, true, false, false));
        assert!(!Support::on_body(false, true, false, false));
        assert!(!Support::on_body(true, false, false, false));
        assert!(!Support::on_body(true, true, true, false));
    }

    #[test]
    fn a_point_off_the_mesh_has_no_face() {
        let t = squares(&[(0, 0), (1, 0)]);
        assert_eq!(t.face_at([1.5, 0.3, 0.5]).map(|f| f.0), Some(1));
        assert!(t.face_at([1.5, 5.0, 0.5]).is_none());
        assert!(t.face_at([9.0, 0.0, 9.0]).is_none());
    }

    #[test]
    fn a_straight_line_stays_on_the_mesh_or_not() {
        let t = squares(&[(0, 0), (1, 0), (1, 1), (1, 2)]);
        assert!(t.straight(0, [0.2, 0.0, 0.5], [1.8, 0.0, 0.3]));
        assert!(t.straight(1, [1.5, 0.0, 0.5], [1.5, 0.0, 2.5]));
        // Across the inside of the L, off the mesh
        assert!(!t.straight(0, [0.2, 0.0, 0.5], [1.5, 0.0, 2.8]));
    }

    /// The derived file, where this machine has it in the local data folder
    /// (`gameplay_data::tables::data_dir`): it is never in a repository
    fn derived() -> Option<NavTable> {
        let file = gameplay_data::tables::data_dir().join("navtable/Cop_Shakeup.nav");
        let b = std::fs::read(file).ok()?;
        Some(NavTable::parse(&b).unwrap())
    }

    #[test]
    fn the_tables_give_known_ways() {
        let Some(t) = derived() else { return };
        assert_eq!((t.faces.len(), t.links()), (604, 47));
        // Mid-tide face 200 to face 479: four points near x = -3.4, rising from 11.63 to 13.91
        let mut p = Vec::new();
        assert!(t.table(1).unwrap().prefix(200, 479, &mut p));
        assert_eq!(p.len(), 4);
        assert!((p[0][0] + 3.38677).abs() < 1e-4 && (p[0][1] - 11.62518).abs() < 1e-4);
        assert!((p[3][1] - 13.91037).abs() < 1e-4);
    }

    /// The race after a look leaves out a lesser the straight line says cannot come in by its end, without its way (`rollout`'s
    /// `race_after`): that holds only if no way is shorter than the straight line from where it starts to within [`FACE_NEAR`] of where it
    /// ends, the table's prefixes, the search's funnel and the links alike
    #[test]
    fn no_way_is_shorter_than_the_straight_line_to_within_face_near_of_its_end() {
        let Some(t) = derived() else { return };
        let middle = |k: usize| {
            let f = t.faces[k];
            let n = f32::from(f.edges);
            let mut c = [0.0f32; 3];
            for e in f.first..f.first + u32::from(f.edges) {
                let v = t.verts[t.edges[e as usize].a as usize];
                c = [c[0] + v[0] / n, c[1] + v[1] / n, c[2] + v[2] / n];
            }
            c
        };
        let mut seed = 12345u64;
        let mut next = |n: usize| {
            seed = seed
                .wrapping_mul(6364136223846793005)
                .wrapping_add(1442695040888963407);
            (seed >> 33) as usize % n
        };
        let mut ways = 0;
        for _ in 0..3000 {
            let (from, to) = (middle(next(t.faces.len())), middle(next(t.faces.len())));
            let tide = next(3) as u8;
            for rules in [Rules::of(0).unwrap(), SEARCH] {
                if let Some(w) = t.way(from, to, tide, rules) {
                    ways += 1;
                    let straight = (from[0] - to[0]).hyp(from[2] - to[2]);
                    assert!(
                        w.length >= straight - FACE_NEAR - 1e-3,
                        "{from:?} {to:?} {tide}: {} against {straight}",
                        w.length
                    );
                }
            }
        }
        assert!(ways > 3000, "{ways}");
    }

    #[test]
    fn a_far_way_takes_the_table_then_the_search() {
        let Some(t) = derived() else { return };
        // A Chum, west of the player and going west first
        let (from, to) = ([-60.22, 15.20, -7.83], [-17.57, 15.58, -4.14]);
        let w = t.way(from, to, 2, Rules::of(0).unwrap()).unwrap();
        assert!(w.lookups >= 1, "{w:?}");
        assert!(w.points[0][0] < from[0], "{w:?}");
        assert!(w.length >= dist(from, to), "{w:?}");
    }

    /// The A* as it was before its arrays were kept on the thread ([`Search`]): fresh arrays for each search, for the kept one to be held to
    #[allow(clippy::too_many_arguments)]
    fn chain_fresh(
        t: &NavTable,
        from_face: u32,
        from: [f32; 3],
        to_face: u32,
        to: [f32; 3],
        tide: u8,
        rules: Rules,
    ) -> Option<(Vec<u32>, [f32; 3])> {
        let n = t.faces.len();
        let mut g = vec![f32::MAX; n];
        let mut entry = vec![[0.0f32; 3]; n];
        let mut came = vec![Came::NOWHERE; n];
        let mut open = BinaryHeap::new();
        g[from_face as usize] = 0.0;
        entry[from_face as usize] = from;
        open.push(Open {
            score: dist(from, to),
            face: from_face,
        });
        let mut best = f32::MAX;
        let mut nearest = (dist(from, to), from_face);
        while let Some(Open { score, face }) = open.pop() {
            if score >= best {
                break;
            }
            let fi = face as usize;
            let here = entry[fi];
            if score > g[fi] + dist(here, to) + 1e-3 {
                continue;
            }
            let cost = t.face_cost(face, tide, rules);
            if face == to_face {
                best = best.min(g[fi] + dist(here, to) * cost);
                continue;
            }
            // The ways out worked out on the spot, as before they were kept ([`NavTable::exit_of`])
            let f = t.faces[fi];
            let users = if rules.links {
                f.first_user..f.first_user + u32::from(f.users)
            } else {
                0..0
            };
            let material = |data: u32| if (data >> 27) < 3 { data >> 26 } else { 0 };
            for k in (f.first..f.first + u32::from(f.edges)).chain(users) {
                let e = t.edges[k as usize];
                if e.opposite_face == NONE || e.flags & EDGE_BLOCKED != 0 {
                    continue;
                }
                let o = e.opposite_face as usize;
                if rules.large && material(t.faces[o].data) == 5 && material(f.data) != 5 {
                    continue;
                }
                let at = mid(t.verts[e.a as usize], t.verts[e.b as usize]);
                let (land, hop) = if e.flags & EDGE_USER != 0 {
                    let Some(back) = t.edges.get(e.opposite_edge as usize) else {
                        continue;
                    };
                    let land = mid(t.verts[back.a as usize], t.verts[back.b as usize]);
                    let hop = dist(at, land);
                    (
                        land,
                        if e.cost.is_finite() {
                            e.cost.max(hop)
                        } else {
                            hop
                        },
                    )
                } else {
                    (at, 0.0)
                };
                let tt = g[fi] + dist(here, at) * cost + hop;
                if tt < g[o] {
                    g[o] = tt;
                    entry[o] = land;
                    came[o] = Came { face, edge: k };
                    if dist(land, to) < nearest.0 {
                        nearest = (dist(land, to), o as u32);
                    }
                    open.push(Open {
                        score: tt + dist(land, to),
                        face: o as u32,
                    });
                }
            }
        }
        let (end_face, to) = if best < f32::MAX {
            (to_face, to)
        } else if rules.partial && nearest.1 != from_face {
            (nearest.1, entry[nearest.1 as usize])
        } else {
            return None;
        };
        let mut chain = Vec::new();
        let mut face = end_face;
        while face != from_face {
            let c = came[face as usize];
            chain.push(c.edge);
            face = c.face;
        }
        chain.reverse();
        Some((chain, to))
    }

    /// Places over a mesh's faces for the kept answers' tests: the middle of each face and points about it, some off the mesh, by a seed
    fn places_over(t: &NavTable, n: usize, seed: &mut u64) -> Vec<[f32; 3]> {
        let mut next = || {
            *seed ^= *seed << 13;
            *seed ^= *seed >> 7;
            *seed ^= *seed << 17;
            ((*seed >> 40) as f32 / (1u64 << 24) as f32) - 0.5
        };
        (0..n)
            .map(|i| {
                let f = t.faces[i % t.faces.len()];
                let k = f.first + (i as u32 / t.faces.len() as u32) % u32::from(f.edges);
                let v = t.verts[t.edges[k as usize].a as usize];
                [v[0] + 3.0 * next(), v[1] + next(), v[2] + 3.0 * next()]
            })
            .collect()
    }

    #[test]
    fn the_nearest_triangles_keep_the_nine_cells_first_visits() {
        let mut meshes = vec![squares(&[(0, 0), (1, 0), (5, 5), (10, 10)])];
        meshes.extend(derived());
        for t in meshes {
            for (cell, near) in t.nearby.iter().enumerate() {
                let (cx, cz) = (cell % t.nx, cell / t.nx);
                let mut first = Vec::new();
                for z in cz.saturating_sub(1)..=(cz + 1).min(t.nz - 1) {
                    for x in cx.saturating_sub(1)..=(cx + 1).min(t.nx - 1) {
                        let i = z * t.nx + x;
                        for &k in
                            &t.cell_tris[t.cell_start[i] as usize..t.cell_start[i + 1] as usize]
                        {
                            if !first.contains(&k) {
                                first.push(k);
                            }
                        }
                    }
                }
                assert_eq!(*near, first);
            }
        }
    }

    #[test]
    fn a_goal_without_a_face_still_allows_a_partial_search() {
        let t = squares(&[(0, 0), (1, 0), (2, 0)]);
        let (a, b) = ([0.5, 0.0, 0.5], [4.0, 0.0, 0.5]);
        for partial in [false, true] {
            let rules = Rules { partial, ..SEARCH };
            assert_eq!(
                t.chain(0, a, NONE, b, 0, rules),
                chain_fresh(&t, 0, a, NONE, b, 0, rules)
            );
        }
    }

    /// The A*'s arrays kept on the thread from one search to the next give each search what fresh arrays give it, to the bit, whatever
    /// searched before it and however far: on the test meshes, and on the stage's mesh where this machine has it, every rule the walkers have
    #[test]
    fn the_searchs_kept_arrays_give_what_fresh_ones_do() {
        let mut meshes = vec![
            squares(&[(0, 0), (1, 0), (1, 1), (1, 2), (5, 5)]),
            squares(&[(0, 0), (1, 0), (2, 0), (5, 0)]),
        ];
        // More than a hundred faces with two islands, including equal-distance entries.
        let mut cells: Vec<_> = (0..12).flat_map(|z| (0..12).map(move |x| (x, z))).collect();
        cells.extend((0..12).map(|z| (14, z)));
        cells.push((-2, 5));
        meshes.push(squares(&cells));
        meshes.extend(derived());
        let rules = [
            SEARCH,
            Rules {
                partial: true,
                ..SEARCH
            },
            Rules {
                table: false,
                flooded: true,
                links: false,
                large: true,
                partial: true,
            },
        ];
        let mut seed = 0x9e37_79b9_7f4a_7c15u64;
        let mut searched = 0;
        for t in &meshes {
            let places = places_over(t, 600, &mut seed);
            let on: Vec<(u32, [f32; 3])> = places.iter().filter_map(|p| t.face_at(*p)).collect();
            for (i, a) in on.iter().enumerate() {
                let b = on[(i * 7 + 3) % on.len()];
                for (r, rules) in rules.iter().enumerate() {
                    let tide = (i + r) as u8 % 3;
                    let kept = t.chain(a.0, a.1, b.0, b.1, tide, *rules);
                    let fresh = chain_fresh(t, a.0, a.1, b.0, b.1, tide, *rules);
                    let bits = |c: &Option<(Vec<u32>, [f32; 3])>| {
                        c.as_ref().map(|(e, p)| (e.clone(), p.map(f32::to_bits)))
                    };
                    assert_eq!(
                        bits(&kept),
                        bits(&fresh),
                        "{i}: {a:?} to {b:?} by {rules:?}"
                    );
                    searched += 1;
                }
            }
        }
        assert!(searched > 1000, "{searched}");
    }

    /// The edges' ways out worked out once are those worked out on the spot, and a mesh changed after it was made is searched by its edges
    /// as they are (a test's mesh, whose exits were worked out for fewer edges)
    #[test]
    fn the_kept_exits_are_the_exits_worked_out() {
        let mut meshes = vec![squares(&[(0, 0), (1, 0), (1, 1), (1, 2), (5, 5)])];
        meshes.extend(derived());
        for t in &meshes {
            assert_eq!(t.exits.len(), t.edges.len());
            for k in 0..t.edges.len() as u32 {
                assert_eq!(t.exits[k as usize], t.exit_of(k), "edge {k}");
            }
        }
        // A link added after the mesh was made: the search goes by it, as by one made with the mesh
        let mut t = squares(&[(0, 0), (3, 0)]);
        let ledge = t.edges[1];
        t.edges.push(Edge {
            a: ledge.a,
            b: ledge.b,
            opposite_edge: 7,
            opposite_face: 1,
            flags: EDGE_USER,
            cost: f32::INFINITY,
        });
        t.faces[0].first_user = 8;
        t.faces[0].users = 1;
        let added = t.way([0.5, 0.0, 0.5], [3.5, 0.0, 0.5], 0, SEARCH);
        t.index();
        let made = t.way([0.5, 0.0, 0.5], [3.5, 0.0, 0.5], 0, SEARCH);
        assert!(added.is_some());
        assert_eq!(
            added.map(|w| (w.points, w.length.to_bits())),
            made.map(|w| (w.points, w.length.to_bits()))
        );
    }

    /// A kept table's faces of places and ways ([`FACES`], [`WAYS`]) are those worked out, to the bit, asked once or again, with the slots
    /// of other places written between, and its ways after their table was emptied at its most
    #[test]
    fn a_kept_tables_faces_and_ways_are_those_worked_out() {
        let Some(mut t) =
            derived().or_else(|| Some(squares(&[(0, 0), (1, 0), (1, 1), (1, 2), (5, 5)])))
        else {
            return;
        };
        // This thread's kept answers are this table's alone while the test runs
        FACES.with(|f| f.borrow_mut().clear());
        NEAREST.with_borrow_mut(Vec::clear);
        WAYS.with(|w| w.borrow_mut().clear());
        t.kept = true;
        let mut seed = 0x2545_f491_4f6c_dd1du64;
        let places = places_over(&t, 3 * FACES_KEPT, &mut seed);
        for round in 0..2 {
            for p in &places {
                let bits = |f: Option<(u32, [f32; 3])>| f.map(|(k, q)| (k, q.map(f32::to_bits)));
                assert_eq!(bits(t.nearest(*p)), bits(t.nearest_worked(*p)));
                assert_eq!(
                    bits(t.face_at(*p)),
                    bits(t.face_worked(*p)),
                    "round {round} {p:?}"
                );
            }
        }
        let way_bits = |w: Option<Way>| {
            w.map(|w| {
                (
                    w.points
                        .iter()
                        .map(|p| p.map(f32::to_bits))
                        .collect::<Vec<_>>(),
                    w.length.to_bits(),
                    w.lookups,
                    true,
                )
            })
        };
        let table = Rules {
            table: true,
            ..SEARCH
        };
        for round in 0..2 {
            for (i, a) in places.iter().take(400).enumerate() {
                let b = places[(i * 13 + 5) % places.len()];
                for (rules, finish) in [(SEARCH, true), (table, true), (table, false)] {
                    let tide = i as u8 % 3;
                    assert_eq!(
                        way_bits(t.way_to(*a, b, tide, rules, finish)),
                        way_bits(t.way_worked(*a, b, tide, rules, finish)),
                        "round {round}: {a:?} to {b:?}"
                    );
                }
            }
            if round == 0 {
                // As full as it is kept to: emptied and filled again, the same ways
                WAYS.with(|w| {
                    let mut w = w.borrow_mut();
                    while w.len() < WAYS_KEPT {
                        let k = w.len() as u32;
                        w.insert(
                            WayKey {
                                ends: [[k, 0, 0], [0; 3]],
                                tide: 9,
                                rules: 0,
                                finish: false,
                            },
                            None,
                        );
                    }
                });
            }
        }
        FACES.with(|f| f.borrow_mut().clear());
        NEAREST.with_borrow_mut(Vec::clear);
        WAYS.with(|w| w.borrow_mut().clear());
    }
}
