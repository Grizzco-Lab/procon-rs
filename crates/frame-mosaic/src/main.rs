//! Every player's picture on one: the frame sockets of two to four software consoles in, one 1920x1080 picture out to
//! the lab's input `frames:`, so that the Studio shows a whole job. Two side by side, three or four in a grid of 2x2, each
//! at half its size; a console not connected is black.
//!
//! The format is the one the lab reads (`grizzco-lab/src/studio/frame_socket.rs`). It listens on each input, as a reader
//! of an emulator does, and connects to the lab's socket, as an emulator does, again when that goes. While the lab is
//! not reading nothing is scaled, and only the newest frame of each console counts, so a slow reader holds nothing up.
//!
//! `frame-mosaic --out <the lab's socket> <input> <input> [<input> <input>]`

extern crate alloc;

use alloc::sync::Arc;
use alloc::vec::Vec;
use core::sync::atomic::{AtomicBool, Ordering};
use core::time::Duration;
use std::io::{self, Read, Write};
use std::os::unix::fs::{FileTypeExt, PermissionsExt};
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::{Path, PathBuf};
use std::sync::{Condvar, Mutex, MutexGuard};
use std::time::Instant;

/// What begins each frame
const MAGIC: &[u8; 4] = b"PCFR";
/// Bytes of a frame's header
const HEADER_BYTES: usize = 32;
/// The picture sent, as the lab takes it
const WIDTH: usize = 1920;
const HEIGHT: usize = 1080;
/// Bytes of a pixel: an emulator sends `RGBA` or `BGRA`
const PIXEL: usize = 4;
/// A console's place in the picture: half of it each way
const TILE_WIDTH: usize = WIDTH / 2;
const TILE_HEIGHT: usize = HEIGHT / 2;
/// How often the lab's socket is tried, as an emulator's sender does
const RETRY: Duration = Duration::from_millis(200);
/// Time between pictures sent: consoles present on their own clocks, and the lab needs no more than 60 a second
const SEND_GAP: Duration = Duration::from_millis(16);

/// The top left corner of each of `count` consoles' places: two side by side at mid height, else a grid of 2x2
fn tiles(count: usize) -> Vec<(usize, usize)> {
    let middle = (HEIGHT - TILE_HEIGHT) / 2;
    if count <= 2 {
        [(0, middle), (TILE_WIDTH, middle)][..count].to_vec()
    } else {
        [
            (0, 0),
            (TILE_WIDTH, 0),
            (0, TILE_HEIGHT),
            (TILE_WIDTH, TILE_HEIGHT),
        ][..count.min(4)]
            .to_vec()
    }
}

/// A 1920x1080 frame of four-byte pixels at half its size in RGBA, each pixel the mean of four. `red` is the red byte's
/// place in a pixel of `from`: 0 (RGBA) or 2 (BGRA).
fn halve(from: &[u8], red: usize, to: &mut [u8]) {
    let row = WIDTH * PIXEL;
    for (y, out_row) in to.chunks_exact_mut(TILE_WIDTH * PIXEL).enumerate() {
        let top = &from[y * 2 * row..][..row];
        let under = &from[(y * 2 + 1) * row..][..row];
        for (x, out) in out_row.chunks_exact_mut(PIXEL).enumerate() {
            let at = x * 2 * PIXEL;
            let mean = |c: usize| {
                let sum = u16::from(top[at + c])
                    + u16::from(top[at + PIXEL + c])
                    + u16::from(under[at + c])
                    + u16::from(under[at + PIXEL + c]);
                (sum / 4) as u8
            };
            out[0] = mean(red);
            out[1] = mean(1);
            out[2] = mean(2 - red);
            out[3] = 255;
        }
    }
}

/// A tile into the picture at its corner
fn blit(tile: &[u8], at: (usize, usize), picture: &mut [u8]) {
    for (y, row) in tile.chunks_exact(TILE_WIDTH * PIXEL).enumerate() {
        let start = ((at.1 + y) * WIDTH + at.0) * PIXEL;
        picture[start..start + row.len()].copy_from_slice(row);
    }
}

/// The picture as the consoles leave it
struct Picture {
    pixels: Vec<u8>,
    /// Something changed since it was last sent
    fresh: bool,
    /// When a console's frame last came into it, ns on `CLOCK_MONOTONIC`
    presented: u64,
}

