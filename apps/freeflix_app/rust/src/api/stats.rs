//! Viewing statistics shared with the FreeFlix terminal.
//!
//! The terminal appends one event per played episode to `watch_events` in
//! `AutoFlixCLI/progress.json` and derives its dashboard from that list. The
//! app reads and writes the same file so statistics stay in sync with the TUI.

use std::collections::{BTreeMap, HashSet};

use anyhow::{anyhow, Result};
use chrono::{DateTime, Duration, Local, NaiveDate, NaiveDateTime};
use serde_json::{json, Value};

use crate::api::state::{load_progress, progress_lock, save_progress};

const WATCH_EVENTS_KEY: &str = "watch_events";
const MAX_WATCH_EVENTS: usize = 5000;


#[derive(Clone, Debug)]
pub struct StatEntry {
    pub label: String,
    pub count: u32,
}

#[derive(Clone, Debug)]
pub struct DayStat {
    pub day: String,
    pub count: u32,
}

#[derive(Clone, Debug)]
pub struct WatchStats {
    pub total: u32,
    pub today: u32,
    pub this_week: u32,
    pub this_month: u32,
    pub streak: u32,
    /// Time spent watching, from what is known of each video.
    pub minutes: u32,
    pub by_provider: Vec<StatEntry>,
    pub by_genre: Vec<StatEntry>,
    pub by_day: Vec<DayStat>,
    pub top_series: Vec<StatEntry>,
}

fn parse_event_date(value: &str) -> Option<NaiveDate> {
    if let Ok(parsed) = DateTime::parse_from_rfc3339(value) {
        return Some(parsed.date_naive());
    }
    for format in [
        "%Y-%m-%dT%H:%M:%S%.f",
        "%Y-%m-%d %H:%M:%S%.f",
        "%Y-%m-%dT%H:%M:%S",
        "%Y-%m-%d %H:%M:%S",
    ] {
        if let Ok(parsed) = NaiveDateTime::parse_from_str(value, format) {
            return Some(parsed.date());
        }
    }
    NaiveDate::parse_from_str(value, "%Y-%m-%d").ok()
}

fn sorted_entries(counts: BTreeMap<String, u32>) -> Vec<StatEntry> {
    let mut entries: Vec<StatEntry> = counts
        .into_iter()
        .map(|(label, count)| StatEntry { label, count })
        .collect();
    entries.sort_by(|left, right| {
        right
            .count
            .cmp(&left.count)
            .then_with(|| left.label.cmp(&right.label))
    });
    entries
}

fn compute_stats(events: Option<&Value>, today: NaiveDate) -> WatchStats {
    let events = events
        .and_then(Value::as_array)
        .map(Vec::as_slice)
        .unwrap_or(&[]);

    let mut today_count = 0u32;
    let mut week_count = 0u32;
    let mut month_count = 0u32;
    let mut by_provider = BTreeMap::new();
    let mut by_genre = BTreeMap::new();
    let mut by_day = BTreeMap::new();
    let mut top_series = BTreeMap::new();
    let mut days_seen = HashSet::new();

    for event in events {
        let Some(date) = event
            .get("ts")
            .and_then(Value::as_str)
            .and_then(parse_event_date)
        else {
            continue;
        };

        days_seen.insert(date);
        let delta = (today - date).num_days();
        if delta == 0 {
            today_count += 1;
        }
        if delta < 7 {
            week_count += 1;
        }
        if delta < 30 {
            month_count += 1;
        }

        let provider = event.get("provider").and_then(Value::as_str).unwrap_or("?");
        *by_provider.entry(provider.to_string()).or_insert(0) += 1;

        if let Some(genres) = event.get("genres").and_then(Value::as_array) {
            for genre in genres {
                if let Some(genre) = genre.as_str() {
                    let genre = genre.trim();
                    if !genre.is_empty() {
                        *by_genre.entry(genre.to_string()).or_insert(0) += 1;
                    }
                }
            }
        }

        let series = event.get("series").and_then(Value::as_str).unwrap_or("?");
        *top_series.entry(series.to_string()).or_insert(0) += 1;

        *by_day
            .entry(date.format("%Y-%m-%d").to_string())
            .or_insert(0) += 1;
    }

    let mut streak = 0u32;
    let mut current = if days_seen.contains(&today) {
        today
    } else {
        today - Duration::days(1)
    };
    while days_seen.contains(&current) {
        streak += 1;
        current -= Duration::days(1);
    }

    WatchStats {
        total: events.len() as u32,
        today: today_count,
        this_week: week_count,
        this_month: month_count,
        streak,
        minutes: 0,
        by_provider: sorted_entries(by_provider),
        by_genre: sorted_entries(by_genre),
        by_day: by_day
            .into_iter()
            .map(|(day, count)| DayStat { day, count })
            .collect(),
        top_series: sorted_entries(top_series),
    }
}

