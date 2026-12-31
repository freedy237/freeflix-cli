//! iptv-org public playlist.
//!
//! The index lists publicly available television streams around the world with
//! their channel id, country, logo, category and request headers. We keep a raw
//! copy on disk and merge it into the Reezn catalogue without creating a second
//! entry for a channel that is already there.

use std::collections::{HashMap, HashSet};
use std::fs;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use anyhow::{anyhow, bail, Result};
use freeflix_http::HttpClient;
use regex::Regex;
use std::sync::OnceLock;

use crate::api::live_tv::{LiveTvCatalogue, LiveTvChannel, LiveTvSource};
use crate::reezn_live::{tag_attribute, unsupported_drm_url};

const PLAYLIST_URL: &str = "https://iptv-org.github.io/iptv/index.m3u";
const CAMEROON_URL: &str =
    "https://raw.githubusercontent.com/cgyegcvcecvoc/PremiumTV/main/playlists/countries/Cameroon.m3u";
const CACHE_FILE: &str = "live_tv_iptv_org.m3u";
const CAMEROON_CACHE_FILE: &str = "live_tv_cameroon.m3u";
const FETCH_TIMEOUT: Duration = Duration::from_secs(20);
const CHANNEL_PREFIX: &str = "iptv:";

async fn fetch_playlist(http: &Arc<dyn HttpClient>, url: &str, name: &str) -> Result<String> {
    let response = tokio::time::timeout(
        FETCH_TIMEOUT,
        http.get_with_headers(
            url,
            &[("Accept", "application/x-mpegURL,text/plain,*/*")],
        ),
    )
    .await
    .map_err(|_| anyhow!("{name}: délai dépassé"))?
    .map_err(|error| anyhow!("{name}: {error}"))?;
    if response.status != 200 {
        bail!("{name}: HTTP {}", response.status);
    }
    if !response.body.contains("#EXTM3U") || !response.body.contains("#EXTINF") {
        bail!("{name}: playlist invalide");
    }
    Ok(response.body)
}

/// Download the current iptv-org index playlist.
pub(crate) async fn fetch(http: &Arc<dyn HttpClient>) -> Result<String> {
    fetch_playlist(http, PLAYLIST_URL, "iptv-org").await
}

/// Download the maintained Cameroon playlist, which refreshes the streams of
/// local channels (CRTV, Balafon, CAM 10, PLEX, Play…) that iptv-org misses.
pub(crate) async fn fetch_cameroon(http: &Arc<dyn HttpClient>) -> Result<String> {
    fetch_playlist(http, CAMEROON_URL, "PremiumTV Cameroun").await
}

fn cache_path(file: &str) -> Option<PathBuf> {
    let directory = crate::api::state::state_dir().ok()?;
    Some(directory.join(file))
}

fn write_playlist_cache(file: &str, body: &str) -> Result<()> {
    let Some(path) = cache_path(file) else {
        return Ok(());
    };
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    let part = path.with_extension("m3u.part");
    fs::write(&part, body.as_bytes())?;
    fs::rename(part, path)?;
    Ok(())
}

fn read_playlist_cache(file: &str) -> Option<String> {
    let path = cache_path(file)?;
    let body = fs::read_to_string(&path).ok()?;
    (body.contains("#EXTM3U") && body.contains("#EXTINF")).then_some(body)
}

/// Keep the raw playlist so the next launch works without the network.
pub(crate) fn write_cache(body: &str) -> Result<()> {
    write_playlist_cache(CACHE_FILE, body)
}

pub(crate) fn read_cache() -> Option<String> {
    read_playlist_cache(CACHE_FILE)
}

pub(crate) fn write_cameroon_cache(body: &str) -> Result<()> {
    write_playlist_cache(CAMEROON_CACHE_FILE, body)
}

pub(crate) fn read_cameroon_cache() -> Option<String> {
    read_playlist_cache(CAMEROON_CACHE_FILE)
}

fn tag_value<'a>(tag: &'a str, names: &[&str]) -> Option<&'a str> {
    names.iter().find_map(|name| tag_attribute(tag, name))
}

fn split_extinf(line: &str) -> (&str, &str) {
    let mut quote = None;
    for (index, character) in line.char_indices() {
        match quote {
            Some(active) if character == active => quote = None,
            Some(_) => {}
            None if character == '"' || character == '\'' => quote = Some(character),
            None if character == ',' => return (&line[..index], &line[index + 1..]),
            _ => {}
        }
    }
    (line, "")
}

fn base_channel_id(tvg_id: &str) -> String {
    tvg_id
        .split('@')
        .next()
        .unwrap_or_default()
        .trim()
        .to_ascii_lowercase()
}

fn feed_of(tvg_id: &str) -> String {
    tvg_id
        .split_once('@')
        .map(|(_, feed)| feed.trim().to_string())
        .unwrap_or_default()
}

/// Feed names that only say which server or picture quality a source carries:
/// they belong to the same channel. Any other feed is a real version (country,
/// region or language) and gets a channel of its own.
fn is_quality_feed(feed: &str) -> bool {
    let key: String = feed
        .chars()
        .filter(|character| character.is_ascii_alphanumeric())
        .map(|character| character.to_ascii_lowercase())
        .collect();
    matches!(
        key.as_str(),
        "" | "sd"
            | "hd"
            | "fhd"
            | "uhd"
            | "4k"
            | "8k"
            | "hdr"
            | "4khdr"
            | "8khdr"
            | "fullhd"
            | "720p"
            | "1080p"
            | "2160p"
            | "main"
            | "backup"
    )
}

fn feed_slug(feed: &str) -> String {
    feed.chars()
        .filter(|character| character.is_ascii_alphanumeric())
        .map(|character| character.to_ascii_lowercase())
        .collect()
}

fn strip_quality_affixes(raw: &str) -> &str {
    let mut key = raw;
    loop {
        let mut shortened = false;
        for token in ["4khdr", "8khdr", "4k", "8k", "uhd", "fhd", "hd", "sd"] {
            if let Some(rest) = key.strip_prefix(token).filter(|rest| !rest.is_empty()) {
                key = rest;
                shortened = true;
                break;
            }
            if let Some(rest) = key.strip_suffix(token).filter(|rest| !rest.is_empty()) {
                key = rest;
                shortened = true;
                break;
            }
        }
        if !shortened {
            return key;
        }
    }
}

/// ISO alpha-2 codes known by the country picker. A feed named with one of
/// them is the version for that country.
const COUNTRY_CODES: &str = "fr cm be ch ca ci sn cd cg ga ml bf bj tg gn ht lu ma dz tn \
us uk gb ie au nz ng gh za ke in pk bd es it de at pt br ar pe mx co cl ec do tr pl ro \
bg gr cz hu rs hr al nl se no dk ru ua eg sa ae qa iq ir jo lb ps il cn kr jp id my sg \
th vn ph aw af ao ai ax ad am as aq tf ag az bi bq bh bs ba bl by bz bm bo bb bn bt bv \
bw cf cc ck km cv cr cu cw cx ky cy dj dm er eh ee et fi fj fk fo fm ge gg gi gp gm gw \
gq gd gl gt gf gu gy hk hm hn im io is jm je kz kg kh ki kn kw la lr ly lc li lk ls lt \
lv mo mf mc md mg mv mh mk mt mm me mn mp mz mr ms mq mu mw yt na nc ne nf ni nu np nr \
om pa pn pw pg pr kp py pf re rw sd gs sh sj sb sl sv sm so pm ss st sr sk si sz sx sc \
sy tc td tj tk tm tl to tt tv tw tz ug um uy uz va vc ve vg vi vu wf ws ye zm zw xk";

