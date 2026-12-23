//! The match catalogue is written in Arabic: names of teams and competitions
//! in the language of the app.
//!
//! First the names checked by hand, then what was already looked up, then
//! Wikidata, which has the real name of nearly every club, and only at last a
//! translator, which takes names for ordinary words.

use std::collections::{BTreeSet, HashMap};
use std::fs;
use std::path::PathBuf;
use std::sync::{Arc, OnceLock};
use std::time::Duration;

use freeflix_http::HttpClient;
use futures::StreamExt;
use serde_json::Value;

use crate::api::language::plain_title;
use crate::live::LiveEvent;

const CHECKED: &str = include_str!("team_names.txt");
const CLUBS: &str = include_str!("../../../../src/freeflix_cli/data/clubs.json");

fn is_arabic(text: &str) -> bool {
    text.chars().any(|c| ('\u{600}'..='\u{6ff}').contains(&c))
}

/// One spelling for the letters that are written in several ways.
fn arabic_key(text: &str) -> String {
    let letters: String = text
        .chars()
        .filter(|c| !('\u{64b}'..='\u{652}').contains(c) && *c != '\u{640}')
        .map(|c| match c {
            'أ' | 'إ' | 'آ' => 'ا',
            'ة' => 'ه',
            'ى' => 'ي',
            other => other,
        })
        .collect();
    letters.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn checked(name: &str, french: bool) -> Option<&'static str> {
    static NAMES: OnceLock<HashMap<String, (&'static str, &'static str)>> = OnceLock::new();
    let names = NAMES.get_or_init(|| {
        CHECKED
            .lines()
            .filter(|line| !line.starts_with('#'))
            .filter_map(|line| {
                let mut parts = line.split('|');
                Some((arabic_key(parts.next()?), (parts.next()?, parts.next()?)))
            })
            .collect()
    });
    names.get(&arabic_key(name)).map(|(en, fr)| if french { *fr } else { *en })
}

/// Usual name of a club written in Latin letters.
fn club(name: &str) -> Option<&'static str> {
    static CLUB_NAMES: OnceLock<HashMap<String, HashMap<String, String>>> = OnceLock::new();
    let clubs = CLUB_NAMES.get_or_init(|| serde_json::from_str(CLUBS).unwrap_or_default());
    clubs.get(&plain_title(name))?.get("en").map(String::as_str)
}

/// Name of the first answer that is about sport.
fn pick_wikidata(body: &Value) -> Option<String> {
    const SPORT: &[&str] = &[
        "foot", "soccer", "club", "sport", "league", "championship", "championnat", "coupe",
        "cup", "basket", "handball", "tennis", "rugby", "team", "équipe",
    ];
    body["search"].as_array()?.iter().find_map(|entry| {
        let description = entry["description"].as_str()?.to_lowercase();
        let label = entry["label"].as_str()?.trim();
        // A player or a stadium may carry the name of the club.
        let person = ["footballer", "player", "footballeur", "joueur", "stadium", "stade"]
            .iter()
            .any(|word| description.contains(word));
        let fits = SPORT.iter().any(|word| description.contains(word));
        (fits && !person && !label.is_empty() && !is_arabic(label)).then(|| label.to_string())
    })
}

async fn wikidata(http: &Arc<dyn HttpClient>, name: &str, french: bool) -> Option<String> {
    let query = url::form_urlencoded::byte_serialize(name.as_bytes()).collect::<String>();
    let language = if french { "fr" } else { "en" };
    let url = format!(
        "https://www.wikidata.org/w/api.php?action=wbsearchentities&format=json\
         &language=ar&uselang={language}&type=item&limit=7&search={query}"
    );
    let answer = tokio::time::timeout(Duration::from_secs(6), http.get(&url)).await.ok()?.ok()?;
    pick_wikidata(&serde_json::from_str(&answer.body).ok()?)
}

fn known(name: &str, french: bool, cache: &HashMap<String, String>) -> Option<String> {
    if !is_arabic(name) {
        return Some(club(name).unwrap_or(name).to_string());
    }
    checked(name, french)
        .map(str::to_string)
        .or_else(|| cache.get(name).cloned())
}

