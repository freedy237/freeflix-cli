//! Pages of series kept from one launch to the next. They are shown at once,
//! while the source is asked again: never instead of asking it.

use std::fs;
use std::path::PathBuf;
use std::sync::Mutex;
use std::time::{SystemTime, UNIX_EPOCH};

use serde_json::{json, Map, Value};

use super::media::{
    EpisodeOption, Header, LanguageEpisodes, MediaDetail, MediaInfo, PlayOption, SeasonDetail,
    SeasonRef,
};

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

const SEASONS_KEPT: usize = 40;

/// One file for each season: some have a thousand episodes.
fn season_path(source: &str, url: &str) -> Option<PathBuf> {
    // The end of an address is what tells it from the others.
    let name: String = format!("{source}|{url}")
        .chars()
        .map(|letter| if letter.is_ascii_alphanumeric() { letter } else { '_' })
        .collect();
    let end = &name[name.len().saturating_sub(150)..];
    Some(super::state::state_dir().ok()?.join("gui-seasons").join(format!("{end}.json")))
}

/// The episodes as they were the last time. The source is still to be asked:
/// their players may have changed.
pub fn known_season(source: String, url: String) -> Option<SeasonDetail> {
    let text = fs::read_to_string(season_path(&source, &url)?).ok()?;
    let entry: Value = serde_json::from_str(&text).ok()?;
    let same = entry["source"] == source.as_str() && entry["asked"] == url.as_str();
    let fresh = now().saturating_sub(entry["at"].as_u64()?) < LIFETIME;
    (same && fresh).then(|| season_from_json(&entry)).flatten()
}

pub(crate) fn remember_season(source: &str, url: &str, season: &SeasonDetail) {
    let (Some(path), Ok(_writing)) = (season_path(source, url), WRITING.lock()) else {
        return;
    };
    let Some(folder) = path.parent() else { return };
    let mut entry = season_to_json(season);
    entry["at"] = json!(now());
    entry["source"] = json!(source);
    entry["asked"] = json!(url);
    let partial = path.with_extension("part");
    let _ = fs::create_dir_all(folder);
    if fs::write(&partial, entry.to_string()).is_ok() {
        let _ = fs::rename(partial, &path);
    }
    let mut kept: Vec<_> = fs::read_dir(folder)
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|file| Some((file.metadata().ok()?.modified().ok()?, file.path())))
        .collect();
    kept.sort();
    for (_, old) in kept.iter().rev().skip(SEASONS_KEPT) {
        let _ = fs::remove_file(old);
    }
}

fn season_to_json(season: &SeasonDetail) -> Value {
    let player = |one: &PlayOption| {
        let headers: Vec<Value> = one.headers.iter().map(|h| json!([h.name, h.value])).collect();
        json!([one.name, one.url, one.language, one.slot_json, headers])
    };
    let groups: Vec<Value> = season
        .groups
        .iter()
        .map(|group| {
            let episodes: Vec<Value> = group
                .episodes
                .iter()
                .map(|episode| {
                    let players: Vec<Value> = episode.players.iter().map(player).collect();
                    json!([episode.title, episode.url, players])
                })
                .collect();
            json!([group.language, episodes])
        })
        .collect();
    json!({ "title": season.title, "url": season.url, "groups": groups })
}

fn season_from_json(entry: &Value) -> Option<SeasonDetail> {
    let text = |value: &Value| value.as_str().map(str::to_string);
    let player = |one: &Value| {
        let headers = one[4].as_array()?.iter();
        Some(PlayOption {
            name: text(&one[0])?,
            url: text(&one[1])?,
            language: text(&one[2])?,
            slot_json: text(&one[3])?,
            headers: headers
                .map(|header| Some(Header { name: text(&header[0])?, value: text(&header[1])? }))
                .collect::<Option<_>>()?,
            decryption_key: String::new(),
        })
    };
    let episode = |one: &Value| {
        Some(EpisodeOption {
            title: text(&one[0])?,
            url: text(&one[1])?,
            players: one[2].as_array()?.iter().map(player).collect::<Option<_>>()?,
        })
    };
    let group = |one: &Value| {
        Some(LanguageEpisodes {
            language: text(&one[0])?,
            episodes: one[1].as_array()?.iter().map(episode).collect::<Option<_>>()?,
        })
    };
    Some(SeasonDetail {
        title: text(&entry["title"])?,
        url: text(&entry["url"])?,
        groups: entry["groups"].as_array()?.iter().map(group).collect::<Option<_>>()?,
    })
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
    fn a_season_comes_back_whole() {
        let season = SeasonDetail {
            title: "Saison 1".into(),
            url: "https://a/s1".into(),
            groups: vec![LanguageEpisodes {
                language: "vf".into(),
                episodes: vec![EpisodeOption {
                    title: "Épisode 1".into(),
                    url: String::new(),
                    players: vec![PlayOption {
                        name: "Un".into(),
                        url: "https://p/1".into(),
                        headers: vec![Header { name: "Referer".into(), value: "https://a/".into() }],
                        language: "VF".into(),
                        slot_json: "{}".into(),
                        decryption_key: String::new(),
                    }],
                }],
            }],
        };
        let again = season_from_json(&season_to_json(&season)).unwrap();
        assert_eq!(format!("{again:?}"), format!("{season:?}"));
        assert!(season_from_json(&json!({"title": "x", "url": "y", "groups": [["vf"]]})).is_none());
    }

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
