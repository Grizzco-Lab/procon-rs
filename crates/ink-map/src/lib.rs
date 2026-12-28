//! Who holds the ink at any place of Splatoon 3's stage (11.3.0, Salmon Run), from the game's own paint map.
//!
//! The game keeps the ink in a GPU texture, an atlas of its surfaces: the patched emulator's texture socket
//! (`tools/emulator/README.md`, "The GPU's textures") hands it over, and [`Reader`] finds it from guest memory and
//! asks about once a second. Each surface is a [`Chart`], a projection of the stage's collision onto a plane and a
//! place in the atlas. The charts are in world coordinates, so a painted texel is a place on the stage; [`InkMap`] is
//! one reading of the atlas with the floors laid out as a grid over the stage.
//!
//! A Fish Stick's column moves, so it is no surface of the atlas: each has a texture of its own, [`ColumnInk`].
//!
//! Measured against `under_feet` on Spawning Grounds: the red channel is ours, the green the enemy's; the atlas's rows
//! run against the charts' V. The offsets and those findings are for this version of the game only.

extern crate alloc;

mod guest;
mod journal;
mod reader;

pub use guest::live_seed;
pub use journal::{Journal, Writer};
pub use reader::Reader;

use alloc::sync::Arc;
use alloc::vec::Vec;

/// A channel holds a texel from this score up (the game's alpha test, 0.3 of 255)
const HOLDS: u8 = 77;
/// A grid cell's side, world units: what the bot's terrain uses
const CELL: f32 = 0.5;
/// Half the grid's side in world units: every stage's floors fit in plus or minus this
const HALF: f32 = 128.0;
/// The grid's side in cells
const SIDE: usize = 512;
/// A cell is held with this many texels of a side in it, of the 16 a floor's chart has there: a quarter, what agreed
/// best with the feet on steps onto new cells
const CELL_TEXELS: u16 = 4;
/// A chart with a normal's y from this up is a floor to the grid: the steepest face a player stands on has 0.79, the
/// charts' slopes 0.83, their walls 0
const FLOOR_NORMAL: f32 = 0.5;
/// How far off a chart's plane a point may lie and still be on it, world units
const PLANE_MARGIN: f32 = 0.6;
/// A chart's normal and a surface's must agree this far (the charts come in steps of 45 degrees)
const FACING: f32 = 0.5;

/// Who holds a place
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Owner {
    /// Our ink
    Ours,
    /// The enemy's
    Enemy,
    /// No ink, on a surface the map has
    Bare,
    /// The map has no surface there
    Unknown,
}

/// A job's colours of the ink, red, green and blue, as the game's team colours hold them: it draws them per job
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Colours {
    /// The players'
    pub ours: [u8; 3],
    /// The Salmonids'
    pub enemy: [u8; 3],
}

impl Colours {
    /// The bytes of a team's colour in guest memory: four `f32`, the last its alpha
    pub(crate) const TEAM_BYTES: usize = 16;

    /// From the two teams' colours in guest memory; `None` where they are not colours yet (before a job's scene)
    pub(crate) fn from_guest(ours: &[u8], enemy: &[u8]) -> Option<Self> {
        let colour = |bytes: &[u8]| -> Option<[u8; 3]> {
            let channel = |i: usize| {
                let value = f32_at(bytes, i * 4);
                (0.0..=1.0)
                    .contains(&value)
                    .then(|| (value * 255.0).round() as u8)
            };
            channel(3)?;
            Some([channel(0)?, channel(1)?, channel(2)?])
        };
        let (ours, enemy) = (colour(ours)?, colour(enemy)?);
        (ours != enemy).then_some(Self { ours, enemy })
    }
}

/// A paint surface: its plane and where it lies in the atlas
#[derive(Clone, Debug)]
pub struct Chart {
    /// U, V and the normal, world coordinates
    axes: [[f32; 3]; 3],
    /// Least of a point's U, V and height over the plane
    low: [f32; 3],
    /// Most of them
    high: [f32; 3],
    /// (U, V) less their centre to atlas coordinates, as two rows of three
    affine: [f32; 6],
}

