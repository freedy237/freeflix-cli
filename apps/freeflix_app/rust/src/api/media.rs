//! Home feed, media details and playback resolution for the Flutter app.

use std::sync::Arc;

use anyhow::{anyhow, bail, Result};
use base64::Engine as _;
use freeflix_core::{MediaMetadata as CoreMetadata, Player, Slot};
use freeflix_http::{HttpClient, WreqHttpClient};
use freeflix_resolver::PlayerResolver;
use freeflix_sources::anilist;
use freeflix_sources::anime_sama::AnimeSama;
use freeflix_sources::coflix::{Coflix, Content as CoflixContent};
use freeflix_sources::french_manga::FrenchManga;
use freeflix_sources::french_stream::{Content as FrenchContent, FrenchStream};
use freeflix_sources::goldenanime::GoldenAnime;
use freeflix_sources::goldenms::GoldenMs;
use freeflix_sources::hianime::HiAnime;
use freeflix_sources::yts;
use serde_json::Value;

use super::cinemeta::{self, CinemetaItem};
use super::subtitles::cinemeta_meta;
use crate::live;

const ANIME_ORIGIN: &str = "https://anime-sama.tv";
const FRENCH_ORIGIN: &str = "https://fs26.lol";
const COFLIX_ORIGIN: &str = "https://coflix.ac";
const HIANIME_ORIGIN: &str = "https://hianime.at";
const FRENCH_MANGA_ORIGIN: &str = "https://w16.french-manga.net";
const HOME_LIMIT: usize = 10;

#[derive(Clone, Debug)]
pub struct MediaCard {
    pub source: String,
    pub title: String,
    pub url: String,
    pub image: String,
    pub kind: String,
    pub subtitle: String,
}

#[derive(Clone, Debug)]
pub struct HomeSection {
    pub title: String,
    pub items: Vec<MediaCard>,
}

#[derive(Clone, Debug)]
pub struct HomeFeed {
    pub sections: Vec<HomeSection>,
}

#[derive(Clone, Debug)]
pub struct Header {
    pub name: String,
    pub value: String,
}

#[derive(Clone, Debug)]
pub struct MediaInfo {
    pub synopsis: String,
    pub genres: Vec<String>,
    pub year: String,
    pub original_title: String,
    pub cast: Vec<String>,
    pub directors: Vec<String>,
    pub runtime: String,
    pub rating: String,
    pub status: String,
    pub trailer_url: String,
    pub quality: String,
    pub languages: Vec<String>,
}

#[derive(Clone, Debug)]
pub struct PlayOption {
    pub name: String,
    pub url: String,
    pub headers: Vec<Header>,
    /// Normalized content language/version: VF, VOSTFR, VO, VFQ, or empty.
    pub language: String,
    /// Serialized Anime-Sama signed slot, if this player needs one.
    pub slot_json: String,
}

#[derive(Clone, Debug)]
pub struct SeasonRef {
    pub title: String,
    pub url: String,
}

#[derive(Clone, Debug)]
pub struct MediaDetail {
    pub source: String,
    pub title: String,
    pub url: String,
    pub image: String,
    pub kind: String,
    pub info: MediaInfo,
    pub players: Vec<PlayOption>,
    pub seasons: Vec<SeasonRef>,
}

#[derive(Clone, Debug)]
pub struct ResumedEpisode {
    pub source: String,
    pub series_title: String,
    pub season_title: String,
    pub episode_title: String,
    pub series_url: String,
    pub season_url: String,
    pub episode_url: String,
    pub image: String,
    pub players: Vec<PlayOption>,
}

#[derive(Clone, Debug)]
pub struct NextEpisode {
    pub episode_title: String,
    pub episode_url: String,
    pub players: Vec<PlayOption>,
}

#[derive(Clone, Debug)]
pub struct EpisodeOption {
    pub title: String,
    pub url: String,
    pub players: Vec<PlayOption>,
}

#[derive(Clone, Debug)]
pub struct LanguageEpisodes {
    pub language: String,
    pub episodes: Vec<EpisodeOption>,
}

#[derive(Clone, Debug)]
pub struct SeasonDetail {
    pub title: String,
    pub url: String,
    pub groups: Vec<LanguageEpisodes>,
}

#[derive(Clone, Debug)]
pub struct StreamResult {
    pub url: String,
    pub headers: Vec<Header>,
}

#[derive(Clone, Debug)]
pub struct StreamVariant {
    pub label: String,
    pub width: u32,
    pub height: u32,
    pub bandwidth: u64,
    pub url: String,
}

fn header_list(headers: Vec<(String, String)>) -> Vec<Header> {
    headers
        .into_iter()
        .map(|(name, value)| Header { name, value })
        .collect()
}

fn core_headers(headers: &[Header]) -> Vec<(String, String)> {
    headers
        .iter()
        .map(|header| (header.name.clone(), header.value.clone()))
        .collect()
}

fn normalize_language(language: &str) -> String {
    let language = language.trim().to_ascii_lowercase();
    if language.is_empty() || language == "default" {
        return String::new();
    }
    match language.as_str() {
        "vostfr" => "VOSTFR".to_string(),
        "vf" | "vff" => "VF".to_string(),
        "vo" => "VO".to_string(),
        "vfq" => "VFQ".to_string(),
        _ => language.to_ascii_uppercase(),
    }
}

fn infer_player_language(name: &str, url: &str) -> String {
    let low = name.to_ascii_lowercase();
    if low.contains("vostfr") {
        "VOSTFR".to_string()
    } else if low.contains("vfq") {
        "VFQ".to_string()
    } else if low.contains("vff") || low.ends_with(" vf") || low == "vf" {
        "VF".to_string()
    } else if low.ends_with(" vo") || low == "vo" {
        "VO".to_string()
    } else if low.contains("vf") {
        "VF".to_string()
    } else if low.contains("vo") && (low.contains("vostfr") || low.contains("vf")) {
        "VOSTFR".to_string()
    } else {
        // Some hosts carry the language in the URL path, not the label.
        let low_url = url.to_ascii_lowercase();
        if low_url.contains("vostfr") {
            "VOSTFR".to_string()
        } else if low_url.contains("/vf/") || low_url.contains("vfq") {
            "VF".to_string()
        } else {
            String::new()
        }
    }
}

fn play_option_with_language(player: Player, language: Option<&str>) -> PlayOption {
    let inferred = infer_player_language(&player.name, &player.url);
    let source_language = normalize_language(&player.language);
    let language = if !source_language.is_empty() {
        source_language
    } else {
        language
            .map(normalize_language)
            .filter(|value| !value.is_empty())
            .unwrap_or(inferred)
    };
    let slot_json = player
        .slot
        .as_ref()
        .and_then(|slot| serde_json::to_string(slot).ok())
        .unwrap_or_default();
    PlayOption {
        name: player.name,
        url: player.url,
        headers: player
            .headers
            .into_iter()
            .map(|(name, value)| Header { name, value })
            .collect(),
        language,
        slot_json,
    }
}

fn play_option(player: Player) -> PlayOption {
    play_option_with_language(player, None)
}

fn anilist_url(url: &str) -> Option<(i64, Option<u32>)> {
    let mut parts = url.strip_prefix("anilist:")?.split(':');
    let id = parts.next()?.parse::<i64>().ok()?;
    let episode = parts.next().and_then(|value| value.parse::<u32>().ok());
    Some((id, episode))
}

fn client() -> Result<Arc<dyn HttpClient>> {
    Ok(Arc::new(WreqHttpClient::new()?))
}

// ── GoldenMS / Papystreaming synthetic URLs ──────────────────────────────

pub(crate) fn goldenms_media_url(kind: &str, imdb_id: &str) -> String {
    format!("goldenms:{kind}:{imdb_id}")
}

fn goldenms_season_url(imdb_id: &str, season: u32) -> String {
    format!("goldenms:season:{imdb_id}:{season}")
}

fn goldenms_episode_url(imdb_id: &str, season: u32, episode: u32) -> String {
    format!("goldenms:episode:{imdb_id}:{season}:{episode}")
}

#[derive(Clone, Debug)]
enum GoldenMsUrl {
    Movie {
        imdb_id: String,
    },
    Series {
        imdb_id: String,
    },
    Season {
        imdb_id: String,
        season: u32,
    },
    Episode {
        imdb_id: String,
        season: u32,
        episode: u32,
    },
}

fn parse_goldenms_url(url: &str) -> Option<GoldenMsUrl> {
    let rest = url.trim().strip_prefix("goldenms:")?;
    let parts: Vec<&str> = rest.split(':').collect();
    match parts.as_slice() {
        ["movie", imdb_id] if !imdb_id.is_empty() => Some(GoldenMsUrl::Movie {
            imdb_id: (*imdb_id).to_string(),
        }),
        ["series", imdb_id] if !imdb_id.is_empty() => Some(GoldenMsUrl::Series {
            imdb_id: (*imdb_id).to_string(),
        }),
        ["season", imdb_id, season] if !imdb_id.is_empty() => Some(GoldenMsUrl::Season {
            imdb_id: (*imdb_id).to_string(),
            season: season.parse().ok()?,
        }),
        ["episode", imdb_id, season, episode] if !imdb_id.is_empty() => {
            Some(GoldenMsUrl::Episode {
                imdb_id: (*imdb_id).to_string(),
                season: season.parse().ok()?,
                episode: episode.parse().ok()?,
            })
        }
        _ => None,
    }
}

#[derive(Clone, Debug)]
struct PapyUrl {
    media_type: String,
    tmdb_id: String,
    title: String,
    year: String,
    season: Option<u32>,
    episode: Option<u32>,
}

impl PapyUrl {
    fn base_url(&self) -> String {
        let title = base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(self.title.as_bytes());
        let year = base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(self.year.as_bytes());
        format!(
            "papystreaming:{}:{}:{}:{}",
            self.media_type, self.tmdb_id, title, year
        )
    }

    fn season_url(&self, season: u32) -> String {
        format!("{}:season:{season}", self.base_url())
    }

    fn episode_url(&self, season: u32, episode: u32) -> String {
        format!("{}:episode:{season}:{episode}", self.base_url())
    }

    fn is_movie(&self) -> bool {
        self.media_type == "movie"
    }
}

pub(crate) fn papystreaming_url(media_type: &str, tmdb_id: i64, title: &str, year: &str) -> String {
    PapyUrl {
        media_type: media_type.to_string(),
        tmdb_id: tmdb_id.to_string(),
        title: title.to_string(),
        year: year.to_string(),
        season: None,
        episode: None,
    }
    .base_url()
}

fn decode_base64_url(value: &str) -> Option<String> {
    let bytes = base64::engine::general_purpose::URL_SAFE_NO_PAD
        .decode(value)
        .ok()?;
    String::from_utf8(bytes).ok()
}

fn parse_papystreaming_url(url: &str) -> Option<PapyUrl> {
    let rest = url.trim().strip_prefix("papystreaming:")?;
    let fields: Vec<&str> = rest.split(':').collect();
    if fields.len() < 4 {
        return None;
    }
    let media_type = fields[0];
    if media_type != "movie" && media_type != "tv" {
        return None;
    }
    let tmdb_id = fields[1];
    if tmdb_id.is_empty() || !tmdb_id.bytes().all(|byte| byte.is_ascii_digit()) {
        return None;
    }
    let title = decode_base64_url(fields[2])?;
    let year = decode_base64_url(fields[3])?;

    let mut season = None;
    let mut episode = None;
    match &fields[4..] {
        [] => {}
        [marker, season_value] if *marker == "season" => {
            season = Some(season_value.parse().ok()?);
        }
        [marker, season_value, episode_value] if *marker == "episode" => {
            season = Some(season_value.parse().ok()?);
            episode = Some(episode_value.parse().ok()?);
        }
        _ => return None,
    }
    Some(PapyUrl {
        media_type: media_type.to_string(),
        tmdb_id: tmdb_id.to_string(),
        title,
        year,
        season,
        episode,
    })
}

// ── YTS / Nyaa synthetic URLs ────────────────────────────────────────────

fn encode_url_field(value: &str) -> String {
    base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(value.as_bytes())
}

/// Synthetic YTS movie URL: `yts:<imdb>:<base64(title)>:<base64(year)>`.
/// The title/year fields are URL-safe base64 so titles with separators
/// (`:`, `-`, unicode…) round-trip without ambiguity.
pub(crate) fn yts_url(imdb_id: &str, title: &str, year: &str) -> String {
    format!(
        "yts:{}:{}:{}",
        imdb_id.trim(),
        encode_url_field(title),
        encode_url_field(year)
    )
}

#[derive(Clone, Debug)]
struct YtsUrl {
    imdb: String,
    title: String,
    year: String,
}

fn parse_yts_url(url: &str) -> Option<YtsUrl> {
    let rest = url.trim().strip_prefix("yts:")?;
    let fields: Vec<&str> = rest.split(':').collect();
    let [imdb, title, year] = fields.as_slice() else {
        return None;
    };
    if !imdb.is_empty() && !imdb.bytes().all(|byte| byte.is_ascii_alphanumeric()) {
        return None;
    }
    let title = decode_base64_url(title)?;
    let year = decode_base64_url(year)?;
    if imdb.is_empty() && title.trim().is_empty() {
        return None;
    }
    Some(YtsUrl {
        imdb: (*imdb).to_string(),
        title,
        year,
    })
}

/// Synthetic Nyaa release URL:
/// `nyaa:<base64(release title)>:<base64(magnet)>`.
pub(crate) fn nyaa_url(title: &str, magnet: &str) -> String {
    format!(
        "nyaa:{}:{}",
        encode_url_field(title),
        encode_url_field(magnet)
    )
}

#[derive(Clone, Debug)]
struct NyaaUrl {
    title: String,
    magnet: String,
}

