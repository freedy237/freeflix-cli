//! Fetches the next pieces of a film while mpv reads the current one.
//!
//! mpv asks for one piece at a time, and many hosts slow each connection down:
//! several at once fill the cache two to four times faster. Nothing here may
//! ever hold the video back: whatever goes wrong, the piece is given up and
//! mpv is sent to its real address, as if this file did not exist.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::io::Write;
use std::net::TcpStream;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};

use freeflix_http::WreqHttpClient;
use tokio::sync::watch;

use crate::disguise;
use crate::level::{start_of, Level};
use crate::order::{Order, ALL, PATIENCE};
use crate::unlock::Opener;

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
/// For a host that cuts every answer short, but always gives a little more.
const MOST_ATTEMPTS: u32 = 60;
/// After these failures in a row, mpv does the next pieces itself; then one
/// more try is made here.
const MOST_FAILURES: u32 = 2;
const REST: u32 = 6;
/// A video paused or closed for longer gives its memory back.
const FORGOTTEN: Duration = Duration::from_secs(240);
/// The beginning of the next episode waits longer for it.
const NEXT: Duration = Duration::from_secs(900);
/// Time given to another quality to show its first bytes. Meanwhile, the one
/// being watched goes on.
const TRIAL: Duration = Duration::from_secs(12);
/// Qualities of one video kept at hand.
const LEVELS: usize = 8;
const NOTHING: usize = usize::MAX;
/// mpv skips a piece that does not come within twenty seconds: a passage of
/// the film would be missing. After this silence, empty packets keep it
/// waiting until the connection is back.
const SILENCE: Duration = Duration::from_secs(7);
/// Between two tries while the connection is lost.
const BETWEEN: Duration = Duration::from_millis(1500);
/// A host that answers, but only with errors, is not a lost connection.
const MOST_ERRORS: u32 = 3;
/// A link that has expired: time to ask for another one, see [`Ahead::switch`].
const MOST_REFUSALS: u32 = 14;
const PACKET: usize = 188;
/// A piece replaced by a lighter one waits for the picture to arrive there.
const REPLACED: Duration = Duration::from_secs(45);

/// Hosts that refused several requests at once: one at a time from now on.
static SHY: Mutex<Option<HashSet<String>>> = Mutex::new(None);

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(|broken| broken.into_inner())
}

/// What came from the connection for the videos, and for how long it was
/// asked: the speed of the connection, whatever the video needs.
struct Meter {
    bytes: u64,
    busy: Duration,
    active: u32,
    since: Instant,
}

static METER: Mutex<Option<Meter>> = Mutex::new(None);

fn measure<T>(read: impl FnOnce(&mut Meter) -> T) -> T {
    read(lock(&METER).get_or_insert_with(|| Meter {
        bytes: 0,
        busy: Duration::ZERO,
        active: 0,
        since: Instant::now(),
    }))
}

/// Bytes received, and the time during which something was asked.
pub(crate) fn traffic() -> (u64, Duration) {
    measure(|meter| {
        let running = if meter.active > 0 { meter.since.elapsed() } else { Duration::ZERO };
        (meter.bytes, meter.busy + running)
    })
}

/// One request under way.
pub(crate) struct Asking;

/// What came for a video that is not made of pieces.
pub(crate) fn received(bytes: u64) {
    measure(|meter| meter.bytes += bytes);
}

impl Asking {
    pub(crate) fn new() -> Self {
        measure(|meter| {
            if meter.active == 0 {
                meter.since = Instant::now();
            }
            meter.active += 1;
        });
        Self
    }
}

impl Drop for Asking {
    fn drop(&mut self) {
        measure(|meter| {
            meter.active -= 1;
            if meter.active == 0 {
                meter.busy += meter.since.elapsed();
            }
        });
    }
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
    /// Bytes of the answer, what hides the video included.
    taken: u64,
    end: Option<End>,
    /// Opens it as it arrives, when it is closed.
    opener: Option<Opener>,
}

impl Content {
    fn add(&mut self, chunk: &[u8]) {
        match &mut self.opener {
            Some(opener) => opener.add(chunk, &mut self.data),
            None => self.data.extend_from_slice(chunk),
        }
    }

    fn finish(&mut self) {
        if let Some(mut opener) = self.opener.take() {
            opener.finish(&mut self.data);
            self.length = Some(self.data.len() as u64);
        }
    }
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
    /// One of those loaded for an episode that is not open yet.
    stock: bool,
    /// The quality it is in.
    level: usize,
    piece: Arc<Piece>,
    task: tokio::task::JoinHandle<()>,
}

impl Drop for Held {
    fn drop(&mut self) {
        self.task.abort();
    }
}

impl Held {
    fn running(&self) -> bool {
        lock(&self.piece.content).end.is_none()
    }
}

struct State {
    held: BTreeMap<usize, Held>,
    levels: Vec<Arc<Level>>,
    /// The quality of the pieces to come.
    level: usize,
    /// The quality in which mpv received each piece: when it asks for the end
    /// of one, it must be the end of the same.
    sent: HashMap<usize, usize>,
    /// The last piece mpv asked for.
    reading: usize,
    /// Those that mpv waits for at this moment, and how many times.
    serving: HashMap<usize, usize>,
    /// Counts the requests of mpv: an older one no longer has anybody waiting.
    turn: u64,
    /// A piece was given whole: the film has begun.
    begun: bool,
    /// Opened without a connection: nothing will come before it is opened
    /// again.
    doomed: bool,
    /// Since when the piece that mpv waits for does not come.
    lost: Option<Instant>,
    width: usize,
    /// The last piece came in no time.
    quick: bool,
    /// Bytes per second of a piece that came alone.
    alone: Option<f64>,
    used: Instant,
}

impl State {
    /// The piece that mpv waits for, still on its way.
    fn awaited(&self) -> Option<usize> {
        let waits = self.serving.contains_key(&self.reading);
        (waits && self.held.get(&self.reading).is_some_and(Held::running)).then_some(self.reading)
    }
}

/// The pieces of one playlist.
pub(crate) struct Ahead {
    headers: Vec<(String, String)>,
    /// The video is hidden behind a picture, to be removed.
    hidden: bool,
    state: Mutex<State>,
    failures: AtomicU32,
    /// The piece on which another quality is being tried: whoever wants it
    /// waits for the answer.
    trial: watch::Sender<usize>,
    /// mpv was told to read again from another place, see [`Ahead::release`].
    released: watch::Sender<()>,
    order: Mutex<(Order, Instant)>,
    /// Bytes received for this video.
    received: AtomicU64,
    /// Keys of the closed pieces, each asked only once.
    keys: tokio::sync::Mutex<HashMap<Arc<str>, [u8; 16]>>,
    /// The pieces after this one wait, see [`Order`].
    first: AtomicUsize,
}

/// A piece that mpv waits for.
struct Serving<'a>(&'a Ahead, usize);

impl<'a> Serving<'a> {
    fn new(ahead: &'a Ahead, index: usize) -> Self {
        *lock(&ahead.state).serving.entry(index).or_default() += 1;
        Self(ahead, index)
    }
}

impl Drop for Serving<'_> {
    fn drop(&mut self) {
        let mut state = lock(&self.0.state);
        if let Some(count) = state.serving.get_mut(&self.1) {
            *count -= 1;
            if *count == 0 {
                state.serving.remove(&self.1);
            }
        }
        // Nobody waits any more: nothing is missing.
        if state.serving.is_empty() {
            state.lost = None;
        }
    }
}

/// Why another quality does not follow.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) enum Refusal {
    /// This video must be read as it is.
    Never,
    /// This quality is not made like the others.
    Unfit,
    /// It did not answer.
    NotNow,
}

/// Ends a trial, whatever became of it.
struct Trial<'a>(&'a watch::Sender<usize>);

