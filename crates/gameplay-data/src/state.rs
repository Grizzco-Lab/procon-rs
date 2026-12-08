//! Game state logs (`state.bin`): what the game's memory held at each frame
//! of a session on a software console, beside `controller.bin`.
//!
//! The lab's reader (`grizzco-lab`, `src/studio/game_state.rs`) reads the
//! emulator's memory socket once per presented frame and writes one row per
//! frame it managed to read, so a gap in `f` is frames it skipped. A row's `f`
//! and `t_ns` are the numbers the frame socket gives the same picture, but the
//! row's game is ahead of that picture; see [The picture lags the row](#the-picture-lags-the-row).
//! [`video_frames`] gives, for a segment, the `f` of each frame of its video
//! file, and [`rows_of_video_frames`] joins the two.
//!
//! Everything is little endian and packed. Nothing is compressed.
//!
//! # File
//!
//! A header of [`FILE_HEADER_BYTES`], then rows until the end of the file; a
//! partial row at the end (a file still being written) is ignored.
//!
//! | offset | size | field |
//! |-------:|-----:|-------|
//! | 0 | 4 | [`MAGIC`] |
//! | 4 | 4 | version, [`VERSION`]; a change of layout changes it |
//! | 8 | 8 | `unix_minus_mono_ns`: Unix ns less `CLOCK_MONOTONIC` ns when the file started, to place `t_ns` on the clock of `session.json` |
//! | 16 | 12 | [`Layout`]: u16 sizes of the file header, a row's header, the camera, a player, a Salmonid and an egg |
//! | 28 | 2 | [`Layout::attack`]: u16 size of an attack record; 0 in a file before attacks, whose rows have none |
//! | 30 | 2 | reserved, zero |
//! | 32 | 32 | SHA-256 of the game's main module, which fixes every offset read |
//!
//! # A new field
//!
//! A new field goes at the end of its record, and the record's size in
//! [`Layout`] grows: nothing moves and [`VERSION`] stays. So a reader of today
//! reads tomorrow's file, stepping over what it does not know by the file's own
//! sizes, and tomorrow's reader reads today's file, the fields it lacks reading
//! as unknown (the methods of `In` do that by themselves). [`VERSION`] changes
//! only if an existing field has to move or change its meaning, which a reader
//! refuses.
//!
//! A row may be longer than its records and counts say; a reader steps over the
//! rest by the row's `size`. One limit: the readers built before attacks were
//! added (before 2026-11-04: this crate and AgentZero's `rows.py`) asked `size` to
//! fit the three counts they knew. They read a file with attack records up to its
//! first row that has any: this crate's stops there as at a file cut short,
//! `rows.py` raises. They read rows with `attacks` 0 and the grown records as ever.
//!
//! # Row
//!
//! A header, a camera, then `players` players, `salmonids` Salmonids, `eggs` eggs
//! and `attacks` attack records, each of its size in [`Layout`]; this version
//! writes [`ROW_HEADER_BYTES`], [`CAMERA_BYTES`], [`PLAYER_BYTES`],
//! [`SALMONID_BYTES`], [`EGG_BYTES`] and [`ATTACK_BYTES`]. In a solo job with two
//! Salmonids and an egg that is 814 bytes.
//!
//! | offset | size | field |
//! |-------:|-----:|-------|
//! | 0 | 2 | u16 `size`: the row's bytes, this field included |
//! | 2 | 1 | u8 [`Row::stream`] |
//! | 3 | 1 | u8 [`Row::flags`], [`FLAG_IN_JOB`] and so on |
//! | 4 | 1 | u8 `players`, [`UNKNOWN_COUNT`] when not known |
//! | 5 | 1 | u8 `salmonids`, likewise |
//! | 6 | 1 | u8 `eggs`, likewise |
//! | 7 | 1 | u8 [`Row::f_spread`] |
//! | 8 | 8 | u64 [`Row::f`] |
//! | 16 | 8 | u64 [`Row::t_ns`] |
//! | 24 | 8 | u64 [`Row::read_start_ns`] |
//! | 32 | 4 | u32 [`Row::read_ns`] |
//! | 36 | 4 | i32 [`Row::timer_frames`] |
//! | 40 | 4 | u32 [`Row::error_id`] |
//! | 44 | 2 | i16 [`Row::wave`] |
//! | 46 | 2 | i16 [`Row::quota`] |
//! | 48 | 24 | [`PLAYER_SLOTS`] × three i16: held, banked this wave, banked in the job ([`Row::egg_counts`]) |
//! | 72 | 1 | u8 [`Row::stage`] |
//! | 73 | 1 | u8 [`Row::tide`] |
//! | 74 | 4 | i32 [`Row::event`] |
//! | 78 | 1 | u8 `attacks`, [`UNKNOWN_COUNT`] when not known or in a file before them |
//!
//! Camera ([`Camera`]): nine f32 of the view's rotation, three of its
//! position, then near, far, tangent of half the vertical field of view and
//! aspect, f32.
//!
//! Player ([`Player`]), its fields in that struct's order: u8 slot, u8 lifecycle,
//! u16 main, sub and special ids; f32 position (3), basis (9), ink, ink_alt,
//! velocity (3), surface normal (3), aim (3), aim_pitch; i32 hp, u32 paint, u32
//! tick, i32 splatling_held, i32 splatling_firing; u16 motion; u8 under_feet,
//! in_enemy_ink, surge_charge, missile_lock, alive; i16 power_eggs, defeats,
//! boss_defeats, defeats_by_kind (32); u8 ring.
//!
//! Salmonid or golden egg ([`Entity`]): three f32 position, i32 generation, u16
//! record, u8 kind, u8 state, u8 contact, u8 previous state, u16 activation (an
//! egg ends here), [`HP_RECEIVERS`] × i32 HP, [`HP_RECEIVERS`] × i32 max HP, three
//! f32 forward, f32 state_time, u8 behaviour_state, i8 target, i8 sub_target, u8
//! flags, three f32 aim, u8 shots_left, u8 shots_right, u8 receivers,
//! [`HP_RECEIVERS_PAST`] × i32 HP, [`HP_RECEIVERS_PAST`] × i32 max HP, [`WEAK_POINTS`]
//! × three f32 weak points, f32 progress, three f32 steer, two i32 route faces, u8
//! route cursor, u8 route count.
//!
//! Attack ([`Attack`]), [`ATTACK_BYTES`]: an object a Salmonid's attack is made of.
//!
//! | offset | size | field |
//! |-------:|-----:|-------|
//! | 0 | 1 | u8 `kind`, [`attack_kinds`] |
//! | 1 | 1 | u8 `state`, [`attack_state_names`] |
//! | 2 | 2 | u16 `index`: its place in the pool, an Eel's body point |
//! | 4 | 4 | f32 `state_time`, frames in that state |
//! | 8 | 12 | three f32 `position` |
//! | 20 | 12 | three f32 `a` |
//! | 32 | 12 | three f32 `b` |
//! | 44 | 4 | f32 `r` |
//! | 48 | 4 | i32 `generation` of its actor's handle |
//! | 52 | 2 | u16 `activation`: (`kind`, `index`, `activation`) follows one |
//!
//! What `a`, `b` and `r` hold, NaN when a kind has none:
//!
//! | `kind` | object (its pool's actor: [`attack_kinds`]) | `a` | `b` | `r` |
//! |:------|---|---|---|---|
//! | 1 [`ATTACK_RAIN_BOMB`] | Drizzler's bomb | launch direction, unit | launch origin | distance flown in this state |
//! | 2 [`ATTACK_RAIN_CLOUD`] | its rain | top of the rain | bottom of the rain | |
//! | 3 [`ATTACK_MISSILE`] | Flyfish's missile | aim while tracking | landing point, once fixed | speed |
//! | 4 [`ATTACK_MISSILE_BLAST`] | a missile's blast | | | |
//! | 5 [`ATTACK_BOMB`] | Steelhead's bomb | velocity, units a **second** | | |
//! | 6 [`ATTACK_BOMB_BLAST`] | the bomb's blast | | | |
//! | 7 [`ATTACK_RAIN_BOMB_BLAST`] | the rain bomb's own blast | | | |
//! | 8 [`ATTACK_SHOT`] | Big Shot's shot | velocity, units a frame | landing point | frames of flight |
//! | 9 [`ATTACK_SHOCKWAVE`] | a shot's shockwave | | | radius |
//! | 10 [`ATTACK_CANNON`] | Big Shot's cannon | origin of its flight | where it lands | |
//! | 11 [`ATTACK_EEL_POINT`] | a Steel Eel's body point, `index` 0 at the head | the same point on the ground | | |
//! | 12 [`ATTACK_GOLDEN_SHOT`] | a golden egg fired by the cannon | | | |
//! | 13 [`ATTACK_OWN_BOMB`] | the player's Splat Bomb, its `state` raw | | | |
//! | 14 [`ATTACK_OWN_SHOT`] | the player's main shot | | | |
//!
//! # The picture lags the row
//!
//! What a row read is **about 1.5 presents ahead of the picture with the same
//! `f`**: to put a row's world on a picture, take the camera (and what moves) at
//! `f − 1.5`, between rows. Measured 2026-11-04 on 16 RL jobs of a kept video: median
//! 1.5, mean 1.58, 1.25 to 2.0 by job, standard deviation 0.26; a job's own fit is
//! good to about 0.25 (bootstrap, 68 %). Each consecutive pair of video frames gives
//! a shift by phase correlation, and the camera in the rows predicts that shift when
//! read earlier by the lag fitted (`analysis/attacks/lag.py`; the mean error over the
//! 16 jobs, in pixels of 640, falls from 15.6 at lag 0 to 12.5 at the best). This is
//! the camera; an object's position was only seen to fit with it on pictures. Those
//! jobs ran at about 1.8× speed, 8 to 11 ms a present, reads starting 2.5 to 4.5 ms
//! after the present. At the full rate of 60 presents a second, or with the lab's
//! read at 0.3 ms, it was not measured.
//!
//! Where it comes from: not the frame path, since `f` is one number given at the
//! present, to the picture and to the memory socket's answers alike; not the read's
//! timing, as 3 jobs split by read delay show no trend. What is left, not shown
//! further, is the game's and the emulator's own way from a tick to its picture:
//! update, draw, queue, present. `f` keeps its meaning; a reader corrects for this.
//!
//! # Unknown
//!
//! A value the reader could not read is an explicit sentinel, never a guess:
//! NaN for a float, [`UNKNOWN_I16`], [`UNKNOWN_I32`], [`UNKNOWN_U16`],
//! [`UNKNOWN_U32`] and [`UNKNOWN_U8`] for integers, [`UNKNOWN_COUNT`] for a
//! whole collection whose walk failed. A count of 0 means the collection was
//! walked and is empty.
//!
//! # How far each field is known (game version 11.3.0)
//!
//! The reads come from reverse engineering checked against one played job and
//! its HUD (2026-11-03, solo). A row is many reads of a running guest, not one
//! snapshot: `read_ns` and `f_spread` say how far apart they were.
//!
//! **Verified** against the HUD or the picture:
//! - `f`, `t_ns`: the present's number and time, the same in a row and on the frame
//!   socket. A row and a picture of the same `f` do not show the same moment of the
//!   game: see [The picture lags the row](#the-picture-lags-the-row).
//! - `wave`: the zero-based wave, against a clear of three waves.
//! - `timer_frames`: 1/60 s; rounded up, the HUD's seconds during a wave. It
//!   also runs during setup and on the result screen, and is -1 after the last
//!   wave; only the wave's own stretch is the wave's time.
//! - `quota`: the HUD's, across waves.
//! - `egg_counts` banked this wave and in the job, slot 0 in a solo job: 9, 9
//!   and 8 over a clear of 26. Other slots and multiplayer are not tested.
//! - `error_id`: 0, and a level-2 id when one route's failure dialog arrives.
//!   A normal defeat and a clear both keep 0: it is no outcome.
//! - [`Row::tide`]: all 41 drownings of varied seeds fit its water line (2026-11-04),
//!   37 of them exactly 2.6 below it.
//! - Player position; main, sub and special ids, joined to this build's
//!   `WeaponInfo*` tables by id and through the job's weapon rotations.
//! - Camera, slot `+0xf0`: projected player and Flyfish origins land on them in
//!   still and walking frames with the same `f`, turns near in time. It has its
//!   own staging pose on the result screen.
//! - A Salmonid's kind and position: 10 of the [`salmonid_kinds`] seen live; the
//!   others come from the game's own name table.
//! - An egg's position and named state, for `First` to `Wait`; a `Wait` egg with
//!   contact 0 was seen resting on the ground. Most ground eggs read contact 0,
//!   so never require contact 1.
//! - Player HP, in tenths: 1000 is full, 0 dead; the green at the view's edges
//!   grows and fades with it. It heals about 2 a frame after about 60 frames, and
//!   about 17 a frame as a squid in its own ink.
//! - Player motion, [`motion_name`], and [`motion_is_squid`], the game's own rule:
//!   checked against pictures for walking, swimming, jumping, walls, shooting,
//!   damage, drowning, results; not every one of the 389.
//! - Player surface normal, on walls and floors: a squid is on a wall when `|y|`
//!   is under 0.5. That is for its reader: the file holds no such flag.
//! - Player surge charge: 1 only in `WallJumpCharge`.
//! - Player under-foot state: 0 own ink, 2 enemy ink, 4 bare ground, 5 airborne; 1
//!   comes briefly at a take-off or landing, its meaning unknown. In enemy ink: 1
//!   while HP drains 9 a frame, down to 600.
//! - Player missile lock, 0 to 2: above 0 only with the green ring, seen once.
//! - Defeats, by player slot: all, by kind and of bosses. A step is a kill, never
//!   a despawn: 13 of 13 removals that counted had a step within 12 frames, and
//!   Snatchers flying off and the mass removal at the wrap counted none.
//! - Attacks (2026-11-04, solo, each against pictures of the same `f`): a rain bomb's
//!   position in flight; a missile's landing point at its ring; a Steelhead bomb's
//!   position thrown and landed; a shockwave's position and radius, two circles on
//!   the ground's two lines; a shot's landing point, computed at launch, against
//!   the game's own later value in 3 of 3; a cannon's position where it landed.
//! - A Salmonid's `behaviour_state`: the game's own names, [`salmonid_state_names`];
//!   Shot against an open Flyfish; Maws' PreAttack against its ring, whose centre
//!   is the Maws' position.
//!
//! **Live numbers fit, no picture** (L in that document):
//! - A Salmonid's `forward`: median cosine 1.0 with its motion for six bosses, 0.95
//!   Flyfish, 0.92 Eel; lesser Salmonids by the same class, not measured.
//! - A Salmonid's `aim`: Flipper-Flopper's next landing, 10 of 10; Drizzler's jump;
//!   the player Maws follows, 0.05 away at the median of 681 samples. Fish Stick's
//!   next point is **candidate**.
//! - A Steel Eel's `aim`, its driver's hit sphere (`beh+0x640`, the rigid body's matrix
//!   at `+0xd8` on (0, 1.5, -1.25), radius 1.5): **static** so far.
//! - `target`: the player slot it is after, -1 none (F: co-op, both players by slot); `sub_target` only -1 was seen.
//!   Flyfish's `shots_left`, `shots_right`, its table's spacing. Steelhead's
//!   [`ENTITY_BOMB_OUT`], a third of its throw state, as Holding is.
//! - Attacks: a rain bomb's direction and origin, the cloud's position and state,
//!   drifting along that direction at 0.0568 units a frame; a missile's position,
//!   state and aim; a bomb's velocity; a shot's position and state; a cannon in
//!   flight.
//!   An Eel's points: their height over `a` is the game's `BodyOffsetY` to the last
//!   digit, on 3 Eels; a wall hid them from the one picture.
//!
//! - A lesser Salmonid's `steer` point, its follower's output (2026-11-07, a high-tide job): its move over
//!   the next ten presents in Move is 7.2 degrees off it at the median (12,931 samples), 27.4 off straight
//!   for its target; 12.1 in the rows of a second job (9,219), 29.9 straight. Its `route_faces` are the
//!   navmesh faces the stage's NavTable is keyed by, and the cached points the table's prefix for them in
//!   4,868 of 4,868; within 15 of its target in XZ it holds none (the game's own search instead).
//!
//! **Candidate**, the semantics not yet checked:
//! - A cloud's `a` and `b` as the top and bottom of its rain; a missile's speed.
//! - Player velocity, world units a frame, y with gravity: r 0.86, slope 1.005
//!   against the change of position.
//! - Player paint: the game's counter of pixels painted (points are pixels /
//!   211.2); it rises when firing. Whether walls count is not settled.
//! - Player splatling frames held, 87 at most so far, and shots left while firing:
//!   they fit its ink and paint, only while the current action is a splatling's,
//!   else unknown.
//! - Player power eggs, not compared with the HUD; tick, 0.979 per presented frame
//!   in one job; aim, a horizontal unit vector, and aim_pitch, which looks like the
//!   sine of the pitch, not yet compared with the camera; alive: 3 at entry, 1 in
//!   play, 2 from just before drowning.
//! - A Salmonid's HP and max HP, one pair per damage receiver, its first
//!   [`HP_RECEIVERS`] in the game's order: Chum 1000, Cohock 4000, Steelhead 3000
//!   weak point and 5000 body, Flyfish 3600 body and 3000 for each launcher; 0
//!   before its spawn finishes. They fall under fire, read each frame so the last
//!   values before a kill are there. Which receiver is which is not named per kind.
//! - `receivers`, the count of a Salmonid's damage receivers: on every kind's resting
//!   actors (2026-11-05), 1 on most, 2 Steelhead, Scrapper, Mudmouth and Cohozuna, 3
//!   Flyfish, 7 Stinger (600 each), 8 Fish Stick (320 each); none has more than
//!   [`HP_RECEIVERS`] + [`HP_RECEIVERS_PAST`]. A live Fish Stick's eight each fell from
//!   320 to 0 under fire, in no fixed order, the last of them past the third. A
//!   Stinger's HP is **candidate**: its receivers do not point back at its behaviour as
//!   the others' do, and none has been seen under fire.
//! - [`Row::stage`]: the scene's name, read as the Studio's New job reads it.
//! - [`Row::event`]: the wave's special event, from the same table as the tide; only 0
//!   was seen live.
//! - An egg's contact byte and previous state; the game's own contact flag,
//!   whose timing relative to these reads is not known.
//! - A Salmonid's activity: lifecycle 4, the game's own test for its loops. A
//!   dying animation is still active; it does not mean alive or targetable.
//!
//! **Not here**: special uses, ground ink, the job's phase and outcome, and anything
//! derived, such as being on a wall or a kill as an event: those are for the reader
//! or the reward code, from the fields above. The basket does not move: [`baskets`]
//! has it per stage.
//!
//! # Reading it in Python
//!
//! ```python
//! import gameplay_data as gd, numpy as np
//! s = gd.read_state(session / gd.STATE_FILE)          # a dict of numpy columns
//! job = (s["flags"] & gd.FLAG_IN_JOB) > 0             # rows inside a job
//! # A row's players are s["player_*"][s["player_offset"][i]:s["player_offset"][i + 1]]
//! first = s["player_offset"][:-1]                     # solo: its one player, by row
//! pos, hp = s["player_position"][first], s["player_hp"][first]
//! squid = np.isin(s["player_motion"][first], gd.SQUID_MOTIONS)
//! kills = np.diff(s["player_defeats"][first], prepend=0)     # a step is a kill
//! # Unknown is a sentinel: NaN, or gd.UNKNOWN_I16 and so on; mask before arithmetic.
//! # A row per present, 60 Hz; the frames of a 30 Hz video file by row:
//! rows = gd.rows_of_video_frames(s["f"], gd.read_video_frames(video))  # -1: none
//! ```

