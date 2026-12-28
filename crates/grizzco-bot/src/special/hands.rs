//! Triple Inkstrike on the pad. The click has the pad to itself until the game has taken it;
//! from then on the devices go beside the program's own feet: R by the clock, the camera on the
//! next device's place, no gun and no squid until the last is out.

use super::{DURATION, HOLDS, KEPT, LAUNCHES, PRESS, Volley, aim};
use crate::brain::Decision;
use crate::control::{self, Action, AimAhead, CameraLaw};
use crate::world::World;
use alloc::sync::Arc;
use serde_json::{Value, json};

const TRIPLE: u16 = 20014;
const MOTION: u16 = 343;
const ACK: u64 = 12;
/// A click is down so many frames: of 13 clicks of one present's length the game took 5
const HELD: u64 = 4;
const NAME: &str = "Triple Inkstrike";

/// The player's pose at a device's launch
#[derive(Clone, Copy)]
pub(crate) struct Release {
    pub f: u64,
    pub q: [f32; 3],
    pub velocity: [f32; 3],
    pub aim: [f32; 2],
    pub pitch: f32,
}

#[derive(Clone)]
pub(crate) struct Cast {
    pub volley: Volley,
    pub first: u64,
    /// The last click until the game takes it, then the special's first frame.
    pub start: u64,
    pub confirmed: bool,
    pub launches: [Option<Release>; 3],
    clicks: u8,
    said: bool,
}

impl Cast {
    /// The frame the game's clock has this update at
    fn at(&self, update: u32) -> u64 {
        self.start + u64::from(update)
    }
}

/// Per job. One copy travels with each branch request because planner threads have their own brains.
#[derive(Clone)]
pub(crate) struct Live {
    pub stock: u8,
    pub current: Option<Box<Cast>>,
    forecast: Option<Arc<Value>>,
    failed: Option<u64>,
    in_motion: bool,
    /// The first frame another press can be taken at, and for a look how many frames that is from its row
    ready: u64,
    pub wait: u32,
}

impl Default for Live {
    fn default() -> Self {
        Self {
            stock: 2,
            current: None,
            forecast: None,
            failed: None,
            in_motion: false,
            ready: 0,
            wait: 0,
        }
    }
}

impl Live {
    /// The ordinary three waves draw on one stock. Extra-wave replacement is a provisional one
    /// until the reader has the game's own count. World wave numbers start at zero.
    pub fn wave(&mut self, wave: i16) {
        let stock = if wave == 3 { 1 } else { self.stock };
        *self = Self {
            stock,
            ..Self::default()
        };
    }

    /// Motion is the positive acknowledgment. A tank rising to full by itself can also be a refill.
    pub fn observe(&mut self, w: &World) {
        if let Some(c) = &self.current {
            let lost =
                c.launches[2].is_none() && (crate::world::is_down(&w.me) || w.me.special != TRIPLE);
            if lost {
                // A later revive must not release an ordinary Splat Bomb on behalf of a lost action.
                self.failed = Some(w.f);
                self.forecast = None;
            }
            if lost || w.f >= c.at(KEPT) {
                self.current = None;
            }
        }
        let active =
            w.me.special == TRIPLE && w.me.motion == MOTION && !crate::world::is_down(&w.me);
        if active && !self.in_motion {
            self.ready = w.f + u64::from(super::LOCK);
            if let Some(c) = self.current.as_mut().filter(|c| !c.confirmed) {
                c.start = w.f;
                c.confirmed = true;
                self.stock = self.stock.saturating_sub(1);
            } else if self.current.is_none() {
                // A use already seen before the pad changes hands.
                self.stock = self.stock.saturating_sub(1);
            }
        }
        if let Some(c) = self.current.as_mut().filter(|c| c.confirmed) {
            for (i, at) in LAUNCHES.into_iter().enumerate() {
                if c.launches[i].is_none() && w.f >= c.at(at) {
                    let now = AimAhead::of_aim(w.me.aim, w.me.aim_pitch);
                    let [x, _, z] = now.aim();
                    c.launches[i] = Some(Release {
                        f: w.f,
                        q: w.pos(),
                        velocity: w.me.velocity,
                        aim: [x, z],
                        pitch: now.aim_pitch(),
                    });
                }
            }
        }
        self.in_motion = active;
    }

    /// The click the game has not taken yet: the pad is its own
    pub fn pressing(&self) -> Option<&Cast> {
        self.current.as_deref().filter(|c| !c.confirmed)
    }

    /// Devices still in the hand: R and the camera are theirs
    pub fn aiming(&self, f: u64) -> bool {
        self.current
            .as_ref()
            .is_some_and(|c| c.confirmed && f <= c.at(LAUNCHES[2]))
    }

