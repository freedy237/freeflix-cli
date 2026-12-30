from __future__ import annotations

import time
from types import SimpleNamespace

from ..cli_utils import (
    confirm_or_timeout,
    console,
    select_from_list,
    print_info,
    print_warning,
    print_error,
    print_success,
    spinner,
)
from ..player_manager import (
    download_needs_relay,
    last_playback_finished_naturally,
    next_episode_asked,
    prepare_playback,
    stream_was_dead,
    play_video, analyze_stream_quality, format_quality_label,
    estimate_episode_seconds, clean_season_title, clean_episode_title,
    is_likely_ad_placeholder,
)
from ..clipboard import copy_text
from ..tracker import tracker
from ..scraping import player
from ..scraping.utils import ANIME_SAMA_SIGNED_SENTINEL
from ..i18n import t
from ..icons import icon


def _is_signed_slot(p) -> bool:
    """True for a player row whose URL is minted on demand (Anime-Sama)."""
    return getattr(p, "url", "") == ANIME_SAMA_SIGNED_SENTINEL


def _slot_headers(p, headers) -> dict:
    """Headers carrying the signed slot, so the resolver can mint the URL."""
    slot = (getattr(p, "meta", None) or {}).get("slot")
    if not slot:
        return dict(headers or {})
    out = dict(headers or {})
    out["_anime_sama_slot"] = slot
    return out


def _resolve_signed_player(p, headers):
    """Mint the real media URL for a signed slot, in place.

    Returns True when *p.url* became a real URL. Resolving here (and not in
    the shared resolve cache) matters: the cache is keyed by URL, and every
    slot shares the same placeholder, so caching one reader's link would hand
    it to all of them.
    """
    if not _is_signed_slot(p):
        return True
    try:
        real = player.get_hls_link(p.url, _slot_headers(p, headers))
    except Exception:
        real = None
    if not real:
        return False
    p.url = real
    p.meta = {**(getattr(p, "meta", None) or {}), "direct_media": True}
    return True


def _resolve_slots(players_list, headers):
    """Resolve every indirect row up front, in parallel.

    A slot only becomes a stream if the site still knows the row AND the
    extractor finds a manifest. Doing it before the menu means the list only
    offers readers that actually work — instead of rows that fail on click
    (uqload's premium page, deleted sendvid ids…). When nothing resolves the
    originals are returned so the user can retry a transient failure.
    """
    pending = [p for p in players_list if _is_signed_slot(p)]
    if not pending:
        return players_list, 0
    from concurrent.futures import ThreadPoolExecutor

    with ThreadPoolExecutor(max_workers=min(4, len(pending))) as pool:
        results = list(pool.map(
            lambda p: (p, _resolve_signed_player(p, headers)), pending))
    resolved = [p for p, ok in results if ok]
    if not resolved:
        return players_list, 0
    keep = {id(p) for p in resolved}
    ordered = [p for p in players_list
               if not _is_signed_slot(p) or id(p) in keep]
    return ordered, len(resolved)


def _search_subtitle(series_title, season_title, episode_title):
    """
    Offer + fetch an external subtitle for any source (parity with
    GoldenAnime, which had this exclusively). Resolves an IMDb id via
    Cinemeta, searches the subtitle extractor, lets the user pick.
    Returns a subtitle URL or None.
    """
    import urllib.parse as _up
    from curl_cffi import requests as _rq
    from ..scraping.subtitles import subtitle_extractor

    lang = tracker.get_anime_language() or tracker.get_language() or "en"
    if select_from_list(
        [t("Yes"), t("No")], t("Search for subtitles?"),
        clear_on_back=False, inline=True,
    ) != 0:
        return None

    from ..skip import (
        _plain, episode_number, season_number, without_season,
    )

    # "From - Saison 1" is listed as "From".
    wanted = without_season(series_title)
    film = (season_title or "").strip().lower() in ("movie", "film")
    imdb_id, is_movie = None, False
    try:
        for typ in ("movie", "series") if film else ("series", "movie"):
            u = (f"https://v3-cinemeta.strem.io/catalog/{typ}/top/"
                 f"search={_up.quote(wanted)}.json")
            metas = _rq.get(u, timeout=6, impersonate="chrome").json().get("metas", [])
            metas = [m for m in metas if m.get("imdb_id")]
            # The very title first: the site also gives those that look like it.
            metas.sort(key=lambda m: _plain(m.get("name") or "") != _plain(wanted))
            if metas:
                imdb_id, is_movie = metas[0]["imdb_id"], (typ == "movie")
                break
    except Exception:
        imdb_id = None

    if not imdb_id:
        print_warning(t("Could not find subtitles for this title."))
        return None

    season = episode = None
    if not is_movie:
        # "Top 10 Ep 5" is the 5th, and so is "Episode 5 - Les 3 frères".
        episode = episode_number(episode_title or "") or 1
        season = (season_number(season_title or "")
                  or season_number(series_title or "") or 1)

    try:
        with spinner(t("Searching for subtitles…")):
            subs = subtitle_extractor.search(
                imdb_id=imdb_id, season=season, episode=episode, lang_filter=lang
            )
    except Exception:
        subs = None

    if not subs:
        print_warning(t("No subtitles found."))
        return None

    subs = [s for s in (subs or []) if isinstance(s, dict) and s.get("url")]
    if not subs:
        print_warning(t("No subtitles found."))
        return None
    choices = [f"{s.get('source', '?')} - {s.get('lang', lang)}" for s in subs[:6]] + [t("None")]
    idx = select_from_list(
        choices, f"{icon('subtitle')} {t('Select Subtitle:')}",
        clear_on_back=False, inline=True,
    )
    if idx < len(subs[:6]):
        print_info(f"{t('Selected subtitle from:')} {subs[idx].get('source', '?')}")
        return subs[idx]["url"]
    return None


