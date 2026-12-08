//! A job, from its start to its verdict: `new_job.py` starts it, the loop plays it a present at a
//! time, and the folder keeps `state.bin`, `actions.jsonl`, `decisions.jsonl` and `job.json`.

use crate::brain::{Brain, Decision};
use crate::link::{Pad, Rows};
use crate::nav::Nav;
use crate::schedule::Spawns;
use crate::terrain::Grid;
use crate::world::{Tracker, World, is_dead_motion, is_down};
use anyhow::{Context, Result, bail};
use serde_json::{Value, json};
use std::fs::File;
use std::io::{BufWriter, Write};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{Duration, Instant};

/// How many times a refused `new_job.py` is run again, 5 s apart
const JOB_TRIES: usize = 40;

/// Where the game and its parts are
#[derive(Clone, Debug)]
pub struct Setup {
    /// The lab's binary, for `game-state --serve`
    pub lab: PathBuf,
    /// The emulator's memory socket
    pub mem: PathBuf,
    /// A frame socket of `new_job.py`'s to see the menu close
    pub frames: Option<PathBuf>,
    /// The replay port, `host:port`
    pub replay: String,
    /// `new_job.py`
    pub new_job: PathBuf,
    /// The stage's grid
    pub grid: Option<PathBuf>,
    /// The stage's scene
    pub stage: String,
    /// The weapon
    pub weapon: u32,
    /// Stop a job at this many seconds of real time, whatever happens
    pub limit_s: u64,
    /// Take over a job already running rather than start one, for a new build mid-job
    pub attach: bool,
    /// The name of the bot's build, kept with each job
    pub build: String,
    /// The emulator's texture socket: the game's own map of the ink
    pub ink: Option<PathBuf>,
    /// The local table of each level's boss numbers (`solo-spawn-table.json`, never in a repository)
    pub spawn_table: Option<PathBuf>,
    /// Keep the game's map to measure it against the feet, the planners still going by the memory
    pub ink_measure: bool,
    /// The reader also keeps the player's own bomb and shots, for measuring
    pub own_shots: bool,
    /// End a job at the start of this wave (counted from 0), a bench's jobs not going on past their goal
    pub until_wave: Option<i16>,
    /// A file kept up to date with what the job is likely to come to, for the overlay
    pub live: Option<PathBuf>,
}

/// A job's verdict
#[derive(Clone, Debug, Default)]
pub struct Verdict {
    /// How it ended: `dead`, `drowned`, `result`, `error`, `goal` or `limit`
    pub ended: String,
    /// Game seconds from GO to the end
    pub seconds_alive: f32,
    /// Waves cleared
    pub waves_cleared: i16,
    /// Salmonids this player defeated
    pub kills: i16,
    /// Bosses this player defeated
    pub boss_kills: i16,
    /// Golden eggs the team banked over the job
    pub eggs: i16,
    /// Of those, this player's
    pub own_eggs: i16,
    /// HP lost, raw
    pub hurt: i32,
    /// Tanks of ink spent
    pub ink: f32,
    /// Flipper-Flopper falls seen
    pub flipper_down: u32,
    /// Rows played
    pub rows: u64,
    /// Game frames per real second over the job
    pub speed_x: f32,
    /// Golden eggs the first wave asked for
    pub quota: i16,
    /// Golden eggs the team banked in the first wave
    pub banked_wave1: i16,
    /// Alive at the first wave's end, its quota met: the goal
    pub cleared_wave1: bool,
    /// Frames that nothing moved and nothing fired, after GO
    pub idle_frames: u64,
    /// Frames of fire, after GO
    pub fire_frames: u64,
    /// Defeats by kind of Salmonid, by index
    pub defeats_by_kind: Vec<(usize, i16)>,
    /// Golden eggs the team banked in each wave reached
    pub eggs_by_wave: Vec<i16>,
}

/// Follows the numbers a verdict needs
#[derive(Default)]
pub struct Judge {
    v: Verdict,
    go_timer: Option<i32>,
    last_hp: Option<i32>,
    last_wave: i16,
    first: Option<(u64, u64)>,
    down_was: bool,
    last_timer: i32,
}

