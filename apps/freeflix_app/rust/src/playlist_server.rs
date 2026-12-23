//! Hands mpv the HLS playlists that were already downloaded.
//!
//! The playlist of a film weighs half a megabyte and can take several seconds;
//! checking a player has just fetched it. It is served once more from this
//! computer, to this computer only, so that mpv goes straight to the video.

use std::collections::VecDeque;
use std::io::{BufRead, BufReader, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Mutex, OnceLock};
use std::thread;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use freeflix_http::WreqHttpClient;

use crate::disguise;

const KEPT: usize = 48;
static NEXT: AtomicU64 = AtomicU64::new(0);

static PLAYLISTS: Mutex<VecDeque<(String, String)>> = Mutex::new(VecDeque::new());

/// Address of `body` for mpv, or `None` for a live playlist (it changes all
/// the time) and when no port can be opened.
pub(crate) fn publish(address: &str, body: &str) -> Option<String> {
    if !body.contains("#EXT-X-ENDLIST") {
        return None;
    }
    store(with_full_addresses(address, body)?)
}

/// Like [`publish`], for pieces hidden behind a picture: they come through
/// here and lose it on the way.
pub(crate) fn publish_undisguised(
    address: &str,
    body: &str,
    headers: &[(String, String)],
) -> Option<String> {
    if !body.contains("#EXT-X-ENDLIST") {
        return None;
    }
    let port = port()?;
    let id = NEXT.fetch_add(1, Ordering::Relaxed).to_string();
    let mut pieces = Vec::new();
    let mut relayed = String::new();
    for line in with_full_addresses(address, body)?.lines() {
        if line.starts_with('#') {
            relayed.push_str(line);
        } else {
            relayed.push_str(&format!("http://127.0.0.1:{port}/piece/{id}/{}.ts", pieces.len()));
            pieces.push(line.to_string());
        }
        relayed.push('\n');
    }
    let mut all = RELAYS.lock().ok()?;
    all.push_back(Relay { id, headers: headers.to_vec(), pieces });
    while all.len() > KEPT {
        all.pop_front();
    }
    drop(all);
    store(relayed)
}

struct Relay {
    id: String,
    headers: Vec<(String, String)>,
    pieces: Vec<String>,
}

static RELAYS: Mutex<VecDeque<Relay>> = Mutex::new(VecDeque::new());

/// Send a piece to mpv as it arrives, without the picture before it.
fn relay(stream: &mut TcpStream, path: &str) -> anyhow::Result<()> {
    let (id, number) = path.split_once('/').unwrap_or_default();
    let number: usize = number.trim_end_matches(".ts").parse()?;
    let found = RELAYS.lock().ok().and_then(|all| {
        let relay = all.iter().find(|relay| relay.id == id)?;
        Some((relay.pieces.get(number)?.clone(), relay.headers.clone()))
    });
    let Some((url, headers)) = found else {
        stream.write_all(NOT_FOUND)?;
        return Ok(());
    };
    freeflix_http::block_on_io(async {
        let pairs: Vec<(&str, &str)> =
            headers.iter().map(|(name, value)| (name.as_str(), value.as_str())).collect();
        let mut response = WreqHttpClient::new()?.open(&url, &pairs).await?;
        let mut start = Vec::new();
        while start.len() < disguise::SEARCHED {
            let Some(piece) = tokio::time::timeout(STALL, response.chunk()).await?? else { break };
            start.extend_from_slice(&piece);
            if disguise::video_start(&start).is_some() {
                break;
            }
        }
        let Some(cut) = disguise::video_start(&start).filter(|_| matches!(response.status, 200 | 206))
        else {
            stream.write_all(NOT_FOUND)?;
            return Ok(());
        };
        // With its length, mpv notices a piece cut on the way and asks again.
        let length = response
            .length
            .map_or(String::new(), |length| format!("Content-Length: {}\r\n", length - cut as u64));
        stream.write_all(
            format!("HTTP/1.1 200 OK\r\nContent-Type: video/mp2t\r\n{length}Connection: close\r\n\r\n")
                .as_bytes(),
        )?;
        stream.write_all(&start[cut..])?;
        while let Some(piece) = tokio::time::timeout(STALL, response.chunk()).await?? {
            stream.write_all(&piece)?;
        }
        anyhow::Ok(())
    })?
}

const STALL: Duration = Duration::from_secs(20);
const NOT_FOUND: &[u8] = b"HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n";

/// One playlist made of a picture and its separate sound.
pub(crate) fn publish_pair(video: &str, sound: &str) -> Option<String> {
    store(format!(
        "#EXTM3U\n#EXT-X-MEDIA:TYPE=AUDIO,GROUP-ID=\"a\",NAME=\"a\",DEFAULT=YES,\
         AUTOSELECT=YES,URI=\"{sound}\"\n#EXT-X-STREAM-INF:BANDWIDTH=1,AUDIO=\"a\"\n{video}\n"
    ))
}

fn store(body: String) -> Option<String> {
    let port = port()?;
    let nanos = SystemTime::now().duration_since(UNIX_EPOCH).ok()?.as_nanos();
    let mut all = PLAYLISTS.lock().ok()?;
    let path = format!("/{nanos:x}-{}.m3u8", NEXT.fetch_add(1, Ordering::Relaxed));
    all.push_back((path.clone(), body));
    while all.len() > KEPT {
        all.pop_front();
    }
    Some(format!("http://127.0.0.1:{port}{path}"))
}