def _plays(info) -> bool:
    """The analysis saw a real video."""
    return bool((info or {}).get("ok")) and not is_likely_ad_placeholder(info)


def quality_suffix(label: str, info: dict = None) -> str:
    """Suffix for a menu row when the probe found real resolution/bitrate.

    ``✓`` means "resolved but no resolution/bitrate", ``✗`` means "failed";
    neither adds useful information to the row, so both are skipped.
    """
    if not label or label in ("✓", "✗", "🔒"):
        return ""
    from ..player_manager import is_likely_ad_placeholder
    if is_likely_ad_placeholder(info):
        return f"  —  ⚠ {info.get('duration')}s"
    return f"  —  {label}"


# A slow host keeps everybody waiting only while nothing plays yet.
ENOUGH = 25.0


def _as_found(futures, budget: float, good, enough: float = ENOUGH):
    """The futures in the order they finish, for *budget* seconds at most.

    Once one of them is *good*, the others have *enough* seconds in all: the
    viewer has something to choose, and a host that hangs must not hold the
    menu for the whole budget.
    """
    from concurrent.futures import FIRST_COMPLETED, wait

    start, left, found = time.monotonic(), set(futures), False
    while left:
        limit = min(budget, enough) if found else budget
        remaining = limit - (time.monotonic() - start)
        if remaining <= 0:
            return
        done, left = wait(left, timeout=remaining, return_when=FIRST_COMPLETED)
        for future in done:
            if not found and future.exception() is None:
                found = bool(good(future.result()))
            yield future


def analyze_stream_choices(streams, budget: int = 55, timeout: int = 30) -> dict:
    """Probe every stream dict's URL in parallel and return ``{url: label}``.

    Used by the providers that build their own stream menu (HiAnime, GoldenMS)
    instead of going through ``play_episode_flow``. The caller decides whether
    analysis is enabled (``tracker.get_analyze_players()``).

    Generous budget: throttled direct MP4s can take 15–20 s to expose their
    moov atom; cutting them at 5–6 s left players without any quality/bitrate.
    """
    if not streams:
        return {}
    from concurrent.futures import ThreadPoolExecutor

    ex = ThreadPoolExecutor(max_workers=min(16, max(1, len(streams))))
    futs = {
        ex.submit(
            analyze_stream_quality, s["url"], s.get("headers") or {}, timeout
        ): s["url"]
        for s in streams if s.get("url")
    }
    if not futs:
        ex.shutdown(wait=False)
        return {}
    out = {}
    with spinner(t("Analyzing streams (resolutions, bitrate)…")):
        for fut in _as_found(futs, budget, _plays):
            url = futs[fut]
            try:
                out[url] = format_quality_label(fut.result())
            except Exception:
                out[url] = "✗"
    ex.shutdown(wait=False)
    return out


def hide_dead_streams(streams: list, quality_map: dict) -> list:
    """The streams the analysis saw working, in their order.

    A row marked "✗" (deleted file, dead host), one that is blocked, one that
    only gives a short ad and one still silent when the budget ran out can never play. All of them
    are kept when none works: the connection may be the culprit.
    """
    def works(stream) -> bool:
        label = quality_map.get(stream.get("url")) or "✗"
        return not label.startswith(("✗", "⚠", "🔒"))

    if not quality_map:  # analysis switched off
        return streams
    alive = [stream for stream in streams if works(stream)]
    if not alive:
        print_warning(t("No player could be verified — trying anyway."))
    return alive or streams


def _player_label(name: str, host: str, quality: str) -> str:
    """Player-menu label with language + quality badges, e.g.
    ``premium : sibnet  —  1080p  [VF]``."""
    low = name.lower()
    tags = []
    if "vostfr" in low:
        tags.append("VOSTFR")
    elif "vfq" in low:
        tags.append("VFQ")
    elif "vff" in low or low.endswith(" vf") or low == "vf":
        tags.append("VF")
    elif low.endswith(" vo") or low == "vo":
        tags.append("VO")
    label = f"{name} : {host}" if host else name
    if quality and quality != "✗":
        label += f"  —  {quality}"
    if tags:
        label += "  " + " ".join(f"[{x}]" for x in tags)
    return label


