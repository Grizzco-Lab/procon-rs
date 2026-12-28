//! The enemy's ink that Salmonids leave where they walk.
use crate::terrain::Grid;
use crate::world::{KIND_CHUM, KIND_COHOCK, KIND_EEL, KIND_SMALLFRY};

/// Fraction of the nominal radius used for the solid disk
pub const OPAQUE: f32 = 0.75;

/// Project a track onto the inkable floor under it. A submerged or different
/// level cannot take a print from here.
pub fn ground(grid: &Grid, water: f32, [x, y, z]: [f32; 3]) -> Option<f32> {
    grid.ground_of_squid(x, y, z)
        .filter(|&h| h > water && (h - y).abs() < 1.5)
}

/// How long until an actor lays its next print
#[derive(Clone, Copy, Default)]
pub struct Track(u8);

impl Track {
    /// One eligible update. Both zero at creation and one fire now.
    pub fn tick(&mut self, kind: u8) -> Option<f32> {
        if self.0 > 1 {
            self.0 -= 1;
            return None;
        }
        let (frames, radius) = match kind {
            KIND_CHUM => (10, 1.2),
            KIND_SMALLFRY => (7, 0.8),
            KIND_COHOCK => (12, 1.6),
            KIND_EEL => (10, EEL_RADIUS),
            _ => return None,
        };
        self.0 = frames;
        Some(radius)
    }
}

pub const EEL_RADIUS: f32 = 1.6;

/// The body's point that marks the floor at a frame: one after the other, one every ten frames.
pub fn body_index(sim: i32) -> Option<usize> {
    (sim.rem_euclid(10) == 0).then_some(((sim as u32 >> 2) % 13) as usize)
}