fn dot(a: [f32; 3], b: [f32; 3]) -> f32 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

fn cross(a: [f32; 3], b: [f32; 3]) -> [f32; 3] {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}

/// U, V and the normal of a projection code, the game's own rule
fn axes_of(code: u8) -> [[f32; 3]; 3] {
    use core::f32::consts::{FRAC_PI_4, PI};
    if code >= 42 {
        return [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]];
    }
    let theta = if code <= 39 {
        (code & 7) as f32 * FRAC_PI_4
    } else {
        -FRAC_PI_4
    };
    if code < 8 {
        return [
            [theta.cos(), 0.0, -theta.sin()],
            [-theta.sin(), 0.0, -theta.cos()],
            [0.0, 1.0, 0.0],
        ];
    }
    let mode = (code >> 3) as i32 + 1;
    let phi = match code {
        40 => 0.0,
        41 => PI,
        _ => {
            FRAC_PI_4
                * match mode {
                    2 => 0.75,
                    3 => 1.25,
                    m => (m - 2) as f32,
                }
        }
    };
    let n = [theta.sin() * phi.sin(), phi.cos(), theta.cos() * phi.sin()];
    let length = n[2].hypot(n[0]);
    let u = if length > 1e-6 {
        [n[2] / length, 0.0, -n[0] / length]
    } else {
        [1.0, 0.0, 0.0]
    };
    [u, cross(n, u), n]
}

fn f32_at(bytes: &[u8], at: usize) -> f32 {
    f32::from_le_bytes(bytes[at..at + 4].try_into().expect("four bytes"))
}

impl Chart {
    /// The bytes a record's fields are read from: up to its code
    pub(crate) const RECORD_BYTES: usize = 0x55;
    /// The offset of the pointer to a record's affine transform
    pub(crate) const RECORD_AFFINE: usize = 0x18;
    /// The transform's bytes
    pub(crate) const AFFINE_BYTES: usize = 24;

    /// From a surface record and its transform, as guest memory holds them
    pub(crate) fn from_guest(record: &[u8], affine: &[u8]) -> Self {
        let triple = |at| {
            [
                f32_at(record, at),
                f32_at(record, at + 4),
                f32_at(record, at + 8),
            ]
        };
        Self {
            axes: axes_of(record[0x54]),
            low: triple(0x3c),
            high: triple(0x48),
            affine: core::array::from_fn(|i| f32_at(affine, i * 4)),
        }
    }

    fn centre(&self) -> [f32; 2] {
        [
            (self.low[0] + self.high[0]) / 2.0,
            (self.low[1] + self.high[1]) / 2.0,
        ]
    }

    fn is_floor(&self) -> bool {
        self.axes[2][1] >= FLOOR_NORMAL
    }

    /// Whether a point lies in the chart's bounds, its height within [`PLANE_MARGIN`]
    fn holds(&self, q: [f32; 3]) -> bool {
        (0..2).all(|i| self.low[i] <= q[i] && q[i] <= self.high[i])
            && self.low[2] - PLANE_MARGIN <= q[2]
            && q[2] <= self.high[2] + PLANE_MARGIN
    }

    /// The atlas's column and row of a point of the plane
    fn texel(&self, u: f32, v: f32, width: usize, height: usize) -> Option<(usize, usize)> {
        let c = self.centre();
        let a = &self.affine;
        let (du, dv) = (u - c[0], v - c[1]);
        let tu = a[0] * du + a[1] * dv + a[2];
        let tv = a[3] * du + a[4] * dv + a[5];
        let column = (tu * width as f32).floor();
        let row = height as f32 - 1.0 - (tv * height as f32).floor();
        ((0.0..width as f32).contains(&column) && (0.0..height as f32).contains(&row))
            .then_some((column as usize, row as usize))
    }

