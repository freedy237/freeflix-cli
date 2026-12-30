//! Shared watch state with the FreeFlix terminal.
//!
//! The terminal stores history, resume positions and watching keys in
//! `AutoFlixCLI/progress.json`. The app reads and updates that same file so a
//! film started in the GUI can be resumed in the terminal and vice versa.

use std::fs;
use std::path::{Path, PathBuf};

use anyhow::{anyhow, bail, Result};
use chrono::Local;
use md5::{Digest, Md5};
use serde_json::{json, Value};

const SUPPORTED_SOURCES: &[&str] = &[
    "Anime-Sama",
    "French-Stream",
    "Coflix",
    "HiAnime",
    "French-Manga",
    "GoldenMS",
];

#[derive(Clone, Debug)]
pub struct HistoryEntry {
    pub source: String,
    pub series_title: String,
    pub season_title: String,
    pub episode_title: String,
    pub series_url: String,
    pub season_url: String,
    pub episode_url: String,
    pub image: String,
    pub last_watched: String,
    pub position: f64,
    pub duration: f64,
    pub watched: bool,
}

#[derive(Clone, Debug)]
pub struct ResumeInfo {
    pub position: f64,
    pub duration: f64,
    pub watched: bool,
}

#[derive(Clone, Debug)]
pub struct FollowedSeries {
    pub source: String,
    pub title: String,
    pub series_url: String,
    pub season_url: String,
    pub image: String,
    pub last_season: String,
    pub last_episode_title: String,
    pub last_episode_number: i32,
    pub added_at: String,
    /// "movie" for a film kept for later, empty for a series.
    pub kind: String,
}

#[derive(Clone, Debug)]
pub struct AppSettings {
    /// "fr" or "en": language used to filter subtitles, like the TUI.
    pub anime_language: String,
    /// "auto" or a height in px ("1080", "720"…).
    pub download_quality: String,
    /// ClearKey AES-128 value, stored only on this device. Empty when unset.
    pub clear_key: String,
}

#[derive(Clone, Debug)]
pub struct PlaybackProgress {
    pub provider: String,
    pub series_title: String,
    pub season_title: String,
    pub episode_title: String,
    pub series_url: String,
    pub season_url: String,
    pub episode_url: String,
    pub image: String,
    pub position: f64,
    pub duration: f64,
}

pub(crate) fn state_dir() -> Result<PathBuf> {
    let directory = resolve_state_dir(std::env::consts::OS, |name| {
        std::env::var(name).ok().filter(|value| !value.trim().is_empty())
    })
    .ok_or_else(|| anyhow!("dossier personnel introuvable"))?;
    // Several small files are written there on their own.
    let _ = fs::create_dir_all(&directory);
    Ok(directory)
}

/// The folder of the terminal version, which differs on each system.
fn resolve_state_dir(system: &str, get: impl Fn(&str) -> Option<String>) -> Option<PathBuf> {
    if let Some(directory) = get("FREEFLIX_STATE_DIR") {
        return Some(PathBuf::from(directory));
    }
    match system {
        // There is no HOME on Windows.
        "windows" => {
            let local = get("LOCALAPPDATA").map(PathBuf::from).or_else(|| {
                Some(Path::new(&get("USERPROFILE")?).join("AppData").join("Local"))
            })?;
            Some(local.join("PaulExplorer").join("AutoFlixCLI"))
        }
        "macos" => Some(Path::new(&get("HOME")?).join("Library/Application Support/AutoFlixCLI")),
        _ => match get("XDG_DATA_HOME") {
            Some(directory) => Some(Path::new(&directory).join("AutoFlixCLI")),
            None => Some(Path::new(&get("HOME")?).join(".local/share/AutoFlixCLI")),
        },
    }
}

fn progress_path() -> Result<PathBuf> {
    Ok(state_dir()?.join("progress.json"))
}

/// Held around every read-modify-write of `progress.json`: the player saves the
/// position and the statistics at the same moment, and one would erase the other.
pub(crate) fn progress_lock() -> ProgressLock {
    static LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());
    let own = LOCK.lock().unwrap_or_else(|error| error.into_inner());
    ProgressLock { _shared: shared_lock(), _own: own }
}

/// The file first, then this program: fields are released in this order.
#[flutter_rust_bridge::frb(ignore)]
pub(crate) struct ProgressLock {
    _shared: Option<fs::File>,
    _own: std::sync::MutexGuard<'static, ()>,
}

