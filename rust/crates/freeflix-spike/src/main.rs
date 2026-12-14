use std::collections::HashSet;
use std::time::Instant;

use anyhow::{Context, Result};
use regex::Regex;
use scraper::{Html, Selector};
use serde_json::Value;
use wreq::Client;
use wreq_util::Emulation;

const ORIGIN: &str = "https://animes-sama.fr";

#[tokio::main]
async fn main() -> Result<()> {
    let client = Client::builder()
        .emulation(Emulation::Chrome149)
        .cookie_store(true)
        // wreq defaults to no redirects (unlike reqwest): follow them.
        .redirect(wreq::redirect::Policy::default())
        .build()
        .context("build wreq client")?;

    animesama(&client).await?;
    french_stream(&client).await?;
    coflix(&client).await?;
    Ok(())
}

fn show_headers(resp: &wreq::Response) {
    let interesting = [
        "server",
        "cf-ray",
        "cf-mitigated",
        "content-type",
        "location",
        "set-cookie",
    ];
    for name in interesting {
        if let Some(v) = resp.headers().get(name) {
            println!("    {name}: {}", v.to_str().unwrap_or("<binary>"));
        }
    }
}

async fn animesama(client: &Client) -> Result<()> {
    // 1) Series page: seasons are plain <a> links on animes-sama.fr.
    let series = format!("{ORIGIN}/catalogue/naruto/");
    let started = Instant::now();
    let resp = client
        .get(&series)
        .header("Referer", ORIGIN)
        .send()
        .await
        .context("anime-sama series GET")?;
    let status = resp.status();
    let final_url = resp.uri().to_string();
    let text = resp.text().await?;
    println!(
        "[anime-sama] series {status} {final_url} in {:?} len={}",
        started.elapsed(),
        text.len()
    );
    let season_count = {
        let doc = Html::parse_document(&text);
        let sel = Selector::parse("a[href]").unwrap();
        let mut seen = HashSet::new();
        for el in doc.select(&sel) {
            if let Some(href) = el.value().attr("href") {
                if href.contains("/catalogue/naruto/saison")
                    || href.contains("/catalogue/naruto/film/")
                {
                    if !seen.insert(href.to_string()) {
                        continue;
                    }
                    let label: String = el.text().collect::<Vec<_>>().join(" ");
                    println!(
                        "    season link: {href} | {}",
                        label.split_whitespace().collect::<Vec<_>>().join(" ")
                    );
                }
            }
        }
        seen.len()
    };
    println!("    unique season links: {season_count}");

    // 2) Signed player API on the first season.
    let season = format!("{ORIGIN}/catalogue/naruto/saison1/vostfr");
    resolve_signed(client, &season, 1).await?;
    resolve_signed(client, &season, 3).await?;
    Ok(())
}

