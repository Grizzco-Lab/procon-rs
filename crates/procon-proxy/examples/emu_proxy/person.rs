//! A person's real controller from a `procon-proxy`'s frame stream, and the
//! gyro's rest bias
//!
//! The controller is plugged into the Pi, not this machine, so its state
//! comes the way the lab gets it: [`procon_core::stream::receive_frames`],
//! which reconnects by itself when the link drops. A stream gone quiet for
//! [`STALE`] is a controller put down. A report wakes whoever waits for one
//! ([`Stream::wait_report`]), so it goes on as it arrives.
//!
//! A real gyro reads a small rate at rest (2 to 3 °/s on the one measured), which
//! a console subtracts by the controller's calibration and an emulator does
//! not, so an aim would drift by that much. [`GyroRest`] does it here.

use anyhow::{Result, ensure};
use core::time::Duration;
use procon_core::dump::{Dumper, Frame};
use procon_core::stream::{Address, LinkStats, receive_frames};
use std::sync::{Arc, Condvar, Mutex};
use std::thread;
use std::time::Instant;

/// The recorded Pro Controller's gyro at rest, raw `[x, y, z]`: what a line
/// from its recordings, or from a policy trained on them, reads when still
pub const GYRO_REST: [i16; 3] = [21, -28, 4];

/// How long since the last report before the controller counts as put down
const STALE: Duration = Duration::from_millis(250);

/// A full input report's id, as `procon_core::replay` reads it
const REPORT_FULL: u8 = 0x30;

/// Offsets in a report: buttons and sticks from here on
const STATE_AT: usize = 3;
/// And the three IMU samples, ending here
const STATE_END: usize = 49;
/// Offset of the first sample's gyro
const GYRO_AT: usize = 19;
/// Bytes from one IMU sample to the next
const SAMPLE_BYTES: usize = 12;

/// Reports of stillness before they count as the rest: a second at 125 a second
const STILL_REPORTS: u32 = 125;

/// Spread of a gyro axis still counting as lying still: raw units, 2.1 °/s
const STILL_SPREAD: i16 = 30;

/// Parse `X,Y,Z` raw axes
pub fn parse_axes(text: &str) -> Result<[i16; 3]> {
    let values: Vec<i16> = text
        .split(',')
        .map(str::parse)
        .collect::<Result<_, _>>()
        .map_err(|e| anyhow::anyhow!("{text:?}: {e}"))?;
    ensure!(values.len() == 3, "{text:?} is not X,Y,Z");
    Ok([values[0], values[1], values[2]])
}

/// A report of the controller in a person's hands
#[derive(Clone, Copy)]
pub struct Hands([u8; 64]);

impl Hands {
    /// Its buttons, sticks and IMU on a report
    pub fn copy_onto(&self, report: &mut [u8; 64]) {
        report[STATE_AT..STATE_END].copy_from_slice(&self.0[STATE_AT..STATE_END]);
    }

    /// Its gyro, the mean of a report's three samples
    pub fn gyro(&self) -> [i16; 3] {
        core::array::from_fn(|axis| {
            let sum: i32 = (0..3)
                .map(|sample| {
                    let at = GYRO_AT + sample * SAMPLE_BYTES + axis * 2;
                    i32::from(i16::from_le_bytes([self.0[at], self.0[at + 1]]))
                })
                .sum();
            (sum / 3) as i16
        })
    }
}

/// What the stream's thread leaves for the main loop
#[derive(Default)]
struct Report {
    /// The latest report and when it came
    latest: Option<(Instant, Hands)>,
    /// It came since it was last read
    fresh: bool,
}

/// The latest report of the stream, kept by its dumper
#[derive(Clone, Default)]
struct Latest(Arc<(Mutex<Report>, Condvar)>);

