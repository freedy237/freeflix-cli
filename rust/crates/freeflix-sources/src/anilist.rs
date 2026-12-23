//! Public AniList GraphQL client: search, trending and media by id.
//!
//! Rust port of the read-only parts of `src/freeflix_cli/anilist.py`. Only
//! public catalogue data is fetched; no bearer token is ever sent and no user
//! mutation (progress update, list save, …) is performed.
//!
//! # Public API
//!
//! ```ignore
//! use std::sync::Arc;
//! use freeflix_http::HttpClient;
//! use freeflix_sources::anilist::{media, search, trending, AniListMedia};
//!
//! # async fn demo(http: Arc<dyn HttpClient>) {
//! let results: Vec<AniListMedia> = search(&http, "Frieren").await;
//! let top: Vec<AniListMedia> = trending(&http, 10).await;
//! let one: Option<AniListMedia> = media(&http, 154587).await;
//! # let _ = (results, top, one);
//! # }
//! ```
//!
//! # Limits
//!
//! * One POST to `https://graphql.anilist.co` per query (plus retries) using
//!   `freeflix_http::HttpClient::post_json`; the shared client's browser
//!   fingerprint and timeouts apply.
//! * Transient failures (HTTP 429 / 500 / 502 / 503 / 504 and transport
//!   errors) are retried up to 3 attempts total, with the same 1.5 s / 3 s
//!   backoff as the Python client. Other HTTP errors and GraphQL `errors`
//!   responses are not retried.
//! * `trending` clamps its limit to `1..=25`, like the Python client.
//! * Any failure yields an empty list (`search`, `trending`) or `None`
//!   (`media`); callers handle the empty state.
//! * `rating` is `averageScore / 10` formatted with one decimal (for example
//!   `89` becomes `"8.9"`), or an empty string when AniList has no score.

use std::sync::Arc;
use std::time::Duration;

use freeflix_http::HttpClient;
use serde::Deserialize;
use serde_json::{json, Value};

/// AniList public GraphQL endpoint.
const API_URL: &str = "https://graphql.anilist.co";

/// Request headers: JSON only, deliberately no `Authorization`.
const REQUEST_HEADERS: &[(&str, &str)] = &[
    ("Content-Type", "application/json"),
    ("Accept", "application/json"),
];

/// Maximum number of attempts (initial request included), like Python.
const MAX_ATTEMPTS: usize = 3;

const SEARCH_QUERY: &str = r#"
query ($search: String) {
  Page(page: 1, perPage: 20) {
    media(search: $search, type: ANIME, sort: SEARCH_MATCH) {
      id
      idMal
      title {
        romaji
        english
        native
      }
      coverImage {
        extraLarge
        large
        medium
      }
      description
      genres
      format
      episodes
      status
      seasonYear
      averageScore
      season
      studios {
        nodes {
          name
        }
      }
    }
  }
}
"#;

const TRENDING_QUERY: &str = r#"
query {
  Page(page: 1, perPage: __PER_PAGE__) {
    media(type: ANIME, sort: TRENDING_DESC) {
      id
      title {
        romaji
        english
        native
      }
      coverImage {
        extraLarge
        large
        medium
      }
      description
      genres
      format
      episodes
      status
      seasonYear
      averageScore
      season
      studios {
        nodes {
          name
        }
      }
    }
  }
}
"#;

const MEDIA_QUERY: &str = r#"
query ($mediaId: Int) {
  Media(id: $mediaId) {
    id
    title {
      romaji
      english
      native
    }
    coverImage {
      extraLarge
      large
      medium
    }
    description
    genres
    format
    episodes
    status
    seasonYear
    averageScore
    season
    studios {
      nodes {
        name
      }
    }
  }
}
"#;

const VIEWER_QUERY: &str = r#"
query {
  Viewer {
    id
    name
    avatar {
      large
    }
  }
}
"#;

const WATCHING_QUERY: &str = r#"
query ($userId: Int) {
  MediaListCollection(userId: $userId, type: ANIME, status: CURRENT, sort: UPDATED_TIME_DESC) {
    lists {
      entries {
        mediaId
        progress
        media {
          id
          title {
            romaji
            english
            native
          }
          coverImage {
            extraLarge
            large
            medium
          }
          episodes
          format
          seasonYear
        }
      }
    }
  }
}
"#;

const SAVE_PROGRESS_MUTATION: &str = r#"
mutation ($mediaId: Int, $progress: Int, $status: MediaListStatus) {
  SaveMediaListEntry(mediaId: $mediaId, progress: $progress, status: $status) {
    id
    progress
    status
  }
}
"#;

