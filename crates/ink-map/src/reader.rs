//! Finds the paint atlas from guest memory and reads it about once a second on a thread of its own, and in between, a present
//! at a time, the floors round the feet as rectangles of it, the nearer the more often, when told where the feet are and the
//! emulator has rectangles.

use crate::guest::{Memory, Read2d, Textures};
use crate::journal::Writer;
use crate::{Chart, Colours, ColumnInk, InkMap};
use alloc::collections::BTreeMap;
use alloc::sync::Arc;
use alloc::vec::Vec;
use anyhow::{Result, bail};
use core::sync::atomic::{AtomicBool, Ordering};
use core::time::Duration;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::thread::JoinHandle;
use std::time::Instant;

/// `main`'s SHA-256 in 11.3.0, the only build these offsets are for
const MAIN_SHA256: &str = "942420a731d52141f97d70baacf7c61ac871de5cebfed44efc39cc70dfcbfd52";
/// The holder of the scene's team colours, from `main`'s base
const TEAM_COLOURS: u64 = 0x605_6160;
/// The holder to the players' colour, and to the Salmonids'
const PLAYERS_COLOUR: u64 = 0x3c8;
const SALMONIDS_COLOUR: u64 = 0x4f4;
/// `PaintMgr`, from `main`'s base
const PAINT_MGR: u64 = 0x60f_b568;
/// `PaintMgr` to `ColPaintMgr`
const COL_MGR: u64 = 0x2c0;
/// `ColPaintMgr` to the atlas's owner
const ATLAS_OWNER: u64 = 0x308;
/// `ColPaintMgr`'s count of surface records, and at 8 bytes on the pointer to their table
const RECORDS: u64 = 0x390;
/// An owner to its `PaintTextureData`
const TEXTURE_DATA: u64 = 0x2b0;
/// `PaintTextureData` to the descriptor of its full paint texture
const COLOR: u64 = 0x2a8;
/// A descriptor's bytes: the offset in its pool, the pool at +8, width and height at +0x30, the NVN format at +0x36
const DESCRIPTOR_BYTES: usize = 0x38;
/// A pool to the guest address of its memory
const POOL_BASE: u64 = 0x100;
/// NVN's `RG8`, and the emulator's name for what it becomes
const NVN_RG8: u16 = 13;
const FORMAT: &str = "R8G8Unorm";
/// At most this many ranges a request: the memory socket's limit is on bytes, this stays well under it
const BATCH: usize = 64;
/// The pool of Salmonids, from `main`'s base, and in it a kind's list: count, capacity, the records, 32 bytes a kind from +8
const SALMONIDS: u64 = 0x607_ff18;
const KIND_LISTS: u64 = 8;
const KIND_LIST_BYTES: u64 = 32;
/// Fish Sticks, among the pool's kinds
const KIND_PILLAR: u64 = 11;
/// A record to its actor's handle (control block, generation), the block to the actor and that generation
const RECORD_HANDLE: u64 = 0x20;
const CONTROL_ACTOR: u64 = 0x80;
/// An actor's lifecycle, active at 4
const ACTOR_LIFECYCLE: u64 = 0x24;
const ACTOR_ACTIVE: i32 = 4;
/// How many times a Fish Stick's paint is asked for in a turn, the socket being busy
const COLUMN_TRIES: u32 = 5;
/// A Fish Stick's actor to its `PaintTextureData`, three pointers down
const COLUMN_PAINT: [u64; 3] = [0x388, 0x380, 0x330];

/// Time between reads of the atlas: 20 MB, which the emulator refuses faster than every 0.85 s
const READ_EVERY: Duration = Duration::from_secs(1);
/// Read the records again this often: they do not change in a job, a stage's other layers may
const CHARTS_EVERY: u32 = 10;
/// A socket that fails is tried again after this
const RETRY_AFTER: Duration = Duration::from_secs(2);
/// Between the rectangles, a present; how many a present, and the most of one: what the emulator gives on consecutive presents
const RECT_EVERY: Duration = Duration::from_millis(16);
const RECTS_A_PRESENT: usize = 1;
const RECT_BYTES: usize = 64 * 1024;
/// With batches, what one present's request may hold: the server's own limit of rectangles, and bytes
const BATCH_RECTS: usize = 64;
const BATCH_BYTES: usize = 768 * 1024;
/// The floors round the feet go by tiles of the world this many units a side, each due again after so many presents by how far
/// it is from the feet in the gun's reaches: within one every present, to two every 4th, to three every 16th, past that the full
/// readings, once a second, so no tile goes more than a second unread
const TILE: f32 = 16.0;
const TIERS: [u32; 3] = [1, 4, 16];
/// While the rectangles run, the full reading this seldom: the emulator's shared 24 MB/s takes 0.85 s to come back after one, and
/// at one a second the rectangles got only what was left in the last tenth of it
const READ_EVERY_WITH_RECTS: Duration = Duration::from_secs(2);

