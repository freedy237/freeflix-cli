//! The score of the matches on air.
//!
//! ESPN gives the scoreboard of the sports that the guide already knows; its
//! events carry the running score and tell that they are being played. The
//! leagues it does not cover (Botola, Egypt, Tunisia, some cups) are read on
//! YSScores, the score site of the catalogue, but only while a match is on.
//!
//! A score is only ever given to a match that is on air: an announced match
//! has none, and a finished one keeps its score off the cards. Nothing is
//! asked when no match is on, and the answer is kept for a few seconds so
//! that the page, which looks again every thirty seconds, never waits twice.

use std::collections::BTreeSet;
use std::fs;
use std::path::PathBuf;
use std::sync::OnceLock;
use std::time::Duration;

use anyhow::{bail, Context, Result};
use chrono::DateTime;
use freeflix_http::WreqHttpClient;
use regex::Regex;
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::api::language::plain_title;
use crate::api::schedule::SportMatch;

const ESPN: &str = "https://site.api.espn.com/apis/site/v2/sports";
const YSSCORES: &str = "https://www.ysscores.com/es/home";
/// The page asks again every thirty seconds: the answer is kept that long.
const LIFETIME: i64 = 25;
/// The page opens on what was last seen without waiting for the network.
const CACHED_LIFETIME: i64 = 2 * 60;
/// A scoreboard slows down the page of a live match, it never holds it.
const TIMEOUT: Duration = Duration::from_secs(6);
/// Two calendars cannot place the same match further apart.
const WINDOW: i64 = 2 * 60 * 60;
const FILE: &str = "schedule_live_scores.json";

const YSS_HOME_HEADERS: &[(&str, &str)] = &[
    (
        "User-Agent",
        "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/149.0.0.0 Safari/537.36",
    ),
    ("Accept", "text/html,application/xhtml+xml"),
    ("Accept-Language", "es,en;q=0.9"),
];

