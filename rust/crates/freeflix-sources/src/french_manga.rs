//! French-Manga source (port of the Python `scraping/french_manga.py`).
//!
//! The portal is a DLE (DataLife Engine) site. Two requests are needed:
//!
//! 1. `POST /engine/ajax/search.php` with a form body (`query=...`) returns the
//!    search cards. Each card is a `div.search-item` whose link lives in an
//!    `onclick` (`location.href='…'`) or, on some skins, in a plain `<a href>`.
//! 2. The series page carries the DLE news id (`data-newsid`, `data-news-id`
//!    or `newsid=…`), the poster (`og:image`, `data-affiche`, a TMDB URL or
//!    the `.fposter` image) and the title. The episode list then comes from
//!    `GET /engine/ajax/manga_episodes_api.php?id=<newsid>`, which returns
//!    `{"vf": {ep: {host: embed}}, "vostfr": {…}, "info": …}`.
//!
//! The Rust port keeps the players exactly as the API advertises them: dead
//! player hosts are **not** filtered out here (the resolver owns dead-host
//! handling), so a temporary outage of `vidzy`/`luluvid`/… cannot silently
//! empty an otherwise valid episode list.
//!
//! Limits compared with the Python scraper:
//!
//! * no `httpcache` layer (search and pages are fetched on each call);
//! * no Cloudflare/FlareSolverr cascade: the shared `HttpClient` is expected
//!   to provide the browser-like TLS fingerprint, and an anti-bot page is
//!   reported as an HTTP/parse error instead of being retried;
//! * network failures and missing news ids are surfaced as `Err` rather than
//!   being swallowed into an empty result (the Python scraper returns `[]` or
//!   a partial dict in those cases);
//! * episodes are labelled `Episode {number}` from the API key. The current
//!   API's per-episode `info` map (titles/posters) is ignored, matching the
//!   Python scraper, which only understood the legacy `info.title` shape.
//!
//! The API is deliberately small:
//!
//! ```no_run
//! # use std::sync::Arc;
//! # use freeflix_http::{HttpClient, WreqHttpClient};
//! # use freeflix_sources::french_manga::FrenchManga;
//! # async fn example() -> freeflix_core::Result<()> {
//! let http: Arc<dyn HttpClient> = Arc::new(WreqHttpClient::new().unwrap());
//! let source = FrenchManga::new(http, "https://w16.french-manga.net");
//! let results = source.search("naruto").await?;
//! if let Some(first) = results.first() {
//!     let show = source.show(&first.url).await?;
//!     for (language, episodes) in &show.languages {
//!         println!("{language}: {} episodes", episodes.len());
//!     }
//! }
//! # Ok(())
//! # }
//! ```

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use freeflix_core::{clean_text, Episode, Error, MediaMetadata, Player, Result, SearchResult};
use freeflix_http::HttpClient;
use regex::Regex;
use scraper::{ElementRef, Html, Selector};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use url::Url;

/// A series/film page resolved into its languages and players.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FrenchMangaShow {
    /// Series title (from the page's `data-title`/heading; API `info.title` as
    /// a last resort).
    pub title: String,
    /// Absolute poster URL (empty when the page has no poster).
    pub image: String,
    /// Editorial metadata scraped from the page. Missing values are empty.
    #[serde(default)]
    pub metadata: MediaMetadata,
    /// `vf` / `vostfr` -> numerically sorted episodes. Only languages that
    /// actually have at least one usable player are present.
    #[serde(default)]
    pub languages: BTreeMap<String, Vec<Episode>>,
}

pub struct FrenchManga {
    http: Arc<dyn HttpClient>,
    origin: String,
}

impl FrenchManga {
    pub fn new(http: Arc<dyn HttpClient>, origin: impl Into<String>) -> Self {
        Self {
            http,
            origin: origin.into().trim_end_matches('/').to_string(),
        }
    }

    pub fn origin(&self) -> &str {
        &self.origin
    }

    /// Search the DLE AJAX endpoint and return the result cards.
    pub async fn search(&self, query: &str) -> Result<Vec<SearchResult>> {
        let form = url::form_urlencoded::Serializer::new(String::new())
            .append_pair("query", query)
            .finish();
        let url = format!("{}/engine/ajax/search.php", self.origin);
        let referer = format!("{}/", self.origin);
        let headers = [
            ("Content-Type", "application/x-www-form-urlencoded"),
            ("X-Requested-With", "XMLHttpRequest"),
            ("Referer", referer.as_str()),
        ];
        let resp = self
            .http
            .post_json(&url, &headers, &form)
            .await
            .map_err(|error| Error::Http(error.to_string()))?;
        if resp.status != 200 {
            return Err(Error::Status {
                status: resp.status,
                url: resp.final_url,
            });
        }
        Ok(parse_search(&resp.body, &self.origin))
    }

