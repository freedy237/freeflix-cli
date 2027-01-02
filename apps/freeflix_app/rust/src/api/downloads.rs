//! In-app download manager.
//!
//! The terminal already relies on yt-dlp for HLS/resumable downloads; the GUI
//! drives the same tool through a small job manager. The app owns the queue,
//! progress, pause/resume/cancel and the Downloads folder; the user never types
//! a command. Platform-specific bundled binaries can replace the PATH lookup
//! later without changing this API.

use std::collections::{HashMap, HashSet};
use std::fs;
use std::io::{BufRead, BufReader};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Mutex, OnceLock};
use std::thread;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use anyhow::{anyhow, Result};
use serde_json::{json, Value};

use crate::{android, limits, native_download};

use super::media::{
    episode_players_inner, nominal_height, probe_stream_inner, resolve_play_inner, EpisodeOption, Header, PlayOption,
};

#[derive(Clone, Debug)]
pub struct DownloadJob {
    pub id: String,
    pub title: String,
    /// Series and season folder, empty for a film.
    pub folder: String,
    /// queued | running | pausing | paused | cancelled | completed | error
    pub status: String,
    pub percent: f64,
    pub speed: String,
    pub eta: String,
    /// Bytes; `total` may be an estimate, 0 while it is unknown.
    pub received: f64,
    pub total: f64,
    pub path: String,
    pub error: String,
    pub quality: String,
    /// Address of the poster.
    pub image: String,
    /// Where it comes from, empty for the downloads of older versions.
    pub source: String,
    /// The file was watched to its end.
    pub watched: bool,
    pub created_at: i64,
}

#[derive(Clone, Debug)]
pub struct DownloadSpec {
    id: String,
    url: String,
    headers: Vec<(String, String)>,
    title: String,
    quality: String,
    out_dir: PathBuf,
    temp_dir: PathBuf,
    stem: String,
    source: String,
    /// Players able to serve this title, the current one first. Stream links
    /// are signed and expire: the player is what survives a pause.
    players: Vec<PlayOption>,
    /// Page of the episode, to look its players up when its turn comes.
    episode_url: String,
    /// Wanted video height, 0 for the best available.
    height: u32,
    resolved_at: i64,
}

#[derive(Clone, Debug)]
pub(crate) struct LoadedState {
    pub(crate) jobs: Vec<DownloadJob>,
    pub(crate) specs: HashMap<String, DownloadSpec>,
}

impl LoadedState {
    // Inherent rather than `Default` so FRB does not turn this internal state
    // holder into a new FFI type when bindings are regenerated.
    pub(crate) fn default() -> Self {
        Self {
            jobs: Vec::new(),
            specs: HashMap::new(),
        }
    }
}

static JOBS: OnceLock<Mutex<Vec<DownloadJob>>> = OnceLock::new();
static SPECS: OnceLock<Mutex<HashMap<String, DownloadSpec>>> = OnceLock::new();
static INITIAL_STATE: OnceLock<LoadedState> = OnceLock::new();
static PERSIST_LOCK: OnceLock<Mutex<()>> = OnceLock::new();
/// Jobs owned by a worker thread, including one that is still stopping.
static ACTIVE: OnceLock<Mutex<HashSet<String>>> = OnceLock::new();
static NEXT_ID: AtomicU64 = AtomicU64::new(0);

const VIDEO_EXTENSIONS: &[&str] = &["mp4", "mkv", "webm", "mov", "m4v", "avi", "ts"];
/// Hosts reset the connection when too many episodes are fetched at once.
const ATTEMPTS_PER_PLAYER: u32 = 3;
/// Without one more byte, on a connection that is bad for everybody.
const ATTEMPTS_WHEN_WEAK: u32 = 8;
/// Bytes from which a try was worth it.
const PROGRESS: f64 = 262_144.0;
/// Signed links usually live a few hours; renew them well before that.
const LINK_LIFETIME_SECONDS: i64 = 20 * 60;
const RESOLVE_TIMEOUT: Duration = Duration::from_secs(40);
const DOWNLOAD_STATE_VERSION: u64 = 1;
/// Shown in place of the speed while there is no connection at all.
/// Everything is there; the file is being put together.
const JOINING_MESSAGE: &str = "Assemblage de la vidéo…";
/// Days during which a failed download is tried again when the app opens.
const RETRY_DAYS: i64 = 7;

const OFFLINE_MESSAGE: &str = "En attente de la connexion…";

fn jobs() -> &'static Mutex<Vec<DownloadJob>> {
    JOBS.get_or_init(|| Mutex::new(initial_state().jobs.clone()))
}

fn specs() -> &'static Mutex<HashMap<String, DownloadSpec>> {
    SPECS.get_or_init(|| Mutex::new(initial_state().specs.clone()))
}

fn persist_lock() -> &'static Mutex<()> {
    PERSIST_LOCK.get_or_init(|| Mutex::new(()))
}

fn active() -> &'static Mutex<HashSet<String>> {
    ACTIVE.get_or_init(|| Mutex::new(HashSet::new()))
}

fn now_unix() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| duration.as_secs() as i64)
        .unwrap_or(0)
}

fn new_id() -> String {
    let stamp = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| duration.as_millis())
        .unwrap_or(0);
    let counter = NEXT_ID.fetch_add(1, Ordering::Relaxed);
    format!("dl-{stamp:x}-{counter:x}")
}

/// Windows sets USERPROFILE instead of HOME.
fn home_dir() -> Option<String> {
    ["HOME", "USERPROFILE"]
        .iter()
        .filter_map(|name| std::env::var(name).ok())
        .find(|value| !value.trim().is_empty())
}

/// Folder chosen by the user, empty for the usual one.
static CHOSEN_ROOT: Mutex<String> = Mutex::new(String::new());

fn downloads_root() -> PathBuf {
    let chosen = CHOSEN_ROOT.lock().map(|chosen| chosen.clone()).unwrap_or_default();
    if chosen.is_empty() {
        default_root()
    } else {
        PathBuf::from(chosen)
    }
}

fn default_root() -> PathBuf {
    if let Ok(directory) = std::env::var("FREEFLIX_DOWNLOAD_DIR") {
        if !directory.trim().is_empty() {
            return PathBuf::from(directory);
        }
    }
    let home = home_dir().unwrap_or_else(|| ".".to_string());
    Path::new(&home).join("Downloads").join("FreeFlix")
}

fn non_empty(value: Option<&str>) -> Option<&str> {
    value.filter(|value| !value.trim().is_empty())
}

fn resolve_state_path(
    explicit: Option<&str>,
    state_dir: Option<&str>,
    home: Option<&str>,
) -> Option<PathBuf> {
    if let Some(path) = non_empty(explicit) {
        return Some(PathBuf::from(path));
    }
    if let Some(directory) = non_empty(state_dir) {
        return Some(Path::new(directory).join("gui-downloads.json"));
    }
    let home = non_empty(home)?;
    Some(Path::new(home).join(".local/share/AutoFlixCLI/gui-downloads.json"))
}

fn download_state_path() -> Option<PathBuf> {
    let explicit = std::env::var("FREEFLIX_DOWNLOAD_STATE").ok();
    let state_dir = std::env::var("FREEFLIX_STATE_DIR").ok();
    let home = home_dir();
    resolve_state_path(explicit.as_deref(), state_dir.as_deref(), home.as_deref())
}

fn text_field(object: &serde_json::Map<String, Value>, key: &str) -> String {
    object
        .get(key)
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_string()
}

fn job_to_json(job: &DownloadJob) -> Value {
    json!({
        "id": &job.id,
        "title": &job.title,
        "folder": &job.folder,
        "status": &job.status,
        "percent": job.percent,
        "speed": &job.speed,
        "eta": &job.eta,
        "received": job.received,
        "total": job.total,
        "path": &job.path,
        "error": &job.error,
        "quality": &job.quality,
        "image": &job.image,
        "source": &job.source,
        "watched": job.watched,
        "created_at": job.created_at,
    })
}

fn spec_to_json(spec: &DownloadSpec) -> Value {
    let headers: Vec<Value> = spec
        .headers
        .iter()
        .map(|(name, value)| json!([name, value]))
        .collect();
    let out_dir = spec.out_dir.to_string_lossy().to_string();
    let temp_dir = spec.temp_dir.to_string_lossy().to_string();
    json!({
        "id": &spec.id,
        "url": &spec.url,
        "headers": headers,
        "title": &spec.title,
        "quality": &spec.quality,
        "out_dir": out_dir,
        "temp_dir": temp_dir,
        "stem": &spec.stem,
        "source": &spec.source,
        "players": spec.players.iter().map(player_to_json).collect::<Vec<_>>(),
        "episode_url": &spec.episode_url,
        "height": spec.height,
        "resolved_at": spec.resolved_at,
    })
}

fn player_to_json(player: &PlayOption) -> Value {
    let headers: Vec<Value> = player
        .headers
        .iter()
        .map(|header| json!([header.name, header.value]))
        .collect();
    json!({
        "name": &player.name,
        "url": &player.url,
        "headers": headers,
        "language": &player.language,
        "slot": &player.slot_json,
        "decryption_key": &player.decryption_key,
    })
}

fn player_from_value(value: &Value) -> Option<PlayOption> {
    let object = value.as_object()?;
    Some(PlayOption {
        name: text_field(object, "name"),
        url: text_field(object, "url"),
        headers: headers_field(object)
            .into_iter()
            .map(|(name, value)| Header { name, value })
            .collect(),
        language: text_field(object, "language"),
        slot_json: text_field(object, "slot"),
        decryption_key: text_field(object, "decryption_key"),
    })
}

fn job_from_value(value: &Value) -> Option<DownloadJob> {
    let object = value.as_object()?;
    let id = text_field(object, "id");
    let status = text_field(object, "status");
    if id.is_empty() || status.is_empty() {
        return None;
    }
    let percent = object.get("percent").and_then(Value::as_f64).unwrap_or(0.0);
    Some(DownloadJob {
        id,
        title: text_field(object, "title"),
        folder: text_field(object, "folder"),
        status,
        percent: if percent.is_finite() {
            percent.clamp(0.0, 100.0)
        } else {
            0.0
        },
        speed: text_field(object, "speed"),
        eta: text_field(object, "eta"),
        received: object.get("received").and_then(Value::as_f64).unwrap_or(0.0),
        total: object.get("total").and_then(Value::as_f64).unwrap_or(0.0),
        path: text_field(object, "path"),
        error: text_field(object, "error"),
        quality: text_field(object, "quality"),
        image: text_field(object, "image"),
        source: text_field(object, "source"),
        watched: object.get("watched").and_then(Value::as_bool).unwrap_or(false),
        created_at: object
            .get("created_at")
            .and_then(Value::as_i64)
            .unwrap_or(0),
    })
}

fn headers_field(object: &serde_json::Map<String, Value>) -> Vec<(String, String)> {
    object
        .get("headers")
        .and_then(Value::as_array)
        .map(|entries| {
            entries
                .iter()
                .filter_map(|entry| {
                    let pair = entry.as_array()?;
                    if pair.len() != 2 {
                        return None;
                    }
                    let name = pair[0].as_str()?.to_string();
                    let value = pair[1].as_str()?.to_string();
                    if name.trim().is_empty() {
                        return None;
                    }
                    Some((name, value))
                })
                .collect()
        })
        .unwrap_or_default()
}

fn spec_from_value(value: &Value) -> Option<DownloadSpec> {
    let object = value.as_object()?;
    let id = text_field(object, "id");
    let url = text_field(object, "url");
    let out_dir = text_field(object, "out_dir");
    let temp_dir = text_field(object, "temp_dir");
    let stem = text_field(object, "stem");
    if id.is_empty()
        || out_dir.is_empty()
        || temp_dir.is_empty()
        || stem.is_empty()
    {
        return None;
    }
    let episode_url = text_field(object, "episode_url");
    let has_players = object
        .get("players")
        .and_then(Value::as_array)
        .is_some_and(|players| !players.is_empty());
    if url.trim().is_empty() && episode_url.is_empty() && !has_players {
        return None;
    }
    Some(DownloadSpec {
        id,
        url,
        episode_url,
        headers: headers_field(object),
        source: text_field(object, "source"),
        players: object
            .get("players")
            .and_then(Value::as_array)
            .map(|players| players.iter().filter_map(player_from_value).collect())
            .unwrap_or_default(),
        height: object.get("height").and_then(Value::as_u64).unwrap_or(0) as u32,
        resolved_at: object
            .get("resolved_at")
            .and_then(Value::as_i64)
            .unwrap_or(0),
        title: text_field(object, "title"),
        quality: text_field(object, "quality"),
        out_dir: PathBuf::from(out_dir),
        temp_dir: PathBuf::from(temp_dir),
        stem,
    })
}

fn state_to_json(jobs: &[DownloadJob], specs: &HashMap<String, DownloadSpec>) -> Value {
    let mut spec_list: Vec<&DownloadSpec> = specs.values().collect();
    spec_list.sort_by(|left, right| left.id.cmp(&right.id));
    let jobs_json: Vec<Value> = jobs.iter().map(job_to_json).collect();
    let specs_json: Vec<Value> = spec_list.into_iter().map(spec_to_json).collect();
    json!({
        "version": DOWNLOAD_STATE_VERSION,
        "jobs": jobs_json,
        "specs": specs_json,
    })
}

/// An iPhone moves the folder of an application at each update: the videos are
/// still there, under another name. `None` when nothing has to change.
fn followed_folder(path: &Path, root: &Path) -> Option<PathBuf> {
    let text = path.to_str()?;
    let (before, inside) = text.split_once("/Documents")?;
    let moved = before.contains("/Containers/Data/Application/") && !path.starts_with(root);
    (moved && (inside.is_empty() || inside.starts_with('/')))
        .then(|| root.join(inside.trim_start_matches('/')))
}

fn follow_folder(state: &mut LoadedState, root: &Path) {
    for job in &mut state.jobs {
        if let Some(path) = followed_folder(Path::new(&job.path), root) {
            job.path = path.to_string_lossy().into_owned();
        }
    }
    for spec in state.specs.values_mut() {
        for path in [&mut spec.out_dir, &mut spec.temp_dir] {
            if let Some(moved) = followed_folder(path, root) {
                *path = moved;
            }
        }
    }
}

fn load_state_file(path: &Path) -> LoadedState {
    let mut state = LoadedState::default();
    let Ok(text) = fs::read_to_string(path) else {
        return state;
    };
    let Ok(value) = serde_json::from_str::<Value>(&text) else {
        return state;
    };
    let Some(object) = value.as_object() else {
        return state;
    };
    if let Some(entries) = object.get("jobs").and_then(Value::as_array) {
        for entry in entries {
            if let Some(job) = job_from_value(entry) {
                if !state.jobs.iter().any(|existing| existing.id == job.id) {
                    state.jobs.push(job);
                }
            }
        }
    }
    if let Some(entries) = object.get("specs").and_then(Value::as_array) {
        for entry in entries {
            if let Some(spec) = spec_from_value(entry) {
                state.specs.insert(spec.id.clone(), spec);
            }
        }
    }
    state
}

fn write_state_file(
    path: &Path,
    jobs: &[DownloadJob],
    specs: &HashMap<String, DownloadSpec>,
) -> Result<()> {
    if let Some(parent) = path.parent() {
        if !parent.as_os_str().is_empty() {
            fs::create_dir_all(parent)?;
        }
    }
    let value = state_to_json(jobs, specs);
    let mut tmp_name = path.as_os_str().to_os_string();
    tmp_name.push(".tmp");
    let tmp = PathBuf::from(tmp_name);
    fs::write(&tmp, value.to_string())?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(&tmp, fs::Permissions::from_mode(0o600))?;
    }
    fs::rename(&tmp, path)?;
    Ok(())
}

fn normalize_loaded_state(
    jobs: &mut [DownloadJob],
    specs: &mut HashMap<String, DownloadSpec>,
) -> bool {
    let mut changed = false;
    for job in jobs.iter_mut() {
        if job.status == "completed" && job.total <= 0.0 {
            job.total = fs::metadata(&job.path).map_or(0.0, |file| file.len() as f64);
        }
        // Closing the app is not asking to stop: what was going on goes on.
        // What failed lately gets another chance; a damaged file is judged
        // apart.
        let recent = now_unix() - job.created_at < RETRY_DAYS * 86_400;
        let status = match job.status.as_str() {
            "error" if recent && job.error != DAMAGED && specs.contains_key(&job.id) => "queued",
            "queued" | "running" => "queued",
            "pausing" => "paused",
            _ => continue,
        };
        job.status = status.to_string();
        job.speed.clear();
        job.eta.clear();
        changed = true;
    }
    let before = specs.len();
    specs.retain(|id, _| {
        jobs.iter().any(|job| job.id == *id)
    });
    if specs.len() != before {
        changed = true;
    }
    changed
}

