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
const CACHE_FILE: &str = "live_tv_iptv_org.m3u";
const FETCH_TIMEOUT: Duration = Duration::from_secs(20);
const CHANNEL_PREFIX: &str = "iptv:";

/// Download the current iptv-org index playlist.
pub(crate) async fn fetch(http: &Arc<dyn HttpClient>) -> Result<String> {
    let response = tokio::time::timeout(
        FETCH_TIMEOUT,
        http.get_with_headers(
            PLAYLIST_URL,
            &[("Accept", "application/x-mpegURL,text/plain,*/*")],
        ),
    )
    .await
    .map_err(|_| anyhow!("iptv-org: délai dépassé"))?
    .map_err(|error| anyhow!("iptv-org: {error}"))?;
    if response.status != 200 {
        bail!("iptv-org: HTTP {}", response.status);
    }
    if !response.body.contains("#EXTM3U") || !response.body.contains("#EXTINF") {
        bail!("iptv-org: playlist invalide");
    }
    Ok(response.body)
}

fn cache_path() -> Option<PathBuf> {
    let directory = crate::api::state::state_dir().ok()?;
    Some(directory.join(CACHE_FILE))
}

/// Keep the raw playlist so the next launch works without the network.
pub(crate) fn write_cache(body: &str) -> Result<()> {
    let Some(path) = cache_path() else {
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

pub(crate) fn read_cache() -> Option<String> {
    let path = cache_path()?;
    let body = fs::read_to_string(&path).ok()?;
    (body.contains("#EXTM3U") && body.contains("#EXTINF")).then_some(body)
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
        let source = LiveTvSource {
            label: source_label(&stream.feed),
            url: stream.url,
            ua: stream.user_agent,
            referer: stream.referrer,
            cookies: String::new(),
            clear_key_id: String::new(),
            clear_key_val: String::new(),
        };
        if let Some(&index) = positions.get(&stream.base_id) {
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
            origin: country_of(&stream.base_id),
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
        positions.insert(stream.base_id, brands.len());
        brands.push(brand);
    }
    brands
}

fn parse_brands(body: &str) -> Vec<Brand> {
    group_streams(parse_streams(body))
}

fn fold_char(character: char) -> char {
    match character {
        'à' | 'á' | 'â' | 'ã' | 'ä' | 'å' => 'a',
        'ç' => 'c',
        'è' | 'é' | 'ê' | 'ë' => 'e',
        'ì' | 'í' | 'î' | 'ï' => 'i',
        'ñ' => 'n',
        'ò' | 'ó' | 'ô' | 'õ' | 'ö' => 'o',
        'ù' | 'ú' | 'û' | 'ü' => 'u',
        'ý' | 'ÿ' => 'y',
        'œ' => 'o',
        'æ' => 'a',
        'ß' => 's',
        other => other,
    }
}

/// Name used to compare a Reezn channel with an iptv-org one. Plus signs are
/// kept because "News12" and "News12+" are different channels.
fn normalize_name(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    let mut space = false;
    for lowered in raw.chars().flat_map(char::to_lowercase) {
        let folded = fold_char(lowered);
        if folded.is_ascii_alphanumeric() || folded == '+' {
            out.push(folded);
            space = false;
        } else if !space && !out.is_empty() {
            out.push(' ');
            space = true;
        }
    }
    out.trim().to_string()
}

fn origin_codes(raw: &str) -> Vec<String> {
    raw.split(',')
        .map(normalize_country)
        .filter(|code| !code.is_empty())
        .collect()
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
        iptv_org_id: brand.base_id.clone(),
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

/// Merge the playlist into a catalogue. Existing channels are matched by
/// iptv-org id first, then by normalised name and country (or by name when the
/// Reezn channel had no country); unmatched channels are added. Running it
/// twice keeps the same result.
pub(crate) fn merge_into(catalogue: &mut LiveTvCatalogue, playlist: &str) {
    let brands = parse_brands(playlist);
    if brands.is_empty() {
        return;
    }

    let mut by_iptv: HashMap<String, usize> = HashMap::new();
    let mut by_name_country: HashMap<(String, String), usize> = HashMap::new();
    let mut by_name_without_origin: HashMap<String, usize> = HashMap::new();
    let mut used_ids: HashSet<String> = HashSet::new();
    for (index, channel) in catalogue.channels.iter().enumerate() {
        used_ids.insert(channel.id.clone());
        if !channel.iptv_org_id.trim().is_empty() {
            by_iptv
                .entry(base_channel_id(&channel.iptv_org_id))
                .or_insert(index);
        }
        let name = normalize_name(&channel.name);
        if !name.is_empty() {
            let codes = origin_codes(&channel.origin);
            if codes.is_empty() {
                by_name_without_origin.entry(name).or_insert(index);
            } else {
                for code in codes {
                    by_name_country.entry((name.clone(), code)).or_insert(index);
                }
            }
        }
    }

    let mut additions: Vec<LiveTvChannel> = Vec::new();
    let mut added_name_country: HashMap<(String, String), usize> = HashMap::new();
    for brand in brands {
        let brand_name = normalize_name(&brand.name);
        let name_country = (brand_name.clone(), brand.origin.clone());
        let mut existing = by_iptv.get(&brand.base_id).copied();
        if existing.is_none() && !brand_name.is_empty() && !brand.origin.is_empty() {
            existing = by_name_country.get(&name_country).copied();
        }
        if existing.is_none() && !brand_name.is_empty() {
            existing = by_name_without_origin.get(&brand_name).copied();
        }
        if let Some(index) = existing {
            let channel = &mut catalogue.channels[index];
            if channel.iptv_org_id.trim().is_empty() {
                channel.iptv_org_id = brand.base_id.clone();
                by_iptv.entry(brand.base_id.clone()).or_insert(index);
            }
            if channel.origin.trim().is_empty() && !brand.origin.is_empty() {
                channel.origin = brand.origin.clone();
                if !brand_name.is_empty() {
                    by_name_country.entry(name_country).or_insert(index);
                }
            }
            if channel.logo.is_empty() && !brand.logo.is_empty() {
                channel.logo = brand.logo;
            }
            append_sources(channel, brand.streams);
            continue;
        }
        if brand.streams.is_empty() {
            continue;
        }
        if !brand_name.is_empty() && !name_country.1.is_empty() {
            if let Some(&added_index) = added_name_country.get(&name_country) {
                let global_index = catalogue.channels.len() + added_index;
                by_iptv
                    .entry(brand.base_id.clone())
                    .or_insert(global_index);
                append_sources(&mut additions[added_index], brand.streams);
                continue;
            }
        }
        let mut id = format!("{CHANNEL_PREFIX}{}", brand.base_id);
        while used_ids.contains(&id) {
            id.push('_');
        }
        used_ids.insert(id.clone());
        let added_index = additions.len();
        let global_index = catalogue.channels.len() + added_index;
        by_iptv
            .entry(brand.base_id.clone())
            .or_insert(global_index);
        if !brand_name.is_empty() && !brand.origin.is_empty() {
            added_name_country.insert(name_country, added_index);
        }
        additions.push(to_channel(&brand, id));
    }
    catalogue.channels.extend(additions);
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
        assert_eq!(catalogue.channels.len(), 2, "no new duplicate for matched channels");
        let france = catalogue.channels.iter().find(|c| c.id == "existing-id").unwrap();
        assert_eq!(france.sources.len(), 3, "new source added, existing URL kept once");
        assert_eq!(france.sources[2].label, "HD");
        let trace = catalogue.channels.iter().find(|c| c.id == "existing-name").unwrap();
        assert_eq!(trace.iptv_org_id, "traceivoire.ci");
        assert_eq!(trace.sources.len(), 2);

        merge_into(&mut catalogue, SAMPLE);
        assert_eq!(catalogue.channels.len(), 2, "second merge stays idempotent");
        assert_eq!(catalogue.channels.iter().find(|c| c.id == "existing-id").unwrap().sources.len(), 3);
        assert_eq!(catalogue.channels.iter().find(|c| c.id == "existing-name").unwrap().sources.len(), 2);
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
    fn matches_channels_without_origin_and_collapses_same_name_country() {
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
        assert_eq!(catalogue.channels.len(), 2, "no duplicate FTV Taiwan channel");
        let canal = catalogue.channels.iter().find(|c| c.id == "canal-j").unwrap();
        assert_eq!(canal.origin, "fr");
        assert_eq!(canal.iptv_org_id, "canalj.fr");
        assert_eq!(canal.sources.len(), 2);
        let ftv = catalogue
            .channels
            .iter()
            .find(|c| c.iptv_org_id == "ftv.tw")
            .unwrap();
        assert_eq!(ftv.name, "FTV Taiwan");
        assert_eq!(ftv.origin, "tw");
        assert_eq!(ftv.sources.len(), 2);
        assert!(!catalogue.channels.iter().any(|c| c.iptv_org_id == "ftvtaiwan.tw" && c.id != ftv.id));

        merge_into(&mut catalogue, playlist);
        assert_eq!(catalogue.channels.len(), 2);
        assert_eq!(
            catalogue.channels.iter().find(|c| c.id == "canal-j").unwrap().sources.len(),
            2
        );
        assert_eq!(
            catalogue.channels.iter().find(|c| c.iptv_org_id == "ftv.tw").unwrap().sources.len(),
            2
        );
    }

    #[test]
    fn normalises_names_without_losing_plus_signs() {
        assert_eq!(normalize_name("News12+ New York"), "news12+ new york");
        assert_ne!(normalize_name("EBS"), normalize_name("EBS+"));
        assert_eq!(normalize_name("3Cat Càmeres del temps"), "3cat cameres del temps");
        assert_eq!(normalize_name("beIN SPORTS 1"), "bein sports 1");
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
