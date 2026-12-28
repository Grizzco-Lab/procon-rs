use super::*;
use crate::bosslaw::{FLIP_DIVE, FLIP_JUMP, FLIP_WAIT};
use crate::brain::{GunClass, Shot};
use crate::danger::{FLIPPER_DOWN, Forecast};
use crate::paint::Owner;
use crate::rollout::Held;
use crate::world::{KIND_FLIPPER, Tracker, testing::*};
use gameplay_data::state::Entity;

const PAINT: f32 = 6.4;
const CENTRE: [f32; 3] = [0., 15.5, 0.];

fn dive(hp: i32) -> Entity {
    let mut e = salmonid(KIND_FLIPPER, [0., 23., 0.], hp);
    e.behaviour_state = FLIP_DIVE;
    e.aim = CENTRE;
    e
}

fn check(foes: Vec<Entity>, test: impl FnOnce(&Brain, &Look, &mut State)) {
    let b = Brain::new(None);
    let w = Tracker::default()
        .see(&row(400, player(CENTRE), foes))
        .unwrap();
    let fc = Forecast::new(&w);
    let look = b.look_at(&w, &fc, &[]);
    test(&b, &look, &mut b.state_now(&look));
}

fn step(b: &Brain, look: &Look, st: &mut State, frames: i32) {
    st.t += frames;
    b.what_lands(look, st, frames);
}

fn flipper(st: &State) -> Flipper {
    let Law::Flipper(f) = st.bosses_at[0].law else {
        panic!()
    };
    f
}

#[test]
fn the_hoop_overwrites_old_paint_and_only_the_painted_branch_captures() {
    let mut e = dive(12000);
    e.behaviour_state = FLIP_JUMP;
    e.state_time = 79.;
    check(vec![e], |b, look, st| {
        let rim = [6.2, 15.5, 0.];
        st.paint_run.as_mut().unwrap().own_disk(0, CENTRE, PAINT);
        step(b, look, st, 1);
        assert_eq!(b.run_owner(look, st, CENTRE), Owner::Enemy);
        let mut missed = st.clone();
        // Paint enough at once. The counter waits for queries, not successive wins.
        st.paint_run.as_mut().unwrap().own_disk(2, CENTRE, 5.2);
        step(b, look, st, 10);
        assert!(flipper(st).share > RING_DONE && !flipper(st).captured);
        assert_eq!(b.run_owner(look, st, rim), Owner::Enemy);
        step(b, look, st, 1);
        assert!(flipper(st).captured && !look.zone_live(st, 0));
        assert_eq!(b.run_owner(look, st, rim), Owner::Ours);
        assert_eq!(st.parts[0].hp[0], 12000);
        st.paint_run.as_mut().unwrap().enemy(13, CENTRE, PAINT);
        step(b, look, st, 197);
        assert_eq!(b.run_owner(look, st, CENTRE), Owner::Enemy);
        assert_eq!(
            (flipper(st).state, st.parts[0].hp[0], st.hp),
            (FLIPPER_DOWN, 3000, 1000.)
        );
        step(b, look, &mut missed, 208);
        assert!(look.zone_live(&missed, 0));
        assert_eq!(missed.parts[0].hp[0], 12000);
        assert_eq!(missed.lost, 1800.);
    });
}

#[test]
fn the_rows_strict_capture_cancels_just_its_own_strike() {
    let mut a = dive(12000);
    a.progress = RING_DONE.next_up();
    let mut b = dive(12000);
    b.progress = RING_DONE;
    b.record = 2;
    b.aim[0] = 20.;
    b.position[0] = 20.;
    check(vec![a, b], |_, look, st| {
        assert_eq!(look.fc.zones.len(), 2);
        for i in 0..2 {
            let key = look.fc.zone_source(i).unwrap();
            assert_eq!(look.zone_live(st, i), key == (2, 1));
        }
    });
}

#[test]
fn the_landing_charges_one_holder_once_then_the_body_recovers() {
    for (hp, after) in [(12000, 3000), (10500, 2000), (1800, 1800)] {
        let mut e = dive(hp);
        e.progress = 0.7;
        check(vec![e], |b, look, st| {
            let s = &look.w.foes[0];
            let shot = Shot::at(GunClass::Window, s, s.pos, 2.);
            let boss = b.boss_shots(&shot, look.w).unwrap();
            st.held.push(Held::fresh(boss));
            if hp == 12000 {
                st.take_up(Some(s.key()));
            }
            step(b, look, st, 7);
            assert_eq!(st.parts[0].hp[0], hp);
            step(b, look, st, 1);
            assert_eq!(st.parts[0].hp[0], after);
            assert_eq!(
                st.boss_of(s.key()).unwrap().1,
                after as f32 * gun::shot_frames() / gun::shot_damage()
            );
            step(b, look, st, 248);
            assert!(Brain::part_point(look, st, &boss).is_some());
            step(b, look, st, 1);
            assert!(Brain::part_point(look, st, &boss).is_none());
            step(b, look, st, 21);
            assert_eq!((flipper(st).state, flipper(st).age), (FLIP_WAIT, 0.));
            assert_eq!(st.parts[0].hp[0], after);
        });
    }
}