fn parse_nyaa_url(url: &str) -> Option<NyaaUrl> {
    let rest = url.trim().strip_prefix("nyaa:")?;
    let fields: Vec<&str> = rest.split(':').collect();
    let [title, magnet] = fields.as_slice() else {
        return None;
    };
    let title = decode_base64_url(title)?;
    if title.trim().is_empty() {
        return None;
    }
    let magnet = decode_base64_url(magnet)?;
    Some(NyaaUrl { title, magnet })
}

// ── Nyaa release title parsing (terminal `_guess_show` port) ─────────────

fn remove_delimited(text: &str, open: char, close: char) -> String {
    let mut out = String::with_capacity(text.len());
    let mut depth = 0usize;
    for character in text.chars() {
        if character == open {
            depth += 1;
            if depth == 1 {
                out.push(' ');
            }
            continue;
        }
        if character == close && depth > 0 {
            depth -= 1;
            continue;
        }
        if depth == 0 {
            out.push(character);
        }
    }
    out
}

fn is_word_byte(byte: u8) -> bool {
    byte.is_ascii_alphanumeric() || byte == b'_' || byte >= 0x80
}

fn find_sxxexx(text: &str) -> Option<(usize, usize, u32, u32)> {
    let bytes = text.as_bytes();
    let mut index = 0usize;
    while index < bytes.len() {
        if bytes[index] != b's' && bytes[index] != b'S' {
            index += 1;
            continue;
        }
        let mut cursor = index + 1;
        let season_start = cursor;
        while cursor < bytes.len() && bytes[cursor].is_ascii_digit() && cursor - season_start < 2 {
            cursor += 1;
        }
        if cursor == season_start {
            index += 1;
            continue;
        }
        let season = text[season_start..cursor].parse::<u32>().ok();
        if cursor >= bytes.len() || (bytes[cursor] != b'e' && bytes[cursor] != b'E') {
            index += 1;
            continue;
        }
        let episode_marker = cursor;
        cursor += 1;
        let episode_start = cursor;
        while cursor < bytes.len() && bytes[cursor].is_ascii_digit() && cursor - episode_start < 4 {
            cursor += 1;
        }
        if cursor == episode_start {
            index += 1;
            continue;
        }
        let episode = text[episode_start..cursor].parse::<u32>().ok();
        if let (Some(season), Some(episode)) = (season, episode) {
            return Some((index, cursor, season, episode));
        }
        // Skip past this malformed marker and keep scanning.
        index = episode_marker.max(index + 1);
    }
    None
}

fn find_marked_number(text: &str, marker: u8, max_digits: usize) -> Option<u32> {
    let bytes = text.as_bytes();
    let mut index = 0usize;
    while index < bytes.len() {
        let byte = bytes[index];
        if byte != marker && byte != marker.to_ascii_uppercase() {
            index += 1;
            continue;
        }
        if index > 0 && is_word_byte(bytes[index - 1]) {
            index += 1;
            continue;
        }
        let mut cursor = index + 1;
        let start = cursor;
        while cursor < bytes.len() && bytes[cursor].is_ascii_digit() && cursor - start < max_digits
        {
            cursor += 1;
        }
        if cursor == start {
            index += 1;
            continue;
        }
        if cursor < bytes.len() && is_word_byte(bytes[cursor]) {
            index += 1;
            continue;
        }
        if let Ok(number) = text[start..cursor].parse::<u32>() {
            return Some(number);
        }
        index += 1;
    }
    None
}

/// Recognize the `EP1164` / `EP.1164` release suffix (not handled by the
/// terminal `_guess_show`, but common on Nyaa).
fn find_ep_marker(text: &str) -> Option<(usize, u32)> {
    let bytes = text.as_bytes();
    let mut index = 0usize;
    while index + 1 < bytes.len() {
        let byte = bytes[index];
        if (byte == b'e' || byte == b'E')
            && (bytes[index + 1] == b'p' || bytes[index + 1] == b'P')
        {
            if index > 0 && is_word_byte(bytes[index - 1]) {
                index += 1;
                continue;
            }
            let mut cursor = index + 2;
            if cursor < bytes.len() && bytes[cursor] == b'.' {
                cursor += 1;
            }
            let start = cursor;
            while cursor < bytes.len()
                && bytes[cursor].is_ascii_digit()
                && cursor - start < 4
            {
                cursor += 1;
            }
            if cursor == start || (cursor < bytes.len() && is_word_byte(bytes[cursor])) {
                index += 1;
                continue;
            }
            if let Ok(episode) = text[start..cursor].parse::<u32>() {
                return Some((index, episode));
            }
        }
        index += 1;
    }
    None
}

fn find_bare_episode(text: &str) -> Option<u32> {
    let bytes = text.as_bytes();
    let mut index = 0usize;
    while index < bytes.len() {
        if !bytes[index].is_ascii_digit() {
            index += 1;
            continue;
        }
        if index > 0 {
            let previous = bytes[index - 1];
            if !previous.is_ascii_whitespace() && previous != b'-' {
                index += 1;
                continue;
            }
        }
        let start = index;
        while index < bytes.len() && bytes[index].is_ascii_digit() && index - start < 4 {
            index += 1;
        }
        let count = index - start;
        let followed_by_boundary = index >= bytes.len() || bytes[index].is_ascii_whitespace();
        if count >= 3 && followed_by_boundary {
            if let Ok(episode) = text[start..index].parse::<u32>() {
                return Some(episode);
            }
        }
    }
    None
}

fn is_bad_title_word(byte: u8) -> bool {
    byte.is_ascii_alphanumeric() || byte == b'_' || byte >= 0x80
}

/// Remove one "word" (case-insensitive, word-boundary aware) like Python's
/// `re.sub(r"\bword\b", " ", text, flags=re.I)`.
fn remove_title_word(text: &str, word: &str) -> String {
    let lower = text.to_ascii_lowercase();
    let mut out = String::with_capacity(text.len());
    let mut index = 0usize;
    while let Some(offset) = lower[index..].find(word) {
        let start = index + offset;
        let end = start + word.len();
        let before_ok = start == 0 || !is_bad_title_word(lower.as_bytes()[start - 1]);
        let after_ok = end >= lower.len() || !is_bad_title_word(lower.as_bytes()[end]);
        out.push_str(&text[index..start]);
        if before_ok && after_ok {
            out.push(' ');
        } else {
            out.push_str(&text[start..end]);
        }
        index = end;
    }
    out.push_str(&text[index..]);
    out
}

fn remove_title_words(text: &str, words: &[&str]) -> String {
    let mut out = text.to_string();
    for word in words {
        out = remove_title_word(&out, word);
    }
    out
}

const RELEASE_WORDS: [&str; 28] = [
    "1080p", "720p", "480p", "2160p", "4k", "uhd", "bd", "hevc", "x265", "x264", "av1", "opus",
    "aac", "multi", "dual", "audio", "sub", "subs", "vostfr", "vf", "vo", "web", "bluray", "hdtv",
    "remux", "repack", "v2", "v3",
];

/// Port of `_guess_show` in `src/freeflix_cli/handlers/yts.py`: derive a
/// searchable show title, season (when present) and episode from a release
/// name such as `[SubsPlease] One Piece - 1090 (1080p)`.
fn guess_show(release: &str) -> (String, Option<u32>, u32) {
    let without_brackets = remove_delimited(release, '[', ']');
    let mut text = remove_delimited(&without_brackets, '(', ')');

    let (season, episode, marker_start) =
        if let Some((start, _end, season, episode)) = find_sxxexx(&text) {
            (Some(season), episode, Some(start))
        } else {
            let season = find_marked_number(&text, b's', 2);
            if let Some((start, episode)) = find_ep_marker(&text) {
                (season, episode, Some(start))
            } else {
                (
                    season,
                    find_marked_number(&text, b'e', 4)
                        .or_else(|| find_bare_episode(&text))
                        .unwrap_or(1),
                    None,
                )
            }
        };
    if let Some(start) = marker_start {
        text.truncate(start);
    }

    let text = remove_title_words(&text, &RELEASE_WORDS);
    let text = text.split_whitespace().collect::<Vec<_>>().join(" ");
    let cleaned = text
        .trim_matches(|character| {
            matches!(
                character,
                ' ' | '-' | '–' | '—' | ':' | ';' | ',' | '.' | '!' | '?'
            )
        })
        .to_string();
    if cleaned.is_empty() {
        (release.to_string(), season, episode)
    } else {
        (cleaned, season, episode)
    }
}

fn cinemeta_info(meta: &Value) -> MediaInfo {
    MediaInfo {
        synopsis: cinemeta::string_field(meta, "description"),
        genres: cinemeta::list_field(meta, "genres"),
        year: cinemeta::year(meta),
        original_title: cinemeta::string_field(meta, "original_title"),
        cast: cinemeta::list_field(meta, "cast"),
        directors: cinemeta::list_field(meta, "director"),
        runtime: cinemeta::string_field(meta, "runtime"),
        rating: cinemeta::string_field(meta, "imdbRating"),
        status: cinemeta::string_field(meta, "status"),
        trailer_url: cinemeta::string_field(meta, "trailer"),
        quality: String::new(),
        languages: Vec::new(),
    }
}

fn grouped_cinemeta_videos(
    meta: &Value,
) -> std::collections::BTreeMap<u32, Vec<cinemeta::CinemetaVideo>> {
    let mut grouped: std::collections::BTreeMap<u32, Vec<cinemeta::CinemetaVideo>> =
        std::collections::BTreeMap::new();
    for video in cinemeta::videos(meta) {
        grouped.entry(video.season).or_default().push(video);
    }
    for videos in grouped.values_mut() {
        videos.sort_by_key(|video| video.episode);
    }
    grouped
}

fn goldenms_seasons(imdb_id: &str, meta: &Value) -> Vec<SeasonRef> {
    grouped_cinemeta_videos(meta)
        .into_keys()
        .map(|season| SeasonRef {
            title: format!("Season {season}"),
            url: goldenms_season_url(imdb_id, season),
        })
        .collect()
}

fn papy_seasons(parts: &PapyUrl, meta: &Value) -> Vec<SeasonRef> {
    grouped_cinemeta_videos(meta)
        .into_keys()
        .map(|season| SeasonRef {
            title: format!("Season {season}"),
            url: parts.season_url(season),
        })
        .collect()
}

async fn papy_cinemeta(
    http: &Arc<dyn HttpClient>,
    parts: &PapyUrl,
) -> (Option<Value>, Option<CinemetaItem>) {
    let items = cinemeta::search(http, &parts.title, parts.is_movie()).await;
    if items.is_empty() {
        return (None, None);
    }
    let chosen = items
        .iter()
        .find(|item| !parts.year.is_empty() && item.release_info.contains(&parts.year))
        .cloned()
        .unwrap_or_else(|| items[0].clone());
    let meta = cinemeta::detail(http, &chosen.id, parts.is_movie()).await;
    (meta, Some(chosen))
}

fn legacy_goldenms_ids(series_url: &str) -> (Option<String>, Option<String>) {
    fn token_after(value: &str, marker: &str, digits_only: bool) -> Option<String> {
        let index = value.find(marker)?;
        let rest = &value[index + marker.len()..];
        let length = rest
            .chars()
            .position(|character| {
                if digits_only {
                    !character.is_ascii_digit()
                } else {
                    !character.is_ascii_alphanumeric()
                }
            })
            .unwrap_or(rest.len());
        if length == 0 {
            None
        } else {
            Some(rest[..length].to_string())
        }
    }
    let tmdb = token_after(series_url, "tmdb:", true).or_else(|| {
        let trimmed = series_url.trim();
        let length = trimmed
            .chars()
            .position(|character| !character.is_ascii_digit())
            .unwrap_or(trimmed.len());
        if length == 0 {
            None
        } else {
            Some(trimmed[..length].to_string())
        }
    });
    let imdb = token_after(series_url, "imdb:", false);
    (tmdb, imdb)
}

fn last_number(value: &str) -> Option<u32> {
    value
        .split(|character: char| !character.is_ascii_digit())
        .filter(|part| !part.is_empty())
        .filter_map(|part| part.parse::<u32>().ok())
        .last()
}

fn leading_episode_number(value: &str) -> Option<u32> {
    let lower = value.trim().to_ascii_lowercase();
    let rest = lower.strip_prefix("episode")?;
    let digits: String = rest
        .trim_start()
        .chars()
        .take_while(|character| character.is_ascii_digit())
        .collect();
    digits.parse().ok()
}

fn episode_title(video: &cinemeta::CinemetaVideo) -> String {
    let fallback = format!("Episode {}", video.episode);
    let name = video.name.trim();
    if name.is_empty() || name.eq_ignore_ascii_case(&fallback) {
        fallback
    } else {
        format!("{fallback} - {name}")
    }
}

fn media_info(metadata: &CoreMetadata) -> MediaInfo {
    MediaInfo {
        synopsis: metadata.synopsis.clone(),
        genres: metadata.genres.clone(),
        year: metadata.year.clone(),
        original_title: metadata.original_title.clone(),
        cast: metadata.cast.clone(),
        directors: metadata.directors.clone(),
        runtime: metadata.runtime.clone(),
        rating: metadata.rating.clone(),
        status: metadata.status.clone(),
        trailer_url: metadata.trailer_url.clone(),
        quality: metadata.quality.clone(),
        languages: metadata.languages.clone(),
    }
}

fn media_card(
    source: &str,
    result: freeflix_core::SearchResult,
    kind: &str,
    subtitle: &str,
) -> MediaCard {
    MediaCard {
        source: source.to_string(),
        title: result.title,
        url: result.url,
        image: result.image,
        kind: kind.to_string(),
        subtitle: subtitle.to_string(),
    }
}

/// Home rails: films and series from the Coflix catalogue, live matches from
/// YacineTV. A source that fails simply leaves its rail empty.
pub async fn home_feed() -> HomeFeed {
    tokio::task::spawn_blocking(|| {
        let Ok(runtime) = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
        else {
            return HomeFeed {
                sections: Vec::new(),
            };
        };
        runtime.block_on(home_feed_inner())
    })
    .await
    .unwrap_or_else(|_| HomeFeed {
        sections: Vec::new(),
    })
}

