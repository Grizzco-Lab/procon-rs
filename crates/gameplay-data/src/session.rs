//! `session.json`: what a session folder holds and how to line it up.
//!
//! Frame `n` of a segment was captured at `start_unix_ms + n * 1000 / fps`
//! on the host clock. Older sessions lack `video.fps` and `video.height`
//! and have variable-rate video; newer ones may add `game_settings`,
//! `video.audio`, per segment with sound, `audio_start_unix_ms`, per
//! segment `capture` (the capture card's frames skipped or dropped while it
//! was recorded, [`CaptureInfo`]), and `markers` (spans labelled by hand: a
//! technique practised, play with a Salmon Run weapon or a special). Fields
//! that are absent stay absent when written back.

use alloc::string::String;
use alloc::vec::Vec;
use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};
use std::path::Path;

/// Name of the description file in a session folder
pub const SESSION_FILE: &str = "session.json";

/// A session's description
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct SessionInfo {
    /// Host Unix ms when recording started
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub started_at_unix_ms: Option<u64>,
    /// Host Unix ms when recording stopped
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub stopped_at_unix_ms: Option<u64>,
    /// The game's controller settings during the session
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub game_settings: Option<GameSettings>,
    /// The controller proxy the reports came from
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub proxy: Option<ProxyInfo>,
    /// The controller log
    pub controller: ControllerInfo,
    /// The video files
    pub video: VideoInfo,
    /// Spans labelled by hand, in the order they were made
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub markers: Vec<Marker>,
}

/// [`Marker::kind`] of a technique practised, such as a squid roll, an egg
/// throw or a Splat Bomb thrown
pub const MARKER_TECHNIQUE: &str = "technique";

/// [`Marker::kind`] of play with a Salmon Run weapon (Grizzco's included),
/// every use of it in the span
pub const MARKER_WEAPON: &str = "weapon";

/// [`Marker::kind`] of a Salmon Run special used in the span
pub const MARKER_SPECIAL: &str = "special";

/// The kinds a [`Marker`] may have
pub const MARKER_KINDS: [&str; 3] = [MARKER_TECHNIQUE, MARKER_WEAPON, MARKER_SPECIAL];

/// A span of a session labelled by hand
///
/// Times are host Unix ms, the clock of the controller frames: the span
/// covers the input from `t_start_ms` to `t_end_ms`, which the video shows
/// `video_delay_ms` later.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Marker {
    /// What the span holds, one of [`MARKER_KINDS`]
    pub kind: String,
    /// Its name as the Techniques panel lists it, such as `Squid roll` or
    /// `Splattershot`
    pub label: String,
    /// The Pedia (glossary) term id of what it marks, if it has one
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub term: Option<String>,
    /// What it marks by id, so examples can be counted per item: a
    /// technique's id in the Techniques panel's list (`squid-roll`), or
    /// Lean's internal key of the Salmon Run weapon or special
    /// (`Shooter_Normal_Coop`, `SpJetpack_Coop`); older markers and
    /// techniques added by hand have none, and go by `label`
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub item: Option<String>,
    /// Host Unix ms where the span starts
    pub t_start_ms: u64,
    /// Host Unix ms where the span ends
    pub t_end_ms: u64,
    /// Host Unix ms when the marker was made
    pub created_ms: u64,
}

/// Splatoon 3's controller settings, which scale gyro and stick input into
/// camera rotation
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct GameSettings {
    /// Motion (gyro) aiming is on
    pub motion_controls: bool,
    /// Motion sensitivity, -5 to +5 in steps of 0.5
    pub motion_sensitivity: f32,
    /// Right stick sensitivity, -5 to +5 in steps of 0.5
    pub stick_sensitivity: f32,
    /// Vertical aiming is inverted
    pub invert_y: bool,
    /// Horizontal aiming is inverted
    pub invert_x: bool,
}

/// The controller proxy
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ProxyInfo {
    /// Address the lab connected to
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub address: Option<String>,
    /// Smallest `host_now - proxy_timestamp` seen: network latency plus the
    /// clock difference
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub clock_offset_ms: Option<i64>,
}

/// The controller log
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ControllerInfo {
    /// File name in the session folder
    pub file: String,
    /// Record size, 80
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub frame_size: Option<u32>,
    /// Records written
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub frames: Option<u64>,
    /// Reports the lab saw missing from the sequence
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub dropped: Option<u64>,
}

/// The video recording
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct VideoInfo {
    /// Capture input, such as `/dev/video0` or `screen`
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub input: Option<String>,
    /// Recorded height; the width follows 16:9
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub height: Option<u32>,
    /// Constant frame rate; absent in older, variable-rate sessions
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fps: Option<u32>,
    /// The sound track's format, for segments that have one
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub audio: Option<AudioInfo>,
    /// One video file per stretch between pauses
    pub segments: Vec<SegmentInfo>,
}

