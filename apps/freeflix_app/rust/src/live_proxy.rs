//! Local HLS proxy for YacineTV live matches.
//!
//! The CDN signs a Referer containing zero-width UTF-8 characters, and its
//! variants/segments sometimes hide behind extensions mpv's HLS demuxer
//! refuses (`.php`, `.pdf`). The proxy fetches playlists and segments itself
//! with the exact header bytes, rewrites every URI to localhost, and serves
//! the pieces as ordinary `.m3u8`/`.ts` responses. Players then talk plain
//! localhost, with no headers to re-encode.

use std::collections::{HashMap, VecDeque};
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::thread;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use anyhow::{anyhow, bail, Result};
use freeflix_http::{HttpClient, StreamResponse, WreqHttpClient};

const KEPT_SESSIONS: usize = 48;
const KEPT_SEGMENTS: usize = 4096;
const KEPT_PLAYLISTS: usize = 64;
/// The check before playback and the player read the same lists one after the
/// other: the second one is served from memory. The list of qualities does not
/// change; the list of pieces does, every few seconds.
const MASTER_LIFETIME: Duration = Duration::from_secs(30);
const MEDIA_LIFETIME: Duration = Duration::from_millis(1500);
const STALL: Duration = Duration::from_secs(20);
static NEXT: AtomicU64 = AtomicU64::new(0);

static SESSIONS: Mutex<VecDeque<Arc<Session>>> = Mutex::new(VecDeque::new());

#[derive(Clone, Copy, PartialEq, Eq)]
enum Kind {
    Playlist,
    Segment,
    /// Key or initialisation section: no other piece can stand in for it.
    Resource,
}

#[derive(Clone)]
struct Item {
    url: String,
    kind: Kind,
    /// Upstream media playlist this segment came from, for recovering a stale
    /// segment from the live edge.
    parent: String,
}

struct State {
    items: HashMap<String, Item>,
    /// Address already given to a piece: a live playlist is read again every
    /// few seconds, and a piece must keep its name from one time to the next.
    keys: HashMap<String, String>,
    segments: VecDeque<String>,
    playlists: VecDeque<String>,
    /// Rewritten playlists, by name, with the time they were read.
    lists: HashMap<String, (Instant, String)>,
    next: u64,
}

struct Session {
    token: String,
    origin: String,
    headers: Vec<(String, String)>,
    state: Mutex<State>,
    /// The service no longer accepts this link.
    refused: AtomicBool,
}

/// Whether a list of `address`, given by `publish`, was refused last time.
pub(crate) fn refused(address: &str) -> bool {
    let Some((_, rest)) = address.split_once("/live/") else {
        return false;
    };
    let token = rest.split('/').next().unwrap_or_default();
    SESSIONS.lock().is_ok_and(|all| {
        all.iter()
            .any(|session| session.token == token && session.refused.load(Ordering::Relaxed))
    })
}

/// Start proxying `playlist_url` and return its localhost address.
pub(crate) fn publish(playlist_url: &str, headers: &[(String, String)]) -> Result<String> {
    let port = port().ok_or_else(|| anyhow!("serveur local indisponible"))?;
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| duration.as_nanos())
        .unwrap_or(0);
    let id = NEXT.fetch_add(1, Ordering::Relaxed);
    let token = format!("{nanos:x}-{id:x}");
    let mut state = State {
        items: HashMap::new(),
        keys: HashMap::new(),
        segments: VecDeque::new(),
        playlists: VecDeque::new(),
        lists: HashMap::new(),
        next: 0,
    };
    state.items.insert(
        "index.m3u8".to_string(),
        Item {
            url: playlist_url.to_string(),
            kind: Kind::Playlist,
            parent: String::new(),
        },
    );
    let session = Arc::new(Session {
        token: token.clone(),
        origin: playlist_url.to_string(),
        headers: upstream_headers(headers),
        state: Mutex::new(state),
        refused: AtomicBool::new(false),
    });
    let mut all = SESSIONS
        .lock()
        .map_err(|_| anyhow!("proxy sessions indisponibles"))?;
    all.push_front(session);
    while all.len() > KEPT_SESSIONS {
        all.pop_back();
    }
    Ok(format!(
        "http://127.0.0.1:{port}/live/{token}/index.m3u8"
    ))
}

/// Keep the API headers but fill the browser-shaped gaps the CDN expects,
/// like the Python terminal proxy does. An explicit API header always wins.
pub(crate) fn upstream_headers(headers: &[(String, String)]) -> Vec<(String, String)> {
    let skip = [
        "host",
        "connection",
        "content-length",
        "transfer-encoding",
        "accept-encoding",
    ];
    let mut out: Vec<(String, String)> = Vec::new();
    for (name, value) in headers {
        let lower = name.to_ascii_lowercase();
        if skip.contains(&lower.as_str()) || value.contains('\r') || value.contains('\n') {
            continue;
        }
        out.push((name.clone(), value.clone()));
    }
    let has = |wanted: &str| {
        headers
            .iter()
            .any(|(name, _)| name.eq_ignore_ascii_case(wanted))
    };
    for (name, value) in [
        ("Accept", "*/*"),
        ("Accept-Language", "en-US,en;q=0.9"),
        ("Accept-Encoding", "identity"),
    ] {
        if !has(name) {
            out.push((name.to_string(), value.to_string()));
        }
    }
    out
}

pub(crate) fn header_pairs(headers: &[(String, String)]) -> Vec<(&str, &str)> {
    headers
        .iter()
        .map(|(name, value)| (name.as_str(), value.as_str()))
        .collect()
}

