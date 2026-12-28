//! The policy's net: one part scores the ways to go by the ground they lead over, another the
//! bosses by what is known of each. AgentZero's `rl.waves.sets` trains it and writes the file.

use super::*;
use anyhow::{Context, Result, ensure};

/// The file's first word
const MAGIC: [u8; 4] = *b"SETS";

/// The things: where they begin in the page, how many, how long each
const KINDS: [(usize, usize, usize); 5] = [
    (ME + WAYS * WAY, LESSERS, LESSER),
    (ME + WAYS * WAY + LESSERS * LESSER, BOSSES, BOSS),
    (
        ME + WAYS * WAY + LESSERS * LESSER + BOSSES * BOSS,
        THINGS,
        THING,
    ),
    (
        ME + WAYS * WAY + LESSERS * LESSER + BOSSES * BOSS + THINGS * THING,
        LANDS,
        LAND,
    ),
    (
        ME + WAYS * WAY + LESSERS * LESSER + BOSSES * BOSS + THINGS * THING + LANDS * LAND,
        EGGS,
        EGG,
    ),
];

/// A plain layer, its weights by input
struct Layer {
    i: usize,
    o: usize,
    w: Vec<f32>,
    b: Vec<f32>,
}

impl Layer {
    fn of(&self, x: &[f32]) -> Vec<f32> {
        debug_assert_eq!(x.len(), self.i);
        let mut y = self.b.clone();
        for (x, w) in x.iter().zip(self.w.chunks_exact(self.o)) {
            if *x != 0.0 {
                y.iter_mut().zip(w).for_each(|(y, w)| *y += x * w);
            }
        }
        y
    }

    fn up(&self, x: &[f32]) -> Vec<f32> {
        let mut y = self.of(x);
        y.iter_mut().for_each(|v| *v = v.max(0.0));
        y
    }
}

pub(crate) struct Net {
    kinds: Vec<[Layer; 2]>,
    trunk: [Layer; 2],
    heads: Layer,
    /// A way's own share of its score, and a boss's score; none in a value's net
    way: Option<[Layer; 3]>,
    boss: Option<[Layer; 2]>,
    /// Whether it knows a goal ([`GOAL`]), and how much a policy's goes by the goal's advice: the way, a stay, a refill, the gun
    goals: bool,
    goal: Option<Layer>,
}

impl Net {
    /// A net's file: [`MAGIC`], whether it is a policy's (u32), then the layers in the struct's order, each its inputs and outputs (u32), its weights
    /// by input and its biases (f32). `policy`: the one that is asked for, else a value's
    pub(super) fn read(path: &str, policy: bool) -> Result<Self> {
        let b = std::fs::read(path).with_context(|| path.to_string())?;
        ensure!(b.starts_with(&MAGIC), "{path}: no net");
        let mut words = b[4..].as_chunks().0.iter().copied();
        let is = words.next().map(u32::from_le_bytes).context("no net")? == 1;
        ensure!(
            is == policy,
            "{path}: {}",
            if is {
                "a policy's net"
            } else {
                "a value's net"
            }
        );
        let mut layer = || -> Result<Layer> {
            let mut size = || {
                words
                    .next()
                    .map(|w| u32::from_le_bytes(w) as usize)
                    .context("a layer's size")
            };
            let (i, o) = (size()?, size()?);
            let mut some = |n: usize| {
                words
                    .by_ref()
                    .take(n)
                    .map(f32::from_le_bytes)
                    .collect::<Vec<_>>()
            };
            let (w, b) = (some(i * o), some(o));
            ensure!(b.len() == o, "a net cut short");
            Ok(Layer { i, o, w, b })
        };
        let kinds = KINDS
            .iter()
            .map(|_| Ok([layer()?, layer()?]))
            .collect::<Result<Vec<_>>>()?;
        let mut net = Self {
            kinds,
            trunk: [layer()?, layer()?],
            heads: layer()?,
            way: policy
                .then(|| anyhow::Ok([layer()?, layer()?, layer()?]))
                .transpose()?,
            boss: policy
                .then(|| anyhow::Ok([layer()?, layer()?]))
                .transpose()?,
            goals: false,
            goal: None,
        };
        let page = ME + WAYS * WAY + WAVE + 2 * net.kinds.iter().map(|k| k[1].o).sum::<usize>();
        net.goals = net.trunk[0].i == page + GOAL;
        ensure!(
            net.goals || net.trunk[0].i == page,
            "a net of another page: {} for {page}",
            net.trunk[0].i
        );
        net.goal = (net.goals && policy).then(&mut layer).transpose()?;
        for (k, (_, _, long)) in net.kinds.iter().zip(KINDS) {
            ensure!(k[0].i == long, "a net of another page");
        }
        let plain = ACTS + GUNS - BOSSES + LONGS;
        ensure!(
            if policy {
                [plain, plain + 1].contains(&net.heads.o)
            } else {
                net.heads.o == 1
            },
            "a net of {} heads",
            net.heads.o
        );
        Ok(net)
    }

