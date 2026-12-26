//! Ratings shown on the posters. The lists of the sources do not carry them:
//! they are looked up for the posters on screen, then kept for a week.

use std::collections::HashMap;
use std::fs;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use freeflix_http::{HttpClient, WreqHttpClient};
use futures::StreamExt;
use serde_json::{json, Value};

use super::language::{plain_title, without_season};
use super::media::{complete_info, MediaCard};
use super::state::state_dir;
use crate::live::unix_now;

const FILE: &str = "ratings.json";
const KEPT: i64 = 7 * 24 * 3600;
/// A new title may be rated tomorrow.
const UNKNOWN_KEPT: i64 = 24 * 3600;

#[derive(Clone, Debug, PartialEq)]
pub struct CardRating {
    pub url: String,
    /// "7.4", or empty when nobody rated it.
    pub rating: String,
}

static LOCK: Mutex<()> = Mutex::new(());

fn path() -> Option<PathBuf> {
    Some(state_dir().ok()?.join(FILE))
}

/// Address of the page: rating and date.
fn load() -> HashMap<String, (String, i64)> {
    let now = unix_now() as i64;
    let mut known: HashMap<String, (String, i64)> = path()
        .and_then(|path| fs::read(path).ok())
        .and_then(|body| serde_json::from_slice(&body).ok())
        .unwrap_or_default();
    known.retain(|_, (rating, time)| {
        now - *time < if rating.is_empty() { UNKNOWN_KEPT } else { KEPT }
    });
    known
}

/// Without any network access.
#[flutter_rust_bridge::frb(sync)]
pub fn known_ratings() -> Vec<CardRating> {
    load()
        .into_iter()
        .map(|(url, (rating, _))| CardRating { url, rating })
        .collect()
}

/// One answer for all the anime, one page for each other title. Those that
/// could not be asked for are left out.
pub async fn find_ratings(cards: Vec<MediaCard>) -> Vec<CardRating> {
    let (anime, others): (Vec<_>, Vec<_>) =
        cards.into_iter().partition(|card| card.kind == "anime");
    let mut found = anime_ratings(anime).await;
    let pages: Vec<Option<CardRating>> = futures::stream::iter(others)
        .map(|card| async move {
            // The page stays in memory: opening the title is then immediate.
            let info = complete_info(card.source, card.url.clone());
            let info = tokio::time::timeout(Duration::from_secs(25), info).await.ok()?.ok()?;
            Some(CardRating {
                url: card.url,
                rating: clean_rating(&info.rating),
            })
        })
        .buffer_unordered(2)
        .collect()
        .await;
    found.extend(pages.into_iter().flatten());
    if !found.is_empty() {
        let _guard = LOCK.lock().unwrap_or_else(|error| error.into_inner());
        let mut known = load();
        let now = unix_now() as i64;
        for entry in &found {
            known.insert(entry.url.clone(), (entry.rating.clone(), now));
        }
        if let (Some(path), Ok(body)) = (path(), serde_json::to_vec(&known)) {
            let _ = fs::write(path, body);
        }
    }
    found
}

/// "7,4/10" and "7.42" give "7.4"; "N/A" and "0.0" give nothing.
fn clean_rating(text: &str) -> String {
    let number: String = text
        .trim()
        .replace(',', ".")
        .chars()
        .take_while(|c| c.is_ascii_digit() || *c == '.')
        .collect();
    match number.parse::<f64>() {
        Ok(value) if value > 0.0 && value <= 10.0 => format!("{value:.1}"),
        _ => String::new(),
    }
}

async fn anime_ratings(cards: Vec<MediaCard>) -> Vec<CardRating> {
    if cards.is_empty() {
        return Vec::new();
    }
    let work = move || {
        let http: Arc<dyn HttpClient> = Arc::new(WreqHttpClient::new().ok()?);
        let mut found = Vec::new();
        for group in cards.chunks(20) {
            let body = anime_query(group).to_string();
            let headers = [("Content-Type", "application/json"), ("Accept", "application/json")];
            let request = http.post_json("https://graphql.anilist.co", &headers, &body);
            let answer =
                freeflix_http::block_on_io(tokio::time::timeout(Duration::from_secs(20), request));
            let Ok(Ok(Ok(answer))) = answer else { continue };
            if answer.status != 200 {
                continue;
            }
            if let Ok(answer) = serde_json::from_str(&answer.body) {
                found.extend(read_anime(group, &answer));
            }
        }
        Some(found)
    };
    tokio::task::spawn_blocking(work).await.ok().flatten().unwrap_or_default()
}

