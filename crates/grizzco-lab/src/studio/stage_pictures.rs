//! The stage maps and icons for the Studio's Game map, from a site laid out as
//! Salmon Learn NW's (salmon-learn-nw.gungee.jp, which allows private use only):
//! `[video] stage_pictures` names it, and without it nothing is fetched and the
//! map stays plain. Fetched at run time, once each, into a folder of the local
//! cache and served from there, never kept in the repository; the page credits
//! the site under the map.
//!
//! Only the path shapes of [`known`] are ever fetched. A request never waits for
//! the site: [`StagePictures::ask`] answers [`Answer::Wait`] (the page's queue
//! asks again on 202) and a thread of its own fetches what was asked, one file
//! at a time, [`FETCH_GAP`] apart, with the user's browser's `User-Agent`
//! ([`cuttlefish::crawl::download`]; without one nothing goes out). A failure is
//! remembered for [`FAILED_FOR`], so the map, which then stays plain, does not
//! keep asking the site.
//!
//! The maps line up with the game's world by the site's own rule, which places
//! the game's actors on them: a 240-unit square centred on the world's origin, x
//! to the right and z down (`web/game-map.js`, `WORLD`).

use alloc::collections::{BTreeMap, BTreeSet, VecDeque};
use alloc::string::{String, ToString};
use alloc::sync::Arc;
use alloc::vec::Vec;
use core::time::Duration;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::Instant;

use anyhow::{Context, Result, ensure};

/// Where the site keeps its pictures, below its address
const PICTURES: &str = "assets/img/";
/// The site's map names of the seven regular stages, the game's own without `Cop_`
const STAGES: [&str; 7] = [
    "Shakespiral",
    "Shakedent",
    "Shakeup",
    "Shakeship",
    "Shakelift",
    "Shakehighway",
    "Shakerail",
];
/// The site's map names of the tides
const TIDES: [&str; 3] = ["Low", "Mid", "High"];
/// The icons the map draws, as the site names them, under `icon/`
const ICONS: [&str; 31] = [
    "Enm_Smallfry_icon",
    "Enm_Chum_icon",
    "Enm_Cohock_icon",
    "Enm_Chinook_icon",
    "Enm_Snatcher_icon",
    "Enm_Steelhead_icon",
    "Enm_Flyfish_icon",
    "Enm_Scrapper_icon",
    "Enm_Steel_Eel_icon",
    "Enm_Stinger_icon",
    "Enm_Maws_icon",
    "Enm_Drizzler_icon",
    "Enm_Fish_Stick_icon",
    "Enm_Flipper-Flopper_icon",
    "Enm_Big_Shot_icon",
    "Enm_Slammin'_Lid_icon",
    "Enm_Goldie_icon",
    "Enm_Griller_icon",
    "Enm_Mudmouth_icon",
    "Enm_Mudmouth_Golden_icon",
    "Enm_Cohozuna_icon",
    "Enm_Horrorboros_icon",
    "Enm_Megalodontia_icon",
    "Golden_Egg_1",
    "Player_Squid_1",
    "Player_Squid_2",
    "Player_Squid_3",
    "Player_Squid_4",
    "Player_Squid_5",
    "Player_Squid_6",
    "Player_Squid_7",
];
/// Between two requests to the site
const FETCH_GAP: Duration = Duration::from_secs(3);
/// How long a failed file is not asked for again
const FAILED_FOR: Duration = Duration::from_secs(600);

/// What a picture's path is
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Kind {
    Map,
    Icon,
}

/// A path the site may be asked for (`map/plain/Shakeup_High.svg`,
/// `icon/Golden_Egg_1.png`), which is also its place in the cache
fn known(path: &str) -> Option<Kind> {
    if let Some(name) = path
        .strip_prefix("map/plain/")
        .and_then(|name| name.strip_suffix(".svg"))
    {
        let (stage, tide) = name.split_once('_')?;
        return (STAGES.contains(&stage) && TIDES.contains(&tide)).then_some(Kind::Map);
    }
    let icon = path.strip_prefix("icon/")?.strip_suffix(".png")?;
    ICONS.contains(&icon).then_some(Kind::Icon)
}

/// A map with its size in its root element, since it may have only a `viewBox`,
/// which a canvas cannot draw in every browser. The site shows them at this size.
fn with_size(svg: &str) -> Option<String> {
    let start = svg.find("<svg")?;
    let end = start + svg[start..].find('>')?;
    let root = &svg[start..end];
    let mut sized = String::with_capacity(svg.len() + 32);
    sized.push_str(&svg[..start + "<svg".len()]);
    for attribute in ["width", "height"] {
        if !root.contains(&alloc::format!(" {attribute}=")) {
            sized.push_str(&alloc::format!(" {attribute}=\"3840\""));
        }
    }
    sized.push_str(&svg[start + "<svg".len()..]);
    Some(sized)
}

