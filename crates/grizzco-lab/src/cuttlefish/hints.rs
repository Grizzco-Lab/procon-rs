//! The Salmon Run detector's boxes as hints for Cuttlefish's scene call
//! ([`cuttlefish::scene`]): AgentZero's `agentzero-detect-serve`, the Vision
//! app's `salmon` model ([`crate::vision::detector`]), given the very JPEGs
//! the chat sends, one `POST /detect/image` each, so its boxes are on the
//! frames the model sees.
//!
//! The detector is a network trained on a few hundred of our frames (mAP50
//! about 0.45: good on big Salmonids, weak on small ones and eggs), so its
//! boxes go to the scene call as hints with how well it detects
//! ([`detector_of`]: its checkpoint, mAP50 and the AP50 per class its
//! `/health` reports). Nothing is asked of it while a session is being
//! recorded (the GPU is the recording's), while it is down or busy with the
//! Vision app's run, or past [`BUDGET`]: the scene call works without it.

use crate::vision::detector::Service;
use cuttlefish::review::Frame;
use cuttlefish::scene::{Detected, Detector};
use serde_json::Value;
use std::time::Instant;

/// Lowest score of a box given as a hint
pub const MIN_SCORE: f32 = 0.4;

/// Frames the detector looks at at most, taken evenly from the chat's
pub const MAX_FRAMES: usize = 20;

/// How long the boxes may take in all: those that came by then go along
pub const BUDGET: core::time::Duration = core::time::Duration::from_secs(20);

/// The detector as the hint names it, from its `/health`: the checkpoint
/// served and the network it was trained from, its mAP50 and the AP50 per
/// class on its held-out frames
pub fn detector_of(health: &Value) -> Detector {
    let trained = &health["trained"];
    let network = trained["model"].as_str().map(|m| {
        if m.contains("dfine") {
            format!("D-FINE ({m})")
        } else {
            m.to_string()
        }
    });
    let name = [health["model"].as_str().map(String::from), network]
        .into_iter()
        .flatten()
        .collect::<Vec<_>>()
        .join(", ");
    let best = &trained["best"];
    Detector {
        name,
        map50: best["map50"].as_f64(),
        ap50: best["ap50"]
            .as_object()
            .map(|classes| {
                classes
                    .iter()
                    .filter_map(|(class, ap)| Some((class.clone(), ap.as_f64()?)))
                    .collect()
            })
            .unwrap_or_default(),
        min_score: f64::from(MIN_SCORE),
    }
}

/// At most `max` indices of `0..len`, evenly spread, the first and the last
/// among them
fn evenly(len: usize, max: usize) -> Vec<usize> {
    if len <= max {
        return (0..len).collect();
    }
    (0..max).map(|i| i * (len - 1) / (max - 1).max(1)).collect()
}

/// The detector's boxes on `frames` (at most [`MAX_FRAMES`] of them, within
/// [`BUDGET`]) and the detector, when it answers; `None` while `recording`
/// names a session being recorded, while it is down or busy, or when it gave
/// nothing. What fails is logged.
pub fn detections(
    service: &Service,
    frames: &[Frame],
    recording: Option<String>,
) -> Option<(Vec<Detected>, Detector)> {
    if let Some(session) = recording {
        log::info!("No detector hints for the scene: session {session} is being recorded");
        return None;
    }
    let status = service.status();
    if status["ok"] != true {
        log::debug!(
            "No detector hints for the scene: {}",
            status["error"].as_str().unwrap_or("it does not answer")
        );
        return None;
    }
    let health = &status["health"];
    if health["busy"] == true {
        log::info!("No detector hints for the scene: the detector is busy");
        return None;
    }
    let started = Instant::now();
    let mut found = Vec::new();
    for i in evenly(frames.len(), MAX_FRAMES) {
        if started.elapsed() > BUDGET {
            log::info!(
                "The detector looked at {} of the frames in {:.0} s; the rest go without boxes",
                found.len(),
                BUDGET.as_secs_f64()
            );
            break;
        }
        let frame = &frames[i];
        match service.detect_image(&frame.jpeg, MIN_SCORE) {
            Ok(boxes) => found.push(Detected {
                t_s: frame.t_s,
                boxes,
            }),
            Err(e) => {
                log::warn!("No more detector hints for the scene: {e:#}");
                break;
            }
        }
    }
    let boxes: usize = found.iter().map(|d| d.boxes.len()).sum();
    log::info!(
        "The detector found {boxes} boxes on {} frames in {} ms",
        found.len(),
        started.elapsed().as_millis()
    );
    (!found.is_empty()).then(|| (found, detector_of(health)))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn the_detector_is_named_with_how_well_it_detects() {
        let health = json!({
            "ok": true, "model": "runs/detect/best", "loaded": true, "device": "cuda",
            "trained": {"model": "ustc-community/dfine-xlarge-obj2coco",
                        "best": {"epoch": 40, "map50": 0.4520167460524183,
                                 "ap50": {"flipper_flopper": 0.4908, "smallfry": 0.0}}},
            "busy": false
        });
        let d = detector_of(&health);
        assert_eq!(
            d.name,
            "runs/detect/best, D-FINE (ustc-community/dfine-xlarge-obj2coco)"
        );
        assert_eq!(d.map50, Some(0.4520167460524183));
        assert_eq!(d.ap50["flipper_flopper"], 0.4908);
        assert_eq!(d.ap50.len(), 2);
        assert_eq!(d.min_score, f64::from(MIN_SCORE));
        // A service that says little still names something
        let bare = detector_of(&json!({"model": "runs/detect/best"}));
        assert_eq!(bare.name, "runs/detect/best");
        assert_eq!(bare.map50, None);
        assert!(bare.ap50.is_empty());
    }

    #[test]
    fn frames_are_taken_evenly() {
        assert_eq!(evenly(3, 20), [0, 1, 2]);
        let picked = evenly(60, MAX_FRAMES);
        assert_eq!(picked.len(), MAX_FRAMES);
        assert_eq!((picked[0], picked[MAX_FRAMES - 1]), (0, 59));
        assert!(picked.windows(2).all(|p| p[0] < p[1]));
        assert!(evenly(0, 20).is_empty());
    }

    #[test]
    fn no_hints_while_recording_or_without_the_detector() {
        let frames = [Frame {
            t_s: 1.0,
            jpeg: vec![0xff, 0xd8],
        }];
        let settings = crate::vision::detector::Settings {
            // Nothing listens there
            url: "http://127.0.0.1:9".to_string(),
            command: Vec::new(),
            dir: std::path::PathBuf::from("/nonexistent"),
        };
        let service = Service::new(settings);
        assert!(detections(&service, &frames, Some("2026-10-20_01-00-00".into())).is_none());
        assert!(detections(&service, &frames, None).is_none());
    }
}
