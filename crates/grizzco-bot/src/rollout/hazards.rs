//! A Drizzler's rain and a Big Shot's waves over a run, and the soft zones that only steer.
use super::{FROM_ZONE, State, danger, finite, flat, later, toward, zone_id};
use gameplay_data::state::{ATTACK_RAIN_CLOUD, ATTACK_SHOCKWAVE, ATTACK_SHOT, Attack};

pub(super) fn tracked(a: &Attack) -> bool {
    match a.kind {
        ATTACK_RAIN_CLOUD => {
            matches!(a.state, 2 | 3) && a.state_time.is_finite() && finite(a.a) && finite(a.b)
        }
        ATTACK_SHOCKWAVE => finite(a.position) && (0.0..25.0).contains(&a.r),
        ATTACK_SHOT => {
            finite(a.b)
                && a.state_time.is_finite()
                && ((a.state == 0 && a.r.is_finite()) || a.state == 1)
        }
        _ => false,
    }
}

// Until the row gives a direction keep XZ fixed.
fn rain(a: &mut Attack, q: [f32; 3]) -> bool {
    let way = toward(a.b, a.a);
    let age = a.state_time as i32;
    let fall = 0.02 / 0.07 * (1.0 - 0.93_f32.powi(age.max(0)));
    let sunny = a.state == 3;
    if sunny {
        a.a[1] -= fall;
    } else {
        a.b[1] = (a.b[1] - fall).max(a.a[1] - 30.0);
    }
    for (i, d) in [0, 2].into_iter().zip(way) {
        if !sunny && age >= 15 {
            a.a[i] += 0.06 * d;
        }
        // It reaches full depth at about 120.
        if sunny || age >= 150 {
            a.b[i] += 0.06 * d;
        }
    }
    a.state_time += 1.0;
    if !sunny && age >= 200 {
        a.state = 3;
        a.state_time = 0.0;
    }
    let h = a.a[1] - a.b[1];
    if h <= 0.0 || !(a.b[1]..=a.a[1]).contains(&q[1]) {
        return false;
    }
    let k = (q[1] - a.b[1]) / h;
    let axis = core::array::from_fn(|i| a.b[i] + k * (a.a[i] - a.b[i]));
    flat(q, axis) <= danger::RAIN_RADIUS
}

// A Big Shot's wave hurts these feet once, so one that has is taken out.
fn waves_and_rain(attacks: &mut Vec<Attack>, q: [f32; 3], frames: i32) -> (i32, i32) {
    let (mut wet, mut hits) = (0, 0);
    for _ in 0..frames {
        if attacks.is_empty() {
            break;
        }
        let mut born = Vec::new();
        attacks.retain_mut(|a| match a.kind {
            ATTACK_RAIN_CLOUD => {
                wet += i32::from(rain(a, q));
                a.state == 2 || a.a[1] > a.b[1]
            }
            ATTACK_SHOT => {
                a.state_time += 1.0;
                if a.state_time < if a.state == 0 { a.r } else { 120.0 } {
                    return true;
                }
                let mut w = Attack::unknown(ATTACK_SHOCKWAVE, a.index);
                w.position = a.b;
                w.r = 0.0;
                born.push(w);
                if a.state == 1 {
                    return false;
                }
                a.state = 1;
                a.state_time = 0.0;
                a.position = a.b;
                true
            }
            _ => {
                a.r += 25.0 / 320.0;
                if (a.r - 1.5..=a.r).contains(&flat(q, a.position))
                    && (-5.0..=2.8).contains(&(q[1] - a.position[1]))
                {
                    hits += 1;
                    return false;
                }
                a.r < 25.0
            }
        });
        attacks.extend(born);
    }
    (wet, hits)
}

impl State {
    pub(super) fn hazards_step(&mut self, step: i32) {
        if self.hazards.is_empty() {
            return;
        }
        let (wet, hits) = waves_and_rain(&mut self.hazards, self.q, step);
        for (name, takes) in [("rain", 3 * wet), ("wave", 400 * hits)] {
            if takes > 0 {
                let takes = takes as f32;
                self.hp -= takes;
                self.lost += takes;
                self.cost += takes * later(self.t);
                self.zone_hit(takes);
                self.foresight.hit(self.t, takes, FROM_ZONE, zone_id(name));
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn two_waves_from_one_ball_each_hit_once() {
        let mut shot = Attack::unknown(ATTACK_SHOT, 1);
        shot.b = [0.; 3];
        shot.state = 0;
        shot.r = 80.;
        shot.state_time = 79.;
        let mut v = vec![shot];
        let q = [1., 2.8, 0.];
        assert_eq!(waves_and_rain(&mut v, q, 1), (0, 0));
        assert_eq!(waves_and_rain(&mut v, q, 12), (0, 0));
        assert_eq!(waves_and_rain(&mut v, q, 1), (0, 1));
        assert_eq!(waves_and_rain(&mut v, q, 119), (0, 0));
        assert_eq!(waves_and_rain(&mut v, q, 1), (0, 1));
        assert!(v.is_empty());
    }

    #[test]
    fn rain_continues_in_sunny_and_a_wave_can_be_jumped() {
        let mut storm = Attack::unknown(ATTACK_RAIN_CLOUD, 0);
        storm.a = [0., 30., 0.];
        storm.b = [0.; 3];
        storm.state = 2;
        storm.state_time = 200.;
        let mut wave = Attack::unknown(ATTACK_SHOCKWAVE, 1);
        wave.position = [0.; 3];
        wave.r = 8.49;
        let mut v = vec![storm, wave];
        assert_eq!(waves_and_rain(&mut v, [8.5, 3., 0.], 20), (20, 0));
        assert_eq!(waves_and_rain(&mut v, [8.51, 3., 0.], 1), (0, 0));
        assert_eq!(waves_and_rain(&mut v, [0., 31., 0.], 320), (0, 0));
        assert!(v.is_empty());
    }
}
