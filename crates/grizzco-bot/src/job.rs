//! A job, from its start to its verdict: `new_job.py` starts it, the loop plays it a present at a
//! time, and the folder keeps `state.bin`, `actions.jsonl`, `decisions.jsonl` and `job.json`.

use crate::brain::{Brain, Decision};
use crate::control::Sent;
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
    /// End a job at the start of this wave (counted from 0)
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
    let mut line = json!({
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
        "flick": d.flick, "lob": d.lob, "blocked": d.blocked,
        "wall": d.wall.map(|s| format!("{s:?}")),
        "wall_rise": d.wall_rise.map(round),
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
                "ends": f.ends,
                "eel": f.eel.iter().any(Option::is_some).then(|| {
                    f.eel.map(|e| e.map(|e| [round(e[0]), round(e[1]), round(e[2])]))
                }),
            })
        }),
        "near_n": near_count(w),
        "odds": [d.odds.death_4s, d.odds.eggs_total, d.odds.clear],
        "jump": d.swim_jump,
        "thunder": d.thunder,
        "enemy_edge": d.enemy_edge,
        "leap": d.leap,
        "asked": d.asked,
        "run_up": d.run_up,
        "path": d.path_left,
        "gun_on": d.gun_on.map(|((record, activation), now)| json!([record, activation, now])),
        "buttons": d.action.buttons,
        "stick": d.action.left_stick,
        "gyro": d.action.gyro,
    });
    // What of the hands' own went into the inputs, with the planner on: the lines of the old brain stay as they were
    if let Some(o) = line.as_object_mut() {
        o.insert("hands".into(), json!(d.hands));
    }
    if let Some(event) = d.special.as_deref() {
        line["special"] = event.clone();
    }
    line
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
    let mut nav = Nav::new(Grid::load(path)?, water);
    // Its walls go up only to tops a swim comes out onto
    nav.square_tops();
    Ok(Some(nav))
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
            "plan": self.plan,
        })
    }
}

/// When bosses are due: the job's seed, and from the local table each wave's numbers at the level asked for
/// (`JOB_DIFFICULTY`, as the starter reads it: unset or under 0 is the lowest). With neither, nothing is known
pub fn read_spawns(table: Option<&Path>, seed: Option<&str>) -> Spawns {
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
        rules: rows
            .as_ref()
            .map(crate::spawner::Rules::read)
            .unwrap_or_default(),
        // The stage's places where Salmonids come out, a file of our own
        points: crate::spawner::Points::read(&std::env::var_os("GB_SPAWN_POINTS").map_or_else(
            || gameplay_data::tables::data_dir().join("spawn-points.json"),
            PathBuf::from,
        ))
        .map(std::sync::Arc::new),
    }
}

/// The job folder's journal of the map's readings ([`ink_map::Journal`]), with `play --ink`
pub const INK_FILE: &str = "ink.bin";

/// A kept job's map as its decisions had it, for the job played again: the reading each decision had (`decisions.jsonl`'s
/// `map_n`), made again from the job's journal; without decisions, each reading from its frame on. A job without a journal has
/// none, and plays again on the bot's memory alone
pub struct KeptInk {
    journal: ink_map::Journal,
    /// Each decision's frame and the reading it had, in order
    used: Vec<(u64, Option<u64>)>,
    /// How far along `used` the rows have come
    at: usize,
}

impl KeptInk {
    /// The journal beside a kept job's `state.bin`, if it has one
    pub fn open(state: &Path) -> Result<Option<Self>> {
        let folder = state.parent().unwrap_or(Path::new("."));
        let Some(journal) = ink_map::Journal::open(&folder.join(INK_FILE))? else {
            return Ok(None);
        };
        let decided = folder.join("decisions.jsonl");
        if !decided.exists() {
            // A job someone else played, its map kept beside it (`ink-map`): each reading from its frame on
            let every = ink_map::Journal::open(&folder.join(INK_FILE))?;
            let used = every.map_or_else(Vec::new, |mut j| {
                (1..)
                    .map_while(|n| j.at(n).map(|m| (m.f, Some(n))))
                    .collect()
            });
            return Ok(Some(Self {
                journal,
                used,
                at: 0,
            }));
        }
        let text = std::fs::read_to_string(decided)?;
        let mut used = Vec::new();
        for line in text.lines().filter(|l| l.contains("\"map_n\"")) {
            let Ok(v) = serde_json::from_str::<serde_json::Value>(line) else {
                continue;
            };
            let Some(f) = v["f"].as_u64() else { continue };
            used.push((f, v["map_n"].as_u64()));
        }
        Ok(Some(Self {
            journal,
            used,
            at: 0,
        }))
    }