/// Aggregate the shared `watch_events` journal exactly like the TUI dashboard.
pub fn stats() -> WatchStats {
    let progress = load_progress();
    WatchStats {
        minutes: minutes_watched(&progress),
        ..compute_stats(progress.get(WATCH_EVENTS_KEY), Local::now().date_naive())
    }
}

/// Whole videos for those that were finished, the place reached for others.
fn minutes_watched(progress: &Value) -> u32 {
    let places = progress["episode_positions"].as_object();
    let watched: HashSet<&str> = progress["watched_episodes"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
        .collect();
    let finished: f64 = progress["episode_durations"]
        .as_object()
        .into_iter()
        .flatten()
        .filter(|(key, _)| watched.contains(key.as_str()))
        .filter_map(|(_, length)| length.as_f64())
        .sum();
    let started: f64 = places
        .into_iter()
        .flatten()
        .filter(|(key, _)| !watched.contains(key.as_str()))
        .filter_map(|(_, place)| place.as_f64())
        .sum();
    ((finished + started) / 60.0).round() as u32
}

/// Append one viewing event to the journal shared with the terminal.
///
/// Every other key of `progress.json` is preserved. Like the TUI, the log is
/// bounded to the 5000 most recent events and the file is replaced atomically.
pub fn record_watch(provider: String, series_title: String, genres: Vec<String>) -> Result<()> {
    let _guard = progress_lock();
    let mut progress = load_progress();
    let object = progress
        .as_object_mut()
        .ok_or_else(|| anyhow!("progress.json n'est pas un objet"))?;

    let events = object
        .entry(WATCH_EVENTS_KEY.to_string())
        .or_insert_with(|| Value::Array(Vec::new()));
    if !events.is_array() {
        *events = Value::Array(Vec::new());
    }
    let events = events
        .as_array_mut()
        .ok_or_else(|| anyhow!("watch_events n'est pas une liste"))?;

    events.push(json!({
        "ts": Local::now().format("%Y-%m-%dT%H:%M:%S%.6f").to_string(),
        "provider": provider,
        "series": series_title,
        "genres": genres,
    }));

    if events.len() > MAX_WATCH_EVENTS {
        let excess = events.len() - MAX_WATCH_EVENTS;
        events.drain(0..excess);
    }

    save_progress(&progress)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Mutex;
    use std::fs;
    use std::path::Path;

    static TEST_LOCK: Mutex<()> = Mutex::new(());

    #[test]
    fn the_time_spent_counts_each_video_once() {
        let progress = json!({
            "watched_episodes": ["a", "without-length"],
            "episode_durations": {"a": 1200.0, "b": 2400.0},
            "episode_positions": {"a": 60.0, "b": 600.0}
        });
        assert_eq!(minutes_watched(&progress), 30);
        assert_eq!(minutes_watched(&json!({})), 0);
    }

    #[test]
    fn stats_follow_the_terminal_rules() {
        let today = NaiveDate::from_ymd_opt(2026, 12, 20).expect("date");
        let events = json!([
            {
                "ts": "2026-12-20T10:00:00.000000",
                "provider": "Anime-Sama",
                "series": "A",
                "genres": ["Action", " Fantasy "],
            },
            {
                "ts": "2026-12-19T10:00:00",
                "provider": "Coflix",
                "series": "B",
                "genres": ["Action"],
            },
            {
                "ts": "2026-12-14T10:00:00",
                "provider": "Anime-Sama",
                "series": "A",
                "genres": [],
            },
            {
                "ts": "2026-12-13T10:00:00",
                "provider": "Coflix",
                "series": "B",
                "genres": [],
            },
            {
                "ts": "2026-11-21T10:00:00",
                "provider": "Coflix",
                "series": "B",
                "genres": ["Drama"],
            },
            {
                "ts": "2026-11-20T10:00:00",
                "provider": "Coflix",
                "series": "B",
                "genres": [],
            },
            {
                "ts": "not-a-date",
                "provider": "Other",
                "series": "Ignored",
                "genres": [],
            },
        ]);

        let result = compute_stats(Some(&events), today);

        // Like the TUI, total counts malformed rows; the breakdowns skip them.
        assert_eq!(result.total, 7);
        assert_eq!(result.today, 1);
        assert_eq!(result.this_week, 3);
        assert_eq!(result.this_month, 5);
        assert_eq!(result.streak, 2);

        assert_eq!(result.by_provider[0].label, "Coflix");
        assert_eq!(result.by_provider[0].count, 4);
        assert_eq!(result.by_provider[1].label, "Anime-Sama");
        assert_eq!(result.by_provider[1].count, 2);

        assert_eq!(result.by_genre[0].label, "Action");
        assert_eq!(result.by_genre[0].count, 2);
        assert!(result
            .by_genre
            .iter()
            .any(|entry| entry.label == "Fantasy" && entry.count == 1));

        assert_eq!(result.top_series[0].label, "B");
        assert_eq!(result.top_series[0].count, 4);

        assert_eq!(result.by_day.len(), 6);
        assert_eq!(result.by_day.first().expect("first day").day, "2026-11-20");
        assert_eq!(result.by_day.last().expect("last day").day, "2026-12-20");

        let broken = compute_stats(Some(&json!({"not": "a list"})), today);
        assert_eq!(broken.total, 0);
    }

    #[test]
    fn record_watch_preserves_other_keys_and_caps_events() {
        let _guard = TEST_LOCK.lock().expect("test lock");
        let dir =
            std::env::temp_dir().join(format!("freeflix-stats-{}-record", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).expect("temp dir");

        let previous = std::env::var("FREEFLIX_STATE_DIR").ok();
        std::env::set_var("FREEFLIX_STATE_DIR", &dir);

        let old_events: Vec<Value> = (0..MAX_WATCH_EVENTS)
            .map(|index| {
                json!({
                    "ts": "2026-01-01T00:00:00",
                    "provider": "Coflix",
                    "series": format!("Old {index}"),
                    "genres": [],
                })
            })
            .collect();
        let seed = json!({
            "anime_language": "fr",
            "history": {
                "Coflix|Show": {
                    "provider": "Coflix",
                    "series_title": "Show",
                }
            },
            "watch_events": old_events,
            "nested": {"keep": true},
        });
        let progress_path = dir.join("progress.json");
        fs::write(
            &progress_path,
            serde_json::to_string_pretty(&seed).expect("seed json"),
        )
        .expect("write seed");

        record_watch(
            "Anime-Sama".to_string(),
            "Nouvelle série".to_string(),
            vec!["Action".to_string()],
        )
        .expect("record watch");

        let loaded: Value =
            serde_json::from_str(&fs::read_to_string(&progress_path).expect("read progress"))
                .expect("parse progress");
        assert_eq!(loaded["anime_language"], "fr");
        assert_eq!(loaded["history"]["Coflix|Show"]["series_title"], "Show");
        assert_eq!(loaded["nested"]["keep"], true);

        let events = loaded["watch_events"].as_array().expect("events array");
        assert_eq!(events.len(), MAX_WATCH_EVENTS);
        assert_eq!(events.first().expect("first")["series"], "Old 1");
        let last = events.last().expect("last");
        assert_eq!(last["provider"], "Anime-Sama");
        assert_eq!(last["series"], "Nouvelle série");
        assert_eq!(last["genres"][0], "Action");
        assert!(last["ts"].as_str().is_some_and(|ts| !ts.is_empty()));
        assert!(!Path::new(&dir).join("progress.json.tmp").exists());

        let computed = stats();
        assert_eq!(computed.total, MAX_WATCH_EVENTS as u32);
        assert!(computed
            .by_provider
            .iter()
            .any(|entry| entry.label == "Anime-Sama" && entry.count == 1));

        match previous {
            Some(value) => std::env::set_var("FREEFLIX_STATE_DIR", value),
            None => std::env::remove_var("FREEFLIX_STATE_DIR"),
        }
        let _ = fs::remove_dir_all(&dir);
    }
}
