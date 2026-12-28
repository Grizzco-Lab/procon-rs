//! The looks ahead on threads of their own.

use crate::brain::Brain;
use crate::decide::tree;
use crate::judge::{Sample, Verdict};
use crate::paint::PaintMap;
use crate::sequences::{Part, Sequence};
use crate::world::World;
use alloc::sync::Arc;
use core::sync::atomic::{AtomicU64, Ordering};
use ink_map::InkMap;
use serde_json::{Value, json};
use std::collections::VecDeque;
use std::sync::mpsc;
use std::time::Instant;

/// A set of threads' looks
#[derive(Clone, Copy, Debug)]
pub(crate) struct Looks {
    pub size: tree::Size,
    pub threads: usize,
    /// The frames between a look's row and its program's first, before any was timed
    pub late: u32,
    /// A look is asked so many frames after the last at the soonest
    pub every: u64,
    /// How long a look is waited for, frames, one of its threads at the most left behind
    pub wait: u64,
}

pub(crate) const LOOK: Looks = Looks {
    size: tree::Size {
        width: 8,
        frames: 168,
        quick: false,
    },
    threads: 5,
    late: 9,
    every: 8,
    wait: 24,
};

/// Quicker looks between them: a wide look's program begins some 15 frames after its row, so these choose among its programs and a thin
/// tree of their own from a newer one
pub(crate) const QUICK: Looks = Looks {
    size: tree::Size {
        width: 3,
        frames: 132,
        quick: true,
    },
    threads: 3,
    late: 4,
    every: 3,
    wait: 6,
};

/// The rows a thread keeps: a share asked of one is found there however many came since
const ROWS_KEPT: usize = 24;

/// What is left of the program under way: its number, the part going on and when that began, and its parts from there with the frame
/// their clock runs from
#[derive(Clone)]
pub(crate) struct Rest {
    pub n: u32,
    pub part: usize,
    pub began: u64,
    pub part_f: u64,
    pub parts: Vec<Part>,
}

impl Rest {
    /// Its parts from frame `f` on, empty where none is left
    pub(crate) fn left(self, f: u64) -> Vec<Part> {
        rest_of(self.parts, self.part_f, f)
    }
}

/// Parts whose first began at `part_f`, with what is left of its frames at `f`
pub(crate) fn rest_of(mut parts: Vec<Part>, part_f: u64, f: u64) -> Vec<Part> {
    if let Some(first) = parts.first_mut() {
        let gone = u32::try_from(f.saturating_sub(part_f)).unwrap_or(u32::MAX);
        first.end.frames = first.end.frames.saturating_sub(gone).max(1);
    }
    parts
}

/// What a thread is asked: its share of a tree, with what is left of the program under way and the last wide look's programs
#[derive(Clone)]
pub(crate) struct Asked {
    pub special: crate::special::hands::Live,
    pub rest: Option<Rest>,
    pub leaves: Vec<Sequence>,
    pub tree: tree::Ask,
}

/// A program chosen: the frame of the row it was made of, its parts, what its run comes to, the goals of that row and the run's track
#[derive(Clone)]
pub(crate) struct Program {
    pub seq: Sequence,
    pub verdict: Verdict,
    pub track: Vec<Sample>,
}

/// A thread's best
pub(crate) struct Found {
    /// The program under way it was judged against: its number, part and that part's start; none without one
    pub of: Option<(u32, usize, u64)>,
    /// It goes on with the one under way
    pub kept: bool,
    pub program: Program,
    /// Its line of `plan.jsonl`
    pub line: Value,
    /// What the threads' answers are chosen by
    pub score: f32,
    /// Its next best, whole from the row
    pub others: Vec<Vec<Part>>,
}

