//! New seasons and episodes of the followed series.
//!
//! Only what came out since the previous check counts. The first check of a
//! series just remembers what exists: following an old series announces
//! nothing.

use std::collections::BTreeMap;
use std::fs;
use std::path::PathBuf;
use std::sync::Mutex;
use std::time::Duration;

use anyhow::Result;
use serde::{Deserialize, Serialize};

use super::media::{open_media_inner, open_season_inner};
use super::state::{followed_series, state_dir, FollowedSeries};
use crate::live::unix_now;

const FILE: &str = "releases.json";
/// A series is asked for again after three hours.
const PAUSE: i64 = 3 * 3600;
/// News stay listed for two weeks.
const KEPT: i64 = 14 * 24 * 3600;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Release {
    pub source: String,
    pub title: String,
    pub url: String,
    pub image: String,
    pub season: String,
    /// Latest episode, 0 when the whole season is new.
    pub episode: u32,
    /// Unix time.
    pub found_at: i64,
    pub seen: bool,
}

#[flutter_rust_bridge::frb(ignore)]
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
struct Known {
    seasons: Vec<String>,
    /// Season being released, and how many episodes it had at most.
    current: String,
    episodes: u32,
    checked: i64,
}

#[flutter_rust_bridge::frb(ignore)]
#[derive(Default, Serialize, Deserialize)]
#[serde(default)]
struct Book {
    known: BTreeMap<String, Known>,
    releases: Vec<Release>,
}

static LOCK: Mutex<()> = Mutex::new(());

fn path() -> Option<PathBuf> {
    Some(state_dir().ok()?.join(FILE))
}

fn load() -> Book {
    path()
        .and_then(|path| fs::read(path).ok())
        .and_then(|body| serde_json::from_slice(&body).ok())
        .unwrap_or_default()
}

fn save(book: &Book) -> Result<()> {
    if let Some(path) = path() {
        let partial = path.with_extension("part");
        fs::write(&partial, serde_json::to_vec(book)?)?;
        fs::rename(partial, path)?;
    }
    Ok(())
}

/// Change the book without losing what another task wrote meanwhile.
#[flutter_rust_bridge::frb(ignore)]
fn update<T>(change: impl FnOnce(&mut Book) -> T) -> Result<T> {
    let _guard = LOCK.lock().unwrap_or_else(|error| error.into_inner());
    let mut book = load();
    let result = change(&mut book);
    save(&book)?;
    Ok(result)
}

/// Latest first.
#[flutter_rust_bridge::frb(sync)]
pub fn releases() -> Vec<Release> {
    let oldest = unix_now() as i64 - KEPT;
    let mut releases = load().releases;
    releases.retain(|release| release.found_at > oldest);
    releases.sort_by_key(|release| -release.found_at);
    releases
}

pub fn mark_releases_seen() -> Result<()> {
    update(|book| book.releases.iter_mut().for_each(|release| release.seen = true))
}

/// Look at the followed series that were not checked lately. Returns the new releases.
pub async fn check_releases() -> Vec<Release> {
    tokio::task::spawn_blocking(look_for_releases)
        .await
        .unwrap_or_default()
}

/// Without the interface: Android asks for it with the application closed.
/// One release per line: title, text, source, address and picture, separated
/// by tabs.
#[cfg(target_os = "android")]
pub(crate) fn news_in_background() -> String {
    let french = super::language::language_prefs().interface != "en";
    look_for_releases()
        .iter()
        .map(|release| {
            let text = announcement(release, french);
            format!(
                "{}\t{text}\t{}\t{}\t{}\n",
                release.title, release.source, release.url, release.image
            )
        })
        .collect()
}

