//! A job's readings of the map kept beside its rows (`ink.bin`), so that a job played again away from the game has the map
//! its decisions had: [`Writer`] on the reader's thread puts down each reading as what changed in the reader's copy of the
//! atlas and in the Fish Sticks' paint, and [`Journal`] makes the same readings again by the same steps, numbered as the
//! reader numbered them ([`InkMap::n`]).
//!
//! The file: `GBINK` and a version byte, then entries, each a tag byte and its fields, little-endian:
//! - 0, none: the reader lost its sockets and the map is gone, its copies with it.
//! - 1, a full reading: `f` u64, `t_ns` u64, width and height u32; 1 and the charts (u32 count, 21 `f32` each) when they are
//!   new, else 0; 1 and the colours (6 bytes) or 0; 1 when the cells read since the reading before keep their word, else 0;
//!   the Fish Sticks (u16 count; each its record u16, `f` u64, width and height u32 and its runs against its last reading);
//!   the atlas's runs against the reader's copy.
//! - 2, rectangles read again: `f` u64, their count u16, each columns and rows from and to as u16 (the game's descriptor holds
//!   the atlas's size as u16), then the runs against the reader's copy. A reading follows only while there is one to read
//!   them into.
//!
//! Past [`MOST_BYTES`] nothing more is put down: what a job played again asks for past that has no map.
//!
//! Runs: a u32 count, each an offset u32, a length u16 and that many bytes. Against a copy of another size, the copy is
//! zeros of the new size.

use crate::{Chart, Colours, ColumnInk, InkMap};
use alloc::sync::Arc;
use alloc::vec::Vec;
use anyhow::{Context, Result, bail};
use std::fs::File;
use std::io::{BufReader, BufWriter, Read, Write};
use std::path::Path;

const MAGIC: &[u8; 5] = b"GBINK";
const VERSION: u8 = 1;
const NONE: u8 = 0;
const FULL: u8 = 1;
const RECTS: u8 = 2;
/// Bytes alike between two changes that are taken into one run: a run's head costs six
const RUN_GAP: usize = 8;
/// The most a journal takes, bytes: a job is capped at 20 minutes, and its rows take some 5 MB in 3
pub(crate) const MOST_BYTES: u64 = 256 << 20;

/// The changed bytes of `new` against `old` of the same length, from `offset` in the whole, as runs
fn runs_of(old: &[u8], new: &[u8], offset: usize, out: &mut Vec<u8>, count: &mut u32) {
    let mut i = 0;
    let n = new.len();
    while i < n {
        if old[i] == new[i] {
            i += 1;
            continue;
        }
        let start = i;
        let mut end = i + 1;
        let mut j = end;
        while j < n && j - start < usize::from(u16::MAX) {
            if old[j] != new[j] {
                end = j + 1;
            } else if j - end >= RUN_GAP {
                break;
            }
            j += 1;
        }
        out.extend_from_slice(&((offset + start) as u32).to_le_bytes());
        out.extend_from_slice(&((end - start) as u16).to_le_bytes());
        out.extend_from_slice(&new[start..end]);
        *count += 1;
        i = end;
    }
}

/// `new`'s runs against `old`, or against zeros where `old` is not its size, counted
fn all_runs(old: &[u8], new: &[u8]) -> Vec<u8> {
    let mut body = Vec::new();
    let mut count = 0;
    if old.len() == new.len() {
        runs_of(old, new, 0, &mut body, &mut count);
    } else {
        runs_of(&alloc::vec![0; new.len()], new, 0, &mut body, &mut count);
    }
    let mut out = count.to_le_bytes().to_vec();
    out.extend_from_slice(&body);
    out
}

/// Puts the reader's readings down as it makes them, on its own thread: a write that fails stops the writing, and the reader
/// reads on
pub struct Writer {
    file: Option<BufWriter<File>>,
    /// The charts last put down
    charts: Option<Arc<Vec<Chart>>>,
    /// The Fish Sticks' paint as last put down
    columns: Vec<ColumnInk>,
    /// The reader's count of its readings
    n: u64,
    /// Bytes put down
    bytes: u64,
}

impl Writer {
    pub(crate) fn create(path: &Path) -> Self {
        let file = File::create(path).ok().and_then(|f| {
            let mut w = BufWriter::new(f);
            w.write_all(MAGIC).ok()?;
            w.write_all(&[VERSION]).ok()?;
            Some(w)
        });
        Self {
            file,
            charts: None,
            columns: Vec::new(),
            n: 0,
            bytes: 0,
        }
    }

    fn put(&mut self, bytes: &[u8]) {
        self.bytes += bytes.len() as u64;
        if self.bytes > MOST_BYTES {
            self.file = None;
        }
        if let Some(file) = self.file.as_mut()
            && file.write_all(bytes).is_err()
        {
            self.file = None;
        }
    }

    /// One reading alone in a file of its own, `atlas` the reader's copy as of it ([`Journal::atlas`])
    pub fn keep(path: &Path, map: &InkMap, atlas: &[u8]) {
        Self::create(path).full(map, false, &[], atlas);
    }

