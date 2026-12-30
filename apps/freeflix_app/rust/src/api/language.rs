//! Interface and content language, and the bridge between the French and the
//! English sources: the same title opened in the language the user picked.

use std::collections::HashMap;
use std::sync::{Arc, Mutex, OnceLock};
use std::time::Duration;

use anyhow::{anyhow, Result};
use freeflix_http::{HttpClient, WreqHttpClient};
use freeflix_sources::anilist::{self, AniListMedia};
use freeflix_sources::anime_sama::AnimeSama;
use freeflix_sources::french_manga::FrenchManga;
use futures::StreamExt;
use serde_json::{json, Value};

use super::anilist_sync::season_after;
use super::media::{complete, goldenms_media_url, open_page, MediaCard};
use super::search::{search_source_inner, SearchHit};
use super::skip::{anime_season, is_later_part, season_number};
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
            r"(?i)[\s:,–-]+(\d+(st|nd|rd|th)\s+season|(part|partie|cour)\s+\d+|(the\s+)?final\s+season|vostfr|vf)\s*$",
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
    pub(crate) is_movie: bool,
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
    // The page of the source holds the original title and, most often, the
    // year: only without it is somebody else asked.
    let page = async {
        let mut page = open_page(card.source.clone(), card.url.clone()).await?;
        if page.info.year.is_empty() {
            complete(&mut page).await?;
        }
        anyhow::Ok(page)
    };
    let (page, by_title) = tokio::join!(page, imdb_search(http, &title));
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
        let page = open_page(hit.source.clone(), hit.url.clone()).await.ok()?;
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

/// Every name written on the page of a source: its title, then the others,
/// which come as one text separated by commas.
pub(crate) fn listed_names(title: &str, others: &str) -> Vec<String> {
    let parts: Vec<&str> = others
        .split([',', '|', '、'])
        .flat_map(|part| part.split(" / "))
        .map(str::trim)
        .filter(|part| !part.is_empty())
        .collect();
    let mut names = vec![without_season(title), without_season(others)];
    // Some titles have a comma of their own.
    names.extend(parts.windows(2).map(|pair| without_season(&pair.join(", "))));
    // Half a title of that kind is too short to mean anything.
    let whole = parts.iter().filter(|part| plain_title(part).chars().count() >= 4);
    names.extend(whole.map(|part| without_season(part)));
    distinct(names)
}

/// What comes before the second title: "Frieren: Beyond Journey's End".
fn main_part(title: &str) -> Option<String> {
    let cut = [": ", " : ", " - ", " – ", " -"].iter().filter_map(|mark| title.find(mark)).min()?;
    let short = title[..cut].trim();
    (plain_title(short).chars().count() >= 4).then(|| short.to_string())
}

/// Names on the page of an anime, without the rest: the score, the pictures
/// and the synopsis cost several requests more.
async fn page_names(source: &str, url: &str) -> Vec<String> {
    let read = async {
        let http: Arc<dyn HttpClient> = Arc::new(WreqHttpClient::new().ok()?);
        let url = &super::state::current_address(source, url);
        let (title, metadata) = match source {
            "Anime-Sama" => {
                let origin = super::media::anime_origin();
                let anime = AnimeSama::new(http, origin).series(url).await.ok()?;
                (anime.title, anime.metadata)
            }
            "French-Manga" => {
                let origin = super::remote::address(source);
                let show = FrenchManga::new(http, origin).show(url).await.ok()?;
                (show.title, show.metadata)
            }
            _ => return None,
        };
        Some(listed_names(&title, &metadata.original_title))
    };
    // One slow page must not use up the time of the whole search.
    tokio::time::timeout(Duration::from_secs(8), read).await.ok().flatten().unwrap_or_default()
}

