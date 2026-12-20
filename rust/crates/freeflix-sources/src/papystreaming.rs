//! Papystreaming French TMDB search source.
//!
//! Port of the Python `scraping/papystreaming.py` search flow. The historic
//! TMDB front-end (`https://papystreaming.fr`) links every result card to
//! `/movie/<id>` or `/tv/<id>`. That front-end now sits behind a permanent
//! Cloudflare challenge, so the Rust port keeps the same fallback as the
//! Python scraper:
//!
//! 1. Try the historic `GET /search?q=...` cards. Each card already carries a
//!    TMDB id.
//! 2. If that yields nothing, query the live DLE mirrors
//!    (`papystreaming.group`, `papystreaminghd.net`) through their classic
//!    `POST /engine/ajax/search.php` endpoint. DLE only gives titles (and
//!    years), so each row is matched against Cinemeta; its `moviedb_id` becomes
//!    the TMDB id used by GoldenMS to resolve the stream.
//!
//! DLE rows are filtered like the Python version: trailing `(Film)`/`(Série)`
//! markers and years are stripped, truncated (`...` / ` …`) titles and rows
//! missing a query token are dropped, and only the first eight rows are
//! enriched. Results are deduplicated by `(media_type, tmdb_id)`.
//!
//! # Public API
//!
//! ```ignore
//! use std::sync::Arc;
//! use freeflix_http::HttpClient;
//! use freeflix_sources::papystreaming::{search, PapyResult};
//!
//! # async fn demo(http: Arc<dyn HttpClient>) {
//! let results: Vec<PapyResult> = search(&http, "matrix").await;
//! # let _ = results;
//! # }
//! ```
//!
//! # Limits
//!
//! * The shared `HttpClient` browser fingerprint and cookie store are used for
//!   every request. Its configured timeouts bound each request; this module
//!   adds no retry and never waits on a Cloudflare challenge.
//! * Network errors, non-200 responses and challenge pages fail softly at each
//!   stage (`Vec::new()` for that stage). If both the historic front-end and
//!   the mirrors fail, `search` returns an empty vector.
//! * The mirrors are contacted sequentially. Each of the first eight DLE rows
//!   triggers up to three Cinemeta GETs (movie catalogue, series catalogue,
//!   detail), limited to four concurrent lookups. There is no `httpcache`
//!   layer, unlike the Python scraper: every call hits the network.
//! * The base URL and mirror list are fixed in this module; they are not
//!   hot-patchable through the Python `portals` config.
//! * Only server-rendered HTML is parsed. No JS execution, no pagination and no
//!   TMDB metadata beyond the TMDB id and poster supplied by Cinemeta.

use std::collections::HashSet;
use std::sync::Arc;

use freeflix_http::HttpClient;
use futures::stream::StreamExt as _;
use regex::Regex;
use scraper::{Html, Selector};
use serde_json::Value;

/// Historic Papystreaming portal, matching the Python `portals` fallback.
const BASE_URL: &str = "https://papystreaming.fr";

/// Live DLE mirrors of the brand, tried when the historic front-end is blocked.
const DLE_MIRRORS: &[&str] = &["https://papystreaming.group", "https://papystreaminghd.net"];

/// Cinemeta metadata endpoint, used to turn DLE titles into TMDB ids.
const CINEMETA_BASE: &str = "https://v3-cinemeta.strem.io";

/// One search card from Papystreaming.
///
/// Mirrors the Python dict shape:
/// `{"title", "tmdb_id", "media_type", "poster", "year"}`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PapyResult {
    /// Clean title, from the TMDB card's `img alt` or the DLE row title.
    pub title: String,
    /// TMDB id parsed from `/movie/<id>` / `/tv/<id>`, or from Cinemeta.
    pub tmdb_id: i64,
    /// `"movie"` or `"tv"`.
    pub media_type: String,
    /// Absolute poster URL, or empty when no poster was found.
    pub poster: String,
    /// Four-digit release year from the card/DLE title, or empty.
    pub year: String,
}