    /// Give the brain the map the decision at a frame had, or the last before it; rows go on in order
    pub fn give(&mut self, b: &mut Brain, f: u64) {
        self.give_paint(&mut b.paint, f);
    }

    /// [`KeptInk::give`] to a paint map alone
    pub fn give_paint(&mut self, paint: &mut crate::paint::PaintMap, f: u64) {
        while self.used.get(self.at + 1).is_some_and(|u| u.0 <= f) {
            self.at += 1;
        }
        let map = self
            .used
            .get(self.at)
            .filter(|u| u.0 <= f)
            .and_then(|u| u.1)
            .and_then(|n| self.journal.at(n));
        paint.set_ink(map);
    }
}

/// `plan.jsonl` in a job's folder: a line for each program taken up with what it foresaw, and for each that ended before its end
pub struct PlanFile(BufWriter<File>);

impl PlanFile {
    /// Open it in a folder
    pub fn open(folder: &Path) -> Result<Self> {
        let file = File::create(folder.join("plan.jsonl"))?;
        Ok(Self(BufWriter::new(file)))
    }

    /// Write what the brain has to say since the last
    pub fn write(&mut self, brain: &mut Brain) -> Result<()> {
        for line in brain.take_plan_lines() {
            writeln!(self.0, "{line}")?;
        }
        Ok(())
    }

    /// Put it on the disk
    pub fn flush(&mut self) -> Result<()> {
        Ok(self.0.flush()?)
    }
}

/// A row as a feed read it ([`Feed`]), and its world where it is a job's
pub struct Fed {
    pub row: gameplay_data::state::Row,
    pub w: Option<World>,
}

/// What a feed's thread and the drive share: the newest row read and its count, the drive's last action and ink map for the planner's
/// rows, and the word to stop; how the thread ended
#[derive(Default)]
struct FeedShared {
    newest: std::sync::Mutex<Option<(u64, Fed)>>,
    came: std::sync::Condvar,
    stop: core::sync::atomic::AtomicBool,
    sent: std::sync::Mutex<Option<Sent>>,
    ink: std::sync::Mutex<Option<alloc::sync::Arc<ink_map::InkMap>>>,
    ended: std::sync::Mutex<Option<String>>,
}

/// The rows read at the game's pace on a thread of their own, once the planner's thread is there
pub struct Feed {
    shared: alloc::sync::Arc<FeedShared>,
    thread: Option<std::thread::JoinHandle<()>>,
    /// The count of the last row taken, and how many rows were read and taken
    taken: u64,
    pub read: u64,
    pub took: u64,
}

impl Feed {
    /// Begin reading on a thread of its own: the lab's rows, the file they are written to and the
    /// tracker they are seen by, the planner's handle
    pub fn start(
        mut rows: Rows,
        mut state: BufWriter<File>,
        mut tracker: Tracker,
        planner: crate::planner::PlannerFeed,
    ) -> Self {
        let shared = alloc::sync::Arc::new(FeedShared::default());
        let there = shared.clone();
        let thread = std::thread::Builder::new()
            .name("feed".into())
            .spawn(move || {
                let said = feed_rows(&mut rows, &mut state, &mut tracker, &planner, &there)
                    .and_then(|()| state.flush().map_err(Into::into));
                *there.ended.lock().unwrap() = Some(match said {
                    Ok(()) => String::new(),
                    Err(e) => format!("{e:#}"),
                });
                there.came.notify_all();
            })
            .expect("a thread");
        Self {
            shared,
            thread: Some(thread),
            taken: 0,
            read: 0,
            took: 0,
        }
    }

    /// The newest row not taken yet, waiting for one up to `wait`: none where none came; an error where the reading ended with one
    pub fn next(&mut self, wait: Duration) -> Result<Option<Fed>> {
        let until = Instant::now() + wait;
        let mut slot = self.shared.newest.lock().unwrap();
        loop {
            if slot.as_ref().is_some_and(|(n, _)| *n > self.taken) {
                let (n, fed) = slot.take().expect("just looked");
                self.read = n;
                self.taken = n;
                self.took += 1;
                return Ok(Some(fed));
            }
            if let Some(why) = self.shared.ended.lock().unwrap().as_ref() {
                if why.is_empty() {
                    bail!("the feed stopped");
                }
                bail!("the feed: {why}");
            }
            let left = until.saturating_duration_since(Instant::now());
            if left.is_zero() {
                return Ok(None);
            }
            slot = self.shared.came.wait_timeout(slot, left).unwrap().0;
        }
    }

    /// The action the drive sent, for the planner's rows to come
    pub fn sent(&self, sent: Sent) {
        *self.shared.sent.lock().unwrap() = Some(sent);
    }

