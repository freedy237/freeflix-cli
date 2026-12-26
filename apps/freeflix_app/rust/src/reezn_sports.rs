//! Reezn Sports: the matches of the day and the Reezn Live channels that
//! broadcast them.
//!
//! The service signs its requests like Reezn Live. Match titles and leagues
//! arrive in several languages; channels are encoded `cardinal@r...` and
//! decode to channel ids of the Live TV catalogue.

use std::collections::{BTreeMap, HashSet};
use std::sync::Arc;

use anyhow::{bail, Context, Result};
use chrono::DateTime;
use freeflix_http::HttpClient;
use serde::{Deserialize, Serialize};
use serde_json::Value;

const SPORTS_PATH: &str = "/api/v3/app/sports/get_sports_db.php";
/// The sports service gives no end time: the same two hours as the other
/// match catalogue keep the live/finished status sensible.
pub(crate) const MATCH_DURATION: i64 = 2 * 3600;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub(crate) struct ReeznMatch {
    pub id: String,
    /// Localized text keyed by language (`fr`, `en`, …); a plain string is
    /// stored under the empty key.
    pub title: BTreeMap<String, String>,
    pub league: BTreeMap<String, String>,
    pub home_logo: String,
    pub away_logo: String,
    /// Unix time of kick-off.
    pub start: i64,
    /// Decoded Reezn Live channel ids, in the order given by the service.
    pub channels: Vec<String>,
}

fn text_value(value: Option<&Value>) -> String {
    value
        .and_then(Value::as_str)
        .map(str::trim)
        .unwrap_or_default()
        .to_string()
}

fn id_value(value: Option<&Value>) -> String {
    match value {
        Some(Value::String(text)) => text.trim().to_string(),
        Some(Value::Number(number)) => number.to_string(),
        _ => String::new(),
    }
}

fn localized(value: Option<&Value>) -> BTreeMap<String, String> {
    let mut fields = BTreeMap::new();
    match value {
        Some(Value::Object(map)) => {
            for (language, text) in map {
                let Some(text) = text.as_str() else {
                    continue;
                };
                let text = text.trim();
                if !text.is_empty() {
                    fields.insert(language.to_ascii_lowercase(), text.to_string());
                }
            }
        }
        Some(Value::String(text)) => {
            let text = text.trim();
            if !text.is_empty() {
                fields.insert(String::new(), text.to_string());
            }
        }
        _ => {}
    }
    fields
}

/// French first when the app speaks French, English otherwise, then whatever
/// the service sent; a title is never replaced by an empty label.
pub(crate) fn localized_text(fields: &BTreeMap<String, String>, french: bool) -> String {
    let order: [&str; 3] = if french {
        ["fr", "en", ""]
    } else {
        ["en", "fr", ""]
    };
    for language in order {
        if let Some(text) = fields.get(language) {
            if !text.is_empty() {
                return crate::reezn_live::visible_brand(text);
            }
        }
    }
    fields
        .values()
        .next()
        .map(|text| crate::reezn_live::visible_brand(text))
        .unwrap_or_default()
}

fn split_teams(title: &str) -> (String, String) {
    let title = title.trim();
    let bytes = title.as_bytes();
    for (index, window) in bytes.windows(4).enumerate() {
        if window.eq_ignore_ascii_case(b" vs ") {
            let home = title[..index].trim();
            let away = title[index + 4..].trim();
            if !home.is_empty() && !away.is_empty() {
                return (home.to_string(), away.to_string());
            }
        }
    }
    (title.to_string(), String::new())
}

impl ReeznMatch {
    pub(crate) fn title_for(&self, french: bool) -> String {
        localized_text(&self.title, french)
    }

    pub(crate) fn league_for(&self, french: bool) -> String {
        localized_text(&self.league, french)
    }

    pub(crate) fn teams(&self, french: bool) -> (String, String) {
        split_teams(&self.title_for(french))
    }
}

fn parse_start(value: Option<&Value>) -> Option<i64> {
    let value = value?;
    if let Some(text) = value.as_str() {
        let text = text.trim();
        if text.is_empty() {
            return None;
        }
        if let Ok(date) = DateTime::parse_from_rfc3339(text) {
            return Some(date.timestamp());
        }
        return text.parse::<i64>().ok().map(|number| {
            if number > 10_000_000_000 {
                number / 1000
            } else {
                number
            }
        });
    }
    value.as_i64().map(|number| {
        if number > 10_000_000_000 {
            number / 1000
        } else {
            number
        }
    })
}

