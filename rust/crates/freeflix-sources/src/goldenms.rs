//! GoldenMS movie/series extractors (Videasy, Vidlink, Hexa, Mapple, XPass).
//!
//! Port of `src/freeflix_cli/scraping/goldenms.py` (`MediaExtractor`). The
//! Python code runs every provider in parallel with a hard deadline plus a
//! short grace period once half of them answered; the same scheduling is
//! reproduced here with `FuturesUnordered`.
//!
//! `Player` has no quality/type/subtitle fields, so those are not carried
//! over (only `name`, `url` and `headers`). The `name` mirrors the Python
//! `"source"` label, e.g. `Videasy (CDN)` or `Xpass (My entry)`.

use std::collections::HashSet;
use std::future::Future;
use std::pin::Pin;
use std::sync::Arc;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use aes_gcm::aead::{Aead, KeyInit};
use aes_gcm::{Aes256Gcm, Nonce};
use base64::Engine as _;
use freeflix_core::Player;
use freeflix_http::{HttpClient, HttpResponse};
use futures::future::{select, Either};
use futures::stream::{FuturesUnordered, StreamExt};
use regex::Regex;
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use url::Url;

const XPASS_KEY_PREFIX: &str =
    "spv3-data-response|spv3-build-1787821613-50e5fc97c9dce367|";
const HEXA_FINGERPRINT: &str = "e9136c41504646444";
const REQUEST_TIMEOUT: Duration = Duration::from_secs(14);
const XPASS_PATIENCE: Duration = Duration::from_secs(3);
const VIDEASY_DEADLINE: Duration = Duration::from_secs(20);

/// Services that no longer give anything (checked on 2026-12-24): the servers
/// of Videasy and Hexa are gone, Mapple refuses its keys. Asking them only made
/// everybody wait. Take a name out of here to plug it back.
const UNPLUGGED: &[&str] = &["videasy", "hexa", "mapple"];

fn plugged(name: &str) -> bool {
    !UNPLUGGED.contains(&name)
}

const VIDEASY_SERVERS: &[&str] = &[
    "myflixerzupcloud",
    "1movies",
    "moviebox",
    "primewire",
    "m4uhd",
    "hdmovie",
    "cdn",
    "primesrcme",
];

const MAPPLE_SOURCES: &[&str] = &[
    "mapple", "sakura", "oak", "willow", "cherry", "pines", "magnolia", "sequoia",
];

pub struct GoldenMs {
    http: Arc<dyn HttpClient>,
    multi_decrypt_api: String,
    videasy_api: String,
    vidlink_api: String,
    hexa_api: String,
    mapple_api: String,
    xpass_api: String,
    vixsrc_api: String,
    videasy_referer: String,
    hexa_referer: String,
}

impl GoldenMs {
    pub fn new(http: Arc<dyn HttpClient>) -> Self {
        Self {
            http,
            multi_decrypt_api: "https://enc-dec.app/api".to_string(),
            videasy_api: "https://api.videasy.net".to_string(),
            vidlink_api: "https://vidlink.pro".to_string(),
            hexa_api: "https://themoviedb.hexa.su".to_string(),
            mapple_api: "https://mapple.uk".to_string(),
            xpass_api: "https://play.xpass.top".to_string(),
            vixsrc_api: "https://vixsrc.to".to_string(),
            videasy_referer: "https://cineby.gd".to_string(),
            hexa_referer: "https://hexa.su".to_string(),
        }
    }

    async fn get(
        &self,
        url: &str,
        headers: &[(String, String)],
        timeout: Duration,
    ) -> Option<HttpResponse> {
        let pairs: Vec<(&str, &str)> = headers
            .iter()
            .map(|(key, value)| (key.as_str(), value.as_str()))
            .collect();
        with_timeout(timeout, self.http.get_with_headers(url, &pairs))
            .await?
            .ok()
    }

    async fn get_plain(&self, url: &str, timeout: Duration) -> Option<HttpResponse> {
        with_timeout(timeout, self.http.get(url)).await?.ok()
    }

    async fn post_json(
        &self,
        url: &str,
        headers: &[(String, String)],
        body: &str,
        timeout: Duration,
    ) -> Option<HttpResponse> {
        let pairs: Vec<(&str, &str)> = headers
            .iter()
            .map(|(key, value)| (key.as_str(), value.as_str()))
            .collect();
        with_timeout(timeout, self.http.post_json(url, &pairs, body))
            .await?
            .ok()
    }

