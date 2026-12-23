//! "New episodes" scan shared with the FreeFlix terminal.
//!
//! The TUI re-scrapes the Anime-Sama series present in the shared history and
//! reports seasons whose latest available episode is newer than the last
//! watched one. Errors on one series never abort the whole scan.

use std::collections::{BTreeMap, HashSet};
use std::sync::Arc;

use freeflix_core::Episode;
use freeflix_http::{HttpClient, WreqHttpClient};
use freeflix_sources::anime_sama::AnimeSama;

use crate::api::state::continue_watching;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NewEpisode {
    pub series: String,
    pub season: String,
    pub current: u32,
    pub available: u32,
}

fn first_number(value: &str) -> Option<u32> {
    let mut digits = String::new();
    for character in value.chars() {
        if character.is_ascii_digit() {
            digits.push(character);
        } else if !digits.is_empty() {
            break;
        }
    }
    if digits.is_empty() {
        None
    } else {
        digits.parse().ok()
    }
}

fn max_available_episodes(episodes: &BTreeMap<String, Vec<Episode>>) -> u32 {
    episodes
        .values()
        .map(|list| list.len() as u32)
        .max()
        .unwrap_or(0)
}

fn finding_for(
    series: &str,
    season: &str,
    episode_title: &str,
    available: u32,
) -> Option<NewEpisode> {
    let current = first_number(episode_title)?;
    if available > current {
        Some(NewEpisode {
            series: series.to_string(),
            season: season.to_string(),
            current,
            available,
        })
    } else {
        None
    }
}

const SCAN_CONCURRENCY: usize = 6;

/// Scan the Anime-Sama entries of the shared history for new episodes.
///
/// The scan is best effort, exactly like the TUI: a failed series or season is
/// skipped and the remaining entries are still returned. No history means no
/// network request.
pub async fn scan_new_episodes() -> Vec<NewEpisode> {
    let history = continue_watching(u32::MAX);
    if !history.iter().any(|entry| entry.source == "Anime-Sama") {
        return Vec::new();
    }

    let Ok(client) = WreqHttpClient::new() else {
        return Vec::new();
    };
    let http: Arc<dyn HttpClient> = Arc::new(client);
    let anime = Arc::new(AnimeSama::new(http, crate::api::media::anime_origin()));

    let mut seen = HashSet::new();
    let slots = Arc::new(tokio::sync::Semaphore::new(SCAN_CONCURRENCY));
    let mut tasks = Vec::new();
    for entry in history {
        if entry.source != "Anime-Sama" {
            continue;
        }
        let key = (entry.series_title.clone(), entry.season_title.clone());
        if !seen.insert(key) {
            continue;
        }
        if entry.series_url.trim().is_empty() || first_number(&entry.episode_title).is_none() {
            continue;
        }
        let (anime, slots) = (anime.clone(), slots.clone());
        tasks.push(tokio::spawn(async move {
            let _slot = slots.acquire_owned().await.ok()?;
            let series = anime.series(&entry.series_url).await.ok()?;
            let access = series
                .seasons
                .iter()
                .find(|season| season.title == entry.season_title)?;
            let season = anime.season(&access.url).await.ok()?;
            finding_for(
                &entry.series_title,
                &entry.season_title,
                &entry.episode_title,
                max_available_episodes(&season.episodes),
            )
        }));
    }
    let mut findings = Vec::new();
    // Awaited in order: the most recently watched series stays first.
    for task in tasks {
        if let Ok(Some(finding)) = task.await {
            findings.push(finding);
        }
    }

    findings
}

#[cfg(test)]
mod tests {
    use super::*;

    fn episode(title: &str) -> Episode {
        Episode {
            title: title.to_string(),
            players: Vec::new(),
        }
    }

    #[test]
    fn first_number_matches_the_terminal_regex() {
        assert_eq!(first_number("Episode 12"), Some(12));
        assert_eq!(first_number("Saison 2 - Episode 5"), Some(2));
        assert_eq!(first_number("Sans numéro"), None);
        assert_eq!(first_number(""), None);
    }

    #[test]
    fn only_a_higher_available_count_is_a_finding() {
        assert_eq!(
            finding_for("Naruto", "Saison 1", "Episode 12", 15),
            Some(NewEpisode {
                series: "Naruto".to_string(),
                season: "Saison 1".to_string(),
                current: 12,
                available: 15,
            })
        );
        assert_eq!(finding_for("Naruto", "Saison 1", "Episode 15", 15), None);
        assert_eq!(finding_for("Naruto", "Saison 1", "Episode 16", 15), None);
        assert_eq!(finding_for("Naruto", "Saison 1", "Episode ?", 15), None);
    }

    #[test]
    fn max_available_uses_the_longest_language_track() {
        let mut episodes = BTreeMap::new();
        episodes.insert(
            "vostfr".to_string(),
            vec![episode("Episode 1"), episode("Episode 2")],
        );
        episodes.insert(
            "vf".to_string(),
            vec![
                episode("Episode 1"),
                episode("Episode 2"),
                episode("Episode 3"),
                episode("Episode 4"),
            ],
        );
        assert_eq!(max_available_episodes(&episodes), 4);
        assert_eq!(
            max_available_episodes(&BTreeMap::<String, Vec<Episode>>::new()),
            0
        );
    }
}
