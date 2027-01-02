//! Downloader built into the app, for systems without yt-dlp (Android).
//!
//! HLS segments are fetched separately and kept until the end, so a pause, a
//! lost connection or a renewed link never costs what is already on disk.
//! Plain files are resumed with a range request.

use std::fs::{self, File, OpenOptions};
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::time::{Duration, Instant};

use aes::cipher::{BlockDecrypt, KeyInit};
use anyhow::{anyhow, bail, Result};
use futures::{StreamExt, TryStreamExt};

use freeflix_http::{block_on_io, StreamResponse, WreqHttpClient};

use crate::clock::{self, Clock};
use crate::{android, disguise, limits};
use crate::api::media::nominal_height;

const CONCURRENT_SEGMENTS: usize = 6;
const SEGMENT_ATTEMPTS: u32 = 5;
const LIST_ATTEMPTS: u32 = 4;
/// A plain file is asked in parts of this size, several at once: many hosts
/// slow each connection down.
const BLOCK: u64 = if cfg!(test) { 64 << 10 } else { 8 << 20 };
const FILE_CONNECTIONS: usize = 4;
const BLOCK_ATTEMPTS: u32 = 3;
/// Nobody answers at all: the connection is looked at after this many tries.
const SILENT_ATTEMPTS: u32 = 2;
/// A piece on its way is written down each time it grows by this much.
const HALF_EVERY: usize = 1 << 20;
/// A cut connection that brought at least this was worth it: go on.
const WORTH: usize = 32 << 10;
/// A live stream only lists its last minutes: longer than this is a film whose
/// host forgot to write the end.
const SURELY_WHOLE: f64 = 600.0;
const STALL_TIMEOUT: Duration = Duration::from_secs(30);

pub(crate) struct Request<'a> {
    /// Every player was tried: accept the pieces that nobody has any more.
    pub forgiving: bool,
    /// Whose video it is: the pieces of two players are never mixed.
    pub(crate) player: &'a str,
    pub(crate) url: &'a str,
    pub(crate) headers: &'a [(String, String)],
    /// Wanted video height, 0 for the best available.
    pub(crate) height: u32,
    pub(crate) temp_dir: &'a Path,
    pub(crate) out_dir: &'a Path,
    pub(crate) stem: &'a str,
}

/// Where a download stands. `total` is an estimate for a video in pieces, 0
/// while nothing is known.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) struct Report {
    pub(crate) percent: f64,
    pub(crate) received: u64,
    pub(crate) total: u64,
    /// Bytes per second, over the last seconds.
    pub(crate) speed: f64,
}

impl Report {
    pub(crate) fn seconds_left(&self) -> Option<f64> {
        let left = self.total.checked_sub(self.received)? as f64;
        (self.speed > 0.0 && self.total > 0).then(|| left / self.speed)
    }
}

pub(crate) type Progress<'a> = &'a (dyn Fn(Report) + Sync);

pub(crate) const NO_SPACE: &str = "Pas assez de place sur le disque";

const REPORT_EVERY: Duration = Duration::from_millis(500);

/// Speed of the moment: the average since the start hides a connection that
/// slows down or comes back.
#[derive(Default)]
struct Speed(std::collections::VecDeque<(f64, u64)>);

impl Speed {
    /// `at` in seconds, `bytes` received since the start.
    fn at(&mut self, at: f64, bytes: u64) -> f64 {
        self.0.push_back((at, bytes));
        while self.0.len() > 2 && at - self.0[0].0 > 6.0 {
            self.0.pop_front();
        }
        let (since, before) = self.0[0];
        if at - since < 0.2 {
            return 0.0;
        }
        bytes.saturating_sub(before) as f64 / (at - since)
    }
}

/// Pieces that are complete, plus the part received of those on their way:
/// eight pieces at once on a slow line would otherwise show nothing for
/// minutes, then jump.
fn pieces_report(done: usize, total: usize, kept: u64, on_the_way: u64, active: usize) -> Report {
    // Until one piece is complete, their size is only a guess.
    let average = if done > 0 { (kept / done as u64).max(1) } else { 1_500_000 };
    let partial = (on_the_way as f64 / average as f64).min(active as f64 * 0.95);
    let pieces = (done as f64 + partial).min(total as f64);
    let received = kept + on_the_way;
    Report {
        percent: pieces / total.max(1) as f64 * 100.0,
        received,
        total: if done > 0 { (average * total as u64).max(received) } else { 0 },
        speed: 0.0,
    }
}
pub(crate) type Running<'a> = &'a (dyn Fn() -> bool + Sync);

/// Returns false when the user stopped the download.
pub(crate) fn download(
    request: &Request<'_>,
    running: Running<'_>,
    progress: Progress<'_>,
) -> Result<bool> {
    block_on_io(async {
        let http = WreqHttpClient::new()?;
        let job = async {
            let address = request.url.to_ascii_lowercase();
            if address.contains(".m3u8") || address.contains("/master.txt") {
                let body = text(&http, request.url, request.headers).await?;
                return hls(&http, request, body, progress).await;
            }
            file(&http, request, progress).await
        };
        // Dropping the job closes its connections at once.
        tokio::select! {
            result = job => result.map(|_| true),
            _ = async {
                while running() {
                    tokio::time::sleep(Duration::from_millis(200)).await;
                }
            } => Ok(false),
        }
    })?
}

async fn open(
    http: &WreqHttpClient,
    url: &str,
    headers: &[(String, String)],
    range: Option<String>,
) -> Result<StreamResponse> {
    let mut all: Vec<(&str, &str)> = headers
        .iter()
        .map(|(name, value)| (name.as_str(), value.as_str()))
        .collect();
    if let Some(range) = &range {
        all.push(("Range", range.as_str()));
        // A compressed answer would not match the requested offsets.
        all.push(("Accept-Encoding", "identity"));
    }
    let response = tokio::time::timeout(STALL_TIMEOUT, http.open(url, &all))
        .await
        .map_err(|_| anyhow!("le serveur ne répond pas"))??;
    if !(200..300).contains(&response.status) {
        bail!("HTTP {}", response.status);
    }
    Ok(response)
}

async fn next_chunk(response: &mut StreamResponse) -> Result<Option<Vec<u8>>> {
    let chunk = tokio::time::timeout(STALL_TIMEOUT, response.chunk())
        .await
        .map_err(|_| anyhow!("la connexion s'est arrêtée"))??;
    limits::pace(chunk.as_ref().map_or(0, Vec::len)).await;
    Ok(chunk)
}

/// Said at the beginning, not after hours of download.
fn check_space(folder: &Path, received: u64, total: u64) -> Result<()> {
    let missing = limits::free_space(folder)
        .and_then(|free| limits::missing_space(free, received, total));
    match missing {
        Some(missing) => bail!(
            "{NO_SPACE} : il manque environ {} Mo.",
            missing.div_ceil(1_000_000)
        ),
        None => Ok(()),
    }
}

async fn bytes(
    http: &WreqHttpClient,
    url: &str,
    headers: &[(String, String)],
    range: Option<(u64, u64)>,
    received: &AtomicU64,
) -> Result<Vec<u8>> {
    let header = range.map(|(start, length)| format!("bytes={start}-{}", start + length - 1));
    let mut response = open(http, url, headers, header).await?;
    if range.is_some() && response.status != 206 {
        bail!("ce serveur ne permet pas la lecture par morceaux");
    }
    let expected = response.length;
    let mut data = Vec::with_capacity(expected.unwrap_or(0).min(32 << 20) as usize);
    while let Some(chunk) = next_chunk(&mut response).await? {
        received.fetch_add(chunk.len() as u64, Ordering::Relaxed);
        data.extend_from_slice(&chunk);
    }
    if expected.is_some_and(|expected| (data.len() as u64) < expected) {
        bail!("morceau incomplet");
    }
    Ok(data)
}

/// A piece on its way, kept on the disk: a cut connection, a pause or a closed
/// application then costs nothing.
struct Half {
    path: PathBuf,
    data: Vec<u8>,
    /// What the disk has of it.
    saved: usize,
}

impl Half {
    fn open(path: PathBuf) -> Self {
        let data = fs::read(&path).unwrap_or_default();
        Self { path, saved: data.len(), data }
    }

    fn add(&mut self, chunk: &[u8]) {
        self.data.extend_from_slice(chunk);
        if self.data.len() - self.saved >= HALF_EVERY {
            self.save();
        }
    }

    fn save(&mut self) {
        let written = OpenOptions::new()
            .create(true)
            .append(self.saved > 0)
            .write(true)
            .truncate(self.saved == 0)
            .open(&self.path)
            .and_then(|mut file| file.write_all(&self.data[self.saved..]));
        if written.is_ok() {
            self.saved = self.data.len();
        } else {
            // Only a comfort: the piece itself says when the disk is full.
            let _ = fs::remove_file(&self.path);
            self.saved = 0;
        }
    }

    fn restart(&mut self) {
        self.data.clear();
        if std::mem::take(&mut self.saved) > 0 {
            let _ = fs::remove_file(&self.path);
        }
    }