impl Judge {
    /// Take a world in
    pub fn see(&mut self, w: &World, t_ns: u64) {
        self.v.rows += 1;
        self.first.get_or_insert((w.f, t_ns));
        if let Some((f0, t0)) = self.first
            && t_ns > t0
        {
            self.v.speed_x = (w.f - f0) as f32 * 1e9 / 60.0 / (t_ns - t0) as f32;
        }
        if w.me.hp >= 0 {
            if let Some(last) = self.last_hp
                && w.me.hp < last
            {
                self.v.hurt += last - w.me.hp;
            }
            self.last_hp = Some(w.me.hp);
        }
        if !w.before_go() && (!is_dead_motion(w.me.motion) || !w.others.is_empty()) {
            if self.go_timer.is_none() {
                self.go_timer = Some(6000);
            }
            if w.wave > self.last_wave {
                self.v.waves_cleared = w.wave;
                self.last_wave = w.wave;
                // Passing into the second wave alive is the first one cleared
                self.v.cleared_wave1 = true;
            }
            if w.wave == 0 {
                self.v.quota = w.quota;
                self.v.banked_wave1 = w.team_banked;
                self.last_timer = w.timer;
            }
            if w.wave >= 0 {
                let wave = w.wave as usize;
                if self.v.eggs_by_wave.len() <= wave {
                    self.v.eggs_by_wave.resize(wave + 1, 0);
                }
                self.v.eggs_by_wave[wave] = self.v.eggs_by_wave[wave].max(w.team_banked);
            }
            let frames = (i32::from(w.wave) * 6000) + 6000 - w.timer;
            self.v.seconds_alive = frames as f32 / 60.0;
        }
        self.v.eggs = w.team_banked_job;
        if w.banked_job >= 0 {
            self.v.own_eggs = w.banked_job;
        }
        if w.me.defeats >= 0 {
            self.v.kills = w.me.defeats;
        }
        if w.me.boss_defeats >= 0 {
            self.v.boss_kills = w.me.boss_defeats;
        }
        self.v.defeats_by_kind =
            w.me.defeats_by_kind
                .iter()
                .enumerate()
                .filter(|(_, n)| **n > 0)
                .map(|(k, n)| (k, *n))
                .collect();
        let down = w.foes.iter().any(|s| {
            s.alive()
                && s.raw.kind == crate::world::KIND_FLIPPER
                && s.raw.behaviour_state == crate::danger::FLIPPER_DOWN
        });
        if down && !self.down_was {
            self.v.flipper_down += 1;
        }
        self.down_was = down;
    }

    /// A decision's counts, after GO
    pub fn did(&mut self, w: &World, d: &Decision) {
        if w.before_go() {
            return;
        }
        if d.idle {
            self.v.idle_frames += w.df;
        }
        if d.fired {
            self.v.fire_frames += w.df;
        }
    }

    /// The verdict so far
    pub fn verdict(&self) -> &Verdict {
        &self.v
    }
}

impl Verdict {
    /// As JSON for the folder and for a report
    pub fn to_json(&self) -> serde_json::Value {
        json!({
            "ended": self.ended,
            "seconds_alive": self.seconds_alive,
            "waves_cleared": self.waves_cleared,
            "kills": self.kills,
            "boss_kills": self.boss_kills,
            "eggs": self.eggs,
            "own_eggs": self.own_eggs,
            "hurt": self.hurt,
            "ink_tanks": self.ink,
            "flipper_down": self.flipper_down,
            "rows": self.rows,
            "speed_x": self.speed_x,
            "quota": self.quota,
            "banked_wave1": self.banked_wave1,
            "cleared_wave1": self.cleared_wave1,
            "idle_frames": self.idle_frames,
            "fire_frames": self.fire_frames,
            "defeats_by_kind": self.defeats_by_kind,
            "eggs_by_wave": self.eggs_by_wave,
        })
    }
}

/// Salmonids near the feet, for what the job is likely to come to
fn near_count(w: &World) -> usize {
    let p = w.pos();
    w.foes
        .iter()
        .filter(|s| s.alive() && crate::geom::flat(s.pos, p) < crate::odds::NEAR)
        .count()
}

