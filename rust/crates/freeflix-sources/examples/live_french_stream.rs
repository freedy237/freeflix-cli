//! Live end-to-end check of the Rust French-Stream source.
//!
//! Run: `cargo run -p freeflix-sources --example live_french_stream`

use std::sync::Arc;

use anyhow::{anyhow, Context};
use freeflix_http::{HttpClient, WreqHttpClient};
use freeflix_resolver::PlayerResolver;
use freeflix_sources::french_stream::{Content, FrenchStream};

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    let http: Arc<dyn HttpClient> = Arc::new(WreqHttpClient::new().context("HTTP client")?);
    let source = FrenchStream::new(http.clone(), "https://fs26.lol");
    let resolver = PlayerResolver::new(http);

    let page = source.search_page("naruto", 1).await?;
    println!(
        "search: {} result(s), more={}",
        page.results.len(),
        page.has_more
    );
    for r in page.results.iter().take(4) {
        println!("  - {} ({})", r.title, r.url);
    }
    let result = page
        .results
        .iter()
        .find(|r| r.title.starts_with("Naruto the Last"))
        .or_else(|| page.results.first())
        .ok_or_else(|| anyhow!("no search result"))?;
    let content = source.content(&result.url).await?;
    match content {
        Content::Movie(movie) => {
            println!(
                "movie: {} — {} player(s), image={}",
                movie.title,
                movie.players.len(),
                movie.image
            );
            for player in &movie.players {
                println!("  player: {} — {}", player.name, player.url);
                match resolver.resolve(&player.url, &[]).await {
                    Ok(stream) => {
                        println!("    RESOLVED: {}", stream.url);
                        break;
                    }
                    Err(err) => println!("    failed: {err}"),
                }
            }
        }
        Content::Season(season) => {
            println!(
                "season: {} — languages {:?}",
                season.title, season.languages
            );
            for (lang, eps) in &season.episodes {
                println!("  {lang}: {} episodes", eps.len());
                if let Some(ep) = eps.first() {
                    println!("    first: {} — {} players", ep.title, ep.players.len());
                }
            }
        }
    }

    // Series cards carry a season picker (data-seasons).
    let series_page = source.search_page("from", 1).await?;
    if let Some(series) = series_page.results.iter().find(|r| !r.seasons.is_empty()) {
        println!(
            "series: {} — {} season(s)",
            series.title,
            series.seasons.len()
        );
        let season = source.content(&series.seasons[0].url).await?;
        if let Content::Season(season) = season {
            println!(
                "  season: {} — languages {:?}, episodes {:?}",
                season.title,
                season.languages,
                season
                    .episodes
                    .iter()
                    .map(|(lang, eps)| (lang.clone(), eps.len()))
                    .collect::<Vec<_>>()
            );
        }
    }
    Ok(())
}