/// One AniList anime entry, normalized for the GUI.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AniListMedia {
    pub id: i64,
    /// MyAnimeList identifier, only filled by [`search`]; 0 when unknown.
    pub id_mal: i64,
    /// `english` when available, otherwise `romaji`, otherwise `native`.
    pub title: String,
    pub title_romaji: String,
    pub title_english: String,
    pub title_native: String,
    /// Poster URL: `extraLarge` > `large` > `medium`, or empty.
    pub image: String,
    pub synopsis: String,
    pub genres: Vec<String>,
    /// `seasonYear` as a string, or empty when absent.
    pub year: String,
    pub episodes: u32,
    pub format: String,
    pub status: String,
    /// `averageScore / 10` with one decimal, or empty when absent.
    pub rating: String,
    pub studios: Vec<String>,
    pub season: String,
}

/// Search anime by title (AniList `SEARCH_MATCH`, page 1, up to 20 results).
///
/// Returns an empty vector on HTTP, transport or GraphQL failure.
pub async fn search(http: &Arc<dyn HttpClient>, query: &str) -> Vec<AniListMedia> {
    let Some(body) = request_body(http, SEARCH_QUERY, json!({ "search": query })).await else {
        return Vec::new();
    };
    parse_media_list(&body)
}

/// Trending anime right now, clamped to `1..=25` results.
///
/// Returns an empty vector on HTTP, transport or GraphQL failure.
pub async fn trending(http: &Arc<dyn HttpClient>, limit: usize) -> Vec<AniListMedia> {
    let per_page = limit.clamp(1, 25);
    let query = TRENDING_QUERY.replace("__PER_PAGE__", &per_page.to_string());
    let Some(body) = request_body(http, &query, Value::Null).await else {
        return Vec::new();
    };
    parse_media_list(&body)
}

/// Fetch one anime by its AniList id.
///
/// Returns `None` on HTTP, transport or GraphQL failure.
pub async fn media(http: &Arc<dyn HttpClient>, id: i64) -> Option<AniListMedia> {
    let body = request_body(http, MEDIA_QUERY, json!({ "mediaId": id })).await?;
    parse_single_media(&body)
}

/// The authenticated AniList viewer (id, display name, avatar URL).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AniListViewer {
    pub id: i64,
    pub name: String,
    pub avatar: String,
}

/// One `CURRENT` entry from the user's AniList anime list.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AniListWatchingEntry {
    pub media_id: i64,
    /// Episodes watched so far, as stored by AniList.
    pub progress: u32,
    pub title: String,
    pub image: String,
    pub episodes: u32,
    pub format: String,
    pub year: String,
}

/// Validate a bearer token and return the authenticated viewer.
///
/// Public data is never requested with the token. An empty token makes no
/// network request and returns `None`; an invalid/expired token yields `None`
/// (AniList answers 400/401 with GraphQL errors). The token is only placed in
/// the `Authorization` header and is never logged.
pub async fn viewer(http: &Arc<dyn HttpClient>, token: &str) -> Option<AniListViewer> {
    if token.trim().is_empty() {
        return None;
    }
    let body = request_body_with_token(http, VIEWER_QUERY, Value::Null, Some(token)).await?;
    parse_viewer(&body)
}

/// The user's `CURRENT` anime list (`MediaListCollection`), newest update first.
///
/// Flattens AniList's list groups and skips entries without a media id. An
/// empty token makes no network request and returns an empty vector.
pub async fn user_watching(
    http: &Arc<dyn HttpClient>,
    token: &str,
    user_id: i64,
) -> Vec<AniListWatchingEntry> {
    if token.trim().is_empty() || user_id <= 0 {
        return Vec::new();
    }
    let Some(body) = request_body_with_token(
        http,
        WATCHING_QUERY,
        json!({ "userId": user_id }),
        Some(token),
    )
    .await
    else {
        return Vec::new();
    };
    parse_watching(&body)
}

/// Save an episode progress on the user's list (`SaveMediaListEntry`).
///
/// Mirrors the Python client: the entry is forced to `CURRENT`. An empty
/// token makes no network request and returns `false`; AniList errors (for
/// example an expired token) also return `false`. The token is never logged.
pub async fn update_progress(
    http: &Arc<dyn HttpClient>,
    token: &str,
    media_id: i64,
    progress: u32,
) -> bool {
    if token.trim().is_empty() || media_id <= 0 {
        return false;
    }
    let variables = json!({
        "mediaId": media_id,
        "progress": progress,
        "status": "CURRENT",
    });
    let Some(body) =
        request_body_with_token(http, SAVE_PROGRESS_MUTATION, variables, Some(token)).await
    else {
        return false;
    };
    parse_save_progress(&body)
}

