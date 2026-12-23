//! Interface and content language, and the bridge between the French and the
//! English sources: the same title opened in the language the user picked.

use std::collections::HashMap;
use std::sync::{Arc, Mutex, OnceLock};
use std::time::Duration;

use anyhow::{anyhow, Result};
use freeflix_http::{HttpClient, WreqHttpClient};
use freeflix_sources::anilist::{self, AniListMedia};
use futures::StreamExt;
use serde_json::{json, Value};

use super::media::{goldenms_media_url, open_media_inner, MediaCard};
use super::search::{search_source_inner, SearchHit};
use super::state::{load_progress, progress_lock, save_progress};

const LOOKUP_TIMEOUT: Duration = Duration::from_secs(25);
const HOME_LOOKUPS: usize = 10;

/// `language` and `anime_language` are shared with the terminal version.
#[derive(Clone, Debug)]
pub struct LanguagePrefs {
    /// "fr" or "en": language of the texts of the app.
    pub interface: String,
    /// "fr" or "en": language of the films, series and anime.
    pub content: String,
    /// False until the user went through the welcome screen of the app.
    pub chosen: bool,
}

fn code(value: Option<&Value>) -> Option<String> {
    value
        .and_then(Value::as_str)
        .filter(|value| matches!(*value, "fr" | "en"))
        .map(str::to_string)
}

#[flutter_rust_bridge::frb(sync)]
pub fn language_prefs() -> LanguagePrefs {
    let progress = load_progress();
    let interface = code(progress.get("language")).unwrap_or_else(|| "fr".to_string());
    LanguagePrefs {
        content: code(progress.get("anime_language")).unwrap_or_else(|| interface.clone()),
        interface,
        chosen: progress.get("app_language_chosen").and_then(Value::as_bool) == Some(true),
    }
}

pub fn save_language_prefs(interface: String, content: String) -> Result<()> {
    let clean = |value: &str| if value == "en" { "en" } else { "fr" };
    let _guard = progress_lock();
    let mut progress = load_progress();
    let object = progress
        .as_object_mut()
        .ok_or_else(|| anyhow!("progress.json n'est pas un objet"))?;
    object.insert("language".to_string(), json!(clean(&interface)));
    object.insert("anime_language".to_string(), json!(clean(&content)));
    object.insert("app_language_chosen".to_string(), json!(true));
    save_progress(&progress)
}

/// "fr", "en", or empty for a source without a language of its own (live TV).
#[flutter_rust_bridge::frb(sync)]
pub fn source_language(source: String) -> String {
    match source.as_str() {
        "French-Stream" | "Coflix" | "Anime-Sama" | "French-Manga" | "Papystreaming" => "fr",
        "GoldenMS" | "HiAnime" | "GoldenAnime" | "YTS" | "Nyaa" => "en",
        _ => "",
    }
    .to_string()
}

/// The same film, series or anime on a source of `language`; `None` when it
/// was not found there.
pub async fn find_in_language(card: MediaCard, language: String) -> Option<MediaCard> {
    static FOUND: OnceLock<Mutex<HashMap<(String, String), MediaCard>>> = OnceLock::new();
    let found = FOUND.get_or_init(Default::default);
    let key = (language.clone(), format!("{}|{}", card.source, card.url));
    if let Some(card) = found.lock().ok()?.get(&key) {
        return Some(card.clone());
    }
    let result = tokio::task::spawn_blocking(move || {
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .ok()?;
        let http: Arc<dyn HttpClient> = Arc::new(WreqHttpClient::new().ok()?);
        runtime.block_on(async {
            let lookup = async {
                match (card.kind.as_str(), language.as_str()) {
                    ("live", _) => None,
                    ("anime", "en") => anime_to_english(&http, &card).await,
                    ("anime", _) => anime_to_french(&http, &card).await,
                    (_, "en") => film_to_english(&http, &card).await,
                    _ => film_to_french(&http, &card).await,
                }
            };
            tokio::time::timeout(LOOKUP_TIMEOUT, lookup).await.ok()?
        })
    })
    .await
    .ok()
    .flatten()?;
    if let Ok(mut found) = found.lock() {
        found.insert(key, result.clone());
    }
    Some(result)
}

