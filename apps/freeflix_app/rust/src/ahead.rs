//! Fetches the next pieces of a film while mpv reads the current one.
//!
//! mpv asks for one piece at a time, and many hosts slow each connection down:
//! several at once fill the cache two to four times faster. Nothing here may
//! ever hold the video back: whatever goes wrong, the piece is given up and
//! mpv is sent to its real address, as if this file did not exist.

use std::collections::{BTreeMap, HashSet};
use std::io::Write;
use std::net::TcpStream;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};

use freeflix_http::WreqHttpClient;
use tokio::sync::watch;

use crate::disguise;

/// Pieces at once, the one being read included.
const USUAL: usize = 4;
/// When four go as fast as one alone, the host still has more to give.
const MOST: usize = 6;
/// Memory for the pieces that wait.
const ROOM: u64 = 40 << 20;
/// A host that froze often answers at once when asked again. Both tries stay
/// under the patience of mpv (20 seconds).
const OPENING: [Duration; 2] = [Duration::from_secs(4), Duration::from_secs(9)];
const STALL: Duration = Duration::from_secs(6);
const ATTEMPTS: u32 = 3;
/// After these failures in a row, mpv does the next pieces itself; then one
/// more try is made here.
const MOST_FAILURES: u32 = 2;
const REST: u32 = 6;
/// A video paused or closed for longer gives its memory back.
const FORGOTTEN: Duration = Duration::from_secs(240);

/// Hosts that refused several requests at once: one at a time from now on.
static SHY: Mutex<Option<HashSet<String>>> = Mutex::new(None);

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(|broken| broken.into_inner())
}

fn host(url: &str) -> String {
    url.split('/').nth(2).unwrap_or_default().to_string()
}

