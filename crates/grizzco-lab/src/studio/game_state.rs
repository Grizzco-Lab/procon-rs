//! What the game's memory holds, frame by frame, from a software console
//!
//! `[video] mem_socket` names the emulator's memory socket
//! ([`crate::studio::guest_memory`]). A thread of its own reads it while a
//! session records, the bot's runs included, and while the Studio's map asks,
//! and writes `state.bin` ([`gameplay_data::state`] has the format and how far
//! each field is known). It never holds anything up: the frames go their own
//! way through the frame socket, and a reader that falls behind takes the
//! newest present when it is free, so the gap in `f` shows what it skipped.
//!
//! # Reads
//!
//! Every read and check is ported from the reverse engineering's samplers
//! (`sample_job.py`, `sample_player_fields.py`, `sample_player_index.py`,
//! `sample_camera.py`, `sample_actor_pools.py`), offsets for game version 11.3.0
//! only: another build's main module is refused by its SHA-256.
//!
//! A row is one request, so its values are as near one moment as the socket
//! allows (no read pauses the guest):
//!
//! - [`Plan`] holds the addresses a frame needs, found by a walk of the game's
//!   structures as the samplers make it, every [`WALK_EVERY`] and whenever a
//!   frame finds that a root, a pool's head or a handle moved.
//! - Knowing which pool records are active is the costly part, 286 records in a
//!   job. An actor stays with its record for the whole job (no record of the
//!   played job changed its control block, actor or generation, also when used
//!   again), so a frame asks 4 bytes of each actor, its lifecycle, and only for
//!   the records active last frame the rest. A record the walk found no actor
//!   for has its handle asked instead, and a change there walks at once. So a
//!   new actor under a record with an actor (never seen) shows at the next walk
//!   at the latest.
//! - A record active for the first time in the row costs a second request.
//! - Attacks are actors of the spawner's pools, found by name in its tree
//!   ([`Attacks`]): a walk per job, repeated until the pools are there and after
//!   that only checked, and in a frame as Salmonids are, 4 bytes of each actor and
//!   the rest of the active ones.
//!
//! What a frame reads is checked as the samplers do: handle and control block
//! against what the walk found, lifecycle 4, exact actor names, the egg's
//! behaviour by its type and its actor. Anything that fails makes that row's
//! collection unknown and walks again.

use crate::studio::guest_memory::{GuestMemory, Module, Reply};
use crate::studio::video::mono_ns;
use alloc::collections::BTreeMap;
use alloc::sync::Arc;
use anyhow::{Context, Result, bail};
use core::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use core::time::Duration;
use gameplay_data::state::{
    ATTACK_BOMB, ATTACK_CANNON, ATTACK_EEL_POINT, ATTACK_MISSILE, ATTACK_OWN_BOMB,
    ATTACK_RAIN_BOMB, ATTACK_RAIN_CLOUD, ATTACK_SHOCKWAVE, ATTACK_SHOT, Attack, Camera,
    ENTITY_BOMB_OUT, EggCounts, Entity, FLAG_CAMERA, FLAG_CAMERA_OFFSET, FLAG_IN_JOB, FileHeader,
    HP_RECEIVERS, HP_RECEIVERS_PAST, PLAYER_SLOTS, Player, Row, STATE_FILE, UNKNOWN_I8,
    UNKNOWN_I16, UNKNOWN_I32, UNKNOWN_U8, UNKNOWN_U16, UNKNOWN_U32, WEAK_POINTS, attack_kinds,
    attack_state_names, basket_at, baskets, egg_kinds, motion_name, salmonid_kinds,
    salmonid_state_name, stages,
};
use serde_json::{Value, json};
use std::fs::File;
use std::io::{BufRead, BufWriter, Write};
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::sync::mpsc::{RecvTimeoutError, SyncSender, TrySendError, sync_channel};
use std::thread::JoinHandle;
use std::time::Instant;

/// SHA-256 of the main module every offset here belongs to: Splatoon 3, 11.3.0
const MAIN_SHA256: &str = "942420a731d52141f97d70baacf7c61ac871de5cebfed44efc39cc70dfcbfd52";

/// From one present to the next, ns, when the game runs at full rate
const FRAME_NS: u64 = 16_666_667;

/// How long after a present is due to read: a read before it finds the old `f`
/// and is asked again
const PRESENT_MARGIN_NS: u64 = 300_000;

/// How soon to ask again when no new present came
const AGAIN: Duration = Duration::from_millis(1);

/// How soon to ask again once presents stopped for [`STOPPED_AFTER_NS`]: a
/// load, a menu without pictures, or an emulator stopped
const AGAIN_STOPPED: Duration = Duration::from_millis(20);

/// No present for this long means presents stopped
const STOPPED_AFTER_NS: u64 = 100_000_000;

/// How often a walk finds the addresses again
const WALK_EVERY: Duration = Duration::from_secs(1);

/// How often a walk comes while an active Salmonid has no health to read
const WALK_SOON_EVERY: Duration = Duration::from_millis(100);

/// How often `info` is asked whether the game is still the same
const INFO_EVERY: Duration = Duration::from_secs(10);

/// How long after the last connection attempt to try again
const RECONNECT_AFTER: Duration = Duration::from_secs(1);

/// The rate of rows while only the page watches, ns between them: a person
/// sees nothing more at a map's size
const WATCH_GAP_NS: u64 = 66_000_000;

/// How long the map keeps the reader going after the page's last ask
const WATCH_FOR_NS: u64 = 2_000_000_000;

/// Rows queued for the file before a slow disk makes them drop: 4 s
const QUEUED_ROWS: usize = 240;

/// How often the file is flushed, so a crash loses at most this much
const FLUSH_EVERY: Duration = Duration::from_secs(1);

/// How many times a row is read when each read finds the plan out of date
const READS_OF_A_ROW: u32 = 2;

/// The largest pool the samplers took as real
const MAX_RECORDS: i32 = 4096;

// The game's roots, as offsets from the main module's base
const ROOT_JOB: usize = 0;
const ROOT_PLAYERS: usize = 1;
const ROOT_ERROR: usize = 2;
const ROOT_INDEX: usize = 3;
const ROOT_CAMERA: usize = 4;
const ROOT_SALMONIDS: usize = 5;
const ROOT_EGGS: usize = 6;
const ROOT_INK_KEY: usize = 7;
const ROOT_SCENES: usize = 8;
const ROOT_SPAWNER: usize = 9;
const ROOTS: [u64; 10] = [
    0x6083a38, 0x607ad98, 0x604cc90, 0x6048568, 0x604eeb8, 0x607ff18, 0x6083970, 0x6001130,
    0x61f6878, 0x6049ca0,
];

// The waves' table: R64(R64(main + WAVES_HOLDER)) + WAVES_AT, a row a wave, set for all
// five as the job starts: the tide at +4, the event at +0x10
const WAVES_HOLDER: u64 = 0x5f28cd8;
const WAVES_AT: u64 = 0x5bc;
const WAVE_ROW: usize = 0x14;
const WAVE_ROWS: usize = 5;
const WAVE_TIDE: usize = 4;
const WAVE_EVENT: usize = 0x10;

// The job: wave and timer
const JOB_WAVE: u64 = 0x48;
const JOB_TIMER: u64 = 0x5c;
// Player data: the quota, and per player slot the eggs
const PLAYERS_QUOTA: u64 = 0xefc;
const PLAYERS_EGGS: u64 = 0x370;
const PLAYERS_EGGS_STEP: u64 = 0x284;
// The error manager: the application error's id
const ERROR_ID: u64 = 0x40;
// The global player index
const INDEX_HEAD: u64 = 0xc8;
const INDEX_HANDLE: u64 = 8;
const MAX_INDEX_SLOTS: i32 = 16;
// A generic handle: control block, generation; the control block: actor,
// generation
const HANDLE_REST: u64 = 8;
const CONTROL_ACTOR: u64 = 0x80;
const CONTROL_BYTES: u32 = 12;
// An actor
const ACTOR_NAME: u64 = 0x18;
const ACTOR_LIFECYCLE: u64 = 0x24;
const ACTOR_ACTIVE: i32 = 4;
const ACTOR_COMPONENT_COUNT: u64 = 0x200;
const ACTOR_POSITION: u64 = 0x28c;
const ACTOR_CORE: u64 = 0x4e8;
const ACTOR_INDEX: u64 = 0x7e8;
// A player's core
const CORE_ACTOR: u64 = 8;
const CORE_INK: u64 = 0x6d8;
const CORE_ITEMS: u64 = 0x11f60;
const CORE_VELOCITY: u64 = 0xf4;
const CORE_NORMAL: u64 = 0x1a8;
const CORE_AIM: u64 = 0x578;
const CORE_SURGE: u64 = 0x778;
const CORE_PAINT: u64 = 0xcfc;
// The objects a core points at, and what is read of each
const CORE_MOTION: u64 = 0x11f58;
const CORE_DAMAGE: u64 = 0x11f00;
const CORE_STEP_PAINT: u64 = 0x11cb8;
const CORE_MISSILE: u64 = 0x11dc8;
const CORE_NET: u64 = 0x11f10;
const CORE_ACTION: u64 = 0x5c8;
/// The player's Salmon Run lifebuoy state, by its type at its start and the flag the restart path sets and the rescue
/// path clears (S; on 2026-11-06 it read 1 from a player's first frame after
/// `Dead` on, over all that a ring lasts, both consoles alike, and its place is the player's `position` by then)
const CORE_ZOMBIE: u64 = 0x11e10;
const ZOMBIE_TYPE: u64 = 0x5d320e8;
const ZOMBIE_FLAG: u64 = 0xef4;
const CORE_OBJECTS: [u64; 7] = [
    CORE_MOTION,
    CORE_DAMAGE,
    CORE_STEP_PAINT,
    CORE_MISSILE,
    CORE_NET,
    CORE_ACTION,
    CORE_ZOMBIE,
];
const MOTION_NOW: u64 = 0xc8;
const DAMAGE_HP: u64 = 0x88;
const STEP_PAINT_NOW: u64 = 0x30;
const MISSILE_LOCK: u64 = 0x30;
const NET_TICK: u64 = 0x2070;
const ACTION_FIRING: u64 = 0x80;
const ACTION_HELD: u64 = 0xc0;
/// The type of a splatling's action, by its vtable: the Heavy Splatling in a job
/// reads this one, its fields where they are (held up to 108, shots left up to 40
/// on 2026-11-04); 0x5d38ac0, what the first pass of the reverse engineering wrote
/// down, never matched, so these fields read unknown until then
const SPLATLING_TYPE: u64 = 0x5d38cb0;
/// What is read of each of [`CORE_OBJECTS`], in that order
const OBJECT_READS: [&[(u64, u32)]; 7] = [
    &[(MOTION_NOW, 4)],
    &[(DAMAGE_HP, 4)],
    &[(STEP_PAINT_NOW, 8)],
    &[(MISSILE_LOCK, 4)],
    &[(NET_TICK, 4)],
    &[(0, 8), (ACTION_FIRING, 4), (ACTION_HELD, 4)],
    &[(0, 8), (ZOMBIE_FLAG, 1)],
];
// A player slot's block in the player data, from its alive state to its defeats of
// bosses
const SLOT_BLOCK: u64 = 0x368;
const SLOT_BLOCK_BYTES: u32 = 0x158;
const SLOT_POWER_EGGS: usize = 0x36c - 0x368;
const SLOT_DEFEATS: usize = 0x3b4 - 0x368;
const SLOT_DEFEATS_BY_KIND: usize = 0x3b8 - 0x368;
const SLOT_BOSS_DEFEATS: usize = 0x4bc - 0x368;
const ITEMS_MAIN: u64 = 0x140;
const ITEMS_STEP: u64 = 0x40;
const ITEM_KIND: u64 = 0x10;
// The camera: its owner, the slot of the camera the game projects with, and
// their types by vtable
const CAMERA_OWNER_TYPE: u64 = 0x5c12270;
const CAMERA_SLOT: u64 = 0xf0;
const CAMERA_TYPE: u64 = 0x5c12058;
const CAMERA_VIEW_TYPE_AT: u64 = 0x190;
const CAMERA_VIEW_TYPE: u64 = 0x5ed0858;
const CAMERA_PROJECTION_TYPE_AT: u64 = 0x220;
const CAMERA_PROJECTION_TYPE: u64 = 0x5ed0918;
const CAMERA_READY: u64 = 0x141;
const CAMERA_POSITION: u64 = 0x144;
const CAMERA_VIEW: u64 = 0x198;
const CAMERA_NEAR: u64 = 0x2b8;
const CAMERA_TAN: u64 = 0x2cc;
// A golden egg's behaviour and its state
const EGG_COMPONENT: u64 = 0x18 * 8;
const COMPONENT_BEHAVIOUR: u64 = 0x20;
const BEHAVIOUR_TYPE: u64 = 0x5ca9f90;
const BEHAVIOUR_ACTOR: u64 = 0x10;
const BEHAVIOUR_CONTACT: u64 = 0x387;
const BEHAVIOUR_STATES: u64 = 0x3c8;
const STATES_NOW: u64 = 0x38;
const MAX_COMPONENTS: i32 = 4096;
// A Salmonid's behaviour, through its damage receivers to the first one's HP
const BEHAVIOUR_DAMAGE: u64 = 0x318;
const DAMAGE_RECEIVERS: u64 = 0x30;
const RECEIVER_HEALTH: u64 = 0x58;
const HEALTH_MAX: u64 = 4;
const HEALTH_BEHAVIOUR: u64 = 0x20;
const HEALTH_NOW: u64 = 0x58;
const MAX_RECEIVERS: i32 = 16;
// A Salmonid's behaviour: where its state holder is, its targets
const BEHAVIOUR_HOLDER: u64 = 0x2b8;
const BEHAVIOUR_TARGET: u64 = 0x190;
const BEHAVIOUR_SUB_TARGET: u64 = 0x1b0;
// The actor's forward, read as one range with its position
const ACTOR_POSITION_BYTES: u32 = 0x30;
const ACTOR_FORWARD: [usize; 3] = [0x2a0 - 0x28c, 0x2ac - 0x28c, 0x2b8 - 0x28c];
// Salmonid kinds with fields of their own, by [`salmonid_kinds`]
const KIND_STEELHEAD: u8 = 4;
const KIND_FLYFISH: u8 = 5;
const KIND_EEL: u8 = 7;
const KIND_STINGER: u8 = 8;
const KIND_MAWS: u8 = 9;
const KIND_DRIZZLER: u8 = 10;
const KIND_FISH_STICK: u8 = 11;
const KIND_FLIPPER: u8 = 12;
const KIND_LID: u8 = 14;
const STEELHEAD_BOMB_HANDLE: u64 = 0x3d0;
const FLYFISH_SHOTS: [u64; 2] = [0x3e8, 0x410];
const EEL_BODY: u64 = 0x678;
const EEL_GROUND: u64 = 0xa88;
const EEL_STEP: u64 = 0x50;
const EEL_POINTS: u64 = 13;
// A lesser Salmonid's navigation (Codex, 2026-11-07; S, the live check below): its
// movement wrapper `W` in the behaviour; in `W` the actor it belongs to, the motion component `M` and the cached table route
// `T`; in `M` the steer point and its flag; in `T` the count of points, and from `+0x1a0` the two face keys, the cursor at
// `+0xc` and the route's flag at `+0x10`
const BEHAVIOUR_WRAPPER: u64 = 0x2d8;
const WRAPPER_ACTOR: u64 = 0x28;
const WRAPPER_TABLE: u64 = 0x168;
const WRAPPER_MOTION: u64 = 0x1a0;
const MOTION_STEER: u64 = 0x40;
const MOTION_STEER_SET: u64 = 0x90;
const TABLE_KEYS: u64 = 0x1a0;
const TABLE_KEYS_BYTES: u32 = 0x11;
/// The kinds that walk by the tables: Chum, Cohock, Smallfry
const LAST_LESSER: u8 = 2;
/// Kinds of [`attack_kinds`] from this one on are read only by a reader told to: the player's own
/// bomb and shots, for measuring how they fly
const FIRST_OWN_ATTACK: usize = ATTACK_OWN_BOMB as usize;
/// `grizzco-lab game-state --serve --own-shots`
pub static OWN_SHOTS: AtomicBool = AtomicBool::new(false);
/// The attack kinds this reader looks at
fn attack_kind_wanted(kind: usize) -> bool {
    attack_kinds()
        .get(kind)
        .is_some_and(|name| !name.is_empty())
        && (kind < FIRST_OWN_ATTACK || OWN_SHOTS.load(Ordering::Relaxed))
}
/// A weak point of a kind: where its behaviour keeps the rigid body's pointer and the point in
/// that body's frame (static)
const WEAK_LID: [(u64, [f32; 3]); 1] = [(0x398, [0.0, 0.725, 0.0])];
const WEAK_FLYFISH: [(u64, [f32; 3]); 2] = [(0x3d8, [0.6, -0.6, -1.0]), (0x400, [-0.6, 0.6, 1.0])];
const WEAK_STEELHEAD: [(u64, [f32; 3]); 1] = [(0x360, [0.0, 0.8, 0.0])];
const WEAK_DRIZZLER: [(u64, [f32; 3]); 1] = [(0x438, [0.0, -0.15, 0.0])];
/// A Fish Stick's fish: eight bodies from here, a pointer apart
const WEAK_FISH_AT: u64 = 0x598;
const WEAK_FISH: [f32; 3] = [0.0, 0.2, 0.0];
/// A Stinger's records of parts (Base, its seven pots, Head), a pointer to them in its behaviour
const STINGER_RECORDS: u64 = 0x398;
const STINGER_STEP: u64 = 0xa8;
const STINGER_BODY: u64 = 8;
/// Each pot's height in its body's frame
const STINGER_POT_Y: [f32; 7] = [0.8, 0.8, 0.8, 0.8, 1.0, 0.8, 1.0];
/// A Flipper-Flopper's ring (static): the query manager's owner in its
/// behaviour, and the manager in it; its records, each with four counts, its id and its validity;
/// the ids the ring's update selected
const RING_OWNER: u64 = 0xd08;
const RING_MANAGER: u64 = 0x30;
const RING_RECORD: u64 = 0x50;
const RING_COUNTS: usize = 8;
const RING_ID: usize = 0x44;
const RING_VALID: usize = 0x48;
const RING_SELECTED: u64 = 0x538;
const RING_SELECTED_LIST: u64 = 0x540;
/// More selected queries or records than this are not believed
const RING_MOST: i32 = 64;

/// In a Steel Eel's behaviour, the rigid body of its driver's hit sphere
const EEL_DRIVER: u64 = 0x640;
/// In a rigid body, its row-major 3x4 local-to-world matrix
const BODY_MATRIX: u64 = 0xd8;
/// The centre of the driver's hit sphere (radius 1.5) in that body
const EEL_DRIVER_CENTRE: [f32; 3] = [0.0, 1.5, -1.25];
/// That matrix of a body not placed yet, as a resting Eel's reads
const BODY_AT_REST: [f32; 12] = [1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0];
// The actor spawner: a tree of its pools by actor name, in strcmp's order
const SPAWNER_TREE: u64 = 0x28;
const NODE_BYTES: u32 = 0x40;
const NODE_LEFT: usize = 8;
const NODE_RIGHT: usize = 0x10;
const NODE_NAME: usize = 0x20;
const NODE_ANCHOR: u64 = 0x28;
const NODE_FIRST: usize = 0x30;
const NODE_COUNT: u64 = 0x38;
const MAX_SPAWNER_NODES: usize = 256;
const MAX_POOL_ENTRIES: i32 = 256;
// A pool's entry: next, and its actor's handle
const ENTRY_BYTES: u64 = 0x28;
const ENTRY_NEXT: usize = 8;
const ENTRY_CONTROL: usize = 0x18;
const ENTRY_GENERATION: usize = 0x20;
const POOL_NAME_BYTES: u32 = 64;
// The current scene's path, as `tools/emulator/new_job.py` reads it
const SCENE_NOW_AT: u64 = 0x188;
const SCENE_NAME_BYTES: u32 = 64;

/// A guest pointer as the samplers take one
fn pointer(value: u64) -> bool {
    value > 0 && value < 1 << 48 && value.is_multiple_of(8)
}

fn u64_at(bytes: &[u8], at: usize) -> u64 {
    u64::from_le_bytes(bytes[at..at + 8].try_into().unwrap_or_default())
}

fn i32_at(bytes: &[u8], at: usize) -> i32 {
    i32::from_le_bytes(bytes[at..at + 4].try_into().unwrap_or_default())
}

fn f32_at(bytes: &[u8], at: usize) -> f32 {
    let value = f32::from_le_bytes(bytes[at..at + 4].try_into().unwrap_or_default());
    if value.is_finite() { value } else { f32::NAN }
}

fn f32s<const N: usize>(bytes: &[u8]) -> [f32; N] {
    core::array::from_fn(|i| f32_at(bytes, i * 4))
}

/// What a pool of actors is, in the game's terms
struct PoolKind {
    /// The kinds' names, in pool order, from the game's tables
    names: fn() -> &'static [&'static str],
    /// What the game puts before a kind's name for its actor's
    prefix: &'static str,
    /// Where the record holds its actor's handle
    handle_at: u64,
    /// Where the pool's head holds its flat list of records
    flat_at: u64,
    /// Whether its actors are golden eggs, with a behaviour to read
    eggs: bool,
}

const SALMONID_POOL: PoolKind = PoolKind {
    names: salmonid_kinds,
    prefix: "CoopEnemy",
    handle_at: 0x18,
    flat_at: 0x408,
    eggs: false,
};

const EGG_POOL: PoolKind = PoolKind {
    names: egg_kinds,
    prefix: "CoopItem",
    handle_at: 0x28,
    flat_at: 0x48,
    eggs: true,
};

/// Where an attack's object holds its own state (and frames in it, the next
/// field); none for a kind without one
fn attack_state_at(kind: u8) -> Option<u64> {
    match kind {
        ATTACK_RAIN_BOMB => Some(0x260),
        ATTACK_RAIN_CLOUD | ATTACK_MISSILE => Some(0x1a0),
        ATTACK_BOMB => Some(0x268),
        ATTACK_SHOT | ATTACK_CANNON => Some(0x278),
        ATTACK_OWN_BOMB => Some(0x230),
        _ => None,
    }
}

/// What a frame reads of an attack's object, by kind, for [`fill_attack`]
fn attack_reads(kind: u8) -> &'static [(u64, u32)] {
    match kind {
        ATTACK_RAIN_BOMB => &[(0x150, 0x1c)],
        ATTACK_RAIN_CLOUD => &[(0x1e4, 0x18)],
        ATTACK_MISSILE => &[(0x218, 0x2c)],
        ATTACK_BOMB => &[(0x158, 12)],
        ATTACK_SHOT => &[(0x1c4, 0x28)],
        ATTACK_SHOCKWAVE => &[(0x198, 4)],
        ATTACK_CANNON => &[(0x350, 12), (0x370, 12)],
        _ => &[],
    }
}

/// A field that holds nothing yet reads all zero: unknown, as a row says
fn set(vector: [f32; 3]) -> [f32; 3] {
    if vector == [0.0; 3] {
        [f32::NAN; 3]
    } else {
        vector
    }
}

/// An attack's `a`, `b` and `r` from the kind's [`attack_reads`]; a range not read
/// leaves its fields unknown
fn fill_attack(attack: &mut Attack, read: &[Option<Vec<u8>>]) {
    let first = read.first().and_then(Option::as_deref);
    let Some(bytes) = first else { return };
    match attack.kind {
        ATTACK_RAIN_BOMB => {
            // Until it leaves the launcher, in Wait, it has flown nothing
            if attack.state != 0 {
                attack.b = f32s(bytes);
                attack.a = f32s(&bytes[0xc..]);
                attack.r = f32_at(bytes, 0x18);
            }
        }
        ATTACK_RAIN_CLOUD => {
            attack.a = set(f32s(bytes));
            attack.b = set(f32s(&bytes[0xc..]));
        }
        ATTACK_MISSILE => {
            attack.r = f32_at(bytes, 0);
            attack.a = f32s(&bytes[0x20..]);
            // Fixed when it enters Curve; before that the field holds nothing
            if bytes[0x1c] == 1 {
                attack.b = f32s(&bytes[0x10..]);
            }
        }
        ATTACK_BOMB => attack.a = f32s(bytes),
        ATTACK_SHOT => {
            let half_gravity = f32_at(bytes, 0);
            let velocity: [f32; 3] = f32s(&bytes[8..]);
            let origin: [f32; 3] = f32s(&bytes[0x14..]);
            let frames = f32_at(bytes, 0x24);
            attack.a = velocity;
            attack.r = frames;
            attack.b = match attack.state {
                // In the air the flight says where it lands
                0 => [
                    origin[0] + velocity[0] * frames,
                    origin[1] + velocity[1] * frames + half_gravity * frames * frames,
                    origin[2] + velocity[2] * frames,
                ],
                // Bound: the field holds where it landed
                1 => origin,
                _ => [f32::NAN; 3],
            };
        }
        ATTACK_SHOCKWAVE => attack.r = f32_at(bytes, 0),
        ATTACK_CANNON => {
            attack.a = set(f32s(bytes));
            if let Some(Some(landing)) = read.get(1) {
                attack.b = set(f32s(landing));
            }
        }
        _ => {}
    }
}

