//! Catalog app backend: a folder of pages of one's own, shown as they are
//!
//! The folder is [`FOLDER`] in the local data folder
//! ([`gameplay_data::tables::data_dir`]): self-contained HTML pages, such as a
//! catalog of videos made by another tool, `index.html` first, a `README.md`
//! about them, and whatever files the pages load or the user keeps beside
//! them. The lab reads it and never writes there.
//!
//! - `GET /api/catalog`: `{"folder": ..., "pages": [{"file", "title"}],
//!   "readme": <bool>}`, read anew each time, so a page put there shows on
//!   the next visit
//! - `GET /api/catalog/files/<path>`: a file of the folder. Nothing outside of
//!   it: the path is resolved first, `..` and links and all ([`find`]). Every
//!   answer is sandboxed ([`SANDBOX`]), so a page's scripts run with an origin
//!   of their own and cannot give the lab commands

use alloc::sync::Arc;
use percent_encoding::percent_decode_str;
use serde::Serialize;
use serde_json::json;
use std::fs;
use std::io::Read;
use std::path::{Path, PathBuf};
use warp::Filter;
use warp::filters::BoxedFilter;
use warp::http::{Response, StatusCode};

/// The app's folder in the local data folder
pub const FOLDER: &str = "catalog";

/// What a page may do: run its scripts, open links in tabs of their own and
/// save files, but not act as a page of the lab's
const SANDBOX: &str =
    "sandbox allow-scripts allow-popups allow-popups-to-escape-sandbox allow-downloads";

/// How much of a page is read for its title
const HEAD_BYTES: u64 = 4096;

/// A page of the folder
#[derive(Debug, PartialEq, Serialize)]
struct Page {
    /// Its file name
    file: String,
    /// Its `<title>`, else the file name
    title: String,
}

/// The folder's pages (the `.html` files right in it), `index.html` first,
/// the others by name; none without the folder
fn pages(folder: &Path) -> Vec<Page> {
    let mut pages: Vec<Page> = fs::read_dir(folder)
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|entry| entry.file_name().into_string().ok())
        .filter(|file| file.ends_with(".html"))
        .filter_map(|file| {
            let path = find(folder, &file)?;
            let title = title(&path).unwrap_or_else(|| file.clone());
            Some(Page { file, title })
        })
        .collect();
    pages.sort_by_key(|page| (page.file != "index.html", page.file.clone()));
    pages
}

/// The `<title>` at the head of a page
fn title(path: &Path) -> Option<String> {
    let mut head = Vec::new();
    let file = fs::File::open(path).ok()?;
    file.take(HEAD_BYTES).read_to_end(&mut head).ok()?;
    let head = String::from_utf8_lossy(&head);
    let (_, rest) = head.split_once("<title>")?;
    let title = rest.split_once("</title>")?.0.trim();
    let title = title.replace("&lt;", "<").replace("&gt;", ">");
    Some(title.replace("&amp;", "&")).filter(|title| !title.is_empty())
}

/// The file `name` of the folder, if it is one and lies in the folder once
/// `..` and links are resolved
fn find(folder: &Path, name: &str) -> Option<PathBuf> {
    let folder = folder.canonicalize().ok()?;
    let path = folder.join(name).canonicalize().ok()?;
    (path.starts_with(&folder) && path.is_file()).then_some(path)
}

/// A file's media type by its name; unknown ones are downloads
fn media_type(path: &Path) -> &'static str {
    match path.extension().and_then(|e| e.to_str()).unwrap_or("") {
        "html" => "text/html; charset=utf-8",
        "css" => "text/css; charset=utf-8",
        "js" => "text/javascript; charset=utf-8",
        "json" => "application/json",
        "md" | "txt" | "csv" => "text/plain; charset=utf-8",
        "svg" => "image/svg+xml",
        "png" => "image/png",
        "jpg" | "jpeg" => "image/jpeg",
        "webp" => "image/webp",
        _ => "application/octet-stream",
    }
}

/// The answer to `GET /api/catalog/files/<name>`, `name` as the URL has it
fn file(folder: &Path, name: &str) -> Response<Vec<u8>> {
    let read = percent_decode_str(name)
        .decode_utf8()
        .ok()
        .and_then(|name| find(folder, &name))
        .and_then(|path| Some((media_type(&path), fs::read(&path).ok()?)));
    let builder = Response::builder()
        .header("cache-control", "no-cache")
        .header("x-content-type-options", "nosniff")
        .header("content-security-policy", SANDBOX);
    match read {
        Some((media, body)) => builder.header("content-type", media).body(body),
        None => builder.status(StatusCode::NOT_FOUND).body(Vec::new()),
    }
    .expect("valid response")
}

