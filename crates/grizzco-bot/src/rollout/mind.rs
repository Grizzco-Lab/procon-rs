//! The look's own models stepped by someone else's moves: what [`crate::judge`] runs a sequence
//! on.
//!
//! A [`Scene`] is what every run of a decision has in common and a [`Mind`] the state one run
//! has got to, so that a sequence runs on through its parts to its own end, and a search keeps
//! the state where a part ended.

mod play;
mod rings;
mod row;
pub(crate) mod strike;
pub(super) use strike::Receivers;
pub(crate) use strike::Strike;
mod targets;
mod wall;

use super::{
    BossShots, FROM_ZONE, Look, Move, MoveGun, OVER_THERE, OVER_THERE_HIGH, Ring, STAGES, State,
    Way,
};
use crate::brain::{Brain, Proposal, Shot};
use crate::danger::Forecast;
use crate::geom::flat;
use crate::goals::Key;
use crate::sequences::Choice;
use crate::world::{KIND_EEL, World};

/// How the feet go in a part of a run
#[derive(Clone, Debug)]
pub(crate) enum Walk {
    /// They stay
    Stand,
    /// Along a way, the same the whole part
    Along([f32; 2]),
    /// Straight to within so far of a place
    To([f32; 3], f32),
    /// Along the map's way, its points
    Path(Vec<[f32; 3]>),
    /// To a place in so many frames, walls and all: what no path of the mind's goes up
    Over([f32; 3], f32),
    Wall(crate::walls::Up, crate::wall_ink::Strip),
    /// To the eggs, and home with one
    Eggs,
    /// Off from what is near, by the look's own way off, a step at a time
    Away,
    /// A jump toward a place
    Leap([f32; 3]),
}

/// What the gun is for in a part of a run
#[derive(Clone, Copy, Debug)]
pub(crate) enum Aim {
    /// On its way somewhere the swim is a swim, and the gun only meets what would bite first
    Meet,
    Ring(Key),
    /// A bomb into a boss's mouth, met on the way what would bite first ([`super::lives`]'s lobs)
    Bomb(Key),
    /// What comes in reach, held fire
    Comers,
    /// A boss when its shots tell, then what comes; what is about to bite before its kill is had goes first
    Boss(BossShots),
    /// A boss whenever its shots tell, whatever comes
    BossFirst(BossShots),
    /// A Fish Stick's chain going from its stand to the side and up it: the gun silent, nothing met
    Chain,
    /// A Fish Stick's strip painted from its stand: the gun on what is about to bite alone
    Strip,
}

/// One part of a run
#[derive(Clone, Debug)]
pub(crate) struct Leg {
    pub walk: Walk,
    /// A squid on our ink while nothing is fired
    pub swim: bool,
    pub aim: Aim,
    /// A squid at rest on our ink, the tank filling, no shot
    pub refill: bool,
    /// The way painted ahead where the feet are on the enemy's ink ([`crate::sequences::Gun::PaintAhead`])
    pub paint_ahead: bool,
}

/// What every run of a decision has in common: the world and the forecast, the eggs, the Eel's way, the Stingers' salvos
pub(crate) struct Scene<'a> {
    look: Look<'a>,
}

impl<'a> Scene<'a> {
    /// The scene of a decision, runs of it going on to `horizon` frames at most and never past the wave's end
    pub fn new(
        brain: &Brain,
        w: &'a World,
        fc: &'a Forecast,
        all: &[Proposal],
        horizon: i32,
    ) -> Self {
        let mut look = brain.look_at(w, fc, all);
        look.horizon = horizon.min(w.timer.max(STAGES[0].1));
        // What the look chooses by, which a run has none of: the plan's first task and its lanes
        look.plan = None;
        look.lesser_lanes = Some(Vec::new());
        look.salvos = brain.salvos_for(w, look.horizon + 30);
        Self { look }
    }

    /// How far a run goes at the most, frames
    pub fn horizon(&self) -> i32 {
        self.look.horizon
    }
}

/// A Salmonid as a run has it now
#[derive(Clone, Copy, Debug)]
pub(crate) struct Seen {
    pub kind: u8,
    pub record: u16,
    pub pos: [f32; 3],
    pub hp: f32,
    /// Its bite is under way
    pub biting: bool,
}

/// What can bite within this many frames is what a knock into the sea is reckoned from
/// ([`Mind::sea_knock`])
const SEA_SOON: f32 = 18.0;
/// An Eel's head's bite, HP
const EEL_BITE: f32 = 500.0;

/// The error of the head's foreseen place grows up to this age and is held there
const SEA_WIDEN_AGE: f32 = 30.0;

/// A knock that comes of something landing, not of what bites, by the kind number no Salmonid has
pub(crate) const ZONE_KNOCK: u8 = 250;

/// What the gun is on at a present
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum GunOn {
    /// A lesser, or what else comes, by its record
    Comer(u16),
    /// The boss of its part
    Boss((u16, u16)),
}

/// What the one rule of the gun apart from the feet says at a frame of a run
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Word {
    /// The frame of the run
    pub t: i32,
    /// The boss taken up: that one, or with none the part's own boss, its shots to come
    pub up: Option<Key>,
    /// The step's gun from there
    gun: MoveGun,
}

/// The gun apart from the feet as a run has it
#[derive(Clone, Debug, Default)]
struct Free {
    /// Every boss the run holds, in the target order: by its due, the goals' order between bosses due alike
    order: Vec<Key>,
    /// The part's choice where its run forked on the gun ([`crate::sequences::Gun::Apart`]), and whether the part's act lets the gun go
    /// free ([`crate::sequences::gun_free`])
    choice: Option<Choice>,
    free: bool,
    /// The rule's word at the frame it was last had at, for the leg going on
    word: Option<Word>,
    /// The boss the gun was on last ([`Mind::boss`])
    last: Option<Key>,
}

/// Where a run has got to
#[derive(Clone)]
pub(crate) struct Mind {
    wall: Option<wall::Wall>,
    loss_before: f32,
    spent: u8,
    special: Option<alloc::sync::Arc<Strike>>,
    /// The frame of the run another press can be taken at
    special_ready: i32,
    st: State,
    /// How many parts it has begun
    legs: u32,
    /// The gun apart from the feet: none without it, the parts' own guns
    free: Option<Free>,
    pub(crate) arrivals: Vec<targets::Arrival>,
}

impl State {
    /// A shot from feet at `q` going at `vel`, the camera where the run has it: in the world played against one draw of the spread, in a
    /// look its middle
    pub(super) fn fire(&mut self, q: [f32; 3], vel: [f32; 3]) -> crate::shot::Flight {
        let u = if crate::shot::drawn() {
            self.draws.next() as f32 / u32::MAX as f32 * 2.0 - 1.0
        } else {
            0.0
        };
        self.action
            .fire(q, vel, self.aim_ahead.aim(), self.aim_ahead.aim_pitch(), u)
    }
}

/// A Steel Eel the game's spawner has yet to let out ([`Mind::next_eel`]): the frames till it does, where, and its facing
#[derive(Clone, Copy, Debug)]
pub struct EelToCome {
    pub t: i32,
    pub at: [f32; 3],
    pub fwd: [f32; 2],
}

/// The bites a second a lesser within 5 and within 8 of the feet gives that no run foresees
const NEAR_BITES: [f32; 2] = [0.085, 0.025];
/// How often one in reach of the feet bites, frames
const BITES_EVERY: f32 = 60.0;

/// The frame a boss died on and where the feet were then
type Dead = Option<(i32, [f32; 3])>;

impl Mind {
    /// The state as the look has it now
    pub fn now(brain: &Brain, scene: &Scene) -> Self {
        let mut st = brain.state_now(&scene.look);
        // The gun is put on a boss part by part, whatever the look would hold it on
        st.gun_first = None;
        st.hold_released = true;
        st.prefer = None;
        let mut mind = Self {
            wall: None,
            loss_before: st.lost,
            spent: 0,
            special: None,
            special_ready: 0,
            st,
            legs: 0,
            free: None,
            arrivals: Vec::new(),
        };
        mind.resume_special(brain, scene);
        mind
    }

