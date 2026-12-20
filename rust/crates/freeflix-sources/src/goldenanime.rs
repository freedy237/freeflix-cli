//! GoldenAnime VO extractors (AllAnime, AniZone, Animetsu, Sudatchi, HiAnime).
//!
//! Port of `src/freeflix_cli/scraping/goldenanime.py`. `extract_vo` keeps the
//! terminal's source order (Sudatchi, HiAnime, AniZone, Animetsu, AllAnime)
//! and its first-wins deduplication by URL.
//!
//! HiAnime is not reimplemented here: the already-ported [`crate::hianime`]
//! module provides search/show/episode-player extraction, and this module
//! only adapts its naming and does the title/episode selection.
//!
//! The Python scraper returns plain dicts including `type` and `subtitles`.
//! `freeflix_core::Player` has neither field, so subtitles are parsed and
//! covered by pure parser tests but are not part of the returned players.
//! Every player carries the headers the stream host needs and a language:
//! `VO` for Sudatchi/AniZone/AllAnime (sub translation), and `SUB`/`DUB` for
//! Animetsu/HiAnime.

use std::collections::HashSet;
use std::sync::Arc;

use freeflix_core::{Player, SearchResult};
use freeflix_http::HttpClient;
use regex::Regex;
use serde_json::{json, Value};
use url::form_urlencoded;

const DEFAULT_SUDATCHI_BASE: &str = "https://sudatchi.com";
const DEFAULT_ANIMETSU_BASE: &str = "https://animetsu.live";
const DEFAULT_ANIMETSU_API: &str = "https://b.animetsu.live";
const DEFAULT_ANIMETSU_PROXY: &str = "https://ani.metsu.site/proxy";
const DEFAULT_ALLANIME_API: &str = "https://api.allanime.day/api";
const DEFAULT_ALLANIME_REFERER: &str = "https://allmanga.to";
const DEFAULT_ALLANIME_BASE: &str = "https://allanime.day";
const DEFAULT_ANIZONE_BASE: &str = "https://anizone.to";
const DEFAULT_HIANIME_BASE: &str = "https://hianime.at";

/// AllAnime persisted-query hashes used by the terminal (CineStream).
const ALLANIME_SEARCH_HASH: &str =
    "a24c500a1b765c68ae1d8dd85174931f661c71369c89b92b88b75a725afc471c";
const ALLANIME_EPISODE_HASH: &str =
    "d405d0edd690624b66baba3068e0edc3ac90f1597d898a1ec8db4e5c43c00fec";

pub struct GoldenAnime {
    http: Arc<dyn HttpClient>,
    sudatchi_base: String,
    animetsu_base: String,
    animetsu_api: String,
    animetsu_proxy: String,
    allanime_api: String,
    allanime_referer: String,
    allanime_base: String,
    anizone_base: String,
    hianime_base: String,
}

impl GoldenAnime {
    /// Build with the same default portal URLs as the Python extractor.
    pub fn new(http: Arc<dyn HttpClient>) -> Self {
        Self {
            http,
            sudatchi_base: DEFAULT_SUDATCHI_BASE.to_string(),
            animetsu_base: DEFAULT_ANIMETSU_BASE.to_string(),
            animetsu_api: DEFAULT_ANIMETSU_API.to_string(),
            animetsu_proxy: DEFAULT_ANIMETSU_PROXY.to_string(),
            allanime_api: DEFAULT_ALLANIME_API.to_string(),
            allanime_referer: DEFAULT_ALLANIME_REFERER.to_string(),
            allanime_base: DEFAULT_ALLANIME_BASE.to_string(),
            anizone_base: DEFAULT_ANIZONE_BASE.to_string(),
            hianime_base: DEFAULT_HIANIME_BASE.to_string(),
        }
    }

    /// AllAnime catalogue search (the GQL search half of `search_allanime`).
    ///
    /// AllAnime rows expose only an internal `_id`, not a public slug, so the
    /// returned `url` is synthetic (`<referer>/anime/<_id>`) and is intended
    /// for display/selection; pass the title to [`Self::extract_vo`] to fetch
    /// streams. Parsing failures intentionally yield an empty list, like the
    /// Python extractor.
    pub async fn search(&self, title: &str) -> Vec<SearchResult> {
        let title = title.trim();
        if title.is_empty() {
            return Vec::new();
        }
        let edges = self.allanime_search_edges(title).await;
        let mut seen = HashSet::new();
        let mut results = Vec::new();
        for edge in &edges {
            let Some(id) = edge
                .get("_id")
                .and_then(Value::as_str)
                .filter(|id| !id.is_empty())
            else {
                continue;
            };
            if !seen.insert(id.to_string()) {
                continue;
            }
            let name = edge.get("name").and_then(Value::as_str).unwrap_or("");
            let english = edge
                .get("englishName")
                .and_then(Value::as_str)
                .unwrap_or("");
            let title = if !name.trim().is_empty() {
                name.trim().to_string()
            } else {
                english.trim().to_string()
            };
            if title.is_empty() {
                continue;
            }
            let image = edge
                .get("thumbnail")
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_string();
            results.push(SearchResult {
                title,
                url: format!(
                    "{}/anime/{}",
                    self.allanime_referer.trim_end_matches('/'),
                    id
                ),
                image,
                genres: Vec::new(),
                seasons: Vec::new(),
            });
        }
        results
    }