async fn translate(http: &Arc<dyn HttpClient>, name: &str, french: bool) -> Option<String> {
    let query = url::form_urlencoded::byte_serialize(name.as_bytes()).collect::<String>();
    let language = if french { "fr" } else { "en" };
    let url = format!(
        "https://translate.googleapis.com/translate_a/single?client=gtx&sl=ar&tl={language}&dt=t&q={query}"
    );
    let answer = tokio::time::timeout(Duration::from_secs(5), http.get(&url)).await.ok()?.ok()?;
    let body: Value = serde_json::from_str(&answer.body).ok()?;
    let text = body[0][0][0].as_str()?.trim();
    if text.is_empty() || is_arabic(text) {
        return None;
    }
    Some(club(text).unwrap_or(text).to_string())
}

fn cache_path(french: bool) -> Option<PathBuf> {
    let name = if french { "team_names_fr.json" } else { "team_names_en.json" };
    Some(crate::api::state::state_dir().ok()?.join(name))
}

/// Without `http`, only what is known already is replaced.
pub(crate) async fn localize(
    events: &mut [LiveEvent],
    french: bool,
    http: Option<&Arc<dyn HttpClient>>,
) {
    let path = cache_path(french);
    let mut cache: HashMap<String, String> = path
        .as_ref()
        .and_then(|path| fs::read(path).ok())
        .and_then(|body| serde_json::from_slice(&body).ok())
        .unwrap_or_default();
    if let Some(http) = http {
        let missing: BTreeSet<String> = events
            .iter()
            .flat_map(|event| [&event.home, &event.away, &event.championship])
            .filter(|name| known(name, french, &cache).is_none())
            .cloned()
            .collect();
        let found: Vec<(String, String)> = futures::stream::iter(missing)
            .map(|name| async move {
                let translated = match wikidata(http, &name, french).await {
                    Some(found) => found,
                    None => translate(http, &name, french).await?,
                };
                Some((name, translated))
            })
            .buffer_unordered(6)
            .filter_map(futures::future::ready)
            .collect()
            .await;
        if !found.is_empty() {
            cache.extend(found);
            if let (Some(path), Ok(body)) = (path, serde_json::to_vec(&cache)) {
                let _ = fs::write(path, body);
            }
        }
    }
    for event in events {
        for name in [&mut event.home, &mut event.away, &mut event.championship] {
            if let Some(translated) = known(name, french, &cache) {
                *name = translated;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_are_translated_without_a_connection() {
        let cache = HashMap::from([("فريق".to_string(), "Équipe".to_string())]);
        let french = |name: &str| known(name, true, &cache);
        assert_eq!(french("بنين").as_deref(), Some("Bénin"));
        assert_eq!(french("ألمانيا").as_deref(), Some("Allemagne"));
        assert_eq!(french("الدوري الإنجليزي الممتاز").as_deref(), Some("Premier League"));
        assert_eq!(known("ليل", false, &cache).as_deref(), Some("LOSC Lille"));
        assert_eq!(french("فريق").as_deref(), Some("Équipe"));
        assert_eq!(french("Inconnu FC").as_deref(), Some("Inconnu FC"));
        assert_eq!(french("غير معروف"), None);
        assert_eq!(french("نابولي"), known("نابولي", false, &cache));
        let answer = serde_json::json!({"search": [
            {"label": "Nice", "description": "commune française"},
            {"label": "Real Oviedo Player", "description": "footballeur espagnol"},
            {"label": "Real Oviedo", "description": "club de football espagnol"}
        ]});
        assert_eq!(pick_wikidata(&answer).as_deref(), Some("Real Oviedo"));
        assert_eq!(club("AJ Auxerre"), Some("Auxerre"));
        for line in CHECKED.lines().filter(|line| !line.starts_with('#')) {
            assert_eq!(line.split('|').count(), 3, "{line}");
        }
    }

    #[tokio::test]
    #[ignore = "live"]
    async fn live_real_names() {
        let http: Arc<dyn HttpClient> =
            Arc::new(freeflix_http::WreqHttpClient::new().expect("http"));
        for name in ["ريال اوفييدو", "كومو", "الدوري البلجيكي", "كلوب بروج", "ساسولو"] {
            println!("NAME {:?}", wikidata(&http, name, true).await);
        }
    }
}
