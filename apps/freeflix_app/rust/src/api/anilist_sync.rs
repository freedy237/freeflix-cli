//! Episodes watched in the app, written on the AniList account of the viewer.
//!
//! The progress only goes forward, and only for a title that is recognised for
//! sure: the wrong anime on a list is worse than none. Without a connection
//! the episode is kept, and sent later.

use std::collections::BTreeMap;
use std::fs;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use anyhow::{anyhow, bail, Result};
use freeflix_http::{HttpClient, WreqHttpClient};
use freeflix_sources::anilist as source;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

use super::anilist::read_token;
use super::language::{listed_names, same_title, without_season};
use super::media::open_page;
use super::skip::{anime_season, episode_number, is_anime, is_later_part, pick_anime, season_number};
use super::state::{load_progress, progress_lock, save_progress, state_dir};

const API: &str = "https://graphql.anilist.co";
const FILE: &str = "anilist_sync.json";
/// Episodes waiting for a connection, at most.
const WAITING: usize = 100;

const GONE: &str = "AniList: this page does not exist";

const LOOK: &str = "query ($id: Int) { Media(id: $id, type: ANIME) { id episodes status \
    title { romaji english } mediaListEntry { progress status } \
    relations { edges { relationType node { id type format title { romaji english } } } } } }";
const SAVE: &str = "mutation ($id: Int, $progress: Int, $status: MediaListStatus) { \
    SaveMediaListEntry(mediaId: $id, progress: $progress, status: $status) { id } }";

#[flutter_rust_bridge::frb(ignore)]
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
struct Watched {
    source: String,
    series: String,
    season: String,
    episode: u32,
    url: String,
}

