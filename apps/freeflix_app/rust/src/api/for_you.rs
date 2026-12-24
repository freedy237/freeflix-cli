//! Suggestions drawn from what was watched on this device. Nothing about the
//! viewer is sent anywhere: only public lists are asked for.

use std::collections::{HashMap, HashSet};
use std::fs;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use freeflix_http::{HttpClient, WreqHttpClient};
use freeflix_sources::anilist;
use serde_json::{json, Value};

use super::anilist_sync::{ask, known_entry};
use super::cinemeta;
use super::language::{plain_title, without_season};
use super::media::{goldenms_media_url, home_from_json, home_to_json, HomeFeed, HomeSection, MediaCard};
use super::skip::{is_anime, pick_anime};
use super::state::{load_progress, state_dir};

const FILE: &str = "gui-foryou.json";
const SHOWN: usize = 20;
/// Titles that say what the viewer likes now, the last ones.
const RECENT: usize = 5;

const SIMILAR: &str = "query ($ids: [Int]) { Page(perPage: 5) { \
    media(id_in: $ids, type: ANIME) { recommendations(sort: RATING_DESC, perPage: 9) { \
    nodes { rating mediaRecommendation { id type isAdult title { romaji english } \
    coverImage { large } } } } } } }";

/// Rails of suggestions, computed once a day. Empty for someone who has not
/// watched anything yet.
pub async fn for_you(language: String) -> HomeFeed {
    let work = move || {
        let runtime = tokio::runtime::Builder::new_current_thread().enable_all().build().ok()?;
        Some(runtime.block_on(suggestions(&language)))
    };
    let found = tokio::task::spawn_blocking(work).await.ok().flatten();
    found.unwrap_or(HomeFeed { sections: Vec::new() })
}

struct Watched {
    source: String,
    title: String,
    season: String,
    url: String,
}

fn cache_path() -> Option<PathBuf> {
    Some(state_dir().ok()?.join(FILE))
}

async fn suggestions(language: &str) -> HomeFeed {
    let day = chrono::Local::now().format("%Y-%m-%d").to_string();
    let progress = load_progress();
    let history = recent_first(&progress);
    // Another title watched changes what to suggest, another episode does not.
    let mut from: Vec<&str> = history.iter().take(RECENT).map(|one| one.title.as_str()).collect();
    from.sort_unstable();
    let from = from.join("|");
    let kept = cache_path()
        .and_then(|path| fs::read(path).ok())
        .and_then(|body| serde_json::from_slice::<Value>(&body).ok());
    if let Some(kept) = kept.filter(|kept| {
        kept["day"] == day.as_str() && kept["language"] == language && kept["from"] == from.as_str()
    }) {
        return home_from_json(&kept["feed"]);
    }
    let Ok(client) = WreqHttpClient::new() else {
        return HomeFeed { sections: Vec::new() };
    };
    let http: Arc<dyn HttpClient> = Arc::new(client);
    let seen: HashSet<String> =
        history.iter().map(|one| plain_title(&without_season(&one.title))).collect();
    let limit = Duration::from_secs(20);
    let (films, animes) = tokio::join!(
        tokio::time::timeout(limit, same_genres(&http, &progress, &history, &seen)),
        tokio::time::timeout(limit, similar_animes(&http, &history, &seen)),
    );
    let sections: Vec<HomeSection> = [("Pour toi", films), ("Animes pour toi", animes)]
        .into_iter()
        .map(|(title, items)| HomeSection {
            title: title.to_string(),
            items: items.unwrap_or_default(),
        })
        // Two or three posters alone look like a mistake.
        .filter(|section| section.items.len() >= 4)
        .collect();
    let feed = HomeFeed { sections };
    if let (false, Some(path)) = (feed.sections.is_empty(), cache_path()) {
        let kept = json!({ "day": day, "language": language, "from": from, "feed": home_to_json(&feed) });
        let _ = fs::write(path, kept.to_string());
    }
    feed
}