fn startup_state(path: Option<&Path>) -> LoadedState {
    let mut state = match path {
        Some(path) => load_state_file(path),
        None => LoadedState::default(),
    };
    if cfg!(target_os = "ios") {
        follow_folder(&mut state, &default_root());
    }
    let changed = normalize_loaded_state(&mut state.jobs, &mut state.specs);
    if changed {
        if let Some(path) = path {
            if let Err(error) = write_state_file(path, &state.jobs, &state.specs) {
                eprintln!(
                    "FreeFlix: impossible d'enregistrer l'état des téléchargements : {error}"
                );
            }
        }
    }
    state
}

fn initial_state() -> &'static LoadedState {
    INITIAL_STATE.get_or_init(|| {
        let path = download_state_path();
        startup_state(path.as_deref())
    })
}

fn snapshot_state() -> (Vec<DownloadJob>, HashMap<String, DownloadSpec>) {
    let jobs_snapshot = jobs().lock().map(|all| all.clone()).unwrap_or_default();
    let specs_snapshot = specs().lock().map(|all| all.clone()).unwrap_or_default();
    (jobs_snapshot, specs_snapshot)
}

/// Write the current state to disk. The in-memory locks are only held while
/// cloning the snapshot; they are released before any filesystem write.
fn persist_state() {
    let Ok(_guard) = persist_lock().lock() else {
        return;
    };
    let (jobs_snapshot, specs_snapshot) = snapshot_state();
    let Some(path) = download_state_path() else {
        return;
    };
    if let Err(error) = write_state_file(&path, &jobs_snapshot, &specs_snapshot) {
        eprintln!("FreeFlix: impossible d'enregistrer l'état des téléchargements : {error}");
    }
}

fn safe_download_path(path: &Path) -> Option<(PathBuf, PathBuf)> {
    let file_name = path.file_name()?;
    let parent = fs::canonicalize(path.parent()?).ok()?;
    // The folder may have been changed since.
    [downloads_root(), default_root()].iter().find_map(|root| {
        let root = fs::canonicalize(root).ok()?;
        parent
            .starts_with(&root)
            .then(|| (root, parent.join(file_name)))
    })
}

fn remove_temp_dir(path: &Path) {
    let Some((root, target)) = safe_download_path(path) else {
        return;
    };
    let Ok(relative) = target.strip_prefix(&root) else {
        return;
    };
    let components: Vec<_> = relative.components().collect();
    if components.len() < 2
        || !components
            .iter()
            .any(|component| component.as_os_str() == ".temp")
    {
        return;
    }
    let _ = fs::remove_dir_all(&target);
    // Leave no empty folder behind. `remove_dir` refuses a non-empty one.
    if let Some(temp_root) = target.parent() {
        if fs::remove_dir(temp_root).is_ok() {
            if let Some(folder) = temp_root.parent().filter(|folder| *folder != root) {
                let _ = fs::remove_dir(folder);
            }
        }
    }
}

fn sanitize_file_name(value: &str) -> String {
    let mut output = String::new();
    for character in value.chars() {
        if character.is_control() || "/\\:*?\"<>|".contains(character) {
            output.push('_');
        } else {
            output.push(character);
        }
    }
    let trimmed = output.trim().trim_matches('.').to_string();
    let trimmed = if trimmed.is_empty() {
        "video".to_string()
    } else {
        trimmed
    };
    // File systems limit a name to 255 bytes, and yt-dlp appends suffixes such
    // as ".mp4.part-Frag1234.part". Accents take several bytes.
    let mut end = trimmed.len().min(160);
    while !trimmed.is_char_boundary(end) {
        end -= 1;
    }
    trimmed[..end].trim_end().to_string()
}

/// "Série/Saison 1": every part is a folder of its own.
fn folder_name(subfolder: &str) -> String {
    subfolder
        .split('/')
        .filter(|part| !part.trim().is_empty())
        .map(sanitize_file_name)
        .collect::<Vec<_>>()
        .join("/")
}

/// An application opened from a menu does not know the folders of the
/// terminal, where Homebrew and others install their tools.
pub(crate) fn find_tool(name: &str) -> String {
    let file = format!("{name}{}", std::env::consts::EXE_SUFFIX);
    let beside = std::env::current_exe()
        .ok()
        .and_then(|path| Some(path.parent()?.to_path_buf()));
    let mut folders: Vec<PathBuf> = beside.into_iter().collect();
    if cfg!(unix) {
        folders.extend(
            [
                "/usr/bin",
                "/usr/local/bin",
                "/opt/homebrew/bin",
                "/opt/local/bin",
                "/snap/bin",
            ]
            .map(PathBuf::from),
        );
    }
    if let Some(home) = home_dir() {
        folders.push(Path::new(&home).join(".local/bin"));
    }
    folders
        .into_iter()
        .map(|folder| folder.join(&file))
        .find(|path| path.is_file())
        .map(|path| path.to_string_lossy().into_owned())
        .unwrap_or_else(|| name.to_string())
}

fn find_output(out_dir: &Path, stem: &str) -> Option<String> {
    let mut best: Option<(SystemTime, PathBuf)> = None;
    let entries = fs::read_dir(out_dir).ok()?;
    for entry in entries.flatten() {
        let path = entry.path();
        if !path.is_file() {
            continue;
        }
        if path.file_stem().and_then(|value| value.to_str()) != Some(stem) {
            continue;
        }
        let extension = path
            .extension()
            .and_then(|extension| extension.to_str())
            .unwrap_or("")
            .to_ascii_lowercase();
        if !VIDEO_EXTENSIONS.contains(&extension.as_str()) {
            continue;
        }
        let modified = entry
            .metadata()
            .ok()
            .and_then(|metadata| metadata.modified().ok())
            .unwrap_or(UNIX_EPOCH);
        if best.as_ref().map(|(time, _)| modified > *time).unwrap_or(true) {
            best = Some((modified, path));
        }
    }
    best.map(|(_, path)| path.to_string_lossy().to_string())
}

fn update_job(id: &str, update: impl FnOnce(&mut DownloadJob)) {
    if let Ok(mut all) = jobs().lock() {
        if let Some(job) = all.iter_mut().find(|job| job.id == id) {
            update(job);
        }
    }
}

fn update_job_and_persist(id: &str, update: impl FnOnce(&mut DownloadJob)) {
    update_job(id, update);
    persist_state();
}

fn current_status(id: &str) -> String {
    jobs()
        .lock()
        .ok()
        .and_then(|all| all.iter().find(|job| job.id == id).map(|job| job.status.clone()))
        .unwrap_or_default()
}

/// yt-dlp consumes the leading "download:" of the template (it names the kind of
/// progress): the printed lines start with our own "progress:" marker.
fn parse_progress(line: &str, id: &str) {
    let Some(payload) = line.strip_prefix("progress:") else {
        return;
    };
    let parts: Vec<&str> = payload.split('|').collect();
    if parts.len() < 5 {
        return;
    }
    let number = |index: usize| -> f64 {
        parts
            .get(index)
            .and_then(|part| part.trim().trim_end_matches('%').trim().parse().ok())
            .filter(|value: &f64| value.is_finite())
            .unwrap_or(0.0)
    };
    // The size of an HLS stream is only a guess that jumps around; its number
    // of fragments is exact.
    let percent = if number(6) > 0.0 {
        number(5) / number(6) * 100.0
    } else if number(2) > 0.0 {
        number(2)
    } else if number(1) > 0.0 {
        number(0) / number(1) * 100.0
    } else {
        0.0
    };
    let percent = percent.clamp(0.0, 100.0);
    let label = |index: usize| {
        let text = parts[index].trim();
        if text.contains("Unknown") || text.contains("N/A") {
            String::new()
        } else {
            text.to_string()
        }
    };
    let speed = label(3);
    let eta = label(4);
    update_job(id, |job| {
        if job.status == "running" {
            // The sound comes after the picture and counts from zero again.
            job.percent = job.percent.max(percent.min(99.0));
            job.speed = speed;
            job.eta = eta;
            job.received = number(0);
            job.total = number(1).max(number(0));
        }
    });
    show_downloads(false);
}

/// Keep the system informed, every two seconds unless something `changed`.
fn show_downloads(changed: bool) {
    static LAST: Mutex<Option<Instant>> = Mutex::new(None);
    if let Ok(mut last) = LAST.lock() {
        if !changed && last.is_some_and(|last| last.elapsed() < Duration::from_secs(2)) {
            return;
        }
        *last = Some(Instant::now());
    }
    let Ok(all) = jobs().lock().map(|all| all.clone()) else {
        return;
    };
    let waiting = all
        .iter()
        .filter(|job| matches!(job.status.as_str(), "queued" | "running" | "pausing"))
        .count();
    let shown = all.iter().rev().find(|job| job.status == "running");
    let title = shown.map_or(String::new(), |job| {
        // "From - S01E03" already says it all.
        let series = job.folder.split('/').next().unwrap_or("");
        if job.folder.is_empty() || job.title.starts_with(series) || series == "Films" {
            job.title.clone()
        } else {
            format!("{} · {}", job.folder, job.title)
        }
    });
    android::show_downloads(waiting, &title, shown.map_or(0.0, |job| job.percent));
}

/// Whether anything can be reached: two well known addresses, then the host
/// of the video itself for the networks that block them.
fn online(url: &str) -> bool {
    use std::net::{SocketAddr, TcpStream, ToSocketAddrs};
    #[cfg(test)]
    if tests::OFFLINE.load(std::sync::atomic::Ordering::Relaxed) {
        return false;
    }
    let reach =
        |address: &SocketAddr| TcpStream::connect_timeout(address, Duration::from_secs(3)).is_ok();
    if [[1, 1, 1, 1], [8, 8, 8, 8]].iter().any(|ip| reach(&SocketAddr::from((*ip, 443)))) {
        return true;
    }
    url::Url::parse(url)
        .ok()
        .and_then(|url| {
            let port = url.port_or_known_default()?;
            (url.host_str()?.to_string(), port).to_socket_addrs().ok()?.next()
        })
        .is_some_and(|address| reach(&address))
}

/// Without a connection, wait for it instead of failing. Returns true when
/// the download had to wait.
fn wait_for_connection(id: &str, url: &str) -> bool {
    if online(url) {
        return false;
    }
    while current_status(id) == "running" {
        update_job(id, |job| {
            job.speed = OFFLINE_MESSAGE.to_string();
            job.eta.clear();
        });
        wait_while_running(id, Duration::from_secs(5));
        if online(url) {
            break;
        }
    }
    update_job(id, |job| job.speed.clear());
    true
}

/// Whether the connection itself is good: a player that does not answer is
/// then to blame.
fn steady() -> bool {
    #[cfg(test)]
    if tests::WEAK.load(std::sync::atomic::Ordering::Relaxed) {
        return false;
    }
    [[1, 1, 1, 1], [8, 8, 8, 8], [1, 1, 1, 1], [8, 8, 8, 8]].into_iter().all(|ip| {
        let address = std::net::SocketAddr::from((ip, 443));
        std::net::TcpStream::connect_timeout(&address, Duration::from_secs(1)).is_ok()
    })
}

/// Nobody said no: the answer did not come, or not whole.
fn unsaid(error: &str) -> bool {
    !hopeless(error)
        && !["HTTP ", "par morceaux", "du texte", "ne mène pas", "invalide", native_download::NO_SPACE]
            .iter()
            .any(|said| error.contains(said))
}

fn job_received(id: &str) -> f64 {
    jobs()
        .lock()
        .ok()
        .and_then(|all| all.iter().find(|job| job.id == id).map(|job| job.received))
        .unwrap_or(0.0)
}

fn job_percent(id: &str) -> f64 {
    jobs()
        .lock()
        .ok()
        .and_then(|all| all.iter().find(|job| job.id == id).map(|job| job.percent))
        .unwrap_or(0.0)
}

/// Two windows of the app must not write the same files.
fn owns_queue() -> bool {
    static LOCK: OnceLock<Option<fs::File>> = OnceLock::new();
    if cfg!(test) {
        return true;
    }
    LOCK.get_or_init(|| {
        let path = download_state_path()?.with_extension("lock");
        fs::create_dir_all(path.parent()?).ok()?;
        let file = fs::File::create(path).ok()?;
        match file.try_lock() {
            Err(fs::TryLockError::WouldBlock) => None,
            // Some file systems have no locks: better to download.
            _ => Some(file),
        }
    })
    .is_some()
}

/// Continue what was going on when the app was closed.
pub fn resume_interrupted_downloads() {
    // What failed the last time deserves another chance, without a button.
    let mut again = false;
    let known: HashSet<String> =
        specs().lock().map(|all| all.keys().cloned().collect()).unwrap_or_default();
    let recent = now_unix() - RETRY_DAYS * 86_400;
    if let Ok(mut all) = jobs().lock() {
        for job in all.iter_mut().filter(|job| {
            job.status == "error"
                && job.error != DAMAGED
                && job.created_at > recent
                && known.contains(&job.id)
        }) {
            if job.error.contains("Disque plein") || job.error.contains(native_download::NO_SPACE) {
                continue;
            }
            job.status = "queued".to_string();
            job.error.clear();
            again = true;
        }
    }
    if again {
        persist_state();
    }
    if owns_queue() {
        thread::spawn(move || sweep_leftovers(&downloads_root(), &known, 0));
    }
    pump_queue();
}

/// Pieces that no download claims any more, such as those of an application
/// closed while it deleted them.
fn sweep_leftovers(folder: &Path, known: &HashSet<String>, depth: usize) {
    for path in fs::read_dir(folder).into_iter().flatten().flatten().map(|entry| entry.path()) {
        // A link leads elsewhere.
        if !fs::symlink_metadata(&path).is_ok_and(|data| data.is_dir()) {
            continue;
        }
        let name = path.file_name().unwrap_or_default().to_string_lossy().into_owned();
        if name == ".temp" {
            for left in fs::read_dir(&path).into_iter().flatten().flatten() {
                let name = left.file_name().to_string_lossy().into_owned();
                let old = left
                    .metadata()
                    .and_then(|data| data.modified())
                    .is_ok_and(|at| at.elapsed().is_ok_and(|age| age > Duration::from_secs(86_400)));
                if old && name.starts_with("dl-") && !known.contains(&name) {
                    remove_temp_dir(&left.path());
                }
            }
        } else if depth < 2 && !name.starts_with('.') {
            sweep_leftovers(&path, known, depth + 1);
        }
    }
}

/// Start the oldest queued jobs while a slot is free.
fn pump_queue() {
    start_queued();
    show_downloads(true);
}

fn start_queued() {
    let mut started = Vec::new();
    {
        // Lock order is always ACTIVE then JOBS.
        let Ok(mut active) = active().lock() else {
            return;
        };
        let Ok(mut all) = jobs().lock() else {
            return;
        };
        // Jobs are inserted at the front: walk from the oldest.
        for job in all.iter_mut().rev() {
            if active.len() >= limits::parallel() || limits::held() {
                break;
            }
            if !owns_queue() {
                break;
            }
            if job.status == "queued" && !active.contains(&job.id) {
                job.status = "running".to_string();
                active.insert(job.id.clone());
                started.push(job.id.clone());
            }
        }
    }
    if started.is_empty() {
        return;
    }
    persist_state();
    for id in started {
        thread::spawn(move || {
            // A panic must not keep the slot busy forever.
            let run = std::panic::catch_unwind(|| run_job(&id));
            if run.is_err() {
                finish_with_error(&id, "Erreur interne du téléchargement.".to_string());
            }
            if let Ok(mut active) = active().lock() {
                active.remove(&id);
            }
            pump_queue();
        });
    }
}

fn finish_with_error(id: &str, error: String) {
    let again = !error.contains("Disque plein") && !error.contains(native_download::NO_SPACE);
    let mut failed = false;
    update_job_and_persist(id, |job| {
        if job.status == "running" || job.status == "pausing" {
            failed = job.status == "running";
            job.status = "error".to_string();
            job.speed.clear();
            job.eta.clear();
            job.error = error;
        }
    });
    if failed && !(again && retry_later(id)) {
        tell_failed(id);
    }
}

/// Said once, when it has failed for a while or needs somebody.
fn tell_failed(id: &str) {
    let title = jobs()
        .lock()
        .ok()
        .and_then(|all| all.iter().find(|job| job.id == id).map(|job| job.title.clone()))
        .unwrap_or_default();
    let text = if super::language::language_prefs().interface == "en" {
        "Download failed: open FreeFlix CLI App to see why"
    } else {
        "Téléchargement échoué : ouvre FreeFlix CLI App pour voir pourquoi"
    };
    android::tell_failed(&title, text);
}