/// The routes under `/api/catalog`, over `folder`
pub fn routes(folder: PathBuf) -> BoxedFilter<(Response<Vec<u8>>,)> {
    let folder: Arc<Path> = folder.into();
    let listed = Arc::clone(&folder);
    let list = warp::path!("api" / "catalog").and_then(move || {
        let folder = Arc::clone(&listed);
        blocking("GET /api/catalog", move || {
            let answer = json!({
                "folder": folder.display().to_string(),
                "pages": pages(&folder),
                "readme": find(&folder, "README.md").is_some(),
            });
            Response::builder()
                .header("content-type", "application/json")
                .body(answer.to_string().into_bytes())
                .expect("valid response")
        })
    });
    let files = warp::path!("api" / "catalog" / "files" / ..)
        .and(warp::path::tail())
        .and_then(move |name: warp::path::Tail| {
            let folder = Arc::clone(&folder);
            blocking("GET /api/catalog/files", move || {
                file(&folder, name.as_str())
            })
        });
    list.or(files).unify().and(warp::get()).boxed()
}

/// Run `answer` on a blocking thread, named `what` for the exit
async fn blocking(
    what: &'static str,
    answer: impl FnOnce() -> Response<Vec<u8>> + Send + 'static,
) -> Result<Response<Vec<u8>>, core::convert::Infallible> {
    Ok(crate::exit::blocking(what, answer)
        .await
        .unwrap_or_else(|_| {
            let mut failed = Response::new(Vec::new());
            *failed.status_mut() = StatusCode::INTERNAL_SERVER_ERROR;
            failed
        }))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A folder of its own for a test, `outside.txt` beside the catalog's
    fn folder(name: &str) -> PathBuf {
        let root = std::env::temp_dir().join(format!("lab-catalog-{}-{name}", std::process::id()));
        _ = fs::remove_dir_all(&root);
        let folder = root.join(FOLDER);
        fs::create_dir_all(folder.join("css")).unwrap();
        fs::write(root.join("outside.txt"), "private").unwrap();
        fs::write(folder.join("moves.html"), "<title>Moves &amp; more</title>").unwrap();
        fs::write(folder.join("a.html"), "no title").unwrap();
        fs::write(folder.join("index.html"), "<title> Videos </title>").unwrap();
        fs::write(folder.join("css/site.css"), "a{}").unwrap();
        fs::write(folder.join("spots a.json"), "{}").unwrap();
        folder
    }

    #[test]
    fn pages_come_index_first_with_their_titles() {
        let folder = folder("pages");
        let page = |file: &str, title: &str| Page {
            file: file.into(),
            title: title.into(),
        };
        assert_eq!(
            pages(&folder),
            [
                page("index.html", "Videos"),
                page("a.html", "a.html"),
                page("moves.html", "Moves & more"),
            ]
        );
        assert_eq!(pages(&folder.join("none")), []);
        fs::remove_dir_all(folder.parent().unwrap()).unwrap();
    }

    #[test]
    fn only_files_of_the_folder_are_served() {
        let folder = folder("files");
        let outside = folder.parent().unwrap().join("outside.txt");
        std::os::unix::fs::symlink(&outside, folder.join("link.txt")).unwrap();
        std::os::unix::fs::symlink(folder.parent().unwrap(), folder.join("up")).unwrap();
        std::os::unix::fs::symlink("index.html", folder.join("same.html")).unwrap();

        let page = file(&folder, "index.html");
        assert_eq!(page.status(), 200);
        assert_eq!(page.headers()["content-type"], "text/html; charset=utf-8");
        assert_eq!(page.headers()["content-security-policy"], SANDBOX);
        for inside in ["css/site.css", "spots%20a.json", "same.html"] {
            assert_eq!(file(&folder, inside).status(), 200, "{inside}");
        }
        for refused in [
            "",
            "none.html",
            "css",
            "../outside.txt",
            "css/../../outside.txt",
            "%2e%2e/outside.txt",
            "..%2Foutside.txt",
            "link.txt",
            "up/outside.txt",
            outside.to_str().unwrap(),
        ] {
            let answer = file(&folder, refused);
            assert_eq!(answer.status(), 404, "{refused}");
            assert!(answer.body().is_empty(), "{refused}");
        }
        fs::remove_dir_all(folder.parent().unwrap()).unwrap();
    }
}
