//! Search API exposed to Flutter through flutter_rust_bridge.

use std::sync::Arc;

use freeflix_http::{HttpClient, WreqHttpClient};
use freeflix_sources::anilist;
use freeflix_sources::anime_sama::AnimeSama;
use freeflix_sources::coflix::Coflix;
use freeflix_sources::french_manga::FrenchManga;
use freeflix_sources::french_stream::FrenchStream;
use freeflix_sources::hianime::HiAnime;
use freeflix_sources::nyaa;
use freeflix_sources::papystreaming;
use freeflix_sources::yts;

use super::cinemeta;
use super::media::{goldenms_media_url, nyaa_url, papystreaming_url, yts_url};

#[derive(Clone, Debug)]
pub struct SearchHit {
    pub source: String,
    pub title: String,
    pub url: String,
    pub image: String,
    /// film | series | anime
    pub kind: String,
}

/// Search the supported sources in parallel. A source that fails is ignored
/// so one broken mirror never hides the results of the others.
pub async fn search_all(query: String) -> Vec<SearchHit> {
    tokio::task::spawn_blocking(move || {
        let Ok(runtime) = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
        else {
            return Vec::new();
        };
        runtime.block_on(search_all_inner(query))
    })
    .await
    .unwrap_or_default()
}

async fn search_all_inner(query: String) -> Vec<SearchHit> {
    let query = query.trim().to_string();
    if query.is_empty() {
        return Vec::new();
    }
    let Ok(client) = WreqHttpClient::new() else {
        return Vec::new();
    };
    let http: Arc<dyn HttpClient> = Arc::new(client);
    let anime = AnimeSama::new(http.clone(), "https://anime-sama.tv");
    let coflix = Coflix::new(http.clone(), "https://coflix.ac");
    let hianime = HiAnime::new(http.clone(), "https://hianime.at");
    let french = FrenchStream::new(http.clone(), "https://fs26.lol");
    let french_manga = FrenchManga::new(http.clone(), "https://w16.french-manga.net");

    let (
        anime_results,
        french_results,
        coflix_results,
        hianime_results,
        anilist_results,
        manga_results,
        goldenms_movies,
        goldenms_series,
        papystreaming_results,
        yts_results,
        nyaa_results,
    ) = tokio::join!(
        anime.search(&query),
        french.search_with_posters(&query),
        coflix.search_with_posters(&query),
        hianime.search(&query),
        anilist::search(&http, &query),
        french_manga.search(&query),
        cinemeta::search(&http, &query, true),
        cinemeta::search(&http, &query, false),
        papystreaming::search(&http, &query),
        yts::search(&http, &query),
        nyaa::search(&http, &query)
    );
    let mut hits = Vec::new();
    for result in manga_results.unwrap_or_default() {
        hits.push(SearchHit {
            source: "French-Manga".to_string(),
            title: result.title,
            url: result.url,
            image: result.image,
            kind: "anime".to_string(),
        });
    }
    for media in anilist_results {
        hits.push(SearchHit {
            source: "GoldenAnime".to_string(),
            title: media.title,
            url: format!("anilist:{}", media.id),
            image: media.image,
            kind: "anime".to_string(),
        });
    }
    for (source, results) in [
        ("Anime-Sama", anime_results),
        ("French-Stream", french_results),
        ("Coflix", coflix_results),
        ("HiAnime", hianime_results),
    ] {
        if let Ok(results) = results {
            for result in results {
                let kind = match source {
                    "Anime-Sama" | "HiAnime" => "anime",
                    "French-Stream" => {
                        if !result.seasons.is_empty()
                            || result.url.to_lowercase().contains("saison")
                        {
                            "series"
                        } else {
                            "movie"
                        }
                    }
                    "Coflix" => {
                        if result.url.contains("/film/") {
                            "movie"
                        } else {
                            "series"
                        }
                    }
                    _ => "movie",
                };
                hits.push(SearchHit {
                    source: source.to_string(),
                    title: result.title,
                    url: result.url,
                    image: result.image,
                    kind: kind.to_string(),
                });
            }
        }
    }
    for item in goldenms_movies {
        if item.id.is_empty() || item.name.is_empty() {
            continue;
        }
        hits.push(SearchHit {
            source: "GoldenMS".to_string(),
            title: item.name,
            url: goldenms_media_url("movie", &item.id),
            image: item.poster,
            kind: "movie".to_string(),
        });
    }
    for item in goldenms_series {
        if item.id.is_empty() || item.name.is_empty() {
            continue;
        }
        hits.push(SearchHit {
            source: "GoldenMS".to_string(),
            title: item.name,
            url: goldenms_media_url("series", &item.id),
            image: item.poster,
            kind: "series".to_string(),
        });
    }
    for result in papystreaming_results {
        let kind = if result.media_type == "movie" {
            "movie"
        } else {
            "series"
        };
        let url = papystreaming_url(
            &result.media_type,
            result.tmdb_id,
            &result.title,
            &result.year,
        );
        hits.push(SearchHit {
            source: "Papystreaming".to_string(),
            title: result.title,
            url,
            image: result.poster,
            kind: kind.to_string(),
        });
    }
    for movie in yts_results {
        if movie.title.trim().is_empty() {
            continue;
        }
        hits.push(SearchHit {
            source: "YTS".to_string(),
            title: movie.title.clone(),
            url: yts_url(&movie.imdb, &movie.title, &movie.year),
            image: movie.poster,
            kind: "movie".to_string(),
        });
    }
    for item in nyaa_results {
        if item.title.trim().is_empty() {
            continue;
        }
        hits.push(SearchHit {
            source: "Nyaa".to_string(),
            title: item.title.clone(),
            url: nyaa_url(&item.title, &item.magnet),
            image: String::new(),
            kind: "anime".to_string(),
        });
    }
    hits
}
