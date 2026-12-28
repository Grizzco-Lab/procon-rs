//! How long the feet can keep away from a Steel Eel's head on a stage, from any place with the
//! head at any other: the chase played out to its end once for every pair of places and kept in
//! a file.
//!
//! A look sees some two to four seconds, too short to tell a pier from open ground: the end of
//! the pier comes later.

use crate::geom::flat;
use crate::nav::Nav;
use anyhow::{Context, Result, ensure};
use std::collections::HashMap;
use std::path::Path;
use std::sync::OnceLock;

/// The side of a place, units, and how many frames the head takes over one
/// ([`crate::danger::EEL_SPEED`] is 0.086 to 0.091 a frame)
const PLACE: f32 = 1.5;
const FRAMES: f32 = 17.0;
/// What the feet walk, for how long a way takes them in the head's steps, units a frame
const WALKS: f32 = 0.12;
/// The feet are caught with the head this near, and this near in height. Its bite has 2.5 or so:
/// with its body after it there is no way by the head on a pier 7 wide either
const CAUGHT: f32 = 4.2;
const CAUGHT_HIGH: f32 = 2.5;
/// The longest a way to the next place may take, frames: a tall wall's paint and swim
const LONGEST: f32 = 160.0;
/// How far the next place is at the most, and how long a way the head has there at the most
const NEXT: f32 = 2.3;
const HEAD_NEXT: f32 = 30.0;
/// Never, in the file and in the working
const NEVER: u8 = u8::MAX;
const FREE: u16 = u16::MAX;
const NOWHERE: u16 = u16::MAX;
const MAGIC: &[u8; 4] = b"GPUR";

pub struct Pursuit {
    at: Vec<[f32; 3]>,
    /// The places by their cell, each with its height
    cells: HashMap<(i32, i32), Vec<u16>>,
    /// Steps till the feet at one place are caught by a head at another, by the feet's then the head's
    left: Vec<u8>,
}

/// The table `GB_PURSUIT` names, read once; none without it
pub fn table() -> Option<&'static Pursuit> {
    static TABLE: OnceLock<Option<Pursuit>> = OnceLock::new();
    TABLE
        .get_or_init(|| {
            let path = std::env::var_os("GB_PURSUIT")?;
            Pursuit::read(Path::new(&path))
                .inspect_err(|e| eprintln!("no pursuit table: {e:#}"))
                .ok()
        })
        .as_ref()
}

fn cell(q: [f32; 3]) -> (i32, i32) {
    ((q[0] / PLACE).floor() as i32, (q[2] / PLACE).floor() as i32)
}

impl Pursuit {
    fn of(at: Vec<[f32; 3]>, left: Vec<u8>) -> Self {
        let mut cells: HashMap<(i32, i32), Vec<u16>> = HashMap::new();
        for (i, q) in at.iter().enumerate() {
            cells.entry(cell(*q)).or_default().push(i as u16);
        }
        Self { at, cells, left }
    }

    /// The nearest place to a point, of those at about its height
    fn place(&self, q: [f32; 3]) -> Option<usize> {
        let (x, z) = cell(q);
        let off = |i: &u16| {
            let p = self.at[*i as usize];
            flat(p, q) + 2.0 * (p[1] - q[1]).abs()
        };
        let near = |i: i32| i.saturating_sub(1)..=i.saturating_add(1);
        near(x)
            .flat_map(|x| near(z).map(move |z| (x, z)))
            .filter_map(|c| self.cells.get(&c))
            .flatten()
            .min_by(|a, b| off(a).total_cmp(&off(b)))
            .filter(|i| off(i) < 4.0)
            .map(|i| *i as usize)
    }

    /// The frames till feet at a place are caught by a head at another, whatever they do; none where they need never be, or off the map
    pub fn caught_in(&self, feet: [f32; 3], head: [f32; 3]) -> Option<f32> {
        let (p, e) = (self.place(feet)?, self.place(head)?);
        let left = self.left[p * self.at.len() + e];
        (left != NEVER).then_some(f32::from(left) * FRAMES)
    }

    /// How many places it has
    pub fn places(&self) -> usize {
        self.at.len()
    }

