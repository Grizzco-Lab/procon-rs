//! A run's state written back as a row, so that the bot's own reading of a row serves the
//! offline world too. What the run does not simulate stays as the first row had it.

use super::{Brain, Mind, Scene, World};
use crate::bosslaw::Law;
use crate::geom::{dist, finite};
use crate::paint::Owner;
use crate::rollout::{self, Comer, Pace};
use crate::world::{Foe, KIND_EEL, KIND_STINGER, is_lesser};
use crate::{beam, danger};
use gameplay_data::state::{self, Attack, Entity};

impl Mind {
    /// The row a planner can see now. `previous` is the last one it saw.
    pub(crate) fn row(&self, brain: &Brain, scene: &Scene, previous: &World) -> World {
        let start = scene.look.w;
        let mut w = start.clone();
        let st = &self.st;
        // At the switch no update has happened. In particular a look may initialise a squid as
        // a kid, clamp an unknown HP or discard eggs high above it. Keep the observation intact.
        if st.t == 0 {
            return w;
        }
        w.f += st.t as u64;
        w.df = w.f.saturating_sub(previous.f).max(1);
        w.timer = (w.timer - st.t).max(0);
        w.now_s += f64::from(st.t) / 60.0;
        w.fps = 60.0;
        if w.me.tick != state::UNKNOWN_U32 {
            w.me.tick = w.me.tick.wrapping_add(st.t as u32);
        }
        self.player_row(brain, scene, previous, &mut w);
        self.egg_row(brain, scene, &mut w);
        self.attack_row(&mut w);
        self.foe_row(scene, previous, &mut w);
        self.defeats(scene, &mut w);
        w
    }

    /// These counters also tell the search which threats have already been dealt with.
    fn defeats(&self, scene: &Scene, w: &mut World) {
        let credit = |kind: u8| {
            let p = &mut w.me;
            if p.defeats >= 0 {
                p.defeats += 1;
            }
            if !is_lesser(kind) && p.boss_defeats >= 0 {
                p.boss_defeats += 1;
            }
            if let Some(n) = p.defeats_by_kind.get_mut(usize::from(kind))
                && *n >= 0
            {
                *n += 1;
            }
        };
        let kind = |record| {
            scene
                .look
                .w
                .foes
                .iter()
                .find(|s| s.raw.record == record && s.alive())
                .map(|s| s.raw.kind)
        };
        let lessers = self.st.lessers_died.iter().filter_map(|&(_, record)| {
            if let Some(k) = record.checked_sub(scene.look.first_lesser) {
                self.st.spawn_log.get(usize::from(k)).map(|a| a.1)
            } else {
                kind(record)
            }
        });
        let dead = self.bosses_dead();
        let bosses = dead.iter().filter_map(|(key, _, _)| {
            kind(key.0)
                .or_else(|| {
                    self.st
                        .bosses_at
                        .iter()
                        .find(|b| b.key == *key)
                        .map(|b| b.kind)
                })
                .or_else(|| (*key == rollout::SPAWNED_EEL).then_some(KIND_EEL))
        });
        lessers.chain(bosses).for_each(credit);
    }

