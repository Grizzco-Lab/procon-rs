//! A Stinger's seven pots as bodies to shoot at. One that loses a pot under it falls to the
//! place below, and keeps its size and HP.

use super::POTS;
use crate::geom::{along, dist};
use crate::world::Foe;

/// The pots' radii from the bottom up, and how high each one's middle is over its foot
pub(crate) const RADII: [f32; POTS] = [1.6, 1.5, 1.3, 1.2, 1.2, 1.2, 1.1];
const MIDDLE: [f32; POTS] = [0.8, 0.8, 0.8, 0.8, 1.0, 0.8, 1.0];

type Point = [f32; 3];
const UP: Point = [0., 1., 0.];
const ALL: u8 = (1 << POTS) - 1;

#[derive(Clone, Copy, Debug)]
pub(crate) struct Pots {
    at: Point,
    live: u8,
    settling: u8,
    speed: [f32; POTS],
    centres: [Point; POTS],
}

impl Pots {
    pub(crate) fn centre(&self, i: usize) -> Point {
        self.centres[i]
    }

    /// As it comes out, its pots still at its feet
    pub(crate) fn born(at: Point) -> Self {
        Self {
            at,
            live: ALL,
            settling: 0,
            speed: [0.; POTS],
            centres: MIDDLE.map(|y| along(at, UP, y)),
        }
    }

    pub(crate) fn from_row(s: &Foe) -> Self {
        let mut p = Self::born(s.pos);
        p.live = mask(&super::pots(s));
        for (rank, i) in live(p.live).enumerate() {
            let there = along(p.foot(rank), UP, MIDDLE[i]);
            p.centres[i] = s.weak(i).unwrap_or(there);
            // One seen off its place after a loss is still falling, from rest
            if rank < i && dist(there, p.centres[i]) > crate::shot::SHOT_RADIUS {
                p.settling |= 1 << i;
            }
        }
        p
    }

    /// The foot of the pot of a rank, the tower upright
    fn foot(&self, rank: usize) -> Point {
        along(self.at, UP, 0.88 + 1.5 * rank as f32)
    }

    /// A frame on: where its Stinger is and its pots' HP. What is over a lost pot falls, one that falls already goes on as it does
    pub(crate) fn step(&mut self, at: Point, hp: &[i32; 8]) {
        let now = mask(hp);
        for lost in live(self.live & !now) {
            for (n, i) in live(self.live >> (lost + 1)).enumerate() {
                let i = i + lost + 1;
                if self.settling & (1 << i) == 0 {
                    self.settling |= 1 << i;
                    self.speed[i] = -0.02 - n as f32 * 0.015;
                }
            }
        }
        self.live = now;
        self.settling &= now;
        let delta = along(at, self.at, -1.);
        self.at = at;
        for (rank, i) in live(now).enumerate() {
            let there = along(self.foot(rank), UP, MIDDLE[i]);
            if self.settling & (1 << i) == 0 {
                self.centres[i] = there;
                continue;
            }
            // It bounces up a little before it falls
            let left = dist(there, self.centres[i]);
            self.speed[i] += 0.007;
            let speed = self.speed[i];
            let was = self.centres[i];
            self.centres[i] = along(was, delta, 1.);
            if left > 0. {
                let part = speed.min(left) / left;
                self.centres[i] = along(self.centres[i], along(there, was, -1.), part);
            }
            if left <= speed {
                self.settling &= !(1 << i);
            }
        }
    }
}

fn mask(hp: &[i32]) -> u8 {
    hp[..POTS]
        .iter()
        .enumerate()
        .fold(0, |m, (i, h)| m | (u8::from(*h > 0) << i))
}

fn live(mut mask: u8) -> impl Iterator<Item = usize> {
    core::iter::from_fn(move || {
        if mask == 0 {
            return None;
        }
        let i = mask.trailing_zeros() as usize;
        mask &= mask - 1;
        Some(i)
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    const AT: Point = [1., 3., 5.];

    #[test]
    fn falling_pots_keep_their_identity_and_signed_speed() {
        let mut p = Pots::born(AT);
        let mut hp = [600; 8];
        p.step(AT, &hp);
        let before = p.centre(1);
        hp[0] = 0;
        p.step(AT, &hp);
        assert!(p.centre(1)[1] > before[1]);
        assert!((p.speed[1] + 0.013).abs() < 1e-6);
        hp[1] = 0;
        p.step(AT, &hp);
        assert!((p.speed[2] + 0.021).abs() < 1e-6);
        hp[2..4].fill(0);
        for _ in 0..100 {
            p.step(AT, &hp);
        }
        assert_eq!(p.settling, 0);
        assert!((p.centre(4)[1] - AT[1] - 1.88).abs() < 0.001);
        assert_eq!(RADII[4], 1.2);
    }

    #[test]
    fn a_loss_above_a_part_leaves_it_in_place() {
        let mut p = Pots::born(AT);
        let mut hp = [600; 8];
        let mut same = p;
        hp[3] = 0;
        p.step(AT, &hp);
        same.step(AT, &[600; 8]);
        assert_eq!(p.centre(2), same.centre(2));
        assert_eq!(p.settling & 7, 0);
        assert_eq!(p.settling & (1 << 4), 1 << 4);
    }
}