    /// The atlas's rectangle of this chart: columns, then rows, end exclusive
    fn rectangle(&self, width: usize, height: usize) -> ([usize; 2], [usize; 2]) {
        let (mut columns, mut rows) = ([usize::MAX, 0], [usize::MAX, 0]);
        for u in [self.low[0], self.high[0]] {
            for v in [self.low[1], self.high[1]] {
                if let Some((column, row)) = self.texel(u, v, width, height) {
                    columns = [columns[0].min(column), columns[1].max(column + 1)];
                    rows = [rows[0].min(row), rows[1].max(row + 1)];
                }
            }
        }
        (columns, rows)
    }

    /// The atlas's rectangle of what of this chart lies in a square of the world, x and z from and to: columns, then rows, end
    /// exclusive. None for a chart that is no floor or does not meet it. A floor's U and V are taken at its middle height
    pub(crate) fn rectangle_in(
        &self,
        square: [f32; 4],
        width: usize,
        height: usize,
    ) -> Option<([usize; 2], [usize; 2])> {
        if !self.is_floor() {
            return None;
        }
        let n = (self.low[2] + self.high[2]) / 2.0;
        let up = self.axes[2];
        let (mut low, mut high) = ([f32::MAX; 2], [f32::MIN; 2]);
        for x in [square[0], square[2]] {
            for z in [square[1], square[3]] {
                let y = (n - up[0] * x - up[2] * z) / up[1];
                let q = [x, y, z];
                for i in 0..2 {
                    let w = dot(self.axes[i], q);
                    low[i] = low[i].min(w);
                    high[i] = high[i].max(w);
                }
            }
        }
        let (low, high) = (
            [low[0].max(self.low[0]), low[1].max(self.low[1])],
            [high[0].min(self.high[0]), high[1].min(self.high[1])],
        );
        if low[0] >= high[0] || low[1] >= high[1] {
            return None;
        }
        let (mut columns, mut rows) = ([usize::MAX, 0], [usize::MAX, 0]);
        for u in [low[0], high[0]] {
            for v in [low[1], high[1]] {
                let (column, row) = self.texel(u, v, width, height)?;
                columns = [columns[0].min(column), columns[1].max(column + 1)];
                rows = [rows[0].min(row), rows[1].max(row + 1)];
            }
        }
        Some((columns, rows))
    }

    /// The part of this chart's atlas rectangle ([`Chart::rectangle`]) whose texels' middles can lie over a square of the world, x and z
    /// from and to, as [`Chart::world_of`] places them, a texel more on every side: none for a chart that is no floor or does not meet
    /// it. Unlike [`Chart::rectangle_in`], not held to the chart's bounds, so it has every texel a full reading counts there
    fn rectangle_over(
        &self,
        square: [f32; 4],
        width: usize,
        height: usize,
    ) -> Option<([usize; 2], [usize; 2])> {
        if !self.is_floor() {
            return None;
        }
        let n = (self.low[2] + self.high[2]) / 2.0;
        let up = self.axes[2];
        let c = self.centre();
        let a = &self.affine;
        let (mut columns, mut rows) = ([f32::MAX, f32::MIN], [f32::MAX, f32::MIN]);
        for x in [square[0], square[2]] {
            for z in [square[1], square[3]] {
                let q = [x, (n - up[0] * x - up[2] * z) / up[1], z];
                let (du, dv) = (dot(self.axes[0], q) - c[0], dot(self.axes[1], q) - c[1]);
                let column = (a[0] * du + a[1] * dv + a[2]) * width as f32;
                let row = height as f32 - (a[3] * du + a[4] * dv + a[5]) * height as f32;
                columns = [columns[0].min(column), columns[1].max(column)];
                rows = [rows[0].min(row), rows[1].max(row)];
            }
        }
        let (whole_columns, whole_rows) = self.rectangle(width, height);
        let clamp = |v: f32, range: [usize; 2]| (v.max(0.0) as usize).clamp(range[0], range[1]);
        let columns = [
            clamp(columns[0].floor() - 1.0, whole_columns),
            clamp(columns[1].floor() + 2.0, whole_columns),
        ];
        let rows = [
            clamp(rows[0].floor() - 1.0, whole_rows),
            clamp(rows[1].floor() + 2.0, whole_rows),
        ];
        (columns[0] < columns[1] && rows[0] < rows[1]).then_some((columns, rows))
    }

