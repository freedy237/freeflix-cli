//! Home feed, media details and playback resolution for the Flutter app.

use std::sync::Arc;

use anyhow::{anyhow, bail, Result};
use freeflix_core::{MediaMetadata as CoreMetadata, Player, Slot};
use freeflix_http::{HttpClient, WreqHttpClient};
use freeflix_resolver::PlayerResolver;
use freeflix_sources::anilist;
use freeflix_sources::anime_sama::AnimeSama;
use freeflix_sources::coflix::{Coflix, Content as CoflixContent};
use freeflix_sources::french_manga::FrenchManga;
use freeflix_sources::french_stream::{Content as FrenchContent, FrenchStream};
use freeflix_sources::goldenanime::GoldenAnime;
use freeflix_sources::hianime::HiAnime;

use crate::live;
use super::subtitles::cinemeta_meta;

const ANIME_ORIGIN: &str = "https://animes-sama.fr";
const FRENCH_ORIGIN: &str = "https://fs26.lol";
const COFLIX_ORIGIN: &str = "https://coflix.ac";
const HIANIME_ORIGIN: &str = "https://hianime.at";
const FRENCH_MANGA_ORIGIN: &str = "https://w16.french-manga.net";
const HOME_LIMIT: usize = 10;

#[derive(Clone, Debug)]
pub struct MediaCard {
    pub source: String,
    pub title: String,
    pub url: String,
    pub image: String,
    pub kind: String,
    pub subtitle: String,
}

#[derive(Clone, Debug)]
pub struct HomeSection {
    pub title: String,
    pub items: Vec<MediaCard>,
}

#[derive(Clone, Debug)]
pub struct HomeFeed {
    pub sections: Vec<HomeSection>,
}

#[derive(Clone, Debug)]
pub struct Header {
    pub name: String,
    pub value: String,
}

#[derive(Clone, Debug)]
pub struct MediaInfo {
    pub synopsis: String,
    pub genres: Vec<String>,
    pub year: String,
    pub original_title: String,
    pub cast: Vec<String>,
    pub directors: Vec<String>,
    pub runtime: String,
    pub rating: String,
    pub status: String,
    pub trailer_url: String,
    pub quality: String,
    pub languages: Vec<String>,
}

#[derive(Clone, Debug)]
pub struct PlayOption {
    pub name: String,
    pub url: String,
    pub headers: Vec<Header>,
    /// Normalized content language/version: VF, VOSTFR, VO, VFQ, or empty.
    pub language: String,
    /// Serialized Anime-Sama signed slot, if this player needs one.
    pub slot_json: String,
}

#[derive(Clone, Debug)]
pub struct SeasonRef {
    pub title: String,
    pub url: String,
}

#[derive(Clone, Debug)]
pub struct MediaDetail {
    pub source: String,
    pub title: String,
    pub url: String,
    pub image: String,
    pub kind: String,
    pub info: MediaInfo,
    pub players: Vec<PlayOption>,
    pub seasons: Vec<SeasonRef>,
}

#[derive(Clone, Debug)]
pub struct ResumedEpisode {
    pub source: String,
    pub series_title: String,
    pub season_title: String,
    pub episode_title: String,
    pub series_url: String,
    pub season_url: String,
    pub episode_url: String,
    pub image: String,
    pub players: Vec<PlayOption>,
}

#[derive(Clone, Debug)]
pub struct NextEpisode {
    pub episode_title: String,
    pub episode_url: String,
    pub players: Vec<PlayOption>,
}

#[derive(Clone, Debug)]
pub struct EpisodeOption {
    pub title: String,
    pub url: String,
    pub players: Vec<PlayOption>,
}

#[derive(Clone, Debug)]
pub struct LanguageEpisodes {
    pub language: String,
    pub episodes: Vec<EpisodeOption>,
}

#[derive(Clone, Debug)]
pub struct SeasonDetail {
    pub title: String,
    pub url: String,
    pub groups: Vec<LanguageEpisodes>,
}

#[derive(Clone, Debug)]
pub struct StreamResult {
    pub url: String,
    pub headers: Vec<Header>,
}

#[derive(Clone, Debug)]
pub struct StreamVariant {
    pub label: String,
    pub width: u32,
    pub height: u32,
    pub bandwidth: u64,
    pub url: String,
}

fn header_list(headers: Vec<(String, String)>) -> Vec<Header> {
    headers
        .into_iter()
        .map(|(name, value)| Header { name, value })
        .collect()
}

fn core_headers(headers: &[Header]) -> Vec<(String, String)> {
    headers
        .iter()
        .map(|header| (header.name.clone(), header.value.clone()))
        .collect()
}

fn normalize_language(language: &str) -> String {
    let language = language.trim().to_ascii_lowercase();
    if language.is_empty() || language == "default" {
        return String::new();
    }
    match language.as_str() {
        "vostfr" => "VOSTFR".to_string(),
        "vf" | "vff" => "VF".to_string(),
        "vo" => "VO".to_string(),
        "vfq" => "VFQ".to_string(),
        _ => language.to_ascii_uppercase(),
    }
}

fn infer_player_language(name: &str, url: &str) -> String {
    let low = name.to_ascii_lowercase();
    if low.contains("vostfr") {
        "VOSTFR".to_string()
    } else if low.contains("vfq") {
        "VFQ".to_string()
    } else if low.contains("vff") || low.ends_with(" vf") || low == "vf" {
        "VF".to_string()
    } else if low.ends_with(" vo") || low == "vo" {
        "VO".to_string()
    } else if low.contains("vf") {
        "VF".to_string()
    } else if low.contains("vo") && (low.contains("vostfr") || low.contains("vf")) {
        "VOSTFR".to_string()
    } else {
        // Some hosts carry the language in the URL path, not the label.
        let low_url = url.to_ascii_lowercase();
        if low_url.contains("vostfr") {
            "VOSTFR".to_string()
        } else if low_url.contains("/vf/") || low_url.contains("vfq") {
            "VF".to_string()
        } else {
            String::new()
        }
    }
}

fn play_option_with_language(player: Player, language: Option<&str>) -> PlayOption {
    let inferred = infer_player_language(&player.name, &player.url);
    let source_language = normalize_language(&player.language);
    let language = if !source_language.is_empty() {
        source_language
    } else {
        language
            .map(normalize_language)
            .filter(|value| !value.is_empty())
            .unwrap_or(inferred)
    };
    let slot_json = player
        .slot
        .as_ref()
        .and_then(|slot| serde_json::to_string(slot).ok())
        .unwrap_or_default();
    PlayOption {
        name: player.name,
        url: player.url,
        headers: player
            .headers
            .into_iter()
            .map(|(name, value)| Header { name, value })
            .collect(),
        language,
        slot_json,
    }
}