/// A host that refuses today often answers an hour later: nobody should have
/// to come back and press a button for the missing episode of a season.
///
/// False when nothing more will be tried, or when it is time to say so.
fn retry_later(id: &str) -> bool {
    static TRIES: Mutex<Option<HashMap<String, usize>>> = Mutex::new(None);
    let Ok(mut tries) = TRIES.lock() else {
        return false;
    };
    let done = tries.get_or_insert_default().entry(id.to_string()).or_default();
    let pauses = retry_pauses();
    // Then a few times a day: a host can stay down for a night.
    let Some(pause) = pauses.get((*done).min(pauses.len() - 1)).copied() else {
        return false;
    };
    if *done >= LAST_RETRY {
        return false;
    }
    *done += 1;
    let quiet = *done != pauses.len();
    // Said on the screen as well: nothing to press.
    let minutes = pause.as_secs() / 60;
    let next = if minutes >= 60 {
        format!("Nouvel essai automatique dans {} h.", minutes / 60)
    } else {
        format!("Nouvel essai automatique dans {} min.", minutes.max(1))
    };
    update_job(id, |job| job.error = format!("{} {next}", job.error.trim_end()));
    let id = id.to_string();
    thread::spawn(move || {
        thread::sleep(pause);
        // Still failed: neither removed, stopped nor started again meanwhile.
        if current_status(&id) == "error" {
            resume_download(id);
        }
    });
    quiet
}

const LAST_RETRY: usize = 12;

fn retry_pauses() -> [Duration; 4] {
    #[cfg(test)]
    if tests::HURRY.load(std::sync::atomic::Ordering::Relaxed) {
        return [Duration::from_secs(1); 4];
    }
    [5, 20, 60, 180].map(|minutes| Duration::from_secs(minutes * 60))
}

/// Settle a job the user paused, cancelled or removed.
fn settle_stopped(id: &str, temp_dir: &Path) {
    match current_status(id).as_str() {
        "pausing" => update_job_and_persist(id, |job| {
            job.status = "paused".to_string();
            job.speed.clear();
            job.eta.clear();
        }),
        // An empty status is a job removed from the list.
        "cancelled" | "" => remove_temp_dir(temp_dir),
        _ => {}
    }
}

/// Sleep, but give up as soon as the user stops the job.
fn wait_while_running(id: &str, duration: Duration) {
    #[cfg(test)]
    let duration = if [&tests::WEAK, &tests::HURRY]
        .iter()
        .any(|hook| hook.load(std::sync::atomic::Ordering::Relaxed))
    {
        duration / 20
    } else {
        duration
    };
    let end = Instant::now() + duration;
    while Instant::now() < end && current_status(id) == "running" {
        thread::sleep(Duration::from_millis(200));
    }
}

/// Players of an episode queued with its season.
fn find_players(spec: &DownloadSpec) -> Result<Vec<PlayOption>> {
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()?;
    let players = runtime.block_on(async {
        tokio::time::timeout(
            RESOLVE_TIMEOUT,
            episode_players_inner(spec.source.clone(), spec.episode_url.clone()),
        )
        .await
        .map_err(|_| anyhow!("La source met trop de temps à répondre."))?
    })?;
    if players.is_empty() {
        return Err(anyhow!("Aucun lecteur disponible pour cet épisode."));
    }
    Ok(players)
}

/// The same episode on another source, from the names this job was given.
fn players_elsewhere(spec: &DownloadSpec) -> Vec<PlayOption> {
    let folder = jobs()
        .lock()
        .ok()
        .and_then(|all| Some(all.iter().find(|job| job.id == spec.id)?.folder.clone()))
        .unwrap_or_default();
    let (series, season, episode) = names_of(&folder, &spec.title);
    // Without a player yet, the folder says it: "Saison 2 (VOSTFR)".
    let language = match spec.players.first() {
        Some(player) => player.language.clone(),
        None => match season.rsplit_once('(') {
            Some((_, version)) => version.trim_end_matches([')', ' ']).to_string(),
            None => return Vec::new(),
        },
    };
    let Ok(runtime) = tokio::runtime::Builder::new_current_thread().enable_all().build() else {
        return Vec::new();
    };
    runtime.block_on(super::elsewhere::look_elsewhere(
        &spec.source,
        &series,
        &season,
        &episode,
        &language,
    ))
}

/// "Frieren/Saison 2 (VOSTFR)" and "Frieren - S02E05 - Title", or a film.
fn names_of(folder: &str, title: &str) -> (String, String, String) {
    let Some((series, season)) = folder.split_once('/') else {
        return (title.to_string(), "Movie".to_string(), String::new());
    };
    let number = title
        .strip_prefix(series)
        .and_then(|rest| rest.split_once('E'))
        .map(|(_, rest)| rest.chars().take_while(char::is_ascii_digit).collect::<String>())
        .unwrap_or_default();
    (series.to_string(), season.to_string(), format!("Episode {number}"))
}

type Link = (String, Vec<(String, String)>);

/// Link of a player and the heights it offers, empty when it does not say.
fn resolve_player(source: &str, player: &PlayOption, height: u32) -> Result<(Link, Vec<u32>)> {
    #[cfg(test)]
    if tests::OFFLINE.load(std::sync::atomic::Ordering::Relaxed) {
        return Err(anyhow!("hors ligne"));
    }
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()?;
    let (stream, heights) = runtime.block_on(async {
        tokio::time::timeout(
            RESOLVE_TIMEOUT,
            async {
                let stream = resolve_play_inner(source.to_string(), player.clone()).await?;
                // A dead link, or a video disguised as pictures, must not
                // become a broken file.
                let probe =
                    probe_stream_inner(&stream.url, &stream.headers, height, 0, "").await?;
                crate::playlist_server::forget(&probe.play_url);
                let heights = probe
                    .variants
                    .iter()
                    .map(|variant| nominal_height(variant.width, variant.height))
                    .collect::<Vec<u32>>();
                Ok::<_, anyhow::Error>((stream, heights))
            },
        )
        .await
        .map_err(|_| anyhow!("le lecteur ne répond pas"))?
    })?;
    if stream.url.trim().is_empty() || stream.url.trim_start().starts_with('-') {
        return Err(anyhow!("lien vidéo invalide"));
    }
    let headers = stream
        .headers
        .into_iter()
        .map(|header| (header.name, header.value))
        .collect();
    Ok(((stream.url, headers), heights))
}

fn store_link(spec: &mut DownloadSpec, link: Link) {
    spec.url = link.0;
    spec.headers = link.1;
    spec.resolved_at = now_unix();
    if let Ok(mut all) = specs().lock() {
        if let Some(stored) = all.get_mut(&spec.id) {
            *stored = spec.clone();
        }
    }
    persist_state();
}

/// Players asked for a quality before taking the closest one.
const QUALITY_SEARCH: usize = 4;

/// Take the first player that has the wanted quality, else the one that comes
/// closest. `untried` counts those after the current one; the current one is
/// asked as well when nothing was downloaded from it yet.
///
/// What the old player gave waits on the side, see `native_download::turn_to`.
fn switch_player(spec: &mut DownloadSpec, untried: &mut usize) -> bool {
    let first = usize::from(!spec.url.is_empty());
    let last = (*untried + 1).min(spec.players.len());
    let mut dead = Vec::new();
    let mut best: Option<(u64, usize, Link, u32)> = None;
    let mut answers = 0;
    for index in first..last {
        if current_status(&spec.id) != "running" {
            return false;
        }
        let Ok((link, heights)) = resolve_player(&spec.source, &spec.players[index], spec.height)
        else {
            dead.push(index);
            continue;
        };
        answers += 1;
        let height = match spec.height {
            0 => heights.iter().copied().max().unwrap_or(0),
            wanted => native_download::closest_height(&heights, wanted).unwrap_or(0),
        };
        let distance = native_download::height_distance(height, spec.height);
        if best.as_ref().is_none_or(|(known, ..)| distance < *known) {
            best = Some((distance, index, link, height));
        }
        if distance == 0 || answers == QUALITY_SEARCH {
            break;
        }
    }
    let order = |chosen: Option<usize>| {
        let waiting: Vec<usize> = (first..last)
            .filter(|index| Some(*index) != chosen && !dead.contains(index))
            .collect();
        let rest = (0..first).chain(last..spec.players.len()).chain(dead.iter().copied());
        let count = waiting.len();
        let all: Vec<PlayOption> = chosen
            .into_iter()
            .chain(waiting)
            .chain(rest)
            .map(|index| spec.players[index].clone())
            .collect();
        (all, count)
    };
    let Some((_, index, link, height)) = best else {
        *untried = 0;
        return false;
    };
    let (players, count) = order(Some(index));
    spec.players = players;
    *untried = count;
    if height > 0 {
        // The name says what the file really is.
        if spec.height > 0 {
            spec.quality = format!("{height}p");
            spec.stem = file_stem(&spec.title, &spec.quality);
        }
        update_job(&spec.id, |job| job.quality = format!("{height}p"));
    }
    update_job(&spec.id, |job| {
        job.percent = 0.0;
        job.received = 0.0;
        job.total = 0.0;
    });
    store_link(spec, link);
    true
}

/// Two qualities of a title are two files. "Auto" keeps the plain title.
fn file_stem(title: &str, quality: &str) -> String {
    let base = sanitize_file_name(title);
    if quality.eq_ignore_ascii_case("Auto") {
        base
    } else {
        sanitize_file_name(&format!("{base} - {quality}"))
    }
}

/// The episode, in any quality.
fn already_there(folder: &Path, title: &str) -> bool {
    let base = sanitize_file_name(title);
    if find_output(folder, &base).is_some() {
        return true;
    }
    [2160, 1440, 1080, 720, 576, 480, 360, 240]
        .iter()
        .any(|height| find_output(folder, &file_stem(title, &format!("{height}p"))).is_some())
}

enum Outcome {
    Done,
    Stopped,
    Failed(String),
}

fn run_job(id: &str) {
    let Some(mut spec) = specs().lock().ok().and_then(|all| all.get(id).cloned()) else {
        finish_with_error(id, "Tâche de téléchargement introuvable.".to_string());
        return;
    };
    update_job(id, |job| job.error.clear());
    if let Err(error) = fs::create_dir_all(&spec.temp_dir) {
        eprintln!("[downloads] {error}");
        finish_with_error(id, "Dossier de téléchargement inaccessible.".to_string());
        return;
    }

    if spec.players.is_empty() && !spec.episode_url.is_empty() {
        let mut tries = 0;
        spec.players = loop {
            match find_players(&spec) {
                Ok(players) => break players,
                Err(error) => {
                    if !wait_for_connection(id, "") {
                        tries += 1;
                        if tries >= ATTEMPTS_PER_PLAYER && current_status(id) == "running" {
                            let found = players_elsewhere(&spec);
                            if !found.is_empty() {
                                break found;
                            }
                            finish_with_error(id, friendly_error(&error.to_string(), false));
                            return;
                        }
                        wait_while_running(id, Duration::from_secs(4 * u64::from(tries)));
                    }
                    if current_status(id) != "running" {
                        settle_stopped(id, &spec.temp_dir);
                        return;
                    }
                }
            }
        };
    }
    let mut untried = spec.players.len().saturating_sub(1);
    let mut attempts = 0;
    let mut second_round = false;
    let mut looked_elsewhere = false;
    let mut forgiving = false;
    let mut stale = now_unix() - spec.resolved_at > LINK_LIFETIME_SECONDS;
    // The furthest this player went, in bytes: a host that always starts again
    // from zero must not be asked for ever.
    let mut furthest = job_received(id);
    loop {
        let outcome = if spec.url.is_empty() && !spec.players.is_empty() {
            // Not started yet: look for the wanted quality among the players.
            if switch_player(&mut spec, &mut untried) {
                run_download(&spec, forgiving)
            } else {
                Outcome::Failed("aucun lecteur ne répond".to_string())
            }
        } else if stale && !spec.players.is_empty() {
            match resolve_player(&spec.source, &spec.players[0], spec.height) {
                Ok((link, _)) => {
                    store_link(&mut spec, link);
                    run_download(&spec, forgiving)
                }
                Err(error) => Outcome::Failed(error.to_string()),
            }
        } else {
            run_download(&spec, forgiving)
        };
        // A pause pressed at the very end must not hide a finished file.
        if matches!(outcome, Outcome::Done)
            && matches!(current_status(id).as_str(), "running" | "pausing" | "queued")
        {
            complete_job(id, &spec);
            return;
        }
        if current_status(id) != "running" {
            settle_stopped(id, &spec.temp_dir);
            return;
        }
        let error = match outcome {
            Outcome::Done | Outcome::Stopped => return,
            Outcome::Failed(error) => error,
        };

        // Whatever was said, the next try starts from a fresh link. A bad
        // connection does not need one more page to load.
        let unsaid = unsaid(&error);
        let old = now_unix() - spec.resolved_at > LINK_LIFETIME_SECONDS;
        stale = !unsaid || attempts % 2 == 1 || old;
        if wait_for_connection(id, &spec.url) {
            if current_status(id) != "running" {
                settle_stopped(id, &spec.temp_dir);
                return;
            }
            // They only seemed dead. Another network may want another link.
            stale = true;
            untried = spec.players.len().saturating_sub(1);
            continue;
        }
        let reached = job_received(id);
        if reached > furthest + PROGRESS {
            furthest = reached;
            attempts = 0;
        }
        attempts += 1;
        // The resolver had nothing better than the player page itself.
        let unresolved = spec
            .players
            .first()
            .is_some_and(|player| player.url == spec.url && !is_media_url(&spec.url));
        // Never resolved so far (season download): do not insist on a dead one.
        let unresolved = unresolved || spec.url.is_empty();
        let full = error.contains("No space left")
            || error.contains("os error 28")
            || error.contains(native_download::NO_SPACE);
        if full && native_download::drop_asides(&spec.temp_dir) {
            // What waited there took the room.
            continue;
        }
        let hopeless = hopeless(&error) && untried > 0;
        // Changing of player would not make the connection better, and would
        // start the video again from its beginning.
        let weak = unsaid && furthest > 0.0 && !steady();
        let most = if weak { ATTEMPTS_WHEN_WEAK } else { ATTEMPTS_PER_PLAYER };
        if attempts < most && !(unresolved && untried > 0) && !full && !hopeless {
            update_job(id, |job| {
                job.speed = if weak { OFFLINE_MESSAGE.to_string() } else { String::new() };
                job.eta.clear();
            });
            wait_while_running(id, Duration::from_secs((4 * u64::from(attempts)).min(20)));
        } else {
            let mut switched = !full && switch_player(&mut spec, &mut untried);
            if !switched && !full && !second_round && current_status(id) == "running" {
                // A busy host refuses everybody for a moment: once more.
                second_round = true;
                untried = spec.players.len();
                wait_while_running(id, Duration::from_secs(20));
                kept_first(&mut spec);
                switched = switch_player(&mut spec, &mut untried);
            }
            if !switched && !full && !looked_elsewhere && current_status(id) == "running" {
                looked_elsewhere = true;
                let mut found = players_elsewhere(&spec);
                found.retain(|new| !spec.players.iter().any(|known| known.url == new.url));
                if !found.is_empty() {
                    // The first place is the one of the player that just
                    // failed; the others wait behind for a later try.
                    untried = found.len();
                    let at = spec.players.len().min(1);
                    spec.players.splice(at..at, found);
                    switched = switch_player(&mut spec, &mut untried);
                }
            }
            if !switched && !full && !forgiving && !spec.players.is_empty() {
                // The last chance: the same players, without the pieces that
                // nobody gives.
                forgiving = true;
                untried = spec.players.len();
                kept_first(&mut spec);
                switched = switch_player(&mut spec, &mut untried);
            }
            if !switched {
                if current_status(id) == "running" {
                    finish_with_error(id, friendly_error(&error, spec.players.is_empty()));
                } else {
                    settle_stopped(id, &spec.temp_dir);
                }
                return;
            }
            attempts = 0;
            stale = false;
            furthest = 0.0;
        }
        if current_status(id) != "running" {
            settle_stopped(id, &spec.temp_dir);
            return;
        }
    }
}

/// The player that had given the most is the first one asked again.
fn kept_first(spec: &mut DownloadSpec) {
    let temp_dir = spec.temp_dir.clone();
    if let Some(others) = spec.players.get_mut(1..) {
        others.sort_by_key(|player| !native_download::has_aside(&temp_dir, &name_of(player)));
    }
}