use crate::tables::Tables;
use alloc::vec::Vec;
use anyhow::{Context, Result, bail, ensure};
use std::path::{Path, PathBuf};

/// File name of the state log inside a session folder
pub const STATE_FILE: &str = "state.bin";

/// What a state log starts with
pub const MAGIC: [u8; 4] = *b"GZST";

/// The layout this module reads and writes
pub const VERSION: u32 = 1;

/// Bytes before the first row, as this version writes it
pub const FILE_HEADER_BYTES: usize = 64;

/// Bytes of a row's header, as this version writes it
pub const ROW_HEADER_BYTES: usize = 79;

/// Bytes of a row's camera, as this version writes it
pub const CAMERA_BYTES: usize = 64;

/// Bytes of a player, as this version writes it
pub const PLAYER_BYTES: usize = 202;

/// Bytes of a Salmonid, as this version writes it
pub const SALMONID_BYTES: usize = 245;

/// Bytes of a Salmonid's steer point and route at its record's end: three f32, two i32, two u8
pub const NAV_BYTES: usize = 22;

/// Bytes of a golden egg, as this version writes it
pub const EGG_BYTES: usize = 24;

/// Bytes of an attack record, as this version writes it
pub const ATTACK_BYTES: usize = 54;

/// Where a row's header holds its count of attacks
const ROW_ATTACKS_AT: usize = 78;

/// Damage receivers of a Salmonid whose HP a row holds
pub const HP_RECEIVERS: usize = 3;

/// Damage receivers past [`HP_RECEIVERS`] whose HP a row holds, at a record's end: a
/// Fish Stick's eight are the most any kind has
pub const HP_RECEIVERS_PAST: usize = 5;

/// Weak points of a Salmonid whose world places a row holds: a Fish Stick's eight fish are the
/// most any kind has
pub const WEAK_POINTS: usize = 8;