fn country_alias(key: &str) -> Option<&'static str> {
    let named = match key {
        "bulgary" | "bulgaria" => "bg",
        "czechrepublic" | "czechia" | "czech" => "cz",
        "turkiye" | "turkey" => "tr",
        "usa" | "unitedstates" | "unitedstatesofamerica" => "us",
        "france" => "fr",
        "uk" | "gb" | "unitedkingdom" | "greatbritain" => "uk",
        "southkorea" | "korea" => "kr",
        "northkorea" => "kp",
        "netherlands" | "holland" | "nederland" => "nl",
        "russia" => "ru",
        "spain" => "es",
        "poland" => "pl",
        "germany" | "deutschland" => "de",
        "italy" | "italia" => "it",
        "romania" => "ro",
        "hungary" | "magyar" => "hu",
        "sweden" => "se",
        "norway" => "no",
        "denmark" => "dk",
        "canada" => "ca",
        "australia" => "au",
        "brazil" | "brasil" => "br",
        "mexico" => "mx",
        "argentina" => "ar",
        "colombia" => "co",
        "chile" => "cl",
        "venezuela" => "ve",
        "peru" => "pe",
        "ecuador" => "ec",
        "bolivia" => "bo",
        "guatemala" => "gt",
        "nicaragua" => "ni",
        "india" => "in",
        "indonesia" => "id",
        "pakistan" => "pk",
        "philippines" => "ph",
        "thailand" => "th",
        "vietnam" => "vn",
        "taiwan" => "tw",
        "nepal" => "np",
        "kazakhstan" => "kz",
        "ukraine" => "ua",
        "serbia" => "rs",
        "slovakia" => "sk",
        "portugal" => "pt",
        "greece" => "gr",
        "saudiarabia" => "sa",
        "unitedarabemirates" => "ae",
        "egypt" => "eg",
        "morocco" => "ma",
        "algeria" => "dz",
        "tunisia" => "tn",
        "nigeria" => "ng",
        "southafrica" => "za",
        "ethiopia" => "et",
        "kenya" => "ke",
        "ghana" => "gh",
        "israel" => "il",
        "jordan" => "jo",
        "lebanon" => "lb",
        "iraq" => "iq",
        "iran" => "ir",
        "qatar" => "qa",
        "kuwait" => "kw",
        "oman" => "om",
        "bahrain" => "bh",
        "yemen" => "ye",
        "syria" => "sy",
        "palestine" => "ps",
        "japan" => "jp",
        "china" => "cn",
        "singapore" => "sg",
        "malaysia" => "my",
        "bangladesh" => "bd",
        "srilanka" => "lk",
        "newzealand" => "nz",
        "ireland" => "ie",
        "belgium" => "be",
        "switzerland" => "ch",
        "austria" => "at",
        "finland" => "fi",
        "iceland" => "is",
        "croatia" => "hr",
        "slovenia" => "si",
        "bosniaandherzegovina" => "ba",
        "macedonia" | "northmacedonia" => "mk",
        "albania" => "al",
        "moldova" => "md",
        "belarus" => "by",
        "lithuania" => "lt",
        "latvia" => "lv",
        "estonia" => "ee",
        "georgia" => "ge",
        "armenia" => "am",
        "azerbaijan" => "az",
        "uzbekistan" => "uz",
        "afghanistan" => "af",
        "cotedivoire" | "ivorycoast" => "ci",
        "cameroon" => "cm",
        "senegal" => "sn",
        "mali" => "ml",
        "gabon" => "ga",
        "congo" => "cg",
        "drcongo" | "democraticrepublicofthecongo" => "cd",
        "angola" => "ao",
        "zimbabwe" => "zw",
        "zambia" => "zm",
        "mozambique" => "mz",
        "tanzania" => "tz",
        "uganda" => "ug",
        "rwanda" => "rw",
        "sudan" => "sd",
        _ => "",
    };
    if !named.is_empty() {
        return Some(named);
    }
    if key.len() == 2 && COUNTRY_CODES.split_ascii_whitespace().any(|code| code == key) {
        return COUNTRY_CODES
            .split_ascii_whitespace()
            .find(|code| *code == key);
    }
    None
}

fn feed_country(feed: &str) -> Option<String> {
    let raw: String = feed
        .chars()
        .filter(|character| character.is_ascii_alphanumeric())
        .map(|character| character.to_ascii_lowercase())
        .collect();
    if raw.is_empty() {
        return None;
    }
    let trimmed = strip_quality_affixes(&raw);
    country_alias(&raw)
        .or_else(|| country_alias(trimmed))
        .map(|code| normalize_country(code))
}

fn version_id(base_id: &str, feed: &str) -> String {
    if is_quality_feed(feed) {
        base_id.to_string()
    } else {
        format!("{}@{}", base_id, feed_slug(feed))
    }
}

fn version_origin(base_id: &str, feed: &str) -> String {
    if is_quality_feed(feed) {
        return country_of(base_id);
    }
    feed_country(feed).unwrap_or_else(|| country_of(base_id))
}

fn normalize_country(raw: &str) -> String {
    let code = raw.trim().to_ascii_lowercase();
    if code == "gb" {
        "uk".to_string()
    } else {
        code
    }
}

fn country_of(base_id: &str) -> String {
    base_id
        .rsplit_once('.')
        .map(|(_, code)| normalize_country(code))
        .unwrap_or_default()
}

