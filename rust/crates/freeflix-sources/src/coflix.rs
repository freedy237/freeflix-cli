//! Coflix source (WordPress site).
//!
//! Port of the Python `scraping/coflix.py` flow: HTML + REST search merge,
//! `/film/` vs series detection, movie/series metadata, series panels
//! (`#panel=K`), episode pages and the `cfServers`/Lecteurvideo player
//! extractors. Player URLs are returned to the app/resolver; the TUI bridge
//! still uses the Python player resolution for now.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::{Arc, Mutex, OnceLock};

use futures::StreamExt;
use base64::Engine as _;
use freeflix_core::{
    clean_text, Episode, EpisodeAccess, Error, MediaMetadata, Player, Result, SearchResult,
    SeasonAccess,
};
use freeflix_http::{HttpClient, HttpResponse};
use regex::Regex;
use scraper::{Html, Selector};
use serde::{Deserialize, Serialize};
use serde_json::Value;

/// Poster cache shared across searches. The HTML results page has posters
/// for its cards; the complete REST index does not. Page reads fill those
/// gaps once and are reused for the rest of the process.
static POSTER_CACHE: OnceLock<Mutex<BTreeMap<String, String>>> = OnceLock::new();

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Movie {
    pub title: String,
    pub url: String,
    pub image: String,
    pub genres: Vec<String>,
    pub year: String,
    pub players: Vec<Player>,
    pub metadata: MediaMetadata,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Series {
    pub title: String,
    pub url: String,
    pub image: String,
    pub genres: Vec<String>,
    pub seasons: Vec<SeasonAccess>,
    pub metadata: MediaMetadata,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Season {
    pub title: String,
    pub url: String,
    pub episodes: Vec<EpisodeAccess>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "kind", content = "data", rename_all = "lowercase")]
pub enum Content {
    Movie(Movie),
    Series(Series),
}

pub struct Coflix {
    http: Arc<dyn HttpClient>,
    origin: String,
}

impl Coflix {
    pub fn new(http: Arc<dyn HttpClient>, origin: impl Into<String>) -> Self {
        Self {
            http,
            origin: origin.into().trim_end_matches('/').to_string(),
        }
    }

    pub fn origin(&self) -> &str {
        &self.origin
    }

    fn pairs(headers: &[(String, String)]) -> Vec<(&str, &str)> {
        headers
            .iter()
            .map(|(k, v)| (k.as_str(), v.as_str()))
            .collect()
    }

    async fn get(&self, url: &str) -> Result<HttpResponse> {
        let headers = [("Referer".to_string(), format!("{}/", self.origin))];
        let resp = self
            .http
            .get_with_headers(url, &Self::pairs(&headers))
            .await
            .map_err(|e| Error::Http(e.to_string()))?;
        if resp.status != 200 {
            return Err(Error::Status {
                status: resp.status,
                url: resp.final_url,
            });
        }
        Ok(resp)
    }

    fn page_url(&self, path: &str) -> String {
        format!("{}{}", self.origin, path)
    }

    /// HTML search results + WordPress REST index, merged like the TUI.
    pub async fn search(&self, query: &str) -> Result<Vec<SearchResult>> {
        let encoded = url::form_urlencoded::Serializer::new(String::new())
            .append_pair("s", query)
            .finish();
        let html_url = self.page_url(&format!("/?{encoded}"));
        let rest_url = self.page_url(&format!(
            "/wp-json/wp/v2/search?per_page=100&search={}",
            url::form_urlencoded::Serializer::new(String::new())
                .append_pair("search", query)
                .finish()
                .trim_start_matches("search=")
        ));

        let (html_result, rest_result) =
            futures::future::join(self.get(&html_url), self.get(&rest_url)).await;

        let html_cards = match &html_result {
            Ok(resp) => parse_cards(&resp.body, &self.origin),
            Err(_) => Vec::new(),
        };
        let rest_cards = match &rest_result {
            Ok(resp) => parse_rest_search(&resp.body, &self.origin),
            Err(_) => Vec::new(),
        };
        if html_result.is_err() && rest_result.is_err() {
            return Err(html_result.err().unwrap());
        }
        Ok(merge_results(html_cards, rest_cards))
    }

    /// Search and fill the REST-only cards with their page poster.
    ///
    /// The HTML result page carries posters, but the complete WordPress
    /// index (notably series and `/anime/` pages) has none. Reading only the
    /// missing cards keeps the common case fast, and the cache makes a
    /// repeated search free.
    pub async fn search_with_posters(&self, query: &str) -> Result<Vec<SearchResult>> {
        let mut results = self.search(query).await?;
        self.enrich_posters(&mut results).await;
        Ok(results)
    }

    /// Poster of one content page (cached), empty when unavailable.
    pub async fn page_cover(&self, url: &str) -> String {
        if url.is_empty() {
            return String::new();
        }
        if let Some(cache) = POSTER_CACHE.get() {
            if let Ok(guard) = cache.lock() {
                if let Some(cover) = guard.get(url) {
                    return cover.clone();
                }
            }
        }
        let cover = match self.get(url).await {
            Ok(resp) => {
                let html = Html::parse_document(&resp.body);
                extract_cover(&html, &resp.body, &self.origin)
            }
            Err(_) => String::new(),
        };
        if !cover.is_empty() {
            let cache = POSTER_CACHE.get_or_init(|| Mutex::new(BTreeMap::new()));
            if let Ok(mut guard) = cache.lock() {
                guard.insert(url.to_string(), cover.clone());
            }
        }
        cover
    }

    async fn enrich_posters(&self, results: &mut [SearchResult]) {
        let pending: Vec<(usize, String)> = results
            .iter()
            .enumerate()
            .filter(|(_, result)| result.image.is_empty() && !result.url.is_empty())
            .map(|(index, result)| (index, result.url.clone()))
            .collect();
        if pending.is_empty() {
            return;
        }
        let fetched: Vec<(usize, String)> = futures::stream::iter(pending)
            .map(|(index, url)| async move { (index, self.page_cover(&url).await) })
            .buffer_unordered(6)
            .collect()
            .await;
        for (index, cover) in fetched {
            if !cover.is_empty() {
                results[index].image = cover;
            }
        }
    }

    pub async fn latest(&self, limit: usize) -> Result<Vec<SearchResult>> {
        let body = self.get(&format!("{}/", self.origin)).await?.body;
        let mut cards = parse_cards(&body, &self.origin);
        cards.truncate(limit);
        Ok(cards)
    }

    /// WordPress catalogue of one custom post type ("movies" or "series").
    ///
    /// The REST list gives titles and canonical links but no poster; each page
    /// is fetched concurrently to keep the home rails visual. A page failure
    /// only leaves that card without a poster, never the whole catalogue.
    pub async fn catalog(&self, post_type: &str, limit: usize) -> Result<Vec<SearchResult>> {
        let post_type = match post_type {
            "series" => "series",
            _ => "movies",
        };
        let url = format!(
            "{}/wp-json/wp/v2/{}?per_page={}&_fields=title,link&orderby=date&order=desc",
            self.origin, post_type, limit
        );
        let resp = self.get(&url).await?;
        let Ok(Value::Array(items)) = serde_json::from_str::<Value>(&resp.body) else {
            return Ok(Vec::new());
        };
        let mut base: Vec<(String, String)> = Vec::new();
        let mut seen = BTreeSet::new();
        for item in items {
            let title = item
                .get("title")
                .and_then(|title| {
                    title
                        .as_str()
                        .map(str::to_string)
                        .or_else(|| title.get("rendered").and_then(|v| v.as_str()).map(str::to_string))
                })
                .map(|title| clean_text(&html_escape::decode_html_entities(&title)))
                .unwrap_or_default();
            let link = item.get("link").and_then(|v| v.as_str()).unwrap_or("");
            if title.is_empty() || link.is_empty() {
                continue;
            }
            let link = abs_url(&self.origin, link);
            if !seen.insert(link.clone()) {
                continue;
            }
            base.push((title, link));
        }
        let covers = futures::future::join_all(base.iter().map(|(_, link)| async move {
            match self.get(link).await {
                Ok(resp) => {
                    let html = Html::parse_document(&resp.body);
                    extract_cover(&html, &resp.body, &self.origin)
                }
                Err(_) => String::new(),
            }
        }))
        .await;
        Ok(base
            .into_iter()
            .zip(covers)
            .map(|((title, link), image)| SearchResult {
                title,
                url: link,
                image,
                genres: Vec::new(),
                seasons: Vec::new(),
            })
            .collect())
    }

    /// `/film/` is a movie; everything else is a series.
    pub async fn content(&self, url: &str) -> Result<Content> {
        let body = self.get(url).await?.body;
        if url.contains("/film/") {
            self.movie_from_page(url, &body).await
        } else {
            self.series_from_page(url, &body)
        }
    }

    pub async fn movie(&self, url: &str) -> Result<Movie> {
        let body = self.get(url).await?.body;
        match self.movie_from_page(url, &body).await? {
            Content::Movie(movie) => Ok(movie),
            _ => unreachable!(),
        }
    }

    async fn movie_from_page(&self, url: &str, body: &str) -> Result<Content> {
        let html = Html::parse_document(body);
        let title = page_title(&html, url);
        let image = extract_cover(&html, body, &self.origin);
        let genres = page_genres(&html);
        let year = extract_year(&html).unwrap_or_default();
        let metadata = extract_metadata(&html, &genres, &year);
        let players = self.players_from_page(&html, body).await?;
        Ok(Content::Movie(Movie {
            title,
            url: url.to_string(),
            image,
            genres,
            year: if year.is_empty() { "Unknown".to_string() } else { year },
            players,
            metadata,
        }))
    }

    pub async fn series(&self, url: &str) -> Result<Series> {
        let body = self.get(url).await?.body;
        let html = Html::parse_document(&body);
        Ok(series_from_html(&html, url, &self.origin))
    }

    fn series_from_page(&self, url: &str, body: &str) -> Result<Content> {
        let html = Html::parse_document(body);
        Ok(Content::Series(series_from_html(&html, url, &self.origin)))
    }

    /// Episodes of one season (`#panel=K` encodes the tab/panel index).
    pub async fn season(&self, url: &str) -> Result<Season> {
        let (page_url, fragment) = url.split_once('#').unwrap_or((url, ""));
        let panel = fragment
            .strip_prefix("panel=")
            .filter(|value| Regex::new(r"^[A-Za-z0-9_-]+$").unwrap().is_match(value))
            .unwrap_or("");
        let body = self.get(page_url).await?.body;
        let html = Html::parse_document(&body);
        let title = season_title(&html, panel);
        let episodes = parse_season_episodes(&html, panel);
        Ok(Season {
            title,
            url: url.to_string(),
            episodes,
        })
    }

    pub async fn episode(&self, url: &str) -> Result<Episode> {
        let body = self.get(url).await?.body;
        let html = Html::parse_document(&body);
        let title = html
            .select(&sel("h1"))
            .next()
            .map(|h1| clean_text(&h1.text().collect::<Vec<_>>().join(" ")))
            .unwrap_or_default();
        let players = self.players_from_page(&html, &body).await?;
        Ok(Episode { title, players })
    }

    async fn players_from_page(&self, html: &Html, body: &str) -> Result<Vec<Player>> {
        if let Some(iframe) = html.select(&sel("iframe")).next() {
            if let Some(src) = iframe.value().attr("src") {
                let src = abs_url(&self.origin, src);
                if !src.is_empty() {
                    return self.aggregator_players(&src).await;
                }
            }
        }
        let entries = parse_cfservers(body);
        if entries.is_empty() {
            return Ok(entries);
        }
        if let Some(aggregator) = entries
            .iter()
            .find(|player| player.url.to_lowercase().contains("lecteurvideo."))
        {
            if let Ok(expanded) = self.aggregator_players(&aggregator.url).await {
                if !expanded.is_empty() {
                    return Ok(expanded);
                }
            }
        }
        Ok(entries)
    }

    async fn aggregator_players(&self, url: &str) -> Result<Vec<Player>> {
        let body = self.get(url).await?.body;
        Ok(parse_aggregator_players(&body))
    }
}

fn sel(css: &str) -> Selector {
    Selector::parse(css).expect("static CSS selector")
}

fn pairs(headers: &[(String, String)]) -> Vec<(&str, &str)> {
    headers
        .iter()
        .map(|(k, v)| (k.as_str(), v.as_str()))
        .collect()
}

fn abs_url(origin: &str, value: &str) -> String {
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
    } else {
        format!("{}/{}", origin.trim_end_matches('/'), value)
    }
}

