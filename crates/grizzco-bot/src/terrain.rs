//! A stage's ground as a grid, from its collision mesh and from where kept jobs' players stood.
//!
//! The file (`<stage>.grid`, made by `export_terrain.py` from the height map AgentZero's terrain
//! uses, derived from the game, so local and never in a repository): `GBTR`, then little-endian
//! u32 `nx`, `nz`, `layers`, f32 `origin x`, `origin z`, `cell`, `slice`, `y_min`, a reserved f32,
//! then `heights` (`[z][x][layer]` f32, highest first, NaN for none), `walls` (`[z][x]` u64, bit
//! `i` set when a face too steep to stand on passes through the cell at heights `y_min + i * slice`
//! to the next), `visits` (`[z][x]` u16, rows of kept jobs with a player standing there) and `no_ink`
//! (`[z][x]` u8, 1 where the surface on top is a grate, which takes no ink).
//!
//! It holds the stage's own shape, not what the game places on it (the basket, for one).

use crate::geom::Hyp;
use anyhow::{Context, Result, ensure};
use std::path::Path;

/// The grid
pub struct Grid {
    /// Cells along x
    pub nx: usize,
    /// Cells along z
    pub nz: usize,
    /// Surfaces a cell may hold
    pub layers: usize,
    /// World x of the grid's edge
    pub ox: f32,
    /// World z of the grid's edge
    pub oz: f32,
    /// A cell's side
    pub cell: f32,
    /// The height of a bit of `walls`
    pub slice: f32,
    /// The height of `walls`' bit 0
    pub y_min: f32,
    /// Ordered neighbours of each floor a navigation spread has examined.
    pub(crate) steps: crate::nav::SpreadSteps,
    heights: Vec<f32>,
    walls: Vec<u64>,
    /// What stops shots and not feet, added once known: centre, radius, from, to
    solids: Vec<([f32; 3], f32, f32, f32)>,
    visits: Vec<u16>,
    no_ink: Vec<u8>,
}

/// The ground at a place is the highest surface at most this above the feet
const STEP_UP: f32 = 1.0;
/// A wall whose top slice the range only touches from below is none in it: a cliff's top at a
/// slice's own bound has the slice over it marked, and feet a hair under that top read it as a wall
const SLICE_TOUCHED: f32 = 0.05;
/// Feet this near a surface stand on it
const ON_SURFACE: f32 = 0.7;

impl Grid {
    /// Read a `.grid` file
    pub fn load(path: &Path) -> Result<Self> {
        let bytes = std::fs::read(path).with_context(|| format!("reading {}", path.display()))?;
        ensure!(
            bytes.len() > 40 && &bytes[..4] == b"GBTR",
            "not a grid file"
        );
        let u = |at: usize| u32::from_le_bytes(bytes[at..at + 4].try_into().unwrap()) as usize;
        let f = |at: usize| f32::from_le_bytes(bytes[at..at + 4].try_into().unwrap());
        let (nx, nz, layers) = (u(4), u(8), u(12));
        let cells = nx * nz;
        let mut at = 40;
        let heights_end = at + cells * layers * 4;
        let walls_end = heights_end + cells * 8;
        let visits_end = walls_end + cells * 2;
        ensure!(
            bytes.len() == visits_end + cells,
            "grid file of the wrong size"
        );
        let heights = bytes[at..heights_end]
            .as_chunks::<4>()
            .0
            .iter()
            .map(|c| f32::from_le_bytes(*c))
            .collect();
        at = heights_end;
        let walls = bytes[at..walls_end]
            .as_chunks::<8>()
            .0
            .iter()
            .map(|c| u64::from_le_bytes(*c))
            .collect();
        let visits = bytes[walls_end..visits_end]
            .as_chunks::<2>()
            .0
            .iter()
            .map(|c| u16::from_le_bytes(*c))
            .collect();
        Ok(Self {
            nx,
            nz,
            layers,
            ox: f(16),
            oz: f(20),
            cell: f(24),
            slice: f(28),
            y_min: f(32),
            steps: Default::default(),
            heights,
            walls,
            solids: Vec::new(),
            visits,
            no_ink: bytes[visits_end..].to_vec(),
        })
    }

