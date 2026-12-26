import json
import time
import urllib.parse
from curl_cffi import requests
from ..scraping.goldenms import goldenms_extractor
from ..scraping.subtitles import subtitle_extractor
from ..cli_utils import (
    select_from_list,
    select_with_preview,
    make_preview,
    print_info,
    print_warning,
    print_success,
    get_user_input,
    pause,
    spinner,
)
from ..player_manager import next_episode_asked, play_video, prepare_playback
from .playback import analyze_stream_choices, hide_dead_streams
from ..tracker import tracker
from ..languages import get_language_label
from ..scraping import player as player_scraper
from ..icons import icon
from ..i18n import t
from ..scraping.utils import clean_text, mask_url
import re


def _cinemeta_json(url: str, ttl: int):
    """GET a Cinemeta JSON endpoint, served from the persistent cache when
    fresh (metadata for films/series barely changes — repeat lookups instant).

    Cinemeta is sometimes slow/unreachable: retry with backoff and a generous
    read timeout, and fall back to the stale cache entry if one exists —
    otherwise the whole GoldenMS source looked "empty" (0 results).
    """
    from .. import httpcache

    hit = httpcache.get(url, ttl)
    if hit is not None:
        return json.loads(hit)
    last_exc = None
    for attempt in range(3):
        try:
            r = requests.get(url, timeout=(6, 20), impersonate="chrome")
            r.raise_for_status()
            text = r.text or ""
            data = json.loads(text)
            httpcache.store(url, text)
            return data
        except Exception as exc:  # noqa: BLE001
            last_exc = exc
            time.sleep(0.6 * (attempt + 1))
    stale = httpcache.get(url, ttl * 24 * 7)  # any archived body, 7× TTL
    if stale is not None:
        return json.loads(stale)
    raise last_exc


def search_cinemeta(title: str, is_movie: bool):
    """Search TMDB/IMDB using Cinemeta API."""
    media_type = "movie" if is_movie else "series"
    url = f"https://v3-cinemeta.strem.io/catalog/{media_type}/top/search={urllib.parse.quote(title)}.json"

    try:
        return _cinemeta_json(url, ttl=1800).get("metas", [])
    except Exception as e:
        print_warning(f"{t('Error fetching Cinemeta search data:')} {e}")
        return []


def top_catalog(is_movie: bool, limit: int = 20):
    """Trending-now catalog (no query needed) for the Latest view."""
    media_type = "movie" if is_movie else "series"
    url = (f"https://v3-cinemeta.strem.io/catalog/{media_type}/top.json")
    try:
        metas = _cinemeta_json(url, ttl=1800).get("metas", []) or []
    except Exception:
        return []
    # Normalize display fields the result list expects.
    for m in metas:
        if isinstance(m, dict) and not m.get("releaseInfo") and m.get("year"):
            m["releaseInfo"] = str(m["year"])
    return metas[:limit]


def get_cinemeta_details(imdb_id: str, is_movie: bool):
    """Get full metadata including TMDB ID from Cinemeta."""
    media_type = "movie" if is_movie else "series"
    url = f"https://v3-cinemeta.strem.io/meta/{media_type}/{imdb_id}.json"
    try:
        return _cinemeta_json(url, ttl=86400).get("meta", {})
    except Exception as e:
        print_warning(f"{t('Error fetching Cinemeta details:')} {e}")
        return {}


def _is_valid(r):
    url = r.get("url", "")
    type_ = r.get("type", "").upper()
    return (
        type_ == "M3U8"
        or type_ == "VIDEO"
        or type_ == "MP4"
        or type_ == "DASH"
        or ".m3u8" in url
        or ".mpd" in url
        or "master" in url.lower()
        or player_scraper.is_supported(url)
    )


def _stream_labels(results, quality_map):
    """GoldenMS/Papystreaming rows + the probed resolution/bitrate badge.

    Put the analysed quality FIRST once available: rows are truncated to the
    terminal width, and the old "source - Multi (DASH) — 1080p…" layout could
    hide the very numbers the analysis was run for.
    """
    labels = []
    for r in results:
        q = quality_map.get(r.get("url", ""), "")
        if q and q not in ("✓", "✗"):
            label = f"{r['source']}  —  {q} ({r['type']})"
        else:
            label = f"{r['source']} - {r['quality']} ({r['type']})"
        labels.append(label)
    return labels


