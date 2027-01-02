//! What comes out this week: anime episodes by day, and sport on TV.
//!
//! Each list is kept on disk, so the page opens at once and still shows
//! something without a connection; the page then asks for a fresh one.

use std::fs;
use std::path::PathBuf;
use std::sync::Arc;

use anyhow::{anyhow, Result};
use freeflix_http::{block_on_io, HttpClient, WreqHttpClient};
use freeflix_sources::anime_sama::{AnimeSama, ScheduleCard};
use serde::de::DeserializeOwned;
use serde::Serialize;

use super::media::anime_origin;
use crate::live::{self, LiveEvent};
use crate::reezn_sports::ReeznMatch;
use crate::team_names;
use crate::tv_guide::{self, Broadcast, Crest, Fixture, GuideMatch};

const ANIME_FILE: &str = "schedule_anime.json";
const MATCH_FILE: &str = "schedule_matches.json";
const SPORTS_MATCH_FILE: &str = "schedule_freeflix_matches.json";

#[derive(Clone, Debug)]
pub struct AnimeRelease {
    pub title: String,
    pub url: String,
    pub image: String,
    /// "VF", "VOSTFR" or empty.
    pub language: String,
    /// "Saison 1 · Épisode 9", or empty.
    pub episode: String,
    /// "Lundi" and "21/12", as published.
    pub day: String,
    pub date: String,
    /// Unix time, 0 when the hour is not announced.
    pub time: i64,
    pub released: bool,
    /// "Reporté", "Annulé" or empty.
    pub state: String,
}

#[derive(Clone, Debug, PartialEq)]
pub struct SportMatch {
    pub home: String,
    pub away: String,
    pub home_logo: String,
    pub away_logo: String,
    pub championship: String,
    pub channels: Vec<String>,
    /// Unix times.
    pub start: i64,
    pub end: i64,
    /// "FreeFlix Sports" or "Live TV".
    pub source: String,
    /// Address for the detail page: the match id for FreeFlix Sports, every
    /// broadcast event id for Live TV.
    pub url: String,
    /// Score of a match on air, -1 when it is not on air or not known yet.
    pub home_score: i32,
    pub away_score: i32,
}

/// `cached`: what was last seen, without any network access.
pub async fn anime_schedule(cached: bool) -> Result<Vec<AnimeRelease>> {
    let cards: Vec<ScheduleCard> = if cached {
        read(ANIME_FILE)
    } else {
        fetch(ANIME_FILE, |http| async move {
            let cards = AnimeSama::new(http, anime_origin()).schedule().await?;
            Ok((cards.clone(), cards))
        })
        .await?
    };
    Ok(cards.into_iter().map(release).collect())
}

/// Source of the matches that come from the guide of beIN: they are watched at
/// the broadcaster, not here.
pub(crate) const GUIDE_SOURCE: &str = "Programme TV";
/// beIN corrects its hours during the day: asked often, it weighs 60 KB.
const GUIDE_LIFETIME: i64 = 2 * 60;
/// Crests and kick-offs of its matches.
const CALENDAR_FILE: &str = "schedule_calendar.json";
const CALENDAR_LIFETIME: i64 = 3 * 3600;
/// Those that the calendar does not have, found elsewhere.
const CREST_FILE: &str = "schedule_crests.json";

/// Every match announced; the page sorts those on air, to come and finished.
///
/// The guide of beIN and the other calendars fill each other: one that is
/// silent never hides the other.
pub async fn sport_matches(cached: bool) -> Result<Vec<SportMatch>> {
    let (others, guide) = futures::join!(announced(cached), async {
        if !cached {
            refresh_guide(20).await;
        }
        guide_matches()
    });
    let mut matches = with_guide(others, guide)?;
    crate::sport_scores::apply(&mut matches, cached).await;
    Ok(matches)
}

/// For the home page, which does not wait long.
pub(crate) async fn known_matches() -> Result<Vec<SportMatch>> {
    let (others, ()) = futures::join!(announced(false), refresh_guide(5));
    let mut matches = with_guide(others, guide_matches())?;
    crate::sport_scores::apply(&mut matches, false).await;
    Ok(matches)
}

