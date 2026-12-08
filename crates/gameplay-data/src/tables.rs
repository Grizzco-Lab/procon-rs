//! The game's own tables that the numbers of a state file index: the
//! Salmonids' and golden eggs' kinds and states, the attacks' actors and
//! states, the players' motions, the stages' scene names and baskets, and the
//! water's height at each tide. They come from the game's files, so they are
//! not in the repository: a process reads them once, at run time, from
//! [`FILE`] in the local data folder ([`data_dir`]), the folder that also
//! holds what else is derived from the game (the bot's weapons, terrain grids
//! and navigation tables).
//!
//! What reads the game's memory or plays it needs them and says what is
//! missing ([`get`]: the file and the setting); what only names things, the
//! Game map and the Python bindings, does without them, its names unknown.

use alloc::boxed::Box;
use alloc::format;
use alloc::string::String;
use alloc::vec::Vec;
use anyhow::{Context, Result, anyhow, ensure};
use serde::Deserialize;
use std::path::PathBuf;
use std::sync::OnceLock;

/// The variable naming the local data folder
pub const DATA_VAR: &str = "GRIZZCO_DATA";

/// The tables' file in the data folder
pub const FILE: &str = "game-tables.json";

/// The folder of the local data derived from the game: `$GRIZZCO_DATA`, else
/// `$XDG_DATA_HOME/grizzco-lab`, else `~/.local/share/grizzco-lab`
pub fn data_dir() -> PathBuf {
    let var = |name: &str| std::env::var_os(name).filter(|v| !v.is_empty());
    if let Some(dir) = var(DATA_VAR) {
        return PathBuf::from(dir);
    }
    let data_home = var("XDG_DATA_HOME")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(var("HOME").unwrap_or_default()).join(".local/share"));
    data_home.join("grizzco-lab")
}

/// Where the tables are read from
pub fn path() -> PathBuf {
    data_dir().join(FILE)
}

/// The tables as the file has them
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct File {
    salmonid_kinds: Vec<String>,
    salmonid_common_states: Vec<String>,
    salmonid_own_states: Vec<Vec<String>>,
    egg_kinds: Vec<String>,
    egg_states: Vec<String>,
    attack_kinds: Vec<String>,
    attack_states: Vec<Vec<String>>,
    motions: Vec<String>,
    stages: Vec<String>,
    baskets: Vec<[[f32; 3]; 2]>,
    basket_layers: Vec<[Option<[f32; 3]>; 3]>,
    water: [f32; 3],
}

/// The game's tables, for the whole of a process
#[derive(Debug, PartialEq)]
pub struct Tables {
    /// Salmonid kinds in the game's pool order, which [`crate::state::Entity::kind`]
    /// indexes; each actor is `CoopEnemy<name>`, Lean's `CoopEnemyInfo` names the same
    pub salmonid_kinds: &'static [&'static str],
    /// The states every Salmonid starts with, 0 on
    pub salmonid_common_states: &'static [&'static str],
    /// A Salmonid's states from the first of its own on, by kind (the game's
    /// own table, read live; empty for kinds not read)
    pub salmonid_own_states: &'static [&'static [&'static str]],
    /// Golden egg kinds, each actor `CoopItem<name>`
    pub egg_kinds: &'static [&'static str],
    /// A golden egg's states as the game registers them
    pub egg_states: &'static [&'static str],
    /// The game's actor of each [`crate::state::Attack::kind`], its spawner's
    /// pool; empty for an Eel's point, a field of the Eel, and for 0, no kind
    pub attack_kinds: &'static [&'static str],
    /// A kind's states as [`crate::state::Attack::state`] indexes them, by kind;
    /// empty for a kind without one read
    pub attack_states: &'static [&'static [&'static str]],
    /// The motions' names by [`crate::state::Player::motion`], in the game's
    /// order; empty for an id without one
    pub motions: &'static [&'static str],
    /// The stages' scene names, which [`crate::state::Row::stage`] indexes
    pub stages: &'static [&'static str],
    /// Each stage's baskets from its placement file: the common one, then
    /// another layer's (world units)
    pub baskets: &'static [[[f32; 3]; 2]],
    /// By stage, for low, normal and high tide, what takes the common
    /// basket's place
    pub basket_layers: &'static [[Option<[f32; 3]>; 3]],
    /// The water's height at low, normal and high tide (Spawning Grounds')
    pub water: [f32; 3],
}