/// A Salmonid's own reads, as a walk found its way to them
#[derive(Clone, Debug)]
struct SalmonidPlan {
    behaviour: u64,
    /// Its state holder
    holder: u64,
    /// A Steel Eel's driver's rigid body
    driver: Option<u64>,
    /// Its weak points' rigid bodies
    bodies: Vec<WeakBody>,
    /// A Flipper-Flopper's ring's query caches
    ring: Option<RingPlan>,
    /// A lesser Salmonid's navigation
    nav: Option<NavPlan>,
}

/// A lesser Salmonid's movement wrapper, its motion component and its cached route, as a walk found them: each present checks
/// the wrapper still belongs to the actor
#[derive(Clone, Copy, Debug)]
struct NavPlan {
    wrapper: u64,
    motion: u64,
    table: u64,
}

/// A weak point: where the pointer to its rigid body lives, the body, its slot in
/// [`Entity::weak`] and the point in the body's frame
#[derive(Clone, Debug)]
struct WeakBody {
    place: u64,
    body: u64,
    slot: usize,
    local: [f32; 3],
}

/// A ring's query caches as a walk found them
#[derive(Clone, Debug)]
struct RingPlan {
    /// The records, side by side, and how many
    records: u64,
    count: u32,
    /// Each selected query's entry, as the behaviour's list had them
    entries: Vec<u64>,
}

/// Where a kind of Salmonid holds where it is going
fn aim_at(kind: u8) -> Option<u64> {
    match kind {
        KIND_MAWS => Some(0x360),
        KIND_DRIZZLER => Some(0x378),
        KIND_FISH_STICK => Some(0x370),
        KIND_FLIPPER => Some(0x398),
        _ => None,
    }
}

/// An attack's object of the spawner's pools, as a walk found it
#[derive(Clone, Debug)]
struct AttackRecord {
    kind: u8,
    /// Its place in the pool
    index: u16,
    control: u64,
    actor: u64,
    generation: i32,
    /// None while its class object is not found: the row has its position alone
    behaviour: Option<u64>,
    /// Active in the last row
    active: bool,
    /// Times seen becoming active
    activation: u16,
}

/// The spawner's attack pools as a walk found them. They move on each scene load,
/// and appear some seconds after the job's root: until all are there a walk reads
/// the tree again, and after that only checks what it found.
#[derive(Clone, Debug, Default)]
struct Attacks {
    /// Each pool found: its node and the count of its list
    pools: Vec<(u64, i32)>,
    records: Vec<AttackRecord>,
    /// All pools are there and every entry has its actor
    complete: bool,
}

/// A pool record as a walk found it
#[derive(Clone, Debug, Default)]
struct PoolRecord {
    record: u64,
    kind: u8,
    /// The handle's control block and generation, as read (12 bytes)
    handle: [u8; 12],
    /// Its control block, actor and generation; none while the handle or its
    /// block hold no actor
    actor: Option<(u64, u64, i32)>,
    /// An egg's behaviour and its state holder, when their checks passed
    behaviour: Option<(u64, u64)>,
    /// A Salmonid's behaviour and its damage receivers' health, the first ones
    health: Option<(u64, Vec<u64>)>,
    /// A Salmonid's count of damage receivers, as read
    receivers: Option<u8>,
    /// A Salmonid's behaviour and its state holder
    salmonid: Option<SalmonidPlan>,
    /// Active in the last row
    active: bool,
    /// Times seen becoming active
    activation: u16,
}

/// A pool of actors as a walk found it
#[derive(Clone, Debug, Default)]
struct Pool {
    /// The pool's head (flat count, capacity, list), as read
    flat: [u8; 16],
    records: Vec<PoolRecord>,
}

/// A populated slot of the global player index, as a walk found it
#[derive(Clone, Debug, Default)]
struct PlayerPlan {
    slot: u8,
    control: u64,
    generation: i32,
    actor: u64,
    name: u64,
    /// The actor's core slot, as a pointer
    core_slot: Option<u64>,
    /// Its core, with items, when the core points back at the actor
    core: Option<u64>,
    items: Option<u64>,
    /// Records of its main, sub and special, by the items' slots
    weapons: [Option<u64>; 3],
    /// The objects of [`CORE_OBJECTS`], by the core's slots
    objects: [Option<u64>; CORE_OBJECTS.len()],
}

/// The addresses a frame's reads need, from the last walk
#[derive(Clone, Debug, Default)]
struct Plan {
    roots: [u64; ROOTS.len()],
    /// The index's head (count, capacity, array), as read
    index_head: [u8; 16],
    /// The handles' places by slot, and what they held (12 bytes each)
    index_handles: Vec<(u64, [u8; 12])>,
    players: Option<Vec<PlayerPlan>>,
    camera: Option<u64>,
    salmonids: Option<Pool>,
    eggs: Option<Pool>,
    /// The spawner's attack pools; none outside a job or when its tree does not read
    attacks: Option<Attacks>,
    /// [`stages`] by the scene's name at the walk
    stage: u8,
    /// Tide and event by wave, at the walk; none outside a job
    waves: Vec<(u8, i32)>,
    /// Real pools' actor names, by their pointers; the game's never move
    names: BTreeMap<u64, Option<String>>,
}

/// One connection's reading of the game
pub struct Reader {
    memory: GuestMemory,
    base: u64,
    main: Module,
    plan: Plan,
    /// Run of the emulator, [`Row::stream`]
    stream: u8,
    ranges: Vec<(u64, u32)>,
    reply: Reply,
    second: Reply,
    /// The last row's frame and its time
    last: Option<(u64, u64)>,
    /// A frame found the plan out of date
    walk_needed: bool,
    /// This row asked a second time, for records newly active
    new_actives: bool,
    /// An active Salmonid has no health yet: walk again before the clock says
    walk_soon: bool,
    last_walk: Option<Instant>,
    last_info: Instant,
    /// The body points of Eels this row found, on their way to its attacks
    points: Vec<Attack>,
    /// What reading has cost so far
    pub cost: Cost,
}

/// What reading has cost
#[derive(Clone, Copy, Debug, Default)]
pub struct Cost {
    /// Requests of the socket
    pub requests: u64,
    /// Ranges asked for
    pub ranges: u64,
    /// Bytes of guest memory read
    pub bytes: u64,
    /// Walks made
    pub walks: u64,
}

/// A record's reads for a frame it is active in, or may be: pushed by
/// [`push_active`], taken in the same order by [`take_active`]
fn push_active(ranges: &mut Vec<(u64, u32)>, kind: &PoolKind, record: &PoolRecord) {
    let Some((control, actor, _)) = record.actor else {
        return;
    };
    ranges.push((record.record + kind.handle_at + HANDLE_REST, 12));
    ranges.push((control + CONTROL_ACTOR, CONTROL_BYTES));
    ranges.push((actor + ACTOR_NAME, 8));
    ranges.push((actor + ACTOR_LIFECYCLE, 4));
    let position_bytes = if kind.eggs { 12 } else { ACTOR_POSITION_BYTES };
    ranges.push((actor + ACTOR_POSITION, position_bytes));
    match record.behaviour {
        Some((behaviour, holder)) if kind.eggs => {
            ranges.push((behaviour + BEHAVIOUR_STATES, 8));
            ranges.push((holder + STATES_NOW, 12));
            ranges.push((behaviour + BEHAVIOUR_CONTACT, 1));
        }
        _ => {}
    }
    if let Some((_, healths)) = &record.health {
        for health in healths {
            ranges.push((health + HEALTH_BEHAVIOUR, 8));
            ranges.push((health + HEALTH_MAX, 4));
            ranges.push((health + HEALTH_NOW, 4));
        }
    }
    if let Some(salmonid) = &record.salmonid {
        let behaviour = salmonid.behaviour;
        ranges.push((behaviour + BEHAVIOUR_HOLDER, 8));
        ranges.push((salmonid.holder + STATES_NOW, 8));
        ranges.push((behaviour + BEHAVIOUR_TARGET, 4));
        ranges.push((behaviour + BEHAVIOUR_SUB_TARGET, 4));
        if let Some(aim) = aim_at(record.kind) {
            ranges.push((behaviour + aim, 12));
        }
        match record.kind {
            KIND_STEELHEAD => ranges.push((behaviour + STEELHEAD_BOMB_HANDLE, 4)),
            KIND_FLYFISH => {
                for at in FLYFISH_SHOTS {
                    ranges.push((behaviour + at, 4));
                }
            }
            KIND_EEL => {
                if let Some(driver) = salmonid.driver {
                    ranges.push((behaviour + EEL_DRIVER, 8));
                    ranges.push((driver + BODY_MATRIX, 48));
                }
                for point in 0..EEL_POINTS {
                    ranges.push((behaviour + EEL_BODY + point * EEL_STEP, 12));
                    ranges.push((behaviour + EEL_GROUND + point * EEL_STEP, 12));
                }
            }
            _ => {}
        }
        for body in &salmonid.bodies {
            ranges.push((body.place, 8));
            ranges.push((body.body + BODY_MATRIX, 48));
        }
        if let Some(nav) = &salmonid.nav {
            ranges.push((nav.wrapper + WRAPPER_ACTOR, 8));
            ranges.push((nav.motion + MOTION_STEER, 12));
            ranges.push((nav.motion + MOTION_STEER_SET, 1));
            ranges.push((nav.table, 4));
            ranges.push((nav.table + TABLE_KEYS, TABLE_KEYS_BYTES));
        }
        if let Some(ring) = &salmonid.ring {
            ranges.push((behaviour + RING_SELECTED, 4));
            for entry in &ring.entries {
                ranges.push((*entry, 8));
            }
            ranges.push((ring.records, ring.count * RING_RECORD as u32));
        }
    }
}

/// A point in a rigid body's frame, through its row-major 3x4 matrix
fn placed(matrix: &[f32; 12], [x, y, z]: [f32; 3]) -> [f32; 3] {
    [0, 4, 8]
        .map(|row| matrix[row] * x + matrix[row + 1] * y + matrix[row + 2] * z + matrix[row + 3])
}

/// What [`push_active`] read of a Salmonid, into the row's fields; an Eel's body
/// points as attacks
fn take_salmonid(
    reply: &mut Reply,
    record: &PoolRecord,
    plan: &SalmonidPlan,
    entity: &mut Entity,
    points: &mut Vec<Attack>,
) {
    let holder_stands = reply.next_u64() == Some(plan.holder);
    let state = reply.range().map(<[u8]>::to_vec);
    let target = reply.next_i32();
    let sub_target = reply.next_i32();
    if holder_stands && let Some(state) = state {
        entity.behaviour_state = u8::try_from(i32_at(&state, 0)).unwrap_or(UNKNOWN_U8);
        entity.state_time = f32_at(&state, 4);
    }
    let small =
        |value: Option<i32>| value.map_or(UNKNOWN_I8, |v| i8::try_from(v).unwrap_or(UNKNOWN_I8));
    entity.target = small(target);
    entity.sub_target = small(sub_target);
    if aim_at(record.kind).is_some()
        && let Some(aim) = reply.range().map(f32s::<3>)
    {
        entity.aim = aim;
    }
    match record.kind {
        KIND_STEELHEAD => {
            if let Some(handle) = reply.next_i32() {
                entity.flags = if handle == -1 { 0 } else { ENTITY_BOMB_OUT };
            }
        }
        KIND_FLYFISH => {
            let shots = |value: Option<i32>| {
                value.map_or(UNKNOWN_U8, |v| u8::try_from(v).unwrap_or(UNKNOWN_U8))
            };
            entity.shots_left = shots(reply.next_i32());
            entity.shots_right = shots(reply.next_i32());
        }
        KIND_EEL => {
            if let Some(driver) = plan.driver {
                let stands = reply.next_u64() == Some(driver);
                let matrix = reply.range().map(f32s::<12>);
                let placed_yet = |m: &[f32; 12]| *m != [0.0; 12] && *m != BODY_AT_REST;
                if stands && let Some(matrix) = matrix.filter(placed_yet) {
                    entity.aim = placed(&matrix, EEL_DRIVER_CENTRE);
                }
            }
            for point in 0..EEL_POINTS as u16 {
                let body = reply.range().map(f32s::<3>);
                let ground = reply.range().map(f32s::<3>);
                // All zero until the Eel has come out
                if let (Some(body), Some(ground)) = (body, ground)
                    && ground != [0.0; 3]
                {
                    points.push(Attack {
                        position: body,
                        a: ground,
                        generation: entity.generation,
                        activation: entity.activation,
                        ..Attack::unknown(ATTACK_EEL_POINT, point)
                    });
                }
            }
        }
        _ => {}
    }
    for weak in &plan.bodies {
        let stands = reply.next_u64() == Some(weak.body);
        let matrix = reply.range().map(f32s::<12>);
        let placed_yet = |m: &[f32; 12]| *m != [0.0; 12] && *m != BODY_AT_REST;
        if stands && let Some(matrix) = matrix.filter(placed_yet) {
            entity.weak[weak.slot] = placed(&matrix, weak.local);
        }
    }
    if plan.nav.is_some() {
        let actor = reply.next_u64();
        let steer = reply.range().map(f32s::<3>);
        let set = reply.range().map(|b| b[0] != 0);
        let count = reply.next_i32();
        let keys = reply.range().map(<[u8]>::to_vec);
        if actor.is_some() && actor == record.actor.map(|a| a.1) {
            if set == Some(true)
                && let Some(steer) = steer
            {
                entity.steer = steer;
            }
            if let (Some(count), Some(keys)) = (count, keys) {
                let cursor = i32_at(&keys, 0xc);
                if keys[0x10] == 0 || count == 0 {
                    (entity.route_faces, entity.route_cursor, entity.route_count) = ([-1; 2], 0, 0);
                } else if (0..=16).contains(&count) && (0..=count).contains(&cursor) {
                    entity.route_faces = [i32_at(&keys, 0), i32_at(&keys, 4)];
                    (entity.route_cursor, entity.route_count) = (cursor as u8, count as u8);
                }
            }
        }
    }
    if let Some(ring) = &plan.ring {
        let selected = reply.next_i32();
        let ids: Vec<Option<(u32, bool)>> = ring
            .entries
            .iter()
            .map(|_| {
                reply
                    .range()
                    .map(|e| (u32::from_le_bytes(e[0..4].try_into().unwrap()), e[4] != 0))
            })
            .collect();
        let records = reply.range();
        if selected == Some(ring.entries.len() as i32)
            && let Some(records) = records
            && let Some(share) = ring_share(records, &ids)
        {
            entity.progress = share;
        }
    }
}

/// A ring's share painted, as the game works it out: the first and third counts over the fourth,
/// over the records of the queries its update selected; none when a join fails or nothing counts
fn ring_share(records: &[u8], ids: &[Option<(u32, bool)>]) -> Option<f32> {
    let u32_at =
        |bytes: &[u8], at: usize| u32::from_le_bytes(bytes[at..at + 4].try_into().unwrap());
    let mut counts = [0u64; 4];
    let mut any = false;
    for id in ids {
        let (id, active) = (*id)?;
        if !active {
            continue;
        }
        let record = records
            .chunks_exact(RING_RECORD as usize)
            .find(|r| r[RING_VALID] != 0 && u32_at(r, RING_ID) == id)?;
        for (c, count) in counts.iter_mut().enumerate() {
            *count += u64::from(u32_at(record, RING_COUNTS + c * 4));
        }
        any = true;
    }
    (any && counts[3] > 0).then(|| (counts[0] + counts[2]) as f32 / counts[3] as f32)
}

/// An attack's reads for a frame it is active in, or may be: pushed by
/// [`push_attack`], taken in the same order by [`take_attack`]
fn push_attack(ranges: &mut Vec<(u64, u32)>, record: &AttackRecord) {
    ranges.push((record.control + CONTROL_ACTOR, CONTROL_BYTES));
    ranges.push((record.actor + ACTOR_NAME, 8));
    ranges.push((record.actor + ACTOR_LIFECYCLE, 4));
    ranges.push((record.actor + ACTOR_POSITION, 12));
    if let Some(behaviour) = record.behaviour {
        if let Some(at) = attack_state_at(record.kind) {
            ranges.push((behaviour + at, 8));
        }
        for (at, bytes) in attack_reads(record.kind) {
            ranges.push((behaviour + at, *bytes));
        }
    }
}

/// What [`take_attack`] found of an attack's object
enum TakenAttack {
    /// Not active any more
    Gone,
    /// Its checks failed: the walk is out of date
    Failed,
    /// Active, with its name's pointer
    Active(Attack, u64),
}

fn take_attack(reply: &mut Reply, record: &AttackRecord) -> TakenAttack {
    let block = reply.range().map(<[u8]>::to_vec);
    let name = reply.next_u64();
    let lifecycle = reply.next_i32();
    let position = reply.range().map(f32s::<3>);
    let mut attack = Attack {
        generation: record.generation,
        activation: record.activation,
        ..Attack::unknown(record.kind, record.index)
    };
    let mut read = Vec::new();
    if record.behaviour.is_some() {
        if attack_state_at(record.kind).is_some()
            && let Some(state) = reply.range()
        {
            attack.state = u8::try_from(i32_at(state, 0)).unwrap_or(UNKNOWN_U8);
            attack.state_time = f32_at(state, 4);
        }
        for _ in attack_reads(record.kind) {
            read.push(reply.range().map(<[u8]>::to_vec));
        }
    }
    if lifecycle != Some(ACTOR_ACTIVE) {
        return if lifecycle.is_some() {
            TakenAttack::Gone
        } else {
            TakenAttack::Failed
        };
    }
    let block_stands = block.as_deref().is_some_and(|block| {
        u64_at(block, 0) == record.actor && i32_at(block, 8) == record.generation
    });
    let (Some(name), Some(position), true) = (name, position, block_stands) else {
        return TakenAttack::Failed;
    };
    attack.position = position;
    fill_attack(&mut attack, &read);
    TakenAttack::Active(attack, name)
}

/// What [`take_active`] found of a record
enum Taken {
    /// Not active any more
    Gone,
    /// Its checks failed: the plan is out of date
    Failed,
    /// Active: with its name's pointer and, for an Eel, its body's points
    Active(Entity, u64, Vec<Attack>),
}

fn take_active(reply: &mut Reply, kind: &PoolKind, index: usize, record: &PoolRecord) -> Taken {
    let Some((_, actor, generation)) = record.actor else {
        return Taken::Failed;
    };
    let handle = reply.range().map(<[u8]>::to_vec);
    let block = reply.range().map(<[u8]>::to_vec);
    let name = reply.next_u64();
    let lifecycle = reply.next_i32();
    let actor_bytes = reply.range().map(<[u8]>::to_vec);
    let position = actor_bytes.as_deref().map(f32s::<3>);
    let state = record.behaviour.filter(|_| kind.eggs).map(|(_, holder)| {
        let again = reply.next_u64();
        let now = reply.range().map(<[u8]>::to_vec);
        let contact = reply.range().map(|b| b[0]);
        (again == Some(holder), now, contact)
    });
    let mut hp = [UNKNOWN_I32; HP_RECEIVERS];
    let mut hp_max = [UNKNOWN_I32; HP_RECEIVERS];
    let mut hp_past = [UNKNOWN_I32; HP_RECEIVERS_PAST];
    let mut hp_max_past = [UNKNOWN_I32; HP_RECEIVERS_PAST];
    if let Some((behaviour, healths)) = &record.health {
        for (at, _) in healths.iter().enumerate() {
            let back = reply.next_u64();
            let max = reply.next_i32();
            let now = reply.next_i32();
            // A Stinger's receivers do not point back at its behaviour
            if back == Some(*behaviour) || record.kind == KIND_STINGER {
                let (now, max) = (now.unwrap_or(UNKNOWN_I32), max.unwrap_or(UNKNOWN_I32));
                if at < HP_RECEIVERS {
                    hp[at] = now;
                    hp_max[at] = max;
                } else {
                    hp_past[at - HP_RECEIVERS] = now;
                    hp_max_past[at - HP_RECEIVERS] = max;
                }
            }
        }
    }
    let mut salmonid_fields = Entity {
        generation,
        activation: record.activation,
        ..Entity::UNKNOWN
    };
    let mut points = Vec::new();
    if let Some(plan) = &record.salmonid {
        take_salmonid(reply, record, plan, &mut salmonid_fields, &mut points);
    }
    if lifecycle != Some(ACTOR_ACTIVE) {
        return if lifecycle.is_some() {
            Taken::Gone
        } else {
            Taken::Failed
        };
    }
    let handle_stands = handle.as_deref() == Some(&record.handle[..]);
    let block_stands = block
        .as_deref()
        .is_some_and(|block| u64_at(block, 0) == actor && i32_at(block, 8) == generation);
    let (Some(name), Some(position), true, true) = (name, position, handle_stands, block_stands)
    else {
        return Taken::Failed;
    };
    let mut entity = Entity {
        position,
        generation,
        record: index.min(usize::from(UNKNOWN_U16)) as u16,
        kind: record.kind,
        state: UNKNOWN_U8,
        contact: UNKNOWN_U8,
        previous: UNKNOWN_U8,
        activation: record.activation,
        hp,
        hp_max,
        receivers: record.receivers.unwrap_or(UNKNOWN_U8),
        hp_past,
        hp_max_past,
        ..salmonid_fields
    };
    if !kind.eggs
        && let Some(bytes) = actor_bytes
            .as_deref()
            .filter(|b| b.len() >= ACTOR_POSITION_BYTES as usize)
    {
        entity.forward = ACTOR_FORWARD.map(|at| f32_at(bytes, at));
    }
    if let Some((true, Some(now), contact)) = state {
        let (current, previous) = (i32_at(&now, 0), i32_at(&now, 8));
        entity.state = u8::try_from(current).unwrap_or(UNKNOWN_U8);
        entity.previous = u8::try_from(previous).unwrap_or(UNKNOWN_U8);
        entity.contact = contact.unwrap_or(UNKNOWN_U8);
    }
    Taken::Active(entity, name, points)
}

impl Reader {
    /// Connect to the socket at `path` and check the game; `stream` is the
    /// [`Row::stream`] of its rows
    pub fn connect(path: &Path, stream: u8) -> Result<Self> {
        // The names it finds the game's actors by are the game's own tables, a local file
        gameplay_data::tables::get()?;
        let mut memory = GuestMemory::connect(path)?;
        let main = main_module(&mut memory)?;
        Ok(Self {
            memory,
            base: main.base,
            main,
            plan: Plan::default(),
            stream,
            ranges: Vec::new(),
            reply: Reply::default(),
            second: Reply::default(),
            last: None,
            walk_needed: true,
            new_actives: false,
            walk_soon: false,
            last_walk: None,
            last_info: Instant::now(),
            points: Vec::new(),
            cost: Cost::default(),
        })
    }

