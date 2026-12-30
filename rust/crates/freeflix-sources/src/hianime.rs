//! HiAnime (hianime.at → hianime.fm) anime source.
//!
//! Search/show pages are HTML; the episode list and server list are JSON
//! endpoints. Player URLs are embedded as a base64 `window.__P` payload XORed
//! with `otaku-embed-v1` (same scheme as the terminal).

use std::sync::Arc;
use std::collections::BTreeSet;

use base64::Engine;
use freeflix_core::{EpisodeAccess, Error, MediaMetadata, Player, Result, SearchResult};
use freeflix_http::{HttpClient, HttpResponse};
use regex::Regex;
use scraper::{Html, Selector};
use serde_json::Value;
use url::form_urlencoded;


pub struct HiAnime {
    http: Arc<dyn HttpClient>,
    origin: String,
}

#[derive(Clone, Debug)]
pub struct HiAnimeShow {
    pub title: String,
    pub image: String,
    pub metadata: MediaMetadata,
    pub episodes: Vec<EpisodeAccess>,
    /// Episodes that exist dubbed in English; all of them when it is not said.
    pub dubbed: usize,
}

impl HiAnime {
    pub fn new(http: Arc<dyn HttpClient>, origin: impl Into<String>) -> Self {
        Self {
            http,
            origin: origin.into().trim_end_matches('/').to_string(),
        }
    }

    fn absolute(&self, url: &str) -> String {
        if url.starts_with("http://") || url.starts_with("https://") {
            url.to_string()
        } else if url.starts_with("//") {
            format!("https:{url}")
        } else if url.starts_with('/') {
            format!("{}{}", self.origin, url)
        } else {
            format!("{}/{}", self.origin, url)
        }
    }

    async fn get(&self, url: &str) -> Result<HttpResponse> {
        let response = self
            .http
            .get(url)
            .await
            .map_err(|error| Error::Http(error.to_string()))?;
        if response.status >= 400 {
            return Err(Error::Http(format!(
                "HTTP {} for {}",
                response.status, url
            )));
        }
        Ok(response)
    }

    async fn get_headers(&self, url: &str, headers: &[(&str, &str)]) -> Result<HttpResponse> {
        let response = self
            .http
            .get_with_headers(url, headers)
            .await
            .map_err(|error| Error::Http(error.to_string()))?;
        if response.status >= 400 {
            return Err(Error::Http(format!(
                "HTTP {} for {}",
                response.status, url
            )));
        }
        Ok(response)
    }

    pub async fn search(&self, query: &str) -> Result<Vec<SearchResult>> {
        self.search_pages(query, 4).await
    }

    /// First result page only, for a fast interactive search.
    pub async fn search_first_page(&self, query: &str) -> Result<Vec<SearchResult>> {
        self.search_pages(query, 1).await
    }

    async fn search_pages(&self, query: &str, max_pages: u32) -> Result<Vec<SearchResult>> {
        let query = query.trim();
        if query.is_empty() {
            return Ok(Vec::new());
        }
        let encoded: String = form_urlencoded::byte_serialize(query.as_bytes()).collect();
        let mut results = Vec::new();
        let mut seen = BTreeSet::new();
        for page in 1..=max_pages.max(1) {
            let url = format!(
                "{}/search?keyword={encoded}&page={page}",
                self.origin
            );
            let response = match self.get(&url).await {
                Ok(response) => response,
                // Not "no anime of that name": the site did not answer.
                Err(error) if page == 1 => return Err(error),
                Err(_) => break,
            };
            let document = Html::parse_document(&response.body);
            let item_selector = Selector::parse(".flw-item").unwrap();
            let title_selector = Selector::parse("h3.film-name a").unwrap();
            let image_selector = Selector::parse("img.film-poster-img").unwrap();
            let mut fresh = 0;
            for item in document.select(&item_selector) {
                let Some(link) = item.select(&title_selector).next() else {
                    continue;
                };
                let href = link
                    .value()
                    .attr("href")
                    .map(str::trim)
                    .filter(|value| !value.is_empty());
                let Some(href) = href else {
                    continue;
                };
                let title = link
                    .value()
                    .attr("title")
                    .map(str::trim)
                    .filter(|value| !value.is_empty())
                    .map(str::to_string)
                    .unwrap_or_else(|| link.text().collect::<String>().trim().to_string());
                if title.is_empty() {
                    continue;
                }
                let url = self.absolute(href);
                if !seen.insert(url.clone()) {
                    continue;
                }
                let image = item
                    .select(&image_selector)
                    .next()
                    .and_then(|image| image.value().attr("src"))
                    .unwrap_or("")
                    .to_string();
                results.push(SearchResult {
                    title,
                    url,
                    image,
                    genres: Vec::new(),
                    seasons: Vec::new(),
                });
                fresh += 1;
            }
            if fresh == 0 {
                break;
            }
        }
        Ok(results)
    }