def _resolve_stream_url(p, headers) -> str:
    """The direct stream URL behind a player row ('' when it cannot be
    resolved). Same resolution as playback: an already-minted slot is used
    as is, anything else goes through the shared resolver (and its cache)."""
    if (getattr(p, "meta", None) or {}).get("direct_media"):
        return p.url
    from ..player_manager import _cached_resolve

    url = p.url
    if isinstance(getattr(player, "new_url", None), dict):
        for old, new in player.new_url.items():
            url = url.replace(old, new)
    stream = _cached_resolve(url, headers or {})
    if stream and stream.startswith("/"):
        stream = ("https://" + url.removeprefix("https://")
                  .removeprefix("http://").split("/")[0] + stream)
    return stream or ""


def _copy_player_url(players: list, headers: dict, labels: list) -> None:
    """Pick a player and put its stream URL on the clipboard (one level below
    the player menu). Falls back to the player page when the stream cannot be
    resolved, and to printing the URL when no clipboard tool exists. Only the
    URL is copied, not the HTTP headers FreeFlix sends with it."""
    from rich.markup import escape

    options = list(labels) + [t("← Back")]
    idx = select_from_list(
        options, f"{icon('copy')} {t('Copy which stream URL?')}", inline=True)
    if idx < 0 or idx >= len(players):
        return
    chosen = players[idx]
    stream = ""
    with spinner(t("Resolving the stream link…")):
        # A signed slot has no URL until the site mints one.
        if _is_signed_slot(chosen) and not _resolve_signed_player(chosen, headers):
            print_error(t("This player could not be opened by the site."))
            return
        try:
            stream = _resolve_stream_url(chosen, headers)
        except Exception:
            stream = ""
    if stream:
        text, said = stream, t("Stream URL copied:")
    else:
        text, said = chosen.url, t("Player page URL copied (stream not resolved):")
    if text and copy_text(text):
        print_success(f"{said} {chosen.name}")
    else:
        print_warning(t("Could not copy automatically. Select the URL below:"))
        print_info(escape(text))


# Series -> server that really played, even as a stand-in for a dead one.
_LAST_SERVER = {}


def go_to_next(question: str) -> bool:
    """Go on with the next episode: asked in the player, or asked here."""
    if next_episode_asked():
        return True
    if last_playback_finished_naturally():
        # Watched to the end: it goes on by itself, as in the application.
        return confirm_or_timeout(question, seconds=6, default=True)
    return select_from_list(
        [t("Yes"), t("No")], question, clear_on_back=False, inline=True,
    ) == 0