/// A list kept for the rest of the process
fn kept(names: Vec<String>) -> &'static [&'static str] {
    names
        .into_iter()
        .map(|name| &*Box::leak(name.into_boxed_str()))
        .collect::<Vec<&'static str>>()
        .leak()
}

impl Tables {
    /// The tables of a file's text, kept for the rest of the process
    pub fn parse(text: &str) -> Result<Self> {
        let file: File = serde_json::from_str(text)?;
        ensure!(
            file.baskets.len() == file.stages.len()
                && file.basket_layers.len() == file.stages.len(),
            "a basket for each stage"
        );
        ensure!(
            file.attack_states.len() == file.attack_kinds.len(),
            "states for each attack kind"
        );
        let nested = |lists: Vec<Vec<String>>| -> &'static [&'static [&'static str]] {
            lists.into_iter().map(kept).collect::<Vec<_>>().leak()
        };
        Ok(Self {
            salmonid_kinds: kept(file.salmonid_kinds),
            salmonid_common_states: kept(file.salmonid_common_states),
            salmonid_own_states: nested(file.salmonid_own_states),
            egg_kinds: kept(file.egg_kinds),
            egg_states: kept(file.egg_states),
            attack_kinds: kept(file.attack_kinds),
            attack_states: nested(file.attack_states),
            motions: kept(file.motions),
            stages: kept(file.stages),
            baskets: file.baskets.leak(),
            basket_layers: file.basket_layers.leak(),
            water: file.water,
        })
    }

    /// A motion's name; none for an id without one
    pub fn motion_name(&self, motion: u16) -> Option<&'static str> {
        self.motions
            .get(usize::from(motion))
            .copied()
            .filter(|name| !name.is_empty())
    }

    /// A Salmonid's [`crate::state::Entity::behaviour_state`] by name; none for
    /// a state without one
    pub fn salmonid_state_name(&self, kind: u8, state: u8) -> Option<&'static str> {
        let state = usize::from(state);
        self.salmonid_common_states.get(state).copied().or_else(|| {
            self.salmonid_own_states(kind)
                .get(state.checked_sub(self.salmonid_common_states.len())?)
                .copied()
        })
    }

    /// All the names of a kind's states from the first of its own on
    pub fn salmonid_own_states(&self, kind: u8) -> &'static [&'static str] {
        self.salmonid_own_states
            .get(usize::from(kind))
            .copied()
            .unwrap_or_default()
    }

    /// A kind's states as [`crate::state::Attack::state`] indexes them; empty
    /// for a kind without one read
    pub fn attack_states(&self, kind: u8) -> &'static [&'static str] {
        self.attack_states
            .get(usize::from(kind))
            .copied()
            .unwrap_or_default()
    }

    /// A stage's baskets: the common one, then another layer's (low tide's
    /// on most stages)
    pub fn baskets(&self, stage: u8) -> Option<[[f32; 3]; 2]> {
        self.baskets.get(usize::from(stage)).copied()
    }

    /// The basket of a stage at a tide, 0 low, 1 normal, 2 high: a tide's own
    /// layer's where it has one, else the common one; none for a stage or tide
    /// unknown
    pub fn basket_at(&self, stage: u8, tide: u8) -> Option<[f32; 3]> {
        let layers = self.basket_layers.get(usize::from(stage))?;
        let at_tide = *layers.get(usize::from(tide))?;
        at_tide.or_else(|| self.baskets(stage).map(|both| both[0]))
    }

    /// The water's height at a tide, 0 low, 1 normal, 2 (or any other) high
    pub fn water(&self, tide: u8) -> f32 {
        self.water[usize::from(tide.min(2))]
    }
}

