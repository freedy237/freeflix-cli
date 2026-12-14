//! Player resolver (host extractors) for the FreeFlix Rust core.
//!
//! First port of the Python `player.py` extractors used by French-Stream and
//! Coflix: the Dean-Edwards packer, fsvid/vidzy (packed + base64/XOR), the
//! generic "packed page → m3u8" extractor and xtremestream's referer-only
//! manifest. More host types (uqload, voe, filemoon…) will be added here.

use std::sync::Arc;

use base64::Engine as _;
use freeflix_core::{Error, ResolvedStream, Result};
use freeflix_http::HttpClient;
use regex::Regex;
use url::Url;

const UNPACK_TOKEN: &str = "0123456789abcdefghijklmnopqrstuvwxyzABCDEFGHIJKLMNOPQRSTUVWXYZ";
const UNPACK_RE: &str =
    r#"(?s)eval\(function\(p,a,c,k,e,d\).*?\}\('(.*?)',(\d+),(\d+),'(.*?)'\.split\('\|'\)"#;

const EMBED_DEAD_MARKERS: &[&str] = &[
    "file was locked by administrator",
    "file was deleted",
    "file expired",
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

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PlayerKind {
    Fsvid,
    Xtremestream,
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
        if looks_like_stream(url) {
            return Ok(ResolvedStream {
                url: url.to_string(),
                headers: headers.to_vec(),
            });
        }
        let parsed = Url::parse(url).map_err(|e| Error::Parse(e.to_string()))?;
        let host = parsed
            .host_str()
            .ok_or_else(|| Error::Parse("player URL has no host".to_string()))?
            .to_lowercase();
        match kind_for_host(&host) {
            PlayerKind::Fsvid => self.resolve_fsvid(url, &parsed, headers).await,
            PlayerKind::Xtremestream => xtremestream_stream(url, &parsed, headers),
            PlayerKind::Generic => self.resolve_generic(url, headers).await,
        }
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
        if embed_is_placeholder(&resp.body) {
            return Err(Error::Unsupported("dead/locked embed".to_string()));
        }
        let link = extract_media_from_body(&resp.body)
            .ok_or_else(|| Error::Unsupported("no stream found in embed".to_string()))?;
        Ok(ResolvedStream {
            url: link,
            headers: headers.to_vec(),
        })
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

// ── Extractor helpers ────────────────────────────────────────────────

fn looks_like_stream(link: &str) -> bool {
    let low = link.split('?').next().unwrap_or("").to_lowercase();
    low.ends_with(".m3u8") || VIDEO_EXTS.iter().any(|ext| low.ends_with(ext))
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

fn extract_hls_url(text: &str) -> Option<String> {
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

// ── fsvid / vidzy ────────────────────────────────────────────────────

fn fsvid_candidates(body: &str, host: &str) -> Vec<String> {
    let js = extract_scripts(body);
    let code = unpack_dean_edwards(&js);
    let mut urls: Vec<String> = Vec::new();
    let src_re =
        Regex::new(r#"(?:sources\s*:\s*\[?\{?\s*src|src)\s*[:=]\s*"([^"]+\.m3u8[^"]*)"#).unwrap();

    for text in [code.as_str(), js.as_str()] {
        for cap in src_re.captures_iter(text) {
            if let Some(m) = cap.get(1) {
                urls.push(m.as_str().to_string());
            }
        }
        if let Some(hit) = extract_hls_url(text) {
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
    use std::sync::Mutex;

    const PACKED_SOURCES: &str = r#"eval(function(p,a,c,k,e,d){while(c--)if(k[c])p=p.replace(new RegExp('\\b'+c.toString(a)+'\\b','g'),k[c]);return p}('0:[{1:"2://3.4.5/6/02/00001/7/8.9?a=b&c=86400"}]',62,13,'sources|src|https|r1|fsvid|lol|hls2|x_n|master|m3u8|t|TOKEN|e'.split('|')))"#;

    fn b64(bytes: &[u8]) -> String {
        base64::engine::general_purpose::STANDARD.encode(bytes)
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
}
