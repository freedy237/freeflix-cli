//! External subtitle search (same public sources as the terminal).
//!
//! Uses Cinemeta to map a title to an IMDb id, then the Stremio OpenSubtitles
//! bridge and WYZIE. A provider failure is ignored; an empty list means no
//! subtitle was found.

use std::sync::Arc;

use anyhow::Result;
use freeflix_http::{HttpClient, WreqHttpClient};
use serde_json::Value;

#[derive(Clone, Debug)]
pub struct SubtitleOption {
    pub source: String,
    pub language: String,
    pub label: String,
    pub url: String,
}

fn clean_title(title: &str) -> String {
    let lower = title.to_lowercase();
    for marker in [" - saison", " - season", " - série", " - serie"] {
        if let Some(index) = lower.find(marker) {
            return title[..index].trim().to_string();
        }
    }
    title.trim().to_string()
}

fn last_number(text: &str) -> u32 {
    text.split(|character: char| !character.is_ascii_digit())
        .filter(|part| !part.is_empty())
        .filter_map(|part| part.parse::<u32>().ok())
        .last()
        .unwrap_or(1)
}

fn season_number(title: &str) -> u32 {
    let lower = title.to_lowercase();
    for marker in ["saison", "season"] {
        if let Some(index) = lower.find(marker) {
            let rest = &title[index + marker.len()..];
            let digits: String = rest
                .chars()
                .skip_while(|character| !character.is_ascii_digit())
                .take_while(|character| character.is_ascii_digit())
                .collect();
            if let Ok(number) = digits.parse::<u32>() {
                return number;
            }
        }
    }
    last_number(title)
}

fn episode_number(title: &str) -> u32 {
    let lower = title.to_lowercase();
    let bytes = lower.as_bytes();
    let mut index = 0;
    while index + 3 < bytes.len() {
        if bytes[index] == b's' && bytes[index + 1].is_ascii_digit() {
            let mut cursor = index + 2;
            while cursor < bytes.len() && bytes[cursor].is_ascii_digit() {
                cursor += 1;
            }
            if cursor < bytes.len() && bytes[cursor] == b'e' {
                let mut end = cursor + 1;
                while end < bytes.len() && bytes[end].is_ascii_digit() {
                    end += 1;
                }
                if end > cursor + 1 {
                    if let Ok(number) = lower[cursor + 1..end].parse::<u32>() {
                        return number;
                    }
                }
            }
        }
        index += 1;
    }
    last_number(title)
}

fn encoded(text: &str) -> String {
    url::form_urlencoded::byte_serialize(text.as_bytes()).collect()
}

async fn cinemeta_id(
    http: &Arc<dyn HttpClient>,
    title: &str,
    is_movie: bool,
) -> Option<(String, bool)> {
    let kinds: &[(&str, bool)] = if is_movie {
        &[("movie", true), ("series", false)]
    } else {
        &[("series", false), ("movie", true)]
    };
    let query = encoded(title);
    for (kind, movie) in kinds {
        let url = format!("https://v3-cinemeta.strem.io/catalog/{kind}/top/search={query}.json");
        let Ok(response) = http.get(&url).await else {
            continue;
        };
        if response.status != 200 {
            continue;
        }
        let Ok(value) = serde_json::from_str::<Value>(&response.body) else {
            continue;
        };
        if let Some(imdb) = value
            .get("metas")
            .and_then(|metas| metas.get(0))
            .and_then(|meta| meta.get("imdb_id"))
            .and_then(|id| id.as_str())
        {
            return Some((imdb.to_string(), *movie));
        }
    }
    None
}