    /// The piece is whole, and waits for those before it.
    fn keep(&mut self) -> Vec<u8> {
        self.save();
        self.saved = 0;
        std::mem::take(&mut self.data)
    }

    /// The piece is whole, its copy has no use left.
    fn take(&mut self) -> Vec<u8> {
        let data = std::mem::take(&mut self.data);
        self.restart();
        data
    }
}

impl Drop for Half {
    fn drop(&mut self) {
        if self.data.len() > self.saved {
            self.save();
        }
    }
}

/// What all the connections of a download share.
struct Crew {
    /// Everything that came, for the speed.
    received: AtomicU64,
    /// Bytes of the pieces that are not complete yet.
    on_the_way: AtomicU64,
    places: tokio::sync::Semaphore,
    width: AtomicUsize,
    /// Some piece was given: the link is good.
    served: AtomicBool,
}

impl Crew {
    fn new(width: usize) -> Self {
        Self {
            received: AtomicU64::new(0),
            on_the_way: AtomicU64::new(0),
            places: tokio::sync::Semaphore::new(width),
            width: AtomicUsize::new(width),
            served: AtomicBool::new(false),
        }
    }

    /// This host does not like so many connections. False when there is only
    /// one left.
    fn narrow(&self, place: tokio::sync::SemaphorePermit<'_>) -> bool {
        let less = self.width.fetch_update(Ordering::SeqCst, Ordering::SeqCst, |width| {
            (width > 1).then(|| width - 1)
        });
        if less.is_ok() {
            place.forget();
        }
        less.is_ok()
    }
}

/// Where an answer starts, when it says so.
fn starts_at(response: &StreamResponse) -> Option<u64> {
    let range = response.header("content-range")?.trim().strip_prefix("bytes ")?;
    range.split_once('-')?.0.trim().parse().ok()
}

/// A piece, whole: `range` is its place in a larger file. What comes before a
/// cut is kept, and only the rest is asked again.
async fn piece(
    http: &WreqHttpClient,
    url: &str,
    headers: &[(String, String)],
    range: Option<(u64, u64)>,
    half: PathBuf,
    attempts: u32,
    keep: bool,
    crew: &Crew,
) -> Result<Vec<u8>> {
    let mut half = Half::open(half);
    crew.on_the_way.fetch_add(half.data.len() as u64, Ordering::Relaxed);
    let result = async {
        let (mut attempt, mut silent, mut doubts) = (1, 0, 0);
        let mut seen = crew.received.load(Ordering::Relaxed);
        loop {
            let place = crew.places.acquire().await.expect("never closed");
            let before = half.data.len();
            let error = match more(http, url, headers, range, &mut half, crew).await {
                Ok(()) => {
                    crew.served.store(true, Ordering::Relaxed);
                    return Ok(());
                }
                Err(error) => error,
            };
            let busy = ["HTTP 429", "HTTP 503", "HTTP 509"].iter().any(|code| error.to_string().contains(code));
            // Refused beside others: too many at once, perhaps. A dead link
            // refuses them all: there is soon nothing left to narrow.
            let crowded = error.to_string().contains("HTTP 403");
            let narrowed = if busy || crowded {
                crew.narrow(place)
            } else {
                drop(place);
                false
            };
            if narrowed {
                tokio::time::sleep(Duration::from_secs(1)).await;
                continue;
            }
            // Those that left before it became narrow are still on their way.
            if crowded && doubts < 3 && crew.served.load(Ordering::Relaxed) {
                doubts += 1;
                tokio::time::sleep(Duration::from_secs(doubts)).await;
                continue;
            }
            if refused(&error) {
                return Err(error);
            }
            if half.data.len() >= before + WORTH {
                (attempt, silent) = (1, 0);
                tokio::time::sleep(Duration::from_millis(500)).await;
                continue;
            }
            // While the others receive something, the connection is only bad.
            let received = crew.received.load(Ordering::Relaxed);
            let alive = received > seen || error.to_string().contains("HTTP ");
            (seen, silent) = (received, if alive { 0 } else { silent + 1 });
            if attempt >= attempts || silent >= SILENT_ATTEMPTS {
                return Err(error);
            }
            tokio::time::sleep(Duration::from_secs(1 << attempt)).await;
            attempt += 1;
        }
    }
    .await;
    crew.on_the_way.fetch_sub(half.data.len() as u64, Ordering::Relaxed);
    result.map(|()| if range.is_some() && keep { half.keep() } else { half.take() })
}

/// The rest of a piece, after what is already there.
async fn more(
    http: &WreqHttpClient,
    url: &str,
    headers: &[(String, String)],
    range: Option<(u64, u64)>,
    half: &mut Half,
    crew: &Crew,
) -> Result<()> {
    let restart = |half: &mut Half| {
        crew.on_the_way.fetch_sub(half.data.len() as u64, Ordering::Relaxed);
        half.restart();
    };
    if range.is_some_and(|(_, length)| half.data.len() as u64 > length) {
        restart(half);
    }
    let have = half.data.len() as u64;
    let (from, header) = match range {
        Some((_, length)) if have == length => return Ok(()),
        Some((start, length)) => (start + have, Some(format!("bytes={}-{}", start + have, start + length - 1))),
        None if have > 0 => (have, Some(format!("bytes={have}-"))),
        None => (0, None),
    };
    let mut response = match open(http, url, headers, header.clone()).await {
        Err(error) if range.is_none() && have > 0 && error.to_string().contains("HTTP 416") => {
            // Nothing more, or another piece: a whole new one is sure.
            restart(half);
            open(http, url, headers, None).await?
        }
        other => other?,
    };
    if half.data.len() as u64 == have && header.is_some() {
        let follows = response.status == 206 && starts_at(&response).is_none_or(|start| start == from);
        if !follows && range.is_some() {
            bail!("ce serveur ne permet pas la lecture par morceaux");
        }
        if !follows {
            // Everything comes again.
            restart(half);
            if response.status == 206 {
                response = open(http, url, headers, None).await?;
            }
        }
    }
    let expected = response.length;
    let wanted = range.map(|(_, length)| length - half.data.len() as u64);
    let mut came = 0u64;
    while let Some(mut chunk) = next_chunk(&mut response).await? {
        if let Some(wanted) = wanted {
            chunk.truncate((wanted - came) as usize);
        }
        came += chunk.len() as u64;
        crew.received.fetch_add(chunk.len() as u64, Ordering::Relaxed);
        crew.on_the_way.fetch_add(chunk.len() as u64, Ordering::Relaxed);
        half.add(&chunk);
        if wanted == Some(came) {
            return Ok(());
        }
    }
    if expected.is_some_and(|expected| came < expected) || wanted.is_some_and(|wanted| came < wanted) {
        bail!("morceau incomplet");
    }
    Ok(())
}

async fn text(http: &WreqHttpClient, url: &str, headers: &[(String, String)]) -> Result<String> {
    let data = insist(http, url, headers).await?;
    Ok(String::from_utf8_lossy(&data).into_owned())
}

/// A list or a key: small, and nothing works without it.
async fn insist(
    http: &WreqHttpClient,
    url: &str,
    headers: &[(String, String)],
) -> Result<Vec<u8>> {
    let mut attempt = 1;
    loop {
        match bytes(http, url, headers, None, &AtomicU64::new(0)).await {
            Err(error) if attempt < LIST_ATTEMPTS && !refused(&error) => {
                tokio::time::sleep(Duration::from_secs(attempt.into())).await;
                attempt += 1;
            }
            answer => return answer,
        }
    }
}

// --- HLS ---------------------------------------------------------------------

/// Splits `A=1,B="x,y"`, where quoted values may contain commas.
pub(crate) fn attributes(line: &str) -> Vec<(String, String)> {
    let mut parts = vec![String::new()];
    let mut quoted = false;
    for character in line.chars() {
        match character {
            '"' => quoted = !quoted,
            ',' if !quoted => parts.push(String::new()),
            _ => parts.last_mut().expect("never empty").push(character),
        }
    }
    parts
        .into_iter()
        .filter_map(|part| {
            let (key, value) = part.split_once('=')?;
            Some((key.trim().to_ascii_uppercase(), value.trim().to_string()))
        })
        .collect()
}

pub(crate) fn attribute<'a>(attributes: &'a [(String, String)], key: &str) -> Option<&'a str> {
    attributes
        .iter()
        .find(|(name, _)| name == key)
        .map(|(_, value)| value.as_str())
}

/// The quality to use when [wanted] may be missing, as in the player: low stays
/// low, high stays high, then the nearest one. Unknown heights are 0.
pub(crate) fn closest_height(heights: &[u32], wanted: u32) -> Option<u32> {
    heights
        .iter()
        .copied()
        .filter(|height| *height > 0)
        .min_by_key(|height| height_distance(*height, wanted))
        .or(heights.first().copied())
}

/// 0 for the wanted height itself; the larger, the further.
pub(crate) fn height_distance(height: u32, wanted: u32) -> u64 {
    if height == 0 || wanted == 0 {
        return if wanted == 0 { 0 } else { u64::MAX };
    }
    let (low, high) = (height.min(wanted) as u64, height.max(wanted) as u64);
    let other_kind = (height >= 720) != (wanted >= 720);
    (high * 1000 / low - 1000) + if other_kind { 1_000_000 } else { 0 }
}

