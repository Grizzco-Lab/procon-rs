//! The reward a recorded session earned, for the Inkspector
//!
//! AgentZero's `agentzero-session-reward` walks a session's `state.bin` through
//! the RL loop's reward table and writes `reward.jsonl` and `reward.json` into
//! the session's folder. This runs it on a thread, one at a time, as the
//! Predictor runs `uv run` in `[predictor] agentzero`, and keeps what
//! `reward.json` says, since the folder may be on the rclone mount:
//!
//! - `GET reward?s=` answers from memory: `state` (the session has a
//!   `state.bin`), `reward` (`reward.json`, null when not computed), `running`,
//!   `said` (the run's last line), `error` (why the last run failed),
//!   `refreshing` (the files are being read again). `202` while its folder is
//!   read the first time.
//! - `POST reward` with `{"s"}` starts the run; refused while a session records,
//!   so nothing takes from a recording, and while another run goes.

use crate::exit;
use crate::predictor::plain;
use anyhow::{Result, bail};
use serde_json::{Value, json};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// A session's game state, without which nothing can be computed
const STATE_FILE: &str = "state.bin";
/// What the run leaves in the folder
const SUMMARY_FILE: &str = "reward.json";
/// What's kept is read again after this, for a run by hand on the command line
const READ_AGAIN_AFTER: Duration = Duration::from_secs(30);

/// What's known of one session
#[derive(Default)]
struct Kept {
    /// Its folder has been read at least once
    read: bool,
    /// When it was last asked to be read
    asked: Option<Instant>,
    reading: bool,
    state: bool,
    reward: Option<Arc<Value>>,
    running: bool,
    said: Option<String>,
    error: Option<String>,
}

/// The sessions asked about, and the program that computes one
pub struct Rewards {
    /// The command, to which the session's folder is added
    command: Vec<String>,
    /// Where it runs: AgentZero's folder
    dir: PathBuf,
    kept: Arc<Mutex<HashMap<String, Kept>>>,
}

impl Rewards {
    /// `uv run agentzero-session-reward` in AgentZero's folder
    pub fn new(agentzero: PathBuf) -> Self {
        Self::with_command(
            ["uv", "run", "agentzero-session-reward"]
                .map(String::from)
                .to_vec(),
            agentzero,
        )
    }

    fn with_command(command: Vec<String>, dir: PathBuf) -> Self {
        Self {
            command,
            dir,
            kept: Arc::default(),
        }
    }

    /// Read a session's folder on a thread: its `state.bin` and `reward.json`
    fn read_on_thread(&self, name: &str, folder: &Path) {
        let kept = Arc::clone(&self.kept);
        let name = name.to_string();
        let folder = folder.to_path_buf();
        std::thread::spawn(move || {
            let _busy = exit::Busy::new(format!("reading the reward of {name}"));
            let state = folder.join(STATE_FILE).is_file();
            let reward = read_summary(&folder);
            let mut kept = kept.lock().unwrap();
            let entry = kept.entry(name).or_default();
            entry.read = true;
            entry.reading = false;
            entry.state = state;
            entry.reward = reward.map(Arc::new);
        });
    }

    /// The answer for a session, none while its folder is read the first time
    pub fn status(&self, name: &str, folder: &Path) -> Option<Value> {
        let mut kept = self.kept.lock().unwrap();
        let entry = kept.entry(name.to_string()).or_default();
        let stale = entry
            .asked
            .is_none_or(|asked| asked.elapsed() >= READ_AGAIN_AFTER);
        if stale && !entry.reading && !entry.running {
            entry.asked = Some(Instant::now());
            entry.reading = true;
            self.read_on_thread(name, folder);
        }
        if !entry.read {
            return None;
        }
        Some(json!({
            "state": entry.state,
            "reward": entry.reward.as_deref(),
            "running": entry.running,
            "said": entry.said,
            "error": entry.error,
            "refreshing": entry.reading,
        }))
    }

    /// Start computing a session
    pub fn start(&self, name: &str, folder: &Path) -> Result<()> {
        let mut kept = self.kept.lock().unwrap();
        if let Some((other, _)) = kept.iter().find(|(_, entry)| entry.running) {
            bail!("the reward of {other} is being computed");
        }
        let entry = kept.entry(name.to_string()).or_default();
        entry.running = true;
        entry.said = None;
        entry.error = None;
        drop(kept);

        let (program, arguments) = self.command.split_first().expect("a command");
        let mut command = Command::new(program);
        plain(command.args(arguments).arg(folder))
            .current_dir(&self.dir)
            .stdin(Stdio::null());
        let kept = Arc::clone(&self.kept);
        let name = name.to_string();
        let folder = folder.to_path_buf();
        std::thread::spawn(move || {
            let _busy = exit::Busy::new(format!("computing the reward of {name}"));
            let output = command.output();
            let reward = read_summary(&folder);
            let mut kept = kept.lock().unwrap();
            let entry = kept.entry(name.clone()).or_default();
            entry.running = false;
            entry.read = true;
            entry.reading = false;
            entry.state = folder.join(STATE_FILE).is_file();
            entry.asked = Some(Instant::now());
            match output {
                Ok(output) => {
                    entry.said = last_line(&output.stdout);
                    if !output.status.success() {
                        let why =
                            last_line(&output.stderr).unwrap_or_else(|| output.status.to_string());
                        log::warn!("The reward of {name} failed: {why}");
                        entry.error = Some(why);
                    }
                }
                Err(e) => {
                    log::warn!("The reward of {name} did not start: {e}");
                    entry.error = Some(format!("cannot run the command: {e}"));
                }
            }
            entry.reward = reward.map(Arc::new);
        });
        Ok(())
    }
}

