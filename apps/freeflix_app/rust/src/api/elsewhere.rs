//! When no player of an episode answers any more, the same episode on another
//! source: files get deleted on one side and stay on the other.

use std::sync::Arc;
use std::time::Duration;

use freeflix_http::{HttpClient, WreqHttpClient};
use freeflix_sources::anilist;


use super::language::{anime_names, distinct, same_anime, same_title, without_season};
use super::media::{
    episode_players_inner, open_media_inner, open_season_inner, Header, LanguageEpisodes,
    PlayOption, SeasonDetail,
};
use super::search::search_source_inner;
use super::skip::{episode_number, season_number};

const PATIENCE: Duration = Duration::from_secs(30);

/// Where else to look, best first. Same language on both sides.
fn others(source: &str) -> &'static [&'static str] {
    match source {
        "French-Manga" => &["Anime-Sama"],
        "Anime-Sama" => &["French-Manga"],
        "French-Stream" => &["Coflix"],
        "Coflix" => &["French-Stream"],
        _ => &[],
    }
}

/// Players of the same episode, or film, on another source, in the very same
/// `language` (VF, VOSTFR). Empty when there is none.
pub async fn same_episode_elsewhere(
    source: String,
    series: String,
    season: String,
    episode: String,
    language: String,
) -> Vec<PlayOption> {
    let work = move || {
        let runtime = tokio::runtime::Builder::new_current_thread().enable_all().build().ok()?;
        Some(runtime.block_on(look_elsewhere(&source, &series, &season, &episode, &language)))
    };
    tokio::task::spawn_blocking(work).await.ok().flatten().unwrap_or_default()
}

pub(crate) async fn look_elsewhere(
    source: &str,
    series: &str,
    season: &str,
    episode: &str,
    language: &str,
) -> Vec<PlayOption> {
    let film = matches!(season, "Movie" | "Film");
    let wanted = Wanted {
        film,
        season: season_number(season).or_else(|| season_number(series)).unwrap_or(1),
        episode: episode_number(episode).unwrap_or(0),
        language,
    };
    if series.trim().is_empty() || (!film && wanted.episode == 0) {
        return Vec::new();
    }
    let search = async {
        for other in others(source) {
            let title = without_season(series);
            let mut found = wanted.on(other, &[title.clone()]).await;
            // The Japanese or English name, when the other one is unknown.
            if found.is_empty() && !film && super::skip::is_anime(source) {
                let names = other_names(&title).await;
                if !names.is_empty() {
                    found = wanted.on(other, &names).await;
                }
            }
            if !found.is_empty() {
                return found;
            }
        }
        Vec::new()
    };
    tokio::time::timeout(PATIENCE, search).await.unwrap_or_default()
}

async fn other_names(title: &str) -> Vec<String> {
    let Ok(client) = WreqHttpClient::new() else {
        return Vec::new();
    };
    let http: Arc<dyn HttpClient> = Arc::new(client);
    let found = anilist::search(&http, title).await;
    let names = found
        .iter()
        .map(anime_names)
        .find(|names| names.iter().any(|name| same_title(&without_season(name), title)))
        .unwrap_or_default();
    distinct(names.iter().map(|name| without_season(name)).collect())
        .into_iter()
        .filter(|name| !same_title(name, title))
        .take(3)
        .collect()
}

struct Wanted<'a> {
    film: bool,
    season: u32,
    episode: u32,
    language: &'a str,
}

impl Wanted<'_> {
    async fn on(&self, source: &str, names: &[String]) -> Vec<PlayOption> {
        for name in names {
            let hits =
                search_source_inner(name.clone(), source.to_string(), false).await.unwrap_or_default();
            let hits: Vec<_> = hits
                .into_iter()
                .filter(|hit| (hit.kind == "movie" || hit.kind == "film") == self.film)
                .collect();
            let hits = if !self.film && super::skip::is_anime(source) {
                same_anime(hits, std::slice::from_ref(name), self.season).await
            } else {
                let mut hits = hits;
                hits.retain(|hit| same_title(&without_season(&hit.title), name));
                hits
            };
            let mut pages: Vec<_> = hits
                .into_iter()
                // A page per season on some sources.
                .filter(|hit| season_number(&hit.title).is_none_or(|number| number == self.season))
                .collect();
            pages.sort_by_key(|hit| season_number(&hit.title).is_none());
            for page in pages.into_iter().take(2) {
                let players = self.in_page(source, page.url).await;
                if !players.is_empty() {
                    return players.into_iter().map(|player| signed(source, player)).collect();
                }
            }
        }
        Vec::new()
    }

    async fn in_page(&self, source: &str, url: String) -> Vec<PlayOption> {
        let Ok(detail) = open_media_inner(source.to_string(), url).await else {
            return Vec::new();
        };
        if self.film {
            return self.spoken(detail.players);
        }
        let titled = season_number(&detail.title);
        let season = detail.seasons.into_iter().find(|season| {
            // "Saison 2 Partie 2" and films have their own numbering.
            season_number(&season.title).or(titled) == Some(self.season)
                && !season.title.to_lowercase().contains("part")
        });
        let Some(season) = season else {
            return Vec::new();
        };
        let Ok(season) = open_season_inner(source.to_string(), season.url).await else {
            return Vec::new();
        };
        let Some((url, players)) = self.pick(season) else {
            return Vec::new();
        };
        if players.is_empty() && !url.is_empty() {
            let players = episode_players_inner(source.to_string(), url).await;
            return self.spoken(players.unwrap_or_default());
        }
        self.spoken(players)
    }

    /// The episode, in the group of the language when there is one.
    fn pick(&self, season: SeasonDetail) -> Option<(String, Vec<PlayOption>)> {
        let speaks = |group: &LanguageEpisodes| {
            let named = group.language.to_uppercase();
            let known = matches!(named.as_str(), "VF" | "VOSTFR" | "VO");
            self.language.is_empty() || !known || named == self.language.to_uppercase()
        };
        season
            .groups
            .into_iter()
            .filter(speaks)
            .flat_map(|group| group.episodes)
            .find(|episode| episode_number(&episode.title) == Some(self.episode))
            .map(|episode| (episode.url, episode.players))
    }

    /// Never another language than the one that was being watched.
    /// When that one is unknown, those in French come first.
    fn spoken(&self, mut players: Vec<PlayOption>) -> Vec<PlayOption> {
        if self.language.is_empty() {
            players.sort_by_key(|player| player.language.to_uppercase().starts_with("VO"));
        }
        players
            .into_iter()
            .filter(|player| {
                self.language.is_empty()
                    || player.language.is_empty()
                    || player.language.eq_ignore_ascii_case(self.language)
            })
            .collect()
    }
}