    /// The chases of a map played out
    pub fn make(nav: &mut Nav) -> Self {
        let at = nav.places(PLACE);
        let n = at.len();
        assert!(n < usize::from(NOWHERE), "{n} places");
        let bare = Self::of(at, Vec::new());
        let at = &bare.at;
        // The ways from each place to those beside it: the feet's with its steps, and the head's where the ground goes there and back
        let mut feet: Vec<Vec<(u16, u8)>> = vec![Vec::new(); n];
        let mut walks: Vec<Vec<u16>> = vec![Vec::new(); n];
        for i in 0..n {
            let from = at[i];
            for climbs in [true, false] {
                let mut to: HashMap<u16, f32> = HashMap::new();
                let mut visit = |q: [f32; 3], t: f32| {
                    if flat(q, from) > NEXT + PLACE {
                        return;
                    }
                    for k in bare.cells.get(&cell(q)).into_iter().flatten() {
                        let p = at[*k as usize];
                        if *k as usize != i && flat(p, q) < 0.3 && (p[1] - q[1]).abs() < 0.3 {
                            to.entry(*k).or_insert(t);
                        }
                    }
                };
                let most = if climbs { LONGEST } else { HEAD_NEXT };
                nav.spread(from, most, climbs, &|_| WALKS, &|_, _| true, &mut visit);
                let mut near: Vec<(u16, f32)> = to
                    .into_iter()
                    .filter(|(k, _)| flat(at[*k as usize], from) <= NEXT)
                    .collect();
                near.sort_by_key(|x| x.0);
                if climbs {
                    let steps = |t: f32| (t * WALKS / PLACE / 1.2).round().clamp(1.0, 20.0) as u8;
                    feet[i] = near.iter().map(|(k, t)| (*k, steps(*t))).collect();
                } else {
                    walks[i] = near.iter().map(|x| x.0).collect();
                }
            }
        }
        let ways: Vec<Vec<u16>> = (0..n)
            .map(|i| {
                let back = |k: &u16| walks[usize::from(*k)].contains(&(i as u16));
                walks[i].iter().copied().filter(back).collect()
            })
            .collect();
        // The head's next place on its shortest way to each
        let mut next = vec![NOWHERE; n * n];
        for to in 0..n {
            let mut off = vec![u16::MAX; n];
            let mut queue = std::collections::VecDeque::from([to]);
            off[to] = 0;
            while let Some(i) = queue.pop_front() {
                for k in &ways[i] {
                    let k = usize::from(*k);
                    if off[k] == u16::MAX {
                        off[k] = off[i] + 1;
                        queue.push_back(k);
                    }
                }
            }
            for i in (0..n).filter(|i| *i != to && off[*i] != u16::MAX) {
                let on = ways[i]
                    .iter()
                    .filter(|k| off[usize::from(**k)] + 1 == off[i]);
                let nearest = on.min_by(|a, b| {
                    let d = |k: &u16| flat(at[usize::from(*k)], at[to]);
                    d(a).total_cmp(&d(b))
                });
                next[to * n + i] = nearest.copied().unwrap_or(NOWHERE);
            }
        }
        let has = |p: usize, e: usize| {
            flat(at[p], at[e]) <= CAUGHT && (at[p][1] - at[e][1]).abs() <= CAUGHT_HIGH
        };
        // The steps left, from never for all but the caught down to where no way of the feet's is free any more
        let mut left: Vec<u16> = (0..n * n)
            .map(|k| if has(k / n, k % n) { 0 } else { FREE })
            .collect();
        let toward = |p: usize, e: usize| match next[p * n + e] {
            NOWHERE => e,
            k => usize::from(k),
        };
        loop {
            let mut changed = 0usize;
            for p in 0..n {
                for e in 0..n {
                    let was = left[p * n + e];
                    if was == 0 {
                        continue;
                    }
                    let mut best = 0u16;
                    let stay = [(p as u16, 1u8)];
                    for (to, steps) in feet[p].iter().chain(&stay) {
                        let to = usize::from(*to);
                        let mut head = e;
                        let mut v = None;
                        for s in 1..=u16::from(*steps) {
                            // Toward where the feet are, and at the end where they have got to
                            let now = if s == u16::from(*steps) { to } else { p };
                            head = toward(now, head);
                            if has(now, head) {
                                v = Some(s);
                                break;
                            }
                        }
                        let v = v.unwrap_or_else(|| match left[to * n + head] {
                            FREE => FREE,
                            l => l.saturating_add(u16::from(*steps)),
                        });
                        best = best.max(v);
                        if best == FREE {
                            break;
                        }
                    }
                    if best != was {
                        left[p * n + e] = best;
                        changed += 1;
                    }
                }
            }
            if changed == 0 {
                break;
            }
        }
        let left = left
            .into_iter()
            .map(|l| if l == FREE { NEVER } else { l.min(254) as u8 })
            .collect();
        Self { left, ..bare }
    }

    pub fn write(&self, path: &Path) -> Result<()> {
        let mut out = MAGIC.to_vec();
        out.extend((self.at.len() as u32).to_le_bytes());
        for x in self.at.iter().flatten() {
            out.extend(x.to_le_bytes());
        }
        out.extend(&self.left);
        std::fs::write(path, out).with_context(|| format!("writing {}", path.display()))
    }

