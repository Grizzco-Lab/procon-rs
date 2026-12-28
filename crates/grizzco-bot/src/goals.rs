//! The kills there are to be had now: every boss alive, with its window in frames, where its eggs would come down and the gun's shot at it.

use crate::brain::{Brain, GunClass, Shot};
use crate::danger::{EelNow, Forecast};
use crate::geom::flat;
use crate::gun;
use crate::rollout::banked_by_the_end;
use crate::schedule::KillFacts;
use crate::tactics::{BODY, EEL_DRIVER_WIDE};
use crate::world::{Foe, KIND_EEL, KIND_PILLAR, KIND_SNATCHER, KIND_STINGER, World, is_lesser};

/// A Salmonid's record and activation
pub type Key = (u16, u16);

/// A boss to be killed
#[derive(Clone, Debug)]
pub struct Goal {
    pub key: Key,
    pub kind: u8,
    /// The eggs of it that can still be banked before the wave ends
    pub worth: f32,
    /// The first frame from now it can be killed at
    pub from: f32,
    /// Where its eggs come down, killed where it stands
    pub drops: [f32; 3],
    /// Golden eggs its kill drops
    pub eggs: f32,
    /// A shot at its point now, if there is one
    pub shot: Option<Shot>,
}

/// A kill's frames of fire past its HP's: the settle of the aim
const SETTLES: f32 = 10.0;
/// How high over the ground what is shot at Fish Sticks' fish is
const FISH_STAND_NEAR: f32 = 1.5;
/// The most frames a Fish Stick's kill by the law is followed for
pub(crate) const FISH_KILL_MOST: f32 = 480.0;
/// With the feet on a Fish Stick's top: its first fish dies a shot's frames after the gun is on it,
/// and the rest one each this many frames: its ring turns 3 degrees an update at its cap, 45
/// between fish, 15 updates a fish past an aim held still, and the aim swept against it at 0.75 a
/// frame meets the next in 12
const FISH_TOP_EVERY: f32 = 12.0;
/// How far off a Fish Stick's axis and how far under its top the feet count as on it (`rollout`'s `COLUMN_ON_TOP`, `COLUMN_UNDER`)
const FISH_TOP_WIDE: f32 = 3.0;
const FISH_TOP_UNDER: f32 = 0.6;
/// The feet up a Fish Stick's side: this near its axis and this far over its foot
const FISH_SIDE: f32 = 1.6;
const FISH_SIDE_OVER: f32 = 1.0;
/// A Flipper-Flopper's down on its painted ring: the most it takes at once and the HP it leaves at
/// the least
const FLIPPER_DOWN_TAKES: f32 = 9000.0;
const FLIPPER_DOWN_KEEPS: f32 = 2000.0;
/// Its state down, and the most HP it has once its down's damage is in (the down's 9000 leaves at
/// most 3000)
const FLIPPER_DOWN: u8 = 9;
pub(crate) const FLIPPER_HP: i32 = 12000;
const FLIPPER_AFTER_DOWN: f32 = FLIPPER_HP as f32 - FLIPPER_DOWN_TAKES;

/// The same tie order for the planner's goals and the gun at a present.
pub(crate) fn order_kills(goals: &mut [Goal]) {
    // The kills first by the eggs they drop in time, then by how soon they may come, then by their records
    goals.sort_by(|a, b| {
        b.worth
            .total_cmp(&a.worth)
            .then(a.from.total_cmp(&b.from))
            .then(a.key.cmp(&b.key))
    });
}

/// The bosses to kill now, those with the most eggs still to be banked first
pub fn list(brain: &Brain, w: &World, fc: &Forecast) -> Vec<Goal> {
    let mut goals: Vec<Goal> = w
        .foes
        .iter()
        .filter(|s| s.alive() && !is_lesser(s.raw.kind))
        .filter_map(|s| kill_goal_of(brain, w, fc, s))
        .collect();
    order_kills(&mut goals);
    goals
}

/// A boss's kill: its eggs if they can still be banked, its window and the places it is done from
pub(crate) fn kill_goal_of(brain: &Brain, w: &World, fc: &Forecast, s: &Foe) -> Option<Goal> {
    let facts = brain.kill_facts(w, s)?;
    Some(kill_goal(brain, w, fc, s, &facts, w.timer.max(0) as f32))
}

