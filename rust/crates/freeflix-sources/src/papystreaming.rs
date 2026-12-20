//! Papystreaming French TMDB search source.
//!
//! Port of the Python `scraping/papystreaming.py` search flow. Papystreaming is
//! a French, TMDB-based catalogue: every result card links to `/movie/<id>` or
//! `/tv/<id>`. This module only extracts the search cards (title, TMDB id,
//! media type, poster, year) so the app can resolve the actual stream through
//! the shared extractors (Vidlink/Hexa/…). The site's own player is JS-rendered
//! and is intentionally not scraped here.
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
//! * One GET to `https://papystreaming.fr/search?q=<query>` with the shared
//!   `HttpClient` browser fingerprint and cookie store. The client's own
//!   timeouts (30 s request / 10 s connect) bound the call; this module adds no
//!   retry and never blocks waiting on a challenge.
//! * `papystreaming.fr` is Cloudflare-protected. Network errors, non-200
//!   responses and challenge pages all yield an empty list (`Vec::new()`) so
//!   callers can show a "temporarily protected" message instead of hanging or
//!   failing the whole search.
//! * The base URL is fixed to the current portal; unlike the Python version it
//!   is not hot-patchable from `portals` config.
//! * Only server-rendered HTML cards are parsed: no JS execution, no pagination,
//!   and no TMDB metadata enrichment.

use std::collections::HashSet;
use std::sync::Arc;

use freeflix_http::HttpClient;
use regex::Regex;
use scraper::{Html, Selector};

/// Current Papystreaming portal, matching the Python `portals` fallback.
const BASE_URL: &str = "https://papystreaming.fr";

/// One search card from Papystreaming.
///
/// Mirrors the Python dict shape:
/// `{"title", "tmdb_id", "media_type", "poster", "year"}`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PapyResult {
    /// Clean title, preferably from the poster's `img alt`.
    pub title: String,
    /// TMDB id parsed from `/movie/<id>` or `/tv/<id>`.
    pub tmdb_id: i64,
    /// `"movie"` or `"tv"`.
    pub media_type: String,
    /// Absolute poster URL, or empty when the card has no usable image.
    pub poster: String,
    /// Four-digit release year found in the card text, or empty.
    pub year: String,
}

/// Search Papystreaming for `query`.
///
/// Returns the cards in page order, deduplicated by `(media_type, tmdb_id)`.
/// Any HTTP error, non-200 response or Cloudflare challenge returns an empty
/// vector rather than an error; the function performs at most one request and
/// does not retry.
pub async fn search(http: &Arc<dyn HttpClient>, query: &str) -> Vec<PapyResult> {
    let encoded = url::form_urlencoded::byte_serialize(query.as_bytes()).collect::<String>();
    let url = format!("{BASE_URL}/search?q={encoded}");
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
    parse_results(&response.body, BASE_URL)
}

/// Parse search-result cards from the result page HTML.
fn parse_results(body: &str, base: &str) -> Vec<PapyResult> {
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
        let results = parse_results(SEARCH_HTML, "https://papystreaming.fr");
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

    /// Real-network smoke test, ignored by default because papystreaming.fr is
    /// Cloudflare-protected and CI/offline environments should stay hermetic.
    /// The assertion only checks graceful behaviour and field invariants.
    #[tokio::test]
    #[ignore = "live network test; papystreaming.fr is Cloudflare-protected"]
    async fn live_search_returns_gracefully() {
        let http: Arc<dyn HttpClient> = match freeflix_http::WreqHttpClient::new() {
            Ok(client) => Arc::new(client),
            Err(_) => return,
        };
        let results = search(&http, "matrix").await;
        for result in &results {
            assert!(!result.title.is_empty());
            assert!(result.tmdb_id > 0);
            assert!(result.media_type == "movie" || result.media_type == "tv");
            assert!(result.year.is_empty() || result.year.len() == 4);
        }
    }
}