fn is_shy(url: &str) -> bool {
    lock(&SHY).as_ref().is_some_and(|all| all.contains(&host(url)))
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum End {
    Whole,
    /// Status of the refusal, 0 when the connection failed.
    Broken(u16),
}

#[derive(Default)]
struct Content {
    data: Vec<u8>,
    /// Size of the whole piece, once announced.
    length: Option<u64>,
    /// The answer is good: there is something to send.
    ready: bool,
    end: Option<End>,
}

struct Piece {
    content: Mutex<Content>,
    changed: watch::Sender<()>,
}

impl Piece {
    fn update(&self, change: impl FnOnce(&mut Content)) {
        change(&mut lock(&self.content));
        self.changed.send_replace(());
    }
}

struct Held {
    /// Loaded before the video was opened: waits for mpv, wherever it starts.
    early: bool,
    piece: Arc<Piece>,
    task: tokio::task::JoinHandle<()>,
}

impl Drop for Held {
    fn drop(&mut self) {
        self.task.abort();
    }
}

struct State {
    held: BTreeMap<usize, Held>,
    width: usize,
    /// Bytes per second of a piece that came alone.
    alone: Option<f64>,
    used: Instant,
}

/// The pieces of one playlist.
pub(crate) struct Ahead {
    urls: Vec<String>,
    headers: Vec<(String, String)>,
    /// The video is hidden behind a picture, to be removed.
    hidden: bool,
    state: Mutex<State>,
    failures: AtomicU32,
}

/// What became of a request of mpv.
#[derive(Debug, PartialEq)]
pub(crate) enum Served {
    Sent,
    /// Nothing was sent: this address may still answer mpv itself.
    Elsewhere(String),
    Missing,
}

impl Ahead {
    pub(crate) fn new(urls: Vec<String>, headers: Vec<(String, String)>, hidden: bool) -> Arc<Self> {
        let width = if urls.first().is_some_and(|url| is_shy(url)) { 1 } else { USUAL };
        Arc::new(Self {
            urls,
            headers,
            hidden,
            state: Mutex::new(State {
                held: BTreeMap::new(),
                width,
                alone: None,
                used: Instant::now(),
            }),
            failures: AtomicU32::new(0),
        })
    }

    /// Send a piece from the byte `from`, as it arrives. `early`: the video is
    /// not open yet, this piece alone is wanted.
    pub(crate) fn serve(
        self: &Arc<Self>,
        stream: &mut TcpStream,
        index: usize,
        from: u64,
        early: bool,
    ) -> Served {
        if index >= self.urls.len() {
            return Served::Missing;
        }
        let failures = self.failures.load(Ordering::Relaxed);
        if !self.hidden && failures >= MOST_FAILURES {
            let rested = failures >= MOST_FAILURES + REST;
            self.failures.store(if rested { MOST_FAILURES - 1 } else { failures + 1 }, Ordering::Relaxed);
            return self.elsewhere(index);
        }
        freeflix_http::block_on_io(self.send(stream, index, from, early))
            .unwrap_or_else(|_| self.elsewhere(index))
    }

    fn elsewhere(&self, index: usize) -> Served {
        if self.hidden {
            Served::Missing
        } else {
            Served::Elsewhere(self.urls[index].clone())
        }
    }

    async fn send(
        self: &Arc<Self>,
        stream: &mut TcpStream,
        index: usize,
        from: u64,
        early: bool,
    ) -> Served {
        self.forget_later();
        let (mut piece, expected) = self.ask(index, early);
        let mut alone = !expected;
        let mut changed = piece.changed.subscribe();
        let mut followed = expected || early;
        if expected && !early {
            // Read in order: the next ones will be needed too. After a jump,
            // the piece on screen first has the whole connection for itself.
            self.follow(index);
        }
        let mut sent = from as usize;
        let mut started = false;
        loop {
            changed.borrow_and_update();
            let (part, length, ready, end) = {
                let content = lock(&piece.content);
                let part = content.data.get(sent..).unwrap_or_default().to_vec();
                (part, content.length, content.ready, content.end)
            };
            if end == Some(End::Whole) && !followed {
                followed = true;
                self.follow(index);
            }
            if ready && !started {
                if from > 0 && length.is_some_and(|length| from >= length) {
                    return Served::Missing;
                }
                started = true;
                if stream.write_all(head(length, from, self.fragmented(index)).as_bytes()).is_err() {
                    return Served::Sent;
                }
            }
            if started && !part.is_empty() {
                sent += part.len();
                if stream.write_all(&part).is_err() {
                    // The viewer moved or left: what is on its way is useless.
                    self.drop_unfinished(index);
                    return Served::Sent;
                }
                continue;
            }
            match end {
                Some(End::Whole) => {
                    self.failures.store(0, Ordering::Relaxed);
                    return Served::Sent;
                }
                Some(End::Broken(status)) if status > 0 && !started && !alone => {
                    // Refused among others: it deserves a try of its own.
                    alone = true;
                    piece = self.ask(index, early).0;
                    changed = piece.changed.subscribe();
                    continue;
                }
                Some(End::Broken(_)) => {
                    lock(&self.state).held.remove(&index);
                    self.failures.fetch_add(1, Ordering::Relaxed);
                    // Closed before its end, mpv asks for the rest again.
                    return if started { Served::Sent } else { self.elsewhere(index) };
                }
                None => {}
            }
            if changed.changed().await.is_err() {
                return if started { Served::Sent } else { self.elsewhere(index) };
            }
        }
    }

    fn fragmented(&self, index: usize) -> bool {
        let path = self.urls[index].split(['?', '#']).next().unwrap_or_default();
        path.ends_with(".mp4") || path.ends_with(".m4s")
    }

    /// The piece, and whether it was already on its way because the one before
    /// was read. Those that are far from it are dropped.
    fn ask(self: &Arc<Self>, index: usize, early: bool) -> (Arc<Piece>, bool) {
        let mut state = lock(&self.state);
        state.used = Instant::now();
        let kept = index.saturating_sub(1)..index + MOST;
        if !early {
            state.held.retain(|known, held| held.early || kept.contains(known));
        }
        if let Some(held) = state.held.get_mut(&index) {
            let end = lock(&held.piece.content).end;
            if !matches!(end, Some(End::Broken(_))) {
                // The first picture keeps the whole connection until it is there.
                let expected = !held.early || end.is_some();
                held.early &= early;
                return (held.piece.clone(), expected);
            }
        }
        (self.start(&mut state, index, early), false)
    }

    fn start(self: &Arc<Self>, state: &mut State, index: usize, early: bool) -> Arc<Piece> {
        let piece = Arc::new(Piece {
            content: Mutex::new(Content::default()),
            changed: watch::channel(()).0,
        });
        let task = tokio::spawn(self.clone().fetch(index, piece.clone()));
        state.held.insert(index, Held { early, piece: piece.clone(), task });
        piece
    }

    /// Ask for the pieces after this one.
    fn follow(self: &Arc<Self>, index: usize) {
        let mut state = lock(&self.state);
        let size = state
            .held
            .values()
            .filter_map(|held| lock(&held.piece.content).length)
            .max()
            .unwrap_or(0);
        let width = if size == 0 {
            state.width
        } else {
            state.width.min((ROOM / size).max(1) as usize)
        };
        for next in index + 1..(index + width).min(self.urls.len()) {
            if !state.held.contains_key(&next) {
                self.start(&mut state, next, false);
            }
        }
    }

    fn drop_unfinished(&self, index: usize) {
        lock(&self.state)
            .held
            .retain(|known, held| *known == index || held.early || lock(&held.piece.content).end.is_some());
    }

    fn loading(&self) -> usize {
        let state = lock(&self.state);
        state.held.values().filter(|held| lock(&held.piece.content).end.is_none()).count()
    }

    async fn fetch(self: Arc<Self>, index: usize, piece: Arc<Piece>) {
        let began = Instant::now();
        let before = self.loading();
        let mut raw = 0;
        let mut end = End::Broken(0);
        for attempt in 0..ATTEMPTS {
            if attempt > 0 {
                tokio::time::sleep(Duration::from_millis(400) * attempt).await;
            }
            end = self.download(index, &piece, &mut raw, OPENING[attempt.min(1) as usize]).await;
            // A refusal stays a refusal, except from a busy host: it forgets
            // the other requests after a moment. And two silences are enough: mpv would
            // lose patience before the third.
            let silent = attempt > 0 && raw == 0 && began.elapsed() > OPENING[1];
            let busy = matches!(end, End::Broken(429)) && self.loading() <= 1;
            if silent || !(busy || matches!(end, End::Broken(0 | 500..))) {
                break;
            }
        }
        // Counted before this one is marked as finished.
        let together = before.max(self.loading());
        let size = lock(&piece.content).data.len();
        match end {
            End::Whole => {
                let speed = size as f64 / began.elapsed().as_secs_f64().max(0.001);
                let mut state = lock(&self.state);
                if together <= 1 {
                    state.alone = Some(speed);
                } else if together >= USUAL
                    && state.width == USUAL
                    && state.alone.is_some_and(|alone| speed > alone * 0.7)
                {
                    state.width = MOST;
                }
            }
            // Too many at once for this host.
            End::Broken(401 | 403 | 429 | 500..) if together > 1 => {
                lock(&self.state).width = 1;
                lock(&SHY).get_or_insert_default().insert(host(&self.urls[index]));
            }
            End::Broken(_) => {}
        }
        piece.update(|content| content.end = Some(end));
    }

    /// One try, from where the last one stopped.
    async fn download(&self, index: usize, piece: &Piece, raw: &mut u64, opening: Duration) -> End {
        let Ok(http) = WreqHttpClient::new() else { return End::Broken(0) };
        let mut pairs: Vec<(&str, &str)> = self
            .headers
            .iter()
            .filter(|(name, _)| {
                !name.eq_ignore_ascii_case("range") && !name.eq_ignore_ascii_case("accept-encoding")
            })
            .map(|(name, value)| (name.as_str(), value.as_str()))
            .collect();
        // A compressed answer would not have the announced size.
        pairs.push(("Accept-Encoding", "identity"));
        let range = format!("bytes={raw}-");
        if *raw > 0 {
            pairs.push(("Range", &range));
        }
        let opened = tokio::time::timeout(opening, http.open(&self.urls[index], &pairs)).await;
        let Ok(Ok(mut answer)) = opened else { return End::Broken(0) };
        if !matches!(answer.status, 200 | 206) {
            return End::Broken(answer.status);
        }
        // Without the range, everything comes again: skip what is known.
        let mut skip = if answer.status == 206 { 0 } else { *raw };
        let total = answer.length.map(|length| length + if answer.status == 206 { *raw } else { 0 });
        let mut start = Vec::new();
        loop {
            let chunk = match tokio::time::timeout(STALL, answer.chunk()).await {
                Ok(Ok(Some(chunk))) => chunk,
                Ok(Ok(None)) => break,
                _ => {
                    // The hidden part is searched again from the beginning.
                    if !lock(&piece.content).ready {
                        *raw = 0;
                    }
                    return End::Broken(0);
                }
            };
            let known = skip.min(chunk.len() as u64);
            skip -= known;
            let chunk = &chunk[known as usize..];
            if chunk.is_empty() {
                continue;
            }
            *raw += chunk.len() as u64;
            if lock(&piece.content).ready {
                piece.update(|content| content.data.extend_from_slice(chunk));
                continue;
            }
            start.extend_from_slice(chunk);
            let cut = if self.hidden { disguise::video_start(&start) } else { Some(0) };
            if let Some(cut) = cut {
                piece.update(|content| {
                    content.data = start.split_off(cut);
                    content.length = total.map(|total| total.saturating_sub(cut as u64));
                    content.ready = true;
                });
            } else if start.len() > disguise::SEARCHED {
                return End::Broken(415);
            }
        }
        let ready = lock(&piece.content).ready;
        if !ready || total.is_some_and(|total| *raw < total) {
            if !ready {
                *raw = 0;
            }
            return End::Broken(0);
        }
        End::Whole
    }

    /// Give the memory back once the video is closed.
    fn forget_later(self: &Arc<Self>) {
        static WATCHING: AtomicBool = AtomicBool::new(false);
        static USED: Mutex<Vec<Arc<Ahead>>> = Mutex::new(Vec::new());
        {
            let mut used = lock(&USED);
            if !used.iter().any(|known| Arc::ptr_eq(known, self)) {
                used.push(self.clone());
            }
        }
        if WATCHING.swap(true, Ordering::Relaxed) {
            return;
        }
        tokio::spawn(async {
            loop {
                tokio::time::sleep(Duration::from_secs(30)).await;
                lock(&USED).retain(|known| {
                    let mut state = lock(&known.state);
                    let recent = state.used.elapsed() < FORGOTTEN;
                    if !recent {
                        state.held.clear();
                    }
                    recent
                });
            }
        });
    }
}

fn head(length: Option<u64>, from: u64, fragmented: bool) -> String {
    let kind = if fragmented { "video/mp4" } else { "video/mp2t" };
    let (status, size) = match length {
        Some(length) if from > 0 => (
            "206 Partial Content",
            format!(
                "Content-Range: bytes {from}-{}/{length}\r\nContent-Length: {}\r\n",
                length - 1,
                length - from
            ),
        ),
        Some(length) => ("200 OK", format!("Content-Length: {length}\r\n")),
        None if from > 0 => ("206 Partial Content", format!("Content-Range: bytes {from}-/*\r\n")),
        None => ("200 OK", String::new()),
    };
    format!("HTTP/1.1 {status}\r\nContent-Type: {kind}\r\n{size}Connection: close\r\n\r\n")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::playlist_server;
    use std::io::{BufRead, BufReader, Read};
    use std::net::TcpListener;
    use std::sync::atomic::AtomicUsize;

    /// How the fake host behaves for a piece, given how many are being sent
    /// and how often this one was asked: status, and share of it really sent.
    type Rule = fn(usize, usize, usize) -> (u16, f64);

    struct Host {
        address: String,
        most: Arc<AtomicUsize>,
        asked: Arc<Mutex<Vec<usize>>>,
    }

    fn body(index: usize) -> Vec<u8> {
        let mut data = vec![index as u8; 188 * 600];
        data.iter_mut().step_by(188).for_each(|byte| *byte = 0x47);
        data
    }

    fn fake_host(rule: Rule) -> Host {
        let server = TcpListener::bind("127.0.0.1:0").unwrap();
        let address = format!("http://{}/v/p.m3u8", server.local_addr().unwrap());
        let (now, most) = (Arc::new(AtomicUsize::new(0)), Arc::new(AtomicUsize::new(0)));
        let asked = Arc::new(Mutex::new(Vec::new()));
        let host = Host { address, most: most.clone(), asked: asked.clone() };
        std::thread::spawn(move || {
            for mut stream in server.incoming().flatten() {
                let (now, most, asked) = (now.clone(), most.clone(), asked.clone());
                std::thread::spawn(move || {
                    let mut lines = BufReader::new(stream.try_clone().unwrap()).lines();
                    let first = lines.next().unwrap().unwrap();
                    let mut from = 0;
                    for line in lines.map_while(Result::ok).take_while(|line| !line.is_empty()) {
                        if let Some(range) = line.to_lowercase().strip_prefix("range: bytes=") {
                            from = range.trim_end_matches('-').parse().unwrap();
                        }
                    }
                    let index: usize = first.split(['/', '.']).nth(2).unwrap().parse().unwrap();
                    let times = {
                        let mut asked = lock(&asked);
                        asked.push(index);
                        asked.iter().filter(|known| **known == index).count()
                    };
                    let together = now.fetch_add(1, Ordering::SeqCst) + 1;
                    most.fetch_max(together, Ordering::SeqCst);
                    let (status, share) = rule(index, together, times);
                    let data = body(index);
                    let data = &data[from..];
                    let _ = write!(
                        stream,
                        "HTTP/1.1 {status} X\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                        data.len()
                    );
                    std::thread::sleep(Duration::from_millis(60));
                    // Free before the last byte: the next request is already
                    // on its way when that one arrives.
                    now.fetch_sub(1, Ordering::SeqCst);
                    let _ = stream.write_all(&data[..(data.len() as f64 * share) as usize]);
                });
            }
        });
        host
    }

    fn get(url: &str, range: &str) -> (String, Vec<u8>) {
        let (host, path) = url.strip_prefix("http://").unwrap().split_once('/').unwrap();
        let mut stream = TcpStream::connect(host).unwrap();
        write!(stream, "GET /{path} HTTP/1.1\r\nHost: {host}\r\nConnection: close\r\n{range}\r\n").unwrap();
        let mut answer = Vec::new();
        stream.read_to_end(&mut answer).unwrap();
        let cut = answer.windows(4).position(|end| end == b"\r\n\r\n").unwrap() + 4;
        let data = answer.split_off(cut);
        (String::from_utf8(answer).unwrap(), data)
    }

    fn pieces(host: &Host, count: usize) -> Vec<String> {
        let list: String = (0..count).map(|index| format!("#EXTINF:4,\n{index}.ts\n")).collect();
        let list = format!("#EXTM3U\n{list}#EXT-X-ENDLIST\n");
        let url = playlist_server::publish(&host.address, &list, &[]).unwrap();
        let (_, list) = get(&url, "");
        String::from_utf8(list)
            .unwrap()
            .lines()
            .filter(|line| !line.starts_with('#'))
            .map(str::to_string)
            .collect()
    }

    /// FREEFLIX_GIVEN=address of a list: gives it through here for a minute,
    /// to be read by mpv.
    #[test]
    #[ignore = "needs a server"]
    fn give_a_list_to_mpv() {
        let address = std::env::var("FREEFLIX_GIVEN").unwrap();
        let (_, list) = get(&address, "");
        let list = String::from_utf8(list).unwrap();
        println!("GIVEN {}", playlist_server::publish(&address, &list, &[]).unwrap());
        std::thread::sleep(Duration::from_secs(60));
    }

    #[test]
    fn a_film_comes_whole_with_several_pieces_at_once() {
        let host = fake_host(|_, _, _| (200, 1.0));
        let pieces = pieces(&host, 12);
        for (index, piece) in pieces.iter().enumerate() {
            assert_eq!(get(piece, "").1, body(index), "piece {index}");
        }
        let most = host.most.load(Ordering::SeqCst);
        assert!((3..=MOST).contains(&most), "{most} at once");
        // Each one was downloaded once.
        let mut asked = lock(&host.asked).clone();
        asked.sort();
        assert_eq!(asked, (0..12).collect::<Vec<_>>());
    }

    #[test]
    fn a_host_that_refuses_several_gets_one_at_a_time() {
        let host = fake_host(|_, together, _| (if together > 1 { 429 } else { 200 }, 1.0));
        let pieces = pieces(&host, 8);
        for (index, piece) in pieces.iter().enumerate() {
            let (head, data) = get(piece, "");
            // Given by us, or by the host itself when we were refused.
            if head.starts_with("HTTP/1.1 302") {
                assert!(head.contains(&format!("/v/{index}.ts")));
            } else {
                assert_eq!(data, body(index), "piece {index}");
            }
        }
        assert!(is_shy(&host.address));
        // Those left to mpv after the refusals are behind.
        for _ in 0..REST + 2 {
            get(&pieces[7], "");
        }
        lock(&host.asked).clear();
        host.most.store(0, Ordering::SeqCst);
        for index in 3..6 {
            let (head, data) = get(&pieces[index], "");
            assert!(data == body(index), "piece {index}: {head} {:?}", lock(&host.asked));
        }
        assert_eq!(host.most.load(Ordering::SeqCst), 1);
    }

    #[test]
    fn a_connection_cut_on_the_way_goes_on_from_there() {
        // The host ignores nothing: it is asked for the rest only.
        let host = fake_host(|_, _, times| if times == 1 { (200, 0.4) } else { (206, 1.0) });
        let pieces = pieces(&host, 4);
        for (index, piece) in pieces.iter().enumerate() {
            assert_eq!(get(piece, "").1, body(index), "piece {index}");
        }
    }

    #[test]
    fn a_dead_piece_sends_mpv_to_its_real_address() {
        let host = fake_host(|index, _, _| (if index == 1 { 404 } else { 200 }, 1.0));
        let pieces = pieces(&host, 6);
        assert_eq!(get(&pieces[0], "").1, body(0));
        let (head, _) = get(&pieces[1], "");
        assert!(head.starts_with("HTTP/1.1 302"), "{head}");
        assert!(head.contains(&host.address.replace("p.m3u8", "1.ts")), "{head}");
        // The film goes on, and the others are still fetched in advance.
        for index in 2..6 {
            assert_eq!(get(&pieces[index], "").1, body(index));
        }
    }

    #[test]
    fn what_is_loaded_early_waits_for_mpv_and_brings_nothing_else() {
        let host = fake_host(|_, _, _| (200, 1.0));
        let pieces = pieces(&host, 40);
        // The beginning, and the place where the viewer stopped.
        for index in [0, 25] {
            assert_eq!(get(&format!("{}?early", pieces[index]), "").1, body(index));
        }
        std::thread::sleep(Duration::from_millis(150));
        assert_eq!(*lock(&host.asked), [0, 25]);
        for index in [0, 25, 26] {
            assert_eq!(get(&pieces[index], "").1, body(index));
        }
        let asked = lock(&host.asked).clone();
        for index in [0, 25, 26] {
            assert_eq!(asked.iter().filter(|known| **known == index).count(), 1, "{asked:?}");
        }
    }

    #[test]
    fn mpv_can_jump_and_ask_for_the_end_of_a_piece() {
        let host = fake_host(|_, _, _| (200, 1.0));
        let pieces = pieces(&host, 40);
        get(&pieces[0], "");
        assert_eq!(get(&pieces[30], "").1, body(30));
        assert_eq!(get(&pieces[5], "").1, body(5));
        let (head, data) = get(&pieces[5], "Range: bytes=1000-\r\n");
        assert!(head.starts_with("HTTP/1.1 206"), "{head}");
        assert_eq!(data, body(5)[1000..]);
    }
}
