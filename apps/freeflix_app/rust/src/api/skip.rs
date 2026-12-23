//! Opening, recap and credits of an episode, from the public databases filled
//! in by viewers: AniSkip for anime, IntroDB and TheIntroDB for series.

use std::sync::Arc;
use std::time::Duration;

use freeflix_http::{HttpClient, WreqHttpClient};
use freeflix_sources::anilist::{self, AniListMedia};
use serde_json::Value;

use super::language::{anime_names, imdb_search, pick_imdb, plain_title, without_season};

/// A cut of the episode moves everything: such timings are not used.
const LENGTH_TOLERANCE: f64 = 20.0;

#[derive(Clone, Debug, PartialEq)]
pub struct SkipSegment {
    /// "intro", "recap" or "outro".
    pub kind: String,
    /// In seconds.
    pub start: f64,
    pub end: f64,
}

/// Empty when nobody described this episode. `duration` in seconds.
pub async fn skip_segments(
    source: String,
    series_title: String,
    season_title: String,
    episode_title: String,
    duration: f64,
) -> Vec<SkipSegment> {
    let Some(episode) = episode_number(&episode_title) else {
        return Vec::new();
    };
    let season = season_number(&season_title)
        .or_else(|| season_number(&series_title))
        .unwrap_or(1);
    let work = async move {
        let http: Arc<dyn HttpClient> = Arc::new(WreqHttpClient::new()?);
        let found = if is_anime(&source) {
            anime_segments(&http, &series_title, season, episode, duration).await
        } else {
            series_segments(&http, &series_title, season, episode).await
        };
        anyhow::Ok(sensible(found, duration))
    };
    let run = move || freeflix_http::block_on_io(tokio::time::timeout(Duration::from_secs(20), work));
    match tokio::task::spawn_blocking(run).await {
        Ok(Ok(Ok(Ok(found)))) => found,
        _ => Vec::new(),
    }
}

pub(crate) fn is_anime(source: &str) -> bool {
    matches!(source, "Anime-Sama" | "HiAnime" | "GoldenAnime" | "French-Manga")
}

fn numbers(text: &str) -> impl Iterator<Item = u32> + '_ {
    text.split(|c: char| !c.is_ascii_digit())
        .filter_map(|part| part.parse().ok())
}

/// Number that follows `word`, as in "Saison 2".
fn number_after(text: &str, words: &[&str]) -> Option<u32> {
    let text = plain_words(text);
    words.iter().find_map(|word| {
        let rest = &text[text.find(word)? + word.len()..];
        let rest = rest.trim_start();
        rest.starts_with(|c: char| c.is_ascii_digit())
            .then(|| numbers(rest).next())
            .flatten()
    })
}

fn plain_words(text: &str) -> String {
    text.to_lowercase().replace('é', "e")
}

pub(crate) fn episode_number(title: &str) -> Option<u32> {
    number_after(title, &["episode", "ep."]).or_else(|| numbers(title).next())
}

pub(crate) fn season_number(title: &str) -> Option<u32> {
    number_after(title, &["saison", "season"])
}

/// Season an AniList title stands for: "2nd Season", "Season 2", "Title 2".
pub(crate) fn anime_season(name: &str) -> u32 {
    let name = name.to_lowercase();
    // The number of a part is not the one of a season.
    let name = &name[..part_at(&name).unwrap_or(name.len())];
    if let Some(season) = season_number(&name) {
        return season;
    }
    let words: Vec<&str> = name.split_whitespace().collect();
    for pair in words.windows(2) {
        if pair[1].starts_with("season") {
            if let Some(season) = numbers(pair[0]).next() {
                return season;
            }
        }
    }
    match words.last() {
        Some(&"ii") if words.len() > 1 => 2,
        Some(&"iii") if words.len() > 1 => 3,
        Some(last) if words.len() > 1 => match last.parse() {
            Ok(season @ 2..=9) => season,
            _ => 1,
        },
        _ => 1,
    }
}

/// Where "Part 2" or "Cour 2" starts, in lower case.
fn part_at(name: &str) -> Option<usize> {
    [" part ", " cour "].iter().find_map(|word| {
        let start = name.find(word)?;
        name[start + word.len()..]
            .starts_with(|c: char| c.is_ascii_digit())
            .then_some(start)
    })
}

/// "Title Part 2" goes on with the season of "Title".
pub(crate) fn is_later_part(name: &str) -> bool {
    let name = name.to_lowercase();
    part_at(&name).is_some_and(|start| numbers(&name[start..]).next().unwrap_or(1) > 1)
}

