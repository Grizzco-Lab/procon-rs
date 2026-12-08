//! The console's sound while the window is open
//!
//! `--sound <source>` is the monitor of the console's own null sink, which
//! reaches the speakers only through this: a PulseAudio loopback from it to the
//! desktop's default output, loaded as the window opens and unloaded as it
//! closes. PulseAudio moves the samples, so the viewer's frames never wait for
//! them, and a slow output never reaches the emulator, whose sink has no one
//! to wait for.
//!
//! Muting ends the loopback alone, so the monitor goes on for recordings. A
//! file says it ([`MuteFlag`]), so the window's key and the Studio's button are
//! one switch, and the window comes back as it was left.

use std::fs::File;
use std::io;
use std::path::PathBuf;
use std::process::{Command, Output, Stdio};

/// How far the output may lag the sink, the loopback's target
const LATENCY_MS: u32 = 20;

/// Run `pactl` with these words
fn pactl(words: &[&str]) -> Result<Output, String> {
    let output = Command::new("pactl")
        .args(words)
        .stdin(Stdio::null())
        .output()
        .map_err(|e| format!("cannot run pactl: {e}"))?;
    if output.status.success() {
        Ok(output)
    } else {
        Err(String::from_utf8_lossy(&output.stderr).trim().to_string())
    }
}

/// The module numbers of loopbacks from `source` in `pactl list short modules`
fn loopbacks_of<'a>(modules: &'a str, source: &str) -> Vec<&'a str> {
    let wanted = format!("source={source}");
    modules
        .lines()
        .filter_map(|line| {
            let mut fields = line.split('\t');
            let number = fields.next()?;
            let name = fields.next()?;
            let args = fields.next()?;
            (name == "module-loopback" && args.split(' ').any(|arg| arg == wanted))
                .then_some(number)
        })
        .collect()
}

/// Muted while this file exists
pub struct MuteFlag {
    path: PathBuf,
    /// What [`MuteFlag::changed`] last said
    seen: Option<bool>,
}

impl MuteFlag {
    /// The flag at `path`, looked at from now on
    pub fn new(path: PathBuf) -> Self {
        Self { path, seen: None }
    }

    /// Mute if it plays, or play if it is muted
    fn toggle(&self) -> io::Result<()> {
        if self.path.exists() {
            std::fs::remove_file(&self.path)
        } else {
            File::create(&self.path).map(drop)
        }
    }

    /// Whether it is muted, the first time and after each change only
    fn changed(&mut self) -> Option<bool> {
        let muted = self.path.exists();
        (self.seen != Some(muted)).then(|| {
            self.seen = Some(muted);
            muted
        })
    }
}

/// The window's sound: a loopback from `source` unless the flag mutes it
pub struct Sound {
    source: String,
    flag: MuteFlag,
    loopback: Option<Loopback>,
}

impl Sound {
    /// Nothing plays until the first [`Sound::follow`]
    pub fn new(source: String, flag: PathBuf) -> Self {
        Self {
            source,
            flag: MuteFlag::new(flag),
            loopback: None,
        }
    }

    /// The window's key
    pub fn toggle(&self) -> io::Result<()> {
        self.flag.toggle()
    }

    /// Open or end the loopback as the flag now says. `Some(muted)` when that
    /// changed. A window without sound is still a window, so a loopback that
    /// cannot open is said once, and tried again at the next change.
    pub fn follow(&mut self) -> Option<bool> {
        let muted = self.flag.changed()?;
        self.loopback = if muted {
            None
        } else {
            Loopback::open(&self.source)
                .inspect_err(|e| println!("No sound from {}: {e}", self.source))
                .ok()
        };
        Some(muted)
    }
}

/// The loopback, there as long as this is
struct Loopback(String);

impl Loopback {
    /// Play `source` on the default output. One left by a window that was
    /// killed goes first, or the sound would play twice.
    fn open(source: &str) -> Result<Self, String> {
        let modules = pactl(&["list", "short", "modules"])?;
        let modules = String::from_utf8_lossy(&modules.stdout);
        for stale in loopbacks_of(&modules, source) {
            pactl(&["unload-module", stale])?;
        }
        let output = pactl(&[
            "load-module",
            "module-loopback",
            &format!("source={source}"),
            "source_dont_move=true",
            &format!("latency_msec={LATENCY_MS}"),
        ])?;
        Ok(Self(
            String::from_utf8_lossy(&output.stdout).trim().to_string(),
        ))
    }
}

impl Drop for Loopback {
    fn drop(&mut self) {
        if let Err(e) = pactl(&["unload-module", &self.0]) {
            eprintln!("Cannot end the sound: {e}");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_flag_is_one_switch_for_the_key_and_the_studio() {
        let path = std::env::temp_dir().join(format!("frame-viewer-mute-{}", std::process::id()));
        std::fs::remove_file(&path).ok();
        let mut flag = MuteFlag::new(path.clone());
        assert_eq!(flag.changed(), Some(false), "said the first time");
        assert_eq!(flag.changed(), None, "and not again");
        flag.toggle().unwrap();
        assert_eq!(flag.changed(), Some(true));
        assert_eq!(flag.changed(), None);
        // The Studio's button
        std::fs::remove_file(&path).unwrap();
        assert_eq!(flag.changed(), Some(false));
        flag.toggle().unwrap();
        flag.toggle().unwrap();
        assert_eq!(flag.changed(), None, "there and back between two looks");
        assert!(!path.exists());
    }

    #[test]
    fn only_loopbacks_of_this_source_are_found() {
        let modules = "\
0\tmodule-device-restore\t\t\n\
22\tmodule-null-sink\tsink_name=game\t\n\
23\tmodule-loopback\tsource=game.monitor source_dont_move=true latency_msec=20\t\n\
24\tmodule-loopback\tsource=other.monitor\t\n\
25\tmodule-loopback\tsource=game.monitor2\t\n\
26\tmodule-loopback\tsink=x source=game.monitor\t\n";
        assert_eq!(loopbacks_of(modules, "game.monitor"), ["23", "26"]);
        assert!(loopbacks_of(modules, "none.monitor").is_empty());
        assert!(loopbacks_of("", "game.monitor").is_empty());
    }
}