fn register(
    state: &mut State,
    url: String,
    kind: Kind,
    parent: &str,
    fragmented: bool,
) -> String {
    if let Some(key) = state.keys.get(&url) {
        if state.items.get(key).is_some_and(|item| item.kind == kind) {
            return key.clone();
        }
    }
    state.next += 1;
    let extension = match kind {
        Kind::Playlist => "m3u8",
        // ffmpeg refuses pieces whose name does not match their content.
        _ if fragmented => "mp4",
        _ => "ts",
    };
    let key = format!("{}.{extension}", state.next);
    state.keys.insert(url.clone(), key.clone());
    state.items.insert(
        key.clone(),
        Item {
            url,
            kind,
            parent: parent.to_string(),
        },
    );
    // A signed address changes at every reading: the old ones must leave.
    let (known, most) = match kind {
        Kind::Playlist => (&mut state.playlists, KEPT_PLAYLISTS),
        _ => (&mut state.segments, KEPT_SEGMENTS),
    };
    known.push_back(key.clone());
    let old = if known.len() > most { known.pop_front() } else { None };
    if let Some(old) = old {
        state.lists.remove(&old);
        if let Some(item) = state.items.remove(&old) {
            if state.keys.get(&item.url) == Some(&old) {
                state.keys.remove(&item.url);
            }
        }
    }
    key
}

/// Header tags and one block of tags + segment address per live piece.
fn media_parts(body: &str) -> Option<(Vec<&str>, Vec<Vec<&str>>)> {
    let lines: Vec<&str> = body.lines().collect();
    let first_segment = lines.iter().position(|line| {
        let trimmed = line.trim();
        !trimmed.is_empty() && !trimmed.starts_with('#')
    })?;
    let header_end = lines
        .iter()
        .position(|line| line.trim_start().starts_with("#EXTINF"))
        .unwrap_or(first_segment);
    let mut blocks: Vec<Vec<&str>> = Vec::new();
    let mut current: Vec<&str> = Vec::new();
    for line in &lines[header_end..] {
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }
        current.push(line);
        if !trimmed.starts_with('#') {
            blocks.push(std::mem::take(&mut current));
        }
    }
    Some((lines[..header_end].to_vec(), blocks))
}

fn drop_leading_blocks(
    body: &str,
    header: &[&str],
    blocks: &[Vec<&str>],
    drop: usize,
) -> String {
    let mut out = String::with_capacity(body.len());
    for line in header {
        let trimmed = line.trim();
        if let Some(rest) = trimmed.strip_prefix("#EXT-X-MEDIA-SEQUENCE:") {
            if let Ok(sequence) = rest.trim().parse::<u64>() {
                out.push_str(&format!("#EXT-X-MEDIA-SEQUENCE:{}\n", sequence + drop as u64));
                continue;
            }
        }
        out.push_str(line);
        out.push('\n');
    }
    for block in blocks.iter().skip(drop) {
        for line in block {
            out.push_str(line);
            out.push('\n');
        }
    }
    out
}

/// Whether the live edge still serves this piece. A slow or unreachable link
/// keeps its piece: only a clear refusal (404/5xx) removes an old entry.
async fn segment_alive(
    http: &WreqHttpClient,
    url: &str,
    headers: &[(String, String)],
) -> bool {
    let mut pairs = header_pairs(headers);
    pairs.push(("Range", "bytes=0-1"));
    match tokio::time::timeout(Duration::from_secs(4), http.open(url, &pairs)).await {
        Ok(Ok(response)) => matches!(response.status, 200 | 206),
        _ => true,
    }
}

/// YacineTV still lists expired pieces at the front of its media playlists:
/// they answer 404/502 while the player tries to start on them. Remove only
/// the leading pieces the edge clearly refuses; healthy lists stay whole (a
/// live buffer three pieces long makes some phone players restart in a loop).
async fn prune_live_prefix(
    http: &WreqHttpClient,
    headers: &[(String, String)],
    body: &str,
    base: &str,
) -> String {
    if body.contains("#EXT-X-STREAM-INF") || body.contains("#EXT-X-ENDLIST") {
        return body.to_string();
    }
    let Some((header, blocks)) = media_parts(body) else {
        return body.to_string();
    };
    // A full live window (ten pieces on FreeFlix) already gives players room
    // to start near the edge; touch it only when the list is short enough for
    // old leading pieces to become the starting point.
    if !(2..=5).contains(&blocks.len()) {
        return body.to_string();
    }
    let Ok(base_url) = url::Url::parse(base) else {
        return body.to_string();
    };
    let mut drop = 0;
    while drop + 1 < blocks.len() {
        let Some(url) = blocks[drop]
            .iter()
            .rev()
            .map(|line| line.trim())
            .find(|line| !line.is_empty() && !line.starts_with('#'))
            .and_then(|line| base_url.join(line).ok())
        else {
            break;
        };
        if segment_alive(http, url.as_str(), headers).await {
            break;
        }
        drop += 1;
    }
    if drop == 0 {
        return body.to_string();
    }
    drop_leading_blocks(body, &header, &blocks, drop)
}

