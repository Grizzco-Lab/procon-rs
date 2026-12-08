//! Python bindings (module `gameplay_data`), built with maturin.
//!
//! Columns come and go as C-contiguous numpy arrays; buttons as bool arrays
//! with one column per [`BUTTONS`] entry. Structured data (the session
//! description, labels, calibrations) comes and goes as JSON text of this
//! crate's types, for `json.loads` / `json.dumps` on the Python side.

use crate::align::{self, FrameActions};
use crate::calibration::read_calibrations;
use crate::controller::{BUTTONS, ControllerLog, STICK_NAMES};
use crate::labels::{self, Label};
use crate::session::SessionInfo;
use crate::state::{self, Attack, Entity, Player, Row};
use alloc::string::String;
use alloc::vec::Vec;
use numpy::{
    IntoPyArray, PyArrayMethods, PyReadonlyArray1, PyReadonlyArray2, PyUntypedArrayMethods,
};
use pyo3::exceptions::PyValueError;
use pyo3::prelude::*;
use pyo3::types::PyDict;
use std::path::PathBuf;

/// A contiguous array's elements, or a Python error naming it
fn slice<'a, T: numpy::Element, D: numpy::ndarray::Dimension>(
    array: &'a numpy::PyReadonlyArray<'_, T, D>,
    name: &str,
) -> PyResult<&'a [T]> {
    array
        .as_slice()
        .map_err(|_| PyValueError::new_err(alloc::format!("{name} must be C-contiguous")))
}

/// Rows of `N` from a contiguous `[rows, N]` array
fn rows<T: numpy::Element + Copy, const N: usize>(
    array: &PyReadonlyArray2<'_, T>,
    name: &str,
) -> PyResult<Vec<[T; N]>> {
    if array.shape()[1] != N {
        return Err(PyValueError::new_err(alloc::format!(
            "{name} must have {N} columns"
        )));
    }
    Ok(slice(array, name)?.as_chunks::<N>().0.to_vec())
}

/// Button masks from a bool `[rows, 22]` array
fn masks(array: &PyReadonlyArray2<'_, bool>, name: &str) -> PyResult<Vec<u32>> {
    Ok(rows::<bool, { BUTTONS.len() }>(array, name)?
        .iter()
        .map(|row| {
            row.iter()
                .enumerate()
                .fold(0, |bits, (i, pressed)| bits | u32::from(*pressed) << i)
        })
        .collect())
}

/// A `[rows, N]` numpy array
fn array2<'py, T: numpy::Element + Copy, const N: usize>(
    py: Python<'py>,
    rows: &[[T; N]],
) -> PyResult<Bound<'py, PyAny>> {
    let flat: Vec<T> = rows.iter().flatten().copied().collect();
    Ok(flat.into_pyarray(py).reshape([rows.len(), N])?.into_any())
}

/// A bool `[rows, 22]` numpy array from button masks
fn buttons_array<'py>(py: Python<'py>, masks: &[u32]) -> PyResult<Bound<'py, PyAny>> {
    let rows: Vec<[bool; BUTTONS.len()]> = masks
        .iter()
        .map(|bits| core::array::from_fn(|i| bits >> i & 1 == 1))
        .collect();
    array2(py, &rows)
}

