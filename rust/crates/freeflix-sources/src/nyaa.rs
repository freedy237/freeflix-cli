//! Nyaa anime torrent RSS.
//!
//! Port of the search path of `src/freeflix_cli/scraping/nyaa.py`, using
//! Nyaa's RSS feed instead of scraping the HTML table. The feed exposes the
//! same metadata (title, size, seeders, leechers, category, info hash) and is
//! far less fragile than the table layout.
//!
//! # Public API
//!
//! * [`search`] – search `nyaa.si` in the "Anime — all" category (`c=1_0`)
//!   and return parsed [`NyaaItem`]s, sorted by seeders descending.
//! * [`size_to_bytes`] – convert an RSS size such as `"1.5 GiB"` to bytes
//!   (unknown formats return `0`).
//!
//! # Mapping
//!
//! * `title` ← `<title>` (CDATA stripped, XML entities decoded, whitespace
//!   collapsed).
//! * `link` ← `<link>`: the item's `.torrent` download URL (`guid` is only
//!   used as a fallback when `<link>` is missing). This is *not* the
//!   `nyaa.si/view/…` page URL.
//! * `magnet` ← built from `nyaa:infoHash` with the public trackers in
//!   [`TRACKERS`]; the RSS feed itself does not contain a magnet link.
//! * `size` ← `nyaa:size` (human-readable, e.g. `"14.5 GiB"`).
//! * `seeders` / `leechers` ← `nyaa:seeders` / `nyaa:leechers` (missing or
//!   non-numeric values become `0`).
//! * `date` ← `pubDate` converted to `YYYY-MM-DD`; malformed dates fall back
//!   to the first 10 characters of the raw value.
//! * `category` ← `nyaa:category` label (e.g. `"Anime - English-translated"`).
//!
//! Items without `nyaa:infoHash` are skipped (no usable magnet).
//!
//! # Limits
//!
//! * Only the default anime category is queried; category selection,
//!   trusted-only filtering, minimum seeders, pagination and result limits
//!   are not exposed yet.
//! * Nyaa ignores the RSS sort parameters (`s`/`o`), so results are sorted
//!   locally by seeders descending. The feed returns a single page of results
//!   (no pagination).
//! * No `last_error` equivalent: HTTP failures and Cloudflare challenge pages
//!   all yield an empty `Vec`. Error/network diagnostics are lost.
//! * `sukebei.nyaa.si` is not supported.
//! * The RSS feed is HTML-free but still parsed with regular expressions; a
//!   major feed layout change would require updating the tag regexes.

use std::sync::{Arc, OnceLock};

use freeflix_core::clean_text;
use freeflix_http::HttpClient;
use regex::Regex;
use serde::{Deserialize, Serialize};
use url::Url;

/// Nyaa base URL (the RSS feed is served from `/?page=rss`).
pub const NYAA_BASE: &str = "https://nyaa.si";
/// "Anime — all" category id used by the default search.
pub const DEFAULT_CATEGORY: &str = "1_0";
/// Public trackers baked into every magnet (same list as the YTS handler).
pub const TRACKERS: [&str; 5] = [
    "udp://tracker.opentrackr.org:1337/announce",
    "udp://open.tracker.cl:1337/announce",
    "udp://tracker.openbittorrent.com:6969/announce",
    "udp://exodus.desync.com:6969/announce",
    "udp://tracker.torrent.eu.org:451/announce",
];

const TAGS: [&str; 9] = [
    "title",
    "link",
    "guid",
    "pubDate",
    "nyaa:seeders",
    "nyaa:leechers",
    "nyaa:infoHash",
    "nyaa:size",
    "nyaa:category",
];

/// One Nyaa RSS search result.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct NyaaItem {
    pub title: String,
    /// `.torrent` download URL from the RSS `<link>` (or `<guid>` fallback).
    pub link: String,
    /// Magnet built from `nyaa:infoHash` and the public tracker list.
    pub magnet: String,
    /// Human-readable size, e.g. `"14.5 GiB"`.
    pub size: String,
    pub seeders: u32,
    pub leechers: u32,
    /// ISO date (`YYYY-MM-DD`) derived from `pubDate`.
    pub date: String,
    /// Nyaa category label, e.g. `"Anime - English-translated"`.
    pub category: String,
}