    /// The game's ink map the drive's brain has, for the planner's rows to come
    pub fn ink(&self, map: Option<alloc::sync::Arc<ink_map::InkMap>>) {
        *self.shared.ink.lock().unwrap() = map;
    }

    /// Stop reading: the thread ends, `state.bin` written out, and the lab's reader with it
    pub fn finish(mut self) -> Result<()> {
        self.shared
            .stop
            .store(true, core::sync::atomic::Ordering::Relaxed);
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
        Ok(())
    }
}

/// A feed's thread ([`Feed`])
fn feed_rows(
    rows: &mut Rows,
    state: &mut BufWriter<File>,
    tracker: &mut Tracker,
    planner: &crate::planner::PlannerFeed,
    shared: &FeedShared,
) -> Result<()> {
    use core::sync::atomic::Ordering;
    let (mut n, mut flush_at) = (0u64, Instant::now());
    while !shared.stop.load(Ordering::Relaxed) {
        let Some((row, bytes)) = rows.newest()? else {
            std::thread::sleep(Duration::from_micros(300));
            continue;
        };
        state.write_all(bytes)?;
        let w = tracker.see(&row).filter(|w| w.in_job);
        // As the drive gave them: the rows of a job, the feet up
        if let Some(w) = w.as_ref().filter(|w| !is_down(&w.me)) {
            let ink = shared.ink.lock().unwrap().clone();
            planner.row(w, ink, *shared.sent.lock().unwrap());
        }
        n += 1;
        *shared.newest.lock().unwrap() = Some((n, Fed { row, w }));
        shared.came.notify_all();
        if flush_at.elapsed() > Duration::from_secs(1) {
            flush_at = Instant::now();
            state.flush()?;
        }
    }
    Ok(())
}

