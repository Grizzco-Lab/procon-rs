//! The next job's setup, the Studio's panel beside New job
//!
//! The panel's choices become arguments of `tools/emulator/new_job.py`, on top of
//! `[video] new_job_command`. The defaults add nothing to that command, so with
//! them New job runs exactly what the config says: Spawning Grounds, the
//! Splattershot, a fresh random seed. They are what is written into the game
//! before the press that jumps; the script reads back what the job got, and its
//! last line says so, which the panel shows.
//!
//! Of an event there is no choice: at the lowest hazard the game gives no event any
//! weight, so it is always day, and above it the seed and the hazard decide.

use anyhow::{Result, bail, ensure};
use serde::{Deserialize, Serialize};

/// The stage New job starts on when nothing else was ever asked for: what Flexlion's
/// Coop line holds after a boot
pub const DEFAULT_STAGE: &str = "Cop_Shakeup";

/// The weapon of the panel's defaults, the Splattershot
pub const DEFAULT_WEAPON: i32 = 20040;

/// The scenes Flexlion's Coop line can take, its Map, in its order
pub const STAGES: [&str; 14] = [
    "Cop_Carousel",
    "Cop_District00",
    "Cop_Factory",
    "Cop_Manbou00",
    "Cop_Section",
    "Cop_Shakedent",
    "Cop_Shakehighway",
    "Cop_Shakelift",
    "Cop_Shakerail",
    "Cop_Shakeship",
    "Cop_Shakespiral",
    "Cop_Shakeup",
    "Cop_Temple",
    "Cop_Upland",
];

/// The weapons a job takes when pinned: the job's pool as read live (52) and the
/// rare list (5). The game replaces any other id with a draw of its own.
pub const WEAPONS: [i32; 57] = [
    20000, 20010, 20020, 20030, 20040, 20050, 20060, 20070, 20080, 20090, 20200, 20210, 20220,
    20230, 20240, 20250, 20300, 20310, 20400, 21000, 21010, 21020, 21030, 21100, 21110, 22000,
    22010, 22030, 22050, 22060, 23000, 23010, 23020, 23030, 23040, 24000, 24010, 24020, 24030,
    24040, 25000, 25010, 25020, 25030, 25040, 26000, 26010, 26020, 26030, 27000, 27010, 27020,
    20900, 22900, 23900, 26900, 27900,
];

/// How many waves a job's tides are chosen for
pub const WAVES: usize = 5;

/// A wave's water, as asked for
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Tide {
    /// Whatever the seed gives
    #[default]
    Any,
    Low,
    Normal,
    High,
}

impl Tide {
    /// `--tide`'s word
    fn word(self) -> &'static str {
        match self {
            Self::Any => "any",
            Self::Low => "low",
            Self::Normal => "normal",
            Self::High => "high",
        }
    }
}

/// The highest hazard the game has, in percent
pub const MAX_HAZARD: u32 = 333;

/// What the next job is to be
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct JobSetup {
    /// [`STAGES`]
    pub stage: String,
    /// A typed seed, as `new_job.py` shows them; none for a fresh random one
    pub seed: Option<String>,
    /// [`WEAPONS`] on every wave; none for what the game draws
    pub weapon: Option<i32>,
    /// By wave; anything but any searches a fresh seed for it
    pub tides: [Tide; WAVES],
    /// In percent; 0 is the lowest, what a job has when nothing is written
    pub hazard: u32,
}

impl Default for JobSetup {
    fn default() -> Self {
        Self {
            stage: DEFAULT_STAGE.to_string(),
            seed: None,
            weapon: Some(DEFAULT_WEAPON),
            tides: [Tide::Any; WAVES],
            hazard: 0,
        }
    }
}