    /// The gun apart from the feet from now: every boss of the run's held, each with its shots and
    /// its kill's frames of shots all to go, the gun on none, in the target order `order` (by due,
    /// a boss of `bosses` it lacks last)
    pub fn hold_bosses(&mut self, bosses: &[(Key, BossShots)], order: &[Key]) {
        let st = &mut self.st;
        st.take_up(None);
        st.held.clear();
        for (k, b) in bosses {
            if !st.held.iter().any(|h| h.boss.key == *k) {
                st.held.push(super::Held::fresh(*b));
            }
        }
        let mut keys: Vec<Key> = order
            .iter()
            .copied()
            .filter(|k| bosses.iter().any(|(b, _)| b == k))
            .collect();
        keys.extend(
            bosses
                .iter()
                .map(|(k, _)| *k)
                .filter(|k| !order.contains(k)),
        );
        self.free = Some(Free {
            order: keys,
            ..Free::default()
        });
    }

    /// Translate a plan's shot to the job clock. Aim and window are the
    /// plan's. Damage already done, fish phase, in-flight shots and any
    /// extension earned by hitting the target belong to the world.
    pub(crate) fn job_shot(&self, shot: BossShots, from: i32) -> BossShots {
        let mut shot = shot.starting_at(from);
        if let Some((old, _, _)) = self.st.boss_of(shot.key) {
            shot.frames = old.frames;
            shot.fish = old.fish.or(shot.fish);
            if old.kept_by_hits.is_some() {
                shot.until = shot.until.max(old.until);
            }
        }
        shot
    }

    pub(crate) fn new_targets(&mut self, shots: &[(Key, BossShots)], order: Vec<Key>) {
        if let Some(f) = &mut self.free {
            f.order = order;
        }
        for &(key, b) in shots {
            if self.st.boss_of(key).is_some() {
                self.boss_moved(b);
            } else if self.free.is_some() {
                self.st.held.push(super::Held::fresh(b));
            }
        }
    }

    /// A part's gun as it begins: the choice its run forked on, if any
    /// ([`crate::sequences::Gun::choice`]), and whether its act lets the gun go free
    /// ([`crate::sequences::gun_free`]); the rule's word is had again
    pub fn gun_part(&mut self, choice: Option<Choice>, free: bool) {
        self.st.chosen = match choice {
            Some(Choice::First(k)) => Some(k.0),
            _ => None,
        };
        if let Some(f) = self.free.as_mut() {
            f.choice = choice;
            f.free = free;
            f.word = None;
        }
    }

    /// A part begins: whether it is a way swum with the trigger held, and the boss whose kill is
    /// its goal
    pub fn way_part(&mut self, part: &crate::sequences::Part) {
        let swum = crate::swimway::swum(part);
        self.st.swum = swum;
        self.st.swum_for = if swum {
            crate::swimway::goal(part)
        } else {
            None
        };
    }

    /// A boss of the run's by its shots taken up as the gun's: as far as its kill had got where the
    /// run holds it, else with none of it done
    fn take_up_shots(&mut self, b: BossShots) {
        let st = &mut self.st;
        if st.boss.is_some_and(|o| o.key == b.key) {
            return;
        }
        if !st.held.iter().any(|h| h.boss.key == b.key) {
            st.held.push(super::Held::fresh(b));
        }
        st.take_up(Some(b.key));
        if let Some(f) = self.free.as_mut() {
            f.last = Some(b.key);
        }
    }

    /// The shots on their way to the bosses held but the gun's that have landed by now, each taken up while they land on it, its kill had
    /// where they finish it ([`Brain::boss_shots_land`])
    fn land_held(&mut self, brain: &Brain, scene: &Scene) {
        let t = self.st.t as f32;
        let due: Vec<Key> = self
            .st
            .held
            .iter()
            .filter(|h| h.in_flight[..h.in_flight_n].iter().any(|(at, _)| *at <= t))
            .map(|h| h.boss.key)
            .collect();
        if due.is_empty() {
            return;
        }
        let was = self.st.boss.map(|b| b.key);
        for k in due {
            self.st.take_up(Some(k));
            brain.boss_shots_land(&scene.look, &mut self.st);
        }
        self.st.take_up(was);
    }

    /// The one rule of the gun apart from the feet at a frame of a part: what the hands at a
    /// present and a run's step both have the gun on
    fn rule(&mut self, brain: &Brain, scene: &Scene, leg: &Leg) -> Option<MoveGun> {
        if !self.rule_has(leg) {
            return None;
        }
        let f = self.free.as_ref()?;
        let purpose = match leg.aim {
            Aim::Boss(b) | Aim::BossFirst(b) => Some(b),
            _ => None,
        };
        let t = self.st.t;
        if let Some(w) = f.word.as_ref().filter(|w| w.t == t) {
            return Some(w.gun);
        }
        let mut order = f.order.clone();
        let choice = f.choice;
        match choice {
            Some(Choice::Off(k)) => order.retain(|x| *x != k),
            Some(Choice::First(k)) => {
                if let Some(i) = order.iter().position(|x| *x == k) {
                    order.remove(i);
                    order.insert(0, k);
                }
            }
            None => {}
        }
        self.land_held(brain, scene);
        let body = core::cell::OnceCell::new();
        let counts = |k: &Key| {
            self.st.boss_of(*k).is_some_and(|(b, left, dead)| {
                dead.is_none() && left > 0.0 && self.counts(brain, scene, &b, false, &body)
            })
        };
        // On a way swum with the trigger held the boss whose kill is its goal goes first where its shots count
        let goal = self
            .st
            .swum_for
            .filter(|g| self.st.swum && choice.is_none() && order.contains(g) && counts(g));
        let pick = goal.or_else(|| order.iter().copied().find(counts));
        let stays = matches!(leg.walk, Walk::Stand | Walk::Along(_) | Walk::Away);
        let own = purpose.filter(|b| {
            choice != Some(Choice::Off(b.key))
                && self
                    .st
                    .boss_of(b.key)
                    .is_none_or(|(_, left, dead)| dead.is_none() && left > 0.0)
        });
        let gun = match (pick, own) {
            (Some(k), _) => {
                self.st.take_up(Some(k));
                if let Some(f) = self.free.as_mut() {
                    f.last = Some(k);
                }
                self.st.boss.map_or(MoveGun::Comers, MoveGun::Boss)
            }
            (None, Some(b)) => {
                self.take_up_shots(b);
                match self.st.boss {
                    Some(b) if !stays => MoveGun::Boss(b),
                    _ => MoveGun::Comers,
                }
            }
            (None, None) => {
                self.st.take_up(None);
                base_gun(leg)
            }
        };
        // The boss chosen of all that count has the gun from the lesser it was on, till one is about to bite
        self.st.boss_chosen = matches!(choice, Some(Choice::First(k)) if Some(k) == pick);
        let up = self.st.boss.map(|b| b.key);
        if let Some(f) = self.free.as_mut() {
            f.word = Some(Word { t, up, gun });
        }
        Some(gun)
    }

    /// The rule had at the run's frame now for a leg ([`Mind::rule`]), as a step begins: the step's own goes by it
    pub fn rule_now(&mut self, brain: &Brain, scene: &Scene, leg: &Leg) {
        self.rule(brain, scene, leg);
    }

    /// Whether a boss of the run's is dead in it, the gun's or one held
    pub fn boss_dead(&self, key: Key) -> bool {
        self.st
            .boss_of(key)
            .is_some_and(|(_, _, dead)| dead.is_some())
    }

    /// The bosses dead in the run, the gun's and those held, each with its frame and where the feet were then, in the target order
    pub fn bosses_dead(&self) -> Vec<(Key, i32, [f32; 3])> {
        let Some(f) = self.free.as_ref() else {
            let dead = self
                .boss()
                .and_then(|(key, _, dead)| dead.map(|(t, q)| (key, t, q)));
            if self.st.held.is_empty() {
                return dead.into_iter().collect();
            }
            return dead
                .into_iter()
                .chain(
                    self.st
                        .held
                        .iter()
                        .filter_map(|h| h.dead.zip(h.dead_q).map(|(t, q)| (h.boss.key, t, q))),
                )
                .collect();
        };
        let mut out: Vec<(Key, i32, [f32; 3])> = f
            .order
            .iter()
            .filter_map(|k| {
                let (_, _, dead) = self.st.boss_of(*k)?;
                dead.map(|(t, q)| (*k, t, q))
            })
            .collect();
        // And any the run took up that is not of the order (a part's own boss with no kill goal's
        // shots)
        let more = self
            .st
            .boss
            .iter()
            .map(|b| b.key)
            .chain(self.st.held.iter().map(|h| h.boss.key))
            .filter(|k| !f.order.contains(k))
            .collect::<Vec<_>>();
        for k in more {
            if let Some((_, _, Some((t, q)))) = self.st.boss_of(k) {
                out.push((k, t, q));
            }
        }
        out
    }

