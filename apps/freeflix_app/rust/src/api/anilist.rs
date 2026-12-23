//! AniList account integration exposed to Flutter.
//!
//! The desktop app and the terminal share `progress.json`; the token lives
//! under the `anilist_token` key and every other key is preserved. Requests
//! are read-only except for `anilistUpdateProgress`, which saves an episode
//! progress on the user's AniList list.
//!
//! # Behavior and limits
//!
//! * Without a token, `anilistStatus` reports an unconnected state and no
//!   network request is made. `anilistContinue` returns an empty list and
//!   `anilistUpdateProgress` returns `false` without any network mutation.
//! * An invalid/expired token, a network outage or a GraphQL error is reported
//!   as not connected (status) / empty list (continue) / `false` (progress).
//!   The token itself is never logged and only travels in the `Authorization`
//!   header of authenticated requests.
//! * Public trending results do not use the token.
//! * `anilistContinue` first validates the token with `Viewer`, then reads the
//!   `CURRENT` list (`MediaListCollection`). `nextEpisode` is 0 when the
//!   progress has already reached a known episode count.
//! * Progress sync is best-effort: a failed AniList update never interrupts
//!   playback or local history persistence.

use std::future::Future;
use std::sync::Arc;

use anyhow::{anyhow, Result};
use freeflix_http::{HttpClient, WreqHttpClient};
use freeflix_sources::anilist as source;
use serde_json::Value;

use super::state;

const TOKEN_KEY: &str = "anilist_token";

/// Result of `anilistStatus` used by the Settings screen.
#[derive(Clone, Debug)]
pub struct AniListStatus {
    pub connected: bool,
    /// True when a non-empty token is stored, even if it did not validate.
    pub has_token: bool,
    pub user_id: i64,
    pub username: String,
    pub avatar: String,
    /// Human-readable state (connected, no token, invalid token/outage).
    pub message: String,
}

/// One entry of the "Continuer depuis AniList" rail.
#[derive(Clone, Debug)]
pub struct AniListContinueEntry {
    pub media_id: i64,
    pub title: String,
    pub image: String,
    /// Episodes marked as watched on AniList.
    pub progress: u32,
    /// Next episode to watch; 0 when the known episode count is reached.
    pub next_episode: u32,
    pub episodes: u32,
    pub format: String,
    pub year: String,
}

/// Public AniList catalogue item (used for the optional trending rail).
#[derive(Clone, Debug)]
pub struct AniListMediaItem {
    pub id: i64,
    pub title: String,
    pub title_romaji: String,
    pub title_english: String,
    pub title_native: String,
    pub image: String,
    pub synopsis: String,
    pub genres: Vec<String>,
    pub year: String,
    pub episodes: u32,
    pub format: String,
    pub status: String,
    pub rating: String,
    pub studios: Vec<String>,
    pub season: String,
}

fn token_from_progress(progress: &Value) -> String {
    progress
        .get(TOKEN_KEY)
        .and_then(Value::as_str)
        .map(str::trim)
        .unwrap_or("")
        .to_string()
}

fn set_token_in_progress(progress: &mut Value, token: &str) -> Result<()> {
    let object = progress
        .as_object_mut()
        .ok_or_else(|| anyhow!("progress.json n'est pas un objet"))?;
    object.insert(
        TOKEN_KEY.to_string(),
        Value::String(token.trim().to_string()),
    );
    Ok(())
}

pub(crate) fn read_token() -> String {
    token_from_progress(&state::load_progress())
}

/// Store (or clear, with an empty token) the AniList token in `progress.json`
/// while preserving every other key.
pub fn save_ani_list_token(token: String) -> Result<()> {
    let _guard = state::progress_lock();
    let mut progress = state::load_progress();
    set_token_in_progress(&mut progress, &token)?;
    state::save_progress(&progress)
}

/// Run an HTTP future on a short-lived Tokio runtime, matching the other FFI
/// entry points. Returns `None` if the runtime or browser client cannot start.
async fn run_http<T, F, Fut>(make: F) -> Option<T>
where
    T: Send + 'static,
    F: FnOnce(Arc<dyn HttpClient>) -> Fut + Send + 'static,
    Fut: Future<Output = T> + Send + 'static,
{
    tokio::task::spawn_blocking(move || {
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .ok()?;
        let client = WreqHttpClient::new().ok()?;
        let http: Arc<dyn HttpClient> = Arc::new(client);
        Some(runtime.block_on(make(http)))
    })
    .await
    .ok()
    .flatten()
}