/// Parse `controller.bin` into a dict of columns: `time_ms` int64,
/// `seq` uint32, `report_id` uint8, `forward_us` float32 (NaN if unknown),
/// `buttons` bool [N, 22], `sticks` uint16 [N, 4], `imu_time_ms` and
/// `imu_dt_ms` float64, `gyro` (deg/s) and `accel` (g) float32 [S, 3], and
/// `dropped`
#[pyfunction]
fn read_controller(py: Python<'_>, path: PathBuf) -> PyResult<Bound<'_, PyDict>> {
    let log = ControllerLog::read(&path)?;
    let dict = PyDict::new(py);
    let time_ms: Vec<i64> = log.time_ms.iter().map(|t| *t as i64).collect();
    let forward_us: Vec<f32> = log
        .forward_us
        .iter()
        .map(|us| if *us == 0 { f32::NAN } else { f32::from(*us) })
        .collect();
    dict.set_item("time_ms", time_ms.into_pyarray(py))?;
    dict.set_item("seq", log.seq.clone().into_pyarray(py))?;
    dict.set_item("report_id", log.report_id.clone().into_pyarray(py))?;
    dict.set_item("forward_us", forward_us.into_pyarray(py))?;
    dict.set_item("buttons", buttons_array(py, &log.buttons)?)?;
    dict.set_item("sticks", array2(py, &log.sticks)?)?;
    dict.set_item("imu_time_ms", log.imu_time_ms.clone().into_pyarray(py))?;
    dict.set_item("imu_dt_ms", log.imu_dt_ms.clone().into_pyarray(py))?;
    dict.set_item("gyro", array2(py, &log.gyro)?)?;
    dict.set_item("accel", array2(py, &log.accel)?)?;
    dict.set_item("dropped", log.dropped)?;
    Ok(dict)
}

/// Aggregate controller columns (as from `read_controller`) over frames
/// starting at `frame_time_ms` and lasting `frame_ms`; returns a dict of
/// `time_ms`, `mask`, `buttons`, `buttons_held` (bool [F, 22]), `sticks`
/// (float32 [F, 4]), `gyro` (degrees) and `accel` (g, float32 [F, 3])
#[pyfunction(name = "align")]
#[allow(clippy::too_many_arguments)]
fn align_frames<'py>(
    py: Python<'py>,
    time_ms: PyReadonlyArray1<'py, i64>,
    buttons: PyReadonlyArray2<'py, bool>,
    sticks: PyReadonlyArray2<'py, u16>,
    imu_time_ms: PyReadonlyArray1<'py, f64>,
    imu_dt_ms: PyReadonlyArray1<'py, f64>,
    gyro: PyReadonlyArray2<'py, f32>,
    accel: PyReadonlyArray2<'py, f32>,
    frame_time_ms: PyReadonlyArray1<'py, f64>,
    frame_ms: f64,
    controller_shift_ms: f64,
) -> PyResult<Bound<'py, PyDict>> {
    let log = ControllerLog {
        time_ms: slice(&time_ms, "time_ms")?
            .iter()
            .map(|t| *t as u64)
            .collect(),
        buttons: masks(&buttons, "buttons")?,
        sticks: rows(&sticks, "sticks")?,
        imu_time_ms: slice(&imu_time_ms, "imu_time_ms")?.to_vec(),
        imu_dt_ms: slice(&imu_dt_ms, "imu_dt_ms")?.to_vec(),
        gyro: rows(&gyro, "gyro")?,
        accel: rows(&accel, "accel")?,
        ..ControllerLog::default()
    };
    let frames = slice(&frame_time_ms, "frame_time_ms")?;
    let actions = align::align(&log, frames, frame_ms, controller_shift_ms);
    let dict = PyDict::new(py);
    dict.set_item("time_ms", actions.time_ms.into_pyarray(py))?;
    dict.set_item("mask", actions.mask.into_pyarray(py))?;
    dict.set_item("buttons", buttons_array(py, &actions.buttons)?)?;
    dict.set_item("buttons_held", buttons_array(py, &actions.buttons_held)?)?;
    dict.set_item("sticks", array2(py, &actions.sticks)?)?;
    dict.set_item("gyro", array2(py, &actions.gyro)?)?;
    dict.set_item("accel", array2(py, &actions.accel)?)?;
    Ok(dict)
}

/// On-screen times (float64) of a constant-rate segment's `count` frames
#[pyfunction]
fn constant_rate_times(
    py: Python<'_>,
    start_unix_ms: u64,
    count: usize,
    fps: f64,
    video_delay_ms: f64,
) -> Bound<'_, PyAny> {
    align::constant_rate_times(start_unix_ms, count, fps, video_delay_ms)
        .into_pyarray(py)
        .into_any()
}