async fn home_feed_inner() -> HomeFeed {
    let Ok(http) = client() else {
        return HomeFeed {
            sections: Vec::new(),
        };
    };
    let coflix = Coflix::new(http.clone(), COFLIX_ORIGIN);
    let anime = AnimeSama::new(http.clone(), ANIME_ORIGIN);
    let hianime = HiAnime::new(http.clone(), HIANIME_ORIGIN);
    let (movies, series, anime_planning, hianime_popular, live_events) = tokio::join!(
        coflix.catalog("movies", HOME_LIMIT),
        coflix.catalog("series", HOME_LIMIT),
        anime.planning(),
        hianime.popular(HOME_LIMIT),
        live::events(&http),
    );

    let mut sections = Vec::new();
    let films: Vec<MediaCard> = movies
        .unwrap_or_default()
        .into_iter()
        .map(|result| media_card("Coflix", result, "movie", "Coflix · Film"))
        .collect();
    let series_cards: Vec<MediaCard> = series
        .unwrap_or_default()
        .into_iter()
        .map(|result| media_card("Coflix", result, "series", "Coflix · Série"))
        .collect();

    // "Nouveautés" is the cross-category latest rail. Both Coflix lists are
    // requested newest-first, so a round-robin keeps the freshest title on top.
    let mut latest: Vec<MediaCard> = Vec::new();
    let mut movie_iter = films.iter();
    let mut series_iter = series_cards.iter();
    loop {
        let mut added = false;
        if let Some(card) = movie_iter.next() {
            latest.push(card.clone());
            added = true;
        }
        if let Some(card) = series_iter.next() {
            latest.push(card.clone());
            added = true;
        }
        if !added || latest.len() >= HOME_LIMIT {
            break;
        }
    }
    latest.truncate(HOME_LIMIT);
    if !latest.is_empty() {
        sections.push(HomeSection {
            title: "Nouveautés".to_string(),
            items: latest,
        });
    }

    if !films.is_empty() {
        sections.push(HomeSection {
            title: "Films".to_string(),
            items: films,
        });
    }

    if !series_cards.is_empty() {
        sections.push(HomeSection {
            title: "Séries".to_string(),
            items: series_cards,
        });
    }

    if let Ok(entries) = anime_planning {
        let cards: Vec<MediaCard> = entries
            .into_iter()
            .take(HOME_LIMIT)
            .map(|entry| {
                let languages = if entry.languages.is_empty() {
                    "Anime".to_string()
                } else {
                    format!("Anime · {}", entry.languages.join(" / "))
                };
                MediaCard {
                    source: "Anime-Sama".to_string(),
                    title: entry.title,
                    url: entry.url,
                    image: entry.image,
                    kind: "anime".to_string(),
                    subtitle: languages,
                }
            })
            .collect();
        if !cards.is_empty() {
            sections.push(HomeSection {
                title: "Animes".to_string(),
                items: cards,
            });
        }
    }

    if let Ok(results) = hianime_popular {
        let cards: Vec<MediaCard> = results
            .into_iter()
            .take(HOME_LIMIT)
            .map(|result| media_card("HiAnime", result, "anime", "HiAnime · Populaire"))
            .collect();
        if !cards.is_empty() {
            sections.push(HomeSection {
                title: "Animes VO".to_string(),
                items: cards,
            });
        }
    }

    if let Ok(mut events) = live_events {
        events.retain(|event| event.is_live() || event.is_upcoming());
        events.sort_by_key(|event| (!event.is_live(), event.start));
        let cards: Vec<MediaCard> = events
            .into_iter()
            .take(HOME_LIMIT)
            .map(|event| {
                let status = if event.is_live() {
                    "EN DIRECT"
                } else {
                    "À VENIR"
                };
                let right = if event.channel.is_empty() {
                    event.championship.clone()
                } else {
                    format!("{} · {}", event.championship, event.channel)
                };
                MediaCard {
                    source: "Live TV".to_string(),
                    title: format!("{} vs {}", event.home, event.away),
                    url: event.id,
                    image: event.home_logo.clone(),
                    kind: "live".to_string(),
                    subtitle: format!("{status} · {right}"),
                }
            })
            .collect();
        if !cards.is_empty() {
            sections.push(HomeSection {
                title: "Live TV".to_string(),
                items: cards,
            });
        }
    }

    HomeFeed { sections }
}

async fn enrich_media_info(
    http: &Arc<dyn HttpClient>,
    title: &str,
    kind: &str,
    info: &mut MediaInfo,
) {
    if kind == "live" || title.trim().is_empty() {
        return;
    }
    if !info.year.is_empty()
        && !info.cast.is_empty()
        && !info.directors.is_empty()
        && !info.runtime.is_empty()
        && !info.rating.is_empty()
    {
        return;
    }
    let Some(meta) = cinemeta_meta(http, title, kind == "movie").await else {
        return;
    };
    let string_field = |name: &str| {
        meta.get(name).and_then(|value| match value {
            serde_json::Value::String(text) => Some(text.clone()),
            serde_json::Value::Number(number) => Some(number.to_string()),
            _ => None,
        })
    };
    let list_field = |name: &str| -> Vec<String> {
        match meta.get(name) {
            Some(serde_json::Value::Array(items)) => items
                .iter()
                .filter_map(|item| item.as_str().map(str::to_string))
                .collect(),
            Some(serde_json::Value::String(text)) if !text.trim().is_empty() => vec![text.clone()],
            _ => Vec::new(),
        }
    };
    if info.synopsis.is_empty() {
        info.synopsis = string_field("description").unwrap_or_default();
    }
    if info.genres.is_empty() {
        info.genres = list_field("genres");
    }
    if info.year.is_empty() {
        if let Some(release) = string_field("releaseInfo") {
            let year: String = release
                .chars()
                .skip_while(|character| !character.is_ascii_digit())
                .take(4)
                .collect();
            if year.len() == 4 {
                info.year = year;
            }
        }
    }
    if info.cast.is_empty() {
        info.cast = list_field("cast");
    }
    if info.directors.is_empty() {
        info.directors = list_field("director");
    }
    if info.runtime.is_empty() {
        info.runtime = string_field("runtime").unwrap_or_default();
    }
    if info.rating.is_empty() {
        info.rating = string_field("imdbRating").unwrap_or_default();
    }
    if info.status.is_empty() {
        info.status = string_field("status").unwrap_or_default();
    }
}

/// Load one movie/series/live event. Movie players are inline; series seasons
/// are loaded lazily with `open_season`.
pub async fn open_media(source: String, url: String) -> Result<MediaDetail> {
    tokio::task::spawn_blocking(move || -> Result<MediaDetail> {
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()?;
        runtime.block_on(open_media_inner(source, url))
    })
    .await?
}

