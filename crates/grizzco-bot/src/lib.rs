//! A hand-written Salmon Run bot: it reads the game's state a present at a time and plays by the
//! controller alone, as a person does.
//!
//! The layers, each with nothing of the one above it:
//!
//! - [`world`]: a row of `state.bin` as the bot thinks of it: the player, tracked Salmonids with
//!   their velocities, eggs, attacks.
//! - [`danger`]: the forecast: zones with a centre, a radius and a time, and what chases the player; [`spawner`]: the
//!   lessers to come out, as the game's spawner lets them.
//! - [`tactics`]: what each thing asks for, as pure [`brain::Proposal`]s, the same whatever else is on.
//! - [`brain`]: the arbitration, by layers, of the feet, the gun and the hands apart; the winners' effects.
//! - [`decide`]: the program ahead: a tree of moves, each weighed by a run of it; [`judge`]: such
//!   a run, over [`rollout`]'s models of the player, the Salmonids and the ink; [`executor`] and [`hands`]: the program played.
//! - [`gun`]: where a shot and a bomb go, measured, and whether a target's HP fell;
//!   [`control`]: the camera law and the stick, into a [`control::Action`] line.
//! - [`nav`] over [`terrain`]: paths by walking, swimming and up walls, [`walls`] going up one,
//!   [`stands`] where a task can be done from; [`navtable`]: the game's own ways for what walks,
//!   where its data is loaded; [`paint`]: where our ink is, as far as the bot has seen.
//! - [`link`]: the emulator's rows and the replay port; [`job`]: jobs started, played and kept;
//!   [`serve`]: the same decisions for a program with a loop of its own.

#![recursion_limit = "256"]
// The gym, which comes next, is what uses the rest
#![allow(dead_code)]

extern crate alloc;

mod beam;
mod bosslaw;
pub mod brain;
mod control;
mod danger;
mod decide;
mod executor;
mod fishlaw;
mod geom;
mod goals;
pub mod gun;
mod hands;
pub mod job;
pub mod judge;
mod lidtop;
mod link;
mod nav;
pub mod navtable;
mod odds;
mod own_paint;
mod paint;
mod pillar;
mod planner;
pub mod pursuit;
mod recent;
mod rescue;
mod rhythm;
mod ring;
mod rollout;
pub mod schedule;
mod sequences;
pub mod serve;
mod shot;
mod spawner;
mod special;
mod stands;
mod swimway;
mod tactics;
mod team;
mod terrain;
pub mod threat;
mod wall_ink;
mod walls;
pub mod world;