/// One decision's line in `decisions.jsonl`
pub fn decision_line(w: &World, d: &Decision) -> serde_json::Value {
    let p = w.pos();
    let nearest = w.nearest(|_| true);
    json!({
        "f": w.f,
        "timer": w.timer,
        "wave": w.wave,
        "p": [round(p[0]), round(p[1]), round(p[2])],
        "hp": w.me.hp,
        "ink": round3(w.me.ink),
        "aim_pitch": round3(w.me.aim_pitch),
        "motion": w.me.motion,
        "ring": w.me.ring,
        "main": w.me.main,
        "feet": w.me.under_feet,
        "paint": w.me.paint,
        "held": w.held,
        "banked": w.banked,
        "team": w.team_banked,
        "mates": w.others.iter().map(|m| json!([m.slot, m.motion, m.ring, m.hp, round(m.position[0]), round(m.position[2])])).collect::<Vec<_>>(),
        "task": d.feet,
        "why": d.why,
        "swim": d.swim,
        "flick": d.flick, "lob": d.lob,
        "wall": d.wall.map(|s| format!("{s:?}")),
        "gun": d.gun,
        "class": d.class.map(|c| format!("{c:?}")),
        "fire": d.fired,
        "target": d.target.map(|(k, r)| json!([k, round(r)])),
        "err": [round(d.err.0), round(d.err.1)],
        "foes": w.foes.iter().filter(|s| s.alive()).count(),
        "near": nearest.map(|s| json!([s.raw.kind, round(s.dist), s.raw.behaviour_state, s.hp])),
        "zones": d.zones,
        "rejected": d.rejected,
        "plan": d.plan,
        "sums": d.sums,
        "eel_race": d.eel_race.map(|(n, m)| json!([n, round(m)])),
        "sched": d.schedule,
        "risk": [round(d.risk.danger), round(d.risk.lost), d.risk.no_way_out, d.risk.looked],
        "look": d.risk.looked.then(|| {
            let f = &d.risk.foresight;
            json!({
                "hits": f.hits[..f.n]
                    .iter()
                    .map(|h| json!([h.at, round(h.takes), h.kind, h.record]))
                    .collect::<Vec<_>>(),
                "kills": f.kills[..f.kills_n],
                "feet": f.feet.map(|q| [round(q[0]), round(q[1])]),
            })
        }),
        "near_n": near_count(w),
        "odds": [d.odds.death_4s, d.odds.eggs_total, d.odds.clear],
        "jump": d.swim_jump,
        "thunder": d.thunder,
        "leap": d.leap,
        "path": d.path_left,
        "buttons": d.action.buttons,
        "stick": d.action.left_stick,
        "gyro": d.action.gyro,
    })
}

fn round(v: f32) -> f32 {
    (v * 100.0).round() / 100.0
}

fn round3(v: f32) -> f32 {
    (v * 1000.0).round() / 1000.0
}

/// Open the stage's navigator at a tide's water
pub fn navigator(grid: Option<&Path>, water: f32) -> Result<Option<Nav>> {
    let Some(path) = grid else { return Ok(None) };
    Ok(Some(Nav::new(Grid::load(path)?, water)))
}

/// The grid of a job's stage: the file beside the named one under the stage's name; a stage without
/// one plays without a map
fn grid_of(named: Option<&Path>, stage: u8) -> Option<std::path::PathBuf> {
    let name = gameplay_data::state::stages().get(usize::from(stage))?;
    let beside = named?.with_file_name(format!("{name}.grid"));
    beside.exists().then_some(beside)
}

/// The water's height of a tide, Spawning Grounds' numbers, from the game's tables
/// ([`gameplay_data::tables`], which `main` asks for first); NaN without them, under which
/// nothing is dry
pub fn water_line(tide: u8) -> f32 {
    gameplay_data::tables::get().map_or(f32::NAN, |t| t.water(tide))
}