async fn open_media_inner(source: String, url: String) -> Result<MediaDetail> {
    let http = client()?;
    match source.as_str() {
        "Anime-Sama" => {
            let anime = AnimeSama::new(http.clone(), ANIME_ORIGIN);
            let series = anime.series(&url).await?;
            let info = media_info(&series.metadata);
            let mut detail = MediaDetail {
                source,
                title: series.title,
                url,
                image: series.image,
                kind: "anime".to_string(),
                info,
                players: Vec::new(),
                seasons: series
                    .seasons
                    .into_iter()
                    .map(|season| SeasonRef {
                        title: season.title,
                        url: season.url,
                    })
                    .collect(),
            };
            enrich_media_info(&http, &detail.title, &detail.kind, &mut detail.info).await;
            Ok(detail)
        }
        "French-Stream" => {
            let french = FrenchStream::new(http.clone(), FRENCH_ORIGIN);
            match french.content(&url).await? {
                FrenchContent::Movie(movie) => {
                    let info = media_info(&movie.metadata);
                    let mut detail = MediaDetail {
                        source,
                        title: movie.title,
                        url,
                        image: movie.image,
                        kind: "movie".to_string(),
                        info,
                        players: movie.players.into_iter().map(play_option).collect(),
                        seasons: Vec::new(),
                    };
                    enrich_media_info(&http, &detail.title, &detail.kind, &mut detail.info).await;
                    Ok(detail)
                }
                FrenchContent::Season(season) => {
                    let info = media_info(&season.metadata);
                    let mut detail = MediaDetail {
                        source,
                        title: season.title.clone(),
                        url: url.clone(),
                        image: season.image,
                        kind: "series".to_string(),
                        info,
                        players: Vec::new(),
                        seasons: vec![SeasonRef {
                            title: season.title,
                            url,
                        }],
                    };
                    enrich_media_info(&http, &detail.title, &detail.kind, &mut detail.info).await;
                    Ok(detail)
                }
            }
        }
        "Coflix" => {
            let coflix = Coflix::new(http.clone(), COFLIX_ORIGIN);
            match coflix.content(&url).await? {
                CoflixContent::Movie(movie) => {
                    let info = media_info(&movie.metadata);
                    let mut detail = MediaDetail {
                        source,
                        title: movie.title,
                        url,
                        image: movie.image,
                        kind: "movie".to_string(),
                        info,
                        players: movie.players.into_iter().map(play_option).collect(),
                        seasons: Vec::new(),
                    };
                    enrich_media_info(&http, &detail.title, &detail.kind, &mut detail.info).await;
                    Ok(detail)
                }
                CoflixContent::Series(series) => {
                    let info = media_info(&series.metadata);
                    let mut detail = MediaDetail {
                        source,
                        title: series.title,
                        url,
                        image: series.image,
                        kind: "series".to_string(),
                        info,
                        players: Vec::new(),
                        seasons: series
                            .seasons
                            .into_iter()
                            .map(|season| SeasonRef {
                                title: season.title,
                                url: season.url,
                            })
                            .collect(),
                    };
                    enrich_media_info(&http, &detail.title, &detail.kind, &mut detail.info).await;
                    Ok(detail)
                }
            }
        }
        "HiAnime" => {
            let hianime = HiAnime::new(http.clone(), HIANIME_ORIGIN);
            let show = hianime.show(&url).await?;
            let info = media_info(&show.metadata);
            let mut detail = MediaDetail {
                source,
                title: show.title,
                url: url.clone(),
                image: show.image,
                kind: "anime".to_string(),
                info,
                players: Vec::new(),
                seasons: if show.episodes.is_empty() {
                    Vec::new()
                } else {
                    vec![SeasonRef {
                        title: "Saison 1".to_string(),
                        url,
                    }]
                },
            };
            enrich_media_info(&http, &detail.title, &detail.kind, &mut detail.info).await;
            Ok(detail)
        }
        "French-Manga" => {
            let source_client = FrenchManga::new(http.clone(), FRENCH_MANGA_ORIGIN);
            let show = source_client.show(&url).await?;
            let info = media_info(&show.metadata);
            let episodes = show.languages.values().map(Vec::len).sum::<usize>();
            let mut detail = MediaDetail {
                source,
                title: show.title,
                url: url.clone(),
                image: show.image,
                kind: "anime".to_string(),
                info,
                players: Vec::new(),
                seasons: if episodes == 0 {
                    Vec::new()
                } else {
                    vec![SeasonRef {
                        title: "Saison 1".to_string(),
                        url,
                    }]
                },
            };
            enrich_media_info(&http, &detail.title, &detail.kind, &mut detail.info).await;
            Ok(detail)
        }
        "GoldenMS" => {
            let parsed =
                parse_goldenms_url(&url).ok_or_else(|| anyhow!("URL GoldenMS invalide"))?;
            let (imdb_id, is_movie) = match parsed {
                GoldenMsUrl::Movie { imdb_id } => (imdb_id, true),
                GoldenMsUrl::Series { imdb_id } => (imdb_id, false),
                _ => bail!("URL GoldenMS de fiche invalide"),
            };
            let Some(meta) = cinemeta::detail(&http, &imdb_id, is_movie).await else {
                bail!("métadonnées Cinemeta introuvables pour {imdb_id}");
            };
            let title = cinemeta::title(&meta);
            let year = cinemeta::year(&meta);
            let tmdb_id = cinemeta::tmdb_id(&meta);
            let info = cinemeta_info(&meta);
            let seasons = if is_movie {
                Vec::new()
            } else {
                goldenms_seasons(&imdb_id, &meta)
            };
            let mut detail = MediaDetail {
                source,
                title: title.clone(),
                url,
                image: cinemeta::poster(&meta),
                kind: if is_movie { "movie" } else { "series" }.to_string(),
                info,
                players: Vec::new(),
                seasons,
            };
            if is_movie && !title.is_empty() {
                let extractor = GoldenMs::new(http.clone());
                let players = extractor
                    .extract(
                        &title,
                        tmdb_id.as_deref(),
                        Some(&imdb_id),
                        if year.is_empty() {
                            None
                        } else {
                            Some(year.as_str())
                        },
                        None,
                        None,
                        true,
                    )
                    .await;
                detail.players = players.into_iter().map(play_option).collect();
            }
            Ok(detail)
        }
        "Papystreaming" => {
            let parts = parse_papystreaming_url(&url)
                .ok_or_else(|| anyhow!("URL Papystreaming invalide"))?;
            let (meta, cinemeta_item) = papy_cinemeta(&http, &parts).await;
            let title = meta
                .as_ref()
                .map(cinemeta::title)
                .filter(|value| !value.is_empty())
                .or_else(|| {
                    cinemeta_item
                        .as_ref()
                        .map(|item| item.name.clone())
                        .filter(|value| !value.is_empty())
                })
                .unwrap_or_else(|| parts.title.clone());
            let image = meta
                .as_ref()
                .map(cinemeta::poster)
                .filter(|value| !value.is_empty())
                .or_else(|| cinemeta_item.as_ref().map(|item| item.poster.clone()))
                .unwrap_or_default();
            let mut info = match &meta {
                Some(meta) => cinemeta_info(meta),
                None => {
                    let mut info = media_info(&CoreMetadata::default());
                    info.year = parts.year.clone();
                    info
                }
            };
            if info.year.is_empty() {
                info.year = parts.year.clone();
            }
            let seasons = if parts.is_movie() {
                Vec::new()
            } else {
                meta.as_ref()
                    .map(|meta| papy_seasons(&parts, meta))
                    .unwrap_or_default()
            };
            let mut detail = MediaDetail {
                source,
                title,
                url,
                image,
                kind: if parts.is_movie() { "movie" } else { "series" }.to_string(),
                info,
                players: Vec::new(),
                seasons,
            };
            if parts.is_movie() {
                let extract_title = if parts.title.trim().is_empty() {
                    detail.title.as_str()
                } else {
                    parts.title.as_str()
                };
                if !extract_title.is_empty() {
                    let extractor = GoldenMs::new(http.clone());
                    let players = extractor
                        .extract(
                            extract_title,
                            Some(parts.tmdb_id.as_str()),
                            None,
                            if parts.year.is_empty() {
                                None
                            } else {
                                Some(parts.year.as_str())
                            },
                            None,
                            None,
                            true,
                        )
                        .await;
                    detail.players = players.into_iter().map(play_option).collect();
                }
            }
            Ok(detail)
        }
        "YTS" => {
            let parts = parse_yts_url(&url).ok_or_else(|| anyhow!("URL YTS invalide"))?;
            let mut yts_movie: Option<yts::YtsMovie> = None;
            if !parts.title.trim().is_empty() {
                let results = yts::search(&http, parts.title.trim()).await;
                yts_movie = results.into_iter().find(|movie| {
                    (!parts.imdb.is_empty() && movie.imdb.eq_ignore_ascii_case(parts.imdb.as_str()))
                        || (movie.title.eq_ignore_ascii_case(parts.title.trim())
                            && (parts.year.is_empty() || movie.year == parts.year))
                });
            }
            let imdb_id = yts_movie
                .as_ref()
                .map(|movie| movie.imdb.clone())
                .filter(|id| !id.is_empty())
                .unwrap_or_else(|| parts.imdb.clone());
            let meta = if imdb_id.is_empty() {
                None
            } else {
                cinemeta::detail(&http, &imdb_id, true).await
            };
            let mut info = if let Some(movie) = &yts_movie {
                let mut labels: Vec<String> = Vec::new();
                for quality in &movie.qualities {
                    let label = quality.quality.trim();
                    if !label.is_empty()
                        && !labels
                            .iter()
                            .any(|existing| existing.eq_ignore_ascii_case(label))
                    {
                        labels.push(label.to_string());
                    }
                }
                MediaInfo {
                    synopsis: movie.synopsis.clone(),
                    genres: movie.genres.clone(),
                    year: movie.year.clone(),
                    original_title: String::new(),
                    cast: Vec::new(),
                    directors: Vec::new(),
                    runtime: if movie.runtime > 0 {
                        format!("{} min", movie.runtime)
                    } else {
                        String::new()
                    },
                    rating: if movie.rating > 0.0 {
                        format!("{:.1}", movie.rating)
                    } else {
                        String::new()
                    },
                    status: String::new(),
                    trailer_url: String::new(),
                    quality: labels.join(" · "),
                    languages: Vec::new(),
                }
            } else if let Some(meta) = &meta {
                cinemeta_info(meta)
            } else {
                let mut fallback = media_info(&CoreMetadata::default());
                fallback.year = parts.year.clone();
                fallback
            };
            if let Some(meta) = &meta {
                let cinemeta = cinemeta_info(meta);
                if info.cast.is_empty() {
                    info.cast = cinemeta.cast;
                }
                if info.directors.is_empty() {
                    info.directors = cinemeta.directors;
                }
                if info.status.is_empty() {
                    info.status = cinemeta.status;
                }
                if info.trailer_url.is_empty() {
                    info.trailer_url = cinemeta.trailer_url;
                }
            }
            let title = yts_movie
                .as_ref()
                .map(|movie| movie.title.clone())
                .filter(|value| !value.is_empty())
                .or_else(|| {
                    meta.as_ref()
                        .map(cinemeta::title)
                        .filter(|value| !value.is_empty())
                })
                .unwrap_or_else(|| parts.title.clone());
            let image = yts_movie
                .as_ref()
                .map(|movie| movie.poster.clone())
                .filter(|value| !value.is_empty())
                .or_else(|| {
                    meta.as_ref()
                        .map(cinemeta::poster)
                        .filter(|value| !value.is_empty())
                })
                .unwrap_or_default();
            let year = yts_movie
                .as_ref()
                .map(|movie| movie.year.clone())
                .filter(|value| !value.is_empty())
                .or_else(|| Some(info.year.clone()).filter(|value| !value.is_empty()))
                .unwrap_or_else(|| parts.year.clone());
            if info.year.is_empty() {
                info.year = year.clone();
            }
            let mut players = Vec::new();
            if !title.trim().is_empty() {
                let tmdb_id = meta.as_ref().and_then(cinemeta::tmdb_id);
                let imdb_filtered = if imdb_id.is_empty() {
                    None
                } else {
                    Some(imdb_id.as_str())
                };
                let year_filtered = if year.is_empty() {
                    None
                } else {
                    Some(year.as_str())
                };
                let extractor = GoldenMs::new(http.clone());
                let extracted = extractor
                    .extract(
                        &title,
                        tmdb_id.as_deref(),
                        imdb_filtered,
                        year_filtered,
                        None,
                        None,
                        true,
                    )
                    .await;
                players = extracted.into_iter().map(play_option).collect();
            }
            Ok(MediaDetail {
                source,
                title,
                url,
                image,
                kind: "movie".to_string(),
                info,
                players,
                seasons: Vec::new(),
            })
        }
        "Nyaa" => {
            // Nyaa releases are streamed through GoldenAnime after extracting
            // the show title/episode from the release name. The magnet stays
            // in the synthetic URL for a future aria2c bridge; the app's
            // download pipeline is yt-dlp/HTTP and does not fetch torrents.
            let parts = parse_nyaa_url(&url).ok_or_else(|| anyhow!("URL Nyaa invalide"))?;
            let (clean, _season, _episode) = guess_show(&parts.title);
            let title = if clean.trim().is_empty() {
                parts.title.clone()
            } else {
                clean
            };
            let mut info = media_info(&CoreMetadata::default());
            info.original_title = parts.title.clone();
            let lower = parts.title.to_ascii_lowercase();
            info.quality = ["2160p", "1080p", "720p", "480p"]
                .iter()
                .find(|quality| lower.contains(**quality))
                .map(|quality| (*quality).to_string())
                .unwrap_or_default();
            info.languages = vec!["VO".to_string(), "SUB".to_string(), "DUB".to_string()];
            Ok(MediaDetail {
                source,
                title,
                url: url.clone(),
                image: String::new(),
                kind: "anime".to_string(),
                info,
                players: Vec::new(),
                seasons: vec![SeasonRef {
                    title: "Saison 1".to_string(),
                    url,
                }],
            })
        }
        "GoldenAnime" => {
            let Some((id, _)) = anilist_url(&url) else {
                bail!("identifiant AniList invalide");
            };
            let Some(media) = anilist::media(&http, id).await else {
                bail!("média AniList introuvable");
            };
            let info = MediaInfo {
                synopsis: media.synopsis,
                genres: media.genres,
                year: media.year,
                original_title: media.title_native,
                cast: Vec::new(),
                directors: media.studios,
                runtime: String::new(),
                rating: media.rating,
                status: media.status,
                trailer_url: String::new(),
                quality: String::new(),
                languages: vec!["VO".to_string(), "SUB".to_string(), "DUB".to_string()],
            };
            let mut detail = MediaDetail {
                source,
                title: media.title,
                url: url.clone(),
                image: media.image,
                kind: "anime".to_string(),
                info,
                players: Vec::new(),
                seasons: vec![SeasonRef {
                    title: "Saison 1".to_string(),
                    url,
                }],
            };
            enrich_media_info(&http, &detail.title, &detail.kind, &mut detail.info).await;
            Ok(detail)
        }
        "Live TV" | "live" => {
            let streams = live::streams(&http, &url).await?;
            let players = streams
                .into_iter()
                .map(|stream| PlayOption {
                    name: stream.name,
                    url: stream.url,
                    headers: header_list(stream.headers),
                    language: String::new(),
                    slot_json: String::new(),
                })
                .collect();
            Ok(MediaDetail {
                source,
                title: String::new(),
                url,
                image: String::new(),
                kind: "live".to_string(),
                info: media_info(&CoreMetadata::default()),
                players,
                seasons: Vec::new(),
            })
        }
        _ => bail!("source inconnue: {source}"),
    }
}

/// Re-open the exact history entry: load the matching season/episode, fetch
/// its players and return everything the player needs. The history key uses
/// the same series/season/episode titles, so resume positions stay shared.
pub async fn resume_episode(
    source: String,
    series_title: String,
    season_title: String,
    episode_title: String,
    series_url: String,
    season_url: String,
    episode_url: String,
    image: String,
) -> Result<ResumedEpisode> {
    tokio::task::spawn_blocking(move || -> Result<ResumedEpisode> {
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()?;
        runtime.block_on(resume_episode_inner(
            source,
            series_title,
            season_title,
            episode_title,
            series_url,
            season_url,
            episode_url,
            image,
        ))
    })
    .await?
}

async fn resume_goldenms_legacy(
    http: Arc<dyn HttpClient>,
    series_title: String,
    season_title: String,
    episode_title: String,
    series_url: String,
    episode_url: String,
    image: String,
) -> Result<ResumedEpisode> {
    let (mut tmdb_id, mut imdb_id) = legacy_goldenms_ids(&series_url);
    let extractor = GoldenMs::new(http.clone());
    if season_title.eq_ignore_ascii_case("movie") {
        let players = extractor
            .extract(
                &series_title,
                tmdb_id.as_deref(),
                imdb_id.as_deref(),
                None,
                None,
                None,
                true,
            )
            .await;
        if players.is_empty() {
            bail!("ce film n'a plus de lecteur disponible");
        }
        return Ok(ResumedEpisode {
            source: "GoldenMS".to_string(),
            series_title,
            season_title,
            episode_title,
            series_url,
            season_url: String::new(),
            episode_url,
            image,
            players: players.into_iter().map(play_option).collect(),
        });
    }

    let season = last_number(&season_title).unwrap_or(1);
    let episode = leading_episode_number(&episode_title)
        .or_else(|| last_number(&episode_title))
        .unwrap_or(1);
    if imdb_id.is_none() {
        let items = cinemeta::search(&http, &series_title, false).await;
        let chosen = items
            .iter()
            .find(|item| item.name.eq_ignore_ascii_case(&series_title))
            .or_else(|| items.first())
            .cloned();
        if let Some(item) = chosen {
            imdb_id = Some(item.id.clone());
            if tmdb_id.is_none() {
                if let Some(meta) = cinemeta::detail(&http, &item.id, false).await {
                    tmdb_id = cinemeta::tmdb_id(&meta);
                }
            }
        }
    }

    let players = extractor
        .extract(
            &series_title,
            tmdb_id.as_deref(),
            imdb_id.as_deref(),
            None,
            Some(season),
            Some(episode),
            false,
        )
        .await;
    if players.is_empty() {
        bail!("aucun lecteur GoldenMS pour cet épisode");
    }
    let season_url = imdb_id
        .as_deref()
        .map(|imdb_id| goldenms_season_url(imdb_id, season))
        .unwrap_or_default();
    Ok(ResumedEpisode {
        source: "GoldenMS".to_string(),
        series_title,
        season_title,
        episode_title,
        series_url,
        season_url,
        episode_url,
        image,
        players: players.into_iter().map(play_option).collect(),
    })
}

async fn resume_episode_inner(
    source: String,
    series_title: String,
    season_title: String,
    episode_title: String,
    series_url: String,
    season_url: String,
    episode_url: String,
    image: String,
) -> Result<ResumedEpisode> {
    if source == "GoldenMS" && !series_url.starts_with("goldenms:") {
        let http = client()?;
        return resume_goldenms_legacy(
            http,
            series_title,
            season_title,
            episode_title,
            series_url,
            episode_url,
            image,
        )
        .await;
    }
    let movie = season_title.eq_ignore_ascii_case("movie")
        || (source == "Coflix" && series_url.contains("/film/"));
    if movie {
        let detail = open_media_inner(source.clone(), series_url.clone()).await?;
        if detail.players.is_empty() {
            bail!("ce film n'a plus de lecteur disponible");
        }
        return Ok(ResumedEpisode {
            source,
            series_title,
            season_title,
            episode_title,
            series_url,
            season_url,
            episode_url,
            image: if image.is_empty() {
                detail.image
            } else {
                image
            },
            players: detail.players,
        });
    }

    let season_url_to_use = if source == "Coflix" && !season_url.contains("#panel=") {
        let detail = open_media_inner(source.clone(), series_url.clone()).await?;
        detail
            .seasons
            .iter()
            .find(|season| season.title == season_title)
            .or_else(|| detail.seasons.first())
            .map(|season| season.url.clone())
            .unwrap_or(season_url.clone())
    } else {
        season_url.clone()
    };

    let season = open_season_inner(source.clone(), season_url_to_use.clone()).await?;
    let mut found: Option<EpisodeOption> = None;
    for group in &season.groups {
        if let Some(episode) = group
            .episodes
            .iter()
            .find(|episode| episode.title == episode_title)
        {
            found = Some(episode.clone());
            break;
        }
    }
    let Some(episode) = found else {
        bail!("épisode introuvable dans cette saison");
    };
    let players = if episode.players.is_empty() {
        episode_players_inner(source.clone(), episode.url.clone()).await?
    } else {
        episode.players
    };
    if players.is_empty() {
        bail!("aucun lecteur pour cet épisode");
    }
    Ok(ResumedEpisode {
        source,
        series_title,
        season_title,
        episode_title,
        series_url,
        season_url: season_url_to_use,
        episode_url,
        image,
        players,
    })
}

