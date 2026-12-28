//! Lifebuoys: a teammate's, which comes before everything else, since two
//! down ends the job, and one's own, which swims to where it can be shot and calls for it.
//!
//! A player splatted is motion `Dead` for some 400 frames of the wave's timer, its `position`
//! standing where it was hit, 12 off on the other console, then for some 200 a ring falling in, at
//! its true place by then on both consoles, then a ring on the ground: `Walk` at 0.06 a frame by
//! the stick, `Wait` without it, HP 1000 all along. Only `Player::ring` tells that from a squid.

use crate::brain::{Brain, Decision, Feet, GunClass, Layer, Name, Proposal, SWIM, Shot};
use crate::control::{self, Action};
use crate::geom::{flat, toward};
use crate::gun;
use crate::world::{World, is_dead_motion};
use gameplay_data::state::Player;

/// Over the sea or a clear line nothing stops a shot at a ring this wide
const RING_RADIUS: f32 = 1.0;
/// How far over its place a ring is aimed at
const RING_AIM_UP: f32 = 0.5;
/// The way to a ring goes on to this near it while no shot can be taken
const RESCUE_NEAR: f32 = 2.0;
/// A ring's motion coming down, `Jump`
const RING_COMING_DOWN: u16 = 0x9b;
/// While it comes the feet go to this share of the gun's reach from it
const WAITS_AT: f32 = 0.6;
/// Among what goes first: under what the sea forces, `land` and `knocked` at 3.0, over all the rest
const RESCUE_VALUE: f32 = 2.9;
/// The name of the proposal, for the look ahead to tell it apart
pub(crate) const RESCUE: Name = "rescue";
/// A ring with a teammate up goes to them while they are this near, else to the basket
const TEAMMATE_NEAR: f32 = 40.0;
/// How near what it swims to a ring stops
const RING_THERE: f32 = 2.0;
/// The Help! signal: frames of the button, and from one press to the next
const HELP_FRAMES: u64 = 6;
const HELP_EVERY: u64 = 180;

impl Brain {
    /// The nearest ring there is: to it and shoot it. A ring the wave's end will bring back anyway, sooner than the feet can
    /// get in reach, is no wish
    pub(crate) fn rescue(&self, w: &World, out: &mut Vec<Proposal>) {
        let p = w.pos();
        let Some((mate, ring)) = w
            .mates_down()
            .map(|m| (m, m.position))
            .min_by(|a, b| flat(a.1, p).total_cmp(&flat(b.1, p)))
        else {
            return;
        };
        let far = flat(ring, p);
        let reach = gun::reach();
        if (far - reach).max(0.0) / SWIM > w.timer as f32 {
            return;
        }
        let at = [ring[0], ring[1] + RING_AIM_UP, ring[2]];
        let shot = Shot {
            class: GunClass::Rescue,
            point: at,
            vel: [0.0; 3],
            radius: RING_RADIUS,
            foe: None,
            kill_frames: 0.0,
            free: false,
            rim: None,
            patience: 0,
            hold_fire: false,
            window: None,
            back: None,
            worth_share: 1.0,
            bomb: false,
            throw: None,
            tail_toward: None,
        };
        // Splatted it is no ring yet, its place not where the ring will be, and its feet can do
        // nothing for it: the job goes on as it was. Then the ring comes down, for some 200 frames
        // of the wave's timer, and shots at it do nothing: to it, as work among work, for that
        // waiting at it took bites and a Fish Stick's rain with the gun silent
        if is_dead_motion(mate.motion) {
            return;
        }
        let coming_down = mate.motion == RING_COMING_DOWN;
        let mut i = Proposal::new(
            if coming_down {
                Layer::Work
            } else {
                Layer::Survive
            },
            RESCUE_VALUE,
            RESCUE,
            format!("player {} down {far:.1} off", mate.slot),
        );
        i.look = Some(at);
        i.swim = true;
        if coming_down {
            i.feet = Feet::To(ring, reach * WAITS_AT);
        } else {
            i.shot = Some(shot);
            i.feet = if self.can_fire_at(w, &shot) {
                Feet::Stay
            } else {
                Feet::To(ring, RESCUE_NEAR)
            };
        }
        out.push(i);
    }