/// The latest reading of the atlas, kept by a thread for as long as this lives
pub struct Reader {
    latest: Arc<Mutex<Option<Arc<InkMap>>>>,
    stop: Arc<AtomicBool>,
    thread: Option<JoinHandle<()>>,
    /// Where to read between full readings: the feet's x and z, and the held gun's reach
    focus: Arc<Mutex<Option<[f32; 3]>>>,
}

impl Reader {
    /// Start reading: a socket not there is tried again, so this never fails
    pub fn start(memory: PathBuf, textures: PathBuf) -> Self {
        Self::start_kept(memory, textures, None)
    }

    /// The same, each reading also put down in a journal at `kept` as the thread makes it ([`crate::Journal`])
    pub fn start_kept(memory: PathBuf, textures: PathBuf, kept: Option<PathBuf>) -> Self {
        let latest = Arc::new(Mutex::new(None));
        let stop = Arc::new(AtomicBool::new(false));
        let focus = Arc::new(Mutex::new(None));
        let thread = {
            let (latest, stop, focus) =
                (Arc::clone(&latest), Arc::clone(&stop), Arc::clone(&focus));
            std::thread::Builder::new()
                .name("ink-map".into())
                .spawn(move || {
                    let mut kept = kept.map(|path| Writer::create(&path));
                    run(&memory, &textures, &latest, &stop, &focus, kept.as_mut())
                })
                .ok()
        };
        Self {
            latest,
            stop,
            thread,
            focus,
        }
    }

    /// Where to read the floors between full readings: round the feet, by the held gun's reach
    pub fn focus(&self, x: f32, z: f32, reach: f32) {
        if let Ok(mut focus) = self.focus.lock() {
            *focus = Some([x, z, reach]);
        }
    }

    /// The latest reading, if there is one. Its `f` says how old it is
    pub fn latest(&self) -> Option<Arc<InkMap>> {
        self.latest.lock().ok()?.clone()
    }
}