    // ── Videasy ────────────────────────────────────────────────────────
    async fn search_videasy(
        &self,
        title: &str,
        tmdb_id: Option<&str>,
        imdb_id: Option<&str>,
        year: Option<&str>,
        season: Option<u32>,
        episode: Option<u32>,
        is_movie: bool,
    ) -> Vec<Player> {
        if title.is_empty() {
            return Vec::new();
        }
        let media_type = if is_movie || season.is_none() {
            "movie"
        } else {
            "tv"
        };
        // Double encoding, as in the terminal ("CineStream logic").
        let enc_title = quote(&quote(title));
        let headers = vec![
            ("Accept".to_string(), "*/*".to_string()),
            ("Origin".to_string(), self.videasy_referer.clone()),
            (
                "Referer".to_string(),
                format!("{}/", self.videasy_referer),
            ),
        ];
        let deadline = Instant::now() + VIDEASY_DEADLINE;
        let mut players = Vec::new();

        for server in VIDEASY_SERVERS {
            let remaining = deadline.saturating_duration_since(Instant::now());
            if remaining <= Duration::from_secs(1) {
                break;
            }
            let mut url = format!(
                "{}/{server}/sources-with-title?title={enc_title}&mediaType={media_type}",
                self.videasy_api
            );
            if let Some(year) = year.filter(|value| !value.is_empty()) {
                url.push_str(&format!("&year={year}"));
            }
            if let Some(tmdb_id) = tmdb_id.filter(|value| !value.is_empty()) {
                url.push_str(&format!("&tmdbId={tmdb_id}"));
            }
            if let Some(imdb_id) = imdb_id.filter(|value| !value.is_empty()) {
                url.push_str(&format!("&imdbId={imdb_id}"));
            }
            if let Some(season) = season.filter(|value| *value != 0) {
                url.push_str(&format!("&seasonId={season}"));
            }
            if let Some(episode) = episode.filter(|value| *value != 0) {
                url.push_str(&format!("&episodeId={episode}"));
            }

            let remaining = deadline.saturating_duration_since(Instant::now());
            if remaining <= Duration::from_secs(1) {
                break;
            }
            let Some(response) = self
                .get(&url, &headers, remaining.min(REQUEST_TIMEOUT))
                .await
            else {
                continue;
            };
            if response.status != 200 {
                continue;
            }
            let enc_data = response.body;

            let payload = json!({"text": enc_data, "id": tmdb_id}).to_string();
            let remaining = deadline.saturating_duration_since(Instant::now());
            if remaining <= Duration::from_secs(1) {
                break;
            }
            let Some(decrypted) = self
                .post_json(
                    &format!("{}/dec-videasy", self.multi_decrypt_api),
                    &[],
                    &payload,
                    remaining.min(REQUEST_TIMEOUT),
                )
                .await
            else {
                continue;
            };
            if decrypted.status != 200 {
                continue;
            }
            let Ok(root) = serde_json::from_str::<Value>(&decrypted.body) else {
                continue;
            };
            let Some(data) = root.get("result").and_then(Value::as_object) else {
                continue;
            };
            let Some(sources) = data.get("sources").and_then(Value::as_array) else {
                continue;
            };
            for source in sources {
                let Some(url) = source.get("url").and_then(Value::as_str) else {
                    continue;
                };
                if url.is_empty() {
                    continue;
                }
                players.push(Player {
                    name: format!("Videasy ({})", server.to_ascii_uppercase()),
                    url: url.to_string(),
                    language: String::new(),
                    headers: headers.clone(),
                    slot: None,
                });
            }
        }
        players
    }

    // ── Vidlink ────────────────────────────────────────────────────────
    async fn search_vidlink(
        &self,
        tmdb_id: Option<&str>,
        season: Option<u32>,
        episode: Option<u32>,
        is_movie: bool,
    ) -> Vec<Player> {
        let Some(tmdb_id) = tmdb_id.filter(|value| !value.is_empty()) else {
            return Vec::new();
        };
        // 1. Encrypt the TMDB id through enc-dec.app.
        let Some(enc_response) = self
            .get_plain(
                &format!("{}/enc-vidlink?text={tmdb_id}", self.multi_decrypt_api),
                REQUEST_TIMEOUT,
            )
            .await
        else {
            return Vec::new();
        };
        let Ok(enc_json) = serde_json::from_str::<Value>(&enc_response.body) else {
            return Vec::new();
        };
        let Some(enc_data) = enc_json
            .get("result")
            .and_then(Value::as_str)
            .filter(|value| !value.is_empty())
        else {
            return Vec::new();
        };

        let headers = vec![
            ("Connection".to_string(), "keep-alive".to_string()),
            (
                "Referer".to_string(),
                format!("{}/", self.vidlink_api),
            ),
            ("Origin".to_string(), self.vidlink_api.clone()),
            (
                "X-Playback-Environment".to_string(),
                "dash-hevc".to_string(),
            ),
        ];

        let url = if is_movie || season.is_none() {
            format!("{}/api/b/movie/{enc_data}?multiLang=1", self.vidlink_api)
        } else {
            let (season, episode) = season_episode(season, episode);
            format!(
                "{}/api/b/tv/{enc_data}/{season}/{episode}?multiLang=1",
                self.vidlink_api
            )
        };
        let Some(response) = self.get(&url, &headers, REQUEST_TIMEOUT).await else {
            return Vec::new();
        };
        let Ok(data) = serde_json::from_str::<Value>(&response.body) else {
            return Vec::new();
        };
        let Some(stream) = data.get("stream").and_then(Value::as_object) else {
            return Vec::new();
        };

        if let Some(playlist) = stream
            .get("playlist")
            .and_then(Value::as_str)
            .filter(|value| !value.is_empty())
        {
            let delivery = stream
                .get("deliveryType")
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_ascii_lowercase();
            if delivery == "dash" || playlist.to_ascii_lowercase().contains(".mpd") {
                // CloudFront cookies (playlistHeaders) must be sent with the
                // manifest and every segment.
                let mut merged = headers.clone();
                if let Some(extra) = stream.get("playlistHeaders").and_then(Value::as_object) {
                    for (key, value) in extra {
                        if let Some(value) = value.as_str().filter(|value| !value.is_empty()) {
                            set_header(&mut merged, key, value);
                        }
                    }
                }
                return vec![Player {
                    name: "Vidlink".to_string(),
                    url: playlist.to_string(),
                    language: String::new(),
                    headers: merged,
                    slot: None,
                }];
            }
            return vec![Player {
                name: "Vidlink".to_string(),
                url: playlist.to_string(),
                language: String::new(),
                headers,
                slot: None,
            }];
        }

        // Current shape: direct per-quality MP4 files.
        let Some(qualities) = stream
            .get("qualities")
            .and_then(Value::as_object)
            .filter(|qualities| !qualities.is_empty())
        else {
            return Vec::new();
        };
        let mut sorted: Vec<(&String, &Value)> = qualities.iter().collect();
        sorted.sort_by_key(|(quality, _)| quality.parse::<i64>().unwrap_or(0));

        let mut players = Vec::new();
        for (_, quality_data) in sorted {
            let Some(url) = quality_data
                .get("url")
                .and_then(Value::as_str)
                .filter(|value| !value.is_empty())
            else {
                continue;
            };
            players.push(Player {
                name: "Vidlink".to_string(),
                url: url.to_string(),
                language: String::new(),
                headers: headers.clone(),
                slot: None,
            });
        }
        players
    }

