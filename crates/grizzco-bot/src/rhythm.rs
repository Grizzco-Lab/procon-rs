//! When each boss alive is due to be killed, by its window. The gun, where the feet leave it
//! free, goes to the boss first due among those whose shots count ([`boss_dues`]).

use crate::brain::Brain;
use crate::goals::Key;
use crate::world::{KIND_SNATCHER, KIND_STINGER, World, is_lesser};
use alloc::vec::Vec;

/// Lessers that come so close together are of one wave of them, frames
const SPAWN_WAVE_GAP: i32 = 300;

/// A wave's frames from GO
pub const WAVE_FRAMES: i32 = 6000;
/// A boss of the wave's last spawn wave is due so long after it comes, the wave's end at the most
pub const LAST_WINDOW: i32 = 718;
/// A Stinger is due by its beam, so long after it comes where that is sooner
pub const STINGER_BEAM: i32 = 498;
/// A Snatcher, which comes of eggs left lying and not by the schedule, is due so long after it
/// comes
pub const SNATCHER_WINDOW: i32 = 800;
/// A scheduled boss's arrival is the opportunity it came at: the latest at most so long before the
/// spawner's watch saw it come out alive; a Snatcher's, which no schedule sends, its being seen
/// less those 29 frames
pub const SNAP: i32 = 120;
pub const HP_LATE: i32 = 29;

/// The spawn waves of a wave's boss opportunities (frames from GO, in order): those within a short gap of the one
/// before are one, each by its first
pub fn spawn_waves(opps: &[i32]) -> Vec<i32> {
    let mut firsts = Vec::new();
    let mut last: Option<i32> = None;
    for &o in opps {
        if last.is_none_or(|l| o - l > SPAWN_WAVE_GAP) {
            firsts.push(o);
        }
        last = Some(o);
    }
    firsts
}

/// A boss's due, frames from GO, by its arrival and its kind: the next spawn wave's first
/// opportunity after the one it came in; in the last spawn wave (or with no schedule) its arrival
/// and [`LAST_WINDOW`], the wave's end at the most; a Stinger by its beam ([`STINGER_BEAM`]) where
/// that is sooner; a Snatcher [`SNATCHER_WINDOW`] after it comes
pub fn due_of(opps: &[i32], arrival: i32, kind: Option<u8>) -> i32 {
    if kind == Some(KIND_SNATCHER) {
        return arrival + SNATCHER_WINDOW;
    }
    let firsts = spawn_waves(opps);
    let at = firsts.iter().rposition(|f| *f <= arrival);
    let due = match at {
        Some(i) if i + 1 < firsts.len() => firsts[i + 1],
        _ => (arrival + LAST_WINDOW).min(WAVE_FRAMES),
    };
    if kind == Some(KIND_STINGER) {
        due.min(arrival + STINGER_BEAM)
    } else {
        due
    }
}

/// The dues of the bosses alive in `w`, frames from GO, in the world's order: each by when the brain first saw it alive
/// ([`Brain::came_at`]), taken back to the opportunity of the schedule it came at, else the latest opportunity by now ([`due_of`])
pub fn boss_dues(brain: &Brain, w: &World) -> Vec<(Key, i32)> {
    let wave = w.wave.max(0) as usize;
    let opps: Vec<i32> = brain
        .spawns
        .frames(wave)
        .iter()
        .map(|f| *f as i32)
        .collect();
    let since_go = (WAVE_FRAMES - w.timer).clamp(0, WAVE_FRAMES);
    let latest = opps
        .iter()
        .copied()
        .filter(|o| *o <= since_go)
        .max()
        .unwrap_or(since_go);
    w.foes
        .iter()
        .filter(|s| s.alive() && !is_lesser(s.raw.kind))
        .map(|s| {
            let arrival = match brain.came_at(s.key()) {
                Some(seen) if s.raw.kind == KIND_SNATCHER => seen - HP_LATE,
                Some(seen) => opps
                    .iter()
                    .copied()
                    .filter(|o| *o <= seen && seen - *o <= SNAP)
                    .max()
                    .unwrap_or(seen),
                None => latest,
            };
            (s.key(), due_of(&opps, arrival, Some(s.raw.kind)))
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A wave's bosses: when each came out and when it is due
    #[test]
    fn a_bosss_due_is_the_next_spawn_waves_first_or_its_window() {
        let opps = [146, 423, 864, 1362, 1541, 2525];
        assert_eq!(spawn_waves(&opps), vec![146, 864, 1362, 2525]);
        assert_eq!(due_of(&opps, 423, None), 864);
        assert_eq!(due_of(&opps, 864, Some(KIND_STINGER)), 1362);
        assert_eq!(due_of(&opps, 1362, Some(KIND_STINGER)), 1362 + STINGER_BEAM);
        assert_eq!(due_of(&opps, 2525, None), 2525 + LAST_WINDOW);
        assert_eq!(due_of(&opps, 5800, None), WAVE_FRAMES);
        assert_eq!(
            due_of(&opps, 1000, Some(KIND_SNATCHER)),
            1000 + SNATCHER_WINDOW
        );
        assert_eq!(due_of(&[], 500, None), 500 + LAST_WINDOW);
    }
}
