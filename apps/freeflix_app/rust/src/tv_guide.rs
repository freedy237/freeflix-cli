//! The live matches of beIN Sports, from the TV guide of its own site: the
//! channels of France and those of the Middle East.
//!
//! beIN marks each broadcast as live or not: reruns are never asked for. The
//! magazines and the news, live too, are left out: only what opposes two teams
//! is a match. "beIN 1" of France and "beIN 1" of the Middle East show
//! different matches, so each channel is given with its country.
//!
//! beIN gives neither the crests nor the kick-off, only when the programme
//! starts: both come from the public calendar of ESPN when it knows the match.

use std::collections::HashSet;
use std::sync::OnceLock;
use std::time::Duration;

use anyhow::{bail, Context, Result};
use chrono::DateTime;
use futures::StreamExt;
use freeflix_http::WreqHttpClient;
use regex::Regex;
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::api::language::plain_title;

const SITE: &str = "https://www.beinsports.com/api/opta";
const CALENDAR: &str = "https://site.api.espn.com/apis/site/v2/sports";
const TIMEOUT: Duration = Duration::from_secs(25);
/// beIN announces about a week.
const AHEAD: i64 = 8 * 24 * 3600;

/// A finished match leaves the page after a day.
pub(crate) const ENDED_SHOWN: i64 = 24 * 3600;
/// Shorter, it is a presentation.
const SHORTEST: i64 = 60 * 60;
/// Some channels keep the same title for the whole evening.
const LONGEST: i64 = 4 * 3600;
/// A channel that stops sooner does not show the whole match.
const WHOLE: i64 = 90 * 60;
const USUAL: i64 = 2 * 3600;
/// In seconds of the UTC day.
const QATAR_MIDNIGHT: i64 = 21 * 3600;
/// Before this, a channel is still in its studio.
const STUDIO: i64 = 60 * 60;
/// The same teams this close: the same match on another channel.
const SAME_MATCH: i64 = 2 * 3600;

/// (region of the site, file where it is kept, name shown), France first: its
/// names are in French.
pub(crate) const REGIONS: [(&str, &str, &str); 2] = [
    ("fr-fr", "schedule_bein_fr.json", "France"),
    ("en-mena", "schedule_bein_mena.json", "Moyen-Orient"),
];

/// A match on one channel.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub(crate) struct Broadcast {
    channel: String,
    home: String,
    away: String,
    championship: String,
    sport: String,
    start: i64,
    end: i64,
}

/// A match of the calendar.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub(crate) struct Fixture {
    home: String,
    away: String,
    home_logo: String,
    away_logo: String,
    sport: String,
    start: i64,
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct GuideMatch {
    pub home: String,
    pub away: String,
    pub home_logo: String,
    pub away_logo: String,
    pub sport: String,
    pub championship: String,
    pub channels: Vec<String>,
    pub start: i64,
    pub end: i64,
}

fn time(value: &Value) -> Option<i64> {
    Some(DateTime::parse_from_rfc3339(value.as_str()?).ok()?.timestamp())
}

fn channel_name(name: &str, country: &str) -> String {
    format!("{} ({country})", name.trim().replacen("SPORTS", "Sports", 1))
}

/// Read in the words, since beIN also calls "Football" the American one, and
/// "Other" some matches of the Champions League of Asia.
fn sport(title: &str, kind: &str, kind_of_bein: &str) -> &'static str {
    let text = format!("{title} {kind}").to_lowercase();
    for (word, sport) in [
        ("nba", "basket"), ("basket", "basket"), ("euroleague", "basket"),
        ("nfl", "nfl"), ("américain", "nfl"), ("american football", "nfl"),
        ("nhl", "hockey"), ("hockey", "hockey"), ("handball", "handball"),
        ("volley", "volley"), ("rugby", "rugby"), ("tennis", "tennis"),
        ("baseball", "baseball"),
        ("futsal", "other"), ("water-polo", "other"), ("cricket", "other"), ("esport", "other"),
    ] {
        if text.contains(word) {
            return sport;
        }
    }
    let football = kind_of_bein == "Football"
        || ["football", "league", "ligue", "liga", "cup", "coupe", "serie a"]
            .iter()
            .any(|word| text.contains(word));
    if football { "football" } else { "other" }
}

/// The teams and the championship of a title:
/// - "Football : EFL Championship - Blackburn Rovers / Birmingham City";
/// - "Hull City vs Liverpool - English Premier League 2026/2027 - Week 17";
/// - "Houston Texans @ Philadelphia Eagles - NFL -National Football League".
fn teams(title: &str, sport: &str) -> Option<(String, String, String)> {
    static NOTE: OnceLock<Regex> = OnceLock::new();
    static SEASON: OnceLock<Regex> = OnceLock::new();
    let note = NOTE.get_or_init(|| Regex::new(r"\s*\([^)]*\)").expect("note"));
    let season =
        SEASON.get_or_init(|| Regex::new(r"(?i)\s+(season\b.*|20\d\d.*)$").expect("season"));

    let (home, away, championship) = if let Some((before, away)) = title.split_once(" / ") {
        let (event, home) = before.rsplit_once(" - ")?;
        let name = event.split_once(" : ").map_or(event, |(_, name)| name);
        (home, away, name.to_string())
    } else {
        let mut parts = title.split(" - ");
        let teams = parts.next()?;
        let name = parts.next().unwrap_or_default();
        // "NFL -National Football League", written so.
        let name = name.split(" -").next().unwrap_or_default();
        // America names the visitors first.
        let visitors = matches!(sport, "basket" | "nfl" | "hockey" | "baseball");
        let (one, other) = [" vs ", " @ ", " at "]
            .iter()
            .find_map(|between| teams.split_once(between))?;
        let (home, away) = if visitors { (other, one) } else { (one, other) };
        (home, away, season.replace(name.trim(), "").to_string())
    };
    let clean = |name: &str| note.replace_all(name.trim(), "").trim().to_string();
    let (home, away) = (clean(home), clean(away));
    let fits = |name: &String| (2..=45).contains(&name.chars().count());
    if !fits(&home) || !fits(&away) {
        return None;
    }
    let championship = match championship.trim() {
        "English Premier League" => "Premier League",
        "Spanish LaLiga" => "LaLiga",
        "EFL" | "EFL Championship" if title.contains("League One") => "League One",
        "EFL" | "EFL Championship" if title.contains("League Two") => "League Two",
        "EFL" | "EFL Championship" => "Championship",
        "Alterna VOLSTAR" | "Alterna Volstar Volleyball French league" => "Alterna Volstar",
        other => other,
    };
    Some((home, away, championship.to_string()))
}

