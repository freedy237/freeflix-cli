//! Reezn Live TV catalogue and stream resolver.
//!
//! The service signs every request with HMAC-SHA256 over method, path,
//! timestamp and body. Channel fields arrive as base64 under a `cardinal@r`
//! prefix. Playback links come in three shapes: direct HLS/DASH, `Rget@`
//! resolver pages (JSON or an HTML player), and `rresolve@` links that point
//! at an external resolver.

use std::collections::{HashMap, HashSet};
use std::fs;
use std::path::PathBuf;
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use anyhow::{anyhow, bail, Context, Result};
use base64::Engine as _;
use freeflix_http::{HttpClient, WreqHttpClient};
use regex::Regex;
use serde_json::Value;
use sha2::{Digest, Sha256};

use crate::api::live_tv::{LiveTvCatalogue, LiveTvChannel, LiveTvSource};

const PRIMARY_BASE: &str = "https://api.boycardinalhair.store";
const FALLBACK_BASE: &str = "https://api2.rmedia.live";
const CHANNELS_PATH: &str = "/api/v3/app/live/get_channels_db.php";
const API_UA: &str = "okhttp/4.12.0";
const CACHE_FILE: &str = "live_tv_channels.json";
const SIGNATURE_KEY: &[u8] = b"fb674c0686ec14c0fc271e93663ac7cc1189036a4ef57ab6444b7957cf63dc72f1a36b12dec96da4907740916ba36926fede34cde3f2a0785eb2c70996b4276b";
const REQUEST_TIMEOUT: Duration = Duration::from_secs(28);
const RESOLVE_TIMEOUT: Duration = Duration::from_secs(12);
const SIGNED_TIMEOUT: Duration = Duration::from_secs(10);

static MEMORY: OnceLock<Mutex<Option<Arc<LiveTvCatalogue>>>> = OnceLock::new();

fn memory() -> &'static Mutex<Option<Arc<LiveTvCatalogue>>> {
    MEMORY.get_or_init(|| Mutex::new(None))
}

fn memory_get() -> Option<Arc<LiveTvCatalogue>> {
    memory().lock().ok().and_then(|cache| cache.clone())
}

fn memory_set(catalogue: Arc<LiveTvCatalogue>) {
    if let Ok(mut cache) = memory().lock() {
        *cache = Some(catalogue);
    }
}

fn unix_seconds() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs()
}

fn hex(bytes: &[u8]) -> String {
    let mut out = String::with_capacity(bytes.len() * 2);
    for byte in bytes {
        use std::fmt::Write as _;
        let _ = write!(out, "{byte:02x}");
    }
    out
}

/// HMAC-SHA256 with the ASCII key, implemented over sha2 to avoid another
/// dependency.
fn hmac_sha256(key: &[u8], message: &[u8]) -> [u8; 32] {
    const BLOCK: usize = 64;
    let mut normalized = [0u8; BLOCK];
    if key.len() > BLOCK {
        let digest = Sha256::digest(key);
        normalized[..32].copy_from_slice(&digest);
    } else {
        normalized[..key.len()].copy_from_slice(key);
    }
    let mut inner = Sha256::new();
    for byte in normalized {
        inner.update([byte ^ 0x36]);
    }
    inner.update(message);
    let inner_digest = inner.finalize();

    let mut outer = Sha256::new();
    for byte in normalized {
        outer.update([byte ^ 0x5c]);
    }
    outer.update(inner_digest);
    outer.finalize().into()
}

/// Signature of one API call: `HMAC(key, method + path + timestamp + body)`.
pub(crate) fn request_signature(method: &str, path: &str, timestamp: u64, body: &str) -> String {
    let message = format!("{method}{path}{timestamp}{body}");
    hex(&hmac_sha256(SIGNATURE_KEY, message.as_bytes()))
}

/// Decode a channel field. Empty fields are stored as plain empty strings,
/// present fields as base64 after `cardinal@r` (or `cardinal@`).
pub(crate) fn decode_field(raw: &str) -> String {
    let encoded = raw
        .strip_prefix("cardinal@r")
        .or_else(|| raw.strip_prefix("cardinal@"));
    let Some(encoded) = encoded else {
        return raw.to_string();
    };
    if encoded.is_empty() {
        return String::new();
    }
    base64::engine::general_purpose::STANDARD
        .decode(encoded)
        .ok()
        .and_then(|bytes| String::from_utf8(bytes).ok())
        .unwrap_or_else(|| raw.to_string())
}

/// Present a field to the viewer without revealing the upstream service.
pub(crate) fn visible_brand(text: &str) -> String {
    if text.is_empty() {
        return String::new();
    }
    static BRAND: OnceLock<Regex> = OnceLock::new();
    let pattern = BRAND
        .get_or_init(|| Regex::new(r"(?i)reezn|rezn|rzn").expect("brand regex"));
    pattern.replace_all(text, "FreeFlix").into_owned()
}

fn plain_source_url(raw: &str) -> &str {
    let raw = raw
        .trim()
        .strip_prefix("Rget@")
        .or_else(|| raw.trim().strip_prefix("rresolve@"))
        .unwrap_or(raw.trim());
    raw.split('|').next().unwrap_or(raw)
}

fn source_parts(raw: &str) -> Option<(String, String, String)> {
    let parsed = url::Url::parse(plain_source_url(raw)).ok()?;
    let host = parsed.host_str().unwrap_or_default().to_ascii_lowercase();
    let path = parsed.path().to_ascii_lowercase();
    let id = parsed
        .query_pairs()
        .find(|(key, _)| key == "id")
        .map(|(_, value)| value.to_ascii_lowercase())
        .unwrap_or_default();
    Some((host, path, id))
}

fn is_verified_bein_source(channel_id: &str, source: &LiveTvSource) -> bool {
    let Some((host, path, id)) = source_parts(&source.url) else {
        return false;
    };
    let redperch = host == "redperch.space" && path == "/dramacardinalv2.php";
    let wide = |number: &str| {
        host == "wideiptv.top" && path.ends_with(&format!("/player/beinar{number}"))
    };
    match channel_id {
        "bein.sports.1" => redperch && id == "beinsport1_dl",
        "bein.sports.2" => wide("2"),
        "bein.sports.3" => (redperch && id == "beinsport3_dl") || wide("3"),
        "bein.sports.4" => redperch && id == "beinsport4_dl",
        "bein.sports.5" => wide("5"),
        "bein.sports.8" => wide("8"),
        _ => false,
    }
}

/// Verified sources for a channel that really carry the same channel
/// alongside the official MENA feed. They are kept only by URL signature so a
/// renamed label can never add another channel or a duplicate source.
pub(crate) fn verified_sources_for_channel(
    channel_id: &str,
    sources: &[LiveTvSource],
) -> Vec<LiveTvSource> {
    sources
        .iter()
        .filter(|source| is_verified_bein_source(channel_id, source))
        .cloned()
        .collect()
}

/// A link found under two different channels cannot be trusted: without a
/// verified identity for the link, it is hidden on both sides. A link repeated
/// inside one channel is kept once.
pub(crate) fn drop_shared_sources(catalogue: &mut LiveTvCatalogue) {
    let mut owners: HashMap<String, Vec<usize>> = HashMap::new();
    for (index, channel) in catalogue.channels.iter().enumerate() {
        let mut seen: HashSet<&str> = HashSet::new();
        for source in &channel.sources {
            let url = source.url.trim();
            if url.is_empty() || !seen.insert(url) {
                continue;
            }
            owners.entry(url.to_string()).or_default().push(index);
        }
    }
    let shared: HashSet<String> = owners
        .into_iter()
        .filter_map(|(url, channels)| (channels.len() > 1).then_some(url))
        .collect();
    for channel in &mut catalogue.channels {
        let mut seen: HashSet<String> = HashSet::new();
        channel.sources.retain(|source| {
            let url = source.url.trim();
            !url.is_empty() && !shared.contains(url) && seen.insert(url.to_string())
        });
    }
    catalogue
        .channels
        .retain(|channel| !channel.sources.is_empty());
}

/// Apply the FreeFlix brand to every text the channel browser can show.
fn brand_catalogue(catalogue: &mut LiveTvCatalogue) {
    let brand = |text: &mut String| {
        if !text.is_empty() {
            *text = visible_brand(text);
        }
    };
    for category in &mut catalogue.categories {
        brand(category);
    }
    for network in &mut catalogue.network_order {
        brand(network);
    }
    for channel in &mut catalogue.channels {
        brand(&mut channel.name);
        brand(&mut channel.category);
        brand(&mut channel.network);
        for source in &mut channel.sources {
            brand(&mut source.label);
        }
    }
}

/// Drop untrusted links and hide their text behind the FreeFlix brand.
fn sanitize_catalogue(catalogue: &mut LiveTvCatalogue) {
    drop_shared_sources(catalogue);
    brand_catalogue(catalogue);
}

fn text_field(value: &Value) -> String {
    value
        .as_str()
        .map(decode_field)
        .unwrap_or_default()
        .trim()
        .to_string()
}

/// Decode a base64 field with or without padding, accepting URL-safe variants.
fn base64_bytes(raw: &str) -> Option<Vec<u8>> {
    let clean: String = raw.chars().filter(|character| !character.is_whitespace()).collect();
    if clean.is_empty() || clean.len() % 4 == 1 {
        return None;
    }
    let padded = match clean.len() % 4 {
        2 => format!("{clean}=="),
        3 => format!("{clean}="),
        _ => clean.clone(),
    };
    base64::engine::general_purpose::STANDARD
        .decode(&padded)
        .ok()
        .or_else(|| base64::engine::general_purpose::URL_SAFE.decode(&padded).ok())
}

/// Normalize a ClearKey AES-128 key to 32 lowercase hex characters.
/// The catalogue gives keys either as 32 hex digits or as base64 of 16 bytes.
pub(crate) fn parse_clear_key(raw: &str) -> String {
    let value = raw.trim().trim_matches(['"', '\'']);
    if value.is_empty() {
        return String::new();
    }
    let hex_digits = value
        .strip_prefix("0x")
        .or_else(|| value.strip_prefix("0X"))
        .unwrap_or(value);
    if hex_digits.len() == 32 && hex_digits.bytes().all(|byte| byte.is_ascii_hexdigit()) {
        return hex_digits.to_ascii_lowercase();
    }
    base64_bytes(value)
        .filter(|bytes| bytes.len() == 16)
        .map(|bytes| hex(&bytes))
        .unwrap_or_default()
}

/// ClearKey associated with a source: source value first, then channel value,
/// then the key entered in the settings (or given by the environment).
pub(crate) fn effective_clear_key(channel: &LiveTvChannel, source: &LiveTvSource) -> String {
    let fallback = crate::api::state::active_clear_key();
    effective_clear_key_with(channel, source, &fallback)
}

/// Same choice with an explicit fallback, so tests do not depend on the
/// settings or environment of the machine running them.
pub(crate) fn effective_clear_key_with(
    channel: &LiveTvChannel,
    source: &LiveTvSource,
    fallback: &str,
) -> String {
    let from_source = parse_clear_key(&source.clear_key_val);
    if !from_source.is_empty() {
        return from_source;
    }
    let from_channel = parse_clear_key(&channel.clear_key_val);
    if !from_channel.is_empty() {
        return from_channel;
    }
    parse_clear_key(fallback)
}

fn bool_field(value: &Value, key: &str) -> bool {
    match value.get(key) {
        Some(Value::Bool(flag)) => *flag,
        Some(Value::String(text)) => text == "1" || text.eq_ignore_ascii_case("true"),
        _ => false,
    }
}

fn number_field(value: &Value, key: &str) -> i64 {
    match value.get(key) {
        Some(Value::Number(number)) => number.as_i64().unwrap_or(0),
        Some(Value::String(text)) => text.parse().unwrap_or(0),
        _ => 0,
    }
}

fn string_list(value: Option<&Value>) -> Vec<String> {
    value
        .and_then(Value::as_array)
        .map(|items| {
            items
                .iter()
                .filter_map(Value::as_str)
                .map(|item| decode_field(item).trim().to_string())
                .filter(|item| !item.is_empty())
                .collect()
        })
        .unwrap_or_default()
}

fn parse_source(value: &Value) -> Option<LiveTvSource> {
    let label = text_field(value.get("label").unwrap_or(&Value::Null));
    let url = text_field(value.get("url").unwrap_or(&Value::Null));
    if url.is_empty() {
        return None;
    }
    Some(LiveTvSource {
        label: if label.is_empty() {
            "Source".to_string()
        } else {
            label
        },
        url,
        ua: text_field(value.get("ua").unwrap_or(&Value::Null)),
        referer: text_field(value.get("referer").unwrap_or(&Value::Null)),
        cookies: text_field(value.get("cookies").unwrap_or(&Value::Null)),
        clear_key_id: text_field(value.get("clearKeyId").unwrap_or(&Value::Null)),
        clear_key_val: text_field(value.get("clearKeyVal").unwrap_or(&Value::Null)),
    })
}

