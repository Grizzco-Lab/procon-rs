//! Grizzco Lab's dashboard server: the page with every app, the live
//! controller view and video preview, and each app's routes
//!
//! - `GET /favicon.ico`: the brand's icon (`web/icons/brand-small.svg`); unknown
//!   paths answer 404, known ones asked with another method 405
//! - `GET /` and every app path (`/studio`, `/inspect/...`, `/cuttlefish/...`,
//!   `/vision/...`, `/predictor/...`, `/pipeline`, `/catalog/...`, see [`APPS`]): the page,
//!   which shows the app its path names; `/style.css`, `/app.js`, `/controller3d.js`,
//!   `/inspect.js`, `/techniques.js`, `/sketch.js`, `/label.js`, `/session-reward.js`, `/cuttlefish.js`, `/knowledge.js`,
//!   `/translate.js`, `/source.js`, `/scene.js`, `/pedia.js`, `/stages.js`, `/vision.js`,
//!   `/predictor.js`, `/pipeline.js`, `/catalog.js`, `/i18n.js`, `/i18n-zh.js`:
//!   the page, embedded from `web/`
//! - `GET /ws`: WebSocket pushing `{"type":"state"}` text for every input
//!   report, `{"type":"status"}` text twice a second (with the Proxmox
//!   pool's `storage` while it runs low, see [`Pipeline::storage_alert`]),
//!   and the video preview as binary fragmented-MP4 messages (an init
//!   segment, then one per frame)
//! - `POST /api/command`: a [`Command`] such as `{"action":"start"}`, answered
//!   with `{"recorder": ..., "replay": ..., "techniques": ...}` or
//!   `{"error": "..."}`
//! - `POST /api/studio/orders`: a sentence for the playing bot
//!   (`{"said": "..."}`), or its reward table set by hand
//!   (`{"table": {"egg": 2}, "seconds": 30}`), answered with the order sent,
//!   or `422` with what was not understood; `GET`: the order there is and the
//!   bot's answers, see [`crate::studio::orders`]
//! - `GET /api/inspect/...`: the Inkspector app's data, see [`crate::inspect`];
//!   errors are `400` with `{"error": "..."}`, and `202` while the sessions
//!   have no listing yet (no index, and their first reading under way: ask
//!   again); `/api/inspect/follow/...`:
//!   Follow in its labeling mode, see [`crate::inspect::follow`]
//! - `/api/cuttlefish/...`: the Cuttlefish app's reviews, videos and
//!   knowledge, see [`crate::cuttlefish`] and [`crate::cuttlefish::knowledge`]
//! - `/api/vision/...`: the Vision app's runs and results, see
//!   [`crate::vision`]
//! - `/api/predictor/...`: the Predictor app's runs and predictions, see
//!   [`crate::predictor`]; `/api/predictor/online/...`: its online mode,
//!   AgentZero's policy frame by frame, see [`crate::predictor::online`],
//!   whose actions also go to `/ws` as `{"type":"agent"}` text
//! - `/api/pipeline/...`: the Pipeline app's GPU samples and experiment
//!   queue, see [`crate::pipeline`]
//! - `/api/catalog/...`: the Catalog app's pages, a folder of the user's own,
//!   see [`crate::catalog`]

use crate::catalog;
use crate::config::WebConfig;
use crate::cuttlefish::{self, Cuttlefish};
use crate::exit;
use crate::inspect::Inspector;
use crate::inspect::follow::{self, Follow};
use crate::pipeline::{self, Pipeline};
use crate::predictor::online::{self, Online};
use crate::predictor::{self, Predictor};
use crate::studio::motion::Orientation;
use crate::studio::orders::{Heard, Table};
use crate::studio::parser::ProConParser;
use crate::studio::stage_pictures::{Answer, StagePictures};
use crate::studio::video::{ChunkKind, PreviewChunk, PreviewViewer};
use crate::studio::{Command, Studio};
use crate::vision::{self, Vision};
use alloc::collections::VecDeque;
use alloc::ffi::CString;
use alloc::sync::Arc;
use anyhow::Result;
use core::sync::atomic::Ordering;
use core::time::Duration;
use futures_util::{SinkExt, StreamExt};
use gameplay_data::tables::data_dir;
use procon_core::dump::{Dumper, Frame};
use serde_json::{Value, json};
use std::collections::HashMap;
use std::os::unix::ffi::OsStrExt;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::Instant;
use tokio::sync::{broadcast, watch};
use warp::Filter;
use warp::http::StatusCode;
use warp::ws::{Message, WebSocket};

/// What the Studio's Orders panel sends
#[derive(serde::Deserialize)]
#[serde(untagged)]
enum Said {
    Sentence {
        said: String,
    },
    /// The reward table set by hand, for so many seconds or until the next order
    Table {
        table: Table,
        seconds: Option<u32>,
    },
}

/// Dumper that publishes parsed input reports to dashboard clients
#[derive(Clone, Default)]
pub struct LiveFeed {
    /// Latest controller state as JSON
    state: watch::Sender<String>,
    /// Pose for Splatoon mode; tracked on every report, watched or not
    orientation: Orientation,
}

impl LiveFeed {
    pub fn new() -> Self {
        Self::default()
    }
}

impl Dumper for LiveFeed {
    fn dump(&mut self, frame: &Frame) -> Result<()> {
        let data = frame.payload();
        if data.first() != Some(&0x30) {
            return Ok(());
        }
        let Ok(state) = ProConParser::parse_input_report(data) else {
            return Ok(());
        };
        self.orientation.update(&state, frame.timestamp_ms);

        // Skip serializing while no browser is watching
        if self.state.receiver_count() > 0 {
            let message = json!({
                "type": "state",
                "state": state,
                "orientation": self.orientation.quaternion(),
            });
            self.state.send_replace(message.to_string());
        }
        Ok(())
    }