    /// Frames the press's part has left.
    pub fn left(&self, f: u64) -> Option<u32> {
        self.pressing()
            .map(|c| (c.first + u64::from(PRESS)).saturating_sub(f).max(1) as u32)
    }

    /// The game has the press: the program goes on with what follows it
    pub fn played(&self) -> bool {
        self.current.as_ref().is_some_and(|c| c.confirmed)
    }

    pub fn stale(&self, made_of: u64) -> bool {
        self.failed.is_some_and(|f| made_of < f)
    }

    /// The first fresh look after refusal must find a way without relying on that action.
    pub fn for_look(&self, f: u64) -> Self {
        let mut live = self.clone();
        live.wait = self.ready.saturating_sub(f) as u32;
        if self.failed.is_some_and(|at| f < at + ACK) || self.in_motion && self.current.is_none() {
            live.stock = 0;
        }
        live
    }

    /// Keep the first forecast until confirmation, even across looks that carry its prefix.
    pub fn forecast(&mut self, line: &Value) {
        if let Some(s) = line.get("special").filter(|s| !s.is_null()) {
            self.forecast = Some(Arc::new(s.clone()));
        }
    }

    /// A newer look's places for the devices still in the hand
    pub fn retarget(&mut self, f: u64, volley: &Volley) {
        if self.aiming(f)
            && let Some(c) = &mut self.current
        {
            for i in 0..3 {
                if c.launches[i].is_none() {
                    c.volley.targets[i] = volley.targets[i];
                }
            }
        }
    }

    /// Only a decision made after the last action can spend another pouch.
    pub fn begin(&mut self, w: &World, made_of: u64, volley: &Volley) -> bool {
        if w.me.special != TRIPLE
            || self.stock == 0
            || self.in_motion
            || w.me.motion == MOTION
            || w.f < self.ready
            || self
                .current
                .as_ref()
                .is_some_and(|c| !c.confirmed || made_of < c.at(DURATION))
            || self.stale(made_of)
            || crate::world::is_down(&w.me)
        {
            return false;
        }
        self.current = Some(Box::new(Cast {
            volley: *volley,
            first: w.f,
            start: w.f,
            clicks: 0,
            confirmed: false,
            launches: [None; 3],
            said: false,
        }));
        true
    }

    /// A present of the press: the click, the feet along the volley's way, the camera already on the first device's place
    pub fn press(&mut self, w: &World, camera: &mut CameraLaw) -> Decision {
        let c = self.current.as_mut().expect("a press");
        let f = w.f;
        let mut buttons = Vec::new();
        let mut event = None;
        let mut failed = false;
        let mut hand = "aiming Triple Inkstrike";
        if c.clicks == 0 || f >= c.start + ACK {
            if c.clicks == 2 {
                hand = "Triple Inkstrike refused";
                failed = true;
                self.ready = f + u64::from(super::REFUSED);
                event =
                    Some(json!({"kind":"special_failed","f":f,"press":c.first,"stock":self.stock}));
            } else {
                if c.clicks == 1 {
                    event = Some(json!({"kind":"special_retry","f":f,"press":c.first}));
                }
                c.start = f;
                c.clicks += 1;
                buttons.push("r_stick");
                hand = "press Triple Inkstrike";
            }
        } else if f < c.start + HELD {
            buttons.push("r_stick");
        }
        let d = Decision {
            feet: "plan",
            why: hand.into(),
            asked: Some(c.volley.way),
            ..Decision::default()
        };
        let d = c.beside(w, camera, d, buttons, hand, event);
        if failed {
            self.current = None;
            self.forecast = None;
            self.failed = Some(f);
        }
        d
    }

    /// A present of the program's with devices still in the hand: its feet, R by the clock and the camera on the next device's place. A
    /// skipped present can make a throw late, never early.
    pub fn throw(&mut self, w: &World, camera: &mut CameraLaw, d: Decision) -> Decision {
        let c = self.current.as_mut().expect("a cast");
        // A squid's and the gun's buttons are of no use to it, and ZR has the last word on the game's own hold
        let mut buttons: Vec<_> = d
            .action
            .buttons
            .iter()
            .copied()
            .filter(|b| *b == "b")
            .collect();
        if HOLDS
            .iter()
            .any(|&(from, to)| (c.at(from)..c.at(to)).contains(&w.f))
        {
            buttons.push("r");
        }
        let mut event = None;
        if !c.said {
            c.said = true;
            let forecast = self.forecast.take();
            let planned = |k: &str| forecast.as_deref().and_then(|s| s.get(k));
            event = Some(json!({
                "kind":"special","f":c.start,"press":c.first,"clicks":c.clicks,
                "targets":c.volley.targets,"places":planned("places"),"kills":planned("kills"),"stock":self.stock,
                "motion":w.me.motion,"tank_full":w.me.ink >= 0.999,
            }));
        } else if let Some((i, r)) = c
            .launches
            .iter()
            .enumerate()
            .find_map(|(i, r)| r.filter(|r| r.f == w.f).map(|r| (i, r)))
        {
            event = Some(
                json!({"kind":"special_throw","f":w.f,"marker":i+1,"by":"clock",
                "target":c.volley.targets[i],"q":r.q,"velocity":r.velocity,"aim":r.aim,"pitch":r.pitch}),
            );
        }
        c.beside(w, camera, d, buttons, "throwing Triple Inkstrike", event)
    }
}

