"""Match menu — live football from the YacineTV catalogue.

Cameroon time (UTC+1, no DST). The list is fetched fresh on every entry and
falls back to the last snapshot only when the API is unreachable.
"""

from __future__ import annotations

import re
import subprocess
import threading

from datetime import datetime, timedelta, timezone

from ..cli_utils import (
    print_error,
    print_info,
    print_success,
    print_warning,
    select_from_list,
    spinner,
)
from ..clipboard import copy_text
from ..i18n import t
from ..icons import icon
from ..scraping import yacine_match as ym
from ..tracker import tracker

_CAM = timezone(timedelta(hours=1))


def _when_label(ev: ym.MatchEvent, now: datetime) -> str:
    dt = ev.start_dt
    today = now.date()
    if dt.date() == today:
        return f"{dt:%H:%M}"
    if dt.date() == today + timedelta(days=1):
        return f"{t('Tomorrow')} {dt:%H:%M}"
    return f"{dt:%d/%m %H:%M}"


def _channel_label(channel: str) -> str:
    """Short, stable live-TV badge for every channel.

    beIN SPORTS 1..N → B1..BN · Dubai Sports N → DS N · any other channel
    keeps a compact form of its own name, so new sources never print a long
    full label in front of the match.
    """
    name = (channel or "").strip()
    if not name:
        return ""
    m = re.search(r"be\s*in\s*sports?\s*(\d+)", name, re.I)
    if m:
        return f"B{m.group(1)}"
    m = re.search(r"dubai\s*sports?\s*(\d*)", name, re.I)
    if m:
        return f"DS{m.group(1)}"
    # Generic: initials of the words, then a trailing number (never twice).
    # "Canal+ Sport 2" → "CS2", "Sky Sports F1" → "SSF1", "ESPN" → "E".
    words = [w for w in re.split(r"[\s\-]+", name) if w and w[0].isalnum()]
    letters = "".join(w[0] for w in words).upper()
    if words and words[-1].isdigit():
        short = letters[:-1] + words[-1]
    else:
        short = letters
    return (short or name)[:6]


def _match_label(ev: ym.MatchEvent, now_ts: int, now: datetime) -> str:
    state = ev.status(now_ts)
    when = _when_label(ev, now)
    if state == "live":
        badge = f"● {t('LIVE')}"
    elif state == "ended":
        badge = f"✓ {t('Finished')}"
    else:
        badge = f"○ {t('Upcoming')}"
    league = f"  ·  {ev.championship}" if ev.championship else ""
    channel = f"({_channel_label(ev.channel)})  " if ev.channel else ""
    return f"{channel}{badge}  {when}  ·  {ev.home}  VS  {ev.away}{league}"


def _sort_events(events: list[ym.MatchEvent], now_ts: int) -> list[ym.MatchEvent]:
    order = {"live": 0, "upcoming": 1, "ended": 2}
    return sorted(events, key=lambda e: (order.get(e.status(now_ts), 3), e.start))


def _dedupe(events: list[ym.MatchEvent], now_ts: int) -> list[ym.MatchEvent]:
    """One row per fixture: the catalogue repeats some matches across
    channels and time slots (a live "Twente - Ajax" while an older
    "Twente - Ajax" of the same channel is already finished).

    The most useful entry wins: live > upcoming > finished, then the nearest
    kick-off to now. Every channel showing the fixture is kept in a side map
    so the row can still show where else to watch it.
    """
    rank = {"live": 0, "upcoming": 1, "ended": 2}
    best: dict[tuple, ym.MatchEvent] = {}
    for ev in events:
        key = (
            re.sub(r"\s+", " ", (ev.home or "").strip().lower()),
            re.sub(r"\s+", " ", (ev.away or "").strip().lower()),
        )
        if not key[0] or not key[1]:
            continue
        cur = best.get(key)
        if cur is None:
            best[key] = ev
            continue
        new_rank = (rank.get(ev.status(now_ts), 3), abs(ev.start - now_ts))
        cur_rank = (rank.get(cur.status(now_ts), 3), abs(cur.start - now_ts))
        if new_rank < cur_rank:
            best[key] = ev
    return list(best.values())


def _channels_for(events: list[ym.MatchEvent]) -> dict[tuple, list[str]]:
    """All channels broadcasting a given fixture pair (deduplicated)."""
    out: dict[tuple, list[str]] = {}
    for ev in events:
        key = (
            re.sub(r"\s+", " ", (ev.home or "").strip().lower()),
            re.sub(r"\s+", " ", (ev.away or "").strip().lower()),
        )
        if not ev.channel:
            continue
        bucket = out.setdefault(key, [])
        label = _channel_label(ev.channel)
        if label and label not in bucket:
            bucket.append(label)
    return out