    fn player_row(&self, brain: &Brain, scene: &Scene, previous: &World, w: &mut World) {
        let st = &self.st;
        let p = &mut w.me;
        p.position = st.q;
        p.hp = st.hp.round().max(0.0) as i32;
        p.ink = st.ink;
        p.velocity = [
            st.vel_was[0] + st.vel_off[0],
            (st.q[1] - previous.me.position[1]) / w.df as f32,
            st.vel_was[1] + st.vel_off[1],
        ];
        // The hands and gun see AimAhead. A turn on the way to a target can
        // advance it without firing or updating the last shot's cached aim.
        p.aim = st.aim_ahead.aim();
        p.aim_pitch = st.aim_ahead.aim_pitch();
        w.turning = st.aim_ahead.pending_turn();
        if let Some(view) = &mut w.view {
            // The look carries yaw and pitch, but no camera boom. Preserve the row's offset
            // from the player in view coordinates as its basis turns.
            let before = scene.look.w.pos();
            let off = view.rotation.map(|r| {
                (0..3)
                    .map(|i| r[i] * (view.position[i] - before[i]))
                    .sum::<f32>()
            });
            let [x, _, z] = p.aim;
            let s = p.aim_pitch.clamp(-1.0, 1.0);
            let c = (1.0 - s * s).sqrt();
            view.rotation = [[-z, 0.0, x], [-x * s, c, -z * s], [-x * c, -s, -z * c]];
            view.position = core::array::from_fn(|i| {
                st.q[i] + (0..3).map(|k| off[k] * view.rotation[k][i]).sum::<f32>()
            });
        }
        let (mut class, mut enemy) = (0, false);
        let normal = self.wall_normal();
        if normal.is_none() {
            let owner = brain.ground_of(&scene.look, st, st.q).0;
            enemy = owner == Owner::Enemy;
            class = u8::from(st.in_air)
                + match owner {
                    Owner::Ours => 0,
                    Owner::Enemy => 2,
                    Owner::Neither => 4,
                };
        }
        if let Some(normal) = normal {
            p.normal = normal;
        } else if self.wall.is_some() {
            p.normal = [0., 1., 0.];
        }
        p.under_feet = class;
        p.in_enemy_ink = u8::from(enemy);
        if self.special_motion() {
            p.motion = 343;
            return;
        }
        // The mind has the player's form and whether it is in the air, no more. The row's motion
        // stays where it says the same.
        if !(self.spent > 0 && p.motion == 343)
            && state::motion_is_squid(p.motion) == st.squid
            && (scene.look.w.me.under_feet & 1 == 1) == st.in_air
        {
            return;
        }
        p.motion = match (st.squid, st.in_air, st.pace) {
            (true, true, _) => 153,        // Squid Jump
            (true, _, Pace::Stand) => 148, // Squid Wait
            (true, _, _) => 150,           // Squid Walk
            (_, true, _) => 175,           // Jump
            (_, _, Pace::Firing) => 111,   // Walk and shoot
            (_, _, Pace::Wade) => 109,     // Walk on the enemy's ink
            (_, _, Pace::Stand) => 95,     // Stand
            _ => 110,                      // Walk
        };
    }

    fn egg_row(&self, brain: &Brain, scene: &Scene, w: &mut World) {
        let st = &self.st;
        w.held = i16::from(st.holding);
        w.taking = st.holding && st.egg_ready > st.t;
        w.taking_since = w.taking.then(|| {
            (scene.look.w.f + st.egg_ready as u64).saturating_sub(rollout::PICKUP_FLIGHT as u64)
        });
        for n in [
            &mut w.banked,
            &mut w.banked_job,
            &mut w.team_banked,
            &mut w.team_banked_job,
        ] {
            if *n >= 0 {
                *n += st.banked as i16;
            }
        }
        // Only eggs admitted to the look occupy bits in 'taken'. Match in scene order, so
        // two eggs in the same place remain distinct even after taking the first.
        let mut eggs = scene.look.w.eggs.iter();
        let wait = gameplay_data::state::EGG_WAIT;
        w.eggs.clear();
        for (k, &position) in scene.look.eggs.iter().chain(&st.drops).enumerate() {
            let original = if k < scene.look.eggs.len() {
                eggs.find(|e| crate::world::egg_to_get(e) && brain.egg_at(e) == position)
                    .copied()
            } else {
                None
            };
            if k < 32 && st.taken & (1 << k) != 0 {
                continue;
            }
            let mut e = original.unwrap_or(Entity {
                kind: 0,
                record: rollout::SPAWNED_RECORDS + k as u16,
                activation: 0,
                ..Entity::UNKNOWN
            });
            if scene.look.egg_settle.get(k).is_none_or(|t| *t <= st.t) {
                e.state = wait;
                e.position = position;
            }
            w.eggs.push(e);
        }
    }

