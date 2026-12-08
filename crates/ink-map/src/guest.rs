//! The two sockets of the patched emulator, as far as the map needs them: guest memory (`RYUJINX_MEM_SOCKET`) and the
//! GPU's textures (`RYUJINX_TEXTURE_SOCKET`). `tools/emulator/README.md` has both.

use alloc::string::{String, ToString};
use alloc::vec::Vec;
use anyhow::{Context, Result, bail};
use core::time::Duration;
use serde_json::{Value, json};
use std::io::{BufRead, BufReader, Read, Write};
use std::os::unix::net::UnixStream;
use std::path::Path;

/// A JSON-lines connection
struct Lines {
    to: UnixStream,
    from: BufReader<UnixStream>,
    line: String,
}

impl Lines {
    fn connect(path: &Path) -> Result<Self> {
        let to = UnixStream::connect(path).with_context(|| format!("{}", path.display()))?;
        Ok(Self {
            from: BufReader::new(to.try_clone()?),
            to,
            line: String::new(),
        })
    }

    fn ask(&mut self, request: &Value) -> Result<Value> {
        let mut text = request.to_string();
        text.push('\n');
        self.to.write_all(text.as_bytes())?;
        self.line.clear();
        if self.from.read_line(&mut self.line)? == 0 {
            bail!("the emulator closed its socket");
        }
        Ok(serde_json::from_str(&self.line)?)
    }
}

/// Guest memory
pub(crate) struct Memory(Lines);

impl Memory {
    pub(crate) fn connect(path: &Path) -> Result<Self> {
        Ok(Self(Lines::connect(path)?))
    }

    /// The main module's base and its source's SHA-256
    pub(crate) fn main_module(&mut self) -> Result<(u64, String)> {
        let info = self.0.ask(&json!({"op": "info"}))?;
        let modules = info["modules"].as_array().context("no modules")?;
        let main = modules
            .iter()
            .find(|m| m["name"] == "main")
            .context("no main module")?;
        Ok((
            main["base"].as_u64().context("no base")?,
            main["sha256"].as_str().unwrap_or_default().to_string(),
        ))
    }

    /// Each range's bytes, or `None` where it is unmapped
    pub(crate) fn read(&mut self, ranges: &[(u64, usize)]) -> Result<Vec<Option<Vec<u8>>>> {
        let asked: Vec<[u64; 2]> = ranges.iter().map(|(a, n)| [*a, *n as u64]).collect();
        let answer = self.0.ask(&json!({"op": "read", "ranges": asked}))?;
        let data = answer["data"].as_array().context("no data")?;
        data.iter()
            .map(|d| d.as_str().map(decode_base64).transpose())
            .collect()
    }

    /// A 64-bit value, `None` where nothing is mapped or it is null
    pub(crate) fn pointer(&mut self, address: u64) -> Result<Option<u64>> {
        let mut answer = self.read(&[(address, 8)])?;
        Ok(answer.pop().flatten().and_then(|b| {
            let value = u64::from_le_bytes(b.as_slice().try_into().ok()?);
            (value != 0).then_some(value)
        }))
    }
}

/// What base64 holds
fn decode_base64(text: &str) -> Result<Vec<u8>> {
    let mut out = Vec::with_capacity(text.len() / 4 * 3);
    let (mut bits, mut held) = (0_u32, 0);
    for c in text.bytes() {
        let v = match c {
            b'A'..=b'Z' => c - b'A',
            b'a'..=b'z' => c - b'a' + 26,
            b'0'..=b'9' => c - b'0' + 52,
            b'+' => 62,
            b'/' => 63,
            b'=' => break,
            _ => bail!("not base64: {c}"),
        };
        bits = bits << 6 | u32::from(v);
        held += 6;
        if held >= 8 {
            held -= 8;
            out.push((bits >> held) as u8);
        }
    }
    Ok(out)
}

/// Which of the textures starting at one address to read. A job's atlas often lands on an address an earlier job used:
/// the cache then keeps the old texture, its `sequence` no longer 0, and the job's own is a view of it, the same pixels
/// (byte for byte on the running game), with a `sequence` of 0. So a texture never invalidated, one that is no view
/// first, else the only thing there is to read
fn live_among(textures: &[&Value]) -> Option<usize> {
    let fresh = |t: &&&Value| t["sequence"] == 0;
    let position = |wanted: &dyn Fn(&&&Value) -> bool| textures.iter().position(|t| wanted(&t));
    position(&|t| fresh(t) && t["view"] == false)
        .or_else(|| position(&fresh))
        .or((!textures.is_empty()).then_some(0))
}