    pub async fn popular(&self, limit: usize) -> Result<Vec<SearchResult>> {
        let url = format!("{}/most-popular", self.origin);
        let response = self.get(&url).await?;
        let document = Html::parse_document(&response.body);
        let item_selector = Selector::parse(".flw-item").unwrap();
        let title_selector = Selector::parse("h3.film-name a").unwrap();
        let image_selector = Selector::parse("img.film-poster-img").unwrap();
        let mut results = Vec::new();
        for item in document.select(&item_selector) {
            if results.len() >= limit {
                break;
            }
            let Some(link) = item.select(&title_selector).next() else {
                continue;
            };
            let Some(href) = link.value().attr("href").filter(|value| !value.trim().is_empty()) else {
                continue;
            };
            let title = link
                .value()
                .attr("title")
                .map(str::trim)
                .filter(|value| !value.is_empty())
                .map(str::to_string)
                .unwrap_or_else(|| link.text().collect::<String>().trim().to_string());
            if title.is_empty() {
                continue;
            }
            let image = item
                .select(&image_selector)
                .next()
                .and_then(|image| image.value().attr("src"))
                .unwrap_or("")
                .to_string();
            results.push(SearchResult {
                title,
                url: self.absolute(href),
                image,
                genres: Vec::new(),
                seasons: Vec::new(),
            });
        }
        Ok(results)
    }

    fn show_id(url: &str) -> Option<String> {
        let path = url.trim_end_matches('/');
        let re = Regex::new(r"-(\d+)$").unwrap();
        re.captures(path)
            .and_then(|cap| cap.get(1))
            .map(|value| value.as_str().to_string())
    }

    pub async fn show(&self, url: &str) -> Result<HiAnimeShow> {
        let url = self.absolute(url);
        let page = self.get(&url).await?;
        let document = Html::parse_document(&page.body);

        let title_selector = Selector::parse(".film-name").unwrap();
        let title = document
            .select(&title_selector)
            .next()
            .map(|element| element.text().collect::<String>().trim().to_string())
            .or_else(|| {
                Selector::parse("meta[property='og:title']")
                    .ok()
                    .and_then(|selector| document.select(&selector).next())
                    .and_then(|element| element.value().attr("content").map(str::to_string))
            })
            .unwrap_or_default();
        let image_selector = Selector::parse(".film-poster img.film-poster-img").unwrap();
        let image = document
            .select(&image_selector)
            .next()
            .and_then(|element| element.value().attr("src"))
            .unwrap_or("")
            .to_string();
        let synopsis_selector = Selector::parse(".film-description .text").unwrap();
        let synopsis = document
            .select(&synopsis_selector)
            .next()
            .map(|element| element.text().collect::<String>().trim().to_string())
            .unwrap_or_default();

        let dubbed = dubbed_count(&document);
        let mut metadata = MediaMetadata {
            synopsis,
            languages: ["SUB", "DUB"]
                .into_iter()
                .filter(|language| *language == "SUB" || dubbed != Some(0))
                .map(str::to_string)
                .collect(),
            ..Default::default()
        };
        let item_selector = Selector::parse(".anisc-info .item").unwrap();
        let head_selector = Selector::parse(".item-head").unwrap();
        let name_selector = Selector::parse(".name").unwrap();
        for item in document.select(&item_selector) {
            let head = item
                .select(&head_selector)
                .next()
                .map(|element| element.text().collect::<String>().trim().to_lowercase())
                .unwrap_or_default();
            let value = item
                .select(&name_selector)
                .next()
                .map(|element| element.text().collect::<String>().trim().to_string())
                .unwrap_or_default();
            if head.contains("japanese") && !value.is_empty() {
                metadata.original_title = value.clone();
            } else if head.contains("aired") {
                // "Sep 29, 2023 to Mar 22, 2024": the day is not the year.
                let year = value
                    .split(|character: char| !character.is_ascii_digit())
                    .find(|digits| digits.len() == 4);
                if let (Some(year), true) = (year, metadata.year.is_empty()) {
                    metadata.year = year.to_string();
                }
            } else if head.contains("duration") {
                metadata.runtime = value;
            } else if head.contains("status") {
                metadata.status = value;
            } else if head.contains("score") {
                metadata.rating = value;
            } else if head.contains("genres") {
                let genres: Vec<String> = item
                    .select(&Selector::parse("a").unwrap())
                    .map(|link| link.text().collect::<String>().trim().to_string())
                    .filter(|genre| !genre.is_empty())
                    .collect();
                if metadata.genres.is_empty() {
                    metadata.genres = genres;
                }
            }
        }

        let episodes = self
            .episodes(Self::show_id(&url).as_deref())
            .await
            .unwrap_or_default();
        Ok(HiAnimeShow {
            dubbed: dubbed.unwrap_or(usize::MAX).min(episodes.len()),
            title,
            image,
            metadata,
            episodes,
        })
    }