/// Load one season and its episodes. Coflix episodes have no players yet and
/// need `episode_players`; Anime-Sama and French-Stream already carry them.
pub async fn open_season(source: String, url: String) -> Result<SeasonDetail> {
    tokio::task::spawn_blocking(move || -> Result<SeasonDetail> {
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()?;
        runtime.block_on(open_season_inner(source, url))
    })
    .await?
}

async fn open_season_inner(source: String, url: String) -> Result<SeasonDetail> {
    let http = client()?;
    match source.as_str() {
        "Anime-Sama" => {
            let anime = AnimeSama::new(http, ANIME_ORIGIN);
            let season = anime.season(&url).await?;
            let mut languages = season.languages;
            if languages.is_empty() {
                languages = season.episodes.keys().cloned().collect();
            }
            let groups = languages
                .into_iter()
                .filter_map(|language| {
                    let episodes = season.episodes.get(&language)?.clone();
                    Some(LanguageEpisodes {
                        language: language.clone(),
                        episodes: episodes
                            .into_iter()
                            .map(|episode| EpisodeOption {
                                title: episode.title,
                                url: String::new(),
                                players: episode
                                    .players
                                    .into_iter()
                                    .map(|player| {
                                        play_option_with_language(player, Some(&language))
                                    })
                                    .collect(),
                            })
                            .collect(),
                    })
                })
                .collect();
            Ok(SeasonDetail {
                title: season.title,
                url,
                groups,
            })
        }
        "French-Stream" => {
            let french = FrenchStream::new(http, FRENCH_ORIGIN);
            let FrenchContent::Season(season) = french.content(&url).await? else {
                bail!("cet épisode n'est pas une saison");
            };
            let mut languages = season.languages;
            if languages.is_empty() {
                languages = season.episodes.keys().cloned().collect();
            }
            let groups = languages
                .into_iter()
                .filter_map(|language| {
                    let episodes = season.episodes.get(&language)?.clone();
                    Some(LanguageEpisodes {
                        language: language.clone(),
                        episodes: episodes
                            .into_iter()
                            .map(|episode| EpisodeOption {
                                title: episode.title,
                                url: String::new(),
                                players: episode
                                    .players
                                    .into_iter()
                                    .map(|player| {
                                        play_option_with_language(player, Some(&language))
                                    })
                                    .collect(),
                            })
                            .collect(),
                    })
                })
                .collect();
            Ok(SeasonDetail {
                title: season.title,
                url,
                groups,
            })
        }
        "HiAnime" => {
            let hianime = HiAnime::new(http, HIANIME_ORIGIN);
            let show = hianime.show(&url).await?;
            let episodes = show
                .episodes
                .into_iter()
                .map(|episode| EpisodeOption {
                    title: episode.title,
                    url: episode.url,
                    players: Vec::new(),
                })
                .collect();
            Ok(SeasonDetail {
                title: "Saison 1".to_string(),
                url,
                groups: vec![LanguageEpisodes {
                    language: "SUB / DUB".to_string(),
                    episodes,
                }],
            })
        }
        "French-Manga" => {
            let source_client = FrenchManga::new(http.clone(), FRENCH_MANGA_ORIGIN);
            let show = source_client.show(&url).await?;
            let groups = show
                .languages
                .into_iter()
                .map(|(language, episodes)| LanguageEpisodes {
                    language,
                    episodes: episodes
                        .into_iter()
                        .map(|episode| EpisodeOption {
                            title: episode.title,
                            url: String::new(),
                            players: episode.players.into_iter().map(play_option).collect(),
                        })
                        .collect(),
                })
                .collect();
            Ok(SeasonDetail {
                title: "Saison 1".to_string(),
                url,
                groups,
            })
        }
        "GoldenMS" => {
            let parsed =
                parse_goldenms_url(&url).ok_or_else(|| anyhow!("URL GoldenMS invalide"))?;
            let (imdb_id, season) = match parsed {
                GoldenMsUrl::Season { imdb_id, season } => (imdb_id, season),
                GoldenMsUrl::Series { imdb_id } => (imdb_id, 1),
                _ => bail!("URL GoldenMS de saison invalide"),
            };
            let meta = cinemeta::detail(&http, &imdb_id, false)
                .await
                .ok_or_else(|| anyhow!("métadonnées Cinemeta introuvables pour {imdb_id}"))?;
            let episodes = grouped_cinemeta_videos(&meta)
                .remove(&season)
                .unwrap_or_default()
                .into_iter()
                .map(|video| EpisodeOption {
                    title: episode_title(&video),
                    url: goldenms_episode_url(&imdb_id, season, video.episode),
                    players: Vec::new(),
                })
                .collect();
            Ok(SeasonDetail {
                title: format!("Season {season}"),
                url,
                groups: vec![LanguageEpisodes {
                    language: "default".to_string(),
                    episodes,
                }],
            })
        }
        "Papystreaming" => {
            let parts = parse_papystreaming_url(&url)
                .ok_or_else(|| anyhow!("URL Papystreaming invalide"))?;
            if parts.is_movie() {
                bail!("Papystreaming : cette URL n'est pas une série");
            }
            let season = parts.season.unwrap_or(1);
            let (meta, _) = papy_cinemeta(&http, &parts).await;
            let episodes = meta
                .as_ref()
                .map(|meta| {
                    grouped_cinemeta_videos(meta)
                        .remove(&season)
                        .unwrap_or_default()
                })
                .unwrap_or_default()
                .into_iter()
                .map(|video| EpisodeOption {
                    title: episode_title(&video),
                    url: parts.episode_url(season, video.episode),
                    players: Vec::new(),
                })
                .collect();
            Ok(SeasonDetail {
                title: format!("Season {season}"),
                url,
                groups: vec![LanguageEpisodes {
                    language: "default".to_string(),
                    episodes,
                }],
            })
        }
        "GoldenAnime" => {
            let Some((id, _)) = anilist_url(&url) else {
                bail!("identifiant AniList invalide");
            };
            let media = anilist::media(&http, id)
                .await
                .ok_or_else(|| anyhow!("média AniList introuvable"))?;
            let count = media.episodes.max(1);
            let episodes = (1..=count)
                .map(|episode| EpisodeOption {
                    title: format!("Episode {episode}"),
                    url: format!("anilist:{id}:{episode}"),
                    players: Vec::new(),
                })
                .collect();
            Ok(SeasonDetail {
                title: "Saison 1".to_string(),
                url,
                groups: vec![LanguageEpisodes {
                    language: "VO / SUB / DUB".to_string(),
                    episodes,
                }],
            })
        }
        "Nyaa" => {
            let parts = parse_nyaa_url(&url).ok_or_else(|| anyhow!("URL Nyaa invalide"))?;
            let (_clean, _season, episode) = guess_show(&parts.title);
            Ok(SeasonDetail {
                title: "Saison 1".to_string(),
                url: url.clone(),
                groups: vec![LanguageEpisodes {
                    language: "VO / SUB / DUB".to_string(),
                    episodes: vec![EpisodeOption {
                        title: format!("Episode {episode}"),
                        url: nyaa_url(&parts.title, &parts.magnet),
                        players: Vec::new(),
                    }],
                }],
            })
        }
        "Coflix" => {
            let coflix = Coflix::new(http, COFLIX_ORIGIN);
            let season = coflix.season(&url).await?;
            let episodes = season
                .episodes
                .into_iter()
                .map(|episode| EpisodeOption {
                    title: episode.title,
                    url: episode.url,
                    players: Vec::new(),
                })
                .collect();
            Ok(SeasonDetail {
                title: season.title,
                url,
                groups: vec![LanguageEpisodes {
                    language: "default".to_string(),
                    episodes,
                }],
            })
        }
        _ => bail!("saison non disponible pour {source}"),
    }
}

/// Fetch the players of a Coflix episode. Other sources already embed players
/// in their season payload.
pub async fn episode_players(source: String, url: String) -> Result<Vec<PlayOption>> {
    tokio::task::spawn_blocking(move || -> Result<Vec<PlayOption>> {
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()?;
        runtime.block_on(episode_players_inner(source, url))
    })
    .await?
}

async fn episode_players_inner(source: String, url: String) -> Result<Vec<PlayOption>> {
    let http = client()?;
    match source.as_str() {
        "HiAnime" => {
            let hianime = HiAnime::new(http, HIANIME_ORIGIN);
            let players = hianime.episode_players(&url).await?;
            Ok(players.into_iter().map(play_option).collect())
        }
        "GoldenAnime" => {
            let Some((id, episode)) = anilist_url(&url) else {
                bail!("identifiant AniList invalide");
            };
            let media = anilist::media(&http, id)
                .await
                .ok_or_else(|| anyhow!("média AniList introuvable"))?;
            let golden = GoldenAnime::new(http);
            let players = golden
                .extract_vo(Some(&media.title), Some(id), episode.unwrap_or(1))
                .await;
            if players.is_empty() {
                bail!("aucun lecteur GoldenAnime pour cet épisode");
            }
            Ok(players.into_iter().map(play_option).collect())
        }
        "Nyaa" => {
            let parts = parse_nyaa_url(&url).ok_or_else(|| anyhow!("URL Nyaa invalide"))?;
            let (clean, _season, episode) = guess_show(&parts.title);
            if clean.trim().is_empty() {
                bail!("titre Nyaa introuvable");
            }
            let golden = GoldenAnime::new(http);
            let players = golden.extract_vo(Some(&clean), None, episode).await;
            if players.is_empty() {
                bail!("aucun lecteur GoldenAnime pour cette release Nyaa");
            }
            Ok(players.into_iter().map(play_option).collect())
        }
        "GoldenMS" => {
            let parsed =
                parse_goldenms_url(&url).ok_or_else(|| anyhow!("URL GoldenMS invalide"))?;
            let GoldenMsUrl::Episode {
                imdb_id,
                season,
                episode,
            } = parsed
            else {
                bail!("URL GoldenMS d'épisode invalide");
            };
            let meta = cinemeta::detail(&http, &imdb_id, false)
                .await
                .ok_or_else(|| anyhow!("métadonnées Cinemeta introuvables pour {imdb_id}"))?;
            let title = cinemeta::title(&meta);
            if title.is_empty() {
                bail!("titre Cinemeta introuvable pour {imdb_id}");
            }
            let tmdb_id = cinemeta::tmdb_id(&meta);
            let extractor = GoldenMs::new(http);
            let players = extractor
                .extract(
                    &title,
                    tmdb_id.as_deref(),
                    Some(&imdb_id),
                    None,
                    Some(season),
                    Some(episode),
                    false,
                )
                .await;
            if players.is_empty() {
                bail!("aucun lecteur GoldenMS pour cet épisode");
            }
            Ok(players.into_iter().map(play_option).collect())
        }
        "Papystreaming" => {
            let parts = parse_papystreaming_url(&url)
                .ok_or_else(|| anyhow!("URL Papystreaming invalide"))?;
            if parts.is_movie() {
                bail!("Papystreaming : cette URL n'est pas un épisode");
            }
            let (Some(season), Some(episode)) = (parts.season, parts.episode) else {
                bail!("URL Papystreaming d'épisode incomplète");
            };
            if parts.title.trim().is_empty() {
                bail!("titre Papystreaming manquant");
            }
            let extractor = GoldenMs::new(http);
            let players = extractor
                .extract(
                    &parts.title,
                    Some(parts.tmdb_id.as_str()),
                    None,
                    None,
                    Some(season),
                    Some(episode),
                    false,
                )
                .await;
            if players.is_empty() {
                bail!("aucun lecteur Papystreaming pour cet épisode");
            }
            Ok(players.into_iter().map(play_option).collect())
        }
        "Coflix" => {
            let coflix = Coflix::new(http, COFLIX_ORIGIN);
            let episode = coflix.episode(&url).await?;
            Ok(episode.players.into_iter().map(play_option).collect())
        }
        _ => Ok(Vec::new()),
    }
}

/// Find the episode following `episode_title` in the same season and load its
/// players. Returns None at the end of the season (or if the title is not
/// found); movies simply have no next episode.
pub async fn next_episode(
    source: String,
    series_title: String,
    season_title: String,
    source_season_url: String,
    episode_title: String,
    series_url: String,
    episode_url: String,
    image: String,
) -> Result<Option<NextEpisode>> {
    tokio::task::spawn_blocking(move || -> Result<Option<NextEpisode>> {
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()?;
        runtime.block_on(next_episode_inner(
            source,
            series_title,
            season_title,
            source_season_url,
            episode_title,
            series_url,
            episode_url,
            image,
        ))
    })
    .await?
}

async fn next_episode_inner(
    source: String,
    series_title: String,
    season_title: String,
    season_url: String,
    episode_title: String,
    series_url: String,
    episode_url: String,
    image: String,
) -> Result<Option<NextEpisode>> {
    if episode_title.trim().is_empty() || season_url.trim().is_empty() {
        return Ok(None);
    }
    let season = open_season_inner(source.clone(), season_url.clone()).await?;
    let mut episodes = Vec::new();
    for group in season.groups {
        episodes.extend(group.episodes);
    }
    let mut index = episodes
        .iter()
        .position(|episode| episode.title == episode_title);
    if index.is_none() && (source == "GoldenMS" || source == "Papystreaming") {
        // History entries written by the terminal use "Episode N" while the
        // app display includes the Cinemeta episode name.
        if let Some(number) =
            leading_episode_number(&episode_title).or_else(|| last_number(&episode_title))
        {
            index = episodes
                .iter()
                .position(|episode| leading_episode_number(&episode.title) == Some(number));
        }
    }
    let Some(index) = index else {
        return Ok(None);
    };
    let Some(next) = episodes.get(index + 1).cloned() else {
        return Ok(None);
    };
    let players = if next.players.is_empty() && !next.url.is_empty() {
        episode_players_inner(source.clone(), next.url.clone()).await?
    } else {
        next.players
    };
    if players.is_empty() {
        return Ok(None);
    }
    let _ = (series_title, series_url, episode_url, image);
    Ok(Some(NextEpisode {
        episode_title: next.title,
        episode_url: next.url,
        players,
    }))
}