impl Drop for Reader {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

/// Sleep unless told to stop: whether to go on
fn pause(stop: &AtomicBool, time: Duration) -> bool {
    let tick = Duration::from_millis(50);
    let mut left = time;
    while !left.is_zero() && !stop.load(Ordering::Relaxed) {
        std::thread::sleep(left.min(tick));
        left = left.saturating_sub(tick);
    }
    !stop.load(Ordering::Relaxed)
}

fn run(
    memory: &Path,
    textures: &Path,
    latest: &Mutex<Option<Arc<InkMap>>>,
    stop: &AtomicBool,
    focus: &Mutex<Option<[f32; 3]>>,
    mut kept: Option<&mut Writer>,
) {
    let mut said = String::new();
    while !stop.load(Ordering::Relaxed) {
        if let Err(error) = follow(memory, textures, latest, stop, focus, kept.as_deref_mut()) {
            // Said once a kind: the sockets come and go with the console
            let text = error.to_string();
            if text != said {
                eprintln!("ink-map: {text}");
                said = text;
            }
        }
        if let Ok(mut map) = latest.lock() {
            *map = None;
        }
        if let Some(kept) = kept.as_deref_mut() {
            kept.none();
        }
        if !pause(stop, RETRY_AFTER) {
            return;
        }
    }
}

/// Read until a socket fails or told to stop
fn follow(
    memory: &Path,
    textures: &Path,
    latest: &Mutex<Option<Arc<InkMap>>>,
    stop: &AtomicBool,
    focus: &Mutex<Option<[f32; 3]>>,
    mut kept: Option<&mut Writer>,
) -> Result<()> {
    let mut memory = Memory::connect(memory)?;
    let mut textures = Textures::connect(textures)?;
    let (base, sha256) = memory.main_module()?;
    if sha256 != MAIN_SHA256 {
        bail!("another build of the game: {sha256}");
    }
    let mut atlas_at = 0;
    let mut charts = Arc::new(Vec::new());
    let mut since_charts = 0;
    let mut spare = Vec::new();
    let mut columns = Vec::new();
    // The last full reading's place, its pixels as patched since, the rectangles of the square still to read (the nearest last), and
    // whether the emulator has rectangles at all
    let mut live: Option<(u64, usize, usize, usize)> = None;
    let mut older_atlas = 0;
    let mut atlas: Vec<u8> = Vec::new();
    let mut before: Vec<u8> = Vec::new();
    let mut pending: Vec<([usize; 2], [usize; 2])> = Vec::new();
    let mut tiles: BTreeMap<(i32, i32), u64> = BTreeMap::new();
    let mut presents: u64 = 0;
    let mut rect_pixels = Vec::new();
    let mut rectangles = true;
    // Several rectangles a request, until an emulator says it has none of that
    let mut batches = true;
    let mut batch: Vec<([usize; 2], [usize; 2])> = Vec::new();
    let mut full_at: Option<Instant> = None;
    loop {
        let focus_now = focus.lock().ok().and_then(|f| *f);
        let every = if rectangles && focus_now.is_some() && live.is_some() {
            READ_EVERY_WITH_RECTS
        } else {
            READ_EVERY
        };
        let due = full_at.is_none_or(|t| t.elapsed() >= every);
        if !due {
            if !pause(stop, RECT_EVERY) {
                return Ok(());
            }
            presents += 1;
            let (Some((address, width, height, index)), Some(focus_now), true) =
                (live, focus_now, rectangles)
            else {
                continue;
            };
            // Every tile due this present in one request, as far as it holds
            if batches {
                batch.clear();
                let mut bytes = 0;
                while batch.len() < BATCH_RECTS {
                    if pending.is_empty()
                        && let Some(map) = latest.lock().ok().and_then(|l| l.clone())
                    {
                        pending = next_tile(&map, focus_now, &mut tiles, presents);
                    }
                    let Some(rect) = pending.last().copied() else {
                        break;
                    };
                    let size = (rect.0[1] - rect.0[0]) * (rect.1[1] - rect.1[0]) * 2;
                    if !batch.is_empty() && bytes + size > BATCH_BYTES {
                        break;
                    }
                    pending.pop();
                    bytes += size;
                    batch.push(rect);
                }
                if batch.is_empty() {
                    continue;
                }
                match textures.read_regions(
                    address,
                    (width, height),
                    &batch,
                    FORMAT,
                    index,
                    &mut rect_pixels,
                )? {
                    Read2d::Pixels { f, .. } if atlas.len() == width * height * 2 => {
                        if let Some(kept) = kept.as_deref_mut() {
                            kept.rects(f, &batch, width, &atlas, &rect_pixels);
                        }
                        let mut at_pixels = 0;
                        for rect in &batch {
                            let line = (rect.0[1] - rect.0[0]) * 2;
                            for row in rect.1[0]..rect.1[1] {
                                let at = (row * width + rect.0[0]) * 2;
                                atlas[at..at + line]
                                    .copy_from_slice(&rect_pixels[at_pixels..at_pixels + line]);
                                at_pixels += line;
                            }
                        }
                        if let Ok(mut l) = latest.lock()
                            && let Some(map) = l.as_ref()
                        {
                            let mut next = map.with_rectangles(f, &atlas, &batch);
                            if let Some(kept) = kept.as_deref_mut() {
                                kept.number(&mut next);
                            }
                            *l = Some(Arc::new(next));
                        }
                    }
                    Read2d::Busy(retry) => {
                        pending.extend(batch.iter().rev().copied());
                        if !pause(stop, retry) {
                            return Ok(());
                        }
                    }
                    // No batches here: one rectangle a present from now on
                    Read2d::Whole | Read2d::Not => {
                        pending.extend(batch.iter().rev().copied());
                        batches = false;
                    }
                    Read2d::Pixels { .. } => {}
                }
                continue;
            }
            for _ in 0..RECTS_A_PRESENT {
                if pending.is_empty()
                    && let Some(map) = latest.lock().ok().and_then(|l| l.clone())
                {
                    pending = next_tile(&map, focus_now, &mut tiles, presents);
                }
                let Some(rect) = pending.pop() else {
                    break;
                };
                match textures.read_region(
                    address,
                    (width, height),
                    rect,
                    FORMAT,
                    index,
                    &mut rect_pixels,
                )? {
                    Read2d::Pixels { f, .. } if atlas.len() == width * height * 2 => {
                        if let Some(kept) = kept.as_deref_mut() {
                            kept.rects(f, &[rect], width, &atlas, &rect_pixels);
                        }
                        let line = (rect.0[1] - rect.0[0]) * 2;
                        for (k, row) in (rect.1[0]..rect.1[1]).enumerate() {
                            let at = (row * width + rect.0[0]) * 2;
                            atlas[at..at + line]
                                .copy_from_slice(&rect_pixels[k * line..(k + 1) * line]);
                        }
                        if let Ok(mut l) = latest.lock()
                            && let Some(map) = l.as_ref()
                        {
                            let mut next = map.with_rectangle(f, &atlas, rect);
                            if let Some(kept) = kept.as_deref_mut() {
                                kept.number(&mut next);
                            }
                            *l = Some(Arc::new(next));
                        }
                    }
                    Read2d::Busy(retry) => {
                        pending.push(rect);
                        if !pause(stop, retry) {
                            return Ok(());
                        }
                        break;
                    }
                    // No rectangles in this emulator, the whole given or a texture of the rectangle's size asked for: the full
                    // readings alone, until the next job's atlas
                    Read2d::Whole | Read2d::Not => {
                        rectangles = false;
                        break;
                    }
                    Read2d::Pixels { .. } => {}
                }
            }
            continue;
        }
        // Between jobs the chain is not there
        let Some(found) = find_atlas(&mut memory, base)? else {
            full_at = Some(Instant::now());
            if !pause(stop, READ_EVERY) {
                return Ok(());
            }
            continue;
        };
        // A job's stage joins its first records some seconds in, on the same atlas
        if found.address != atlas_at
            || since_charts >= CHARTS_EVERY
            || found.records != charts.len()
        {
            charts = Arc::new(read_charts(&mut memory, found.col_mgr)?);
            if found.address != atlas_at {
                rectangles = true;
            }
            atlas_at = found.address;
            since_charts = 0;
        }
        since_charts += 1;
        let atlas_texture = Texture {
            address: found.address,
            width: found.width,
            height: found.height,
        };
        let mut socket = Socket {
            textures: &mut textures,
            stop,
        };
        let active = active_columns(&mut memory, base)?
            .into_iter()
            .map(|(record, data)| Ok((record, read_texture(&mut memory, data)?)))
            .collect::<Result<Vec<_>>>()?;
        let Some((index, answer, read)) =
            full_round(&mut socket, &active, &columns, &atlas_texture, &mut spare)?
        else {
            full_at = Some(Instant::now());
            continue;
        };
        columns = read;
        // Told to stop while the atlas waited its turn
        if let Read2d::Busy(_) = answer {
            return Ok(());
        }
        full_at = Some(Instant::now());
        let Read2d::Pixels { f, t_ns } = answer else {
            continue;
        };
        // The copy before this reading, for the journal once the reading is out: the decisions wait on nothing of it
        if kept.is_some() {
            core::mem::swap(&mut atlas, &mut before);
        }
        atlas.clear();
        atlas.extend_from_slice(&spare);
        live = Some((found.address, found.width, found.height, index));
        pending.clear();
        let mut map = InkMap::new(
            f,
            t_ns,
            found.width,
            found.height,
            core::mem::take(&mut spare),
            Arc::clone(&charts),
        );
        map.columns = columns.clone();
        map.colours = read_colours(&mut memory, base)?;
        // What a rectangle read after this reading's frame keeps its word
        let mut keep = false;
        if let Some(older) = latest.lock().ok().and_then(|l| l.clone())
            && found.address == older_atlas
        {
            map.keep_newer(&older);
            keep = true;
        }
        if let Some(kept) = kept.as_deref_mut() {
            kept.number(&mut map);
        }
        older_atlas = found.address;
        let made = Arc::new(map);
        let old = latest
            .lock()
            .ok()
            .and_then(|mut l| l.replace(Arc::clone(&made)));
        if let Some(kept) = kept.as_deref_mut() {
            kept.full(&made, keep, &before, &atlas);
        }
        drop(made);
        if let Some(pixels) = old.and_then(Arc::into_inner).and_then(InkMap::into_pixels) {
            spare = pixels;
        }
    }
}

/// The tile of the world round the feet most overdue for its tier, marked read now, as the rectangles of the floor charts that meet
/// it, each cut to what one read may take: none while nothing is due
fn next_tile(
    map: &InkMap,
    focus: [f32; 3],
    tiles: &mut BTreeMap<(i32, i32), u64>,
    presents: u64,
) -> Vec<([usize; 2], [usize; 2])> {
    let (x, z, reach) = (focus[0], focus[1], focus[2].max(1.0));
    let far = reach * TIERS.len() as f32;
    let (i0, i1) = (
        ((x - far) / TILE).floor() as i32,
        ((x + far) / TILE).floor() as i32,
    );
    let (j0, j1) = (
        ((z - far) / TILE).floor() as i32,
        ((z + far) / TILE).floor() as i32,
    );
    let mut best: Option<(f32, (i32, i32))> = None;
    for i in i0..=i1 {
        for j in j0..=j1 {
            // How far its nearest point is from the feet, in reaches, says its tier
            let (lx, lz) = (i as f32 * TILE, j as f32 * TILE);
            let dx = (lx - x).max(x - (lx + TILE)).max(0.0);
            let dz = (lz - z).max(z - (lz + TILE)).max(0.0);
            let Some(period) = TIERS.get((dx.hypot(dz) / reach) as usize) else {
                continue;
            };
            let waited = presents - tiles.get(&(i, j)).copied().unwrap_or(0);
            let late = waited as f32 / *period as f32;
            if late >= 1.0 && best.is_none_or(|(b, _)| late > b) {
                best = Some((late, (i, j)));
            }
        }
    }
    let Some((_, tile)) = best else {
        return Vec::new();
    };
    tiles.insert(tile, presents);
    let square = [
        tile.0 as f32 * TILE,
        tile.1 as f32 * TILE,
        (tile.0 + 1) as f32 * TILE,
        (tile.1 + 1) as f32 * TILE,
    ];
    let (width, height) = map.size();
    let mut out = Vec::new();
    for chart in map.charts() {
        let Some((columns, rows)) = chart.rectangle_in(square, width, height) else {
            continue;
        };
        let across = (columns[1] - columns[0]).clamp(1, RECT_BYTES / 2);
        let down = (RECT_BYTES / 2 / across).max(1);
        let mut c = columns[0];
        while c < columns[1] {
            let c1 = (c + across).min(columns[1]);
            let mut r = rows[0];
            while r < rows[1] {
                let r1 = (r + down).min(rows[1]);
                out.push(([c, c1], [r, r1]));
                r = r1;
            }
            c = c1;
        }
    }
    out
}

/// The job's colours of the ink, if the game holds them now
fn read_colours(memory: &mut Memory, base: u64) -> Result<Option<Colours>> {
    let Some(holder) = memory.pointer(base + TEAM_COLOURS)? else {
        return Ok(None);
    };
    let ranges = [PLAYERS_COLOUR, SALMONIDS_COLOUR].map(|at| (holder + at, Colours::TEAM_BYTES));
    let mut teams = memory.read(&ranges)?;
    let (Some(Some(enemy)), Some(Some(ours))) = (teams.pop(), teams.pop()) else {
        return Ok(None);
    };
    Ok(Colours::from_guest(&ours, &enemy))
}

/// The whole reads a full reading makes of the texture socket, apart from the socket itself so that its rules can be put to a
/// test: a texture's live index, a read of all of it, and a wait the socket asks for
pub(crate) trait WholeReads {
    /// The live texture of this place, size and format, as [`Textures::live_index`] finds it
    fn live_index(&mut self, texture: &Texture) -> Result<Option<usize>>;
    /// The whole texture into `pixels`, as [`Textures::read`] reads it
    fn read(&mut self, texture: &Texture, index: usize, pixels: &mut Vec<u8>) -> Result<Read2d>;
    /// Wait so long: whether to go on
    fn wait(&mut self, time: Duration) -> bool;
}

/// The texture socket for [`WholeReads`], with the reader's stop
struct Socket<'a> {
    textures: &'a mut Textures,
    stop: &'a AtomicBool,
}

