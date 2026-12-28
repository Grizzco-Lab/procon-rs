//! A policy looks ahead before a move: its likeliest move, some it draws and the bosses' errands
//! ([`errands`]) are each played on in the bot's world model, in worlds with a noise and newcomers
//! of their own, and the one that comes out best is made.
use super::errands::{self, Errand};
use super::*;

/// How many bosses' errands a look tries at the most, the soonest done first
const ERRANDS: usize = 7;
/// How many tries are left at the most after the first worlds of more than twice as many
const CUT: usize = 4;
/// So much more than the errand under way has another way to come to for it to be left: a look's worths are off by as much, and one who turns
/// about at every look gets nowhere
const KEEPS: f32 = 0.2;
/// What 12 frames leave of what comes after them
const GAMMA: f32 = 0.995;

/// `GB_NET_LOOK=<moves>x<worlds>x<frames>[x1[x1]]`: how many moves are tried, in how many worlds at
/// first, each played on for so many frames; whether they go by the world's own steps and draws
/// (`x1`) or by a look's; whether there is another look after the least a move goes on for (`x1`),
/// the move under way among the tries, or only at a move's end
#[derive(Clone, Copy)]
pub(super) struct Ahead {
    tries: usize,
    worlds: usize,
    pub frames: i32,
    own: bool,
    pub again: bool,
    team: usize,
}

impl Ahead {
    pub(super) fn set() -> Result<Self> {
        let v = std::env::var("GB_NET_LOOK").unwrap_or_else(|_| "16x4x96".into());
        let n: Vec<usize> = v.split('x').map(str::parse).collect::<Result<_, _>>()?;
        ensure!(n.len() >= 3 && n[0] > 0 && n[1] > 0, "GB_NET_LOOK={v}");
        Ok(Self {
            tries: n[0],
            worlds: n[1],
            frames: n[2] as i32,
            own: n.get(3).is_some_and(|x| *x > 0),
            again: n.get(4).is_some_and(|x| *x > 0),
            team: std::env::var("GB_NET_TEAM").map_or(Ok(1), |v| v.parse())?,
        })
    }
}

/// What the policy knows at a move
pub(super) struct Now<'a> {
    pub row: &'a World,
    pub x: &'a [f32],
    pub told: &'a [Key],
    pub state: &'a [f32; 12],
    pub last: Move,
    pub keys: &'a [Key],
    /// The errand the last look chose
    pub errand: Option<Errand>,
    /// The last move has had the hands for as long as it was to already: the next begins at once
    pub begun: bool,
}

/// A look ahead's world: the policy, its value, the frame the wave is over at, the noise of a frame and of the feet
pub(super) struct Look<'a> {
    pub world: &'a Brain,
    pub judge: &'a Judge<'a>,
    pub net: &'a Net,
    pub value: &'a Net,
    pub of: Ahead,
    pub wave: i32,
    pub noise: (f32, f32),
}

/// What the state is worth ([`tell`]): an egg in the hands, one on the ground, a boss's by the HP it has lost
const HELD: f32 = 0.6;
const LYING: f32 = 0.4;
const HURT: f32 = 0.75;
/// What a boss killed is paid, a second lived, and what a second of each boss alive costs, so many at the most
const KILL: f32 = 0.5;
const ALIVE: f32 = 0.04;
const BOSS_ALIVE: f32 = 0.006;
const BOSSES_MOST: f32 = 6.0;
/// What a death costs
const DEATH: f32 = 5.0;

/// The potential of a state ([`tell`])
fn stands(s: &[f32; 12]) -> f32 {
    let holds = if s[3] > 0.0 { 0.2 } else { 0.0 };
    s[0] / 1000.0 + HELD * s[3] + holds + LYING * s[7] + HURT * (s[6] - s[5])
}

/// What a move from a state to the next was worth, and what it leaves of what comes after it
fn paid(a: &[f32; 12], b: &[f32; 12], over: bool) -> (f32, f32) {
    let frames = b[11] - a[11];
    let g = GAMMA.powf(frames / EVERY as f32);
    let stays = if over { 0.0 } else { g * stands(b) };
    let lives =
        (ALIVE - BOSS_ALIVE * a[4].min(BOSSES_MOST)) * frames / 60.0 - DEATH * (1.0 - b[10]);
    (
        b[2] - a[2] + KILL * (b[8] - a[8]) + stays - stands(a) + lives,
        g,
    )
}

/// A move tried: what its runs were worth, summed, and in how many worlds it was run
#[derive(Clone, Copy)]
pub(super) struct Try {
    pub of: Move,
    /// The boss's errand it is the first move of, and goes on by
    pub errand: Option<Errand>,
    sum: f32,
    worlds: usize,
    /// Its place among the tries as they were made
    place: usize,
}

impl Try {
    fn new(of: Move) -> Self {
        Self {
            of,
            errand: None,
            sum: 0.0,
            worlds: 0,
            place: 0,
        }
    }