    /// Search, deduplicate and sort like the terminal's `extract_vo`.
    pub async fn extract_vo(
        &self,
        title: Option<&str>,
        anilist_id: Option<i64>,
        episode: u32,
    ) -> Vec<Player> {
        // Python truthiness: empty titles and a zero AniList id are skipped.
        let title = title.filter(|title| !title.is_empty());
        let anilist_id = anilist_id.filter(|id| *id != 0);
        let mut results = Vec::new();

        if let Some(anilist_id) = anilist_id {
            results.extend(self.search_sudatchi(anilist_id, episode).await);
        }
        if let Some(title) = title {
            results.extend(self.search_hianime(title, episode).await);
        }
        if let Some(title) = title {
            results.extend(self.search_anizone(title, episode).await);
        }
        if let (Some(title), Some(anilist_id)) = (title, anilist_id) {
            results.extend(self.search_animetsu(title, anilist_id, episode).await);
        }
        if let Some(title) = title {
            results.extend(self.search_allanime(title, episode).await);
        }

        dedupe_players(results)
    }

    async fn search_sudatchi(&self, anilist_id: i64, episode: u32) -> Vec<Player> {
        let referer = format!("{}/", self.sudatchi_base);
        let headers = [
            ("Referer", referer.as_str()),
            ("Origin", self.sudatchi_base.as_str()),
        ];
        let url = format!("{}/api/episode/{anilist_id}/{episode}", self.sudatchi_base);
        let Ok(response) = self.http.get_with_headers(&url, &headers).await else {
            return Vec::new();
        };
        if response.status != 200 {
            return Vec::new();
        }
        let Ok(data) = serde_json::from_str::<Value>(&response.body) else {
            return Vec::new();
        };
        let Some(episode_id) = data.pointer("/episode/id").and_then(truthy_string) else {
            return Vec::new();
        };
        let stream_url = format!("{}/api/streams?episodeId={episode_id}", self.sudatchi_base);
        vec![Player {
            name: "Sudatchi".to_string(),
            url: stream_url,
            language: "VO".to_string(),
            headers: vec![
                ("Referer".to_string(), referer),
                ("Origin".to_string(), self.sudatchi_base.clone()),
            ],
            slot: None,
        }]
    }

    async fn allanime_search_edges(&self, title: &str) -> Vec<Value> {
        let variables = json!({
            "search": {"query": title, "types": ["TV", "Movie"]},
            "limit": 26,
            "page": 1,
            "translationType": "sub",
            "countryOrigin": "ALL",
        });
        let url = allanime_gql_url(&self.allanime_api, &variables, ALLANIME_SEARCH_HASH);
        let referer = format!("{}/", self.allanime_referer);
        let headers = [("Referer", referer.as_str())];
        let Ok(response) = self.http.get_with_headers(&url, &headers).await else {
            return Vec::new();
        };
        if response.status != 200 {
            return Vec::new();
        }
        let Ok(value) = serde_json::from_str::<Value>(&response.body) else {
            return Vec::new();
        };
        value
            .pointer("/data/shows/edges")
            .and_then(Value::as_array)
            .cloned()
            .unwrap_or_default()
    }

    async fn search_allanime(&self, title: &str, episode: u32) -> Vec<Player> {
        let edges = self.allanime_search_edges(title).await;
        let Some(show_id) = allanime_show_id(&edges, title) else {
            return Vec::new();
        };
        let variables = json!({
            "showId": show_id,
            "translationType": "sub",
            "episodeString": episode.to_string(),
        });
        let url = allanime_gql_url(&self.allanime_api, &variables, ALLANIME_EPISODE_HASH);
        let referer = format!("{}/", self.allanime_referer);
        let headers = [("Referer", referer.as_str())];
        let Ok(response) = self.http.get_with_headers(&url, &headers).await else {
            return Vec::new();
        };
        if response.status != 200 {
            return Vec::new();
        }
        let Ok(value) = serde_json::from_str::<Value>(&response.body) else {
            return Vec::new();
        };
        let sources = value
            .pointer("/data/episode/sourceUrls")
            .and_then(Value::as_array)
            .cloned()
            .unwrap_or_default();
        parse_allanime_players(&sources, &self.allanime_base, &self.allanime_referer)
    }

