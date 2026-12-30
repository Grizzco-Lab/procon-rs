//! The software console's programs, which the Studio's buttons start and stop
//!
//! `[video] console_command` is what brings an emulator up and keeps running
//! until told to stop (`tools/emulator/console.sh`). `window_command` is a
//! window on the desktop showing its picture from a frame socket
//! (`frame-viewer`), which comes and goes without touching the emulator.
//! `new_job_command` gets the player into a job (`tools/emulator/new_job.py`)
//! and ends by itself.
//!
//! Each is a [`Program`]: started from the page in a process group of its own,
//! like the Vision's detector, and stopped with the lab. What the console runs
//! reaches the lab as any console does: frames on the `frames:` input's
//! socket, the controller on `[proxy]`'s addresses.

use crate::predictor::end_group;
use anyhow::{Context, bail, ensure};
use serde::Serialize;
use std::io::{BufRead, BufReader, Read};
use std::os::unix::fs::FileTypeExt;
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::{Arc, Mutex};

/// Where X servers listen on this machine
const X_SOCKETS: &str = "/tmp/.X11-unix";

/// Names the window's mute flag to `frame-viewer`
pub const WINDOW_MUTE_ENV: &str = "FRAME_VIEWER_MUTE_FLAG";

/// What the page shows of a program
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ProgramStatus {
    /// The lab's own command runs
    pub running: bool,
    /// How the last one ended, while none runs
    pub ended: Option<String>,
    /// That was a failure, not an end of its own or being stopped
    pub failed: bool,
    /// The last line it wrote
    pub said: Option<String>,
    /// The command as run by hand
    pub command: String,
}

/// A command and the process the lab started, if it did
pub struct Program {
    /// What the logs call it
    name: &'static str,
    command: Vec<String>,
    /// Where relative paths of the command start: the config's folder
    dir: PathBuf,
    child: Mutex<Option<Child>>,
    ended: Mutex<Option<(String, bool)>>,
    said: Arc<Mutex<Option<String>>>,
}

impl Program {
    /// `dir` is the config's folder, which is empty for a config named
    /// without one (`--config config.toml`): the lab's own working folder
    pub fn new(name: &'static str, command: Vec<String>, dir: PathBuf) -> Self {
        Self {
            name,
            command,
            dir: if dir.as_os_str().is_empty() {
                PathBuf::from(".")
            } else {
                dir
            },
            child: Mutex::default(),
            ended: Mutex::default(),
            said: Arc::default(),
        }
    }

    /// `None` when no command is configured, and the page offers nothing
    pub fn status(&self) -> Option<ProgramStatus> {
        if self.command.is_empty() {
            return None;
        }
        let running = self.running();
        let ended = self.ended.lock().unwrap().clone();
        Some(ProgramStatus {
            running,
            failed: ended.as_ref().is_some_and(|(_, failed)| *failed),
            ended: ended.map(|(how, _)| how),
            said: self.said.lock().unwrap().clone(),
            command: self.command.join(" "),
        })
    }

    /// The process it started still runs; one that ended is noted
    pub fn running(&self) -> bool {
        let mut child = self.child.lock().unwrap();
        if let Some(running) = child.as_mut()
            && let Ok(Some(status)) = running.try_wait()
        {
            if status.success() {
                log::info!("The {} ended", self.name);
            } else {
                log::warn!("The {} ended: {status}", self.name);
            }
            *self.ended.lock().unwrap() = Some((status.to_string(), !status.success()));
            *child = None;
        }
        child.is_some()
    }

    /// Start the command with `env` beside the lab's own environment, unless
    /// the one started before still runs
    pub fn start(&self, env: &[(String, String)]) -> anyhow::Result<()> {
        self.start_as(&self.command, env)
    }

    /// The command as configured, which [`Self::start_as`] may build on
    pub fn command(&self) -> &[String] {
        &self.command
    }