/// Raw Cinemeta entry for a title (used to fill missing metadata in fiches).
pub(crate) async fn cinemeta_meta(
    http: &Arc<dyn HttpClient>,
    title: &str,
    is_movie: bool,
) -> Option<Value> {
    let kinds: &[(&str, bool)] = if is_movie {
        &[("movie", true), ("series", false)]
    } else {
        &[("series", false), ("movie", true)]
    };
    for candidate in [clean_title(title), title.trim().to_string()] {
        if candidate.is_empty() {
            continue;
        }
        let query = encoded(&candidate);
        for (kind, _) in kinds {
            let url = format!("https://v3-cinemeta.strem.io/catalog/{kind}/top/search={query}.json");
            let Ok(response) = http.get(&url).await else {
                continue;
            };
            if response.status != 200 {
                continue;
            }
            let Ok(value) = serde_json::from_str::<Value>(&response.body) else {
                continue;
            };
            if let Some(meta) = value.get("metas").and_then(|metas| metas.get(0)) {
                let imdb = meta.get("imdb_id").and_then(|id| id.as_str()).unwrap_or("");
                if imdb.is_empty() {
                    return Some(meta.clone());
                }
                let detail_url = format!("https://v3-cinemeta.strem.io/meta/{kind}/{imdb}.json");
                if let Ok(detail) = http.get(&detail_url).await {
                    if detail.status == 200 {
                        if let Ok(detail_value) = serde_json::from_str::<Value>(&detail.body) {
                            if let Some(full) = detail_value.get("meta") {
                                return Some(full.clone());
                            }
                        }
                    }
                }
                return Some(meta.clone());
            }
        }
    }
    None
}

fn stremio_url(base: &str, imdb: &str, season: Option<u32>, episode: Option<u32>) -> String {
    match (season, episode) {
        (Some(season), Some(episode)) => {
            format!("{base}/subtitles/series/{imdb}:{season}:{episode}.json")
        }
        _ => format!("{base}/subtitles/movie/{imdb}.json"),
    }
}

fn language_matches(candidate: &str, wanted: &str) -> bool {
    let wanted = wanted.trim().to_lowercase();
    if wanted.is_empty() {
        return true;
    }
    let candidate = candidate.to_lowercase();
    if candidate == wanted || candidate.starts_with(&wanted) {
        return true;
    }
    match wanted.as_str() {
        "fr" | "french" => candidate.contains("french") || candidate.contains("français") || candidate.contains("fra") || candidate.contains("fr"),
        "en" | "english" => candidate.contains("english") || candidate.contains("eng") || candidate.contains("en"),
        _ => candidate.split(|c: char| !c.is_ascii_alphanumeric()).any(|part| part == wanted),
    }
}

fn collect_stremio(
    value: &Value,
    source: &str,
    wanted: &str,
    out: &mut Vec<SubtitleOption>,
) {
    let Some(subtitles) = value.get("subtitles").and_then(Value::as_array) else {
        return;
    };
    for subtitle in subtitles {
        let Some(url) = subtitle.get("url").and_then(Value::as_str).filter(|url| !url.is_empty()) else {
            continue;
        };
        let language = subtitle
            .get("lang")
            .or_else(|| subtitle.get("lang_code"))
            .and_then(Value::as_str)
            .unwrap_or("Inconnu")
            .to_string();
        if !language_matches(&language, wanted) {
            continue;
        }
        out.push(SubtitleOption {
            source: source.to_string(),
            language: language.clone(),
            label: format!("{source} - {language}"),
            url: url.to_string(),
        });
    }
}

async fn fetch_stremio(
    http: &Arc<dyn HttpClient>,
    base: &str,
    imdb: &str,
    season: Option<u32>,
    episode: Option<u32>,
    source: &str,
    wanted: &str,
    out: &mut Vec<SubtitleOption>,
) {
    let url = stremio_url(base, imdb, season, episode);
    let Ok(response) = http.get(&url).await else {
        return;
    };
    if response.status != 200 {
        return;
    }
    let Ok(value) = serde_json::from_str::<Value>(&response.body) else {
        return;
    };
    collect_stremio(&value, source, wanted, out);
}

async fn fetch_wyzie(
    http: &Arc<dyn HttpClient>,
    imdb: &str,
    season: Option<u32>,
    episode: Option<u32>,
    wanted: &str,
    out: &mut Vec<SubtitleOption>,
) {
    let mut url = format!("https://sub.wyzie.io/search?id={imdb}&source=all");
    if let (Some(season), Some(episode)) = (season, episode) {
        url.push_str(&format!("&season={season}&episode={episode}"));
    }
    let Ok(response) = http.get(&url).await else {
        return;
    };
    if response.status != 200 {
        return;
    }
    let Ok(Value::Array(items)) = serde_json::from_str::<Value>(&response.body) else {
        return;
    };
    for item in items {
        let Some(url) = item.get("url").and_then(Value::as_str).filter(|url| !url.is_empty()) else {
            continue;
        };
        let language = item
            .get("display")
            .or_else(|| item.get("language"))
            .and_then(Value::as_str)
            .unwrap_or("Inconnu")
            .to_string();
        if !language_matches(&language, wanted) {
            continue;
        }
        out.push(SubtitleOption {
            source: "WYZIE".to_string(),
            language: language.clone(),
            label: format!("WYZIE - {language}"),
            url: url.to_string(),
        });
    }
}

