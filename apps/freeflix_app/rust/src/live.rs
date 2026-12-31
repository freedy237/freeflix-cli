//! YacineTV live-match catalogue (the same source the terminal Match screen uses).
//!
//! The API host rotates; Firebase Remote Config points at the live one. Payloads
//! are base64 + XOR encrypted with a key plus the server timestamp header.

use std::collections::HashMap;
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use anyhow::{anyhow, bail, Context, Result};
use base64::Engine;
use futures::future::Either;
use freeflix_http::{HttpClient, WreqHttpClient};
use regex::Regex;
use serde::{Deserialize, Serialize};
use serde_json::Value;

const KEY: &[u8] = b"c!xZj+N9&G@Ev@vw";
const UA: &str = "okhttp/4.12.0";
const RC_ANDROID_PACKAGE: &str = "com.ytv.pronew";
const RC_ANDROID_CERT: &str = "5088D66753061B1B1D7698E91EDADB4DE2C378D7";
const FALLBACK_HOSTS: &[&str] = &["def111.ycnapi.com", "def001.ycnapi.com", "def.yacinelive.com"];
const CATALOG_FALLBACK_HOSTS: &[&str] = &["xxx004.ycnapi.com"];
const RC_URL: &str = "https://firebaseremoteconfig.googleapis.com/v1/projects/ycntv-7a08e/namespaces/firebase:fetch?key=AIzaSyDRKL14PPiXzk7qNUNLgV2IsjasxNpWLeU";

#[derive(Clone, Copy)]
struct RcProfile {
    app_id: &'static str,
    package: &'static str,
    cert: &'static str,
    version: &'static str,
    fallbacks: &'static [&'static str],
}

const PLAYBACK_PROFILE: RcProfile = RcProfile {
    app_id: "1:692330584196:android:df021404468b881f04cad1",
    package: RC_ANDROID_PACKAGE,
    cert: RC_ANDROID_CERT,
    version: "15.0",
    fallbacks: FALLBACK_HOSTS,
};

const CATALOG_PROFILE: RcProfile = RcProfile {
    app_id: "1:692330584196:android:68ea9f0c920aa17904cad1",
    package: "ver3.ycntivi.off",
    cert: "81E2354EE2CCF71ADA90394F6C8BF74C66B01DB6",
    version: "3.1",
    fallbacks: CATALOG_FALLBACK_HOSTS,
};

const REQUEST_TIMEOUT: Duration = Duration::from_secs(9);
const SECOND_CHANCE: Duration = Duration::from_millis(2500);
/// The home page and the schedule ask for the same list at the same moment.
const EVENTS_LIFETIME: Duration = Duration::from_secs(20);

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

