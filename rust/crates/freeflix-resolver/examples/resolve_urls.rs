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
    let headers = vec![
        ("Referer".to_string(), "https://fs26.lol/".to_string()),
        ("Origin".to_string(), "https://fs26.lol".to_string()),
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