    /// Load a series/film page and its episode API.
    ///
    /// A page without any news id is a parse error. A valid page whose API
    /// advertises no players yields `Ok` with an empty `languages` map.
    pub async fn show(&self, url: &str) -> Result<FrenchMangaShow> {
        let page_url = absolute_url(&self.origin, url);
        let referer = format!("{}/", self.origin);
        let resp = self
            .http
            .get_with_headers(&page_url, &[("Referer", referer.as_str())])
            .await
            .map_err(|error| Error::Http(error.to_string()))?;
        if resp.status != 200 {
            return Err(Error::Status {
                status: resp.status,
                url: resp.final_url,
            });
        }

        let doc = Html::parse_document(&resp.body);
        let page_url = if resp.final_url.is_empty() {
            page_url
        } else {
            resp.final_url.clone()
        };
        let news_id = extract_news_id(&doc, &resp.body);
        let title = extract_page_title(&doc);
        let image = extract_cover(&doc, &resp.body, &self.origin);
        let mut metadata = extract_metadata(&doc, &page_url);

        let Some(news_id) = news_id else {
            return Err(Error::Parse("French-Manga news id missing".to_string()));
        };

        let api_url = format!(
            "{}/engine/ajax/manga_episodes_api.php?id={}",
            self.origin, news_id
        );
        let api_resp = self
            .http
            .get_with_headers(
                &api_url,
                &[
                    ("X-Requested-With", "XMLHttpRequest"),
                    ("Referer", referer.as_str()),
                ],
            )
            .await
            .map_err(|error| Error::Http(error.to_string()))?;
        if api_resp.status != 200 {
            return Err(Error::Status {
                status: api_resp.status,
                url: api_resp.final_url,
            });
        }

        let data: Value = serde_json::from_str(&api_resp.body)
            .map_err(|error| Error::Parse(format!("French-Manga episodes API: {error}")))?;
        let languages = parse_api_languages(&data);
        let title = if title.is_empty() {
            api_title(&data)
        } else {
            title
        };
        metadata.languages = languages.keys().cloned().collect();

        Ok(FrenchMangaShow {
            title,
            image,
            metadata,
            languages,
        })
    }
}

// ── Extraction helpers ────────────────────────────────────────────────

fn sel(css: &str) -> Selector {
    Selector::parse(css).expect("static CSS selector")
}

fn absolute_url(origin: &str, value: &str) -> String {
    let value = value.trim();
    if value.is_empty() {
        return String::new();
    }
    if value.starts_with("http://") || value.starts_with("https://") {
        value.to_string()
    } else if value.starts_with("//") {
        format!("https:{value}")
    } else if value.starts_with('/') {
        format!("{}{}", origin.trim_end_matches('/'), value)
    } else if let Ok(base) = Url::parse(&format!("{}/", origin.trim_end_matches('/'))) {
        base.join(value)
            .map(|url| url.to_string())
            .unwrap_or_else(|_| value.to_string())
    } else {
        value.to_string()
    }
}

fn text_of(element: ElementRef<'_>) -> String {
    clean_text(&element.text().collect::<Vec<_>>().join(" "))
}

