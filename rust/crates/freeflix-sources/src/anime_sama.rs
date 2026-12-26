//! Anime-Sama source.
//!
//! Port of the Python `scraping/anime_sama.py` behavior needed by the MVP:
//! search, series/seasons, season episodes (inline `var epsN` arrays) and the
//! signed player resolver with the iframe fallback. The current catalog mirror
//! is `https://animes-sama.fr`.

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::sync::Arc;

use freeflix_core::{
    clean_text, Episode, Error, MediaMetadata, Player, Result, SearchResult, Season, SeasonAccess,
    Series, Slot, SlotMode, ANIME_SAMA_SIGNED_SENTINEL,
};
use freeflix_http::{HttpClient, HttpResponse};
use regex::Regex;
use scraper::{ElementRef, Html, Selector};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use url::Url;

/// Language codes in display order (same as the Python TUI).
pub const LANG_CODES: &[&str] = &[
    "vostfr", "vf", "vj", "vcn", "vqc", "vkr", "va", "vf1", "vf2",
];

/// A metadata row from `var epsMeta = {"id": ["host", deadFlag]}`.
#[derive(Debug, Clone, Default)]
struct HostMeta {
    host: Option<String>,
    dead: bool,
}

/// One reader declared in `var epsN = [...]`.
enum Reader {
    /// Old layout: the array contains full URLs.
    Urls(Vec<String>),
    /// New layouts: one entry per episode (empty, `lien:<id>`, or a flag).
    Slots(Vec<Option<SlotEntry>>),
}

enum SlotEntry {
    Link(String),
    Flag,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PlanningEntry {
    pub title: String,
    /// Series catalogue page (not the season link): opens seasons in the app.
    pub url: String,
    #[serde(default)]
    pub image: String,
    #[serde(default)]
    pub languages: Vec<String>,
    #[serde(default)]
    pub day: String,
    #[serde(default)]
    pub date_label: String,
}

/// One release of the week. The same series comes back for each language and
/// for each day.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ScheduleCard {
    pub title: String,
    /// Series catalogue page.
    pub url: String,
    pub image: String,
    pub language: String,
    /// "Saison 1 · Épisode 9".
    pub episode: String,
    pub day: String,
    pub date_label: String,
    /// Unix time, 0 while the hour is unknown.
    pub release_ts: i64,
    pub released: bool,
    /// "Reporté", "Annulé" or empty.
    pub state: String,
    /// Season link, the key of the upload table.
    link: String,
    started_ts: i64,
}

pub struct AnimeSama {
    http: Arc<dyn HttpClient>,
    origin: String,
}

impl AnimeSama {
    pub fn new(http: Arc<dyn HttpClient>, origin: impl Into<String>) -> Self {
        Self {
            http,
            origin: origin.into().trim_end_matches('/').to_string(),
        }
    }

    pub fn origin(&self) -> &str {
        &self.origin
    }

    async fn get(&self, url: &str) -> Result<HttpResponse> {
        let headers = [("Referer", self.origin.as_str())];
        self.http
            .get_with_headers(url, &headers)
            .await
            .map_err(|e| Error::Http(e.to_string()))
    }

    fn check_status(resp: &HttpResponse, expected: u16) -> Result<()> {
        if resp.status != expected {
            return Err(Error::Status {
                status: resp.status,
                url: resp.final_url.clone(),
            });
        }
        Ok(())
    }

    /// Search the catalogue page.
    pub async fn search(&self, query: &str) -> Result<Vec<SearchResult>> {
        let encoded = url::form_urlencoded::Serializer::new(String::new())
            .append_pair("search", query)
            .finish();
        let url = format!("{}/catalogue/?{}", self.origin, encoded);
        let resp = self.get(&url).await?;
        Self::check_status(&resp, 200)?;
        Ok(parse_search(&resp.body, &self.origin))
    }

    /// Load the series page: title, poster, genres and season links.
    pub async fn series(&self, url: &str) -> Result<Series> {
        let resp = self.get(url).await?;
        Self::check_status(&resp, 200)?;
        Ok(parse_series(&resp.body, url, &self.origin))
    }

    /// Load a season and all available languages.
    ///
    /// animes-sama.fr inlines `var epsN` arrays in the season page and exposes
    /// language links (VF/VOSTFR). We read the requested language first, then
    /// the declared/switchable languages, and only probe `episodes.js` as a
    /// fallback for older mirrors.
    pub async fn season(&self, url: &str) -> Result<Season> {
        let (base, first_lang) = split_language_url(url);
        let first_lang = first_lang.to_string();

        let mut pages: BTreeMap<String, String> = BTreeMap::new();
        let first_url = format!("{base}/{first_lang}/");
        let mut languages: BTreeSet<String> = BTreeSet::new();
        languages.insert(first_lang.clone());

        // Most have these two: the second is asked for without waiting to be
        // sure, and only read when the page lists it.
        let likely = match first_lang.as_str() {
            "vostfr" => Some("vf"),
            "vf" => Some("vostfr"),
            _ => None,
        };
        let likely_url = likely.map(|lang| format!("{base}/{lang}/"));
        let (first, second) = futures::future::join(self.get(&first_url), async {
            match &likely_url {
                Some(url) => self.get(url).await.ok(),
                None => None,
            }
        })
        .await;
        if let Ok(resp) = first {
            if resp.status == 200 {
                for lang in discover_languages(&resp.body, &base) {
                    languages.insert(lang);
                }
                pages.insert(first_lang.clone(), resp.body);
            }
        }

        if let (Some(lang), Some(resp)) = (likely, second) {
            if resp.status == 200 && languages.contains(lang) {
                pages.insert(lang.to_string(), resp.body);
            }
        }

        let ordered = order_languages(languages);
        let missing = ordered.iter().filter(|lang| !pages.contains_key(*lang)).map(|lang| {
            let url = format!("{base}/{lang}/");
            async move { (lang.to_string(), self.get(&url).await) }
        });
        let answers = futures::future::join_all(missing.collect::<Vec<_>>()).await;
        for (lang, answer) in answers {
            if let Ok(resp) = answer {
                if resp.status == 200 {
                    pages.insert(lang, resp.body);
                }
            }
        }
        let mut episodes: BTreeMap<String, Vec<Episode>> = BTreeMap::new();
        let mut valid_languages: Vec<String> = Vec::new();

        for lang in &ordered {
            let Some(body) = pages.get(lang) else { continue };
            if !body.contains("var eps") {
                continue;
            }
            let parsed = parse_inline_season(body, &base, lang);
            if !parsed.is_empty() {
                episodes.insert(lang.clone(), parsed);
                valid_languages.push(lang.clone());
            }
        }

        // Older mirrors publish `<lang>/episodes.js` instead of inlining the
        // arrays. Only probe when nothing was found inline (the .fr mirror
        // answers 404 there, so this keeps the current site fast).
        if episodes.is_empty() {
            for lang in LANG_CODES {
                let script = format!("{base}/{lang}/episodes.js");
                if let Ok(resp) = self.get(&script).await {
                    if resp.status == 200 && resp.body.contains("var eps") {
                        let parsed = parse_episodes_from_js(
                            &resp.body,
                            &HashMap::new(),
                            &format!("{base}/{lang}"),
                            None,
                        );
                        if !parsed.is_empty() {
                            episodes.insert((*lang).to_string(), parsed);
                            valid_languages.push((*lang).to_string());
                        }
                    }
                }
            }
        }

        valid_languages.sort_by_key(|l| lang_index(l));
        let title = season_title_from_url(&base);

        Ok(Season {
            title,
            url: url.trim_end_matches('/').to_string(),
            image: String::new(),
            metadata: MediaMetadata::default(),
            languages: valid_languages,
            episodes,
        })
    }

