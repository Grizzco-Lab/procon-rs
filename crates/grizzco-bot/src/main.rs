//! `grizzco-bot play`: jobs with a seed and a weapon, each kept in a folder of its own.
//! `grizzco-bot replay`: a kept job's rows through the decisions, open loop, to read what it would
//! do. `grizzco-bot serve`: rows on stdin, a line for each on stdout, for a program that plays by
//! its answers.
//!
//! What it reads that comes from the game is never in the repository: the game's tables, each weapon's
//! numbers (`weapons.json`), the stages' grids (`terrain/<stage>.grid`) and meshes (`navtable/<stage>.nav`),
//! where Salmonids come out (`spawn-points.json`) and how many by hazard (`spawn-table.json`) are in the
//! local data folder, `$GRIZZCO_DATA` (by default `~/.local/share/grizzco-lab`,
//! `gameplay_data::tables::data_dir`). The
//! software console's sockets, `mem.sock` and `frames-agent.sock`, are in `$GRIZZCO_CONSOLE_DIR` unless
//! `--mem` and `--frames` name them. Both variables may be set in the env file the lab's `scripts/run.sh`
//! loads ([`load_env_file`]).

use anyhow::{Context, Result, bail};
use gameplay_data::state::read_rows;
use grizzco_bot::brain::Brain;
use grizzco_bot::job::{self, Setup};
use grizzco_bot::schedule::Spawns;
use grizzco_bot::serve;
use grizzco_bot::world::{Tracker, is_down};
use std::collections::HashMap;
use std::path::{Path, PathBuf};

/// The variable naming the folder of the software console's sockets
const CONSOLE_DIR_VAR: &str = "GRIZZCO_CONSOLE_DIR";

/// The env file the lab's `scripts/run.sh` loads (`$PROCON_ENV`, else `~/.config/procon/env`, else `.env`
/// here): its `GRIZZCO_*` variables, where things are, are set when the shell has not set them, and
/// nothing else of it is read. At the start of `main`, before any other thread runs.
fn load_env_file() {
    let home = PathBuf::from(std::env::var_os("HOME").unwrap_or_default());
    let path = match std::env::var_os("PROCON_ENV").filter(|p| !p.is_empty()) {
        Some(p) => PathBuf::from(p),
        None => [home.join(".config/procon/env"), PathBuf::from(".env")]
            .into_iter()
            .find(|p| p.is_file())
            .unwrap_or_default(),
    };
    let Ok(text) = std::fs::read_to_string(&path) else {
        return;
    };
    for line in text.lines() {
        let line = line.trim_end_matches('\r');
        let line = line.strip_prefix("export ").unwrap_or(line);
        let Some((key, value)) = line.split_once('=') else {
            continue;
        };
        if !key.starts_with("GRIZZCO_") || std::env::var_os(key).is_some() {
            continue;
        }
        let value = match value.as_bytes() {
            [q, .., r] if q == r && (*q == b'"' || *q == b'\'') => &value[1..value.len() - 1],
            _ => value,
        };
        // SAFETY: called first thing in `main`, before any other thread exists
        unsafe { std::env::set_var(key, value) };
    }
}

/// `--name value` pairs, plain arguments apart
fn arguments() -> (Vec<String>, HashMap<String, String>) {
    parse_arguments(std::env::args().skip(1))
}

/// The plain words and the `--name value` pairs; a `--name` with another `--name` or nothing after it is a flag, its
/// value empty
fn parse_arguments(args: impl Iterator<Item = String>) -> (Vec<String>, HashMap<String, String>) {
    let (mut plain, mut named) = (Vec::new(), HashMap::new());
    let mut it = args.peekable();
    while let Some(a) = it.next() {
        if let Some(name) = a.strip_prefix("--") {
            let value = match it.peek() {
                Some(next) if !next.starts_with("--") => it.next().unwrap_or_default(),
                _ => String::new(),
            };
            named.insert(name.to_string(), value);
        } else {
            plain.push(a);
        }
    }
    (plain, named)
}