impl Drop for Trial<'_> {
    fn drop(&mut self) {
        self.0.send_replace(NOTHING);
    }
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
    pub(crate) fn new(level: Level, headers: Vec<(String, String)>, hidden: bool) -> Arc<Self> {
        let width = if level.urls.first().is_some_and(|url| is_shy(url)) { 1 } else { USUAL };
        Arc::new(Self {
            headers,
            hidden,
            state: Mutex::new(State {
                held: BTreeMap::new(),
                levels: vec![Arc::new(level)],
                level: 0,
                sent: HashMap::new(),
                reading: 0,
                serving: HashMap::new(),
                turn: 0,
                begun: false,
                doomed: false,
                lost: None,
                width,
                quick: true,
                alone: None,
                used: Instant::now(),
            }),
            failures: AtomicU32::new(0),
            trial: watch::channel(NOTHING).0,
            released: watch::channel(()).0,
            order: Mutex::new((Order::default(), Instant::now())),
            received: AtomicU64::new(0),
            keys: tokio::sync::Mutex::new(HashMap::new()),
            first: AtomicUsize::new(ALL),
        })
    }

    /// Address of a piece in the quality it has, or will have.
    fn url(&self, index: usize, level: usize) -> String {
        let state = lock(&self.state);
        state.levels[level].urls.get(index).or(state.levels[0].urls.get(index)).cloned().unwrap_or_default()
    }

    /// The quality that mpv must receive from the byte `from`.
    fn wanted(state: &State, index: usize, from: u64) -> usize {
        let level = match state.sent.get(&index) {
            Some(level) if from > 0 => *level,
            _ => state.level,
        };
        // Another quality may have one piece less at the end.
        if index < state.levels[level].urls.len() { level } else { 0 }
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
        {
            let state = lock(&self.state);
            if index >= state.levels[0].urls.len() || state.doomed && !early {
                return Served::Missing;
            }
        }
        let failures = self.failures.load(Ordering::Relaxed);
        if !self.only_here() && failures >= MOST_FAILURES {
            let rested = failures >= MOST_FAILURES + REST;
            self.failures.store(if rested { MOST_FAILURES - 1 } else { failures + 1 }, Ordering::Relaxed);
            return self.elsewhere(index, from);
        }
        freeflix_http::block_on_io(self.send(stream, index, from, early))
            .unwrap_or_else(|_| self.elsewhere(index, from))
    }

    /// mpv can do nothing with the real address of the pieces.
    fn only_here(&self) -> bool {
        self.hidden || lock(&self.state).levels.iter().any(|level| level.opened_here())
    }

    /// mpv opens the video, maybe once more.
    pub(crate) fn opened(&self) {
        self.failures.store(0, Ordering::Relaxed);
        lock(&self.state).doomed = false;
    }

    fn elsewhere(&self, index: usize, from: u64) -> Served {
        if self.only_here() {
            return Served::Missing;
        }
        let level = {
            let mut state = lock(&self.state);
            let level = Self::wanted(&state, index, from);
            state.sent.insert(index, level);
            level
        };
        Served::Elsewhere(self.url(index, level))
    }

    async fn send(
        self: &Arc<Self>,
        stream: &mut TcpStream,
        index: usize,
        from: u64,
        early: bool,
    ) -> Served {
        self.forget_later();
        let mut trial = self.trial.subscribe();
        while *trial.borrow_and_update() == index && trial.changed().await.is_ok() {}
        let _serving = (!early).then(|| Serving::new(self, index));
        let turn = {
            let mut state = lock(&self.state);
            state.turn += u64::from(!early);
            state.turn
        };
        let (mut piece, expected) = self.ask(index, from, early);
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
        let (clear, begun) = {
            let state = lock(&self.state);
            let clear = state.levels.iter().all(|level| level.clear);
            (!early && from == 0 && clear, state.begun)
        };
        let mut release = self.released.subscribe();
        let mut errors = 0;
        let mut heard = Instant::now();
        loop {
            if !early && release.has_changed().unwrap_or(false) {
                release.borrow_and_update();
                if let Some(data) = self.ready_for_mpv() {
                    if !started && stream.write_all(head(None, 0, false).as_bytes()).is_err() {
                        return Served::Sent;
                    }
                    let _ = stream.write_all(&data);
                    return Served::Sent;
                }
            }
            changed.borrow_and_update();
            let (mut part, length, ready, end) = {
                let content = lock(&piece.content);
                let part = content.data.get(sent..).unwrap_or_default().to_vec();
                // Opened as it arrives, its size is only known at its end.
                let length = content.length.filter(|_| content.opener.is_none());
                (part, length, content.ready, content.end)
            };
            // Once the film has begun, no piece of it may be lost.
            let hold = begun || started;
            if clear && end != Some(End::Whole) {
                // Whole packets only: an empty one may have to follow.
                part.truncate(part.len() - part.len() % PACKET);
            }
            if end == Some(End::Whole) && !followed {
                followed = true;
                self.follow(index);
            }
            if ready && !started {
                if from > 0 && length.is_some_and(|length| from >= length) {
                    return Served::Missing;
                }
                started = true;
                // With empty packets, it would be longer than announced.
                let length = if clear { None } else { length };
                if stream.write_all(head(length, from, self.fragmented()).as_bytes()).is_err() {
                    return Served::Sent;
                }
            }
            if started && !part.is_empty() {
                heard = Instant::now();
                {
                    let mut state = lock(&self.state);
                    state.lost = None;
                    state.begun |= !early;
                }
                sent += part.len();
                if stream.write_all(&part).is_err() {
                    // The viewer moved or left: what is on its way is useless.
                    self.drop_unfinished(index, turn);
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
                    piece = self.ask(index, from, early).0;
                    changed = piece.changed.subscribe();
                    continue;
                }
                Some(End::Broken(status)) if hold && self.may_come(index, status, errors) => {
                    errors += u32::from(status != 0);
                    lock(&self.state).lost.get_or_insert_with(Instant::now);
                    if heard.elapsed() > SILENCE && !self.wait_more(stream, clear, &mut started, &mut heard) {
                        self.drop_unfinished(index, turn);
                        return Served::Sent;
                    }
                    if tokio::time::timeout(BETWEEN, release.changed()).await.is_ok() {
                        release.mark_changed();
                        continue;
                    }
                    // Another quality may be on its way for this very place.
                    while *self.trial.borrow() != NOTHING {
                        if heard.elapsed() > SILENCE && !self.wait_more(stream, clear, &mut started, &mut heard) {
                            return Served::Sent;
                        }
                        let _ = tokio::time::timeout(SILENCE / 2, trial.changed()).await;
                    }
                    // Another quality took the place of this piece: mpv comes
                    // back for it once it has shown what it has.
                    let replaced = Instant::now();
                    while sent > 0
                        && replaced.elapsed() < REPLACED
                        && self.is_replaced(index)
                        && !release.has_changed().unwrap_or(false)
                    {
                        lock(&self.state).lost = None;
                        if heard.elapsed() > SILENCE && !self.wait_more(stream, clear, &mut started, &mut heard) {
                            return Served::Sent;
                        }
                        tokio::time::sleep(Duration::from_millis(100)).await;
                    }
                    if release.has_changed().unwrap_or(false) {
                        continue;
                    }
                    if lock(&self.state).turn != turn {
                        return Served::Sent;
                    }
                    // The same quality again, if a part of it was given.
                    piece = self.ask(index, sent as u64, early).0;
                    changed = piece.changed.subscribe();
                    continue;
                }
                Some(End::Broken(status)) => {
                    lock(&self.state).held.remove(&index);
                    let failures = self.failures.fetch_add(1, Ordering::Relaxed) + 1;
                    // mpv would skip the whole film in a moment, then begin
                    // anywhere once the connection is back.
                    if !early && !hold && status == 0 && failures >= MOST_FAILURES {
                        let url = self.url(index, 0);
                        if !answers(&url).await {
                            lock(&self.state).doomed = true;
                        }
                    }
                    // Closed before its end, mpv asks for the rest again.
                    return if started { Served::Sent } else { self.elsewhere(index, from) };
                }
                None => {}
            }
            let news = tokio::select! {
                news = changed.changed() => Ok(news),
                _ = release.changed() => {
                    release.mark_changed();
                    continue;
                }
                _ = tokio::time::sleep(SILENCE / 2) => Err(()),
            };
            if news.is_err() {
                if hold && heard.elapsed() > SILENCE && !self.wait_more(stream, clear, &mut started, &mut heard) {
                    self.drop_unfinished(index, turn);
                    return Served::Sent;
                }
                continue;
            }
            if news.is_ok_and(|news| news.is_err()) {
                return if started { Served::Sent } else { self.elsewhere(index, from) };
            }
        }
    }

    /// mpv was told to go elsewhere, but it only hears it between two images:
    /// whoever reads here gets the piece that waits for it.
    pub(crate) fn release(&self) {
        self.released.send_replace(());
    }

    fn ready_for_mpv(&self) -> Option<Vec<u8>> {
        let state = lock(&self.state);
        let held = state.held.values().find(|held| held.early && !held.stock)?;
        let content = lock(&held.piece.content);
        (content.end == Some(End::Whole)).then(|| content.data.clone())
    }

    /// This piece waits for mpv in another quality than the one it was getting.
    fn is_replaced(&self, index: usize) -> bool {
        let state = lock(&self.state);
        state
            .held
            .get(&index)
            .is_some_and(|held| held.early && !held.stock && state.sent.get(&index).is_some_and(|level| *level != held.level))
    }

    /// Whether waiting may bring this piece.
    fn may_come(self: &Arc<Self>, index: usize, status: u16, errors: u32) -> bool {
        match status {
            0 => true,
            429 | 500.. => errors < MOST_ERRORS,
            401 | 403 | 410 => {
                // Only this one is missing? The film goes on without it.
                let mut state = lock(&self.state);
                if errors == 0 {
                    // Refused alone too: there were not too many at once.
                    state.width = state.width.max(USUAL);
                    if let Some(shy) = lock(&SHY).as_mut() {
                        shy.remove(&host(&state.levels[state.level].urls[0]));
                    }
                }
                let next = index + 1;
                if next >= state.levels[0].urls.len() {
                    return false;
                }
                let Some(held) = state.held.get(&next) else {
                    if *self.trial.borrow() != next {
                        let level = Self::wanted(&state, next, 0);
                        self.start(&mut state, next, level, false);
                    }
                    return errors < MOST_REFUSALS;
                };
                let fine = {
                    let content = lock(&held.piece.content);
                    content.ready || content.end == Some(End::Whole)
                };
                errors < MOST_REFUSALS && !fine
            }
            _ => false,
        }
    }

    /// Keep mpv waiting; false when it has left.
    fn wait_more(&self, stream: &mut TcpStream, clear: bool, started: &mut bool, heard: &mut Instant) -> bool {
        if !clear {
            // Nothing may be slipped in: it waits in silence.
            lock(&self.state).used = Instant::now();
            *heard = Instant::now();
            return !has_left(stream);
        }
        // A packet that every player throws away.
        let mut packet = [0xff; PACKET];
        packet[..4].copy_from_slice(&[0x47, 0x1f, 0xff, 0x10]);
        if !std::mem::replace(started, true) && stream.write_all(head(None, 0, false).as_bytes()).is_err() {
            return false;
        }
        lock(&self.state).used = Instant::now();
        // Until the next one, less than the patience of mpv.
        *heard = Instant::now();
        stream.write_all(&packet).is_ok()
    }

    /// For how long the piece that mpv waits for has not come.
    pub(crate) fn lost(&self) -> Duration {
        lock(&self.state).lost.map_or(Duration::ZERO, |since| since.elapsed())
    }

    fn fragmented(&self) -> bool {
        lock(&self.state).levels[0].fragmented()
    }

    /// The piece, and whether it was already on its way because the one before
    /// was read. Those that are far from it are dropped.
    fn ask(self: &Arc<Self>, index: usize, from: u64, early: bool) -> (Arc<Piece>, bool) {
        let mut state = lock(&self.state);
        state.used = Instant::now();
        let wanted = Self::wanted(&state, index, from);
        let kept = index.saturating_sub(1)..index + MOST;
        if !early {
            // What was loaded in advance is used in order, or not at all.
            state.held.retain(|known, held| held.early && !(held.stock && known + 1 < index) || kept.contains(known));
            state.sent.retain(|known, _| kept.contains(known));
            state.reading = index;
        }
        if let Some(held) = state.held.get_mut(&index) {
            let end = lock(&held.piece.content).end;
            // What is there is good in any quality, but never half of each.
            let same = held.level == wanted || (from == 0 && end == Some(End::Whole));
            if same && !matches!(end, Some(End::Broken(_))) {
                // The first picture keeps the whole connection until it is there.
                let expected = !held.early || end.is_some();
                held.early &= early;
                let found = (held.piece.clone(), expected);
                let level = held.level;
                if !early {
                    state.sent.insert(index, level);
                }
                return found;
            }
            if held.level == wanted && end == Some(End::Broken(0)) {
                // The connection was lost on the way: go on from there.
                let piece = held.piece.clone();
                lock(&piece.content).end = None;
                held.early &= early;
                held.task = tokio::spawn(self.clone().fetch(index, wanted, piece.clone()));
                if !early {
                    state.sent.insert(index, wanted);
                }
                return (piece, false);
            }
        }
        if !early {
            state.sent.insert(index, wanted);
        }
        (self.start(&mut state, index, wanted, early), false)
    }

    fn start(self: &Arc<Self>, state: &mut State, index: usize, level: usize, early: bool) -> Arc<Piece> {
        let piece = Arc::new(Piece {
            content: Mutex::new(Content::default()),
            changed: watch::channel(()).0,
        });
        let task = tokio::spawn(self.clone().fetch(index, level, piece.clone()));
        state.held.insert(index, Held { early, stock: early, level, piece: piece.clone(), task });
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
        // One after the other, a single one waits with its connection open. So
        // it is when the pieces come slowly and nobody knows why yet.
        let several = lock(&self.order).0.at_once().unwrap_or(state.quick);
        let width = if several { width } else { width.min(2) };
        let trial = *self.trial.borrow();
        for next in index + 1..(index + width).min(state.levels[0].urls.len()) {
            if next != trial && !state.held.contains_key(&next) {
                let level = Self::wanted(&state, next, 0);
                self.start(&mut state, next, level, false);
            }
        }
    }

    fn drop_unfinished(&self, index: usize, turn: u64) {
        let mut state = lock(&self.state);
        // mpv already asked for something else, which stays.
        if state.turn != turn {
            return;
        }
        state
            .held
            .retain(|known, held| *known == index || held.early || lock(&held.piece.content).end.is_some());
    }

    /// Whether this piece must let another one pass.
    fn gives_way(&self, index: usize) -> bool {
        let now = Instant::now();
        {
            let mut order = lock(&self.order);
            if now.saturating_duration_since(order.1) < Duration::from_millis(40) {
                return index > self.first.load(Ordering::Relaxed);
            }
            order.1 = now;
        }
        let (head, others) = {
            let state = lock(&self.state);
            let head = state.awaited();
            let others = head.map_or(0, |head| {
                state.held.range(head + 1..).filter(|(_, held)| !held.early && held.running()).count()
            });
            (head, others)
        };
        let received = self.received.load(Ordering::Relaxed);
        let first = lock(&self.order).0.follow(now, head, others, received);
        self.first.store(first, Ordering::Relaxed);
        index > first
    }

    fn loading(&self) -> usize {
        let state = lock(&self.state);
        state.held.values().filter(|held| lock(&held.piece.content).end.is_none()).count()
    }

    async fn fetch(self: Arc<Self>, index: usize, level: usize, piece: Arc<Piece>) {
        let url = self.url(index, level);
        let began = Instant::now();
        let before = self.loading();
        let mut raw = lock(&piece.content).taken;
        let mut end = End::Broken(0);
        // Tries in a row that brought nothing.
        let mut attempt = 0;
        for _ in 0..MOST_ATTEMPTS {
            if attempt > 0 {
                tokio::time::sleep(Duration::from_millis(400) * attempt).await;
            }
            let known = raw;
            end = match self.unlock(index, level, &piece).await {
                Ok(()) => self.download(&url, index, &piece, &mut raw, OPENING[attempt.min(1) as usize]).await,
                Err(status) => End::Broken(status),
            };
            // A refusal stays a refusal, except from a busy host: it forgets
            // the other requests after a moment. And two silences are enough: mpv would
            // lose patience before the third.
            let silent = attempt > 0 && raw == 0 && began.elapsed() > OPENING[1];
            let busy = matches!(end, End::Broken(429)) && self.loading() <= 1;
            attempt = if raw > known { 0 } else { attempt + 1 };
            if silent || attempt >= ATTEMPTS || !(busy || matches!(end, End::Broken(0 | 500..))) {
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
                state.levels[level].weigh(index, size as u64);
                state.quick = began.elapsed() < PATIENCE;
                if state.levels[level].model.get().is_none() {
                    if let Some(start) = start_of(&lock(&piece.content).data) {
                        let _ = state.levels[level].model.set((index, start));
                    }
                }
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
                lock(&SHY).get_or_insert_default().insert(host(&url));
            }
            End::Broken(_) => {}
        }
        piece.update(|content| {
            content.end = Some(end);
        });
    }

    /// The key of a closed piece, before its first byte.
    async fn unlock(&self, index: usize, level: usize, piece: &Piece) -> Result<(), u16> {
        let closed = lock(&self.state).levels[level].lock(index).cloned();
        let Some(closed) = closed else { return Ok(()) };
        {
            let content = lock(&piece.content);
            if content.opener.is_some() || content.ready {
                return Ok(());
            }
        }
        let mut keys = self.keys.lock().await;
        let key = match keys.get(&closed.key) {
            Some(key) => *key,
            None => {
                let key = crate::playlist_server::ask_key(&closed.key, &self.headers).await?;
                keys.insert(closed.key.clone(), key);
                key
            }
        };
        lock(&piece.content).opener = Some(Opener::new(&key, closed.start));
        Ok(())
    }

    /// One try, from where the last one stopped.
    async fn download(
        &self,
        url: &str,
        index: usize,
        piece: &Piece,
        raw: &mut u64,
        opening: Duration,
    ) -> End {
        let Ok(http) = WreqHttpClient::new() else { return End::Broken(0) };
        let _asking = Asking::new();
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
        let opened = tokio::time::timeout(opening, http.open(url, &pairs)).await;
        let Ok(Ok(mut answer)) = opened else { return End::Broken(0) };
        if !matches!(answer.status, 200 | 206) {
            return End::Broken(answer.status);
        }
        // Without the range, everything comes again: skip what is known.
        let mut skip = if answer.status == 206 { 0 } else { *raw };
        let total = answer.length.map(|length| length + if answer.status == 206 { *raw } else { 0 });
        let mut start = Vec::new();
        let mut begun = false;
        loop {
            // Its first bytes are there: the connection is open, and a quality
            // on trial can be judged.
            while self.gives_way(index) && begun && lock(&piece.content).ready {
                tokio::time::sleep(Duration::from_millis(50)).await;
            }
            begun = true;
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
            measure(|meter| meter.bytes += chunk.len() as u64);
            self.received.fetch_add(chunk.len() as u64, Ordering::Relaxed);
            let known = skip.min(chunk.len() as u64);
            skip -= known;
            let chunk = &chunk[known as usize..];
            if chunk.is_empty() {
                continue;
            }
            *raw += chunk.len() as u64;
            if lock(&piece.content).ready {
                piece.update(|content| {
                    content.add(chunk);
                    content.taken = *raw;
                });
                continue;
            }
            start.extend_from_slice(chunk);
            let cut = if self.hidden { disguise::video_start(&start) } else { Some(0) };
            if let Some(cut) = cut {
                piece.update(|content| {
                    content.data.clear();
                    content.add(&start[cut..]);
                    content.length = total.map(|total| total.saturating_sub(cut as u64));
                    content.taken = *raw;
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
        piece.update(Content::finish);
        End::Whole
    }

    /// Bytes that the piece mpv waits for still misses.
    pub(crate) fn left(&self) -> u64 {
        let state = lock(&self.state);
        let Some(held) = state.awaited().and_then(|index| state.held.get(&index)) else { return 0 };
        let content = lock(&held.piece.content);
        content.length.map_or(0, |length| length.saturating_sub(content.data.len() as u64))
    }

    /// Bits per second of the quality being read, 0 when nothing came yet.
    pub(crate) fn rate(&self) -> u64 {
        let state = lock(&self.state);
        state.levels[state.level].rate()
    }

    /// Go on with the quality of `address`, without opening the video again:
    /// from the next piece, or with `at` from the piece shown at that time,
    /// which then waits for mpv. At the end of time, from the piece that mpv
    /// waits for. Gives the time where it begins.
    pub(crate) async fn switch(self: &Arc<Self>, address: &str, at: Option<f64>) -> Result<f64, Refusal> {
        let known = {
            let state = lock(&self.state);
            if state.levels[0].shape.is_none() {
                return Err(Refusal::Never);
            }
            state.levels.iter().position(|level| level.address == address)
        };
        let wanted = match known {
            Some(known) => known,
            None => {
                let body = tokio::time::timeout(TRIAL, self.list(address)).await;
                let Ok(Some(body)) = body else { return Err(Refusal::NotNow) };
                let level = Level::read(address, &body, self.hidden);
                let mut state = lock(&self.state);
                if !level.follows(&state.levels[0]) {
                    return Err(Refusal::Unfit);
                }
                // The place of one that no longer serves: a link renewed again
                // and again must not fill the memory.
                let sent: HashSet<usize> = state.sent.values().copied().collect();
                let free = (1..state.levels.len()).find(|one| {
                    *one != state.level
                        && !sent.contains(one)
                        && !state.held.values().any(|held| held.level == *one)
                });
                match free {
                    Some(free) if state.levels.len() >= LEVELS => {
                        state.levels[free] = Arc::new(level);
                        free
                    }
                    _ => {
                        state.levels.push(Arc::new(level));
                        state.levels.len() - 1
                    }
                }
            }
        };
        let (at, index, model, piece, mut task, trial) = {
            let mut state = lock(&self.state);
            let count = state.levels[wanted].urls.len();
            if state.levels[wanted].refused.load(Ordering::Relaxed) {
                return Err(Refusal::Unfit);
            }
            let same = match at {
                None => wanted == state.level,
                // The piece waited for is already in this quality.
                Some(at) if at.is_infinite() => {
                    wanted == state.level && state.held.get(&state.reading).is_some_and(|held| held.level == wanted)
                }
                Some(_) => false,
            };
            if same {
                return Ok(state.levels[0].start(state.reading + 1));
            }
            // What the quality being watched looks like.
            let seen = state.levels.iter().enumerate().find_map(|(level, one)| {
                let (index, start) = one.model.get()?;
                Some((*index, level, start.clone()))
            });
            let model = seen.or_else(|| {
                state.held.iter().find_map(|(index, held)| {
                    let found = start_of(&lock(&held.piece.content).data)?;
                    Some((*index, held.level, found))
                })
            });
            let reading = state.reading;
            let at = at.filter(|at| at.is_finite() || state.awaited().is_some());
            let index = match at {
                Some(at) if at.is_infinite() => reading,
                Some(at) => state.levels[0].piece_at(at),
                // Those that are complete are good to take.
                None => (reading + 1..count)
                    .find(|index| {
                        !state
                            .held
                            .get(index)
                            .is_some_and(|held| lock(&held.piece.content).end == Some(End::Whole))
                    })
                    .unwrap_or(count),
            };
            // Nearly there: it comes sooner than another one from its start.
            let nearly = at.is_some()
                && index == reading
                && state.held.get(&index).is_some_and(|held| {
                    let content = lock(&held.piece.content);
                    content.end.is_none()
                        && content.length.is_some_and(|length| content.data.len() as u64 * 3 > length * 2)
                });
            let (at, index) = if nearly { (None, index + 1) } else { (at, index) };
            if index >= count {
                // The end is already there.
                return Err(Refusal::NotNow);
            }
            // The connection is for the new quality. Nobody waits for these.
            let State { held, serving, .. } = &mut *state;
            held.retain(|known, held| {
                *known == reading
                    || serving.contains_key(known)
                    || held.early
                    || lock(&held.piece.content).end.is_some()
            });
            if at.is_some() {
                // Nor for the one under way: it goes on if this fails.
                if let Some(held) = state.held.get(&reading) {
                    let running = lock(&held.piece.content).end.is_none();
                    if running {
                        held.task.abort();
                        held.piece.update(|content| content.end = Some(End::Broken(0)));
                    }
                }
            }
            let trial = Trial(&self.trial);
            self.trial.send_replace(index);
            let piece = Arc::new(Piece {
                content: Mutex::new(Content::default()),
                changed: watch::channel(()).0,
            });
            let task = tokio::spawn(self.clone().fetch(index, wanted, piece.clone()));
            (at, index, model, piece, Loading(Some(task)), trial)
        };
        // With `at`, the picture will wait for it: the whole piece.
        let found = tokio::time::timeout(if at.is_some() { TRIAL * 2 } else { TRIAL }, async {
            let mut changed = piece.changed.subscribe();
            loop {
                changed.borrow_and_update();
                let (found, end) = {
                    let content = lock(&piece.content);
                    (start_of(&content.data), content.end)
                };
                match end {
                    Some(End::Broken(_)) => return Err(false),
                    Some(End::Whole) => return found.ok_or(true),
                    None if found.is_some() && at.is_none() => return found.ok_or(true),
                    None => {}
                }
                if changed.changed().await.is_err() {
                    return Err(false);
                }
            }
        })
        .await
        .unwrap_or(Err(false));
        let mut state = lock(&self.state);
        let fits = match (&found, &model) {
            (Ok(found), Some((place, level, model))) => {
                found.streams == model.streams
                    && near(
                        found.time - state.levels[wanted].start(index),
                        model.time - state.levels[*level].start(*place),
                    )
            }
            // Nothing to compare with: better to open it properly.
            _ => false,
        };
        if !fits {
            // A bad connection says nothing about the quality itself.
            if model.is_none() || matches!(found, Err(false)) {
                return Err(Refusal::NotNow);
            }
            state.levels[wanted].refused.store(true, Ordering::Relaxed);
            return Err(Refusal::Unfit);
        }
        state.level = wanted;
        if at.is_some() {
            // mpv will read again from here.
            let reading = state.reading;
            state.held.retain(|known, held| *known == reading || held.level == wanted);
        }
        if let Some(task) = task.0.take() {
            state.held.insert(index, Held { early: at.is_some(), stock: false, level: wanted, piece, task });
        }
        let start = state.levels[0].start(index);
        drop(state);
        drop(trial);
        if at.is_some() {
            self.follow(index);
        }
        Ok(start)
    }

    async fn list(&self, address: &str) -> Option<String> {
        let http = WreqHttpClient::new().ok()?;
        let pairs: Vec<(&str, &str)> =
            self.headers.iter().map(|(name, value)| (name.as_str(), value.as_str())).collect();
        let body = crate::api::media::playlist(&http, address, &pairs).await.ok()?;
        crate::playlist_server::with_full_addresses(address, &body)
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
                    let waits = !state.begun && state.held.values().any(|held| held.stock);
                    let recent = state.used.elapsed() < if waits { NEXT } else { FORGOTTEN };
                    if !recent {
                        state.held.clear();
                    }
                    recent
                });
            }
        });
    }
}