_GROUP_ICONS = {"live": "fire", "upcoming": "clock", "ended": "check"}


def _group_label(state: str, count: int) -> str:
    key = {"live": "LIVE now", "upcoming": "Upcoming",
           "ended": "Finished"}.get(state, state)
    return f"{icon(_GROUP_ICONS.get(state, 'clock'))} {t(key)} ({count})"


def _fit(text: str, width: int) -> str:
    """Pad/truncate to an exact DISPLAY width (wide glyphs count as 2)."""
    from rich.cells import cell_len

    out = ""
    for ch in str(text or ""):
        if cell_len(out + ch) > width:
            break
        out += ch
    if cell_len(out) < width:
        out += " " * (width - cell_len(out))
    return out


def _column_widths(events: list[ym.MatchEvent], now: datetime) -> dict:
    """Widths shared by EVERY row of the screen (all status sections)."""
    from rich.cells import cell_len

    chans = [f"({_channel_label(e.channel)})" if e.channel else "" for e in events]
    whens = [_when_label(e, now) for e in events]
    teams = [f"{e.home}  VS  {e.away}" for e in events]
    leagues = [e.championship or "" for e in events]

    def width(values, minimum=0, maximum=10_000):
        w = max([cell_len(v) for v in values] + [minimum])
        return min(w, maximum)

    return {"channel": width(chans), "when": width(whens, minimum=5),
            "teams": width(teams, maximum=46), "league": width(leagues, maximum=30)}


def _build_rows(events: list[ym.MatchEvent], now: datetime, widths: dict = None):
    """Aligned table: channel | time | teams | competition.

    Column widths are computed from the actual content (display cells, so
    accented and Arabic names line up correctly) — every row has the same
    shape, no more ragged badges pushing the times around.
    """
    chans = [f"({_channel_label(e.channel)})" if e.channel else "" for e in events]
    whens = [_when_label(e, now) for e in events]
    teams = [f"{e.home}  VS  {e.away}" for e in events]
    leagues = [e.championship or "" for e in events]

    widths = widths or _column_widths(events, now)
    w_channel = widths["channel"]
    w_when = widths["when"]
    w_teams = widths["teams"]
    w_league = widths["league"]

    rows = []
    for ch, wh, tm, lg in zip(chans, whens, teams, leagues):
        row = _fit(ch, w_channel) + "  " + _fit(wh, w_when) + "  " + _fit(tm, w_teams)
        if lg:
            row += "  ·  " + _fit(lg, w_league)
        rows.append(row.rstrip())
    return rows


# Conservative live HLS minimums (Mbps) used for the GB/hour estimate.
_MIN_MBPS = {2160: 15.0, 1440: 8.0, 1080: 5.0, 720: 2.5,
             480: 1.0, 360: 0.7}


def _quality_metrics(stream: dict) -> tuple[int | None, float, float]:
    """(height, minimum Mbps, estimated GB/hour) for a stream label."""
    name = str(stream.get("name") or "?")
    low = name.lower()
    m = re.search(r"(\d{3,4})p", low)
    if stream.get("height"):  # measured on the picture itself
        height = int(stream["height"])
    elif m:
        height = int(m.group(1))
    elif any(k in low for k in ("4k", "uhd", "2160")):
        height = 2160
    elif any(k in low for k in ("1440", "2k")):
        height = 1440
    elif "hd" in low or "fhd" in low:
        height = 1080
    elif "sd" in low:
        height = 720
    elif "low" in low:
        height = 480
    else:
        height = None
    # Another height, like 576: the nearest step that is not above it.
    steps = [step for step in _MIN_MBPS if height and step <= height]
    mbps = _MIN_MBPS[max(steps)] if steps else 2.0 if not height else 0.5
    return height, mbps, mbps * 3600 / 8 / 1000


def _quality_label(stream: dict) -> str:
    name = str(stream.get("name") or "?")
    height, mbps, gb = _quality_metrics(stream)
    # "HD" is only a name: a size is written when it was measured.
    known = stream.get("height") or name.lower() not in ("hd", "fhd", "sd", "low")
    res = f" ({height}p)" if height and known else ""
    return (f"{icon('play')} {name}{res}  ·  ≥ {mbps:.1f} Mbps  ·  "
            f"~{gb:.2f} {t('GB/h')}")