    /// The map gone, and the reader's copies with it
    pub(crate) fn none(&mut self) {
        self.put(&[NONE]);
        self.charts = None;
        self.columns.clear();
    }

    /// A full reading made into `map`, numbered and given out already ([`Writer::number`]): its atlas `read` against the
    /// reader's copy before it took it, and whether the cells read since the reading before kept their word
    pub(crate) fn full(&mut self, map: &InkMap, keep: bool, copy: &[u8], read: &[u8]) {
        if self.file.is_none() {
            return;
        }
        let mut out = alloc::vec![FULL];
        out.extend_from_slice(&map.f.to_le_bytes());
        out.extend_from_slice(&map.t_ns.to_le_bytes());
        out.extend_from_slice(&(map.width as u32).to_le_bytes());
        out.extend_from_slice(&(map.height as u32).to_le_bytes());
        if self
            .charts
            .as_ref()
            .is_some_and(|c| Arc::ptr_eq(c, &map.charts))
        {
            out.push(0);
        } else {
            out.push(1);
            out.extend_from_slice(&(map.charts.len() as u32).to_le_bytes());
            for chart in map.charts.iter() {
                for w in chart.words() {
                    out.extend_from_slice(&w.to_le_bytes());
                }
            }
            self.charts = Some(Arc::clone(&map.charts));
        }
        match map.colours {
            Some(c) => {
                out.push(1);
                out.extend_from_slice(&c.ours);
                out.extend_from_slice(&c.enemy);
            }
            None => out.push(0),
        }
        out.push(u8::from(keep));
        out.extend_from_slice(&(map.columns.len() as u16).to_le_bytes());
        for c in &map.columns {
            out.extend_from_slice(&c.record.to_le_bytes());
            out.extend_from_slice(&c.f.to_le_bytes());
            out.extend_from_slice(&(c.width as u32).to_le_bytes());
            out.extend_from_slice(&(c.height as u32).to_le_bytes());
            let last = self.columns.iter().find(|l| l.record == c.record);
            out.extend_from_slice(&all_runs(
                last.map_or(&[][..], |l| &l.pixels[..]),
                &c.pixels,
            ));
        }
        self.columns = map.columns.clone();
        out.extend_from_slice(&all_runs(copy, read));
        self.put(&out);
    }

    /// Rectangles of the atlas read at a frame into `pixels`, one after another, row by row, before the reader's copy takes them
    pub(crate) fn rects(
        &mut self,
        f: u64,
        rects: &[([usize; 2], [usize; 2])],
        width: usize,
        copy: &[u8],
        pixels: &[u8],
    ) {
        if self.file.is_none() {
            return;
        }
        let mut out = alloc::vec![RECTS];
        out.extend_from_slice(&f.to_le_bytes());
        out.extend_from_slice(&(rects.len() as u16).to_le_bytes());
        for r in rects {
            for v in [r.0[0], r.0[1], r.1[0], r.1[1]] {
                out.extend_from_slice(&(v as u16).to_le_bytes());
            }
        }
        let (mut body, mut count) = (Vec::new(), 0);
        let mut at_pixels = 0;
        for r in rects {
            let line = (r.0[1] - r.0[0]) * 2;
            for row in r.1[0]..r.1[1] {
                let at = (row * width + r.0[0]) * 2;
                runs_of(
                    &copy[at..at + line],
                    &pixels[at_pixels..at_pixels + line],
                    at,
                    &mut body,
                    &mut count,
                );
                at_pixels += line;
            }
        }
        out.extend_from_slice(&count.to_le_bytes());
        out.extend_from_slice(&body);
        self.put(&out);
    }

    /// A reading about to be given out, full or of rectangles: numbers it
    pub(crate) fn number(&mut self, map: &mut InkMap) {
        self.n += 1;
        map.n = self.n;
    }
}

/// A job's kept readings, made again in order for a job played away from the game
pub struct Journal {
    file: BufReader<File>,
    /// The latest reading made, as the reader had it
    current: Option<Arc<InkMap>>,
    /// The reader's copy of the atlas, the charts and the Fish Sticks' paint
    atlas: Vec<u8>,
    charts: Arc<Vec<Chart>>,
    columns: Vec<ColumnInk>,
    n: u64,
    /// The file is read to its end, or to what could not be read
    ended: bool,
}

impl Journal {
    /// A job's journal, none if it has none
    pub fn open(path: &Path) -> Result<Option<Self>> {
        let Ok(file) = File::open(path) else {
            return Ok(None);
        };
        let mut file = BufReader::new(file);
        let mut head = [0_u8; 6];
        file.read_exact(&mut head)
            .with_context(|| format!("reading {}", path.display()))?;
        if &head[..5] != MAGIC || head[5] != VERSION {
            bail!("{} is no journal of this version", path.display());
        }
        Ok(Some(Self {
            file,
            current: None,
            atlas: Vec::new(),
            charts: Arc::new(Vec::new()),
            columns: Vec::new(),
            n: 0,
            ended: false,
        }))
    }