async fn find_inner(
    series_title: String,
    season_title: String,
    episode_title: String,
    is_movie: bool,
    language: String,
) -> Result<Vec<SubtitleOption>> {
    let client = WreqHttpClient::new()?;
    let http: Arc<dyn HttpClient> = Arc::new(client);
    let titles = [clean_title(&series_title), series_title.clone()];
    let mut resolved = None;
    for title in titles {
        if title.is_empty() {
            continue;
        }
        if let Some(value) = cinemeta_id(&http, &title, is_movie).await {
            resolved = Some(value);
            break;
        }
    }
    let Some((imdb, movie)) = resolved else {
        return Ok(Vec::new());
    };
    let (season, episode) = if movie {
        (None, None)
    } else {
        (
            Some(season_number(&season_title)),
            Some(episode_number(&episode_title)),
        )
    };
    let wanted = language.trim().to_string();
    let mut results = Vec::new();
    fetch_stremio(
        &http,
        "https://opensubtitles-v3.strem.io",
        &imdb,
        season,
        episode,
        "OpenSubtitles (Stremio)",
        &wanted,
        &mut results,
    )
    .await;
    fetch_stremio(
        &http,
        "https://opensubtitles.stremio.homes/en%7Cfr%7Chi%7Cde%7Car%7Ctr%7Ces%7Cta%7Cte%7Cru%7Cko/ai-translated=true%7Cfrom=all%7Cauto-adjustment=true",
        &imdb,
        season,
        episode,
        "OpenSubtitles (AI)",
        &wanted,
        &mut results,
    )
    .await;
    fetch_wyzie(&http, &imdb, season, episode, &wanted, &mut results).await;
    let subsense_config = encoded(r#"{"languages":["en","fr","hi","ta","es","ar"],"maxSubtitles":10}"#);
    fetch_stremio(
        &http,
        &format!("https://subsense.nepiraw.com/n0tcjfba-{subsense_config}"),
        &imdb,
        season,
        episode,
        "Subsense",
        &wanted,
        &mut results,
    )
    .await;

    results.sort_by_key(|subtitle| match subtitle.source.as_str() {
        "OpenSubtitles (Stremio)" => 0,
        "OpenSubtitles (AI)" => 1,
        "WYZIE" => 2,
        "Subsense" => 3,
        _ => 9,
    });
    let mut seen = std::collections::BTreeSet::new();
    results.retain(|subtitle| seen.insert(subtitle.url.clone()));
    results.truncate(40);
    Ok(results)
}

pub async fn find_subtitles(
    series_title: String,
    season_title: String,
    episode_title: String,
    is_movie: bool,
    language: String,
) -> Vec<SubtitleOption> {
    tokio::task::spawn_blocking(move || {
        let Ok(runtime) = tokio::runtime::Builder::new_current_thread().enable_all().build() else {
            return Vec::new();
        };
        runtime
            .block_on(find_inner(
                series_title,
                season_title,
                episode_title,
                is_movie,
                language,
            ))
            .unwrap_or_default()
    })
    .await
    .unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn subtitle_numbers() {
        assert_eq!(last_number("Saison 2- 4"), 4);
        assert_eq!(last_number("Épisode 11"), 11);
        assert_eq!(last_number("S01E06"), 6);
        assert_eq!(season_number("Saison 1 · 10 ép"), 1);
        assert_eq!(season_number("FROM - Saison 1"), 1);
        assert_eq!(episode_number("The Crown — S01E06 · The Crown 1x6"), 6);
        assert_eq!(clean_title("FROM - Saison 1"), "FROM");
    }

    #[tokio::test]
    #[ignore]
    async fn subtitles_live() {
        let items = find_subtitles(
            "FROM".to_string(),
            "FROM - Saison 1".to_string(),
            "Episode 1".to_string(),
            false,
            "fr".to_string(),
        )
        .await;
        eprintln!("subtitles: {}", items.len());
        for item in items.iter().take(5) {
            eprintln!("  {} | {} | {}", item.label, item.language, item.url);
        }
        assert!(!items.is_empty());
    }
}
