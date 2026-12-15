//! YacineTV live-match catalogue (the same source the terminal Match screen uses).
//!
//! The API host rotates; Firebase Remote Config points at the live one. Payloads
//! are base64 + XOR encrypted with a key plus the server timestamp header.

use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use anyhow::{anyhow, bail, Context, Result};
use base64::Engine;
use freeflix_http::HttpClient;
use serde_json::Value;

const KEY: &[u8] = b"c!xZj+N9&G@Ev@vw";
const UA: &str = "okhttp/4.12.0";
const FALLBACK_HOSTS: &[&str] = &["def111.ycnapi.com", "def001.ycnapi.com", "def.yacinelive.com"];
const RC_URL: &str = "https://firebaseremoteconfig.googleapis.com/v1/projects/ycntv-7a08e/namespaces/firebase:fetch?key=AIzaSyDRKL14PPiXzk7qNUNLgV2IsjasxNpWLeU";

static HOST_CACHE: OnceLock<Mutex<Option<String>>> = OnceLock::new();

fn host_cache() -> &'static Mutex<Option<String>> {
    HOST_CACHE.get_or_init(|| Mutex::new(None))
}

fn remember_host(host: &str) {
    if let Ok(mut slot) = host_cache().lock() {
        *slot = Some(host.to_string());
    }
}

fn cached_host() -> Option<String> {
    host_cache().lock().ok().and_then(|slot| slot.clone())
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

fn unix_now() -> u64 {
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

async fn hosts_to_try(http: &Arc<dyn HttpClient>) -> Vec<String> {
    let mut hosts = Vec::new();
    if let Some(host) = cached_host() {
        hosts.push(host);
    }
    if let Some(host) = remote_config_host(http).await {
        if !hosts.contains(&host) {
            hosts.push(host);
        }
    }
    for host in FALLBACK_HOSTS {
        if !hosts.iter().any(|known| known == host) {
            hosts.push((*host).to_string());
        }
    }
    hosts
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

async fn request_json(
    http: &Arc<dyn HttpClient>,
    host: &str,
    path: &str,
) -> Result<Value> {
    let headers = [("User-Agent", UA), ("Accept", "application/json")];
    let mut last_error = String::from("no scheme answered");
    for scheme in ["https", "http"] {
        let url = format!("{scheme}://{host}{path}");
        let response = match tokio::time::timeout(
            Duration::from_secs(12),
            http.get_with_headers(&url, &headers),
        )
        .await
        {
            Ok(Ok(response)) => response,
            Ok(Err(error)) => {
                last_error = format!("{scheme}: {error}");
                continue;
            }
            Err(_) => {
                last_error = format!("{scheme}: timeout");
                continue;
            }
        };
        if response.status != 200 {
            last_error = format!("{scheme}: HTTP {}", response.status);
            continue;
        }
        let now = unix_now();
        for offset in [0i64, -1, 1, -2, 2] {
            let stamp = (now as i64 + offset).max(0).to_string();
            if let Ok(value) = decrypt_payload(&response.body, &stamp) {
                return Ok(value);
            }
        }
        last_error = format!("{scheme}: payload decryption failed");
    }
    Err(anyhow!(last_error))
}

#[derive(Clone, Debug)]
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
    for host in hosts_to_try(http).await {
        match request_json(http, &host, "/api/events").await {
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
    bail!("catalogue live indisponible: {}", errors.join("; "))
}

pub(crate) async fn streams(http: &Arc<dyn HttpClient>, event_id: &str) -> Result<Vec<LiveStream>> {
    let mut errors = Vec::new();
    for host in hosts_to_try(http).await {
        let path = format!("/api/event/{event_id}");
        match request_json(http, &host, &path).await {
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
    use freeflix_http::WreqHttpClient;

    #[tokio::test]
    #[ignore]
    async fn live_catalogue_smoke() {
        let http: Arc<dyn HttpClient> = Arc::new(WreqHttpClient::new().expect("http"));
        let events = events(&http).await.expect("live catalogue");
        eprintln!("live events: {}", events.len());
        for event in events.iter().take(5) {
            eprintln!("{} {} vs {}", event.id, event.home, event.away);
        }
        assert!(!events.is_empty());
    }
}