/// The terminal version writes the same file. It holds this for an instant;
/// frozen, it must not block the application for ever.
fn shared_lock() -> Option<fs::File> {
    use fs4::fs_std::FileExt;
    let folder = progress_path().ok()?.parent()?.to_path_buf();
    fs::create_dir_all(&folder).ok()?;
    let file = fs::OpenOptions::new()
        .create(true)
        .truncate(false)
        .read(true)
        .write(true)
        .open(folder.join("progress.lock"))
        .ok()?;
    for _ in 0..100 {
        if file.try_lock_exclusive().is_ok_and(|locked| locked) {
            return Some(file);
        }
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
    None
}

const CLEAR_KEY_ENV: &str = "FREEFLIX_CLEAR_KEY";

/// ClearKey entered in the app settings, or from the environment / a local
/// `.env` file when no key is stored. Never part of the source tree.
pub(crate) fn active_clear_key() -> String {
    let progress = load_progress();
    let saved = progress
        .get("clear_key")
        .and_then(Value::as_str)
        .map(crate::reezn_live::parse_clear_key)
        .unwrap_or_default();
    if !saved.is_empty() {
        return saved;
    }
    if let Ok(raw) = std::env::var(CLEAR_KEY_ENV) {
        let key = crate::reezn_live::parse_clear_key(&raw);
        if !key.is_empty() {
            return key;
        }
    }
    dotenv_clear_key().unwrap_or_default()
}

fn dotenv_clear_key() -> Option<String> {
    let mut candidates = vec![PathBuf::from(".env")];
    if let Ok(directory) = state_dir() {
        candidates.push(directory.join(".env"));
    }
    if let Ok(executable) = std::env::current_exe() {
        if let Some(directory) = executable.parent() {
            candidates.push(directory.join(".env"));
        }
    }
    for path in candidates {
        let Ok(text) = fs::read_to_string(path) else {
            continue;
        };
        for line in text.lines() {
            let line = line.trim();
            if line.is_empty() || line.starts_with('#') {
                continue;
            }
            let line = line.strip_prefix("export ").unwrap_or(line).trim();
            let Some((name, value)) = line.split_once('=') else {
                continue;
            };
            if name.trim() != CLEAR_KEY_ENV {
                continue;
            }
            let value = value.trim().trim_matches(['"', '\'']);
            let key = crate::reezn_live::parse_clear_key(value);
            if !key.is_empty() {
                return Some(key);
            }
        }
    }
    None
}

pub(crate) fn load_progress() -> Value {
    let Ok(path) = progress_path() else {
        return json!({});
    };
    let Ok(text) = fs::read_to_string(&path) else {
        return json!({});
    };
    match serde_json::from_str::<Value>(&text) {
        Ok(progress) if progress.is_object() => progress,
        // Starting again from nothing would erase everything at the next save.
        _ => backup_folder()
            .and_then(|folder| crate::backup::rescue(&path, &folder))
            .unwrap_or_else(|| json!({})),
    }
}

fn backup_folder() -> Option<PathBuf> {
    Some(state_dir().ok()?.join("backups"))
}

/// One copy of the history a day, for seven days.
pub fn back_up_history() {
    let _guard = progress_lock();
    if let (Ok(path), Some(folder)) = (progress_path(), backup_folder()) {
        let day = chrono::Local::now().format("%Y-%m-%d").to_string();
        crate::backup::keep(&path, &folder, &day);
    }
}

pub(crate) fn save_progress(value: &Value) -> Result<()> {
    let path = progress_path()?;
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    let tmp = path.with_extension("json.tmp");
    fs::write(&tmp, serde_json::to_string_pretty(value)?)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = fs::set_permissions(&tmp, fs::Permissions::from_mode(0o600));
    }
    fs::rename(&tmp, &path)?;
    Ok(())
}

/// Synthetic URLs (IMDb, TMDB, YTS, Nyaa) have no address of their own.
fn origin(source: &str) -> Option<String> {
    Some(super::remote::address(source)).filter(|address| !address.is_empty())
}

fn absolute_url(source: &str, value: &str) -> String {
    let value = value.trim();
    // Some entries hold two addresses in a row: the last one is right.
    let value = &value[value.rfind("http").filter(|start| *start > 0).unwrap_or(0)..];
    if value.is_empty() || value.starts_with("http://") || value.starts_with("https://") {
        return current_address(source, value);
    }
    match origin(source) {
        Some(base) => format!("{}/{}", base.trim_end_matches('/'), value.trim_start_matches('/')),
        None => value.to_string(),
    }
}

/// These sites move from one address to the next, and the old one only shows
/// a notice. The path stays the same.
pub(crate) fn current_address(source: &str, value: &str) -> String {
    let brand = match source {
        "Anime-Sama" => "anime-sama.",
        "HiAnime" => "hianime.",
        "Coflix" => "coflix.",
        // French-Stream looks for a working mirror by itself.
        _ => return value.to_string(),
    };
    let base = match source {
        "Anime-Sama" => super::media::anime_origin(),
        _ => origin(source).unwrap_or_default(),
    };
    // The terminal version keeps only the end of some addresses.
    if value.starts_with('/') && !value.starts_with("//") && !base.is_empty() {
        return format!("{}{value}", base.trim_end_matches('/'));
    }
    let (Ok(old), Ok(new)) = (url::Url::parse(value), url::Url::parse(&base)) else {
        return value.to_string();
    };
    let host = old.host_str().unwrap_or("").trim_start_matches("www.").replace("animes-", "anime-");
    if !host.starts_with(brand) || old.host_str() == new.host_str() {
        return value.to_string();
    }
    format!("{}{}", base.trim_end_matches('/'), relative_url(value))
}