    fn flush(&mut self) -> Result<()> {
        Ok(())
    }
}

/// Serve the dashboard on all interfaces
#[allow(clippy::too_many_arguments)]
pub async fn serve(
    feed: LiveFeed,
    studio: Arc<Studio>,
    inspector: Arc<Inspector>,
    cuttlefish: Arc<Cuttlefish>,
    vision: Arc<Vision>,
    predictor: Arc<Predictor>,
    online: Arc<Online>,
    follow: Arc<Follow>,
    pipeline: Arc<Pipeline>,
    web: &WebConfig,
) {
    let port = web.port;
    let status = watch::Sender::new(String::new());
    let sessions = Arc::new(Mutex::new(Sessions::default()));
    let (watched, watching) = (Arc::clone(&studio), Arc::clone(&sessions));
    std::thread::spawn(move || watch_sessions(&watched, &watching));
    tokio::spawn(publish_status(
        Arc::clone(&studio),
        Arc::clone(&pipeline),
        sessions,
        status.clone(),
    ));

    let index = warp::path::end().and(warp::get()).map(page);
    // The page again under every app path, after the asset and API routes;
    // other paths never get the page
    let app_pages = warp::path::param::<String>()
        .and(warp::path::tail())
        .and_then(|app: String, _: warp::path::Tail| async move {
            if APPS.contains(&app.as_str()) {
                Ok(page())
            } else {
                Err(warp::reject::not_found())
            }
        })
        .and(warp::get());
    let style = warp::path!("style.css")
        .and(warp::get())
        .map(|| asset(include_str!("../web/style.css"), "text/css; charset=utf-8"));
    let script = warp::path!("app.js").and(warp::get()).map(|| {
        asset(
            include_str!("../web/app.js"),
            "text/javascript; charset=utf-8",
        )
    });
    // The brand's icon, for browsers that ask without reading the page's link
    let favicon = warp::path!("favicon.ico").and(warp::get()).map(|| {
        let icon = ICONS
            .get_file("brand-small.svg")
            .map_or(&[][..], |f| f.contents());
        warp::reply::with_header(icon, "content-type", "image/svg+xml")
    });
    let model = warp::path!("controller3d.js").and(warp::get()).map(|| {
        asset(
            include_str!("../web/controller3d.js"),
            "text/javascript; charset=utf-8",
        )
    });
    let inspect_script = warp::path!("inspect.js").and(warp::get()).map(|| {
        asset(
            include_str!("../web/inspect.js"),
            "text/javascript; charset=utf-8",
        )
    });

    // The technique markers, the drawing layer, the shared video player, the
    // stage map links, the Inkspector's labeling mode, the Cuttlefish app with its knowledge,
    // translate and Pedia views, its source popover and its scenes, the Vision app, the
    // Predictor, the Pipeline, the Catalog and the page's dictionaries
    let scripts = warp::path!(String).and_then(|name: String| async move {
        let body = match name.as_str() {
            "techniques.js" => include_str!("../web/techniques.js"),
            "sound.js" => include_str!("../web/sound.js"),
            "sketch.js" => include_str!("../web/sketch.js"),
            "player.js" => include_str!("../web/player.js"),
            "stages.js" => include_str!("../web/stages.js"),
            "label.js" => include_str!("../web/label.js"),
            "session-reward.js" => include_str!("../web/session-reward.js"),
            "cuttlefish.js" => include_str!("../web/cuttlefish.js"),
            "knowledge.js" => include_str!("../web/knowledge.js"),
            "translate.js" => include_str!("../web/translate.js"),
            "source.js" => include_str!("../web/source.js"),
            "scene.js" => include_str!("../web/scene.js"),
            "pedia.js" => include_str!("../web/pedia.js"),
            "vision.js" => include_str!("../web/vision.js"),
            "predictor.js" => include_str!("../web/predictor.js"),
            "pipeline.js" => include_str!("../web/pipeline.js"),
            "catalog.js" => include_str!("../web/catalog.js"),
            "game-map.js" => include_str!("../web/game-map.js"),
            "orders.js" => include_str!("../web/orders.js"),
            "job-setup.js" => include_str!("../web/job-setup.js"),
            "rl-live.js" => include_str!("../web/rl-live.js"),
            "i18n.js" => include_str!("../web/i18n.js"),
            "i18n-zh.js" => include_str!("../web/i18n-zh.js"),
            "demo-questions.js" => include_str!("../web/demo-questions.js"),
            _ => return Err(warp::reject::not_found()),
        };
        Ok(asset(body, "text/javascript; charset=utf-8"))
    });

    // The icon set with its gallery (`/icons/`), and the artwork, theme and
    // font of the Salmon Run theme (`/art/`)
    let icons = embedded_dir("icons", &ICONS).and(warp::get());
    let art = embedded_dir("art", &ART).and(warp::get());

    // The Studio's map: the latest row, kept in memory, and the page's asking
    // is what keeps it being read
    let map_studio = Arc::clone(&studio);
    let game_map = warp::path!("api" / "studio" / "game-state")
        .and(warp::get())
        .and_then(move || {
            let view = map_studio.game_state.watch();
            async move {
                view.map(|view| warp::reply::json(&view))
                    .ok_or_else(warp::reject::not_found)
            }
        });

    // Orders to the bot: a sentence is read and sent, the state is the order
    // there is with the bot's answers; 404 when no file is named for them
    let say_orders = studio.orders.clone();
    let say = warp::path!("api" / "studio" / "orders")
        .and(warp::post())
        .and(warp::body::content_length_limit(4096))
        .and(warp::body::json())
        .and_then(move |said: Said| {
            let orders = say_orders.clone();
            async move {
                let orders = orders.ok_or_else(warp::reject::not_found)?;
                // The model may take its seconds
                let heard = exit::blocking("POST /api/studio/orders", move || match said {
                    Said::Sentence { said } => orders.say(&said),
                    Said::Table { table, seconds } => orders.set(table, seconds),
                })
                .await;
                let (status, reply) = match heard {
                    Ok(Ok(Heard::Sent { order, by })) => {
                        (StatusCode::OK, json!({ "order": order, "by": by }))
                    }
                    Ok(Ok(Heard::Unclear { left, why, silent })) => (
                        StatusCode::UNPROCESSABLE_ENTITY,
                        json!({ "unclear": left, "why": why, "silent": silent }),
                    ),
                    Ok(Ok(Heard::Overtaken)) => {
                        (StatusCode::CONFLICT, json!({ "overtaken": true }))
                    }
                    Ok(Err(e)) => {
                        log::warn!("An order was not sent: {e:#}");
                        let error = json!({ "error": format!("{e:#}") });
                        (StatusCode::BAD_REQUEST, error)
                    }
                    Err(e) => {
                        let error = json!({ "error": e.to_string() });
                        (StatusCode::INTERNAL_SERVER_ERROR, error)
                    }
                };
                Ok::<_, warp::Rejection>(warp::reply::with_status(
                    warp::reply::json(&reply),
                    status,
                ))
            }
        });
    let orders_studio = Arc::clone(&studio);
    let orders = warp::path!("api" / "studio" / "orders")
        .and(warp::get())
        .and_then(move || {
            let orders = orders_studio.orders.clone();
            async move {
                let orders = orders.ok_or_else(warp::reject::not_found)?;
                exit::blocking("GET /api/studio/orders", move || orders.state())
                    .await
                    .map(|state| warp::reply::json(&state))
                    .map_err(|_| warp::reject::not_found())
            }
        });

    // The Game map's ink, read while a page asks; 404 without a texture socket
    let ink_studio = Arc::clone(&studio);
    let ink_map = warp::path!("api" / "studio" / "ink")
        .and(warp::get())
        .and(warp::query::<HashMap<String, String>>())
        .and_then(move |query: HashMap<String, String>| {
            let since = query.get("since").and_then(|f| f.parse().ok());
            let view = ink_studio.ink.as_ref().map(|ink| ink.view(since));
            async move {
                view.map(|view| warp::reply::json(&view))
                    .ok_or_else(warp::reject::not_found)
            }
        });

    // The Game map's stage maps and icons, from the local cache: 202 while being
    // fetched. A map is a stranger's SVG, so it may never run as a page here.
    let stage_pictures = StagePictures::in_cache(studio.stage_pictures.as_deref());
    let stage_picture = warp::path!("api" / "studio" / "stage-picture")
        .and(warp::get())
        .and(warp::query::<HashMap<String, String>>())
        .and_then(move |query: HashMap<String, String>| {
            let pictures = stage_pictures.clone();
            async move {
                let path = query.get("path").cloned().unwrap_or_default();
                let answer =
                    exit::blocking("GET /api/studio/stage-picture", move || pictures.ask(&path))
                        .await;
                let builder = warp::http::Response::builder();
                let reply = match answer {
                    Ok(Answer::Picture(body, media)) => builder
                        .header("content-type", media)
                        .header("cache-control", "private, max-age=86400")
                        .header("x-content-type-options", "nosniff")
                        .header(
                            "content-security-policy",
                            "sandbox; default-src 'none'; style-src 'unsafe-inline'; img-src data:",
                        )
                        .body(body),
                    Ok(Answer::Wait) => builder.status(202).body(Vec::new()),
                    Ok(Answer::Unknown | Answer::NoSource) => builder.status(404).body(Vec::new()),
                    Ok(Answer::Failed) | Err(_) => builder.status(502).body(Vec::new()),
                };
                Ok::<_, warp::Rejection>(reply.expect("valid response"))
            }
        });

    // A running RL job's `live.json`, as it is on disk: 204 when there is none
    // now or none is configured, which needs no thread
    let rl_live_file = studio.rl_live.clone();
    let rl_live = warp::path!("api" / "studio" / "rl-live")
        .and(warp::get())
        .and_then(move || live_file("GET /api/studio/rl-live", rl_live_file.clone()));
    // A playing bot's predictions, the same way
    let bot_live_file = studio.bot_live.clone();
    let bot_live = warp::path!("api" / "studio" / "bot-live")
        .and(warp::get())
        .and_then(move || live_file("GET /api/studio/bot-live", bot_live_file.clone()));

    let delay_inspector = Arc::clone(&inspector);
    let objects_inspector = Arc::clone(&inspector);
    let markers_inspector = Arc::clone(&inspector);
    let reward_inspector = Arc::clone(&inspector);
    // Inkspector data reads files and runs ffmpeg; keep that off the async workers
    let inspect = warp::path!("api" / "inspect" / String)
        .and(warp::get())
        .and(warp::query::<HashMap<String, String>>())
        .and(warp::header::optional::<String>("range"))
        .and_then(
            move |endpoint: String, query: HashMap<String, String>, range: Option<String>| {
                let inspector = Arc::clone(&inspector);
                let what = exit::request("GET", &format!("/api/inspect/{endpoint}"), &query);
                async move {
                    let result = exit::blocking(what, move || {
                        inspector.handle(&endpoint, &query, range.as_deref())
                    })
                    .await;
                    let reply = match result {
                        Ok(Ok(reply)) => {
                            let builder = warp::http::Response::builder()
                                .status(reply.status)
                                .header("content-type", reply.content_type)
                                .header("accept-ranges", "bytes");
                            match reply.content_range {
                                Some(range) => builder.header("content-range", range),
                                None => builder,
                            }
                            .body(reply.body)
                        }
                        Ok(Err(e)) => warp::http::Response::builder()
                            .status(StatusCode::BAD_REQUEST)
                            .header("content-type", "application/json")
                            .body(
                                json!({ "error": format!("{e:#}") })
                                    .to_string()
                                    .into_bytes(),
                            ),
                        Err(e) => warp::http::Response::builder()
                            .status(StatusCode::INTERNAL_SERVER_ERROR)
                            .body(e.to_string().into_bytes()),
                    };
                    Ok::<_, core::convert::Infallible>(reply.unwrap())
                }
            },
        );

    // A session's delay set by hand, written to the calibration file
    let delay = warp::path!("api" / "inspect" / "delay")
        .and(warp::post())
        .and(warp::body::content_length_limit(1024))
        .and(warp::body::json())
        .map(move |body: Value| {
            let session = body["s"].as_str().unwrap_or_default().to_string();
            let delay_ms = if body["remove"] == true {
                None
            } else {
                body["video_delay_ms"].as_f64()
            };
            let result = if delay_ms.is_none() && body["remove"] != true {
                Err(anyhow::anyhow!("give video_delay_ms or remove"))
            } else {
                let _busy = exit::Busy::new("POST /api/inspect/delay");
                tokio::task::block_in_place(|| delay_inspector.set_delay(&session, delay_ms))
            };
            match result {
                Ok(calibration) => {
                    warp::reply::with_status(warp::reply::json(&calibration), StatusCode::OK)
                }
                Err(e) => warp::reply::with_status(
                    warp::reply::json(&json!({ "error": format!("{e:#}") })),
                    StatusCode::BAD_REQUEST,
                ),
            }
        });

    // A frame's object labels, from the Inkspector's labeling mode
    let objects = warp::path!("api" / "inspect" / "objects")
        .and(warp::post())
        .and(warp::body::content_length_limit(1 << 20))
        .and(warp::body::json())
        .and_then(move |body: Value| {
            let inspector = Arc::clone(&objects_inspector);
            async move {
                let result = exit::blocking("POST /api/inspect/objects", move || {
                    inspector.save_objects(&body)
                })
                .await;
                let (status, reply) = match result {
                    Ok(Ok(saved)) => (StatusCode::OK, saved),
                    Ok(Err(e)) => (
                        StatusCode::BAD_REQUEST,
                        json!({ "error": format!("{e:#}") }),
                    ),
                    Err(e) => (
                        StatusCode::INTERNAL_SERVER_ERROR,
                        json!({ "error": e.to_string() }),
                    ),
                };
                Ok::<_, core::convert::Infallible>(warp::reply::with_status(
                    warp::reply::json(&reply),
                    status,
                ))
            }
        });

    // A session's technique markers, edited in the Inkspector
    let reward = warp::path!("api" / "inspect" / "reward")
        .and(warp::post())
        .and(warp::body::content_length_limit(1024))
        .and(warp::body::json())
        .and_then(move |body: Value| {
            let inspector = Arc::clone(&reward_inspector);
            async move {
                let result = exit::blocking("POST /api/inspect/reward", move || {
                    inspector.start_reward(&body)
                })
                .await;
                let (status, reply) = match result {
                    Ok(Ok(started)) => (StatusCode::OK, started),
                    Ok(Err(e)) => (
                        StatusCode::BAD_REQUEST,
                        json!({ "error": format!("{e:#}") }),
                    ),
                    Err(e) => (
                        StatusCode::INTERNAL_SERVER_ERROR,
                        json!({ "error": e.to_string() }),
                    ),
                };
                Ok::<_, core::convert::Infallible>(warp::reply::with_status(
                    warp::reply::json(&reply),
                    status,
                ))
            }
        });

    let markers = warp::path!("api" / "inspect" / "markers")
        .and(warp::post())
        .and(warp::body::content_length_limit(1 << 20))
        .and(warp::body::json())
        .and_then(move |body: Value| {
            let inspector = Arc::clone(&markers_inspector);
            async move {
                let result = exit::blocking("POST /api/inspect/markers", move || {
                    inspector.save_markers(&body)
                })
                .await;
                let (status, reply) = match result {
                    Ok(Ok(saved)) => (StatusCode::OK, saved),
                    Ok(Err(e)) => (
                        StatusCode::BAD_REQUEST,
                        json!({ "error": format!("{e:#}") }),
                    ),
                    Err(e) => (
                        StatusCode::INTERNAL_SERVER_ERROR,
                        json!({ "error": e.to_string() }),
                    ),
                };
                Ok::<_, core::convert::Infallible>(warp::reply::with_status(
                    warp::reply::json(&reply),
                    status,
                ))
            }
        });

    let sound_of = studio.video.clone();
    let live_sound = warp::path!("ws" / "sound")
        .and(warp::ws())
        .map(move |ws: warp::ws::Ws| {
            let sound = sound_of.listen_to_sound();
            ws.on_upgrade(move |socket| sound_to_client(socket, sound))
        });

    let video = studio.video.clone();
    let agent = Arc::clone(&online);
    let websocket = warp::path!("ws")
        .and(warp::ws())
        .map(move |ws: warp::ws::Ws| {
            let state = feed.state.subscribe();
            let status = status.subscribe();
            let preview = video.subscribe();
            let viewer = video.preview_viewer();
            let agent = agent.subscribe();
            ws.on_upgrade(move |socket| {
                stream_to_client(socket, state, status, preview, viewer, agent)
            })
        });

    let api = warp::path!("api" / "command")
        .and(warp::post())
        .and(warp::body::content_length_limit(4096))
        .and(warp::body::json())
        .map(move |command: Command| {
            // Commands may wait for ffmpeg to restart; keep that off the async workers
            let _busy = exit::Busy::new("POST /api/command");
            match tokio::task::block_in_place(|| studio.run(command)) {
                Ok(()) => {
                    let reply = json!({
                        "recorder": studio.recorder.status(),
                        "replay": studio.player.status(),
                        "techniques": studio.techniques_status(),
                    });
                    warp::reply::with_status(warp::reply::json(&reply), StatusCode::OK)
                }
                Err(e) => {
                    log::warn!("Command failed: {:#}", e);
                    let error = json!({ "error": format!("{e:#}") });
                    warp::reply::with_status(warp::reply::json(&error), StatusCode::BAD_REQUEST)
                }
            }
        });

    // Each route checks its path before its method, so an unknown path is a
    // 404 and only a known one asked with the wrong method is a 405; the
    // apps' routes check the method first and are gated by their prefix
    let routes = index
        .or(favicon)
        .or(style)
        .or(script)
        .or(model)
        .or(inspect_script)
        .or(scripts.and(warp::get()))
        .or(icons)
        .or(art)
        .or(inspect)
        .or(app_pages)
        .or(live_sound)
        .or(websocket)
        .or(api)
        .or(game_map)
        .or(ink_map)
        .or(stage_picture)
        .or(rl_live)
        .or(bot_live)
        .or(say)
        .or(orders)
        .or(delay)
        .or(objects)
        .or(markers)
        .or(reward)
        .or(under("api/inspect/follow").and(follow::routes(follow)))
        .or(under("api/cuttlefish").and(cuttlefish::routes(cuttlefish)))
        .or(under("api/vision").and(vision::routes(vision)))
        .or(under("api/predictor/online").and(online::routes(online)))
        .or(under("api/predictor").and(predictor::routes(predictor)))
        .or(under("api/pipeline").and(pipeline::routes(pipeline)))
        .or(under("api/catalog").and(catalog::routes(data_dir().join(catalog::FOLDER))));
    let routes = same_origin(web.allowed_hosts.clone())
        .and(routes)
        .recover(forbidden)
        .with(warp::log::custom(log_slow));

    log::info!("Dashboard on http://0.0.0.0:{}", port);
    warp::serve(routes).run(([0, 0, 0, 0], port)).await;
}