/// A download that stops with whoever waited for it.
struct Loading(Option<tokio::task::JoinHandle<()>>);

impl Drop for Loading {
    fn drop(&mut self) {
        if let Some(task) = &self.0 {
            task.abort();
        }
    }
}

/// The same moment, on clocks that start again every 26 hours.
fn near(one: f64, other: f64) -> bool {
    const TURN: f64 = (1u64 << 33) as f64 / 90_000.0;
    let gap = (one - other).rem_euclid(TURN);
    gap.min(TURN - gap) < 0.5
}

/// Whether mpv closed its side.
pub(crate) fn has_left(stream: &TcpStream) -> bool {
    let _ = stream.set_nonblocking(true);
    let left = match stream.peek(&mut [0]) {
        Ok(read) => read == 0,
        Err(error) => error.kind() != std::io::ErrorKind::WouldBlock,
    };
    let _ = stream.set_nonblocking(false);
    left
}

/// Whether anybody is there, whatever they think of us.
async fn answers(url: &str) -> bool {
    let Some(url) = url::Url::parse(url).ok() else { return false };
    let (Some(host), Some(port)) = (url.host_str(), url.port_or_known_default()) else { return false };
    let host = host.trim_matches(['[', ']']);
    let opened = tokio::net::TcpStream::connect((host, port));
    matches!(tokio::time::timeout(Duration::from_secs(3), opened).await, Ok(Ok(_)))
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
    // Hearing 1.1, mpv would ask for two pieces at a time, and wait for the
    // second before it shows the first. The next one is already on its way.
    format!("HTTP/1.0 {status}\r\nContent-Type: {kind}\r\n{size}Connection: close\r\n\r\n")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::playlist_server;
    use std::io::{BufRead, BufReader, Read};
    use std::net::TcpListener;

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
                    let _ = stream.write_all(&data[..(data.len() as f64 * share).ceil() as usize]);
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
        assert!(head.starts_with("HTTP/1.0 206"), "{head}");
        assert_eq!(data, body(5)[1000..]);
    }

    /// A piece of video as a real one starts: tables, then a picture.
    fn film(quality: usize, index: usize, sound: u16, shift: f64, size: usize) -> Vec<u8> {
        fn packet(id: u16, body: &[u8]) -> Vec<u8> {
            let mut packet = vec![0x47, 0x40 | (id >> 8) as u8, id as u8, 0x10];
            packet.extend_from_slice(body);
            packet.resize(188, 0xff);
            packet
        }
        let mut data = packet(0, &[0, 0, 0xb0, 13, 0, 1, 0xc1, 0, 0, 0, 1, 0xf0, 0, 0, 0, 0, 0]);
        let sound = sound.to_be_bytes();
        data.extend(packet(
            0x1000,
            &[
                0, 2, 0xb0, 23, 0, 1, 0xc1, 0, 0, 0xe1, 0, 0xf0, 0, 0x1b, 0xe1, 0, 0xf0, 0, 0x0f, 0xe0 | sound[0],
                sound[1], 0xf0, 0, 0, 0, 0, 0,
            ],
        ));
        let ticks = ((index as f64 * 4.0 + 1.4 + shift) * 90_000.0) as u64;
        data.extend(packet(
            0x100,
            &[
                0, 0, 1, 0xe0, 0, 0, 0x80, 0x80, 5,
                0x21 | (ticks >> 29 & 0x0e) as u8,
                (ticks >> 22) as u8,
                (ticks >> 14 & 0xfe) as u8 | 1,
                (ticks >> 7) as u8,
                (ticks << 1) as u8 | 1,
            ],
        ));
        while data.len() < size {
            data.extend(packet(0x1ff, &[quality as u8, index as u8]));
        }
        data
    }

    struct Films {
        address: String,
        asked: Arc<Mutex<Vec<String>>>,
    }

    /// Serves /q{quality}/list.m3u8 and its pieces; `make` gives the body of
    /// a piece, nothing for a refusal.
    fn films(
        count: impl Fn(usize) -> usize + Send + Sync + 'static,
        line: &'static str,
        make: impl Fn(usize, usize, usize) -> Option<(Vec<u8>, Duration)> + Send + Sync + 'static,
    ) -> Films {
        let server = TcpListener::bind(("127.0.0.1", 0)).unwrap();
        let address = format!("http://{}", server.local_addr().unwrap());
        let asked = Arc::new(Mutex::new(Vec::new()));
        let found = Films { address, asked: asked.clone() };
        let (make, count) = (Arc::new(make), Arc::new(count));
        std::thread::spawn(move || {
            for mut stream in server.incoming().flatten() {
                let (make, asked, count) = (make.clone(), asked.clone(), count.clone());
                std::thread::spawn(move || {
                    let mut lines = BufReader::new(stream.try_clone().unwrap()).lines();
                    let first = lines.next().unwrap().unwrap();
                    let mut from = 0;
                    for line in lines.map_while(Result::ok).take_while(|line| !line.is_empty()) {
                        if let Some(range) = line.to_lowercase().strip_prefix("range: bytes=") {
                            from = range.trim_end_matches('-').parse().unwrap();
                        }
                    }
                    let path = first.split(' ').nth(1).unwrap().to_string();
                    let times = {
                        let mut asked = lock(&asked);
                        asked.push(path.clone());
                        asked.iter().filter(|known| **known == path).count()
                    };
                    let (quality, name) = path[2..].split_once('/').unwrap();
                    let quality: usize = quality.parse().unwrap();
                    let (status, data, pause) = if name == "list.m3u8" {
                        let pieces: String =
                            (0..count(quality)).map(|index| format!("#EXTINF:4,\n{index}.ts\n")).collect();
                        let list = format!("#EXTM3U\n#EXT-X-TARGETDURATION:4\n{line}{pieces}#EXT-X-ENDLIST\n");
                        (200, list.into_bytes(), Duration::ZERO)
                    } else if name == "k" {
                        (200, KEY.to_vec(), Duration::ZERO)
                    } else {
                        let index = name.split('.').next().unwrap().parse().unwrap();
                        match make(quality, index, times) {
                            Some((data, pause)) => (200, data, pause),
                            None => (403, Vec::new(), Duration::ZERO),
                        }
                    };
                    let data = &data[from.min(data.len())..];
                    let status = if from > 0 && status == 200 { 206 } else { status };
                    let _ = write!(
                        stream,
                        "HTTP/1.1 {status} X\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                        data.len()
                    );
                    for part in data.chunks(data.len() / 8 + 1) {
                        std::thread::sleep(pause / 8);
                        if stream.write_all(part).is_err() {
                            return;
                        }
                    }
                });
            }
        });
        found
    }

    impl Films {
        fn list(&self, quality: usize) -> String {
            format!("{}/q{quality}/list.m3u8", self.address)
        }

        /// Opened in the first quality: its address, and those of its pieces.
        fn open(&self) -> (Arc<Ahead>, Vec<String>) {
            let body = String::from_utf8(get(&self.list(0), "").1).unwrap();
            let url = playlist_server::publish(&self.list(0), &body, &[]).unwrap();
            let given = String::from_utf8(get(&url, "").1).unwrap();
            let pieces = given.lines().filter(|line| !line.starts_with('#')).map(str::to_string).collect();
            (playlist_server::relay_of(&url).unwrap(), pieces)
        }

        fn change(&self, relay: &Arc<Ahead>, quality: usize, at: Option<f64>) -> Option<f64> {
            freeflix_http::block_on_io({
                let (relay, list) = (relay.clone(), self.list(quality));
                async move { relay.switch(&list, at).await.ok() }
            })
            .unwrap()
        }
    }

    const QUICK: Duration = Duration::from_millis(40);
    const KEY: [u8; 16] = *b"0123456789abcdef";

    fn usual(quality: usize, index: usize, _: usize) -> Option<(Vec<u8>, Duration)> {
        Some((film(quality, index, 0x101, 0.0, 20_000 + quality * 3_000), QUICK))
    }

    fn quality_of(piece: &[u8]) -> usize {
        piece[188 * 4 + 4] as usize
    }

    #[test]
    fn another_quality_follows_without_opening_again() {
        let host = films(|_| 30, "", usual);
        let (relay, pieces) = host.open();
        for index in 0..3 {
            assert_eq!(quality_of(&get(&pieces[index], "").1), 0);
        }
        let start = host.change(&relay, 1, None).expect("these two fit");
        assert!((12.0..=28.0).contains(&start), "{start}");
        let first = (start / 4.0) as usize;
        for index in 3..30 {
            let (_, data) = get(&pieces[index], "");
            let quality = usize::from(index >= first);
            assert_eq!(data, film(quality, index, 0x101, 0.0, 20_000 + quality * 3_000), "piece {index}");
        }
        // And back, several times in a row.
        for quality in [0, 1, 2, 0] {
            get(&pieces[5], "");
            assert!(host.change(&relay, quality, None).is_some());
            assert_eq!(quality_of(&get(&pieces[14], "").1), quality);
        }
        assert!(relay.rate() > 0);
    }

    #[test]
    fn a_piece_is_never_made_of_two_qualities() {
        let host = films(|_| 30, "", usual);
        let (relay, pieces) = host.open();
        get(&pieces[0], "");
        get(&pieces[1], "");
        host.change(&relay, 1, Some(4.0)).unwrap();
        // mpv asks for the end of a piece that it began to receive before.
        let (_, rest) = get(&pieces[1], "Range: bytes=1000-\r\n");
        assert_eq!(rest, film(0, 1, 0x101, 0.0, 20_000)[1000..]);
        // From its beginning, it is the new one.
        let whole = get(&pieces[1], "").1;
        let now = quality_of(&whole);
        assert_eq!(whole, film(now, 1, 0x101, 0.0, 20_000 + now * 3_000));
        let (_, rest) = get(&pieces[1], "Range: bytes=1000-\r\n");
        assert_eq!(rest, whole[1000..]);
        assert_eq!(quality_of(&get(&pieces[2], "").1), 1);
    }

    #[test]
    fn a_quality_asked_now_waits_ready_where_the_viewer_is() {
        let host = films(|_| 60, "", usual);
        let (relay, pieces) = host.open();
        for index in 0..12 {
            get(&pieces[index], "");
        }
        assert_eq!(host.change(&relay, 2, Some(18.5)), Some(16.0));
        let before = lock(&host.asked).iter().filter(|path| *path == "/q2/4.ts").count();
        assert_eq!(before, 1);
        for index in 4..20 {
            assert_eq!(quality_of(&get(&pieces[index], "").1), 2, "piece {index}");
        }
        assert_eq!(lock(&host.asked).iter().filter(|path| *path == "/q2/4.ts").count(), 1);
    }

    #[test]
    fn qualities_that_do_not_fit_are_left_alone() {
        type Make = fn(usize, usize, usize) -> Option<(Vec<u8>, Duration)>;
        let cases: [(&str, fn(usize) -> usize, &'static str, Make); 7] = [
            ("cut elsewhere", |quality| if quality == 0 { 30 } else { 41 }, "", usual),
            ("another sound", |_| 30, "", |quality, index, _| {
                Some((film(quality, index, 0x101 + quality as u16, 0.0, 20_000), QUICK))
            }),
            ("another clock", |_| 30, "", |quality, index, _| {
                Some((film(quality, index, 0x101, quality as f64 * 3.0, 20_000), QUICK))
            }),
            ("not a video", |_| 30, "", |quality, index, _| {
                Some((if quality == 0 { film(0, index, 0x101, 0.0, 20_000) } else { vec![b'<'; 9000] }, QUICK))
            }),
            ("refused", |_| 30, "", |quality, index, times| usual(quality, index, times).filter(|_| quality == 0)),
            ("fragments", |_| 30, "#EXT-X-MAP:URI=\"init.mp4\"\n", usual),
            ("encrypted", |_| 30, "#EXT-X-KEY:METHOD=SAMPLE-AES,URI=\"http://127.0.0.1:9/k\"\n", |_, index, _| {
                Some((body(index), QUICK))
            }),
        ];
        for (name, count, line, make) in cases {
            let host = films(count, line, make);
            let (relay, pieces) = host.open();
            get(&pieces[0], "");
            let second = get(&pieces[1], "").1;
            assert_eq!(host.change(&relay, 1, None), None, "{name}");
            // The film goes on as if nothing had been asked.
            assert_eq!(get(&pieces[1], "").1, second, "{name}");
            for index in 2..8 {
                assert_eq!(get(&pieces[index], "").1, make(0, index, 1).unwrap().0, "{name} {index}");
            }
        }
    }

    #[test]
    fn a_silent_quality_does_not_hold_the_film_back() {
        let host = films(|_| 30, "", |quality, index, _| {
            Some((film(quality, index, 0x101, 0.0, 20_000), if quality == 0 { QUICK } else { Duration::from_secs(120) }))
        });
        let (relay, pieces) = host.open();
        for index in 0..3 {
            get(&pieces[index], "");
        }
        let began = Instant::now();
        let change = std::thread::spawn({
            let (relay, list) = (relay.clone(), host.list(1));
            move || freeflix_http::block_on_io(async move { relay.switch(&list, None).await.ok() }).unwrap()
        });
        std::thread::sleep(Duration::from_millis(200));
        for index in 3..12 {
            assert_eq!(quality_of(&get(&pieces[index], "").1), 0, "piece {index}");
        }
        assert_eq!(change.join().unwrap(), None);
        assert!(began.elapsed() < Duration::from_secs(20), "{:?}", began.elapsed());
    }

    #[test]
    fn the_last_pieces_may_exist_in_one_quality_only() {
        let host = films(|quality| 12 - quality, "", usual);
        let (relay, pieces) = host.open();
        get(&pieces[0], "");
        assert!(host.change(&relay, 1, None).is_some());
        assert_eq!(quality_of(&get(&pieces[10], "").1), 1);
        assert_eq!(quality_of(&get(&pieces[11], "").1), 0);
        // Nothing left to change at the very end.
        assert_eq!(host.change(&relay, 0, None), None);
    }

    #[test]
    fn the_speed_counts_only_the_time_spent_waiting_for_the_network() {
        let host = films(|_| 6, "", usual);
        let (_, pieces) = host.open();
        let (bytes, busy) = traffic();
        get(&pieces[0], "");
        std::thread::sleep(Duration::from_millis(300));
        let (after, later) = traffic();
        assert!(after - bytes >= 20_000);
        // The other tests share the same counters.
        assert!(later > busy);
    }

    #[test]
    fn clocks_are_compared_around_their_end() {
        assert!(near(10.0, 10.3));
        assert!(!near(10.0, 11.0));
        assert!(near(0.1, 95_443.6));
    }

    /// What a player makes of a piece: the empty packets are not for it.
    fn without_empty(data: &[u8]) -> Vec<u8> {
        data.chunks(188).filter(|packet| packet[..3] != [0x47, 0x1f, 0xff]).flatten().copied().collect()
    }

    #[test]
    fn a_lost_connection_makes_mpv_wait_and_no_piece_is_missing() {
        // For twenty-five seconds, longer than the patience of mpv, the piece
        // does not come: first cut in its middle, then nothing at all.
        let cut = Arc::new(Mutex::new(None::<Instant>));
        let host = films(|_| 30, "", {
            let cut = cut.clone();
            move |quality, index, _| {
                let whole = film(quality, index, 0x101, 0.0, 20_000);
                let down = index == 3 && lock(&cut).get_or_insert_with(Instant::now).elapsed().as_secs() < 25;
                Some((whole, if down { Duration::from_secs(400) } else { QUICK }))
            }
        });
        let (relay, pieces) = host.open();
        for index in 0..3 {
            get(&pieces[index], "");
        }
        let (at, path) = pieces[3].strip_prefix("http://").unwrap().split_once('/').unwrap();
        let mut stream = TcpStream::connect(at).unwrap();
        write!(stream, "GET /{path} HTTP/1.1\r\n\r\n").unwrap();
        stream.set_read_timeout(Some(Duration::from_secs(12))).unwrap();
        let (mut answer, mut part) = (Vec::new(), [0; 4096]);
        loop {
            let read = stream.read(&mut part).expect("mpv would have given up");
            if read == 0 {
                break;
            }
            answer.extend_from_slice(&part[..read]);
        }
        let from = answer.windows(4).position(|end| end == b"\r\n\r\n").unwrap() + 4;
        assert!(lock(&cut).unwrap().elapsed().as_secs() >= 25);
        assert_eq!(without_empty(&answer[from..]), film(0, 3, 0x101, 0.0, 20_000));
        assert_eq!(relay.lost(), Duration::ZERO);
        assert_eq!(get(&pieces[4], "").1, film(0, 4, 0x101, 0.0, 20_000));
    }

    #[test]
    fn a_host_that_breaks_every_piece_in_two_still_gives_them_whole() {
        // Each answer stops after a third of what was asked.
        let host = fake_host(|_, _, _| (206, 0.34));
        let pieces = pieces(&host, 8);
        for index in 0..8 {
            let (_, data) = get(&pieces[index], "");
            assert!(data == body(index), "piece {index}: {}", data.len());
        }
    }

    #[test]
    fn a_link_that_expires_is_replaced_while_the_film_goes_on() {
        // The first link dies at the fifth piece; the second one is the same
        // video, signed again.
        let host = films(|_| 30, "", |quality, index, times| {
            usual(0, index, times).filter(|_| quality > 0 || index < 5)
        });
        let (relay, pieces) = host.open();
        for index in 0..5 {
            get(&pieces[index], "");
        }
        let waiting = std::thread::spawn({
            let piece = pieces[5].clone();
            move || get(&piece, "").1
        });
        std::thread::sleep(Duration::from_secs(2));
        assert!(relay.lost() > Duration::from_millis(500), "{:?}", relay.lost());
        assert!(host.change(&relay, 1, None).is_some());
        assert_eq!(without_empty(&waiting.join().unwrap()), film(0, 5, 0x101, 0.0, 20_000));
        for index in 6..30 {
            assert_eq!(get(&pieces[index], "").1, film(0, index, 0x101, 0.0, 20_000), "piece {index}");
        }
        // Many times, as in a very long film.
        for _ in 0..3 {
            for quality in 1..14 {
                get(&pieces[8], "");
                assert!(host.change(&relay, quality, None).is_some(), "{quality}");
            }
        }
    }

    /// The same film, closed: each piece starts from its number.
    fn closed(quality: usize, index: usize, times: usize) -> Option<(Vec<u8>, Duration)> {
        let (data, pause) = usual(quality, index, times)?;
        Some((crate::unlock::closed(&KEY, (index as u128).to_be_bytes(), &data), pause))
    }

    const CLOSED: &str = "#EXT-X-KEY:METHOD=AES-128,URI=\"k\"\n";

    #[test]
    fn a_closed_film_is_opened_here() {
        let host = films(|_| 30, CLOSED, closed);
        let (relay, pieces) = host.open();
        // Loaded in advance: no size is announced that would not be the real one.
        for index in 0..2 {
            let (head, data) = get(&format!("{}?early", pieces[index]), "");
            let size = head.lines().find_map(|line| line.strip_prefix("Content-Length: "));
            assert!(size.is_none_or(|size| size.parse() == Ok(data.len())), "{head}");
        }
        for index in 0..4 {
            assert_eq!(get(&pieces[index], "").1, film(0, index, 0x101, 0.0, 20_000), "piece {index}");
        }
        let (_, rest) = get(&pieces[3], "Range: bytes=1000-\r\n");
        assert_eq!(rest, film(0, 3, 0x101, 0.0, 20_000)[1000..]);
        // Another quality follows, as for the others.
        let first = (host.change(&relay, 1, None).expect("these two fit") / 4.0) as usize;
        for index in 4..30 {
            let quality = usize::from(index >= first);
            let whole = film(quality, index, 0x101, 0.0, 20_000 + quality * 3_000);
            assert_eq!(get(&pieces[index], "").1, whole, "piece {index}");
        }
        for quality in 0..2 {
            let keys = lock(&host.asked).iter().filter(|path| **path == format!("/q{quality}/k")).count();
            assert_eq!(keys, 1, "the key of {quality}");
        }
    }

    #[test]
    fn a_closed_film_waits_for_the_connection_too() {
        // From the fourth piece, half of an answer, then nothing for a while.
        static CUT: Mutex<Option<Instant>> = Mutex::new(None);
        let host = films(|_| 12, CLOSED, |quality, index, times| {
            if index >= 3 {
                let since = *lock(&CUT).get_or_insert_with(Instant::now);
                if since.elapsed() < Duration::from_secs(5) {
                    return None;
                }
            }
            closed(quality, index, times)
        });
        let (_, pieces) = host.open();
        for index in 0..12 {
            let data = without_empty(&get(&pieces[index], "").1);
            assert_eq!(data, film(0, index, 0x101, 0.0, 20_000), "piece {index}");
        }
    }

    #[test]
    fn opened_without_a_connection_the_film_is_not_skipped_to_its_end() {
        let gone = TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap();
        for line in ["", "#EXT-X-KEY:METHOD=AES-128,URI=\"k\"\n"] {
            let list: String = (0..60).map(|index| format!("#EXTINF:4,\n{index}.ts\n")).collect();
            let address = format!("http://{gone}/v/p.m3u8");
            let list = format!("#EXTM3U\n{line}{list}#EXT-X-ENDLIST\n");
            let url = playlist_server::publish(&address, &list, &[]).unwrap();
            let given = || {
                let given = String::from_utf8(get(&url, "").1).unwrap();
                given.lines().filter(|line| !line.starts_with('#')).map(str::to_string).collect::<Vec<_>>()
            };
            let pieces = given();
            for piece in &pieces[..2] {
                get(piece, "");
            }
            let began = Instant::now();
            for piece in &pieces[2..] {
                assert!(get(piece, "").0.starts_with("HTTP/1.1 404"));
            }
            assert!(began.elapsed() < Duration::from_secs(1), "{:?}", began.elapsed());
            // Opened again, it is given another chance.
            given();
            assert!(!lock(&playlist_server::relay_of(&url).unwrap().state).doomed);
        }
    }

    #[test]
    fn a_single_missing_piece_does_not_stop_the_film() {
        let host = films(|_| 12, "", |quality, index, times| usual(quality, index, times).filter(|_| index != 4));
        let (_, pieces) = host.open();
        let began = Instant::now();
        for index in 0..12 {
            let (head, data) = get(&pieces[index], "");
            if index == 4 {
                assert!(head.starts_with("HTTP/1.1 302"), "{head}");
            } else {
                assert_eq!(data, film(0, index, 0x101, 0.0, 20_000), "piece {index}");
            }
        }
        assert!(began.elapsed() < Duration::from_secs(10));
    }

    #[test]
    fn a_heavy_piece_on_a_poor_connection_gives_way_to_a_light_one() {
        // The fourth piece of the first quality would take two minutes.
        let host = films(|_| 30, "", |quality, index, _| {
            let slow = quality == 0 && index >= 3;
            let size = if quality == 0 { 400_000 } else { 20_000 };
            Some((film(quality, index, 0x101, 0.0, size), if slow { Duration::from_secs(120) } else { QUICK }))
        });
        let (relay, pieces) = host.open();
        for index in 0..3 {
            get(&pieces[index], "");
        }
        let (at, path) = pieces[3].strip_prefix("http://").unwrap().split_once('/').unwrap();
        let mut stuck = TcpStream::connect(at).unwrap();
        write!(stuck, "GET /{path} HTTP/1.1\r\n\r\n").unwrap();
        std::thread::sleep(Duration::from_millis(600));
        let began = Instant::now();
        assert_eq!(host.change(&relay, 1, Some(12.5)), Some(12.0));
        drop(stuck);
        assert_eq!(quality_of(&get(&pieces[3], "").1), 1);
        assert!(began.elapsed() < Duration::from_secs(3), "{:?}", began.elapsed());
    }

    #[test]
    fn a_heavy_piece_is_replaced_while_the_picture_goes_on() {
        let host = films(|_| 30, "", |quality, index, _| {
            let slow = quality == 0 && index == 3;
            let size = if quality == 0 { 400_000 } else { 20_000 };
            Some((film(quality, index, 0x101, 0.0, size), if slow { Duration::from_secs(32) } else { QUICK }))
        });
        let (relay, pieces) = host.open();
        for index in 0..3 {
            get(&pieces[index], "");
        }
        let (at, path) = pieces[3].strip_prefix("http://").unwrap().split_once('/').unwrap();
        let mut reading = TcpStream::connect(at).unwrap();
        write!(reading, "GET /{path} HTTP/1.1\r\n\r\n").unwrap();
        let start = Instant::now();
        while relay.left() == 0 {
            assert!(start.elapsed() < Duration::from_secs(9));
            std::thread::sleep(Duration::from_millis(20));
        }
        assert_eq!(host.change(&relay, 1, Some(f64::INFINITY)), Some(12.0));
        // What is in advance is still being shown: mpv keeps its request.
        std::thread::sleep(Duration::from_secs(2));
        reading.set_read_timeout(Some(Duration::from_secs(1))).unwrap();
        let mut given = [0; 65_536];
        while reading.read(&mut given).is_ok_and(|read| read > 0) {}
        // Told to go there, it must get something to hear it.
        relay.release();
        assert!(reading.read(&mut given).unwrap() > 0);
        let heavy = || lock(&host.asked).iter().filter(|path| *path == "/q0/3.ts").count();
        assert_eq!((heavy(), relay.lost()), (1, Duration::ZERO));
        let began = Instant::now();
        assert_eq!(quality_of(&get(&pieces[3], "").1), 1);
        assert_eq!(quality_of(&get(&pieces[4], "").1), 1);
        assert!(began.elapsed() < Duration::from_secs(1), "{:?}", began.elapsed());
        // The first request ends by itself, and breaks nothing.
        reading.set_read_timeout(Some(Duration::from_secs(3))).unwrap();
        reading.read_to_end(&mut Vec::new()).unwrap();
        assert_eq!(quality_of(&get(&pieces[5], "").1), 1);
        assert_eq!(heavy(), 1);
    }

    #[test]
    fn mpv_reads_one_piece_at_a_time() {
        let host = films(|_| 30, "", usual);
        let (_, pieces) = host.open();
        assert!(get(&pieces[0], "").0.starts_with("HTTP/1.0 200"));
    }

    #[test]
    fn a_connection_shared_by_four_pieces_gives_the_first_one_first() {
        // Two hundred kilobytes per second for all of them together.
        let given = Arc::new(Mutex::new((Instant::now(), 0.0_f64)));
        let server = TcpListener::bind("127.0.0.1:0").unwrap();
        let address = format!("http://{}", server.local_addr().unwrap());
        std::thread::spawn(move || {
            for mut stream in server.incoming().flatten() {
                let given = given.clone();
                // What waits in the host itself does not take the connection.
                socket2::SockRef::from(&stream).set_send_buffer_size(8_000).unwrap();
                std::thread::spawn(move || {
                    let first = BufReader::new(stream.try_clone().unwrap()).lines().next().unwrap().unwrap();
                    let index: usize = first.split(['/', '.']).nth(1).unwrap().parse().unwrap();
                    let data = film(0, index, 0x101, 0.0, if index == 0 { 20_000 } else { 400_000 });
                    let _ = write!(stream, "HTTP/1.1 200 X\r\nContent-Length: {}\r\n\r\n", data.len());
                    for part in data.chunks(4000) {
                        loop {
                            let mut given = lock(&given);
                            let allowed = given.0.elapsed().as_secs_f64() * 200_000.0;
                            if given.1 < allowed {
                                given.1 = given.1.max(allowed - 20_000.0) + part.len() as f64;
                                break;
                            }
                            drop(given);
                            std::thread::sleep(Duration::from_millis(5));
                        }
                        if stream.write_all(part).is_err() {
                            return;
                        }
                    }
                });
            }
        });
        let host = Films { address, asked: Arc::default() };
        let list: String = (0..30).map(|index| format!("#EXTINF:4,\n{}/{index}.ts\n", host.address)).collect();
        let url = playlist_server::publish(
            &host.list(0),
            &format!("#EXTM3U\n#EXT-X-TARGETDURATION:4\n{list}#EXT-X-ENDLIST\n"),
            &[],
        )
        .unwrap();
        let given = String::from_utf8(get(&url, "").1).unwrap();
        let pieces: Vec<&str> = given.lines().filter(|line| !line.starts_with('#')).collect();
        get(pieces[0], "");
        let began = Instant::now();
        let times: Vec<f64> = (1..5)
            .map(|index| {
                assert!(without_empty(&get(pieces[index], "").1) == film(0, index, 0x101, 0.0, 400_000));
                began.elapsed().as_secs_f64()
            })
            .collect();
        // Two seconds each: all at once, the first would come after eight.
        assert!(times[0] < 7.2, "{times:?}");
        assert!(times[3] < 11.0, "{times:?}");
    }

    #[test]
    fn a_change_that_fails_leaves_the_piece_under_way_alone() {
        let host = films(|_| 30, "", |quality, index, _| {
            let whole = film(quality, index, 0x101 + quality as u16, 0.0, 60_000);
            Some((whole, if index == 3 { Duration::from_secs(4) } else { QUICK }))
        });
        let (relay, pieces) = host.open();
        for index in 0..3 {
            get(&pieces[index], "");
        }
        let reading = std::thread::spawn({
            let piece = pieces[3].clone();
            move || get(&piece, "").1
        });
        std::thread::sleep(Duration::from_millis(1500));
        assert_eq!(host.change(&relay, 1, Some(12.5)), None);
        assert_eq!(without_empty(&reading.join().unwrap()), film(0, 3, 0x101, 0.0, 60_000));
    }
}
