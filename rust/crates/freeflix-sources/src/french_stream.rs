//! French-Stream source.
//!
//! Port of the Python `scraping/french_stream.py` pipeline: paginated AJAX
//! search (series cards carry a `data-seasons` JSON attribute) with a local
//! sitemap fallback when the AJAX endpoint is blocked, movie/season content
//! via `film_api.php` / `ep-data.php`, `fsprotect` unwrapping and the
//! dead-player filter. Player extraction itself lives in `freeflix-resolver`.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};

use futures::StreamExt;

use base64::Engine as _;
use freeflix_core::{
    clean_text, Episode, Error, MediaMetadata, Player, Result, SearchResult, Season, SeasonChoice,
};
use freeflix_http::{HttpClient, HttpResponse};
use regex::Regex;
use scraper::{Html, Selector};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use url::Url;

pub const KNOWN_ORIGINS: &[&str] = &[
    "https://fs26.lol",
    "https://french-stream.net",
    "https://french-stream.one",
];

/// Poster cache shared across searches. French-Stream pages expose the
/// poster as `img.dvd-thumbnail`; the sitemap fallback only has titles, so we
/// fetch each result page once instead of leaving every card imageless.
static POSTER_CACHE: OnceLock<Mutex<BTreeMap<String, String>>> = OnceLock::new();

const PROTECT_HOSTS: &[&str] = &["fsprotect.link", "fsprotect.net", "fsprotect.xyz"];
const DEAD_PLAYER_HOSTS: &[&str] = &[
    "trakx.lol",
    "multiup.us",
    "multiup.io",
    "bysesayeveum.com",
    "waaw.to",
];
const DEAD_PLAYER_PATHS: &[&str] = &["chamber_go.php"];

// ── Sitemap fallback tuning ──────────────────────────────────────────
// Mirrors the Python fallback: the AJAX search endpoint now answers 403 even
// to a real browser, while the public sitemaps still answer 200. Parsing the
// ~50k catalogue URLs once and caching the list makes later searches cheap.
const SITEMAP_TTL: Duration = Duration::from_secs(6 * 60 * 60);
const SITEMAP_MAX_FILES: usize = 12;
const SITEMAP_MAX_RESULTS: usize = 40;
const SITEMAP_CONCURRENCY: usize = 4;
const SLUG_JUNK: &[&str] = &[
    "film",
    "films",
    "streaming",
    "complet",
    "complete",
    "gratuit",
    "vf",
    "vostfr",
    "vfq",
    "hd",
    "1080p",
    "720p",
    "4k",
    "en",
    "ligne",
    "regarder",
    "voir",
    "series",
    "serie",
    "saison",
];

#[derive(Debug, Clone)]
struct SitemapCacheEntry {
    fetched_at: Instant,
    urls: Vec<String>,
}

/// Process-wide sitemap cache, keyed by mirror host. `search_all` builds a
/// fresh `FrenchStream` per query, so a per-instance cache would refetch the
/// ~50k-URL catalogue on every search. Shared across instances and bounded by
/// the six-hour TTL.
static SITEMAP_CACHE: OnceLock<Mutex<BTreeMap<String, SitemapCacheEntry>>> = OnceLock::new();

/// Serializes sitemap downloads: a search started while the catalogue is being
/// preloaded waits for that download instead of starting a second one.
static SITEMAP_FETCH: futures::lock::Mutex<()> = futures::lock::Mutex::new(());

fn sitemap_cache() -> &'static Mutex<BTreeMap<String, SitemapCacheEntry>> {
    SITEMAP_CACHE.get_or_init(|| Mutex::new(BTreeMap::new()))
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SearchPage {
    pub results: Vec<SearchResult>,
    pub has_more: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Movie {
    pub title: String,
    pub url: String,
    pub image: String,
    pub genres: Vec<String>,
    pub players: Vec<Player>,
    pub metadata: MediaMetadata,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "kind", content = "data", rename_all = "lowercase")]
pub enum Content {
    Movie(Movie),
    Season(Season),
}

pub struct FrenchStream {
    http: Arc<dyn HttpClient>,
    origin: String,
    fsschal: Mutex<Option<String>>,
}

