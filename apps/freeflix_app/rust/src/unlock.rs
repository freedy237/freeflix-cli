//! Opens the pieces of a film closed with AES-128, as they arrive.
//!
//! mpv could do it, but then nothing can be slipped between two pieces:
//! neither another quality, nor what makes it wait for a lost connection.

use aes::cipher::generic_array::GenericArray;
use aes::cipher::{BlockDecrypt, KeyInit};

const BLOCK: usize = 16;

pub(crate) struct Opener {
    cipher: aes::Aes128,
    /// The block before, still closed: the next one needs it.
    previous: [u8; BLOCK],
    /// Bytes received and not opened yet.
    rest: Vec<u8>,
}

impl Opener {
    pub(crate) fn new(key: &[u8; BLOCK], start: [u8; BLOCK]) -> Self {
        Self { cipher: aes::Aes128::new(key.into()), previous: start, rest: Vec::new() }
    }

    fn open(&mut self, data: &mut [u8]) {
        for block in data.chunks_exact_mut(BLOCK) {
            let closed: [u8; BLOCK] = (&*block).try_into().expect("whole blocks");
            self.cipher.decrypt_block(GenericArray::from_mut_slice(block));
            for (byte, mask) in block.iter_mut().zip(self.previous) {
                *byte ^= mask;
            }
            self.previous = closed;
        }
    }

    /// Opens what it can of `chunk` into `out`.
    pub(crate) fn add(&mut self, chunk: &[u8], out: &mut Vec<u8>) {
        self.rest.extend_from_slice(chunk);
        // The last block may be filled with nothing: it waits for the end.
        let whole = self.rest.len().saturating_sub(1) / BLOCK * BLOCK;
        let mut ready: Vec<u8> = self.rest.drain(..whole).collect();
        self.open(&mut ready);
        out.append(&mut ready);
    }

    /// Nothing more will come.
    pub(crate) fn finish(&mut self, out: &mut Vec<u8>) {
        let mut last = std::mem::take(&mut self.rest);
        if last.len() != BLOCK {
            return;
        }
        self.open(&mut last);
        out.extend_from_slice(unpadded(&last));
    }
}

/// Without its filling (PKCS#7). Some servers do not fill the last block: it is
/// then kept as it is.
fn unpadded(data: &[u8]) -> &[u8] {
    let filling = data.last().map_or(0, |last| usize::from(*last));
    let filled = (1..=BLOCK).contains(&filling)
        && data.len() >= filling
        && data[data.len() - filling..].iter().all(|byte| usize::from(*byte) == filling);
    if filled { &data[..data.len() - filling] } else { data }
}

#[cfg(test)]
pub(crate) fn closed(key: &[u8; BLOCK], start: [u8; BLOCK], data: &[u8]) -> Vec<u8> {
    use aes::cipher::BlockEncrypt;
    let cipher = aes::Aes128::new(key.into());
    let filling = BLOCK - data.len() % BLOCK;
    let mut out = data.to_vec();
    out.extend(vec![filling as u8; filling]);
    let mut previous = start;
    for block in out.chunks_exact_mut(BLOCK) {
        for (byte, mask) in block.iter_mut().zip(previous) {
            *byte ^= mask;
        }
        cipher.encrypt_block(GenericArray::from_mut_slice(block));
        previous = (&*block).try_into().unwrap();
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn opens_a_piece_however_it_arrives() {
        let (key, start) = (*b"0123456789abcdef", [7; BLOCK]);
        for size in [1, 15, 16, 17, 188, 1000, 1008] {
            let film: Vec<u8> = (0..size).map(|n| (n * 31 % 251) as u8).collect();
            let closed = closed(&key, start, &film);
            // The same thing as the downloads do.
            assert_eq!(crate::native_download::decrypt(closed.clone(), &key, start).unwrap(), film);
            for step in [1, 7, 16, 33, 5000] {
                let (mut opener, mut out) = (Opener::new(&key, start), Vec::new());
                for chunk in closed.chunks(step) {
                    opener.add(chunk, &mut out);
                    assert!(film.starts_with(&out));
                }
                opener.finish(&mut out);
                assert_eq!(out, film, "{size} by {step}");
            }
        }
    }
}
