//! A window on the desktop showing a software console's frame socket
//!
//! ```sh
//! frame-viewer <socket> [--title TITLE] [--times FILE] [--sound SOURCE]
//! ```
//!
//! What the Studio's **Open window** runs: the game's picture straight from
//! the emulator (`tools/emulator/README.md`), with no encoder or browser in
//! the way. It listens on `socket` and the emulator connects to it, so it
//! comes and goes without touching the emulator or a job in it.
//!
//! The newest frame only ([`frames::Newest`]): the window takes it the moment
//! it arrives, uploads it, scales it to the window with the GPU, and swaps
//! without waiting for the screen. A frame that comes meanwhile replaces the
//! one waiting. Its aspect stays, with black bars around it.
//!
//! F or F11 toggles fullscreen, Esc leaves it, M mutes, Q or closing the window
//! quits.
//!
//! `--sound` plays a PulseAudio source on the default output for as long as
//! the window is open ([`sound::Sound`]): the monitor of the console's sink.
//! Muted while the file [`MUTE_FLAG_ENV`] names exists (the Studio's Mute), by
//! default `<socket>.muted`.
//!
//! `--times` writes a line per frame shown, for measuring its delay: its
//! number, then when it was presented, received, uploaded and swapped (ns on
//! `CLOCK_MONOTONIC`).

mod frames;
mod sound;

use frames::{Format, Frame, Newest, mono_ns};
use sdl2::event::{Event, WindowEvent};
use sdl2::keyboard::Keycode;
use sdl2::pixels::{Color, PixelFormatEnum};
use sdl2::render::{BlendMode, Canvas, Texture, TextureCreator};
use sdl2::video::{FullscreenType, Window, WindowContext};
use std::fs::File;
use std::io::{BufWriter, Write};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

/// The window's size at first: the frames' own, which the window manager may
/// well change
const START_SIZE: (u32, u32) = (1920, 1080);

/// How long the window waits for a frame before it looks at its events again
const EVENTS_EVERY: Duration = Duration::from_millis(10);

/// The file that mutes the sound, which the Studio names
const MUTE_FLAG_ENV: &str = "FRAME_VIEWER_MUTE_FLAG";

/// The command line
struct Args {
    socket: PathBuf,
    title: String,
    times: Option<PathBuf>,
    sound: Option<String>,
}

impl Args {
    /// Parse the words after the program's name
    fn parse(mut words: impl Iterator<Item = String>) -> Result<Self, String> {
        let mut socket = None;
        let mut title = "Grizzco Lab: console".to_string();
        let mut times = None;
        let mut sound = None;
        while let Some(word) = words.next() {
            match word.as_str() {
                "--title" => title = words.next().ok_or("--title takes a title")?,
                "--times" => {
                    times = Some(PathBuf::from(words.next().ok_or("--times takes a file")?))
                }
                "--sound" => sound = Some(words.next().ok_or("--sound takes a source")?),
                _ if word.starts_with('-') => return Err(format!("unknown option {word}")),
                _ if socket.is_none() => socket = Some(PathBuf::from(word)),
                _ => return Err(format!("what is {word}?")),
            }
        }
        Ok(Self {
            socket: socket.ok_or(
                "usage: frame-viewer <socket> [--title TITLE] [--times FILE] [--sound SOURCE]",
            )?,
            title,
            times,
            sound,
        })
    }
}

/// SDL's name of a frame's pixels: its packed formats name a 32-bit word, so
/// the bytes R, G, B, A on a little-endian machine are `ABGR8888`
fn sdl_format(format: Format) -> PixelFormatEnum {
    match format {
        Format::Rgba => PixelFormatEnum::ABGR8888,
        Format::Bgra => PixelFormatEnum::ARGB8888,
        Format::Yuyv => PixelFormatEnum::YUY2,
    }
}

/// The frame the window shows, on the GPU
struct Picture<'a> {
    texture: Texture<'a>,
    format: Format,
    size: (u32, u32),
}