    async fn search_anizone(&self, title: &str, episode: u32) -> Vec<Player> {
        let referer = format!("{}/", self.anizone_base);
        let headers = [
            ("Referer", referer.as_str()),
            ("Origin", self.anizone_base.as_str()),
        ];
        let encoded: String = form_urlencoded::byte_serialize(title.as_bytes()).collect();
        let search_url = format!("{}/anime?search={encoded}", self.anizone_base);
        let Ok(response) = self.http.get_with_headers(&search_url, &headers).await else {
            return Vec::new();
        };
        if response.status != 200 {
            return Vec::new();
        }
        let items = anizone_items(&response.body);
        let Some(best) = anizone_best_match(&items, title) else {
            return Vec::new();
        };
        let Some(slug) = best.get("slug").and_then(truthy_string) else {
            return Vec::new();
        };
        let episode_url = format!("{}/anime/{slug}/{episode}", self.anizone_base);
        let Ok(response) = self.http.get_with_headers(&episode_url, &headers).await else {
            return Vec::new();
        };
        if response.status != 200 {
            return Vec::new();
        }
        let Some((src, _subtitles)) = anizone_stream(&response.body) else {
            return Vec::new();
        };
        vec![Player {
            name: "AniZone".to_string(),
            url: src,
            language: "VO".to_string(),
            headers: vec![("Referer".to_string(), referer)],
            slot: None,
        }]
    }

    async fn search_animetsu(&self, title: &str, anilist_id: i64, episode: u32) -> Vec<Player> {
        let base_api = format!("{}/v2/api", self.animetsu_api);
        let referer = format!("{}/", self.animetsu_base);
        let headers = [
            ("Referer", referer.as_str()),
            ("Origin", self.animetsu_base.as_str()),
        ];
        let encoded: String = form_urlencoded::byte_serialize(title.as_bytes()).collect();
        let search_url = format!("{base_api}/anime/search/?query={encoded}");
        let Ok(response) = self.http.get_with_headers(&search_url, &headers).await else {
            return Vec::new();
        };
        if response.status != 200 {
            return Vec::new();
        }
        let Ok(search_data) = serde_json::from_str::<Value>(&response.body) else {
            return Vec::new();
        };
        let Some(results) = search_data.get("results").and_then(Value::as_array) else {
            return Vec::new();
        };
        let Some(gojo_id) = animetsu_pick_id(results, title, anilist_id) else {
            return Vec::new();
        };

        let servers_url = format!("{base_api}/anime/servers/{gojo_id}/{episode}");
        let Ok(response) = self.http.get_with_headers(&servers_url, &headers).await else {
            return Vec::new();
        };
        if response.status != 200 {
            return Vec::new();
        }
        let Ok(servers_data) = serde_json::from_str::<Value>(&response.body) else {
            return Vec::new();
        };
        let Some(servers) = servers_data.as_array() else {
            return Vec::new();
        };

        let mut players = Vec::new();
        for server_obj in servers {
            let Some(server_id) = server_obj.get("id").and_then(truthy_string) else {
                continue;
            };
            for lang in ["sub", "dub"] {
                let oppai_url = format!(
                    "{base_api}/anime/oppai/{gojo_id}/{episode}?server={server_id}&source_type={lang}"
                );
                let Ok(response) = self.http.get_with_headers(&oppai_url, &headers).await else {
                    continue;
                };
                if response.status != 200 {
                    continue;
                }
                let Ok(stream_data) = serde_json::from_str::<Value>(&response.body) else {
                    continue;
                };
                let Some(sources) = stream_data.get("sources").and_then(Value::as_array) else {
                    continue;
                };
                for src in sources {
                    let Some(raw_url) = src
                        .get("url")
                        .and_then(Value::as_str)
                        .filter(|url| !url.is_empty())
                    else {
                        continue;
                    };
                    let url = if raw_url.starts_with("http") {
                        raw_url.to_string()
                    } else {
                        format!(
                            "{}/{}",
                            self.animetsu_proxy,
                            raw_url.trim_start_matches('/')
                        )
                    };
                    players.push(Player {
                        name: format!("Animetsu ({} - {server_id})", lang.to_uppercase()),
                        url,
                        language: lang.to_uppercase(),
                        headers: vec![
                            ("Referer".to_string(), referer.clone()),
                            ("Origin".to_string(), self.animetsu_base.clone()),
                        ],
                        slot: None,
                    });
                }
            }
        }
        players
    }

    async fn search_hianime(&self, title: &str, episode: u32) -> Vec<Player> {
        if title.trim().is_empty() {
            return Vec::new();
        }
        let client = crate::hianime::HiAnime::new(self.http.clone(), self.hianime_base.clone());
        let Ok(shows) = client.search(title).await else {
            return Vec::new();
        };
        let Some(selected) = select_search_result(&shows, title) else {
            return Vec::new();
        };
        let Ok(show) = client.show(&selected.url).await else {
            return Vec::new();
        };
        let episode_access = show
            .episodes
            .iter()
            .find(|access| episode_number_from_title(&access.title) == Some(episode))
            .or_else(|| {
                episode
                    .checked_sub(1)
                    .and_then(|index| show.episodes.get(index as usize))
            });
        let Some(episode_access) = episode_access else {
            return Vec::new();
        };
        let Ok(players) = client.episode_players(&episode_access.url).await else {
            return Vec::new();
        };
        players.into_iter().map(normalize_hianime_player).collect()
    }
}

/// Rust counterpart of Python's `_decrypt_allanime` (XOR 56 on hex bytes).
fn decrypt_allanime(input: &str) -> String {
    let hex_part = input.rsplit('-').next().unwrap_or(input);
    let Ok(bytes) = hex::decode(hex_part) else {
        return input.to_string();
    };
    let mut out = String::with_capacity(bytes.len());
    for byte in bytes {
        let Some(character) = char::from_u32((byte ^ 56) as u32) else {
            return input.to_string();
        };
        out.push(character);
    }
    out
}