/// A thread's share of a tree from a row
fn look(
    brain: &mut Brain,
    w: &World,
    fc: &crate::danger::Forecast,
    asked: Asked,
    began: Instant,
) -> Option<Found> {
    let rows_us = began.elapsed().as_micros() as u64;
    brain.special = asked.special;
    brain.apart(|b| {
        let of = asked.rest.as_ref().map(|r| (r.n, r.part, r.began));
        let rest = asked.rest.map_or_else(Vec::new, |r| r.left(w.f));
        let mut pool = asked.leaves;
        if !asked.tree.size.quick {
            pool.extend(tree::ways_out(b, w, fc, asked.tree.size.frames, None));
        }
        let all = b.proposals(w, fc);
        let fc = &crate::decide::planner_forecast(fc, w);
        let goals = crate::goals::list(b, w, fc);
        let p = tree::program(b, w, fc, &all, &goals, &rest, &pool, asked.tree)?;
        let mut line = p.said;
        line["rows_us"] = json!(rows_us);
        line["us"] = json!(began.elapsed().as_micros() as u64);
        Some(Found {
            of,
            kept: p.kept,
            program: Program {
                seq: p.seq,
                verdict: p.verdict,
                track: p.track,
            },
            line,
            score: p.score,
            others: p.others,
        })
    })
}

/// What a thread is told
enum Ask {
    /// A row, with the game's ink map and the action the drive sent the present before
    Row(
        Box<World>,
        Option<Arc<InkMap>>,
        Option<crate::control::Sent>,
    ),
    /// The walls whose strips the hands painted and keep, as they changed: the runs begin with them painted
    Strips(Vec<crate::walls::Up>),
    /// A look, with the ink as the drive's brain has it and the places it found the feet stuck at, each till a frame
    Look {
        asked: Box<Asked>,
        paint: Box<PaintMap>,
        blocks: Vec<([f32; 3], u64)>,
    },
    /// A panic of the thread, a test's
    #[cfg(test)]
    Fail(String),
}

/// What it answers: the row it was made of, and its best program, none where that row was gone or its runs came to nothing
pub(crate) struct Answer {
    pub world: Box<World>,
    pub found: Option<Box<Found>>,
}

/// A thread, from the drive's side
pub(crate) struct Planner {
    ask: ToThread,
    answer: mpsc::Receiver<Answer>,
    /// The row of the look asked for and not come
    asked: Option<u64>,
    /// Its rows come from a feed of their own ([`Planner::feed`]): the drive's [`Planner::row`] gives nothing
    fed: bool,
    /// The kept strips last told the thread ([`Planner::strips`])
    strips_told: Vec<crate::walls::Up>,
    /// What makes the thread's brain, again for one started in the place of one that died ([`Planner::restart`])
    make: MakeBrain,
    /// The thread's own word of why it ended, and the newest row it had ([`Died`])
    died: Arc<std::sync::Mutex<Option<Died>>>,
    last_f: Arc<AtomicU64>,
    /// Every death of the thread in the job, how many of them were said ([`Planner::take_died`]), the threads started in their place,
    /// and whether no more is started ([`RESTARTS_MOST`])
    deaths: Vec<Died>,
    said: usize,
    restarts: u32,
    gone: bool,
}

/// The name of the threads: a panic on one is a look's ([`hear_panics`])
const THREAD: &str = "planner";

/// How many threads are started in the place of one that died, at the most in a job: a death that comes again of the same is not tried
/// for ever, and the job's line says so
const RESTARTS_MOST: u32 = 5;

/// A thread's end that was not the drive's: a panic, with its message, where it was and its backtrace where one was taken
/// (`RUST_BACKTRACE`), or a brain it could not make; the newest row it had then, and whether a thread was started in its place
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct Died {
    pub at_f: Option<u64>,
    pub message: String,
    pub location: Option<String>,
    pub backtrace: Option<String>,
    pub restarted: bool,
}

impl Died {
    /// As a line of `plan.jsonl` says it, the drive at frame `f`, the thread's `n`th death
    pub(crate) fn json(&self, n: usize, f: u64) -> Value {
        json!({"planner_died": n, "f": f, "thread_f": self.at_f, "message": self.message, "location": self.location,
            "backtrace": self.backtrace, "restarted": self.restarted})
    }
}

/// What the thread is told by, the drive's and a feed's alike ([`PlannerFeed`]), so that one started in the place of one that died is
/// told by both
type ToThread = Arc<std::sync::Mutex<mpsc::Sender<Ask>>>;

/// What makes the thread its brain, kept to start another
type MakeBrain = Arc<dyn Fn() -> anyhow::Result<Brain> + Send + Sync>;

/// Tell the thread, as the drive or a feed does, through a lock that a panic never holds: whether it is there to hear
fn tell(t: &ToThread, ask: Ask) -> bool {
    t.lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .send(ask)
        .is_ok()
}