impl<'a> Picture<'a> {
    /// A texture for frames like `frame`, and the window's scale set to them
    fn new(
        creator: &'a TextureCreator<WindowContext>,
        canvas: &mut Canvas<Window>,
        frame: &Frame,
    ) -> Result<Self, String> {
        let header = &frame.header;
        let mut texture = creator
            .create_texture_streaming(sdl_format(header.format), header.width, header.height)
            .map_err(|e| e.to_string())?;
        // The emulator's alpha is whatever its game left there
        texture.set_blend_mode(BlendMode::None);
        canvas
            .set_logical_size(header.width, header.height)
            .map_err(|e| e.to_string())?;
        Ok(Self {
            texture,
            format: header.format,
            size: (header.width, header.height),
        })
    }

    fn fits(&self, frame: &Frame) -> bool {
        self.format == frame.header.format && self.size == (frame.header.width, frame.header.height)
    }

    /// Upload a frame's pixels
    fn upload(&mut self, frame: &Frame) -> Result<(), String> {
        let pitch = self.size.0 as usize * self.format.bytes_per_pixel();
        self.texture
            .update(None, &frame.pixels, pitch)
            .map_err(|e| e.to_string())
    }

    /// Draw it and swap, not waiting for the screen
    fn show(&self, canvas: &mut Canvas<Window>) -> Result<(), String> {
        canvas.set_draw_color(Color::BLACK);
        canvas.clear();
        canvas.copy(&self.texture, None, None)?;
        canvas.present();
        Ok(())
    }
}

/// F, F11 and Esc on the window
fn set_fullscreen(canvas: &mut Canvas<Window>, on: bool) -> Result<(), String> {
    canvas.window_mut().set_fullscreen(if on {
        FullscreenType::Desktop
    } else {
        FullscreenType::Off
    })
}

/// The flag file when the Studio names none: beside the socket
fn default_mute_flag(socket: &Path) -> PathBuf {
    let mut path = socket.as_os_str().to_owned();
    path.push(".muted");
    PathBuf::from(path)
}

/// The window's title as the sound stands
fn title_of(title: &str, muted: bool) -> String {
    if muted {
        format!("{title} (muted)")
    } else {
        title.to_string()
    }
}

/// Show frames until told to quit
fn run(args: &Args, newest: &Newest, mut sound: Option<sound::Sound>) -> Result<(), String> {
    let sdl = sdl2::init()?;
    let video = sdl.video()?;
    sdl2::hint::set("SDL_RENDER_DRIVER", "opengl");
    sdl2::hint::set("SDL_RENDER_SCALE_QUALITY", "linear");
    let window = video
        .window(&args.title, START_SIZE.0, START_SIZE.1)
        .position_centered()
        .resizable()
        .opengl()
        .build()
        .map_err(|e| e.to_string())?;
    // No vsync on the swap: a frame goes out the moment it is drawn
    let mut canvas = window.into_canvas().build().map_err(|e| e.to_string())?;
    println!("Window open, drawn by {}", canvas.info().name);
    canvas.set_draw_color(Color::BLACK);
    canvas.clear();
    canvas.present();
    let creator = canvas.texture_creator();
    let mut events = sdl.event_pump()?;
    let mut picture: Option<Picture> = None;
    let mut fullscreen = false;
    let mut times = args
        .times
        .as_ref()
        .map(File::create)
        .transpose()
        .map_err(|e| format!("cannot write the times: {e}"))?
        .map(BufWriter::new);

    loop {
        let mut redraw = false;
        if let Some(muted) = sound.as_mut().and_then(sound::Sound::follow) {
            canvas
                .window_mut()
                .set_title(&title_of(&args.title, muted))
                .map_err(|e| e.to_string())?;
        }
        for event in events.poll_iter() {
            match event {
                Event::Quit { .. }
                | Event::KeyDown {
                    keycode: Some(Keycode::Q),
                    ..
                } => return Ok(()),
                Event::KeyDown {
                    keycode: Some(Keycode::F | Keycode::F11),
                    repeat: false,
                    ..
                } => {
                    fullscreen = !fullscreen;
                    set_fullscreen(&mut canvas, fullscreen)?;
                }
                Event::KeyDown {
                    keycode: Some(Keycode::M),
                    repeat: false,
                    ..
                } => {
                    if let Some(sound) = &sound
                        && let Err(e) = sound.toggle()
                    {
                        println!("Cannot mute: {e}");
                    }
                }
                Event::KeyDown {
                    keycode: Some(Keycode::Escape),
                    ..
                } if fullscreen => {
                    fullscreen = false;
                    set_fullscreen(&mut canvas, false)?;
                }
                Event::Window {
                    win_event: WindowEvent::Exposed | WindowEvent::SizeChanged(..),
                    ..
                } => redraw = true,
                _ => {}
            }
        }
        if let Some(frame) = newest.take(EVENTS_EVERY) {
            if !picture.as_ref().is_some_and(|picture| picture.fits(&frame)) {
                picture = Some(Picture::new(&creator, &mut canvas, &frame)?);
            }
            let shown = picture.as_mut().expect("just made");
            shown.upload(&frame)?;
            let uploaded = mono_ns();
            shown.show(&mut canvas)?;
            if let Some(times) = &mut times {
                let (header, received) = (frame.header, frame.received);
                writeln!(
                    times,
                    "{} {} {received} {uploaded} {}",
                    header.number,
                    header.presented,
                    mono_ns()
                )
                .map_err(|e| format!("cannot write the times: {e}"))?;
            }
            newest.give_back(frame.pixels);
        } else if redraw && let Some(picture) = &picture {
            picture.show(&mut canvas)?;
        }
    }
}