impl WholeReads for Socket<'_> {
    fn live_index(&mut self, texture: &Texture) -> Result<Option<usize>> {
        self.textures
            .live_index(texture.address, texture.width, texture.height, FORMAT)
    }

    fn read(&mut self, texture: &Texture, index: usize, pixels: &mut Vec<u8>) -> Result<Read2d> {
        self.textures.read(
            texture.address,
            texture.width,
            texture.height,
            FORMAT,
            index,
            pixels,
        )
    }

    fn wait(&mut self, time: Duration) -> bool {
        pause(self.stop, time)
    }
}

/// A full reading's whole reads: the paint of each Fish Stick standing, then the atlas, its live
/// index and its answer, with the columns as read; none while the atlas has no live texture. The
/// atlas is asked again after a busy answer, the columns not: every read over 64 KiB keeps the
/// socket's next read 100 ms off (`ryubing-texture-read.patch`, `WholeReadGapMs`), so a Fish
/// Stick's 270 KB read just before it leaves the atlas busy, and a round begun again with the
/// columns would read them again first, and the atlas never come while one stood. A busy answer
/// comes back only when the wait was told to stop
pub(crate) fn full_round(
    socket: &mut impl WholeReads,
    active: &[(u16, Option<Texture>)],
    last: &[ColumnInk],
    atlas: &Texture,
    pixels: &mut Vec<u8>,
) -> Result<Option<(usize, Read2d, Vec<ColumnInk>)>> {
    let columns = read_columns(socket, active, last)?;
    let Some(index) = socket.live_index(atlas)? else {
        return Ok(None);
    };
    loop {
        let answer = socket.read(atlas, index, pixels)?;
        // Too soon after other reads, another client's, a column's or the rectangles' own: asked
        // again when the emulator says, and no rectangle spends the budget meanwhile, or a full
        // reading never comes
        if let Read2d::Busy(retry) = answer
            && socket.wait(retry)
        {
            continue;
        }
        return Ok(Some((index, answer, columns)));
    }
}