    /// Every anime release of the week, with what is already out.
    pub async fn schedule(&self) -> Result<Vec<ScheduleCard>> {
        let page = format!("{}/planning", self.origin);
        let uploads = format!("{page}/sorties.php");
        let (page, uploads) = futures::future::join(self.get(&page), self.get(&uploads)).await;
        let page = page?;
        Self::check_status(&page, 200)?;
        let mut cards = parse_schedule(&page.body, &self.origin);
        // The page is a snapshot; this table says what was uploaded since.
        if let Some(uploads) = uploads.ok().filter(|answer| answer.status == 200) {
            apply_uploads(&mut cards, &uploads.body);
        }
        Ok(cards)
    }

    /// Current-week planning cards (anime series only), deduplicated by series
    /// page. Used by the app home "Animes" rail and later by the planning view.
    pub async fn planning(&self) -> Result<Vec<PlanningEntry>> {
        let resp = self.get(&format!("{}/planning", self.origin)).await?;
        Self::check_status(&resp, 200)?;
        Ok(parse_planning(&resp.body, &self.origin))
    }

    /// Resolve a player row. Direct URLs are returned as-is; signed Anime-Sama
    /// rows go through the signed API + iframe fallback.
    pub async fn resolve_player(&self, player: &Player) -> Result<freeflix_core::ResolvedStream> {
        let Some(slot) = player.slot.as_ref() else {
            return Ok(freeflix_core::ResolvedStream {
                url: player.url.clone(),
                headers: Vec::new(),
            });
        };
        match slot.mode {
            SlotMode::Sign => self.resolve_signed(slot).await,
            SlotMode::Lien => self.resolve_lien(slot).await,
        }
    }