fn main() -> Result<()> {
    load_env_file();
    let (plain, named) = arguments();
    let get = |name: &str, default: &str| named.get(name).cloned().unwrap_or(default.to_string());
    // The game's tables: every command needs them, so their absence says so before anything starts
    gameplay_data::tables::get()?;
    let data = gameplay_data::tables::data_dir();
    let in_data = |file: &str| data.join(file).to_string_lossy().into_owned();
    // A socket of the software console: `--<name>`, else its file in the console's folder
    let socket = |name: &str, file: &str| -> Result<PathBuf> {
        if let Some(path) = named.get(name) {
            return Ok(path.into());
        }
        let dir = std::env::var_os(CONSOLE_DIR_VAR).filter(|d| !d.is_empty());
        dir.map(|d| PathBuf::from(d).join(file)).with_context(|| {
            format!(
                "no --{name}: give it, or set {CONSOLE_DIR_VAR} to the folder of the console's sockets \
                 (in the env file, ~/.config/procon/env)"
            )
        })
    };
    let grid = get("grid", &in_data("terrain/Cop_Shakeup.grid"));
    // Each weapon's numbers, derived from the game and so outside the repository: without them every weapon is the Splattershot. On stderr: `serve`'s stdout is its answers and nothing else
    let weapons = get("weapons", &in_data("weapons.json"));
    match grizzco_bot::gun::load_table(weapons.as_ref()) {
        Ok(n) => eprintln!("{n} weapons from {weapons}"),
        Err(e) => eprintln!("no weapons from {weapons}: {e}"),
    }
    // The game's own ways for what walks, its navmesh and tables, derived from it and so outside the repository: without them
    // what walks goes by the grid
    let mesh = get("navtable", &in_data("navtable/Cop_Shakeup.nav"));
    match grizzco_bot::navtable::load(mesh.as_ref()) {
        Ok(said) => eprintln!("ways from {said}"),
        Err(e) => eprintln!("no ways from {mesh}: {e:#}"),
    }
    // The waves' numbers by hazard, a local file too
    let spawn_table = named.get("spawn-table").cloned().or_else(|| {
        let kept = in_data("spawn-table.json");
        Path::new(&kept).is_file().then_some(kept)
    });
    match plain.first().map(String::as_str) {
        Some("play") => {
            // The lab's program for its game-state reader: by default the one built beside this one
            let beside = std::env::current_exe()?.with_file_name("grizzco-lab");
            let setup = Setup {
                lab: get("lab", &beside.to_string_lossy()).into(),
                mem: socket("mem", "mem.sock")?,
                frames: Some(socket("frames", "frames-agent.sock")?),
                replay: get("replay", "127.0.0.1:7332"),
                new_job: get("new-job", "tools/emulator/new_job.py").into(),
                grid: Some(grid.into()),
                stage: get("stage", "Cop_Shakeup"),
                weapon: get("weapon", "20040").parse()?,
                limit_s: get("limit-s", "150").parse()?,
                until_wave: named.get("until-wave").map(|v| v.parse()).transpose()?,
                attach: named.contains_key("attach"),
                ink: named.get("ink").map(Into::into),
                spawn_table: spawn_table.clone().map(Into::into),
                live: named.get("live").map(Into::into),
                build: std::env::current_exe()
                    .ok()
                    .and_then(|path| Some(path.file_name()?.to_string_lossy().into_owned()))
                    .unwrap_or_default(),
            };
            let out = PathBuf::from(get("out", &in_data("jobs")));
            let seed = named.get("seed").map(|s| seed_text(s)).transpose()?;
            let jobs: usize = get("jobs", "1").parse()?;
            let first = next_job_number(&out)?;
            for n in 0..jobs {
                let folder = out.join(format!("{:06}", first + n));
                match job::play_job(&setup, seed.as_deref(), &folder) {
                    Ok(v) => println!("{} {}", folder.display(), v.to_json()),
                    Err(e) => println!("{} failed: {e:#}", folder.display()),
                }
            }
        }
        Some("replay") => {
            let path = plain.get(1).context("replay <state.bin>")?;
            let (_, rows) = read_rows(path.as_ref())?;
            let mut tracker = Tracker::default();
            let mut brain: Option<Brain> = None;
            let mut tasks: HashMap<&str, u32> = HashMap::new();
            for row in &rows {
                let Some(w) = tracker.see(row) else { continue };
                if !w.in_job || is_down(&w.me) {
                    continue;
                }
                if brain.is_none() {
                    brain = Some(Brain::new(job::navigator(
                        Some(grid.as_ref()),
                        job::water_line(w.tide),
                    )?));
                }
                let d = brain.as_mut().unwrap().decide(&w);
                *tasks.entry(d.feet).or_default() += 1;
                if named.contains_key("print") {
                    println!("{}", job::decision_line(&w, &d));
                }
            }
            println!("{tasks:?}");
        }
        Some("serve") => {
            let sources = serve::Sources {
                ink: named
                    .get("ink")
                    .map(|ink| Ok::<_, anyhow::Error>((socket("mem", "mem.sock")?, ink.into())))
                    .transpose()?,
                spawn_table: spawn_table.clone().map(Into::into),
                live: named.get("live").map(Into::into),
            };
            serve::run(&grid, &sources)?
        }
        Some("check") => check(plain.get(1).context("check <file>")?, &grid)?,
        Some("gym-cut") => grizzco_bot::judge::gym::cut(
            plain.get(1).context("gym-cut <file> <folder>")?,
            Path::new(plain.get(2).context("gym-cut <file> <folder>")?),
        )?,
        Some("gym") => grizzco_bot::judge::gym::run(
            plain
                .get(1)
                .context("gym <file> stop=<frames> [NAME=VALUE ...]")?,
            &plain[2..],
            Path::new(&grid),
            |p| kept_spawns(p, spawn_table.as_ref()),
        )?,
        Some("pursuit" | "threat" | "rooms") => ways_table(
            plain[0].as_str(),
            Path::new(plain.get(1).context("pursuit|threat|rooms <out> [tide]")?),
            plain.get(2).map_or(Ok(2), |x| x.parse())?,
            Path::new(&grid),
        )?,
        _ => {
            bail!("usage: grizzco-bot play|replay|serve|check|gym|gym-cut|pursuit|threat|rooms ...")
        }
    }
    Ok(())
}

