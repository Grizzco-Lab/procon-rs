//! Walkers' ways to the feet against what they then walk, over kept jobs: the game's own ways ([`navtable`]) and the grid's
//! ([`stands::grid_way`]) beside a straight line.
//!
//! `cargo run --release -p grizzco-bot --example walker_ways -- <nav file> <grid> <job folder>...`
//!
//! Two truths. The way's length: a walker going for a player who then stays within [`STILL`] of where they were, until it gets to
//! there ([`ARRIVED`]), has walked a length, summed from its places row by row; each way's prediction from the first row is set
//! against that, by situation, the walker off the feet's level ([`OFF_LEVEL`]) and the feet near the basket ([`BASKET_NEAR`]) apart.
//! The heading: a walker moving (state 4) over the next ten or so presents, against the bearing of each way's first point a unit or
//! more off, as Codex measured the tables' prefixes (11-07). The rows and the files are derived from the game and stay outside the
//! repository.

use gameplay_data::state::{Row, read_rows};
use grizzco_bot::geom::{dist, flat};
use grizzco_bot::navtable::{self, NavTable, Rules};
use grizzco_bot::stands::grid_way;
use std::collections::HashMap;
use std::time::Instant;

/// The player stays within this of where they were, flat, and 1 in height, for the length to count
const STILL: f32 = 4.0;
/// The walker got there within this, flat, and [`ARRIVED_HIGH`] in height
const ARRIVED: f32 = 2.0;
const ARRIVED_HIGH: f32 = 1.5;
/// Off the feet's level by more than this (the bot's own 2.5, `WALK_OFF_LEVEL`)
const OFF_LEVEL: f32 = 2.5;
/// The feet within this of the basket, flat
const BASKET_NEAR: f32 = 20.0;
/// Rows between the samples of one walker, and the frames looked ahead for it to get there
const EVERY: usize = 15;
const LOOK_FRAMES: u64 = 900;

#[derive(Default)]
struct Errors {
    /// (predicted less walked) per way: table, grid, straight; None where the way gave none
    rows: Vec<[Option<f32>; 3]>,
    walked: Vec<f32>,
    /// Frames until it got there, and the chase model's speed of its kind, units a frame
    frames: Vec<(f32, f32)>,
}

/// The chase model's speeds, units a frame, as `danger.rs` has them (F there): Chum, Cohock, Smallfry, Scrapper
fn speed_of(kind: u8) -> f32 {
    match kind {
        0 => 0.077,
        1 => 0.059,
        2 => 0.097,
        6 => 0.125,
        _ => f32::NAN,
    }
}

fn median(mut v: Vec<f32>) -> f32 {
    if v.is_empty() {
        return f32::NAN;
    }
    v.sort_by(f32::total_cmp);
    v[v.len() / 2]
}

fn pct(mut v: Vec<f32>, p: f32) -> f32 {
    if v.is_empty() {
        return f32::NAN;
    }
    v.sort_by(f32::total_cmp);
    v[((v.len() - 1) as f32 * p) as usize]
}

fn angle(a: [f32; 2], b: [f32; 2]) -> f32 {
    let (la, lb) = (a[0].hypot(a[1]), b[0].hypot(b[1]));
    ((a[0] * b[0] + a[1] * b[1]) / (la * lb))
        .clamp(-1.0, 1.0)
        .acos()
        .to_degrees()
}

fn player_at(row: &Row, slot: i8) -> Option<[f32; 3]> {
    let p = row
        .players
        .as_ref()?
        .iter()
        .find(|p| i16::from(p.slot) == i16::from(slot))?;
    (p.hp > 0 && p.position.iter().all(|v| v.is_finite())).then_some(p.position)
}

