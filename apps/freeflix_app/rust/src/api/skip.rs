//! Opening, recap and credits of an episode, from the public databases filled
//! in by viewers: AniSkip for anime, IntroDB and TheIntroDB for series.

use std::sync::Arc;
use std::time::Duration;

use freeflix_http::{HttpClient, WreqHttpClient};
use freeflix_sources::anilist::{self, AniListMedia};
use serde_json::Value;

use super::language::{anime_names, imdb_search, pick_imdb, plain_title, without_season};

/// Another cut of the episode moves everything: such timings are not used. The
/// opening must be exact; the credits only lead to the next episode.
fn length_tolerance(kind: &str) -> f64 {
    if kind == "outro" { 20.0 } else { 10.0 }
}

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
    let number = episode_number(&episode_title);
    let film = matches!(season_title.to_lowercase().as_str(), "movie" | "film")
        || (number.is_none() && season_number(&season_title).is_none());
    let episode = match number {
        Some(episode) if !film => episode,
        _ if film => 0,
        _ => return Vec::new(),
    };
    let season = season_number(&season_title)
        .or_else(|| season_number(&series_title))
        .unwrap_or(1);
    let work = async move {
        let http: Arc<dyn HttpClient> = Arc::new(WreqHttpClient::new()?);
        let found = if film {
            film_segments(&http, &series_title, duration).await
        } else if is_anime(&source) {
            anime_segments(&http, &series_title, &season_title, season, episode, duration).await
        } else {
            series_segments(&http, &series_title, season, episode, duration).await
        };
        anyhow::Ok(sensible(found, duration))
    };
    let run = move || freeflix_http::block_on_io(tokio::time::timeout(Duration::from_secs(35), work));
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
    number_after(title, &["episode", "ep."])
        .or_else(|| after_season_mark(title))
        .or_else(|| numbers(title).next())
}

/// "S02E05": the first number is the one of the season.
fn after_season_mark(title: &str) -> Option<u32> {
    static MARK: std::sync::OnceLock<regex::Regex> = std::sync::OnceLock::new();
    let mark = MARK.get_or_init(|| regex::Regex::new(r"(?i)\bs\d{1,2}\s?e(\d{1,4})\b").expect("static"));
    mark.captures(title)?[1].parse().ok()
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

/// The page of AniList and the number there of an episode. A source counts the
/// two halves of a season in one go, AniList starts again at 1.
fn locate_anime<'a>(
    found: &'a [AniListMedia],
    title: &str,
    season_title: &str,
    season: u32,
    episode: u32,
) -> Option<(&'a AniListMedia, u32)> {
    let wanted_part = number_after(season_title, &["partie ", "part ", "cour "]).unwrap_or(1);
    if wanted_part == 1 {
        if let Some(media) = pick_anime(found, title, season, episode) {
            return Some((media, episode));
        }
    }
    let usable = |media: &AniListMedia| {
        media.id_mal > 0 && matches!(media.format.as_str(), "TV" | "TV_SHORT" | "ONA")
    };
    let part = |name: &str| {
        let name = name.to_lowercase();
        part_at(&name).and_then(|start| numbers(&name[start..]).next()).unwrap_or(1)
    };
    let base = |name: &str| {
        let name = name.to_lowercase();
        plain_title(&name[..part_at(&name).unwrap_or(name.len())])
    };
    let wanted = plain_title(title);
    // "The Final Season" has no number: it comes after those that have one.
    let is_last = |name: &str| {
        let name = name.to_lowercase();
        name[..part_at(&name).unwrap_or(name.len())].trim_end().ends_with("final season")
    };
    let numbered = found
        .iter()
        .filter(|media| usable(media))
        .flat_map(anime_names)
        .filter(|name| !is_last(name) && base(name) == wanted)
        .map(|name| anime_season(&name))
        .max();
    let first = pick_anime(found, title, season, 1).or_else(|| {
        let final_one = |media: &&AniListMedia| {
            usable(media)
                && anime_names(media)
                    .iter()
                    .any(|name| is_last(name) && part(name) == 1 && base(name) == wanted)
        };
        found.iter().find(final_one).filter(|_| numbered.is_some_and(|known| known + 1 == season))
    })?;
    let last = anime_names(first).iter().any(|name| is_last(name));
    let bases: Vec<String> = anime_names(first).iter().map(|name| base(name)).collect();
    let mut left = episode;
    let mut media = first;
    for number in 1..=4 {
        if number > 1 {
            media = found.iter().filter(|media| usable(media)).find(|media| {
                anime_names(media).iter().any(|name| {
                    part(name) == number
                        && bases.contains(&base(name))
                        && is_last(name) == last
                        && (last || anime_season(name) == season)
                })
            })?;
        }
        if number < wanted_part {
            continue;
        }
        if media.episodes == 0 || left <= media.episodes {
            return Some((media, left));
        }
        if wanted_part > 1 {
            return None;
        }
        left -= media.episodes;
    }
    None
}

