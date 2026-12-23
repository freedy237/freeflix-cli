//! Copies of the history: one file must not hold years of memories alone.

use std::fs;
use std::path::{Path, PathBuf};

use serde_json::Value;

const KEPT: usize = 7;

fn read(path: &Path) -> Option<Value> {
    serde_json::from_str::<Value>(&fs::read_to_string(path).ok()?)
        .ok()
        .filter(Value::is_object)
}

/// From the oldest to the newest.
fn copies(folder: &Path) -> Vec<PathBuf> {
    let mut all: Vec<PathBuf> = fs::read_dir(folder)
        .map(|entries| entries.flatten().map(|entry| entry.path()).collect())
        .unwrap_or_default();
    all.retain(|path| path.extension().is_some_and(|extension| extension == "json"));
    all.sort();
    all
}

/// One copy a day, of a readable file only.
pub(crate) fn keep(file: &Path, folder: &Path, day: &str) {
    let copy = folder.join(format!("progress-{day}.json"));
    if copy.exists() || read(file).is_none() || fs::create_dir_all(folder).is_err() {
        return;
    }
    if fs::copy(file, &copy).is_err() {
        let _ = fs::remove_file(copy);
        return;
    }
    let all = copies(folder);
    for old in all.iter().take(all.len().saturating_sub(KEPT)) {
        let _ = fs::remove_file(old);
    }
}

/// The last good copy, when the file itself cannot be read any more. The
/// damaged one is put aside, not lost.
pub(crate) fn rescue(file: &Path, folder: &Path) -> Option<Value> {
    let found = copies(folder).iter().rev().find_map(|copy| read(copy))?;
    let _ = fs::copy(file, file.with_extension("damaged"));
    Some(found)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_damaged_history_comes_back() {
        let root = std::env::temp_dir().join(format!("freeflix-backup-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        fs::create_dir_all(&root).unwrap();
        let (file, folder) = (root.join("progress.json"), root.join("copies"));
        fs::write(&file, r#"{"history": 1}"#).unwrap();
        for day in 10..20 {
            keep(&file, &folder, &format!("2026-12-{day}"));
        }
        assert_eq!(copies(&folder).len(), KEPT);
        fs::write(&file, r#"{"histo"#).unwrap();
        keep(&file, &folder, "2026-12-20");
        assert_eq!(copies(&folder).len(), KEPT, "a damaged file is never copied");
        assert_eq!(rescue(&file, &folder).unwrap()["history"], 1);
        assert!(root.join("progress.damaged").exists());
        fs::remove_dir_all(root).unwrap();
    }
}