#[flutter_rust_bridge::frb(ignore)]
#[derive(Default, Serialize, Deserialize)]
#[serde(default)]
struct Book {
    /// The furthest episode of each season.
    waiting: BTreeMap<String, Watched>,
    /// Entry of AniList for each season already recognised.
    found: BTreeMap<String, i64>,
    last: String,
    /// Titles that AniList does not know under that name, latest last.
    unknown: Vec<String>,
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

#[flutter_rust_bridge::frb(ignore)]
fn change(edit: impl FnOnce(&mut Book)) {
    let _guard = LOCK.lock().unwrap_or_else(|error| error.into_inner());
    let mut book = load();
    edit(&mut book);
    if let (Some(path), Ok(body)) = (path(), serde_json::to_vec(&book)) {
        let partial = path.with_extension("part");
        if fs::write(&partial, body).is_ok() {
            let _ = fs::rename(partial, path);
        }
    }
}

/// Title and episode written last, empty when nothing was.
#[flutter_rust_bridge::frb(sync)]
pub fn anilist_last_sync() -> String {
    load().last
}

/// Titles watched that could not be found there, so that it is not a secret.
#[flutter_rust_bridge::frb(sync)]
pub fn anilist_unknown_titles() -> Vec<String> {
    load().unknown
}

/// Remember an episode that was watched, then send what is waiting. Returns
/// true when the list on AniList changed.
pub async fn anilist_record_episode(
    source: String,
    series_title: String,
    season_title: String,
    episode_title: String,
    series_url: String,
) -> bool {
    if read_token().is_empty() || !is_anime(&source) {
        return false;
    }
    let Some(episode) = episode_number(&episode_title).filter(|episode| *episode > 0) else {
        return false;
    };
    let watched = Watched {
        source,
        series: series_title,
        season: season_title,
        episode,
        url: series_url,
    };
    change(|book| {
        let key = format!("{}|{}|{}", watched.source, watched.series, watched.season);
        let known = book.waiting.get(&key).map_or(0, |known| known.episode);
        if watched.episode > known && (known > 0 || book.waiting.len() < WAITING) {
            book.waiting.insert(key, watched);
        }
    });
    anilist_send_waiting().await
}

/// Send the episodes watched while there was no connection.
pub async fn anilist_send_waiting() -> bool {
    let token = read_token();
    if token.is_empty() {
        return false;
    }
    tokio::task::spawn_blocking(move || {
        let Ok(client) = WreqHttpClient::new() else {
            return false;
        };
        let http: Arc<dyn HttpClient> = Arc::new(client);
        let mut changed = false;
        for (key, watched) in load().waiting {
            let work = tokio::time::timeout(Duration::from_secs(40), send(&http, &token, &watched));
            let sent = match freeflix_http::block_on_io(work) {
                Ok(Ok(Ok(sent))) => sent,
                // No connection, or AniList is busy: the others would fail too.
                _ => break,
            };
            change(|book| {
                // A later episode may have been watched meanwhile.
                if book.waiting.get(&key) == Some(&watched) {
                    book.waiting.remove(&key);
                }
                book.unknown.retain(|title| title != &watched.series);
                match &sent {
                    Sent::Written(title) => book.last = title.clone(),
                    Sent::Unknown => book.unknown.push(watched.series.clone()),
                    Sent::Nothing => {}
                }
                let extra = book.unknown.len().saturating_sub(5);
                book.unknown.drain(..extra);
            });
            changed |= matches!(sent, Sent::Written(_));
        }
        changed
    })
    .await
    .unwrap_or(false)
}

#[flutter_rust_bridge::frb(ignore)]
#[derive(Debug, PartialEq)]
enum Sent {
    Written(String),
    /// The list was already there.
    Nothing,
    Unknown,
}

/// Entry of AniList for a title of the history, when it was recognised before.
pub(crate) fn known_entry(source: &str, series: &str, season: &str, url: &str) -> Option<i64> {
    if let Some(rest) = url.strip_prefix("anilist:") {
        return rest.split(':').next()?.parse().ok();
    }
    let key = format!("{source}|{series}|{season}");
    let found = load().found.get(&key).copied();
    found.or_else(|| load_progress()["anilist_mappings"][&key].as_i64())
}

/// What was written. An error means that it has to be tried again.
async fn send(
    http: &Arc<dyn HttpClient>,
    token: &str,
    watched: &Watched,
) -> Result<Sent> {
    let Some(mut id) = find_media(http, token, watched).await? else {
        return Ok(Sent::Unknown);
    };
    let season = season_number(&watched.season)
        .or_else(|| season_number(&watched.series))
        .unwrap_or(1);
    let mut episode = watched.episode;
    let Some(mut media) = look(http, token, id).await? else {
        // AniList took this page away: one episode that can never be written
        // must not keep the others waiting behind it.
        let key = format!("{}|{}|{}", watched.source, watched.series, watched.season);
        change(|book| {
            book.found.remove(&key);
        });
        return Ok(Sent::Unknown);
    };
    // One season of a source may be two entries there: "Part 2" goes on.
    for _ in 0..3 {
        let total = media["episodes"].as_u64().unwrap_or(0) as u32;
        if total == 0 || episode <= total {
            break;
        }
        let Some(next) = next_part(&media, season) else {
            return Ok(Sent::Unknown);
        };
        episode -= total;
        id = next;
        let Some(following) = look(http, token, id).await? else {
            return Ok(Sent::Unknown);
        };
        media = following;
    }
    let Some(status) = new_status(&media, episode) else {
        return Ok(Sent::Nothing);
    };
    let variables = json!({ "id": id, "progress": episode, "status": status });
    ask(http, token, SAVE, variables).await?;
    let title = ["english", "romaji"]
        .iter()
        .find_map(|language| media["title"][*language].as_str())
        .unwrap_or(&watched.series);
    Ok(Sent::Written(format!("{title}, {episode}")))
}

/// The page of an anime, `None` when it does not exist any more.
async fn look(http: &Arc<dyn HttpClient>, token: &str, id: i64) -> Result<Option<Value>> {
    match ask(http, token, LOOK, json!({ "id": id })).await {
        Ok(data) => Ok(Some(data["Media"].clone())),
        Err(error) if error.to_string() == GONE => Ok(None),
        Err(error) => Err(error),
    }
}

/// Status to write with the progress, `None` when the list is already there.
fn new_status(media: &Value, episode: u32) -> Option<&'static str> {
    let entry = &media["mediaListEntry"];
    let known = entry["progress"].as_u64().unwrap_or(0) as u32;
    let status = entry["status"].as_str().unwrap_or("");
    // Watching an old episode again changes nothing.
    if media["id"].is_null() || status == "COMPLETED" || known >= episode {
        return None;
    }
    let total = media["episodes"].as_u64().unwrap_or(0) as u32;
    if total > 0 && episode >= total && media["status"] == "FINISHED" {
        return Some("COMPLETED");
    }
    Some(if status == "REPEATING" { "REPEATING" } else { "CURRENT" })
}