    // ── Hexa ───────────────────────────────────────────────────────────
    async fn search_hexa(
        &self,
        tmdb_id: Option<&str>,
        season: Option<u32>,
        episode: Option<u32>,
        is_movie: bool,
    ) -> Vec<Player> {
        let Some(tmdb_id) = tmdb_id.filter(|value| !value.is_empty()) else {
            return Vec::new();
        };
        let url = if is_movie || season.is_none() {
            format!("{}/api/tmdb/movie/{tmdb_id}/images", self.hexa_api)
        } else {
            let (season, episode) = season_episode(season, episode);
            format!(
                "{}/api/tmdb/tv/{tmdb_id}/season/{season}/episode/{episode}/images",
                self.hexa_api
            )
        };

        // Security handshake: a fresh 32-byte key and a capability token.
        let key = random_key_hex();
        let Some(token_response) = self
            .get_plain(
                &format!("{}/enc-hexa", self.multi_decrypt_api),
                REQUEST_TIMEOUT,
            )
            .await
        else {
            return Vec::new();
        };
        let Ok(token_json) = serde_json::from_str::<Value>(&token_response.body) else {
            return Vec::new();
        };
        let Some(cap_token) = token_json
            .get("result")
            .and_then(|result| result.get("token"))
            .and_then(Value::as_str)
            .filter(|value| !value.is_empty())
        else {
            return Vec::new();
        };

        let headers = vec![
            ("Accept".to_string(), "text/plain".to_string()),
            ("X-Api-Key".to_string(), key.clone()),
            (
                "X-Fingerprint-Lite".to_string(),
                HEXA_FINGERPRINT.to_string(),
            ),
            ("Referer".to_string(), self.hexa_referer.clone()),
            ("X-Cap-Token".to_string(), cap_token.to_string()),
        ];
        let Some(encrypted) = self.get(&url, &headers, REQUEST_TIMEOUT).await else {
            return Vec::new();
        };
        if encrypted.status != 200 {
            return Vec::new();
        }

        let payload = json!({"text": encrypted.body, "key": key}).to_string();
        let Some(decrypted) = self
            .post_json(
                &format!("{}/dec-hexa", self.multi_decrypt_api),
                &[],
                &payload,
                REQUEST_TIMEOUT,
            )
            .await
        else {
            return Vec::new();
        };
        if decrypted.status != 200 {
            return Vec::new();
        }
        let Ok(root) = serde_json::from_str::<Value>(&decrypted.body) else {
            return Vec::new();
        };
        let Some(sources) = root
            .get("result")
            .and_then(|result| result.get("sources"))
            .and_then(Value::as_array)
        else {
            return Vec::new();
        };
        let mut players = Vec::new();
        for source in sources {
            let Some(url) = source
                .get("url")
                .and_then(Value::as_str)
                .filter(|value| !value.is_empty())
            else {
                continue;
            };
            let server = source
                .get("server")
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_ascii_uppercase();
            players.push(Player {
                name: format!("Hexa ({server})"),
                url: url.to_string(),
                language: String::new(),
                headers: vec![("Referer".to_string(), self.hexa_referer.clone())],
                slot: None,
            });
        }
        players
    }

    // ── Mapple ─────────────────────────────────────────────────────────
    async fn mapple_token(&self, referer: &str) -> Option<String> {
        let headers = vec![
            ("Referer".to_string(), referer.to_string()),
            ("Origin".to_string(), self.mapple_api.clone()),
            ("Accept".to_string(), "application/json".to_string()),
        ];
        let response = self
            .post_json(
                &format!("{}/api/request-token", self.mapple_api),
                &headers,
                "",
                REQUEST_TIMEOUT,
            )
            .await?;
        if response.status != 200 {
            return None;
        }
        parse_mapple_token_response(&response.body, unix_millis())
    }

    async fn search_mapple(
        &self,
        tmdb_id: Option<&str>,
        season: Option<u32>,
        episode: Option<u32>,
        is_movie: bool,
    ) -> Vec<Player> {
        let Some(tmdb_id) = tmdb_id.filter(|value| !value.is_empty()) else {
            return Vec::new();
        };
        let base = self.mapple_api.clone();
        let headers = vec![("Referer".to_string(), format!("{base}/"))];
        let media_type = if is_movie || season.is_none() {
            "movie"
        } else {
            "tv"
        };
        let season_value = season.filter(|value| *value != 0);
        let tv_slug = season_value
            .map(|season| format!("{season}-{}", episode.unwrap_or(1)))
            .unwrap_or_default();
        let mut watch_url = format!("{base}/watch/{media_type}/{tmdb_id}");
        if season_value.is_some() {
            watch_url.push_str(&format!("/{tv_slug}"));
        }

        // 1. Request token: bootstrap endpoint first, embedded-token fallback.
        let token = match self.mapple_token(&watch_url).await {
            Some(token) => Some(token),
            None => self
                .get(&watch_url, &headers, REQUEST_TIMEOUT)
                .await
                .and_then(|response| find_embedded_token(&response.body)),
        };
        let Some(token) = token else {
            return Vec::new();
        };

        let Ok(media_id) = tmdb_id.parse::<i64>() else {
            return Vec::new();
        };
        let mut players = Vec::new();
        for source in MAPPLE_SOURCES {
            let payload = json!({
                "data": {
                    "mediaId": media_id,
                    "mediaType": media_type,
                    "tv_slug": tv_slug,
                    "source": source,
                },
                "endpoint": "stream-encrypted",
            })
            .to_string();

            let Some(encrypted) = self
                .post_json(
                    &format!("{base}/api/encrypt"),
                    &headers,
                    &payload,
                    REQUEST_TIMEOUT,
                )
                .await
            else {
                continue;
            };
            let Ok(encrypted_json) = serde_json::from_str::<Value>(&encrypted.body) else {
                continue;
            };
            let Some(stream_path) = encrypted_json
                .get("url")
                .and_then(Value::as_str)
                .filter(|value| !value.is_empty())
            else {
                continue;
            };

            let final_url = if stream_path.starts_with("http") {
                stream_path.to_string()
            } else {
                format!("{base}{stream_path}")
            };
            let sep = if stream_path.contains('?') { '&' } else { '?' };
            let final_url = format!("{final_url}{sep}requestToken={token}");

            let Some(streams) = self.get(&final_url, &headers, REQUEST_TIMEOUT).await else {
                continue;
            };
            let Ok(streams_json) = serde_json::from_str::<Value>(&streams.body) else {
                continue;
            };
            if !json_truthy(streams_json.get("success")) {
                continue;
            }
            let Some(url) = streams_json
                .get("data")
                .and_then(|data| data.get("stream_url"))
                .and_then(Value::as_str)
                .filter(|value| !value.is_empty())
            else {
                continue;
            };
            players.push(Player {
                name: format!("Mapple ({})", source.to_ascii_uppercase()),
                url: url.to_string(),
                language: String::new(),
                headers: vec![("Referer".to_string(), format!("{base}/"))],
                slot: None,
            });
        }
        players
    }