async fn anime_segments(
    http: &Arc<dyn HttpClient>,
    title: &str,
    season_title: &str,
    season: u32,
    episode: u32,
    duration: f64,
) -> Vec<SkipSegment> {
    let title = without_season(title);
    let found = anilist::search(http, &title).await;
    let Some((media, episode)) = locate_anime(&found, &title, season_title, season, episode) else {
        return Vec::new();
    };
    let id = media.id_mal;
    with_neighbours(episode, duration, |episode| aniskip(http, id, episode, duration)).await
}

async fn aniskip(
    http: &Arc<dyn HttpClient>,
    id: i64,
    episode: u32,
    duration: f64,
) -> Vec<SkipSegment> {
    let ask = |length: f64| {
        let url = format!(
            "https://api.aniskip.com/v2/skip-times/{}/{episode}?types[]=op&types[]=ed\
             &types[]=mixed-op&types[]=mixed-ed&types[]=recap&episodeLength={length:.3}",
            id
        );
        async move { json(http, &url).await }
    };
    if duration <= 0.0 {
        return parse_aniskip(&[ask(0.0).await], duration);
    }
    // The base gives the favourite timings around a length, not the closest:
    // asked a little lower and higher, it also gives those of this very cut.
    let (exact, lower, higher) =
        tokio::join!(ask(duration), ask(duration - 15.0), ask(duration + 15.0));
    parse_aniskip(&[exact, lower, higher], duration)
}

/// An episode nobody described, between others that are: what is at the same
/// place in two of them is there too. One alone proves nothing.
async fn with_neighbours<F, W>(episode: u32, duration: f64, ask: F) -> Vec<SkipSegment>
where
    F: Fn(u32) -> W,
    W: std::future::Future<Output = Vec<SkipSegment>>,
{
    let mut found = sensible(ask(episode).await, duration);
    let has = |found: &[SkipSegment], kind: &str| found.iter().any(|one| one.kind == kind);
    if has(&found, "intro") && has(&found, "outro") {
        return found;
    }
    let (before, after, further, later) = tokio::join!(
        async { if episode > 1 { ask(episode - 1).await } else { Vec::new() } },
        ask(episode + 1),
        async { if episode > 2 { ask(episode - 2).await } else { Vec::new() } },
        ask(episode + 2),
    );
    let around = [before, after, further, later].map(|one| sensible(one, duration));
    for kind in ["intro", "outro"] {
        if !has(&found, kind) {
            found.extend(agreed(&around, kind));
        }
    }
    found
}

/// What two episodes have at the same place, to the second or nearly.
fn agreed(around: &[Vec<SkipSegment>], kind: &str) -> Option<SkipSegment> {
    let known: Vec<&SkipSegment> =
        around.iter().filter_map(|one| one.iter().find(|segment| segment.kind == kind)).collect();
    known.iter().enumerate().find_map(|(index, one)| {
        let same = |other: &&&SkipSegment| {
            (one.start - other.start).abs() <= 2.0 && (one.end - other.end).abs() <= 2.0
        };
        known[index + 1..].iter().find(same).map(|_| (*one).clone())
    })
}

/// Those made on the closest length come first.
fn parse_aniskip(bodies: &[Value], duration: f64) -> Vec<SkipSegment> {
    let mut found: Vec<(f64, SkipSegment)> = bodies
        .iter()
        .filter_map(|body| body["results"].as_array())
        .flatten()
        .filter_map(|entry| {
            let kind = match entry["skipType"].as_str()? {
                "op" | "mixed-op" => "intro",
                "ed" | "mixed-ed" => "outro",
                "recap" => "recap",
                _ => return None,
            };
            let length = entry["episodeLength"].as_f64().unwrap_or(0.0);
            let gap = match (length > 0.0, duration > 0.0) {
                (true, true) => (length - duration).abs(),
                // Nothing to compare: after those that are known to fit.
                (false, true) => length_tolerance(kind),
                _ => 0.0,
            };
            if gap > length_tolerance(kind) {
                return None;
            }
            // Of a shorter cut: a button that comes late loses nothing, one that
            // comes early hides the last scene.
            let late = if kind == "outro" && length > 0.0 && gap > 2.0 {
                (duration - length).max(0.0)
            } else {
                0.0
            };
            let segment = SkipSegment {
                kind: kind.to_string(),
                start: entry["interval"]["startTime"].as_f64()? + late,
                end: entry["interval"]["endTime"].as_f64()?,
            };
            Some((gap, segment))
        })
        .collect();
    found.sort_by(|a, b| a.0.total_cmp(&b.0));
    found.into_iter().map(|(_, segment)| segment).collect()
}