async fn remote_config_host_for(http: &Arc<dyn HttpClient>, profile: RcProfile) -> Option<String> {
    let now = unix_now();
    let body = serde_json::json!({
        "app_id": profile.app_id,
        "package_name": profile.package,
        "language_code": "en",
        "platform_version": "14",
        "sdk_version": "22.0.0",
        "app_version": profile.version,
        "app_instance_id": format!("{now:x}freeflix"),
        "time_zone": "Africa/Douala",
    })
    .to_string();
    let response = tokio::time::timeout(
        Duration::from_secs(12),
        http.post_json(
            RC_URL,
            &[
                ("User-Agent", UA),
                ("Content-Type", "application/json"),
                // Firebase API-key restrictions check the calling Android app.
                // The real clients get these headers from the Firebase SDK.
                ("X-Android-Package", profile.package),
                ("X-Android-Cert", profile.cert),
            ],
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

async fn remote_config_host(http: &Arc<dyn HttpClient>) -> Option<String> {
    remote_config_host_for(http, PLAYBACK_PROFILE).await
}

fn unique_hosts(candidates: impl IntoIterator<Item = String>) -> Vec<String> {
    let mut hosts = Vec::new();
    for host in candidates {
        if valid_host(&host) && !hosts.contains(&host) {
            hosts.push(host);
        }
    }
    hosts
}

fn ipv4_http(http: &Arc<dyn HttpClient>) -> Arc<dyn HttpClient> {
    WreqHttpClient::application_ipv4(UA)
        .map(|client| Arc::new(client) as Arc<dyn HttpClient>)
        .unwrap_or_else(|_| http.clone())
}

async fn catalog_hosts(http: &Arc<dyn HttpClient>) -> Vec<String> {
    let rc_http = ipv4_http(http);
    let configured = remote_config_host_for(&rc_http, CATALOG_PROFILE).await;
    unique_hosts(
        configured
            .into_iter()
            .chain(CATALOG_PROFILE.fallbacks.iter().map(|host| (*host).to_string())),
    )
}

async fn playback_hosts(http: &Arc<dyn HttpClient>) -> Vec<String> {
    let rc_http = ipv4_http(http);
    let configured = remote_config_host_for(&rc_http, PLAYBACK_PROFILE).await;
    unique_hosts(
        configured
            .into_iter()
            .chain(cached_host())
            .chain(PLAYBACK_PROFILE.fallbacks.iter().map(|host| (*host).to_string())),
    )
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
    // Some networks refuse the encrypted address and accept the plain one. It
    // is asked as soon as the first fails or is late, not after its full wait.
    let mut encrypted = Box::pin(request_scheme("https", host, path));
    let late = match tokio::time::timeout(SECOND_CHANCE, &mut encrypted).await {
        Ok(Ok(value)) => return Ok(value),
        Ok(Err(error)) => Some(error),
        Err(_) => None,
    };
    let mut plain = Box::pin(request_scheme("http", host, path));
    if let Some(error) = late {
        return plain.await.map_err(|other| anyhow!("{error}; {other}"));
    }
    match futures::future::select(encrypted, plain.as_mut()).await {
        Either::Left((Ok(value), _)) | Either::Right((Ok(value), _)) => Ok(value),
        Either::Left((Err(error), plain)) => {
            plain.await.map_err(|other| anyhow!("{error}; {other}"))
        }
        Either::Right((Err(error), encrypted)) => {
            encrypted.await.map_err(|other| anyhow!("{other}; {error}"))
        }
    }
}

async fn request_scheme(scheme: &str, host: &str, path: &str) -> Result<Value> {
    let http = WreqHttpClient::application_ipv4(UA)?;
    let url = format!("{scheme}://{host}{path}");
    let (status, stamp, body) = tokio::time::timeout(REQUEST_TIMEOUT, async {
        let answer = http
            .open(&url, &[("User-Agent", UA), ("Accept", "application/json")])
            .await?;
        let status = answer.status;
        let stamp = answer.header("t").unwrap_or_default().trim().to_string();
        anyhow::Ok((status, stamp, answer.text().await?))
    })
    .await
    .map_err(|_| anyhow!("{scheme}: timeout"))?
    .map_err(|error| anyhow!("{scheme}: {error}"))?;
    if status != 200 {
        bail!("{scheme}: HTTP {status}");
    }
    // The time of the server is part of the key. The clock of the device
    // is only a guess, wrong on many phones.
    let now = unix_now() as i64;
    let guesses = [0i64, -1, 1, -2, 2].map(|offset| (now + offset).max(0).to_string());
    std::iter::once(stamp)
        .chain(guesses)
        .filter(|stamp| !stamp.is_empty())
        .find_map(|stamp| decrypt_payload(&body, &stamp).ok())
        .ok_or_else(|| anyhow!("{scheme}: payload decryption failed"))
}

/// The catalog is served by the Yacine TV app (HTTPS), while playback
/// descriptors are served by the YTV PRO playback app (HTTP preferred).
async fn request_yacine_on(host: &str, path: &str, prefer_https: bool) -> Result<Value> {
    let schemes = if prefer_https { ["https", "http"] } else { ["http", "https"] };
    let mut last = None;
    for scheme in schemes {
        match tokio::time::timeout(
            Duration::from_secs(8),
            request_scheme(scheme, host, path),
        )
        .await
        {
            Ok(Ok(value)) => return Ok(value),
            Ok(Err(error)) => last = Some(error),
            Err(_) => last = Some(anyhow!("{scheme}: timeout")),
        }
    }
    Err(last.unwrap_or_else(|| anyhow!("serveur YacineTV indisponible")))
}

fn value_string(value: Option<&Value>) -> Option<String> {
    let value = value?;
    match value {
        Value::String(text) if !text.trim().is_empty() => Some(text.trim().to_string()),
        Value::Number(number) => Some(number.to_string()),
        _ => None,
    }
}

/// Keys used to match a catalogue beIN channel with its YacineTV entry, even
/// when the provider prefixes `SPORTS` or adds a country/feed suffix.
pub(crate) fn yacine_bein_keys(name: &str) -> Vec<String> {
    let mut tokens: Vec<String> = name
        .split(|character: char| !character.is_ascii_alphanumeric())
        .filter(|token| !token.is_empty())
        .map(str::to_ascii_uppercase)
        .collect();
    if tokens.first().is_some_and(|token| token == "BEIN") {
        tokens.remove(0);
    }
    tokens.retain(|token| token != "SPORTS");
    let primary = tokens.join(" ");
    let mut keys = vec![primary.clone()];
    if primary == "QATAR" {
        keys.push(String::new());
    } else if let Some(rest) = primary.strip_suffix(" QATAR") {
        keys.push(rest.to_string());
    }
    if tokens.len() >= 3
        && tokens[0] == "MOVIES"
        && tokens[1].chars().all(|character| character.is_ascii_digit())
    {
        keys.push(format!("{} {}", tokens[0], tokens[1]));
    }
    keys.dedup();
    keys
}

fn yacine_bein_category_rank(name: &str) -> Option<u8> {
    let upper = name.to_ascii_uppercase();
    if !upper.contains("BEIN") {
        return None;
    }
    if upper.contains("1080") {
        Some(0)
    } else if upper.contains("ENTERTAINMENT") {
        Some(1)
    } else if upper.contains("720") {
        Some(2)
    } else if upper.contains("360") {
        Some(3)
    } else if upper.contains("244") {
        Some(4)
    } else {
        Some(5)
    }
}

/// Fetch the YacineTV channel identifiers for every beIN entry, keyed by the
/// canonical names above. Catalog results are short-lived and kept in memory.
pub(crate) async fn yacine_bein_channels(
    http: &Arc<dyn HttpClient>,
) -> Option<HashMap<String, String>> {
    static CACHE: OnceLock<Mutex<Option<(Instant, HashMap<String, String>)>>> = OnceLock::new();
    let cache = CACHE.get_or_init(|| Mutex::new(None));
    if let Ok(guard) = cache.lock() {
        if let Some((at, values)) = guard.as_ref() {
            if at.elapsed() < Duration::from_secs(10 * 60) {
                return Some(values.clone());
            }
        }
    }
    for host in catalog_hosts(http).await {
        let Ok(categories) = request_yacine_on(&host, "/api/categories", true).await else {
            continue;
        };
        let mut packages: Vec<(u8, String)> = categories
            .get("data")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
            .filter_map(|category| {
                let name = category.get("name")?.as_str()?;
                let rank = yacine_bein_category_rank(name)?;
                let id = value_string(category.get("id"))?;
                Some((rank, id))
            })
            .collect();
        packages.sort_by_key(|(rank, _)| *rank);
        if packages.is_empty() {
            continue;
        }
        let mut found = HashMap::new();
        let mut answered = false;
        for (_, package_id) in packages {
            let path = format!("/api/categories/{package_id}/channels");
            let Ok(channels) = request_yacine_on(&host, &path, true).await else {
                continue;
            };
            answered = true;
            for channel in channels
                .get("data")
                .and_then(Value::as_array)
                .into_iter()
                .flatten()
            {
                let Some(name) = channel.get("name").and_then(Value::as_str) else {
                    continue;
                };
                let Some(id) = value_string(channel.get("id")) else {
                    continue;
                };
                for key in yacine_bein_keys(name) {
                    found.entry(key).or_insert_with(|| id.clone());
                }
            }
        }
        if answered && !found.is_empty() {
            if let Ok(mut guard) = cache.lock() {
                *guard = Some((Instant::now(), found.clone()));
            }
            return Some(found);
        }
    }
    None
}

pub(crate) async fn yacine_bein_channel_id(
    http: &Arc<dyn HttpClient>,
    channel_name: &str,
) -> Option<String> {
    let channels = yacine_bein_channels(http).await?;
    yacine_bein_keys(channel_name)
        .into_iter()
        .find_map(|key| channels.get(&key).filter(|id| !id.is_empty()).cloned())
}

#[derive(Clone, Debug)]
pub(crate) struct YacineChannelStream {
    pub url: String,
    pub headers: Vec<(String, String)>,
    pub dash: bool,
}

pub(crate) fn yacine_channel_id(raw: &str) -> Option<&str> {
    raw.strip_prefix("yacine://channel/").filter(|id| {
        !id.is_empty() && id.bytes().all(|byte| byte.is_ascii_digit())
    })
}

/// Official MyCRTV live channels use fresh signed links from their API.
pub(crate) fn crtv_channel_id(raw: &str) -> Option<&str> {
    raw.strip_prefix("crtv://channel/").filter(|id| {
        !id.is_empty() && id.bytes().all(|byte| byte.is_ascii_digit())
    })
}

fn parse_crtv_channel_stream(value: &Value) -> Option<String> {
    for key in ["direct_url", "web_url", "android_url"] {
        if let Some(url) = value.get(key).and_then(Value::as_str) {
            let url = url.trim();
            if url.starts_with("http://") || url.starts_with("https://") {
                return Some(url.to_string());
            }
        }
    }
    None
}

pub(crate) async fn crtv_channel_stream(
    http: &Arc<dyn HttpClient>,
    channel_id: &str,
) -> Result<(String, Vec<(String, String)>)> {
    if crtv_channel_id(&format!("crtv://channel/{channel_id}")).is_none() {
        bail!("identifiant CRTV invalide");
    }
    let url = format!("https://tveapi.acan.group/myapiv2/directplayback/{channel_id}/json");
    let answer = tokio::time::timeout(
        Duration::from_secs(8),
        http.get_with_headers(
            &url,
            &[
                (
                    "User-Agent",
                    "Mozilla/5.0 (X11; Linux x86_64) AppleWebKit/537.36 Chrome/131.0.0.0 Safari/537.36",
                ),
                ("Accept", "application/json"),
            ],
        ),
    )
    .await
    .map_err(|_| anyhow!("CRTV officiel: délai dépassé"))?
    .map_err(|error| anyhow!("CRTV officiel: {error}"))?;
    if answer.status != 200 {
        bail!("CRTV officiel: HTTP {}", answer.status);
    }
    let root: Value = serde_json::from_str(&answer.body)
        .map_err(|error| anyhow!("CRTV officiel: réponse invalide ({error})"))?;
    let stream_url = parse_crtv_channel_stream(&root)
        .ok_or_else(|| anyhow!("CRTV officiel: aucun flux dans la réponse"))?;
    let headers = vec![(
        "User-Agent".to_string(),
        "Mozilla/5.0 (X11; Linux x86_64) AppleWebKit/537.36 Chrome/131.0.0.0 Safari/537.36"
            .to_string(),
    )];
    Ok((stream_url, headers))
}

fn put_header(headers: &mut Vec<(String, String)>, name: &str, value: &str) {
    if name.is_empty() || value.is_empty() || name.contains(['\r', '\n', ':']) || value.contains(['\r', '\n']) {
        return;
    }
    if let Some(existing) = headers
        .iter_mut()
        .find(|(known, _)| known.eq_ignore_ascii_case(name))
    {
        existing.1 = value.to_string();
    } else {
        headers.push((name.to_string(), value.to_string()));
    }
}

fn parse_yacine_channel_stream(value: &Value, default_ua: &str) -> Option<YacineChannelStream> {
    let items = value.get("data")?.as_array()?;
    for item in items {
        let url = item.get("url").and_then(Value::as_str)?.trim();
        if !url.starts_with("http://") && !url.starts_with("https://") {
            continue;
        }
        let url_type = item
            .get("url_type")
            .and_then(|value| {
                value
                    .as_u64()
                    .or_else(|| value.as_str().and_then(|text| text.parse().ok()))
            })
            .unwrap_or(1);
        if !matches!(url_type, 1 | 3) {
            continue;
        }
        if item
            .get("drm")
            .is_some_and(|drm| !drm.is_null() && drm.as_bool() != Some(false))
        {
            continue;
        }
        let mut headers = Vec::new();
        if let Some(map) = item.get("headers").and_then(Value::as_object) {
            for (name, value) in map {
                if let Some(value) = value.as_str() {
                    put_header(&mut headers, name, value);
                }
            }
        }
        let has = |headers: &[(String, String)], wanted: &str| {
            headers
                .iter()
                .any(|(name, _)| name.eq_ignore_ascii_case(wanted))
        };
        if !has(&headers, "Referer") {
            if let Some(referer) = item.get("referer").and_then(Value::as_str) {
                put_header(&mut headers, "Referer", referer.trim());
            }
        }
        if !has(&headers, "User-Agent") {
            if let Some(agent) = item.get("user_agent").and_then(Value::as_str) {
                put_header(&mut headers, "User-Agent", agent.trim());
            } else {
                put_header(&mut headers, "User-Agent", default_ua);
            }
        }
        let path = url.split('?').next().unwrap_or(url).to_ascii_lowercase();
        return Some(YacineChannelStream {
            url: url.to_string(),
            headers,
            dash: path.ends_with(".mpd"),
        });
    }
    None
}

pub(crate) async fn yacine_channel_stream(
    http: &Arc<dyn HttpClient>,
    channel_id: &str,
) -> Result<YacineChannelStream> {
    if channel_id.is_empty() || !channel_id.bytes().all(|byte| byte.is_ascii_digit()) {
        bail!("identifiant de chaîne YacineTV invalide");
    }
    let mut last = None;
    for host in playback_hosts(http).await {
        let path = format!("/api/channel/{channel_id}");
        // The provider rotates both the API host and the media edge. A
        // descriptor can answer while its edge refuses, so ask again for a
        // fresh descriptor before giving up on this host.
        for _ in 0..4 {
            match request_yacine_on(&host, &path, false).await {
                Ok(value) => {
                    let Some(stream) = parse_yacine_channel_stream(&value, UA) else {
                        last = Some(anyhow!("flux YacineTV illisible"));
                        continue;
                    };
                    let pairs: Vec<(&str, &str)> = stream
                        .headers
                        .iter()
                        .map(|(name, value)| (name.as_str(), value.as_str()))
                        .collect();
                    match tokio::time::timeout(
                        Duration::from_secs(6),
                        http.get_with_headers(&stream.url, &pairs),
                    )
                    .await
                    {
                        Ok(Ok(answer))
                            if answer.status == 200
                                && (answer.body.contains("#EXTM3U")
                                    || answer.body.contains("<MPD")) =>
                        {
                            remember_host(&host);
                            return Ok(stream);
                        }
                        Ok(Ok(answer)) => {
                            last = Some(anyhow!(
                                "flux YacineTV refusé (HTTP {})",
                                answer.status
                            ));
                        }
                        Ok(Err(error)) => last = Some(anyhow!("flux YacineTV: {error}")),
                        Err(_) => last = Some(anyhow!("flux YacineTV: délai dépassé")),
                    }
                }
                Err(error) => {
                    last = Some(error);
                    break;
                }
            }
        }
    }
    Err(last.unwrap_or_else(|| anyhow!("flux YacineTV indisponible")))
}

/// Whether a transport stream piece carries at least one video PES packet.
/// The provider sometimes announces video renditions in the master playlist
/// while the media edge only serves audio and timed metadata: the qualities
/// look fine, then the player never gets a picture.
fn ts_has_video_pes(data: &[u8]) -> bool {
    let mut offset = 0;
    while offset + 188 <= data.len() {
        let packet = &data[offset..offset + 188];
        if packet[0] != 0x47 {
            return false;
        }
        if packet[1] & 0x40 != 0 {
            let control = (packet[3] >> 4) & 3;
            let mut start = 4;
            if control == 2 || control == 3 {
                let adaptation = packet.get(4).copied().unwrap_or(0) as usize;
                start += 1 + adaptation;
            }
            if let Some(payload) = packet.get(start..) {
                if payload.len() >= 4
                    && payload[0] == 0
                    && payload[1] == 0
                    && payload[2] == 1
                    && (0xE0..=0xEF).contains(&payload[3])
                {
                    return true;
                }
            }
        }
        offset += 188;
    }
    false
}

fn segment_has_video(data: &[u8]) -> bool {
    if data.len() >= 188 && data[0] == 0x47 {
        return ts_has_video_pes(data);
    }
    picture_size(data).is_some()
}

async fn yacine_segment_has_video(url: &str, headers: &[(String, String)]) -> bool {
    let Ok(http) = WreqHttpClient::application_ipv4(UA) else {
        return false;
    };
    let pairs: Vec<(&str, &str)> = headers
        .iter()
        .map(|(name, value)| (name.as_str(), value.as_str()))
        .collect();
    let Ok(Ok(mut response)) =
        tokio::time::timeout(Duration::from_secs(6), http.open(url, &pairs)).await
    else {
        return false;
    };
    if !matches!(response.status, 200 | 206) {
        return false;
    }
    let mut data = Vec::new();
    while data.len() < 128 * 1024 {
        match tokio::time::timeout(Duration::from_secs(4), response.chunk()).await {
            Ok(Ok(Some(piece))) => {
                data.extend(piece);
                if segment_has_video(&data) {
                    return true;
                }
            }
            _ => break,
        }
    }
    segment_has_video(&data)
}

async fn yacine_media_has_video(
    base: &str,
    body: &str,
    headers: &[(String, String)],
) -> bool {
    let Ok(base) = url::Url::parse(base) else {
        return false;
    };
    let segments: Vec<String> = body
        .lines()
        .map(str::trim)
        .filter(|line| !line.is_empty() && !line.starts_with('#'))
        .filter_map(|line| base.join(line).ok().map(|url| url.to_string()))
        .collect();
    for segment in segments.iter().rev().take(2) {
        if yacine_segment_has_video(segment, headers).await {
            return true;
        }
    }
    false
}

pub(crate) async fn yacine_stream_has_video(
    http: &Arc<dyn HttpClient>,
    stream: &YacineChannelStream,
) -> bool {
    if stream.dash {
        return true;
    }
    let pairs: Vec<(&str, &str)> = stream
        .headers
        .iter()
        .map(|(name, value)| (name.as_str(), value.as_str()))
        .collect();
    let Ok(Ok(master)) =
        tokio::time::timeout(Duration::from_secs(6), http.get_with_headers(&stream.url, &pairs))
            .await
    else {
        return false;
    };
    if master.status != 200 || !master.body.contains("#EXTM3U") {
        return false;
    }
    let Ok(base) = url::Url::parse(&stream.url) else {
        return false;
    };
    let mut variants = Vec::new();
    let mut expect_variant = false;
    for line in master.body.lines().map(str::trim) {
        if line.starts_with("#EXT-X-STREAM-INF") {
            expect_variant = true;
        } else if expect_variant && !line.is_empty() && !line.starts_with('#') {
            if let Ok(variant) = base.join(line) {
                variants.push(variant.to_string());
            }
            expect_variant = false;
        }
    }
    if variants.is_empty() {
        return yacine_media_has_video(&stream.url, &master.body, &stream.headers).await;
    }
    for variant in variants.into_iter().take(2) {
        let Ok(Ok(media)) = tokio::time::timeout(
            Duration::from_secs(6),
            http.get_with_headers(&variant, &pairs),
        )
        .await
        else {
            continue;
        };
        if media.status != 200 || !media.body.contains("#EXTM3U") {
            continue;
        }
        if yacine_media_has_video(&variant, &media.body, &stream.headers).await {
            return true;
        }
    }
    false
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
                    if !all.iter().any(|known| address(&known.url) == address(&stream.url)) {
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
    Ok(named_apart(true_qualities(all).await))
}

fn named_apart(mut all: Vec<LiveStream>) -> Vec<LiveStream> {
    let names: Vec<String> = all.iter().map(|stream| stream.name.clone()).collect();
    for (index, stream) in all.iter_mut().enumerate() {
        let same = names[..index].iter().filter(|name| **name == stream.name).count();
        if same > 0 {
            stream.name = format!("{} ({})", stream.name, same + 1);
        }
    }
    all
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
    #[allow(dead_code)]
    pub fn is_live(&self) -> bool {
        let now = unix_now() as i64;
        self.start <= now && now < self.end.max(self.start + 60)
    }

    #[allow(dead_code)]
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

/// The matches announced. Asked once for everyone who wants them at the same
/// time: the others wait for that answer.
pub(crate) async fn events(http: &Arc<dyn HttpClient>) -> Result<Vec<LiveEvent>> {
    static LAST: tokio::sync::Mutex<Option<(Instant, Vec<LiveEvent>)>> =
        tokio::sync::Mutex::const_new(None);
    let mut last = LAST.lock().await;
    if let Some((asked, events)) = last.as_ref() {
        if asked.elapsed() < EVENTS_LIFETIME {
            return Ok(events.clone());
        }
    }
    let events = fetch_events(http).await?;
    if !events.is_empty() {
        *last = Some((Instant::now(), events.clone()));
    }
    Ok(events)
}

async fn fetch_events(http: &Arc<dyn HttpClient>) -> Result<Vec<LiveEvent>> {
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

/// Asks each known host until one gives an answer that `read` accepts.
async fn ask<T>(
    http: &Arc<dyn HttpClient>,
    path: &str,
    nothing: &str,
    read: impl Fn(&Value) -> Option<T>,
) -> Result<T> {
    let mut errors = Vec::new();
    let mut tried = Vec::new();
    while let Some(host) = next_host(http, &mut tried).await {
        match request_json(&host, path).await {
            Ok(value) => {
                if let Some(found) = read(&value) {
                    remember_host(&host);
                    return Ok(found);
                }
                errors.push(format!("{host}: {nothing}"));
            }
            Err(error) => errors.push(format!("{host}: {error}")),
        }
    }
    bail!("flux live indisponibles: {}", errors.join("; "))
}

pub(crate) async fn streams(http: &Arc<dyn HttpClient>, event_id: &str) -> Result<Vec<LiveStream>> {
    ask(http, &format!("/api/event/{event_id}"), "no playable stream", playable).await
}

/// The streams of an answer that can be played, `None` without any.
fn playable(value: &Value) -> Option<Vec<LiveStream>> {
    Some(parse_streams(value)).filter(|streams| !streams.is_empty())
}

fn parse_streams(value: &Value) -> Vec<LiveStream> {
    let items = value.get("data").and_then(|v| v.as_array()).cloned().unwrap_or_default();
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
    streams
}

/// The rest of the address is a pass that changes at every request.
fn address(url: &str) -> String {
    url.split('?').next().unwrap_or_default().to_string()
}

/// Name each stream after the picture it really sends, whatever the service
/// says, best first, and leave out those that do not answer. A stream that
/// holds several qualities is given once for each.
async fn true_qualities(announced: Vec<LiveStream>) -> Vec<LiveStream> {
    let measured = futures::future::join_all(announced.iter().map(measured_heights)).await;
    // None answers: a connection that hesitates, not a match without stream.
    if measured.iter().all(|heights| heights.is_err()) {
        return announced;
    }
    let mut all: Vec<(u32, LiveStream)> = Vec::new();
    for (stream, heights) in announced.into_iter().zip(measured) {
        let Ok(heights) = heights else { continue };
        if heights.is_empty() {
            all.push((0, stream));
            continue;
        }
        for height in heights {
            let name = format!("{height}p");
            all.push((height, LiveStream { name, ..stream.clone() }));
        }
    }
    all.sort_by_key(|(height, _)| std::cmp::Reverse(*height));
    all.into_iter().map(|(_, stream)| stream).collect()
}

/// Heights of the pictures a live stream sends now, best first. An error when
/// it does not answer.
pub(crate) async fn heights_of(url: &str, headers: &[(String, String)]) -> Result<Vec<u32>> {
    let stream = LiveStream {
        name: String::new(),
        url: url.to_string(),
        headers: headers.to_vec(),
    };
    measured_heights(&stream).await
}

/// How long a measure is trusted: links are asked again during a match.
const MEASURE_LIFETIME: Duration = Duration::from_secs(3 * 60);
const MEASURE_TIMEOUT: Duration = Duration::from_secs(10);

/// Query parameters can name the channel itself, not just the session token:
/// stripping them made an FHD feed reuse the 480p measure of another feed on
/// the same path. Keep the whole address for that cache.
fn measured_key(url: &str) -> String {
    url.to_string()
}

/// Heights of the pictures sent now; none when the stream answers but cannot be
/// read, an error when it does not answer.
async fn measured_heights(stream: &LiveStream) -> Result<Vec<u32>> {
    static KNOWN: Mutex<Vec<(String, Instant, Vec<u32>)>> = Mutex::new(Vec::new());
    let place = measured_key(&stream.url);
    if let Ok(mut known) = KNOWN.lock() {
        known.retain(|(_, at, _)| at.elapsed() < MEASURE_LIFETIME);
        if let Some((_, _, heights)) = known.iter().find(|(url, _, _)| *url == place) {
            return Ok(heights.clone());
        }
    }
    let heights = tokio::time::timeout(MEASURE_TIMEOUT, measure(stream))
        .await
        .map_err(|_| anyhow!("timeout"))??;
    if let Some(mut known) = KNOWN.lock().ok().filter(|_| !heights.is_empty()) {
        known.push((place, Instant::now(), heights.clone()));
    }
    Ok(heights)
}

async fn measure(stream: &LiveStream) -> Result<Vec<u32>> {
    let headers = crate::live_proxy::upstream_headers(&stream.headers);
    measure_url(&stream.url, &headers, 0).await
}

/// Read a playlist and, when it is a master, measure its variants if they do
/// not announce their resolution. Redirects matter for relative links: every
/// URL is resolved against the address that finally answered, not the short
/// link that was given.
async fn measure_url(url: &str, headers: &[(String, String)], depth: u8) -> Result<Vec<u32>> {
    let http = WreqHttpClient::new()?;
    let pairs = crate::live_proxy::header_pairs(headers);
    let answer = http.get_with_headers(url, &pairs).await?;
    if answer.status != 200 {
        bail!("HTTP {}", answer.status);
    }
    let playlist = answer.body;
    if !playlist.contains("#EXTM3U") {
        bail!("no playlist");
    }
    let base = if answer.final_url.trim().is_empty() {
        url.to_string()
    } else {
        answer.final_url.trim().to_string()
    };
    if playlist.contains("#EXT-X-STREAM-INF") {
        let listed = listed_heights(&playlist);
        if !listed.is_empty() || depth >= 2 {
            return Ok(listed);
        }
        let variants = variant_urls(&playlist, &base);
        let mut measured = Vec::new();
        if !variants.is_empty() {
            let results = futures::future::join_all(variants.iter().take(12).cloned().map(
                |variant| {
                    let headers = headers.to_vec();
                    async move { measure_url(&variant, &headers, depth + 1).await }
                },
            ))
            .await;
            for result in results {
                if let Ok(heights) = result {
                    measured.extend(heights);
                }
            }
        }
        if measured.is_empty() {
            measured = height_hints(&variants);
        }
        measured.sort_by_key(|height| std::cmp::Reverse(*height));
        measured.dedup();
        return Ok(measured);
    }
    match measure_media(&playlist, &base, headers).await {
        Ok(heights) if !heights.is_empty() => Ok(heights),
        result => {
            let hints = height_hints(&[base]);
            if !hints.is_empty() {
                return Ok(hints);
            }
            result
        }
    }
}

async fn measure_media(
    playlist: &str,
    base: &str,
    headers: &[(String, String)],
) -> Result<Vec<u32>> {
    let http = WreqHttpClient::new()?;
    let pairs = crate::live_proxy::header_pairs(headers);
    // fMP4 streams put the picture size in the initialisation section.
    for line in playlist
        .lines()
        .map(str::trim)
        .filter(|line| line.starts_with("#EXT-X-MAP"))
    {
        let Some(uri) = hls_attribute(line, "URI") else {
            continue;
        };
        if let Ok(map_url) = url::Url::parse(base).and_then(|root| root.join(&uri)) {
            if let Ok(size) = fetch_piece_size(&http, map_url.as_str(), &pairs).await {
                return Ok(vec![standard_height(size.0, size.1)]);
            }
        }
    }
    let Some(piece) = playlist
        .lines()
        .map(str::trim)
        .rfind(|line| !line.is_empty() && !line.starts_with('#'))
    else {
        bail!("empty playlist");
    };
    let piece = url::Url::parse(base)?.join(piece)?;
    let start = fetch_piece(&http, piece.as_str(), &pairs).await?;
    if start.is_empty() {
        bail!("empty piece");
    }
    Ok(picture_size(&start)
        .map(|(width, height)| vec![standard_height(width, height)])
        .unwrap_or_default())
}

async fn fetch_piece(
    http: &WreqHttpClient,
    url: &str,
    pairs: &[(&str, &str)],
) -> Result<Vec<u8>> {
    let mut answer = http.open(url, pairs).await?;
    if !(200..300).contains(&answer.status) {
        bail!("HTTP {}", answer.status);
    }
    // The size of the picture is told at the very beginning.
    let mut start = Vec::new();
    while start.len() < 256 * 1024 {
        let Some(chunk) = answer.chunk().await? else { break };
        start.extend(chunk);
        if picture_size(&start).is_some() {
            break;
        }
    }
    Ok(start)
}

async fn fetch_piece_size(
    http: &WreqHttpClient,
    url: &str,
    pairs: &[(&str, &str)],
) -> Result<(u32, u32)> {
    let start = fetch_piece(http, url, pairs).await?;
    if start.is_empty() {
        bail!("empty piece");
    }
    picture_size(&start).ok_or_else(|| anyhow!("picture size not found"))
}

fn hls_attribute(line: &str, name: &str) -> Option<String> {
    let lower = line.to_ascii_lowercase();
    let needle = format!("{}=", name.to_ascii_lowercase());
    let bytes = lower.as_bytes();
    let mut from = 0;
    while let Some(offset) = lower[from..].find(&needle) {
        let start = from + offset;
        let before_ok = start == 0
            || !(bytes[start - 1].is_ascii_alphanumeric() || bytes[start - 1] == b'-');
        if !before_ok {
            from = start + needle.len();
            continue;
        }
        let rest = &line[start + needle.len()..];
        let value = if let Some(quoted) = rest.strip_prefix('"') {
            quoted.split('"').next().unwrap_or_default()
        } else {
            rest.split(',').next().unwrap_or_default().trim()
        };
        return Some(value.to_string());
    }
    None
}

fn variant_urls(playlist: &str, base: &str) -> Vec<String> {
    let root = url::Url::parse(base).ok();
    let mut found = Vec::new();
    let mut wants_uri = false;
    for line in playlist.lines().map(str::trim) {
        if line.starts_with("#EXT-X-STREAM-INF") {
            wants_uri = true;
            continue;
        }
        if !wants_uri || line.is_empty() || line.starts_with('#') {
            continue;
        }
        wants_uri = false;
        let resolved = if line.starts_with("http://") || line.starts_with("https://") {
            Some(line.to_string())
        } else {
            root.as_ref().and_then(|root| root.join(line).ok()).map(|url| url.to_string())
        };
        if let Some(url) = resolved {
            if !found.contains(&url) {
                found.push(url);
            }
        }
    }
    found
}

/// Last resort for playlists whose variants carry the height in their name
/// instead of the standard RESOLUTION attribute, e.g. Pluto's `h(720)`.
fn height_hints(urls: &[String]) -> Vec<u32> {
    static HINT: OnceLock<Regex> = OnceLock::new();
    let hint = HINT.get_or_init(|| {
        Regex::new(r"(?i)(?:^|[^a-z0-9])h\((\d{3,4})\)|(\d{3,4})p(?:[^a-z0-9]|$)").expect("static regex")
    });
    let mut heights: Vec<u32> = urls
        .iter()
        .flat_map(|url| hint.captures_iter(url))
        .filter_map(|found| {
            let digits = found.get(1).or_else(|| found.get(2))?;
            let height: u32 = digits.as_str().parse().ok()?;
            (144..=2160).contains(&height).then(|| standard_height(height * 16 / 9, height))
        })
        .collect();
    heights.sort_by_key(|height| std::cmp::Reverse(*height));
    heights.dedup();
    heights
}

/// Heights of the qualities a playlist offers, best first.
fn listed_heights(playlist: &str) -> Vec<u32> {
    let mut heights: Vec<u32> = playlist
        .lines()
        .filter(|line| line.starts_with("#EXT-X-STREAM-INF"))
        .filter_map(|line| {
            let size = hls_attribute(line, "RESOLUTION")?;
            let (width, height) = size.trim().split_once('x')?;
            Some(standard_height(width.parse().ok()?, height.parse().ok()?))
        })
        .collect();
    heights.sort_by_key(|height| std::cmp::Reverse(*height));
    heights.dedup();
    heights
}

/// A wide film in 1920x800 is what everybody calls 1080p.
pub(crate) fn standard_height(width: u32, height: u32) -> u32 {
    let wanted = height.max(width * 9 / 16);
    [2160, 1440, 1080, 720, 576, 480, 360, 240, 144]
        .into_iter()
        .find(|step| wanted + step / 20 >= *step)
        .unwrap_or(wanted)
}

/// Width and height at the start of a piece: MPEG-TS H.264 or fMP4 `tkhd`.
fn picture_size(piece: &[u8]) -> Option<(u32, u32)> {
    mp4_picture_size(piece).or_else(|| ts_picture_size(piece))
}

/// Width and height of the video track in an MP4 initialisation section.
fn mp4_picture_size(piece: &[u8]) -> Option<(u32, u32)> {
    let mut from = 0;
    while let Some(offset) = piece[from..].windows(4).position(|bytes| bytes == b"tkhd") {
        let at = from + offset;
        if at >= 4 {
            let size = u32::from_be_bytes(piece[at - 4..at].try_into().ok()?) as usize;
            if size >= 24 && at - 4 + size <= piece.len() {
                // The last two 16.16 fixed-point fields of tkhd are the size.
                let payload = &piece[at + 4..at - 4 + size];
                if payload.len() >= 8 {
                    let width = u32::from_be_bytes(
                        payload[payload.len() - 8..payload.len() - 4].try_into().ok()?,
                    ) >> 16;
                    let height = u32::from_be_bytes(
                        payload[payload.len() - 4..].try_into().ok()?,
                    ) >> 16;
                    if (16..=8192).contains(&width) && (16..=8192).contains(&height) {
                        return Some((width, height));
                    }
                }
            }
        }
        from = at + 4;
    }
    None
}

/// Width and height of the H.264 video at the start of an MPEG-TS piece.
fn ts_picture_size(piece: &[u8]) -> Option<(u32, u32)> {
    // Each track is cut in packets: they are joined before being read.
    let mut tracks: std::collections::BTreeMap<u16, Vec<u8>> = Default::default();
    for packet in piece.chunks_exact(188) {
        if packet[0] != 0x47 {
            return None;
        }
        let track = u16::from_be_bytes([packet[1] & 0x1f, packet[2]]);
        let skipped = match packet[3] >> 4 & 3 {
            1 => 4,
            3 => 5 + packet[4] as usize,
            _ => continue,
        };
        if let Some(payload) = packet.get(skipped..) {
            tracks.entry(track).or_default().extend(payload);
        }
    }
    tracks.values().find_map(|track| {
        let at = track
            .windows(4)
            .position(|bytes| bytes[..3] == [0, 0, 1] && bytes[3] & 0x9f == 7)?;
        // Its end may not have arrived yet.
        let unit = track.get(at + 4..)?;
        let end = unit.windows(3).position(|bytes| bytes[..2] == [0, 0] && bytes[2] <= 1)?;
        sequence_size(&unit[..end])
    })
}

/// Reads a sequence parameter set (ITU-T H.264, 7.3.2.1.1).
fn sequence_size(unit: &[u8]) -> Option<(u32, u32)> {
    struct Bits<'a>(&'a [u8], usize);
    impl Bits<'_> {
        fn bit(&mut self) -> Option<u32> {
            let byte = *self.0.get(self.1 / 8)?;
            let bit = byte >> (7 - self.1 % 8) & 1;
            self.1 += 1;
            Some(bit as u32)
        }
        fn bits(&mut self, count: u32) -> Option<u32> {
            (0..count).try_fold(0, |value, _| Some(value << 1 | self.bit()?))
        }
        fn number(&mut self) -> Option<u32> {
            let mut zeros = 0;
            while self.bit()? == 0 {
                zeros += 1;
                if zeros > 24 {
                    return None;
                }
            }
            Some((1 << zeros) - 1 + self.bits(zeros)?)
        }
        fn signed(&mut self) -> Option<i32> {
            let value = self.number()? as i32;
            Some(if value % 2 == 0 { -value / 2 } else { value / 2 + 1 })
        }
    }
    // A 3 is slipped in after two zeros: it is not part of the data.
    let mut data = Vec::with_capacity(unit.len());
    for (index, byte) in unit.iter().enumerate() {
        if *byte != 3 || index < 2 || unit[index - 2..index] != [0, 0] {
            data.push(*byte);
        }
    }
    let bits = &mut Bits(&data, 0);
    let profile = bits.bits(8)?;
    bits.bits(16)?;
    bits.number()?;
    let mut chroma = 1;
    if [100, 110, 122, 244, 44, 83, 86, 118, 128].contains(&profile) {
        chroma = bits.number()?;
        if chroma == 3 {
            bits.bit()?;
        }
        bits.number()?;
        bits.number()?;
        bits.bit()?;
        if bits.bit()? == 1 {
            for list in 0..if chroma == 3 { 12 } else { 8 } {
                if bits.bit()? == 0 {
                    continue;
                }
                let (mut last, mut next) = (8, 8);
                for _ in 0..if list < 6 { 16 } else { 64 } {
                    if next != 0 {
                        next = (last + bits.signed()? + 256) % 256;
                    }
                    last = if next == 0 { last } else { next };
                }
            }
        }
    }
    bits.number()?;
    match bits.number()? {
        0 => {
            bits.number()?;
        }
        1 => {
            bits.bit()?;
            bits.signed()?;
            bits.signed()?;
            for _ in 0..bits.number()?.min(255) {
                bits.signed()?;
            }
        }
        _ => {}
    }
    bits.number()?;
    bits.bit()?;
    let width = (bits.number()? + 1) * 16;
    let rows = bits.number()? + 1;
    let fields = 2 - bits.bit()?;
    let height = rows * 16 * fields;
    if fields == 2 {
        bits.bit()?;
    }
    bits.bit()?;
    if bits.bit()? == 0 {
        return Some((width, height));
    }
    let (left, right) = (bits.number()?, bits.number()?);
    let (top, bottom) = (bits.number()?, bits.number()?);
    let across = if chroma == 1 || chroma == 2 { 2 } else { 1 };
    let down = if chroma == 1 { 2 } else { 1 } * fields;
    Some((
        width.checked_sub(across * (left + right))?,
        height.checked_sub(down * (top + bottom))?,
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn qualities_of_a_playlist_are_listed_once() {
        let playlist = "#EXTM3U\n\
            #EXT-X-STREAM-INF:BANDWIDTH=1,RESOLUTION=640x360,CODECS=\"a,b\"\nc\n\
            #EXT-X-STREAM-INF:RESOLUTION=1920x800,BANDWIDTH=3\na\n\
            #EXT-X-STREAM-INF:BANDWIDTH=2,RESOLUTION=1920x1080\nb\n";
        assert_eq!(listed_heights(playlist), [1080, 360]);
        assert!(listed_heights("#EXTM3U\n#EXT-X-STREAM-INF:BANDWIDTH=1\na").is_empty());
        assert_eq!(standard_height(426, 240), 240);
    }

    #[test]
    fn variants_without_resolution_are_resolved_and_measured() {
        let master = "#EXTM3U\n\
            #EXT-X-STREAM-INF:BANDWIDTH=1,CODECS=\"avc1,mp4a\"\n\
            h(576)/playlist.m3u8?x=1\n\
            #EXT-X-STREAM-INF:BANDWIDTH=2\n\
            h(720)/playlist.m3u8?x=2\n";
        assert!(listed_heights(master).is_empty());
        assert_eq!(
            variant_urls(master, "https://cdn.example/live/channel/master.m3u8"),
            [
                "https://cdn.example/live/channel/h(576)/playlist.m3u8?x=1",
                "https://cdn.example/live/channel/h(720)/playlist.m3u8?x=2",
            ]
        );
        assert_eq!(
            height_hints(&variant_urls(
                master,
                "https://cdn.example/live/channel/master.m3u8"
            )),
            [720, 576]
        );
        let with_resolution =
            "#EXT-X-STREAM-INF:RESOLUTION=\"1280x720\"\nhttps://cdn.example/720.m3u8\n";
        assert_eq!(listed_heights(with_resolution), [720]);
    }

    #[test]
    fn reads_sizes_in_mp4_and_ts_pieces() {
        // A minimal MP4 `tkhd` box with 1920x1080 fixed-point dimensions.
        let mut boxed = vec![0u8; 4];
        boxed.extend(b"tkhd");
        boxed.extend([0u8; 76]);
        boxed.extend((1920u32 << 16).to_be_bytes());
        boxed.extend((1080u32 << 16).to_be_bytes());
        let size = boxed.len() as u32;
        boxed[..4].copy_from_slice(&size.to_be_bytes());
        assert_eq!(mp4_picture_size(&boxed), Some((1920, 1080)));
        assert_eq!(picture_size(&boxed), Some((1920, 1080)));
        let mut ftyp = b"\0\0\0\x18ftypisom\0\0\x02\0isomiso2".to_vec();
        ftyp.extend(&boxed);
        assert_eq!(mp4_picture_size(&ftyp), Some((1920, 1080)));
    }

    #[test]
    fn reads_map_and_unquoted_hls_attributes() {
        let line = "#EXT-X-MAP:URI=\"init.mp4\",BYTERANGE=\"720@0\"";
        assert_eq!(hls_attribute(line, "URI").as_deref(), Some("init.mp4"));
        assert_eq!(hls_attribute(line, "BYTERANGE").as_deref(), Some("720@0"));
        assert_eq!(
            hls_attribute("#EXT-X-STREAM-INF:BANDWIDTH=1,RESOLUTION=640x360", "RESOLUTION")
                .as_deref(),
            Some("640x360")
        );
        assert_eq!(hls_attribute("#EXT-X-MAP:URI=init.mp4", "URI").as_deref(), Some("init.mp4"));
    }

    #[test]
    fn the_size_is_read_in_the_video_itself() {
        for (unit, size) in [
            ("64001facd9405005bb016c800000030080000019078c18cb", (1280, 720)),
            ("64001facd940a02ff97016c80000030008000003019078c18cb0", (640, 360)),
            ("64001facd941b1fe4f016c800000030080000019078c18cb", (426, 240)),
        ] {
            let unit: Vec<u8> = (0..unit.len() / 2)
                .map(|at| u8::from_str_radix(&unit[at * 2..at * 2 + 2], 16).unwrap())
                .collect();
            assert_eq!(sequence_size(&unit), Some(size));
            // Cut across two packets, as it may come.
            let mut track = vec![0xff; 170];
            track.extend([0, 0, 0, 1, 0x67]);
            track.extend(&unit);
            track.extend([0, 0, 0, 1, 0x68]);
            track.resize(2 * 184, 0xff);
            let mut piece = Vec::new();
            for payload in track.chunks(184) {
                piece.extend([0x47, 0x01, 0x00, 0x10]);
                piece.extend(payload);
            }
            assert_eq!(picture_size(&piece), Some(size));
            assert_eq!(picture_size(&piece[..188]), None);
        }
    }

    use freeflix_http::{HttpError, HttpResponse};

    struct RecordingHttp {
        headers: Mutex<Vec<(String, String)>>,
    }

    #[async_trait::async_trait]
    impl HttpClient for RecordingHttp {
        async fn get(&self, _: &str) -> Result<HttpResponse, HttpError> {
            Err(HttpError::Request("unused".into()))
        }

        async fn get_with_headers(
            &self,
            _: &str,
            _: &[(&str, &str)],
        ) -> Result<HttpResponse, HttpError> {
            Err(HttpError::Request("unused".into()))
        }

        async fn post_json(
            &self,
            url: &str,
            headers: &[(&str, &str)],
            _: &str,
        ) -> Result<HttpResponse, HttpError> {
            *self.headers.lock().unwrap() = headers
                .iter()
                .map(|(name, value)| (name.to_string(), value.to_string()))
                .collect();
            Ok(HttpResponse {
                status: 200,
                final_url: url.into(),
                body: r#"{"entries":{"defaults":"def555.ycnapi.com"}}"#.into(),
            })
        }
    }

    #[tokio::test]
    async fn a_silent_encrypted_address_does_not_hold_the_plain_one() {
        use std::io::{Read, Write};
        let listener = std::net::TcpListener::bind(("127.0.0.1", 0)).unwrap();
        let host = listener.local_addr().unwrap().to_string();
        std::thread::spawn(move || {
            for mut stream in listener.incoming().flatten() {
                std::thread::spawn(move || {
                    let mut buffer = [0u8; 4096];
                    let read = stream.read(&mut buffer).unwrap_or(0);
                    if !buffer[..read].starts_with(b"GET") {
                        // The encrypted greeting never gets an answer.
                        std::thread::sleep(Duration::from_secs(12));
                        return;
                    }
                    let key = [KEY, b"1700000000"].concat();
                    let hidden: Vec<u8> = br#"{"data":[1]}"#
                        .iter()
                        .enumerate()
                        .map(|(index, byte)| byte ^ key[index % key.len()])
                        .collect();
                    let body = base64::engine::general_purpose::STANDARD.encode(hidden);
                    let _ = write!(
                        stream,
                        "HTTP/1.1 200 OK\r\nt: 1700000000\r\nContent-Length: {}\r\n\r\n{body}",
                        body.len()
                    );
                });
            }
        });
        let started = Instant::now();
        let value = request_json(&host, "/api/events").await.unwrap();
        assert_eq!(value["data"][0], 1);
        assert!(started.elapsed() < Duration::from_secs(5));
    }

    #[tokio::test]
    async fn remote_config_sends_android_headers() {
        let client = Arc::new(RecordingHttp {
            headers: Mutex::new(Vec::new()),
        });
        let http: Arc<dyn HttpClient> = client.clone();
        assert_eq!(
            remote_config_host(&http).await.as_deref(),
            Some("def555.ycnapi.com")
        );
        let headers = client.headers.lock().unwrap();
        assert!(headers.contains(&("X-Android-Package".into(), "com.ytv.pronew".into())));
        assert!(headers.contains(&(
            "X-Android-Cert".into(),
            "5088D66753061B1B1D7698E91EDADB4DE2C378D7".into()
        )));
    }

    #[test]
    fn streams_are_tried_in_the_right_order() {
        let mut names = ["Low", "SD", "HD", "4K", "Multi"];
        names.sort_by_key(|name| stream_rank(name));
        assert_eq!(names, ["Multi", "4K", "HD", "SD", "Low"]);
    }

    #[test]
    fn yacine_bein_names_match_with_or_without_sports_or_suffixes() {
        let keys = |name: &str| yacine_bein_keys(name);
        assert_eq!(keys("beIN SPORTS 2"), ["2"]);
        assert_eq!(keys("beIN XTRA 1"), ["XTRA 1"]);
        assert_eq!(keys("beIN SPORTS XTRA 1"), ["XTRA 1"]);
        assert_eq!(keys("beIN SPORTS NEWS"), ["NEWS"]);
        assert_eq!(keys("beIN English 2"), ["ENGLISH 2"]);
        assert_eq!(keys("beIN SPORTS MAX 2"), ["MAX 2"]);
        assert_eq!(keys("beIN Movies 1"), ["MOVIES 1"]);
        assert_eq!(keys("beIN MOVIES 1 PREMIERE"), ["MOVIES 1 PREMIERE", "MOVIES 1"]);
        assert_eq!(keys("beIN SPORTS QATAR"), ["QATAR", ""]);
        assert_eq!(keys("beIN SPORTS"), [""]);
        assert_eq!(yacine_bein_category_rank("beIN SPORTS (1080P)"), Some(0));
        assert_eq!(yacine_bein_category_rank("beIN SPORTS (720P)"), Some(2));
        assert_eq!(yacine_bein_category_rank("beIN ENTERTAINMENT"), Some(1));
        assert_eq!(yacine_bein_category_rank("MBC CHANNELS"), None);
    }

    #[test]
    fn parses_a_playable_yacine_channel_with_its_headers() {
        let value = serde_json::json!({
            "data": [{
                "url": "https://media.example/bein2/index.m3u8",
                "url_type": 3,
                "drm": null,
                "headers": {"Referer": "https://ref.example/"},
                "user_agent": "PlaybackAgent/1"
            }]
        });
        let stream = parse_yacine_channel_stream(&value, UA).expect("playable stream");
        assert_eq!(stream.url, "https://media.example/bein2/index.m3u8");
        assert!(!stream.dash);
        assert!(stream
            .headers
            .contains(&("Referer".into(), "https://ref.example/".into())));
        assert!(stream
            .headers
            .contains(&("User-Agent".into(), "PlaybackAgent/1".into())));

        let protected = serde_json::json!({
            "data": [
                {"url": "https://media.example/drm.mpd", "url_type": 3, "drm": {"scheme": "cenc"}},
                {"url": "https://media.example/web", "url_type": 2}
            ]
        });
        assert!(parse_yacine_channel_stream(&protected, UA).is_none());
    }

    #[test]
    fn yacine_markers_only_accept_numeric_channel_ids() {
        assert_eq!(yacine_channel_id("yacine://channel/8580808011866035670"), Some("8580808011866035670"));
        assert_eq!(yacine_channel_id("yacine://channel/abc"), None);
        assert_eq!(yacine_channel_id("https://example.test/live.m3u8"), None);
    }

    #[test]
    fn crtv_markers_and_official_responses_are_parsed() {
        assert_eq!(crtv_channel_id("crtv://channel/50004"), Some("50004"));
        assert_eq!(crtv_channel_id("crtv://channel/abc"), None);
        assert_eq!(crtv_channel_id("https://example.test/live.m3u8"), None);
        let response = serde_json::json!({
            "direct_url": "https://edge.example/crtv/index.m3u8?signature=abc",
            "web_url": "https://edge.example/crtv/index.m3u8?signature=abc"
        });
        assert_eq!(
            parse_crtv_channel_stream(&response).as_deref(),
            Some("https://edge.example/crtv/index.m3u8?signature=abc")
        );
        assert!(parse_crtv_channel_stream(&serde_json::json!({"direct_url": ""})).is_none());
    }

    #[test]
    fn measured_cache_keeps_the_channel_query() {
        assert_ne!(
            measured_key("https://redperch.space/dramacardinalv2.php?id=one"),
            measured_key("https://redperch.space/dramacardinalv2.php?id=two"),
        );
    }

    #[test]
    fn audio_only_transport_stream_is_not_a_video_stream() {
        let packet = |stream_id: u8| {
            let mut packet = vec![0u8; 188];
            packet[0] = 0x47;
            packet[1] = 0x40;
            packet[2] = 0x01;
            packet[3] = 0x10;
            packet[4..8].copy_from_slice(&[0, 0, 1, stream_id]);
            packet
        };
        assert!(!segment_has_video(&packet(0xC0)));
        assert!(segment_has_video(&packet(0xE0)));
    }

    #[tokio::test]
    #[ignore = "live: YacineTV beIN catalog and playback"]
    async fn live_yacine_bein2_smoke() {
        let http: Arc<dyn HttpClient> = Arc::new(WreqHttpClient::new().expect("http"));
        let id = yacine_bein_channel_id(&http, "beIN SPORTS 2")
            .await
            .expect("beIN SPORTS 2 in YacineTV catalog");
        let stream = yacine_channel_stream(&http, &id).await.expect("beIN SPORTS 2 stream");
        assert!(stream.url.starts_with("http"));
        assert!(!stream.url.is_empty());
        assert!(stream
            .headers
            .iter()
            .any(|(name, _)| name.eq_ignore_ascii_case("User-Agent")));
        let heights = heights_of(&stream.url, &stream.headers).await.unwrap();
        eprintln!("beIN SPORTS 2 YacineTV picture: {heights:?}");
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