fn recent_first(progress: &Value) -> Vec<Watched> {
    let mut entries: Vec<&Value> =
        progress["history"].as_object().into_iter().flat_map(|all| all.values()).collect();
    entries.sort_by_key(|entry| std::cmp::Reverse(entry["last_watched"].as_str().unwrap_or("")));
    let text = |entry: &Value, key: &str| entry[key].as_str().unwrap_or("").to_string();
    entries
        .into_iter()
        .map(|entry| Watched {
            source: text(entry, "provider"),
            title: text(entry, "series_title"),
            season: text(entry, "season_title"),
            url: text(entry, "series_url"),
        })
        .collect()
}

async fn similar_animes(
    http: &Arc<dyn HttpClient>,
    history: &[Watched],
    seen: &HashSet<String>,
) -> Vec<MediaCard> {
    let mut ids: Vec<i64> = Vec::new();
    for one in history.iter().filter(|one| is_anime(&one.source)).take(2 * RECENT) {
        let mut id = known_entry(&one.source, &one.title, &one.season, &one.url);
        if id.is_none() {
            // Without an account nothing was recognised yet: the title tells.
            let title = without_season(&one.title);
            let found = anilist::search(http, &title).await;
            id = pick_anime(&found, &title, 1, 0).map(|media| media.id);
        }
        if let Some(id) = id.filter(|id| !ids.contains(id)) {
            ids.push(id);
        }
        if ids.len() == RECENT {
            break;
        }
    }
    if ids.is_empty() {
        return Vec::new();
    }
    match ask(http, "", SIMILAR, json!({ "ids": ids })).await {
        Ok(answer) => rank_animes(&answer, &ids, seen),
        Err(_) => Vec::new(),
    }
}

/// The ones that several watched animes lead to come first.
fn rank_animes(answer: &Value, watched: &[i64], seen: &HashSet<String>) -> Vec<MediaCard> {
    let mut points: HashMap<i64, (i64, MediaCard)> = HashMap::new();
    let nodes = answer["Page"]["media"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|media| media["recommendations"]["nodes"].as_array())
        .flatten();
    for node in nodes {
        let media = &node["mediaRecommendation"];
        let Some(id) = media["id"].as_i64().filter(|id| !watched.contains(id)) else {
            continue;
        };
        let names: Vec<&str> =
            ["english", "romaji"].iter().filter_map(|name| media["title"][*name].as_str()).collect();
        let known = names.iter().any(|name| seen.contains(&plain_title(&without_season(name))));
        if known || names.is_empty() || media["type"] != "ANIME" || media["isAdult"] == true {
            continue;
        }
        let rating = node["rating"].as_i64().unwrap_or(0).clamp(0, 300);
        points
            .entry(id)
            .and_modify(|(points, _)| *points += rating + 150)
            .or_insert_with(|| {
                let card = MediaCard {
                    source: "GoldenAnime".to_string(),
                    title: names[0].to_string(),
                    url: format!("anilist:{id}"),
                    image: media["coverImage"]["large"].as_str().unwrap_or("").to_string(),
                    kind: "anime".to_string(),
                    subtitle: "GoldenAnime".to_string(),
                };
                (rating, card)
            });
    }
    let mut ranked: Vec<_> = points.into_iter().collect();
    ranked.sort_by_key(|(id, (points, _))| (std::cmp::Reverse(*points), *id));
    ranked.into_iter().take(SHOWN).map(|(_, (_, card))| card).collect()
}