/// What a fetched file becomes in the cache: a picture of its kind or an error,
/// so that a page of errors with a 200 is never kept
fn checked(kind: Kind, body: Vec<u8>) -> Result<Vec<u8>> {
    match kind {
        Kind::Icon => {
            ensure!(body.starts_with(b"\x89PNG"), "not a PNG");
            Ok(body)
        }
        Kind::Map => {
            let text = core::str::from_utf8(&body).context("not an SVG")?;
            Ok(with_size(text).context("not an SVG")?.into_bytes())
        }
    }
}

/// The answer to asking for a picture
#[derive(Debug, PartialEq, Eq)]
pub enum Answer {
    /// Its bytes and media type
    Picture(Vec<u8>, &'static str),
    /// Being fetched: ask again
    Wait,
    /// The site did not give it lately
    Failed,
    /// Not a path of [`known`]
    Unknown,
    /// No site to fetch from is configured
    NoSource,
}

/// What waits and what failed
#[derive(Default)]
struct Queue {
    /// Asked and not done yet, the one being fetched included
    asked: BTreeSet<String>,
    waiting: VecDeque<String>,
    failed: BTreeMap<String, Instant>,
    fetching: bool,
}

/// How a file is got: the network, or a stand-in in tests
type Fetch = dyn Fn(&str, &Path) -> Result<()> + Send + Sync;

/// The pictures in the cache, and the one thread fetching what they lack
#[derive(Clone)]
pub struct StagePictures {
    /// The site's pictures, `<its address>/assets/img/`; none without one
    site: Option<String>,
    dir: PathBuf,
    fetch: Arc<Fetch>,
    gap: Duration,
    queue: Arc<Mutex<Queue>>,
}

impl StagePictures {
    /// Over the local cache, fetching from the site at `site` (its address,
    /// `[video] stage_pictures`); none, and nothing is served
    pub fn in_cache(site: Option<&str>) -> Self {
        Self::with_fetch(
            site,
            cuttlefish::store::cache_dir().join("gungee"),
            FETCH_GAP,
            Arc::new(cuttlefish::crawl::download),
        )
    }

    fn with_fetch(site: Option<&str>, dir: PathBuf, gap: Duration, fetch: Arc<Fetch>) -> Self {
        let site = site.map(str::trim).filter(|s| !s.is_empty());
        Self {
            site: site.map(|s| format!("{}/{PICTURES}", s.trim_end_matches('/'))),
            dir,
            fetch,
            gap,
            queue: Arc::default(),
        }
    }

    /// The picture at `path` if it is here, else asks for it; reads a file, so
    /// not on the async workers
    pub fn ask(&self, path: &str) -> Answer {
        if self.site.is_none() {
            return Answer::NoSource;
        }
        let Some(kind) = known(path) else {
            return Answer::Unknown;
        };
        if let Ok(body) = std::fs::read(self.dir.join(path)) {
            let media = match kind {
                Kind::Map => "image/svg+xml",
                Kind::Icon => "image/png",
            };
            return Answer::Picture(body, media);
        }
        let mut queue = self.queue.lock().unwrap();
        if let Some(when) = queue.failed.get(path) {
            if when.elapsed() < FAILED_FOR {
                return Answer::Failed;
            }
            queue.failed.remove(path);
        }
        if queue.asked.insert(path.to_string()) {
            queue.waiting.push_back(path.to_string());
            if !queue.fetching {
                queue.fetching = true;
                let this = self.clone();
                std::thread::spawn(move || this.fetch_waiting());
            }
        }
        Answer::Wait
    }

    /// The thread: every path asked for, one at a time, until none waits
    fn fetch_waiting(&self) {
        loop {
            let Some(path) = ({
                let mut queue = self.queue.lock().unwrap();
                let next = queue.waiting.pop_front();
                queue.fetching = next.is_some();
                next
            }) else {
                return;
            };
            let result = self.fetch_one(&path);
            {
                let mut queue = self.queue.lock().unwrap();
                queue.asked.remove(&path);
                if let Err(error) = result {
                    log::warn!("Could not fetch the stage picture {path}: {error:#}");
                    queue.failed.insert(path, Instant::now());
                }
            }
            std::thread::sleep(self.gap);
        }
    }