fn play_option(player: Player) -> PlayOption {
    play_option_with_language(player, None)
}

fn anilist_url(url: &str) -> Option<(i64, Option<u32>)> {
    let mut parts = url.strip_prefix("anilist:")?.split(':');
    let id = parts.next()?.parse::<i64>().ok()?;
    let episode = parts.next().and_then(|value| value.parse::<u32>().ok());
    Some((id, episode))
}

fn client() -> Result<Arc<dyn HttpClient>> {
    Ok(Arc::new(WreqHttpClient::new()?))
}

fn media_info(metadata: &CoreMetadata) -> MediaInfo {
    MediaInfo {
        synopsis: metadata.synopsis.clone(),
        genres: metadata.genres.clone(),
        year: metadata.year.clone(),
        original_title: metadata.original_title.clone(),
        cast: metadata.cast.clone(),
        directors: metadata.directors.clone(),
        runtime: metadata.runtime.clone(),
        rating: metadata.rating.clone(),
        status: metadata.status.clone(),
        trailer_url: metadata.trailer_url.clone(),
        quality: metadata.quality.clone(),
        languages: metadata.languages.clone(),
    }
}

fn media_card(
    source: &str,
    result: freeflix_core::SearchResult,
    kind: &str,
    subtitle: &str,
) -> MediaCard {
    MediaCard {
        source: source.to_string(),
        title: result.title,
        url: result.url,
        image: result.image,
        kind: kind.to_string(),
        subtitle: subtitle.to_string(),
    }
}

/// Home rails: films and series from the Coflix catalogue, live matches from
/// YacineTV. A source that fails simply leaves its rail empty.
pub async fn home_feed() -> HomeFeed {
    tokio::task::spawn_blocking(|| {
        let Ok(runtime) = tokio::runtime::Builder::new_current_thread().enable_all().build() else {
            return HomeFeed { sections: Vec::new() };
        };
        runtime.block_on(home_feed_inner())
    })
    .await
    .unwrap_or_else(|_| HomeFeed { sections: Vec::new() })
}

async fn home_feed_inner() -> HomeFeed {
    let Ok(http) = client() else {
        return HomeFeed { sections: Vec::new() };
    };
    let coflix = Coflix::new(http.clone(), COFLIX_ORIGIN);
    let anime = AnimeSama::new(http.clone(), ANIME_ORIGIN);
    let hianime = HiAnime::new(http.clone(), HIANIME_ORIGIN);
    let (movies, series, anime_planning, hianime_popular, live_events) = tokio::join!(
        coflix.catalog("movies", HOME_LIMIT),
        coflix.catalog("series", HOME_LIMIT),
        anime.planning(),
        hianime.popular(HOME_LIMIT),
        live::events(&http),
    );

    let mut sections = Vec::new();
    let films: Vec<MediaCard> = movies
        .unwrap_or_default()
        .into_iter()
        .map(|result| media_card("Coflix", result, "movie", "Coflix · Film"))
        .collect();
    let series_cards: Vec<MediaCard> = series
        .unwrap_or_default()
        .into_iter()
        .map(|result| media_card("Coflix", result, "series", "Coflix · Série"))
        .collect();

    // "Nouveautés" is the cross-category latest rail. Both Coflix lists are
    // requested newest-first, so a round-robin keeps the freshest title on top.
    let mut latest: Vec<MediaCard> = Vec::new();
    let mut movie_iter = films.iter();
    let mut series_iter = series_cards.iter();
    loop {
        let mut added = false;
        if let Some(card) = movie_iter.next() {
            latest.push(card.clone());
            added = true;
        }
        if let Some(card) = series_iter.next() {
            latest.push(card.clone());
            added = true;
        }
        if !added || latest.len() >= HOME_LIMIT {
            break;
        }
    }
    latest.truncate(HOME_LIMIT);
    if !latest.is_empty() {
        sections.push(HomeSection {
            title: "Nouveautés".to_string(),
            items: latest,
        });
    }

    if !films.is_empty() {
        sections.push(HomeSection {
            title: "Films".to_string(),
            items: films,
        });
    }

    if !series_cards.is_empty() {
        sections.push(HomeSection {
            title: "Séries".to_string(),
            items: series_cards,
        });
    }

    if let Ok(entries) = anime_planning {
        let cards: Vec<MediaCard> = entries
            .into_iter()
            .take(HOME_LIMIT)
            .map(|entry| {
                let languages = if entry.languages.is_empty() {
                    "Anime".to_string()
                } else {
                    format!("Anime · {}", entry.languages.join(" / "))
                };
                MediaCard {
                    source: "Anime-Sama".to_string(),
                    title: entry.title,
                    url: entry.url,
                    image: entry.image,
                    kind: "anime".to_string(),
                    subtitle: languages,
                }
            })
            .collect();
        if !cards.is_empty() {
            sections.push(HomeSection {
                title: "Animes".to_string(),
                items: cards,
            });
        }
    }

    if let Ok(results) = hianime_popular {
        let cards: Vec<MediaCard> = results
            .into_iter()
            .take(HOME_LIMIT)
            .map(|result| media_card("HiAnime", result, "anime", "HiAnime · Populaire"))
            .collect();
        if !cards.is_empty() {
            sections.push(HomeSection {
                title: "Animes VO".to_string(),
                items: cards,
            });
        }
    }

    if let Ok(mut events) = live_events {
        events.retain(|event| event.is_live() || event.is_upcoming());
        events.sort_by_key(|event| (!event.is_live(), event.start));
        let cards: Vec<MediaCard> = events
            .into_iter()
            .take(HOME_LIMIT)
            .map(|event| {
                let status = if event.is_live() { "EN DIRECT" } else { "À VENIR" };
                let right = if event.channel.is_empty() {
                    event.championship.clone()
                } else {
                    format!("{} · {}", event.championship, event.channel)
                };
                MediaCard {
                    source: "Live TV".to_string(),
                    title: format!("{} vs {}", event.home, event.away),
                    url: event.id,
                    image: event.home_logo.clone(),
                    kind: "live".to_string(),
                    subtitle: format!("{status} · {right}"),
                }
            })
            .collect();
        if !cards.is_empty() {
            sections.push(HomeSection {
                title: "Live TV".to_string(),
                items: cards,
            });
        }
    }

    HomeFeed { sections }
}