async fn same_genres(
    http: &Arc<dyn HttpClient>,
    progress: &Value,
    history: &[Watched],
    seen: &HashSet<String>,
) -> Vec<MediaCard> {
    let recent: Vec<&Watched> = history
        .iter()
        .filter(|one| !is_anime(&one.source) && one.source != "Live TV")
        .take(RECENT)
        .collect();
    let mut liked: HashMap<&'static str, usize> = HashMap::new();
    for one in recent {
        let mut genres = noted_genres(progress, &one.title);
        if genres.is_empty() {
            genres = looked_up_genres(http, one).await;
        }
        for genre in genres {
            *liked.entry(genre).or_default() += 1;
        }
    }
    let mut liked: Vec<_> = liked.into_iter().collect();
    liked.sort_by_key(|(genre, count)| (std::cmp::Reverse(*count), *genre));
    let lists = liked.iter().take(2).flat_map(|(genre, _)| [(*genre, true), (*genre, false)]);
    let lists = futures::future::join_all(
        lists.map(|(genre, is_movie)| async move { (is_movie, cinemeta::top(http, genre, is_movie).await) }),
    )
    .await;
    // One of each in turn: a rail of films only would hide the series.
    let mut chosen = Vec::new();
    let mut known = seen.clone();
    for place in 0..SHOWN {
        for (is_movie, items) in &lists {
            let Some(item) = items.get(place) else {
                continue;
            };
            if item.poster.is_empty() || !known.insert(plain_title(&item.name)) {
                continue;
            }
            let kind = if *is_movie { "movie" } else { "series" };
            chosen.push(MediaCard {
                source: "GoldenMS".to_string(),
                title: item.name.clone(),
                url: goldenms_media_url(kind, &item.id),
                image: item.poster.clone(),
                kind: kind.to_string(),
                subtitle: "GoldenMS".to_string(),
            });
        }
    }
    chosen.truncate(SHOWN);
    chosen
}

/// Titles of the same genres, the most watched first. The page of each finds
/// it in the language of the viewer.
pub async fn similar_titles(title: String, genres: Vec<String>, is_movie: bool) -> Vec<MediaCard> {
    let mut wanted: Vec<&'static str> = Vec::new();
    for genre in genres.iter().flat_map(|genre| public_genres(genre)) {
        if !wanted.contains(&genre) {
            wanted.push(genre);
        }
    }
    let Ok(client) = freeflix_http::WreqHttpClient::new() else {
        return Vec::new();
    };
    let http: Arc<dyn HttpClient> = Arc::new(client);
    let lists = futures::future::join_all(
        wanted.iter().take(2).map(|genre| cinemeta::top(&http, genre, is_movie)),
    )
    .await;
    let kind = if is_movie { "movie" } else { "series" };
    let common = in_every_list(&lists, &plain_title(&without_season(&title)));
    common
        .into_iter()
        .take(SHOWN)
        .map(|item| MediaCard {
            source: "GoldenMS".to_string(),
            title: item.name.clone(),
            url: goldenms_media_url(kind, &item.id),
            image: item.poster.clone(),
            kind: kind.to_string(),
            subtitle: String::new(),
        })
        .collect()
}

/// Those of both genres first, then one of each in turn.
fn in_every_list<'a>(
    lists: &'a [Vec<cinemeta::CinemetaItem>],
    but: &str,
) -> Vec<&'a cinemeta::CinemetaItem> {
    let everywhere = |id: &str| lists.iter().all(|list| list.iter().any(|item| item.id == id));
    let longest = lists.iter().map(Vec::len).max().unwrap_or(0);
    let mut turns: Vec<&cinemeta::CinemetaItem> =
        (0..longest).flat_map(|place| lists.iter().filter_map(move |list| list.get(place))).collect();
    let mut known = std::collections::HashSet::new();
    turns.retain(|item| {
        !item.poster.is_empty()
            && plain_title(&item.name) != but
            && known.insert(item.id.clone())
    });
    turns.sort_by_key(|item| !everywhere(&item.id));
    turns
}

fn noted_genres(progress: &Value, title: &str) -> Vec<&'static str> {
    let events = progress["watch_events"].as_array().into_iter().flatten().rev();
    let genres = events
        .filter(|event| event["series"] == title)
        .filter_map(|event| event["genres"].as_array())
        .find(|genres| !genres.is_empty());
    let mut found: Vec<&'static str> =
        genres.into_iter().flatten().filter_map(|genre| genre.as_str()).flat_map(public_genres).collect();
    found.dedup();
    found
}