def _on_android() -> bool:
    """True when playback is delegated to an external Android player."""
    try:
        from ..platform_android import is_android
        return is_android()
    except Exception:
        return False


def _probe_stream(stream: dict, timeout: float = 18.0) -> dict | None:
    """Return the stream when ffmpeg receives real MPEG-TS data from it.

    ffmpeg is the exact engine playback uses (segment extensions, headers,
    live timestamps), so this predicts the player instead of guessing from an
    HTTP status: a manifest can answer 200 and still yield no packets.
    """
    from ..player_manager import _no_console_window, _resolve_tool

    ffmpeg = _resolve_tool("ffmpeg")
    if not ffmpeg:
        return stream  # cannot probe without ffmpeg: keep the source
    headers = stream.get("headers") or {}
    hdr = "".join(
        f"{k}: {str(v).replace(chr(13), ' ').replace(chr(10), ' ')}\r\n"
        for k, v in headers.items() if v)
    cmd = [ffmpeg, "-hide_banner", "-nostdin", "-loglevel", "info",
           "-headers", hdr, "-allowed_segment_extensions", "ALL",
           "-extension_picky", "0", "-fflags", "+genpts+discardcorrupt",
           "-i", stream["url"], "-c", "copy", "-f", "mpegts", "pipe:1"]
    try:
        proc = subprocess.Popen(cmd, stdin=subprocess.DEVNULL,
                                stdout=subprocess.PIPE,
                                stderr=subprocess.PIPE,
                                **_no_console_window())
    except Exception:
        return stream
    # Threads, not select(): on Windows it only knows sockets, and every
    # source looked dead there.
    got = [0]
    enough = threading.Event()

    def count():
        try:
            while got[0] < 262144:
                chunk = proc.stdout.read1(65536)
                if not chunk:
                    break
                got[0] += len(chunk)
        except Exception:  # noqa: BLE001 - pipe closed under us
            pass
        enough.set()

    def measure():
        try:
            for raw in proc.stderr:
                height = _picture_height(raw.decode("utf-8", "replace"))
                if height and not stream.get("height"):
                    stream["height"] = height
        except Exception:  # noqa: BLE001 - pipe closed under us
            pass

    reader = threading.Thread(target=measure, daemon=True)
    reader.start()
    threading.Thread(target=count, daemon=True).start()
    try:
        enough.wait(timeout)
    finally:
        try:
            proc.terminate()
            proc.wait(timeout=3)
        except Exception:
            try:
                proc.kill()
            except Exception:
                pass
    reader.join(timeout=1)
    return stream if got[0] >= 262144 else None