/// Remove the socket as this viewer leaves
fn remove_socket(path: &Path) {
    if let Err(e) = std::fs::remove_file(path) {
        eprintln!("Cannot remove {}: {e}", path.display());
    }
}

fn main() {
    let args = match Args::parse(std::env::args().skip(1)) {
        Ok(args) => args,
        Err(e) => {
            eprintln!("{e}");
            std::process::exit(2);
        }
    };
    // A steady 60 frames a second gains nothing from a variable refresh rate,
    // and entering it makes some panels black out for seconds. NVIDIA's GL
    // reads this when it loads, and no thread runs yet.
    if std::env::var_os("__GL_VRR_ALLOWED").is_none() {
        // SAFETY: the only thread so far
        unsafe { std::env::set_var("__GL_VRR_ALLOWED", "0") };
    }
    let listener = match frames::listen(&args.socket) {
        Ok(listener) => listener,
        Err(e) => {
            eprintln!("Cannot listen on {}: {e}", args.socket.display());
            std::process::exit(1);
        }
    };
    let newest = Arc::new(Newest::default());
    let serving = Arc::clone(&newest);
    std::thread::spawn(move || frames::serve(listener, &serving));
    let sound = args.sound.clone().map(|source| {
        let flag = std::env::var_os(MUTE_FLAG_ENV)
            .map_or_else(|| default_mute_flag(&args.socket), PathBuf::from);
        sound::Sound::new(source, flag)
    });
    let result = run(&args, &newest, sound);
    remove_socket(&args.socket);
    if let Err(e) = result {
        eprintln!("The window failed: {e}");
        std::process::exit(1);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parsed(words: &[&str]) -> Result<Args, String> {
        Args::parse(words.iter().map(ToString::to_string))
    }

    #[test]
    fn the_command_line_reads() {
        let args = parsed(&[
            "/run/x.sock",
            "--title",
            "Game",
            "--times",
            "/tmp/t",
            "--sound",
            "game.monitor",
        ])
        .unwrap();
        assert_eq!(args.sound.as_deref(), Some("game.monitor"));
        assert_eq!(args.socket, Path::new("/run/x.sock"));
        assert_eq!(args.title, "Game");
        assert_eq!(args.times.as_deref(), Some(Path::new("/tmp/t")));
        assert!(parsed(&[]).is_err());
        assert!(parsed(&["a", "b"]).is_err());
        assert!(parsed(&["a", "--fast"]).is_err());
        assert!(parsed(&["a", "--title"]).is_err());
    }

    #[test]
    fn the_title_says_muted_and_the_flag_sits_beside_the_socket() {
        assert_eq!(title_of("Game", false), "Game");
        assert_eq!(title_of("Game", true), "Game (muted)");
        assert_eq!(
            default_mute_flag(Path::new("/run/x.sock")),
            Path::new("/run/x.sock.muted")
        );
    }

    #[test]
    fn bytes_r_g_b_a_are_what_sdl_calls_abgr() {
        assert_eq!(sdl_format(Format::Rgba), PixelFormatEnum::ABGR8888);
        assert_eq!(sdl_format(Format::Bgra), PixelFormatEnum::ARGB8888);
        assert_eq!(sdl_format(Format::Yuyv), PixelFormatEnum::YUY2);
    }
}