/// Search Papystreaming for `query`.
///
/// Tries the historic TMDB front-end first, then the live DLE mirrors resolved
/// through Cinemeta. Returns the cards in page order, deduplicated by
/// `(media_type, tmdb_id)`. Any HTTP error, non-200 response or Cloudflare
/// challenge simply yields no result for that stage; the function never
/// returns an error and never retries a request.
pub async fn search(http: &Arc<dyn HttpClient>, query: &str) -> Vec<PapyResult> {
    let results = search_tmdb(http, query).await;
    if !results.is_empty() {
        return results;
    }

    // The historic front-end is dead: use the live DLE mirrors. Their titles
    // are resolved to TMDB ids through Cinemeta so GoldenMS can fetch streams.
    for mirror in DLE_MIRRORS {
        let mirror = mirror.trim_end_matches('/');
        if mirror == BASE_URL.trim_end_matches('/') {
            continue; // already tried as the TMDB front-end above
        }
        let rows = dle_search(http, mirror, query).await;
        if rows.is_empty() {
            continue;
        }
        let enriched = enrich_dle(http, &rows).await;
        if !enriched.is_empty() {
            return enriched;
        }
    }
    Vec::new()
}

// ── Historic TMDB front-end ──────────────────────────────────────────

/// Search the historic TMDB front-end (`/search?q=...`).
async fn search_tmdb(http: &Arc<dyn HttpClient>, query: &str) -> Vec<PapyResult> {
    let url = format!("{BASE_URL}/search?q={}", python_quote(query));
    let referer = format!("{BASE_URL}/");

    let response = match http
        .get_with_headers(&url, &[("Referer", referer.as_str())])
        .await
    {
        Ok(response) => response,
        Err(_) => return Vec::new(),
    };
    if response.status != 200 || is_cloudflare_challenge(&response.body) {
        return Vec::new();
    }
    parse_tmdb_results(&response.body, BASE_URL)
}

/// Parse search-result cards from the historic result page HTML.
fn parse_tmdb_results(body: &str, base: &str) -> Vec<PapyResult> {
    let card_re = Regex::new(r"/(movie|tv)/(\d+)(?:[/?#]|$)").expect("static card regex");
    let year_re = Regex::new(r"\b(?:19|20)\d{2}\b").expect("static year regex");
    // Fallback title cleanup: the anchor text looks like
    // "Film 8.2 Matrix 1999" / "Série 6.1 Dark 2017".
    let prefix_re = Regex::new(r"^(?:Film|S[ée]rie)\s+[\d.]+\s*").expect("static prefix regex");
    let anchor_sel = Selector::parse("a[href]").expect("static anchor selector");
    let img_sel = Selector::parse("img").expect("static image selector");

    let document = Html::parse_document(body);
    let mut seen: HashSet<(String, String)> = HashSet::new();
    let mut results = Vec::new();

    for anchor in document.select(&anchor_sel) {
        let href = anchor.value().attr("href").unwrap_or("");
        let Some(caps) = card_re.captures(href) else {
            continue;
        };
        let media_type = caps.get(1).expect("media type capture").as_str();
        let tmdb_id_raw = caps.get(2).expect("tmdb id capture").as_str();
        let key = (media_type.to_string(), tmdb_id_raw.to_string());
        if seen.contains(&key) {
            continue;
        }

        let img = anchor.select(&img_sel).next();
        let raw = clean_text(&anchor.text().collect::<Vec<_>>().join(" "));
        let year = year_re
            .find(&raw)
            .map(|matched| matched.as_str().to_string())
            .unwrap_or_default();

        let alt_title = img
            .and_then(|img| img.value().attr("alt"))
            .map(str::trim)
            .unwrap_or("");
        let title = if alt_title.is_empty() {
            let without_prefix = prefix_re.replace(&raw, "");
            let without_year = year_re.replace_all(&without_prefix, "");
            clean_text(without_year.trim_matches(|c| c == ' ' || c == '-' || c == '·'))
        } else {
            alt_title.to_string()
        };
        if title.is_empty() {
            continue;
        }

        let Ok(tmdb_id) = tmdb_id_raw.parse::<i64>() else {
            continue;
        };
        let poster = match img {
            Some(img) => {
                let img = img.value();
                let src = img
                    .attr("src")
                    .or_else(|| img.attr("data-src"))
                    .or_else(|| img.attr("data-lazy-src"))
                    .unwrap_or("");
                absolute_poster(base, src)
            }
            None => String::new(),
        };

        seen.insert(key);
        results.push(PapyResult {
            title,
            tmdb_id,
            media_type: media_type.to_string(),
            poster,
            year,
        });
    }
    results
}