/// Percent-encode like Python `urllib.parse.quote(value, safe="")`.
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

/// Convert `"133.3 GiB"` to bytes. Unknown formats return `0`.
///
/// Supports the units emitted by Nyaa's RSS: `B`, `KiB`, `MiB`, `GiB`.
pub fn size_to_bytes(size: &str) -> u64 {
    static SIZE_RE: OnceLock<Regex> = OnceLock::new();
    let regex = SIZE_RE
        .get_or_init(|| Regex::new(r"^([\d.]+)\s*(GiB|MiB|KiB|B)$").expect("valid size regex"));
    let Some(captures) = regex.captures(size.trim()) else {
        return 0;
    };
    let Ok(value) = captures[1].parse::<f64>() else {
        return 0;
    };
    let multiplier: u64 = match &captures[2] {
        "B" => 1,
        "KiB" => 1024,
        "MiB" => 1024 * 1024,
        "GiB" => 1024 * 1024 * 1024,
        _ => return 0,
    };
    if !value.is_finite() || value < 0.0 {
        return 0;
    }
    (value * multiplier as f64) as u64
}

/// Compile/reuse the per-tag extraction regexes.
fn tag_regexes() -> &'static Vec<(&'static str, Regex)> {
    static REGEXES: OnceLock<Vec<(&'static str, Regex)>> = OnceLock::new();
    REGEXES.get_or_init(|| {
        TAGS.iter()
            .map(|tag| {
                let pattern = format!(
                    r"(?is)<{name}(?:\s[^>]*)?>(.*?)</{name}>",
                    name = regex::escape(tag)
                );
                (*tag, Regex::new(&pattern).expect("valid tag regex"))
            })
            .collect()
    })
}

fn strip_cdata(raw: &str) -> &str {
    if let Some(inner) = raw.strip_prefix("<![CDATA[") {
        if let Some(inner) = inner.strip_suffix("]]>") {
            return inner.trim();
        }
    }
    raw
}

/// Extract and decode the text of the first `<tag>…</tag>` in `block`.
fn tag_text(block: &str, name: &str) -> Option<String> {
    let regex = tag_regexes()
        .iter()
        .find_map(|(tag, regex)| (*tag == name).then_some(regex))?;
    let captures = regex.captures(block)?;
    let raw = captures.get(1)?.as_str().trim();
    let raw = strip_cdata(raw);
    Some(html_escape::decode_html_entities(raw).into_owned())
}

/// Convert an RSS `pubDate` (`"Sat, 13 Dec 2025 12:34:56 -0000"`) to
/// `YYYY-MM-DD`. Unknown formats keep the first 10 characters.
fn iso_date(raw: &str) -> String {
    static DATE_RE: OnceLock<Regex> = OnceLock::new();
    let regex = DATE_RE.get_or_init(|| {
        Regex::new(r"(\d{1,2})\s+([A-Za-z]{3})\s+(\d{4})").expect("valid date regex")
    });
    if let Some(captures) = regex.captures(raw) {
        let month = match captures[2].to_ascii_lowercase().as_str() {
            "jan" => Some("01"),
            "feb" => Some("02"),
            "mar" => Some("03"),
            "apr" => Some("04"),
            "may" => Some("05"),
            "jun" => Some("06"),
            "jul" => Some("07"),
            "aug" => Some("08"),
            "sep" => Some("09"),
            "oct" => Some("10"),
            "nov" => Some("11"),
            "dec" => Some("12"),
            _ => None,
        };
        if let (Ok(day), Some(month)) = (captures[1].parse::<u32>(), month) {
            return format!("{}-{}-{:02}", &captures[3], month, day);
        }
    }
    raw.trim().chars().take(10).collect()
}

fn parse_item(block: &str) -> Option<NyaaItem> {
    let title = clean_text(&tag_text(block, "title")?);
    let link = tag_text(block, "link")
        .or_else(|| tag_text(block, "guid"))
        .unwrap_or_default();
    let info_hash = tag_text(block, "nyaa:infoHash").unwrap_or_default();
    if info_hash.is_empty() {
        return None;
    }
    let size = clean_text(&tag_text(block, "nyaa:size").unwrap_or_default());
    let seeders = tag_text(block, "nyaa:seeders")
        .and_then(|value| value.trim().parse::<u32>().ok())
        .unwrap_or(0);
    let leechers = tag_text(block, "nyaa:leechers")
        .and_then(|value| value.trim().parse::<u32>().ok())
        .unwrap_or(0);
    let date = tag_text(block, "pubDate")
        .map(|value| iso_date(&value))
        .unwrap_or_default();
    let category = tag_text(block, "nyaa:category")
        .map(|value| clean_text(&value))
        .unwrap_or_default();
    let magnet = build_magnet(&info_hash, &title);

    Some(NyaaItem {
        title,
        link,
        magnet,
        size,
        seeders,
        leechers,
        date,
        category,
    })
}

fn parse_rss(xml: &str) -> Vec<NyaaItem> {
    static ITEM_RE: OnceLock<Regex> = OnceLock::new();
    let item_regex = ITEM_RE.get_or_init(|| {
        Regex::new(r"(?is)<item(?:\s[^>]*)?>(.*?)</item>").expect("valid item regex")
    });
    item_regex
        .captures_iter(xml)
        .filter_map(|captures| parse_item(captures.get(1)?.as_str()))
        .collect()
}

fn search_url(query: &str) -> Option<String> {
    let mut url = Url::parse(NYAA_BASE).ok()?;
    url.query_pairs_mut()
        .append_pair("page", "rss")
        .append_pair("f", "0")
        .append_pair("c", DEFAULT_CATEGORY)
        .append_pair("q", query)
        .append_pair("s", "seeders")
        .append_pair("o", "desc");
    Some(url.into())
}

/// Search Nyaa's RSS feed (anime category) and return results sorted by
/// seeders descending.
///
/// A blank query returns immediately without a request. HTTP failures, non-200
/// responses, Cloudflare challenge pages and malformed feeds all yield an
/// empty `Vec`.
pub async fn search(http: &Arc<dyn HttpClient>, query: &str) -> Vec<NyaaItem> {
    let query = query.trim();
    if query.is_empty() {
        return Vec::new();
    }
    let Some(url) = search_url(query) else {
        return Vec::new();
    };
    let Ok(response) = http.get(&url).await else {
        return Vec::new();
    };
    if response.status != 200 {
        return Vec::new();
    }
    let mut items = parse_rss(&response.body);
    // Nyaa's RSS endpoint ignores `s=seeders&o=desc`, so sort locally to keep
    // the Python scraper's ordering contract.
    items.sort_by(|left, right| right.seeders.cmp(&left.seeders));
    items
}

#[cfg(test)]
mod tests {
    use super::*;
    use freeflix_http::{HttpError, HttpResponse, WreqHttpClient};
    use std::collections::VecDeque;
    use std::sync::Mutex;

    const SAMPLE_RSS: &str = r#"<?xml version="1.0" encoding="UTF-8"?>
<rss xmlns:nyaa="https://nyaa.si/xmlns/nyaa" version="2.0">
  <channel>
    <title>Nyaa - test</title>
    <item>
      <title><![CDATA[[SubsPlease] Test &amp; More 1080p]]></title>
      <link>https://nyaa.si/download/123.torrent</link>
      <guid isPermaLink="true">https://nyaa.si/view/123</guid>
      <pubDate>Sat, 13 Dec 2025 12:34:56 -0000</pubDate>
      <nyaa:seeders>42</nyaa:seeders>
      <nyaa:leechers>7</nyaa:leechers>
      <nyaa:infoHash>abcdef0123456789abcdef0123456789abcdef01</nyaa:infoHash>
      <nyaa:category>Anime - English-translated</nyaa:category>
      <nyaa:size>1.5 GiB</nyaa:size>
    </item>
    <item>
      <title>[A &amp; B] 720p</title>
      <link>https://nyaa.si/download/124.torrent?x=1&amp;y=2</link>
      <guid isPermaLink="true">https://nyaa.si/view/124</guid>
      <pubDate>Sun, 14 Dec 2025 01:02:03 +0000</pubDate>
      <nyaa:leechers>3</nyaa:leechers>
      <nyaa:infoHash>ffeebbeeffeebbeeffeebbeeffeebbeeffeebbe</nyaa:infoHash>
      <nyaa:category>Anime - Non-English-translated</nyaa:category>
      <nyaa:size>700 MiB</nyaa:size>
    </item>
    <item>
      <title>Missing info hash</title>
      <link>https://nyaa.si/download/125.torrent</link>
      <pubDate>Sun, 14 Dec 2025 01:02:03 +0000</pubDate>
      <nyaa:seeders>999</nyaa:seeders>
    </item>
  </channel>
</rss>"#;

    fn ok(body: &str) -> Result<HttpResponse, HttpError> {
        Ok(HttpResponse {
            status: 200,
            final_url: "https://nyaa.si/?page=rss".to_string(),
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
    fn parses_rss_items() {
        let items = parse_rss(SAMPLE_RSS);
        assert_eq!(items.len(), 2);

        let first = &items[0];
        assert_eq!(first.title, "[SubsPlease] Test & More 1080p");
        assert_eq!(first.link, "https://nyaa.si/download/123.torrent");
        assert_eq!(first.size, "1.5 GiB");
        assert_eq!(first.seeders, 42);
        assert_eq!(first.leechers, 7);
        assert_eq!(first.date, "2025-12-13");
        assert_eq!(first.category, "Anime - English-translated");
        assert_eq!(
            first.magnet,
            concat!(
                "magnet:?xt=urn:btih:abcdef0123456789abcdef0123456789abcdef01",
                "&dn=%5BSubsPlease%5D%20Test%20%26%20More%201080p",
                "&tr=udp%3A%2F%2Ftracker.opentrackr.org%3A1337%2Fannounce",
                "&tr=udp%3A%2F%2Fopen.tracker.cl%3A1337%2Fannounce",
                "&tr=udp%3A%2F%2Ftracker.openbittorrent.com%3A6969%2Fannounce",
                "&tr=udp%3A%2F%2Fexodus.desync.com%3A6969%2Fannounce",
                "&tr=udp%3A%2F%2Ftracker.torrent.eu.org%3A451%2Fannounce"
            )
        );

        let second = &items[1];
        assert_eq!(second.title, "[A & B] 720p");
        assert_eq!(second.link, "https://nyaa.si/download/124.torrent?x=1&y=2");
        assert_eq!(second.seeders, 0);
        assert_eq!(second.leechers, 3);
        assert_eq!(second.date, "2025-12-14");
        assert_eq!(second.category, "Anime - Non-English-translated");
        assert_eq!(second.size, "700 MiB");
        assert!(second.magnet.starts_with("magnet:?xt=urn:btih:ffeebbee"));
    }

    #[test]
    fn missing_link_falls_back_to_guid() {
        let rss = r#"<item><title>No link</title><guid>https://nyaa.si/view/9</guid>
            <nyaa:infoHash>hash</nyaa:infoHash></item>"#;
        let parsed = parse_rss(rss);
        assert_eq!(parsed.len(), 1);
        assert_eq!(parsed[0].link, "https://nyaa.si/view/9");
    }

    #[test]
    fn converts_sizes_to_bytes() {
        assert_eq!(
            size_to_bytes("133.3 GiB"),
            (133.3_f64 * 1024.0_f64.powi(3)) as u64
        );
        assert_eq!(size_to_bytes("700 MiB"), 700 * 1024 * 1024);
        assert_eq!(size_to_bytes("1 KiB"), 1024);
        assert_eq!(size_to_bytes("512 B"), 512);
        assert_eq!(
            size_to_bytes("9.7 GiB"),
            (9.7_f64 * 1024.0_f64.powi(3)) as u64
        );
        assert_eq!(size_to_bytes("nonsense"), 0);
        assert_eq!(size_to_bytes(""), 0);
    }

    #[test]
    fn converts_rss_dates() {
        assert_eq!(iso_date("Sat, 13 Dec 2025 12:34:56 -0000"), "2025-12-13");
        assert_eq!(iso_date("Sun, 01 Jan 2026 00:00:00 +0000"), "2026-01-01");
        assert_eq!(iso_date("2025-03-26"), "2025-03-26");
        assert_eq!(iso_date(""), "");
    }

    #[test]
    fn malformed_feed_is_empty() {
        assert!(parse_rss("").is_empty());
        assert!(parse_rss("<rss><channel></channel></rss>").is_empty());
        assert!(parse_rss("<item><title>No hash</title></item>").is_empty());
    }

    #[tokio::test]
    async fn search_builds_rss_url_and_sorts_by_seeders() {
        let mut unsorted = String::from(SAMPLE_RSS);
        // Put the low-seeder item first to prove the local sort runs.
        unsorted = unsorted.replace(
            "<nyaa:seeders>42</nyaa:seeders>",
            "<nyaa:seeders>2</nyaa:seeders>",
        );
        unsorted = unsorted.replace(
            "<nyaa:leechers>3</nyaa:leechers>",
            "<nyaa:seeders>99</nyaa:seeders><nyaa:leechers>3</nyaa:leechers>",
        );
        let (mock, urls) = MockHttp::new(vec![ok(&unsorted)]);
        let http: Arc<dyn HttpClient> = Arc::new(mock);

        let items = search(&http, "one piece").await;

        assert_eq!(items.len(), 2);
        assert_eq!(items[0].title, "[A & B] 720p");
        assert_eq!(items[0].seeders, 99);
        assert_eq!(items[1].seeders, 2);
        let urls = urls.lock().unwrap();
        assert_eq!(urls.len(), 1);
        assert!(urls[0].starts_with("https://nyaa.si/?"));
        assert!(urls[0].contains("page=rss"));
        assert!(urls[0].contains("q=one+piece"));
        assert!(urls[0].contains("c=1_0"));
        assert!(urls[0].contains("f=0"));
        assert!(urls[0].contains("s=seeders"));
        assert!(urls[0].contains("o=desc"));
    }

    #[tokio::test]
    async fn blank_query_and_http_failures_return_empty() {
        let (mock, urls) = MockHttp::new(Vec::new());
        let http: Arc<dyn HttpClient> = Arc::new(mock);
        assert!(search(&http, "  ").await.is_empty());
        assert!(urls.lock().unwrap().is_empty());

        let (mock, urls) = MockHttp::new(vec![Err(HttpError::Request("down".to_string()))]);
        let http: Arc<dyn HttpClient> = Arc::new(mock);
        assert!(search(&http, "one piece").await.is_empty());
        assert_eq!(urls.lock().unwrap().len(), 1);

        let (mock, _) = MockHttp::new(vec![Ok(HttpResponse {
            status: 403,
            final_url: "https://nyaa.si/.well-known/security.txt".to_string(),
            body: "blocked".to_string(),
        })]);
        let http: Arc<dyn HttpClient> = Arc::new(mock);
        assert!(search(&http, "one piece").await.is_empty());
    }

    /// Live smoke test against nyaa.si's RSS endpoint.
    #[tokio::test]
    #[ignore = "requires network access to nyaa.si"]
    async fn network_search_smoke() {
        let http: Arc<dyn HttpClient> = Arc::new(WreqHttpClient::new().expect("client"));
        let items = search(&http, "one piece").await;
        assert!(
            !items.is_empty(),
            "no Nyaa RSS results; site may be blocked"
        );
        let item = &items[0];
        assert!(!item.title.is_empty());
        assert!(item.magnet.starts_with("magnet:?xt=urn:btih:"));
        assert!(items
            .windows(2)
            .all(|pair| pair[0].seeders >= pair[1].seeders));
    }
}