impl Dumper for Latest {
    fn dump(&mut self, frame: &Frame) -> Result<()> {
        // Subcommand replies and the like carry no IMU: only full reports
        if frame.report[0] == REPORT_FULL {
            let (report, arrived) = &*self.0;
            let mut report = report.lock().unwrap();
            report.latest = Some((Instant::now(), Hands(frame.report)));
            report.fresh = true;
            arrived.notify_one();
        }
        Ok(())
    }

    fn flush(&mut self) -> Result<()> {
        Ok(())
    }
}

/// A proxy's frame stream, followed on a thread of its own
pub struct Stream(Latest);

impl Stream {
    /// Keep a connection to the proxy at `address`, reconnecting when it drops
    pub fn follow(address: String) -> Self {
        let latest = Latest::default();
        let mut dumper = latest.clone();
        log::info!("A person's controller from the frame stream of {address}");
        let address = Address::new(address);
        thread::spawn(move || receive_frames(&address, &mut dumper, &LinkStats::default()));
        Self(latest)
    }

    /// The controller's state, unless the stream has gone quiet
    pub fn report(&self) -> Option<Hands> {
        let mut report = self.0.0.0.lock().unwrap();
        report.fresh = false;
        report
            .latest
            .filter(|(at, _)| at.elapsed() < STALE)
            .map(|(_, hands)| hands)
    }

    /// Wait up to `timeout` for a report [`Stream::report`] has not given yet;
    /// whether one came
    pub fn wait_report(&self, timeout: Duration) -> bool {
        let (report, arrived) = &*self.0.0;
        let report = report.lock().unwrap();
        let (report, _) = arrived
            .wait_timeout_while(report, timeout, |report| !report.fresh)
            .unwrap();
        report.fresh
    }
}

/// The gyro's rest: a value given, then what a real controller reads while it
/// lies still for a second
#[derive(Debug)]
pub struct GyroRest {
    rest: [i16; 3],
    /// Since when it has been still: readings, their sum, and the least and
    /// most of each axis
    count: u32,
    sum: [i64; 3],
    low: [i16; 3],
    high: [i16; 3],
}

impl GyroRest {
    pub fn new(rest: [i16; 3]) -> Self {
        Self {
            rest,
            count: 0,
            sum: [0; 3],
            low: [i16::MAX; 3],
            high: [i16::MIN; 3],
        }
    }

    pub fn rest(&self) -> [i16; 3] {
        self.rest
    }

    /// A raw reading less the rest
    pub fn without(&self, gyro: [i16; 3]) -> [i16; 3] {
        core::array::from_fn(|axis| gyro[axis].saturating_sub(self.rest[axis]))
    }