fn is_transient(status: u16) -> bool {
    matches!(status, 429 | 500 | 502 | 503 | 504)
}

/// Python-like backoff (1.5 s, then 3 s) without blocking an async worker.
///
/// `freeflix-sources` has no async timer dependency, so the delay runs on a
/// short-lived thread and wakes the task through a `futures` oneshot channel.
async fn backoff(attempt: usize) {
    let millis = 1_500 * (attempt as u64 + 1);
    let (tx, rx) = futures::channel::oneshot::channel::<()>();
    std::thread::spawn(move || {
        std::thread::sleep(Duration::from_millis(millis));
        let _ = tx.send(());
    });
    let _ = rx.await;
}

/// Send one public GraphQL query and return the raw response body.
async fn request_body(http: &Arc<dyn HttpClient>, query: &str, variables: Value) -> Option<String> {
    request_body_with_token(http, query, variables, None).await
}

/// Send one GraphQL query, optionally authenticated, and return the raw body.
///
/// Retries transient HTTP statuses and transport errors up to
/// [`MAX_ATTEMPTS`]; other HTTP errors return `None`. GraphQL-level errors
/// are handled by the parsers (they still have an HTTP 200/400 body). Only
/// the caller-selected queries pass a token; the public ones pass `None`.
async fn request_body_with_token(
    http: &Arc<dyn HttpClient>,
    query: &str,
    variables: Value,
    token: Option<&str>,
) -> Option<String> {
    let payload = if variables.is_null() {
        json!({ "query": query })
    } else {
        json!({ "query": query, "variables": variables })
    };
    let body = serde_json::to_string(&payload).ok()?;

    let authorization = token
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .map(|value| format!("Bearer {value}"));
    let mut headers = REQUEST_HEADERS.to_vec();
    if let Some(value) = authorization.as_deref() {
        headers.push(("Authorization", value));
    }

    for attempt in 0..MAX_ATTEMPTS {
        match http.post_json(API_URL, &headers, &body).await {
            Ok(response) => {
                if is_transient(response.status) {
                    if attempt + 1 < MAX_ATTEMPTS {
                        backoff(attempt).await;
                        continue;
                    }
                    return None;
                }
                if response.status >= 400 {
                    return None;
                }
                return Some(response.body);
            }
            Err(_) => {
                if attempt + 1 < MAX_ATTEMPTS {
                    backoff(attempt).await;
                    continue;
                }
                return None;
            }
        }
    }
    None
}

#[derive(Debug, Deserialize, Default)]
struct Envelope {
    #[serde(default)]
    data: Option<Value>,
    #[serde(default)]
    errors: Option<Value>,
}

#[derive(Debug, Deserialize, Default)]
struct DataPayload {
    #[serde(rename = "Page", default)]
    page: Option<PagePayload>,
    #[serde(rename = "Media", default)]
    media: Option<RawMedia>,
}

#[derive(Debug, Deserialize, Default)]
struct PagePayload {
    #[serde(default)]
    media: Vec<RawMedia>,
}

#[derive(Debug, Deserialize, Default)]
struct ViewerPayload {
    #[serde(rename = "Viewer", default)]
    viewer: Option<RawViewer>,
}

#[derive(Debug, Deserialize, Default)]
struct RawViewer {
    #[serde(default)]
    id: i64,
    #[serde(default)]
    name: Option<String>,
    #[serde(default)]
    avatar: Option<RawAvatar>,
}

#[derive(Debug, Deserialize, Default)]
struct RawAvatar {
    #[serde(default)]
    large: Option<String>,
}

#[derive(Debug, Deserialize, Default)]
struct MediaListPayload {
    #[serde(rename = "MediaListCollection", default)]
    collection: Option<RawMediaListCollection>,
}

#[derive(Debug, Deserialize, Default)]
struct RawMediaListCollection {
    #[serde(default)]
    lists: Vec<RawMediaList>,
}

#[derive(Debug, Deserialize, Default)]
struct RawMediaList {
    #[serde(default)]
    entries: Vec<RawListEntry>,
}