def handle_goldenms():
    """Main entry point for the GoldenMS provider (Movies & Series).

    Back stack : mode ← type ; search ← results ; seasons ← results ;
    episodes ← seasons ; stream ← episodes (one level per Esc)."""
    while True:  # ── Type level ──
        c_idx = select_from_list(
            [t("Movie"), t("Series"), t("← Back")],
            t("Select Type:"),
            header=f"{icon('star')} GoldenMS (Movies & Series)",
        )
        if c_idx == 2:
            return
        _goldenms_type_flow(is_movie=(c_idx == 0))


def _goldenms_type_flow(is_movie: bool):
    """Mode → search → results, with state kept (Back = one level)."""
    last_query = ""
    while True:  # ── Mode level ──
        mode = select_from_list(
            [f"{icon('new')} {t('Latest uploads')}",
             f"{icon('search')} {t('Search by title')}", t("← Back")],
            f"{icon('star')} GoldenMS (Movies & Series)",
        )
        if mode == 2:
            return  # → type menu
        from_latest = (mode == 0)

        while True:  # ── Search level (single pass in latest mode) ──
            if from_latest:
                title = ""
            else:
                title = get_user_input(
                    t("Enter Movie title (blank = latest)") if is_movie
                    else t("Enter Series title (blank = latest)"),
                    default=last_query or None,
                    header=f"{icon('star')} GoldenMS (Movies & Series)",
                    history=tracker.get_search_history(),
                    cancel_value=None,  # Esc = back ; blank still means "latest"
                )
                if title is None or (title and title.lower() == "exit"):
                    break  # → mode menu
                if title:
                    last_query = title
                    tracker.add_search_query(title)

            if not title:
                print_info(f"{t('Loading latest movies…')}")
                metas = top_catalog(is_movie)
            else:
                print_info(f"{t('Searching Cinemeta for')} '{title}'...")
                metas = search_cinemeta(title, is_movie)

            if not metas:
                print_warning(t("No results found."))
                pause()
                if from_latest:
                    break  # → mode menu
                continue  # → search input again

            _goldenms_results_flow(metas, is_movie, title)
            # Back at the results list → search input (search) / mode (latest).
            if from_latest:
                break


def _goldenms_results_flow(metas: list, is_movie: bool, title: str):
    """Match list → details → movie stream / series seasons. Back = one level."""
    def _meta_lines(m):
        out = []
        if m.get("releaseInfo"):
            out.append(str(m["releaseInfo"]))
        if m.get("imdbRating"):
            out.append(f"{icon('star')} {m['imdbRating']}")
        genres = m.get("genres") or m.get("genre") or []
        if genres:
            out.append(", ".join(genres[:3]))
        return out

    previews = [
        make_preview(
            cover=m.get("poster", ""),
            title=clean_text(m.get("name", "?")),
            lines=_meta_lines(m),
            panel_title="GoldenMS",
        )
        for m in metas
    ]
    labels = [
        f"{clean_text(m.get('name', '?'))} ({m.get('releaseInfo', '?')})"
        for m in metas
    ]

    while True:  # ── Results level ──
        selection_idx = select_with_preview(
            labels, f"{icon('tv')} {t('Select Match:')}", previews
        )
        if selection_idx >= len(metas):  # Esc / Back
            return  # → search input (search) / mode (latest)

        selected_meta = metas[selection_idx]
        media_title = selected_meta.get("name", title)
        imdb_id = selected_meta.get("id", "")

        with spinner(t("Fetching metadata…")):
            full_meta = get_cinemeta_details(imdb_id, is_movie)

        tmdb_id = full_meta.get("moviedb_id")
        if not tmdb_id:
            print_warning(t("TMDB ID not found in Cinemeta, some sources might degrade."))

        release_year = full_meta.get(
            "year", selected_meta.get("releaseInfo", "").split("-")[0]
        )
        cover = full_meta.get("poster") or selected_meta.get("poster")

        # Poster + summary at selection (Cinemeta/TMDB cover).
        from .. import terminal_image
        terminal_image.show_poster(
            cover,
            info_lines=[
                f"{release_year}" if release_year else "",
                (full_meta.get("genres") and ", ".join(full_meta["genres"][:4])) or "",
            ],
        )

        if is_movie:
            _flow_goldenms_stream(
                title=media_title, tmdb_id=tmdb_id, imdb_id=imdb_id,
                year=release_year, season=None, episode=None,
                is_movie=True, logo_url=cover,
            )
            continue  # Back at streams → results list

        _goldenms_series_flow(
            media_title, full_meta, tmdb_id, imdb_id, release_year, cover
        )
        # Back at seasons → results list.


