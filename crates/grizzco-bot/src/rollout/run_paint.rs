//! The floor a run has painted over the map it began with. A shot paints when it lands; where
//! two land together the later one has the place.

use super::{
    Brain, HEAL_KID, HEAL_SQUID, HEAL_WAIT, Look, Owner, PAINT_AHEAD_FROM, PAINT_AHEAD_HALF, State,
    track,
};
use crate::own_paint::Stamp;
use alloc::sync::Arc;

const SIDE: usize = 32;
const CELL: f32 = 8.;
const HEIGHT: f32 = 1.5;

#[derive(Clone, Copy)]
enum Shape {
    Disk(f32),
    OwnDisk(f32),
    Hoop(f32, Owner),
    Ellipse([f32; 2], f32, f32),
    Strip([f32; 2], f32),
    Shot(Stamp),
}

#[derive(Clone, Copy)]
struct Mark {
    at: i64,
    p: [f32; 3],
    shape: Shape,
}

impl Mark {
    fn covers(&self, q: [f32; 3]) -> Option<Owner> {
        if let Shape::Hoop(rr, owner) = self.shape {
            let h = q[1] - self.p[1];
            return ((h.is_nan() || (-4.0..=3.5).contains(&h))
                && (q[0] - self.p[0]).powi(2) + (q[2] - self.p[2]).powi(2) <= rr)
                .then_some(owner);
        }
        if (q[1] - self.p[1]).abs() >= HEIGHT {
            return None;
        }
        let (x, z) = (q[0] - self.p[0], q[2] - self.p[2]);
        match self.shape {
            Shape::Hoop(..) => unreachable!(),
            Shape::OwnDisk(rr) => (x * x + z * z <= rr).then_some(Owner::Ours),
            Shape::Disk(rr) => (x * x + z * z <= rr).then_some(Owner::Enemy),
            Shape::Ellipse([a, b], along, across) => {
                let u = (x * a + z * b) * along;
                let v = (x * b - z * a) * across;
                (u * u + v * v <= 1.).then_some(Owner::Enemy)
            }
            Shape::Strip([a, b], len) => ((x * a + z * b).abs() <= len
                && (x * b - z * a).abs() <= PAINT_AHEAD_HALF)
                .then_some(Owner::Ours),
            Shape::Shot(s) => s.covers(q).then_some(Owner::Ours),
        }
    }
}

/// The marks of a cell, the newest block first. In a block's own allocation, so that a branch's first mark there copies one thing and grows none
#[derive(Clone)]
struct Bin {
    newest: i64,
    marks: [Mark; BLOCK],
    used: usize,
    older: Option<Arc<Bin>>,
}

const BLOCK: usize = 8;

impl Bin {
    fn add(slot: &mut Option<Arc<Self>>, mark: Mark) {
        if let Some(bin) = slot.as_mut().filter(|b| b.used < BLOCK) {
            let b = Arc::make_mut(bin);
            b.newest = b.newest.max(mark.at);
            b.marks[b.used] = mark;
            b.used += 1;
        } else {
            // A job can paint the same ground thousands of times
            *slot = Some(Arc::new(Self {
                newest: slot.as_ref().map_or(mark.at, |b| b.newest.max(mark.at)),
                marks: [mark; BLOCK],
                used: 1,
                older: slot.take(),
            }));
        }
    }

    fn owner(&self, q: [f32; 3], at: i64) -> Option<(Owner, i64)> {
        let mut bin = self;
        let mut best = None;
        let mut after = i64::MIN;
        loop {
            if bin.newest <= after {
                break;
            }
            for m in bin.marks[..bin.used].iter().rev() {
                if m.at <= at
                    && m.at > after
                    && let Some(o) = m.covers(q)
                {
                    best = Some((o, m.at));
                    after = m.at;
                    if after == at {
                        return best;
                    }
                }
            }
            let Some(past) = &bin.older else { break };
            bin = past;
        }
        best
    }
}

type Row = [Option<Arc<Bin>>; SIDE];

/// Only landed marks cross the boundary to a public row.
#[derive(Clone, Default)]
pub(crate) struct Floor(Arc<[Option<Arc<Row>>; SIDE]>);

fn index(x: f32) -> usize {
    (((x / CELL).floor() + (SIDE / 2) as f32) as usize).min(SIDE - 1)
}