fn rewrite_playlist(session: &Session, base: &str, body: &str) -> Result<String> {
    let base_url = url::Url::parse(base)?;
    let master = body.contains("#EXT-X-STREAM-INF");
    let fragmented = body.contains("#EXT-X-MAP");
    let mut state = session
        .state
        .lock()
        .map_err(|_| anyhow!("état du proxy indisponible"))?;
    let mut out = String::with_capacity(body.len() * 2);
    let mut expect_variant = false;
    for raw in body.lines() {
        let line = raw.trim();
        if line.is_empty() {
            out.push('\n');
            continue;
        }
        if line.starts_with('#') {
            let mut handled = false;
            if let Some((before, rest)) = line.split_once("URI=\"") {
                if let Some((uri, after)) = rest.split_once('"') {
                    if !uri.is_empty() {
                        let absolute = base_url.join(uri)?.to_string();
                        let kind = if line.starts_with("#EXT-X-KEY")
                            || line.starts_with("#EXT-X-SESSION-KEY")
                            || line.starts_with("#EXT-X-MAP")
                        {
                            Kind::Resource
                        } else if master
                            && (line.starts_with("#EXT-X-MEDIA")
                                || line.starts_with("#EXT-X-I-FRAME-STREAM-INF"))
                        {
                            Kind::Playlist
                        } else {
                            Kind::Segment
                        };
                        let key =
                            register(&mut state, absolute, kind, base_url.as_str(), fragmented);
                        out.push_str(&format!(
                            "{before}URI=\"/live/{}/{key}\"{after}",
                            session.token
                        ));
                        handled = true;
                    }
                }
            }
            if !handled {
                if line.starts_with("#EXT-X-STREAM-INF") {
                    expect_variant = true;
                }
                out.push_str(line);
            }
            out.push('\n');
            continue;
        }
        let absolute = base_url.join(line)?.to_string();
        let kind = if master || expect_variant {
            Kind::Playlist
        } else {
            Kind::Segment
        };
        expect_variant = false;
        let key = register(&mut state, absolute, kind, base_url.as_str(), fragmented);
        out.push_str(&format!("/live/{}/{key}\n", session.token));
    }
    Ok(out)
}

/// The service answered, but not with a list.
#[derive(Debug)]
struct Refusal(u16);

impl std::fmt::Display for Refusal {
    fn fmt(&self, out: &mut std::fmt::Formatter) -> std::fmt::Result {
        write!(out, "upstream HTTP {}", self.0)
    }
}

impl std::error::Error for Refusal {}

/// The link itself is dead: asking it again is useless.
fn is_refusal(error: &anyhow::Error) -> bool {
    error
        .downcast_ref::<Refusal>()
        .is_some_and(|refusal| matches!(refusal.0, 401 | 403 | 404 | 410))
}

async fn fetch_playlist(
    http: &WreqHttpClient,
    url: &str,
    headers: &[(String, String)],
) -> Result<(String, String)> {
    let pairs = header_pairs(headers);
    let mut last: Option<anyhow::Error> = None;
    for attempt in 0..3 {
        match http.get_with_headers(url, &pairs).await {
            Ok(response) if response.status == 200 => {
                let final_url = if response.final_url.is_empty() {
                    url.to_string()
                } else {
                    response.final_url
                };
                return Ok((response.body, final_url));
            }
            Ok(response) if response.status < 400 => {
                last = Some(anyhow!("upstream HTTP {}", response.status));
            }
            Ok(response) => {
                last = Some(Refusal(response.status).into());
            }
            Err(error) => {
                last = Some(anyhow!(error));
            }
        }
        // These hosts often miss one request and answer the next: a short
        // pause often turns a 502/503 into the live list.
        if attempt < 2 {
            tokio::time::sleep(Duration::from_millis(250 * (attempt as u64 + 1))).await;
        }
    }
    Err(last.unwrap_or_else(|| anyhow!("upstream unavailable")))
}

/// The list as it was sent a moment ago, when it is still current.
fn recent_list(session: &Session, key: &str) -> Option<String> {
    let state = session.state.lock().ok()?;
    let (read, body) = state.lists.get(key)?;
    let lifetime = if body.contains("#EXT-X-STREAM-INF") {
        MASTER_LIFETIME
    } else {
        MEDIA_LIFETIME
    };
    (read.elapsed() < lifetime).then(|| body.clone())
}

fn segment_lines(text: &str, base: &str) -> Vec<String> {
    let Ok(base_url) = url::Url::parse(base) else {
        return Vec::new();
    };
    text.lines()
        .map(str::trim)
        .filter(|line| !line.is_empty() && !line.starts_with('#'))
        .filter_map(|line| base_url.join(line).ok().map(|url| url.to_string()))
        .collect()
}

async fn fresh_segments(
    http: &WreqHttpClient,
    session: &Session,
    parent: &str,
) -> Vec<String> {
    let (mut text, mut base) = match fetch_playlist(http, parent, &session.headers).await {
        Ok(found) => found,
        Err(_) => return Vec::new(),
    };
    if text.contains("#EXT-X-STREAM-INF") {
        let variants = segment_lines(&text, &base);
        if let Some(variant) = variants.first() {
            if let Ok((media, media_base)) =
                fetch_playlist(http, variant, &session.headers).await
            {
                text = media;
                base = media_base;
            } else {
                return Vec::new();
            }
        } else {
            return Vec::new();
        }
    }
    let mut segments = segment_lines(&text, &base);
    if segments.is_empty() && parent != session.origin {
        if let Ok((origin_text, origin_base)) =
            fetch_playlist(http, &session.origin, &session.headers).await
        {
            if origin_text.contains("#EXT-X-STREAM-INF") {
                if let Some(variant) = segment_lines(&origin_text, &origin_base).first() {
                    if let Ok((media, media_base)) =
                        fetch_playlist(http, variant, &session.headers).await
                    {
                        segments = segment_lines(&media, &media_base);
                    }
                }
            } else {
                segments = segment_lines(&origin_text, &origin_base);
            }
        }
    }
    segments
}

