//! HLS made on demand from a Matroska file, for the browsers that play H.264
//! in Matroska badly: WebKit, so every browser on an iPad, where a recording
//! plays a second or two, then stands still a second or two while the time
//! runs on. Chrome plays the file as it is (`GET video`).
//!
//! Nothing is copied or written: the playlist ([`playlist`]) cuts the file
//! into segments of about [`TARGET_S`] that start at its keyframes, read
//! from its own index, the Matroska Cues ([`read_index`]: the head of the
//! file and the Cues element, a few reads whatever its length), and each
//! segment is made by ffmpeg when the player asks for it ([`make_segment`]):
//! an MPEG-TS of the picture copied from that keyframe to the next segment's
//! and the sound in AAC on one grid of frames for the whole file, so the
//! segments join without a gap or an overlap, kept in memory a while
//! ([`Hls`]). A 12-hour file costs what a 7-minute one does, and a seek one
//! segment. A file still being recorded has no Cues yet and gets no
//! playlist.

use alloc::collections::VecDeque;
use alloc::sync::Arc;
use anyhow::{Context, Result, bail, ensure};
use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::Mutex;
use std::time::SystemTime;

/// Length of a segment the playlist aims at: each starts at the first
/// keyframe at least this long (less [`SLACK_NS`]) after the one before
pub const TARGET_S: u64 = 4;

/// How much shorter than [`TARGET_S`] a segment may be, for keyframes a
/// little early on the clock
const SLACK_NS: u64 = 100_000_000;

/// Segments kept in memory at most, in bytes
const SEGMENT_CACHE_BYTES: usize = 64 << 20;

/// Files whose index is kept in memory at most
const INDEXES_KEPT: usize = 32;

/// Largest element body read from a file (the Cues of a long file are a
/// few MB)
const MAX_BODY: u64 = 64 << 20;

/// The sound's sample rate in the segments
const AUDIO_RATE: u64 = 48_000;

/// Samples in an AAC frame
const AAC_FRAME: u64 = 1024;

/// AAC frames encoded before a segment's first and thrown away, so the
/// encoder starts the segment as it would in the middle of the file
const AAC_PREROLL: u64 = 8;

/// How much earlier than a segment the sound is decoded from, so the Opus
/// decoder has settled (it wants 80 ms) before the encoder's preroll
const DECODE_EARLY_NS: u64 = 500_000_000;

/// Where the sound is decoded from at the earliest: a decoder started at
/// a file's first packet places the sound a few samples apart from one
/// started further on (that packet's codec delay against timestamps to
/// the ms: 16 samples in our recordings, a click at the first join), so
/// the first segment's sound starts here, silence before it
const SOUND_FROM_NS: u64 = 50_000_000;

/// The sound's bit rate in the segments
const AUDIO_BIT_RATE: &str = "160k";

// Matroska's element IDs, as the specification writes them
const EBML: u32 = 0x1A45_DFA3;
const SEGMENT: u32 = 0x1853_8067;
const SEEK_HEAD: u32 = 0x114D_9B74;
const SEEK: u32 = 0x4DBB;
const SEEK_ID: u32 = 0x53AB;
const SEEK_POSITION: u32 = 0x53AC;
const INFO: u32 = 0x1549_A966;
const TIMESTAMP_SCALE: u32 = 0x2A_D7B1;
const DURATION: u32 = 0x4489;
const TRACKS: u32 = 0x1654_AE6B;
const TRACK_ENTRY: u32 = 0xAE;
const TRACK_NUMBER: u32 = 0xD7;
const TRACK_TYPE: u32 = 0x83;
const CODEC_ID: u32 = 0x86;
const CUES: u32 = 0x1C53_BB6B;
const CUE_POINT: u32 = 0xBB;
const CUE_TIME: u32 = 0xB3;
const CUE_TRACK_POSITIONS: u32 = 0xB7;
const CUE_TRACK: u32 = 0xF7;
const CLUSTER: u32 = 0x1F43_B675;

/// Matroska's codec ID of H.264, the only picture a segment copies
const H264: &str = "V_MPEG4/ISO/AVC";

/// What a Matroska file's head and Cues say
#[derive(Debug, PartialEq)]
pub struct Index {
    /// The video track's keyframes the Cues list, in ns, in order
    pub keyframes: Vec<u64>,
    /// The file's duration in ns
    pub duration_ns: u64,
    /// Whether it has a sound track
    pub audio: bool,
}