#[cfg_attr(not(target_os = "android"), allow(dead_code))]
fn announcement(release: &Release, french: bool) -> String {
    let number = season_number(&release.season);
    let season = match (number, french) {
        (0, _) => release.season.clone(),
        (_, true) => format!("Saison {number}"),
        (_, false) => format!("Season {number}"),
    };
    match (release.episode, french) {
        (0, true) => format!("{season} disponible"),
        (0, false) => format!("{season} is available"),
        (episode, true) => format!("{season}, épisode {episode} disponible"),
        (episode, false) => format!("{season}, episode {episode} is available"),
    }
}

/// Series asked for at the same time: a few, to leave the connection to the
/// video.
const TOGETHER: usize = 4;

fn look_for_releases() -> Vec<Release> {
    let now = unix_now() as i64;
    let book = load();
    let due: Vec<FollowedSeries> = followed_series()
        .into_iter()
        // A film has no next episode.
        .filter(|series| series.kind != "movie")
        .filter(|series| {
            book.known
                .get(&format!("{}|{}", series.source, series.title))
                .is_none_or(|known| now - known.checked >= PAUSE)
        })
        .collect();
    let mut found = Vec::new();
    for group in due.chunks(TOGETHER) {
        let news: Vec<Release> = std::thread::scope(|scope| {
            let threads: Vec<_> =
                group.iter().map(|series| scope.spawn(move || check(series, now))).collect();
            threads.into_iter().filter_map(|thread| thread.join().ok().flatten()).collect()
        });
        found.extend(news);
    }
    found
}

fn check(series: &FollowedSeries, now: i64) -> Option<Release> {
    let key = format!("{}|{}", series.source, series.title);
    // The timer is made inside: there is no runtime here when Android asks.
    let work = async { tokio::time::timeout(Duration::from_secs(45), look(series)).await };
    // No answer: nothing is concluded, and it is asked again next time.
    let Ok(Ok(Some((seasons, current, episodes)))) = freeflix_http::block_on_io(work) else {
        return None;
    };
    let known = load().known.get(&key).cloned();
    let (next, news) = compare(known, &seasons, &current, episodes, now);
    let news = news
        .filter(|(season, episode)| !already_watched(series, season, *episode))
        .map(|(season, episode)| Release {
            source: series.source.clone(),
            title: series.title.clone(),
            url: series.series_url.clone(),
            image: series.image.clone(),
            season,
            episode,
            found_at: now,
            seen: false,
        });
    let _ = update(|book| {
        book.known.insert(key, next);
        if let Some(news) = &news {
            // One line per series: the latest.
            book.releases.retain(|old| old.title != news.title || old.source != news.source);
            book.releases.push(news.clone());
        }
    });
    news
}

/// Titles of the seasons, the latest one, and its number of episodes.
pub(crate) async fn look(series: &FollowedSeries) -> Option<(Vec<String>, String, u32)> {
    let detail = open_media_inner(series.source.clone(), series.series_url.clone())
        .await
        .ok()?;
    let latest = detail
        .seasons
        .iter()
        .enumerate()
        .max_by_key(|(index, season)| (season_number(&season.title), *index))
        .map(|(_, season)| season.clone())?;
    let season = open_season_inner(series.source.clone(), latest.url).await.ok()?;
    let episodes = season
        .groups
        .iter()
        .map(|group| group.episodes.len() as u32)
        .max()
        .unwrap_or(0);
    let titles = detail.seasons.into_iter().map(|season| season.title).collect();
    Some((titles, latest.title, episodes))
}

fn season_number(title: &str) -> u32 {
    let lower = title.to_lowercase();
    ["saison", "season"]
        .iter()
        .find_map(|word| {
            let rest = lower[lower.find(word)? + word.len()..].trim_start().to_string();
            let digits: String = rest.chars().take_while(char::is_ascii_digit).collect();
            digits.parse().ok()
        })
        .unwrap_or(0)
}