/// On-screen times (float64) of a variable-rate segment's frames, from
/// their sorted presentation times in ms
#[pyfunction]
fn variable_rate_times<'py>(
    py: Python<'py>,
    start_unix_ms: u64,
    pts_ms: PyReadonlyArray1<'py, f64>,
    video_delay_ms: f64,
) -> PyResult<Bound<'py, PyAny>> {
    let pts_ms = slice(&pts_ms, "pts_ms")?;
    Ok(
        align::variable_rate_times(start_unix_ms, pts_ms, video_delay_ms)
            .into_pyarray(py)
            .into_any(),
    )
}

/// A row's list as columns: where each row's items start (int64 [N + 1]) and
/// whether it was known (bool [N])
fn offsets<'py, T>(
    py: Python<'py>,
    dict: &Bound<'py, PyDict>,
    name: &str,
    rows: &[Row],
    list: impl Fn(&Row) -> &Option<Vec<T>>,
) -> PyResult<()> {
    let mut starts = Vec::with_capacity(rows.len() + 1);
    let mut at = 0;
    starts.push(at);
    for row in rows {
        at += list(row).as_ref().map_or(0, |items| items.len() as i64);
        starts.push(at);
    }
    let known: Vec<bool> = rows.iter().map(|row| list(row).is_some()).collect();
    dict.set_item(alloc::format!("{name}_offset"), starts.into_pyarray(py))?;
    dict.set_item(alloc::format!("{name}_known"), known.into_pyarray(py))?;
    Ok(())
}

/// A `[rows, N, M]` numpy array
fn array3<'py, T: numpy::Element + Copy, const N: usize, const M: usize>(
    py: Python<'py>,
    rows: &[[[T; M]; N]],
) -> PyResult<Bound<'py, PyAny>> {
    let flat: Vec<T> = rows.iter().flatten().flatten().copied().collect();
    Ok(flat
        .into_pyarray(py)
        .reshape([rows.len(), N, M])?
        .into_any())
}

/// A row's Salmonids or eggs as columns `<name>_position` float32 [M, 3] and
/// `_generation`, `_record`, `_kind`, `_state`, `_contact`, `_previous`,
/// `_activation`, and `_hp`, `_hp_max` int32 [M, 3] by damage receiver; a Salmonid's
/// past the third and their count are `salmonid_hp_past`, `salmonid_hp_max_past` and
/// `salmonid_receivers`
fn entities<'py>(
    py: Python<'py>,
    dict: &Bound<'py, PyDict>,
    name: &str,
    rows: &[Row],
    list: impl Fn(&Row) -> &Option<Vec<Entity>>,
) -> PyResult<()> {
    offsets(py, dict, name, rows, &list)?;
    let all: Vec<Entity> = rows
        .iter()
        .filter_map(|row| list(row).as_ref())
        .flatten()
        .copied()
        .collect();
    let column = |field: &str| alloc::format!("{name}_{field}");
    let positions: Vec<[f32; 3]> = all.iter().map(|e| e.position).collect();
    dict.set_item(column("position"), array2(py, &positions)?)?;
    let generation: Vec<i32> = all.iter().map(|e| e.generation).collect();
    dict.set_item(column("generation"), generation.into_pyarray(py))?;
    let record: Vec<u16> = all.iter().map(|e| e.record).collect();
    dict.set_item(column("record"), record.into_pyarray(py))?;
    let activation: Vec<u16> = all.iter().map(|e| e.activation).collect();
    dict.set_item(column("activation"), activation.into_pyarray(py))?;
    let hp: Vec<[i32; state::HP_RECEIVERS]> = all.iter().map(|e| e.hp).collect();
    dict.set_item(column("hp"), array2(py, &hp)?)?;
    let hp_max: Vec<[i32; state::HP_RECEIVERS]> = all.iter().map(|e| e.hp_max).collect();
    dict.set_item(column("hp_max"), array2(py, &hp_max)?)?;
    for (field, of) in [
        ("kind", (|e| e.kind) as fn(&Entity) -> u8),
        ("state", |e| e.state),
        ("contact", |e| e.contact),
        ("previous", |e| e.previous),
    ] {
        let values: Vec<u8> = all.iter().map(of).collect();
        dict.set_item(column(field), values.into_pyarray(py))?;
    }
    Ok(())
}

