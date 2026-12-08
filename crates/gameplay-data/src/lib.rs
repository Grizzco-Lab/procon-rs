//! Recorded gameplay: the session format written by Grizzco Lab and the
//! per-frame alignment of controller input to video.
//!
//! One definition shared by the recorder (Rust) and the training code
//! (Python, through the `python` feature), so the two never read
//! a session differently.
//!
//! A session folder holds `session.json` ([`session`]), `controller.bin`
//! ([`frame`], [`controller`]) and one video file per segment. [`align`]
//! turns the controller log into actions per video frame, [`labels`] writes
//! and reads them as JSON lines, [`calibration`] holds each session's
//! measured video delay and [`turn`] applies AgentZero's camera turn fits to
//! the actions. On a software console it also holds `state.bin` ([`state`]),
//! what the game's memory held at each frame, and
//! each video file a `.frames.bin`, which frame each of its frames shows; the
//! game's own tables that its numbers index are a local file ([`tables`]).

extern crate alloc;

pub mod align;
pub mod calibration;
pub mod controller;
pub mod frame;
pub mod labels;
pub mod session;
pub mod state;
pub mod tables;
pub mod turn;

#[cfg(feature = "python")]
mod python;