/// A request answered later than this is logged (at debug level): the page
/// shares six connections to the lab, so an answer that takes seconds holds
/// every app up, and the slow ones should answer at once and work on a
/// thread instead
const SLOW_REQUEST: Duration = Duration::from_millis(300);

/// Logs a request answered later than [`SLOW_REQUEST`], with its path and
/// time (to its answer's head; a streamed body may take longer)
fn log_slow(info: warp::log::Info) {
    if info.elapsed() > SLOW_REQUEST {
        log::debug!(
            "Slow request: {} {} answered {} in {} ms",
            info.method(),
            info.path(),
            info.status().as_u16(),
            info.elapsed().as_millis()
        );
    }
}

/// A request from another site, or for a host name the dashboard does not
/// serve
#[derive(Debug)]
struct Forbidden(String);

impl warp::reject::Reject for Forbidden {}

/// Only requests for our own host from our own pages: the `Host` must be
/// `localhost`, an IP address or one of `allowed`, which stops DNS
/// rebinding, and an `Origin`, when the browser sends one, must be that same
/// host, which stops other sites posting commands (CSRF)
fn same_origin(allowed: Vec<String>) -> impl Filter<Extract = (), Error = warp::Rejection> + Clone {
    warp::header::optional::<String>("host")
        .and(warp::header::optional::<String>("origin"))
        .and_then(move |host: Option<String>, origin: Option<String>| {
            let verdict = check_origin(host.as_deref(), origin.as_deref(), &allowed);
            async move { verdict.map_err(|e| warp::reject::custom(Forbidden(e))) }
        })
        .untuple_one()
}