/// Defeat counters per kind of Salmonid a player holds
pub const DEFEAT_KINDS: usize = 32;

/// Player slots of a job, whose egg counts each row has
pub const PLAYER_SLOTS: usize = 4;

/// An unknown count of a collection
pub const UNKNOWN_COUNT: u8 = 0xFF;

/// An unknown u8
pub const UNKNOWN_U8: u8 = 0xFF;

/// An unknown i8
pub const UNKNOWN_I8: i8 = i8::MIN;

/// An unknown i16
pub const UNKNOWN_I16: i16 = i16::MIN;

/// An unknown u16
pub const UNKNOWN_U16: u16 = u16::MAX;

/// An unknown i32
pub const UNKNOWN_I32: i32 = i32::MIN;

/// An unknown u32
pub const UNKNOWN_U32: u32 = u32::MAX;

/// [`Row::flags`]: the job's root is set, so a job's memory is there; it stays
/// set through setup and the result screen
pub const FLAG_IN_JOB: u8 = 1 << 0;

/// [`Row::flags`]: the camera was read and passed its checks, and is ready by
/// the game's own gate
pub const FLAG_CAMERA: u8 = 1 << 1;

/// [`Row::flags`]: the camera's projection has offsets other than zero, which a
/// row does not hold (none was seen in the played job)
pub const FLAG_CAMERA_OFFSET: u8 = 1 << 2;

/// The game's tables, or none without the local file ([`crate::tables`])
fn tables() -> Option<&'static Tables> {
    crate::tables::get().ok()
}

/// Salmonid kinds, the game's own pool order: [`Entity::kind`] indexes this.
/// Each actor is `CoopEnemy<name>`, Lean's `CoopEnemyInfo` names the same.
/// From the local tables ([`crate::tables`]); empty without them, as every
/// list of names here
pub fn salmonid_kinds() -> &'static [&'static str] {
    tables().map_or(&[], |t| t.salmonid_kinds)
}

/// Golden egg kinds: [`Entity::kind`] indexes this; each actor is
/// `CoopItem<name>`
pub fn egg_kinds() -> &'static [&'static str] {
    tables().map_or(&[], |t| t.egg_kinds)
}

/// A golden egg's states as the game registers them: [`Entity::state`] and
/// [`Entity::previous`] index this
pub fn egg_states() -> &'static [&'static str] {
    tables().map_or(&[], |t| t.egg_states)
}

/// [`Entity::state`] of a golden egg resting where it fell, `Wait`
pub const EGG_WAIT: u8 = 5;

/// The states every Salmonid starts with, 0 on
pub fn salmonid_common_states() -> &'static [&'static str] {
    tables().map_or(&[], |t| t.salmonid_common_states)
}

/// A Salmonid's [`Entity::behaviour_state`] by name; none for a state without one
pub fn salmonid_state_name(kind: u8, state: u8) -> Option<&'static str> {
    tables()?.salmonid_state_name(kind, state)
}

/// All the names of a kind's states from the first of its own on (the game's
/// own table, read live; empty for kinds not read)
pub fn salmonid_state_names(kind: u8) -> &'static [&'static str] {
    tables().map_or(&[], |t| t.salmonid_own_states(kind))
}

/// Kinds of [`Attack::kind`]; the names of [`attack_kinds`]
pub const ATTACK_RAIN_BOMB: u8 = 1;
/// Drizzler's rain after the burst
pub const ATTACK_RAIN_CLOUD: u8 = 2;
/// Flyfish's missile
pub const ATTACK_MISSILE: u8 = 3;
/// A missile's blast
pub const ATTACK_MISSILE_BLAST: u8 = 4;
/// Steelhead's bomb
pub const ATTACK_BOMB: u8 = 5;
/// The bomb's blast
pub const ATTACK_BOMB_BLAST: u8 = 6;
/// The rain bomb's own blast
pub const ATTACK_RAIN_BOMB_BLAST: u8 = 7;
/// Big Shot's shot
pub const ATTACK_SHOT: u8 = 8;
/// A shot's shockwave; each shot makes two, 120 frames apart
pub const ATTACK_SHOCKWAVE: u8 = 9;
/// Big Shot's cannon
pub const ATTACK_CANNON: u8 = 10;
/// A point of a Steel Eel's body
pub const ATTACK_EEL_POINT: u8 = 11;
/// A golden egg fired by the cannon
pub const ATTACK_GOLDEN_SHOT: u8 = 12;
/// The player's own Splat Bomb; only from a reader told to look at them
pub const ATTACK_OWN_BOMB: u8 = 13;
/// The player's own main shot; only from a reader told to look at them
pub const ATTACK_OWN_SHOT: u8 = 14;

/// The game's actor of each [`Attack::kind`], its spawner's pool; empty for an
/// Eel's point, which is a field of the Eel, and for 0, no kind
pub fn attack_kinds() -> &'static [&'static str] {
    tables().map_or(&[], |t| t.attack_kinds)
}

/// A kind's states as [`Attack::state`] indexes them; empty for a kind without
/// one read. The game's own table, but a missile's and the cannon's, which follow
/// the order of the code that registers them and fit what they do.
pub fn attack_state_names(kind: u8) -> &'static [&'static str] {
    tables().map_or(&[], |t| t.attack_states(kind))
}

/// The sizes of a file's records, which it states itself
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Layout {
    /// The file's header
    pub file_header: u16,
    /// A row's header
    pub row_header: u16,
    /// A row's camera
    pub camera: u16,
    /// A player
    pub player: u16,
    /// A Salmonid
    pub salmonid: u16,
    /// A golden egg
    pub egg: u16,
    /// An attack record; 0 in a file before them, whose rows have none
    pub attack: u16,
}

impl Layout {
    /// What this version writes
    pub const CURRENT: Self = Self {
        file_header: FILE_HEADER_BYTES as u16,
        row_header: ROW_HEADER_BYTES as u16,
        camera: CAMERA_BYTES as u16,
        player: PLAYER_BYTES as u16,
        salmonid: SALMONID_BYTES as u16,
        egg: EGG_BYTES as u16,
        attack: ATTACK_BYTES as u16,
    };

    /// The bytes of a row with these counts ([`UNKNOWN_COUNT`] holds nothing)
    fn row_bytes(&self, players: u8, salmonids: u8, eggs: u8, attacks: u8) -> usize {
        let held = |count: u8, size: u16| {
            if count == UNKNOWN_COUNT {
                0
            } else {
                usize::from(count) * usize::from(size)
            }
        };
        usize::from(self.row_header)
            + usize::from(self.camera)
            + held(players, self.player)
            + held(salmonids, self.salmonid)
            + held(eggs, self.egg)
            + held(attacks, self.attack)
    }

    /// A row's count of attacks: unknown in a file before them
    fn attacks_of(&self, bytes: &[u8]) -> u8 {
        if usize::from(self.row_header) > ROW_ATTACKS_AT && self.attack > 0 {
            bytes.get(ROW_ATTACKS_AT).copied().unwrap_or(UNKNOWN_COUNT)
        } else {
            UNKNOWN_COUNT
        }
    }
}

/// A motion's name as the game has it; none for an id without one
pub fn motion_name(motion: u16) -> Option<&'static str> {
    tables()?.motion_name(motion)
}

/// All the motions' names, by [`Player::motion`], the game's own table in its
/// order; empty for ids without one
pub fn motion_names() -> impl Iterator<Item = &'static str> {
    tables().map_or(&[][..], |t| t.motions).iter().copied()
}

/// Whether a player in `motion` is in squid form, by the game's own rule (from
/// its code alone); `false` for human form
pub fn motion_is_squid(motion: u16) -> bool {
    matches!(
        motion,
        0x91..=0xa4 | 0xbf..=0xc1 | 0xd1..=0xd3 | 0x10f | 0x110 | 0x140 | 0x149 | 0x159 | 0x15a
    )
}

/// The stages, [`Row::stage`] indexes this: the game's scene names
pub fn stages() -> &'static [&'static str] {
    tables().map_or(&[], |t| t.stages)
}

/// A stage's baskets by [`stages`], from its own placement file in the game's
/// data: the common one, then another layer's, low tide's on most stages and normal
/// tide's on Carousel ([`basket_at`] has the one of a tide, high tide's too). World
/// units. Deposits by walking into Spawning Grounds' were seen 2.8 to 6 units from the
/// first: the rest are from the game's data alone.
pub fn baskets(stage: u8) -> Option<[[f32; 3]; 2]> {
    tables()?.baskets(stage)
}

/// The basket of a stage at a tide, [`Row::tide`]: 0 low, 1 normal, 2 high. A stage's
/// placement file has one common to all tides and may have another for a tide, which
/// then takes its place (Temple's at high seen on the HUD's own marker). None for a
/// stage or tide unknown, and without the local tables.
pub fn basket_at(stage: u8, tide: u8) -> Option<[f32; 3]> {
    tables()?.basket_at(stage, tide)
}

/// The file's own header
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FileHeader {
    /// Unix ns less `CLOCK_MONOTONIC` ns when the file started
    pub unix_minus_mono_ns: i64,
    /// SHA-256 of the game's main module
    pub main_sha256: [u8; 32],
    /// The sizes of its records
    pub layout: Layout,
}

impl FileHeader {
    /// A header for a new file, in this version's layout
    pub fn new(unix_minus_mono_ns: i64, main_sha256: [u8; 32]) -> Self {
        Self {
            unix_minus_mono_ns,
            main_sha256,
            layout: Layout::CURRENT,
        }
    }

    /// Encode as the first bytes of a file, in this version's layout
    pub fn to_bytes(&self) -> [u8; FILE_HEADER_BYTES] {
        let mut bytes = [0; FILE_HEADER_BYTES];
        bytes[0..4].copy_from_slice(&MAGIC);
        bytes[4..8].copy_from_slice(&VERSION.to_le_bytes());
        bytes[8..16].copy_from_slice(&self.unix_minus_mono_ns.to_le_bytes());
        let layout = Layout::CURRENT;
        for (at, size) in [
            layout.file_header,
            layout.row_header,
            layout.camera,
            layout.player,
            layout.salmonid,
            layout.egg,
            layout.attack,
        ]
        .into_iter()
        .enumerate()
        {
            bytes[16 + 2 * at..18 + 2 * at].copy_from_slice(&size.to_le_bytes());
        }
        bytes[32..64].copy_from_slice(&self.main_sha256);
        bytes
    }

