//! YacineTV live-match catalogue (the same source the terminal Match screen uses).
//!
//! The API host rotates; Firebase Remote Config points at the live one. Payloads
//! are base64 + XOR encrypted with a key plus the server timestamp header.

use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use anyhow::{anyhow, bail, Context, Result};
use base64::Engine;
use freeflix_http::{HttpClient, WreqHttpClient};
use serde::{Deserialize, Serialize};
use serde_json::Value;

const KEY: &[u8] = b"c!xZj+N9&G@Ev@vw";
const UA: &str = "okhttp/4.12.0";
const FALLBACK_HOSTS: &[&str] = &["def111.ycnapi.com", "def001.ycnapi.com", "def.yacinelive.com"];
const RC_URL: &str = "https://firebaseremoteconfig.googleapis.com/v1/projects/ycntv-7a08e/namespaces/firebase:fetch?key=AIzaSyDRKL14PPiXzk7qNUNLgV2IsjasxNpWLeU";

const REQUEST_TIMEOUT: Duration = Duration::from_secs(9);

static HOST_CACHE: OnceLock<Mutex<Option<String>>> = OnceLock::new();

fn host_cache() -> &'static Mutex<Option<String>> {
    HOST_CACHE.get_or_init(|| Mutex::new(None))
}

fn remember_host(host: &str) {
    if let Ok(mut slot) = host_cache().lock() {
        if slot.as_deref() == Some(host) {
            return;
        }
        *slot = Some(host.to_string());
    }
    if let Some(path) = host_file() {
        let _ = std::fs::write(path, host);
    }
}

fn cached_host() -> Option<String> {
    let mut slot = host_cache().lock().ok()?;
    if slot.is_none() {
        *slot = std::fs::read_to_string(host_file()?)
            .ok()
            .filter(|host| valid_host(host));
    }
    slot.clone()
}

fn host_file() -> Option<std::path::PathBuf> {
    Some(crate::api::state::state_dir().ok()?.join("live_host.txt"))
}

fn valid_host(host: &str) -> bool {
    let host = host.trim().trim_end_matches('.');
    host.len() >= 4
        && host.len() <= 100
        && host.contains('.')
        && host.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'.' || b == b'-')
        && !host.starts_with('-')
        && !host.ends_with('-')
}

pub(crate) fn unix_now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

async fn remote_config_host(http: &Arc<dyn HttpClient>) -> Option<String> {
    let now = unix_now();
    let body = serde_json::json!({
        "app_id": "1:692330584196:android:df021404468b881f04cad1",
        "package_name": "com.ytv.pronew",
        "language_code": "en",
        "platform_version": "14",
        "sdk_version": "22.0.0",
        "app_version": "15.0",
        "app_instance_id": format!("{now:x}freeflix"),
        "time_zone": "Africa/Douala",
    })
    .to_string();
    let response = tokio::time::timeout(
        Duration::from_secs(12),
        http.post_json(
            RC_URL,
            &[("User-Agent", UA), ("Content-Type", "application/json")],
            &body,
        ),
    )
    .await
    .ok()?
    .ok()?;
    if response.status != 200 {
        return None;
    }
    let value: Value = serde_json::from_str(&response.body).ok()?;
    let host = value
        .get("entries")?
        .get("defaults")?
        .as_str()?
        .trim()
        .trim_start_matches("https://")
        .trim_start_matches("http://")
        .split('/')
        .next()?
        .to_ascii_lowercase();
    if valid_host(&host) {
        Some(host)
    } else {
        None
    }
}

/// Next address to try: the last one that worked, the one the service
/// announces, then the usual ones. Asking for the announced one takes time, so
/// only when the first fails.
async fn next_host(http: &Arc<dyn HttpClient>, tried: &mut Vec<String>) -> Option<String> {
    // Tests against a local copy of the service.
    if let Ok(host) = std::env::var("FREEFLIX_LIVE_HOST") {
        let first = tried.is_empty();
        tried.push(host.clone());
        return first.then_some(host);
    }
    let mut next = cached_host().filter(|host| !tried.contains(host));
    if next.is_none() && !tried.iter().any(|host| host.is_empty()) {
        // An empty name remembers that the question was asked.
        tried.push(String::new());
        next = remote_config_host(http).await.filter(|host| !tried.contains(host));
    }
    let next = next.or_else(|| {
        FALLBACK_HOSTS
            .iter()
            .map(|host| host.to_string())
            .find(|host| !tried.contains(host))
    })?;
    tried.push(next.clone());
    Some(next)
}

fn decrypt_payload(payload: &str, timestamp: &str) -> Result<Value> {
    let raw = base64::engine::general_purpose::STANDARD
        .decode(payload.trim())
        .context("base64 decode")?;
    let key = [KEY, timestamp.as_bytes()].concat();
    if key.is_empty() {
        bail!("empty decryption key");
    }
    let plain: Vec<u8> = raw
        .iter()
        .enumerate()
        .map(|(index, byte)| byte ^ key[index % key.len()])
        .collect();
    serde_json::from_slice(&plain).context("decrypt JSON")
}