/// The ID and the body's size (`None`: unknown) of the element at the start
/// of `bytes`, and the length of its header
fn header(bytes: &[u8]) -> Option<(u32, Option<u64>, usize)> {
    let first = *bytes.first()?;
    let id_len = first.leading_zeros() as usize + 1;
    if id_len > 4 || bytes.len() < id_len {
        return None;
    }
    let id = bytes[..id_len]
        .iter()
        .fold(0u32, |id, &b| id << 8 | u32::from(b));
    let rest = &bytes[id_len..];
    let first = *rest.first()?;
    let size_len = first.leading_zeros() as usize + 1;
    if size_len > 8 || rest.len() < size_len {
        return None;
    }
    let marker = 1u64 << (7 * size_len);
    let size = rest[1..size_len].iter().fold(
        u64::from(first) & ((marker >> (8 * (size_len - 1))) - 1),
        |size, &b| size << 8 | u64::from(b),
    );
    let unknown = size == marker - 1;
    Some((id, (!unknown).then_some(size), id_len + size_len))
}

/// The child elements of a body, as their IDs and bodies; ends at the
/// first that does not fit
fn children(mut body: &[u8]) -> impl Iterator<Item = (u32, &[u8])> {
    core::iter::from_fn(move || {
        let (id, size, len) = header(body)?;
        let size = usize::try_from(size.unwrap_or((body.len() - len) as u64)).ok()?;
        let child = body.get(len..len.checked_add(size)?)?;
        body = &body[len + size..];
        Some((id, child))
    })
}

/// An unsigned integer element's value
fn uint(body: &[u8]) -> Option<u64> {
    (body.len() <= 8).then(|| body.iter().fold(0, |n, &b| n << 8 | u64::from(b)))
}

/// A float element's value
fn float(body: &[u8]) -> Option<f64> {
    match body.len() {
        4 => Some(f64::from(f32::from_be_bytes(body.try_into().ok()?))),
        8 => Some(f64::from_be_bytes(body.try_into().ok()?)),
        _ => None,
    }
}

/// The ID, body size and header length of the element at `pos`, `None` at
/// the file's end
fn header_at(file: &mut (impl Read + Seek), pos: u64) -> Result<Option<(u32, Option<u64>, u64)>> {
    file.seek(SeekFrom::Start(pos))?;
    let mut bytes = [0u8; 12];
    let mut read = 0;
    while read < bytes.len() {
        match file.read(&mut bytes[read..])? {
            0 => break,
            n => read += n,
        }
    }
    if read == 0 {
        return Ok(None);
    }
    let (id, size, len) = header(&bytes[..read]).context("not a Matroska element")?;
    Ok(Some((id, size, len as u64)))
}

/// The body of an element at `pos` with a header of `len` bytes
fn body_at(file: &mut (impl Read + Seek), pos: u64, len: u64, size: u64) -> Result<Vec<u8>> {
    ensure!(size <= MAX_BODY, "a Matroska element of {size} bytes");
    let mut body = vec![0; size as usize];
    file.seek(SeekFrom::Start(pos + len))?;
    file.read_exact(&mut body)?;
    Ok(body)
}