    /// The world's x and z of a texel's middle, on the chart's middle height
    fn world_of(
        &self,
        column: usize,
        row: usize,
        width: usize,
        height: usize,
    ) -> Option<(f32, f32)> {
        let a = &self.affine;
        let determinant = a[0] * a[4] - a[1] * a[3];
        if determinant.abs() < 1e-12 {
            return None;
        }
        let tu = (column as f32 + 0.5) / width as f32 - a[2];
        let tv = 1.0 - (row as f32 + 0.5) / height as f32 - a[5];
        let c = self.centre();
        let u = (a[4] * tu - a[1] * tv) / determinant + c[0];
        let v = (a[0] * tv - a[3] * tu) / determinant + c[1];
        let n = (self.low[2] + self.high[2]) / 2.0;
        let [ax_u, ax_v, ax_n] = self.axes;
        Some((
            u * ax_u[0] + v * ax_v[0] + n * ax_n[0],
            u * ax_u[2] + v * ax_v[2] + n * ax_n[2],
        ))
    }
}

/// A texel's holder, from its two scores: a tie goes to us, ties being rare
fn holder(red: u8, green: u8) -> Owner {
    if red >= HOLDS && red >= green {
        Owner::Ours
    } else if green >= HOLDS {
        Owner::Enemy
    } else {
        Owner::Bare
    }
}

/// The grid's cell of a place, none off the grid
fn cell_of(x: f32, z: f32) -> Option<usize> {
    let line = |v: f32| {
        // Within the grid the cast is the floor
        let i = (v + HALF) / CELL;
        (0.0..SIDE as f32).contains(&i).then_some(i as usize)
    };
    Some(line(z)? * SIDE + line(x)?)
}

/// A column's texels a unit of its height (the game's: 8 to the unit of an object's paint)
const COLUMN_TEXELS: f32 = 8.0;
/// How far under its axis's foot the column's texture starts: the Fish Stick's `PillarOffsetY`
const COLUMN_BELOW: f32 = 2.0;
/// The texture's rows of each side of the column, by the side's way off the Fish Stick's forward: on it, a quarter turn round
/// from it toward world z from x, behind it, and the other
const COLUMN_FACES: [[usize; 2]; 4] = [[415, 452], [526, 564], [264, 302], [652, 690]];
/// Texels of a line across a side that make a lane a squid swims up: under this it is a splash (G)
const COLUMN_LANE: usize = 6;
/// Lines of a lane missing that a swim goes over all the same, texels: a sixth of a unit
const COLUMN_GAP: usize = 2;

/// What a side of a column holds, going up it, units over its axis's foot
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SideInk {
    /// The lowest height, from where it was asked, that does not hold our ink; the top asked for when it all does
    pub from: f32,
    /// Where ours goes on again above that and stays to the top; the top asked for when it does not
    pub to: f32,
}

/// One reading of a Fish Stick's paint: RG8, a column of the texture for every eighth of a unit of its height, its rows round it
#[derive(Clone)]
pub struct ColumnInk {
    /// Its number among the pool's records, as the rows number them
    pub record: u16,
    /// The frame last presented when it was read
    pub f: u64,
    pub(crate) width: usize,
    pub(crate) height: usize,
    pub(crate) pixels: Vec<u8>,
}

impl ColumnInk {
    /// For a test: a Fish Stick's texture with one side holding our ink between two heights
    pub fn painted(record: u16, f: u64, side: usize, from: f32, to: f32) -> Self {
        let (width, height) = (184, 736);
        let mut pixels = alloc::vec![0_u8; width * height * 2];
        let [low, high] = COLUMN_FACES[side];
        for row in low..high {
            for x in texel_of(from)..texel_of(to).min(width) {
                pixels[(row * width + x) * 2] = 255;
            }
        }
        Self {
            record,
            f,
            width,
            height,
            pixels,
        }
    }