    /// The reader's copy of the atlas as of the latest reading made: a rectangle read again is in it, where the reading's own
    /// texels stay its full reading's
    pub fn atlas(&self) -> &[u8] {
        &self.atlas
    }

    /// The reading the reader had numbered `n`, the readings before it made on the way; the latest made if the journal ends
    /// first, and none for one passed
    pub fn at(&mut self, n: u64) -> Option<Arc<InkMap>> {
        while !self.ended && self.current.as_ref().is_none_or(|m| m.n < n) {
            if self.next().is_err() {
                self.ended = true;
            }
        }
        self.current.clone().filter(|m| m.n == n)
    }

    fn bytes<const N: usize>(&mut self) -> Result<[u8; N]> {
        let mut b = [0_u8; N];
        self.file.read_exact(&mut b)?;
        Ok(b)
    }

    fn u16(&mut self) -> Result<u16> {
        Ok(u16::from_le_bytes(self.bytes()?))
    }

    fn u32(&mut self) -> Result<u32> {
        Ok(u32::from_le_bytes(self.bytes()?))
    }

    fn u64(&mut self) -> Result<u64> {
        Ok(u64::from_le_bytes(self.bytes()?))
    }

    /// Runs onto `into`
    fn apply_runs(&mut self, into: &mut [u8]) -> Result<()> {
        for _ in 0..self.u32()? {
            let at = self.u32()? as usize;
            let len = usize::from(self.u16()?);
            let Some(to) = into.get_mut(at..at + len) else {
                bail!("a run past its texture");
            };
            self.file.read_exact(to)?;
        }
        Ok(())
    }

    /// Make the next entry's reading
    fn next(&mut self) -> Result<()> {
        let [tag] = self.bytes()?;
        match tag {
            NONE => {
                self.current = None;
                self.atlas.clear();
                self.charts = Arc::new(Vec::new());
                self.columns.clear();
            }
            FULL => {
                let (f, t_ns) = (self.u64()?, self.u64()?);
                let (width, height) = (self.u32()? as usize, self.u32()? as usize);
                if self.bytes::<1>()?[0] == 1 {
                    let mut charts = Vec::new();
                    for _ in 0..self.u32()? {
                        let mut words = [0.0_f32; Chart::WORDS];
                        for w in &mut words {
                            *w = f32::from_le_bytes(self.bytes()?);
                        }
                        charts.push(Chart::from_words(&words));
                    }
                    self.charts = Arc::new(charts);
                }
                let colours = if self.bytes::<1>()?[0] == 1 {
                    let [a, b, c, d, e, g] = self.bytes::<6>()?;
                    Some(Colours {
                        ours: [a, b, c],
                        enemy: [d, e, g],
                    })
                } else {
                    None
                };
                let keep = self.bytes::<1>()?[0] == 1;
                let mut columns = Vec::new();
                for _ in 0..self.u16()? {
                    let record = self.u16()?;
                    let cf = self.u64()?;
                    let (cw, ch) = (self.u32()? as usize, self.u32()? as usize);
                    let mut pixels = self
                        .columns
                        .iter()
                        .find(|l| l.record == record)
                        .map(|l| l.pixels.clone())
                        .filter(|p| p.len() == cw * ch * 2)
                        .unwrap_or_else(|| alloc::vec![0; cw * ch * 2]);
                    self.apply_runs(&mut pixels)?;
                    columns.push(ColumnInk {
                        record,
                        f: cf,
                        width: cw,
                        height: ch,
                        pixels,
                    });
                }
                if self.atlas.len() != width * height * 2 {
                    self.atlas = alloc::vec![0; width * height * 2];
                }
                let mut atlas = core::mem::take(&mut self.atlas);
                let applied = self.apply_runs(&mut atlas);
                self.atlas = atlas;
                applied?;
                let mut map = InkMap::new(
                    f,
                    t_ns,
                    width,
                    height,
                    self.atlas.clone(),
                    Arc::clone(&self.charts),
                );
                map.columns = columns.clone();
                map.colours = colours;
                if keep && let Some(older) = self.current.as_ref() {
                    map.keep_newer(older);
                }
                self.columns = columns;
                self.n += 1;
                map.n = self.n;
                self.current = Some(Arc::new(map));
            }
            RECTS => {
                let f = self.u64()?;
                let mut rects = Vec::new();
                for _ in 0..self.u16()? {
                    let (c0, c1, r0, r1) = (self.u16()?, self.u16()?, self.u16()?, self.u16()?);
                    rects.push(([c0 as usize, c1 as usize], [r0 as usize, r1 as usize]));
                }
                let mut atlas = core::mem::take(&mut self.atlas);
                let applied = self.apply_runs(&mut atlas);
                self.atlas = atlas;
                applied?;
                if let Some(map) = self.current.as_ref() {
                    let mut next = map.with_rectangles(f, &self.atlas, &rects);
                    self.n += 1;
                    next.n = self.n;
                    self.current = Some(Arc::new(next));
                }
            }
            _ => bail!("an entry of no kind"),
        }
        Ok(())
    }
}