/// Whether a request's `Host` and `Origin` headers are acceptable
fn check_origin(
    host: Option<&str>,
    origin: Option<&str>,
    allowed: &[String],
) -> Result<(), String> {
    let host = host.ok_or("no Host header")?;
    let name = match host.strip_prefix('[') {
        Some(rest) => rest.split(']').next().unwrap_or(rest),
        None => host.rsplit_once(':').map_or(host, |(name, _)| name),
    };
    let known = name.eq_ignore_ascii_case("localhost")
        || name.parse::<std::net::IpAddr>().is_ok()
        || allowed.iter().any(|a| a.eq_ignore_ascii_case(name));
    if !known {
        return Err(format!(
            "host {name} is not served here; add it to [web] allowed_hosts"
        ));
    }
    match origin {
        None => Ok(()),
        Some(origin) => {
            let authority = origin.split_once("://").map(|(_, rest)| rest);
            match authority {
                Some(authority) if authority.eq_ignore_ascii_case(host) => Ok(()),
                _ => Err(format!("requests from {origin} are not accepted")),
            }
        }
    }
}

/// Answer refused requests with 403 and let other rejections through
async fn forbidden(rejection: warp::Rejection) -> Result<impl warp::Reply, warp::Rejection> {
    match rejection.find::<Forbidden>() {
        Some(Forbidden(reason)) => {
            log::warn!("Refused a request: {reason}");
            Ok(warp::reply::with_status(
                reason.clone(),
                StatusCode::FORBIDDEN,
            ))
        }
        None => Err(rejection),
    }
}

