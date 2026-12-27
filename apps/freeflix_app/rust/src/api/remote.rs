//! What the project publishes on GitHub: the present address of each source,
//! so that a move does not need a new version, and the new versions.

use std::collections::HashMap;
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, SystemTime};

use anyhow::{bail, Result};
use freeflix_http::{HttpClient, WreqHttpClient};
use serde_json::Value;
use sha2::{Digest, Sha256};

const ADDRESSES: &str =
    "https://raw.githubusercontent.com/freedy237/freeflix-cli/main/apps/freeflix_app/sources.json";
const RELEASES: &str = "https://api.github.com/repos/freedy237/freeflix-cli/releases?per_page=12";
const FEED: &str = "https://github.com/freedy237/freeflix-cli/releases.atom";
const OUR_FILES: &str = "https://github.com/freedy237/freeflix-cli/releases/download/";
const FILE: &str = "sources.json";
const ASK_EVERY: Duration = Duration::from_secs(12 * 3600);

const KNOWN: &[(&str, &str)] = &[
    ("Anime-Sama", "https://anime-sama.tv"),
    ("French-Stream", "https://fs26.lol"),
    ("Coflix", "https://coflix.ac"),
    ("HiAnime", "https://hianime.at"),
    ("French-Manga", "https://w16.french-manga.net"),
];

fn published() -> &'static Mutex<HashMap<String, String>> {
    static PUBLISHED: OnceLock<Mutex<HashMap<String, String>>> = OnceLock::new();
    PUBLISHED.get_or_init(|| {
        let text = super::state::state_dir()
            .ok()
            .and_then(|folder| fs::read_to_string(folder.join(FILE)).ok())
            .unwrap_or_default();
        Mutex::new(parse_addresses(&text))
    })
}

/// Address of a source, empty for one without a site of its own.
pub(crate) fn address(source: &str) -> String {
    let moved = published().lock().ok().and_then(|all| all.get(source).cloned());
    moved.unwrap_or_else(|| {
        KNOWN
            .iter()
            .find(|(name, _)| *name == source)
            .map(|(_, address)| address.to_string())
            .unwrap_or_default()
    })
}

/// Only known sources, only plain secure addresses.
fn parse_addresses(text: &str) -> HashMap<String, String> {
    let Ok(Value::Object(all)) = serde_json::from_str::<Value>(text) else {
        return HashMap::new();
    };
    all.into_iter()
        .filter_map(|(source, value)| {
            KNOWN.iter().find(|(name, _)| *name == source)?;
            let parsed = url::Url::parse(value.as_str()?).ok()?;
            let plain = parsed.scheme() == "https"
                && parsed.domain().is_some_and(|domain| domain.contains('.'))
                && parsed.port().is_none()
                && parsed.username().is_empty()
                && matches!(parsed.path(), "" | "/")
                && parsed.query().is_none();
            plain.then(|| (source, format!("https://{}", parsed.domain().unwrap_or_default())))
        })
        .collect()
}

async fn get(url: &str) -> Option<String> {
    let http = WreqHttpClient::new().ok()?;
    let answer = tokio::time::timeout(Duration::from_secs(15), http.get(url)).await.ok()?.ok()?;
    (answer.status == 200).then(|| answer.body)
}

/// Twice a day at most.
pub async fn refresh_addresses() {
    let Ok(folder) = super::state::state_dir() else {
        return;
    };
    let path = folder.join(FILE);
    let recent = fs::metadata(&path)
        .and_then(|data| data.modified())
        .ok()
        .and_then(|at| SystemTime::now().duration_since(at).ok())
        .is_some_and(|age| age < ASK_EVERY);
    if recent {
        return;
    }
    let Some(text) = get(ADDRESSES).await else {
        return;
    };
    let fresh = parse_addresses(&text);
    if fresh.is_empty() {
        return;
    }
    let _ = fs::write(path, text);
    if let Ok(mut all) = published().lock() {
        *all = fresh;
    }
}