    // ── XPass ──────────────────────────────────────────────────────────
    async fn search_xpass(
        &self,
        tmdb_id: Option<&str>,
        season: Option<u32>,
        episode: Option<u32>,
        is_movie: bool,
    ) -> Vec<Player> {
        let Some(tmdb_id) = tmdb_id.filter(|value| !value.is_empty()) else {
            return Vec::new();
        };
        let base = self.xpass_api.clone();
        let embed_url = if is_movie || season.is_none() {
            format!("{base}/e/movie/{tmdb_id}")
        } else {
            let (season, episode) = season_episode(season, episode);
            format!("{base}/e/tv/{tmdb_id}/{season}/{episode}")
        };
        let headers = vec![("Referer".to_string(), format!("{base}/"))];
        let Some(embed) = self.get(&embed_url, &headers, REQUEST_TIMEOUT).await else {
            return Vec::new();
        };
        let Some(mut data_url) = find_data_url(&embed.body) else {
            return Vec::new();
        };
        if !data_url.starts_with("http") {
            data_url = format!("{base}{data_url}");
        }

        let data_headers = vec![("Referer".to_string(), embed_url.clone())];
        let Some(data_response) = self.get(&data_url, &data_headers, REQUEST_TIMEOUT).await else {
            return Vec::new();
        };
        let body = data_response.body.trim().to_string();
        if body.is_empty() {
            return Vec::new();
        }

        let Ok(parsed) = Url::parse(&data_url) else {
            return Vec::new();
        };
        let path = parsed.path().to_string();
        let token = parsed
            .query_pairs()
            .find(|(key, _)| key == "token")
            .map(|(_, value)| value.into_owned())
            .unwrap_or_default();
        let Some(entries) = xpass_decrypt_data(&body, &path, &token) else {
            return Vec::new();
        };
        let Value::Array(entries) = entries else {
            return Vec::new();
        };

        // The terminal fans out at most 6 playlist fetches at a time and
        // keeps the input order (ThreadPoolExecutor.map).
        // A dead host must not hold back those that answered.
        let futures = entries.iter().map(|entry| async move {
            with_timeout(XPASS_PATIENCE, self.xpass_entry(entry)).await.unwrap_or_default()
        });
        let chunks: Vec<Vec<Player>> = futures::stream::iter(futures).buffered(8).collect().await;
        chunks.into_iter().flatten().collect()
    }

    async fn xpass_entry(&self, entry: &Value) -> Vec<Player> {
        let Some(entry) = entry.as_object() else {
            return Vec::new();
        };
        let name = entry
            .get("name")
            .and_then(Value::as_str)
            .filter(|value| !value.is_empty())
            .unwrap_or("Xpass");
        let Some(mut playlist_url) = entry
            .get("url")
            .and_then(Value::as_str)
            .filter(|value| !value.is_empty())
            .map(str::to_string)
        else {
            return Vec::new();
        };
        if !playlist_url.starts_with("http") {
            playlist_url = format!("{}{}", self.xpass_api, playlist_url);
        }
        // Its video servers answer 403 without the origin.
        let headers = vec![
            ("Referer".to_string(), format!("{}/", self.xpass_api)),
            ("Origin".to_string(), self.xpass_api.clone()),
        ];
        let Some(response) = self
            .get(&playlist_url, &headers, REQUEST_TIMEOUT)
            .await
        else {
            return Vec::new();
        };
        let Ok(data) = serde_json::from_str::<Value>(&response.body) else {
            return Vec::new();
        };
        let Some(data) = data.as_object() else {
            return Vec::new();
        };
        let Some(playlist) = data.get("playlist").and_then(Value::as_array) else {
            return Vec::new();
        };

        let mut players = Vec::new();
        for item in playlist {
            let Some(sources) = item.get("sources").and_then(Value::as_array) else {
                continue;
            };
            for source in sources {
                let Some(file) = source
                    .get("file")
                    .and_then(Value::as_str)
                    .filter(|value| !value.is_empty())
                else {
                    continue;
                };
                players.push(Player {
                    name: format!("Xpass ({name})"),
                    url: file.to_string(),
                    language: String::new(),
                    headers: headers.clone(),
                    slot: None,
                });
            }
        }
        players
    }

    // ── VixSrc ─────────────────────────────────────────────────────────
    /// Films and series in English, with subtitles in many languages.
    async fn search_vixsrc(
        &self,
        tmdb_id: Option<&str>,
        season: Option<u32>,
        episode: Option<u32>,
        is_movie: bool,
    ) -> Vec<Player> {
        let Some(tmdb_id) = tmdb_id.filter(|value| !value.is_empty()) else {
            return Vec::new();
        };
        let base = &self.vixsrc_api;
        let title = if is_movie || season.is_none() {
            format!("{base}/api/movie/{tmdb_id}")
        } else {
            let (season, episode) = season_episode(season, episode);
            format!("{base}/api/tv/{tmdb_id}/{season}/{episode}")
        };
        let headers = vec![("Referer".to_string(), format!("{base}/"))];
        // A title it does not have answers with a page instead.
        let page = self
            .get(&title, &headers, REQUEST_TIMEOUT)
            .await
            .and_then(|answer| serde_json::from_str::<Value>(&answer.body).ok())
            .and_then(|answer| Some(format!("{base}{}", answer.get("src")?.as_str()?)));
        let Some(page) = page else {
            return Vec::new();
        };
        let Some(answer) = self.get(&page, &headers, REQUEST_TIMEOUT).await else {
            return Vec::new();
        };
        vixsrc_playlist(&answer.body)
            .map(|url| Player {
                name: "VixSrc".to_string(),
                url,
                language: String::new(),
                headers,
                slot: None,
            })
            .into_iter()
            .collect()
    }

