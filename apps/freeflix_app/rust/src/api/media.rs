//! Home feed, media details and playback resolution for the Flutter app.

use std::collections::HashMap;
use std::future::Future;
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};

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
use serde_json::{json, Value};

use super::cinemeta::{self, CinemetaItem};
use super::subtitles::cinemeta_meta;
use crate::{disguise, live, playlist_server};


/// The site, or a local copy of it in tests.
pub(crate) fn anime_origin() -> String {
    if let Ok(origin) = std::env::var("FREEFLIX_ANIME_ORIGIN") {
        return origin;
    }
    let moved = MOVED.lock().ok().and_then(|mut moved| {
        moved
            .get_or_insert_with(|| {
                let path = super::state::state_dir().ok()?.join(MOVED_FILE);
                std::fs::read_to_string(path).ok().filter(|origin| is_anime_origin(origin))
            })
            .clone()
    });
    moved.unwrap_or_else(|| super::remote::address("Anime-Sama"))
}

const MOVED_FILE: &str = "anime_origin.txt";
/// Address found on the notice of the previous one.
static MOVED: std::sync::Mutex<Option<Option<String>>> = std::sync::Mutex::new(None);

fn is_anime_origin(origin: &str) -> bool {
    origin.strip_prefix("https://anime-sama.").is_some_and(|end| {
        (2..=6).contains(&end.len()) && end.bytes().all(|byte| byte.is_ascii_lowercase())
    })
}

/// "Anime-Sama déménage sur anime-sama.tv" gives the new address. Nothing but
/// a site of that very name is accepted.
fn new_anime_origin(title: &str) -> Option<String> {
    let title = title.to_lowercase();
    if !title.contains("déménage") {
        return None;
    }
    title
        .split(|c: char| c.is_whitespace() || c == '/')
        .map(|word| format!("https://{}", word.trim_matches(|c: char| !c.is_ascii_alphanumeric())))
        .find(|origin| is_anime_origin(origin))
}

fn follow_anime_move(origin: &str) {
    if let Ok(mut moved) = MOVED.lock() {
        *moved = Some(Some(origin.to_string()));
    }
    if let Ok(folder) = super::state::state_dir() {
        let _ = std::fs::write(folder.join(MOVED_FILE), origin);
    }
}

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

#[derive(Clone, Debug, Default)]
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
    /// Verified ClearKey hex key for a CENC DASH stream, empty otherwise.
    pub decryption_key: String,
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
    /// Verified ClearKey hex key when the stream is encrypted CENC DASH.
    pub decryption_key: String,
}

#[derive(Clone, Debug)]
pub struct StreamVariant {
    pub label: String,
    pub width: u32,
    pub height: u32,
    pub bandwidth: u64,
    pub url: String,
    /// Sound of this quality when the playlist keeps it apart, else empty.
    pub audio_url: String,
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
        decryption_key: String::new(),
    }
}

fn play_option(player: Player) -> PlayOption {
    play_option_with_language(player, None)
}