/// The matches among the live broadcasts of a region.
fn parse(root: &Value, country: &str) -> Result<Vec<Broadcast>> {
    let rows = root["rows"].as_array().context("programme beIN illisible")?;
    Ok(rows
        .iter()
        .filter_map(|row| {
            // Asked so, and checked again: never a rerun.
            if row["live"] != true || row["replay"] == true {
                return None;
            }
            let text = |value: &Value| value.as_str().unwrap_or_default().to_string();
            let channel = text(&row["channel"]["name"]);
            let kind = text(&row["category"]);
            if channel.to_uppercase().contains("NEWS")
                || kind.contains("News")
                || kind.contains("Magazine")
                || kind.contains("Documentaire")
            {
                return None;
            }
            let title = text(&row["title"]);
            let sport = sport(&title, &kind, row["sportType"]["name"].as_str().unwrap_or_default());
            let (home, away, championship) = teams(&title, sport)?;
            let (start, end) = (time(&row["startDate"])?, time(&row["endDate"])?);
            // The last night announced stops at midnight in Qatar, in the middle
            // of the matches.
            let cut = country == "Moyen-Orient"
                && (QATAR_MIDNIGHT - 120..=QATAR_MIDNIGHT).contains(&end.rem_euclid(24 * 3600));
            let end = if cut { end.max(start + USUAL) } else { end };
            (end - start >= SHORTEST).then(|| Broadcast {
                channel: channel_name(&channel, country),
                home,
                away,
                championship,
                sport: sport.to_string(),
                start,
                end,
            })
        })
        .collect())
}

/// Words that name a team by themselves.
fn words(name: &str) -> HashSet<String> {
    const COMMON: &[&str] = &[
        "fc", "cf", "afc", "as", "sc", "ac", "rc", "us", "ca", "cd", "ud", "united", "city",
        "town", "de", "the", "club", "and", "real", "olympique", "stade", "sporting", "athletic",
        "racing", "la", "le", "saint", "st", "san", "los", "new",
    ];
    let all: HashSet<String> =
        plain_title(name).split_whitespace().map(str::to_string).collect();
    let own: HashSet<String> =
        all.iter().filter(|word| !COMMON.contains(&word.as_str())).cloned().collect();
    if own.is_empty() { all } else { own }
}

pub(crate) fn same_team(one: &str, other: &str) -> bool {
    !words(one).is_disjoint(&words(other))
}

/// One name is inside the other: "Minnesota" and "Minnesota Timberwolves".
pub(crate) fn same_name(one: &str, other: &str) -> bool {
    let set = |name: &str| -> HashSet<String> {
        plain_title(name).split_whitespace().map(str::to_string).collect()
    };
    let (one, other) = (set(one), set(other));
    one.is_subset(&other) || other.is_subset(&one)
}

fn same_match(one: &GuideMatch, other: &Broadcast) -> bool {
    let apart = (one.start - other.start).abs();
    if one.sport != other.sport || apart > SAME_MATCH {
        return false;
    }
    let (a, b, c, d) = (&one.home, &one.away, &other.home, &other.away);
    (same_team(a, c) && same_team(b, d))
        || (same_team(a, d) && same_team(b, c))
        // A team plays one match at a time: enough when a channel misspells
        // the other one.
        || (apart <= STUDIO
            && (same_name(a, c) || same_name(b, d) || same_name(a, d) || same_name(b, c)))
}

/// The English channels and the 4K one: most often they repeat the match of a
/// main channel, sometimes joining it late.
fn is_double(channel: &str) -> bool {
    channel.split_whitespace().any(|word| word == "EN" || word.starts_with("4K"))
}

fn is_french(channel: &str) -> bool {
    channel.ends_with("(France)") || channel.split_whitespace().any(|word| word == "FR")
}

/// The main channel, then the French ones. An English channel is only given when
/// it is the main one: no other shows the match.
fn main_channels(all: &mut Vec<Broadcast>) {
    if all.iter().any(|one| !is_double(&one.channel) && !is_french(&one.channel)) {
        all.retain(|one| !is_double(&one.channel));
    } else if all.iter().any(|one| !one.channel.contains("4K")) {
        all.retain(|one| !one.channel.contains("4K"));
    }
    all.sort_by_key(|one| is_french(&one.channel));
}