def _goldenms_series_flow(media_title, full_meta, tmdb_id, imdb_id,
                          release_year, cover):
    """Series : seasons → episodes → streams. One level per Back."""
    videos = full_meta.get("videos", [])
    if not videos:
        # No episode list from Cinemeta → manual entry, then play.
        season_str = get_user_input(t("Enter season number"), default="1")
        season = int(season_str) if season_str.isdigit() else 1
        ep_str = get_user_input(t("Enter episode number"), default="1")
        episode = int(ep_str) if ep_str.isdigit() else 1
        _flow_goldenms_stream(
            title=media_title, tmdb_id=tmdb_id, imdb_id=imdb_id,
            year=release_year, season=season, episode=episode,
            is_movie=False, logo_url=cover,
        )
        return

    season_map: dict = {}
    for video in videos:
        s = video.get("season", 0)
        ep = video.get("episode", 0)
        name = video.get("name", f"Episode {ep}")
        season_map.setdefault(s, []).append((ep, name))

    sorted_seasons = sorted(season_map.keys())

    while True:  # ── Season level ──
        season_options = (
            [f"{t('Season')} {s} · {len(season_map[s])} {t('ep')}"
             for s in sorted_seasons]
            + [t("Manual Input"), t("← Back")]
        )
        s_idx = select_from_list(
            season_options, f"{icon('tv')} {t('Select Season:')}",
            clear_on_back=False, inline=True,
        )
        if s_idx == len(sorted_seasons) + 1:
            return  # → results list
        if s_idx == len(sorted_seasons):  # Manual input
            season_str = get_user_input(t("Enter season number"), default="1")
            season = int(season_str) if season_str.isdigit() else 1
            ep_str = get_user_input(t("Enter episode number"), default="1")
            episode = int(ep_str) if ep_str.isdigit() else 1
            _flow_goldenms_stream(
                title=media_title, tmdb_id=tmdb_id, imdb_id=imdb_id,
                year=release_year, season=season, episode=episode,
                is_movie=False, logo_url=cover,
            )
            continue  # → season menu again

        season = sorted_seasons[s_idx]
        episodes_list = sorted(season_map[season], key=lambda x: x[0])

        while True:  # ── Episode level ──
            ep_options = [f"E{ep[0]:02d} - {ep[1]}" for ep in episodes_list] + [
                t("Manual Input"),
                t("← Back"),
            ]
            ep_idx = select_from_list(
                ep_options, f"{t('Select Episode')} ({t('Season')} {season}) :",
                clear_on_back=False, inline=True,
            )
            if ep_idx == len(episodes_list) + 1:
                break  # → season menu
            if ep_idx == len(episodes_list):
                ep_str = get_user_input(t("Enter episode number"), default="1")
                episode = int(ep_str) if ep_str.isdigit() else 1
            else:
                episode = episodes_list[ep_idx][0]
            _flow_goldenms_stream(
                title=media_title, tmdb_id=tmdb_id, imdb_id=imdb_id,
                year=release_year, season=season, episode=episode,
                is_movie=False, logo_url=cover,
            )
            # Back at the stream menu → episode menu again.