def play_episode_flow(
    provider_name: str,
    series_title: str,
    season_title: str,
    episode: object,
    series_url: str,
    season_url: str,
    logo_url: str = None,
    headers: dict = None,
    anilist_callback: callable = None,
    genres=None,
    has_next: bool = False,
) -> bool:
    """
    Handle the playback flow for a single episode:
    1. Check for players.
    2. Ask user to select a player.
    3. Play the video.
    4. Save progress if successful.
    5. Call optional AniList callback if successful.

    Returns:
        bool: True if playback was successful, False otherwise (back/cancel).
    """

    # Reached from the player of the previous episode: go on with the same
    # server and quality, without a question.
    auto = next_episode_asked()
    watched_on = _LAST_SERVER.get(series_title) if auto else None
    tried = set()

    if not episode.players:
        print_warning(t("No players found for this episode."))
        return False

    player.learn_hosts(p.url for p in episode.players)
    supported_players = _dedup_players(
        [p for p in episode.players
         if player.is_supported(p.url)
         # The catalogue itself flags rows it knows are deleted; offering
         # them only leads to "this player could not be opened".
         and not (getattr(p, "meta", None) or {}).get("dead")]
    )
    # Hosts known dead upstream never play (placeholder pages / dead CDNs):
    # hide them instead of showing a row that always fails.
    live_players = [p for p in supported_players
                    if _is_signed_slot(p)
                    or not player.is_known_offline(p.url)]
    if live_players:
        supported_players = live_players
    if not supported_players:
        print_warning(t("No supported players found."))
        return False

    # Default headers if not provided
    if headers is None:
        headers = {}

    # Indirect rows (Anime-Sama "lien:<id>" / signed slots) carry no URL until
    # the site mints one. Resolve them NOW, in parallel: the menu must only
    # offer readers that actually produced a stream, and the quality analysis
    # below needs a real URL to probe.
    if any(_is_signed_slot(p) for p in supported_players):
        with spinner(t("Checking the players…")):
            supported_players, _resolved = _resolve_slots(
                supported_players, headers)
        if not supported_players:
            print_warning(t("No supported players found."))
            return False

    # Optionally analyse every player up front : resolutions + the bitrate
    # needed for stable playback, shown next to each player. Runs in
    # parallel (thread-safe extractor) behind a spinner.
    quality_map = {}
    quality_info = {}
    if tracker.get_analyze_players():
        from concurrent.futures import ThreadPoolExecutor

        # Hard TOTAL budget : a single slow/hanging host (some embeds take
        # 25 s+) must not stall the whole menu forever. The budget is now
        # generous enough for throttled MP4s (15-20 s to read the moov atom);
        # cached analyses still return instantly. Stragglers after the budget
        # keep the static quality badge, and we DON'T wait for them on exit.
        ANALYSIS_BUDGET = 55
        ex = ThreadPoolExecutor(
            max_workers=min(16, max(1, len(supported_players)))
        )
        futs = {
            ex.submit(analyze_stream_quality, p.url, headers, 30): p
            for p in supported_players
        }
        with spinner(t("Analyzing players (resolutions, bitrate)…")):
            for fut in _as_found(futs, ANALYSIS_BUDGET, _plays):
                p = futs[fut]
                try:
                    info = fut.result()
                    quality_info[p.url] = info
                    quality_map[p.url] = format_quality_label(info)
                except Exception:
                    quality_map[p.url] = "✗"
        ex.shutdown(wait=False)

        # Drop players the analysis proved dead (unresolved) or fake (a 30 s
        # ad placeholder). The listing probe is only a cheap HEAD now, so this
        # is where fsvid/vidzy decoys and uqload ads disappear — without
        # adding 10-90 s to the series selection. If EVERY player failed, keep
        # the list and let the user retry (a transient host hiccup must not
        # hide the only source).
        if quality_info:
            verified = [
                p for p in supported_players
                # Still silent after the whole budget: as good as dead.
                if _plays(quality_info.get(p.url))
            ]
            if verified:
                supported_players = verified
            else:
                print_warning(t("No player could be verified — trying anyway."))

    # Offer external subtitles (all sources now, not just GoldenAnime).
    subtitle_url = None
    if tracker.get_subtitle_search():
        subtitle_url = _search_subtitle(
            series_title, season_title, getattr(episode, "title", "")
        )

    while True:
        # Player Selection Menu (with language/quality badges)
        player_options = []
        for p in supported_players:
            host = _player_host(p)
            player_options.append(_player_label(p.name, host, quality_map.get(p.url, "")))
        player_labels = list(player_options)
        player_options.append(f"{icon('copy')} {t('Copy a stream URL')}")
        player_options.append(t("← Back"))
        copy_idx = len(supported_players)

        # Pre-select the last server the user picked, for fewer clicks.
        last = watched_on or tracker.get_last_server()
        default_idx = next(
            (i for i, p in enumerate(supported_players) if p.name == last), 0
        )

        # Warm the likely pick's stream in the background while the user reads
        # the menu, so hitting Enter plays (near-)instantly instead of stalling
        # a few seconds on resolution. Signed slots are resolved on selection
        # instead: their URL doesn't exist yet and the shared cache is keyed by
        # the placeholder, which every reader would collide on.
        try:
            from ..player_manager import prefetch_stream
            if not _is_signed_slot(supported_players[default_idx]):
                prefetch_stream(supported_players[default_idx].url, headers)
        except Exception:
            pass

        # A dead host: the next one is tried at once, as in the application.
        relay = next((i for i, p in enumerate(supported_players)
                      if id(p) not in tried), None) if tried else None
        if auto and not tried:
            player_idx = default_idx
        elif relay is not None:
            player_idx = relay
            print_info(f"{t('This player is dead, trying the next one:')} "
                       f"{supported_players[relay].name}")
        else:
            player_idx = select_from_list(
                player_options,
                f"{icon('gamepad')} {t('Select Player:')}",
                default_index=default_idx,
                clear_on_back=False,  # Back → episode list, same series view
                inline=True,
            )

        if player_idx == copy_idx:  # Copy a stream URL, then back to this menu
            _copy_player_url(supported_players, headers, player_labels)
            continue
        if player_idx < 0 or player_idx > copy_idx:  # Back / Esc
            return False

        selected_player = supported_players[player_idx]
        if not tried:  # a stand-in is not a preference
            tracker.set_last_server(selected_player.name)

        # Signed slot → mint the real media URL now (fresh per playback).
        direct_media = bool((getattr(selected_player, "meta", None) or {})
                            .get("direct_media"))
        if _is_signed_slot(selected_player):
            with spinner(t("Resolving the stream link…")):
                resolved = _resolve_signed_player(selected_player, headers)
            if not resolved:
                print_error(t("This player could not be opened by the site."))
                print_info(t("Pick another player, or try again in a moment."))
                auto = False
                continue
            direct_media = True

        # Construct title for player window (de-duplicate season + episode)
        clean_season = clean_season_title(series_title, season_title)
        clean_episode = clean_episode_title(series_title, season_title, episode.title)
        window_title = f"{series_title} - {clean_season} - {clean_episode}"

        prepare_playback(provider_name, series_title, season_title,
                         episode.title, has_next=has_next, auto=auto)
        success = play_video(
            selected_player.url,
            headers=headers,
            title=window_title,
            subtitle_url=subtitle_url,
            is_direct=direct_media,
            relay_download=True,
        )
        if not success and download_needs_relay():
            others = [p for p in supported_players if p is not selected_player]
            if others:
                print_info(t("This player does not give the file: trying the "
                             "others…"))
                if _download_one_episode(
                        provider_name, series_title, season_title,
                        SimpleNamespace(title=episode.title, players=others,
                                        url=getattr(episode, "url", "")),
                        series_url, season_url, logo_url, headers,
                        window_title):
                    return True
            print_warning(t("No player gives this file for now. Try again "
                            "later, or in another language."))

        if success:
            _LAST_SERVER.clear()
            _LAST_SERVER[series_title] = selected_player.name
            # Mark this episode watched (✓ badge in the lists).
            import hashlib
            tracker.mark_episode_watched(
                hashlib.md5(window_title.encode("utf-8")).hexdigest()
            )
            # Save Local Progress

            tracker.save_progress(
                provider=provider_name,
                series_title=series_title,
                season_title=season_title,
                episode_title=episode.title,
                series_url=series_url,
                season_url=season_url,
                episode_url=episode.url if hasattr(episode, "url") else "",
                logo_url=logo_url,
            )

            # Stats event (episodes/day, by provider, by genre)
            try:
                tracker.record_watch(provider_name, series_title, genres)
            except Exception:
                pass

            # AniList Hook
            if anilist_callback:
                anilist_callback()

            return True
        else:
            # Playback failed
            if stream_was_dead():
                tried.add(id(selected_player))
                if len(tried) < len(supported_players):
                    continue
            tried.clear()
            auto = False
            retry = select_from_list(
                [t("Try another server/player"), t("← Back to main menu")],
                t("What would you like to do?"),
                inline=True,
            )
            if retry == 1:  # Back
                return False
            # Loop continues to select list