/// What a source adds to a title: "Jujutsu Kaisen (TV)", "[Dub]", "2nd
/// Season", "Part 2". Another source does not write it, and nothing is found.
pub(crate) fn without_labels(title: &str) -> String {
    static LABELS: OnceLock<[regex::Regex; 2]> = OnceLock::new();
    let [bracketed, ending] = LABELS.get_or_init(|| {
        [
            r"(?i)\s*[(\[]\s*(tv|ona|dub(bed)?|sub(bed)?|vf|vo|vostfr|uncensored|uncut|non censuré)\s*[)\]]\s*",
            r"(?i)[\s:–-]+(\d+(st|nd|rd|th)\s+season|(part|partie|cour)\s+\d+|vostfr|vf)\s*$",
        ]
        .map(|pattern| regex::Regex::new(pattern).expect("static pattern"))
    });
    let mut kept = bracketed.replace_all(title.trim(), " ").trim().to_string();
    // "Title 2nd Season Part 2" ends with two of them.
    loop {
        let shorter = ending.replace(&kept, "").trim().to_string();
        if shorter.is_empty() || shorter == kept {
            break;
        }
        kept = shorter;
    }
    if kept.is_empty() {
        title.trim().to_string()
    } else {
        kept
    }
}

/// Lower-case words without accents, season nor year: "Tracker - Saison 4"
/// and "tracker" are the same title.
pub(crate) fn plain_title(title: &str) -> String {
    let title = &without_labels(split_year(title).0);
    let mut plain = String::new();
    for character in title.to_lowercase().chars() {
        let replacement = match character {
            'à' | 'â' | 'ä' | 'á' | 'ã' => "a",
            'é' | 'è' | 'ê' | 'ë' => "e",
            'î' | 'ï' | 'í' => "i",
            'ô' | 'ö' | 'ó' | 'õ' | 'ō' => "o",
            'ù' | 'û' | 'ü' | 'ú' | 'ū' => "u",
            'ç' => "c",
            'ñ' => "n",
            'œ' => "oe",
            '&' => " and ",
            '\'' | '’' => " ",
            other if other.is_alphanumeric() => {
                plain.push(other);
                continue;
            }
            _ => " ",
        };
        plain.push_str(replacement);
    }
    let words: Vec<&str> = plain.split_whitespace().collect();
    let end = words
        .iter()
        .enumerate()
        .position(|(index, word)| {
            index > 0
                && matches!(*word, "saison" | "season")
                && words
                    .get(index + 1)
                    .is_some_and(|next| next.chars().all(|c| c.is_ascii_digit()))
        })
        .unwrap_or(words.len());
    words[..end].join(" ")
}

/// "Dune (2021)" gives "Dune" and 2021. A bare number stays in the title:
/// "Blade Runner 2049" is not dated.
fn split_year(title: &str) -> (&str, Option<i32>) {
    let title = title.trim();
    let year = title
        .strip_suffix(')')
        .and_then(|rest| rest.rsplit_once('('))
        .filter(|(name, year)| !name.trim().is_empty() && year.len() == 4)
        .and_then(|(name, year)| Some((name.trim(), year.parse::<i32>().ok()?)));
    match year {
        Some((name, year)) => (name, Some(year)),
        None => (title, None),
    }
}