def _flow_goldenms_stream(
    title, tmdb_id, imdb_id, year, season, episode, is_movie, logo_url
):
    with spinner(t("Searching for streams… (this may take a moment)")):
        results = goldenms_extractor.extract(
            title=title,
            tmdb_id=tmdb_id,
            imdb_id=imdb_id,
            year=year if is_movie else None,
            season=season,
            episode=episode,
        )

    valid_results = [r for r in results if _is_valid(r)]

    if not valid_results:
        print_warning(t("No supported streams found."))
        pause()
        return

    if len(valid_results) < len(results):
        skipped = len(results) - len(valid_results)
        print_info(f"[dim]{t('Skipped')} {skipped} {t('unsupported stream(s).')}[/dim]")

    quality_map = (
        analyze_stream_choices(valid_results)
        if tracker.get_analyze_players() else {}
    )
    valid_results = hide_dead_streams(valid_results, quality_map)
    stream_labels = _stream_labels(valid_results, quality_map)
    choice_idx = select_from_list(
        stream_labels + [t("← Back")],
        f"{icon('tv')} {t('Select Stream:')}",
        clear_on_back=False, inline=True,
    )

    if choice_idx == len(valid_results):
        return

    selection = valid_results[choice_idx]

    # Subtitles logic
    subtitle_url = None
    # Subtitles follow the chosen content language (English → English subs).
    user_lang = tracker.get_anime_language() or tracker.get_language() or "en"
    lang_name = get_language_label(user_lang)

    want_subs = select_from_list(
        [t("Yes"), t("No")], f"{t('Search subtitles in')} {lang_name} ?",
        clear_on_back=False, inline=True,
    )
    if want_subs == 0:
        current_imdb_id = imdb_id
        if not current_imdb_id:
            current_imdb_id = get_user_input(
                t("Enter IMDB ID (e.g. tt0388629, leave blank to skip subtitles)")
            )
        if current_imdb_id:
            sub_season = season if not is_movie else None
            sub_ep = episode if not is_movie else None

            print_info(f"{t('Searching for')} {lang_name} {t('subtitles...')}")
            subs = subtitle_extractor.search(
                imdb_id=current_imdb_id,
                season=sub_season,
                episode=sub_ep,
                lang_filter=user_lang,
            )

            if subs:
                sub_opts = [
                    f"{s['source']} - {s.get('lang', lang_name)}" for s in subs
                ] + [t("Skip Subtitles")]
                sub_choice = select_from_list(
                    sub_opts, t("Select Subtitle:"),
                    clear_on_back=False, inline=True,
                )
                if sub_choice < len(subs):
                    subtitle_url = subs[sub_choice]["url"]
                    print_info(f"{t('Selected subtitle:')} {mask_url(subtitle_url)}")
            else:
                print_warning(f"{t('No')} {lang_name} {t('subtitles found.')}")
                pause()

    final_url = selection["url"]
    type_ = selection["type"].upper()

    is_dash = type_ == "DASH" or ".mpd" in final_url.lower()
    is_direct = (
        is_dash
        or ".m3u8" in final_url.lower()
        or ".mp4" in final_url.lower()
        or type_ == "MP4"
        or type_ == "M3U8"
    )

    # Player Support
    if player_scraper.is_supported(final_url) and not is_direct:
        print_info(f"{t('Resolving player link:')} [cyan]{mask_url(final_url)}[/cyan]")
        try:
            resolved_url = player_scraper.get_hls_link(final_url)
            if resolved_url:
                final_url = resolved_url
                print_info(f"{t('Resolved to:')} [cyan]{mask_url(final_url)}[/cyan]")
            else:
                print_warning(t("Failed to extract raw stream from player."))
                if select_from_list(
                    [t("Try to play anyway"), t("Cancel")], t("Action:"),
                    clear_on_back=False, inline=True,
                ) == 1:
                    return
        except Exception as e:
            print_warning(f"{t('Error resolving player:')} {e}")

    # Display Title
    if is_movie:
        display_title = f"{title} ({t('Movie')})"
    elif season is None or episode is None:
        # EZTV releases can carry no season/episode (0/absent); formatting
        # None as :02d raised TypeError and killed the source on Stream.
        display_title = title
    else:
        display_title = f"{title} - S{season:02d}E{episode:02d}"

    print_info(f"{t('Starting playback:')} [cyan]{display_title}[/cyan]")

    headers = {
        "User-Agent": "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/120.0.0.0 Safari/537.36",
    }

    # The scraper already attaches the right Referer/Origin per source
    # (videasy → cineby.gd, hexa → hexa.su, …). Propagate them so the CDN
    # doesn't return 502.
    if isinstance(selection.get("headers"), dict):
        for k, v in selection["headers"].items():
            if v:
                headers[k] = v

    # Belt-and-braces : vidlink streams sometimes lose their headers if
    # the scraper builder changes.
    if "vidlink" in selection["source"].lower():
        headers.setdefault("Referer", f"{goldenms_extractor.vidlink_api}/")
        headers.setdefault("Origin", f"{goldenms_extractor.vidlink_api}/")

    # Videasy default — same fallback if for any reason the source dict
    # didn't carry one.
    if "videasy" in selection["source"].lower():
        headers.setdefault("Referer", goldenms_extractor.videasy_referer + "/")
        headers.setdefault("Origin", goldenms_extractor.videasy_referer)

    if not is_movie and season and episode:
        prepare_playback("GoldenMS", title, f"Season {season}",
                         f"Episode {episode}", has_next=True)
    success = play_video(
        final_url,
        headers=headers,
        title=display_title,
        subtitle_url=subtitle_url,
        is_direct=is_direct,
        is_dash=is_dash,
    )

    if success:
        # History
        tracker.save_progress(
            provider="GoldenMS",
            series_title=title,
            season_title="Movie" if is_movie else f"Season {season}",
            episode_title="Movie" if is_movie else f"Episode {episode}",
            series_url=f"tmdb:{tmdb_id}|imdb:{imdb_id}",
            season_url="",
            episode_url="",  # re-search on resume
            logo_url=logo_url,
        )
        print_success(t("Local progress saved."))

        if not is_movie:
            if next_episode_asked() or (
                select_from_list(
                    [t("Yes"), t("No")],
                    f"{t('Play Next Episode')} ({t('Episode')} {episode + 1}) ?",
                    clear_on_back=False, inline=True,
                )
                == 0
            ):
                _flow_goldenms_stream(
                    title=title,
                    tmdb_id=tmdb_id,
                    imdb_id=imdb_id,
                    year=year,
                    season=season,
                    episode=episode + 1,
                    is_movie=False,
                    logo_url=logo_url,
                )
    else:
        print_warning(t("Playback failed or was cancelled."))
        pause()