    /// Decode the first bytes of a file, refusing what it cannot read
    pub fn parse(bytes: &[u8]) -> Result<Self> {
        ensure!(bytes.len() >= FILE_HEADER_BYTES, "no state log: too short");
        ensure!(bytes[0..4] == MAGIC, "no state log: wrong magic");
        let version = u32::from_le_bytes(bytes[4..8].try_into()?);
        if version != VERSION {
            bail!("state log version {version}, this code reads {VERSION}");
        }
        let size = |at: usize| u16::from_le_bytes([bytes[16 + 2 * at], bytes[17 + 2 * at]]);
        let layout = Layout {
            file_header: size(0),
            row_header: size(1),
            camera: size(2),
            player: size(3),
            salmonid: size(4),
            egg: size(5),
            attack: size(6),
        };
        // The row's header holds its size and counts: the rest may be shorter
        // in other versions, those never
        ensure!(
            usize::from(layout.file_header) >= FILE_HEADER_BYTES && layout.row_header >= 8,
            "state log with impossible sizes: {layout:?}"
        );
        Ok(Self {
            unix_minus_mono_ns: i64::from_le_bytes(bytes[8..16].try_into()?),
            main_sha256: bytes[32..64].try_into()?,
            layout,
        })
    }
}

/// Egg counts of one player slot; [`UNKNOWN_I16`] where not read
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct EggCounts {
    /// The egg value held, not yet banked (candidate)
    pub held: i16,
    /// Banked this wave
    pub banked_wave: i16,
    /// Banked in the whole job
    pub banked_job: i16,
}

impl EggCounts {
    /// Nothing known
    pub const UNKNOWN: Self = Self {
        held: UNKNOWN_I16,
        banked_wave: UNKNOWN_I16,
        banked_job: UNKNOWN_I16,
    };
}

/// The active camera, slot `+0xf0`; NaN throughout when unknown
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Camera {
    /// Rows of the world-to-view rotation
    pub rotation: [[f32; 3]; 3],
    /// Its origin in the world, Y up
    pub position: [f32; 3],
    /// Near plane
    pub near: f32,
    /// Far plane
    pub far: f32,
    /// Tangent of half the vertical field of view
    pub tan_half_fov: f32,
    /// Width over height
    pub aspect: f32,
}

impl Camera {
    /// Nothing known
    pub const UNKNOWN: Self = Self {
        rotation: [[f32::NAN; 3]; 3],
        position: [f32::NAN; 3],
        near: f32::NAN,
        far: f32::NAN,
        tan_half_fov: f32::NAN,
        aspect: f32::NAN,
    };

    /// The row-major 3x4 world-to-view matrix: `view * [x, y, z, 1]`, the game's
    /// translation being `-rotation * position` to within f32 rounding (1.6e-5
    /// world units at most over the played job)
    pub fn view(&self) -> [[f32; 4]; 3] {
        core::array::from_fn(|row| {
            let r = self.rotation[row];
            let t = -(r[0] * self.position[0] + r[1] * self.position[1] + r[2] * self.position[2]);
            [r[0], r[1], r[2], t]
        })
    }

    /// Where a world point lands in a full-frame viewport of `width` by
    /// `height` pixels, none behind the camera. It says nothing of whether the
    /// point is hidden.
    pub fn project(&self, world: [f32; 3], width: f32, height: f32) -> Option<[f32; 2]> {
        let view = self.view();
        let at = |row: usize| {
            view[row][0] * world[0]
                + view[row][1] * world[1]
                + view[row][2] * world[2]
                + view[row][3]
        };
        // The view looks down -z
        let w = -at(2);
        if w.is_nan() || w <= 0.0 {
            return None;
        }
        let x = at(0) / (self.tan_half_fov * self.aspect) / w;
        let y = at(1) / self.tan_half_fov / w;
        Some([(1.0 + x) * width / 2.0, (1.0 - y) * height / 2.0])
    }
}

/// A player from the game's global player index
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Player {
    /// Its slot in the index
    pub slot: u8,
    /// The actor's lifecycle as the game holds it; it does not mean alive
    pub lifecycle: u8,
    /// Main weapon's id in `WeaponInfoMain`
    pub main: u16,
    /// Sub weapon's id in `WeaponInfoSub`
    pub sub: u16,
    /// Special's id in `WeaponInfoSpecial`
    pub special: u16,
    /// Position in the world, Y up
    pub position: [f32; 3],
    /// The actor's basis, three by three as the game stores it
    pub basis: [f32; 9],
    /// The first ink reservoir, 0 to 1
    pub ink: f32,
    /// The second ink reservoir, 0 to 1
    pub ink_alt: f32,
    /// World units a frame, y with gravity (candidate)
    pub velocity: [f32; 3],
    /// The normal of the surface it is on
    pub normal: [f32; 3],
    /// Where it aims, a horizontal unit vector (candidate)
    pub aim: [f32; 3],
    /// Looks like the sine of its pitch (candidate)
    pub aim_pitch: f32,
    /// HP in tenths, 1000 full; [`UNKNOWN_I32`] when not read
    pub hp: i32,
    /// Pixels painted (candidate); [`UNKNOWN_U32`] when not read
    pub paint: u32,
    /// The game's tick, about one a presented frame (candidate); [`UNKNOWN_U32`]
    /// when not read
    pub tick: u32,
    /// A splatling's frames held (candidate); [`UNKNOWN_I32`] when its current
    /// action is not a splatling's
    pub splatling_held: i32,
    /// A splatling's shots left, above 0 while firing (candidate); [`UNKNOWN_I32`]
    /// likewise
    pub splatling_firing: i32,
    /// The game's state of the player, [`motion_name`]; [`UNKNOWN_U16`] when not
    /// read
    pub motion: u16,
    /// 0 own ink, 2 enemy ink, 4 bare ground, 5 airborne, 1 unknown; [`UNKNOWN_U8`]
    /// when not read, like all the u8 here
    pub under_feet: u8,
    /// 1 while in enemy ink and taking its damage
    pub in_enemy_ink: u8,
    /// 1 charging a surge up a wall
    pub surge_charge: u8,
    /// How many missiles have locked on it, 0 to 2
    pub missile_lock: u8,
    /// 3 at entry, 1 in play, 2 from just before drowning (candidate)
    pub alive: u8,
    /// Power eggs (candidate); [`UNKNOWN_I16`] when not read, like the counts below
    pub power_eggs: i16,
    /// All defeats so far in the job
    pub defeats: i16,
    /// Defeats of bosses
    pub boss_defeats: i16,
    /// Defeats by [`salmonid_kinds`]
    pub defeats_by_kind: [i16; DEFEAT_KINDS],
    /// 1 while it is a Salmon Run lifebuoy, 0 not: `motion` and `hp` do not say so, reading `Walk`, `Wait` or `Jump` and 1000
    /// from just after `Dead` until it is shot back up, and `position` is the ring's by then; [`UNKNOWN_U8`] when not read
    pub ring: u8,
}

/// [`Entity::flags`]: a Steelhead holds its bomb out on its head, the handle to it
/// set: a third of the throw state, as the bomb's Holding is
pub const ENTITY_BOMB_OUT: u8 = 1 << 0;

/// An active Salmonid or golden egg
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Entity {
    /// Position in the world, Y up
    pub position: [f32; 3],
    /// The generation of its actor's handle. A pool's actor keeps it when the
    /// pool uses the actor again, for another Salmonid: `activation` tells
    /// those apart.
    pub generation: i32,
    /// Its place in the pool's flat list
    pub record: u16,
    /// [`salmonid_kinds`] or [`egg_kinds`]
    pub kind: u8,
    /// [`egg_states`]; [`UNKNOWN_U8`] when not read and always for a Salmonid
    pub state: u8,
    /// An egg's contact byte (candidate); [`UNKNOWN_U8`] when not read and
    /// always for a Salmonid
    pub contact: u8,
    /// [`egg_states`], the state before (candidate); [`UNKNOWN_U8`] likewise
    pub previous: u8,
    /// How many times the reader saw this record become active, this stream,
    /// wrapping: a tracker follows (`record`, `activation`)
    pub activation: u16,
    /// A Salmonid's HP by damage receiver (candidate); [`UNKNOWN_I32`] when not read
    /// or it has fewer, and always for an egg
    pub hp: [i32; HP_RECEIVERS],
    /// The same receivers' max HP (candidate)
    pub hp_max: [i32; HP_RECEIVERS],
    /// A Salmonid's forward, a unit vector; NaN when not read and for an egg
    pub forward: [f32; 3],
    /// Frames in `behaviour_state`; NaN likewise
    pub state_time: f32,
    /// A Salmonid's state, [`salmonid_state_name`]; [`UNKNOWN_U8`] likewise
    pub behaviour_state: u8,
    /// The player slot it goes for, -1 for none; [`UNKNOWN_I8`] likewise
    pub target: i8,
    /// Its second target, as the game has one; likewise
    pub sub_target: i8,
    /// [`ENTITY_BOMB_OUT`]; [`UNKNOWN_U8`] when not read and for other kinds
    pub flags: u8,
    /// Where its kind is going: a Flipper-Flopper's next landing, a Drizzler's jump,
    /// a Fish Stick's next point (candidate), what a Maws follows, the centre of a Steel
    /// Eel's driver's hit sphere (not where it goes: static so far); NaN else
    pub aim: [f32; 3],
    /// A Flyfish's shots from its left launcher; [`UNKNOWN_U8`] else
    pub shots_left: u8,
    /// A Flyfish's shots from its right launcher; [`UNKNOWN_U8`] else
    pub shots_right: u8,
    /// How many damage receivers it has, as read; [`UNKNOWN_U8`] when not read
    pub receivers: u8,
    /// HP of its receivers past the first [`HP_RECEIVERS`]; [`UNKNOWN_I32`] when not
    /// read or it has fewer. Dead only when these and `hp` are all 0.
    pub hp_past: [i32; HP_RECEIVERS_PAST],
    /// The same receivers' max HP
    pub hp_max_past: [i32; HP_RECEIVERS_PAST],
    /// Its weak points' world places, through the rigid bodies the game keeps them on (static so
    /// far, checked by HP falling where shots are aimed): a Slammin' Lid's head, a Fish Stick's
    /// fish, a Stinger's pots, a Flyfish's left and right launchers, a Steelhead's weak point, a
    /// Drizzler's inside. NaN for what a kind lacks. A place says nothing of being exposed or alive.
    pub weak: [[f32; 3]; WEAK_POINTS],
    /// A Flipper-Flopper's ring: the share painted, by the game's own query caches, which it
    /// compares with `CapturePainRate`; NaN when not read and for other kinds
    pub progress: f32,
    /// A lesser Salmonid's steer point, the world point its follower hands its motion (`M+0x40` while `M+0x90`): where it goes
    /// next in Move (state 4), 7.2 degrees off its move over the next ten presents at the median, straight for its target 27.4
    /// (live, 2026-11-07, 12,931 samples of a high-tide job); NaN when not read, not set, and for other kinds
    pub steer: [f32; 3],
    /// A lesser Salmonid's cached table route: the navmesh faces it was looked up from and to (the game's keys, the faces of
    /// the stage's NavTable), -1 with no route; [`UNKNOWN_I32`] when not read and for other kinds. Its points are the table's
    /// prefix for these faces (4,868 of 4,868, live)
    pub route_faces: [i32; 2],
    /// The route's next point, by index: 0 with no route, the count once walked; [`UNKNOWN_U8`] like the faces
    pub route_cursor: u8,
    /// How many points the route has, at most 5; 0 with no route; [`UNKNOWN_U8`] like the faces
    pub route_count: u8,
}