fn relative_url(value: &str) -> String {
    let value = value.trim();
    if !(value.starts_with("http://") || value.starts_with("https://")) {
        return value.to_string();
    }
    match url::Url::parse(value) {
        Ok(parsed) => {
            let mut relative = parsed.path().to_string();
            if let Some(query) = parsed.query() {
                relative.push('?');
                relative.push_str(query);
            }
            relative
        }
        Err(_) => value.to_string(),
    }
}

fn clean_season_title(series_title: &str, season_title: &str) -> String {
    let series = series_title.trim();
    let season = season_title.trim();
    if series.is_empty() {
        return season.to_string();
    }
    let cleaned = season.replacen(series, "", 1);
    let cleaned = cleaned.trim_matches(|c: char| c == ' ' || c == '-').trim();
    if cleaned.is_empty() {
        season.to_string()
    } else {
        cleaned.to_string()
    }
}

/// What follows `start`, counted in letters like the terminal: "İ" and "i̇" do
/// not take the same room.
fn after(text: &str, start: &str) -> String {
    let rest: String = text.chars().skip(start.chars().count()).collect();
    rest.trim_matches(|c: char| c == ' ' || c == '-').to_string()
}

fn clean_episode_title(series_title: &str, season_title: &str, episode_title: &str) -> String {
    let mut episode = episode_title.to_string();
    if !series_title.is_empty()
        && episode.to_lowercase().starts_with(&series_title.to_lowercase())
    {
        episode = after(&episode, series_title);
    }
    let season = clean_season_title(series_title, season_title);
    if !season.is_empty() && episode.to_lowercase().starts_with(&season.to_lowercase()) {
        episode = after(&episode, &season);
    }
    if episode.is_empty() {
        episode_title.to_string()
    } else {
        episode
    }
}

fn resume_key(series_title: &str, season_title: &str, episode_title: &str) -> String {
    let season = clean_season_title(series_title, season_title);
    let episode = clean_episode_title(series_title, season_title, episode_title);
    let title = format!("{series_title} - {season} - {episode}");
    let mut hasher = Md5::new();
    hasher.update(title.as_bytes());
    format!("{:x}", hasher.finalize())
}

fn number(map: Option<&Value>, key: &str) -> f64 {
    map.and_then(|map| map.get(key))
        .and_then(Value::as_f64)
        .unwrap_or(0.0)
}

fn watched_set(value: &Value) -> Vec<String> {
    value
        .get("watched_episodes")
        .and_then(Value::as_array)
        .map(|entries| {
            entries
                .iter()
                .filter_map(|entry| entry.as_str().map(str::to_string))
                .collect()
        })
        .unwrap_or_default()
}

/// History entries readable by the app, newest first. Only sources the app
/// currently knows are returned; the rest stay in the shared file for the TUI.
pub fn continue_watching(limit: u32) -> Vec<HistoryEntry> {
    let progress = load_progress();
    let positions = progress.get("episode_positions");
    let durations = progress.get("episode_durations");
    let watched = watched_set(&progress);
    let Some(history) = progress.get("history").and_then(Value::as_object) else {
        return Vec::new();
    };
    let mut entries = Vec::new();
    for entry in history.values() {
        let Some(provider) = entry.get("provider").and_then(Value::as_str) else {
            continue;
        };
        if !SUPPORTED_SOURCES.contains(&provider) {
            continue;
        }
        let series_title = entry.get("series_title").and_then(Value::as_str).unwrap_or("");
        let season_title = entry.get("season_title").and_then(Value::as_str).unwrap_or("");
        let episode_title = entry.get("episode_title").and_then(Value::as_str).unwrap_or("");
        if series_title.is_empty() {
            continue;
        }
        let key = resume_key(series_title, season_title, episode_title);
        entries.push(HistoryEntry {
            source: provider.to_string(),
            series_title: series_title.to_string(),
            season_title: season_title.to_string(),
            episode_title: episode_title.to_string(),
            series_url: absolute_url(provider, entry.get("series_url").and_then(Value::as_str).unwrap_or("")),
            season_url: absolute_url(provider, entry.get("season_url").and_then(Value::as_str).unwrap_or("")),
            episode_url: absolute_url(provider, entry.get("episode_url").and_then(Value::as_str).unwrap_or("")),
            image: entry.get("logo_url").and_then(Value::as_str).unwrap_or("").to_string(),
            last_watched: entry.get("last_watched").and_then(Value::as_str).unwrap_or("").to_string(),
            position: number(positions, &key),
            duration: number(durations, &key),
            watched: watched.iter().any(|item| item == &key),
        });
    }
    entries.sort_by(|left, right| right.last_watched.cmp(&left.last_watched));
    entries.truncate(limit as usize);
    entries
}