/// The tables, read from [`path`] the first time; what is wrong, naming the
/// file and how to set its folder, when they cannot be read
pub fn get() -> Result<&'static Tables> {
    static TABLES: OnceLock<core::result::Result<Tables, String>> = OnceLock::new();
    TABLES
        .get_or_init(|| {
            let path = path();
            std::fs::read_to_string(&path)
                .with_context(|| format!("cannot read {}", path.display()))
                .and_then(|text| {
                    Tables::parse(&text).with_context(|| format!("{} does not read", path.display()))
                })
                .map_err(|e| {
                    format!(
                        "The game's tables are missing ({e:#}). They come from the game's files, so \
                         they are not in the repository: put {FILE} in the local data folder, \
                         ${DATA_VAR} (by default $XDG_DATA_HOME/grizzco-lab, else \
                         ~/.local/share/grizzco-lab)"
                    )
                })
        })
        .as_ref()
        .map_err(|e| anyhow!("{e}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A file's tables, small and made up
    const MADE_UP: &str = r#"{
        "salmonid_kinds": ["A", "B"],
        "salmonid_common_states": ["Wait", "Die"],
        "salmonid_own_states": [["Move"], []],
        "egg_kinds": ["Egg"],
        "egg_states": ["First", "Wait"],
        "attack_kinds": ["", "Bullet"],
        "attack_states": [[], ["Fly", "Land"]],
        "motions": ["Stand", "", "Swim"],
        "stages": ["One"],
        "baskets": [[[0.0, 1.0, 2.0], [3.0, 4.0, 5.5]]],
        "basket_layers": [[null, [6.0, 7.0, 8.0], null]],
        "water": [1.0, 2.0, 3.0]
    }"#;

    #[test]
    fn a_file_reads_into_the_tables() {
        let t = Tables::parse(MADE_UP).unwrap();
        assert_eq!(t.salmonid_kinds, ["A", "B"]);
        assert_eq!(t.salmonid_own_states[0], ["Move"]);
        assert_eq!(t.attack_states[1], ["Fly", "Land"]);
        assert_eq!(t.motions, ["Stand", "", "Swim"]);
        assert_eq!(t.baskets[0][1], [3.0, 4.0, 5.5]);
        assert_eq!(t.basket_layers[0], [None, Some([6.0, 7.0, 8.0]), None]);
        assert_eq!(t.water, [1.0, 2.0, 3.0]);
    }

    #[test]
    fn names_are_looked_up_by_number() {
        let t = Tables::parse(MADE_UP).unwrap();
        assert_eq!(t.motion_name(0), Some("Stand"));
        assert_eq!(t.motion_name(1), None);
        assert_eq!(t.motion_name(10_000), None);
        assert_eq!(t.salmonid_state_name(0, 1), Some("Die"));
        assert_eq!(t.salmonid_state_name(0, 2), Some("Move"));
        assert_eq!(t.salmonid_state_name(1, 2), None);
        assert_eq!(t.salmonid_state_name(30, 2), None);
        assert_eq!(t.attack_states(1), ["Fly", "Land"]);
        assert!(t.attack_states(0).is_empty() && t.attack_states(9).is_empty());
    }

    #[test]
    fn a_tide_has_its_basket_and_its_water() {
        let t = Tables::parse(MADE_UP).unwrap();
        assert_eq!(t.basket_at(0, 0), Some([0.0, 1.0, 2.0]));
        assert_eq!(t.basket_at(0, 1), Some([6.0, 7.0, 8.0]));
        assert_eq!(t.basket_at(0, 3), None);
        assert_eq!(t.basket_at(1, 0), None);
        assert_eq!(t.baskets(0).unwrap()[0], [0.0, 1.0, 2.0]);
        assert_eq!(t.baskets(1), None);
        assert_eq!((t.water(0), t.water(1), t.water(2)), (1.0, 2.0, 3.0));
        assert_eq!(t.water(u8::MAX), 3.0);
    }

    #[test]
    fn a_file_with_a_table_missing_or_out_of_step_does_not_read() {
        assert!(
            Tables::parse(&MADE_UP.replace(r#""water": [1.0, 2.0, 3.0]"#, r#""x": 1"#)).is_err()
        );
        assert!(
            Tables::parse(&MADE_UP.replace(r#""stages": ["One"]"#, r#""stages": []"#)).is_err()
        );
    }

    #[test]
    fn the_data_folder_is_the_variable_else_the_user_data_folder() {
        // Read the rule without touching the process's environment
        let dir = data_dir();
        match std::env::var_os(DATA_VAR).filter(|v| !v.is_empty()) {
            Some(set) => assert_eq!(dir, PathBuf::from(set)),
            None => assert!(dir.ends_with("grizzco-lab")),
        }
        assert_eq!(path().file_name().unwrap(), FILE);
    }
}