/// The GPU's textures
pub(crate) struct Textures(Lines);

/// What a texture read answered
pub(crate) enum Read2d {
    /// Its pixels are in the buffer: the frame last presented, its time
    Pixels { f: u64, t_ns: u64 },
    /// Too soon after another read, perhaps another client's: asking again after so long may do
    Busy(Duration),
    /// A rectangle asked for and the whole texture given: an emulator without rectangles
    Whole,
    /// No such texture
    Not,
}

impl Textures {
    pub(crate) fn connect(path: &Path) -> Result<Self> {
        Ok(Self(Lines::connect(path)?))
    }

    /// The live texture of this size and format starting at an address: its index among those matching, as a read
    /// counts them
    pub(crate) fn live_index(
        &mut self,
        address: u64,
        width: usize,
        height: usize,
        format: &str,
    ) -> Result<Option<usize>> {
        let bytes = width * height * 2;
        let answer = self
            .0
            .ask(&json!({"op": "list", "address": address, "size": bytes}))?;
        let textures = answer["textures"].as_array().context("no textures")?;
        let matching: Vec<&Value> = textures
            .iter()
            .filter(|t| {
                t["address"] == address
                    && t["width"] == width
                    && t["height"] == height
                    && t["format"] == format
            })
            .collect();
        Ok(live_among(&matching))
    }

    /// Read a texture into `pixels`
    pub(crate) fn read(
        &mut self,
        address: u64,
        width: usize,
        height: usize,
        format: &str,
        index: usize,
        pixels: &mut Vec<u8>,
    ) -> Result<Read2d> {
        let answer = self.0.ask(&json!({
            "op": "read", "address": address, "width": width, "height": height, "format": format, "index": index,
        }))?;
        if answer["busy"] == true {
            let retry = answer["retry_ms"].as_u64().unwrap_or(100);
            return Ok(Read2d::Busy(Duration::from_millis(retry)));
        }
        let Some(bytes) = answer["bytes"].as_u64() else {
            return Ok(Read2d::Not);
        };
        pixels.resize(bytes as usize, 0);
        self.0.from.read_exact(pixels)?;
        if answer["row_pitch"] != width * 2
            || answer["width"] != width
            || answer["height"] != height
        {
            bail!("not the layout asked for: {answer}");
        }
        Ok(Read2d::Pixels {
            f: answer["f"].as_u64().context("no f")?,
            t_ns: answer["t_ns"].as_u64().context("no t_ns")?,
        })
    }
}

impl Textures {
    /// Read a rectangle of a texture into `pixels`, rows packed: x and y in host texels, the texture known by its guest size. An
    /// emulator that has no rectangles answers with the whole texture, told apart by its size: [`Read2d::Whole`]
    pub(crate) fn read_region(
        &mut self,
        address: u64,
        texture: (usize, usize),
        rect: ([usize; 2], [usize; 2]),
        format: &str,
        index: usize,
        pixels: &mut Vec<u8>,
    ) -> Result<Read2d> {
        let (width, height) = (rect.0[1] - rect.0[0], rect.1[1] - rect.1[0]);
        let answer = self.0.ask(&json!({
            "op": "read", "address": address, "x": rect.0[0], "y": rect.1[0], "width": width, "height": height,
            "texture_width": texture.0, "texture_height": texture.1, "format": format, "index": index,
        }))?;
        if answer["busy"] == true {
            let retry = answer["retry_ms"].as_u64().unwrap_or(16);
            return Ok(Read2d::Busy(Duration::from_millis(retry)));
        }
        let Some(bytes) = answer["bytes"].as_u64() else {
            return Ok(Read2d::Not);
        };
        pixels.resize(bytes as usize, 0);
        self.0.from.read_exact(pixels)?;
        if answer["width"] == texture.0
            && answer["height"] == texture.1
            && (width, height) != texture
        {
            return Ok(Read2d::Whole);
        }
        let (f, t_ns) = (
            answer["f"].as_u64().context("no f")?,
            answer["t_ns"].as_u64().context("no t_ns")?,
        );
        if answer["width"] != width
            || answer["height"] != height
            || bytes as usize != width * height * 2
        {
            bail!("not the rectangle asked for: {answer}");
        }
        Ok(Read2d::Pixels { f, t_ns })
    }

