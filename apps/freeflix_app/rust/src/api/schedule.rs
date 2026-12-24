//! What comes out this week: anime episodes by day, and sport on TV.
//!
//! Each list is kept on disk, so the page opens at once and still shows
//! something without a connection; the page then asks for a fresh one.

use std::fs;
use std::path::PathBuf;
use std::sync::Arc;

use anyhow::{anyhow, Result};
use freeflix_http::{block_on_io, HttpClient, WreqHttpClient};
use freeflix_sources::anime_sama::{AnimeSama, ScheduleCard};
use serde::de::DeserializeOwned;
use serde::Serialize;

use super::media::anime_origin;
use crate::live::{self, LiveEvent};
use crate::team_names;

const ANIME_FILE: &str = "schedule_anime.json";
const MATCH_FILE: &str = "schedule_matches.json";

#[derive(Clone, Debug)]
pub struct AnimeRelease {
    pub title: String,
    pub url: String,
    pub image: String,
    /// "VF", "VOSTFR" or empty.
    pub language: String,
    /// "Saison 1 · Épisode 9", or empty.
    pub episode: String,
    /// "Lundi" and "21/12", as published.
    pub day: String,
    pub date: String,
    /// Unix time, 0 when the hour is not announced.
    pub time: i64,
    pub released: bool,
    /// "Reporté", "Annulé" or empty.
    pub state: String,
}

#[derive(Clone, Debug, PartialEq)]
pub struct SportMatch {
    pub home: String,
    pub away: String,
    pub home_logo: String,
    pub away_logo: String,
    pub championship: String,
    pub channels: Vec<String>,
    /// Unix times.
    pub start: i64,
    pub end: i64,
    /// Address for the detail page: every broadcast of this match.
    pub url: String,
}

/// `cached`: what was last seen, without any network access.
pub async fn anime_schedule(cached: bool) -> Result<Vec<AnimeRelease>> {
    let cards: Vec<ScheduleCard> = if cached {
        read(ANIME_FILE)
    } else {
        fetch(ANIME_FILE, |http| async move {
            let cards = AnimeSama::new(http, anime_origin()).schedule().await?;
            Ok((cards.clone(), cards))
        })
        .await?
    };
    Ok(cards.into_iter().map(release).collect())
}

/// Every match announced; the page sorts those on air, to come and finished.
pub async fn sport_matches(cached: bool) -> Result<Vec<SportMatch>> {
    let french = super::language::language_prefs().interface != "en";
    let events: Vec<LiveEvent> = if cached {
        let mut events = read(MATCH_FILE);
        team_names::localize(&mut events, french, None).await;
        events
    } else {
        fetch(MATCH_FILE, move |http| async move {
            let mut events = live::events(&http).await?;
            // Kept as received: the language of the app may change.
            let raw = events.clone();
            team_names::localize(&mut events, french, Some(&http)).await;
            Ok((raw, events))
        })
        .await?
    };
    Ok(merge_broadcasts(events))
}

fn release(card: ScheduleCard) -> AnimeRelease {
    AnimeRelease {
        title: card.title,
        url: card.url,
        image: card.image,
        language: card.language,
        episode: card.episode,
        day: card.day,
        date: card.date_label,
        time: card.release_ts,
        released: card.released,
        state: card.state,
    }
}