async fn enrich_media_info(http: &Arc<dyn HttpClient>, title: &str, kind: &str, info: &mut MediaInfo) {
    if kind == "live" || title.trim().is_empty() {
        return;
    }
    if !info.year.is_empty()
        && !info.cast.is_empty()
        && !info.directors.is_empty()
        && !info.runtime.is_empty()
        && !info.rating.is_empty()
    {
        return;
    }
    let Some(meta) = cinemeta_meta(http, title, kind == "movie").await else {
        return;
    };
    let string_field = |name: &str| {
        meta.get(name).and_then(|value| match value {
            serde_json::Value::String(text) => Some(text.clone()),
            serde_json::Value::Number(number) => Some(number.to_string()),
            _ => None,
        })
    };
    let list_field = |name: &str| -> Vec<String> {
        match meta.get(name) {
            Some(serde_json::Value::Array(items)) => items
                .iter()
                .filter_map(|item| item.as_str().map(str::to_string))
                .collect(),
            Some(serde_json::Value::String(text)) if !text.trim().is_empty() => vec![text.clone()],
            _ => Vec::new(),
        }
    };
    if info.synopsis.is_empty() {
        info.synopsis = string_field("description").unwrap_or_default();
    }
    if info.genres.is_empty() {
        info.genres = list_field("genres");
    }
    if info.year.is_empty() {
        if let Some(release) = string_field("releaseInfo") {
            let year: String = release
                .chars()
                .skip_while(|character| !character.is_ascii_digit())
                .take(4)
                .collect();
            if year.len() == 4 {
                info.year = year;
            }
        }
    }
    if info.cast.is_empty() {
        info.cast = list_field("cast");
    }
    if info.directors.is_empty() {
        info.directors = list_field("director");
    }
    if info.runtime.is_empty() {
        info.runtime = string_field("runtime").unwrap_or_default();
    }
    if info.rating.is_empty() {
        info.rating = string_field("imdbRating").unwrap_or_default();
    }
    if info.status.is_empty() {
        info.status = string_field("status").unwrap_or_default();
    }
}

/// Load one movie/series/live event. Movie players are inline; series seasons
/// are loaded lazily with `open_season`.
pub async fn open_media(source: String, url: String) -> Result<MediaDetail> {
    tokio::task::spawn_blocking(move || -> Result<MediaDetail> {
        let runtime = tokio::runtime::Builder::new_current_thread().enable_all().build()?;
        runtime.block_on(open_media_inner(source, url))
    })
    .await?
}

async fn open_media_inner(source: String, url: String) -> Result<MediaDetail> {
    let http = client()?;
    match source.as_str() {
        "Anime-Sama" => {
            let anime = AnimeSama::new(http.clone(), ANIME_ORIGIN);
            let series = anime.series(&url).await?;
            let info = media_info(&series.metadata);
            let mut detail = MediaDetail {
                source,
                title: series.title,
                url,
                image: series.image,
                kind: "anime".to_string(),
                info,
                players: Vec::new(),
                seasons: series
                    .seasons
                    .into_iter()
                    .map(|season| SeasonRef {
                        title: season.title,
                        url: season.url,
                    })
                    .collect(),
            };
            enrich_media_info(&http, &detail.title, &detail.kind, &mut detail.info).await;
            Ok(detail)
        }
        "French-Stream" => {
            let french = FrenchStream::new(http.clone(), FRENCH_ORIGIN);
            match french.content(&url).await? {
                FrenchContent::Movie(movie) => {
                    let info = media_info(&movie.metadata);
                    let mut detail = MediaDetail {
                        source,
                        title: movie.title,
                        url,
                        image: movie.image,
                        kind: "movie".to_string(),
                        info,
                        players: movie.players.into_iter().map(play_option).collect(),
                        seasons: Vec::new(),
                    };
                    enrich_media_info(&http, &detail.title, &detail.kind, &mut detail.info).await;
                    Ok(detail)
                }
                FrenchContent::Season(season) => {
                    let info = media_info(&season.metadata);
                    let mut detail = MediaDetail {
                        source,
                        title: season.title.clone(),
                        url: url.clone(),
                        image: String::new(),
                        kind: "series".to_string(),
                        info,
                        players: Vec::new(),
                        seasons: vec![SeasonRef {
                            title: season.title,
                            url,
                        }],
                    };
                    enrich_media_info(&http, &detail.title, &detail.kind, &mut detail.info).await;
                    Ok(detail)
                }
            }
        }
        "Coflix" => {
            let coflix = Coflix::new(http.clone(), COFLIX_ORIGIN);
            match coflix.content(&url).await? {
                CoflixContent::Movie(movie) => {
                    let info = media_info(&movie.metadata);
                    let mut detail = MediaDetail {
                        source,
                        title: movie.title,
                        url,
                        image: movie.image,
                        kind: "movie".to_string(),
                        info,
                        players: movie.players.into_iter().map(play_option).collect(),
                        seasons: Vec::new(),
                    };
                    enrich_media_info(&http, &detail.title, &detail.kind, &mut detail.info).await;
                    Ok(detail)
                }
                CoflixContent::Series(series) => {
                    let info = media_info(&series.metadata);
                    let mut detail = MediaDetail {
                        source,
                        title: series.title,
                        url,
                        image: series.image,
                        kind: "series".to_string(),
                        info,
                        players: Vec::new(),
                        seasons: series
                            .seasons
                            .into_iter()
                            .map(|season| SeasonRef {
                                title: season.title,
                                url: season.url,
                            })
                            .collect(),
                    };
                    enrich_media_info(&http, &detail.title, &detail.kind, &mut detail.info).await;
                    Ok(detail)
                }
            }
        }
        "HiAnime" => {
            let hianime = HiAnime::new(http.clone(), HIANIME_ORIGIN);
            let show = hianime.show(&url).await?;
            let info = media_info(&show.metadata);
            let mut detail = MediaDetail {
                source,
                title: show.title,
                url: url.clone(),
                image: show.image,
                kind: "anime".to_string(),
                info,
                players: Vec::new(),
                seasons: if show.episodes.is_empty() {
                    Vec::new()
                } else {
                    vec![SeasonRef {
                        title: "Saison 1".to_string(),
                        url,
                    }]
                },
            };
            enrich_media_info(&http, &detail.title, &detail.kind, &mut detail.info).await;
            Ok(detail)
        }
        "French-Manga" => {
            let source_client = FrenchManga::new(http.clone(), FRENCH_MANGA_ORIGIN);
            let show = source_client.show(&url).await?;
            let info = media_info(&show.metadata);
            let episodes = show.languages.values().map(Vec::len).sum::<usize>();
            let mut detail = MediaDetail {
                source,
                title: show.title,
                url: url.clone(),
                image: show.image,
                kind: "anime".to_string(),
                info,
                players: Vec::new(),
                seasons: if episodes == 0 {
                    Vec::new()
                } else {
                    vec![SeasonRef {
                        title: "Saison 1".to_string(),
                        url,
                    }]
                },
            };
            enrich_media_info(&http, &detail.title, &detail.kind, &mut detail.info).await;
            Ok(detail)
        }
        "GoldenAnime" => {
            let Some((id, _)) = anilist_url(&url) else {
                bail!("identifiant AniList invalide");
            };
            let Some(media) = anilist::media(&http, id).await else {
                bail!("média AniList introuvable");
            };
            let info = MediaInfo {
                synopsis: media.synopsis,
                genres: media.genres,
                year: media.year,
                original_title: media.title_native,
                cast: Vec::new(),
                directors: media.studios,
                runtime: String::new(),
                rating: media.rating,
                status: media.status,
                trailer_url: String::new(),
                quality: String::new(),
                languages: vec!["VO".to_string(), "SUB".to_string(), "DUB".to_string()],
            };
            let mut detail = MediaDetail {
                source,
                title: media.title,
                url: url.clone(),
                image: media.image,
                kind: "anime".to_string(),
                info,
                players: Vec::new(),
                seasons: vec![SeasonRef {
                    title: "Saison 1".to_string(),
                    url,
                }],
            };
            enrich_media_info(&http, &detail.title, &detail.kind, &mut detail.info).await;
            Ok(detail)
        }
        "Live TV" | "live" => {
            let streams = live::streams(&http, &url).await?;
            let players = streams
                .into_iter()
                .map(|stream| PlayOption {
                    name: stream.name,
                    url: stream.url,
                    headers: header_list(stream.headers),
                    language: String::new(),
                    slot_json: String::new(),
                })
                .collect();
            Ok(MediaDetail {
                source,
                title: String::new(),
                url,
                image: String::new(),
                kind: "live".to_string(),
                info: media_info(&CoreMetadata::default()),
                players,
                seasons: Vec::new(),
            })
        }
        _ => bail!("source inconnue: {source}"),
    }
}