#[derive(Clone, Debug)]
pub struct AppUpdate {
    pub version: String,
    /// The file for this system, or the page when there is none.
    pub url: String,
    pub page: String,
    /// Bytes of the file, 0 when unknown.
    pub size: f64,
}

/// A version newer than `current`, with the file for `system` ("linux",
/// "windows", "macos", "ios" or "android").
/// Fails when nobody can tell, which is not the same as having the last one.
pub async fn app_update(current: String, system: String) -> Result<Option<AppUpdate>> {
    let system = if system == "linux" {
        let package = linux_packages();
        if package.is_empty() {
            linux_local_kind().to_string()
        } else {
            package.to_string()
        }
    } else {
        system
    };
    let arm = cfg!(target_arch = "aarch64")
        && matches!(
            system.as_str(),
            "windows" | "deb" | "rpm" | "local-deb" | "local-rpm"
        );
    look_for(RELEASES, FEED, OUR_FILES, &current, &system, arm).await
}

async fn look_for(
    releases: &str,
    feed: &str,
    files: &str,
    current: &str,
    system: &str,
    arm: bool,
) -> Result<Option<AppUpdate>> {
    if let Some(releases) = get(releases).await.and_then(|text| serde_json::from_str(&text).ok()) {
        return Ok(newer(&releases, current, system, arm));
    }
    // GitHub answers sixty questions an hour to one address, and a mobile
    // network has thousands of phones behind the same: this page has no limit.
    let Some(feed) = get(feed).await else {
        bail!("GitHub ne répond pas");
    };
    for version in newer_in_feed(&feed, current) {
        let Some(found) = usual_file(files, &version, system, arm) else {
            return Ok(Some(page_only(&version)));
        };
        // Published with the file: it tells that the file is there.
        if get(&format!("{}.sha256", found.url)).await.is_some() {
            return Ok(Some(found));
        }
    }
    Ok(None)
}

fn page_of(tag: &str) -> String {
    format!("https://github.com/freedy237/freeflix-cli/releases/tag/{tag}")
}

fn page_only(version: &str) -> AppUpdate {
    let page = page_of(&format!("app-v{version}"));
    AppUpdate { version: version.to_string(), url: page.clone(), page, size: 0.0 }
}

/// Versions of the application after `current`, latest first.
fn newer_in_feed(feed: &str, current: &str) -> Vec<String> {
    let mut found: Vec<String> = feed
        .split("/releases/tag/app-v")
        .skip(1)
        .filter_map(|rest| rest.split(['"', '<', '&']).next())
        .filter(|version| {
            !version.is_empty()
                && version.chars().all(|one| one.is_ascii_alphanumeric() || ".-".contains(one))
                && numbers(version) > numbers(current)
        })
        .map(str::to_string)
        .collect();
    found.sort_by_key(|version| std::cmp::Reverse(numbers(version)));
    found.dedup();
    found
}

/// The names given by the scripts of `packaging`.
fn usual_file(files: &str, version: &str, system: &str, arm: bool) -> Option<AppUpdate> {
    let name = match (system, arm) {
        ("android", _) => "app-release.apk".to_string(),
        ("ios", _) => format!("freeflix-app-{version}-ios.ipa"),
        ("macos", _) => format!("freeflix-app-{version}-macos-arm64.dmg"),
        ("windows", false) => format!("freeflix-app-{version}-windows-x86_64-setup.exe"),
        ("windows", true) => format!("freeflix-app-{version}-windows-arm64-setup.exe"),
        ("deb" | "local-deb", false) => format!("freeflix-app_{version}-1_amd64.deb"),
        ("deb" | "local-deb", true) => format!("freeflix-app_{version}-1_arm64.deb"),
        ("rpm" | "local-rpm", false) => format!("freeflix-app-{version}-1.x86_64.rpm"),
        ("rpm" | "local-rpm", true) => format!("freeflix-app-{version}-1.aarch64.rpm"),
        _ => return None,
    };
    let tag = format!("{}-v{version}", if arm { "arm" } else { "app" });
    Some(AppUpdate {
        version: version.to_string(),
        url: format!("{files}{tag}/{name}"),
        page: page_of(&tag),
        size: 0.0,
    })
}

