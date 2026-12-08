//! What a job is likely to come to, in the three numbers the overlay shows: the chance of dying in the next 4 seconds, the
//! eggs it will end on, and the chance it finishes. The first is fitted against what happened; the others are rough, and the
//! flag stays down until they are: with no clear at hazard 100 in the data, its clear reads near nothing there.

use crate::rollout::Risk;
use crate::world::World;

/// Salmonids this near the feet count as near, for the odds
pub const NEAR: f32 = 8.0;
/// A job's waves and a wave's frames (R)
const WAVES: f32 = 3.0;
const WAVE_FRAMES: f32 = 6000.0;
/// What a job lives, and eggs an alive second brings beyond what the plan sees, by the wave 1 quota that tells the level:
/// F on hazard 100's b101 and b105 (32 s, 0.2 eggs) and the lowest's b98 and b99 (about 100 s of a first wave, 4 to 6 eggs)
const LIFE_S_LOW: f32 = 150.0;
const LIFE_S_HIGH: f32 = 30.0;
const EGGS_A_SECOND_LOW: f32 = 0.05;
const EGGS_A_SECOND_HIGH: f32 = 0.01;
/// The quota from which a job counts as the high level
const HIGH_QUOTA: i32 = 3;

/// The three numbers
#[derive(Clone, Copy, Debug, Default)]
pub struct Odds {
    /// The chance of dying in the next 240 frames
    pub death_4s: Option<f32>,
    /// The eggs it will end on, expected
    pub eggs_total: Option<f32>,
    /// The chance of finishing the job
    pub clear: Option<f32>,
    /// Whether these have been fitted against what happened
    pub calibrated: bool,
}

impl Odds {
    /// From what the look ahead made of the move taken and what the plan banks in its time
    pub fn of(w: &World, risk: Risk, plan_eggs: f32) -> Self {
        let high = i32::from(w.quota) >= HIGH_QUOTA + i32::from(w.wave);
        let life = if high { LIFE_S_HIGH } else { LIFE_S_LOW };
        let left_s = ((WAVES - 1.0 - f32::from(w.wave)).max(0.0) * WAVE_FRAMES
            + w.timer.max(0) as f32)
            / 60.0;
        let seen_s = (w.timer.max(0) as f32 / 60.0).min(60.0);
        let alive_over = |s: f32| (-s / life).exp();
        let rate = if high {
            EGGS_A_SECOND_HIGH
        } else {
            EGGS_A_SECOND_LOW
        };
        let banked = w.team_banked_job.max(0) as f32;
        // Past the plan's time, at the rate there has been, for as long as it is likely to be there; the plan's own eggs
        // are weighed by that already
        let beyond = rate * life * (alive_over(seen_s) - alive_over(left_s)).max(0.0);
        let eggs_total = banked + plan_eggs.max(0.0) + beyond;
        let clear = alive_over(left_s);
        Self {
            death_4s: Some(death_4s(w, risk, high)),
            eggs_total: Some(eggs_total),
            clear: Some(clear),
            calibrated: false,
        }
    }
}

/// The weights of the chance of dying in the next 240 frames: bias, HP share the best plan loses, Salmonids near over ten,
/// HP over a thousand, whether a look ahead ran, the tank. F: logistic fits on replays of the kept jobs (b95 to b108), held
/// out by job. Hazard 100: 52 jobs, log loss 0.405 against 0.462 from the base rate of 0.171, its top buckets too high (0.53
/// said for 0.39, 0.80 for 0.60). The lowest: 37 jobs, 0.070 against 0.107 from 0.034
const DEATH_HIGH: [f32; 6] = [0.12, 2.87, 2.31, -1.68, -0.75, -0.95];
const DEATH_LOW: [f32; 6] = [0.63, 2.46, 3.4, -4.19, -0.32, -0.72];

/// The chance of dying in the next 240 frames
fn death_4s(w: &World, risk: Risk, high: bool) -> f32 {
    let p = w.pos();
    let near = w
        .foes
        .iter()
        .filter(|s| s.alive() && crate::geom::flat(s.pos, p) < NEAR)
        .count()
        .min(10) as f32;
    let hp = w.me.hp.max(1) as f32;
    let looked = if risk.looked { 1.0 } else { 0.0 };
    let x = [
        1.0,
        (risk.lost / hp).min(1.0),
        near / 10.0,
        hp / 1000.0,
        looked,
        w.me.ink,
    ];
    let weights = if high { DEATH_HIGH } else { DEATH_LOW };
    let z: f32 = x.iter().zip(weights.iter()).map(|(a, b)| a * b).sum();
    1.0 / (1.0 + (-z).exp())
}
