//! One continuous clock for the pieces of a video put end to end.
//!
//! Some hosts start the clock of every piece again at zero, or put an
//! advertisement with its own in the middle. Read one after the other by a
//! playlist this is expected; in a single file, the time goes back again and
//! again: the picture freezes, or the video seems to start over.

use std::collections::HashMap;
use std::fs::{self, File};
use std::io::{BufReader, BufWriter, Read, Write};
use std::path::Path;

use anyhow::Result;

const PACKET: usize = 188;
/// Ticks per second in an MPEG stream.
const SECOND: i64 = 90_000;
const WRAP: i64 = 1 << 33;
/// Pieces overlap a little: that is not a clock starting again.
const OVERLAP: i64 = SECOND / 2;
const HOLE: i64 = 5 * SECOND;

#[derive(Default)]
pub(crate) struct Clock {
    /// Added to the times of the stream.
    offset: i64,
    /// Last time written for each track.
    last: HashMap<u16, i64>,
    first: Option<i64>,
    /// Times the clock of the stream jumped.
    pub(crate) jumps: usize,
}

impl Clock {
    /// Time to write for `time`, read on `track`. `due` is when the piece
    /// should start, in seconds, when the playlist says it.
    fn follow(&mut self, track: u16, time: i64, due: Option<f64>) -> i64 {
        let mut out = time + self.offset;
        if let Some(last) = self.last.get(&track).copied() {
            let planned = due
                .zip(self.first)
                .map(|(due, first)| first + (due * SECOND as f64) as i64);
            // A piece is missing, and this one is where the playlist says.
            let on_time = planned.is_some_and(|planned| (planned - out).abs() < HOLE);
            if out < last - OVERLAP || out > last + HOLE && !on_time {
                // Sound downloaded apart must stay with its picture: both
                // follow the playlist, not the end of their own last piece.
                let planned = planned.filter(|planned| (planned - last).abs() < HOLE);
                let next = self.last.values().copied().max().unwrap_or(last) + SECOND / 25;
                out = planned.unwrap_or(next);
                self.offset = out - time;
                self.jumps += 1;
            }
        }
        self.first.get_or_insert(out);
        let last = self.last.entry(track).or_insert(out);
        *last = out.max(*last - OVERLAP);
        out
    }

    /// Set the clock of whole packets in place. Anything else is left alone.
    pub(crate) fn set(&mut self, data: &mut [u8], due: Option<f64>) {
        let mut at = 0;
        while at + PACKET <= data.len() {
            let aligned =
                data[at] == 0x47 && data.get(at + PACKET).is_none_or(|next| *next == 0x47);
            if !aligned {
                at += 1;
                continue;
            }
            self.packet(&mut data[at..at + PACKET], due);
            at += PACKET;
        }
    }

    fn packet(&mut self, packet: &mut [u8], due: Option<f64>) {
        let track = u16::from_be_bytes([packet[1] & 0x1f, packet[2]]);
        let extra = packet[3] & 0x20 != 0;
        let extra_length = if extra { packet[4] as usize } else { 0 };
        let start = if extra { 5 + extra_length } else { 4 };
        // The first packet of a picture or of a sound carries its time.
        if packet[1] & 0x40 != 0 && packet[3] & 0x10 != 0 && start + 14 <= PACKET {
            let head = &packet[start..];
            let known = matches!(head[3], 0xbd | 0xc0..=0xef);
            if head[..3] == [0, 0, 1] && known && head[7] & 0x80 != 0 {
                let both = head[7] & 0x40 != 0 && start + 19 <= PACKET;
                let shown = read_time(&head[9..14]);
                // The order in the file, which pictures are not shown in.
                let order = if both { read_time(&head[14..19]) } else { shown };
                let out = self.follow(track, order, due);
                // The shown time may be on the other side of the wrap.
                let after = (shown - order + WRAP / 2).rem_euclid(WRAP) - WRAP / 2;
                write_time(&mut packet[start + 9..start + 14], out + after);
                if both {
                    write_time(&mut packet[start + 14..start + 19], out);
                }
            }
        }
        if extra && extra_length >= 7 && packet[5] & 0x10 != 0 {
            let base = packet[6..11].iter().fold(0i64, |all, byte| all << 8 | *byte as i64);
            let low = base & 0x7f;
            let base = ((base >> 7) + self.offset).rem_euclid(WRAP) << 7 | low;
            packet[6..11].copy_from_slice(&base.to_be_bytes()[3..]);
        }
    }
}