/// Android asks for it with the application closed. Each version is told once:
/// title and text separated by a tab, or nothing.
#[cfg(target_os = "android")]
pub(crate) fn update_in_background() -> String {
    let look = freeflix_http::block_on_io(app_update(own_version(), "android".to_string()));
    let Ok(Ok(Some(update))) = look else {
        return String::new();
    };
    let Ok(told) = super::state::state_dir().map(|folder| folder.join("update.told")) else {
        return String::new();
    };
    if fs::read_to_string(&told).is_ok_and(|known| known == update.version) {
        return String::new();
    }
    if fs::write(&told, &update.version).is_err() {
        return String::new();
    }
    if super::language::language_prefs().interface == "en" {
        format!("FreeFlix {} is available\tTouch to update.", update.version)
    } else {
        format!("FreeFlix {} est disponible\tTouche pour mettre à jour.", update.version)
    }
}

/// The one of the application this engine was built with.
#[cfg_attr(not(target_os = "android"), allow(dead_code))]
fn own_version() -> String {
    include_str!("../../../pubspec.yaml")
        .lines()
        .find_map(|line| line.strip_prefix("version: "))
        .and_then(|version| version.split('+').next())
        .unwrap_or_default()
        .trim()
        .to_string()
}

fn has_tool(name: &str) -> bool {
    std::process::Command::new(name)
        .arg("--version")
        .output()
        .is_ok_and(|answer| answer.status.success())
}

/// A portable Linux installation is a folder holding the executable, its
/// libraries and its Flutter assets. It can update itself by extracting the
/// published package, without administrator rights.
fn linux_local_kind() -> &'static str {
    let Some(root) = std::env::current_exe()
        .ok()
        .and_then(|program| program.parent().map(Path::to_path_buf))
    else {
        return "linux";
    };
    let bundle = root.join("data/flutter_assets/version.json").is_file()
        && root.join("lib/libapp.so").is_file();
    if !bundle {
        return "linux";
    }
    if has_tool("dpkg-deb") {
        "local-deb"
    } else if has_tool("rpm2cpio") || has_tool("bsdtar") {
        "local-rpm"
    } else {
        "linux"
    }
}

/// "rpm" or "deb" when this very application was installed by the system; a
/// copy in the personal folder is not the business of a package. Fedora can
/// have dpkg and Debian rpm: only the owner of the file tells.
fn linux_packages() -> &'static str {
    let Ok(program) = std::env::current_exe() else {
        return "";
    };
    if !program.starts_with("/usr/") {
        return "";
    }
    let owns = |tool: &str, question: &str| {
        std::process::Command::new(tool)
            .arg(question)
            .arg(&program)
            .output()
            .is_ok_and(|answer| answer.status.success())
    };
    match () {
        _ if owns("rpm", "-qf") => "rpm",
        _ if owns("dpkg", "-S") => "deb",
        _ => "",
    }
}

/// Bytes received and expected by the transfer under way.
static RECEIVED: AtomicU64 = AtomicU64::new(0);
static EXPECTED: AtomicU64 = AtomicU64::new(0);

/// From 0 to 1.
#[flutter_rust_bridge::frb(sync)]
pub fn update_progress() -> f64 {
    let expected = EXPECTED.load(Ordering::Relaxed);
    if expected == 0 {
        return 0.0;
    }
    (RECEIVED.load(Ordering::Relaxed) as f64 / expected as f64).min(1.0)
}

/// Download the file of an update in `folder` and check it against the
/// fingerprint published with it. Returns its path. What was received before a
/// cut is kept, and the next call goes on from there.
pub async fn download_update(url: String, folder: String) -> Result<String> {
    if !url.starts_with(OUR_FILES) {
        bail!("adresse de mise à jour inconnue");
    }
    fetch_update(url, PathBuf::from(folder)).await
}

