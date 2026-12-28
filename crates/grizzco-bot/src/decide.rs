//! What is best to do: a tree of moves grown and run by the judge ([`tree`]).

use crate::danger::Forecast;
use crate::world::World;

pub(crate) mod tree;

/// How far a run goes at the most, frames
pub const HORIZON: i32 = 720;

/// The forecast as a run has it: the Steelhead's bombs in the air land where their flight takes them ([`Forecast::bombs_by_flight`])
pub(crate) fn planner_forecast(fc: &Forecast, w: &World) -> Forecast {
    let mut flown = fc.clone();
    flown.bombs_by_flight(w);
    flown
}