/// The keyframes, duration and tracks of a Matroska file, from the
/// elements before its first Cluster and its Cues, found there or through
/// its SeekHead (where a muxer puts them at the end): the head and the Cues
/// are read, never the clusters
pub fn read_index(file: &mut (impl Read + Seek)) -> Result<Index> {
    let (id, size, len) = header_at(file, 0)?.context("an empty file")?;
    ensure!(id == EBML, "not a Matroska file");
    let pos = len + size.context("an EBML header of unknown size")?;
    let (id, _, len) = header_at(file, pos)?.context("no Matroska segment")?;
    ensure!(id == SEGMENT, "no Matroska segment");
    let segment = pos + len;

    let mut scale = 1_000_000;
    let mut duration = None;
    let mut video = None;
    let mut audio = false;
    let mut cues = None;
    let mut seeks = Vec::new();
    let mut pos = segment;
    // The elements before the first cluster
    while let Some((id, size, len)) = header_at(file, pos)? {
        let Some(size) = size.filter(|_| id != CLUSTER) else {
            break;
        };
        match id {
            SEEK_HEAD => seek_entries(&body_at(file, pos, len, size)?, &mut seeks),
            INFO => {
                for (id, body) in children(&body_at(file, pos, len, size)?) {
                    match id {
                        TIMESTAMP_SCALE => scale = uint(body).context("bad timestamp scale")?,
                        DURATION => duration = float(body),
                        _ => {}
                    }
                }
            }
            TRACKS => {
                for (id, entry) in children(&body_at(file, pos, len, size)?) {
                    if id != TRACK_ENTRY {
                        continue;
                    }
                    let (mut number, mut kind, mut codec) = (None, None, "");
                    for (id, body) in children(entry) {
                        match id {
                            TRACK_NUMBER => number = uint(body),
                            TRACK_TYPE => kind = uint(body),
                            CODEC_ID => codec = core::str::from_utf8(body).unwrap_or(""),
                            _ => {}
                        }
                    }
                    match kind {
                        Some(1) if video.is_none() => {
                            video = Some((
                                number.context("a track without a number")?,
                                codec.to_string(),
                            ))
                        }
                        Some(2) => audio = true,
                        _ => {}
                    }
                }
            }
            CUES => cues = Some(body_at(file, pos, len, size)?),
            _ => {}
        }
        pos += len + size;
    }
    // The Cues at the end, through the SeekHead (and a second SeekHead it
    // points to)
    let mut heads = 0;
    while cues.is_none() {
        let Some((id, at)) = seeks.pop() else { break };
        let at = segment + at;
        let Some((found, Some(size), len)) = header_at(file, at)? else {
            continue;
        };
        if found != id {
            continue;
        }
        match id {
            CUES => cues = Some(body_at(file, at, len, size)?),
            SEEK_HEAD if heads < 2 => {
                heads += 1;
                seek_entries(&body_at(file, at, len, size)?, &mut seeks);
            }
            _ => {}
        }
    }

    let (track, codec) = video.context("no video track")?;
    ensure!(codec == H264, "the video is {codec}, not H.264");
    let cues = cues.context("no keyframe index (Cues) yet: is the file still being recorded?")?;
    let duration = duration.context("no duration: is the file still being recorded?")?;
    let mut keyframes = Vec::new();
    for (id, point) in children(&cues) {
        if id != CUE_POINT {
            continue;
        }
        let mut time = None;
        let mut ours = false;
        for (id, body) in children(point) {
            match id {
                CUE_TIME => time = uint(body),
                CUE_TRACK_POSITIONS => {
                    ours |= children(body).any(|(id, b)| id == CUE_TRACK && uint(b) == Some(track))
                }
                _ => {}
            }
        }
        if let (Some(time), true) = (time, ours) {
            keyframes.push(time.saturating_mul(scale));
        }
    }
    keyframes.sort_unstable();
    keyframes.dedup();
    ensure!(
        !keyframes.is_empty(),
        "the Cues list no keyframe of the video"
    );
    Ok(Index {
        keyframes,
        duration_ns: (duration * scale as f64) as u64,
        audio,
    })
}

/// The Cues and SeekHeads a SeekHead points to, as IDs and positions in
/// the segment
fn seek_entries(body: &[u8], out: &mut Vec<(u32, u64)>) {
    for (id, seek) in children(body) {
        if id != SEEK {
            continue;
        }
        let (mut target, mut at) = (None, None);
        for (id, body) in children(seek) {
            match id {
                SEEK_ID => target = uint(body).and_then(|t| u32::try_from(t).ok()),
                SEEK_POSITION => at = uint(body),
                _ => {}
            }
        }
        if let (Some(target @ (CUES | SEEK_HEAD)), Some(at)) = (target, at) {
            out.push((target, at));
        }
    }
}

/// The segments of a file, from its first keyframe to its end, in ns: each
/// starts at a keyframe, the first at least [`TARGET_S`] (less
/// [`SLACK_NS`]) after the start of the one before
pub fn segments(index: &Index) -> Vec<(u64, u64)> {
    let mut starts: Vec<u64> = Vec::new();
    for &k in index.keyframes.iter().filter(|&&k| k < index.duration_ns) {
        if starts
            .last()
            .is_none_or(|&last| k + SLACK_NS >= last + TARGET_S * 1_000_000_000)
        {
            starts.push(k);
        }
    }
    let ends = starts.iter().skip(1).copied().chain([index.duration_ns]);
    starts.iter().copied().zip(ends).collect()
}