    /// The header of a file of these rows
    pub fn file_header(&self) -> FileHeader {
        let unix = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.as_nanos() as i64);
        let mut sha = [0; 32];
        if let Some(text) = &self.main.sha256 {
            for (out, pair) in sha.iter_mut().zip(text.as_bytes().chunks(2)) {
                *out = core::str::from_utf8(pair)
                    .ok()
                    .and_then(|pair| u8::from_str_radix(pair, 16).ok())
                    .unwrap_or(0);
            }
        }
        FileHeader::new(unix - mono_ns() as i64, sha)
    }

    /// When the next present is due: the time to read at, if one was read
    pub fn next_read_ns(&self, gap_ns: u64) -> Option<u64> {
        self.last
            .map(|(_, t_ns)| t_ns + gap_ns.max(FRAME_NS) + PRESENT_MARGIN_NS)
    }

    /// No new present came: wait for one, asking as little as can be, for at
    /// most [`STOPPED_AFTER_NS`]
    pub fn wait_for_present(&mut self) -> Result<()> {
        let began = mono_ns();
        loop {
            let stopped = self
                .last
                .is_none_or(|(_, t_ns)| mono_ns().saturating_sub(t_ns) >= STOPPED_AFTER_NS);
            std::thread::sleep(if stopped { AGAIN_STOPPED } else { AGAIN });
            self.ranges.clear();
            self.ranges.push((self.base + ROOTS[ROOT_JOB], 8));
            self.read(true)?;
            let newer = self.second.f != self.last.map(|(f, _)| f) && self.second.f.is_some();
            if newer || mono_ns().saturating_sub(began) >= STOPPED_AFTER_NS {
                return Ok(());
            }
        }
    }

    fn read(&mut self, second: bool) -> Result<()> {
        let reply = if second {
            &mut self.second
        } else {
            &mut self.reply
        };
        self.memory.read(&self.ranges, reply)?;
        self.cost.requests += 1;
        self.cost.ranges += self.ranges.len() as u64;
        self.cost.bytes += reply.bytes() as u64;
        Ok(())
    }

    /// Read `self.ranges` and hand the answer's ranges to `f`
    fn ask<T>(&mut self, ranges: Vec<(u64, u32)>, f: impl FnOnce(&mut Reply) -> T) -> Result<T> {
        self.ranges = ranges;
        self.read(true)?;
        Ok(f(&mut self.second))
    }

    /// Each range read, as owned bytes
    fn ask_all(&mut self, ranges: Vec<(u64, u32)>) -> Result<Vec<Option<Vec<u8>>>> {
        let count = ranges.len();
        if count == 0 {
            return Ok(Vec::new());
        }
        self.ask(ranges, |reply| {
            (0..count)
                .map(|_| reply.range().map(<[u8]>::to_vec))
                .collect()
        })
    }

    /// Find every address a frame needs, as the samplers walk them
    fn walk(&mut self) -> Result<()> {
        self.cost.walks += 1;
        self.last_walk = Some(Instant::now());
        self.walk_needed = false;
        if self.last_info.elapsed() >= INFO_EVERY {
            self.last_info = Instant::now();
            let now = main_module(&mut self.memory)?;
            if now != self.main {
                bail!("the game's main module changed");
            }
        }
        let roots = self.ask_all(ROOTS.iter().map(|rva| (self.base + rva, 8)).collect())?;
        let mut plan_roots = [0; ROOTS.len()];
        for (root, bytes) in plan_roots.iter_mut().zip(&roots) {
            *root = bytes
                .as_ref()
                .map(|b| u64_at(b, 0))
                .filter(|v| pointer(*v))
                .unwrap_or(0);
        }
        self.plan.roots = plan_roots;
        self.walk_players()?;
        self.walk_camera()?;
        let salmonids = self.walk_pool(&SALMONID_POOL, plan_roots[ROOT_SALMONIDS])?;
        let eggs = self.walk_pool(&EGG_POOL, plan_roots[ROOT_EGGS])?;
        self.plan.salmonids = carried_over(salmonids, self.plan.salmonids.take());
        self.plan.eggs = carried_over(eggs, self.plan.eggs.take());
        self.walk_soon = false;
        self.walk_attacks()?;
        self.plan.stage = self.read_stage(plan_roots[ROOT_SCENES])?;
        self.plan.waves = if plan_roots[ROOT_JOB] == 0 {
            Vec::new()
        } else {
            self.read_waves()?
        };
        Ok(())
    }

    /// The spawner's attack pools, once per job; a walk after that only checks
    /// that what it found stands
    fn walk_attacks(&mut self) -> Result<()> {
        let roots = self.plan.roots;
        if roots[ROOT_JOB] == 0 || roots[ROOT_SALMONIDS] == 0 || roots[ROOT_SPAWNER] == 0 {
            self.plan.attacks = None;
            return Ok(());
        }
        if let Some(attacks) = &self.plan.attacks
            && attacks.complete
        {
            let asked = attacks
                .pools
                .iter()
                .map(|(node, _)| (node + NODE_COUNT, 4))
                .chain(
                    attacks
                        .records
                        .iter()
                        .map(|r| (r.control + CONTROL_ACTOR, CONTROL_BYTES)),
                )
                .collect();
            let read = self.ask_all(asked)?;
            let attacks = self.plan.attacks.as_ref().context("just seen")?;
            let (counts, blocks) = read.split_at(attacks.pools.len());
            let pools_stand =
                attacks.pools.iter().zip(counts).all(|((_, count), read)| {
                    read.as_deref().map(|b| i32_at(b, 0)) == Some(*count)
                });
            let actors_stand = attacks.records.iter().zip(blocks).all(|(record, block)| {
                block.as_deref().is_some_and(|block| {
                    u64_at(block, 0) == record.actor && i32_at(block, 8) == record.generation
                })
            });
            if pools_stand && actors_stand {
                return Ok(());
            }
        }
        let walked = self.walk_spawner(roots[ROOT_SPAWNER])?;
        let old = self.plan.attacks.take();
        self.plan.attacks = walked.map(|mut new| {
            if let Some(old) = old {
                let known: BTreeMap<u64, (bool, u16)> = old
                    .records
                    .iter()
                    .map(|r| (r.actor, (r.active, r.activation)))
                    .collect();
                for record in &mut new.records {
                    if let Some((active, activation)) = known.get(&record.actor) {
                        record.active = *active;
                        record.activation = *activation;
                    }
                }
            }
            new
        });
        Ok(())
    }

    /// The tree of pools, its attack pools' entries, their actors and class
    /// objects; none when the tree does not read
    fn walk_spawner(&mut self, spawner: u64) -> Result<Option<Attacks>> {
        let Some(head) = self.ask_all(vec![(spawner + SPAWNER_TREE, 8)])?.remove(0) else {
            return Ok(None);
        };
        // The tree, a level a request
        let mut nodes: BTreeMap<u64, Vec<u8>> = BTreeMap::new();
        let mut level = vec![u64_at(&head, 0)];
        while !level.is_empty() {
            level.retain(|node| pointer(*node) && !nodes.contains_key(node));
            level.sort_unstable();
            level.dedup();
            if nodes.len() + level.len() > MAX_SPAWNER_NODES {
                return Ok(None);
            }
            let read = self.ask_all(level.iter().map(|node| (*node, NODE_BYTES)).collect())?;
            let mut next = Vec::new();
            for (node, bytes) in level.iter().zip(read) {
                let Some(bytes) = bytes else { return Ok(None) };
                next.push(u64_at(&bytes, NODE_LEFT));
                next.push(u64_at(&bytes, NODE_RIGHT));
                nodes.insert(*node, bytes);
            }
            level = next;
        }
        let ordered: Vec<(u64, u64)> = nodes
            .iter()
            .map(|(node, bytes)| (*node, u64_at(bytes, NODE_NAME)))
            .collect();
        let names = self.ask_all(
            ordered
                .iter()
                .filter(|(_, name)| *name != 0 && *name < 1 << 48)
                .map(|(_, name)| (*name, POOL_NAME_BYTES))
                .collect(),
        )?;
        let readable = ordered
            .iter()
            .filter(|(_, name)| *name != 0 && *name < 1 << 48);
        // Each pool's list, in order: (kind, node, count, the next entry to read)
        let mut lists = Vec::new();
        for ((node, _), name) in readable.zip(&names) {
            let Some(name) = name else { continue };
            let end = name.iter().position(|b| *b == 0).unwrap_or(name.len());
            let name = core::str::from_utf8(&name[..end]).unwrap_or_default();
            let Some(kind) = attack_kinds()
                .iter()
                .position(|known| !known.is_empty() && *known == name)
                .filter(|kind| attack_kind_wanted(*kind))
            else {
                continue;
            };
            let count = i32_at(&nodes[node], NODE_COUNT as usize);
            if !(0..=MAX_POOL_ENTRIES).contains(&count) {
                return Ok(None);
            }
            lists.push((kind as u8, *node, count, u64_at(&nodes[node], NODE_FIRST)));
        }
        lists.sort_by_key(|list| list.0);
        let mut attacks = Attacks {
            pools: lists
                .iter()
                .map(|(_, node, count, _)| (*node, *count))
                .collect(),
            records: Vec::new(),
            complete: lists.len()
                == (0..attack_kinds().len())
                    .filter(|k| attack_kind_wanted(*k))
                    .count(),
        };
        // Entries lie side by side as a rule: a read of all that are left, followed
        // by the links, and another read only where a link leaves it
        for (kind, node, count, first) in lists {
            let anchor = node + NODE_ANCHOR;
            let mut at = first;
            let mut index = 0u16;
            let mut handles = Vec::new();
            while at != anchor && pointer(at) && i32::from(index) < MAX_POOL_ENTRIES {
                let left = (count - i32::from(index)).max(1) as u64;
                let Some(block) = self
                    .ask_all(vec![(at, (left * ENTRY_BYTES) as u32)])?
                    .remove(0)
                else {
                    break;
                };
                let start = at;
                let mut offset = 0;
                while offset + ENTRY_BYTES as usize <= block.len() && at == start + offset as u64 {
                    let entry = &block[offset..offset + ENTRY_BYTES as usize];
                    handles.push((
                        index,
                        u64_at(entry, ENTRY_CONTROL),
                        i32_at(entry, ENTRY_GENERATION),
                    ));
                    index += 1;
                    at = u64_at(entry, ENTRY_NEXT);
                    offset += ENTRY_BYTES as usize;
                }
            }
            attacks.complete &= i32::from(index) == count && count > 0;
            let usable: Vec<_> = handles
                .into_iter()
                .filter(|(_, control, generation)| pointer(*control) && *generation != -1)
                .collect();
            attacks.complete &= usable.len() == usize::from(index);
            let blocks = self.ask_all(
                usable
                    .iter()
                    .map(|(_, control, _)| (control + CONTROL_ACTOR, CONTROL_BYTES))
                    .collect(),
            )?;
            for ((index, control, generation), block) in usable.iter().zip(&blocks) {
                let actor = block.as_deref().map_or(0, |b| u64_at(b, 0));
                let stands = block
                    .as_deref()
                    .is_some_and(|b| i32_at(b, 8) == *generation);
                if !(pointer(actor) && stands) {
                    attacks.complete = false;
                    continue;
                }
                attacks.records.push(AttackRecord {
                    kind,
                    index: *index,
                    control: *control,
                    actor,
                    generation: *generation,
                    behaviour: None,
                    active: false,
                    activation: 0,
                });
            }
        }
        self.walk_attack_behaviours(&mut attacks.records)?;
        attacks.complete &= attacks.records.iter().all(|r| r.behaviour.is_some());
        Ok(Some(attacks))
    }

    /// Each attack's class object at component 0x18, by its way back to its actor
    fn walk_attack_behaviours(&mut self, records: &mut [AttackRecord]) -> Result<()> {
        let tables = self.ask_all(
            records
                .iter()
                .map(|r| (r.actor + ACTOR_COMPONENT_COUNT, 16))
                .collect(),
        )?;
        let work: Vec<(usize, u64)> = tables
            .iter()
            .enumerate()
            .filter_map(|(i, table)| {
                let table = table.as_ref()?;
                let (count, components) = (i32_at(table, 0), u64_at(table, 8));
                (count > 0x18 && count <= MAX_COMPONENTS && pointer(components))
                    .then_some((i, components + EGG_COMPONENT))
            })
            .collect();
        let entries = self.ask_all(work.iter().map(|(_, at)| (*at, 8)).collect())?;
        let work: Vec<(usize, u64)> = work
            .iter()
            .zip(&entries)
            .filter_map(|((i, _), entry)| Some((*i, u64_at(entry.as_ref()?, 0))))
            .filter(|(_, entry)| pointer(*entry))
            .collect();
        let behaviours = self.ask_all(
            work.iter()
                .map(|(_, entry)| (entry + COMPONENT_BEHAVIOUR, 8))
                .collect(),
        )?;
        let work: Vec<(usize, u64)> = work
            .iter()
            .zip(&behaviours)
            .filter_map(|((i, _), behaviour)| Some((*i, u64_at(behaviour.as_ref()?, 0))))
            .filter(|(_, behaviour)| pointer(*behaviour))
            .collect();
        let backs = self.ask_all(
            work.iter()
                .map(|(_, behaviour)| (behaviour + BEHAVIOUR_ACTOR, 8))
                .collect(),
        )?;
        for ((i, behaviour), back) in work.iter().zip(&backs) {
            if back.as_deref().map(|b| u64_at(b, 0)) == Some(records[*i].actor) {
                records[*i].behaviour = Some(*behaviour);
            }
        }
        Ok(())
    }

    /// The job's waves, tide and event; empty while they do not read
    fn read_waves(&mut self) -> Result<Vec<(u8, i32)>> {
        let follow = |bytes: Option<Vec<u8>>| bytes.map(|b| u64_at(&b, 0)).filter(|v| pointer(*v));
        let holder = self.ask_all(vec![(self.base + WAVES_HOLDER, 8)])?.remove(0);
        let Some(holder) = follow(holder) else {
            return Ok(Vec::new());
        };
        let table = self.ask_all(vec![(holder, 8)])?.remove(0);
        let Some(table) = follow(table) else {
            return Ok(Vec::new());
        };
        let rows = self
            .ask_all(vec![(table + WAVES_AT, (WAVE_ROW * WAVE_ROWS) as u32)])?
            .remove(0);
        Ok(rows.map_or_else(Vec::new, |rows| {
            rows.as_chunks::<WAVE_ROW>()
                .0
                .iter()
                .map(|row| {
                    let tide = u8::try_from(i32_at(row, WAVE_TIDE))
                        .ok()
                        .filter(|t| *t <= 2)
                        .unwrap_or(UNKNOWN_U8);
                    (tide, i32_at(row, WAVE_EVENT))
                })
                .collect()
        }))
    }

    /// The stage, by the current scene's name (`Scene/Cop_Shakeup`...)
    fn read_stage(&mut self, scenes: u64) -> Result<u8> {
        if scenes == 0 {
            return Ok(UNKNOWN_U8);
        }
        let path = self.ask_all(vec![(scenes + SCENE_NOW_AT, 8)])?.remove(0);
        let path = path.map_or(0, |b| u64_at(&b, 0));
        if path == 0 || path >= 1 << 48 {
            return Ok(UNKNOWN_U8);
        }
        let name = self.ask_all(vec![(path, SCENE_NAME_BYTES)])?.remove(0);
        let Some(name) = name else {
            return Ok(UNKNOWN_U8);
        };
        let end = name.iter().position(|b| *b == 0).unwrap_or(name.len());
        let name = core::str::from_utf8(&name[..end]).unwrap_or_default();
        let stage = name.rsplit('/').next().unwrap_or_default();
        Ok(stages()
            .iter()
            .position(|s| *s == stage)
            .map_or(UNKNOWN_U8, |at| at as u8))
    }

    /// The global player index, as `sample_player_index.py`
    fn walk_players(&mut self) -> Result<()> {
        self.plan.players = None;
        self.plan.index_handles.clear();
        let owner = self.plan.roots[ROOT_INDEX];
        if owner == 0 {
            return Ok(());
        }
        let head = self.ask_all(vec![(owner + INDEX_HEAD, 16)])?.remove(0);
        let Some(head) = head else { return Ok(()) };
        self.plan.index_head.copy_from_slice(&head);
        let (count, capacity, array) = (i32_at(&head, 0), i32_at(&head, 4), u64_at(&head, 8));
        if !(0 <= count
            && count <= capacity
            && capacity <= MAX_INDEX_SLOTS
            && (count == 0 || pointer(array)))
        {
            return Ok(());
        }
        if count == 0 {
            self.plan.players = Some(Vec::new());
            return Ok(());
        }
        let entries = self.ask_all(vec![(array, count as u32 * 8)])?.remove(0);
        let Some(entries) = entries else {
            return Ok(());
        };
        let records: Vec<u64> = (0..count as usize)
            .map(|i| u64_at(&entries, i * 8))
            .collect();
        if records.iter().any(|r| !pointer(*r)) {
            return Ok(());
        }
        let handles = self.ask_all(
            records
                .iter()
                .map(|r| (r + INDEX_HANDLE + HANDLE_REST, 12))
                .collect(),
        )?;
        let mut work = Vec::new();
        for (slot, (record, handle)) in records.iter().zip(&handles).enumerate() {
            let held: [u8; 12] = handle
                .as_deref()
                .and_then(|h| h.try_into().ok())
                .unwrap_or([0; 12]);
            self.plan
                .index_handles
                .push((record + INDEX_HANDLE + HANDLE_REST, held));
            let (control, generation) = (u64_at(&held, 0), i32_at(&held, 8));
            if handle.is_some() && generation != -1 && pointer(control) {
                work.push((slot as u8, control, generation));
            }
        }
        let blocks = self.ask_all(
            work.iter()
                .map(|(_, control, _)| (control + CONTROL_ACTOR, CONTROL_BYTES))
                .collect(),
        )?;
        let mut found: Vec<PlayerPlan> = Vec::new();
        for ((slot, control, generation), block) in work.iter().zip(&blocks) {
            let Some(block) = block else { continue };
            let actor = u64_at(block, 0);
            if i32_at(block, 8) == *generation && pointer(actor) {
                found.push(PlayerPlan {
                    slot: *slot,
                    control: *control,
                    generation: *generation,
                    actor,
                    ..PlayerPlan::default()
                });
            }
        }
        let actors = self.ask_all(
            found
                .iter()
                .flat_map(|p| {
                    [
                        (p.actor + ACTOR_NAME, 16),
                        (p.actor + ACTOR_INDEX, 4),
                        (p.actor + ACTOR_CORE, 8),
                    ]
                })
                .collect(),
        )?;
        let mut players = Vec::new();
        for (player, parts) in found.into_iter().zip(actors.chunks(3)) {
            let (Some(head), Some(index), Some(core)) = (&parts[0], &parts[1], &parts[2]) else {
                continue;
            };
            let lifecycle = i32_at(head, 12);
            let name = u64_at(head, 0);
            if (7..=11).contains(&lifecycle)
                || i32_at(index, 0) != i32::from(player.slot)
                || name == 0
                || name >= 1 << 48
                || self.name_of(name)?.as_deref() != Some("SplPlayer")
            {
                continue;
            }
            let core = Some(u64_at(core, 0)).filter(|c| pointer(*c));
            players.push(PlayerPlan {
                name,
                core_slot: core,
                core,
                ..player
            });
        }
        // The core, if it points back at its actor, and what it holds
        let cores = self.ask_all(
            players
                .iter()
                .filter_map(|p| p.core)
                .flat_map(|core| {
                    [(core + CORE_ACTOR, 8), (core + CORE_ITEMS, 8)]
                        .into_iter()
                        .chain(CORE_OBJECTS.iter().map(move |at| (core + at, 8)))
                })
                .collect(),
        )?;
        let mut cores = cores.chunks(2 + CORE_OBJECTS.len());
        for player in players.iter_mut().filter(|p| p.core.is_some()) {
            let parts = cores.next().context("a core's reads")?;
            let back = parts[0].as_ref().map(|b| u64_at(b, 0));
            if back != Some(player.actor) {
                player.core = None;
                continue;
            }
            let pointer_at = |at: usize| {
                parts[at]
                    .as_ref()
                    .map(|b| u64_at(b, 0))
                    .filter(|o| pointer(*o))
            };
            player.items = pointer_at(1);
            player.objects = core::array::from_fn(|at| pointer_at(2 + at));
        }
        let slots = self.ask_all(
            players
                .iter()
                .filter_map(|p| p.items)
                .flat_map(|items| {
                    (0..3).map(move |kind| (items + ITEMS_MAIN + kind * ITEMS_STEP, 8))
                })
                .collect(),
        )?;
        let mut slots = slots.chunks(3);
        for player in players.iter_mut().filter(|p| p.items.is_some()) {
            let parts = slots.next().context("the items' reads")?;
            player.weapons = core::array::from_fn(|kind| {
                parts[kind]
                    .as_ref()
                    .map(|b| u64_at(b, 0))
                    .filter(|r| pointer(*r))
            });
        }
        self.plan.players = Some(players);
        Ok(())
    }

    /// The camera the game projects with, as `sample_camera.py`
    fn walk_camera(&mut self) -> Result<()> {
        self.plan.camera = None;
        let owner = self.plan.roots[ROOT_CAMERA];
        if owner == 0 {
            return Ok(());
        }
        let parts = self.ask_all(vec![(owner, 8), (owner + CAMERA_SLOT, 8)])?;
        let (Some(kind), Some(slot)) = (&parts[0], &parts[1]) else {
            return Ok(());
        };
        if u64_at(kind, 0) == self.base + CAMERA_OWNER_TYPE && pointer(u64_at(slot, 0)) {
            self.plan.camera = Some(u64_at(slot, 0));
        }
        Ok(())
    }

    /// An actor's name, read once per pointer
    fn name_of(&mut self, pointer: u64) -> Result<Option<String>> {
        if let Some(known) = self.plan.names.get(&pointer) {
            return Ok(known.clone());
        }
        let bytes = self.ask_all(vec![(pointer, 96)])?.remove(0);
        let name = bytes.and_then(|bytes| {
            let end = bytes.iter().position(|b| *b == 0)?;
            String::from_utf8(bytes[..end].to_vec()).ok()
        });
        // Not kept when unreadable: a name is read again next time
        if name.is_some() {
            self.plan.names.insert(pointer, name.clone());
        }
        Ok(name)
    }

    /// A pool, as `sample_pool` in `sample_actor_pools.py`; none when its
    /// checks fail. An actor's name is checked when it is active.
    fn walk_pool(&mut self, kind: &PoolKind, root: u64) -> Result<Option<Pool>> {
        if root == 0 {
            return Ok(None);
        }
        let head_bytes = kind.flat_at as u32 + 16;
        let head = self.ask_all(vec![(root, head_bytes)])?.remove(0);
        let Some(head) = head else { return Ok(None) };
        let flat_at = kind.flat_at as usize;
        let buckets: Vec<(i32, i32, u64)> = (0..(kind.names)().len())
            .map(|k| {
                let at = 8 + 32 * k;
                (
                    i32_at(&head, at),
                    i32_at(&head, at + 4),
                    u64_at(&head, at + 8),
                )
            })
            .collect();
        let (count, capacity, list) = (
            i32_at(&head, flat_at),
            i32_at(&head, flat_at + 4),
            u64_at(&head, flat_at + 8),
        );
        let total: i64 = buckets.iter().map(|(n, _, _)| i64::from(*n)).sum();
        if total > i64::from(MAX_RECORDS)
            || buckets.iter().any(|(n, cap, at)| {
                *n < 0 || n > cap || *cap > MAX_RECORDS || (*n > 0 && !pointer(*at))
            })
            || i64::from(count) != total
            || count < 0
            || count > capacity
            || capacity > MAX_RECORDS
            || (total > 0 && !pointer(list))
        {
            return Ok(None);
        }
        let mut flat = [0; 16];
        flat.copy_from_slice(&head[flat_at..flat_at + 16]);
        if total == 0 {
            return Ok(Some(Pool {
                flat,
                records: Vec::new(),
            }));
        }
        // The kinds' lists must add up to the flat one
        let filled: Vec<(usize, i32, u64)> = buckets
            .iter()
            .enumerate()
            .filter(|(_, (n, _, _))| *n > 0)
            .map(|(k, (n, _, at))| (k, *n, *at))
            .collect();
        let mut asked: Vec<(u64, u32)> = filled
            .iter()
            .map(|(_, n, at)| (*at, *n as u32 * 8))
            .collect();
        asked.push((list, count as u32 * 8));
        let arrays = self.ask_all(asked)?;
        let (flat_list, by_kind) = arrays.split_last().context("no arrays")?;
        let Some(flat_list) = flat_list else {
            return Ok(None);
        };
        let mut records = Vec::with_capacity(count as usize);
        for ((k, n, _), array) in filled.iter().zip(by_kind) {
            let Some(array) = array else { return Ok(None) };
            for i in 0..*n as usize {
                let record = u64_at(array, i * 8);
                if u64_at(flat_list, records.len() * 8) != record || !pointer(record) {
                    return Ok(None);
                }
                records.push(PoolRecord {
                    record,
                    kind: *k as u8,
                    ..PoolRecord::default()
                });
            }
        }
        let mut seen: Vec<u64> = records.iter().map(|r| r.record).collect();
        seen.sort_unstable();
        seen.dedup();
        if seen.len() != records.len() {
            return Ok(None);
        }
        let handles = self.ask_all(
            records
                .iter()
                .map(|r| (r.record + kind.handle_at + HANDLE_REST, 12))
                .collect(),
        )?;
        let mut with_block = Vec::new();
        for (i, (record, handle)) in records.iter_mut().zip(&handles).enumerate() {
            let Some(handle) = handle else { continue };
            record.handle.copy_from_slice(handle);
            let (control, generation) = (u64_at(handle, 0), i32_at(handle, 8));
            if generation != -1 && pointer(control) {
                with_block.push((i, control, generation));
            }
        }
        let blocks = self.ask_all(
            with_block
                .iter()
                .map(|(_, control, _)| (control + CONTROL_ACTOR, CONTROL_BYTES))
                .collect(),
        )?;
        for ((i, control, generation), block) in with_block.iter().zip(&blocks) {
            let Some(block) = block else { continue };
            let actor = u64_at(block, 0);
            if i32_at(block, 8) == *generation && pointer(actor) {
                records[*i].actor = Some((*control, actor, *generation));
            }
        }
        self.walk_behaviours(kind, &mut records)?;
        Ok(Some(Pool { flat, records }))
    }

    /// Each actor's behaviour and what is read through it: an egg's state
    /// holder, as `annotate_egg_states`, by the behaviour's type and its actor;
    /// a Salmonid's first damage receiver's health, as `rec_enemy.py`, by the
    /// health's way back to the behaviour
    fn walk_behaviours(&mut self, kind: &PoolKind, records: &mut [PoolRecord]) -> Result<()> {
        let with_actor: Vec<usize> = records
            .iter()
            .enumerate()
            .filter(|(_, r)| r.actor.is_some())
            .map(|(i, _)| i)
            .collect();
        let actor_of = |i: usize, records: &[PoolRecord]| records[i].actor.map_or(0, |a| a.1);
        let tables = self.ask_all(
            with_actor
                .iter()
                .map(|i| (actor_of(*i, records) + ACTOR_COMPONENT_COUNT, 16))
                .collect(),
        )?;
        let mut work: Vec<(usize, u64)> = Vec::new();
        for (i, table) in with_actor.iter().zip(&tables) {
            let Some(table) = table else { continue };
            let (count, components) = (i32_at(table, 0), u64_at(table, 8));
            if count > 0x18 && count <= MAX_COMPONENTS && pointer(components) {
                work.push((*i, components));
            }
        }
        let entries = self.ask_all(work.iter().map(|(_, c)| (c + EGG_COMPONENT, 8)).collect())?;
        let work: Vec<(usize, u64)> = work
            .iter()
            .zip(&entries)
            .filter_map(|((i, _), entry)| Some((*i, u64_at(entry.as_ref()?, 0))))
            .filter(|(_, entry)| pointer(*entry))
            .collect();
        let behaviours = self.ask_all(
            work.iter()
                .map(|(_, entry)| (entry + COMPONENT_BEHAVIOUR, 8))
                .collect(),
        )?;
        let work: Vec<(usize, u64)> = work
            .iter()
            .zip(&behaviours)
            .filter_map(|((i, _), behaviour)| Some((*i, u64_at(behaviour.as_ref()?, 0))))
            .filter(|(_, behaviour)| pointer(*behaviour))
            .collect();
        if !kind.eggs {
            return self.walk_health(&work, records);
        }
        let checks = self.ask_all(
            work.iter()
                .flat_map(|(_, b)| [(*b, 8), (b + BEHAVIOUR_ACTOR, 8), (b + BEHAVIOUR_STATES, 8)])
                .collect(),
        )?;
        for ((i, behaviour), parts) in work.iter().zip(checks.chunks(3)) {
            let (Some(kind), Some(actor), Some(holder)) = (&parts[0], &parts[1], &parts[2]) else {
                continue;
            };
            let holder = u64_at(holder, 0);
            if u64_at(kind, 0) == self.base + BEHAVIOUR_TYPE
                && u64_at(actor, 0) == actor_of(*i, records)
                && pointer(holder)
            {
                records[*i].behaviour = Some((*behaviour, holder));
            }
        }
        Ok(())
    }

    /// A Salmonid's first damage receivers' health, from its behaviour
    fn walk_health(&mut self, work: &[(usize, u64)], records: &mut [PoolRecord]) -> Result<()> {
        let holders = self.ask_all(
            work.iter()
                .map(|(_, behaviour)| (behaviour + BEHAVIOUR_HOLDER, 8))
                .collect(),
        )?;
        for ((i, behaviour), holder) in work.iter().zip(&holders) {
            let holder = holder.as_deref().map_or(0, |h| u64_at(h, 0));
            if pointer(holder) {
                records[*i].salmonid = Some(SalmonidPlan {
                    behaviour: *behaviour,
                    holder,
                    driver: None,
                    bodies: Vec::new(),
                    ring: None,
                    nav: None,
                });
            }
        }
        let eels: Vec<usize> = work
            .iter()
            .map(|(i, _)| *i)
            .filter(|i| records[*i].kind == KIND_EEL && records[*i].salmonid.is_some())
            .collect();
        let drivers = self.ask_all(
            eels.iter()
                .filter_map(|i| records[*i].salmonid.as_ref())
                .map(|plan| (plan.behaviour + EEL_DRIVER, 8))
                .collect(),
        )?;
        for (i, driver) in eels.iter().zip(&drivers) {
            let driver = driver.as_deref().map_or(0, |d| u64_at(d, 0));
            if let Some(plan) = &mut records[*i].salmonid
                && pointer(driver)
            {
                plan.driver = Some(driver);
            }
        }
        self.walk_weak_points(work, records)?;
        self.walk_nav(work, records)?;
        let damage = self.ask_all(
            work.iter()
                .map(|(_, behaviour)| (behaviour + BEHAVIOUR_DAMAGE, 8))
                .collect(),
        )?;
        let work: Vec<(usize, u64, u64)> = work
            .iter()
            .zip(&damage)
            .filter_map(|((i, behaviour), d)| Some((*i, *behaviour, u64_at(d.as_ref()?, 0))))
            .filter(|(_, _, d)| pointer(*d))
            .collect();
        let heads = self.ask_all(
            work.iter()
                .map(|(_, _, d)| (d + DAMAGE_RECEIVERS, 16))
                .collect(),
        )?;
        for ((i, _, _), head) in work.iter().zip(&heads) {
            records[*i].receivers = head
                .as_ref()
                .and_then(|head| u8::try_from(i32_at(head, 0)).ok());
        }
        let work: Vec<(usize, u64, u64, usize)> = work
            .iter()
            .zip(&heads)
            .filter_map(|((i, behaviour, _), head)| {
                let head = head.as_ref()?;
                let (count, array) = (i32_at(head, 0), u64_at(head, 8));
                (0 < count && count <= MAX_RECEIVERS && pointer(array)).then_some((
                    *i,
                    *behaviour,
                    array,
                    (count as usize).min(HP_RECEIVERS + HP_RECEIVERS_PAST),
                ))
            })
            .collect();
        let lists = self.ask_all(
            work.iter()
                .map(|(_, _, array, count)| (*array, *count as u32 * 8))
                .collect(),
        )?;
        let mut receivers: Vec<(usize, u64, u64)> = Vec::new();
        for ((i, behaviour, _, count), list) in work.iter().zip(&lists) {
            let Some(list) = list else { continue };
            for at in 0..*count {
                let receiver = u64_at(list, at * 8);
                if pointer(receiver) {
                    receivers.push((*i, *behaviour, receiver));
                }
            }
        }
        let healths = self.ask_all(
            receivers
                .iter()
                .map(|(_, _, receiver)| (receiver + RECEIVER_HEALTH, 8))
                .collect(),
        )?;
        for ((i, behaviour, _), health) in receivers.iter().zip(&healths) {
            let Some(health) = health.as_ref().map(|h| u64_at(h, 0)) else {
                continue;
            };
            if pointer(health) {
                let (_, list) = records[*i]
                    .health
                    .get_or_insert_with(|| (*behaviour, Vec::new()));
                list.push(health);
            }
        }
        Ok(())
    }

    /// Each Salmonid's weak points' rigid bodies, and a Flipper-Flopper's ring's query caches
    /// A lesser Salmonid's movement wrapper, motion component and cached route, by the wrapper's way back to the actor
    fn walk_nav(&mut self, work: &[(usize, u64)], records: &mut [PoolRecord]) -> Result<()> {
        let lesser: Vec<(usize, u64)> = work
            .iter()
            .copied()
            .filter(|(i, _)| records[*i].kind <= LAST_LESSER && records[*i].salmonid.is_some())
            .collect();
        let wrappers = self.ask_all(
            lesser
                .iter()
                .map(|(_, behaviour)| (behaviour + BEHAVIOUR_WRAPPER, 8))
                .collect(),
        )?;
        let lesser: Vec<(usize, u64)> = lesser
            .iter()
            .zip(&wrappers)
            .filter_map(|((i, _), w)| Some((*i, u64_at(w.as_ref()?, 0))))
            .filter(|(_, w)| pointer(*w))
            .collect();
        let parts = self.ask_all(
            lesser
                .iter()
                .flat_map(|(_, w)| {
                    [
                        (w + WRAPPER_ACTOR, 8),
                        (w + WRAPPER_TABLE, 8),
                        (w + WRAPPER_MOTION, 8),
                    ]
                })
                .collect(),
        )?;
        for ((i, wrapper), parts) in lesser.iter().zip(parts.chunks(3)) {
            let (Some(actor), Some(table), Some(motion)) = (&parts[0], &parts[1], &parts[2]) else {
                continue;
            };
            let (table, motion) = (u64_at(table, 0), u64_at(motion, 0));
            if Some(u64_at(actor, 0)) == records[*i].actor.map(|a| a.1)
                && pointer(table)
                && pointer(motion)
                && let Some(plan) = &mut records[*i].salmonid
            {
                plan.nav = Some(NavPlan {
                    wrapper: *wrapper,
                    motion,
                    table,
                });
            }
        }
        Ok(())
    }

    fn walk_weak_points(
        &mut self,
        work: &[(usize, u64)],
        records: &mut [PoolRecord],
    ) -> Result<()> {
        // Where each body's pointer lives: (record, slot, place, the point in its frame)
        let mut places: Vec<(usize, usize, u64, [f32; 3])> = Vec::new();
        for (i, behaviour) in work {
            let of = |list: &[(u64, [f32; 3])]| {
                list.iter()
                    .enumerate()
                    .map(|(slot, (at, local))| (*i, slot, behaviour + at, *local))
                    .collect::<Vec<_>>()
            };
            match records[*i].kind {
                KIND_LID => places.extend(of(&WEAK_LID)),
                KIND_FLYFISH => places.extend(of(&WEAK_FLYFISH)),
                KIND_STEELHEAD => places.extend(of(&WEAK_STEELHEAD)),
                KIND_DRIZZLER => places.extend(of(&WEAK_DRIZZLER)),
                KIND_FISH_STICK => places.extend(
                    (0..WEAK_POINTS as u64)
                        .map(|f| (*i, f as usize, behaviour + WEAK_FISH_AT + f * 8, WEAK_FISH)),
                ),
                KIND_STINGER => {
                    let table = self.ask_all(vec![(behaviour + STINGER_RECORDS, 8)])?;
                    let table = table[0].as_deref().map_or(0, |t| u64_at(t, 0));
                    if pointer(table) {
                        places.extend(STINGER_POT_Y.iter().enumerate().map(|(pot, y)| {
                            (
                                *i,
                                pot,
                                table + STINGER_STEP * (pot as u64 + 1) + STINGER_BODY,
                                [0.0, *y, 0.0],
                            )
                        }));
                    }
                }
                KIND_FLIPPER => {
                    let ring = self.walk_ring(*behaviour)?;
                    if let Some(plan) = &mut records[*i].salmonid {
                        plan.ring = ring;
                    }
                }
                _ => {}
            }
        }
        let bodies = self.ask_all(places.iter().map(|p| (p.2, 8)).collect())?;
        for ((i, slot, place, local), body) in places.into_iter().zip(&bodies) {
            let body = body.as_deref().map_or(0, |b| u64_at(b, 0));
            if let Some(plan) = &mut records[i].salmonid
                && pointer(body)
            {
                plan.bodies.push(WeakBody {
                    place,
                    body,
                    slot,
                    local,
                });
            }
        }
        Ok(())
    }

    /// A Flipper-Flopper's ring's query caches, when it has any
    fn walk_ring(&mut self, behaviour: u64) -> Result<Option<RingPlan>> {
        let owner = self.ask_all(vec![(behaviour + RING_OWNER, 8)])?;
        let owner = owner[0].as_deref().map_or(0, |o| u64_at(o, 0));
        if !pointer(owner) {
            return Ok(None);
        }
        let manager = self.ask_all(vec![(owner + RING_MANAGER, 8)])?;
        let manager = manager[0].as_deref().map_or(0, |m| u64_at(m, 0));
        if !pointer(manager) {
            return Ok(None);
        }
        let parts = self.ask_all(vec![
            (manager, 16),
            (behaviour + RING_SELECTED, 4),
            (behaviour + RING_SELECTED_LIST, 8),
        ])?;
        let (Some(head), Some(selected), Some(list)) = (&parts[0], &parts[1], &parts[2]) else {
            return Ok(None);
        };
        let (count, records) = (i32_at(head, 0), u64_at(head, 8));
        let (selected, list) = (i32_at(selected, 0), u64_at(list, 0));
        if !(1..=RING_MOST).contains(&count)
            || !(1..=RING_MOST).contains(&selected)
            || !pointer(records)
            || !pointer(list)
        {
            return Ok(None);
        }
        let table = self.ask_all(vec![(list, selected as u32 * 8)])?;
        let Some(table) = &table[0] else {
            return Ok(None);
        };
        let entries: Vec<u64> = (0..selected as usize)
            .map(|j| u64_at(table, j * 8))
            .collect();
        Ok(entries.iter().all(|e| pointer(*e)).then_some(RingPlan {
            records,
            count: count as u32,
            entries,
        }))
    }

    /// Whether a walk is due, by the clock or because a frame asked
    fn walk_due(&self) -> bool {
        let since = self.last_walk.map(|at| at.elapsed());
        self.walk_needed
            || since.is_none_or(|since| {
                since >= WALK_EVERY || (self.walk_soon && since >= WALK_SOON_EVERY)
            })
    }

    /// The frame's one request
    fn push_frame(&mut self) {
        let ranges = &mut self.ranges;
        ranges.clear();
        let plan = &self.plan;
        for rva in ROOTS {
            ranges.push((self.base + rva, 8));
        }
        let roots = plan.roots;
        if roots[ROOT_JOB] != 0 {
            ranges.push((roots[ROOT_JOB] + JOB_WAVE, 4));
            ranges.push((roots[ROOT_JOB] + JOB_TIMER, 4));
        }
        if roots[ROOT_PLAYERS] != 0 {
            ranges.push((roots[ROOT_PLAYERS] + PLAYERS_QUOTA, 4));
            for slot in 0..PLAYER_SLOTS as u64 {
                ranges.push((
                    roots[ROOT_PLAYERS] + PLAYERS_EGGS + slot * PLAYERS_EGGS_STEP,
                    12,
                ));
            }
        }
        if roots[ROOT_ERROR] != 0 {
            ranges.push((roots[ROOT_ERROR] + ERROR_ID, 4));
        }
        if roots[ROOT_INK_KEY] != 0 {
            ranges.push((roots[ROOT_INK_KEY], 4));
        }
        if roots[ROOT_CAMERA] != 0 {
            ranges.push((roots[ROOT_CAMERA] + CAMERA_SLOT, 8));
        }
        if let Some(camera) = plan.camera {
            for (at, len) in [
                (0, 8),
                (CAMERA_READY, 1),
                (CAMERA_POSITION, 12),
                (CAMERA_VIEW_TYPE_AT, 8),
                (CAMERA_VIEW, 48),
                (CAMERA_PROJECTION_TYPE_AT, 8),
                (CAMERA_NEAR, 8),
                (CAMERA_TAN, 16),
            ] {
                ranges.push((camera + at, len));
            }
        }
        if roots[ROOT_INDEX] != 0 {
            ranges.push((roots[ROOT_INDEX] + INDEX_HEAD, 16));
            for (place, _) in &plan.index_handles {
                ranges.push((*place, 12));
            }
        }
        for player in plan.players.iter().flatten() {
            ranges.push((player.control + CONTROL_ACTOR, CONTROL_BYTES));
            ranges.push((player.actor + ACTOR_NAME, 16));
            ranges.push((player.actor + ACTOR_POSITION, 48));
            ranges.push((player.actor + ACTOR_INDEX, 4));
            ranges.push((player.actor + ACTOR_CORE, 8));
            if let Some(core) = player.core {
                ranges.push((core + CORE_INK, 12));
                ranges.push((core + CORE_ITEMS, 8));
                ranges.push((core + CORE_VELOCITY, 12));
                ranges.push((core + CORE_NORMAL, 12));
                ranges.push((core + CORE_AIM, 16));
                ranges.push((core + CORE_SURGE, 1));
                ranges.push((core + CORE_PAINT, 4));
                for at in CORE_OBJECTS {
                    ranges.push((core + at, 8));
                }
                for (object, reads) in player.objects.iter().zip(OBJECT_READS) {
                    if let Some(object) = object {
                        for (at, len) in reads {
                            ranges.push((object + at, *len));
                        }
                    }
                }
            }
            if let Some(items) = player.items {
                for kind in 0..3 {
                    ranges.push((items + ITEMS_MAIN + kind * ITEMS_STEP, 8));
                }
            }
            for weapon in player.weapons.iter().flatten() {
                ranges.push((weapon + ITEM_KIND, 8));
            }
            if roots[ROOT_PLAYERS] != 0 && usize::from(player.slot) < PLAYER_SLOTS {
                ranges.push((
                    roots[ROOT_PLAYERS] + SLOT_BLOCK + u64::from(player.slot) * PLAYERS_EGGS_STEP,
                    SLOT_BLOCK_BYTES,
                ));
            }
        }
        for (root, kind, pool) in [
            (roots[ROOT_SALMONIDS], &SALMONID_POOL, &plan.salmonids),
            (roots[ROOT_EGGS], &EGG_POOL, &plan.eggs),
        ] {
            let Some(pool) = pool else { continue };
            ranges.push((root + kind.flat_at, 16));
            for record in &pool.records {
                match record.actor {
                    Some((_, actor, _)) => ranges.push((actor + ACTOR_LIFECYCLE, 4)),
                    None => ranges.push((record.record + kind.handle_at + HANDLE_REST, 12)),
                }
            }
            for record in pool.records.iter().filter(|r| r.active) {
                push_active(ranges, kind, record);
            }
        }
        if let Some(attacks) = &plan.attacks {
            for record in &attacks.records {
                ranges.push((record.actor + ACTOR_LIFECYCLE, 4));
            }
            for record in attacks.records.iter().filter(|r| r.active) {
                push_attack(ranges, record);
            }
        }
    }

    /// Read the row of the latest present; none when no new present came or
    /// the game's structures moved under the reads
    pub fn read_row(&mut self) -> Result<Option<Row>> {
        for attempt in 1..=READS_OF_A_ROW {
            if self.walk_due() {
                self.walk()?;
            }
            self.push_frame();
            self.new_actives = false;
            self.read(false)?;
            let (Some(f), Some(t_ns)) = (self.reply.f, self.reply.t_ns) else {
                return Ok(None);
            };
            if let Some((last, _)) = self.last {
                if f == last {
                    return Ok(None);
                }
                // The emulator's count went back: another run, addresses and all
                if f < last {
                    bail!("the frame number went back, from {last} to {f}");
                }
            }
            let row = self.take_frame(f, t_ns)?;
            // Something moved: once more after a walk, so the row has it
            if self.walk_needed && attempt < READS_OF_A_ROW {
                continue;
            }
            if let Some(row) = row {
                self.last = Some((f, t_ns));
                return Ok(Some(row));
            }
        }
        Ok(None)
    }

    /// The row from the frame's request; none when its roots are not the
    /// plan's, which needs a walk
    fn take_frame(&mut self, f: u64, t_ns: u64) -> Result<Option<Row>> {
        let mut reply = core::mem::take(&mut self.reply);
        let row = self.take_frame_from(&mut reply, f, t_ns);
        self.reply = reply;
        row
    }

    fn take_frame_from(&mut self, reply: &mut Reply, f: u64, t_ns: u64) -> Result<Option<Row>> {
        let mut roots = [0; ROOTS.len()];
        for root in &mut roots {
            *root = reply.next_u64().filter(|v| pointer(*v)).unwrap_or(0);
        }
        if roots != self.plan.roots {
            self.walk_needed = true;
            return Ok(None);
        }
        let (mut wave, mut timer_frames) = (UNKNOWN_I16, UNKNOWN_I32);
        if roots[ROOT_JOB] != 0 {
            wave = reply.next_i32().map_or(UNKNOWN_I16, in_i16);
            timer_frames = reply.next_i32().unwrap_or(UNKNOWN_I32);
        }
        let (mut quota, mut egg_counts) = (UNKNOWN_I16, [EggCounts::UNKNOWN; PLAYER_SLOTS]);
        if roots[ROOT_PLAYERS] != 0 {
            quota = reply.next_i32().map_or(UNKNOWN_I16, in_i16);
            for counts in &mut egg_counts {
                if let Some(bytes) = reply.range() {
                    *counts = EggCounts {
                        held: in_i16(i32_at(bytes, 0)),
                        banked_wave: in_i16(i32_at(bytes, 4)),
                        banked_job: in_i16(i32_at(bytes, 8)),
                    };
                }
            }
        }
        let mut error_id = UNKNOWN_U32;
        if roots[ROOT_ERROR] != 0 {
            error_id = reply.next_i32().map_or(UNKNOWN_U32, |id| id as u32);
        }
        let ink_key = if roots[ROOT_INK_KEY] != 0 {
            reply.range().map(|k| [k[0], k[1], k[2], k[3]])
        } else {
            None
        };
        let (camera, camera_flags) = self.take_camera(reply, roots[ROOT_CAMERA] != 0);
        let players = self.take_players(
            reply,
            roots[ROOT_INDEX] != 0,
            ink_key,
            roots[ROOT_PLAYERS] != 0,
        );
        self.points.clear();
        let salmonids = self.take_pool(reply, &SALMONID_POOL)?;
        let eggs = self.take_pool(reply, &EGG_POOL)?;
        let attacks = self.take_attacks(reply)?;
        // The new actives' reads, if any, are the row's last
        let read_end_ns = self.second_end(reply);
        // Before the first wave its number reads -1: the job's first wave is what comes
        let (tide, event) = self
            .plan
            .waves
            .get(usize::try_from(wave.max(0)).unwrap_or(0))
            .copied()
            .unwrap_or((UNKNOWN_U8, UNKNOWN_I32));
        Ok(Some(Row {
            stream: self.stream,
            flags: camera_flags | if roots[ROOT_JOB] != 0 { FLAG_IN_JOB } else { 0 },
            f,
            f_spread: self
                .second_f(reply)
                .saturating_sub(f)
                .min(u64::from(u8::MAX)) as u8,
            t_ns,
            read_start_ns: reply.read_start_ns,
            read_ns: read_end_ns
                .saturating_sub(reply.read_start_ns)
                .min(u64::from(u32::MAX)) as u32,
            wave,
            timer_frames,
            quota,
            error_id,
            egg_counts,
            stage: self.plan.stage,
            tide,
            event,
            camera,
            players,
            salmonids,
            eggs,
            attacks,
        }))
    }

    /// The active attacks of the frame's request, by kind and place, an Eel's points
    /// among them; none without a walk of the spawner
    fn take_attacks(&mut self, reply: &mut Reply) -> Result<Option<Vec<Attack>>> {
        let Some(mut attacks) = self.plan.attacks.take() else {
            return Ok(None);
        };
        let row = self.take_attacks_from(reply, &mut attacks);
        self.plan.attacks = Some(attacks);
        row
    }

    fn take_attacks_from(
        &mut self,
        reply: &mut Reply,
        attacks: &mut Attacks,
    ) -> Result<Option<Vec<Attack>>> {
        let mut known = true;
        let mut failed = false;
        let mut now_active = vec![false; attacks.records.len()];
        for active in &mut now_active {
            match reply.next_i32() {
                Some(lifecycle) => *active = lifecycle == ACTOR_ACTIVE,
                None => failed = true,
            }
        }
        let mut out = Vec::new();
        let mut names = Vec::new();
        for (i, record) in attacks.records.iter().enumerate().filter(|(_, r)| r.active) {
            match take_attack(reply, record) {
                TakenAttack::Gone => now_active[i] = false,
                TakenAttack::Failed => {
                    failed = true;
                    now_active[i] = false;
                }
                TakenAttack::Active(attack, name) if now_active[i] => {
                    out.push(attack);
                    names.push((i, name));
                }
                // Gone between the two reads of its lifecycle
                TakenAttack::Active(..) => {}
            }
        }
        // Newly active: one more request, in a frame that has any
        let new: Vec<usize> = (0..attacks.records.len())
            .filter(|i| now_active[*i] && !attacks.records[*i].active)
            .collect();
        if !new.is_empty() {
            let mut ranges = Vec::new();
            for i in &new {
                push_attack(&mut ranges, &attacks.records[*i]);
            }
            self.ranges = ranges;
            self.read(true)?;
            self.new_actives = true;
            for i in new {
                let mut record = attacks.records[i].clone();
                record.activation = record.activation.wrapping_add(1);
                match take_attack(&mut self.second, &record) {
                    TakenAttack::Gone => now_active[i] = false,
                    TakenAttack::Failed => {
                        failed = true;
                        now_active[i] = false;
                    }
                    TakenAttack::Active(attack, name) => {
                        attacks.records[i].activation = record.activation;
                        out.push(attack);
                        names.push((i, name));
                    }
                }
            }
        }
        for (i, name) in names {
            let kind = usize::from(attacks.records[i].kind);
            if self.name_of(name)?.as_deref() != attack_kinds().get(kind).copied() {
                failed = true;
                now_active[i] = false;
                let (kind, index) = (attacks.records[i].kind, attacks.records[i].index);
                out.retain(|a| (a.kind, a.index) != (kind, index));
            }
        }
        if failed {
            // Its actors have moved: the next walk reads the tree again
            attacks.complete = false;
            self.walk_needed = true;
            known = false;
        }
        for (record, active) in attacks.records.iter_mut().zip(now_active) {
            record.active = active;
        }
        out.append(&mut self.points);
        out.sort_by_key(|a| (a.kind, a.index));
        Ok(known.then_some(out))
    }

    /// When the row's reads ended: those of the new actives, if it had any
    fn second_end(&self, reply: &Reply) -> u64 {
        if self.new_actives {
            self.second.read_end_ns
        } else {
            reply.read_end_ns
        }
    }

    /// The latest `f` the row's reads saw
    fn second_f(&self, reply: &Reply) -> u64 {
        if self.new_actives {
            self.second.f.unwrap_or(0)
        } else {
            reply.f.unwrap_or(0)
        }
    }

    fn take_camera(&mut self, reply: &mut Reply, slot_read: bool) -> (Camera, u8) {
        let slot = if slot_read { reply.next_u64() } else { None };
        let Some(camera) = self.plan.camera else {
            return (Camera::UNKNOWN, 0);
        };
        let kind = reply.next_u64();
        let ready = reply.range().map(|b| b[0]);
        let position = reply.range().map(f32s::<3>);
        let view_kind = reply.next_u64();
        let view = reply.range().map(f32s::<12>);
        let projection_kind = reply.next_u64();
        let near_far = reply.range().map(f32s::<2>);
        let lens = reply.range().map(f32s::<4>);
        if slot != Some(camera) {
            self.walk_needed = true;
            return (Camera::UNKNOWN, 0);
        }
        let (Some(position), Some(view), Some([near, far]), Some([tan, aspect, off_x, off_y])) =
            (position, view, near_far, lens)
        else {
            return (Camera::UNKNOWN, 0);
        };
        let typed = kind == Some(self.base + CAMERA_TYPE)
            && view_kind == Some(self.base + CAMERA_VIEW_TYPE)
            && projection_kind == Some(self.base + CAMERA_PROJECTION_TYPE);
        let lens_good = 0.0 < near && near < far && tan > 0.0 && aspect > 0.0;
        if !typed || ready.is_none_or(|ready| ready == 0) || !lens_good {
            return (Camera::UNKNOWN, 0);
        }
        let flags = FLAG_CAMERA
            | if off_x != 0.0 || off_y != 0.0 {
                FLAG_CAMERA_OFFSET
            } else {
                0
            };
        let camera = Camera {
            rotation: [
                [view[0], view[1], view[2]],
                [view[4], view[5], view[6]],
                [view[8], view[9], view[10]],
            ],
            position,
            near,
            far,
            tan_half_fov: tan,
            aspect,
        };
        (camera, flags)
    }

    fn take_players(
        &mut self,
        reply: &mut Reply,
        index_read: bool,
        ink_key: Option<[u8; 4]>,
        slots_read: bool,
    ) -> Option<Vec<Player>> {
        let mut known = index_read;
        if index_read {
            let head = reply.range().map(<[u8]>::to_vec);
            if head.as_deref() != Some(&self.plan.index_head[..]) {
                self.walk_needed = true;
                known = false;
            }
            for (_, held) in &self.plan.index_handles {
                // An unmapped handle reads as the walk kept it: zeros
                if reply.range().unwrap_or(&[0; 12]) != &held[..] {
                    self.walk_needed = true;
                    known = false;
                }
            }
        }
        let plans = self.plan.players.take();
        let mut players = Vec::new();
        for plan in plans.iter().flatten() {
            match take_player(reply, plan, ink_key, slots_read, self.base) {
                Some((player, stale)) => {
                    self.walk_needed |= stale;
                    players.push(player);
                }
                None => {
                    self.walk_needed = true;
                    known = false;
                }
            }
        }
        known = known && plans.is_some();
        self.plan.players = plans;
        known.then_some(players)
    }

    /// A pool's entities in this row, asking a second time for records active
    /// for the first time
    fn take_pool(&mut self, reply: &mut Reply, kind: &PoolKind) -> Result<Option<Vec<Entity>>> {
        let Some(mut pool) = (if kind.eggs {
            self.plan.eggs.take()
        } else {
            self.plan.salmonids.take()
        }) else {
            return Ok(None);
        };
        let row = self.take_pool_from(reply, kind, &mut pool);
        if kind.eggs {
            self.plan.eggs = Some(pool);
        } else {
            self.plan.salmonids = Some(pool);
        }
        row
    }

    fn take_pool_from(
        &mut self,
        reply: &mut Reply,
        kind: &PoolKind,
        pool: &mut Pool,
    ) -> Result<Option<Vec<Entity>>> {
        let mut known = true;
        if reply.range() != Some(&pool.flat[..]) {
            self.walk_needed = true;
            known = false;
        }
        // Who is active now, and whose handle moved
        let mut now_active = vec![false; pool.records.len()];
        for (i, record) in pool.records.iter().enumerate() {
            match record.actor {
                Some(_) => match reply.next_i32() {
                    Some(lifecycle) => now_active[i] = lifecycle == ACTOR_ACTIVE,
                    None => {
                        self.walk_needed = true;
                        known = false;
                    }
                },
                None => {
                    if reply.range().unwrap_or(&[0; 12]) != &record.handle[..] {
                        self.walk_needed = true;
                    }
                }
            }
        }
        let mut entities = Vec::new();
        let mut names = Vec::new();
        for (i, record) in pool.records.iter().enumerate().filter(|(_, r)| r.active) {
            match take_active(reply, kind, i, record) {
                Taken::Gone => now_active[i] = false,
                Taken::Failed => {
                    self.walk_needed = true;
                    known = false;
                    now_active[i] = false;
                }
                Taken::Active(entity, name, points) if now_active[i] => {
                    entities.push(entity);
                    names.push((i, name));
                    self.points.extend(points);
                }
                // Gone between the two reads of its lifecycle
                Taken::Active(..) => {}
            }
        }
        // Records active for the first time: one more request
        let new: Vec<usize> = (0..pool.records.len())
            .filter(|i| now_active[*i] && !pool.records[*i].active)
            .collect();
        if !new.is_empty() {
            let mut ranges = Vec::new();
            for i in &new {
                push_active(&mut ranges, kind, &pool.records[*i]);
            }
            self.ranges = ranges;
            self.read(true)?;
            self.new_actives = true;
            for i in new {
                let mut record = pool.records[i].clone();
                record.activation = record.activation.wrapping_add(1);
                match take_active(&mut self.second, kind, i, &record) {
                    Taken::Gone => now_active[i] = false,
                    Taken::Failed => {
                        self.walk_needed = true;
                        known = false;
                        now_active[i] = false;
                    }
                    Taken::Active(entity, name, points) => {
                        pool.records[i].activation = record.activation;
                        self.walk_soon |=
                            !kind.eggs && (record.health.is_none() || record.salmonid.is_none());
                        entities.push(entity);
                        names.push((i, name));
                        self.points.extend(points);
                    }
                }
            }
            entities.sort_by_key(|e| e.record);
            names.sort_by_key(|n| n.0);
        }
        for (i, name) in names {
            let want = alloc::format!(
                "{}{}",
                kind.prefix,
                (kind.names)()[usize::from(pool.records[i].kind)]
            );
            if self.name_of(name)?.as_deref() != Some(want.as_str()) {
                self.walk_needed = true;
                known = false;
                now_active[i] = false;
            }
        }
        for (record, active) in pool.records.iter_mut().zip(now_active) {
            record.active = active;
        }
        Ok(known.then_some(entities))
    }
}