fn channels_value(value: Option<&Value>) -> Vec<String> {
    let mut seen = HashSet::new();
    let mut channels = Vec::new();
    let Some(items) = value.and_then(Value::as_array) else {
        return channels;
    };
    for item in items {
        let Some(raw) = item.as_str() else {
            continue;
        };
        let id = crate::reezn_live::decode_field(raw).trim().to_string();
        if !id.is_empty() && seen.insert(id.clone()) {
            channels.push(id);
        }
    }
    channels
}

/// Read `data.matches`, ignoring malformed entries while keeping every valid
/// match sorted by kick-off. An empty array is a valid quiet day.
pub(crate) fn parse_matches(root: &Value) -> Result<Vec<ReeznMatch>> {
    if root.get("success").and_then(Value::as_bool) == Some(false) {
        bail!("programme FreeFlix Sports refusé");
    }
    let entries = root
        .pointer("/data/matches")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    let mut seen = HashSet::new();
    let mut matches = Vec::new();
    for entry in &entries {
        let id = id_value(entry.get("id"));
        if id.is_empty() || !seen.insert(id.clone()) {
            continue;
        }
        let title = localized(entry.get("title"));
        if title.is_empty() {
            continue;
        }
        let Some(start) = parse_start(entry.get("start_time")) else {
            continue;
        };
        matches.push(ReeznMatch {
            id,
            title,
            league: localized(entry.get("league")),
            home_logo: text_value(entry.get("team1_logo")),
            away_logo: text_value(entry.get("team2_logo")),
            start,
            channels: channels_value(entry.get("channels")),
        });
    }
    matches.sort_by_key(|entry| entry.start);
    Ok(matches)
}