    /// Parallel extraction mirroring `MediaExtractor.extract`.
    pub async fn extract(
        &self,
        title: &str,
        tmdb_id: Option<&str>,
        imdb_id: Option<&str>,
        year: Option<&str>,
        season: Option<u32>,
        episode: Option<u32>,
        is_movie: bool,
    ) -> Vec<Player> {
        let tmdb_id = tmdb_id.filter(|value| !value.is_empty());
        let imdb_id = imdb_id.filter(|value| !value.is_empty());
        let year = year.filter(|value| !value.is_empty());

        // Same job order as the Python terminal.
        let mut jobs: Vec<Pin<Box<dyn Future<Output = Vec<Player>> + '_>>> = Vec::new();
        if tmdb_id.is_some() {
            jobs.push(Box::pin(self.search_vidlink(
                tmdb_id, season, episode, is_movie,
            )));
            if plugged("hexa") {
                jobs.push(Box::pin(self.search_hexa(
                    tmdb_id, season, episode, is_movie,
                )));
            }
            jobs.push(Box::pin(self.search_xpass(
                tmdb_id, season, episode, is_movie,
            )));
            jobs.push(Box::pin(self.search_vixsrc(
                tmdb_id, season, episode, is_movie,
            )));
            if plugged("mapple") {
                jobs.push(Box::pin(self.search_mapple(
                    tmdb_id, season, episode, is_movie,
                )));
            }
        }
        if !title.is_empty() && plugged("videasy") {
            jobs.push(Box::pin(self.search_videasy(
                title, tmdb_id, imdb_id, year, season, episode, is_movie,
            )));
        }

        let job_count = jobs.len();
        if job_count == 0 {
            return Vec::new();
        }

        let mut slots: Vec<Vec<Player>> = (0..job_count).map(|_| Vec::new()).collect();
        let mut pending = FuturesUnordered::new();
        for (index, job) in jobs.into_iter().enumerate() {
            pending.push(async move { (index, job.await) });
        }

        // Wait for the fast sources, then a bounded grace period for the
        // rest, with an overall hard cap (18 s multi-source, 25 s single).
        let hard_cap = if job_count > 1 {
            Duration::from_secs(18)
        } else {
            Duration::from_secs(25)
        };
        // One quick source alone is fragile: the others get a real chance to
        // stand behind it. With two, only the stragglers are awaited.
        let alone = Duration::from_secs(7);
        let grace = Duration::from_secs(4);
        let mut found_by = 0usize;
        let hard_deadline = Instant::now() + hard_cap;
        let mut fast_deadline: Option<Instant> = None;
        let mut done = 0usize;

        while done < job_count {
            let now = Instant::now();
            if now >= hard_deadline {
                break;
            }
            if let Some(deadline) = fast_deadline {
                if now >= deadline {
                    break;
                }
            }
            let next_deadline = match fast_deadline {
                Some(deadline) if deadline < hard_deadline => deadline,
                _ => hard_deadline,
            };
            let remaining = next_deadline.saturating_duration_since(now);
            if remaining.is_zero() {
                break;
            }

            let next = pending.next();
            futures::pin_mut!(next);
            match with_timeout(remaining, next).await {
                Some(Some((index, players))) => {
                    // Only a source that found something may hurry the
                    // others: several empty answers prove nothing.
                    let found = !players.is_empty();
                    slots[index] = players;
                    done += 1;
                    if found {
                        found_by += 1;
                        let end = Instant::now() + if found_by == 1 { alone } else { grace };
                        fast_deadline = Some(fast_deadline.map_or(end, |known| known.min(end)));
                    }
                }
                Some(None) => break,
                None => {}
            }
        }

        finalize_players(slots)
    }
}

/// Drop relative URLs and placeholder endpoints, trim URLs and deduplicate by
/// URL while preserving the extractor job order.
fn finalize_players(slots: Vec<Vec<Player>>) -> Vec<Player> {
    let mut seen = HashSet::new();
    let mut players = Vec::new();
    for slot in slots {
        for mut player in slot {
            player.url = player.url.trim().to_string();
            if is_playable_url(&player.url) && seen.insert(player.url.clone()) {
                players.push(player);
            }
        }
    }
    players
}

// ── Pure helpers ────────────────────────────────────────────────────────

/// Equivalent of `urllib.parse.quote(text).replace("+", "%20")`: Python's
/// default `safe="/"` plus the always-unreserved `_.-~`.
fn quote(text: &str) -> String {
    let mut quoted = String::with_capacity(text.len());
    for byte in text.bytes() {
        match byte {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'_' | b'.' | b'-' | b'~' | b'/' => {
                quoted.push(byte as char)
            }
            _ => quoted.push_str(&format!("%{byte:02X}")),
        }
    }
    quoted
}

fn season_episode(season: Option<u32>, episode: Option<u32>) -> (u32, u32) {
    (season.unwrap_or(1), episode.unwrap_or(1))
}

/// True when a player URL is an absolute HTTP(S) URL and not one of the
/// placeholder endpoints some providers return when they have no stream.
/// XPass answers `/video/error` (relative, no host) in that case.
fn is_playable_url(url: &str) -> bool {
    let url = url.trim();
    if url.is_empty() {
        return false;
    }
    let Ok(parsed) = Url::parse(url) else {
        return false;
    };
    if parsed.scheme() != "http" && parsed.scheme() != "https" {
        return false;
    }
    if parsed.host_str().map(str::is_empty).unwrap_or(true) {
        return false;
    }
    parsed.path().split('/').all(|segment| {
        !matches!(
            segment.to_ascii_lowercase().as_str(),
            "error" | "notfound" | "not-found" | "invalid"
        )
    })
}

