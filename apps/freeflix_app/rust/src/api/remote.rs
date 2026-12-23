//! What the project publishes on GitHub: the present address of each source,
//! so that a move does not need a new version, and the new versions.

use std::collections::HashMap;
use std::fs;
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, SystemTime};

use freeflix_http::{HttpClient, WreqHttpClient};
use serde_json::Value;

const ADDRESSES: &str =
    "https://raw.githubusercontent.com/freedy237/freeflix-cli/main/apps/freeflix_app/sources.json";
const RELEASES: &str = "https://api.github.com/repos/freedy237/freeflix-cli/releases?per_page=12";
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
}

/// A version newer than `current`, with the file for `system` ("linux",
/// "windows", "macos" or "android").
pub async fn app_update(current: String, system: String) -> Option<AppUpdate> {
    newer(&serde_json::from_str(&get(RELEASES).await?).ok()?, &current, &system)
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

fn newer(releases: &Value, current: &str, system: &str) -> Option<AppUpdate> {
    let ending = match system {
        "android" => ".apk",
        "windows" => ".exe",
        "macos" => ".dmg",
        // Deb or rpm: the page explains which one.
        _ => "",
    };
    let (version, release) = releases
        .as_array()?
        .iter()
        .filter(|release| !release["draft"].as_bool().unwrap_or(false))
        .filter_map(|release| Some((release["tag_name"].as_str()?.strip_prefix("app-v")?, release)))
        .max_by_key(|(version, _)| numbers(version))?;
    if numbers(version) <= numbers(current) {
        return None;
    }
    let page = release["html_url"].as_str()?.to_string();
    let files: Vec<&str> = release["assets"]
        .as_array()?
        .iter()
        .filter_map(|asset| asset["browser_download_url"].as_str())
        .filter(|url| !ending.is_empty() && url.ends_with(ending))
        .collect();
    // The APK for every phone, when there are several.
    let file = files.iter().find(|url| url.contains("app-release")).or(files.first());
    Some(AppUpdate {
        version: version.to_string(),
        url: file.map_or_else(|| page.clone(), |file| file.to_string()),
        page,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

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
        let found = newer(&releases, "0.9.0-preview", "android").unwrap();
        assert_eq!((found.version.as_str(), found.url.as_str()), ("0.10.0", "https://x/app-release.apk"));
        assert_eq!(newer(&releases, "0.9.0", "linux").unwrap().url, "p10");
        assert!(newer(&releases, "0.10.0", "linux").is_none());
        assert!(newer(&releases, "1.0.0", "linux").is_none());
    }
}