fn with_guide(others: Result<Vec<SportMatch>>, guide: Vec<SportMatch>) -> Result<Vec<SportMatch>> {
    if guide.is_empty() {
        return others;
    }
    let mut all = guide;
    let mut added: Vec<SportMatch> = others.unwrap_or_default();
    // By the teams and the hour, never by the number of a channel.
    let same = |one: &SportMatch, other: &SportMatch| {
        (one.start - other.start).abs() <= 45 * 60
            && tv_guide::same_team(&one.home, &other.home)
            && tv_guide::same_team(&one.away, &other.away)
    };
    // A match without a channel never hides one that has some.
    all.retain(|one| !one.channels.is_empty() || !added.iter().any(|other| same(one, other)));
    added.retain(|other| !all.iter().any(|one| same(one, other)));
    all.extend(added);
    all.sort_by_key(|one| one.start);
    Ok(all)
}

fn announced_by_bein() -> Vec<GuideMatch> {
    tv_guide::matches(
        tv_guide::REGIONS
            .iter()
            .flat_map(|(_, file, _)| read::<Broadcast>(file))
            .collect(),
    )
}

/// Seconds since a list was written.
fn age(name: &str) -> i64 {
    path(name)
        .and_then(|path| fs::metadata(path).ok()?.modified().ok()?.elapsed().ok())
        .map_or(i64::MAX, |age| age.as_secs() as i64)
}

fn guide_matches() -> Vec<SportMatch> {
    let now = live::unix_now() as i64;
    let french = super::language::language_prefs().interface != "en";
    let mut all = announced_by_bein();
    let calendar = read::<Fixture>(CALENDAR_FILE);
    tv_guide::complete(&mut all, &calendar);
    tv_guide::add_crests(&mut all, &read::<Crest>(CREST_FILE));
    all.into_iter()
        .filter(|one| one.end > now - tv_guide::ENDED_SHOWN)
        .map(|one| SportMatch {
            url: tv_guide::address(&one),
            home: one.home,
            away: one.away,
            home_logo: one.home_logo,
            away_logo: one.away_logo,
            championship: tv_guide::translated(&one.championship, french),
            channels: one
                .channels
                .iter()
                .map(|name| tv_guide::translated(name, french))
                .collect(),
            start: one.start,
            end: one.end,
            source: GUIDE_SOURCE.to_string(),
            home_score: -1,
            away_score: -1,
        })
        .collect()
}

/// A match of the guide, by the address that its page carries. The guide is
/// looked at again when it is old; a service that fails keeps what it said.
pub(crate) async fn guide_match(url: &str) -> Result<SportMatch> {
    let fresh = tv_guide::REGIONS
        .iter()
        .all(|(_, file, _)| age(file) < GUIDE_LIFETIME);
    let find = || guide_matches().into_iter().find(|one| one.url == url);
    let cached = find();
    if fresh && cached.is_some() {
        return Ok(cached.expect("trouvé juste avant"));
    }
    refresh_guide(8).await;
    if let Some(found) = find() {
        return Ok(found);
    }
    cached.ok_or_else(|| anyhow!("match du programme introuvable"))
}

/// Asked again when it is old. On a slow connection the work goes on after
/// [wait] seconds, by itself, and the next look finds it.
async fn refresh_guide(wait: u64) {
    use std::sync::atomic::{AtomicBool, Ordering};
    static BUSY: AtomicBool = AtomicBool::new(false);
    if BUSY.swap(true, Ordering::AcqRel) {
        return;
    }
    let (done, finished) = futures::channel::oneshot::channel::<()>();
    std::thread::spawn(move || {
        struct Free;
        impl Drop for Free {
            fn drop(&mut self) {
                BUSY.store(false, Ordering::Release);
            }
        }
        let _free = Free;
        if let Err(error) = block_on_io(ask_guide()) {
            log::warn!("programme du sport: {error:#}");
        }
        let _ = done.send(());
    });
    let _ = tokio::time::timeout(std::time::Duration::from_secs(wait), finished).await;
}