fn next_part(media: &Value, season: u32) -> Option<i64> {
    media["relations"]["edges"].as_array()?.iter().find_map(|edge| {
        let node = &edge["node"];
        let same_season = ["romaji", "english"]
            .iter()
            .filter_map(|language| node["title"][*language].as_str())
            .any(|name| is_later_part(name) && anime_season(name) == season);
        (edge["relationType"] == "SEQUEL" && node["type"] == "ANIME" && same_season)
            .then(|| node["id"].as_i64())
            .flatten()
    })
}

/// The identifier of the source, then the exact title and season, then the
/// season reached from the first one. A choice made in the terminal only
/// counts for a first season: several were found to lead to another one.
async fn find_media(
    http: &Arc<dyn HttpClient>,
    token: &str,
    watched: &Watched,
) -> Result<Option<i64>> {
    let given = watched.url.strip_prefix("anilist:");
    if let Some(id) = given.and_then(|rest| rest.split(':').next()?.parse().ok()) {
        return Ok(Some(id));
    }
    let key = format!("{}|{}|{}", watched.source, watched.series, watched.season);
    if let Some(id) = load().found.get(&key) {
        return Ok(Some(*id));
    }
    let title = without_season(&watched.series);
    let numbered = season_number(&watched.season).or_else(|| season_number(&watched.series));
    // "Film", "OAV"…: episode 1 of a film is not episode 1 of the series.
    let Some(season) = numbered.or(says_nothing(&watched.season).then_some(1)) else {
        return Ok(None);
    };
    let mut id = look_for(http, token, &title, season).await?;
    if id.is_none() && !watched.url.is_empty() {
        // The page of the source often holds the original title.
        if let Ok(page) = open_page(watched.source.clone(), watched.url.clone()).await {
            let names = listed_names(&page.title, &page.info.original_title);
            for name in names.iter().filter(|name| !same_title(name, &title)).take(4) {
                if id.is_none() {
                    id = look_for(http, token, name, season).await?;
                }
            }
        }
    }
    let progress = load_progress();
    let chosen = progress["anilist_mappings"][&key].as_i64();
    if let Some(id) = id {
        change(|book| {
            book.found.insert(key.clone(), id);
        });
        if chosen.is_none() {
            remember(&key, id);
        }
        return Ok(Some(id));
    }
    if season == 1 && chosen.is_some() {
        return Ok(chosen);
    }
    Ok(None)
}

