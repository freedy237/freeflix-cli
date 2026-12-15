use std::sync::Arc;

use freeflix_http::{HttpClient, WreqHttpClient};
use freeflix_sources::anime_sama::AnimeSama;
use freeflix_sources::coflix::{Coflix, Content as CoflixContent};
use freeflix_sources::french_stream::{Content as FrenchContent, FrenchStream};

fn show(label: &str, meta: &freeflix_core::MediaMetadata) {
    eprintln!("{label}: synopsis={} genres={:?} year={:?} cast={:?} directors={:?} runtime={:?} rating={:?} status={:?} quality={:?} trailer={:?}",
        meta.synopsis.chars().take(80).collect::<String>(),
        meta.genres, meta.year, meta.cast, meta.directors, meta.runtime, meta.rating, meta.status, meta.quality, meta.trailer_url);
}

#[tokio::test]
#[ignore]
async fn metadata_smoke() {
    let http: Arc<dyn HttpClient> = Arc::new(WreqHttpClient::new().expect("http"));
    let anime = AnimeSama::new(http.clone(), "https://animes-sama.fr");
    let series = anime.series("https://animes-sama.fr/catalogue/boruto/").await.expect("anime series");
    show("Anime-Sama", &series.metadata);
    assert!(!series.metadata.synopsis.is_empty());

    let coflix = Coflix::new(http.clone(), "https://coflix.ac");
    match coflix.content("https://coflix.ac/film/november-1963/").await.expect("coflix movie") {
        CoflixContent::Movie(movie) => {
            show("Coflix movie", &movie.metadata);
            assert!(!movie.metadata.synopsis.is_empty());
            assert!(!movie.metadata.genres.is_empty());
        }
        _ => panic!("not a movie"),
    }

    let french = FrenchStream::new(http, "https://fs26.lol");
    match french.content("https://fs26.lol/15110779-from-saison-1.html").await.expect("french season") {
        FrenchContent::Season(season) => {
            show("French-Stream", &season.metadata);
            assert!(!season.metadata.synopsis.is_empty());
        }
        _ => panic!("not a season"),
    }
}