    /// A part begins: its way over the stage, its boss
    pub fn begin(&mut self, leg: &Leg) {
        if let Walk::Wall(up, strip) = leg.walk {
            self.begin_wall(up, strip);
        } else {
            self.off_the_face();
            self.wall = None;
        }
        let st = &mut self.st;
        self.legs += 1;
        // Only the first part's way is a straight line's guess at a way
        if self.legs > 1 {
            st.on_the_way = false;
        }
        // A new part cannot start a second jump from halfway up the first.
        let jumping = !matches!(leg.walk, Walk::Over(..))
            && st
                .over
                .is_some_and(|(_, _, to, _)| st.step_over == Some(to));
        if !jumping {
            st.over = None;
            st.step_over = None;
        }
        st.wall_hold = None;
        st.on_face = None;
        st.then_over_gone = false;
        // One in the air already is the jump it goes on with
        st.leapt = st.in_air && matches!(leg.walk, Walk::Leap(_));
        st.refilling = leg.refill;
        st.paint_ahead = leg.paint_ahead;
        // The hands' tap over the enemy's ink, which the planner's own seldom have
        if let Walk::Over(to, frames) = &leg.walk
            && (flat(st.q, *to) > OVER_THERE || (st.q[1] - to[1]).abs() > OVER_THERE_HIGH)
        {
            st.over = Some((st.q, 0.0, *to, frames.max(1.0)));
        }
        st.boss_first = matches!(leg.aim, Aim::BossFirst(_));
        st.boss_chosen = false;
        // The gun apart from the feet: the rule takes the bosses up step by step ([`Mind::rule`]);
        // a part that keeps its gun takes its own boss up as far as its kill had got in the run
        if let Some(f) = self.free.as_mut() {
            f.word = None;
            if let Aim::Boss(b) | Aim::BossFirst(b) = leg.aim
                && (!f.free
                    || leg.refill
                    || matches!(leg.walk, Walk::Over(..))
                    || b.bomb_from.is_some())
            {
                self.take_up_shots(b);
            }
            return;
        }
        if let Aim::Boss(b) | Aim::BossFirst(b) = leg.aim
            && st.boss.is_none_or(|o| o.key != b.key)
        {
            st.boss = Some(b);
            st.boss_left = b.frames;
            st.boss_dead = None;
            st.boss_dead_q = None;
        }
    }

    /// The eggs that lie at a run's end: the scene's and those its kills or throws put down, not taken
    pub fn lying(&self, scene: &Scene) -> Vec<[f32; 3]> {
        scene
            .look
            .eggs
            .iter()
            .chain(self.st.drops.iter())
            .enumerate()
            .filter(|(k, _)| *k >= 32 || self.st.taken & (1 << k) == 0)
            .map(|(_, e)| *e)
            .collect()
    }

    /// Ink spent at once, as on a wall's strip
    pub fn spend(&mut self, ink: f32) {
        self.st.ink = (self.st.ink - ink).max(0.0);
    }

    /// What the gun was on of late, which it is kept to while it can be hit
    pub fn prefer(&mut self, on: Option<u16>) {
        self.st.prefer = on;
    }

    /// The ordinary rollout swims in place on a refill. Preserve the swim on own ink, unless a bite
    /// needs an immediate answer.
    fn refill_gun(&self, brain: &Brain, scene: &Scene, leg: &Leg) -> Option<MoveGun> {
        if !leg.refill || !matches!(leg.walk, Walk::Stand) || !matches!(leg.aim, Aim::Meet) {
            return None;
        }
        let w = scene.look.w;
        if !w.finish_wave() || self.st.in_air {
            return None;
        }
        let q = self.st.q;
        let ours = if self.st.paint_run.is_some() {
            self.owner_at(brain, scene, q) == super::Owner::Ours
        } else if self.st.t == 0 {
            w.me.under_feet == 0
        } else {
            self.st.painted_over(q) || brain.paint.owner(q[0], q[2], w.f).0 == super::Owner::Ours
        };
        if !ours || brain.grate_near(q, None) {
            return None;
        }
        let soon = self.st.comers.iter().any(|c| {
            crate::world::is_lesser(c.kind)
                && super::bites_before(c, q, crate::tactics::THROAT_FRAMES)
        });
        Some(if soon {
            MoveGun::Comers
        } else {
            MoveGun::Silent
        })
    }

    /// What the gun would be on now with a part, as [`Mind::go`] has it on from here: what bites on the way alone where the part's gun meets
    /// what does, else what comes, a boss's shots where they tell
    pub fn gun_now(&self, brain: &Brain, scene: &Scene, leg: &Leg) -> Option<GunOn> {
        let mut mv = move_of(leg);
        mv.gun = match self.rule_said(leg) {
            Some(gun) => gun,
            None => match self.refill_gun(brain, scene, leg) {
                // There is no path to intercept while the squid refills in place.
                Some(MoveGun::Silent) => return None,
                Some(gun) => gun,
                None => self.own_gun(brain, scene, leg),
            },
        };
        // A way swum with the trigger held: what stands on it and reaches the feet before they
        // pass, else nothing, as the run's step has it ([`Brain::swum_gun`]); its goal's boss
        // telling, the gun
        if let Some(on) = brain.swum_gun(&scene.look, &self.st, &mv) {
            return on;
        }
        let (target, on_boss) = brain.gun_pick(&scene.look, &self.st, &mv, self.st.q);
        // A strip's stand fires at what is about to bite alone, and at the nearest of that
        if matches!(mv.gun, MoveGun::Strip) {
            return self
                .st
                .comers
                .iter()
                .filter(|c| super::throat(c, self.st.q))
                .min_by(|a, b| {
                    crate::geom::flat(a.pos, self.st.q)
                        .total_cmp(&crate::geom::flat(b.pos, self.st.q))
                })
                .map(|c| GunOn::Comer(c.record));
        }
        if matches!(mv.gun, MoveGun::Silent) {
            // With the gun apart only a route intercepts a lesser while
            // swimming. Leave the refill and wall controllers their own gun.
            if (self.rule_has(leg) || self.free.is_some() && !leg.refill)
                && (matches!(leg.walk, Walk::Along(_) | Walk::Away)
                    || (matches!(leg.walk, Walk::Stand)
                        && leg.swim
                        && !brain.grate_near(self.st.q, None)))
            {
                return None;
            }
            // On our ink a silent way outruns what walks, as the run's step has it
            let outruns = leg.swim
                && !self.st.in_air
                && self.owner_at(brain, scene, self.st.q) == super::Owner::Ours;
            return target
                .filter(|&k| {
                    let c = &self.st.comers[k];
                    !(outruns && c.speed < super::SWIM && c.biting.is_none())
                        && super::met_on_the_way(c.pos, c.kind, c.reach, c.speed, self.st.q)
                })
                .map(|k| GunOn::Comer(self.st.comers[k].record));
        }
        if on_boss {
            return self.st.boss.map(|b| GunOn::Boss(b.key));
        }
        target.map(|k| GunOn::Comer(self.st.comers[k].record))
    }

    /// Stop before a possible first contact. The gun resolves before the
    /// attackers, and a lesser killed in this step gets just one last update.
    /// Keep the long steps before the window and once this attack has paid.
    pub(crate) fn event_step(&self, step: i32) -> i32 {
        match &self.st.lob {
            Some(l) => step.min(l.leaves_in()),
            None => step,
        }
    }

    /// On with a part for one step of the mind's, `step` frames. Standing for a boss whose shots do not tell from here yet, the gun is on what
    /// comes meanwhile: the look's own move for a boss's window holds it, which is the swim's, and a stand has nothing else to do
    pub fn go(&mut self, brain: &Brain, scene: &Scene, leg: &Leg, step: i32) {
        let from = self.st.t;
        self.go_on(brain, scene, leg, step);
        if !self.st.own_bombs.is_empty() {
            let mut all = core::mem::take(&mut self.st.own_bombs);
            for t in from + 1..=self.st.t {
                self.bombs_go(brain, &mut all, t);
            }
            self.st.own_bombs = all;
        }
    }