    /// Whether a height of a side holds a lane of ours
    fn lane_at(&self, side: usize, x: usize) -> bool {
        let [low, high] = COLUMN_FACES[side];
        if x >= self.width || high > self.height {
            return false;
        }
        (low..high)
            .filter(|row| {
                let at = (row * self.width + x) * 2;
                holder(self.pixels[at], self.pixels[at + 1]) == Owner::Ours
            })
            .count()
            >= COLUMN_LANE
    }

    /// What a side holds between two heights over the axis's foot
    pub fn side(&self, side: usize, from: f32, to: f32) -> SideInk {
        let (first, last) = (texel_of(from), texel_of(to));
        let mut gap = 0;
        let mut low = last;
        for x in first..last {
            if self.lane_at(side, x) {
                gap = 0;
            } else {
                gap += 1;
                if gap > COLUMN_GAP {
                    low = x + 1 - gap;
                    break;
                }
            }
        }
        if low >= last {
            return SideInk { from: to, to };
        }
        let mut gap = 0;
        let mut high = last;
        for x in (low..last).rev() {
            if self.lane_at(side, x) {
                gap = 0;
                high = x;
            } else {
                gap += 1;
                if gap > COLUMN_GAP {
                    break;
                }
            }
        }
        // None of it above the gap holds: `high` never left the top
        SideInk {
            from: height_of(low),
            to: height_of(high).min(to),
        }
    }
}

/// A column of the texture, of a height over the axis's foot
fn texel_of(height: f32) -> usize {
    ((height + COLUMN_BELOW) * COLUMN_TEXELS).max(0.0) as usize
}

/// A height over the axis's foot, of a column of the texture
fn height_of(x: usize) -> f32 {
    x as f32 / COLUMN_TEXELS - COLUMN_BELOW
}

/// Which side of a column a way out of its axis lies on, and that side's way out, from the Fish Stick's forward
pub fn column_side(forward: [f32; 2], way: [f32; 2]) -> usize {
    use core::f32::consts::{FRAC_PI_2, TAU};
    let off = way[1].atan2(way[0]) - forward[1].atan2(forward[0]);
    (off.rem_euclid(TAU) / FRAC_PI_2).round() as usize % 4
}

/// The way out of a side of a column
pub fn side_way(forward: [f32; 2], side: usize) -> [f32; 2] {
    match side % 4 {
        0 => forward,
        1 => [-forward[1], forward[0]],
        2 => [-forward[0], -forward[1]],
        _ => [forward[1], -forward[0]],
    }
}

/// One reading of the paint atlas
pub struct InkMap {
    /// The frame last presented when it was read, as guest memory and the rows number them
    pub f: u64,
    /// The reader's count of its readings, rectangles read again included, from 1: what a [`Journal`] knows it by; 0 for one made
    /// elsewhere
    pub n: u64,
    /// That frame's present time on `CLOCK_MONOTONIC`, in ns
    pub t_ns: u64,
    /// The job's colours of the ink, when the game holds them
    pub colours: Option<Colours>,
    /// Each Fish Stick standing
    pub columns: Vec<ColumnInk>,
    width: usize,
    height: usize,
    /// Two bytes a texel, red and green, as the full reading had them
    pixels: Arc<Vec<u8>>,
    charts: Arc<Vec<Chart>>,
    /// Who holds each cell of the floors, by [`Owner`]'s order
    cells: Vec<Owner>,
    /// The frame each cell's word was read at: a rectangle read since the full reading has its own
    cell_f: Vec<u32>,
}

