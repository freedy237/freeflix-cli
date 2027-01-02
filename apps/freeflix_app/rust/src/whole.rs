//! A film made of one file, given to mpv through this computer.
//!
//! mpv would read it alone, but it gives up when the connection is lost, and
//! the beginning of the next episode could not wait for it here.

use std::collections::VecDeque;
use std::io::Write;
use std::net::TcpStream;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};

use freeflix_http::{StreamResponse, WreqHttpClient};

use crate::ahead::{has_left, received, Asking};

/// Smaller, it is not a film.
const LEAST: u64 = 2 << 20;
const KEPT: usize = 16;
const OPENING: Duration = Duration::from_secs(9);
const STALL: Duration = Duration::from_secs(8);
/// Between two tries while the connection is lost.
const BETWEEN: Duration = Duration::from_millis(1200);
/// A refused link may be replaced meanwhile, see [`Whole::renew`].
const REFUSED: Duration = Duration::from_secs(40);
/// What tells where everything is, when it comes first.
const HEAD: u64 = 3 << 20;
/// The same, at the end of the file.
const TAIL: u64 = 24 << 20;
/// Some hosts only know how to start from the beginning. Going further than
/// this for the first time would take minutes.
const FAR: u64 = 200 << 20;
/// A next episode that nobody opens gives its memory back.
const FORGOTTEN: Duration = Duration::from_secs(900);

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(|broken| broken.into_inner())
}

struct Link {
    url: String,
    headers: Vec<(String, String)>,
}

pub(crate) struct Whole {
    id: u64,
    size: u64,
    kind: String,
    link: Mutex<Link>,
    /// Loaded in advance: where each part starts, and its bytes.
    parts: Mutex<Vec<(u64, Arc<Vec<u8>>)>>,
    /// Something was given to mpv: from now on it waits.
    begun: AtomicBool,
    lost: Mutex<Option<Instant>>,
    used: Mutex<Instant>,
    /// The furthest byte given to mpv: the viewer may always come back there.
    reached: AtomicU64,
}

static ALL: Mutex<VecDeque<Arc<Whole>>> = Mutex::new(VecDeque::new());

/// Keep this file at hand; gives its number.
pub(crate) fn publish(url: &str, headers: &[(String, String)], size: u64, kind: &str) -> Option<u64> {
    if size < LEAST {
        return None;
    }
    let id = crate::playlist_server::next_id();
    let mut all = lock(&ALL);
    // The same film, whose link was found again.
    let same = all.iter().filter(|one| one.size == size);
    let reached = same.map(|one| one.reached.load(Ordering::Relaxed)).max().unwrap_or(0);
    all.push_back(Arc::new(Whole {
        id,
        size,
        kind: if kind.is_empty() { "video/mp4".into() } else { kind.into() },
        link: Mutex::new(Link { url: url.into(), headers: headers.to_vec() }),
        parts: Mutex::new(Vec::new()),
        begun: AtomicBool::new(false),
        lost: Mutex::new(None),
        used: Mutex::new(Instant::now()),
        reached: AtomicU64::new(reached),
    }));
    while all.len() > KEPT {
        // Never the one being watched.
        let idle = all.iter().position(|one| Arc::strong_count(one) == 1).unwrap_or(0);
        all.remove(idle);
    }
    Some(id)
}

pub(crate) fn forget(whole: &Arc<Whole>) {
    lock(&ALL).retain(|one| !Arc::ptr_eq(one, whole));
}

/// The file behind the path `/file/{id}/...` of this computer.
pub(crate) fn find(path: &str) -> Option<Arc<Whole>> {
    let id = path.strip_prefix("/file/")?.split(['/', '.', '?']).next()?.parse::<u64>().ok()?;
    lock(&ALL).iter().find(|one| one.id == id).cloned()
}

const NOT_THERE: &[u8] = b"HTTP/1.1 416 X\r\nContent-Length: 0\r\nConnection: close\r\n\r\n";

/// What an address did.
enum Answer {
    Open(StreamResponse),
    /// The whole file, whatever was asked.
    FromStart(StreamResponse),
    /// 0 when nobody answered.
    Refused(u16),
}