    /// A reading of the real controller: a second of them within
    /// [`STILL_SPREAD`] is its rest; any more movement starts the second again
    pub fn note(&mut self, gyro: [i16; 3]) {
        for (axis, value) in gyro.into_iter().enumerate() {
            self.low[axis] = self.low[axis].min(value);
            self.high[axis] = self.high[axis].max(value);
            self.sum[axis] += i64::from(value);
        }
        self.count += 1;
        let moved = (0..3).any(|axis| self.high[axis] - self.low[axis] > STILL_SPREAD);
        if moved {
            *self = Self::new(self.rest);
        } else if self.count >= STILL_REPORTS {
            let mean = core::array::from_fn(|axis| (self.sum[axis] / i64::from(self.count)) as i16);
            if mean != self.rest {
                log::debug!("Gyro rest {mean:?}");
            }
            *self = Self::new(mean);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use procon_core::dump::stamped;
    use procon_core::replay::Action;

    fn report(line: &str) -> [u8; 64] {
        let mut report = [0u8; 64];
        report[0] = REPORT_FULL;
        Action::parse(line).unwrap().apply(&mut report);
        report
    }

    #[test]
    fn the_axes_of_the_flag_parse() {
        assert_eq!(parse_axes("21,-28,4").unwrap(), [21, -28, 4]);
        assert!(parse_axes("21,-28").is_err());
        assert!(parse_axes("a,b,c").is_err());
    }

    #[test]
    fn a_report_reads_as_the_replay_module_reads_it() {
        let hands = Hands(report(
            r#"{"buttons": ["b"], "left_stick": [1000, 1847], "gyro": [300, -200, 5], "accel": [1, 2, 3]}"#,
        ));
        assert_eq!(hands.gyro(), [300, -200, 5]);
        let mut onto = [0u8; 64];
        onto[0] = REPORT_FULL;
        onto[1] = 77;
        hands.copy_onto(&mut onto);
        // Its own header, the person's state
        assert_eq!(onto[1], 77);
        let action = Action::from_report(&onto).unwrap();
        assert_eq!(action.buttons.as_deref(), Some(&["b".to_string()][..]));
        assert_eq!(action.left_stick, Some([1000, 1847]));
        assert_eq!(action.gyro, Some([300, -200, 5]));
        assert_eq!(action.accel, Some([1, 2, 3]));
    }

    #[test]
    fn only_full_reports_count_and_they_go_stale() {
        let mut latest = Latest::default();
        let mut reply = [0u8; 64];
        reply[0] = 0x21;
        latest.dump(&stamped(1, &reply)).unwrap();
        assert!(latest.0.0.lock().unwrap().latest.is_none());
        latest
            .dump(&stamped(2, &report(r#"{"buttons": ["a"]}"#)))
            .unwrap();
        let stream = Stream(latest);
        assert!(stream.report().is_some());
        // A report older than the limit
        let old = Instant::now().checked_sub(STALE * 2).unwrap();
        stream.0.0.0.lock().unwrap().latest.as_mut().unwrap().0 = old;
        assert!(stream.report().is_none());
    }

    #[test]
    fn a_report_wakes_the_wait_at_once() {
        let mut latest = Latest::default();
        let stream = Stream(latest.clone());
        // Nothing came: the wait lasts its time
        assert!(!stream.wait_report(Duration::from_millis(5)));
        let long = Duration::from_secs(30);
        let started = Instant::now();
        let dumper = thread::spawn(move || {
            thread::sleep(Duration::from_millis(20));
            latest
                .dump(&stamped(1, &report(r#"{"buttons": ["a"]}"#)))
                .unwrap();
            latest
        });
        assert!(stream.wait_report(long));
        assert!(started.elapsed() < long / 2);
        let mut latest = dumper.join().unwrap();
        // Until it is read it stays fresh, even if it came before the wait
        assert!(stream.wait_report(Duration::ZERO));
        assert!(stream.report().is_some());
        assert!(!stream.wait_report(Duration::ZERO));
        // And a reply wakes nobody
        let mut reply = [0u8; 64];
        reply[0] = 0x21;
        latest.dump(&stamped(2, &reply)).unwrap();
        assert!(!stream.wait_report(Duration::ZERO));
    }

    #[test]
    fn a_second_of_stillness_sets_the_rest() {
        let mut rest = GyroRest::new(GYRO_REST);
        assert_eq!(rest.without([21, -28, 4]), [0, 0, 0]);
        // Turning: the rest stays
        for tick in 0..300 {
            rest.note([500 + tick, 0, 0]);
        }
        assert_eq!(rest.rest(), GYRO_REST);
        // Still, with its noise, for not quite a second, then a turn
        for tick in 0..(STILL_REPORTS as i16 - 2) {
            rest.note([19 + tick % 5, -6, 4]);
        }
        rest.note([400, 0, 0]);
        assert_eq!(rest.rest(), GYRO_REST);
        // A whole second
        for tick in 0..STILL_REPORTS as i16 {
            rest.note([19 + tick % 5, -6, 4]);
        }
        assert_eq!(rest.rest(), [21, -6, 4]);
        assert_eq!(rest.without([21, -6, 4]), [0, 0, 0]);
    }

    #[test]
    fn subtraction_stays_in_range() {
        let rest = GyroRest::new([100, -100, 0]);
        assert_eq!(
            rest.without([i16::MIN, i16::MAX, 5]),
            [i16::MIN, i16::MAX, 5]
        );
    }
}