fn unix_millis() -> f64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| duration.as_millis() as f64)
        .unwrap_or(0.0)
}

/// 32 random bytes as 64 lowercase hex characters. Uses `/dev/urandom` on
/// Unix and falls back to a SHA-256 of time/pid/counter elsewhere.
fn random_key_hex() -> String {
    #[cfg(unix)]
    {
        use std::io::Read;
        let mut bytes = [0u8; 32];
        if let Ok(mut file) = std::fs::File::open("/dev/urandom") {
            if file.read_exact(&mut bytes).is_ok() {
                return hex::encode(bytes);
            }
        }
    }
    use std::sync::atomic::{AtomicU64, Ordering};
    static COUNTER: AtomicU64 = AtomicU64::new(0);
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| duration.as_nanos())
        .unwrap_or(0);
    let mut hasher = Sha256::new();
    hasher.update(now.to_le_bytes());
    hasher.update(std::process::id().to_le_bytes());
    hasher.update(COUNTER.fetch_add(1, Ordering::Relaxed).to_le_bytes());
    hex::encode(hasher.finalize())
}

/// Decrypt an Xpass `/data/*` response (AES-256-GCM, base64url, IV = first
/// 12 bytes, tag = last 16 bytes).
fn xpass_decrypt_data(body: &str, path: &str, token: &str) -> Option<Value> {
    let mut parts = token.split('.');
    let (Some(_prefix), Some(signature)) = (parts.next(), parts.next()) else {
        return None;
    };
    if parts.next().is_some()
        || signature.len() != 64
        || !signature
            .bytes()
            .all(|byte| matches!(byte, b'0'..=b'9' | b'a'..=b'f'))
    {
        return None;
    }

    let key = Sha256::digest(format!("{XPASS_KEY_PREFIX}{path}|{token}").as_bytes());
    let cleaned: String = body
        .trim()
        .chars()
        .filter(|character| !character.is_ascii_whitespace())
        .collect();
    let mut b64 = cleaned.replace('-', "+").replace('_', "/");
    b64.push_str(&"=".repeat((4 - b64.len() % 4) % 4));
    let raw = base64::engine::general_purpose::STANDARD
        .decode(b64.as_bytes())
        .ok()?;
    if raw.len() <= 12 + 16 {
        return None;
    }
    let cipher = Aes256Gcm::new_from_slice(&key).ok()?;
    let plain = cipher
        .decrypt(Nonce::from_slice(&raw[..12]), &raw[12..])
        .ok()?;
    serde_json::from_slice(&plain).ok()
}

fn parse_mapple_token_response(body: &str, now_ms: f64) -> Option<String> {
    let value: Value = serde_json::from_str(body).ok()?;
    let object = value.as_object()?;
    let token = object.get("token")?.as_str()?;
    if token.chars().count() < 3 {
        return None;
    }
    if let Some(expires_at) = object.get("expiresAt").and_then(Value::as_f64) {
        if expires_at <= now_ms {
            return None;
        }
    }
    Some(token.to_string())
}