/// Re-open the exact history entry: load the matching season/episode, fetch
/// its players and return everything the player needs. The history key uses
/// the same series/season/episode titles, so resume positions stay shared.
pub async fn resume_episode(
    source: String,
    series_title: String,
    season_title: String,
    episode_title: String,
    series_url: String,
    season_url: String,
    episode_url: String,
    image: String,
) -> Result<ResumedEpisode> {
    tokio::task::spawn_blocking(move || -> Result<ResumedEpisode> {
        let runtime = tokio::runtime::Builder::new_current_thread().enable_all().build()?;
        runtime.block_on(resume_episode_inner(
            source,
            series_title,
            season_title,
            episode_title,
            series_url,
            season_url,
            episode_url,
            image,
        ))
    })
    .await?
}

async fn resume_episode_inner(
    source: String,
    series_title: String,
    season_title: String,
    episode_title: String,
    series_url: String,
    season_url: String,
    episode_url: String,
    image: String,
) -> Result<ResumedEpisode> {
    let movie = season_title.eq_ignore_ascii_case("movie")
        || (source == "Coflix" && series_url.contains("/film/"));
    if movie {
        let detail = open_media_inner(source.clone(), series_url.clone()).await?;
        if detail.players.is_empty() {
            bail!("ce film n'a plus de lecteur disponible");
        }
        return Ok(ResumedEpisode {
            source,
            series_title,
            season_title,
            episode_title,
            series_url,
            season_url,
            episode_url,
            image: if image.is_empty() { detail.image } else { image },
            players: detail.players,
        });
    }

    let season_url_to_use = if source == "Coflix" && !season_url.contains("#panel=") {
        let detail = open_media_inner(source.clone(), series_url.clone()).await?;
        detail
            .seasons
            .iter()
            .find(|season| season.title == season_title)
            .or_else(|| detail.seasons.first())
            .map(|season| season.url.clone())
            .unwrap_or(season_url.clone())
    } else {
        season_url.clone()
    };

    let season = open_season_inner(source.clone(), season_url_to_use.clone()).await?;
    let mut found: Option<EpisodeOption> = None;
    for group in &season.groups {
        if let Some(episode) = group.episodes.iter().find(|episode| episode.title == episode_title) {
            found = Some(episode.clone());
            break;
        }
    }
    let Some(episode) = found else {
        bail!("épisode introuvable dans cette saison");
    };
    let players = if episode.players.is_empty() {
        episode_players_inner(source.clone(), episode.url.clone()).await?
    } else {
        episode.players
    };
    if players.is_empty() {
        bail!("aucun lecteur pour cet épisode");
    }
    Ok(ResumedEpisode {
        source,
        series_title,
        season_title,
        episode_title,
        series_url,
        season_url: season_url_to_use,
        episode_url,
        image,
        players,
    })
}

/// Load one season and its episodes. Coflix episodes have no players yet and
/// need `episode_players`; Anime-Sama and French-Stream already carry them.
pub async fn open_season(source: String, url: String) -> Result<SeasonDetail> {
    tokio::task::spawn_blocking(move || -> Result<SeasonDetail> {
        let runtime = tokio::runtime::Builder::new_current_thread().enable_all().build()?;
        runtime.block_on(open_season_inner(source, url))
    })
    .await?
}