fn is_media_url(url: &str) -> bool {
    let path = url.split(['?', '#']).next().unwrap_or("").to_ascii_lowercase();
    [".m3u8", ".mpd", ".mp4", ".mkv", ".webm", ".m4v", ".mov", ".ts"]
        .iter()
        .any(|extension| path.ends_with(extension))
}

fn friendly_error(error: &str, unknown_player: bool) -> String {
    let error = error.trim();
    if error.contains("No space left") {
        return "Disque plein : libère de la place puis réessaie.".to_string();
    }
    if unknown_player && (error.contains("403") || error.contains("404") || error.contains("410")) {
        return "Le lien a expiré. Supprime cette tâche et relance le téléchargement depuis la fiche."
            .to_string();
    }
    plain_reason(error)
}

/// One sentence for the viewer. What the tools and the network say is technical:
/// it goes to the journal, never on the screen.
fn plain_reason(error: &str) -> String {
    let lower = error.to_lowercase();
    let says = |words: &[&str]| words.iter().any(|word| lower.contains(word));
    let technical = error.lines().count() > 1
        || error.chars().count() > 160
        || error.contains(['{', '<', '[', '`'])
        || says(&[
            "error", "warning", "traceback", "://", "http ", "request failed", "exit code",
            "failed to", "unable to", "panicked", "invalid", "timed out",
        ]);
    if !technical && !error.is_empty() {
        return error.to_string();
    }
    if !error.is_empty() {
        eprintln!("[downloads] {error}");
    }
    let reason = if says(&["timed out", "timeout"]) {
        "Le serveur met trop de temps à répondre."
    } else if says(&["error sending", "connect", "dns", "reset", "resolve", "network"]) {
        "Le serveur est injoignable pour le moment."
    } else if says(&["401", "403", "404", "410", "forbidden", "not found", "unsupported url"]) {
        "Aucun lecteur ne donne ce fichier pour le moment."
    } else if says(&["permission denied", "read-only", "os error 13", "os error 30"]) {
        "Impossible d'écrire dans le dossier de téléchargement."
    } else {
        "Le téléchargement n'a pas pu se terminer."
    };
    reason.to_string()
}

fn complete_job(id: &str, spec: &DownloadSpec) {
    let path = find_output(&spec.out_dir, &spec.stem).filter(|path| {
        Path::new(path)
            .metadata()
            .map(|metadata| metadata.len() > 0)
            .unwrap_or(false)
    });
    let Some(path) = path.filter(|path| is_video(Path::new(path))) else {
        finish_with_error(id, "Le fichier téléchargé est vide ou abîmé.".to_string());
        return;
    };
    remove_temp_dir(&spec.temp_dir);
    update_job(id, |job| {
        job.status = "completed".to_string();
        job.percent = 100.0;
        job.speed.clear();
        job.eta.clear();
        job.total = fs::metadata(&path).map_or(0.0, |file| file.len() as f64);
        job.received = job.total;
        job.path = path.clone();
        job.error.clear();
    });
    // Its players stay known: a file damaged later can be repaired.
    persist_state();
    let (folder, title) = jobs()
        .lock()
        .ok()
        .and_then(|all| {
            let job = all.iter().find(|job| job.id == id)?;
            Some((job.folder.clone(), job.title.clone()))
        })
        .unwrap_or_default();
    // One notice per series, the last episode replacing the others.
    let series = folder.split('/').next().filter(|_| folder.contains('/'));
    let ready = if super::language::language_prefs().interface == "en" {
        "Ready to watch"
    } else {
        "Prêt à regarder"
    };
    match series {
        Some(series) => android::tell_finished(series, &format!("{title} · {ready}")),
        None => android::tell_finished(&title, ready),
    }
    super::sidecar::fetch(PathBuf::from(path), folder, title);
}

/// Whether a file starts like a video: MP4, MPEG-TS, Matroska or AVI.
fn is_video(path: &Path) -> bool {
    use std::io::Read;
    let mut start = Vec::new();
    let read = fs::File::open(path)
        .and_then(|file| file.take(400).read_to_end(&mut start));
    read.is_ok() && looks_like_video(&start)
}

fn looks_like_video(start: &[u8]) -> bool {
    let transport = start.first() == Some(&0x47) && start.get(188).is_none_or(|b| *b == 0x47);
    let boxes: [&[u8]; 6] = [b"ftyp", b"styp", b"moov", b"free", b"wide", b"skip"];
    start.get(4..8).is_some_and(|name| boxes.contains(&name))
        || transport
        || start.starts_with(&[0x1A, 0x45, 0xDF, 0xA3])
        || start.starts_with(b"RIFF")
}

/// Kill yt-dlp and the ffmpeg it may have started.
fn kill_tree(child: &mut Child) {
    #[cfg(unix)]
    let _ = Command::new("kill")
        .args(["-KILL", "--", &format!("-{}", child.id())])
        .stderr(Stdio::null())
        .status();
    #[cfg(windows)]
    let _ = Command::new("taskkill")
        .args(["/F", "/T", "/PID", &child.id().to_string()])
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status();
    let _ = child.kill();
}

fn ytdlp_arguments(spec: &DownloadSpec) -> Vec<String> {
    let mut arguments: Vec<String> = [
        "--ignore-config",
        "--no-warnings",
        "--newline",
        "--no-playlist",
        "--continue",
        "--no-overwrites",
        "--downloader",
        "native",
        // One at a time: with several, a paused download could resume past a
        // fragment that never came, and the video had a hole.
        "--concurrent-fragments",
        "1",
        "--abort-on-unavailable-fragments",
        "--fragment-retries",
        "10",
        "--retries",
        "10",
        "--file-access-retries",
        "10",
        "--retry-sleep",
        "http:exp=1:10",
        "--retry-sleep",
        "fragment:exp=1:10",
        "--socket-timeout",
        "30",
        "--merge-output-format",
        "mp4",
        "--no-colors",
        "--progress-template",
        "download:progress:%(progress.downloaded_bytes)s|%(progress.total_bytes_estimate)s|%(progress._percent_str)s|%(progress._speed_str)s|%(progress._eta_str)s|%(progress.fragment_index)s|%(progress.fragment_count)s",
    ]
    .map(str::to_string)
    .to_vec();
    if limits::speed_limit() > 0 {
        arguments.push("--limit-rate".to_string());
        arguments.push(limits::speed_limit().to_string());
    }
    if spec.height > 0 {
        // Select inside the master playlist: a variant link alone would lose
        // an audio track published separately.
        let height = spec.height;
        arguments.push("-f".to_string());
        arguments.push(format!(
            "bv*[height={height}]+ba/b[height={height}]/bv*[height<={height}]+ba/b[height<={height}]/bv*+ba/b"
        ));
    }
    // "%" starts a field in a yt-dlp template.
    let literal = |path: String| path.replace('%', "%%");
    arguments.extend([
        "-P".to_string(),
        format!("home:{}", spec.out_dir.display()),
        "-P".to_string(),
        format!("temp:{}", spec.temp_dir.display()),
        "-o".to_string(),
        format!("{}.%(ext)s", literal(spec.stem.clone())),
    ]);
    for (name, value) in &spec.headers {
        let value = value.replace(['\r', '\n'], " ");
        if !value.trim().is_empty() {
            arguments.push("--add-header".to_string());
            arguments.push(format!("{name}: {value}"));
        }
    }
    arguments.push("--".to_string());
    arguments.push(spec.url.clone());
    arguments
}

/// yt-dlp does not exist on phones.
fn only_native() -> bool {
    cfg!(any(target_os = "android", target_os = "ios"))
        || std::env::var("FREEFLIX_NATIVE_DOWNLOADS").is_ok_and(|value| value == "1")
}

/// Pieces left by yt-dlp: only it can continue them.
fn started_by_ytdlp(temp_dir: &Path, player: &str) -> bool {
    native_download::belongs_to(temp_dir, player) && fs::read_dir(temp_dir).is_ok_and(|entries| {
        entries.flatten().any(|entry| {
            let name = entry.file_name().to_string_lossy().into_owned();
            name.ends_with(".ytdl") || name.contains(".part-Frag") || name.contains(".mp4.part")
        })
    })
}

/// The built-in downloader asks like a browser and never loses the sound; the
/// pages and formats it does not know are for yt-dlp.
///
/// `forgiving` accepts the few pieces that no host has any more.
/// What was received must be a video: another player will do better than a
/// page or a picture under the name of a film.
fn run_download(spec: &DownloadSpec, forgiving: bool) -> Outcome {
    let outcome = receive(spec, forgiving);
    if matches!(outcome, Outcome::Done) {
        if let Some(path) = find_output(&spec.out_dir, &spec.stem) {
            if !is_video(Path::new(&path)) {
                let _ = fs::remove_file(path);
                return Outcome::Failed(NOT_A_VIDEO.to_string());
            }
        }
    }
    outcome
}

const NOT_A_VIDEO: &str = "le fichier reçu n'est pas une vidéo";

/// Asking this player again would give the same thing.
fn hopeless(error: &str) -> bool {
    [NOT_A_VIDEO, "ce lecteur envoie des images", "est protégée", "est en direct"]
        .iter()
        .any(|reason| error.contains(reason))
}

fn receive(spec: &DownloadSpec, forgiving: bool) -> Outcome {
    if only_native() {
        return run_native(spec, forgiving);
    }
    let path = spec.url.split(['?', '#']).next().unwrap_or("").to_ascii_lowercase();
    if !is_media_url(&spec.url) || path.ends_with(".mpd") || started_by_ytdlp(&spec.temp_dir, &player_key(spec)) {
        return match run_ytdlp(spec) {
            Outcome::Failed(error) if !error.contains("No space left") => {
                match run_native(spec, forgiving) {
                    Outcome::Failed(_) => Outcome::Failed(error),
                    other => other,
                }
            }
            other => other,
        };
    }
    run_native(spec, forgiving)
}

/// The player a download comes from, whatever its link of the moment.
fn player_key(spec: &DownloadSpec) -> String {
    spec.players.first().map(name_of).unwrap_or_default()
}

fn name_of(player: &PlayOption) -> String {
    format!("{} {}", player.name, player.url).replace('\n', " ")
}

fn run_native(spec: &DownloadSpec, forgiving: bool) -> Outcome {
    let id = spec.id.as_str();
    let saved = Mutex::new(Instant::now());
    let player = player_key(spec);
    let request = native_download::Request {
        forgiving,
        player: &player,
        url: &spec.url,
        headers: &spec.headers,
        height: spec.height,
        temp_dir: &spec.temp_dir,
        out_dir: &spec.out_dir,
        stem: &spec.stem,
    };
    let result = native_download::download(
        &request,
        &|| current_status(id) == "running",
        &|report| {
            update_job(id, |job| {
                if job.status == "running" {
                    job.percent = report.percent.clamp(0.0, 99.0);
                    job.received = report.received as f64;
                    job.total = report.total as f64;
                    let complete = report.percent >= 100.0;
                    job.speed = if complete {
                        JOINING_MESSAGE.to_string()
                    } else {
                        format_speed(report.speed)
                    };
                    let left = report.seconds_left().filter(|_| !complete);
                    job.eta = left.map(format_seconds).unwrap_or_default();
                }
            });
            show_downloads(false);
            if let Ok(mut saved) = saved.lock() {
                if saved.elapsed() > Duration::from_secs(10) {
                    *saved = Instant::now();
                    persist_state();
                }
            }
        },
    );
    match result {
        Ok(true) => Outcome::Done,
        Ok(false) => Outcome::Stopped,
        Err(error) => Outcome::Failed(error.to_string()),
    }
}

fn format_speed(bytes_per_second: f64) -> String {
    if bytes_per_second <= 0.0 {
        String::new()
    } else if bytes_per_second < 1e6 {
        format!("{:.0} Ko/s", bytes_per_second / 1e3)
    } else {
        format!("{:.1} Mo/s", bytes_per_second / 1e6)
    }
}

fn format_seconds(seconds: f64) -> String {
    let seconds = seconds.round() as u64;
    if seconds >= 3600 {
        format!("{}:{:02}:{:02}", seconds / 3600, seconds / 60 % 60, seconds % 60)
    } else {
        format!("{:02}:{:02}", seconds / 60, seconds % 60)
    }
}

/// One yt-dlp run. A run resumes the fragments left by the previous one.
fn run_ytdlp(spec: &DownloadSpec) -> Outcome {
    let id = spec.id.as_str();
    if spec.url.trim().is_empty() || spec.url.trim_start().starts_with('-') {
        return Outcome::Failed("URL de téléchargement invalide.".to_string());
    }
    if let Err(error) = native_download::turn_to(&spec.temp_dir, &player_key(spec), "yt-dlp", true) {
        return Outcome::Failed(error.to_string());
    }
    let mut command = Command::new(find_tool("yt-dlp"));
    command
        .args(ytdlp_arguments(spec))
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt;
        command.process_group(0);
    }
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        // CREATE_NO_WINDOW: no console flashing over the app.
        command.creation_flags(0x0800_0000);
    }
    let mut child = match command.spawn() {
        Ok(child) => child,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            return run_native(spec, false)
        }
        Err(error) => {
            // Blocked or damaged: the built-in one does most of the work.
            eprintln!("[downloads] yt-dlp: {error}");
            return run_native(spec, false);
        }
    };
    let stdout = child.stdout.take();
    let stderr = child.stderr.take();
    let stdout_id = id.to_string();
    let stdout_thread = thread::spawn(move || {
        if let Some(stdout) = stdout {
            for line in BufReader::new(stdout).lines().map_while(|line| line.ok()) {
                parse_progress(&line, &stdout_id);
            }
        }
    });
    let stderr_thread = thread::spawn(move || {
        let mut lines = Vec::new();
        if let Some(stderr) = stderr {
            for line in BufReader::new(stderr).lines().map_while(|line| line.ok()) {
                if !line.trim().is_empty() {
                    lines.push(line);
                    if lines.len() > 20 {
                        lines.remove(0);
                    }
                }
            }
        }
        lines
    });

    let mut stopped = false;
    let mut saved_at = Instant::now();
    let mut saved_percent = job_percent(id);
    let success = loop {
        match child.try_wait() {
            Ok(Some(status)) => break status.success(),
            Ok(None) => {}
            Err(_) => {
                kill_tree(&mut child);
                break false;
            }
        }
        // Checked here rather than from the UI: a pause can never slip in
        // between the launch of the process and its registration.
        if current_status(id) != "running" {
            stopped = true;
            kill_tree(&mut child);
            let _ = child.wait();
            break false;
        }
        if saved_at.elapsed() > Duration::from_secs(10) {
            saved_at = Instant::now();
            let percent = job_percent(id);
            if percent != saved_percent {
                saved_percent = percent;
                persist_state();
            }
        }
        thread::sleep(Duration::from_millis(200));
    };
    let _ = stdout_thread.join();
    let errors = stderr_thread.join().unwrap_or_default();
    if stopped {
        Outcome::Stopped
    } else if success {
        Outcome::Done
    } else {
        Outcome::Failed(errors.join("\n"))
    }
}

/// Queue the download of an already resolved stream. `players` lists the
/// players able to serve it, the resolved one first: they renew an expired
/// link and replace a dead host. `height` picks a quality in a master playlist
/// (0 for the best). Returns the job id; progress is polled through
/// `download_jobs`.
#[allow(clippy::too_many_arguments)]
pub fn start_download(
    source: String,
    players: Vec<PlayOption>,
    height: u32,
    url: String,
    headers: Vec<Header>,
    title: String,
    subfolder: String,
    quality: String,
    image: String,
) -> Result<String> {
    // Without a link, the players are asked when its turn comes.
    if url.trim().is_empty() && players.is_empty() {
        return Err(anyhow!("URL de téléchargement vide"));
    }
    let id =
        enqueue(source, players, String::new(), height, url, headers, title, subfolder, quality, image);
    persist_state();
    pump_queue();
    id
}

/// Queue every episode of a season that is neither there nor already queued.
/// The links are only looked up when their turn comes: they would expire
/// while waiting. Returns the number of episodes added.
pub fn download_season(
    source: String,
    episodes: Vec<EpisodeOption>,
    subfolder: String,
    height: u32,
    image: String,
) -> Result<u32> {
    let quality = if height > 0 {
        format!("{height}p")
    } else {
        "Auto".to_string()
    };
    let folder = folder_name(&subfolder);
    let mut added = 0;
    let mut failed = None;
    for episode in episodes {
        let known = jobs()
            .lock()
            .map(|all| {
                all.iter().any(|job| {
                    job.folder == folder
                        && job.title == episode.title.trim()
                        && matches!(job.status.as_str(), "queued" | "running" | "pausing" | "completed")
                        && (job.status != "completed" || Path::new(&job.path).exists())
                })
            })
            .unwrap_or(false);
        if known || already_there(&downloads_root().join(&folder), &episode.title) {
            continue;
        }
        let queued = enqueue(
            source.clone(),
            episode.players,
            episode.url,
            height,
            String::new(),
            Vec::new(),
            episode.title,
            subfolder.clone(),
            quality.clone(),
            image.clone(),
        );
        if let Err(error) = queued {
            failed = Some(error);
            break;
        }
        added += 1;
    }
    persist_state();
    pump_queue();
    match failed {
        Some(error) if added == 0 => Err(error),
        _ => Ok(added),
    }
}