/// Seconds of a time in ns, to the ms
fn seconds(ns: u64) -> String {
    let ms = (ns + 500_000) / 1_000_000;
    format!("{}.{:03}", ms / 1000, ms % 1000)
}

/// The HLS playlist of `segments`, `uri(n)` the address of the `n`th (a
/// VOD playlist, version 3: durations with decimals)
pub fn playlist(segments: &[(u64, u64)], uri: impl Fn(usize) -> String) -> String {
    // Each duration, rounded to the nearest second, at most the target
    let target = segments
        .iter()
        .map(|(a, b)| (b - a + 500_000_000) / 1_000_000_000)
        .max()
        .unwrap_or(0)
        .max(1);
    let mut text = format!(
        "#EXTM3U\n#EXT-X-VERSION:3\n#EXT-X-TARGETDURATION:{target}\n#EXT-X-MEDIA-SEQUENCE:0\n\
         #EXT-X-PLAYLIST-TYPE:VOD\n#EXT-X-INDEPENDENT-SEGMENTS\n"
    );
    for (n, (a, b)) in segments.iter().enumerate() {
        text.push_str(&format!("#EXTINF:{},\n{}\n", seconds(b - a), uri(n)));
    }
    text.push_str("#EXT-X-ENDLIST\n");
    text
}

/// A time in ns as ffmpeg takes it, rounded up to the µs it counts in
fn ffmpeg_time(ns: u64) -> String {
    let us = ns.div_ceil(1000);
    format!("{}.{:06}", us / 1_000_000, us % 1_000_000)
}

/// The AAC frame (at [`AUDIO_RATE`], counted from the file's time zero)
/// that starts at `ns` or next after it
fn aac_frame(ns: u64) -> u64 {
    // ns * AUDIO_RATE / (AAC_FRAME * 1e9), rounded up
    (u128::from(ns) * u128::from(AUDIO_RATE)).div_ceil(u128::from(AAC_FRAME) * 1_000_000_000) as u64
}

/// ffmpeg's arguments for the segment `span` of the file at `path`, written
/// to its standard output: the picture copied from the keyframe at the
/// span's start up to the next segment's (the file's own timestamps kept,
/// `-copyts`), and, with `audio`, the sound as AAC frames on one grid for
/// the whole file (frame `j` at `j * 1024 / 48000` s): those that start in
/// the span, encoded from [`AAC_PREROLL`] frames before (decoded from
/// [`DECODE_EARLY_NS`] before, [`SOUND_FROM_NS`] at the earliest) to two
/// after it, the rest dropped after the
/// encoder (the `noise` filter's `drop`), so the next segment's frames
/// carry on where these end
pub fn segment_args(path: &Path, (start, end): (u64, u64), audio: bool) -> Vec<std::ffi::OsString> {
    let mut args: Vec<std::ffi::OsString> = ["-v", "error", "-nostdin", "-copyts", "-ss"]
        .into_iter()
        .map(Into::into)
        .collect();
    let start_us = start.div_ceil(1000) * 1000;
    args.push(ffmpeg_time(start).into());
    args.push("-t".into());
    args.push(ffmpeg_time(end.div_ceil(1000) * 1000 - start_us).into());
    args.push("-i".into());
    args.push(path.into());
    let decode_from = start.saturating_sub(DECODE_EARLY_NS).max(SOUND_FROM_NS);
    if audio {
        args.push("-ss".into());
        args.push(ffmpeg_time(decode_from).into());
        args.push("-i".into());
        args.push(path.into());
    }
    for arg in ["-map", "0:v:0", "-c:v", "copy"] {
        args.push(arg.into());
    }
    if audio {
        let (first, last) = (aac_frame(start), aac_frame(end));
        let from = first.saturating_sub(AAC_PREROLL) * AAC_FRAME;
        let to = (last + 2) * AAC_FRAME;
        // Halfway between frames, so rounding cannot move one across
        let edge = |frame: u64| (frame as f64 - 0.5) * AAC_FRAME as f64 / AUDIO_RATE as f64;
        // Silence from the file's start up to the sound decoded
        let pad = if decode_from > start.saturating_sub(DECODE_EARLY_NS) {
            ":async=1:first_pts=0"
        } else {
            ""
        };
        let filter = format!("aresample={AUDIO_RATE}{pad},atrim=start_pts={from}:end_pts={to}");
        let drop = format!(
            "noise=drop=lt(pts*tb\\,{:.6})+gte(pts*tb\\,{:.6})",
            edge(first),
            edge(last)
        );
        for arg in [
            "-map",
            "1:a:0",
            "-af",
            &filter,
            "-c:a",
            "aac",
            "-b:a",
            AUDIO_BIT_RATE,
            "-ac",
            "2",
            "-bsf:a",
            &drop,
        ] {
            args.push(arg.into());
        }
    }
    // Each segment's continuity counters start again, which the first
    // packet of each stream says (its discontinuity indicator)
    for arg in [
        "-mpegts_flags",
        "+initial_discontinuity",
        "-f",
        "mpegts",
        "pipe:1",
    ] {
        args.push(arg.into());
    }
    args
}