#[derive(Debug, Deserialize, Default)]
struct RawListEntry {
    #[serde(default, rename = "mediaId")]
    media_id: Option<i64>,
    #[serde(default)]
    progress: Option<u32>,
    #[serde(default)]
    media: Option<RawMedia>,
}

#[derive(Debug, Deserialize, Default)]
struct RawMedia {
    #[serde(default)]
    id: i64,
    #[serde(default, rename = "idMal")]
    id_mal: Option<i64>,
    #[serde(default)]
    title: Option<RawTitle>,
    #[serde(default, rename = "coverImage")]
    cover_image: Option<RawCoverImage>,
    // AniList exposes the synopsis as `description`; `synopsis` is kept as a
    // tolerant alias for older/fixture payloads.
    #[serde(default, rename = "description", alias = "synopsis")]
    synopsis: Option<String>,
    #[serde(default)]
    genres: Vec<String>,
    #[serde(default)]
    format: Option<String>,
    #[serde(default)]
    episodes: Option<u32>,
    #[serde(default)]
    status: Option<String>,
    #[serde(default, rename = "seasonYear")]
    season_year: Option<i32>,
    #[serde(default, rename = "averageScore")]
    average_score: Option<i64>,
    #[serde(default)]
    season: Option<String>,
    #[serde(default)]
    studios: Option<RawStudios>,
}

#[derive(Debug, Deserialize, Default)]
struct RawTitle {
    #[serde(default)]
    romaji: Option<String>,
    #[serde(default)]
    english: Option<String>,
    #[serde(default)]
    native: Option<String>,
}

#[derive(Debug, Deserialize, Default)]
struct RawCoverImage {
    #[serde(default, rename = "extraLarge")]
    extra_large: Option<String>,
    #[serde(default)]
    large: Option<String>,
    #[serde(default)]
    medium: Option<String>,
}

#[derive(Debug, Deserialize, Default)]
struct RawStudios {
    #[serde(default)]
    nodes: Vec<RawStudio>,
}

#[derive(Debug, Deserialize, Default)]
struct RawStudio {
    #[serde(default)]
    name: Option<String>,
}

/// Extract `data` while treating any non-empty GraphQL `errors` as failure.
fn graphql_data(body: &str) -> Option<Value> {
    let envelope: Envelope = serde_json::from_str(body).ok()?;
    if let Some(errors) = envelope.errors.as_ref() {
        let has_errors = match errors {
            Value::Null => false,
            Value::Array(items) => !items.is_empty(),
            _ => true,
        };
        if has_errors {
            return None;
        }
    }
    envelope.data.filter(|data| !data.is_null())
}

fn non_empty(value: Option<String>) -> String {
    match value {
        Some(value) if !value.trim().is_empty() => value,
        _ => String::new(),
    }
}

fn first_non_empty(values: [Option<String>; 3]) -> String {
    values
        .into_iter()
        .find_map(|value| value.filter(|value| !value.trim().is_empty()))
        .unwrap_or_default()
}

fn parse_media_list(body: &str) -> Vec<AniListMedia> {
    let Some(data) = graphql_data(body) else {
        return Vec::new();
    };
    let Ok(payload) = serde_json::from_value::<DataPayload>(data) else {
        return Vec::new();
    };
    payload
        .page
        .map(|page| page.media.into_iter().map(AniListMedia::from).collect())
        .unwrap_or_default()
}

fn parse_single_media(body: &str) -> Option<AniListMedia> {
    let data = graphql_data(body)?;
    let payload: DataPayload = serde_json::from_value(data).ok()?;
    payload.media.map(AniListMedia::from)
}

fn parse_viewer(body: &str) -> Option<AniListViewer> {
    let data = graphql_data(body)?;
    let payload: ViewerPayload = serde_json::from_value(data).ok()?;
    let viewer = payload.viewer?;
    Some(AniListViewer {
        id: viewer.id,
        name: viewer.name.unwrap_or_default(),
        avatar: viewer
            .avatar
            .and_then(|avatar| avatar.large)
            .unwrap_or_default(),
    })
}