impl Whole {
    /// Read from the byte `at`, to the byte `end` when it is given.
    async fn open(&self, at: u64, end: Option<u64>) -> Answer {
        let (url, mut headers) = {
            let link = lock(&self.link);
            (link.url.clone(), link.headers.clone())
        };
        headers.retain(|(name, _)| !name.eq_ignore_ascii_case("range") && !name.eq_ignore_ascii_case("accept-encoding"));
        headers.push(("Accept-Encoding".into(), "identity".into()));
        headers.push(("Range".into(), format!("bytes={at}-{}", end.map_or(String::new(), |end| (end - 1).to_string()))));
        let pairs: Vec<(&str, &str)> =
            headers.iter().map(|(name, value)| (name.as_str(), value.as_str())).collect();
        let Ok(http) = WreqHttpClient::new() else { return Answer::Refused(0) };
        match tokio::time::timeout(OPENING, http.open(&url, &pairs)).await {
            Ok(Ok(answer)) if answer.status == 206 => {
                let same = answer
                    .header("content-range")
                    .and_then(|range| range.trim().strip_prefix("bytes ")?.split_once('-'))
                    .and_then(|(from, rest)| Some((from.trim().parse::<u64>().ok()?, rest.split_once('/')?.1)))
                    .is_none_or(|(from, total)| from == at && (total == "*" || total.trim().parse() == Ok(self.size)));
                // Another file behind the same address would be a mess.
                if same { Answer::Open(answer) } else { Answer::Refused(416) }
            }
            Ok(Ok(answer)) if answer.status == 200 && at == 0 => Answer::Open(answer),
            Ok(Ok(answer)) if answer.status == 200 && answer.length == Some(self.size) => Answer::FromStart(answer),
            Ok(Ok(answer)) => Answer::Refused(if answer.status < 400 { 416 } else { answer.status }),
            _ => Answer::Refused(0),
        }
    }

    fn touch(&self) {
        *lock(&self.used) = Instant::now();
    }

    /// Since when mpv waits for what does not come.
    pub(crate) fn lost(&self) -> Duration {
        lock(&self.lost).map_or(Duration::ZERO, |since| since.elapsed())
    }

    /// What is here from the byte `at`.
    fn ready(&self, at: u64) -> Option<(usize, Arc<Vec<u8>>)> {
        lock(&self.parts)
            .iter()
            .find(|(start, data)| (*start..*start + data.len() as u64).contains(&at))
            .map(|(start, data)| ((at - start) as usize, data.clone()))
    }

    /// Give mpv the file from the byte `from`; `ranged` when it asked for it.
    /// False when nothing was sent: its real address may do better.
    pub(crate) fn serve(&self, stream: &mut TcpStream, from: u64, ranged: bool) -> bool {
        freeflix_http::block_on_io(self.send(stream, from, ranged)).unwrap_or(false)
    }

    pub(crate) fn address(&self) -> String {
        lock(&self.link).url.clone()
    }

    fn head(&self, from: u64, ranged: bool) -> String {
        let (size, kind) = (self.size, &self.kind);
        let (status, range) = if ranged {
            ("206 Partial Content", format!("Content-Range: bytes {from}-{}/{size}\r\n", size - 1))
        } else {
            ("200 OK", String::new())
        };
        format!(
            "HTTP/1.1 {status}\r\nContent-Type: {kind}\r\nAccept-Ranges: bytes\r\n{range}\
             Content-Length: {}\r\nConnection: close\r\n\r\n",
            size - from
        )
    }