async fn resolve_signed(client: &Client, season_url: &str, lecteur: u32) -> Result<()> {
    let page = client
        .get(season_url)
        .header("Referer", ORIGIN)
        .send()
        .await?
        .text()
        .await?;
    let csrf = Regex::new(r#"csrf:\s*"([a-f0-9]{32,})""#)
        .unwrap()
        .captures(&page)
        .and_then(|c| c.get(1))
        .map(|m| m.as_str().to_string())
        .context("csrf token missing")?;

    let rel = season_url
        .strip_prefix(&format!("{ORIGIN}/catalogue/"))
        .context("season URL prefix")?
        .trim_end_matches('/');
    let sign_url = format!("{ORIGIN}/api/player/sign/{rel}");
    let sign = client
        .post(&sign_url)
        .header("Content-Type", "application/json")
        .header("X-CSRF-Token", &csrf)
        .header("X-Requested-With", "XMLHttpRequest")
        .header("Referer", season_url)
        .header("Origin", ORIGIN)
        .body(format!(r#"{{"ep":1,"lecteur":{lecteur}}}"#))
        .send()
        .await
        .with_context(|| format!("sign lecteur {lecteur}"))?;
    let sign_status = sign.status();
    let sign_text = sign.text().await?;
    println!(
        "[anime-sama] sign lecteur {lecteur}: {sign_status} {}",
        &sign_text[..sign_text.len().min(140)]
    );
    let sign_json: Value = serde_json::from_str(&sign_text).unwrap_or(Value::Null);
    let player_path = sign_json.get("url").and_then(|v| v.as_str()).unwrap_or("");
    if player_path.is_empty() {
        println!("    no player path");
        return Ok(());
    }

    let player_url = format!("{ORIGIN}{player_path}");
    let player = client
        .get(&player_url)
        .header("Referer", season_url)
        .send()
        .await
        .with_context(|| format!("player GET lecteur {lecteur}"))?;
    let player_status = player.status();
    let player_text = player.text().await?;
    let token = Regex::new(r#"data-resolve-token="([^"]+)""#)
        .unwrap()
        .captures(&player_text)
        .and_then(|c| c.get(1))
        .map(|m| m.as_str().to_string());
    let fallback = Regex::new(r#"data-fallback-url="([^"]+)""#)
        .unwrap()
        .captures(&player_text)
        .and_then(|c| c.get(1))
        .map(|m| m.as_str().to_string());
    println!(
        "[anime-sama] lecteur {lecteur} page: {player_status} token={} fallback={}",
        token.is_some(),
        fallback.is_some()
    );

    if let Some(token) = &token {
        let resolve = client
            .post(format!("{ORIGIN}/api/player/resolve"))
            .header("Content-Type", "application/json")
            .header("X-Requested-With", "XMLHttpRequest")
            .header("Origin", ORIGIN)
            .header("Referer", season_url)
            .body(format!(r#"{{"token":"{token}"}}"#))
            .send()
            .await?;
        let rs = resolve.status();
        let rt = resolve.text().await?;
        println!(
            "[anime-sama] lecteur {lecteur} resolve: {rs} {}",
            &rt[..rt.len().min(200)]
        );
        if let Ok(v) = serde_json::from_str::<Value>(&rt) {
            if let Some(play) = v.get("play_url").and_then(|x| x.as_str()) {
                println!("    play_url: {}", &play[..play.len().min(120)]);
                return Ok(());
            }
        }
    }
    if let Some(fb) = fallback {
        let fb_url = if fb.starts_with("http") {
            fb
        } else {
            format!("{ORIGIN}{fb}")
        };
        let resp = client
            .get(&fb_url)
            .header("Referer", season_url)
            .send()
            .await?;
        let rs = resp.status();
        let final_url = resp.uri().to_string();
        let body = resp.text().await?;
        let media = Regex::new(r#"file\s*:\s*['"]([^'"]+\.m3u8[^'"]*)['"]"#)
            .unwrap()
            .captures(&body)
            .and_then(|c| c.get(1))
            .map(|m| m.as_str().to_string());
        println!(
            "[anime-sama] lecteur {lecteur} fallback: {rs} {final_url} m3u8={}",
            media.is_some()
        );
        if let Some(m) = media {
            println!("    m3u8: {}", &m[..m.len().min(140)]);
            let hls = client
                .get(&m)
                .header("Referer", final_url.as_str())
                .send()
                .await?;
            println!("    hls GET: {}", hls.status());
        }
    }
    Ok(())
}

async fn french_stream(client: &Client) -> Result<()> {
    let home = client.get("https://fs26.lol/").send().await?;
    let home_status = home.status();
    let home_text = home.text().await?;
    println!(
        "[french-stream] home {home_status} len={} challenge={}",
        home_text.len(),
        is_fs_challenge(&home_text)
    );

    let search_url = "https://fs26.lol/engine/ajax/search.php";
    let search = client
        .post(search_url)
        .header("Content-Type", "application/x-www-form-urlencoded")
        .header("Referer", "https://fs26.lol/")
        .body("query=naruto&page=1")
        .send()
        .await?;
    let status = search.status();
    let text = search.text().await?;
    println!(
        "[french-stream] search {status} len={} challenge={}",
        text.len(),
        is_fs_challenge(&text)
    );
    if is_fs_challenge(&text) {
        if let Some(val) = Regex::new(r"fsschal=([A-Za-z0-9_\-]{2,64})")
            .unwrap()
            .captures(&text)
            .and_then(|c| c.get(1))
            .map(|m| m.as_str().to_string())
        {
            println!("    solving fsschal cookie (simple JS challenge)");
            let retry = client
                .post(search_url)
                .header("Content-Type", "application/x-www-form-urlencoded")
                .header("Referer", "https://fs26.lol/")
                .header("Cookie", format!("fsschal={val}"))
                .body("query=naruto&page=1")
                .send()
                .await?;
            let rs = retry.status();
            let rt = retry.text().await?;
            println!(
                "    retry {rs} len={} challenge={} has_search-item={}",
                rt.len(),
                is_fs_challenge(&rt),
                rt.contains("search-item")
            );
        } else {
            println!("    no fsschal value in challenge body");
        }
    } else {
        println!("    has_search-item={}", text.contains("search-item"));
    }
    Ok(())
}

fn is_fs_challenge(text: &str) -> bool {
    let low = text.to_lowercase();
    (low.contains("anti-robot") && low.contains("verification")) || low.contains("fsschal")
}

async fn coflix(client: &Client) -> Result<()> {
    let url = "https://coflix.ac/wp-json/wp/v2/search?per_page=10&search=naruto";
    let started = Instant::now();
    let resp = client
        .get(url)
        .header("Accept", "application/json")
        .send()
        .await
        .context("coflix search GET")?;
    let status = resp.status();
    let final_url = resp.uri().to_string();
    println!(
        "[coflix] search {status} {final_url} in {:?}",
        started.elapsed()
    );
    show_headers(&resp);
    let text = resp.text().await?;
    println!(
        "    len={} body[:160]={:?}",
        text.len(),
        &text[..text.len().min(160)]
    );
    Ok(())
}