impl InkMap {
    /// Lay a reading of the atlas out as the grid
    pub fn new(
        f: u64,
        t_ns: u64,
        width: usize,
        height: usize,
        pixels: Vec<u8>,
        charts: Arc<Vec<Chart>>,
    ) -> Self {
        let mut ours = alloc::vec![0_u16; SIDE * SIDE];
        let mut enemy = alloc::vec![0_u16; SIDE * SIDE];
        let mut cells = alloc::vec![Owner::Unknown; SIDE * SIDE];
        for chart in charts.iter().filter(|c| c.is_floor()) {
            chart.cover(width, height, &mut cells);
            let (columns, rows) = chart.rectangle(width, height);
            for row in rows[0]..rows[1] {
                let line = &pixels[(row * width + columns[0]) * 2..(row * width + columns[1]) * 2];
                for (i, scores) in line.as_chunks::<2>().0.iter().enumerate() {
                    if *scores == [0, 0] {
                        continue;
                    }
                    let counts = match holder(scores[0], scores[1]) {
                        Owner::Ours => &mut ours,
                        Owner::Enemy => &mut enemy,
                        _ => continue,
                    };
                    if let Some((x, z)) = chart.world_of(columns[0] + i, row, width, height)
                        && let Some(cell) = cell_of(x, z)
                    {
                        counts[cell] = counts[cell].saturating_add(1);
                    }
                }
            }
        }
        for (i, cell) in cells.iter_mut().enumerate() {
            if ours[i] >= CELL_TEXELS && ours[i] >= enemy[i] {
                *cell = Owner::Ours;
            } else if enemy[i] >= CELL_TEXELS {
                *cell = Owner::Enemy;
            }
        }
        Self {
            f,
            n: 0,
            t_ns,
            colours: None,
            columns: Vec::new(),
            width,
            height,
            pixels: Arc::new(pixels),
            charts,
            cells,
            cell_f: alloc::vec![f as u32; SIDE * SIDE],
        }
    }

    /// Of an older reading, what of the floors was read since this one: those cells' words and frames stay. A full reading
    /// changes only the cells no rectangle read again after it
    pub(crate) fn keep_newer(&mut self, older: &InkMap) {
        for (i, f) in older.cell_f.iter().enumerate() {
            if *f > self.cell_f[i] {
                self.cells[i] = older.cells[i];
                self.cell_f[i] = *f;
            }
        }
    }

    /// This reading with a rectangle of the atlas read again at a frame: the cells of the floors it touches counted again from
    /// `atlas`, the reader's copy with the rectangle in it, their word from that frame. The walls' pixels stay the full reading's
    pub(crate) fn with_rectangle(
        &self,
        f: u64,
        atlas: &[u8],
        rect: ([usize; 2], [usize; 2]),
    ) -> Self {
        self.with_rectangles(f, atlas, &[rect])
    }