    fn foe_row(&self, scene: &Scene, previous: &World, w: &mut World) {
        let st = &self.st;
        let add = |raw: Entity| Foe {
            raw,
            pos: raw.position,
            hp: raw.hp[0],
            vel: [0.0; 3],
            turn: 0.0,
            dist: 0.0,
            carries: 0,
        };
        let crashing = |key| {
            st.bosses_at.iter().any(|b| {
                b.key == key && matches!(b.law, Law::Lid(l) if l.state == crate::bosslaw::LID_CRASH)
            })
        };
        // A Snatcher off with its egg
        let off = |key| st.bosses_at.iter().any(|b| b.key == key && !finite(b.pos));
        w.foes.retain(|s| {
            (s.alive() && !self.boss_dead(s.key()) && !off(s.key()))
                || (s.raw.kind == crate::world::KIND_LID && crashing(s.key()))
        });
        // The Eel has its own actor in the chase model.
        for c in st
            .comers
            .iter()
            .filter(|c| is_lesser(c.kind) && c.record >= scene.look.first_lesser)
        {
            let mut raw = fresh(c.kind, (c.record, 0), c.pos);
            raw.hp_max[0] = c.hp_at_first as i32;
            raw.receivers = 1;
            raw.target = w.me.slot as i8;
            w.foes.push(add(raw));
        }
        for b in st
            .bosses_at
            .iter()
            .filter(|b| b.came > 0 && finite(b.pos) && (!self.boss_dead(b.key) || crashing(b.key)))
        {
            let mut r = fresh(b.kind, b.key, b.pos);
            if b.kind == crate::world::KIND_LID {
                w.lid_starts.push((b.key, scene.look.w.f as i32 + b.came));
            }
            if let Some((n, hp)) = b.receivers() {
                r.receivers = n as u8;
                for h in r.hp.iter_mut().chain(&mut r.hp_past).take(n) {
                    *h = hp;
                }
                r.hp_max = r.hp;
                r.hp_max_past = r.hp_past;
                if rollout::lives::receivers(b.kind).is_some() {
                    super::strike::birth(&mut r);
                }
                let age = st.t - b.came;
                if let Some((axis, facing)) = b.landing {
                    r.aim = axis;
                    (r.behaviour_state, r.state_time) = crate::schedule::fish_state(age as f32);
                    if r.behaviour_state >= 8 {
                        let fish = crate::fishlaw::Fish::landing(axis, facing);
                        let t = if r.behaviour_state == 8 {
                            r.state_time
                        } else {
                            r.state_time + crate::fishlaw::LAND_FRAMES
                        };
                        for (k, q) in r.weak.iter_mut().enumerate() {
                            if let Some(p) = fish.at(k, t) {
                                *q = p;
                            }
                        }
                    }
                    r.state_time -= st.t as f32;
                }
                if b.kind == crate::world::KIND_LID {
                    r.weak[0] = [b.pos[0], b.pos[1] + crate::tactics::LID_HEAD_UP, b.pos[2]];
                }
                if b.kind == KIND_STINGER && age < beam::RISE_FRAMES {
                    (r.behaviour_state, r.state_time) = if age == beam::RISE_FRAMES - 1 {
                        (beam::BETWEEN, 0.0)
                    } else {
                        (beam::RISING, (age + 1) as f32)
                    };
                    r.state_time -= st.t as f32;
                }
            } else if scene.look.w.me.special == 20014 {
                super::strike::birth(&mut r);
            }
            w.foes.push(add(r));
        }
        let eel = rollout::eel_of(&scene.look, st).and_then(|e| rollout::eel_pose(e, st));
        if let Some((e, actor)) = &eel
            && st
                .comers
                .iter()
                .any(|c| c.kind == KIND_EEL && c.record == rollout::SPAWNED_EEL.0)
            && !self.boss_dead(rollout::SPAWNED_EEL)
        {
            let mut raw = fresh(KIND_EEL, rollout::SPAWNED_EEL, *actor);
            raw.hp[0] = e.hp;
            raw.hp_max[0] = e.hp;
            raw.receivers = 1;
            raw.behaviour_state = danger::EEL_RISING;
            raw.state_time = st
                .boss_log
                .iter()
                .find(|b| b.1 == KIND_EEL)
                .map_or(0.0, |b| 1.0 - b.0 as f32);
            w.foes.push(add(raw));
        }
        // A killed Eel still has a dangerous head until its death motion ends.
        if let Some((from, way, at)) = st.eel_died
            && st.t - at <= rollout::EEL_DEAD_HEAD
        {
            let mut r = scene
                .look
                .w
                .foes
                .iter()
                .find(|s| s.raw.kind == KIND_EEL)
                .map_or_else(|| fresh(KIND_EEL, rollout::SPAWNED_EEL, from), |s| s.raw);
            r.hp.fill(0);
            r.hp_past.fill(0);
            r.forward = [way[0], 0.0, way[1]];
            r.behaviour_state = danger::EEL_DYING;
            r.state_time = -at as f32;
            r.position = crate::geom::along(from, r.forward, danger::eel_slid((st.t - at) as f32));
            w.foes.push(add(r));
        }
        w.foes.retain_mut(|s| {
            let key = s.key();
            let before = previous.foes.iter().find(|p| p.key() == key);
            let r = &mut s.raw;
            r.state_time += st.t as f32;
            if let Some(b) = st.bosses_at.iter().find(|b| b.key == key) {
                r.position = b.pos;
                r.forward = [b.fwd[0], 0.0, b.fwd[1]];
                match b.law {
                    Law::Lid(l) => (r.behaviour_state, r.state_time) = (l.state, l.age),
                    Law::Snatcher(l) => (r.behaviour_state, r.state_time) = (l.state, l.age),
                    Law::Flipper(l) => {
                        (r.behaviour_state, r.state_time, r.aim) = (l.state, l.age, l.aim);
                        r.progress = if l.down() { l.share } else { f32::NAN };
                    }
                    Law::Stinger { wait, .. } if wait > 0 => {
                        if b.came == 0 {
                            (r.behaviour_state, r.state_time) =
                                (beam::RISING, (beam::RISE_FRAMES - wait) as f32);
                        }
                    }
                    Law::Stinger { k, to, .. } => {
                        (r.behaviour_state, r.state_time) = (beam::WALKING, k);
                        if b.came > 0 && beam::walked_to(b.pos, to) {
                            let age = (st.t - b.came - beam::RISE_FRAMES) as f32 - k;
                            (r.behaviour_state, r.state_time) = (beam::SEARCH, age);
                        }
                    }
                    Law::Steelhead(s) => (r.behaviour_state, r.state_time) = (s.state, s.age),
                    Law::Drizzler(d) => {
                        (r.behaviour_state, r.state_time) = (d.state, d.age);
                        if let Some(up) = d.inside() {
                            r.weak[0] = [b.pos[0], b.pos[1] + up, b.pos[2]];
                        }
                        if let Some(hop) = d.hop {
                            r.aim = hop.to;
                        }
                    }
                    Law::Round { state, age } => (r.behaviour_state, r.state_time) = (state, age),
                    Law::Held => (),
                }
            }
            let c = st
                .comers
                .iter()
                .find(|c| c.kind == r.kind && (c.kind == KIND_EEL || c.record == r.record));
            if let Some(c) = c {
                moving(r, c);
                if rollout::lives::chases(c.kind) {
                    rollout::lives::show(r, c, st.t);
                }
                if is_lesser(c.kind) {
                    r.hp[0] = c.hp.round().max(0.0) as i32;
                    if let Some(age) = c.attack {
                        (r.behaviour_state, r.state_time) = (danger::LESSER_ATTACK, age);
                    } else if c.rising || c.leap > 0.0 {
                        (r.behaviour_state, r.state_time) = (danger::LESSER_LEAP, c.leap);
                    } else if c.roar > 0.0 {
                        (r.behaviour_state, r.state_time) =
                            (7, (rollout::bite::ROAR - c.roar).max(0.0));
                    } else {
                        r.behaviour_state = 4; // Move
                        r.state_time = before
                            .filter(|p| p.raw.behaviour_state == 4)
                            .map_or(0.0, |p| p.raw.state_time + w.df as f32);
                    }
                }
            } else if is_lesser(r.kind) && !scene.look.fc.after_mate.iter().any(|c| c.key == key) {
                return false;
            }
            if r.kind == KIND_EEL
                && let Some((e, actor)) = &eel
            {
                r.position = *actor;
                if let Some(driver) = e.driver {
                    r.aim = driver;
                }
                if r.behaviour_state == danger::EEL_RISING && r.state_time > rollout::EEL_RISES {
                    r.behaviour_state = danger::EEL_CHASE;
                    r.state_time -= rollout::EEL_RISES;
                }
            }
            for q in &mut r.weak {
                for (i, a) in q.iter_mut().enumerate() {
                    *a += r.position[i] - s.pos[i];
                }
            }
            self.boss_row(scene, r);
            // A death slide is a head without a driver. A salvo may also
            // project the tower beyond the frame its bodies last stepped.
            if !(r.kind == KIND_EEL && r.behaviour_state == danger::EEL_DYING)
                && (r.kind != KIND_STINGER || st.parts_t == st.t)
                && let Some(parts) = st.parts_of(key)
            {
                parts.project(r);
            }
            self.special_row(r);
            if r.kind == crate::world::KIND_LID && r.behaviour_state == crate::bosslaw::LID_CRASH {
                r.hp[0] = 0;
            }
            s.hp = r.hp[0];
            s.pos = r.position;
            s.dist = dist(s.pos, w.me.position);
            (s.turn, s.vel) = Foe::motion(
                r,
                w.f,
                before.map(|b| (previous.f, b.pos, b.vel, b.raw.forward)),
            );
            finite(s.pos)
        });
        if let Some((e, _)) = eel {
            for (i, &q) in e.points.iter().skip(1).enumerate() {
                let mut a = Attack::unknown(state::ATTACK_EEL_POINT, i as u16);
                a.position = q;
                a.a = q;
                w.attacks.push(a);
            }
        }
    }