async fn look_for(
    http: &Arc<dyn HttpClient>,
    token: &str,
    title: &str,
    season: u32,
) -> Result<Option<i64>> {
    let results = source::search(http, title).await;
    if results.is_empty() {
        // Unknown title or no connection? A title that does not exist must not
        // hold the others back. Fails when AniList cannot be reached.
        ask(http, token, LOOK, json!({ "id": 21 })).await?;
        return Ok(None);
    }
    // Any episode: the entry may be only the first part of the season.
    if let Some(media) = pick_anime(&results, title, season, 0) {
        return Ok(Some(media.id));
    }
    // The title in Japanese is the one of the first season.
    let first = pick_anime(&results, title, 1, 0).or_else(|| {
        results.iter().find(|media| {
            media.title_native == title && matches!(media.format.as_str(), "TV" | "TV_SHORT" | "ONA")
        })
    });
    if let Some(first) = first {
        return match season {
            1 => Ok(Some(first.id)),
            _ => season_after(http, token, first.id, season).await,
        };
    }
    if season > 1 {
        return Ok(None);
    }
    // "Title 2", season 1: the number belongs to the title.
    let named = anime_season(title);
    Ok((named > 1)
        .then(|| pick_anime(&results, title, named, 0))
        .flatten()
        .map(|media| media.id))
}

/// Several sources write the language where the season goes.
fn says_nothing(season: &str) -> bool {
    season
        .split(|c: char| !c.is_alphanumeric())
        .filter(|word| !word.is_empty())
        .all(|word| {
            ["vo", "vf", "vostfr", "vost", "sub", "dub", "multi", "raw"]
                .contains(&word.to_lowercase().as_str())
        })
}

/// Seasons with a name instead of a number ("Stone Wars", "New World"): go
/// from one to the next. Specials and second parts are passed through.
pub(crate) async fn season_after(
    http: &Arc<dyn HttpClient>,
    token: &str,
    first: i64,
    season: u32,
) -> Result<Option<i64>> {
    let (mut id, mut reached) = (first, 1);
    let mut seen = vec![first];
    while seen.len() < 16 {
        let media = ask(http, token, LOOK, json!({ "id": id })).await?["Media"].clone();
        let Some((next, is_season)) = sequel(&media, &seen) else {
            return Ok(None);
        };
        reached += u32::from(is_season);
        if reached == season {
            return Ok(Some(next));
        }
        seen.push(next);
        id = next;
    }
    Ok(None)
}

/// What follows, and whether it is a new season.
fn sequel(media: &Value, seen: &[i64]) -> Option<(i64, bool)> {
    let next: Vec<(i64, bool, bool)> = media["relations"]["edges"]
        .as_array()?
        .iter()
        .filter(|edge| edge["relationType"] == "SEQUEL" && edge["node"]["type"] == "ANIME")
        .filter_map(|edge| {
            let node = &edge["node"];
            let id = node["id"].as_i64().filter(|id| !seen.contains(id))?;
            let series = matches!(node["format"].as_str(), Some("TV" | "TV_SHORT" | "ONA"));
            // The English title calls "Part 2" what the sources, like the
            // Japanese title, count as a season.
            let title = &node["title"];
            let title = title["romaji"].as_str().or(title["english"].as_str());
            let part = title.is_some_and(is_later_part);
            Some((id, series, part))
        })
        .collect();
    // The series itself before a film told in between.
    let (id, series, part) = *next.iter().find(|(_, series, _)| *series).or(next.first())?;
    Some((id, series && !part))
}

/// Shared with the terminal, which then does not ask.
fn remember(key: &str, id: i64) {
    let _guard = progress_lock();
    let mut progress = load_progress();
    let Some(object) = progress.as_object_mut() else {
        return;
    };
    let mappings = object.entry("anilist_mappings").or_insert_with(|| json!({}));
    if let Some(mappings) = mappings.as_object_mut() {
        mappings.insert(key.to_string(), json!(id));
        let _ = save_progress(&progress);
    }
}

pub(crate) async fn ask(
    http: &Arc<dyn HttpClient>,
    token: &str,
    query: &str,
    variables: Value,
) -> Result<Value> {
    let authorization = format!("Bearer {token}");
    let mut headers = vec![
        ("Content-Type", "application/json"),
        ("Accept", "application/json"),
    ];
    if !token.is_empty() {
        headers.push(("Authorization", authorization.as_str()));
    }
    let body = json!({ "query": query, "variables": variables }).to_string();
    let answer = http.post_json(API, &headers, &body).await?;
    if answer.status == 404 {
        bail!(GONE);
    }
    if answer.status != 200 {
        return Err(anyhow!("AniList: HTTP {}", answer.status));
    }
    let answer: Value = serde_json::from_str(&answer.body)?;
    if answer["data"].is_null() {
        bail!("AniList refused the request");
    }
    Ok(answer["data"].clone())
}