/// Work out a table of ways between the places of a stage once and keep it in a file: how long the feet can
/// keep away from a Steel Eel's head (`pursuit`), how far lessers and an Eel's head have to go (`threat`), or
/// both walkers' and the feet's ways between places (`rooms`)
fn ways_table(what: &str, out: &Path, tide: u8, grid: &Path) -> Result<()> {
    let mut nav =
        job::navigator(Some(grid), job::water_line(tide))?.context("no map of the stage")?;
    let places = match what {
        "pursuit" => {
            let table = grizzco_bot::pursuit::Pursuit::make(&mut nav);
            table.write(out)?;
            table.places()
        }
        "threat" => {
            let mesh = grizzco_bot::navtable::loaded_any_stage()
                .context("no mesh of the stage, --navtable")?;
            let table = grizzco_bot::threat::Ways::make(&mut nav, mesh, tide);
            table.write(out)?;
            table.places()
        }
        _ => {
            let table = grizzco_bot::room::Rooms::make(&mut nav);
            table.write(out)?;
            table.places()
        }
    };
    println!("{places} places");
    Ok(())
}

/// When a kept job's bosses were due: its seed from the `job.json` beside its rows, each wave's
/// numbers from the local table (`--spawn-table`), as the job had them; with neither, nothing is
/// known
fn kept_spawns(state: &Path, table: Option<&String>) -> Spawns {
    let seed = state
        .parent()
        .and_then(|folder| std::fs::read_to_string(folder.join("job.json")).ok())
        .and_then(|text| serde_json::from_str::<serde_json::Value>(&text).ok())
        .and_then(|job| job["seed"].as_str().map(str::to_string));
    job::read_spawns(table.map(Path::new), seed.as_deref())
}