/// Every title in a single request, each under its own name.
fn anime_query(cards: &[MediaCard]) -> Value {
    let mut parameters = Vec::new();
    let mut fields = String::new();
    let mut variables = serde_json::Map::new();
    for (index, card) in cards.iter().enumerate() {
        parameters.push(format!("$t{index}: String"));
        fields.push_str(&format!(
            "a{index}: Page(perPage: 3) {{ media(search: $t{index}, type: ANIME, sort: SEARCH_MATCH) \
             {{ averageScore title {{ romaji english }} }} }} "
        ));
        variables.insert(format!("t{index}"), json!(without_season(&card.title)));
    }
    json!({
        "query": format!("query ({}) {{ {fields} }}", parameters.join(", ")),
        "variables": variables,
    })
}

fn read_anime(cards: &[MediaCard], answer: &Value) -> Vec<CardRating> {
    let rate = |index: usize, card: &MediaCard| {
        let wanted = plain_title(&without_season(&card.title));
        let media = answer["data"][format!("a{index}")]["media"].as_array()?;
        let score = media.iter().find_map(|entry| {
            let same = ["romaji", "english"].iter().any(|language| {
                let name = plain_title(entry["title"][*language].as_str().unwrap_or(""));
                // A short name could be part of anything.
                name == wanted
                    || (wanted.len() >= 6 && !name.is_empty())
                        && (name.starts_with(&wanted) || wanted.starts_with(&name))
            });
            same.then(|| entry["averageScore"].as_f64()).flatten()
        });
        Some(CardRating {
            url: card.url.clone(),
            rating: score.map_or(String::new(), |score| format!("{:.1}", score / 10.0)),
        })
    };
    cards
        .iter()
        .enumerate()
        .filter_map(|(index, card)| rate(index, card))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn card(title: &str) -> MediaCard {
        MediaCard {
            source: "Anime-Sama".into(),
            title: title.into(),
            url: title.into(),
            image: String::new(),
            kind: "anime".into(),
            subtitle: String::new(),
        }
    }

    #[test]
    fn ratings_are_written_the_same_way() {
        assert_eq!(clean_rating("5.7"), "5.7");
        assert_eq!(clean_rating(" 7,42/10"), "7.4");
        assert_eq!(clean_rating("8"), "8.0");
        for nothing in ["", "N/A", "0.0", "74"] {
            assert_eq!(clean_rating(nothing), "", "{nothing}");
        }
    }

    #[test]
    fn one_question_for_every_anime() {
        let cards = [card("Psyren - Saison 1"), card("Dark \"Machine\""), card("Absent")];
        let query = anime_query(&cards);
        assert_eq!(query["variables"]["t0"], "Psyren");
        assert!(!query["query"].as_str().unwrap().contains("Machine"));
        let answer = json!({"data": {
            "a0": {"media": [
                {"averageScore": 50, "title": {"romaji": "Autre", "english": null}},
                {"averageScore": 78, "title": {"romaji": "PSYREN", "english": null}}
            ]},
            "a1": {"media": [{"averageScore": null, "title": {"romaji": "Dark Machine"}}]}
        }});
        let found = read_anime(&cards, &answer);
        let ratings: Vec<&str> = found.iter().map(|entry| entry.rating.as_str()).collect();
        // Not rated yet, and a title that got no answer at all.
        assert_eq!(ratings, ["7.8", ""]);
    }

    #[tokio::test]
    #[ignore = "live"]
    async fn live_anime_ratings() {
        println!("RATE {:?}", anime_ratings(vec![card("Frieren"), card("One Piece")]).await);
    }
}