fn norm_url(url: &str) -> String {
    url.trim_end_matches('/').to_lowercase()
}

fn is_card_href(href: &str) -> bool {
    Regex::new(r"/(film|serie)/[^/]+/?$")
        .unwrap()
        .is_match(href)
}

// ── Search parsing ───────────────────────────────────────────────────

pub fn parse_cards(body: &str, origin: &str) -> Vec<SearchResult> {
    let doc = Html::parse_document(body);
    let mut results = Vec::new();
    let mut seen = BTreeSet::new();
    for anchor in doc.select(&sel("a[href]")) {
        let href = anchor.value().attr("href").unwrap_or("");
        if !is_card_href(href) {
            continue;
        }
        let Some(img) = anchor.select(&sel("img")).next() else {
            continue;
        };
        let title = clean_text(img.value().attr("alt").unwrap_or(""));
        if title.is_empty() {
            continue;
        }
        let link = abs_url(origin, href);
        if !seen.insert(link.clone()) {
            continue;
        }
        let src = img
            .value()
            .attr("src")
            .or_else(|| img.value().attr("data-src"))
            .unwrap_or("");
        results.push(SearchResult {
            title,
            url: link,
            image: abs_url(origin, src),
            genres: Vec::new(),
            seasons: Vec::new(),
        });
    }
    results
}