    /// Several rectangles of the texture at once, from the same present, into the buffer one after another in the order asked
    /// (Codex's batch server, 11-07: a "regions" array, each slice's offset and bytes in its reply). An emulator without
    /// batches gives the whole texture, `Whole`, or an error, `Not`
    pub(crate) fn read_regions(
        &mut self,
        address: u64,
        texture: (usize, usize),
        rects: &[([usize; 2], [usize; 2])],
        format: &str,
        index: usize,
        pixels: &mut Vec<u8>,
    ) -> Result<Read2d> {
        let regions: Vec<Value> = rects
            .iter()
            .map(|r| json!({"x": r.0[0], "y": r.1[0], "width": r.0[1] - r.0[0], "height": r.1[1] - r.1[0]}))
            .collect();
        let answer = self.0.ask(&json!({
            "op": "read", "address": address, "regions": regions,
            "texture_width": texture.0, "texture_height": texture.1, "format": format, "index": index,
        }))?;
        if answer["busy"] == true {
            let retry = answer["retry_ms"].as_u64().unwrap_or(16);
            return Ok(Read2d::Busy(Duration::from_millis(retry)));
        }
        let Some(bytes) = answer["bytes"].as_u64() else {
            return Ok(Read2d::Not);
        };
        pixels.resize(bytes as usize, 0);
        self.0.from.read_exact(pixels)?;
        let Some(slices) = answer["regions"].as_array() else {
            return Ok(Read2d::Whole);
        };
        let (f, t_ns) = (
            answer["f"].as_u64().context("no f")?,
            answer["t_ns"].as_u64().context("no t_ns")?,
        );
        let mut at = 0;
        for (slice, r) in slices.iter().zip(rects) {
            let size = (r.0[1] - r.0[0]) * (r.1[1] - r.1[0]) * 2;
            if slice["offset"].as_u64() != Some(at as u64)
                || slice["bytes"].as_u64() != Some(size as u64)
            {
                bail!("not the rectangles asked for: {answer}");
            }
            at += size;
        }
        if slices.len() != rects.len() || at != bytes as usize {
            bail!("not the rectangles asked for: {answer}");
        }
        Ok(Read2d::Pixels { f, t_ns })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_live_texture_is_the_one_never_invalidated() {
        let texture = |sequence: i32, view: bool| json!({"sequence": sequence, "view": view});
        let pick = |list: &[Value]| live_among(&list.iter().collect::<Vec<_>>());
        // A job on memory of its own: the texture and a view of it
        assert_eq!(pick(&[texture(0, false), texture(0, true)]), Some(0));
        assert_eq!(pick(&[texture(0, true), texture(0, false)]), Some(1));
        // On an address used before: the old texture and the job's view of it, as read on 11-05 at 21:12
        assert_eq!(pick(&[texture(68586, false), texture(0, true)]), Some(1));
        // Nothing never invalidated: what there is
        assert_eq!(pick(&[texture(5, false)]), Some(0));
        assert_eq!(pick(&[]), None);
    }

    #[test]
    fn base64_decodes_every_ending() {
        assert_eq!(decode_base64("TWFu").unwrap(), b"Man");
        assert_eq!(decode_base64("TWE=").unwrap(), b"Ma");
        assert_eq!(decode_base64("TQ==").unwrap(), b"M");
        assert!(decode_base64("T*").is_err());
    }
}

/// Where the seed of the job in play is: `R64(main + LIVE_SEED) + LIVE_SEED_AT`, four u32, until the wave's end (`tools/emulator/new_job.py`)
const LIVE_SEED: u64 = 0x60487C8;
const LIVE_SEED_AT: u64 = 0x50;

/// The seed of the job in play, from guest memory; `None` while it does not read
pub fn live_seed(socket: &Path) -> Result<Option<[u32; 4]>> {
    let mut memory = Memory::connect(socket)?;
    let (base, _) = memory.main_module()?;
    let Some(holder) = memory.pointer(base + LIVE_SEED)? else {
        return Ok(None);
    };
    let bytes = memory.read(&[(holder + LIVE_SEED_AT, 16)])?.pop().flatten();
    Ok(bytes.and_then(|b| {
        let word = |i: usize| u32::from_le_bytes([b[i], b[i + 1], b[i + 2], b[i + 3]]);
        (b.len() == 16).then(|| [word(0), word(4), word(8), word(12)])
    }))
}