fn find_data_url(html: &str) -> Option<String> {
    let regex = Regex::new(r#"var dataUrl="([^"]+)""#).ok()?;
    regex
        .captures(html)
        .and_then(|captures| captures.get(1))
        .map(|matched| matched.as_str().to_string())
}

/// Address of the playlist in a VixSrc page, with its English sound.
fn vixsrc_playlist(html: &str) -> Option<String> {
    let value = |pattern: &str| {
        let found = Regex::new(pattern).ok()?.captures(html)?;
        Some(found[1].to_string())
    };
    let token = value(r"'token'\s*:\s*'([^']+)'")?;
    let expires = value(r"'expires'\s*:\s*'(\d+)'")?;
    let url = value(r"\burl\s*:\s*'(https://[^']+)'")?;
    let sep = if url.contains('?') { '&' } else { '?' };
    // 1080p has to be asked for, and only when there is one. The last word is
    // for the players, which know a playlist by its name.
    let full = value(r"canPlayFHD\s*=\s*(true)").map_or("", |_| "&h=1");
    Some(format!("{url}{sep}token={token}&expires={expires}{full}&lang=en&format=.m3u8"))
}

fn find_embedded_token(html: &str) -> Option<String> {
    let regex = Regex::new(r#"window\.__REQUEST_TOKEN__\s*=\s*["']([^"']+)["']"#).ok()?;
    regex
        .captures(html)
        .and_then(|captures| captures.get(1))
        .map(|matched| matched.as_str().to_string())
}

fn set_header(headers: &mut Vec<(String, String)>, key: &str, value: &str) {
    if let Some((_, existing)) = headers.iter_mut().find(|(name, _)| name == key) {
        *existing = value.to_string();
    } else {
        headers.push((key.to_string(), value.to_string()));
    }
}

fn json_truthy(value: Option<&Value>) -> bool {
    match value {
        Some(Value::Null) | None => false,
        Some(Value::Bool(value)) => *value,
        Some(Value::Number(number)) => number.as_f64() != Some(0.0),
        Some(Value::String(value)) => !value.is_empty(),
        Some(Value::Array(value)) => !value.is_empty(),
        Some(Value::Object(value)) => !value.is_empty(),
    }
}

async fn sleep_after(duration: Duration) {
    // No timer dependency is available in this crate: wake the executor from
    // a detached thread. Cancelled timers simply finish their sleep and drop
    // the sender, without blocking process exit.
    let (sender, receiver) = futures::channel::oneshot::channel::<()>();
    std::thread::spawn(move || {
        std::thread::sleep(duration);
        let _ = sender.send(());
    });
    let _ = receiver.await;
}

async fn with_timeout<F: Future>(duration: Duration, future: F) -> Option<F::Output> {
    futures::pin_mut!(future);
    let timer = sleep_after(duration);
    futures::pin_mut!(timer);
    match select(future, timer).await {
        Either::Left((output, _)) => Some(output),
        Either::Right(_) => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use base64::engine::general_purpose::URL_SAFE_NO_PAD;

    #[test]
    fn quote_matches_python_percent_encoding() {
        assert_eq!(
            quote("L'été / 100%"),
            "L%27%C3%A9t%C3%A9%20/%20100%25"
        );
        assert_eq!(quote(&quote("A B")), "A%2520B");
        assert_eq!(quote("a-b_c.d~e/f"), "a-b_c.d~e/f");
    }

    fn xpass_token() -> String {
        format!("session.{}", "0123456789abcdef".repeat(4))
    }

    fn xpass_body(plain: &str, path: &str, token: &str, nonce: &[u8; 12]) -> Vec<u8> {
        let key = Sha256::digest(format!("{XPASS_KEY_PREFIX}{path}|{token}").as_bytes());
        let cipher = Aes256Gcm::new_from_slice(&key).unwrap();
        let encrypted = cipher
            .encrypt(Nonce::from_slice(nonce), plain.as_bytes())
            .unwrap();
        let mut raw = nonce.to_vec();
        raw.extend_from_slice(&encrypted);
        raw
    }

    #[test]
    fn xpass_decrypt_roundtrip() {
        let path = "/data/tv/1396/1/1";
        let token = xpass_token();
        let plain = r#"[{"name":"Xpass","url":"/mdata/x/playlist.json"}]"#;
        let raw = xpass_body(plain, path, &token, &[7u8; 12]);
        let body = URL_SAFE_NO_PAD.encode(raw);

        let parsed = xpass_decrypt_data(&body, path, &token).unwrap();
        assert_eq!(parsed[0]["name"], "Xpass");
        assert_eq!(parsed[0]["url"], "/mdata/x/playlist.json");
    }

    #[test]
    fn xpass_decrypt_rejects_bad_tokens_and_tampering() {
        let path = "/data/movie/1396";
        let token = xpass_token();
        let body = URL_SAFE_NO_PAD.encode(xpass_body(
            r#"{"ok":true}"#,
            path,
            &token,
            &[3u8; 12],
        ));
        assert!(xpass_decrypt_data(&body, path, &token).is_some());

        let short_sig = format!("session.{}", "a".repeat(63));
        assert!(xpass_decrypt_data(&body, path, &short_sig).is_none());
        let upper_sig = format!("session.{}", "A".repeat(64));
        assert!(xpass_decrypt_data(&body, path, &upper_sig).is_none());
        assert!(xpass_decrypt_data(&body, path, "no-dot").is_none());
        assert!(xpass_decrypt_data(&body, path, "a.b.c").is_none());

        // The path is part of the key: a different path cannot decrypt it.
        assert!(xpass_decrypt_data(&body, "/data/movie/1", &token).is_none());

        let mut tampered = xpass_body(r#"{"ok":true}"#, path, &token, &[3u8; 12]);
        let last = tampered.len() - 1;
        tampered[last] ^= 1;
        let tampered_body = URL_SAFE_NO_PAD.encode(tampered);
        assert!(xpass_decrypt_data(&tampered_body, path, &token).is_none());
    }

    #[test]
    fn xpass_decrypt_accepts_standard_base64_alphabet() {
        let path = "/data/movie/42";
        let token = xpass_token();
        let raw = xpass_body(r#"{"n":1}"#, path, &token, &[9u8; 12]);
        let body = base64::engine::general_purpose::STANDARD.encode(raw);
        assert!(xpass_decrypt_data(&body, path, &token).is_some());
    }

    #[test]
    fn mapple_token_response_validates_expiry_and_length() {
        let token =
            parse_mapple_token_response(r#"{"token":"abc123","expiresAt":2000}"#, 1000.0);
        assert_eq!(token.as_deref(), Some("abc123"));
        assert!(parse_mapple_token_response(r#"{"token":"ab"}"#, 1000.0).is_none());
        assert!(parse_mapple_token_response(
            r#"{"token":"abc123","expiresAt":1000}"#,
            1000.0
        )
        .is_none());
        assert!(parse_mapple_token_response(r#"{"token":"abc123","expiresIn":60}"#, 1000.0)
            .is_some());
        assert!(parse_mapple_token_response("[]", 1000.0).is_none());
        assert!(parse_mapple_token_response("not json", 1000.0).is_none());
    }

    #[test]
    fn html_helpers_extract_data_url_and_embedded_token() {
        let html = r#"<script>var dataUrl="/data/movie/1396?token=abc";</script>"#;
        assert_eq!(
            find_data_url(html).as_deref(),
            Some("/data/movie/1396?token=abc")
        );
        assert!(find_data_url("<html></html>").is_none());

        let legacy = r#"<script>window.__REQUEST_TOKEN__ = "tok_123";</script>"#;
        assert_eq!(find_embedded_token(legacy).as_deref(), Some("tok_123"));
        assert!(find_embedded_token("<html></html>").is_none());
    }

    #[test]
    fn vixsrc_page_gives_a_signed_playlist() {
        let page = |full: &str| {
            format!(
                "window.masterPlaylist = {{ params: {{ 'token': 'ab12', 'expires': '1803', }}, \
                 url: 'https://vixsrc.to/playlist/7', }}; window.canPlayFHD = {full}"
            )
        };
        assert_eq!(
            vixsrc_playlist(&page("false")).as_deref(),
            Some("https://vixsrc.to/playlist/7?token=ab12&expires=1803&lang=en&format=.m3u8")
        );
        assert_eq!(
            vixsrc_playlist(&page("true")).as_deref(),
            Some("https://vixsrc.to/playlist/7?token=ab12&expires=1803&h=1&lang=en&format=.m3u8")
        );
        assert!(vixsrc_playlist("<html></html>").is_none());
    }

    #[test]
    fn random_key_is_32_bytes_of_hex() {
        let first = random_key_hex();
        let second = random_key_hex();
        assert_eq!(first.len(), 64);
        assert!(first
            .bytes()
            .all(|byte| matches!(byte, b'0'..=b'9' | b'a'..=b'f')));
        assert_eq!(second.len(), 64);
        assert_ne!(first, second);
    }

    #[test]
    fn header_update_preserves_order() {
        let mut headers = vec![
            ("Referer".to_string(), "old".to_string()),
            ("Origin".to_string(), "origin".to_string()),
        ];
        set_header(&mut headers, "Referer", "new");
        assert_eq!(headers[0].1, "new");
        assert_eq!(headers.len(), 2);
        set_header(&mut headers, "Cookie", "c=1");
        assert_eq!(headers[2].0, "Cookie");
    }

    #[test]
    fn filters_relative_and_placeholder_urls() {
        assert!(is_playable_url("https://cdn.example/master.m3u8"));
        assert!(is_playable_url("http://cdn.example/video.mp4?token=1"));
        assert!(is_playable_url("https://cdn.example/video/error.mp4"));
        assert!(is_playable_url("https://cdn.example/errors/movie.m3u8"));
        assert!(!is_playable_url(""));
        assert!(!is_playable_url("  "));
        assert!(!is_playable_url("/video/error"));
        assert!(!is_playable_url("/mdata/x/playlist.json"));
        assert!(!is_playable_url("video/error"));
        assert!(!is_playable_url("https://cdn.example/video/error"));
        assert!(!is_playable_url("https://cdn.example/video/error?token=1"));
        assert!(!is_playable_url("https://cdn.example/video/error/"));
        assert!(!is_playable_url("https://cdn.example/notfound"));
        assert!(!is_playable_url("https://cdn.example/invalid"));
        assert!(!is_playable_url("javascript:alert(1)"));
        assert!(!is_playable_url("ftp://cdn.example/file.m3u8"));
        assert!(!is_playable_url("https://"));
        assert!(!is_playable_url("//cdn.example/master.m3u8"));
    }

    #[test]
    fn finalize_players_filters_placeholders_and_keeps_order() {
        let player = |name: &str, url: &str| Player {
            name: name.to_string(),
            url: url.to_string(),
            language: String::new(),
            headers: Vec::new(),
            slot: None,
        };
        let slots = vec![
            vec![
                player("Vidlink", " https://cdn.example/master.m3u8 "),
                player("Xpass (VXR 1)", "/video/error"),
            ],
            vec![
                player("Xpass", "https://cdn.example/video.mp4"),
                player("Vidlink duplicate", "https://cdn.example/master.m3u8"),
                player("Xpass error", "https://cdn.example/video/error"),
                player("relative", "video/error"),
            ],
        ];
        let players = finalize_players(slots);
        assert_eq!(
            players.iter().map(|player| player.name.as_str()).collect::<Vec<_>>(),
            vec!["Vidlink", "Xpass"]
        );
        assert_eq!(players[0].url, "https://cdn.example/master.m3u8");
        assert!(players.iter().all(|player| is_playable_url(&player.url)));
        assert!(finalize_players(vec![vec![player("bad", "/video/error")]]).is_empty());
    }

    #[tokio::test]
    #[ignore = "live network: films on Xpass"]
    async fn live_xpass_films() {
        let http: Arc<dyn HttpClient> = Arc::new(freeflix_http::WreqHttpClient::new().unwrap());
        let source = GoldenMs::new(http);
        let ids = ["350", "27205", "155", "693134"];
        let runs = ids.map(|id| {
            let source = &source;
            async move {
                let started = Instant::now();
                let players = source.search_xpass(Some(id), None, None, true).await;
                println!("BACK film {id}: {} in {:?}", players.len(), started.elapsed());
                if let Some(player) = players.first() {
                    println!("BACK    {}", player.url);
                }
                players.len()
            }
        });
        let counts = futures::future::join_all(runs).await;
        assert!(counts.iter().any(|count| *count > 0));
    }

    #[tokio::test]
    #[ignore = "live network: what each backend answers"]
    async fn live_backends() {
        let http: Arc<dyn HttpClient> = Arc::new(freeflix_http::WreqHttpClient::new().unwrap());
        let source = GoldenMs::new(http);
        for (id, season, episode, movie) in [("350", None, None, true), ("124364", Some(1), Some(1), false)] {
            let id = Some(id);
            let (a, b, c, d, e) = futures::join!(
                source.search_vidlink(id, season, episode, movie),
                source.search_xpass(id, season, episode, movie),
                source.search_mapple(id, season, episode, movie),
                source.search_videasy("From", id, None, None, season, episode, movie),
                source.search_vixsrc(id, season, episode, movie),
            );
            for (name, players) in [("vidlink", a), ("xpass", b), ("mapple", c), ("videasy", d), ("vixsrc", e)] {
                println!("BACK movie={movie} {name}: {}", players.len());
                for player in players.iter().take(4) {
                    println!("BACK    {} {}", player.name, player.url.chars().take(140).collect::<String>());
                }
            }
        }
    }

    #[tokio::test]
    #[ignore = "network: hits the GoldenMS providers"]
    async fn live_extract_smoke() {
        let http = Arc::new(freeflix_http::WreqHttpClient::new().expect("http client"));
        let extractor = GoldenMs::new(http);
        let players = extractor
            .extract(
                "Game of Thrones",
                Some("1399"),
                Some("tt0944947"),
                Some("2011"),
                Some(1),
                Some(1),
                false,
            )
            .await;
        for player in &players {
            eprintln!("GoldenMS player: {} | {}", player.name, player.url);
        }
        assert!(!players.is_empty(), "expected at least one player");
        assert!(
            players.iter().all(|player| is_playable_url(&player.url)),
            "GoldenMS returned a relative or placeholder player URL"
        );
        assert!(players
            .iter()
            .all(|player| !player.url.to_ascii_lowercase().contains("/video/error")));
    }
}