/// Requests whose path is `prefix` or under it, for routes that check their
/// method first: those reject every other path with 405, not 404
fn under(prefix: &'static str) -> impl Filter<Extract = (), Error = warp::Rejection> + Clone {
    warp::path::full()
        .and_then(move |path: warp::path::FullPath| async move {
            let rest = path.as_str().trim_start_matches('/');
            match rest.strip_prefix(prefix) {
                Some("") => Ok(()),
                Some(tail) if tail.starts_with('/') => Ok(()),
                _ => Err(warp::reject::not_found()),
            }
        })
        .untuple_one()
}

/// The icon set (`web/icons/`): SVGs and the gallery page
static ICONS: include_dir::Dir = include_dir::include_dir!("$CARGO_MANIFEST_DIR/web/icons");

/// Artwork for the Salmon Run theme (`web/art/`): illustrations, background
/// tiles, the theme's stylesheet and its font
static ART: include_dir::Dir = include_dir::include_dir!("$CARGO_MANIFEST_DIR/web/art");

/// Serve an embedded folder under `/<prefix>/`; the bare folder is its `index.html`
fn embedded_dir(
    prefix: &'static str,
    dir: &'static include_dir::Dir<'static>,
) -> impl Filter<Extract = (impl warp::Reply,), Error = warp::Rejection> + Clone {
    warp::path(prefix)
        .and(warp::path::tail())
        .and_then(move |tail: warp::path::Tail| async move {
            let name = match tail.as_str() {
                "" => "index.html",
                name => name,
            };
            let file = dir.get_file(name).ok_or_else(warp::reject::not_found)?;
            let content_type = match name.rsplit_once('.') {
                Some((_, "svg")) => "image/svg+xml",
                Some((_, "js")) => "text/javascript; charset=utf-8",
                Some((_, "css")) => "text/css; charset=utf-8",
                Some((_, "ttf")) => "font/ttf",
                Some((_, "txt")) => "text/plain; charset=utf-8",
                _ => "text/html; charset=utf-8",
            };
            Ok::<_, warp::Rejection>(warp::reply::with_header(
                file.contents(),
                "content-type",
                content_type,
            ))
        })
}

