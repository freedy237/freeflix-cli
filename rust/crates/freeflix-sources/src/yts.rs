//! YTS movie API (JSON) and magnet metadata.
//!
//! Port of `src/freeflix_cli/scraping/yts.py`. The public YTS JSON API is
//! queried over a fixed list of mirrors (the first mirror that returns a
//! `status == "ok"` payload with at least one usable movie wins).
//!
//! # Public API
//!
//! * [`search`] – movie search by title, ordered by YTS `like_count`.
//! * [`latest`] – newest uploads, ordered by `date_added`.
//!
//! Each movie carries one [`YtsQuality`] per torrent (720p, 1080p, 2160p,
//! 3D…), sorted by size ascending. `magnet` is built from the torrent hash
//! and title with the public trackers in [`TRACKERS`].
//!
//! # Limits
//!
//! * Mirrors are hard-coded in [`MIRRORS`]; the desktop config cannot override
//!   the base URL (unlike the Python `portals["yts"]` setting).
//! * No result cache: every call performs the HTTP request(s).
//! * Only HTTP 200 + JSON `status: "ok"` responses are accepted. Errors, bad
//!   JSON and empty catalogues fall through to the next mirror; if every
//!   mirror fails the function returns an empty `Vec` (no error/`last_error`).
//! * `synopsis` is truncated to 220 characters, like the Python scraper.
//! * YTS ids and movie URLs are not exposed: the GUI contract only needs the
//!   fields below.
//! * Failure diagnostics are not surfaced to callers.

use std::sync::Arc;

use freeflix_core::clean_text;
use freeflix_http::HttpClient;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use url::Url;

/// YTS mirrors tried in order. `yts.mx` is often DNS-dead; `yts.lt` is the
/// historical primary mirror.
pub const MIRRORS: [&str; 4] = [
    "https://yts.lt",
    "https://yts.mx",
    "https://yts.am",
    "https://yts.ag",
];

/// Public trackers baked into every magnet (same list as the Nyaa handler).
pub const TRACKERS: [&str; 5] = [
    "udp://tracker.opentrackr.org:1337/announce",
    "udp://open.tracker.cl:1337/announce",
    "udp://tracker.openbittorrent.com:6969/announce",
    "udp://exodus.desync.com:6969/announce",
    "udp://tracker.torrent.eu.org:451/announce",
];

const LIST_MOVIES_PATH: &str = "/api/v2/list_movies.json";

/// A YTS movie with all of its available quality variants.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct YtsMovie {
    pub title: String,
    pub year: String,
    pub rating: f64,
    pub runtime: u32,
    pub genres: Vec<String>,
    pub synopsis: String,
    pub poster: String,
    pub imdb: String,
    pub qualities: Vec<YtsQuality>,
}

/// One torrent variant of a YTS movie.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct YtsQuality {
    pub quality: String,
    pub size: String,
    pub size_bytes: u64,
    pub seeds: u32,
    pub peers: u32,
    pub hash: String,
    pub date: String,
    pub magnet: String,
}

/// Percent-encode like Python `urllib.parse.quote(value, safe="")`: only
/// RFC 3986 unreserved bytes are left untouched.
fn percent_encode(value: &str) -> String {
    const HEX: &[u8; 16] = b"0123456789ABCDEF";
    let mut out = String::with_capacity(value.len());
    for byte in value.bytes() {
        if byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'.' | b'_' | b'~') {
            out.push(byte as char);
        } else {
            out.push('%');
            out.push(HEX[(byte >> 4) as usize] as char);
            out.push(HEX[(byte & 0x0f) as usize] as char);
        }
    }
    out
}

/// Build `magnet:?xt=urn:btih:{hash}&dn={title}&tr=…` for the given hash.
fn build_magnet(hash: &str, title: &str) -> String {
    let display = if title.is_empty() { "movie" } else { title };
    let mut magnet = format!(
        "magnet:?xt=urn:btih:{}&dn={}",
        hash,
        percent_encode(display)
    );
    for tracker in TRACKERS {
        magnet.push_str("&tr=");
        magnet.push_str(&percent_encode(tracker));
    }
    magnet
}

/// String value, treating JSON `null`/missing as empty. Numbers are rendered
/// as their JSON representation (YTS sometimes sends `year` as a number).
fn string_value(value: Option<&Value>) -> String {
    match value {
        Some(Value::String(text)) => text.clone(),
        Some(Value::Number(number)) => number.to_string(),
        Some(Value::Bool(flag)) => flag.to_string(),
        _ => String::new(),
    }
}