    /// A flat stage of `nx` by `nz` cells at height `y`, for tests
    #[cfg(test)]
    pub fn flat(nx: usize, nz: usize, y: f32) -> Self {
        Self {
            nx,
            nz,
            layers: 1,
            ox: 0.0,
            oz: 0.0,
            cell: 0.5,
            slice: 0.6,
            y_min: -1.5,
            steps: Default::default(),
            heights: vec![y; nx * nz],
            walls: vec![0; nx * nz],
            solids: Vec::new(),
            visits: vec![1; nx * nz],
            no_ink: vec![0; nx * nz],
        }
    }

    /// A test's stage: at one height where `ground` has some by the place, and at another, under water, where not
    #[cfg(test)]
    pub fn shaped(
        nx: usize,
        nz: usize,
        y: f32,
        under: f32,
        ground: impl Fn(f32, f32) -> bool,
    ) -> Self {
        let mut grid = Self::flat(nx, nz, y);
        for iz in 0..nz {
            for ix in 0..nx {
                let q = grid.centre(ix, iz, y);
                if !ground(q[0], q[2]) {
                    grid.heights[iz * nx + ix] = under;
                }
            }
        }
        grid
    }

    /// A test's stage: the cells from `from_z` on stand at a height, with a face at their edge
    #[cfg(test)]
    pub fn raised(mut self, from_z: usize, y: f32) -> Self {
        self.steps = Default::default();
        let bottom = self.heights[0];
        for iz in from_z..self.nz {
            for ix in 0..self.nx {
                self.heights[iz * self.nx + ix] = y;
            }
        }
        let bit = |y: f32| (((y - self.y_min) / self.slice).floor().max(0.0) as u32).min(63);
        let mask = (bit(bottom)..=bit(y)).fold(0u64, |m, b| m | (1 << b));
        for ix in 0..self.nx {
            self.walls[from_z * self.nx + ix] = mask;
        }
        self
    }

    /// A test's stage: a box of cells, `x` and `z` from the first to the last but one, standing at a height, with a face at its edges
    #[cfg(test)]
    pub fn platform(mut self, x: (usize, usize), z: (usize, usize), y: f32) -> Self {
        self.steps = Default::default();
        let bottom = self.heights[0];
        let bit = |y: f32| (((y - self.y_min) / self.slice).floor().max(0.0) as u32).min(63);
        let mask = (bit(bottom)..=bit(y)).fold(0u64, |m, b| m | (1 << b));
        for iz in z.0..z.1 {
            for ix in x.0..x.1 {
                self.heights[iz * self.nx + ix] = y;
                if ix == x.0 || ix == x.1 - 1 || iz == z.0 || iz == z.1 - 1 {
                    self.walls[iz * self.nx + ix] = mask;
                }
            }
        }
        self
    }

    /// A test's stage of one surface: a grate over a box of cells, `x` and `z` from the first to the last but one, at a height, the cells'
    /// ground a second surface under it
    #[cfg(test)]
    pub fn with_grate(mut self, x: (usize, usize), z: (usize, usize), y: f32) -> Self {
        self.steps = Default::default();
        assert_eq!(self.layers, 1);
        let mut heights = Vec::with_capacity(self.heights.len() * 2);
        for iz in 0..self.nz {
            for ix in 0..self.nx {
                let h = self.heights[iz * self.nx + ix];
                if (x.0..x.1).contains(&ix) && (z.0..z.1).contains(&iz) {
                    heights.extend([y, h]);
                    self.no_ink[iz * self.nx + ix] = 1;
                } else {
                    heights.extend([h, f32::NAN]);
                }
            }
        }
        self.heights = heights;
        self.layers = 2;
        self
    }

    /// A test's stage: a box of cells, `x` and `z` from the first to the last but one, rising along z from one height to the next by the row,
    /// to the other height at its last row, with no face
    #[cfg(test)]
    pub fn ramp(mut self, x: (usize, usize), z: (usize, usize), from: f32, to: f32) -> Self {
        self.steps = Default::default();
        let rows = (z.1 - z.0).max(1) as f32;
        for iz in z.0..z.1 {
            let y = from + (to - from) * (iz - z.0 + 1) as f32 / rows;
            for ix in x.0..x.1 {
                self.heights[iz * self.nx + ix] = y;
                self.walls[iz * self.nx + ix] = 0;
            }
        }
        self
    }

