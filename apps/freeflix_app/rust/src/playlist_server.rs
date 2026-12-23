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
}