def _dedup_players(players_list):
    """Drop duplicate players. Order preserved.

    Two flavours, both common in the wild:
      * exact same URL (Anime-Sama lists ansembed as Lecteur 1 AND 2);
      * same HOST and same full label listed twice with different URLs
        (a mirror pair pointing at the same embed).

    The label is compared WITHOUT stripping the language suffix: "voe vostfr"
    and "voe vff" are different tracks and must both stay selectable, even
    when they share a host.
    """
    seen_urls = set()
    seen_hosts = set()
    out = []
    for p in players_list:
        url = getattr(p, "url", "") or ""
        meta = getattr(p, "meta", None) or {}
        # Every indirect (signed / lien:) row shares the same placeholder URL,
        # so keying on the URL alone collapsed a whole episode to "Lecteur 1".
        # The slot identity is what makes them distinct.
        if url == ANIME_SAMA_SIGNED_SENTINEL:
            slot = meta.get("slot") or {}
            ident = ("slot", slot.get("ep"), slot.get("lecteur"),
                     slot.get("lien_id"))
        else:
            ident = ("url", url)
        if ident in seen_urls:
            continue
        seen_urls.add(ident)
        if url == ANIME_SAMA_SIGNED_SENTINEL:
            out.append(p)          # host dedupe is meaningless without a host
            continue
        host_key = ((getattr(p, "name", "") or "").strip().lower(), _url_host(url))
        if host_key[1] and host_key in seen_hosts:
            continue
        seen_hosts.add(host_key)
        out.append(p)
    return out


def _url_host(url: str) -> str:
    try:
        from urllib.parse import urlparse
        return (urlparse(url).hostname or "").lower()
    except Exception:
        return ""


def _player_host(p) -> str:
    """Short host badge for a row (works for indirect rows without a URL)."""
    host = _url_host(getattr(p, "url", "") or "")
    if not host:
        host = str((getattr(p, "meta", None) or {}).get("host") or "").lower()
    if not host:
        return ""
    return host.split(".")[-2] if "." in host else host


#: Quality picked for the batch about to start. The one of the settings used to
#: be overwritten, and every later download kept it.
_BATCH_QUALITY: list = []