/// The segment `span` of the file at `path` as MPEG-TS, from ffmpeg
/// ([`segment_args`])
fn make_segment(path: &Path, span: (u64, u64), audio: bool) -> Result<Vec<u8>> {
    let output = Command::new("ffmpeg")
        .args(segment_args(path, span, audio))
        .stdin(Stdio::null())
        .output()
        .context("cannot run ffmpeg")?;
    ensure!(
        output.status.success(),
        "ffmpeg: {}",
        String::from_utf8_lossy(&output.stderr).trim()
    );
    ensure!(!output.stdout.is_empty(), "ffmpeg made an empty segment");
    Ok(output.stdout)
}

/// A file as it is now: a change of its length or time is another file
type FileKey = (PathBuf, u64, Option<SystemTime>);

/// A segment of a file, by its number
type SegmentKey = (FileKey, usize);

/// The key of the file at `path`
fn file_key(path: &Path) -> Result<FileKey> {
    let meta = std::fs::metadata(path).with_context(|| format!("no file {}", path.display()))?;
    Ok((path.to_path_buf(), meta.len(), meta.modified().ok()))
}

/// The playlists and segments of the files played lately, in memory: their
/// indexes ([`INDEXES_KEPT`]) and the segments made last
/// ([`SEGMENT_CACHE_BYTES`])
#[derive(Default)]
pub struct Hls {
    kept: Mutex<Kept>,
}

#[derive(Default)]
struct Kept {
    indexes: VecDeque<(FileKey, Arc<Index>)>,
    segments: VecDeque<(SegmentKey, Arc<Vec<u8>>)>,
    bytes: usize,
}

impl Hls {
    /// The index of the file at `path`, kept or read
    fn index(&self, key: &FileKey) -> Result<Arc<Index>> {
        if let Some((_, index)) = self
            .kept
            .lock()
            .unwrap()
            .indexes
            .iter()
            .find(|(k, _)| k == key)
        {
            return Ok(Arc::clone(index));
        }
        let mut file = std::io::BufReader::new(
            std::fs::File::open(&key.0)
                .with_context(|| format!("cannot open {}", key.0.display()))?,
        );
        let index =
            Arc::new(read_index(&mut file).with_context(|| format!("{}", key.0.display()))?);
        let mut kept = self.kept.lock().unwrap();
        kept.indexes.push_back((key.clone(), Arc::clone(&index)));
        while kept.indexes.len() > INDEXES_KEPT {
            kept.indexes.pop_front();
        }
        Ok(index)
    }

    /// The playlist of the file at `path`, `uri(n)` its `n`th segment's
    /// address
    pub fn playlist(&self, path: &Path, uri: impl Fn(usize) -> String) -> Result<String> {
        let index = self.index(&file_key(path)?)?;
        Ok(playlist(&segments(&index), uri))
    }