/// Play one job in a folder of its own; a seed as `new_job.py` reads it
pub fn play_job(setup: &Setup, seed: Option<&str>, folder: &Path) -> Result<Verdict> {
    std::fs::create_dir_all(folder)?;
    if !setup.attach {
        start_job(setup, seed, folder)?;
    }
    let rows = Rows::start(&setup.lab, &setup.mem)?;
    let ink = setup.ink.as_ref().map(|socket| {
        ink_map::Reader::start_kept(
            setup.mem.clone(),
            socket.clone(),
            Some(folder.join(INK_FILE)),
        )
    });
    let mut state = BufWriter::new(File::create(folder.join("state.bin"))?);
    state.write_all(&rows.header)?;
    let mut decisions = BufWriter::new(File::create(folder.join("decisions.jsonl"))?);
    let mut actions = BufWriter::new(File::create(folder.join("actions.jsonl"))?);
    let mut plans = Some(PlanFile::open(folder)).transpose()?;
    // The replay port takes one client at a time, so it is held only for the job: whoever brings the
    // game to it needs the port until then
    let mut pad = None;
    let tracker = Tracker::default();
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
    // The rows read here, or a thread of their own once the planner's is there ([`Feed`]): then the
    // newest taken when the drive is free, and when it took it
    let mut direct = Some((rows, state, tracker));
    let mut feed: Option<Feed> = None;
    while started.elapsed() < limit {
        let (row, w) = match feed.as_mut() {
            Some(feed) => match feed.next(Duration::from_millis(50))? {
                Some(fed) => (fed.row, fed.w),
                None => continue,
            },
            None => {
                let (rows, state, tracker) = direct
                    .as_mut()
                    .context("the rows are read here or by a feed")?;
                let Some((row, bytes)) = rows.newest()? else {
                    std::thread::sleep(Duration::from_micros(300));
                    continue;
                };
                state.write_all(bytes)?;
                let w = tracker.see(&row).filter(|w| w.in_job);
                (row, w)
            }
        };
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
            // The planner's plans on a thread of its own, which sees the rows as this brain does
            {
                let (grid, water, spawns) = (grid.clone(), water_line(w.tide), b.spawns.clone());
                b.start_planner(move || {
                    let mut b = Brain::new(navigator(grid.as_deref(), water)?);
                    b.spawns = spawns.clone();
                    Ok(b)
                });
            }
            let feed_handle = Some(b.planner_feed()).flatten();
            if let Some(handle) = feed_handle {
                let (rows, state, tracker) = direct
                    .take()
                    .context("the rows are read here until a feed reads them")?;
                feed = Some(Feed::start(rows, state, tracker, handle));
            }
            brain = Some(b);
        }
        let b = brain.as_mut().unwrap();
        if is_down(&w.me) {
            if b.special.current.is_some() {
                b.special.observe(&w);
                b.plan_running = None;
            }
            dead_rows += 1;
            // With others in the job one may bring it back; alone it is the end, unless a new build took over to watch
            if !w.others.is_empty() {
                let d = b.lifebuoy(&w);
                pad.send(&d.action)?;
                b.sent(Sent::of(&d.action));
                if let Some(f) = feed.as_ref() {
                    f.sent(Sent::of(&d.action));
                }
                writeln!(decisions, "{}", decision_line(&w, &d))?;
                continue;
            }
            if setup.attach {
                pad.send(&crate::control::Action::default())?;
                b.sent(Sent::default());
                if let Some(f) = feed.as_ref() {
                    f.sent(Sent::default());
                }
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
        let mut map_n = None;
        if let Some(reader) = &ink {
            let map = reader.latest();
            map_n = Some(map.as_ref().map(|m| m.n));
            if let Some(f) = feed.as_ref() {
                f.ink(map.clone());
            }
            b.paint.set_ink(map);
            // Between its full readings, the floors round the feet, the nearer the more often, by the held gun's reach
            let p = w.pos();
            reader.focus(p[0], p[2], crate::gun::reach());
        }
        let took = Instant::now();
        let d = b.decide(&w);
        let took_us = took.elapsed().as_micros() as u64;
        if let Some(plans) = plans.as_mut() {
            plans.write(b)?;
        }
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
        b.sent(Sent::of(&d.action));
        if let Some(f) = feed.as_ref() {
            f.sent(Sent::of(&d.action));
        }
        // What the decision took, for how late its action went: the presents meanwhile are not decided on
        let mut line = decision_line(&w, &d);
        line["us"] = json!(took_us);
        // The map's reading it had, by the reader's count: what a job played again gives it ([`KeptInk`])
        if let Some(n) = map_n {
            line["map_n"] = json!(n);
        }
        writeln!(decisions, "{line}")?;
        if flush_at.elapsed() > Duration::from_secs(1) {
            flush_at = Instant::now();
            if let Some(plans) = plans.as_mut() {
                plans.flush()?;
            }
            if let Some((_, state, _)) = direct.as_mut() {
                state.flush()?;
            }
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
    // The feed's thread ends with `state.bin` written out; the rows read and those the drive took
    let fed = feed.as_ref().map(|f| (f.read, f.took));
    if let Some(feed) = feed.take() {
        feed.finish()?;
    }
    if let Some((_, state, _)) = direct.as_mut() {
        state.flush()?;
    }
    decisions.flush()?;
    actions.flush()?;
    let mut v = judge.verdict().clone();
    v.ended = ended.to_string();
    v.ink = brain.as_ref().map_or(0.0, |b| b.ink_spent);
    let mut report = json!({"build": setup.build, "seed": seed.or(live_seed.as_deref()), "weapon": setup.weapon, "stage": setup.stage, "slot": slot,
                        "map_vs_feet": brain.as_ref().map(|b| b.map_vs_feet),
                        // Frames with the trigger down by what their arc met first, all and a ring's paint
                        "shots_blocked": brain.as_ref().map(|b| {
                            let by = |row: &[u32]| {
                                crate::brain::BLOCKS
                                    .iter()
                                    .zip(row)
                                    .map(|(name, n)| (name.to_string(), json!(n)))
                                    .collect::<serde_json::Map<_, _>>()
                            };
                            json!({"all": by(&b.shots_blocked[0]), "ring": by(&b.shots_blocked[1])})
                        }),
                        "check_us": brain.as_ref().map(|b| json!({
                            "mean": b.check_ns.0 / b.check_ns.2.max(1) / 1000,
                            "most": b.check_ns.1 / 1000,
                            "p99": b.check_p99_us(),
                        })),
                        "feed": fed.map(|(read, took)| json!({"read": read, "taken": took})),
                        // Whether the planner's thread lived through the job, and its deaths ([`crate::planner::Died`]); none without one
                        "verdict": v.to_json()});
    if let Some(ahead) = brain.as_mut().and_then(|b| b.ahead.as_mut()) {
        report["planner"] = ahead.threads().map(|p| p.health_json()).collect();
    }
    std::fs::write(folder.join("job.json"), report.to_string())?;
    Ok(v)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_kept_job_without_a_journal_plays_again_on_the_memory_alone() {
        let folder = std::env::temp_dir().join(format!("kept-ink-test-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        std::fs::write(folder.join("decisions.jsonl"), "{\"f\": 5, \"map_n\": 1}\n").unwrap();
        assert!(KeptInk::open(&folder.join("state.bin")).unwrap().is_none());
        // One of another kind is no journal to go by
        std::fs::write(folder.join(INK_FILE), b"GBINK\x09").unwrap();
        assert!(KeptInk::open(&folder.join("state.bin")).is_err());
        std::fs::remove_dir_all(&folder).unwrap();
    }
}