impl Cast {
    /// A decision's feet with the special's buttons and its camera: the same law as the gun's, with a device's own launch solution
    fn beside(
        &self,
        w: &World,
        camera: &mut CameraLaw,
        d: Decision,
        buttons: Vec<&'static str>,
        hand: &'static str,
        event: Option<Value>,
    ) -> Decision {
        let target = self
            .launches
            .iter()
            .position(Option::is_none)
            .map_or(self.volley.targets[2], |i| self.volley.targets[i]);
        let (dir, pitch) = aim(w.pos(), w.me.velocity, target);
        let now = AimAhead::of_aim(w.me.aim, w.me.aim_pitch);
        let err = now.bearing_to(dir);
        let stick = d
            .asked
            .zip(w.view)
            .map_or_else(control::stick_rest, |(way, v)| {
                control::stick_for(&camera.view_then(&v), way, 1.0)
            });
        camera.fast = false;
        let (gp, gy) = camera.turn(err, control::YAW_CAP, now.aim_pitch(), pitch, w.df, w.now_s);
        let mut hands = d.hands;
        hands.push(hand);
        Decision {
            gun: NAME,
            hands,
            action: Action {
                buttons,
                left_stick: Some(stick),
                gyro: Some(control::gyro_raw(gp, gy)),
            },
            err: (
                err,
                (pitch.clamp(-1., 1.).asin() - now.aim_pitch().asin()).to_degrees(),
            ),
            special: event.map(Box::new),
            class: None,
            fired: false,
            target: None,
            swim: false,
            lob: false,
            blocked: "",
            flick: 0,
            gun_on: None,
            ..d
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::brain::Brain;
    use crate::world::{
        Tracker,
        testing::{player, row},
    };

    fn view(f: u64, active: bool) -> World {
        let mut p = player([1., 15., 1.]);
        p.special = TRIPLE;
        if active {
            p.motion = MOTION;
        }
        Tracker::default().see(&row(f, p, vec![])).unwrap()
    }

    const VOLLEY: Volley = Volley {
        way: [0., 1.],
        targets: [[-9., 15., 11.], [1., 15., 17.], [9., 15., 11.]],
    };

    /// A present's decision of the program's own: another way, a jump, and the gun and the squid it cannot have
    fn own() -> Decision {
        Decision {
            asked: Some([1., 0.]),
            gun: "boss",
            fired: true,
            swim: true,
            action: Action {
                buttons: vec!["zr", "zl", "b"],
                ..Action::default()
            },
            ..Decision::default()
        }
    }

    #[test]
    fn a_click_has_the_pad_then_the_devices_go_beside_the_programs_feet() {
        let mut b = Brain::new(None);
        let start = view(100, false);
        let forecast = json!({"targets":VOLLEY.targets, "places":[[0.,1.,2.],null,null], "kills":[[250,10,7]]});
        b.special.forecast(&json!({"special":forecast}));
        assert!(b.special.begin(&start, 95, &VOLLEY));
        let first = b.press_special(&start);
        assert_eq!(first.action.buttons, ["r_stick"]);
        assert_eq!(
            first.action.left_stick,
            Some(control::stick_for(&start.view.unwrap(), VOLLEY.way, 1.))
        );
        assert_ne!(first.action.gyro.unwrap()[2], control::gyro_raw(0., 0.)[2]);
        assert_eq!((b.special.stock, b.special.left(100)), (2, Some(PRESS)));
        assert!(!b.special.begin(&start, 95, &VOLLEY));
        // Held a few frames
        assert_eq!(
            b.press_special(&view(101, false)).action.buttons,
            ["r_stick"]
        );
        let (mut held, mut thrown) = (vec![], vec![]);
        for f in 103..=103 + u64::from(LAUNCHES[2]) + 1 {
            let w = view(f, f < 120);
            b.special.observe(&w);
            assert!(b.special.pressing().is_none() && b.special.played());
            let on = f <= 103 + u64::from(LAUNCHES[2]);
            assert_eq!(b.special.aiming(f), on);
            if !on {
                break;
            }
            let d = b.throw_special(&w, own());
            assert_eq!((d.asked, d.swim, d.fired), (Some([1., 0.]), false, false));
            assert_eq!(d.action.buttons[0], "b");
            match d.action.buttons.get(1) {
                Some(&"r") => held.push((f - 103) as u32),
                other => assert_eq!(other, None),
            }
            let said = d.special.as_deref();
            if f == 103 {
                let event = said.unwrap();
                assert_eq!(event["kind"], "special");
                assert_eq!(event["places"], forecast["places"]);
                assert_eq!(event["kills"], forecast["kills"]);
                assert_eq!(event["stock"], 1);
                assert_eq!(event, &b.plan_json[0]);
            } else if let Some(event) = said {
                assert_eq!(event["kind"], "special_throw");
                thrown.push((f - 103) as u32);
            }
        }
        assert_eq!(b.special.stock, 1);
        assert_eq!(thrown, LAUNCHES);
        let down: Vec<u32> = HOLDS.iter().flat_map(|&(a, b)| a..b).collect();
        assert_eq!(held, down);
        // Known until its last column has gone
        let last = b.special.for_look(300).current.unwrap();
        assert!(last.launches.iter().all(Option::is_some));
        b.special.observe(&view(103 + u64::from(KEPT), false));
        assert!(b.special.current.is_none());
    }

    #[test]
    fn a_full_tank_alone_never_spends_a_pouch_and_only_one_retry_is_sent() {
        let mut b = Brain::new(None);
        assert!(b.special.begin(&view(1, false), 1, &VOLLEY));
        let mut clicks = vec![];
        for f in 1..=25 {
            let w = view(f, false);
            b.special.observe(&w);
            let d = b.press_special(&w);
            assert!(!d.action.buttons.contains(&"r"));
            if d.action.buttons.contains(&"r_stick") {
                clicks.push(f);
            }
        }
        assert_eq!(clicks, [1, 2, 3, 4, 13, 14, 15, 16]);
        assert_eq!(b.special.stock, 2);
        assert!(b.special.current.is_none());
        assert_eq!(b.plan_json.last().unwrap()["kind"], "special_failed");
        assert!(b.special.stale(24));
        assert_eq!(b.special.for_look(25).stock, 0);
        // Nor is it pressed again soon after
        let later = b.special.for_look(37);
        assert_eq!((later.stock, later.wait), (2, 48));
        assert!(!b.special.begin(&view(84, false), 84, &VOLLEY));
        assert!(b.special.begin(&view(85, false), 85, &VOLLEY));
    }

    #[test]
    fn two_accepted_uses_across_three_waves_even_if_motion_starts_on_the_retry_deadline() {
        let mut b = Brain::new(None);
        let mut wrong = view(1, false);
        wrong.me.special = 20006;
        assert!(!b.special.begin(&wrong, wrong.f, &VOLLEY));
        for (f, left) in [(1, 1), (201, 0)] {
            let first = view(f, false);
            assert!(b.special.begin(&first, first.f, &VOLLEY));
            b.press_special(&first);
            let w = view(f + ACK, true);
            b.special.observe(&w);
            b.special.observe(&w);
            assert_eq!(
                b.throw_special(&w, Decision::default()).action.buttons,
                ["r"]
            );
            b.special.wave(2 - i16::from(left));
            assert_eq!(b.special.stock, left);
        }
        assert!(!b.special.begin(&view(301, false), 300, &VOLLEY));
        b.special.wave(3);
        assert_eq!(b.special.stock, 1);
    }

    #[test]
    fn only_the_devices_in_the_hand_take_new_places_and_the_next_pouch_waits_for_the_gauge() {
        let mut b = Brain::new(None);
        assert!(b.special.begin(&view(100, false), 100, &VOLLEY));
        b.press_special(&view(100, false));
        for f in [101, 101 + u64::from(LAUNCHES[0]) + 2] {
            b.special.observe(&view(f, f == 101));
        }
        let other = Volley {
            targets: [[5., 15., 5.]; 3],
            ..VOLLEY
        };
        b.special.retarget(140, &other);
        let now = b.special.current.as_ref().unwrap().volley.targets;
        assert_eq!(now, [VOLLEY.targets[0], [5., 15., 5.], [5., 15., 5.]]);
        // A replayed old program, even after the pad lock, cannot double-spend.
        let ready = 101 + u64::from(super::super::LOCK);
        assert_eq!(b.special.for_look(200).wait, (ready - 200) as u32);
        assert!(!b.special.begin(&view(ready, false), 150, &VOLLEY));
        assert!(!b.special.begin(&view(ready - 1, false), ready - 1, &VOLLEY));
        assert!(b.special.begin(&view(ready, false), ready - 5, &VOLLEY));
    }
}