pub fn followed_series() -> Vec<FollowedSeries> {
    let progress = load_progress();
    let Some(followed) = progress.get("followed_series").and_then(Value::as_object) else {
        return Vec::new();
    };
    let mut entries = Vec::new();
    for entry in followed.values() {
        let Some(provider) = entry.get("provider").and_then(Value::as_str) else {
            continue;
        };
        if !SUPPORTED_SOURCES.contains(&provider) {
            continue;
        }
        let title = entry.get("title").and_then(Value::as_str).unwrap_or("");
        if title.is_empty() {
            continue;
        }
        entries.push(FollowedSeries {
            source: provider.to_string(),
            title: title.to_string(),
            series_url: absolute_url(provider, entry.get("series_url").and_then(Value::as_str).unwrap_or("")),
            season_url: absolute_url(provider, entry.get("season_url").and_then(Value::as_str).unwrap_or("")),
            image: entry.get("logo_url").and_then(Value::as_str).unwrap_or("").to_string(),
            last_season: entry.get("last_season").and_then(Value::as_str).unwrap_or("").to_string(),
            last_episode_title: entry.get("last_episode_title").and_then(Value::as_str).unwrap_or("").to_string(),
            last_episode_number: entry.get("last_episode_num").and_then(Value::as_i64).unwrap_or(0) as i32,
            added_at: entry.get("added_at").and_then(Value::as_str).unwrap_or("").to_string(),
            kind: entry.get("kind").and_then(Value::as_str).unwrap_or("").to_string(),
        });
    }
    entries.sort_by(|left, right| right.added_at.cmp(&left.added_at));
    entries
}

/// True when the app/terminal already follows this series.
pub fn is_followed(provider: String, series_title: String) -> bool {
    let progress = load_progress();
    let key = format!("{provider}|{series_title}");
    progress
        .get("followed_series")
        .and_then(Value::as_object)
        .map(|followed| followed.contains_key(&key))
        .unwrap_or(false)
}

/// Follow or unfollow a series, preserving the terminal's baseline when it
/// already exists. URLs are stored relative, like the TUI.
pub fn set_followed(
    provider: String,
    series_title: String,
    series_url: String,
    season_url: String,
    image: String,
    kind: String,
    followed: bool,
) -> Result<()> {
    if provider.trim().is_empty() || series_title.trim().is_empty() {
        return Ok(());
    }
    let _guard = progress_lock();
    let mut progress = load_progress();
    let object = progress
        .as_object_mut()
        .ok_or_else(|| anyhow!("progress.json n'est pas un objet"))?;
    if !object.contains_key("followed_series") {
        object.insert("followed_series".to_string(), json!({}));
    }
    let series = object
        .get_mut("followed_series")
        .and_then(Value::as_object_mut)
        .ok_or_else(|| anyhow!("followed_series n'est pas un objet"))?;
    let key = format!("{provider}|{series_title}");
    let key_of = key.clone();
    if followed {
        let existing = series.get(&key).and_then(Value::as_object).cloned();
        let now = Local::now().format("%Y-%m-%dT%H:%M:%S%.6f").to_string();
        let last_season = existing
            .as_ref()
            .and_then(|item| item.get("last_season"))
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string();
        let last_episode_title = existing
            .as_ref()
            .and_then(|item| item.get("last_episode_title"))
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string();
        let last_episode_num = existing
            .as_ref()
            .and_then(|item| item.get("last_episode_num"))
            .and_then(Value::as_i64)
            .unwrap_or(0);
        let added_at = existing
            .as_ref()
            .and_then(|item| item.get("added_at"))
            .and_then(Value::as_str)
            .map(str::to_string)
            .unwrap_or(now);
        let logo = existing
            .as_ref()
            .and_then(|item| item.get("logo_url"))
            .and_then(Value::as_str)
            .filter(|value| !value.is_empty())
            .map(str::to_string)
            .unwrap_or(image);
        series.insert(
            key,
            json!({
                "provider": provider,
                "title": series_title,
                "series_url": relative_url(&series_url),
                "season_url": relative_url(&season_url),
                "logo_url": logo,
                "last_season": last_season,
                "last_episode_num": last_episode_num,
                "last_episode_title": last_episode_title,
                "added_at": added_at,
            }),
        );
        if kind == "movie" {
            if let Some(entry) = series.get_mut(&key_of) {
                entry["kind"] = json!(kind);
            }
        }
    } else {
        series.remove(&key);
    }
    save_progress(&progress)
}

pub fn search_history() -> Vec<String> {
    load_progress()
        .get("search_history")
        .and_then(Value::as_array)
        .map(|items| {
            items
                .iter()
                .filter_map(|item| item.as_str().map(str::to_string))
                .collect()
        })
        .unwrap_or_default()
}

