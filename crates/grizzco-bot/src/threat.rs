//! How far what walks has to go from any place of a stage to any other: a lesser by the mesh and
//! its steps, a Steel Eel's head by its own rules (no step, no narrow face), worked out once for
//! every pair of places and kept in a file.
//!
//! Feet on a platform have a pack at its foot some three units off and half a minute's fight
//! away, and feet on the level have the same pack on them in two seconds: what comes to them
//! comes by its way, not as the crow flies.

use crate::geom::flat;
use crate::nav::Nav;
use crate::navtable::NavTable;
use anyhow::{Context, Result, ensure};
use std::collections::HashMap;
use std::path::Path;
use std::sync::OnceLock;

/// The side of a place, units, and what a step of the file's bytes is
const PLACE: f32 = 1.5;
const STEP: f32 = 0.5;
/// No way there
const NEVER: u8 = u8::MAX;
const MAGIC: &[u8; 4] = b"GTHR";

pub struct Ways {
    at: Vec<[f32; 3]>,
    /// The places of the nine cells about each, a cell's column after the other
    near: Cells,
    /// The ways' lengths by where they begin, then where they end: the lessers', then the head's
    lesser: Vec<u8>,
    head: Vec<u8>,
}

type Cells =
    HashMap<(i32, i32), Vec<u16>, core::hash::BuildHasherDefault<crate::navtable::FxHasher>>;

/// The table `GB_THREAT` names, read once; none without it
pub fn table() -> Option<&'static Ways> {
    static TABLE: OnceLock<Option<Ways>> = OnceLock::new();
    TABLE
        .get_or_init(|| {
            let path = std::env::var_os("GB_THREAT")?;
            Ways::read(Path::new(&path))
                .inspect_err(|e| eprintln!("no table of ways: {e:#}"))
                .ok()
        })
        .as_ref()
}

fn cell(q: [f32; 3]) -> (i32, i32) {
    ((q[0] / PLACE).floor() as i32, (q[2] / PLACE).floor() as i32)
}

impl Ways {
    fn of(at: Vec<[f32; 3]>, lesser: Vec<u8>, head: Vec<u8>) -> Self {
        let mut cells = Cells::default();
        for (i, q) in at.iter().enumerate() {
            cells.entry(cell(*q)).or_default().push(i as u16);
        }
        let about = |(x, z): (i32, i32)| {
            (x - 1..=x + 1).flat_map(move |x| (z - 1..=z + 1).map(move |z| (x, z)))
        };
        let mut near = Cells::default();
        for c in cells.keys().copied().flat_map(about) {
            near.entry(c).or_insert_with(|| {
                let places = about(c).filter_map(|c| cells.get(&c)).flatten();
                places.copied().collect()
            });
        }
        Self {
            at,
            near,
            lesser,
            head,
        }
    }

    /// The nearest place to a point, of those at about its height, or under it where it is in the air
    pub fn place(&self, q: [f32; 3]) -> Option<usize> {
        let off = |i: &u16| {
            let p = self.at[*i as usize];
            let up = q[1] - p[1];
            flat(p, q) + if up < 0.0 { -2.0 * up } else { 0.5 * up }
        };
        self.near
            .get(&cell(q))?
            .iter()
            .min_by(|a, b| off(a).total_cmp(&off(b)))
            .map(|i| *i as usize)
    }

    /// How far a lesser at a place, or an Eel's head, has to go to feet at another: straight where it is all but there, else by its way; without end where
    /// there is none, and straight off the map
    pub fn off(&self, from: [f32; 3], to: [f32; 3], head: bool) -> f32 {
        self.off_place(from, to, self.place(to), head)
    }

    /// [`Ways::off`] to feet whose place ([`Ways::place`]) is known, for many that go there
    pub fn off_place(&self, from: [f32; 3], to: [f32; 3], place: Option<usize>, head: bool) -> f32 {
        self.off_places(from, || self.place(from), to, place, head)
    }

    /// [`Ways::off_place`] from where the place may be known too
    pub fn off_places(
        &self,
        from: [f32; 3],
        a: impl FnOnce() -> Option<usize>,
        to: [f32; 3],
        b: Option<usize>,
        head: bool,
    ) -> f32 {
        let straight = flat(from, to);
        if straight < 2.5 && (from[1] - to[1]).abs() < 1.2 {
            return straight;
        }
        let (Some(a), Some(b)) = (a(), b) else {
            return straight;
        };
        let by = if head { &self.head } else { &self.lesser };
        match by[a * self.at.len() + b] {
            NEVER => f32::INFINITY,
            d => (f32::from(d) * STEP).max(straight),
        }
    }

