//! What the console's commands to the controller say about the console
//!
//! The USB port does not tell whether a Switch 2 sleeps: in its dock it may
//! let the port go or keep it configured. Its commands do. Setting a
//! controller up ends with `0x80 04` (stay on USB); falling asleep it lets the
//! controller go with `0x80 05` and sends no `0x80 04` after it, while a setup
//! begins with an `0x80 05` too, a second before its `0x80 04`.
//!
//! The player lights (subcommand `0x30`) tell a controller's number, and that
//! a game which takes one player already has one: they show number two, and go
//! out again.

use core::time::Duration;
use std::sync::{Arc, Mutex};
use std::time::Instant;

/// Longer than a setup takes from its `0x80 05` to its `0x80 04`
pub const SETUP: Duration = Duration::from_secs(2);
/// Lights that go out sooner than this were a refusal
const REFUSAL: Duration = Duration::from_secs(3);
/// The lights of the players one to eight
const LIGHTS: [u8; 8] = [0x1, 0x3, 0x7, 0xF, 0x9, 0x5, 0xD, 0x6];

/// What is known of the console's hold on the controller; clones share it
#[derive(Clone, Default)]
pub struct Link(Arc<Mutex<State>>);

#[derive(Default)]
struct State {
    /// The console's last word was to let the controller go, then
    let_go: Option<Instant>,
    /// When it last set the controller up
    set_up: Option<Instant>,
    /// The player's number the lights show, and since when
    player: Option<(usize, Instant)>,
}

impl Link {
    /// Take note of an output report from the console; returns what a person
    /// should know of it
    pub fn heard(&self, report: &[u8], now: Instant) -> Option<String> {
        let mut state = self.0.lock().unwrap();
        match report {
            [0x80, 0x04, ..] => {
                state.let_go = None;
                state.set_up = Some(now);
                state.player = None;
            }
            [0x80, 0x05, ..] => {
                state.let_go = Some(now);
                state.player = None;
            }
            [0x01, _, _, _, _, _, _, _, _, _, 0x30, lights, ..] => {
                let number = LIGHTS.iter().position(|on| *on == lights & 0xF);
                let before = state.player;
                if number.map(|n| n + 1) != before.map(|(n, _)| n) {
                    state.player = number.map(|n| (n + 1, now));
                }
                if let (0, Some((number @ 2.., since))) = (*lights, before)
                    && now - since < REFUSAL
                {
                    return Some(format!(
                        "The Switch made this controller number {number} and dropped it again: \
                         another is number one, and this game may take only one"
                    ));
                }
            }
            _ => {}
        }
        None
    }

    /// How long ago the console let the controller go, if it has not set it up since
    pub fn let_go(&self, now: Instant) -> Option<Duration> {
        self.0.lock().unwrap().let_go.map(|at| now - at)
    }

    /// The console let the controller go and did not come back: it sleeps
    pub fn asleep(&self, now: Instant) -> bool {
        self.let_go(now).is_some_and(|since| since >= SETUP)
    }

    /// Whether the console has set the controller up after `then`, as it does
    /// when it wakes
    pub fn set_up_since(&self, then: Instant) -> bool {
        self.0.lock().unwrap().set_up.is_some_and(|at| at > then)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn lights(on: u8) -> [u8; 12] {
        [1, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0x30, on]
    }

    #[test]
    fn a_setup_is_no_sleep() {
        let (link, start) = (Link::default(), Instant::now());
        let at = |ms| start + Duration::from_millis(ms);
        // Nothing heard yet: nothing known
        assert!(!link.asleep(at(60_000)));
        for (ms, command) in [(0, 5), (10, 1), (20, 2), (900, 4)] {
            link.heard(&[0x80, command], at(ms));
        }
        assert!(!link.asleep(at(60_000)));
        assert!(link.set_up_since(at(500)));
        assert!(!link.set_up_since(at(900)));
        // It falls asleep, seen once a setup would be over
        link.heard(&[0x80, 5], at(60_000));
        link.heard(&[0x80, 3], at(60_010));
        assert!(!link.asleep(at(61_000)));
        assert!(link.asleep(at(62_000)));
        link.heard(&[0x80, 5], at(300_000));
        link.heard(&[0x80, 4], at(300_800));
        assert!(!link.asleep(at(400_000)));
    }

    #[test]
    fn a_refused_second_player_is_told() {
        let (link, start) = (Link::default(), Instant::now());
        let at = |ms| start + Duration::from_millis(ms);
        // Number two, told twice, then out within a second
        assert_eq!(link.heard(&lights(0x03), at(0)), None);
        assert_eq!(link.heard(&lights(0x03), at(500)), None);
        let told = link.heard(&lights(0x00), at(900)).unwrap();
        assert!(told.contains("number 2"), "{told}");
        // Not a player who leaves later, not number one, not across a setup
        link.heard(&lights(0x03), at(2_000));
        assert_eq!(link.heard(&lights(0x00), at(60_000)), None);
        link.heard(&lights(0x01), at(61_000));
        assert_eq!(link.heard(&lights(0x00), at(61_100)), None);
        link.heard(&lights(0x03), at(62_000));
        link.heard(&[0x80, 5], at(62_100));
        assert_eq!(link.heard(&lights(0x00), at(62_200)), None);
    }
}