/// The paint of each Fish Stick standing: they have no chart in the atlas (they move, and so paint on an object's texture
/// of their own), so they are read here, a small read beside the atlas, only those active, each by its number and texture
fn read_columns(
    socket: &mut impl WholeReads,
    active: &[(u16, Option<Texture>)],
    last: &[ColumnInk],
) -> Result<Vec<ColumnInk>> {
    let mut columns = Vec::new();
    for (record, texture) in active {
        // Its last reading stands until a read of it goes through: its `f` says how old
        let kept = last.iter().find(|c| c.record == *record);
        let read = match texture {
            Some(texture) => read_column(socket, *record, texture)?,
            None => None,
        };
        columns.extend(read.or_else(|| kept.cloned()));
    }
    Ok(columns)
}

/// One Fish Stick's paint, if the texture socket lets it through: a small read waits for the others' turn a few times
fn read_column(
    socket: &mut impl WholeReads,
    record: u16,
    texture: &Texture,
) -> Result<Option<ColumnInk>> {
    let Some(index) = socket.live_index(texture)? else {
        return Ok(None);
    };
    let mut pixels = Vec::new();
    for _ in 0..COLUMN_TRIES {
        match socket.read(texture, index, &mut pixels)? {
            Read2d::Pixels { f, .. } => {
                return Ok(Some(ColumnInk {
                    record,
                    f,
                    width: texture.width,
                    height: texture.height,
                    pixels,
                }));
            }
            Read2d::Busy(retry) => {
                if !socket.wait(retry) {
                    return Ok(None);
                }
            }
            Read2d::Not | Read2d::Whole => return Ok(None),
        }
    }
    Ok(None)
}