    fn go_on(&mut self, brain: &Brain, scene: &Scene, leg: &Leg, step: i32) {
        if self.special_active() {
            self.with_special(brain, scene, leg, step.max(1));
        } else if matches!(leg.aim, Aim::Ring(key) if self.st.paint_run.as_ref()
            .is_some_and(|p| p.rings.iter().any(|r| r.key == key)))
        {
            // The rotating fish must be led from the release frame, not
            // from the end of a batch. Re-evaluate the gun after a launch.
            let end = self.st.t + step.max(1);
            while self.st.t < end && self.st.dead_at.is_none() {
                let due = (crate::gun::shot_frames() - self.st.shots_due).ceil() as i32;
                let before = self.st.t;
                self.ordinary(brain, scene, leg, (end - before).min(due.clamp(1, 6)));
                if self.st.t == before {
                    break;
                }
            }
        } else {
            self.ordinary(brain, scene, leg, step);
        }
    }

    fn ordinary(&mut self, brain: &Brain, scene: &Scene, leg: &Leg, step: i32) {
        if matches!(leg.walk, Walk::Wall(..)) {
            return self.wall_step(brain, scene, step);
        }
        let mut mv = move_of(leg);
        let ruled = self.rule(brain, scene, leg);
        mv.gun = ruled
            .or_else(|| self.refill_gun(brain, scene, leg))
            .unwrap_or_else(|| self.own_gun(brain, scene, leg));
        if let Aim::Ring(key) = leg.aim {
            self.st.take_up(None);
            self.land_held(brain, scene);
            if self.gun_now(brain, scene, leg).is_some() {
                mv.gun = MoveGun::Comers;
            } else if let Some((point, pitch)) = self.ring_aim(brain, scene, key) {
                mv.gun = MoveGun::Ring(point, pitch);
            }
        }
        // A bomb out of a jump begins with the step
        if let Aim::Bomb(key) = leg.aim
            && let Some(way) = match leg.walk {
                Walk::Along(d) => Some(Some(d)),
                Walk::Stand => Some(None),
                _ => None,
            }
        {
            let met = self.gun_now(brain, scene, leg).is_some();
            self.hops(brain, key, way, met);
        }
        // With R down for a bomb the feet walk on as they went, which its aim was solved for, and nothing is fired
        let throws = self.st.lob.is_some();
        let bomb_for = match leg.aim {
            Aim::Bomb(key) => {
                self.st.take_up(None);
                self.land_held(brain, scene);
                if self.gun_now(brain, scene, leg).is_some() {
                    mv.gun = MoveGun::Comers;
                }
                Some(key)
            }
            _ => None,
        };
        if let Some(l) = &self.st.lob {
            (mv.gun, mv.swim, mv.way) = (
                MoveGun::Chain,
                l.dives(),
                l.way.map_or(Way::Stand, Way::Along),
            );
        }
        let step = self
            .st
            .lob
            .as_ref()
            .filter(|l| l.hops())
            .map_or(step, |l| step.min(l.leaves_in()));
        let began = self.st.t;
        // At its place a part stands till the judge ends it. The drive's own looks end a stage
        // there with no time gone, which ended the run, and every program of a look with it
        if self.st.t == 0
            && !self.st.in_air
            && matches!(mv.way, Way::To(..) | Way::Path(_))
            && brain.way_at(&scene.look, &self.st, &mv).is_none()
        {
            mv.way = Way::Stand;
        }
        let step = step.max(1);
        // The rollout's emergency escape suppresses all fire. A back-off
        // with a gun instead runs along the very same direction, firing.
        let mut away = matches!(leg.walk, Walk::Away);
        if away
            && matches!(
                mv.gun,
                MoveGun::Comers | MoveGun::Boss(_) | MoveGun::Ring(..)
            )
        {
            mv.way = Way::Along(self.away_dir(brain, scene));
            away = false;
        }
        brain.advance(&scene.look, &mut self.st, &mv, step, step, away);
        if matches!(leg.aim, Aim::Ring(_) | Aim::Bomb(_)) {
            self.land_held(brain, scene);
        }
        if throws || bomb_for.is_some() {
            let met = self.st.on.is_some_and(|r| r != super::ON_BOSS);
            self.lob_goes(bomb_for.filter(|_| !met), self.st.t - began);
            return;
        }
        // The camera goes to the boss on the way to its place, as a person's does, so that the
        // shots are there when it comes in reach: with the gun apart from the feet the boss the
        // rule has taken up, on a part's own boss's way or with its shots counting. On a way swum
        // with the trigger held to the boss whose kill is its goal, whatever boss the rule has
        // taken up: the hands' camera goes to the part's own boss (`Brain::part_gun`'s aim)
        let goal = match leg.aim {
            Aim::Boss(b) | Aim::BossFirst(b)
                if self.st.swum
                    && self.st.swum_for == Some(b.key)
                    && self.st.boss.is_none_or(|o| o.key != b.key)
                    && self
                        .st
                        .boss_of(b.key)
                        .is_none_or(|(_, left, dead)| dead.is_none() && left > 0.0) =>
            {
                Some(b)
            }
            _ => None,
        };
        if let Some(b) = goal {
            if !self.st.on.is_some_and(|r| r != super::ON_BOSS) {
                self.turn_to(scene, &b, step as u32);
            }
        } else if ruled.is_some() {
            if let Some(b) = self.st.boss
                && (matches!(mv.gun, MoveGun::Boss(_))
                    || matches!(leg.aim, Aim::Boss(_) | Aim::BossFirst(_)))
                && !self.st.on.is_some_and(|r| r != super::ON_BOSS)
                && self.st.boss_left > 0.0
            {
                self.turn_to(scene, &b, step as u32);
            }
        } else if let Aim::Boss(b) | Aim::BossFirst(b) = leg.aim
            && !self.st.on.is_some_and(|r| r != super::ON_BOSS)
            && self.st.boss_left > 0.0
        {
            self.turn_to(scene, &b, step as u32);
        }
    }

    /// A part's own gun at a frame, as without the gun apart from the feet: standing or running for a boss whose shots do not tell from
    /// here, or whose kill is had, on what comes; else the part's
    fn own_gun(&self, brain: &Brain, scene: &Scene, leg: &Leg) -> MoveGun {
        let mv = move_of(leg);
        if let Aim::Boss(b) | Aim::BossFirst(b) = leg.aim
            && matches!(leg.walk, Walk::Stand | Walk::Along(_) | Walk::Away)
        {
            let body = super::eel_body(&scene.look, &self.st);
            let tells = brain.counts_now(&scene.look, &self.st, &b, body.as_deref());
            if !tells || self.st.boss_left <= 0.0 {
                return MoveGun::Comers;
            }
        }
        mv.gun
    }

    /// What the rule said of the gun at the run's frame now for a leg it has a say on; where it has
    /// had none yet at this frame, no boss's ([`Mind::rule`]'s way and stay with none): the hands
    /// and the runs ask it at every frame they step first. None where it has no say
    fn rule_said(&self, leg: &Leg) -> Option<MoveGun> {
        if !self.rule_has(leg) {
            return None;
        }
        let f = self.free.as_ref()?;
        Some(match f.word.as_ref().filter(|w| w.t == self.st.t) {
            Some(w) => w.gun,
            None => base_gun(leg),
        })
    }

    /// Whether the rule has a say on a leg of the part going on ([`Mind::rule`]): a
    /// part whose act lets the gun go free, and no refill, chain, strip, way up over the map or
    /// bomb's throw, nor a silent way
    fn rule_has(&self, leg: &Leg) -> bool {
        self.free.as_ref().is_some_and(|f| {
            f.free
                && !leg.refill
                && !(f.choice.is_none()
                    && matches!(leg.aim, Aim::Meet)
                    && !matches!(leg.walk, Walk::Stand))
                && !matches!(
                    leg.aim,
                    Aim::Chain | Aim::Strip | Aim::Ring(_) | Aim::Bomb(_)
                )
                && !matches!(leg.walk, Walk::Over(..))
                && !matches!(leg.aim, Aim::Boss(b) | Aim::BossFirst(b) if b.bomb_from.is_some())
        })
    }