#[cfg(test)]
mod tests {
    use freeflix_http::{HttpError, HttpResponse};

    use super::*;

    type Result<T, E = anyhow::Error> = std::result::Result<T, E>;

    fn media(total: u32, status: &str, entry: Value) -> Value {
        json!({ "id": 1, "episodes": total, "status": status, "mediaListEntry": entry })
    }

    #[test]
    fn the_list_only_goes_forward() {
        let entry = |progress: u32, status: &str| json!({"progress": progress, "status": status});
        let watching = media(12, "RELEASING", entry(3, "CURRENT"));
        assert_eq!(new_status(&watching, 4), Some("CURRENT"));
        assert_eq!(new_status(&watching, 3), None);
        assert_eq!(new_status(&watching, 1), None);
        // Not on the list yet, then the last episode.
        assert_eq!(new_status(&media(12, "FINISHED", Value::Null), 1), Some("CURRENT"));
        assert_eq!(new_status(&media(12, "FINISHED", entry(11, "CURRENT")), 12), Some("COMPLETED"));
        // The last one announced is not the end of a running series.
        assert_eq!(new_status(&media(12, "RELEASING", entry(11, "CURRENT")), 12), Some("CURRENT"));
        assert_eq!(new_status(&media(12, "FINISHED", entry(12, "COMPLETED")), 5), None);
        assert_eq!(
            new_status(&media(12, "FINISHED", entry(2, "REPEATING")), 3),
            Some("REPEATING")
        );
        assert_eq!(new_status(&media(12, "FINISHED", entry(0, "PLANNING")), 1), Some("CURRENT"));
        assert_eq!(new_status(&Value::Null, 1), None);
    }

    #[test]
    fn a_long_season_goes_on_with_its_second_part() {
        let edge = |relation: &str, id: i64, title: &str| {
            json!({"relationType": relation, "node": {
                "id": id, "type": "ANIME", "title": {"romaji": title, "english": null}
            }})
        };
        let with = |edges: Vec<Value>| json!({"relations": {"edges": edges}});
        let parts = with(vec![
            edge("PREQUEL", 1, "Titre Part 1"),
            edge("SEQUEL", 2, "Titre Part 2"),
        ]);
        assert_eq!(next_part(&parts, 1), Some(2));
        // The next season is another thing.
        assert_eq!(next_part(&with(vec![edge("SEQUEL", 3, "Titre 2nd Season")]), 1), None);
        assert_eq!(next_part(&Value::Null, 1), None);
    }

    #[test]
    fn seasons_are_followed_through_specials_and_parts() {
        let media = |edges: &[(i64, &str, &str)]| {
            let edges: Vec<Value> = edges
                .iter()
                .map(|(id, format, title)| {
                    json!({"relationType": "SEQUEL", "node": {
                        "id": id, "type": "ANIME", "format": format, "title": {"romaji": title}
                    }})
                })
                .collect();
            json!({"relations": {"edges": edges}})
        };
        assert_eq!(sequel(&media(&[(2, "TV", "Stone Wars")]), &[1]), Some((2, true)));
        assert_eq!(sequel(&media(&[(3, "SPECIAL", "Ryuusui")]), &[1]), Some((3, false)));
        assert_eq!(sequel(&media(&[(4, "TV", "New World Part 2")]), &[1]), Some((4, false)));
        let both = media(&[(5, "MOVIE", "Film"), (6, "TV", "Suite")]);
        assert_eq!(sequel(&both, &[1]), Some((6, true)));
        let arc = json!({"relations": {"edges": [{"relationType": "SEQUEL", "node": {
            "id": 7, "type": "ANIME", "format": "TV",
            "title": {"romaji": "Tenjiku-hen", "english": "Season 2 Part 2"}
        }}]}});
        assert_eq!(sequel(&arc, &[1]), Some((7, true)));
        // Never in circles.
        assert_eq!(sequel(&media(&[(1, "TV", "Retour")]), &[1]), None);
    }