/// Each active Fish Stick's number among the pool's records, as the rows number them, and its `PaintTextureData`
fn active_columns(memory: &mut Memory, base: u64) -> Result<Vec<(u16, u64)>> {
    let Some(pool) = memory.pointer(base + SALMONIDS)? else {
        return Ok(Vec::new());
    };
    let kinds = KIND_PILLAR + 1;
    let Some(Some(lists)) = memory
        .read(&[(pool + KIND_LISTS, (kinds * KIND_LIST_BYTES) as usize)])?
        .pop()
    else {
        return Ok(Vec::new());
    };
    let list_at = |k: u64| (k * KIND_LIST_BYTES) as usize;
    let count = |k: u64| {
        i32::from_le_bytes(
            lists[list_at(k)..list_at(k) + 4]
                .try_into()
                .expect("four bytes"),
        )
        .max(0) as usize
    };
    let first: usize = (0..KIND_PILLAR).map(count).sum();
    let n = count(KIND_PILLAR);
    let list = u64::from_le_bytes(
        lists[list_at(KIND_PILLAR) + 8..list_at(KIND_PILLAR) + 16]
            .try_into()
            .expect("eight bytes"),
    );
    if n == 0 || list == 0 {
        return Ok(Vec::new());
    }
    let Some(Some(records)) = memory.read(&[(list, n * 8)])?.pop() else {
        return Ok(Vec::new());
    };
    let mut out = Vec::new();
    for (i, record) in records.as_chunks::<8>().0.iter().enumerate() {
        let record = u64::from_le_bytes(*record);
        let Some(control) = memory.pointer(record + RECORD_HANDLE)? else {
            continue;
        };
        let Some(actor) = memory.pointer(control + CONTROL_ACTOR)? else {
            continue;
        };
        let Some(Some(lifecycle)) = memory.read(&[(actor + ACTOR_LIFECYCLE, 4)])?.pop() else {
            continue;
        };
        if i32::from_le_bytes(lifecycle.as_slice().try_into()?) != ACTOR_ACTIVE {
            continue;
        }
        let mut at = actor;
        for offset in COLUMN_PAINT {
            let Some(next) = memory.pointer(at + offset)? else {
                at = 0;
                break;
            };
            at = next;
        }
        if at != 0 {
            out.push(((first + i) as u16, at));
        }
    }
    Ok(out)
}