    /// A test's stage: the cells from `from_z` up to `to_z` at a height, with no face at their edges
    #[cfg(test)]
    pub fn channel(mut self, from_z: usize, to_z: usize, y: f32) -> Self {
        self.steps = Default::default();
        for iz in from_z..to_z {
            for ix in 0..self.nx {
                self.heights[iz * self.nx + ix] = y;
            }
        }
        self
    }

    /// A test's stage: a face through a row of cells, between two heights
    #[cfg(test)]
    pub fn face_in_row(mut self, iz: usize, from: f32, to: f32) -> Self {
        self.steps = Default::default();
        let bit = |y: f32| (((y - self.y_min) / self.slice).floor().max(0.0) as u32).min(63);
        let mask = (bit(from)..=bit(to)).fold(0u64, |m, b| m | (1 << b));
        for ix in 0..self.nx {
            self.walls[iz * self.nx + ix] = mask;
        }
        self
    }

    /// A test's stage: no faces at all
    #[cfg(test)]
    pub fn clear_walls(&mut self) {
        self.steps = Default::default();
        self.walls.fill(0);
    }

    /// The cell holding a ground point
    pub fn cell_of(&self, x: f32, z: f32) -> Option<(usize, usize)> {
        let ix = (x - self.ox) / self.cell;
        let iz = (z - self.oz) / self.cell;
        (ix >= 0.0 && iz >= 0.0 && (ix as usize) < self.nx && (iz as usize) < self.nz)
            .then_some((ix as usize, iz as usize))
    }

    /// The world point at a cell's centre, at a height
    pub fn centre(&self, ix: usize, iz: usize, y: f32) -> [f32; 3] {
        [
            self.ox + (ix as f32 + 0.5) * self.cell,
            y,
            self.oz + (iz as f32 + 0.5) * self.cell,
        ]
    }

    /// A surface of a cell, NaN for none
    pub fn surface(&self, ix: usize, iz: usize, layer: usize) -> f32 {
        self.heights[(iz * self.nx + ix) * self.layers + layer]
    }

    /// Rows of kept jobs with a player standing in a cell
    pub fn visits(&self, ix: usize, iz: usize) -> u16 {
        self.visits[iz * self.nx + ix]
    }

    /// Whether a place can take ink at all: dry ground and no grate
    pub fn takes_ink(&self, x: f32, y: f32, z: f32, water: f32) -> bool {
        self.cell_of(x, z).is_some_and(|(ix, iz)| {
            self.no_ink[iz * self.nx + ix] == 0
                && self
                    .layer_at(ix, iz, y)
                    .is_some_and(|l| self.surface(ix, iz, l) > water)
        })
    }

    /// Whether a point stands on a grate, feet on it and not up a wall beside it: a squid falls through
    pub fn grate(&self, x: f32, y: f32, z: f32) -> bool {
        self.cell_of(x, z).is_some_and(|(ix, iz)| {
            self.no_ink[iz * self.nx + ix] != 0
                && self
                    .layer_at(ix, iz, y)
                    .is_some_and(|layer| (self.surface(ix, iz, layer) - y).abs() < ON_SURFACE)
        })
    }

    /// Whether a steep face passes through a cell between two heights
    pub fn wall(&self, ix: usize, iz: usize, from: f32, to: f32) -> bool {
        let walls = self.walls[iz * self.nx + ix];
        if walls == 0 {
            return false;
        }
        let bit = |y: f32| (((y - self.y_min) / self.slice).max(0.0) as u32).min(63);
        let high = bit(to);
        let low = bit(from + SLICE_TOUCHED).min(high);
        walls & (u64::MAX << low) & (u64::MAX >> (63 - high)) != 0
    }

    /// The layer one would stand on at a cell, with feet at height `y`: the highest surface at
    /// most [`STEP_UP`] above them, or the lowest above them
    pub fn layer_at(&self, ix: usize, iz: usize, y: f32) -> Option<usize> {
        let mut above = None;
        for layer in 0..self.layers {
            let h = self.surface(ix, iz, layer);
            if h.is_nan() {
                break;
            }
            if h <= y + STEP_UP {
                return Some(layer);
            }
            above = Some(layer);
        }
        above
    }

    /// The ground's height under a point with feet at height `y`
    pub fn ground(&self, x: f32, y: f32, z: f32) -> Option<f32> {
        let (ix, iz) = self.cell_of(x, z)?;
        Some(self.surface(ix, iz, self.layer_at(ix, iz, y)?))
    }