/// The results that are the wanted anime. The page of a result tells its other
/// names when the titles differ. A source with a page per season gives the
/// wanted one first.
pub(crate) async fn same_anime(
    hits: Vec<SearchHit>,
    names: &[String],
    season: u32,
) -> Vec<SearchHit> {
    let wanted = |title: &str| {
        let title = without_season(title);
        names.iter().any(|name| same_title(name, &title))
    };
    let (mut found, others): (Vec<_>, Vec<_>) =
        hits.into_iter().partition(|hit| wanted(&hit.title));
    if found.is_empty() {
        let pages = others.into_iter().take(4).map(|hit| async {
            page_names(&hit.source, &hit.url).await.iter().any(|name| wanted(name)).then_some(hit)
        });
        found = futures::future::join_all(pages).await.into_iter().flatten().collect();
    }
    found.sort_by_key(|hit| match season_number(&hit.title) {
        Some(number) if number == season => 0,
        None => 1,
        Some(number) => 1 + number,
    });
    found
}

fn exact_match<'a>(results: &'a [AniListMedia], title: &str) -> Option<&'a AniListMedia> {
    let named = |media: &&AniListMedia| {
        anime_names(media).iter().any(|name| same_title(name, title))
    };
    // "Title Season 2" also carries the name: the first season is the entry.
    results
        .iter()
        .filter(named)
        .min_by_key(|media| (anime_season(&media.title_romaji), is_later_part(&media.title_romaji)))
}

/// The AniList search is by relevance: a longer or shorter form of the same
/// title is accepted, but not a few words lost in another one.
fn close_match<'a>(results: &'a [AniListMedia], title: &str) -> Option<&'a AniListMedia> {
    let wanted = plain_title(title);
    results.iter().find(|media| {
        anime_names(media).iter().any(|name| {
            let name = plain_title(name);
            let most_of_it = name.len() * 10 >= wanted.len() * 6;
            wanted.len() >= 4
                && (name.contains(&wanted) || (most_of_it && wanted.contains(&name)))
        })
    })
}

/// AniList entry of an anime, whatever the language of its title. The page of
/// the source knows other names when that one says nothing to AniList.
async fn anilist_match(http: &Arc<dyn HttpClient>, card: &MediaCard) -> Option<AniListMedia> {
    let title = without_season(&card.title);
    let results = anilist::search(http, &title).await;
    if let Some(media) = exact_match(&results, &title) {
        return Some(media.clone());
    }
    let names = page_names(&card.source, &card.url).await;
    for name in names.iter().filter(|name| !same_title(name, &title)).take(5) {
        let results = anilist::search(http, name).await;
        if let Some(media) = exact_match(&results, name) {
            return Some(media.clone());
        }
    }
    close_match(&results, &title).cloned()
}