    /// Whether the shots count on each boss, the Eel's body worked out once for all the bosses asked at a frame
    fn counts(
        &self,
        brain: &Brain,
        scene: &Scene,
        b: &BossShots,
        kept: bool,
        body: &core::cell::OnceCell<Option<Vec<[f32; 3]>>>,
    ) -> bool {
        let st = &self.st;
        let t = st.t as f32;
        b.bomb_from.is_none()
            && ((kept && b.kept_by_hits.is_some()) || (b.from..=b.until).contains(&t))
            && brain.counts_now(
                &scene.look,
                st,
                b,
                b.by_trail
                    .then(|| body.get_or_init(|| super::eel_body(&scene.look, st)))
                    .and_then(|x| x.as_deref()),
            )
    }

    /// The bosses the gun could hurt from the feet now, in the target order
    pub(crate) fn hurtable(&self, brain: &Brain, scene: &Scene) -> Vec<Key> {
        let Some(f) = self.free.as_ref() else {
            return Vec::new();
        };
        let body = core::cell::OnceCell::new();
        f.order
            .iter()
            .copied()
            .filter(|k| {
                self.st.boss_of(*k).is_some_and(|(b, left, dead)| {
                    dead.is_none() && left > 0.0 && self.counts(brain, scene, &b, false, &body)
                })
            })
            .collect()
    }

    /// Where on the feet's flood a shot would hurt a boss the first time it is bare with them there, within `frames`: the two soonest places,
    /// and for a Slammin' Lid in its hover those beside where it comes down with the feet gone under it first
    pub(crate) fn stands_against(
        &self,
        brain: &Brain,
        scene: &Scene,
        key: Key,
        spots: &[crate::sequences::Spot],
        frames: i32,
    ) -> Vec<super::parts::Stand> {
        super::parts::stands(brain, &scene.look, &self.st, key, spots, frames)
    }

    /// The camera a step's frames toward a boss where it is now in the run
    fn turn_to(&mut self, scene: &Scene, b: &BossShots, frames: u32) {
        let st = &mut self.st;
        let body = super::eel_body(&scene.look, st);
        let (point, _) = Brain::target_now(&scene.look, st, b, st.t as f32, body.as_deref());
        let to = crate::geom::toward(st.q, point);
        let wanted = crate::gun::solve(st.q, to, point).pitch.clamp(-1.0, 1.0);
        for _ in 0..frames {
            let bearing = st.aim_ahead.bearing_to(to);
            if st.aim_ahead.settled(bearing, wanted) {
                break;
            }
            st.aim_ahead.frame(bearing, crate::control::YAW_AIM, wanted);
        }
        st.aim_t = st.aim_t.max(st.t as f32);
    }

    /// Who holds a place as the run has it: its own paint ahead, our own taps' shots, else the
    /// memory
    pub fn owner_at(&self, brain: &Brain, scene: &Scene, q: [f32; 3]) -> super::Owner {
        if self.st.paint_run.is_some() {
            return brain.ground_of(&scene.look, &self.st, q).0;
        }
        if self.st.painted_over(q) {
            super::Owner::Ours
        } else {
            brain.paint.owner(q[0], q[2], scene.look.w.f).0
        }
    }

    pub(super) fn state(&self) -> &super::State {
        &self.st
    }

    pub(super) fn state_mut(&mut self) -> &mut super::State {
        &mut self.st
    }

    /// A knock on the feet, as the run has it
    pub fn knocked(&self) -> bool {
        self.st.knock.is_some()
    }

    /// Whether what stands under the feet on a Fish Stick's top comes up within `margin` frames by its clock, or is coming up, as the run
    /// has it ([`crate::sequences::End::rise`])
    pub fn rise_due(&self, brain: &Brain, margin: f32) -> bool {
        brain.rise_due_at(&self.st.comers, self.st.q, margin)
    }

    /// A squid now
    pub fn squid(&self) -> bool {
        self.st.squid
    }

    #[cfg(test)]
    pub(crate) fn first_target(&self) -> Option<u16> {
        self.st.gun_first.map(|(key, _)| key.0)
    }

    /// The way off from what is near the feet as the run has them, the look's own ([`Walk::Away`])
    pub fn away_dir(&self, brain: &Brain, scene: &Scene) -> [f32; 2] {
        brain.away_from_near(&scene.look, &self.st)
    }

    /// The frame the run has got to
    pub fn t(&self) -> i32 {
        self.st.t
    }

    pub fn q(&self) -> [f32; 3] {
        self.st.q
    }

    pub fn hp(&self) -> f32 {
        self.st.hp.max(0.0)
    }

    /// The lessers the run's gun killed: the frame of the run and the record, kept only where the
    /// lessers' price asks for it
    pub fn lessers_died(&self) -> &[(i32, u16)] {
        &self.st.lessers_died
    }

    /// The bosses the run's director made that came out in it but the Steel Eel, where the run has
    /// them
    pub fn bosses_at(&self) -> &[super::BossAt] {
        &self.st.bosses_at
    }

    pub fn ink(&self) -> f32 {
        self.st.ink
    }

    /// The pace its feet went at over the last step
    pub fn pace(&self) -> super::Pace {
        self.st.pace
    }

    pub fn holding(&self) -> bool {
        self.st.holding
    }

    /// Whether the ground at the feet is the enemy's, as the map and the memory have it
    pub fn on_enemy_ink(&self, brain: &Brain, scene: &Scene) -> bool {
        if self.wall_normal().is_some() {
            return false;
        }
        if self.st.paint_run.is_some() {
            return self.owner_at(brain, scene, self.st.q) == super::Owner::Enemy;
        }
        !self.st.painted_over(self.st.q)
            && matches!(
                brain
                    .paint
                    .owner(self.st.q[0], self.st.q[2], scene.look.w.f)
                    .0,
                super::Owner::Enemy
            )
    }

    /// How much of the ground round the feet is ours, less what is the enemy's, of all that takes ink 2 and 5 off in eight ways: 1 all ours, -1
    /// all the enemy's. A swim on it is twice a walk and four times a wade, and fills the tank and the HP
    pub(crate) fn turf(&self, brain: &Brain, scene: &Scene) -> f32 {
        let q = self.st.q;
        let (mut sum, mut n) = (0.0, 0.0f32);
        for k in 0..8 {
            let (s, c) = (k as f32 * core::f32::consts::FRAC_PI_4).sin_cos();
            for r in [2.0, 5.0] {
                let at = [q[0] + r * c, q[1], q[2] + r * s];
                if brain.lane_takes(at) {
                    n += 1.0;
                    sum += match brain.run_owner(&scene.look, &self.st, at) {
                        super::Owner::Ours => 1.0,
                        super::Owner::Enemy => -1.0,
                        super::Owner::Neither => 0.0,
                    };
                }
            }
        }
        sum / n.max(1.0)
    }

    /// Whether a way from the feet has ground to paint before it is swum ([`crate::hands::lane_wants_paint`])
    pub(crate) fn lane_open(&self, brain: &Brain, scene: &Scene, way: [f32; 2]) -> bool {
        self.wall_normal().is_none()
            && !self.st.in_air
            && brain.lane_open(&scene.look, &self.st, Some(way))
    }

    /// What the run's gun is on now, and the boss it is for
    pub fn gun_on(&self) -> Option<(u16, Option<Key>)> {
        Some((self.st.on?, self.st.boss.map(|b| b.key)))
    }

    pub(crate) fn part_aim(
        &self,
        brain: &Brain,
        scene: &Scene,
        key: Key,
    ) -> Option<([f32; 3], bool)> {
        let st = &self.st;
        let b = st.boss_of(key)?.0;
        // The driver's own intercept and trigger rule already run in drive.
        let point = Brain::part_point(&scene.look, st, &b)?;
        let (_, body) = Brain::target_now(&scene.look, st, &b, st.t as f32, None);
        let me = &scene.look.w.me;
        let launch = crate::shot::Launch::of(
            st.q,
            [me.velocity[0], 0., me.velocity[2]],
            me.aim,
            me.aim_pitch,
        );
        Some((
            point,
            brain.part_trigger(&scene.look, st, &b, &body, launch, st.t),
        ))
    }