    /// The same for several rectangles read at one frame, the cells copied once. A cell a rectangle touches is counted again over every
    /// floor's texels that lie over it, as a full reading counts it ([`InkMap::new`]): another floor over the same ground has its own
    /// place in the atlas
    pub(crate) fn with_rectangles(
        &self,
        f: u64,
        atlas: &[u8],
        rects: &[([usize; 2], [usize; 2])],
    ) -> Self {
        let mut cells = self.cells.clone();
        let mut cell_f = self.cell_f.clone();
        let (width, height) = (self.width, self.height);
        let floors: Vec<&Chart> = self.charts.iter().filter(|c| c.is_floor()).collect();
        for rect in rects {
            let rect = *rect;
            // The cells it touches, and the square of the world they make
            let mut counts: alloc::collections::BTreeMap<usize, (u16, u16)> = Default::default();
            for chart in &floors {
                let (columns, rows) = chart.rectangle(width, height);
                let (c0, c1) = (columns[0].max(rect.0[0]), columns[1].min(rect.0[1]));
                let (r0, r1) = (rows[0].max(rect.1[0]), rows[1].min(rect.1[1]));
                for row in r0..r1 {
                    for column in c0..c1 {
                        if let Some((x, z)) = chart.world_of(column, row, width, height)
                            && let Some(cell) = cell_of(x, z)
                        {
                            counts.insert(cell, (0, 0));
                        }
                    }
                }
            }
            let Some(square) = counts.keys().fold(None, |s: Option<[f32; 4]>, cell| {
                let (x, z) = (
                    (cell % SIDE) as f32 * CELL - HALF,
                    (cell / SIDE) as f32 * CELL - HALF,
                );
                let s = s.unwrap_or([x, z, x + CELL, z + CELL]);
                Some([
                    s[0].min(x),
                    s[1].min(z),
                    s[2].max(x + CELL),
                    s[3].max(z + CELL),
                ])
            }) else {
                continue;
            };
            // Each of them over every floor's texels there
            for chart in &floors {
                let Some((columns, rows)) = chart.rectangle_over(square, width, height) else {
                    continue;
                };
                for row in rows[0]..rows[1] {
                    for column in columns[0]..columns[1] {
                        let Some((x, z)) = chart.world_of(column, row, width, height) else {
                            continue;
                        };
                        let Some(entry) = cell_of(x, z).and_then(|cell| counts.get_mut(&cell))
                        else {
                            continue;
                        };
                        let at = (row * width + column) * 2;
                        match holder(atlas[at], atlas[at + 1]) {
                            Owner::Ours => entry.0 = entry.0.saturating_add(1),
                            Owner::Enemy => entry.1 = entry.1.saturating_add(1),
                            _ => {}
                        }
                    }
                }
            }
            for (cell, (ours, enemy)) in counts {
                cells[cell] = if ours >= CELL_TEXELS && ours >= enemy {
                    Owner::Ours
                } else if enemy >= CELL_TEXELS {
                    Owner::Enemy
                } else {
                    Owner::Bare
                };
                cell_f[cell] = f as u32;
            }
        }
        Self {
            f: self.f,
            n: self.n,
            t_ns: self.t_ns,
            colours: self.colours,
            columns: self.columns.clone(),
            width,
            height,
            pixels: Arc::clone(&self.pixels),
            charts: Arc::clone(&self.charts),
            cells,
            cell_f,
        }
    }

    /// Who holds the floor at a place and the frame that word is from: its cell's last reading, a rectangle's or the full one's
    pub fn owner_at(&self, x: f32, z: f32) -> (Owner, u64) {
        cell_of(x, z).map_or((Owner::Unknown, self.f), |cell| {
            (self.cells[cell], u64::from(self.cell_f[cell]))
        })
    }

    /// The atlas's size, texels
    pub(crate) fn size(&self) -> (usize, usize) {
        (self.width, self.height)
    }

    /// The charts it was laid out by
    pub(crate) fn charts(&self) -> &[Chart] {
        &self.charts
    }

    /// Who holds the floor at a place: any floor over it, the grid having no heights
    pub fn owner(&self, x: f32, z: f32) -> Owner {
        cell_of(x, z).map_or(Owner::Unknown, |cell| self.cells[cell])
    }

    /// The grid as cells a row, for drawing: the side, then who holds each cell, z then x from `-half`
    pub fn grid(&self) -> (usize, f32, &[Owner]) {
        (SIDE, HALF, &self.cells)
    }

    /// Who holds a surface at a point of it, facing `normal`: walls too. The smallest chart with ink there, or
    /// [`Owner::Bare`] when charts hold the point and none has any. Measured at the feet on the stage's walls, in our ink by their own reading: ours 80%, no chart 14%, bare 7% (44
    /// of them, 2 jobs); on a Fish Stick no chart 99% of 133, whose paint is [`ColumnInk`]'s
    pub fn owner_on(&self, point: [f32; 3], normal: [f32; 3]) -> Owner {
        let mut found: Option<(f32, Owner)> = None;
        for chart in self.charts.iter() {
            if dot(chart.axes[2], normal) < FACING {
                continue;
            }
            let q = [
                dot(chart.axes[0], point),
                dot(chart.axes[1], point),
                dot(chart.axes[2], point),
            ];
            if !chart.holds(q) {
                continue;
            }
            let Some((column, row)) = chart.texel(q[0], q[1], self.width, self.height) else {
                continue;
            };
            let at = (row * self.width + column) * 2;
            let owner = holder(self.pixels[at], self.pixels[at + 1]);
            let area = (chart.high[0] - chart.low[0]) * (chart.high[1] - chart.low[1]);
            let better = match found {
                None => true,
                Some((best, Owner::Bare)) => owner != Owner::Bare || area < best,
                Some((best, _)) => owner != Owner::Bare && area < best,
            };
            if better {
                found = Some((area, owner));
            }
        }
        found.map_or(Owner::Unknown, |(_, owner)| owner)
    }