/// Each match once, with the channels to watch it.
pub(crate) fn matches(broadcasts: Vec<Broadcast>) -> Vec<GuideMatch> {
    let mut found: Vec<(GuideMatch, Vec<Broadcast>)> = Vec::new();
    for one in broadcasts {
        let known = found
            .iter_mut()
            .find(|(known, _)| same_match(known, &one));
        if let Some((known, all)) = known {
            if known.championship.is_empty() {
                known.championship = one.championship.clone();
            }
            all.push(one);
            continue;
        }
        found.push((
            GuideMatch {
                home: one.home.clone(),
                away: one.away.clone(),
                home_logo: String::new(),
                away_logo: String::new(),
                sport: one.sport.clone(),
                championship: one.championship.clone(),
                channels: Vec::new(),
                start: one.start,
                end: one.end,
            },
            vec![one],
        ));
    }
    let found: Vec<GuideMatch> = found
        .into_iter()
        .map(|(mut one, mut all)| {
            main_channels(&mut all);
            for name in all.iter().map(|one| &one.channel) {
                if !one.channels.contains(name) {
                    one.channels.push(name.clone());
                }
            }
            // Some open their studio early, others join the match late.
            let first = all.iter().map(|one| one.start).min().unwrap_or(one.start);
            one.start = all
                .iter()
                .map(|one| one.start)
                .filter(|start| start - first <= STUDIO)
                .max()
                .unwrap_or(first);
            one.end = all
                .iter()
                .map(|one| one.end)
                .filter(|end| end - one.start >= WHOLE)
                .min()
                .or_else(|| all.iter().map(|one| one.end).max())
                .unwrap_or(one.end)
                .min(one.start + LONGEST);
            one
        })
        .collect();
    // Two teams do not meet twice in a day: one of the hours is a mistake of
    // the guide. The first region is right, the match is played there.
    let mut kept: Vec<GuideMatch> = Vec::new();
    for one in found {
        if !kept.iter().any(|known| {
            (known.start - one.start).abs() < 24 * 3600
                && same_name(&known.home, &one.home)
                && same_name(&known.away, &one.away)
        }) {
            kept.push(one);
        }
    }
    kept.sort_by_key(|one| one.start);
    kept
}

/// Crests and kick-offs of the matches that the calendar knows.
pub(crate) fn complete(matches: &mut [GuideMatch], calendar: &[Fixture]) {
    for one in matches {
        let near = calendar.iter().filter(|other| {
            other.sport == one.sport && (-20 * 60..=80 * 60).contains(&(other.start - one.start))
        });
        // Both teams first; one is enough when the other has several names.
        let mut best: Option<(u8, bool, &Fixture)> = None;
        for other in near {
            let straight =
                (same_team(&one.home, &other.home), same_team(&one.away, &other.away));
            let crossed =
                (same_team(&one.home, &other.away), same_team(&one.away, &other.home));
            let score = |both: (bool, bool), home: &str, away: &str| match both {
                (true, true) => 2,
                (false, false) => 0,
                _ => u8::from(same_name(&one.home, home) || same_name(&one.away, away)),
            };
            for (points, turned) in [
                (score(straight, &other.home, &other.away), false),
                (score(crossed, &other.away, &other.home), true),
            ] {
                if points > best.map_or(0, |(points, ..)| points) {
                    best = Some((points, turned, other));
                }
            }
        }
        let Some((_, turned, found)) = best else {
            continue;
        };
        let (home, away) = if turned {
            (&found.away_logo, &found.home_logo)
        } else {
            (&found.home_logo, &found.away_logo)
        };
        one.home_logo = home.clone();
        one.away_logo = away.clone();
        one.start = found.start;
        one.end = one.end.max(one.start + WHOLE);
    }
}

fn parse_calendar(root: &Value, sport: &str) -> Vec<Fixture> {
    let events = root["events"].as_array().map(Vec::as_slice).unwrap_or_default();
    events
        .iter()
        .filter_map(|event| {
            // Given without the seconds.
            let date = event["date"].as_str()?.trim_end_matches('Z');
            let start = DateTime::parse_from_rfc3339(&format!("{date}:00Z"))
                .or_else(|_| DateTime::parse_from_rfc3339(&format!("{date}Z")))
                .ok()?
                .timestamp();
            let state = event["status"]["type"]["name"].as_str().unwrap_or_default();
            if matches!(state, "STATUS_POSTPONED" | "STATUS_CANCELED")
                || event["competitions"][0]["timeValid"] == false
            {
                return None;
            }
            let sides = event["competitions"][0]["competitors"].as_array()?;
            let side = |place: &str| {
                let team = &sides.iter().find(|one| one["homeAway"] == place)?["team"];
                Some((
                    team["displayName"].as_str()?.to_string(),
                    team["logo"].as_str().unwrap_or_default().to_string(),
                ))
            };
            let ((home, home_logo), (away, away_logo)) = (side("home")?, side("away")?);
            Some(Fixture { home, away, home_logo, away_logo, sport: sport.to_string(), start })
        })
        .collect()
}

/// Crest of a team that the calendar does not have. Kept for good: it is asked
/// once.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub(crate) struct Crest {
    sport: String,
    team: String,
    logo: String,
}

pub(crate) fn add_crests(matches: &mut [GuideMatch], crests: &[Crest]) {
    let find = |sport: &str, team: &str| {
        crests
            .iter()
            .find(|one| one.sport == sport && one.team == team)
            .map(|one| one.logo.clone())
            .or_else(|| crate::flags::flag(team))
    };
    for one in matches {
        if one.home_logo.is_empty() {
            one.home_logo = find(&one.sport, &one.home).unwrap_or_default();
        }
        if one.away_logo.is_empty() {
            one.away_logo = find(&one.sport, &one.away).unwrap_or_default();
        }
    }
}