/// The apps the page holds, each at `/<app>` with its state after it (see
/// `appUrl` in `web/app.js`)
const APPS: [&str; 7] = [
    "studio",
    "inspect",
    "cuttlefish",
    "vision",
    "predictor",
    "pipeline",
    "catalog",
];

/// The dashboard page
fn page() -> warp::reply::Html<&'static str> {
    warp::reply::html(include_str!("../web/index.html"))
}

/// Reply with an embedded static file
fn asset(body: &'static str, content_type: &'static str) -> impl warp::Reply {
    warp::reply::with_header(body, "content-type", content_type)
}

/// Send the sound's chunks to the Studio's Sound toggle until it goes; one
/// that falls behind only loses its own. No sound input closes at once.
async fn sound_to_client(
    socket: WebSocket,
    sound: Option<broadcast::Receiver<alloc::sync::Arc<Vec<u8>>>>,
) {
    let Some(mut sound) = sound else {
        return;
    };
    let (mut tx, mut rx) = socket.split();
    loop {
        tokio::select! {
            chunk = sound.recv() => match chunk {
                Ok(chunk) => {
                    if tx.send(Message::binary(chunk.to_vec())).await.is_err() {
                        return;
                    }
                }
                Err(broadcast::error::RecvError::Lagged(_)) => {}
                Err(broadcast::error::RecvError::Closed) => return,
            },
            message = rx.next() => {
                if !matches!(message, Some(Ok(_))) {
                    return;
                }
            }
        }
    }
}

/// What a page says over `/ws`: `{"preview": <bool>, "height": <pixels>}`,
/// whether it shows the live preview now and how many device pixels tall the
/// picture is there, when it measured that
fn preview_said(message: &Message) -> Option<(bool, Option<u32>)> {
    let text = message.to_str().ok()?;
    let said = serde_json::from_str::<serde_json::Value>(text).ok()?;
    let height = said["height"]
        .as_u64()
        .and_then(|height| u32::try_from(height).ok())
        .filter(|&height| height > 0);
    Some((said["preview"].as_bool()?, height))
}

/// Forward controller state, status, preview frames and AgentZero's actions
/// to one browser, and hear whether it shows the preview
async fn stream_to_client(
    socket: WebSocket,
    mut state: watch::Receiver<String>,
    mut status: watch::Receiver<String>,
    (init, mut preview): (Option<PreviewChunk>, broadcast::Receiver<PreviewChunk>),
    mut viewer: PreviewViewer,
    mut agent: watch::Receiver<String>,
) {
    let (mut tx, mut rx) = socket.split();
    // Send the current status right away instead of waiting for the next tick
    status.mark_changed();
    let mut ping = tokio::time::interval(Duration::from_secs(30));

    // The player needs the init segment first, then frames from a keyframe on
    if let Some(init) = init
        && tx.send(Message::binary(init.data.to_vec())).await.is_err()
    {
        return;
    }
    let mut synced = false;

    loop {
        // A slow client simply skips intermediate states
        let message = tokio::select! {
            changed = state.changed() => match changed {
                Ok(()) => Message::text(state.borrow_and_update().clone()),
                Err(_) => break,
            },
            changed = status.changed() => match changed {
                Ok(()) => {
                    let text = status.borrow_and_update().clone();
                    // Nothing is published before the first tick
                    if text.is_empty() {
                        continue;
                    }
                    Message::text(text)
                }
                Err(_) => break,
            },
            changed = agent.changed() => match changed {
                Ok(()) => Message::text(agent.borrow_and_update().clone()),
                Err(_) => break,
            },
            chunk = preview.recv() => match chunk {
                Ok(chunk) => {
                    match chunk.kind {
                        // A new stream: start over from its next keyframe
                        ChunkKind::Init => synced = false,
                        ChunkKind::Key => synced = true,
                        ChunkKind::Delta if !synced => continue,
                        ChunkKind::Delta => {}
                    }
                    Message::binary(chunk.data.to_vec())
                }
                // Missed frames would not decode; wait for the next keyframe
                Err(broadcast::error::RecvError::Lagged(_)) => {
                    synced = false;
                    continue;
                }
                Err(broadcast::error::RecvError::Closed) => break,
            },
            _ = ping.tick() => Message::ping(Vec::new()),
            incoming = rx.next() => match incoming {
                Some(Ok(message)) if !message.is_close() => {
                    if let Some((shown, height)) = preview_said(&message) {
                        viewer.set(shown, height);
                    }
                    continue;
                }
                _ => break,
            },
        };

        if tx.send(message).await.is_err() {
            break;
        }
    }
}