/// Parse `state.bin` into a dict of columns, one entry per row unless said:
/// `main_sha256` (hex), `unix_minus_mono_ns`, `stream` and `flags` uint8, `f`,
/// `t_ns` and `read_start_ns` uint64, `f_spread` uint8, `read_ns` uint32, `wave`
/// and `quota` int16, `timer_frames` int32, `error_id` uint32, `stage` uint8, `held`,
/// `banked_wave` and `banked_job` int16 [N, 4] by player slot, `camera_rotation`
/// float32 [N, 3, 3], `camera_view` [N, 3, 4], `camera_position` [N, 3] and
/// `camera_params` [N, 4] (near, far, tangent of half the vertical field of
/// view, aspect).
///
/// Players, Salmonids and eggs are flat: the items of row `i` are
/// `<name>_offset[i]..<name>_offset[i + 1]`, and `<name>_known[i]` says whether
/// the row's list was read at all. Players (`player_`): `slot`, `lifecycle`
/// uint8, `main`, `sub`, `special`, `motion` uint16, `position`, `velocity`,
/// `normal`, `aim` float32 [P, 3], `basis` [P, 3, 3], `ink`, `ink_alt`, `aim_pitch`
/// float32, `hp`, `splatling_held`, `splatling_firing` int32, `paint`, `tick`
/// uint32, `under_feet`, `in_enemy_ink`, `surge_charge`, `missile_lock`, `alive`, `ring`
/// uint8, `power_eggs`, `defeats`, `boss_defeats` int16, `defeats_by_kind` int16
/// [P, 32]. Salmonids (`salmonid_`) and eggs
/// (`egg_`): see [`crate::state::Entity`]; a Salmonid also has `forward`, `aim`,
/// `steer` float32 [S, 3], `route_faces` int32 [S, 2], `state_time` float32,
/// `behaviour_state`, `flags`, `shots_left`, `shots_right`, `route_cursor`,
/// `route_count` uint8, `target`, `sub_target` int8. Attacks (`attack_`, unknown in a
/// file before them): `kind`, `state` uint8, `index`, `activation` uint16,
/// `state_time`, `r` float32, `position`, `a`, `b` float32 [A, 3], `generation`
/// int32; see [`crate::state::Attack`].
///
/// Unknown values are the sentinels `UNKNOWN_*` of this module and NaN.
#[pyfunction]
fn read_state(py: Python<'_>, path: PathBuf) -> PyResult<Bound<'_, PyDict>> {
    let (header, rows) = state::read_rows(&path)?;
    let dict = PyDict::new(py);
    let sha: String = header
        .main_sha256
        .iter()
        .map(|byte| alloc::format!("{byte:02x}"))
        .collect();
    dict.set_item("main_sha256", sha)?;
    dict.set_item("unix_minus_mono_ns", header.unix_minus_mono_ns)?;
    macro_rules! column {
        ($name:literal, $of:expr) => {
            let values: Vec<_> = rows.iter().map($of).collect();
            dict.set_item($name, values.into_pyarray(py))?;
        };
    }
    column!("stream", |r| r.stream);
    column!("flags", |r| r.flags);
    column!("f", |r| r.f);
    column!("f_spread", |r| r.f_spread);
    column!("t_ns", |r| r.t_ns);
    column!("read_start_ns", |r| r.read_start_ns);
    column!("read_ns", |r| r.read_ns);
    column!("wave", |r| r.wave);
    column!("timer_frames", |r| r.timer_frames);
    column!("quota", |r| r.quota);
    column!("error_id", |r| r.error_id);
    column!("stage", |r| r.stage);
    column!("tide", |r| r.tide);
    column!("event", |r| r.event);
    for (name, of) in [
        ("held", (|c| c.held) as fn(&state::EggCounts) -> i16),
        ("banked_wave", |c| c.banked_wave),
        ("banked_job", |c| c.banked_job),
    ] {
        let by_slot: Vec<[i16; state::PLAYER_SLOTS]> = rows
            .iter()
            .map(|r| core::array::from_fn(|slot| of(&r.egg_counts[slot])))
            .collect();
        dict.set_item(name, array2(py, &by_slot)?)?;
    }
    let rotation: Vec<[[f32; 3]; 3]> = rows.iter().map(|r| r.camera.rotation).collect();
    dict.set_item("camera_rotation", array3(py, &rotation)?)?;
    let view: Vec<[[f32; 4]; 3]> = rows.iter().map(|r| r.camera.view()).collect();
    dict.set_item("camera_view", array3(py, &view)?)?;
    let position: Vec<[f32; 3]> = rows.iter().map(|r| r.camera.position).collect();
    dict.set_item("camera_position", array2(py, &position)?)?;
    let params: Vec<[f32; 4]> = rows
        .iter()
        .map(|r| {
            [
                r.camera.near,
                r.camera.far,
                r.camera.tan_half_fov,
                r.camera.aspect,
            ]
        })
        .collect();
    dict.set_item("camera_params", array2(py, &params)?)?;

    offsets(py, &dict, "player", &rows, |r| &r.players)?;
    let players: Vec<Player> = rows
        .iter()
        .filter_map(|r| r.players.as_ref())
        .flatten()
        .copied()
        .collect();
    macro_rules! player_column {
        ($name:literal, $of:expr) => {
            let values: Vec<_> = players.iter().map($of).collect();
            dict.set_item($name, values.into_pyarray(py))?;
        };
    }
    player_column!("player_slot", |p| p.slot);
    player_column!("player_ring", |p| p.ring);
    player_column!("player_lifecycle", |p| p.lifecycle);
    player_column!("player_main", |p| p.main);
    player_column!("player_sub", |p| p.sub);
    player_column!("player_special", |p| p.special);
    player_column!("player_ink", |p| p.ink);
    player_column!("player_ink_alt", |p| p.ink_alt);
    player_column!("player_aim_pitch", |p| p.aim_pitch);
    player_column!("player_hp", |p| p.hp);
    player_column!("player_paint", |p| p.paint);
    player_column!("player_tick", |p| p.tick);
    player_column!("player_splatling_held", |p| p.splatling_held);
    player_column!("player_splatling_firing", |p| p.splatling_firing);
    player_column!("player_motion", |p| p.motion);
    player_column!("player_under_feet", |p| p.under_feet);
    player_column!("player_in_enemy_ink", |p| p.in_enemy_ink);
    player_column!("player_surge_charge", |p| p.surge_charge);
    player_column!("player_missile_lock", |p| p.missile_lock);
    player_column!("player_alive", |p| p.alive);
    player_column!("player_power_eggs", |p| p.power_eggs);
    player_column!("player_defeats", |p| p.defeats);
    player_column!("player_boss_defeats", |p| p.boss_defeats);
    for (name, of) in [
        (
            "player_velocity",
            (|p| p.velocity) as fn(&Player) -> [f32; 3],
        ),
        ("player_normal", |p| p.normal),
        ("player_aim", |p| p.aim),
    ] {
        let values: Vec<[f32; 3]> = players.iter().map(of).collect();
        dict.set_item(name, array2(py, &values)?)?;
    }
    let by_kind: Vec<[i16; state::DEFEAT_KINDS]> =
        players.iter().map(|p| p.defeats_by_kind).collect();
    dict.set_item("player_defeats_by_kind", array2(py, &by_kind)?)?;
    let positions: Vec<[f32; 3]> = players.iter().map(|p| p.position).collect();
    dict.set_item("player_position", array2(py, &positions)?)?;
    let basis: Vec<[[f32; 3]; 3]> = players
        .iter()
        .map(|p| core::array::from_fn(|row| core::array::from_fn(|col| p.basis[row * 3 + col])))
        .collect();
    dict.set_item("player_basis", array3(py, &basis)?)?;

    entities(py, &dict, "salmonid", &rows, |r| &r.salmonids)?;
    entities(py, &dict, "egg", &rows, |r| &r.eggs)?;
    let salmonids: Vec<Entity> = rows
        .iter()
        .filter_map(|r| r.salmonids.as_ref())
        .flatten()
        .copied()
        .collect();
    let forward: Vec<[f32; 3]> = salmonids.iter().map(|e| e.forward).collect();
    dict.set_item("salmonid_forward", array2(py, &forward)?)?;
    let aim: Vec<[f32; 3]> = salmonids.iter().map(|e| e.aim).collect();
    dict.set_item("salmonid_aim", array2(py, &aim)?)?;
    let steer: Vec<[f32; 3]> = salmonids.iter().map(|e| e.steer).collect();
    dict.set_item("salmonid_steer", array2(py, &steer)?)?;
    let route_faces: Vec<[i32; 2]> = salmonids.iter().map(|e| e.route_faces).collect();
    dict.set_item("salmonid_route_faces", array2(py, &route_faces)?)?;
    let hp_past: Vec<[i32; state::HP_RECEIVERS_PAST]> =
        salmonids.iter().map(|e| e.hp_past).collect();
    dict.set_item("salmonid_hp_past", array2(py, &hp_past)?)?;
    let hp_max_past: Vec<[i32; state::HP_RECEIVERS_PAST]> =
        salmonids.iter().map(|e| e.hp_max_past).collect();
    dict.set_item("salmonid_hp_max_past", array2(py, &hp_max_past)?)?;
    let state_time: Vec<f32> = salmonids.iter().map(|e| e.state_time).collect();
    dict.set_item("salmonid_state_time", state_time.into_pyarray(py))?;
    for (field, of) in [
        (
            "salmonid_behaviour_state",
            (|e| e.behaviour_state) as fn(&Entity) -> u8,
        ),
        ("salmonid_flags", |e| e.flags),
        ("salmonid_shots_left", |e| e.shots_left),
        ("salmonid_shots_right", |e| e.shots_right),
        ("salmonid_receivers", |e| e.receivers),
        ("salmonid_route_cursor", |e| e.route_cursor),
        ("salmonid_route_count", |e| e.route_count),
    ] {
        let values: Vec<u8> = salmonids.iter().map(of).collect();
        dict.set_item(field, values.into_pyarray(py))?;
    }
    for (field, of) in [
        ("salmonid_target", (|e| e.target) as fn(&Entity) -> i8),
        ("salmonid_sub_target", |e| e.sub_target),
    ] {
        let values: Vec<i8> = salmonids.iter().map(of).collect();
        dict.set_item(field, values.into_pyarray(py))?;
    }
    offsets(py, &dict, "attack", &rows, |r| &r.attacks)?;
    let attacks: Vec<Attack> = rows
        .iter()
        .filter_map(|r| r.attacks.as_ref())
        .flatten()
        .copied()
        .collect();
    macro_rules! attack_column {
        ($name:literal, $of:expr) => {
            let values: Vec<_> = attacks.iter().map($of).collect();
            dict.set_item($name, values.into_pyarray(py))?;
        };
    }
    attack_column!("attack_kind", |a| a.kind);
    attack_column!("attack_state", |a| a.state);
    attack_column!("attack_index", |a| a.index);
    attack_column!("attack_activation", |a| a.activation);
    attack_column!("attack_state_time", |a| a.state_time);
    attack_column!("attack_r", |a| a.r);
    attack_column!("attack_generation", |a| a.generation);
    for (name, of) in [
        (
            "attack_position",
            (|a| a.position) as fn(&Attack) -> [f32; 3],
        ),
        ("attack_a", |a| a.a),
        ("attack_b", |a| a.b),
    ] {
        let values: Vec<[f32; 3]> = attacks.iter().map(of).collect();
        dict.set_item(name, array2(py, &values)?)?;
    }
    Ok(dict)
}

/// The frame number (uint32, the low bits of `f`) of each frame of a video
/// file, from the `.frames.bin` file beside it
#[pyfunction]
fn read_video_frames(py: Python<'_>, video: PathBuf) -> PyResult<Bound<'_, PyAny>> {
    Ok(state::video_frames(&video)?.into_pyarray(py).into_any())
}

/// For each frame of a video file (`read_video_frames`), the index of the row of
/// the same picture among `rows_f` (`read_state`'s `f`), -1 when none (int64)
#[pyfunction]
fn rows_of_video_frames<'py>(
    py: Python<'py>,
    rows_f: PyReadonlyArray1<'py, u64>,
    numbers: PyReadonlyArray1<'py, u32>,
) -> PyResult<Bound<'py, PyAny>> {
    let rows: Vec<i64> =
        state::rows_of_video_frames(slice(&rows_f, "rows_f")?, slice(&numbers, "numbers")?)
            .into_iter()
            .map(|row| row.map_or(-1, |row| row as i64))
            .collect();
    Ok(rows.into_pyarray(py).into_any())
}