    /// As [`Self::start`], running `command` in place of the configured one
    pub fn start_as(&self, command: &[String], env: &[(String, String)]) -> anyhow::Result<()> {
        let mut current = self.child.lock().unwrap();
        if let Some(child) = current.as_mut()
            && child.try_wait()?.is_none()
        {
            return Ok(());
        }
        let (program, args) = command
            .split_first()
            .with_context(|| format!("no command for the {}", self.name))?;
        ensure!(self.dir.is_dir(), "no folder {}", self.dir.display());
        // A group of its own: the terminal's Ctrl-C reaches the lab, which
        // stops it in order
        let mut child = Command::new(program)
            .args(args)
            .envs(env.iter().map(|(name, value)| (name, value)))
            .current_dir(&self.dir)
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .process_group(0)
            .spawn()
            .with_context(|| format!("cannot run {}", command.join(" ")))?;
        log::info!(
            "Started the {} (pid {}): {}",
            self.name,
            child.id(),
            self.command.join(" ")
        );
        *self.ended.lock().unwrap() = None;
        *self.said.lock().unwrap() = None;
        if let Some(stdout) = child.stdout.take() {
            self.listen(stdout);
        }
        if let Some(stderr) = child.stderr.take() {
            self.listen(stderr);
        }
        *current = Some(child);
        Ok(())
    }

    /// Log what it writes on `output` and keep the last line, on a thread
    /// that ends with the output
    fn listen(&self, output: impl Read + Send + 'static) {
        let name = self.name;
        let said = Arc::clone(&self.said);
        std::thread::spawn(move || {
            for line in BufReader::new(output).lines().map_while(Result::ok) {
                log::info!("{name}: {line}");
                if !line.trim().is_empty() {
                    *said.lock().unwrap() = Some(line);
                }
            }
        });
    }

    /// Stop the command the lab started, if it did; returns when it ended
    pub fn stop(&self) {
        // Taken out first: the status is not held up meanwhile
        let child = self.child.lock().unwrap().take();
        if let Some(mut child) = child
            && let Ok(None) = child.try_wait()
        {
            log::info!("Stopping the {} (pid {})", self.name, child.id());
            end_group(&mut child);
            *self.ended.lock().unwrap() = Some(("stopped".to_string(), false));
        }
    }
}

/// The software console's programs
pub struct Programs {
    /// The emulator (`[video] console_command`)
    pub console: Program,
    /// The window on the desktop (`window_command`)
    pub window: Program,
    /// Getting the player into a job (`new_job_command`)
    pub new_job: Program,
    /// The X display of the window, when the config names one
    /// (`window_display`)
    pub display: Option<String>,
    /// While this file exists the window plays no sound (`frame-viewer`'s
    /// flag, which its M key changes too); recordings go on reading the
    /// console's sink
    pub window_muted: PathBuf,
}

impl Programs {
    /// The window's sound is muted
    pub fn window_is_muted(&self) -> bool {
        self.window_muted.exists()
    }

    /// Mute the window's sound or let it play, whichever it did before
    pub fn mute_window(&self, muted: bool) -> anyhow::Result<()> {
        let flag = &self.window_muted;
        if muted {
            if let Some(folder) = flag.parent() {
                std::fs::create_dir_all(folder)?;
            }
            std::fs::File::create(flag)?;
        } else if let Err(e) = std::fs::remove_file(flag)
            && e.kind() != std::io::ErrorKind::NotFound
        {
            return Err(e.into());
        }
        Ok(())
    }

    /// Stop them all, the emulator last
    pub fn stop(&self) {
        self.new_job.stop();
        self.window.stop();
        self.console.stop();
    }
}

/// A desktop session's `DISPLAY` and `XAUTHORITY`, as far as they are known
#[derive(Debug, Default, Clone, PartialEq, Eq)]
struct Session {
    display: Option<String>,
    authority: Option<String>,
}

impl Session {
    /// What this source knows and the one before did not. A cookie belongs
    /// to its server, so a source naming another display adds nothing.
    fn or(self, other: Self) -> Self {
        if self.display.is_some() && other.display.is_some() && self.display != other.display {
            return self;
        }
        Self {
            display: self.display.or(other.display),
            authority: self.authority.or(other.authority),
        }
    }
}

