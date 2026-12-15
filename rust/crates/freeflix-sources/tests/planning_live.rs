use std::sync::Arc;

use freeflix_http::{HttpClient, WreqHttpClient};
use freeflix_sources::anime_sama::AnimeSama;

#[tokio::test]
#[ignore]
async fn anime_planning_smoke() {
    let http: Arc<dyn HttpClient> = Arc::new(WreqHttpClient::new().expect("http"));
    let resp = http
        .get_with_headers(
            "https://animes-sama.fr/planning",
            &[("Referer", "https://animes-sama.fr")],
        )
        .await
        .expect("fetch");
    eprintln!("status={} final={} len={}", resp.status, resp.final_url, resp.body.len());
    eprintln!("has planning={} has card={} head={}", resp.body.contains("planning-card"), resp.body.contains("data-title"), &resp.body[..resp.body.len().min(300)]);
    let anime = AnimeSama::new(http, "https://animes-sama.fr");
    let entries = anime.planning().await.expect("planning");
    eprintln!("planning: {}", entries.len());
    for entry in entries.iter().take(10) {
        eprintln!(
            "  {} | {} | {:?} | {} | {}",
            entry.title,
            entry.url,
            entry.languages,
            entry.day,
            entry.image
        );
    }
    assert!(!entries.is_empty());
}