    /// Where a boss of the run's takes its shots now, the gun's or one held
    pub fn boss_point_of(&self, scene: &Scene, key: Key) -> Option<[f32; 3]> {
        let (b, _, _) = self.st.boss_of(key)?;
        let body = b
            .by_trail
            .then(|| super::eel_body(&scene.look, &self.st))
            .flatten();
        Some(Brain::target_now(&scene.look, &self.st, &b, self.st.t as f32, body.as_deref()).0)
    }

    /// Eggs come down round a place, to be got and banked as the scene's own lying are
    pub fn drop_eggs(
        &mut self,
        scene: &Scene,
        brain: &Brain,
        at: [f32; 3],
        n: usize,
        on_top: bool,
    ) {
        for k in 0..n {
            if scene.look.eggs.len() + self.st.drops.len() >= 31 {
                return;
            }
            let a = k as f32 * core::f32::consts::TAU / n.max(1) as f32;
            let (x, z) = (at[0] + 0.6 * a.cos(), at[2] + 0.6 * a.sin());
            let y = brain
                .nav
                .as_ref()
                .filter(|_| !on_top)
                .and_then(|nav| nav.grid.ground(x, at[1] + 1.0, z))
                .unwrap_or(at[1]);
            self.st.drops.push([x, y, z]);
        }
    }

    /// Eggs banked in the run
    pub fn banked(&self) -> u32 {
        self.st.banked
    }

    pub fn in_air(&self) -> bool {
        self.st.in_air
    }

    /// Whether the part's jump has begun
    pub(crate) fn leapt(&self) -> bool {
        self.st.leapt
    }