fn parse_watching(body: &str) -> Vec<AniListWatchingEntry> {
    let Some(data) = graphql_data(body) else {
        return Vec::new();
    };
    let Ok(payload) = serde_json::from_value::<MediaListPayload>(data) else {
        return Vec::new();
    };
    let Some(collection) = payload.collection else {
        return Vec::new();
    };
    let mut entries = Vec::new();
    for list in collection.lists {
        for entry in list.entries {
            let media = entry.media.unwrap_or_default();
            let media_id = entry
                .media_id
                .filter(|id| *id > 0)
                .or_else(|| (media.id > 0).then_some(media.id))
                .unwrap_or(0);
            if media_id <= 0 {
                continue;
            }
            let media = AniListMedia::from(media);
            entries.push(AniListWatchingEntry {
                media_id,
                progress: entry.progress.unwrap_or(0),
                title: media.title,
                image: media.image,
                episodes: media.episodes,
                format: media.format,
                year: media.year,
            });
        }
    }
    entries
}

fn parse_save_progress(body: &str) -> bool {
    let Some(data) = graphql_data(body) else {
        return false;
    };
    data.get("SaveMediaListEntry")
        .map(|entry| !entry.is_null())
        .unwrap_or(false)
}

impl From<RawMedia> for AniListMedia {
    fn from(raw: RawMedia) -> Self {
        let title = raw.title.unwrap_or_default();
        let title_romaji = non_empty(title.romaji);
        let title_english = non_empty(title.english);
        let title_native = non_empty(title.native);
        let title = if !title_english.is_empty() {
            title_english.clone()
        } else if !title_romaji.is_empty() {
            title_romaji.clone()
        } else {
            title_native.clone()
        };

        let cover = raw.cover_image.unwrap_or_default();
        let image = first_non_empty([cover.extra_large, cover.large, cover.medium]);

        let studios = raw
            .studios
            .map(|studios| {
                studios
                    .nodes
                    .into_iter()
                    .filter_map(|studio| studio.name)
                    .filter(|name| !name.trim().is_empty())
                    .collect()
            })
            .unwrap_or_default();

        let rating = raw
            .average_score
            .filter(|score| *score > 0)
            .map(|score| format!("{:.1}", score as f64 / 10.0))
            .unwrap_or_default();

        Self {
            id: raw.id,
            id_mal: raw.id_mal.unwrap_or(0),
            title,
            title_romaji,
            title_english,
            title_native,
            image,
            synopsis: raw.synopsis.unwrap_or_default(),
            genres: raw.genres,
            year: raw
                .season_year
                .map(|year| year.to_string())
                .unwrap_or_default(),
            episodes: raw.episodes.unwrap_or(0),
            format: raw.format.unwrap_or_default(),
            status: raw.status.unwrap_or_default(),
            rating,
            studios,
            season: raw.season.unwrap_or_default(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use async_trait::async_trait;
    use freeflix_http::{HttpError, HttpResponse};
    use std::sync::atomic::{AtomicUsize, Ordering};

    const SEARCH_BODY: &str = r#"
    {
      "data": {
        "Page": {
          "media": [
            {
              "id": 154587,
              "title": {
                "romaji": "Sousou no Frieren",
                "english": "Frieren: Beyond Journey's End",
                "native": "葬送のフリーレン"
              },
              "coverImage": {
                "extraLarge": "https://img.example/frieren-xl.jpg",
                "large": "https://img.example/frieren-l.jpg",
                "medium": "https://img.example/frieren-m.jpg"
              },
              "description": "A mage remembers her journey.",
              "genres": ["Adventure", "Drama"],
              "format": "TV",
              "episodes": 28,
              "status": "FINISHED",
              "seasonYear": 2023,
              "averageScore": 89,
              "season": "FALL",
              "studios": {
                "nodes": [
                  { "name": "Madhouse" },
                  { "name": "Example Studio" }
                ]
              }
            },
            {
              "id": 2,
              "title": {
                "romaji": "Romaji Only",
                "english": null,
                "native": "Native Title"
              },
              "coverImage": {
                "extraLarge": null,
                "large": null,
                "medium": "https://img.example/medium.jpg"
              },
              "description": null,
              "genres": [],
              "format": null,
              "episodes": null,
              "status": null,
              "seasonYear": null,
              "averageScore": null,
              "season": null,
              "studios": { "nodes": [] }
            },
            {
              "id": 3,
              "title": {
                "romaji": "",
                "english": "",
                "native": "Native Only"
              },
              "coverImage": {},
              "genres": []
            }
          ]
        }
      }
    }
    "#;

    const MEDIA_BODY: &str = r#"
    {
      "data": {
        "Media": {
          "id": 21,
          "title": {
            "romaji": "One Piece",
            "english": "One Piece",
            "native": "ワンピース"
          },
          "coverImage": {
            "extraLarge": null,
            "large": "https://img.example/onepiece-l.jpg",
            "medium": "https://img.example/onepiece-m.jpg"
          },
          "description": "Pirates search for treasure.",
          "genres": ["Action", "Adventure"],
          "format": "TV",
          "episodes": 1100,
          "status": "RELEASING",
          "seasonYear": 1999,
          "averageScore": 88,
          "season": "FALL",
          "studios": { "nodes": [{ "name": "Toei Animation" }] }
        }
      }
    }
    "#;

    #[test]
    fn parses_search_results_and_normalizes_fields() {
        let media = parse_media_list(SEARCH_BODY);
        assert_eq!(media.len(), 3);

        let first = &media[0];
        assert_eq!(first.id, 154587);
        assert_eq!(first.title, "Frieren: Beyond Journey's End");
        assert_eq!(first.title_romaji, "Sousou no Frieren");
        assert_eq!(first.title_english, "Frieren: Beyond Journey's End");
        assert_eq!(first.title_native, "葬送のフリーレン");
        assert_eq!(first.image, "https://img.example/frieren-xl.jpg");
        assert_eq!(first.synopsis, "A mage remembers her journey.");
        assert_eq!(first.genres, vec!["Adventure", "Drama"]);
        assert_eq!(first.year, "2023");
        assert_eq!(first.episodes, 28);
        assert_eq!(first.format, "TV");
        assert_eq!(first.status, "FINISHED");
        assert_eq!(first.rating, "8.9");
        assert_eq!(first.studios, vec!["Madhouse", "Example Studio"]);
        assert_eq!(first.season, "FALL");

        let second = &media[1];
        assert_eq!(second.title, "Romaji Only");
        assert_eq!(second.image, "https://img.example/medium.jpg");
        assert_eq!(second.synopsis, "");
        assert_eq!(second.year, "");
        assert_eq!(second.episodes, 0);
        assert_eq!(second.format, "");
        assert_eq!(second.status, "");
        assert_eq!(second.rating, "");
        assert!(second.genres.is_empty());
        assert!(second.studios.is_empty());
        assert_eq!(second.season, "");

        // Missing romaji/english fall back to native; missing fields are safe.
        let third = &media[2];
        assert_eq!(third.title, "Native Only");
        assert_eq!(third.image, "");
        assert_eq!(third.rating, "");
        assert_eq!(third.episodes, 0);
    }

    #[test]
    fn parses_media_by_id() {
        let media = parse_single_media(MEDIA_BODY).expect("media payload");
        assert_eq!(media.id, 21);
        assert_eq!(media.title, "One Piece");
        assert_eq!(media.image, "https://img.example/onepiece-l.jpg");
        assert_eq!(media.year, "1999");
        assert_eq!(media.rating, "8.8");
        assert_eq!(media.studios, vec!["Toei Animation"]);
        assert_eq!(media.season, "FALL");
    }

    const VIEWER_BODY: &str = r#"
    {
      "data": {
        "Viewer": {
          "id": 777,
          "name": "TestUser",
          "avatar": { "large": "https://img.example/avatar.jpg" }
        }
      }
    }
    "#;

    const WATCHING_BODY: &str = r#"
    {
      "data": {
        "MediaListCollection": {
          "lists": [
            {
              "entries": [
                {
                  "mediaId": 154587,
                  "progress": 7,
                  "media": {
                    "id": 154587,
                    "title": {
                      "romaji": "Sousou no Frieren",
                      "english": "Frieren: Beyond Journey's End",
                      "native": "葬送のフリーレン"
                    },
                    "coverImage": {
                      "extraLarge": "https://img.example/frieren-xl.jpg",
                      "large": "https://img.example/frieren-l.jpg",
                      "medium": "https://img.example/frieren-m.jpg"
                    },
                    "episodes": 28,
                    "format": "TV",
                    "seasonYear": 2023
                  }
                },
                {
                  "mediaId": 21,
                  "progress": 1100,
                  "media": {
                    "id": 21,
                    "title": {
                      "romaji": "One Piece",
                      "english": null,
                      "native": "ワンピース"
                    },
                    "coverImage": {
                      "extraLarge": null,
                      "large": null,
                      "medium": "https://img.example/one-piece-m.jpg"
                    },
                    "episodes": 1100,
                    "format": "TV",
                    "seasonYear": 1999
                  }
                }
              ]
            },
            {
              "entries": [
                {
                  "mediaId": 5,
                  "progress": 2,
                  "media": {
                    "id": 5,
                    "title": { "romaji": "Another" },
                    "coverImage": {},
                    "episodes": null,
                    "format": null,
                    "seasonYear": null
                  }
                }
              ]
            }
          ]
        }
      }
    }
    "#;

    const SAVE_BODY: &str = r#"
    {
      "data": {
        "SaveMediaListEntry": {
          "id": 123,
          "progress": 8,
          "status": "CURRENT"
        }
      }
    }
    "#;

    #[test]
    fn parses_viewer() {
        let viewer = parse_viewer(VIEWER_BODY).expect("viewer payload");
        assert_eq!(viewer.id, 777);
        assert_eq!(viewer.name, "TestUser");
        assert_eq!(viewer.avatar, "https://img.example/avatar.jpg");
        assert!(parse_viewer(r#"{"data": {}}"#).is_none());
        assert!(
            parse_viewer(r#"{"data": null, "errors": [{"message": "Invalid token"}]}"#).is_none()
        );
    }

    #[test]
    fn parses_current_watching_across_lists() {
        let entries = parse_watching(WATCHING_BODY);
        assert_eq!(entries.len(), 3);

        assert_eq!(entries[0].media_id, 154587);
        assert_eq!(entries[0].progress, 7);
        assert_eq!(entries[0].title, "Frieren: Beyond Journey's End");
        assert_eq!(entries[0].image, "https://img.example/frieren-xl.jpg");
        assert_eq!(entries[0].episodes, 28);
        assert_eq!(entries[0].format, "TV");
        assert_eq!(entries[0].year, "2023");

        assert_eq!(entries[1].media_id, 21);
        assert_eq!(entries[1].progress, 1100);
        assert_eq!(entries[1].title, "One Piece");
        assert_eq!(entries[1].image, "https://img.example/one-piece-m.jpg");

        // Missing mediaId falls back to media.id; missing optional fields are safe.
        assert_eq!(entries[2].media_id, 5);
        assert_eq!(entries[2].progress, 2);
        assert_eq!(entries[2].title, "Another");
        assert_eq!(entries[2].episodes, 0);
        assert_eq!(entries[2].format, "");
        assert_eq!(entries[2].year, "");
    }

    #[test]
    fn parses_save_progress_result() {
        assert!(parse_save_progress(SAVE_BODY));
        assert!(!parse_save_progress(
            r#"{"data": {"SaveMediaListEntry": null}}"#
        ));
        assert!(!parse_save_progress(
            r#"{"data": null, "errors": [{"message": "Invalid token"}]}"#
        ));
    }

    #[test]
    fn graphql_errors_and_missing_data_are_failures() {
        let error_body = r#"{
            "data": null,
            "errors": [{ "message": "Too many requests", "status": 429 }]
        }"#;
        assert!(parse_media_list(error_body).is_empty());
        assert!(parse_single_media(error_body).is_none());
        assert!(parse_single_media("not json").is_none());
        assert!(parse_single_media(r#"{"data": {}}"#).is_none());
    }

    struct RetryMock {
        calls: AtomicUsize,
    }

    #[async_trait]
    impl HttpClient for RetryMock {
        async fn get(&self, _url: &str) -> Result<HttpResponse, HttpError> {
            Err(HttpError::Request("unused".into()))
        }

        async fn get_with_headers(
            &self,
            _url: &str,
            _headers: &[(&str, &str)],
        ) -> Result<HttpResponse, HttpError> {
            Err(HttpError::Request("unused".into()))
        }

        async fn post_json(
            &self,
            url: &str,
            headers: &[(&str, &str)],
            _body: &str,
        ) -> Result<HttpResponse, HttpError> {
            assert_eq!(url, API_URL);
            assert!(
                headers
                    .iter()
                    .all(|(name, _)| !name.eq_ignore_ascii_case("authorization")),
                "public AniList requests must not send a token"
            );
            let call = self.calls.fetch_add(1, Ordering::SeqCst);
            if call == 0 {
                Ok(HttpResponse {
                    status: 429,
                    final_url: url.to_string(),
                    body: String::new(),
                })
            } else {
                Ok(HttpResponse {
                    status: 200,
                    final_url: url.to_string(),
                    body: SEARCH_BODY.to_string(),
                })
            }
        }
    }

    #[tokio::test]
    async fn retries_transient_statuses_without_authorization() {
        let mock = Arc::new(RetryMock {
            calls: AtomicUsize::new(0),
        });
        let http: Arc<dyn HttpClient> = mock.clone();

        let results = search(&http, "Frieren").await;

        assert_eq!(results.len(), 3);
        assert_eq!(mock.calls.load(Ordering::SeqCst), 2);
    }

    struct AuthMock;

    #[async_trait]
    impl HttpClient for AuthMock {
        async fn get(&self, _url: &str) -> Result<HttpResponse, HttpError> {
            Err(HttpError::Request("unused".into()))
        }

        async fn get_with_headers(
            &self,
            _url: &str,
            _headers: &[(&str, &str)],
        ) -> Result<HttpResponse, HttpError> {
            Err(HttpError::Request("unused".into()))
        }

        async fn post_json(
            &self,
            url: &str,
            headers: &[(&str, &str)],
            body: &str,
        ) -> Result<HttpResponse, HttpError> {
            assert_eq!(url, API_URL);
            let authorization = headers
                .iter()
                .find(|(name, _)| name.eq_ignore_ascii_case("authorization"))
                .map(|(_, value)| *value);
            assert_eq!(authorization, Some("Bearer test-secret-token"));

            let payload: Value = serde_json::from_str(body).expect("JSON payload");
            let query = payload["query"].as_str().expect("GraphQL query");
            let response_body = if query.contains("Viewer") {
                VIEWER_BODY
            } else if query.contains("MediaListCollection") {
                assert_eq!(payload["variables"]["userId"], 777);
                WATCHING_BODY
            } else if query.contains("SaveMediaListEntry") {
                assert_eq!(payload["variables"]["mediaId"], 154587);
                assert_eq!(payload["variables"]["progress"], 8);
                assert_eq!(payload["variables"]["status"], "CURRENT");
                SAVE_BODY
            } else {
                panic!("unexpected GraphQL query: {query}");
            };
            Ok(HttpResponse {
                status: 200,
                final_url: url.to_string(),
                body: response_body.to_string(),
            })
        }
    }

    #[tokio::test]
    async fn authenticated_requests_send_bearer_and_parse_responses() {
        let http: Arc<dyn HttpClient> = Arc::new(AuthMock);

        let viewer = viewer(&http, "test-secret-token").await.expect("viewer");
        assert_eq!(viewer.id, 777);
        assert_eq!(viewer.name, "TestUser");

        let watching = user_watching(&http, "test-secret-token", 777).await;
        assert_eq!(watching.len(), 3);
        assert_eq!(watching[0].media_id, 154587);
        assert_eq!(watching[0].progress, 7);

        assert!(update_progress(&http, "test-secret-token", 154587, 8).await);
    }

    #[tokio::test]
    async fn empty_token_never_sends_a_request() {
        let http: Arc<dyn HttpClient> = Arc::new(AuthMock);

        assert!(viewer(&http, " ").await.is_none());
        assert!(user_watching(&http, "", 777).await.is_empty());
        assert!(!update_progress(&http, "", 154587, 8).await);
        // AuthMock panics on any call without the expected bearer header, so
        // reaching this line proves the token guard short-circuited them.
    }

    #[tokio::test]
    #[ignore = "diagnostic: hits the real public AniList API and prints the HTTP status/body"]
    async fn network_search_diagnostic() {
        let http = freeflix_http::WreqHttpClient::new().expect("http client");
        let payload = json!({ "query": SEARCH_QUERY, "variables": { "search": "Frieren" } });
        let body = serde_json::to_string(&payload).expect("serialize payload");
        let response = http
            .post_json(API_URL, REQUEST_HEADERS, &body)
            .await
            .expect("AniList request");
        let preview: String = response.body.chars().take(1_000).collect();
        println!(
            "status={} final_url={} body[..1000]={}",
            response.status, response.final_url, preview
        );
        assert_eq!(
            response.status, 200,
            "AniList rejected the query: {}",
            response.body
        );
    }

    #[tokio::test]
    #[ignore = "hits the real public AniList API"]
    async fn network_search_trending_and_media() {
        let http: Arc<dyn HttpClient> =
            Arc::new(freeflix_http::WreqHttpClient::new().expect("http client"));
        let results = search(&http, "Frieren").await;
        assert!(!results.is_empty(), "AniList search returned no results");

        let first = &results[0];
        assert!(first.id > 0);
        assert!(!first.title.is_empty());
        assert!(!first.image.is_empty());

        let top = trending(&http, 3).await;
        assert!(!top.is_empty(), "AniList trending returned no results");
        assert!(top.len() <= 3);

        let fetched = media(&http, first.id).await.expect("media by id");
        assert_eq!(fetched.id, first.id);
        assert!(!fetched.title.is_empty());
    }
}