    /// How far a walker has from one place to another, both known ([`Ways::place`])
    pub fn between(&self, a: Option<usize>, b: Option<usize>, from: [f32; 3], to: [f32; 3]) -> f32 {
        match a.zip(b).map(|(a, b)| self.lesser[a * self.at.len() + b]) {
            None => flat(from, to),
            Some(NEVER) => f32::INFINITY,
            Some(d) => (f32::from(d) * STEP).max(flat(from, to)),
        }
    }

    /// How many places it has
    pub fn places(&self) -> usize {
        self.at.len()
    }

    /// The ways of a map at a tide
    pub fn make(nav: &mut Nav, t: &NavTable, tide: u8) -> Self {
        let at = nav.places(PLACE);
        let said = |d: Option<f32>| d.map_or(NEVER, |d| (d / STEP).round().min(254.0) as u8);
        let goals: Vec<_> = at.iter().map(|q| t.face_at(*q)).collect();
        let rules =
            crate::navtable::Rules::of(crate::world::KIND_CHUM).map(|r| crate::navtable::Rules {
                table: false,
                partial: false,
                ..r
            });
        let (mut lesser, mut head) = (Vec::new(), Vec::new());
        for from in &at {
            let flood = t
                .face_at(*from)
                .zip(rules)
                .map(|(start, rules)| t.flood(start, tide, rules, f32::MAX));
            let eel = crate::rollout::EelFlood::new(t, *from, tide);
            for (to, goal) in at.iter().zip(&goals) {
                lesser.push(said(
                    flood
                        .as_ref()
                        .zip(*goal)
                        .and_then(|(f, goal)| f.length_to(t, goal)),
                ));
                head.push(said(
                    eel.as_ref()
                        .and_then(|e| e.way_on_face(t, *to).ok())
                        .map(|w| w.1),
                ));
            }
        }
        Self::of(at, lesser, head)
    }

    pub fn write(&self, path: &Path) -> Result<()> {
        let mut out = MAGIC.to_vec();
        out.extend((self.at.len() as u32).to_le_bytes());
        for x in self.at.iter().flatten() {
            out.extend(x.to_le_bytes());
        }
        out.extend(&self.lesser);
        out.extend(&self.head);
        std::fs::write(path, out).with_context(|| format!("writing {}", path.display()))
    }

    pub fn read(path: &Path) -> Result<Self> {
        let b = std::fs::read(path).with_context(|| format!("reading {}", path.display()))?;
        ensure!(b.len() >= 8 && &b[..4] == MAGIC, "no table of ways");
        let n = u32::from_le_bytes(b[4..8].try_into()?) as usize;
        ensure!(
            n < usize::from(u16::MAX) && n.checked_mul(12 + 2 * n) == Some(b.len() - 8),
            "invalid table of ways for {n} places"
        );
        let from = 8 + n * 12;
        let f = |i: usize| f32::from_le_bytes(b[i..i + 4].try_into().expect("four bytes"));
        let at = (0..n)
            .map(|i| [f(8 + i * 12), f(12 + i * 12), f(16 + i * 12)])
            .collect();
        let (lesser, head) = b[from..].split_at(n * n);
        Ok(Self::of(at, lesser.to_vec(), head.to_vec()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn two_levels() -> Ways {
        // Feet's place up on a ledge three over a place beside it, the way up fifteen long, and none for the head
        let at = vec![[0.75, 0.0, 0.75], [3.75, 3.0, 0.75]];
        Ways::of(at, vec![0, 30, 6, 0], vec![0, NEVER, 6, 0])
    }

    #[test]
    fn what_stands_under_a_ledge_is_as_far_as_its_way_up() {
        let t = two_levels();
        assert_eq!(t.off([0.75, 0.0, 0.75], [3.75, 3.0, 0.75], false), 15.0);
        assert!(
            t.off([0.75, 0.0, 0.75], [3.75, 3.0, 0.75], true)
                .is_infinite()
        );
        assert_eq!(t.off([3.75, 3.0, 0.75], [0.75, 0.0, 0.75], false), 3.0);
        // Beside the feet it is as near as it looks
        assert!((t.off([0.75, 0.0, 0.75], [1.75, 0.0, 0.75], false) - 1.0).abs() < 1e-6);
    }

    #[test]
    fn a_table_is_read_as_it_was_written() {
        let path = std::env::temp_dir().join(format!("threat-{}", std::process::id()));
        two_levels().write(&path).unwrap();
        let t = Ways::read(&path).unwrap();
        std::fs::remove_file(&path).unwrap();
        assert_eq!((t.places(), t.lesser[1], t.head[1]), (2, 30, NEVER));
    }
}