    fn boss_row(&self, scene: &Scene, r: &mut Entity) {
        let st = &self.st;
        let key = (r.record, r.activation);
        if let Some((b, left, _)) = st.boss_of(key) {
            if let Some(fish) = b.fish {
                let hp = st
                    .fish_hp
                    .iter()
                    .chain(st.held.iter().filter_map(|h| h.fish_hp.as_ref()))
                    .find(|(k, _)| *k == key)
                    .map_or(fish.hp, |(_, hp)| *hp);
                let odds = st
                    .fish_odds
                    .iter()
                    .chain(st.held.iter().filter_map(|h| h.fish_odds.as_ref()))
                    .find(|(k, _)| *k == key)
                    .map(|(_, odds)| odds);
                // A spread distribution can have no individual fish over half, yet
                // still be short of a kill. Keep the likeliest until it is dead.
                let last = odds.and_then(|o| {
                    (0..hp.len()).max_by(|&a, &b| o.alive_chance(a).total_cmp(&o.alive_chance(b)))
                });
                for (k, h) in r.hp.iter_mut().chain(&mut r.hp_past).enumerate() {
                    *h = if odds.is_some_and(|o| o.alive_chance(k) <= 0.5) && last != Some(k) {
                        0
                    } else {
                        hp[k]
                    };
                    if let Some(q) = fish.at(k, st.t as f32) {
                        r.weak[k] = q;
                    }
                }
            } else if r.kind == KIND_STINGER && left < b.frames {
                let gone = ((b.frames - left) / crate::schedule::pot_frames()) as usize;
                let alive = r.hp.iter().chain(&r.hp_past).filter(|&&hp| hp > 0).count();
                for h in
                    r.hp.iter_mut()
                        .chain(&mut r.hp_past)
                        .filter(|h| **h > 0)
                        .take(gone.min(alive.saturating_sub(1)))
                {
                    *h = 0;
                }
            } else if left < b.frames && b.bomb_from.is_none() && r.receivers == 1 {
                let rate = crate::gun::shot_damage() / crate::gun::shot_frames();
                if matches!(
                    r.kind,
                    crate::world::KIND_FLIPPER
                        | crate::world::KIND_LID
                        | crate::world::KIND_SNATCHER
                ) {
                    // The kill can include a future Down or aim time. Only fire has landed.
                    r.hp[0] = (r.hp[0] - ((b.frames - left) * rate).round() as i32).max(1);
                } else {
                    let hp = left * crate::gun::shot_damage() / crate::gun::shot_frames();
                    r.hp[0] = r.hp[0].min(hp.round().max(1.0) as i32);
                }
            }
        }
        if r.kind == crate::world::KIND_FLYFISH {
            self.show_flyfish(r);
        }
        if r.kind != KIND_STINGER {
            return;
        }
        let born = st.bosses_at.iter().find(|b| b.key == key && b.came > 0);
        if let Some(b) = born {
            for (rank, (k, _)) in
                r.hp.iter()
                    .chain(&r.hp_past)
                    .enumerate()
                    .filter(|(_, h)| **h > 0)
                    .enumerate()
            {
                r.weak[k] = [b.pos[0], b.pos[1] + beam::pot_up(rank), b.pos[2]];
            }
        }
        if let Some(i) = scene.look.salvo_of(st, key)
            && let salvo = &scene.look.salvos[i]
            && let Some((top, age)) = salvo.at(st.t)
            && age >= -beam::SEARCH_FRAMES
        {
            // Beams::go tracks this player's locator. Before the Search
            // the actor may not yet have named the player it will track.
            r.target = scene.look.w.me.slot as i8;
            for q in &mut r.weak {
                for (i, a) in q.iter_mut().enumerate() {
                    *a += salvo.actor[i] - r.position[i];
                }
            }
            r.position = salvo.actor;
            if let Some(k) =
                r.hp.iter()
                    .chain(&r.hp_past)
                    .enumerate()
                    .filter_map(|(i, h)| (*h > 0).then_some(i))
                    .max()
            {
                r.weak[k] = top;
            }
            (r.behaviour_state, r.state_time) = if age < 0 {
                (beam::SEARCH, (age + beam::SEARCH_FRAMES) as f32)
            } else {
                (beam::SHOT, age as f32)
            };
        }
    }