fn allanime_edge_id(edge: &Value) -> Option<String> {
    edge.get("_id")
        .and_then(Value::as_str)
        .filter(|id| !id.is_empty())
        .map(str::to_string)
}

fn allanime_edge_names(edge: &Value) -> (String, String) {
    let normalize = |key: &str| {
        edge.get(key)
            .and_then(Value::as_str)
            .unwrap_or("")
            .trim()
            .to_lowercase()
    };
    (normalize("name"), normalize("englishName"))
}

/// Title matching order of the Python extractor: exact name/englishName,
/// substring either way, then the first result.
fn allanime_show_id(edges: &[Value], title: &str) -> Option<String> {
    let want = title.trim().to_lowercase();
    for edge in edges {
        let (name, english) = allanime_edge_names(edge);
        if name == want || english == want {
            return allanime_edge_id(edge);
        }
    }
    for edge in edges {
        let (name, english) = allanime_edge_names(edge);
        if name.contains(&want) || english.contains(&want) {
            return allanime_edge_id(edge);
        }
    }
    edges.first().and_then(allanime_edge_id)
}

fn parse_allanime_players(
    sources: &[Value],
    allanime_base: &str,
    allanime_referer: &str,
) -> Vec<Player> {
    let referer = format!("{allanime_referer}/");
    let mut players = Vec::new();
    for src in sources {
        if !src.is_object() {
            continue;
        }
        let Some(raw_url) = src
            .get("sourceUrl")
            .and_then(Value::as_str)
            .filter(|url| !url.is_empty())
        else {
            continue;
        };
        let mut url = if raw_url.starts_with("--") {
            decrypt_allanime(raw_url)
        } else {
            raw_url.to_string()
        };
        if url.starts_with('/') {
            url = format!("{allanime_base}{url}");
        }
        if !url.starts_with("http") {
            continue;
        }
        let source_name = src
            .get("sourceName")
            .and_then(Value::as_str)
            .unwrap_or("Default");
        players.push(Player {
            name: format!("Allanime ({source_name})"),
            url,
            language: "VO".to_string(),
            headers: vec![("Referer".to_string(), referer.clone())],
            slot: None,
        });
    }
    players
}

fn allanime_gql_url(api: &str, variables: &Value, hash: &str) -> String {
    let variables = serde_json::to_string(variables).unwrap_or_else(|_| "{}".to_string());
    let extensions = serde_json::to_string(&json!({
        "persistedQuery": {"version": 1, "sha256Hash": hash}
    }))
    .unwrap_or_else(|_| "{}".to_string());
    let query = form_urlencoded::Serializer::new(String::new())
        .append_pair("variables", &variables)
        .append_pair("extensions", &extensions)
        .finish();
    if api.contains('?') {
        format!("{api}&{query}")
    } else {
        format!("{api}?{query}")
    }
}

/// Decode the JSON embedded in an AniZone JS single-quoted string
/// (`JSON.parse('{\u0022src\u0022:…}')`), like Python's `_js_json`.
fn js_json(raw: &str) -> Option<Value> {
    let wrapped = format!("\"{raw}\"");
    let text = serde_json::from_str::<String>(&wrapped).ok()?;
    serde_json::from_str::<Value>(&text).ok()
}

fn anizone_items(html: &str) -> Vec<Value> {
    let regex = Regex::new(r"(?s)items:\s*JSON\.parse\('(.*?)'\)\s*,").unwrap();
    let Some(captures) = regex.captures(html) else {
        return Vec::new();
    };
    let Some(raw) = captures.get(1).map(|capture| capture.as_str()) else {
        return Vec::new();
    };
    let Some(data) = js_json(raw) else {
        return Vec::new();
    };
    data.as_array().cloned().unwrap_or_default()
}

/// `(m3u8, subtitles)` from an AniZone episode's vidstack player blob.
fn anizone_stream(html: &str) -> Option<(String, Vec<(String, String)>)> {
    let regex = Regex::new(r"(?s)vidstackPlayer\(JSON\.parse\('(.*?)'\)\)").unwrap();
    let captures = regex.captures(html)?;
    let raw = captures.get(1)?.as_str();
    let data = js_json(raw)?;
    let src = data.get("src").and_then(truthy_string)?;
    let mut subtitles = Vec::new();
    if let Some(list) = data.get("subtitles").and_then(Value::as_array) {
        for sub in list {
            if !sub.is_object() {
                continue;
            }
            let Some(file) = sub.get("file").and_then(truthy_string) else {
                continue;
            };
            let language = sub
                .get("language")
                .and_then(truthy_string)
                .or_else(|| sub.get("title").and_then(truthy_string))
                .unwrap_or_default();
            subtitles.push((language, file));
        }
    }
    Some((src, subtitles))
}

fn anizone_item_names(item: &Value) -> Vec<String> {
    let Some(object) = item.as_object() else {
        return Vec::new();
    };
    let mut names = Vec::new();
    if let Some(main_title) = object.get("main_title") {
        names.push(value_to_string(main_title));
    }
    if let Some(Value::Object(titles)) = object.get("title_list") {
        names.extend(titles.values().map(value_to_string));
    }
    names
}

