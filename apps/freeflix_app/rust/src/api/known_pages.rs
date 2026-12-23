//! Pages of series kept from one launch to the next. They are shown at once,
//! while the source is asked again: never instead of asking it.

use std::fs;
use std::path::PathBuf;
use std::sync::Mutex;
use std::time::{SystemTime, UNIX_EPOCH};

use serde_json::{json, Map, Value};

use super::media::{MediaDetail, MediaInfo, SeasonRef};

const KEPT: usize = 60;
const LIFETIME: u64 = 30 * 24 * 3600;
static WRITING: Mutex<()> = Mutex::new(());

fn path() -> Option<PathBuf> {
    Some(super::state::state_dir().ok()?.join("gui-pages.json"))
}

fn load() -> Map<String, Value> {
    path()
        .and_then(|path| fs::read_to_string(path).ok())
        .and_then(|text| serde_json::from_str(&text).ok())
        .unwrap_or_default()
}

fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |age| age.as_secs())
}

/// The page as it was the last time, without its players: their links do not
/// live long.
pub fn known_page(source: String, url: String) -> Option<MediaDetail> {
    let all = load();
    let entry = all.get(&format!("{source}|{url}"))?;
    let fresh = now().saturating_sub(entry["at"].as_u64()?) < LIFETIME;
    fresh.then(|| from_json(entry)).flatten()
}

pub(crate) fn remember(asked: &str, page: &MediaDetail) {
    if page.seasons.is_empty() {
        return;
    }
    let (Some(path), Ok(_writing)) = (path(), WRITING.lock()) else {
        return;
    };
    let mut all = load();
    all.insert(format!("{}|{asked}", page.source), to_json(page, now()));
    while all.len() > KEPT {
        let oldest = all
            .iter()
            .min_by_key(|(_, entry)| entry["at"].as_u64().unwrap_or(0))
            .map(|(key, _)| key.clone());
        match oldest {
            Some(key) => all.remove(&key),
            None => break,
        };
    }
    // Never half a file, even if the application is closed now.
    let partial = path.with_extension("part");
    if fs::write(&partial, Value::Object(all).to_string()).is_ok() {
        let _ = fs::rename(partial, path);
    }
}

fn to_json(page: &MediaDetail, at: u64) -> Value {
    let info = &page.info;
    let seasons: Vec<Value> = page
        .seasons
        .iter()
        .map(|season| json!([season.title, season.url]))
        .collect();
    json!({
        "at": at, "source": page.source, "title": page.title, "url": page.url,
        "image": page.image, "kind": page.kind, "seasons": seasons,
        "synopsis": info.synopsis, "genres": info.genres, "year": info.year,
        "original_title": info.original_title, "cast": info.cast,
        "directors": info.directors, "runtime": info.runtime,
        "rating": info.rating, "status": info.status,
        "trailer_url": info.trailer_url, "quality": info.quality,
        "languages": info.languages,
    })
}

fn from_json(entry: &Value) -> Option<MediaDetail> {
    let text = |name: &str| entry[name].as_str().unwrap_or_default().to_string();
    let list = |name: &str| -> Vec<String> {
        entry[name]
            .as_array()
            .map(|all| all.iter().filter_map(|v| v.as_str().map(str::to_string)).collect())
            .unwrap_or_default()
    };
    let seasons: Vec<SeasonRef> = entry["seasons"]
        .as_array()?
        .iter()
        .filter_map(|season| {
            Some(SeasonRef {
                title: season[0].as_str()?.to_string(),
                url: season[1].as_str()?.to_string(),
            })
        })
        .collect();
    if seasons.is_empty() {
        return None;
    }
    Some(MediaDetail {
        source: text("source"),
        title: text("title"),
        url: text("url"),
        image: text("image"),
        kind: text("kind"),
        info: MediaInfo {
            synopsis: text("synopsis"),
            genres: list("genres"),
            year: text("year"),
            original_title: text("original_title"),
            cast: list("cast"),
            directors: list("directors"),
            runtime: text("runtime"),
            rating: text("rating"),
            status: text("status"),
            trailer_url: text("trailer_url"),
            quality: text("quality"),
            languages: list("languages"),
        },
        players: Vec::new(),
        seasons,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_page_comes_back_without_its_links() {
        let entry = json!({
            "at": 1, "source": "Anime-Sama", "title": "Frieren", "url": "https://a/b",
            "seasons": [["Saison 1", "https://a/b/s1"]], "genres": ["Aventure"]
        });
        let page = from_json(&entry).unwrap();
        assert_eq!(page.seasons[0].title, "Saison 1");
        let again = from_json(&to_json(&page, 5)).unwrap();
        assert_eq!(again.info.genres, ["Aventure"]);
        assert!(again.players.is_empty());
        assert!(from_json(&json!({"at": 1, "seasons": []})).is_none());
    }
}