    async fn send(&self, stream: &mut TcpStream, from: u64, ranged: bool) -> bool {
        self.touch();
        if from >= self.size {
            let _ = stream.write_all(NOT_THERE);
            return true;
        }
        let (mut at, mut started) = (from, false);
        let mut source: Option<StreamResponse> = None;
        let mut tries = 0;
        let mut refused: Option<Instant> = None;
        // What already passed, on a host that always starts from the beginning.
        let mut skip = 0u64;
        let done = loop {
            if at >= self.size {
                break true;
            }
            let here = if source.is_none() { self.ready(at) } else { None };
            let chunk = if let Some((skip, data)) = here {
                let last = at + (data.len() - skip) as u64;
                let sent = self.give(stream, &mut started, from, ranged, &data[skip..]);
                if !sent {
                    break true;
                }
                // Read to its end: it will not be needed again.
                lock(&self.parts).retain(|(start, data)| start + data.len() as u64 != last);
                at = last;
                continue;
            } else if let Some(answer) = &mut source {
                let _asking = Asking::new();
                match tokio::time::timeout(STALL, answer.chunk()).await {
                    Ok(Ok(Some(chunk))) => Some(chunk),
                    _ => None,
                }
            } else {
                let _asking = Asking::new();
                match self.open(at, None).await {
                    Answer::Open(answer) => {
                        source = Some(answer);
                        (refused, skip) = (None, 0);
                        continue;
                    }
                    Answer::FromStart(answer) => {
                        if !started && at > FAR && at > self.reached.load(Ordering::Relaxed) {
                            // mpv stays where it is.
                            let _ = stream.write_all(NOT_THERE);
                            break true;
                        }
                        source = Some(answer);
                        (refused, skip) = (None, at);
                        continue;
                    }
                    Answer::Refused(0) => {}
                    Answer::Refused(_) => {
                        let since = *refused.get_or_insert_with(Instant::now);
                        let waits = started || self.begun.load(Ordering::Relaxed);
                        if !waits || since.elapsed() > REFUSED {
                            break started;
                        }
                    }
                }
                None
            };
            let Some(chunk) = chunk else {
                // The connection is lost: go on from here as soon as it is back.
                source = None;
                tries += 1;
                let waits = started || self.begun.load(Ordering::Relaxed);
                if !waits && tries >= 2 {
                    break false;
                }
                lock(&self.lost).get_or_insert_with(Instant::now);
                self.touch();
                if has_left(stream) {
                    break true;
                }
                if tries > 1 {
                    tokio::time::sleep(BETWEEN).await;
                }
                continue;
            };
            tries = 0;
            received(chunk.len() as u64);
            *lock(&self.lost) = None;
            let passed = skip.min(chunk.len() as u64);
            skip -= passed;
            let chunk = &chunk[passed as usize..];
            if chunk.is_empty() {
                self.touch();
                if has_left(stream) {
                    break true;
                }
                continue;
            }
            let chunk = &chunk[..chunk.len().min((self.size - at) as usize)];
            if !self.give(stream, &mut started, from, ranged, chunk) {
                break true;
            }
            at += chunk.len() as u64;
            self.reached.fetch_max(at, Ordering::Relaxed);
        };
        // Nobody waits any more.
        *lock(&self.lost) = None;
        self.touch();
        done
    }

    /// False when mpv has left.
    fn give(&self, stream: &mut TcpStream, started: &mut bool, from: u64, ranged: bool, data: &[u8]) -> bool {
        self.begun.store(true, Ordering::Relaxed);
        if !std::mem::replace(started, true) && stream.write_all(self.head(from, ranged).as_bytes()).is_err() {
            return false;
        }
        stream.write_all(data).is_ok()
    }

    /// Have a part of the film wait here: its beginning, what tells where
    /// everything is, and `share` of it from `start` (both between 0 and 1),
    /// never more than `most` bytes.
    pub(crate) fn load(self: &Arc<Self>, start: f64, share: f64, most: u64) -> bool {
        let whole = self.clone();
        freeflix_http::block_on_io(async move { whole.load_parts(start, share, most).await }).unwrap_or(false)
    }