fn read_time(bytes: &[u8]) -> i64 {
    (bytes[0] as i64 >> 1 & 7) << 30
        | (bytes[1] as i64) << 22
        | (bytes[2] as i64 >> 1) << 15
        | (bytes[3] as i64) << 7
        | bytes[4] as i64 >> 1
}

fn write_time(bytes: &mut [u8], time: i64) {
    let time = time.rem_euclid(WRAP);
    bytes[0] = bytes[0] & 0xf0 | (time >> 29) as u8 & 0x0e | 1;
    bytes[1] = (time >> 22) as u8;
    bytes[2] = (time >> 14) as u8 | 1;
    bytes[3] = (time >> 7) as u8;
    bytes[4] = (time << 1) as u8 | 1;
}

/// Whether a piece is made of transport packets.
pub(crate) fn is_packets(data: &[u8]) -> bool {
    data.len() >= PACKET && data[0] == 0x47 && data.get(PACKET).is_none_or(|next| *next == 0x47)
}

/// Whether a file is made of transport packets, whatever its name.
pub(crate) fn is_stream(path: &Path) -> bool {
    let mut start = [0u8; PACKET + 1];
    File::open(path).and_then(|mut file| file.read_exact(&mut start)).is_ok()
        && start[0] == 0x47
        && start[PACKET] == 0x47
}

fn walk(path: &Path, mut each: impl FnMut(&mut [u8]) -> Result<()>) -> Result<()> {
    let mut input = BufReader::with_capacity(1 << 20, File::open(path)?);
    let mut block = vec![0u8; PACKET * 4096];
    loop {
        let mut size = 0;
        while size < block.len() {
            match input.read(&mut block[size..])? {
                0 => break,
                read => size += read,
            }
        }
        if size == 0 {
            return Ok(());
        }
        each(&mut block[..size])?;
    }
}

/// Repair a file downloaded before the clock was looked after. True when it
/// was changed; the original stays until the new one is complete.
pub(crate) fn repair(path: &Path) -> Result<bool> {
    if !is_stream(path) {
        return Ok(false);
    }
    let mut clock = Clock::default();
    walk(path, |block| {
        clock.set(block, None);
        Ok(())
    })?;
    if clock.jumps == 0 {
        return Ok(false);
    }
    let size = fs::metadata(path)?.len();
    if crate::limits::free_space(path).is_some_and(|free| free < size + (100 << 20)) {
        anyhow::bail!("pas assez de place pour réparer la vidéo");
    }
    let mut name = path.file_name().unwrap_or_default().to_os_string();
    name.push(".repair");
    let repaired = path.with_file_name(name);
    let mut clock = Clock::default();
    let result = File::create(&repaired).map_err(Into::into).and_then(|file| {
        let mut output = BufWriter::with_capacity(1 << 20, file);
        walk(path, |block| {
            clock.set(block, None);
            Ok(output.write_all(block)?)
        })?;
        output.flush()?;
        Ok(fs::rename(&repaired, path)?)
    });
    if result.is_err() {
        let _ = fs::remove_file(&repaired);
    }
    result.map(|()| true)
}

// --- Picture and sound in one stream -----------------------------------------

const PICTURE: u16 = 0x100;
const SOUND: u16 = 0x101;
const COUNTER: u16 = 0x102;
const TABLE: u16 = 0x1000;
/// The tables come back regularly, for a player that starts in the middle.
const TABLES_EVERY: u32 = 1500;

/// One track of a stream: its kind and description, as its table gives them.
struct Track {
    id: u16,
    kind: u8,
    about: Vec<u8>,
}

fn track_of(packet: &[u8]) -> u16 {
    u16::from_be_bytes([packet[1] & 0x1f, packet[2]])
}

