//! The game's own way for what walks after the feet, from its navigation data: the stage's Havok navmesh and its NavTables,
//! one per tide (as the external analysis described it, 11-07; S there unless said).
//!
//! A lesser Salmonid (Chum, Cohock, Smallfry: `IsUseNavTableCharacter`) walks by the tide's table: the face it stands on and the
//! face its goal stands on give a prefix of at most [`TABLE_POINTS`] points (its first left out where the second is straight on),
//! walked to the last and then looked up again from there; within [`NEAR_GOAL`] of the goal in XZ, or where the table has no usable prefix, Havok's own search over the mesh
//! takes over (`7101d8d8c0`). The rest that walk go by that search alone. Here the search is an A* over the mesh's faces through
//! their shared edges' midpoints, the off-mesh links one way as the mesh has them, each face's length counting [`FLOODED_COST`]
//! times on faces under the tide's water (fitted to the tables' own scores, below), and the funnel pulled through the edges:
//! an estimate of the game's, whose edge filter and cost callback are not all known (C).
//!
//! Over 422 kept jobs (F, 11-07, `examples/walker_ways.rs`): a lesser Salmonid below the feet by the basket, the feet still until
//! it got to them, walked 25.1 units at the median; this way's length is off by 1.29 at the median (3.57 at the 90th, 97% within a
//! fifth), the grid's by 3.15 where it had one at all (13%), a straight line by 5.05. A way costs 0.9 us at the median and 3.7 at
//! the 99th, the grid's 820 and 1280.
//!
//! The file is derived from the game (`derive_navtable.py` beside the weapons' table, never in a repository), so without it the
//! bot runs as before ([`stands::walker_way`](crate::stands::walker_way) on the grid).

use crate::geom::{dist, flat};
use alloc::collections::BinaryHeap;
use anyhow::{Context, Result, bail, ensure};
use core::cmp::Ordering;
use std::sync::OnceLock;

/// A table's prefix has at most this many points (S: every count in the three tables is 0 to 5)
pub const TABLE_POINTS: usize = 5;
/// Within this of the goal in XZ, and the goal at or above the water less [`NEAR_WATER`], the walker goes by the search, not the
/// table (S: `7101d8d8c0`)
pub const NEAR_GOAL: f32 = 15.0;
pub const NEAR_WATER: f32 = 1.0;
/// A face's length counts this many times while the tide's water covers it: the tables' scores are the search's cost so (fitted,
/// 11-07: over 120 x 456 face pairs, the table's score over the search's cost is 0.96 at the median, 0.92 to 1.00 for the middle
/// half, at high tide with this on the faces of area bit 26 and 1 to 102 without it; 0.95 and 0.83 to 1.10 at low and mid with it
/// on area bit 27, 5.7 at the median without it)
pub const FLOODED_COST: f32 = 100.0;
/// The faces' area bits under water at each tide, low, mid, high: Low and Mid's tables are byte for byte the same (S), and area
/// bit 27's faces are all below 6.2 high, bit 26's below 14.8 (S, the mesh)
const FLOODED: [u32; 3] = [1 << 27, 1 << 27, 1 << 26];
/// A point is on a face within this much of it (G: Codex took 0.75 for walkers' feet; the feet in the air or on a wall's top a
/// little more)
pub const FACE_NEAR: f32 = 2.0;
/// How many table lookups one way may take before the search finishes it (G: a prefix is 3 to 20 units)
const LOOKUPS: usize = 40;
/// An edge's flags: a user edge (an off-mesh link), and one blocked (S: Havok's `EDGE_USER`, `EDGE_BLOCKED`; the 47 links' pairs
/// are each one way open, 2.2 to 2.5 its cost, and the other way blocked)
const EDGE_USER: u8 = 0x10;
const EDGE_BLOCKED: u8 = 0x20;
const NONE: u32 = u32::MAX;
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
    let _ = LOADED.set(table);
    Ok(said)
}

/// The loaded file when it is of this stage, by `state::stages`
pub fn loaded(stage: u8) -> Option<&'static NavTable> {
    let t = LOADED.get()?;
    (gameplay_data::state::stages().get(usize::from(stage)) == Some(&t.stage.as_str())).then_some(t)
}

/// Whether a kind walks by the tables: Chum, Cohock and Smallfry (S: `CoopEnemySakelienZako`, `IsUseNavTableCharacter`)
pub fn uses_table(kind: u8) -> bool {
    kind <= 2
}