    /// Whether it can be given a boss to kill
    pub(super) fn aims(&self) -> bool {
        self.goals
    }

    /// The scores of what the feet, the gun and the clock can be told, or the one value
    pub(super) fn say(&self, x: &[f32]) -> Vec<f32> {
        let own = ME + WAYS * WAY;
        let mut page = x[..own].to_vec();
        page.extend(&x[SEES - WAVE..SEES]);
        let mut said = Vec::with_capacity(BOSSES);
        for (n, ((from, many, long), [first, then])) in KINDS.iter().zip(&self.kinds).enumerate() {
            let (mut most, mut sum) = (vec![0.0f32; then.o], vec![0.0f32; then.o]);
            for one in x[*from..][..many * long].chunks_exact(*long) {
                if one.iter().all(|v| *v == 0.0) {
                    break;
                }
                let e = then.up(&first.up(one));
                most.iter_mut().zip(&e).for_each(|(a, b)| *a = a.max(*b));
                sum.iter_mut().zip(&e).for_each(|(a, b)| *a += 0.25 * b);
                if n == 1 {
                    said.push(e);
                }
            }
            page.extend(most);
            page.extend(sum);
        }
        let none = [0.0; GOAL];
        let goal = x.get(SEES..SEES + GOAL).unwrap_or(&none);
        if self.goals {
            page.extend(goal);
        }
        let h = self.trunk[1].up(&self.trunk[0].up(&page));
        let heads = self.heads.of(&h);
        let (Some(way), Some(boss)) = (&self.way, &self.boss) else {
            return heads;
        };
        let mut out = heads[..ACTS + GUNS - BOSSES].to_vec();
        let told = way[0].of(&h);
        for k in 0..WAYS {
            let mut three = [0.0f32; 3 * WAY];
            for (j, to) in three.as_chunks_mut::<WAY>().0.iter_mut().enumerate() {
                to.copy_from_slice(&x[ME + (k + WAYS + j - 1) % WAYS * WAY..][..WAY]);
            }
            let mut y = way[1].of(&three);
            y.iter_mut()
                .zip(&told)
                .for_each(|(y, t)| *y = (*y + t).max(0.0));
            out[1 + k] += way[2].of(&y)[0];
        }
        for k in 0..BOSSES {
            out.push(said.get(k).map_or(0.0, |e| {
                boss[1].of(&boss[0].up(&[&e[..], &h[..]].concat()))[0]
            }));
        }
        if let Some(by) = &self.goal {
            let by = by.of(&h);
            for k in 0..WAYS {
                let (s, c) = (k as f32 * core::f32::consts::TAU / WAYS as f32).sin_cos();
                out[1 + k] += by[0] * (s * goal[6] + c * goal[7]);
            }
            out[0] += by[1] * goal[8];
            out[1 + WAYS] += by[2] * goal[9];
            (0..BOSSES).for_each(|k| out[ACTS + 3 + k] += by[3] * goal[10] * goal[1 + k]);
        }
        out.extend(&heads[ACTS + GUNS - BOSSES..]);
        // The special, where one can be pressed
        if out.len() > HEADS && x[SEES - 1] < 0.5 {
            out[HEADS] = -1e9;
        }
        out
    }
}