impl Floor {
    fn put(&mut self, m: Mark, r: f32) {
        if !super::finite(m.p) || !r.is_finite() {
            return;
        }
        let rows = Arc::make_mut(&mut self.0);
        for row in &mut rows[index(m.p[2] - r)..=index(m.p[2] + r)] {
            let bins = Arc::make_mut(row.get_or_insert_with(Arc::default));
            for bin in &mut bins[index(m.p[0] - r)..=index(m.p[0] + r)] {
                Bin::add(bin, m);
            }
        }
    }

    pub(crate) fn owner(&self, q: [f32; 3], at: i64) -> Option<(Owner, i64)> {
        self.0[index(q[2])].as_ref()?[index(q[0])]
            .as_ref()?
            .owner(q, at)
    }
}

#[derive(Clone)]
pub(super) struct RunPaint {
    pub(super) floor: Floor,
    /// Which paint it is: another number with every mark put down in any run ([`next_paint`]), so that two with the same have the same floor
    pub(super) as_of: u64,
    pub(super) start: i64,
    // A splash's landing may already be known while it is still in flight.
    pending: Vec<(Mark, f32)>,
    pub(super) rings: Vec<Hoop>,
}

/// Keep the sampled floor current from the very same marks as Floor.
/// Reading every cell's whole paint history every frame dwarfs the look.
#[derive(Clone)]
pub(super) struct Hoop {
    pub key: crate::goals::Key,
    centre: [f32; 3],
    pub cells: Arc<crate::ring::Cells>,
    pub ours: u128,
    changes: Vec<(i64, u128, bool)>,
}

impl Hoop {
    fn mark(&mut self, m: Mark, radius: f32) {
        let near = radius + crate::danger::FLIPPER_RING;
        if (m.p[0] - self.centre[0]).abs() > near || (m.p[2] - self.centre[2]).abs() > near {
            return;
        }
        let mut ours = false;
        let mask = self.cells.mask(|q| {
            if (m.p[0] - q[0]).abs() <= radius
                && (m.p[2] - q[2]).abs() <= radius
                && let Some(owner) = m.covers(q)
            {
                ours = owner == Owner::Ours;
                return true;
            }
            false
        });
        if mask != 0 {
            let i = self.changes.partition_point(|c| c.0 <= m.at);
            self.changes.insert(i, (m.at, mask, ours));
        }
    }

    pub(super) fn sample(&mut self, at: i64) -> f32 {
        let n = self.changes.partition_point(|c| c.0 <= at);
        for (_, bits, ours) in self.changes.drain(..n) {
            if ours {
                self.ours |= bits
            } else {
                self.ours &= !bits
            }
        }
        self.cells.fraction(self.ours)
    }
}

fn next_paint() -> u64 {
    std::thread_local! {
        static LAST: core::cell::Cell<u64> = const { core::cell::Cell::new(0) };
    }
    LAST.set(LAST.get() + 1);
    LAST.get()
}

impl RunPaint {
    pub(super) fn new(brain: &Brain, f: u64) -> Self {
        Self {
            start: f as i64,
            as_of: next_paint(),
            floor: brain.paint.run.clone().unwrap_or_default(),
            pending: Vec::new(),
            rings: Vec::new(),
        }
    }

    pub(super) fn watch(
        &mut self,
        key: crate::goals::Key,
        centre: [f32; 3],
        cells: Arc<crate::ring::Cells>,
        ours: u128,
    ) {
        self.rings.push(Hoop {
            key,
            centre,
            cells,
            ours,
            changes: Vec::new(),
        });
    }

    fn put(&mut self, m: Mark, r: f32) {
        for ring in &mut self.rings {
            ring.mark(m, r);
        }
        self.floor.put(m, r);
        self.as_of = next_paint();
    }

    pub(super) fn own_disk(&mut self, at: i32, p: [f32; 3], radius: f32) {
        self.put(
            Mark {
                at: self.start + i64::from(at),
                p,
                shape: Shape::OwnDisk(radius * radius),
            },
            radius,
        );
    }

    pub(super) fn hoop(&mut self, at: i32, p: [f32; 3], owner: Owner) {
        const RADIUS: f32 = 6.4;
        self.put(
            Mark {
                at: self.start + i64::from(at),
                p,
                shape: Shape::Hoop(RADIUS * RADIUS, owner),
            },
            RADIUS,
        );
    }

