//! Downloader built into the app, for systems without yt-dlp (Android).
//!
//! HLS segments are fetched separately and kept until the end, so a pause, a
//! lost connection or a renewed link never costs what is already on disk.
//! Plain files are resumed with a range request.

use std::fs::{self, File, OpenOptions};
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use std::time::{Duration, Instant};

use aes::cipher::{BlockDecrypt, KeyInit};
use anyhow::{anyhow, bail, Result};
use futures::StreamExt;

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
/// A live stream only lists its last minutes: longer than this is a film whose
/// host forgot to write the end.
const SURELY_WHOLE: f64 = 600.0;
const STALL_TIMEOUT: Duration = Duration::from_secs(30);

pub(crate) struct Request<'a> {
    /// Every player was tried: accept the pieces that nobody has any more.
    pub forgiving: bool,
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
fn attributes(line: &str) -> Vec<(String, String)> {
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

fn attribute<'a>(attributes: &'a [(String, String)], key: &str) -> Option<&'a str> {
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
/// apart. A variant that holds both is preferred at the same height.
fn pick_variant(master_url: &str, body: &str, height: u32) -> Result<(String, Option<String>)> {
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
        .map(|(_, _, _, link, sound)| (link.clone(), sound.clone()))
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

fn parse_iv(value: &str) -> Option<[u8; 16]> {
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
    if body.contains("#EXT-X-STREAM-INF") {
        (playlist_url, sound) = pick_variant(&playlist_url, &body, request.height)?;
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

    // Segments of another file must never be mixed with this one.
    let marker = request.temp_dir.join("segments");
    let signature = format!("{total} {pictures} {}", request.height);
    if fs::read_to_string(&marker).ok().as_deref() != Some(signature.as_str()) {
        for index in 0.. {
            if fs::remove_file(segment_path(request.temp_dir, index)).is_err() && index >= total {
                break;
            }
        }
        fs::write(&marker, &signature)?;
    }

    let mut keys: Vec<(String, Vec<u8>)> = Vec::new();
    for key in playlist.segments.iter().filter_map(|segment| segment.key.as_ref()) {
        if !keys.iter().any(|(url, _)| *url == key.url) {
            let data = insist(http, &key.url, request.headers).await?;
            keys.push((key.url.clone(), data));
        }
    }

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
    let received = AtomicU64::new(0);
    let finished = AtomicU64::new(0);
    let lost = AtomicUsize::new(0);
    let most_lost = (total / 100).clamp(1, 6);
    let started = Instant::now();
    let speed = std::sync::Mutex::new(Speed::default());
    let report = || {
        let done = done.load(Ordering::Relaxed);
        let received = received.load(Ordering::Relaxed);
        let on_the_way = received.saturating_sub(finished.load(Ordering::Relaxed));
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
        let (keys, received, kept, finished, lost) =
            (&keys, &received, &kept, &finished, &lost);
        async move {
            let mut attempt = 1;
            let data = loop {
                let answer = bytes(http, &segment.url, request.headers, segment.range, received)
                    .await
                    .and_then(|data| match segment.key {
                        // Often a host that is too busy: it is asked again.
                        None if disguise::is_text(&data) => bail!("{ONLY_TEXT}"),
                        _ => Ok(data),
                    });
                match answer {
                    Ok(data) => {
                        finished.fetch_add(data.len() as u64, Ordering::Relaxed);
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
                    // A refused link stays refused: let the caller renew it.
                    Err(error) if attempt >= SEGMENT_ATTEMPTS || refused(&error) => {
                        return Err(error)
                    }
                    Err(_) => tokio::time::sleep(Duration::from_secs(1 << attempt)).await,
                }
                attempt += 1;
            };
            if data.is_empty() && request.forgiving {
                return write_whole(&segment_path(request.temp_dir, index), &data)
                    .map_err(Into::into);
            }
            let data = match &segment.key {
                Some(key) => {
                    let secret = keys.iter().find(|(url, _)| *url == key.url);
                    decrypt(data, secret.map_or(&[][..], |(_, data)| data), key.iv)?
                }
                None => data,
            };
            let data = undisguised(data)?;
            write_whole(&segment_path(request.temp_dir, index), &data)?;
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
    let sound = if sound.is_some() {
        let path = request.temp_dir.join("sound.part");
        join_pieces(request.temp_dir, &playlist.segments, pictures..total, &path)?;
        Some(path)
    } else {
        None
    };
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
    let mut offset = fs::metadata(&partial).map(|data| data.len()).unwrap_or(0);
    let range = Some(format!("bytes={offset}-"));
    let mut response = match open(http, request.url, request.headers, range).await {
        // Nothing left to send: the file was already complete.
        Err(error) if offset > 0 && error.to_string().contains("HTTP 416") => {
            return finish(&partial, request, extension(request.url, ""));
        }
        other => other?,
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
    if response.status != 206 {
        offset = 0;
    }
    let total = response.length.map(|length| length + offset);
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
        if response.status != 206 {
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
    while let Some(chunk) = next_chunk(&mut response).await? {
        output.write_all(&chunk)?;
        size += chunk.len() as u64;
        if reported.elapsed() > REPORT_EVERY {
            reported = Instant::now();
            progress(Report {
                percent: total.map_or(0.0, |total| size as f64 / total.max(1) as f64 * 100.0),
                received: size,
                total: total.unwrap_or(0),
                speed: speed.at(started.elapsed().as_secs_f64(), size - offset),
            });
        }
    }
    output.flush()?;
    if size == 0 || total.is_some_and(|total| size < total) {
        bail!("la connexion s'est arrêtée avant la fin");
    }
    finish(&partial, request, extension(request.url, &response.content_type))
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
    let received = AtomicU64::new(0);
    let started = Instant::now();
    let mut speed = Speed::default();
    let mut first = Some(first);
    let starts = (offset..total).step_by(BLOCK as usize);
    let mut work = futures::stream::iter(starts.map(|start| {
        let length = BLOCK.min(total - start);
        let (first, received) = (first.take(), &received);
        async move {
            // The answer already open gives the first part.
            if let Some(mut answer) = first {
                let mut data = Vec::with_capacity(length as usize);
                while (data.len() as u64) < length {
                    let Ok(Some(chunk)) = next_chunk(&mut answer).await else { break };
                    received.fetch_add(chunk.len() as u64, Ordering::Relaxed);
                    data.extend_from_slice(&chunk);
                }
                data.truncate(length as usize);
                if data.len() as u64 == length {
                    return Ok(data);
                }
            }
            let mut attempt = 1;
            loop {
                let part = Some((start, length));
                match bytes(http, request.url, request.headers, part, received).await {
                    Ok(data) if data.len() as u64 == length => return Ok(data),
                    Ok(_) => bail!("morceau incomplet"),
                    Err(error) if attempt >= BLOCK_ATTEMPTS || refused(&error) => return Err(error),
                    Err(_) => tokio::time::sleep(Duration::from_secs(attempt.into())).await,
                }
                attempt += 1;
            }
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
                    size += data.len() as u64;
                }
                Some(Err(error)) => {
                    eprintln!("[downloads] in parts: {error}");
                    output.flush()?;
                    return Ok(false);
                }
                None => break,
            },
            _ = tick.tick() => {
                let received = received.load(Ordering::Relaxed);
                let most = (size + BLOCK * FILE_CONNECTIONS as u64).min(total);
                let known = (offset + received).clamp(size, most);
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
mod tests {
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
        assert_eq!(pick(0), (link("uhd"), Some(link("audio"))));
        assert_eq!(pick(1080), (link("hd"), None));
        assert_eq!(pick(720), (link("sd"), None));
        assert_eq!(pick(480), (link("sd"), None));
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