impl Entity {
    /// Nothing known: what a new record's fields read as in a file before them
    pub const UNKNOWN: Self = Self {
        position: [f32::NAN; 3],
        generation: UNKNOWN_I32,
        record: UNKNOWN_U16,
        kind: UNKNOWN_U8,
        state: UNKNOWN_U8,
        contact: UNKNOWN_U8,
        previous: UNKNOWN_U8,
        activation: UNKNOWN_U16,
        hp: [UNKNOWN_I32; HP_RECEIVERS],
        hp_max: [UNKNOWN_I32; HP_RECEIVERS],
        forward: [f32::NAN; 3],
        state_time: f32::NAN,
        behaviour_state: UNKNOWN_U8,
        target: UNKNOWN_I8,
        sub_target: UNKNOWN_I8,
        flags: UNKNOWN_U8,
        aim: [f32::NAN; 3],
        shots_left: UNKNOWN_U8,
        shots_right: UNKNOWN_U8,
        receivers: UNKNOWN_U8,
        hp_past: [UNKNOWN_I32; HP_RECEIVERS_PAST],
        hp_max_past: [UNKNOWN_I32; HP_RECEIVERS_PAST],
        weak: [[f32::NAN; 3]; WEAK_POINTS],
        progress: f32::NAN,
        steer: [f32::NAN; 3],
        route_faces: [UNKNOWN_I32; 2],
        route_cursor: UNKNOWN_U8,
        route_count: UNKNOWN_U8,
    };
}

/// An object a Salmonid's attack is made of, active in this row; the file's
/// docs have what `a`, `b` and `r` hold for each kind
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Attack {
    /// [`attack_kinds`]
    pub kind: u8,
    /// [`attack_state_names`]; [`UNKNOWN_U8`] when it has none
    pub state: u8,
    /// Its place in the pool; an Eel's body point, 0 at the head
    pub index: u16,
    /// Frames in `state`; NaN when it has none
    pub state_time: f32,
    /// Position in the world, Y up
    pub position: [f32; 3],
    /// By kind
    pub a: [f32; 3],
    /// By kind
    pub b: [f32; 3],
    /// By kind
    pub r: f32,
    /// The generation of its actor's handle
    pub generation: i32,
    /// How many times the reader saw it become active: (`kind`, `index`,
    /// `activation`) follows one for as long as it lives. An Eel's point has the
    /// Eel's.
    pub activation: u16,
}

impl Attack {
    /// Nothing known but its kind and place
    pub const fn unknown(kind: u8, index: u16) -> Self {
        Self {
            kind,
            state: UNKNOWN_U8,
            index,
            state_time: f32::NAN,
            position: [f32::NAN; 3],
            a: [f32::NAN; 3],
            b: [f32::NAN; 3],
            r: f32::NAN,
            generation: UNKNOWN_I32,
            activation: UNKNOWN_U16,
        }
    }
}

/// One row of the log
#[derive(Clone, Debug, PartialEq)]
pub struct Row {
    /// Which run of the emulator: goes up when the reader lost it and found it
    /// again or `f` went back, so `f` only rises within a stream
    pub stream: u8,
    /// [`FLAG_IN_JOB`], [`FLAG_CAMERA`], [`FLAG_CAMERA_OFFSET`]
    pub flags: u8,
    /// The latest present when the reads began, the frame socket's number
    pub f: u64,
    /// How many presents came during the row's reads, saturating; 0 when all
    /// of them saw `f`
    pub f_spread: u8,
    /// When `f` was presented, ns on `CLOCK_MONOTONIC`
    pub t_ns: u64,
    /// When the row's first read began, ns on `CLOCK_MONOTONIC`
    pub read_start_ns: u64,
    /// From there to the end of its last read, ns
    pub read_ns: u32,
    /// The wave, from 0; [`UNKNOWN_I16`] outside a job
    pub wave: i16,
    /// The job's timer, in 1/60 s; -1 is the game's own after the last wave;
    /// [`UNKNOWN_I32`] outside a job
    pub timer_frames: i32,
    /// The wave's quota; [`UNKNOWN_I16`] when not read
    pub quota: i16,
    /// The application error's id, 0 when none; [`UNKNOWN_U32`] when not read
    pub error_id: u32,
    /// Egg counts by player slot
    pub egg_counts: [EggCounts; PLAYER_SLOTS],
    /// [`stages`], by the current scene's name; [`UNKNOWN_U8`] elsewhere
    pub stage: u8,
    /// This wave's tide: 0 low, 1 normal, 2 high; [`UNKNOWN_U8`] when not read. Set for
    /// all five waves as the job starts, and read then.
    pub tide: u8,
    /// This wave's event (candidate), 0 none; [`UNKNOWN_I32`] when not read
    pub event: i32,
    /// The active camera
    pub camera: Camera,
    /// Players, by slot; none when the index could not be walked
    pub players: Option<Vec<Player>>,
    /// Active Salmonids; none when the pool could not be walked
    pub salmonids: Option<Vec<Entity>>,
    /// Active golden eggs; none when the pool could not be walked
    pub eggs: Option<Vec<Entity>>,
    /// Active attack objects, by kind and place; none when the spawner could not
    /// be walked, outside a job and in a file before them
    pub attacks: Option<Vec<Attack>>,
}

/// A count as a row holds it
fn count_of<T>(list: &Option<Vec<T>>) -> u8 {
    list.as_ref().map_or(UNKNOWN_COUNT, |list| {
        // The game's pools hold hundreds, but only a few are ever active; a
        // list that does not fit is unknown, not cut short
        u8::try_from(list.len())
            .ok()
            .filter(|n| *n != UNKNOWN_COUNT)
            .unwrap_or(UNKNOWN_COUNT)
    })
}

/// Little-endian fields written in order
struct Out<'a>(&'a mut Vec<u8>);

impl Out<'_> {
    fn f32s(&mut self, values: &[f32]) {
        for value in values {
            self.0.extend_from_slice(&value.to_le_bytes());
        }
    }
}

/// Little-endian fields read in order from one record. A field past the record's
/// end, one an older file does not have, reads as unknown.
struct In<'a>(&'a [u8]);

impl In<'_> {
    fn take<const N: usize>(&mut self) -> Option<[u8; N]> {
        let (head, rest) = self.0.split_first_chunk::<N>()?;
        self.0 = rest;
        Some(*head)
    }

    fn u8(&mut self) -> u8 {
        self.take::<1>().map_or(UNKNOWN_U8, |b| b[0])
    }

    fn u16(&mut self) -> u16 {
        self.take().map_or(UNKNOWN_U16, u16::from_le_bytes)
    }

    fn i8(&mut self) -> i8 {
        self.take().map_or(UNKNOWN_I8, i8::from_le_bytes)
    }

    fn i16(&mut self) -> i16 {
        self.take().map_or(UNKNOWN_I16, i16::from_le_bytes)
    }

    fn i32(&mut self) -> i32 {
        self.take().map_or(UNKNOWN_I32, i32::from_le_bytes)
    }

    fn u32(&mut self) -> u32 {
        self.take().map_or(UNKNOWN_U32, u32::from_le_bytes)
    }

    fn u64(&mut self) -> u64 {
        self.take().map_or(0, u64::from_le_bytes)
    }

    fn f32(&mut self) -> f32 {
        self.take().map_or(f32::NAN, f32::from_le_bytes)
    }

    fn f32s<const N: usize>(&mut self) -> [f32; N] {
        core::array::from_fn(|_| self.f32())
    }
}

impl Row {
    /// Append the row's bytes to `out`
    pub fn encode(&self, out: &mut Vec<u8>) {
        let (players, salmonids, eggs, attacks) = (
            count_of(&self.players),
            count_of(&self.salmonids),
            count_of(&self.eggs),
            count_of(&self.attacks),
        );
        let start = out.len();
        out.extend_from_slice(&[0, 0]);
        out.extend_from_slice(&[
            self.stream,
            self.flags,
            players,
            salmonids,
            eggs,
            self.f_spread,
        ]);
        out.extend_from_slice(&self.f.to_le_bytes());
        out.extend_from_slice(&self.t_ns.to_le_bytes());
        out.extend_from_slice(&self.read_start_ns.to_le_bytes());
        out.extend_from_slice(&self.read_ns.to_le_bytes());
        out.extend_from_slice(&self.timer_frames.to_le_bytes());
        out.extend_from_slice(&self.error_id.to_le_bytes());
        out.extend_from_slice(&self.wave.to_le_bytes());
        out.extend_from_slice(&self.quota.to_le_bytes());
        for counts in &self.egg_counts {
            out.extend_from_slice(&counts.held.to_le_bytes());
            out.extend_from_slice(&counts.banked_wave.to_le_bytes());
            out.extend_from_slice(&counts.banked_job.to_le_bytes());
        }
        out.push(self.stage);
        out.push(self.tide);
        out.extend_from_slice(&self.event.to_le_bytes());
        out.push(attacks);
        let mut fields = Out(out);
        for row in &self.camera.rotation {
            fields.f32s(row);
        }
        fields.f32s(&self.camera.position);
        fields.f32s(&[
            self.camera.near,
            self.camera.far,
            self.camera.tan_half_fov,
            self.camera.aspect,
        ]);
        if players != UNKNOWN_COUNT {
            for player in self.players.iter().flatten() {
                fields.0.extend_from_slice(&[player.slot, player.lifecycle]);
                fields.0.extend_from_slice(&player.main.to_le_bytes());
                fields.0.extend_from_slice(&player.sub.to_le_bytes());
                fields.0.extend_from_slice(&player.special.to_le_bytes());
                fields.f32s(&player.position);
                fields.f32s(&player.basis);
                fields.f32s(&[player.ink, player.ink_alt]);
                fields.f32s(&player.velocity);
                fields.f32s(&player.normal);
                fields.f32s(&player.aim);
                fields.f32s(&[player.aim_pitch]);
                fields.0.extend_from_slice(&player.hp.to_le_bytes());
                fields.0.extend_from_slice(&player.paint.to_le_bytes());
                fields.0.extend_from_slice(&player.tick.to_le_bytes());
                fields
                    .0
                    .extend_from_slice(&player.splatling_held.to_le_bytes());
                fields
                    .0
                    .extend_from_slice(&player.splatling_firing.to_le_bytes());
                fields.0.extend_from_slice(&player.motion.to_le_bytes());
                fields.0.extend_from_slice(&[
                    player.under_feet,
                    player.in_enemy_ink,
                    player.surge_charge,
                    player.missile_lock,
                    player.alive,
                ]);
                fields.0.extend_from_slice(&player.power_eggs.to_le_bytes());
                fields.0.extend_from_slice(&player.defeats.to_le_bytes());
                fields
                    .0
                    .extend_from_slice(&player.boss_defeats.to_le_bytes());
                for count in player.defeats_by_kind {
                    fields.0.extend_from_slice(&count.to_le_bytes());
                }
                fields.0.push(player.ring);
            }
        }
        for (count, list, with_hp) in [
            (salmonids, &self.salmonids, true),
            (eggs, &self.eggs, false),
        ] {
            if count == UNKNOWN_COUNT {
                continue;
            }
            for entity in list.iter().flatten() {
                fields.f32s(&entity.position);
                fields.0.extend_from_slice(&entity.generation.to_le_bytes());
                fields.0.extend_from_slice(&entity.record.to_le_bytes());
                fields.0.extend_from_slice(&[
                    entity.kind,
                    entity.state,
                    entity.contact,
                    entity.previous,
                ]);
                fields.0.extend_from_slice(&entity.activation.to_le_bytes());
                if with_hp {
                    for value in entity.hp.iter().chain(&entity.hp_max) {
                        fields.0.extend_from_slice(&value.to_le_bytes());
                    }
                    fields.f32s(&entity.forward);
                    fields.f32s(&[entity.state_time]);
                    fields.0.extend_from_slice(&[
                        entity.behaviour_state,
                        entity.target as u8,
                        entity.sub_target as u8,
                        entity.flags,
                    ]);
                    fields.f32s(&entity.aim);
                    fields
                        .0
                        .extend_from_slice(&[entity.shots_left, entity.shots_right]);
                    fields.0.push(entity.receivers);
                    for value in entity.hp_past.iter().chain(&entity.hp_max_past) {
                        fields.0.extend_from_slice(&value.to_le_bytes());
                    }
                    for point in &entity.weak {
                        fields.f32s(point);
                    }
                    fields.f32s(&[entity.progress]);
                    fields.f32s(&entity.steer);
                    for value in entity.route_faces {
                        fields.0.extend_from_slice(&value.to_le_bytes());
                    }
                    fields
                        .0
                        .extend_from_slice(&[entity.route_cursor, entity.route_count]);
                }
            }
        }
        if attacks != UNKNOWN_COUNT {
            for attack in self.attacks.iter().flatten() {
                fields.0.extend_from_slice(&[attack.kind, attack.state]);
                fields.0.extend_from_slice(&attack.index.to_le_bytes());
                fields.f32s(&[attack.state_time]);
                fields.f32s(&attack.position);
                fields.f32s(&attack.a);
                fields.f32s(&attack.b);
                fields.f32s(&[attack.r]);
                fields.0.extend_from_slice(&attack.generation.to_le_bytes());
                fields.0.extend_from_slice(&attack.activation.to_le_bytes());
            }
        }
        let size = (out.len() - start) as u16;
        out[start..start + 2].copy_from_slice(&size.to_le_bytes());
    }