/// Start a job by `new_job.py`; its output goes to a file
fn start_job(setup: &Setup, seed: Option<&str>, folder: &Path) -> Result<()> {
    let mut c = Command::new("python3");
    c.arg("-I")
        .arg(&setup.new_job)
        .arg("--mem")
        .arg(&setup.mem)
        .arg("--replay")
        .arg(&setup.replay)
        .arg("--weapon")
        .arg(setup.weapon.to_string())
        .arg("--stage")
        .arg(&setup.stage);
    if let Some(frames) = &setup.frames {
        c.arg("--frames").arg(frames);
    }
    match seed {
        Some(seed) => c.arg("--seed").arg(seed),
        None => c.arg("--random-seed"),
    };
    // After a wipe the wave's timer runs on for about 25 s, and a game booting says so too
    for _ in 0..JOB_TRIES {
        let log = File::create(folder.join("new_job.log"))?;
        c.stdout(log.try_clone()?).stderr(log);
        let status = c.status().context("running new_job.py")?;
        if status.success() {
            return Ok(());
        }
        let tail = std::fs::read_to_string(folder.join("new_job.log")).unwrap_or_default();
        let last = tail.lines().last().unwrap_or("");
        if !(last.contains("a wave is running") || last.contains("no process yet")) {
            bail!("new_job.py failed: {last}");
        }
        std::thread::sleep(Duration::from_secs(5));
    }
    bail!("new_job.py kept refusing")
}

/// Rows out of a job that mean it is over
const OVER_ROWS: u32 = 300;
/// How often the live file is written
const LIVE_EVERY: Duration = Duration::from_millis(250);

/// A line for the live file
#[derive(Clone)]
pub(crate) struct LiveLine {
    pub build: String,
    pub job: u32,
    pub wave: i32,
    pub t_s: f32,
    pub odds: crate::odds::Odds,
    pub plan: String,
}

/// The live file, written about 4 times a second on a thread of its own, whole, so that neither a slow disk holds a
/// decision nor a reader sees half a line
pub(crate) struct LiveFile {
    latest: std::sync::Arc<std::sync::Mutex<Option<LiveLine>>>,
}

impl LiveFile {
    pub(crate) fn start(path: PathBuf) -> Self {
        let latest = std::sync::Arc::new(std::sync::Mutex::new(None::<LiveLine>));
        let from = std::sync::Arc::clone(&latest);
        std::thread::spawn(move || {
            let temp = path.with_extension("tmp");
            loop {
                std::thread::sleep(LIVE_EVERY);
                // The job is over when nobody else holds this
                if std::sync::Arc::strong_count(&from) == 1 {
                    return;
                }
                let Some(line) = from.lock().ok().and_then(|mut l| l.take()) else {
                    continue;
                };
                let text = line.to_json().to_string();
                if std::fs::write(&temp, text).is_ok() {
                    let _ = std::fs::rename(&temp, &path);
                }
            }
        });
        Self { latest }
    }

    pub(crate) fn tell(&self, line: LiveLine) {
        if let Ok(mut l) = self.latest.lock() {
            *l = Some(line);
        }
    }
}

impl LiveLine {
    fn to_json(&self) -> serde_json::Value {
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.as_millis() as u64);
        json!({
            "updated_ms": now,
            "build": self.build,
            "job": self.job,
            "wave": self.wave,
            "t_s": round(self.t_s),
            "death_4s": self.odds.death_4s.map(round3),
            "eggs_total": self.odds.eggs_total.map(round),
            "clear": self.odds.clear.map(round3),
            "calibrated": self.odds.calibrated,
            "plan": self.plan,
        })
    }
}

/// When bosses are due: the job's seed, and from the local table each wave's numbers at the level asked for
/// (`JOB_DIFFICULTY`, as the starter reads it: unset or under 0 is the lowest). With neither, nothing is known
pub(crate) fn read_spawns(table: Option<&Path>, seed: Option<&str>) -> Spawns {
    let words: Vec<u32> = seed
        .unwrap_or_default()
        .split('-')
        .filter_map(|w| u32::from_str_radix(w, 16).ok())
        .collect();
    let difficulty = std::env::var("JOB_DIFFICULTY")
        .ok()
        .and_then(|d| d.parse::<i64>().ok())
        .unwrap_or(0)
        .max(0);
    let rows: Option<Value> = table
        .and_then(|path| std::fs::read_to_string(path).ok())
        .and_then(|text| serde_json::from_str(&text).ok());
    let mut waves: Vec<(u64, u32, u32)> = rows
        .as_ref()
        .and_then(|table| table["rows"].as_array())
        .map(|rows| {
            rows.iter()
                .filter(|row| row["difficulty"].as_i64() == Some(difficulty))
                .filter_map(|row| {
                    Some((
                        row["wave"].as_u64()?,
                        row["wave_change_num"].as_u64()? as u32,
                        row["rare_appear_num"].as_u64()? as u32,
                    ))
                })
                .collect()
        })
        .unwrap_or_default();
    waves.sort_unstable();
    Spawns {
        seed: <[u32; 4]>::try_from(words).ok(),
        waves: waves.into_iter().map(|(_, c, r)| (c, r)).collect(),
    }
}