async fn open_season_inner(source: String, url: String) -> Result<SeasonDetail> {
    let http = client()?;
    match source.as_str() {
        "Anime-Sama" => {
            let anime = AnimeSama::new(http, ANIME_ORIGIN);
            let season = anime.season(&url).await?;
            let mut languages = season.languages;
            if languages.is_empty() {
                languages = season.episodes.keys().cloned().collect();
            }
            let groups = languages
                .into_iter()
                .filter_map(|language| {
                    let episodes = season.episodes.get(&language)?.clone();
                    Some(LanguageEpisodes {
                        language: language.clone(),
                        episodes: episodes
                            .into_iter()
                            .map(|episode| EpisodeOption {
                                title: episode.title,
                                url: String::new(),
                                players: episode
                                    .players
                                    .into_iter()
                                    .map(|player| play_option_with_language(player, Some(&language)))
                                    .collect(),
                            })
                            .collect(),
                    })
                })
                .collect();
            Ok(SeasonDetail {
                title: season.title,
                url,
                groups,
            })
        }
        "French-Stream" => {
            let french = FrenchStream::new(http, FRENCH_ORIGIN);
            let FrenchContent::Season(season) = french.content(&url).await? else {
                bail!("cet épisode n'est pas une saison");
            };
            let mut languages = season.languages;
            if languages.is_empty() {
                languages = season.episodes.keys().cloned().collect();
            }
            let groups = languages
                .into_iter()
                .filter_map(|language| {
                    let episodes = season.episodes.get(&language)?.clone();
                    Some(LanguageEpisodes {
                        language: language.clone(),
                        episodes: episodes
                            .into_iter()
                            .map(|episode| EpisodeOption {
                                title: episode.title,
                                url: String::new(),
                                players: episode
                                    .players
                                    .into_iter()
                                    .map(|player| play_option_with_language(player, Some(&language)))
                                    .collect(),
                            })
                            .collect(),
                    })
                })
                .collect();
            Ok(SeasonDetail {
                title: season.title,
                url,
                groups,
            })
        }
        "HiAnime" => {
            let hianime = HiAnime::new(http, HIANIME_ORIGIN);
            let show = hianime.show(&url).await?;
            let episodes = show
                .episodes
                .into_iter()
                .map(|episode| EpisodeOption {
                    title: episode.title,
                    url: episode.url,
                    players: Vec::new(),
                })
                .collect();
            Ok(SeasonDetail {
                title: "Saison 1".to_string(),
                url,
                groups: vec![LanguageEpisodes {
                    language: "SUB / DUB".to_string(),
                    episodes,
                }],
            })
        }
        "French-Manga" => {
            let source_client = FrenchManga::new(http.clone(), FRENCH_MANGA_ORIGIN);
            let show = source_client.show(&url).await?;
            let groups = show
                .languages
                .into_iter()
                .map(|(language, episodes)| LanguageEpisodes {
                    language,
                    episodes: episodes
                        .into_iter()
                        .map(|episode| EpisodeOption {
                            title: episode.title,
                            url: String::new(),
                            players: episode.players.into_iter().map(play_option).collect(),
                        })
                        .collect(),
                })
                .collect();
            Ok(SeasonDetail {
                title: "Saison 1".to_string(),
                url,
                groups,
            })
        }
        "GoldenAnime" => {
            let Some((id, _)) = anilist_url(&url) else {
                bail!("identifiant AniList invalide");
            };
            let media = anilist::media(&http, id)
                .await
                .ok_or_else(|| anyhow!("média AniList introuvable"))?;
            let count = media.episodes.max(1);
            let episodes = (1..=count)
                .map(|episode| EpisodeOption {
                    title: format!("Episode {episode}"),
                    url: format!("anilist:{id}:{episode}"),
                    players: Vec::new(),
                })
                .collect();
            Ok(SeasonDetail {
                title: "Saison 1".to_string(),
                url,
                groups: vec![LanguageEpisodes {
                    language: "VO / SUB / DUB".to_string(),
                    episodes,
                }],
            })
        }
        "Coflix" => {
            let coflix = Coflix::new(http, COFLIX_ORIGIN);
            let season = coflix.season(&url).await?;
            let episodes = season
                .episodes
                .into_iter()
                .map(|episode| EpisodeOption {
                    title: episode.title,
                    url: episode.url,
                    players: Vec::new(),
                })
                .collect();
            Ok(SeasonDetail {
                title: season.title,
                url,
                groups: vec![LanguageEpisodes {
                    language: "default".to_string(),
                    episodes,
                }],
            })
        }
        _ => bail!("saison non disponible pour {source}"),
    }
}

/// Fetch the players of a Coflix episode. Other sources already embed players
/// in their season payload.
pub async fn episode_players(source: String, url: String) -> Result<Vec<PlayOption>> {
    tokio::task::spawn_blocking(move || -> Result<Vec<PlayOption>> {
        let runtime = tokio::runtime::Builder::new_current_thread().enable_all().build()?;
        runtime.block_on(episode_players_inner(source, url))
    })
    .await?
}

async fn episode_players_inner(source: String, url: String) -> Result<Vec<PlayOption>> {
    let http = client()?;
    match source.as_str() {
        "HiAnime" => {
            let hianime = HiAnime::new(http, HIANIME_ORIGIN);
            let players = hianime.episode_players(&url).await?;
            Ok(players.into_iter().map(play_option).collect())
        }
        "GoldenAnime" => {
            let Some((id, episode)) = anilist_url(&url) else {
                bail!("identifiant AniList invalide");
            };
            let media = anilist::media(&http, id)
                .await
                .ok_or_else(|| anyhow!("média AniList introuvable"))?;
            let golden = GoldenAnime::new(http);
            let players = golden
                .extract_vo(Some(&media.title), Some(id), episode.unwrap_or(1))
                .await;
            if players.is_empty() {
                bail!("aucun lecteur GoldenAnime pour cet épisode");
            }
            Ok(players.into_iter().map(play_option).collect())
        }
        "Coflix" => {
            let coflix = Coflix::new(http, COFLIX_ORIGIN);
            let episode = coflix.episode(&url).await?;
            Ok(episode.players.into_iter().map(play_option).collect())
        }
        _ => Ok(Vec::new()),
    }
}

/// Find the episode following `episode_title` in the same season and load its
/// players. Returns None at the end of the season (or if the title is not
/// found); movies simply have no next episode.
pub async fn next_episode(
    source: String,
    series_title: String,
    season_title: String,
    source_season_url: String,
    episode_title: String,
    series_url: String,
    episode_url: String,
    image: String,
) -> Result<Option<NextEpisode>> {
    tokio::task::spawn_blocking(move || -> Result<Option<NextEpisode>> {
        let runtime = tokio::runtime::Builder::new_current_thread().enable_all().build()?;
        runtime.block_on(next_episode_inner(
            source,
            series_title,
            season_title,
            source_season_url,
            episode_title,
            series_url,
            episode_url,
            image,
        ))
    })
    .await?
}