async fn fetch_update(url: String, folder: PathBuf) -> Result<String> {
    tokio::task::spawn_blocking(move || {
        let http = WreqHttpClient::new()?;
        freeflix_http::block_on_io(async move {
            let name = url.rsplit('/').next().unwrap_or_default().to_string();
            fs::create_dir_all(&folder)?;
            let (file, partial) = (folder.join(&name), folder.join(format!("{name}.part")));
            // Those of the previous versions.
            for old in fs::read_dir(&folder)?.flatten() {
                if old.path() != file && old.path() != partial {
                    let _ = fs::remove_file(old.path());
                }
            }
            let sum = http.get(&format!("{url}.sha256")).await?;
            let sum = sum.body.split_whitespace().next().unwrap_or_default().to_lowercase();
            if sum.len() != 64 {
                bail!("empreinte de la mise à jour introuvable");
            }
            if fingerprint(&file).is_ok_and(|known| known == sum) {
                return Ok(file.to_string_lossy().into_owned());
            }
            let mut failures = 0;
            while let Err(error) = receive(&http, &url, &partial).await {
                failures += 1;
                if failures == 5 {
                    return Err(error);
                }
                tokio::time::sleep(Duration::from_secs(failures * 2)).await;
            }
            if fingerprint(&partial)? != sum {
                let _ = fs::remove_file(&partial);
                bail!("le fichier reçu est abîmé, réessaie");
            }
            fs::rename(&partial, &file)?;
            Ok(file.to_string_lossy().into_owned())
        })?
    })
    .await?
}

/// Everything that is missing at the end of `partial`.
async fn receive(http: &WreqHttpClient, url: &str, partial: &Path) -> Result<()> {
    let known = fs::metadata(partial).map(|file| file.len()).unwrap_or(0);
    let range = format!("bytes={known}-");
    let headers = [("Range", range.as_str())];
    let mut answer = http.open(url, if known > 0 { &headers } else { &[] }).await?;
    let going_on = answer.status == 206;
    match answer.status {
        200 | 206 => {}
        // Everything is there already: the fingerprint tells.
        416 if known > 0 => return Ok(()),
        status => bail!("HTTP {status}"),
    }
    let start = if going_on { known } else { 0 };
    RECEIVED.store(start, Ordering::Relaxed);
    let expected = answer.length.map(|length| start + length);
    EXPECTED.store(expected.unwrap_or(0), Ordering::Relaxed);
    let mut file = fs::OpenOptions::new()
        .create(true)
        .write(true)
        .append(going_on)
        .truncate(!going_on)
        .open(partial)?;
    while let Some(piece) = tokio::time::timeout(Duration::from_secs(30), answer.chunk()).await?? {
        file.write_all(&piece)?;
        RECEIVED.fetch_add(piece.len() as u64, Ordering::Relaxed);
    }
    let received = RECEIVED.load(Ordering::Relaxed);
    if expected.is_some_and(|expected| received < expected) {
        bail!("connexion coupée");
    }
    Ok(())
}

/// SHA-256 of a file, read piece by piece.
fn fingerprint(path: &Path) -> Result<String> {
    let mut file = fs::File::open(path)?;
    let mut hash = Sha256::new();
    std::io::copy(&mut file, &mut hash)?;
    Ok(hash.finalize().iter().map(|byte| format!("{byte:02x}")).collect())
}

fn numbers(version: &str) -> Vec<u32> {
    version
        .split(['-', '+'])
        .next()
        .unwrap_or_default()
        .split('.')
        .map(|part| part.parse().unwrap_or(0))
        .collect()
}