pub(crate) fn same_title(left: &str, right: &str) -> bool {
    // Page names lose their apostrophes: "s'habille" becomes "shabille".
    let compact = |title: &str| plain_title(title).replace(' ', "");
    let (left, right) = (compact(left), compact(right));
    !left.is_empty() && left == right
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct ImdbTitle {
    pub(crate) id: String,
    pub(crate) name: String,
    image: String,
    is_movie: bool,
    year: i32,
}

fn parse_imdb(body: &str) -> Vec<ImdbTitle> {
    let Ok(value) = serde_json::from_str::<Value>(body) else {
        return Vec::new();
    };
    let entries = value["d"].as_array().cloned().unwrap_or_default();
    entries
        .iter()
        .filter_map(|entry| {
            let id = entry["id"].as_str()?;
            let is_movie = match entry["qid"].as_str()? {
                "movie" | "tvMovie" => true,
                "tvSeries" | "tvMiniSeries" => false,
                _ => return None,
            };
            id.starts_with("tt").then(|| ImdbTitle {
                id: id.to_string(),
                name: entry["l"].as_str().unwrap_or_default().to_string(),
                image: entry["i"]["imageUrl"]
                    .as_str()
                    .unwrap_or_default()
                    .replacen("._V1_.", "._V1_SX500.", 1),
                is_movie,
                year: entry["y"].as_i64().unwrap_or(0) as i32,
            })
        })
        .collect()
}

/// IMDb knows the titles of a film in every language.
pub(crate) async fn imdb_search(http: &Arc<dyn HttpClient>, title: &str) -> Vec<ImdbTitle> {
    let title = title.trim().to_lowercase();
    if title.is_empty() {
        return Vec::new();
    }
    let encoded: String = url::form_urlencoded::byte_serialize(title.as_bytes())
        .collect::<String>()
        .replace('+', "%20");
    let url = format!("https://v3.sg.media-imdb.com/suggestion/x/{encoded}.json");
    match http.get(&url).await {
        Ok(response) if response.status == 200 => parse_imdb(&response.body),
        _ => Vec::new(),
    }
}

/// Best candidate: same kind, then the right year, then the right name.
/// Without a year to check against, an old homonym must not win over a title
/// that is supposed to be new.
pub(crate) fn pick_imdb<'a>(
    candidates: &'a [ImdbTitle],
    names: &[&str],
    is_movie: bool,
    year: Option<i32>,
    recent_only: Option<i32>,
) -> Option<&'a ImdbTitle> {
    let named = |entry: &ImdbTitle| names.iter().any(|name| same_title(name, &entry.name));
    let mut same_kind = candidates.iter().filter(|entry| entry.is_movie == is_movie);
    if let Some(year) = year {
        // A series is dated by its first season, a source by the current one.
        let fits = |entry: &&ImdbTitle| {
            if is_movie {
                (entry.year - year).abs() <= 1
            } else {
                entry.year > 0 && entry.year <= year + 1
            }
        };
        let fitting: Vec<_> = same_kind.filter(fits).collect();
        return fitting
            .iter()
            .find(|entry| named(entry))
            .or_else(|| fitting.first().filter(|_| is_movie))
            .copied();
    }
    if let Some(oldest) = recent_only {
        return same_kind.find(|entry| entry.year >= oldest);
    }
    same_kind.find(|entry| named(entry))
}

fn golden_card(card: &MediaCard, found: &ImdbTitle) -> MediaCard {
    let kind = if found.is_movie { "movie" } else { "series" };
    MediaCard {
        source: "GoldenMS".to_string(),
        title: found.name.clone(),
        url: goldenms_media_url(kind, &found.id),
        image: if found.image.is_empty() {
            card.image.clone()
        } else {
            found.image.clone()
        },
        kind: kind.to_string(),
        subtitle: "GoldenMS".to_string(),
    }
}

pub(crate) fn without_season(title: &str) -> String {
    let title = &without_labels(title);
    let lower = title.to_lowercase();
    let cut = ["saison ", "season "]
        .iter()
        .filter_map(|word| lower.find(word))
        .min();
    match cut {
        Some(cut) if cut > 0 && title.is_char_boundary(cut) => title[..cut]
            .trim_end_matches([' ', '-', '–', ':', '('])
            .to_string(),
        _ => title.to_string(),
    }
}

async fn film_to_english(http: &Arc<dyn HttpClient>, card: &MediaCard) -> Option<MediaCard> {
    let title = without_season(&card.title);
    // The page of the source holds the original title and the year.
    let (page, by_title) = tokio::join!(
        open_media_inner(card.source.clone(), card.url.clone()),
        imdb_search(http, &title)
    );
    let info = page.ok().map(|page| page.info);
    let original = info
        .as_ref()
        .map(|info| without_season(&info.original_title))
        .unwrap_or_default();
    let year = info
        .as_ref()
        .and_then(|info| info.year.get(..4)?.parse::<i32>().ok());
    let is_movie = card.kind != "series";
    let names = [original.as_str(), title.as_str()];
    if !original.is_empty() {
        let candidates = imdb_search(http, &original).await;
        if let Some(found) = pick_imdb(&candidates, &names, is_movie, year, None) {
            return Some(golden_card(card, found));
        }
    }
    pick_imdb(&by_title, &names, is_movie, year, None).map(|found| golden_card(card, found))
}