/// Wrong timings are worse than none: the title and the season must match.
pub(crate) fn pick_anime<'a>(
    found: &'a [AniListMedia],
    title: &str,
    season: u32,
    episode: u32,
) -> Option<&'a AniListMedia> {
    let wanted = plain_title(title);
    let named = |media: &AniListMedia, fits: &dyn Fn(&str) -> bool| {
        anime_names(media)
            .iter()
            .any(|name| fits(&plain_title(name)) && anime_season(name) == season)
    };
    let fitting: Vec<_> = found
        .iter()
        .filter(|media| {
            media.id_mal > 0
                && matches!(media.format.as_str(), "TV" | "TV_SHORT" | "ONA")
                && (media.episodes == 0 || episode <= media.episodes)
                && !anime_names(media).iter().any(|name| is_later_part(name))
        })
        .collect();
    let exact = fitting.iter().find(|media| named(media, &|name| name == wanted));
    // "Demon Slayer" for "Demon Slayer: Kimetsu no Yaiba": the oldest one is
    // the season itself, the others are its sequels.
    let longer = || {
        fitting
            .iter()
            .filter(|media| named(media, &|name| name.starts_with(&format!("{wanted} "))))
            .min_by_key(|media| media.year.parse::<u32>().unwrap_or(u32::MAX))
    };
    exact.or_else(longer).copied()
}

async fn anime_segments(
    http: &Arc<dyn HttpClient>,
    title: &str,
    season: u32,
    episode: u32,
    duration: f64,
) -> Vec<SkipSegment> {
    let title = without_season(title);
    let found = anilist::search(http, &title).await;
    let Some(media) = pick_anime(&found, &title, season, episode) else {
        return Vec::new();
    };
    let url = format!(
        "https://api.aniskip.com/v2/skip-times/{}/{episode}?types[]=op&types[]=ed\
         &types[]=mixed-op&types[]=mixed-ed&types[]=recap&episodeLength=0",
        media.id_mal
    );
    parse_aniskip(&json(http, &url).await, duration)
}

fn parse_aniskip(body: &Value, duration: f64) -> Vec<SkipSegment> {
    let entries = body["results"].as_array().cloned().unwrap_or_default();
    entries
        .iter()
        .filter_map(|entry| {
            let length = entry["episodeLength"].as_f64().unwrap_or(0.0);
            if length > 0.0 && duration > 0.0 && (length - duration).abs() > LENGTH_TOLERANCE {
                return None;
            }
            let kind = match entry["skipType"].as_str()? {
                "op" | "mixed-op" => "intro",
                "ed" | "mixed-ed" => "outro",
                "recap" => "recap",
                _ => return None,
            };
            Some(SkipSegment {
                kind: kind.to_string(),
                start: entry["interval"]["startTime"].as_f64()?,
                end: entry["interval"]["endTime"].as_f64()?,
            })
        })
        .collect()
}

async fn series_segments(
    http: &Arc<dyn HttpClient>,
    title: &str,
    season: u32,
    episode: u32,
) -> Vec<SkipSegment> {
    let title = without_season(title);
    let candidates = imdb_search(http, &title).await;
    let Some(series) = pick_imdb(&candidates, &[&title], false, None, None) else {
        return Vec::new();
    };
    let query = format!("imdb_id={}&season={season}&episode={episode}", series.id);
    let first = format!("https://api.introdb.app/segments?{query}");
    let second = format!("https://api.theintrodb.org/v2/media?{query}");
    let (first, second) = tokio::join!(json(http, &first), json(http, &second));
    let mut found = parse_introdb(&first);
    for segment in parse_introdb(&second) {
        if !found.iter().any(|known| known.kind == segment.kind) {
            found.push(segment);
        }
    }
    found
}

/// Both answer with the same names; one gives lists, the other objects.
fn parse_introdb(body: &Value) -> Vec<SkipSegment> {
    [
        ("intro", "intro"),
        ("recap", "recap"),
        ("outro", "outro"),
        ("credits", "outro"),
    ]
    .iter()
    .filter_map(|(name, kind)| {
        let entry = match &body[*name] {
            Value::Array(entries) => entries.first()?,
            entry => entry,
        };
        let seconds = |key: &str| entry[key].as_f64().map(|value| value / 1000.0);
        let (start, end) = (seconds("start_ms"), seconds("end_ms"));
        if start.is_none() && end.is_none() {
            return None;
        }
        Some(SkipSegment {
            kind: kind.to_string(),
            start: start.unwrap_or(0.0),
            // Without an end, the credits last until the end.
            end: end.unwrap_or(f64::MAX),
        })
    })
    .collect()
}

