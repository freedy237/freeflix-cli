//! One quality of a video: its pieces, and what tells whether another quality
//! can follow it in the middle of the film.

use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, OnceLock};

use crate::native_download::{attribute, attributes, parse_iv};

pub(crate) struct Level {
    /// Address of its playlist.
    pub(crate) address: String,
    pub(crate) urls: Vec<String>,
    /// `None` when its pieces cannot be mixed with others.
    pub(crate) shape: Option<Shape>,
    /// What closes each of its pieces, when they are opened here.
    locks: Vec<Option<Lock>>,
    /// MPEG-TS once it is here: empty packets may be slipped into it.
    pub(crate) clear: bool,
    /// Another quality looked at it closely, and it does not fit.
    pub(crate) refused: AtomicBool,
    /// How one of its pieces starts, to compare the other qualities with it.
    pub(crate) model: OnceLock<(usize, Start)>,
    /// Bytes and milliseconds of the pieces received.
    bytes: AtomicU64,
    length: AtomicU64,
}

#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Lock {
    /// Address of the key.
    pub(crate) key: Arc<str>,
    pub(crate) start: [u8; 16],
}

/// The key given by a line of the playlist, with its start; `None` when the
/// next pieces are open, `Err` when only mpv may know how to open them.
fn key_of(line: &str) -> Result<Option<(Arc<str>, Option<[u8; 16]>)>, ()> {
    let info = attributes(line.strip_prefix("#EXT-X-KEY:").unwrap_or_default());
    let plain = attribute(&info, "KEYFORMAT").is_none_or(|format| format == "identity");
    match (attribute(&info, "METHOD"), attribute(&info, "URI")) {
        (Some("NONE"), _) => Ok(None),
        (Some("AES-128"), Some(key)) if plain && key.starts_with("http") => {
            let start = match attribute(&info, "IV") {
                Some(start) => Some(parse_iv(start).ok_or(())?),
                None => None,
            };
            Ok(Some((key.into(), start)))
        }
        _ => Err(()),
    }
}

pub(crate) struct Shape {
    sequence: u64,
    /// Time where each piece starts, and where the last one ends.
    starts: Vec<f64>,
    /// Keys, and the piece from which they are used.
    keys: Vec<(usize, String)>,
}

/// Pieces cut at the same moments differ by a picture or two.
const LOOSE: f64 = 0.35;

impl Level {
    /// Read a playlist whose addresses are complete. `hidden`: its pieces are
    /// behind a picture, they cannot be opened here too.
    pub(crate) fn read(address: &str, full: &str, hidden: bool) -> Self {
        let mut urls = Vec::new();
        let mut starts = vec![0.0];
        let mut keys = Vec::new();
        let mut locks = Vec::new();
        let mut lock: Option<(Arc<str>, Option<[u8; 16]>)> = None;
        let header = full.contains("#EXT-X-MAP");
        let mut opens = !hidden && !header;
        let (mut sequence, mut length, mut simple) = (0, None, full.contains("#EXT-X-ENDLIST"));
        for line in full.lines().map(str::trim).filter(|line| !line.is_empty()) {
            if let Some(rest) = line.strip_prefix("#EXTINF:") {
                length = rest.split(',').next().and_then(|length| length.trim().parse::<f64>().ok());
            } else if let Some(rest) = line.strip_prefix("#EXT-X-MEDIA-SEQUENCE:") {
                sequence = rest.trim().parse().unwrap_or(0);
            } else if line.starts_with("#EXT-X-KEY:") {
                if !line.contains("METHOD=NONE") {
                    keys.push((urls.len(), line.to_string()));
                }
                match key_of(line) {
                    Ok(found) => lock = found,
                    Err(()) => opens = false,
                }
            } else if line.starts_with("#EXT-X-MAP")
                || line.starts_with("#EXT-X-BYTERANGE")
                || line.trim_end() == "#EXT-X-DISCONTINUITY"
            {
                simple = false;
            } else if !line.starts_with('#') {
                match length.take().filter(|length| length.is_finite() && *length >= 0.0) {
                    Some(length) => starts.push(starts.last().unwrap_or(&0.0) + length),
                    None => simple = false,
                }
                let number = u128::from(sequence) + urls.len() as u128;
                locks.push(lock.as_ref().map(|(key, start)| Lock {
                    key: key.clone(),
                    start: start.unwrap_or(number.to_be_bytes()),
                }));
                urls.push(line.to_string());
            }
        }
        if opens {
            // Nobody will see them.
            keys.clear();
        } else {
            locks.clear();
        }
        Self {
            address: address.to_string(),
            clear: keys.is_empty() && !header,
            locks,
            shape: simple.then_some(Shape { sequence, starts, keys }),
            urls,
            refused: AtomicBool::new(false),
            model: OnceLock::new(),
            bytes: AtomicU64::new(0),
            length: AtomicU64::new(0),
        }
    }

    /// Whether its pieces are cut at the same moments as those of `other`.
    /// The last ones may be missing.
    pub(crate) fn follows(&self, other: &Self) -> bool {
        let (Some(one), Some(two)) = (&self.shape, &other.shape) else { return false };
        let count = self.urls.len().min(other.urls.len());
        count > 0
            && self.urls.len().abs_diff(other.urls.len()) <= 2
            && one.sequence == two.sequence
            && one.keys == two.keys
            && one.starts.iter().zip(&two.starts).take(count).all(|(one, two)| (one - two).abs() < LOOSE)
    }

