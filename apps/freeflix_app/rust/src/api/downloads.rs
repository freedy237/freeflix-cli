//! In-app download manager.
//!
//! The terminal already relies on yt-dlp for HLS/resumable downloads; the GUI
//! drives the same tool through a small job manager. The app owns the queue,
//! progress, pause/resume/cancel and the Downloads folder; the user never types
//! a command. Platform-specific bundled binaries can replace the PATH lookup
//! later without changing this API.

use std::collections::HashMap;
use std::fs;
use std::io::{BufRead, BufReader};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::thread;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use anyhow::{anyhow, Result};
use serde_json::{json, Value};

use super::media::Header;

#[derive(Clone, Debug)]
pub struct DownloadJob {
    pub id: String,
    pub title: String,
    /// running | pausing | paused | cancelled | completed | error
    pub status: String,
    pub percent: f64,
    pub speed: String,
    pub eta: String,
    pub path: String,
    pub error: String,
    pub quality: String,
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
static PROCESSES: OnceLock<Mutex<HashMap<String, Arc<Mutex<Child>>>>> = OnceLock::new();
static INITIAL_STATE: OnceLock<LoadedState> = OnceLock::new();
static PERSIST_LOCK: OnceLock<Mutex<()>> = OnceLock::new();
static NEXT_ID: AtomicU64 = AtomicU64::new(0);

const VIDEO_EXTENSIONS: &[&str] = &["mp4", "mkv", "webm", "mov", "m4v", "avi", "ts"];
const DOWNLOAD_STATE_VERSION: u64 = 1;
const INTERRUPTED_MESSAGE: &str =
    "Téléchargement interrompu au redémarrage. Reprends-le pour continuer.";

fn jobs() -> &'static Mutex<Vec<DownloadJob>> {
    JOBS.get_or_init(|| Mutex::new(initial_state().jobs.clone()))
}

fn specs() -> &'static Mutex<HashMap<String, DownloadSpec>> {
    SPECS.get_or_init(|| Mutex::new(initial_state().specs.clone()))
}

fn persist_lock() -> &'static Mutex<()> {
    PERSIST_LOCK.get_or_init(|| Mutex::new(()))
}

fn processes() -> &'static Mutex<HashMap<String, Arc<Mutex<Child>>>> {
    PROCESSES.get_or_init(|| Mutex::new(HashMap::new()))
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

fn downloads_root() -> PathBuf {
    if let Ok(directory) = std::env::var("FREEFLIX_DOWNLOAD_DIR") {
        if !directory.trim().is_empty() {
            return PathBuf::from(directory);
        }
    }
    let home = std::env::var("HOME").unwrap_or_else(|_| ".".to_string());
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
    let home = std::env::var("HOME").ok();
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
        "status": &job.status,
        "percent": job.percent,
        "speed": &job.speed,
        "eta": &job.eta,
        "path": &job.path,
        "error": &job.error,
        "quality": &job.quality,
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
        status,
        percent: if percent.is_finite() {
            percent.clamp(0.0, 100.0)
        } else {
            0.0
        },
        speed: text_field(object, "speed"),
        eta: text_field(object, "eta"),
        path: text_field(object, "path"),
        error: text_field(object, "error"),
        quality: text_field(object, "quality"),
        created_at: object
            .get("created_at")
            .and_then(Value::as_i64)
            .unwrap_or(0),
    })
}