async fn next_episode_inner(
    source: String,
    series_title: String,
    season_title: String,
    season_url: String,
    episode_title: String,
    series_url: String,
    episode_url: String,
    image: String,
) -> Result<Option<NextEpisode>> {
    if episode_title.trim().is_empty() || season_url.trim().is_empty() {
        return Ok(None);
    }
    let season = open_season_inner(source.clone(), season_url.clone()).await?;
    let mut episodes = Vec::new();
    for group in season.groups {
        episodes.extend(group.episodes);
    }
    let Some(index) = episodes.iter().position(|episode| episode.title == episode_title) else {
        return Ok(None);
    };
    let Some(next) = episodes.get(index + 1).cloned() else {
        return Ok(None);
    };
    let players = if next.players.is_empty() && !next.url.is_empty() {
        episode_players_inner(source.clone(), next.url.clone()).await?
    } else {
        next.players
    };
    if players.is_empty() {
        return Ok(None);
    }
    let _ = (series_title, series_url, episode_url, image);
    Ok(Some(NextEpisode {
        episode_title: next.title,
        episode_url: next.url,
        players,
    }))
}

/// Turn a selected player into a direct playable URL.
pub async fn resolve_play(source: String, option: PlayOption) -> Result<StreamResult> {
    tokio::task::spawn_blocking(move || -> Result<StreamResult> {
        let runtime = tokio::runtime::Builder::new_current_thread().enable_all().build()?;
        runtime.block_on(resolve_play_inner(source, option))
    })
    .await?
}

async fn resolve_play_inner(source: String, option: PlayOption) -> Result<StreamResult> {
    if source == "Live TV" || source == "live" {
        return Ok(StreamResult {
            url: option.url,
            headers: option.headers,
        });
    }
    let http = client()?;
    if source == "Anime-Sama" && !option.slot_json.trim().is_empty() {
        let slot: Slot = serde_json::from_str(&option.slot_json)
            .map_err(|error| anyhow!("slot Anime-Sama invalide: {error}"))?;
        let anime = AnimeSama::new(http.clone(), ANIME_ORIGIN);
        let resolved = anime
            .resolve_player(&Player {
                name: option.name,
                url: option.url,
                language: option.language.clone(),
                headers: Vec::new(),
                slot: Some(slot),
            })
            .await?;
        // Signed Anime-Sama rows can end on an embed/fallback page. Run the
        // result through the shared resolver; native HLS/MP4 URLs pass through.
        let resolver = PlayerResolver::new(http);
        if let Ok(stream) = resolver
            .resolve(&resolved.url, &resolved.headers)
            .await
        {
            return Ok(StreamResult {
                url: stream.url,
                headers: header_list(stream.headers),
            });
        }
        return Ok(StreamResult {
            url: resolved.url,
            headers: header_list(resolved.headers),
        });
    }
    let origin = match source.as_str() {
        "Anime-Sama" => ANIME_ORIGIN,
        "French-Stream" => FRENCH_ORIGIN,
        "Coflix" => COFLIX_ORIGIN,
        "HiAnime" => HIANIME_ORIGIN,
        "French-Manga" => FRENCH_MANGA_ORIGIN,
        _ => "",
    };
    let mut headers = option.headers;
    if !origin.is_empty() && !headers.iter().any(|h| h.name.eq_ignore_ascii_case("Referer")) {
        headers.push(Header {
            name: "Referer".to_string(),
            value: format!("{origin}/"),
        });
    }
    let resolver = PlayerResolver::new(http);
    let resolved = resolver.resolve(&option.url, &core_headers(&headers)).await?;
    Ok(StreamResult {
        url: resolved.url,
        headers: header_list(resolved.headers),
    })
}

/// Expose the HLS master playlist variants. Non-HLS streams and media
/// playlists return an empty list; the player then keeps the adaptive stream.
pub async fn stream_variants(url: String, headers: Vec<Header>) -> Result<Vec<StreamVariant>> {
    // Only HLS masters can contain quality variants. Avoid fetching a direct
    // MP4 into memory just to discover that it has no playlist.
    if !url.to_ascii_lowercase().contains("m3u8") {
        return Ok(Vec::new());
    }
    let http = client()?;
    let header_pairs = core_headers(&headers);
    let pairs: Vec<(&str, &str)> = header_pairs
        .iter()
        .map(|(name, value)| (name.as_str(), value.as_str()))
        .collect();
    let response = http
        .get_with_headers(&url, &pairs)
        .await
        .map_err(|error| anyhow!("lecture du manifeste HLS: {error}"))?;
    if response.status != 200 {
        bail!("manifeste HLS: HTTP {}", response.status);
    }
    parse_hls_variants(&url, &response.body)
}

