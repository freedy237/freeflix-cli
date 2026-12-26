//! Player resolver (host extractors) for the FreeFlix Rust core.
//!
//! Port of the Python `player.py` extractors used by French-Stream and
//! Coflix: the Dean-Edwards packer, fsvid/vidzy (packed + base64/XOR), uqload,
//! voe/lulustream, xtremestream, vidoza, DoodStream and the generic
//! "packed page → m3u8" extractor. Filemoon is intentionally unsupported
//! upstream (its playback API answers 405).

use std::sync::Arc;

use base64::Engine as _;
use freeflix_core::{Error, ResolvedStream, Result};
use freeflix_http::HttpClient;
use regex::Regex;
use serde_json::Value;
use url::Url;

const UNPACK_TOKEN: &str = "0123456789abcdefghijklmnopqrstuvwxyzABCDEFGHIJKLMNOPQRSTUVWXYZ";
const UNPACK_RE: &str =
    r#"(?s)eval\(function\(p,a,c,k,e,d\).*?\}\('(.*?)',(\d+),(\d+),'(.*?)'\.split\('\|'\)"#;

const EMBED_DEAD_MARKERS: &[&str] = &[
    "file was locked by administrator",
    "file was deleted",
    "file expired",
    "file is no longer available",
    "file not found",
    "the file you are looking for",
    "video was removed",
    "video not found",
    "this video has been removed",
    "can't find the video",
    "we can't find the video",
];

const DECOY_STREAM_MARKERS: &[&str] = &["/troll/", "/fake/", "/decoy/", "/notfound/", "/error/"];

const VIDEO_EXTS: &[&str] = &[
    ".mp4", ".m4v", ".webm", ".mkv", ".avi", ".mov", ".flv", ".ts", ".m4s",
];

const VOE_HOSTS: &[&str] = &[
    "claireguessthousand",
    "derricknationtop",
    "jeremyparticipantanything",
    "megankiddifference",
    "teresapoliticallearn",
    "shannoncoldalready",
    "susanexpectcare",
    "ashleyhardat",
    "shanelocaldog",
];

const DOOD_HOSTS: &[&str] = &[
    "dood",
    "doods",
    "doodstream",
    "playmogo",
    "d0000d",
    "d000d",
    "do0od",
];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PlayerKind {
    Fsvid,
    Xtremestream,
    Uqload,
    Voe,
    Vidoza,
    Dood,
    Vidmoly,
    Moviez,
    Vidara,
    /// Any other host: try the generic packed-page extractor.
    Generic,
}

/// The player types we know how to resolve so far.
pub fn kind_for_host(host: &str) -> PlayerKind {
    let host = host.to_lowercase();
    if host_matches(&host, "fsvid") || host_matches(&host, "vidzy") {
        PlayerKind::Fsvid
    } else if host_matches(&host, "xtremestream") {
        PlayerKind::Xtremestream
    } else if host_matches(&host, "uqload") {
        PlayerKind::Uqload
    } else if host_matches(&host, "voe")
        || host_matches(&host, "luluvdo")
        || host_matches(&host, "lulust")
        || host_matches(&host, "lulustream")
        || VOE_HOSTS.iter().any(|key| host_matches(&host, key))
    {
        PlayerKind::Voe
    } else if host_matches(&host, "vidoza") {
        PlayerKind::Vidoza
    } else if DOOD_HOSTS.iter().any(|key| host_matches(&host, key)) {
        PlayerKind::Dood
    } else if host_matches(&host, "vidmoly") {
        PlayerKind::Vidmoly
    } else if host_matches(&host, "moviez") {
        PlayerKind::Moviez
    } else if host_matches(&host, "vidara") {
        PlayerKind::Vidara
    } else {
        PlayerKind::Generic
    }
}

fn host_matches(host: &str, key: &str) -> bool {
    host == key
        || host.split('.').any(|label| label == key)
        || host.starts_with(&format!("{key}."))
        || host.ends_with(&format!(".{key}"))
}

pub struct PlayerResolver {
    http: Arc<dyn HttpClient>,
}

impl PlayerResolver {
    pub fn new(http: Arc<dyn HttpClient>) -> Self {
        Self { http }
    }

    /// Resolve a player URL into a playable stream.
    ///
    /// Direct `.m3u8`/`.mp4` URLs are returned as-is; known embed hosts use a
    /// dedicated extractor; everything else tries the generic packed-page
    /// extractor.
    pub async fn resolve(&self, url: &str, headers: &[(String, String)]) -> Result<ResolvedStream> {
        let mut current_url = url.to_string();
        let current_headers = headers.to_vec();
        for _ in 0..4 {
            if looks_like_stream(&current_url) {
                return Ok(ResolvedStream {
                    url: current_url,
                    headers: current_headers,
                });
            }
            let parsed = Url::parse(&current_url).map_err(|e| Error::Parse(e.to_string()))?;
            let host = parsed
                .host_str()
                .ok_or_else(|| Error::Parse("player URL has no host".to_string()))?
                .to_lowercase();
            let explicit = kind_for_host(&host);

            // French-Stream often routes through its kokoflix proxy. Follow
            // the redirect to the REAL mirror, then dispatch on that host.
            if host_matches(&host, "kokoflix") || parsed.path().ends_with("_go.php") {
                let response = self.fetch(&current_url, &current_headers).await?;
                let final_url = response.final_url.trim().to_string();
                if final_url.is_empty()
                    || final_url == current_url
                    || final_url.to_ascii_lowercase().contains("kokoflix")
                {
                    return Err(Error::Unsupported(
                        "kokoflix n'a pas redirigé vers un lecteur supporté".to_string(),
                    ));
                }
                current_url = final_url;
                continue;
            }

            // Voe rotates through throwaway hosts; an unknown `/e/<id>` URL
            // is worth trying as Voe, with the generic extractor as fallback.
            let kind = if explicit == PlayerKind::Generic && parsed.path().starts_with("/e/") {
                PlayerKind::Voe
            } else {
                explicit
            };
            let result = match kind {
                PlayerKind::Fsvid => self.resolve_fsvid(&current_url, &parsed, &current_headers).await,
                PlayerKind::Xtremestream => xtremestream_stream(&current_url, &parsed, &current_headers),
                PlayerKind::Uqload => self.resolve_uqload(&current_url, &parsed, &current_headers).await,
                PlayerKind::Voe => self.resolve_voe(&current_url, &parsed, &current_headers).await,
                PlayerKind::Vidoza => self.resolve_vidoza(&current_url, &parsed, &current_headers).await,
                PlayerKind::Dood => self.resolve_dood(&current_url, &parsed, &current_headers).await,
                PlayerKind::Vidmoly => self.resolve_vidmoly(&current_url, &current_headers).await,
                PlayerKind::Moviez => self.resolve_moviez(&current_url, &parsed, &current_headers).await,
                PlayerKind::Vidara => self.resolve_vidara(&current_url, &parsed).await,
                PlayerKind::Generic => self.resolve_generic(&current_url, &current_headers).await,
            };
            if result.is_err() && explicit == PlayerKind::Generic && kind == PlayerKind::Voe {
                let result = self.resolve_generic(&current_url, &current_headers).await;
                // Vidara too has mirrors with throwaway names.
                return match result {
                    Err(error) => self.resolve_vidara(&current_url, &parsed).await.map_err(|_| error),
                    found => found,
                };
            }
            return result;
        }
        Err(Error::Unsupported(
            "trop de redirections de lecteur".to_string(),
        ))
    }

