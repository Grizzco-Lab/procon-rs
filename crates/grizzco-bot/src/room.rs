//! The ground the feet have to themselves among what bites: the places they get to before any
//! lesser or the Steel Eel's head does, each at its own pace, the feet's by the ink they cross.
//!
//! A corner with a pack on its way in looks no worse at a short look's end than the open with
//! the same pack as far off. Whoever is not surrounded can always get away.
//!
//! `grizzco-bot rooms <out>` makes the stage's file, which AgentZero's `rl.eggtime` reads.

use crate::geom::flat;
use crate::nav::Nav;
use alloc::collections::BinaryHeap;
use anyhow::{Context, Result};
use core::cmp::{Ordering, Reverse};
use std::collections::HashMap;
use std::path::Path;

/// The side of a place, units
const PLACE: f32 = 1.5;
/// How far the next place is at the most
const NEXT: f32 = 2.3;
/// What a way is measured at, units a frame, and the longest to the next place, frames: a tall wall's paint and swim
const PACE: f32 = 0.12;
const LONGEST: f32 = 160.0;
const WALKERS_NEXT: f32 = 30.0;
/// A walker's way is kept in quarters of a unit
const QUARTER: f32 = 0.25;
const NONE: u8 = u8::MAX;
const MAGIC: &[u8; 4] = b"GROM";

#[derive(Clone, Copy, Debug, PartialEq)]
struct Way {
    to: u16,
    /// Along the ground, units
    off: f32,
    /// Up a wall, frames
    up: f32,
}

#[derive(Debug, PartialEq)]
pub struct Rooms {
    at: Vec<[f32; 3]>,
    cells: HashMap<(i32, i32), Vec<u16>>,
    ways: Vec<Vec<Way>>,
    /// What walks from one place to another, by the place it comes from
    walks: Vec<u8>,
}

fn cell(q: [f32; 3]) -> (i32, i32) {
    ((q[0] / PLACE).floor() as i32, (q[2] / PLACE).floor() as i32)
}

/// A place got to at a frame, the soonest first
#[derive(PartialEq)]
struct Got(f32, u16);

impl Eq for Got {}

impl Ord for Got {
    fn cmp(&self, o: &Self) -> Ordering {
        self.0.total_cmp(&o.0).then(self.1.cmp(&o.1))
    }
}

impl PartialOrd for Got {
    fn partial_cmp(&self, o: &Self) -> Option<Ordering> {
        Some(self.cmp(o))
    }
}

impl Rooms {
    fn of(at: Vec<[f32; 3]>, ways: Vec<Vec<Way>>, walks: Vec<u8>) -> Self {
        let mut cells: HashMap<(i32, i32), Vec<u16>> = HashMap::new();
        for (i, q) in at.iter().enumerate() {
            cells.entry(cell(*q)).or_default().push(i as u16);
        }
        Self {
            at,
            cells,
            ways,
            walks,
        }
    }

    /// How many places it has
    pub fn places(&self) -> usize {
        self.at.len()
    }

    /// The places of a map with the feet's ways between them and the walkers'
    pub fn make(nav: &mut Nav) -> Self {
        let at = nav.places(PLACE);
        let n = at.len();
        assert!(n < usize::from(u16::MAX), "{n} places");
        let bare = Self::of(at, Vec::new(), Vec::new());
        let at = &bare.at;
        let mut near = |from: [f32; 3], most: f32, climbs: bool| {
            let mut to: HashMap<u16, f32> = HashMap::new();
            let mut visit = |q: [f32; 3], t: f32| {
                if flat(q, from) > NEXT + PLACE {
                    return;
                }
                for k in bare.cells.get(&cell(q)).into_iter().flatten() {
                    let p = at[usize::from(*k)];
                    if p != from && flat(p, q) < 0.3 && (p[1] - q[1]).abs() < 0.3 {
                        to.entry(*k).or_insert(t);
                    }
                }
            };
            nav.spread(from, most, climbs, &|_| PACE, &|_, _| true, &mut visit);
            to.retain(|k, _| flat(at[usize::from(*k)], from) <= NEXT);
            to
        };
        let mut ways = Vec::new();
        let mut walkers: Vec<Vec<(u16, f32)>> = Vec::new();
        for from in at {
            let walked = near(*from, WALKERS_NEXT, false);
            let mut feet: Vec<Way> = near(*from, LONGEST, true)
                .into_iter()
                .map(|(to, t)| match walked.get(&to) {
                    Some(on_foot) if *on_foot <= t => Way {
                        to,
                        off: on_foot * PACE,
                        up: 0.0,
                    },
                    _ => {
                        let off = flat(at[usize::from(to)], *from);
                        let up = (t - off / PACE).max(0.0);
                        Way { to, off, up }
                    }
                })
                .collect();
            feet.sort_by_key(|w| w.to);
            ways.push(feet);
            let mut walked: Vec<_> = walked.into_iter().map(|(k, t)| (k, t * PACE)).collect();
            walked.sort_by_key(|w| w.0);
            walkers.push(walked);
        }
        let mut walks = vec![NONE; n * n];
        for from in 0..n {
            let row = &mut walks[from * n..][..n];
            let mut off = vec![f32::INFINITY; n];
            off[from] = 0.0;
            let mut next = BinaryHeap::from([Reverse(Got(0.0, from as u16))]);
            while let Some(Reverse(Got(d, p))) = next.pop() {
                let p = usize::from(p);
                if d > off[p] || d >= f32::from(NONE) * QUARTER {
                    continue;
                }
                row[p] = (d / QUARTER) as u8;
                for (to, on) in &walkers[p] {
                    let (to, d) = (*to, d + on);
                    if d < off[usize::from(to)] {
                        off[usize::from(to)] = d;
                        next.push(Reverse(Got(d, to)));
                    }
                }
            }
        }
        Self {
            ways,
            walks,
            ..bare
        }
    }

    pub fn write(&self, path: &Path) -> Result<()> {
        let mut out = MAGIC.to_vec();
        out.extend((self.at.len() as u32).to_le_bytes());
        for x in self.at.iter().flatten() {
            out.extend(x.to_le_bytes());
        }
        for ways in &self.ways {
            out.push(ways.len() as u8);
            for w in ways {
                out.extend(w.to.to_le_bytes());
                out.extend(w.off.to_le_bytes());
                out.extend(w.up.to_le_bytes());
            }
        }
        out.extend(&self.walks);
        std::fs::write(path, out).with_context(|| format!("writing {}", path.display()))
    }
}