def resume_goldenms(data):
    """Resume GoldenMS playback from history."""
    title = data["series_title"]
    is_movie = data.get("season_title") == "Movie"

    season_str = data.get("season_title", "").replace("Season ", "")
    season = int(season_str) if season_str.isdigit() else 1

    episode_str = data.get("episode_title", "").replace("Episode ", "")
    episode = int(episode_str) if episode_str.isdigit() else 1

    tmdb_id = None
    imdb_id = None
    series_url = data.get("series_url", "")
    if "tmdb:" in series_url or re.match(r"^\d+", series_url):
        match = re.search(r"(?:tmdb:)?(\d+)", series_url)
        if match:
            tmdb_id = int(match.group(1))
    if "imdb:" in series_url:
        match = re.search(r"(?:imdb:)?(tt\d+)", series_url)
        if match:
            imdb_id = match.group(1)

    if is_movie:
        display_title = f"{title} ({t('Movie')})"
        options = [f"▶ {t('Watch again')}", t("← Cancel")]
    else:
        display_title = f"{title} - S{season:02d}E{episode:02d}"
        options = [
            f"{icon('play')} {t('Continue')} ({t('Episode')} {episode + 1})",
            f"{icon('repeat')} {t('Watch again')} ({t('Episode')} {episode})",
            t("← Cancel"),
        ]

    print_info(f"{t('Found progress:')} [cyan]{display_title}[/cyan]")
    choice_idx = select_from_list(
        options, t("What would you like to do?"),
        clear_on_back=False, inline=True,
    )

    if choice_idx == len(options) - 1:
        return

    if not is_movie and choice_idx == 0:
        episode += 1

    _flow_goldenms_stream(
        title=title,
        tmdb_id=tmdb_id,
        imdb_id=imdb_id,
        year=None,  # Not critical for resume if we have tmdb_id
        season=season,
        episode=episode,
        is_movie=is_movie,
        logo_url=data.get("logo_url"),
    )