/// Links of the picture to download, and of its sound when it is published
/// apart; then its height, 0 when it is not said. A variant that holds both is
/// preferred at the same height.
fn pick_variant(
    master_url: &str,
    body: &str,
    height: u32,
) -> Result<(String, Option<String>, u32)> {
    let base = url::Url::parse(master_url)?;
    let sounds: Vec<Vec<(String, String)>> = body
        .lines()
        .filter_map(|line| line.trim().strip_prefix("#EXT-X-MEDIA:"))
        .map(attributes)
        .filter(|media| {
            attribute(media, "TYPE") == Some("AUDIO") && attribute(media, "URI").is_some()
        })
        .collect();
    let sound_of = |group: &str| {
        let mut group = sounds.iter().filter(|media| attribute(media, "GROUP-ID") == Some(group));
        let first = group.clone().next();
        group
            .find(|media| attribute(media, "DEFAULT") == Some("YES"))
            .or(first)
            .and_then(|media| attribute(media, "URI"))
    };
    let mut variants = Vec::new();
    let mut pending = None;
    for line in body.lines().map(str::trim) {
        if let Some(info) = line.strip_prefix("#EXT-X-STREAM-INF:") {
            pending = Some(attributes(info));
        } else if !line.is_empty() && !line.starts_with('#') {
            let Some(info) = pending.take() else { continue };
            let sound = match attribute(&info, "AUDIO").and_then(sound_of) {
                Some(link) => Some(base.join(link)?.to_string()),
                None => None,
            };
            let rows = attribute(&info, "RESOLUTION")
                .and_then(|size| size.split_once('x'))
                .and_then(|(columns, rows)| Some((columns.parse().ok()?, rows.parse().ok()?)))
                .map_or(0, |(columns, rows)| nominal_height(columns, rows));
            let bandwidth = attribute(&info, "BANDWIDTH")
                .and_then(|value| value.parse::<u64>().ok())
                .unwrap_or(0);
            variants.push((rows, sound.is_none(), bandwidth, base.join(line)?.to_string(), sound));
        }
    }
    variants.sort_by_key(|(rows, whole, bandwidth, _, _)| (*rows, *whole, *bandwidth));
    let heights: Vec<u32> = variants.iter().map(|(rows, ..)| *rows).collect();
    let wanted = match height {
        0 => variants.last(),
        _ => closest_height(&heights, height)
            // The best of those with that height.
            .and_then(|closest| variants.iter().rev().find(|(rows, ..)| *rows == closest)),
    };
    wanted
        .map(|(rows, _, _, link, sound)| (link.clone(), sound.clone(), *rows))
        .ok_or_else(|| anyhow!("ce lecteur ne propose aucune vidéo"))
}

#[derive(Clone, Debug, PartialEq)]
struct Key {
    url: String,
    iv: [u8; 16],
}

#[derive(Clone, Debug, PartialEq)]
struct Segment {
    url: String,
    range: Option<(u64, u64)>,
    key: Option<Key>,
    /// In seconds, 0 for a header.
    length: f64,
}

struct Playlist {
    segments: Vec<Segment>,
    /// Fragmented MP4 instead of MPEG-TS.
    mp4: bool,
    /// In seconds.
    duration: f64,
}

pub(crate) fn parse_iv(value: &str) -> Option<[u8; 16]> {
    let hex = value.trim_start_matches("0x").trim_start_matches("0X");
    u128::from_str_radix(hex, 16).ok().map(u128::to_be_bytes)
}

fn parse_playlist(playlist_url: &str, body: &str) -> Result<Playlist> {
    if !body.contains("#EXTM3U") {
        bail!("le lien ne mène pas à une vidéo");
    }
    let base = url::Url::parse(playlist_url)?;
    let mut segments = Vec::new();
    let mut mp4 = false;
    let mut duration = 0.0;
    let mut length = 0.0;
    let mut sequence: u64 = 0;
    let mut key: Option<(String, Option<[u8; 16]>)> = None;
    let mut range: Option<(u64, u64)> = None;
    let mut range_end = 0;
    let parse_range = |value: &str, previous_end: u64| -> Option<(u64, u64)> {
        let (length, start) = match value.split_once('@') {
            Some((length, start)) => (length.parse().ok()?, start.parse().ok()?),
            None => (value.parse().ok()?, previous_end),
        };
        (length > 0).then_some((start, length))
    };
    for line in body.lines().map(str::trim) {
        if let Some(value) = line.strip_prefix("#EXT-X-MEDIA-SEQUENCE:") {
            sequence = value.trim().parse().unwrap_or(0);
        } else if let Some(value) = line.strip_prefix("#EXTINF:") {
            let seconds = value.split(',').next().and_then(|value| value.trim().parse().ok());
            length = seconds.filter(|value: &f64| value.is_finite()).unwrap_or(0.0);
            duration += length;
        } else if let Some(value) = line.strip_prefix("#EXT-X-KEY:") {
            let info = attributes(value);
            key = match attribute(&info, "METHOD") {
                None | Some("NONE") => None,
                Some("AES-128") => {
                    let link = attribute(&info, "URI").ok_or_else(|| anyhow!("clé absente"))?;
                    Some((
                        base.join(link)?.to_string(),
                        attribute(&info, "IV").and_then(parse_iv),
                    ))
                }
                Some(_) => bail!("cette vidéo est protégée : essaie un autre lecteur"),
            };
        } else if let Some(value) = line.strip_prefix("#EXT-X-MAP:") {
            let info = attributes(value);
            let link = attribute(&info, "URI").ok_or_else(|| anyhow!("en-tête vidéo absent"))?;
            mp4 = true;
            segments.push(Segment {
                url: base.join(link)?.to_string(),
                range: attribute(&info, "BYTERANGE").and_then(|value| parse_range(value, 0)),
                key: None,
                length: 0.0,
            });
        } else if let Some(value) = line.strip_prefix("#EXT-X-BYTERANGE:") {
            range = parse_range(value.trim(), range_end);
        } else if !line.is_empty() && !line.starts_with('#') {
            if let Some((start, length)) = range {
                range_end = start + length;
            }
            segments.push(Segment {
                url: base.join(line)?.to_string(),
                range: range.take(),
                key: key.clone().map(|(url, iv)| Key {
                    url,
                    iv: iv.unwrap_or_else(|| u128::from(sequence).to_be_bytes()),
                }),
                length: std::mem::take(&mut length),
            });
            sequence += 1;
        }
    }
    if segments.is_empty() {
        bail!("cette vidéo est vide");
    }
    if !body.contains("#EXT-X-ENDLIST")
        && !body.contains("PLAYLIST-TYPE:VOD")
        && duration < SURELY_WHOLE
    {
        bail!("ce flux est en direct : il ne peut pas être téléchargé");
    }
    Ok(Playlist { segments, mp4, duration })
}

pub(crate) fn decrypt(mut data: Vec<u8>, key: &[u8], iv: [u8; 16]) -> Result<Vec<u8>> {
    let cipher = aes::Aes128::new_from_slice(key).map_err(|_| anyhow!("clé vidéo invalide"))?;
    if data.is_empty() || data.len() % 16 != 0 {
        bail!("morceau chiffré incomplet");
    }
    let mut previous = iv;
    for block in data.chunks_exact_mut(16) {
        let encrypted: [u8; 16] = block.try_into().expect("blocks of 16 bytes");
        cipher.decrypt_block(aes::cipher::generic_array::GenericArray::from_mut_slice(block));
        for (byte, mask) in block.iter_mut().zip(previous) {
            *byte ^= mask;
        }
        previous = encrypted;
    }
    // PKCS#7; some servers do not pad, their data is then kept as it is.
    let padding = usize::from(data[data.len() - 1]);
    if (1..=16).contains(&padding) && data[data.len() - padding..].iter().all(|b| usize::from(*b) == padding) {
        data.truncate(data.len() - padding);
    }
    Ok(data)
}

fn undisguised(mut data: Vec<u8>) -> Result<Vec<u8>> {
    if disguise::is_disguised(&data) {
        // Asking again would not help: another player will.
        let start = disguise::video_start(&data).ok_or_else(|| anyhow!("{ONLY_PICTURES}"))?;
        data.drain(..start);
    }
    Ok(data)
}

const ONLY_PICTURES: &str = "ce lecteur envoie des images";
const ONLY_TEXT: &str = "ce lecteur envoie du texte à la place de la vidéo";

fn segment_path(directory: &Path, index: usize) -> PathBuf {
    directory.join(format!("segment-{index:06}"))
}

fn write_whole(path: &Path, data: &[u8]) -> io::Result<()> {
    let partial = path.with_extension("part");
    fs::write(&partial, data)?;
    fs::rename(partial, path)
}