impl FrenchStream {
    pub fn new(http: Arc<dyn HttpClient>, origin: impl Into<String>) -> Self {
        Self {
            http,
            origin: origin.into().trim_end_matches('/').to_string(),
            fsschal: Mutex::new(None),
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

    fn cookie(&self) -> Option<String> {
        self.fsschal.lock().ok().and_then(|g| g.clone())
    }

    fn set_cookie(&self, value: &str) {
        if let Ok(mut guard) = self.fsschal.lock() {
            *guard = Some(value.to_string());
        }
    }

    fn with_cookie(&self, headers: &[(String, String)]) -> Vec<(String, String)> {
        let mut out = headers.to_vec();
        if let Some(value) = self.cookie() {
            out = upsert(&out, "Cookie", format!("fsschal={value}"));
        }
        out
    }

    /// GET with mirror failover: the mirrors serve the same catalogue under
    /// the same paths, and one of them is regularly down or misconfigured.
    async fn request_get(&self, url: &str, referer: &str) -> Result<HttpResponse> {
        let candidates = mirror_candidates(url);
        if candidates.is_empty() {
            return self.request_get_once(url, referer).await;
        }
        let mut failure = None;
        // Some networks block one mirror, others drop a connection now and
        // then: every mirror gets a second chance.
        for _ in 0..2 {
            for (candidate, origin, index) in &candidates {
                let same = candidate == url;
                let own_referer = format!("{origin}/");
                let referer = if same { referer } else { &own_referer };
                match self.request_get_once(candidate, referer).await {
                    Ok(response) if response.status == 200 => {
                        WORKING_ORIGIN.store(*index, Ordering::Relaxed);
                        return Ok(response);
                    }
                    Ok(response) if same => return Ok(response),
                    Ok(_) => {}
                    Err(error) if same => match error {
                        Error::Http(_) => failure = Some(error),
                        other => return Err(other),
                    },
                    Err(_) => {}
                }
            }
        }
        Err(failure.unwrap_or_else(|| Error::Http("no mirror answered".to_string())))
    }

    async fn request_get_once(&self, url: &str, referer: &str) -> Result<HttpResponse> {
        let headers = self.with_cookie(&[("Referer".to_string(), referer.to_string())]);
        let mut resp = self
            .http
            .get_with_headers(url, &Self::pairs(&headers))
            .await
            .map_err(|e| Error::Http(e.to_string()))?;
        if is_challenge_page(&resp.body) {
            self.set_cookie(&fsschal_value(&resp.body));
            let headers = self.with_cookie(&[("Referer".to_string(), referer.to_string())]);
            resp = self
                .http
                .get_with_headers(url, &Self::pairs(&headers))
                .await
                .map_err(|e| Error::Http(e.to_string()))?;
            if is_challenge_page(&resp.body) {
                return Err(Error::Unsupported(
                    "French-Stream anti-robot challenge".to_string(),
                ));
            }
        }
        Ok(resp)
    }

    async fn request_post_form(
        &self,
        url: &str,
        referer: &str,
        body: &str,
    ) -> Result<HttpResponse> {
        let headers = self.with_cookie(&[
            ("Referer".to_string(), referer.to_string()),
            (
                "Content-Type".to_string(),
                "application/x-www-form-urlencoded".to_string(),
            ),
        ]);
        let mut resp = self
            .http
            .post_json(url, &Self::pairs(&headers), body)
            .await
            .map_err(|e| Error::Http(e.to_string()))?;
        if is_challenge_page(&resp.body) {
            self.set_cookie(&fsschal_value(&resp.body));
            let headers = self.with_cookie(&[
                ("Referer".to_string(), referer.to_string()),
                (
                    "Content-Type".to_string(),
                    "application/x-www-form-urlencoded".to_string(),
                ),
            ]);
            resp = self
                .http
                .post_json(url, &Self::pairs(&headers), body)
                .await
                .map_err(|e| Error::Http(e.to_string()))?;
            if is_challenge_page(&resp.body) {
                return Err(Error::Unsupported(
                    "French-Stream anti-robot challenge".to_string(),
                ));
            }
        }
        Ok(resp)
    }

    /// One result page of the AJAX search.
    async fn ajax_search_page(&self, query: &str, page: u32) -> Result<SearchPage> {
        let form = url::form_urlencoded::Serializer::new(String::new())
            .append_pair("query", query)
            .append_pair("page", &page.to_string())
            .finish();
        let referer = format!("{}/", self.origin);
        let url = format!("{}/engine/ajax/search.php", self.origin);
        let resp = self.request_post_form(&url, &referer, &form).await?;
        if resp.status != 200 {
            return Err(Error::Status {
                status: resp.status,
                url: resp.final_url,
            });
        }
        let (results, has_more) = parse_search(&resp.body, &self.origin);
        Ok(SearchPage { results, has_more })
    }

    /// One result page of the search.
    ///
    /// The AJAX endpoint now answers 403 (or an empty/challenge page) even to
    /// a real browser, so on page 1 fall back to a local title search over the
    /// public sitemaps, cached for 6 h. Deeper pages have no sitemap
    /// equivalent: they keep the AJAX result/error.
    pub async fn search_page(&self, query: &str, page: u32) -> Result<SearchPage> {
        let page = page.max(1);
        match self.ajax_search_page(query, page).await {
            Ok(parsed) if !parsed.results.is_empty() || parsed.has_more || page > 1 => Ok(parsed),
            Ok(parsed) => {
                let results = self.sitemap_search(query).await;
                if results.is_empty() {
                    Ok(parsed)
                } else {
                    Ok(SearchPage {
                        results,
                        has_more: false,
                    })
                }
            }
            Err(error) if page > 1 => Err(error),
            Err(error) => {
                let results = self.sitemap_search(query).await;
                if results.is_empty() {
                    Err(error)
                } else {
                    Ok(SearchPage {
                        results,
                        has_more: false,
                    })
                }
            }
        }
    }

    pub async fn search(&self, query: &str) -> Result<Vec<SearchResult>> {
        Ok(self.search_page(query, 1).await?.results)
    }

    /// Search and fill missing posters by reading each content page.
    ///
    /// The AJAX endpoint already returns the poster on every card; the public
    /// sitemap fallback does not. This method keeps both paths consistent,
    /// with a 6-worker bound and a process-wide cache so scrolling/searching
    /// again does not re-download the same page.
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
        let cover = match self
            .request_get(url, &format!("{}/", self.origin))
            .await
        {
            Ok(resp) if resp.status == 200 => page_image(&resp.body, &self.origin),
            _ => String::new(),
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
            if cover.is_empty() {
                continue;
            }
            let result = &mut results[index];
            result.image = cover.clone();
            if let Some(first) = result.seasons.first_mut() {
                if first.poster.is_empty() {
                    first.poster = cover;
                }
            }
        }
    }

    /// New films, new series and films of the moment, posters included: the
    /// whole home page of the site costs a single request.
    pub async fn latest(&self) -> Result<Latest> {
        let mut origins = vec![self.origin.clone()];
        origins.extend(KNOWN_ORIGINS.iter().map(|origin| origin.to_string()));
        let working = WORKING_ORIGIN.load(Ordering::Relaxed);
        if working > 0 {
            origins.insert(0, KNOWN_ORIGINS[working].to_string());
        }
        origins.dedup();
        let mut last = Error::Parse("French-Stream home page is empty".to_string());
        for origin in origins {
            let (home, films, series) = (
                format!("{origin}/"),
                format!("{origin}/films/"),
                format!("{origin}/s-tv/"),
            );
            // The home page only shows six titles per category.
            let (home, films, series) = futures::join!(
                self.request_get_once(&home, &origin),
                self.request_get_once(&films, &origin),
                self.request_get_once(&series, &origin),
            );
            match home {
                Ok(resp) if resp.status == 200 => {
                    let mut latest = parse_home(&resp.body, &origin);
                    for (page, rail) in [(films, &mut latest.films), (series, &mut latest.series)] {
                        let cards = match page {
                            Ok(page) if page.status == 200 => {
                                poster_cards(Html::parse_document(&page.body).root_element(), &origin)
                            }
                            _ => Vec::new(),
                        };
                        if cards.len() > rail.len() {
                            *rail = cards;
                        }
                    }
                    if !latest.films.is_empty() || !latest.series.is_empty() {
                        if let Some(index) = KNOWN_ORIGINS.iter().position(|known| *known == origin)
                        {
                            WORKING_ORIGIN.store(index, Ordering::Relaxed);
                        }
                        return Ok(latest);
                    }
                }
                Ok(resp) => {
                    last = Error::Status {
                        status: resp.status,
                        url: resp.final_url,
                    }
                }
                Err(error) => last = error,
            }
        }
        Err(last)
    }

    /// Local title search over the public catalogue sitemaps.
    pub async fn sitemap_search(&self, query: &str) -> Vec<SearchResult> {
        let urls = self.sitemap_urls().await;
        sitemap_search_from_urls(query, &urls)
    }

    /// All seasons of the series containing `url`, discovered from the public
    /// sitemap. The sitemap groups seasons under their base slug (e.g.
    /// `from-saison-1`, `from-saison-2`), so this also works when the app only
    /// has the URL of one season.
    pub async fn seasons_for(&self, url: &str) -> Vec<SeasonChoice> {
        if season_parts(url).is_none() {
            return Vec::new();
        }
        let urls = self.sitemap_urls().await;
        seasons_for_url(url, &urls)
    }

    /// Load the sitemap cache ahead of the first search.
    pub async fn warm_sitemap(&self) {
        self.sitemap_urls().await;
    }

    async fn sitemap_urls(&self) -> Vec<String> {
        let _fetching = SITEMAP_FETCH.lock().await;
        for origin in self.search_origins() {
            if let Some(urls) = self.cached_sitemap(&origin) {
                if !urls.is_empty() {
                    return urls;
                }
            }
            let urls = self.fetch_sitemap_urls(&origin).await;
            if !urls.is_empty() {
                self.store_sitemap(&origin, &urls);
                return urls;
            }
        }
        Vec::new()
    }

    fn search_origins(&self) -> Vec<String> {
        let mut origins = vec![self.origin.clone()];
        for origin in KNOWN_ORIGINS {
            let candidate = origin.trim_end_matches('/').to_string();
            if !origins
                .iter()
                .any(|known| known.trim_end_matches('/') == candidate)
            {
                origins.push(candidate);
            }
        }
        origins
    }

    async fn fetch_sitemap_urls(&self, origin: &str) -> Vec<String> {
        let base = origin.trim_end_matches('/');
        let referer = format!("{base}/");
        let index = match self
            .request_get(&format!("{base}/sitemap.xml"), &referer)
            .await
        {
            Ok(resp) if resp.status == 200 => resp,
            _ => return Vec::new(),
        };
        let sitemaps: Vec<String> = sitemap_locs(&index.body)
            .into_iter()
            .take(SITEMAP_MAX_FILES)
            .filter(|sitemap| sitemap.starts_with("http"))
            .collect();
        // The mirror can expose a dozen large sitemap files; fetching them
        // concurrently (bounded) cuts the first-search latency drastically.
        let batches: Vec<Vec<String>> = futures::stream::iter(sitemaps)
            .map(|sitemap| {
                let referer = referer.clone();
                async move {
                    match self.request_get(&sitemap, &referer).await {
                        Ok(resp) if resp.status == 200 => sitemap_locs(&resp.body),
                        _ => Vec::new(),
                    }
                }
            })
            .buffered(SITEMAP_CONCURRENCY)
            .collect()
            .await;
        let mut seen = BTreeSet::new();
        batches
            .into_iter()
            .flatten()
            .filter(|url| is_sitemap_content_url(url) && seen.insert(url.clone()))
            .collect()
    }

    fn cached_sitemap(&self, origin: &str) -> Option<Vec<String>> {
        let host = origin_host(origin);
        let cache = sitemap_cache().lock().ok()?;
        let entry = cache.get(&host)?;
        if entry.fetched_at.elapsed() < SITEMAP_TTL {
            Some(entry.urls.clone())
        } else {
            None
        }
    }

    fn store_sitemap(&self, origin: &str, urls: &[String]) {
        if let Ok(mut cache) = sitemap_cache().lock() {
            cache.insert(
                origin_host(origin),
                SitemapCacheEntry {
                    fetched_at: Instant::now(),
                    urls: urls.to_vec(),
                },
            );
        }
    }

    fn rewrite_known_host(&self, url: &str) -> String {
        let Ok(parsed) = Url::parse(url) else {
            return url.to_string();
        };
        let host = parsed.host_str().unwrap_or("").to_lowercase();
        let known = KNOWN_ORIGINS.iter().any(|origin| {
            Url::parse(origin)
                .ok()
                .and_then(|u| u.host_str().map(str::to_lowercase))
                .map(|h| h == host)
                .unwrap_or(false)
        });
        let current_host = Url::parse(&self.origin)
            .ok()
            .and_then(|u| u.host_str().map(str::to_lowercase))
            .unwrap_or_default();
        if known && host != current_host {
            let path = parsed.path();
            let query = parsed.query().map(|q| format!("?{q}")).unwrap_or_default();
            return format!("{}{}{}", self.origin, path, query);
        }
        url.to_string()
    }

    /// Fetch a movie or season page and its API payload.
    pub async fn content(&self, url: &str) -> Result<Content> {
        let url = self.rewrite_known_host(url);
        let resp = self.request_get(&url, &format!("{}/", self.origin)).await?;
        if resp.status != 200 {
            return Err(Error::Status {
                status: resp.status,
                url: resp.final_url,
            });
        }
        let is_season = resp.body.contains("\"episodes-")
            || Regex::new(r"(?i)[-/](?:saison|season)[-_]?\d+")
                .unwrap()
                .is_match(&url);
        if is_season {
            self.series_season(&url, &resp.body).await
        } else {
            self.movie(&url, &resp.body).await
        }
    }

    async fn movie(&self, url: &str, page: &str) -> Result<Content> {
        let title = page_title(page, url);
        let image = page_image(page, &self.origin);
        let genres = page_genres(page);
        let metadata = page_metadata(page, &genres);
        let movie_id = url
            .trim_end_matches('/')
            .rsplit('/')
            .next()
            .unwrap_or("")
            .split('-')
            .next()
            .unwrap_or("");
        if movie_id.is_empty() {
            return Err(Error::Parse("French-Stream movie id missing".to_string()));
        }
        let api_url = format!("{}/engine/ajax/film_api.php?id={movie_id}", self.origin);
        let resp = self
            .request_get(&api_url, &format!("{}/", self.origin))
            .await?;
        let players = if resp.status == 200 {
            serde_json::from_str::<Value>(&resp.body)
                .map(|json| parse_film_players(&json, &self.origin))
                .unwrap_or_default()
        } else {
            Vec::new()
        };
        Ok(Content::Movie(Movie {
            title,
            url: url.to_string(),
            image,
            genres,
            players,
            metadata,
        }))
    }

    async fn series_season(&self, url: &str, page: &str) -> Result<Content> {
        let title = page_title(page, url);
        let serie_id = url
            .trim_end_matches('/')
            .rsplit('/')
            .next()
            .unwrap_or("")
            .split('-')
            .next()
            .unwrap_or("");
        if serie_id.is_empty() {
            return Err(Error::Parse("French-Stream series id missing".to_string()));
        }
        let api_url = format!("{}/ep-data.php?id={serie_id}", self.origin);
        let resp = self
            .request_get(&api_url, &format!("{}/", self.origin))
            .await?;
        let mut episodes: BTreeMap<String, Vec<Episode>> = BTreeMap::new();
        if resp.status == 200 {
            if let Ok(json) = serde_json::from_str::<Value>(&resp.body) {
                episodes = parse_series_languages(&json, &self.origin);
            }
        }
        let languages = episodes.keys().cloned().collect::<Vec<_>>();
        let genres = page_genres(page);
        let metadata = page_metadata(page, &genres);
        Ok(Content::Season(Season {
            title,
            url: url.to_string(),
            image: page_image(page, &self.origin),
            metadata,
            languages,
            episodes,
        }))
    }
}

fn upsert(headers: &[(String, String)], name: &str, value: String) -> Vec<(String, String)> {
    let mut out: Vec<(String, String)> = headers
        .iter()
        .filter(|(key, _)| !key.eq_ignore_ascii_case(name))
        .cloned()
        .collect();
    out.push((name.to_string(), value));
    out
}

// ── Challenge helpers ────────────────────────────────────────────────

fn is_challenge_page(body: &str) -> bool {
    let low = body.to_lowercase();
    (low.contains("anti-robot") && (low.contains("verification") || low.contains("fsschal")))
        || low.contains("cf-browser-verification")
        || low.contains("cf-chl")
        || low.contains("just a moment")
        || low.contains("checking your browser")
        || low.contains("attention required")
}

fn fsschal_value(body: &str) -> String {
    Regex::new(r"fsschal=([A-Za-z0-9_\-]{2,64})")
        .unwrap()
        .captures(body)
        .and_then(|cap| cap.get(1))
        .map(|m| m.as_str().to_string())
        .unwrap_or_else(|| "1".to_string())
}

// ── Search parsing ───────────────────────────────────────────────────

fn sel(css: &str) -> Selector {
    Selector::parse(css).expect("static CSS selector")
}

fn first_text(node: scraper::ElementRef<'_>, selectors: &[&str]) -> String {
    for css in selectors {
        if let Some(el) = node.select(&sel(css)).next() {
            let text = clean_text(&el.text().collect::<Vec<_>>().join(" "));
            if !text.is_empty() {
                return text;
            }
        }
    }
    String::new()
}

fn absolute_url(origin: &str, value: &str) -> String {
    if value.starts_with("http://") || value.starts_with("https://") {
        value.to_string()
    } else if value.starts_with("//") {
        format!("https:{value}")
    } else if value.starts_with('/') {
        format!("{}{}", origin.trim_end_matches('/'), value)
    } else if let Ok(base) = Url::parse(&format!("{}/", origin.trim_end_matches('/'))) {
        base.join(value)
            .map(|u| u.to_string())
            .unwrap_or_else(|_| value.to_string())
    } else {
        value.to_string()
    }
}

pub fn parse_search(body: &str, origin: &str) -> (Vec<SearchResult>, bool) {
    let doc = Html::parse_document(body);
    let mut results: Vec<SearchResult> = Vec::new();
    let mut seen: BTreeSet<String> = BTreeSet::new();
    let has_more = doc
        .select(&sel(".search-item.search-more"))
        .next()
        .is_some()
        || body.contains("search-more")
        || body.contains("data-page=\"");
    let onclick_re = Regex::new(r#"location\.href\s*=\s*['"]([^'"]+)['"]"#).unwrap();

    for card in doc.select(&sel("div.search-item")) {
        let classes = card.value().attr("class").unwrap_or("");
        if classes.split_whitespace().any(|c| c == "search-more") {
            continue;
        }
        let raw_seasons = card.value().attr("data-seasons");
        if raw_seasons.is_some() || classes.split_whitespace().any(|c| c == "search-series") {
            let mut seasons: Vec<SeasonChoice> = Vec::new();
            if let Some(raw) = raw_seasons {
                if let Ok(Value::Array(items)) = serde_json::from_str::<Value>(raw) {
                    for (index, item) in items.iter().enumerate() {
                        let rel = item.get("l").and_then(|v| v.as_str()).unwrap_or("");
                        if rel.is_empty() {
                            continue;
                        }
                        let n = item
                            .get("n")
                            .and_then(|v| {
                                v.as_u64()
                                    .or_else(|| v.as_str().and_then(|s| s.parse::<u64>().ok()))
                            })
                            .unwrap_or((index + 1) as u64) as u32;
                        seasons.push(SeasonChoice {
                            n,
                            url: absolute_url(origin, rel),
                            poster: absolute_url(
                                origin,
                                item.get("p").and_then(|v| v.as_str()).unwrap_or(""),
                            ),
                        });
                    }
                }
            }
            if seasons.is_empty() {
                continue;
            }
            let first = &seasons[0];
            let mut title = first_text(card, &["div.search-title"]);
            if title.is_empty() {
                if let Some(img) = card.select(&sel("img")).next() {
                    title = clean_text(img.value().attr("alt").unwrap_or(""));
                }
            }
            if title.is_empty() {
                title = slug_title(&first.url);
            }
            if !seen.insert(first.url.clone()) {
                continue;
            }
            results.push(SearchResult {
                title,
                url: first.url.clone(),
                image: first.poster.clone(),
                genres: Vec::new(),
                seasons,
            });
            continue;
        }

        let mut title = first_text(card, &["div.search-title"]);
        let onclick = card.value().attr("onclick").unwrap_or("");
        let rel = onclick_re
            .captures(onclick)
            .and_then(|cap| cap.get(1))
            .map(|m| m.as_str().to_string())
            .or_else(|| {
                card.select(&sel("a[href]"))
                    .next()
                    .and_then(|a| a.value().attr("href"))
                    .map(str::to_string)
            })
            .unwrap_or_default();
        if rel.is_empty() {
            continue;
        }
        let link = absolute_url(origin, &rel);
        if title.is_empty() {
            title = slug_title(&link);
        }
        let image = card
            .select(&sel("img"))
            .next()
            .and_then(|img| img.value().attr("src"))
            .map(|src| absolute_url(origin, src))
            .unwrap_or_default();
        if !seen.insert(link.clone()) {
            continue;
        }
        results.push(SearchResult {
            title,
            url: link,
            image,
            genres: Vec::new(),
            seasons: Vec::new(),
        });
    }

    (results, has_more)
}

fn slug_title(url: &str) -> String {
    let last = url
        .trim_end_matches('/')
        .rsplit('/')
        .next()
        .unwrap_or("")
        .split('-')
        .skip(1)
        .collect::<Vec<_>>()
        .join("-");
    if last.is_empty() {
        url.trim_end_matches('/')
            .rsplit('/')
            .next()
            .unwrap_or("")
            .replace('-', " ")
    } else {
        last.replace('-', " ")
    }
}

// ── Sitemap fallback ────────────────────────────────────────────────

fn origin_host(origin: &str) -> String {
    Url::parse(origin)
        .ok()
        .and_then(|url| url.host_str().map(str::to_lowercase))
        .unwrap_or_else(|| origin.trim_end_matches('/').to_lowercase())
}

fn sitemap_locs(body: &str) -> Vec<String> {
    let Ok(regex) = Regex::new(r"<loc>([^<]+)</loc>") else {
        return Vec::new();
    };
    regex
        .captures_iter(body)
        .filter_map(|cap| cap.get(1))
        .map(|m| m.as_str().trim().to_string())
        .filter(|loc| !loc.is_empty())
        .collect()
}

fn is_sitemap_content_url(url: &str) -> bool {
    // Called for every URL of the ~50k-entry sitemap: compile only once.
    static CONTENT_URL: OnceLock<Regex> = OnceLock::new();
    CONTENT_URL
        .get_or_init(|| Regex::new(r"/\d+-[^/]*\.html(?:$|\?)").expect("valid content regex"))
        .is_match(url)
}

/// Normalise text like the Python fallback: fold French accents, lowercase,
/// and collapse everything that is not `[a-z0-9]` into single spaces.
fn slug_norm(text: &str) -> String {
    let mut out = String::new();
    let mut pending_space = false;
    for ch in text.to_lowercase().chars() {
        let folded = match ch {
            'a'..='z' | '0'..='9' => Some(ch),
            'à' | 'á' | 'â' | 'ã' | 'ä' | 'å' => Some('a'),
            'è' | 'é' | 'ê' | 'ë' => Some('e'),
            'ì' | 'í' | 'î' | 'ï' => Some('i'),
            'ò' | 'ó' | 'ô' | 'õ' | 'ö' => Some('o'),
            'ù' | 'ú' | 'û' | 'ü' => Some('u'),
            'ç' => Some('c'),
            'ñ' => Some('n'),
            'ý' | 'ÿ' => Some('y'),
            _ => None,
        };
        match folded {
            Some(ch) => {
                if pending_space && !out.is_empty() {
                    out.push(' ');
                }
                pending_space = false;
                out.push(ch);
            }
            None => {
                if !out.is_empty() {
                    pending_space = true;
                }
            }
        }
    }
    out
}

fn slug_of(url: &str) -> String {
    let path = Url::parse(url)
        .map(|parsed| parsed.path().to_string())
        .unwrap_or_else(|_| url.to_string());
    let path = path.split('?').next().unwrap_or(path.as_str());
    let mut name = path.trim_end_matches('/').rsplit('/').next().unwrap_or("");
    if let Some(stripped) = name.strip_suffix(".html") {
        name = stripped;
    }
    let digits = name.chars().take_while(|c| c.is_ascii_digit()).count();
    if digits > 0 && name[digits..].starts_with('-') {
        name[digits + 1..].to_string()
    } else {
        name.to_string()
    }
}

fn display_title(slug: &str) -> String {
    let mut parts: Vec<&str> = slug.split('-').filter(|part| !part.is_empty()).collect();
    while let Some(last) = parts.last() {
        let low = last.to_lowercase();
        let is_year = last.len() == 4
            && (last.starts_with("19") || last.starts_with("20"))
            && last.chars().all(|c| c.is_ascii_digit());
        if SLUG_JUNK.contains(&low.as_str()) || is_year {
            parts.pop();
        } else {
            break;
        }
    }
    let joined = parts.join(" ");
    if joined.trim().is_empty() {
        slug.replace('-', " ").trim().to_string()
    } else {
        joined.trim().to_string()
    }
}

/// Rails of the home page.
#[derive(Debug, Clone, Default)]
pub struct Latest {
    pub films: Vec<SearchResult>,
    pub series: Vec<SearchResult>,
    /// Films of the moment, not necessarily new.
    pub popular: Vec<SearchResult>,
}

pub fn parse_home(body: &str, origin: &str) -> Latest {
    let doc = Html::parse_document(body);
    let mut latest = Latest::default();
    for section in doc.select(&sel("div.sect")) {
        let target = section
            .select(&sel("a.st-capt"))
            .next()
            .and_then(|link| link.value().attr("href"))
            .unwrap_or("");
        let cards = poster_cards(section, origin);
        match target {
            "/films/" => latest.films = cards,
            "/s-tv/" => latest.series = cards,
            "/film-commu/" => {}
            _ if latest.popular.is_empty() => latest.popular = cards,
            _ => {}
        }
    }
    latest
}

fn poster_cards(section: scraper::ElementRef<'_>, origin: &str) -> Vec<SearchResult> {
        let mut cards: Vec<SearchResult> = Vec::new();
        for link in section.select(&sel("a.short-poster")) {
            let href = link.value().attr("href").unwrap_or("");
            let title = clean_text(link.value().attr("alt").unwrap_or(""));
            let id = href
                .rsplit_once("newsid=")
                .map(|(_, id)| id)
                .unwrap_or_else(|| href.trim_start_matches('/'))
                .chars()
                .take_while(char::is_ascii_digit)
                .collect::<String>();
            if id.is_empty() || title.is_empty() {
                continue;
            }
            let image = link
                .select(&sel("img"))
                .next()
                .and_then(|img| img.value().attr("data-src").or(img.value().attr("src")))
                .map(|src| absolute_url(origin, src))
                .unwrap_or_default();
            cards.push(SearchResult {
                // The site only reads the id, but the season helpers need the
                // usual "<id>-<title>-saison-<n>.html" form.
                url: format!("{origin}/{id}-{}.html", title_slug(&title)),
                title,
                image,
                ..Default::default()
            });
        }
        cards
}

fn title_slug(title: &str) -> String {
    let mut slug = String::new();
    for character in title.to_lowercase().chars() {
        let plain = match character {
            'à' | 'â' | 'ä' => 'a',
            'é' | 'è' | 'ê' | 'ë' => 'e',
            'î' | 'ï' => 'i',
            'ô' | 'ö' => 'o',
            'ù' | 'û' | 'ü' => 'u',
            'ç' => 'c',
            other => other,
        };
        if plain.is_ascii_alphanumeric() {
            slug.push(plain);
        } else if !slug.is_empty() && !slug.ends_with('-') {
            slug.push('-');
        }
    }
    slug.trim_end_matches('-').to_string()
}

/// Mirror that answered last, tried first so a blocked one costs nothing.
static WORKING_ORIGIN: AtomicUsize = AtomicUsize::new(0);

/// The same page on every known mirror, with its origin and its rank.
fn mirror_candidates(url: &str) -> Vec<(String, &'static str, usize)> {
    let Some(path) = KNOWN_ORIGINS
        .iter()
        .find_map(|origin| url.strip_prefix(origin).filter(|rest| rest.starts_with('/')))
    else {
        return Vec::new();
    };
    let working = WORKING_ORIGIN.load(Ordering::Relaxed);
    let mut candidates: Vec<_> = KNOWN_ORIGINS
        .iter()
        .enumerate()
        .map(|(index, origin)| (format!("{origin}{path}"), *origin, index))
        .collect();
    // Default order: the page's own mirror, then the others.
    candidates.sort_by_key(|(candidate, _, index)| {
        (working == 0 || *index != working, candidate != url)
    });
    candidates
}

fn season_parts(url: &str) -> Option<(String, u32)> {
    // Called for every URL of the ~50k-entry sitemap: compile only once.
    static SEASON_SLUG: OnceLock<Regex> = OnceLock::new();
    let regex = SEASON_SLUG.get_or_init(|| {
        Regex::new(r"(?i)^(.+?)-saison-(\d+)(?:-.*)?$").expect("valid season regex")
    });
    let slug = slug_of(url);
    let captures = regex.captures(&slug)?;
    let base = captures.get(1)?.as_str().trim().to_string();
    let number = captures.get(2)?.as_str().parse::<u32>().ok()?;
    if base.is_empty() || number == 0 {
        return None;
    }
    Some((base.to_lowercase(), number))
}

/// Collect every season URL matching the series of `url`.
pub fn seasons_for_url(url: &str, urls: &[String]) -> Vec<SeasonChoice> {
    let Some((base, current)) = season_parts(url) else {
        return Vec::new();
    };
    // The opened page always wins over another upload of the same season.
    let mut seasons: BTreeMap<u32, String> = BTreeMap::from([(current, url.to_string())]);
    for candidate in urls {
        let Some((candidate_base, number)) = season_parts(candidate) else {
            continue;
        };
        if candidate_base == base {
            seasons.entry(number).or_insert_with(|| candidate.clone());
        }
    }
    seasons
        .into_iter()
        .map(|(n, url)| SeasonChoice {
            n,
            url,
            poster: String::new(),
        })
        .collect()
}

/// Title search over catalogue URLs (the AJAX endpoint being blocked).
pub fn sitemap_search_from_urls(query: &str, urls: &[String]) -> Vec<SearchResult> {
    let normalized_query = slug_norm(query);
    let q_tokens: Vec<&str> = normalized_query.split_whitespace().collect();
    if q_tokens.is_empty() {
        return Vec::new();
    }
    let Ok(season_re) = Regex::new(r"(?i)^(.+?)-saison-(\d+)(?:-.*)?$") else {
        return Vec::new();
    };
    let mut movies: Vec<(String, String)> = Vec::new();
    let mut series: BTreeMap<String, BTreeMap<u32, String>> = BTreeMap::new();
    for url in urls {
        let slug = slug_of(url);
        if slug.is_empty() {
            continue;
        }
        let normalized = slug_norm(&slug);
        let words: Vec<&str> = normalized.split_whitespace().collect();
        if !q_tokens.iter().all(|token| words.contains(token)) {
            continue;
        }
        if let Some(cap) = season_re.captures(&slug) {
            let base = cap.get(1).map(|m| m.as_str()).unwrap_or("");
            let number = cap
                .get(2)
                .and_then(|m| m.as_str().parse::<u32>().ok())
                .unwrap_or(0);
            if !base.is_empty() && number > 0 {
                series
                    .entry(base.to_lowercase())
                    .or_default()
                    .entry(number)
                    .or_insert_with(|| url.clone());
                continue;
            }
        }
        movies.push((slug, url.clone()));
    }

    let query_joined = q_tokens.join(" ");
    let score = |title: &str| {
        let norm = slug_norm(title);
        if norm == query_joined {
            0u8
        } else if norm.starts_with(&query_joined) {
            1
        } else {
            2
        }
    };
    let mut scored: Vec<(u8, usize, String, SearchResult)> = Vec::new();
    for (slug, url) in movies {
        let title = display_title(&slug);
        scored.push((
            score(&title),
            title.chars().count(),
            title.clone(),
            SearchResult {
                title,
                url,
                image: String::new(),
                genres: Vec::new(),
                seasons: Vec::new(),
            },
        ));
    }
    for (base, seasons) in series {
        if seasons.is_empty() {
            continue;
        }
        let title = display_title(&base);
        let ordered: Vec<SeasonChoice> = seasons
            .iter()
            .map(|(n, url)| SeasonChoice {
                n: *n,
                url: url.clone(),
                poster: String::new(),
            })
            .collect();
        let first_url = ordered
            .first()
            .map(|season| season.url.clone())
            .unwrap_or_default();
        scored.push((
            score(&title),
            title.chars().count(),
            title.clone(),
            SearchResult {
                title,
                url: first_url,
                image: String::new(),
                genres: Vec::new(),
                seasons: ordered,
            },
        ));
    }
    scored.sort_by(|a, b| {
        (a.0, a.1, a.2.to_lowercase())
            .cmp(&(b.0, b.1, b.2.to_lowercase()))
            .then_with(|| a.3.url.cmp(&b.3.url))
    });
    scored
        .into_iter()
        .take(SITEMAP_MAX_RESULTS)
        .map(|(_, _, _, result)| result)
        .collect()
}

// ── Page metadata ────────────────────────────────────────────────────

fn page_title(page: &str, url: &str) -> String {
    let doc = Html::parse_document(page);
    if let Some(meta) = doc.select(&sel("meta[property='og:title']")).next() {
        if let Some(content) = meta.value().attr("content") {
            let text = clean_text(content);
            if !text.is_empty() {
                return text;
            }
        }
    }
    if let Some(title) = doc.select(&sel("title")).next() {
        let text = clean_text(&title.text().collect::<Vec<_>>().join(" "));
        if !text.is_empty() {
            return text;
        }
    }
    slug_title(url)
}

fn page_image(page: &str, origin: &str) -> String {
    let doc = Html::parse_document(page);
    if let Some(src) = doc
        .select(&sel("img.dvd-thumbnail"))
        .next()
        .and_then(|img| img.value().attr("src"))
        .filter(|src| !src.trim().is_empty())
    {
        return absolute_url(origin, src);
    }
    doc.select(&sel("meta[property='og:image']"))
        .next()
        .and_then(|meta| meta.value().attr("content"))
        .map(|src| absolute_url(origin, src))
        .unwrap_or_default()
}

fn page_genres(page: &str) -> Vec<String> {
    let doc = Html::parse_document(page);
    let mut genres = Vec::new();
    if let Some(container) = doc.select(&sel(".facts .genres")).next() {
        for part in clean_text(&container.text().collect::<Vec<_>>().join(" ")).split(',') {
            let genre = part.trim().to_string();
            if !genre.is_empty() && !genres.contains(&genre) {
                genres.push(genre);
            }
        }
        if !genres.is_empty() {
            return genres;
        }
    }
    // Legacy fallback: second item of the facts list was genres on films.
    let Some(list) = doc.select(&sel("ul#s-list")).next() else {
        return genres;
    };
    let items: Vec<_> = list.select(&sel("li")).collect();
    let Some(second) = items.get(1) else {
        return genres;
    };
    for a in second.select(&sel("a")) {
        let text = clean_text(&a.text().collect::<Vec<_>>().join(" "));
        if !text.is_empty() && !genres.contains(&text) {
            genres.push(text);
        }
    }
    genres
}

fn list_people(doc: &Html, labels: &[&str]) -> Vec<String> {
    let mut out = Vec::new();
    let Ok(selector) = Selector::parse("ul#s-list li") else {
        return out;
    };
    for item in doc.select(&selector) {
        let text = clean_text(&item.text().collect::<Vec<_>>().join(" "));
        let lower = text.to_lowercase();
        if !labels.iter().any(|label| lower.contains(&label.to_lowercase())) {
            continue;
        }
        for anchor in item.select(&sel("a")) {
            let name = clean_text(&anchor.text().collect::<Vec<_>>().join(" "));
            if !name.is_empty() && !out.contains(&name) {
                out.push(name);
            }
        }
        if out.is_empty() {
            if let Some((_, value)) = text.split_once(':') {
                let name = clean_text(value);
                if !name.is_empty() {
                    out.push(name);
                }
            }
        }
    }
    out
}

fn page_metadata(page: &str, genres: &[String]) -> MediaMetadata {
    let doc = Html::parse_document(page);
    let mut synopsis = doc
        .select(&sel(".fdesc p"))
        .map(|p| clean_text(&p.text().collect::<Vec<_>>().join(" ")))
        .filter(|text| !text.is_empty())
        .collect::<Vec<_>>()
        .join("\n\n");
    if synopsis.is_empty() {
        synopsis = doc
            .select(&sel("#s-desc .desc-text"))
            .next()
            .map(|element| clean_text(&element.text().collect::<Vec<_>>().join(" ")))
            .unwrap_or_default();
    }
    if synopsis.is_empty() {
        synopsis = doc
            .select(&sel("meta[name='description']"))
            .next()
            .and_then(|meta| meta.value().attr("content"))
            .map(|text| clean_text(&html_escape::decode_html_entities(text)))
            .unwrap_or_default();
    }
    let year = doc
        .select(&sel(".facts .release, .release_date"))
        .next()
        .map(|element| {
            let text = clean_text(&element.text().collect::<Vec<_>>().join(" "));
            text.trim_end_matches([' ', '-', '–']).trim().to_string()
        })
        .unwrap_or_default();
    let runtime = doc
        .select(&sel(".facts .runtime"))
        .next()
        .map(|element| clean_text(&element.text().collect::<Vec<_>>().join(" ")))
        .unwrap_or_default();
    let cast = list_people(&doc, &["avec", "acteur"]);
    let directors = list_people(&doc, &["réalisateur", "realisateur", "créateur", "createur"]);
    let original_title = list_people(&doc, &["titre original"]).into_iter().next().unwrap_or_default();
    let status = doc
        .select(&sel(".short-meta.short-qual"))
        .next()
        .map(|element| clean_text(&element.text().collect::<Vec<_>>().join(" ")))
        .unwrap_or_default();
    let rating = Regex::new(r#""ratingValue"\s*:\s*"?(\d+(?:[.,]\d+)?)"?"#)
        .ok()
        .and_then(|regex| regex.captures(page).and_then(|cap| cap.get(1).map(|m| m.as_str().replace(',', "."))))
        .unwrap_or_default();
    let quality = doc
        .select(&sel("#film_quality"))
        .next()
        .map(|element| clean_text(&element.text().collect::<Vec<_>>().join(" ")))
        .unwrap_or_default();
    let trailer_url = doc
        .select(&sel("#trailerCustom"))
        .next()
        .and_then(|iframe| iframe.value().attr("src"))
        .map(str::trim)
        .filter(|src| !src.is_empty())
        .unwrap_or("")
        .to_string();
    MediaMetadata {
        synopsis,
        genres: genres.to_vec(),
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

// ── API payload parsing ──────────────────────────────────────────────

pub fn parse_film_players(value: &Value, origin: &str) -> Vec<Player> {
    let mut players = Vec::new();
    let mut seen: BTreeSet<String> = BTreeSet::new();
    let Some(by_name) = value.get("players").and_then(|v| v.as_object()) else {
        return players;
    };
    for (name, langs) in by_name {
        let Some(langs) = langs.as_object() else {
            continue;
        };
        for (lang, link) in langs {
            let Some(link) = link.as_str() else {
                continue;
            };
            let link = unwrap_protect_embed(link);
            let link = clean_text(&link);
            if !is_usable_player_link(&link) || !seen.insert(link.clone()) {
                continue;
            }
            players.push(Player {
                name: format!("{name} {lang}"),
                url: link,
                language: lang.to_string(),
                headers: Vec::new(),
                slot: None,
            });
        }
    }
    let _ = origin;
    players
}

pub fn parse_series_languages(value: &Value, origin: &str) -> BTreeMap<String, Vec<Episode>> {
    let mut out: BTreeMap<String, Vec<Episode>> = BTreeMap::new();
    let Some(langs) = value.as_object() else {
        return out;
    };
    for (lang, payload) in langs {
        if lang == "info" || !payload.is_object() {
            continue;
        }
        let eps = parse_language_episodes(payload, origin);
        if !eps.is_empty() {
            out.insert(lang.clone(), eps);
        }
    }
    out
}

fn parse_language_episodes(payload: &Value, _origin: &str) -> Vec<Episode> {
    let Some(episodes) = payload.as_object() else {
        return Vec::new();
    };
    let mut keys: Vec<&String> = episodes.keys().collect();
    keys.sort_by(|a, b| match (a.parse::<u32>(), b.parse::<u32>()) {
        (Ok(x), Ok(y)) => x.cmp(&y),
        (Ok(_), Err(_)) => std::cmp::Ordering::Less,
        (Err(_), Ok(_)) => std::cmp::Ordering::Greater,
        (Err(_), Err(_)) => a.cmp(b),
    });
    let mut out = Vec::new();
    for number in keys {
        let Some(players_raw) = episodes.get(number).and_then(|v| v.as_object()) else {
            continue;
        };
        let mut players = Vec::new();
        let mut seen: BTreeSet<String> = BTreeSet::new();
        for (name, link) in players_raw {
            let Some(link) = link.as_str() else {
                continue;
            };
            let link = unwrap_protect_embed(link);
            let link = clean_text(&link);
            if !is_usable_player_link(&link) || !seen.insert(link.clone()) {
                continue;
            }
            players.push(Player {
                name: name.clone(),
                url: link,
                language: String::new(),
                headers: Vec::new(),
                slot: None,
            });
        }
        if !players.is_empty() {
            out.push(Episode {
                title: format!("Episode {number}"),
                players,
            });
        }
    }
    out
}

// ── fsprotect unwrapping / dead hosts ────────────────────────────────

fn b64url_decode(value: &str) -> Option<Vec<u8>> {
    let cleaned = value.trim().replace('-', "+").replace('_', "/");
    let pad = (4 - cleaned.len() % 4) % 4;
    let padded = format!("{}{}", cleaned, "=".repeat(pad));
    base64::engine::general_purpose::STANDARD
        .decode(padded.as_bytes())
        .ok()
}

pub fn unwrap_protect_embed(url: &str) -> String {
    let Ok(parsed) = Url::parse(url) else {
        return url.to_string();
    };
    let host = parsed.host_str().unwrap_or("").to_lowercase();
    if !PROTECT_HOSTS
        .iter()
        .any(|h| host == *h || host.ends_with(&format!(".{h}")))
    {
        return url.to_string();
    }
    let Some(token) = parsed
        .query_pairs()
        .find(|(key, _)| key == "t")
        .map(|(_, value)| value.into_owned())
    else {
        return url.to_string();
    };
    let Some(outer) = b64url_decode(&token) else {
        return url.to_string();
    };
    let outer = String::from_utf8_lossy(&outer);
    let payload = outer.split('|').next().unwrap_or("").trim();
    let payload = payload.strip_prefix("url:").unwrap_or(payload);
    let Some(inner) = b64url_decode(payload) else {
        return url.to_string();
    };
    let inner = String::from_utf8_lossy(&inner).trim().to_string();
    if inner.starts_with("http://") || inner.starts_with("https://") {
        inner
    } else {
        url.to_string()
    }
}

fn is_usable_player_link(link: &str) -> bool {
    let low = link.trim().to_lowercase();
    if !(low.starts_with("http://") || low.starts_with("https://")) {
        return false;
    }
    let Ok(parsed) = Url::parse(&low) else {
        return false;
    };
    let host = parsed.host_str().unwrap_or("");
    if DEAD_PLAYER_HOSTS.iter().any(|dead| host.contains(dead)) {
        return false;
    }
    !DEAD_PLAYER_PATHS.iter().any(|path| low.contains(path))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn home_page_rails_link_to_usable_pages() {
        let body = r#"<div class="sect"><a class="st-capt" href="/s-tv/">Séries</a>
            <a class="short-poster img-box" href="/index.php?newsid=42" alt="Sorcières de Mayfair - Saison 3"><img src="https://i/p.jpg"></a></div>
            <div class="sect"><a class="short-poster" href="/index.php?newsid=7" alt="Toy Story 5"><img src="/x.jpg"></a></div>"#;
        let latest = parse_home(body, "https://french-stream.net");
        assert_eq!(
            latest.series[0].url,
            "https://french-stream.net/42-sorcieres-de-mayfair-saison-3.html"
        );
        assert_eq!(latest.series[0].image, "https://i/p.jpg");
        assert!(season_parts(&latest.series[0].url).is_some());
        assert_eq!(latest.popular[0].image, "https://french-stream.net/x.jpg");
    }

    #[test]
    fn mirrors_keep_the_page_path() {
        let mirrors = mirror_candidates("https://fs26.lol/1-from-saison-1.html?a=1");
        assert_eq!(mirrors.len(), KNOWN_ORIGINS.len());
        assert!(mirrors
            .iter()
            .any(|(url, _, _)| url == "https://french-stream.net/1-from-saison-1.html?a=1"));
        assert!(mirror_candidates("https://player.example/e/1").is_empty());
    }

    #[test]
    fn seasons_for_url_groups_every_season_of_a_series() {
        let urls = vec![
            "https://french-stream.net/15110779-from-saison-1.html".to_string(),
            "https://french-stream.net/15113990-from-saison-2.html".to_string(),
            "https://french-stream.net/15118486-from-saison-3-2022.html".to_string(),
            "https://french-stream.net/15113065-other-show-saison-1.html".to_string(),
        ];
        let seasons = seasons_for_url(
            "https://french-stream.net/15113990-from-saison-2.html",
            &urls,
        );
        assert_eq!(seasons.len(), 3);
        assert_eq!(
            seasons.iter().map(|season| season.n).collect::<Vec<_>>(),
            vec![1, 2, 3]
        );
    }

    #[test]
    fn series_card_seasons_are_parsed() {
        let seasons = r#"[{"n":1,"l":"/15110779-from-saison-1.html","p":"https://img/from1.jpg"},{"n":2,"l":"/15113990-from-saison-2.html","p":"https://img/from2.jpg"}]"#;
        let body = format!(
            r#"<div class="search-item search-series" data-seasons='{seasons}' onclick="showSeasons(this)"><div class="search-poster"><img alt="FROM" src="https://img/from1.jpg"></div><div class="search-info"><div class="search-title">FROM - série</div></div></div>"#
        );
        let (results, _) = parse_search(&body, "https://french-stream.net");
        assert_eq!(results.len(), 1);
        assert_eq!(results[0].title, "FROM - série");
        assert_eq!(results[0].seasons.len(), 2);
        assert_eq!(results[0].seasons[0].n, 1);
        assert!(results[0].seasons[1]
            .url
            .ends_with("/15113990-from-saison-2.html"));
    }

    #[test]
    fn regular_search_cards_parse() {
        let body = r#"<div class="search-item" onclick="location.href='/1511-x.html'"><div class="search-title">X</div><img src="x.jpg"/></div>"#;
        let (results, _) = parse_search(body, "https://french-stream.net");
        assert_eq!(results.len(), 1);
        assert_eq!(results[0].title, "X");
        assert_eq!(results[0].url, "https://french-stream.net/1511-x.html");
        assert_eq!(results[0].image, "https://french-stream.net/x.jpg");
    }

    fn wrap(inner: &str) -> String {
        let payload = base64::engine::general_purpose::STANDARD.encode(inner.as_bytes());
        let outer = format!("url:{payload}|c191cWxvYWQ|1797018088|signature");
        let token = base64::engine::general_purpose::STANDARD.encode(outer.as_bytes());
        format!("https://fsprotect.link/protect/embed.php?t={token}")
    }

    #[test]
    fn protect_wrappers_are_unwrapped() {
        let inner = "https://uqload.vc/embed-c084vxpce1k1.html";
        assert_eq!(unwrap_protect_embed(&wrap(inner)), inner);
        assert_eq!(
            unwrap_protect_embed("https://fsvid.lol/embed-x.html"),
            "https://fsvid.lol/embed-x.html"
        );
        assert_eq!(unwrap_protect_embed(""), "");
    }

    #[test]
    fn language_episodes_sort_numerically_and_drop_dead_hosts() {
        let value = serde_json::json!({
            "10": {"uqload": "https://uqload.vc/embed-10.html"},
            "2": {
                "premium": "https://fsvid.lol/embed-a.html",
                "uqload": "https://uqload.vc/embed-b.html",
                "uqload bis": "https://uqload.vc/embed-b.html",
                "netu": "https://1.multiup.us/e/dead"
            },
            "3": {"dead": "https://trakx.lol/x"}
        });
        let eps = parse_language_episodes(&value, "https://french-stream.net");
        assert_eq!(eps.len(), 2);
        assert_eq!(eps[0].title, "Episode 2");
        assert_eq!(
            eps[0]
                .players
                .iter()
                .map(|p| p.url.as_str())
                .collect::<Vec<_>>(),
            vec![
                "https://fsvid.lol/embed-a.html",
                "https://uqload.vc/embed-b.html"
            ]
        );
        assert_eq!(eps[1].title, "Episode 10");
    }

    #[test]
    fn film_api_players_are_labeled_and_unwrapped() {
        let value = serde_json::json!({
            "players": {
                "premium": {"default": "https://fsvid.lol/embed-a.html"},
                "uqload": {"default": wrap("https://uqload.vc/embed-b.html")},
                "dead": {"default": "https://trakx.lol/x"}
            }
        });
        let players = parse_film_players(&value, "https://french-stream.net");
        assert_eq!(
            players.iter().map(|p| p.name.as_str()).collect::<Vec<_>>(),
            vec!["premium default", "uqload default"]
        );
        assert_eq!(players[1].url, "https://uqload.vc/embed-b.html");
    }

    #[test]
    fn challenge_helpers() {
        assert!(is_challenge_page(
            "Protection anti-robot - Verification en cours"
        ));
        assert_eq!(
            fsschal_value("document.cookie=\"fsschal=k7x2m9q4v3b8; path=/\""),
            "k7x2m9q4v3b8"
        );
        assert_eq!(fsschal_value("nothing"), "1");
    }

    #[tokio::test]
    async fn search_retries_the_challenge() {
        let calls = std::sync::Arc::new(Mutex::new(0u32));
        struct Mock {
            calls: std::sync::Arc<Mutex<u32>>,
        }
        #[async_trait::async_trait]
        impl HttpClient for Mock {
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
                _url: &str,
                _headers: &[(&str, &str)],
                _body: &str,
            ) -> std::result::Result<HttpResponse, freeflix_http::HttpError> {
                let mut counter = self.calls.lock().unwrap();
                *counter += 1;
                let challenge = *counter == 1;
                Ok(HttpResponse {
                    status: 200,
                    final_url: "https://fs26.lol/engine/ajax/search.php".to_string(),
                    body: if challenge {
                        "Protection anti-robot Verification fsschal=abc123".to_string()
                    } else {
                        r#"<div class="search-item" onclick="location.href='/1-x.html'"><div class="search-title">X</div></div>"#.to_string()
                    },
                })
            }
        }
        let calls = calls.clone();
        let source = FrenchStream::new(
            Arc::new(Mock {
                calls: calls.clone(),
            }),
            "https://fs26.lol",
        );
        let page = source.search_page("x", 1).await.unwrap();
        assert_eq!(page.results.len(), 1);
        assert_eq!(*calls.lock().unwrap(), 2);
    }

    #[test]
    fn sitemap_search_groups_seasons_and_filters_by_title() {
        let urls: Vec<String> = [
            "https://fs26.lol/15110779-from-saison-1.html",
            "https://fs26.lol/15113990-from-saison-2.html",
            "https://fs26.lol/15000003-from-saison-3-vostfr.html",
            "https://fs26.lol/15000001-from-the-film-vf-2024.html",
            "https://fs26.lol/15000002-other-movie.html",
        ]
        .iter()
        .map(|url| url.to_string())
        .collect();
        let results = sitemap_search_from_urls("from", &urls);
        assert_eq!(results.len(), 2);
        assert_eq!(results[0].title, "from");
        assert_eq!(results[0].seasons.len(), 3);
        assert_eq!(
            results[0]
                .seasons
                .iter()
                .map(|season| (season.n, season.url.as_str()))
                .collect::<Vec<_>>(),
            vec![
                (1, "https://fs26.lol/15110779-from-saison-1.html"),
                (2, "https://fs26.lol/15113990-from-saison-2.html"),
                (3, "https://fs26.lol/15000003-from-saison-3-vostfr.html"),
            ]
        );
        assert_eq!(results[0].url, results[0].seasons[0].url);
        assert_eq!(results[1].title, "from the");
        assert!(results[1].seasons.is_empty());
        assert!(sitemap_search_from_urls("", &urls).is_empty());
        assert!(sitemap_search_from_urls("arrival", &urls).is_empty());
    }

    #[test]
    fn sitemap_helpers_parse_and_normalise() {
        assert_eq!(slug_norm("Amélie & l'Été"), "amelie l ete");
        assert_eq!(
            slug_of("https://fs26.lol/15110779-from-saison-1.html?x=1"),
            "from-saison-1"
        );
        assert_eq!(display_title("arrival-vf-2016"), "arrival");
        let body = r#"<sitemapindex><sitemap><loc>https://fs26.lol/sitemap-1.xml</loc></sitemap><sitemap><loc>https://fs26.lol/sitemap-2.xml</loc></sitemap></sitemapindex>"#;
        assert_eq!(
            sitemap_locs(body),
            vec![
                "https://fs26.lol/sitemap-1.xml",
                "https://fs26.lol/sitemap-2.xml"
            ]
        );
        assert!(is_sitemap_content_url("https://fs26.lol/1511-x.html"));
        assert!(is_sitemap_content_url(
            "https://fs26.lol/1511-x.html?page=2"
        ));
        assert!(!is_sitemap_content_url("https://fs26.lol/sitemap-1.xml"));
        assert!(!is_sitemap_content_url("https://fs26.lol/1511-dir/x.html"));
    }

    #[tokio::test]
    async fn search_falls_back_to_cached_sitemap_when_ajax_is_forbidden() {
        struct Mock {
            calls: std::sync::Arc<Mutex<u32>>,
        }
        #[async_trait::async_trait]
        impl HttpClient for Mock {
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
                let mut counter = self.calls.lock().unwrap();
                *counter += 1;
                let body = if url.ends_with("/sitemap.xml") {
                    r#"<sitemapindex><sitemap><loc>https://sitemap-fallback.invalid/sitemap-movies.xml</loc></sitemap></sitemapindex>"#
                } else if url.ends_with("/sitemap-movies.xml") {
                    r#"<urlset><url><loc>https://sitemap-fallback.invalid/1511-arrival-2016.html</loc></url><url><loc>https://sitemap-fallback.invalid/1512-arrival-saison-1.html</loc></url></urlset>"#
                } else {
                    r#"<div class="search-item"><div class="search-title">unused</div></div>"#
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
                Ok(HttpResponse {
                    status: 403,
                    final_url: "https://sitemap-fallback.invalid/engine/ajax/search.php"
                        .to_string(),
                    body: "Forbidden".to_string(),
                })
            }
        }
        let calls = std::sync::Arc::new(Mutex::new(0u32));
        let source = FrenchStream::new(
            Arc::new(Mock {
                calls: calls.clone(),
            }),
            "https://sitemap-fallback.invalid",
        );
        let page = source.search_page("arrival", 1).await.unwrap();
        assert!(!page.has_more);
        assert_eq!(page.results.len(), 2);
        let series = page
            .results
            .iter()
            .find(|result| !result.seasons.is_empty())
            .expect("series result");
        assert_eq!(series.title, "arrival");
        assert_eq!(series.seasons.len(), 1);
        assert_eq!(series.seasons[0].n, 1);
        assert_eq!(
            series.seasons[0].url,
            "https://sitemap-fallback.invalid/1512-arrival-saison-1.html"
        );

        // The second search reuses the process-wide sitemap cache (6 h TTL)
        // instead of downloading the sitemaps again.
        let cached_calls = *calls.lock().unwrap();
        let page = source.search_page("arrival", 1).await.unwrap();
        assert_eq!(page.results.len(), 2);
        assert_eq!(*calls.lock().unwrap(), cached_calls);
    }

    #[tokio::test]
    async fn sitemap_cache_is_shared_between_instances() {
        struct Mock {
            calls: std::sync::Arc<Mutex<u32>>,
        }
        #[async_trait::async_trait]
        impl HttpClient for Mock {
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
                *self.calls.lock().unwrap() += 1;
                let body: String = if url.ends_with("/sitemap.xml") {
                    r#"<sitemapindex><sitemap><loc>https://sitemap-shared-cache.invalid/sitemap-movies.xml</loc></sitemap></sitemapindex>"#.to_string()
                } else if url.ends_with("/sitemap-movies.xml") {
                    r#"<urlset><url><loc>https://sitemap-shared-cache.invalid/1500-inception-2010.html</loc></url></urlset>"#.to_string()
                } else {
                    String::new()
                };
                Ok(HttpResponse {
                    status: 200,
                    final_url: url.to_string(),
                    body,
                })
            }
            async fn post_json(
                &self,
                _url: &str,
                _headers: &[(&str, &str)],
                _body: &str,
            ) -> std::result::Result<HttpResponse, freeflix_http::HttpError> {
                Ok(HttpResponse {
                    status: 403,
                    final_url: "https://sitemap-shared-cache.invalid/engine/ajax/search.php"
                        .to_string(),
                    body: "Forbidden".to_string(),
                })
            }
        }
        let calls = std::sync::Arc::new(Mutex::new(0u32));
        let origin = "https://sitemap-shared-cache.invalid";

        // `search_all` creates a new FrenchStream for each query: the second
        // instance must reuse the first instance's sitemap download.
        let first = FrenchStream::new(
            Arc::new(Mock {
                calls: calls.clone(),
            }),
            origin,
        );
        let page = first.search_page("inception", 1).await.unwrap();
        assert_eq!(page.results.len(), 1);
        assert_eq!(page.results[0].title, "inception");
        assert_eq!(*calls.lock().unwrap(), 2);

        let second = FrenchStream::new(
            Arc::new(Mock {
                calls: calls.clone(),
            }),
            origin,
        );
        let page = second.search_page("inception", 1).await.unwrap();
        assert_eq!(page.results.len(), 1);
        assert_eq!(*calls.lock().unwrap(), 2);
    }

    #[tokio::test]
    #[ignore = "live network: fetches French-Stream sitemaps"]
    async fn live_sitemap_search_finds_catalogue_titles() {
        let http = Arc::new(freeflix_http::WreqHttpClient::new().expect("http client"));
        let source = FrenchStream::new(http, "https://fs26.lol");
        let results = source.sitemap_search("from").await;
        assert!(
            !results.is_empty(),
            "sitemap search returned no results (site blocked?)"
        );
        assert!(results
            .iter()
            .all(|result| result.url.starts_with("https://")));
        assert!(results
            .iter()
            .any(|result| slug_norm(&result.title).contains("from")));
    }

    #[tokio::test]
    #[ignore = "live network: AJAX search with sitemap fallback"]
    async fn live_search_page_returns_results() {
        let http = Arc::new(freeflix_http::WreqHttpClient::new().expect("http client"));
        let source = FrenchStream::new(http, "https://fs26.lol");
        let page = source
            .search_page("from", 1)
            .await
            .expect("search should find results via AJAX or sitemaps");
        assert!(
            !page.results.is_empty(),
            "AJAX search and sitemap fallback both returned no results"
        );
    }
}
