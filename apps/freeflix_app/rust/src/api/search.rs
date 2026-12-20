//! Search API exposed to Flutter through flutter_rust_bridge.

use std::sync::Arc;

use freeflix_http::{HttpClient, WreqHttpClient};
use freeflix_sources::anime_sama::AnimeSama;
use freeflix_sources::coflix::Coflix;
use freeflix_sources::french_stream::FrenchStream;
use freeflix_sources::hianime::HiAnime;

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
    let query = query.trim().to_string();
    if query.is_empty() {
        return Vec::new();
    }
    let Ok(client) = WreqHttpClient::new() else {
        return Vec::new();
    };
    let http: Arc<dyn HttpClient> = Arc::new(client);
    let anime = AnimeSama::new(http.clone(), "https://animes-sama.fr");
    let french = FrenchStream::new(http.clone(), "https://fs26.lol");
    let coflix = Coflix::new(http.clone(), "https://coflix.ac");
    let hianime = HiAnime::new(http, "https://hianime.at");

    let (anime_results, french_results, coflix_results, hianime_results) = tokio::join!(
        anime.search(&query),
        french.search(&query),
        coflix.search(&query),
        hianime.search(&query)
    );

    let mut hits = Vec::new();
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
    hits
}