/// The session in `systemctl --user show-environment`'s output: what the
/// desktop session told the user manager, where the lab runs as a unit
fn session_in_manager(output: &str) -> Session {
    let value = |name: &str| {
        output.lines().find_map(|line| {
            let value = line.strip_prefix(name)?.strip_prefix('=')?;
            Some(value.trim_matches(['\'', '"']).to_string())
        })
    };
    Session {
        display: value("DISPLAY").filter(|value| !value.is_empty()),
        authority: value("XAUTHORITY").filter(|value| !value.is_empty()),
    }
}

/// The server's number of a display on this machine: `:1`, `:1.0`, `unix:1`.
/// A display elsewhere has none.
fn display_number(display: &str) -> Option<&str> {
    let (host, rest) = display.split_once(':')?;
    if !matches!(host, "" | "unix" | "localhost") {
        return None;
    }
    let number = rest.split('.').next()?;
    (!number.is_empty() && number.bytes().all(|byte| byte.is_ascii_digit())).then_some(number)
}

/// The display of the only X server listening in `sockets`
fn only_server(sockets: &Path) -> Option<String> {
    let mut servers = std::fs::read_dir(sockets).ok()?.filter_map(|entry| {
        let entry = entry.ok()?;
        let number = entry.file_name().to_str()?.strip_prefix('X')?.to_string();
        entry
            .file_type()
            .ok()?
            .is_socket()
            .then(|| format!(":{number}"))
    });
    let server = servers.next()?;
    servers.next().is_none().then_some(server)
}

/// `DISPLAY` and `XAUTHORITY` from the sources in their order: the config's
/// display, the user manager's session, the lab's own environment, then the
/// only server on this machine with the usual cookie file. The display must
/// listen in `sockets` when it is on this machine: a stale one is an error
/// here, not a window that fails later.
fn resolve(
    configured: Option<&str>,
    manager: Session,
    own: Session,
    sockets: &Path,
    home: Option<&Path>,
) -> anyhow::Result<Vec<(String, String)>> {
    let session = Session {
        display: configured.map(str::to_string),
        authority: None,
    }
    .or(manager)
    .or(own)
    .or(Session {
        display: only_server(sockets),
        authority: None,
    });
    let Some(display) = session.display else {
        bail!(
            "no desktop session found: its X server does not listen in {X_SOCKETS}, or there \
             are several; set [video] window_display"
        );
    };
    if let Some(number) = display_number(&display)
        && !sockets.join(format!("X{number}")).exists()
    {
        bail!("no X server at {display}; set [video] window_display");
    }
    let mut env = vec![("DISPLAY".to_string(), display)];
    let authority = session.authority.or_else(|| {
        let file = home?.join(".Xauthority");
        file.exists().then(|| file.display().to_string())
    });
    if let Some(authority) = authority {
        env.push(("XAUTHORITY".to_string(), authority));
    }
    Ok(env)
}