/// Name of a piece without what signs its address.
fn piece_name(url: &str) -> &str {
    let path = url.split(['?', '#']).next().unwrap_or(url);
    path.rsplit('/').next().unwrap_or(path)
}

/// `None` when the piece is refused, or when nothing answers in time.
async fn open_piece(
    http: &WreqHttpClient,
    session: &Session,
    url: &str,
    range: Option<&str>,
) -> Option<StreamResponse> {
    let mut pairs = header_pairs(&session.headers);
    if let Some(range) = range {
        pairs.push(("Range", range));
    }
    for attempt in 0..2 {
        let response = tokio::time::timeout(STALL, http.open(url, &pairs)).await;
        if let Ok(Ok(response)) = response {
            if matches!(response.status, 200 | 206) {
                return Some(response);
            }
        }
        if attempt == 0 {
            tokio::time::sleep(Duration::from_millis(200)).await;
        }
    }
    None
}

async fn open_segment(
    http: &WreqHttpClient,
    session: &Session,
    item: &Item,
    range: Option<&str>,
) -> Result<StreamResponse> {
    if let Some(response) = open_piece(http, session, &item.url, range).await {
        return Ok(response);
    }
    if item.kind == Kind::Resource || range.is_some() {
        return open_piece(http, session, &item.url, range)
            .await
            .ok_or_else(|| anyhow!("upstream piece unavailable"));
    }
    // Its address may have been signed again since: look for the same piece.
    // Another one in its place would make the picture jump forward and then
    // back; without an answer, the player goes on to the next by itself.
    let parent = if item.parent.is_empty() {
        session.origin.as_str()
    } else {
        item.parent.as_str()
    };
    let candidates = fresh_segments(http, session, parent).await;
    let same = candidates
        .into_iter()
        .find(|url| *url != item.url && piece_name(url) == piece_name(&item.url));
    if let Some(url) = same {
        if let Some(response) = open_piece(http, session, &url, None).await {
            return Ok(response);
        }
    }
    // Another piece must never be served under this name: that would replay
    // a different moment over and over on a lagging phone player.
    bail!("upstream segment unavailable")
}

fn port() -> Option<u16> {
    static PORT: OnceLock<Option<u16>> = OnceLock::new();
    *PORT.get_or_init(|| {
        let listener = TcpListener::bind(("127.0.0.1", 0)).ok()?;
        let port = listener.local_addr().ok()?.port();
        thread::spawn(move || {
            for stream in listener.incoming().flatten() {
                thread::spawn(move || answer(stream));
            }
        });
        Some(port)
    })
}

fn send(
    stream: &mut TcpStream,
    status: &str,
    content_type: &str,
    body: &[u8],
    head_only: bool,
) {
    let head = format!(
        "HTTP/1.1 {status}\r\nContent-Type: {content_type}\r\n\
         Content-Length: {}\r\nConnection: close\r\n\r\n",
        body.len()
    );
    let _ = stream.write_all(head.as_bytes());
    if !head_only {
        let _ = stream.write_all(body);
    }
}