/// Format of the sound tracks
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct AudioInfo {
    /// Codec name, such as `opus`
    pub codec: String,
    /// Samples per second
    pub sample_rate: u32,
    /// Channel count
    pub channels: u32,
}

/// One video file
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct SegmentInfo {
    /// File name in the session folder
    pub file: String,
    /// Host Unix ms of the first frame; absent if no frame was recorded
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub start_unix_ms: Option<u64>,
    /// Host Unix ms of the sound track's first sample, if the file has one;
    /// the track starts with the first frame
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub audio_start_unix_ms: Option<u64>,
    /// The capture card's frames while the file was recorded; absent in
    /// older sessions and when the lab did not read the card itself
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub capture: Option<CaptureInfo>,
    /// Capture slots (at the capture rate, before the file's own) holding a
    /// later frame than their own: the recording's encoder fell behind, and
    /// the frames after filled the slots, so frame `n` still came `n / fps`
    /// seconds after the first. Absent when there were none, and in sessions
    /// before this was kept, whose encoder skipped such frames instead, every
    /// later frame then sitting a slot early (the lab's log said how many)
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub repeated: Option<u64>,
}

/// The capture card's frames while a file was recorded, as the lab counted
/// them reading the card itself. A frame skipped or dropped is not in the
/// file: the frame before stands in for it, so the file keeps its constant
/// rate and its timing.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct CaptureInfo {
    /// Frames the card's driver handed over, at the capture rate (not the
    /// file's)
    pub frames: u64,
    /// Of those, corrupted or short ones, skipped
    pub corrupted: u64,
    /// Frames the driver dropped: gaps in its sequence numbers
    pub dropped: u64,
}

impl CaptureInfo {
    /// Frames lost: skipped or dropped
    pub fn lost(&self) -> u64 {
        self.corrupted + self.dropped
    }
}

impl SegmentInfo {
    /// Whether the file has a sound track
    pub fn has_audio(&self) -> bool {
        self.audio_start_unix_ms.is_some()
    }
}

impl SessionInfo {
    /// Read the `session.json` of a session folder
    pub fn read(dir: &Path) -> Result<Self> {
        let path = dir.join(SESSION_FILE);
        let text = std::fs::read_to_string(&path)
            .with_context(|| format!("cannot read {}", path.display()))?;
        serde_json::from_str(&text).with_context(|| format!("cannot parse {}", path.display()))
    }
}

/// Replace the markers in the `session.json` of a session folder, keeping
/// every other field as it is
pub fn write_markers(dir: &Path, markers: &[Marker]) -> Result<()> {
    let path = dir.join(SESSION_FILE);
    let text = std::fs::read_to_string(&path)
        .with_context(|| format!("cannot read {}", path.display()))?;
    let mut info: serde_json::Value =
        serde_json::from_str(&text).with_context(|| format!("cannot parse {}", path.display()))?;
    let object = info
        .as_object_mut()
        .with_context(|| format!("{} is not an object", path.display()))?;
    if markers.is_empty() {
        object.remove("markers");
    } else {
        object.insert("markers".into(), serde_json::to_value(markers)?);
    }
    write_atomic(&path, &serde_json::to_string_pretty(&info)?)
}