fn card_from_hit(hit: SearchHit, image: &str) -> MediaCard {
    MediaCard {
        subtitle: hit.source.clone(),
        source: hit.source,
        title: hit.title,
        url: hit.url,
        image: if hit.image.is_empty() {
            image.to_string()
        } else {
            hit.image
        },
        kind: hit.kind,
    }
}

fn fits_year(wanted: Option<i32>, title: &str) -> bool {
    match (wanted, split_year(title).1) {
        (Some(wanted), Some(found)) => (wanted - found).abs() <= 1,
        _ => true,
    }
}

/// First result, in the order of `sources`, whose title is one of `names`.
async fn find_on_sources(
    sources: &[&str],
    names: &[String],
    kind: &str,
    year: Option<i32>,
    image: &str,
) -> Option<MediaCard> {
    let mut searches = Vec::new();
    for source in sources {
        for name in names {
            searches.push(search_source_inner(
                name.clone(),
                source.to_string(),
                false,
            ));
        }
    }
    let mut answers = futures::stream::iter(searches).buffered(4);
    while let Some(answer) = answers.next().await {
        let hit = answer.unwrap_or_default().into_iter().find(|hit| {
            hit.kind == kind
                && fits_year(year, &hit.title)
                && names.iter().any(|name| same_title(name, &hit.title))
        });
        if let Some(hit) = hit {
            return Some(card_from_hit(hit, image));
        }
    }
    None
}

pub(crate) fn distinct(names: Vec<String>) -> Vec<String> {
    let mut kept: Vec<String> = Vec::new();
    for name in names {
        if !plain_title(&name).is_empty() && !kept.iter().any(|other| same_title(other, &name)) {
            kept.push(name);
        }
    }
    kept
}

async fn film_to_french(http: &Arc<dyn HttpClient>, card: &MediaCard) -> Option<MediaCard> {
    let title = without_season(&card.title);
    let is_movie = card.kind != "series";
    let kind = if is_movie { "movie" } else { "series" };
    let imdb_id = card.url.split(':').find(|part| part.starts_with("tt"));
    // The year tells the remakes apart. A series is dated by its first
    // season, the sources by the current one: no use there.
    let year = match imdb_id {
        Some(id) if is_movie => imdb_search(http, &title)
            .await
            .into_iter()
            .find(|entry| entry.id == id)
            .map(|entry| entry.year),
        _ => None,
    };
    let names = [title.clone()];
    let (same_name, translated) = tokio::join!(
        find_on_sources(&["French-Stream", "Coflix"], &names, kind, year, &card.image),
        find_by_original_title(&title, kind, year, &card.image),
    );
    translated.or(same_name)
}

/// French-Stream also answers to original titles, and its pages show them:
/// "The Devil Wears Prada" is found under its French name.
async fn find_by_original_title(
    title: &str,
    kind: &str,
    year: Option<i32>,
    image: &str,
) -> Option<MediaCard> {
    let hits = search_source_inner(title.to_string(), "French-Stream".to_string(), false)
        .await
        .ok()?;
    let candidates = hits
        .into_iter()
        .filter(|hit| hit.kind == kind && fits_year(year, &hit.title))
        .take(5);
    let checks = candidates.map(|hit| async move {
        let page = open_media_inner(hit.source.clone(), hit.url.clone()).await.ok()?;
        let original = without_season(&page.info.original_title);
        (same_title(&original, title) || same_title(&hit.title, title)).then_some(hit)
    });
    let found = futures::future::join_all(checks).await;
    found
        .into_iter()
        .flatten()
        .next()
        .map(|hit| card_from_hit(hit, image))
}

pub(crate) fn anime_names(media: &AniListMedia) -> Vec<String> {
    distinct(vec![
        media.title_romaji.clone(),
        media.title_english.clone(),
        media.title.clone(),
    ])
}

/// AniList entry of an anime, whatever the language of its title.
async fn anilist_match(http: &Arc<dyn HttpClient>, title: &str) -> Option<AniListMedia> {
    let title = without_season(title);
    let results = anilist::search(http, &title).await;
    let exact = results.iter().position(|media| {
        anime_names(media).iter().any(|name| same_title(name, &title))
    });
    // The AniList search is by relevance: its first answer also covers
    // spelling variants, as long as one title contains the other.
    let close = || {
        let wanted = plain_title(&title);
        results.iter().position(|media| {
            anime_names(media).iter().any(|name| {
                let name = plain_title(name);
                wanted.len() >= 4 && (name.contains(&wanted) || wanted.contains(&name))
            })
        })
    };
    exact.or_else(close).map(|index| results[index].clone())
}