// ── DLE mirrors fallback ─────────────────────────────────────────────

/// One `(title, year, url)` row returned by a DLE mirror's AJAX search.
struct DleRow {
    title: String,
    year: String,
    /// Mirror result page URL. Not exposed in `PapyResult` (streams are
    /// resolved by TMDB id), kept for parity with the Python scraper.
    #[allow(dead_code)]
    url: String,
}

/// Query one DLE mirror through `/engine/ajax/search.php`.
///
/// The endpoint is a form POST despite the shared client method being named
/// `post_json`; the explicit `Content-Type` header selects form encoding.
async fn dle_search(http: &Arc<dyn HttpClient>, base: &str, query: &str) -> Vec<DleRow> {
    let base = base.trim_end_matches('/');
    let form = url::form_urlencoded::Serializer::new(String::new())
        .append_pair("query", query)
        .append_pair("story", query)
        .append_pair("do", "search")
        .append_pair("subaction", "search")
        .finish();
    let referer = format!("{base}/");
    let url = format!("{base}/engine/ajax/search.php");
    let headers = [
        ("Content-Type", "application/x-www-form-urlencoded"),
        ("X-Requested-With", "XMLHttpRequest"),
        ("Referer", referer.as_str()),
    ];

    let response = match http.post_json(&url, &headers, &form).await {
        Ok(response) => response,
        Err(_) => return Vec::new(),
    };
    if response.status != 200 || is_cloudflare_challenge(&response.body) {
        return Vec::new();
    }
    parse_dle_results(&response.body, base, query)
}

/// Parse DLE AJAX search cards into `(title, year, url)` rows.
fn parse_dle_results(body: &str, base: &str, query: &str) -> Vec<DleRow> {
    let card_re = Regex::new(r"/\d+-[^/]+\.html(?:$|\?)").expect("static DLE card regex");
    let year_re = Regex::new(r"\b(?:19|20)\d{2}\b").expect("static year regex");
    let suffix_re =
        Regex::new(r"(?i)\s*\((?:s[ée]ries?|films?)(?:\s+tv)?\)\s*$").expect("static suffix regex");
    let anchor_sel = Selector::parse("a[href]").expect("static anchor selector");
    let heading_sel = Selector::parse(".searchheading").expect("static heading selector");

    let normalized_query = normalize_title(query);
    let want_tokens: Vec<&str> = normalized_query.split_whitespace().collect();
    let base = base.trim_end_matches('/');
    let document = Html::parse_document(body);
    let mut seen: HashSet<String> = HashSet::new();
    let mut rows = Vec::new();

    for anchor in document.select(&anchor_sel) {
        let href = anchor.value().attr("href").unwrap_or("");
        if !card_re.is_match(href) || seen.contains(href) {
            continue;
        }

        let heading = anchor.select(&heading_sel).next().unwrap_or(anchor);
        let mut title = clean_text(&heading.text().collect::<Vec<_>>().join(" "));
        if title.is_empty() {
            continue;
        }
        title = suffix_re.replace(&title, "").trim().to_string();
        // DLE truncates long titles with "..." / " …"; they cannot be matched
        // reliably against Cinemeta, so drop them.
        if title.is_empty() || title.contains("...") || title.contains(" …") {
            continue;
        }

        let year = year_re
            .find(&title)
            .map(|matched| matched.as_str().to_string())
            .unwrap_or_default();
        if !year.is_empty() {
            let trailing_year_re = Regex::new(&format!(r"\s*\(?{}\)?\s*$", regex::escape(&year)))
                .expect("dynamic year regex");
            title = trailing_year_re.replace(&title, "").trim().to_string();
        }
        if title.is_empty() {
            continue;
        }

        // The endpoint also returns generic/popular rows when nothing
        // matches; keep only rows that actually contain every query token.
        if !want_tokens.is_empty() {
            let normalized = normalize_title(&title);
            let words: Vec<&str> = normalized.split_whitespace().collect();
            if !want_tokens.iter().all(|token| words.contains(token)) {
                continue;
            }
        }

        let url = if href.starts_with("http://") || href.starts_with("https://") {
            href.to_string()
        } else if href.starts_with('/') {
            format!("{base}{href}")
        } else {
            format!("{base}/{href}")
        };
        seen.insert(href.to_string());
        rows.push(DleRow { title, year, url });
    }
    rows
}