/// The new walk's pool, with what the last row knew of each record kept
fn carried_over(new: Option<Pool>, old: Option<Pool>) -> Option<Pool> {
    let mut new = new?;
    if let Some(old) = old {
        let known: BTreeMap<u64, (bool, u16)> = old
            .records
            .iter()
            .map(|r| (r.record, (r.active, r.activation)))
            .collect();
        for record in &mut new.records {
            if let Some((active, activation)) = known.get(&record.record) {
                record.active = *active && record.actor.is_some();
                record.activation = *activation;
            }
        }
    }
    Some(new)
}

/// An i32 of the game's that fits a row's i16, else unknown
fn in_i16(value: i32) -> i16 {
    i16::try_from(value)
        .ok()
        .filter(|v| *v != UNKNOWN_I16)
        .unwrap_or(UNKNOWN_I16)
}

/// The player of this frame, and whether its plan is out of date; none when it
/// is no longer the player the walk found
fn take_player(
    reply: &mut Reply,
    plan: &PlayerPlan,
    ink_key: Option<[u8; 4]>,
    slots_read: bool,
    base: u64,
) -> Option<(Player, bool)> {
    let block = reply.range().map(<[u8]>::to_vec);
    let head = reply.range().map(<[u8]>::to_vec);
    let pose = reply.range().map(<[u8]>::to_vec);
    let index = reply.next_i32();
    let core_slot = reply.next_u64().filter(|v| pointer(*v));
    let mut core_reads = None;
    let mut object_slots = [None; CORE_OBJECTS.len()];
    let mut object_reads: [Vec<Option<Vec<u8>>>; CORE_OBJECTS.len()] = Default::default();
    if plan.core.is_some() {
        let ink = reply.range().map(<[u8]>::to_vec);
        let items = reply.next_u64().filter(|v| pointer(*v));
        let velocity = reply.range().map(f32s::<3>);
        let normal = reply.range().map(f32s::<3>);
        let aim = reply.range().map(f32s::<4>);
        let surge = reply.range().map(|b| b[0]);
        let paint = reply.next_i32();
        for slot in &mut object_slots {
            *slot = reply.next_u64().filter(|v| pointer(*v));
        }
        for ((object, reads), out) in plan.objects.iter().zip(OBJECT_READS).zip(&mut object_reads) {
            if object.is_some() {
                *out = reads
                    .iter()
                    .map(|_| reply.range().map(<[u8]>::to_vec))
                    .collect();
            }
        }
        core_reads = Some((ink, items, velocity, normal, aim, surge, paint));
    }
    let slots: Option<[Option<u64>; 3]> = plan
        .items
        .map(|_| core::array::from_fn(|_| reply.next_u64().filter(|v| pointer(*v))));
    let mut weapons: [Option<Option<Vec<u8>>>; 3] = Default::default();
    for (out, record) in weapons.iter_mut().zip(&plan.weapons) {
        if record.is_some() {
            *out = Some(reply.range().map(<[u8]>::to_vec));
        }
    }
    let slot_block = (slots_read && usize::from(plan.slot) < PLAYER_SLOTS)
        .then(|| reply.range().map(<[u8]>::to_vec))
        .flatten();
    let (block, head, pose, index) = (block?, head?, pose?, index?);
    let lifecycle = i32_at(&head, 12);
    if u64_at(&block, 0) != plan.actor
        || i32_at(&block, 8) != plan.generation
        || u64_at(&head, 0) != plan.name
        || (7..=11).contains(&lifecycle)
        || index != i32::from(plan.slot)
    {
        return None;
    }
    let mut stale = core_slot != plan.core_slot;
    let core_ok = !stale && plan.core.is_some();
    if core_ok {
        let items = core_reads.as_ref().and_then(|reads| reads.1);
        stale |= items != plan.items || object_slots != plan.objects;
        if let Some(slots) = slots {
            stale |= slots != plan.weapons;
        }
    }
    let live = core_ok && !stale;
    let id = |kind: usize| -> u16 {
        match weapons[kind].clone().flatten() {
            Some(bytes) if live && i32_at(&bytes, 0) == kind as i32 + 1 => {
                u16::try_from(i32_at(&bytes, 4)).unwrap_or(UNKNOWN_U16)
            }
            _ => UNKNOWN_U16,
        }
    };
    let decoded = |at: usize| -> f32 {
        let (Some((Some(ink), ..)), Some(key), true) = (&core_reads, ink_key, core_ok) else {
            return f32::NAN;
        };
        let word = [
            ink[at] ^ key[0],
            ink[at + 1] ^ key[1],
            ink[at + 2] ^ key[2],
            ink[at + 3] ^ key[3],
        ];
        let value = f32::from_le_bytes(word);
        if value.is_finite() { value } else { f32::NAN }
    };
    // What the core's objects hold, only for the objects the walk found still there
    let read = |object: usize, at: usize| -> Option<&[u8]> {
        if !live {
            return None;
        }
        object_reads[object].get(at)?.as_deref()
    };
    let int = |object: usize, at: usize| read(object, at).map(|b| i32_at(b, 0));
    let splatling = read(5, 0).is_some_and(|b| u64_at(b, 0) == base + SPLATLING_TYPE);
    let in_slot = |at: usize| {
        slot_block
            .as_deref()
            .filter(|_| plan.slot < PLAYER_SLOTS as u8)
            .map_or(UNKNOWN_I16, |b| in_i16(i32_at(b, at)))
    };
    let (velocity, normal, aim, surge, paint) = match &core_reads {
        Some((_, _, velocity, normal, aim, surge, paint)) if core_ok => {
            (*velocity, *normal, *aim, *surge, *paint)
        }
        _ => (None, None, None, None, None),
    };
    let aim = aim.unwrap_or([f32::NAN; 4]);
    let step_paint = read(2, 0);
    let small = |value: Option<i32>| {
        value
            .and_then(|v| u8::try_from(v).ok())
            .filter(|v| *v != UNKNOWN_U8)
            .unwrap_or(UNKNOWN_U8)
    };
    Some((
        Player {
            slot: plan.slot,
            lifecycle: u8::try_from(lifecycle).unwrap_or(UNKNOWN_U8),
            main: id(0),
            sub: id(1),
            special: id(2),
            position: f32s::<3>(&pose),
            basis: f32s::<9>(&pose[12..]),
            ink: decoded(0),
            ink_alt: decoded(8),
            velocity: velocity.unwrap_or([f32::NAN; 3]),
            normal: normal.unwrap_or([f32::NAN; 3]),
            aim: [aim[0], aim[1], aim[2]],
            aim_pitch: aim[3],
            hp: int(1, 0).unwrap_or(UNKNOWN_I32),
            paint: paint.map_or(UNKNOWN_U32, |p| p as u32),
            tick: int(4, 0).map_or(UNKNOWN_U32, |t| t as u32),
            splatling_held: int(5, 2).filter(|_| splatling).unwrap_or(UNKNOWN_I32),
            splatling_firing: int(5, 1).filter(|_| splatling).unwrap_or(UNKNOWN_I32),
            motion: int(0, 0)
                .and_then(|m| u16::try_from(m).ok())
                .unwrap_or(UNKNOWN_U16),
            under_feet: small(step_paint.map(|b| i32_at(b, 0))),
            in_enemy_ink: small(step_paint.map(|b| i32_at(b, 4))),
            surge_charge: surge.unwrap_or(UNKNOWN_U8),
            missile_lock: small(int(3, 0)),
            alive: small(slot_block.as_deref().map(|b| i32_at(b, 0))),
            power_eggs: in_slot(SLOT_POWER_EGGS),
            defeats: in_slot(SLOT_DEFEATS),
            boss_defeats: in_slot(SLOT_BOSS_DEFEATS),
            defeats_by_kind: core::array::from_fn(|kind| in_slot(SLOT_DEFEATS_BY_KIND + 4 * kind)),
            ring: read(6, 0)
                .filter(|b| u64_at(b, 0) == base + ZOMBIE_TYPE)
                .and_then(|_| read(6, 1))
                .map_or(UNKNOWN_U8, |b| b[0]),
        },
        stale,
    ))
}