fn kill_goal(
    brain: &Brain,
    w: &World,
    fc: &Forecast,
    s: &Foe,
    facts: &KillFacts,
    timer: f32,
) -> Goal {
    let p = w.pos();
    let hp = s.hp_all().max(0) as f32;
    let shots = hp / gun::shot_damage() * gun::shot_frames();
    let mut fire = shots + SETTLES;
    let mut from = facts.opens.max(facts.arrives);
    let mut shot: Option<Shot> = None;
    match s.raw.kind {
        KIND_EEL => {
            if let Some(eel) = fc.eel.as_ref() {
                let driver = eel.driver.unwrap_or_else(|| eel.tail());
                let mut sh = Shot::at(GunClass::Window, s, driver, EEL_DRIVER_WIDE);
                sh.vel = [0.0; 3];
                // Open as long as the wave is: its driver's coming by is its window, where the feet
                // are
                sh.window = Some((0.0, timer));
                // Its kill is its driver's HP alone, the rest of the body takes none
                sh.kill_frames = eel.hp as f32 / gun::shot_damage() * gun::shot_frames();
                fire = sh.kill_frames + SETTLES;
                shot = Some(sh);
                from = eel_first_in_reach(eel, p);
                if from == f32::INFINITY {
                    from = facts.arrives;
                }
            }
        }
        KIND_STINGER => {
            // Its pots from the bottom up, two shots each, its point the lowest that is left
            let pots = s.parts_left().max(1) as f32;
            fire = pots * crate::schedule::pot_frames() + SETTLES;
            let point = (0..crate::beam::POTS)
                .filter_map(|slot| s.weak(slot).filter(|_| part_hp(s, slot) > 0))
                .min_by(|a, b| a[1].total_cmp(&b[1]))
                .unwrap_or([s.pos[0], s.pos[1] + 1.0, s.pos[2]]);
            let mut sh = Shot::at(GunClass::Window, s, point, 1.0);
            sh.vel = [0.0; 3];
            sh.window = Some((0.0, timer));
            sh.kill_frames = fire;
            shot = Some(sh);
        }
        KIND_PILLAR => {
            // One fish each 15 frames with the trigger held
            let fish = s.parts_left().max(1) as f32;
            fire = fish * 15.0 + SETTLES;
            let axis = crate::tactics::landing_of(s).unwrap_or(s.pos);
            // With the feet on its top, from there: a shot's frames to the first fish and one each
            // [`FISH_TOP_EVERY`] after, not from the plan's stand below wherever the feet are Up
            // its side the feet are on their way to its top, and its kill is the top's
            let on_top = flat(axis, p) < FISH_TOP_WIDE
                && p[1] >= axis[1] + crate::tactics::PILLAR_TOP - FISH_TOP_UNDER;
            let up_its_side = flat(axis, p) < FISH_SIDE && p[1] >= axis[1] + FISH_SIDE_OVER;
            let top_fire = (on_top || up_its_side)
                .then(|| gun::shot_frames() + FISH_TOP_EVERY * (fish - 1.0) + SETTLES);
            if let Some(top) = top_fire {
                fire = top;
            }
            // The spot is the one the gun is put on from the feet that fire
            // ([`crate::fishlaw::spot`]): from the plan's stand only while the feet have none in
            // reach, under the game's law; before it, the plan's stand's first, wherever the feet
            // were
            let from_stand = || {
                brain
                    .fish_stand
                    .and_then(|c| crate::stands::fish_in_reach(axis, c.stand))
            };
            let angle = crate::stands::fish_in_reach(axis, p).or_else(from_stand);
            if let Some(angle) = angle {
                let spot = crate::tactics::fish_place(axis, angle);
                // Under the game's law its kill's frames are the law's: the spot held from the plan's stand (the feet without one) from when
                // its shots can begin, its fish where their orbit has them ([`crate::fishlaw::kill_frames`]); not all dead in
                // [`FISH_KILL_MOST`], that long
                if let Some(f) = crate::fishlaw::Fish::of(s, facts.opens) {
                    let stand = brain
                        .fish_stand
                        .filter(|c| flat(c.axis, axis) < 1.0)
                        .map_or(p, |c| c.stand);
                    let grid = brain.nav.as_ref().map(|n| &n.grid);
                    fire = crate::fishlaw::kill_frames(&f, stand, from, FISH_KILL_MOST, grid)
                        .map_or(FISH_KILL_MOST, |k| k + SETTLES);
                }
                if let Some(top) = top_fire {
                    fire = top;
                }
                let mut sh = Shot::at(GunClass::Task, s, spot, FISH_STAND_NEAR);
                sh.vel = [0.0; 3];
                sh.kill_frames = fire;
                // Its fish come in a shot's reach as it lands and not before
                sh.window = Some((facts.opens, timer.max(facts.opens + fire)));
                shot = Some(sh);
            }
        }
        KIND_SNATCHER => {
            if let Some(cut) = w.basket.and_then(|b| crate::schedule::snatcher_cut(s, b)) {
                from = cut.from;
                let mut sh = Shot::at(GunClass::Window, s, cut.at, 1.0);
                sh.window = Some((cut.from, cut.to));
                sh.kill_frames = fire;
                shot = Some(sh);
            } else {
                let mut sh = Shot::at(
                    GunClass::Window,
                    s,
                    [s.pos[0], s.pos[1] + BODY, s.pos[2]],
                    1.0,
                );
                sh.kill_frames = fire;
                shot = Some(sh);
            }
        }
        crate::world::KIND_FLYFISH => {}
        crate::world::KIND_STEELHEAD => {
            // Where the bomb is, or will come up, as the hands aim (`tactics`' steelhead)
            let weak = s.raw.hp[0].max(0) as f32;
            fire = weak / gun::shot_damage() * gun::shot_frames() + SETTLES;
            let to_me = crate::geom::toward(s.pos, p);
            let up_there = [
                s.pos[0] + to_me[0] * crate::tactics::STEEL_WEAK_OFF,
                s.pos[1] + crate::tactics::STEEL_WEAK_UP,
                s.pos[2] + to_me[1] * crate::tactics::STEEL_WEAK_OFF,
            ];
            let out = matches!(s.raw.behaviour_state, 5 | 6)
                && s.raw.flags & 1 != 0
                && s.raw.state_time >= crate::tactics::STEEL_WEAK_SETTLED;
            let point = if out {
                s.aim_weak().unwrap_or(up_there)
            } else {
                up_there
            };
            let mut sh = Shot::at(GunClass::Window, s, point, 1.0);
            sh.kill_frames = fire;
            sh.window = Some((facts.opens, facts.opens + facts.lasts.max(fire)));
            shot = Some(sh);
        }
        crate::world::KIND_DRIZZLER => {
            let point = [
                s.pos[0],
                s.pos[1] + crate::bosslaw::RAIN_INSIDE_UP,
                s.pos[2],
            ];
            let mut sh = Shot::at(GunClass::Window, s, point, 1.0);
            sh.vel = [0.0; 3];
            sh.kill_frames = fire;
            sh.window = Some((facts.opens, facts.opens + facts.lasts));
            shot = Some(sh);
        }
        crate::world::KIND_FLIPPER => {
            // Its down on its painted ring takes min(9000, HP - 2000) at once as it begins, the gun the rest ([`FLIPPER_DOWN_TAKES`]): while
            // its down is still to come, the gun's least work is what that leaves (shots before it under 1000 change nothing)
            let down_in = s.raw.behaviour_state == FLIPPER_DOWN
                && (s.raw.state_time >= 1.0 || hp <= FLIPPER_AFTER_DOWN);
            let downs = if down_in || s.raw.behaviour_state != FLIPPER_DOWN {
                0.0
            } else {
                (hp - FLIPPER_DOWN_KEEPS).clamp(0.0, FLIPPER_DOWN_TAKES)
            };
            fire = (hp - downs) / gun::shot_damage() * gun::shot_frames() + SETTLES;
            let mut sh = Shot::at(
                GunClass::Window,
                s,
                [s.pos[0], s.pos[1] + BODY, s.pos[2]],
                1.0,
            );
            sh.kill_frames = fire;
            sh.window = Some((facts.opens, facts.opens + facts.lasts.max(fire)));
            shot = Some(sh);
        }
        _ => {
            let mut sh = Shot::at(
                GunClass::Window,
                s,
                [s.pos[0], s.pos[1] + BODY, s.pos[2]],
                1.0,
            );
            sh.kill_frames = fire;
            sh.window = Some((facts.opens, facts.opens + facts.lasts.max(fire)));
            shot = Some(sh);
        }
    }
    // What comes over the basket's time left in: what it drops, when it can be killed, and the trip
    let meet = (from + fire).min(timer);
    let eggs = facts.eggs * banked_by_the_end(w, facts.place, meet, facts.eggs.max(1.0));
    Goal {
        key: s.key(),
        kind: s.raw.kind,
        worth: eggs,
        from,
        drops: facts.place,
        eggs: facts.eggs,
        shot,
    }
}

/// The first frame from now an Eel's driver is in reach of the feet as it goes on along its body,
/// with its body not in the way
fn eel_first_in_reach(eel: &EelNow, p: [f32; 3]) -> f32 {
    let mut t = 0.0f32;
    while t <= 600.0 {
        let tail = eel.under_driver(t, None);
        let driver = eel.driver_over(tail);
        if gun::reaches(p, driver, EEL_DRIVER_WIDE)
            && !crate::danger::body_blocks(&eel.body_in(t), p, tail)
        {
            return t;
        }
        t += 15.0;
    }
    f32::INFINITY
}

/// HP of a receiver by its place
fn part_hp(s: &Foe, slot: usize) -> i32 {
    const HP_RECEIVERS: usize = gameplay_data::state::HP_RECEIVERS;
    if slot < HP_RECEIVERS {
        s.raw.hp[slot]
    } else {
        s.raw.hp_past[slot - HP_RECEIVERS]
    }
}