fn parse_hls_variants(master_url: &str, body: &str) -> Result<Vec<StreamVariant>> {
    if !body.contains("#EXT-X-STREAM-INF") {
        return Ok(Vec::new());
    }
    let base = url::Url::parse(master_url).map_err(|error| anyhow!("URL du manifeste: {error}"))?;
    let mut variants = Vec::new();
    let mut pending: Option<(u64, u32, u32, Option<String>)> = None;
    for raw_line in body.lines() {
        let line = raw_line.trim();
        if let Some(attributes) = line.strip_prefix("#EXT-X-STREAM-INF:") {
            let mut bandwidth = 0u64;
            let mut width = 0u32;
            let mut height = 0u32;
            let mut name: Option<String> = None;
            // Attributes are comma-separated, but quoted values (CODECS,
            // AUDIO...) may contain commas; this small scanner respects quotes.
            let mut parts = Vec::new();
            let mut current = String::new();
            let mut quoted = false;
            for character in attributes.chars() {
                match character {
                    '"' => {
                        quoted = !quoted;
                        current.push(character);
                    }
                    ',' if !quoted => {
                        parts.push(std::mem::take(&mut current));
                    }
                    _ => current.push(character),
                }
            }
            parts.push(current);
            for part in parts {
                let Some((key, value)) = part.split_once('=') else {
                    continue;
                };
                let value = value.trim().trim_matches('"');
                match key.trim() {
                    "BANDWIDTH" => bandwidth = value.parse().unwrap_or(0),
                    "RESOLUTION" => {
                        if let Some((w, h)) = value.split_once('x') {
                            width = w.parse().unwrap_or(0);
                            height = h.parse().unwrap_or(0);
                        }
                    }
                    "NAME" if !value.is_empty() => name = Some(value.to_string()),
                    _ => {}
                }
            }
            pending = Some((bandwidth, width, height, name));
        } else if pending.is_some() && !line.is_empty() && !line.starts_with('#') {
            let Some((bandwidth, width, height, name)) = pending.take() else {
                continue;
            };
            let resolved = base
                .join(line)
                .map(|url| url.to_string())
                .unwrap_or_else(|_| line.to_string());
            let label = if height > 0 {
                if bandwidth > 0 {
                    format!("{height}p · {:.1} Mbps", bandwidth as f64 / 1_000_000.0)
                } else {
                    format!("{height}p")
                }
            } else if let Some(name) = name {
                name
            } else if bandwidth > 0 {
                format!("{:.1} Mbps", bandwidth as f64 / 1_000_000.0)
            } else {
                "Auto".to_string()
            };
            variants.push(StreamVariant {
                label,
                width,
                height,
                bandwidth,
                url: resolved,
            });
        }
    }
    variants.sort_by(|left, right| {
        right
            .height
            .cmp(&left.height)
            .then_with(|| right.bandwidth.cmp(&left.bandwidth))
    });
    variants.dedup_by(|left, right| left.url == right.url);
    Ok(variants)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test(flavor = "multi_thread")]
    #[ignore]
    async fn hls_variants_smoke() {
        let variants = stream_variants(
            "https://test-streams.mux.dev/x36xhzz/x36xhzz.m3u8".to_string(),
            Vec::new(),
        )
        .await
        .expect("variants");
        eprintln!("variants: {}", variants.len());
        for variant in variants.iter().take(8) {
            eprintln!("  {} | {}x{} | {} | {}", variant.label, variant.width, variant.height, variant.bandwidth, variant.url);
        }
        assert!(!variants.is_empty());
        assert!(variants.iter().all(|variant| variant.url.starts_with("http")));
    }

    #[tokio::test(flavor = "multi_thread")]
    #[ignore]
    async fn series_and_live_smoke() {
        let feed = home_feed().await;
        let series = feed
            .sections
            .iter()
            .flat_map(|section| section.items.iter())
            .find(|card| card.kind == "series")
            .expect("a series");
        let detail = open_media(series.source.clone(), series.url.clone())
            .await
            .expect("series detail");
        eprintln!("series {} seasons={}", detail.title, detail.seasons.len());
        let season_ref = detail.seasons.first().expect("season").clone();
        let season = open_season(series.source.clone(), season_ref.url.clone())
            .await
            .expect("season detail");
        let episode = season
            .groups
            .iter()
            .flat_map(|group| group.episodes.iter())
            .next()
            .expect("episode")
            .clone();
        eprintln!("season {} episodes group={} first={}", season.title, season.groups.len(), episode.title);
        let players = if episode.players.is_empty() {
            episode_players(series.source.clone(), episode.url.clone())
                .await
                .expect("episode players")
        } else {
            episode.players.clone()
        };
        eprintln!("episode players={}", players.len());
        assert!(!players.is_empty());

        let live = feed
            .sections
            .iter()
            .flat_map(|section| section.items.iter())
            .find(|card| card.kind == "live")
            .expect("a live card");
        let live_detail = open_media(live.source.clone(), live.url.clone())
            .await
            .expect("live detail");
        eprintln!("live {} streams={}", live.title, live_detail.players.len());
        assert!(!live_detail.players.is_empty());
        let live_stream = resolve_play(live.source.clone(), live_detail.players[0].clone())
            .await
            .expect("live resolve");
        assert!(live_stream.url.starts_with("http"));
        eprintln!("live headers={}", live_stream.headers.len());
    }

    #[tokio::test(flavor = "multi_thread")]
    #[ignore]
    async fn media_smoke() {
        let feed = home_feed().await;
        for section in &feed.sections {
            eprintln!("section {}: {}", section.title, section.items.len());
            for card in section.items.iter().take(2) {
                eprintln!("  [{}] {} | {}", card.kind, card.title, card.url);
            }
        }
        let film = feed
            .sections
            .iter()
            .flat_map(|section| section.items.iter())
            .find(|card| card.kind == "movie")
            .expect("a movie");
        let detail = open_media(film.source.clone(), film.url.clone())
            .await
            .expect("movie detail");
        eprintln!("detail {} players={} synopsis={} genres={:?}", detail.title, detail.players.len(), detail.info.synopsis.chars().take(60).collect::<String>(), detail.info.genres);
        assert!(!detail.players.is_empty());
        assert!(!detail.info.synopsis.is_empty());
        assert!(!detail.info.genres.is_empty());
        for player in &detail.players {
            eprintln!("player: {} | {}", player.name, player.url);
        }
        let mut resolved_ok = false;
        for player in &detail.players {
            match resolve_play(film.source.clone(), player.clone()).await {
                Ok(resolved) => {
                    eprintln!("resolved {} -> {}", player.name, resolved.url);
                    assert!(resolved.url.starts_with("http"));
                    resolved_ok = true;
                    break;
                }
                Err(error) => eprintln!("failed {}: {}", player.name, error),
            }
        }
        assert!(resolved_ok, "no playable player");
    }
}

#[cfg(test)]
mod other_tests {
    use super::*;
    use crate::api::search::search_all;

    #[tokio::test(flavor = "multi_thread")]
    #[ignore]
    async fn goldenanime_smoke() {
        let hits = search_all("naruto".to_string()).await;
        let hit = hits
            .iter()
            .find(|hit| hit.source == "GoldenAnime")
            .expect("GoldenAnime hit");
        eprintln!("GoldenAnime hit: {} | {}", hit.title, hit.url);
        let detail = open_media(hit.source.clone(), hit.url.clone())
            .await
            .expect("GoldenAnime detail");
        eprintln!("detail {} seasons={} year={} rating={}", detail.title, detail.seasons.len(), detail.info.year, detail.info.rating);
        assert!(!detail.title.is_empty());
        let season = open_season(
            hit.source.clone(),
            detail.seasons.first().expect("season").url.clone(),
        )
        .await
        .expect("GoldenAnime season");
        let episode = season.groups[0]
            .episodes
            .first()
            .cloned()
            .expect("GoldenAnime episode");
        let players = episode_players(hit.source.clone(), episode.url.clone())
            .await
            .expect("GoldenAnime players");
        eprintln!("episode {} players={}", episode.title, players.len());
        assert!(!players.is_empty());
        let stream = resolve_play(hit.source.clone(), players[0].clone())
            .await
            .expect("GoldenAnime stream");
        eprintln!("resolved -> {}", stream.url);
    }

