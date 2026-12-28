//! The ink along one lane of a wall. Paint on the floor or round a corner says nothing about
//! this face, so each band is looked up halfway into it.

use crate::geom::{flat, toward};
use crate::paint::PaintMap;
use crate::walls::{self, Up};

#[derive(Clone, Copy, Debug)]
pub(crate) struct Strip {
    height: f32,
    ours: f32,
}

impl Strip {
    pub fn held(self) -> bool {
        self.height > 0.0 && self.ours >= self.height
    }

    pub fn any(self) -> bool {
        self.ours > 0.0
    }

    pub fn paint(self) -> i32 {
        if self.held() {
            0
        } else {
            walls::paint_frames_about(self.height - self.ours).round() as i32
        }
    }

    pub fn frames(self) -> f32 {
        if !self.any() {
            return walls::paint_frames_about(self.height) + self.height / walls::SWIM_UP;
        }
        (self.paint() + rise_frames(self.height, true) + LIP + VAULT) as f32
    }
}

// A map is immutable. Keep only this reading's words, never any branch's
// shots. A Weak distinguishes jobs with the same map number without keeping
// the atlas alive. This avoids a chart walk per band per tree node.
#[derive(Default)]
struct Cache {
    map: std::sync::Weak<ink_map::InkMap>,
    lanes: std::collections::HashMap<[u32; 6], (u32, bool)>,
}
thread_local! {
    static CACHE: std::cell::RefCell<Cache> = std::cell::RefCell::default();
}

fn sample(paint: &PaintMap, up: &Up) -> Option<f32> {
    let height = up.top[1] - up.base[1];
    if !(0.0..=8.0).contains(&height) || height == 0.0 || up.hold.is_some() {
        return None;
    }
    let out = toward(up.top, up.base);
    let n = (height / 0.25).ceil() as u32;
    let band = height / n as f32;
    let point = |i: u32| [up.face[0], up.base[1] + (i as f32 + 0.5) * band, up.face[2]];
    let (bits, known) = if paint.reading_fresh()
        && let Some(map) = paint.ink()
    {
        CACHE.with_borrow_mut(|c| {
            if !std::ptr::eq(c.map.as_ptr(), map.as_ref()) {
                c.map = std::sync::Arc::downgrade(&map);
                c.lanes.clear();
            }
            let key = [
                up.face[0], up.face[2], up.base[1], up.top[1], out[0], out[1],
            ]
            .map(f32::to_bits);
            *c.lanes.entry(key).or_insert_with(|| {
                let mut bits = 0;
                let mut known = false;
                for i in 0..n {
                    match map.owner_on(point(i), [out[0], 0.0, out[1]]) {
                        ink_map::Owner::Unknown => continue,
                        ink_map::Owner::Ours => bits |= 1 << i,
                        _ => {}
                    }
                    known = true;
                }
                (bits, known)
            })
        })
    } else {
        (0, false)
    };
    let end = (0..n).find(|&i| bits & (1 << i) == 0);
    match end {
        None => Some(up.top[1]),
        Some(0) if !known => None,
        Some(i) => Some(up.base[1] + i as f32 * band),
    }
}

/// Same outward normal as WallMove::face_out and PaintMap::wall_held.
/// A dry or unknown band stops the continuous strip, even with ink above.
pub(crate) fn held(paint: &PaintMap, up: &Up) -> Option<f32> {
    sample(paint, up)
}

pub(crate) fn same_lane(a: &Up, b: &Up) -> bool {
    let d = toward(a.top, a.base);
    let e = toward(b.top, b.base);
    let side = (a.face[0] - b.face[0]) * d[0] + (a.face[2] - b.face[2]) * d[1];
    d[0] * e[0] + d[1] * e[1] > 0.95
        && side.abs() <= 0.25
        && flat(a.face, b.face) <= 0.55
        && a.base[1] <= b.base[1] + 0.25
        && a.top[1] >= b.top[1] - 0.1
}

