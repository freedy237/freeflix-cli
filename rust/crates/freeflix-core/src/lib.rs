//! Shared domain types for the FreeFlix Rust core.
//!
//! The desktop/mobile app (Flutter) and the terminal client (Python/Rich) are
//! meant to consume the same engine. Keep these types UI-agnostic.

use serde::{Deserialize, Serialize};
use thiserror::Error;

use std::collections::BTreeMap;

/// Placeholder URL used by indirect Anime-Sama players (signed API/lien rows).
pub const ANIME_SAMA_SIGNED_SENTINEL: &str = "anime-sama:signed";

#[derive(Debug, Error, Clone)]
pub enum Error {
    #[error("http error: {0}")]
    Http(String),
    #[error("parse error: {0}")]
    Parse(String),
    #[error("unexpected HTTP status {status} for {url}")]
    Status { status: u16, url: String },
    #[error("not found: {0}")]
    NotFound(String),
    #[error("unsupported: {0}")]
    Unsupported(String),
    #[error("other error: {0}")]
    Other(String),
}

pub type Result<T> = std::result::Result<T, Error>;

/// Collapse whitespace (newlines, NBSP, tabs) like the Python TUI's clean_text.
pub fn clean_text(value: &str) -> String {
    value.split_whitespace().collect::<Vec<_>>().join(" ")
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct SeasonChoice {
    pub n: u32,
    pub url: String,
    #[serde(default)]
    pub poster: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq, Default)]
pub struct SearchResult {
    pub title: String,
    pub url: String,
    /// Poster URL (absolute when we could resolve it).
    #[serde(default)]
    pub image: String,
    #[serde(default)]
    pub genres: Vec<String>,
    /// Season picker for cards that group several seasons (French-Stream).
    #[serde(default)]
    pub seasons: Vec<SeasonChoice>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct SeasonAccess {
    pub title: String,
    pub url: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct EpisodeAccess {
    pub title: String,
    pub url: String,
}

/// Editorial metadata shared by every source and both clients. Missing values
/// are empty, never "Unknown": the UI decides how to present unknown data.
#[derive(Debug, Clone, Serialize, Deserialize, Default, PartialEq, Eq)]
pub struct MediaMetadata {
    #[serde(default)]
    pub synopsis: String,
    #[serde(default)]
    pub genres: Vec<String>,
    #[serde(default)]
    pub year: String,
    #[serde(default)]
    pub original_title: String,
    #[serde(default)]
    pub cast: Vec<String>,
    #[serde(default)]
    pub directors: Vec<String>,
    #[serde(default)]
    pub runtime: String,
    #[serde(default)]
    pub rating: String,
    #[serde(default)]
    pub status: String,
    #[serde(default)]
    pub trailer_url: String,
    #[serde(default)]
    pub quality: String,
    #[serde(default)]
    pub languages: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct Series {
    pub title: String,
    pub url: String,
    #[serde(default)]
    pub image: String,
    #[serde(default)]
    pub genres: Vec<String>,
    #[serde(default)]
    pub seasons: Vec<SeasonAccess>,
    #[serde(default)]
    pub metadata: MediaMetadata,
}

/// How an indirect Anime-Sama player gets its real URL.
#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq, Default)]
#[serde(rename_all = "lowercase")]
pub enum SlotMode {
    /// `/api/player/sign` → `/player/...` → `/api/player/resolve`.
    #[default]
    Sign,
    /// `/api/lien.php` (12/11/2026 mirror format).
    Lien,
}

/// The metadata carried by an Anime-Sama indirect player slot.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq, Default)]
pub struct Slot {
    /// 1-based episode number.
    pub ep: u32,
    /// 1-based reader index (`lecteur`).
    pub lecteur: u32,
    #[serde(default)]
    pub mode: SlotMode,
    #[serde(default)]
    pub lien_id: Option<String>,
    #[serde(default)]
    pub jeton: Option<String>,
    /// Season URL this slot belongs to (the resolver signs against it).
    #[serde(default)]
    pub season_url: String,
    /// Host advertised in `epsMeta` (for display/diagnostics).
    #[serde(default)]
    pub host: Option<String>,
    /// Row flagged as deleted by `epsMeta`.
    #[serde(default)]
    pub dead: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct Player {
    pub name: String,
    pub url: String,
    /// Language/version advertised by the source (VF, VOSTFR, VO…), if any.
    #[serde(default)]
    pub language: String,
    /// Headers required by the stream host (Referer, Origin…).
    #[serde(default)]
    pub headers: Vec<(String, String)>,
    /// Present for indirect Anime-Sama slots.
    #[serde(default)]
    pub slot: Option<Slot>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct Episode {
    pub title: String,
    pub players: Vec<Player>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct Season {
    pub title: String,
    pub url: String,
    /// Poster shown above the episode list (empty when the source has none).
    #[serde(default)]
    pub image: String,
    #[serde(default)]
    pub metadata: MediaMetadata,
    /// Languages in display order.
    #[serde(default)]
    pub languages: Vec<String>,
    /// language code -> episodes.
    #[serde(default)]
    pub episodes: BTreeMap<String, Vec<Episode>>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct ResolvedStream {
    pub url: String,
    /// Headers the player should send with the stream (may be empty).
    #[serde(default)]
    pub headers: Vec<(String, String)>,
}