/// The club of the Euroleague that a name of beIN means.
fn euroleague_club<'a>(team: &str, clubs: &'a [(String, String)]) -> Option<&'a str> {
    // Towns with several clubs, and words that name none.
    const TOWNS: &[&str] = &["istanbul", "belgrade", "tel", "aviv", "basketball", "basket", "bc"];
    let own = |name: &str| -> HashSet<String> {
        let name = plain_title(name)
            .replace("etoile rouge", "crvena zvezda")
            .replace("barcelone", "barcelona")
            .replace("panathinaikos", "panathinaikos athens")
            .replace("olympiakos", "olympiacos");
        words(&name).into_iter().filter(|word| !TOWNS.contains(&word.as_str())).collect()
    };
    let wanted = own(team);
    clubs
        .iter()
        .map(|(name, logo)| (own(name).intersection(&wanted).count(), logo))
        .filter(|(shared, _)| *shared > 0)
        .max_by_key(|(shared, _)| *shared)
        .map(|(_, logo)| logo.as_str())
}

/// Logo of the first club of [answer] that has the name and the sport of the
/// team in its title.
fn wikipedia_club(answer: &Value, team: &str, sport: &str) -> Option<String> {
    let mut pages: Vec<&Value> = answer["query"]["pages"].as_object()?.values().collect();
    pages.sort_by_key(|page| page["index"].as_i64());
    let page = pages.into_iter().find(|page| {
        let title = page["title"].as_str().unwrap_or_default();
        let plain = plain_title(title);
        let words = page["description"].as_str().unwrap_or_default();
        let about = format!("{plain} {}", plain_title(words));
        (sport == "tennis" || !title.contains('('))
            && !["championnat", "coupe", "federation", "ligue", "feminin"]
                .iter()
                .any(|word| plain.contains(word))
            && about.contains(match sport {
                "volley" => "volley",
                "handball" => "hand",
                other => other,
            })
            && if sport == "tennis" {
                // "C. Alcaraz" as well as "Carlos Alcaraz".
                let title: Vec<&str> = plain.split(' ').collect();
                plain_title(team)
                    .split(' ')
                    .filter(|word| word.len() > 1)
                    .all(|word| title.contains(&word))
            } else {
                // "Stade poitevin" is the club of Poitiers.
                same_team(&plain.replace("poitevin", "poitiers"), team)
            }
    })?;
    // Without its logo, no other club takes its place.
    page["thumbnail"]["source"].as_str().map(str::to_string)
}

/// Looks for the crests that are still missing, a few at a time.
pub(crate) async fn find_crests(matches: &[GuideMatch], now: i64) -> Vec<Crest> {
    let mut missing = std::collections::BTreeSet::new();
    for one in matches {
        let known = match one.sport.as_str() {
            // The calendars of the others have their own crests.
            "volley" | "handball" | "tennis" | "rugby" | "football" | "baseball" => true,
            "basket" => plain_title(&one.championship).starts_with("euroli"),
            _ => false,
        };
        for (team, logo) in [(&one.home, &one.home_logo), (&one.away, &one.away_logo)] {
            // Two players in a double have no picture together.
            if known
                && logo.is_empty()
                && !team.contains(['/', '&'])
                && crate::flags::flag(team).is_none()
            {
                missing.insert((one.sport.clone(), team.clone()));
            }
        }
    }
    let Ok(http) = WreqHttpClient::new() else {
        return Vec::new();
    };
    let mut found = Vec::new();
    if missing.iter().any(|(sport, _)| sport == "basket") {
        // A season starts in September.
        let date = DateTime::from_timestamp(now, 0).unwrap_or_default();
        let year: i32 = date.format("%Y").to_string().parse().unwrap_or(2026);
        let month: u32 = date.format("%m").to_string().parse().unwrap_or(1);
        let season = if month >= 8 { year } else { year - 1 };
        let page = format!(
            "https://api-live.euroleague.net/v2/competitions/E/seasons/E{season}/clubs"
        );
        if let Ok(root) = answer(&http, &page).await {
            let clubs: Vec<(String, String)> = root["data"]
                .as_array()
                .map(Vec::as_slice)
                .unwrap_or_default()
                .iter()
                .filter_map(|club| {
                    Some((
                        club["name"].as_str()?.to_string(),
                        club["images"]["crest"].as_str()?.to_string(),
                    ))
                })
                .collect();
            for (sport, team) in missing.iter().filter(|(sport, _)| sport == "basket") {
                if let Some(logo) = euroleague_club(team, &clubs) {
                    found.push(Crest {
                        sport: sport.clone(),
                        team: team.clone(),
                        logo: logo.to_string(),
                    });
                }
            }
        }
    }
    // Its rule: an application says that it is one.
    let Ok(wikipedia) = WreqHttpClient::application("sport-guide-app/1.0") else {
        return found;
    };
    let mut others: Vec<_> = missing.iter().filter(|(sport, _)| sport != "basket").collect();
    // Names it does not know must not take the place of the others for ever.
    if !others.is_empty() {
        let turn = (now / (3 * 3600)).unsigned_abs() as usize * 10 % others.len();
        others.rotate_left(turn);
    }
    for (sport, team) in others.into_iter().take(10) {
        let words = plain_title(&format!(
            "{team} {}",
            match sport.as_str() {
                "volley" => "volley-ball club",
                "handball" => "handball club",
                "football" => "football club",
                "rugby" => "rugby club",
                other => other,
            }
        ))
        .replace(' ', "+");
        let page = format!(
            "https://fr.wikipedia.org/w/api.php?action=query&format=json&generator=search\
             &gsrsearch={words}&gsrlimit=5&prop=pageimages|description&piprop=thumbnail&pithumbsize=250\
             &pilicense=any"
        );
        // Wikipedia refuses those who hurry: the others come next time.
        let root = match answer(&wikipedia, &page).await {
            Ok(root) => root,
            Err(error) => {
                #[cfg(test)]
                println!("REGION wikipedia {page} {error:#}");
                log::warn!("logos des clubs: {error:#}");
                break;
            }
        };
        if let Some(logo) = wikipedia_club(&root, team, sport) {
            found.push(Crest { sport: sport.clone(), team: team.clone(), logo });
        }
        tokio::time::sleep(Duration::from_millis(1200)).await;
    }
    found
}