pub fn parse_rest_search(body: &str, origin: &str) -> Vec<SearchResult> {
    let Ok(Value::Array(items)) = serde_json::from_str::<Value>(body) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    let mut seen = BTreeSet::new();
    for item in items {
        let Some(title) = item.get("title").and_then(|v| {
            v.as_str().map(str::to_string).or_else(|| {
                v.get("rendered")
                    .and_then(|r| r.as_str())
                    .map(str::to_string)
            })
        }) else {
            continue;
        };
        let Some(url) = item.get("url").and_then(|v| v.as_str()) else {
            continue;
        };
        let key = norm_url(url);
        if key.is_empty() || !seen.insert(key) {
            continue;
        }
        out.push(SearchResult {
            title: clean_text(&title),
            url: abs_url(origin, url),
            image: String::new(),
            genres: Vec::new(),
            seasons: Vec::new(),
        });
    }
    out
}

pub fn merge_results(
    html_results: Vec<SearchResult>,
    rest_results: Vec<SearchResult>,
) -> Vec<SearchResult> {
    let mut have = html_results
        .iter()
        .map(|r| norm_url(&r.url))
        .collect::<BTreeSet<_>>();
    let mut slugs = html_results
        .iter()
        .map(|r| {
            norm_url(&r.url)
                .rsplit('/')
                .next()
                .unwrap_or("")
                .to_string()
        })
        .collect::<BTreeSet<_>>();
    let mut merged = html_results;
    for result in rest_results {
        let key = norm_url(&result.url);
        let slug = key.rsplit('/').next().unwrap_or("").to_string();
        if have.contains(&key) || slugs.contains(&slug) {
            continue;
        }
        have.insert(key);
        slugs.insert(slug);
        merged.push(result);
    }
    merged
}

