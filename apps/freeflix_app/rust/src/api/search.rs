//! Search API exposed to Flutter through flutter_rust_bridge.

use std::sync::Arc;
use std::time::Duration;

use crate::limits;
use anyhow::{anyhow, Result};
use freeflix_http::{HttpClient, WreqHttpClient};
use freeflix_sources::anime_sama::AnimeSama;
use freeflix_sources::coflix::Coflix;
use freeflix_sources::french_manga::FrenchManga;
use freeflix_sources::french_stream::FrenchStream;
use freeflix_sources::hianime::HiAnime;

use super::cinemeta;
use super::media::goldenms_media_url;

const SEARCH_TIMEOUT: Duration = Duration::from_secs(12);
/// The first French-Stream search may download the whole public sitemap.
const FRENCH_STREAM_TIMEOUT: Duration = Duration::from_secs(30);
/// Deadline of the exhaustive (multi-page) search.
const FULL_SEARCH_TIMEOUT: Duration = Duration::from_secs(40);
const POSTER_TIMEOUT: Duration = Duration::from_secs(10);

#[derive(Clone, Debug)]
pub struct SearchHit {
    pub source: String,
    pub title: String,
    pub url: String,
    pub image: String,
    /// film | series | anime
    pub kind: String,
    /// "2021", empty when the source does not say it.
    pub year: String,
    pub genres: Vec<String>,
}

/// The year at the end of a title or at the start of "2008-2013".
fn year_of(text: &str) -> String {
    let digits = |part: &str| {
        part.len() == 4
            && part.bytes().all(|byte| byte.is_ascii_digit())
            && (part.starts_with("19") || part.starts_with("20"))
    };
    if let Some(year) = text.get(..4).filter(|part| digits(part)) {
        if text.len() == 4 || !text.as_bytes()[4].is_ascii_alphanumeric() && text.len() <= 9 {
            return year.to_string();
        }
    }
    text.rsplit_once('(')
        .and_then(|(_, end)| end.trim().strip_suffix(')'))
        .filter(|part| digits(part))
        .unwrap_or_default()
        .to_string()
}


/// Search one source. The Flutter layer calls this once per selected provider
/// so results can be displayed progressively and each source has its own
/// deadline. Posters may be missing: see `fetch_posters`. `full` also reads
/// the following result pages of the sources that paginate (HiAnime).
pub async fn search_source(
    query: String,
    source: String,
    full: bool,
) -> Result<Vec<SearchHit>> {
    tokio::task::spawn_blocking(move || {
        let Ok(runtime) = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
        else {
            return Err(anyhow!("runtime de recherche indisponible"));
        };
        // Asked again when it had time to come back.
        if limits::resting(&source) {
            return Err(anyhow!("cette source se repose après plusieurs échecs"));
        }
        let found = runtime.block_on(search_source_inner(query, source.clone(), full));
        limits::answered(&source, found.is_ok());
        found
    })
    .await
    .map_err(|error| anyhow!("recherche interrompue: {error}"))?
}

/// Titles close to what is being typed, spelling mistakes included.
pub async fn suggest_titles(query: String) -> Vec<String> {
    let Ok(http) = new_http_client() else {
        return Vec::new();
    };
    let found = tokio::time::timeout(
        std::time::Duration::from_secs(4),
        super::language::imdb_search(&http, &query),
    )
    .await
    .unwrap_or_default();
    let mut titles: Vec<String> = Vec::new();
    for entry in found {
        if !titles.iter().any(|title| title.eq_ignore_ascii_case(&entry.name)) {
            titles.push(entry.name);
        }
    }
    titles.truncate(8);
    titles
}

/// Posters of a small batch of content pages, in the order of `urls`. A page
/// that fails or is too slow yields an empty string, the others are kept.
pub async fn fetch_posters(source: String, urls: Vec<String>) -> Vec<String> {
    let count = urls.len();
    tokio::task::spawn_blocking(move || {
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .ok()?;
        runtime.block_on(fetch_posters_inner(source, urls)).ok()
    })
    .await
    .ok()
    .flatten()
    .unwrap_or_else(|| vec![String::new(); count])
}