def _pick_player_for_batch(
    episodes: list,
    headers: dict,
) -> str | None:
    """
    Analyze the first episode's players, probe qualities, and let the user
    pick which one to use for the entire batch. Returns the chosen player
    *name* (e.g. ``"vidmoly"``) or ``None`` if the user backs out.

    Qualities are ALWAYS analysed (ignoring ``tracker.get_analyze_players()``)
    so the user can make an informed choice when a host serves multiple
    resolutions.
    """
    if not episodes or not getattr(episodes[0], "players", None):
        return None
    supported = _dedup_players(
        [p for p in episodes[0].players if player.is_supported(p.url)]
    )
    if not supported:
        return None
    # Indirect rows must be materialised before they can be probed.
    if any(_is_signed_slot(p) for p in supported):
        with spinner(t("Checking the players…")):
            supported, _resolved = _resolve_slots(supported, headers)
        if not supported:
            return None

    # ── Analyse every supported player's qualities (always) ──────
    from concurrent.futures import ThreadPoolExecutor
    ANALYSIS_BUDGET = 60  # resolve + throttled ffprobe (sendvid ≈ 15-25 s) + margin
    infos: dict[str, dict] = {}
    ex = ThreadPoolExecutor(max_workers=min(16, max(1, len(supported))))
    futs = {
        ex.submit(analyze_stream_quality, p.url, headers, 25): p
        for p in supported
    }
    with spinner(t("Analyzing available qualities…")):
        for fut in _as_found(futs, ANALYSIS_BUDGET, _plays):
            p = futs[fut]
            try:
                infos[p.url] = fut.result()
            except Exception:
                infos[p.url] = None
    ex.shutdown(wait=False)

    # Aggregate distinct RESOLUTIONS across all players (the user picks a
    # quality, not a host) : per height keep the best bitrate + one player that
    # serves it (and its analysis, to estimate the episode duration once).
    by_height: dict[int, dict] = {}
    for p in supported:
        info = infos.get(p.url)
        if not info or not info.get("ok"):
            continue
        for q in info.get("qualities") or []:
            h, mbps = q.get("height"), q.get("mbps") or 0
            if h and (h not in by_height or mbps > by_height[h]["mbps"]):
                by_height[h] = {"mbps": mbps, "player": p.name, "info": info}

    if not by_height:
        # No readable resolution → just use the first working player.
        for p in supported:
            if infos.get(p.url) and infos[p.url].get("ok"):
                return p.name
        return supported[0].name

    heights = sorted(by_height, reverse=True)

    # One duration probe (EXTINF sum) → approximate size per episode. The total
    # is identical for every variant, so any height's analysis works.
    with spinner(t("Estimating episode size…")):
        seconds = estimate_episode_seconds(by_height[heights[0]]["info"])

    def _size_label(mbps: float) -> str:
        if not (mbps and seconds):
            return f"~{mbps:.1f} Mbps" if mbps else ""
        mb = mbps / 8 * seconds  # mbps = megabits/s → MB = mbps/8 × seconds
        return f"~{mb / 1024:.1f} GB/ep" if mb >= 1024 else f"~{mb:.0f} MB/ep"

    # Single resolution → nothing to choose, download straight away.
    if len(heights) == 1:
        _BATCH_QUALITY[:] = [heights[0]]
        return by_height[heights[0]]["player"]

    opts = []
    for h in heights:
        size = _size_label(by_height[h]["mbps"])
        opts.append(f"{h}p" + (f"  —  {size}" if size else ""))
    opts.append(t("← Back"))

    idx = select_from_list(
        opts, f"{icon('download')} {t('Select quality for batch download:')}",
        clear_on_back=False, inline=True,
    )
    if idx >= len(heights):
        return None

    h = heights[idx]
    _BATCH_QUALITY[:] = [h]   # download loop applies bv*[height<=N]
    return by_height[h]["player"]