/// Only TheIntroDB describes films.
async fn film_segments(http: &Arc<dyn HttpClient>, title: &str, duration: f64) -> Vec<SkipSegment> {
    let candidates = imdb_search(http, title).await;
    let translated = || candidates.first().filter(|first| first.is_movie);
    let named = candidates.iter().filter(|one| {
        one.is_movie && super::language::same_title(title, &one.name)
    });
    // Remakes share their name: the length tells which one is being watched.
    for film in named.chain(translated()).take(3) {
        let url = format!("https://api.theintrodb.org/v2/media?imdb_id={}", film.id);
        let found = same_cut(parse_introdb(&json(http, &url).await), duration);
        if credits_fit(&found, duration) {
            return found;
        }
    }
    Vec::new()
}

/// The credits of a film take its last minutes. Elsewhere, it is another film.
fn credits_fit(found: &[SkipSegment], duration: f64) -> bool {
    let credits = found.iter().find(|segment| segment.kind == "outro");
    credits.is_some_and(|credits| {
        duration <= 0.0
            || (credits.start > duration * 0.85 && credits.start < duration - 20.0)
    })
}

async fn series_segments(
    http: &Arc<dyn HttpClient>,
    title: &str,
    season: u32,
    episode: u32,
    duration: f64,
) -> Vec<SkipSegment> {
    let title = without_season(title);
    let candidates = imdb_search(http, &title).await;
    // "Mercredi" is found under the name "Wednesday": IMDb knows the French
    // titles, but only gives the English one. Its first answer is then the one.
    let translated = || candidates.first().filter(|first| !first.is_movie);
    let Some(series) = pick_imdb(&candidates, &[&title], false, None, None).or_else(translated)
    else {
        return Vec::new();
    };
    let id = series.id.as_str();
    with_neighbours(episode, duration, |episode| introdb(http, id, season, episode, duration)).await
}

async fn introdb(
    http: &Arc<dyn HttpClient>,
    id: &str,
    season: u32,
    episode: u32,
    duration: f64,
) -> Vec<SkipSegment> {
    let query = format!("imdb_id={id}&season={season}&episode={episode}");
    let first = format!("https://api.introdb.app/segments?{query}");
    let second = format!("https://api.theintrodb.org/v2/media?{query}");
    let (first, second) = tokio::join!(json(http, &first), json(http, &second));
    let mut found = same_cut(parse_introdb(&first), duration);
    for segment in same_cut(parse_introdb(&second), duration) {
        if !found.iter().any(|known| known.kind == segment.kind) {
            found.push(segment);
        }
    }
    found
}

