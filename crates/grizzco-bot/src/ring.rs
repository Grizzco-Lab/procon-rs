//! The paint under a Flipper-Flopper's ring, sampled on the floor inside it.

pub(crate) mod aim;

use crate::danger::FLIPPER_RING;
use crate::nav::Nav;
use std::sync::OnceLock;

/// One of the map's half-unit cells in every square unit. At most 116 in
/// the hoop. Keep their order across the gun, the run and the row check.
pub struct Cells {
    pub(crate) points: Vec<[f32; 3]>,
    patches: OnceLock<Vec<u128>>,
}

impl Cells {
    pub fn new(nav: Option<&Nav>, centre: [f32; 3]) -> Self {
        let mut points = Vec::with_capacity(120);
        let [x, y, z] = centre;
        let start = |v: f32| (v - FLIPPER_RING - 0.25).ceil() + 0.25;
        for j in 0..=12 {
            for i in 0..=12 {
                let (u, v) = (start(x) + i as f32, start(z) + j as f32);
                if (u - x).powi(2) + (v - z).powi(2) > FLIPPER_RING.powi(2) {
                    continue;
                }
                let mut q = [u, y, v];
                if let Some(nav) = nav {
                    let Some(h) = nav.grid.ground_of_squid(u, y, v) else {
                        continue;
                    };
                    if !(y - 4.0..=y + 3.5).contains(&h) || !nav.grid.takes_ink(u, h, v, nav.water)
                    {
                        continue;
                    }
                    q[1] = h;
                }
                points.push(q);
            }
        }
        Self {
            points,
            patches: OnceLock::new(),
        }
    }

    pub(crate) fn mask(&self, mut ours: impl FnMut([f32; 3]) -> bool) -> u128 {
        let mut bits = 0;
        for (i, &q) in self.points.iter().enumerate() {
            if ours(q) {
                bits |= 1 << i;
            }
        }
        bits
    }

    pub(crate) fn fraction(&self, mask: u128) -> f32 {
        mask.count_ones() as f32 / self.points.len().max(1) as f32
    }

    pub(crate) fn patches(&self) -> &[u128] {
        self.patches.get_or_init(|| aim::patches(&self.points))
    }
}

pub(crate) fn damage(hp: i32) -> i32 {
    (hp - 2000).clamp(0, 9000)
}