/// Add it to the list; the caller writes the list and starts the queue, once.
#[allow(clippy::too_many_arguments)]
fn enqueue(
    source: String,
    players: Vec<PlayOption>,
    episode_url: String,
    height: u32,
    url: String,
    headers: Vec<Header>,
    title: String,
    subfolder: String,
    quality: String,
    image: String,
) -> Result<String> {
    if url.trim_start().starts_with('-') {
        return Err(anyhow!("URL de téléchargement invalide"));
    }
    let id = new_id();
    let safe_subfolder = folder_name(&subfolder);
    let out_dir = if subfolder.trim().is_empty() {
        downloads_root()
    } else {
        downloads_root().join(&safe_subfolder)
    };
    fs::create_dir_all(&out_dir)?;
    let title = if title.trim().is_empty() {
        "video".to_string()
    } else {
        title.trim().to_string()
    };
    let quality = if quality.trim().is_empty() {
        "Auto".to_string()
    } else {
        quality
    };
    // Keep two qualities of the same title distinct instead of silently
    // reusing the first file. "Auto" keeps the clean title filename.
    let stem = file_stem(&title, &quality);

    // Asking twice for the same file resumes the first job.
    let duplicate = specs().lock().ok().and_then(|all| {
        all.values()
            .find(|spec| spec.out_dir == out_dir && spec.stem == stem)
            .map(|spec| spec.id.clone())
    });
    if let Some(existing) = duplicate {
        if !current_status(&existing).is_empty() {
            if let Ok(mut all) = specs().lock() {
                if let Some(spec) = all.get_mut(&existing) {
                    // A job from an older version has no player to renew it.
                    if spec.players.is_empty() {
                        spec.players = players;
                        spec.source = source;
                        spec.height = height;
                    }
                }
            }
            // Finished, then deleted by hand: it is asked for again.
            if let Ok(mut all) = jobs().lock() {
                if let Some(job) = all.iter_mut().find(|job| job.id == existing) {
                    judge(job);
                }
            }
            clear_damaged(&existing);
            update_job(&existing, resume);
            return Ok(existing);
        }
    }

    let folder = if subfolder.trim().is_empty() {
        String::new()
    } else {
        safe_subfolder
    };
    if let Some(existing) = find_output(&out_dir, &stem) {
        let listed = jobs().lock().ok().and_then(|all| {
            all.iter()
                .find(|job| job.status == "completed" && job.path == existing)
                .map(|job| job.id.clone())
        });
        if let Some(id) = listed {
            return Ok(id);
        }
        let size = fs::metadata(&existing).map_or(0.0, |file| file.len() as f64);
        jobs()
            .lock()
            .map_err(|_| anyhow!("état des téléchargements verrouillé"))?
            .insert(
                0,
                DownloadJob {
                    id: id.clone(),
                    title,
                    folder,
                    status: "completed".to_string(),
                    percent: 100.0,
                    speed: String::new(),
                    eta: String::new(),
                    received: size,
                    total: size,
                    path: existing,
                    error: String::new(),
                    quality,
                    image,
                    source: source.clone(),
                    watched: false,
                    created_at: now_unix(),
                },
            );
        return Ok(id);
    }

    let temp_dir = out_dir.join(".temp").join(&id);
    fs::create_dir_all(&temp_dir)?;
    let unresolved = url.is_empty();
    let converted_headers = headers
        .into_iter()
        .map(|header| (header.name, header.value))
        .collect();
    specs()
        .lock()
        .map_err(|_| anyhow!("état des téléchargements verrouillé"))?
        .insert(
            id.clone(),
            DownloadSpec {
                id: id.clone(),
                url,
                headers: converted_headers,
                title: title.clone(),
                quality: quality.clone(),
                out_dir,
                temp_dir,
                stem,
                source: source.clone(),
                players,
                episode_url,
                height,
                // Without a link yet, the worker starts by asking for one.
                resolved_at: if unresolved { 0 } else { now_unix() },
            },
        );
    jobs()
        .lock()
        .map_err(|_| anyhow!("état des téléchargements verrouillé"))?
        .insert(
            0,
            DownloadJob {
                id: id.clone(),
                title,
                folder,
                status: "queued".to_string(),
                percent: 0.0,
                speed: String::new(),
                eta: String::new(),
                received: 0.0,
                total: 0.0,
                path: String::new(),
                error: String::new(),
                quality,
                image,
                source: source.clone(),
                watched: false,
                created_at: now_unix(),
            },
        );
    Ok(id)
}

pub fn download_jobs() -> Vec<DownloadJob> {
    let mut all = jobs().lock().map(|all| all.clone()).unwrap_or_default();
    all.sort_by(|left, right| right.created_at.cmp(&left.created_at));
    all
}

/// `held` stops everything until it is lifted: a phone that left the Wi-Fi.
/// `folder` is empty for the usual one; false when it cannot be written.
#[flutter_rust_bridge::frb(sync)]
pub fn set_download_options(
    parallel: u32,
    kilobytes_per_second: u32,
    held: bool,
    folder: String,
) -> bool {
    limits::set(parallel as usize, u64::from(kilobytes_per_second) * 1000, held);
    let folder = folder.trim().to_string();
    let usable = folder.is_empty() || {
        let path = Path::new(&folder);
        path.is_absolute() && fs::create_dir_all(path).is_ok() && writable(path)
    };
    if let Ok(mut chosen) = CHOSEN_ROOT.lock() {
        *chosen = if usable { folder } else { String::new() };
    }
    if held {
        // The workers see it, keep their pieces and leave.
        for job in download_jobs() {
            if job.status == "running" {
                update_job(&job.id, |job| {
                    job.status = "queued".to_string();
                    job.speed.clear();
                    job.eta.clear();
                });
            }
        }
        persist_state();
    }
    thread::spawn(pump_queue);
    usable
}

fn writable(folder: &Path) -> bool {
    let probe = folder.join(".freeflix");
    let written = fs::write(&probe, b"").is_ok();
    let _ = fs::remove_file(probe);
    written
}

/// Where the videos go.
#[flutter_rust_bridge::frb(sync)]
pub fn download_folder() -> String {
    downloads_root().to_string_lossy().into_owned()
}

/// Bytes left where the videos go, 0 when unknown.
#[flutter_rust_bridge::frb(sync)]
pub fn download_space_left() -> f64 {
    limits::free_space(&downloads_root()).unwrap_or(0) as f64
}

/// Bytes of the whole disk where the videos go, 0 when unknown.
#[flutter_rust_bridge::frb(sync)]
pub fn download_space_total() -> f64 {
    limits::whole_space(&downloads_root()).unwrap_or(0) as f64
}

/// Bytes downloaded since the application started.
#[flutter_rust_bridge::frb(sync)]
pub fn downloaded_bytes() -> f64 {
    limits::received() as f64
}

const DAMAGED: &str = "Ce fichier a disparu ou est abîmé : relance-le pour le réparer.";

/// Look at the finished videos: one that was cut or deleted is said so, and
/// is downloaded again on demand. One that came back, with its disk, is fine.
pub fn check_downloads() {
    let known: HashSet<String> = specs()
        .lock()
        .map(|all| all.keys().cloned().collect())
        .unwrap_or_default();
    let mut changed = false;
    if let Ok(mut all) = jobs().lock() {
        for job in all.iter_mut().filter(|job| known.contains(&job.id)) {
            changed |= judge(job);
        }
    }
    if changed {
        persist_state();
    }
}

fn judge(job: &mut DownloadJob) -> bool {
    let whole = || {
        let path = Path::new(&job.path);
        let size = fs::metadata(path).map_or(0.0, |file| file.len() as f64);
        size > 0.0 && size >= job.total && is_video(path)
    };
    if job.status == "completed" && !whole() {
        job.status = "error".to_string();
        job.error = DAMAGED.to_string();
        return true;
    }
    if job.status == "error" && job.error == DAMAGED && whole() {
        job.status = "completed".to_string();
        job.error.clear();
        return true;
    }
    false
}

/// The damaged file leaves its place to the new one.
fn clear_damaged(id: &str) {
    let path = jobs().lock().ok().and_then(|mut all| {
        let job = all.iter_mut().find(|job| job.id == id && job.error == DAMAGED)?;
        job.percent = 0.0;
        job.received = 0.0;
        Some(std::mem::take(&mut job.path))
    });
    if let Some((_, file)) = path.and_then(|path| safe_download_path(Path::new(&path))) {
        let _ = fs::remove_file(file);
    }
}

/// Make a downloaded video readable from start to end when its clock starts
/// again in the middle. True when the file was changed. Slow for a long video.
pub fn repair_video(path: String) -> Result<bool> {
    let Some((_, file)) = safe_download_path(Path::new(&path)) else {
        return Ok(false);
    };
    crate::clock::repair(&file)
}

pub fn pause_all_downloads() {
    // All at once: one by one, a waiting one would start in the meantime.
    if let Ok(mut all) = jobs().lock() {
        all.iter_mut().for_each(pause);
    }
    persist_state();
    pump_queue();
}

pub fn resume_all_downloads() {
    let stopped: Vec<String> = download_jobs()
        .into_iter()
        .filter(|job| matches!(job.status.as_str(), "paused" | "pausing" | "error"))
        .map(|job| job.id)
        .collect();
    for id in &stopped {
        clear_damaged(id);
        update_job(id, resume);
    }
    persist_state();
    pump_queue();
}

/// Next in line, before the others that wait.
pub fn download_first(id: String) {
    if let Ok(mut all) = jobs().lock() {
        if let Some(index) = all.iter().position(|job| job.id == id) {
            // The queue is read from the end.
            let job = all.remove(index);
            all.push(job);
        }
    }
    persist_state();
}

pub fn mark_download_watched(path: String) {
    let found = jobs().lock().ok().and_then(|mut all| {
        let job = all.iter_mut().find(|job| job.path == path && !job.watched)?;
        job.watched = true;
        Some(())
    });
    if found.is_some() {
        persist_state();
    }
}

/// List again the videos of the folder that the application forgot, after a
/// new installation for example. Returns how many.
pub fn find_forgotten_downloads() -> u32 {
    let root = downloads_root();
    let mut files = Vec::new();
    collect_videos(&root, 0, &mut files);
    let mut added = 0;
    if let Ok(mut all) = jobs().lock() {
        for path in files {
            let name = path.to_string_lossy().into_owned();
            if all.iter().any(|job| job.path == name) || !is_video(&path) {
                continue;
            }
            let Some(mut job) = forgotten_job(&root, &path) else {
                continue;
            };
            let known = all.iter().find(|other| other.folder == job.folder);
            job.image = known.map(|other| other.image.clone()).unwrap_or_default();
            all.insert(0, job);
            added += 1;
        }
    }
    if added > 0 {
        persist_state();
    }
    added
}

fn collect_videos(folder: &Path, depth: usize, files: &mut Vec<PathBuf>) {
    let Ok(entries) = fs::read_dir(folder) else {
        return;
    };
    for path in entries.flatten().map(|entry| entry.path()) {
        let name = path.file_name().unwrap_or_default().to_string_lossy();
        // `.temp` holds what is still being downloaded.
        if name.starts_with('.') {
            continue;
        }
        if path.is_dir() {
            if depth < 3 {
                collect_videos(&path, depth + 1, files);
            }
        } else if path.extension().is_some_and(|extension| {
            VIDEO_EXTENSIONS.contains(&extension.to_string_lossy().to_lowercase().as_str())
        }) {
            files.push(path);
        }
    }
}

fn forgotten_job(root: &Path, path: &Path) -> Option<DownloadJob> {
    let stem = path.file_stem()?.to_string_lossy().into_owned();
    let folder = path
        .parent()?
        .strip_prefix(root)
        .ok()?
        .components()
        .map(|part| part.as_os_str().to_string_lossy().into_owned())
        .collect::<Vec<_>>()
        .join("/");
    // "Titre - 1080p"
    let (title, quality) = match stem.rsplit_once(" - ") {
        Some((title, end))
            if end.strip_suffix('p').is_some_and(|rows| rows.parse::<u32>().is_ok()) =>
        {
            (title.to_string(), end.to_string())
        }
        _ => (stem, String::new()),
    };
    let data = fs::metadata(path).ok()?;
    let created_at = data
        .modified()
        .ok()
        .and_then(|time| time.duration_since(UNIX_EPOCH).ok())
        .map_or(0, |age| age.as_secs() as i64);
    Some(DownloadJob {
        id: new_id(),
        title,
        folder,
        status: "completed".to_string(),
        percent: 100.0,
        speed: String::new(),
        eta: String::new(),
        received: data.len() as f64,
        total: data.len() as f64,
        path: path.to_string_lossy().into_owned(),
        error: String::new(),
        quality,
        image: String::new(),
        source: String::new(),
        watched: false,
        created_at,
    })
}

pub fn pause_download(id: String) {
    update_job_and_persist(&id, pause);
    pump_queue();
}

fn pause(job: &mut DownloadJob) {
    // The worker stops yt-dlp, then turns "pausing" into "paused".
    match job.status.as_str() {
        "running" => job.status = "pausing".to_string(),
        "queued" => job.status = "paused".to_string(),
        _ => return,
    }
    job.speed.clear();
    job.eta.clear();
}

pub fn resume_download(id: String) {
    clear_damaged(&id);
    update_job_and_persist(&id, resume);
    pump_queue();
}

fn resume(job: &mut DownloadJob) {
    // One that is still stopping starts again once it has.
    if matches!(job.status.as_str(), "error" | "paused" | "pausing" | "cancelled") {
        job.error.clear();
        job.status = "queued".to_string();
    }
}

fn is_active(id: &str) -> bool {
    active().lock().map(|all| all.contains(id)).unwrap_or(false)
}

/// Drop the partial files, unless a worker still owns them: it does it itself
/// once yt-dlp has stopped.
fn discard_partial(id: &str) {
    if is_active(id) {
        return;
    }
    let temp_dir = specs()
        .lock()
        .ok()
        .and_then(|all| all.get(id).map(|spec| spec.temp_dir.clone()));
    if let Some(temp_dir) = temp_dir {
        remove_temp_dir(&temp_dir);
    }
}

pub fn cancel_download(id: String) {
    update_job_and_persist(&id, |job| {
        if matches!(
            job.status.as_str(),
            "queued" | "running" | "pausing" | "paused" | "error"
        ) {
            job.status = "cancelled".to_string();
            job.percent = 0.0;
            job.speed.clear();
            job.eta.clear();
            job.error.clear();
        }
    });
    if current_status(&id) == "cancelled" {
        discard_partial(&id);
    }
    pump_queue();
}

/// Remove a job, optionally deleting its completed file. Files outside the
/// FreeFlix Downloads root are never deleted.
pub fn remove_download(id: String, delete_file: bool) -> Result<()> {
    if !delete_file {
        cancel_download(id.clone());
        if let Ok(mut all) = jobs().lock() {
            all.retain(|job| job.id != id);
        }
        if let Ok(mut all) = specs().lock() {
            all.remove(&id);
        }
        persist_state();
        return Ok(());
    }
    let path = jobs()
        .lock()
        .ok()
        .and_then(|all| all.iter().find(|job| job.id == id).map(|job| job.path.clone()))
        .unwrap_or_default();
    cancel_download(id.clone());
    if !path.is_empty() {
        let path = PathBuf::from(&path);
        if let Some((root, target)) = safe_download_path(&path) {
            if target.is_file() {
                fs::remove_file(&target)?;
                super::sidecar::remove(&target);
                // An empty season folder has no use left.
                let folders = target.ancestors().skip(1);
                for folder in folders.take_while(|folder| *folder != root) {
                    // `.temp` is ours, and only goes when it is empty too.
                    let _ = fs::remove_dir(folder.join(".temp"));
                    if fs::remove_dir(folder).is_err() {
                        break;
                    }
                }
            }
        }
    }
    if let Ok(mut all) = jobs().lock() {
        all.retain(|job| job.id != id);
    }
    if let Ok(mut all) = specs().lock() {
        all.remove(&id);
    }
    persist_state();
    Ok(())
}