pub fn remember_search(query: String) -> Result<()> {
    let query = query.trim();
    if query.is_empty() || query.eq_ignore_ascii_case("exit") {
        return Ok(());
    }
    let _guard = progress_lock();
    let mut progress = load_progress();
    let object = progress
        .as_object_mut()
        .ok_or_else(|| anyhow!("progress.json n'est pas un objet"))?;
    let mut history = search_history();
    history.retain(|item| !item.eq_ignore_ascii_case(query));
    history.insert(0, query.to_string());
    history.truncate(12);
    object.insert("search_history".to_string(), json!(history));
    save_progress(&progress)
}

/// Forget one search, or all of them when [query] is empty.
pub fn forget_search(query: String) -> Result<()> {
    let _guard = progress_lock();
    let mut progress = load_progress();
    let object = progress
        .as_object_mut()
        .ok_or_else(|| anyhow!("progress.json n'est pas un objet"))?;
    if let Some(all) = object.get_mut("search_history").and_then(Value::as_array_mut) {
        all.retain(|item| !query.is_empty() && item.as_str() != Some(query.as_str()));
    }
    save_progress(&progress)
}

/// Empty the history. What was watched, the list and the statistics stay.
pub fn clear_history() -> Result<()> {
    let _guard = progress_lock();
    // A mistake can be repaired: this copy is the one of the moment, that of
    // the day may be from this morning.
    if let (Ok(path), Some(folder)) = (progress_path(), backup_folder()) {
        let moment = Local::now().format("%Y-%m-%d-%H%M%S").to_string();
        crate::backup::keep(&path, &folder, &moment);
    }
    let mut progress = load_progress();
    let object = progress
        .as_object_mut()
        .ok_or_else(|| anyhow!("progress.json n'est pas un objet"))?;
    object.insert("history".to_string(), json!({}));
    object.insert("last_watched_global".to_string(), Value::Null);
    save_progress(&progress)
}

/// Mark episodes as watched or not, by hand.
pub fn set_watched(
    series_title: String,
    season_title: String,
    episode_titles: Vec<String>,
    watched: bool,
) -> Result<()> {
    let _guard = progress_lock();
    let mut progress = load_progress();
    let keys: Vec<String> = episode_titles
        .iter()
        .map(|episode| resume_key(&series_title, &season_title, episode))
        .collect();
    mark(&mut progress, &keys, watched)?;
    save_progress(&progress)
}

fn mark(progress: &mut Value, keys: &[String], watched: bool) -> Result<()> {
    let object = progress
        .as_object_mut()
        .ok_or_else(|| anyhow!("progress.json n'est pas un objet"))?;
    let all = object.entry("watched_episodes").or_insert_with(|| json!([]));
    if !all.is_array() {
        *all = json!([]);
    }
    if let Some(all) = all.as_array_mut() {
        all.retain(|item| !keys.iter().any(|key| item.as_str() == Some(key.as_str())));
        if watched {
            all.extend(keys.iter().map(|key| json!(key)));
        }
    }
    // Watched or started again: there is no place to go back to.
    if let Some(places) = object.get_mut("episode_positions").and_then(Value::as_object_mut) {
        for key in keys {
            places.remove(key);
        }
    }
    Ok(())
}

/// Remove one history row and clear last_watched_global if it points to it.
pub fn remove_history_entry(provider: String, series_title: String) -> Result<()> {
    let _guard = progress_lock();
    let mut progress = load_progress();
    let object = progress
        .as_object_mut()
        .ok_or_else(|| anyhow!("progress.json n'est pas un objet"))?;
    let removed = object
        .get_mut("history")
        .and_then(Value::as_object_mut)
        .and_then(|history| history.remove(&format!("{provider}|{series_title}")));
    if let Ok(mut last) = REMOVED.lock() {
        *last = removed.map(|entry| (format!("{provider}|{series_title}"), entry));
    }
    let clear_global = object
        .get("last_watched_global")
        .and_then(Value::as_object)
        .map(|entry| {
            entry.get("provider").and_then(Value::as_str) == Some(provider.as_str())
                && entry.get("series_title").and_then(Value::as_str)
                    == Some(series_title.as_str())
        })
        .unwrap_or(false);
    if clear_global {
        object.insert("last_watched_global".to_string(), Value::Null);
    }
    save_progress(&progress)
}

/// The last row removed, for the "Annuler" button.
static REMOVED: std::sync::Mutex<Option<(String, Value)>> = std::sync::Mutex::new(None);

/// Put the last removed row back.
pub fn restore_history_entry() -> Result<()> {
    let Some((key, entry)) = REMOVED.lock().ok().and_then(|mut last| last.take()) else {
        return Ok(());
    };
    let _guard = progress_lock();
    let mut progress = load_progress();
    let object = progress
        .as_object_mut()
        .ok_or_else(|| anyhow!("progress.json n'est pas un objet"))?;
    if let Some(history) = object
        .entry("history")
        .or_insert_with(|| json!({}))
        .as_object_mut()
    {
        history.entry(key).or_insert(entry);
    }
    save_progress(&progress)
}

