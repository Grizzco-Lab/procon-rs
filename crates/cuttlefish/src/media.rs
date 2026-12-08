//! The media folder of an archived Discord channel, as the inbox and the
//! image reader read it: the files uploaded to its messages (the VODs posted
//! to #vod-review as files, and the images), kept beside the archive.
//!
//! Files are at `<media>/<guild>/<channel>/<message id>/<file name>`, with
//! the manifest `media.jsonl` in the channel's folder, `<media>` being
//! `<knowledge>/media/discord`. The tool that downloads them is not part of
//! this repository; the inbox reads the manifest to point each message's
//! `video_local` at its file ([`crate::discord::link_media`]), and the image
//! reader ([`crate::image_text`]) finds the images there.

use crate::discord::VIDEO_EXTENSIONS;
use alloc::collections::BTreeMap;
use alloc::string::String;
use anyhow::{Context, Result};
use core::fmt;
use serde::{Deserialize, Serialize};
use sha2::Digest;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};

/// Hosts of Discord's attachment links
pub const CDN_HOSTS: [&str; 2] = ["cdn.discordapp.com", "media.discordapp.net"];
/// Extensions of image attachments
pub const IMAGE_EXTENSIONS: [&str; 7] = ["png", "jpg", "jpeg", "gif", "webp", "avif", "bmp"];
/// The manifest in a channel's media folder
pub const MANIFEST: &str = "media.jsonl";
/// The media folder in the knowledge folder; Discord's files are in its
/// `discord/<guild>/<channel>/`
pub const MEDIA: &str = "media";

/// What kind of file an attachment is
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Video,
    Image,
    Other,
}

impl fmt::Display for Kind {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Kind::Video => write!(f, "video"),
            Kind::Image => write!(f, "image"),
            Kind::Other => write!(f, "other"),
        }
    }
}

/// The extension of a file name, lower case, without the query of a link
fn extension(name: &str) -> String {
    let name = name.split(['?', '#']).next().unwrap_or_default();
    name.rsplit_once('.')
        .map(|(_, e)| e.to_lowercase())
        .unwrap_or_default()
}

/// Video or image by the content type, else by the file name
pub fn kind_of(content_type: Option<&str>, filename: &str) -> Kind {
    if let Some(t) = content_type {
        if t.starts_with("video/") {
            return Kind::Video;
        }
        if t.starts_with("image/") {
            return Kind::Image;
        }
    }
    let ext = extension(filename);
    if VIDEO_EXTENSIONS.contains(&ext.as_str()) {
        Kind::Video
    } else if IMAGE_EXTENSIONS.contains(&ext.as_str()) {
        Kind::Image
    } else {
        Kind::Other
    }
}

/// A downloaded file, a line of `media.jsonl`
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Entry {
    pub message_id: String,
    pub attachment_id: String,
    pub filename: String,
    pub size: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub content_type: Option<String>,
    /// Below the manifest's folder: `<message id>/<file name>`
    pub path: String,
    pub sha256: String,
}

impl Entry {
    /// Video or image, as its attachment was ([`kind_of`])
    pub fn kind(&self) -> Kind {
        kind_of(self.content_type.as_deref(), &self.filename)
    }
}

/// What a channel's media folder holds, by attachment id
#[derive(Clone, Debug, Default)]
pub struct Manifest {
    dir: PathBuf,
    entries: BTreeMap<String, Entry>,
}

impl Manifest {
    /// The manifest of the media folder `dir`, or an empty one
    pub fn load(dir: &Path) -> Result<Self> {
        let path = dir.join(MANIFEST);
        let mut entries = BTreeMap::new();
        if path.is_file() {
            let text = std::fs::read_to_string(&path)
                .with_context(|| alloc::format!("reading {}", path.display()))?;
            for line in text.lines().filter(|l| !l.trim().is_empty()) {
                if let Ok(e) = serde_json::from_str::<Entry>(line) {
                    entries.insert(e.attachment_id.clone(), e);
                }
            }
        }
        Ok(Manifest {
            dir: dir.to_path_buf(),
            entries,
        })
    }

    pub fn dir(&self) -> &Path {
        &self.dir
    }