fn payload(packet: &[u8]) -> Option<&[u8]> {
    let start = match packet[3] >> 4 & 3 {
        1 => 4,
        3 => 5 + packet[4] as usize,
        _ => return None,
    };
    packet.get(start..)
}

/// A table that fits in one packet, as they do for a film.
fn section(packet: &[u8]) -> Option<&[u8]> {
    if packet[1] & 0x40 == 0 {
        return None;
    }
    let data = payload(packet)?;
    let data = data.get(1 + *data.first()? as usize..)?;
    let length = (*data.get(1)? as usize & 0x0f) << 8 | *data.get(2)? as usize;
    data.get(..3 + length)
}

/// The track of a file that holds pictures or sound, and that of its clock.
fn find_track(path: &Path, picture: bool) -> Result<(Track, u16)> {
    let mut table = None;
    let mut found = None;
    let mut input = BufReader::new(File::open(path)?);
    let mut packet = [0u8; PACKET];
    while found.is_none() && input.read_exact(&mut packet).is_ok() {
        if packet[0] != 0x47 {
            break;
        }
        if track_of(&packet) == 0 {
            if let Some(list) = section(&packet).filter(|list| list.len() >= 16) {
                // The first programme; number 0 is not one.
                table = list[8..list.len() - 4]
                    .chunks_exact(4)
                    .find(|entry| entry[..2] != [0, 0])
                    .map(|entry| u16::from_be_bytes([entry[2] & 0x1f, entry[3]]));
            }
        } else if Some(track_of(&packet)) == table {
            let Some(list) = section(&packet).filter(|list| list.len() >= 16) else { continue };
            let clock = u16::from_be_bytes([list[8] & 0x1f, list[9]]);
            let mut at = 12 + ((list[10] as usize & 0x0f) << 8 | list[11] as usize);
            while at + 5 <= list.len() - 4 {
                let size = (list[at + 3] as usize & 0x0f) << 8 | list[at + 4] as usize;
                let kind = list[at];
                let wanted = if picture {
                    matches!(kind, 0x01 | 0x02 | 0x10 | 0x1b | 0x24 | 0x33)
                } else {
                    matches!(kind, 0x03 | 0x04 | 0x0f | 0x11 | 0x81 | 0x87)
                };
                if wanted {
                    let id = u16::from_be_bytes([list[at + 1] & 0x1f, list[at + 2]]);
                    let about = list.get(at + 5..at + 5 + size).unwrap_or_default().to_vec();
                    found = Some((Track { id, kind, about }, clock));
                    break;
                }
                at += 5 + size;
            }
        }
    }
    found.ok_or_else(|| anyhow::anyhow!("piste introuvable"))
}

fn checksum(data: &[u8]) -> u32 {
    data.iter().fold(u32::MAX, |mut sum, byte| {
        sum ^= u32::from(*byte) << 24;
        for _ in 0..8 {
            sum = sum << 1 ^ if sum >> 31 == 1 { 0x04c1_1db7 } else { 0 };
        }
        sum
    })
}

/// A packet that holds the table `body` (without its length and checksum).
fn table_packet(track: u16, turn: u32, kind: u8, body: &[u8]) -> [u8; PACKET] {
    let mut list = vec![kind, 0xb0, (body.len() + 4) as u8];
    list.extend_from_slice(body);
    list.extend_from_slice(&checksum(&list).to_be_bytes());
    let mut packet = [0xff; PACKET];
    packet[..5].copy_from_slice(&[
        0x47,
        0x40 | (track >> 8) as u8,
        track as u8,
        0x10 | (turn & 0x0f) as u8,
        0,
    ]);
    packet[5..5 + list.len()].copy_from_slice(&list);
    packet
}

/// Reads one track, and knows the time of what comes next.
struct Reader {
    input: BufReader<File>,
    next: Option<[u8; PACKET]>,
    keep: Vec<(u16, u16)>,
    time: i64,
}

impl Reader {
    fn new(path: &Path, keep: Vec<(u16, u16)>) -> Result<Self> {
        let input = BufReader::with_capacity(1 << 20, File::open(path)?);
        let mut reader = Self { input, next: None, keep, time: 0 };
        reader.advance();
        Ok(reader)
    }