/// Four words of hex, with `-` or spaces between them or none, as the one form the
/// script reads; an all-zero seed is the game's "none"
fn typed_seed(text: &str) -> Result<String> {
    let digits: String = text
        .chars()
        .filter(|c| !matches!(c, '-' | ' ' | ','))
        .collect();
    ensure!(
        digits.len() == 32 && digits.chars().all(|c| c.is_ascii_hexdigit()),
        "a seed is four words of eight hex digits"
    );
    ensure!(digits.chars().any(|c| c != '0'), "an all-zero seed is none");
    let digits = digits.to_ascii_lowercase();
    Ok(alloc::format!(
        "{}-{}-{}-{}",
        &digits[..8],
        &digits[8..16],
        &digits[16..24],
        &digits[24..]
    ))
}

impl JobSetup {
    /// The same setup in its one form, or why it cannot be asked for
    pub fn checked(mut self) -> Result<Self> {
        if !STAGES.contains(&self.stage.as_str()) {
            bail!("no stage {}", self.stage);
        }
        if let Some(weapon) = self.weapon {
            ensure!(
                WEAPONS.contains(&weapon),
                "a job cannot take weapon {weapon}"
            );
        }
        ensure!(
            self.hazard <= MAX_HAZARD,
            "the highest hazard is {MAX_HAZARD} %"
        );
        ensure!(
            self.hazard == 0 || self.tides.iter().all(|tide| *tide == Tide::Any),
            "tides can be asked for at the lowest hazard only"
        );
        if let Some(seed) = &self.seed {
            self.seed = Some(typed_seed(seed)?);
            ensure!(
                self.tides.iter().all(|tide| *tide == Tide::Any),
                "a typed seed decides the tides itself"
            );
        }
        Ok(self)
    }

    /// Whether a job of this setup leaves Flexlion's Coop line on another stage than
    /// a boot does
    pub fn moves_the_stage(&self) -> bool {
        self.stage != DEFAULT_STAGE
    }

    /// Whether a job of this setup leaves another hazard in the game's setting
    pub fn moves_the_hazard(&self) -> bool {
        self.hazard != 0
    }

    /// `base`, the configured command, with this setup. A choice it already holds adds
    /// nothing, so the defaults are the command itself. `stage_moved` and `hazard_moved`
    /// say a job before this one left the Coop line or the setting's Difficulty
    /// elsewhere, which stays until written.
    pub fn command(&self, base: &[String], stage_moved: bool, hazard_moved: bool) -> Vec<String> {
        let mut command = base.to_vec();
        let has = |command: &[String], flag: &str, value: &str| {
            command
                .windows(2)
                .any(|pair| pair[0] == flag && pair[1] == value)
        };
        match self.weapon {
            Some(weapon) if has(&command, "--weapon", &weapon.to_string()) => {}
            Some(weapon) => {
                without_value(&mut command, "--weapon");
                command.retain(|arg| arg != "--game-weapon");
                command.extend(["--weapon".to_string(), weapon.to_string()]);
            }
            None => {
                without_value(&mut command, "--weapon");
                if !command.iter().any(|arg| arg == "--game-weapon") {
                    command.push("--game-weapon".to_string());
                }
            }
        }
        match &self.seed {
            Some(seed) => {
                command.retain(|arg| arg != "--random-seed");
                without_value(&mut command, "--seed");
                command.extend(["--seed".to_string(), seed.clone()]);
            }
            None => {
                without_value(&mut command, "--seed");
                if !command.iter().any(|arg| arg == "--random-seed") {
                    command.push("--random-seed".to_string());
                }
            }
        }
        if self.moves_the_stage() || stage_moved {
            command.extend(["--stage".to_string(), self.stage.clone()]);
        }
        if self.tides.iter().any(|tide| *tide != Tide::Any) {
            let words: Vec<&str> = self.tides.iter().map(|tide| tide.word()).collect();
            command.extend(["--tide".to_string(), words.join(",")]);
        }
        if self.moves_the_hazard() {
            command.extend(["--difficulty".to_string(), (self.hazard * 5).to_string()]);
        } else if hazard_moved {
            command.extend(["--difficulty".to_string(), "-1".to_string()]);
        }
        command
    }
}