/// Parse the search cards. Tolerant of both single- and double-quoted
/// attributes, `onclick` links and plain `<a href>` cards.
fn parse_search(body: &str, origin: &str) -> Vec<SearchResult> {
    let doc = Html::parse_document(body);
    let onclick_re = Regex::new(r#"location\.href\s*=\s*['"]([^'"]+)['"]"#).unwrap();
    let mut results = Vec::new();

    for card in doc.select(&sel("div.search-item")) {
        let onclick = card.value().attr("onclick").unwrap_or("");
        let fallback_link = card
            .select(&sel("a[href]"))
            .next()
            .and_then(|anchor| anchor.value().attr("href"))
            .unwrap_or("");
        let link = onclick_re
            .captures(onclick)
            .and_then(|cap| cap.get(1))
            .map(|m| m.as_str())
            .unwrap_or(fallback_link);
        if link.is_empty() {
            continue;
        }
        let url = absolute_url(origin, link);

        let mut title = card
            .select(&sel("div.search-title"))
            .next()
            .map(text_of)
            .unwrap_or_default();
        if title.is_empty() {
            let full = text_of(card);
            title = full.chars().take(120).collect();
        }
        if title.is_empty() {
            continue;
        }

        let image = card
            .select(&sel("img"))
            .next()
            .and_then(|img| img.value().attr("src"))
            .map(|src| absolute_url(origin, src))
            .unwrap_or_default();

        results.push(SearchResult {
            title,
            url,
            image,
            genres: Vec::new(),
            seasons: Vec::new(),
        });
    }

    results
}

fn extract_news_id(doc: &Html, html: &str) -> Option<String> {
    for css in [
        "#manga-data",
        "#serie-config",
        "[data-newsid]",
        "[data-news-id]",
    ] {
        let Some(element) = doc.select(&sel(css)).next() else {
            continue;
        };
        for attr in ["data-newsid", "data-news-id"] {
            let Some(value) = element.value().attr(attr) else {
                continue;
            };
            let value = value.trim();
            if !value.is_empty() && value.chars().all(|c| c.is_ascii_digit()) {
                return Some(value.to_string());
            }
        }
    }
    // Fallbacks for skins that render the id in inline JS or a URL.
    for pattern in [
        r#"data-newsid\s*=\s*["']?(\d+)"#,
        r#"data-news-id\s*=\s*["']?(\d+)"#,
        r#"newsid\s*=\s*(\d+)"#,
    ] {
        if let Some(caps) = Regex::new(pattern).unwrap().captures(html) {
            if let Some(id) = caps.get(1) {
                return Some(id.as_str().to_string());
            }
        }
    }
    None
}

fn extract_page_title(doc: &Html) -> String {
    for css in ["#manga-data", "#serie-config"] {
        if let Some(element) = doc.select(&sel(css)).next() {
            if let Some(title) = element.value().attr("data-title") {
                let title = clean_text(title);
                if !title.is_empty() {
                    return title;
                }
            }
        }
    }
    if let Some(heading) = doc.select(&sel("h1#s-title")).next() {
        let title = text_of(heading);
        if !title.is_empty() {
            return title;
        }
    }
    if let Some(meta) = doc.select(&sel("meta[property='og:title']")).next() {
        if let Some(title) = meta.value().attr("content") {
            let title = clean_text(title);
            if !title.is_empty() {
                return title;
            }
        }
    }
    if let Some(title_tag) = doc.select(&sel("title")).next() {
        let title = text_of(title_tag);
        if !title.is_empty() {
            // DLE titles look like "<series> en streaming VF et VOSTFR".
            if let Some(caps) = Regex::new(r"(?i)\s+en\s+streaming.*$")
                .unwrap()
                .find(&title)
            {
                let trimmed = clean_text(&title[..caps.start()]);
                if !trimmed.is_empty() {
                    return trimmed;
                }
            }
            return title;
        }
    }
    String::new()
}

fn extract_cover(doc: &Html, html: &str, origin: &str) -> String {
    // 1. Explicit social metadata (the Python scraper gives these priority).
    for css in ["meta[property='og:image']", "meta[name='twitter:image']"] {
        if let Some(meta) = doc.select(&sel(css)).next() {
            if let Some(content) = meta.value().attr("content") {
                let url = absolute_url(origin, content);
                if !url.is_empty() {
                    return url;
                }
            }
        }
    }
    // 2. The DLE skin exposes the TMDB poster directly.
    for css in ["#manga-data", "#serie-config"] {
        if let Some(element) = doc.select(&sel(css)).next() {
            if let Some(poster) = element.value().attr("data-affiche") {
                let url = absolute_url(origin, poster);
                if !url.is_empty() {
                    return url;
                }
            }
        }
    }
    // 3. Any TMDB poster URL in the page (matches the Python fallback).
    if let Some(caps) =
        Regex::new(r#"https?://image\.tmdb\.org/t/p/w\d+/[^"'\s>]+\.(?:jpg|jpeg|png)"#)
            .unwrap()
            .captures(html)
    {
        if let Some(m) = caps.get(0) {
            return m.as_str().to_string();
        }
    }
    // 4. First image inside the poster block.
    if let Some(img) = doc.select(&sel("div.fposter img")).next() {
        if let Some(src) = img.value().attr("src") {
            let url = absolute_url(origin, src);
            if !url.is_empty() {
                return url;
            }
        }
    }
    String::new()
}

/// Find a labelled row in the facts list (`#s-list`/.flist-col), returning the
/// text after the colon and the row's links.
fn list_item_info(doc: &Html, labels: &[&str]) -> (String, Vec<String>) {
    for item in doc.select(&sel("#s-list li, .flist-col li")) {
        let full = text_of(item);
        if full.is_empty() {
            continue;
        }
        let lower = full.to_lowercase();
        let matched = labels.iter().any(|label| {
            let label = label.to_lowercase();
            lower == label
                || lower.starts_with(&format!("{label}:"))
                || lower.starts_with(&format!("{label} :"))
        });
        if !matched {
            continue;
        }
        let value = full
            .split_once(':')
            .map(|(_, value)| clean_text(value))
            .unwrap_or_default();
        let links = item
            .select(&sel("a"))
            .map(text_of)
            .filter(|text| !text.is_empty())
            .collect::<Vec<_>>();
        if !value.is_empty() || !links.is_empty() {
            return (value, links);
        }
    }
    (String::new(), Vec::new())
}

fn extract_metadata(doc: &Html, page_url: &str) -> MediaMetadata {
    let synopsis = doc
        .select(&sel("div.fdesc"))
        .next()
        .map(text_of)
        .filter(|text| !text.is_empty())
        .or_else(|| {
            doc.select(&sel("meta[name='description']"))
                .next()
                .and_then(|meta| meta.value().attr("content"))
                .map(clean_text)
                .filter(|text| !text.is_empty())
        })
        .unwrap_or_default();

    let mut genres: Vec<String> = Vec::new();
    let mut seen_genres: BTreeSet<String> = BTreeSet::new();
    for anchor in doc.select(&sel("div.facts span.genres a")) {
        let genre = text_of(anchor);
        if !genre.is_empty() && seen_genres.insert(genre.clone()) {
            genres.push(genre);
        }
    }
    if genres.is_empty() {
        let (value, links) = list_item_info(doc, &["genre", "genres"]);
        let candidates = if links.is_empty() {
            value
                .split(',')
                .map(|item| clean_text(item))
                .collect::<Vec<_>>()
        } else {
            links
        };
        for genre in candidates {
            if !genre.is_empty() && seen_genres.insert(genre.clone()) {
                genres.push(genre);
            }
        }
    }
    if genres.is_empty() {
        if let Some(element) = doc.select(&sel("#manga-data")).next() {
            if let Some(tags) = element.value().attr("data-tagz") {
                for tag in tags.split(',') {
                    let tag = clean_text(tag);
                    if !tag.is_empty() && seen_genres.insert(tag.clone()) {
                        genres.push(tag);
                    }
                }
            }
        }
    }

    let year = doc
        .select(&sel("div.facts .release"))
        .next()
        .map(text_of)
        .filter(|text| !text.is_empty())
        .or_else(|| {
            Regex::new(r"(?:19|20)\d{2}")
                .unwrap()
                .find_iter(page_url)
                .last()
                .map(|m| m.as_str().to_string())
        })
        .unwrap_or_default();

    let (original_value, original_links) =
        list_item_info(doc, &["titre original", "original title"]);
    let original_title = if !original_value.is_empty() {
        original_value
    } else {
        original_links.join(", ")
    };

    let (cast_value, cast_links) = list_item_info(doc, &["casting", "cast", "acteurs", "avec"]);
    let cast = if !cast_links.is_empty() {
        cast_links
    } else {
        cast_value
            .split(',')
            .map(|name| clean_text(name))
            .filter(|name| !name.is_empty())
            .collect::<Vec<_>>()
    };

    let (director_value, director_links) = list_item_info(
        doc,
        &["director", "directors", "réalisateur", "realisateur"],
    );
    let directors = if !director_links.is_empty() {
        director_links
    } else if !director_value.is_empty() {
        vec![director_value]
    } else {
        Vec::new()
    };

    let runtime = list_item_info(doc, &["durée", "duree", "runtime", "duration"]).0;
    let rating = list_item_info(doc, &["note", "rating", "score"]).0;
    let quality = list_item_info(doc, &["qualité", "qualite", "quality"]).0;

    let status = doc
        .select(&sel("div.short-meta.short-qual"))
        .next()
        .map(text_of)
        .filter(|text| !text.is_empty())
        .or_else(|| {
            let (value, links) = list_item_info(doc, &["statut", "status"]);
            let value = if value.is_empty() {
                links.join(", ")
            } else {
                value
            };
            if value.is_empty() {
                None
            } else {
                Some(value)
            }
        })
        .unwrap_or_default();

    let trailer_url = doc
        .select(&sel("#manga-data"))
        .next()
        .and_then(|element| element.value().attr("data-trailer"))
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .map(|value| {
            if value.starts_with("http://") || value.starts_with("https://") {
                value.to_string()
            } else if value.contains('/') {
                absolute_url("https://www.youtube.com", value)
            } else {
                format!("https://www.youtube.com/watch?v={value}")
            }
        })
        .unwrap_or_default();

    MediaMetadata {
        synopsis,
        genres,
        year,
        original_title,
        cast,
        directors,
        runtime,
        rating,
        status,
        trailer_url,
        quality,
        languages: Vec::new(),
    }
}

// ── Episode API parsing ───────────────────────────────────────────────

fn episode_order(a: &str, b: &str) -> std::cmp::Ordering {
    match (a.parse::<u32>(), b.parse::<u32>()) {
        (Ok(x), Ok(y)) => x.cmp(&y),
        (Ok(_), Err(_)) => std::cmp::Ordering::Less,
        (Err(_), Ok(_)) => std::cmp::Ordering::Greater,
        (Err(_), Err(_)) => a.cmp(b),
    }
}

/// Parse `{"vf": {ep: {host: embed}}, "vostfr": {…}}`.
///
/// Only `vf` and `vostfr` are extracted, matching the Python scraper. An
/// episode is kept when at least one host has a non-empty embed URL; the host
/// list itself is never filtered (a dead host is a resolver concern).
fn parse_api_languages(data: &Value) -> BTreeMap<String, Vec<Episode>> {
    let mut out = BTreeMap::new();
    for language in ["vf", "vostfr"] {
        let Some(episodes) = data.get(language).and_then(Value::as_object) else {
            continue;
        };
        let mut numbers: Vec<&String> = episodes.keys().collect();
        numbers.sort_by(|a, b| episode_order(a, b));

        let mut parsed = Vec::new();
        for number in numbers {
            let Some(hosts) = episodes.get(number).and_then(Value::as_object) else {
                continue;
            };
            let mut players = Vec::new();
            for (host, embed) in hosts {
                let Some(embed) = embed.as_str() else {
                    continue;
                };
                let embed = clean_text(embed);
                if embed.is_empty() {
                    continue;
                }
                players.push(Player {
                    name: host.clone(),
                    url: embed,
                    language: language.to_string(),
                    headers: Vec::new(),
                    slot: None,
                });
            }
            if !players.is_empty() {
                parsed.push(Episode {
                    title: format!("Episode {number}"),
                    players,
                });
            }
        }
        if !parsed.is_empty() {
            out.insert(language.to_string(), parsed);
        }
    }
    out
}

/// Legacy API shape: `info` could be `{"title": "…"}`. The current API uses
/// `info` as an episode-number -> `{title, poster}` map, so only a string
/// `info.title` is treated as the series title.
fn api_title(data: &Value) -> String {
    data.get("info")
        .and_then(|info| info.get("title"))
        .and_then(Value::as_str)
        .map(clean_text)
        .unwrap_or_default()
}

// ── Tests ─────────────────────────────────────────────────────────────

#[cfg(test)]
mod tests {
    use super::*;
    use freeflix_http::HttpResponse;
    use std::sync::Mutex;

    const SEARCH_BODY: &str = r#"<div class='search-item' onclick="location.href='/1498756-naruto-shippuden-kai-saison-1-2025.html'"><div class='search-poster'><img src='https://image.tmdb.org/t/p/w500/poster.jpg' loading='lazy'></div><div class='search-info'><div class='search-title'>Naruto Shippuden Kai - Saison 1 (2025)</div></div></div>"#;

    fn header<'a>(headers: &'a [(String, String)], name: &str) -> Option<&'a str> {
        headers
            .iter()
            .find(|(key, _)| key.eq_ignore_ascii_case(name))
            .map(|(_, value)| value.as_str())
    }

    #[test]
    fn search_cards_with_onclick_and_single_quotes_parse() {
        let results = parse_search(SEARCH_BODY, "https://w16.french-manga.net");
        assert_eq!(results.len(), 1);
        assert_eq!(results[0].title, "Naruto Shippuden Kai - Saison 1 (2025)");
        assert_eq!(
            results[0].url,
            "https://w16.french-manga.net/1498756-naruto-shippuden-kai-saison-1-2025.html"
        );
        assert_eq!(
            results[0].image,
            "https://image.tmdb.org/t/p/w500/poster.jpg"
        );
    }

    #[test]
    fn search_cards_with_plain_anchor_and_protocol_relative_image_parse() {
        let body = r#"<div class="search-item"><a href="/1-x.html"><div class="search-title">X</div></a><img src="//img.example/x.jpg"></div>"#;
        let results = parse_search(body, "https://w16.french-manga.net");
        assert_eq!(results.len(), 1);
        assert_eq!(results[0].url, "https://w16.french-manga.net/1-x.html");
        assert_eq!(results[0].image, "https://img.example/x.jpg");
    }

    #[test]
    fn news_id_comes_from_data_attributes_or_url_patterns() {
        let html = r#"<div id="manga-data" data-newsid="1498754"></div>"#;
        let doc = Html::parse_document(html);
        assert_eq!(extract_news_id(&doc, html).as_deref(), Some("1498754"));

        for (body, expected) in [
            (r#"<div data-news-id='42'></div>"#, "42"),
            ("index.php?newsid=7", "7"),
        ] {
            let doc = Html::parse_document(body);
            assert_eq!(extract_news_id(&doc, body).as_deref(), Some(expected));
        }

        let body = "<html><body>no id here</body></html>";
        let doc = Html::parse_document(body);
        assert_eq!(extract_news_id(&doc, body), None);
    }

    #[test]
    fn cover_prefers_social_metadata_then_dle_data_then_tmdb_then_fposter() {
        let og = r#"<html><head><meta content="https://img.example/og.jpg" property="og:image"></head></html>"#;
        let doc = Html::parse_document(og);
        assert_eq!(
            extract_cover(&doc, og, "https://w16.french-manga.net"),
            "https://img.example/og.jpg"
        );

        let affiche =
            r#"<div id="manga-data" data-affiche="https://img.example/affiche.jpg"></div>"#;
        let doc = Html::parse_document(affiche);
        assert_eq!(
            extract_cover(&doc, affiche, "https://w16.french-manga.net"),
            "https://img.example/affiche.jpg"
        );

        let tmdb = r#"<div>https://image.tmdb.org/t/p/w500/fallback.jpg</div>"#;
        let doc = Html::parse_document(tmdb);
        assert_eq!(
            extract_cover(&doc, tmdb, "https://w16.french-manga.net"),
            "https://image.tmdb.org/t/p/w500/fallback.jpg"
        );

        let fposter = r#"<div class="fposter"><img src="/poster.jpg"></div>"#;
        let doc = Html::parse_document(fposter);
        assert_eq!(
            extract_cover(&doc, fposter, "https://w16.french-manga.net"),
            "https://w16.french-manga.net/poster.jpg"
        );
    }

    #[test]
    fn page_title_falls_back_from_data_title_to_heading_to_meta() {
        let data =
            r#"<div id="manga-data" data-title="Data Title"></div><h1 id="s-title">Heading</h1>"#;
        assert_eq!(
            extract_page_title(&Html::parse_document(data)),
            "Data Title"
        );

        let heading = r#"<h1 id="s-title"> Heading <span><i></i></span></h1>"#;
        assert_eq!(
            extract_page_title(&Html::parse_document(heading)),
            "Heading"
        );

        let meta = r#"<meta property="og:title" content="Meta Title">"#;
        assert_eq!(
            extract_page_title(&Html::parse_document(meta)),
            "Meta Title"
        );

        let title = r#"<title>Series - Saison 1 en streaming VF et VOSTFR</title>"#;
        assert_eq!(
            extract_page_title(&Html::parse_document(title)),
            "Series - Saison 1"
        );
    }

    #[test]
    fn page_metadata_is_scraped() {
        let html = r##"<html><body>
            <div id="manga-data" data-title="Series" data-tagz="action, ninja" data-trailer="abc123"></div>
            <div class="facts"><span class="release">2025</span><span class="genres"><a href="#">Action</a>, <a href="#">Aventure</a></span></div>
            <div class="fdesc"><p>Un  résumé.</p></div>
            <ul class="flist-col" id="s-list">
                <li><span>Titre Original:</span> ORIGINAL</li>
                <li><span>Director:</span> <a href="#">A</a>, <a href="#">B</a></li>
                <li><span>Casting :</span> <a href="#">C</a>, <a href="#">D</a></li>
            </ul>
            <div class="short-meta short-qual">En cours</div>
        </body></html>"##;
        let doc = Html::parse_document(html);
        let metadata = extract_metadata(&doc, "https://w16.french-manga.net/1-series-2025.html");
        assert_eq!(metadata.synopsis, "Un résumé.");
        assert_eq!(metadata.genres, vec!["Action", "Aventure"]);
        assert_eq!(metadata.year, "2025");
        assert_eq!(metadata.original_title, "ORIGINAL");
        assert_eq!(metadata.cast, vec!["C", "D"]);
        assert_eq!(metadata.directors, vec!["A", "B"]);
        assert_eq!(metadata.status, "En cours");
        assert_eq!(
            metadata.trailer_url,
            "https://www.youtube.com/watch?v=abc123"
        );
    }

    #[test]
    fn episode_languages_sort_numerically_and_keep_dead_hosts() {
        let value = serde_json::json!({
            "vf": {
                "10": {"vidzy": "https://vidzy.org/embed-10.html", "luluvid": "https://luluvid.example/10"},
                "2": {"vidzy": "https://vidzy.org/embed-2.html"},
                "3": {"empty": "   "},
                "4": {"weird": 42}
            },
            "vostfr": {"1": {"vidzy": "https://vidzy.org/embed-vostfr.html"}},
            "other": {"1": {"vidzy": "https://vidzy.org/embed-other.html"}},
            "info": {"title": "Legacy title"}
        });
        let languages = parse_api_languages(&value);
        assert_eq!(
            languages.keys().map(String::as_str).collect::<Vec<_>>(),
            vec!["vf", "vostfr"]
        );
        assert_eq!(languages["vf"].len(), 2);
        assert_eq!(languages["vf"][0].title, "Episode 2");
        assert_eq!(languages["vf"][1].title, "Episode 10");
        assert_eq!(languages["vf"][0].players[0].name, "vidzy");
        assert_eq!(languages["vf"][0].players[0].language, "vf");
        assert_eq!(languages["vf"][1].players.len(), 2);
        assert_eq!(
            languages["vostfr"][0].players[0].url,
            "https://vidzy.org/embed-vostfr.html"
        );
    }

    struct SearchMock {
        request: Mutex<Option<(String, Vec<(String, String)>, String)>>,
    }

    #[async_trait::async_trait]
    impl HttpClient for SearchMock {
        async fn get(
            &self,
            _url: &str,
        ) -> std::result::Result<HttpResponse, freeflix_http::HttpError> {
            Err(freeflix_http::HttpError::Request("unused".into()))
        }

        async fn get_with_headers(
            &self,
            _url: &str,
            _headers: &[(&str, &str)],
        ) -> std::result::Result<HttpResponse, freeflix_http::HttpError> {
            Err(freeflix_http::HttpError::Request("unused".into()))
        }

        async fn post_json(
            &self,
            url: &str,
            headers: &[(&str, &str)],
            body: &str,
        ) -> std::result::Result<HttpResponse, freeflix_http::HttpError> {
            *self.request.lock().unwrap() = Some((
                url.to_string(),
                headers
                    .iter()
                    .map(|(key, value)| (key.to_string(), value.to_string()))
                    .collect(),
                body.to_string(),
            ));
            Ok(HttpResponse {
                status: 200,
                final_url: url.to_string(),
                body: SEARCH_BODY.to_string(),
            })
        }
    }

    #[tokio::test]
    async fn search_posts_a_form_body_to_the_ajax_endpoint() {
        let mock = Arc::new(SearchMock {
            request: Mutex::new(None),
        });
        let source = FrenchManga::new(mock.clone(), "https://w16.french-manga.net/");
        let results = source.search("naruto shippuden").await.unwrap();
        assert_eq!(results.len(), 1);

        let (url, headers, body) = mock.request.lock().unwrap().clone().unwrap();
        assert_eq!(url, "https://w16.french-manga.net/engine/ajax/search.php");
        assert_eq!(body, "query=naruto+shippuden");
        assert_eq!(
            header(&headers, "Content-Type"),
            Some("application/x-www-form-urlencoded")
        );
        assert_eq!(header(&headers, "X-Requested-With"), Some("XMLHttpRequest"));
        assert_eq!(
            header(&headers, "Referer"),
            Some("https://w16.french-manga.net/")
        );
    }

    struct ShowMock {
        gets: Mutex<Vec<(String, Vec<(String, String)>)>>,
    }

    const PAGE_BODY: &str = r##"<html><body>
        <div id="manga-data" data-newsid="1498756" data-title="Naruto Shippuden Kai - Saison 1" data-affiche="https://image.tmdb.org/t/p/w500/poster.jpg" data-trailer="abc123"></div>
        <h1 id="s-title">Naruto Shippuden Kai - Saison 1</h1>
        <div class="facts"><span class="release">2025</span><span class="genres"><a href="#">Action</a>, <a href="#">Aventure</a></span></div>
        <div class="fdesc"><p>Résumé du test.</p></div>
        <ul class="flist-col" id="s-list">
            <li><span>Titre Original:</span> ORIGINAL</li>
            <li><span>Director:</span> <a href="#">A</a>, <a href="#">B</a></li>
            <li><span>Casting :</span> <a href="#">C</a>, <a href="#">D</a></li>
        </ul>
        <div class="short-meta short-qual">En cours</div>
    </body></html>"##;

    const API_BODY: &str = r#"{"vf":{"1":{"vidzy":"https://vidzy.org/embed-a.html","luluvid":"https://lhs.example/embed-b.html"},"2":{"vidzy":"https://vidzy.org/embed-c.html"}},"vostfr":{"1":{"vidzy":"https://vidzy.org/embed-d.html"}},"info":{},"alt_titles":{}}"#;

    #[async_trait::async_trait]
    impl HttpClient for ShowMock {
        async fn get(
            &self,
            _url: &str,
        ) -> std::result::Result<HttpResponse, freeflix_http::HttpError> {
            Err(freeflix_http::HttpError::Request("unused".into()))
        }

        async fn get_with_headers(
            &self,
            url: &str,
            headers: &[(&str, &str)],
        ) -> std::result::Result<HttpResponse, freeflix_http::HttpError> {
            self.gets.lock().unwrap().push((
                url.to_string(),
                headers
                    .iter()
                    .map(|(key, value)| (key.to_string(), value.to_string()))
                    .collect(),
            ));
            let body = if url.contains("manga_episodes_api.php") {
                API_BODY
            } else {
                PAGE_BODY
            };
            Ok(HttpResponse {
                status: 200,
                final_url: url.to_string(),
                body: body.to_string(),
            })
        }

        async fn post_json(
            &self,
            _url: &str,
            _headers: &[(&str, &str)],
            _body: &str,
        ) -> std::result::Result<HttpResponse, freeflix_http::HttpError> {
            Err(freeflix_http::HttpError::Request("unused".into()))
        }
    }

    #[tokio::test]
    async fn show_fetches_the_page_then_the_episodes_api() {
        let mock = Arc::new(ShowMock {
            gets: Mutex::new(Vec::new()),
        });
        let source = FrenchManga::new(mock.clone(), "https://w16.french-manga.net");
        let show = source
            .show("/1498756-naruto-shippuden-kai-saison-1-2025.html")
            .await
            .unwrap();

        assert_eq!(show.title, "Naruto Shippuden Kai - Saison 1");
        assert_eq!(show.image, "https://image.tmdb.org/t/p/w500/poster.jpg");
        assert_eq!(show.metadata.synopsis, "Résumé du test.");
        assert_eq!(show.metadata.genres, vec!["Action", "Aventure"]);
        assert_eq!(show.metadata.year, "2025");
        assert_eq!(show.metadata.original_title, "ORIGINAL");
        assert_eq!(show.metadata.cast, vec!["C", "D"]);
        assert_eq!(show.metadata.directors, vec!["A", "B"]);
        assert_eq!(show.metadata.status, "En cours");
        assert_eq!(show.metadata.languages, vec!["vf", "vostfr"]);
        assert_eq!(show.languages["vf"].len(), 2);
        assert_eq!(show.languages["vf"][0].title, "Episode 1");
        assert_eq!(show.languages["vf"][0].players.len(), 2);
        assert_eq!(show.languages["vostfr"].len(), 1);

        let gets = mock.gets.lock().unwrap().clone();
        assert_eq!(gets.len(), 2);
        assert_eq!(
            gets[0].0,
            "https://w16.french-manga.net/1498756-naruto-shippuden-kai-saison-1-2025.html"
        );
        assert_eq!(
            header(&gets[0].1, "Referer"),
            Some("https://w16.french-manga.net/")
        );
        assert_eq!(
            gets[1].0,
            "https://w16.french-manga.net/engine/ajax/manga_episodes_api.php?id=1498756"
        );
        assert_eq!(
            header(&gets[1].1, "X-Requested-With"),
            Some("XMLHttpRequest")
        );
    }

    #[tokio::test]
    async fn show_rejects_a_page_without_news_id() {
        struct EmptyPageMock;
        #[async_trait::async_trait]
        impl HttpClient for EmptyPageMock {
            async fn get(
                &self,
                _url: &str,
            ) -> std::result::Result<HttpResponse, freeflix_http::HttpError> {
                Err(freeflix_http::HttpError::Request("unused".into()))
            }
            async fn get_with_headers(
                &self,
                url: &str,
                _headers: &[(&str, &str)],
            ) -> std::result::Result<HttpResponse, freeflix_http::HttpError> {
                Ok(HttpResponse {
                    status: 200,
                    final_url: url.to_string(),
                    body: "<html><body>no news id</body></html>".to_string(),
                })
            }
            async fn post_json(
                &self,
                _url: &str,
                _headers: &[(&str, &str)],
                _body: &str,
            ) -> std::result::Result<HttpResponse, freeflix_http::HttpError> {
                Err(freeflix_http::HttpError::Request("unused".into()))
            }
        }
        let source = FrenchManga::new(Arc::new(EmptyPageMock), "https://w16.french-manga.net");
        let error = source.show("/page.html").await.unwrap_err();
        assert!(error.to_string().contains("news id missing"));
    }

    /// Live smoke test. Run with:
    /// `cargo test -p freeflix-sources live_search_and_show -- --ignored --nocapture`
    #[tokio::test]
    #[ignore = "live network: French-Manga search + show"]
    async fn live_search_and_show() {
        let http: Arc<dyn HttpClient> =
            Arc::new(freeflix_http::WreqHttpClient::new().expect("http client"));
        let source = FrenchManga::new(http, "https://w16.french-manga.net");

        let results = source.search("naruto shippuden kai").await.expect("search");
        assert!(!results.is_empty(), "search returned no results");
        eprintln!(
            "search: {} results, first = {} | {}",
            results.len(),
            results[0].title,
            results[0].url
        );

        let mut with_episodes = None;
        for result in results.iter().take(5) {
            match source.show(&result.url).await {
                Ok(show) => {
                    eprintln!(
                        "show: {} | image={} | languages={:?}",
                        show.title,
                        show.image,
                        show.languages.keys().collect::<Vec<_>>()
                    );
                    if !show.languages.is_empty() {
                        with_episodes = Some(show);
                        break;
                    }
                }
                Err(error) => eprintln!("show failed for {}: {error}", result.url),
            }
        }
        let show = with_episodes.expect("no result had episodes");
        assert!(!show.title.is_empty());
        assert!(!show.image.is_empty());
        let vf = show
            .languages
            .get("vf")
            .expect("vf language missing from first show");
        assert!(!vf.is_empty());
        assert!(!vf[0].players.is_empty());
        assert!(!vf[0].players[0].url.is_empty());
        assert!(!vf[0].players[0].name.is_empty());
    }
}