fn parse_catalogue(root: &Value) -> Result<LiveTvCatalogue> {
    if root.get("success").and_then(Value::as_bool) == Some(false) {
        bail!("catalogue Live TV refusé");
    }
    let data = root
        .get("data")
        .ok_or_else(|| anyhow!("catalogue Live TV sans données"))?;
    let meta = data.get("meta").cloned().unwrap_or(Value::Null);
    let raw_channels = data
        .get("channels")
        .and_then(Value::as_array)
        .ok_or_else(|| anyhow!("catalogue Live TV sans chaînes"))?;

    let mut category_counts: HashMap<String, usize> = HashMap::new();
    let mut channels = Vec::new();
    for item in raw_channels {
        if bool_field(item, "isHidden") || bool_field(item, "isAdult") {
            continue;
        }
        let id = text_field(item.get("id").unwrap_or(&Value::Null));
        if id.is_empty() {
            continue;
        }
        let name = text_field(item.get("name").unwrap_or(&Value::Null));
        let category = text_field(item.get("category").unwrap_or(&Value::Null));
        if !category.is_empty() {
            *category_counts.entry(category.clone()).or_default() += 1;
        }
        let sources = item
            .get("sources")
            .and_then(Value::as_array)
            .map(|list| list.iter().filter_map(parse_source).collect())
            .unwrap_or_default();
        channels.push(LiveTvChannel {
            id,
            name: if name.is_empty() {
                "Sans nom".to_string()
            } else {
                name
            },
            category,
            logo: text_field(item.get("logo").unwrap_or(&Value::Null)),
            origin: text_field(item.get("origin").unwrap_or(&Value::Null)).to_ascii_lowercase(),
            network: text_field(item.get("network").unwrap_or(&Value::Null)),
            network_logo: text_field(item.get("network_logo").unwrap_or(&Value::Null)),
            ua: text_field(item.get("ua").unwrap_or(&Value::Null)),
            referer: text_field(item.get("referer").unwrap_or(&Value::Null)),
            epg_id: text_field(item.get("epg_id").unwrap_or(&Value::Null)),
            iptv_org_id: text_field(item.get("iptv_org_id").unwrap_or(&Value::Null)),
            clear_key_id: text_field(item.get("clearKeyId").unwrap_or(&Value::Null)),
            clear_key_val: text_field(item.get("clearKeyVal").unwrap_or(&Value::Null)),
            is_radio: bool_field(item, "isRadio"),
            sources,
        });
    }

    let mut categories: Vec<String> = category_counts.into_keys().collect();
    categories.sort_by(|left, right| {
        let count_left = channels
            .iter()
            .filter(|channel| channel.category == *left)
            .count();
        let count_right = channels
            .iter()
            .filter(|channel| channel.category == *right)
            .count();
        count_right
            .cmp(&count_left)
            .then_with(|| left.to_lowercase().cmp(&right.to_lowercase()))
    });

    let mut network_order = string_list(meta.get("network_order"));
    let present_networks: HashSet<&str> = channels
        .iter()
        .map(|channel| channel.network.as_str())
        .filter(|network| !network.is_empty())
        .collect();
    network_order.retain(|network| present_networks.contains(network.as_str()));
    let mut networks: Vec<String> = present_networks
        .into_iter()
        .filter(|network| !network_order.iter().any(|known| known == network))
        .map(str::to_string)
        .collect();
    networks.sort_by_key(|network| network.to_lowercase());
    network_order.extend(networks);

    let mut country_order = string_list(meta.get("country_order"));
    let present_countries: HashSet<&str> = channels
        .iter()
        .map(|channel| channel.origin.as_str())
        .filter(|country| !country.is_empty())
        .collect();
    country_order.retain(|country| present_countries.contains(country.as_str()));
    let mut countries: Vec<String> = present_countries
        .into_iter()
        .filter(|country| !country_order.iter().any(|known| known == country))
        .map(str::to_string)
        .collect();
    countries.sort();
    country_order.extend(countries);

    let mut catalogue = LiveTvCatalogue {
        updated: meta
            .get("updated")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_string(),
        updated_at: number_field(&meta, "updated_at"),
        revision: number_field(&meta, "revision"),
        categories,
        network_order,
        country_order,
        channels,
    };
    brand_catalogue(&mut catalogue);
    Ok(catalogue)
}

async fn fetch_once(http: &Arc<dyn HttpClient>, base: &str) -> Result<LiveTvCatalogue> {
    let timestamp = unix_seconds();
    let body = "{}";
    let signature = request_signature("POST", CHANNELS_PATH, timestamp, body);
    let time = timestamp.to_string();
    let url = format!("{base}{CHANNELS_PATH}");
    let headers = [
        ("User-Agent", API_UA),
        ("Accept", "application/json"),
        ("Content-Type", "application/json"),
        ("X-Request-Time", time.as_str()),
        ("X-Request-Signature", signature.as_str()),
    ];
    let response = tokio::time::timeout(REQUEST_TIMEOUT, http.post_json(&url, &headers, body))
        .await
        .map_err(|_| anyhow!("délai dépassé"))?
        .map_err(|error| anyhow!("{error}"))?;
    if response.status != 200 {
        bail!("HTTP {}", response.status);
    }
    let root: Value = serde_json::from_str(&response.body).context("réponse Live TV illisible")?;
    parse_catalogue(&root)
}

/// Signed POST shared by the Reezn services: primary host first, then its
/// mirror. The body is returned as JSON; callers validate `success` and shape.
pub(crate) async fn post_signed_json(
    http: &Arc<dyn HttpClient>,
    path: &str,
    body: &str,
) -> Result<Value> {
    for base in [PRIMARY_BASE, FALLBACK_BASE] {
        let timestamp = unix_seconds();
        let signature = request_signature("POST", path, timestamp, body);
        let time = timestamp.to_string();
        let url = format!("{base}{path}");
        let headers = [
            ("User-Agent", API_UA),
            ("Accept", "application/json"),
            ("Content-Type", "application/json"),
            ("X-Request-Time", time.as_str()),
            ("X-Request-Signature", signature.as_str()),
        ];
        let response = match tokio::time::timeout(
            SIGNED_TIMEOUT,
            http.post_json(&url, &headers, body),
        )
        .await
        {
            Ok(Ok(response)) => response,
            Ok(Err(_)) | Err(_) => continue,
        };
        if response.status != 200 {
            continue;
        }
        if let Ok(root) = serde_json::from_str::<Value>(&response.body) {
            return Ok(root);
        }
    }
    bail!("service FreeFlix indisponible")
}

async fn fetch_catalogue() -> Result<LiveTvCatalogue> {
    let http: Arc<dyn HttpClient> = Arc::new(WreqHttpClient::new().map_err(|e| anyhow!("{e}"))?);
    for base in [PRIMARY_BASE, FALLBACK_BASE] {
        match fetch_once(&http, base).await {
            Ok(mut catalogue) => {
                if catalogue.channels.is_empty() {
                    continue;
                }
                let playlist = match crate::iptv_org::fetch(&http).await {
                    Ok(body) => {
                        if let Err(error) = crate::iptv_org::write_cache(&body) {
                            log::warn!("cache iptv-org non enregistré: {error}");
                        }
                        Some(body)
                    }
                    Err(error) => {
                        log::warn!("iptv-org indisponible, cache conservé: {error:#}");
                        crate::iptv_org::read_cache()
                    }
                };
                if let Some(playlist) = playlist {
                    crate::iptv_org::merge_into(&mut catalogue, &playlist);
                }
                let cameroon = match crate::iptv_org::fetch_cameroon(&http).await {
                    Ok(body) => {
                        if let Err(error) = crate::iptv_org::write_cameroon_cache(&body) {
                            log::warn!("cache Cameroun non enregistré: {error}");
                        }
                        Some(body)
                    }
                    Err(error) => {
                        log::warn!("playlist Cameroun indisponible, cache conservé: {error:#}");
                        crate::iptv_org::read_cameroon_cache()
                    }
                };
                if let Some(playlist) = cameroon {
                    crate::iptv_org::merge_into(&mut catalogue, &playlist);
                }
                sanitize_catalogue(&mut catalogue);
                crate::iptv_org::refresh_taxonomy(&mut catalogue);
                if let Err(error) = write_cache(&catalogue) {
                    log::warn!("cache Live TV non enregistré: {error}");
                }
                memory_set(Arc::new(catalogue.clone()));
                return Ok(catalogue);
            }
            Err(_) => {}
        }
    }
    bail!("catalogue Live TV indisponible")
}

fn cache_path() -> Option<PathBuf> {
    let directory = crate::api::state::state_dir().ok()?;
    Some(directory.join(CACHE_FILE))
}

fn write_cache(catalogue: &LiveTvCatalogue) -> Result<()> {
    let Some(path) = cache_path() else {
        return Ok(());
    };
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    let bytes = serde_json::to_vec(catalogue)?;
    let part = path.with_extension("json.part");
    fs::write(&part, bytes)?;
    fs::rename(part, path)?;
    Ok(())
}

fn read_cache() -> Result<Arc<LiveTvCatalogue>> {
    if let Some(catalogue) = memory_get() {
        return Ok(catalogue);
    }
    let path = cache_path().ok_or_else(|| anyhow!("dossier de cache indisponible"))?;
    let bytes = fs::read(&path).context("aucun catalogue Live TV en cache")?;
    let mut catalogue: LiveTvCatalogue =
        serde_json::from_slice(&bytes).context("cache Live TV illisible")?;
    if let Some(playlist) = crate::iptv_org::read_cache() {
        crate::iptv_org::merge_into(&mut catalogue, &playlist);
    }
    if let Some(playlist) = crate::iptv_org::read_cameroon_cache() {
        crate::iptv_org::merge_into(&mut catalogue, &playlist);
    }
    sanitize_catalogue(&mut catalogue);
    crate::iptv_org::refresh_taxonomy(&mut catalogue);
    let catalogue = Arc::new(catalogue);
    memory_set(catalogue.clone());
    Ok(catalogue)
}

/// Read the cached catalogue or refresh it from the service.
pub(crate) async fn catalogue(cached: bool) -> Result<LiveTvCatalogue> {
    if cached {
        return read_cache().map(|catalogue| (*catalogue).clone());
    }
    fetch_catalogue().await
}

/// Find one channel, loading the cache or the service when needed.
pub(crate) async fn find_channel(id: &str) -> Result<LiveTvChannel> {
    if let Ok(catalogue) = read_cache() {
        if let Some(channel) = catalogue.channels.iter().find(|channel| channel.id == id) {
            return Ok(channel.clone());
        }
    }
    let catalogue = fetch_catalogue().await?;
    catalogue
        .channels
        .into_iter()
        .find(|channel| channel.id == id)
        .ok_or_else(|| anyhow!("chaîne Live TV introuvable: {id}"))
}

/// Look channels up by their exact catalogue id only. A channel name or a
/// similar id never answers for another channel.
fn channels_by_id(catalogue: &LiveTvCatalogue, ids: &[String]) -> Vec<LiveTvChannel> {
    let mut seen = HashSet::new();
    ids.iter()
        .map(|id| id.trim())
        .filter(|id| !id.is_empty() && seen.insert(*id))
        .filter_map(|id| {
            catalogue
                .channels
                .iter()
                .find(|channel| channel.id == id)
                .cloned()
        })
        .collect()
}

/// Find several channels in one catalogue read. Missing ids are skipped; the
/// catalogue is fetched once only when the cache has none of them or is empty.
pub(crate) async fn find_channels(ids: &[String]) -> Vec<LiveTvChannel> {
    let wanted: HashSet<&str> = ids
        .iter()
        .map(|id| id.trim())
        .filter(|id| !id.is_empty())
        .collect();
    let wanted = wanted.len();
    if wanted == 0 {
        return Vec::new();
    }
    if let Ok(catalogue) = read_cache() {
        let found = channels_by_id(&catalogue, ids);
        if !found.is_empty() && found.len() == wanted {
            return found;
        }
        if !found.is_empty() {
            return found;
        }
    }
    fetch_catalogue()
        .await
        .map(|catalogue| channels_by_id(&catalogue, ids))
        .unwrap_or_default()
}