    /// The living Slammin' Lids as the run has them: each one's place, state and frames in it
    pub(crate) fn lids(&self) -> impl Iterator<Item = (crate::goals::Key, [f32; 3], u8, f32)> + '_ {
        self.st.bosses_at.iter().filter_map(|b| match b.law {
            crate::bosslaw::Law::Lid(l)
                if b.came <= self.st.t && self.st.parts_of(b.key).is_none_or(|p| p.living()) =>
            {
                Some((b.key, b.pos, l.state, l.age))
            }
            _ => None,
        })
    }

    /// Whether the feet are on a Slammin' Lid's top
    pub(crate) fn aboard(&self) -> bool {
        !self.st.in_air
            && self.st.bosses_at.iter().any(|b| {
                b.kind == crate::world::KIND_LID && crate::lidtop::stands_on(b.pos, self.st.q)
            })
    }

    /// The feet went into the water
    pub fn drowned(&self) -> bool {
        self.st.water
    }

    /// The frame no HP was left, if that came
    pub fn dead_at(&self) -> Option<i32> {
        self.st.dead_at
    }

    /// The first hits it took as they came (at most six)
    pub fn hits(&self) -> &[super::Foreseen] {
        &self.st.foresight.hits[..self.st.foresight.n]
    }

    /// HP to what no hit of [`Mind::hits`] has: the Stingers' beams, a Fish Stick's shots, the enemy's ink
    pub fn other_losses(&self) -> [(f32, &'static str); 3] {
        [
            (self.st.beam, "beam"),
            (self.st.fish, "fish stick's shots"),
            (self.st.ink_lost + self.st.ink_there, "enemy ink"),
        ]
    }

    /// The boss the gun is on shot as `b` has it from here on, where it is that one: a boss brought home where the run has brought it
    pub fn boss_moved(&mut self, b: BossShots) {
        if let Some(on) = self.st.boss.as_mut().filter(|o| o.key == b.key) {
            *on = b;
        } else if let Some(h) = self.st.held.iter_mut().find(|h| h.boss.key == b.key) {
            h.boss = b;
        }
    }

    /// The boss the gun is on: frames of shots left to its kill, and when and where the feet were at it; with the gun apart from the feet
    /// and on no boss now, the one it was on last
    pub fn boss(&self) -> Option<(Key, f32, Dead)> {
        let key = match self.st.boss {
            Some(b) => b.key,
            None => self.free.as_ref()?.last?,
        };
        let (_, left, dead) = self.st.boss_of(key)?;
        Some((key, left.max(0.0), dead))
    }

    /// A boss of the run's as it holds it
    pub fn held_shot(&self, key: Key) -> Option<BossShots> {
        self.st.boss_of(key).map(|b| b.0)
    }

    /// Where shots at a boss go from the feet now
    pub fn shot_point(&self, scene: &Scene, b: &BossShots) -> [f32; 3] {
        let body = b
            .by_trail
            .then(|| super::eel_body(&scene.look, &self.st))
            .flatten();
        Brain::target_now(&scene.look, &self.st, b, self.st.t as f32, body.as_deref()).0
    }

    /// The frames of fire still to go of a boss of the run's, none where it holds no such boss
    pub fn boss_left(&self, key: Key) -> Option<f32> {
        let (_, left, dead) = self.st.boss_of(key)?;
        Some(if dead.is_some() { 0.0 } else { left.max(0.0) })
    }

    /// The Salmonids the run still has that come after the feet
    pub fn comers(&self) -> impl Iterator<Item = Seen> + '_ {
        self.st.comers.iter().map(|c| Seen {
            kind: c.kind,
            record: c.record,
            pos: c.pos,
            hp: c.hp,
            biting: c.biting.is_some(),
        })
    }

    /// Whether something in its bite's reach of the feet soon would knock them into the sea: what
    /// bites, and how far off the sea is along its knock. A knock goes on the way from what bit to
    /// the feet, and ground under the water or none is the player's drowning
    pub fn sea_knock(&self, brain: &Brain, scene: &Scene) -> Option<(u8, f32)> {
        let q = self.st.q;
        if self.st.in_air {
            return None;
        }
        let age = self.st.t as f32;
        let widened = |kind: u8| {
            if kind == KIND_EEL {
                crate::executor::head_error(age.min(SEA_WIDEN_AGE))
            } else {
                0.0
            }
        };
        // The head's bite as it may come; a lesser's only as it lands ([`Mind::sea_knock_by_bites`]), which the run's gun may have it dead first
        let bites = self
            .st
            .comers
            .iter()
            .filter(|c| c.kind == KIND_EEL)
            .filter(|c| c.hp > 0.0 && (c.pos[1] - q[1]).abs() <= super::BITE_HIGH)
            .filter(|c| flat(c.pos, q) <= c.reach + c.speed * SEA_SOON + widened(c.kind))
            .find_map(|c| {
                let way = crate::geom::toward(c.pos, q);
                // By the game's law where it is on, the knock run in the mind with the stick
                // against it, else the rows' third quartile of its kind's carries
                match super::bite_knock(c.kind) {
                    Some((pace, hold)) => brain
                        .law_drowns(&scene.look, &self.st, way, pace, hold)
                        .map(|d| (c.kind, d)),
                    None => brain
                        .sea_along(q, way, super::knock_reach(c.kind)[2])
                        .map(|d| (c.kind, d)),
                }
            });
        // What lands on the feet knocks them off its middle the same way: a Flipper-Flopper's dive,
        // a Lid, a Scrapper, an Eel's coil
        let now = self.st.t as f32;
        bites.or_else(|| {
            scene
                .look
                .fc
                .zones
                .iter()
                .enumerate()
                .filter(|(_, z)| {
                    z.hard && z.name != "missile" && z.name != "rain" && z.name != "shot"
                })
                .filter(|(i, z)| {
                    (z.frames - now).abs() <= SEA_SOON
                        && z.holds(q, 0.5)
                        && scene.look.zone_live(&self.st, *i)
                })
                .find_map(|(_, z)| {
                    let way = crate::geom::toward(z.centre, q);
                    let way = if way == [0.0, 0.0] { [1.0, 0.0] } else { way };
                    brain
                        .sea_along(q, way, super::knock_reach(0)[2])
                        .map(|d| (ZONE_KNOCK, d))
                })
        })
    }

    /// A lesser's bite the run has taken since its `from`th hit that knocks the feet into the sea:
    /// by its kind's knock along the way from it to the feet, as [`Mind::sea_knock`] has a bite to
    /// come. Only bites that land count, so one the run's own shots kill first does not
    pub fn sea_knock_by_bites(&self, brain: &Brain, from: usize) -> Option<(u8, f32)> {
        let q = self.st.q;
        if self.st.in_air {
            return None;
        }
        self.hits().iter().skip(from).find_map(|h| {
            if h.kind == KIND_EEL || h.kind == super::FROM_ZONE || h.takes <= 0.0 {
                return None;
            }
            // A lesser's knock by the game's law is the mind's own, which takes the feet into the
            // water where it does
            if super::law_knock(h.kind).is_some() {
                return None;
            }
            let c = self.st.comers.iter().find(|c| c.record == h.record)?;
            brain
                .sea_along(
                    q,
                    crate::geom::toward(c.pos, q),
                    super::knock_reach(c.kind)[2],
                )
                .map(|d| (c.kind, d))
        })
    }

    /// The run's next step is wary of what lands beside the feet, which may be `off` from where it has them
    pub fn be_wary(&mut self, off: f32) {
        self.st.wary = off;
        self.st.beside = (0.0, 0.0);
    }

    /// What landed beside them since: the HP, and the chance to die ([`State::lands_beside`])
    pub fn landed_beside(&self) -> (f32, f32) {
        self.st.beside
    }

    /// What is known to land where, that kills or nearly: its name, its middle, how far round it reaches and in how many frames
    pub fn to_land(&self, scene: &Scene) -> Vec<(&'static str, [f32; 3], f32, f32)> {
        let t = self.st.t as f32;
        let zones = scene
            .look
            .fc
            .zones
            .iter()
            .enumerate()
            .filter(|(i, z)| z.hard && z.frames > t && scene.look.zone_live(&self.st, *i))
            // The run's own Maws tells of itself
            .filter(|(_, z)| z.name != "maws");
        zones
            .map(|(_, z)| (z.name, z.centre, z.radius, z.frames - t))
            .chain(self.st.bosses_at.iter().filter_map(|b| {
                let (at, left) = b.law.strikes()?;
                Some(("flipper", at, crate::danger::FLIPPER_STRIKE, left))
            }))
            // The bombs of the run's own Steelheads, as a row would tell of them
            .chain(
                self.st
                    .thrown
                    .iter()
                    .filter(|b| b.1 > t)
                    .map(|b| ("bomb", b.0, crate::danger::BOMB_RADIUS, b.1 - t)),
            )
            .chain(self.st.comers.iter().filter_map(|c| {
                let (at, left) = super::lives::rises(c, self.st.t)?;
                Some(("maws", at, crate::danger::MAWS_RADIUS, left))
            }))
            .filter(|z| matches!(z.0, "flipper" | "lid" | "maws" | "bomb"))
            .collect()
    }

    /// How many frames are to spare for the feet to be out from under what is to land and kills them, at a pace between a wade's and
    /// a walk's; none under nothing
    pub fn to_spare(&self, scene: &Scene) -> Option<f32> {
        self.to_spare_at(scene, 0.08)
    }

    /// The same at a pace, units a frame
    fn to_spare_at(&self, scene: &Scene, pace: f32) -> Option<f32> {
        const PAST: f32 = 1.0;
        let q = self.st.q;
        self.to_land(scene)
            .into_iter()
            .filter(|(_, at, ..)| (q[1] - at[1]).abs() <= super::FLIPPER_STRIKE_UP)
            .filter_map(|(name, at, round, left)| {
                // A worker above 500 HP need only clear the Lid's lethal middle.
                let round = if name == "lid" && self.st.hp > super::LID_EDGE {
                    super::LID_INNER
                } else {
                    round
                };
                let deep = round + PAST - flat(at, q);
                (deep > 0.0).then_some(left - deep / pace)
            })
            .min_by(f32::total_cmp)
    }

    /// The chance a frame that the feet stay under what is to land and kills them: none with a
    /// second and more to spare, one in two seconds with none
    ///
    /// At the pace of the ground the feet are on, on the enemy's ink half of the other's
    pub fn under_strikes(&self, brain: &Brain, scene: &Scene) -> f32 {
        let spare = self.to_spare(scene).map(|spare| {
            let pace = if self.on_enemy_ink(brain, scene) {
                0.045
            } else {
                0.09
            };
            self.to_spare_at(scene, pace).unwrap_or(spare)
        });
        let most = 3.0;
        spare.map_or(0.0, |spare| (1.0 - spare / 60.0).clamp(0.0, most) / 120.0)
    }

    /// What the foes near the feet may do to them, a frame: the HP their bites would take, and the
    /// chance one kills, by all the HP or by a knock into the sea; each by how likely the foe is in
    /// its reach of the feet with its place known to within `off`, one in reach biting every
    /// `every` frames
    pub fn near_misses(&self, brain: &Brain, off: f32) -> (f32, f32) {
        let q = self.st.q;
        let (mut hurt, mut kills) = (0.0, 0.0);
        for c in self.st.comers.iter().filter(|c| c.hp > 0.0) {
            if (c.pos[1] - q[1]).abs() > super::BITE_HIGH {
                continue;
            }
            let away = flat(c.pos, q);
            let gap = (away - c.reach) / off;
            let least = match crate::world::is_lesser(c.kind) {
                true if away < 5.0 => NEAR_BITES[0] / 60.0,
                true if away < 8.0 => NEAR_BITES[1] / 60.0,
                _ if c.kind == KIND_EEL => crate::danger::head_bites(away) / 60.0,
                _ => 0.0,
            };
            if gap > 3.0 && least <= 0.0 {
                continue;
            }
            // The normal's upper tail, near enough
            let chance = (1.0 / (1.0 + (1.7 * gap).exp()) / BITES_EVERY).max(least);
            let takes = if c.kind == KIND_EEL {
                EEL_BITE
            } else {
                crate::danger::bite_of(c.kind).1
            };
            hurt += chance * takes;
            let falls = || {
                !self.st.in_air
                    && brain
                        .sea_along(
                            q,
                            crate::geom::toward(c.pos, q),
                            super::knock_reach(c.kind)[2],
                        )
                        .is_some()
            };
            if takes >= self.st.hp || falls() {
                kills += chance;
            }
        }
        (hurt, kills)
    }

    /// The Eel's head as the run has it, with how far off the feet
    pub fn eel_head(&self) -> Option<([f32; 3], f32)> {
        let c = self.st.comers.iter().find(|c| c.kind == KIND_EEL)?;
        Some((c.pos, flat(c.pos, self.st.q)))
    }

    /// The Steel Eel the game's spawner makes next within so many frames, as it would with nothing
    /// killed till then: when it comes out, where and facing which way
    pub fn next_eel(&self, within: i32) -> Option<EelToCome> {
        let mut sp = self.st.spawner.clone()?;
        (1..=within).find_map(|t| {
            let b = sp.frame().into_iter().find(|b| b.kind == KIND_EEL)?;
            let (at, fwd) = b.place;
            Some(EelToCome { t, at, fwd })
        })
    }

    /// The Eel's search from where the run has it to every place of the stage, for [`Mind::driver_passes`]; none without an Eel, or once it dies
    pub fn eel_flood(&self, scene: &Scene) -> Option<super::EelFlood> {
        if self.st.eel_dying_for().is_some() {
            return None;
        }
        let c = self.st.comers.iter().find(|c| c.kind == KIND_EEL)?;
        let nav = crate::navtable::loaded(scene.look.w.stage)?;
        super::EelFlood::new(nav, super::eel_actor(c), scene.look.w.tide)
    }

    /// The frames from now the Eel's driver is in the gun's reach and line from a place, before its
    /// head has come round to feet that stay there, and the share of the shots that land by how far
    /// off it is
    pub fn driver_passes(
        &self,
        brain: &Brain,
        scene: &Scene,
        flood: &super::EelFlood,
        q: [f32; 3],
        to_come: Option<EelToCome>,
    ) -> Option<(f32, f32, f32)> {
        const BEHIND: f32 = 260.0;
        const STEP: usize = 12;
        const MOST: usize = 840;
        /// The feet are gone from its way so long before it is there, and a pass is long enough for a kill
        const LEAVE: f32 = 40.0;
        const LONG: f32 = 108.0;
        /// Every shot at it lands from so near, half of them so much farther. From the 19.5
        /// platform 9 hits in 55 frames with it 12.5 off, as many in the mind's own world
        const FULL: f32 = 12.0;
        const FALLS: f32 = 6.0;
        let (look, st) = (&scene.look, &self.st);
        // One yet to come out rises first where it does, its driver over it till its head is as far on as that is behind it
        let fresh = to_come.map(|e| (super::fresh_eel(e.at, e.fwd, e.t).1, e.t as f32));
        let (eel, begins) = match &fresh {
            Some((eel, t)) => (eel, t + super::EEL_RISES),
            None => (super::eel_of(look, st)?, 0.0),
        };
        let nav = crate::navtable::loaded(look.w.stage)?;
        let (points, length) = flood.way_on_face(nav, q).ok()?;
        let comes = begins + (length - crate::danger::EEL_HEAD_AHEAD).max(0.0) / super::EEL_WALK;
        let along = |mut s: f32| {
            let mut at = flood.start();
            for p in &points {
                let d = flat(at, *p).max(0.01);
                if s <= d {
                    return core::array::from_fn(|i| at[i] + (p[i] - at[i]) * s / d);
                }
                s -= d;
                at = *p;
            }
            at
        };
        let wide = crate::tactics::EEL_DRIVER_WIDE;
        let water = crate::job::water_line(look.w.tide);
        let mut passes: Option<(f32, f32, f32)> = None;
        let from = begins as usize;
        for t in (from..from + MOST).step_by(STEP).map(|t| t as f32) {
            if t + LEAVE > comes {
                break;
            }
            let tail = if fresh.is_none() && t <= BEHIND && !st.eel_ring.is_empty() {
                super::eel_actor_at(eel, &st.eel_ring, st.t + (t - BEHIND) as i32)
            } else {
                along((t - begins - BEHIND).max(0.0) * super::EEL_WALK)
            };
            let driver = eel.driver_over(tail);
            // One that has just come out has its driver under the water still: from the stands over
            // the place it comes out at no shot ever took anything off it
            let open = driver[1] > water
                && crate::gun::reaches(q, driver, wide)
                && brain.shot_line(q, driver, wide, None);
            // What of the shots at it land by how far off it is
            let lands = (1.0 - (flat(q, driver) - FULL).max(0.0) / FALLS).max(0.2);
            match &mut passes {
                Some((_, till, sum)) if open => {
                    *till = t + STEP as f32;
                    *sum += lands;
                }
                None if open => passes = Some((t, t + STEP as f32, lands)),
                Some((from, till, _)) if *till - *from >= LONG => break,
                Some(_) => passes = None,
                None => {}
            }
        }
        passes.map(|(from, till, sum)| (from, till, sum * STEP as f32 / (till - from)))
    }

    /// The length of the head's way to the feet by the game's mesh for it, by the middles of what it goes through; without end where it does not get there
    pub fn eel_way(&self, scene: &Scene) -> Option<f32> {
        let (look, q) = (&scene.look, self.st.q);
        let c = self.st.comers.iter().find(|c| c.kind == KIND_EEL)?;
        let nav = crate::navtable::loaded(look.w.stage)?;
        let way = super::eel_corridor_to(nav, super::eel_actor(c), q, look.w.tide)?;
        let Some(goal) = way.goal else {
            return Some(f32::INFINITY);
        };
        let mut at = c.pos;
        let mut long = 0.0;
        for p in way.portals() {
            let mid = core::array::from_fn(|i| (p.left[i] + p.right[i]) / 2.0);
            long += flat(at, mid);
            at = mid;
        }
        Some(long + flat(at, goal))
    }

    /// A measure's: the hits taken since the last call, the run's own list of them emptied (it keeps six)
    pub fn take_hits(&mut self) -> Vec<super::Foreseen> {
        let out = self.hits().to_vec();
        self.st.foresight.n = 0;
        out
    }
}