    async fn resolve_vidmoly(
        &self,
        url: &str,
        headers: &[(String, String)],
    ) -> Result<ResolvedStream> {
        // Vidmoly serves its transitional page to iframe-like requests and
        // rejects a source Referer; mirror the browser iframe headers.
        let mut h: Vec<(String, String)> = headers
            .iter()
            .filter(|(name, _)| {
                !name.eq_ignore_ascii_case("Referer") && !name.eq_ignore_ascii_case("Origin")
            })
            .cloned()
            .collect();
        for (name, value) in [
            ("Sec-Fetch-Dest", "iframe"),
            ("Sec-Fetch-Mode", "navigate"),
            ("Sec-Fetch-Site", "cross-site"),
            ("Upgrade-Insecure-Requests", "1"),
        ] {
            h.push((name.to_string(), value.to_string()));
        }
        self.resolve_generic(url, &h).await
    }

    /// The page holds a short-lived ticket, exchanged for the stream.
    async fn resolve_moviez(
        &self,
        url: &str,
        parsed: &Url,
        headers: &[(String, String)],
    ) -> Result<ResolvedStream> {
        let page = self.fetch(url, headers).await?;
        let ticket = moviez_ticket(&page.body)
            .ok_or_else(|| Error::Unsupported("no moviez ticket found".to_string()))?;
        let origin = parsed.origin().ascii_serialization();
        let answer = self
            .http
            .post_json(
                &format!("{origin}/api/v2/stream"),
                &[
                    ("Content-Type", "application/json"),
                    ("Origin", &origin),
                    ("Referer", url),
                ],
                &serde_json::json!({ "t": ticket }).to_string(),
            )
            .await
            .map_err(|error| Error::Http(error.to_string()))?;
        let link = serde_json::from_str::<Value>(&answer.body)
            .ok()
            .and_then(|data| data["hls"].as_str().map(str::to_string))
            .filter(|link| link.starts_with("http"))
            .ok_or_else(|| Error::Unsupported("no moviez stream found".to_string()))?;
        Ok(ResolvedStream {
            url: link,
            headers: vec![
                ("Referer".to_string(), format!("{origin}/")),
                ("Origin".to_string(), origin),
            ],
        })
    }

    /// The page asks its own API for the stream of the file it is named after.
    async fn resolve_vidara(&self, url: &str, parsed: &Url) -> Result<ResolvedStream> {
        let missing = || Error::Unsupported("no vidara stream found".to_string());
        let code = parsed
            .path_segments()
            .and_then(|mut parts| parts.rfind(|part| !part.is_empty()))
            .ok_or_else(missing)?;
        let origin = parsed.origin().ascii_serialization();
        let answer = self
            .http
            .post_json(
                &format!("{origin}/api/stream"),
                &[
                    ("Content-Type", "application/json"),
                    ("Origin", &origin),
                    ("Referer", url),
                ],
                &serde_json::json!({ "filecode": code, "device": "web" }).to_string(),
            )
            .await
            .map_err(|error| Error::Http(error.to_string()))?;
        let link = vidara_stream(&answer.body).ok_or_else(missing)?;
        Ok(ResolvedStream {
            url: link,
            headers: vec![
                ("Referer".to_string(), format!("{origin}/")),
                ("Origin".to_string(), origin),
            ],
        })
    }

    async fn fetch(
        &self,
        url: &str,
        headers: &[(String, String)],
    ) -> Result<freeflix_http::HttpResponse> {
        let pairs: Vec<(&str, &str)> = headers
            .iter()
            .map(|(name, value)| (name.as_str(), value.as_str()))
            .collect();
        let resp = self
            .http
            .get_with_headers(url, &pairs)
            .await
            .map_err(|e| Error::Http(e.to_string()))?;
        if resp.status != 200 {
            return Err(Error::Status {
                status: resp.status,
                url: resp.final_url,
            });
        }
        Ok(resp)
    }

    async fn resolve_uqload(
        &self,
        url: &str,
        parsed: &Url,
        headers: &[(String, String)],
    ) -> Result<ResolvedStream> {
        let host = parsed.host_str().unwrap_or("uqload.vc").to_lowercase();
        let mut page_headers: Vec<(String, String)> = headers
            .iter()
            .filter(|(key, _)| {
                !key.eq_ignore_ascii_case("Referer") && !key.eq_ignore_ascii_case("Origin")
            })
            .cloned()
            .collect();
        if let Some(referer) = header_value(headers, "Referer") {
            if !referer.contains(&host) {
                page_headers.push(("Referer".to_string(), referer.to_string()));
            }
        }
        for candidate in uqload_page_candidates(url) {
            let Ok(resp) = self.fetch(&candidate, &page_headers).await else {
                continue;
            };
            if embed_is_placeholder(&resp.body) || !uqload_looks_like_player(&resp.body) {
                continue;
            }
            let Some(link) = uqload_stream_from_page(&resp.body) else {
                continue;
            };
            let stream_headers = vec![
                ("Referer".to_string(), format!("https://{host}/")),
                ("Origin".to_string(), format!("https://{host}")),
            ];
            return Ok(ResolvedStream {
                url: link,
                headers: stream_headers,
            });
        }
        Err(Error::Unsupported("no uqload stream found".to_string()))
    }

    async fn resolve_voe(
        &self,
        url: &str,
        parsed: &Url,
        headers: &[(String, String)],
    ) -> Result<ResolvedStream> {
        let host = parsed.host_str().unwrap_or("voe.sx").to_lowercase();
        let mut h = headers.to_vec();
        if header_value(&h, "Referer").is_none() {
            h.push(("Referer".to_string(), format!("https://{host}/")));
        }
        let resp = self.fetch(url, &h).await?;
        if embed_is_placeholder(&resp.body) {
            return Err(Error::Unsupported("dead/locked voe embed".to_string()));
        }
        let mut body = resp.body;
        if let Some(next) = voe_redirect(&body) {
            h = upsert(&h, "Referer", url.to_string());
            let resp = self.fetch(&next, &h).await?;
            if embed_is_placeholder(&resp.body) {
                return Err(Error::Unsupported("dead/locked voe embed".to_string()));
            }
            body = resp.body;
        }
        let link = voe_stream_from_body(&body)
            .ok_or_else(|| Error::Unsupported("no voe stream found".to_string()))?;
        Ok(ResolvedStream {
            url: link,
            headers: h,
        })
    }

    async fn resolve_vidoza(
        &self,
        url: &str,
        parsed: &Url,
        headers: &[(String, String)],
    ) -> Result<ResolvedStream> {
        let resp = self.fetch(url, headers).await?;
        if embed_is_placeholder(&resp.body) {
            return Err(Error::Unsupported("dead/locked vidoza embed".to_string()));
        }
        let link = vidoza_source(&resp.body)
            .ok_or_else(|| Error::Unsupported("no vidoza source found".to_string()))?;
        let link = if link.starts_with("http") {
            link
        } else {
            parsed
                .join(&link)
                .map(|joined| joined.to_string())
                .unwrap_or(link)
        };
        Ok(ResolvedStream {
            url: link,
            headers: headers.to_vec(),
        })
    }

