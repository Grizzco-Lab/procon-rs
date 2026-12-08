//! The Game map's ink: the game's own paint map ([`ink_map`]), read through the emulator's texture socket
//! (`[video] texture_socket`) only while a page asks, as the runs of its grid.

use crate::studio::video::mono_ns;
use alloc::sync::Arc;
use core::sync::atomic::{AtomicU64, Ordering};
use core::time::Duration;
use ink_map::{Owner, Reader};
use serde_json::{Value, json};
use std::path::PathBuf;
use std::sync::Mutex;

/// The reader stops this long after the last asking
const IDLE_AFTER_NS: u64 = 5_000_000_000;
/// How often that is looked at
const IDLE_CHECK: Duration = Duration::from_secs(1);

/// What the page asks of the ink
pub struct InkLayer {
    memory: PathBuf,
    textures: PathBuf,
    reader: Mutex<Option<Reader>>,
    asked_ns: AtomicU64,
}

/// `[start, length, start, length, ...]` of the cells a side holds
fn runs(cells: &[Owner], side: Owner) -> Vec<usize> {
    let mut out = Vec::new();
    let mut from = None;
    for (i, cell) in cells.iter().enumerate() {
        match (*cell == side, from) {
            (true, None) => from = Some(i),
            (false, Some(start)) => {
                out.extend([start, i - start]);
                from = None;
            }
            _ => {}
        }
    }
    if let Some(start) = from {
        out.extend([start, cells.len() - start]);
    }
    out
}

impl InkLayer {
    /// A layer over the two sockets; nothing is read until a page asks
    pub fn new(memory: PathBuf, textures: PathBuf) -> Arc<Self> {
        let layer = Arc::new(Self {
            memory,
            textures,
            reader: Mutex::new(None),
            asked_ns: AtomicU64::new(0),
        });
        let watching = Arc::clone(&layer);
        std::thread::Builder::new()
            .name("ink-layer".into())
            .spawn(move || watching.stop_when_idle())
            .expect("a thread for the ink layer");
        layer
    }

    fn stop_when_idle(&self) {
        loop {
            std::thread::sleep(IDLE_CHECK);
            if mono_ns().saturating_sub(self.asked_ns.load(Ordering::Relaxed)) > IDLE_AFTER_NS {
                let idle = self.lock().take();
                drop(idle);
            }
        }
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, Option<Reader>> {
        self.reader.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// The latest reading unless it is frame `since`: `f`, its age, the grid's side and half its width in world units,
    /// the job's `colours` when the game holds them, the runs of `ours` and `enemy` over cells by z then x. `{"same": true}` for the one the page has, `{"none": true}`
    /// while there is none
    pub fn view(&self, since: Option<u64>) -> Value {
        self.asked_ns.store(mono_ns(), Ordering::Relaxed);
        let map = self
            .lock()
            .get_or_insert_with(|| Reader::start(self.memory.clone(), self.textures.clone()))
            .latest();
        let Some(map) = map else {
            return json!({"none": true});
        };
        if since == Some(map.f) {
            return json!({"same": true});
        }
        let (side, half, cells) = map.grid();
        json!({
            "f": map.f,
            "age_ms": mono_ns().saturating_sub(map.t_ns) / 1_000_000,
            "side": side,
            "half": half,
            "colours": map.colours.map(|c| json!({"ours": c.ours, "enemy": c.enemy})),
            "ours": runs(cells, Owner::Ours),
            "enemy": runs(cells, Owner::Enemy),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn runs_cover_a_side_to_the_end() {
        let (o, e, b) = (Owner::Ours, Owner::Enemy, Owner::Bare);
        assert_eq!(runs(&[o, o, b, e, o], o), [0, 2, 4, 1]);
        assert_eq!(runs(&[o, o, b, e, o], e), [3, 1]);
        assert_eq!(runs(&[b], o), [0_usize; 0]);
    }
}