    fn attack_row(&self, w: &mut World) {
        let st = &self.st;
        let now = st.t as f32;
        // Bodies and unfixed missiles are projected from their own simulation below. Keep
        // original hard landing zones until their forecast impact, never replay a spent shot.
        w.attacks.retain_mut(|a| {
            let keep = match a.kind {
                state::ATTACK_MISSILE if finite(a.b) => {
                    let left = danger::missile_lands_in(a.state, a.state_time) - now;
                    fixed_missile(a, left);
                    return left > 0.0;
                }
                state::ATTACK_SHOT => !rollout::hazards::tracked(a) && now < a.r - a.state_time,
                state::ATTACK_BOMB => {
                    let (_, due) = danger::bomb_lands(a, true);
                    if a.state == 1 && now < due {
                        if due - now <= danger::BOMB_LANDED_FRAMES {
                            a.position = danger::bomb_lands(a, true).0;
                            a.state = 2;
                            a.state_time = danger::BOMB_LANDED - due;
                        } else {
                            // The forecast stores a landing, not the bomb's intermediate poses.
                            return false;
                        }
                    }
                    now < due
                }
                state::ATTACK_CANNON => true,
                state::ATTACK_RAIN_CLOUD => !rollout::hazards::tracked(a),
                _ => false,
            };
            a.state_time += now;
            keep
        });
        w.attacks.extend_from_slice(&st.hazards);
        for (k, m) in st.missiles[..st.missiles_n].iter().enumerate() {
            let age = now - (m.fixes_at - rollout::MISSILE_FIXED_AFTER);
            if age < 0.0 {
                continue;
            }
            let mut a = Attack::unknown(state::ATTACK_MISSILE, rollout::SPAWNED_RECORDS + k as u16);
            if let Some(q) = m.place {
                a.b = q;
                fixed_missile(&mut a, m.lands_at - now);
            } else {
                a.state = danger::MISSILE_APPROACH;
                a.state_time = age;
            }
            w.attacks.push(a);
        }
        for (k, &(position, due, from)) in st.thrown.iter().enumerate() {
            let left = due - now - danger::BOMB_LANDED_FRAMES;
            if left > 0.0 {
                // In the air, on its way from the one that threw it
                let mut a =
                    Attack::unknown(state::ATTACK_BOMB, rollout::SPAWNED_RECORDS + 32 + k as u16);
                let u = (1.0 - left / danger::BOMB_FLIGHT).clamp(0.0, 1.0);
                a.position = core::array::from_fn(|j| from[j] + (position[j] - from[j]) * u);
                a.position[1] += 24.0 * u * (1.0 - u);
                a.state = 1;
                a.state_time = danger::BOMB_FLIGHT - left;
                w.attacks.push(a);
                continue;
            }
            let mut a =
                Attack::unknown(state::ATTACK_BOMB, rollout::SPAWNED_RECORDS + 32 + k as u16);
            a.position = position;
            a.state = 2;
            a.state_time = danger::BOMB_LANDED - (due - now);
            w.attacks.push(a);
        }
    }
}