/// The game's main module, checked to be the build these offsets belong to
fn main_module(memory: &mut GuestMemory) -> Result<Module> {
    let main = memory
        .modules()?
        .into_iter()
        .find(|m| m.name == "main")
        .context("no game is running")?;
    if main.sha256.as_deref() != Some(MAIN_SHA256) {
        bail!(
            "another game or build (main module {}): state not read",
            main.sha256.as_deref().unwrap_or("of unknown hash")
        );
    }
    Ok(main)
}

/// `state.bin` being written, on a thread of its own: its disk may be slow
struct Sink {
    rows: SyncSender<Vec<u8>>,
    writer: JoinHandle<()>,
    dir: PathBuf,
    /// The file's header is on its way
    started: bool,
    /// The last row written, and its stream
    last: Option<(u8, u64)>,
}

impl Sink {
    fn start(dir: &Path) -> Self {
        let (rows, queue) = sync_channel::<Vec<u8>>(QUEUED_ROWS);
        let path = dir.join(STATE_FILE);
        let writer = std::thread::Builder::new()
            .name("game-state-file".into())
            .spawn(move || {
                let mut file: Option<BufWriter<File>> = None;
                let mut failed = false;
                loop {
                    match queue.recv_timeout(FLUSH_EVERY) {
                        Ok(bytes) => {
                            if failed {
                                continue;
                            }
                            // Made with the first row: a session without a
                            // readable game has no such file
                            if file.is_none() {
                                match File::create(&path) {
                                    Ok(new) => file = Some(BufWriter::new(new)),
                                    Err(e) => {
                                        log::warn!("Cannot write {}: {e}", path.display());
                                        failed = true;
                                        continue;
                                    }
                                }
                            }
                            if let Some(Err(e)) = file.as_mut().map(|f| f.write_all(&bytes)) {
                                log::warn!("Cannot write {}: {e}", path.display());
                                failed = true;
                            }
                        }
                        Err(RecvTimeoutError::Timeout) => {
                            if let Some(Err(e)) = file.as_mut().map(Write::flush) {
                                log::warn!("Cannot write {}: {e}", path.display());
                                failed = true;
                            }
                        }
                        Err(RecvTimeoutError::Disconnected) => break,
                    }
                }
                if let Some(mut file) = file
                    && let Err(e) = file.flush()
                {
                    log::warn!("Cannot finish {}: {e}", path.display());
                }
            })
            .expect("a thread for the state file");
        Self {
            rows,
            writer,
            dir: dir.to_path_buf(),
            started: false,
            last: None,
        }
    }
}

/// How it goes, for the page and the log
#[derive(Clone, Debug, Default)]
struct Status {
    /// Connected and reading
    reading: bool,
    /// Why not
    error: Option<String>,
    /// Rows written to the session's file
    rows: u64,
    /// Frames the reader skipped during the session (gaps in `f`)
    skipped: u64,
    /// Rows a slow disk lost
    dropped: u64,
    /// The last row's read, µs
    read_us: u64,
}

/// What the thread and the Studio share
struct Shared {
    socket: PathBuf,
    sink: Mutex<Option<Sink>>,
    /// The session being recorded is paused
    paused: AtomicBool,
    /// When the page last asked, [`mono_ns`]
    watched_ns: AtomicU64,
    latest: Mutex<Option<Arc<Row>>>,
    status: Mutex<Status>,
    stop: AtomicBool,
}

fn lock<T>(mutex: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(|e| e.into_inner())
}

impl Shared {
    fn recording(&self) -> bool {
        !self.paused.load(Ordering::Relaxed) && lock(&self.sink).is_some()
    }

    fn watched(&self) -> bool {
        mono_ns().saturating_sub(self.watched_ns.load(Ordering::Relaxed)) < WATCH_FOR_NS
    }

    /// Give a row to the file, if a session records, and to the page
    fn publish(&self, row: Row, header: impl FnOnce() -> FileHeader) {
        let mut wrote = None;
        let mut dropped = false;
        if !self.paused.load(Ordering::Relaxed)
            && let Some(sink) = lock(&self.sink).as_mut()
        {
            let mut bytes = Vec::with_capacity(512);
            if !sink.started {
                bytes.extend_from_slice(&header().to_bytes());
            }
            row.encode(&mut bytes);
            match sink.rows.try_send(bytes) {
                Ok(()) => {
                    sink.started = true;
                    wrote = Some(match sink.last {
                        Some((stream, f)) if stream == row.stream => row.f.saturating_sub(f + 1),
                        _ => 0,
                    });
                    sink.last = Some((row.stream, row.f));
                }
                Err(TrySendError::Full(_)) => dropped = true,
                Err(TrySendError::Disconnected(_)) => {}
            }
        }
        {
            let mut status = lock(&self.status);
            status.read_us = u64::from(row.read_ns) / 1000;
            if let Some(skipped) = wrote {
                status.rows += 1;
                status.skipped += skipped;
            }
            if dropped {
                status.dropped += 1;
            }
        }
        *lock(&self.latest) = Some(Arc::new(row));
    }
}

/// The reader of a software console's game state; does nothing without a
/// socket
pub struct GameState {
    shared: Option<Arc<Shared>>,
}

impl GameState {
    /// The reader of the memory socket at `socket`, if one is named
    pub fn new(socket: Option<String>) -> Self {
        let shared = socket.map(|socket| {
            let shared = Arc::new(Shared {
                socket: PathBuf::from(socket),
                sink: Mutex::new(None),
                paused: AtomicBool::new(false),
                watched_ns: AtomicU64::new(0),
                latest: Mutex::new(None),
                status: Mutex::new(Status::default()),
                stop: AtomicBool::new(false),
            });
            let reading = Arc::clone(&shared);
            std::thread::Builder::new()
                .name("game-state".into())
                .spawn(move || read_while_wanted(&reading))
                .expect("a thread for the game state");
            shared
        });
        Self { shared }
    }

    /// A session starts recording in `dir`
    pub fn start(&self, dir: &Path) {
        if let Some(shared) = &self.shared {
            shared.paused.store(false, Ordering::Relaxed);
            let old = lock(&shared.sink).replace(Sink::start(dir));
            if let Some(old) = old {
                finish(old);
            }
            let mut status = lock(&shared.status);
            status.rows = 0;
            status.skipped = 0;
            status.dropped = 0;
        }
    }

    /// The session paused: no rows until it resumes, the gap in `f` showing it
    pub fn pause(&self) {
        if let Some(shared) = &self.shared {
            shared.paused.store(true, Ordering::Relaxed);
        }
    }

    /// The session resumed
    pub fn resume(&self) {
        if let Some(shared) = &self.shared {
            // The pause is no frame the reader skipped
            if let Some(sink) = lock(&shared.sink).as_mut() {
                sink.last = None;
            }
            shared.paused.store(false, Ordering::Relaxed);
        }
    }

    /// The session stopped: the file finished before this returns
    pub fn stop(&self) {
        if let Some(shared) = &self.shared {
            let sink = lock(&shared.sink).take();
            if let Some(sink) = sink {
                let dir = sink.dir.clone();
                finish(sink);
                let status = lock(&shared.status);
                log::info!(
                    "Game state of {}: {} rows, {} frames skipped, {} lost to the disk",
                    dir.display(),
                    status.rows,
                    status.skipped,
                    status.dropped
                );
            }
        }
    }

    /// The lab ends
    pub fn end(&self) {
        self.stop();
        if let Some(shared) = &self.shared {
            shared.stop.store(true, Ordering::Relaxed);
        }
    }

    /// Whether a memory socket is named
    pub fn configured(&self) -> bool {
        self.shared.is_some()
    }

    /// The status's part
    pub fn status(&self) -> Option<Value> {
        let shared = self.shared.as_ref()?;
        let status = lock(&shared.status).clone();
        Some(json!({
            "reading": status.reading,
            "error": status.error,
            "rows": status.rows,
            "skipped": status.skipped,
            "dropped": status.dropped,
        }))
    }

    /// The page's map asks: the latest row as the map draws it, kept going for
    /// [`WATCH_FOR_NS`]; none without a socket
    pub fn watch(&self) -> Option<Value> {
        let shared = self.shared.as_ref()?;
        shared.watched_ns.store(mono_ns(), Ordering::Relaxed);
        let status = lock(&shared.status).clone();
        let latest = lock(&shared.latest).clone();
        let mut view = latest.map_or(json!({"row": null}), |row| map_view(&row));
        view["reading"] = json!(status.reading);
        view["error"] = json!(status.error);
        view["read_us"] = json!(status.read_us);
        Some(view)
    }
}

/// Close a sink: the thread writes what is queued and ends
fn finish(sink: Sink) {
    drop(sink.rows);
    if sink.writer.join().is_err() {
        log::warn!("The state file's writer panicked");
    }
}

/// A finite float as JSON; NaN has no JSON
fn number(value: f32) -> Value {
    if value.is_finite() {
        json!(value)
    } else {
        Value::Null
    }
}