    async fn load_parts(self: &Arc<Self>, start: f64, share: f64, most: u64) -> bool {
        self.touch();
        let size = self.size as f64;
        let wanted = ((size * share.clamp(0.0, 1.0)) as u64).min(most);
        // A picture is not exactly where its share of the time says.
        let start = ((size * (start.clamp(0.0, 1.0) - 0.01).max(0.0)) as u64).min(self.size);
        let first = if start <= HEAD { start + wanted + HEAD } else { HEAD };
        let Some(head) = self.part(0, first).await else { return false };
        if let Some(tail) = index_at_end(&head, self.size).filter(|at| self.size - at <= TAIL) {
            if self.part(tail, self.size).await.is_none() {
                return false;
            }
        }
        if start > HEAD && self.part(start, start + wanted + HEAD).await.is_none() {
            return false;
        }
        let whole = self.clone();
        tokio::spawn(async move {
            loop {
                let quiet = lock(&whole.used).elapsed();
                if quiet >= FORGOTTEN {
                    return lock(&whole.parts).clear();
                }
                tokio::time::sleep(FORGOTTEN - quiet + Duration::from_secs(1)).await;
            }
        });
        true
    }

    /// The bytes from `at` to `end`, kept here.
    async fn part(&self, at: u64, end: u64) -> Option<Arc<Vec<u8>>> {
        let end = end.min(self.size);
        if let Some((0, data)) = self.ready(at).filter(|(_, data)| at + data.len() as u64 >= end) {
            return Some(data);
        }
        let mut data: Vec<u8> = Vec::new();
        for _ in 0..4 {
            let _asking = Asking::new();
            let from = at + data.len() as u64;
            if let Answer::Open(mut answer) = self.open(from, Some(end)).await {
                while from.max(at + data.len() as u64) < end {
                    let Ok(Ok(Some(chunk))) = tokio::time::timeout(STALL, answer.chunk()).await else { break };
                    received(chunk.len() as u64);
                    let left = (end - at) as usize - data.len();
                    data.extend_from_slice(&chunk[..chunk.len().min(left)]);
                }
            }
            if at + data.len() as u64 >= end {
                let data = Arc::new(data);
                let mut parts = lock(&self.parts);
                parts.retain(|(start, _)| *start != at);
                parts.push((at, data.clone()));
                return Some(data);
            }
            tokio::time::sleep(BETWEEN).await;
        }
        None
    }

    /// A new link for the same file: the film goes on without a stop.
    pub(crate) async fn renew(&self, url: &str) -> bool {
        let headers = lock(&self.link).headers.clone();
        let other = Whole {
            id: 0,
            size: self.size,
            kind: String::new(),
            link: Mutex::new(Link { url: url.into(), headers }),
            parts: Mutex::new(Vec::new()),
            begun: AtomicBool::new(false),
            lost: Mutex::new(None),
            used: Mutex::new(Instant::now()),
            reached: AtomicU64::new(0),
        };
        // Its size is compared there.
        let answer = match other.open(1, Some(2)).await {
            Answer::Open(answer) => answer,
            // Its size was compared.
            Answer::FromStart(_) => {
                lock(&self.link).url = url.to_string();
                return true;
            }
            Answer::Refused(_) => return false,
        };
        if answer.header("content-range").and_then(|range| range.rsplit('/').next()?.trim().parse().ok()) != Some(self.size) {
            return false;
        }
        lock(&self.link).url = url.to_string();
        true
    }
}

