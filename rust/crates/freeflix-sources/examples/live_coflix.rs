//! Live end-to-end check of the Rust Coflix source.
//!
//! Run: `cargo run -p freeflix-sources --example live_coflix`

use std::sync::Arc;

use anyhow::{anyhow, Context};
use freeflix_http::{HttpClient, WreqHttpClient};
use freeflix_resolver::PlayerResolver;
use freeflix_sources::coflix::{Coflix, Content};

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    let http: Arc<dyn HttpClient> = Arc::new(WreqHttpClient::new().context("HTTP client")?);
    let source = Coflix::new(http.clone(), "https://coflix.ac");
    let resolver = PlayerResolver::new(http);

    let results = source.search("naruto").await?;
    println!("search: {} result(s)", results.len());
    for r in results.iter().take(6) {
        println!("  - {} ({})", r.title, r.url);
    }

    let movie_result = results
        .iter()
        .find(|r| r.url.contains("/film/"))
        .ok_or_else(|| anyhow!("no movie result"))?;
    match source.content(&movie_result.url).await? {
        Content::Movie(movie) => {
            println!(
                "movie: {} ({}) — {} player(s)",
                movie.title,
                movie.year,
                movie.players.len()
            );
            for player in &movie.players {
                println!("  player: {} — {}", player.name, player.url);
                if let Ok(stream) = resolver.resolve(&player.url, &[]).await {
                    println!("    RESOLVED: {}", stream.url);
                    break;
                }
            }
        }
        Content::Series(_) => println!("unexpected series for a /film/ URL"),
    }

    if let Some(series_result) = results.iter().find(|r| !r.url.contains("/film/")) {
        match source.content(&series_result.url).await? {
            Content::Series(series) => {
                println!(
                    "series: {} — {} season(s), image={}",
                    series.title,
                    series.seasons.len(),
                    series.image
                );
                for season in series.seasons.iter().take(3) {
                    println!("  season: {} ({})", season.title, season.url);
                }
                if let Some(first) = series.seasons.first() {
                    let season = source.season(&first.url).await?;
                    println!(
                        "    {} — {} episode(s)",
                        season.title,
                        season.episodes.len()
                    );
                    if let Some(ep) = season.episodes.first() {
                        let episode = source.episode(&ep.url).await?;
                        println!(
                            "    episode: {} — {} player(s)",
                            episode.title,
                            episode.players.len()
                        );
                        for player in episode.players.iter().take(3) {
                            println!("      {} — {}", player.name, player.url);
                        }
                    }
                }
            }
            Content::Movie(_) => println!("unexpected movie for a non-/film/ URL"),
        }
    }
    Ok(())
}