/// Invert the forecast's clocks.
fn fixed_missile(a: &mut Attack, left: f32) {
    a.state = [danger::MISSILE_CHASE, danger::MISSILE_CHASE_START]
        .into_iter()
        .find(|&s| danger::missile_lands_in(s, 0.0) >= left)
        .unwrap_or(danger::MISSILE_CURVE);
    a.state_time = danger::missile_lands_in(a.state, 0.0) - left;
}

fn fresh(kind: u8, (record, activation): (u16, u16), position: [f32; 3]) -> Entity {
    Entity {
        kind,
        record,
        activation,
        position,
        ..Entity::UNKNOWN
    }
}

fn moving(r: &mut Entity, c: &Comer) {
    r.position = c.pos;
    r.forward = [c.fwd[0], 0.0, c.fwd[1]];
    r.steer = c
        .way
        .as_ref()
        .and_then(|(path, _)| path.first())
        .copied()
        .unwrap_or([f32::NAN; 3]);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_fixed_missile_keeps_its_impact_frame_through_each_phase() {
        let mut a = Attack::unknown(state::ATTACK_MISSILE, 3);
        for left in 1..=danger::missile_lands_in(danger::MISSILE_CURVE, 0.0) as i32 {
            fixed_missile(&mut a, left as f32);
            assert_eq!(danger::missile_lands_in(a.state, a.state_time), left as f32);
        }
    }
}