async fn hls(
    http: &WreqHttpClient,
    request: &Request<'_>,
    mut body: String,
    progress: Progress<'_>,
) -> Result<()> {
    let mut playlist_url = request.url.to_string();
    body = disguise::with_signature(&playlist_url, body);
    let mut sound = None;
    let mut rows = 0;
    if body.contains("#EXT-X-STREAM-INF") {
        (playlist_url, sound, rows) = pick_variant(&playlist_url, &body, request.height)?;
        body = text(http, &playlist_url, request.headers).await?;
        body = disguise::with_signature(&playlist_url, body);
    }
    let mut playlist = parse_playlist(&playlist_url, &body)?;
    // The pieces of the sound follow those of the picture.
    let pictures = playlist.segments.len();
    if let Some(url) = &sound {
        let body = text(http, url, request.headers).await?;
        let body = disguise::with_signature(url, body);
        playlist.segments.extend(parse_playlist(url, &body)?.segments);
    }
    let playlist = playlist;
    let total = playlist.segments.len();

    // All the qualities of a film have as many pieces.
    let signature = format!("{total} {pictures} {rows} {:.0}", playlist.duration);
    // Started by an older version, which did not note as much.
    let older = format!("{total} {pictures} {}", request.height);
    let known = fs::read_to_string(request.temp_dir.join("segments")).unwrap_or_default();
    turn_to(request.temp_dir, request.player, &format!("hls {signature}"), known == older)?;
    // Everything had come, and the application was closed during the assembly.
    let joined = request.temp_dir.join("joined");
    if fs::read_to_string(&joined).is_ok_and(|known| known == signature)
        && request.temp_dir.join("video.part").is_file()
        && (sound.is_none() || request.temp_dir.join("sound.part").is_file())
    {
        return assemble(request, &playlist, sound.is_some());
    }
    let _ = fs::remove_file(&joined);

    let mut addresses: Vec<&str> =
        playlist.segments.iter().filter_map(|segment| Some(segment.key.as_ref()?.url.as_str())).collect();
    addresses.sort_unstable();
    addresses.dedup();
    let keys: Vec<(String, Vec<u8>)> = futures::stream::iter(addresses.into_iter().map(|url| async move {
        Ok::<_, anyhow::Error>((url.to_string(), insist(http, url, request.headers).await?))
    }))
    .buffer_unordered(4)
    .try_collect()
    .await?;

    let missing: Vec<usize> = (0..total)
        .filter(|index| !segment_path(request.temp_dir, *index).is_file())
        .collect();
    let done = AtomicUsize::new(total - missing.len());
    // Size of the complete pieces, then of everything that came this time.
    let kept = AtomicU64::new(
        (0..total)
            .filter_map(|index| fs::metadata(segment_path(request.temp_dir, index)).ok())
            .map(|data| data.len())
            .sum(),
    );
    let crew = Crew::new(CONCURRENT_SEGMENTS);
    let lost = AtomicUsize::new(0);
    let most_lost = (total / 100).clamp(1, 6);
    let started = Instant::now();
    let speed = std::sync::Mutex::new(Speed::default());
    let report = || {
        let done = done.load(Ordering::Relaxed);
        let received = crew.received.load(Ordering::Relaxed);
        let on_the_way = crew.on_the_way.load(Ordering::Relaxed);
        let active = (total - done).min(CONCURRENT_SEGMENTS);
        let mut report =
            pieces_report(done, total, kept.load(Ordering::Relaxed), on_the_way, active);
        if let Ok(mut speed) = speed.lock() {
            report.speed = speed.at(started.elapsed().as_secs_f64(), received);
        }
        progress(report);
        report
    };
    report();
    let mut space_checked = false;
    let mut work = futures::stream::iter(missing.into_iter().map(|index| {
        let segment = &playlist.segments[index];
        let (keys, crew, kept, lost) = (&keys, &crew, &kept, &lost);
        async move {
            let path = segment_path(request.temp_dir, index);
            let mut attempt = 1;
            let data = loop {
                let half = path.with_extension("half");
                let (url, range) = (&segment.url, segment.range);
                let answer = piece(http, url, request.headers, range, half, SEGMENT_ATTEMPTS, false, crew)
                    .await
                    .and_then(|data| match segment.key {
                        // Often a host that is too busy: it is asked again.
                        None if disguise::is_text(&data) => bail!("{ONLY_TEXT}"),
                        _ => Ok(data),
                    });
                match answer {
                    Ok(data) => {
                        kept.fetch_add(data.len() as u64, Ordering::Relaxed);
                        break data;
                    }
                    // Gone for good, for every player: a few seconds less are
                    // better than no episode at all.
                    Err(error)
                        if request.forgiving
                            && is_gone(&error)
                            && lost.fetch_add(1, Ordering::Relaxed) < most_lost =>
                    {
                        break Vec::new();
                    }
                    // It was already insisted upon; only a page is asked again.
                    Err(error)
                        if attempt >= SEGMENT_ATTEMPTS || !error.to_string().contains(ONLY_TEXT) =>
                    {
                        return Err(error)
                    }
                    Err(_) => tokio::time::sleep(Duration::from_secs(1 << attempt)).await,
                }
                attempt += 1;
            };
            if data.is_empty() && request.forgiving {
                return write_whole(&path, &data).map_err(Into::into);
            }
            let data = match &segment.key {
                Some(key) => {
                    let secret = keys.iter().find(|(url, _)| *url == key.url);
                    decrypt(data, secret.map_or(&[][..], |(_, data)| data), key.iv)?
                }
                None => data,
            };
            let data = undisguised(data)?;
            write_whole(&path, &data)?;
            Ok(())
        }
    }))
    .buffer_unordered(CONCURRENT_SEGMENTS);
    let mut tick = tokio::time::interval(REPORT_EVERY);
    loop {
        tokio::select! {
            result = work.next() => match result {
                Some(result) => {
                    result?;
                    done.fetch_add(1, Ordering::Relaxed);
                }
                None => break,
            },
            _ = tick.tick() => {
                let report = report();
                // The size is known once a few pieces are there.
                if !space_checked && done.load(Ordering::Relaxed) >= 4.min(total) {
                    space_checked = true;
                    check_space(request.temp_dir, report.received, report.total)?;
                }
            }
        }
    }
    drop(work);
    report();

    let video = request.temp_dir.join("video.part");
    join_pieces(request.temp_dir, &playlist.segments, 0..pictures, &video)?;
    if sound.is_some() {
        let path = request.temp_dir.join("sound.part");
        join_pieces(request.temp_dir, &playlist.segments, pictures..total, &path)?;
    }
    fs::write(&joined, &signature)?;
    assemble(request, &playlist, sound.is_some())
}

/// Make one file of the picture and of the sound.
fn assemble(request: &Request<'_>, playlist: &Playlist, apart: bool) -> Result<()> {
    let video = request.temp_dir.join("video.part");
    let sound = apart.then(|| request.temp_dir.join("sound.part"));
    let whole = request.temp_dir.join("whole.part");
    // Android reads the times of such a stream wrong (seen on Android 9: one
    // picture in ten goes back in time, and the video freezes). The stream
    // itself is right: keep it instead of making an MP4.
    if cfg!(target_os = "android") && clock::is_stream(&video) {
        match &sound {
            None => return finish(&video, request, "ts"),
            Some(sound) if clock::merge(&video, sound, &whole).is_ok() => {
                let _ = fs::remove_file(&video);
                let _ = fs::remove_file(sound);
                return finish(&whole, request, "ts");
            }
            Some(_) => {
                let _ = fs::remove_file(&whole);
            }
        }
    }
    match android::join(&video, sound.as_deref(), &whole) {
        // A file shorter than announced lost something on the way.
        Ok(written) if written.is_none_or(|time| time > playlist.duration * 0.97 - 5.0) => {
            let _ = fs::remove_file(&video);
            return finish(&whole, request, "mp4");
        }
        outcome => {
            if let Some(sound) = &sound {
                // No ffmpeg on this computer, or a phone that does not know
                // this kind of video: put both in one stream ourselves.
                let _ = fs::remove_file(&whole);
                if clock::merge(&video, sound, &whole).is_err() {
                    return match outcome {
                        Err(error) => Err(error),
                        _ => bail!("assemblage de la vidéo incomplet"),
                    };
                }
                let _ = fs::remove_file(&video);
                let _ = fs::remove_file(sound);
                return finish(&whole, request, "ts");
            }
        }
    }
    // The pieces put end to end already make a file that plays.
    let _ = fs::remove_file(&whole);
    finish(&video, request, if playlist.mp4 { "mp4" } else { "ts" })
}

const ASIDE: &str = "aside-";

/// The same in every version of the application, unlike that of the language.
fn mark(text: &str) -> u64 {
    text.bytes().fold(0xcbf2_9ce4_8422_2325, |mark, byte| {
        (mark ^ u64::from(byte)).wrapping_mul(0x0100_0000_01b3)
    })
}

fn owner(directory: &Path) -> String {
    fs::read_to_string(directory.join("owner")).unwrap_or_default()
}

/// Whether the pieces at hand are those of this player. Nobody noted it in
/// older versions: there was only one at a time.
pub(crate) fn belongs_to(directory: &Path, player: &str) -> bool {
    let owner = owner(directory);
    owner.is_empty() || owner.split_once('\n').is_some_and(|(known, _)| known == player)
}