/// `command` without `flag` and the value after it, wherever they are
fn without_value(command: &mut Vec<String>, flag: &str) {
    while let Some(at) = command.iter().position(|arg| arg == flag) {
        let end = (at + 2).min(command.len());
        command.drain(at..end);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Tonight's `[video] new_job_command`
    fn base() -> Vec<String> {
        [
            "tools/emulator/new_job.py",
            "--mem",
            "mem.sock",
            "--replay",
            "127.0.0.1:7332",
            "--frames",
            "frames-agent.sock",
            "--weapon",
            "20040",
            "--random-seed",
        ]
        .map(String::from)
        .to_vec()
    }

    #[test]
    fn the_defaults_are_the_configured_command_itself() {
        assert_eq!(JobSetup::default().command(&base(), false, false), base());
    }

    #[test]
    fn a_config_without_them_gets_the_defaults_the_panel_says() {
        let command = JobSetup::default().command(&base()[..7], false, false);
        assert_eq!(command, base());
    }

    #[test]
    fn each_choice_reaches_the_command() {
        let setup = JobSetup {
            stage: "Cop_Temple".to_string(),
            seed: Some("00000001-00000000-00000000-00000000".to_string()),
            weapon: Some(20010),
            ..JobSetup::default()
        };
        let command = setup.command(&base(), false, false).join(" ");
        assert!(command.ends_with(
            "--frames frames-agent.sock --weapon 20010 --seed \
             00000001-00000000-00000000-00000000 --stage Cop_Temple"
        ));
        assert!(!command.contains("--random-seed"));
        assert!(!command.contains("20040"));
    }

    #[test]
    fn the_games_weapons_and_tides() {
        let mut setup = JobSetup {
            weapon: None,
            ..JobSetup::default()
        };
        setup.tides[1] = Tide::High;
        let command = setup.command(&base(), false, false).join(" ");
        assert!(command.ends_with("--random-seed --game-weapon --tide any,high,any,any,any"));
        assert!(!command.contains("--weapon"));
    }

    #[test]
    fn the_stage_goes_back_once_it_was_moved() {
        let command = JobSetup::default().command(&base(), true, false).join(" ");
        assert!(command.ends_with("--stage Cop_Shakeup"));
    }

    #[test]
    fn a_hazard_is_written_and_then_written_back() {
        let setup = JobSetup {
            hazard: 100,
            ..JobSetup::default()
        };
        assert!(
            setup
                .command(&base(), false, false)
                .join(" ")
                .ends_with("--difficulty 500")
        );
        assert!(
            JobSetup::default()
                .command(&base(), false, true)
                .join(" ")
                .ends_with("--difficulty -1")
        );
    }

    #[test]
    fn what_cannot_be_asked_for_is_refused() {
        let with = |change: fn(&mut JobSetup)| {
            let mut setup = JobSetup::default();
            change(&mut setup);
            setup.checked()
        };
        assert!(with(|s| s.stage = "Cop_Tutorial".to_string()).is_err());
        assert!(with(|s| s.weapon = Some(1)).is_err());
        assert!(with(|s| s.hazard = 334).is_err());
        assert!(
            with(|s| {
                s.hazard = 100;
                s.tides[0] = Tide::Low;
            })
            .is_err()
        );
        assert!(with(|s| s.seed = Some("12".to_string())).is_err());
        assert!(with(|s| s.seed = Some("0".repeat(32))).is_err());
        assert!(
            with(|s| {
                s.seed = Some("1".repeat(32));
                s.tides[0] = Tide::Low;
            })
            .is_err()
        );
        let typed = with(|s| s.seed = Some("ABCDEF01 00000000 00000000 00000002".to_string()));
        assert_eq!(
            typed.unwrap().seed.unwrap(),
            "abcdef01-00000000-00000000-00000002"
        );
    }

    #[test]
    fn the_page_offers_what_the_lab_takes() {
        let page = include_str!("../../web/job-setup.js");
        for weapon in WEAPONS {
            assert!(page.contains(&weapon.to_string()), "{weapon}");
        }
        for stage in STAGES {
            assert!(page.contains(stage), "{stage}");
        }
    }
}