/// Python truthiness for scalars: `0` and `""` are absent, everything else is
/// returned as a string. Mirrors `movie.get("year") or ""`.
fn nonempty_string(value: Option<&Value>) -> Option<String> {
    match value {
        Some(Value::String(text)) if !text.is_empty() => Some(text.clone()),
        Some(Value::Number(number)) if number.as_f64() != Some(0.0) => Some(number.to_string()),
        Some(Value::Bool(true)) => Some("true".to_string()),
        _ => None,
    }
}

fn number_value(value: Option<&Value>) -> f64 {
    match value {
        Some(Value::Number(number)) => number.as_f64().unwrap_or(0.0),
        Some(Value::String(text)) => text.trim().parse().unwrap_or(0.0),
        _ => 0.0,
    }
}

fn u32_value(value: Option<&Value>) -> u32 {
    let parsed = match value {
        Some(Value::Number(number)) => number
            .as_u64()
            .or_else(|| number.as_f64().filter(|n| *n >= 0.0).map(|n| n as u64)),
        Some(Value::String(text)) => text.trim().parse::<u64>().ok(),
        _ => None,
    };
    parsed.map(|n| n.min(u32::MAX as u64) as u32).unwrap_or(0)
}

fn u64_value(value: Option<&Value>) -> u64 {
    match value {
        Some(Value::Number(number)) => number
            .as_u64()
            .or_else(|| number.as_f64().filter(|n| *n >= 0.0).map(|n| n as u64))
            .unwrap_or(0),
        Some(Value::String(text)) => text.trim().parse::<u64>().unwrap_or(0),
        _ => 0,
    }
}

/// Convert one YTS `movies[]` entry. Returns `None` when the movie has no
/// torrent with a hash (the Python `_clean` equivalent).
fn clean_movie(movie: &Value) -> Option<YtsMovie> {
    if !movie.is_object() {
        return None;
    }

    let raw_title = nonempty_string(movie.get("title_english"))
        .or_else(|| nonempty_string(movie.get("title")))
        .unwrap_or_default();
    let title = clean_text(if raw_title.is_empty() {
        "?"
    } else {
        raw_title.as_str()
    });
    let year = nonempty_string(movie.get("year")).unwrap_or_default();
    let rating = number_value(movie.get("rating"));
    let runtime = u32_value(movie.get("runtime"));
    let genres = movie
        .get("genres")
        .and_then(Value::as_array)
        .map(|genres| {
            genres
                .iter()
                .filter_map(Value::as_str)
                .map(str::to_owned)
                .collect()
        })
        .unwrap_or_default();
    let synopsis: String = string_value(movie.get("synopsis"))
        .chars()
        .take(220)
        .collect();
    let poster = string_value(movie.get("medium_cover_image"));
    let imdb = string_value(movie.get("imdb_code"));

    let mut qualities = Vec::new();
    for torrent in movie
        .get("torrents")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
    {
        if !torrent.is_object() {
            continue;
        }
        let hash = string_value(torrent.get("hash"));
        if hash.is_empty() {
            continue;
        }
        let quality = nonempty_string(torrent.get("quality")).unwrap_or_else(|| "?".to_string());
        let size = string_value(torrent.get("size"));
        let date: String = string_value(torrent.get("date_uploaded"))
            .chars()
            .take(10)
            .collect();
        let display_title = format!("{raw_title} [{quality}]");
        qualities.push(YtsQuality {
            quality,
            size,
            size_bytes: u64_value(torrent.get("size_bytes")),
            seeds: u32_value(torrent.get("seeds")),
            peers: u32_value(torrent.get("peers")),
            hash: hash.clone(),
            date,
            magnet: build_magnet(&hash, &display_title),
        });
    }

    if qualities.is_empty() {
        return None;
    }
    qualities.sort_by_key(|quality| quality.size_bytes);

    Some(YtsMovie {
        title,
        year,
        rating,
        runtime,
        genres,
        synopsis,
        poster,
        imdb,
        qualities,
    })
}

fn endpoint(base: &str, path: &str, params: &[(&str, &str)]) -> Option<String> {
    let mut url = Url::parse(&format!("{}{}", base.trim_end_matches('/'), path)).ok()?;
    url.query_pairs_mut().extend_pairs(params.iter().copied());
    Some(url.into())
}