/// `arm`: this computer needs the files made for ARM processors. They have a
/// release of their own, "arm-v1.1.0": versions up to 1.0.2 take the first file
/// that ends well, whatever the processor.
fn newer(releases: &Value, current: &str, system: &str, arm: bool) -> Option<AppUpdate> {
    let ending = match system {
        "android" => ".apk",
        "ios" => ".ipa",
        "windows" => ".exe",
        "macos" => ".dmg",
        "deb" | "local-deb" => ".deb",
        "rpm" | "local-rpm" => ".rpm",
        // The page explains what to do.
        _ => "",
    };
    let all = releases.as_array()?;
    let public = |release: &&Value| !release["draft"].as_bool().unwrap_or(false);
    let mut found: Vec<(&str, &Value)> = all
        .iter()
        .filter(public)
        .filter_map(|release| Some((release["tag_name"].as_str()?.strip_prefix("app-v")?, release)))
        .filter(|(version, _)| numbers(version) > numbers(current))
        .collect();
    found.sort_by_key(|(version, _)| std::cmp::Reverse(numbers(version)));
    // The last one that this device can install. The files come one after the
    // other, and one of them may never do: no use telling about it before.
    found.into_iter().find_map(|(version, release)| {
        let release = if arm {
            let tag = format!("arm-v{version}");
            all.iter().filter(public).find(|one| one["tag_name"] == tag.as_str())?
        } else {
            release
        };
        let page = release["html_url"].as_str()?.to_string();
        let files: Vec<(&str, f64)> = release["assets"]
            .as_array()?
            .iter()
            .filter_map(|asset| {
                let size = asset["size"].as_f64().unwrap_or(0.0);
                Some((asset["browser_download_url"].as_str()?, size))
            })
            .filter(|(url, _)| !ending.is_empty() && url.ends_with(ending))
            .collect();
        // The APK for every phone, when there are several.
        let file = files.iter().find(|(url, _)| url.contains("app-release")).or(files.first());
        let (url, size) = match file {
            Some((url, size)) => (url.to_string(), *size),
            None if ending.is_empty() => (page.clone(), 0.0),
            None => return None,
        };
        Some(AppUpdate { version: version.to_string(), url, page, size })
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    /// Serves "update-content", but hangs up after six bytes the first time.
    fn release_server(sum: String) -> (String, std::sync::Arc<Mutex<Vec<String>>>) {
        use std::io::Read;
        let server = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let address = format!("http://{}/app.apk", server.local_addr().unwrap());
        let asked = std::sync::Arc::new(Mutex::new(Vec::new()));
        let log = asked.clone();
        std::thread::spawn(move || {
            const BODY: &str = "update-content";
            for stream in server.incoming() {
                let mut stream = stream.unwrap();
                let mut request = [0u8; 4096];
                let size = stream.read(&mut request).unwrap_or(0);
                let request = String::from_utf8_lossy(&request[..size]).to_lowercase();
                let range = request.lines().find_map(|line| line.strip_prefix("range: bytes="));
                let from: Option<usize> = range.and_then(|range| range.trim_end_matches('-').parse().ok());
                let answer = if request.starts_with("get /app.apk.sha256") {
                    let text = format!("{sum}  app.apk\n");
                    format!("HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{text}", text.len())
                } else {
                    log.lock().unwrap().push(range.unwrap_or("all").to_string());
                    let rest = &BODY[from.unwrap_or(0)..];
                    let sent = if from.is_none() { &rest[..6] } else { rest };
                    let status = if from.is_none() { "200 OK" } else { "206 Partial Content" };
                    format!("HTTP/1.1 {status}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{sent}", rest.len())
                };
                let _ = stream.write_all(answer.as_bytes());
            }
        });
        (address, asked)
    }

    #[tokio::test]
    async fn an_update_goes_on_after_a_cut_and_is_checked() {
        let folder = std::env::temp_dir().join(format!("freeflix-update-{}", std::process::id()));
        fs::create_dir_all(&folder).unwrap();
        fs::write(folder.join("old.apk"), "old").unwrap();
        let sum = Sha256::digest(b"update-content").iter().map(|b| format!("{b:02x}")).collect();
        let (url, asked) = release_server(sum);
        let path = fetch_update(url.clone(), folder.clone()).await.unwrap();
        assert_eq!(fs::read_to_string(&path).unwrap(), "update-content");
        assert_eq!(*asked.lock().unwrap(), ["all", "6-"]);
        assert!(!folder.join("old.apk").exists());
        // Already there: nothing is asked again.
        fetch_update(url, folder.clone()).await.unwrap();
        assert_eq!(asked.lock().unwrap().len(), 2);

        // Not the file that was published: never kept.
        let (url, _) = release_server("0".repeat(64));
        let other = folder.join("other");
        assert!(fetch_update(url, other.clone()).await.is_err());
        assert_eq!(fs::read_dir(&other).unwrap().count(), 0);
        assert!(download_update("https://a.b/app.apk".into(), "x".into()).await.is_err());
        let _ = fs::remove_dir_all(folder);
    }

    /// GitHub as seen from here: what each address answers.
    fn github(pages: Vec<(&'static str, u16, String)>) -> String {
        use std::io::Read;
        let server = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let address = format!("http://{}/", server.local_addr().unwrap());
        std::thread::spawn(move || {
            for stream in server.incoming() {
                let mut stream = stream.unwrap();
                let mut request = [0u8; 4096];
                let size = stream.read(&mut request).unwrap_or(0);
                let request = String::from_utf8_lossy(&request[..size]).to_string();
                let asked = request.split(' ').nth(1).unwrap_or_default();
                let (status, body) = pages
                    .iter()
                    .find(|(page, ..)| asked == *page)
                    .map_or((404, String::new()), |(_, status, body)| (*status, body.clone()));
                let _ = write!(
                    stream,
                    "HTTP/1.1 {status} X\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                    body.len()
                );
            }
        });
        address
    }

    #[tokio::test]
    async fn a_github_that_refuses_does_not_hide_the_update() {
        let look = |site: String, system: &'static str, current: &'static str| async move {
            look_for(&format!("{site}api"), &format!("{site}feed"), &site, current, system, false).await
        };
        let feed = "/releases/tag/app-v3.6.0\" /releases/tag/app-v3.5.0\"".to_string();
        let sum = || "0".repeat(64);
        for (status, body) in [(403, "limit"), (200, "<html>"), (500, "")] {
            let site = github(vec![
                ("/api", status, body.to_string()),
                ("/feed", 200, feed.clone()),
                // The last version still waits for its file for Windows.
                ("/app-v3.5.0/freeflix-app-3.5.0-windows-x86_64-setup.exe.sha256", 200, sum()),
                ("/app-v3.6.0/app-release.apk.sha256", 200, sum()),
            ]);
            let found = look(site.clone(), "windows", "3.4.1").await.unwrap().unwrap();
            assert_eq!(found.version, "3.5.0");
            assert_eq!(look(site.clone(), "android", "3.4.1").await.unwrap().unwrap().version, "3.6.0");
            assert!(look(site.clone(), "windows", "3.5.0").await.unwrap().is_none());
            assert!(look(site.clone(), "ios", "3.4.1").await.unwrap().is_none());
            assert!(look(site, "android", "3.6.0").await.unwrap().is_none());
        }
        // No connection at all is not "up to date".
        assert!(look(github(vec![]), "android", "3.4.1").await.is_err());
        assert!(look("http://127.0.0.1:1/".to_string(), "android", "3.4.1").await.is_err());
    }

    #[test]
    fn only_plain_addresses_of_known_sources() {
        let found = parse_addresses(
            r#"{"Coflix": "https://coflix.new/", "HiAnime": "http://hianime.at",
                "French-Stream": "https://1.2.3.4", "Autre": "https://a.b",
                "Anime-Sama": "https://x@anime-sama.tv"}"#,
        );
        assert_eq!(found.len(), 1);
        assert_eq!(found["Coflix"], "https://coflix.new");
        assert!(parse_addresses("<html>").is_empty());
    }

    #[test]
    fn the_published_file_matches_the_application() {
        let all = parse_addresses(include_str!("../../../sources.json"));
        for (name, address) in KNOWN {
            assert_eq!(all[*name], *address);
        }
    }

    #[test]
    fn newer_versions_only() {
        let releases = json!([
            {"tag_name": "v3.2.0", "html_url": "cli", "assets": []},
            {"tag_name": "app-v0.9.0", "html_url": "p9", "assets": []},
            {"tag_name": "app-v0.10.0", "html_url": "p10", "assets": [
                {"browser_download_url": "https://x/app-arm64-v8a-release.apk"},
                {"browser_download_url": "https://x/app-release.apk"},
                {"browser_download_url": "https://x/app-release.apk.sha256"}]}
        ]);
        let found = newer(&releases, "0.9.0-preview", "android", false).unwrap();
        assert_eq!((found.version.as_str(), found.url.as_str()), ("0.10.0", "https://x/app-release.apk"));
        assert_eq!(newer(&releases, "0.9.0", "linux", false).unwrap().url, "p10");
        assert!(newer(&releases, "0.10.0", "linux", false).is_none());
        assert!(newer(&releases, "1.0.0", "linux", false).is_none());
    }

    #[test]
    fn each_processor_gets_its_own_file() {
        let asset = |name: &str| json!({"browser_download_url": name});
        let normal = json!({"tag_name": "app-v1.1.0", "html_url": "page", "assets": [
            asset("a.x86_64.rpm"), asset("a-x86_64-setup.exe"), asset("a_amd64.deb")]});
        let arm = json!({"tag_name": "arm-v1.1.0", "html_url": "arm page", "assets": [
            asset("a.aarch64.rpm"), asset("a-arm64-setup.exe"), asset("a_arm64.deb")]});
        let url = |releases: &Value, system: &str, arm: bool| {
            newer(releases, "1.0.0", system, arm).unwrap().url
        };
        for releases in [json!([normal, arm]), json!([arm, normal])] {
            assert_eq!(url(&releases, "rpm", false), "a.x86_64.rpm");
            assert_eq!(url(&releases, "windows", false), "a-x86_64-setup.exe");
            assert_eq!(url(&releases, "deb", false), "a_amd64.deb");
            assert_eq!(url(&releases, "local-deb", false), "a_amd64.deb");
            assert_eq!(url(&releases, "local-rpm", false), "a.x86_64.rpm");
            assert_eq!(url(&releases, "rpm", true), "a.aarch64.rpm");
            assert_eq!(url(&releases, "windows", true), "a-arm64-setup.exe");
            assert_eq!(url(&releases, "deb", true), "a_arm64.deb");
            assert_eq!(url(&releases, "local-deb", true), "a_arm64.deb");
        }
        // Nothing for this processor yet: not told, and never the wrong file.
        assert!(newer(&json!([normal]), "1.0.0", "windows", true).is_none());
        // The last one that has a file for this system.
        let next = json!({"tag_name": "app-v1.2.0", "html_url": "next", "assets": [
            asset("b.x86_64.rpm")]});
        assert_eq!(url(&json!([next, normal]), "rpm", false), "b.x86_64.rpm");
        let found = newer(&json!([next, normal]), "1.0.0", "windows", false).unwrap();
        assert_eq!((found.version.as_str(), found.url.as_str()), ("1.1.0", "a-x86_64-setup.exe"));
        assert!(newer(&json!([next, normal]), "1.1.0", "windows", false).is_none());
    }

    #[test]
    fn the_page_without_limit_tells_the_same() {
        let feed = r#"<link href="https://github.com/a/b/releases/tag/arm-v3.10.0"/>
            <link href="https://github.com/a/b/releases/tag/app-v3.9.0"/>
            <link href="https://github.com/a/b/releases/tag/app-v3.10.0"/>
            <link href="https://github.com/a/b/releases/tag/app-v3.4.1"/>
            <link href="https://github.com/a/b/releases/tag/v3.11.0"/>"#;
        assert_eq!(newer_in_feed(feed, "3.4.1"), ["3.10.0", "3.9.0"]);
        assert!(newer_in_feed("<html>", "3.4.1").is_empty());
        let file = usual_file(OUR_FILES, "3.10.0", "local-rpm", true).unwrap();
        assert!(file.url.starts_with(OUR_FILES));
        assert!(file.url.ends_with("/arm-v3.10.0/freeflix-app-3.10.0-1.aarch64.rpm"));
        assert!(usual_file(OUR_FILES, "3.10.0", "linux", false).is_none());
        assert_eq!(own_version().split('.').count(), 3);
    }
}