    /// The highest support the feet can reach. Unlike `layer_at` for
    /// locating a row, this adds no slack and never falls back upwards.
    pub(crate) fn support(&self, ix: usize, iz: usize, ceiling: f32, squid: bool) -> Option<f32> {
        let first = usize::from(squid && self.no_ink[iz * self.nx + ix] != 0);
        for layer in first..self.layers {
            let y = self.surface(ix, iz, layer);
            if y.is_nan() {
                break;
            }
            if y <= ceiling {
                return Some(y);
            }
        }
        None
    }

    /// Visit each cell entered, even on a long diagonal. A step can leave
    /// a cell with a wall at its edge. Always check the destination.
    pub(crate) fn across(
        &self,
        from: [f32; 3],
        to: [f32; 3],
        mut clear: impl FnMut(usize, usize) -> bool,
    ) -> bool {
        let Some((mut x, mut z)) = self.cell_of(from[0], from[2]) else {
            return false;
        };
        let Some((end_x, end_z)) = self.cell_of(to[0], to[2]) else {
            return false;
        };
        if (x, z) == (end_x, end_z) {
            return clear(x, z);
        }
        let dx = (to[0] - from[0]).abs();
        let dz = (to[2] - from[2]).abs();
        let sx = if end_x > x { 1 } else { -1 };
        let sz = if end_z > z { 1 } else { -1 };
        while (x, z) != (end_x, end_z) {
            let edge_x = self.ox + (x + usize::from(sx > 0)) as f32 * self.cell;
            let edge_z = self.oz + (z + usize::from(sz > 0)) as f32 * self.cell;
            let tx = (edge_x - from[0]).abs() * dz;
            let tz = (edge_z - from[2]).abs() * dx;
            let step_x = x != end_x && (z == end_z || tx <= tz);
            let step_z = z != end_z && (x == end_x || tz <= tx);
            if step_x {
                x = x.wrapping_add_signed(sx);
            }
            if step_z {
                z = z.wrapping_add_signed(sz);
            }
            if !clear(x, z) {
                return false;
            }
        }
        true
    }

    /// [`Grid::ground`] for a squid, which a grate does not hold: past a grate on top of the cell
    /// to the surface under it, none where there is none
    pub fn ground_of_squid(&self, x: f32, y: f32, z: f32) -> Option<f32> {
        let (ix, iz) = self.cell_of(x, z)?;
        let mut layer = self.layer_at(ix, iz, y)?;
        if layer == 0 && self.no_ink[iz * self.nx + ix] != 0 {
            layer += 1;
            if layer >= self.layers || self.surface(ix, iz, layer).is_nan() {
                return None;
            }
        }
        Some(self.surface(ix, iz, layer))
    }

    /// Whether a point is inside the ground: under a cell's lowest surface, or just under one with
    /// no room between it and the next surface down
    fn in_ground(&self, ix: usize, iz: usize, y: f32) -> bool {
        const ROOM: f32 = 1.5;
        let mut above = f32::NAN;
        for layer in 0..self.layers {
            let h = self.surface(ix, iz, layer);
            if h.is_nan() {
                break;
            }
            if y >= h {
                return !above.is_nan() && above - y < ROOM;
            }
            above = h;
        }
        !above.is_nan()
    }

    /// Something solid the height map lacks that stops shots and not feet, the basket: a round of it from one height to another
    pub fn add_solid(&mut self, centre: [f32; 3], radius: f32, from: f32, to: f32) {
        self.solids.push((centre, radius, from, to));
    }

    /// Takes away what [`Grid::add_solid`] added
    pub fn clear_solids(&mut self) {
        self.solids.clear();
    }

    /// Whether a shot at a point is in one of those
    pub(crate) fn in_solid(&self, p: [f32; 3]) -> bool {
        self.solids.iter().any(|(c, r, from, to)| {
            (p[0] - c[0]).hyp(p[2] - c[2]) <= *r && (*from..=*to).contains(&p[1])
        })
    }

    /// Whether a shot at a point is clear of the stage's walls and ground, and of what stops shots
    pub fn shot_free(&self, p: [f32; 3]) -> bool {
        self.free_at(p) && !self.in_solid(p)
    }

    /// Whether a point is clear of the stage's walls and ground
    pub fn free_at(&self, p: [f32; 3]) -> bool {
        self.free_over([p[0], p[2]], [p[1]])
    }