    pub fn read(path: &Path) -> Result<Self> {
        let b = std::fs::read(path).with_context(|| format!("reading {}", path.display()))?;
        ensure!(b.len() >= 8 && &b[..4] == MAGIC, "no pursuit table");
        let n = u32::from_le_bytes(b[4..8].try_into()?) as usize;
        ensure!(
            n < usize::from(NOWHERE) && n.checked_mul(12 + n) == Some(b.len() - 8),
            "invalid pursuit table size for {n} places"
        );
        let from = 8 + n * 12;
        let f = |i: usize| f32::from_le_bytes(b[i..i + 4].try_into().expect("four bytes"));
        let at = (0..n)
            .map(|i| [f(8 + i * 12), f(12 + i * 12), f(16 + i * 12)])
            .collect();
        Ok(Self::of(at, b[from..].to_vec()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::terrain::Grid;

    /// A flat square with a block in the middle has a way round it; a pier out of it has none
    #[test]
    fn a_chase_round_a_block_never_ends_and_on_a_pier_it_does() {
        // A square of 20 with a block of 8 in it, and a pier 4 wide and 16 long to the east; all else is water
        let ground = |x: f32, z: f32| {
            let square = (0.0..20.0).contains(&x) && (0.0..20.0).contains(&z);
            let block = (6.0..14.0).contains(&x) && (6.0..14.0).contains(&z);
            let pier = (20.0..36.0).contains(&x) && (8.0..12.0).contains(&z);
            (square && !block) || pier
        };
        let mut nav = Nav::new(Grid::shaped(96, 64, 15.5, 5.0, ground), 9.0);
        let t = Pursuit::make(&mut nav);
        assert!(t.places() > 100, "{} places", t.places());
        // Round the block, the head as far behind as the block allows
        assert_eq!(t.caught_in([3.0, 15.5, 3.0], [17.0, 15.5, 17.0]), None);
        // Out on the pier with the head at its foot
        let on = t.caught_in([33.0, 15.5, 10.0], [21.0, 15.5, 10.0]).unwrap();
        assert!((60.0..200.0).contains(&on), "{on}");
        // On the pier with the head across the square the feet are off it in time, and round the block for long
        let foot = t.caught_in([22.0, 15.5, 10.0], [2.0, 15.5, 2.0]);
        assert!(foot.is_none_or(|f| f > 1000.0), "{foot:?}");
    }

    #[test]
    fn the_head_below_a_grate_chases_only_the_lower_floor() {
        // A pier one place wide. The head has sixteen steps to get within 4.2 of the end.
        let grid = Grid::flat(3, 60, 15.5).with_grate((0, 3), (36, 60), 19.5);
        let t = Pursuit::make(&mut Nav::new(grid, 9.0));
        let head = [0.75, 15.5, 2.25];
        assert_eq!(t.caught_in([0.75, 15.5, 29.25], head), Some(16.0 * FRAMES));
        assert_eq!(t.caught_in([0.75, 19.5, 29.25], head), None);
        assert_eq!(t.caught_in([0.75, 19.5, 29.25], [0.75, 15.5, 29.25]), None);
    }

    #[test]
    fn a_pier_can_be_escaped_only_if_its_wall_can_be_climbed() {
        // Identical ground and heights, with and without a climbable face at the end.
        let head = [0.75, 15.5, 2.25];
        let feet = [0.75, 15.5, 23.25];
        let chase = |grid| Pursuit::make(&mut Nav::new(grid, 9.0)).caught_in(feet, head);
        let plain = Grid::shaped(3, 60, 15.5, 19.5, |_, z| z < 24.0);
        assert_eq!(chase(plain), Some(12.0 * FRAMES));
        assert_eq!(chase(Grid::flat(3, 60, 15.5).raised(48, 19.5)), None);
    }

    #[test]
    fn places_far_off_the_map_are_unknown() {
        let p = [0.0, 15.5, 0.0];
        let t = Pursuit::of(vec![p], vec![0]);
        for x in [100.0, -100.0, f32::MAX, f32::MIN, f32::INFINITY, f32::NAN] {
            assert_eq!(t.caught_in(p, [x, p[1], p[2]]), None);
        }
    }

    #[test]
    fn a_table_is_read_as_it_was_written() {
        let t = Pursuit::of(vec![[1.0, 2.0, 3.0], [4.0, 5.0, 6.0]], vec![0, 7, NEVER, 0]);
        let path = std::env::temp_dir().join(format!("pursuit-{}.bin", std::process::id()));
        t.write(&path).unwrap();
        let back = Pursuit::read(&path).unwrap();
        // A bogus count must fail before computing the square or narrowing place indices.
        std::fs::write(&path, [*MAGIC, u32::MAX.to_le_bytes()].concat()).unwrap();
        assert!(Pursuit::read(&path).is_err());
        std::fs::remove_file(&path).unwrap();
        assert_eq!((back.at, back.left), (t.at, t.left));
    }
}