async fn looked_up_genres(http: &Arc<dyn HttpClient>, one: &Watched) -> Vec<&'static str> {
    let title = without_season(&one.title);
    let wanted = plain_title(&title);
    for is_movie in [matches!(one.season.as_str(), "Movie" | "Film" | ""), false] {
        let found = cinemeta::search(http, &title, is_movie).await;
        if let Some(item) = found.iter().find(|item| plain_title(&item.name) == wanted) {
            let meta = cinemeta::detail(http, &item.id, is_movie).await.unwrap_or(Value::Null);
            let genres = cinemeta::list_field(&meta, "genres");
            return genres.iter().flat_map(|genre| public_genres(genre)).collect();
        }
        if !is_movie {
            break;
        }
    }
    Vec::new()
}

/// French or English names, "Science-Fiction & Fantastique" included, as the
/// public lists call them.
fn public_genres(name: &str) -> Vec<&'static str> {
    const NAMES: [(&str, &str); 26] = [
        ("action", "Action"),
        ("aventure", "Adventure"),
        ("adventure", "Adventure"),
        ("animation", "Animation"),
        ("biograph", "Biography"),
        ("biopic", "Biography"),
        ("comedie", "Comedy"),
        ("comedy", "Comedy"),
        ("crime", "Crime"),
        ("policier", "Crime"),
        ("documenta", "Documentary"),
        ("drame", "Drama"),
        ("drama", "Drama"),
        ("famil", "Family"),
        ("fantas", "Fantasy"),
        ("guerre", "War"),
        ("war", "War"),
        ("histoire", "History"),
        ("history", "History"),
        ("horreur", "Horror"),
        ("horror", "Horror"),
        ("myster", "Mystery"),
        ("romance", "Romance"),
        ("sci", "Sci-Fi"),
        ("thriller", "Thriller"),
        ("western", "Western"),
    ];
    let mut found = Vec::new();
    for word in plain_title(name).split_whitespace() {
        for (start, genre) in NAMES {
            if word.starts_with(start) && !found.contains(&genre) {
                found.push(genre);
            }
        }
    }
    found
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn genres_are_read_in_both_languages() {
        assert_eq!(public_genres("Science-Fiction & Fantastique"), ["Sci-Fi", "Fantasy"]);
        assert_eq!(public_genres("Mystère"), ["Mystery"]);
        assert_eq!(public_genres("Comédie dramatique"), ["Comedy", "Drama"]);
        assert_eq!(public_genres("Sci-Fi"), ["Sci-Fi"]);
        assert!(public_genres("Erotica").is_empty());
        let progress = json!({"watch_events": [
            {"series": "A", "genres": ["Drame"]}, {"series": "A", "genres": []},
            {"series": "B", "genres": ["Horreur"]}
        ]});
        assert_eq!(noted_genres(&progress, "A"), ["Drama"]);
    }

    #[test]
    fn animes_suggested_twice_come_first_and_seen_ones_never() {
        let node = |id: i64, title: &str, rating: i64, adult: bool| {
            json!({"rating": rating, "mediaRecommendation": {"id": id, "type": "ANIME",
                "isAdult": adult, "title": {"romaji": title, "english": null},
                "coverImage": {"large": "https://i/x.jpg"}}})
        };
        let answer = json!({"Page": {"media": [
            {"recommendations": {"nodes": [
                node(1, "Seul", 200, false), node(2, "Deux fois", 90, false),
                node(3, "Deja Vu Season 2", 300, false), node(4, "Adulte", 300, true),
                {"rating": 5, "mediaRecommendation": null}
            ]}},
            {"recommendations": {"nodes": [node(2, "Deux fois", 90, false), node(9, "Vu", 9, false)]}}
        ]}});
        let seen = HashSet::from([plain_title("Deja Vu")]);
        let titles: Vec<String> =
            rank_animes(&answer, &[9], &seen).into_iter().map(|card| card.title).collect();
        assert_eq!(titles, ["Deux fois", "Seul"]);
    }

    /// Needs FREEFLIX_STATE_DIR on a copy of a real history.
    #[tokio::test]
    #[ignore = "live"]
    async fn live_suggestions() {
        for section in suggestions("fr").await.sections {
            println!("FORYOU {}", section.title);
            for card in section.items {
                println!("FORYOU   {} | {} | {}", card.title, card.url, !card.image.is_empty());
            }
        }
    }
}
