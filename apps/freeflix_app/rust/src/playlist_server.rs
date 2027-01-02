//! Hands mpv the HLS playlists that were already downloaded.
//!
//! The playlist of a film weighs half a megabyte and can take several seconds;
//! checking a player has just fetched it. It is served once more from this
//! computer, to this computer only, so that mpv goes straight to the video.

use std::collections::VecDeque;
use std::io::{BufRead, BufReader, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::thread;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use crate::ahead::{Ahead, Served};
use crate::level::Level;

const KEPT: usize = 48;
static NEXT: AtomicU64 = AtomicU64::new(0);

static PLAYLISTS: Mutex<VecDeque<(String, String)>> = Mutex::new(VecDeque::new());

/// Address of `body` for mpv, or `None` for a live playlist (it changes all
/// the time) and when no port can be opened. Its pieces come through here,
/// several at once.
pub(crate) fn publish(address: &str, body: &str, headers: &[(String, String)]) -> Option<String> {
    if !body.contains("#EXT-X-ENDLIST") {
        return None;
    }
    let full = with_full_addresses(address, body)?;
    let pieces = full.lines().filter(|line| !line.starts_with('#'));
    // Parts of one file, or a film in one or two pieces: too big to be kept.
    let simple = !body.contains("#EXT-X-BYTERANGE")
        && pieces.clone().count() > 2
        && pieces.clone().all(|piece| piece.starts_with("http"));
    match simple.then(|| through_here(address, &full, headers, false)).flatten() {
        Some(relayed) => store(relayed),
        None => store(full),
    }
}

/// Like [`publish`], for pieces hidden behind a picture: they lose it on the
/// way.
pub(crate) fn publish_undisguised(
    address: &str,
    body: &str,
    headers: &[(String, String)],
) -> Option<String> {
    if !body.contains("#EXT-X-ENDLIST") {
        return None;
    }
    store(through_here(address, &with_full_addresses(address, body)?, headers, true)?)
}

/// The playlist with every piece asked to this computer.
fn through_here(address: &str, full: &str, headers: &[(String, String)], hidden: bool) -> Option<String> {
    let port = port()?;
    let id = NEXT.fetch_add(1, Ordering::Relaxed).to_string();
    // ffmpeg refuses pieces whose name does not match their content.
    let ending = if full.contains("#EXT-X-MAP") { "mp4" } else { "ts" };
    let level = Level::read(address, full, hidden);
    let mut count = 0;
    let mut relayed = String::with_capacity(full.len());
    for line in full.lines() {
        if line.starts_with("#EXT-X-KEY:") {
            if level.opened_here() {
                continue;
            }
            relayed.push_str(&key_through_here(line, headers, port));
        } else if line.starts_with('#') {
            relayed.push_str(line);
        } else {
            relayed.push_str(&format!(
                "http://127.0.0.1:{port}/piece/{id}/{count}.{ending}"
            ));
            count += 1;
        }
        relayed.push('\n');
    }
    let mut all = RELAYS.lock().ok()?;
    all.push_back((id, Ahead::new(level, headers.to_vec(), hidden)));
    while all.len() > KEPT {
        // Never the one being watched: a season being downloaded asks for many.
        let idle = all.iter().position(|(_, ahead)| Arc::strong_count(ahead) == 1).unwrap_or(0);
        all.remove(idle);
    }
    Some(relayed)
}

/// Some hosts give the key of a video to a browser only: it is asked for like
/// the pieces, not by mpv.
fn key_through_here(line: &str, headers: &[(String, String)], port: u16) -> String {
    let found = line.split_once("URI=\"").and_then(|(before, rest)| {
        let (url, after) = rest.split_once('"')?;
        (line.contains("METHOD=AES-128") && url.starts_with("http")).then_some((before, url, after))
    });
    let (Some((before, url, after)), Ok(mut all)) = (found, KEYS.lock()) else {
        return line.to_string();
    };
    // Often the same one for the whole film, repeated before each piece.
    let id = match all.iter().find(|key| key.url == url && key.headers == headers) {
        Some(key) => key.id,
        None => {
            let id = NEXT.fetch_add(1, Ordering::Relaxed);
            all.push_back(Arc::new(Key {
                id,
                url: url.to_string(),
                headers: headers.to_vec(),
                bytes: Mutex::new(Vec::new()),
            }));
            while all.len() > KEPT_KEYS {
                all.pop_front();
            }
            id
        }
    };
    format!("{before}URI=\"http://127.0.0.1:{port}/key/{id}\"{after}")
}

struct Key {
    id: u64,
    url: String,
    headers: Vec<(String, String)>,
    bytes: Mutex<Vec<u8>>,
}

/// A few films whose key changes all along.
const KEPT_KEYS: usize = 4096;
static KEYS: Mutex<VecDeque<Arc<Key>>> = Mutex::new(VecDeque::new());

fn give_key(stream: &mut TcpStream, id: &str) {
    let id = id.parse::<u64>().ok();
    let key = KEYS
        .lock()
        .ok()
        .and_then(|all| all.iter().find(|key| Some(key.id) == id).cloned());
    let Some(key) = key else {
        let _ = stream.write_all(NOT_FOUND);
        return;
    };
    let mut kept = key.bytes.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
    if kept.is_empty() {
        *kept = fetch_key(&key).unwrap_or_default();
    }
    let head = if kept.is_empty() {
        // mpv may have better luck.
        format!("HTTP/1.1 302 Found\r\nLocation: {}\r\nContent-Length: 0\r\nConnection: close\r\n\r\n", key.url)
    } else {
        format!("HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n", kept.len())
    };
    let _ = stream.write_all(&[head.as_bytes(), &kept[..]].concat());
}

fn fetch_key(key: &Key) -> Option<Vec<u8>> {
    let asked = freeflix_http::block_on_io(ask_key(&key.url, &key.headers)).ok()?;
    asked.ok().map(|key| key.to_vec())
}

/// The key, or the status of the refusal: 0 when nobody answers.
pub(crate) async fn ask_key(url: &str, headers: &[(String, String)]) -> Result<[u8; 16], u16> {
    let http = freeflix_http::WreqHttpClient::new().map_err(|_| 0u16)?;
    let pairs: Vec<(&str, &str)> =
        headers.iter().map(|(name, value)| (name.as_str(), value.as_str())).collect();
    let asked = tokio::time::timeout(Duration::from_secs(8), async {
        let answer = http.open(url, &pairs).await.map_err(|_| 0u16)?;
        if answer.status != 200 {
            return Err(answer.status.max(400));
        }
        answer.bytes().await.map_err(|_| 0)
    });
    let bytes = asked.await.unwrap_or(Err(0))?;
    // Never the page of an error.
    bytes.try_into().map_err(|_| 415)
}

static RELAYS: Mutex<VecDeque<(String, Arc<Ahead>)>> = Mutex::new(VecDeque::new());

/// Send a piece to mpv as it arrives.
fn relay(stream: &mut TcpStream, path: &str, from: u64) {
    let early = path.ends_with("?early");
    let (id, number) = path.split_once('/').unwrap_or_default();
    let number = number.split('.').next().and_then(|number| number.parse::<usize>().ok());
    let found = RELAYS.lock().ok().and_then(|all| {
        all.iter().find(|(known, _)| known == id).map(|(_, ahead)| ahead.clone())
    });
    let served = match (found, number) {
        (Some(ahead), Some(number)) => ahead.serve(stream, number, from, early),
        _ => Served::Missing,
    };
    let _ = match served {
        Served::Sent => Ok(()),
        // mpv takes it there by itself, with the headers it was given.
        Served::Elsewhere(url) => stream.write_all(
            format!(
                "HTTP/1.1 302 Found\r\nLocation: {url}\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
            )
            .as_bytes(),
        ),
        Served::Missing => stream.write_all(NOT_FOUND),
    };
}

/// What feeds the playlist given at `address`, when its pieces come through
/// here. For a picture with its sound apart: the picture.
pub(crate) fn relay_of(address: &str) -> Option<Arc<Ahead>> {
    let mut address = address.to_string();
    for _ in 0..2 {
        let path = address.strip_prefix(&format!("http://127.0.0.1:{}", port()?))?.to_string();
        if let Some(piece) = path.strip_prefix("/piece/") {
            let id = piece.split('/').next()?;
            return RELAYS.lock().ok()?.iter().find(|(known, _)| known == id).map(|(_, ahead)| ahead.clone());
        }
        let all = PLAYLISTS.lock().ok()?;
        let (_, body) = all.iter().find(|(known, _)| *known == path)?;
        address = body.lines().find(|line| !line.is_empty() && !line.starts_with('#'))?.to_string();
    }
    let path = address.split_once("/piece/")?.1;
    let id = path.split('/').next()?;
    RELAYS.lock().ok()?.iter().find(|(known, _)| known == id).map(|(_, ahead)| ahead.clone())
}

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

pub(crate) fn with_full_addresses(address: &str, body: &str) -> Option<String> {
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

pub(crate) fn next_id() -> u64 {
    NEXT.fetch_add(1, Ordering::Relaxed)
}

/// Address of this path for mpv.
pub(crate) fn here(path: &str) -> Option<String> {
    Some(format!("http://127.0.0.1:{}{path}", port()?))
}

/// The film behind this address, when it is made of one file.
pub(crate) fn whole_of(address: &str) -> Option<Arc<crate::whole::Whole>> {
    crate::whole::find(address.strip_prefix(&here("")?)?)
}

/// What was only checked, and will not be watched: it must not take the place
/// of a film on pause.
pub(crate) fn forget(address: &str) {
    if let Some(whole) = whole_of(address) {
        crate::whole::forget(&whole);
        return;
    }
    let Some(path) = here("").and_then(|here| address.strip_prefix(&here)) .map(str::to_string) else { return };
    let body = PLAYLISTS.lock().ok().and_then(|mut all| {
        let index = all.iter().position(|(known, _)| *known == path)?;
        all.remove(index).map(|(_, body)| body)
    });
    for line in body.unwrap_or_default().lines() {
        // Picture and sound are two other lists.
        let line = line.split_once("URI=\"").and_then(|(_, rest)| rest.split_once('"')).map_or(line, |(uri, _)| uri);
        if let Some((_, piece)) = line.split_once("/piece/").filter(|_| line.starts_with("http://127.0.0.1:")) {
            let id = piece.split('/').next().unwrap_or_default();
            if let Ok(mut all) = RELAYS.lock() {
                all.retain(|(known, _)| known != id);
            }
            return;
        }
        if line.starts_with("http://127.0.0.1:") {
            forget(line);
        }
    }
}

/// A film made of one file, through here.
pub(crate) fn publish_whole(url: &str, headers: &[(String, String)], size: u64, kind: &str) -> Option<String> {
    here(&format!("/file/{}/film.mp4", crate::whole::publish(url, headers, size, kind)?))
}

/// `?early=START,SHARE,MOST`: the first two between 0 and 1, then bytes.
fn give_whole(stream: &mut TcpStream, path: &str, from: Option<u64>) {
    let Some(whole) = crate::whole::find(path) else {
        let _ = stream.write_all(NOT_FOUND);
        return;
    };
    if let Some((_, early)) = path.split_once("?early=") {
        let mut asked = early.split(',').map(|part| part.parse::<f64>().unwrap_or(0.0));
        let mut next = || asked.next().unwrap_or(0.0);
        let done = whole.load(next(), next(), next() as u64);
        let status = if done { "200 OK" } else { "503 X" };
        let _ = write!(stream, "HTTP/1.1 {status}\r\nContent-Length: 0\r\nConnection: close\r\n\r\n");
        return;
    }
    if !whole.serve(stream, from.unwrap_or(0), from.is_some()) {
        let _ = write!(
            stream,
            "HTTP/1.1 302 Found\r\nLocation: {}\r\nContent-Length: 0\r\nConnection: close\r\n\r\n",
            whole.address()
        );
    }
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
    let mut range_from = None;
    for line in lines {
        if line.is_empty() {
            break;
        }
        let range = line.to_ascii_lowercase();
        if let Some(range) = range.strip_prefix("range:").and_then(|range| range.trim().strip_prefix("bytes=")) {
            range_from = range.split('-').next().and_then(|start| start.parse().ok());
        }
    }
    let from = range_from.unwrap_or(0);
    let path = request.split_whitespace().nth(1).unwrap_or_default();
    if path.starts_with("/file/") {
        give_whole(&mut stream, path, range_from);
        return;
    }
    if let Some(piece) = path.strip_prefix("/piece/") {
        relay(&mut stream, piece, from);
        return;
    }
    if let Some(id) = path.strip_prefix("/key/") {
        give_key(&mut stream, id);
        return;
    }
    let body = PLAYLISTS.lock().ok().and_then(|all| {
        all.iter()
            .find(|(known, _)| known == path)
            .map(|(_, body)| body.clone())
    });
    if let Some(ahead) = body.as_ref().and(port()).and_then(|port| relay_of(&format!("http://127.0.0.1:{port}{path}"))) {
        ahead.opened();
    }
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
        let url = publish("https://h.example/v/hd/p.m3u8?t=1", body, &[]).unwrap();
        let rest = url.strip_prefix("http://").unwrap();
        let (host, path) = rest.split_once('/').unwrap();
        let mut stream = TcpStream::connect(host).unwrap();
        write!(stream, "GET /{path} HTTP/1.1\r\nHost: {host}\r\n\r\n").unwrap();
        let mut answer = String::new();
        stream.read_to_string(&mut answer).unwrap();
        assert!(answer.starts_with("HTTP/1.1 200"));
        assert!(answer.contains("URI=\"https://h.example/v/hd/k.bin\",IV=0x1"));
        assert!(answer.contains("\nhttps://h.example/v/a/1.ts\n"));
        assert!(publish("https://h.example/p.m3u8", "#EXTM3U\n1.ts\n", &[]).is_none());
    }

    #[test]
    fn the_key_is_asked_once_and_not_by_mpv() {
        let host = TcpListener::bind("127.0.0.1:0").unwrap();
        let address = format!("http://{}/v/p.m3u8", host.local_addr().unwrap());
        let server = thread::spawn(move || {
            let (mut stream, _) = host.accept().unwrap();
            let mut request = [0u8; 2048];
            let read = stream.read(&mut request).unwrap();
            let answer = b"HTTP/1.1 200 OK\r\nContent-Length: 16\r\nConnection: close\r\n\r\n0123456789abcdef";
            stream.write_all(answer).unwrap();
            String::from_utf8_lossy(&request[..read]).to_lowercase()
        });
        let headers = [("Referer".to_string(), "https://o.example/".to_string())];
        // In fragments: those are left closed.
        let list = "#EXTM3U\n#EXT-X-MAP:URI=\"i.mp4\"\n\
            #EXT-X-KEY:METHOD=AES-128,URI=\"k.key?t=1\",IV=0x1\n#EXTINF:4,\n1.ts\n\
            #EXT-X-KEY:METHOD=AES-128,URI=\"k.key?t=1\",IV=0x2\n#EXTINF:4,\n2.ts\n#EXTINF:4,\n3.ts\n#EXT-X-ENDLIST\n";
        let get = |url: &str| {
            let (host, path) = url.strip_prefix("http://").unwrap().split_once('/').unwrap();
            let mut stream = TcpStream::connect(host).unwrap();
            write!(stream, "GET /{path} HTTP/1.1\r\nHost: {host}\r\n\r\n").unwrap();
            let mut answer = Vec::new();
            stream.read_to_end(&mut answer).unwrap();
            answer
        };
        let published = String::from_utf8(get(&publish(&address, list, &headers).unwrap())).unwrap();
        let keys: Vec<&str> = published
            .lines()
            .filter(|line| line.contains("-KEY:"))
            .filter_map(|line| line.split_once("URI=\"")?.1.split_once('"').map(|(url, _)| url))
            .collect();
        assert_eq!(keys.len(), 2);
        assert_eq!(keys[0], keys[1]);
        assert!(published.contains("\",IV=0x2"));
        for _ in 0..2 {
            assert!(get(keys[0]).ends_with(b"\r\n\r\n0123456789abcdef"));
        }
        let asked = server.join().unwrap();
        assert!(asked.contains("get /v/k.key?t=1") && asked.contains("referer: https://o.example/"));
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