/// How often the dashboard gets a status snapshot
const STATUS_EVERY: Duration = Duration::from_millis(500);

/// Rates are averaged over this many ticks (3 s), smoothing out muxer flushes
const RATE_WINDOW: usize = 7;

/// Re-count the size of every session this often; it walks the folder
const ALL_SESSIONS_EVERY: Duration = Duration::from_secs(10);

/// The status's blocking work, as the exit names it ([`exit::Busy`])
const STATUS_WORK: &str = "the status (the recording, the capture and the session's files)";

/// Counters at one status tick, for rates
struct Sample {
    at: Instant,
    frames: u64,
    controller_bytes: u64,
    video_bytes: u64,
}

/// What the status tells of the sessions' folder, as [`watch_sessions`]
/// read it last: the bytes of the earlier sessions, and the free and total
/// bytes of its disk; none before the first reading
#[derive(Clone, Copy, Default)]
struct Sessions {
    other_sessions: Option<u64>,
    disk: Option<(u64, u64)>,
}

/// Read the sessions' folder for the status, on a thread of its own: it may
/// be a network mount (rclone on Dropbox), where each folder not listed
/// lately is a round trip, so counting every session takes seconds after a
/// remount; the status never waits for it and tells what was read last
fn watch_sessions(studio: &Studio, sessions: &Mutex<Sessions>) {
    let mut counted: Option<Instant> = None;
    loop {
        let disk = disk_space(&studio.recorder.prefix_dir());
        sessions.lock().unwrap().disk = disk;
        if counted.is_none_or(|at| at.elapsed() >= ALL_SESSIONS_EVERY) {
            let bytes = studio.other_sessions_bytes();
            sessions.lock().unwrap().other_sessions = Some(bytes);
            counted = Some(Instant::now());
        }
        std::thread::sleep(STATUS_EVERY);
    }
}

/// Publish a status snapshot twice a second
async fn publish_status(
    studio: Arc<Studio>,
    pipeline: Arc<Pipeline>,
    sessions: Arc<Mutex<Sessions>>,
    status: watch::Sender<String>,
) {
    let mut tick = tokio::time::interval(STATUS_EVERY);
    let mut history: VecDeque<Sample> = VecDeque::new();

    loop {
        tick.tick().await;

        let snapshot = {
            let studio = Arc::clone(&studio);
            // Status reads files and locks shared by blocking code: a
            // command holds the session while ffmpeg stops and session.json
            // is written
            exit::blocking(STATUS_WORK, move || {
                (
                    studio.recorder.status(),
                    studio.video.status(),
                    studio.video_bytes(),
                    // Its lock is held while a line goes to the proxy
                    studio.bot.status(),
                    [
                        studio.programs.console.status(),
                        studio.programs.window.status(),
                        studio.programs.new_job.status(),
                    ],
                    studio.programs.window_is_muted(),
                    studio.game_settings(),
                    studio.techniques_status(),
                    studio.player.status(),
                    studio.job_setup(),
                )
            })
            .await
        };
        let Ok((
            recorder,
            video,
            video_bytes,
            bot,
            [console, window, new_job],
            window_muted,
            game_settings,
            techniques,
            replay,
            job_setup,
        )) = snapshot
        else {
            continue;
        };
        let Sessions {
            other_sessions,
            disk,
        } = *sessions.lock().unwrap();

        let link = &studio.link;
        let now = Sample {
            at: Instant::now(),
            frames: link.frames.load(Ordering::Relaxed),
            controller_bytes: recorder.bytes,
            video_bytes,
        };
        let then = history.front().unwrap_or(&now);
        let secs = now.at.duration_since(then.at).as_secs_f64();
        let rate = |now: u64, then: u64| {
            if secs > 0.0 {
                now.saturating_sub(then) as f64 / secs
            } else {
                0.0
            }
        };
        let input_rate = rate(now.frames, then.frames);
        let controller_rate = rate(now.controller_bytes, then.controller_bytes);
        let video_rate = rate(now.video_bytes, then.video_bytes);
        history.push_back(now);
        if history.len() > RATE_WINDOW {
            history.pop_front();
        }

        let (disk_free, disk_total) = disk.unwrap_or_default();
        let (mem_available, mem_total) = memory().unwrap_or_default();

        status.send_replace(
            json!({
                "type": "status",
                "link": {
                    "address": studio.link_address.get(),
                    "connected": link.connected.load(Ordering::Relaxed),
                    "input_rate": input_rate,
                    // Its proxy can wake the console: the page offers to
                    "can_wake": studio.wake.can(),
                    "dropped": link.dropped.load(Ordering::Relaxed),
                    "clock_offset_ms": link.clock_offset_ms.load(Ordering::Relaxed),
                    // Time reports spend in the proxy since the last status, in µs
                    "forward_us": link.take_forward_us()
                        .map(|(mean, max)| json!({ "mean": mean, "max": max })),
                },
                "recorder": recorder,
                "game_settings": game_settings,
                "techniques": techniques,
                "replay": replay,
                // AgentZero playing the Switch: every app shows Stop bot
                "bot": bot,
                "video": video,
                // The software console the page starts and stops, if configured
                "console": console,
                // Its window on the desktop and New job, if configured
                "window": window,
                "window_muted": window_muted,
                "new_job": new_job,
                "job_setup": job_setup,
                // Bytes per second, and bytes of the current or last session
                "rates": { "controller": controller_rate, "video": video_rate },
                "sizes": {
                    "controller": recorder.bytes,
                    "video": video_bytes,
                    // Earlier sessions, recounted now and then, plus this one live
                    "all_sessions": other_sessions
                        .map(|bytes| bytes + recorder.bytes + video_bytes),
                },
                "disk": { "free": disk_free, "total": disk_total },
                "memory": { "available": mem_available, "total": mem_total },
                // The Proxmox pool running low: a chip in every app
                "storage": pipeline.storage_alert(),
                // The software console's game state, when its memory is read
                "game_state": studio.game_state.status(),
                // A running RL job's reward is there to be asked for
                "rl_live": studio.rl_live.is_some(),
                "bot_live": studio.bot_live.is_some(),
                // Orders to the bot have a way there
                "orders": studio.orders.is_some(),
            })
            .to_string(),
        );
    }
}

