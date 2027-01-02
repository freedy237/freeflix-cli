//! Which piece of a film goes first.
//!
//! Several pieces at once are only worth it when the host slows each
//! connection down. When the limit is the connection of the viewer, they share
//! it and all come too late, the one being waited for included. So the others
//! are put on hold for a moment: if the whole is nearly as fast without them,
//! they come one after the other from then on.

use std::time::{Duration, Instant};

/// Every piece may go on.
pub(crate) const ALL: usize = usize::MAX;

/// A piece that comes within this time needs no help.
pub(crate) const PATIENCE: Duration = Duration::from_millis(600);
/// Time to measure them all together, then the first one alone.
const LOOK: Duration = Duration::from_millis(800);
const LISTEN: Duration = Duration::from_millis(1000);
/// What was already on its way still arrives: the connections on hold go on
/// until their windows are full, about this many bytes each.
const SETTLE: Duration = Duration::from_millis(350);
const WINDOW: f64 = 170_000.0;
const MOST: f64 = 5.0;
/// Share of the speed that the first one must keep without the others.
const ENOUGH: f64 = 0.6;
/// mpv asks for the next piece within this time.
const BETWEEN: Duration = Duration::from_millis(300);
/// How long an answer is believed. The one that slows nothing down lasts
/// less: a connection that falls in the middle of the measure looks like it.
/// Given again, it lasts longer each time.
const IN_ORDER: Duration = Duration::from_secs(60);
const AT_ONCE: [Duration; 3] = [Duration::from_secs(15), Duration::from_secs(45), Duration::from_secs(120)];

#[derive(Default)]
pub(crate) struct Order {
    /// The piece that mpv waits for, and since when.
    head: Option<(usize, Instant)>,
    gone: Option<Instant>,
    /// The others are on hold since then, to compare; their speed when they
    /// were not.
    apart: Option<(Instant, f64)>,
    /// Times in a row that holding them was a mistake.
    mistakes: usize,
    window: Option<(Instant, u64)>,
    /// One after the other, or all at once; until when.
    answer: Option<(bool, Instant)>,
}

impl Order {
    /// The first piece is enough for the whole connection.
    fn one_by_one(&self) -> bool {
        self.at_once() == Some(false)
    }

    /// Several at once are worth it, as far as it is known.
    pub(crate) fn at_once(&self) -> Option<bool> {
        self.answer.map(|(one_by_one, _)| !one_by_one)
    }