    /// [`Grid::free_at`] at some heights over a place
    pub(crate) fn free_over<const N: usize>(&self, [x, z]: [f32; 2], heights: [f32; N]) -> bool {
        self.cell_of(x, z).is_none_or(|(ix, iz)| {
            let free = |y: f32| !self.wall(ix, iz, y, y) && !self.in_ground(ix, iz, y);
            heights.into_iter().all(free)
        })
    }

    /// Whether a straight line of fire between two points is free of the stage's walls and ground
    pub fn clear_line(&self, a: [f32; 3], b: [f32; 3]) -> bool {
        self.clear_line_every(a, b, self.cell * 0.5)
    }

    /// The same, looked at this often along it
    pub fn clear_line_every(&self, a: [f32; 3], b: [f32; 3], step: f32) -> bool {
        // The last half unit may touch what the shot is aimed at
        let d = crate::geom::flat(a, b);
        let n = (d / step).ceil().max(1.0) as usize;
        let last = (((d - 0.5) / d.max(0.01)) * n as f32).max(0.0) as usize;
        (1..last).all(|i| {
            let t = i as f32 / n as f32;
            let p = [
                a[0] + (b[0] - a[0]) * t,
                a[1] + (b[1] - a[1]) * t,
                a[2] + (b[2] - a[2]) * t,
            ];
            match self.cell_of(p[0], p[2]) {
                Some((ix, iz)) => {
                    !self.wall(ix, iz, p[1], p[1])
                        && !self.in_ground(ix, iz, p[1])
                        && !self.in_solid(p)
                }
                None => true,
            }
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn step() -> Grid {
        // Flat at 15.5, with a raised block at x from 10 to 15 (cells 20 to 29), up to 17
        let mut g = Grid::flat(60, 60, 15.5);
        for iz in 0..60 {
            for ix in 20..30 {
                g.heights[iz * 60 + ix] = 17.0;
            }
        }
        g
    }

    #[test]
    fn walls_include_both_end_slices_and_clamp_to_the_column() {
        let mut g = Grid::flat(1, 1, 0.0);
        (g.y_min, g.slice) = (0.0, 1.0);
        for slice in [0, 1, 31, 32, 62, 63] {
            g.walls[0] = 1 << slice;
            for from in -1i32..=64 {
                for to in -1i32..=64 {
                    let high = to.clamp(0, 63);
                    let low = from.clamp(0, high);
                    let wall = g.wall(0, 0, from as f32, to as f32);
                    assert_eq!(wall, (low..=high).contains(&slice));
                }
            }
        }
    }

    #[test]
    fn a_rims_own_top_is_no_wall_to_feet_a_hair_under_it() {
        let grid = Grid::flat(20, 20, 15.5).platform((0, 10), (0, 20), 19.5);
        let rim = |feet: f32| grid.wall(9, 5, feet + 0.6, feet + 1.4);
        assert!(!rim(19.5) && !rim(19.498) && !rim(19.46));
        // From the ground beside it its face is one
        assert!(rim(15.5) && rim(18.0));
    }

    #[test]
    fn a_line_through_a_block_is_not_clear_and_one_over_it_is() {
        let g = step();
        assert!(!g.clear_line([5.0, 16.5, 5.0], [20.0, 16.0, 5.0]));
        assert!(g.clear_line([5.0, 18.5, 5.0], [20.0, 18.0, 5.0]));
        assert!(g.clear_line([5.0, 16.5, 5.0], [9.0, 16.0, 5.0]));
    }

    #[test]
    fn a_solid_added_stops_a_shot_through_it_and_not_one_over_it_nor_the_feet() {
        let mut g = Grid::flat(60, 60, 15.5);
        g.add_solid([10.0, 16.5, 10.0], 1.2, 15.5, 17.0);
        assert!(!g.clear_line([5.0, 16.5, 10.0], [15.0, 16.5, 10.0]));
        assert!(g.clear_line([5.0, 18.0, 10.0], [15.0, 18.0, 10.0]));
        assert!(!g.shot_free([10.0, 16.0, 10.0]));
        assert!(g.free_at([10.0, 16.0, 10.0]));
        assert!(g.shot_free([12.0, 16.0, 10.0]));
    }

    #[test]
    fn the_ground_the_shot_lands_on_does_not_stop_it() {
        let g = step();
        assert!(g.clear_line([1.0, 16.5, 5.0], [8.0, 15.5, 5.0]));
    }
}