fn with_full_addresses(address: &str, body: &str) -> Option<String> {
    let base = url::Url::parse(address).ok()?;
    let mut full = String::with_capacity(body.len() * 2);
    for line in body.lines().map(str::trim) {
        if line.is_empty() {
            continue;
        }
        if !line.starts_with('#') {
            full.push_str(base.join(line).ok()?.as_str());
        } else if let Some((before, (uri, after))) = line
            .split_once("URI=\"")
            .and_then(|(before, rest)| Some((before, rest.split_once('"')?)))
        {
            // Keys and initialisation segments.
            full.push_str(&format!("{before}URI=\"{}\"{after}", base.join(uri).ok()?));
        } else {
            full.push_str(line);
        }
        full.push('\n');
    }
    Some(full)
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

fn answer(mut stream: TcpStream) {
    let _ = stream.set_read_timeout(Some(Duration::from_secs(5)));
    let Ok(copy) = stream.try_clone() else { return };
    let mut lines = BufReader::new(copy).lines().map_while(Result::ok);
    let request = lines.next().unwrap_or_default();
    // Read the headers to the end: closing earlier would reset the connection.
    for line in lines {
        if line.is_empty() {
            break;
        }
    }
    let path = request.split_whitespace().nth(1).unwrap_or_default();
    if let Some(piece) = path.strip_prefix("/piece/") {
        // mpv closes the connection when the viewer moves elsewhere.
        let _ = relay(&mut stream, piece);
        return;
    }
    let body = PLAYLISTS.lock().ok().and_then(|all| {
        all.iter()
            .find(|(known, _)| known == path)
            .map(|(_, body)| body.clone())
    });
    let (status, body) = match body {
        Some(body) => ("200 OK", body),
        None => ("404 Not Found", String::new()),
    };
    let head = format!(
        "HTTP/1.1 {status}\r\nContent-Type: application/vnd.apple.mpegurl\r\n\
         Content-Length: {}\r\nConnection: close\r\n\r\n",
        body.len()
    );
    let _ = stream.write_all(head.as_bytes());
    if !request.starts_with("HEAD") {
        let _ = stream.write_all(body.as_bytes());
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Read;

    #[test]
    fn playlist_is_served_with_full_addresses() {
        let body = "#EXTM3U\n#EXT-X-KEY:METHOD=AES-128,URI=\"k.bin\",IV=0x1\n#EXTINF:5,\n../a/1.ts\n#EXT-X-ENDLIST\n";
        let url = publish("https://h.example/v/hd/p.m3u8?t=1", body).unwrap();
        let rest = url.strip_prefix("http://").unwrap();
        let (host, path) = rest.split_once('/').unwrap();
        let mut stream = TcpStream::connect(host).unwrap();
        write!(stream, "GET /{path} HTTP/1.1\r\nHost: {host}\r\n\r\n").unwrap();
        let mut answer = String::new();
        stream.read_to_string(&mut answer).unwrap();
        assert!(answer.starts_with("HTTP/1.1 200"));
        assert!(answer.contains("URI=\"https://h.example/v/hd/k.bin\",IV=0x1"));
        assert!(answer.contains("\nhttps://h.example/v/a/1.ts\n"));
        assert!(publish("https://h.example/p.m3u8", "#EXTM3U\n1.ts\n").is_none());
    }

    #[test]
    fn hidden_pieces_lose_their_picture() {
        let mut video = vec![0u8; 188 * 6];
        video.iter_mut().step_by(188).for_each(|byte| *byte = 0x47);
        let mut hidden = b"\x89PNG picture".to_vec();
        hidden.extend(&video);
        let host = TcpListener::bind("127.0.0.1:0").unwrap();
        let address = format!("http://{}/v/p.m3u8", host.local_addr().unwrap());
        let server = thread::spawn(move || {
            let (mut stream, _) = host.accept().unwrap();
            let mut request = [0u8; 2048];
            let read = stream.read(&mut request).unwrap();
            let head = format!("HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n", hidden.len());
            stream.write_all(head.as_bytes()).unwrap();
            stream.write_all(&hidden).unwrap();
            String::from_utf8_lossy(&request[..read]).to_lowercase()
        });
        let headers = [("Origin".to_string(), "https://o.example".to_string())];
        let list = "#EXTM3U\n#EXTINF:4,\na.png\n#EXT-X-ENDLIST\n";
        let get = |url: &str| {
            let (host, path) = url.strip_prefix("http://").unwrap().split_once('/').unwrap();
            let mut stream = TcpStream::connect(host).unwrap();
            write!(stream, "GET /{path} HTTP/1.1\r\nHost: {host}\r\n\r\n").unwrap();
            let mut answer = Vec::new();
            stream.read_to_end(&mut answer).unwrap();
            answer
        };
        let published = get(&publish_undisguised(&address, list, &headers).unwrap());
        let published = String::from_utf8(published).unwrap();
        let piece = published.lines().find(|line| line.contains("/piece/")).unwrap();
        assert!(get(piece).ends_with(&[b"\r\n\r\n", &video[..]].concat()));
        let asked = server.join().unwrap();
        assert!(asked.contains("get /v/a.png") && asked.contains("origin: https://o.example"));
        assert!(get(&piece.replace("/0.ts", "/9.ts")).starts_with(b"HTTP/1.1 404"));
    }
}
