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
struct DownloadSpec {
    id: String,
    url: String,
    headers: Vec<(String, String)>,
    title: String,
    quality: String,
    out_dir: PathBuf,
    temp_dir: PathBuf,
    stem: String,
}

static JOBS: OnceLock<Mutex<Vec<DownloadJob>>> = OnceLock::new();
static SPECS: OnceLock<Mutex<HashMap<String, DownloadSpec>>> = OnceLock::new();
static PROCESSES: OnceLock<Mutex<HashMap<String, Arc<Mutex<Child>>>>> = OnceLock::new();
static NEXT_ID: AtomicU64 = AtomicU64::new(0);

const VIDEO_EXTENSIONS: &[&str] = &["mp4", "mkv", "webm", "mov", "m4v", "avi", "ts"];

fn jobs() -> &'static Mutex<Vec<DownloadJob>> {
    JOBS.get_or_init(|| Mutex::new(Vec::new()))
}

fn specs() -> &'static Mutex<HashMap<String, DownloadSpec>> {
    SPECS.get_or_init(|| Mutex::new(HashMap::new()))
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
    let Some(spec) = specs().lock().ok().and_then(|all| all.get(&id).cloned()) else {
        update_job(&id, |job| {
            job.status = "error".to_string();
            job.error = "Tâche de téléchargement introuvable.".to_string();
        });
        return;
    };
    update_job(&id, |job| {
        if job.status != "paused" {
            job.status = "running".to_string();
            job.error.clear();
        }
    });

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
            update_job(&id, |job| {
                job.status = "error".to_string();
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
        update_job(&id, |job| {
            job.status = "paused".to_string();
            job.speed.clear();
            job.eta.clear();
        });
        return;
    }
    if status_now == "cancelled" {
        let _ = fs::remove_dir_all(&spec.temp_dir);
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
            let _ = fs::remove_dir_all(&spec.temp_dir);
            update_job(&id, |job| {
                job.status = "completed".to_string();
                job.percent = 100.0;
                job.speed.clear();
                job.eta.clear();
                job.path = path.clone();
                job.error.clear();
            });
        } else {
            update_job(&id, |job| {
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
        update_job(&id, |job| {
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
        let root = downloads_root();
        if path.starts_with(&root) && path.is_file() {
            fs::remove_file(&path)?;
        }
    }
    if let Ok(mut all) = jobs().lock() {
        all.retain(|job| job.id != id);
    }
    if let Ok(mut all) = specs().lock() {
        all.remove(&id);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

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