/// A panic as the hook heard it: its message, where it was, its backtrace where one was taken ([`hear_panics`])
type Heard = (String, Option<String>, Option<String>);

std::thread_local! {
    static PANICKED: core::cell::RefCell<Option<Heard>> = const { core::cell::RefCell::new(None) };
}

/// A panic's message, as its payload has it
fn panic_text(payload: &(dyn core::any::Any + Send)) -> String {
    payload
        .downcast_ref::<&str>()
        .map(|s| (*s).to_string())
        .or_else(|| payload.downcast_ref::<String>().cloned())
        .unwrap_or_else(|| "a panic with no message".into())
}

/// The process's panic hook taken over once, the one before kept and called after: a panic on one of the threads ([`THREAD`]) noted
/// there with where it was and its backtrace, at most 8,000 characters, which is read once the panic has unwound ([`spawn`])
fn hear_panics() {
    static ONCE: std::sync::Once = std::sync::Once::new();
    ONCE.call_once(|| {
        let before = std::panic::take_hook();
        std::panic::set_hook(Box::new(move |info| {
            if std::thread::current().name() == Some(THREAD) {
                let trace = std::backtrace::Backtrace::capture();
                let trace =
                    (trace.status() == std::backtrace::BacktraceStatus::Captured).then(|| {
                        let t = trace.to_string();
                        t.chars().take(8000).collect::<String>()
                    });
                let said = (
                    panic_text(info.payload()),
                    info.location().map(|l| l.to_string()),
                    trace,
                );
                PANICKED.with(|p| *p.borrow_mut() = Some(said));
            }
            before(info);
        }));
    });
}

/// A thread started ([`serve`]), its channels to the drive given back: one that panics, or cannot make its brain, says so in `died`
/// before its channels go, so that the drive, finding them gone, knows why; one that ends because the drive is gone says nothing
fn spawn(
    make: &MakeBrain,
    died: &Arc<std::sync::Mutex<Option<Died>>>,
    last_f: &Arc<AtomicU64>,
) -> (mpsc::Sender<Ask>, mpsc::Receiver<Answer>) {
    let (ask, asked) = mpsc::channel::<Ask>();
    let (answered, answer) = mpsc::channel::<Answer>();
    let (make, died, last_f) = (make.clone(), died.clone(), last_f.clone());
    std::thread::Builder::new()
        .name(THREAD.into())
        .spawn(move || {
            crate::team::give_way(10);
            let ran = std::panic::catch_unwind(core::panic::AssertUnwindSafe(|| {
                serve(&*make, asked, &answered, &last_f)
            }));
            let at_f = Some(last_f.load(Ordering::Relaxed)).filter(|f| *f > 0);
            let end = match ran {
                Ok(Ok(())) => None,
                Ok(Err(why)) => Some(Died {
                    at_f,
                    message: why,
                    ..Died::default()
                }),
                Err(payload) => {
                    let (message, location, backtrace) = PANICKED
                        .with(|p| p.borrow_mut().take())
                        .unwrap_or_else(|| (panic_text(&*payload), None, None));
                    Some(Died {
                        at_f,
                        message,
                        location,
                        backtrace,
                        restarted: false,
                    })
                }
            };
            if let Some(end) = end {
                *died
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner) = Some(end);
            }
            drop(answered);
        })
        .expect("a thread");
    (ask, answer)
}

/// What a feed gives the threads: each row as it is read, with the game's ink map the drive's brain has and the action the drive sent last
#[derive(Clone)]
pub struct PlannerFeed {
    threads: Vec<ToThread>,
}

impl PlannerFeed {
    pub(crate) fn of<'a>(threads: impl Iterator<Item = &'a mut Planner>) -> Self {
        Self {
            threads: threads.map(Planner::feed).collect(),
        }
    }

    /// A row as it was read: the world, the drive's ink map the action the drive sent last
    pub fn row(&self, w: &World, ink: Option<Arc<InkMap>>, sent: Option<crate::control::Sent>) {
        for thread in &self.threads {
            tell(thread, Ask::Row(Box::new(w.clone()), ink.clone(), sent));
        }
    }
}