    /// One's own ring: the stick for where it can be got at, and now and then the Help! signal
    pub fn lifebuoy(&mut self, w: &World) -> Decision {
        gun::hold_weapon(w.me.main);
        // What was under way is gone with the feet
        self.path.clear();
        self.wall = None;
        self.swim_jump = None;
        let here = w.pos();
        let goal = ring_goal(w, here);
        let dir = goal
            .filter(|q| flat(here, *q) > RING_THERE)
            .map(|q| toward(here, q));
        let stick = match (&w.view, dir) {
            (Some(view), Some(d)) => control::stick_for(view, d, 1.0),
            _ => control::stick_rest(),
        };
        let mut buttons = Vec::new();
        if w.f >= self.help_next {
            self.help_until = w.f + HELP_FRAMES;
            self.help_next = w.f + HELP_EVERY;
        }
        if w.f < self.help_until {
            buttons.push("up");
        }
        Decision {
            special: None,
            swim_jump: false,
            thunder: false,
            enemy_edge: None,
            leap: None,
            run_up: false,
            feet: "lifebuoy",
            why: goal.map_or_else(
                || "nowhere to go".to_string(),
                |q| {
                    format!(
                        "to {:.0} {:.0} from {:.0} {:.0}",
                        q[0], q[2], here[0], here[2]
                    )
                },
            ),
            gun: "",
            class: None,
            fired: false,
            target: None,
            err: (f32::NAN, f32::NAN),
            swim: false,
            lob: false,
            blocked: "",
            flick: 0,
            wall: None,
            wall_rise: None,
            action: Action {
                buttons,
                left_stick: Some(stick),
                gyro: Some(control::gyro_raw(0.0, 0.0)),
            },
            asked: dir,
            gun_on: None,
            zones: 0,
            path_left: 0,
            idle: false,
            hands: Vec::new(),
            rejected: Vec::new(),
            plan: String::new(),
            sums: String::new(),
            eel_race: self.eel_race,
            schedule: String::new(),
            risk: Default::default(),
            odds: Default::default(),
        }
    }
}