/// Pick the AniZone card matching the query: exact title/title_list match,
/// then fuzzy containment, then the first card.
fn anizone_best_match<'a>(items: &'a [Value], title: &str) -> Option<&'a Value> {
    let want = title.trim().to_lowercase();
    if want.is_empty() {
        return items.first();
    }
    for item in items {
        for name in anizone_item_names(item) {
            if name.trim().to_lowercase() == want {
                return Some(item);
            }
        }
    }
    for item in items {
        for name in anizone_item_names(item) {
            let normalized = name.trim().to_lowercase();
            if !normalized.is_empty() && (normalized.contains(&want) || want.contains(&normalized))
            {
                return Some(item);
            }
        }
    }
    items.first()
}

fn animetsu_pick_id(results: &[Value], title: &str, anilist_id: i64) -> Option<String> {
    let wanted_id = anilist_id.to_string();
    for item in results {
        if !item.is_object() {
            continue;
        }
        if item.get("anilist_id").map(value_to_string).as_deref() == Some(wanted_id.as_str()) {
            if let Some(id) = item.get("id").and_then(truthy_string) {
                return Some(id);
            }
        }
    }
    let want = title.trim().to_lowercase();
    for item in results {
        if !item.is_object() {
            continue;
        }
        let Some(titles) = item.get("title").and_then(Value::as_object) else {
            continue;
        };
        let english = titles
            .get("english")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_lowercase();
        let romaji = titles
            .get("romaji")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_lowercase();
        if english.contains(&want) || romaji.contains(&want) {
            if let Some(id) = item.get("id").and_then(truthy_string) {
                return Some(id);
            }
        }
    }
    None
}

/// Python's `dedupe by URL`: keep the first occurrence of each URL.
fn dedupe_players(players: Vec<Player>) -> Vec<Player> {
    let mut seen = HashSet::new();
    let mut unique = Vec::new();
    for player in players {
        if player.url.is_empty() || !seen.insert(player.url.clone()) {
            continue;
        }
        unique.push(player);
    }
    unique
}

fn select_search_result<'a>(results: &'a [SearchResult], title: &str) -> Option<&'a SearchResult> {
    let want = title.trim().to_lowercase();
    for result in results {
        if result.title.trim().to_lowercase() == want {
            return Some(result);
        }
    }
    if !want.is_empty() {
        for result in results {
            if result.title.to_lowercase().contains(&want) {
                return Some(result);
            }
        }
    }
    results.first()
}

fn episode_number_from_title(title: &str) -> Option<u32> {
    let regex = Regex::new(r"(\d+)\s*$").unwrap();
    regex
        .captures(title)
        .and_then(|captures| captures.get(1))
        .and_then(|capture| capture.as_str().parse().ok())
}

/// Match the terminal's `"HiAnime (SUB - ZokoAnime)"` labels without
/// duplicating the HiAnime implementation.
fn normalize_hianime_player(mut player: Player) -> Player {
    if let Some(rest) = player.name.strip_prefix("HiAnime ") {
        if !rest.starts_with('(') {
            player.name = format!("HiAnime ({rest})");
        }
    }
    player
}

/// Stringify a JSON scalar like Python's f-strings/`str()`, but treat
/// JavaScript/Python "falsy" scalars as absent for truthiness checks.
fn truthy_string(value: &Value) -> Option<String> {
    match value {
        Value::Null => None,
        Value::Bool(false) => None,
        Value::String(text) if text.is_empty() => None,
        Value::Number(number) if number.as_f64() == Some(0.0) => None,
        Value::String(text) => Some(text.clone()),
        other => Some(other.to_string()),
    }
}