/// What the readers and the sender share
struct Shared {
    picture: Mutex<Picture>,
    changed: Condvar,
    /// The lab is reading
    wanted: AtomicBool,
}

impl Shared {
    fn lock(&self) -> MutexGuard<'_, Picture> {
        self.picture.lock().unwrap_or_else(|e| e.into_inner())
    }
}

/// Listen on a frame socket, a stale one replaced
fn listen(path: &Path) -> io::Result<UnixListener> {
    if let Ok(meta) = std::fs::symlink_metadata(path) {
        if !meta.file_type().is_socket() {
            return Err(io::Error::other(format!(
                "{} exists and is no socket",
                path.display()
            )));
        }
        std::fs::remove_file(path)?;
    }
    let listener = UnixListener::bind(path)?;
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o600))?;
    Ok(listener)
}

/// Now on `CLOCK_MONOTONIC`, in ns: the lab's clock. A frame's own time is its console's clock, which on
/// another machine is nothing like this one: the lab would fill the distance with repeats of the last frame.
fn mono_ns() -> u64 {
    let mut now = libc::timespec {
        tv_sec: 0,
        tv_nsec: 0,
    };
    // SAFETY: clock_gettime fills the timespec it is given
    unsafe { libc::clock_gettime(libc::CLOCK_MONOTONIC, &mut now) };
    now.tv_sec as u64 * 1_000_000_000 + now.tv_nsec as u64
}

/// One console's frames into its place, until it goes or breaks the format
fn read_console(mut stream: UnixStream, at: (usize, usize), shared: &Shared) -> io::Result<()> {
    let mut header = [0u8; HEADER_BYTES];
    let mut pixels = vec![0u8; WIDTH * HEIGHT * PIXEL];
    let mut tile = vec![0u8; TILE_WIDTH * TILE_HEIGHT * PIXEL];
    let mut small = vec![0u8; TILE_WIDTH * TILE_HEIGHT * PIXEL];
    loop {
        stream.read_exact(&mut header)?;
        if &header[..4] != MAGIC {
            return Err(io::Error::other("not a frame header"));
        }
        let red = match &header[4..8] {
            b"RGBA" => 0,
            b"BGRA" => 2,
            other => return Err(io::Error::other(format!("pixel format {other:?}"))),
        };
        let word = |at: usize| u32::from_le_bytes(header[at..at + 4].try_into().unwrap()) as usize;
        // A console that sends for a picture like this one may send it at a tile's size already
        let whole = match (word(8), word(12)) {
            (WIDTH, HEIGHT) => true,
            (TILE_WIDTH, TILE_HEIGHT) => false,
            (width, height) => {
                return Err(io::Error::other(format!("a frame of {width}x{height}")));
            }
        };
        stream.read_exact(if whole { &mut pixels } else { &mut small })?;
        if !shared.wanted.load(Ordering::Relaxed) {
            continue;
        }
        if whole {
            halve(&pixels, red, &mut tile);
        } else {
            for (out, from) in tile.chunks_exact_mut(PIXEL).zip(small.chunks_exact(PIXEL)) {
                out.copy_from_slice(&[from[red], from[1], from[2 - red], 255]);
            }
        }
        let mut picture = shared.lock();
        blit(&tile, at, &mut picture.pixels);
        picture.fresh = true;
        picture.presented = mono_ns();
        shared.changed.notify_one();
    }
}

/// Serve a console's socket for as long as the process runs: consoles come and go, and one gone is black
fn serve(listener: UnixListener, path: PathBuf, at: (usize, usize), shared: Arc<Shared>) {
    for stream in listener.incoming() {
        let Ok(stream) = stream else { continue };
        eprintln!("frame-mosaic: a console on {}", path.display());
        if let Err(error) = read_console(stream, at, &shared) {
            eprintln!("frame-mosaic: {}: {error}", path.display());
        }
        let mut picture = shared.lock();
        blit(
            &vec![0u8; TILE_WIDTH * TILE_HEIGHT * PIXEL],
            at,
            &mut picture.pixels,
        );
        picture.fresh = true;
        shared.changed.notify_one();
    }
}