/// A row as the Studio's map draws it, top down on the world's x and z
pub fn map_view(row: &Row) -> Value {
    let entities = |list: &Option<Vec<Entity>>, names: &[&str]| -> Value {
        list.as_ref().map_or(Value::Null, |list| {
            list.iter()
                .map(|e| {
                    json!({
                        "x": number(e.position[0]),
                        "y": number(e.position[1]),
                        "z": number(e.position[2]),
                        "kind": names.get(usize::from(e.kind)).copied().unwrap_or("?"),
                        "state": (e.state != UNKNOWN_U8).then_some(e.state),
                        "behaviour": salmonid_state_name(e.kind, e.behaviour_state),
                        "ax": number(e.aim[0]),
                        "az": number(e.aim[2]),
                    })
                })
                .collect()
        })
    };
    let attacks: Value = row.attacks.as_ref().map_or(Value::Null, |list| {
        list.iter()
            .map(|a| {
                json!({
                    "kind": a.kind,
                    "index": a.index,
                    "state": attack_state_names(a.kind).get(usize::from(a.state)).copied(),
                    "x": number(a.position[0]),
                    "y": number(a.position[1]),
                    "z": number(a.position[2]),
                    "ax": number(a.a[0]),
                    "az": number(a.a[2]),
                    "bx": number(a.b[0]),
                    "bz": number(a.b[2]),
                    "r": number(a.r),
                })
            })
            .collect()
    });
    let players: Value = row.players.as_ref().map_or(Value::Null, |list| {
        list.iter()
            .map(|p| {
                // Its basis's third column follows where it moves: in the played
                // job its mean cosine with the movement was 0.67 and the other
                // axes' about 0
                let facing = [p.basis[2], p.basis[8]];
                json!({
                    "slot": p.slot,
                    "x": number(p.position[0]),
                    "y": number(p.position[1]),
                    "z": number(p.position[2]),
                    "fx": number(facing[0]),
                    "fz": number(facing[1]),
                    "hp": (p.hp != UNKNOWN_I32).then_some(p.hp),
                    "motion": motion_name(p.motion),
                })
            })
            .collect()
    });
    let camera = (row.flags & FLAG_CAMERA != 0).then(|| {
        json!({
            "x": number(row.camera.position[0]),
            "z": number(row.camera.position[2]),
        })
    });
    json!({
        "row": row.f,
        "in_job": row.flags & FLAG_IN_JOB != 0,
        "stage": stages().get(usize::from(row.stage)),
        "tide": (row.tide != UNKNOWN_U8).then_some(row.tide),
        "baskets": basket_at(row.stage, row.tide)
            .or_else(|| baskets(row.stage).map(|both| both[0]))
            .map(|at| [[at[0], at[2]]]),
        "wave": (row.wave != UNKNOWN_I16).then_some(row.wave),
        "timer_frames": (row.timer_frames != UNKNOWN_I32).then_some(row.timer_frames),
        "quota": (row.quota != UNKNOWN_I16).then_some(row.quota),
        "banked": (row.egg_counts[0].banked_wave != UNKNOWN_I16)
            .then_some(row.egg_counts[0].banked_wave),
        "error_id": (row.error_id != UNKNOWN_U32).then_some(row.error_id),
        "players": players,
        "salmonids": entities(&row.salmonids, salmonid_kinds()),
        "eggs": entities(&row.eggs, egg_kinds()),
        "attacks": attacks,
        "camera": camera,
    })
}

/// The thread: connected and reading while something wants the rows
fn read_while_wanted(shared: &Shared) {
    let mut stream: u8 = 0;
    let mut last_try: Option<Instant> = None;
    loop {
        if shared.stop.load(Ordering::Relaxed) {
            return;
        }
        if !(shared.recording() || shared.watched())
            || last_try.is_some_and(|at| at.elapsed() < RECONNECT_AFTER)
        {
            std::thread::sleep(Duration::from_millis(20));
            continue;
        }
        last_try = Some(Instant::now());
        let error = match Reader::connect(&shared.socket, stream) {
            Ok(mut reader) => {
                lock(&shared.status).reading = true;
                lock(&shared.status).error = None;
                let error = read_rows(&mut reader, shared).err();
                lock(&shared.status).reading = false;
                stream = stream.wrapping_add(1);
                error
            }
            Err(e) => Some(e),
        };
        if let Some(error) = error {
            let text = format!("{error:#}");
            let mut status = lock(&shared.status);
            if status.error.as_deref() != Some(text.as_str()) {
                log::info!("Game state: {text}");
                status.error = Some(text);
            }
        }
    }
}

/// Read rows until nothing wants them or the socket fails
fn read_rows(reader: &mut Reader, shared: &Shared) -> Result<()> {
    while !shared.stop.load(Ordering::Relaxed) {
        let recording = shared.recording();
        if !recording && !shared.watched() {
            return Ok(());
        }
        let gap = if recording { 0 } else { WATCH_GAP_NS };
        if let Some(at) = reader.next_read_ns(gap) {
            let now = mono_ns();
            if at > now {
                std::thread::sleep(Duration::from_nanos(at - now));
            }
        }
        match reader.read_row()? {
            Some(row) => shared.publish(row, || reader.file_header()),
            None => reader.wait_for_present()?,
        }
    }
    Ok(())
}

/// `grizzco-lab game-state --serve`, for a program that wants the game's state
/// at moments of its own, such as AgentZero's RL loop (`agentzero.rl`): the
/// reader here stays the one truth of the game's chains. A [`FileHeader`] on
/// stdout, then for each line on stdin the newest row as [`Row::encode`] writes
/// it, or the two bytes of a row of size 0 when no present came since the last
/// one. It ends when stdin closes or the emulator goes.
pub fn serve_rows(socket: &Path) -> Result<()> {
    let mut reader = Reader::connect(socket, 0)?;
    let mut out = std::io::stdout().lock();
    out.write_all(&reader.file_header().to_bytes())?;
    out.flush()?;
    let mut buffer = Vec::new();
    for line in std::io::stdin().lock().lines() {
        line?;
        buffer.clear();
        match reader.read_row()? {
            Some(row) => row.encode(&mut buffer),
            None => buffer.extend_from_slice(&[0, 0]),
        }
        out.write_all(&buffer)?;
        out.flush()?;
    }
    Ok(())
}

/// What a measuring run found: `grizzco-lab game-state`
pub fn measure(socket: &Path, seconds: u64, out: Option<&Path>, gap_ms: u64) -> Result<()> {
    let mut reader = Reader::connect(socket, 0)?;
    let mut file = match out {
        Some(path) => {
            let mut file = BufWriter::new(
                File::create(path).with_context(|| format!("cannot write {}", path.display()))?,
            );
            file.write_all(&reader.file_header().to_bytes())?;
            Some(file)
        }
        None => None,
    };
    let started = Instant::now();
    let cpu_started = thread_cpu_ns();
    let (mut rows, mut bytes, mut gaps) = (0u64, 0u64, 0u64);
    let (mut read_ns, mut lag_ns, mut present_ns, mut sizes) =
        (Vec::new(), Vec::new(), Vec::new(), Vec::new());
    let mut first: Option<(u64, u64)> = None;
    let mut last: Option<(u64, u64)> = None;
    let mut buffer = Vec::new();
    let mut in_job_rows = 0u64;
    let (mut busy_rows, mut busy_bytes, mut most_attacks) = (0u64, 0u64, 0usize);
    let mut attack_rows: BTreeMap<u8, u64> = BTreeMap::new();
    let mut busy_read_ns = Vec::new();
    let mut quiet_read_ns = Vec::new();
    let mut timer_steps: BTreeMap<i64, u64> = BTreeMap::new();
    let mut last_timer: Option<(u64, i32)> = None;
    while started.elapsed() < Duration::from_secs(seconds) {
        if let Some(at) = reader.next_read_ns(gap_ms * 1_000_000) {
            let now = mono_ns();
            if at > now {
                std::thread::sleep(Duration::from_nanos(at - now));
            }
        }
        let Some(row) = reader.read_row()? else {
            reader.wait_for_present()?;
            continue;
        };
        rows += 1;
        first.get_or_insert((row.f, row.t_ns));
        if let Some((f, t_ns)) = last {
            gaps += row.f - f - 1;
            if row.f == f + 1 {
                present_ns.push(row.t_ns - t_ns);
            }
        }
        last = Some((row.f, row.t_ns));
        read_ns.push(u64::from(row.read_ns));
        lag_ns.push(row.read_start_ns.saturating_sub(row.t_ns));
        if row.flags & FLAG_IN_JOB != 0 {
            in_job_rows += 1;
            if let Some((f, timer)) = last_timer
                && row.f == f + 1
            {
                *timer_steps
                    .entry(i64::from(row.timer_frames) - i64::from(timer))
                    .or_default() += 1;
            }
            last_timer = Some((row.f, row.timer_frames));
        }
        buffer.clear();
        row.encode(&mut buffer);
        bytes += buffer.len() as u64;
        sizes.push(buffer.len() as u64);
        // Busy: any attack out, or more than the three Salmonids a job starts with
        let attacks = row.attacks.as_deref().unwrap_or_default();
        most_attacks = most_attacks.max(attacks.len());
        let mut kinds: Vec<u8> = attacks.iter().map(|a| a.kind).collect();
        kinds.dedup();
        for kind in kinds {
            *attack_rows.entry(kind).or_default() += 1;
        }
        if attacks.is_empty() {
            quiet_read_ns.push(u64::from(row.read_ns));
        } else {
            busy_rows += 1;
            busy_bytes += buffer.len() as u64;
            busy_read_ns.push(u64::from(row.read_ns));
        }
        if let Some(file) = file.as_mut() {
            file.write_all(&buffer)?;
        }
    }
    if let Some(file) = file.as_mut() {
        file.flush()?;
    }
    let cpu_ns = thread_cpu_ns() - cpu_started;
    let wall = started.elapsed().as_secs_f64();
    read_ns.sort_unstable();
    lag_ns.sort_unstable();
    present_ns.sort_unstable();
    sizes.sort_unstable();
    let centile = |values: &[u64], p: f64| -> f64 {
        values
            .get(((values.len().saturating_sub(1)) as f64 * p) as usize)
            .copied()
            .unwrap_or(0) as f64
            / 1e6
    };
    let fps = match (first, last) {
        (Some((f0, t0)), Some((f1, t1))) if t1 > t0 => (f1 - f0) as f64 * 1e9 / (t1 - t0) as f64,
        _ => 0.0,
    };
    println!(
        "{rows} rows in {wall:.1} s, {in_job_rows} in a job; {gaps} frames skipped; \
         presents {fps:.2}/s"
    );
    println!(
        "read: median {:.3} ms, p99 {:.3} ms, max {:.3} ms; start after the present: median \
         {:.3} ms, p99 {:.3} ms",
        centile(&read_ns, 0.5),
        centile(&read_ns, 0.99),
        centile(&read_ns, 1.0),
        centile(&lag_ns, 0.5),
        centile(&lag_ns, 0.99)
    );
    println!(
        "present to present: median {:.3} ms, p99 {:.3} ms, max {:.3} ms",
        centile(&present_ns, 0.5),
        centile(&present_ns, 0.99),
        centile(&present_ns, 1.0)
    );
    println!(
        "reader's thread: {:.1} % of a CPU; {:.2} requests, {:.0} ranges, {:.0} bytes of memory \
         a row; {} walks",
        cpu_ns as f64 / 1e9 / wall * 100.0,
        reader.cost.requests as f64 / rows.max(1) as f64,
        reader.cost.ranges as f64 / rows.max(1) as f64,
        reader.cost.bytes as f64 / rows.max(1) as f64,
        reader.cost.walks
    );
    println!(
        "a row: median {:.0} bytes, max {:.0}; file {:.1} KB/s",
        centile(&sizes, 0.5) * 1e6,
        centile(&sizes, 1.0) * 1e6,
        bytes as f64 / wall / 1000.0
    );
    println!("timer step per frame in a job (step: frames): {timer_steps:?}");
    busy_read_ns.sort_unstable();
    quiet_read_ns.sort_unstable();
    println!(
        "rows with attacks: {busy_rows}, {:.0} bytes a row, {:.1} KB/s at 60 a second, read median \
         {:.3} ms, p99 {:.3} ms; without: read median {:.3} ms, p99 {:.3} ms",
        busy_bytes as f64 / busy_rows.max(1) as f64,
        busy_bytes as f64 / busy_rows.max(1) as f64 * 60.0 / 1000.0,
        centile(&busy_read_ns, 0.5),
        centile(&busy_read_ns, 0.99),
        centile(&quiet_read_ns, 0.5),
        centile(&quiet_read_ns, 0.99),
    );
    println!("most attacks in a row: {most_attacks}; rows by kind (kind: rows): {attack_rows:?}");
    Ok(())
}