/// The catalogue has one line per channel: one match is shown once, with all
/// the channels that broadcast it.
fn merge_broadcasts(mut events: Vec<LiveEvent>) -> Vec<SportMatch> {
    let key = |name: &str| {
        name.split_whitespace()
            .collect::<Vec<_>>()
            .join(" ")
            .to_lowercase()
    };
    events.sort_by_key(|event| event.start);
    let mut matches: Vec<SportMatch> = Vec::new();
    for event in events {
        let same = matches.iter_mut().find(|known| {
            key(&known.home) == key(&event.home)
                && key(&known.away) == key(&event.away)
                && (known.start - event.start).abs() < 3 * 3600
        });
        let Some(known) = same else {
            matches.push(SportMatch {
                home: event.home,
                away: event.away,
                home_logo: event.home_logo,
                away_logo: event.away_logo,
                championship: event.championship,
                channels: Some(event.channel).filter(|name| !name.is_empty()).into_iter().collect(),
                start: event.start,
                end: event.end,
                url: event.id,
            });
            continue;
        };
        known.end = known.end.max(event.end);
        if !event.channel.is_empty() && !known.channels.contains(&event.channel) {
            known.channels.push(event.channel);
        }
        if !known.url.split(',').any(|id| id == event.id) {
            known.url = format!("{},{}", known.url, event.id);
        }
    }
    matches
}

fn path(name: &str) -> Option<PathBuf> {
    Some(super::state::state_dir().ok()?.join(name))
}

fn read<T: DeserializeOwned>(name: &str) -> Vec<T> {
    path(name)
        .and_then(|path| fs::read(path).ok())
        .and_then(|body| serde_json::from_slice(&body).ok())
        .unwrap_or_default()
}

/// `work` gives what to keep on disk, then what to show.
async fn fetch<T, F, W>(name: &'static str, work: W) -> Result<Vec<T>>
where
    T: Serialize + Send + 'static,
    F: std::future::Future<Output = Result<(Vec<T>, Vec<T>)>>,
    W: FnOnce(Arc<dyn HttpClient>) -> F + Send + 'static,
{
    tokio::task::spawn_blocking(move || {
        let http: Arc<dyn HttpClient> = Arc::new(WreqHttpClient::new()?);
        let (kept, found) = block_on_io(work(http))??;
        if found.is_empty() {
            // The service took its matches back: the old list must not return.
            if name == MATCH_FILE {
                if let Some(path) = path(name) {
                    let _ = fs::remove_file(path);
                }
            }
            return Err(anyhow!("le programme reçu est vide"));
        }
        if let (Some(path), Ok(body)) = (path(name), serde_json::to_vec(&kept)) {
            // Written beside then renamed: never half a file.
            let partial = path.with_extension("part");
            if fs::write(&partial, body).is_ok() {
                let _ = fs::rename(partial, path);
            }
        }
        Ok(found)
    })
    .await?
}

#[cfg(test)]
mod tests {
    use super::*;

    fn event(id: &str, home: &str, channel: &str, start: i64, end: i64) -> LiveEvent {
        LiveEvent {
            id: id.into(),
            championship: "Ligue 1".into(),
            channel: channel.into(),
            start,
            end,
            home: home.into(),
            away: "Lens".into(),
            home_logo: String::new(),
            away_logo: String::new(),
        }
    }

    #[test]
    fn one_line_per_match_with_every_channel() {
        let now = 100_000;
        let found = merge_broadcasts(
            vec![
                event("3", "Lyon", "", now + 9_000, now + 16_000),
                event("1", "Paris", "beIN 1", now - 600, now + 6_000),
                event("2", "PARIS ", "Canal+", now - 500, now + 7_000),
                event("4", "Paris", "beIN 1", now + 90_000, now + 97_000),
                event("5", "Nice", "beIN 2", now - 9_000, now - 100),
            ]);
        let lines: Vec<(&str, &str)> = found
            .iter()
            .map(|entry| (entry.home.as_str(), entry.url.as_str()))
            .collect();
        assert_eq!(
            lines,
            [("Nice", "5"), ("Paris", "1,2"), ("Lyon", "3"), ("Paris", "4")]
        );
        assert_eq!(found[1].channels, ["beIN 1", "Canal+"]);
        assert_eq!(found[1].end, now + 7_000);
        assert!(found[2].channels.is_empty());
    }

    #[test]
    fn finished_matches_are_kept() {
        let now = 100_000;
        let found = merge_broadcasts(
            vec![event("5", "Nice", "beIN 2", now - 9_000, now - 100)]);
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].home, "Nice");
        assert_eq!(found[0].url, "5");
    }
}