/// Where a ring goes: to the nearest teammate on their feet while one is near enough to come for it, else home
fn ring_goal(w: &World, here: [f32; 3]) -> Option<[f32; 3]> {
    let mate = w
        .mates_up()
        .map(|m: &Player| m.position)
        .min_by(|a, b| flat(*a, here).total_cmp(&flat(*b, here)))
        .filter(|q| flat(*q, here) < TEAMMATE_NEAR);
    mate.or(w.basket)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::world::Tracker;
    use crate::world::testing::*;

    /// A ring as the rows have it: a squid but for `ring`
    fn down(mut p: Player, slot: u8) -> Player {
        p.slot = slot;
        p.motion = 0x96;
        p.ring = 1;
        p
    }

    fn with_mate(me: Player, mate: Player, foes: Vec<gameplay_data::state::Entity>) -> World {
        let mut r = row(100, me, foes);
        r.players = Some(vec![me, mate]);
        let mut t = Tracker::default();
        t.see(&r).unwrap()
    }

    #[test]
    fn a_teammate_down_in_reach_is_stood_for_and_shot_before_anything() {
        let me = player([50.0, 15.5, 50.0]);
        let ring = down(player([50.0, 15.5, 56.0]), 1);
        let w = with_mate(
            me,
            ring,
            vec![salmonid(crate::world::KIND_CHUM, [50.0, 15.5, 46.0], 1000)],
        );
        let mut b = Brain::new(None);
        let d = b.decide(&w);
        assert_eq!(d.feet, RESCUE, "{} {:?}", d.why, d.rejected);
        assert_eq!(d.gun, RESCUE);
        assert_eq!(d.class, Some(GunClass::Rescue));
    }

    #[test]
    fn a_teammate_down_far_off_is_gone_to() {
        let me = player([50.0, 15.5, 50.0]);
        let ring = down(player([50.0, 15.5, 80.0]), 1);
        let w = with_mate(me, ring, vec![]);
        let mut b = Brain::new(None);
        let d = b.decide(&w);
        assert_eq!(d.feet, RESCUE, "{} {:?}", d.why, d.rejected);
        // Toward +z, the camera looking along +z
        assert!(d.action.left_stick.unwrap()[1] > control::stick_rest()[1]);
        assert!(!d.fired);
    }

    #[test]
    fn splatted_and_no_ring_yet_changes_nothing_and_a_ring_coming_down_is_not_shot() {
        let me = player([50.0, 15.5, 50.0]);
        let mut hit = down(player([50.0, 15.5, 56.0]), 1);
        hit.motion = 0x103;
        hit.ring = 0;
        hit.hp = 0;
        let w = with_mate(me, hit, vec![]);
        assert_ne!(Brain::new(None).decide(&w).feet, RESCUE);
        hit.motion = RING_COMING_DOWN;
        hit.ring = 1;
        let w = with_mate(me, hit, vec![]);
        let d = Brain::new(None).decide(&w);
        assert_eq!(d.feet, RESCUE, "{} {:?}", d.why, d.rejected);
        assert!(!d.fired);
        assert_ne!(d.class, Some(GunClass::Rescue));
    }

    #[test]
    fn a_ring_the_waves_end_comes_for_first_is_left() {
        let me = player([50.0, 15.5, 50.0]);
        let ring = down(player([50.0, 15.5, 80.0]), 1);
        let mut r = row(100, me, vec![]);
        r.players = Some(vec![me, ring]);
        r.timer_frames = 30;
        let w = Tracker::default().see(&r).unwrap();
        let mut b = Brain::new(None);
        assert_ne!(b.decide(&w).feet, RESCUE);
    }

    #[test]
    fn a_charge_is_held_and_let_go_with_the_aim_on_and_a_tap_lets_go_at_once() {
        let me = player([50.0, 15.5, 50.0]);
        let mut b = Brain::new(None);
        let w = Tracker::default().see(&row(100, me, vec![])).unwrap();
        crate::gun::hold_for_test(crate::gun::Weapon {
            fire: crate::gun::Fire::Charge,
            charge_frames: 10,
            ..crate::gun::Weapon::SPLATTERSHOT
        });
        assert!(b.pull(&w, false, false));
        let mut later = w.clone();
        later.f += 20;
        // Charged and the aim not on: it holds
        assert!(b.pull(&later, false, false));
        // On: it lets go, and comes up again only after that
        assert!(!b.pull(&later, true, false));
        assert!(!b.pull(&later, true, false));
        crate::gun::hold_for_test(crate::gun::Weapon {
            fire: crate::gun::Fire::Tap,
            shot_frames: 10.0,
            ..crate::gun::Weapon::SPLATTERSHOT
        });
        let mut b = Brain::new(None);
        let mut at = w.clone();
        let downs: Vec<bool> = (0..12)
            .map(|k| {
                at.f = w.f + k;
                b.pull(&at, true, false)
            })
            .collect();
        assert_eq!(downs.iter().filter(|d| **d).count(), 4);
        assert!(downs[0] && downs[1] && !downs[2] && downs[10]);
        crate::gun::hold_for_test(crate::gun::Weapon::SPLATTERSHOT);
    }

    #[test]
    fn nobody_down_is_no_rescue() {
        let me = player([50.0, 15.5, 50.0]);
        let mut up = player([50.0, 15.5, 56.0]);
        up.slot = 1;
        let w = with_mate(me, up, vec![]);
        let mut b = Brain::new(None);
        assert_ne!(b.decide(&w).feet, RESCUE);
    }

    #[test]
    fn ones_own_ring_swims_home_and_calls_for_help() {
        if !tables_here() {
            return;
        }
        let me = down(player([50.0, 15.5, 50.0]), 0);
        let w = Tracker::default().see(&row(100, me, vec![])).unwrap();
        let mut b = Brain::new(None);
        let d = b.lifebuoy(&w);
        assert!(d.action.buttons.contains(&"up"));
        assert_ne!(d.action.left_stick.unwrap(), control::stick_rest());
        // Not the next frame again
        let mut r = row(110, me, vec![]);
        r.f = 110;
        let w = Tracker::default().see(&r).unwrap();
        assert!(!b.lifebuoy(&w).action.buttons.contains(&"up"));
    }

    #[test]
    fn a_ring_goes_to_a_teammate_near_rather_than_home() {
        let me = down(player([50.0, 15.5, 50.0]), 0);
        let mut up = player([60.0, 15.5, 50.0]);
        up.slot = 1;
        let mut r = row(100, me, vec![]);
        r.players = Some(vec![me, up]);
        let w = Tracker::default().see(&r).unwrap();
        // The camera looking along +z: world -x is its right
        let goal = ring_goal(&w, w.pos()).unwrap();
        assert_eq!(goal, up.position);
        let d = Brain::new(None).lifebuoy(&w);
        assert!(d.action.left_stick.unwrap()[0] < control::stick_rest()[0]);
    }

    #[test]
    fn a_chum_after_a_teammate_well_off_is_nothing_to_run_from() {
        let me = player([50.0, 15.5, 50.0]);
        let mut other = player([50.0, 15.5, 20.0]);
        other.slot = 1;
        let mut after_them = salmonid(crate::world::KIND_CHUM, [50.0, 15.5, 30.0], 1000);
        after_them.target = 1;
        let mut after_me = salmonid(crate::world::KIND_CHUM, [50.0, 15.5, 42.0], 1000);
        after_me.target = 0;
        after_me.record = 2;
        let w = with_mate(me, other, vec![after_them, after_me]);
        let fc = crate::danger::Forecast::new(&w);
        assert_eq!(fc.chasers.len(), 1);
        assert_eq!(fc.chasers[0].key.0, 2);
        assert_eq!(fc.after_mate.len(), 1);
        // Right here it counts, whoever it is after
        let mut close = salmonid(crate::world::KIND_CHUM, [50.0, 15.5, 46.0], 1000);
        close.target = 1;
        let w = with_mate(me, other, vec![close]);
        assert_eq!(crate::danger::Forecast::new(&w).chasers.len(), 1);
        // And with the teammate down, it is after these feet next
        let w = with_mate(me, down(other, 1), vec![after_them]);
        assert_eq!(crate::danger::Forecast::new(&w).chasers.len(), 1);
    }
}