/// Free and total bytes of the filesystem holding `path`
pub(crate) fn disk_space(path: &Path) -> Option<(u64, u64)> {
    let path = CString::new(path.as_os_str().as_bytes()).ok()?;
    // SAFETY: statvfs only writes into the zeroed struct we own
    let mut stat: libc::statvfs = unsafe { core::mem::zeroed() };
    if unsafe { libc::statvfs(path.as_ptr(), &mut stat) } != 0 {
        return None;
    }
    let block = stat.f_frsize;
    Some((stat.f_bavail * block, stat.f_blocks * block))
}

/// Available and total system memory in bytes, from /proc/meminfo
fn memory() -> Option<(u64, u64)> {
    let meminfo = std::fs::read_to_string("/proc/meminfo").ok()?;
    let field = |name: &str| {
        meminfo.lines().find_map(|line| {
            let kib = line.strip_prefix(name)?.trim().strip_suffix("kB")?;
            Some(kib.trim().parse::<u64>().ok()? * 1024)
        })
    };
    Some((field("MemAvailable:")?, field("MemTotal:")?))
}

/// A file some job keeps rewriting, as it is on disk: 204 when there is none now or none is configured, which needs no
/// thread
async fn live_file(
    name: &'static str,
    file: Option<PathBuf>,
) -> Result<warp::http::Response<Vec<u8>>, warp::Rejection> {
    let body = match file {
        Some(file) => exit::blocking(name, move || std::fs::read(file).ok())
            .await
            .ok()
            .flatten(),
        None => None,
    };
    let builder = warp::http::Response::builder()
        .header("content-type", "application/json")
        .header("cache-control", "no-store");
    let reply = match body {
        Some(body) => builder.body(body),
        None => builder.status(204).body(Vec::new()),
    };
    Ok(reply.expect("valid response"))
}

#[cfg(test)]
mod tests {
    use super::{Message, check_origin, preview_said};

    #[test]
    fn a_page_says_whether_it_shows_the_preview() {
        let said = |text: &str| preview_said(&Message::text(text));
        assert_eq!(said(r#"{"preview":true}"#), Some((true, None)));
        assert_eq!(said(r#"{"preview":false}"#), Some((false, None)));
        assert_eq!(
            said(r#"{"preview":true,"height":604}"#),
            Some((true, Some(604)))
        );
        // A height that is none: as if it named none
        assert_eq!(said(r#"{"preview":true,"height":0}"#), Some((true, None)));
        assert_eq!(said(r#"{"preview":true,"height":"x"}"#), Some((true, None)));
        assert_eq!(said(r#"{"height":604}"#), None);
        assert_eq!(said("{}"), None);
        assert_eq!(said("not json"), None);
        assert_eq!(preview_said(&Message::binary(vec![1, 2])), None);
    }

    #[test]
    fn hosts_and_origins() {
        let allowed = [String::from("studio.example.com")];
        let ok = |host, origin| check_origin(Some(host), origin, &allowed).is_ok();
        // Same-origin pages, with or without an Origin header
        assert!(ok("localhost:8090", None));
        assert!(ok("192.168.1.20:8090", Some("http://192.168.1.20:8090")));
        assert!(ok("[::1]:8090", Some("http://[::1]:8090")));
        assert!(ok("studio.example.com", Some("https://studio.example.com")));
        // DNS rebinding: an unknown name pointing at us
        assert!(!ok("evil.example.net:8090", None));
        // CSRF: another site posting to us
        assert!(!ok("localhost:8090", Some("https://evil.example.net")));
        assert!(!ok("localhost:8090", Some("null")));
        assert!(check_origin(None, None, &allowed).is_err());
    }

    /// The scripts find elements by id (`$(id)`, the first with it), so an
    /// id used twice binds a handler to the wrong element: the note editor's
    /// form once shared its id with a review's notes form, and its Save
    /// sent nothing
    #[test]
    fn page_ids_are_unique() {
        let page = include_str!("../web/index.html");
        let mut seen = std::collections::BTreeSet::new();
        for part in page.split(" id=\"").skip(1) {
            let id = &part[..part.find('"').unwrap()];
            assert!(seen.insert(id), "id \"{id}\" is used twice in index.html");
        }
        assert!(seen.contains("cf-note-editor"));
    }
}