/// Where a `PaintTextureData`'s full paint texture is, and its size: none unless the game holds it as RG8
fn read_texture(memory: &mut Memory, data: u64) -> Result<Option<Texture>> {
    let Some(Some(descriptor)) = memory.read(&[(data + COLOR, DESCRIPTOR_BYTES)])?.pop() else {
        return Ok(None);
    };
    let u16_at = |at: usize| u16::from_le_bytes([descriptor[at], descriptor[at + 1]]);
    if u16_at(0x36) != NVN_RG8 {
        return Ok(None);
    }
    let in_pool = u64::from(u32::from_le_bytes(descriptor[..4].try_into()?));
    let pool = u64::from_le_bytes(descriptor[8..16].try_into()?);
    let Some(memory_at) = memory.pointer(pool + POOL_BASE)? else {
        return Ok(None);
    };
    Ok(Some(Texture {
        address: memory_at + in_pool,
        width: usize::from(u16_at(0x30)),
        height: usize::from(u16_at(0x32)),
    }))
}

/// A paint texture in guest memory
#[derive(Clone, Copy)]
pub(crate) struct Texture {
    pub(crate) address: u64,
    pub(crate) width: usize,
    pub(crate) height: usize,
}

struct Atlas {
    col_mgr: u64,
    /// How many surface records its manager holds
    records: usize,
    address: u64,
    width: usize,
    height: usize,
}

fn find_atlas(memory: &mut Memory, base: u64) -> Result<Option<Atlas>> {
    let Some(manager) = memory.pointer(base + PAINT_MGR)? else {
        return Ok(None);
    };
    let Some(col_mgr) = memory.pointer(manager + COL_MGR)? else {
        return Ok(None);
    };
    let Some(Some(count)) = memory.read(&[(col_mgr + RECORDS, 4)])?.pop() else {
        return Ok(None);
    };
    let records = i32::from_le_bytes(count.as_slice().try_into()?).max(0) as usize;
    let Some(owner) = memory.pointer(col_mgr + ATLAS_OWNER)? else {
        return Ok(None);
    };
    let Some(data) = memory.pointer(owner + TEXTURE_DATA)? else {
        return Ok(None);
    };
    let Some(texture) = read_texture(memory, data)? else {
        return Ok(None);
    };
    Ok(Some(Atlas {
        col_mgr,
        records,
        address: texture.address,
        width: texture.width,
        height: texture.height,
    }))
}