def _picture_height(line: str) -> int | None:
    """Usual name of the picture size in a line of ffmpeg, 1080 for 1920x800."""
    found = re.search(r"Video:.*?\b(\d{3,4})x(\d{3,4})\b", line)
    if not found:
        return None
    width, height = int(found[1]), int(found[2])
    wanted = max(height, width * 9 // 16)
    for step in (2160, 1440, 1080, 720, 576, 480, 360, 240):
        if wanted + step // 20 >= step:
            return step
    return wanted


def _filter_playable(streams: list) -> list:
    """Keep only sources that actually deliver data (probed in parallel)."""
    from concurrent.futures import ThreadPoolExecutor

    if len(streams) == 1:
        return streams
    try:
        with ThreadPoolExecutor(max_workers=min(4, len(streams))) as pool:
            verdicts = list(pool.map(_probe_stream, streams))
    except Exception:
        return streams  # never let a probe failure hide every source
    alive = [s for s in verdicts if s]
    return alive or streams


def _play(event: ym.MatchEvent, stream: dict, player_name: str = "",
          alternatives: list = None) -> None:
    """Play `stream`, falling back to another source if it is dead.

    A live fixture now ships several sources (HD, SD, Low, Multi…). The main
    quality can be refused by the CDN while "Multi" works, so never give up
    on the first failure: walk the remaining sources and pick the first one
    that actually answers.
    """
    from ..player_manager import match_stream_reachable, play_direct_stream

    title = f"YacineTV · {event.home}  VS  {event.away}"
    queue = [stream] + [s for s in (alternatives or [])
                        if s is not stream and s.get("url") != stream.get("url")]
    for i, cand in enumerate(queue):
        name = cand.get("name", "?")
        if i == 0:
            print_info(f"{t('Selected quality:')} {name}")
        else:
            print_info(f"{t('Trying another source:')} {name}")
        # On Android the preflight is not a reliable oracle: it runs ffmpeg
        # with the desktop flag set (some Termux builds reject
        # --allowed-segment-extensions) and it cannot see that the segment is
        # handed to mpv-android through the local proxy. On the phone it
        # reported "no data (offline)" for every source of a live match, which
        # then refused to launch the player at all. Let the proxy try: it
        # surfaces the real reason if it fails.
        if _on_android():
            ok, why = True, ""
        else:
            ok, why = match_stream_reachable(cand["url"],
                                             cand.get("headers") or {})
        if not ok:
            if i == 0:
                print_warning(f"{t('Cannot play this match:')} {why}")
            continue
        ok = play_direct_stream(cand["url"], cand.get("headers") or {}, title,
                                player_name=player_name or None)
        if ok:
            return
    print_warning(t("Could not start the match stream."))
    print_info(t("This channel is often blocked or taken down; try another match."))


def _available_players() -> list[str]:
    from ..player_manager import get_mpv_path, get_vlc_path

    out = []
    if get_mpv_path():
        out.append("mpv")
    if get_vlc_path():
        out.append("vlc")
    return out


def _current_player() -> str:
    avail = _available_players()
    saved = (tracker.get_match_player() or "").lower()
    if saved in avail:
        return saved
    return "mpv" if "mpv" in avail else ("vlc" if "vlc" in avail else "")


def _choose_player(current: str, allow_cancel: bool = False):
    """Choose mpv/VLC after quality. Returns None when Back is pressed."""
    avail = _available_players()
    if len(avail) < 2:
        if avail:
            return avail[0]
        print_warning(t("No video player found (mpv or VLC)."))
        return None
    labels = ["mpv" if n == "mpv" else "VLC" for n in avail]
    options = list(labels)
    if allow_cancel:
        options.append(t("← Back"))
    default = labels.index(current) if current in labels else 0
    idx = select_from_list(
        options, t("Choose a player"), header=f"{icon('football')} {t('Match')}",
        default_index=default,
    )
    if 0 <= idx < len(avail):
        chosen = avail[idx]
        tracker.set_match_player(chosen)
        print_info(f"{t('Match player set to:')} {chosen}")
        return chosen
    return None if allow_cancel else current


def _copy_stream_url(event: ym.MatchEvent, streams: list) -> None:
    """Pick one source and put its URL on the clipboard (one level below the
    quality screen: Esc / Back returns there).

    Only the URL is copied, not the HTTP headers FreeFlix sends with it. When
    no clipboard tool is available the URL is printed so it can be selected by
    hand.
    """
    from rich.markup import escape

    options = [str(s.get("name") or "?") for s in streams]
    options.append(t("← Back"))
    idx = select_from_list(
        options,
        f"{t('Copy which stream URL?')}  ·  {event.home}  VS  {event.away}",
        header=f"{icon('copy')} {t('Copy a stream URL')}",
    )
    if idx < 0 or idx >= len(streams):
        return
    stream = streams[idx]
    name = str(stream.get("name") or "?")
    url = str(stream.get("url") or "")
    if url and copy_text(url):
        print_success(f"{t('Stream URL copied:')} {name}")
    else:
        print_warning(t("Could not copy automatically. Select the URL below:"))
        print_info(escape(url))


def handle_match() -> None:
    """Live football list → quality (Auto at the bottom) → playback."""
    while True:
        # Refresh on every pass (including after a playback) so the list and
        # the LIVE badges follow the catalogue, like the weekly planning.
        try:
            with spinner(t("Loading matches…")):
                events, cached = ym.fetch_events()
                events = ym.localize_events(
                    events, tracker.get_language() or "en")
        except ym.EmptyCatalogue as e:
            # The provider answered 200 with a valid, decrypted payload whose
            # "data" array is empty: nothing is published server-side. Keep it
            # short and to the point — the previous wall of diagnostics looked
            # like an error when there is simply no fixture today.
            print_warning(t("No matches available today."))
            print_info(t("Nothing is listed for today; check back tomorrow."))
            if e.host:
                print_info(f"{t('Source:')} {e.host}")
            from ..cli_utils import pause
            try:
                pause()
            except Exception:
                pass
            return
        except Exception as e:
            print_error(f"{t('Matches unavailable:')} {e}")
            print_info(t("Check your connection, then try again."))
            from ..cli_utils import pause
            try:
                pause()
            except Exception:
                pass
            return

        if cached:
            print_warning(t("Showing cached matches — network unavailable."))
        if not events:
            print_warning(t("No football matches right now."))
            return

        now = datetime.now(tz=_CAM)
        now_ts = int(now.timestamp())
        ordered = _sort_events(_dedupe(events, now_ts), now_ts)
        player_name = _current_player()
        # Group by status with section headers so the rows line up in
        # columns; "finished" stays collapsed at the bottom.
        labels = []
        group_headers = {}
        widths = _column_widths(ordered, now)
        for state in ("live", "upcoming", "ended"):
            group = [ev for ev in ordered if ev.status(now_ts) == state]
            if not group:
                continue
            group_headers[len(labels)] = _group_label(state, len(group))
            labels.extend(_build_rows(group, now, widths))
        labels.append(t("← Back"))
        header = (f"{icon('football')} {t('Football matches')}  ·  "
                  f"{t('Cameroon time (UTC+1)')}")

        idx = select_from_list(
            labels, t("Select a match"), header=header,
            group_headers=group_headers, clear_on_back=True,
        )
        if idx < 0 or idx >= len(ordered):
            return
        event = ordered[idx]

        try:
            with spinner(t("Loading streams…")):
                streams = ym.fetch_streams(event.id)
        except Exception as e:
            # The provider now blocks the per-event stream call (403/436) while
            # still publishing the catalogue. A raw HTTP code told the user
            # nothing and dropped them back on a list that cannot play either.
            print_warning(t("The channel's server refuses to give the stream "
                            "for this match right now."))
            print_info(t("FreeFlix CLI will try again automatically — pick another "
                         "match, or come back in a few minutes."))
            print_info(f"[dim]{e}[/dim]")
            # `pause` is imported inside the other branches of this function;
            # referencing it here unbound crashed the whole app (UnboundLocal
            # Error) right after telling the user FreeFlix would retry.
            from ..cli_utils import pause as _pause
            try:
                _pause()
            except Exception:
                pass
            continue

        if not streams:
            print_warning(t("No stream available for this match."))
            continue

        # Probe every source ONCE, in parallel, before offering them. The CDN
        # publishes four quality names per fixture but in practice only
        # "Multi" answers: HD/SD/Low share a host that times out or returns
        # 5XX, so listing them meant the user picked a dead row, got an error,
        # and was silently bounced through the other sources. Offering only
        # what really delivers data is why the menu now leads straight to a
        # playing stream.
        # ffmpeg probing is the wrong tool on a phone: 4 parallel decoders on
        # a mobile CPU, and Termux builds may reject the desktop-only flags
        # (--allowed-segment-extensions), which made every source look dead.
        # The player side reports the real failure anyway.
        if not _on_android():
            streams = _filter_playable(streams)
        if not streams:
            print_warning(t("No stream available for this match."))
            print_info(t("This channel is often blocked or taken down; "
                         "try another match."))
            continue

        options = [_quality_label(s) for s in streams]
        options.append(f"{icon('sparkle')} {t('Auto (best quality)')}")
        options.append(f"{icon('copy')} {t('Copy a stream URL')}")
        options.append(t("← Back"))
        auto_idx = len(streams)
        copy_idx = auto_idx + 1
        back_idx = auto_idx + 2

        # Back stack: players → quality → match list → home. Each screen goes
        # exactly one level up: Esc/← Back on the quality screen used to close
        # Match entirely, and Back in the player picker skipped the quality
        # screen. Both now return to their real parent.
        while True:
            choice = select_from_list(
                options,
                f"{t('Choose the quality')}  ·  {event.home}  VS  {event.away}",
                header=(f"{icon('football')} "
                        f"{event.championship or t('Football')}"
                        + (f"  ·  {_channel_label(event.channel)}"
                           if event.channel else "")),
            )
            if choice < 0 or choice == back_idx:
                break  # → match list (one level up)
            if choice == copy_idx:
                _copy_stream_url(event, streams)
                continue  # → quality screen again
            if choice == auto_idx:
                stream = ym.pick_auto(streams)
                if not stream:
                    print_warning(t("No stream available for this match."))
                    break
                _h, _mbps, _gb = _quality_metrics(stream)
                print_info(f"{t('Auto quality:')} {stream.get('name', '?')}  ·  "
                           f"≥ {_mbps:.1f} {t('Mbps')}  ·  ~{_gb:.2f} "
                           f"{t('GB/h')}")
            else:
                stream = streams[choice]
            chosen = _choose_player(player_name, allow_cancel=True)
            if not chosen:
                continue  # → quality screen (one level up)
            _play(event, stream, chosen, streams)
            break
        continue  # → refreshed match list