/// Whether something of this player waits on the side.
pub(crate) fn has_aside(directory: &Path, player: &str) -> bool {
    let start = format!("{ASIDE}{:x}-", mark(player));
    asides(directory).iter().any(|path| {
        path.file_name().is_some_and(|name| name.to_string_lossy().starts_with(&start))
    })
}

fn asides(directory: &Path) -> Vec<PathBuf> {
    let entries = fs::read_dir(directory).into_iter().flatten().flatten();
    entries
        .filter(|entry| entry.file_name().to_string_lossy().starts_with(ASIDE))
        .map(|entry| entry.path())
        .collect()
}

/// Gives back the room taken by the pieces that wait. True when there were.
pub(crate) fn drop_asides(directory: &Path) -> bool {
    let all = asides(directory);
    all.iter().for_each(|path| drop(fs::remove_dir_all(path)));
    !all.is_empty()
}

/// From now on the pieces are those of this video. Those of another one, or of
/// another quality, are put on the side: on a bad connection a player often
/// comes back, and must find what it had already given.
///
/// `known`: what an older version left without a name is this video.
pub(crate) fn turn_to(directory: &Path, player: &str, video: &str, known: bool) -> Result<()> {
    let wanted = format!("{player}\n{video}");
    let before = owner(directory);
    if before == wanted {
        return Ok(());
    }
    let place = |owner: &str| {
        let (player, video) = owner.split_once('\n').unwrap_or((owner, ""));
        directory.join(format!("{ASIDE}{:x}-{:x}", mark(player), mark(video)))
    };
    if !before.is_empty() || !known {
        let aside = place(&before);
        let _ = fs::remove_dir_all(&aside);
        for entry in fs::read_dir(directory)?.flatten() {
            if entry.file_name().to_string_lossy().starts_with(ASIDE) {
                continue;
            }
            if before.is_empty() {
                // Nobody knows what it is.
                let _ = fs::remove_file(entry.path());
            } else {
                fs::create_dir_all(&aside)?;
                fs::rename(entry.path(), aside.join(entry.file_name()))?;
            }
        }
        let back = place(&wanted);
        for entry in fs::read_dir(&back).into_iter().flatten().flatten() {
            fs::rename(entry.path(), directory.join(entry.file_name()))?;
        }
        let _ = fs::remove_dir(&back);
        // One is enough: a film is large.
        let weight = |path: &PathBuf| -> u64 {
            let entries = fs::read_dir(path).into_iter().flatten().flatten();
            entries.filter_map(|entry| Some(entry.metadata().ok()?.len())).sum()
        };
        let mut all = asides(directory);
        all.sort_by_key(|path| std::cmp::Reverse(weight(path)));
        all.iter().skip(1).for_each(|path| drop(fs::remove_dir_all(path)));
    }
    fs::write(directory.join("owner"), wanted)?;
    Ok(())
}

fn join_pieces(
    directory: &Path,
    segments: &[Segment],
    pieces: std::ops::Range<usize>,
    target: &Path,
) -> Result<()> {
    let mut output = File::create(target)?;
    let mut clock = Clock::default();
    let mut due = 0.0;
    for index in pieces {
        let path = segment_path(directory, index);
        let mut data = fs::read(&path)?;
        if clock::is_packets(&data) {
            clock.set(&mut data, Some(due));
        }
        due += segments[index].length;
        output.write_all(&data)?;
        // Frees the space as we go: a phone rarely has room for two copies.
        fs::remove_file(&path)?;
    }
    output.flush()?;
    Ok(())
}

fn is_gone(error: &anyhow::Error) -> bool {
    let text = error.to_string();
    [ONLY_TEXT, "HTTP 404", "HTTP 410"].iter().any(|code| text.contains(code))
}

fn refused(error: &anyhow::Error) -> bool {
    let text = error.to_string();
    [ONLY_PICTURES, "HTTP 401", "HTTP 403", "HTTP 404", "HTTP 410"]
        .iter()
        .any(|code| text.contains(code))
}

fn finish(partial: &Path, request: &Request<'_>, extension: &str) -> Result<()> {
    let target = request.out_dir.join(format!("{}.{extension}", request.stem));
    fs::rename(partial, target)?;
    Ok(())
}

// --- Plain file --------------------------------------------------------------

async fn file(
    http: &WreqHttpClient,
    request: &Request<'_>,
    progress: Progress<'_>,
) -> Result<()> {
    let partial = request.temp_dir.join("file.part");
    let started_size = || fs::metadata(&partial).map(|data| data.len()).unwrap_or(0);
    // The size of the file that was started.
    let known: Option<u64> = owner(request.temp_dir)
        .split_once("\nfile ")
        .and_then(|(_, size)| size.parse().ok())
        .filter(|size| *size > 0);
    let unnamed = owner(request.temp_dir).is_empty();
    let mut offset =
        if belongs_to(request.temp_dir, request.player) { started_size() } else { 0 };
    let range = Some(format!("bytes={offset}-"));
    let mut response = match open(http, request.url, request.headers, range).await {
        Err(error) if offset > 0 && error.to_string().contains("HTTP 416") => {
            // Nothing left to send: the file was already complete.
            if known.is_none_or(|known| known == offset) {
                return finish(&partial, request, extension(request.url, ""));
            }
            offset = 0;
            open(http, request.url, request.headers, Some("bytes=0-".to_string())).await?
        }
        other => other?,
    };
    let size = |response: &StreamResponse, offset: u64| {
        response.length.map(|length| if response.status == 206 { length + offset } else { length })
    };
    if response.content_type.contains("mpegurl") {
        let body = text(http, request.url, request.headers).await?;
        return Box::pin(hls(http, request, body, progress)).await;
    }
    if response.content_type.contains("text/") || response.content_type.contains("json") {
        // Some hosts call their lists "master.txt".
        drop(response);
        let body = text(http, request.url, request.headers).await?;
        if body.contains("#EXTM3U") {
            return Box::pin(hls(http, request, body, progress)).await;
        }
        bail!("le lien ne mène pas à une vidéo");
    }
    let total = size(&response, offset);
    // Another file took its place: never the end of one after the other.
    let video = format!("file {}", total.unwrap_or(0));
    turn_to(request.temp_dir, request.player, &video, unnamed)?;
    if started_size() != offset {
        offset = started_size();
        let range = Some(format!("bytes={offset}-"));
        response = match open(http, request.url, request.headers, range).await {
            Err(error) if Some(offset) == total && error.to_string().contains("HTTP 416") => {
                return finish(&partial, request, extension(request.url, ""));
            }
            other => other?,
        };
    }
    // One copy only: the file grows in place.
    check_space(request.temp_dir, total.unwrap_or(0), total.unwrap_or(0).saturating_sub(offset))?;
    if let Some(total) = total.filter(|total| response.status == 206 && total - offset > 3 * BLOCK) {
        let content_type = response.content_type.clone();
        if in_blocks(http, request, response, offset..total, &partial, progress).await? {
            return finish(&partial, request, extension(request.url, &content_type));
        }
        // This host does not like it: the rest comes in one go.
        offset = fs::metadata(&partial)?.len();
        response = open(http, request.url, request.headers, Some(format!("bytes={offset}-"))).await?;
    }
    // A host that always starts from the beginning: what is already there only
    // passes by.
    let mut known = 0;
    if response.status != 206 {
        if total.is_some() {
            known = offset;
        } else {
            offset = 0;
        }
    }
    let mut output = OpenOptions::new()
        .create(true)
        .append(offset > 0)
        .write(true)
        .truncate(offset == 0)
        .open(&partial)?;
    let started = Instant::now();
    let mut reported = Instant::now();
    let mut speed = Speed::default();
    let mut size = offset;
    let mut received = 0;
    while let Some(mut chunk) = next_chunk(&mut response).await? {
        received += chunk.len() as u64;
        let passed = known.min(chunk.len() as u64);
        known -= passed;
        chunk.drain(..passed as usize);
        output.write_all(&chunk)?;
        size += chunk.len() as u64;
        if reported.elapsed() > REPORT_EVERY {
            reported = Instant::now();
            progress(Report {
                percent: total.map_or(0.0, |total| size as f64 / total.max(1) as f64 * 100.0),
                received: size,
                total: total.unwrap_or(0),
                speed: speed.at(started.elapsed().as_secs_f64(), received),
            });
        }
    }
    output.flush()?;
    if size == 0 || total.is_some_and(|total| size < total) {
        bail!("la connexion s'est arrêtée avant la fin");
    }
    finish(&partial, request, extension(request.url, &response.content_type))
}

fn half_of(directory: &Path, start: u64) -> PathBuf {
    directory.join(format!("file.{start}.half"))
}