async fn json(http: &Arc<dyn HttpClient>, url: &str) -> Value {
    match http.get(url).await {
        Ok(response) if response.status == 200 => {
            serde_json::from_str(&response.body).unwrap_or(Value::Null)
        }
        _ => Value::Null,
    }
}

/// One segment of each kind, inside the video, at a believable place.
fn sensible(found: Vec<SkipSegment>, duration: f64) -> Vec<SkipSegment> {
    let mut kept: Vec<SkipSegment> = Vec::new();
    for mut segment in found {
        if duration > 0.0 {
            segment.end = segment.end.min(duration);
        }
        let length = segment.end - segment.start;
        let placed = duration <= 0.0
            || if segment.kind == "outro" {
                segment.start > duration / 2.0
            } else {
                segment.end < duration / 2.0
            };
        let believable = length >= 5.0 && (segment.kind == "outro" || length <= 300.0);
        if placed && believable && !kept.iter().any(|known| known.kind == segment.kind) {
            kept.push(segment);
        }
    }
    kept
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn numbers_are_read_in_titles() {
        assert_eq!(episode_number("Épisode 12 - Les 3 frères"), Some(12));
        assert_eq!(episode_number("7. Le retour"), Some(7));
        assert_eq!(episode_number("Film"), None);
        assert_eq!(season_number("From - Saison 3"), Some(3));
        assert_eq!(season_number("Les saisons"), None);
        assert_eq!(anime_season("Jujutsu Kaisen 2nd Season"), 2);
        assert_eq!(anime_season("Attack on Titan Season 3"), 3);
        assert_eq!(anime_season("Overlord II"), 2);
        assert_eq!(anime_season("Titre Part 2"), 1);
        assert_eq!(anime_season("Titre 2nd Season Part 2"), 2);
        assert!(is_later_part("Titre 2nd Season Part 2") && !is_later_part("Titre Part 1"));
        assert!(!is_later_part("A Part of Me 2"));
        assert_eq!(anime_season("Mob Psycho 100"), 1);
    }

    #[test]
    fn answers_become_segments() {
        let anime = json!({"results": [
            {"interval": {"startTime": 5.6, "endTime": 95.6}, "skipType": "op", "episodeLength": 1435.0},
            {"interval": {"startTime": 1295.0, "endTime": 1385.0}, "skipType": "ed", "episodeLength": 1426.0},
            {"interval": {"startTime": 10.0, "endTime": 100.0}, "skipType": "op", "episodeLength": 1500.0}
        ]});
        let found = sensible(parse_aniskip(&anime, 1430.0), 1430.0);
        let kinds: Vec<&str> = found.iter().map(|segment| segment.kind.as_str()).collect();
        assert_eq!(kinds, ["intro", "outro"]);
        assert_eq!(found[0].end, 95.6);
        assert!(parse_aniskip(&anime, 1300.0).is_empty(), "another cut");

        let series = json!({
            "intro": {"start_ms": 314500, "end_ms": 331000}, "recap": null, "outro": null
        });
        assert_eq!(parse_introdb(&series)[0].start, 314.5);
        let lists = json!({
            "intro": [{"start_ms": null, "end_ms": 60000}],
            "credits": [{"start_ms": 2848809, "end_ms": null}]
        });
        let found = sensible(parse_introdb(&lists), 2900.0);
        assert_eq!((found[0].start, found[0].end), (0.0, 60.0));
        assert_eq!((found[1].kind.as_str(), found[1].end), ("outro", 2900.0));
    }

    #[tokio::test]
    #[ignore = "live"]
    async fn live_skip_segments() {
        for (source, title, season, episode, duration) in [
            ("French-Stream", "Breaking Bad", "Saison 1", "Episode 2", 2901.0),
            ("Anime-Sama", "Demon Slayer", "Saison 1", "Episode 1", 1435.0),
            ("Anime-Sama", "Jujutsu Kaisen", "Saison 2", "Episode 3", 0.0),
        ] {
            let found = skip_segments(
                source.into(),
                title.into(),
                season.into(),
                episode.into(),
                duration,
            )
            .await;
            println!("SKIP {title}: {found:?}");
        }
    }
}