// ── Page metadata / series / season ──────────────────────────────────

fn slug_title(url: &str) -> String {
    url.trim_end_matches('/')
        .rsplit('/')
        .next()
        .unwrap_or("")
        .replace('-', " ")
        .split_whitespace()
        .map(|word| {
            let mut chars = word.chars();
            match chars.next() {
                Some(first) => first.to_uppercase().collect::<String>() + chars.as_str(),
                None => String::new(),
            }
        })
        .collect::<Vec<_>>()
        .join(" ")
}

fn page_title(html: &Html, url: &str) -> String {
    html.select(&sel("h1"))
        .next()
        .map(|h1| clean_text(&h1.text().collect::<Vec<_>>().join(" ")))
        .filter(|title| !title.is_empty())
        .unwrap_or_else(|| slug_title(url))
}

fn page_genres(html: &Html) -> Vec<String> {
    for selector in ["a.cf-genre-tag", "div.ctgrs a", "a[href*='/genres/']"] {
        let Ok(selector) = Selector::parse(selector) else {
            continue;
        };
        let mut genres = Vec::new();
        for element in html.select(&selector) {
            let text = clean_text(&element.text().collect::<Vec<_>>().join(" "));
            if !text.is_empty() && !genres.contains(&text) {
                genres.push(text);
            }
        }
        if !genres.is_empty() {
            return genres;
        }
    }
    Vec::new()
}