/// Saved situations: each line of a file is `<state.bin> <frame> <what wins the feet> [what wins the gun]`.
/// The job's rows go through the decisions, open loop, up to that frame, and what was chosen there has
/// to be that, so that a change that breaks a choice shows before a job does. The file and the rows are
/// derived from the game, so they stay outside the repository.
fn check(file: &str, grid: &str) -> Result<()> {
    let text = std::fs::read_to_string(file).with_context(|| format!("reading {file}"))?;
    let (mut good, mut bad) = (0, 0);
    for line in text.lines() {
        let words: Vec<&str> = line.split_whitespace().collect();
        if words.len() < 3 || words[0].starts_with('#') {
            continue;
        }
        let at: u64 = words[1].parse()?;
        let (_, rows) = read_rows(words[0].as_ref())?;
        let mut tracker = Tracker::default();
        let mut brain: Option<Brain> = None;
        let mut seen = None;
        for row in rows.iter().filter(|r| r.f <= at) {
            let Some(w) = tracker.see(row) else { continue };
            if !w.in_job || is_down(&w.me) {
                continue;
            }
            if brain.is_none() {
                brain = Some(Brain::new(job::navigator(
                    Some(grid.as_ref()),
                    job::water_line(w.tide),
                )?));
            }
            // What a situation asks is what this frame's own sums say, and not how soon the frames before let it through
            if row.f == at
                && let Some(b) = brain.as_ref()
            {
                b.forget_sums();
            }
            seen = brain.as_mut().map(|b| b.decide(&w));
        }
        let Some(d) = seen else {
            println!("NO ROWS {line}");
            bad += 1;
            continue;
        };
        let fits = words[2].split('|').any(|feet| d.feet == feet)
            && words.get(3).is_none_or(|g| d.gun == *g);
        if fits {
            good += 1;
        } else {
            bad += 1;
            println!(
                "WRONG {line}: feet {} gun {} fired {} at {:?} eel race {:?} schedule {}: {} {:?} plan {}; sums {}",
                d.feet,
                d.gun,
                d.fired,
                d.target,
                d.eel_race,
                d.schedule,
                d.why,
                d.rejected,
                d.plan,
                d.sums
            );
        }
    }
    println!("{good} hold, {bad} do not");
    if bad > 0 {
        bail!("{bad} situations do not hold");
    }
    Ok(())
}

/// A seed as four decimal numbers with commas into `new_job.py`'s hexadecimal
fn seed_text(text: &str) -> Result<String> {
    let words: Vec<u32> = text
        .split(',')
        .map(|w| w.trim().parse())
        .collect::<core::result::Result<_, _>>()
        .context("a seed is four numbers with commas")?;
    if words.len() != 4 {
        bail!("a seed is four numbers");
    }
    Ok(words
        .iter()
        .map(|w| format!("{w:08x}"))
        .collect::<Vec<_>>()
        .join("-"))
}

/// The next free folder number under a folder
fn next_job_number(out: &std::path::Path) -> Result<usize> {
    std::fs::create_dir_all(out)?;
    let mut next = 0;
    for entry in std::fs::read_dir(out)? {
        if let Ok(n) = entry?.file_name().to_string_lossy().parse::<usize>() {
            next = next.max(n + 1);
        }
    }
    Ok(next)
}

#[cfg(test)]
mod tests {
    use super::parse_arguments;

    #[test]
    fn a_name_before_another_name_is_a_flag_and_the_next_keeps_its_value() {
        let words = [
            "plan-trace",
            "state.bin",
            "--only",
            "--navtable",
            "Cop_Shakeup.nav",
            "--print",
            "x",
            "--paced",
        ];
        let (plain, named) = parse_arguments(words.iter().map(|w| w.to_string()));
        assert_eq!(plain, ["plan-trace", "state.bin"]);
        assert_eq!(named["only"], "");
        assert_eq!(named["navtable"], "Cop_Shakeup.nav");
        assert_eq!(named["print"], "x");
        assert_eq!(named["paced"], "", "a flag at the end");
    }
}