    /// Resolve the 12/11/2026 row format: `/api/lien.php` returns the embed
    /// URL for a row id; a stale page token is refreshed once.
    async fn resolve_lien(&self, slot: &Slot) -> Result<freeflix_core::ResolvedStream> {
        let Some(lien_id) = slot.lien_id.as_deref() else {
            return Err(Error::Parse("lien slot has no row id".to_string()));
        };
        let page_url = format!("{}/", slot.season_url.trim_end_matches('/'));
        let mut token = slot.jeton.clone().unwrap_or_default();

        let call = |token: String| {
            let page_url = page_url.clone();
            let origin = self.origin.clone();
            let lien_id = lien_id.to_string();
            async move {
                let query = url::form_urlencoded::Serializer::new(String::new())
                    .append_pair("j", &token)
                    .append_pair("l", &lien_id)
                    .finish();
                let url = format!("{origin}/api/lien.php?{query}");
                let headers = [
                    ("Referer", page_url.as_str()),
                    ("Origin", origin.as_str()),
                    ("X-Requested-With", "XMLHttpRequest"),
                    ("Accept", "application/json"),
                    ("Sec-Fetch-Site", "same-origin"),
                    ("Sec-Fetch-Mode", "cors"),
                    ("Sec-Fetch-Dest", "empty"),
                ];
                let response = self
                    .http
                    .get_with_headers(&url, &headers)
                    .await
                    .map_err(|e| Error::Http(e.to_string()))?;
                Self::check_status(&response, 200)?;
                let json: Value = serde_json::from_str(&response.body)
                    .map_err(|e| Error::Parse(format!("lien response is not JSON: {e}")))?;
                Ok::<(Option<String>, Option<String>), Error>((
                    json.get("u").and_then(|v| v.as_str()).map(str::to_string),
                    json.get("erreur").and_then(|v| v.as_str()).map(str::to_string),
                ))
            }
        };

        if !token.is_empty() {
            let (found, error) = call(token.clone()).await?;
            if let Some(url) = found {
                return Ok(freeflix_core::ResolvedStream {
                    url: absolute_or_origin(&self.origin, &url),
                    headers: vec![("Referer".to_string(), page_url)],
                });
            }
            if error.as_deref() != Some("expire") {
                return Err(Error::Unsupported(
                    "Anime-Sama lien introuvable ou expiré".to_string(),
                ));
            }
        }

        let page = self.get(&page_url).await?;
        Self::check_status(&page, 200)?;
        token = Regex::new(r#"epsJeton\s*=\s*"([^"]+)""#)
            .unwrap()
            .captures(&page.body)
            .and_then(|cap| cap.get(1))
            .map(|m| m.as_str().to_string())
            .ok_or_else(|| Error::Parse("Anime-Sama epsJeton missing".to_string()))?;
        let (found, _) = call(token).await?;
        let url = found.ok_or_else(|| Error::Unsupported("Anime-Sama lien unresolved".to_string()))?;
        Ok(freeflix_core::ResolvedStream {
            url: absolute_or_origin(&self.origin, &url),
            headers: vec![("Referer".to_string(), page_url)],
        })
    }

    async fn resolve_signed(&self, slot: &Slot) -> Result<freeflix_core::ResolvedStream> {
        if slot.season_url.is_empty() {
            return Err(Error::Other("signed slot has no season URL".to_string()));
        }
        let season_url = slot.season_url.trim_end_matches('/');
        let referer = [("Referer", season_url)];

        // The CSRF token is bound to the session cookie jar; the same HTTP
        // client (and thus the same cookies) must be used for every step.
        let page = self
            .http
            .get_with_headers(season_url, &referer)
            .await
            .map_err(|e| Error::Http(e.to_string()))?;
        Self::check_status(&page, 200)?;
        let csrf = Regex::new(r#"csrf:\s*"([a-f0-9]{32,})""#)
            .unwrap()
            .captures(&page.body)
            .and_then(|c| c.get(1))
            .map(|m| m.as_str().to_string())
            .ok_or_else(|| Error::Parse("Anime-Sama CSRF token missing".to_string()))?;

        let rel =
            if let Some(rest) = season_url.strip_prefix(&format!("{}/catalogue/", self.origin)) {
                rest.to_string()
            } else {
                let path = Url::parse(season_url)
                    .map_err(|e| Error::Parse(e.to_string()))?
                    .path()
                    .to_string();
                path.strip_prefix("/catalogue/")
                    .ok_or_else(|| Error::Parse("season URL is not under /catalogue/".to_string()))?
                    .trim_end_matches('/')
                    .to_string()
            };
        let sign_url = format!("{}/api/player/sign/{rel}", self.origin);
        let sign_headers = [
            ("X-CSRF-Token", csrf.as_str()),
            ("X-Requested-With", "XMLHttpRequest"),
            ("Referer", season_url),
            ("Origin", self.origin.as_str()),
        ];
        let sign_body = format!(r#"{{"ep":{},"lecteur":{}}}"#, slot.ep, slot.lecteur);
        let sign = self
            .http
            .post_json(&sign_url, &sign_headers, &sign_body)
            .await
            .map_err(|e| Error::Http(e.to_string()))?;
        Self::check_status(&sign, 200)?;
        let sign_json: Value = serde_json::from_str(&sign.body)
            .map_err(|e| Error::Parse(format!("sign response is not JSON: {e}")))?;
        let player_path = sign_json
            .get("url")
            .and_then(|v| v.as_str())
            .ok_or_else(|| Error::Parse("sign response has no player URL".to_string()))?;

        let player_url = if player_path.starts_with("http") {
            player_path.to_string()
        } else {
            format!("{}{}", self.origin, player_path)
        };
        let player = self
            .http
            .get_with_headers(&player_url, &[("Referer", season_url)])
            .await
            .map_err(|e| Error::Http(e.to_string()))?;
        Self::check_status(&player, 200)?;

        let token = Regex::new(r#"data-resolve-token="([^"]+)""#)
            .unwrap()
            .captures(&player.body)
            .and_then(|c| c.get(1))
            .map(|m| m.as_str().to_string());
        let fallback = Regex::new(r#"data-fallback-url="([^"]+)""#)
            .unwrap()
            .captures(&player.body)
            .and_then(|c| c.get(1))
            .map(|m| m.as_str().to_string());

        if let Some(token) = token {
            let resolve_headers = [
                ("X-Requested-With", "XMLHttpRequest"),
                ("Origin", self.origin.as_str()),
                ("Referer", season_url),
            ];
            let body = serde_json::json!({ "token": token }).to_string();
            if let Ok(resolve) = self
                .http
                .post_json(
                    &format!("{}/api/player/resolve", self.origin),
                    &resolve_headers,
                    &body,
                )
                .await
            {
                if let Ok(json) = serde_json::from_str::<Value>(&resolve.body) {
                    if let Some(play) = json.get("play_url").and_then(|v| v.as_str()) {
                        if !play.is_empty() {
                            return Ok(freeflix_core::ResolvedStream {
                                url: absolute_or_origin(&self.origin, play),
                                headers: vec![("Referer".to_string(), season_url.to_string())],
                            });
                        }
                    }
                }
            }
        }

        if let Some(fallback) = fallback {
            let fallback_url = absolute_or_origin(&self.origin, &fallback);
            let resp = self
                .http
                .get_with_headers(&fallback_url, &[("Referer", season_url)])
                .await
                .map_err(|e| Error::Http(e.to_string()))?;
            Self::check_status(&resp, 200)?;
            if let Some(media) = extract_media_url(&resp.body) {
                return Ok(freeflix_core::ResolvedStream {
                    url: media,
                    headers: vec![("Referer".to_string(), season_url.to_string())],
                });
            }
        }

        Err(Error::Unsupported(format!(
            "no media URL resolved for anime-sama ep {} lecteur {}",
            slot.ep, slot.lecteur
        )))
    }
}

// ── URL helpers ───────────────────────────────────────────────────────

fn absolute_or_origin(origin: &str, value: &str) -> String {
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

fn absolute_url(base: &str, value: &str) -> String {
    if value.starts_with("http://") || value.starts_with("https://") {
        value.to_string()
    } else if value.starts_with("//") {
        format!("https:{value}")
    } else if let Ok(base_url) = Url::parse(base) {
        base_url
            .join(value)
            .map(|u| u.to_string())
            .unwrap_or_else(|_| value.to_string())
    } else {
        value.to_string()
    }
}

fn split_language_url(url: &str) -> (String, &'static str) {
    let re = Regex::new(r"/(vostfr|vf|vj|vcn|vqc|vkr|va|vf1|vf2)/?$").unwrap();
    if let Some(cap) = re.captures(url) {
        let lang = cap.get(1).unwrap().as_str();
        let start = cap.get(0).unwrap().start();
        let known = LANG_CODES
            .iter()
            .find(|c| **c == lang)
            .copied()
            .unwrap_or("vostfr");
        (url[..start].trim_end_matches('/').to_string(), known)
    } else {
        (url.trim_end_matches('/').to_string(), "vostfr")
    }
}

fn lang_index(lang: &str) -> usize {
    LANG_CODES
        .iter()
        .position(|c| *c == lang)
        .unwrap_or(LANG_CODES.len())
}

fn order_languages(languages: BTreeSet<String>) -> Vec<String> {
    let mut out: Vec<String> = languages.into_iter().collect();
    out.sort_by_key(|l| lang_index(l));
    out
}

// ── Search parsing ────────────────────────────────────────────────────

fn sel(css: &str) -> Selector {
    Selector::parse(css).expect("static CSS selector")
}

fn first_text(node: ElementRef<'_>, selectors: &[&str]) -> String {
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

pub fn parse_search(html: &str, origin: &str) -> Vec<SearchResult> {
    let doc = Html::parse_document(html);
    let Some(container) = doc.select(&sel("#list_catalog")).next() else {
        return Vec::new();
    };

    let mut results = Vec::new();
    for card in container.select(&sel("#list_catalog > div")) {
        let scan_badge = card.select(&sel(".as-badge-scan")).next().is_some();
        let anime_badge = card.select(&sel(".as-badge-anime")).next().is_some();
        if scan_badge && !anime_badge {
            continue;
        }
        if card
            .select(&sel("p.info-value"))
            .any(|p| clean_text(&p.text().collect::<Vec<_>>().join(" ")) == "Scans")
        {
            continue;
        }

        let link = card
            .select(&sel("a.as-carte-lien"))
            .next()
            .or_else(|| card.select(&sel("a")).next());
        let Some(link) = link else {
            continue;
        };
        let href = link.value().attr("href").unwrap_or("").trim();
        if href.is_empty() {
            continue;
        }
        let title = first_text(card, &["h3.as-carte-titre", "div.card-title", "h2"]);
        if title.is_empty() {
            continue;
        }

        let image = card
            .select(&sel("img.card-image"))
            .next()
            .or_else(|| card.select(&sel("img")).next())
            .and_then(|img| img.value().attr("src"))
            .map(|src| absolute_url(origin, src))
            .unwrap_or_default();

        let genres = card
            .select(&sel("p.info-value"))
            .next()
            .map(|p| {
                clean_text(&p.text().collect::<Vec<_>>().join(" "))
                    .split(',')
                    .map(|g| g.trim().to_string())
                    .filter(|g| !g.is_empty())
                    .collect::<Vec<_>>()
            })
            .unwrap_or_default();

        results.push(SearchResult {
            title,
            url: absolute_url(origin, href),
            image,
            genres,
            seasons: Vec::new(),
        });
    }
    results
}

// ── Series / seasons parsing ──────────────────────────────────────────

pub fn parse_series(html: &str, url: &str, origin: &str) -> Series {
    let doc = Html::parse_document(html);
    let base = url.trim_end_matches('/');
    let title = {
        let t = first_text(doc.root_element(), &["h4#titreOeuvre", "h1"]);
        if t.is_empty() {
            base.rsplit('/')
                .next()
                .unwrap_or("")
                .replace('-', " ")
                .split_whitespace()
                .map(|w| {
                    let mut c = w.chars();
                    match c.next() {
                        Some(first) => first.to_uppercase().collect::<String>() + c.as_str(),
                        None => String::new(),
                    }
                })
                .collect::<Vec<_>>()
                .join(" ")
        } else {
            t
        }
    };

    let mut image = doc
        .select(&sel("meta[property='og:image']"))
        .next()
        .and_then(|m| m.value().attr("content"))
        .map(str::to_string)
        .unwrap_or_default();
    if image.is_empty() {
        if let Some(img) = doc.select(&sel("img#coverOeuvre")).next() {
            for attr in ["content", "src", "data-src", "data-lazy-src"] {
                if let Some(value) = img.value().attr(attr) {
                    image = value.trim().to_string();
                    if !image.is_empty() {
                        break;
                    }
                }
            }
        }
    }
    if !image.is_empty() {
        image = absolute_url(origin, &image);
    }

    let mut genres = Vec::new();
    for a in doc.select(&sel("a.text-sm.text-gray-300")) {
        for part in clean_text(&a.text().collect::<Vec<_>>().join(" ")).split(',') {
            let g = part.trim().to_string();
            if !g.is_empty() && !genres.contains(&g) {
                genres.push(g);
            }
        }
    }

    let synopsis = {
        let mut from_meta = doc
            .select(&sel("meta[name='description']"))
            .next()
            .and_then(|meta| meta.value().attr("content"))
            .map(|text| clean_text(&html_escape::decode_html_entities(text)))
            .unwrap_or_default();
        if from_meta.is_empty() {
            from_meta = doc
                .select(&sel("p.text-sm.text-gray-300.leading-relaxed"))
                .map(|p| clean_text(&html_escape::decode_html_entities(&p.text().collect::<Vec<_>>().join(" "))))
                .filter(|text| !text.is_empty())
                .max_by_key(|text| text.len())
                .unwrap_or_default();
        }
        from_meta
    };
    let original_title = {
        let value = first_text(doc.root_element(), &["h2#titreAlter", "#titreAlter"]);
        if value.is_empty() { title.clone() } else { value }
    };
    let metadata = MediaMetadata {
        synopsis,
        genres: genres.clone(),
        original_title,
        ..MediaMetadata::default()
    };

    let mut seasons: Vec<SeasonAccess> = Vec::new();
    let mut seen_urls: BTreeSet<String> = BTreeSet::new();

    // Legacy mirrors declare seasons in panneauAnime("<name>", "<path>").
    // Strip JS comments first: templates ship seasons 2..10 commented out.
    let mut script = Regex::new(r"(?s)/\*.*?\*/")
        .unwrap()
        .replace_all(html, "")
        .to_string();
    script = Regex::new(r"(?m)^\s*//[^\n]*")
        .unwrap()
        .replace_all(&script, "")
        .to_string();
    for cap in Regex::new(r#"panneauAnime\("([^"]*)",\s*"([^"]*)"\)"#)
        .unwrap()
        .captures_iter(&script)
    {
        let name = cap.get(1).map(|m| m.as_str().trim()).unwrap_or("");
        let path = cap.get(2).map(|m| m.as_str().trim()).unwrap_or("");
        if name.is_empty()
            || path.is_empty()
            || name.eq_ignore_ascii_case("nom")
            || path.eq_ignore_ascii_case("url")
        {
            continue;
        }
        let season_url = format!("{base}/{}", path.trim_start_matches('/'));
        if seen_urls.insert(season_url.clone()) {
            seasons.push(SeasonAccess {
                title: name.to_string(),
                url: season_url,
            });
        }
    }

    // Current layout: plain links, labels in the card text.
    if let Ok(base_url) = Url::parse(&format!("{base}/")) {
        let mut seen_segments: BTreeSet<String> = BTreeSet::new();
        for existing in &seasons {
            if let Ok(u) = Url::parse(&existing.url) {
                if let Some(seg) = u
                    .path()
                    .strip_prefix(base_url.path())
                    .and_then(|rest| rest.split('/').next())
                {
                    if !seg.is_empty() {
                        seen_segments.insert(seg.to_lowercase());
                    }
                }
            }
        }

        for a in doc.select(&sel("a[href]")) {
            let href = a.value().attr("href").unwrap_or("").trim();
            if href.is_empty()
                || href.starts_with('#')
                || href.starts_with("javascript:")
                || href.starts_with("mailto:")
            {
                continue;
            }
            let Ok(abs) = base_url.join(href) else {
                continue;
            };
            let path = abs.path();
            let Some(rest) = path.strip_prefix(base_url.path()) else {
                continue;
            };
            let rest = rest.trim_matches('/');
            let Some(segment) = rest.split('/').next() else {
                continue;
            };
            let seg = segment.to_lowercase();
            if seg.is_empty()
                || matches!(
                    seg.as_str(),
                    "scan"
                        | "scans"
                        | "episode"
                        | "episodes"
                        | "personnage"
                        | "personnages"
                        | "staff"
                        | "commentaire"
                        | "commentaires"
                        | "avis"
                )
                || !(seg.starts_with("saison")
                    || matches!(
                        seg.as_str(),
                        "film" | "films" | "oav" | "ova" | "oad" | "special" | "specials" | "hs"
                    ))
            {
                continue;
            }
            if !seen_segments.insert(seg.clone()) {
                continue;
            }
            let label = clean_text(&a.text().collect::<Vec<_>>().join(" "));
            seasons.push(SeasonAccess {
                title: season_title_from_link(&seg, &label),
                url: abs.to_string(),
            });
        }
    }

    Series {
        title,
        url: url.to_string(),
        image,
        genres,
        seasons,
        metadata,
    }
}

fn season_title_from_link(segment: &str, label: &str) -> String {
    let label = clean_text(label);
    if let Some(cap) = Regex::new(r"^saison\s*(\d+)$").unwrap().captures(segment) {
        let n = cap.get(1).unwrap().as_str();
        if label.is_empty()
            || Regex::new(&format!(r"(?i)^(?:saison|season)\s*{n}$"))
                .unwrap()
                .is_match(&label)
        {
            return format!("Saison {n}");
        }
        return format!("Saison {n} — {label}");
    }
    let base_title = if segment.starts_with("film") {
        "Film".to_string()
    } else if segment.starts_with("oav") || segment.starts_with("ova") || segment.starts_with("oad")
    {
        "OAV".to_string()
    } else if segment == "special" || segment == "specials" {
        "Spécial".to_string()
    } else if label.is_empty() {
        title_case_segment(segment)
    } else {
        label.clone()
    };
    if label.is_empty() {
        return base_title;
    }
    let low = label.to_lowercase();
    if low == base_title.to_lowercase() || low == segment {
        return base_title;
    }
    if low.starts_with(&format!("{} ", base_title.to_lowercase())) {
        return label;
    }
    format!("{base_title} — {label}")
}

fn title_case_segment(segment: &str) -> String {
    let titled = segment
        .replace('-', " ")
        .split_whitespace()
        .map(|w| {
            let mut c = w.chars();
            match c.next() {
                Some(first) => {
                    first.to_uppercase().collect::<String>() + &c.as_str().to_lowercase()
                }
                None => String::new(),
            }
        })
        .collect::<Vec<_>>()
        .join(" ");
    let mut out = String::new();
    let mut prev_alpha = false;
    for ch in titled.chars() {
        if ch.is_ascii_digit() && prev_alpha {
            out.push(' ');
        }
        out.push(ch);
        prev_alpha = ch.is_alphabetic();
    }
    out
}

fn season_title_from_url(base: &str) -> String {
    let path = Url::parse(base)
        .map(|u| u.path().to_string())
        .unwrap_or_else(|_| base.to_string());
    let segment = path.trim_end_matches('/').rsplit('/').next().unwrap_or("");
    if segment.is_empty() {
        "Unknown".to_string()
    } else {
        title_case_segment(segment)
    }
}

// ── Episode JS parsing ────────────────────────────────────────────────

fn quoted_strings(input: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut chars = input.chars().peekable();
    while let Some(c) = chars.next() {
        if c != '\'' && c != '"' {
            continue;
        }
        let quote = c;
        let mut value = String::new();
        while let Some(ch) = chars.next() {
            if ch == '\\' {
                if let Some(next) = chars.next() {
                    value.push(next);
                }
            } else if ch == quote {
                break;
            } else {
                value.push(ch);
            }
        }
        out.push(value);
    }
    out
}

fn discover_languages(html: &str, base: &str) -> BTreeSet<String> {
    let mut languages = BTreeSet::new();
    if let Some(cap) = Regex::new(r"languesDispo\s*=\s*\[([^\]]*)\]")
        .unwrap()
        .captures(html)
    {
        for lang in quoted_strings(cap.get(1).unwrap().as_str()) {
            let lang = lang.trim().to_lowercase();
            if !lang.is_empty() {
                languages.insert(lang);
            }
        }
    }

    // Season pages expose language switches as plain links:
    // <a href="/catalogue/naruto/saison1/vf" id="switchVF">. The series page
    // only links the primary language, so this is what unlocks VF.
    let doc = Html::parse_document(html);
    if let Ok(base_url) = Url::parse(&format!("{}/", base.trim_end_matches('/'))) {
        let base_path = base_url.path().to_string();
        for a in doc.select(&sel("a[href]")) {
            let href = a.value().attr("href").unwrap_or("").trim();
            if href.is_empty() {
                continue;
            }
            let Ok(abs) = base_url.join(href) else {
                continue;
            };
            let Some(rest) = abs.path().strip_prefix(&base_path) else {
                continue;
            };
            let rest = rest.trim_matches('/');
            if rest.is_empty() || rest.contains('/') {
                continue;
            }
            let lang = rest.to_lowercase();
            if LANG_CODES.contains(&lang.as_str()) {
                languages.insert(lang);
            }
        }
    }
    languages
}

fn parse_inline_season(html: &str, base: &str, lang: &str) -> Vec<Episode> {
    if !html.contains("var eps") {
        return Vec::new();
    }
    let mut host_map: HashMap<String, HostMeta> = HashMap::new();
    if let Some(cap) = Regex::new(r"(?s)var\s+epsMeta\s*=\s*(\{.*?\})\s*;")
        .unwrap()
        .captures(html)
    {
        if let Ok(Value::Object(obj)) = serde_json::from_str::<Value>(cap.get(1).unwrap().as_str())
        {
            for (id, value) in obj {
                let mut meta = HostMeta::default();
                if let Some(arr) = value.as_array() {
                    meta.host = arr.first().and_then(|v| v.as_str()).map(str::to_string);
                    meta.dead = arr
                        .get(1)
                        .and_then(|v| v.as_u64())
                        .map(|n| n == 1 || n == 2)
                        .unwrap_or(false);
                }
                host_map.insert(id, meta);
            }
        }
    }
    let jeton = Regex::new(r#"epsJeton\s*=\s*"([^"]+)""#)
        .unwrap()
        .captures(html)
        .and_then(|c| c.get(1))
        .map(|m| m.as_str());
    parse_episodes_from_js(html, &host_map, &format!("{base}/{lang}"), jeton)
}

fn parse_episodes_from_js(
    js: &str,
    host_map: &HashMap<String, HostMeta>,
    season_url: &str,
    jeton: Option<&str>,
) -> Vec<Episode> {
    let mut readers: BTreeMap<u32, Reader> = BTreeMap::new();
    for cap in Regex::new(r"(?s)var\s+eps(\d+)\s*=\s*\[(.*?)\];")
        .unwrap()
        .captures_iter(js)
    {
        let reader: u32 = cap.get(1).unwrap().as_str().parse().unwrap_or(0);
        let content = cap.get(2).unwrap().as_str();
        let values = quoted_strings(content);
        let is_urls = values
            .iter()
            .any(|v| v.starts_with("http://") || v.starts_with("https://"));
        if is_urls {
            let urls = values
                .into_iter()
                .filter(|v| v.starts_with("http://") || v.starts_with("https://"))
                .collect();
            readers.insert(reader, Reader::Urls(urls));
        } else {
            let slots = values
                .into_iter()
                .map(|entry| {
                    let entry = entry.trim();
                    if entry.is_empty() {
                        None
                    } else if let Some(id) = entry.strip_prefix("lien:") {
                        Some(SlotEntry::Link(id.trim().to_string()))
                    } else {
                        Some(SlotEntry::Flag)
                    }
                })
                .collect();
            readers.insert(reader, Reader::Slots(slots));
        }
    }
    if readers.is_empty() {
        return Vec::new();
    }
    let max_episodes = readers
        .values()
        .map(|reader| match reader {
            Reader::Urls(urls) => urls.len(),
            Reader::Slots(slots) => slots.len(),
        })
        .max()
        .unwrap_or(0);

    let mut episodes = Vec::new();
    for i in 0..max_episodes {
        let mut players = Vec::new();
        for (lecteur, reader) in &readers {
            match reader {
                Reader::Urls(urls) => {
                    if let Some(url) = urls.get(i) {
                        players.push(Player {
                            name: format!("Lecteur {lecteur}"),
                            url: url.clone(),
                            language: String::new(),
                            headers: Vec::new(),
                            slot: None,
                        });
                    }
                }
                Reader::Slots(slots) => {
                    let Some(Some(entry)) = slots.get(i) else {
                        continue;
                    };
                    let mut slot = Slot {
                        ep: (i + 1) as u32,
                        lecteur: *lecteur,
                        mode: SlotMode::Sign,
                        lien_id: None,
                        jeton: jeton.map(str::to_string),
                        season_url: season_url.to_string(),
                        host: None,
                        dead: false,
                    };
                    if let SlotEntry::Link(id) = entry {
                        slot.mode = SlotMode::Lien;
                        slot.lien_id = Some(id.clone());
                        if let Some(meta) = host_map.get(id) {
                            slot.host = meta.host.clone();
                            slot.dead = meta.dead;
                        }
                    }
                    players.push(Player {
                        name: format!("Lecteur {lecteur}"),
                        url: ANIME_SAMA_SIGNED_SENTINEL.to_string(),
                        language: String::new(),
                        headers: Vec::new(),
                        slot: Some(slot),
                    });
                }
            }
        }
        if !players.is_empty() {
            episodes.push(Episode {
                title: format!("Épisode {}", i + 1),
                players,
            });
        }
    }
    episodes
}

// ── Fallback media extraction ─────────────────────────────────────────

fn extract_media_url(html: &str) -> Option<String> {
    let patterns = [
        r#"file\s*:\s*['"]((?:https?:)?//[^'"]+\.m3u8[^'"]*)['"]"#,
        r#"sources\s*:\s*\[[^\]]*?file\s*:\s*['"]([^'"]+)['"]"#,
        r#"((?:https?:)?//[^'"\s<>]+\.(?:m3u8|mp4)[^'"\s<>]*)"#,
    ];
    for pat in patterns {
        if let Some(cap) = Regex::new(pat).unwrap().captures(html) {
            let mut url = cap.get(1).unwrap().as_str().to_string();
            if url.starts_with("//") {
                url = format!("https:{url}");
            }
            return Some(url);
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;
    use freeflix_core::ANIME_SAMA_SIGNED_SENTINEL;
    use freeflix_http::HttpError;
    use std::collections::VecDeque;
    use std::sync::Mutex;

    struct MockHttp {
        responses: Mutex<HashMap<String, VecDeque<HttpResponse>>>,
    }

    impl MockHttp {
        fn new(entries: Vec<(&str, &str)>) -> Self {
            let mut responses = HashMap::new();
            for (url, body) in entries {
                responses.insert(
                    url.to_string(),
                    VecDeque::from(vec![HttpResponse {
                        status: 200,
                        final_url: url.to_string(),
                        body: body.to_string(),
                    }]),
                );
            }
            Self {
                responses: Mutex::new(responses),
            }
        }

        fn respond(&self, url: &str) -> std::result::Result<HttpResponse, HttpError> {
            let mut map = self.responses.lock().unwrap();
            map.get_mut(url)
                .and_then(|q| q.pop_front())
                .ok_or_else(|| HttpError::Request(format!("unexpected URL: {url}")))
        }
    }

    #[async_trait::async_trait]
    impl HttpClient for MockHttp {
        async fn get(&self, url: &str) -> std::result::Result<HttpResponse, HttpError> {
            self.respond(url)
        }

        async fn get_with_headers(
            &self,
            url: &str,
            _headers: &[(&str, &str)],
        ) -> std::result::Result<HttpResponse, HttpError> {
            self.respond(url)
        }

        async fn post_json(
            &self,
            url: &str,
            _headers: &[(&str, &str)],
            _body: &str,
        ) -> std::result::Result<HttpResponse, HttpError> {
            self.respond(url)
        }
    }

    fn signed_slot(season_url: &str) -> Slot {
        Slot {
            ep: 1,
            lecteur: 3,
            mode: SlotMode::Sign,
            season_url: season_url.to_string(),
            ..Default::default()
        }
    }

    #[test]
    fn availability_flags_become_players() {
        let js = "var eps1 = [\"1\",\"1\",\"\",\"\"];\nvar eps2 = [\"1\",\"\",\"1\",\"\"];";
        let episodes = parse_episodes_from_js(js, &HashMap::new(), "", None);
        assert_eq!(episodes.len(), 3);
        assert_eq!(
            episodes[0]
                .players
                .iter()
                .map(|p| p.name.as_str())
                .collect::<Vec<_>>(),
            vec!["Lecteur 1", "Lecteur 2"]
        );
        assert_eq!(episodes[0].players[0].url, ANIME_SAMA_SIGNED_SENTINEL);
    }

    #[test]
    fn sparse_slots_keep_their_reader_number() {
        let js = "var eps1 = [\"1\",\"1\"];\nvar eps3 = [\"\",\"1\"];";
        let episodes = parse_episodes_from_js(js, &HashMap::new(), "https://x/season", None);
        let slots = episodes[1]
            .players
            .iter()
            .map(|p| p.slot.as_ref().unwrap())
            .collect::<Vec<_>>();
        assert_eq!(slots.len(), 2);
        assert_eq!((slots[0].ep, slots[0].lecteur), (2, 1));
        assert_eq!((slots[1].ep, slots[1].lecteur), (2, 3));
        assert_eq!(slots[0].season_url, "https://x/season");
    }

    #[test]
    fn url_arrays_still_parse() {
        let js = "var eps1 = ['https://video.sibnet.ru/shell.php?videoid=1'];\n\
                  var eps2 = ['https://ansembed.net/embed-x.html'];";
        let episodes = parse_episodes_from_js(js, &HashMap::new(), "", None);
        assert_eq!(episodes.len(), 1);
        assert_eq!(
            episodes[0].players[0].url,
            "https://video.sibnet.ru/shell.php?videoid=1"
        );
        assert_eq!(
            episodes[0].players[1].url,
            "https://ansembed.net/embed-x.html"
        );
        assert!(episodes[0].players[0].slot.is_none());
    }

    const PAGE: &str = "var eps1 = [\"lien:111\",\"lien:112\"];\
        var eps2 = [\"lien:113\",\"\"];\
        var epsMeta = {\"111\":[\"ansembed.net\"],\"112\":[\"uqload.vc\"],\"113\":[\"sendvid.com\",1]};\
        var languesDispo = [\"vostfr\"];\
        var epsJeton = \"tok-123\";";

    #[test]
    fn lien_rows_and_hosts_parse() {
        let episodes =
            parse_inline_season(PAGE, "https://anime-sama.to/catalogue/x/saison1", "vostfr");
        assert_eq!(episodes.len(), 2);
        let first = &episodes[0].players;
        assert_eq!(first.len(), 2);
        assert_eq!(
            first[0].slot.as_ref().unwrap().lien_id.as_deref(),
            Some("111")
        );
        assert_eq!(
            first[0].slot.as_ref().unwrap().host.as_deref(),
            Some("ansembed.net")
        );
        assert_eq!(
            first[1].slot.as_ref().unwrap().lien_id.as_deref(),
            Some("113")
        );
        assert_eq!(first[1].slot.as_ref().unwrap().lecteur, 2);
        assert_eq!(first[1].slot.as_ref().unwrap().mode, SlotMode::Lien);
        assert!(first[1].slot.as_ref().unwrap().dead);
        assert_eq!(
            first[0].slot.as_ref().unwrap().jeton.as_deref(),
            Some("tok-123")
        );
        assert_eq!(
            first[0].slot.as_ref().unwrap().season_url,
            "https://anime-sama.to/catalogue/x/saison1/vostfr"
        );
    }

    #[test]
    fn season_links_parse_and_language_variants_dedupe() {
        let html = r#"
        <html><head><meta property="og:image" content="https://cdn/x.jpg"></head>
        <body><h1>Naruto</h1>
          <a class="text-sm text-gray-300">Action, Aventure</a>
          <a href="/catalogue/naruto/film/vostfr"><div>FILM</div></a>
          <a href="/catalogue/naruto/saison1/vostfr"><div>Avec Fillers</div></a>
          <a href="/catalogue/naruto/saison1/vf"><div>Avec Fillers</div></a>
          <a href="/catalogue/naruto/saison2/vostfr"><div>Kai</div></a>
          <a href="/catalogue/naruto/scan/vf"><div>Scan</div></a>
          <a href="/catalogue/autre/saison1/vostfr"><div>Autre</div></a>
        </body></html>"#;
        let series = parse_series(
            html,
            "https://animes-sama.fr/catalogue/naruto",
            "https://animes-sama.fr",
        );
        assert_eq!(series.title, "Naruto");
        assert_eq!(series.image, "https://cdn/x.jpg");
        assert_eq!(series.genres, vec!["Action", "Aventure"]);
        assert_eq!(
            series
                .seasons
                .iter()
                .map(|s| s.title.as_str())
                .collect::<Vec<_>>(),
            vec!["Film", "Saison 1 — Avec Fillers", "Saison 2 — Kai"]
        );
        assert_eq!(
            series.seasons[1].url,
            "https://animes-sama.fr/catalogue/naruto/saison1/vostfr"
        );
    }

    #[test]
    fn search_cards_parse_and_scan_only_is_skipped() {
        let html = r#"
        <div id="list_catalog">
          <div class="shrink-0 catalog-card card-base">
            <a href="/catalogue/naruto/">
              <img class="card-image" src="https://cdn/naruto.jpg">
              <div class="card-content"><div class="card-title">Naruto</div></div>
            </a>
          </div>
          <div class="shrink-0 catalog-card card-base">
            <span class="as-badge-scan">Scan</span>
            <a href="/catalogue/scan-only/"><div class="card-title">Scan only</div></a>
          </div>
          <div class="shrink-0 catalog-card card-base">
            <a href="/catalogue/mixed/"><div class="card-title">Mixed</div></a>
            <p class="info-value">Scans</p>
          </div>
        </div>"#;
        let results = parse_search(html, "https://animes-sama.fr");
        assert_eq!(results.len(), 1);
        assert_eq!(results[0].title, "Naruto");
        assert_eq!(results[0].url, "https://animes-sama.fr/catalogue/naruto/");
        assert_eq!(results[0].image, "https://cdn/naruto.jpg");
    }

    #[test]
    fn season_language_links_are_discovered() {
        let html = r#"<a id="switchVOSTFR" href="/catalogue/naruto/saison1/vostfr">VO</a>
                      <a id="switchVF" href="/catalogue/naruto/saison1/vf">VF</a>
                      <a href="/catalogue/naruto/saison1/episodes">episodes</a>"#;
        let langs = discover_languages(html, "https://animes-sama.fr/catalogue/naruto/saison1");
        assert!(langs.contains("vostfr"));
        assert!(langs.contains("vf"));
        assert!(!langs.contains("episodes"));
    }

    #[test]
    fn season_title_comes_from_the_url() {
        assert_eq!(
            season_title_from_url("https://x/catalogue/naruto/saison1"),
            "Saison 1"
        );
        assert_eq!(
            season_title_from_url("https://x/catalogue/naruto/film"),
            "Film"
        );
    }

    #[test]
    fn fallback_html_exposes_the_m3u8() {
        let html = "sources: [{ file: 'https://cdn.example/master.m3u8?t=abc' }]";
        assert_eq!(
            extract_media_url(html).as_deref(),
            Some("https://cdn.example/master.m3u8?t=abc")
        );
    }

    #[tokio::test]
    async fn signed_resolver_uses_play_url() {
        let season = "https://animes-sama.fr/catalogue/x/saison1/vostfr";
        let mock = MockHttp::new(vec![
            (season, "csrf: \"aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa\""),
            (
                "https://animes-sama.fr/api/player/sign/x/saison1/vostfr",
                r#"{"ok":true,"url":"/player/x"}"#,
            ),
            (
                "https://animes-sama.fr/player/x",
                r#"data-resolve-token="TOK" data-fallback-url="/player/embed?t=fb""#,
            ),
            (
                "https://animes-sama.fr/api/player/resolve",
                r#"{"success":true,"play_url":"/player/media?t=abc"}"#,
            ),
        ]);
        let source = AnimeSama::new(Arc::new(mock), "https://animes-sama.fr");
        let player = Player {
            name: "Lecteur 3".to_string(),
            url: ANIME_SAMA_SIGNED_SENTINEL.to_string(),
            language: String::new(),
            headers: Vec::new(),
            slot: Some(signed_slot(season)),
        };
        let resolved = source.resolve_player(&player).await.unwrap();
        assert_eq!(resolved.url, "https://animes-sama.fr/player/media?t=abc");
        assert!(resolved
            .headers
            .iter()
            .any(|(name, value)| name == "Referer" && value == season));
    }

    #[tokio::test]
    async fn signed_resolver_falls_back_to_the_iframe_m3u8() {
        let season = "https://animes-sama.fr/catalogue/x/saison1/vostfr";
        let mock = MockHttp::new(vec![
            (season, "csrf: \"aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa\""),
            (
                "https://animes-sama.fr/api/player/sign/x/saison1/vostfr",
                r#"{"ok":true,"url":"/player/x"}"#,
            ),
            (
                "https://animes-sama.fr/player/x",
                r#"data-resolve-token="TOK" data-fallback-url="/player/embed?t=fb""#,
            ),
            (
                "https://animes-sama.fr/api/player/resolve",
                r#"{"success":false,"error":"HTTP extraction 404."}"#,
            ),
            (
                "https://animes-sama.fr/player/embed?t=fb",
                "sources: [{ file: 'https://cdn.example/master.m3u8?t=abc' }]",
            ),
        ]);
        let source = AnimeSama::new(Arc::new(mock), "https://animes-sama.fr");
        let player = Player {
            name: "Lecteur 1".to_string(),
            url: ANIME_SAMA_SIGNED_SENTINEL.to_string(),
            language: String::new(),
            headers: Vec::new(),
            slot: Some(signed_slot(season)),
        };
        let resolved = source.resolve_player(&player).await.unwrap();
        assert_eq!(resolved.url, "https://cdn.example/master.m3u8?t=abc");
    }
}


fn planning_abs(origin: &str, path: &str) -> String {
    let path = path.trim();
    if path.starts_with("http://") || path.starts_with("https://") {
        return path.to_string();
    }
    if path.starts_with("//") {
        return format!("https:{path}");
    }
    format!("{}/{}", origin.trim_end_matches('/'), path.trim_start_matches('/'))
}

/// Series of the current week, once each: see [`parse_schedule`].
fn parse_planning(html: &str, origin: &str) -> Vec<PlanningEntry> {
    let mut entries: Vec<PlanningEntry> = Vec::new();
    for card in parse_schedule(html, origin) {
        let languages = Some(card.language).filter(|language| !language.is_empty());
        if let Some(known) = entries.iter_mut().find(|entry| entry.url == card.url) {
            known.languages.extend(languages.filter(|name| !known.languages.contains(name)));
            continue;
        }
        entries.push(PlanningEntry {
            title: card.title,
            url: card.url,
            image: card.image,
            languages: languages.into_iter().collect(),
            day: card.day,
            date_label: card.date_label,
        });
    }
    entries
}

fn apply_uploads(cards: &mut [ScheduleCard], body: &str) {
    let Ok(uploads) = serde_json::from_str::<HashMap<String, serde_json::Value>>(body) else {
        return;
    };
    for card in cards.iter_mut().filter(|card| card.state.is_empty()) {
        let uploaded = uploads.get(&card.link).and_then(|time| time.as_i64()).unwrap_or(0);
        // Older than this week's column: the previous episode.
        card.released |= uploaded > 0 && uploaded >= card.started_ts;
    }
}

/// Parse the Anime-Sama planning page: one column per day, one card per
/// release. The scans of the same page are left out. Cards are cut from one
/// opening tag to the next, because what they contain changes often.
fn parse_schedule(html: &str, origin: &str) -> Vec<ScheduleCard> {
    let regex = |pattern: &str| Regex::new(pattern).expect("static pattern");
    let day_re = regex(
        r#"(?s)<div id="\d+"[^>]*>\s*<h2[^>]*>\s*(.*?)\s*</h2>\s*<p[^>]*>\s*(\d{1,2}/\d{1,2})\s*</p>"#,
    );
    let card_re = regex(r#"<div class="([^"]*planning-card[^"]*)"([^>]*)>"#);
    let attribute_re = regex(r#"data-([a-z-]+)="([^"]*)""#);
    let href_re = regex(r#"<a[^>]+href="([^"]+)""#);
    let img_re = regex(r#"<img[^>]+src="([^"]+)""#);
    let info_re = regex(r#"(?s)class="as-carte-info"[^>]*>.*?<span>([^<]*)</span>"#);
    let text = |value: &str| clean_text(&html_escape::decode_html_entities(value));

    let mut cards = Vec::new();
    let days: Vec<_> = day_re.captures_iter(html).collect();
    for (index, day) in days.iter().enumerate() {
        let start = day.get(0).map_or(0, |found| found.end());
        let end = days
            .get(index + 1)
            .and_then(|next| next.get(0))
            .map_or(html.len(), |found| found.start());
        let block = &html[start..end];
        let found: Vec<_> = card_re.captures_iter(block).collect();
        for (index, card) in found.iter().enumerate() {
            let classes = card[1].to_lowercase();
            let attributes: HashMap<String, String> = attribute_re
                .captures_iter(&card[2])
                .map(|part| (part[1].to_string(), text(&part[2])))
                .collect();
            let get = |name: &str| attributes.get(name).cloned().unwrap_or_default();
            let kind = get("card-type").to_lowercase();
            if classes.contains("as-carte-scan") || !(kind.is_empty() || kind == "anime") {
                continue;
            }
            let from = card.get(0).map_or(0, |found| found.end());
            let to = found
                .get(index + 1)
                .and_then(|next| next.get(0))
                .map_or(block.len(), |found| found.start());
            let inner = &block[from..to];
            let first = |regex: &Regex| {
                regex.captures(inner).map(|found| text(&found[1])).unwrap_or_default()
            };
            let title = [get("nom"), get("title")].into_iter().find(|name| !name.is_empty());
            let link = [get("lien"), first(&href_re)].into_iter().find(|link| !link.is_empty());
            let (Some(title), Some(link)) = (title, link) else {
                continue;
            };
            let url = planning_abs(origin, &link);
            let url = match url.find("/saison") {
                Some(index) => format!("{}/", url[..index].trim_end_matches('/')),
                None => url,
            };
            let language = match get("carte-langue") {
                known if !known.is_empty() => known,
                _ if classes.contains("vostfr") => "VOSTFR".to_string(),
                _ if classes.split_whitespace().any(|word| word == "vf") => "VF".to_string(),
                _ => String::new(),
            };
            let image = Some(first(&img_re)).filter(|image| !image.is_empty());
            let time = |name: &str| get(name).parse::<i64>().unwrap_or(0);
            cards.push(ScheduleCard {
                title,
                url,
                image: image.map(|image| planning_abs(origin, &image)).unwrap_or_default(),
                language,
                episode: first(&info_re),
                day: text(&day[1]),
                date_label: day[2].to_string(),
                release_ts: if time("release-ts") > 0 { time("release-ts") } else { time("heure-ts") },
                released: classes.contains("pl-sorti"),
                state: get("etat-db"),
                link,
                started_ts: time("debut"),
            });
        }
    }
    cards
}

#[cfg(test)]
mod schedule_tests {
    use super::*;

    const PAGE: &str = r#"
<div id="0" class="selectedRow "><h2 class="t"> Lundi </h2> <p class="x">21/12</p>
<div class="as-carte as-carte-anime planning-card Anime VOSTFR  pl-sorti" data-nom="Psyren &amp; Co" data-title="psyren" data-release-ts="1797864600" data-lien="/catalogue/psyren/saison1/vostfr/" data-debut="1797786000" data-etat-db="" data-heure-ts="1797864600"><a class="l" href="/catalogue/psyren/saison1/vostfr/"><img src="https://img/psyren.webp"></a><div class="as-carte-info"><svg><path d="M6"/></svg><span>Saison 1 · Épisode 9</span><span class="as-carte-temps">15h50</span></div><button>Actions</button></div>
<div class="as-carte as-carte-scan planning-card Scan VF" data-nom="Un scan" data-lien="/catalogue/scan/scan/vf/"><a href="/x">x</a></div>
<div id="1" class="selectedRow pl-aujourdhui"><h2 class="t"> Mardi </h2> <p class="x">22/12</p>
<div class="as-carte as-carte-anime planning-card Anime VF" data-nom="Psyren &amp; Co" data-release-ts="" data-lien="/catalogue/psyren/saison1/vf/" data-debut="1797872400" data-etat-db="" data-heure-ts=""><a href="/catalogue/psyren/saison1/vf/"></a></div>
<div class="as-carte as-carte-anime planning-card Anime VF" data-nom="Autre" data-lien="/catalogue/autre/saison2/vf/" data-debut="1797872400" data-etat-db="Reporté"><a href="/a"></a></div>
"#;

    #[test]
    fn the_week_is_read_without_the_scans() {
        let mut cards = parse_schedule(PAGE, "https://site");
        assert_eq!(cards.len(), 3);
        assert_eq!(cards[0].title, "Psyren & Co");
        assert_eq!(cards[0].url, "https://site/catalogue/psyren/");
        assert_eq!(cards[0].image, "https://img/psyren.webp");
        assert_eq!(cards[0].episode, "Saison 1 · Épisode 9");
        assert_eq!((cards[0].release_ts, cards[0].released), (1797864600, true));
        assert_eq!((cards[1].language.as_str(), cards[1].day.as_str()), ("VF", "Mardi"));
        assert_eq!((cards[1].release_ts, cards[1].released), (0, false));

        // Last week's upload does not count; a postponed one never does.
        let table = |time: i64| {
            format!(r#"{{"/catalogue/psyren/saison1/vf/":{time},"/catalogue/autre/saison2/vf/":{time}}}"#)
        };
        apply_uploads(&mut cards, &table(1797000000));
        assert!(!cards[1].released);
        apply_uploads(&mut cards, &table(1797880000));
        assert!(cards[1].released && !cards[2].released);
        assert_eq!(cards[2].state, "Reporté");
    }

    #[test]
    fn a_series_is_listed_once_with_its_languages() {
        let entries = parse_planning(PAGE, "https://site");
        assert_eq!(entries.len(), 2);
        assert_eq!(entries[0].languages, ["VOSTFR", "VF"]);
    }
}