pub fn app_settings() -> AppSettings {
    let progress = load_progress();
    let anime_language = progress
        .get("anime_language")
        .and_then(Value::as_str)
        .filter(|value| matches!(*value, "fr" | "en"))
        .unwrap_or("en")
        .to_string();
    let download_quality = progress
        .get("download_quality")
        .and_then(Value::as_str)
        .map(str::to_string)
        .unwrap_or_else(|| "auto".to_string());
    let clear_key = progress
        .get("clear_key")
        .and_then(Value::as_str)
        .map(crate::reezn_live::parse_clear_key)
        .unwrap_or_default();
    AppSettings {
        anime_language,
        download_quality,
        clear_key,
    }
}

pub fn save_app_settings(settings: AppSettings) -> Result<()> {
    let language = if settings.anime_language == "fr" {
        "fr"
    } else {
        "en"
    };
    let raw_quality = settings
        .download_quality
        .trim()
        .to_lowercase()
        .trim_end_matches('p')
        .to_string();
    let quality = if raw_quality == "auto" {
        "auto".to_string()
    } else if raw_quality
        .parse::<u32>()
        .map(|value| (144..=4320).contains(&value))
        .unwrap_or(false)
    {
        raw_quality
    } else {
        "auto".to_string()
    };
    let raw_clear_key = settings.clear_key.trim();
    let clear_key = if raw_clear_key.is_empty() {
        String::new()
    } else {
        let key = crate::reezn_live::parse_clear_key(raw_clear_key);
        if key.is_empty() {
            bail!("clé ClearKey invalide");
        }
        key
    };
    let _guard = progress_lock();
    let mut progress = load_progress();
    let object = progress
        .as_object_mut()
        .ok_or_else(|| anyhow!("progress.json n'est pas un objet"))?;
    object.insert("anime_language".to_string(), json!(language));
    object.insert("download_quality".to_string(), json!(quality));
    object.insert("clear_key".to_string(), json!(clear_key));
    save_progress(&progress)
}

pub fn episode_resume(
    provider: String,
    series_title: String,
    season_title: String,
    episode_title: String,
) -> ResumeInfo {
    // The place in an episode is the same whatever the source.
    let _ = provider;
    let progress = load_progress();
    let key = resume_key(&series_title, &season_title, &episode_title);
    ResumeInfo {
        position: number(progress.get("episode_positions"), &key),
        duration: number(progress.get("episode_durations"), &key),
        watched: watched_set(&progress).iter().any(|item| item == &key),
    }
}

/// Resume points of a whole season, in the order of `episode_titles`.
pub fn season_progress(
    series_title: String,
    season_title: String,
    episode_titles: Vec<String>,
) -> Vec<ResumeInfo> {
    let progress = load_progress();
    let watched = watched_set(&progress);
    episode_titles
        .iter()
        .map(|episode| {
            let key = resume_key(&series_title, &season_title, episode);
            ResumeInfo {
                position: number(progress.get("episode_positions"), &key),
                duration: number(progress.get("episode_durations"), &key),
                watched: watched.contains(&key),
            }
        })
        .collect()
}