/// A region that does not answer keeps what it last said, and hides nothing of
/// the other.
async fn ask_guide() {
    use std::sync::atomic::{AtomicBool, Ordering};
    /// Some days of the calendar did not answer.
    static PARTIAL: AtomicBool = AtomicBool::new(false);
    // Left by the first versions of this guide.
    for old in ["schedule_tv_guide.json", "schedule_bein_calendar.json"] {
        if let Some(old) = path(old) {
            let _ = fs::remove_file(old);
        }
    }
    let now = live::unix_now() as i64;
    let asked = tv_guide::REGIONS.iter().map(|&(region, file, country)| async move {
        if age(file) < GUIDE_LIFETIME {
            return;
        }
        match tv_guide::fetch(region, country, now).await {
            Ok(found) => write_cache(file, &found),
            Err(error) => log::warn!("programme beIN {country}: {error:#}"),
        }
    });
    futures::future::join_all(asked).await;
    let asked = path(CREST_FILE).is_some_and(|path| path.exists());
    if age(CALENDAR_FILE) < CALENDAR_LIFETIME && asked && !PARTIAL.load(Ordering::Relaxed) {
        return;
    }
    match tv_guide::calendar(&announced_by_bein()).await {
        Ok((mut found, whole)) => {
            if !whole {
                // What the missing days last said.
                for known in read::<Fixture>(CALENDAR_FILE) {
                    if !found.contains(&known) {
                        found.push(known);
                    }
                }
            }
            PARTIAL.store(!whole, Ordering::Relaxed);
            write_cache(CALENDAR_FILE, &found);
            let mut all = announced_by_bein();
            let mut crests = read::<Crest>(CREST_FILE);
            tv_guide::complete(&mut all, &found);
            tv_guide::add_crests(&mut all, &crests);
            let more = tv_guide::find_crests(&all, now).await;
            crests.extend(more);
            write_cache(CREST_FILE, &crests);
        }
        Err(error) => log::warn!("calendrier des matchs: {error:#}"),
    }
}

async fn announced(cached: bool) -> Result<Vec<SportMatch>> {
    let french = super::language::language_prefs().interface != "en";
    if cached {
        let raw: Vec<ReeznMatch> = read(SPORTS_MATCH_FILE);
        if !raw.is_empty() {
            return Ok(freeflix_sport_matches(raw, french, true).await);
        }
        return yacine_matches(true, french).await;
    }
    let http: Arc<dyn HttpClient> = Arc::new(WreqHttpClient::new()?);
    let raw = match crate::reezn_sports::fetch(&http).await {
        Ok(raw) => raw,
        Err(sports_error) => {
            // The old catalogue remains a fallback when the sports service is unreachable.
            return match yacine_matches(false, french).await {
                Ok(matches) => Ok(matches),
                Err(yacine_error) => Err(anyhow!(
                    "FreeFlix Sports: {sports_error:#} ; Live TV: {yacine_error:#}"
                )),
            };
        }
    };
    if raw.is_empty() {
        // A quiet day is a real answer: drop the old catalogues too so the
        // cached path cannot bring back ghosts from another source.
        for name in [SPORTS_MATCH_FILE, MATCH_FILE] {
            if let Some(path) = path(name) {
                let _ = fs::remove_file(path);
            }
        }
        return Err(anyhow!("le programme reçu est vide"));
    }
    write_cache(SPORTS_MATCH_FILE, &raw);
    Ok(freeflix_sport_matches(raw, french, false).await)
}

async fn yacine_matches(cached: bool, french: bool) -> Result<Vec<SportMatch>> {
    let events: Vec<LiveEvent> = if cached {
        let mut events = read(MATCH_FILE);
        team_names::localize(&mut events, french, None).await;
        events
    } else {
        fetch(MATCH_FILE, move |http| async move {
            let mut events = live::events(&http).await?;
            // Kept as received: the language of the app may change.
            let raw = events.clone();
            team_names::localize(&mut events, french, Some(&http)).await;
            Ok((raw, events))
        })
        .await?
    };
    Ok(merge_broadcasts(events))
}