impl Planner {
    /// Start the thread: `make` builds its brain in it, and again in a thread started in its place where it dies ([`Planner::restart`])
    pub(crate) fn start(make: impl Fn() -> anyhow::Result<Brain> + Send + Sync + 'static) -> Self {
        hear_panics();
        Self::connect(Arc::new(make), None)
    }

    fn connect(
        make: MakeBrain,
        channels: Option<(mpsc::Sender<Ask>, mpsc::Receiver<Answer>)>,
    ) -> Self {
        let died = Arc::new(std::sync::Mutex::new(None));
        let last_f = Arc::new(AtomicU64::new(0));
        let (ask, answer) = channels.unwrap_or_else(|| spawn(&make, &died, &last_f));
        Self {
            ask: Arc::new(std::sync::Mutex::new(ask)),
            answer,
            asked: None,
            strips_told: Vec::new(),
            fed: false,
            make,
            died,
            last_f,
            deaths: Vec::new(),
            said: 0,
            restarts: 0,
            gone: false,
        }
    }

    /// Its rows from a feed of their own from now on ([`PlannerFeed`]); the drive's go no more
    fn feed(&mut self) -> ToThread {
        self.fed = true;
        self.ask.clone()
    }

    /// Give it a row, with the action the drive sent the present before; nothing where a feed gives them
    pub(crate) fn row(&self, w: &World, paint: &PaintMap, sent: Option<crate::control::Sent>) {
        if self.fed {
            return;
        }
        let ink = paint.ink();
        tell(&self.ask, Ask::Row(Box::new(w.clone()), ink, sent));
    }

    /// Tell the thread the walls whose strips the hands painted and keep, where they changed since it was last told: before an ask, so that
    /// its runs have them painted as the hands have
    pub(crate) fn strips(&mut self, strips: Vec<crate::walls::Up>) {
        if strips != self.strips_told && tell(&self.ask, Ask::Strips(strips.clone())) {
            self.strips_told = strips;
        }
    }

    /// Ask for a look, if none is being made
    pub(crate) fn look(
        &mut self,
        asked: Asked,
        paint: &PaintMap,
        blocks: &[([f32; 3], u64)],
    ) -> bool {
        if self.asked.is_some() {
            return false;
        }
        let f = asked.tree.f;
        let told = tell(
            &self.ask,
            Ask::Look {
                asked: Box::new(asked),
                paint: Box::new(paint.clone()),
                blocks: blocks.to_vec(),
            },
        );
        self.asked = told.then_some(f);
        told
    }

    /// Make the thread panic, a test's ([`Ask::Fail`])
    #[cfg(test)]
    fn fail(&self, why: &str) -> bool {
        tell(&self.ask, Ask::Fail(why.into()))
    }

    /// A share still due for the look of this row, not one of an earlier row's
    pub(crate) fn looking(&self, f: u64) -> bool {
        self.asked == Some(f)
    }

    /// No thread is there and none is started again
    pub(crate) fn gone(&self) -> bool {
        self.gone
    }

    /// Available for another ask
    pub(crate) fn idle(&self) -> bool {
        !self.gone && self.asked.is_none()
    }

    /// The look it has made, if one has come. A thread found gone (its channel closed: a panic, or no brain made) is started again
    pub(crate) fn come(&mut self) -> Option<Answer> {
        match self.answer.try_recv() {
            Ok(a) => {
                self.asked = None;
                Some(a)
            }
            Err(mpsc::TryRecvError::Empty) => None,
            Err(mpsc::TryRecvError::Disconnected) => {
                self.restart();
                None
            }
        }
    }

    /// The thread found gone: why, as it said, kept for the job's line and `plan.jsonl` ([`Planner::take_died`]); a thread started in its
    /// place with fresh channels, which the feed tells too, and the ask under way given up, as nothing will answer it; at most
    /// [`RESTARTS_MOST`] times a job, then none for the rest of it
    fn restart(&mut self) {
        if self.gone {
            return;
        }
        let mut died = self
            .died
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .take()
            .unwrap_or_else(|| Died {
                at_f: Some(self.last_f.load(Ordering::Relaxed)).filter(|f| *f > 0),
                message: "the thread ended without a word".into(),
                ..Died::default()
            });
        died.restarted = self.restarts < RESTARTS_MOST;
        eprintln!(
            "a planner thread died (its newest row {:?}): {}{}",
            died.at_f,
            died.message,
            if died.restarted {
                "; another started"
            } else {
                "; no more started"
            }
        );
        self.deaths.push(died);
        self.asked = None;
        if self.restarts >= RESTARTS_MOST {
            self.gone = true;
            return;
        }
        self.restarts += 1;
        self.last_f.store(0, Ordering::Relaxed);
        let (ask, answer) = spawn(&self.make, &self.died, &self.last_f);
        *self
            .ask
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = ask;
        self.answer = answer;
        self.strips_told.clear();
    }