#[cfg(test)]
mod tests {
    /// Tries again within a second instead of minutes.
    pub(super) static HURRY: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
    pub(super) static WEAK: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
    pub(super) static OFFLINE: std::sync::atomic::AtomicBool =
        std::sync::atomic::AtomicBool::new(false);
    use super::*;

    static TEST_ENV_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());

    fn lock_env() -> std::sync::MutexGuard<'static, ()> {
        TEST_ENV_LOCK
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    #[test]
    fn nobody_reads_the_words_of_a_tool() {
        let raw = [
            "WARNING: [generic] Falling back\nERROR: [generic] Unable to download webpage: HTTP Error 403: Forbidden",
            "Traceback (most recent call last):\n  File \"yt_dlp/x.py\", line 1",
            "request failed: error sending request for uri (https://a.b/c.ts?token=1)",
            "<html><head><title>502</title>",
            "HTTP 404",
        ];
        for text in raw {
            let said = friendly_error(text, false);
            assert!(said.ends_with('.') && said.lines().count() == 1, "{said}");
            for word in ["ERROR", "http", "HTTP", "<", "File"] {
                assert!(!said.contains(word), "{said}");
            }
        }
        assert_eq!(friendly_error("cette vidéo est vide", false), "cette vidéo est vide");
    }

    struct TempDir(PathBuf);

    impl Drop for TempDir {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    fn temp_dir(name: &str) -> TempDir {
        static COUNTER: AtomicU64 = AtomicU64::new(0);
        let counter = COUNTER.fetch_add(1, Ordering::Relaxed);
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|duration| duration.as_nanos())
            .unwrap_or(0);
        let dir = std::env::temp_dir().join(format!(
            "freeflix-downloads-{name}-{}-{nanos}-{counter}",
            std::process::id()
        ));
        fs::create_dir_all(&dir).expect("create temp state dir");
        TempDir(dir)
    }

    struct EnvGuard {
        saved: Vec<(&'static str, Option<std::ffi::OsString>)>,
    }

    impl EnvGuard {
        fn new() -> Self {
            Self { saved: Vec::new() }
        }

        fn set(&mut self, key: &'static str, value: impl AsRef<std::ffi::OsStr>) {
            if !self.saved.iter().any(|(saved_key, _)| *saved_key == key) {
                self.saved.push((key, std::env::var_os(key)));
            }
            std::env::set_var(key, value);
        }
    }

    impl Drop for EnvGuard {
        fn drop(&mut self) {
            for (key, value) in self.saved.drain(..).rev() {
                match value {
                    Some(value) => std::env::set_var(key, value),
                    None => std::env::remove_var(key),
                }
            }
        }
    }

    fn test_job(id: &str, status: &str, created_at: i64) -> DownloadJob {
        DownloadJob {
            id: id.to_string(),
            title: format!("Vidéo {id}"),
            folder: "Série - Saison 1".to_string(),
            status: status.to_string(),
            percent: 42.5,
            speed: "1.2MiB/s".to_string(),
            eta: "00:30".to_string(),
            received: 0.0,
            total: 0.0,
            path: format!("/tmp/out/{id}.mp4"),
            error: String::new(),
            quality: "1080p".to_string(),
            image: String::new(),
            source: String::new(),
            watched: false,
            created_at,
        }
    }

    fn test_spec(id: &str) -> DownloadSpec {
        DownloadSpec {
            id: id.to_string(),
            url: format!("https://example.com/{id}"),
            headers: vec![("Referer".to_string(), "https://example.com".to_string())],
            title: format!("Vidéo {id}"),
            quality: "1080p".to_string(),
            out_dir: PathBuf::from("/tmp/out"),
            temp_dir: PathBuf::from(format!("/tmp/out/.temp/{id}")),
            stem: "Video".to_string(),
            source: "Coflix".to_string(),
            players: vec![PlayOption {
                name: "Uqload".to_string(),
                url: "https://uqload.example/e/1".to_string(),
                headers: vec![Header {
                    name: "Referer".to_string(),
                    value: "https://coflix.ac/".to_string(),
                }],
                language: "VF".to_string(),
                slot_json: String::new(),
                decryption_key: String::new(),
            }],
            episode_url: String::new(),
            height: 1080,
            resolved_at: 77,
        }
    }

    #[test]
    fn a_job_tells_which_episode_it_is() {
        let names = |folder: &str, title: &str| {
            let (series, season, episode) = names_of(folder, title);
            [series, season, episode].join("|")
        };
        assert_eq!(
            names("Frieren/Saison 2 (VOSTFR)", "Frieren - S02E05 - Elle"),
            "Frieren|Saison 2 (VOSTFR)|Episode 05"
        );
        assert_eq!(names("", "Dune (2021)"), "Dune (2021)|Movie|");
    }

    #[test]
    fn a_damaged_video_is_noticed_and_forgiven() {
        let dir = temp_dir("damaged");
        let path = dir.0.join("Film.mp4");
        let video = b"\0\0\0\x20ftypisom-------------";
        fs::write(&path, video).unwrap();
        let mut job = forgotten_job(&dir.0, &path).unwrap();
        assert!(!judge(&mut job), "nothing to say about a good file");
        fs::write(&path, &video[..12]).unwrap();
        assert!(judge(&mut job));
        assert_eq!((job.status.as_str(), job.error.as_str()), ("error", DAMAGED));
        assert!(!judge(&mut job), "said once");
        // The disk was only unplugged.
        fs::write(&path, video).unwrap();
        assert!(judge(&mut job));
        assert_eq!(job.status, "completed");
        fs::remove_file(&path).unwrap();
        assert!(judge(&mut job));
    }

    #[test]
    fn forgotten_videos_are_listed_again() {
        let root = Path::new("/videos");
        let dir = temp_dir("forgotten");
        assert!(forgotten_job(root, &dir.0.join("x.mp4")).is_none(), "outside");
        let season = dir.0.join("From").join("Saison 1");
        fs::create_dir_all(season.join(".temp")).unwrap();
        let video = b"\0\0\0\x20ftypisom0000";
        fs::write(season.join("From - S01E03 - Choosing Day - 1080p.mp4"), video).unwrap();
        fs::write(season.join("notes.txt"), b"x").unwrap();
        fs::write(season.join(".temp").join("morceau.mp4"), video).unwrap();
        let mut files = Vec::new();
        collect_videos(&dir.0, 0, &mut files);
        assert_eq!(files.len(), 1);
        let job = forgotten_job(&dir.0, &files[0]).unwrap();
        assert_eq!(job.folder, "From/Saison 1");
        assert_eq!(job.title, "From - S01E03 - Choosing Day");
        assert_eq!((job.quality.as_str(), job.status.as_str()), ("1080p", "completed"));
    }

    #[test]
    fn the_videos_of_an_iphone_are_found_after_an_update() {
        let root = Path::new("/var/mobile/Containers/Data/Application/NEW/Documents");
        let moved = |path: &str| {
            followed_folder(Path::new(path), root).map(|path| path.to_string_lossy().into_owned())
        };
        let old = "/var/mobile/Containers/Data/Application/OLD/Documents";
        assert_eq!(
            moved(&format!("{old}/Dune/Dune.mp4")).unwrap(),
            "/var/mobile/Containers/Data/Application/NEW/Documents/Dune/Dune.mp4"
        );
        assert_eq!(moved(&root.join("a.mp4").to_string_lossy()), None);
        assert_eq!(moved("/home/me/Documents/a.mp4"), None);
        assert_eq!(moved(""), None);
    }

    #[test]
    fn a_web_page_is_not_a_video() {
        assert!(looks_like_video(b"\0\0\0\x20ftypisom"));
        assert!(looks_like_video(&[0x1A, 0x45, 0xDF, 0xA3, 1]));
        let mut transport = vec![0; 376];
        transport[0] = 0x47;
        transport[188] = 0x47;
        assert!(looks_like_video(&transport));
        assert!(!looks_like_video(b"<!doctype html>"));
        assert!(!looks_like_video(b""));
    }

    #[test]
    fn folders_never_leave_the_downloads() {
        assert_eq!(folder_name("From/Saison 1"), "From/Saison 1");
        assert_eq!(folder_name("/A: B?//Saison 1 /"), "A_ B_/Saison 1");
        assert!(!folder_name("../../etc").split('/').any(|part| part == ".."));
    }

    #[test]
    fn state_file_roundtrip_and_path_resolution() {
        let _lock = lock_env();
        let dir = temp_dir("roundtrip");
        let path = dir.0.join("state").join("gui-downloads.json");
        let mut env = EnvGuard::new();
        env.set("FREEFLIX_DOWNLOAD_STATE", path.as_os_str());

        assert_eq!(download_state_path().as_deref(), Some(path.as_path()));
        assert_eq!(
            resolve_state_path(None, Some("/state"), Some("/home")),
            Some(PathBuf::from("/state/gui-downloads.json"))
        );
        assert_eq!(
            resolve_state_path(None, None, Some("/home")),
            Some(PathBuf::from(
                "/home/.local/share/AutoFlixCLI/gui-downloads.json"
            ))
        );
        assert_eq!(resolve_state_path(Some(""), Some(" "), None), None);

        let jobs = vec![test_job("dl-a", "paused", 1234)];
        let mut specs = HashMap::new();
        specs.insert("dl-a".to_string(), test_spec("dl-a"));
        write_state_file(&path, &jobs, &specs).expect("write state");

        assert!(path.is_file());
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = fs::metadata(&path).expect("metadata").permissions().mode() & 0o777;
            assert_eq!(mode, 0o600);
        }

        let loaded = load_state_file(&path);
        assert_eq!(loaded.jobs.len(), 1);
        let loaded_job = &loaded.jobs[0];
        assert_eq!(loaded_job.id, "dl-a");
        assert_eq!(loaded_job.title, "Vidéo dl-a");
        assert_eq!(loaded_job.status, "paused");
        assert_eq!(loaded_job.percent, 42.5);
        assert_eq!(loaded_job.speed, "1.2MiB/s");
        assert_eq!(loaded_job.eta, "00:30");
        assert_eq!(loaded_job.path, "/tmp/out/dl-a.mp4");
        assert_eq!(loaded_job.error, "");
        assert_eq!(loaded_job.quality, "1080p");
        assert_eq!(loaded_job.created_at, 1234);
        let loaded_spec = loaded.specs.get("dl-a").expect("spec");
        assert_eq!(loaded_spec.url, "https://example.com/dl-a");
        assert_eq!(
            loaded_spec.headers,
            vec![("Referer".to_string(), "https://example.com".to_string())]
        );
        assert_eq!(loaded_spec.out_dir, PathBuf::from("/tmp/out"));
        assert_eq!(loaded_spec.temp_dir, PathBuf::from("/tmp/out/.temp/dl-a"));
        assert_eq!(loaded_spec.stem, "Video");
        assert_eq!(loaded_job.folder, "Série - Saison 1");
        assert_eq!((loaded_spec.height, loaded_spec.resolved_at), (1080, 77));
        assert_eq!(loaded_spec.source, "Coflix");
        assert_eq!(loaded_spec.players[0].url, "https://uqload.example/e/1");
        assert_eq!(loaded_spec.players[0].headers[0].name, "Referer");
    }

    #[test]
    fn startup_normalizes_in_flight_jobs() {
        let _lock = lock_env();
        let dir = temp_dir("startup");
        let path = dir.0.join("gui-downloads.json");
        let mut env = EnvGuard::new();
        env.set("FREEFLIX_DOWNLOAD_STATE", path.as_os_str());
        assert_eq!(download_state_path().as_deref(), Some(path.as_path()));

        let mut running = test_job("job-running", "running", 1);
        running.percent = 25.0;
        let mut pausing = test_job("job-pausing", "pausing", 2);
        pausing.percent = 50.0;
        let paused = test_job("job-paused", "paused", 3);
        let completed = test_job("job-completed", "completed", 4);
        let error = test_job("job-error", "error", 5);
        let cancelled = test_job("job-cancelled", "cancelled", 6);
        let recent = test_job("job-recent", "error", now_unix() - 3600);
        let jobs = vec![running, pausing, paused, completed, error, cancelled, recent];
        let mut specs = HashMap::new();
        for id in [
            "job-running",
            "job-pausing",
            "job-paused",
            "job-completed",
            "job-error",
            "job-cancelled",
            "job-recent",
            "job-orphan",
        ] {
            specs.insert(id.to_string(), test_spec(id));
        }

        write_state_file(&path, &jobs, &specs).expect("write state");
        let loaded = startup_state(Some(&path));

        let find = |id: &str| loaded.jobs.iter().find(|job| job.id == id).expect("job");
        let running = find("job-running");
        assert_eq!(running.status, "queued", "continues by itself");
        assert_eq!(running.percent, 25.0);
        assert!(running.speed.is_empty());
        assert!(running.eta.is_empty());
        let pausing = find("job-pausing");
        assert_eq!(pausing.status, "paused");
        assert_eq!(pausing.percent, 50.0);
        assert!(pausing.speed.is_empty());
        assert!(pausing.eta.is_empty());
        assert_eq!(find("job-paused").status, "paused");
        assert_eq!(find("job-completed").status, "completed");
        assert_eq!(find("job-error").status, "error");
        assert_eq!(find("job-recent").status, "queued", "tried again");
        assert_eq!(find("job-cancelled").status, "cancelled");

        assert!(loaded.specs.contains_key("job-running"));
        assert!(loaded.specs.contains_key("job-pausing"));
        assert!(loaded.specs.contains_key("job-paused"));
        assert!(loaded.specs.contains_key("job-error"));
        assert!(loaded.specs.contains_key("job-cancelled"));
        // Kept to repair the file one day.
        assert!(loaded.specs.contains_key("job-completed"));
        assert!(!loaded.specs.contains_key("job-orphan"));

        let persisted = load_state_file(&path);
        let persisted_running = persisted
            .jobs
            .iter()
            .find(|job| job.id == "job-running")
            .expect("persisted job");
        assert_eq!(persisted_running.status, "queued");
        assert!(persisted.specs.contains_key("job-completed"));
        assert!(persisted.specs.contains_key("job-running"));
    }

    #[test]
    fn removing_a_paused_download_is_persisted() {
        let _lock = lock_env();
        let dir = temp_dir("removal");
        let path = dir.0.join("gui-downloads.json");
        let downloads = dir.0.join("downloads");
        let mut env = EnvGuard::new();
        env.set("FREEFLIX_DOWNLOAD_STATE", path.as_os_str());
        env.set("FREEFLIX_DOWNLOAD_DIR", downloads.as_os_str());

        let jobs = vec![test_job("job-paused", "paused", 1)];
        let mut specs = HashMap::new();
        specs.insert("job-paused".to_string(), test_spec("job-paused"));
        write_state_file(&path, &jobs, &specs).expect("write state");

        // The queues are shared by the whole process: another test may have
        // opened them first, on its own folder.
        let state = startup_state(Some(&path));
        *super::jobs().lock().unwrap() = state.jobs.clone();
        *super::specs().lock().unwrap() = state.specs.clone();
        let listed = download_jobs();
        assert_eq!(listed.len(), 1);
        assert_eq!(listed[0].id, "job-paused");
        let before = load_state_file(&path);
        assert!(before.specs.contains_key("job-paused"));

        remove_download("job-paused".to_string(), false).expect("remove");

        let after = load_state_file(&path);
        assert!(after.jobs.is_empty());
        assert!(after.specs.is_empty());
        assert!(download_jobs().is_empty());
    }

    #[test]
    fn corrupt_or_missing_state_is_empty() {
        let _lock = lock_env();
        let dir = temp_dir("corrupt");
        let path = dir.0.join("gui-downloads.json");
        let mut env = EnvGuard::new();
        env.set("FREEFLIX_DOWNLOAD_STATE", path.as_os_str());
        let path = download_state_path().expect("state path");

        fs::write(&path, "{ definitely not json").expect("write corrupt state");
        let loaded = load_state_file(&path);
        assert!(loaded.jobs.is_empty());
        assert!(loaded.specs.is_empty());
        let started = startup_state(Some(&path));
        assert!(started.jobs.is_empty());
        assert!(started.specs.is_empty());

        fs::write(&path, r#"{"jobs":[1,{"id":5}],"specs":"not-an-array"}"#)
            .expect("write malformed state");
        let loaded = load_state_file(&path);
        assert!(loaded.jobs.is_empty());
        assert!(loaded.specs.is_empty());

        let missing = load_state_file(&dir.0.join("missing.json"));
        assert!(missing.jobs.is_empty());
        assert!(missing.specs.is_empty());
    }

    #[test]
    fn temp_cleanup_stays_inside_downloads_root() {
        let _lock = lock_env();
        let dir = temp_dir("temp-cleanup");
        let root = dir.0.join("downloads");
        let safe = root.join(".temp").join("job");
        let outside = dir.0.join("outside").join(".temp").join("job");
        fs::create_dir_all(&safe).expect("safe temp dir");
        fs::create_dir_all(&outside).expect("outside temp dir");
        let mut env = EnvGuard::new();
        env.set("FREEFLIX_DOWNLOAD_DIR", root.as_os_str());

        remove_temp_dir(&outside);
        assert!(outside.is_dir(), "outside temp dir must not be removed");
        remove_temp_dir(&root);
        assert!(root.is_dir(), "downloads root must not be removed");
        assert!(
            safe_download_path(&root.join("..").join("outside").join("file.mp4")).is_none(),
            "parent traversal must not escape the downloads root"
        );
        remove_temp_dir(&safe);
        assert!(!safe.exists(), "safe temp dir should be removed");
    }

    #[test]
    fn names_and_arguments_are_safe_for_ytdlp() {
        let long = "é".repeat(200);
        assert!(sanitize_file_name(&long).len() <= 160);
        let mut spec = test_spec("dl-percent");
        spec.stem = "100% loup".to_string();
        let arguments = ytdlp_arguments(&spec);
        assert!(arguments.contains(&"100%% loup.%(ext)s".to_string()));
        assert!(arguments.iter().any(|value| value.contains("[height=1080]")));
        assert_eq!(arguments[arguments.len() - 2], "--");
        assert!(is_media_url("https://cdn/x/master.m3u8?t=1"));
        assert!(!is_media_url("https://host/e/sx12ojslvg2p"));
    }

    /// Full queue against a local server: needs yt-dlp, no network.
    #[test]
    #[ignore = "runs yt-dlp"]
    fn queue_pause_resume_and_player_fallback() {
        use std::io::{Read, Write};
        let _lock = lock_env();
        let dir = temp_dir("queue");
        let mut env = EnvGuard::new();
        env.set("FREEFLIX_DOWNLOAD_STATE", dir.0.join("state.json").as_os_str());
        env.set("FREEFLIX_DOWNLOAD_DIR", dir.0.join("out").as_os_str());

        // Slow 3 MB file on /good.mp4, 403 anywhere else.
        let server = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let base = format!("http://{}", server.local_addr().unwrap());
        thread::spawn(move || {
            for stream in server.incoming().flatten() {
                thread::spawn(move || {
                    let mut stream = stream;
                    let mut request = [0u8; 4096];
                    let read = stream.read(&mut request).unwrap_or(0);
                    let request = String::from_utf8_lossy(&request[..read]).to_string();
                    if !request.contains("/good.mp4") {
                        let _ = stream.write_all(
                            b"HTTP/1.1 403 Forbidden\r\nContent-Length: 0\r\nConnection: close\r\n\r\n",
                        );
                        return;
                    }
                    let size = 3_000_000usize;
                    let start: usize = request
                        .to_ascii_lowercase()
                        .split("range: bytes=")
                        .nth(1)
                        .and_then(|rest| rest.split('-').next()?.trim().parse().ok())
                        .unwrap_or(0);
                    let head = format!(
                        "HTTP/1.1 {}\r\nContent-Type: video/mp4\r\nAccept-Ranges: bytes\r\nContent-Range: bytes {start}-{}/{size}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                        if start > 0 { "206 Partial Content" } else { "200 OK" },
                        size - 1,
                        size - start
                    );
                    if stream.write_all(head.as_bytes()).is_err() || request.starts_with("HEAD") {
                        return;
                    }
                    for part in 0..(size - start).div_ceil(50_000) {
                        let mut data = [7u8; 50_000];
                        if start == 0 && part == 0 {
                            data[..12].copy_from_slice(b"\0\0\0\x20ftypisom");
                        }
                        if stream.write_all(&data).is_err() {
                            return;
                        }
                        thread::sleep(Duration::from_millis(50));
                    }
                });
            }
        });
        let player = |path: &str| PlayOption {
            name: path.to_string(),
            url: format!("{base}/{path}"),
            headers: Vec::new(),
            language: String::new(),
            slot_json: String::new(),
            decryption_key: String::new(),
        };
        let start = |title: &str, players: Vec<PlayOption>| {
            start_download(
                "GoldenMS".to_string(),
                players.clone(),
                0,
                players[0].url.clone(),
                Vec::new(),
                title.to_string(),
                "Série - Saison 1".to_string(),
                "Auto".to_string(),
                String::new(),
            )
            .unwrap()
        };
        let wait = |id: &str, wanted: &str| {
            let end = Instant::now() + Duration::from_secs(60);
            while current_status(id) != wanted {
                assert!(
                    Instant::now() < end,
                    "{id}: {} instead of {wanted}: {:?}",
                    current_status(id),
                    download_jobs()
                );
                thread::sleep(Duration::from_millis(50));
            }
        };

        let first = start("Un", vec![player("good.mp4")]);
        let second = start("Deux", vec![player("good.mp4")]);
        let third = start("Trois", vec![player("bad.mp4"), player("good.mp4")]);
        assert_eq!(current_status(&third), "queued", "two downloads at a time");
        assert_eq!(start("Trois", vec![player("bad.mp4")]), third, "no duplicate");

        // Pausing frees a slot; the partial file is kept and resumed.
        while job_percent(&first) < 10.0 {
            assert_eq!(current_status(&first), "running");
            thread::sleep(Duration::from_millis(50));
        }
        pause_download(first.clone());
        wait(&first, "paused");
        wait(&third, "running");
        resume_download(first.clone());
        for id in [&first, &second, &third] {
            wait(id, "completed");
        }
        let out = dir.0.join("out").join("Série - Saison 1");
        for name in ["Un", "Deux", "Trois"] {
            let size = fs::metadata(out.join(format!("{name}.mp4"))).unwrap().len();
            assert_eq!(size, 3_000_000, "{name}");
        }

        // Cancelling leaves nothing behind.
        let cancelled = start("Quatre", vec![player("good.mp4")]);
        thread::sleep(Duration::from_secs(2));
        cancel_download(cancelled.clone());
        let end = Instant::now() + Duration::from_secs(10);
        while is_active(&cancelled) || out.join(".temp").exists() {
            assert!(Instant::now() < end, "partial files left behind");
            thread::sleep(Duration::from_millis(50));
        }
        // A file cut later is noticed, then downloaded again.
        let file = out.join("Un.mp4");
        fs::write(&file, b"\0\0\0\x20ftypisom").unwrap();
        check_downloads();
        assert_eq!(current_status(&first), "error");
        resume_download(first.clone());
        wait(&first, "completed");
        assert_eq!(fs::metadata(&file).unwrap().len(), 3_000_000, "repaired");

        for job in download_jobs() {
            remove_download(job.id, false).unwrap();
        }
    }

    /// A host down for a while: the episode comes by itself once it is back.
    #[test]
    #[ignore = "takes a minute"]
    fn a_failed_episode_is_tried_again() {
        use std::io::{Read, Write};
        use std::sync::atomic::{AtomicBool, Ordering};
        static BACK: AtomicBool = AtomicBool::new(false);
        let _lock = lock_env();
        let dir = temp_dir("again");
        let mut env = EnvGuard::new();
        env.set("FREEFLIX_DOWNLOAD_STATE", dir.0.join("state.json").as_os_str());
        env.set("FREEFLIX_DOWNLOAD_DIR", dir.0.join("out").as_os_str());
        env.set("FREEFLIX_NATIVE_DOWNLOADS", "1");
        let server = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let base = format!("http://{}", server.local_addr().unwrap());
        thread::spawn(move || {
            for mut stream in server.incoming().flatten() {
                thread::spawn(move || {
                    let _ = stream.read(&mut [0u8; 4096]);
                    if !BACK.load(Ordering::Relaxed) {
                        let _ = stream.write_all(b"HTTP/1.1 503 Busy\r\nContent-Length: 0\r\nConnection: close\r\n\r\n");
                        return;
                    }
                    let mut film = vec![7u8; 400_000];
                    film[..12].copy_from_slice(b"\0\0\0\x20ftypisom");
                    let _ = stream.write_all(b"HTTP/1.1 200 OK\r\nContent-Type: video/mp4\r\nContent-Length: 400000\r\nConnection: close\r\n\r\n");
                    let _ = stream.write_all(&film);
                });
            }
        });
        HURRY.store(true, Ordering::Relaxed);
        let player = PlayOption {
            name: "busy".to_string(),
            url: format!("{base}/film.mp4"),
            headers: Vec::new(),
            language: String::new(),
            slot_json: String::new(),
            decryption_key: String::new(),
        };
        let episode = EpisodeOption { title: "Un".into(), url: "x".into(), players: vec![player] };
        download_season("GoldenMS".into(), vec![episode], "Panne/Saison 1".into(), 720, String::new()).unwrap();
        let id = download_jobs()[0].id.clone();
        let started = Instant::now();
        let wait = |wanted: &str| {
            while current_status(&id) != wanted {
                assert!(started.elapsed().as_secs() < 170, "{:?}", download_jobs());
                thread::sleep(Duration::from_millis(50));
            }
            println!("AGAIN {wanted} after {:?}", started.elapsed());
        };
        wait("error");
        BACK.store(true, Ordering::Relaxed);
        wait("completed");
        HURRY.store(false, Ordering::Relaxed);
        remove_download(id, true).unwrap();
    }

    /// A player that gives something else than a video leaves its place, and
    /// a pause taken back at once is no pause.
    #[test]
    fn a_false_video_gives_way_and_a_quick_resume_counts() {
        use std::io::{Read, Write};
        let _lock = lock_env();
        let dir = temp_dir("false");
        let mut env = EnvGuard::new();
        env.set("FREEFLIX_DOWNLOAD_STATE", dir.0.join("state.json").as_os_str());
        env.set("FREEFLIX_DOWNLOAD_DIR", dir.0.join("out").as_os_str());
        env.set("FREEFLIX_NATIVE_DOWNLOADS", "1");
        let server = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let base = format!("http://{}", server.local_addr().unwrap());
        thread::spawn(move || {
            for mut stream in server.incoming().flatten() {
                thread::spawn(move || {
                    let mut request = [0u8; 2048];
                    let read = stream.read(&mut request).unwrap_or(0);
                    let good = String::from_utf8_lossy(&request[..read]).contains("/good.mp4");
                    let mut film = vec![7u8; 400_000];
                    if good {
                        film[..12].copy_from_slice(b"\0\0\0\x20ftypisom");
                    }
                    let _ = stream.write_all(b"HTTP/1.1 200 OK\r\nContent-Type: video/mp4\r\nContent-Length: 400000\r\nConnection: close\r\n\r\n");
                    for part in film.chunks(20_000) {
                        if stream.write_all(part).is_err() {
                            return;
                        }
                        thread::sleep(Duration::from_millis(60));
                    }
                });
            }
        });
        let player = |name: &str| PlayOption {
            name: name.to_string(),
            url: format!("{base}/{name}.mp4"),
            headers: Vec::new(),
            language: String::new(),
            slot_json: String::new(),
            decryption_key: String::new(),
        };
        let episode = EpisodeOption {
            title: "Un".into(),
            url: "x".into(),
            players: vec![player("false"), player("good")],
        };
        download_season("GoldenMS".into(), vec![episode], "Faux/Saison 1".into(), 0, String::new()).unwrap();
        let id = download_jobs()[0].id.clone();
        let started = Instant::now();
        let mut paused = false;
        while current_status(&id) != "completed" {
            assert!(started.elapsed().as_secs() < 40, "{:?}", download_jobs());
            if !paused && job_percent(&id) > 30.0 {
                paused = true;
                pause_download(id.clone());
                assert_eq!(current_status(&id), "pausing");
                resume_download(id.clone());
                assert_eq!(current_status(&id), "queued");
            }
            thread::sleep(Duration::from_millis(20));
        }
        assert!(paused);
        let path = download_jobs()[0].path.clone();
        assert_eq!(&fs::read(&path).unwrap()[4..8], b"ftyp");
        remove_download(id, true).unwrap();
    }

    /// On a bad connection, the same player goes on where it was; and when it
    /// gives up for good, what it gave is found again if it comes back.
    #[test]
    fn a_bad_connection_never_starts_again() {
        use crate::native_download::tests::{film, list, number, packets, slow_host, ALL};
        use std::sync::atomic::{AtomicU64, Ordering};
        use std::sync::Arc;
        let _lock = lock_env();
        let dir = temp_dir("weak");
        let mut env = EnvGuard::new();
        env.set("FREEFLIX_DOWNLOAD_STATE", dir.0.join("state.json").as_os_str());
        env.set("FREEFLIX_DOWNLOAD_DIR", dir.0.join("out").as_os_str());
        env.set("FREEFLIX_NATIVE_DOWNLOADS", "1");
        WEAK.store(true, Ordering::Relaxed);
        // What each player already gave, and whether it is down.
        let (given, down) = (Arc::new([const { AtomicU64::new(0) }; 2]), Arc::new(AtomicU64::new(0)));
        let (count, state) = (given.clone(), down.clone());
        let server = slow_host(4, move |path, _| {
            let second = usize::from(path.starts_with("/b/"));
            // "Nobody answers": the connection is cut before the first byte.
            let dead = state.load(Ordering::SeqCst) >> second & 1 == 1;
            if path.ends_with("m3u8") {
                return (200, list(12), if dead { 0 } else { ALL });
            }
            if !dead {
                count[second].fetch_add(1, Ordering::SeqCst);
            }
            (200, packets(second, number(path)), if dead { 0 } else { ALL })
        });
        let player = |name: &str| PlayOption {
            name: name.to_string(),
            url: format!("{}/{name}/p.m3u8", server.address),
            headers: Vec::new(),
            language: String::new(),
            slot_json: String::new(),
            decryption_key: String::new(),
        };
        let episode =
            EpisodeOption { title: "Un".into(), url: "x".into(), players: vec![player("a"), player("b")] };
        let run = |folder: &str, script: &dyn Fn(u32)| {
            given.iter().for_each(|one| one.store(0, Ordering::SeqCst));
            down.store(0, Ordering::SeqCst);
            download_season("GoldenMS".into(), vec![episode.clone()], folder.into(), 0, String::new()).unwrap();
            let id = download_jobs().iter().find(|job| job.folder.starts_with(folder)).unwrap().id.clone();
            let (started, mut step) = (Instant::now(), 0);
            while current_status(&id) != "completed" {
                assert!(started.elapsed().as_secs() < 50, "{:?}", download_jobs());
                script(step);
                step += 1;
                thread::sleep(Duration::from_millis(20));
            }
            let path = download_jobs().iter().find(|job| job.id == id).unwrap().path.clone();
            let data = fs::read(&path).unwrap();
            remove_download(id, true).unwrap();
            data
        };
        let pieces = |player: usize| given[player].load(Ordering::SeqCst);

        // The line is lost for a few seconds after some pieces, twice.
        let moment = std::sync::Mutex::new((0, Instant::now()));
        let data = run("Faible", &|_| {
            let mut moment = moment.lock().unwrap();
            match moment.0 {
                0 if pieces(0) >= 4 => {
                    down.store(3, Ordering::SeqCst);
                    *moment = (1, Instant::now());
                }
                1 if moment.1.elapsed().as_secs() >= 5 => {
                    down.store(0, Ordering::SeqCst);
                    *moment = (2, Instant::now());
                }
                _ => {}
            }
        });
        assert!(data == film(0, 12));
        assert_eq!(pieces(1), 0, "changed of player");
        // Twelve pieces, and those cut on their way.
        assert!(pieces(0) <= 12 + 8, "{}", pieces(0));

        // The first one falls for good, the second one too, then the first one
        // comes back.
        WEAK.store(false, Ordering::Relaxed);
        HURRY.store(true, Ordering::Relaxed);
        let first = std::sync::Mutex::new(0);
        let data = run("Retour", &|_| {
            let state = down.load(Ordering::SeqCst);
            if state == 0 && pieces(0) >= 7 {
                down.store(1, Ordering::SeqCst);
                *first.lock().unwrap() = pieces(0);
            } else if state == 1 && pieces(1) >= 3 {
                down.store(2, Ordering::SeqCst);
            }
        });
        assert!(data == film(0, 12));
        HURRY.store(false, Ordering::Relaxed);
        assert!(pieces(0) <= 12 + 8, "{} after {}", pieces(0), first.lock().unwrap());
        assert!(pieces(1) >= 3);
    }

    /// What was left by an application closed at the wrong time goes away;
    /// what is known, or recent, stays.
    #[test]
    fn leftovers_are_swept() {
        let _lock = lock_env();
        let dir = temp_dir("sweep");
        let mut env = EnvGuard::new();
        env.set("FREEFLIX_DOWNLOAD_DIR", dir.0.join("out").as_os_str());
        let temp = dir.0.join("out/Série/Saison 1/.temp");
        let old = SystemTime::now() - Duration::from_secs(3 * 86_400);
        for (name, age) in [("dl-1-0", old), ("dl-2-0", old), ("dl-3-0", SystemTime::now()), ("mine", old)] {
            fs::create_dir_all(temp.join(name)).unwrap();
            fs::write(temp.join(name).join("segment-000001"), b"x").unwrap();
            fs::File::open(temp.join(name)).unwrap().set_modified(age).unwrap();
        }
        sweep_leftovers(&dir.0.join("out"), &HashSet::from(["dl-2-0".to_string()]), 0);
        let mut left: Vec<_> =
            fs::read_dir(&temp).unwrap().flatten().map(|one| one.file_name().to_string_lossy().into_owned()).collect();
        left.sort();
        assert_eq!(left, ["dl-2-0", "dl-3-0", "mine"]);
    }

    /// A dead player, and the same episode found on another source.
    #[test]
    #[ignore = "live"]
    fn live_download_goes_on_elsewhere() {
        let _lock = lock_env();
        let dir = temp_dir("elsewhere");
        let mut env = EnvGuard::new();
        env.set("FREEFLIX_DOWNLOAD_STATE", dir.0.join("state.json").as_os_str());
        env.set("FREEFLIX_DOWNLOAD_DIR", dir.0.join("out").as_os_str());
        let dead = PlayOption {
            name: "luluvid".to_string(),
            url: "https://vidhsareup.io/embed-q3iw2pkw2ybl.html".to_string(),
            headers: Vec::new(),
            language: "VF".to_string(),
            slot_json: String::new(),
            decryption_key: String::new(),
        };
        let episode = EpisodeOption {
            title: "Frieren - S02E01".to_string(),
            url: "x".to_string(),
            players: vec![dead],
        };
        let folder = "Frieren/Saison 2".to_string();
        download_season("French-Manga".into(), vec![episode], folder, 480, String::new()).unwrap();
        let started = Instant::now();
        loop {
            let job = download_jobs().remove(0);
            if job.percent > 0.5 || job.status == "error" || started.elapsed().as_secs() > 90 {
                println!("DL {} {:.1} % {:?} {}", job.status, job.percent, started.elapsed(), job.error);
                assert!(job.percent > 0.5);
                break;
            }
            thread::sleep(Duration::from_millis(200));
        }
        let _ = cancel_download(download_jobs()[0].id.clone());
        thread::sleep(Duration::from_secs(1));
    }

    /// Every failure a host can cause, against a local server:
    /// FAILURE_SERVER=http://127.0.0.1:18801, run once for each engine.
    #[test]
    #[ignore = "needs the failing server"]
    fn downloads_survive_failures() {
        let Ok(base) = std::env::var("FAILURE_SERVER") else {
            return;
        };
        let _lock = lock_env();
        let dir = temp_dir("failures");
        let mut env = EnvGuard::new();
        env.set("FREEFLIX_DOWNLOAD_STATE", dir.0.join("state.json").as_os_str());
        env.set("FREEFLIX_DOWNLOAD_DIR", dir.0.join("out").as_os_str());
        let player = |path: &str| PlayOption {
            name: path.to_string(),
            url: format!("{base}/{path}"),
            headers: Vec::new(),
            language: String::new(),
            slot_json: String::new(),
            decryption_key: String::new(),
        };
        let cases: &[(&str, &[&str])] = &[
            ("normal", &["ok/ts/p.m3u8"]),
            ("son separe", &["ok/sep/master.m3u8"]),
            ("fmp4", &["ok/fmp4/p.m3u8"]),
            ("chiffre", &["ok/aes/p.m3u8"]),
            ("coupures", &["flaky/ts/p.m3u8"]),
            ("premier mort", &["gone/ts/p.m3u8", "refused/ts/p.m3u8", "ok/ts/p.m3u8"]),
            ("page web", &["html/ts/p.m3u8", "ok/ts/p.m3u8"]),
            ("images", &["png/ts/p.m3u8", "ok/ts/p.m3u8"]),
            ("meurt a la moitie", &["half/ts/p.m3u8", "ok/sep/master.m3u8"]),
            ("fichier", &["ok/film.mp4"]),
            ("fichier coupe", &["cut/film.mp4"]),
            ("fichier sans reprise", &["norange/film.mp4"]),
            ("coupe sans arret", &["cutall/ts/p.m3u8"]),
            ("fichier coupe sans arret", &["cutall/film.mp4"]),
            ("chiffre coupe", &["cutall/aes/p.m3u8"]),
            ("hote timide", &["shy/ts/p.m3u8"]),
            ("fausse video", &["junk/film.mp4", "ok/film.mp4"]),
        ];
        let episodes = cases
            .iter()
            .map(|(title, paths)| EpisodeOption {
                title: title.to_string(),
                url: format!("{base}/{title}"),
                players: paths.iter().map(|path| player(path)).collect(),
            })
            .collect::<Vec<_>>();
        let season = |episodes: Vec<EpisodeOption>| {
            download_season("Test".into(), episodes, "Pannes/Saison 1".into(), 0, String::new()).unwrap()
        };
        let started = Instant::now();
        let elapsed = || started.elapsed().as_secs();
        assert_eq!(season(episodes.clone()) as usize, cases.len());
        assert_eq!(season(episodes.clone()), 0, "nothing twice");
        let settle = |titles: &[&str], limit: u64| {
            while download_jobs().iter().any(|job| {
                titles.contains(&job.title.as_str())
                    && !matches!(job.status.as_str(), "completed" | "error" | "paused")
            }) && elapsed() < limit
            {
                thread::sleep(Duration::from_millis(100));
            }
        };
        let titles: Vec<&str> = cases.iter().map(|(title, _)| *title).collect();
        settle(&titles, 150);
        let probe = |path: &str| {
            let output = Command::new("ffprobe")
                .args(["-v", "error", "-show_entries", "stream=codec_type:format=duration"])
                .args(["-of", "csv=p=0", path])
                .output()
                .unwrap();
            let text = String::from_utf8_lossy(&output.stdout).replace('\n', " ");
            let whole = text.contains("video")
                && text.contains("audio")
                && text
                    .split_whitespace()
                    .filter_map(|part| part.parse::<f64>().ok())
                    .any(|time| (39.0..42.0).contains(&time));
            (whole, text)
        };
        let mut wrong = Vec::new();
        let mut check = |title: &str| {
            let job = download_jobs().into_iter().find(|job| job.title == title).unwrap();
            let (whole, text) = probe(&job.path);
            println!("CASE {title}: {} {} {text} {}", job.status, job.path.rsplit('.').next().unwrap(), job.error);
            if job.status != "completed" || !whole {
                wrong.push(title.to_string());
            }
        };
        titles.iter().for_each(|title| check(title));
        println!("CASE time {}s", elapsed());

        // Network lost in the middle, then back; pause, then resume.
        let one = |title: &str| EpisodeOption {
            title: title.into(),
            url: format!("{base}/{title}"),
            players: vec![player("slow/ts/p.m3u8")],
        };
        let state = |title: &str| {
            download_jobs().into_iter().find(|job| job.title == title).unwrap()
        };
        season(vec![one("pause"), one("reseau")]);
        while state("pause").percent < 15.0 && elapsed() < 200 {
            thread::sleep(Duration::from_millis(20));
        }
        pause_download(state("pause").id);
        settle(&["pause"], 200);
        let paused = state("pause");
        println!("CASE paused at {:.0} {}", paused.percent, paused.status);
        assert_eq!(paused.status, "paused");
        assert!(paused.percent > 0.0);
        OFFLINE.store(true, std::sync::atomic::Ordering::Relaxed);
        season(vec![EpisodeOption {
            players: vec![player("gone/ts/p.m3u8"), player("ok/ts/p.m3u8")],
            ..one("hors ligne")
        }]);
        thread::sleep(Duration::from_secs(2));
        let waiting = state("hors ligne");
        println!("CASE offline: {} {}", waiting.status, waiting.speed);
        assert_eq!((waiting.status.as_str(), waiting.speed.as_str()), ("running", OFFLINE_MESSAGE));
        OFFLINE.store(false, std::sync::atomic::Ordering::Relaxed);
        resume_download(paused.id);
        settle(&["pause", "reseau", "hors ligne"], 260);
        ["pause", "reseau", "hors ligne"].iter().for_each(|title| check(title));
        println!("CASE time {}s", elapsed());

        // Deleting leaves nothing.
        for job in download_jobs() {
            remove_download(job.id, true).unwrap();
        }
        let left = fs::read_dir(dir.0.join("out")).map_or(0, |entries| entries.count());
        println!("CASE left {left}");
        assert!(wrong.is_empty(), "{wrong:?}");
        assert_eq!(left, 0);
    }

    /// The quality of each episode, against the local test season:
    /// FAKE_SERVER=http://127.0.0.1:18800
    #[test]
    #[ignore = "needs the test season"]
    fn the_wanted_quality_is_found_or_approached() {
        let Ok(base) = std::env::var("FAKE_SERVER") else {
            return;
        };
        let _lock = lock_env();
        let dir = temp_dir("qualities");
        let mut env = EnvGuard::new();
        env.set("FREEFLIX_DOWNLOAD_STATE", dir.0.join("state.json").as_os_str());
        env.set("FREEFLIX_DOWNLOAD_DIR", dir.0.join("out").as_os_str());
        // a: 1080 720 360, b: 1080 480, c: 2160, x: dead.
        let run = |title: &str, players: &str, height: u32| {
            let players = players
                .chars()
                .map(|name| PlayOption {
                    name: name.to_string(),
                    url: format!("{base}/e1/{name}/master.m3u8"),
                    headers: Vec::new(),
                    language: String::new(),
                    slot_json: String::new(),
                    decryption_key: String::new(),
                })
                .collect();
            let episode = EpisodeOption {
                title: title.into(),
                url: title.into(),
                players,
            };
            download_season("Test".into(), vec![episode], "Série/Saison 1".into(), height, String::new()).unwrap();
            let find = || download_jobs().into_iter().find(|job| job.title == title).unwrap();
            let started = Instant::now();
            while !matches!(find().status.as_str(), "completed" | "error")
                && started.elapsed().as_secs() < 25
            {
                thread::sleep(Duration::from_millis(50));
            }
            let job = find();
            let name = Path::new(&job.path).file_name().unwrap().to_string_lossy().into_owned();
            println!("QUALITY {title} {players_height}: {} {name}", job.quality, players_height = height);
            (job.quality, name)
        };
        // Exactly the quality, even from the second or third player.
        assert_eq!(run("E1", "xab", 480), ("480p".into(), "E1 - 480p.mp4".into()));
        assert_eq!(run("E2", "bca", 720).0, "720p");
        // Missing everywhere: high stays high, low stays low.
        assert_eq!(run("E3", "cb", 720), ("1080p".into(), "E3 - 1080p.mp4".into()));
        assert_eq!(run("E4", "cb", 360).0, "480p");
        // Nothing twice, whatever the quality.
        let again = EpisodeOption {
            title: "E4".into(),
            url: "E4".into(),
            players: Vec::new(),
        };
        let folder = "Série/Saison 1".to_string();
        assert_eq!(download_season("Test".into(), vec![again], folder, 1080, String::new()).unwrap(), 0);
    }

    /// Real HLS episode: progress, pause, then resume with a dead link.
    #[test]
    #[ignore = "network"]
    fn live_episode_survives_an_expired_link() {
        use crate::api::media::{episode_players, open_season};
        let _lock = lock_env();
        let dir = temp_dir("live");
        let mut env = EnvGuard::new();
        env.set("FREEFLIX_DOWNLOAD_STATE", dir.0.join("state.json").as_os_str());
        env.set("FREEFLIX_DOWNLOAD_DIR", dir.0.join("out").as_os_str());
        let source = "French-Stream".to_string();
        let url = "https://french-stream.net/15110779-from-saison-1.html".to_string();
        let runtime = tokio::runtime::Runtime::new().unwrap();
        let season = runtime.block_on(open_season(source.clone(), url)).unwrap();
        let episode = season.groups[0].episodes[0].clone();
        let mut players = episode.players;
        if players.is_empty() {
            players = runtime
                .block_on(episode_players(source.clone(), episode.url))
                .unwrap();
        }
        eprintln!("{} players", players.len());
        let (index, link) = players
            .iter()
            .enumerate()
            .find_map(|(index, player)| match resolve_player(&source, player, 0) {
                Ok((link, _)) => Some((index, link)),
                Err(error) => {
                    eprintln!("{}: {error}", player.name);
                    None
                }
            })
            .expect("a working player");
        players.rotate_left(index);
        eprintln!("{} -> {}", players[0].name, link.0);
        let headers = link
            .1
            .into_iter()
            .map(|(name, value)| Header { name, value })
            .collect();
        let id = start_download(
            source,
            players,
            0,
            link.0,
            headers,
            "Episode 1".to_string(),
            "From - Saison 1".to_string(),
            "Auto".to_string(),
            String::new(),
        )
        .unwrap();
        let reach = |percent: f64| {
            let end = Instant::now() + Duration::from_secs(75);
            loop {
                let job = download_jobs().remove(0);
                if job.percent >= percent {
                    eprintln!("{:.1}% {} {}", job.percent, job.speed, job.eta);
                    return job.percent;
                }
                assert!(Instant::now() < end && job.status != "error", "{job:?}");
                thread::sleep(Duration::from_millis(300));
            }
        };
        let before = reach(1.0);
        pause_download(id.clone());
        while current_status(&id) != "paused" || is_active(&id) {
            thread::sleep(Duration::from_millis(100));
        }
        if let Some(spec) = specs().lock().unwrap().get_mut(&id) {
            spec.url = "https://127.0.0.1:9/expired.m3u8".to_string();
            spec.resolved_at = 0;
        }
        resume_download(id.clone());
        reach(before + 1.0);
        cancel_download(id.clone());
        while is_active(&id) {
            thread::sleep(Duration::from_millis(100));
        }
        assert!(!dir.0.join("out/From - Saison 1").exists());
    }

    #[test]
    #[ignore]
    fn download_smoke() {
        std::env::set_var("FREEFLIX_DOWNLOAD_DIR", "/tmp/freeflix-download-test");
        let id = start_download(
            String::new(),
            Vec::new(),
            0,
            "https://www.w3schools.com/html/mov_bbb.mp4".to_string(),
            Vec::new(),
            "FreeFlix download test".to_string(),
            String::new(),
            "Auto".to_string(),
            String::new(),
        )
        .expect("start");
        loop {
            let all = download_jobs();
            if let Some(job) = all.iter().find(|job| job.id == id) {
                eprintln!("{} {:.1}% {}", job.status, job.percent, job.speed);
                if !matches!(job.status.as_str(), "queued" | "running" | "pausing") {
                    assert_eq!(job.status, "completed", "error: {}", job.error);
                    assert!(Path::new(&job.path).is_file(), "missing {}", job.path);
                    break;
                }
            }
            thread::sleep(Duration::from_millis(500));
        }
    }

    /// Opening the application tries again what failed lately, not what was
    /// given up long ago nor what nobody knows how to ask for any more.
    #[test]
    fn the_whole_list_is_changed_at_once() {
        let _lock = lock_env();
        let dir = temp_dir("list");
        let mut env = EnvGuard::new();
        env.set("FREEFLIX_DOWNLOAD_STATE", dir.0.join("state.json").as_os_str());
        env.set("FREEFLIX_DOWNLOAD_DIR", dir.0.join("out").as_os_str());
        limits::set(2, 0, true);
        let now = now_unix();
        let names = ["list-old", "list-lost", "list-new", "list-waiting"];
        {
            let mut all = jobs().lock().unwrap();
            all.push(test_job(names[0], "error", now - 30 * 86_400));
            all.push(test_job(names[1], "error", now));
            all.push(test_job(names[2], "error", now));
            all.push(test_job(names[3], "queued", now));
            let mut known = specs().lock().unwrap();
            for name in [names[0], names[2], names[3]] {
                known.insert(name.to_string(), test_spec(name));
            }
        }
        let now_are = || names.map(current_status);
        resume_interrupted_downloads();
        assert_eq!(now_are(), ["error", "error", "queued", "queued"]);
        pause_all_downloads();
        assert_eq!(now_are(), ["error", "error", "paused", "paused"]);
        resume_all_downloads();
        assert_eq!(now_are(), ["queued"; 4]);
        for name in names {
            remove_download(name.to_string(), false).unwrap();
        }
        limits::set(2, 0, false);
    }
}