/// Try every mirror until one returns a usable movie list.
async fn fetch(http: &Arc<dyn HttpClient>, path: &str, params: &[(&str, &str)]) -> Vec<YtsMovie> {
    for base in MIRRORS {
        let Some(url) = endpoint(base, path, params) else {
            continue;
        };
        let Ok(response) = http.get(&url).await else {
            continue;
        };
        if response.status != 200 {
            continue;
        }
        let Ok(payload) = serde_json::from_str::<Value>(&response.body) else {
            continue;
        };
        if payload.get("status").and_then(Value::as_str) != Some("ok") {
            continue;
        }
        let Some(movies) = payload
            .get("data")
            .and_then(|data| data.get("movies"))
            .and_then(Value::as_array)
        else {
            continue;
        };
        let results: Vec<YtsMovie> = movies.iter().filter_map(clean_movie).collect();
        if !results.is_empty() {
            return results;
        }
    }
    Vec::new()
}

/// Search YTS by title. A blank query returns immediately without a request.
///
/// Results are ordered by YTS `like_count` (descending). Returns an empty
/// `Vec` when the query is blank or every mirror fails.
pub async fn search(http: &Arc<dyn HttpClient>, query: &str) -> Vec<YtsMovie> {
    let query = query.trim();
    if query.is_empty() {
        return Vec::new();
    }
    let limit = 20.to_string();
    fetch(
        http,
        LIST_MOVIES_PATH,
        &[
            ("query_term", query),
            ("limit", limit.as_str()),
            ("sort_by", "like_count"),
            ("order_by", "desc"),
            ("with_rt_ratings", "false"),
        ],
    )
    .await
}

/// Newest YTS uploads. `limit` is passed through to YTS; returns an empty
/// `Vec` when every mirror fails.
pub async fn latest(http: &Arc<dyn HttpClient>, limit: usize) -> Vec<YtsMovie> {
    let limit = limit.to_string();
    fetch(
        http,
        LIST_MOVIES_PATH,
        &[
            ("limit", limit.as_str()),
            ("sort_by", "date_added"),
            ("order_by", "desc"),
            ("with_rt_ratings", "false"),
        ],
    )
    .await
}

#[cfg(test)]
mod tests {
    use super::*;
    use freeflix_http::{HttpError, HttpResponse, WreqHttpClient};
    use std::collections::VecDeque;
    use std::sync::Mutex;

