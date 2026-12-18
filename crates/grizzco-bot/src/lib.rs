//! A hand-written Salmon Run bot: it reads the game's state a present at a time and plays by the
//! controller alone, as a person does.
//!
//! The layers, each with nothing of the one above it:
//!
//! - [`world`]: a row of `state.bin` as the bot thinks of it: the player, tracked Salmonids with
//!   their velocities, eggs, attacks.
//! - [`danger`]: the forecast: zones with a centre, a radius and a time, and what chases the player.
//! - [`tactics`]: what each thing asks for, as pure [`brain::Proposal`]s, the same whatever else is on.
//! - [`brain`]: the arbitration, by layers, of the feet, the gun and the hands apart; the winners' effects.
//! - [`gun`]: where a shot and a bomb go, measured, and whether a target's HP fell;
//!   [`control`]: the camera law and the stick, into a [`control::Action`] line.
//! - [`nav`] over [`terrain`]: paths by walking, swimming and up walls, [`walls`] going up one, [`stands`] where
//!   a task can be done from; [`navtable`]: the game's own ways for what walks, where its data is loaded;
//!   [`paint`]: where our ink is, as far as the bot has seen.
//! - [`link`]: the emulator's rows and the replay port; [`job`]: jobs started, played, kept and
//!   judged; [`serve`]: the same decisions for a program with a loop of its own.

#![recursion_limit = "256"]

extern crate alloc;

mod agenda;
pub mod brain;
pub mod control;
pub mod danger;
pub mod geom;
pub mod gun;
pub mod job;
pub mod link;
pub mod nav;
pub mod navtable;
pub mod odds;
pub mod paint;
pub mod rescue;
pub mod rollout;
pub mod schedule;
pub mod serve;
pub mod stands;
pub mod tactics;
pub mod terrain;
pub mod walls;
pub mod world;