    /// What closes this piece, if it is to be opened here.
    pub(crate) fn lock(&self, index: usize) -> Option<&Lock> {
        self.locks.get(index)?.as_ref()
    }

    /// Its pieces are opened here: mpv can do nothing with their address.
    pub(crate) fn opened_here(&self) -> bool {
        self.locks.iter().any(Option::is_some)
    }

    pub(crate) fn start(&self, index: usize) -> f64 {
        self.shape
            .as_ref()
            .and_then(|shape| shape.starts.get(index).or(shape.starts.last()))
            .copied()
            .unwrap_or(0.0)
    }

    /// The piece shown at this time.
    pub(crate) fn piece_at(&self, time: f64) -> usize {
        self.shape.as_ref().map_or(0, |shape| {
            shape.starts.partition_point(|start| *start <= time).saturating_sub(1)
        })
    }

    pub(crate) fn fragmented(&self) -> bool {
        self.urls.first().is_some_and(|url| {
            let path = url.split(['?', '#']).next().unwrap_or_default();
            path.ends_with(".mp4") || path.ends_with(".m4s")
        })
    }

    /// A piece of `bytes` was received.
    pub(crate) fn weigh(&self, index: usize, bytes: u64) {
        let length = (self.start(index + 1) - self.start(index)) * 1000.0;
        if length > 0.0 {
            self.bytes.fetch_add(bytes, Ordering::Relaxed);
            self.length.fetch_add(length as u64, Ordering::Relaxed);
        }
    }

    /// Bits per second, as received.
    pub(crate) fn rate(&self) -> u64 {
        match self.length.load(Ordering::Relaxed) {
            0 => 0,
            length => self.bytes.load(Ordering::Relaxed) * 8000 / length,
        }
    }
}

/// What the first bytes of a piece say.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Start {
    /// Number and kind of the picture and of the sounds.
    pub(crate) streams: Vec<(u16, u8)>,
    /// Clock of the first picture, in seconds.
    pub(crate) time: f64,
}

const PACKET: usize = 188;

/// `None` as long as the picture has not begun, or when it is not MPEG-TS.
pub(crate) fn start_of(data: &[u8]) -> Option<Start> {
    let (mut table, mut streams) = (None, Vec::new());
    for packet in data.chunks_exact(PACKET).take(4000) {
        if packet[0] != 0x47 {
            return None;
        }
        let id = u16::from(packet[1] & 0x1f) << 8 | u16::from(packet[2]);
        if packet[1] & 0x40 == 0 {
            continue;
        }
        let skip = if packet[3] & 0x20 != 0 { 5 + packet[4] as usize } else { 4 };
        let Some(body) = packet.get(skip..) else { continue };
        if id == 0 && table.is_none() {
            table = program_table(body);
        } else if Some(id) == table && streams.is_empty() {
            streams = listed(body);
        } else if let Some(time) = streams.first().filter(|(first, _)| *first == id).and_then(|_| clock(body)) {
            return Some(Start { streams, time });
        }
    }
    None
}

/// The section that starts in this packet.
fn section(body: &[u8]) -> Option<&[u8]> {
    let section = body.get(1 + *body.first()? as usize..)?;
    let length = (usize::from(section.get(1)? & 0x0f) << 8) | usize::from(*section.get(2)?);
    section.get(..3 + length)
}

fn program_table(body: &[u8]) -> Option<u16> {
    let section = section(body)?;
    section.get(8..section.len().checked_sub(4)?)?.chunks_exact(4).find_map(|entry| {
        let program = u16::from(entry[0]) << 8 | u16::from(entry[1]);
        (program != 0).then(|| u16::from(entry[2] & 0x1f) << 8 | u16::from(entry[3]))
    })
}

/// Picture first, then the sounds: the rest is of no importance.
fn listed(body: &[u8]) -> Vec<(u16, u8)> {
    let mut found = Vec::new();
    let Some(section) = section(body) else { return found };
    let (Some(high), Some(low)) = (section.get(10), section.get(11)) else { return found };
    let mut at = 12 + (usize::from(high & 0x0f) << 8 | usize::from(*low));
    while at + 5 <= section.len().saturating_sub(4) {
        let kind = section[at];
        let id = u16::from(section[at + 1] & 0x1f) << 8 | u16::from(section[at + 2]);
        if matches!(kind, 0x01 | 0x02 | 0x03 | 0x04 | 0x0f | 0x10 | 0x11 | 0x1b | 0x24 | 0x81 | 0x87) {
            found.push((id, kind));
        }
        at += 5 + (usize::from(section[at + 3] & 0x0f) << 8 | usize::from(section[at + 4]));
    }
    found.sort_by_key(|(id, kind)| (!matches!(kind, 0x01 | 0x02 | 0x10 | 0x1b | 0x24), *id));
    found
}

fn clock(body: &[u8]) -> Option<f64> {
    if body.get(..3)? != [0, 0, 1] || body.get(7)? & 0x80 == 0 {
        return None;
    }
    let part = |at: usize| body.get(at).map(|byte| u64::from(*byte));
    let ticks = (part(9)? >> 1 & 7) << 30
        | part(10)? << 22
        | (part(11)? >> 1) << 15
        | part(12)? << 7
        | part(13)? >> 1;
    Some(ticks as f64 / 90_000.0)
}