/// The matches of the calendar on the days of those of beIN, and whether every page
/// answered.
pub(crate) async fn calendar(matches: &[GuideMatch]) -> Result<(Vec<Fixture>, bool)> {
    let http = WreqHttpClient::new()?;
    let mut pages = std::collections::BTreeSet::new();
    let page = |address: &str, time: i64| {
        let day = DateTime::from_timestamp(time, 0).unwrap_or_default().format("%Y%m%d");
        format!("{CALENDAR}/{address}/scoreboard?dates={day}&limit=400")
    };
    for one in matches {
        let (sport, address) = match one.sport.as_str() {
            "football" => ("football", "soccer/all"),
            "basket" if one.championship == "NBA" => ("basket", "basketball/nba"),
            "nfl" => ("nfl", "football/nfl"),
            "hockey" => ("hockey", "hockey/nhl"),
            _ => continue,
        };
        pages.insert((sport, page(address, one.start)));
        if sport != "football" {
            // The days of this calendar are those of America.
            pages.insert((sport, page(address, one.start - 12 * 3600)));
        }
    }
    let asked = pages.len();
    let answers: Vec<Vec<Fixture>> = futures::stream::iter(pages)
        .map(|(sport, page)| {
            let http = &http;
            async move { calendar_page(http, sport, &page).await }
        })
        .buffer_unordered(8)
        .filter_map(|page| async move { page })
        .collect()
        .await;
    if answers.is_empty() {
        bail!("le calendrier ne répond pas");
    }
    let whole = answers.len() == asked;
    Ok((answers.into_iter().flatten().collect(), whole))
}

async fn calendar_page(http: &WreqHttpClient, sport: &str, page: &str) -> Option<Vec<Fixture>> {
    Some(parse_calendar(&answer(http, page).await.ok()?, sport))
}

/// Names of beIN in the language of the application: those of France are given
/// in French, those of the Middle East in English.
pub(crate) fn translated(name: &str, french: bool) -> String {
    const NAMES: &[(&str, &str)] = &[
        ("Euroligue masculine", "EuroLeague"),
        ("Euroligue féminine", "EuroLeague Women"),
        ("Championnat du Portugal", "Portuguese League"),
        ("Championnat de Turquie", "Turkish League"),
        ("Championnat d'Espagne", "Spanish League"),
        ("Ligue des champions", "UEFA Champions League"),
        ("Ligue Europa", "UEFA Europa League"),
        ("Ligue des champions d’Asie", "AFC Champions League Elite"),
        ("Ligue des champions d’Asie 2", "AFC Champions League Two"),
        ("Ligue des champions d’Afrique", "CAF Champions League"),
        ("Coupe de la confédération", "CAF Confederation Cup"),
        ("Coupe d’Afrique des nations", "Africa Cup of Nations"),
        ("Coupe d’Asie", "AFC Asian Cup"),
        ("Coupe du monde", "FIFA World Cup"),
        ("Coupe d’Angleterre", "FA Cup"),
        ("Coupe de la Ligue anglaise", "EFL Cup"),
        ("Coupe d’Allemagne", "DFB Pokal"),
        ("Coupe du Roi", "Copa del Rey"),
    ];
    let name = name.replace(
        if french { "(Middle East)" } else { "(Moyen-Orient)" },
        if french { "(Moyen-Orient)" } else { "(Middle East)" },
    );
    let same = |one: &str| plain_title(one) == plain_title(&name);
    match NAMES.iter().find(|(fr, en)| same(fr) || same(en)) {
        Some((fr, en)) => if french { fr } else { en }.to_string(),
        None => name,
    }
}

async fn answer(http: &WreqHttpClient, page: &str) -> Result<Value> {
    let body = tokio::time::timeout(TIMEOUT, async {
        let answer = http.open(page, &[]).await?;
        if answer.status != 200 {
            bail!("HTTP {}", answer.status);
        }
        Ok(answer.text().await?)
    })
    .await
    .context("le site ne répond pas")??;
    Ok(serde_json::from_str(&body)?)
}

/// The live matches of a region: those of yesterday, of today and to come.
pub(crate) async fn fetch(region: &str, country: &str, now: i64) -> Result<Vec<Broadcast>> {
    let http = WreqHttpClient::new()?;
    let channels = answer(&http, &format!("{SITE}/tv-channel?region={region}")).await?;
    let channels: String = channels["rows"]
        .as_array()
        .context("chaînes beIN illisibles")?
        .iter()
        .filter_map(|one| Some(format!("&channelIds={}", one["id"].as_str()?)))
        .collect();
    if channels.is_empty() {
        bail!("aucune chaîne beIN");
    }
    let day = |time: i64| {
        DateTime::from_timestamp(time, 0).unwrap_or_default().format("%Y-%m-%dT%H:%M:%S.000Z")
    };
    let page = format!(
        "{SITE}/tv-event?isLive=true&limit=3000&startBefore={}&endAfter={}{channels}",
        day(now + AHEAD),
        day(now - ENDED_SHOWN),
    );
    parse(&answer(&http, &page).await?, country)
}