fn clean_title(raw: &str) -> String {
    static BRACKETS: OnceLock<Regex> = OnceLock::new();
    static QUALITY: OnceLock<Regex> = OnceLock::new();
    let brackets = BRACKETS.get_or_init(|| Regex::new(r"\[[^\]]*\]").expect("static regex"));
    let quality = QUALITY.get_or_init(|| {
        Regex::new(r"(?i)\(\s*\d{3,4}\s*[pi]\s*\)").expect("static regex")
    });
    let without_labels = brackets.replace_all(raw, " ");
    let without_quality = quality.replace_all(&without_labels, " ");
    without_quality.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn is_http_url(url: &str) -> bool {
    let lower = url.to_ascii_lowercase();
    (lower.starts_with("http://") || lower.starts_with("https://")) && !url.contains(char::is_whitespace)
}

#[derive(Clone, Debug, PartialEq)]
struct StreamEntry {
    base_id: String,
    feed: String,
    title: String,
    group: String,
    logo: String,
    url: String,
    user_agent: String,
    referrer: String,
}

#[derive(Default)]
struct PendingEntry {
    base_id: String,
    feed: String,
    title: String,
    group: String,
    logo: String,
    user_agent: String,
    referrer: String,
}

#[derive(Clone, Debug)]
struct Brand {
    base_id: String,
    version_id: String,
    name: String,
    category: String,
    logo: String,
    origin: String,
    is_radio: bool,
    streams: Vec<LiveTvSource>,
}

fn parse_streams(body: &str) -> Vec<StreamEntry> {
    let mut streams = Vec::new();
    let mut pending: Option<PendingEntry> = None;
    for raw_line in body.lines() {
        let line = raw_line.trim().trim_start_matches('\u{feff}');
        if line.is_empty() {
            continue;
        }
        if line.starts_with("#EXTINF") {
            let (head, title) = split_extinf(line);
            let tvg_id = tag_value(head, &["tvg-id"]).unwrap_or_default().trim();
            let base_id = base_channel_id(tvg_id);
            if base_id.is_empty() {
                pending = None;
                continue;
            }
            pending = Some(PendingEntry {
                base_id,
                feed: feed_of(tvg_id),
                title: clean_title(title),
                group: tag_value(head, &["group-title"])
                    .unwrap_or_default()
                    .trim()
                    .to_string(),
                logo: tag_value(head, &["tvg-logo"])
                    .unwrap_or_default()
                    .trim()
                    .to_string(),
                user_agent: tag_value(head, &["http-user-agent", "user-agent"])
                    .unwrap_or_default()
                    .trim()
                    .to_string(),
                referrer: tag_value(head, &["http-referrer", "http-referer", "referrer", "referer"])
                    .unwrap_or_default()
                    .trim()
                    .to_string(),
            });
        } else if let Some(rest) = line.strip_prefix("#EXTVLCOPT:") {
            if let Some(entry) = pending.as_mut() {
                if let Some((key, value)) = rest.split_once('=') {
                    let key = key.trim().to_ascii_lowercase();
                    let value = value.trim().to_string();
                    if value.is_empty() {
                        continue;
                    }
                    match key.as_str() {
                        "http-user-agent" | "user-agent" => entry.user_agent = value,
                        "http-referrer" | "http-referer" | "referrer" | "referer" => {
                            entry.referrer = value
                        }
                        _ => {}
                    }
                }
            }
        } else if let Some(rest) = line.strip_prefix("#EXTGRP:") {
            if let Some(entry) = pending.as_mut() {
                if entry.group.is_empty() {
                    entry.group = rest.trim().to_string();
                }
            }
        } else if line.starts_with('#') {
            continue;
        } else if let Some(entry) = pending.take() {
            let url = line.trim().trim_matches(['"', '\'']).to_string();
            if !is_http_url(&url) || unsupported_drm_url(&url) {
                continue;
            }
            streams.push(StreamEntry {
                base_id: entry.base_id,
                feed: entry.feed,
                title: entry.title,
                group: entry.group,
                logo: entry.logo,
                url,
                user_agent: entry.user_agent,
                referrer: entry.referrer,
            });
        }
    }
    streams
}

fn source_label(feed: &str) -> String {
    if feed.trim().is_empty() {
        "IPTV".to_string()
    } else {
        feed.trim().to_string()
    }
}

fn group_streams(streams: Vec<StreamEntry>) -> Vec<Brand> {
    let mut positions: HashMap<String, usize> = HashMap::new();
    let mut brands: Vec<Brand> = Vec::new();
    for stream in streams {
        let version_id = version_id(&stream.base_id, &stream.feed);
        let origin = version_origin(&stream.base_id, &stream.feed);
        let source = LiveTvSource {
            label: source_label(&stream.feed),
            url: stream.url,
            ua: stream.user_agent,
            referer: stream.referrer,
            cookies: String::new(),
            clear_key_id: String::new(),
            clear_key_val: String::new(),
        };
        if let Some(&index) = positions.get(&version_id) {
            let brand = &mut brands[index];
            if brand.logo.is_empty() && !stream.logo.is_empty() {
                brand.logo = stream.logo;
            }
            if brand.category.is_empty() && !stream.group.is_empty() {
                brand.category = stream.group;
            }
            if brand.name.is_empty() && !stream.title.is_empty() {
                brand.name = stream.title;
            }
            if !brand.streams.iter().any(|known| known.url == source.url) {
                brand.streams.push(source);
            }
            continue;
        }
        let text = format!("{} {}", stream.title, stream.group).to_ascii_lowercase();
        let brand = Brand {
            version_id: version_id.clone(),
            origin,
            name: if stream.title.is_empty() {
                stream.base_id.clone()
            } else {
                stream.title
            },
            category: stream.group,
            logo: stream.logo,
            is_radio: text.contains("radio"),
            streams: vec![source],
            base_id: stream.base_id.clone(),
        };
        positions.insert(version_id, brands.len());
        brands.push(brand);
    }
    brands
}

fn parse_brands(body: &str) -> Vec<Brand> {
    group_streams(parse_streams(body))
}

fn to_channel(brand: &Brand, id: String) -> LiveTvChannel {
    LiveTvChannel {
        id,
        name: brand.name.clone(),
        category: brand.category.clone(),
        logo: brand.logo.clone(),
        origin: brand.origin.clone(),
        network: String::new(),
        network_logo: String::new(),
        ua: String::new(),
        referer: String::new(),
        epg_id: brand.base_id.clone(),
        iptv_org_id: brand.version_id.clone(),
        clear_key_id: String::new(),
        clear_key_val: String::new(),
        is_radio: brand.is_radio,
        sources: brand.streams.clone(),
    }
}

fn append_sources(channel: &mut LiveTvChannel, streams: Vec<LiveTvSource>) {
    for source in streams {
        if !channel
            .sources
            .iter()
            .any(|known| known.url.trim() == source.url.trim())
        {
            channel.sources.push(source);
        }
    }
}

/// Identity of an existing channel: its explicit iptv-org id, else its own id
/// when that id is already a channel identifier (such as `France24.fr` or
/// `iptv:france24.fr`). A real feed version keeps its suffix; a quality suffix
/// such as `@SD` belongs to the base channel. Names and origins are never
/// identities.
fn channel_identity(channel: &LiveTvChannel) -> String {
    let raw = if !channel.iptv_org_id.trim().is_empty() {
        channel.iptv_org_id.as_str()
    } else {
        channel.id.as_str()
    };
    let base = base_channel_id(raw);
    let base = base.strip_prefix(CHANNEL_PREFIX).unwrap_or(&base);
    let feed = feed_of(raw);
    if feed.is_empty() || is_quality_feed(&feed) {
        base.to_string()
    } else {
        format!("{base}@{}", feed_slug(&feed))
    }
}

fn remove_url_from_others(catalogue: &mut LiveTvCatalogue, keep: Option<usize>, url: &str) {
    let url = url.trim();
    if url.is_empty() {
        return;
    }
    for (index, channel) in catalogue.channels.iter_mut().enumerate() {
        if Some(index) == keep {
            continue;
        }
        channel.sources.retain(|source| source.url.trim() != url);
    }
}

/// A link listed under two different iptv-org ids is ambiguous: it belongs to
/// neither side with certainty, so it is not merged anywhere.
fn drop_ambiguous_playlist_urls(brands: &mut [Brand]) {
    let mut owners: HashMap<String, HashSet<String>> = HashMap::new();
    for brand in brands.iter() {
        for stream in &brand.streams {
            let url = stream.url.trim();
            if !url.is_empty() {
                owners
                    .entry(url.to_string())
                    .or_default()
                    .insert(brand.version_id.clone());
            }
        }
    }
    let shared: HashSet<String> = owners
        .into_iter()
        .filter_map(|(url, ids)| (ids.len() > 1).then_some(url))
        .collect();
    if shared.is_empty() {
        return;
    }
    for brand in brands {
        brand
            .streams
            .retain(|stream| !shared.contains(stream.url.trim()));
    }
}

/// Merge the playlist into a catalogue. A stream is attached to an existing
/// channel only when the channel already carries the same unique id; names
/// alone never match. Unmatched brands become their own `iptv:<id>` channel.
/// A shared link is kept only on the channel whose id owns it; when ownership
/// cannot be verified, it is removed from every channel. Running it twice
/// keeps the same result.
pub(crate) fn merge_into(catalogue: &mut LiveTvCatalogue, playlist: &str) {
    let mut brands = parse_brands(playlist);
    if brands.is_empty() {
        return;
    }
    let managed_urls: HashSet<String> = brands
        .iter()
        .flat_map(|brand| brand.streams.iter())
        .map(|source| source.url.trim().to_string())
        .filter(|url| !url.is_empty())
        .collect();
    drop_ambiguous_playlist_urls(&mut brands);

    // Links managed by the playlist are assigned again below to their exact
    // version. Removing them first also cleans an old cache where one base
    // channel had swallowed every country version.
    for channel in &mut catalogue.channels {
        channel
            .sources
            .retain(|source| !managed_urls.contains(source.url.trim()));
    }

    let mut by_version: HashMap<String, usize> = HashMap::new();
    let mut by_base: HashMap<String, Vec<usize>> = HashMap::new();
    for (index, brand) in brands.iter().enumerate() {
        if brand.streams.is_empty() {
            continue;
        }
        by_version.entry(brand.version_id.clone()).or_insert(index);
        by_base
            .entry(brand.base_id.clone())
            .or_default()
            .push(index);
    }
    let mut assignments: Vec<Option<usize>> = vec![None; brands.len()];
    let mut used_brands: HashSet<usize> = HashSet::new();

    // A version channel created by a previous merge has its own version id and
    // is matched exactly.
    for (channel_index, channel) in catalogue.channels.iter().enumerate() {
        let identity = channel_identity(channel);
        if !identity.contains('@') {
            continue;
        }
        if let Some(&brand_index) = by_version.get(&identity) {
            if used_brands.insert(brand_index) {
                assignments[brand_index] = Some(channel_index);
            }
        }
    }

    // A channel carrying only the base id takes at most one version: the one
    // whose country matches when it is unique, else the default quality
    // version. Several regional versions of the same base never collapse.
    for (channel_index, channel) in catalogue.channels.iter().enumerate() {
        if assignments
            .iter()
            .any(|assigned| *assigned == Some(channel_index))
        {
            continue;
        }
        let identity = channel_identity(channel);
        if identity.contains('@') {
            continue;
        }
        let Some(candidates) = by_base.get(&identity) else {
            continue;
        };
        let unused: Vec<usize> = candidates
            .iter()
            .copied()
            .filter(|brand_index| !used_brands.contains(brand_index))
            .collect();
        if unused.is_empty() {
            continue;
        }
        let chosen = if unused.len() == 1 {
            let only = unused[0];
            let brand = &brands[only];
            let foreign_feed = brand.version_id != brand.base_id
                && !brand.origin.trim().is_empty()
                && !channel.origin.trim().is_empty()
                && brand.origin != channel.origin;
            (!foreign_feed).then_some(only)
        } else {
            let by_origin: Vec<usize> = unused
                .iter()
                .copied()
                .filter(|brand_index| {
                    channel.origin.trim().is_empty()
                        || brands[*brand_index].origin == channel.origin
                })
                .collect();
            if by_origin.len() == 1 {
                Some(by_origin[0])
            } else {
                let defaults: Vec<usize> = by_origin
                    .iter()
                    .copied()
                    .filter(|brand_index| {
                        brands[*brand_index].version_id == brands[*brand_index].base_id
                    })
                    .collect();
                if defaults.len() == 1 {
                    Some(defaults[0])
                } else {
                    None
                }
            }
        };
        if let Some(brand_index) = chosen {
            used_brands.insert(brand_index);
            assignments[brand_index] = Some(channel_index);
        }
    }

    for (brand_index, brand) in brands.iter().enumerate() {
        if brand.streams.is_empty() {
            continue;
        }
        let Some(channel_index) = assignments[brand_index] else {
            continue;
        };
        for stream in &brand.streams {
            remove_url_from_others(catalogue, Some(channel_index), &stream.url);
        }
        let channel = &mut catalogue.channels[channel_index];
        if brand.version_id != brand.base_id {
            // A specific feed version (country, region or language) is
            // authoritative: unqualified upstream sources may show another
            // version or a 4K/placeholder feed of the same name. Keep only the
            // individual sources verified for this exact channel.
            let kept = crate::reezn_live::verified_sources_for_channel(
                &channel.id,
                &channel.sources,
            );
            channel.sources = kept;
        }
        if channel.iptv_org_id.trim().is_empty() {
            channel.iptv_org_id = brand.version_id.clone();
        }
        if channel.origin.trim().is_empty() && !brand.origin.is_empty() {
            channel.origin = brand.origin.clone();
        }
        if channel.logo.is_empty() && !brand.logo.is_empty() {
            channel.logo = brand.logo.clone();
        }
        append_sources(channel, brand.streams.clone());
    }

    // Old channels emptied by the cleanup above are replaced by their new
    // versions (or disappear when the playlist no longer lists them).
    catalogue.channels.retain(|channel| !channel.sources.is_empty());

    let mut used_ids: HashSet<String> = catalogue
        .channels
        .iter()
        .map(|channel| channel.id.clone())
        .collect();
    let mut additions: Vec<LiveTvChannel> = Vec::new();
    for (brand_index, brand) in brands.into_iter().enumerate() {
        if brand.streams.is_empty() || assignments[brand_index].is_some() {
            continue;
        }
        for stream in &brand.streams {
            remove_url_from_others(catalogue, None, &stream.url);
        }
        let mut id = format!("{CHANNEL_PREFIX}{}", brand.version_id);
        while used_ids.contains(&id) {
            id.push('_');
        }
        used_ids.insert(id.clone());
        additions.push(to_channel(&brand, id));
    }
    catalogue.channels.extend(additions);
    crate::reezn_live::drop_shared_sources(catalogue);
}

/// Recompute the picker metadata after new origins/categories were added.
pub(crate) fn refresh_taxonomy(catalogue: &mut LiveTvCatalogue) {
    let mut category_counts: HashMap<String, usize> = HashMap::new();
    for channel in &catalogue.channels {
        if !channel.category.is_empty() {
            *category_counts.entry(channel.category.clone()).or_default() += 1;
        }
    }
    let mut categories: Vec<String> = category_counts.keys().cloned().collect();
    categories.sort_by(|left, right| {
        let count_left = category_counts.get(left).copied().unwrap_or(0);
        let count_right = category_counts.get(right).copied().unwrap_or(0);
        count_right
            .cmp(&count_left)
            .then_with(|| left.to_lowercase().cmp(&right.to_lowercase()))
    });
    catalogue.categories = categories;

    let present_networks: HashSet<String> = catalogue
        .channels
        .iter()
        .map(|channel| channel.network.clone())
        .filter(|network| !network.is_empty())
        .collect();
    catalogue
        .network_order
        .retain(|network| present_networks.contains(network));
    let mut extra_networks: Vec<String> = present_networks
        .iter()
        .filter(|network| !catalogue.network_order.contains(network))
        .cloned()
        .collect();
    extra_networks.sort_by_key(|network| network.to_lowercase());
    catalogue.network_order.extend(extra_networks);

    let present_countries: HashSet<String> = catalogue
        .channels
        .iter()
        .map(|channel| channel.origin.clone())
        .filter(|country| !country.is_empty())
        .collect();
    catalogue
        .country_order
        .retain(|country| present_countries.contains(country));
    let mut extra_countries: Vec<String> = present_countries
        .iter()
        .filter(|country| !catalogue.country_order.contains(country))
        .cloned()
        .collect();
    extra_countries.sort();
    catalogue.country_order.extend(extra_countries);
}

#[cfg(test)]
mod tests {
    use super::*;

    fn empty_catalogue() -> LiveTvCatalogue {
        LiveTvCatalogue {
            updated: String::new(),
            updated_at: 0,
            revision: 0,
            categories: Vec::new(),
            network_order: Vec::new(),
            country_order: Vec::new(),
            channels: Vec::new(),
        }
    }

    fn channel(id: &str, name: &str, origin: &str, iptv_org_id: &str, urls: &[&str]) -> LiveTvChannel {
        LiveTvChannel {
            id: id.to_string(),
            name: name.to_string(),
            category: "General".to_string(),
            logo: String::new(),
            origin: origin.to_string(),
            network: String::new(),
            network_logo: String::new(),
            ua: String::new(),
            referer: String::new(),
            epg_id: String::new(),
            iptv_org_id: iptv_org_id.to_string(),
            clear_key_id: String::new(),
            clear_key_val: String::new(),
            is_radio: false,
            sources: urls
                .iter()
                .map(|url| LiveTvSource {
                    label: "FreeFlix".to_string(),
                    url: (*url).to_string(),
                    ua: String::new(),
                    referer: String::new(),
                    cookies: String::new(),
                    clear_key_id: String::new(),
                    clear_key_val: String::new(),
                })
                .collect(),
        }
    }

    const SAMPLE: &str = concat!(
        "#EXTM3U\r\n",
        "#EXTINF:-1 tvg-id=\"France24.fr@SD\" tvg-logo=\"https://logo/f24.png\" group-title=\"News\",France 24 (720p)\r\n",
        "#EXTVLCOPT:http-referrer=https://ref.example/\r\n",
        "#EXTVLCOPT:http-user-agent=ExamplePlayer/1.0\r\n",
        "https://video.example/f24.m3u8\r\n",
        "#EXTINF:-1 tvg-id=\"France24.fr@HD\" tvg-logo=\"\" group-title=\"News\",France 24 HD (1080p) [Not 24/7]\r\n",
        "https://video.example/f24-hd.m3u8\r\n",
        "#EXTINF:-1 tvg-id=\"France24.fr@SD\" tvg-logo=\"\" group-title=\"News\",France 24 duplicate\r\n",
        "https://video.example/f24.m3u8\r\n",
        "#EXTINF:-1 tvg-id=\"TraceIvoire.ci@SD\" tvg-logo=\"https://logo/trace.png\" group-title=\"Music\",Trace Ivoire\r\n",
        "https://video.example/trace.m3u8\r\n",
        "#EXTINF:-1 tvg-id=\"Blocked.us@SD\" group-title=\"Movies\",Blocked (720p)\r\n",
        "https://video.example/wv-pr/manifest.mpd\r\n",
        "#EXTINF:-1 tvg-id=\"BadScheme.fr@SD\" group-title=\"General\",Bad scheme\r\n",
        "rtmp://video.example/live\r\n",
    );

    #[test]
    fn parses_iptv_playlist_groups_feeds_and_headers() {
        let brands = parse_brands(SAMPLE);
        assert_eq!(brands.len(), 2);
        let france = brands
            .iter()
            .find(|brand| brand.base_id == "france24.fr")
            .unwrap();
        assert_eq!(france.name, "France 24");
        assert_eq!(france.origin, "fr");
        assert_eq!(france.category, "News");
        assert_eq!(france.logo, "https://logo/f24.png");
        assert_eq!(france.streams.len(), 2);
        assert_eq!(france.streams[0].label, "SD");
        assert_eq!(france.streams[0].ua, "ExamplePlayer/1.0");
        assert_eq!(france.streams[0].referer, "https://ref.example/");
        assert_eq!(france.streams[1].label, "HD");

        let trace = brands
            .iter()
            .find(|brand| brand.base_id == "traceivoire.ci")
            .unwrap();
        assert_eq!(trace.origin, "ci");
        assert_eq!(trace.streams.len(), 1);
        assert!(brands.iter().all(|brand| brand.base_id != "blocked.us"));
        assert!(brands.iter().all(|brand| brand.base_id != "badscheme.fr"));
    }

    #[test]
    fn splits_each_version_into_its_own_channel_in_its_country() {
        let mut catalogue = empty_catalogue();
        catalogue.channels.push(channel(
            "bein.sports.1",
            "beIN SPORTS 1",
            "qa",
            "beINSports1.qa",
            &[
                "https://video.example/qa-own.m3u8",
                "https://video.example/qa-france.m3u8",
            ],
        ));
        let playlist = concat!(
            "#EXTM3U\n",
            "#EXTINF:-1 tvg-id=\"beINSports1.qa@MENA\" group-title=\"Sports\",beIN Sports 1 (720p)\n",
            "https://video.example/qa-mena.m3u8\n",
            "#EXTINF:-1 tvg-id=\"beINSports1.qa@France\" group-title=\"Sports\",beIN Sports 1 France (1080p)\n",
            "https://video.example/qa-france.m3u8\n",
            "#EXTINF:-1 tvg-id=\"7thHeaven.se@SE\" group-title=\"Series\",7th Heaven\n",
            "https://video.example/seven-se.m3u8\n",
            "#EXTINF:-1 tvg-id=\"7thHeaven.se@DK\" group-title=\"Series\",7th Heaven DK\n",
            "https://video.example/seven-dk.m3u8\n",
            "#EXTINF:-1 tvg-id=\"7thHeaven.se@NO\" group-title=\"Series\",7th Heaven NO\n",
            "https://video.example/seven-no.m3u8\n",
            "#EXTINF:-1 tvg-id=\"M6.fr@HD\" group-title=\"General\",M6 HD\n",
            "https://video.example/m6-hd.m3u8\n",
            "#EXTINF:-1 tvg-id=\"M6.fr@SD\" group-title=\"General\",M6\n",
            "https://video.example/m6-sd.m3u8\n",
        );
        merge_into(&mut catalogue, playlist);
        assert_catalogue_clean(&catalogue);

        let qatar = catalogue.channels.iter().find(|c| c.id == "bein.sports.1").unwrap();
        let qatar_urls: HashSet<&str> = qatar.sources.iter().map(|s| s.url.as_str()).collect();
        assert_eq!(
            qatar_urls.len(),
            1,
            "a specific version replaces the channel's unqualified sources"
        );
        assert!(qatar_urls.contains("https://video.example/qa-mena.m3u8"));
        assert!(!qatar_urls.contains("https://video.example/qa-own.m3u8"));
        assert!(!qatar_urls.contains("https://video.example/qa-france.m3u8"));

        let france = catalogue
            .channels
            .iter()
            .find(|c| c.id == "iptv:beinsports1.qa@france")
            .unwrap();
        assert_eq!(france.name, "beIN Sports 1 France");
        assert_eq!(france.origin, "fr");
        assert_eq!(france.iptv_org_id, "beinsports1.qa@france");
        assert_eq!(france.sources.len(), 1);
        assert_eq!(france.sources[0].url, "https://video.example/qa-france.m3u8");

        for (feed, origin) in [("se", "se"), ("dk", "dk"), ("no", "no")] {
            let id = format!("iptv:7thheaven.se@{feed}");
            let version = catalogue.channels.iter().find(|c| c.id == id).unwrap();
            assert_eq!(version.origin, origin);
            assert_eq!(version.sources.len(), 1);
        }
        let m6: Vec<_> = catalogue
            .channels
            .iter()
            .filter(|c| c.iptv_org_id.starts_with("m6.fr"))
            .collect();
        assert_eq!(m6.len(), 1);
        assert_eq!(m6[0].id, "iptv:m6.fr");
        assert_eq!(m6[0].origin, "fr");
        assert_eq!(m6[0].sources.len(), 2, "quality-only feeds stay one channel");

        let snapshot = serde_json::to_string(&catalogue).unwrap();
        merge_into(&mut catalogue, playlist);
        assert_eq!(serde_json::to_string(&catalogue).unwrap(), snapshot);
        assert_catalogue_clean(&catalogue);
    }

    #[test]
    fn a_base_channel_keeps_none_of_the_other_country_feeds() {
        let mut catalogue = empty_catalogue();
        catalogue.channels.push(channel(
            "AMCEurope.uk",
            "AMC Europe",
            "uk",
            "AMCEurope.uk",
            &[
                "https://video.example/amc-own.m3u8",
                "https://video.example/amc-spain.m3u8",
                "https://video.example/amc-poland.m3u8",
            ],
        ));
        let playlist = concat!(
            "#EXTM3U\n",
            "#EXTINF:-1 tvg-id=\"AMCEurope.uk@Spain\" group-title=\"Movies\",AMC Europe Spain (1080p)\n",
            "https://video.example/amc-spain.m3u8\n",
            "#EXTINF:-1 tvg-id=\"AMCEurope.uk@Poland\" group-title=\"Movies\",AMC Europe Poland (720p)\n",
            "https://video.example/amc-poland.m3u8\n",
        );
        merge_into(&mut catalogue, playlist);
        assert_catalogue_clean(&catalogue);

        let base = catalogue.channels.iter().find(|c| c.id == "AMCEurope.uk").unwrap();
        assert_eq!(base.sources.len(), 1);
        assert_eq!(base.sources[0].url, "https://video.example/amc-own.m3u8");

        let spain = catalogue
            .channels
            .iter()
            .find(|c| c.id == "iptv:amceurope.uk@spain")
            .unwrap();
        assert_eq!(spain.origin, "es");
        assert_eq!(spain.name, "AMC Europe Spain");
        assert_eq!(spain.sources.len(), 1);
        let poland = catalogue
            .channels
            .iter()
            .find(|c| c.id == "iptv:amceurope.uk@poland")
            .unwrap();
        assert_eq!(poland.origin, "pl");
        assert_eq!(poland.name, "AMC Europe Poland");
        assert_eq!(poland.sources.len(), 1);
    }

    #[test]
    fn an_explicit_feed_version_replaces_unqualified_sources_for_any_channel() {
        let mut catalogue = empty_catalogue();
        catalogue.channels.push(channel(
            "Info24.fr",
            "Info 24",
            "fr",
            "Info24.fr",
            &["https://old.example/info-own.m3u8"],
        ));
        catalogue.channels.push(channel(
            "M6.fr",
            "M6",
            "fr",
            "M6.fr",
            &["https://old.example/m6-own.m3u8"],
        ));
        let playlist = concat!(
            "#EXTM3U\n",
            "#EXTINF:-1 tvg-id=\"Info24.fr@France\" group-title=\"News\",Info 24 France\n",
            "https://news.example/info-france.m3u8\n",
            "#EXTINF:-1 tvg-id=\"M6.fr@HD\" group-title=\"General\",M6 HD\n",
            "https://tv.example/m6-hd.m3u8\n",
            "#EXTINF:-1 tvg-id=\"M6.fr@SD\" group-title=\"General\",M6\n",
            "https://tv.example/m6-sd.m3u8\n",
        );
        merge_into(&mut catalogue, playlist);
        assert_catalogue_clean(&catalogue);

        let info = catalogue.channels.iter().find(|c| c.id == "Info24.fr").unwrap();
        assert_eq!(info.sources.len(), 1);
        assert_eq!(info.sources[0].url, "https://news.example/info-france.m3u8");
        let m6 = catalogue.channels.iter().find(|c| c.id == "M6.fr").unwrap();
        assert_eq!(m6.sources.len(), 3, "quality-only feeds keep the upstream fallbacks");
        assert!(m6.sources.iter().any(|s| s.url == "https://old.example/m6-own.m3u8"));
        assert!(m6.sources.iter().any(|s| s.url == "https://tv.example/m6-hd.m3u8"));
        assert!(m6.sources.iter().any(|s| s.url == "https://tv.example/m6-sd.m3u8"));

        let snapshot = serde_json::to_string(&catalogue).unwrap();
        merge_into(&mut catalogue, playlist);
        assert_eq!(serde_json::to_string(&catalogue).unwrap(), snapshot);
    }

    #[test]
    fn verified_bein_sources_are_kept_with_the_exact_mena_version() {
        let source = |label: &str, url: &str| LiveTvSource {
            label: label.into(),
            url: url.into(),
            ua: String::new(),
            referer: String::new(),
            cookies: String::new(),
            clear_key_id: String::new(),
            clear_key_val: String::new(),
        };
        let mut catalogue = empty_catalogue();
        let mut qatar = channel(
            "bein.sports.2",
            "beIN SPORTS 2",
            "qa",
            "beINSports2.qa",
            &[],
        );
        qatar.sources = vec![
            source(
                "VIP 2",
                "Rget@https://wideiptv.top/player/beINAR2|h.User-Agent=Example",
            ),
            source(
                "Reezn SD",
                "https://redperch.space/dramacardinalv2.php?id=beinsport2_dl",
            ),
            source(
                "Reezn FHD",
                "https://redperch.space/dramacardinalv2.php?id=beinsport2_4K",
            ),
        ];
        catalogue.channels.push(qatar);
        let playlist = concat!(
            "#EXTM3U\n",
            "#EXTINF:-1 tvg-id=\"beINSports2.qa@MENA\" group-title=\"Sports\",beIN Sports 2\n",
            "https://mena.example/bein2.m3u8\n",
        );
        merge_into(&mut catalogue, playlist);
        assert_catalogue_clean(&catalogue);
        let found = catalogue
            .channels
            .iter()
            .find(|channel| channel.id == "bein.sports.2")
            .unwrap();
        let mut labels: Vec<&str> = found.sources.iter().map(|s| s.label.as_str()).collect();
        labels.sort();
        assert_eq!(labels, ["MENA", "VIP 2"]);
        let snapshot = serde_json::to_string(&catalogue).unwrap();
        merge_into(&mut catalogue, playlist);
        assert_eq!(serde_json::to_string(&catalogue).unwrap(), snapshot);
    }

    #[test]
    fn a_lone_foreign_feed_never_attaches_to_the_qatar_channel() {
        let source = |label: &str, url: &str| LiveTvSource {
            label: label.into(),
            url: url.into(),
            ua: String::new(),
            referer: String::new(),
            cookies: String::new(),
            clear_key_id: String::new(),
            clear_key_val: String::new(),
        };
        let mut catalogue = empty_catalogue();
        let mut qatar = channel(
            "bein.sports.2",
            "beIN SPORTS 2",
            "qa",
            "beINSports2.qa",
            &[],
        );
        qatar.sources = vec![source(
            "VIP 2",
            "Rget@https://wideiptv.top/player/beINAR2",
        )];
        catalogue.channels.push(qatar);
        let playlist = concat!(
            "#EXTM3U\n",
            "#EXTINF:-1 tvg-id=\"beINSports2.qa@France\" group-title=\"Sports\",beIN Sports 2 France\n",
            "https://france.example/bein2.m3u8\n",
        );
        merge_into(&mut catalogue, playlist);
        assert_catalogue_clean(&catalogue);
        let qatar = catalogue
            .channels
            .iter()
            .find(|channel| channel.id == "bein.sports.2")
            .unwrap();
        assert_eq!(qatar.sources.len(), 1);
        assert_eq!(qatar.sources[0].label, "VIP 2");
        let france = catalogue
            .channels
            .iter()
            .find(|channel| channel.id == "iptv:beinsports2.qa@france")
            .unwrap();
        assert_eq!(france.origin, "fr");
        assert_eq!(france.sources[0].url, "https://france.example/bein2.m3u8");
    }

    #[test]
    fn feed_versions_get_their_country_but_regions_keep_the_base_country() {
        assert_eq!(version_origin("beINSports1.qa", "France"), "fr");
        assert_eq!(version_origin("beINSports1.qa", "MENA"), "qa");
        assert_eq!(version_origin("7thHeaven.se", "DK"), "dk");
        assert_eq!(version_origin("AMCEurope.uk", "Bulgary"), "bg");
        assert_eq!(version_origin("AMCEurope.uk", "CzechRepublic"), "cz");
        assert_eq!(version_origin("LoveNature.ca", "4KCzechia"), "cz");
        assert_eq!(version_origin("BBCNews.uk", "UKHD"), "uk");
        assert_eq!(version_origin("ABC.us", "East"), "us");
        assert_eq!(version_origin("M6.fr", "SD"), "fr");
        assert_eq!(version_id("m6.fr", "SD"), "m6.fr");
        assert_eq!(version_id("m6.fr", "HD"), "m6.fr");
        assert_eq!(version_id("beinsports1.qa", "France"), "beinsports1.qa@france");
    }

    #[test]
    fn merges_without_duplicating_and_is_idempotent() {
        let mut catalogue = empty_catalogue();
        catalogue.channels.push(channel(
            "existing-id",
            "France 24",
            "fr",
            "France24.fr",
            &["https://video.example/old.m3u8", "https://video.example/f24.m3u8"],
        ));
        catalogue.channels.push(channel(
            "existing-name",
            "Trace Ivoire",
            "ci",
            "",
            &["https://video.example/trace-old.m3u8"],
        ));

        merge_into(&mut catalogue, SAMPLE);
        assert_eq!(
            catalogue.channels.len(),
            3,
            "matched id kept, unmatched Trace Ivoire stays separate from the iptv channel"
        );
        let france = catalogue.channels.iter().find(|c| c.id == "existing-id").unwrap();
        assert_eq!(france.sources.len(), 3, "new source added, existing URL kept once");
        assert_eq!(france.sources[2].label, "HD");
        let trace = catalogue.channels.iter().find(|c| c.id == "existing-name").unwrap();
        assert_eq!(trace.iptv_org_id, "", "name alone must not assign an id");
        assert_eq!(trace.sources.len(), 1);
        let trace_iptv = catalogue
            .channels
            .iter()
            .find(|c| c.id == "iptv:traceivoire.ci")
            .unwrap();
        assert_eq!(trace_iptv.iptv_org_id, "traceivoire.ci");
        assert_eq!(trace_iptv.origin, "ci");
        assert_eq!(trace_iptv.sources.len(), 1);

        merge_into(&mut catalogue, SAMPLE);
        assert_eq!(catalogue.channels.len(), 3, "second merge stays idempotent");
        assert_eq!(catalogue.channels.iter().find(|c| c.id == "existing-id").unwrap().sources.len(), 3);
        assert_eq!(catalogue.channels.iter().find(|c| c.id == "existing-name").unwrap().sources.len(), 1);
        assert_eq!(catalogue.channels.iter().find(|c| c.id == "iptv:traceivoire.ci").unwrap().sources.len(), 1);
    }

    #[test]
    fn keeps_a_shared_link_only_on_the_matching_id() {
        let mut catalogue = empty_catalogue();
        catalogue.channels.push(channel(
            "wrong-trace",
            "Trace Ivoire",
            "ci",
            "",
            &["https://video.example/trace.m3u8", "https://video.example/wrong-own.m3u8"],
        ));
        merge_into(&mut catalogue, SAMPLE);
        let wrong = catalogue.channels.iter().find(|c| c.id == "wrong-trace").unwrap();
        assert_eq!(wrong.sources.len(), 1, "only the shared link is removed");
        assert_eq!(wrong.sources[0].url, "https://video.example/wrong-own.m3u8");
        let trace = catalogue
            .channels
            .iter()
            .find(|c| c.iptv_org_id == "traceivoire.ci")
            .unwrap();
        assert_eq!(trace.id, "iptv:traceivoire.ci");
        assert_eq!(trace.sources.len(), 1);
        assert_eq!(trace.sources[0].url, "https://video.example/trace.m3u8");
    }

    #[test]
    fn removes_a_link_listed_under_two_iptv_ids() {
        let mut catalogue = empty_catalogue();
        let playlist = concat!(
            "#EXTM3U\n",
            "#EXTINF:-1 tvg-id=\"One.fr@SD\" group-title=\"General\",One\n",
            "https://ambiguous.example/live.m3u8\n",
            "#EXTINF:-1 tvg-id=\"One.fr@HD\" group-title=\"General\",One\n",
            "https://one.example/live.m3u8\n",
            "#EXTINF:-1 tvg-id=\"Two.fr@SD\" group-title=\"General\",Two\n",
            "https://ambiguous.example/live.m3u8\n",
            "#EXTINF:-1 tvg-id=\"Three.fr@SD\" group-title=\"General\",Three\n",
            "https://clear.example/live.m3u8\n",
        );
        merge_into(&mut catalogue, playlist);
        assert_eq!(catalogue.channels.len(), 2);
        let one = catalogue.channels.iter().find(|c| c.iptv_org_id == "one.fr").unwrap();
        assert_eq!(one.sources.len(), 1);
        assert_eq!(one.sources[0].url, "https://one.example/live.m3u8");
        assert!(catalogue.channels.iter().all(|c| c.iptv_org_id != "two.fr"));
        let three = catalogue.channels.iter().find(|c| c.iptv_org_id == "three.fr").unwrap();
        assert_eq!(three.sources.len(), 1);
        assert_eq!(three.sources[0].url, "https://clear.example/live.m3u8");
    }

    fn assert_catalogue_clean(catalogue: &LiveTvCatalogue) {
        let mut ids: HashSet<&str> = HashSet::new();
        let mut iptv_ids: HashSet<String> = HashSet::new();
        let mut owners: HashMap<&str, &str> = HashMap::new();
        for channel in &catalogue.channels {
            assert!(ids.insert(channel.id.as_str()), "duplicate channel id {}", channel.id);
            assert!(!channel.sources.is_empty(), "channel without a source {}", channel.id);
            let iptv_id = channel.iptv_org_id.trim().to_ascii_lowercase();
            if !iptv_id.is_empty() {
                assert!(
                    iptv_ids.insert(iptv_id),
                    "duplicate iptv-org id on {}",
                    channel.id
                );
            }
            let mut own_urls: HashSet<&str> = HashSet::new();
            for source in &channel.sources {
                let url = source.url.trim();
                assert!(!url.is_empty(), "empty source URL on {}", channel.id);
                assert!(
                    own_urls.insert(url),
                    "duplicate source URL inside channel {}",
                    channel.id
                );
                if let Some(owner) = owners.insert(url, channel.id.as_str()) {
                    panic!("source URL shared between {owner} and {}", channel.id);
                }
            }
        }
    }

    #[test]
    fn ignores_epg_id_and_only_uses_the_channel_identifier() {
        let mut catalogue = empty_catalogue();
        let mut france = channel(
            "France 24",
            "France 24",
            "fr",
            "",
            &["https://old.example/f24.m3u8"],
        );
        france.epg_id = "france24.fr".to_string();
        catalogue.channels.push(france);
        merge_into(&mut catalogue, SAMPLE);
        let old = catalogue.channels.iter().find(|c| c.id == "France 24").unwrap();
        assert_eq!(old.iptv_org_id, "", "epg_id must never become an identity");
        assert_eq!(old.sources.len(), 1);
        let iptv = catalogue
            .channels
            .iter()
            .find(|c| c.id == "iptv:france24.fr")
            .unwrap();
        assert_eq!(iptv.iptv_org_id, "france24.fr");
        assert_eq!(iptv.sources.len(), 2);
        assert_catalogue_clean(&catalogue);
    }

    #[test]
    fn matches_identity_case_and_feed_insensitively() {
        let mut catalogue = empty_catalogue();
        catalogue.channels.push(channel(
            "existing",
            "Old name",
            "",
            "FRANCE24.FR@SD",
            &["https://old.example/f24.m3u8"],
        ));
        merge_into(&mut catalogue, SAMPLE);
        let existing = catalogue.channels.iter().find(|c| c.id == "existing").unwrap();
        assert_eq!(existing.iptv_org_id, "FRANCE24.FR@SD");
        assert_eq!(existing.sources.len(), 3);
        assert_eq!(existing.origin, "fr");
        assert!(catalogue.channels.iter().all(|c| c.id != "iptv:france24.fr"));

        let mut prefixed = empty_catalogue();
        prefixed.channels.push(channel(
            "iptv:traceivoire.ci",
            "Old Trace",
            "ci",
            "",
            &["https://old.example/trace.m3u8"],
        ));
        merge_into(&mut prefixed, SAMPLE);
        let trace = prefixed
            .channels
            .iter()
            .find(|c| c.id == "iptv:traceivoire.ci")
            .unwrap();
        assert_eq!(trace.iptv_org_id, "traceivoire.ci");
        assert_eq!(trace.sources.len(), 2);
        assert_catalogue_clean(&prefixed);
    }

    #[test]
    fn source_deduplication_trims_urls_and_keeps_first_source() {
        let mut catalogue = empty_catalogue();
        catalogue.channels.push(channel(
            "a",
            "A",
            "fr",
            "",
            &[
                " https://dup.example/live.m3u8 ",
                "https://dup.example/live.m3u8",
                "https://only-a.example/live.m3u8",
            ],
        ));
        catalogue.channels.push(channel(
            "b",
            "B",
            "fr",
            "",
            &["https://dup.example/live.m3u8"],
        ));
        catalogue.channels.push(channel("empty", "Empty", "fr", "", &["   "]));
        crate::reezn_live::drop_shared_sources(&mut catalogue);
        assert_eq!(catalogue.channels.len(), 1);
        let a = &catalogue.channels[0];
        assert_eq!(a.id, "a");
        assert_eq!(a.sources.len(), 1);
        assert_eq!(a.sources[0].url, "https://only-a.example/live.m3u8");
        assert_catalogue_clean(&catalogue);
    }

    #[test]
    fn randomized_merge_invariants_and_idempotence() {
        let mut seed = 0x9e3779b97f4a7c15_u64;
        let mut next = |bound: usize| -> usize {
            seed = seed
                .wrapping_mul(6364136223846793005)
                .wrapping_add(1442695040888963407);
            ((seed >> 33) as usize) % bound
        };
        for round in 0..250 {
            let mut catalogue = empty_catalogue();
            for index in 0..12 {
                let id = match next(3) {
                    0 => format!("old-{index}"),
                    1 => format!("iptv:keep{index}.example"),
                    _ => format!("channel-{index}"),
                };
                let iptv_org_id = if next(5) < 2 {
                    format!("brand{index}.tv")
                } else {
                    String::new()
                };
                let name = if next(3) == 0 {
                    "Same Name".to_string()
                } else {
                    format!("Channel {}", next(6))
                };
                let origin = ["fr", "us", "ci"][next(3)];
                let mut sources: Vec<LiveTvSource> = Vec::new();
                for _ in 0..1 + next(3) {
                    let url = format!("https://rand.example/u{}.m3u8", next(30));
                    if !sources.iter().any(|source| source.url == url) {
                        sources.push(LiveTvSource {
                            label: "Server".to_string(),
                            url,
                            ua: String::new(),
                            referer: String::new(),
                            cookies: String::new(),
                            clear_key_id: String::new(),
                            clear_key_val: String::new(),
                        });
                    }
                }
                let mut built = channel(&id, &name, origin, &iptv_org_id, &[]);
                built.sources = sources;
                catalogue.channels.push(built);
            }

            let mut playlist = String::from("#EXTM3U\n");
            for brand in 0..22 {
                let name = if brand % 4 == 0 {
                    "Same Name"
                } else {
                    match brand % 3 {
                        0 => "Channel 0",
                        1 => "Channel 1",
                        _ => "Other Name",
                    }
                };
                let feeds = ["SD", "HD", "SE", "DK", "France"];
                let feed = feeds[brand % feeds.len()];
                playlist.push_str(&format!(
                    "#EXTINF:-1 tvg-id=\"Brand{brand}.tv@{feed}\" group-title=\"General\",{name}\n"
                ));
                for _ in 0..1 + next(3) {
                    playlist.push_str(&format!(
                        "https://rand.example/u{}.m3u8\n",
                        next(30)
                    ));
                }
            }
            merge_into(&mut catalogue, &playlist);
            assert_catalogue_clean(&catalogue);
            let snapshot = serde_json::to_string(&catalogue).unwrap();
            merge_into(&mut catalogue, &playlist);
            assert_eq!(
                serde_json::to_string(&catalogue).unwrap(),
                snapshot,
                "round {round}: second merge must not change the catalogue"
            );
        }
    }

    #[test]
    fn adds_unmatched_iptv_channels_with_their_sources() {
        let mut catalogue = empty_catalogue();
        catalogue.channels.push(channel("old", "Old", "fr", "", &["https://old.example/a.m3u8"]));
        let playlist = concat!(
            "#EXTM3U\n",
            "#EXTINF:-1 tvg-id=\"A2iTV.it@SD\" tvg-logo=\"https://logo/a2i.png\" group-title=\"General\",A2i TV (720p)\n",
            "https://a2i.example/live.m3u8\n",
            "#EXTINF:-1 tvg-id=\"News12PlusNewYork.us@HD\" group-title=\"News\",News12+ New York (1080p)\n",
            "https://news.example/plus.m3u8\n",
            "#EXTINF:-1 tvg-id=\"News12NewYork.us@SD\" group-title=\"News\",News12 New York (1080p)\n",
            "https://news.example/plain.m3u8\n",
        );
        merge_into(&mut catalogue, playlist);
        assert_eq!(catalogue.channels.len(), 4);
        let a2i = catalogue.channels.iter().find(|c| c.iptv_org_id == "a2itv.it").unwrap();
        assert_eq!(a2i.id, "iptv:a2itv.it");
        assert_eq!(a2i.name, "A2i TV");
        assert_eq!(a2i.origin, "it");
        assert_eq!(a2i.logo, "https://logo/a2i.png");
        assert_eq!(a2i.sources[0].url, "https://a2i.example/live.m3u8");
        assert!(catalogue.channels.iter().any(|c| c.name == "News12+ New York"));
        assert!(catalogue.channels.iter().any(|c| c.name == "News12 New York"));
    }

    #[test]
    fn never_matches_by_name_country_or_collapses_same_name_ids() {
        let mut catalogue = empty_catalogue();
        catalogue.channels.push(channel(
            "canal-j",
            "Canal J",
            "",
            "",
            &["https://old.example/canalj.m3u8"],
        ));
        let playlist = concat!(
            "#EXTM3U\n",
            "#EXTINF:-1 tvg-id=\"CanalJ.fr@HD\" group-title=\"Kids\",Canal J (1080p)\n",
            "https://iptv.example/canalj.m3u8\n",
            "#EXTINF:-1 tvg-id=\"FTV.tw@SD\" group-title=\"General\",FTV Taiwan\n",
            "https://iptv.example/ftv1.m3u8\n",
            "#EXTINF:-1 tvg-id=\"FTVTaiwan.tw@SD\" group-title=\"General\",FTV Taiwan\n",
            "https://iptv.example/ftv2.m3u8\n",
        );
        merge_into(&mut catalogue, playlist);
        assert_eq!(catalogue.channels.len(), 4, "same names never merge different ids");
        let canal = catalogue.channels.iter().find(|c| c.id == "canal-j").unwrap();
        assert_eq!(canal.origin, "");
        assert_eq!(canal.iptv_org_id, "");
        assert_eq!(canal.sources.len(), 1);
        let canal_iptv = catalogue
            .channels
            .iter()
            .find(|c| c.id == "iptv:canalj.fr")
            .unwrap();
        assert_eq!(canal_iptv.origin, "fr");
        assert_eq!(canal_iptv.sources.len(), 1);
        let ftv = catalogue
            .channels
            .iter()
            .find(|c| c.iptv_org_id == "ftv.tw")
            .unwrap();
        assert_eq!(ftv.name, "FTV Taiwan");
        assert_eq!(ftv.origin, "tw");
        assert_eq!(ftv.sources.len(), 1);
        let other_ftv = catalogue
            .channels
            .iter()
            .find(|c| c.iptv_org_id == "ftvtaiwan.tw")
            .unwrap();
        assert_eq!(other_ftv.sources.len(), 1);
        assert_ne!(ftv.id, other_ftv.id);

        merge_into(&mut catalogue, playlist);
        assert_eq!(catalogue.channels.len(), 4);
        assert_eq!(
            catalogue.channels.iter().find(|c| c.id == "canal-j").unwrap().sources.len(),
            1
        );
        assert_eq!(
            catalogue.channels.iter().find(|c| c.iptv_org_id == "ftv.tw").unwrap().sources.len(),
            1
        );
    }

    #[test]
    fn matches_an_existing_channel_by_its_own_identifier() {
        let mut catalogue = empty_catalogue();
        catalogue.channels.push(channel(
            "France24.fr",
            "France 24",
            "fr",
            "",
            &["https://old.example/f24.m3u8"],
        ));
        merge_into(&mut catalogue, SAMPLE);
        let france = catalogue.channels.iter().find(|c| c.id == "France24.fr").unwrap();
        assert_eq!(france.iptv_org_id, "france24.fr");
        assert_eq!(france.sources.len(), 3);
        assert_eq!(
            catalogue.channels.iter().filter(|c| c.iptv_org_id == "france24.fr").count(),
            1
        );
    }

    #[test]
    fn refreshes_countries_and_categories_after_merge() {
        let mut catalogue = empty_catalogue();
        catalogue.categories = vec!["News".into()];
        catalogue.country_order = vec!["fr".into()];
        catalogue.channels.push(channel("old", "Old", "fr", "", &["https://old.example/a.m3u8"]));
        merge_into(&mut catalogue, SAMPLE);
        refresh_taxonomy(&mut catalogue);
        assert!(catalogue.country_order.contains(&"fr".to_string()));
        assert!(catalogue.country_order.contains(&"ci".to_string()));
        assert!(catalogue.categories.iter().any(|category| category == "News"));
        assert!(catalogue.categories.iter().any(|category| category == "Music"));
    }

    #[test]
    fn rejects_drm_and_keeps_cbcs_channel_names() {
        assert!(!unsupported_drm_url("https://cbcsports-live.lg.mncdn.com/cbcsports_live/cbcsports/playlist.m3u8"));
        assert!(!unsupported_drm_url("https://redperch.space/dramacardinalv2.php?id=cbcsofra"));
        assert!(!unsupported_drm_url("https://andro.evrenesoglu225.click/checklist/androstreamlivecbcs.m3u8"));
        assert!(unsupported_drm_url("https://fastlyrwb-live.cdn.intigral-ott.net/bpk-tv/DCF/wv-pr/manifest.mpd"));
        assert!(unsupported_drm_url("https://cdn.example/live/cbcs/manifest.mpd"));
        assert!(unsupported_drm_url("https://cdn.example/live/manifest.mpd?enc=cbcs"));
    }

    #[test]
    fn cameroon_playlist_refreshes_known_channels_and_adds_new_ones() {
        let mut catalogue = empty_catalogue();
        catalogue.channels.push(channel(
            "iptv:crtvsportsandentertainment.cm",
            "CRTV Sports and Entertainment SD",
            "cm",
            "crtvsportsandentertainment.cm@SD",
            &["https://old.example/crtv.m3u8"],
        ));
        let playlist = concat!(
            "#EXTM3U\n",
            "#EXTINF:-1 tvg-id=\"CRTVSportsandEntertainment.cm@SD\" group-title=\"Sports\",CRTV Sports and Entertainment SD\n",
            "#EXTVLCOPT:http-referrer=https://crtv.cm/live/crtv-sport\n",
            "https://new.example/crtv.m3u8\n",
            "#EXTINF:-1 tvg-id=\"NewCamTV.cm@SD\" group-title=\"News\",New Cam TV\n",
            "https://new.example/newcam.m3u8\n",
        );
        merge_into(&mut catalogue, playlist);
        let crtv = catalogue
            .channels
            .iter()
            .find(|channel| channel.id == "iptv:crtvsportsandentertainment.cm")
            .unwrap();
        assert_eq!(crtv.sources.len(), 2);
        let added = crtv
            .sources
            .iter()
            .find(|source| source.url == "https://new.example/crtv.m3u8")
            .unwrap();
        assert_eq!(added.referer, "https://crtv.cm/live/crtv-sport");
        let new_channel = catalogue
            .channels
            .iter()
            .find(|channel| channel.id == "iptv:newcamtv.cm")
            .expect("new Cameroon channel");
        assert_eq!(new_channel.origin, "cm");
        let count = catalogue.channels.len();
        let sources = catalogue.channels.iter().map(|c| c.sources.len()).sum::<usize>();
        merge_into(&mut catalogue, playlist);
        assert_eq!(catalogue.channels.len(), count);
        assert_eq!(catalogue.channels.iter().map(|c| c.sources.len()).sum::<usize>(), sources);
    }

    #[tokio::test]
    #[ignore = "live: iptv-org playlist refresh and merge"]
    async fn live_iptv_org_playlist_merges_without_duplicates() {
        use freeflix_http::WreqHttpClient;

        let http: Arc<dyn HttpClient> = Arc::new(WreqHttpClient::new().unwrap());
        let body = fetch(&http).await.expect("iptv-org playlist");
        let brands = parse_brands(&body);
        println!("iptv-org playlist: {} octets, {} chaînes", body.len(), brands.len());
        assert!(brands.len() > 9000);

        let catalogue = crate::reezn_live::catalogue(false)
            .await
            .expect("catalogue Live TV");
        assert_catalogue_clean(&catalogue);
        let unique_ids: HashSet<&str> = catalogue.channels.iter().map(|c| c.id.as_str()).collect();
        assert_eq!(unique_ids.len(), catalogue.channels.len(), "no duplicate channel ids");
        let iptv_only = catalogue
            .channels
            .iter()
            .filter(|channel| channel.id.starts_with(CHANNEL_PREFIX))
            .count();
        println!(
            "catalogue fusionné: {} chaînes dont {} iptv-org, {} origines, {} catégories",
            catalogue.channels.len(),
            iptv_only,
            catalogue.country_order.len(),
            catalogue.categories.len()
        );
        assert!(catalogue.channels.len() > 12000);
        assert!(iptv_only > 7000);

        let sample = catalogue
            .channels
            .iter()
            .find(|channel| channel.id.starts_with(CHANNEL_PREFIX))
            .expect("an iptv-org channel");
        let found = crate::reezn_live::find_channel(&sample.id)
            .await
            .expect("find_channel finds iptv-org channels");
        assert_eq!(found.id, sample.id);
        assert_eq!(found.name, sample.name);
    }

    #[tokio::test]
    #[ignore = "live: cached catalogue after iptv-org merge"]
    async fn live_cached_catalogue_contains_iptv_org() {
        let catalogue = crate::reezn_live::catalogue(true)
            .await
            .expect("cached merged catalogue");
        let iptv_only = catalogue
            .channels
            .iter()
            .filter(|channel| channel.id.starts_with(CHANNEL_PREFIX))
            .count();
        println!(
            "cache relu: {} chaînes dont {} iptv-org",
            catalogue.channels.len(),
            iptv_only
        );
        assert!(catalogue.channels.len() > 12000);
        assert!(iptv_only > 7000);
    }

    #[tokio::test]
    #[ignore = "live: cached catalogue invariants and idempotence"]
    async fn live_cached_catalogue_is_clean_and_merge_is_idempotent() {
        let catalogue = crate::reezn_live::catalogue(true)
            .await
            .expect("cached merged catalogue");
        assert_catalogue_clean(&catalogue);
        let mut merged = catalogue.clone();
        if let Some(playlist) = read_cache() {
            merge_into(&mut merged, &playlist);
        }
        assert_eq!(
            serde_json::to_string(&merged).unwrap(),
            serde_json::to_string(&catalogue).unwrap(),
            "re-merging the cached playlist must not change the catalogue"
        );
    }

    #[tokio::test]
    #[ignore = "live: iptv-org playback smoke"]
    async fn live_iptv_org_playback_smoke() {
        use crate::api::media::{open_media, resolve_play};
        use freeflix_http::WreqHttpClient;

        let http: Arc<dyn HttpClient> = Arc::new(WreqHttpClient::new().unwrap());
        // Public iptv-org channels used to check the full open -> resolve ->
        // local proxy path. Several candidates keep the smoke test useful even
        // when a broadcaster is temporarily offline.
        let candidates = [
            "iptv:africanewsenglish.fr",
            "iptv:arte.de",
            "iptv:traceafrica.fr",
            "iptv:franceinfo.fr",
            "iptv:euronews.pl",
            "iptv:africa24.fr",
        ];
        let mut working = 0;
        for id in candidates {
            let opened = match open_media("FreeFlix Live".to_string(), id.to_string()).await {
                Ok(detail) => detail,
                Err(error) => {
                    println!("{id}: open failed: {error:#}");
                    continue;
                }
            };
            let Some(player) = opened.players.first().cloned() else {
                println!("{id}: no working quality");
                continue;
            };
            let resolved = match resolve_play("FreeFlix Live".to_string(), player.clone()).await {
                Ok(stream) => stream,
                Err(error) => {
                    println!("{id}: resolve failed: {error:#}");
                    continue;
                }
            };
            let local = match http.get(&resolved.url).await {
                Ok(response) => response,
                Err(error) => {
                    println!("{id}: local proxy failed: {error}");
                    continue;
                }
            };
            println!(
                "{id}: {} qualité(s), premier={} proxy HTTP {} ({} octets)",
                opened.players.len(),
                player.name,
                local.status,
                local.body.len()
            );
            if local.status == 200 && local.body.contains("#EXTM3U") {
                working += 1;
            }
        }
        assert!(working >= 2, "au moins deux chaînes iptv-org doivent jouer");
    }

    #[tokio::test]
    #[ignore = "live: iptv-org quality audit"]
    async fn live_iptv_org_quality_audit() {
        use crate::reezn_live::qualities;
        use freeflix_http::WreqHttpClient;

        let all = crate::reezn_live::catalogue(true).await.unwrap();
        let http: Arc<dyn HttpClient> = Arc::new(WreqHttpClient::new().unwrap());
        let mut sample: Vec<_> = all
            .channels
            .iter()
            .filter(|channel| channel.id.starts_with(CHANNEL_PREFIX))
            .step_by(83)
            .take(40)
            .cloned()
            .collect();
        sample.truncate(40);
        let results = futures::future::join_all(
            sample.iter().map(|channel| qualities(&http, channel)),
        )
        .await;
        let mut direct = 0;
        let mut empty = 0;
        let mut named = 0;
        for (channel, found) in sample.iter().zip(results) {
            let names: Vec<&str> = found.iter().map(|q| q.name.as_str()).collect();
            if found.is_empty() {
                empty += 1;
            } else if names.iter().all(|name| name.starts_with("Direct")) {
                direct += 1;
            } else {
                named += 1;
            }
            if found.is_empty() || names.iter().all(|name| name.starts_with("Direct")) {
                println!(
                    "{} [{}] {} sources -> {names:?} :: {:?}",
                    channel.name,
                    channel.origin,
                    channel.sources.len(),
                    channel.sources.iter().map(|s| s.url.as_str()).collect::<Vec<_>>()
                );
            }
        }
        println!("AUDIT sampled={} named={} direct={} empty={}", sample.len(), named, direct, empty);
    }
}