fn disconnected(has_token: bool) -> AniListStatus {
    AniListStatus {
        connected: false,
        has_token,
        user_id: 0,
        username: String::new(),
        avatar: String::new(),
        message: if has_token {
            "Token AniList invalide ou AniList injoignable.".to_string()
        } else {
            "Aucun token AniList configuré.".to_string()
        },
    }
}

/// Validate the stored token with AniList `Viewer` and return the account state.
pub async fn anilist_status() -> AniListStatus {
    let token = read_token();
    if token.is_empty() {
        return disconnected(false);
    }
    let viewer = run_http(move |http| async move { source::viewer(&http, &token).await })
        .await
        .flatten();
    match viewer {
        Some(viewer) => AniListStatus {
            connected: true,
            has_token: true,
            user_id: viewer.id,
            username: viewer.name,
            avatar: viewer.avatar,
            message: "Connecté à AniList.".to_string(),
        },
        None => disconnected(true),
    }
}

/// The user's `CURRENT` AniList anime list, formatted for the home rail.
///
/// Returns an empty vector without a token, on an invalid token or on any
/// network/GraphQL failure.
pub async fn anilist_continue() -> Vec<AniListContinueEntry> {
    let token = read_token();
    if token.is_empty() {
        return Vec::new();
    }
    let entries = run_http(move |http| async move {
        let Some(viewer) = source::viewer(&http, &token).await else {
            return Vec::new();
        };
        if viewer.id <= 0 {
            return Vec::new();
        }
        source::user_watching(&http, &token, viewer.id).await
    })
    .await
    .unwrap_or_default();

    entries
        .into_iter()
        .map(|entry| {
            let next_episode = if entry.episodes > 0 && entry.progress >= entry.episodes {
                0
            } else {
                entry.progress.saturating_add(1)
            };
            AniListContinueEntry {
                media_id: entry.media_id,
                title: entry.title,
                image: entry.image,
                progress: entry.progress,
                next_episode,
                episodes: entry.episodes,
                format: entry.format,
                year: entry.year,
            }
        })
        .collect()
}

/// Save the watched episode count for a media id on the user's AniList list.
///
/// Returns `false` without making any network request when no token is
/// configured, and `false` when AniList rejects the mutation (for example an
/// expired token). Local playback and history are never affected by this.
pub async fn anilist_update_progress(media_id: i64, progress: u32) -> bool {
    let token = read_token();
    if token.is_empty() {
        return false;
    }
    run_http(
        move |http| async move { source::update_progress(&http, &token, media_id, progress).await },
    )
    .await
    .unwrap_or(false)
}

/// Public AniList trending anime (no token is sent).
pub async fn anilist_trending(limit: u32) -> Vec<AniListMediaItem> {
    let entries =
        run_http(move |http| async move { source::trending(&http, limit as usize).await })
            .await
            .unwrap_or_default();

    entries
        .into_iter()
        .map(|media| AniListMediaItem {
            id: media.id,
            title: media.title,
            title_romaji: media.title_romaji,
            title_english: media.title_english,
            title_native: media.title_native,
            image: media.image,
            synopsis: media.synopsis,
            genres: media.genres,
            year: media.year,
            episodes: media.episodes,
            format: media.format,
            status: media.status,
            rating: media.rating,
            studios: media.studios,
            season: media.season,
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn token_roundtrip_preserves_other_progress_keys() {
        let mut progress = json!({
            "anime_language": "fr",
            "history": { "Coflix|Show": { "series_title": "Show" } },
            "anilist_mappings": { "GoldenAnime|Show": 42 },
        });

        set_token_in_progress(&mut progress, "  secret-token  ").expect("set token");

        assert_eq!(token_from_progress(&progress), "secret-token");
        assert_eq!(progress["anime_language"], "fr");
        assert_eq!(progress["history"]["Coflix|Show"]["series_title"], "Show");
        assert_eq!(progress["anilist_mappings"]["GoldenAnime|Show"], 42);

        set_token_in_progress(&mut progress, "").expect("clear token");
        assert!(token_from_progress(&progress).is_empty());
        assert_eq!(progress["anime_language"], "fr");
    }

    #[test]
    fn missing_token_is_empty() {
        assert!(token_from_progress(&json!({})).is_empty());
        assert!(token_from_progress(&json!({ "anilist_token": null })).is_empty());
    }
}