/// These players are asked for in the name of the source being watched: what
/// their own one needs goes with them.
fn signed(source: &str, mut player: PlayOption) -> PlayOption {
    let origin = super::remote::address(source);
    let known = player.headers.iter().any(|header| header.name.eq_ignore_ascii_case("Referer"));
    if !known && !origin.is_empty() {
        player.headers.push(Header { name: "Referer".to_string(), value: format!("{origin}/") });
    }
    player.name = format!("{} · {source}", player.name);
    player
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::api::media::EpisodeOption;

    fn player(language: &str) -> PlayOption {
        PlayOption {
            name: "Lecteur 1".to_string(),
            url: "https://a.b/e/1".to_string(),
            headers: Vec::new(),
            language: language.to_string(),
            slot_json: String::new(),
            decryption_key: String::new(),
        }
    }

    #[test]
    fn the_language_never_changes() {
        let group = |language: &str| LanguageEpisodes {
            language: language.to_string(),
            episodes: (1..=3)
                .map(|number| EpisodeOption {
                    title: format!("Épisode {number}"),
                    url: format!("{language}/{number}"),
                    players: Vec::new(),
                })
                .collect(),
        };
        let season = || SeasonDetail {
            title: "Saison 2".to_string(),
            url: String::new(),
            groups: vec![group("vostfr"), group("vf")],
        };
        let mut wanted = Wanted { film: false, season: 2, episode: 3, language: "VF" };
        assert_eq!(wanted.pick(season()).unwrap().0, "vf/3");
        assert_eq!(wanted.spoken(vec![player("VOSTFR"), player("VF"), player("")]).len(), 2);
        wanted.episode = 4;
        assert!(wanted.pick(season()).is_none());
        wanted.language = "VO";
        wanted.episode = 1;
        assert!(wanted.pick(season()).is_none());
    }

    #[test]
    fn a_player_keeps_the_name_of_its_source() {
        let player = signed("French-Manga", player("VF"));
        assert_eq!(player.name, "Lecteur 1 · French-Manga");
        assert!(player.headers[0].value.starts_with("https://"));
    }

    #[tokio::test]
    #[ignore = "live"]
    async fn live_elsewhere() {
        for (source, series, season, episode, language) in [
            ("French-Manga", "Frieren - Saison 2", "Saison 2", "Episode 1", "VF"),
            ("French-Manga", "Frieren - Saison 2", "Saison 2", "Episode 9", "VOSTFR"),
            ("Anime-Sama", "Frieren", "Saison 2", "Épisode 3", "VOSTFR"),
            ("French-Stream", "Dune : Première partie", "Movie", "", ""),
            ("Coflix", "From", "Saison 1", "Episode 2", "VF"),
            ("Coflix", "Oppenheimer", "Movie", "", ""),
            ("French-Manga", "Naruto Shippuden Kai - Saison 1", "Saison 1", "Episode 1", "VF"),
        ] {
            let start = std::time::Instant::now();
            let found = look_elsewhere(source, series, season, episode, language).await;
            println!("ELSE {source} {series} {episode} {language}: {} en {:?}", found.len(), start.elapsed());
            for player in found.into_iter().take(5) {
                let name = format!("{} [{}]", player.name, player.language);
                let answer = tokio::time::timeout(
                    Duration::from_secs(20),
                    crate::api::media::resolve_play_inner(source.to_string(), player),
                )
                .await;
                println!("ELSE    {name} {}", match answer {
                    Ok(Ok(stream)) => stream.url.chars().take(60).collect(),
                    Ok(Err(error)) => format!("ERREUR {error}"),
                    Err(_) => "TROP LONG".to_string(),
                });
            }
        }
    }
}