    const SAMPLE: &str = r#"{
        "status": "ok",
        "data": {
            "movie_count": 3,
            "movies": [
                {
                    "id": 1,
                    "url": "https://yts.lt/movies/the-matrix-1999",
                    "imdb_code": "tt0133093",
                    "title": "Matrix, The",
                    "title_english": "The Matrix",
                    "year": 1999,
                    "rating": 8.7,
                    "runtime": 136,
                    "genres": ["Action", "Sci-Fi"],
                    "synopsis": "A hacker learns the truth.",
                    "medium_cover_image": "https://img.example/matrix.jpg",
                    "torrents": [
                        {
                            "quality": "1080p",
                            "size": "1.5 GB",
                            "size_bytes": 1500000000,
                            "seeds": 200,
                            "peers": 30,
                            "hash": "HASH1080",
                            "date_uploaded": "2024-01-02 03:04:05"
                        },
                        {
                            "quality": "720p",
                            "size": "700 MB",
                            "size_bytes": 734003200,
                            "seeds": 100,
                            "peers": 10,
                            "hash": "HASH720",
                            "date_uploaded": "2024-01-02 03:04:05"
                        },
                        {"quality": "2160p", "seeds": 1}
                    ]
                },
                {
                    "id": 2,
                    "title": "No English Title",
                    "year": 0,
                    "torrents": [
                        {
                            "size": "1 GiB",
                            "size_bytes": 1073741824,
                            "seeds": "12",
                            "peers": 2,
                            "hash": "HASH2",
                            "date_uploaded": "2024-05-06"
                        }
                    ]
                },
                {"id": 3, "title": "No torrents", "torrents": []}
            ]
        }
    }"#;

    fn ok(body: &str) -> Result<HttpResponse, HttpError> {
        Ok(HttpResponse {
            status: 200,
            final_url: "https://yts.lt/api/v2/list_movies.json".to_string(),
            body: body.to_string(),
        })
    }

    struct MockHttp {
        responses: Mutex<VecDeque<Result<HttpResponse, HttpError>>>,
        urls: Arc<Mutex<Vec<String>>>,
    }

    impl MockHttp {
        fn new(responses: Vec<Result<HttpResponse, HttpError>>) -> (Self, Arc<Mutex<Vec<String>>>) {
            let urls = Arc::new(Mutex::new(Vec::new()));
            (
                Self {
                    responses: Mutex::new(VecDeque::from(responses)),
                    urls: urls.clone(),
                },
                urls,
            )
        }

        fn respond(&self, url: &str) -> Result<HttpResponse, HttpError> {
            self.urls.lock().unwrap().push(url.to_string());
            self.responses
                .lock()
                .unwrap()
                .pop_front()
                .unwrap_or_else(|| Err(HttpError::Request("unexpected request".to_string())))
        }
    }

    #[async_trait::async_trait]
    impl HttpClient for MockHttp {
        async fn get(&self, url: &str) -> Result<HttpResponse, HttpError> {
            self.respond(url)
        }

        async fn get_with_headers(
            &self,
            url: &str,
            _headers: &[(&str, &str)],
        ) -> Result<HttpResponse, HttpError> {
            self.respond(url)
        }

        async fn post_json(
            &self,
            _url: &str,
            _headers: &[(&str, &str)],
            _body: &str,
        ) -> Result<HttpResponse, HttpError> {
            Err(HttpError::Request("post not used".to_string()))
        }
    }

    #[test]
    fn parses_movies_qualities_and_sorts_by_size() {
        let payload: Value = serde_json::from_str(SAMPLE).unwrap();
        let movies: Vec<YtsMovie> = payload["data"]["movies"]
            .as_array()
            .unwrap()
            .iter()
            .filter_map(clean_movie)
            .collect();

        assert_eq!(movies.len(), 2);
        let matrix = &movies[0];
        assert_eq!(matrix.title, "The Matrix");
        assert_eq!(matrix.year, "1999");
        assert_eq!(matrix.rating, 8.7);
        assert_eq!(matrix.runtime, 136);
        assert_eq!(matrix.genres, vec!["Action", "Sci-Fi"]);
        assert_eq!(matrix.synopsis, "A hacker learns the truth.");
        assert_eq!(matrix.poster, "https://img.example/matrix.jpg");
        assert_eq!(matrix.imdb, "tt0133093");
        assert_eq!(matrix.qualities.len(), 2);
        assert_eq!(matrix.qualities[0].quality, "720p");
        assert_eq!(matrix.qualities[0].hash, "HASH720");
        assert_eq!(matrix.qualities[0].date, "2024-01-02");
        assert_eq!(matrix.qualities[1].quality, "1080p");
        assert_eq!(matrix.qualities[1].size_bytes, 1_500_000_000);
        assert_eq!(matrix.qualities[1].seeds, 200);
        assert_eq!(matrix.qualities[1].peers, 30);

        let fallback = &movies[1];
        assert_eq!(fallback.title, "No English Title");
        assert_eq!(fallback.year, "");
        assert_eq!(fallback.rating, 0.0);
        assert_eq!(fallback.runtime, 0);
        assert_eq!(fallback.qualities.len(), 1);
        assert_eq!(fallback.qualities[0].quality, "?");
        assert_eq!(fallback.qualities[0].seeds, 12);
    }

    #[test]
    fn magnet_encodes_title_and_trackers() {
        let magnet = build_magnet("HASH720", "The Matrix [720p]");
        assert_eq!(
            magnet,
            concat!(
                "magnet:?xt=urn:btih:HASH720&dn=The%20Matrix%20%5B720p%5D",
                "&tr=udp%3A%2F%2Ftracker.opentrackr.org%3A1337%2Fannounce",
                "&tr=udp%3A%2F%2Fopen.tracker.cl%3A1337%2Fannounce",
                "&tr=udp%3A%2F%2Ftracker.openbittorrent.com%3A6969%2Fannounce",
                "&tr=udp%3A%2F%2Fexodus.desync.com%3A6969%2Fannounce",
                "&tr=udp%3A%2F%2Ftracker.torrent.eu.org%3A451%2Fannounce"
            )
        );
        assert!(build_magnet("HASH", "").contains("&dn=movie&"));
    }

    #[test]
    fn synopsis_is_truncated_to_220_chars() {
        let synopsis = "é".repeat(250);
        let movie = serde_json::json!({
            "title": "Long",
            "synopsis": synopsis,
            "torrents": [{"hash": "H", "quality": "720p", "size_bytes": 1}]
        });
        assert_eq!(clean_movie(&movie).unwrap().synopsis.chars().count(), 220);
    }

    #[tokio::test]
    async fn search_requests_first_mirror_and_parses() {
        let (mock, urls) = MockHttp::new(vec![ok(SAMPLE)]);
        let http: Arc<dyn HttpClient> = Arc::new(mock);

        let movies = search(&http, "matrix").await;

        assert_eq!(movies.len(), 2);
        let urls = urls.lock().unwrap();
        assert_eq!(urls.len(), 1);
        assert!(urls[0].starts_with("https://yts.lt/api/v2/list_movies.json?"));
        assert!(urls[0].contains("query_term=matrix"));
        assert!(urls[0].contains("sort_by=like_count"));
        assert!(urls[0].contains("with_rt_ratings=false"));
    }

    #[tokio::test]
    async fn search_falls_back_to_next_mirror() {
        let (mock, urls) = MockHttp::new(vec![
            Err(HttpError::Request("dns error".to_string())),
            ok(SAMPLE),
        ]);
        let http: Arc<dyn HttpClient> = Arc::new(mock);

        let movies = search(&http, "matrix").await;

        assert_eq!(movies.len(), 2);
        let urls = urls.lock().unwrap();
        assert_eq!(urls.len(), 2);
        assert!(urls[0].starts_with("https://yts.lt/"));
        assert!(urls[1].starts_with("https://yts.mx/"));
    }

    #[tokio::test]
    async fn non_ok_status_falls_through_mirrors() {
        let (mock, urls) = MockHttp::new(vec![ok(r#"{"status": "error"}"#), ok(SAMPLE)]);
        let http: Arc<dyn HttpClient> = Arc::new(mock);

        let movies = search(&http, "matrix").await;

        assert_eq!(movies.len(), 2);
        assert_eq!(urls.lock().unwrap().len(), 2);
    }

    #[tokio::test]
    async fn blank_query_and_failed_mirrors_return_empty() {
        let (mock, urls) = MockHttp::new(Vec::new());
        let http: Arc<dyn HttpClient> = Arc::new(mock);
        assert!(search(&http, "   ").await.is_empty());
        assert!(urls.lock().unwrap().is_empty());

        let (mock, urls) = MockHttp::new(vec![
            Err(HttpError::Request("down".to_string())),
            Err(HttpError::Request("down".to_string())),
            Err(HttpError::Request("down".to_string())),
            Err(HttpError::Request("down".to_string())),
        ]);
        let http: Arc<dyn HttpClient> = Arc::new(mock);
        assert!(search(&http, "matrix").await.is_empty());
        assert_eq!(urls.lock().unwrap().len(), MIRRORS.len());
    }

    #[tokio::test]
    async fn latest_uses_date_added_and_limit() {
        let (mock, urls) = MockHttp::new(vec![ok(SAMPLE)]);
        let http: Arc<dyn HttpClient> = Arc::new(mock);

        let movies = latest(&http, 7).await;

        assert_eq!(movies.len(), 2);
        let urls = urls.lock().unwrap();
        assert!(urls[0].contains("limit=7"));
        assert!(urls[0].contains("sort_by=date_added"));
        assert!(urls[0].contains("order_by=desc"));
        assert!(!urls[0].contains("query_term"));
    }

    /// Live smoke test. Mirrors may be down, but on a healthy run the API
    /// response must parse into at least one movie with a magnet.
    #[tokio::test]
    #[ignore = "requires network access to a YTS mirror"]
    async fn network_search_smoke() {
        let http: Arc<dyn HttpClient> = Arc::new(WreqHttpClient::new().expect("client"));
        let movies = search(&http, "matrix").await;
        assert!(!movies.is_empty(), "no YTS results; mirrors may be down");
        let movie = &movies[0];
        assert!(!movie.title.is_empty());
        assert!(!movie.qualities.is_empty());
        assert!(movie
            .qualities
            .iter()
            .all(|q| q.magnet.starts_with("magnet:?xt=urn:btih:")));
    }
}
