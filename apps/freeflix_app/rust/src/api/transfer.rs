//! The history in a file, to carry it from a phone to a computer. It never
//! holds the AniList token nor anything that opens an account.

use std::collections::HashSet;

use anyhow::{bail, Result};
use serde_json::{json, Map, Value};

use super::state::{load_progress, progress_lock, save_progress};

const KIND: &str = "freeflix-history";
const LARGEST: usize = 30 << 20;
/// Tables where both sides are put together, entry by entry.
const TABLES: [&str; 5] =
    ["history", "followed_series", "episode_positions", "episode_durations", "anilist_mappings"];
const LISTS: [&str; 2] = ["watched_episodes", "watch_events"];

/// Text of the file.
pub fn export_history() -> String {
    export(&load_progress())
}

/// Put the history of the file and the one of this device together. Returns
/// the number of titles that are new here or were watched further there.
pub fn import_history(text: String) -> Result<u32> {
    if text.len() > LARGEST {
        bail!("ce fichier est trop gros pour un historique");
    }
    let _guard = progress_lock();
    let mut progress = load_progress();
    let changed = merge(&mut progress, &text)?;
    save_progress(&progress)?;
    Ok(changed)
}

fn export(progress: &Value) -> String {
    let data: Map<String, Value> = TABLES
        .iter()
        .chain(&LISTS)
        .chain(&["last_watched_global"])
        .filter_map(|key| Some((key.to_string(), progress.get(*key)?.clone())))
        .collect();
    json!({ "kind": KIND, "version": 1, "data": data }).to_string()
}

fn merge(progress: &mut Value, text: &str) -> Result<u32> {
    let file: Value = serde_json::from_str(text).unwrap_or(Value::Null);
    if file["kind"] != KIND || !file["data"].is_object() {
        bail!("ce fichier n’est pas un historique FreeFlix");
    }
    let Some(own) = progress.as_object_mut() else {
        bail!("historique illisible");
    };
    let mut changed = 0;
    for table in TABLES {
        let Some(theirs) = file["data"][table].as_object() else {
            continue;
        };
        let ours = own.entry(table).or_insert_with(|| json!({}));
        let Some(ours) = ours.as_object_mut() else {
            continue;
        };
        for (key, their) in theirs {
            let sound = match table {
                "history" | "followed_series" => their.is_object(),
                _ => their.is_number(),
            };
            let better = match ours.get(key) {
                None => true,
                Some(our) => match table {
                    "history" => date(their) > date(our),
                    // The furthest place in the episode.
                    "episode_positions" => their.as_f64() > our.as_f64(),
                    _ => false,
                },
            };
            if sound && better {
                ours.insert(key.clone(), their.clone());
                changed += u32::from(table == "history");
            }
        }
    }
    for list in LISTS {
        let Some(theirs) = file["data"][list].as_array() else {
            continue;
        };
        let ours = own.entry(list).or_insert_with(|| json!([]));
        let Some(ours) = ours.as_array_mut() else {
            continue;
        };
        let mut known: HashSet<String> = ours.iter().map(Value::to_string).collect();
        let fits = |value: &Value| match list {
            "watch_events" => value["ts"].is_string() && value["series"].is_string(),
            _ => value.is_string(),
        };
        ours.extend(theirs.iter().filter(|one| fits(one) && known.insert(one.to_string())).cloned());
        if list == "watch_events" {
            ours.sort_by(|a, b| a["ts"].as_str().cmp(&b["ts"].as_str()));
        }
    }
    let last = &file["data"]["last_watched_global"];
    if last.is_object() && date(last) > own.get("last_watched_global").map_or("", date) {
        own.insert("last_watched_global".to_string(), last.clone());
    }
    Ok(changed)
}

/// ISO dates compare as texts.
fn date(entry: &Value) -> &str {
    entry["last_watched"].as_str().unwrap_or("")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_file_holds_no_secret() {
        let progress = json!({"anilist_token": "secret", "cf_clearance": "secret",
            "history": {"a": {"last_watched": "2026-01-01"}}});
        let text = export(&progress);
        assert!(!text.contains("secret") && text.contains("2026-01-01"));
    }

    #[test]
    fn both_histories_are_put_together() {
        let phone = json!({
            "history": {"a": {"last_watched": "2026-03-02", "episode_title": "9"},
                        "b": {"last_watched": "2026-01-01", "episode_title": "1"},
                        "c": {"last_watched": "2026-01-05"}, "bad": 3},
            "episode_positions": {"x": 900.0, "y": 10.0, "z": "text"},
            "watched_episodes": ["e1", "e2"],
            "watch_events": [{"ts": "2026-01-01", "series": "A"}, {"ts": "2026-03-02", "series": "A"}],
            "last_watched_global": {"last_watched": "2026-03-02"}
        });
        let mut computer = json!({
            "anilist_token": "mine",
            "history": {"a": {"last_watched": "2026-02-01", "episode_title": "7"},
                        "b": {"last_watched": "2026-02-01", "episode_title": "4"}},
            "episode_positions": {"x": 300.0, "y": 50.0},
            "watched_episodes": ["e2", "e3"],
            "watch_events": [{"ts": "2026-02-01", "series": "B"}, {"ts": "2026-01-01", "series": "A"}],
            "last_watched_global": {"last_watched": "2026-02-01"}
        });
        let file = export(&phone);
        assert_eq!(merge(&mut computer, &file).unwrap(), 2);
        assert_eq!(computer["history"]["a"]["episode_title"], "9");
        assert_eq!(computer["history"]["b"]["episode_title"], "4");
        assert!(computer["history"]["c"].is_object() && computer["history"]["bad"].is_null());
        assert_eq!(computer["episode_positions"], json!({"x": 900.0, "y": 50.0}));
        assert_eq!(computer["watched_episodes"], json!(["e2", "e3", "e1"]));
        let days: Vec<&str> = computer["watch_events"]
            .as_array()
            .unwrap()
            .iter()
            .map(|event| event["ts"].as_str().unwrap())
            .collect();
        assert_eq!(days, ["2026-01-01", "2026-02-01", "2026-03-02"]);
        assert_eq!(computer["last_watched_global"]["last_watched"], "2026-03-02");
        assert_eq!(computer["anilist_token"], "mine");
        // A second time changes nothing.
        let before = computer.clone();
        assert_eq!(merge(&mut computer, &file).unwrap(), 0);
        assert_eq!(computer, before);
        assert!(merge(&mut computer, "{}").is_err());
        assert!(merge(&mut computer, "pas du json").is_err());
    }
}