fn main() -> anyhow::Result<()> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let [nav_file, grid_file, jobs @ ..] = args.as_slice() else {
        anyhow::bail!("walker_ways <nav file> <grid> <job folder>...");
    };
    let table = NavTable::parse(&std::fs::read(nav_file)?)?;
    let mut by: HashMap<String, Errors> = HashMap::new();
    // Heading errors, degrees: direct, the game's way; and the same where they disagree by 20 or more
    let mut heading: HashMap<String, Vec<[f32; 2]>> = HashMap::new();
    let (mut t_table, mut t_grid) = (Vec::new(), Vec::new());
    let mut nav: Option<(u8, grizzco_bot::nav::Nav)> = None;
    let mut missing: HashMap<String, usize> = HashMap::new();
    for job in jobs {
        let Ok((_, rows)) = read_rows(format!("{job}/state.bin").as_ref()) else {
            continue;
        };
        if rows.first().is_none_or(|r| {
            gameplay_data::state::stages().get(usize::from(r.stage)) != Some(&table.stage.as_str())
        }) {
            continue;
        }
        // Each walker's rows: (record, activation) to row indices and its entity's index
        let mut tracks: HashMap<(u16, u16), Vec<(usize, usize)>> = HashMap::new();
        for (i, row) in rows.iter().enumerate() {
            if row.wave < 0 || row.timer_frames <= 0 {
                continue;
            }
            for (k, s) in row.salmonids.iter().flatten().enumerate() {
                tracks
                    .entry((s.record, s.activation))
                    .or_default()
                    .push((i, k));
            }
        }
        for track in tracks.values() {
            for start in (0..track.len()).step_by(EVERY) {
                let (i, k) = track[start];
                let row = &rows[i];
                let s = row.salmonids.as_ref().unwrap()[k];
                if s.target < 0 || !s.position.iter().all(|v| v.is_finite()) {
                    continue;
                }
                let Some(goal) = player_at(row, s.target) else {
                    continue;
                };
                let tide = row.tide;
                let basket = gameplay_data::state::basket_at(row.stage, tide);
                let near_basket = basket.is_some_and(|b| flat(b, goal) < BASKET_NEAR);
                let off = (s.position[1] - goal[1]).abs() > OFF_LEVEL;
                let lesser = navtable::uses_table(s.kind);
                // Measured for every kind, those that do not walk the mesh by the search alone
                let mut rules = Rules::of(s.kind).unwrap_or(Rules {
                    table: false,
                    flooded: true,
                    links: true,
                    probe: true,
                });
                // `WAYS_WITHOUT=table,flooded,links` measures the rules one by one
                for off in std::env::var("WAYS_WITHOUT").unwrap_or_default().split(',') {
                    match off {
                        "table" => rules.table = false,
                        "flooded" => rules.flooded = false,
                        "links" => rules.links = false,
                        "probe" => rules.probe = false,
                        _ => {}
                    }
                }
                let name = if lesser {
                    "lesser"
                } else {
                    gameplay_data::state::salmonid_kinds()
                        .get(usize::from(s.kind))
                        .copied()
                        .unwrap_or("?")
                };
                // The heading over the next ten or so presents
                if s.behaviour_state == 4 && start + 10 < track.len() {
                    let (j, q) = track[start + 10];
                    let later = rows[j].salmonids.as_ref().unwrap()[q];
                    let elapsed = rows[j].f.saturating_sub(row.f);
                    let moved = [
                        later.position[0] - s.position[0],
                        later.position[2] - s.position[2],
                    ];
                    let direct = [goal[0] - s.position[0], goal[2] - s.position[2]];
                    let goal_later = player_at(&rows[j], s.target);
                    if (7..=14).contains(&elapsed)
                        && later.target == s.target
                        && goal_later.is_some_and(|g| flat(g, goal) < 1.5)
                        && (0.25..1.75).contains(&moved[0].hypot(moved[1]))
                        && direct[0].hypot(direct[1]) > 3.0
                        && let Some(way) = table.way(s.position, goal, tide, rules)
                        && let Some(p) = way.points.iter().find(|p| flat(**p, s.position) >= 1.0)
                    {
                        let ours = [p[0] - s.position[0], p[2] - s.position[2]];
                        let key = format!(
                            "{} {}",
                            if lesser {
                                "lesser"
                            } else {
                                gameplay_data::state::salmonid_kinds()
                                    .get(usize::from(s.kind))
                                    .copied()
                                    .unwrap_or("?")
                            },
                            if flat(s.position, goal) > navtable::NEAR_GOAL {
                                "far"
                            } else {
                                "near"
                            }
                        );
                        let e = [angle(moved, direct), angle(moved, ours)];
                        heading.entry(key.clone()).or_default().push(e);
                        if angle(direct, ours) >= 20.0 {
                            heading
                                .entry(format!("{key}, disagreeing"))
                                .or_default()
                                .push(e);
                        }
                    }
                }
                // The length walked until it got to where the feet were, they staying there
                let mut walked = 0.0;
                let mut last = s.position;
                let mut arrived = false;
                let mut frames = 0.0;
                for &(j, q) in &track[start + 1..] {
                    let r = &rows[j];
                    if r.f > row.f + LOOK_FRAMES {
                        break;
                    }
                    let e = r.salmonids.as_ref().unwrap()[q];
                    let Some(g) = player_at(r, s.target) else {
                        break;
                    };
                    if e.target != s.target
                        || flat(g, goal) > STILL
                        || (g[1] - goal[1]).abs() > 1.0
                        || !e.position.iter().all(|v| v.is_finite())
                    {
                        break;
                    }
                    walked += dist(last, e.position);
                    last = e.position;
                    if flat(e.position, goal) < ARRIVED
                        && (e.position[1] - goal[1]).abs() < ARRIVED_HIGH
                    {
                        arrived = true;
                        frames = (r.f - row.f) as f32;
                        break;
                    }
                }
                if !arrived || walked < 3.0 {
                    continue;
                }
                // Each way goes to the feet's place itself: the last of it, from where the walker counted as there, straight
                walked += dist(last, goal);
                if nav.as_ref().is_none_or(|n| n.0 != tide) {
                    nav = Some((
                        tide,
                        grizzco_bot::job::navigator(
                            Some(grid_file.as_ref()),
                            grizzco_bot::job::water_line(tide),
                        )?
                        .unwrap(),
                    ));
                }
                let t0 = Instant::now();
                let ours = table.way(s.position, goal, tide, rules).map(|w| w.length);
                t_table.push(t0.elapsed().as_secs_f32() * 1e6);
                let t0 = Instant::now();
                let grid = grid_way(&mut nav.as_mut().unwrap().1, s.position, goal);
                t_grid.push(t0.elapsed().as_secs_f32() * 1e6);
                let straight = dist(s.position, goal);
                let key = format!(
                    "{}, {}, {}",
                    if !off {
                        "on level"
                    } else if s.position[1] < goal[1] {
                        "walker below"
                    } else {
                        "walker above"
                    },
                    if near_basket {
                        "by the basket"
                    } else {
                        "elsewhere"
                    },
                    name
                );
                if std::env::var("WAYS_SHOW").is_ok()
                    && off
                    && near_basket
                    && lesser
                    && ours.is_some_and(|v| (v - walked).abs() > 5.0)
                {
                    let w = table.way(s.position, goal, tide, rules).unwrap();
                    println!(
                        "show {job} f {} tide {tide} from {:?} to {:?} walked {walked:.1} in {frames} game {:.1} lookups {} searched {} straight {straight:.1} points {:?}",
                        row.f,
                        s.position,
                        goal,
                        w.length,
                        w.lookups,
                        w.searched,
                        w.points
                            .iter()
                            .map(|p| p.map(|v| (v * 10.0).round() / 10.0))
                            .collect::<Vec<_>>()
                    );
                }
                if ours.is_none() {
                    let why = match (table.face_at(s.position), table.face_at(goal)) {
                        (None, None) => "both ends off the mesh",
                        (None, _) => "the walker off the mesh",
                        (_, None) => "the feet off the mesh",
                        _ => "no way found",
                    };
                    *missing.entry(format!("{name}: {why}")).or_insert(0usize) += 1;
                }
                let e = by.entry(key).or_default();
                e.rows.push([
                    ours.map(|v| v - walked),
                    grid.map(|v| v - walked),
                    Some(straight - walked),
                ]);
                e.walked.push(walked);
                e.frames.push((frames, speed_of(s.kind)));
            }
        }
    }
    println!(
        "Length to where the feet were, predicted less walked (units): median |error|, 90th |error|, median error, share within 20%, share with a way;\n  then frames to get there: walked, and predicted (length over the chase model's speed) less walked, median"
    );
    let mut keys: Vec<_> = by.keys().cloned().collect();
    keys.sort();
    for key in keys {
        let e = &by[&key];
        print!(
            "{key}: n {}, walked median {:.1}",
            e.rows.len(),
            median(e.walked.clone())
        );
        for (w, name) in ["game", "grid", "straight"].iter().enumerate() {
            let errs: Vec<(f32, f32)> = e
                .rows
                .iter()
                .zip(&e.walked)
                .filter_map(|(r, walked)| r[w].map(|v| (v, *walked)))
                .collect();
            let within = errs
                .iter()
                .filter(|(v, walked)| v.abs() <= 0.2 * walked)
                .count();
            print!(
                " | {name} {:.2} {:.2} {:+.2} {:.0}% {:.0}%",
                median(errs.iter().map(|v| v.0.abs()).collect()),
                pct(errs.iter().map(|v| v.0.abs()).collect(), 0.9),
                median(errs.iter().map(|v| v.0).collect()),
                100.0 * within as f32 / errs.len().max(1) as f32,
                100.0 * errs.len() as f32 / e.rows.len().max(1) as f32
            );
        }
        println!();
        if e.frames.iter().any(|f| f.1.is_finite()) {
            print!(
                "  frames: walked {:.0}",
                median(
                    e.frames
                        .iter()
                        .filter(|f| f.1.is_finite())
                        .map(|f| f.0)
                        .collect()
                )
            );
            for (w, name) in ["game", "grid", "straight"].iter().enumerate() {
                let errs: Vec<f32> = e
                    .rows
                    .iter()
                    .zip(&e.walked)
                    .zip(&e.frames)
                    .filter(|(_, f)| f.1.is_finite())
                    .filter_map(|((r, walked), f)| r[w].map(|v| (walked + v) / f.1 - f.0))
                    .collect();
                print!(" | {name} {:+.0}", median(errs));
            }
            println!();
        }
    }
    let mut why: Vec<_> = missing.into_iter().collect();
    why.sort();
    println!("No game's way: {why:?}");
    println!("Heading over ten presents, median error in degrees: direct, the game's way");
    let mut keys: Vec<_> = heading.keys().cloned().collect();
    keys.sort();
    for key in keys {
        let h = &heading[&key];
        println!(
            "{key}: n {}, direct {:.1}, game {:.1}",
            h.len(),
            median(h.iter().map(|e| e[0]).collect()),
            median(h.iter().map(|e| e[1]).collect())
        );
    }
    println!(
        "Cost of one way, us: game p50 {:.1} p99 {:.1} max {:.1}; grid p50 {:.1} p99 {:.1} max {:.1}",
        pct(t_table.clone(), 0.5),
        pct(t_table.clone(), 0.99),
        pct(t_table, 1.0),
        pct(t_grid.clone(), 0.5),
        pct(t_grid.clone(), 0.99),
        pct(t_grid, 1.0)
    );
    Ok(())
}