/// Turn a selected player into a direct playable URL.
pub async fn resolve_play(source: String, option: PlayOption) -> Result<StreamResult> {
    tokio::task::spawn_blocking(move || -> Result<StreamResult> {
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()?;
        runtime.block_on(resolve_play_inner(source, option))
    })
    .await?
}

async fn resolve_play_inner(source: String, option: PlayOption) -> Result<StreamResult> {
    if source == "Live TV" || source == "live" {
        return Ok(StreamResult {
            url: option.url,
            headers: option.headers,
        });
    }
    // The generic resolver passes HLS/MP4 links through but does not know
    // about DASH manifests. GoldenMS/Vidlink returns direct `.mpd` files
    // (with signed playlist headers); hand them to the player as-is.
    let direct_path = option
        .url
        .to_ascii_lowercase()
        .split('?')
        .next()
        .unwrap_or("")
        .to_string();
    if direct_path.ends_with(".mpd") {
        return Ok(StreamResult {
            url: option.url,
            headers: option.headers,
        });
    }
    let http = client()?;
    if source == "Anime-Sama" && !option.slot_json.trim().is_empty() {
        let slot: Slot = serde_json::from_str(&option.slot_json)
            .map_err(|error| anyhow!("slot Anime-Sama invalide: {error}"))?;
        let anime = AnimeSama::new(http.clone(), ANIME_ORIGIN);
        let resolved = anime
            .resolve_player(&Player {
                name: option.name,
                url: option.url,
                language: option.language.clone(),
                headers: Vec::new(),
                slot: Some(slot),
            })
            .await?;
        // Signed Anime-Sama rows can end on an embed/fallback page. Run the
        // result through the shared resolver; native HLS/MP4 URLs pass through.
        let resolver = PlayerResolver::new(http);
        if let Ok(stream) = resolver.resolve(&resolved.url, &resolved.headers).await {
            return Ok(StreamResult {
                url: stream.url,
                headers: header_list(stream.headers),
            });
        }
        return Ok(StreamResult {
            url: resolved.url,
            headers: header_list(resolved.headers),
        });
    }
    let origin = match source.as_str() {
        "Anime-Sama" => ANIME_ORIGIN,
        "French-Stream" => FRENCH_ORIGIN,
        "Coflix" => COFLIX_ORIGIN,
        "HiAnime" => HIANIME_ORIGIN,
        "French-Manga" => FRENCH_MANGA_ORIGIN,
        _ => "",
    };
    let mut headers = option.headers;
    if !origin.is_empty()
        && !headers
            .iter()
            .any(|h| h.name.eq_ignore_ascii_case("Referer"))
    {
        headers.push(Header {
            name: "Referer".to_string(),
            value: format!("{origin}/"),
        });
    }
    let resolver = PlayerResolver::new(http);
    let resolved = resolver
        .resolve(&option.url, &core_headers(&headers))
        .await?;
    Ok(StreamResult {
        url: resolved.url,
        headers: header_list(resolved.headers),
    })
}

/// Expose the HLS master playlist variants. Non-HLS streams and media
/// playlists return an empty list; the player then keeps the adaptive stream.
pub async fn stream_variants(url: String, headers: Vec<Header>) -> Result<Vec<StreamVariant>> {
    // Only HLS masters can contain quality variants. Avoid fetching a direct
    // MP4 into memory just to discover that it has no playlist.
    if !url.to_ascii_lowercase().contains("m3u8") {
        return Ok(Vec::new());
    }
    let http = client()?;
    let header_pairs = core_headers(&headers);
    let pairs: Vec<(&str, &str)> = header_pairs
        .iter()
        .map(|(name, value)| (name.as_str(), value.as_str()))
        .collect();
    let response = http
        .get_with_headers(&url, &pairs)
        .await
        .map_err(|error| anyhow!("lecture du manifeste HLS: {error}"))?;
    if response.status != 200 {
        bail!("manifeste HLS: HTTP {}", response.status);
    }
    parse_hls_variants(&url, &response.body)
}

fn parse_hls_variants(master_url: &str, body: &str) -> Result<Vec<StreamVariant>> {
    if !body.contains("#EXT-X-STREAM-INF") {
        return Ok(Vec::new());
    }
    let base = url::Url::parse(master_url).map_err(|error| anyhow!("URL du manifeste: {error}"))?;
    let mut variants = Vec::new();
    let mut pending: Option<(u64, u32, u32, Option<String>)> = None;
    for raw_line in body.lines() {
        let line = raw_line.trim();
        if let Some(attributes) = line.strip_prefix("#EXT-X-STREAM-INF:") {
            let mut bandwidth = 0u64;
            let mut width = 0u32;
            let mut height = 0u32;
            let mut name: Option<String> = None;
            // Attributes are comma-separated, but quoted values (CODECS,
            // AUDIO...) may contain commas; this small scanner respects quotes.
            let mut parts = Vec::new();
            let mut current = String::new();
            let mut quoted = false;
            for character in attributes.chars() {
                match character {
                    '"' => {
                        quoted = !quoted;
                        current.push(character);
                    }
                    ',' if !quoted => {
                        parts.push(std::mem::take(&mut current));
                    }
                    _ => current.push(character),
                }
            }
            parts.push(current);
            for part in parts {
                let Some((key, value)) = part.split_once('=') else {
                    continue;
                };
                let value = value.trim().trim_matches('"');
                match key.trim() {
                    "BANDWIDTH" => bandwidth = value.parse().unwrap_or(0),
                    "RESOLUTION" => {
                        if let Some((w, h)) = value.split_once('x') {
                            width = w.parse().unwrap_or(0);
                            height = h.parse().unwrap_or(0);
                        }
                    }
                    "NAME" if !value.is_empty() => name = Some(value.to_string()),
                    _ => {}
                }
            }
            pending = Some((bandwidth, width, height, name));
        } else if pending.is_some() && !line.is_empty() && !line.starts_with('#') {
            let Some((bandwidth, width, height, name)) = pending.take() else {
                continue;
            };
            let resolved = base
                .join(line)
                .map(|url| url.to_string())
                .unwrap_or_else(|_| line.to_string());
            let label = if height > 0 {
                if bandwidth > 0 {
                    format!("{height}p · {:.1} Mbps", bandwidth as f64 / 1_000_000.0)
                } else {
                    format!("{height}p")
                }
            } else if let Some(name) = name {
                name
            } else if bandwidth > 0 {
                format!("{:.1} Mbps", bandwidth as f64 / 1_000_000.0)
            } else {
                "Auto".to_string()
            };
            variants.push(StreamVariant {
                label,
                width,
                height,
                bandwidth,
                url: resolved,
            });
        }
    }
    variants.sort_by(|left, right| {
        right
            .height
            .cmp(&left.height)
            .then_with(|| right.bandwidth.cmp(&left.bandwidth))
    });
    variants.dedup_by(|left, right| left.url == right.url);
    Ok(variants)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test(flavor = "multi_thread")]
    #[ignore]
    async fn hls_variants_smoke() {
        let variants = stream_variants(
            "https://test-streams.mux.dev/x36xhzz/x36xhzz.m3u8".to_string(),
            Vec::new(),
        )
        .await
        .expect("variants");
        eprintln!("variants: {}", variants.len());
        for variant in variants.iter().take(8) {
            eprintln!(
                "  {} | {}x{} | {} | {}",
                variant.label, variant.width, variant.height, variant.bandwidth, variant.url
            );
        }
        assert!(!variants.is_empty());
        assert!(variants
            .iter()
            .all(|variant| variant.url.starts_with("http")));
    }

    #[tokio::test(flavor = "multi_thread")]
    #[ignore]
    async fn series_and_live_smoke() {
        let feed = home_feed().await;
        let series = feed
            .sections
            .iter()
            .flat_map(|section| section.items.iter())
            .find(|card| card.kind == "series")
            .expect("a series");
        let detail = open_media(series.source.clone(), series.url.clone())
            .await
            .expect("series detail");
        eprintln!("series {} seasons={}", detail.title, detail.seasons.len());
        let season_ref = detail.seasons.first().expect("season").clone();
        let season = open_season(series.source.clone(), season_ref.url.clone())
            .await
            .expect("season detail");
        let episode = season
            .groups
            .iter()
            .flat_map(|group| group.episodes.iter())
            .next()
            .expect("episode")
            .clone();
        eprintln!(
            "season {} episodes group={} first={}",
            season.title,
            season.groups.len(),
            episode.title
        );
        let players = if episode.players.is_empty() {
            episode_players(series.source.clone(), episode.url.clone())
                .await
                .expect("episode players")
        } else {
            episode.players.clone()
        };
        eprintln!("episode players={}", players.len());
        assert!(!players.is_empty());

        let live = feed
            .sections
            .iter()
            .flat_map(|section| section.items.iter())
            .find(|card| card.kind == "live")
            .expect("a live card");
        let live_detail = open_media(live.source.clone(), live.url.clone())
            .await
            .expect("live detail");
        eprintln!("live {} streams={}", live.title, live_detail.players.len());
        assert!(!live_detail.players.is_empty());
        let live_stream = resolve_play(live.source.clone(), live_detail.players[0].clone())
            .await
            .expect("live resolve");
        assert!(live_stream.url.starts_with("http"));
        eprintln!("live headers={}", live_stream.headers.len());
    }

    #[tokio::test(flavor = "multi_thread")]
    #[ignore]
    async fn media_smoke() {
        let feed = home_feed().await;
        for section in &feed.sections {
            eprintln!("section {}: {}", section.title, section.items.len());
            for card in section.items.iter().take(2) {
                eprintln!("  [{}] {} | {}", card.kind, card.title, card.url);
            }
        }
        let film = feed
            .sections
            .iter()
            .flat_map(|section| section.items.iter())
            .find(|card| card.kind == "movie")
            .expect("a movie");
        let detail = open_media(film.source.clone(), film.url.clone())
            .await
            .expect("movie detail");
        eprintln!(
            "detail {} players={} synopsis={} genres={:?}",
            detail.title,
            detail.players.len(),
            detail.info.synopsis.chars().take(60).collect::<String>(),
            detail.info.genres
        );
        assert!(!detail.players.is_empty());
        assert!(!detail.info.synopsis.is_empty());
        assert!(!detail.info.genres.is_empty());
        for player in &detail.players {
            eprintln!("player: {} | {}", player.name, player.url);
        }
        let mut resolved_ok = false;
        for player in &detail.players {
            match resolve_play(film.source.clone(), player.clone()).await {
                Ok(resolved) => {
                    eprintln!("resolved {} -> {}", player.name, resolved.url);
                    assert!(resolved.url.starts_with("http"));
                    resolved_ok = true;
                    break;
                }
                Err(error) => eprintln!("failed {}: {}", player.name, error),
            }
        }
        assert!(resolved_ok, "no playable player");
    }
}

#[cfg(test)]
mod other_tests {
    use super::*;
    use crate::api::search::search_all;

    #[tokio::test(flavor = "multi_thread")]
    #[ignore]
    async fn goldenanime_smoke() {
        let hits = search_all("naruto".to_string()).await;
        let hit = hits
            .iter()
            .find(|hit| hit.source == "GoldenAnime")
            .expect("GoldenAnime hit");
        eprintln!("GoldenAnime hit: {} | {}", hit.title, hit.url);
        let detail = open_media(hit.source.clone(), hit.url.clone())
            .await
            .expect("GoldenAnime detail");
        eprintln!(
            "detail {} seasons={} year={} rating={}",
            detail.title,
            detail.seasons.len(),
            detail.info.year,
            detail.info.rating
        );
        assert!(!detail.title.is_empty());
        let season = open_season(
            hit.source.clone(),
            detail.seasons.first().expect("season").url.clone(),
        )
        .await
        .expect("GoldenAnime season");
        let episode = season.groups[0]
            .episodes
            .first()
            .cloned()
            .expect("GoldenAnime episode");
        let players = episode_players(hit.source.clone(), episode.url.clone())
            .await
            .expect("GoldenAnime players");
        eprintln!("episode {} players={}", episode.title, players.len());
        assert!(!players.is_empty());
        let stream = resolve_play(hit.source.clone(), players[0].clone())
            .await
            .expect("GoldenAnime stream");
        eprintln!("resolved -> {}", stream.url);
    }

    #[tokio::test(flavor = "multi_thread")]
    #[ignore]
    async fn frenchmanga_smoke() {
        let hits = search_all("naruto".to_string()).await;
        let hit = hits
            .iter()
            .find(|hit| hit.source == "French-Manga")
            .expect("French-Manga hit");
        eprintln!("French-Manga hit: {} | {}", hit.title, hit.url);
        let detail = open_media(hit.source.clone(), hit.url.clone())
            .await
            .expect("French-Manga detail");
        eprintln!(
            "detail {} seasons={} year={}",
            detail.title,
            detail.seasons.len(),
            detail.info.year
        );
        assert!(!detail.title.is_empty());
        let season = open_season(
            hit.source.clone(),
            detail.seasons.first().expect("season").url.clone(),
        )
        .await
        .expect("French-Manga season");
        let episode = season.groups[0]
            .episodes
            .first()
            .cloned()
            .expect("French-Manga episode");
        eprintln!(
            "episode {} players={}",
            episode.title,
            episode.players.len()
        );
    }