fn value_to_string(value: &Value) -> String {
    match value {
        Value::String(text) => text.clone(),
        Value::Null => String::new(),
        other => other.to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use async_trait::async_trait;
    use freeflix_http::{HttpError, HttpResponse};

    fn encrypted_allanime(plain: &str) -> String {
        let hex: String = plain
            .bytes()
            .map(|byte| format!("{:02x}", byte ^ 56))
            .collect();
        format!("--{hex}")
    }

    #[test]
    fn decrypt_allanime_round_trips_and_keeps_invalid_input() {
        let plain = "https://cdn.example.test/master.m3u8";
        assert_eq!(decrypt_allanime(&encrypted_allanime(plain)), plain);
        assert_eq!(decrypt_allanime("--nothex"), "--nothex");
        assert_eq!(decrypt_allanime("plain"), "plain");
        assert_eq!(decrypt_allanime("--abc"), "--abc");
    }

    #[test]
    fn allanime_show_selection_matches_terminal_order() {
        let edges = vec![
            json!({"_id": "other", "name": "Other Show", "englishName": "Other"}),
            json!({"_id": "exact", "name": "Frieren", "englishName": "Frieren"}),
        ];
        assert_eq!(
            allanime_show_id(&edges, "  frieren ").as_deref(),
            Some("exact")
        );
        assert_eq!(allanime_show_id(&edges, "other").as_deref(), Some("other"));
        assert_eq!(allanime_show_id(&edges, "frie").as_deref(), Some("exact"));
        assert_eq!(
            allanime_show_id(&edges, "unknown").as_deref(),
            Some("other")
        );
        assert_eq!(allanime_show_id(&[], "Frieren"), None);
    }

    #[test]
    fn allanime_sources_decrypt_prefix_and_filter_like_python() {
        let plain = "https://cdn.example.test/stream.m3u8";
        let sources = vec![
            json!({"sourceName": "Default", "sourceUrl": plain}),
            json!({"sourceName": "Decoded", "sourceUrl": encrypted_allanime(plain)}),
            json!({"sourceName": "Relative", "sourceUrl": "/rel/stream.m3u8"}),
            json!({"sourceName": "Bad", "sourceUrl": "ftp://nope"}),
            json!({"sourceName": "Missing"}),
            Value::String("malformed".into()),
        ];
        let players =
            parse_allanime_players(&sources, "https://allanime.test", "https://allmanga.test");
        assert_eq!(players.len(), 3);
        assert_eq!(players[0].name, "Allanime (Default)");
        assert_eq!(players[1].name, "Allanime (Decoded)");
        assert_eq!(players[1].url, plain);
        assert_eq!(players[2].url, "https://allanime.test/rel/stream.m3u8");
        assert!(players.iter().all(|player| player.language == "VO"
            && player.headers
                == vec![("Referer".to_string(), "https://allmanga.test/".to_string())]));
    }

    #[test]
    fn anizone_js_json_items_and_stream_are_parsed() {
        let raw = r#"{\u0022src\u0022:\u0022https://cdn.anizone.test/master.m3u8\u0022}"#;
        let parsed = js_json(raw).expect("payload");
        assert_eq!(
            parsed.get("src").and_then(Value::as_str),
            Some("https://cdn.anizone.test/master.m3u8")
        );

        let items_payload = r#"[{\u0022main_title\u0022:\u0022Frieren\u0022,\u0022slug\u0022:\u0022frieren-1\u0022,\u0022title_list\u0022:{\u0022en\u0022:\u0022Frieren: Beyond Journey's End\u0022}}]"#;
        let search_html = format!("<div>items: JSON.parse('{items_payload}'),</div>");
        let items = anizone_items(&search_html);
        assert_eq!(items.len(), 1);
        assert_eq!(
            items[0].get("slug").and_then(Value::as_str),
            Some("frieren-1")
        );

        let stream_payload = r#"{\u0022src\u0022:\u0022https://cdn.anizone.test/master.m3u8\u0022,\u0022subtitles\u0022:[{\u0022language\u0022:\u0022English\u0022,\u0022file\u0022:\u0022https://cdn.anizone.test/en.vtt\u0022},{\u0022title\u0022:\u0022Fran\u00e7ais\u0022,\u0022file\u0022:\u0022https://cdn.anizone.test/fr.vtt\u0022}]}"#;
        let episode_html =
            format!("<section>vidstackPlayer(JSON.parse('{stream_payload}'))</section>");
        let (src, subtitles) = anizone_stream(&episode_html).expect("stream");
        assert_eq!(src, "https://cdn.anizone.test/master.m3u8");
        assert_eq!(
            subtitles,
            vec![
                (
                    "English".to_string(),
                    "https://cdn.anizone.test/en.vtt".to_string()
                ),
                (
                    "Français".to_string(),
                    "https://cdn.anizone.test/fr.vtt".to_string()
                ),
            ]
        );
        assert!(anizone_stream("<div>nothing</div>").is_none());
    }

    #[test]
    fn anizone_best_match_prefers_exact_then_fuzzy_then_first() {
        let items = vec![
            json!({"main_title": "Other", "slug": "other"}),
            json!({"main_title": "Frieren", "slug": "exact"}),
            json!({"main_title": "Frieren: Beyond Journey's End", "slug": "long", "title_list": {"en": "Sousou no Frieren"}}),
        ];
        assert_eq!(
            anizone_best_match(&items, "frieren")
                .and_then(|item| item.get("slug"))
                .and_then(Value::as_str),
            Some("exact")
        );
        assert_eq!(
            anizone_best_match(&items, "sousou")
                .and_then(|item| item.get("slug"))
                .and_then(Value::as_str),
            Some("long")
        );
        assert_eq!(
            anizone_best_match(&items, "zzz")
                .and_then(|item| item.get("slug"))
                .and_then(Value::as_str),
            Some("other")
        );
        assert!(anizone_best_match(&[], "frieren").is_none());
        assert_eq!(
            anizone_best_match(&items, "  ")
                .and_then(|item| item.get("slug"))
                .and_then(Value::as_str),
            Some("other")
        );
    }

    #[test]
    fn animetsu_prefers_anilist_id_then_title_and_handles_missing_id() {
        let results = vec![
            json!({"id": "first", "anilist_id": 1, "title": {"english": "Alpha", "romaji": "Arufa"}}),
            json!({"id": "wanted", "anilist_id": 154587, "title": {"english": "Frieren", "romaji": "Sousou no Frieren"}}),
        ];
        assert_eq!(
            animetsu_pick_id(&results, "whatever", 154587).as_deref(),
            Some("wanted")
        );
        assert_eq!(
            animetsu_pick_id(&results, "alpha", 999).as_deref(),
            Some("first")
        );
        assert_eq!(
            animetsu_pick_id(&results, "sousou", 999).as_deref(),
            Some("wanted")
        );
        assert_eq!(animetsu_pick_id(&results, "unknown", 999), None);
        assert_eq!(
            animetsu_pick_id(&[json!({"anilist_id": 5, "title": {}})], "x", 5),
            None
        );
    }

    #[test]
    fn dedupe_keeps_first_url_in_order_and_drops_empty() {
        let players = vec![
            Player {
                name: "first".into(),
                url: "https://a.test/1".into(),
                language: "VO".into(),
                headers: Vec::new(),
                slot: None,
            },
            Player {
                name: "empty".into(),
                url: String::new(),
                language: "VO".into(),
                headers: Vec::new(),
                slot: None,
            },
            Player {
                name: "duplicate".into(),
                url: "https://a.test/1".into(),
                language: "VO".into(),
                headers: Vec::new(),
                slot: None,
            },
            Player {
                name: "second".into(),
                url: "https://a.test/2".into(),
                language: "VO".into(),
                headers: Vec::new(),
                slot: None,
            },
        ];
        let unique = dedupe_players(players);
        assert_eq!(
            unique
                .iter()
                .map(|player| player.name.as_str())
                .collect::<Vec<_>>(),
            vec!["first", "second"]
        );
    }

    #[test]
    fn episode_title_and_hianime_label_helpers() {
        assert_eq!(episode_number_from_title("Episode 12"), Some(12));
        assert_eq!(episode_number_from_title("Episode 12 - Final"), None);
        let player = normalize_hianime_player(Player {
            name: "HiAnime SUB - ZokoAnime".into(),
            url: "https://cdn.test/master.m3u8".into(),
            language: "SUB".into(),
            headers: Vec::new(),
            slot: None,
        });
        assert_eq!(player.name, "HiAnime (SUB - ZokoAnime)");
    }

    struct MockHttp {
        routes: Vec<(String, String)>,
    }

    #[async_trait]
    impl HttpClient for MockHttp {
        async fn get(&self, url: &str) -> Result<HttpResponse, HttpError> {
            self.get_with_headers(url, &[]).await
        }

        async fn get_with_headers(
            &self,
            url: &str,
            _headers: &[(&str, &str)],
        ) -> Result<HttpResponse, HttpError> {
            for (needle, body) in &self.routes {
                if url.contains(needle) {
                    return Ok(HttpResponse {
                        status: 200,
                        final_url: url.to_string(),
                        body: body.clone(),
                    });
                }
            }
            Ok(HttpResponse {
                status: 404,
                final_url: url.to_string(),
                body: String::new(),
            })
        }

        async fn post_json(
            &self,
            _url: &str,
            _headers: &[(&str, &str)],
            _body: &str,
        ) -> Result<HttpResponse, HttpError> {
            Err(HttpError::Request("unexpected POST".into()))
        }
    }

    fn mock_golden_anime(routes: Vec<(&str, String)>) -> GoldenAnime {
        let http: Arc<dyn HttpClient> = Arc::new(MockHttp {
            routes: routes
                .into_iter()
                .map(|(needle, body)| (needle.to_string(), body))
                .collect(),
        });
        GoldenAnime {
            http,
            sudatchi_base: "https://sudatchi.test".into(),
            animetsu_base: "https://animetsu.test".into(),
            animetsu_api: "https://animetsu-api.test".into(),
            animetsu_proxy: "https://animetsu-proxy.test/proxy".into(),
            allanime_api: "https://allanime-api.test/api".into(),
            allanime_referer: "https://allanime.test".into(),
            allanime_base: "https://allanime.test".into(),
            anizone_base: "https://anizone.test".into(),
            hianime_base: "https://hianime.test".into(),
        }
    }

    #[tokio::test]
    async fn extract_vo_keeps_source_order_headers_and_url_dedup() {
        let sudatchi_url = "https://sudatchi.test/api/streams?episodeId=ep-1";
        let anizone_url = "https://cdn.anizone.test/master.m3u8";
        let encrypted_duplicate = encrypted_allanime(sudatchi_url);

        let items_payload = r#"[{\u0022main_title\u0022:\u0022Title\u0022,\u0022slug\u0022:\u0022slug-1\u0022,\u0022title_list\u0022:{\u0022en\u0022:\u0022Title EN\u0022}}]"#;
        let search_html = format!("<div>items: JSON.parse('{items_payload}'),</div>");
        let stream_payload = r#"{\u0022src\u0022:\u0022https://cdn.anizone.test/master.m3u8\u0022,\u0022subtitles\u0022:[]}"#;
        let episode_html = format!("<div>vidstackPlayer(JSON.parse('{stream_payload}'))</div>");
        let allanime_episode = json!({
            "data": {
                "episode": {
                    "sourceUrls": [
                        {"sourceName": "Default", "sourceUrl": "https://cdn.allanime.test/a.m3u8"},
                        {"sourceName": "Duplicate", "sourceUrl": encrypted_duplicate},
                        {"sourceName": "Relative", "sourceUrl": "/rel/stream.m3u8"}
                    ]
                }
            }
        })
        .to_string();
        let allanime_search = json!({
            "data": {
                "shows": {
                    "edges": [
                        {"_id": "show-1", "name": "Title", "englishName": "Title"}
                    ]
                }
            }
        })
        .to_string();
        let routes = vec![
            (
                "sudatchi.test/api/episode/5/1",
                json!({"episode": {"id": "ep-1"}}).to_string(),
            ),
            ("hianime.test/search", String::new()),
            ("anizone.test/anime?search=", search_html),
            ("anizone.test/anime/slug-1/1", episode_html),
            (
                "animetsu-api.test/v2/api/anime/search/",
                json!({
                    "results": [{
                        "id": "gojo-1",
                        "anilist_id": 5,
                        "title": {"english": "Title", "romaji": "Title Romaji"}
                    }]
                })
                .to_string(),
            ),
            (
                "animetsu-api.test/v2/api/anime/servers/",
                json!([{"id": "server-1"}]).to_string(),
            ),
            (
                "animetsu-api.test/v2/api/anime/oppai/gojo-1/1?server=server-1&source_type=sub",
                json!({"sources": [{"url": "https://cdn.animetsu.test/sub.m3u8"}]}).to_string(),
            ),
            (
                "animetsu-api.test/v2/api/anime/oppai/gojo-1/1?server=server-1&source_type=dub",
                json!({"sources": [{"url": "/dub.m3u8"}]}).to_string(),
            ),
            (ALLANIME_SEARCH_HASH, allanime_search),
            (ALLANIME_EPISODE_HASH, allanime_episode),
        ];
        let golden = mock_golden_anime(routes);

        let players = golden.extract_vo(Some("Title"), Some(5), 1).await;
        let urls: Vec<&str> = players.iter().map(|player| player.url.as_str()).collect();
        assert_eq!(
            urls,
            vec![
                sudatchi_url,
                anizone_url,
                "https://cdn.animetsu.test/sub.m3u8",
                "https://animetsu-proxy.test/proxy/dub.m3u8",
                "https://cdn.allanime.test/a.m3u8",
                "https://allanime.test/rel/stream.m3u8",
            ]
        );

        let names: Vec<&str> = players.iter().map(|player| player.name.as_str()).collect();
        assert_eq!(
            names,
            vec![
                "Sudatchi",
                "AniZone",
                "Animetsu (SUB - server-1)",
                "Animetsu (DUB - server-1)",
                "Allanime (Default)",
                "Allanime (Relative)",
            ]
        );

        assert_eq!(players[0].language, "VO");
        assert_eq!(players[0].headers.len(), 2);
        assert!(players[0]
            .headers
            .contains(&("Referer".to_string(), "https://sudatchi.test/".to_string())));
        assert!(players[0]
            .headers
            .contains(&("Origin".to_string(), "https://sudatchi.test".to_string())));
        assert_eq!(
            players[1].headers,
            vec![("Referer".to_string(), "https://anizone.test/".to_string())]
        );
        assert_eq!(players[2].language, "SUB");
        assert_eq!(players[3].language, "DUB");
        assert_eq!(
            players[2].headers,
            vec![
                ("Referer".to_string(), "https://animetsu.test/".to_string()),
                ("Origin".to_string(), "https://animetsu.test".to_string()),
            ]
        );
        assert_eq!(
            players[4].headers,
            vec![("Referer".to_string(), "https://allanime.test/".to_string())]
        );
    }

    #[tokio::test]
    async fn allanime_search_maps_edges_to_search_results() {
        let edges = json!({
            "data": {
                "shows": {
                    "edges": [
                        {"_id": "show-1", "name": "Frieren", "englishName": "Frieren", "thumbnail": "https://img.test/f.jpg"},
                        {"_id": "show-2", "name": "", "englishName": "Other", "thumbnail": "https://img.test/o.jpg"}
                    ]
                }
            }
        })
        .to_string();
        let golden = mock_golden_anime(vec![(ALLANIME_SEARCH_HASH, edges)]);
        let results = golden.search("Frieren").await;
        assert_eq!(results.len(), 2);
        assert_eq!(results[0].title, "Frieren");
        assert_eq!(results[0].image, "https://img.test/f.jpg");
        assert_eq!(results[0].url, "https://allanime.test/anime/show-1");
        assert_eq!(results[1].title, "Other");
        assert!(golden.search("   ").await.is_empty());
    }

    #[tokio::test]
    #[ignore = "network: live AllAnime/Sudatchi/HiAnime extraction"]
    async fn live_extract_vo_returns_players() {
        let http = Arc::new(freeflix_http::WreqHttpClient::new().expect("http client"));
        let golden = GoldenAnime::new(http);
        let players = golden
            .extract_vo(Some("Frieren: Beyond Journey's End"), Some(154587), 1)
            .await;
        assert!(!players.is_empty(), "expected at least one VO player");
        assert!(players.iter().all(|player| player.url.starts_with("http")));
    }
}