    /// One file into the cache, whole or not at all
    fn fetch_one(&self, path: &str) -> Result<()> {
        let kind = known(path).context("no such picture")?;
        let file = self.dir.join(path);
        let dir = file.parent().context("no folder")?;
        std::fs::create_dir_all(dir).with_context(|| format!("cannot create {}", dir.display()))?;
        let site = self.site.as_deref().context("no site")?;
        let url = format!("{site}{path}");
        log::info!("Fetching a stage picture: {url}");
        let fetched = file.with_extension("fetched");
        (self.fetch)(&url, &fetched)?;
        let body = std::fs::read(&fetched)?;
        std::fs::remove_file(&fetched)?;
        cuttlefish::store::write_atomic(&file, &checked(kind, body)?)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_known_shapes_are_asked_for() {
        assert_eq!(known("map/plain/Shakeup_High.svg"), Some(Kind::Map));
        assert_eq!(known("icon/Enm_Slammin'_Lid_icon.png"), Some(Kind::Icon));
        for path in [
            "",
            "map/plain/Carousel_High.svg",
            "map/plain/Shakeup_Tide.svg",
            "map/plain/Shakeup_High.png",
            "map/model/Shakeup_High.png",
            "icon/../../secret.png",
            "icon/Enm_Unknown_icon.png",
            "../map/plain/Shakeup_High.svg",
        ] {
            assert_eq!(known(path), None, "{path}");
        }
    }

    #[test]
    fn a_map_gets_a_size_unless_it_has_one() {
        assert_eq!(
            with_size("<?xml?><svg viewBox=\"0 0 9 9\"><g width=\"1\"/></svg>").unwrap(),
            "<?xml?><svg width=\"3840\" height=\"3840\" viewBox=\"0 0 9 9\"><g width=\"1\"/></svg>"
        );
        assert_eq!(
            with_size("<svg width=\"3840\" viewBox=\"0 0 9 9\"/>").unwrap(),
            "<svg height=\"3840\" width=\"3840\" viewBox=\"0 0 9 9\"/>"
        );
        assert_eq!(with_size("<html>404</html>"), None);
    }

    /// Asks until it is not [`Answer::Wait`]
    fn answer(pictures: &StagePictures, path: &str) -> Answer {
        for _ in 0..500 {
            match pictures.ask(path) {
                Answer::Wait => std::thread::sleep(Duration::from_millis(2)),
                answer => return answer,
            }
        }
        panic!("no answer for {path}");
    }

    #[test]
    fn a_picture_is_fetched_once_and_a_failure_is_remembered() {
        let dir = std::env::temp_dir().join(format!("stage-pictures-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let calls = Arc::new(Mutex::new(Vec::<String>::new()));
        let seen = Arc::clone(&calls);
        let pictures = StagePictures::with_fetch(
            Some("https://pictures.example/"),
            dir.clone(),
            Duration::ZERO,
            Arc::new(move |url: &str, to: &Path| {
                seen.lock().unwrap().push(url.to_string());
                let body: &[u8] = if url.ends_with("Golden_Egg_1.png") {
                    b"\x89PNG."
                } else if url.ends_with(".svg") {
                    b"<svg viewBox=\"0 0 9 9\"/>"
                } else {
                    b"<html>an error page</html>"
                };
                std::fs::write(to, body)?;
                Ok(())
            }),
        );
        let egg = "icon/Golden_Egg_1.png";
        let expected = Answer::Picture(b"\x89PNG.".to_vec(), "image/png");
        assert_eq!(answer(&pictures, egg), expected);
        assert_eq!(answer(&pictures, egg), expected);
        let map = answer(&pictures, "map/plain/Shakeup_Mid.svg");
        assert_eq!(
            map,
            Answer::Picture(
                b"<svg width=\"3840\" height=\"3840\" viewBox=\"0 0 9 9\"/>".to_vec(),
                "image/svg+xml"
            )
        );
        // An error page with a 200 is not kept, and not asked for again
        let squid = "icon/Player_Squid_1.png";
        assert_eq!(answer(&pictures, squid), Answer::Failed);
        assert_eq!(answer(&pictures, squid), Answer::Failed);
        assert!(!dir.join(squid).exists());
        assert_eq!(pictures.ask("icon/nothing.png"), Answer::Unknown);
        assert_eq!(calls.lock().unwrap().len(), 3);
        assert_eq!(
            calls.lock().unwrap()[0],
            "https://pictures.example/assets/img/icon/Golden_Egg_1.png"
        );
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn without_a_site_nothing_is_fetched_or_served() {
        let pictures = StagePictures::with_fetch(
            Some(" "),
            std::env::temp_dir(),
            Duration::ZERO,
            Arc::new(|_: &str, _: &Path| panic!("fetched without a site")),
        );
        assert_eq!(pictures.ask("icon/Golden_Egg_1.png"), Answer::NoSource);
    }
}