/// Fetch the rest of a file with several connections. It is written in order:
/// the file always holds its beginning without a hole, so a pause or a lost
/// connection resumes as usual. Returns false when a part cannot be had.
async fn in_blocks(
    http: &WreqHttpClient,
    request: &Request<'_>,
    first: StreamResponse,
    range: std::ops::Range<u64>,
    partial: &Path,
    progress: Progress<'_>,
) -> Result<bool> {
    let (offset, total) = (range.start, range.end);
    let mut output = OpenOptions::new()
        .create(true)
        .append(offset > 0)
        .write(true)
        .truncate(offset == 0)
        .open(partial)?;
    let crew = Crew::new(FILE_CONNECTIONS);
    let started = Instant::now();
    let mut speed = Speed::default();
    let mut first = Some(first);
    let starts = (offset..total).step_by(BLOCK as usize);
    let mut work = futures::stream::iter(starts.map(|start| {
        let length = BLOCK.min(total - start);
        let (first, crew) = (first.take(), &crew);
        async move {
            let path = half_of(request.temp_dir, start);
            // The answer already open gives the first part, unless a piece of
            // it is there.
            if let Some(mut answer) = first.filter(|_| !path.is_file()) {
                let _place = crew.places.acquire().await.expect("never closed");
                let mut half = Half::open(path.clone());
                while (half.data.len() as u64) < length {
                    let Ok(Some(mut chunk)) = next_chunk(&mut answer).await else { break };
                    chunk.truncate(length as usize - half.data.len());
                    crew.received.fetch_add(chunk.len() as u64, Ordering::Relaxed);
                    crew.on_the_way.fetch_add(chunk.len() as u64, Ordering::Relaxed);
                    half.add(&chunk);
                }
                crew.on_the_way.fetch_sub(half.data.len() as u64, Ordering::Relaxed);
                if half.data.len() as u64 == length {
                    crew.served.store(true, Ordering::Relaxed);
                    crew.on_the_way.fetch_add(length, Ordering::Relaxed);
                    return Ok::<_, anyhow::Error>(half.keep());
                }
            }
            let part = Some((start, length));
            let data =
                piece(http, request.url, request.headers, part, path, BLOCK_ATTEMPTS, true, crew).await?;
            // Until those before it are written.
            crew.on_the_way.fetch_add(length, Ordering::Relaxed);
            Ok(data)
        }
    }))
    .buffered(FILE_CONNECTIONS);
    let mut size = offset;
    let mut tick = tokio::time::interval(REPORT_EVERY);
    loop {
        tokio::select! {
            part = work.next() => match part {
                Some(Ok(data)) => {
                    output.write_all(&data)?;
                    let _ = fs::remove_file(half_of(request.temp_dir, size));
                    size += data.len() as u64;
                    crew.on_the_way.fetch_sub(data.len() as u64, Ordering::Relaxed);
                }
                Some(Err(error)) => {
                    eprintln!("[downloads] in parts: {error}");
                    output.flush()?;
                    let text = error.to_string();
                    if text.contains("HTTP ") || text.contains("par morceaux") {
                        return Ok(false);
                    }
                    // Nobody answers: it goes on in parts once it is back.
                    return Err(error);
                }
                None => break,
            },
            _ = tick.tick() => {
                let received = crew.received.load(Ordering::Relaxed);
                let most = (size + BLOCK * FILE_CONNECTIONS as u64).min(total);
                let known = (size + crew.on_the_way.load(Ordering::Relaxed)).clamp(size, most);
                progress(Report {
                    percent: known as f64 / total as f64 * 100.0,
                    received: known,
                    total,
                    speed: speed.at(started.elapsed().as_secs_f64(), received),
                });
            }
        }
    }
    output.flush()?;
    if size < total {
        bail!("la connexion s'est arrêtée avant la fin");
    }
    Ok(true)
}