/// What a window needs to open on the desktop: the session's real `DISPLAY`
/// and `XAUTHORITY`, read now, since a session starts and ends without the
/// lab knowing
pub fn desktop_env(configured: Option<&str>) -> anyhow::Result<Vec<(String, String)>> {
    let manager = Command::new("systemctl")
        .args(["--user", "show-environment"])
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .output()
        .map(|output| String::from_utf8_lossy(&output.stdout).into_owned())
        .unwrap_or_default();
    let variable = |name: &str| std::env::var(name).ok().filter(|value| !value.is_empty());
    resolve(
        configured,
        session_in_manager(&manager),
        Session {
            display: variable("DISPLAY"),
            authority: variable("XAUTHORITY"),
        },
        Path::new(X_SOCKETS),
        std::env::var_os("HOME").as_deref().map(Path::new),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use core::time::Duration;
    use std::os::unix::net::UnixListener;
    use std::time::Instant;

    fn shell(script: &str) -> Program {
        Program::new(
            "test",
            ["sh", "-c", script].map(String::from).to_vec(),
            std::env::temp_dir(),
        )
    }

    /// The status once it no longer says it runs
    fn ended(program: &Program) -> ProgramStatus {
        let deadline = Instant::now() + Duration::from_secs(5);
        loop {
            let status = program.status().unwrap();
            if !status.running || Instant::now() > deadline {
                return status;
            }
            std::thread::sleep(Duration::from_millis(20));
        }
    }

    /// The last line once it wrote one
    fn said(program: &Program) -> String {
        let deadline = Instant::now() + Duration::from_secs(5);
        loop {
            if let Some(line) = program.status().unwrap().said {
                return line;
            }
            assert!(Instant::now() < deadline, "it said nothing");
            std::thread::sleep(Duration::from_millis(20));
        }
    }

    /// A folder only this test uses
    #[test]
    fn muting_the_window_says_so_in_its_flag_and_either_way_twice_is_fine() {
        let none = |name| Program::new(name, Vec::new(), PathBuf::from("."));
        let programs = Programs {
            console: none("console"),
            window: none("window"),
            new_job: none("New job"),
            display: None,
            window_muted: scratch("mute").join("not-yet").join("window-muted"),
        };
        assert!(!programs.window_is_muted());
        programs.mute_window(false).unwrap();
        programs.mute_window(true).unwrap();
        programs.mute_window(true).unwrap();
        assert!(programs.window_is_muted());
        programs.mute_window(false).unwrap();
        assert!(!programs.window_is_muted());
    }

    fn scratch(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("console-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn session(display: &str, authority: &str) -> Session {
        Session {
            display: Some(display.to_string()),
            authority: Some(authority.to_string()),
        }
    }

    #[test]
    fn a_config_without_a_folder_runs_in_the_labs_own() {
        let program = Program::new("test", vec!["true".into()], PathBuf::new());
        assert!(program.dir.is_dir());
    }

    #[test]
    fn no_command_offers_nothing() {
        let program = Program::new("test", Vec::new(), std::env::temp_dir());
        assert_eq!(program.status(), None);
        assert!(program.start(&[]).is_err());
        program.stop();
    }

    #[test]
    fn it_starts_once_and_stops_with_its_group() {
        // A child of its own, which must go with the group
        let program = shell("sleep 300 & wait");
        program.start(&[]).unwrap();
        program.start(&[]).unwrap();
        let status = program.status().unwrap();
        assert!(status.running);
        assert_eq!(status.command, "sh -c sleep 300 & wait");
        program.stop();
        let status = program.status().unwrap();
        assert!(!status.running);
        assert_eq!(status.ended.as_deref(), Some("stopped"));
        assert!(!status.failed);
        // And again
        program.start(&[]).unwrap();
        let status = program.status().unwrap();
        assert!(status.running);
        assert_eq!(status.ended, None);
        program.stop();
    }

    #[test]
    fn how_it_ended_is_kept() {
        let program = shell("exit 3");
        program.start(&[]).unwrap();
        let status = ended(&program);
        assert!(!status.running);
        assert!(status.ended.unwrap().contains('3'));
        assert!(status.failed);
    }

    #[test]
    fn an_end_of_its_own_is_no_failure() {
        let program = shell("exit 0");
        program.start(&[]).unwrap();
        let status = ended(&program);
        assert!(status.ended.is_some());
        assert!(!status.failed);
    }

    #[test]
    fn its_last_line_and_its_environment_show() {
        // All on one output: two are read by a thread each, in no order
        let program = shell("exec >&2; echo first; echo \"$WHERE\"; echo; sleep 300");
        program
            .start(&[("WHERE".to_string(), "on the desktop".to_string())])
            .unwrap();
        let deadline = Instant::now() + Duration::from_secs(5);
        while said(&program) != "on the desktop" {
            assert!(Instant::now() < deadline);
            std::thread::sleep(Duration::from_millis(20));
        }
        program.stop();
        // Started again, what the last run said is gone
        let program = shell("sleep 300");
        program.start(&[]).unwrap();
        assert_eq!(program.status().unwrap().said, None);
        program.stop();
    }

    #[test]
    fn a_program_that_is_not_there_says_so() {
        let program = Program::new(
            "test",
            vec!["/nowhere/console.sh".to_string()],
            std::env::temp_dir(),
        );
        let error = format!("{:#}", program.start(&[]).unwrap_err());
        assert!(error.contains("/nowhere/console.sh"), "{error}");
        assert!(!program.status().unwrap().running);
    }

    #[test]
    fn programs_stop_together() {
        let programs = Programs {
            console: shell("sleep 300"),
            window: shell("sleep 300"),
            new_job: shell("sleep 300"),
            display: None,
            window_muted: PathBuf::from("/nonexistent/window-muted"),
        };
        programs.console.start(&[]).unwrap();
        programs.window.start(&[]).unwrap();
        programs.new_job.start(&[]).unwrap();
        programs.stop();
        assert!(!programs.console.running());
        assert!(!programs.window.running());
        assert!(!programs.new_job.running());
    }

    #[test]
    fn the_managers_environment_reads() {
        let output = "HOME=/home/a\nDISPLAY=:1\nXAUTHORITY=/home/a/.Xauthority\nDISPLAY_X=:9\n";
        assert_eq!(
            session_in_manager(output),
            session(":1", "/home/a/.Xauthority")
        );
        assert_eq!(session_in_manager("HOME=/home/a\n"), Session::default());
        assert_eq!(session_in_manager("DISPLAY=\n"), Session::default());
        assert_eq!(session_in_manager("DISPLAY=':2'\n").display.unwrap(), ":2");
    }

    #[test]
    fn displays_on_this_machine_have_numbers() {
        assert_eq!(display_number(":1"), Some("1"));
        assert_eq!(display_number(":1.0"), Some("1"));
        assert_eq!(display_number("unix:12"), Some("12"));
        assert_eq!(display_number("other:0"), None);
        assert_eq!(display_number(":"), None);
        assert_eq!(display_number("nothing"), None);
    }

    #[test]
    fn the_session_comes_from_the_config_then_the_manager_then_the_lab() {
        let sockets = scratch("sessions");
        let _one = UnixListener::bind(sockets.join("X1")).unwrap();
        let _two = UnixListener::bind(sockets.join("X2")).unwrap();
        let none = Session::default;
        let pair = |display: &str, authority: &str| {
            vec![
                ("DISPLAY".to_string(), display.to_string()),
                ("XAUTHORITY".to_string(), authority.to_string()),
            ]
        };

        // The manager's over the lab's, whatever the number is
        assert_eq!(
            resolve(
                None,
                session(":1", "/manager"),
                session(":2", "/own"),
                &sockets,
                None
            )
            .unwrap(),
            pair(":1", "/manager")
        );
        // The config names the display; the cookie of a source naming another
        // display is not for it
        assert_eq!(
            resolve(
                Some(":2"),
                session(":1", "/manager"),
                session(":2", "/own"),
                &sockets,
                None
            )
            .unwrap(),
            pair(":2", "/own")
        );
        // A unit without the session's variables has the lab's own
        assert_eq!(
            resolve(None, none(), session(":2", "/own"), &sockets, None).unwrap(),
            pair(":2", "/own")
        );
        // Two servers and nobody naming one: no guess
        let error = resolve(None, none(), none(), &sockets, None).unwrap_err();
        assert!(error.to_string().contains("window_display"), "{error}");
    }

    #[test]
    fn the_only_server_is_found_with_the_usual_cookie() {
        let sockets = scratch("only");
        let home = scratch("home");
        std::fs::write(home.join(".Xauthority"), b"").unwrap();
        let _one = UnixListener::bind(sockets.join("X7")).unwrap();
        // What is no socket is no server
        std::fs::write(sockets.join("X8"), b"").unwrap();
        assert_eq!(
            resolve(
                None,
                Session::default(),
                Session::default(),
                &sockets,
                Some(&home)
            )
            .unwrap(),
            vec![
                ("DISPLAY".to_string(), ":7".to_string()),
                (
                    "XAUTHORITY".to_string(),
                    home.join(".Xauthority").display().to_string()
                ),
            ]
        );
        // Without the file, none is named
        assert_eq!(
            resolve(
                Some(":7"),
                Session::default(),
                Session::default(),
                &sockets,
                Some(&sockets)
            )
            .unwrap(),
            vec![("DISPLAY".to_string(), ":7".to_string())]
        );
    }

    #[test]
    fn a_stale_display_is_refused_at_once() {
        let sockets = scratch("stale");
        let error = resolve(
            None,
            session(":5", "/manager"),
            Session::default(),
            &sockets,
            None,
        )
        .unwrap_err();
        assert!(error.to_string().contains("no X server at :5"), "{error}");
    }
}
