//! Live end-to-end check of the Rust Anime-Sama source.
//!
//! Run: `cargo run -p freeflix-sources --example live_anime_sama`
//! (requires network access to animes-sama.fr).

use std::sync::Arc;

use anyhow::{anyhow, Context};
use freeflix_http::{HttpClient, WreqHttpClient};
use freeflix_sources::anime_sama::AnimeSama;

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    let http: Arc<dyn HttpClient> = Arc::new(WreqHttpClient::new().context("build HTTP client")?);
    let source = AnimeSama::new(http, "https://animes-sama.fr");

    let results = source.search("naruto").await?;
    println!("search: {} result(s)", results.len());
    for r in results.iter().take(5) {
        println!("  - {} ({})", r.title, r.url);
    }
    let result = results
        .iter()
        .find(|r| r.title == "Naruto")
        .or_else(|| results.first())
        .ok_or_else(|| anyhow!("no search result"))?;

    let series = source.series(&result.url).await?;
    println!(
        "series: {} — {} season(s)",
        series.title,
        series.seasons.len()
    );
    for s in &series.seasons {
        println!("  - {} ({})", s.title, s.url);
    }
    let season_access = series
        .seasons
        .iter()
        .find(|s| s.title.contains("Avec Fillers"))
        .or_else(|| series.seasons.first())
        .ok_or_else(|| anyhow!("no season"))?;

    let season = source.season(&season_access.url).await?;
    println!(
        "season: {} — languages {:?}",
        season.title, season.languages
    );
    for (lang, episodes) in &season.episodes {
        println!("  {lang}: {} episode(s)", episodes.len());
        if let Some(ep) = episodes.first() {
            println!("    first: {} — {} player(s)", ep.title, ep.players.len());
        }
    }
    let lang = season.languages.first().cloned().unwrap_or_default();
    let episode = season
        .episodes
        .get(&lang)
        .and_then(|eps| eps.first())
        .ok_or_else(|| anyhow!("no episode"))?;
    let player = episode
        .players
        .first()
        .ok_or_else(|| anyhow!("no player"))?;
    println!("player: {} (url={})", player.name, player.url);
    if let Some(slot) = &player.slot {
        println!(
            "  slot: ep={} lecteur={} mode={:?} season={}",
            slot.ep, slot.lecteur, slot.mode, slot.season_url
        );
    }
    let resolved = source.resolve_player(player).await?;
    println!("resolved: {}", resolved.url);
    Ok(())
}
