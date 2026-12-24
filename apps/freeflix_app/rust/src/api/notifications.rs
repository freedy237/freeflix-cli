//! "New episodes" scan shared with the FreeFlix terminal.
//!
//! Seasons whose latest available episode is newer than the last watched one
//! are reported, whatever the source. Errors on one series never abort the
//! whole scan.

use std::collections::HashSet;
use std::sync::Arc;
use std::time::Duration;

use crate::api::media::{open_media_inner, open_season_inner};
use crate::api::state::{continue_watching, HistoryEntry};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NewEpisode {
    pub source: String,
    pub url: String,
    pub image: String,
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

fn finding_for(entry: &HistoryEntry, available: u32) -> Option<NewEpisode> {
    let current = first_number(&entry.episode_title)?;
    (available > current).then(|| NewEpisode {
        source: entry.source.clone(),
        url: entry.series_url.clone(),
        image: entry.image.clone(),
        series: entry.series_title.clone(),
        season: entry.season_title.clone(),
        current,
        available,
    })
}

const SCAN_CONCURRENCY: usize = 4;
/// The latest watched are enough: each one costs two pages.
const SCAN_LIMIT: usize = 24;

/// Look for what came out in the series of the history.
///
/// Best effort, like the terminal: a series that fails is skipped. No history
/// means no network request.
pub async fn scan_new_episodes() -> Vec<NewEpisode> {
    let mut seen = HashSet::new();
    let slots = Arc::new(tokio::sync::Semaphore::new(SCAN_CONCURRENCY));
    let mut tasks = Vec::new();
    let series = continue_watching(u32::MAX).into_iter().filter(|entry| {
        !matches!(entry.season_title.as_str(), "Movie" | "Film")
            && !entry.series_url.trim().is_empty()
            && first_number(&entry.episode_title).is_some()
            && seen.insert((entry.source.clone(), entry.series_title.clone()))
    });
    for entry in series.take(SCAN_LIMIT) {
        let slots = slots.clone();
        tasks.push(tokio::spawn(async move {
            let _slot = slots.acquire_owned().await.ok()?;
            let work = tokio::task::spawn_blocking(move || look_at(entry));
            work.await.ok().flatten()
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

fn look_at(entry: HistoryEntry) -> Option<NewEpisode> {
    let runtime = tokio::runtime::Builder::new_current_thread().enable_all().build().ok()?;
    let work = async {
        let detail =
            open_media_inner(entry.source.clone(), entry.series_url.clone()).await.ok()?;
        let season = detail.seasons.iter().find(|season| {
            season.title == entry.season_title
                || (!entry.season_url.is_empty() && season.url == entry.season_url)
        })?;
        let season = open_season_inner(entry.source.clone(), season.url.clone()).await.ok()?;
        let available =
            season.groups.iter().map(|group| group.episodes.len() as u32).max().unwrap_or(0);
        finding_for(&entry, available)
    };
    runtime
        .block_on(async { tokio::time::timeout(Duration::from_secs(40), work).await })
        .ok()
        .flatten()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entry(episode: &str) -> HistoryEntry {
        HistoryEntry {
            source: "Coflix".into(),
            series_title: "Naruto".into(),
            season_title: "Saison 1".into(),
            episode_title: episode.into(),
            series_url: "https://x/naruto".into(),
            season_url: String::new(),
            episode_url: String::new(),
            image: String::new(),
            last_watched: String::new(),
            position: 0.0,
            duration: 0.0,
            watched: true,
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
        let found = finding_for(&entry("Episode 12"), 15).unwrap();
        assert_eq!((found.current, found.available), (12, 15));
        assert_eq!((found.source.as_str(), found.url.as_str()), ("Coflix", "https://x/naruto"));
        assert_eq!(finding_for(&entry("Episode 15"), 15), None);
        assert_eq!(finding_for(&entry("Episode 16"), 15), None);
        assert_eq!(finding_for(&entry("Episode ?"), 15), None);
    }
}