/// Whether a kind walks the mesh, as its ways over the bot's kept jobs say (F, 11-07, `examples/walker_ways.rs`: the median error of
/// the heading over ten presents, straight for the feet against this module's way: lesser 33.9 and 13.9 degrees far, 19.1 and 15.5
/// within [`NEAR_GOAL`]; Scrapper 23.2 and 11.0 far, 12.9 and 9.5 near; Steelhead 21.1 and 11.6 far. Maws go straight, 0.3 and 24.1,
/// as do Flipper-Floppers, 6.5 and 24.4: theirs is not a ground way)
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
    /// A prefix's first point skipped where its second is straight on
    pub probe: bool,
}

impl Rules {
    /// As the game has them for a kind, as far as known: none for a kind that does not walk the mesh
    pub fn of(kind: u8) -> Option<Self> {
        walks_the_mesh(kind).then_some(Rules {
            table: uses_table(kind),
            flooded: true,
            links: true,
            probe: true,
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
    /// Whether the search finished it
    pub searched: bool,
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

/// One NavTable, as the game loads it: a u32 the mesh's size, a u32 `n`, `n` face ids, `n * n` scores, `n * n` counts, then
/// each pair's points in pair order, 9 bytes a point: per axis two bytes of magnitude and one of sign, `sign * m / 65535 * 256`
/// (S: `7101e00360`)
struct Table {
    /// Bit 0 low, 1 mid, 2 high
    tides: u8,
    raw: Vec<u8>,
    n: usize,
    /// Each face's first slot, [`u16::MAX`] for none (S: 456 slots, 455 faces, face 257 twice with the same rows)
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
    tables: Vec<Table>,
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
#[derive(Clone, Copy)]
struct Came {
    face: u32,
    edge: u32,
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
            tables,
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
        self.cell_start = Vec::with_capacity(lists.len() + 1);
        self.cell_tris.clear();
        for l in &lists {
            self.cell_start.push(self.cell_tris.len() as u32);
            self.cell_tris.extend_from_slice(l);
        }
        self.cell_start.push(self.cell_tris.len() as u32);
    }

    fn cell_of(&self, p: [f32; 3]) -> (usize, usize) {
        let x = ((p[0] - self.x0) / CELL).max(0.0) as usize;
        let z = ((p[2] - self.z0) / CELL).max(0.0) as usize;
        (x.min(self.nx - 1), z.min(self.nz - 1))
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
        if !p.iter().all(|v| v.is_finite()) {
            return None;
        }
        let (x, z) = self.cell_of(p);
        let cell = z * self.nx + x;
        let mut best: Option<(f32, u32, [f32; 3])> = None;
        for &i in
            &self.cell_tris[self.cell_start[cell] as usize..self.cell_start[cell + 1] as usize]
        {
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
            if d <= FACE_NEAR && best.is_none_or(|b| d < b.0) {
                best = Some((d, face, q));
            }
        }
        best.map(|(_, f, q)| (f, q))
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

    /// A walker's way from where it stands to its goal at a tide, as the game finds it: the table's prefixes while far, the search
    /// near and where the table has none. None where either end is off the mesh or the search finds no way
    pub fn way(&self, from: [f32; 3], to: [f32; 3], tide: u8, rules: Rules) -> Option<Way> {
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
                // The same face: the goal itself (S: `T+0x1b1`)
                if face == goal_face {
                    way.length += dist(at, to);
                    way.points.push(to);
                    return Some(way);
                }
                if !table.prefix(face, goal_face, &mut prefix) || prefix.is_empty() {
                    break;
                }
                // A prefix shorter than twice its segments is not taken (S: the native consumer)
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
                // Where the second point is straight on from where it stands, the first is not gone to (S: the native follower's
                // short direct probe against the second point; the tables' prefixes start where the face's own way does, which for a
                // large face can be behind the walker: F, a Chum's prefix out of face 257 first 4.7 back west)
                let skip = rules.probe && prefix.len() >= 2 && self.straight(face, at, prefix[1]);
                for &p in &prefix[usize::from(skip)..] {
                    way.length += dist(at, p);
                    way.points.push(p);
                    at = p;
                }
                way.lookups += 1;
            }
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
        way.searched = true;
        if way.points.len() == before {
            way.points.push(goal);
        }
        Some(way)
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
        g[from_face as usize] = 0.0;
        entry[from_face as usize] = from;
        open.push(Open {
            score: dist(from, to),
            face: from_face,
        });
        let mut best = f32::MAX;
        while let Some(Open { score, face }) = open.pop() {
            if score >= best {
                break;
            }
            let fi = face as usize;
            let here = entry[fi];
            if score > g[fi] + dist(here, to) + 1e-3 {
                continue;
            }
            let cost = self.face_cost(face, tide, rules);
            if face == to_face {
                best = best.min(g[fi] + dist(here, to) * cost);
                continue;
            }
            let f = self.faces[fi];
            let users = if rules.links {
                f.first_user..f.first_user + u32::from(f.users)
            } else {
                0..0
            };
            for k in (f.first..f.first + u32::from(f.edges)).chain(users) {
                let e = self.edges[k as usize];
                if e.opposite_face == NONE || e.flags & EDGE_BLOCKED != 0 {
                    continue;
                }
                let o = e.opposite_face as usize;
                let at = mid(self.verts[e.a as usize], self.verts[e.b as usize]);
                let (land, hop) = if e.flags & EDGE_USER != 0 {
                    let Some(back) = self.edges.get(e.opposite_edge as usize) else {
                        continue;
                    };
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
                let t = g[fi] + dist(here, at) * cost + hop;
                if t < g[o] {
                    g[o] = t;
                    entry[o] = land;
                    came[o] = Came { face, edge: k };
                    open.push(Open {
                        score: t + dist(land, to),
                        face: o as u32,
                    });
                }
            }
        }
        if best == f32::MAX {
            return None;
        }
        // The faces' chain back from the goal, then the funnel through its edges, broken at each link
        let mut chain = Vec::new();
        let mut face = to_face;
        while face != from_face {
            let c = came[face as usize];
            chain.push(c.edge);
            face = c.face;
        }
        chain.reverse();
        let first = out.len();
        let mut start = from;
        let mut portals: Vec<([f32; 3], [f32; 3])> = Vec::new();
        let mut face = from_face;
        for &k in &chain {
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
        Some(length)
    }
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

#[cfg(test)]
mod tests {
    use super::*;

    /// A mesh of squares on a grid of `cells` (x, z), each a face, no tables
    fn squares(cells: &[(i32, i32)]) -> NavTable {
        let mut verts = Vec::new();
        let mut index = std::collections::HashMap::new();
        let mut vert = |x: i32, z: i32, verts: &mut Vec<[f32; 3]>| {
            *index.entry((x, z)).or_insert_with(|| {
                verts.push([x as f32, 0.0, z as f32]);
                (verts.len() - 1) as u32
            })
        };
        let mut faces = Vec::new();
        let mut edges: Vec<Edge> = Vec::new();
        for &(x, z) in cells {
            let ring = [(x, z), (x + 1, z), (x + 1, z + 1), (x, z + 1)];
            let first = edges.len() as u32;
            for k in 0..4 {
                let (a, b) = (ring[k], ring[(k + 1) % 4]);
                edges.push(Edge {
                    a: vert(a.0, a.1, &mut verts),
                    b: vert(b.0, b.1, &mut verts),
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
            tables: Vec::new(),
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

    const SEARCH: Rules = Rules {
        table: false,
        flooded: true,
        links: true,
        probe: true,
    };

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
    fn the_tables_read_as_codex_read_them() {
        let Some(t) = derived() else { return };
        assert_eq!((t.faces.len(), t.links()), (604, 47));
        // Mid-tide face 200 to face 479: four points near x = -3.4, rising from 11.63 to 13.91 (Codex, 11-07)
        let mut p = Vec::new();
        assert!(t.table(1).unwrap().prefix(200, 479, &mut p));
        assert_eq!(p.len(), 4);
        assert!((p[0][0] + 3.38677).abs() < 1e-4 && (p[0][1] - 11.62518).abs() < 1e-4);
        assert!((p[3][1] - 13.91037).abs() < 1e-4);
    }

    #[test]
    fn a_far_way_takes_the_table_then_the_search() {
        let Some(t) = derived() else { return };
        // Job 000056's Chum, west of the player and going west first (Codex, 11-07)
        let (from, to) = ([-60.22, 15.20, -7.83], [-17.57, 15.58, -4.14]);
        let w = t.way(from, to, 2, Rules::of(0).unwrap()).unwrap();
        assert!(w.lookups >= 1 && w.searched, "{w:?}");
        assert!(w.points[0][0] < from[0], "{w:?}");
        assert!(w.length >= dist(from, to), "{w:?}");
    }
}