/// Play one job in a folder of its own; a seed as `new_job.py` reads it
pub fn play_job(setup: &Setup, seed: Option<&str>, folder: &Path) -> Result<Verdict> {
    std::fs::create_dir_all(folder)?;
    if !setup.attach {
        start_job(setup, seed, folder)?;
    }
    let mut rows = Rows::start(&setup.lab, &setup.mem, setup.own_shots)?;
    let ink = setup
        .ink
        .as_ref()
        .map(|socket| ink_map::Reader::start(setup.mem.clone(), socket.clone()));
    let mut state = BufWriter::new(File::create(folder.join("state.bin"))?);
    state.write_all(&rows.header)?;
    let mut decisions = BufWriter::new(File::create(folder.join("decisions.jsonl"))?);
    let mut actions = BufWriter::new(File::create(folder.join("actions.jsonl"))?);
    // The replay port takes one client at a time, so it is held only for the job: whoever brings the
    // game to it needs the port until then
    let mut pad = None;
    let mut tracker = Tracker::default();
    let mut brain: Option<Brain> = None;
    let mut judge = Judge::default();
    let live = setup.live.clone().map(LiveFile::start);
    let started = Instant::now();
    let limit = Duration::from_secs(setup.limit_s);
    let mut ended = "limit";
    // What was written so far is kept if a new build takes over
    let mut flush_at = Instant::now();
    let mut dead_rows = 0;
    // A job over is rows that are no job's, for a while, once there were some
    let mut played = false;
    let mut out_of_job = 0;
    let mut slot = 0;
    let mut live_seed: Option<String> = None;
    while started.elapsed() < limit {
        let Some((row, bytes)) = rows.newest()? else {
            std::thread::sleep(Duration::from_micros(300));
            continue;
        };
        state.write_all(bytes)?;
        let w = tracker.see(&row).filter(|w| w.in_job);
        let Some(w) = w else {
            out_of_job += 1;
            if played && out_of_job > OVER_ROWS {
                ended = "over";
                break;
            }
            continue;
        };
        played = true;
        out_of_job = 0;
        let pad = match &mut pad {
            Some(pad) => pad,
            None => pad.insert(Pad::connect(&setup.replay)?),
        };
        judge.see(&w, row.t_ns);
        if setup.until_wave.is_some_and(|wave| w.wave >= wave) {
            ended = "goal";
            break;
        }
        slot = w.me.slot;
        if w.me.motion == 0x148 {
            ended = "result";
            break;
        }
        if row.error_id != 0 && row.error_id != gameplay_data::state::UNKNOWN_U32 {
            ended = "error";
            break;
        }
        if brain.is_none() {
            let grid = grid_of(setup.grid.as_deref(), w.stage);
            println!("stage {} slot {slot} grid {grid:?}", w.stage);
            let mut b = Brain::new(navigator(grid.as_deref(), water_line(w.tide))?);
            // A job someone else started says its seed in guest memory
            if seed.is_none() {
                live_seed = ink_map::live_seed(&setup.mem)
                    .ok()
                    .flatten()
                    .filter(|words| words.iter().any(|w| *w != 0))
                    .map(|words| {
                        words
                            .iter()
                            .map(|w| format!("{w:08x}"))
                            .collect::<Vec<_>>()
                            .join("-")
                    });
            }
            b.spawns = read_spawns(setup.spawn_table.as_deref(), seed.or(live_seed.as_deref()));
            brain = Some(b);
        }
        let b = brain.as_mut().unwrap();
        if is_down(&w.me) {
            dead_rows += 1;
            // With others in the job one may bring it back; alone it is the end, unless a new build took over to watch
            if !w.others.is_empty() {
                let d = b.lifebuoy(&w);
                pad.send(&d.action)?;
                writeln!(decisions, "{}", decision_line(&w, &d))?;
                continue;
            }
            if setup.attach {
                pad.send(&crate::control::Action::default())?;
                continue;
            }
            if dead_rows > 10 {
                ended = if w.me.motion == 0x104 {
                    "drowned"
                } else {
                    "dead"
                };
                break;
            }
            continue;
        }
        if let Some(reader) = &ink {
            b.paint.set_ink(reader.latest(), !setup.ink_measure);
            // Between its full readings, the floors round the feet, the nearer the more often, by the held gun's reach
            let p = w.pos();
            reader.focus(p[0], p[2], crate::gun::reach());
        }
        let d = b.decide(&w);
        judge.did(&w, &d);
        if let Some(live) = &live {
            live.tell(LiveLine {
                build: setup
                    .build
                    .strip_prefix("bot-")
                    .unwrap_or(&setup.build)
                    .to_string(),
                job: folder
                    .file_name()
                    .and_then(|n| n.to_str())
                    .and_then(|n| n.parse().ok())
                    .unwrap_or(0),
                wave: i32::from(w.wave) + 1,
                t_s: judge.verdict().seconds_alive,
                odds: d.odds,
                plan: b.schedule_in_words(&w),
            });
        }
        pad.send(&d.action)?;
        writeln!(decisions, "{}", decision_line(&w, &d))?;
        if flush_at.elapsed() > Duration::from_secs(1) {
            flush_at = Instant::now();
            state.flush()?;
            decisions.flush()?;
            actions.flush()?;
        }
        writeln!(
            actions,
            "{}",
            json!({"f": row.f, "t_ns": row.t_ns, "mode": "bot", "buttons": d.action.buttons,
                   "left_stick": d.action.left_stick, "right_stick": null, "gyro": d.action.gyro})
        )?;
    }
    drop(pad);
    state.flush()?;
    decisions.flush()?;
    actions.flush()?;
    let mut v = judge.verdict().clone();
    v.ended = ended.to_string();
    v.ink = brain.as_ref().map_or(0.0, |b| b.ink_spent);
    let report = json!({"build": setup.build, "seed": seed.or(live_seed.as_deref()), "weapon": setup.weapon, "stage": setup.stage, "slot": slot,
                        "map_vs_feet": brain.as_ref().map(|b| b.map_vs_feet),
                        "memory_vs_feet": brain.as_ref().map(|b| b.memory_vs_feet),
                        "ink_vs_feet": brain.as_ref().map(|b| b.ink_vs_feet),
                        "lob_frames": brain.as_ref().map(|b| b.lob_frames),
                        "hops": brain.as_ref().map(|b| b.hops),
                        "shot_blobs": brain.as_ref().map(|b| b.shot_blobs.iter().map(|(d, n, r, a)| json!([round(*d), n, round(*r), a])).collect::<Vec<_>>()),
                        "wall_points": brain.as_ref().map(|b| b.wall_points.get()),
                        "swim_jumps": brain.as_ref().map(|b| b.swim_jumps),
                        "ink_word_age": brain.as_ref().map(|b| b.paint.word_ages().map(|(mean, n)| json!({"frames": mean, "words": n}))),
                        "patch_at_boss": brain.as_ref().and_then(|b| b.patch_at_boss).map(|(cells, paint, frames)| json!({"cells": cells, "paint": paint, "frames": frames})),
                        "wall_map": brain.as_ref().map(|b| b.wall_map),
                        "check_us": brain.as_ref().map(|b| json!({
                            "mean": b.check_ns.0 / b.check_ns.2.max(1) / 1000,
                            "most": b.check_ns.1 / 1000,
                            "p99": b.check_p99_us(),
                        })),
                        "verdict": v.to_json()});
    std::fs::write(folder.join("job.json"), report.to_string())?;
    Ok(v)
}