fn extract_year(html: &Html) -> Option<String> {
    if let Ok(selector) = Selector::parse("span.cf-stat-item[title]") {
        for element in html.select(&selector) {
            let title = element.value().attr("title").unwrap_or("").to_ascii_lowercase();
            if title.contains("ann") || title.contains("año") || title.contains("year") {
                let text = clean_text(&element.text().collect::<Vec<_>>().join(" "));
                let digits: String = text.chars().filter(|c| c.is_ascii_digit()).collect();
                if digits.len() == 4 {
                    return Some(digits);
                }
                if !text.is_empty() {
                    return Some(text);
                }
            }
        }
    }
    // Older theme fallback.
    html.select(&sel("span.fwb.fz20.e-fz25.dib"))
        .next()
        .map(|el| clean_text(&el.text().collect::<Vec<_>>().join(" ")))
        .filter(|text| !text.is_empty() && text != "Unknown")
}

fn extract_metadata(html: &Html, genres: &[String], year: &str) -> MediaMetadata {
    let synopsis = html
        .select(&sel("#cfSynopsis"))
        .next()
        .map(|element| clean_text(&element.text().collect::<Vec<_>>().join(" ")))
        .unwrap_or_default();
    let mut cast: Vec<String> = Vec::new();
    if let Ok(selector) = Selector::parse("#cfCastPanelCasting .cf-cast-name") {
        for element in html.select(&selector) {
            let name = clean_text(&element.text().collect::<Vec<_>>().join(" "));
            if !name.is_empty() && !cast.contains(&name) {
                cast.push(name);
            }
        }
    }
    let mut directors: Vec<String> = Vec::new();
    if let Ok(selector) = Selector::parse("#cfCastPanelRealisateurs .cf-cast-name") {
        for element in html.select(&selector) {
            let name = clean_text(&element.text().collect::<Vec<_>>().join(" "));
            if !name.is_empty() && !directors.contains(&name) {
                directors.push(name);
            }
        }
    }
    let rating = html
        .select(&sel(".cf-stat-rating .cf-stat-primary"))
        .next()
        .map(|element| clean_text(&element.text().collect::<Vec<_>>().join(" ")))
        .unwrap_or_default();
    let quality = html
        .select(&sel(".cf-movie-quality-badge"))
        .next()
        .map(|element| clean_text(&element.text().collect::<Vec<_>>().join(" ")))
        .unwrap_or_default();
    let trailer_url = Regex::new(r#"data-trailer=["']([^"']+)["']"#)
        .ok()
        .and_then(|regex| regex.captures(&html.html()).and_then(|cap| cap.get(1).map(|m| m.as_str().to_string())))
        .map(|value| {
            if value.starts_with("http") {
                value
            } else {
                format!("https://www.youtube.com/watch?v={value}")
            }
        })
        .unwrap_or_default();
    MediaMetadata {
        synopsis,
        genres: genres.to_vec(),
        year: year.to_string(),
        cast,
        directors,
        rating,
        quality,
        trailer_url,
        ..MediaMetadata::default()
    }
}

fn extract_cover(html: &Html, body: &str, origin: &str) -> String {
    let mut candidates: Vec<String> = Vec::new();
    if let Some(meta) = html.select(&sel("meta[property='og:image']")).next() {
        if let Some(content) = meta.value().attr("content") {
            candidates.push(content.to_string());
        }
    }
    for css in ["div.title-img img", "div.poster img"] {
        if let Some(img) = html.select(&sel(css)).next() {
            if let Some(src) = img.value().attr("src") {
                candidates.push(src.to_string());
            }
        }
    }
    let mut tmdb: Vec<String> = Vec::new();
    for img in html.select(&sel("img[src]")) {
        if let Some(src) = img.value().attr("src") {
            if src.contains("image.tmdb.org/t/p/") {
                tmdb.push(src.to_string());
            }
        }
    }
    candidates.extend(tmdb.iter().filter(|src| src.contains("/w500/")).cloned());
    candidates.extend(tmdb);
    if let Some(cap) = Regex::new(r#"(?:https?:)?//image\.tmdb\.org/t/p/w\d+/[^"'\s>]+"#)
        .unwrap()
        .find(body)
    {
        candidates.push(cap.as_str().to_string());
    }
    candidates
        .into_iter()
        .find(|candidate| !candidate.trim().is_empty())
        .map(|candidate| {
            // The site sometimes ships a concatenated prefix such as
            // "https://image.tmdb.org/t/p/w342https://image.tmdb.org/...".
            let candidate = candidate.trim();
            if let Some(index) = candidate[1..].find("http") {
                candidate[index + 1..].to_string()
            } else {
                candidate.to_string()
            }
        })
        .map(|candidate| abs_url(origin, &candidate))
        .unwrap_or_default()
}

fn button_label(button: scraper::ElementRef<'_>) -> String {
    let lang = button
        .select(&sel("span.cf-server-tab-lang"))
        .next()
        .map(|span| clean_text(&span.text().collect::<Vec<_>>().join(" ")))
        .unwrap_or_default();
    let full = clean_text(&button.text().collect::<Vec<_>>().join(" "));
    if lang.is_empty() {
        full
    } else {
        clean_text(&full.replace(&lang, ""))
    }
}

pub fn parse_series_seasons(html: &Html, url: &str) -> Vec<SeasonAccess> {
    let base = url.split('#').next().unwrap_or(url).trim_end_matches('/');
    let mut seasons = Vec::new();
    for button in html.select(&sel("button[data-season]")) {
        let Some(key) = button.value().attr("data-season") else {
            continue;
        };
        let mut label = button_label(button);
        if label.is_empty() {
            label = format!("Saison {key}");
        }
        let selector = format!(
            ".cf-episodes-panel[data-panel='{}'] .cf-episode-item",
            key.replace('\'', "")
        );
        let count = Selector::parse(&selector)
            .map(|sel| html.select(&sel).count())
            .unwrap_or(0);
        if count > 0 {
            label = format!("{label} · {count} ep");
        }
        seasons.push(SeasonAccess {
            title: label,
            url: format!("{base}#panel={key}"),
        });
    }
    if seasons.is_empty() && html.select(&sel(".cf-episode-item")).next().is_some() {
        seasons.push(SeasonAccess {
            title: "Episodes".to_string(),
            url: format!("{base}#panel=0"),
        });
    }
    seasons
}

fn series_from_html(html: &Html, url: &str, origin: &str) -> Series {
    let body = html.html();
    let genres = page_genres(html);
    let year = extract_year(html).unwrap_or_default();
    let metadata = extract_metadata(html, &genres, &year);
    Series {
        title: page_title(html, url),
        url: url.to_string(),
        image: extract_cover(html, &body, origin),
        genres,
        seasons: parse_series_seasons(html, url),
        metadata,
    }
}

fn season_title(html: &Html, panel: &str) -> String {
    if !panel.is_empty() {
        let selector = format!("button[data-season='{}']", panel.replace('\'', ""));
        if let Ok(sel) = Selector::parse(&selector) {
            if let Some(button) = html.select(&sel).next() {
                let label = button_label(button);
                if !label.is_empty() {
                    return label;
                }
            }
        }
        return format!("Saison {panel}");
    }
    "Episodes".to_string()
}

fn parse_season_episodes(html: &Html, panel: &str) -> Vec<EpisodeAccess> {
    let selector = if panel.is_empty() {
        ".cf-episodes-panel".to_string()
    } else {
        format!(
            ".cf-episodes-panel[data-panel='{}']",
            panel.replace('\'', "")
        )
    };
    let Ok(panel_sel) = Selector::parse(&selector) else {
        return Vec::new();
    };
    let mut episodes = Vec::new();
    let mut seen = BTreeSet::new();
    let onclick_re = Regex::new(r#"href=['"]([^'"]+)['"]"#).unwrap();
    for panel_el in html.select(&panel_sel) {
        for item in panel_el.select(&sel(".cf-episode-item")) {
            let onclick = item.value().attr("onclick").unwrap_or("");
            let Some(url) = onclick_re
                .captures(onclick)
                .and_then(|cap| cap.get(1))
                .map(|m| m.as_str().to_string())
            else {
                continue;
            };
            if !seen.insert(url.clone()) {
                continue;
            }
            let title = item
                .select(&sel(".cf-episode-title"))
                .next()
                .map(|el| clean_text(&el.text().collect::<Vec<_>>().join(" ")))
                .filter(|title| !title.is_empty())
                .unwrap_or_else(|| format!("Episode {}", episodes.len() + 1));
            episodes.push(EpisodeAccess { title, url });
        }
    }
    episodes
}

// ── Players ──────────────────────────────────────────────────────────

fn parse_cfservers(body: &str) -> Vec<Player> {
    let Some(cap) = Regex::new(r"(?s)var\s+cfServers\s*=\s*(\[.*?\])\s*;")
        .unwrap()
        .captures(body)
    else {
        return Vec::new();
    };
    let Ok(Value::Array(items)) = serde_json::from_str::<Value>(cap.get(1).unwrap().as_str())
    else {
        return Vec::new();
    };
    let mut players = Vec::new();
    let mut seen = BTreeSet::new();
    for item in items {
        let Some(url) = item.get("embed_url").and_then(|v| v.as_str()) else {
            continue;
        };
        if url.is_empty() || !seen.insert(url.to_string()) {
            continue;
        }
        let name = item
            .get("nombre")
            .and_then(|v| v.as_str())
            .map(str::to_string)
            .unwrap_or_else(|| "Lecteur".to_string());
        let language = item
            .get("idioma")
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .trim()
            .to_string();
        players.push(Player {
            name,
            url: url.to_string(),
            language,
            headers: Vec::new(),
            slot: None,
        });
    }
    players
}

fn parse_aggregator_players(body: &str) -> Vec<Player> {
    let doc = Html::parse_document(body);
    let mut players = Vec::new();
    let mut seen = BTreeSet::new();
    let onclick_re = Regex::new(r#"showVideo\(\s*['"]([^'"]+)['"]"#).unwrap();
    for li in doc.select(&sel("li[onclick]")) {
        let onclick = li.value().attr("onclick").unwrap_or("");
        if !onclick.contains("showVideo") {
            continue;
        }
        let Some(raw) = onclick_re
            .captures(onclick)
            .and_then(|cap| cap.get(1))
            .map(|m| m.as_str().to_string())
        else {
            continue;
        };
        let Some(decoded) = b64_decode(&raw) else {
            continue;
        };
        let url = String::from_utf8_lossy(&decoded).trim().to_string();
        if !url.starts_with("http") || !seen.insert(url.clone()) {
            continue;
        }
        let name = li
            .select(&sel("span"))
            .next()
            .map(|span| {
                clean_text(&span.text().collect::<Vec<_>>().join(" "))
                    .split(" /")
                    .next()
                    .unwrap_or("")
                    .to_string()
            })
            .filter(|name| !name.is_empty())
            .unwrap_or_else(|| "Lecteur".to_string());
        players.push(Player {
            name,
            url,
            language: String::new(),
            headers: Vec::new(),
            slot: None,
        });
    }
    players
}

fn b64_decode(raw: &str) -> Option<Vec<u8>> {
    let value = raw.trim();
    base64::engine::general_purpose::STANDARD
        .decode(value)
        .or_else(|_| base64::engine::general_purpose::STANDARD_NO_PAD.decode(value))
        .ok()
}

// Keep the compiler honest: these helpers are shared with future sources.
#[allow(dead_code)]
fn _pairs_for_headers(headers: &[(String, String)]) -> Vec<(&str, &str)> {
    pairs(headers)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    const CARD_HTML: &str = r#"
      <a href="/film/a.html"><img alt="Film A" src="//image.tmdb.org/t/p/w500/a.jpg"></a>
      <a href="/serie/b/"><img alt="Série B" src="/cover-b.jpg"></a>
      <a href="/film/a.html"><img alt="Film A doublon" src="/dup.jpg"></a>
      <a href="/personne/x"><img alt="Pas une fiche" src="/x.jpg"></a>
    "#;

    #[test]
    fn cards_keep_images_and_dedupe() {
        let cards = parse_cards(CARD_HTML, "https://coflix.ac");
        assert_eq!(cards.len(), 2);
        assert_eq!(cards[0].title, "Film A");
        assert_eq!(cards[0].image, "https://image.tmdb.org/t/p/w500/a.jpg");
        assert_eq!(cards[1].url, "https://coflix.ac/serie/b/");
        assert_eq!(cards[1].image, "https://coflix.ac/cover-b.jpg");
    }

    #[test]
    fn rest_results_are_merged_without_duplicate_slugs() {
        let rest = json!([
            {"title": {"rendered": "Film A"}, "url": "https://coflix.ac/film/a.html"},
            {"title": "Série C", "url": "https://coflix.ac/serie/c/"},
            {"title": "Manquant", "url": "https://coflix.ac/serie/b/"}
        ]);
        let merged = merge_results(
            parse_cards(CARD_HTML, "https://coflix.ac"),
            parse_rest_search(&rest.to_string(), "https://coflix.ac"),
        );
        assert_eq!(
            merged.iter().map(|r| r.title.as_str()).collect::<Vec<_>>(),
            vec!["Film A", "Série B", "Série C"]
        );
        assert_eq!(merged[2].image, "");
    }

    const SERIES_HTML: &str = r#"
      <html><head><meta property="og:image" content="//image.tmdb.org/t/p/w500/x.jpg"></head>
      <body><h1>Série</h1><div class="ctgrs"><a>Drame</a></div>
      <button data-season="1">Saison 1 <span class="cf-server-tab-lang">VF</span></button>
      <button data-season="2">Saison 2</button>
      <div class="cf-episodes-panel" data-panel="1">
        <div class="cf-episode-item" onclick="window.location.href='/episode/s-1x1/'"><div class="cf-episode-title">Épisode 1</div></div>
      </div>
      <div class="cf-episodes-panel" data-panel="2">
        <div class="cf-episode-item" onclick="window.location.href='/episode/s-2x1/'"><div class="cf-episode-title">Épisode 1</div></div>
        <div class="cf-episode-item" onclick="window.location.href='/episode/s-2x2/'"><div class="cf-episode-title">Épisode 2</div></div>
      </div></body></html>
    "#;

    #[test]
    fn series_buttons_and_panel_episodes_parse() {
        let html = Html::parse_document(SERIES_HTML);
        let seasons = parse_series_seasons(&html, "https://coflix.ac/serie/s/");
        assert_eq!(seasons.len(), 2);
        assert_eq!(seasons[0].title, "Saison 1 · 1 ep");
        assert!(seasons[0].url.ends_with("#panel=1"));
        assert_eq!(seasons[1].title, "Saison 2 · 2 ep");
        assert_eq!(season_title(&html, "1"), "Saison 1");
        let eps = parse_season_episodes(&html, "1");
        assert_eq!(eps.len(), 1);
        assert_eq!(eps[0].title, "Épisode 1");
    }

    #[test]
    fn cover_prefers_tmdb_w500() {
        let html = Html::parse_document(
            r#"<img src="https://img/other.jpg"><img src="https://image.tmdb.org/t/p/w342/e.jpg"><img src="https://image.tmdb.org/t/p/w500/p.jpg">"#,
        );
        assert_eq!(
            extract_cover(&html, "", "https://coflix.ac"),
            "https://image.tmdb.org/t/p/w500/p.jpg"
        );
    }

    #[test]
    fn cfservers_and_aggregator_players_parse() {
        let body = r#"var cfServers = [{"nombre":"Uqload","embed_url":"https://uqload.cx/e/x"},{"nombre":"Wish","embed_url":"https://wishonly.site/e/y"}];"#;
        let players = parse_cfservers(body);
        assert_eq!(players.len(), 2);
        assert_eq!(players[0].name, "Uqload");

        let encoded =
            base64::engine::general_purpose::STANDARD.encode(b"https://uqload.cx/e/aggregator");
        let agg = format!(
            "<li onclick=\"showVideo('{encoded}')\"><span>Lecteurvideo 1 / Uqload</span></li>"
        );
        let players = parse_aggregator_players(&agg);
        assert_eq!(players.len(), 1);
        assert_eq!(players[0].name, "Lecteurvideo 1");
        assert_eq!(players[0].url, "https://uqload.cx/e/aggregator");
    }
}