fn answer(mut stream: TcpStream) {
    let _ = stream.set_read_timeout(Some(Duration::from_secs(5)));
    let Ok(copy) = stream.try_clone() else {
        return;
    };
    let mut lines = BufReader::new(copy).lines().map_while(Result::ok);
    let request = lines.next().unwrap_or_default();
    let mut range = None;
    for line in lines {
        if line.is_empty() {
            break;
        }
        if let Some((name, value)) = line.split_once(':') {
            // "bytes=0-" is the whole piece: asked as usual.
            if name.eq_ignore_ascii_case("range") && value.trim() != "bytes=0-" {
                range = Some(value.trim().to_string());
            }
        }
    }
    let mut parts = request.split_whitespace();
    let method = parts.next().unwrap_or_default();
    let target = parts.next().unwrap_or_default();
    let head_only = method.eq_ignore_ascii_case("HEAD");
    let path = target.split('?').next().unwrap_or(target);
    let Some(rest) = path.strip_prefix("/live/") else {
        send(&mut stream, "404 Not Found", "text/plain", b"not found", head_only);
        return;
    };
    let Some((token, key)) = rest.split_once('/') else {
        send(&mut stream, "404 Not Found", "text/plain", b"not found", head_only);
        return;
    };
    let session = SESSIONS.lock().ok().and_then(|all| {
        all.iter()
            .find(|session| session.token == token)
            .cloned()
    });
    let Some(session) = session else {
        send(&mut stream, "404 Not Found", "text/plain", b"not found", head_only);
        return;
    };
    let item = session
        .state
        .lock()
        .ok()
        .and_then(|state| state.items.get(key).cloned());
    let Some(item) = item else {
        send(&mut stream, "404 Not Found", "text/plain", b"not found", head_only);
        return;
    };
    match item.kind {
        Kind::Playlist => {
            if let Some(body) = recent_list(&session, key) {
                send(
                    &mut stream,
                    "200 OK",
                    "application/vnd.apple.mpegurl",
                    body.as_bytes(),
                    head_only,
                );
                return;
            }
            let fetched = freeflix_http::block_on_io(async {
                let http = WreqHttpClient::new()?;
                let (body, base) = fetch_playlist(&http, &item.url, &session.headers).await?;
                let body = prune_live_prefix(&http, &session.headers, &body, &base).await;
                rewrite_playlist(&session, &base, &body)
            });
            let dead = matches!(&fetched, Ok(Err(error)) if is_refusal(error));
            session.refused.store(dead, Ordering::Relaxed);
            let fetched = match fetched {
                Ok(Ok(body)) => Ok(body),
                Ok(Err(error)) => Err(error),
                Err(error) => Err(anyhow!(error)),
            };
            match fetched {
                Ok(body) => {
                    send(
                        &mut stream,
                        "200 OK",
                        "application/vnd.apple.mpegurl",
                        body.as_bytes(),
                        head_only,
                    );
                    if let Ok(mut state) = session.state.lock() {
                        state.lists.insert(key.to_string(), (Instant::now(), body));
                    }
                }
                Err(error) => {
                    eprintln!("[live_proxy] playlist {} failed: {error:#}", item.url);
                    let message = format!("upstream unavailable: {error}");
                    let status = if dead { "404 Not Found" } else { "502 Bad Gateway" };
                    send(&mut stream, status, "text/plain", message.as_bytes(), head_only);
                }
            }
        }
        Kind::Segment | Kind::Resource => {
            let mut started = false;
            let relayed = freeflix_http::block_on_io(async {
                let http = WreqHttpClient::new()?;
                let mut response = open_segment(&http, &session, &item, range.as_deref()).await?;
                let length = response
                    .length
                    .map_or(String::new(), |length| format!("Content-Length: {length}\r\n"));
                let status = match response.status {
                    206 => "206 Partial Content",
                    _ => "200 OK",
                };
                let part = response
                    .header("content-range")
                    .map_or(String::new(), |part| format!("Content-Range: {part}\r\n"));
                let content_type = if key.ends_with(".mp4") {
                    "video/mp4"
                } else {
                    "video/mp2t"
                };
                let head = format!(
                    "HTTP/1.1 {status}\r\nContent-Type: {content_type}\r\n{length}{part}Connection: close\r\n\r\n"
                );
                started = true;
                stream.write_all(head.as_bytes())?;
                if !head_only {
                    loop {
                        let next = tokio::time::timeout(STALL, response.chunk()).await;
                        match next {
                            Ok(Ok(Some(piece))) => stream.write_all(&piece)?,
                            Ok(Ok(None)) => break,
                            Ok(Err(error)) => return Err(anyhow!(error)),
                            Err(_) => bail!("upstream segment timeout"),
                        }
                    }
                }
                anyhow::Ok(())
            });
            let failure = match relayed {
                Ok(inner) => inner.err(),
                Err(error) => Some(anyhow!(error)),
            };
            if let Some(error) = failure {
                // Once the headers are sent, closing is the only honest signal:
                // a message would be read as a piece of the video.
                if !started {
                    let message = format!("upstream unavailable: {error}");
                    send(
                        &mut stream,
                        "502 Bad Gateway",
                        "text/plain",
                        message.as_bytes(),
                        head_only,
                    );
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::AtomicUsize;

    struct Upstream {
        url: String,
        requests: Arc<Mutex<Vec<Vec<u8>>>>,
        thread: Option<thread::JoinHandle<()>>,
    }

    impl Upstream {
        fn start(connections: usize) -> Self {
            let listener = TcpListener::bind(("127.0.0.1", 0)).unwrap();
            let address = listener.local_addr().unwrap();
            let requests = Arc::new(Mutex::new(Vec::new()));
            let record = requests.clone();
            let expected = AtomicUsize::new(connections);
            let thread = thread::spawn(move || {
                while expected.load(Ordering::Relaxed) > 0 {
                    let Ok((mut stream, _)) = listener.accept() else { break };
                    expected.fetch_sub(1, Ordering::Relaxed);
                    let mut buf = vec![0u8; 8192];
                    let n = stream.read(&mut buf).unwrap_or(0);
                    let request = buf[..n].to_vec();
                    let line = String::from_utf8_lossy(&request)
                        .lines()
                        .next()
                        .unwrap_or_default()
                        .to_string();
                    record.lock().unwrap().push(request);
                    let (status, content_type, body): (&str, &str, Vec<u8>) =
                        if line.contains("/master.m3u8") {
                            (
                                "200 OK",
                                "application/vnd.apple.mpegurl",
                                b"#EXTM3U\n#EXT-X-STREAM-INF:BANDWIDTH=285120,RESOLUTION=\"640x360\",NAME=\"360p\"\nvariant.php?token=1\n".to_vec(),
                            )
                        } else if line.contains("/variant.php") {
                            (
                                "200 OK",
                                "application/vnd.apple.mpegurl",
                                b"#EXTM3U\n#EXT-X-VERSION:3\n#EXT-X-TARGETDURATION:6\n#EXTINF:6.0,\nseg.pdf?x=1\n#EXT-X-ENDLIST\n".to_vec(),
                            )
                        } else if line.contains("/seg.pdf") {
                            let mut body = vec![0u8; 188 * 2];
                            body[0] = 0x47;
                            body[188] = 0x47;
                            ("200 OK", "application/pdf", body)
                        } else {
                            ("404 Not Found", "text/plain", b"missing".to_vec())
                        };
                    let response = format!(
                        "HTTP/1.1 {status}\r\nContent-Type: {content_type}\r\n\
                         Content-Length: {}\r\nConnection: close\r\n\r\n",
                        body.len()
                    );
                    let _ = stream.write_all(response.as_bytes());
                    let _ = stream.write_all(&body);
                }
            });
            Self {
                url: format!("http://{address}/master.m3u8"),
                requests,
                thread: Some(thread),
            }
        }

        fn join(mut self) -> Vec<Vec<u8>> {
            if let Some(thread) = self.thread.take() {
                thread.join().unwrap();
            }
            self.requests.lock().unwrap().clone()
        }
    }

    fn local_get(url: &str) -> (String, Vec<u8>) {
        let parsed = url::Url::parse(url).unwrap();
        let host = parsed.host_str().unwrap();
        let port = parsed.port().unwrap();
        let mut stream = TcpStream::connect((host, port)).unwrap();
        let mut path = parsed.path().to_string();
        if let Some(query) = parsed.query() {
            path.push('?');
            path.push_str(query);
        }
        write!(
            stream,
            "GET {path} HTTP/1.1\r\nHost: {host}:{port}\r\nConnection: close\r\n\r\n"
        )
        .unwrap();
        let mut raw = Vec::new();
        stream.read_to_end(&mut raw).unwrap();
        let split = raw
            .windows(4)
            .position(|window| window == b"\r\n\r\n")
            .unwrap();
        let head = String::from_utf8_lossy(&raw[..split]).to_string();
        let body = raw[split + 4..].to_vec();
        (head, body)
    }

    fn referer_line(request: &[u8], expected: &str) {
        let lower: Vec<u8> = request
            .iter()
            .map(|byte| byte.to_ascii_lowercase())
            .collect();
        let needle = b"referer: ";
        let start = lower
            .windows(needle.len())
            .position(|window| window == needle)
            .expect("referer header");
        let value_start = start + needle.len();
        let end = lower[value_start..]
            .windows(2)
            .position(|window| window == b"\r\n")
            .map(|offset| value_start + offset)
            .unwrap_or(request.len());
        assert_eq!(&request[value_start..end], expected.as_bytes());
    }

    #[test]
    fn proxy_rewrites_uris_and_sends_exact_utf8_headers() {
        let upstream = Upstream::start(3);
        let referer = "http://yacinneeee.live\u{2060}\u{200d}\u{2060}\u{3164}\u{200c}\u{2060}\u{200d}\u{2060}";
        let headers = vec![
            ("Referer".to_string(), referer.to_string()),
            ("User-Agent".to_string(), "test-agent".to_string()),
        ];
        let local = publish(&upstream.url, &headers).unwrap();

        let (head, master) = local_get(&local);
        assert!(head.starts_with("HTTP/1.1 200"));
        let master = String::from_utf8(master).unwrap();
        assert!(master.contains("#EXT-X-STREAM-INF"));
        let variant = master
            .lines()
            .find(|line| !line.is_empty() && !line.starts_with('#'))
            .unwrap();
        assert!(variant.ends_with(".m3u8") && variant.starts_with("/live/"));
        let variant_url = url::Url::parse(&local).unwrap().join(variant).unwrap().to_string();

        let (_, media) = local_get(&variant_url);
        let media = String::from_utf8(media).unwrap();
        let segment = media
            .lines()
            .find(|line| !line.is_empty() && !line.starts_with('#'))
            .unwrap();
        assert!(segment.ends_with(".ts") && segment.starts_with("/live/"));
        let segment_url = url::Url::parse(&local).unwrap().join(segment).unwrap().to_string();

        let (head, body) = local_get(&segment_url);
        assert!(head.contains("Content-Type: video/mp2t"));
        let mut expected = vec![0u8; 188 * 2];
        expected[0] = 0x47;
        expected[188] = 0x47;
        assert_eq!(body, expected);

        // Read again at once: nothing more is asked upstream.
        let (head, again) = local_get(&local);
        assert!(head.starts_with("HTTP/1.1 200"));
        assert_eq!(String::from_utf8(again).unwrap(), master);

        let requests = upstream.join();
        assert_eq!(requests.len(), 3);
        for request in &requests {
            referer_line(request, referer);
        }
    }

    fn session(headers: Vec<(String, String)>) -> Session {
        Session {
            token: "t".into(),
            origin: "http://127.0.0.1:1/live.m3u8".into(),
            headers,
            state: Mutex::new(State {
                items: HashMap::new(),
                keys: HashMap::new(),
                segments: VecDeque::new(),
                playlists: VecDeque::new(),
                lists: HashMap::new(),
                next: 0,
            }),
            refused: AtomicBool::new(false),
        }
    }

    #[test]
    fn a_piece_keeps_its_name_when_the_playlist_is_read_again() {
        let session = session(Vec::new());
        let head = "#EXTM3U\n#EXT-X-KEY:METHOD=AES-128,URI=\"k.bin\"\n";
        let first = rewrite_playlist(
            &session,
            "http://h/a/live.m3u8",
            &format!("{head}#EXTINF:6,\n1.pdf\n#EXTINF:6,\n2.pdf\n"),
        )
        .unwrap();
        let second = rewrite_playlist(
            &session,
            "http://h/a/live.m3u8",
            &format!("{head}#EXTINF:6,\n2.pdf\n#EXTINF:6,\n3.pdf\n"),
        )
        .unwrap();
        let lines = |text: &str| text.lines().map(str::to_string).collect::<Vec<_>>();
        let (first, second) = (lines(&first), lines(&second));
        assert_eq!(first[1], second[1]);
        assert_eq!(first[5], second[3]);
        assert_ne!(first[5], second[5]);
        assert_eq!(session.state.lock().unwrap().items.len(), 4);
    }

    #[test]
    fn signed_lists_do_not_pile_up() {
        let session = session(Vec::new());
        for turn in 0..200 {
            let list = format!("#EXTM3U\n#EXT-X-STREAM-INF:BANDWIDTH=1\nhd.m3u8?t={turn}\n");
            rewrite_playlist(&session, "http://h/live.m3u8", &list).unwrap();
        }
        let state = session.state.lock().unwrap();
        assert_eq!(state.items.len(), KEPT_PLAYLISTS);
        assert_eq!(state.keys.len(), KEPT_PLAYLISTS);
    }

    /// Answers with what `page` says for a path, 404 for the rest.
    fn site(page: fn(&str) -> Option<String>) -> String {
        let server = TcpListener::bind("127.0.0.1:0").unwrap();
        let address = format!("http://{}", server.local_addr().unwrap());
        thread::spawn(move || {
            for mut stream in server.incoming().flatten() {
                let mut request = [0u8; 4096];
                let size = stream.read(&mut request).unwrap_or(0);
                let request = String::from_utf8_lossy(&request[..size]).to_string();
                let path = request.split(' ').nth(1).unwrap_or_default().to_string();
                match page(&path) {
                    Some(body) => send(&mut stream, "200 OK", "text/plain", body.as_bytes(), false),
                    None => send(&mut stream, "404 Not Found", "text/plain", b"", false),
                }
            }
        });
        address
    }

    #[test]
    fn a_refused_link_is_known_at_once() {
        let site = site(|_| None);
        let local = publish(&format!("{site}/live.m3u8"), &[]).unwrap();
        assert!(!refused(&local));
        let (head, _) = local_get(&local);
        assert!(head.starts_with("HTTP/1.1 404"), "{head}");
        assert!(refused(&local));
        assert!(!refused("https://elsewhere/live.m3u8"));
    }

    #[tokio::test]
    async fn dead_leading_pieces_are_removed_and_healthy_lists_stay_whole() {
        let list = "#EXTM3U\n#EXT-X-VERSION:3\n#EXT-X-MEDIA-SEQUENCE:3754\n\
                    #EXTINF:6,\n1.ts\n#EXTINF:6,\n2.ts\n#EXTINF:6,\n3.ts\n\
                    #EXTINF:6,\n4.ts\n#EXTINF:6,\n5.ts\n";
        let dead = site(|path| match path {
            "/1.ts" | "/2.ts" => None,
            _ => Some("x".into()),
        });
        let http = WreqHttpClient::new().unwrap();
        let pruned = prune_live_prefix(&http, &[], list, &format!("{dead}/live.m3u8")).await;
        assert!(pruned.contains("#EXT-X-MEDIA-SEQUENCE:3756"), "{pruned}");
        let pieces: Vec<&str> = pruned
            .lines()
            .map(str::trim)
            .filter(|line| !line.is_empty() && !line.starts_with('#'))
            .collect();
        assert_eq!(pieces, vec!["3.ts", "4.ts", "5.ts"]);

        let healthy = site(|_| Some("x".into()));
        let kept = prune_live_prefix(&http, &[], list, &format!("{healthy}/live.m3u8")).await;
        assert_eq!(kept, list);
        let complete = format!("{list}#EXT-X-ENDLIST\n");
        let vod = prune_live_prefix(&http, &[], &complete, &format!("{dead}/live.m3u8")).await;
        assert_eq!(vod, complete);

        // A full ten-piece live window is never shortened, even if its old
        // first pieces no longer answer: phone players need that buffer.
        let full = "#EXTM3U\n#EXT-X-MEDIA-SEQUENCE:10\n".to_string()
            + &(1..=10)
                .map(|number| format!("#EXTINF:6,\n{number}.ts\n"))
                .collect::<String>();
        assert_eq!(
            prune_live_prefix(&http, &[], &full, &format!("{dead}/live.m3u8")).await,
            full
        );

        let server = site(|path| match path {
            "/live.m3u8" => Some(
                "#EXTM3U\n#EXT-X-VERSION:3\n#EXT-X-MEDIA-SEQUENCE:3754\n\
                 #EXTINF:6,\n1.ts\n#EXTINF:6,\n2.ts\n#EXTINF:6,\n3.ts\n\
                 #EXTINF:6,\n4.ts\n#EXTINF:6,\n5.ts\n"
                    .into(),
            ),
            "/1.ts" | "/2.ts" => None,
            _ => Some("x".into()),
        });
        let local = publish(&format!("{server}/live.m3u8"), &[]).unwrap();
        let (head, body) = local_get(&local);
        assert!(head.starts_with("HTTP/1.1 200"), "{head}");
        let body = String::from_utf8(body).unwrap();
        assert!(body.contains("#EXT-X-MEDIA-SEQUENCE:3756"), "{body}");
        let pieces: Vec<&str> = body
            .lines()
            .map(str::trim)
            .filter(|line| !line.is_empty() && !line.starts_with('#'))
            .collect();
        assert_eq!(pieces.len(), 3);
        assert!(pieces.iter().all(|piece| piece.ends_with(".ts")));
    }

    #[test]
    fn a_missing_piece_is_never_replaced_by_another() {
        let site = site(|path| match path {
            "/live.m3u8" => Some("#EXTM3U\n#EXTINF:6,\n1.ts?t=new\n#EXTINF:6,\n9.ts?t=new\n".into()),
            "/1.ts?t=new" => Some("one".into()),
            "/9.ts?t=new" => Some("nine".into()),
            _ => None,
        });
        let parent = format!("{site}/live.m3u8");
        let local = publish(&parent, &[]).unwrap();
        let token = local.rsplit('/').nth(1).unwrap();
        let found = SESSIONS.lock().unwrap().iter().find(|s| s.token == token).cloned().unwrap();
        let ask = |piece: &str| {
            let url = format!("{site}/{piece}");
            let key = register(&mut found.state.lock().unwrap(), url, Kind::Segment, &parent, false);
            local_get(&local.replace("index.m3u8", &key))
        };
        // Signed again: the same piece. Gone: nothing else in its place.
        assert_eq!(ask("1.ts?t=old").1, b"one");
        assert!(ask("5.ts?t=old").0.starts_with("HTTP/1.1 502"));
    }

    #[test]
    fn fragmented_pieces_are_named_after_their_content() {
        let text = rewrite_playlist(
            &session(Vec::new()),
            "http://h/live.m3u8",
            "#EXTM3U\n#EXT-X-MAP:URI=\"init\"\n#EXTINF:6,\n1\n",
        )
        .unwrap();
        assert!(text.contains(".mp4\"") && text.trim_end().ends_with(".mp4"));
    }

    #[test]
    fn a_dead_host_gives_a_real_error_answer() {
        let local = publish("http://127.0.0.1:1/live.m3u8", &[]).unwrap();
        let (head, _) = local_get(&local);
        assert!(head.starts_with("HTTP/1.1 502"), "{head}");
        let token = local.rsplit('/').nth(1).unwrap();
        let found = SESSIONS
            .lock()
            .unwrap()
            .iter()
            .find(|session| session.token == token)
            .cloned()
            .unwrap();
        let key = register(
            &mut found.state.lock().unwrap(),
            "http://127.0.0.1:1/1.ts".into(),
            Kind::Segment,
            "http://127.0.0.1:1/live.m3u8",
            false,
        );
        let (head, _) = local_get(&local.replace("index.m3u8", &key));
        assert!(head.starts_with("HTTP/1.1 502"), "{head}");
    }

    #[tokio::test]
    #[ignore]
    async fn real_live_stream_smoke() {
        let http: Arc<dyn HttpClient> = Arc::new(WreqHttpClient::new().unwrap());
        let events = crate::live::events(&http).await.expect("live events");
        let event = events.first().expect("a live event");
        let streams = crate::live::streams(&http, &event.id)
            .await
            .expect("live streams");
        let stream = streams.first().expect("a stream");
        eprintln!("event={} {} vs {}", event.id, event.home, event.away);
        eprintln!("stream={} url={}", stream.name, stream.url);
        let local = publish(&stream.url, &stream.headers).expect("publish");
        eprintln!("local={local}");
        let probe = crate::api::media::probe_stream_inner(&local, &[], 1080, 0, "")
            .await
            .expect("probe local proxy");
        eprintln!(
            "probe variants={} checked={} play={}",
            probe.variants.len(),
            probe.checked,
            probe.play_url
        );
        assert!(!probe.variants.is_empty());
        assert!(probe.checked.starts_with("http://127.0.0.1:"));
        let variant = url::Url::parse(&probe.checked).unwrap();
        let path = format!(
            "{}{}",
            variant.path(),
            variant
                .query()
                .map(|query| format!("?{query}"))
                .unwrap_or_default()
        );
        let _ = path;
        let (_, media) = local_get(&probe.checked);
        let media = String::from_utf8(media).expect("media playlist");
        let segment = media
            .lines()
            .find(|line| !line.is_empty() && !line.starts_with('#'))
            .expect("a segment");
        let segment_url = url::Url::parse(&probe.checked)
            .unwrap()
            .join(segment)
            .unwrap()
            .to_string();
        let (head, body) = local_get(&segment_url);
        eprintln!("segment head={:?} bytes={} first={:02x?}", head.lines().next(), body.len(), &body[..body.len().min(4)]);
        assert!(head.starts_with("HTTP/1.1 200"));
        assert!(body.len() > 1000);
        if std::env::var("CHECK_MPV").is_ok() {
            let status = std::process::Command::new("timeout")
                .args([
                    "25",
                    "mpv",
                    "--no-config",
                    "--vo=null",
                    "--ao=null",
                    "--frames=40",
                    "--really-quiet",
                ])
                .arg(&probe.play_url)
                .status()
                .expect("mpv");
            eprintln!("mpv status={status}");
            assert!(status.success());
        }
    }

    #[tokio::test]
    async fn probe_accepts_the_local_master() {
        let upstream = Upstream::start(3);
        let referer = "http://yacinneeee.live\u{2060}\u{200d}\u{2060}\u{3164}\u{200c}\u{2060}\u{200d}\u{2060}";
        let local = publish(&upstream.url, &[("Referer".to_string(), referer.to_string())]).unwrap();
        let probe = crate::api::media::probe_stream_inner(&local, &[], 1080, 0, "")
            .await
            .expect("probe through local proxy");
        assert_eq!(probe.variants.len(), 1);
        assert_eq!(probe.variants[0].height, 360);
        assert!(probe.checked.starts_with("http://127.0.0.1:"));
        assert!(probe.play_url.starts_with("http://127.0.0.1:"));
        assert_eq!(upstream.join().len(), 3);
    }
}