/// A session folder's `session.json`, checked and written back as JSON
#[pyfunction]
fn read_session(path: PathBuf) -> PyResult<String> {
    Ok(serde_json::to_string(&SessionInfo::read(&path)?).map_err(anyhow::Error::from)?)
}

/// JSON array of the labels of frames `first_frame ..` given the per-frame
/// `mask` [F], `buttons` bool [F, 22], `sticks` float32 [F, 4] and `gyro`
/// float32 [F, 3] of those frames
#[pyfunction]
fn frame_labels(
    mask: PyReadonlyArray1<'_, bool>,
    buttons: PyReadonlyArray2<'_, bool>,
    sticks: PyReadonlyArray2<'_, f32>,
    gyro: PyReadonlyArray2<'_, f32>,
    first_frame: u64,
) -> PyResult<String> {
    let actions = FrameActions {
        mask: slice(&mask, "mask")?.to_vec(),
        buttons: masks(&buttons, "buttons")?,
        sticks: rows(&sticks, "sticks")?,
        gyro: rows(&gyro, "gyro")?,
        ..FrameActions::default()
    };
    let mut labels = labels::frame_labels(&actions, 0..actions.mask.len());
    for label in &mut labels {
        label.frame += first_frame;
    }
    Ok(serde_json::to_string(&labels).map_err(anyhow::Error::from)?)
}