async fn freeflix_sport_matches(
    raw: Vec<ReeznMatch>,
    french: bool,
    cached: bool,
) -> Vec<SportMatch> {
    let ids: Vec<String> = raw
        .iter()
        .flat_map(|entry| entry.channels.iter().cloned())
        .collect();
    let names = crate::reezn_live::channel_names(&ids, cached).await;
    let mut matches: Vec<SportMatch> = raw
        .into_iter()
        .filter_map(|entry| {
            let (home, away) = entry.teams(french);
            if home.is_empty() {
                return None;
            }
            let championship = entry.league_for(french);
            let channels = entry
                .channels
                .iter()
                .map(|id| {
                    names
                        .get(id)
                        .cloned()
                        .unwrap_or_else(|| crate::reezn_live::visible_brand(id))
                })
                .collect();
            Some(SportMatch {
                home,
                away,
                home_logo: entry.home_logo,
                away_logo: entry.away_logo,
                championship,
                channels,
                start: entry.start,
                end: entry.start + crate::reezn_sports::MATCH_DURATION,
                source: "FreeFlix Sports".to_string(),
                url: entry.id,
                home_score: -1,
                away_score: -1,
            })
        })
        .collect();
    matches.sort_by_key(|entry| entry.start);
    matches
}

/// Channels of one match, from the raw cache or a fresh request. The
/// detail page opens a match by its id, never by a channel id.
pub(crate) async fn match_channels(id: &str) -> Result<Vec<String>> {
    let id = id.trim();
    if id.is_empty() {
        return Err(anyhow!("match FreeFlix sans identifiant"));
    }
    let cached: Vec<ReeznMatch> = read(SPORTS_MATCH_FILE);
    if let Some(found) = cached.into_iter().find(|entry| entry.id == id) {
        return Ok(found.channels);
    }
    let http: Arc<dyn HttpClient> = Arc::new(WreqHttpClient::new()?);
    let raw = crate::reezn_sports::fetch(&http).await?;
    if raw.is_empty() {
        if let Some(path) = path(SPORTS_MATCH_FILE) {
            let _ = fs::remove_file(path);
        }
        return Err(anyhow!("match FreeFlix introuvable"));
    }
    write_cache(SPORTS_MATCH_FILE, &raw);
    raw.into_iter()
        .find(|entry| entry.id == id)
        .map(|entry| entry.channels)
        .ok_or_else(|| anyhow!("match FreeFlix introuvable"))
}

fn release(card: ScheduleCard) -> AnimeRelease {
    AnimeRelease {
        title: card.title,
        url: card.url,
        image: card.image,
        language: card.language,
        episode: card.episode,
        day: card.day,
        date: card.date_label,
        time: card.release_ts,
        released: card.released,
        state: card.state,
    }
}

/// The catalogue has one line per channel: one match is shown once, with all
/// the channels that broadcast it.
fn merge_broadcasts(mut events: Vec<LiveEvent>) -> Vec<SportMatch> {
    let key = |name: &str| {
        name.split_whitespace()
            .collect::<Vec<_>>()
            .join(" ")
            .to_lowercase()
    };
    events.sort_by_key(|event| event.start);
    let mut matches: Vec<SportMatch> = Vec::new();
    for event in events {
        let same = matches.iter_mut().find(|known| {
            key(&known.home) == key(&event.home)
                && key(&known.away) == key(&event.away)
                && (known.start - event.start).abs() < 3 * 3600
        });
        let Some(known) = same else {
            matches.push(SportMatch {
                home: event.home,
                away: event.away,
                home_logo: event.home_logo,
                away_logo: event.away_logo,
                championship: event.championship,
                channels: Some(event.channel).filter(|name| !name.is_empty()).into_iter().collect(),
                start: event.start,
                end: event.end,
                source: "Live TV".to_string(),
                url: event.id,
                home_score: -1,
                away_score: -1,
            });
            continue;
        };
        known.end = known.end.max(event.end);
        if !event.channel.is_empty() && !known.channels.contains(&event.channel) {
            known.channels.push(event.channel);
        }
        if !known.url.split(',').any(|id| id == event.id) {
            known.url = format!("{},{}", known.url, event.id);
        }
    }
    matches
}

fn path(name: &str) -> Option<PathBuf> {
    Some(super::state::state_dir().ok()?.join(name))
}