    async fn episodes(&self, id: Option<&str>) -> Result<Vec<EpisodeAccess>> {
        let Some(id) = id else {
            return Ok(Vec::new());
        };
        let url = format!("{}/api/theme/episode/list/{id}", self.origin);
        let response = self.get(&url).await?;
        let value: Value = serde_json::from_str(&response.body)
            .map_err(|error| Error::Parse(format!("HiAnime episode list: {error}")))?;
        let html = value.get("html").and_then(Value::as_str).unwrap_or("");
        let regex = Regex::new(r#"data-number="(\d+)"[^>]*data-id="(\d+)""#).unwrap();
        let mut episodes: Vec<(u32, String)> = regex
            .captures_iter(html)
            .filter_map(|cap| {
                Some((
                    cap.get(1)?.as_str().parse::<u32>().ok()?,
                    cap.get(2)?.as_str().to_string(),
                ))
            })
            .collect();
        episodes.sort_by_key(|(number, _)| *number);
        Ok(episodes
            .into_iter()
            .map(|(number, episode_id)| EpisodeAccess {
                title: format!("Episode {number}"),
                url: episode_id,
            })
            .collect())
    }

    pub async fn episode_players(&self, episode_id: &str) -> Result<Vec<Player>> {
        self.episode_players_in(episode_id, &["sub", "dub"]).await
    }

    /// Only the wanted versions ("sub", "dub"), each with all its servers.
    pub async fn episode_players_in(
        &self,
        episode_id: &str,
        versions: &[&str],
    ) -> Result<Vec<Player>> {
        let url = format!(
            "{}/api/theme/episode/servers?episodeId={episode_id}",
            self.origin
        );
        let response = self.get(&url).await?;
        let value: Value = serde_json::from_str(&response.body)
            .map_err(|error| Error::Parse(format!("HiAnime servers: {error}")))?;
        let html = value.get("html").and_then(Value::as_str).unwrap_or("");
        let engine = base64::engine::general_purpose::STANDARD;
        let xor_key = b"otaku-embed-v1";
        let mut players = Vec::new();
        for &language in versions {
            for server in ["ZokoAnime", "HD-1"] {
                let pattern = format!(
                    r#"data-type="{}"[^>]*data-server-name="{}"[^>]*data-hash="([^"]*)""#,
                    language,
                    regex::escape(server)
                );
                let Ok(regex) = Regex::new(&pattern) else {
                    continue;
                };
                let Some(hash) = regex
                    .captures(html)
                    .and_then(|cap| cap.get(1))
                    .map(|value| value.as_str())
                else {
                    continue;
                };
                let Ok(embed_bytes) = engine.decode(hash) else {
                    continue;
                };
                let Ok(embed) = String::from_utf8(embed_bytes) else {
                    continue;
                };
                let host = url::Url::parse(&embed)
                    .ok()
                    .and_then(|url| url.host_str().map(str::to_string));
                let Some(host) = host else {
                    continue;
                };
                let referer = format!("https://{host}/");
                let origin = format!("https://{host}");
                let Ok(embed_page) = self
                    .get_headers(&embed, &[("Referer", &referer), ("Origin", &origin)])
                    .await
                else {
                    continue;
                };
                let p_regex = Regex::new(r#"window\.__P="([^"]*)""#).unwrap();
                let Some(payload) = p_regex
                    .captures(&embed_page.body)
                    .and_then(|cap| cap.get(1))
                    .map(|value| value.as_str())
                else {
                    continue;
                };
                let Ok(raw) = engine.decode(payload) else {
                    continue;
                };
                let decoded: Vec<u8> = raw
                    .iter()
                    .enumerate()
                    .map(|(index, byte)| byte ^ xor_key[index % xor_key.len()])
                    .collect();
                let Ok(json) = serde_json::from_str::<Value>(&String::from_utf8_lossy(&decoded)) else {
                    continue;
                };
                let Some(stream_url) = json.get("src").and_then(Value::as_str) else {
                    continue;
                };
                if stream_url.is_empty()
                    || players.iter().any(|player: &Player| player.url == stream_url)
                {
                    continue;
                }
                players.push(Player {
                    name: format!("HiAnime {} - {}", language.to_uppercase(), server),
                    url: stream_url.to_string(),
                    language: language.to_uppercase(),
                    headers: vec![
                        ("Referer".to_string(), referer.clone()),
                        ("Origin".to_string(), origin.clone()),
                    ],
                    slot: None,
                });
            }
        }
        if players.is_empty() {
            return Err(Error::Unsupported(format!(
                "HiAnime: aucun lecteur pour l'épisode {episode_id}"
            )));
        }
        Ok(players)
    }
}
/// Number of dubbed episodes told by the page of a show. None when the page
/// tells nothing at all.
fn dubbed_count(document: &Html) -> Option<usize> {
    let stats = Selector::parse(".film-stats").unwrap();
    // The first one is the show; the others are suggestions.
    let stats = document.select(&stats).next()?;
    let count = |name: &str| {
        let selector = Selector::parse(name).unwrap();
        let text = stats.select(&selector).next()?.text().collect::<String>();
        text.trim().parse::<usize>().ok()
    };
    let dubbed = count(".tick-dub");
    dubbed.or(count(".tick-sub").map(|_| 0))
}

#[cfg(test)]
mod version_tests {
    use super::*;

    #[test]
    fn the_page_tells_how_many_episodes_are_dubbed() {
        let page = |ticks: &str| {
            Html::parse_document(&format!(
                r#"<div class="film-stats"><div class="tick">{ticks}</div></div>
                <div class="film-stats"><div class="tick-item tick-dub">99</div></div>"#
            ))
        };
        let sub = r#"<div class="tick-item tick-sub"><i class="fas"></i> 12 </div>"#;
        let dub = r#"<div class="tick-item tick-dub"><i class="fas"></i> 8 </div>"#;
        assert_eq!(dubbed_count(&page(&format!("{sub}{dub}"))), Some(8));
        assert_eq!(dubbed_count(&page(sub)), Some(0));
        assert_eq!(dubbed_count(&page("")), None);
    }
}


#[cfg(test)]
mod tests {
    use super::*;
    use freeflix_http::HttpError;

    struct Down;

    #[async_trait::async_trait]
    impl HttpClient for Down {
        async fn get(&self, _url: &str) -> std::result::Result<HttpResponse, HttpError> {
            Err(HttpError::Request("no route".into()))
        }

        async fn get_with_headers(
            &self,
            url: &str,
            _headers: &[(&str, &str)],
        ) -> std::result::Result<HttpResponse, HttpError> {
            self.get(url).await
        }

        async fn post_json(
            &self,
            url: &str,
            _headers: &[(&str, &str)],
            _body: &str,
        ) -> std::result::Result<HttpResponse, HttpError> {
            self.get(url).await
        }
    }

    #[tokio::test]
    async fn a_site_that_does_not_answer_is_not_an_empty_result() {
        let source = HiAnime::new(Arc::new(Down), "https://hianime.test");
        assert!(source.search("naruto").await.is_err());
        assert!(source.search("  ").await.unwrap().is_empty());
    }
}