    /// AniList as it answers, with what the app wrote on it.
    struct Account(Mutex<Vec<Value>>);

    #[async_trait::async_trait]
    impl HttpClient for Account {
        async fn get(&self, _: &str) -> Result<HttpResponse, HttpError> {
            Err(HttpError::Request("unused".into()))
        }

        async fn get_with_headers(
            &self,
            _: &str,
            _: &[(&str, &str)],
        ) -> Result<HttpResponse, HttpError> {
            Err(HttpError::Request("unused".into()))
        }

        async fn post_json(
            &self,
            url: &str,
            headers: &[(&str, &str)],
            body: &str,
        ) -> Result<HttpResponse, HttpError> {
            assert!(headers.contains(&("Authorization", "Bearer secret")));
            let body: Value = serde_json::from_str(body).unwrap();
            let id = body["variables"]["id"].as_i64().unwrap();
            if id == 404 {
                return Ok(HttpResponse { status: 404, final_url: url.into(), body: "{}".into() });
            }
            let data = if body["query"].as_str().unwrap().starts_with("mutation") {
                self.0.lock().unwrap().push(body["variables"].clone());
                json!({"SaveMediaListEntry": {"id": 1}})
            } else {
                // 7 has twelve episodes, 8 is its second part.
                json!({"Media": {
                    "id": id, "episodes": 12, "status": "FINISHED",
                    "title": {"romaji": "Titre", "english": null},
                    "mediaListEntry": {"progress": 2, "status": "CURRENT"},
                    "relations": {"edges": [{"relationType": "SEQUEL", "node": {
                        "id": id + 1, "type": "ANIME", "title": {"romaji": "Titre Part 2"}
                    }}]}
                }})
            };
            Ok(HttpResponse {
                status: 200,
                final_url: url.into(),
                body: json!({ "data": data }).to_string(),
            })
        }
    }

    #[tokio::test]
    async fn an_episode_is_written_once_and_at_the_right_place() {
        let account = Arc::new(Account(Mutex::new(Vec::new())));
        let http: Arc<dyn HttpClient> = account.clone();
        let watched = |episode: u32| Watched {
            source: "GoldenAnime".into(),
            series: "Titre".into(),
            season: "Season 1".into(),
            episode,
            url: "anilist:7".into(),
        };
        let mut said = Vec::new();
        for episode in [1, 2, 3, 12, 15] {
            said.push(send(&http, "secret", &watched(episode)).await.unwrap());
        }
        let written = |text: &str| Sent::Written(text.into());
        assert_eq!(
            said,
            [
                Sent::Nothing,
                Sent::Nothing,
                written("Titre, 3"),
                written("Titre, 12"),
                written("Titre, 3")
            ]
        );
        assert_eq!(
            *account.0.lock().unwrap(),
            [
                json!({"id": 7, "progress": 3, "status": "CURRENT"}),
                json!({"id": 7, "progress": 12, "status": "COMPLETED"}),
                json!({"id": 8, "progress": 3, "status": "CURRENT"}),
            ]
        );
    }

    #[tokio::test]
    async fn a_page_taken_away_does_not_block_the_others() {
        let http: Arc<dyn HttpClient> = Arc::new(Account(Mutex::new(Vec::new())));
        let watched = Watched {
            source: "GoldenAnime".into(),
            series: "Disparu".into(),
            season: "Season 1".into(),
            episode: 4,
            url: "anilist:404".into(),
        };
        assert_eq!(send(&http, "secret", &watched).await.unwrap(), Sent::Unknown);
    }