async fn anime_to_english(http: &Arc<dyn HttpClient>, card: &MediaCard) -> Option<MediaCard> {
    let season = season_number(&card.title).unwrap_or(1);
    let media = tokio::time::timeout(Duration::from_secs(10), anilist_match(http, card)).await;
    let Some(mut media) = media.ok().flatten() else {
        return on_hianime(card, season).await;
    };
    if season > 1 && anime_season(&media.title_romaji) != season {
        // AniList has an entry per season.
        if let Ok(Some(id)) = season_after(http, "", media.id, season).await {
            media = anilist::media(http, id).await.unwrap_or(media);
        }
    }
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

/// AniList does not know it, or does not answer now.
async fn on_hianime(card: &MediaCard, season: u32) -> Option<MediaCard> {
    let mut names = vec![without_season(&card.title)];
    names.extend(page_names(&card.source, &card.url).await);
    let names = distinct(names);
    let queries = &names[..names.len().min(4)];
    let hits = search_all("HiAnime", queries).await;
    let mut found: Vec<_> = hits
        .into_iter()
        .filter(|hit| names.iter().any(|name| same_title(name, &without_season(&hit.title))))
        .collect();
    // A page per season there.
    found.sort_by_key(|hit| (anime_season(&hit.title).abs_diff(season), is_later_part(&hit.title)));
    found.into_iter().next().map(|hit| card_from_hit(hit, &card.image))
}

async fn anime_to_french(http: &Arc<dyn HttpClient>, card: &MediaCard) -> Option<MediaCard> {
    let title = without_season(&card.title);
    let season = season_number(&card.title).unwrap_or_else(|| anime_season(&card.title));
    // The French pages know most names of an anime: AniList, which only
    // answers so many times a minute, is asked when they do not.
    let own = [title.clone()];
    if let (Some(hit), _) = french_anime(&["Anime-Sama"], &own, season).await {
        return Some(card_from_hit(hit, &card.image));
    }
    let id = card
        .url
        .strip_prefix("anilist:")
        .and_then(|rest| rest.split(':').next()?.parse::<i64>().ok());
    let media = async {
        match id {
            Some(id) => anilist::media(http, id).await,
            None => anilist_match(http, card).await,
        }
    };
    let media = tokio::time::timeout(Duration::from_secs(8), media).await.ok().flatten();
    let mut names = vec![title];
    if let Some(media) = &media {
        names.extend(anime_names(media).iter().map(|name| without_season(name)));
    }
    let names = distinct(names);
    let (found, others) = french_anime(&["Anime-Sama", "French-Manga"], &names, season).await;
    if let Some(hit) = found {
        return Some(card_from_hit(hit, &card.image));
    }
    // Last, the short title alone, unless it is the name of another work:
    // "Naruto" is not "Naruto: Road to Ninja".
    for name in names.iter().filter_map(|name| main_part(name)) {
        let hit = others.iter().find(|hit| same_title(&without_season(&hit.title), &name));
        if let Some(hit) = hit {
            let known = anilist::search(http, &name).await;
            if !known.is_empty() && exact_match(&known, &name).is_none() {
                return Some(card_from_hit(hit.clone(), &card.image));
            }
        }
    }
    None
}

/// The anime on the first source that has it, else all that was found.
async fn french_anime(
    sources: &[&str],
    names: &[String],
    season: u32,
) -> (Option<SearchHit>, Vec<SearchHit>) {
    // The short name finds what a search for the whole title misses.
    let short = names.iter().filter_map(|name| main_part(name));
    let queries = distinct(names.iter().cloned().chain(short).collect());
    let queries = &queries[..queries.len().min(5)];
    let mut others = Vec::new();
    for source in sources {
        let hits = search_all(source, queries).await;
        if let Some(hit) = same_anime(hits.clone(), names, season).await.into_iter().next() {
            return (Some(hit), others);
        }
        others.extend(hits);
    }
    (None, others)
}

/// Anime found by any of the names, each once.
async fn search_all(source: &str, names: &[String]) -> Vec<SearchHit> {
    let searches: Vec<_> = names
        .iter()
        .map(|name| search_source_inner(name.clone(), source.to_string(), false))
        .collect();
    let answers: Vec<_> = futures::stream::iter(searches).buffered(3).collect().await;
    let mut hits: Vec<SearchHit> = Vec::new();
    for hit in answers.into_iter().flat_map(|answer| answer.unwrap_or_default()) {
        if hit.kind == "anime" && !hits.iter().any(|known| known.url == hit.url) {
            hits.push(hit);
        }
    }
    hits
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
            "Jujutsu Kaisen: Final Season, Part 1",
        ] {
            assert!(same_title(title, "Jujutsu Kaisen"), "{title}");
            assert_eq!(without_season(title).to_lowercase(), "jujutsu kaisen", "{title}");
        }
        assert!(!same_title("Reality TV", "Reality"));
        assert!(!same_title("Jujutsu Kaisen 0", "Jujutsu Kaisen"));
        assert_eq!(without_season("Dune: Part 2"), "Dune");
        assert_eq!(without_season("(TV)"), "(TV)");
    }

    #[test]
    fn the_other_names_of_a_page_are_read() {
        let names = listed_names(
            "Frieren",
            "Sousou no Frieren, Frieren: Beyond Journey's End, Moi, quand je me réincarne, Title 2nd Season",
        );
        let has = |title: &str| names.iter().any(|name| same_title(name, title));
        for title in [
            "Frieren",
            "Sousou no Frieren",
            "Frieren - Beyond Journey’s End",
            "Moi, quand je me réincarne",
            "Title",
        ] {
            assert!(has(title), "{title}: {names:?}");
        }
        assert!(!has("Moi"));
        assert_eq!(main_part("Frieren: Beyond Journey's End").as_deref(), Some("Frieren"));
        assert_eq!(main_part("Re:ZERO -Starting Life-").as_deref(), Some("Re:ZERO"));
        assert_eq!(main_part("Spy x Family"), None);
        assert!(same_title("Attack on Titan Final Season Part 2", "Attack on Titan"));
        assert!(!same_title("Fullmetal Alchemist: Brotherhood", "Fullmetal Alchemist"));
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
    /// Films too recent for the English servers: the French page exists.
    #[test]
    #[ignore = "live"]
    fn live_films_without_english() {
        let films = [
            ("The Further Mis-Adventures of Cliff Booth", "tt36408401"),
            ("Spider-Man: Brand New Day", "tt22084616"),
            ("Predator: Badlands", "tt31227572"),
            ("Disclosure Day", "tt15047880"),
            ("Crime 101", "tt32430579"),
            ("Greenland 2: Migration", "tt14850054"),
            ("War Machine", "tt15940132"),
            ("Killing Castro", "tt30057115"),
        ];
        let runtime = tokio::runtime::Runtime::new().unwrap();
        for (title, id) in films {
            let card = MediaCard {
                source: "GoldenMS".into(),
                title: title.into(),
                url: goldenms_media_url("movie", id),
                image: String::new(),
                kind: "movie".into(),
                subtitle: String::new(),
            };
            let found = runtime.block_on(find_in_language(card, "fr".into()));
            println!("FR {title} -> {:?}", found.map(|card| (card.source, card.title, card.url)));
        }
    }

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

    /// Names as the sources really write them, with their second title.
    #[tokio::test(flavor = "multi_thread")]
    #[ignore = "live"]
    async fn live_long_names_cross_languages() {
        let to_french = [
            "Frieren: Beyond Journey's End",
            "Frieren: Beyond Journey's End Season 2",
            "Demon Slayer: Kimetsu no Yaiba",
            "Demon Slayer: Kimetsu no Yaiba Entertainment District Arc",
            "Attack on Titan Final Season Part 2",
            "Bleach: Thousand-Year Blood War",
            "Re:ZERO -Starting Life in Another World- Season 3",
            "That Time I Got Reincarnated as a Slime",
            "KonoSuba: God's Blessing on This Wonderful World!",
            "My Hero Academia",
            "[Oshi No Ko]",
            "Mushoku Tensei: Jobless Reincarnation",
            "Kaguya-sama: Love is War",
            "Fullmetal Alchemist: Brotherhood",
            "Naruto: Shippuden",
            "Dr. STONE: SCIENCE FUTURE",
            "Code Geass: Lelouch of the Rebellion",
            "The Apothecary Diaries",
            "SPY x FAMILY",
            "Dan Da Dan",
        ]
        .map(|title| ("HiAnime", title, "fr"));
        let to_english = [
            "Frieren",
            "Kimetsu no Yaiba",
            "L'Attaque des Titans",
            "Les Carnets de l'apothicaire",
            "Moi, quand je me réincarne en Slime",
            "Fullmetal Alchemist Brotherhood",
            "Naruto Shippuden",
            "Oshi no Ko",
            "Kaguya-sama : Love is War",
            "Bleach",
            "Frieren - Saison 2",
        ]
        .map(|title| ("Anime-Sama", title, "en"));
        let only = std::env::var("ONLY").unwrap_or_default();
        let part = std::env::var("PART").ok().and_then(|part| part.parse::<usize>().ok());
        let cases = to_french.into_iter().chain(to_english).enumerate();
        for (_, (source, title, language)) in
            cases.filter(|(index, case)| part.is_none_or(|part| index % 3 == part) && case.1.contains(&only))
        {
            let card = MediaCard {
                source: source.into(),
                title: title.into(),
                url: format!("test-{title}"),
                image: String::new(),
                kind: "anime".into(),
                subtitle: String::new(),
            };
            let mut card = card;
            if language == "en" {
                let hits = search_source_inner(without_season(title), source.into(), false).await;
                if let Some(hit) = hits.unwrap_or_default().into_iter().next() {
                    card.url = hit.url;
                }
            }
            let started = std::time::Instant::now();
            let found = find_in_language(card, language.into()).await;
            let found = found.map(|card| format!("{} | {} | {}", card.source, card.title, card.url));
            println!("NOM {title} -> {language}: {} ({:.0?})", found.unwrap_or("RIEN".into()), started.elapsed());
        }
    }

    #[tokio::test(flavor = "multi_thread")]
    #[ignore = "live"]
    async fn live_what_sources_answer() {
        for query in std::env::var("NAMES").unwrap_or_default().split('|') {
            for source in ["Anime-Sama", "French-Manga"] {
                let hits = search_source_inner(query.into(), source.into(), false).await.unwrap_or_default();
                let names: Vec<_> = hits.iter().take(6).map(|hit| hit.title.clone()).collect();
                println!("REP {query} @ {source}: {names:?}");
                if let Some(hit) = hits.first() {
                    let page = open_page(hit.source.clone(), hit.url.clone()).await;
                    println!("REP    autre nom: {:?}", page.map(|page| page.info.original_title));
                }
            }
        }
    }

    /// Titles nobody chose: the most popular ones of the moment.
    #[tokio::test(flavor = "multi_thread")]
    #[ignore = "live"]
    async fn live_popular_anime_exist_in_french() {
        let http: Arc<dyn HttpClient> = Arc::new(WreqHttpClient::new().unwrap());
        let hianime = freeflix_sources::hianime::HiAnime::new(http, crate::api::remote::address("HiAnime"));
        let half = std::env::var("PART").ok().and_then(|part| part.parse::<usize>().ok()).unwrap_or(0);
        let popular = hianime.popular(60).await.unwrap();
        println!("POP {} titres", popular.len());
        for show in popular.into_iter().skip(half * 10).take(10) {
            let card = MediaCard {
                source: "HiAnime".into(),
                title: show.title.clone(),
                url: show.url,
                image: String::new(),
                kind: "anime".into(),
                subtitle: String::new(),
            };
            let started = std::time::Instant::now();
            let found = find_in_language(card, "fr".into()).await;
            let found = found.map(|card| format!("{} | {}", card.source, card.title));
            println!("POP {} -> {} ({:.0?})", show.title, found.unwrap_or("RIEN".into()), started.elapsed());
        }
    }

    #[tokio::test(flavor = "multi_thread")]
    #[ignore = "live"]
    async fn live_english_without_anilist() {
        for title in ["Naruto Shippuden", "Frieren", "Frieren - Saison 2", "Shingeki no Kyojin", "Les Carnets de l'apothicaire"] {
            let hits = search_source_inner(without_season(title), "Anime-Sama".into(), false).await.unwrap();
            let mut card = card_from_hit(hits[0].clone(), "");
            card.title = title.into();
            let started = std::time::Instant::now();
            let found = on_hianime(&card, season_number(title).unwrap_or(1)).await;
            println!("HI {title} -> {:?} ({:.0?})", found.map(|card| card.title), started.elapsed());
        }
    }
}