/// Timings that go past the end of the video were made on a longer one, where
/// everything is elsewhere: none of them is right here.
fn same_cut(found: Vec<SkipSegment>, duration: f64) -> Vec<SkipSegment> {
    let past = |segment: &SkipSegment| segment.end < f64::MAX && segment.end > duration + 5.0;
    if duration > 0.0 && found.iter().any(past) {
        return Vec::new();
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

/// A connection that blinks must not cost the button for the whole episode.
async fn json(http: &Arc<dyn HttpClient>, url: &str) -> Value {
    for pause in [0, 1, 2] {
        tokio::time::sleep(Duration::from_secs(pause)).await;
        match tokio::time::timeout(Duration::from_secs(4), http.get(url)).await {
            Ok(Ok(response)) if response.status == 200 => {
                return serde_json::from_str(&response.body).unwrap_or(Value::Null);
            }
            Ok(Ok(response)) if response.status != 429 && response.status < 500 => break,
            _ => {}
        }
    }
    Value::Null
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
    kept.sort_by(|a, b| a.start.total_cmp(&b.start));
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
        let anime = [anime];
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

    #[test]
    fn the_halves_of_a_season_are_one_for_a_source() {
        let media = |id_mal: i64, name: &str, episodes: u32| AniListMedia {
            id_mal,
            title: name.into(),
            title_romaji: name.into(),
            title_english: name.into(),
            format: "TV".into(),
            episodes,
            year: "2020".into(),
            ..blank()
        };
        let titan = [
            media(1, "Attack on Titan", 25),
            media(4, "Attack on Titan Final Season", 16),
            media(2, "Attack on Titan Season 2", 12),
            media(3, "Attack on Titan Season 3", 12),
            media(5, "Attack on Titan Final Season Part 2", 12),
            media(6, "Attack on Titan Season 3 Part 2", 10),
        ];
        let at = |season_title: &str, season, episode| {
            locate_anime(&titan, "Attack on Titan", season_title, season, episode)
                .map(|(media, episode)| (media.id_mal, episode))
        };
        assert_eq!(at("Saison 1", 1, 3), Some((1, 3)));
        assert_eq!(at("Saison 3", 3, 12), Some((3, 12)));
        assert_eq!(at("Saison 3", 3, 13), Some((6, 1)));
        assert_eq!(at("Saison 3 Partie 2", 3, 4), Some((6, 4)));
        assert_eq!(at("Saison 4", 4, 5), Some((4, 5)));
        assert_eq!(at("Saison 4", 4, 20), Some((5, 4)));
        assert_eq!(at("Saison 1", 1, 26), None, "not the end of the last season");
        assert_eq!(at("Saison 2", 2, 13), None);
        assert_eq!(at("Saison 6", 6, 1), None);

        let spy = [media(7, "SPY x FAMILY", 12), media(8, "SPY x FAMILY Cour 2", 13)];
        let found = locate_anime(&spy, "Spy x Family", "Saison 1", 1, 14);
        assert_eq!(found.map(|(media, episode)| (media.id_mal, episode)), Some((8, 2)));
    }

    fn blank() -> AniListMedia {
        AniListMedia {
            id: 1,
            id_mal: 0,
            title: String::new(),
            title_romaji: String::new(),
            title_english: String::new(),
            title_native: String::new(),
            image: String::new(),
            synopsis: String::new(),
            genres: Vec::new(),
            year: String::new(),
            episodes: 0,
            format: String::new(),
            status: String::new(),
            rating: String::new(),
            studios: Vec::new(),
            season: String::new(),
        }
    }

    #[test]
    fn the_length_tells_a_film_from_its_remake() {
        let found = parse_introdb(&json!({"credits": [{"start_ms": 7726981, "end_ms": null}]}));
        assert!(credits_fit(&found, 8178.0));
        assert!(!credits_fit(&found, 7000.0) && !credits_fit(&found, 10800.0));
        assert!(!credits_fit(&[], 8178.0));
    }

    #[test]
    fn two_neighbours_are_needed_to_fill_a_hole() {
        let intro = |start: f64| {
            vec![SkipSegment { kind: "intro".into(), start, end: start + 90.0 }]
        };
        assert_eq!(agreed(&[intro(10.0), vec![], intro(11.0)], "intro").unwrap().start, 10.0);
        assert!(agreed(&[intro(10.0), intro(60.0)], "intro").is_none());
        assert!(agreed(&[intro(10.0)], "intro").is_none());
    }

    #[test]
    fn timings_of_the_same_cut_win() {
        let op = |start: f64, end: f64, length: f64| {
            json!({"results": [{"interval": {"startTime": start, "endTime": end},
                "skipType": "op", "episodeLength": length}]})
        };
        // The favourite was made on a longer video.
        let bodies = [op(4.0, 96.0, 1443.0), op(0.0, 90.0, 1435.0)];
        let found = sensible(parse_aniskip(&bodies, 1435.0), 1435.0);
        assert_eq!((found.len(), found[0].start, found[0].end), (1, 0.0, 90.0));
        assert!(parse_aniskip(&[op(4.0, 96.0, 1452.0)], 1435.0).is_empty());

        let series = || parse_introdb(&json!({
            "intro": {"start_ms": 60000, "end_ms": 90000},
            "outro": {"start_ms": 2843000, "end_ms": 2901000}
        }));
        assert_eq!(same_cut(series(), 2901.0).len(), 2);
        assert!(same_cut(series(), 2700.0).is_empty(), "made on a longer video");
    }

    #[tokio::test]
    #[ignore = "live"]
    async fn live_skip_segments() {
        for (source, title, season, episode, duration) in [
            ("French-Stream", "Breaking Bad", "Saison 1", "Episode 2", 2901.0),
            ("Anime-Sama", "Demon Slayer", "Saison 1", "Episode 1", 1435.0),
            ("Anime-Sama", "Attack on Titan", "Saison 1", "Episode 3", 1435.0),
            ("Anime-Sama", "Attack on Titan", "Saison 3", "Episode 14", 1435.0),
            ("Anime-Sama", "Attack on Titan", "Saison 4", "Episode 18", 1435.0),
            ("Anime-Sama", "Spy x Family", "Saison 1", "Episode 14", 1440.0),
            ("French-Stream", "The Matrix", "Movie", "The Matrix", 8178.0),
            ("Coflix", "Inception", "Movie", "Inception", 8880.0),
            ("French-Stream", "Mercredi", "Saison 1", "Episode 2", 0.0),
            ("French-Stream", "La Casa de Papel", "Saison 1", "Episode 2", 0.0),
            ("French-Stream", "Le Jeu de la dame", "Saison 1", "Episode 2", 0.0),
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