async fn anime_to_english(http: &Arc<dyn HttpClient>, card: &MediaCard) -> Option<MediaCard> {
    let media = anilist_match(http, &card.title).await?;
    Some(MediaCard {
        source: "GoldenAnime".to_string(),
        title: media.title.clone(),
        url: format!("anilist:{}", media.id),
        image: if media.image.is_empty() {
            card.image.clone()
        } else {
            media.image.clone()
        },
        kind: "anime".to_string(),
        subtitle: "GoldenAnime".to_string(),
    })
}

async fn anime_to_french(http: &Arc<dyn HttpClient>, card: &MediaCard) -> Option<MediaCard> {
    let id = card
        .url
        .strip_prefix("anilist:")
        .and_then(|rest| rest.split(':').next()?.parse::<i64>().ok());
    let media = match id {
        Some(id) => anilist::media(http, id).await,
        None => anilist_match(http, &card.title).await,
    };
    let mut names = vec![without_season(&card.title)];
    if let Some(media) = &media {
        names.extend(anime_names(media));
    }
    let names = distinct(names);
    find_on_sources(&["Anime-Sama", "French-Manga"], &names, "anime", None, &card.image).await
}

/// English version of the French novelties: same titles, with their English
/// name and poster. A title that IMDb does not know keeps its French card,
/// which is looked up again when it is opened.
pub(crate) async fn english_cards(
    http: &Arc<dyn HttpClient>,
    cards: Vec<MediaCard>,
    recent_only: bool,
) -> Vec<MediaCard> {
    let this_year = 1970 + (std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|time| time.as_secs())
        .unwrap_or(0)
        / 31_556_952) as i32;
    let lookups = cards.into_iter().map(|card| async move {
        let title = without_season(&card.title);
        let candidates = imdb_search(http, &title).await;
        let is_movie = card.kind != "series";
        let found = pick_imdb(&candidates, &[&title], is_movie, None, None).or_else(|| {
            let oldest = (recent_only && is_movie).then_some(this_year - 2);
            oldest.and_then(|_| pick_imdb(&candidates, &[&title], is_movie, None, oldest))
        });
        match found {
            Some(found) => golden_card(&card, found),
            None => card,
        }
    });
    let mut seen = std::collections::HashSet::new();
    let cards: Vec<MediaCard> = futures::stream::iter(lookups)
        .buffered(HOME_LOOKUPS)
        .collect()
        .await;
    // Two seasons of a series are a single card in English.
    cards
        .into_iter()
        .filter(|card| seen.insert(card.url.clone()))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn titles_are_compared_without_accents_season_nor_punctuation() {
        assert!(same_title("L'Odyssée", "L’Odyssee"));
        assert!(same_title("Tracker - Saison 4", "Tracker"));
        assert!(same_title("Le diable s'habille en Prada", "le diable shabille en prada"));
        assert!(!same_title("From", "From Hell"));
        assert!(!same_title("", ""));
        assert!(same_title("Dune (2021)", "Dune"));
        assert!(!same_title("Blade Runner 2049", "Blade Runner"));
        // "Saison" alone may be part of a real title.
        assert!(!same_title("Hors saison", "Hors"));
        assert_eq!(without_season("Tracker - Saison 4"), "Tracker");
        assert_eq!(without_season("Saison morte"), "Saison morte");
        // What only one source writes.
        for title in [
            "Jujutsu Kaisen (TV)",
            "(TV) Jujutsu Kaisen",
            "JUJUTSU KAISEN [Dub]",
            "Jujutsu Kaisen 2nd Season",
            "Jujutsu Kaisen Season 2 Part 2",
            "Jujutsu Kaisen VOSTFR",
        ] {
            assert!(same_title(title, "Jujutsu Kaisen"), "{title}");
            assert_eq!(without_season(title).to_lowercase(), "jujutsu kaisen", "{title}");
        }
        assert!(!same_title("Reality TV", "Reality"));
        assert!(!same_title("Jujutsu Kaisen 0", "Jujutsu Kaisen"));
        assert_eq!(without_season("Dune: Part 2"), "Dune");
        assert_eq!(without_season("(TV)"), "(TV)");
    }

    fn title(id: &str, name: &str, is_movie: bool, year: i32) -> ImdbTitle {
        ImdbTitle {
            id: id.into(),
            name: name.into(),
            image: String::new(),
            is_movie,
            year,
        }
    }

    #[test]
    fn the_right_homonym_is_picked() {
        let all = [
            title("tt1", "From", true, 2010),
            title("tt2", "From", false, 2022),
            title("tt3", "The Devil Wears Prada 2", true, 2026),
            title("tt4", "The Devil Wears Prada", true, 2006),
        ];
        let pick = |names: &[&str], movie, year, recent| {
            pick_imdb(&all, names, movie, year, recent).map(|entry| entry.id.as_str())
        };
        assert_eq!(pick(&["From"], false, Some(2024), None), Some("tt2"));
        assert_eq!(pick(&["Le diable s'habille en Prada"], true, Some(2006), None), Some("tt4"));
        assert_eq!(pick(&["Le diable s'habille en Prada 2"], true, None, Some(2024)), Some("tt3"));
        assert_eq!(pick(&["Unknown"], true, None, None), None);
    }

    #[tokio::test(flavor = "multi_thread")]
    #[ignore = "live network"]
    async fn live_titles_cross_languages() {
        let card = |source: &str, title: &str, url: &str, kind: &str| MediaCard {
            source: source.into(),
            title: title.into(),
            url: url.into(),
            image: String::new(),
            kind: kind.into(),
            subtitle: String::new(),
        };
        let cases = [
            (card("French-Stream", "From - Saison 1", "https://fs26.lol/15110779-from-saison-1.html", "series"), "en", "tt9813792"),
            (card("GoldenMS", "The Devil Wears Prada", "goldenms:movie:tt0458352", "movie"), "fr", "diable"),
            (card("GoldenMS", "From", "goldenms:series:tt9813792", "series"), "fr", "from-saison"),
            (card("Anime-Sama", "Shingeki no Kyojin", "x", "anime"), "en", "anilist:16498"),
            (card("GoldenAnime", "Attack on Titan", "anilist:16498", "anime"), "fr", ""),
        ];
        let runs = cases.map(|(card, language, expected)| async move {
            let started = std::time::Instant::now();
            let found = find_in_language(card.clone(), language.into()).await;
            let url = found.as_ref().map(|card| card.url.clone()).unwrap_or_default();
            println!("LANG {} ({}) -> {language}: {} {url} {:?}", card.title, card.source,
                found.map(|card| format!("{} [{}]", card.title, card.source)).unwrap_or("rien".into()),
                started.elapsed());
            !url.is_empty() && url.contains(expected)
        });
        for name in ["From", "The Devil Wears Prada", "Inside Out", "Money Heist"] {
            let hits = search_source_inner(name.into(), "French-Stream".into(), false).await;
            println!("LANG FS {name}: {:?}", hits.map(|hits| hits.iter().take(5)
                .map(|hit| format!("{} [{}]", hit.title, hit.kind)).collect::<Vec<_>>()));
        }
        let results = futures::future::join_all(runs).await;
        println!("LANG {results:?}");
        assert!(results.iter().filter(|ok| **ok).count() >= 4);
    }

    /// The same anime from one language to the other, by the name each source
    /// gives it.
    #[tokio::test]
    #[ignore = "live"]
    async fn live_labels_do_not_hide_an_anime() {
        for (source, title, language) in [
            ("HiAnime", "Jujutsu Kaisen (TV)", "fr"),
            ("HiAnime", "Jujutsu Kaisen 2nd Season", "fr"),
            ("HiAnime", "Jujutsu Kaisen 0", "fr"),
            ("Anime-Sama", "Jujutsu Kaisen", "en"),
        ] {
            let card = MediaCard {
                source: source.into(),
                title: title.into(),
                url: format!("test-{title}"),
                image: String::new(),
                kind: "anime".into(),
                subtitle: String::new(),
            };
            let found = find_in_language(card, language.into()).await;
            let found = found.map(|card| format!("{} | {} | {}", card.source, card.title, card.url));
            println!("ANIME {title} -> {language}: {found:?}");
        }
    }
}