/// Persist one playback position/history row, preserving every other key of
/// the terminal's progress file.
pub fn save_playback(state: PlaybackProgress) -> Result<()> {
    if state.provider.trim().is_empty() || state.series_title.trim().is_empty() {
        return Ok(());
    }
    let key = resume_key(
        &state.series_title,
        &state.season_title,
        &state.episode_title,
    );
    let _guard = progress_lock();
    let mut progress = load_progress();
    let object = progress
        .as_object_mut()
        .ok_or_else(|| anyhow!("progress.json n'est pas un objet"))?;

    let now = Local::now().format("%Y-%m-%dT%H:%M:%S%.6f").to_string();
    let history = object
        .entry("history")
        .or_insert_with(|| json!({}))
        .as_object_mut()
        .ok_or_else(|| anyhow!("history n'est pas un objet"))?;
    history.insert(
        format!("{}|{}", state.provider, state.series_title),
        json!({
            "provider": state.provider,
            "series_title": state.series_title,
            "season_title": state.season_title,
            "episode_title": state.episode_title,
            "series_url": relative_url(&state.series_url),
            "season_url": relative_url(&state.season_url),
            "episode_url": relative_url(&state.episode_url),
            "last_watched": now,
            "logo_url": if state.image.is_empty() { Value::Null } else { Value::String(state.image.clone()) },
        }),
    );
    object.insert(
        "last_watched_global".to_string(),
        json!({
            "provider": state.provider,
            "series_title": state.series_title,
            "season_title": state.season_title,
            "episode_title": state.episode_title,
            "series_url": relative_url(&state.series_url),
            "season_url": relative_url(&state.season_url),
            "episode_url": relative_url(&state.episode_url),
            "last_watched": now,
            "logo_url": if state.image.is_empty() { Value::Null } else { Value::String(state.image.clone()) },
        }),
    );

    for container in ["episode_positions", "episode_durations"] {
        if !object.contains_key(container) {
            object.insert(container.to_string(), json!({}));
        }
    }
    if !object.contains_key("watched_episodes") {
        object.insert("watched_episodes".to_string(), json!([]));
    }

    if state.duration > 0.0 {
        if let Some(durations) = object.get_mut("episode_durations").and_then(Value::as_object_mut) {
            durations.insert(key.clone(), json!(state.duration));
        }
    }
    let completed = state.duration > 0.0 && state.position / state.duration >= 0.95;
    if completed {
        if let Some(positions) = object.get_mut("episode_positions").and_then(Value::as_object_mut) {
            positions.remove(&key);
        }
        if let Some(watched) = object.get_mut("watched_episodes").and_then(Value::as_array_mut) {
            if !watched.iter().any(|item| item.as_str() == Some(key.as_str())) {
                watched.push(Value::String(key.clone()));
            }
        }
    } else if state.position > 30.0 {
        if let Some(positions) = object.get_mut("episode_positions").and_then(Value::as_object_mut) {
            positions.insert(key.clone(), json!(state.position));
        }
    } else if let Some(positions) = object.get_mut("episode_positions").and_then(Value::as_object_mut) {
        positions.remove(&key);
    }

    // Keep a followed series baseline in sync, exactly like the TUI.
    if let Some(followed) = object
        .get_mut("followed_series")
        .and_then(Value::as_object_mut)
        .and_then(|all| all.get_mut(&format!("{}|{}", state.provider, state.series_title)))
        .and_then(Value::as_object_mut)
    {
        followed.insert("last_season".to_string(), json!(state.season_title));
        followed.insert("last_episode_title".to_string(), json!(state.episode_title));
        let number = state
            .episode_title
            .split(|c: char| !c.is_ascii_digit())
            .filter(|part| !part.is_empty())
            .filter_map(|part| part.parse::<i64>().ok())
            .last()
            .unwrap_or(0);
        followed.insert("last_episode_num".to_string(), json!(number));
    }

    save_progress(&progress)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn old_addresses_lead_to_the_new_site() {
        let anime = |value: &str| absolute_url("Anime-Sama", value);
        let base = "https://anime-sama.tv/catalogue/psyren/";
        assert_eq!(anime("https://anime-sama.to/catalogue/psyren/"), base);
        assert_eq!(anime("https://animes-sama.fr/catalogue/psyren/"), base);
        assert_eq!(anime("/catalogue/psyren/"), base);
        assert_eq!(anime(base), base);
        // Somebody else's site is left alone.
        assert_eq!(anime("https://example.org/anime-sama.to"), "https://example.org/anime-sama.to");
        assert_eq!(
            absolute_url("French-Stream", "https://french-stream.onehttps://french-stream.one/1.html"),
            "https://french-stream.one/1.html"
        );
    }

    #[test]
    fn episodes_are_marked_by_hand() {
        let mut progress = json!({
            "watched_episodes": ["a", "b"],
            "episode_positions": {"c": 100.0, "d": 50.0}
        });
        mark(&mut progress, &["b".into(), "c".into()], true).unwrap();
        assert_eq!(progress["watched_episodes"], json!(["a", "b", "c"]));
        assert_eq!(progress["episode_positions"], json!({"d": 50.0}));
        mark(&mut progress, &["a".into(), "c".into()], false).unwrap();
        assert_eq!(progress["watched_episodes"], json!(["b"]));
        let mut empty = json!({});
        mark(&mut empty, &["x".into()], true).unwrap();
        assert_eq!(empty["watched_episodes"], json!(["x"]));
    }

    #[test]
    fn the_data_folder_of_each_system() {
        let folder = |system: &str, known: &[(&str, &str)]| {
            resolve_state_dir(system, |name| {
                known
                    .iter()
                    .find(|(key, _)| *key == name)
                    .map(|(_, value)| value.to_string())
            })
        };
        let home = [("HOME", "/h")];
        assert_eq!(folder("linux", &home), Some("/h/.local/share/AutoFlixCLI".into()));
        assert_eq!(
            folder("macos", &home),
            Some("/h/Library/Application Support/AutoFlixCLI".into())
        );
        // Neither HOME nor a panic on Windows.
        let windows = folder("windows", &[("USERPROFILE", "/u")]).unwrap();
        assert!(windows.starts_with("/u/AppData/Local") && windows.ends_with("AutoFlixCLI"));
        assert!(folder("windows", &[]).is_none());
        assert_eq!(folder("windows", &[("FREEFLIX_STATE_DIR", "/x")]), Some("/x".into()));
    }

    #[test]
    #[ignore]
    fn follow_roundtrip() {
        let dir = std::env::temp_dir().join("freeflix-follow-roundtrip");
        let _ = fs::remove_dir_all(&dir);
        std::env::set_var("FREEFLIX_STATE_DIR", &dir);
        assert!(!is_followed("Coflix".to_string(), "The Crown".to_string()));
        set_followed(
            "Coflix".to_string(),
            "The Crown".to_string(),
            "https://coflix.ac/serie/the-crown/".to_string(),
            "https://coflix.ac/serie/the-crown/".to_string(),
            "https://example.com/poster.jpg".to_string(),
            String::new(),
            true,
        )
        .expect("follow");
        assert!(is_followed("Coflix".to_string(), "The Crown".to_string()));
        let followed = followed_series();
        assert_eq!(followed.len(), 1);
        assert_eq!(followed[0].title, "The Crown");
        set_followed(
            "Coflix".to_string(),
            "The Crown".to_string(),
            String::new(),
            String::new(),
            String::new(),
            String::new(),
            false,
        )
        .expect("unfollow");
        assert!(!is_followed("Coflix".to_string(), "The Crown".to_string()));
    }

    #[test]
    #[ignore]
    fn settings_roundtrip() {
        let dir = std::env::temp_dir().join("freeflix-settings-roundtrip");
        let _ = fs::remove_dir_all(&dir);
        std::env::set_var("FREEFLIX_STATE_DIR", &dir);
        save_app_settings(AppSettings {
            anime_language: "fr".to_string(),
            download_quality: "720p".to_string(),
            clear_key: "00112233445566778899AABBCCDDEEFF".to_string(),
        })
        .expect("save settings");
        let settings = app_settings();
        assert_eq!(settings.anime_language, "fr");
        assert_eq!(settings.download_quality, "720");
        assert_eq!(settings.clear_key, "00112233445566778899aabbccddeeff");
        save_app_settings(AppSettings {
            anime_language: "xx".to_string(),
            download_quality: "bogus".to_string(),
            clear_key: String::new(),
        })
        .expect("invalid settings should normalize");
        let settings = app_settings();
        assert_eq!(settings.anime_language, "en");
        assert_eq!(settings.download_quality, "auto");
        assert_eq!(settings.clear_key, "");
    }

    #[test]
    #[ignore]
    fn shared_history_smoke() {
        let entries = continue_watching(20);
        eprintln!("history: {}", entries.len());
        for entry in entries.iter().take(5) {
            eprintln!(
                "  {} | {} | {} | {:?} | {}s/{}s",
                entry.source, entry.series_title, entry.episode_title,
                entry.series_url, entry.position, entry.duration
            );
        }
        assert!(!entries.is_empty());
    }

    #[test]
    #[ignore]
    fn playback_state_roundtrip() {
        let dir = std::env::temp_dir().join("freeflix-state-roundtrip");
        let _ = fs::remove_dir_all(&dir);
        std::env::set_var("FREEFLIX_STATE_DIR", &dir);
        save_playback(PlaybackProgress {
            provider: "French-Stream".to_string(),
            series_title: "Game of Thrones - Saison 4".to_string(),
            season_title: "Game of Thrones - Saison 4".to_string(),
            episode_title: "Episode 5".to_string(),
            series_url: "https://fs26.lol/test".to_string(),
            season_url: "https://fs26.lol/test".to_string(),
            episode_url: "".to_string(),
            image: "https://example.com/poster.jpg".to_string(),
            position: 173.0,
            duration: 3600.0,
        })
        .expect("save");
        let entries = continue_watching(10);
        assert_eq!(entries.len(), 1);
        assert_eq!(entries[0].position, 173.0);
        assert_eq!(entries[0].duration, 3600.0);
        assert_eq!(entries[0].source, "French-Stream");
    }

    #[test]
    fn title_key_matches_terminal_cleaning() {
        assert_eq!(
            clean_season_title("The Crown", "The Crown - Saison 1"),
            "Saison 1"
        );
        assert_eq!(
            clean_episode_title("The Crown", "Saison 1", "The Crown - Saison 1 - Episode 2"),
            "Episode 2"
        );
    }
}

#[cfg(test)]
mod shared_file_tests {
    use super::*;

    /// Run beside the terminal version, both on FREEFLIX_STATE_DIR.
    #[test]
    #[ignore = "needs the terminal version"]
    fn writes_beside_the_terminal() {
        for number in 0..300 {
            let _guard = progress_lock();
            let mut progress = load_progress();
            let object = progress.as_object_mut().unwrap();
            let watched = object.entry("watched_episodes").or_insert_with(|| json!([]));
            watched.as_array_mut().unwrap().push(json!(format!("app-{number}")));
            save_progress(&progress).unwrap();
        }
    }

    /// The size in bytes changes with the case: no cut in the middle.
    #[test]
    fn strange_letters_do_not_break_the_titles() {
        // Cut by letters, as the terminal does: the two must find the same place.
        assert_eq!(clean_episode_title("İstanbul", "Saison 1", "i̇stanbul - Épisode 2"), "l - Épisode 2");
        assert_eq!(clean_episode_title("Été", "Saison 1", "ÉTÉ - Saison 1 - Épisode 3"), "Épisode 3");
        assert_eq!(clean_episode_title("From", "Saison 1", "From"), "From");
    }
}