def _download_one_episode(
    provider_name: str,
    series_title: str,
    season_title: str,
    episode,
    series_url: str,
    season_url: str,
    logo_url: str,
    headers: dict,
    label: str,
    preferred_player: str = None,
    _with_ui: bool = True,
    batch_view=None,
    file_title: str = None,
    subfolder: str = None,
) -> bool:
    """Worker: download a single episode, trying each supported player URL."""
    if not getattr(episode, "players", None):
        print_warning(f"{label} — {t('no players, skipping.')}")
        return False

    supported_players = _dedup_players(
        [p for p in episode.players if player.is_supported(p.url)]
    )
    if not supported_players:
        print_warning(f"{label} — {t('no supported players, skipping.')}")
        return False

    # Move the preferred player to the front so it is tried first. The
    # comparison ignores case/spaces because names vary per episode
    # ("Premium" vs "premium").
    #
    # Vidzy's embed gate takes 40-90 s to resolve (measured on French-Stream,
    # 2026-12). When a batch falls back after a dead premium row, waiting on it
    # first froze the whole batch. Keep it as the LAST fallback; a preferred
    # vidzy (chosen by the quality analysis) still stays first.
    want = str(preferred_player or "").strip().lower()
    head = [p for p in supported_players
            if want and str(getattr(p, "name", "")).strip().lower() == want]
    tail = [p for p in supported_players
            if not any(p is chosen for chosen in head)]

    def _slow(p) -> bool:
        # Vidzy's gate: 40-90 s. kokoflix's voe mirrors (rosewood/osaka):
        # 58-85 s timeout. Both stay offered, but never before a fast host.
        url = getattr(p, "url", "") or ""
        return ("vidzy" in (_url_host(url) or "")
                or "rosewood_go" in url or "osaka_go" in url)

    tail.sort(key=_slow)
    supported_players = head + tail

    print_info(f"{icon('download')} {label} — {t('starting download')}")

    for sp in supported_players:
        # After Esc Esc, stop immediately instead of resolving/downloading the
        # remaining players in a thread the user thinks is cancelled.
        if batch_view is not None and batch_view.is_cancelled():
            return False
        direct_media = bool((getattr(sp, "meta", None) or {})
                            .get("direct_media"))
        if _is_signed_slot(sp):
            # Each episode has its own signed slot: mint it right before use.
            if not _resolve_signed_player(sp, headers):
                continue
            direct_media = True
        ok = play_video(
            sp.url,
            headers=headers,
            title=file_title or label,
            force_player="download",
            _with_ui=_with_ui,
            batch_view=batch_view,
            subfolder=subfolder,
            batch_label=label,
            is_direct=direct_media,
        )
        if ok:
            tracker.save_progress(
                provider=provider_name,
                series_title=series_title,
                season_title=season_title,
                episode_title=episode.title,
                series_url=series_url,
                season_url=season_url,
                episode_url=episode.url if hasattr(episode, "url") else "",
                logo_url=logo_url,
            )
            print_success(f"✓ {label} {t('done')}")
            return True
        if batch_view is not None and batch_view.is_cancelled():
            return False
        print_warning(f"   {t('server')} {sp.name} {t('failed, trying next…')}")

    # Last resort: uqload/fsvid CDNs often reset a burst of parallel
    # fragments, which made every episode after the first two fail instantly
    # in a batch. Retry ONE fragment at a time (slow but reliable) on the
    # same server we just tried.
    from ..player_manager import _retry_hls_sequential, _ytdlp_meta
    want = str(file_title or label).strip().lower()
    keys = [k for k in list(_ytdlp_meta.keys())
            if str(_ytdlp_meta[k].get("title", "")).strip().lower() == want]
    if keys:
        print_info(f"{label} — {t('sequential retry (1 fragment at a time)…')}")
        if batch_view is not None:
            try:
                batch_view.stage(label, t('sequential retry'))
            except Exception:
                pass
        def _cb(n, _label=label):
            # A silent UI for minutes looks like a hang: show which sequential
            # attempt is running (real progress arrives via _seq_cb).
            if batch_view is not None:
                try:
                    batch_view.stage(
                        _label, f"{t('sequential retry')} {n + 1}/3")
                except Exception:
                    pass

        def _seq_cb(_title, info, _label=label):
            # Report through the SHARED BatchView: never let this worker open
            # its own rich Live (two full-screen Lives = frozen/corrupt view).
            if batch_view is not None:
                try:
                    batch_view.update(_label, info)
                except Exception:
                    pass

        for key in keys:
            if batch_view is not None and batch_view.is_cancelled():
                return False
            if _retry_hls_sequential(
                key, progress_cb=_cb,
                cancel_check=batch_view.is_cancelled if batch_view else None,
                batch_callback=_seq_cb if batch_view is not None else None,
            ):
                tracker.save_progress(
                    provider=provider_name,
                    series_title=series_title,
                    season_title=season_title,
                    episode_title=episode.title,
                    series_url=series_url,
                    season_url=season_url,
                    episode_url=episode.url if hasattr(episode, "url") else "",
                    logo_url=logo_url,
                )
                print_success(f"✓ {label} {t('done')}")
                return True

    print_error(f"✗ {label} {t('all servers failed')}")
    return False


def _batch_worker(
    provider_name, series_title, season_title, episode,
    series_url, season_url, logo_url, headers, label, preferred_player,
    batch_view=None, file_title=None, subfolder=None,
) -> bool:
    """Download one episode in batch mode.

    ``print_info`` / ``print_warning`` / … calls inside the worker are silenced
    so they don't clobber the shared ``Live`` display.  Progress is reported via
    ``batch_view`` instead.
    """
    from ..cli_utils import _suppress_print
    _suppress_print.active = True
    ok = False
    try:
        ok = _download_one_episode(
            provider_name, series_title, season_title, episode,
            series_url, season_url, logo_url, headers, label,
            preferred_player, _with_ui=True, batch_view=batch_view,
            file_title=file_title, subfolder=subfolder,
        )
        return ok
    finally:
        _suppress_print.active = False
        if batch_view:
            batch_view.mark_done(label, ok)


