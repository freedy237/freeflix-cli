//! Resolve player URLs from the command line (live debug helper).
//!
//! Usage: cargo run -p freeflix-resolver --example resolve_urls -- URL...

use std::sync::Arc;

use freeflix_http::{HttpClient, WreqHttpClient};
use freeflix_resolver::PlayerResolver;

#[tokio::main]
async fn main() {
    let urls: Vec<String> = std::env::args().skip(1).collect();
    if urls.is_empty() {
        eprintln!("usage: resolve_urls URL...");
        std::process::exit(2);
    }
    let http: Arc<dyn HttpClient> = Arc::new(WreqHttpClient::new().expect("HTTP client"));
    let resolver = PlayerResolver::new(http);
    let referer = std::env::var("REFERER").unwrap_or_else(|_| "https://fs26.lol/".to_string());
    let headers = vec![
        ("Referer".to_string(), referer.clone()),
        (
            "Origin".to_string(),
            referer.trim_end_matches('/').to_string(),
        ),
    ];
    for url in urls {
        match resolver.resolve(&url, &headers).await {
            Ok(stream) => println!(
                "OK  {url}\n    -> {}\n    headers={:?}",
                stream.url, stream.headers
            ),
            Err(err) => println!("ERR {url}\n    -> {err}"),
        }
    }
}