/// A hit's cause in words: what bit, or what landed
pub(crate) fn hit_name(kind: u8) -> &'static str {
    use crate::world as k;
    match kind {
        k::KIND_CHUM => "Chum",
        k::KIND_COHOCK => "Cohock",
        k::KIND_SMALLFRY => "Smallfry",
        k::KIND_SNATCHER => "Snatcher",
        k::KIND_STEELHEAD => "Steelhead",
        k::KIND_FLYFISH => "Flyfish",
        k::KIND_SCRAPPER => "Scrapper",
        k::KIND_EEL => "Eel head",
        k::KIND_STINGER => "Stinger",
        k::KIND_MAWS => "Maws",
        k::KIND_DRIZZLER => "Drizzler",
        k::KIND_PILLAR => "Fish Stick",
        k::KIND_FLIPPER => "Flipper",
        k::KIND_BIG_SHOT => "Big Shot",
        k::KIND_LID => "Lid",
        super::EEL_BODY_HIT => "Eel body",
        FROM_ZONE => "zone",
        _ => "?",
    }
}

/// A part's gun with no boss's shots of the rule's or its own: a stay or a run for a boss, or with
/// the gun on what comes, shoots what comes; any other meets what bites on its way
fn base_gun(leg: &Leg) -> MoveGun {
    match leg.aim {
        Aim::Comers => MoveGun::Comers,
        Aim::Boss(_) | Aim::BossFirst(_)
            if matches!(leg.walk, Walk::Stand | Walk::Along(_) | Walk::Away) =>
        {
            MoveGun::Comers
        }
        _ => MoveGun::Silent,
    }
}

/// A part as the look's move
fn move_of(leg: &Leg) -> Move {
    let way = match &leg.walk {
        Walk::Stand => Way::Stand,
        Walk::Along(d) => Way::Along(*d),
        Walk::To(q, r) => Way::To(*q, *r),
        Walk::Path(points) => Way::Path(points.clone()),
        Walk::Over(q, frames) => Way::Over(*q, *frames),
        Walk::Wall(..) => Way::Stand,
        Walk::Eggs => Way::Eggs,
        // Its way is worked out by the step
        Walk::Away => Way::Along([1.0, 0.0]),
        Walk::Leap(to) => Way::Leap(*to),
    };
    let gun = match leg.aim {
        Aim::Meet | Aim::Ring(_) | Aim::Bomb(_) => MoveGun::Silent,
        Aim::Comers => MoveGun::Comers,
        Aim::Boss(b) | Aim::BossFirst(b) => MoveGun::Boss(b),
        Aim::Chain => MoveGun::Chain,
        Aim::Strip => MoveGun::Strip,
    };
    Move {
        swim: leg.swim,
        gun,
        way,
        // A part's stick goes where the part says, an edge the stick meets is its own to have said
        sheer: false,
        does_plan: false,
        ring: Ring::Free,
        then_over: None,
    }
}

impl Brain {
    /// A shot as the mind has it: none if it is no boss's ([`BossShots`])
    pub(crate) fn boss_as_shot(&self, shot: &Shot, w: &World) -> Option<BossShots> {
        self.boss_shots(shot, w)
    }
}

impl BossShots {
    /// Put the window of a later observation on the job's clock.
    fn starting_at(mut self, t: i32) -> Self {
        let dt = t as f32;
        if let Some(fish) = &mut self.fish {
            fish.starting_at(t);
        }
        self.from += dt;
        self.until += dt;
        self.ready += dt;
        self.due += dt;
        self.arrive += dt;
        if let Some((_, release)) = &mut self.bomb_from {
            *release += dt;
        }
        self
    }

    /// Frames of shots its kill takes
    pub fn frames(&self) -> f32 {
        self.frames
    }

    /// The same with an Eel's driver where its body has got to in the mind, by its head's own trail, and not on in a straight line from
    /// where the run began
    pub fn on_trail(mut self) -> Self {
        self.by_trail = true;
        self
    }

    /// The same with the boss moved by so much, what its shots are from moved with it: a boss
    /// brought home where a run has brought it
    pub fn moved(mut self, by: [f32; 3]) -> Self {
        let shift = |q: [f32; 3]| [q[0] + by[0], q[1] + by[1], q[2] + by[2]];
        self.at = shift(self.at);
        if let Some((q, r)) = self.bomb_from {
            self.bomb_from = Some((shift(q), r));
        }
        if let Some((q, way)) = self.back {
            self.back = Some((shift(q), way));
        }
        self
    }
}
#[cfg(test)]
mod event_tests {}