    /// The `n`th segment of the file at `path`, kept or made
    pub fn segment(&self, path: &Path, n: usize) -> Result<Arc<Vec<u8>>> {
        let key = (file_key(path)?, n);
        let kept = self.kept.lock().unwrap();
        if let Some((_, body)) = kept.segments.iter().find(|(k, _)| *k == key) {
            return Ok(Arc::clone(body));
        }
        drop(kept);
        let index = self.index(&key.0)?;
        let spans = segments(&index);
        let Some(&span) = spans.get(n) else {
            bail!("no segment {n}: the file has {}", spans.len());
        };
        let body = Arc::new(make_segment(path, span, index.audio)?);
        let mut kept = self.kept.lock().unwrap();
        kept.bytes += body.len();
        kept.segments.push_back((key, Arc::clone(&body)));
        while kept.bytes > SEGMENT_CACHE_BYTES && kept.segments.len() > 1 {
            if let Some((_, old)) = kept.segments.pop_front() {
                kept.bytes -= old.len();
            }
        }
        Ok(body)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Cursor;

    /// An element with its body (sizes written in 8 bytes, or as unknown)
    fn element(id: u32, body: &[u8]) -> Vec<u8> {
        let mut out: Vec<u8> = id
            .to_be_bytes()
            .iter()
            .copied()
            .skip_while(|&b| b == 0)
            .collect();
        out.push(0x01);
        out.extend_from_slice(&(body.len() as u64).to_be_bytes()[1..]);
        out.extend_from_slice(body);
        out
    }

    fn uint_element(id: u32, value: u64) -> Vec<u8> {
        element(id, &value.to_be_bytes())
    }

    fn cue(time_ms: u64, track: u64) -> Vec<u8> {
        let mut body = uint_element(CUE_TIME, time_ms);
        let positions = [uint_element(CUE_TRACK, track), uint_element(0xF1, 1234)].concat();
        body.extend(element(CUE_TRACK_POSITIONS, &positions));
        element(CUE_POINT, &body)
    }

    /// A file as ffmpeg writes one: head, a cluster, the Cues at the end
    /// with the SeekHead pointing at them
    fn file(cues_at_end: bool) -> Vec<u8> {
        let info = [
            uint_element(TIMESTAMP_SCALE, 1_000_000),
            element(DURATION, &10_500.0f64.to_be_bytes()),
        ]
        .concat();
        let track = |number: u64, kind: u64, codec: &str| {
            let body = [
                uint_element(TRACK_NUMBER, number),
                uint_element(TRACK_TYPE, kind),
                element(CODEC_ID, codec.as_bytes()),
            ]
            .concat();
            element(TRACK_ENTRY, &body)
        };
        let tracks = [track(1, 1, H264), track(2, 2, "A_OPUS")].concat();
        let cues: Vec<u8> = [
            0, 1000, 2000, 3000, 4000, 5000, 6000, 7000, 8000, 9000, 10_000,
        ]
        .iter()
        .flat_map(|&t| cue(t, 1))
        .chain(cue(500, 2))
        .collect();
        let cues = element(CUES, &cues);
        let cluster = element(CLUSTER, &[0; 100]);
        let info = element(INFO, &info);
        let tracks = element(TRACKS, &tracks);
        // The SeekHead's size does not depend on the position it holds
        let seek_head = |at: u64| {
            let seek = [
                element(SEEK_ID, &CUES.to_be_bytes()),
                uint_element(SEEK_POSITION, at),
            ]
            .concat();
            element(SEEK_HEAD, &element(SEEK, &seek))
        };
        let head_len = seek_head(0).len() + info.len() + tracks.len();
        let body = if cues_at_end {
            [
                seek_head((head_len + cluster.len()) as u64),
                info,
                tracks,
                cluster,
                cues,
            ]
            .concat()
        } else {
            [info, tracks, cues, cluster].concat()
        };
        let mut out = element(EBML, &uint_element(0x4282, 0));
        // A segment of unknown size, as a live writer leaves it
        out.extend_from_slice(&SEGMENT.to_be_bytes());
        out.push(0x01);
        out.extend_from_slice(&[0xFF; 7]);
        out.extend(body);
        out
    }

    #[test]
    fn reads_variable_length_headers() {
        assert_eq!(
            header(&[0x1A, 0x45, 0xDF, 0xA3, 0x84]),
            Some((EBML, Some(4), 5))
        );
        assert_eq!(header(&[0xBB, 0x40, 0x02]), Some((CUE_POINT, Some(2), 3)));
        assert_eq!(header(&[0xEC, 0xFF]), Some((0xEC, None, 2)));
        assert_eq!(
            header(&[
                0x18, 0x53, 0x80, 0x67, 0x01, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF
            ])
            .map(|h| h.1),
            Some(None)
        );
        assert_eq!(header(&[0x00, 0x01]), None);
        assert_eq!(header(&[0x42]), None);
    }

    #[test]
    fn reads_the_index_through_the_seek_head_or_before_the_clusters() {
        for at_end in [true, false] {
            let index = read_index(&mut Cursor::new(file(at_end))).unwrap();
            assert_eq!(index.duration_ns, 10_500_000_000);
            assert!(index.audio);
            // The sound's cue is not a keyframe of the video
            assert_eq!(
                index.keyframes,
                (0..=10).map(|s| s * 1_000_000_000).collect::<Vec<_>>()
            );
        }
    }

    #[test]
    fn refuses_a_file_without_cues_or_matroska() {
        let mut data = file(true);
        // The SeekHead points past the end, as before a writer finishes
        let cut = data.len() - element(CUES, &[]).len() - 11 * cue(0, 1).len() - cue(0, 2).len();
        data.truncate(cut);
        let error = read_index(&mut Cursor::new(data)).unwrap_err();
        assert!(
            format!("{error:#}").contains("still being recorded"),
            "{error:#}"
        );
        assert!(read_index(&mut Cursor::new(b"RIFF....".to_vec())).is_err());
        assert!(read_index(&mut Cursor::new(Vec::new())).is_err());
    }

    #[test]
    fn segments_start_at_keyframes_about_four_seconds_apart() {
        let s = 1_000_000_000;
        let index = Index {
            keyframes: vec![0, s, 2 * s, 3 * s, 3_967_000_000, 5 * s, 9 * s, 10 * s],
            duration_ns: 10_500_000_000,
            audio: true,
        };
        assert_eq!(
            segments(&index),
            vec![
                (0, 3_967_000_000),
                (3_967_000_000, 9 * s),
                (9 * s, 10_500_000_000)
            ]
        );
        // A keyframe at the very end starts nothing
        let index = Index {
            keyframes: vec![0, 4 * s],
            duration_ns: 4 * s,
            audio: false,
        };
        assert_eq!(segments(&index), vec![(0, 4 * s)]);
    }

    #[test]
    fn playlist_is_a_vod_with_exact_durations() {
        let text = playlist(
            &[
                (0, 4_000_000_000),
                (4_000_000_000, 8_600_000_000),
                (8_600_000_000, 9_033_000_000),
            ],
            |n| format!("video.ts?seg={n}"),
        );
        assert_eq!(
            text,
            "#EXTM3U\n#EXT-X-VERSION:3\n#EXT-X-TARGETDURATION:5\n#EXT-X-MEDIA-SEQUENCE:0\n\
             #EXT-X-PLAYLIST-TYPE:VOD\n#EXT-X-INDEPENDENT-SEGMENTS\n\
             #EXTINF:4.000,\nvideo.ts?seg=0\n#EXTINF:4.600,\nvideo.ts?seg=1\n\
             #EXTINF:0.433,\nvideo.ts?seg=2\n#EXT-X-ENDLIST\n"
        );
    }

    #[test]
    fn sound_frames_follow_one_grid() {
        // 46.875 AAC frames a second
        assert_eq!(aac_frame(0), 0);
        assert_eq!(aac_frame(4_000_000_000), 188);
        assert_eq!(aac_frame(8_000_000_000), 375);
        assert_eq!(aac_frame(1), 1);
        let args: Vec<String> =
            segment_args(Path::new("/v.mkv"), (4_000_000_000, 8_000_000_000), true)
                .iter()
                .map(|a| a.to_string_lossy().into_owned())
                .collect();
        let joined = args.join(" ");
        assert!(
            joined.contains("-ss 4.000000 -t 4.000000 -i /v.mkv -ss 3.500000 -i /v.mkv"),
            "{joined}"
        );
        assert!(
            joined.contains("atrim=start_pts=184320:end_pts=386048"),
            "{joined}"
        );
        assert!(
            joined.contains("noise=drop=lt(pts*tb\\,4.000000)+gte(pts*tb\\,7.989333)"),
            "{joined}"
        );
        assert!(!joined.contains("first_pts"), "{joined}");
        // The first segment's sound from past the file's first packet,
        // silence before it
        let first = segment_args(Path::new("/v.mkv"), (0, 4_000_000_000), true)
            .iter()
            .map(|a| a.to_string_lossy().into_owned())
            .collect::<Vec<_>>()
            .join(" ");
        assert!(first.contains("-ss 0.050000 -i /v.mkv"), "{first}");
        assert!(
            first.contains("aresample=48000:async=1:first_pts=0,atrim=start_pts=0:"),
            "{first}"
        );
        let silent: Vec<String> = segment_args(Path::new("/v.mkv"), (0, 4_000_000_000), false)
            .iter()
            .map(|a| a.to_string_lossy().into_owned())
            .collect();
        assert!(!silent.iter().any(|a| a == "-c:a"));
    }
}
