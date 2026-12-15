use std::sync::Arc;

use freeflix_http::{HttpClient, WreqHttpClient};
use freeflix_sources::coflix::Coflix;

#[tokio::test]
#[ignore]
async fn coflix_catalog_smoke() {
    let http: Arc<dyn HttpClient> = Arc::new(WreqHttpClient::new().expect("http"));
    let coflix = Coflix::new(http, "https://coflix.ac");
    for kind in ["movies", "series"] {
        let items = coflix.catalog(kind, 8).await.expect("catalog");
        eprintln!("{kind}: {}", items.len());
        for item in items.iter().take(5) {
            eprintln!("  {} | {} | {}", item.title, item.url, item.image);
        }
        assert!(!items.is_empty(), "{kind} empty");
    }
}