/// One score, as the source gives it.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
struct Score {
    home: String,
    away: String,
    home_score: i32,
    away_score: i32,
    /// "football", "basket", "nfl" or "hockey".
    sport: String,
    /// Kick-off, 0 when the source does not give it.
    start: i64,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
struct Snapshot {
    taken: i64,
    scores: Vec<Score>,
}

/// Give the live score to the matches on air; the others keep none.
pub(crate) async fn apply(matches: &mut [SportMatch], cached: bool) {
    let now = crate::live::unix_now() as i64;
    let live: Vec<usize> = matches
        .iter()
        .enumerate()
        .filter(|(_, one)| one.start <= now && now < one.end)
        .map(|(index, _)| index)
        .collect();
    if live.is_empty() {
        return;
    }
    let scores = match read_snapshot(now, cached) {
        Some(scores) => Some(scores),
        // Without the network, the cached page simply has no score yet.
        None if cached => None,
        None => fetch_and_keep(matches, &live, now).await,
    };
    if let Some(scores) = scores {
        offer(matches, &scores, now);
    }
}

/// Put the scores on the matches that are on air. Kept apart from the network
/// so that the rule is written once and tested.
fn offer(matches: &mut [SportMatch], scores: &[Score], now: i64) {
    for one in matches {
        if now < one.start || now >= one.end {
            continue;
        }
        if let Some((home_score, away_score)) = score_for(one, scores) {
            one.home_score = home_score;
            one.away_score = away_score;
        }
    }
}

/// A scoreboard for the sports and the days of the matches on air.
fn espn_pages(live: &[&SportMatch]) -> BTreeSet<(&'static str, String)> {
    let mut pages = BTreeSet::new();
    for one in live {
        let Some((sport, address)) = espn_path(one) else {
            continue;
        };
        let day = |seconds: i64| {
            DateTime::from_timestamp(seconds, 0)
                .unwrap_or_default()
                .format("%Y%m%d")
                .to_string()
        };
        pages.insert((sport, format!("{ESPN}/{address}/scoreboard?dates={}&limit=400", day(one.start))));
        if sport != "football" {
            // The days of the American calendars are those of America.
            pages.insert((
                sport,
                format!("{ESPN}/{address}/scoreboard?dates={}&limit=400", day(one.start - 12 * 3600)),
            ));
        }
    }
    pages
}

async fn fetch_and_keep(
    matches: &[SportMatch],
    live: &[usize],
    now: i64,
) -> Option<Vec<Score>> {
    let on_air: Vec<&SportMatch> = live.iter().map(|index| &matches[*index]).collect();
    let scores = fetch_scores(&on_air).await;
    let snapshot = Snapshot { taken: now, scores: scores.clone() };
    if let (Some(path), Ok(body)) = (path(), serde_json::to_vec(&snapshot)) {
        let partial = path.with_extension("part");
        if fs::write(&partial, body).is_ok() {
            let _ = fs::rename(partial, path);
        }
    }
    Some(scores).filter(|scores| !scores.is_empty())
}

/// The live scoreboards of ESPN, then YSScores for the football that ESPN
/// does not know.
async fn fetch_scores(live: &[&SportMatch]) -> Vec<Score> {
    let Ok(http) = WreqHttpClient::new() else {
        return Vec::new();
    };
    let mut scores = espn_scores(&http, espn_pages(live)).await;
    // The score site is only paid a visit for a live match still without a
    // score: nearly every European match is already known to ESPN.
    let missing = live.iter().copied().any(|one| {
        sport_of(one) == "football" && score_for(one, &scores).is_none()
    });
    if missing {
        if let Ok(body) = answer(&http, YSSCORES, YSS_HOME_HEADERS).await {
            scores.extend(parse_yscores(&body));
        }
    }
    scores
}

async fn espn_scores(
    http: &WreqHttpClient,
    pages: BTreeSet<(&'static str, String)>,
) -> Vec<Score> {
    let mut tasks = Vec::with_capacity(pages.len());
    for (sport, page) in pages {
        tasks.push(async move {
            match answer(http, &page, &[]).await {
                Ok(body) => serde_json::from_str::<Value>(&body)
                    .map(|root| parse_espn(&root, sport))
                    .unwrap_or_default(),
                Err(_) => Vec::new(),
            }
        });
    }
    futures::future::join_all(tasks)
        .await
        .into_iter()
        .flatten()
        .collect()
}

async fn answer(
    http: &WreqHttpClient,
    url: &str,
    headers: &[(&str, &str)],
) -> Result<String> {
    tokio::time::timeout(TIMEOUT, async {
        let response = http.open(url, headers).await?;
        if response.status != 200 {
            bail!("HTTP {}", response.status);
        }
        Ok(response.text().await?)
    })
    .await
    .context("le scoreboard ne répond pas")?
}

/// Only the events that are being played have a score to give.
fn parse_espn(root: &Value, sport: &str) -> Vec<Score> {
    let events = root["events"].as_array().map(Vec::as_slice).unwrap_or_default();
    events
        .iter()
        .filter_map(|event| {
            if event["status"]["type"]["state"].as_str() != Some("in") {
                return None;
            }
            let date = event["date"].as_str()?.trim_end_matches('Z');
            let start = DateTime::parse_from_rfc3339(&format!("{date}:00Z"))
                .or_else(|_| DateTime::parse_from_rfc3339(&format!("{date}Z")))
                .ok()?
                .timestamp();
            let sides = event["competitions"][0]["competitors"].as_array()?;
            let score = |value: &Value| -> Option<i32> {
                value.as_str().and_then(|text| text.parse().ok())
                    .or_else(|| value.as_i64().map(|number| number as i32))
            };
            let side = |place: &str| {
                let one = sides.iter().find(|one| one["homeAway"] == place)?;
                Some((
                    one["team"]["displayName"].as_str()?.to_string(),
                    score(&one["score"])?,
                ))
            };
            let ((home, home_score), (away, away_score)) = (side("home")?, side("away")?);
            Some(Score {
                home,
                away,
                home_score,
                away_score,
                sport: sport.to_string(),
                start,
            })
        })
        .collect()
}

/// Status of a match on YSScores: 0 is announced, 4 is over, and the periods
/// of the game (1, 2, 3, 7, 8, 9, 10) are being played.
fn playing(status: u32) -> bool {
    matches!(status, 1 | 2 | 3 | 7 | 8 | 9 | 10)
}

/// The matches on air of the home page of YSScores.
fn parse_yscores(html: &str) -> Vec<Score> {
    static ANCHOR: OnceLock<Regex> = OnceLock::new();
    static ATTRIBUTE: OnceLock<Regex> = OnceLock::new();
    static LABEL: OnceLock<Regex> = OnceLock::new();
    static FIRST: OnceLock<Regex> = OnceLock::new();
    static SECOND: OnceLock<Regex> = OnceLock::new();
    let anchor = ANCHOR.get_or_init(|| {
        Regex::new(r#"(?s)<a\b([^>]*\bmatch_id="\d+"[^>]*)>(.*?)</a>"#).expect("page")
    });
    let attribute = ATTRIBUTE
        .get_or_init(|| Regex::new(r#"([a-zA-Z0-9_-]+)="([^"]*)""#).expect("attributs"));
    let label =
        LABEL.get_or_init(|| Regex::new(r#"class="result-status-text">([^<]*)<"#).expect("statut"));
    let first = FIRST
        .get_or_init(|| Regex::new(r#"class="first-team-result[^"]*">\s*([^<]*)<"#).expect("score"));
    let second = SECOND
        .get_or_init(|| Regex::new(r#"class="second-team-result[^"]*">\s*([^<]*)<"#).expect("score"));
    anchor
        .captures_iter(html)
        .filter_map(|found| {
            let attrs = &found[1];
            let value = |name: &str| {
                attribute
                    .captures_iter(attrs)
                    .find(|one| &one[1] == name)
                    .map(|one| unescape_attr(&one[2]))
                    .unwrap_or_default()
            };
            let status = value("data-status").parse::<u32>().ok()?;
            if !playing(status) {
                return None;
            }
            // A source may mark a match as played while saying it is over:
            // a finished match gives no score.
            let content = &found[2];
            let label = label
                .captures(content)
                .map(|one| unescape_attr(&one[1]).to_lowercase())
                .unwrap_or_default();
            if ["final", "aplaz", "suspend", "cancel"].iter().any(|word| label.contains(word)) {
                return None;
            }
            let score = |pattern: &Regex| -> Option<i32> {
                pattern.captures(content)?.get(1)?.as_str().trim().parse().ok()
            };
            let home = value("home_name");
            let away = value("away_name");
            if home.is_empty() || away.is_empty() {
                return None;
            }
            Some(Score {
                home,
                away,
                home_score: score(first)?,
                away_score: score(second)?,
                sport: "football".to_string(),
                start: 0,
            })
        })
        .collect()
}

/// The few entities that team names carry on the score site.
fn unescape_attr(text: &str) -> String {
    text.replace("&#039;", "'")
        .replace("&#39;", "'")
        .replace("&apos;", "'")
        .replace("&quot;", "\"")
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&nbsp;", " ")
        .replace("&amp;", "&")
}

/// How well two names name the same team: exact, one inside the other, or a
/// word in common.
fn team_points(one: &str, other: &str) -> u8 {
    if plain_title(one) == plain_title(other) {
        4
    } else if crate::tv_guide::same_name(one, other) {
        3
    } else if crate::tv_guide::same_team(one, other) {
        1
    } else if acronym_matches(one, other) || acronym_matches(other, one) {
        1
    } else {
        0
    }
}

/// The initials of a name, as a scoreboard sometimes writes it: "Brigham
/// Young University" is BYU. The small words between are left out.
fn acronym_of(name: &str) -> String {
    const SMALL: &[&str] = &["of", "the", "de", "la", "le", "les", "des", "du", "and", "et"];
    plain_title(name)
        .split_whitespace()
        .filter(|word| !SMALL.contains(word))
        .filter_map(|word| word.chars().next())
        .collect()
}

/// "Brigham Young University" and "BYU Cougars", "Paris Saint-Germain" and
/// "PSG": the initials of one are a whole word of the other.
fn acronym_matches(one: &str, other: &str) -> bool {
    let initials = acronym_of(one);
    if !(2..=5).contains(&initials.len()) {
        return false;
    }
    plain_title(other)
        .split_whitespace()
        .any(|word| word == initials)
}

/// The score of [one], with home and away in its order. Both teams have to be
/// recognized: a name in common is not enough to lend a score to a match.
fn score_for(one: &SportMatch, scores: &[Score]) -> Option<(i32, i32)> {
    let sport = sport_of(one);
    let mut best: Option<((u8, u8, i64, usize), (i32, i32))> = None;
    for (index, score) in scores.iter().enumerate() {
        if score.sport != sport {
            continue;
        }
        let distance = if score.start == 0 {
            0
        } else {
            (score.start - one.start).abs()
        };
        if score.start != 0 && distance > WINDOW {
            continue;
        }
        for turned in [false, true] {
            let (home, away) = if turned {
                (&score.away, &score.home)
            } else {
                (&score.home, &score.away)
            };
            let (points_home, points_away) =
                (team_points(&one.home, home), team_points(&one.away, away));
            if points_home == 0 || points_away == 0 {
                continue;
            }
            let straight = u8::from(!turned);
            // Most points first, then the kick-off that is closest, then the
            // source that comes first.
            let key = (points_home + points_away, straight, i64::MAX - distance, usize::MAX - index);
            let pair = if turned {
                (score.away_score, score.home_score)
            } else {
                (score.home_score, score.away_score)
            };
            if best.as_ref().is_none_or(|(best_key, _)| key > *best_key) {
                best = Some((key, pair));
            }
        }
    }
    best.map(|(_, pair)| pair)
}

/// The sport of a match, read as the application reads it: the guide writes
/// it in its addresses, the other calendars name the championship.
fn sport_of(one: &SportMatch) -> &'static str {
    if let Some(rest) = one.url.strip_prefix("guide:") {
        let kind = rest.split(':').next().unwrap_or_default();
        return match kind {
            "football" => "football",
            "basket" => "basket",
            "nfl" => "nfl",
            "hockey" => "hockey",
            _ => "other",
        };
    }
    let name = one.championship.to_lowercase();
    let has = |words: &[&str]| words.iter().any(|word| name.contains(word));
    if has(&["nba", "basket", "euroleague", "euroligue"]) {
        "basket"
    } else if has(&["nfl", "américain", "american football"]) {
        "nfl"
    } else if has(&["nhl", "hockey"]) {
        "hockey"
    } else if has(&["handball", "volley", "rugby", "tennis", "baseball", "cricket", "futsal"]) {
        "other"
    } else {
        "football"
    }
}

fn espn_path(one: &SportMatch) -> Option<(&'static str, &'static str)> {
    let name = one.championship.to_lowercase();
    let college = ["ncaa", "college", "universit", "university"]
        .iter()
        .any(|word| name.contains(word));
    match sport_of(one) {
        "football" => Some(("football", "soccer/all")),
        "basket" if name.contains("nba") => Some(("basket", "basketball/nba")),
        "basket" if college => Some(("basket", "basketball/mens-college-basketball")),
        "nfl" if college => Some(("nfl", "football/college-football")),
        "nfl" => Some(("nfl", "football/nfl")),
        "hockey" if college => Some(("hockey", "hockey/mens-college-hockey")),
        "hockey" => Some(("hockey", "hockey/nhl")),
        _ => None,
    }
}

fn path() -> Option<PathBuf> {
    Some(crate::api::state::state_dir().ok()?.join(FILE))
}

fn read_snapshot(now: i64, cached: bool) -> Option<Vec<Score>> {
    let body = fs::read(path()?).ok()?;
    let snapshot: Snapshot = serde_json::from_slice(&body).ok()?;
    let age = now - snapshot.taken;
    let lifetime = if cached { CACHED_LIFETIME } else { LIFETIME };
    (age >= 0 && age <= lifetime).then_some(snapshot.scores)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn match_of(home: &str, away: &str, start: i64, end: i64, sport: &str) -> SportMatch {
        SportMatch {
            home: home.into(),
            away: away.into(),
            home_logo: String::new(),
            away_logo: String::new(),
            championship: String::new(),
            channels: Vec::new(),
            start,
            end,
            source: "FreeFlix Sports".into(),
            url: format!("guide:{sport}:20270101:{home}"),
            home_score: -1,
            away_score: -1,
        }
    }

    fn score(home: &str, away: &str, home_score: i32, away_score: i32, start: i64) -> Score {
        Score {
            home: home.into(),
            away: away.into(),
            home_score,
            away_score,
            sport: "football".into(),
            start,
        }
    }

    #[test]
    fn only_the_events_being_played_give_a_score() {
        let root = json!({
            "events": [
                {
                    "date": "2027-01-01T15:00Z",
                    "status": {"type": {"state": "in"}},
                    "competitions": [{"competitors": [
                        {"homeAway": "home", "score": "2", "team": {"displayName": "Chelsea"}},
                        {"homeAway": "away", "score": "1", "team": {"displayName": "Arsenal"}}
                    ]}]
                },
                {
                    "date": "2027-01-01T13:00Z",
                    "status": {"type": {"state": "post"}},
                    "competitions": [{"competitors": [
                        {"homeAway": "home", "score": "3", "team": {"displayName": "Leeds United"}},
                        {"homeAway": "away", "score": "0", "team": {"displayName": "Everton"}}
                    ]}]
                }
            ]
        });
        let found = parse_espn(&root, "football");
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].home, "Chelsea");
        assert_eq!(found[0].home_score, 2);
        assert_eq!(found[0].away_score, 1);
        assert_eq!(found[0].start, 1_798_815_600);
    }

    #[test]
    fn a_score_is_lent_only_to_a_match_that_is_on_air() {
        let now = 1_000_000;
        let mut matches = vec![
            match_of("Chelsea", "Arsenal", now - 600, now + 5_400, "football"),
            match_of("Leeds United", "Everton", now - 9_000, now - 100, "football"),
            match_of("Raja", "Wydad", now + 600, now + 7_200, "football"),
            match_of("Lakers", "Celtics", now - 600, now + 5_400, "basket"),
        ];
        let mut basketball = score("Lakers", "Celtics", 88, 90, now - 600);
        basketball.sport = "basket".into();
        let scores = vec![
            score("Arsenal", "Chelsea", 1, 2, now - 600),
            score("Leeds United", "Everton", 3, 0, now - 9_000),
            score("Raja", "Wydad", 1, 0, now + 600),
            basketball,
        ];
        offer(&mut matches, &scores, now);
        assert_eq!((matches[0].home_score, matches[0].away_score), (2, 1));
        assert_eq!((matches[1].home_score, matches[1].away_score), (-1, -1));
        assert_eq!((matches[2].home_score, matches[2].away_score), (-1, -1));
        assert_eq!((matches[3].home_score, matches[3].away_score), (88, 90));
    }

    #[test]
    fn one_word_in_common_does_not_lend_the_score_of_another_match() {
        let now = 1_000_000;
        let mut matches =
            vec![match_of("Manchester United", "Leeds United", now - 600, now + 5_400, "football")];
        // Another team of the same town, and another opponent: no score.
        let scores = vec![score("Manchester City", "Everton", 2, 2, now - 600)];
        offer(&mut matches, &scores, now);
        assert_eq!((matches[0].home_score, matches[0].away_score), (-1, -1));
    }

    #[test]
    fn two_clubs_of_the_same_name_do_not_exchange_their_score() {
        let now = 1_000_000;
        // "Bank El Ahly" and "Al Ahly" share "Ahly", but the opponents differ.
        let mut matches =
            vec![match_of("Bank El Ahly", "Smouha", now - 600, now + 5_400, "football")];
        let scores = vec![score("Al Ahly", "Petrojet", 2, 0, now - 600)];
        offer(&mut matches, &scores, now);
        assert_eq!((matches[0].home_score, matches[0].away_score), (-1, -1));
    }

    #[test]
    fn the_closest_kick_off_and_the_right_order_win() {
        let now = 1_000_000;
        let mut matches =
            vec![match_of("Chelsea", "Arsenal", now - 600, now + 5_400, "football")];
        let scores = vec![
            // Far away in the day, then the same teams in the other order,
            // then the kick-off that is ours.
            score("Chelsea", "Arsenal", 9, 9, now + 7_000),
            score("Arsenal", "Chelsea", 1, 1, now - 600),
            score("Chelsea", "Arsenal", 2, 1, now - 600),
        ];
        offer(&mut matches, &scores, now);
        assert_eq!((matches[0].home_score, matches[0].away_score), (2, 1));
    }

    #[test]
    fn a_team_name_with_an_entity_is_read() {
        let html = r#"
        <a href="https://www.ysscores.com/es/match/4/G-vs-H" home_name="Al-Ta&#039;awon" away_name="Al-Ittihad" match_id="4" data-status="3">
          <div class="result-wrap"><span class="result-status-text">72'</span>
          <span class="first-team-result">0</span><i>-</i><span class="second-team-result">1</span></div>
        </a>"#;
        let found = parse_yscores(html);
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].home, "Al-Ta'awon");
    }

    #[tokio::test]
    #[ignore = "live network: the live scoreboards of ESPN and YSScores"]
    async fn the_live_scoreboards_answer_and_lend_only_a_live_score() {
        let Ok(http) = WreqHttpClient::new() else {
            return;
        };
        let now = crate::live::unix_now() as i64;
        for (sport, address, championship) in [
            ("football", "soccer/all", "Premier League"),
            ("basket", "basketball/nba", "NBA"),
            ("nfl", "football/nfl", "NFL"),
            ("hockey", "hockey/nhl", "NHL"),
        ] {
            for delta in [0, -24 * 3600] {
                let day = DateTime::from_timestamp(now + delta, 0)
                    .unwrap_or_default()
                    .format("%Y%m%d")
                    .to_string();
                let page = format!("{ESPN}/{address}/scoreboard?dates={day}&limit=400");
                let Ok(body) = answer(&http, &page, &[]).await else {
                    continue;
                };
                let Ok(root) = serde_json::from_str::<Value>(&body) else {
                    continue;
                };
                for found in parse_espn(&root, sport) {
                    let one = SportMatch {
                        home: found.home.clone(),
                        away: found.away.clone(),
                        home_logo: String::new(),
                        away_logo: String::new(),
                        championship: championship.to_string(),
                        channels: Vec::new(),
                        start: found.start,
                        end: found.start + 3 * 3600,
                        source: "test".into(),
                        url: format!("test:{sport}:x"),
                        home_score: -1,
                        away_score: -1,
                    };
                    assert_eq!(
                        score_for(&one, std::slice::from_ref(&found)),
                        Some((found.home_score, found.away_score)),
                        "the live match must keep its own score"
                    );
                    let mut offered = vec![one];
                    offer(&mut offered, std::slice::from_ref(&found), now);
                    let expected = if found.start <= now && now < found.start + 3 * 3600 {
                        (found.home_score, found.away_score)
                    } else {
                        (-1, -1)
                    };
                    assert_eq!(
                        (offered[0].home_score, offered[0].away_score),
                        expected,
                        "a match that is not on air must keep no score"
                    );
                }
            }
        }
        let html = answer(&http, YSSCORES, YSS_HOME_HEADERS)
            .await
            .expect("YSScores answers");
        assert!(html.contains("match_id=\""));
        let found = parse_yscores(&html);
        assert!(found.iter().all(|one| one.home_score >= 0 && one.away_score >= 0));
        assert!(found.iter().all(|one| one.start == 0));
    }

    #[tokio::test]
    #[ignore = "live network: the schedule and its live scores"]
    async fn the_schedule_carries_scores_only_for_matches_on_air() {
        let Ok(found) = crate::api::schedule::sport_matches(false).await else {
            return;
        };
        let now = crate::live::unix_now() as i64;
        for one in &found {
            let live = one.start <= now && now < one.end;
            if !live {
                assert_eq!(
                    (one.home_score, one.away_score),
                    (-1, -1),
                    "{} - {}",
                    one.home,
                    one.away
                );
            }
            if one.home_score >= 0 || one.away_score >= 0 {
                assert!(live, "{} - {}", one.home, one.away);
                assert!(one.home_score >= 0 && one.away_score >= 0);
            }
        }
        let live = found
            .iter()
            .filter(|one| one.start <= now && now < one.end)
            .count();
        let scored = found.iter().filter(|one| one.home_score >= 0).count();
        for one in found.iter().filter(|one| one.start <= now && now < one.end) {
            println!(
                "en direct: {} | {} - {} | {} | {} | {} - {}",
                one.source,
                one.home,
                one.away,
                one.championship,
                sport_of(one),
                one.home_score,
                one.away_score
            );
        }
        println!("{live} matchs en direct, {scored} avec un score");
    }

    #[test]
    fn the_score_site_gives_only_the_matches_on_air() {
        let html = r#"
        <a href="https://www.ysscores.com/es/match/1/A-vs-B" home_name="Bank El Ahly" away_name="Zamalek" match_id="1" data-status="1">
          <div class="result-wrap"><span class="result-status-text">67'</span>
          <span class="first-team-result winner">2</span><i>-</i><span class="second-team-result loser">1</span></div>
        </a>
        <a href="https://www.ysscores.com/es/match/2/C-vs-D" home_name="Leeds United" away_name="Everton" match_id="2" data-status="4">
          <div class="result-wrap"><span class="result-status-text">Finalizado</span>
          <span class="first-team-result">3</span><i>-</i><span class="second-team-result">1</span></div>
        </a>
        <a href="https://www.ysscores.com/es/match/3/E-vs-F" home_name="Raja" away_name="Wydad" match_id="3" data-status="0">
          <div class="result-wrap"><b class="match-date">08:00<i>pm</i></b></div>
        </a>"#;
        let found = parse_yscores(html);
        assert_eq!(found.len(), 1);
        assert_eq!(
            (found[0].home.as_str(), found[0].home_score, found[0].away_score),
            ("Bank El Ahly", 2, 1)
        );
    }

    #[test]
    fn the_sport_of_a_match_follows_its_address_or_its_championship() {
        let mut one = match_of("A", "B", 0, 1, "basket");
        assert_eq!(sport_of(&one), "basket");
        assert_eq!(espn_path(&one).map(|(sport, _)| sport), None);
        one.url = "42".into();
        one.championship = "NBA Season".into();
        assert_eq!(espn_path(&one), Some(("basket", "basketball/nba")));
        one.championship = "The Botola Pro".into();
        assert_eq!(espn_path(&one), Some(("football", "soccer/all")));
        one.championship = "Handball - StarLigue".into();
        assert_eq!(espn_path(&one), None);
    }

    #[test]
    fn a_college_match_asks_its_own_calendar() {
        let mut one = match_of("Georgia", "Brigham Young University", 0, 1, "nfl");
        one.championship = "NCAA".into();
        assert_eq!(espn_path(&one), Some(("nfl", "football/college-football")));
        one.championship = "NFL".into();
        assert_eq!(espn_path(&one), Some(("nfl", "football/nfl")));
        // A championship without its sport written in the address.
        one.url = "42".into();
        one.championship = "NCAA Basketball".into();
        assert_eq!(
            espn_path(&one),
            Some(("basket", "basketball/mens-college-basketball"))
        );
        one.championship = "NCAA Hockey".into();
        assert_eq!(espn_path(&one), Some(("hockey", "hockey/mens-college-hockey")));
    }

    #[test]
    fn a_college_short_name_finds_its_team() {
        let now = 1_000_000;
        let mut matches =
            vec![match_of("Georgia", "Brigham Young University", now - 600, now + 5_400, "nfl")];
        let mut basketball = score("Georgia Bulldogs", "BYU Cougars", 17, 10, now - 600);
        basketball.sport = "nfl".into();
        offer(&mut matches, &[basketball], now);
        assert_eq!((matches[0].home_score, matches[0].away_score), (17, 10));
        assert_eq!(acronym_of("Brigham Young University"), "byu");
        assert_eq!(acronym_of("University of Georgia"), "ug");
        assert!(acronym_matches("Paris Saint-Germain", "PSG"));
        // A word in common does not become an acronym.
        assert!(!acronym_matches("Manchester United", "Manchester City"));
    }

    #[test]
    fn the_snapshot_is_only_used_while_it_is_fresh() {
        let now = 1_000;
        let snapshot = Snapshot { taken: now - 10, scores: vec![score("A", "B", 1, 0, now)] };
        // The rule, without touching the disk of the machine running tests.
        let fresh = |age: i64, cached: bool| {
            let lifetime = if cached { CACHED_LIFETIME } else { LIFETIME };
            age >= 0 && age <= lifetime
        };
        assert!(fresh(now - snapshot.taken, false));
        assert!(fresh(now - snapshot.taken, true));
        assert!(!fresh(60, false));
        assert!(fresh(60, true));
        assert!(!fresh(CACHED_LIFETIME + 1, true));
    }
}
