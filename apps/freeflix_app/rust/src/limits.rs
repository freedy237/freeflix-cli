//! What a small connection or a small disk imposes: speed of the downloads,
//! how many at once, room left, and sources given a rest.

use std::collections::HashMap;
use std::path::Path;
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::sync::Mutex;
use std::time::{Duration, Instant};

static PARALLEL: AtomicUsize = AtomicUsize::new(2);
/// Bytes per second for all the downloads together, 0 without a limit.
static SPEED: AtomicU64 = AtomicU64::new(0);
/// No download while the phone is on mobile data, when so chosen.
static HELD: AtomicBool = AtomicBool::new(false);
static RECEIVED: AtomicU64 = AtomicU64::new(0);

pub(crate) fn parallel() -> usize {
    PARALLEL.load(Ordering::Relaxed)
}

pub(crate) fn speed_limit() -> u64 {
    SPEED.load(Ordering::Relaxed)
}

pub(crate) fn held() -> bool {
    HELD.load(Ordering::Relaxed)
}

pub(crate) fn set(parallel: usize, bytes_per_second: u64, held: bool) {
    PARALLEL.store(parallel.clamp(1, 4), Ordering::Relaxed);
    SPEED.store(bytes_per_second, Ordering::Relaxed);
    HELD.store(held, Ordering::Relaxed);
}

/// Bytes downloaded since the application started.
pub(crate) fn received() -> u64 {
    RECEIVED.load(Ordering::Relaxed)
}

/// Count what arrived, and wait when it comes faster than allowed.
pub(crate) async fn pace(bytes: usize) {
    static NEXT: Mutex<Option<Instant>> = Mutex::new(None);
    RECEIVED.fetch_add(bytes as u64, Ordering::Relaxed);
    let limit = speed_limit();
    if limit == 0 {
        return;
    }
    let now = Instant::now();
    let wait = {
        let mut next = NEXT.lock().unwrap_or_else(|error| error.into_inner());
        let (at, wait) = due(*next, now, bytes, limit);
        *next = Some(at);
        wait
    };
    if !wait.is_zero() {
        tokio::time::sleep(wait).await;
    }
}

/// When the line is free again after these bytes, and how long to wait now.
fn due(next: Option<Instant>, now: Instant, bytes: usize, limit: u64) -> (Instant, Duration) {
    let from = next.map_or(now, |next| next.max(now));
    let at = from + Duration::from_secs_f64(bytes as f64 / limit as f64);
    (at, at - now)
}

/// Bytes of the whole disk that holds `path`.
pub(crate) fn whole_space(path: &Path) -> Option<u64> {
    let existing = path.ancestors().find(|one| one.exists())?;
    fs4::total_space(existing).ok()
}

/// Bytes free where `path` is, `None` when the system does not say.
pub(crate) fn free_space(path: &Path) -> Option<u64> {
    // The folder of a new season does not exist yet.
    let existing = path.ancestors().find(|folder| folder.exists())?;
    fs4::available_space(existing).ok()
}

/// Kept free: a full disk breaks more than the download.
const MARGIN: u64 = 300 << 20;

/// What is missing for a video in pieces: they are put together in a second
/// copy before being deleted.
pub(crate) fn missing_space(free: u64, received: u64, total: u64) -> Option<u64> {
    let needed = total.saturating_sub(received) + total + MARGIN;
    (total > 0 && free < needed).then(|| needed - free)
}

// --- Sources ------------------------------------------------------------------

const FAILURES: u32 = 3;
const REST: Duration = Duration::from_secs(4 * 60);

fn sources() -> &'static Mutex<HashMap<String, (u32, Instant)>> {
    static SOURCES: std::sync::OnceLock<Mutex<HashMap<String, (u32, Instant)>>> =
        std::sync::OnceLock::new();
    SOURCES.get_or_init(Default::default)
}

/// A source that failed several times in a row is left alone for a while: it
/// only costs time and data.
pub(crate) fn resting(source: &str) -> bool {
    sources().lock().is_ok_and(|all| {
        all.get(source)
            .is_some_and(|(failures, at)| *failures >= FAILURES && at.elapsed() < REST)
    })
}

pub(crate) fn answered(source: &str, success: bool) {
    if let Ok(mut all) = sources().lock() {
        if success {
            all.remove(source);
        } else {
            let entry = all.entry(source.to_string()).or_insert((0, Instant::now()));
            // After a rest, one failure is enough to rest again.
            *entry = (entry.0.saturating_add(1), Instant::now());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_speed_is_shared_and_never_saved_up() {
        let now = Instant::now();
        let (at, wait) = due(None, now, 500_000, 1_000_000);
        assert_eq!(wait, Duration::from_millis(500));
        // A second download waits behind the first.
        let (_, wait) = due(Some(at), now, 500_000, 1_000_000);
        assert_eq!(wait, Duration::from_secs(1));
        // Silence gives no right to a burst.
        let (_, wait) = due(Some(at), at + Duration::from_secs(60), 100_000, 1_000_000);
        assert_eq!(wait, Duration::from_millis(100));
    }

    #[test]
    fn room_for_both_copies() {
        let giga = 1 << 30;
        assert_eq!(missing_space(3 * giga, 0, giga), None);
        assert!(missing_space(2 * giga, 0, giga).is_some());
        // Nothing known yet: nothing to say.
        assert_eq!(missing_space(0, 0, 0), None);
    }

    #[test]
    fn a_broken_source_rests_then_comes_back() {
        for _ in 0..FAILURES {
            assert!(!resting("Panne"));
            answered("Panne", false);
        }
        assert!(resting("Panne") && !resting("Autre"));
        answered("Panne", true);
        assert!(!resting("Panne"));
    }
}
