//! YacineTV live-match catalogue (the same source the terminal Match screen uses).
//!
//! The API host rotates; Firebase Remote Config points at the live one. Payloads
//! are base64 + XOR encrypted with a key plus the server timestamp header.

use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use anyhow::{anyhow, bail, Context, Result};
use base64::Engine;
use futures::future::Either;
use freeflix_http::{HttpClient, WreqHttpClient};
use serde::{Deserialize, Serialize};
use serde_json::Value;

const KEY: &[u8] = b"c!xZj+N9&G@Ev@vw";
const UA: &str = "okhttp/4.12.0";
const RC_ANDROID_PACKAGE: &str = "com.ytv.pronew";
const RC_ANDROID_CERT: &str = "5088D66753061B1B1D7698E91EDADB4DE2C378D7";
const FALLBACK_HOSTS: &[&str] = &["def111.ycnapi.com", "def001.ycnapi.com", "def.yacinelive.com"];
const RC_URL: &str = "https://firebaseremoteconfig.googleapis.com/v1/projects/ycntv-7a08e/namespaces/firebase:fetch?key=AIzaSyDRKL14PPiXzk7qNUNLgV2IsjasxNpWLeU";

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
            &[
                ("User-Agent", UA),
                ("Content-Type", "application/json"),
                // Firebase API-key restrictions check the calling Android app.
                // The real YTV PRO client gets these headers from the Firebase SDK.
                ("X-Android-Package", RC_ANDROID_PACKAGE),
                ("X-Android-Cert", RC_ANDROID_CERT),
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
    let http = WreqHttpClient::new()?;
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

/// How long a measure is trusted: links are asked again during a match.
const MEASURE_LIFETIME: Duration = Duration::from_secs(10 * 60);
const MEASURE_TIMEOUT: Duration = Duration::from_secs(6);

/// Heights of the pictures sent now; none when the stream answers but cannot be
/// read, an error when it does not answer.
async fn measured_heights(stream: &LiveStream) -> Result<Vec<u32>> {
    static KNOWN: Mutex<Vec<(String, Instant, Vec<u32>)>> = Mutex::new(Vec::new());
    let place = address(&stream.url);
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
    let http = WreqHttpClient::new()?;
    let headers = crate::live_proxy::upstream_headers(&stream.headers);
    let headers = crate::live_proxy::header_pairs(&headers);
    let answer = http.open(&stream.url, &headers).await?;
    if answer.status != 200 {
        bail!("HTTP {}", answer.status);
    }
    let playlist = answer.text().await?;
    if !playlist.contains("#EXTM3U") {
        bail!("no playlist");
    }
    if playlist.contains("#EXT-X-STREAM-INF") {
        return Ok(listed_heights(&playlist));
    }
    let Some(piece) = playlist
        .lines()
        .map(str::trim)
        .rfind(|line| !line.is_empty() && !line.starts_with('#'))
    else {
        bail!("empty playlist");
    };
    let piece = url::Url::parse(&stream.url)?.join(piece)?;
    let mut answer = http.open(piece.as_str(), &headers).await?;
    if !(200..300).contains(&answer.status) {
        bail!("HTTP {}", answer.status);
    }
    // The size of the picture is told at the very beginning.
    let mut start = Vec::new();
    while start.len() < 256 * 1024 {
        let Some(chunk) = answer.chunk().await? else { break };
        start.extend(chunk);
        if let Some((width, height)) = picture_size(&start) {
            return Ok(vec![standard_height(width, height)]);
        }
    }
    if start.is_empty() {
        bail!("empty piece");
    }
    Ok(Vec::new())
}

/// Heights of the qualities a playlist offers, best first.
fn listed_heights(playlist: &str) -> Vec<u32> {
    let mut heights: Vec<u32> = playlist
        .lines()
        .filter(|line| line.starts_with("#EXT-X-STREAM-INF"))
        .filter_map(|line| {
            let size = line.split_once("RESOLUTION=")?.1.split(',').next()?;
            let (width, height) = size.trim().split_once('x')?;
            Some(standard_height(width.parse().ok()?, height.parse().ok()?))
        })
        .collect();
    heights.sort_by_key(|height| std::cmp::Reverse(*height));
    heights.dedup();
    heights
}

/// A wide film in 1920x800 is what everybody calls 1080p.
fn standard_height(width: u32, height: u32) -> u32 {
    let wanted = height.max(width * 9 / 16);
    [2160, 1440, 1080, 720, 576, 480, 360, 240, 144]
        .into_iter()
        .find(|step| wanted + step / 20 >= *step)
        .unwrap_or(wanted)
}

/// Width and height of the H.264 video at the start of an MPEG-TS piece.
fn picture_size(piece: &[u8]) -> Option<(u32, u32)> {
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