/// Every surface record of the atlas's manager
fn read_charts(memory: &mut Memory, col_mgr: u64) -> Result<Vec<Chart>> {
    let Some(Some(head)) = memory.read(&[(col_mgr + RECORDS, 16)])?.pop() else {
        return Ok(Vec::new());
    };
    let count = i32::from_le_bytes(head[..4].try_into()?).max(0) as usize;
    let table = u64::from_le_bytes(head[8..].try_into()?);
    if count == 0 || table == 0 {
        return Ok(Vec::new());
    }
    let Some(Some(pointers)) = memory.read(&[(table, count * 8)])?.pop() else {
        return Ok(Vec::new());
    };
    let pointers: Vec<u64> = pointers
        .as_chunks::<8>()
        .0
        .iter()
        .map(|b| u64::from_le_bytes(*b))
        .collect();
    let mut charts = Vec::with_capacity(count);
    for batch in pointers.chunks(BATCH) {
        let asked: Vec<(u64, usize)> = batch.iter().map(|p| (*p, Chart::RECORD_BYTES)).collect();
        let records = memory.read(&asked)?;
        let affines: Vec<(u64, usize)> = records
            .iter()
            .map(|r| {
                let at = Chart::RECORD_AFFINE;
                let pointer = r.as_ref().map_or(0, |r| {
                    u64::from_le_bytes(r[at..at + 8].try_into().expect("eight bytes"))
                });
                (pointer, Chart::AFFINE_BYTES)
            })
            .collect();
        let transforms = memory.read(&affines)?;
        for (record, transform) in records.iter().zip(&transforms) {
            if let (Some(record), Some(transform)) = (record, transform) {
                charts.push(Chart::from_guest(record, transform));
            }
        }
    }
    Ok(charts)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The texture socket's rules as `ryubing-texture-read.patch` keeps them, on a clock of its own: every read keeps the next one
    /// off by its bytes at the shared rate, a whole read over 64 KiB by 100 ms at the least, and a read asked too soon is busy for
    /// what is left
    struct Budget {
        now_us: u64,
        next_us: u64,
        until_us: u64,
        reads: Vec<(u64, u64)>,
    }

    const BYTES_PER_SECOND: u64 = 24_000_000;
    const SMALL_WHOLE: u64 = 64 * 1024;
    const WHOLE_GAP_US: u64 = 100_000;

    impl WholeReads for Budget {
        fn live_index(&mut self, _: &Texture) -> Result<Option<usize>> {
            Ok(Some(0))
        }

        fn read(&mut self, texture: &Texture, _: usize, pixels: &mut Vec<u8>) -> Result<Read2d> {
            if self.now_us < self.next_us {
                let left = (self.next_us - self.now_us).div_ceil(1000);
                return Ok(Read2d::Busy(Duration::from_millis(left)));
            }
            let bytes = (texture.width * texture.height * 2) as u64;
            let mut gap = bytes * 1_000_000 / BYTES_PER_SECOND;
            if bytes > SMALL_WHOLE {
                gap = gap.max(WHOLE_GAP_US);
            }
            self.next_us = self.now_us + gap;
            self.reads.push((texture.address, self.now_us));
            pixels.resize(bytes as usize, 0);
            Ok(Read2d::Pixels {
                f: self.now_us / 16_667,
                t_ns: self.now_us * 1000,
            })
        }

        fn wait(&mut self, time: Duration) -> bool {
            self.now_us += time.as_micros() as u64;
            self.now_us < self.until_us
        }
    }

    #[test]
    fn a_fish_stick_standing_leaves_the_atlas_its_reading_every_round() {
        // The game's atlas and a Fish Stick's object paint, 184 by 736
        let atlas = Texture {
            address: 0x1000,
            width: 3200,
            height: 3200,
        };
        let column = Texture {
            address: 0x2000,
            width: 184,
            height: 736,
        };
        let mut socket = Budget {
            now_us: 0,
            next_us: 0,
            until_us: 10_000_000,
            reads: Vec::new(),
        };
        let mut pixels = Vec::new();
        let mut columns = Vec::new();
        // A round a second, as the reader's full readings go while the rectangles run, for 6 s
        for round in 0..6_u64 {
            socket.now_us = socket.now_us.max(round * 1_000_000);
            let active = [(17_u16, Some(column))];
            let (_, answer, read) = full_round(&mut socket, &active, &columns, &atlas, &mut pixels)
                .unwrap()
                .expect("a live atlas");
            columns = read;
            let Read2d::Pixels { .. } = answer else {
                panic!("round {round}: no atlas, reads {:?}", socket.reads);
            };
            assert_eq!(pixels.len(), 3200 * 3200 * 2);
            assert_eq!(columns.len(), 1, "round {round}: the Fish Stick's paint");
        }
        let atlas_reads: Vec<u64> = socket
            .reads
            .iter()
            .filter(|r| r.0 == atlas.address)
            .map(|r| r.1)
            .collect();
        assert_eq!(atlas_reads.len(), 6, "{:?}", socket.reads);
        // Each a column's gap after the Fish Stick's read, not a round later
        for (k, at) in atlas_reads.iter().enumerate() {
            assert!(
                *at < k as u64 * 1_000_000 + 1_000_000,
                "round {k} read the atlas at {at} us"
            );
        }
    }
}