/// An address for the page of a match; it carries neither comma nor space, and
/// stays the same when the hour changes. The application reads the sport in it.
pub(crate) fn address(one: &GuideMatch) -> String {
    static OTHER: OnceLock<Regex> = OnceLock::new();
    let other = OTHER.get_or_init(|| Regex::new("[^a-z0-9]+").expect("address"));
    let teams = plain_title(&format!("{} {}", one.home, one.away));
    let day = DateTime::from_timestamp(one.start, 0).unwrap_or_default().format("%Y%m%d");
    format!("guide:{}:{day}:{}", one.sport, other.replace_all(&teams, "-"))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn row(channel: &str, start: &str, end: &str, title: &str, kind: &str, live: bool) -> Value {
        serde_json::json!({
            "title": title, "category": kind, "live": live, "replay": false,
            "startDate": format!("2026-12-{start}:00.000Z"),
            "endDate": format!("2026-12-{end}:00.000Z"),
            "channel": {"name": channel},
        })
    }

    fn read(rows: Vec<Value>, country: &str) -> Vec<Broadcast> {
        parse(&serde_json::json!({"rows": rows}), country).unwrap()
    }

    fn hour(time: i64) -> String {
        DateTime::from_timestamp(time, 0).unwrap().format("%H:%M").to_string()
    }

    #[test]
    fn only_live_matches_are_kept() {
        let league = "English Premier League";
        let hull = "Hull City vs Liverpool - English Premier League 2026/2027 - Week 17";
        let found = read(
            vec![
                row("beIN SPORTS 1", "26T17:15", "26T19:45", hull, league, true),
                row("beIN SPORTS 2", "27T09:00", "27T11:00", hull, league, false),
                row("beIN SPORTS NEWS", "26T18:00", "26T19:00", "Nine O'Clock bulletin", "Sports News", true),
                row("beIN SPORTS FR 1", "25T16:45", "25T17:00", "Christmas Day P01 - NBA - Basketball 2026-2027", "Sports General", true),
                row("beIN SPORTS 1", "27T11:45", "27T12:45", "NBA Extra", "Magazine sportif", true),
                row("beIN SPORTS 3", "22T18:45", "22T19:00", "Volley-ball : Avant-match", "Magazine sportif", true),
                row("beIN SPORTS MAX 4", "27T18:00", "28T01:00", "Football américain : NFL - RedZone", "Emission sportive", true),
            ],
            "Moyen-Orient",
        );
        assert_eq!(found.len(), 1, "{found:?}");
        assert_eq!(found[0].home, "Hull City");
        assert_eq!(found[0].championship, "Premier League");
        assert_eq!(found[0].channel, "beIN Sports 1 (Moyen-Orient)");
        assert!(parse(&serde_json::json!({"message": "no"}), "France").is_err());
    }

    #[test]
    fn a_match_is_shown_once_with_the_channels_of_both_countries() {
        let mut all = read(
            vec![
                row("beIN SPORTS 1", "26T01:10", "26T03:40", "Basket-ball : NBA - Minnesota Timberwolves / Oklahoma City Thunder", "Emission sportive", true),
                row("beIN SPORTS MAX 4", "26T14:55", "26T17:00", "Football : EFL Championship - Blackburn Rovers / Birmingham City", "Emission sportive", true),
            ],
            "France",
        );
        let nba = "Basketball - NBA";
        all.extend(read(
            vec![
                row("beIN SPORTS EN 1", "26T01:00", "26T03:30", "Oklahoma City vs Minnesota - NBA Season - 2026", nba, true),
                row("beIN SPORTS 1", "26T01:00", "26T03:30", "Oklahoma City vs Minnesota - NBA Season - 2026", nba, true),
                // On an English channel only.
                row("beIN SPORTS EN 2", "26T14:50", "26T16:55", "Peterborough United vs Wycombe Wanderers - EFL - English Football League  SkyBet - League One 2026/2027", "English League", true),
                // Misspelled by the channel.
                row("beIN SPORTS FR 1", "26T01:00", "26T03:30", "Thunders vs Minnesota Lynx Timberwolves - NBA - BASKETBALL 2026-2027", "Sports General", true),
                row("beIN SPORTS 5", "26T14:50", "26T16:55", "Blackburn Rovers vs Birmingham City - EFL - English Football League  SkyBet - Championship 2026/2027", "English League - Championship", true),
            ],
            "Moyen-Orient",
        ));
        let found = matches(all);
        assert_eq!(found.len(), 3, "{found:?}");
        assert_eq!(found[0].home, "Minnesota Timberwolves");
        assert_eq!(found[0].championship, "NBA");
        assert_eq!(
            found[0].channels,
            ["beIN Sports 1 (Moyen-Orient)", "beIN Sports 1 (France)", "beIN Sports FR 1 (Moyen-Orient)"]
        );
        let of = |home: &str| found.iter().find(|one| one.home == home).unwrap();
        assert_eq!(of("Blackburn Rovers").championship, "Championship");
        assert_eq!(of("Blackburn Rovers").channels.len(), 2);
        assert_eq!(of("Peterborough United").channels, ["beIN Sports EN 2 (Moyen-Orient)"]);
    }

    #[test]
    fn an_english_channel_is_given_only_when_it_is_the_main_one() {
        let shown = |names: &[&str]| -> Vec<String> {
            let title = "Hull City vs Liverpool - English Premier League 2026/2027";
            let rows = names
                .iter()
                .map(|name| row(name, "26T17:15", "26T19:45", title, "English Premier League", true))
                .collect();
            matches(read(rows, "Moyen-Orient")).remove(0).channels
        };
        let named = |names: &[&str]| -> Vec<String> {
            names.iter().map(|name| format!("beIN {name} (Moyen-Orient)")).collect()
        };
        let all = ["beIN 4K", "beIN SPORTS FR 1", "beIN SPORTS EN 1", "beIN SPORTS 1"];
        assert_eq!(shown(&all), named(&["Sports 1", "Sports FR 1"]));
        assert_eq!(shown(&["beIN SPORTS EN 2"]), named(&["Sports EN 2"]));
        assert_eq!(shown(&["beIN 4K", "beIN SPORTS EN 1"]), named(&["Sports EN 1"]));
        assert_eq!(shown(&["beIN SPORTS FR 1", "beIN SPORTS EN 1"]), named(&["Sports EN 1", "Sports FR 1"]));
        assert_eq!(shown(&["beIN 4K"]), named(&["4K"]));
    }

    #[test]
    fn the_hour_is_neither_the_studio_nor_a_late_channel() {
        let title = "Aston Villa vs Liverpool - English Premier League 2026/2027 - Week 18";
        let league = "English Premier League";
        let found = matches(read(
            vec![
                row("beIN SPORTS 6", "30T19:05", "30T22:20", title, league, true),
                row("beIN SPORTS 2", "30T20:05", "30T22:15", title, league, true),
                row("beIN SPORTS FR 1", "30T20:55", "30T22:20", title, league, true),
                // Two clubs of one town, at the same hour.
                row("beIN SPORTS 3", "30T20:05", "30T22:15", "Manchester United vs Leeds United - English Premier League 2026/2027", league, true),
                row("beIN SPORTS 4", "30T20:05", "31T03:15", "Manchester City vs Everton - English Premier League 2026/2027", league, true),
            ],
            "Moyen-Orient",
        ));
        assert_eq!(found.len(), 3, "{found:?}");
        assert_eq!(found[0].channels.len(), 3);
        assert_eq!((hour(found[0].start), hour(found[0].end)), ("20:05".into(), "22:15".into()));
        // The guide stops there, not the match.
        let cut = read(
            vec![row("beIN SPORTS 2", "30T20:05", "30T20:59", title, league, true)],
            "Moyen-Orient",
        );
        assert_eq!(hour(cut[0].end), "22:05");
        // The title kept for the whole night.
        assert_eq!(hour(found[2].end), "00:05");
        assert_eq!(address(&found[0]), "guide:football:20261230:aston-villa-liverpool");
    }

    #[test]
    fn names_follow_the_language_of_the_application() {
        assert_eq!(translated("Euroligue masculine", false), "EuroLeague");
        assert_eq!(translated("AFC Champions League Elite", true), "Ligue des champions d’Asie");
        assert_eq!(translated("beIN Sports 1 (Moyen-Orient)", false), "beIN Sports 1 (Middle East)");
        assert_eq!(translated("beIN Sports 1 (Moyen-Orient)", true), "beIN Sports 1 (Moyen-Orient)");
        assert_eq!(translated("Premier League", true), "Premier League");
    }

    #[test]
    fn teams_are_compared_by_what_names_them() {
        assert!(same_team("Newcastle", "Newcastle United"));
        assert!(same_team("Paris-SG", "Paris Saint-Germain"));
        assert!(!same_team("Hull City", "Manchester City"));
        assert!(!same_team("New York Knicks", "New Orleans Pelicans"));
        let nasr = "Al Nassr Club (KSA) vs Al Wasl FC (UAE) - AFC Champions League Elite 2026/2027 - MD 3";
        assert_eq!(
            teams(nasr, "football"),
            Some(("Al Nassr Club".into(), "Al Wasl FC".into(), "AFC Champions League Elite".into()))
        );
        let eagles = "Houston Texans @ Philadelphia Eagles - NFL -National Football League  - 2026/27";
        let read_eagles = teams(eagles, "nfl").unwrap();
        assert_eq!((read_eagles.0.as_str(), read_eagles.2.as_str()), ("Philadelphia Eagles", "NFL"));
    }

    #[test]
    fn a_wrong_hour_does_not_show_a_match_twice() {
        let mut all = read(
            vec![row("beIN SPORTS 3", "30T17:00", "30T19:30", "Handball : Daikin StarLigue - Nantes / Limoges", "Emission sportive", true)],
            "France",
        );
        all.extend(read(
            vec![row("beIN SPORTS", "30T00:00", "30T03:00", "Nantes vs Limoges - Daikin StarLigue - French Handball - 2026", "Handball", true)],
            "Moyen-Orient",
        ));
        let found = matches(all);
        assert_eq!(found.len(), 1);
        assert_eq!(hour(found[0].start), "17:00");
    }

    #[test]
    fn the_calendar_gives_the_crests_and_the_kick_off() {
        let team = |name: &str, place: &str| {
            serde_json::json!({"homeAway": place, "team": {"displayName": name, "logo": format!("{name}.png")}})
        };
        let event = |home: &str, away: &str, date: &str| {
            serde_json::json!({"date": date, "competitions": [{"competitors": [team(home, "home"), team(away, "away")]}]})
        };
        let calendar = parse_calendar(
            &serde_json::json!({"events": [
                event("Manchester City", "Everton", "2026-12-26T17:30Z"),
                event("Hull City", "Liverpool", "2026-12-26T17:30Z"),
                event("Benfica", "Sporting CP", "2026-12-26T21:00Z"),
            ]}),
            "football",
        );
        let league = "English Premier League";
        let mut found = matches(read(
            vec![
                row("beIN SPORTS 1", "26T17:15", "26T19:45", "Liverpool vs Hull City - English Premier League 2026/2027", league, true),
                row("beIN SPORTS 2", "26T20:45", "26T22:45", "Benfica Lisbonne vs Sporting Club Portugal - Liga 2026/2027", league, true),
                row("beIN SPORTS 3", "26T17:15", "26T19:45", "Leeds United vs Chelsea - English Premier League 2026/2027", league, true),
            ],
            "Moyen-Orient",
        ));
        complete(&mut found, &calendar);
        // Given in the other order.
        assert_eq!(found[0].home_logo, "Liverpool.png");
        assert_eq!(found[0].away_logo, "Hull City.png");
        assert_eq!(hour(found[0].start), "17:30");
        // Unknown: left as it was.
        assert_eq!((found[1].home_logo.as_str(), hour(found[1].start)), ("", "17:15".into()));
        assert_eq!(found[2].away_logo, "Sporting CP.png");
    }

    #[test]
    fn a_crest_is_that_of_the_club_and_of_no_other() {
        let clubs: Vec<(String, String)> = [
            "Partizan Mozzart Bet Belgrade", "Crvena Zvezda Meridianbet Belgrade", "FC Barcelona",
            "Anadolu Efes Istanbul", "Fenerbahce Tarfin Istanbul", "LDLC ASVEL Villeurbanne",
            "Olympiacos Piraeus", "Paris Basketball", "FC Bayern Munich",
        ]
        .iter()
        .map(|name| (name.to_string(), name.to_string()))
        .collect();
        for (team, club) in [
            ("Etoile Rouge Belgrade", "Crvena Zvezda Meridianbet Belgrade"),
            ("Partizan Belgrade", "Partizan Mozzart Bet Belgrade"),
            ("Fenerbahçe", "Fenerbahce Tarfin Istanbul"),
            ("Lyon-Villeurbanne", "LDLC ASVEL Villeurbanne"),
            ("Olympiakos", "Olympiacos Piraeus"),
            ("FC Barcelone", "FC Barcelona"),
            ("Paris Basketball", "Paris Basketball"),
        ] {
            assert_eq!(euroleague_club(team, &clubs), Some(club), "{team}");
        }
        assert_eq!(euroleague_club("Monaco", &clubs), None);

        let page = |index: i64, title: &str, logo: Option<&str>| {
            serde_json::json!({"index": index, "title": title, "thumbnail": {"source": logo}})
        };
        let answer = serde_json::json!({"query": {"pages": {
            "1": page(2, "Nice Volley-Ball", Some("nice.png")),
            "2": page(1, "Championnat de France masculin de volley-ball", Some("no.png")),
            "3": page(3, "Chaumont Volley-Ball 52", None),
            "4": page(4, "Chaumont Football Club", Some("no.png")),
        }}});
        assert_eq!(wikipedia_club(&answer, "Nice", "volley").as_deref(), Some("nice.png"));
        assert_eq!(wikipedia_club(&answer, "Chaumont", "volley"), None);
        assert_eq!(wikipedia_club(&answer, "Tours", "volley"), None);
        let answer = serde_json::json!({"query": {"pages": {
            "1": page(1, "Alterna Stade poitevin Volley-Ball", Some("poitiers.png")),
        }}});
        assert_eq!(wikipedia_club(&answer, "Poitiers", "volley").as_deref(), Some("poitiers.png"));
        // A player, known by the short description of the page.
        let mut player = page(1, "Carlos Alcaraz", Some("alcaraz.jpg"));
        player["description"] = "joueur de tennis espagnol".into();
        let answer = serde_json::json!({"query": {"pages": {"1": player}}});
        assert_eq!(wikipedia_club(&answer, "C. Alcaraz", "tennis").as_deref(), Some("alcaraz.jpg"));
        assert_eq!(wikipedia_club(&answer, "Jannik Sinner", "tennis"), None);
        assert_eq!(wikipedia_club(&answer, "Carlos Alcaraz", "rugby"), None);
    }

    #[test]
    fn an_unknown_sport_is_not_football() {
        assert_eq!(sport("Water-polo : Ligue des champions - A / B", "Emission sportive", "Other"), "other");
        assert_eq!(sport("Padel : Finals - A / B", "Emission sportive", "Other"), "other");
        assert_eq!(sport("Al Nassr vs Al Wasl - AFC Champions League", "Sports General", "Other"), "football");
        assert_eq!(sport("Colts @ Bengals - NFL", "NFL", "Football"), "nfl");
    }

    #[tokio::test]
    #[ignore = "live network: the guide of beIN"]
    async fn live_guide() {
        let now = crate::live::unix_now() as i64;
        let mut all = Vec::new();
        for (region, _, country) in REGIONS {
            let found = fetch(region, country, now).await.unwrap();
            println!("REGION {country} {}", found.len());
            assert!(!found.is_empty());
            all.extend(found);
        }
        let mut all = matches(all);
        let (calendar, whole) = calendar(&all).await.unwrap();
        println!("REGION calendar {} {whole}", calendar.len());
        complete(&mut all, &calendar);
        let crests = find_crests(&all, now).await;
        println!("REGION crests {crests:?}");
        add_crests(&mut all, &crests);
        for one in all {
            println!(
                "GUIDE {} -> {} | {} - {} | {} {} {} | {} | {}",
                DateTime::from_timestamp(one.start + 3600, 0).unwrap().format("%d %H:%M"),
                hour(one.end + 3600), one.home, one.away, one.sport,
                !one.home_logo.is_empty(), !one.away_logo.is_empty(), one.championship, one.channels.join(" · "),
            );
        }
    }
}