    /// The thread's deaths not said yet, each with its number in the job ([`Died::json`])
    pub(crate) fn take_died(&mut self) -> Vec<(usize, Died)> {
        let out = self
            .deaths
            .iter()
            .enumerate()
            .skip(self.said)
            .map(|(k, d)| (k + 1, d.clone()))
            .collect();
        self.said = self.deaths.len();
        out
    }

    /// The thread's health for the job's line (`job.json`): its deaths (the frame of its newest row, the message and where), the threads
    /// started in their place, and whether it was gone at the end
    pub(crate) fn health_json(&self) -> Value {
        json!({"healthy": self.deaths.is_empty(), "restarts": self.restarts, "gone": self.gone,
            "deaths": self.deaths.iter().map(|d| json!({"thread_f": d.at_f, "message": d.message,
                "location": d.location})).collect::<Vec<_>>()})
    }
}

/// The thread's work: its brain made by `make`, then every ask answered in its order until the drive is gone, or the reason it could not
/// begin; `last_f` the newest row it has, for a panic's record ([`Died`])
fn serve(
    make: &(dyn Fn() -> anyhow::Result<Brain> + Send + Sync),
    asked: mpsc::Receiver<Ask>,
    answered: &mpsc::Sender<Answer>,
    last_f: &AtomicU64,
) -> Result<(), String> {
    let mut brain = make().map_err(|e| format!("no planner: {e:#}"))?;
    let mut rows = Rows::default();
    let mut queue: VecDeque<Ask> = VecDeque::new();
    while let Some(ask) = queue.pop_front().or_else(|| asked.recv().ok()) {
        match ask {
            Ask::Row(w, ink, sent) => {
                last_f.store(w.f, Ordering::Relaxed);
                rows.take(&mut brain, w, ink, sent);
            }
            Ask::Strips(strips) => brain.kept_strips = strips,
            Ask::Look {
                asked: of,
                paint,
                blocks,
            } => {
                // A thread started in the place of another has no row yet: the next one answers, for the drive to have a reply
                while rows.kept.is_empty() {
                    match asked.recv() {
                        Ok(Ask::Row(w, ink, sent)) => {
                            rows.take(&mut brain, w, ink, sent);
                        }
                        Ok(other) => queue.push_back(other),
                        Err(_) => return Ok(()),
                    }
                }
                let began = Instant::now();
                brain.paint = *paint;
                if let Some(nav) = brain.nav.as_mut() {
                    blocks
                        .into_iter()
                        .for_each(|(q, until)| nav.block(q, until));
                }
                let row = rows.kept.iter().rev().find(|k| k.0.f == of.tree.f);
                // A share of a row gone belongs to a look gone, never to the newest row's
                let found = row.and_then(|(w, fc)| look(&mut brain, w, fc, *of, began));
                let (w, _) = row.or(rows.kept.back()).expect("a row");
                let answer = Answer {
                    world: w.clone(),
                    found: found.map(Box::new),
                };
                if answered.send(answer).is_err() {
                    return Ok(());
                }
            }
            #[cfg(test)]
            Ask::Fail(why) => panic!("{why}"),
        }
    }
    Ok(())
}

/// The rows a brain that looks ahead has been given with their forecasts, the newest at the back, at most [`ROWS_KEPT`]
#[derive(Default)]
struct Rows {
    kept: VecDeque<(Box<World>, crate::danger::Forecast)>,
    /// The camera's turn under the lines the drive sent, for rows that come without it
    turning: crate::control::Turning,
}