/// CPU time of this thread, ns
fn thread_cpu_ns() -> u64 {
    let mut now = libc::timespec {
        tv_sec: 0,
        tv_nsec: 0,
    };
    // SAFETY: clock_gettime fills the timespec it is given
    unsafe { libc::clock_gettime(libc::CLOCK_THREAD_CPUTIME_ID, &mut now) };
    now.tv_sec as u64 * 1_000_000_000 + now.tv_nsec as u64
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::studio::guest_memory::stand_in::{self, Guest};
    use gameplay_data::state::{
        ATTACK_BOMB_BLAST, ATTACK_GOLDEN_SHOT, ATTACK_MISSILE_BLAST, ATTACK_RAIN_BOMB_BLAST,
        egg_states, parse_rows,
    };

    const EGG_COMPONENTS: u64 = ACTOR_COMPONENT_COUNT + 8;

    const BASE: u64 = 0x8506000;

    /// A software console's game in a stand-in's memory: one solo job, its
    /// pools with two kinds of Salmonids and one kind of egg
    struct Game {
        guest: Arc<Guest>,
        path: PathBuf,
    }

    /// Where each thing of the stand-in's game lives
    mod at {
        pub const JOB: u64 = 0x10_0000;
        pub const PLAYERS: u64 = 0x11_0000;
        pub const ERROR: u64 = 0x12_0000;
        pub const INDEX: u64 = 0x13_0000;
        pub const INDEX_ARRAY: u64 = 0x13_8000;
        pub const INDEX_RECORD: u64 = 0x13_9000;
        pub const CAMERA_OWNER: u64 = 0x14_0000;
        pub const CAMERA: u64 = 0x15_0000;
        pub const KEY: u64 = 0x16_0000;
        pub const ENEMIES: u64 = 0x17_0000;
        pub const ENEMY_LIST: u64 = 0x17_8000;
        pub const EGGS: u64 = 0x18_0000;
        pub const EGG_LIST: u64 = 0x18_8000;
        pub const PLAYER_CONTROL: u64 = 0x20_0000;
        pub const PLAYER_ACTOR: u64 = 0x21_0000;
        pub const CORE: u64 = 0x22_0000;
        pub const ITEMS: u64 = 0x24_0000;
        pub const WEAPONS: u64 = 0x25_0000;
        pub const NAMES: u64 = 0x26_0000;
        pub const MOTION: u64 = 0x27_0000;
        pub const DAMAGE: u64 = 0x27_1000;
        pub const STEP_PAINT: u64 = 0x27_2000;
        pub const MISSILE: u64 = 0x27_3000;
        pub const ACTION: u64 = 0x27_4000;
        pub const NET: u64 = 0x27_8000;
        pub const SCENES: u64 = 0x28_0000;
        pub const SCENE_NAME: u64 = 0x28_1000;
        pub const SPAWNER: u64 = 0x29_0000;
        pub const SPAWNER_NODES: u64 = 0x2a_0000;
        pub const SPAWNER_ENTRIES: u64 = 0x2c_0000;
        pub const POOL_NAMES: u64 = 0x2e_0000;
        /// Salmonids and eggs, a block per record
        pub const RECORDS: u64 = 0x100_0000;
        pub const STEP: u64 = 0x1_0000;
        pub const KEY_VALUE: [u8; 4] = [0xB8, 0x54, 0xCE, 0x47];
    }

    fn le64(value: u64) -> [u8; 8] {
        value.to_le_bytes()
    }

    fn put_u64(region: &mut [u8], at: u64, value: u64) {
        region[at as usize..at as usize + 8].copy_from_slice(&value.to_le_bytes());
    }

    fn put_i32(region: &mut [u8], at: u64, value: i32) {
        region[at as usize..at as usize + 4].copy_from_slice(&value.to_le_bytes());
    }

    fn put_f32s(region: &mut [u8], at: u64, values: &[f32]) {
        for (i, value) in values.iter().enumerate() {
            region[at as usize + i * 4..at as usize + i * 4 + 4]
                .copy_from_slice(&value.to_le_bytes());
        }
    }

    impl Game {
        /// A pool record's places: record, control block, actor, components,
        /// component, behaviour, holder
        fn record_block(serial: u64) -> [u64; 7] {
            let block = at::RECORDS + serial * at::STEP;
            [
                block,
                block + 0x1000,
                block + 0x2000,
                block + 0x4000,
                block + 0x5000,
                block + 0x6000,
                block + 0x8000,
            ]
        }

        /// Put a pool's record and its actor, inactive
        fn put_record(&self, serial: u64, handle_at: u64, name: u64, generation: i32) {
            let [
                record,
                control,
                actor,
                components,
                component,
                behaviour,
                holder,
            ] = Self::record_block(serial);
            let mut bytes = vec![0; 0x80];
            put_u64(&mut bytes, handle_at + 8, control);
            put_i32(&mut bytes, handle_at + 0x10, generation);
            self.guest.put(record, &bytes);
            let mut bytes = vec![0; 0x100];
            put_u64(&mut bytes, 0x80, actor);
            put_i32(&mut bytes, 0x88, generation);
            self.guest.put(control, &bytes);
            let mut bytes = vec![0; 0x810];
            put_u64(&mut bytes, ACTOR_NAME, name);
            put_i32(&mut bytes, ACTOR_LIFECYCLE, 3);
            put_i32(&mut bytes, ACTOR_COMPONENT_COUNT, 0x20);
            put_u64(&mut bytes, EGG_COMPONENTS, components);
            put_f32s(&mut bytes, ACTOR_POSITION, &[serial as f32, 1.0, 2.0]);
            self.guest.put(actor, &bytes);
            let mut bytes = vec![0; 0x100];
            put_u64(&mut bytes, EGG_COMPONENT, component);
            self.guest.put(components, &bytes);
            let mut bytes = vec![0; 0x40];
            put_u64(&mut bytes, COMPONENT_BEHAVIOUR, behaviour);
            self.guest.put(component, &bytes);
            let mut bytes = vec![0; 0x1000];
            put_u64(&mut bytes, 0, BASE + BEHAVIOUR_TYPE);
            put_u64(&mut bytes, BEHAVIOUR_ACTOR, actor);
            put_u64(&mut bytes, BEHAVIOUR_STATES, holder);
            put_u64(&mut bytes, BEHAVIOUR_HOLDER, holder);
            // Its damage receivers, as a Salmonid's: in the block's room
            let damage = holder + 0x100;
            put_u64(&mut bytes, BEHAVIOUR_DAMAGE, damage);
            self.guest.put(behaviour, &bytes);
            let (array, receiver, health) = (holder + 0x200, holder + 0x300, holder + 0x400);
            let mut bytes = vec![0; 0x60];
            put_i32(&mut bytes, DAMAGE_RECEIVERS, 1);
            put_u64(&mut bytes, DAMAGE_RECEIVERS + 8, array);
            self.guest.put(damage, &bytes);
            self.guest.put(array, &le64(receiver));
            let mut bytes = vec![0; 0x80];
            put_u64(&mut bytes, RECEIVER_HEALTH, health);
            self.guest.put(receiver, &bytes);
            let mut bytes = vec![0; 0x80];
            put_i32(&mut bytes, HEALTH_MAX, 1000);
            put_u64(&mut bytes, HEALTH_BEHAVIOUR, behaviour);
            put_i32(&mut bytes, HEALTH_NOW, 700 + serial as i32);
            self.guest.put(health, &bytes);
            let mut bytes = vec![0; 0x60];
            put_i32(&mut bytes, STATES_NOW, 1);
            put_i32(&mut bytes, STATES_NOW + 8, 0);
            self.guest.put(holder, &bytes);
        }

        /// The spawner's tree with these attack pools, `(kind, first serial, entries)`,
        /// each pool's actors on blocks of their own and inactive; a chain down the
        /// right branches, as far as the walk cares
        fn put_attack_pools(&self, pools: &[(u8, u64, u64)]) {
            let mut head = vec![0; 0x60];
            if !pools.is_empty() {
                put_u64(&mut head, SPAWNER_TREE, at::SPAWNER_NODES);
            }
            self.guest.put(at::SPAWNER, &head);
            for (at_pool, (kind, first, entries)) in pools.iter().enumerate() {
                let node = at::SPAWNER_NODES + at_pool as u64 * 0x100;
                let name = attack_kinds()[usize::from(*kind)];
                let name_at = at::POOL_NAMES + at_pool as u64 * 0x100;
                let mut text = vec![0; 96];
                text[..name.len()].copy_from_slice(name.as_bytes());
                self.guest.put(name_at, &text);
                let list = at::SPAWNER_ENTRIES + at_pool as u64 * 0x1000;
                let mut bytes = vec![0; 0x60];
                if at_pool + 1 < pools.len() {
                    put_u64(&mut bytes, NODE_RIGHT as u64, node + 0x100);
                }
                put_u64(&mut bytes, NODE_NAME as u64, name_at);
                put_u64(&mut bytes, NODE_ANCHOR + 8, list);
                put_i32(&mut bytes, NODE_COUNT, *entries as i32);
                self.guest.put(node, &bytes);
                let mut array = vec![0; (*entries * ENTRY_BYTES) as usize];
                for entry in 0..*entries {
                    let serial = first + entry;
                    self.put_record(serial, 0x18, name_at, 3000 + serial as i32);
                    let here = entry * ENTRY_BYTES;
                    let next = if entry + 1 < *entries {
                        list + here + ENTRY_BYTES
                    } else {
                        node + NODE_ANCHOR
                    };
                    put_u64(&mut array, here + ENTRY_NEXT as u64, next);
                    let control = Self::record_block(serial)[1];
                    put_u64(&mut array, here + ENTRY_CONTROL as u64, control);
                    put_i32(
                        &mut array,
                        here + ENTRY_GENERATION as u64,
                        3000 + serial as i32,
                    );
                }
                self.guest.put(list, &array);
            }
        }

        /// Put a field of a record's behaviour
        fn behaviour_field(&self, serial: u64, at: u64, bytes: &[u8]) {
            self.guest.poke(Self::record_block(serial)[5] + at, bytes);
        }

        fn behaviour_floats(&self, serial: u64, at: u64, values: &[f32]) {
            for (i, value) in values.iter().enumerate() {
                self.behaviour_field(serial, at + i as u64 * 4, &value.to_le_bytes());
            }
        }

        /// Set a pool actor's lifecycle
        fn set_lifecycle(&self, serial: u64, lifecycle: i32) {
            let actor = Self::record_block(serial)[2];
            self.guest
                .poke(actor + ACTOR_LIFECYCLE, &lifecycle.to_le_bytes());
        }

        /// A game in the middle of a solo job; none without the game's tables, a local file
        /// (`gameplay_data::tables`) the reader finds its actors' names in, so a test of it
        /// passes where they are not
        fn in_job(name: &str) -> Option<Self> {
            gameplay_data::tables::get().ok()?;
            let path = stand_in::socket_path(name);
            let guest = stand_in::listen(&path);
            *guest.main.lock().unwrap() = (MAIN_SHA256.into(), BASE);
            let game = Self { guest, path };
            let guest = &game.guest;
            // Roots
            for (rva, value) in ROOTS.iter().zip([
                at::JOB,
                at::PLAYERS,
                at::ERROR,
                at::INDEX,
                at::CAMERA_OWNER,
                at::ENEMIES,
                at::EGGS,
                at::KEY,
                at::SCENES,
                at::SPAWNER,
            ]) {
                guest.put(BASE + rva, &le64(value));
            }
            let mut scenes = vec![0; 0x200];
            put_u64(&mut scenes, SCENE_NOW_AT, at::SCENE_NAME);
            guest.put(at::SCENES, &scenes);
            let mut scene = vec![0; 64];
            scene[..17].copy_from_slice(b"Scene/Cop_Shakeup");
            guest.put(at::SCENE_NAME, &scene);
            let mut bytes = vec![0; 0x100];
            put_i32(&mut bytes, JOB_WAVE, 1);
            put_i32(&mut bytes, JOB_TIMER, 5861);
            guest.put(at::JOB, &bytes);
            let mut bytes = vec![0; 0x1000];
            put_i32(&mut bytes, PLAYERS_QUOTA, 3);
            put_i32(&mut bytes, PLAYERS_EGGS, 1);
            put_i32(&mut bytes, PLAYERS_EGGS + 4, 9);
            put_i32(&mut bytes, PLAYERS_EGGS + 8, 18);
            put_i32(&mut bytes, SLOT_BLOCK, 1);
            put_i32(&mut bytes, SLOT_BLOCK + SLOT_POWER_EGGS as u64, 42);
            put_i32(&mut bytes, SLOT_BLOCK + SLOT_DEFEATS as u64, 7);
            put_i32(&mut bytes, SLOT_BLOCK + SLOT_DEFEATS_BY_KIND as u64 + 4, 5);
            put_i32(&mut bytes, SLOT_BLOCK + SLOT_BOSS_DEFEATS as u64, 2);
            guest.put(at::PLAYERS, &bytes);
            let mut bytes = vec![0; 0x100];
            put_i32(&mut bytes, ERROR_ID, 0);
            guest.put(at::ERROR, &bytes);
            guest.put(at::KEY, &at::KEY_VALUE);
            // The index: slot 0 the player, slot 1 empty
            let mut bytes = vec![0; 0x100];
            put_i32(&mut bytes, INDEX_HEAD, 2);
            put_i32(&mut bytes, INDEX_HEAD + 4, 10);
            put_u64(&mut bytes, INDEX_HEAD + 8, at::INDEX_ARRAY);
            guest.put(at::INDEX, &bytes);
            let mut bytes = vec![0; 16];
            put_u64(&mut bytes, 0, at::INDEX_RECORD);
            put_u64(&mut bytes, 8, at::INDEX_RECORD + 0x100);
            guest.put(at::INDEX_ARRAY, &bytes);
            let mut bytes = vec![0; 0x200];
            put_u64(&mut bytes, INDEX_HANDLE + 8, at::PLAYER_CONTROL);
            put_i32(&mut bytes, INDEX_HANDLE + 0x10, 1240);
            put_i32(&mut bytes, 0x100 + INDEX_HANDLE + 0x10, -1);
            guest.put(at::INDEX_RECORD, &bytes);
            let mut bytes = vec![0; 0x100];
            put_u64(&mut bytes, 0x80, at::PLAYER_ACTOR);
            put_i32(&mut bytes, 0x88, 1240);
            guest.put(at::PLAYER_CONTROL, &bytes);
            // Names
            let name = |serial: u64, text: &str| {
                let mut bytes = vec![0; 96];
                bytes[..text.len()].copy_from_slice(text.as_bytes());
                guest.put(at::NAMES + serial * 0x100, &bytes);
                at::NAMES + serial * 0x100
            };
            let player_name = name(0, "SplPlayer");
            let chum = name(1, "CoopEnemySakelienStandard");
            let flyfish = name(2, "CoopEnemySakelienCupTwins");
            let egg = name(3, "CoopItemGoldenIkura");
            // The player
            let mut bytes = vec![0; 0x810];
            put_u64(&mut bytes, ACTOR_NAME, player_name);
            put_i32(&mut bytes, ACTOR_LIFECYCLE, 4);
            put_f32s(&mut bytes, ACTOR_POSITION, &[47.5, 14.0, 45.0]);
            put_f32s(
                &mut bytes,
                ACTOR_POSITION + 12,
                &[0.5, 0.0, 0.75, 0.0, 1.0, 0.0, -0.75, 0.0, 0.5],
            );
            put_u64(&mut bytes, ACTOR_CORE, at::CORE);
            put_i32(&mut bytes, ACTOR_INDEX, 0);
            guest.put(at::PLAYER_ACTOR, &bytes);
            let mut bytes = vec![0; 0x12000];
            put_u64(&mut bytes, CORE_ACTOR, at::PLAYER_ACTOR);
            put_f32s(&mut bytes, CORE_VELOCITY, &[0.25, 0.0, -0.5]);
            put_f32s(&mut bytes, CORE_NORMAL, &[0.0, 1.0, 0.0]);
            put_f32s(&mut bytes, CORE_AIM, &[1.0, 0.0, 0.0, 0.25]);
            bytes[CORE_SURGE as usize] = 1;
            put_i32(&mut bytes, CORE_PAINT, 2112);
            put_u64(&mut bytes, CORE_MOTION, at::MOTION);
            put_u64(&mut bytes, CORE_DAMAGE, at::DAMAGE);
            put_u64(&mut bytes, CORE_STEP_PAINT, at::STEP_PAINT);
            put_u64(&mut bytes, CORE_MISSILE, at::MISSILE);
            put_u64(&mut bytes, CORE_NET, at::NET);
            put_u64(&mut bytes, CORE_ACTION, at::ACTION);
            let mut object = vec![0; 0x100];
            put_i32(&mut object, MOTION_NOW, 0x94);
            guest.put(at::MOTION, &object);
            let mut object = vec![0; 0x100];
            put_i32(&mut object, DAMAGE_HP, 600);
            guest.put(at::DAMAGE, &object);
            let mut object = vec![0; 0x100];
            put_i32(&mut object, STEP_PAINT_NOW, 2);
            put_i32(&mut object, STEP_PAINT_NOW + 4, 1);
            guest.put(at::STEP_PAINT, &object);
            let mut object = vec![0; 0x100];
            put_i32(&mut object, MISSILE_LOCK, 2);
            guest.put(at::MISSILE, &object);
            let mut object = vec![0; 0x3000];
            put_i32(&mut object, NET_TICK, 9000);
            guest.put(at::NET, &object);
            let mut object = vec![0; 0x100];
            put_u64(&mut object, 0, BASE + SPLATLING_TYPE);
            put_i32(&mut object, ACTION_FIRING, 3);
            put_i32(&mut object, ACTION_HELD, 87);
            guest.put(at::ACTION, &object);
            let encoded = |value: f32| {
                let mut word = value.to_le_bytes();
                for (byte, key) in word.iter_mut().zip(at::KEY_VALUE) {
                    *byte ^= key;
                }
                word
            };
            bytes[CORE_INK as usize..CORE_INK as usize + 4].copy_from_slice(&encoded(0.875));
            bytes[CORE_INK as usize + 8..CORE_INK as usize + 12].copy_from_slice(&encoded(1.0));
            put_u64(&mut bytes, CORE_ITEMS, at::ITEMS);
            guest.put(at::CORE, &bytes);
            let mut bytes = vec![0; 0x200];
            for (kind, id) in [(0u64, 27020), (1, 20000), (2, 20006)] {
                let record = at::WEAPONS + kind * 0x100;
                put_u64(&mut bytes, ITEMS_MAIN + kind * ITEMS_STEP, record);
                let mut item = vec![0; 0x40];
                put_i32(&mut item, ITEM_KIND, kind as i32 + 1);
                put_i32(&mut item, ITEM_KIND + 4, id);
                guest.put(record, &item);
            }
            guest.put(at::ITEMS, &bytes);
            // The camera
            let mut bytes = vec![0; 0x200];
            put_u64(&mut bytes, 0, BASE + CAMERA_OWNER_TYPE);
            put_u64(&mut bytes, CAMERA_SLOT, at::CAMERA);
            guest.put(at::CAMERA_OWNER, &bytes);
            let mut bytes = vec![0; 0x350];
            put_u64(&mut bytes, 0, BASE + CAMERA_TYPE);
            put_u64(&mut bytes, CAMERA_VIEW_TYPE_AT, BASE + CAMERA_VIEW_TYPE);
            put_u64(
                &mut bytes,
                CAMERA_PROJECTION_TYPE_AT,
                BASE + CAMERA_PROJECTION_TYPE,
            );
            bytes[CAMERA_READY as usize] = 1;
            put_f32s(&mut bytes, CAMERA_POSITION, &[51.6, 17.1, 49.7]);
            put_f32s(
                &mut bytes,
                CAMERA_VIEW,
                &[
                    1.0, 0.0, 0.0, -51.6, 0.0, 1.0, 0.0, -17.1, 0.0, 0.0, 1.0, -49.7,
                ],
            );
            put_f32s(&mut bytes, CAMERA_NEAR, &[0.2, 2000.0]);
            put_f32s(&mut bytes, CAMERA_TAN, &[0.5206, 1.7778, 0.0, 0.0]);
            guest.put(at::CAMERA, &bytes);
            // The pools: kind 0 two records, kind 5 one, a record whose handle
            // holds nothing yet; eggs: one
            let mut bytes = vec![0; 0x420];
            let lists = [
                (0usize, 0x17_6000u64, vec![0u64, 1]),
                (5, 0x17_6100, vec![2, 3]),
            ];
            let mut flat = Vec::new();
            for (kind, list, serials) in &lists {
                put_i32(&mut bytes, 8 + *kind as u64 * 32, serials.len() as i32);
                put_i32(&mut bytes, 12 + *kind as u64 * 32, serials.len() as i32);
                put_u64(&mut bytes, 16 + *kind as u64 * 32, *list);
                let mut array = Vec::new();
                for serial in serials {
                    let record = Self::record_block(*serial)[0];
                    array.extend_from_slice(&le64(record));
                    flat.extend_from_slice(&le64(record));
                }
                guest.put(*list, &array);
            }
            put_i32(&mut bytes, 0x408, 4);
            put_i32(&mut bytes, 0x40c, 4);
            put_u64(&mut bytes, 0x410, at::ENEMY_LIST);
            guest.put(at::ENEMIES, &bytes);
            guest.put(at::ENEMY_LIST, &flat);
            game.put_record(0, 0x18, chum, 1245);
            game.put_record(1, 0x18, chum, 1246);
            game.put_record(2, 0x18, flyfish, 1417);
            // Record 3: its handle holds no actor yet
            let mut no_handle = vec![0; 0x80];
            put_i32(&mut no_handle, 0x18 + 0x10, -1);
            guest.put(Self::record_block(3)[0], &no_handle);

            let mut bytes = vec![0; 0x60];
            put_i32(&mut bytes, 8, 1);
            put_i32(&mut bytes, 12, 1);
            put_u64(&mut bytes, 16, 0x18_6000);
            put_i32(&mut bytes, 0x48, 1);
            put_i32(&mut bytes, 0x4c, 1);
            put_u64(&mut bytes, 0x50, at::EGG_LIST);
            guest.put(at::EGGS, &bytes);
            let list = le64(Self::record_block(8)[0]);
            guest.put(0x18_6000, &list);
            guest.put(at::EGG_LIST, &list);
            game.put_record(8, 0x28, egg, 1748);
            game.put_attack_pools(&[]);
            guest.f.store(100, Ordering::SeqCst);
            Some(game)
        }

        fn present(&self) {
            self.guest.f.fetch_add(1, Ordering::SeqCst);
        }
    }

    impl Drop for Game {
        fn drop(&mut self) {
            let _ = std::fs::remove_file(&self.path);
        }
    }

    fn row(reader: &mut Reader, game: &Game) -> Row {
        game.present();
        reader.read_row().unwrap().expect("a row")
    }

    #[test]
    fn a_frame_holds_what_the_game_holds() {
        let Some(game) = Game::in_job("state-frame") else {
            return;
        };
        game.set_lifecycle(0, 4);
        game.set_lifecycle(8, 4);
        let mut reader = Reader::connect(&game.path, 3).unwrap();
        let row = row(&mut reader, &game);
        assert_eq!(row.stream, 3);
        assert_eq!(row.f, 101);
        assert_eq!(row.t_ns, 101 * 16_666_667 + 1000);
        assert_eq!(row.read_start_ns, row.t_ns + 500);
        assert_eq!(row.wave, 1);
        assert_eq!(row.timer_frames, 5861);
        assert_eq!(row.quota, 3);
        assert_eq!(row.error_id, 0);
        assert_eq!(row.flags & FLAG_IN_JOB, FLAG_IN_JOB);
        assert_eq!(row.flags & FLAG_CAMERA, FLAG_CAMERA);
        assert_eq!(row.flags & FLAG_CAMERA_OFFSET, 0);
        let eggs = row.egg_counts[0];
        assert_eq!((eggs.held, eggs.banked_wave, eggs.banked_job), (1, 9, 18));
        assert_eq!(row.camera.position, [51.6, 17.1, 49.7]);
        assert_eq!(row.camera.rotation[1], [0.0, 1.0, 0.0]);
        assert_eq!(row.camera.tan_half_fov, 0.5206);
        let players = row.players.unwrap();
        assert_eq!(players.len(), 1);
        let player = players[0];
        assert_eq!(player.slot, 0);
        assert_eq!(
            (player.main, player.sub, player.special),
            (27020, 20000, 20006)
        );
        assert_eq!(player.position, [47.5, 14.0, 45.0]);
        assert_eq!(player.basis[2], 0.75);
        assert_eq!((player.ink, player.ink_alt), (0.875, 1.0));
        assert_eq!(player.velocity, [0.25, 0.0, -0.5]);
        assert_eq!(player.hp, 600);
        assert_eq!(motion_name(player.motion), Some("Wait"));
        assert_eq!(player.normal, [0.0, 1.0, 0.0]);
        assert_eq!((player.aim, player.aim_pitch), ([1.0, 0.0, 0.0], 0.25));
        assert_eq!(player.paint, 2112);
        assert_eq!(player.tick, 9000);
        assert_eq!((player.splatling_held, player.splatling_firing), (87, 3));
        assert_eq!((player.under_feet, player.in_enemy_ink), (2, 1));
        assert_eq!((player.surge_charge, player.missile_lock), (1, 2));
        assert_eq!((player.alive, player.power_eggs), (1, 42));
        assert_eq!((player.defeats, player.boss_defeats), (7, 2));
        assert_eq!(player.defeats_by_kind[1], 5);
        assert_eq!(stages()[usize::from(row.stage)], "Cop_Shakeup");
        let salmonids = row.salmonids.unwrap();
        assert_eq!(salmonids.len(), 1);
        assert_eq!(salmonids[0].generation, 1245);
        assert_eq!(
            salmonid_kinds()[usize::from(salmonids[0].kind)],
            "SakelienStandard"
        );
        assert_eq!(salmonids[0].record, 0);
        assert_eq!(salmonids[0].activation, 1);
        assert_eq!(salmonids[0].position, [0.0, 1.0, 2.0]);
        assert_eq!(salmonids[0].state, UNKNOWN_U8);
        assert_eq!(salmonids[0].hp, [700, UNKNOWN_I32, UNKNOWN_I32]);
        assert_eq!(salmonids[0].hp_max, [1000, UNKNOWN_I32, UNKNOWN_I32]);
        let eggs = row.eggs.unwrap();
        assert_eq!(eggs.len(), 1);
        assert_eq!(egg_states()[usize::from(eggs[0].state)], "DropParabola");
        assert_eq!(eggs[0].previous, 0);
        assert_eq!(eggs[0].contact, 0);
        assert_eq!(eggs[0].hp, [UNKNOWN_I32; HP_RECEIVERS]);
    }

    #[test]
    fn a_rows_tide_and_event_are_its_waves() {
        let Some(game) = Game::in_job("state-tide") else {
            return;
        };
        const HOLDER: u64 = 0x70_0000;
        const TABLE: u64 = 0x71_0000;
        game.guest.put(BASE + WAVES_HOLDER, &HOLDER.to_le_bytes());
        game.guest.put(HOLDER, &TABLE.to_le_bytes());
        let mut rows = vec![0u8; WAVE_ROW * WAVE_ROWS];
        // The game's wave here is 1: high tide, event 5
        rows[WAVE_ROW + WAVE_TIDE] = 2;
        rows[WAVE_ROW + WAVE_EVENT] = 5;
        game.guest.put(TABLE + WAVES_AT, &rows);
        let mut reader = Reader::connect(&game.path, 0).unwrap();
        let row = row(&mut reader, &game);
        assert_eq!((row.wave, row.tide, row.event), (1, 2, 5));
    }

    #[test]
    fn with_no_waves_table_the_tide_is_unknown() {
        let Some(game) = Game::in_job("state-no-tide") else {
            return;
        };
        let mut reader = Reader::connect(&game.path, 0).unwrap();
        let row = row(&mut reader, &game);
        assert_eq!((row.tide, row.event), (UNKNOWN_U8, UNKNOWN_I32));
    }

    #[test]
    fn a_player_on_another_action_has_no_splatling_fields() {
        let Some(game) = Game::in_job("state-action") else {
            return;
        };
        game.guest.poke(at::ACTION, &1u64.to_le_bytes());
        let mut reader = Reader::connect(&game.path, 0).unwrap();
        let row = row(&mut reader, &game);
        let player = row.players.unwrap()[0];
        assert_eq!(player.splatling_held, UNKNOWN_I32);
        assert_eq!(player.splatling_firing, UNKNOWN_I32);
    }

    #[test]
    fn a_new_action_is_read_in_the_same_row() {
        let Some(game) = Game::in_job("state-action-change") else {
            return;
        };
        let mut reader = Reader::connect(&game.path, 0).unwrap();
        row(&mut reader, &game);
        let mut object = vec![0; 0x100];
        put_u64(&mut object, 0, BASE + SPLATLING_TYPE);
        put_i32(&mut object, ACTION_HELD, 12);
        game.guest.put(at::ACTION + 0x1000, &object);
        game.guest
            .poke(at::CORE + CORE_ACTION, &(at::ACTION + 0x1000).to_le_bytes());
        let row = row(&mut reader, &game);
        assert_eq!(row.players.unwrap()[0].splatling_held, 12);
    }

    /// Gives record 2 `count` damage receivers, whose health objects point back at `back`
    fn put_receivers(game: &Game, count: u64, back: u64) {
        let block = Game::record_block(2);
        let holder = block[6];
        let (damage, array) = (holder + 0x100, holder + 0x200);
        game.guest
            .poke(damage + DAMAGE_RECEIVERS, &(count as i32).to_le_bytes());
        let mut list = Vec::new();
        for at in 0..count {
            let (receiver, health) = (holder + 0x1000 + at * 0x200, holder + 0x1100 + at * 0x200);
            let mut bytes = vec![0; 0x80];
            put_u64(&mut bytes, RECEIVER_HEALTH, health);
            game.guest.put(receiver, &bytes);
            let mut bytes = vec![0; 0x80];
            put_i32(&mut bytes, HEALTH_MAX, 3600 - at as i32);
            put_u64(&mut bytes, HEALTH_BEHAVIOUR, back);
            put_i32(&mut bytes, HEALTH_NOW, 3000 - at as i32);
            game.guest.put(health, &bytes);
            list.extend_from_slice(&le64(receiver));
        }
        game.guest.put(array, &list);
    }

    #[test]
    fn a_salmonid_with_several_receivers_has_each_ones_hp() {
        let Some(game) = Game::in_job("state-receivers") else {
            return;
        };
        game.set_lifecycle(2, 4);
        put_receivers(&game, 9, Game::record_block(2)[5]);
        let mut reader = Reader::connect(&game.path, 0).unwrap();
        let seen = row(&mut reader, &game).salmonids.unwrap();
        assert_eq!(seen[0].hp, [3000, 2999, 2998]);
        assert_eq!(seen[0].hp_max, [3600, 3599, 3598]);
        assert_eq!(seen[0].receivers, 9);
        assert_eq!(seen[0].hp_past, [2997, 2996, 2995, 2994, 2993]);
        assert_eq!(seen[0].hp_max_past, [3597, 3596, 3595, 3594, 3593]);
    }

    #[test]
    fn a_receiver_of_another_behaviour_counts_on_a_stinger_only() {
        let Some(game) = Game::in_job("state-receivers-other") else {
            return;
        };
        game.set_lifecycle(2, 4);
        put_receivers(&game, 2, 0x1234_5000);
        let mut reader = Reader::connect(&game.path, 0).unwrap();
        let seen = row(&mut reader, &game).salmonids.unwrap();
        assert_eq!((seen[0].hp[0], seen[0].receivers), (UNKNOWN_I32, 2));

        let Some(game) = Game::in_job("state-receivers-stinger") else {
            return;
        };
        make_kind(&game, 2, u64::from(KIND_STINGER), "CoopEnemySakelienTower");
        game.set_lifecycle(2, 4);
        put_receivers(&game, 7, 0x1234_5000);
        let mut reader = Reader::connect(&game.path, 0).unwrap();
        let seen = row(&mut reader, &game).salmonids.unwrap();
        assert_eq!(seen[0].hp[0], 3000);
        assert_eq!(seen[0].hp_past, [2997, 2996, 2995, 2994, UNKNOWN_I32]);
    }

    #[test]
    fn a_frame_is_one_request_once_the_plan_stands() {
        let Some(game) = Game::in_job("state-cost") else {
            return;
        };
        game.set_lifecycle(1, 4);
        let mut reader = Reader::connect(&game.path, 0).unwrap();
        // The first row walks and finds a new active: more requests
        row(&mut reader, &game);
        let before = game.guest.requests.load(Ordering::SeqCst);
        let again = row(&mut reader, &game);
        assert_eq!(again.salmonids.unwrap().len(), 1);
        assert_eq!(game.guest.requests.load(Ordering::SeqCst), before + 1);
    }

    /// All the spawner's pools, two objects each, from serial 20 by kind
    fn every_pool() -> Vec<(u8, u64, u64)> {
        attack_kinds()
            .iter()
            .enumerate()
            .filter(|(kind, _)| attack_kind_wanted(*kind))
            .map(|(kind, _)| (kind as u8, 20 + kind as u64 * 2, 2))
            .collect()
    }

    /// The first object's serial of a kind in [`every_pool`]
    fn serial(kind: u8) -> u64 {
        20 + u64::from(kind) * 2
    }

    #[test]
    fn an_attack_has_its_position_state_and_fields() {
        let Some(game) = Game::in_job("state-attack") else {
            return;
        };
        game.put_attack_pools(&every_pool());
        let missile = serial(ATTACK_MISSILE) + 1;
        game.set_lifecycle(missile, 4);
        game.behaviour_field(missile, 0x1a0, &3i32.to_le_bytes());
        game.behaviour_floats(missile, 0x1a4, &[17.0]);
        game.behaviour_floats(missile, 0x218, &[0.4]);
        game.behaviour_floats(missile, 0x238, &[-20.0, 15.5, -4.0]);
        game.behaviour_floats(missile, 0x228, &[9.0, 9.0, 9.0]);
        let mut reader = Reader::connect(&game.path, 0).unwrap();
        let attacks = row(&mut reader, &game).attacks.unwrap();
        assert_eq!(attacks.len(), 1);
        let attack = attacks[0];
        assert_eq!((attack.kind, attack.index), (ATTACK_MISSILE, 1));
        assert_eq!((attack.state, attack.state_time), (3, 17.0));
        assert_eq!(attack.position, [missile as f32, 1.0, 2.0]);
        assert_eq!(attack.a, [-20.0, 15.5, -4.0]);
        assert_eq!(attack.r, 0.4);
        assert_eq!(attack.activation, 1);
        // Until it is fixed the landing point holds nothing
        assert!(attack.b[0].is_nan());
        game.behaviour_field(missile, 0x234, &[1]);
        let attack = row(&mut reader, &game).attacks.unwrap()[0];
        assert_eq!(attack.b, [9.0, 9.0, 9.0]);
        assert_eq!(attack.activation, 1);
        // It lands; again later, another activation of the same object
        game.set_lifecycle(missile, 6);
        assert!(row(&mut reader, &game).attacks.unwrap().is_empty());
        game.set_lifecycle(missile, 4);
        let attack = row(&mut reader, &game).attacks.unwrap()[0];
        assert_eq!(attack.activation, 2);
    }

    #[test]
    fn each_kind_reads_its_own_fields() {
        let Some(game) = Game::in_job("state-kinds") else {
            return;
        };
        game.put_attack_pools(&every_pool());
        let bomb = serial(ATTACK_RAIN_BOMB);
        game.behaviour_field(bomb, 0x260, &1i32.to_le_bytes());
        game.behaviour_floats(bomb, 0x150, &[1.0, 2.0, 3.0, 0.6, 0.0, 0.8, 12.5]);
        let cloud = serial(ATTACK_RAIN_CLOUD);
        game.behaviour_field(cloud, 0x1a0, &2i32.to_le_bytes());
        game.behaviour_floats(cloud, 0x1e4, &[1.0, 35.0, 3.0, 1.0, 5.0, 3.0]);
        let thrown = serial(ATTACK_BOMB);
        game.behaviour_field(thrown, 0x268, &1i32.to_le_bytes());
        game.behaviour_floats(thrown, 0x158, &[-21.0, 12.5, 3.0]);
        let wave = serial(ATTACK_SHOCKWAVE);
        game.behaviour_floats(wave, 0x198, &[21.25]);
        let cannon = serial(ATTACK_CANNON);
        game.behaviour_field(cannon, 0x278, &2i32.to_le_bytes());
        game.behaviour_floats(cannon, 0x350, &[17.0, 5.0, 73.0]);
        game.behaviour_floats(cannon, 0x370, &[22.5, 7.0, 62.0]);
        for kind in [
            ATTACK_RAIN_BOMB,
            ATTACK_RAIN_CLOUD,
            ATTACK_BOMB,
            ATTACK_BOMB_BLAST,
            ATTACK_MISSILE_BLAST,
            ATTACK_RAIN_BOMB_BLAST,
            ATTACK_SHOCKWAVE,
            ATTACK_CANNON,
            ATTACK_GOLDEN_SHOT,
        ] {
            game.set_lifecycle(serial(kind), 4);
        }
        let mut reader = Reader::connect(&game.path, 0).unwrap();
        let attacks = row(&mut reader, &game).attacks.unwrap();
        let of = |kind: u8| *attacks.iter().find(|a| a.kind == kind).unwrap();
        assert_eq!(of(ATTACK_RAIN_BOMB).b, [1.0, 2.0, 3.0]);
        assert_eq!(of(ATTACK_RAIN_BOMB).a, [0.6, 0.0, 0.8]);
        assert_eq!(of(ATTACK_RAIN_BOMB).r, 12.5);
        assert_eq!(of(ATTACK_RAIN_BOMB).state, 1);
        assert_eq!(of(ATTACK_RAIN_CLOUD).a, [1.0, 35.0, 3.0]);
        assert_eq!(of(ATTACK_RAIN_CLOUD).b, [1.0, 5.0, 3.0]);
        assert_eq!(of(ATTACK_BOMB).a, [-21.0, 12.5, 3.0]);
        assert_eq!(of(ATTACK_SHOCKWAVE).r, 21.25);
        assert_eq!(of(ATTACK_SHOCKWAVE).state, UNKNOWN_U8);
        assert!(of(ATTACK_SHOCKWAVE).state_time.is_nan());
        assert_eq!(of(ATTACK_CANNON).a, [17.0, 5.0, 73.0]);
        assert_eq!(of(ATTACK_CANNON).b, [22.5, 7.0, 62.0]);
        assert!(of(ATTACK_BOMB_BLAST).a[0].is_nan());
        assert_eq!(of(ATTACK_GOLDEN_SHOT).position[1], 1.0);
        assert!(attacks.windows(2).all(|p| p[0].kind <= p[1].kind));
        // A cloud still rising, a cannon still bound: nothing to say yet
        game.behaviour_floats(cloud, 0x1e4, &[0.0; 6]);
        game.behaviour_floats(cannon, 0x370, &[0.0; 3]);
        let again = row(&mut reader, &game).attacks.unwrap();
        let of = |kind: u8| *again.iter().find(|a| a.kind == kind).unwrap();
        assert!(of(ATTACK_RAIN_CLOUD).a[0].is_nan() && of(ATTACK_RAIN_CLOUD).b[0].is_nan());
        assert!(of(ATTACK_CANNON).b[0].is_nan());
        // A frame later they are all known: one request
        let before = game.guest.requests.load(Ordering::SeqCst);
        assert_eq!(row(&mut reader, &game).attacks.unwrap().len(), 9);
        assert_eq!(game.guest.requests.load(Ordering::SeqCst), before + 1);
    }

    #[test]
    fn a_shot_knows_where_it_lands() {
        let Some(game) = Game::in_job("state-shot") else {
            return;
        };
        game.put_attack_pools(&every_pool());
        let shot = serial(ATTACK_SHOT);
        game.set_lifecycle(shot, 4);
        game.behaviour_floats(shot, 0x1c4, &[-0.007]);
        game.behaviour_floats(shot, 0x1cc, &[-0.4, 0.5, -0.1]);
        game.behaviour_floats(shot, 0x1d8, &[56.0, 9.0, 36.0]);
        game.behaviour_floats(shot, 0x1e8, &[80.0]);
        let mut reader = Reader::connect(&game.path, 0).unwrap();
        let attack = row(&mut reader, &game).attacks.unwrap()[0];
        assert_eq!(attack.r, 80.0);
        assert!((attack.b[0] - 24.0).abs() < 1e-3);
        assert!((attack.b[1] - 4.2).abs() < 1e-3);
        assert!((attack.b[2] - 28.0).abs() < 1e-3);
        // Bound: the same field now holds where it landed
        game.behaviour_field(shot, 0x278, &1i32.to_le_bytes());
        game.behaviour_floats(shot, 0x1d8, &[24.5, 7.5, 28.5]);
        let attack = row(&mut reader, &game).attacks.unwrap()[0];
        assert_eq!(attack.b, [24.5, 7.5, 28.5]);
    }

    #[test]
    fn the_spawner_is_walked_until_its_pools_stand_then_checked() {
        let Some(game) = Game::in_job("state-spawner") else {
            return;
        };
        let mut reader = Reader::connect(&game.path, 0).unwrap();
        // The job's root is set but its pools are not there yet
        assert_eq!(row(&mut reader, &game).attacks, Some(Vec::new()));
        assert!(!reader.plan.attacks.as_ref().unwrap().complete);
        let some = every_pool()[..3].to_vec();
        game.put_attack_pools(&some);
        reader.walk_attacks().unwrap();
        assert_eq!(reader.plan.attacks.as_ref().unwrap().records.len(), 6);
        assert!(!reader.plan.attacks.as_ref().unwrap().complete);
        game.put_attack_pools(&every_pool());
        reader.walk_attacks().unwrap();
        assert_eq!(reader.plan.attacks.as_ref().unwrap().records.len(), 22);
        assert!(reader.plan.attacks.as_ref().unwrap().complete);
        // Now a walk only checks: one request
        let before = game.guest.requests.load(Ordering::SeqCst);
        reader.walk_attacks().unwrap();
        assert_eq!(game.guest.requests.load(Ordering::SeqCst), before + 1);
    }

    #[test]
    fn a_new_scene_moves_the_attacks_and_the_walk_finds_them() {
        let Some(game) = Game::in_job("state-moved") else {
            return;
        };
        game.put_attack_pools(&every_pool());
        let missile = serial(ATTACK_MISSILE);
        game.set_lifecycle(missile, 4);
        let mut reader = Reader::connect(&game.path, 0).unwrap();
        assert_eq!(row(&mut reader, &game).attacks.unwrap().len(), 1);
        // The next scene: the old control block holds something else, and new
        // actors have new blocks
        let moved: Vec<(u8, u64, u64)> = every_pool()
            .into_iter()
            .map(|(kind, first, count)| (kind, first + 40, count))
            .collect();
        game.put_attack_pools(&moved);
        let old_control = Game::record_block(missile)[1];
        game.guest.poke(old_control + 0x88, &7i32.to_le_bytes());
        game.set_lifecycle(missile + 40, 4);
        let attacks = row(&mut reader, &game).attacks.unwrap();
        assert_eq!(attacks.len(), 1);
        assert_eq!(attacks[0].position[0], (missile + 40) as f32);
    }

    #[test]
    fn an_attacks_actor_of_another_name_is_no_attack() {
        let Some(game) = Game::in_job("state-attack-name") else {
            return;
        };
        game.put_attack_pools(&every_pool());
        let bomb = serial(ATTACK_BOMB);
        game.guest.poke(
            Game::record_block(bomb)[2] + ACTOR_NAME,
            &(at::POOL_NAMES).to_le_bytes(),
        );
        game.set_lifecycle(bomb, 4);
        let mut reader = Reader::connect(&game.path, 0).unwrap();
        game.present();
        let row = reader.read_row().unwrap().expect("a row");
        assert_eq!(row.attacks, None);
    }

    #[test]
    fn outside_a_job_there_are_no_attacks_to_know() {
        let Some(game) = Game::in_job("state-attack-lobby") else {
            return;
        };
        game.put_attack_pools(&every_pool());
        game.guest
            .poke(BASE + ROOTS[ROOT_SALMONIDS], &0u64.to_le_bytes());
        let mut reader = Reader::connect(&game.path, 0).unwrap();
        assert_eq!(row(&mut reader, &game).attacks, None);
    }

    #[test]
    fn a_salmonid_has_its_state_target_and_forward() {
        let Some(game) = Game::in_job("state-salmonid") else {
            return;
        };
        let flyfish = 2;
        game.set_lifecycle(flyfish, 4);
        let actor = Game::record_block(flyfish)[2];
        for (at, value) in [(0x2a0, 0.6f32), (0x2ac, 0.0), (0x2b8, -0.8)] {
            game.guest.poke(actor + at, &value.to_le_bytes());
        }
        let holder = Game::record_block(flyfish)[6];
        game.guest.poke(holder + STATES_NOW, &5i32.to_le_bytes());
        game.guest
            .poke(holder + STATES_NOW + 4, &33.0f32.to_le_bytes());
        game.behaviour_field(flyfish, BEHAVIOUR_TARGET, &0i32.to_le_bytes());
        game.behaviour_field(flyfish, BEHAVIOUR_SUB_TARGET, &(-1i32).to_le_bytes());
        game.behaviour_field(flyfish, FLYFISH_SHOTS[0], &3i32.to_le_bytes());
        game.behaviour_field(flyfish, FLYFISH_SHOTS[1], &4i32.to_le_bytes());
        let mut reader = Reader::connect(&game.path, 0).unwrap();
        let salmonid = row(&mut reader, &game).salmonids.unwrap()[0];
        assert_eq!(salmonid.forward, [0.6, 0.0, -0.8]);
        assert_eq!((salmonid.behaviour_state, salmonid.state_time), (5, 33.0));
        assert_eq!(
            salmonid_state_name(salmonid.kind, salmonid.behaviour_state),
            Some("Shot")
        );
        assert_eq!((salmonid.target, salmonid.sub_target), (0, -1));
        assert_eq!((salmonid.shots_left, salmonid.shots_right), (3, 4));
        assert_eq!(salmonid.flags, UNKNOWN_U8);
        assert!(salmonid.aim[0].is_nan());
    }

    /// Make record 2, a Flyfish, another kind of Salmonid
    fn make_kind(game: &Game, serial: u64, kind: u64, name: &str) {
        let mut head = vec![0; 0x420];
        let lists = [(0u64, 0x17_6000u64, 2), (kind, 0x17_6100, 2)];
        for (kind, list, count) in lists {
            put_i32(&mut head, 8 + kind * 32, count);
            put_i32(&mut head, 12 + kind * 32, count);
            put_u64(&mut head, 16 + kind * 32, list);
        }
        put_i32(&mut head, 0x408, 4);
        put_i32(&mut head, 0x40c, 4);
        put_u64(&mut head, 0x410, at::ENEMY_LIST);
        game.guest.poke(at::ENEMIES, &head);
        let name_at = at::POOL_NAMES + 0x8000;
        let mut text = vec![0; 96];
        text[..name.len()].copy_from_slice(name.as_bytes());
        game.guest.put(name_at, &text);
        game.guest.poke(
            Game::record_block(serial)[2] + ACTOR_NAME,
            &name_at.to_le_bytes(),
        );
    }

    #[test]
    fn an_eels_body_comes_as_points() {
        let Some(game) = Game::in_job("state-eel") else {
            return;
        };
        let eel = 2;
        make_kind(&game, eel, u64::from(KIND_EEL), "CoopEnemySakelienSnake");
        game.set_lifecycle(eel, 4);
        for point in 0..EEL_POINTS {
            let x = point as f32;
            game.behaviour_floats(eel, EEL_BODY + point * EEL_STEP, &[x, 10.0, 1.0]);
            game.behaviour_floats(eel, EEL_GROUND + point * EEL_STEP, &[x, 6.5, 1.0]);
        }
        let mut reader = Reader::connect(&game.path, 0).unwrap();
        let attacks = row(&mut reader, &game).attacks.unwrap();
        assert_eq!(attacks.len(), EEL_POINTS as usize);
        assert!(attacks.iter().all(|a| a.kind == ATTACK_EEL_POINT));
        assert_eq!(attacks[12].index, 12);
        assert_eq!(attacks[12].position, [12.0, 10.0, 1.0]);
        assert_eq!(attacks[12].a, [12.0, 6.5, 1.0]);
        // Gone with its Eel
        game.set_lifecycle(eel, 6);
        assert!(row(&mut reader, &game).attacks.unwrap().is_empty());
    }

    #[test]
    fn an_eels_driver_is_placed_through_its_body() {
        let Some(game) = Game::in_job("state-eel-driver") else {
            return;
        };
        let eel = 2;
        make_kind(&game, eel, u64::from(KIND_EEL), "CoopEnemySakelienSnake");
        game.set_lifecycle(eel, 4);
        let body = at::POOL_NAMES + 0x9000;
        game.guest.put(body, &[0; 0x200]);
        game.behaviour_field(eel, EEL_DRIVER, &body.to_le_bytes());
        // A quarter turn about y, then a move
        let mut matrix = Vec::new();
        for value in [
            0.0f32, 0.0, 1.0, 10.0, 0.0, 1.0, 0.0, 20.0, -1.0, 0.0, 0.0, 30.0,
        ] {
            matrix.extend_from_slice(&value.to_le_bytes());
        }
        game.guest.poke(body + BODY_MATRIX, &matrix);
        let mut reader = Reader::connect(&game.path, 0).unwrap();
        let aim = |reader: &mut Reader| row(reader, &game).salmonids.unwrap()[0].aim;
        assert_eq!(aim(&mut reader), [8.75, 21.5, 30.0]);
        // Another body in its place says nothing of this one
        game.behaviour_field(eel, EEL_DRIVER, &(body + 0x100).to_le_bytes());
        assert!(aim(&mut reader)[0].is_nan());
    }

    #[test]
    fn a_kinds_own_fields_are_read() {
        let Some(game) = Game::in_job("state-own-fields") else {
            return;
        };
        make_kind(
            &game,
            2,
            u64::from(KIND_STEELHEAD),
            "CoopEnemySakelienBomber",
        );
        game.set_lifecycle(2, 4);
        game.behaviour_field(2, STEELHEAD_BOMB_HANDLE, &(-1i32).to_le_bytes());
        let mut reader = Reader::connect(&game.path, 0).unwrap();
        let steelhead = row(&mut reader, &game).salmonids.unwrap()[0];
        assert_eq!(steelhead.flags, 0);
        game.behaviour_field(2, STEELHEAD_BOMB_HANDLE, &22548i32.to_le_bytes());
        let steelhead = row(&mut reader, &game).salmonids.unwrap()[0];
        assert_eq!(steelhead.flags, ENTITY_BOMB_OUT);

        let Some(game) = Game::in_job("state-own-fields-maws") else {
            return;
        };
        make_kind(&game, 2, u64::from(KIND_MAWS), "CoopEnemySakediver");
        game.set_lifecycle(2, 4);
        game.behaviour_floats(2, 0x360, &[-5.5, 12.5, -18.5]);
        let mut reader = Reader::connect(&game.path, 0).unwrap();
        assert_eq!(
            row(&mut reader, &game).salmonids.unwrap()[0].aim,
            [-5.5, 12.5, -18.5]
        );
    }

    #[test]
    fn the_map_has_the_attacks() {
        let Some(game) = Game::in_job("state-map") else {
            return;
        };
        game.put_attack_pools(&every_pool());
        game.set_lifecycle(serial(ATTACK_SHOCKWAVE), 4);
        game.behaviour_floats(serial(ATTACK_SHOCKWAVE), 0x198, &[3.5]);
        let mut reader = Reader::connect(&game.path, 0).unwrap();
        let view = map_view(&row(&mut reader, &game));
        assert_eq!(view["attacks"][0]["kind"], u64::from(ATTACK_SHOCKWAVE));
        assert_eq!(view["attacks"][0]["r"], 3.5);
        assert!(view["attacks"][0]["ax"].is_null());
    }

    #[test]
    fn no_new_present_is_no_row() {
        let Some(game) = Game::in_job("state-same-f") else {
            return;
        };
        let mut reader = Reader::connect(&game.path, 0).unwrap();
        assert!(reader.read_row().unwrap().is_some());
        assert!(reader.read_row().unwrap().is_none());
        game.present();
        assert!(reader.read_row().unwrap().is_some());
    }

    #[test]
    fn eggs_and_salmonids_come_and_go_with_their_lifecycle() {
        let Some(game) = Game::in_job("state-lifecycle") else {
            return;
        };
        let mut reader = Reader::connect(&game.path, 0).unwrap();
        assert_eq!(row(&mut reader, &game).salmonids.unwrap().len(), 0);
        // A new active, seen in the same row by the second request
        game.set_lifecycle(2, 4);
        let seen = row(&mut reader, &game).salmonids.unwrap();
        assert_eq!(seen.len(), 1);
        assert_eq!(seen[0].generation, 1417);
        assert_eq!(seen[0].record, 2);
        assert_eq!(seen[0].activation, 1);
        // The pool's states 3 and 6 are reusable, not active
        game.set_lifecycle(2, 6);
        assert_eq!(row(&mut reader, &game).salmonids.unwrap().len(), 0);
        // The record used again keeps its generation; activation tells them apart
        game.set_lifecycle(2, 4);
        let seen = row(&mut reader, &game).salmonids.unwrap();
        assert_eq!(seen[0].generation, 1417);
        assert_eq!(seen[0].activation, 2);
    }

    #[test]
    fn a_contact_0_egg_is_an_egg() {
        let Some(game) = Game::in_job("state-contact") else {
            return;
        };
        game.set_lifecycle(8, 4);
        let holder = Game::record_block(8)[6];
        game.guest.poke(holder + STATES_NOW, &5i32.to_le_bytes());
        let mut reader = Reader::connect(&game.path, 0).unwrap();
        let eggs = row(&mut reader, &game).eggs.unwrap();
        assert_eq!(eggs.len(), 1);
        assert_eq!(egg_states()[usize::from(eggs[0].state)], "Wait");
        assert_eq!(eggs[0].contact, 0);
    }

    #[test]
    fn a_record_whose_handle_fills_is_found_at_the_next_frame() {
        let Some(game) = Game::in_job("state-handle") else {
            return;
        };
        let mut reader = Reader::connect(&game.path, 0).unwrap();
        row(&mut reader, &game);
        let name = at::NAMES + 2 * 0x100;
        game.put_record(3, 0x18, name, 2000);
        game.set_lifecycle(3, 4);
        // This frame sees the handle change and walks, so the row has it
        let seen = row(&mut reader, &game).salmonids.unwrap();
        assert_eq!(
            seen.iter().map(|e| e.generation).collect::<Vec<_>>(),
            [2000]
        );
    }

    #[test]
    fn an_actor_of_the_wrong_name_makes_its_pool_unknown_not_a_guess() {
        let Some(game) = Game::in_job("state-name") else {
            return;
        };
        let wrong = Game::record_block(1)[2];
        game.guest
            .poke(wrong + ACTOR_NAME, &(at::NAMES + 3 * 0x100).to_le_bytes());
        game.set_lifecycle(1, 4);
        let mut reader = Reader::connect(&game.path, 0).unwrap();
        let row = row(&mut reader, &game);
        assert_eq!(row.salmonids, None);
        assert_eq!(row.eggs, Some(Vec::new()));
    }

    #[test]
    fn a_stale_generation_is_no_salmonid() {
        let Some(game) = Game::in_job("state-generation") else {
            return;
        };
        game.set_lifecycle(0, 4);
        let mut reader = Reader::connect(&game.path, 0).unwrap();
        assert_eq!(row(&mut reader, &game).salmonids.unwrap().len(), 1);
        let control = Game::record_block(0)[1];
        game.guest.poke(control + 0x88, &7777i32.to_le_bytes());
        // Walked again in the same frame: the record's actor is not resolved,
        // so it is no Salmonid, as for the samplers
        assert_eq!(row(&mut reader, &game).salmonids, Some(Vec::new()));
    }

    #[test]
    fn outside_a_job_everything_of_the_job_is_unknown() {
        let Some(game) = Game::in_job("state-lobby") else {
            return;
        };
        for root in [ROOT_JOB, ROOT_PLAYERS, ROOT_SALMONIDS, ROOT_EGGS] {
            game.guest.poke(BASE + ROOTS[root], &0u64.to_le_bytes());
        }
        let mut reader = Reader::connect(&game.path, 0).unwrap();
        let row = row(&mut reader, &game);
        assert_eq!(row.flags & FLAG_IN_JOB, 0);
        assert_eq!(row.wave, UNKNOWN_I16);
        assert_eq!(row.timer_frames, UNKNOWN_I32);
        assert_eq!(row.quota, UNKNOWN_I16);
        assert_eq!(row.egg_counts[0], EggCounts::UNKNOWN);
        assert_eq!(row.salmonids, None);
        assert_eq!(row.eggs, None);
        // The global index exists outside a job
        assert_eq!(row.players.unwrap().len(), 1);
    }

    #[test]
    fn a_job_starting_is_read_in_the_same_frame() {
        let Some(game) = Game::in_job("state-job-start") else {
            return;
        };
        game.guest.poke(BASE + ROOTS[ROOT_JOB], &0u64.to_le_bytes());
        let mut reader = Reader::connect(&game.path, 0).unwrap();
        assert_eq!(row(&mut reader, &game).wave, UNKNOWN_I16);
        game.guest
            .poke(BASE + ROOTS[ROOT_JOB], &at::JOB.to_le_bytes());
        assert_eq!(row(&mut reader, &game).wave, 1);
    }

    #[test]
    fn a_camera_not_ready_or_of_another_type_is_unknown() {
        let Some(game) = Game::in_job("state-camera") else {
            return;
        };
        let mut reader = Reader::connect(&game.path, 0).unwrap();
        assert_eq!(row(&mut reader, &game).flags & FLAG_CAMERA, FLAG_CAMERA);
        game.guest.poke(at::CAMERA + CAMERA_READY, &[0]);
        let not_ready = row(&mut reader, &game);
        assert_eq!(not_ready.flags & FLAG_CAMERA, 0);
        assert!(not_ready.camera.position[0].is_nan());
        game.guest.poke(at::CAMERA + CAMERA_READY, &[1]);
        game.guest.poke(at::CAMERA, &1u64.to_le_bytes());
        assert_eq!(row(&mut reader, &game).flags & FLAG_CAMERA, 0);
    }

    #[test]
    fn another_build_is_refused() {
        let Some(game) = Game::in_job("state-build") else {
            return;
        };
        game.guest.main.lock().unwrap().0 = "abc".into();
        let error = Reader::connect(&game.path, 0).err().unwrap();
        assert!(
            error.to_string().contains("another game or build"),
            "{error}"
        );
    }

    #[test]
    fn the_frame_number_going_back_ends_the_reader() {
        let Some(game) = Game::in_job("state-reset") else {
            return;
        };
        let mut reader = Reader::connect(&game.path, 0).unwrap();
        row(&mut reader, &game);
        game.guest.f.store(5, Ordering::SeqCst);
        assert!(reader.read_row().is_err());
    }

    #[test]
    fn a_recording_writes_its_file_and_a_paused_one_does_not() {
        let Some(game) = Game::in_job("state-recording") else {
            return;
        };
        game.set_lifecycle(0, 4);
        let dir = std::env::temp_dir().join(format!("grizzco-state-rec-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let state = GameState::new(Some(game.path.to_str().unwrap().to_string()));
        // Stepping the stand-in's frames from here
        let wait_for = |want: u64| {
            let shared = state.shared.as_ref().unwrap();
            for _ in 0..500 {
                if lock(&shared.status).rows >= want {
                    return;
                }
                game.present();
                std::thread::sleep(Duration::from_millis(2));
            }
            panic!("no row {want}");
        };
        state.start(&dir);
        wait_for(2);
        state.pause();
        std::thread::sleep(Duration::from_millis(50));
        let shared = state.shared.as_ref().unwrap();
        let paused_rows = lock(&shared.status).rows;
        for _ in 0..20 {
            game.present();
            std::thread::sleep(Duration::from_millis(2));
        }
        assert_eq!(lock(&shared.status).rows, paused_rows);
        state.resume();
        wait_for(paused_rows + 2);
        state.stop();
        let (header, rows) = parse_rows(&std::fs::read(dir.join(STATE_FILE)).unwrap()).unwrap();
        assert_eq!(hex(&header.main_sha256), MAIN_SHA256);
        assert_eq!(rows[0].salmonids.as_ref().unwrap().len(), 1);
        assert!(rows.windows(2).all(|pair| pair[1].f > pair[0].f));
        // The map reads the same rows, and the page's asking keeps them coming
        let view = state.watch().unwrap();
        assert!(view["row"].is_u64());
        assert_eq!(view["salmonids"][0]["kind"], "SakelienStandard");
        assert_eq!(view["players"][0]["slot"], 0);
        assert_eq!(view["stage"], "Cop_Shakeup");
        state.end();
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_session_without_a_game_has_no_file() {
        let path = stand_in::socket_path("state-no-game");
        let dir = std::env::temp_dir().join(format!("grizzco-state-none-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let state = GameState::new(Some(path.to_str().unwrap().to_string()));
        state.start(&dir);
        std::thread::sleep(Duration::from_millis(60));
        state.stop();
        state.end();
        assert!(!dir.join(STATE_FILE).exists());
        std::fs::remove_dir_all(&dir).unwrap();
    }

    fn hex(bytes: &[u8]) -> String {
        bytes.iter().map(|b| format!("{b:02x}")).collect()
    }
}