/// Write labels given as a JSON array, one object per line
#[pyfunction]
fn write_labels(path: PathBuf, labels: &str) -> PyResult<()> {
    let labels: Vec<Label> = serde_json::from_str(labels).map_err(anyhow::Error::from)?;
    Ok(labels::write_labels(&path, &labels)?)
}

/// A labels file as a JSON array
#[pyfunction]
fn read_labels(path: PathBuf) -> PyResult<String> {
    Ok(serde_json::to_string(&labels::read_labels(&path)?).map_err(anyhow::Error::from)?)
}

/// A calibration file as a JSON object (empty if the file is missing)
#[pyfunction]
fn read_calibration(path: PathBuf) -> PyResult<String> {
    Ok(serde_json::to_string(&read_calibrations(&path)?).map_err(anyhow::Error::from)?)
}

/// The delay to apply to a session in ms: set by hand, else its own when
/// confident, else its setup era's; None when nothing is known
#[pyfunction]
fn calibrated_delay_ms(path: PathBuf, session: &str) -> PyResult<Option<f64>> {
    Ok(read_calibrations(&path)?
        .get(session)
        .and_then(|c| c.applied_delay_ms()))
}

/// The applied delay as JSON (`video_delay_ms`, `source` and `interval_ms`),
/// or None when nothing is known
#[pyfunction]
fn calibrated_delay(path: PathBuf, session: &str) -> PyResult<Option<String>> {
    let applied = read_calibrations(&path)?
        .get(session)
        .and_then(|c| c.applied());
    Ok(applied
        .map(|a| serde_json::to_string(&a))
        .transpose()
        .map_err(anyhow::Error::from)?)
}