/// Ask today's matches; the signed POST retries the mirror host on failure.
pub(crate) async fn fetch(http: &Arc<dyn HttpClient>) -> Result<Vec<ReeznMatch>> {
    let root = crate::reezn_live::post_signed_json(http, SPORTS_PATH, "{}")
        .await
        .context("programme FreeFlix Sports indisponible")?;
    parse_matches(&root)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn sample() -> Value {
        json!({
            "success": true,
            "message": "Sports database loaded",
            "date": "24_12_2026",
            "data": {
                "matches": [
                    {
                        "id": "17777869",
                        "title": {
                            "en": "Raja Club Athletic vs Wydad Casablanca",
                            "ar": "الرجاء الرياضي vs الوداد الرياضي",
                            "fr": "Raja Club Athletic vs Wydad Casablanca"
                        },
                        "league": {
                            "en": "The Botola Pro",
                            "fr": "The Botola Pro"
                        },
                        "team1_logo": "https://images.elbotola.com/stats/logos/home.png",
                        "team2_logo": "https://images.elbotola.com/stats/logos/away.png",
                        "start_time": "2026-12-24T18:00:00.000Z",
                        "event_type": "match",
                        "channels": [
                            "cardinal@rYXJyeWFkaWE=",
                            "arryadia",
                            "bein.sports.1",
                            "cardinal@"
                        ]
                    },
                    {
                        "id": "17777870",
                        "title": { "fr": "Sans heure" },
                        "start_time": ""
                    }
                ]
            },
            "count": 1
        })
    }

    #[test]
    fn parses_matches_and_decoded_channels() {
        let matches = parse_matches(&sample()).unwrap();
        assert_eq!(matches.len(), 1);
        let first = &matches[0];
        assert_eq!(first.id, "17777869");
        assert_eq!(first.start, 1_798_135_200);
        assert_eq!(
            first.home_logo,
            "https://images.elbotola.com/stats/logos/home.png"
        );
        assert_eq!(
            first.away_logo,
            "https://images.elbotola.com/stats/logos/away.png"
        );
        assert_eq!(first.channels, ["arryadia", "bein.sports.1"]);
        assert_eq!(
            first.teams(true),
            (
                "Raja Club Athletic".to_string(),
                "Wydad Casablanca".to_string()
            )
        );
        assert_eq!(first.league_for(true), "The Botola Pro");
    }

    #[test]
    fn language_falls_back_without_emptying_the_label() {
        let mut fields = BTreeMap::new();
        fields.insert("fr".to_string(), "Ligue 1".to_string());
        fields.insert("en".to_string(), "Ligue 1".to_string());
        assert_eq!(localized_text(&fields, true), "Ligue 1");
        assert_eq!(localized_text(&fields, false), "Ligue 1");

        let mut only_fr = BTreeMap::new();
        only_fr.insert("fr".to_string(), "Ligue 1".to_string());
        assert_eq!(localized_text(&only_fr, false), "Ligue 1");

        let mut plain = BTreeMap::new();
        plain.insert(String::new(), "Amical".to_string());
        assert_eq!(localized_text(&plain, true), "Amical");
    }

    #[test]
    fn team_split_is_case_insensitive_and_tolerates_a_single_name() {
        assert_eq!(
            split_teams("Paris VS Lens"),
            ("Paris".to_string(), "Lens".to_string())
        );
        assert_eq!(
            split_teams("Match reporté"),
            ("Match reporté".to_string(), String::new())
        );
    }

    #[test]
    fn refused_answer_is_an_error() {
        let root = json!({ "success": false, "message": "bad signature", "data": {} });
        assert!(parse_matches(&root).is_err());
    }

    #[test]
    fn displayed_match_text_carries_the_freeflix_brand() {
        let mut fields = BTreeMap::new();
        fields.insert("fr".to_string(), "Reezn Sports · PSG vs OM".to_string());
        assert_eq!(
            localized_text(&fields, true),
            "FreeFlix Sports · PSG vs OM"
        );
    }

    #[tokio::test]
    #[ignore = "live network: FreeFlix Sports API and stream options"]
    async fn live_freeflix_sports_smoke() {
        let matches = crate::api::schedule::sport_matches(false)
            .await
            .expect("FreeFlix Sports matches");
        assert!(!matches.is_empty());
        let sources: HashSet<String> =
            matches.iter().map(|entry| entry.source.clone()).collect();
        println!(
            "sport matches={} sources={sources:?}",
            matches.len()
        );
        let http: Arc<dyn HttpClient> =
            Arc::new(freeflix_http::WreqHttpClient::new().unwrap());
        let raw = crate::reezn_sports::fetch(&http)
            .await
            .expect("FreeFlix Sports catalogue");
        let first = raw
            .iter()
            .find(|entry| !entry.channels.is_empty())
            .expect("at least one match with a channel");
        let (home, away) = first.teams(true);
        println!(
            "raw matches={} first={} vs {} channels={:?}",
            raw.len(),
            home,
            away,
            first.channels
        );
        let detail = crate::api::media::open_media("FreeFlix Sports".into(), first.id.clone())
            .await
            .expect("FreeFlix Sports detail");
        assert!(!detail.players.is_empty());
        assert!(detail.players.iter().all(|player| !player.url.is_empty()));
        assert!(detail.players.iter().all(|player| player.name.contains(" · ")));
        println!(
            "detail players={} first={}",
            detail.players.len(),
            detail.players[0].name
        );
        let mut resolved = false;
        for player in detail.players.iter().take(5) {
            if let Ok(stream) =
                crate::api::media::resolve_play("FreeFlix Sports".into(), player.clone()).await
            {
                assert!(!stream.url.is_empty());
                resolved = true;
                println!(
                    "stream resolved encrypted={}",
                    !stream.decryption_key.is_empty()
                );
                break;
            }
        }
        assert!(resolved, "at least one stream of the match must resolve");
        let feed = crate::api::media::home_part("live".into(), "fr".into()).await;
        let rail = feed
            .sections
            .iter()
            .find(|section| section.title == "Live TV")
            .expect("Live TV home rail");
        assert!(!rail.items.is_empty());
        assert!(rail.items.iter().all(|card| {
            matches!(
                card.source.as_str(),
                "FreeFlix Sports" | "Live TV" | crate::api::schedule::GUIDE_SOURCE
            )
        }));
        println!(
            "home live rail items={} first={}",
            rail.items.len(),
            rail.items[0].title
        );
    }
}