    async fn resolve_dood(
        &self,
        url: &str,
        parsed: &Url,
        headers: &[(String, String)],
    ) -> Result<ResolvedStream> {
        let host = parsed.host_str().unwrap_or("dood").to_lowercase();
        let mut h = headers.to_vec();
        h = upsert(&h, "Referer", format!("https://{host}/"));
        h = remove_header(&h, "Origin");
        let resp = self.fetch(url, &h).await?;
        if embed_is_placeholder(&resp.body) {
            return Err(Error::Unsupported("dead/locked dood embed".to_string()));
        }
        let body = resp.body;
        let token_path = Regex::new(r#"/pass_md5/[^"'\s]*"#)
            .unwrap()
            .find(&body)
            .map(|m| m.as_str().to_string())
            .ok_or_else(|| Error::Unsupported("no dood pass_md5 path".to_string()))?;
        let mut h2 = h.clone();
        h2 = upsert(&h2, "X-Requested-With", "XMLHttpRequest".to_string());
        let api = format!("https://{host}{token_path}");
        let resp2 = self.fetch(&api, &h2).await?;
        let mut link = resp2.body.trim().to_string();
        if !link.starts_with("http") {
            return Err(Error::Unsupported(
                "dood did not return a playable link".to_string(),
            ));
        }
        if !Regex::new(r"\.mp4($|\?)").unwrap().is_match(&link) {
            let token = Regex::new(r#"[?&]token=([^&"'\s]+)"#)
                .unwrap()
                .captures(&body)
                .or_else(|| {
                    Regex::new(r#"token["']?\s*[:=]\s*["']([^"']+)["']"#)
                        .unwrap()
                        .captures(&body)
                })
                .and_then(|cap| cap.get(1))
                .map(|m| m.as_str().to_string())
                .unwrap_or_default();
            link.push_str(&random_suffix());
            link.push_str("?token=");
            link.push_str(&token);
        }
        let stream_headers = vec![
            ("Referer".to_string(), format!("https://{host}/")),
            ("Origin".to_string(), format!("https://{host}")),
        ];
        Ok(ResolvedStream {
            url: link,
            headers: stream_headers,
        })
    }

    async fn resolve_fsvid(
        &self,
        url: &str,
        parsed: &Url,
        headers: &[(String, String)],
    ) -> Result<ResolvedStream> {
        let host = parsed.host_str().unwrap_or("fsvid.lol").to_lowercase();
        let origin = format!("{}://{}", parsed.scheme(), host);
        let mut h = upsert(headers, "Referer", format!("{origin}/"));
        h = upsert(&h, "Origin", origin.clone());
        if host_matches(&host, "fsvid") {
            h = upsert(&h, "Cookie", "fsv_pe=1".to_string());
        }
        let resp = self.fetch(url, &h).await?;
        if embed_is_placeholder(&resp.body) {
            return Err(Error::Unsupported("dead/locked fsvid embed".to_string()));
        }
        let candidates = fsvid_candidates(&resp.body, &host);
        let url = candidates
            .into_iter()
            .next()
            .ok_or_else(|| Error::Unsupported("no fsvid stream found".to_string()))?;
        Ok(ResolvedStream { url, headers: h })
    }

    async fn resolve_generic(
        &self,
        url: &str,
        headers: &[(String, String)],
    ) -> Result<ResolvedStream> {
        let resp = self.fetch(url, headers).await?;
        // The playlist itself, at an address that does not say so: VixSrc.
        if resp.body.trim_start_matches('\u{feff}').starts_with("#EXTM3U") {
            return Ok(ResolvedStream {
                url: url.to_string(),
                headers: headers.to_vec(),
            });
        }
        if embed_is_placeholder(&resp.body) {
            return Err(Error::Unsupported("dead/locked embed".to_string()));
        }
        if let Some(link) = extract_media_from_body(&resp.body) {
            return Ok(ResolvedStream {
                url: link,
                headers: headers.to_vec(),
            });
        }
        // One level of nested iframe is common on newer embeds. Follow it
        // once, with the outer page as Referer, and look for media there.
        if let Some(iframe) = extract_iframe_src(&resp.body) {
            let iframe_url = Url::parse(url)
                .ok()
                .and_then(|base| base.join(&iframe).ok())
                .map(|value| value.to_string())
                .unwrap_or(iframe);
            if !iframe_url.starts_with("http") {
                return Err(Error::Unsupported("iframe non HTTP".to_string()));
            }
            let mut inner_headers = headers.to_vec();
            inner_headers = upsert(&inner_headers, "Referer", url.to_string());
            let inner = self.fetch(&iframe_url, &inner_headers).await?;
            if embed_is_placeholder(&inner.body) {
                return Err(Error::Unsupported("dead/locked iframe embed".to_string()));
            }
            if let Some(link) = extract_media_from_body(&inner.body) {
                return Ok(ResolvedStream {
                    url: link,
                    headers: inner_headers,
                });
            }
        }
        Err(Error::Unsupported("no stream found in embed".to_string()))
    }
}

fn upsert(headers: &[(String, String)], name: &str, value: String) -> Vec<(String, String)> {
    let mut out: Vec<(String, String)> = headers
        .iter()
        .filter(|(key, _)| !key.eq_ignore_ascii_case(name))
        .cloned()
        .collect();
    out.push((name.to_string(), value));
    out
}

fn remove_header(headers: &[(String, String)], name: &str) -> Vec<(String, String)> {
    headers
        .iter()
        .filter(|(key, _)| !key.eq_ignore_ascii_case(name))
        .cloned()
        .collect()
}

fn header_value<'a>(headers: &'a [(String, String)], name: &str) -> Option<&'a str> {
    headers
        .iter()
        .find(|(key, _)| key.eq_ignore_ascii_case(name))
        .map(|(_, value)| value.as_str())
}

// ── Extractor helpers ────────────────────────────────────────────────

fn looks_like_stream(link: &str) -> bool {
    let low = link.split('?').next().unwrap_or("").to_lowercase();
    // Some hosts call their playlist "master.txt".
    low.ends_with(".m3u8") || low.ends_with("/master.txt") || VIDEO_EXTS.iter().any(|ext| low.ends_with(ext))
}

fn embed_is_placeholder(body: &str) -> bool {
    let low = body.to_lowercase();
    EMBED_DEAD_MARKERS.iter().any(|marker| low.contains(marker))
}

fn is_decoy_stream(link: &str) -> bool {
    let low = link.to_lowercase();
    DECOY_STREAM_MARKERS
        .iter()
        .any(|marker| low.contains(marker))
}

fn extract_scripts(body: &str) -> String {
    let re = Regex::new(r"(?s)<script[^>]*>(.*?)</script>").unwrap();
    let chunks: Vec<String> = re
        .captures_iter(body)
        .filter_map(|cap| cap.get(1).map(|m| m.as_str().to_string()))
        .collect();
    if chunks.is_empty() {
        body.to_string()
    } else {
        chunks.join("\n")
    }
}

/// JS strings escape forward slashes (`SRC="https:\/\/host\/path"`). The
/// loop also collapses JSON-doubled backslashes (`https:\\/\\/...`).
fn unescape_js_urls(text: &str) -> String {
    let mut out = text.to_string();
    while out.contains("\\/") {
        out = out.replace("\\/", "/");
    }
    out
}

fn extract_hls_url(text: &str) -> Option<String> {
    // The vidzy (and some fsvid) players embed the stream URL inside a JS
    // string, so every `/` is written `\/`. Normalise before matching.
    let decoded = unescape_js_urls(text);
    let text = decoded.as_str();
    let patterns = [
        r#"https?://[^"'\s\\]*master\.txt[^"'\s\\]*"#,
        r#"https?://[^"'\s\\]*master\.m3u8[^"'\s\\]*"#,
        r#"https?://[^"'\s\\]*\.m3u8[^"'\s\\]*"#,
    ];
    for pattern in patterns {
        if let Some(m) = Regex::new(pattern).unwrap().find(text) {
            return Some(m.as_str().to_string());
        }
    }
    None
}

fn extract_media_from_body(body: &str) -> Option<String> {
    let unpacked = unpack_dean_edwards(body);
    for text in [unpacked.as_str(), body] {
        if let Some(url) = extract_hls_url(text) {
            if !is_decoy_stream(&url) {
                return Some(url);
            }
        }
        for pattern in [
            r#"https?://[^"'\s\\]+\.mp4(?:\?[^"'\s\\]*)?"#,
            r#"https?://[^"'\s\\]+\.webm(?:\?[^"'\s\\]*)?"#,
            r#"https?://[^"'\s\\]+\.m4v(?:\?[^"'\s\\]*)?"#,
            r#"https?://[^"'\s\\]+\.mkv(?:\?[^"'\s\\]*)?"#,
        ] {
            if let Ok(regex) = Regex::new(pattern) {
                if let Some(found) = regex.find(text) {
                    let url = found.as_str().to_string();
                    if !is_decoy_stream(&url) && !embed_is_placeholder(&url) {
                        return Some(url);
                    }
                }
            }
        }
    }
    None
}

fn extract_iframe_src(body: &str) -> Option<String> {
    let regex = Regex::new(r#"(?is)<iframe[^>]+src=["']([^"']+)["']"#).ok()?;
    for capture in regex.captures_iter(body) {
        let src = capture.get(1)?.as_str().trim();
        if src.is_empty()
            || src.starts_with("about:")
            || src.starts_with("data:")
            || src.starts_with("javascript:")
        {
            continue;
        }
        return Some(src.to_string());
    }
    None
}

// ── Dean Edwards packer ──────────────────────────────────────────────

fn token_char(c: Option<char>) -> bool {
    matches!(c, Some(c) if c.is_ascii_alphanumeric() || c == '_')
}

fn encode_token(mut index: usize, base: usize) -> String {
    if index == 0 {
        return "0".to_string();
    }
    let mut out = String::new();
    let alphabet: Vec<char> = UNPACK_TOKEN.chars().collect();
    while index > 0 {
        out.insert(0, alphabet[index % base]);
        index /= base;
    }
    out
}

fn replace_token(text: &str, token: &str, value: &str) -> String {
    if token.is_empty() {
        return text.to_string();
    }
    let mut out = String::with_capacity(text.len());
    let mut i = 0;
    while i < text.len() {
        if text[i..].starts_with(token) {
            let prev = text[..i].chars().next_back();
            let next = text[i + token.len()..].chars().next();
            if !token_char(prev) && !token_char(next) {
                out.push_str(value);
                i += token.len();
                continue;
            }
        }
        let ch = text[i..].chars().next().unwrap();
        out.push(ch);
        i += ch.len_utf8();
    }
    out
}

/// Expand every `eval(function(p,a,c,k,e,d){…})` block (max 5 rounds).
pub fn unpack_dean_edwards(page: &str) -> String {
    let re = Regex::new(UNPACK_RE).unwrap();
    let mut out = page.to_string();
    for _ in 0..5 {
        let Some(cap) = re.captures(&out) else {
            break;
        };
        let whole = cap.get(0).unwrap();
        let mut payload = cap
            .get(1)
            .map(|m| m.as_str().to_string())
            .unwrap_or_default();
        payload = payload.replace("\\'", "'");
        let base = cap
            .get(2)
            .and_then(|m| m.as_str().parse::<usize>().ok())
            .unwrap_or(62);
        let words: Vec<String> = cap
            .get(4)
            .map(|m| m.as_str().split('|').map(str::to_string).collect())
            .unwrap_or_default();
        for index in (0..words.len()).rev() {
            if words[index].is_empty() {
                continue;
            }
            let token = encode_token(index, base);
            let value = words[index].replace('\\', "\\\\");
            payload = replace_token(&payload, &token, &value);
        }
        let start = whole.start();
        let end = whole.end();
        out = format!("{}{}{}", &out[..start], payload, &out[end..]);
    }
    out
}

// ── uqload / voe / vidoza / DoodStream helpers ───────────────────────

fn uqload_page_candidates(url: &str) -> Vec<String> {
    let url = url.trim();
    if url.is_empty() {
        return Vec::new();
    }
    let mut out: Vec<String> = Vec::new();
    let mut add = |candidate: String| {
        if !candidate.is_empty() && !out.contains(&candidate) {
            out.push(candidate);
        }
    };
    add(url.to_string());
    if url.contains("/embed-") {
        add(url.replacen("/embed-", "/", 1));
        return out;
    }
    let root_re = Regex::new(r"^(https?://[^/]+)/+(.*)$").unwrap();
    let Some(cap) = root_re.captures(url) else {
        return out;
    };
    let root = cap.get(1).map(|m| m.as_str()).unwrap_or("");
    let tail = cap
        .get(2)
        .map(|m| m.as_str())
        .unwrap_or("")
        .split(['?', '#'])
        .next()
        .unwrap_or("")
        .trim_matches('/');
    if Regex::new(r"^[A-Za-z0-9]+(?:\.html)?$")
        .unwrap()
        .is_match(tail)
    {
        let ident = tail.strip_suffix(".html").unwrap_or(tail);
        add(format!("{root}/embed-{ident}.html"));
    }
    if let Some(ident) = tail.strip_prefix("e/") {
        if !ident.is_empty() && ident.chars().all(|c| c.is_ascii_alphanumeric()) {
            add(format!("{root}/embed-{ident}.html"));
        }
    }
    out
}

fn uqload_looks_like_player(body: &str) -> bool {
    ["master.m3u8", "eval(function(p,a,c,k,e,d)", "urlset"]
        .iter()
        .any(|marker| body.contains(marker))
}

fn uqload_stream_from_page(body: &str) -> Option<String> {
    if body.is_empty() {
        return None;
    }
    let unpacked = unpack_dean_edwards(body);
    let haystack = format!("{unpacked}\n{body}");
    let patterns = [
        r#"file:\s*"([^"]+\.(?:m3u8|mp4)[^"]*)"#,
        r#"sources:\s*\[\s*"([^"]+)"#,
        r#"https?://[^\s"']+\.m3u8[^\s"']*"#,
        r#"https?://[^\s"']+\.mp4[^\s"']*"#,
    ];
    for pattern in patterns {
        if let Some(cap) = Regex::new(pattern).unwrap().captures(&haystack) {
            if let Some(m) = cap.get(1) {
                return Some(m.as_str().to_string());
            }
            return Some(cap.get(0).unwrap().as_str().to_string());
        }
    }
    None
}

fn voe_rot13(input: &str) -> String {
    input
        .chars()
        .map(|c| match c {
            'A'..='Z' => char::from(b'A' + (c as u8 - b'A' + 13) % 26),
            'a'..='z' => char::from(b'a' + (c as u8 - b'a' + 13) % 26),
            other => other,
        })
        .collect()
}

fn b64_padded_decode(value: &str) -> Option<Vec<u8>> {
    // Python's b64decode (validate=False) ignores every non-alphabet
    // character; the Voe JSON script is wrapped in `["..."]` and can be
    // pretty-printed. Keep only the base64 alphabet.
    let cleaned: String = value
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || matches!(c, '+' | '/' | '='))
        .collect();
    let pad = (4 - cleaned.len() % 4) % 4;
    let padded = format!("{}{}", cleaned, "=".repeat(pad));
    base64::engine::general_purpose::STANDARD
        .decode(padded.as_bytes())
        .ok()
}

fn voe_decode_config(text: &str) -> Option<String> {
    let mut s = voe_rot13(text.trim());
    for marker in ["@$", "^^", "~@", "%?", "*~", "!!", "#&"] {
        s = s.replace(marker, "_");
    }
    s = s.replace('_', "");
    let step1 = b64_padded_decode(&s)?;
    let mut step2: Vec<u8> = step1
        .iter()
        .map(|b| b.checked_sub(3))
        .collect::<Option<Vec<u8>>>()?;
    step2.reverse();
    let step3 = String::from_utf8_lossy(&step2).to_string();
    let step4 = b64_padded_decode(&step3)?;
    Some(String::from_utf8_lossy(&step4).to_string())
}

fn voe_stream_from_config(text: &str) -> Option<String> {
    let value: Value = serde_json::from_str(text).ok()?;
    let items: Vec<&Value> = match &value {
        Value::Array(items) => items.iter().collect(),
        other => vec![other],
    };
    for item in items {
        if let Some(sources) = item.get("sources").and_then(Value::as_array) {
            for source in sources {
                if let Some(file) = source.get("file").and_then(Value::as_str) {
                    if file.starts_with("http") {
                        return Some(file.to_string());
                    }
                }
            }
        }
        for key in ["source", "file", "url", "src"] {
            if let Some(file) = item.get(key).and_then(Value::as_str) {
                if file.starts_with("http") {
                    return Some(file.to_string());
                }
            }
        }
        if let Some(fallback) = item.get("fallback").and_then(Value::as_array) {
            for entry in fallback {
                if let Some(file) = entry.get("file").and_then(Value::as_str) {
                    if file.starts_with("http") {
                        return Some(file.to_string());
                    }
                }
            }
        }
    }
    None
}

fn vidara_stream(body: &str) -> Option<String> {
    serde_json::from_str::<Value>(body)
        .ok()?["streaming_url"]
        .as_str()
        .filter(|link| link.starts_with("http"))
        .map(str::to_string)
}

fn moviez_ticket(body: &str) -> Option<String> {
    Regex::new(r#"window\.P2\s*=\s*\{[^}]*"t"\s*:\s*"([^"]+)""#)
        .unwrap()
        .captures(body)
        .map(|found| found[1].to_string())
}

fn voe_redirect(body: &str) -> Option<String> {
    let head: String = body.chars().take(4000).collect();
    Regex::new(r#"window\.location\.href\s*=\s*['"](https?://[^'"]+)['"]"#)
        .unwrap()
        .captures(&head)
        .and_then(|cap| cap.get(1))
        .map(|m| m.as_str().to_string())
}

fn voe_file_from_text(text: &str) -> Option<String> {
    Regex::new(r#"(?:['"]file['"]|file)\s*:\s*['"]([^'"]+\.(?:m3u8|mp4)[^'"]*)['"]"#)
        .unwrap()
        .captures(text)
        .and_then(|cap| cap.get(1))
        .map(|m| m.as_str().to_string())
}

fn voe_stream_from_body(body: &str) -> Option<String> {
    let script_re =
        Regex::new(r#"(?s)<script[^>]*type=["']application/json["'][^>]*>(.*?)</script>"#).unwrap();
    for cap in script_re.captures_iter(body) {
        if let Some(raw) = cap.get(1) {
            if let Some(decoded) = voe_decode_config(raw.as_str()) {
                if let Some(link) = voe_stream_from_config(&decoded) {
                    return Some(link);
                }
            }
        }
    }
    if let Some(link) = voe_file_from_text(body) {
        return Some(link);
    }
    if body.contains("eval(function(p,a,c,k,e,d)") {
        let decoded = unpack_dean_edwards(body);
        if let Some(link) = voe_file_from_text(&decoded) {
            return Some(link);
        }
        if let Some(link) = extract_hls_url(&decoded) {
            return Some(link);
        }
    }
    extract_hls_url(body)
}

fn vidoza_source(body: &str) -> Option<String> {
    Regex::new(r#"<source[^>]+src=["']([^"']+)["']"#)
        .unwrap()
        .captures(body)
        .and_then(|cap| cap.get(1))
        .map(|m| m.as_str().to_string())
}

fn random_suffix() -> String {
    use std::time::{SystemTime, UNIX_EPOCH};
    let mut state = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| duration.as_nanos() as u64)
        .unwrap_or(0x9e37_79b9_7f4a_7c15);
    const ALPHABET: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789";
    (0..10)
        .map(|_| {
            state = state
                .wrapping_mul(6364136223846793005)
                .wrapping_add(1442695040888963407);
            ALPHABET[((state >> 33) as usize) % ALPHABET.len()] as char
        })
        .collect()
}

// ── fsvid / vidzy ────────────────────────────────────────────────────

fn fsvid_candidates(body: &str, host: &str) -> Vec<String> {
    let js = extract_scripts(body);
    let code = unpack_dean_edwards(&js);
    let mut urls: Vec<String> = Vec::new();
    let src_re =
        Regex::new(r#"(?i)(?:sources\s*:\s*\[?\{?\s*src|src)\s*[:=]\s*"([^"]+\.m3u8[^"]*)"#)
            .unwrap();

    for text in [code.as_str(), js.as_str()] {
        let text = unescape_js_urls(text);
        for cap in src_re.captures_iter(&text) {
            if let Some(m) = cap.get(1) {
                urls.push(m.as_str().to_string());
            }
        }
        if let Some(hit) = extract_hls_url(&text) {
            urls.push(hit);
        }
    }
    if let Some(decoded) = fsvid_decode(&code, host) {
        urls.push(decoded);
    }

    let mut clean: Vec<String> = Vec::new();
    for url in urls {
        if url.is_empty() || url.to_lowercase().contains("/troll/") || clean.contains(&url) {
            continue;
        }
        let url = if url.starts_with("//") {
            format!("https:{url}")
        } else {
            url
        };
        if !looks_like_stream(&url) {
            continue;
        }
        clean.push(url);
    }
    clean
}

/// Decode fsvid's obfuscated IIFE (new hostname-seeded XOR and legacy 8-byte
/// key). Mirrors the Python `_fsvid_decode`.
pub fn fsvid_decode(code: &str, hostname: &str) -> Option<String> {
    let key_re =
        Regex::new(r"\(\s*(0x[0-9a-fA-F]+|\d+)\s*\+\s*i\s*\*\s*(\d+)\s*\+\s*H\s*(?:\+\s*BC\s*)?\)")
            .unwrap();
    let payload_re = Regex::new(r#"\}\)\(\s*"([A-Za-z0-9+/=]{40,})"\s*\)"#).unwrap();

    if let Some(km) = key_re.captures(code) {
        let uses_bc = km
            .get(0)
            .map(|m| m.as_str().contains("BC"))
            .unwrap_or(false);
        let offset_s = km.get(1).map(|m| m.as_str()).unwrap_or("0");
        let offset = if let Some(hex) = offset_s.strip_prefix("0x") {
            u32::from_str_radix(hex, 16).ok()
        } else {
            offset_s.parse::<u32>().ok()
        };
        let mult = km.get(2).and_then(|m| m.as_str().parse::<u32>().ok());
        let suffix = &code[km.get(0).unwrap().start()..];
        let payload = payload_re
            .captures(suffix)
            .or_else(|| payload_re.captures(code))
            .and_then(|cap| cap.get(1))
            .map(|m| m.as_str().to_string());
        let reverse = code.contains(".reverse()");
        if let (Some(offset), Some(mult), Some(payload)) = (offset, mult, payload) {
            let h: u32 = hostname.bytes().map(|b| b as u32).sum::<u32>() & 255;
            let mut raw = base64::engine::general_purpose::STANDARD
                .decode(payload.as_bytes())
                .ok()?;
            if reverse {
                raw.reverse();
            }
            let try_bc = |bc: u32| -> Option<String> {
                let text: String = raw
                    .iter()
                    .enumerate()
                    .map(|(i, b)| {
                        let key = (offset + i as u32 * mult + h + bc) & 255;
                        char::from(b ^ key as u8)
                    })
                    .collect();
                (text.starts_with("http") && text.contains(".m3u8")).then_some(text)
            };
            if uses_bc {
                if let Some(hit) = try_bc(96) {
                    return Some(hit);
                }
                for bc in (24..=200).filter(|bc| *bc != 96) {
                    if let Some(hit) = try_bc(bc) {
                        return Some(hit);
                    }
                }
            } else if let Some(hit) = try_bc(0) {
                return Some(hit);
            }
        }
    }

    // Legacy fixed XOR key.
    let legacy_key_re = Regex::new(r"var\s+k\s*=\s*\[([0-9,\s]+)\]").unwrap();
    let key = legacy_key_re
        .captures(code)
        .and_then(|cap| cap.get(1))
        .map(|m| {
            m.as_str()
                .split(',')
                .filter_map(|part| part.trim().parse::<u8>().ok())
                .collect::<Vec<u8>>()
        })?;
    if key.is_empty() {
        return None;
    }
    let key_start = legacy_key_re.captures(code)?.get(0)?.start();
    let legacy_payload_re = Regex::new(r#"\}\)\(\s*"([A-Za-z0-9+/=]+)"\s*\)"#).unwrap();
    let payload = legacy_payload_re
        .captures(&code[key_start..])
        .and_then(|cap| cap.get(1))
        .map(|m| m.as_str().to_string())?;
    let raw = base64::engine::general_purpose::STANDARD
        .decode(payload.as_bytes())
        .ok()?;
    let text: String = raw
        .iter()
        .enumerate()
        .map(|(i, b)| char::from(b ^ key[i % key.len()]))
        .collect();
    (text.starts_with("http") && text.contains(".m3u8")).then_some(text)
}

// ── xtremestream ─────────────────────────────────────────────────────

fn xtremestream_stream(
    url: &str,
    parsed: &Url,
    headers: &[(String, String)],
) -> Result<ResolvedStream> {
    let data_id = parsed
        .query_pairs()
        .find(|(key, _)| key == "data")
        .map(|(_, value)| value.into_owned())
        .filter(|value| !value.is_empty())
        .ok_or_else(|| Error::Parse("xtremestream URL has no data id".to_string()))?;
    let host = parsed
        .host_str()
        .ok_or_else(|| Error::Parse("xtremestream URL has no host".to_string()))?;
    let origin = format!("{}://{}", parsed.scheme(), host);
    let link = format!("{origin}/player/xs1.php?data={data_id}");
    let h = upsert(
        &upsert(headers, "Referer", url.to_string()),
        "Origin",
        origin,
    );
    Ok(ResolvedStream {
        url: link,
        headers: h,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::VecDeque;
    use std::sync::Mutex;

    const PACKED_SOURCES: &str = r#"eval(function(p,a,c,k,e,d){while(c--)if(k[c])p=p.replace(new RegExp('\\b'+c.toString(a)+'\\b','g'),k[c]);return p}('0:[{1:"2://3.4.5/6/02/00001/7/8.9?a=b&c=86400"}]',62,13,'sources|src|https|r1|fsvid|lol|hls2|x_n|master|m3u8|t|TOKEN|e'.split('|')))"#;

    fn b64(bytes: &[u8]) -> String {
        base64::engine::general_purpose::STANDARD.encode(bytes)
    }

    #[test]
    fn vidara_stream_is_read() {
        let answer = r#"{"filecode":"Y","streaming_url":"https://s1.a.com/hls/x/master.m3u8?token=t","subtitles":null}"#;
        assert_eq!(vidara_stream(answer).as_deref(), Some("https://s1.a.com/hls/x/master.m3u8?token=t"));
        assert_eq!(vidara_stream(r#"{"streaming_url":""}"#), None);
        assert_eq!(kind_for_host("vidara.to"), PlayerKind::Vidara);
    }

    #[test]
    fn moviez_ticket_is_read() {
        let page = r#"<script>window.P2 = {"lang": "vf", "subs": 0, "t": "bW92.JJ-_"};</script>"#;
        assert_eq!(moviez_ticket(page).as_deref(), Some("bW92.JJ-_"));
        assert_eq!(kind_for_host("api.moviez.ac"), PlayerKind::Moviez);
        assert!(looks_like_stream("https://a.b/x_n/master.txt?t=1"));
        assert!(!looks_like_stream("https://a.b/readme.txt"));
        assert!(embed_is_placeholder("File is no longer available as it expired"));
    }

    #[test]
    fn unpack_exposes_sources() {
        let page = format!("<script>{PACKED_SOURCES}</script>");
        let out = unpack_dean_edwards(&page);
        assert!(out.contains("sources:[{src:"), "{out}");
        assert!(out.contains("https://r1.fsvid.lol/hls2/02/00001/x_n/master.m3u8?t=TOKEN&e=86400"));
    }

    #[test]
    fn old_xor_decode_roundtrip() {
        let key: [u8; 8] = [214, 91, 173, 44, 122, 250, 19, 88];
        let url = "https://r1.fsvid.lol/hls2/02/00001/abc_n/master.m3u8?t=TOKEN&e=86400";
        let xored: Vec<u8> = url
            .bytes()
            .enumerate()
            .map(|(i, b)| b ^ key[i % key.len()])
            .collect();
        let payload = b64(&xored);
        let keys = key
            .iter()
            .map(|k| k.to_string())
            .collect::<Vec<_>>()
            .join(",");
        let code = format!("var k = [{keys}];}})(\"{payload}\")");
        assert_eq!(fsvid_decode(&code, "fsvid.lol").as_deref(), Some(url));
    }

    fn encode_new(url: &str, offset: u32, mult: u32, host: &str, bc: u32) -> String {
        let h: u32 = host.bytes().map(|b| b as u32).sum::<u32>() & 255;
        let body: Vec<u8> = url
            .bytes()
            .enumerate()
            .map(|(i, b)| b ^ ((offset + i as u32 * mult + h + bc) & 255) as u8)
            .collect();
        let mut rev = body;
        rev.reverse();
        b64(&rev)
    }

    #[test]
    fn new_host_seeded_decode_with_bc() {
        let url = "https://r1.fsvid.lol/hls2/02/00009/uxqd73s5fd60_n/master.m3u8?t=TOKEN&e=86400";
        let payload = encode_new(url, 0x3D, 89, "fsvid.lol", 96);
        let code = format!(
            "var b = atob(s), a = b.split(\"\").reverse().join(\"\");\
             for (var i = 0; i < a.length; i++) {{ var kk = (0x3d + i * 89 + H + BC) & 255; }} }}\
             )(\"{payload}\")"
        );
        assert_eq!(fsvid_decode(&code, "fsvid.lol").as_deref(), Some(url));
        assert_eq!(fsvid_decode(&code, "wronghost.example"), None);
    }

    #[test]
    fn fsvid_candidates_skip_troll_decoy() {
        let body = r#"var _fsvHls="https://s1.fsvid.lol/troll/master.m3u8";<script>eval(function(p,a,c,k,e,d){while(c--)if(k[c])p=p.replace(new RegExp('\b'+c.toString(a)+'\b','g'),k[c]);return p}('0:[{1:"2://3.4.5/6/07/00032/7/8.9?a=1&b=2"}]',62,11,'sources|src|https|u14|vidzy|cc|hls2|abc_o|master|m3u8|T'.split('|')))</script>"#;
        // The key check is that the troll decoy is never returned.
        let got = fsvid_candidates(body, "vidzy.cc");
        assert!(got.iter().all(|u| !u.contains("/troll/")));
        assert!(got.iter().any(|u| u.starts_with("https://")));
    }

    #[test]
    fn vidzy_js_escaped_src_is_extracted() {
        // Captured from https://vidzy.org/embed-cbt4hwdx45ke.html (French-Manga:
        // Naruto Shippuden Kai S1). `SRC` is uppercase and every slash is
        // escaped because it is a JS string literal.
        let body = r#"<script>var C="cbt4hwdx45ke",SRC="https:\/\/u14.vidzy.org\/px\/cbt4hwdx45ke\/master.m3u8",ST="https:\/\/u14.vidzy.org\/px\/cbt4hwdx45ke\/stat";</script>"#;
        assert_eq!(
            fsvid_candidates(body, "vidzy.org"),
            vec!["https://u14.vidzy.org/px/cbt4hwdx45ke/master.m3u8"]
        );
    }

    #[test]
    fn placeholder_embeds_are_detected() {
        assert!(embed_is_placeholder("File was locked by administrator"));
        assert!(embed_is_placeholder("File Not Found"));
        assert!(!embed_is_placeholder(
            "sources:[{src:\"https://a/b.m3u8\"}]"
        ));
    }

    #[test]
    fn host_kinds() {
        assert_eq!(kind_for_host("r1.fsvid.lol"), PlayerKind::Fsvid);
        assert_eq!(kind_for_host("u14.vidzy.cc"), PlayerKind::Fsvid);
        assert_eq!(
            kind_for_host("lecteur3.xtremestream.xyz"),
            PlayerKind::Xtremestream
        );
        assert_eq!(kind_for_host("darkibox.com"), PlayerKind::Generic);
    }

    #[test]
    fn xtremestream_keeps_the_player_referer() {
        let url = "https://lecteur1.xtremestream.xyz/player/index.php?data=abc";
        let parsed = Url::parse(url).unwrap();
        let out = xtremestream_stream(url, &parsed, &[]).unwrap();
        assert_eq!(
            out.url,
            "https://lecteur1.xtremestream.xyz/player/xs1.php?data=abc"
        );
        assert!(out.headers.iter().any(|(k, v)| k == "Referer" && v == url));
    }

    #[test]
    fn generic_packed_page_extracts_hls() {
        let page = r#"<script>eval(function(p,a,c,k,e,d){while(c--)if(k[c])p=p.replace(new RegExp('\b'+c.toString(a)+'\b','g'),k[c]);return p}('0:[{1:"2://3.4/5.6?7=8"}]',62,9,'sources|file|https|cdn|example|master|m3u8|t|abc'.split('|')))</script>"#;
        assert_eq!(
            extract_media_from_body(page).as_deref(),
            Some("https://cdn.example/master.m3u8?t=abc")
        );
    }

    // A tiny mock so the network path can be tested offline.
    struct MockHttp {
        response: Mutex<Option<freeflix_http::HttpResponse>>,
    }

    #[async_trait::async_trait]
    impl HttpClient for MockHttp {
        async fn get(
            &self,
            _url: &str,
        ) -> std::result::Result<freeflix_http::HttpResponse, freeflix_http::HttpError> {
            self.get_with_headers(_url, &[]).await
        }

        async fn get_with_headers(
            &self,
            _url: &str,
            _headers: &[(&str, &str)],
        ) -> std::result::Result<freeflix_http::HttpResponse, freeflix_http::HttpError> {
            self.response
                .lock()
                .unwrap()
                .take()
                .ok_or_else(|| freeflix_http::HttpError::Request("no response".to_string()))
        }

        async fn post_json(
            &self,
            _url: &str,
            _headers: &[(&str, &str)],
            _body: &str,
        ) -> std::result::Result<freeflix_http::HttpResponse, freeflix_http::HttpError> {
            Err(freeflix_http::HttpError::Request("unused".to_string()))
        }
    }

    #[tokio::test]
    async fn fsvid_resolution_through_the_client() {
        let page = format!(
            "var _fsvHls=\"https://s1.fsvid.lol/troll/master.m3u8\";\
             <script>{PACKED_SOURCES}</script>"
        );
        let mock = MockHttp {
            response: Mutex::new(Some(freeflix_http::HttpResponse {
                status: 200,
                final_url: "https://fsvid.lol/embed-x.html".to_string(),
                body: page,
            })),
        };
        let resolver = PlayerResolver::new(Arc::new(mock));
        let out = resolver
            .resolve(
                "https://fsvid.lol/embed-x.html",
                &[("Referer".to_string(), "https://fs26.lol/".to_string())],
            )
            .await
            .unwrap();
        assert_eq!(
            out.url,
            "https://r1.fsvid.lol/hls2/02/00001/x_n/master.m3u8?t=TOKEN&e=86400"
        );
        assert!(out
            .headers
            .iter()
            .any(|(k, v)| k == "Referer" && v == "https://fsvid.lol/"));
    }

    #[tokio::test]
    async fn a_playlist_with_a_plain_address_is_the_stream() {
        let url = "https://vixsrc.to/playlist/7?token=ab12&expires=1803&lang=en&format=.m3u8";
        let mock = MockHttp {
            response: Mutex::new(Some(freeflix_http::HttpResponse {
                status: 200,
                final_url: url.to_string(),
                body: "#EXTM3U\n#EXT-X-STREAM-INF:BANDWIDTH=1\nhttps://vixsrc.to/playlist/7?type=video\n".to_string(),
            })),
        };
        let headers = [("Referer".to_string(), "https://vixsrc.to/".to_string())];
        let out = PlayerResolver::new(Arc::new(mock)).resolve(url, &headers).await.unwrap();
        assert_eq!(out.url, url);
        assert_eq!(out.headers, headers);
    }

    /// Real French-Manga episode player (Naruto Shippuden Kai S1 E1).
    /// Run with `cargo test -p freeflix-resolver live_vidzy -- --ignored --nocapture`.
    #[tokio::test]
    #[ignore = "live network: resolves a real French-Manga vidzy embed"]
    async fn live_vidzy_js_src_resolves() {
        let http = Arc::new(freeflix_http::WreqHttpClient::new().expect("http client"));
        let resolver = PlayerResolver::new(http);
        let out = resolver
            .resolve("https://vidzy.org/embed-cbt4hwdx45ke.html", &[])
            .await
            .expect("vidzy resolve");
        eprintln!("resolved vidzy -> {}", out.url);
        assert!(out.url.ends_with("/master.m3u8"), "{}", out.url);
        assert!(!out.url.contains("/troll/"), "{}", out.url);
    }

    #[test]
    fn uqload_page_candidates_cover_embed_and_legacy_forms() {
        assert_eq!(
            uqload_page_candidates("https://uqload.vc/embed-abc.html"),
            vec![
                "https://uqload.vc/embed-abc.html",
                "https://uqload.vc/abc.html"
            ]
        );
        assert_eq!(
            uqload_page_candidates("https://uqload.vc/abc.html"),
            vec![
                "https://uqload.vc/abc.html",
                "https://uqload.vc/embed-abc.html"
            ]
        );
        assert_eq!(
            uqload_page_candidates("https://uqload.vc/e/abc"),
            vec![
                "https://uqload.vc/e/abc",
                "https://uqload.vc/embed-abc.html"
            ]
        );
    }

    #[test]
    fn uqload_packed_page_extracts_the_signed_hls() {
        let page = format!("<script>{PACKED_SOURCES}</script>");
        assert_eq!(
            uqload_stream_from_page(&page).as_deref(),
            Some("https://r1.fsvid.lol/hls2/02/00001/x_n/master.m3u8?t=TOKEN&e=86400")
        );
    }

    #[test]
    fn vidoza_source_tag_parses() {
        let body = r#"<video><source src="https://cdn.example/file.mp4" type="video/mp4"></video>"#;
        assert_eq!(
            vidoza_source(body).as_deref(),
            Some("https://cdn.example/file.mp4")
        );
    }

    fn voe_rot13(text: &str) -> String {
        super::voe_rot13(text)
    }

    fn b64_str(text: &str) -> String {
        base64::engine::general_purpose::STANDARD.encode(text.as_bytes())
    }

    fn encode_voe_config(json: &str) -> String {
        // Reverse of voe_decode_config: JSON -> base64 -> reverse -> +3 -> base64 -> ROT13.
        let step3 = b64_str(json); // decoder's step3 = base64(json)
        let step2: Vec<u8> = step3.bytes().rev().collect();
        let step1: Vec<u8> = step2.iter().map(|b| b + 3).collect();
        let s = base64::engine::general_purpose::STANDARD.encode(&step1);
        voe_rot13(&s)
    }

    #[test]
    fn voe_2026_config_decodes_and_extracts_hls() {
        let json = r#"{"sources":[{"file":"https://cdn.example/voe/master.m3u8?t=1"}]}"#;
        let encoded = encode_voe_config(json);
        assert_eq!(voe_decode_config(&encoded).as_deref(), Some(json));
        // Voe wraps the blob in a JSON array/string; Python's b64decode ignores
        // those punctuation characters, so the Rust decoder must too.
        assert_eq!(
            voe_decode_config(&format!("[\"{encoded}\"]")).as_deref(),
            Some(json)
        );
        let body = format!(r#"<script type="application/json">{encoded}</script>"#);
        assert_eq!(
            voe_stream_from_body(&body).as_deref(),
            Some("https://cdn.example/voe/master.m3u8?t=1")
        );
    }

    #[test]
    fn voe_plain_and_packed_pages_fall_back_to_the_file_url() {
        let plain = r#"<script>jwplayer("x").setup({sources:[{file:"https://cdn.example/vod.mp4"}]});</script>"#;
        assert_eq!(
            voe_stream_from_body(plain).as_deref(),
            Some("https://cdn.example/vod.mp4")
        );
        let packed = r#"<script>eval(function(p,a,c,k,e,d){while(c--)if(k[c])p=p.replace(new RegExp('\b'+c.toString(a)+'\b','g'),k[c]);return p}('0:[{1:"2://3.4.5/6/07/00032/7/8.9?a=b&c=86400"}]',62,13,'sources|src|https|u14|vidzy|cc|hls2|abc_o|master|m3u8|t|TOKEN|e'.split('|')))</script>"#;
        // The unpacker restores the sources array; the hls URL is then found.
        assert!(voe_stream_from_body(packed).is_some());
    }

    struct QueueHttp {
        responses: Mutex<VecDeque<freeflix_http::HttpResponse>>,
    }

    #[async_trait::async_trait]
    impl HttpClient for QueueHttp {
        async fn get(
            &self,
            url: &str,
        ) -> std::result::Result<freeflix_http::HttpResponse, freeflix_http::HttpError> {
            self.get_with_headers(url, &[]).await
        }

        async fn get_with_headers(
            &self,
            _url: &str,
            _headers: &[(&str, &str)],
        ) -> std::result::Result<freeflix_http::HttpResponse, freeflix_http::HttpError> {
            self.responses
                .lock()
                .unwrap()
                .pop_front()
                .ok_or_else(|| freeflix_http::HttpError::Request("no response".to_string()))
        }

        async fn post_json(
            &self,
            _url: &str,
            _headers: &[(&str, &str)],
            _body: &str,
        ) -> std::result::Result<freeflix_http::HttpResponse, freeflix_http::HttpError> {
            Err(freeflix_http::HttpError::Request("unused".to_string()))
        }
    }

    #[tokio::test]
    async fn dood_passes_the_md5_token_and_returns_an_mp4() {
        let queue = QueueHttp {
            responses: Mutex::new(VecDeque::from([
                freeflix_http::HttpResponse {
                    status: 200,
                    final_url: "https://doods.pro/e/abc".to_string(),
                    body: r#"<script>var x="/pass_md5/xyz"; var t="token=abc123";</script>"#
                        .to_string(),
                },
                freeflix_http::HttpResponse {
                    status: 200,
                    final_url: "https://doods.pro/pass_md5/xyz".to_string(),
                    body: "https://cdn.example/v.mp4".to_string(),
                },
            ])),
        };
        let resolver = PlayerResolver::new(Arc::new(queue));
        let out = resolver
            .resolve("https://doods.pro/e/abc", &[])
            .await
            .unwrap();
        assert_eq!(out.url, "https://cdn.example/v.mp4");
        assert!(out
            .headers
            .iter()
            .any(|(k, v)| k == "Referer" && v == "https://doods.pro/"));
    }
}