fn spec_from_value(value: &Value) -> Option<DownloadSpec> {
    let object = value.as_object()?;
    let id = text_field(object, "id");
    let url = text_field(object, "url");
    let out_dir = text_field(object, "out_dir");
    let temp_dir = text_field(object, "temp_dir");
    let stem = text_field(object, "stem");
    if id.is_empty()
        || url.trim().is_empty()
        || out_dir.is_empty()
        || temp_dir.is_empty()
        || stem.is_empty()
    {
        return None;
    }
    let headers = object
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
        .unwrap_or_default();
    Some(DownloadSpec {
        id,
        url,
        headers,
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
    fs::write(&tmp, serde_json::to_string_pretty(&value)?)?;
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
        if job.status == "running" || job.status == "pausing" {
            job.status = "paused".to_string();
            job.speed.clear();
            job.eta.clear();
            job.error = INTERRUPTED_MESSAGE.to_string();
            changed = true;
        }
    }
    let before = specs.len();
    specs.retain(|id, _| {
        jobs.iter()
            .any(|job| job.id == *id && job.status != "completed")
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
    let parent = path.parent()?;
    let file_name = path.file_name()?;
    let root = fs::canonicalize(downloads_root()).ok()?;
    let parent = fs::canonicalize(parent).ok()?;
    if !parent.starts_with(&root) {
        return None;
    }
    Some((root, parent.join(file_name)))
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
    trimmed.chars().take(160).collect()
}

fn find_tool(name: &str) -> String {
    let mut candidates = vec![
        PathBuf::from(format!("/usr/bin/{name}")),
        PathBuf::from(format!("/usr/local/bin/{name}")),
        PathBuf::from(format!("/snap/bin/{name}")),
    ];
    if let Ok(home) = std::env::var("HOME") {
        candidates.push(Path::new(&home).join(".local/bin").join(name));
    }
    for candidate in candidates {
        if candidate.is_file() {
            return candidate.to_string_lossy().to_string();
        }
    }
    name.to_string()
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

fn remove_spec(id: &str) {
    if let Ok(mut all) = specs().lock() {
        all.remove(id);
    }
}

fn current_status(id: &str) -> String {
    jobs()
        .lock()
        .ok()
        .and_then(|all| all.iter().find(|job| job.id == id).map(|job| job.status.clone()))
        .unwrap_or_default()
}

fn parse_progress(line: &str, id: &str) {
    let Some(payload) = line.strip_prefix("download:") else {
        return;
    };
    let parts: Vec<&str> = payload.split('|').collect();
    if parts.len() < 5 {
        return;
    }
    let downloaded: f64 = parts[0].trim().parse().unwrap_or(0.0);
    let total: f64 = parts[1].trim().parse().unwrap_or(0.0);
    let percent_text = parts[2].trim().trim_end_matches('%');
    let mut percent: f64 = percent_text.parse().unwrap_or(0.0);
    if !percent.is_finite() || percent <= 0.0 {
        if total > 0.0 {
            percent = (downloaded / total) * 100.0;
        }
    }
    let percent = percent.clamp(0.0, 100.0);
    let speed = parts[3].trim().to_string();
    let eta = parts[4].trim().to_string();
    update_job(id, |job| {
        if job.status == "running" {
            job.percent = percent;
            job.speed = speed;
            job.eta = eta;
        }
    });
}

fn spawn_worker(id: String) {
    let spec = specs().lock().ok().and_then(|all| all.get(&id).cloned());
    let status = current_status(&id);
    if status == "pausing" {
        update_job_and_persist(&id, |job| {
            if job.status == "pausing" {
                job.status = "paused".to_string();
                job.speed.clear();
                job.eta.clear();
            }
        });
        return;
    }
    if status == "cancelled" {
        if let Some(spec) = spec.as_ref() {
            remove_temp_dir(&spec.temp_dir);
        }
        return;
    }
    if status != "running" {
        return;
    }
    let Some(spec) = spec else {
        update_job_and_persist(&id, |job| {
            job.status = "error".to_string();
            job.error = "Tâche de téléchargement introuvable.".to_string();
            job.speed.clear();
            job.eta.clear();
        });
        return;
    };
    if spec.url.trim().is_empty() || spec.url.trim_start().starts_with('-') {
        update_job_and_persist(&id, |job| {
            job.status = "error".to_string();
            job.error = "URL de téléchargement invalide.".to_string();
            job.speed.clear();
            job.eta.clear();
        });
        return;
    }
    update_job(&id, |job| {
        if job.status == "running" {
            job.error.clear();
        }
    });
    persist_state();

    let tool = find_tool("yt-dlp");
    let mut command = Command::new(&tool);
    command
        .arg("--no-warnings")
        .arg("--newline")
        .arg("--no-playlist")
        .arg("--continue")
        .arg("--no-overwrites")
        .arg("--downloader")
        .arg("native")
        .arg("--concurrent-fragments")
        .arg("8")
        .arg("--abort-on-unavailable-fragments")
        .arg("--fragment-retries")
        .arg("50")
        .arg("--retries")
        .arg("20")
        .arg("--file-access-retries")
        .arg("10")
        .arg("--retry-sleep")
        .arg("2")
        .arg("--socket-timeout")
        .arg("30")
        .arg("--merge-output-format")
        .arg("mp4")
        .arg("--no-colors")
        .arg("--progress-template")
        .arg("download:%(progress.downloaded_bytes)s|%(progress.total_bytes_estimate)s|%(progress._percent_str)s|%(progress._speed_str)s|%(progress._eta_str)s")
        .arg("-P")
        .arg(format!("home:{}", spec.out_dir.display()))
        .arg("-P")
        .arg(format!("temp:{}", spec.temp_dir.display()))
        .arg("-o")
        .arg(format!("{}.%(ext)s", spec.stem));
    for (name, value) in &spec.headers {
        let value = value.replace(['\r', '\n'], " ");
        if !value.trim().is_empty() {
            command.arg("--add-header").arg(format!("{name}: {value}"));
        }
    }
    command
        .arg(&spec.url)
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());

    let mut child = match command.spawn() {
        Ok(child) => child,
        Err(error) => {
            update_job_and_persist(&id, |job| {
                job.status = "error".to_string();
                job.speed.clear();
                job.eta.clear();
                job.error = format!("Impossible de lancer yt-dlp : {error}");
            });
            return;
        }
    };
    let stdout = child.stdout.take();
    let stderr = child.stderr.take();
    let child = Arc::new(Mutex::new(child));
    if let Ok(mut all) = processes().lock() {
        all.insert(id.clone(), child.clone());
    }

    let stdout_id = id.clone();
    let stdout_thread = thread::spawn(move || {
        if let Some(stdout) = stdout {
            for line in BufReader::new(stdout).lines().flatten() {
                parse_progress(&line, &stdout_id);
            }
        }
    });
    let stderr_thread = thread::spawn(move || {
        let mut lines = Vec::new();
        if let Some(stderr) = stderr {
            for line in BufReader::new(stderr).lines().flatten() {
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

    let mut exit_status = None;
    loop {
        let status = child
            .lock()
            .ok()
            .and_then(|mut child| child.try_wait().ok())
            .flatten();
        if let Some(status) = status {
            exit_status = Some(status);
            break;
        }
        thread::sleep(Duration::from_millis(200));
    }
    let _ = stdout_thread.join();
    let errors = stderr_thread.join().unwrap_or_default();
    if let Ok(mut all) = processes().lock() {
        let should_remove = all
            .get(&id)
            .map(|current| Arc::ptr_eq(current, &child))
            .unwrap_or(true);
        if should_remove {
            all.remove(&id);
        }
    }

    let status_now = current_status(&id);
    if status_now == "pausing" {
        update_job_and_persist(&id, |job| {
            job.status = "paused".to_string();
            job.speed.clear();
            job.eta.clear();
        });
        return;
    }
    if status_now == "cancelled" {
        remove_temp_dir(&spec.temp_dir);
        return;
    }
    if exit_status.map(|status| status.success()).unwrap_or(false) {
        let path = find_output(&spec.out_dir, &spec.stem).unwrap_or_default();
        let valid = !path.is_empty()
            && Path::new(&path)
                .metadata()
                .map(|metadata| metadata.len() > 0)
                .unwrap_or(false);
        if valid {
            remove_temp_dir(&spec.temp_dir);
            update_job(&id, |job| {
                job.status = "completed".to_string();
                job.percent = 100.0;
                job.speed.clear();
                job.eta.clear();
                job.path = path.clone();
                job.error.clear();
            });
            remove_spec(&id);
            persist_state();
        } else {
            update_job_and_persist(&id, |job| {
                job.status = "error".to_string();
                job.speed.clear();
                job.eta.clear();
                job.error = "Le fichier téléchargé est introuvable ou vide.".to_string();
            });
        }
    } else {
        let error = errors.join("\n");
        let error = if error.trim().is_empty() {
            "yt-dlp n'a pas pu terminer le téléchargement.".to_string()
        } else {
            error.chars().take(1200).collect()
        };
        update_job_and_persist(&id, |job| {
            job.status = "error".to_string();
            job.speed.clear();
            job.eta.clear();
            job.error = error.clone();
        });
    }
}

/// Start a download of an already resolved stream (optionally a specific HLS
/// variant URL). Returns the job id; progress is polled through `download_jobs`.
pub fn start_download(
    url: String,
    headers: Vec<Header>,
    title: String,
    subfolder: String,
    quality: String,
) -> Result<String> {
    if url.trim().is_empty() {
        return Err(anyhow!("URL de téléchargement vide"));
    }
    if url.trim_start().starts_with('-') {
        return Err(anyhow!("URL de téléchargement invalide"));
    }
    let id = new_id();
    let safe_subfolder = sanitize_file_name(&subfolder);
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
    let base_stem = sanitize_file_name(&title);
    let stem = if quality.eq_ignore_ascii_case("Auto") {
        base_stem
    } else {
        sanitize_file_name(&format!("{base_stem} - {quality}"))
    };

    if let Some(existing) = find_output(&out_dir, &stem) {
        jobs()
            .lock()
            .map_err(|_| anyhow!("état des téléchargements verrouillé"))?
            .insert(
                0,
                DownloadJob {
                    id: id.clone(),
                    title,
                    status: "completed".to_string(),
                    percent: 100.0,
                    speed: String::new(),
                    eta: String::new(),
                    path: existing,
                    error: String::new(),
                    quality,
                    created_at: now_unix(),
                },
            );
        persist_state();
        return Ok(id);
    }

    let temp_dir = out_dir.join(".temp").join(&id);
    fs::create_dir_all(&temp_dir)?;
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
                status: "running".to_string(),
                percent: 0.0,
                speed: String::new(),
                eta: String::new(),
                path: String::new(),
                error: String::new(),
                quality,
                created_at: now_unix(),
            },
        );
    persist_state();
    let worker_id = id.clone();
    thread::spawn(move || spawn_worker(worker_id));
    Ok(id)
}

pub fn download_jobs() -> Vec<DownloadJob> {
    let mut all = jobs().lock().map(|all| all.clone()).unwrap_or_default();
    all.sort_by(|left, right| right.created_at.cmp(&left.created_at));
    all
}

pub fn pause_download(id: String) {
    update_job(&id, |job| {
        if job.status == "running" {
            job.status = "pausing".to_string();
            job.speed.clear();
            job.eta.clear();
        }
    });
    persist_state();
    let child = processes().lock().ok().and_then(|all| all.get(&id).cloned());
    if let Some(child) = child {
        if let Ok(mut child) = child.lock() {
            let _ = child.kill();
        }
    }
}

pub fn resume_download(id: String) {
    let status = current_status(&id);
    if status != "paused" && status != "error" && status != "cancelled" {
        return;
    }
    update_job(&id, |job| {
        job.status = "running".to_string();
        job.error.clear();
    });
    persist_state();
    let worker_id = id.clone();
    thread::spawn(move || spawn_worker(worker_id));
}

pub fn cancel_download(id: String) {
    update_job(&id, |job| {
        if job.status == "running" || job.status == "pausing" || job.status == "paused" {
            job.status = "cancelled".to_string();
            job.speed.clear();
            job.eta.clear();
        }
    });
    persist_state();
    let child = processes().lock().ok().and_then(|all| all.get(&id).cloned());
    if let Some(child) = child {
        if let Ok(mut child) = child.lock() {
            let _ = child.kill();
        }
    }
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
        if let Some((_, target)) = safe_download_path(&path) {
            if target.is_file() {
                fs::remove_file(&target)?;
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
    use super::*;

    static TEST_ENV_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());

    fn lock_env() -> std::sync::MutexGuard<'static, ()> {
        TEST_ENV_LOCK
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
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
            status: status.to_string(),
            percent: 42.5,
            speed: "1.2MiB/s".to_string(),
            eta: "00:30".to_string(),
            path: format!("/tmp/out/{id}.mp4"),
            error: String::new(),
            quality: "1080p".to_string(),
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
        }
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
        let jobs = vec![running, pausing, paused, completed, error, cancelled];
        let mut specs = HashMap::new();
        for id in [
            "job-running",
            "job-pausing",
            "job-paused",
            "job-completed",
            "job-error",
            "job-cancelled",
            "job-orphan",
        ] {
            specs.insert(id.to_string(), test_spec(id));
        }

        write_state_file(&path, &jobs, &specs).expect("write state");
        let loaded = startup_state(Some(&path));

        let find = |id: &str| loaded.jobs.iter().find(|job| job.id == id).expect("job");
        let running = find("job-running");
        assert_eq!(running.status, "paused");
        assert_eq!(running.error, INTERRUPTED_MESSAGE);
        assert_eq!(running.percent, 25.0);
        assert!(running.speed.is_empty());
        assert!(running.eta.is_empty());
        let pausing = find("job-pausing");
        assert_eq!(pausing.status, "paused");
        assert_eq!(pausing.error, INTERRUPTED_MESSAGE);
        assert_eq!(pausing.percent, 50.0);
        assert!(pausing.speed.is_empty());
        assert!(pausing.eta.is_empty());
        assert_eq!(find("job-paused").status, "paused");
        assert_eq!(find("job-completed").status, "completed");
        assert_eq!(find("job-error").status, "error");
        assert_eq!(find("job-cancelled").status, "cancelled");

        assert!(loaded.specs.contains_key("job-running"));
        assert!(loaded.specs.contains_key("job-pausing"));
        assert!(loaded.specs.contains_key("job-paused"));
        assert!(loaded.specs.contains_key("job-error"));
        assert!(loaded.specs.contains_key("job-cancelled"));
        assert!(!loaded.specs.contains_key("job-completed"));
        assert!(!loaded.specs.contains_key("job-orphan"));

        let persisted = load_state_file(&path);
        let persisted_running = persisted
            .jobs
            .iter()
            .find(|job| job.id == "job-running")
            .expect("persisted job");
        assert_eq!(persisted_running.status, "paused");
        assert_eq!(persisted_running.error, INTERRUPTED_MESSAGE);
        assert!(!persisted.specs.contains_key("job-completed"));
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

        // This is the only test that initializes the process-wide queues; all
        // others stay on the file helpers so the environment stays isolated.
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
    #[ignore]
    fn download_smoke() {
        std::env::set_var("FREEFLIX_DOWNLOAD_DIR", "/tmp/freeflix-download-test");
        let id = start_download(
            "https://www.w3schools.com/html/mov_bbb.mp4".to_string(),
            Vec::new(),
            "FreeFlix download test".to_string(),
            String::new(),
            "Auto".to_string(),
        )
        .expect("start");
        loop {
            let all = download_jobs();
            if let Some(job) = all.iter().find(|job| job.id == id) {
                eprintln!("{} {:.1}% {}", job.status, job.percent, job.speed);
                if job.status != "running" && job.status != "pausing" {
                    assert_eq!(job.status, "completed", "error: {}", job.error);
                    assert!(Path::new(&job.path).is_file(), "missing {}", job.path);
                    break;
                }
            }
            thread::sleep(Duration::from_millis(500));
        }
    }
}