    pub(super) fn worth(&self) -> f32 {
        self.sum / self.worlds.max(1) as f32
    }

    /// As a job's record has it, `tries` of them a move ([`Record::tries`])
    pub(super) fn told(&self) -> [f32; 5] {
        let m = self.of;
        [
            m.way as f32,
            m.gun as f32,
            m.long as f32,
            self.worlds as f32,
            self.worth(),
        ]
    }
}

impl Look<'_> {
    /// The moves tried, the best first: half of them given up at a time, those left tried in twice as many worlds more
    pub(super) fn tried(&self, r: &Running, now: &Now, seed: u32) -> Vec<Try> {
        let y = self.net.say(now.x);
        let mut rng = Random::init32(seed);
        let mut tries = vec![Try::new(choose(&y, now.told.len(), &mut || None).0)];
        if self.of.again && now.last.gun < 3 && now.last != tries[0].of {
            tries.push(Try::new(Move {
                long: 0,
                ..now.last
            }));
        }
        // What the policy hardly ever thinks of: a bomb where one would go in from here, else the way to where it would
        if self.of.tries > 2 {
            let m = lob_tried(self.world, &r.at, now.told, &y, (tries[0].of, 0.0)).0;
            // For as long as the aim and the throw take
            let m = if m == tries[0].of {
                m
            } else {
                Move { long: 2, ..m }
            };
            if tries.iter().all(|t| t.of != m) {
                tries.push(Try::new(m));
            }
        }
        for _ in 0..4 * self.of.tries {
            if tries.len() >= self.of.tries {
                break;
            }
            let mut by = || Some(rng.next() as f32 / u32::MAX as f32);
            let m = choose(&y, now.told.len(), &mut by).0;
            if tries.iter().all(|t| t.of != m) {
                tries.push(Try::new(m));
            }
        }
        let mut some = Errand::some(self.world, &self.judge.scene, &r.at, now.row, ERRANDS);
        // The one under way goes on to where it was going
        if let Some(mut e) = now.errand
            && let Some(of) = e.next(self.world, &self.judge.scene, &r.at, now.row)
        {
            some.retain(|x| x.1.key != e.key);
            some.insert(0, (of, e));
            some.truncate(ERRANDS);
        }
        tries.extend(some.into_iter().map(|(of, e)| {
            // The net's own way of killing it, where it has learnt to
            let of = if self.aims(&e, now.row) {
                let y = self.net.say(&self.aimed(now.x, of, &e, now.row, r.at.q()));
                choose(&y, now.told.len(), &mut || None).0
            } else {
                of
            };
            Try {
                errand: Some(e),
                ..Try::new(of)
            }
        }));
        let under_way = |t: &Try| {
            t.errand
                .is_some_and(|e| now.errand.is_some_and(|u| u.key == e.key))
        };
        let comes_to = |t: &Try| t.worth() + if under_way(t) { KEEPS } else { 0.0 };
        let mut play = |tries: &mut [Try]| {
            let (mut left, mut more) = (tries.len(), self.of.worlds);
            while left > 1 {
                let seeds: Vec<u32> = (0..more).map(|_| rng.next()).collect();
                let moves: Vec<_> = tries[..left].iter().map(|t| (t.of, t.errand)).collect();
                for (i, worth) in self.runs(r, &moves, &seeds, now).into_iter().enumerate() {
                    tries[i % left].sum += worth;
                    tries[i % left].worlds += 1;
                }
                tries[..left].sort_by(|a, b| comes_to(b).total_cmp(&comes_to(a)));
                left = if left > 2 * CUT {
                    CUT
                } else {
                    left.div_ceil(2)
                };
                more *= 2;
            }
        };
        for (place, t) in tries.iter_mut().enumerate() {
            t.place = place;
        }
        // With a team, all of it in a copy of this process, which tells of each try, the best first, its place, its sum and its worlds
        let said = (tries.len() > 1 && self.of.team > 1).then(|| {
            crate::team::apart(|| {
                crate::team::begin(self.of.team);
                play(&mut tries);
                let words = tries
                    .iter()
                    .flat_map(|t| [t.place as u32, t.sum.to_bits(), t.worlds as u32]);
                words.flat_map(u32::to_le_bytes).collect()
            })
        });
        if let Some(said) = said.flatten() {
            let made = tries.clone();
            let word =
                |c: &[u8], k: usize| u32::from_le_bytes(c[4 * k..][..4].try_into().expect("four"));
            tries = said
                .as_chunks::<12>()
                .0
                .iter()
                .map(|c| Try {
                    sum: f32::from_bits(word(c, 1)),
                    worlds: word(c, 2) as usize,
                    ..made[word(c, 0) as usize]
                })
                .collect();
        } else {
            play(&mut tries);
        }
        tries
    }

    /// What each of the moves is worth in each of the worlds, a world's moves after one another
    fn runs(
        &self,
        r: &Running,
        moves: &[(Move, Option<Errand>)],
        seeds: &[u32],
        now: &Now,
    ) -> Vec<f32> {
        let worlds: Vec<Running> = seeds
            .iter()
            .map(|seed| {
                let mut root = r.clone();
                root.real = self.of.own;
                root.at.reseed(*seed);
                root.drift =
                    (self.noise.0 > 0.0).then(|| Box::new(Drift::new(self.noise.0, *seed)));
                root
            })
            .collect();
        let one = |i: usize| {
            let (w, m) = (i / moves.len(), i % moves.len());
            self.run(worlds[w].clone(), moves[m], now, seeds[w])
        };
        world_goes(self.of.own);
        let (worths, _) = crate::team::batch_taken(
            worlds.len() * moves.len(),
            || false,
            one,
            |e, x| e.f32(*x),
            |d| d.f32(),
            || true,
        );
        world_goes(false);
        worths.into_iter().map(|x| x.unwrap_or(0.0)).collect()
    }

    /// Whether an errand is one the net has learnt to go on by itself, given its boss: not the eggs', nor a Snatcher's
    fn aims(&self, e: &Errand, row: &World) -> bool {
        let boss = || {
            row.foes
                .iter()
                .any(|s| Some(s.key()) == e.key && s.raw.kind != crate::world::KIND_SNATCHER)
        };
        self.net.aims() && boss()
    }

    /// The page with an errand's boss for its goal, and the errand's advice
    fn aimed(&self, x: &[f32], advice: Move, e: &Errand, row: &World, q: [f32; 3]) -> Vec<f32> {
        let of = e.key.map(|k| (advice, k));
        [&x[..SEES], &goal_page(of, row, q, true)].concat()
    }

    /// How many moves are tried at the most
    pub(super) fn most(&self) -> usize {
        self.of.tries + ERRANDS
    }

    /// What a run is worth that begins with a move and goes on by the policy, or by an errand till it is over or its time is
    fn run(
        &self,
        mut r: Running,
        (first, mut errand): (Move, Option<Errand>),
        now: &Now,
        seed: u32,
    ) -> f32 {
        let far = errands::LASTS.max(self.of.frames);
        let mut rng = Random::init32(seed ^ 0x5851_f42d);
        let mut stray = Random::init32(seed ^ 0x1b87_3593);
        let from = r.t();
        let (mut last, mut keys) = (now.last, now.keys.to_vec());
        let (mut next, mut told) = (first, now.told.to_vec());
        let (mut row, mut state) = (None::<World>, *now.state);
        let (mut sum, mut left) = (0.0, 1.0);
        let mut late = if now.begun { 0 } else { LATE };
        loop {
            let (t, was) = (r.t(), r.at.q());
            if self.noise.1 > 0.0 {
                let off = crate::spawner::normals(&mut stray).map(|x| x * self.noise.1);
                r.at.shove(self.world, off);
            }
            let long = LONG[next.long] - (LATE - late);
            for (m, of, till) in [(last, &keys, t + late), (next, &told, t + long)] {
                if r.t() < till && !r.over && r.at.dead_at().is_none() && !r.at.drowned() {
                    let presses = core::ptr::eq(of, &told);
                    go(
                        self.judge,
                        &mut r,
                        m,
                        of,
                        till,
                        presses.then_some(now.row.basket.unwrap_or(was)),
                    );
                }
            }
            (last, keys, late) = (next, told, LATE);
            let seen = r.at.row(
                self.world,
                &self.judge.scene,
                row.as_ref().unwrap_or(now.row),
            );
            let mut then = tell(&r.at, &self.judge.scene, &seen);
            if r.sea.is_some() {
                then[10] = 0.0;
            }
            let over = then[10] == 0.0 || r.t() >= self.wave;
            let (worth, g) = paid(&state, &then, over);
            sum += left * worth;
            left *= g;
            if over {
                return sum;
            }
            let on = errand
                .as_mut()
                .and_then(|e| e.next(self.world, &self.judge.scene, &r.at, &seen));
            errand = errand.filter(|_| on.is_some());
            let ends = r.t() - from
                >= if errand.is_some() {
                    far
                } else {
                    self.of.frames
                }
                || r.over
                || r.t() <= t;
            told = bosses(&seen, r.at.q()).iter().map(|s| s.key()).collect();
            let x = see(self.world, self.judge, &r.at, &seen, was, last);
            if ends {
                return sum + left * self.value.say(&x)[0];
            }
            let mut by = || Some(rng.next() as f32 / u32::MAX as f32);
            next = match (on, errand) {
                (Some(m), Some(e)) if self.aims(&e, &seen) => {
                    let y = self.net.say(&self.aimed(&x, m, &e, &seen, r.at.q()));
                    choose(&y, told.len(), &mut by).0
                }
                (Some(m), _) => m,
                (None, _) => choose(&self.net.say(&x), told.len(), &mut by).0,
            };
            (row, state) = (Some(seen), then);
        }
    }
}