    /// Decode the row at the start of `bytes`, in a file of `layout`, and its
    /// size; none when the bytes hold only part of one or its size is too small for
    /// its counts. What a row holds beyond them is a later version's: stepped over.
    pub fn parse(bytes: &[u8], layout: &Layout) -> Option<(Self, usize)> {
        let head = bytes.get(..8)?;
        let size = usize::from(u16::from_le_bytes([head[0], head[1]]));
        let (stream, flags, players, salmonids, eggs, f_spread) =
            (head[2], head[3], head[4], head[5], head[6], head[7]);
        let attacks = layout.attacks_of(bytes);
        if size < layout.row_bytes(players, salmonids, eggs, attacks) {
            return None;
        }
        let mut rest = bytes.get(..size)?;
        let mut record = |size: u16| {
            let (head, tail) = rest.split_at(usize::from(size));
            rest = tail;
            In(head)
        };
        let mut row = record(layout.row_header);
        row.u64();
        let f = row.u64();
        let t_ns = row.u64();
        let read_start_ns = row.u64();
        let read_ns = row.u32();
        let timer_frames = row.i32();
        let error_id = row.u32();
        let wave = row.i16();
        let quota = row.i16();
        let egg_counts = core::array::from_fn(|_| EggCounts {
            held: row.i16(),
            banked_wave: row.i16(),
            banked_job: row.i16(),
        });
        let stage = row.u8();
        let tide = row.u8();
        let event = row.i32();
        let mut at = record(layout.camera);
        let rotation = core::array::from_fn(|_| at.f32s::<3>());
        let camera = Camera {
            rotation,
            position: at.f32s(),
            near: at.f32(),
            far: at.f32(),
            tan_half_fov: at.f32(),
            aspect: at.f32(),
        };
        let players = (players != UNKNOWN_COUNT).then(|| {
            (0..players)
                .map(|_| {
                    let mut at = record(layout.player);
                    Player {
                        slot: at.u8(),
                        lifecycle: at.u8(),
                        main: at.u16(),
                        sub: at.u16(),
                        special: at.u16(),
                        position: at.f32s(),
                        basis: at.f32s(),
                        ink: at.f32(),
                        ink_alt: at.f32(),
                        velocity: at.f32s(),
                        normal: at.f32s(),
                        aim: at.f32s(),
                        aim_pitch: at.f32(),
                        hp: at.i32(),
                        paint: at.u32(),
                        tick: at.u32(),
                        splatling_held: at.i32(),
                        splatling_firing: at.i32(),
                        motion: at.u16(),
                        under_feet: at.u8(),
                        in_enemy_ink: at.u8(),
                        surge_charge: at.u8(),
                        missile_lock: at.u8(),
                        alive: at.u8(),
                        power_eggs: at.i16(),
                        defeats: at.i16(),
                        boss_defeats: at.i16(),
                        defeats_by_kind: core::array::from_fn(|_| at.i16()),
                        ring: at.u8(),
                    }
                })
                .collect()
        });
        let mut entities = |count: u8, size: u16, with_hp: bool| {
            (count != UNKNOWN_COUNT).then(|| {
                (0..count)
                    .map(|_| {
                        let mut at = record(size);
                        let entity = Entity {
                            position: at.f32s(),
                            generation: at.i32(),
                            record: at.u16(),
                            kind: at.u8(),
                            state: at.u8(),
                            contact: at.u8(),
                            previous: at.u8(),
                            activation: at.u16(),
                            ..Entity::UNKNOWN
                        };
                        // An egg's own later fields would come here instead
                        if with_hp {
                            Entity {
                                hp: core::array::from_fn(|_| at.i32()),
                                hp_max: core::array::from_fn(|_| at.i32()),
                                forward: at.f32s(),
                                state_time: at.f32(),
                                behaviour_state: at.u8(),
                                target: at.i8(),
                                sub_target: at.i8(),
                                flags: at.u8(),
                                aim: at.f32s(),
                                shots_left: at.u8(),
                                shots_right: at.u8(),
                                receivers: at.u8(),
                                hp_past: core::array::from_fn(|_| at.i32()),
                                hp_max_past: core::array::from_fn(|_| at.i32()),
                                weak: core::array::from_fn(|_| at.f32s()),
                                progress: at.f32(),
                                steer: at.f32s(),
                                route_faces: [at.i32(), at.i32()],
                                route_cursor: at.u8(),
                                route_count: at.u8(),
                                ..entity
                            }
                        } else {
                            entity
                        }
                    })
                    .collect()
            })
        };
        let salmonids = entities(salmonids, layout.salmonid, true);
        let eggs = entities(eggs, layout.egg, false);
        let attacks = (attacks != UNKNOWN_COUNT).then(|| {
            (0..attacks)
                .map(|_| {
                    let mut at = record(layout.attack);
                    Attack {
                        kind: at.u8(),
                        state: at.u8(),
                        index: at.u16(),
                        state_time: at.f32(),
                        position: at.f32s(),
                        a: at.f32s(),
                        b: at.f32s(),
                        r: at.f32(),
                        generation: at.i32(),
                        activation: at.u16(),
                    }
                })
                .collect()
        });
        Some((
            Self {
                stream,
                flags,
                f,
                f_spread,
                t_ns,
                read_start_ns,
                read_ns,
                wave,
                timer_frames,
                quota,
                error_id,
                egg_counts,
                stage,
                tide,
                event,
                camera,
                players,
                salmonids,
                eggs,
                attacks,
            },
            size,
        ))
    }
}

/// A file's rows and its header
///
/// A row that does not parse ends the log there, as a file cut short does.
pub fn parse_rows(bytes: &[u8]) -> Result<(FileHeader, Vec<Row>)> {
    let header = FileHeader::parse(bytes)?;
    let mut rest = bytes
        .get(usize::from(header.layout.file_header)..)
        .unwrap_or_default();
    let mut rows = Vec::new();
    while let Some((row, size)) = Row::parse(rest, &header.layout) {
        rows.push(row);
        rest = &rest[size..];
    }
    Ok((header, rows))
}

/// Read a `state.bin` file
pub fn read_rows(path: &Path) -> Result<(FileHeader, Vec<Row>)> {
    let bytes = std::fs::read(path).with_context(|| format!("cannot read {}", path.display()))?;
    parse_rows(&bytes).with_context(|| format!("cannot read {}", path.display()))
}

/// The file that says which `f` each frame of a video file shows, beside it:
/// `session.mp4` has `session.frames.bin`
pub fn video_frames_path(video: &Path) -> PathBuf {
    video.with_extension("frames.bin")
}

/// Encode the frame numbers of a video file's frames: a u32 per frame of the
/// file, in order, the low bits of `f` (the frame socket's number as the lab
/// holds it). A frame the source repeated repeats its number.
pub fn encode_video_frames(numbers: &[u32]) -> Vec<u8> {
    numbers.iter().flat_map(|n| n.to_le_bytes()).collect()
}

/// Decode what [`encode_video_frames`] wrote; a partial number at the end is
/// ignored
pub fn parse_video_frames(bytes: &[u8]) -> Vec<u32> {
    bytes
        .as_chunks::<4>()
        .0
        .iter()
        .map(|b| u32::from_le_bytes(*b))
        .collect()
}

/// The frame numbers of a video file, from the file beside it
pub fn video_frames(video: &Path) -> Result<Vec<u32>> {
    let path = video_frames_path(video);
    let bytes = std::fs::read(&path).with_context(|| format!("cannot read {}", path.display()))?;
    Ok(parse_video_frames(&bytes))
}

