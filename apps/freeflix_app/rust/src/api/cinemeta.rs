//! Minimal Cinemeta client shared by GoldenMS and Papystreaming.
//!
//! Cinemeta is the Stremio addon that maps IMDb ids to metadata (+ TMDB ids and
//! episode lists). The terminal reads it directly; the app uses the same
//! endpoints with the shared browser-emulating HTTP client.

use std::sync::Arc;

use freeflix_http::HttpClient;
use serde_json::Value;

const BASE: &str = "https://v3-cinemeta.strem.io";

#[derive(Clone, Debug)]
pub(crate) struct CinemetaItem {
    pub id: String,
    pub name: String,
    pub poster: String,
    pub release_info: String,
}

#[derive(Clone, Debug)]
pub(crate) struct CinemetaVideo {
    pub season: u32,
    pub episode: u32,
    pub name: String,
}

fn encoded(text: &str) -> String {
    url::form_urlencoded::byte_serialize(text.as_bytes())
        .collect::<String>()
        .replace('+', "%20")
}

fn media_type(is_movie: bool) -> &'static str {
    if is_movie {
        "movie"
    } else {
        "series"
    }
}

/// Search the Cinemeta top catalog for a title. Network/parse failures return
/// an empty list, like the terminal's `search_cinemeta`.
pub(crate) async fn search(
    http: &Arc<dyn HttpClient>,
    title: &str,
    is_movie: bool,
) -> Vec<CinemetaItem> {
    try_search(http, title, is_movie).await.unwrap_or_default()
}

/// Same, `None` when the site did not answer: that is not "nothing found".
pub(crate) async fn try_search(
    http: &Arc<dyn HttpClient>,
    title: &str,
    is_movie: bool,
) -> Option<Vec<CinemetaItem>> {
    let title = title.trim();
    if title.is_empty() {
        return Some(Vec::new());
    }
    let url = format!(
        "{BASE}/catalog/{}/top/search={}.json",
        media_type(is_movie),
        encoded(title)
    );
    let response = http.get(&url).await.ok()?;
    (response.status == 200).then(|| parse_search(&response.body))
}

/// The most watched titles of a genre.
pub(crate) async fn top(
    http: &Arc<dyn HttpClient>,
    genre: &str,
    is_movie: bool,
) -> Vec<CinemetaItem> {
    let url = format!("{BASE}/catalog/{}/top/genre={genre}.json", media_type(is_movie));
    match http.get(&url).await {
        Ok(answer) if answer.status == 200 => parse_search(&answer.body),
        _ => Vec::new(),
    }
}

fn parse_search(body: &str) -> Vec<CinemetaItem> {
    let Ok(value) = serde_json::from_str::<Value>(body) else {
        return Vec::new();
    };
    let Some(metas) = value.get("metas").and_then(Value::as_array) else {
        return Vec::new();
    };
    metas
        .iter()
        .filter_map(|meta| {
            let id = self::string_field(meta, "id");
            let id = if id.is_empty() {
                self::string_field(meta, "imdb_id")
            } else {
                id
            };
            if id.is_empty() {
                return None;
            }
            let name = self::string_field(meta, "name");
            let name = if name.is_empty() {
                self::string_field(meta, "title")
            } else {
                name
            };
            let mut release_info = self::string_field(meta, "releaseInfo");
            if release_info.is_empty() {
                release_info = self::string_field(meta, "year");
            }
            Some(CinemetaItem {
                id,
                name,
                poster: self::string_field(meta, "poster"),
                release_info,
            })
        })
        .collect()
}

/// Fetch `/meta/{movie|series}/{imdb}.json` and return the `meta` object.
pub(crate) async fn detail(
    http: &Arc<dyn HttpClient>,
    imdb_id: &str,
    is_movie: bool,
) -> Option<Value> {
    let imdb_id = imdb_id.trim();
    if imdb_id.is_empty() {
        return None;
    }
    let url = format!(
        "{BASE}/meta/{}/{}.json",
        media_type(is_movie),
        encoded(imdb_id)
    );
    if let Some(meta) = KNOWN.lock().ok().and_then(|known| known.get(&url).cloned()) {
        return Some(meta);
    }
    // Without this page there is neither film nor episode: one refusal of a
    // busy site is not an answer.
    for pause in [400, 1200, 0] {
        match http.get(&url).await {
            Ok(answer) if answer.status == 200 => {
                let value = serde_json::from_str::<Value>(&answer.body).ok()?;
                let meta = value.get("meta").filter(|meta| meta.is_object()).cloned()?;
                if let Ok(mut known) = KNOWN.lock() {
                    if known.len() >= 60 {
                        known.clear();
                    }
                    known.insert(url, meta.clone());
                }
                return Some(meta);
            }
            Ok(answer) if answer.status == 404 => return None,
            _ if pause > 0 => tokio::time::sleep(std::time::Duration::from_millis(pause)).await,
            _ => {}
        }
    }
    None
}