/// ASCII words used to compare channel names from the beIN guide with the
/// names of the Live TV catalogue.
fn channel_key(text: &str) -> String {
    let cleaned: String = text
        .chars()
        .map(|letter| {
            if letter.is_ascii_alphanumeric() {
                letter.to_ascii_lowercase()
            } else {
                ' '
            }
        })
        .collect();
    cleaned.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn is_channel_number(part: &str) -> bool {
    !part.is_empty() && part.bytes().all(|byte| byte.is_ascii_digit())
}

/// True when the label names the French guide, whose channels are the French
/// feeds (not the Qatari ones of the same number).
fn guide_is_france(label: &str) -> bool {
    label.to_lowercase().contains("(france)")
}

/// True when the label names the Middle East guide. The service speaks of
/// "Moyen-Orient" (or "Moyen Orient") in French and "Middle East" in English.
fn guide_is_middle(label: &str) -> bool {
    let lower = label.to_lowercase();
    lower.contains("moyen-orient")
        || lower.contains("moyen orient")
        || lower.contains("middle east")
}

/// True for the `beIN Sports EN n` feed of the Middle East guide. Those are
/// the Qatar `beIN Sports English n` channels, never `beIN ENGLISH n`, the
/// French feeds or the Australian `beIN SPORTS AU n` channels.
fn guide_is_english_feed(label: &str) -> bool {
    let base = channel_key(label.split('(').next().unwrap_or(label));
    let words: Vec<&str> = base.split_whitespace().collect();
    matches!(
        words.as_slice(),
        ["bein", "sports", "en", number] if is_channel_number(number)
    )
}

/// True for the `beIN Sports FR n` feed of the Middle East guide: it carries
/// the French-language audio of that number, i.e. the French catalogue feed.
fn guide_is_french_feed(label: &str) -> bool {
    let base = channel_key(label.split('(').next().unwrap_or(label));
    let words: Vec<&str> = base.split_whitespace().collect();
    matches!(
        words.as_slice(),
        ["bein", "sports", "fr", number] if is_channel_number(number)
    )
}

/// Names in the catalogue that can carry one channel of the guide:
/// - `beIN Sports 1 (France)` -> "beIN Sports 1 France";
/// - `beIN Sports 1 (Moyen-Orient)` -> "beIN SPORTS 1" (Qatar);
/// - `beIN Sports EN 1 (Moyen-Orient)` -> "beIN Sports English 1" (Qatar),
///   never "beIN ENGLISH 1" which gives no usable stream;
/// - `beIN Sports FR 1 (Moyen-Orient)` -> the French feed "beIN Sports 1 France";
/// - `beIN Sports 4K HDR (Moyen-Orient)` -> "beIN 4K".
///
/// Only equivalent feeds are listed. In particular an English feed must never
/// be matched with a French channel, with "beIN ENGLISH n", or with an
/// Australian `beIN SPORTS AU n` whose catalogue id is `beIN SPORTS EN n`.
fn guide_channel_keys(label: &str) -> Vec<String> {
    let text = label.trim();
    let france = guide_is_france(text);
    let middle = guide_is_middle(text);
    let base = channel_key(text.split('(').next().unwrap_or(text));
    let words: Vec<&str> = base.split_whitespace().collect();
    let mut names = Vec::new();
    let mut add = |name: String| {
        let key = channel_key(&name);
        if !key.is_empty() && !names.contains(&key) {
            names.push(key);
        }
    };
    if france {
        match words.as_slice() {
            ["bein", "4k"] => add("bein 4k".into()),
            ["bein", "sports", "fr", number] if is_channel_number(number) => {
                add(format!("bein sports {number} france"));
                add(format!("bein sports {number} fr"));
            }
            _ if base.starts_with("bein sports") => {
                add(format!("{base} france"));
                add(format!("{base} fr"));
                if base.ends_with(" france") {
                    add(base.clone());
                }
            }
            _ => add(base.clone()),
        }
    } else if middle {
        match words.as_slice() {
            ["bein", "sports"] => {
                add("bein sports qatar".into());
                add("bein sports".into());
            }
            ["bein", "sports", number] if is_channel_number(number) => {
                add(format!("bein sports {number}"));
            }
            ["bein", "sports", "max", number] if is_channel_number(number) => {
                add(format!("bein sports max {number}"));
            }
            ["bein", "sports", "en", number] if is_channel_number(number) => {
                // The Qatar channel is "beIN Sports English n". "beIN
                // ENGLISH n" is another catalogue entry that gives no
                // readable picture, and `beIN SPORTS EN n` ids belong to
                // Australian channels today: neither must be used here.
                add(format!("bein sports english {number}"));
            }
            ["bein", "sports", "fr", number] if is_channel_number(number) => {
                add(format!("bein sports {number} france"));
                add(format!("bein sports {number} fr"));
                add(format!("bein sports fr {number}"));
            }
            ["bein", "sports", "xtra", number] if is_channel_number(number) => {
                add(format!("bein sports xtra {number}"));
            }
            ["bein", "4k"] => add("bein 4k".into()),
            ["bein", "sports", "4k", "hdr"] => {
                add("bein sports 4k hdr".into());
                add("bein 4k".into());
            }
            ["bein", "sports", "nba"] => {
                add("bein sports nba".into());
                add("bein nba".into());
            }
            ["bein", "sports", number, "afc"] if is_channel_number(number) => {
                add(format!("bein sports {number} afc"));
                add(format!("bein sports afc {number}"));
            }
            ["bein", "sports", "afc"] => {
                add("bein sports afc".into());
            }
            _ => add(base.clone()),
        }
    } else {
        add(base.clone());
    }
    names
}

/// Whether a catalogue channel (name, id, origin) may answer a guide key for
/// this label. Name and id are both tried because the catalogue sometimes
/// abbreviates the country in one and writes it in full in the other.
fn guide_channel_accepts(
    label: &str,
    name: &str,
    id: &str,
    origin: &str,
    key: &str,
) -> bool {
    let name_key = channel_key(name);
    let id_key = channel_key(id);
    if name_key != key && id_key != key {
        return false;
    }
    let origin = origin.to_ascii_lowercase();
    let expected_country = if guide_is_france(label) || guide_is_french_feed(label) {
        Some("fr")
    } else if guide_is_middle(label) {
        Some("qa")
    } else {
        None
    };
    if expected_country.is_some_and(|country| origin != country) {
        return false;
    }
    let name_words: Vec<&str> = name_key.split_whitespace().collect();
    let id_words: Vec<&str> = id_key.split_whitespace().collect();
    if guide_is_middle(label) {
        // The catalogue has Australian channels (`beIN SPORTS AU n`, origin
        // `au`) whose ids are `beIN SPORTS EN n`. They are not the Middle East
        // English feeds the guide announces.
        if origin == "au"
            || name_words.contains(&"au")
            || name_words.contains(&"australia")
        {
            return false;
        }
    }
    if guide_is_english_feed(label) {
        // An EN label is the Qatar "beIN Sports English n": never the plain
        // "beIN ENGLISH n" entry (which gives no readable stream), never
        // French, even if a catalogue entry abbreviates it oddly.
        if matches!(name_words.as_slice(), ["bein", "english", ..])
            || matches!(id_words.as_slice(), ["bein", "english", ..])
            || origin == "fr"
            || name_words.contains(&"france")
            || name_words.contains(&"fr")
            || id_words.contains(&"france")
            || id_words.contains(&"fr")
        {
            return false;
        }
    }
    true
}

fn guide_channels_in(
    catalogue: &LiveTvCatalogue,
    labels: &[String],
) -> Vec<(String, Vec<LiveTvChannel>)> {
    labels
        .iter()
        .map(|label| {
            let preferred = if guide_is_france(label) || guide_is_french_feed(label) {
                "fr"
            } else {
                "qa"
            };
            let mut found: Vec<LiveTvChannel> = Vec::new();
            for key in guide_channel_keys(label) {
                let mut matches: Vec<&LiveTvChannel> = catalogue
                    .channels
                    .iter()
                    .filter(|channel| {
                        guide_channel_accepts(
                            label,
                            &channel.name,
                            &channel.id,
                            &channel.origin,
                            &key,
                        )
                    })
                    .collect();
                matches.sort_by_key(|channel| {
                    (
                        channel.origin != preferred,
                        channel.id.starts_with("iptv:"),
                    )
                });
                for channel in matches {
                    if !found.iter().any(|known| known.id == channel.id) {
                        found.push(channel.clone());
                    }
                }
            }
            (label.clone(), found)
        })
        .collect()
}

/// Channels of the Live TV catalogue for each channel named by the guide.
/// Only channels already present in the catalogue are returned; a label and
/// its candidates keep the order of the guide.
pub(crate) async fn guide_channels(
    labels: &[String],
) -> Vec<(String, Vec<LiveTvChannel>)> {
    if labels.is_empty() {
        return Vec::new();
    }
    let catalogue = match read_cache() {
        Ok(catalogue) => catalogue,
        Err(_) => match fetch_catalogue().await {
            Ok(catalogue) => Arc::new(catalogue),
            Err(_) => {
                return labels.iter().map(|label| (label.clone(), Vec::new())).collect();
            }
        },
    };
    guide_channels_in(&catalogue, labels)
}

/// Names of the given channel ids, from the catalogue already in memory or on
/// disk. When no catalogue is kept yet, a fresh load may fetch it once with a
/// short limit; without an answer the ids themselves remain usable.
pub(crate) async fn channel_names(ids: &[String], cached: bool) -> HashMap<String, String> {
    if ids.is_empty() {
        return HashMap::new();
    }
    let catalogue = match catalogue(true).await {
        Ok(catalogue) => Some(catalogue),
        Err(_) if !cached => tokio::time::timeout(Duration::from_secs(8), catalogue(false))
            .await
            .ok()
            .and_then(|result| result.ok()),
        Err(_) => None,
    };
    let Some(catalogue) = catalogue else {
        return HashMap::new();
    };
    let wanted: HashSet<&str> = ids.iter().map(String::as_str).collect();
    let mut names = HashMap::new();
    for channel in &catalogue.channels {
        if wanted.contains(channel.id.as_str()) {
            names
                .entry(channel.id.clone())
                .or_insert_with(|| channel.name.clone());
        }
    }
    names
}

/// Headers needed to play a source. Source values win over channel defaults.
pub(crate) fn source_headers(
    channel: &LiveTvChannel,
    source: &LiveTvSource,
) -> Vec<(String, String)> {
    let mut headers = Vec::new();
    let user_agent = if !source.ua.is_empty() {
        source.ua.as_str()
    } else {
        channel.ua.as_str()
    };
    if !user_agent.is_empty() {
        headers.push(("User-Agent".to_string(), user_agent.to_string()));
    }
    let referer = if !source.referer.is_empty() {
        source.referer.as_str()
    } else {
        channel.referer.as_str()
    };
    if !referer.is_empty() {
        headers.push(("Referer".to_string(), referer.to_string()));
    }
    if !source.cookies.is_empty() {
        headers.push(("Cookie".to_string(), source.cookies.clone()));
    }
    headers.retain(|(name, value)| valid_header(name, value));
    headers
}

fn valid_header(name: &str, value: &str) -> bool {
    !name.is_empty()
        && !value.is_empty()
        && !name.contains(['\r', '\n', ':'])
        && !value.contains(['\r', '\n'])
}

pub(crate) fn merge_headers(
    base: &[(String, String)],
    extra: &[(String, String)],
) -> Vec<(String, String)> {
    let mut merged: Vec<(String, String)> = base
        .iter()
        .filter(|(name, value)| valid_header(name, value))
        .cloned()
        .collect();
    for (name, value) in extra {
        if !valid_header(name, value) {
            continue;
        }
        if let Some(existing) = merged
            .iter_mut()
            .find(|(known, _)| known.eq_ignore_ascii_case(name))
        {
            existing.1 = value.clone();
        } else {
            merged.push((name.clone(), value.clone()));
        }
    }
    merged
}

fn percent_decode(raw: &str) -> String {
    let bytes = raw.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut index = 0;
    while index < bytes.len() {
        if bytes[index] == b'%' && index + 2 < bytes.len() {
            if let Ok(hex) = std::str::from_utf8(&bytes[index + 1..index + 3]) {
                if let Ok(value) = u8::from_str_radix(hex, 16) {
                    out.push(value);
                    index += 3;
                    continue;
                }
            }
        }
        out.push(bytes[index]);
        index += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

fn clean_url(raw: &str) -> String {
    let mut value = raw.trim().trim_matches(['"', '\'']).to_string();
    if value.contains(char::is_whitespace) {
        if let Some(first) = value.split_whitespace().next() {
            value = first.to_string();
        }
    }
    value = value
        .replace("\\://", "://")
        .replace("\\/", "/")
        .replace("\\20", "%20");
    if let Some(rest) = value.strip_prefix("//") {
        value = format!("https://{rest}");
    }
    value
}

/// Split `Rget@url|h.Name=Value|...` and `rresolve@...` wrappers.
fn parse_wrapped(raw: &str) -> (String, Vec<(String, String)>, Vec<(String, String)>) {
    let trimmed = raw.trim();
    let rest = trimmed
        .strip_prefix("Rget@")
        .or_else(|| trimmed.strip_prefix("rresolve@"));
    let Some(rest) = rest else {
        return (clean_url(trimmed), Vec::new(), Vec::new());
    };
    let mut parts = rest.split('|');
    let url = clean_url(parts.next().unwrap_or_default());
    let mut headers = Vec::new();
    let mut params = Vec::new();
    for part in parts {
        let part = part.trim();
        if let Some(header) = part.strip_prefix("h.") {
            if let Some((name, value)) = header.split_once('=') {
                headers.push((percent_decode(name), percent_decode(value)));
            }
        } else if let Some((name, value)) = part.split_once('=') {
            params.push((percent_decode(name), percent_decode(value)));
        }
    }
    (url, headers, params)
}

fn resolve_relative(base: &str, candidate: &str) -> Option<String> {
    let candidate = candidate
        .trim()
        .trim_matches(|c| c == '"' || c == '\'' || c == '\\');
    if candidate.is_empty() {
        return None;
    }
    if candidate.starts_with("http://") || candidate.starts_with("https://") {
        return Some(candidate.to_string());
    }
    let base_url = url::Url::parse(base).ok()?;
    base_url.join(candidate).ok().map(|url| url.to_string())
}

fn looks_like_image(url: &str) -> bool {
    let lower = url.to_ascii_lowercase();
    let path = lower.split('?').next().unwrap_or("");
    [".png", ".jpg", ".jpeg", ".webp", ".gif", ".svg", ".ico"]
        .iter()
        .any(|extension| path.ends_with(extension))
}

fn looks_like_media(url: &str) -> bool {
    let lower = url.to_ascii_lowercase();
    let path = lower.split('?').next().unwrap_or("");
    path.ends_with(".m3u8") || path.ends_with(".mpd")
}

fn looks_like_candidate(value: &str) -> bool {
    let value = value.trim();
    !value.is_empty()
        && (value.starts_with("http://")
            || value.starts_with("https://")
            || value.starts_with('/')
            || value.to_ascii_lowercase().contains(".m3u8")
            || value.to_ascii_lowercase().contains(".mpd"))
        && !looks_like_image(value)
}

/// Find a stream URL in a resolver JSON response.
fn json_stream_url(value: &Value, base: &str) -> Option<String> {
    const PREFERRED: &[&str] = &[
        "streamUrl",
        "stream_url",
        "stream",
        "url",
        "source",
        "src",
        "file",
        "link",
        "playlist",
        "manifest",
        "hls",
        "dash",
        "mpd",
    ];
    if let Value::String(text) = value {
        if looks_like_candidate(text) {
            return resolve_relative(base, text);
        }
        return None;
    }
    if let Value::Array(items) = value {
        for item in items {
            if let Some(found) = json_stream_url(item, base) {
                return Some(found);
            }
        }
        return None;
    }
    let object = value.as_object()?;
    for key in PREFERRED {
        for (name, item) in object {
            if !name.eq_ignore_ascii_case(key) {
                continue;
            }
            if let Value::String(text) = item {
                if looks_like_candidate(text) {
                    if let Some(found) = resolve_relative(base, text) {
                        return Some(found);
                    }
                }
            } else if let Some(found) = json_stream_url(item, base) {
                return Some(found);
            }
        }
    }
    // Then any nested value that explicitly names an HLS/DASH manifest.
    for (name, item) in object {
        let lower = name.to_ascii_lowercase();
        if lower.contains("logo") || lower.contains("image") || lower.contains("poster") {
            continue;
        }
        if let Some(found) = json_stream_url(item, base) {
            if looks_like_media(&found) {
                return Some(found);
            }
        }
    }
    None
}

fn unescape_script(body: &str) -> String {
    body.replace("\\/", "/")
        .replace("\\u0026", "&")
        .replace("\\u003d", "=")
        .replace("\\u003f", "?")
        .replace("\\u003D", "=")
        .replace("\\u0026", "&")
        .replace("&amp;", "&")
        .replace("&#38;", "&")
        .replace("\\x26", "&")
}

/// Find an HLS/DASH address inside an HTML/JS player page.
fn html_stream_url(body: &str, base: &str) -> Option<String> {
    let text = unescape_script(body);
    let pattern = r#"(?i)(?:https?://|//|/)[^\s"'<>\\]+?\.(?:m3u8|mpd)(?:\?[^\s"'<>\\]*)?"#;
    let regex = Regex::new(pattern).ok()?;
    let mut fallback = None;
    for found in regex.find_iter(&text) {
        let candidate = found.as_str().trim_end_matches(['.', ',', ';', ')']);
        if let Some(url) = resolve_relative(base, candidate) {
            if looks_like_media(&url) {
                return Some(url);
            }
            if fallback.is_none() {
                fallback = Some(url);
            }
        }
    }
    fallback
}

fn econfig_stream_url(body: &str, base: &str) -> Option<String> {
    static ECONFIG: OnceLock<Regex> = OnceLock::new();
    let pattern = ECONFIG.get_or_init(|| {
        Regex::new(r#"(?s)window\._econfig\s*=\s*(?:'([^']+)'|"([^"]+)")"#)
            .expect("static regex")
    });
    let captures = pattern.captures(body)?;
    let encoded = captures.get(1).or_else(|| captures.get(2))?.as_str();
    let outer = String::from_utf8(base64_bytes(encoded)?).ok()?;
    let chunk_size = outer.len() / 4;
    if chunk_size <= 3 {
        return None;
    }
    let bytes = outer.as_bytes();
    const ORDER: [usize; 4] = [2, 0, 3, 1];
    let mut parts: [Vec<u8>; 4] = Default::default();
    for index in 0..4 {
        let chunk = bytes.get(index * chunk_size..(index + 1) * chunk_size)?;
        let mut fixed = Vec::with_capacity(chunk.len() - 1);
        fixed.extend_from_slice(&chunk[..3]);
        fixed.extend_from_slice(&chunk[4..]);
        let text = String::from_utf8(fixed).ok()?;
        parts[ORDER[index]] = base64_bytes(&text)?;
    }
    let joined = String::from_utf8(parts.concat()).ok()?;
    let decoded = base64_bytes(&joined)?;
    let config: Value = serde_json::from_slice(&decoded).ok()?;
    json_stream_url(&config, base)
}

fn next_target(body: &str, base: &str) -> Option<String> {
    let trimmed = body.trim();
    if trimmed.is_empty() {
        return None;
    }
    if trimmed.starts_with('{') || trimmed.starts_with('[') {
        if let Ok(value) = serde_json::from_str::<Value>(trimmed) {
            if let Some(found) = json_stream_url(&value, base) {
                return Some(found);
            }
        }
    }
    if let Some(found) = econfig_stream_url(body, base) {
        return Some(found);
    }
    html_stream_url(body, base)
}

#[derive(Clone, Debug)]
pub(crate) struct ResolvedStream {
    pub url: String,
    pub headers: Vec<(String, String)>,
    /// True for a DASH manifest that the player reads directly.
    pub dash: bool,
}

fn format_of_url(url: &str) -> Option<bool> {
    let path = url
        .split(['?', '#'])
        .next()
        .unwrap_or(url)
        .to_ascii_lowercase();
    if path.ends_with(".mpd") {
        Some(true)
    } else if path.ends_with(".m3u8") || path.ends_with(".m3u") {
        Some(false)
    } else {
        None
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum DashProtection {
    Clear,
    Cenc,
    Unsupported,
}

pub(crate) fn tag_attribute<'a>(tag: &'a str, name: &str) -> Option<&'a str> {
    let lower = tag.to_ascii_lowercase();
    let needle = name.to_ascii_lowercase();
    let bytes = tag.as_bytes();
    let mut from = 0;
    while let Some(offset) = lower[from..].find(&needle) {
        let start = from + offset;
        let preceding_ok = start == 0
            || matches!(lower.as_bytes()[start - 1], b' ' | b'\t' | b'\n' | b'\r' | b'/');
        if preceding_ok {
            let mut cursor = start + needle.len();
            while cursor < bytes.len() && bytes[cursor].is_ascii_whitespace() {
                cursor += 1;
            }
            if cursor < bytes.len() && bytes[cursor] == b'=' {
                cursor += 1;
                while cursor < bytes.len() && bytes[cursor].is_ascii_whitespace() {
                    cursor += 1;
                }
                if cursor < bytes.len() && matches!(bytes[cursor], b'"' | b'\'') {
                    let quote = bytes[cursor];
                    let value_start = cursor + 1;
                    if let Some(length) =
                        bytes[value_start..].iter().position(|byte| *byte == quote)
                    {
                        return Some(&tag[value_start..value_start + length]);
                    }
                }
            }
        }
        from = start + needle.len();
    }
    None
}

/// URLs that announce an unsupported DRM or an empty source. `cbcs` only counts
/// as a scheme token: "cbcsofra" or "cbcsports" are channel names, not DRM.
pub(crate) fn unsupported_drm_url(url: &str) -> bool {
    let lower = url.trim().to_ascii_lowercase();
    if lower.is_empty() {
        return true;
    }
    if lower.contains("wv-pr")
        || lower.contains("widevine")
        || lower.contains("playready")
        || lower.contains("/pr-pr/")
    {
        return true;
    }
    let bytes = lower.as_bytes();
    let mut from = 0;
    while let Some(offset) = lower[from..].find("cbcs") {
        let start = from + offset;
        let end = start + 4;
        let before_ok = start == 0 || !bytes[start - 1].is_ascii_alphanumeric();
        let after_ok = end >= bytes.len() || !bytes[end].is_ascii_alphanumeric();
        if before_ok && after_ok {
            return true;
        }
        from = end;
    }
    false
}

/// Which protection a DASH manifest announces. Only `cenc` (AES-128 CTR) is
/// supported by the ClearKey playback path; `cbcs` and other schemes must not
/// be presented as playable.
pub(crate) fn dash_protection(body: &str) -> DashProtection {
    let lower = body.to_ascii_lowercase();
    let mut checked = 0;
    let mut found = false;
    while let Some(relative) = lower[checked..].find("<contentprotection") {
        let start = checked + relative;
        let name_end = start + "<contentprotection".len();
        if name_end < lower.len()
            && !matches!(
                lower.as_bytes()[name_end],
                b' ' | b'\t' | b'\n' | b'\r' | b'>' | b'/'
            )
        {
            checked = name_end;
            continue;
        }
        found = true;
        let end = body[start..]
            .find('>')
            .map(|offset| start + offset)
            .unwrap_or(body.len());
        let tag = &body[start..end];
        let scheme = tag_attribute(tag, "schemeIdUri").unwrap_or_default();
        let value = tag_attribute(tag, "value").unwrap_or_default();
        let scheme_ok = scheme.eq_ignore_ascii_case("urn:mpeg:dash:mp4protection:2011")
            || scheme.to_ascii_lowercase().contains("mp4protection");
        if (scheme_ok || scheme.is_empty()) && value.eq_ignore_ascii_case("cenc") {
            return DashProtection::Cenc;
        }
        checked = name_end;
        if checked >= lower.len() {
            break;
        }
    }
    if found {
        DashProtection::Unsupported
    } else {
        DashProtection::Clear
    }
}

/// Fetch the DASH manifest and keep a candidate ClearKey only if the manifest
/// really uses CENC; a clear manifest must not receive a decryption option.
pub(crate) async fn verified_dash_key(
    http: &Arc<dyn HttpClient>,
    url: &str,
    headers: &[(String, String)],
    candidate: &str,
) -> Result<String> {
    let key = parse_clear_key(candidate);
    if key.is_empty() {
        return Ok(String::new());
    }
    let pairs: Vec<(&str, &str)> = headers
        .iter()
        .map(|(name, value)| (name.as_str(), value.as_str()))
        .collect();
    let list = tokio::time::timeout(RESOLVE_TIMEOUT, http.get_with_headers(url, &pairs))
        .await
        .map_err(|_| anyhow!("le serveur ne répond pas"))?
        .map_err(|_| anyhow!("le serveur est injoignable"))?;
    if list.status != 200 || !list.body.contains("<MPD") {
        bail!("manifeste DASH illisible: HTTP {}", list.status);
    }
    match dash_protection(&list.body) {
        DashProtection::Clear => Ok(String::new()),
        DashProtection::Cenc => Ok(key),
        DashProtection::Unsupported => {
            bail!("chiffrement DASH non pris en charge (ClearKey CENC AES-CTR uniquement)")
        }
    }
}

/// Resolve a Reezn source into a playable HLS or DASH URL and its headers.
pub(crate) async fn resolve_stream(
    http: &Arc<dyn HttpClient>,
    raw_url: &str,
    base_headers: &[(String, String)],
) -> Result<ResolvedStream> {
    if let Some(channel_id) = crate::live::crtv_channel_id(raw_url) {
        let (url, extra_headers) = crate::live::crtv_channel_stream(http, channel_id).await?;
        let headers = merge_headers(base_headers, &extra_headers);
        return Ok(ResolvedStream {
            url,
            headers,
            dash: false,
        });
    }
    if let Some(channel_id) = crate::live::yacine_channel_id(raw_url) {
        let stream = crate::live::yacine_channel_stream(http, channel_id).await?;
        if !crate::live::yacine_stream_has_video(http, &stream).await {
            bail!("flux YacineTV sans vidéo");
        }
        let headers = merge_headers(base_headers, &stream.headers);
        return Ok(ResolvedStream {
            url: stream.url,
            headers,
            dash: stream.dash,
        });
    }
    let (first_url, extra_headers, params) = parse_wrapped(raw_url);
    if first_url.is_empty() {
        bail!("source Live TV vide");
    }
    let headers = merge_headers(base_headers, &extra_headers);
    let first_url = first_url;
    let mut url = first_url.clone();
    let mut seen: HashSet<String> = HashSet::new();
    for _ in 0..7 {
        url = clean_url(&url);
        if url.is_empty() {
            bail!("source Live TV vide");
        }
        if !seen.insert(url.clone()) {
            bail!("boucle de résolution");
        }
        if let Some(dash) = format_of_url(&url) {
            return Ok(ResolvedStream { url, headers, dash });
        }
        let pairs: Vec<(&str, &str)> = headers
            .iter()
            .map(|(name, value)| (name.as_str(), value.as_str()))
            .collect();
        let response = tokio::time::timeout(RESOLVE_TIMEOUT, http.get_with_headers(&url, &pairs))
            .await
            .map_err(|_| anyhow!("le serveur ne répond pas"))?
            .map_err(|_| anyhow!("le serveur est injoignable"))?;
        if response.status >= 400 {
            bail!("le serveur refuse la lecture (HTTP {})", response.status);
        }
        let final_url = if response.final_url.trim().is_empty() {
            url.clone()
        } else {
            clean_url(&response.final_url)
        };
        let body = response.body;
        let trimmed = body.trim_start();
        if trimmed.starts_with("#EXTM3U") {
            return Ok(ResolvedStream {
                url: final_url,
                headers,
                dash: false,
            });
        }
        if body.contains("<MPD") || body.contains("urn:mpeg:dash:schema:mpd") {
            return Ok(ResolvedStream {
                url: final_url,
                headers,
                dash: true,
            });
        }
        if let Some(next) = next_target(&body, &final_url) {
            if let Some(dash) = format_of_url(&next) {
                return Ok(ResolvedStream {
                    url: next,
                    headers,
                    dash,
                });
            }
            if clean_url(&next) == url {
                bail!("le serveur redirige vers la même page");
            }
            url = next;
            continue;
        }
        // Last resort for rresolve links: ask the external resolver endpoint.
        if let Some(endpoint) = params
            .iter()
            .find(|(name, _)| name == "endpoint")
            .map(|(_, value)| value.clone())
        {
            let provider = params
                .iter()
                .find(|(name, _)| name == "provider")
                .map(|(_, value)| value.clone())
                .unwrap_or_default();
            if let Some(resolved) =
                post_resolver(&endpoint, &first_url, &provider, &headers, http).await
            {
                if let Some(found) = next_target(&resolved, &endpoint)
                    .or_else(|| format_of_url(&resolved).map(|_| resolved.clone()))
                {
                    if let Some(dash) = format_of_url(&found) {
                        return Ok(ResolvedStream {
                            url: found,
                            headers,
                            dash,
                        });
                    }
                    if clean_url(&found) != url {
                        url = found;
                        continue;
                    }
                }
            }
        }
        bail!("aucun flux vidéo lisible");
    }
    bail!("trop de redirections")
}

async fn post_resolver(
    endpoint: &str,
    target: &str,
    provider: &str,
    headers: &[(String, String)],
    http: &Arc<dyn HttpClient>,
) -> Option<String> {
    let payload = serde_json::json!({
        "url": target,
        "provider": provider,
    })
    .to_string();
    let time = unix_seconds().to_string();
    let mut request = headers.to_vec();
    request.retain(|(name, _)| !name.eq_ignore_ascii_case("content-type"));
    request.push(("Content-Type".to_string(), "application/json".to_string()));
    request.push(("X-Request-Time".to_string(), time));
    let pairs: Vec<(&str, &str)> = request
        .iter()
        .map(|(name, value)| (name.as_str(), value.as_str()))
        .collect();
    let response =
        tokio::time::timeout(RESOLVE_TIMEOUT, http.post_json(endpoint, &pairs, &payload))
            .await
            .ok()?
            .ok()?;
    if response.status >= 400 {
        return None;
    }
    Some(response.body)
}

/// One way to watch a channel, named after its picture.
#[derive(Clone)]
pub(crate) struct Quality {
    /// "1080p", or "Direct" when the picture does not say.
    pub name: String,
    pub source: LiveTvSource,
    /// Verified ClearKey for a CENC DASH stream, empty for clear/HLS streams.
    pub decryption_key: String,
    /// Source family when a channel is served by both the beIN MENA feeds and
    /// YacineTV: "YacineTV" or "beIN MENA". Empty for single-source channels.
    pub group: String,
    /// True for the qualities of the source recommended to the viewer.
    pub recommended: bool,
}

const ANALYSIS: Duration = Duration::from_secs(16);
const ANALYSIS_LIFETIME: Duration = Duration::from_secs(10 * 60);

enum PictureResult {
    Playable { heights: Vec<u32>, decryption_key: String },
    /// Protected by a DRM scheme we cannot decrypt: never offer it.
    Blocked,
}

fn dash_heights(body: &str) -> Vec<u32> {
    let mut heights = Vec::new();
    for tag in body.split('<').skip(1).filter_map(|rest| rest.split('>').next()) {
        let name = tag.split_whitespace().next().unwrap_or_default();
        let is_size_carrier = name.eq_ignore_ascii_case("AdaptationSet")
            || name.eq_ignore_ascii_case("Representation");
        if !is_size_carrier {
            continue;
        }
        let width = tag_attribute(tag, "width").and_then(|value| value.parse::<u32>().ok());
        let height = tag_attribute(tag, "height").and_then(|value| value.parse::<u32>().ok());
        let measured = match (width, height) {
            (Some(width), Some(height)) if width > 0 && height > 0 => {
                crate::live::standard_height(width, height)
            }
            (None, Some(height)) if height > 0 => {
                crate::live::standard_height(height * 16 / 9, height)
            }
            (Some(width), None) if width > 0 => {
                crate::live::standard_height(width, width * 9 / 16)
            }
            _ => continue,
        };
        heights.push(measured);
    }
    heights.sort_unstable_by(|a, b| b.cmp(a));
    heights.dedup();
    heights
}

/// Heights sent by a source; none when it plays without saying.
async fn picture(
    http: &Arc<dyn HttpClient>,
    channel: &LiveTvChannel,
    source: &LiveTvSource,
) -> Result<PictureResult> {
    if unsupported_drm_url(&source.url) {
        return Ok(PictureResult::Blocked);
    }
    let headers = source_headers(channel, source);
    let stream = resolve_stream(http, &source.url, &headers).await?;
    if !stream.dash {
        let heights = crate::live::heights_of(&stream.url, &stream.headers).await?;
        return Ok(PictureResult::Playable {
            heights,
            decryption_key: String::new(),
        });
    }
    let pairs: Vec<(&str, &str)> = stream
        .headers
        .iter()
        .map(|(name, value)| (name.as_str(), value.as_str()))
        .collect();
    let list = http.get_with_headers(&stream.url, &pairs).await?;
    if list.status != 200 || !list.body.contains("<MPD") {
        bail!("HTTP {}", list.status);
    }
    let key = match dash_protection(&list.body) {
        DashProtection::Clear => String::new(),
        DashProtection::Cenc => {
            let key = effective_clear_key(channel, source);
            if key.is_empty() {
                return Ok(PictureResult::Blocked);
            }
            key
        }
        DashProtection::Unsupported => return Ok(PictureResult::Blocked),
    };
    Ok(PictureResult::Playable {
        heights: dash_heights(&list.body),
        decryption_key: key,
    })
}

fn is_qatar_bein_channel(channel: &LiveTvChannel) -> bool {
    if !channel.name.to_lowercase().contains("bein") {
        return false;
    }
    let origin = channel.origin.trim().to_ascii_lowercase();
    let iptv = channel.iptv_org_id.trim().to_ascii_lowercase();
    origin == "qa"
        || origin == "mena"
        || iptv.ends_with(".qa")
        || iptv.contains(".qa@")
        || channel.id.to_ascii_lowercase().starts_with("bein.")
}

fn yacine_marker_source(channel_id: &str) -> LiveTvSource {
    LiveTvSource {
        label: "YacineTV".to_string(),
        url: format!("yacine://channel/{channel_id}"),
        ua: String::new(),
        referer: String::new(),
        cookies: String::new(),
        clear_key_id: String::new(),
        clear_key_val: String::new(),
    }
}

#[cfg(test)]
fn with_yacine_source(
    mut sources: Vec<LiveTvSource>,
    marker: Option<LiveTvSource>,
) -> Vec<LiveTvSource> {
    if let Some(marker) = marker {
        if !sources.iter().any(|source| source.url.trim() == marker.url.trim()) {
            sources.push(marker);
        }
    }
    sources
}

fn crtv_official_channel_id(channel: &LiveTvChannel) -> Option<&'static str> {
    let raw = if !channel.iptv_org_id.trim().is_empty() {
        channel.iptv_org_id.as_str()
    } else {
        channel.id.as_str()
    };
    let base = raw
        .split('@')
        .next()
        .unwrap_or(raw)
        .trim()
        .to_ascii_lowercase();
    let base = base.strip_prefix("iptv:").unwrap_or(&base);
    match base {
        "crtv.cm" => Some("50004"),
        "crtvnews.cm" => Some("50005"),
        "crtvsportsandentertainment.cm" => Some("50006"),
        _ => None,
    }
}

fn crtv_marker_source(channel_id: &str) -> LiveTvSource {
    LiveTvSource {
        label: "CRTV Officiel".to_string(),
        url: format!("crtv://channel/{channel_id}"),
        ua: String::new(),
        referer: String::new(),
        cookies: String::new(),
        clear_key_id: String::new(),
        clear_key_val: String::new(),
    }
}

fn runtime_sources(channel: &LiveTvChannel) -> Vec<LiveTvSource> {
    let mut sources = channel.sources.clone();
    if let Some(id) = crtv_official_channel_id(channel) {
        let marker = crtv_marker_source(id);
        if !sources
            .iter()
            .any(|source| source.url.trim() == marker.url.trim())
        {
            sources.push(marker);
        }
    }
    sources
}

const YACINE_GROUP: &str = "YacineTV";
const MENA_GROUP: &str = "beIN MENA";

fn yacine_sources_of(channel: &LiveTvChannel) -> Vec<LiveTvSource> {
    channel
        .sources
        .iter()
        .filter(|source| crate::live::yacine_channel_id(&source.url).is_some())
        .cloned()
        .collect()
}

fn mena_sources_of(channel: &LiveTvChannel) -> Vec<LiveTvSource> {
    channel
        .sources
        .iter()
        .filter(|source| crate::live::yacine_channel_id(&source.url).is_none())
        .cloned()
        .collect()
}

fn labeled(mut qualities: Vec<Quality>, group: &str, recommended: bool) -> Vec<Quality> {
    for quality in &mut qualities {
        quality.group = group.to_string();
        quality.recommended = recommended;
    }
    qualities
}

/// Both sources of a beIN Qatar channel. The legacy MENA feeds are the
/// reference when they answer and their qualities come first; YacineTV
/// follows. When the MENA feeds do not answer, YacineTV is put forward and
/// marked as the recommended source.
fn combine_bein_sources(
    yacine: Vec<(LiveTvSource, Vec<u32>, String)>,
    mena: Vec<(LiveTvSource, Vec<u32>, String)>,
) -> Vec<Quality> {
    let mut qualities = Vec::new();
    if !mena.is_empty() {
        qualities.extend(labeled(named(mena), MENA_GROUP, true));
        qualities.extend(labeled(named(yacine), YACINE_GROUP, false));
    } else if !yacine.is_empty() {
        qualities.extend(labeled(named(yacine), YACINE_GROUP, true));
    }
    qualities
}

async fn qatar_bein_qualities(
    http: &Arc<dyn HttpClient>,
    channel: &LiveTvChannel,
) -> Vec<Quality> {
    let mut yacine = yacine_sources_of(channel);
    let mena = mena_sources_of(channel);
    if yacine.is_empty() {
        if let Ok(Some(id)) = tokio::time::timeout(
            Duration::from_secs(6),
            crate::live::yacine_bein_channel_id(http, &channel.name),
        )
        .await
        {
            yacine.push(yacine_marker_source(&id));
        }
    }
    if yacine.is_empty() {
        let (found, fallback) = probe_sources(http, channel, mena).await;
        let qualities = if found.is_empty() {
            named(fallback)
        } else {
            named(found)
        };
        return labeled(qualities, MENA_GROUP, true);
    }
    let (yacine_probe, mena_probe) = futures::join!(
        probe_sources(http, channel, yacine),
        probe_sources(http, channel, mena),
    );
    combine_bein_sources(yacine_probe.0, mena_probe.0)
}

type Probed = (LiveTvSource, Vec<u32>, String);

async fn probe_sources(
    http: &Arc<dyn HttpClient>,
    channel: &LiveTvChannel,
    candidates: Vec<LiveTvSource>,
) -> (Vec<Probed>, Vec<Probed>) {
    let looks = candidates.iter().map(|source| async {
        tokio::time::timeout(ANALYSIS, picture(http, channel, source)).await
    });
    let answers = futures::future::join_all(looks).await;
    let mut found = Vec::new();
    let mut fallback = Vec::new();
    for (source, answer) in candidates.into_iter().zip(answers) {
        match answer {
            Ok(Ok(PictureResult::Playable {
                heights,
                decryption_key,
            })) => found.push((source, heights, decryption_key)),
            Ok(Ok(PictureResult::Blocked)) => {}
            Ok(Err(_)) | Err(_) => {
                // A connection that hesitates: the player will insist. Keep the
                // candidate key; resolve_play checks the manifest before using it.
                let key = effective_clear_key(channel, &source);
                fallback.push((source, Vec::new(), key));
            }
        }
    }
    (found, fallback)
}

/// What the viewer can choose for a channel: each picture once, best first,
/// from the sources that answer now. Two sources with the same picture are
/// both kept, the second for the day the first one stops. Clear sources come
/// before protected ones of the same height.
pub(crate) async fn qualities(
    http: &Arc<dyn HttpClient>,
    channel: &LiveTvChannel,
) -> Vec<Quality> {
    type Known = HashMap<String, (std::time::Instant, Vec<Quality>)>;
    static KNOWN: OnceLock<Mutex<Known>> = OnceLock::new();
    let known = KNOWN.get_or_init(Default::default);
    if let Ok(mut known) = known.lock() {
        known.retain(|_, (at, _)| at.elapsed() < ANALYSIS_LIFETIME);
        if let Some((_, found)) = known.get(&channel.id) {
            return found.clone();
        }
    }
    let result = if is_qatar_bein_channel(channel) {
        qatar_bein_qualities(http, channel).await
    } else {
        let (found, fallback) =
            probe_sources(http, channel, runtime_sources(channel)).await;
        if found.is_empty() {
            named(fallback)
        } else {
            named(found)
        }
    };
    if !result.is_empty() {
        if let Ok(mut known) = known.lock() {
            known.insert(
                channel.id.clone(),
                (std::time::Instant::now(), result.clone()),
            );
        }
    }
    result
}

fn named(found: Vec<(LiveTvSource, Vec<u32>, String)>) -> Vec<Quality> {
    let mut all: Vec<(u32, bool, LiveTvSource, String)> = Vec::new();
    for (source, heights, key) in found {
        let protected = !key.is_empty();
        if heights.is_empty() {
            all.push((0, protected, source, key));
            continue;
        }
        for height in heights {
            all.push((height, protected, source.clone(), key.clone()));
        }
    }
    all.sort_by(|left, right| {
        // Clear sources stay ahead of ClearKey-protected ones, then best first.
        left.1
            .cmp(&right.1)
            .then_with(|| right.0.cmp(&left.0))
    });
    let mut counts: HashMap<u32, usize> = HashMap::new();
    all.into_iter()
        .map(|(height, _, source, decryption_key)| {
            let count = counts.entry(height).or_default();
            *count += 1;
            let mut name =
                if height > 0 { format!("{height}p") } else { "Direct".to_string() };
            if *count > 1 {
                name = format!("{name} ({count})");
            }
            Quality {
                name,
                source,
                decryption_key,
                group: String::new(),
                recommended: false,
            }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn yacine_fallback_keeps_every_existing_source_and_adds_one_marker() {
        let source = |label: &str, url: &str| LiveTvSource {
            label: label.into(),
            url: url.into(),
            ua: String::new(),
            referer: String::new(),
            cookies: String::new(),
            clear_key_id: String::new(),
            clear_key_val: String::new(),
        };
        let existing = vec![
            source("FreeFlix HD", "https://old.example/hd.m3u8"),
            source("VIP 2", "https://old.example/vip.m3u8"),
        ];
        let marker = yacine_marker_source("8580808011866035670");
        let combined = with_yacine_source(existing.clone(), Some(marker.clone()));
        assert_eq!(combined.len(), 3);
        assert_eq!(combined[0].url, existing[0].url);
        assert_eq!(combined[1].url, existing[1].url);
        assert_eq!(combined[2].url, "yacine://channel/8580808011866035670");
        assert_eq!(combined[2].label, "YacineTV");
        assert_eq!(with_yacine_source(combined, Some(marker)).len(), 3);
    }

    #[test]
    fn yacine_fallback_scope_covers_all_qatar_bein_channels() {
        let channel = |id: &str, name: &str, origin: &str| LiveTvChannel {
            id: id.into(),
            name: name.into(),
            category: String::new(),
            logo: String::new(),
            origin: origin.into(),
            network: String::new(),
            network_logo: String::new(),
            ua: String::new(),
            referer: String::new(),
            epg_id: String::new(),
            iptv_org_id: String::new(),
            clear_key_id: String::new(),
            clear_key_val: String::new(),
            is_radio: false,
            sources: Vec::new(),
        };
        assert!(is_qatar_bein_channel(&channel("bein.sports.2", "beIN SPORTS 2", "qa")));
        assert!(is_qatar_bein_channel(&channel("bein.sports.max.2", "beIN SPORTS MAX 2", "qa")));
        assert!(is_qatar_bein_channel(&channel("beIN SPORTS XTRA 1", "beIN SPORTS XTRA 1", "qa")));
        assert!(is_qatar_bein_channel(&channel("beIN ENGLISH 1", "beIN ENGLISH 1", "qa")));
        assert!(!is_qatar_bein_channel(&channel("fr", "beIN Sports MAX 4 France", "fr")));
        assert!(!is_qatar_bein_channel(&channel("other", "France 24", "qa")));
    }

    #[test]
    fn crtv_channels_get_the_official_source() {
        let channel = |id: &str, iptv_org_id: &str| LiveTvChannel {
            id: id.into(),
            name: id.into(),
            category: String::new(),
            logo: String::new(),
            origin: "cm".into(),
            network: String::new(),
            network_logo: String::new(),
            ua: String::new(),
            referer: String::new(),
            epg_id: String::new(),
            iptv_org_id: iptv_org_id.into(),
            clear_key_id: String::new(),
            clear_key_val: String::new(),
            is_radio: false,
            sources: Vec::new(),
        };
        assert_eq!(
            crtv_official_channel_id(&channel("iptv:crtv.cm", "crtv.cm@SD")),
            Some("50004")
        );
        assert_eq!(
            crtv_official_channel_id(&channel("iptv:crtvnews.cm", "")),
            Some("50005")
        );
        assert_eq!(
            crtv_official_channel_id(&channel(
                "iptv:crtvsportsandentertainment.cm",
                "crtvsportsandentertainment.cm"
            )),
            Some("50006")
        );
        assert_eq!(crtv_official_channel_id(&channel("other", "other.cm")), None);
        let marker = crtv_marker_source("50004");
        assert_eq!(marker.url, "crtv://channel/50004");
        assert_eq!(marker.label, "CRTV Officiel");
    }

    #[tokio::test]
    #[ignore = "live: YacineTV fallback through qualities and resolve_stream"]
    async fn live_bein2_keeps_existing_and_plays_yacine_fallback() {
        let http: Arc<dyn HttpClient> = Arc::new(WreqHttpClient::new().unwrap());
        let existing = LiveTvSource {
            label: "VIP 2".into(),
            url: "https://127.0.0.1:9/old.m3u8".into(),
            ua: String::new(),
            referer: String::new(),
            cookies: String::new(),
            clear_key_id: String::new(),
            clear_key_val: String::new(),
        };
        let channel = LiveTvChannel {
            id: "smoke.yacine.bein.2".into(),
            name: "beIN SPORTS 2".into(),
            category: String::new(),
            logo: String::new(),
            origin: "qa".into(),
            network: String::new(),
            network_logo: String::new(),
            ua: String::new(),
            referer: String::new(),
            epg_id: String::new(),
            iptv_org_id: "beINSports2.qa".into(),
            clear_key_id: String::new(),
            clear_key_val: String::new(),
            is_radio: false,
            sources: vec![existing.clone()],
        };
        let found = qualities(&http, &channel).await;
        assert_eq!(channel.sources.len(), 1);
        assert_eq!(channel.sources[0].url, existing.url);
        let yacine = found
            .iter()
            .find(|quality| quality.source.url.starts_with("yacine://channel/"))
            .expect("YacineTV fallback quality");
        assert_eq!(yacine.source.label, "YacineTV");
        let resolved = resolve_stream(
            &http,
            &yacine.source.url,
            &source_headers(&channel, &yacine.source),
        )
        .await
        .expect("YacineTV channel stream");
        let pairs: Vec<(&str, &str)> = resolved
            .headers
            .iter()
            .map(|(name, value)| (name.as_str(), value.as_str()))
            .collect();
        let playlist = http
            .get_with_headers(&resolved.url, &pairs)
            .await
            .expect("YacineTV playlist");
        assert_eq!(playlist.status, 200);
        assert!(playlist.body.contains("#EXTM3U"));
    }

    #[test]
    fn adding_the_yacine_marker_keeps_existing_sources() {
        let source = |label: &str, url: &str| LiveTvSource {
            label: label.into(),
            url: url.into(),
            ua: String::new(),
            referer: String::new(),
            cookies: String::new(),
            clear_key_id: String::new(),
            clear_key_val: String::new(),
        };
        let existing = vec![source("VIP 2", "https://example.test/vip")];
        let combined = with_yacine_source(existing, Some(yacine_marker_source("123")));
        assert_eq!(combined.len(), 2);
        assert_eq!(combined[1].url, "yacine://channel/123");
    }

    #[test]
    fn a_channel_of_the_guide_finds_its_catalogue_name() {
        let keys = |label: &str| guide_channel_keys(label);
        assert_eq!(
            keys("beIN Sports 1 (France)"),
            ["bein sports 1 france", "bein sports 1 fr"]
        );
        assert_eq!(
            keys("beIN Sports MAX 4 (France)"),
            ["bein sports max 4 france", "bein sports max 4 fr"]
        );
        assert_eq!(keys("beIN Sports 1 (Moyen-Orient)"), ["bein sports 1"]);
        assert_eq!(keys("beIN Sports 1 (Middle East)"), ["bein sports 1"]);
        assert_eq!(keys("beIN Sports 1 (Moyen Orient)"), ["bein sports 1"]);
        assert_eq!(keys("beIN Sports (Moyen-Orient)"), ["bein sports qatar", "bein sports"]);
        assert_eq!(
            keys("beIN Sports EN 2 (Moyen-Orient)"),
            ["bein sports english 2"]
        );
        assert_eq!(
            keys("beIN Sports FR 1 (Moyen-Orient)"),
            ["bein sports 1 france", "bein sports 1 fr", "bein sports fr 1"]
        );
        assert_eq!(keys("beIN Sports XTRA 7 (Moyen-Orient)"), ["bein sports xtra 7"]);
        assert_eq!(keys("beIN 4K (Moyen-Orient)"), ["bein 4k"]);
        assert_eq!(
            keys("beIN SPORTS 4K HDR (Moyen-Orient)"),
            ["bein sports 4k hdr", "bein 4k"]
        );
        assert_eq!(
            keys("beIN Sports MAX 1 (Moyen-Orient)"),
            ["bein sports max 1"]
        );
        assert_eq!(
            keys("beIN Sports 1 AFC (Moyen-Orient)"),
            ["bein sports 1 afc", "bein sports afc 1"]
        );
        assert_eq!(
            keys("beIN Sports AFC (Moyen-Orient)"),
            ["bein sports afc"]
        );
        assert_eq!(
            keys("beIN Sports NBA (Moyen-Orient)"),
            ["bein sports nba", "bein nba"]
        );
        assert_eq!(
            keys("beIN Sports EN 1 (Moyen-Orient)"),
            ["bein sports english 1"]
        );
        // English labels must never produce a French key.
        for label in [
            "beIN Sports EN 1 (Moyen-Orient)",
            "beIN Sports EN 2 (Middle East)",
        ] {
            assert!(keys(label).iter().all(|key| {
                !key.contains("france")
                    && !key.contains(" fr")
                    && !key.contains("fr ")
            }));
        }
    }

    #[test]
    fn an_english_feed_takes_the_qatar_english_channel_only() {
        let label = "beIN Sports EN 1 (Moyen-Orient)";
        let accepts = |name: &str, id: &str, origin: &str, key: &str| {
            guide_channel_accepts(label, name, id, origin, key)
        };
        // The Qatar English feed the guide means.
        assert!(accepts(
            "beIN Sports English 1",
            "iptv:beinsportsenglish1.qa",
            "qa",
            "bein sports english 1"
        ));
        // "beIN ENGLISH 1/2" is another catalogue entry with no usable
        // stream: it must not replace the Qatar English feed.
        assert!(!accepts(
            "beIN ENGLISH 1",
            "beIN ENGLISH 1",
            "qa",
            "bein english 1"
        ));
        assert!(!accepts(
            "beIN ENGLISH 1",
            "beIN ENGLISH 1",
            "qa",
            "bein sports english 1"
        ));
        // The Australian channel using the id beIN SPORTS EN 1.
        assert!(!accepts(
            "beIN SPORTS AU 3",
            "beIN SPORTS EN 1",
            "au",
            "bein sports en 1"
        ));
        // French channels must never answer an English label.
        assert!(!accepts(
            "beIN SPORTS 1 France",
            "beIN Sports 1 France",
            "fr",
            "bein sports 1 france"
        ));
        assert!(!accepts(
            "beIN Sports 1 France",
            "beIN Sports 1 France",
            "fr",
            "bein english 1"
        ));
        // FR n keeps the French feed and the Qatar main guide keeps Qatar.
        assert!(guide_channel_accepts(
            "beIN Sports FR 1 (Moyen-Orient)",
            "beIN SPORTS 1 France",
            "beIN Sports 1 France",
            "fr",
            "bein sports 1 france"
        ));
        assert!(guide_channel_keys("beIN Sports FR 1 (Moyen-Orient)")
            .iter()
            .all(|key| !key.contains("english") && key != "bein sports 1"));
        assert!(guide_channel_accepts(
            "beIN Sports 1 (Moyen-Orient)",
            "beIN SPORTS 1",
            "bein.sports.1",
            "qa",
            "bein sports 1"
        ));
    }

    fn guide_test_channel(id: &str, name: &str, origin: &str) -> LiveTvChannel {
        LiveTvChannel {
            id: id.into(),
            name: name.into(),
            category: String::new(),
            logo: String::new(),
            origin: origin.into(),
            network: String::new(),
            network_logo: String::new(),
            ua: String::new(),
            referer: String::new(),
            epg_id: String::new(),
            iptv_org_id: String::new(),
            clear_key_id: String::new(),
            clear_key_val: String::new(),
            is_radio: false,
            sources: Vec::new(),
        }
    }

    fn guide_test_catalogue(channels: Vec<LiveTvChannel>) -> LiveTvCatalogue {
        LiveTvCatalogue {
            updated: String::new(),
            updated_at: 0,
            revision: 0,
            categories: Vec::new(),
            network_order: Vec::new(),
            country_order: Vec::new(),
            channels,
        }
    }

    #[test]
    fn match_channels_are_found_by_exact_id_only() {
        let catalogue = guide_test_catalogue(vec![
            guide_test_channel("bein.sports.1", "beIN Sports 1", "qa"),
            // Same name as the other channel, but another id: it must never
            // answer in its place.
            guide_test_channel("other", "bein.sports.1", "fr"),
            guide_test_channel("third", "Channel Three", "us"),
        ]);
        let found = channels_by_id(
            &catalogue,
            &[
                " bein.sports.1 ".into(),
                "missing".into(),
                "".into(),
                "other".into(),
                "bein.sports.1".into(),
            ],
        );
        let ids: Vec<&str> = found.iter().map(|channel| channel.id.as_str()).collect();
        assert_eq!(ids, ["bein.sports.1", "other"]);
    }

    #[test]
    fn guide_labels_select_only_their_own_feeds() {
        let catalogue = guide_test_catalogue(vec![
            guide_test_channel("bein.sports.1", "beIN SPORTS 1", "qa"),
            guide_test_channel("wrong-qa", "beIN SPORTS 1", "fr"),
            guide_test_channel("bein.sports.1.fr", "beIN Sports 1 France", "fr"),
            guide_test_channel("wrong-fr", "beIN Sports 1 France", "qa"),
            guide_test_channel("beIN ENGLISH 1", "beIN ENGLISH 1", "qa"),
            guide_test_channel("bein.sports.english.1", "beIN Sports English 1", "qa"),
            guide_test_channel("beIN SPORTS EN 1", "beIN Sports English 1", "au"),
            guide_test_channel("other", "beIN Sports 2", "qa"),
        ]);
        let labels: Vec<String> = [
            "beIN Sports 1 (France)",
            "beIN Sports 1 (Moyen-Orient)",
            "beIN Sports EN 1 (Moyen-Orient)",
            "beIN Sports FR 1 (Moyen-Orient)",
            "beIN Sports 99 (France)",
        ]
        .iter()
        .map(|label| label.to_string())
        .collect();
        let found = guide_channels_in(&catalogue, &labels);
        assert_eq!(found.len(), labels.len());
        let ids = |index: usize| -> Vec<&str> {
            found[index]
                .1
                .iter()
                .map(|channel| channel.id.as_str())
                .collect()
        };
        assert_eq!(found[0].0, labels[0]);
        assert_eq!(ids(0), ["bein.sports.1.fr"]);
        assert_eq!(ids(1), ["bein.sports.1"]);
        assert_eq!(ids(2), ["bein.sports.english.1"]);
        assert_eq!(ids(3), ["bein.sports.1.fr"]);
        assert!(ids(4).is_empty());
    }

    #[test]
    fn a_channel_offers_pictures_and_not_sources() {
        let source = |label: &str| LiveTvSource {
            label: label.into(),
            url: format!("https://a.b/{label}"),
            ua: String::new(),
            referer: String::new(),
            cookies: String::new(),
            clear_key_id: String::new(),
            clear_key_val: String::new(),
        };
        let found = named(vec![
            (source("Server A"), vec![720, 360], String::new()),
            (source("Server B"), vec![], String::new()),
            (source("Server C"), vec![1080], String::new()),
            (source("Server D"), vec![720], String::new()),
        ]);
        let names: Vec<_> =
            found.iter().map(|one| (one.name.as_str(), one.source.label.as_str())).collect();
        assert_eq!(
            names,
            [
                ("1080p", "Server C"),
                ("720p", "Server A"),
                ("720p (2)", "Server D"),
                ("360p", "Server A"),
                ("Direct", "Server B"),
            ]
        );
    }

    #[test]
    fn bein_qatar_lists_both_sources_with_the_working_one_recommended() {
        let source = |label: &str, url: &str| LiveTvSource {
            label: label.into(),
            url: url.into(),
            ua: String::new(),
            referer: String::new(),
            cookies: String::new(),
            clear_key_id: String::new(),
            clear_key_val: String::new(),
        };
        let yacine = || {
            vec![(
                source("YacineTV", "yacine://channel/1"),
                vec![720, 360],
                String::new(),
            )]
        };
        let mena = || {
            vec![
                (
                    source("FreeFlix FHD", "https://a.test/hd"),
                    vec![1080],
                    String::new(),
                ),
                (
                    source("FreeFlix SD", "https://a.test/sd"),
                    vec![480],
                    String::new(),
                ),
            ]
        };
        let both = combine_bein_sources(yacine(), mena());
        let labels: Vec<_> = both
            .iter()
            .map(|one| {
                (
                    one.name.as_str(),
                    one.source.label.as_str(),
                    one.group.as_str(),
                    one.recommended,
                )
            })
            .collect();
        assert_eq!(
            labels,
            [
                ("1080p", "FreeFlix FHD", "beIN MENA", true),
                ("480p", "FreeFlix SD", "beIN MENA", true),
                ("720p", "YacineTV", "YacineTV", false),
                ("360p", "YacineTV", "YacineTV", false),
            ]
        );
        // The MENA feeds did not answer: YacineTV becomes recommended.
        let yacine_only = combine_bein_sources(yacine(), Vec::new());
        let labels: Vec<_> = yacine_only
            .iter()
            .map(|one| (one.name.as_str(), one.group.as_str(), one.recommended))
            .collect();
        assert_eq!(
            labels,
            [
                ("720p", "YacineTV", true),
                ("360p", "YacineTV", true),
            ]
        );
        // YacineTV did not answer: the MENA feed stays recommended.
        let mena_only = combine_bein_sources(Vec::new(), mena());
        let labels: Vec<_> = mena_only
            .iter()
            .map(|one| (one.name.as_str(), one.group.as_str(), one.recommended))
            .collect();
        assert_eq!(
            labels,
            [
                ("1080p", "beIN MENA", true),
                ("480p", "beIN MENA", true),
            ]
        );
        // The same picture from both sources is kept once per source.
        let same = combine_bein_sources(
            vec![(
                source("YacineTV", "yacine://channel/1"),
                vec![720],
                String::new(),
            )],
            vec![(
                source("FreeFlix HD", "https://a.test/hd"),
                vec![720],
                String::new(),
            )],
        );
        let labels: Vec<_> = same
            .iter()
            .map(|one| (one.name.as_str(), one.group.as_str(), one.recommended))
            .collect();
        assert_eq!(
            labels,
            [
                ("720p", "beIN MENA", true),
                ("720p", "YacineTV", false),
            ]
        );
    }

    #[test]
    fn bein_qatar_sources_are_split_between_yacine_and_mena() {
        let source = |label: &str, url: &str| LiveTvSource {
            label: label.into(),
            url: url.into(),
            ua: String::new(),
            referer: String::new(),
            cookies: String::new(),
            clear_key_id: String::new(),
            clear_key_val: String::new(),
        };
        let channel = LiveTvChannel {
            id: "bein.sports.1".into(),
            name: "beIN SPORTS 1".into(),
            category: String::new(),
            logo: String::new(),
            origin: "qa".into(),
            network: String::new(),
            network_logo: String::new(),
            ua: String::new(),
            referer: String::new(),
            epg_id: String::new(),
            iptv_org_id: String::new(),
            clear_key_id: String::new(),
            clear_key_val: String::new(),
            is_radio: false,
            sources: vec![
                source("FreeFlix FHD", "https://a.test/hd"),
                source("YacineTV", "yacine://channel/12"),
            ],
        };
        let yacine = yacine_sources_of(&channel);
        let mena = mena_sources_of(&channel);
        assert_eq!(yacine.len(), 1);
        assert_eq!(mena.len(), 1);
        assert_eq!(yacine[0].label, "YacineTV");
        assert_eq!(mena[0].label, "FreeFlix FHD");
    }

    #[test]
    fn shared_links_are_hidden_on_both_sides_and_repeated_links_kept_once() {
        let source = |url: &str| LiveTvSource {
            label: "Server".into(),
            url: url.into(),
            ua: String::new(),
            referer: String::new(),
            cookies: String::new(),
            clear_key_id: String::new(),
            clear_key_val: String::new(),
        };
        let channel = |id: &str, iptv_org_id: &str, urls: &[&str]| LiveTvChannel {
            id: id.into(),
            name: id.into(),
            category: String::new(),
            logo: String::new(),
            origin: String::new(),
            network: String::new(),
            network_logo: String::new(),
            ua: String::new(),
            referer: String::new(),
            epg_id: String::new(),
            iptv_org_id: iptv_org_id.into(),
            clear_key_id: String::new(),
            clear_key_val: String::new(),
            is_radio: false,
            sources: urls.iter().map(|url| source(url)).collect(),
        };
        let mut catalogue = LiveTvCatalogue {
            updated: String::new(),
            updated_at: 0,
            revision: 0,
            categories: Vec::new(),
            network_order: Vec::new(),
            country_order: Vec::new(),
            channels: vec![
                channel(
                    "one.fr",
                    "one.fr",
                    &[
                        "https://shared.example/live.m3u8",
                        "https://same.example/a.m3u8",
                        "https://repeated.example/c.m3u8",
                        "https://repeated.example/c.m3u8",
                    ],
                ),
                channel("two.fr", "two.fr", &["https://shared.example/live.m3u8", "https://only-two.example/b.m3u8"]),
                channel("three.fr", "three.fr", &["https://same.example/a.m3u8"]),
            ],
        };
        drop_shared_sources(&mut catalogue);
        assert_eq!(catalogue.channels.len(), 2, "channels left without a stream disappear");
        let one = catalogue.channels.iter().find(|c| c.id == "one.fr").unwrap();
        assert_eq!(one.sources.len(), 1);
        assert_eq!(one.sources[0].url, "https://repeated.example/c.m3u8");
        let two = catalogue.channels.iter().find(|c| c.id == "two.fr").unwrap();
        assert_eq!(two.sources.len(), 1);
        assert_eq!(two.sources[0].url, "https://only-two.example/b.m3u8");
        assert!(catalogue.channels.iter().all(|c| c.id != "three.fr"));
    }

    #[test]
    fn only_verified_bein_sources_survive_for_their_channel() {
        let source = |label: &str, url: &str| LiveTvSource {
            label: label.into(),
            url: url.into(),
            ua: String::new(),
            referer: String::new(),
            cookies: String::new(),
            clear_key_id: String::new(),
            clear_key_val: String::new(),
        };
        let two = vec![
            source(
                "VIP 2",
                "Rget@https://wideiptv.top/player/beINAR2|h.User-Agent=Example",
            ),
            source("VIP 2 wrong", "Rget@https://wideiptv.top/player/beINAR3"),
            source(
                "FreeFlix SD",
                "https://redperch.space/dramacardinalv2.php?id=beinsport2_dl",
            ),
            source("other", "https://other.example/live.m3u8"),
        ];
        let kept = verified_sources_for_channel("bein.sports.2", &two);
        assert_eq!(kept.len(), 1);
        assert_eq!(kept[0].label, "VIP 2");

        let three = vec![
            source(
                "Reezn SD",
                "https://redperch.space/dramacardinalv2.php?id=beinsport3_dl",
            ),
            source(
                "VIP 2",
                "Rget@https://wideiptv.top/player/beINAR3|h.User-Agent=Example",
            ),
            source(
                "Reezn FHD",
                "https://redperch.space/dramacardinalv2.php?id=beinsport3_4k",
            ),
        ];
        let kept = verified_sources_for_channel("bein.sports.3", &three);
        assert_eq!(kept.len(), 2);
        assert!(verified_sources_for_channel("bein.sports.6", &three).is_empty());
        assert!(verified_sources_for_channel("bein.sports.9", &three).is_empty());
    }

    #[test]
    fn shared_link_filter_is_idempotent_and_handles_empty_sources() {
        let source = |url: &str| LiveTvSource {
            label: "Server".into(),
            url: url.into(),
            ua: String::new(),
            referer: String::new(),
            cookies: String::new(),
            clear_key_id: String::new(),
            clear_key_val: String::new(),
        };
        let channel = |id: &str, urls: &[&str]| LiveTvChannel {
            id: id.into(),
            name: id.into(),
            category: String::new(),
            logo: String::new(),
            origin: String::new(),
            network: String::new(),
            network_logo: String::new(),
            ua: String::new(),
            referer: String::new(),
            epg_id: String::new(),
            iptv_org_id: String::new(),
            clear_key_id: String::new(),
            clear_key_val: String::new(),
            is_radio: false,
            sources: urls.iter().map(|url| source(url)).collect(),
        };
        let mut catalogue = LiveTvCatalogue {
            updated: String::new(),
            updated_at: 0,
            revision: 0,
            categories: Vec::new(),
            network_order: Vec::new(),
            country_order: Vec::new(),
            channels: vec![
                channel(
                    "a",
                    &[
                        " https://dup.example/live.m3u8 ",
                        "https://dup.example/live.m3u8",
                        "https://a.example/live.m3u8",
                    ],
                ),
                channel("b", &["https://dup.example/live.m3u8"]),
                channel("empty", &["", "   "]),
                channel(
                    "c",
                    &[
                        "https://c.example/live.m3u8",
                        "https://c.example/live.m3u8",
                    ],
                ),
            ],
        };
        drop_shared_sources(&mut catalogue);
        let snapshot = serde_json::to_string(&catalogue).unwrap();
        assert_eq!(catalogue.channels.len(), 2);
        let a = catalogue.channels.iter().find(|c| c.id == "a").unwrap();
        assert_eq!(a.sources.len(), 1);
        assert_eq!(a.sources[0].url, "https://a.example/live.m3u8");
        let c = catalogue.channels.iter().find(|c| c.id == "c").unwrap();
        assert_eq!(c.sources.len(), 1);
        assert_eq!(c.sources[0].url, "https://c.example/live.m3u8");
        drop_shared_sources(&mut catalogue);
        assert_eq!(serde_json::to_string(&catalogue).unwrap(), snapshot);
    }

    #[test]
    fn parses_clear_keys_from_hex_and_base64() {
        let hex_key = "00112233445566778899aabbccddeeff";
        assert_eq!(parse_clear_key(hex_key), hex_key);
        assert_eq!(parse_clear_key(" 00112233445566778899AABBCCDDEEFF "), hex_key);
        let base64_key = base64::engine::general_purpose::STANDARD
            .encode(hex_to_bytes(hex_key));
        assert_eq!(parse_clear_key(&base64_key), hex_key);
        assert_eq!(parse_clear_key(base64_key.trim_end_matches('=')), hex_key);
        assert_eq!(parse_clear_key("abc"), "");
        assert_eq!(parse_clear_key("00112233445566778899aabbccddeef"), "");
        assert_eq!(parse_clear_key(""), "");
    }

    fn hex_to_bytes(value: &str) -> Vec<u8> {
        (0..value.len())
            .step_by(2)
            .map(|index| u8::from_str_radix(&value[index..index + 2], 16).unwrap())
            .collect()
    }

    #[test]
    fn clear_key_prefers_source_then_channel() {
        let mut channel = LiveTvChannel {
            id: "a".into(),
            name: "A".into(),
            category: String::new(),
            logo: String::new(),
            origin: String::new(),
            network: String::new(),
            network_logo: String::new(),
            ua: String::new(),
            referer: String::new(),
            epg_id: String::new(),
            iptv_org_id: String::new(),
            clear_key_id: String::new(),
            clear_key_val: "00112233445566778899aabbccddeeff".into(),
            is_radio: false,
            sources: Vec::new(),
        };
        let mut source = LiveTvSource {
            label: "HD".into(),
            url: "https://example/stream.mpd".into(),
            ua: String::new(),
            referer: String::new(),
            cookies: String::new(),
            clear_key_id: String::new(),
            clear_key_val: "ffeeddccbbaa99887766554433221100".into(),
        };
        let global = "a1b2c3d4e5f60718293a4b5c6d7e8f90";
        assert_eq!(
            effective_clear_key_with(&channel, &source, global),
            "ffeeddccbbaa99887766554433221100"
        );
        source.clear_key_val.clear();
        assert_eq!(
            effective_clear_key_with(&channel, &source, global),
            "00112233445566778899aabbccddeeff"
        );
        source.clear_key_val = "broken".into();
        assert_eq!(
            effective_clear_key_with(&channel, &source, global),
            "00112233445566778899aabbccddeeff"
        );
        channel.clear_key_val.clear();
        assert_eq!(effective_clear_key_with(&channel, &source, global), global);
        assert_eq!(
            effective_clear_key_with(&channel, &source, "invalid"),
            ""
        );
    }

    #[test]
    fn classifies_dash_protection_and_ignores_other_cenc_mentions() {
        let clear = r#"<MPD><Period><AdaptationSet mimeType="video/mp4"></AdaptationSet></Period></MPD>"#;
        assert_eq!(dash_protection(clear), DashProtection::Clear);
        let cenc = r#"<MPD><ContentProtection schemeIdUri="urn:mpeg:dash:mp4protection:2011" value="cenc" cenc:default_KID="00112233-4455-6677-8899-AABBCCDDEEFF"/></MPD>"#;
        assert_eq!(dash_protection(cenc), DashProtection::Cenc);
        let cbcs = r#"<MPD><ContentProtection schemeIdUri="urn:mpeg:dash:mp4protection:2011" value="cbcs"/></MPD>"#;
        assert_eq!(dash_protection(cbcs), DashProtection::Unsupported);
        let widevine_only = r#"<MPD><ContentProtection schemeIdUri="urn:uuid:edef8ba9-79d6-4ace-a3c8-27dcd51d21ed"/></MPD>"#;
        assert_eq!(dash_protection(widevine_only), DashProtection::Unsupported);
    }

    #[test]
    fn reads_dash_sizes_in_any_attribute_order() {
        let body = r#"<MPD>
            <Period><AdaptationSet mimeType="video/mp4">
                <Representation id="hd" height="720" width="1280"/>
                <Representation id="wide" bandwidth="1" width="1920" height="800"/>
                <Representation id="tall" height="1080"/>
                <Representation id="width-only" width="1280"/>
                <Representation id="audio"><AudioChannelConfiguration/></Representation>
            </AdaptationSet></Period>
        </MPD>"#;
        assert_eq!(dash_heights(body), [1080, 720]);
    }

    #[test]
    fn decodes_rezn_econfig_player_configuration() {
        let encoded = "WTIxWFdhR0pXT1RGamJYaG1ZbTA1ZDAxdVFXbFBhVXB2WkVoU2QyTjZiM1pNTWxZMFdWY3hkdz09WlhsWEtlbVJJU214WlZ6Rm1aRmhLYzBscWIybGhTRkl3WTBoTk5reDVPV3hsUjBaMFkwZDRiQT09WWtkWFZkV1JIVm5wa1F6bHpZVmhhYkV3eWJIVmFSMVkwVEcwd2VtUlVaeTlsUkRCNFNXNHdQUT09VEc1WFNiR016VVhaaVIyd3lXbE01Y0dKdFVteGxRelYwVFROVk5GQXpaemxOVTBselNXNU9NQT09";
        let body = format!("<html><script>window._econfig='{encoded}';</script></html>");
        assert_eq!(
            next_target(&body, "https://reportswop.net/e/test").as_deref(),
            Some("https://example.test/live/index.m3u8?x=1")
        );
    }

    #[test]
    fn clear_sources_come_before_protected_ones() {
        let source = |label: &str| LiveTvSource {
            label: label.into(),
            url: "https://a.b/stream.mpd".into(),
            ua: String::new(),
            referer: String::new(),
            cookies: String::new(),
            clear_key_id: String::new(),
            clear_key_val: String::new(),
        };
        let found = named(vec![
            (source("ClearKey"), vec![1080], "00112233445566778899aabbccddeeff".into()),
            (source("Clair"), vec![720], String::new()),
        ]);
        assert_eq!(found[0].source.label, "Clair");
        assert_eq!(found[0].name, "720p");
        assert_eq!(found[1].source.label, "ClearKey");
        assert_eq!(found[1].name, "1080p");
    }

    #[tokio::test]
    #[ignore = "live: what a few channels really send"]
    async fn live_pictures_of_some_channels() {
        let http: Arc<dyn HttpClient> = Arc::new(WreqHttpClient::new().unwrap());
        let all = catalogue(true).await.unwrap();
        for wanted in ["France 24", "Euronews", "Arte", "TV5", "NHK World", "DW English"] {
            let Some(channel) = all
                .channels
                .iter()
                .find(|one| one.name.to_lowercase().contains(&wanted.to_lowercase()))
            else {
                println!("PIC {wanted}: absent");
                continue;
            };
            let started = std::time::Instant::now();
            let found = qualities(&http, channel).await;
            let names: Vec<_> = found.iter().map(|one| one.name.as_str()).collect();
            println!(
                "PIC {} ({} sources): {names:?} en {:.1?}",
                channel.name,
                channel.sources.len(),
                started.elapsed()
            );
        }
    }

    #[test]
    fn signature_matches_the_known_vector() {
        assert_eq!(
            request_signature(
                "POST",
                "/api/v3/app/live/get_channels_db.php",
                1798112444,
                "{}",
            ),
            "f699a4fe5afa813466d73ee4b0046f461d8aed31c4c62a8c69aebc9a66ae4357"
        );
    }

    #[test]
    fn decodes_channel_fields_and_keeps_empty_ones() {
        assert_eq!(decode_field("cardinal@rcWE="), "qa");
        assert_eq!(decode_field(""), "");
        assert_eq!(decode_field("plain"), "plain");
        assert_eq!(decode_field("cardinal@r"), "");
    }

    #[test]
    fn wrapper_headers_are_percent_decoded() {
        let (url, headers, _) = parse_wrapped(
            "Rget@https://wideiptv.top/player/beINAR|h.User-Agent=Mozilla%2F5.0%20X|h.Referer=https%3A%2F%2Fwideiptv.top%2F",
        );
        assert_eq!(url, "https://wideiptv.top/player/beINAR");
        assert_eq!(
            headers[0],
            ("User-Agent".to_string(), "Mozilla/5.0 X".to_string())
        );
        assert_eq!(
            headers[1],
            ("Referer".to_string(), "https://wideiptv.top/".to_string())
        );
    }

    #[test]
    fn source_headers_fall_back_to_the_channel() {
        let channel = LiveTvChannel {
            id: "a".into(),
            name: "A".into(),
            category: String::new(),
            logo: String::new(),
            origin: String::new(),
            network: String::new(),
            network_logo: String::new(),
            ua: "okhttp/4.12.0".into(),
            referer: "https://channel.example/".into(),
            epg_id: String::new(),
            iptv_org_id: String::new(),
            clear_key_id: String::new(),
            clear_key_val: String::new(),
            is_radio: false,
            sources: Vec::new(),
        };
        let source = LiveTvSource {
            label: "HD".into(),
            url: "https://example/stream".into(),
            ua: String::new(),
            referer: String::new(),
            cookies: "a=b".into(),
            clear_key_id: String::new(),
            clear_key_val: String::new(),
        };
        let headers = source_headers(&channel, &source);
        assert_eq!(headers[0].0, "User-Agent");
        assert_eq!(headers[0].1, "okhttp/4.12.0");
        assert_eq!(headers[1].1, "https://channel.example/");
        assert_eq!(headers[2].0, "Cookie");
        let merged = merge_headers(&headers, &[("user-agent".into(), "wrapped-ua".into())]);
        assert_eq!(merged.len(), 3);
        assert_eq!(merged[0].1, "wrapped-ua");
    }

    #[test]
    fn extracts_json_and_escaped_html_streams() {
        let json = r#"{"url":"http://31.43.191.154:8008/hls/index.m3u8","live":true,"format":"hls","name":"BEIN"}"#;
        assert_eq!(
            next_target(json, "https://geil.to/live/resolve").as_deref(),
            Some("http://31.43.191.154:8008/hls/index.m3u8")
        );
        let html = r#"<script>var config = { streamUrl: "https:\/\/cdn.hdm1.net\/beINAR\/index.m3u8?token=abc\u0026x=1" }</script>"#;
        assert_eq!(
            next_target(html, "https://wideiptv.top/player/beINAR").as_deref(),
            Some("https://cdn.hdm1.net/beINAR/index.m3u8?token=abc&x=1")
        );
    }

    #[test]
    fn parses_catalogue_and_filters_hidden_and_adult_channels() {
        let encode = |text: &str| {
            format!(
                "cardinal@r{}",
                base64::engine::general_purpose::STANDARD.encode(text)
            )
        };
        let root: Value = serde_json::from_str(&format!(
            r#"{{
                "success": true,
                "data": {{
                    "meta": {{"updated":"2026-12-24T00:00:00Z","updated_at":123,"revision":7,
                              "network_order":["B","A","Missing"],"country_order":["qa","Missing"]}},
                    "channels": [
                        {{"id":"{}","name":"{}","category":"{}","logo":"","origin":"{}","network":"{}",
                          "network_logo":"","ua":"","referer":"","epg_id":"","iptv_org_id":"",
                          "clearKeyId":"","clearKeyVal":"","isHidden":false,"isAdult":false,"isRadio":false,
                          "sources":[{{"label":"{}","url":"{}","ua":"","referer":"","clearKeyId":"",
                                      "clearKeyVal":"","cookies":""}}]}},
                        {{"id":"{}","name":"{}","category":"News","logo":"","origin":"fr","network":"A",
                          "network_logo":"","ua":"","referer":"","epg_id":"","iptv_org_id":"",
                          "clearKeyId":"","clearKeyVal":"","isHidden":true,"isAdult":false,"isRadio":false,"sources":[]}},
                        {{"id":"{}","name":"{}","category":"Adult","logo":"","origin":"us","network":"A",
                          "network_logo":"","ua":"","referer":"","epg_id":"","iptv_org_id":"",
                          "clearKeyId":"","clearKeyVal":"","isHidden":false,"isAdult":true,"isRadio":false,"sources":[]}}
                    ]
                }}
            }}"#,
            encode("c1"), encode("One"), encode("News"), encode("qa"), encode("A"),
            encode("HD"), encode("https://example/one.m3u8"),
            encode("c2"), encode("Hidden"), encode("c3"), encode("Adult"),
        ))
        .unwrap();
        let catalogue = parse_catalogue(&root).unwrap();
        assert_eq!(catalogue.channels.len(), 1);
        assert_eq!(catalogue.channels[0].name, "One");
        assert_eq!(
            catalogue.channels[0].sources[0].url,
            "https://example/one.m3u8"
        );
        assert_eq!(catalogue.network_order, vec!["A"]);
        assert_eq!(catalogue.country_order, vec!["qa"]);
        assert_eq!(catalogue.categories, vec!["News"]);
    }

    #[test]
    fn displayed_channel_fields_carry_the_freeflix_brand() {
        assert_eq!(visible_brand("Reezn Live 1"), "FreeFlix Live 1");
        assert_eq!(visible_brand("rezn HD"), "FreeFlix HD");
        assert_eq!(visible_brand("RZN SD"), "FreeFlix SD");
        assert_eq!(visible_brand("beIN SPORTS 1"), "beIN SPORTS 1");
        let mut catalogue = LiveTvCatalogue {
            updated: String::new(),
            updated_at: 0,
            revision: 0,
            categories: vec!["reezntv.com".into()],
            network_order: vec!["Reezn Live".into()],
            country_order: Vec::new(),
            channels: vec![LiveTvChannel {
                id: "one".into(),
                name: "Reezn Live 1".into(),
                category: "reezntv.com".into(),
                logo: String::new(),
                origin: String::new(),
                network: "Reezn Live".into(),
                network_logo: String::new(),
                ua: String::new(),
                referer: String::new(),
                epg_id: String::new(),
                iptv_org_id: String::new(),
                clear_key_id: String::new(),
                clear_key_val: String::new(),
                is_radio: false,
                sources: vec![LiveTvSource {
                    label: "REEZN HD".into(),
                    url: "https://example/one.m3u8".into(),
                    ua: String::new(),
                    referer: String::new(),
                    cookies: String::new(),
                    clear_key_id: String::new(),
                    clear_key_val: String::new(),
                }],
            }],
        };
        sanitize_catalogue(&mut catalogue);
        assert_eq!(catalogue.categories, vec!["FreeFlixtv.com"]);
        assert_eq!(catalogue.network_order, vec!["FreeFlix Live"]);
        assert_eq!(catalogue.channels[0].name, "FreeFlix Live 1");
        assert_eq!(catalogue.channels[0].category, "FreeFlixtv.com");
        assert_eq!(catalogue.channels[0].network, "FreeFlix Live");
        assert_eq!(catalogue.channels[0].sources[0].label, "FreeFlix HD");
        let shown = format!(
            "{} {} {} {}",
            catalogue.channels[0].name,
            catalogue.channels[0].category,
            catalogue.channels[0].network,
            catalogue.channels[0].sources[0].label
        );
        assert!(!shown.to_lowercase().contains("reezn"));
        assert!(!shown.to_lowercase().contains("rzn"));
    }

    #[tokio::test]
    #[ignore = "live: M6 ClearKey DASH playback resolution"]
    async fn live_m6_clearkey_play_option() {
        let detail = crate::api::media::open_media_inner(
            "FreeFlix Live".to_string(),
            "m6".to_string(),
        )
        .await
        .expect("M6 detail");
        println!(
            "M6 players: {:?}",
            detail
                .players
                .iter()
                .map(|player| (&player.name, &player.decryption_key, &player.url))
                .collect::<Vec<_>>()
        );
        let option = detail
            .players
            .iter()
            .find(|player| !player.decryption_key.is_empty())
            .expect("at least one CENC DASH option with a ClearKey")
            .clone();
        let stream = crate::api::media::resolve_play_inner(
            "FreeFlix Live".to_string(),
            option,
        )
        .await
        .expect("resolve M6 CENC stream");
        println!(
            "M6 stream key={} url={}",
            stream.decryption_key, stream.url
        );
        assert_eq!(stream.decryption_key.len(), 32);
        assert!(stream.decryption_key.chars().all(|c| c.is_ascii_hexdigit()));
        assert!(stream.url.to_ascii_lowercase().contains(".mpd"));
    }

    #[tokio::test]
    #[ignore = "live: rresolve@ page decoding"]
    async fn live_resolves_testy_rresolve() {
        let http: Arc<dyn HttpClient> = Arc::new(WreqHttpClient::new().unwrap());
        let all = catalogue(true).await.unwrap();
        let channel = all
            .channels
            .iter()
            .find(|channel| channel.name.eq_ignore_ascii_case("TESTYs"))
            .expect("channel TESTYs in cache");
        let source = channel
            .sources
            .iter()
            .find(|source| source.url.starts_with("rresolve@"))
            .expect("rresolve source on TESTYs");
        let headers = source_headers(channel, source);
        let resolved = resolve_stream(&http, &source.url, &headers).await.unwrap();
        println!("rresolve -> {} (dash={})", resolved.url, resolved.dash);
        assert!(!resolved.dash);
        assert!(resolved.url.contains(".m3u8"));
        let pairs: Vec<(&str, &str)> = resolved
            .headers
            .iter()
            .map(|(name, value)| (name.as_str(), value.as_str()))
            .collect();
        let response = http.get_with_headers(&resolved.url, &pairs).await.unwrap();
        println!("rresolve playlist HTTP {} len {}", response.status, response.body.len());
        assert_eq!(response.status, 200);
        assert!(response.body.contains("#EXTM3U"));
    }

    #[tokio::test]
    #[ignore = "live network smoke test"]
    async fn live_catalogue_and_sources_smoke() {
        let catalogue = catalogue(false).await.unwrap();
        println!(
            "catalogue: {} channels, {} categories, revision {}, updated {}",
            catalogue.channels.len(),
            catalogue.categories.len(),
            catalogue.revision,
            catalogue.updated
        );
        assert!(catalogue.channels.len() > 5000);
        let http: Arc<dyn HttpClient> =
            Arc::new(WreqHttpClient::new().map_err(|e| anyhow!("{e}")).unwrap());
        let detail =
            crate::api::media::open_media("FreeFlix Live".to_string(), "bein.sports.1".to_string())
                .await
                .unwrap();
        assert_eq!(detail.title, "beIN SPORTS 1");
        assert_eq!(detail.kind, "live");
        assert!(detail.players.len() >= 3);
        let stream =
            crate::api::media::resolve_play("FreeFlix Live".to_string(), detail.players[0].clone())
                .await
                .unwrap();
        let local = http.get(&stream.url).await.unwrap();
        assert_eq!(local.status, 200);
        assert!(local.body.contains("#EXTM3U"));
        println!(
            "open_media + resolve_play -> {} players, local playlist len {}",
            detail.players.len(),
            local.body.len()
        );
        for needle in ["redperch.space", "geil.to", "wideiptv.top", ".m3u8"] {
            let found = catalogue
                .channels
                .iter()
                .flat_map(|channel| channel.sources.iter().map(move |source| (channel, source)))
                .find(|(_channel, source)| {
                    source.url.contains(needle) && source.clear_key_id.is_empty()
                });
            let Some((channel, source)) = found else {
                println!("no source matching {needle}");
                continue;
            };
            let headers = source_headers(channel, source);
            println!(
                "resolving {} / {} / {}",
                channel.name,
                source.label,
                &source.url[..source.url.len().min(110)]
            );
            match resolve_stream(&http, &source.url, &headers).await {
                Ok(resolved) => {
                    println!(
                        "  -> dash={} {} headers={:?}",
                        resolved.dash,
                        &resolved.url[..resolved.url.len().min(130)],
                        resolved
                            .headers
                            .iter()
                            .map(|(name, _)| name.as_str())
                            .collect::<Vec<_>>()
                    );
                    if !resolved.dash {
                        let pairs: Vec<(&str, &str)> = resolved
                            .headers
                            .iter()
                            .map(|(name, value)| (name.as_str(), value.as_str()))
                            .collect();
                        let response = http.get_with_headers(&resolved.url, &pairs).await.unwrap();
                        println!(
                            "     playlist HTTP {} len {} starts {:?}",
                            response.status,
                            response.body.len(),
                            response.body.chars().take(40).collect::<String>()
                        );
                        assert_eq!(response.status, 200);
                        assert!(
                            response.body.contains("#EXTM3U") || response.body.contains("<MPD")
                        );
                        if response.body.contains("#EXTM3U") {
                            let local =
                                crate::live_proxy::publish(&resolved.url, &resolved.headers)
                                    .unwrap();
                            let playlist = http.get(&local).await.unwrap();
                            assert_eq!(playlist.status, 200);
                            assert!(playlist.body.contains("#EXTM3U"));
                            let piece = playlist
                                .body
                                .lines()
                                .map(str::trim)
                                .find(|line| !line.is_empty() && !line.starts_with('#'));
                            if let Some(piece) = piece {
                                let segment = url::Url::parse(&local)
                                    .unwrap()
                                    .join(piece)
                                    .unwrap()
                                    .to_string();
                                let response = http.get(&segment).await.unwrap();
                                println!(
                                    "     proxy -> {} piece HTTP {} len {}",
                                    piece,
                                    response.status,
                                    response.body.len()
                                );
                                assert_eq!(response.status, 200);
                                assert!(response.body.len() > 32);
                            }
                        }
                    }
                }
                Err(error) => println!("  !! failed: {error:#}"),
            }
        }
    }
}