/// Where the index of an MP4 starts, when it comes after the pictures.
fn index_at_end(head: &[u8], size: u64) -> Option<u64> {
    let mut at = 0u64;
    loop {
        let start = usize::try_from(at).ok()?;
        let head = head.get(start..start + 16)?;
        let short = u64::from(u32::from_be_bytes(head[..4].try_into().ok()?));
        let length = match short {
            1 => u64::from_be_bytes(head[8..16].try_into().ok()?),
            short => short,
        };
        let (name, next) = (&head[4..8], at.checked_add(length)?);
        if name == b"moov" || length < 8 {
            return None;
        }
        if name == b"mdat" {
            return (next < size).then_some(next);
        }
        at = next;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{BufRead, BufReader, Read};
    use std::net::TcpListener;
    use std::sync::atomic::AtomicUsize;

    fn film(size: usize) -> Vec<u8> {
        (0..size).map(|n| (n * 7 % 253) as u8).collect()
    }

    /// A host that obeys ranges. `rule`: for the nth request and its first
    /// byte, the status and how many bytes really go.
    fn host(data: Vec<u8>, rule: impl Fn(usize, u64) -> (u16, usize) + Send + Sync + 'static) -> (String, Arc<Mutex<Vec<u64>>>) {
        let server = TcpListener::bind("127.0.0.1:0").unwrap();
        let address = format!("http://{}/film.mp4", server.local_addr().unwrap());
        let asked = Arc::new(Mutex::new(Vec::new()));
        let (known, count, data, rule) = (asked.clone(), AtomicUsize::new(0), Arc::new(data), Arc::new(rule));
        std::thread::spawn(move || {
            for mut stream in server.incoming().flatten() {
                let number = count.fetch_add(1, Ordering::Relaxed);
                let (known, data, rule) = (known.clone(), data.clone(), rule.clone());
                std::thread::spawn(move || {
                    let (mut from, mut end) = (0, data.len());
                    for line in BufReader::new(stream.try_clone().unwrap()).lines().map_while(Result::ok) {
                        if line.is_empty() {
                            break;
                        }
                        if let Some(range) = line.to_lowercase().strip_prefix("range: bytes=") {
                            let (one, two) = range.split_once('-').unwrap();
                            from = one.parse().unwrap();
                            end = two.parse::<usize>().map_or(end, |two| (two + 1).min(end));
                        }
                    }
                    lock(&known).push(from as u64);
                    let (status, most) = rule(number, from as u64);
                    let body = match status {
                        206 => &data[from..end],
                        200 => &data[..],
                        _ => &[],
                    };
                    let _ = write!(
                        stream,
                        "HTTP/1.1 {status} X\r\nContent-Range: bytes {from}-{}/{}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                        end.max(1) - 1,
                        data.len(),
                        body.len()
                    );
                    let _ = stream.write_all(&body[..body.len().min(most)]);
                });
            }
        });
        (address, asked)
    }

    fn open(url: &str, size: usize) -> (String, Arc<Whole>) {
        let id = publish(url, &[], size as u64, "video/mp4").unwrap();
        let path = format!("/file/{id}/film.mp4");
        let found = find(&path).unwrap();
        (crate::playlist_server::here(&path).unwrap(), found)
    }

    fn get(url: &str, range: &str) -> (String, Vec<u8>) {
        let (host, path) = url.strip_prefix("http://").unwrap().split_once('/').unwrap();
        let mut stream = TcpStream::connect(host).unwrap();
        write!(stream, "GET /{path} HTTP/1.1\r\n{range}\r\n").unwrap();
        let mut answer = Vec::new();
        stream.read_to_end(&mut answer).unwrap();
        let end = answer.windows(4).position(|end| end == b"\r\n\r\n").unwrap() + 4;
        (String::from_utf8_lossy(&answer[..end]).into_owned(), answer[end..].to_vec())
    }

    const ALL_OF_IT: usize = usize::MAX;
    const SIZE: usize = 6 << 20;

    #[test]
    fn a_film_cut_again_and_again_arrives_whole() {
        // Each answer stops after a megabyte; then nobody for three tries.
        let (url, asked) = host(film(SIZE), |number, _| {
            if (3..6).contains(&number) { (503, 0) } else { (206, 1 << 20) }
        });
        let (here, whole) = open(&url, SIZE);
        let (head, data) = get(&here, "Range: bytes=0-\r\n");
        assert!(head.contains(&format!("206 Partial Content")) && head.contains(&format!("bytes 0-{}/{SIZE}", SIZE - 1)));
        assert!(data == film(SIZE));
        assert_eq!(whole.lost(), Duration::ZERO);
        assert!(lock(&asked).len() > 6);
        let (_, end) = get(&here, &format!("Range: bytes={}-\r\n", SIZE - 1000));
        assert_eq!(end, film(SIZE)[SIZE - 1000..]);
        assert!(get(&here, &format!("Range: bytes={SIZE}-\r\n")).0.starts_with("HTTP/1.1 416"));
    }

    /// Some hosts cannot give a file from its middle: after a cut, the film
    /// goes on where it was all the same.
    #[test]
    fn a_host_that_always_starts_again_does_not_start_the_film_again() {
        let size = FAR as usize + (6 << 20);
        // Cut after 5 MB, 9 MB, before the place of the cut, then never.
        let (url, asked) = host(film(size), |number, _| {
            (200, [5 << 20, 9 << 20, 3 << 20].get(number).copied().unwrap_or(ALL_OF_IT))
        });
        let (here, whole) = open(&url, size);
        let (_, data) = get(&here, "Range: bytes=0-\r\n");
        assert!(data == film(size));
        assert_eq!(lock(&asked).len(), 4);
        // Seen once, a place is always found again, by another link as well.
        let far = format!("Range: bytes={}-\r\n", size - 1000);
        assert!(get(&here, &far).1 == film(size)[size - 1000..]);
        let (again, _) = open(&url, size);
        assert!(get(&again, &far).1 == film(size)[size - 1000..]);
        forget(&whole);
        // A far place never seen would take minutes: mpv stays where it is.
        let (url, _) = host(film(size + 1), |_, _| (200, ALL_OF_IT));
        let (here, _) = open(&url, size + 1);
        assert!(get(&here, &far).0.starts_with("HTTP/1.1 416"));
        assert!(get(&here, "Range: bytes=9000000-\r\n").1 == film(size + 1)[9_000_000..]);
    }

    #[test]
    fn what_was_loaded_in_advance_is_not_asked_again() {
        let (url, asked) = host(film(SIZE), |_, _| (206, ALL_OF_IT));
        let (here, whole) = open(&url, SIZE);
        assert!(whole.load(0.0, 0.25, 64 << 20));
        let before = lock(&asked).len();
        let known = whole.ready(0).unwrap().1.len();
        assert!(known >= SIZE / 4 + HEAD as usize);
        let (_, data) = get(&here, "Range: bytes=0-\r\n");
        assert!(data == film(SIZE));
        // Only what follows.
        assert_eq!(lock(&asked)[before..], [known as u64]);
        assert!(whole.ready(0).is_none());
        // Further in the film, and its beginning.
        assert!(whole.load(0.8, 0.05, 64 << 20));
        assert!(whole.ready(0).is_some() && whole.ready((SIZE as f64 * 0.8) as u64).is_some());
    }

    #[test]
    fn an_index_at_the_end_is_found() {
        let box_of = |name: &[u8], length: u32| [&length.to_be_bytes()[..], name, &[0; 8]].concat();
        let mut file = box_of(b"ftyp", 16);
        file.extend(box_of(b"mdat", 5000));
        assert_eq!(index_at_end(&file, 9000), Some(5016));
        assert_eq!(index_at_end(&file, 5016), None);
        let mut file = box_of(b"ftyp", 16);
        file.extend(box_of(b"moov", 700));
        assert_eq!(index_at_end(&file, 9000), None);
        assert_eq!(index_at_end(&film(4000), 9000), None);
        assert_eq!(index_at_end(&[], 9000), None);
    }

    #[test]
    fn a_dead_link_is_replaced_on_the_way() {
        let (dead, _) = host(film(SIZE), |number, _| if number == 0 { (206, 2 << 20) } else { (403, 0) });
        let (fresh, _) = host(film(SIZE), |_, _| (206, ALL_OF_IT));
        let (other, _) = host(film(SIZE + 1), |_, _| (206, ALL_OF_IT));
        let (here, whole) = open(&dead, SIZE);
        let reading = std::thread::spawn(move || get(&here, "Range: bytes=0-\r\n").1);
        while whole.lost() < Duration::from_secs(1) {
            std::thread::sleep(Duration::from_millis(50));
        }
        let renew = |url: String| {
            let whole = whole.clone();
            freeflix_http::block_on_io(async move { whole.renew(&url).await }).unwrap()
        };
        assert!(!renew(other));
        assert!(renew(fresh));
        assert!(reading.join().unwrap() == film(SIZE));
    }

    #[test]
    fn a_film_that_never_answers_is_left_to_mpv() {
        let (url, _) = host(film(SIZE), |_, _| (404, 0));
        let (here, _) = open(&url, SIZE);
        let (head, _) = get(&here, "Range: bytes=0-\r\n");
        assert!(head.starts_with("HTTP/1.1 302") && head.contains(&url), "{head}");
    }
}