/// For each frame of a video file (its numbers, [`video_frames`]), the index of
/// the row of the same picture among `rows_f` (each row's `f`, in file order),
/// or none when the reader skipped that frame
///
/// Numbers only rise within a run of the emulator. When they fall in the video,
/// the emulator restarted; the rows then go on from where theirs fell.
pub fn rows_of_video_frames(rows_f: &[u64], numbers: &[u32]) -> Vec<Option<usize>> {
    let mut at = 0;
    let mut last: Option<u32> = None;
    numbers
        .iter()
        .map(|&number| {
            if last.is_some_and(|before| number < before) {
                while at + 1 < rows_f.len() && rows_f[at + 1] > rows_f[at] {
                    at += 1;
                }
                at = (at + 1).min(rows_f.len());
            }
            last = Some(number);
            while let Some(&f) = rows_f.get(at) {
                let low = f as u32;
                if low >= number {
                    return (low == number).then_some(at);
                }
                // The next row is another run's: this number has no row
                if rows_f.get(at + 1).is_some_and(|next| *next < f) {
                    return None;
                }
                at += 1;
            }
            None
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn header() -> FileHeader {
        FileHeader::new(1_793_000_000_000_000_000, [7; 32])
    }

    fn camera() -> Camera {
        Camera {
            rotation: [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]],
            position: [1.0, 2.0, 3.0],
            near: 0.2,
            far: 2000.0,
            tan_half_fov: 0.5206,
            aspect: 16.0 / 9.0,
        }
    }

    fn entity(generation: i32) -> Entity {
        Entity {
            position: [1.5, -2.5, 3.5],
            generation,
            record: 201,
            kind: 5,
            state: UNKNOWN_U8,
            contact: UNKNOWN_U8,
            previous: UNKNOWN_U8,
            activation: 3,
            hp: [1000, UNKNOWN_I32, UNKNOWN_I32],
            hp_max: [1000, UNKNOWN_I32, UNKNOWN_I32],
            forward: [0.6, 0.0, -0.8],
            state_time: 12.5,
            behaviour_state: 4,
            target: 0,
            sub_target: -1,
            flags: 0,
            aim: [4.0, 5.0, 6.0],
            shots_left: 1,
            shots_right: 2,
            receivers: 4,
            hp_past: [320, UNKNOWN_I32, UNKNOWN_I32, UNKNOWN_I32, UNKNOWN_I32],
            hp_max_past: [320, UNKNOWN_I32, UNKNOWN_I32, UNKNOWN_I32, UNKNOWN_I32],
            weak: [[0.5, 1.5, 2.5]; WEAK_POINTS],
            progress: 0.25,
            steer: [7.0, 8.0, 9.0],
            route_faces: [200, 479],
            route_cursor: 1,
            route_count: 4,
        }
    }

    fn attack(kind: u8, index: u16) -> Attack {
        Attack {
            state: 1,
            state_time: 30.5,
            position: [1.0, 2.0, 3.0],
            a: [0.6, 0.0, 0.8],
            b: [7.0, 8.0, 9.0],
            r: 0.25,
            generation: 1417,
            activation: 2,
            ..Attack::unknown(kind, index)
        }
    }

    /// Two rows hold the same bytes: NaN, the unknown, is not equal to itself
    fn same(a: &[Row], b: &[Row]) -> bool {
        let bytes = |rows: &[Row]| {
            let mut out = Vec::new();
            for row in rows {
                row.encode(&mut out);
            }
            out
        };
        bytes(a) == bytes(b)
    }

    fn row() -> Row {
        Row {
            stream: 2,
            flags: FLAG_IN_JOB | FLAG_CAMERA,
            f: 42_835,
            f_spread: 1,
            t_ns: 156_720_703_757_198,
            read_start_ns: 156_720_704_672_309,
            read_ns: 8_203_743,
            wave: 1,
            timer_frames: 5861,
            quota: 3,
            error_id: 299_659_381,
            egg_counts: [
                EggCounts {
                    held: 1,
                    banked_wave: 9,
                    banked_job: 18,
                },
                EggCounts::UNKNOWN,
                EggCounts::UNKNOWN,
                EggCounts::UNKNOWN,
            ],
            stage: 11,
            tide: 2,
            event: 0,
            camera: camera(),
            players: Some(vec![Player {
                slot: 0,
                lifecycle: 4,
                main: 27020,
                sub: 20000,
                special: 20006,
                position: [47.5, 14.0, 45.0],
                basis: [1.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0],
                ink: 0.89,
                ink_alt: 1.0,
                velocity: [0.1, 0.0, -0.2],
                normal: [0.0, 1.0, 0.0],
                aim: [1.0, 0.0, 0.0],
                aim_pitch: 0.25,
                hp: 600,
                paint: 21120,
                tick: 9000,
                splatling_held: 12,
                splatling_firing: 0,
                motion: 0x94,
                under_feet: 4,
                in_enemy_ink: 0,
                surge_charge: 0,
                missile_lock: 0,
                alive: 1,
                power_eggs: 42,
                defeats: 7,
                boss_defeats: 2,
                defeats_by_kind: core::array::from_fn(|kind| kind as i16),
                ring: 0,
            }]),
            salmonids: Some(vec![entity(1354), entity(1527)]),
            eggs: Some(vec![Entity {
                kind: 0,
                state: 5,
                contact: 0,
                previous: 1,
                position: [1.5, -2.5, 3.5],
                generation: 1748,
                record: 201,
                activation: 3,
                ..Entity::UNKNOWN
            }]),
            attacks: Some(vec![
                attack(ATTACK_MISSILE, 7),
                Attack {
                    b: [f32::NAN; 3],
                    ..attack(ATTACK_BOMB, 1)
                },
            ]),
        }
    }

    #[test]
    fn a_row_has_the_documented_size() {
        let mut bytes = Vec::new();
        row().encode(&mut bytes);
        assert_eq!(
            bytes.len(),
            79 + 64 + 202 + 2 * SALMONID_BYTES + 24 + 2 * 54
        );
        assert_eq!(
            u16::from_le_bytes([bytes[0], bytes[1]]) as usize,
            bytes.len()
        );
        assert_eq!(&bytes[8..16], &42_835u64.to_le_bytes());
        assert_eq!(bytes[78], 2);
        // The camera starts where the docs say
        assert_eq!(&bytes[79..83], &1.0f32.to_le_bytes());
    }

    #[test]
    fn rows_round_trip() {
        let mut bytes = header().to_bytes().to_vec();
        row().encode(&mut bytes);
        let unknown = Row {
            camera: Camera {
                near: 1.0,
                ..camera()
            },
            players: None,
            salmonids: None,
            eggs: Some(Vec::new()),
            attacks: None,
            ..row()
        };
        unknown.encode(&mut bytes);
        let (read_header, rows) = parse_rows(&bytes).unwrap();
        assert_eq!(read_header, header());
        assert!(same(&rows, &[row(), unknown]));
        assert_eq!(
            rows[0].attacks.as_ref().unwrap()[0],
            attack(ATTACK_MISSILE, 7)
        );
        assert_eq!(rows[0].salmonids.as_ref().unwrap()[0], entity(1354));
        assert_eq!(rows[1].attacks, None);
    }

    #[test]
    fn nan_is_kept_as_the_unknown_camera() {
        let mut bytes = Vec::new();
        Row {
            camera: Camera::UNKNOWN,
            ..row()
        }
        .encode(&mut bytes);
        let (read, _) = Row::parse(&bytes, &Layout::CURRENT).unwrap();
        assert!(read.camera.position[0].is_nan() && read.camera.aspect.is_nan());
    }

    #[test]
    fn a_file_cut_short_keeps_its_whole_rows() {
        let mut bytes = header().to_bytes().to_vec();
        row().encode(&mut bytes);
        let whole = bytes.len();
        row().encode(&mut bytes);
        for cut in [whole, whole + 1, bytes.len() - 1] {
            let (_, rows) = parse_rows(&bytes[..cut]).unwrap();
            assert_eq!(rows.len(), 1, "cut at {cut}");
        }
    }

    /// Rewrites a file of this layout with `grow` more bytes of `0xAB` at the
    /// end of each record, and of each row: a later file with new fields
    fn with_new_fields(rows: &[Row], grow: u16) -> Vec<u8> {
        let mut bytes = header().to_bytes().to_vec();
        for (at, size) in [
            (18, ROW_HEADER_BYTES),
            (22, PLAYER_BYTES),
            (24, SALMONID_BYTES),
            (26, EGG_BYTES),
            (28, ATTACK_BYTES),
        ] {
            bytes[at..at + 2].copy_from_slice(&(size as u16 + grow).to_le_bytes());
        }
        let extra = core::iter::repeat_n(0xAB, usize::from(grow));
        for row in rows {
            let mut one = Vec::new();
            row.encode(&mut one);
            let start = bytes.len();
            bytes.extend_from_slice(&one[..ROW_HEADER_BYTES]);
            bytes.extend(extra.clone());
            bytes.extend_from_slice(&one[ROW_HEADER_BYTES..ROW_HEADER_BYTES + CAMERA_BYTES]);
            let mut at = ROW_HEADER_BYTES + CAMERA_BYTES;
            let items = [
                (one[4], PLAYER_BYTES),
                (one[5], SALMONID_BYTES),
                (one[6], EGG_BYTES),
                (one[ROW_ATTACKS_AT], ATTACK_BYTES),
            ];
            for (count, size) in items {
                if count == UNKNOWN_COUNT {
                    continue;
                }
                for _ in 0..count {
                    bytes.extend_from_slice(&one[at..at + size]);
                    bytes.extend(extra.clone());
                    at += size;
                }
            }
            // And a kind of record this reader has never heard of
            bytes.extend(extra.clone());
            let size = (bytes.len() - start) as u16;
            bytes[start..start + 2].copy_from_slice(&size.to_le_bytes());
        }
        bytes
    }

    #[test]
    fn a_later_file_with_new_fields_reads_the_same() {
        let bytes = with_new_fields(&[row(), row()], 16);
        let (read_header, rows) = parse_rows(&bytes).unwrap();
        assert_eq!(read_header.layout.player, PLAYER_BYTES as u16 + 16);
        assert_eq!(read_header.layout.attack, ATTACK_BYTES as u16 + 16);
        assert!(same(&rows, &[row(), row()]));
    }

    /// `row` as a file before attacks holds it: no attack word, a row's header
    /// of 78, Salmonids of 48
    fn before_attacks(row: &Row) -> Vec<u8> {
        let mut one = Vec::new();
        row.encode(&mut one);
        let mut bytes = Vec::new();
        bytes.extend_from_slice(&one[..ROW_ATTACKS_AT]);
        bytes.extend_from_slice(&one[ROW_HEADER_BYTES..ROW_HEADER_BYTES + CAMERA_BYTES]);
        let mut at = ROW_HEADER_BYTES + CAMERA_BYTES;
        for _ in 0..one[4] {
            bytes.extend_from_slice(&one[at..at + PLAYER_BYTES]);
            at += PLAYER_BYTES;
        }
        for _ in 0..one[5] {
            bytes.extend_from_slice(&one[at..at + 48]);
            at += SALMONID_BYTES;
        }
        for _ in 0..one[6] {
            bytes.extend_from_slice(&one[at..at + EGG_BYTES]);
            at += EGG_BYTES;
        }
        let size = bytes.len() as u16;
        bytes[0..2].copy_from_slice(&size.to_le_bytes());
        bytes
    }

    #[test]
    fn a_file_before_attacks_reads_them_as_unknown() {
        let mut bytes = header().to_bytes().to_vec();
        bytes[18..20].copy_from_slice(&78u16.to_le_bytes());
        bytes[24..26].copy_from_slice(&48u16.to_le_bytes());
        bytes[28..30].copy_from_slice(&0u16.to_le_bytes());
        let old = before_attacks(&row());
        bytes.extend_from_slice(&old);
        bytes.extend_from_slice(&old);
        let (read_header, rows) = parse_rows(&bytes).unwrap();
        assert_eq!(read_header.layout.attack, 0);
        assert_eq!(rows.len(), 2);
        assert_eq!(rows[0].attacks, None);
        let salmonid = rows[0].salmonids.as_ref().unwrap()[1];
        assert_eq!(salmonid.generation, 1527);
        assert_eq!(salmonid.hp[0], 1000);
        assert!(salmonid.forward[0].is_nan() && salmonid.state_time.is_nan());
        assert!(salmonid.aim[2].is_nan());
        assert_eq!(salmonid.behaviour_state, UNKNOWN_U8);
        assert_eq!(salmonid.target, UNKNOWN_I8);
        assert_eq!(salmonid.sub_target, UNKNOWN_I8);
        assert_eq!(salmonid.flags, UNKNOWN_U8);
        assert_eq!(salmonid.shots_left, UNKNOWN_U8);
    }

    /// What the readers built before attacks asked of a row's size: its three
    /// counts and nothing else
    fn fits_the_readers_before_attacks(bytes: &[u8]) -> bool {
        let size = usize::from(u16::from_le_bytes([bytes[0], bytes[1]]));
        let layout = Layout::CURRENT;
        size == layout.row_bytes(bytes[4], bytes[5], bytes[6], UNKNOWN_COUNT)
    }

    #[test]
    fn the_readers_before_attacks_read_all_but_a_row_with_attacks() {
        for (attacks, reads) in [
            (None, true),
            (Some(Vec::new()), true),
            (Some(vec![attack(ATTACK_MISSILE, 1)]), false),
        ] {
            let mut bytes = Vec::new();
            Row { attacks, ..row() }.encode(&mut bytes);
            assert_eq!(fits_the_readers_before_attacks(&bytes), reads);
            // This reader reads them all
            assert!(Row::parse(&bytes, &Layout::CURRENT).is_some());
        }
    }

    #[test]
    fn a_row_too_small_for_its_counts_ends_the_log() {
        let mut bytes = header().to_bytes().to_vec();
        let start = bytes.len();
        row().encode(&mut bytes);
        let size = (bytes.len() - start - 1) as u16;
        bytes[start..start + 2].copy_from_slice(&size.to_le_bytes());
        assert!(parse_rows(&bytes).unwrap().1.is_empty());
    }

    #[test]
    fn a_field_an_older_file_lacks_reads_as_unknown() {
        // A file whose players end before their last defeat count, Salmonids before
        // their last field
        let mut bytes = header().to_bytes().to_vec();
        bytes[22..24].copy_from_slice(&(PLAYER_BYTES as u16 - 2).to_le_bytes());
        // A record of before the receivers, cut one byte more
        let cut = 1 + HP_RECEIVERS_PAST * 8 + WEAK_POINTS * 12 + 4 + NAV_BYTES;
        bytes[24..26].copy_from_slice(&((SALMONID_BYTES - 1 - cut) as u16).to_le_bytes());
        let mut one = Vec::new();
        let whole = Row {
            salmonids: Some(vec![entity(1354)]),
            eggs: Some(Vec::new()),
            attacks: Some(Vec::new()),
            ..row()
        };
        whole.encode(&mut one);
        let start = bytes.len();
        bytes.extend_from_slice(&one[..ROW_HEADER_BYTES + CAMERA_BYTES + PLAYER_BYTES - 2]);
        bytes.extend_from_slice(
            &one[ROW_HEADER_BYTES + CAMERA_BYTES + PLAYER_BYTES..one.len() - 1 - cut],
        );
        let size = (bytes.len() - start) as u16;
        bytes[start..start + 2].copy_from_slice(&size.to_le_bytes());
        let (_, rows) = parse_rows(&bytes).unwrap();
        let read = &rows[0];
        let player = read.players.as_ref().unwrap()[0];
        assert_eq!(player.main, 27020);
        assert_eq!(player.paint, 21120);
        assert_eq!(player.defeats_by_kind[30], 30);
        assert_eq!(player.defeats_by_kind[31], UNKNOWN_I16);
        let salmonid = read.salmonids.as_ref().unwrap()[0];
        assert_eq!(salmonid.generation, 1354);
        assert_eq!(salmonid.hp[0], 1000);
        assert_eq!(salmonid.hp_max[0], 1000);
        assert_eq!(salmonid.shots_left, 1);
        assert_eq!(salmonid.shots_right, UNKNOWN_U8);
        assert_eq!(salmonid.receivers, UNKNOWN_U8);
        assert_eq!(salmonid.hp_past, [UNKNOWN_I32; HP_RECEIVERS_PAST]);
        assert!(salmonid.steer[0].is_nan());
        assert_eq!(salmonid.route_faces, [UNKNOWN_I32; 2]);
        assert_eq!(salmonid.route_cursor, UNKNOWN_U8);
    }

    #[test]
    fn a_file_before_the_routes_reads_them_as_unknown() {
        // The Salmonid record of before the steer point and the route, as a file of 2026-11-06 has it
        let mut bytes = header().to_bytes().to_vec();
        bytes[24..26].copy_from_slice(&((SALMONID_BYTES - NAV_BYTES) as u16).to_le_bytes());
        let mut one = Vec::new();
        let whole = Row {
            salmonids: Some(vec![entity(1354), entity(1355)]),
            eggs: Some(Vec::new()),
            attacks: Some(Vec::new()),
            ..row()
        };
        whole.encode(&mut one);
        let start = bytes.len();
        let first = ROW_HEADER_BYTES + CAMERA_BYTES + PLAYER_BYTES;
        bytes.extend_from_slice(&one[..first + SALMONID_BYTES - NAV_BYTES]);
        bytes.extend_from_slice(
            &one[first + SALMONID_BYTES..first + 2 * SALMONID_BYTES - NAV_BYTES],
        );
        bytes.extend_from_slice(&one[first + 2 * SALMONID_BYTES..]);
        let size = (bytes.len() - start) as u16;
        bytes[start..start + 2].copy_from_slice(&size.to_le_bytes());
        let (_, rows) = parse_rows(&bytes).unwrap();
        let read = rows[0].salmonids.as_ref().unwrap();
        assert_eq!((read[0].generation, read[1].generation), (1354, 1355));
        assert_eq!(read[1].progress, 0.25);
        assert!(read[1].steer.iter().all(|v| v.is_nan()));
        assert_eq!(read[1].route_count, UNKNOWN_U8);
        // And today's file reads them
        let (_, rows) = parse_rows(&[header().to_bytes().to_vec(), one].concat()).unwrap();
        let read = rows[0].salmonids.as_ref().unwrap();
        assert_eq!(read[1].steer, [7.0, 8.0, 9.0]);
        assert_eq!(
            (
                read[1].route_faces,
                read[1].route_cursor,
                read[1].route_count
            ),
            ([200, 479], 1, 4)
        );
    }

    #[test]
    fn another_version_is_refused() {
        let mut bytes = header().to_bytes().to_vec();
        bytes[4] = 9;
        assert!(
            parse_rows(&bytes)
                .unwrap_err()
                .to_string()
                .contains("version 9")
        );
        bytes[0] = b'X';
        assert!(parse_rows(&bytes).is_err());
    }

    #[test]
    fn a_list_too_long_for_its_count_is_unknown() {
        let mut bytes = Vec::new();
        Row {
            salmonids: Some(vec![entity(1); 255]),
            ..row()
        }
        .encode(&mut bytes);
        let (read, _) = Row::parse(&bytes, &Layout::CURRENT).unwrap();
        assert_eq!(read.salmonids, None);
    }

    #[test]
    #[allow(clippy::excessive_precision)]
    fn the_view_matrix_comes_from_rotation_and_position() {
        // Values of one frame of the played job
        let camera = Camera {
            rotation: [
                [0.75342673, -0.00000002, -0.65753192],
                [-0.08628497, 0.99135256, -0.09886885],
                [0.65184593, 0.13122554, 0.74691147],
            ],
            position: [51.62084961, 17.11246109, 49.69231415],
            near: 0.2,
            far: 2000.0,
            tan_half_fov: 0.5206,
            aspect: 16.0 / 9.0,
        };
        let view = camera.view();
        let want = [-6.21824503, -7.59735727, -73.01019287];
        for (row, want) in view.iter().zip(want) {
            assert!((row[3] - want).abs() < 1e-3, "{} {want}", row[3]);
        }
        // The player of that frame lands at its feet, as the screenshot shows
        let [x, y] = camera
            .project([47.51685715, 14.00022507, 44.98979187], 1920.0, 1080.0)
            .unwrap();
        assert!((x - 960.0).abs() < 1.0, "{x}");
        assert!((y - 896.4).abs() < 1.5, "{y}");
        assert_eq!(camera.project([51.6, 17.1, 100.0], 1920.0, 1080.0), None);
    }

    #[test]
    fn the_squid_rule() {
        assert!(motion_is_squid(0x94) && motion_is_squid(0x15a));
        assert!(!motion_is_squid(0x103));
    }

    #[test]
    fn video_frames_join_their_rows() {
        let rows = [10, 11, 13, 14];
        // A repeat, a frame the reader skipped, one before the rows and after
        assert_eq!(
            rows_of_video_frames(&rows, &[9, 10, 10, 11, 12, 13, 14, 15]),
            vec![
                None,
                Some(0),
                Some(0),
                Some(1),
                None,
                Some(2),
                Some(3),
                None
            ]
        );
    }

    #[test]
    fn an_emulator_restart_joins_the_rows_of_the_new_run() {
        let rows = [100, 101, 5, 6];
        assert_eq!(
            rows_of_video_frames(&rows, &[100, 101, 102, 5, 6]),
            vec![Some(0), Some(1), None, Some(2), Some(3)]
        );
        // The new run's first frames came before the reader found it again
        let rows = [100, 7, 8];
        assert_eq!(
            rows_of_video_frames(&rows, &[100, 5, 6, 7, 8]),
            vec![Some(0), None, None, Some(1), Some(2)]
        );
    }

    #[test]
    fn video_frames_round_trip_and_sit_beside_the_video() {
        let bytes = encode_video_frames(&[1, 2, u32::MAX]);
        assert_eq!(parse_video_frames(&bytes[..11]), [1, 2]);
        assert_eq!(parse_video_frames(&bytes), [1, 2, u32::MAX]);
        assert_eq!(
            video_frames_path(Path::new("/s/session.mp4")),
            Path::new("/s/session.frames.bin")
        );
    }
}