    /// Hold the next packet of the tracks kept, under its new number.
    fn advance(&mut self) {
        let mut packet = [0u8; PACKET];
        self.next = None;
        while self.input.read_exact(&mut packet).is_ok() {
            let track = track_of(&packet);
            let Some((_, new)) = self.keep.iter().find(|(old, _)| *old == track) else {
                continue;
            };
            if packet[1] & 0x40 != 0 {
                if let Some(head) = payload(&packet).filter(|head| head.len() >= 14) {
                    if head[..3] == [0, 0, 1] && head[7] & 0x80 != 0 {
                        let at = if head[7] & 0x40 != 0 && head.len() >= 19 { 14 } else { 9 };
                        self.time = read_time(&head[at..at + 5]);
                    }
                }
            }
            packet[1] = packet[1] & 0xe0 | (new >> 8) as u8;
            packet[2] = *new as u8;
            self.next = Some(packet);
            return;
        }
    }
}

/// Put the picture of `video` and the sound of `sound` side by side in one
/// stream, without converting anything and without any tool. Both must follow
/// the same clock.
pub(crate) fn merge(video: &Path, sound: &Path, target: &Path) -> Result<()> {
    let (picture, clock) = find_track(video, true)?;
    let (voice, _) = find_track(sound, false)?;
    let counter = if clock == picture.id { PICTURE } else { COUNTER };
    let programmes = {
        let mut body = vec![0, 1, 0xc1, 0, 0, 0, 1];
        body.extend_from_slice(&(0xe000 | TABLE).to_be_bytes());
        body
    };
    let tracks = {
        let mut body = vec![0, 1, 0xc1, 0, 0];
        body.extend_from_slice(&(0xe000 | counter).to_be_bytes());
        body.extend_from_slice(&[0xf0, 0]);
        for (track, id) in [(&picture, PICTURE), (&voice, SOUND)] {
            // Both descriptions must fit in one packet.
            let about = if track.about.len() <= 48 { &track.about[..] } else { &[] };
            body.push(track.kind);
            body.extend_from_slice(&(0xe000 | id).to_be_bytes());
            body.extend_from_slice(&(0xf000 | about.len() as u16).to_be_bytes());
            body.extend_from_slice(about);
        }
        body
    };
    let mut pictures = Reader::new(video, vec![(picture.id, PICTURE), (clock, counter)])?;
    let mut voices = Reader::new(sound, vec![(voice.id, SOUND)])?;
    if pictures.next.is_none() || voices.next.is_none() {
        anyhow::bail!("piste vide");
    }
    let mut output = BufWriter::with_capacity(1 << 20, File::create(target)?);
    let mut written = 0u32;
    loop {
        if written % TABLES_EVERY == 0 {
            let turn = written / TABLES_EVERY;
            output.write_all(&table_packet(0, turn, 0, &programmes))?;
            output.write_all(&table_packet(TABLE, turn, 2, &tracks))?;
        }
        // The one that is behind; the counter goes back to zero after a day.
        let behind = (voices.time - pictures.time + WRAP / 2).rem_euclid(WRAP) < WRAP / 2;
        let reader = match (&pictures.next, &voices.next) {
            (None, None) => break,
            (Some(_), None) => &mut pictures,
            (None, Some(_)) => &mut voices,
            _ if behind => &mut voices,
            _ => &mut pictures,
        };
        if let Some(packet) = reader.next.take() {
            output.write_all(&packet)?;
            written = written.wrapping_add(1);
        }
        reader.advance();
    }
    Ok(output.flush()?)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_missing_piece_leaves_its_time_empty() {
        let mut clock = Clock::default();
        let mut out = Vec::new();
        // The second piece of six seconds never came.
        for (piece, due) in [(0, 0.0), (2, 12.0)] {
            let mut data: Vec<u8> = (0..6)
                .flat_map(|second| packet(256, (piece * 6 + second) * SECOND))
                .collect();
            clock.set(&mut data, Some(due));
            out.extend(times(&data));
        }
        assert_eq!(clock.jumps, 0);
        assert_eq!(out[6].0, 12 * SECOND);
    }

    /// With real files: FREEFLIX_MERGE="video.ts sound.ts out.ts".
    #[test]
    #[ignore = "needs files"]
    fn merge_given_files() {
        let paths = std::env::var("FREEFLIX_MERGE").unwrap();
        let paths: Vec<&Path> = paths.split(' ').map(Path::new).collect();
        merge(paths[0], paths[1], paths[2]).unwrap();
    }

    /// A packet of `track` whose picture is decoded at `time`, shown after.
    fn packet(track: u16, time: i64) -> Vec<u8> {
        let mut packet = vec![0xff; PACKET];
        packet[..4].copy_from_slice(&[0x47, 0x40 | (track >> 8) as u8, track as u8, 0x10]);
        packet[4..13].copy_from_slice(&[0, 0, 1, 0xe0, 0, 0, 0x80, 0xc0, 10]);
        packet[13] = 0x31;
        packet[18] = 0x11;
        write_time(&mut packet[13..18], time + 3000);
        write_time(&mut packet[18..23], time);
        packet
    }

    fn times(data: &[u8]) -> Vec<(i64, i64)> {
        data.chunks(PACKET)
            .map(|packet| (read_time(&packet[18..23]), read_time(&packet[13..18])))
            .collect()
    }

    #[test]
    fn a_clock_that_starts_again_goes_on_instead() {
        let mut clock = Clock::default();
        let mut out = Vec::new();
        for piece in 0..3 {
            let mut data: Vec<u8> =
                (0..6).flat_map(|second| packet(256, second * SECOND)).collect();
            clock.set(&mut data, Some(piece as f64 * 6.0));
            out.extend(times(&data));
        }
        assert_eq!(clock.jumps, 2);
        let expected: Vec<_> =
            (0..18).map(|second| (second * SECOND, second * SECOND + 3000)).collect();
        assert_eq!(out, expected);
    }

    #[test]
    fn an_ordinary_stream_is_not_touched() {
        let mut data: Vec<u8> = (0..400)
            .flat_map(|step| [packet(256, step * 3600 + 7), packet(257, (step - 9).max(0) * 3600)])
            .flatten()
            .collect();
        let before = data.clone();
        let mut clock = Clock::default();
        clock.set(&mut data, None);
        assert_eq!((clock.jumps, data == before), (0, true));
    }

    #[test]
    fn the_end_of_the_counter_is_not_the_start_of_the_video() {
        let mut data: Vec<u8> =
            (0..4).flat_map(|second| packet(256, WRAP - 2 * SECOND + second * SECOND)).collect();
        let mut clock = Clock::default();
        clock.set(&mut data, None);
        let steps: Vec<i64> = times(&data).windows(2).map(|two| (two[1].0 - two[0].0).rem_euclid(WRAP)).collect();
        assert!(steps.iter().all(|step| (1..=SECOND).contains(step)), "{steps:?}");
        assert!(times(&data).iter().all(|(order, shown)| (shown - order).rem_euclid(WRAP) == 3000));
    }

    #[test]
    fn an_old_file_is_repaired_once() {
        let path = std::env::temp_dir().join(format!("freeflix-clock-{}.ts", std::process::id()));
        let data: Vec<u8> =
            (0..3).flat_map(|_| (0..6).flat_map(|second| packet(256, second * SECOND))).collect();
        fs::write(&path, &data).unwrap();
        assert!(repair(&path).unwrap());
        assert!(!repair(&path).unwrap());
        let after = times(&fs::read(&path).unwrap());
        assert!(after.windows(2).all(|two| two[1].0 > two[0].0));
        fs::write(&path, b"not a video").unwrap();
        assert!(!repair(&path).unwrap());
        let _ = fs::remove_file(path);
    }

    #[test]
    #[ignore = "needs a file"]
    fn repair_a_given_file() {
        let path = std::env::var("FREEFLIX_CLOCK_FILE").unwrap();
        let started = std::time::Instant::now();
        println!("changed {:?} in {:?}", repair(Path::new(&path)), started.elapsed());
    }
}