/// `reward.json` of a folder, if it is there and reads
fn read_summary(folder: &Path) -> Option<Value> {
    let text = std::fs::read(folder.join(SUMMARY_FILE)).ok()?;
    serde_json::from_slice(&text)
        .inspect_err(|e| log::warn!("Cannot read {SUMMARY_FILE} in {}: {e}", folder.display()))
        .ok()
}

/// The last line with something on it
fn last_line(output: &[u8]) -> Option<String> {
    String::from_utf8_lossy(output)
        .lines()
        .rfind(|line| !line.trim().is_empty())
        .map(str::to_string)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn folder(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("reward-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn shell(script: &str) -> Rewards {
        let command = ["sh", "-c", script, "script"].map(String::from).to_vec();
        Rewards::with_command(command, std::env::temp_dir())
    }

    /// Ask until it answers and until `done` says so
    fn wait(rewards: &Rewards, name: &str, dir: &Path, done: impl Fn(&Value) -> bool) -> Value {
        let deadline = Instant::now() + Duration::from_secs(10);
        loop {
            if let Some(answer) = rewards.status(name, dir)
                && done(&answer)
            {
                return answer;
            }
            assert!(Instant::now() < deadline, "no answer in time");
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    #[test]
    fn a_folder_is_read_on_a_thread_and_says_what_it_has() {
        let dir = folder("read");
        let rewards = shell("true");
        std::fs::write(dir.join(STATE_FILE), b"x").unwrap();
        std::fs::write(dir.join(SUMMARY_FILE), br#"{"total": 3.5}"#).unwrap();
        let answer = wait(&rewards, "s", &dir, |_| true);
        assert_eq!(answer["state"], true);
        assert_eq!(answer["reward"]["total"], 3.5);
        assert_eq!(answer["running"], false);
    }

    #[test]
    fn a_session_without_game_state_says_so() {
        let dir = folder("plain");
        let answer = wait(&shell("true"), "s", &dir, |_| true);
        assert_eq!(answer["state"], false);
        assert_eq!(answer["reward"], Value::Null);
    }

    #[test]
    fn a_run_leaves_its_summary_and_last_line() {
        let dir = folder("run");
        let rewards =
            shell(r#"echo first; echo '{"total": 7}' > "$1/reward.json"; echo +7.00 over 1 job"#);
        std::fs::write(dir.join(STATE_FILE), b"x").unwrap();
        rewards.start("s", &dir).unwrap();
        let answer = wait(&rewards, "s", &dir, |a| a["running"] == false);
        assert_eq!(answer["reward"]["total"], 7);
        assert_eq!(answer["said"], "+7.00 over 1 job");
        assert_eq!(answer["error"], Value::Null);
    }

    #[test]
    fn a_failed_run_says_why_and_keeps_an_earlier_summary() {
        let dir = folder("failed");
        std::fs::write(dir.join(SUMMARY_FILE), br#"{"total": 1}"#).unwrap();
        let rewards = shell("echo cannot read it >&2; exit 1");
        rewards.start("s", &dir).unwrap();
        let answer = wait(&rewards, "s", &dir, |a| a["running"] == false);
        assert_eq!(answer["error"], "cannot read it");
        assert_eq!(answer["reward"]["total"], 1);
    }

    #[test]
    fn one_run_at_a_time() {
        let dir = folder("once");
        let rewards = shell("sleep 0.2");
        rewards.start("s", &dir).unwrap();
        let refused = rewards.start("t", &dir).unwrap_err().to_string();
        assert!(refused.contains("the reward of s"), "{refused}");
        wait(&rewards, "s", &dir, |a| a["running"] == false);
        rewards.start("t", &dir).unwrap();
    }

    #[test]
    fn a_command_that_is_not_there_says_so() {
        let dir = folder("missing");
        let rewards = Rewards::with_command(vec!["/no/such/program".into()], std::env::temp_dir());
        rewards.start("s", &dir).unwrap();
        let answer = wait(&rewards, "s", &dir, |a| a["running"] == false);
        assert!(answer["error"].as_str().unwrap().contains("cannot run"));
    }
}