/// What is remembered, and the season with its episode when something is out.
fn compare(
    known: Option<Known>,
    seasons: &[String],
    current: &str,
    episodes: u32,
    now: i64,
) -> (Known, Option<(String, u32)>) {
    let fresh = Known {
        seasons: seasons.to_vec(),
        current: current.to_string(),
        episodes,
        checked: now,
    };
    let Some(mut known) = known else {
        return (fresh, None);
    };
    known.checked = now;
    // A page announced without any episode is not a release yet; a source that
    // shows less than before is only having trouble.
    if episodes == 0 || seasons.len() < known.seasons.len() {
        return (known, None);
    }
    if current == known.current {
        let news = (episodes > known.episodes).then(|| (current.to_string(), episodes));
        known.episodes = known.episodes.max(episodes);
        known.seasons = seasons.to_vec();
        return (known, news);
    }
    let is_new = !known.seasons.iter().any(|title| title == current)
        && seasons.len() > known.seasons.len()
        && season_number(current) >= season_number(&known.current);
    // Otherwise the source renamed or reordered its seasons.
    (fresh, is_new.then(|| (current.to_string(), 0)))
}

fn already_watched(series: &FollowedSeries, season: &str, episode: u32) -> bool {
    series.last_season == season
        && (episode == 0 || series.last_episode_number.max(0) as u32 >= episode)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn titles(count: u32) -> Vec<String> {
        (1..=count).map(|number| format!("Saison {number}")).collect()
    }

    #[test]
    fn news_are_told_in_the_language_of_the_application() {
        let mut release = Release {
            source: String::new(),
            title: "From".to_string(),
            url: String::new(),
            image: String::new(),
            season: "From - Saison 3".to_string(),
            episode: 9,
            found_at: 0,
            seen: false,
        };
        assert_eq!(announcement(&release, true), "Saison 3, épisode 9 disponible");
        release.episode = 0;
        assert_eq!(announcement(&release, false), "Season 3 is available");
    }

    #[test]
    fn only_what_comes_out_later_is_announced() {
        // Following a series that has existed for years announces nothing.
        let (known, news) = compare(None, &titles(3), "Saison 3", 12, 1);
        assert_eq!(news, None);
        let (known, news) = compare(Some(known), &titles(3), "Saison 3", 12, 2);
        assert_eq!(news, None);
        // An episode, once.
        let (known, news) = compare(Some(known), &titles(3), "Saison 3", 13, 3);
        assert_eq!(news, Some(("Saison 3".into(), 13)));
        let (known, news) = compare(Some(known), &titles(3), "Saison 3", 13, 4);
        assert_eq!(news, None);
        // The source loses episodes, then finds them again.
        let (known, _) = compare(Some(known), &titles(3), "Saison 3", 5, 5);
        let (known, news) = compare(Some(known), &titles(3), "Saison 3", 13, 6);
        assert_eq!(news, None);
        // A season announced without episodes, then really out.
        let (known, news) = compare(Some(known), &titles(4), "Saison 4", 0, 7);
        assert_eq!(news, None);
        let (known, news) = compare(Some(known), &titles(4), "Saison 4", 1, 8);
        assert_eq!(news, Some(("Saison 4".into(), 0)));
        let (known, news) = compare(Some(known), &titles(4), "Saison 4", 1, 9);
        assert_eq!(news, None);
        // Half of the page is missing, then comes back.
        let (known, news) = compare(Some(known), &titles(2), "Saison 2", 24, 10);
        assert_eq!((news, known.current.as_str()), (None, "Saison 4"));
        let (_, news) = compare(Some(known), &titles(4), "Saison 4", 1, 11);
        assert_eq!(news, None);
    }

    #[test]
    fn a_renamed_season_is_not_new() {
        let (known, _) = compare(None, &["Saison 1".into()], "Saison 1", 12, 1);
        let (_, news) = compare(Some(known), &["Saison 1 VF".into()], "Saison 1 VF", 12, 2);
        assert_eq!(news, None);
        assert_eq!(season_number("From - Saison 3"), 3);
        assert_eq!(season_number("Films"), 0);
    }
}