    pub(super) fn enemy(&mut self, at: i32, p: [f32; 3], radius: f32) {
        self.put(
            Mark {
                at: self.start + i64::from(at),
                p,
                shape: Shape::Disk(radius * radius),
            },
            radius,
        );
    }

    pub(super) fn ellipse(&mut self, at: i32, p: [f32; 3], dir: [f32; 2], along: f32, across: f32) {
        self.put(
            Mark {
                at: self.start + i64::from(at),
                p,
                shape: Shape::Ellipse(dir, along.recip(), across.recip()),
            },
            along.max(across),
        );
    }

    pub(super) fn strip(&mut self, from: [f32; 3], d: [f32; 2], length: f32, down: f32) {
        let half = length * 0.5;
        let middle = PAINT_AHEAD_FROM + half;
        let p = [from[0] + d[0] * middle, from[1], from[2] + d[1] * middle];
        let m = Mark {
            at: self.start + down.ceil() as i64,
            p,
            shape: Shape::Strip(d, half),
        };
        self.pending.push((m, half + PAINT_AHEAD_HALF));
    }

    pub(super) fn shots(&mut self, shots: &mut Vec<Stamp>) {
        for s in shots.drain(..) {
            let m = Mark {
                at: s.frame.ceil() as i64,
                p: s.centre,
                shape: Shape::Shot(s),
            };
            self.pending.push((m, s.semi[1].max(s.semi[0])));
        }
    }

    pub(super) fn land(&mut self, t: i32) {
        self.pending.retain(|&(m, r)| {
            if m.at > self.start + i64::from(t) {
                return true;
            }
            for ring in &mut self.rings {
                ring.mark(m, r);
            }
            self.floor.put(m, r);
            self.as_of = next_paint();
            false
        });
    }

    pub(super) fn at(&self, q: [f32; 3], t: i32) -> Option<Owner> {
        self.floor.owner(q, self.start + i64::from(t)).map(|v| v.0)
    }
}

impl Brain {
    /// The marks the walkers leave. A run moves them a stretch at a time, so their place is taken
    /// between its ends at each frame a mark falls.
    pub(super) fn tracks(&self, look: &Look, st: &mut State, frames: i32) {
        let Some(paint) = &mut st.paint_run else {
            return;
        };
        for c in &mut st.comers {
            let eel = c.kind == crate::world::KIND_EEL;
            if (!eel && !crate::world::is_lesser(c.kind))
                || c.dying
                || c.rising
                || c.hp <= 0.
                || c.rest > 0.
            {
                continue;
            }
            let p = if eel { super::eel_actor(c) } else { c.pos };
            let from = c.track_from;
            if !from[0].is_finite() || (!eel && p[0] == from[0] && p[2] == from[2]) {
                continue;
            }
            let mut first = st.t - frames + 1;
            if let Some(i) = c.record.checked_sub(look.first_lesser)
                && let Some((born, ..)) = st.spawn_log.get(usize::from(i))
            {
                first = first.max(*born);
            }
            for t in first..=st.t {
                if let Some(radius) = c.track.tick(c.kind) {
                    let f = (t - first + 1) as f32 / (st.t - first + 1) as f32;
                    let at = core::array::from_fn(|i| from[i] + (p[i] - from[i]) * f);
                    self.footprint(paint, t, at, radius);
                }
            }
        }
    }

    pub(super) fn footprint(&self, paint: &mut RunPaint, at: i32, mut p: [f32; 3], r: f32) {
        if let Some(nav) = &self.nav {
            let Some(y) = track::ground(&nav.grid, nav.water, p) else {
                return;
            };
            p[1] = y;
        }
        paint.enemy(at, p, r * track::OPAQUE);
    }

    /// The old look sometimes consulted the opening map alone. Preserve that
    /// path when the live switch is off.
    pub(super) fn run_owner(&self, look: &Look, st: &State, q: [f32; 3]) -> Owner {
        if st.paint_run.is_some() {
            self.ground_of(look, st, q).0
        } else {
            self.paint.owner(q[0], q[2], look.w.f).0
        }
    }

    /// Whose ink the run's own marks have at a place, none where they have none. A mark goes over
    /// no ledge, water or grate.
    pub(super) fn stamp_at(&self, paint: &RunPaint, q: [f32; 3], t: i32) -> Option<Owner> {
        let word = paint.at(q, t)?;
        if let Some(nav) = &self.nav {
            track::ground(&nav.grid, nav.water, q)?;
        }
        Some(word)
    }
}