pub(crate) fn in_run(paint: &PaintMap, up: &Up, strips: &[Up]) -> Strip {
    let height = up.top[1] - up.base[1];
    let ours = if strips.iter().any(|s| same_lane(s, up)) {
        height
    } else {
        sample(paint, up).unwrap_or(up.base[1]) - up.base[1]
    };
    Strip { height, ours }
}

// They cross the plane of the lip 5 to 6 frames after reaching its Y and settle another 24 to 28 frames
// on. Kept bots often let ZL go early and land sooner.
const JUMP: i32 = 8;
const JUMP_SPEED: f32 = 0.1;
// On first attaching after the jump the rows climb at the unboosted
// rate until B can pulse against the wall (walls::WALL_B_EVERY).
const ATTACH: i32 = 8;
const SWIM: f32 = 0.096;
const LIP: i32 = 6;
const VAULT: i32 = 22;
const INSIDE: f32 = 0.7;

fn rise_frames(height: f32, jump: bool) -> i32 {
    let first = if jump { JUMP + ATTACH } else { 0 };
    first + ((height - rise(first, jump)).max(0.0) / walls::SWIM_UP).ceil() as i32
}

fn rise(t: i32, jump: bool) -> f32 {
    let j = if jump { t.min(JUMP) } else { 0 };
    let attach = if jump { (t - j).min(ATTACH) } else { 0 };
    j as f32 * JUMP_SPEED + attach as f32 * SWIM + (t - j - attach) as f32 * walls::SWIM_UP
}

/// Motion from takeoff to first support. Also used to replay measured rows.
#[derive(Clone, Copy, Debug)]
pub struct Climb {
    from: [f32; 3],
    up: Up,
    rise: i32,
    jump: bool,
    inside: f32,
}

impl Climb {
    pub fn new(up: Up, from: [f32; 3], jump: bool) -> Self {
        let height = (up.top[1] - from[1]).max(0.0);
        let jump = jump && height > crate::nav::JUMP_UP;
        Self {
            up,
            from,
            jump,
            // Even a reattachment just below the lip must reach its lane.
            rise: rise_frames(height, jump)
                .max((flat(from, up.face) / crate::brain::SWIM).ceil() as i32),
            inside: INSIDE,
        }
    }

    pub(crate) fn jumping(self, t: i32) -> bool {
        self.jump && t < JUMP
    }

    /// The way out from the wall
    pub fn out(self) -> [f32; 2] {
        crate::geom::toward(self.up.top, self.up.base)
    }

    pub fn lip(self) -> i32 {
        self.rise + LIP
    }

    pub fn frames(self) -> i32 {
        self.lip() + VAULT
    }

    pub(crate) fn short_landing(&mut self) {
        self.inside = flat(self.up.face, self.up.top);
    }

    pub fn at(self, elapsed: i32) -> [f32; 3] {
        let t = elapsed.clamp(0, self.frames());
        let up = self.up;
        let d = toward(up.base, up.top);
        let mut q = up.face;
        if t < self.rise {
            q[1] = (self.from[1] + rise(t, self.jump)).min(up.top[1]);
            let run = (flat(self.from, up.face) / crate::brain::SWIM)
                .ceil()
                .max(1.);
            let left = (1. - t as f32 / run).max(0.);
            for i in [0, 2] {
                q[i] += (self.from[i] - up.face[i]) * left;
            }
        } else {
            let over = ((t - self.rise) as f32 / LIP as f32).min(1.);
            let v = (t - self.lip()).max(0) as f32 / VAULT as f32;
            // At the lip the capsule is still turning upright. Carry it forward in the air, gaining
            // about 0.055/frame by touchdown.
            let inside = 0.06 * over + (self.inside - 0.06) * v * (0.25 + 0.75 * v);
            q[0] += d[0] * inside;
            q[2] += d[1] * inside;
            q[1] = up.top[1] + 0.6 * over * (1. - v) + 2.8 * v * (1. - v);
        }
        q
    }
}