    /// A Fish Stick's paint, by its number among the pool's records
    pub fn column(&self, record: u16) -> Option<&ColumnInk> {
        self.columns.iter().find(|c| c.record == record)
    }

    /// The reading's pixels, to reuse their memory once nobody holds the map
    pub(crate) fn into_pixels(self) -> Option<Vec<u8>> {
        Arc::into_inner(self.pixels)
    }
}

impl Chart {
    /// How many numbers [`Chart::words`] has
    pub(crate) const WORDS: usize = 21;

    /// Its numbers, for a journal: the axes, the bounds and the transform
    pub(crate) fn words(&self) -> [f32; Self::WORDS] {
        let mut out = [0.0; Self::WORDS];
        let all = self
            .axes
            .iter()
            .flatten()
            .chain(&self.low)
            .chain(&self.high)
            .chain(&self.affine);
        for (o, v) in out.iter_mut().zip(all) {
            *o = *v;
        }
        out
    }

    /// A chart from [`Chart::words`]
    pub(crate) fn from_words(w: &[f32; Self::WORDS]) -> Self {
        let at = |i: usize| [w[i], w[i + 1], w[i + 2]];
        Self {
            axes: [at(0), at(3), at(6)],
            low: at(9),
            high: at(12),
            affine: [w[15], w[16], w[17], w[18], w[19], w[20]],
        }
    }

    /// Mark what the chart's bounds cover of the grid as bare, unless something says more
    fn cover(&self, width: usize, height: usize, cells: &mut [Owner]) {
        let (columns, rows) = self.rectangle(width, height);
        // Every other texel: a cell is four wide at the floors' 8 to the unit
        for row in (rows[0]..rows[1]).step_by(2) {
            for column in (columns[0]..columns[1]).step_by(2) {
                if let Some((x, z)) = self.world_of(column, row, width, height)
                    && let Some(cell) = cell_of(x, z)
                {
                    cells[cell] = Owner::Bare;
                }
            }
        }
    }
}

/// A map for other crates' tests: Spawning Grounds' main floor, with a patch of ours and a patch of the enemy's at
/// the given places (x, z)
pub fn test_map(f: u64, ours: (f32, f32), enemy: (f32, f32)) -> InkMap {
    let mut bytes = alloc::vec![0_u8; Chart::RECORD_BYTES];
    let bounds = [-77.51296_f32, -74.64761, 5.0, 78.86546, 66.0001, 17.55475];
    for (i, v) in bounds.iter().enumerate() {
        bytes[0x3c + i * 4..0x40 + i * 4].copy_from_slice(&v.to_le_bytes());
    }
    bytes[0x54] = 40;
    let affine: Vec<u8> = [0.0_f32, -0.0025, 0.18781249, 0.0025, 0.0, 0.1965625]
        .iter()
        .flat_map(|v| v.to_le_bytes())
        .collect();
    let chart = Chart::from_guest(&bytes, &affine);
    let (width, height) = (3200, 3200);
    let mut pixels = alloc::vec![0_u8; width * height * 2];
    for ((x, z), scores) in [(ours, [255, 0]), (enemy, [0, 255])] {
        for a in -32..=32 {
            for b in -32..=32 {
                let (u, v) = (x + a as f32 / 16.0, -(z + b as f32 / 16.0));
                if let Some((column, row)) = chart.texel(u, v, width, height) {
                    pixels[(row * width + column) * 2..][..2].copy_from_slice(&scores);
                }
            }
        }
    }
    InkMap::new(f, 0, width, height, pixels, Arc::new(alloc::vec![chart]))
}

#[cfg(test)]
mod tests;