impl State {
    /// HP coming back over some frames: after a while without a hurt, slowly, and fast for a squid in our ink
    pub(super) fn recover(&mut self, owner: Owner, frames: i32, hurt: bool) {
        if hurt || owner == Owner::Enemy {
            self.heal_wait = HEAL_WAIT as i32;
            return;
        }
        let waits = self.heal_wait.min(frames);
        self.heal_wait -= waits;
        if self.hp > 0.0 {
            let a_frame = if !self.in_air && self.squid && owner == Owner::Ours {
                HEAL_SQUID
            } else {
                HEAL_KID
            };
            self.hp = (self.hp + a_frame * (frames - waits) as f32)
                .min(1000.0)
                .max(self.hp);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::danger::Forecast;
    use crate::rollout::fresh_lesser;
    use crate::world::{
        KIND_CHUM, KIND_COHOCK, KIND_EEL, KIND_SMALLFRY, Tracker,
        testing::{player, row},
    };

    #[test]
    fn landing_time_then_submission_order_wins_across_cells_and_forks() {
        let q = [8.1, 3., -0.1];
        let mut p = RunPaint::new(&Brain::new(None), 902);
        p.enemy(2, [7.9, 3., 0.1], 0.5);
        p.strip([6., 3., 0.], [1., 0.], 2., 6.);
        p.land(5);
        assert_eq!(p.at(q, 1), None);
        assert_eq!(p.at(q, 6), Some(Owner::Enemy));
        assert_eq!(p.at([8.1, 6., -0.1], 5), None);
        let sibling = p.clone();
        assert!(Arc::ptr_eq(&p.floor.0, &sibling.floor.0));
        p.land(6);
        // An actor simulated later in this step lands earlier. Cross several
        // chunks of the same cell to check prefix pruning as well.
        for _ in 0..40 {
            p.enemy(4, q, 0.4);
        }
        assert_eq!(p.at(q, 6), Some(Owner::Ours));
        assert_eq!(sibling.at(q, 6), Some(Owner::Enemy));
        p.enemy(6, q, 0.5);
        assert_eq!(p.at(q, 6), Some(Owner::Enemy));
        p.strip([6., 3., 0.], [1., 0.], 2., 7.);
        p.land(7);
        assert_eq!(p.at(q, 6), Some(Owner::Enemy));
        assert_eq!(p.at(q, 7), Some(Owner::Ours));
    }

    #[test]
    fn tracks_keep_their_own_countdowns_and_the_eel_samples_one_body() {
        for (kind, period, radius) in [
            (KIND_CHUM, 10, 1.2),
            (KIND_SMALLFRY, 7, 0.8),
            (KIND_COHOCK, 12, 1.6),
            (KIND_EEL, 10, 1.6),
        ] {
            let mut track = track::Track::default();
            for t in 0..=2 * period {
                assert_eq!(track.tick(kind), (t % period == 0).then_some(radius));
            }
        }
        assert_eq!(track::body_index(19), None);
        assert_eq!(track::body_index(20), Some(5));
        assert_eq!(track::body_index(60), Some(2));
    }

    #[test]
    fn a_resting_lesser_leaves_its_clock_alone_then_paints_along_its_walk() {
        let b = Brain::new(None);
        let w = Tracker::default()
            .see(&row(1, player([3., 0., 0.]), vec![]))
            .unwrap();
        let fc = Forecast::new(&w);
        let mut look = b.look_at(&w, &fc, &[]);
        look.play = true;
        let mut st = b.state_now(&look);
        st.comers.push(fresh_lesser(KIND_CHUM, 1, [0.; 3], w.pos()));
        st.t = 2;
        b.tracks(&look, &mut st, 2);
        assert_eq!(st.paint_run.as_ref().unwrap().at([0.; 3], 2), None);
        st.comers[0].pos = [12., 0., 0.];
        st.t = 14;
        b.tracks(&look, &mut st, 12);
        let p = st.paint_run.unwrap();
        assert_eq!(p.at([1., 0., 0.], 2), None);
        assert_eq!(p.at([1., 0., 0.], 3), Some(Owner::Enemy));
        assert_eq!(p.at([6., 0., 0.], 14), None);
        assert_eq!(p.at([11., 0., 0.], 12), None);
        assert_eq!(p.at([11., 0., 0.], 13), Some(Owner::Enemy));
    }
}
