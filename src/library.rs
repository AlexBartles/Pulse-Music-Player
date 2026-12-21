use lofty::{file::{AudioFile, TaggedFileExt}, tag::Accessor};
use serde::{Deserialize, Serialize};
use std::{path::{Path, PathBuf}, sync::mpsc::Sender};
use walkdir::WalkDir;

#[derive(Clone, Serialize, Deserialize)]
pub struct Track {
    pub path: PathBuf,
    pub title: String,
    pub artist: String,
    pub album: String,
    pub seconds: f32,
    #[serde(default)]
    pub number: Option<u32>,
    #[serde(default)]
    pub number_checked: bool,
}

impl Track {
    pub fn read(path: PathBuf) -> Self {
        let mut track = Self {
            title: path.file_stem().unwrap_or_default().to_string_lossy().into_owned(),
            path,
            artist: "Unknown artist".into(),
            album: "Unknown album".into(),
            seconds: 0.0,
            number: None,
            number_checked: true,
        };
        if let Ok(file) = lofty::read_from_path(&track.path) {
            track.seconds = file.properties().duration().as_secs_f32();
            if let Some(tag) = file.primary_tag().or_else(|| file.first_tag()) {
                track.number = tag.track();
                if let Some(s) = tag.title().filter(|s| !s.trim().is_empty()) {
                    track.title = s.trim().to_owned();
                }
                if let Some(s) = tag.artist().filter(|s| !s.trim().is_empty()) {
                    track.artist = s.trim().to_owned();
                }
                if let Some(s) = tag.album().filter(|s| !s.trim().is_empty()) {
                    track.album = s.trim().to_owned();
                }
            }
        }
        track
    }
}

pub fn supported(path: &Path) -> bool {
    path.extension()
        .and_then(|s| s.to_str())
        .map(|s| matches!(s.to_ascii_lowercase().as_str(), "mp3" | "flac" | "wav" | "ogg" | "m4a" | "aac" | "mp4" | "aiff" | "aif"))
        .unwrap_or(false)
}

pub fn scan(paths: Vec<PathBuf>, tx: Sender<Vec<Track>>) {
    std::thread::spawn(move || {
        let mut batch = Vec::new();
        for root in paths {
            for entry in WalkDir::new(root).follow_links(false).into_iter().filter_map(Result::ok) {
                if entry.file_type().is_file() && supported(entry.path()) {
                    let path = entry.path().canonicalize().unwrap_or_else(|_| entry.path().to_owned());
                    batch.push(Track::read(path));
                    if batch.len() >= 64 && tx.send(std::mem::take(&mut batch)).is_err() {
                        return;
                    }
                }
            }
        }
        if !batch.is_empty() {
            let _ = tx.send(batch);
        }
    });
}

pub fn cover(path: &Path) -> Option<image::RgbaImage> {
    let file = lofty::read_from_path(path).ok();
    if let Some(file) = file.as_ref() {
        if let Some(picture) = file
            .primary_tag()
            .or_else(|| file.first_tag())
            .and_then(|tag| tag.pictures().first())
        {
            if let Ok(img) = image::load_from_memory(picture.data()) {
                return Some(img.thumbnail(512, 512).to_rgba8());
            }
        }
    }
    let parent = path.parent()?;
    for name in [
        "cover.jpg",
        "folder.jpg",
        "cover.jpeg",
        "folder.jpeg",
        "cover.png",
        "folder.png",
        "front.jpg",
        "front.jpeg",
        "front.png",
        "album.jpg",
        "album.png",
    ] {
        if let Ok(img) = image::open(parent.join(name)) {
            return Some(img.thumbnail(512, 512).to_rgba8());
        }
    }
    // Case-insensitive fallback for Linux filesystems (e.g. Cover.JPG, Folder.png).
    if let Ok(entries) = std::fs::read_dir(parent) {
        for entry in entries.filter_map(Result::ok) {
            let candidate = entry.path();
            let Some(stem) = candidate.file_stem().and_then(|s| s.to_str()) else { continue; };
            let Some(ext) = candidate.extension().and_then(|s| s.to_str()) else { continue; };
            if matches!(stem.to_ascii_lowercase().as_str(), "cover" | "folder" | "front" | "album")
                && matches!(ext.to_ascii_lowercase().as_str(), "jpg" | "jpeg" | "png" | "webp")
            {
                if let Ok(img) = image::open(&candidate) {
                    return Some(img.thumbnail(512, 512).to_rgba8());
                }
            }
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn supported_extensions() {
        assert!(supported(Path::new("song.mp3")));
        assert!(supported(Path::new("SONG.FLAC")));
        assert!(supported(Path::new("track.m4a")));
        assert!(!supported(Path::new("cover.jpg")));
        assert!(!supported(Path::new("notes.txt")));
    }

    #[test]
    fn fallback_metadata_for_missing_file() {
        let track = Track::read(PathBuf::from("/nonexistent/My Song.mp3"));
        assert_eq!(track.title, "My Song");
        assert_eq!(track.artist, "Unknown artist");
        assert_eq!(track.album, "Unknown album");
    }
}