/// Send the picture as it changes until the lab's socket goes
fn send(stream: &mut UnixStream, shared: &Shared, number: &mut u64) -> io::Result<()> {
    let mut frame = vec![0u8; HEADER_BYTES + WIDTH * HEIGHT * PIXEL];
    frame[..4].copy_from_slice(MAGIC);
    frame[4..8].copy_from_slice(b"RGBA");
    frame[8..12].copy_from_slice(&(WIDTH as u32).to_le_bytes());
    frame[12..16].copy_from_slice(&(HEIGHT as u32).to_le_bytes());
    loop {
        let started = Instant::now();
        {
            let mut picture = shared.lock();
            while !picture.fresh {
                picture = shared
                    .changed
                    .wait(picture)
                    .unwrap_or_else(|e| e.into_inner());
            }
            picture.fresh = false;
            frame[24..32].copy_from_slice(&picture.presented.to_le_bytes());
            frame[HEADER_BYTES..].copy_from_slice(&picture.pixels);
        }
        *number += 1;
        frame[16..24].copy_from_slice(&number.to_le_bytes());
        stream.write_all(&frame)?;
        std::thread::sleep(SEND_GAP.saturating_sub(started.elapsed()));
    }
}

fn main() {
    let mut out = None;
    let mut inputs = Vec::new();
    let mut args = std::env::args_os().skip(1);
    while let Some(arg) = args.next() {
        if arg == "--out" {
            out = args.next().map(PathBuf::from);
        } else {
            inputs.push(PathBuf::from(arg));
        }
    }
    let (Some(out), 2..=4) = (out, inputs.len()) else {
        eprintln!("usage: frame-mosaic --out <the lab's socket> <input> <input> [<input> <input>]");
        std::process::exit(2);
    };
    let shared = Arc::new(Shared {
        picture: Mutex::new(Picture {
            pixels: vec![0u8; WIDTH * HEIGHT * PIXEL],
            fresh: true,
            presented: 0,
        }),
        changed: Condvar::new(),
        wanted: AtomicBool::new(false),
    });
    for (path, at) in inputs.iter().zip(tiles(inputs.len())) {
        let listener = listen(path).unwrap_or_else(|error| {
            eprintln!("frame-mosaic: {}: {error}", path.display());
            std::process::exit(1);
        });
        let (path, shared) = (path.clone(), Arc::clone(&shared));
        std::thread::spawn(move || serve(listener, path, at, shared));
    }
    let mut number = 0;
    loop {
        match UnixStream::connect(&out) {
            Ok(mut stream) => {
                eprintln!("frame-mosaic: the lab on {}", out.display());
                shared.wanted.store(true, Ordering::Relaxed);
                let _ = send(&mut stream, &shared, &mut number);
                shared.wanted.store(false, Ordering::Relaxed);
            }
            Err(_) => std::thread::sleep(RETRY),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn two_are_side_by_side_and_three_or_four_a_grid() {
        assert_eq!(tiles(2), vec![(0, 270), (960, 270)]);
        assert_eq!(tiles(3), vec![(0, 0), (960, 0), (0, 540)]);
        assert_eq!(tiles(4), vec![(0, 0), (960, 0), (0, 540), (960, 540)]);
    }

    #[test]
    fn a_half_pixel_is_the_mean_of_four_with_its_red_in_place() {
        let mut from = vec![0u8; WIDTH * HEIGHT * PIXEL];
        // The first four pixels of BGRA: blue 100, green 40 and 80, red 200 on one only
        for (x, y) in [(0, 0), (1, 0), (0, 1), (1, 1)] {
            let at = (y * WIDTH + x) * PIXEL;
            from[at] = 100;
            from[at + 1] = if x == 0 { 40 } else { 80 };
        }
        from[2] = 200;
        let mut to = vec![0u8; TILE_WIDTH * TILE_HEIGHT * PIXEL];
        halve(&from, 2, &mut to);
        assert_eq!(&to[..4], &[50, 60, 100, 255]);
    }

    #[test]
    fn a_tile_lands_at_its_corner_and_nowhere_else() {
        let tile = vec![7u8; TILE_WIDTH * TILE_HEIGHT * PIXEL];
        let mut picture = vec![0u8; WIDTH * HEIGHT * PIXEL];
        blit(&tile, (960, 270), &mut picture);
        let at = |x: usize, y: usize| picture[(y * WIDTH + x) * PIXEL];
        assert_eq!(at(960, 270), 7);
        assert_eq!(at(1919, 809), 7);
        assert_eq!(at(959, 270), 0);
        assert_eq!(at(960, 269), 0);
        assert_eq!(at(960, 810), 0);
    }
}