    #[tokio::test(flavor = "multi_thread")]
    #[ignore]
    async fn frenchmanga_smoke() {
        let hits = search_all("naruto".to_string()).await;
        let hit = hits
            .iter()
            .find(|hit| hit.source == "French-Manga")
            .expect("French-Manga hit");
        eprintln!("French-Manga hit: {} | {}", hit.title, hit.url);
        let detail = open_media(hit.source.clone(), hit.url.clone())
            .await
            .expect("French-Manga detail");
        eprintln!("detail {} seasons={} year={}", detail.title, detail.seasons.len(), detail.info.year);
        assert!(!detail.title.is_empty());
        let season = open_season(
            hit.source.clone(),
            detail.seasons.first().expect("season").url.clone(),
        )
        .await
        .expect("French-Manga season");
        let episode = season.groups[0]
            .episodes
            .first()
            .cloned()
            .expect("French-Manga episode");
        eprintln!("episode {} players={}", episode.title, episode.players.len());
    }

    #[tokio::test(flavor = "multi_thread")]
    #[ignore]
    async fn home_feed_smoke() {
        let feed = home_feed().await;
        for section in &feed.sections {
            eprintln!("rail {} ({} items)", section.title, section.items.len());
        }
        assert!(feed.sections.iter().any(|section| section.title == "Animes VO"));
        assert!(feed
            .sections
            .iter()
            .any(|section| section.items.iter().any(|card| card.source == "HiAnime")));
    }

    #[tokio::test(flavor = "multi_thread")]
    #[ignore]
    async fn hianime_smoke() {
        let hits = search_all("naruto".to_string()).await;
        let hit = hits
            .iter()
            .find(|hit| hit.source == "HiAnime")
            .expect("HiAnime hit");
        eprintln!("HiAnime hit: {} | {}", hit.title, hit.url);
        let detail = open_media(hit.source.clone(), hit.url.clone())
            .await
            .expect("HiAnime detail");
        eprintln!(
            "detail {} kind={} seasons={} synopsis={}",
            detail.title,
            detail.kind,
            detail.seasons.len(),
            detail.info.synopsis.chars().take(60).collect::<String>()
        );
        assert!(!detail.title.is_empty());
        assert!(!detail.seasons.is_empty());
        let season = open_season(hit.source.clone(), detail.seasons[0].url.clone())
            .await
            .expect("HiAnime season");
        let episode = season.groups[0]
            .episodes
            .first()
            .cloned()
            .expect("HiAnime episode");
        let players = episode_players(hit.source.clone(), episode.url.clone())
            .await
            .expect("HiAnime players");
        eprintln!("episode {} players={}", episode.title, players.len());
        assert!(!players.is_empty());
        let stream = resolve_play(hit.source.clone(), players[0].clone())
            .await
            .expect("HiAnime stream");
        eprintln!("resolved -> {}", stream.url);
        assert!(stream.url.contains("m3u8") || stream.url.contains("http"));
    }

    #[tokio::test(flavor = "multi_thread")]
    #[ignore]
    async fn next_episode_smoke() {
        let hits = search_all("from".to_string()).await;
        let hit = hits
            .iter()
            .find(|hit| hit.source == "French-Stream" && hit.kind == "series")
            .expect("series hit");
        let detail = open_media(hit.source.clone(), hit.url.clone())
            .await
            .expect("detail");
        let season_ref = detail.seasons.first().cloned().expect("season");
        let season = open_season(hit.source.clone(), season_ref.url.clone())
            .await
            .expect("season");
        let first = season.groups[0].episodes.first().cloned().expect("episode");
        let next = next_episode(
            hit.source.clone(),
            detail.title.clone(),
            season.title.clone(),
            season.url.clone(),
            first.title.clone(),
            detail.url.clone(),
            first.url.clone(),
            detail.image.clone(),
        )
        .await
        .expect("next episode query")
        .expect("a next episode");
        eprintln!("next: {} -> {}", first.title, next.episode_title);
        assert_ne!(next.episode_title, first.title);
        assert!(!next.players.is_empty());
    }

    #[tokio::test(flavor = "multi_thread")]
    #[ignore]
    async fn other_sources_smoke() {
        for (query, source) in [("naruto", "Anime-Sama"), ("from", "French-Stream")] {
            let hits = search_all(query.to_string()).await;
            let hit = hits
                .iter()
                .find(|hit| hit.source == source)
                .unwrap_or_else(|| panic!("no {source} result for {query}"));
            eprintln!("{source} hit kind={} {} | {}", hit.kind, hit.title, hit.url);
            let detail = open_media(hit.source.clone(), hit.url.clone())
                .await
                .unwrap_or_else(|e| panic!("{source} detail: {e}"));
            eprintln!("  detail {} kind={} seasons={} players={} synopsis={} genres={:?} year={} cast={:?} directors={:?} runtime={} rating={}", detail.title, detail.kind, detail.seasons.len(), detail.players.len(), detail.info.synopsis.chars().take(50).collect::<String>(), detail.info.genres, detail.info.year, detail.info.cast, detail.info.directors, detail.info.runtime, detail.info.rating);
            assert!(!detail.info.synopsis.is_empty());
            assert!(!detail.info.year.is_empty(), "{source}: missing year");
            let mut players = detail.players;
            if !detail.seasons.is_empty() {
                let season = open_season(hit.source.clone(), detail.seasons[0].url.clone())
                    .await
                    .unwrap_or_else(|e| panic!("{source} season: {e}"));
                eprintln!("  season {} groups={}", season.title, season.groups.len());
                let episode = season
                    .groups
                    .iter()
                    .flat_map(|group| group.episodes.iter())
                    .next()
                    .unwrap_or_else(|| panic!("{source} no episode"));
                eprintln!("  episode {} players={}", episode.title, episode.players.len());
                players = episode.players.clone();
                if players.is_empty() {
                    players = episode_players(hit.source.clone(), episode.url.clone())
                        .await
                        .unwrap_or_default();
                }
            }
            let mut found = false;
            for player in players.iter().take(6) {
                match resolve_play(hit.source.clone(), player.clone()).await {
                    Ok(stream) => {
                        eprintln!("  resolved {} -> {}", player.name, stream.url);
                        found = true;
                        break;
                    }
                    Err(error) => eprintln!("  failed {}: {}", player.name, error),
                }
            }
            assert!(found, "{source}: no playable player");
        }
    }
}