// ── Cinemeta resolution ──────────────────────────────────────────────

/// TMDB id, media type and poster resolved through Cinemeta.
struct CinemetaMeta {
    tmdb_id: i64,
    media_type: &'static str,
    poster: String,
}

/// Resolve a DLE title/year to a TMDB id through Cinemeta.
///
/// Mirrors the Python `_cinemeta_lookup`: search the movie catalogue, then the
/// series catalogue, accept exact or leading-article-adjusted prefix matches,
/// prefer a candidate whose release year contains the DLE year, and otherwise
/// fall back to the first exact title match.
async fn cinemeta_lookup(
    http: &Arc<dyn HttpClient>,
    title: &str,
    year: &str,
) -> Option<CinemetaMeta> {
    let want = normalize_title(title);
    let year = year.trim();
    // First exact-title candidate whose year did not match (mirror typo or
    // missing release info).
    let mut fallback: Option<(String, &'static str, String, String)> = None;

    for (catalog_type, kind) in [("movie", "movie"), ("series", "tv")] {
        let url = format!(
            "{CINEMETA_BASE}/catalog/{catalog_type}/top/search={}.json",
            python_quote(title)
        );
        let response = match http.get(&url).await {
            Ok(response) => response,
            Err(_) => continue,
        };
        let Ok(value) = serde_json::from_str::<Value>(&response.body) else {
            continue;
        };
        let Some(metas) = value.get("metas").and_then(Value::as_array) else {
            continue;
        };
        for meta in metas {
            let candidate = normalize_title(&json_string(meta.get("name")));
            if !title_matches(&want, &candidate) {
                continue;
            }
            let release = {
                let release = json_string(meta.get("releaseInfo"));
                if release.is_empty() {
                    json_string(meta.get("year"))
                } else {
                    release
                }
            };
            let meta_id = json_string(meta.get("id"));
            if meta_id.is_empty() {
                continue;
            }
            let poster = json_string(meta.get("poster"));
            if !year.is_empty() && release.contains(year) {
                if let Some(found) =
                    cinemeta_detail(http, catalog_type, kind, &meta_id, &poster).await
                {
                    return Some(found);
                }
            } else if fallback.is_none() {
                fallback = Some((catalog_type.to_string(), kind, meta_id, poster));
            }
        }
    }

    match fallback {
        Some((catalog_type, kind, meta_id, poster)) => {
            cinemeta_detail(http, &catalog_type, kind, &meta_id, &poster).await
        }
        None => None,
    }
}

/// Fetch `/meta/<type>/<id>.json` and read its `moviedb_id`/poster.
async fn cinemeta_detail(
    http: &Arc<dyn HttpClient>,
    catalog_type: &str,
    kind: &'static str,
    meta_id: &str,
    fallback_poster: &str,
) -> Option<CinemetaMeta> {
    let url = format!("{CINEMETA_BASE}/meta/{catalog_type}/{meta_id}.json");
    let response = http.get(&url).await.ok()?;
    let value: Value = serde_json::from_str(&response.body).ok()?;
    let meta = value.get("meta")?;
    let tmdb_id = json_i64(meta.get("moviedb_id"))?;
    if tmdb_id <= 0 {
        return None;
    }
    let poster = {
        let found = json_string(meta.get("poster"));
        if found.is_empty() {
            fallback_poster.to_string()
        } else {
            found
        }
    };
    Some(CinemetaMeta {
        tmdb_id,
        media_type: kind,
        poster,
    })
}

/// Attach `tmdb_id`/`media_type`/poster to DLE rows, dropping unplayable ones.
async fn enrich_dle(http: &Arc<dyn HttpClient>, rows: &[DleRow]) -> Vec<PapyResult> {
    let rows = &rows[..rows.len().min(8)];
    // Keep the Python scraper's budget: at most four concurrent lookups.
    let mut lookups: Vec<(usize, Option<CinemetaMeta>)> =
        futures::stream::iter(rows.iter().enumerate().map(|(index, row)| async move {
            (index, cinemeta_lookup(http, &row.title, &row.year).await)
        }))
        .buffer_unordered(4)
        .collect()
        .await;
    lookups.sort_by_key(|(index, _)| *index);

    let mut seen: HashSet<(String, i64)> = HashSet::new();
    let mut results = Vec::new();
    for (index, lookup) in lookups {
        let Some(meta) = lookup else {
            continue;
        };
        let key = (meta.media_type.to_string(), meta.tmdb_id);
        if !seen.insert(key) {
            continue;
        }
        let row = &rows[index];
        results.push(PapyResult {
            title: row.title.clone(),
            tmdb_id: meta.tmdb_id,
            media_type: meta.media_type.to_string(),
            poster: meta.poster,
            year: row.year.clone(),
        });
    }
    results
}

// ── Title normalization ──────────────────────────────────────────────

/// Port of the Python `_norm_title`: lowercase, strip accents/combining marks,
/// keep only `[a-z0-9]` tokens, and drop a leading article (`the`, `le`, ...).
///
/// Rust's standard library has no NFKD normalizer, so the common Latin
/// precomposed accents are folded explicitly and combining marks are ignored.
fn normalize_title(text: &str) -> String {
    let mut folded = String::with_capacity(text.len());
    for ch in text.chars().flat_map(char::to_lowercase) {
        if is_combining_mark(ch) {
            continue;
        }
        folded.push(fold_latin_char(ch));
    }

    let mut normalized = String::with_capacity(folded.len());
    let mut pending_space = false;
    for ch in folded.chars() {
        if ch.is_ascii_lowercase() || ch.is_ascii_digit() {
            if pending_space && !normalized.is_empty() {
                normalized.push(' ');
            }
            normalized.push(ch);
            pending_space = false;
        } else {
            pending_space = true;
        }
    }

    if let Some((first, rest)) = normalized.split_once(' ') {
        if matches!(first, "the" | "le" | "la" | "les" | "un" | "une" | "des") {
            return rest.to_string();
        }
    }
    normalized
}

fn is_combining_mark(ch: char) -> bool {
    matches!(
        ch as u32,
        0x0300..=0x036F | 0x1AB0..=0x1AFF | 0x1DC0..=0x1DFF | 0x20D0..=0x20FF | 0xFE20..=0xFE2F
    )
}

/// Fold the common Latin accented letters to their ASCII base letter.
///
/// Ligatures/stroked letters that NFKD does not decompose (`œ`, `ø`, `ß`, ...)
/// are intentionally left alone: the normalization loop turns them into
/// separators, matching the Python regex `[^a-z0-9]+`.
fn fold_latin_char(ch: char) -> char {
    match ch {
        'à' | 'á' | 'â' | 'ã' | 'ä' | 'å' | 'ā' | 'ă' | 'ą' | 'ǎ' | 'ǟ' | 'ǡ' | 'ǻ' | 'ȁ' | 'ȃ'
        | 'ȧ' => 'a',
        'ç' | 'ć' | 'ĉ' | 'ċ' | 'č' => 'c',
        'ď' => 'd',
        'è' | 'é' | 'ê' | 'ë' | 'ē' | 'ĕ' | 'ė' | 'ę' | 'ě' | 'ȅ' | 'ȇ' | 'ȩ' => 'e',
        'ĝ' | 'ğ' | 'ġ' | 'ģ' => 'g',
        'ĥ' => 'h',
        'ì' | 'í' | 'î' | 'ï' | 'ĩ' | 'ī' | 'ĭ' | 'į' | 'ǐ' | 'ȉ' | 'ȋ' => 'i',
        'ĵ' => 'j',
        'ķ' => 'k',
        'ĺ' | 'ļ' | 'ľ' | 'ŀ' => 'l',
        'ñ' | 'ń' | 'ņ' | 'ň' | 'ǹ' | 'ȵ' => 'n',
        'ò' | 'ó' | 'ô' | 'õ' | 'ö' | 'ō' | 'ŏ' | 'ő' | 'ǒ' | 'ǫ' | 'ǭ' | 'ȍ' | 'ȏ' | 'ȫ' | 'ȭ'
        | 'ȯ' | 'ȱ' => 'o',
        'ŕ' | 'ŗ' | 'ř' => 'r',
        'ś' | 'ŝ' | 'ş' | 'š' | 'ș' => 's',
        'ţ' | 'ť' | 'ŧ' => 't',
        'ù' | 'ú' | 'û' | 'ü' | 'ũ' | 'ū' | 'ŭ' | 'ů' | 'ű' | 'ų' | 'ǔ' | 'ǖ' | 'ǘ' | 'ǚ' | 'ǜ'
        | 'ȕ' | 'ȗ' => 'u',
        'ŵ' => 'w',
        'ý' | 'ÿ' | 'ŷ' | 'ȳ' => 'y',
        'ź' | 'ż' | 'ž' => 'z',
        other => other,
    }
}

/// Python-style title match: exact, or one title is a leading-article-adjusted
/// prefix of the other (`"The Matrix"` vs `"Matrix Reloaded"`).
fn title_matches(want: &str, candidate: &str) -> bool {
    if want.is_empty() || candidate.is_empty() {
        return false;
    }
    candidate == want
        || candidate
            .strip_prefix(want)
            .is_some_and(|rest| rest.starts_with(' '))
        || want
            .strip_prefix(candidate)
            .is_some_and(|rest| rest.starts_with(' '))
}

// ── JSON / URL helpers ───────────────────────────────────────────────

fn json_string(value: Option<&Value>) -> String {
    match value {
        Some(Value::String(text)) => text.clone(),
        Some(Value::Number(number)) => number.to_string(),
        _ => String::new(),
    }
}

fn json_i64(value: Option<&Value>) -> Option<i64> {
    match value {
        Some(Value::Number(number)) => number.as_i64(),
        Some(Value::String(text)) => text.trim().parse::<i64>().ok(),
        _ => None,
    }
}

/// Percent-encode like Python's `urllib.parse.quote` with its default safe
/// characters (`/` is left unencoded, spaces become `%20`).
fn python_quote(text: &str) -> String {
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

/// Resolve a poster URL the same way as the Python scraper:
/// `//…` becomes `https://…`, absolute URLs are kept, and relative paths are
/// prefixed with the portal origin.
fn absolute_poster(base: &str, value: &str) -> String {
    let value = value.trim();
    if value.is_empty() {
        return String::new();
    }
    if value.starts_with("//") {
        format!("https:{value}")
    } else if value.starts_with("http://") || value.starts_with("https://") {
        value.to_string()
    } else {
        format!(
            "{}/{}",
            base.trim_end_matches('/'),
            value.trim_start_matches('/')
        )
    }
}

/// Detect the challenge/interstitial bodies served by Cloudflare.
///
/// We do not try to bypass them: the Python app asks the user to retry later.
fn is_cloudflare_challenge(body: &str) -> bool {
    let lower = body.to_ascii_lowercase();
    (lower.contains("just a moment")
        && (lower.contains("challenge-platform") || lower.contains("cf-chl")))
        || lower.contains("attention required! | cloudflare")
        || lower.contains("cf-browser-verification")
}

fn clean_text(value: &str) -> String {
    value.split_whitespace().collect::<Vec<_>>().join(" ")
}

#[cfg(test)]
mod tests {
    use super::*;
    use freeflix_http::{HttpError, HttpResponse};

    const SEARCH_HTML: &str = r#"
      <html><body>
        <a href="/movie/603?utm_source=search">
          <img alt="The Matrix" src="//image.tmdb.org/t/p/w500/matrix.jpg">
          <span>Film 8.2 The Matrix 1999</span>
        </a>
        <a href="/movie/603/">
          <img alt="The Matrix duplicate" src="/dup.jpg">
          <span>Film 8.2 The Matrix 1999</span>
        </a>
        <a href="/tv/1399/#episodes">
          <img data-src="/posters/got.jpg">
          <span>Série 9.3 Game of Thrones 2011</span>
        </a>
        <a href="/tv/1399">
          <img alt="Game of Thrones" src="/again.jpg">
        </a>
        <a href="/movie/27205">
          <span>Film 8.8 Inception 2010</span>
        </a>
        <a href="/person/123"><img alt="Not a title" src="/nope.jpg"></a>
        <a href="/movie/999"><span>Film 7.0 1999</span></a>
      </body></html>
    "#;

    #[test]
    fn parses_cards_dedupes_and_resolves_posters() {
        let results = parse_tmdb_results(SEARCH_HTML, "https://papystreaming.fr");
        assert_eq!(results.len(), 3);

        assert_eq!(
            results[0],
            PapyResult {
                title: "The Matrix".to_string(),
                tmdb_id: 603,
                media_type: "movie".to_string(),
                poster: "https://image.tmdb.org/t/p/w500/matrix.jpg".to_string(),
                year: "1999".to_string(),
            }
        );
        assert_eq!(
            results[1],
            PapyResult {
                title: "Game of Thrones".to_string(),
                tmdb_id: 1399,
                media_type: "tv".to_string(),
                poster: "https://papystreaming.fr/posters/got.jpg".to_string(),
                year: "2011".to_string(),
            }
        );
        assert_eq!(
            results[2],
            PapyResult {
                title: "Inception".to_string(),
                tmdb_id: 27205,
                media_type: "movie".to_string(),
                poster: String::new(),
                year: "2010".to_string(),
            }
        );
    }

    const DLE_HTML: &str = r#"
      <html><body>
        <a href="/1234-the-matrix.html"><span class="searchheading">The Matrix (1999) (Film)</span></a>
        <a href="/1234-the-matrix.html"><span class="searchheading">The Matrix duplicate (Film)</span></a>
        <a href="/5678-inception.html"><span class="searchheading">Inception (2010) (Film)</span></a>
        <a href="/7777-matrix-reloaded.html?from=list"><span class="searchheading">The Matrix Reloaded (2003) (Film)</span></a>
        <a href="/8888-matrix-truncated.html"><span class="searchheading">The Matrix ... (Film)</span></a>
        <a href="/9999-matrix-ellipsis.html"><span class="searchheading">The Matrix … (Film)</span></a>
        <a href="/tags/matrix.html"><span class="searchheading">The Matrix tags</span></a>
        <a href="/4444-matrix-serie.html"><span class="searchheading">Matrix (Série TV)</span></a>
        <a href="https://papystreaminghd.net/5555-matrix-absolute.html"><span class="searchheading">Matrix Absolute (2020) (Film)</span></a>
      </body></html>
    "#;

    #[test]
    fn dle_cards_parse_clean_filter_and_dedupe() {
        let rows = parse_dle_results(DLE_HTML, "https://papystreaming.group", "matrix");
        assert_eq!(rows.len(), 4);

        assert_eq!(
            (
                rows[0].title.as_str(),
                rows[0].year.as_str(),
                rows[0].url.as_str()
            ),
            (
                "The Matrix",
                "1999",
                "https://papystreaming.group/1234-the-matrix.html"
            )
        );
        assert_eq!(
            (
                rows[1].title.as_str(),
                rows[1].year.as_str(),
                rows[1].url.as_str()
            ),
            (
                "The Matrix Reloaded",
                "2003",
                "https://papystreaming.group/7777-matrix-reloaded.html?from=list"
            )
        );
        assert_eq!(
            (
                rows[2].title.as_str(),
                rows[2].year.as_str(),
                rows[2].url.as_str()
            ),
            (
                "Matrix",
                "",
                "https://papystreaming.group/4444-matrix-serie.html"
            )
        );
        assert_eq!(
            (
                rows[3].title.as_str(),
                rows[3].year.as_str(),
                rows[3].url.as_str()
            ),
            (
                "Matrix Absolute",
                "2020",
                "https://papystreaminghd.net/5555-matrix-absolute.html"
            )
        );
    }

    #[test]
    fn title_normalization_and_matching_follow_python_rules() {
        assert_eq!(normalize_title("The Matrix"), "matrix");
        assert_eq!(
            normalize_title("Le Seigneur des Anneaux"),
            "seigneur des anneaux"
        );
        assert_eq!(normalize_title("Amélie"), "amelie");
        assert_eq!(normalize_title("Série Épée"), "serie epee");
        assert_eq!(normalize_title("L'Été / 100%"), "l ete 100");
        assert_eq!(normalize_title("The"), "the");
        assert_eq!(normalize_title(" Œuvre "), "uvre");

        assert!(title_matches("matrix", "matrix"));
        assert!(title_matches("matrix", "matrix reloaded"));
        assert!(title_matches("matrix reloaded", "matrix"));
        assert!(!title_matches("matrix", "matrixx"));
    }

    #[test]
    fn cloudflare_challenge_is_detected() {
        assert!(is_cloudflare_challenge(
            "<html><head><title>Just a moment...</title></head><body><script src=\"/cdn-cgi/challenge-platform/h/b/orchestrate/chl_page/v1\"></script></body></html>"
        ));
        assert!(is_cloudflare_challenge(
            "<title>Attention Required! | Cloudflare</title>"
        ));
        assert!(!is_cloudflare_challenge(
            "<html><body><a href=\"/movie/603\">ok</a></body></html>"
        ));
    }

    /// Fake client covering the Cloudflare-blocked front-end, one DLE mirror
    /// and the Cinemeta catalogue/detail responses.
    struct MockHttp;

    impl MockHttp {
        fn response(&self, url: &str) -> HttpResponse {
            let (status, body) = if url == "https://papystreaming.fr/search?q=matrix" {
                (403, String::new())
            } else if url == "https://papystreaming.group/engine/ajax/search.php" {
                (200, DLE_HTML.to_string())
            } else if url
                == "https://v3-cinemeta.strem.io/catalog/movie/top/search=The%20Matrix.json"
            {
                (
                    200,
                    r#"{"metas":[{"name":"The Matrix","releaseInfo":"1999","id":"tt0133093","poster":"https://img/catalog.jpg"}]}"#
                        .to_string(),
                )
            } else if url == "https://v3-cinemeta.strem.io/meta/movie/tt0133093.json" {
                (
                    200,
                    r#"{"meta":{"moviedb_id":603,"poster":"https://img/detail.jpg"}}"#.to_string(),
                )
            } else if url.starts_with("https://v3-cinemeta.strem.io/catalog/series/") {
                (200, r#"{"metas":[]}"#.to_string())
            } else {
                (404, String::new())
            };
            HttpResponse {
                status,
                final_url: url.to_string(),
                body,
            }
        }
    }

    #[async_trait::async_trait]
    impl HttpClient for MockHttp {
        async fn get(&self, url: &str) -> Result<HttpResponse, HttpError> {
            Ok(self.response(url))
        }

        async fn get_with_headers(
            &self,
            url: &str,
            _headers: &[(&str, &str)],
        ) -> Result<HttpResponse, HttpError> {
            Ok(self.response(url))
        }

        async fn post_json(
            &self,
            url: &str,
            _headers: &[(&str, &str)],
            _body: &str,
        ) -> Result<HttpResponse, HttpError> {
            Ok(self.response(url))
        }
    }

    #[tokio::test]
    async fn search_falls_back_to_dle_mirror_and_cinemeta() {
        let http: Arc<dyn HttpClient> = Arc::new(MockHttp);
        let results = search(&http, "matrix").await;
        assert_eq!(
            results,
            vec![PapyResult {
                title: "The Matrix".to_string(),
                tmdb_id: 603,
                media_type: "movie".to_string(),
                poster: "https://img/detail.jpg".to_string(),
                year: "1999".to_string(),
            }]
        );
    }

    /// Live DLE mirror smoke test. Ignored by default for hermetic CI.
    #[tokio::test]
    #[ignore = "live network test; requires papystreaming DLE mirrors"]
    async fn live_dle_mirrors_return_cards() {
        let http: Arc<dyn HttpClient> =
            Arc::new(freeflix_http::WreqHttpClient::new().expect("http client"));
        let mut rows = Vec::new();
        for mirror in DLE_MIRRORS {
            rows = dle_search(&http, mirror, "matrix").await;
            if !rows.is_empty() {
                break;
            }
        }
        assert!(
            !rows.is_empty(),
            "no DLE mirror returned cards (mirrors down or layout changed?)"
        );
        assert!(rows
            .iter()
            .all(|row| !row.title.is_empty() && row.url.starts_with("http")));
        eprintln!(
            "DLE rows: {} first = {} ({})",
            rows.len(),
            rows[0].title,
            rows[0].year
        );
    }

    /// Real-network smoke test for the full fallback (mirrors + Cinemeta).
    #[tokio::test]
    #[ignore = "live network test; requires papystreaming DLE mirrors + Cinemeta"]
    async fn live_search_returns_results_via_fallback() {
        let http: Arc<dyn HttpClient> =
            Arc::new(freeflix_http::WreqHttpClient::new().expect("http client"));
        let results = search(&http, "matrix").await;
        assert!(
            !results.is_empty(),
            "Papystreaming returned no results (mirrors/Cinemeta unavailable?)"
        );
        for result in &results {
            assert!(!result.title.is_empty());
            assert!(result.tmdb_id > 0);
            assert!(result.media_type == "movie" || result.media_type == "tv");
            assert!(result.year.is_empty() || result.year.len() == 4);
        }
        eprintln!(
            "Papystreaming results: {} first = {} ({})",
            results.len(),
            results[0].title,
            results[0].year
        );
    }
}
