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

/// One AniList anime entry, normalized for the GUI.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AniListMedia {
    pub id: i64,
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

/// Send one GraphQL query and return the raw response body.
///
/// Retries transient HTTP statuses and transport errors up to
/// [`MAX_ATTEMPTS`]; other HTTP errors return `None`. GraphQL-level errors
/// are handled by the parsers (they still have an HTTP 200/400 body).
async fn request_body(http: &Arc<dyn HttpClient>, query: &str, variables: Value) -> Option<String> {
    let payload = if variables.is_null() {
        json!({ "query": query })
    } else {
        json!({ "query": query, "variables": variables })
    };
    let body = serde_json::to_string(&payload).ok()?;

    for attempt in 0..MAX_ATTEMPTS {
        match http.post_json(API_URL, REQUEST_HEADERS, &body).await {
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
struct RawMedia {
    #[serde(default)]
    id: i64,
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