    /// Whether an attachment's file is here and whole (the manifest names
    /// it, and the file has its size)
    pub fn has(&self, attachment_id: &str) -> bool {
        self.entries.get(attachment_id).is_some_and(|e| {
            std::fs::metadata(self.dir.join(&e.path)).is_ok_and(|m| m.len() == e.size)
        })
    }

    /// The entry of an attachment id
    pub fn get(&self, attachment_id: &str) -> Option<&Entry> {
        self.entries.get(attachment_id)
    }

    /// Every file listed, by attachment id
    pub fn entries(&self) -> impl Iterator<Item = &Entry> {
        self.entries.values()
    }

    /// Bytes of the files listed
    pub fn bytes(&self) -> u64 {
        self.entries.values().map(|e| e.size).sum()
    }

    pub fn len(&self) -> usize {
        self.entries.len()
    }

    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    /// Records a downloaded file: a line appended to the manifest
    pub fn add(&mut self, entry: Entry) -> Result<()> {
        std::fs::create_dir_all(&self.dir)?;
        let path = self.dir.join(MANIFEST);
        let mut file = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(&path)
            .with_context(|| alloc::format!("opening {}", path.display()))?;
        let mut line = serde_json::to_string(&entry)?;
        line.push('\n');
        file.write_all(line.as_bytes())?;
        self.entries.insert(entry.attachment_id.clone(), entry);
        Ok(())
    }
}

/// SHA-256 of a file, hex
pub fn sha256_file(path: &Path) -> Result<String> {
    let mut file =
        std::fs::File::open(path).with_context(|| alloc::format!("reading {}", path.display()))?;
    let mut hasher = sha2::Sha256::new();
    let mut buf = alloc::vec![0u8; 1 << 20];
    loop {
        let n = file.read(&mut buf)?;
        if n == 0 {
            break;
        }
        hasher.update(&buf[..n]);
    }
    Ok(alloc::format!("{:x}", hasher.finalize()))
}

/// Gigabytes with one decimal (`412.5 GB`), megabytes below one
pub fn size(bytes: u64) -> String {
    let gb = bytes as f64 / 1e9;
    if gb >= 1.0 {
        alloc::format!("{gb:.1} GB")
    } else {
        alloc::format!("{:.0} MB", bytes as f64 / 1e6)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn kinds() {
        assert_eq!(kind_of(None, "run.MP4"), Kind::Video);
        assert_eq!(kind_of(Some("video/webm"), "x"), Kind::Video);
        assert_eq!(kind_of(None, "shot.PNG"), Kind::Image);
        assert_eq!(kind_of(Some("image/png"), "x.bin"), Kind::Image);
        assert_eq!(kind_of(None, "notes.txt"), Kind::Other);
        assert_eq!(kind_of(None, "a.mp4?ex=1"), Kind::Video);
    }

    #[test]
    fn a_manifest_lists_whole_files() {
        let dir = std::env::temp_dir().join(alloc::format!(
            "cuttlefish-media-manifest-{}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        let mut m = Manifest::load(&dir).unwrap();
        assert!(m.is_empty());
        assert!(!m.has("7"));
        std::fs::create_dir_all(dir.join("100")).unwrap();
        std::fs::write(dir.join("100/run.mp4"), b"12345").unwrap();
        m.add(Entry {
            message_id: String::from("100"),
            attachment_id: String::from("7"),
            filename: String::from("run.mp4"),
            size: 5,
            content_type: Some(String::from("video/mp4")),
            path: String::from("100/run.mp4"),
            sha256: sha256_file(&dir.join("100/run.mp4")).unwrap(),
        })
        .unwrap();
        assert!(m.has("7"));
        assert_eq!(m.bytes(), 5);
        // Read back; a file of the wrong size is not "there"
        let again = Manifest::load(&dir).unwrap();
        assert_eq!(again.len(), 1);
        assert_eq!(again.get("7").unwrap().kind(), Kind::Video);
        assert_eq!(
            again.get("7").unwrap().sha256,
            "5994471abb01112afcc18159f6cc74b4f511b99806da59b3caf5a9c173cacfc5"
        );
        std::fs::write(dir.join("100/run.mp4"), b"123").unwrap();
        assert!(!again.has("7"));
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn sizes_in_words() {
        assert_eq!(size(4_000_000_000), "4.0 GB");
        assert_eq!(size(2_000_000), "2 MB");
    }
}