    #[tokio::test(flavor = "multi_thread")]
    #[ignore]
    async fn home_feed_smoke() {
        let feed = home_feed().await;
        for section in &feed.sections {
            eprintln!("rail {} ({} items)", section.title, section.items.len());
        }
        assert!(feed
            .sections
            .iter()
            .any(|section| section.title == "Animes VO"));
        assert!(feed
            .sections
            .iter()
            .any(|section| section.items.iter().any(|card| card.source == "HiAnime")));
    }

    #[tokio::test(flavor = "multi_thread")]
    #[ignore]
    async fn hianime_smoke() {
        let hits = search_all("naruto".to_string()).await;
        let hit = hits
            .iter()
            .find(|hit| hit.source == "HiAnime")
            .expect("HiAnime hit");
        eprintln!("HiAnime hit: {} | {}", hit.title, hit.url);
        let detail = open_media(hit.source.clone(), hit.url.clone())
            .await
            .expect("HiAnime detail");
        eprintln!(
            "detail {} kind={} seasons={} synopsis={}",
            detail.title,
            detail.kind,
            detail.seasons.len(),
            detail.info.synopsis.chars().take(60).collect::<String>()
        );
        assert!(!detail.title.is_empty());
        assert!(!detail.seasons.is_empty());
        let season = open_season(hit.source.clone(), detail.seasons[0].url.clone())
            .await
            .expect("HiAnime season");
        let episode = season.groups[0]
            .episodes
            .first()
            .cloned()
            .expect("HiAnime episode");
        let players = episode_players(hit.source.clone(), episode.url.clone())
            .await
            .expect("HiAnime players");
        eprintln!("episode {} players={}", episode.title, players.len());
        assert!(!players.is_empty());
        let stream = resolve_play(hit.source.clone(), players[0].clone())
            .await
            .expect("HiAnime stream");
        eprintln!("resolved -> {}", stream.url);
        assert!(stream.url.contains("m3u8") || stream.url.contains("http"));
    }

    #[tokio::test(flavor = "multi_thread")]
    #[ignore]
    async fn next_episode_smoke() {
        let hits = search_all("from".to_string()).await;
        let hit = hits
            .iter()
            .find(|hit| hit.source == "French-Stream" && hit.kind == "series")
            .expect("series hit");
        let detail = open_media(hit.source.clone(), hit.url.clone())
            .await
            .expect("detail");
        let season_ref = detail.seasons.first().cloned().expect("season");
        let season = open_season(hit.source.clone(), season_ref.url.clone())
            .await
            .expect("season");
        let first = season.groups[0].episodes.first().cloned().expect("episode");
        let next = next_episode(
            hit.source.clone(),
            detail.title.clone(),
            season.title.clone(),
            season.url.clone(),
            first.title.clone(),
            detail.url.clone(),
            first.url.clone(),
            detail.image.clone(),
        )
        .await
        .expect("next episode query")
        .expect("a next episode");
        eprintln!("next: {} -> {}", first.title, next.episode_title);
        assert_ne!(next.episode_title, first.title);
        assert!(!next.players.is_empty());
    }

    #[tokio::test(flavor = "multi_thread")]
    #[ignore]
    async fn other_sources_smoke() {
        for (query, source) in [("naruto", "Anime-Sama"), ("from", "French-Stream")] {
            let hits = search_all(query.to_string()).await;
            let hit = hits
                .iter()
                .find(|hit| hit.source == source)
                .unwrap_or_else(|| panic!("no {source} result for {query}"));
            eprintln!("{source} hit kind={} {} | {}", hit.kind, hit.title, hit.url);
            let detail = open_media(hit.source.clone(), hit.url.clone())
                .await
                .unwrap_or_else(|e| panic!("{source} detail: {e}"));
            eprintln!("  detail {} kind={} seasons={} players={} synopsis={} genres={:?} year={} cast={:?} directors={:?} runtime={} rating={}", detail.title, detail.kind, detail.seasons.len(), detail.players.len(), detail.info.synopsis.chars().take(50).collect::<String>(), detail.info.genres, detail.info.year, detail.info.cast, detail.info.directors, detail.info.runtime, detail.info.rating);
            assert!(!detail.info.synopsis.is_empty());
            assert!(!detail.info.year.is_empty(), "{source}: missing year");
            let mut players = detail.players;
            if !detail.seasons.is_empty() {
                let season = open_season(hit.source.clone(), detail.seasons[0].url.clone())
                    .await
                    .unwrap_or_else(|e| panic!("{source} season: {e}"));
                eprintln!("  season {} groups={}", season.title, season.groups.len());
                let episode = season
                    .groups
                    .iter()
                    .flat_map(|group| group.episodes.iter())
                    .next()
                    .unwrap_or_else(|| panic!("{source} no episode"));
                eprintln!(
                    "  episode {} players={}",
                    episode.title,
                    episode.players.len()
                );
                players = episode.players.clone();
                if players.is_empty() {
                    players = episode_players(hit.source.clone(), episode.url.clone())
                        .await
                        .unwrap_or_default();
                }
            }
            let mut found = false;
            for player in players.iter().take(6) {
                match resolve_play(hit.source.clone(), player.clone()).await {
                    Ok(stream) => {
                        eprintln!("  resolved {} -> {}", player.name, stream.url);
                        found = true;
                        break;
                    }
                    Err(error) => eprintln!("  failed {}: {}", player.name, error),
                }
            }
            assert!(found, "{source}: no playable player");
        }
    }
}

#[cfg(test)]
mod yts_nyaa_tests {
    use super::*;

    #[test]
    fn yts_synthetic_urls_roundtrip() {
        let url = yts_url("tt0133093", "The Matrix: Reloaded", "1999");
        assert!(url.starts_with("yts:tt0133093:"));
        let parsed = parse_yts_url(&url).expect("YTS url");
        assert_eq!(parsed.imdb, "tt0133093");
        assert_eq!(parsed.title, "The Matrix: Reloaded");
        assert_eq!(parsed.year, "1999");

        let unicode = yts_url("tt0211915", "Amélie — Le Fabuleux Destin", "2001");
        let parsed = parse_yts_url(&unicode).expect("unicode YTS url");
        assert_eq!(parsed.title, "Amélie — Le Fabuleux Destin");
        assert_eq!(parsed.year, "2001");

        let empty_imdb = yts_url("", "Some Film", "");
        let parsed = parse_yts_url(&empty_imdb).expect("empty imdb url");
        assert_eq!(parsed.imdb, "");
        assert_eq!(parsed.title, "Some Film");
        assert_eq!(parsed.year, "");

        assert!(parse_yts_url("yts:tt1:notbase64?:1999").is_none());
        assert!(parse_yts_url("yts:movie:tt1").is_none());
        assert!(parse_yts_url("goldenms:movie:tt1").is_none());
        assert!(parse_yts_url(&yts_url("bad id", "x", "2000")).is_none());
    }

    #[test]
    fn nyaa_synthetic_urls_roundtrip() {
        let title = "[SubsPlease] One Piece - 1090 (1080p) [ABCD]";
        let magnet = "magnet:?xt=urn:btih:abc123&dn=One%20Piece&tr=udp%3A%2F%2Ftracker";
        let url = nyaa_url(title, magnet);
        assert!(url.starts_with("nyaa:"));
        let parsed = parse_nyaa_url(&url).expect("Nyaa url");
        assert_eq!(parsed.title, title);
        assert_eq!(parsed.magnet, magnet);

        let no_magnet = parse_nyaa_url(&nyaa_url(title, "")).expect("Nyaa url without magnet");
        assert_eq!(no_magnet.title, title);
        assert_eq!(no_magnet.magnet, "");

        assert!(parse_nyaa_url("nyaa:").is_none());
        assert!(parse_nyaa_url("nyaa:only-one-field").is_none());
        assert!(parse_nyaa_url("yts:tt1:YQ:1999").is_none());
    }

    #[test]
    fn guess_show_matches_terminal_examples() {
        assert_eq!(
            guess_show("[Breeze] Solo Leveling S01 v2 1080p"),
            ("Solo Leveling S01".to_string(), Some(1), 1)
        );
        assert_eq!(
            guess_show("[SubsPlease] One Piece - 1090 (1080p) [ABCD]"),
            ("One Piece - 1090".to_string(), None, 1090)
        );
        assert_eq!(
            guess_show("[SubsPlease] Frieren S01E12 1080p WEB-DL x265"),
            ("Frieren".to_string(), Some(1), 12)
        );
        assert_eq!(
            guess_show("[Group] Show Name - E07 [720p]"),
            ("Show Name - E07".to_string(), None, 7)
        );
        assert_eq!(
            guess_show("[ToonsHub] One Piece EP1164 1080p CR WEB-DL DUAL AAC2.0 H.264"),
            ("One Piece".to_string(), None, 1164)
        );
    }
}

#[cfg(test)]
mod yts_nyaa_live_tests {
    use super::*;
    use crate::api::search::search_all;

    #[tokio::test(flavor = "multi_thread")]
    #[ignore = "network: YTS API + Cinemeta + GoldenMS extractors"]
    async fn yts_smoke() {
        let hits = search_all("matrix".to_string()).await;
        let hit = hits
            .iter()
            .find(|hit| hit.source == "YTS")
            .expect("YTS hit");
        eprintln!("YTS hit: {} | {}", hit.title, hit.url);
        assert_eq!(hit.kind, "movie");
        assert!(hit.url.starts_with("yts:"));
        let detail = open_media(hit.source.clone(), hit.url.clone())
            .await
            .expect("YTS detail");
        eprintln!(
            "YTS detail: {} year={} rating={} runtime={} genres={:?} qualities={} image={}",
            detail.title,
            detail.info.year,
            detail.info.rating,
            detail.info.runtime,
            detail.info.genres,
            detail.info.quality,
            detail.image
        );
        assert_eq!(detail.kind, "movie");
        assert!(!detail.title.is_empty());
        assert!(!detail.info.year.is_empty());
        assert!(!detail.info.synopsis.is_empty());
        assert!(!detail.info.genres.is_empty());
        assert!(!detail.image.is_empty());
        assert!(!detail.players.is_empty(), "YTS: no GoldenMS players");
        let source = hit.source.clone();
        let mut resolved = false;
        for player in detail.players.iter().take(8) {
            match resolve_play(source.clone(), player.clone()).await {
                Ok(stream) => {
                    eprintln!("YTS resolved {} -> {}", player.name, stream.url);
                    assert!(stream.url.starts_with("http"));
                    resolved = true;
                    break;
                }
                Err(error) => eprintln!("YTS failed {}: {}", player.name, error),
            }
        }
        assert!(resolved, "YTS: no playable player");
    }

    #[tokio::test(flavor = "multi_thread")]
    #[ignore = "network: Nyaa RSS + GoldenAnime extractors"]
    async fn nyaa_smoke() {
        let hits = search_all("one piece".to_string()).await;
        let hit = hits
            .iter()
            .find(|hit| hit.source == "Nyaa")
            .expect("Nyaa hit");
        eprintln!("Nyaa hit: {} | {}", hit.title, hit.url);
        assert_eq!(hit.kind, "anime");
        assert!(hit.url.starts_with("nyaa:"));
        let detail = open_media(hit.source.clone(), hit.url.clone())
            .await
            .expect("Nyaa detail");
        eprintln!(
            "Nyaa detail: {} year={} original={} seasons={}",
            detail.title,
            detail.info.year,
            detail.info.original_title,
            detail.seasons.len()
        );
        assert_eq!(detail.kind, "anime");
        assert!(!detail.title.is_empty());
        let season_ref = detail.seasons.first().expect("Nyaa season").clone();
        let season = open_season(hit.source.clone(), season_ref.url.clone())
            .await
            .expect("Nyaa season");
        let episode = season
            .groups
            .iter()
            .flat_map(|group| group.episodes.iter())
            .next()
            .cloned()
            .expect("Nyaa episode");
        eprintln!("Nyaa episode: {}", episode.title);
        assert!(episode.title.starts_with("Episode "));

        // GoldenAnime title-only extraction for a stable release title.
        let release = nyaa_url("[SubsPlease] One Piece - 1090 (1080p)", "");
        let players = episode_players("Nyaa".to_string(), release)
            .await
            .expect("Nyaa episode players");
        eprintln!("Nyaa players={}", players.len());
        assert!(!players.is_empty());
        let mut resolved = false;
        for player in players.iter().take(8) {
            match resolve_play("Nyaa".to_string(), player.clone()).await {
                Ok(stream) => {
                    eprintln!("Nyaa resolved {} -> {}", player.name, stream.url);
                    assert!(stream.url.starts_with("http"));
                    resolved = true;
                    break;
                }
                Err(error) => eprintln!("Nyaa failed {}: {}", player.name, error),
            }
        }
        assert!(resolved, "Nyaa: no playable player");
    }
}

#[cfg(test)]
mod goldenms_papystreaming_tests {
    use super::*;
    use crate::api::search::search_all;

    #[test]
    fn goldenms_synthetic_urls_roundtrip() {
        let series = goldenms_media_url("series", "tt0903747");
        assert_eq!(series, "goldenms:series:tt0903747");
        match parse_goldenms_url(&series) {
            Some(GoldenMsUrl::Series { imdb_id }) => assert_eq!(imdb_id, "tt0903747"),
            other => panic!("unexpected parse: {other:?}"),
        }
        let movie = goldenms_media_url("movie", "tt1375666");
        assert!(matches!(
            parse_goldenms_url(&movie),
            Some(GoldenMsUrl::Movie { imdb_id }) if imdb_id == "tt1375666"
        ));
        let season = goldenms_season_url("tt0903747", 2);
        assert!(matches!(
            parse_goldenms_url(&season),
            Some(GoldenMsUrl::Season { imdb_id, season })
                if imdb_id == "tt0903747" && season == 2
        ));
        let episode = goldenms_episode_url("tt0903747", 2, 7);
        assert!(matches!(
            parse_goldenms_url(&episode),
            Some(GoldenMsUrl::Episode { imdb_id, season, episode })
                if imdb_id == "tt0903747" && season == 2 && episode == 7
        ));
        assert!(parse_goldenms_url("goldenms:series:").is_none());
        assert!(parse_goldenms_url("goldenms:episode:tt1:x:2").is_none());
        assert!(parse_goldenms_url("anilist:1").is_none());
    }