    #[test]
    fn a_language_is_not_a_season() {
        for season in ["", "VO", "VF", "VOSTFR", "Sub / Dub"] {
            assert!(says_nothing(season), "{season}");
        }
        for season in ["Film", "OAV", "Saison 2", "Kai"] {
            assert!(!says_nothing(season), "{season}");
        }
    }

    /// A whole season, one episode after the other, as in the player.
    #[tokio::test]
    async fn every_episode_of_a_season_is_written() {
        let account = Arc::new(Account(Mutex::new(Vec::new())));
        let http: Arc<dyn HttpClient> = account.clone();
        for episode in 3..=24 {
            let watched = Watched {
                source: "HiAnime".into(),
                series: "Titre".into(),
                season: "VO".into(),
                episode,
                url: "anilist:7".into(),
            };
            send(&http, "secret", &watched).await.unwrap();
        }
        let written: Vec<(i64, i64)> = account
            .0
            .lock()
            .unwrap()
            .iter()
            .map(|sent| (sent["id"].as_i64().unwrap(), sent["progress"].as_i64().unwrap()))
            .collect();
        let expected: Vec<(i64, i64)> = (3..=12)
            .map(|episode| (7, episode))
            // The fake account already holds two episodes of each part.
            .chain((3..=12).map(|episode| (8, episode)))
            .collect();
        assert_eq!(written, expected);
    }

    /// `TITLES` is a file of lines "source|series|season|address". Reads only, and
    /// needs a state folder of its own.
    #[tokio::test]
    #[ignore = "live"]
    async fn live_history_is_recognised() {
        let http: Arc<dyn HttpClient> = Arc::new(WreqHttpClient::new().expect("http"));
        for line in fs::read_to_string(std::env::var("TITLES").unwrap()).unwrap().lines() {
            let mut parts = line.split('|').map(String::from);
            let mut next = || parts.next().unwrap_or_default();
            let watched = Watched {
                source: next(),
                series: next(),
                season: next(),
                episode: 1,
                url: next(),
            };
            let found = find_media(&http, "", &watched).await;
            let title = match &found {
                Ok(Some(id)) => {
                    let media = ask(&http, "", LOOK, json!({ "id": id })).await;
                    media.map(|media| media["Media"]["title"]["romaji"].to_string())
                }
                _ => Ok(String::new()),
            };
            if matches!(found, Ok(None)) {
                let page = open_page(watched.source.clone(), watched.url.clone()).await;
                println!("PAGE {:?}", page.map(|page| (page.title, page.info.original_title)));
            }
            println!("HISTORY {line} => {found:?} {title:?}");
            tokio::time::sleep(Duration::from_millis(2500)).await;
        }
    }

    /// Reads only: nothing is written on the account.
    #[tokio::test]
    #[ignore = "live"]
    async fn live_titles_are_recognised() {
        let http: Arc<dyn HttpClient> = Arc::new(WreqHttpClient::new().expect("http"));
        for (series, season) in [
            ("Frieren", "Saison 1"),
            ("Jujutsu Kaisen", "Saison 2"),
            ("Dr Stone", "Saison 4"),
            ("Tokyo Revengers", "Saison 3"),
            ("Tokyo Revengers", "Saison 4"),
            ("Tensei Shitara Slime Datta Ken", "Saison 3"),
            ("Titre qui n'existe pas du tout", "Saison 1"),
        ] {
            let found = source::search(&http, series).await;
            let number = season_number(season).unwrap_or(1);
            let mut id = pick_anime(&found, series, number, 0).map(|media| media.id);
            if let (None, Some(first)) = (id, pick_anime(&found, series, 1, 0)) {
                id = season_after(&http, "", first.id, number).await.unwrap();
            }
            let media = match id {
                Some(id) => source::media(&http, id).await,
                None => None,
            };
            println!("LIST {series} {season}: {:?}", media.map(|media| (media.id, media.title)));
        }
    }
}
