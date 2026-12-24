//! Subtitles kept beside a downloaded video, under the same name: every
//! player finds them there, with or without a connection.

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::Duration;

use freeflix_http::WreqHttpClient;

use super::subtitles::{find_subtitles, SubtitleOption};

/// "fr", "en", or empty when they are not wanted.
static WANTED: Mutex<String> = Mutex::new(String::new());

#[flutter_rust_bridge::frb(sync)]
pub fn set_download_subtitles(language: String) {
    if let Ok(mut wanted) = WANTED.lock() {
        *wanted = language;
    }
}

/// Subtitles lying beside this video.
#[flutter_rust_bridge::frb(sync)]
pub fn local_subtitles(path: String) -> Vec<SubtitleOption> {
    beside(Path::new(&path))
        .into_iter()
        .map(|file| {
            let name = file.file_stem().unwrap_or_default().to_string_lossy().into_owned();
            let language = name.rsplit('.').next().unwrap_or_default().to_string();
            SubtitleOption {
                source: "Téléchargés".to_string(),
                label: language.clone(),
                language,
                url: file.to_string_lossy().into_owned(),
            }
        })
        .collect()
}

/// `Titre.fr.srt` and `Titre.en.vtt` go with `Titre.mp4`.
fn beside(video: &Path) -> Vec<PathBuf> {
    let (Some(folder), Some(stem)) = (video.parent(), video.file_stem()) else {
        return Vec::new();
    };
    let start = format!("{}.", stem.to_string_lossy());
    let mut files: Vec<PathBuf> = fs::read_dir(folder)
        .into_iter()
        .flatten()
        .flatten()
        .map(|entry| entry.path())
        .filter(|file| {
            let name = file.file_name().unwrap_or_default().to_string_lossy().into_owned();
            name.strip_prefix(&start).is_some_and(|end| {
                end.split_once('.').is_some_and(|(language, kind)| {
                    (2..=3).contains(&language.len()) && matches!(kind, "srt" | "vtt")
                })
            })
        })
        .collect();
    files.sort();
    files
}

/// They go with the video.
pub(crate) fn remove(video: &Path) {
    for file in beside(video) {
        let _ = fs::remove_file(file);
    }
}

/// The name of the file, `None` for a page or an archive.
fn target(video: &Path, language: &str, text: &str) -> Option<PathBuf> {
    if !text.contains("-->") {
        return None;
    }
    let vtt = text.trim_start_matches('\u{feff}').trim_start().starts_with("WEBVTT");
    let kind = if vtt { "vtt" } else { "srt" };
    Some(video.with_file_name(format!(
        "{}.{language}.{kind}",
        video.file_stem()?.to_string_lossy()
    )))
}

/// Look them up once the video is there. A failure is not one of the video.
pub(crate) fn fetch(video: PathBuf, folder: String, title: String) {
    let language = WANTED.lock().map(|wanted| wanted.clone()).unwrap_or_default();
    if language.is_empty() {
        return;
    }
    std::thread::spawn(move || {
        let Ok(runtime) = tokio::runtime::Builder::new_current_thread().enable_all().build() else {
            return;
        };
        let (series, season) = folder.split_once('/').unwrap_or(("", ""));
        let film = series.is_empty();
        let found = runtime.block_on(async {
            // The year of a film tells it from another of the same name.
            let search = find_subtitles(
                if film { title.clone() } else { series.to_string() },
                season.to_string(),
                title.clone(),
                film,
                language.clone(),
            );
            tokio::time::timeout(Duration::from_secs(60), search).await.unwrap_or_default()
        });
        let Ok(http) = WreqHttpClient::new() else {
            return;
        };
        for option in found.iter().take(3) {
            let answer = freeflix_http::block_on_io(async {
                tokio::time::timeout(Duration::from_secs(20), async {
                    let answer = http.open(&option.url, &[]).await.ok()?;
                    if answer.status != 200 {
                        return None;
                    }
                    answer.bytes().await.ok()
                })
                .await
                .ok()
                .flatten()
            });
            let Ok(Some(body)) = answer else {
                continue;
            };
            let text = readable(&body);
            if let Some(path) = target(&video, &language, &text) {
                if video.is_file() && fs::write(path, &text).is_ok() {
                    return;
                }
            }
        }
    });
}

/// Many French subtitles are not in UTF-8: read as such, every accent is lost.
fn readable(body: &[u8]) -> String {
    let wide = |body: &[u8], read: fn([u8; 2]) -> u16| {
        let units: Vec<u16> = body.chunks_exact(2).map(|two| read([two[0], two[1]])).collect();
        String::from_utf16_lossy(&units)
    };
    match body {
        [0xff, 0xfe, rest @ ..] => return wide(rest, u16::from_le_bytes),
        [0xfe, 0xff, rest @ ..] => return wide(rest, u16::from_be_bytes),
        _ => {}
    }
    match std::str::from_utf8(body) {
        Ok(text) => text.to_string(),
        // Windows-1252, the usual one in western Europe.
        Err(_) => body
            .iter()
            .map(|byte| match byte {
                0x80 => '€',
                0x85 => '…',
                0x8c => 'Œ',
                0x91 | 0x92 => '’',
                0x93 => '“',
                0x94 => '”',
                0x96 => '–',
                0x97 => '—',
                0x9c => 'œ',
                0x9f => 'Ÿ',
                other => char::from(*other),
            })
            .collect(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn subtitles_follow_their_video() {
        let root = std::env::temp_dir().join(format!("freeflix-sidecar-{}", std::process::id()));
        fs::create_dir_all(&root).unwrap();
        let video = root.join("From - S01E03 - 1080p.mp4");
        let srt = "1\n00:00:01,000 --> 00:00:02,000\nBonjour";
        let path = target(&video, "fr", srt).unwrap();
        assert!(path.ends_with("From - S01E03 - 1080p.fr.srt"));
        assert!(target(&video, "en", "WEBVTT\n\n00:01.000 --> 00:02.000\nHi")
            .unwrap()
            .ends_with("From - S01E03 - 1080p.en.vtt"));
        assert!(target(&video, "fr", "<html>").is_none());
        for file in [&video, &path, &root.join("From - S01E04 - 1080p.fr.srt")] {
            fs::write(file, srt).unwrap();
        }
        let found = local_subtitles(video.to_string_lossy().into_owned());
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].language, "fr");
        remove(&video);
        assert!(!path.exists() && video.exists());
        assert!(root.join("From - S01E04 - 1080p.fr.srt").exists());
        fs::remove_dir_all(root).unwrap();
        assert_eq!(readable("déjà".as_bytes()), "déjà");
        assert_eq!(readable(b"d\xe9j\xe0, c\x9cur"), "déjà, cœur");
        assert_eq!(readable(b"\xff\xfed\x00\xe9\x00"), "dé");
    }
}