/// Pages already read since the app was opened.
static KNOWN: std::sync::LazyLock<std::sync::Mutex<std::collections::HashMap<String, Value>>> =
    std::sync::LazyLock::new(Default::default);

fn json_string(value: &Value) -> String {
    match value {
        Value::String(text) => text.trim().to_string(),
        Value::Number(number) => number.to_string(),
        _ => String::new(),
    }
}

pub(crate) fn string_field(meta: &Value, key: &str) -> String {
    meta.get(key).map(json_string).unwrap_or_default()
}

pub(crate) fn list_field(meta: &Value, key: &str) -> Vec<String> {
    match meta.get(key) {
        Some(Value::Array(items)) => items
            .iter()
            .filter_map(|item| match item {
                Value::String(text) if !text.trim().is_empty() => Some(text.trim().to_string()),
                Value::Number(number) => Some(number.to_string()),
                _ => None,
            })
            .collect(),
        Some(Value::String(text)) if !text.trim().is_empty() => vec![text.trim().to_string()],
        _ => Vec::new(),
    }
}

pub(crate) fn title(meta: &Value) -> String {
    let name = string_field(meta, "name");
    if name.is_empty() {
        string_field(meta, "title")
    } else {
        name
    }
}

pub(crate) fn poster(meta: &Value) -> String {
    string_field(meta, "poster")
}

pub(crate) fn year(meta: &Value) -> String {
    let year = string_field(meta, "year");
    if !year.is_empty() {
        return year;
    }
    let release = string_field(meta, "releaseInfo");
    release
        .chars()
        .skip_while(|character| !character.is_ascii_digit())
        .take(4)
        .collect()
}

pub(crate) fn tmdb_id(meta: &Value) -> Option<String> {
    let value = meta.get("moviedb_id")?;
    let id = json_string(value);
    if id.is_empty() {
        None
    } else {
        Some(id)
    }
}

pub(crate) fn videos(meta: &Value) -> Vec<CinemetaVideo> {
    let Some(items) = meta.get("videos").and_then(Value::as_array) else {
        return Vec::new();
    };
    items
        .iter()
        .filter_map(|video| {
            let season = video.get("season").and_then(Value::as_u64).unwrap_or(0) as u32;
            let episode = video.get("episode").and_then(Value::as_u64).unwrap_or(0) as u32;
            if episode == 0 {
                return None;
            }
            let mut name = video
                .get("name")
                .and_then(Value::as_str)
                .map(str::trim)
                .unwrap_or("")
                .to_string();
            if name.is_empty() {
                name = format!("Episode {episode}");
            }
            Some(CinemetaVideo {
                season,
                episode,
                name,
            })
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn search_and_meta_fields_parse() {
        let body = r#"{"metas":[
            {"id":"tt1396","name":"Breaking Bad","poster":"https://img/p.jpg","releaseInfo":"2008-2013"},
            {"id":"tt0001","name":"No poster","year":2010},
            {"name":"missing id"}
        ]}"#;
        let items = parse_search(body);
        assert_eq!(items.len(), 2);
        assert_eq!(items[0].id, "tt1396");
        assert_eq!(items[0].name, "Breaking Bad");
        assert_eq!(items[0].release_info, "2008-2013");
        assert_eq!(items[1].release_info, "2010");

        let meta = serde_json::json!({
            "name":"Breaking Bad",
            "moviedb_id": 1396,
            "year": "2008",
            "genres": ["Drama"],
            "videos": [
                {"season":1,"episode":2,"name":"Cat's in the Bag..."},
                {"season":1,"episode":1,"name":"Pilot"},
                {"season":0,"episode":1,"name":"Special"},
                {"season":1,"episode":0}
            ]
        });
        assert_eq!(title(&meta), "Breaking Bad");
        assert_eq!(year(&meta), "2008");
        assert_eq!(tmdb_id(&meta).as_deref(), Some("1396"));
        assert_eq!(list_field(&meta, "genres"), vec!["Drama"]);
        let videos = videos(&meta);
        assert_eq!(videos.len(), 3);
        assert_eq!(videos[0].episode, 2);
        assert_eq!(videos[0].name, "Cat's in the Bag...");
    }
}