async fn request_json(host: &str, path: &str) -> Result<Value> {
    let http = WreqHttpClient::new()?;
    let mut last_error = String::from("no scheme answered");
    // Some networks refuse the encrypted address and accept the plain one.
    for scheme in ["https", "http"] {
        let url = format!("{scheme}://{host}{path}");
        let request = tokio::time::timeout(REQUEST_TIMEOUT, async {
            let answer = http
                .open(&url, &[("User-Agent", UA), ("Accept", "application/json")])
                .await?;
            let status = answer.status;
            let stamp = answer.header("t").unwrap_or_default().trim().to_string();
            anyhow::Ok((status, stamp, answer.text().await?))
        });
        let (status, stamp, body) = match request.await {
            Ok(Ok(answer)) => answer,
            Ok(Err(error)) => {
                last_error = format!("{scheme}: {error}");
                continue;
            }
            Err(_) => {
                last_error = format!("{scheme}: timeout");
                continue;
            }
        };
        if status != 200 {
            last_error = format!("{scheme}: HTTP {status}");
            continue;
        }
        // The time of the server is part of the key. The clock of the device
        // is only a guess, wrong on many phones.
        let now = unix_now() as i64;
        let guesses = [0i64, -1, 1, -2, 2].map(|offset| (now + offset).max(0).to_string());
        for stamp in std::iter::once(stamp).chain(guesses) {
            if stamp.is_empty() {
                continue;
            }
            if let Ok(value) = decrypt_payload(&body, &stamp) {
                return Ok(value);
            }
        }
        last_error = format!("{scheme}: payload decryption failed");
    }
    Err(anyhow!(last_error))
}

/// The order to try the streams in. "Multi" is the official feed and holds
/// when the others are overloaded.
fn stream_rank(name: &str) -> u8 {
    let name = name.to_lowercase();
    let has = |words: &[&str]| words.iter().any(|word| name.contains(word));
    if has(&["multi"]) {
        0
    } else if has(&["4k", "2160", "uhd", "1440", "2k"]) {
        1
    } else if has(&["fhd", "1080", "full", "hd"]) {
        2
    } else if has(&["low", "360", "240", "480"]) {
        4
    } else {
        3
    }
}