impl Rows {
    /// A row taken in: noted with the game's ink map the drive's brain has, and its plans of places made on every row, asked for or not, so
    /// that a look does not depend on when the ones before it were
    fn take(
        &mut self,
        brain: &mut Brain,
        mut w: Box<World>,
        ink: Option<Arc<InkMap>>,
        sent: Option<crate::control::Sent>,
    ) {
        self.turning.say(sent.map_or(0.0, |s| s.right));
        self.turning.say_pitch(sent.map_or(0.0, |s| s.down));
        self.turning.came(w.df, w.me.tick, w.now_s, w.me.aim_pitch);
        w.turning = w.turning.or(Some(self.turning));
        brain.paint.set_ink(ink);
        let fc = brain.prepare_note(&w);
        brain.prepare_plans(&w, &fc);
        self.kept.push_back((w, fc));
        if self.kept.len() > ROWS_KEPT {
            self.kept.pop_front();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::world::Tracker;
    use crate::world::testing::*;

    fn map() -> Brain {
        let mut grid = crate::terrain::Grid::flat(240, 240, 15.5);
        grid.ox = -60.0;
        grid.oz = -60.0;
        Brain::new(Some(crate::nav::Nav::new(grid, 9.0)))
    }

    fn seen(f: u64) -> World {
        let mut w = Tracker::default()
            .see(&row(f, player([0.0, 15.5, 0.0]), vec![]))
            .unwrap();
        w.timer = 3000;
        w.basket = Some([12.0, 15.5, 12.0]);
        w
    }

    fn share(f: u64) -> Asked {
        Asked {
            special: Default::default(),
            rest: None,
            leaves: Vec::new(),
            tree: tree::Ask {
                size: tree::Size {
                    width: 1,
                    frames: 24,
                    quick: false,
                },
                late: 7,
                share: (0, 1),
                f,
            },
        }
    }

    #[test]
    fn a_dead_thread_has_no_outstanding_or_available_share() {
        for busy in [true, false] {
            let (ask, _asked) = mpsc::channel();
            let (answered, answer) = mpsc::channel();
            let mut worker = Planner::connect(Arc::new(|| unreachable!()), Some((ask, answer)));
            worker.restarts = RESTARTS_MOST;
            if busy {
                assert!(worker.look(share(100), &PaintMap::default(), &[]));
            }
            drop(answered);
            assert!(worker.come().is_none());
            assert!(worker.gone && worker.asked.is_none() && !worker.idle());
        }
    }

    #[test]
    fn a_thread_that_dies_is_said_and_started_again() {
        let mut worker = Planner::start(|| Ok(map()));
        assert!(worker.fail("a test's own panic"));
        let mut died = Vec::new();
        for _ in 0..500 {
            assert!(worker.come().is_none());
            died = worker.take_died();
            if !died.is_empty() {
                break;
            }
            std::thread::sleep(core::time::Duration::from_millis(10));
        }
        assert_eq!(died.len(), 1);
        assert!(died[0].1.message.contains("a test's own panic") && died[0].1.restarted);
        assert!(worker.idle() && worker.take_died().is_empty());
    }

    /// A share of row `f` answered by a thread that saw 100 before the ask, or was started since, and `later` rows after it
    fn answered(f: u64, restarted: bool, later: u64) -> Answer {
        let (ask, asked) = mpsc::channel();
        let (answered, answer) = mpsc::channel();
        let send = |f| {
            let w = Box::new(seen(f));
            ask.send(Ask::Row(w, None, None)).unwrap();
        };
        if !restarted {
            send(100);
        }
        ask.send(Ask::Look {
            asked: Box::new(share(f)),
            paint: Box::default(),
            blocks: vec![],
        })
        .unwrap();
        (101..101 + later).for_each(send);
        drop(ask);
        serve(&|| Ok(map()), asked, &answered, &AtomicU64::new(0)).unwrap();
        answer.try_recv().expect("every ask has a reply")
    }

    #[test]
    fn a_share_of_a_row_gone_does_not_compete_in_a_later_look() {
        assert!(answered(101, true, 1).found.is_some());
        assert!(answered(100, true, 1).found.is_none());
    }

    #[test]
    fn later_rows_do_not_take_the_row_of_a_share_asked_for() {
        let a = answered(100, false, ROWS_KEPT as u64);
        assert_eq!(a.world.f, 100);
        assert!(a.found.is_some());
    }
}