#[pymodule]
fn gameplay_data(m: &Bound<'_, PyModule>) -> PyResult<()> {
    m.add("BUTTON_NAMES", BUTTONS.map(|(name, _, _)| name))?;
    m.add("STICK_NAMES", STICK_NAMES)?;
    m.add("FRAME_SIZE", crate::frame::FRAME_SIZE)?;
    m.add("STATE_FILE", state::STATE_FILE)?;
    // The game's names, from the local tables (`crate::tables`); without them
    // the module has none of these
    if let Ok(t) = crate::tables::get() {
        m.add("SALMONID_KINDS", t.salmonid_kinds.to_vec())?;
        m.add("EGG_KINDS", t.egg_kinds.to_vec())?;
        m.add("EGG_STATES", t.egg_states.to_vec())?;
        m.add("STAGES", t.stages.to_vec())?;
        m.add("ATTACK_KINDS", t.attack_kinds.to_vec())?;
        m.add(
            "ATTACK_STATES",
            (0..t.attack_kinds.len() as u8)
                .map(|kind| t.attack_states(kind).to_vec())
                .collect::<Vec<Vec<&str>>>(),
        )?;
        m.add(
            "SALMONID_STATES",
            (0..t.salmonid_kinds.len() as u8)
                .map(|kind| {
                    t.salmonid_common_states
                        .iter()
                        .chain(t.salmonid_own_states(kind))
                        .copied()
                        .collect()
                })
                .collect::<Vec<Vec<&str>>>(),
        )?;
        m.add("MOTION_NAMES", t.motions.to_vec())?;
        m.add(
            "SQUID_MOTIONS",
            (0..t.motions.len() as u16)
                .filter(|motion| state::motion_is_squid(*motion))
                .collect::<Vec<u16>>(),
        )?;
    }
    m.add("ENTITY_BOMB_OUT", state::ENTITY_BOMB_OUT)?;
    m.add("UNKNOWN_I8", state::UNKNOWN_I8)?;
    m.add("FLAG_IN_JOB", state::FLAG_IN_JOB)?;
    m.add("FLAG_CAMERA", state::FLAG_CAMERA)?;
    m.add("FLAG_CAMERA_OFFSET", state::FLAG_CAMERA_OFFSET)?;
    m.add("UNKNOWN_U8", state::UNKNOWN_U8)?;
    m.add("UNKNOWN_I16", state::UNKNOWN_I16)?;
    m.add("UNKNOWN_U16", state::UNKNOWN_U16)?;
    m.add("UNKNOWN_I32", state::UNKNOWN_I32)?;
    m.add("UNKNOWN_U32", state::UNKNOWN_U32)?;
    m.add_function(wrap_pyfunction!(read_state, m)?)?;
    m.add_function(wrap_pyfunction!(read_video_frames, m)?)?;
    m.add_function(wrap_pyfunction!(rows_of_video_frames, m)?)?;
    m.add_function(wrap_pyfunction!(read_controller, m)?)?;
    m.add_function(wrap_pyfunction!(align_frames, m)?)?;
    m.add_function(wrap_pyfunction!(constant_rate_times, m)?)?;
    m.add_function(wrap_pyfunction!(variable_rate_times, m)?)?;
    m.add_function(wrap_pyfunction!(read_session, m)?)?;
    m.add_function(wrap_pyfunction!(frame_labels, m)?)?;
    m.add_function(wrap_pyfunction!(write_labels, m)?)?;
    m.add_function(wrap_pyfunction!(read_labels, m)?)?;
    m.add_function(wrap_pyfunction!(read_calibration, m)?)?;
    m.add_function(wrap_pyfunction!(calibrated_delay_ms, m)?)?;
    m.add_function(wrap_pyfunction!(calibrated_delay, m)?)?;
    Ok(())
}