def download_episodes_batch(
    provider_name: str,
    series_title: str,
    season_title: str,
    episodes: list,
    series_url: str,
    season_url: str,
    logo_url: str = None,
    headers: dict = None,
    preferred_player: str = None,
) -> dict:
    """
    Download every episode in `episodes` non-interactively.
    Honors tracker.get_parallel_downloads() : N workers in parallel.
    Returns {episode_title: bool} indicating per-episode success.
    """
    if headers is None:
        headers = {}
    quality = _BATCH_QUALITY.pop() if _BATCH_QUALITY else None

    from ..progress import BatchView
    from rich.live import Live as _Live
    from rich.align import Align
    from rich.console import Group
    from rich.text import Text
    from ..themes import color
    from ..cli_utils import select_multiple
    from ..player_manager import (
        download_subfolder, clean_episode_title, is_already_downloaded,
        is_download_usable,
    )

    # One folder per season + clean per-episode filenames. `download_subfolder`
    # never duplicates the series name (French-Stream passes the season page
    # title as BOTH names: "FROM - Saison 1 - FROM - Saison 1" before).
    subfolder = download_subfolder(series_title, season_title)
    file_titles = [
        clean_episode_title(series_title, season_title, ep.title) or ep.title
        for ep in episodes
    ]

    # Episodes already on disk are shown locked (✓) and pre-skipped.
    done_idx = {
        i for i, ft in enumerate(file_titles)
        if is_already_downloaded(ft, subfolder)
        and is_download_usable(ft, subfolder)
    }

    # Let the user choose WHICH episodes to download (default = all not yet
    # downloaded). Esc cancels the whole batch.
    options = []
    for i, ep in enumerate(episodes):
        tag = f"  [{t('already downloaded')}]" if i in done_idx else ""
        options.append(f"{ep.title}{tag}")
    picked = select_multiple(
        options,
        f"{icon('download')} {t('Select episodes to download:')}",
        preselected={i for i in range(len(episodes)) if i not in done_idx},
        disabled=done_idx,
    )
    if not picked:
        return {ep.title: (i in done_idx) for i, ep in enumerate(episodes)}

    sel = [(i, episodes[i]) for i in picked]
    total = len(sel)


    labels = [f"[{n+1}/{total}] {ep.title}" for n, (i, ep) in enumerate(sel)]
    batch = BatchView(labels)
    results: dict = {ep.title: False for ep in episodes}
    for i in done_idx:
        results[episodes[i].title] = True  # already present → counts as done

    from concurrent.futures import ThreadPoolExecutor
    parallel = tracker.get_parallel_downloads()
    workers = parallel if parallel > 1 else 1
    # Read by _download_stream: keeps the TOTAL fragment count sane when N
    # episodes run at once (N × 8 connections is what made the CDN reset).
    batch.parallel = workers
    batch.quality = quality

    tick = 0
    stalled = False

    executor = ThreadPoolExecutor(max_workers=workers)
    futures = []
    try:
        for n, (i, episode) in enumerate(sel):
            label = labels[n]
            fut = executor.submit(
                _batch_worker,
                provider_name, series_title, season_title, episode,
                series_url, season_url, logo_url, headers, label,
                preferred_player, batch,
                file_titles[i], subfolder,
            )
            futures.append((fut, episode))

        from ..progress import _EscCancel
        height = max(12, console.size.height - 1)

        def _batch_frame(renderable):
            return Group(
                Align.center(renderable, vertical="middle",
                             height=max(1, height - 1)),
                Text(f"  [ {t('Esc Esc to cancel')} ]",
                     justify="center", style=color("warning")),
            )

        with _EscCancel() as esc, _Live(
            _batch_frame(batch.render(0, series_title)),
            auto_refresh=False, screen=True,
        ) as live:
            while not batch.finished:
                if esc.poll():
                    batch.cancel()  # Esc Esc / double-click / bottom bar
                    break
                # A worker that stopped reporting for 15 min (dead CDN, stuck
                # resolution with no timeout) must not freeze the batch view
                # forever: abort it and show the summary instead.
                if batch.idle_seconds > 900:
                    stalled = True
                    batch.cancel()
                    break
                tick += 1
                if tick % 3 == 1:
                    live.update(_batch_frame(batch.render(tick, series_title)),
                                refresh=True)
                time.sleep(0.08)

        aborted = batch.is_cancelled()
        if stalled:
            print_warning(t("No progress for 15 minutes — batch stopped. "
                            "Check your connection and retry."))

        # Compté par LABEL unique ("[n/N] titre"), pas par titre : deux
        # épisodes homonymes n'écrasent plus leurs résultats mutuellement.
        ok_by_label: dict = {}
        for n, (fut, _episode) in enumerate(futures):
            try:
                # After a cancel the subprocesses get SIGTERM (then SIGKILL);
                # never block the UI forever on a worker that ignores it.
                ok_by_label[labels[n]] = bool(
                    fut.result(timeout=5 if aborted else None))
            except Exception:
                ok_by_label[labels[n]] = False
    finally:
        # On cancel, do not wait for stragglers: their subprocess is already
        # being terminated by cancel_check, and the menu must come back now.
        aborted = batch.is_cancelled() or stalled
        executor.shutdown(wait=not aborted, cancel_futures=aborted)

    succeeded = sum(1 for v in ok_by_label.values() if v)
    for n, (_i, ep) in enumerate(sel):
        results[ep.title] = ok_by_label[labels[n]]
    _print_batch_summary(ok_by_label, succeeded, total)
    return results


def _print_batch_summary(ok_by_label: dict, succeeded: int, total: int):
    """Batch download recap as a themed table (✓/✗ per episode)."""
    from rich.table import Table
    from rich.text import Text
    from ..cli_utils import console
    from ..themes import color
    table = Table(
        title=f"{icon('download')} {t('Batch complete')}: {succeeded}/{total}",
        border_style=color("border"),
        show_header=True,
        header_style=f"bold {color('header')}",
    )
    table.add_column(t("Episode"), overflow="fold")
    table.add_column(t("Status"), justify="center", width=8)
    for label, ok in ok_by_label.items():
        mark = (Text("✓", style=f"bold {color('success')}")
                if ok else Text("✗", style=f"bold {color('error')}"))
        table.add_row(label, mark)
    console.print(table)