/// Streams of a match: every channel at once, best first, each with a name of
/// its own.
pub(crate) async fn match_streams(
    http: &Arc<dyn HttpClient>,
    event_ids: &str,
) -> Result<Vec<LiveStream>> {
    let found = futures::future::join_all(event_ids.split(',').map(|id| streams(http, id))).await;
    let mut all: Vec<LiveStream> = Vec::new();
    let mut failure = None;
    for channel in found {
        match channel {
            Ok(channel) => {
                for stream in channel {
                    if !all.iter().any(|known| known.url == stream.url) {
                        all.push(stream);
                    }
                }
            }
            Err(error) => failure = Some(error),
        }
    }
    if let Some(error) = failure.filter(|_| all.is_empty()) {
        return Err(error);
    }
    all.sort_by_key(|stream| stream_rank(&stream.name));
    let names: Vec<String> = all.iter().map(|stream| stream.name.clone()).collect();
    for (index, stream) in all.iter_mut().enumerate() {
        let same = names[..index].iter().filter(|name| **name == stream.name).count();
        if same > 0 {
            stream.name = format!("{} ({})", stream.name, same + 1);
        }
    }
    Ok(all)
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub(crate) struct LiveEvent {
    pub id: String,
    pub championship: String,
    pub channel: String,
    pub start: i64,
    pub end: i64,
    pub home: String,
    pub away: String,
    pub home_logo: String,
    pub away_logo: String,
}

impl LiveEvent {
    pub fn is_live(&self) -> bool {
        let now = unix_now() as i64;
        self.start <= now && now < self.end.max(self.start + 60)
    }

    pub fn is_upcoming(&self) -> bool {
        self.start > unix_now() as i64
    }
}

#[derive(Clone, Debug)]
pub(crate) struct LiveStream {
    pub name: String,
    pub url: String,
    pub headers: Vec<(String, String)>,
}

fn parse_events(value: &Value) -> Vec<LiveEvent> {
    let Some(items) = value.get("data").and_then(|v| v.as_array()) else {
        return Vec::new();
    };
    items
        .iter()
        .filter_map(|item| {
            let start = item.get("start_time")?.as_i64()?;
            let end = item
                .get("end_time")
                .and_then(|v| v.as_i64())
                .filter(|end| *end >= start)
                .unwrap_or(start + 2 * 3600);
            let team_name = |key: &str| {
                item.get(key)
                    .and_then(|team| team.get("name"))
                    .and_then(|v| v.as_str())
                    .unwrap_or("?")
                    .to_string()
            };
            let team_logo = |key: &str| {
                item.get(key)
                    .and_then(|team| team.get("logo"))
                    .and_then(|v| v.as_str())
                    .unwrap_or("")
                    .to_string()
            };
            let id = item.get("id").and_then(|v| v.as_str()).map(str::to_string).unwrap_or_else(|| {
                item.get("id").map(|v| v.to_string()).unwrap_or_default()
            });
            if id.is_empty() {
                return None;
            }
            Some(LiveEvent {
                id,
                championship: item.get("champions").and_then(|v| v.as_str()).unwrap_or("").to_string(),
                channel: item.get("channel").and_then(|v| v.as_str()).unwrap_or("").to_string(),
                start,
                end,
                home: team_name("team_1"),
                away: team_name("team_2"),
                home_logo: team_logo("team_1"),
                away_logo: team_logo("team_2"),
            })
        })
        .collect()
}

pub(crate) async fn events(http: &Arc<dyn HttpClient>) -> Result<Vec<LiveEvent>> {
    let mut errors = Vec::new();
    let mut tried = Vec::new();
    while let Some(host) = next_host(http, &mut tried).await {
        match request_json(&host, "/api/events").await {
            Ok(value) => {
                let events = parse_events(&value);
                if !events.is_empty() {
                    remember_host(&host);
                    return Ok(events);
                }
                errors.push(format!("{host}: empty catalogue"));
            }
            Err(error) => errors.push(format!("{host}: {error}")),
        }
    }
    // It answered, and has nothing to announce: not the same as no answer.
    if errors.iter().any(|error| error.ends_with("empty catalogue")) {
        return Ok(Vec::new());
    }
    bail!("catalogue live indisponible: {}", errors.join("; "))
}

pub(crate) async fn streams(http: &Arc<dyn HttpClient>, event_id: &str) -> Result<Vec<LiveStream>> {
    let mut errors = Vec::new();
    let mut tried = Vec::new();
    while let Some(host) = next_host(http, &mut tried).await {
        let path = format!("/api/event/{event_id}");
        match request_json(&host, &path).await {
            Ok(value) => {
                let items = value
                    .get("data")
                    .and_then(|v| v.as_array())
                    .cloned()
                    .unwrap_or_default();
                let mut streams = Vec::new();
                for item in items {
                    if item.get("drm").and_then(|v| v.as_bool()).unwrap_or(false) {
                        continue;
                    }
                    let url = item.get("url").and_then(|v| v.as_str()).unwrap_or("").trim();
                    if !url.starts_with("http://") && !url.starts_with("https://") {
                        continue;
                    }
                    let mut headers: Vec<(String, String)> = item
                        .get("headers")
                        .and_then(|v| v.as_object())
                        .map(|headers| {
                            headers
                                .iter()
                                .filter_map(|(key, value)| {
                                    value.as_str().filter(|value| !value.is_empty()).map(|value| {
                                        (key.to_string(), value.to_string())
                                    })
                                })
                                .collect()
                        })
                        .unwrap_or_default();
                    let has = |headers: &[(String, String)], name: &str| {
                        headers.iter().any(|(key, _)| key.eq_ignore_ascii_case(name))
                    };
                    if !has(&headers, "Referer") {
                        if let Some(referer) = item.get("referer").and_then(|v| v.as_str()) {
                            headers.push(("Referer".to_string(), referer.to_string()));
                        }
                    }
                    if !has(&headers, "User-Agent") {
                        if let Some(agent) = item.get("user_agent").and_then(|v| v.as_str()) {
                            headers.push(("User-Agent".to_string(), agent.to_string()));
                        }
                    }
                    streams.push(LiveStream {
                        name: item.get("name").and_then(|v| v.as_str()).unwrap_or("?").to_string(),
                        url: url.to_string(),
                        headers,
                    });
                }
                if !streams.is_empty() {
                    remember_host(&host);
                    return Ok(streams);
                }
                errors.push(format!("{host}: no playable stream"));
            }
            Err(error) => errors.push(format!("{host}: {error}")),
        }
    }
    bail!("flux live indisponibles: {}", errors.join("; "))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn streams_are_tried_in_the_right_order() {
        let mut names = ["Low", "SD", "HD", "4K", "Multi"];
        names.sort_by_key(|name| stream_rank(name));
        assert_eq!(names, ["Multi", "4K", "HD", "SD", "Low"]);
    }

    #[tokio::test]
    #[ignore]
    async fn live_catalogue_smoke() {
        let http: Arc<dyn HttpClient> = Arc::new(WreqHttpClient::new().expect("http"));
        let events = events(&http).await.expect("live catalogue");
        eprintln!("live events: {}", events.len());
        if let Ok(path) = std::env::var("SAVE_EVENTS") {
            std::fs::write(path, serde_json::to_vec(&events).unwrap()).unwrap();
        }
        for event in events.iter().take(5) {
            eprintln!("{} {} vs {}", event.id, event.home, event.away);
        }
        assert!(!events.is_empty());
    }
}