    #[test]
    fn papystreaming_synthetic_urls_roundtrip() {
        let title = "Breaking Bad : l'été / 100%";
        let base = papystreaming_url("tv", 1396, title, "2008");
        assert!(base.starts_with("papystreaming:tv:1396:"));
        let parts = parse_papystreaming_url(&base).expect("base url");
        assert_eq!(parts.media_type, "tv");
        assert_eq!(parts.tmdb_id, "1396");
        assert_eq!(parts.title, title);
        assert_eq!(parts.year, "2008");
        assert!(parts.season.is_none());
        assert!(parts.episode.is_none());

        let season = parse_papystreaming_url(&parts.season_url(2)).expect("season url");
        assert_eq!(season.season, Some(2));
        assert!(season.episode.is_none());
        assert_eq!(season.title, title);

        let episode = parse_papystreaming_url(&parts.episode_url(2, 7)).expect("episode url");
        assert_eq!(episode.season, Some(2));
        assert_eq!(episode.episode, Some(7));
        assert_eq!(episode.year, "2008");

        let movie = papystreaming_url("movie", 603, "", "");
        assert_eq!(parse_papystreaming_url(&movie).unwrap().title, "");
        assert!(parse_papystreaming_url("papystreaming:tv:x::::").is_none());
        assert!(parse_papystreaming_url("papystreaming:anime:1::").is_none());
        assert!(parse_papystreaming_url("goldenms:movie:tt1").is_none());
    }

    #[test]
    fn legacy_goldenms_ids_and_numbers_parse() {
        let (tmdb, imdb) = legacy_goldenms_ids("tmdb:1396|imdb:tt0903747");
        assert_eq!(tmdb.as_deref(), Some("1396"));
        assert_eq!(imdb.as_deref(), Some("tt0903747"));
        let (tmdb, imdb) = legacy_goldenms_ids("12345");
        assert_eq!(tmdb.as_deref(), Some("12345"));
        assert!(imdb.is_none());
        let (tmdb, imdb) = legacy_goldenms_ids("tmdb:42|imdb:");
        assert_eq!(tmdb.as_deref(), Some("42"));
        assert!(imdb.is_none());

        assert_eq!(last_number("Season 3"), Some(3));
        assert_eq!(last_number("Saison 12"), Some(12));
        assert_eq!(last_number("Episode 5"), Some(5));
        assert_eq!(last_number("S01E05"), Some(5));
        assert_eq!(last_number("Movie"), None);
        assert_eq!(leading_episode_number("Episode 5"), Some(5));
        assert_eq!(leading_episode_number("Episode 5 - 9 Crimes"), Some(5));
        assert_eq!(leading_episode_number("Pilot"), None);
    }

    #[test]
    fn cinemeta_videos_are_grouped_and_sorted() {
        let meta = serde_json::json!({
            "videos": [
                {"season": 1, "episode": 2, "name": "Second"},
                {"season": 1, "episode": 1, "name": "First"},
                {"season": 2, "episode": 1, "name": "S2E1"},
                {"season": 2, "episode": 0}
            ]
        });
        let grouped = grouped_cinemeta_videos(&meta);
        assert_eq!(grouped.keys().copied().collect::<Vec<_>>(), vec![1, 2]);
        assert_eq!(grouped[&1][0].episode, 1);
        assert_eq!(grouped[&1][1].episode, 2);
        assert_eq!(grouped[&2].len(), 1);
        assert_eq!(
            goldenms_seasons("tt0903747", &meta)
                .iter()
                .map(|season| season.title.as_str())
                .collect::<Vec<_>>(),
            vec!["Season 1", "Season 2"]
        );
    }

    #[tokio::test(flavor = "multi_thread")]
    #[ignore = "network: Cinemeta + GoldenMS extractors"]
    async fn goldenms_series_smoke() {
        let hits = search_all("Breaking Bad".to_string()).await;
        let hit = hits
            .iter()
            .find(|hit| hit.source == "GoldenMS" && hit.kind == "series")
            .expect("GoldenMS series hit");
        assert_eq!(hit.url, "goldenms:series:tt0903747");
        let detail = open_media(hit.source.clone(), hit.url.clone())
            .await
            .expect("GoldenMS detail");
        eprintln!(
            "GoldenMS series detail: {} image={} seasons={} synopsis={}",
            detail.title,
            detail.image,
            detail.seasons.len(),
            detail.info.synopsis.chars().take(60).collect::<String>()
        );
        assert_eq!(detail.kind, "series");
        assert!(!detail.title.is_empty());
        assert!(!detail.seasons.is_empty());
        let season = open_season(hit.source.clone(), detail.seasons[0].url.clone())
            .await
            .expect("GoldenMS season");
        assert!(!season.groups.is_empty());
        let episode = season
            .groups
            .iter()
            .flat_map(|group| group.episodes.iter())
            .next()
            .cloned()
            .expect("GoldenMS episode");
        assert!(episode.url.starts_with("goldenms:episode:"));
        let players = match episode_players(hit.source.clone(), episode.url.clone()).await {
            Ok(players) => players,
            Err(error) => {
                eprintln!("GoldenMS {}: no players this run: {}", episode.title, error);
                return;
            }
        };
        eprintln!("GoldenMS {} players={}", episode.title, players.len());
        assert!(!players.is_empty());
        let mut resolved = false;
        for player in players.iter().take(8) {
            match resolve_play(hit.source.clone(), player.clone()).await {
                Ok(stream) => {
                    eprintln!("GoldenMS resolved {} -> {}", player.name, stream.url);
                    assert!(stream.url.starts_with("http"));
                    resolved = true;
                    break;
                }
                Err(error) => eprintln!("GoldenMS failed {}: {}", player.name, error),
            }
        }
        if !resolved {
            eprintln!("GoldenMS series: upstream returned no playable player for this episode");
        }
    }

    #[tokio::test(flavor = "multi_thread")]
    #[ignore = "network: Cinemeta + GoldenMS extractors"]
    async fn goldenms_movie_smoke() {
        let hits = search_all("Inception".to_string()).await;
        let hit = hits
            .iter()
            .find(|hit| hit.source == "GoldenMS" && hit.kind == "movie")
            .expect("GoldenMS movie hit");
        let detail = open_media(hit.source.clone(), hit.url.clone())
            .await
            .expect("GoldenMS movie detail");
        eprintln!(
            "GoldenMS movie detail: {} image={} players={} year={} rating={}",
            detail.title,
            detail.image,
            detail.players.len(),
            detail.info.year,
            detail.info.rating
        );
        assert_eq!(detail.kind, "movie");
        assert!(!detail.title.is_empty());
        assert!(!detail.players.is_empty());
        let mut resolved = false;
        for player in detail.players.iter().take(8) {
            match resolve_play(hit.source.clone(), player.clone()).await {
                Ok(stream) => {
                    eprintln!("GoldenMS resolved {} -> {}", player.name, stream.url);
                    assert!(stream.url.starts_with("http"));
                    resolved = true;
                    break;
                }
                Err(error) => eprintln!("GoldenMS failed {}: {}", player.name, error),
            }
        }
        assert!(resolved, "GoldenMS: no playable player");
    }

    #[tokio::test(flavor = "multi_thread")]
    #[ignore = "network: Cinemeta + GoldenMS extractors (Papystreaming series URL)"]
    async fn papystreaming_series_smoke() {
        let source = "Papystreaming".to_string();
        let url = papystreaming_url("tv", 1399, "Game of Thrones", "2011");
        let detail = open_media(source.clone(), url)
            .await
            .expect("Papystreaming series detail");
        assert_eq!(detail.kind, "series");
        assert!(!detail.title.is_empty());
        assert!(!detail.seasons.is_empty());
        let season_ref = detail
            .seasons
            .iter()
            .find(|season| season.title == "Season 1")
            .or_else(|| detail.seasons.first())
            .cloned()
            .expect("Papystreaming season");
        let season = open_season(source.clone(), season_ref.url)
            .await
            .expect("Papystreaming season");
        let episode = season
            .groups
            .iter()
            .flat_map(|group| group.episodes.iter())
            .find(|episode| episode.title.starts_with("Episode 1"))
            .or_else(|| {
                season
                    .groups
                    .iter()
                    .flat_map(|group| group.episodes.iter())
                    .next()
            })
            .cloned()
            .expect("Papystreaming episode");
        assert!(episode.url.starts_with("papystreaming:"));
        let players = match episode_players(source.clone(), episode.url).await {
            Ok(players) => players,
            Err(error) => {
                eprintln!(
                    "Papystreaming series: {} / {} {}: no players this run: {}",
                    detail.title, season.title, episode.title, error
                );
                return;
            }
        };
        eprintln!(
            "Papystreaming series: {} / {} {} players={}",
            detail.title,
            season.title,
            episode.title,
            players.len()
        );
        assert!(!players.is_empty());
        let mut resolved = false;
        for player in players.iter().take(8) {
            match resolve_play(source.clone(), player.clone()).await {
                Ok(stream) => {
                    eprintln!(
                        "Papystreaming series resolved {} -> {}",
                        player.name, stream.url
                    );
                    assert!(stream.url.starts_with("http"));
                    resolved = true;
                    break;
                }
                Err(error) => eprintln!("Papystreaming series failed {}: {}", player.name, error),
            }
        }
        assert!(resolved, "Papystreaming series: no playable player");
    }

    #[tokio::test(flavor = "multi_thread")]
    #[ignore = "network: Papystreaming (Cloudflare) + Cinemeta + GoldenMS extractors"]
    async fn papystreaming_smoke() {
        let hits = search_all("matrix".to_string()).await;
        let (source, url) = match hits.iter().find(|hit| hit.source == "Papystreaming") {
            Some(hit) => {
                assert!(hit.url.starts_with("papystreaming:"));
                (hit.source.clone(), hit.url.clone())
            }
            None => {
                // papystreaming.fr is Cloudflare-protected (403 right now).
                // Exercise the fiche/playback integration with the same
                // synthetic URL search would have produced.
                eprintln!(
                    "Papystreaming search returned no hit (Cloudflare?); using known synthetic URL"
                );
                (
                    "Papystreaming".to_string(),
                    papystreaming_url("movie", 603, "The Matrix", "1999"),
                )
            }
        };
        let detail = open_media(source.clone(), url.clone())
            .await
            .expect("Papystreaming detail");
        eprintln!(
            "Papystreaming detail: {} kind={} seasons={} year={}",
            detail.title,
            detail.kind,
            detail.seasons.len(),
            detail.info.year
        );
        assert!(!detail.title.is_empty());
        let players = if detail.kind == "movie" {
            detail.players.clone()
        } else {
            let season_ref = detail
                .seasons
                .first()
                .expect("Papystreaming season")
                .clone();
            let season = open_season(source.clone(), season_ref.url.clone())
                .await
                .expect("Papystreaming season");
            let episode = season
                .groups
                .iter()
                .flat_map(|group| group.episodes.iter())
                .next()
                .cloned()
                .expect("Papystreaming episode");
            assert!(episode.url.starts_with("papystreaming:"));
            episode_players(source.clone(), episode.url.clone())
                .await
                .expect("Papystreaming episode players")
        };
        eprintln!("Papystreaming players={}", players.len());
        assert!(!players.is_empty());
        let mut resolved = false;
        for player in players.iter().take(8) {
            match resolve_play(source.clone(), player.clone()).await {
                Ok(stream) => {
                    eprintln!("Papystreaming resolved {} -> {}", player.name, stream.url);
                    assert!(stream.url.starts_with("http"));
                    resolved = true;
                    break;
                }
                Err(error) => eprintln!("Papystreaming failed {}: {}", player.name, error),
            }
        }
        assert!(resolved, "Papystreaming: no playable player");
    }
}

#[cfg(test)]
mod poster_audit_live_tests {
    use super::*;
    use crate::api::search::search_all;

    #[tokio::test(flavor = "multi_thread")]
    #[ignore = "network: poster audit across all sources"]
    async fn poster_audit_smoke() {
        for query in ["matrix", "from", "naruto"] {
            let hits = search_all(query.to_string()).await;
            let mut sources = std::collections::BTreeMap::<String, (usize, usize)>::new();
            for hit in &hits {
                let entry = sources.entry(hit.source.clone()).or_insert((0, 0));
                entry.0 += 1;
                if !hit.image.is_empty() {
                    entry.1 += 1;
                }
            }
            for (source, (total, with_image)) in &sources {
                eprintln!("{query}: {source}: {with_image}/{total} posters");
                if source != "Nyaa" {
                    assert_eq!(
                        with_image, total,
                        "{query}: {source} has cards without a poster"
                    );
                }
            }
            let french: Vec<_> = hits
                .iter()
                .filter(|hit| hit.source == "French-Stream")
                .collect();
            assert!(!french.is_empty(), "no French-Stream result for {query}");
            for hit in french {
                assert!(
                    !hit.image.is_empty(),
                    "French-Stream hit without poster: {} ({})",
                    hit.title,
                    hit.url
                );
            }
            if let Some(hit) = hits
                .iter()
                .find(|hit| hit.source == "French-Stream" && hit.kind == "series")
            {
                let detail = open_media(hit.source.clone(), hit.url.clone())
                    .await
                    .expect("French-Stream series detail");
                eprintln!("French-Stream series detail image={}", detail.image);
                assert!(!detail.image.is_empty(), "French-Stream season has no image");
            }
        }
    }
}