fn extension(url: &str, content_type: &str) -> &'static str {
    let path = url.split(['?', '#']).next().unwrap_or("").to_ascii_lowercase();
    for known in ["mkv", "webm", "mov", "m4v", "avi", "ts"] {
        if path.ends_with(&format!(".{known}")) {
            return known;
        }
    }
    match content_type {
        value if value.contains("matroska") => "mkv",
        value if value.contains("webm") => "webm",
        value if value.contains("mp2t") => "ts",
        _ => "mp4",
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    /// FREEFLIX_GIVEN="address folder yes|no": the last says to forgive.
    #[test]
    #[ignore = "needs a server"]
    fn download_a_given_address() {
        let given = std::env::var("FREEFLIX_GIVEN").unwrap();
        let given: Vec<&str> = given.split(' ').collect();
        let folder = Path::new(given[1]);
        fs::create_dir_all(folder.join("t")).unwrap();
        let request = Request {
            player: "one",
            forgiving: given[2] == "yes",
            url: given[0],
            headers: &[],
            height: 360,
            temp_dir: &folder.join("t"),
            out_dir: folder,
            stem: "film",
        };
        let started = Instant::now();
        let result = download(&request, &|| true, &|_| {});
        println!("GIVEN {result:?} in {:.1?}", started.elapsed());
    }

    /// A plain file, from a host that accepts several connections, refuses
    /// them, or cuts them; and one that was already started.
    #[test]
    fn a_file_in_parts_is_the_same_file() {
        use std::io::{BufRead, BufReader};
        let film: Vec<u8> = (0..BLOCK * 9 + 777).map(|at| (at / 7 % 251) as u8).collect();
        for (case, already) in [("open", 0), ("open", 100_000), ("shy", 0), ("cut", 5)] {
            let server = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
            let url = format!("http://{}/film.mp4", server.local_addr().unwrap());
            let whole = film.clone();
            let most = std::sync::Arc::new(AtomicUsize::new(0));
            let seen = most.clone();
            std::thread::spawn(move || {
                let now = std::sync::Arc::new(AtomicUsize::new(0));
                for (turn, mut stream) in server.incoming().flatten().enumerate() {
                    let (film, now, seen) = (whole.clone(), now.clone(), seen.clone());
                    std::thread::spawn(move || {
                        let lines = BufReader::new(stream.try_clone().unwrap()).lines();
                        let mut range = String::new();
                        for line in lines.map_while(Result::ok).take_while(|line| !line.is_empty()) {
                            if let Some(asked) = line.to_lowercase().strip_prefix("range: bytes=") {
                                range = asked.to_string();
                            }
                        }
                        let (start, end) = range.split_once('-').unwrap();
                        let start: usize = start.parse().unwrap();
                        let end = end.parse().map_or(film.len(), |end: usize| end + 1);
                        let together = now.fetch_add(1, Ordering::SeqCst) + 1;
                        seen.fetch_max(together, Ordering::SeqCst);
                        let part = &film[start..end];
                        if case == "shy" && end != film.len() {
                            let _ = stream.write_all(b"HTTP/1.1 403 X\r\nContent-Length: 0\r\nConnection: close\r\n\r\n");
                        } else {
                            let head = format!("HTTP/1.1 206 X\r\nContent-Type: video/mp4\r\nContent-Length: {}\r\nConnection: close\r\n\r\n", part.len());
                            let _ = stream.write_all(head.as_bytes());
                            std::thread::sleep(Duration::from_millis(40));
                            let share = if case == "cut" && turn == 2 { part.len() / 2 } else { part.len() };
                            let _ = stream.write_all(&part[..share]);
                        }
                        now.fetch_sub(1, Ordering::SeqCst);
                    });
                }
            });
            let folder = std::env::temp_dir()
                .join(format!("freeflix-parts-{}-{case}-{already}", std::process::id()));
            let temp = folder.join("t");
            fs::create_dir_all(&temp).unwrap();
            if already > 0 {
                fs::write(temp.join("file.part"), &film[..already]).unwrap();
            }
            let request = Request {
                player: "one",
                forgiving: false,
                url: &url,
                headers: &[],
                height: 0,
                temp_dir: &temp,
                out_dir: &folder,
                stem: "film",
            };
            let result = download(&request, &|| true, &|report| assert!(report.percent <= 100.0));
            let written = fs::read(folder.join("film.mp4"));
            fs::remove_dir_all(&folder).unwrap();
            assert!(result.is_ok(), "{case} {result:?}");
            assert!(written.unwrap() == film, "{case} {already}: not the same file");
            if case == "open" {
                assert!((2..=5).contains(&most.load(Ordering::SeqCst)), "{case} {most:?}");
            }
        }
    }

    /// A host that sends a web page in place of the second piece: twice, then
    /// always. No file may contain it.
    #[test]
    fn a_page_never_ends_up_in_the_video() {
        use std::io::{Read, Write};
        for (wrong, saved) in [(2, true), (99, false)] {
            let server = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
            let url = format!("http://{}/list.m3u8", server.local_addr().unwrap());
            std::thread::spawn(move || {
                let mut asked = 0;
                for mut stream in server.incoming().flatten() {
                    let mut request = [0u8; 4096];
                    let read = stream.read(&mut request).unwrap_or(0);
                    let request = String::from_utf8_lossy(&request[..read]).to_string();
                    let mut body = vec![0u8; 188 * 40];
                    body.iter_mut().step_by(188).for_each(|byte| *byte = 0x47);
                    if request.contains("/list.m3u8") {
                        body = b"#EXTM3U\n#EXTINF:4,\na.ts\n#EXTINF:4,\nb.ts\n#EXT-X-ENDLIST\n".to_vec();
                    } else if request.contains("/b.ts") {
                        asked += 1;
                        if asked <= wrong {
                            body = b"<!DOCTYPE html><html><script>var a = 1;</script></html>".repeat(20);
                        }
                    }
                    let head = format!(
                        "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                        body.len()
                    );
                    let _ = stream.write_all(head.as_bytes());
                    let _ = stream.write_all(&body);
                }
            });
            let folder = std::env::temp_dir()
                .join(format!("freeflix-page-{}-{wrong}", std::process::id()));
            fs::create_dir_all(folder.join("t")).unwrap();
            let request = Request {
                player: "one",
                forgiving: false,
                url: &url,
                headers: &[],
                height: 360,
                temp_dir: &folder.join("t"),
                out_dir: &folder,
                stem: "film",
            };
            let result = download(&request, &|| true, &|_| {});
            let files: Vec<_> = fs::read_dir(&folder)
                .unwrap()
                .flatten()
                .filter(|entry| entry.path().is_file())
                .map(|entry| fs::read(entry.path()).unwrap())
                .collect();
            fs::remove_dir_all(&folder).unwrap();
            assert_eq!((result.is_ok(), files.len()), (saved, usize::from(saved)), "{result:?}");
            assert!(files.iter().all(|file| !file.windows(5).any(|part| part == b"<html")));
        }
    }

    /// What a fake host answers: a status, the whole thing, and how much of it
    /// one connection gives before it is cut.
    pub(crate) type Reply = (u16, Vec<u8>, usize);

    pub(crate) struct Host {
        pub(crate) address: String,
        /// Bytes of video that left.
        pub(crate) sent: std::sync::Arc<AtomicU64>,
    }

    /// `rule`: for a path and the number of connections open at once.
    pub(crate) fn host(rule: impl Fn(&str, usize) -> Reply + Send + Sync + 'static) -> Host {
        slow_host(2, rule)
    }

    /// `rest`: milliseconds between two parts of 8 KB.
    pub(crate) fn slow_host(rest: u64, rule: impl Fn(&str, usize) -> Reply + Send + Sync + 'static) -> Host {
        use std::io::{BufRead, BufReader};
        let server = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let address = format!("http://{}", server.local_addr().unwrap());
        let sent = std::sync::Arc::new(AtomicU64::new(0));
        let (count, rule) = (sent.clone(), std::sync::Arc::new(rule));
        let now = std::sync::Arc::new(AtomicUsize::new(0));
        std::thread::spawn(move || {
            for mut stream in server.incoming().flatten() {
                let (count, rule, now) = (count.clone(), rule.clone(), now.clone());
                std::thread::spawn(move || {
                    let (mut path, mut range) = (String::new(), None);
                    for line in BufReader::new(stream.try_clone().unwrap()).lines().map_while(Result::ok) {
                        if line.is_empty() {
                            break;
                        }
                        if let Some(rest) = line.strip_prefix("GET ") {
                            path = rest.split(' ').next().unwrap().to_string();
                        } else if let Some(asked) = line.to_lowercase().strip_prefix("range: bytes=") {
                            let (start, end) = asked.split_once('-').unwrap();
                            range = Some((start.parse::<usize>().unwrap(), end.parse::<usize>().ok()));
                        }
                    }
                    let together = now.fetch_add(1, Ordering::SeqCst) + 1;
                    let (status, body, most) = rule(&path, together);
                    let (start, end) = range.map_or((0, body.len()), |(start, end)| {
                        (start, end.map_or(body.len(), |end| (end + 1).min(body.len())))
                    });
                    let (status, part) = match status {
                        200 if start >= body.len() && range.is_some() => (416, &[][..]),
                        200 if range.is_some() => (206, &body[start..end]),
                        200 => (200, &body[..]),
                        other => (other, &[][..]),
                    };
                    let place = if status == 206 {
                        format!("Content-Range: bytes {start}-{}/{}\r\n", end - 1, body.len())
                    } else {
                        String::new()
                    };
                    let _ = write!(
                        stream,
                        "HTTP/1.1 {status} X\r\n{place}Content-Length: {}\r\nConnection: close\r\n\r\n",
                        part.len()
                    );
                    for chunk in part[..part.len().min(most)].chunks(8 << 10) {
                        if stream.write_all(chunk).is_err() {
                            break;
                        }
                        if !path.ends_with("m3u8") {
                            count.fetch_add(chunk.len() as u64, Ordering::SeqCst);
                        }
                        std::thread::sleep(Duration::from_millis(rest));
                    }
                    now.fetch_sub(1, Ordering::SeqCst);
                });
            }
        });
        Host { address, sent }
    }

    pub(crate) const ALL: usize = usize::MAX;
    pub(crate) const PIECE: usize = 188 * 1600;

    /// A piece like no other.
    pub(crate) fn packets(quality: usize, index: usize) -> Vec<u8> {
        let mut data: Vec<u8> =
            (0..PIECE).map(|at| ((at / 188 * 3 + index * 17 + quality * 91) % 250) as u8).collect();
        data.chunks_exact_mut(188).for_each(|packet| {
            // Null packets: nobody changes their clock.
            packet[..4].copy_from_slice(&[0x47, 0x1F, 0xFF, 0x10]);
        });
        data
    }

    pub(crate) fn list(count: usize) -> Vec<u8> {
        let pieces: String = (0..count).map(|index| format!("#EXTINF:4,\n{index}.ts\n")).collect();
        format!("#EXTM3U\n{pieces}#EXT-X-ENDLIST\n").into_bytes()
    }

    pub(crate) fn number(path: &str) -> usize {
        path.rsplit('/').next().unwrap().trim_end_matches(".ts").parse().unwrap()
    }

    struct Place(PathBuf);

    impl Place {
        fn new(name: &str) -> Self {
            let folder = std::env::temp_dir().join(format!("freeflix-nd-{}-{name}", std::process::id()));
            let _ = fs::remove_dir_all(&folder);
            fs::create_dir_all(folder.join("t")).unwrap();
            Self(folder)
        }

        fn get(&self, url: &str, running: Running<'_>) -> Result<bool> {
            let request = Request {
                player: "one",
                forgiving: false,
                url,
                headers: &[],
                height: 0,
                temp_dir: &self.0.join("t"),
                out_dir: &self.0,
                stem: "film",
            };
            let last = std::sync::Mutex::new(0.0);
            download(&request, running, &|report| {
                assert!(report.percent <= 100.0);
                let mut last = last.lock().unwrap();
                assert!(report.percent >= *last - 1.0, "back from {last} to {}", report.percent);
                *last = report.percent;
            })
        }

        fn film(&self) -> Vec<u8> {
            let found: Vec<_> = fs::read_dir(&self.0).unwrap().flatten().filter(|one| one.path().is_file()).collect();
            assert_eq!(found.len(), 1);
            fs::read(found[0].path()).unwrap()
        }
    }

    impl Drop for Place {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    pub(crate) fn film(quality: usize, count: usize) -> Vec<u8> {
        (0..count).flat_map(|index| packets(quality, index)).collect()
    }

    /// Every connection is cut before the end of its piece: the film arrives
    /// whole all the same, and nothing of it comes twice.
    #[test]
    fn a_line_cut_all_the_time_loses_nothing() {
        let host = host(|path, _| {
            if path.ends_with("m3u8") { (200, list(10), ALL) } else { (200, packets(0, number(path)), 110 << 10) }
        });
        let place = Place::new("cut");
        assert!(place.get(&format!("{}/p.m3u8", host.address), &|| true).unwrap());
        assert!(place.film() == film(0, 10));
        let sent = host.sent.load(Ordering::SeqCst);
        assert!(sent < (PIECE * 10 * 11 / 10) as u64, "{sent} for {}", PIECE * 10);
    }

    #[test]
    fn a_file_cut_all_the_time_loses_nothing() {
        let whole: Vec<u8> = (0..BLOCK * 9 + 777).map(|at| (at / 7 % 251) as u8).collect();
        let (size, copy) = (whole.len(), whole.clone());
        let host = host(move |_, _| (200, copy.clone(), 40 << 10));
        let place = Place::new("cut-file");
        assert!(place.get(&format!("{}/film.mp4", host.address), &|| true).unwrap());
        assert!(place.film() == whole);
        let sent = host.sent.load(Ordering::SeqCst) as usize;
        // The first answer was for the whole file: a part of it was on its way.
        assert!(sent < size * 13 / 10, "{sent} for {size}");
    }

    /// A host that serves two connections at a time, and refuses the others.
    #[test]
    fn a_shy_host_is_asked_gently() {
        for refusal in [429, 503, 403] {
            let host = host(move |path, together| match path {
                path if path.ends_with("m3u8") => (200, list(14), ALL),
                _ if together > 2 => (refusal, Vec::new(), 0),
                path => (200, packets(0, number(path)), ALL),
            });
            let place = Place::new(&format!("shy-{refusal}"));
            let result = place.get(&format!("{}/p.m3u8", host.address), &|| true);
            assert!(result.is_ok(), "{refusal}: {result:?}");
            assert!(place.film() == film(0, 14), "{refusal}");
        }
    }

    /// Paused in the middle of several pieces, then resumed.
    #[test]
    fn a_pause_costs_nothing() {
        let whole: Vec<u8> = (0..BLOCK * 20).map(|at| (at / 7 % 251) as u8).collect();
        let copy = whole.clone();
        let host = slow_host(20, move |path, _| match path {
            path if path.ends_with("m3u8") => (200, list(10), ALL),
            path if path.ends_with("mp4") => (200, copy.clone(), ALL),
            path => (200, packets(0, number(path)), ALL),
        });
        for (name, size) in [("p.m3u8", PIECE * 10), ("film.mp4", whole.len())] {
            let place = Place::new(&format!("pause-{name}"));
            let url = format!("{}/{name}", host.address);
            let start = host.sent.load(Ordering::SeqCst);
            for part in [3, 2] {
                let until = start + (size / part) as u64;
                let stopped = place.get(&url, &|| host.sent.load(Ordering::SeqCst) < until).unwrap();
                assert!(!stopped, "{name}");
            }
            assert!(place.get(&url, &|| true).unwrap());
            assert!(place.film() == if name == "film.mp4" { whole.clone() } else { film(0, 10) }, "{name}");
            let sent = (host.sent.load(Ordering::SeqCst) - start) as usize;
            assert!(sent < size * 5 / 4, "{name}: {sent} for {size}");
        }
    }

    /// The link is renewed, and gives another quality, as long and with as many
    /// pieces; or another file. The two are never mixed.
    #[test]
    fn two_videos_are_never_mixed() {
        let second = std::sync::Arc::new(AtomicBool::new(false));
        let changed = second.clone();
        let file = |quality: usize| -> Vec<u8> {
            (0..BLOCK as usize * 12 + quality * 1000).map(|at| ((at / 7 + quality * 50) % 251) as u8).collect()
        };
        let host = slow_host(20, move |path, _| {
            let quality = usize::from(changed.load(Ordering::SeqCst));
            match path {
                "/master.m3u8" => {
                    let rows = [720, 480][quality];
                    let list = format!("#EXTM3U\n#EXT-X-STREAM-INF:BANDWIDTH=1,RESOLUTION={}x{rows}\nq{quality}/p.m3u8\n", rows * 16 / 9);
                    (200, list.into_bytes(), ALL)
                }
                path if path.ends_with("m3u8") => (200, list(8), ALL),
                path if path.ends_with("mp4") => (200, file(quality), ALL),
                path => (200, packets(usize::from(path.starts_with("/q1")), number(path)), ALL),
            }
        });
        for name in ["master.m3u8", "film.mp4"] {
            second.store(false, Ordering::SeqCst);
            let place = Place::new(&format!("mix-{name}"));
            let url = format!("{}/{name}", host.address);
            let until = host.sent.load(Ordering::SeqCst) + 500_000;
            assert!(!place.get(&url, &|| host.sent.load(Ordering::SeqCst) < until).unwrap());
            second.store(true, Ordering::SeqCst);
            assert!(place.get(&url, &|| true).unwrap());
            assert!(place.film() == if name == "film.mp4" { file(1) } else { film(1, 8) }, "{name}");
        }
    }

    /// The application was closed while the film was put together.
    #[test]
    fn what_came_whole_is_not_asked_again() {
        let host = host(|path, _| if path.ends_with("m3u8") { (200, list(3), ALL) } else { (500, Vec::new(), 0) });
        let place = Place::new("joined");
        let temp = place.0.join("t");
        fs::write(temp.join("owner"), "one\nhls 3 3 0 12").unwrap();
        fs::write(temp.join("joined"), "3 3 0 12").unwrap();
        fs::write(temp.join("video.part"), film(0, 3)).unwrap();
        assert!(place.get(&format!("{}/p.m3u8", host.address), &|| true).unwrap());
        assert!(place.film() == film(0, 3));
    }

    const MASTER: &str = "#EXTM3U\n\
        #EXT-X-MEDIA:TYPE=AUDIO,GROUP-ID=\"a\",NAME=\"fr\",URI=\"audio.m3u8\"\n\
        #EXT-X-STREAM-INF:BANDWIDTH=9000,RESOLUTION=3840x2160,AUDIO=\"a\"\nuhd.m3u8\n\
        #EXT-X-STREAM-INF:BANDWIDTH=5000,RESOLUTION=1920x1080,CODECS=\"avc1,mp4a\"\nhd.m3u8\n\
        #EXT-X-STREAM-INF:BANDWIDTH=2000,RESOLUTION=1280x720\nsd.m3u8\n";

    #[test]
    fn the_closest_quality_keeps_its_kind() {
        let pick = |heights: &[u32], wanted| closest_height(heights, wanted).unwrap();
        assert_eq!(pick(&[1080, 720, 360], 720), 720);
        assert_eq!(pick(&[1080, 480, 360], 720), 1080);
        assert_eq!(pick(&[1080, 720, 240], 480), 240);
        assert_eq!(pick(&[1080, 720], 360), 720);
        assert_eq!(pick(&[1080, 720], 2160), 1080);
        assert_eq!(pick(&[0], 720), 0);
    }

    #[test]
    fn the_bar_moves_between_two_pieces() {
        let percent = |done, kept, way| pieces_report(done, 100, kept, way, 8).percent;
        // Nothing complete yet, and it already moves.
        assert!(percent(0, 0, 750_000) > 0.4);
        // 10 pieces of 1 MB, then half of two others.
        assert_eq!(percent(10, 10_000_000, 1_000_000), 11.0);
        // Pieces larger than expected never count as complete.
        assert!(percent(10, 10_000_000, 90_000_000) < 18.0);
        let report = pieces_report(10, 100, 10_000_000, 0, 8);
        assert_eq!((report.received, report.total), (10_000_000, 100_000_000));
        let report = Report { speed: 9_000_000.0, ..report };
        assert_eq!(report.seconds_left(), Some(10.0));

        let mut speed = Speed::default();
        for second in 0..20 {
            speed.at(second as f64, second * 1000);
        }
        // The line drops: the speed follows within seconds.
        assert!(speed.at(20.0, 19_000) > 700.0);
        for second in 21..30 {
            speed.at(second as f64, 19_000);
        }
        assert_eq!(speed.at(30.0, 19_000), 0.0);
    }

    #[test]
    fn variant_keeps_the_sound_and_the_wanted_height() {
        let pick = |height| pick_variant("https://h/v/master.m3u8", MASTER, height).unwrap();
        let link = |name: &str| format!("https://h/v/{name}.m3u8");
        assert_eq!(pick(0), (link("uhd"), Some(link("audio")), 2160));
        assert_eq!(pick(1080), (link("hd"), None, 1080));
        assert_eq!(pick(720), (link("sd"), None, 720));
        assert_eq!(pick(480), (link("sd"), None, 720));
        assert!(pick_variant("https://h/v/master.m3u8", "#EXTM3U", 0).is_err());
    }

    #[test]
    fn playlist_reads_keys_ranges_and_header() {
        let body = "#EXTM3U\n#EXT-X-MEDIA-SEQUENCE:7\n#EXT-X-MAP:URI=\"init.mp4\"\n\
            #EXT-X-KEY:METHOD=AES-128,URI=\"k.bin\"\n#EXTINF:4,\na.m4s\n\
            #EXT-X-KEY:METHOD=NONE\n#EXT-X-BYTERANGE:100@50\nb.m4s\n#EXT-X-BYTERANGE:10\nb.m4s\n#EXT-X-ENDLIST";
        let playlist = parse_playlist("https://h/v/p.m3u8", body).unwrap();
        assert!(playlist.mp4);
        assert_eq!(playlist.segments.len(), 4);
        let key = playlist.segments[1].key.clone().unwrap();
        assert_eq!(key.url, "https://h/v/k.bin");
        assert_eq!(key.iv[15], 7);
        assert_eq!(playlist.segments[2].range, Some((50, 100)));
        assert_eq!(playlist.segments[3].range, Some((150, 10)));
        assert!(playlist.segments[3].key.is_none());
        assert!(parse_playlist("https://h/p.m3u8", "#EXTM3U\na.ts").is_err());
    }

    #[test]
    fn segments_are_decrypted() {
        // openssl enc -aes-128-cbc -K 000102…0f -iv 0…01 <<< "bonjour freeflix, bon film"
        use aes::cipher::BlockEncrypt;
        let key: Vec<u8> = (0..16).collect();
        let iv = 1u128.to_be_bytes();
        let clear = b"bonjour freeflix, bon film".to_vec();
        let mut data = clear.clone();
        let padding = 16 - data.len() % 16;
        data.extend(std::iter::repeat_n(padding as u8, padding));
        let cipher = aes::Aes128::new_from_slice(&key).unwrap();
        let mut previous = iv;
        for block in data.chunks_exact_mut(16) {
            for (byte, mask) in block.iter_mut().zip(previous) {
                *byte ^= mask;
            }
            cipher.encrypt_block(aes::cipher::generic_array::GenericArray::from_mut_slice(block));
            previous = (&*block).try_into().unwrap();
        }
        assert_eq!(decrypt(data, &key, iv).unwrap(), clear);
        assert!(decrypt(vec![0; 15], &key, iv).is_err());
    }
}