/// These sources have a page per season, whose number is in the title.
fn season_of_page(title: &str) -> String {
    format!("Saison {}", super::skip::anime_season(title))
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

#[cfg(test)]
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
#[cfg(test)]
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

/// Going back to a page opened a moment ago must be instant.
const PAGE_CACHE_LIFETIME: Duration = Duration::from_secs(5 * 60);
const PAGE_CACHE_SIZE: usize = 48;
/// One slow source must not hold the whole home page.
const HOME_SOURCE_TIMEOUT: Duration = Duration::from_secs(15);

type PageCache<T> = Mutex<HashMap<(String, String), (Instant, T)>>;

fn cached_page<T: Clone>(cache: &PageCache<T>, key: &(String, String)) -> Option<T> {
    let cache = cache.lock().ok()?;
    let (at, page) = cache.get(key)?;
    (at.elapsed() < PAGE_CACHE_LIFETIME).then(|| page.clone())
}

fn store_page<T: Clone>(cache: &PageCache<T>, key: (String, String), page: &T) {
    if let Ok(mut cache) = cache.lock() {
        cache.retain(|_, (at, _)| at.elapsed() < PAGE_CACHE_LIFETIME);
        if cache.len() >= PAGE_CACHE_SIZE {
            let oldest = cache.iter().min_by_key(|(_, (at, _))| *at).map(|(key, _)| key.clone());
            if let Some(oldest) = oldest {
                cache.remove(&oldest);
            }
        }
        cache.insert(key, (Instant::now(), page.clone()));
    }
}

fn home_cache_path(language: &str) -> Option<std::path::PathBuf> {
    let name = if language == "en" { "gui-home-2-en.json" } else { "gui-home-2.json" };
    Some(super::state::state_dir().ok()?.join(name))
}

pub(crate) fn home_to_json(feed: &HomeFeed) -> Value {
    let sections: Vec<Value> = feed
        .sections
        .iter()
        // A live schedule is wrong as soon as it is old.
        .filter(|section| section.items.iter().all(|card| card.kind != "live"))
        .map(|section| {
            let items: Vec<Value> = section
                .items
                .iter()
                .map(|card| {
                    json!({
                        "source": card.source,
                        "title": card.title,
                        "url": card.url,
                        "image": card.image,
                        "kind": card.kind,
                        "subtitle": card.subtitle,
                    })
                })
                .collect();
            json!({"title": section.title, "items": items})
        })
        .collect();
    json!({"version": 1, "sections": sections})
}

pub(crate) fn home_from_json(value: &Value) -> HomeFeed {
    let text = |value: &Value, key: &str| value[key].as_str().unwrap_or_default().to_string();
    let sections = value["sections"]
        .as_array()
        .into_iter()
        .flatten()
        .map(|section| HomeSection {
            title: text(section, "title"),
            items: section["items"]
                .as_array()
                .into_iter()
                .flatten()
                .map(|card| MediaCard {
                    source: text(card, "source"),
                    title: text(card, "title"),
                    url: text(card, "url"),
                    image: text(card, "image"),
                    kind: text(card, "kind"),
                    subtitle: text(card, "subtitle"),
                })
                .filter(|card| !card.url.is_empty())
                .collect(),
        })
        .filter(|section: &HomeSection| !section.items.is_empty())
        .collect();
    HomeFeed { sections }
}

/// Home rails of the previous session, shown while the fresh ones load.
pub fn cached_home_feed(language: String) -> HomeFeed {
    home_cache_path(&language)
        .and_then(|path| std::fs::read_to_string(path).ok())
        .and_then(|text| serde_json::from_str::<Value>(&text).ok())
        .map(|value| home_from_json(&value))
        .unwrap_or(HomeFeed {
            sections: Vec::new(),
        })
}

fn store_home_feed(feed: &HomeFeed, language: &str) {
    let Some(path) = home_cache_path(language) else {
        return;
    };
    if feed.sections.is_empty() {
        return;
    }
    if let Some(parent) = path.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    let tmp = path.with_extension("json.tmp");
    if std::fs::write(&tmp, home_to_json(feed).to_string()).is_ok() {
        let _ = std::fs::rename(&tmp, &path);
    }
}

async fn home_source<T, E>(work: impl Future<Output = std::result::Result<T, E>>) -> Option<T> {
    tokio::time::timeout(HOME_SOURCE_TIMEOUT, work)
        .await
        .ok()?
        .ok()
}

/// Independent parts of the home page, in display order.
#[cfg(test)]
const HOME_PARTS: [&str; 4] = ["catalogue", "anime", "anime_vo", "live"];

/// One part of the home page. The app loads them side by side and shows each
/// as soon as it is ready; a source that fails leaves its part empty.
pub async fn home_part(name: String, language: String) -> HomeFeed {
    tokio::task::spawn_blocking(move || {
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .ok()?;
        Some(runtime.block_on(home_part_inner(&name, &language)))
    })
    .await
    .ok()
    .flatten()
    .unwrap_or(HomeFeed {
        sections: Vec::new(),
    })
}

/// Keep the rails for the next launch.
pub fn save_home_feed(feed: HomeFeed, language: String) {
    store_home_feed(&feed, &language);
}

const CATALOGUE_LIMIT: usize = 20;

/// Films, series and films of the moment from French-Stream; Coflix only takes
/// over when French-Stream does not answer.
async fn home_catalogue(
    french: FrenchStream,
    http: Arc<dyn HttpClient>,
) -> (Vec<MediaCard>, Vec<MediaCard>, Vec<MediaCard>) {
    let cards = |source: &str, results: Vec<freeflix_core::SearchResult>, kind: &str| {
        results
            .into_iter()
            .take(CATALOGUE_LIMIT)
            .map(|result| media_card(source, result, kind, source))
            .collect::<Vec<_>>()
    };
    if let Some(latest) = home_source(french.latest()).await {
        return (
            cards("French-Stream", latest.films, "movie"),
            cards("French-Stream", latest.series, "series"),
            cards("French-Stream", latest.popular, "movie"),
        );
    }
    let coflix = Coflix::new(http, super::remote::address("Coflix"));
    let (movies, series) = tokio::join!(
        home_source(coflix.catalog("movies", HOME_LIMIT)),
        home_source(coflix.catalog("series", HOME_LIMIT)),
    );
    (
        cards("Coflix", movies.unwrap_or_default(), "movie"),
        cards("Coflix", series.unwrap_or_default(), "series"),
        Vec::new(),
    )
}

async fn home_part_inner(part: &str, language: &str) -> HomeFeed {
    let Ok(http) = client() else {
        return HomeFeed {
            sections: Vec::new(),
        };
    };
    let mut catalogue = (Vec::new(), Vec::new(), Vec::new());
    let mut anime_planning = None;
    let mut hianime_popular = None;
    let mut live_matches: Option<Vec<super::schedule::SportMatch>> = None;
    match part {
        "catalogue" => {
            let french = FrenchStream::new(http.clone(), super::remote::address("French-Stream"));
            catalogue = home_catalogue(french, http.clone()).await;
            if language == "en" {
                let (films, series, popular) = catalogue;
                catalogue = tokio::join!(
                    super::language::english_cards(&http, films, true),
                    super::language::english_cards(&http, series, false),
                    super::language::english_cards(&http, popular, true),
                );
            }
        }
        "anime" => {
            let anime = AnimeSama::new(http, anime_origin());
            anime_planning = home_source(anime.planning()).await;
        }
        "anime_vo" => {
            let hianime = HiAnime::new(http, super::remote::address("HiAnime"));
            hianime_popular = home_source(hianime.popular(HOME_LIMIT)).await;
        }
        "live" => {
            live_matches = home_source(super::schedule::known_matches()).await;
        }
        _ => {}
    }

    let mut sections = Vec::new();
    let (films, series_cards, popular) = catalogue;

    if !popular.is_empty() {
        sections.push(HomeSection {
            title: "Films du moment".to_string(),
            items: popular,
        });
    }

    if !films.is_empty() {
        sections.push(HomeSection {
            title: "Nouveaux films".to_string(),
            items: films,
        });
    }

    if !series_cards.is_empty() {
        sections.push(HomeSection {
            title: "Nouvelles séries".to_string(),
            items: series_cards,
        });
    }

    if let Some(entries) = anime_planning {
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

    if let Some(results) = hianime_popular {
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

    if let Some(mut matches) = live_matches {
        let now = crate::live::unix_now() as i64;
        let is_live = |event: &super::schedule::SportMatch| {
            event.start <= now && now < event.end.max(event.start + 60)
        };
        matches.retain(|event| is_live(event) || event.start > now);
        matches.sort_by_key(|event| (!is_live(event), event.start));
        let cards: Vec<MediaCard> = matches
            .into_iter()
            .take(HOME_LIMIT)
            .map(|event| {
                let status = if is_live(&event) {
                    "EN DIRECT"
                } else {
                    "À VENIR"
                };
                let channels = event.channels.join(" · ");
                let right = if channels.is_empty() {
                    event.championship.clone()
                } else {
                    format!("{} · {}", event.championship, channels)
                };
                MediaCard {
                    source: event.source,
                    title: format!("{} vs {}", event.home, event.away),
                    url: event.url,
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
    let Some(meta) = cinemeta_meta(http, title, &info.year, kind == "movie").await else {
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

fn opened_pages() -> &'static PageCache<MediaDetail> {
    static PAGES: OnceLock<PageCache<MediaDetail>> = OnceLock::new();
    PAGES.get_or_init(Default::default)
}

/// Complete `info` with what only `known` says.
fn fill_info(info: &mut MediaInfo, known: MediaInfo) {
    for (text, other) in [
        (&mut info.synopsis, known.synopsis),
        (&mut info.year, known.year),
        (&mut info.original_title, known.original_title),
        (&mut info.runtime, known.runtime),
        (&mut info.rating, known.rating),
        (&mut info.status, known.status),
        (&mut info.trailer_url, known.trailer_url),
        (&mut info.quality, known.quality),
    ] {
        if text.is_empty() {
            *text = other;
        }
    }
    for (list, other) in [
        (&mut info.genres, known.genres),
        (&mut info.cast, known.cast),
        (&mut info.directors, known.directors),
        (&mut info.languages, known.languages),
    ] {
        if list.is_empty() {
            *list = other;
        }
    }
}

/// Everything known about a title whose page was just opened.
pub async fn complete_info(source: String, url: String) -> Result<MediaInfo> {
    static DONE: OnceLock<PageCache<()>> = OnceLock::new();
    let done = DONE.get_or_init(Default::default);
    let key = (source.clone(), url.clone());
    let mut page = open_media(source, url.clone()).await?;
    if cached_page(done, &key).is_some() {
        return Ok(page.info);
    }
    let page = tokio::task::spawn_blocking(move || -> Result<MediaDetail> {
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()?;
        runtime.block_on(complete(&mut page))?;
        super::known_pages::remember(&url, &page);
        Ok(page)
    })
    .await??;
    // Only a page already kept: an empty one is asked for again.
    if cached_page(opened_pages(), &key).is_some() {
        store_page(opened_pages(), key.clone(), &page);
        store_page(done, key, &());
    }
    Ok(page.info)
}

/// Load one movie/series/live event. Movie players are inline; series seasons
/// are loaded lazily with `open_season`.
///
/// The cast, the rating and the like may be missing: `complete_info` asks for
/// them, the page does not wait.
pub async fn open_media(source: String, url: String) -> Result<MediaDetail> {
    let pages = opened_pages();
    let key = (source.clone(), url.clone());
    // The links of a match expire within minutes.
    let live = matches!(
        source.as_str(),
        "Live TV" | "live" | "FreeFlix Live" | "FreeFlix Sports" | super::schedule::GUIDE_SOURCE
    );
    if let Some(page) = cached_page(pages, &key).filter(|_| !live) {
        return Ok(page);
    }
    let page = tokio::task::spawn_blocking(move || -> Result<MediaDetail> {
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()?;
        let mut page = runtime.block_on(open_page(source, url.clone()))?;
        if !live {
            // What was found the last time stays on screen meanwhile.
            if let Some(known) = super::known_pages::known_page(page.source.clone(), url.clone()) {
                fill_info(&mut page.info, known.info);
            }
            super::known_pages::remember(&url, &page);
        }
        Ok(page)
    })
    .await??;
    if !live && (!page.players.is_empty() || !page.seasons.is_empty()) {
        store_page(pages, key, &page);
    }
    Ok(page)
}

/// The page with everything known about the title.
#[cfg(test)]
pub(crate) async fn open_media_inner(source: String, url: String) -> Result<MediaDetail> {
    let mut page = open_page(source, url).await?;
    complete(&mut page).await?;
    Ok(page)
}

/// Sources that say little about a title: the rest is asked elsewhere.
const LACONIC: &[&str] = &[
    "Anime-Sama",
    "French-Stream",
    "Coflix",
    "HiAnime",
    "French-Manga",
    "GoldenAnime",
];

/// A live quality from a channel served by both the beIN MENA feeds and
/// YacineTV keeps its source family after an em dash, e.g. "720p — YacineTV".
/// The viewer sheet groups the qualities by that suffix and recommends the
/// first group, which the Rust side already put forward.
fn with_source_group(name: String, quality: &crate::reezn_live::Quality) -> String {
    if quality.group.is_empty() {
        name
    } else {
        format!("{name} — {}", quality.group)
    }
}

pub(crate) async fn complete(page: &mut MediaDetail) -> Result<()> {
    if LACONIC.contains(&page.source.as_str()) {
        enrich_media_info(&client()?, &page.title, &page.kind, &mut page.info).await;
    }
    Ok(())
}

/// The page as its source gives it: its players, its seasons and its names,
/// without the four requests that the cast and the rating may cost.
pub(crate) async fn open_page(source: String, url: String) -> Result<MediaDetail> {
    let url = super::state::current_address(&source, &url);
    let http = client()?;
    match source.as_str() {
        super::schedule::GUIDE_SOURCE => {
            // The channels announced by beIN, matched with those of the Live
            // TV catalogue. Only streams whose picture can be measured are
            // kept; all equivalent streams of a channel are proposed, then
            // French feeds come first, then the Qatar ones.
            let labels = match super::schedule::guide_match(&url).await {
                Ok(found) => found.channels,
                Err(_) => Vec::new(),
            };
            let candidates = crate::reezn_live::guide_channels(&labels).await;
            let with_height = |name: &str| {
                name.split('p')
                    .next()
                    .is_some_and(|height| {
                        !height.is_empty()
                            && height.bytes().all(|byte| byte.is_ascii_digit())
                    })
            };
            let resolved = futures::future::join_all(candidates.into_iter().map(
                |(label, channels)| {
                    let http = http.clone();
                    async move {
                        let found = futures::future::join_all(channels.into_iter().map(
                            |channel| {
                                let http = http.clone();
                                async move {
                                    let qualities =
                                        crate::reezn_live::qualities(&http, &channel)
                                            .await;
                                    let known: Vec<_> = qualities
                                        .into_iter()
                                        .filter(|quality| with_height(&quality.name))
                                        .collect();
                                    if known.is_empty() {
                                        None
                                    } else {
                                        Some((channel, known))
                                    }
                                }
                            },
                        ))
                        .await;
                        let found: Vec<_> = found.into_iter().flatten().collect();
                        if found.is_empty() {
                            None
                        } else {
                            Some((label, found))
                        }
                    }
                },
            ))
            .await;
            let mut resolved: Vec<(
                String,
                Vec<(
                    crate::api::live_tv::LiveTvChannel,
                    Vec<crate::reezn_live::Quality>,
                )>,
            )> = resolved.into_iter().flatten().collect();
            resolved.sort_by_key(|(label, _)| {
                let lower = label.to_lowercase();
                if lower.contains("(france)") {
                    0
                } else if lower.contains("moyen-orient")
                    || lower.contains("moyen orient")
                    || lower.contains("middle east")
                {
                    1
                } else {
                    2
                }
            });
            let height_of = |name: &str| -> u32 {
                name.split('p')
                    .next()
                    .and_then(|height| height.parse().ok())
                    .unwrap_or(0)
            };
            let mut players = Vec::new();
            let mut seen = std::collections::HashSet::new();
            for (label, found) in resolved {
                let mut entries = Vec::new();
                for (channel, qualities) in found {
                    // Two labels of the guide can point at the same catalogue
                    // feed: show it once.
                    if !seen.insert(channel.id.clone()) {
                        continue;
                    }
                    for quality in qualities {
                        entries.push((channel.clone(), quality));
                    }
                }
                if entries.is_empty() {
                    continue;
                }
                // Best definition first among the equivalent streams of the
                // selected channel, the recommended source before the others.
                entries.sort_by(|left, right| {
                    right
                        .1
                        .recommended
                        .cmp(&left.1.recommended)
                        .then_with(|| height_of(&right.1.name).cmp(&height_of(&left.1.name)))
                });
                let mut counts: HashMap<(String, String), usize> = HashMap::new();
                // A live provider can expose several qualities through the
                // same stable source marker (YacineTV). Keep each quality,
                // but still hide an exact duplicate of the same stream.
                let mut seen_urls = std::collections::HashSet::new();
                for (channel, quality) in entries {
                    let base = quality
                        .name
                        .split(" (")
                        .next()
                        .unwrap_or(&quality.name)
                        .to_string();
                    if !seen_urls.insert((
                        quality.source.url.clone(),
                        quality.group.clone(),
                        base.clone(),
                    )) {
                        continue;
                    }
                    let count = counts
                        .entry((quality.group.clone(), base.clone()))
                        .or_insert(0);
                    *count += 1;
                    let name = if *count == 1 {
                        base
                    } else {
                        format!("{base} ({count})")
                    };
                    players.push(PlayOption {
                        name: format!("{} · {}", label, with_source_group(name, &quality)),
                        headers: header_list(crate::reezn_live::source_headers(
                            &channel,
                            &quality.source,
                        )),
                        url: quality.source.url,
                        language: String::new(),
                        slot_json: String::new(),
                        decryption_key: quality.decryption_key,
                    });
                }
            }
            Ok(MediaDetail {
                source,
                title: String::new(),
                url,
                image: String::new(),
                kind: "live".to_string(),
                info: MediaInfo::default(),
                players,
                seasons: Vec::new(),
            })
        }
        "FreeFlix Sports" => {
            let ids = super::schedule::match_channels(&url).await?;
            let found = crate::reezn_live::find_channels(&ids).await;
            if found.is_empty() {
                bail!("aucune chaîne disponible pour ce match");
            }
            let resolved = futures::future::join_all(found.into_iter().map(|channel| {
                let http = http.clone();
                async move {
                    let qualities = crate::reezn_live::qualities(&http, &channel).await;
                    (channel, qualities)
                }
            }))
            .await;
            let mut players = Vec::new();
            for (channel, qualities) in resolved {
                for quality in qualities {
                    let quality_name = with_source_group(quality.name.clone(), &quality);
                    players.push(PlayOption {
                        name: format!("{} · {}", channel.name, quality_name),
                        headers: header_list(crate::reezn_live::source_headers(
                            &channel,
                            &quality.source,
                        )),
                        url: quality.source.url,
                        language: String::new(),
                        slot_json: String::new(),
                        decryption_key: quality.decryption_key,
                    });
                }
            }
            if players.is_empty() {
                bail!("aucune chaîne du match ne répond");
            }
            Ok(MediaDetail {
                source,
                title: String::new(),
                url,
                image: String::new(),
                kind: "live".to_string(),
                info: MediaInfo::default(),
                players,
                seasons: Vec::new(),
            })
        }
        "FreeFlix Live" => {
            let channel = crate::reezn_live::find_channel(&url).await?;
            let players = crate::reezn_live::qualities(&http, &channel)
                .await
                .into_iter()
                .map(|quality| {
                    let name = with_source_group(quality.name.clone(), &quality);
                    PlayOption {
                        headers: header_list(crate::reezn_live::source_headers(
                            &channel,
                            &quality.source,
                        )),
                        name,
                        url: quality.source.url,
                        language: String::new(),
                        slot_json: String::new(),
                        decryption_key: quality.decryption_key,
                    }
                })
                .collect();
            Ok(MediaDetail {
                source,
                title: channel.name,
                url,
                image: channel.logo,
                kind: "live".to_string(),
                info: MediaInfo::default(),
                players,
                seasons: Vec::new(),
            })
        }
        "Anime-Sama" => {
            let anime = AnimeSama::new(http.clone(), anime_origin());
            let mut series = anime.series(&url).await?;
            let mut url = url;
            if let Some(origin) = new_anime_origin(&series.title) {
                // They moved again: remember where, and open the same page.
                follow_anime_move(&origin);
                url = super::state::current_address(&source, &url);
                series = AnimeSama::new(http.clone(), origin).series(&url).await?;
            }
            let info = media_info(&series.metadata);
            let detail = MediaDetail {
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
            Ok(detail)
        }
        "French-Stream" => {
            let french = FrenchStream::new(http.clone(), super::remote::address("French-Stream"));
            // Best effort: a slow sitemap must not block the page.
            let seasons =
                tokio::time::timeout(Duration::from_secs(25), french.seasons_for(&url));
            let (content, all_seasons) = futures::future::join(french.content(&url), seasons).await;
            match content? {
                FrenchContent::Movie(movie) => {
                    let info = media_info(&movie.metadata);
                    let detail = MediaDetail {
                        source,
                        title: movie.title,
                        url,
                        image: movie.image,
                        kind: "movie".to_string(),
                        info,
                        players: movie.players.into_iter().map(play_option).collect(),
                        seasons: Vec::new(),
                    };
                    Ok(detail)
                }
                FrenchContent::Season(season) => {
                    let all_seasons = all_seasons.unwrap_or_default();
                    // The episodes came with the page: not a second time.
                    let page_id = |url: &str| {
                        let last = url.trim_end_matches('/').rsplit('/').next().unwrap_or("");
                        last.split('-').next().unwrap_or("").to_string()
                    };
                    let here = all_seasons
                        .iter()
                        .map(|choice| choice.url.clone())
                        .find(|other| page_id(other) == page_id(&url))
                        .unwrap_or_else(|| url.clone());
                    keep_season(&source, &here, &french_season(season.clone(), here.clone()));
                    let info = media_info(&season.metadata);
                    let title = season.title.clone();
                    let season_refs = if all_seasons.is_empty() {
                        vec![SeasonRef {
                            title: season.title,
                            url: url.clone(),
                        }]
                    } else {
                        all_seasons
                            .into_iter()
                            .map(|choice| SeasonRef {
                                title: format!("Saison {}", choice.n),
                                url: choice.url,
                            })
                            .collect()
                    };
                    let detail = MediaDetail {
                        source,
                        title,
                        url: url.clone(),
                        image: season.image,
                        kind: "series".to_string(),
                        info,
                        players: Vec::new(),
                        seasons: season_refs,
                    };
                    Ok(detail)
                }
            }
        }
        "Coflix" => {
            let coflix = Coflix::new(http.clone(), super::remote::address("Coflix"));
            match coflix.content(&url).await? {
                CoflixContent::Movie(movie) => {
                    let info = media_info(&movie.metadata);
                    let detail = MediaDetail {
                        source,
                        title: movie.title,
                        url,
                        image: movie.image,
                        kind: "movie".to_string(),
                        info,
                        players: movie.players.into_iter().map(play_option).collect(),
                        seasons: Vec::new(),
                    };
                    Ok(detail)
                }
                CoflixContent::Series(series) => {
                    let info = media_info(&series.metadata);
                    let detail = MediaDetail {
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
                    Ok(detail)
                }
            }
        }
        "HiAnime" => {
            let hianime = HiAnime::new(http.clone(), super::remote::address("HiAnime"));
            let show = hianime.show(&url).await?;
            keep_season(&source, &url, &hianime_season(show.clone(), url.clone()));
            let detail_title = show.title.clone();
            let info = media_info(&show.metadata);
            let detail = MediaDetail {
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
                        title: season_of_page(&detail_title),
                        url,
                    }]
                },
            };
            Ok(detail)
        }
        "French-Manga" => {
            let source_client = FrenchManga::new(http.clone(), super::remote::address("French-Manga"));
            let show = source_client.show(&url).await?;
            keep_season(&source, &url, &manga_season(show.clone(), url.clone()));
            let detail_title = show.title.clone();
            let info = media_info(&show.metadata);
            let episodes = show.languages.values().map(Vec::len).sum::<usize>();
            let detail = MediaDetail {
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
                        title: season_of_page(&detail_title),
                        url,
                    }]
                },
            };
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
                bail!("La fiche de ce titre ne répond pas. Réessaie dans un instant.");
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
            let detail = MediaDetail {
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
            Ok(detail)
        }
        "Live TV" | "live" => {
            let streams = live::match_streams(&http, &url).await?;
            let players = streams
                .into_iter()
                .map(|stream| PlayOption {
                    name: stream.name,
                    url: stream.url,
                    headers: header_list(stream.headers),
                    language: String::new(),
                    slot_json: String::new(),
                    decryption_key: String::new(),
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
    language: String,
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
            language,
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
    language: String,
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
    // The pages are opened without their cast: only the players are needed.
    let movie = season_title.eq_ignore_ascii_case("movie")
        || (source == "Coflix" && series_url.contains("/film/"));
    if movie {
        let detail = open_page(source.clone(), series_url.clone()).await?;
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
        let detail = open_page(source.clone(), series_url.clone()).await?;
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
    let episodes: Vec<EpisodeOption> = in_version_first(season.groups, &language, &episode_url)
        .into_iter()
        .flat_map(|group| group.episodes)
        .collect();
    // A source may have written its title otherwise since then.
    let found = episodes
        .iter()
        .find(|episode| episode.title == episode_title)
        .or_else(|| episodes.iter().find(|one| !one.url.is_empty() && one.url == episode_url))
        .cloned();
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
    let key = (source.clone(), url.clone());
    if let Some(page) = cached_page(opened_seasons(), &key) {
        return Ok(page);
    }
    let page = tokio::task::spawn_blocking(move || -> Result<SeasonDetail> {
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()?;
        runtime.block_on(open_season_inner(source, url))
    })
    .await??;
    keep_season(&key.0, &key.1, &page);
    Ok(page)
}

fn opened_seasons() -> &'static PageCache<SeasonDetail> {
    static SEASONS: OnceLock<PageCache<SeasonDetail>> = OnceLock::new();
    SEASONS.get_or_init(Default::default)
}

/// For a page opened again, now or another day.
fn keep_season(source: &str, url: &str, season: &SeasonDetail) {
    if season.groups.is_empty() {
        return;
    }
    store_page(opened_seasons(), (source.to_string(), url.to_string()), season);
    super::known_pages::remember_season(source, url, season);
}

fn french_season(season: freeflix_core::Season, url: String) -> SeasonDetail {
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
    SeasonDetail {
        title: season.title,
        url,
        groups,
    }
}

fn hianime_season(show: freeflix_sources::hianime::HiAnimeShow, url: String) -> SeasonDetail {
    let episodes: Vec<_> =
        show.episodes.into_iter().map(|episode| (episode.title, episode.url)).collect();
    SeasonDetail {
        title: season_of_page(&show.title),
        url,
        groups: english_versions(&episodes, show.dubbed),
    }
}

fn manga_season(show: freeflix_sources::french_manga::FrenchMangaShow, url: String) -> SeasonDetail {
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
    SeasonDetail {
        title: season_of_page(&show.title),
        url,
        groups,
    }
}

pub(crate) async fn open_season_inner(source: String, url: String) -> Result<SeasonDetail> {
    let url = super::state::current_address(&source, &url);
    let http = client()?;
    match source.as_str() {
        "Anime-Sama" => {
            let anime = AnimeSama::new(http, anime_origin());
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
            let french = FrenchStream::new(http, super::remote::address("French-Stream"));
            let FrenchContent::Season(season) = french.content(&url).await? else {
                bail!("cet épisode n'est pas une saison");
            };
            Ok(french_season(season, url))
        }
        "HiAnime" => {
            let hianime = HiAnime::new(http, super::remote::address("HiAnime"));
            let show = hianime.show(&url).await?;
            Ok(hianime_season(show, url))
        }
        "French-Manga" => {
            let source_client = FrenchManga::new(http.clone(), super::remote::address("French-Manga"));
            let show = source_client.show(&url).await?;
            Ok(manga_season(show, url))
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
                .ok_or_else(|| anyhow!("La fiche de ce titre ne répond pas. Réessaie dans un instant."))?;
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
            let episodes: Vec<_> = (1..=count)
                .map(|episode| (format!("Episode {episode}"), format!("anilist:{id}:{episode}")))
                .collect();
            Ok(SeasonDetail {
                title: "Saison 1".to_string(),
                url,
                groups: english_versions(&episodes, episodes.len()),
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
            let coflix = Coflix::new(http, super::remote::address("Coflix"));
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

/// The subtitled and the dubbed episodes apart, as VOSTFR and VF are: the
/// version is written at the end of the address of the episode.
fn english_versions(episodes: &[(String, String)], dubbed: usize) -> Vec<LanguageEpisodes> {
    [("SUB", episodes.len()), ("DUB", dubbed)]
        .into_iter()
        .map(|(language, count)| LanguageEpisodes {
            language: language.to_string(),
            episodes: episodes
                .iter()
                .take(count)
                .map(|(title, url)| EpisodeOption {
                    title: title.clone(),
                    url: format!("{url}#{}", language.to_lowercase()),
                    players: Vec::new(),
                })
                .collect(),
        })
        .filter(|group| !group.episodes.is_empty())
        .collect()
}

/// Address of an episode and its version: "sub", "dub", or empty for both.
fn split_version(url: &str) -> (&str, &str) {
    match url.rsplit_once('#') {
        Some((address, version @ ("sub" | "dub"))) => (address, version),
        _ => (url, ""),
    }
}

/// The version being watched first, then the others.
fn in_version_first(groups: Vec<LanguageEpisodes>, language: &str, url: &str) -> Vec<LanguageEpisodes> {
    let wanted = if language.is_empty() { split_version(url).1 } else { language };
    let (mut first, others): (Vec<_>, Vec<_>) = groups
        .into_iter()
        .partition(|group| !wanted.is_empty() && group.language.eq_ignore_ascii_case(wanted));
    first.extend(others);
    first
}

pub(crate) async fn episode_players_inner(source: String, url: String) -> Result<Vec<PlayOption>> {
    let http = client()?;
    match source.as_str() {
        "HiAnime" => {
            let hianime = HiAnime::new(http, super::remote::address("HiAnime"));
            let (id, version) = split_version(&url);
            let versions = if version.is_empty() { vec!["sub", "dub"] } else { vec![version] };
            let players = hianime.episode_players_in(id, &versions).await?;
            Ok(players.into_iter().map(play_option).collect())
        }
        "GoldenAnime" => {
            let (address, version) = split_version(&url);
            let Some((id, episode)) = anilist_url(address) else {
                bail!("identifiant AniList invalide");
            };
            let media = anilist::media(&http, id)
                .await
                .ok_or_else(|| anyhow!("média AniList introuvable"))?;
            let golden = GoldenAnime::new(http);
            let players = golden
                .extract_vo(Some(&media.title), Some(id), episode.unwrap_or(1))
                .await;
            let players: Vec<_> = players
                .into_iter()
                .map(play_option)
                .map(|mut player| {
                    // The original voices, with English subtitles.
                    if player.language == "VO" {
                        player.language = "SUB".to_string();
                    }
                    player
                })
                .filter(|player| {
                    version.is_empty() || player.language.eq_ignore_ascii_case(version)
                })
                .collect();
            if players.is_empty() {
                bail!("aucun lecteur GoldenAnime pour cet épisode");
            }
            Ok(players)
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
                .ok_or_else(|| anyhow!("La fiche de ce titre ne répond pas. Réessaie dans un instant."))?;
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
            let coflix = Coflix::new(http, super::remote::address("Coflix"));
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
    language: String,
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
            language,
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
    language: String,
) -> Result<Option<NextEpisode>> {
    if episode_title.trim().is_empty() || season_url.trim().is_empty() {
        return Ok(None);
    }
    // The page of the season was often opened a moment ago.
    let key = (source.clone(), season_url);
    let season = match cached_page(opened_seasons(), &key) {
        Some(season) => season,
        None => {
            let season = open_season_inner(key.0.clone(), key.1.clone()).await?;
            keep_season(&key.0, &key.1, &season);
            season
        }
    };
    // Never from the end of a version to the beginning of another.
    let episodes = in_version_first(season.groups, &language, &episode_url)
        .into_iter()
        .map(|group| group.episodes)
        .find(|episodes| {
            let number = |title: &str| leading_episode_number(title).or_else(|| last_number(title));
            episodes.iter().any(|episode| {
                episode.title == episode_title
                    || number(&episode.title).is_some_and(|n| number(&episode_title) == Some(n))
            })
        })
        .unwrap_or_default();
    let mut index = episodes
        .iter()
        .position(|episode| episode.title == episode_title)
        .or_else(|| {
            episodes.iter().position(|one| !one.url.is_empty() && one.url == episode_url)
        });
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
    let _ = (series_title, season_title, series_url, episode_url, image);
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

pub(crate) async fn resolve_play_inner(source: String, option: PlayOption) -> Result<StreamResult> {
    if source == "FreeFlix Live"
        || source == "FreeFlix Sports"
        || source == super::schedule::GUIDE_SOURCE
    {
        let http = client()?;
        let base_headers: Vec<(String, String)> = option
            .headers
            .iter()
            .map(|header| (header.name.clone(), header.value.clone()))
            .collect();
        let resolved = crate::reezn_live::resolve_stream(&http, &option.url, &base_headers)
            .await
            .map_err(|_| anyhow::anyhow!("flux FreeFlix indisponible"))?;
        if resolved.dash {
            let decryption_key = if option.decryption_key.trim().is_empty() {
                String::new()
            } else {
                crate::reezn_live::verified_dash_key(
                    &http,
                    &resolved.url,
                    &resolved.headers,
                    &option.decryption_key,
                )
                .await
                .map_err(|_| anyhow::anyhow!("flux FreeFlix protégé indisponible"))?
            };
            return Ok(StreamResult {
                url: resolved.url,
                headers: header_list(resolved.headers),
                decryption_key,
            });
        }
        let url = crate::live_proxy::publish(&resolved.url, &resolved.headers)?;
        return Ok(StreamResult {
            url,
            headers: Vec::new(),
            decryption_key: String::new(),
        });
    }
    if source == "Live TV" || source == "live" {
        let headers: Vec<(String, String)> = option
            .headers
            .iter()
            .map(|header| (header.name.clone(), header.value.clone()))
            .collect();
        let url = crate::live_proxy::publish(&option.url, &headers)?;
        return Ok(StreamResult {
            url,
            headers: Vec::new(),
            decryption_key: String::new(),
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
            decryption_key: String::new(),
        });
    }
    let http = client()?;
    if !option.slot_json.trim().is_empty() {
        let slot: Slot = serde_json::from_str(&option.slot_json)
            .map_err(|error| anyhow!("slot Anime-Sama invalide: {error}"))?;
        let anime = AnimeSama::new(http.clone(), anime_origin());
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
                decryption_key: String::new(),
            });
        }
        // The web page of a player is not a video: say so, to try the next one.
        bail!("ce lecteur n'a pas donné de vidéo");
    }
    let origin = match source.as_str() {
        "Anime-Sama" => anime_origin(),
        other => super::remote::address(other),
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
        decryption_key: String::new(),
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

/// What a player really delivers.
#[derive(Clone, Debug)]
pub struct StreamProbe {
    /// Qualities of the playlist, best first; empty for a single file.
    pub variants: Vec<StreamVariant>,
    /// Address of the quality that was checked, empty for a single file.
    pub checked: String,
    /// What to give the player for it: a local copy of its playlist when
    /// possible, else the same address.
    pub play_url: String,
}

/// 1920x800 is the "1080p" of a wide film.
pub(crate) fn nominal_height(width: u32, height: u32) -> u32 {
    let wanted = height.max(width * 9 / 16);
    [2160, 1440, 1080, 720, 576, 480, 360, 240]
        .into_iter()
        .find(|step| wanted + step / 20 >= *step)
        .unwrap_or(wanted)
}

const PROBE_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(14);

/// Whether the service refused the link of the live stream being watched.
#[flutter_rust_bridge::frb(sync)]
pub fn live_link_refused(address: String) -> bool {
    crate::live_proxy::refused(&address)
}

/// What the connection gives to the videos.
pub struct VideoTraffic {
    /// Received since the application started.
    pub bytes: u64,
    /// Time during which something was asked, in milliseconds.
    pub busy_ms: u64,
    /// Bits per second of the quality being read, 0 when it is not known.
    pub rate: u64,
    /// For how long the piece to be shown has not come, in milliseconds.
    pub lost_ms: u64,
    /// Bytes that the piece being waited for still misses.
    pub left: u64,
}

/// `address`: what was given to the player.
#[flutter_rust_bridge::frb(sync)]
pub fn video_traffic(address: String) -> VideoTraffic {
    let (bytes, busy) = crate::ahead::traffic();
    let relay = playlist_server::relay_of(&address);
    VideoTraffic {
        bytes,
        busy_ms: busy.as_millis() as u64,
        rate: relay.as_ref().map_or(0, |relay| relay.rate()),
        lost_ms: match &relay {
            Some(relay) => relay.lost().as_millis() as u64,
            None => playlist_server::whole_of(&address).map_or(0, |whole| whole.lost().as_millis() as u64),
        },
        left: relay.map_or(0, |relay| relay.left()),
    }
}

/// Go on with another quality of the video given at `address`, without
/// opening it again: from the next piece, or from the one shown at the second
/// `at` when it is not negative (infinite: from the one the player waits for,
/// however little of it came). Gives the time where the new quality begins,
/// -1 when no other quality can follow in this video, -3 when this one cannot,
/// -2 when it did not answer.
pub async fn switch_quality(address: String, quality_url: String, at: f64) -> f64 {
    let Some(relay) = playlist_server::relay_of(&address) else {
        // The same file behind a new link.
        let Some(whole) = playlist_server::whole_of(&address) else { return -1.0 };
        let renewed = tokio::task::spawn_blocking(move || {
            freeflix_http::block_on_io(async move { whole.renew(&quality_url).await })
        });
        return if matches!(renewed.await, Ok(Ok(true))) { 0.0 } else { -1.0 };
    };
    tokio::task::spawn_blocking(move || {
        freeflix_http::block_on_io(async move {
            relay.switch(&quality_url, (at >= 0.0).then_some(at)).await
        })
    })
    .await
    .ok()
    .and_then(Result::ok)
    .map_or(-2.0, |found| match found {
        Ok(start) => start,
        Err(crate::ahead::Refusal::Never) => -1.0,
        Err(crate::ahead::Refusal::Unfit) => -3.0,
        Err(crate::ahead::Refusal::NotNow) => -2.0,
    })
}

/// The player was just told to read again from another place: free it from the
/// piece that it is waiting for.
#[flutter_rust_bridge::frb(sync)]
pub fn release_piece(address: String) {
    if let Some(relay) = playlist_server::relay_of(&address) {
        relay.release();
    }
}

/// Check that a stream delivers video, down to its first piece. mpv takes up
/// to half a minute to find out that a link is dead, one player at a time;
/// this runs on several players at once. `max_height` is the quality that
/// will be opened (0 for the best), or a lower one when the connection cannot
/// hold more than `max_rate` bits per second (0 when nobody knows), unless
/// `quality_url` names one.
pub async fn probe_stream(
    url: String,
    headers: Vec<Header>,
    max_height: u32,
    max_rate: u64,
    quality_url: String,
) -> Result<StreamProbe> {
    tokio::task::spawn_blocking(move || {
        freeflix_http::block_on_io(async {
            tokio::time::timeout(PROBE_TIMEOUT, probe_stream_inner(&url, &headers, max_height, max_rate, &quality_url))
                .await
                .map_err(|_| anyhow!("La source met trop de temps à répondre."))?
        })
        .map_err(|error| anyhow!("{error}"))?
    })
    .await?
}

pub(crate) async fn probe_stream_inner(
    url: &str,
    headers: &[Header],
    max_height: u32,
    max_rate: u64,
    quality_url: &str,
) -> Result<StreamProbe> {
    let http = WreqHttpClient::new().map_err(|error| anyhow!("{error}"))?;
    let pairs: Vec<(&str, &str)> = headers
        .iter()
        .map(|header| (header.name.as_str(), header.value.as_str()))
        .collect();
    let lower = url.to_ascii_lowercase();
    if !lower.contains("m3u8")
        && !lower.contains("/master.txt")
        && !(is_page(&lower) && is_playlist(&http, url, &pairs).await)
    {
        let mut play_url = url.to_string();
        if lower.split('?').next().is_some_and(|path| path.ends_with(".mpd")) {
            // A DASH list is a text, like the error pages refused below.
            let list = http.get_with_headers(url, &pairs).await?;
            if list.status != 200 || !list.body.contains("<MPD") {
                bail!("http status {}", list.status);
            }
        } else {
            let (hidden, whole) = beginning(&http, url, &pairs).await?;
            if hidden {
                bail!("Le flux ne démarre pas.");
            }
            if let Some((size, kind)) = whole {
                let headers: Vec<(String, String)> =
                    headers.iter().map(|header| (header.name.clone(), header.value.clone())).collect();
                if let Some(address) = playlist_server::publish_whole(url, &headers, size, &kind) {
                    play_url = address;
                }
            }
        }
        return Ok(StreamProbe { variants: Vec::new(), checked: String::new(), play_url });
    }
    let master = playlist(&http, url, &pairs).await?;
    let variants = parse_hls_variants(url, &master)?;
    let chosen = variants
        .iter()
        .find(|variant| !quality_url.is_empty() && variant.url == quality_url)
        .or_else(|| {
            variants.iter().find(|variant| {
                (max_height == 0 || nominal_height(variant.width, variant.height) <= max_height)
                    && (max_rate == 0 || variant.bandwidth <= max_rate)
            })
        })
        // Some lists end with the sound alone.
        .or(variants.iter().rev().find(|variant| variant.height > 0))
        .or(variants.last());
    let (address, body) = match chosen {
        Some(variant) => (
            variant.url.as_str(),
            playlist(&http, &variant.url, &pairs).await?,
        ),
        None => (url, master),
    };
    let mut segments = body
        .lines()
        .map(str::trim)
        .filter(|line| !line.is_empty() && !line.starts_with('#'));
    // The first piece of a live stream may vanish while we ask for it.
    let segment = if body.contains("#EXT-X-ENDLIST") {
        segments.next()
    } else {
        segments.last()
    };
    let segment = segment
        .ok_or_else(|| anyhow!("Cette vidéo est vide."))?;
    let segment = url::Url::parse(address)?.join(segment)?.to_string();
    let sound = chosen.map(|variant| variant.audio_url.as_str()).unwrap_or("");
    let (video, sound_body) = tokio::join!(first_piece(&http, &segment, &pairs), async {
        if sound.is_empty() {
            return Ok(String::new());
        }
        playlist(&http, sound, &pairs).await
    });
    let hidden = video?;
    let sound_body = sound_body?;
    let headers: Vec<(String, String)> = headers
        .iter()
        .map(|header| (header.name.clone(), header.value.clone()))
        .collect();
    let mut play_url = if hidden {
        playlist_server::publish_undisguised(address, &body, &headers)
            .ok_or_else(|| anyhow!("Le flux ne démarre pas."))?
    } else {
        playlist_server::publish(address, &body, &headers).unwrap_or_else(|| address.to_string())
    };
    if !sound.is_empty() {
        // Picture and sound in one address: mpv opens and keeps them together.
        let sound_url =
            playlist_server::publish(sound, &sound_body, &headers).unwrap_or_else(|| sound.to_string());
        play_url = playlist_server::publish_pair(&play_url, &sound_url)
            .ok_or_else(|| anyhow!("serveur local indisponible"))?;
    }
    Ok(StreamProbe {
        checked: chosen
            .map(|variant| variant.url.clone())
            .unwrap_or_default(),
        play_url,
        variants,
    })
}

pub(crate) async fn playlist(http: &WreqHttpClient, url: &str, pairs: &[(&str, &str)]) -> Result<String> {
    let response = http.get_with_headers(url, pairs).await?;
    if response.status != 200 || !response.body.trim_start().starts_with("#EXTM3U") {
        bail!("http status {}", response.status);
    }
    Ok(disguise::with_signature(url, response.body))
}

/// Whether the video is hidden behind a picture. An error page served as a
/// success is refused.
fn is_page(address: &str) -> bool {
    address.split('?').next().is_some_and(|path| path.ends_with(".php"))
}

/// Whether an address that does not say so gives a playlist: Xtremestream.
/// mpv would refuse it under that name.
async fn is_playlist(http: &WreqHttpClient, url: &str, pairs: &[(&str, &str)]) -> bool {
    let Ok(mut response) = http.open(url, pairs).await else {
        return false;
    };
    let mut start = Vec::new();
    while start.len() < 7 {
        match response.chunk().await {
            Ok(Some(piece)) => start.extend_from_slice(&piece),
            _ => break,
        }
    }
    response.status == 200 && start.starts_with(b"#EXTM3U")
}

async fn first_piece(http: &WreqHttpClient, url: &str, pairs: &[(&str, &str)]) -> Result<bool> {
    Ok(beginning(http, url, pairs).await?.0)
}

/// Whether it hides behind a picture, then its size and its kind.
async fn beginning(
    http: &WreqHttpClient,
    url: &str,
    pairs: &[(&str, &str)],
) -> Result<(bool, Option<(u64, String)>)> {
    let mut response = http.open(url, pairs).await?;
    if !matches!(response.status, 200 | 206) {
        bail!("http status {}", response.status);
    }
    let whole = response
        .length
        .filter(|_| response.status == 200)
        .map(|size| (size, response.content_type.clone()));
    let mut start = Vec::new();
    while let Some(piece) = response.chunk().await? {
        start.extend_from_slice(&piece);
        if !disguise::is_disguised(&start) {
            return Ok((false, whole));
        }
        if disguise::video_start(&start).is_some() {
            return Ok((true, None));
        }
        if start.len() > disguise::SEARCHED {
            break;
        }
    }
    bail!("Le flux ne démarre pas.")
}

/// Default sound playlist of each `EXT-X-MEDIA` audio group.
fn hls_audio_groups(base: &url::Url, body: &str) -> std::collections::HashMap<String, String> {
    let attribute = |line: &str, name: &str| {
        line.split_once(&format!("{name}=\""))
            .and_then(|(_, rest)| rest.split_once('"'))
            .map(|(value, _)| value.to_string())
    };
    let mut groups = std::collections::HashMap::new();
    for line in body.lines().map(str::trim) {
        if !line.starts_with("#EXT-X-MEDIA:") || !line.contains("TYPE=AUDIO") {
            continue;
        }
        // Without an address, the sound is inside the video itself.
        let (Some(group), Some(uri)) = (attribute(line, "GROUP-ID"), attribute(line, "URI")) else {
            continue;
        };
        let Ok(url) = base.join(&uri) else { continue };
        if line.contains("DEFAULT=YES") || !groups.contains_key(&group) {
            groups.insert(group, url.to_string());
        }
    }
    groups
}

fn parse_hls_variants(master_url: &str, body: &str) -> Result<Vec<StreamVariant>> {
    if !body.contains("#EXT-X-STREAM-INF") {
        return Ok(Vec::new());
    }
    let base = url::Url::parse(master_url).map_err(|error| anyhow!("URL du manifeste: {error}"))?;
    let mut variants = Vec::new();
    let mut pending: Option<(u64, u32, u32, Option<String>, String)> = None;
    let audio = hls_audio_groups(&base, body);
    for raw_line in body.lines() {
        let line = raw_line.trim();
        if let Some(attributes) = line.strip_prefix("#EXT-X-STREAM-INF:") {
            let mut bandwidth = 0u64;
            let mut width = 0u32;
            let mut height = 0u32;
            let mut name: Option<String> = None;
            let mut group = String::new();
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
                    "AUDIO" => group = value.to_string(),
                    "NAME" if !value.is_empty() => name = Some(value.to_string()),
                    _ => {}
                }
            }
            pending = Some((bandwidth, width, height, name, group));
        } else if pending.is_some() && !line.is_empty() && !line.starts_with('#') {
            let Some((bandwidth, width, height, name, group)) = pending.take() else {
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
                audio_url: audio.get(&group).cloned().unwrap_or_default(),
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
    use futures::StreamExt;

    /// Every player of a film, checked down to the first piece of video.
    /// PROBE="source|url|episode" picks another title.
    #[tokio::test]
    #[ignore = "live: VixSrc in English, read by mpv"]
    async fn live_vixsrc_speaks_english() {
        use super::*;
        let http: Arc<dyn HttpClient> = Arc::new(WreqHttpClient::new().unwrap());
        let players = GoldenMs::new(http)
            .extract("Fight Club", Some("550"), Some("tt0137523"), None, None, None, true)
            .await;
        println!("VIX all {:?}", players.iter().map(|player| &player.name).collect::<Vec<_>>());
        let player = players.iter().find(|player| player.name == "VixSrc").expect("VixSrc");
        let headers: Vec<Header> = player
            .headers
            .iter()
            .map(|(name, value)| Header { name: name.clone(), value: value.clone() })
            .collect();
        let probe = probe_stream_inner(&player.url, &headers, 1080, 0, "").await.expect("probe");
        assert!(!probe.variants.is_empty());
        for variant in &probe.variants {
            println!("VIX {} sound {}", variant.label, variant.audio_url);
            assert!(variant.audio_url.contains("rendition=eng"));
        }
        let status = std::process::Command::new("timeout")
            .args(["40", "mpv", "--no-config", "--vo=null", "--ao=null", "--frames=100", "--really-quiet"])
            .arg("--http-header-fields=Referer: https://vixsrc.to/")
            .arg("--demuxer-lavf-o=extension_picky=0,allowed_extensions=ALL")
            .arg(&probe.play_url)
            .status()
            .expect("mpv");
        println!("VIX played {} : {status}", probe.play_url);
        assert!(status.success());
    }

    #[tokio::test]
    #[ignore = "network"]
    async fn live_probe_players() {
        let target = std::env::var("PROBE")
            .unwrap_or_else(|_| "GoldenMS|goldenms:movie:tt22084616|".to_string());
        let mut parts = target.split('|');
        let source = parts.next().unwrap().to_string();
        let url = parts.next().unwrap().to_string();
        let episode = parts.next().unwrap_or_default().to_string();
        let started = Instant::now();
        let players = if episode.is_empty() {
            open_media_inner(source.clone(), url).await.unwrap().players
        } else {
            episode_players_inner(source.clone(), episode).await.unwrap()
        };
        println!("PROBE {} players {:?}", players.len(), started.elapsed());
        let checks = players.into_iter().map(|player| {
            let source = source.clone();
            async move {
                let started = Instant::now();
                let name = format!("{} {}", player.name, player.language);
                let link = tokio::time::timeout(
                    Duration::from_secs(25),
                    resolve_play_inner(source, player),
                )
                .await;
                let resolved = started.elapsed();
                let (host, result) = match link {
                    Ok(Ok(stream)) => {
                        let host: String = stream.url.chars().take(60).collect();
                        let probe = probe_stream(stream.url, stream.headers, 0, 0, String::new()).await;
                        let text = match probe {
                            Ok(probe) => format!(
                                "OK {:?}",
                                probe.variants.iter().map(|v| v.height).collect::<Vec<_>>()
                            ),
                            Err(error) => format!("KO {error}"),
                        };
                        (host, text)
                    }
                    Ok(Err(error)) => (String::new(), format!("LINK {error}")),
                    Err(_) => (String::new(), "LINK timeout".to_string()),
                };
                println!(
                    "PROBE {name} | {host} | {result:.150} | link {resolved:.1?} total {:.1?}",
                    started.elapsed()
                );
                result.starts_with("OK")
            }
        });
        let results: Vec<bool> = futures::stream::iter(checks)
            .buffer_unordered(4)
            .collect()
            .await;
        println!("PROBE {}/{}", results.iter().filter(|ok| **ok).count(), results.len());
    }

    #[test]
    fn the_new_address_is_read_on_the_notice() {
        let read = |title: &str| new_anime_origin(title);
        assert_eq!(
            read("Anime-Sama déménage sur anime-sama.tv").as_deref(),
            Some("https://anime-sama.tv")
        );
        assert_eq!(read("Le grand déménagement"), None);
        assert_eq!(read("Psyren"), None);
        assert_eq!(read("Anime-Sama déménage sur anime-sama.evil.com"), None);
        assert_eq!(read("On déménage sur autre-site.tv"), None);
    }

    #[test]
    fn wide_films_keep_their_usual_quality_name() {
        assert_eq!(nominal_height(1920, 800), 1080);
        assert_eq!(nominal_height(1280, 534), 720);
        assert_eq!(nominal_height(3840, 2160), 2160);
        assert_eq!(nominal_height(854, 480), 480);
        assert_eq!(nominal_height(0, 720), 720);
    }

    #[test]
    fn pictures_and_error_pages_are_not_videos() {
        assert!(disguise::is_disguised(b"\x89PNG\r\n\x1a\n...."));
        assert!(disguise::is_disguised(b"\n<html>"));
        assert!(!disguise::is_disguised(b"\x47\x40\x11\x10"));
        assert!(!disguise::is_disguised(b"\0\0\0\x20ftypisom"));
    }

    #[test]
    fn separate_sound_follows_its_quality() {
        let body = "#EXTM3U\n\
            #EXT-X-MEDIA:TYPE=AUDIO,GROUP-ID=\"a\",NAME=\"x\",URI=\"other.m3u8\"\n\
            #EXT-X-MEDIA:TYPE=AUDIO,GROUP-ID=\"a\",NAME=\"y\",DEFAULT=YES,URI=\"main.m3u8\"\n\
            #EXT-X-STREAM-INF:BANDWIDTH=2,RESOLUTION=1920x1080,AUDIO=\"a\"\nhd.m3u8\n\
            #EXT-X-STREAM-INF:BANDWIDTH=1,RESOLUTION=640x360\nsd.m3u8\n";
        let variants = parse_hls_variants("https://h.example/v/master.m3u8", body).unwrap();
        assert_eq!(variants[0].audio_url, "https://h.example/v/main.m3u8");
        assert_eq!(variants[1].audio_url, "");
    }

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
        let feed = crate::api::media::whole_home().await;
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
        let feed = crate::api::media::whole_home().await;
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
    /// Which English providers give a stream today, and how fast.
    #[tokio::test(flavor = "multi_thread")]
    #[ignore = "live network"]
    async fn live_english_sources_give_streams() {
        use crate::api::media::{episode_players, open_media, open_season, resolve_play};
        let cases = [
            ("GoldenMS", "goldenms:movie:tt0458352", "movie"),
            ("GoldenMS", "goldenms:series:tt9813792", "series"),
            ("HiAnime", "", "anime"),
            ("GoldenAnime", "anilist:16498", "anime"),
        ];
        let tasks = cases.map(|(source, url, kind)| {
            tokio::spawn(async move {
                let started = std::time::Instant::now();
                let mut url = url.to_string();
                if source == "HiAnime" {
                    let hits = crate::api::search::search_source(
                        "attack on titan".into(),
                        source.into(),
                        false,
                    )
                    .await;
                    match hits {
                        Ok(hits) if !hits.is_empty() => url = hits[0].url.clone(),
                        other => return println!("{source}: search {other:?}"),
                    }
                }
                let page = match open_media(source.into(), url.clone()).await {
                    Ok(page) => page,
                    Err(error) => return println!("{source} {kind}: page {error}"),
                };
                println!("{source} {kind}: page {:?}, {} seasons", started.elapsed(), page.seasons.len());
                let mut players = page.players;
                if let Some(season) = page.seasons.first() {
                    let season = match open_season(source.into(), season.url.clone()).await {
                        Ok(season) => season,
                        Err(error) => return println!("{source} {kind}: season {error}"),
                    };
                    for group in &season.groups {
                        println!("{source} {kind}: {} {} ep", group.language, group.episodes.len());
                    }
                    let Some(episode) = season.groups.first().and_then(|g| g.episodes.first())
                    else {
                        return println!("{source} {kind}: no episode");
                    };
                    players = episode.players.clone();
                    if players.is_empty() {
                        match episode_players(source.into(), episode.url.clone()).await {
                            Ok(found) => players = found,
                            Err(error) => return println!("{source} {kind}: episode {error}"),
                        }
                    }
                }
                println!("{source} {kind}: {} players {:?}", players.len(), started.elapsed());
                for player in players.into_iter().take(6) {
                    let name = format!("{} {}", player.name, player.language);
                    let outcome = tokio::time::timeout(
                        std::time::Duration::from_secs(25),
                        resolve_play(source.into(), player),
                    )
                    .await;
                    match outcome {
                        Ok(Ok(stream)) => println!("{source} {kind}: OK {name} {}", &stream.url[..stream.url.len().min(110)]),
                        Ok(Err(error)) => println!("{source} {kind}: KO {name}: {error}"),
                        Err(_) => println!("{source} {kind}: KO {name}: too slow"),
                    }
                }
            })
        });
        for task in tasks {
            let _ = task.await;
        }
    }

    /// Every player of every source, down to its first piece of video.
    /// AUDIT=French-Stream limits it to one source, AUDIT_ALL=1 keeps the
    /// players of the same host instead of three of each.
    #[tokio::test(flavor = "multi_thread")]
    #[ignore = "live network"]
    async fn live_audit_of_every_player() {
        use crate::api::media::{episode_players, open_media, open_season, probe_stream, resolve_play, Header, PlayOption};
        use std::time::Duration;

        async fn players_of(source: &str, url: &str) -> anyhow::Result<Vec<PlayOption>> {
            let page = open_media(source.into(), url.into()).await?;
            let Some(season) = page.seasons.first() else {
                return Ok(page.players);
            };
            let season = open_season(source.into(), season.url.clone()).await?;
            let mut players = Vec::new();
            for group in season.groups {
                // Neither the first nor the last: often special cases.
                let Some(episode) = group.episodes.get(1).or(group.episodes.first()) else {
                    continue;
                };
                let found = if episode.players.is_empty() {
                    episode_players(source.into(), episode.url.clone()).await?
                } else {
                    episode.players.clone()
                };
                players.extend(found.into_iter().map(|mut player| {
                    if player.language.is_empty() {
                        player.language = group.language.clone();
                    }
                    player
                }));
            }
            Ok(players)
        }

        /// With AUDIT_MPV=1, whether mpv really shows two seconds of it, set up
        /// like in the application.
        async fn picture(url: &str, headers: &[Header]) -> String {
            if std::env::var("AUDIT_MPV").is_err() {
                return "not shown".into();
            }
            let mut command = std::process::Command::new("timeout");
            command.args(["40", "mpv", "--no-config", "--vo=null", "--ao=null", "--length=2", "--msg-level=all=error"]);
            command.arg("--demuxer-lavf-o=extension_picky=0,allowed_extensions=ALL");
            for header in headers {
                command.arg(format!("--http-header-fields-append={}: {}", header.name, header.value));
            }
            command.arg("--").arg(url);
            match tokio::task::spawn_blocking(move || command.output()).await {
                Ok(Ok(out)) if out.status.success() => "shown".into(),
                Ok(Ok(out)) => format!(
                    "NOT SHOWN {}",
                    String::from_utf8_lossy(&out.stdout).lines().next().unwrap_or("too slow")
                ),
                _ => "no mpv".into(),
            }
        }

        let only = std::env::var("AUDIT").unwrap_or_default();
        let every = std::env::var("AUDIT_ALL").is_ok();
        let cases = [
            ("Anime-Sama", "naruto"),
            ("Anime-Sama", "jujutsu kaisen"),
            ("Anime-Sama", "solo leveling"),
            ("French-Stream", "tracker"),
            ("French-Stream", "from"),
            ("French-Stream", "inception"),
            ("French-Stream", "oppenheimer"),
            ("Coflix", "from"),
            ("Coflix", "inception"),
            ("Coflix", "oppenheimer"),
            ("HiAnime", "naruto"),
            ("HiAnime", "solo leveling"),
            ("French-Manga", "naruto"),
            ("French-Manga", "solo leveling"),
            ("GoldenMS", "goldenms:movie:tt1375666"),
            ("GoldenMS", "goldenms:series:tt9813792"),
            ("GoldenAnime", "anilist:16498"),
            ("GoldenAnime", "anilist:151807"),
        ];
        let tasks = cases
            .into_iter()
            .filter(|(source, _)| only.is_empty() || *source == only)
            .map(|(source, title)| {
                tokio::spawn(async move {
                    let mut urls = vec![(title.to_string(), title.to_string())];
                    if !title.contains(':') {
                        let hits = crate::api::search::search_source(title.into(), source.into(), false).await;
                        let mut hits = match hits {
                            Ok(hits) => hits,
                            Err(error) => return println!("AUDIT {source} | {title} | - | SEARCH {error}"),
                        };
                        hits.sort_by_key(|hit| !hit.title.to_lowercase().starts_with(title));
                        urls = hits.into_iter().take(1).map(|hit| (hit.title, hit.url)).collect();
                    }
                    let Some((name, url)) = urls.pop() else {
                        return println!("AUDIT {source} | {title} | - | SEARCH nothing");
                    };
                    let players = match tokio::time::timeout(Duration::from_secs(45), players_of(source, &url)).await {
                        Ok(Ok(players)) => players,
                        Ok(Err(error)) => return println!("AUDIT {source} | {name} | - | PAGE {error}"),
                        Err(_) => return println!("AUDIT {source} | {name} | - | PAGE too slow"),
                    };
                    if players.is_empty() {
                        return println!("AUDIT {source} | {name} | - | PAGE no player");
                    }
                    let mut seen = std::collections::HashMap::new();
                    for player in players {
                        let host = url::Url::parse(&player.url)
                            .ok()
                            .and_then(|url| url.host_str().map(str::to_string))
                            .unwrap_or_default();
                        let label = format!("{} {} [{host}]", player.name, player.language);
                        let count = seen.entry(format!("{host}{}", player.name)).or_insert(0);
                        *count += 1;
                        if *count > 2 && !every {
                            continue;
                        }
                        let started = std::time::Instant::now();
                        let address = player.url.clone();
                        let stream = tokio::time::timeout(
                            Duration::from_secs(25),
                            resolve_play(source.into(), player),
                        );
                        let outcome = match stream.await {
                            Err(_) => "RESOLVE too slow".to_string(),
                            Ok(Err(error)) => format!("RESOLVE {error}"),
                            Ok(Ok(stream)) => {
                                let headers = stream.headers.clone();
                                match probe_stream(stream.url.clone(), stream.headers, 360, 0, String::new()).await {
                                    Ok(probe) => format!("OK {} qualities, {}", probe.variants.len(), picture(&probe.play_url, &headers).await),
                                    Err(error) => format!("STREAM {error} <- {}", stream.url.chars().take(130).collect::<String>()),
                                }
                            }
                        };
                        let outcome = outcome.replace('\n', " ").chars().take(260).collect::<String>();
                        let suffix = if outcome.starts_with("OK") { String::new() } else { format!(" @ {address}") };
                        println!("AUDIT {source} | {name} | {label} | {outcome} | {:.1}s{suffix}", started.elapsed().as_secs_f32());
                    }
                })
            })
            .collect::<Vec<_>>();
        for task in tasks {
            let _ = task.await;
        }
    }

    /// A French-Stream page whose usual address is blocked on some networks:
    /// every season must open, and its players must give a link.
    #[tokio::test]
    #[ignore = "live network"]
    async fn live_blocked_mirror_page_opens() {
        let url = "https://fs26.lol/15108580-game-of-thrones-saison-1-streaming-complet-vf-vostfr.html";
        let started = std::time::Instant::now();
        let page = crate::api::media::open_media("French-Stream".into(), url.into())
            .await
            .unwrap();
        println!("page: {} seasons in {:?}", page.seasons.len(), started.elapsed());
        assert!(page.seasons.len() >= 8);
        let season = crate::api::media::open_season(
            "French-Stream".into(),
            page.seasons[0].url.clone(),
        )
        .await
        .unwrap();
        println!("season 1: {} languages in {:?}", season.groups.len(), started.elapsed());
        assert!(season.groups.iter().any(|group| !group.episodes.is_empty()));
    }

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
        let feed = crate::api::media::whole_home().await;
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
            String::new(),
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

#[cfg(test)]
mod home_cache_tests {
    use super::*;

    #[test]
    fn home_cache_roundtrip_drops_live_events() {
        let card = |kind: &str| MediaCard {
            source: "Coflix".to_string(),
            title: "From".to_string(),
            url: "https://coflix.ac/serie/from/".to_string(),
            image: "https://img/from.jpg".to_string(),
            kind: kind.to_string(),
            subtitle: "Coflix · Série".to_string(),
        };
        let feed = HomeFeed {
            sections: vec![
                HomeSection {
                    title: "Séries".to_string(),
                    items: vec![card("series")],
                },
                HomeSection {
                    title: "Live TV".to_string(),
                    items: vec![card("live")],
                },
            ],
        };
        let loaded = home_from_json(&home_to_json(&feed));
        assert_eq!(loaded.sections.len(), 1);
        assert_eq!(loaded.sections[0].title, "Séries");
        assert_eq!(loaded.sections[0].items[0].image, "https://img/from.jpg");
        assert!(home_from_json(&json!({"sections": 3})).sections.is_empty());
    }
}

#[cfg(test)]
async fn whole_home() -> HomeFeed {
    let parts = futures::future::join_all(HOME_PARTS.map(|part| home_part(part.to_string(), "fr".to_string()))).await;
    HomeFeed {
        sections: parts.into_iter().flat_map(|feed| feed.sections).collect(),
    }
}

#[cfg(test)]
mod version_tests {
    use super::*;

    fn season() -> Vec<LanguageEpisodes> {
        let episodes: Vec<_> =
            (1..=3).map(|n| (format!("Episode {n}"), format!("10{n}"))).collect();
        english_versions(&episodes, 2)
    }

    #[test]
    fn subtitled_and_dubbed_are_apart() {
        let groups = season();
        assert_eq!(groups.len(), 2);
        assert_eq!((groups[0].language.as_str(), groups[0].episodes.len()), ("SUB", 3));
        assert_eq!((groups[1].language.as_str(), groups[1].episodes.len()), ("DUB", 2));
        assert_eq!(split_version(&groups[1].episodes[0].url), ("101", "dub"));
        assert_eq!(split_version("anilist:5:2#sub"), ("anilist:5:2", "sub"));
        // History of before: no version, and an address with its own mark.
        assert_eq!(split_version("101"), ("101", ""));
        assert_eq!(split_version("/a#panel=2"), ("/a#panel=2", ""));
        assert_eq!(english_versions(&[("Episode 1".into(), "1".into())], 0).len(), 1);
    }

    #[test]
    fn the_version_being_watched_goes_on() {
        let first = |language: &str, url: &str| {
            in_version_first(season(), language, url)[0].language.clone()
        };
        assert_eq!(first("DUB", ""), "DUB");
        assert_eq!(first("", "102#dub"), "DUB");
        assert_eq!(first("SUB", "102#dub"), "SUB");
        assert_eq!(first("", ""), "SUB");
        assert_eq!(first("VF", ""), "SUB");
    }

    #[tokio::test(flavor = "multi_thread")]
    #[ignore = "live"]
    async fn live_english_versions() {
        let list = [("HiAnime", "https://hianime.at/attack-on-titan-240"), ("GoldenAnime", "anilist:16498")];
        for (source, page) in list {
            let season = open_season(source.into(), page.into()).await.unwrap();
            for group in &season.groups {
                let url = group.episodes[1].url.clone();
                let started = std::time::Instant::now();
                let players = episode_players(source.into(), url.clone()).await.unwrap_or_default();
                println!("VERSION {source} {} {} ep. {url} {:?}", group.language, group.episodes.len(), started.elapsed());
                for player in players {
                    let link = resolve_play(source.into(), player.clone()).await;
                    println!("VERSION    {} [{}] {}", player.name, player.language, link.is_ok());
                    assert_eq!(player.language, group.language);
                }
                let next = next_episode(source.into(), "x".into(), season.title.clone(), page.into(),
                    group.episodes[0].title.clone(), page.into(), String::new(), String::new(), group.language.clone())
                    .await.unwrap().unwrap();
                println!("VERSION    suivant {} {}", next.episode_title, next.episode_url);
                assert_eq!(next.episode_url, url);
            }
        }
    }
}

/// Every title of the home page, as if it had been clicked.
#[cfg(test)]
mod home_audit {
    use super::*;
    use futures::StreamExt;
    use std::time::Duration;

    async fn works(source: &str, player: PlayOption) -> std::result::Result<(), String> {
        let label = format!("{} {}", player.name, player.language);
        let host = url::Url::parse(&player.url).ok().and_then(|u| u.host_str().map(str::to_string));
        let attempt = async {
            let stream = resolve_play(source.into(), player).await?;
            probe_stream(stream.url, stream.headers, 0, 0, String::new()).await
        };
        match tokio::time::timeout(Duration::from_secs(25), attempt).await {
            Ok(Ok(_)) => Ok(()),
            Ok(Err(error)) => Err(format!("{label} [{}] {error}", host.unwrap_or_default())),
            Err(_) => Err(format!("{label} [{}] too slow", host.unwrap_or_default())),
        }
    }

    async fn first_players(source: &str, url: &str) -> Result<(Vec<PlayOption>, String, String)> {
        let page = open_media(source.into(), url.into()).await?;
        let Some(season) = page.seasons.first() else {
            return Ok((page.players, "Film".into(), page.title));
        };
        let opened = open_season(source.into(), season.url.clone()).await?;
        for group in opened.groups {
            for episode in group.episodes {
                let players = if episode.players.is_empty() {
                    episode_players(source.into(), episode.url).await.unwrap_or_default()
                } else {
                    episode.players
                };
                if !players.is_empty() {
                    return Ok((players, season.title.clone(), episode.title));
                }
            }
        }
        Ok((Vec::new(), season.title.clone(), String::new()))
    }

    async fn check(rail: String, card: MediaCard) -> String {
        let head = format!("HOME {rail} | {} | {}", card.source, card.title);
        let found = tokio::time::timeout(Duration::from_secs(40), first_players(&card.source, &card.url)).await;
        let (players, season, episode) = match found {
            Err(_) => return format!("BAD {head} | PAGE too slow {}", card.url),
            Ok(Err(error)) => return format!("BAD {head} | PAGE {error} {}", card.url),
            Ok(Ok(found)) => found,
        };
        let total = players.len();
        let language = players.first().map(|player| player.language.clone()).unwrap_or_default();
        let results = futures::future::join_all(
            players.into_iter().take(6).map(|player| works(&card.source, player)),
        )
        .await;
        let good = results.iter().filter(|result| result.is_ok()).count();
        if good > 0 {
            return format!("GOOD {head} | {good}/{total}");
        }
        let why: Vec<_> = results.into_iter().filter_map(|r| r.err()).map(|e| e.chars().take(110).collect::<String>()).collect();
        let more = super::super::elsewhere::look_elsewhere(&card.source, &card.title, &season, &episode, &language).await;
        let count = more.len();
        let others = futures::future::join_all(more.into_iter().take(8).map(|player| works(&card.source, player))).await;
        let saved = others.iter().filter(|result| result.is_ok()).count();
        format!("{} {head} | 0/{total} | ailleurs {saved}/{count} | {} | {}", if saved > 0 { "SAVED" } else { "BAD" }, card.url, why.join(" ; "))
    }

    #[tokio::test(flavor = "multi_thread")]
    #[ignore = "live network"]
    async fn live_every_home_title() {
        let shard: usize = std::env::var("PART").ok().and_then(|p| p.parse().ok()).unwrap_or(0);
        let mut cards = Vec::new();
        for part in ["catalogue", "anime", "anime_vo"] {
            for section in home_part(part.into(), std::env::var("HOME_LANG").unwrap_or("fr".into())).await.sections {
                cards.extend(section.items.into_iter().map(|card| (section.title.clone(), card)));
            }
        }
        println!("TOTAL {}", cards.len());
        let cards = cards.into_iter().enumerate().filter(|(n, (rail, _))| n % 3 == shard && rail.contains(&std::env::var("RAIL").unwrap_or_default())).map(|(_, c)| c);
        let mut done = futures::stream::iter(cards.map(|(rail, card)| check(rail, card))).buffer_unordered(std::env::var("AT_ONCE").ok().and_then(|n| n.parse().ok()).unwrap_or(3));
        while let Some(line) = done.next().await {
            println!("{}", line.replace('\n', " "));
        }
    }

    /// ONE="Source url" : every player of one page, one after the other.
    #[tokio::test(flavor = "multi_thread")]
    #[ignore = "live network"]
    async fn live_one_page() {
        let one = std::env::var("ONE").unwrap_or_default();
        let (source, url) = one.split_once(' ').unwrap();
        let (players, season, episode) = match first_players(source, url).await {
            Ok(found) => found,
            Err(error) => return println!("ONE page {error}"),
        };
        println!("ONE {season} {episode} {}", players.len());
        for player in players {
            let started = std::time::Instant::now();
            let name = format!("{} {} {}", player.name, player.language, player.url);
            let stream = tokio::time::timeout(Duration::from_secs(25), resolve_play(source.into(), player)).await;
            let outcome = match stream {
                Err(_) => "RESOLVE slow".to_string(),
                Ok(Err(error)) => format!("RESOLVE {error}"),
                Ok(Ok(stream)) => match probe_stream(stream.url.clone(), stream.headers, 0, 0, String::new()).await {
                    Ok(probe) => format!("OK {:?}", probe.variants.iter().map(|v| v.height).collect::<Vec<_>>()),
                    Err(error) => format!("STREAM {error} <- {}", stream.url),
                },
            };
            println!("ONE {name} | {:.1}s | {}", started.elapsed().as_secs_f32(), outcome.replace('\n', " "));
        }
    }
}