/// Preload the French-Stream catalogue so the first search is not a cold one.
pub async fn prewarm_search() {
    let _ = tokio::task::spawn_blocking(|| {
        let Ok(runtime) = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
        else {
            return;
        };
        runtime.block_on(async {
            if let Ok(http) = new_http_client() {
                french_stream(&http).warm_sitemap().await;
            }
        });
    })
    .await;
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

fn new_http_client() -> Result<Arc<dyn HttpClient>> {
    WreqHttpClient::new()
        .map(|client| Arc::new(client) as Arc<dyn HttpClient>)
        .map_err(|error| anyhow!(error.to_string()))
}

fn french_stream(http: &Arc<dyn HttpClient>) -> FrenchStream {
    FrenchStream::new(http.clone(), super::remote::address("French-Stream"))
}

fn coflix(http: &Arc<dyn HttpClient>) -> Coflix {
    Coflix::new(http.clone(), super::remote::address("Coflix"))
}

async fn fetch_posters_inner(source: String, urls: Vec<String>) -> Result<Vec<String>> {
    let http = new_http_client()?;
    let french = Arc::new(french_stream(&http));
    let coflix = Arc::new(coflix(&http));
    let tasks: Vec<_> = urls
        .into_iter()
        .map(|url| {
            let (source, french, coflix) = (source.clone(), french.clone(), coflix.clone());
            tokio::spawn(async move {
                tokio::time::timeout(POSTER_TIMEOUT, async {
                    match source.as_str() {
                        "French-Stream" => french.page_cover(&url).await,
                        "Coflix" => coflix.page_cover(&url).await,
                        _ => String::new(),
                    }
                })
                .await
                .unwrap_or_default()
            })
        })
        .collect();
    let mut posters = Vec::with_capacity(tasks.len());
    for task in tasks {
        posters.push(task.await.unwrap_or_default());
    }
    Ok(posters)
}

pub(crate) async fn search_source_inner(
    query: String,
    source: String,
    full: bool,
) -> Result<Vec<SearchHit>> {
    let http = new_http_client()?;
    let label = source.clone();
    let timeout = if full {
        FULL_SEARCH_TIMEOUT
    } else if source == "French-Stream" {
        FRENCH_STREAM_TIMEOUT
    } else {
        SEARCH_TIMEOUT
    };
    let work = async move {
        match source.as_str() {
            "Anime-Sama" => search_anime_sama(&http, &query).await,
            "French-Stream" => search_french_stream(&http, &query, false).await,
            "Coflix" => search_coflix(&http, &query, false).await,
            "HiAnime" => search_hianime(&http, &query, full).await,
            "French-Manga" => search_french_manga(&http, &query).await,
            "GoldenMS" => search_goldenms(&http, &query).await,
            other => Err(anyhow!("fournisseur inconnu: {other}")),
        }
    };
    match tokio::time::timeout(timeout, work).await {
        Ok(result) => result,
        Err(_) => Err(anyhow!("Délai dépassé pour {label}")),
    }
}

async fn search_all_inner(query: String) -> Vec<SearchHit> {
    let query = query.trim().to_string();
    if query.is_empty() {
        return Vec::new();
    }
    let Ok(http) = new_http_client() else {
        return Vec::new();
    };
    let results = tokio::join!(
        search_anime_sama(&http, &query),
        search_french_stream(&http, &query, true),
        search_coflix(&http, &query, true),
        search_hianime(&http, &query, true),
        search_french_manga(&http, &query),
        search_goldenms(&http, &query)
    );
    let mut hits = Vec::new();
    for result in [
        results.0, results.1, results.2, results.3, results.4, results.5,
    ] {
        if let Ok(mut items) = result {
            hits.append(&mut items);
        }
    }
    hits
}

async fn search_anime_sama(
    http: &Arc<dyn HttpClient>,
    query: &str,
) -> Result<Vec<SearchHit>> {
    let source = AnimeSama::new(http.clone(), super::media::anime_origin());
    let results = source
        .search(query)
        .await
        .map_err(|error| anyhow!(error.to_string()))?;
    Ok(results
        .into_iter()
        .map(|result| SearchHit {
            source: "Anime-Sama".to_string(),
            year: year_of(&result.title),
            genres: result.genres,
            title: result.title,
            url: result.url,
            image: result.image,
            kind: "anime".to_string(),
        })
        .collect())
}

async fn search_french_stream(
    http: &Arc<dyn HttpClient>,
    query: &str,
    include_posters: bool,
) -> Result<Vec<SearchHit>> {
    let source = french_stream(http);
    let results = if include_posters {
        source.search_with_posters(query).await
    } else {
        source.search(query).await
    }
    .map_err(|error| anyhow!(error.to_string()))?;
    Ok(results
        .into_iter()
        .map(|result| {
            let kind = if !result.seasons.is_empty()
                || result.url.to_lowercase().contains("saison")
            {
                "series"
            } else {
                "movie"
            };
            SearchHit {
                source: "French-Stream".to_string(),
                year: year_of(&result.title),
                genres: result.genres,
                title: result
                    .title
                    .trim_end_matches(" - série")
                    .to_string(),
                url: result.url,
                image: result.image,
                kind: kind.to_string(),
            }
        })
        .collect())
}

async fn search_coflix(
    http: &Arc<dyn HttpClient>,
    query: &str,
    include_posters: bool,
) -> Result<Vec<SearchHit>> {
    let source = coflix(http);
    let results = if include_posters {
        source.search_with_posters(query).await
    } else {
        source.search(query).await
    }
    .map_err(|error| anyhow!(error.to_string()))?;
    Ok(results
        .into_iter()
        .map(|result| SearchHit {
            kind: if result.url.contains("/film/") {
                "movie"
            } else {
                "series"
            }
            .to_string(),
            source: "Coflix".to_string(),
            year: year_of(&result.title),
            genres: result.genres,
            title: result.title,
            url: result.url,
            image: result.image,
        })
        .collect())
}

async fn search_hianime(
    http: &Arc<dyn HttpClient>,
    query: &str,
    full: bool,
) -> Result<Vec<SearchHit>> {
    let source = HiAnime::new(http.clone(), super::remote::address("HiAnime"));
    let results = if full {
        source.search(query).await
    } else {
        source.search_first_page(query).await
    }
    .map_err(|error| anyhow!(error.to_string()))?;
    Ok(results
        .into_iter()
        .map(|result| SearchHit {
            source: "HiAnime".to_string(),
            year: year_of(&result.title),
            genres: result.genres,
            title: result.title,
            url: result.url,
            image: result.image,
            kind: "anime".to_string(),
        })
        .collect())
}

async fn search_french_manga(
    http: &Arc<dyn HttpClient>,
    query: &str,
) -> Result<Vec<SearchHit>> {
    let source = FrenchManga::new(http.clone(), super::remote::address("French-Manga"));
    let results = source
        .search(query)
        .await
        .map_err(|error| anyhow!(error.to_string()))?;
    Ok(results
        .into_iter()
        .map(|result| SearchHit {
            source: "French-Manga".to_string(),
            year: year_of(&result.title),
            genres: result.genres,
            title: result.title,
            url: result.url,
            image: result.image,
            kind: "anime".to_string(),
        })
        .collect())
}

async fn search_goldenms(
    http: &Arc<dyn HttpClient>,
    query: &str,
) -> Result<Vec<SearchHit>> {
    let (movies, series) = tokio::join!(
        cinemeta::try_search(http, query, true),
        cinemeta::try_search(http, query, false)
    );
    if movies.is_none() && series.is_none() {
        return Err(anyhow!("le catalogue ne répond pas"));
    }
    let mut hits = Vec::new();
    for item in movies.unwrap_or_default() {
        if item.id.is_empty() || item.name.is_empty() {
            continue;
        }
        hits.push(SearchHit {
            source: "GoldenMS".to_string(),
            year: year_of(&item.release_info),
            genres: Vec::new(),
            title: item.name,
            url: goldenms_media_url("movie", &item.id),
            image: item.poster,
            kind: "movie".to_string(),
        });
    }
    for item in series.unwrap_or_default() {
        if item.id.is_empty() || item.name.is_empty() {
            continue;
        }
        hits.push(SearchHit {
            source: "GoldenMS".to_string(),
            year: year_of(&item.release_info),
            genres: Vec::new(),
            title: item.name,
            url: goldenms_media_url("series", &item.id),
            image: item.poster,
            kind: "series".to_string(),
        });
    }
    Ok(hits)
}

#[cfg(test)]
mod tests {
    use super::year_of;

    #[test]
    fn the_year_is_read_where_it_is_written() {
        assert_eq!(year_of("Dune (2021)"), "2021");
        assert_eq!(year_of("2008-2013"), "2008");
        assert_eq!(year_of("2024–"), "2024");
        assert_eq!(year_of("2012"), "2012");
        assert_eq!(year_of("Naruto"), "");
        assert_eq!(year_of("2001 l'odyssée de l'espace"), "");
        assert_eq!(year_of("Épisode (1)"), "");
    }
}

#[cfg(test)]
mod live_tests {
    use super::*;
    use crate::api::media::open_media;
    use std::time::Instant;

    /// Run every day by GitHub, see `.github/workflows/sources.yml`.
    #[tokio::test(flavor = "multi_thread")]
    #[ignore = "network: health of every source"]
    async fn every_source_answers() {
        // Coflix answers at home and says nothing to GitHub's machines: there it
        // is only a warning, or the check is red every day and nobody reads it.
        let on_github = std::env::var_os("GITHUB_ACTIONS").is_some();
        let mut silent = Vec::new();
        for (source, title) in [
            ("Anime-Sama", "naruto"),
            ("French-Stream", "tracker"),
            ("Coflix", "from"),
            ("HiAnime", "naruto"),
            ("French-Manga", "naruto"),
            ("GoldenMS", "from"),
        ] {
            let mut found = 0;
            let mut reason = String::from("aucun titre");
            for _ in 0..3 {
                match search_source_inner(title.into(), source.into(), false).await {
                    Ok(hits) => found = hits.len(),
                    Err(error) => reason = error.to_string(),
                }
                if found > 0 {
                    break;
                }
                tokio::time::sleep(std::time::Duration::from_secs(5)).await;
            }
            eprintln!("SOURCE {source}: {found}");
            if found == 0 && on_github && source == "Coflix" {
                println!("::warning::Coflix ne répond pas à GitHub ({reason})");
            } else if found == 0 {
                silent.push(format!("{source} ({reason})"));
            }
        }
        assert!(silent.is_empty(), "sans réponse : {silent:?}");
    }

    #[tokio::test(flavor = "multi_thread")]
    #[ignore = "network: timing of every provider"]
    async fn progressive_search_smoke() {
        let start = Instant::now();
        prewarm_search().await;
        eprintln!("prewarm: {:?}", start.elapsed());
        let runs: Vec<_> = [
            "Anime-Sama",
            "French-Stream",
            "Coflix",
            "HiAnime",
            "French-Manga",
            "GoldenMS",
        ]
        .into_iter()
        .map(|source| {
            tokio::spawn(async move {
                let start = Instant::now();
                let hits = search_source("from".into(), source.into(), false).await;
                match &hits {
                    Ok(hits) => eprintln!("{source}: {} in {:?}", hits.len(), start.elapsed()),
                    Err(error) => eprintln!("{source}: {error} in {:?}", start.elapsed()),
                }
                (source, hits.unwrap_or_default())
            })
        })
        .collect();
        for run in runs {
            let (source, hits) = run.await.unwrap();
            if !matches!(source, "French-Stream" | "Coflix") {
                continue;
            }
            let urls: Vec<_> = hits.iter().take(6).map(|hit| hit.url.clone()).collect();
            let start = Instant::now();
            let posters = fetch_posters(source.into(), urls.clone()).await;
            assert_eq!(posters.len(), urls.len());
            let found = posters.iter().filter(|poster| !poster.is_empty()).count();
            eprintln!("{source}: {found}/{} posters in {:?}", urls.len(), start.elapsed());
            if source == "French-Stream" {
                let from = hits
                    .iter()
                    .find(|hit| hit.url.contains("-from-saison-"))
                    .expect("From on French-Stream");
                let detail = open_media(source.into(), from.url.clone()).await.unwrap();
                for season in &detail.seasons {
                    eprintln!("  {} {}", season.title, season.url);
                }
                assert!(detail.seasons.len() > 1);
            }
        }
    }
}