fn read<T: DeserializeOwned>(name: &str) -> Vec<T> {
    path(name)
        .and_then(|path| fs::read(path).ok())
        .and_then(|body| serde_json::from_slice(&body).ok())
        .unwrap_or_default()
}

/// `work` gives what to keep on disk, then what to show.
async fn fetch<T, F, W>(name: &'static str, work: W) -> Result<Vec<T>>
where
    T: Serialize + Send + 'static,
    F: std::future::Future<Output = Result<(Vec<T>, Vec<T>)>>,
    W: FnOnce(Arc<dyn HttpClient>) -> F + Send + 'static,
{
    tokio::task::spawn_blocking(move || {
        let http: Arc<dyn HttpClient> = Arc::new(WreqHttpClient::new()?);
        let (kept, found) = block_on_io(work(http))??;
        if found.is_empty() {
            // The service took its matches back: the old list must not return.
            if name == MATCH_FILE {
                if let Some(path) = path(name) {
                    let _ = fs::remove_file(path);
                }
            }
            return Err(anyhow!("le programme reçu est vide"));
        }
        write_cache(name, &kept);
        Ok(found)
    })
    .await?
}

/// Written beside then renamed: never half a file.
fn write_cache<T: Serialize>(name: &str, items: &[T]) {
    if let (Some(path), Ok(body)) = (path(name), serde_json::to_vec(items)) {
        let partial = path.with_extension("part");
        if fs::write(&partial, body).is_ok() {
            let _ = fs::rename(partial, path);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn event(id: &str, home: &str, channel: &str, start: i64, end: i64) -> LiveEvent {
        LiveEvent {
            id: id.into(),
            championship: "Ligue 1".into(),
            channel: channel.into(),
            start,
            end,
            home: home.into(),
            away: "Lens".into(),
            home_logo: String::new(),
            away_logo: String::new(),
        }
    }

    #[test]
    fn one_line_per_match_with_every_channel() {
        let now = 100_000;
        let found = merge_broadcasts(
            vec![
                event("3", "Lyon", "", now + 9_000, now + 16_000),
                event("1", "Paris", "beIN 1", now - 600, now + 6_000),
                event("2", "PARIS ", "Canal+", now - 500, now + 7_000),
                event("4", "Paris", "beIN 1", now + 90_000, now + 97_000),
                event("5", "Nice", "beIN 2", now - 9_000, now - 100),
            ]);
        let lines: Vec<(&str, &str)> = found
            .iter()
            .map(|entry| (entry.home.as_str(), entry.url.as_str()))
            .collect();
        assert_eq!(
            lines,
            [("Nice", "5"), ("Paris", "1,2"), ("Lyon", "3"), ("Paris", "4")]
        );
        assert_eq!(found[1].channels, ["beIN 1", "Canal+"]);
        assert_eq!(found[1].end, now + 7_000);
        assert_eq!(found[1].source, "Live TV");
        assert!(found[2].channels.is_empty());
    }

    #[tokio::test]
    async fn a_match_keeps_its_id_for_the_detail_page() {
        use std::collections::BTreeMap;
        let raw = vec![ReeznMatch {
            id: "17777869".into(),
            title: BTreeMap::from([("fr".to_string(), "Raja vs Wydad".to_string())]),
            league: BTreeMap::from([("fr".to_string(), "Botola".to_string())]),
            home_logo: "https://example.test/home.png".into(),
            away_logo: "https://example.test/away.png".into(),
            start: 1_798_135_200,
            channels: Vec::new(),
        }];
        let found = freeflix_sport_matches(raw, true, true).await;
        assert_eq!(found.len(), 1);
        let found = &found[0];
        assert_eq!(found.source, "FreeFlix Sports");
        assert_eq!(found.url, "17777869");
        assert_eq!(found.home, "Raja");
        assert_eq!(found.away, "Wydad");
        assert_eq!(found.championship, "Botola");
        assert_eq!(found.end, 1_798_135_200 + 7_200);
    }

    #[test]
    fn the_guide_and_the_other_calendars_fill_each_other() {
        let one = |source: &str, home: &str, away: &str, channel: &str, start: i64| SportMatch {
            home: home.into(),
            away: away.into(),
            home_logo: String::new(),
            away_logo: String::new(),
            championship: String::new(),
            channels: vec![channel.into()],
            start,
            end: start + 7_200,
            source: source.into(),
            url: home.into(),
            home_score: -1,
            away_score: -1,
        };
        let guide = || vec![one(GUIDE_SOURCE, "Crystal Palace", "Arsenal", "Canal+ Foot", 1_000)];
        let others = vec![
            // The same match on an Arabic channel, and another one on the
            // channel that carries the same number.
            one("Live TV", "Crystal Palace", "Arsenal FC", "beIN 1", 1_000),
            one("Live TV", "Raja", "Wydad", "beIN 1", 500),
            // The same teams, months later.
            one("Live TV", "Crystal Palace", "Arsenal", "beIN 2", 9_000_000),
        ];
        let found = with_guide(Ok(others), guide()).unwrap();
        let shown: Vec<_> =
            found.iter().map(|one| (one.home.as_str(), one.channels[0].as_str())).collect();
        assert_eq!(
            shown,
            [("Raja", "beIN 1"), ("Crystal Palace", "Canal+ Foot"), ("Crystal Palace", "beIN 2")]
        );
        // Without a channel, it leaves its place.
        let mut bare = guide();
        bare[0].channels.clear();
        let known = vec![one("Live TV", "Crystal Palace", "Arsenal", "beIN 1", 1_000)];
        assert_eq!(with_guide(Ok(known), bare).unwrap()[0].source, "Live TV");
        // One of the two is silent.
        assert_eq!(with_guide(Err(anyhow!("vide")), guide()).unwrap().len(), 1);
        assert!(with_guide(Err(anyhow!("vide")), Vec::new()).is_err());
    }

    #[tokio::test]
    #[ignore = "live network: the channels of the guide in the Live TV catalogue"]
    async fn live_guide_channels_coverage() {
        use crate::reezn_live;
        let _ = refresh_guide(8).await;
        let matches = guide_matches();
        let mut labels: Vec<String> = Vec::new();
        for one in &matches {
            for label in &one.channels {
                if !labels.contains(label) {
                    labels.push(label.clone());
                }
            }
        }
        let mapped = reezn_live::guide_channels(&labels).await;
        let http: Arc<dyn HttpClient> = Arc::new(WreqHttpClient::new().unwrap());
        let probes = futures::future::join_all(mapped.iter().map(|(label, channels)| {
            let http = http.clone();
            let label = label.clone();
            let channels = channels.clone();
            async move {
                for channel in channels {
                    let qualities = reezn_live::qualities(&http, &channel).await;
                    let names: Vec<String> = qualities
                        .into_iter()
                        .filter(|quality| {
                            quality.name.split('p').next().is_some_and(|height| {
                                !height.is_empty()
                                    && height.bytes().all(|byte| byte.is_ascii_digit())
                            })
                        })
                        .map(|quality| quality.name)
                        .take(4)
                        .collect();
                    if !names.is_empty() {
                        return (label, Some(channel.id), names);
                    }
                }
                (label, None, Vec::new())
            }
        }))
        .await;
        let mut found = 0;
        for (label, id, names) in &probes {
            println!(
                "GUIDE CHANNEL {label} -> {} {}",
                id.as_deref().unwrap_or("AUCUNE"),
                names.join(" ")
            );
            if !names.is_empty() {
                found += 1;
            }
        }
        let covered = matches
            .iter()
            .filter(|one| {
                one.channels.iter().any(|label| {
                    probes
                        .iter()
                        .any(|(known, _, names)| known == label && !names.is_empty())
                })
            })
            .count();
        println!(
            "GUIDE COVERAGE matched {} / {} matches, readable {} / {} channels",
            covered,
            matches.len(),
            found,
            labels.len()
        );
    }

    #[test]
    fn finished_matches_are_kept() {
        let now = 100_000;
        let found = merge_broadcasts(
            vec![event("5", "Nice", "beIN 2", now - 9_000, now - 100)]);
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].home, "Nice");
        assert_eq!(found[0].url, "5");
    }
}