/// Write `text` to `path` through a file next to it and a rename, so a
/// reader never sees half of it
pub fn write_atomic(path: &Path, text: &str) -> Result<()> {
    let temp = path.with_extension("json.tmp");
    std::fs::write(&temp, text).with_context(|| format!("cannot write {}", temp.display()))?;
    std::fs::rename(&temp, path).with_context(|| format!("cannot write {}", path.display()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn current_format() {
        let text = r#"{"controller": {"dropped": 0, "file": "controller.bin", "frame_size": 80, "frames": 0},
            "game_settings": {"invert_x": false, "invert_y": true, "motion_controls": true,
                              "motion_sensitivity": 1.5, "stick_sensitivity": -0.5},
            "proxy": {"address": "127.0.0.1:7397", "clock_offset_ms": -2},
            "started_at_unix_ms": 1790369541466, "stopped_at_unix_ms": 1790369546477,
            "video": {"audio": {"channels": 2, "codec": "opus", "sample_rate": 48000},
                      "fps": 30, "height": 720, "input": "/dev/video0",
                      "segments": [{"audio_start_unix_ms": 1790369541479, "file": "video-01.mkv",
                                    "start_unix_ms": 1790369541479,
                                    "capture": {"frames": 300, "corrupted": 2, "dropped": 1}}]}}"#;
        let info: SessionInfo = serde_json::from_str(text).unwrap();
        assert_eq!(info.video.fps, Some(30));
        assert_eq!(info.proxy.as_ref().unwrap().clock_offset_ms, Some(-2));
        assert!(info.video.segments[0].has_audio());
        let capture = info.video.segments[0].capture.unwrap();
        assert_eq!((capture.frames, capture.lost()), (300, 3));
        assert_eq!(info.game_settings.as_ref().unwrap().stick_sensitivity, -0.5);
        let again: SessionInfo =
            serde_json::from_str(&serde_json::to_string(&info).unwrap()).unwrap();
        assert_eq!(again, info);
    }

    #[test]
    fn older_format() {
        let text = r#"{"controller": {"dropped": 0, "file": "controller.bin", "frame_size": 80, "frames": 1486},
            "proxy": {"address": "192.168.1.10:7331", "clock_offset_ms": 14},
            "started_at_unix_ms": 1790318208330, "stopped_at_unix_ms": 1790318229741,
            "video": {"input": "/dev/video0",
                      "segments": [{"file": "video-01.mkv", "start_unix_ms": 1790318210540}]}}"#;
        let info: SessionInfo = serde_json::from_str(text).unwrap();
        assert_eq!(info.video.fps, None);
        assert!(info.game_settings.is_none());
        assert!(!info.video.segments[0].has_audio());
        assert_eq!(info.video.segments[0].capture, None);
        assert!(info.markers.is_empty());
        let written = serde_json::to_string(&info).unwrap();
        assert!(!written.contains("fps") && !written.contains("audio"));
        assert!(!written.contains("markers") && !written.contains("capture"));
    }

    const WITH_MARKERS: &str = r#"{"controller": {"file": "controller.bin", "frames": 900},
        "started_at_unix_ms": 1790369541466, "stopped_at_unix_ms": 1790369571466,
        "video": {"fps": 30, "height": 720, "input": "screen",
                  "segments": [{"file": "video-01.mkv", "start_unix_ms": 1790369541479}]},
        "markers": [
          {"kind": "technique", "label": "Squid roll", "term": "squid-roll",
           "t_start_ms": 1790369545000, "t_end_ms": 1790369547500, "created_ms": 1790369547500},
          {"kind": "technique", "label": "Fast wall climb",
           "t_start_ms": 1790369550000, "t_end_ms": 1790369555000, "created_ms": 1790369560000},
          {"kind": "weapon", "label": "Splattershot", "term": "splattershot",
           "item": "Shooter_Normal_Coop",
           "t_start_ms": 1790369556000, "t_end_ms": 1790369570000, "created_ms": 1790369570000}]}"#;

    #[test]
    fn markers_round_trip() {
        let info: SessionInfo = serde_json::from_str(WITH_MARKERS).unwrap();
        assert_eq!(info.markers.len(), 3);
        let roll = &info.markers[0];
        assert_eq!(roll.kind, MARKER_TECHNIQUE);
        assert_eq!(roll.term.as_deref(), Some("squid-roll"));
        assert_eq!(roll.t_end_ms - roll.t_start_ms, 2500);
        // Markers made before items had ids have none
        assert_eq!(roll.item, None);
        assert_eq!(info.markers[1].term, None);
        let weapon = &info.markers[2];
        assert_eq!(weapon.kind, MARKER_WEAPON);
        assert_eq!(weapon.item.as_deref(), Some("Shooter_Normal_Coop"));
        assert!(MARKER_KINDS.contains(&weapon.kind.as_str()));
        let written = serde_json::to_string(&info).unwrap();
        // A marker without a term or an item leaves it out
        assert_eq!(written.matches("\"term\"").count(), 2);
        assert_eq!(written.matches("\"item\"").count(), 1);
        let again: SessionInfo = serde_json::from_str(&written).unwrap();
        assert_eq!(again, info);
    }

    #[test]
    fn write_markers_keeps_the_rest() {
        let dir =
            std::env::temp_dir().join(format!("gameplay-data-markers-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        // A field the model does not know stays in the file
        let text = WITH_MARKERS.replacen('{', r#"{"note": "kept","#, 1);
        std::fs::write(dir.join(SESSION_FILE), text).unwrap();
        let mut markers = SessionInfo::read(&dir).unwrap().markers;
        markers.remove(0);
        write_markers(&dir, &markers).unwrap();
        let info = SessionInfo::read(&dir).unwrap();
        assert_eq!(info.markers, markers);
        assert_eq!(info.video.fps, Some(30));
        let raw = std::fs::read_to_string(dir.join(SESSION_FILE)).unwrap();
        assert!(raw.contains("\"note\": \"kept\""));
        write_markers(&dir, &[]).unwrap();
        let raw = std::fs::read_to_string(dir.join(SESSION_FILE)).unwrap();
        assert!(!raw.contains("markers"));
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