    /// Called again and again. `head`: the piece that mpv waits for; `others`:
    /// how many after it are on their way; `bytes`: everything received so far.
    /// The pieces after the one returned must wait.
    pub(crate) fn follow(&mut self, now: Instant, head: Option<usize>, others: usize, bytes: u64) -> usize {
        if self.answer.is_some_and(|(_, until)| now >= until) {
            self.answer = None;
        }
        let Some(head) = head else {
            let gone = *self.gone.get_or_insert(now);
            if now - gone < BETWEEN && (self.apart.is_some() || self.one_by_one()) {
                return self.head.map_or(ALL, |(head, _)| head + 1);
            }
            *self = Self {
                gone: self.gone,
                answer: self.answer,
                mistakes: self.mistakes,
                ..Self::default()
            };
            return ALL;
        };
        self.gone = None;
        let since = match self.head {
            Some((known, since)) if known == head => since,
            _ => now,
        };
        self.head = Some((head, since));
        match self.answer {
            Some((true, _)) => return head,
            Some((false, _)) => return ALL,
            None => {}
        }
        let Some((held, together)) = self.apart else {
            if others == 0 {
                self.window = None;
                return ALL;
            }
            let (start, before) = *self.window.get_or_insert((now, bytes));
            let took = now - start;
            if took >= LOOK && now - since >= PATIENCE {
                self.apart = Some((now, (bytes - before) as f64 / took.as_secs_f64()));
                self.window = None;
                return head;
            }
            if took >= LOOK * 2 {
                self.window = Some((now, bytes));
            }
            return ALL;
        };
        if now - held < SETTLE {
            return head;
        }
        let (start, before) = *self.window.get_or_insert((now, bytes));
        let took = now - start;
        if took < LISTEN {
            return head;
        }
        let alone = (bytes - before) as f64 / took.as_secs_f64();
        let one_by_one = alone >= together * ENOUGH;
        self.window = None;
        let full = SETTLE + LISTEN + Duration::from_secs_f64((WINDOW * others as f64 / together.max(1.0)).min(MOST));
        if !one_by_one && now - held < full {
            return head;
        }
        self.apart = None;
        if one_by_one {
            self.mistakes = 0;
            self.answer = Some((true, now + IN_ORDER));
            return head;
        }
        self.answer = Some((false, now + AT_ONCE[self.mistakes.min(AT_ONCE.len() - 1)]));
        self.mistakes += 1;
        ALL
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Pieces of `size` bytes on a connection that gives `all` bytes per
    /// second in total, and `each` at most to one of them, four at once. Gives
    /// the time at which each piece was there, in the order of the film.
    fn load(size: f64, all: impl Fn(f64) -> f64, each: f64, ordered: bool) -> Vec<f64> {
        let mut order = Order::default();
        let began = Instant::now();
        let mut got = vec![0.0_f64; 40];
        let mut done = vec![0.0_f64; 40];
        let (mut head, mut bytes) = (0, 0.0);
        for step in 0..200_000 {
            let time = step as f64 * 0.02;
            while head < 30 && got[head] >= size {
                head += 1;
            }
            if head >= 30 {
                break;
            }
            let running: Vec<usize> = (head..head + 4).filter(|index| got[*index] < size).collect();
            let now = began + Duration::from_secs_f64(time);
            let first = order.follow(now, Some(head), running.len() - 1, bytes as u64);
            let running: Vec<usize> =
                running.into_iter().filter(|index| !ordered || *index <= first).collect();
            let share = (all(time) / running.len() as f64).min(each) * 0.02;
            for index in running {
                got[index] += share;
                bytes += share;
                if got[index] >= size {
                    done[index] = time;
                }
            }
        }
        done.truncate(30);
        done
    }

    /// Time during which a film of four-second pieces stands still.
    fn stopped(done: &[f64]) -> f64 {
        let mut clock = done[0];
        let mut stopped = 0.0;
        for at in done {
            if *at > clock {
                stopped += at - clock;
                clock = *at;
            }
            clock += 4.0;
        }
        stopped
    }

    #[test]
    fn a_connection_that_falls_gives_the_next_picture_first() {
        let falls = |time: f64| if time < 5.0 { 1_500_000.0 } else { 600_000.0 };
        let (before, now) = (load(2e6, falls, 1e9, false), load(2e6, falls, 1e9, true));
        assert!(stopped(&now) <= stopped(&before), "{} {}", stopped(&now), stopped(&before));
        // The piece that is waited for when it falls comes much earlier.
        let late = |done: &[f64]| done.iter().copied().find(|at| *at > 6.0).unwrap();
        assert!(late(&now) < late(&before) - 2.0, "{} {}", late(&now), late(&before));
    }

    #[test]
    fn a_host_that_slows_each_connection_keeps_several() {
        let (before, now) = (load(2e6, |_| 1e9, 300_000.0, false), load(2e6, |_| 1e9, 300_000.0, true));
        assert!(now[29] < before[29] * 1.25, "{} {}", now[29], before[29]);
    }

    #[test]
    fn nothing_is_held_back_on_a_fast_connection() {
        let mut order = Order::default();
        let began = Instant::now();
        for step in 0..500_u64 {
            // A piece every 200 ms.
            let now = began + Duration::from_millis(step * 20);
            assert_eq!(order.follow(now, Some(step as usize / 10), 3, step * 100_000), ALL);
        }
    }

    #[test]
    fn nobody_waits_for_ever() {
        let mut order = Order::default();
        let began = Instant::now();
        let at = |ms: u64| began + Duration::from_millis(ms);
        let mut first = ALL;
        for step in 0..100 {
            first = order.follow(at(step * 50), Some(3), 3, step * 1000);
        }
        assert_eq!(first, 3);
        // mpv has enough, is paused, or has left.
        order.follow(at(5050), None, 3, 0);
        assert_eq!(order.follow(at(5600), None, 3, 0), ALL);
        // And without another piece there is nothing to compare.
        let mut order = Order::default();
        for step in 0..100 {
            assert_eq!(order.follow(at(step * 50), Some(0), 0, step), ALL);
        }
    }
}
