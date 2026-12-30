"""
Nyaa.si torrent provider for FreeFlix.

Searches nyaa.si (anime-first), lets the user pick a result, then either
downloads it via aria2c (BitTorrent) or downloads it *while watching*
(the start first + mpv on the growing file). Output directory is
~/Downloads/FreeFlix/Torrents/ (scanned by the Local Downloads browser).
"""

from __future__ import annotations  # "float | None" on Python 3.9

import os
import re
import shutil
import subprocess
import threading
import time

from ..cli_utils import (
    clear_screen,
    select_from_list,
    select_multiple,
    print_header,
    print_info,
    print_warning,
    print_error,
    print_success,
    get_user_input,
    pause,
    skeleton,
    push_toast,
)
from ..scraping import nyaa
from ..player_manager import DOWNLOAD_DIR, get_mpv_path
from ..tracker import tracker
from ..icons import icon
from ..i18n import t


TORRENT_DIR = os.path.join(DOWNLOAD_DIR, "Torrents")
VIDEO_EXTS = {".mkv", ".mp4", ".avi", ".webm", ".m4v", ".mov", ".ts"}

# Public trackers appended to every download so metadata/peers resolve fast
# even when DHT is slow. aria2 tries them in order; dead ones are skipped.
TRACKERS = [
    "udp://tracker.opentrackr.org:1337/announce",
    "udp://open.tracker.cl:1337/announce",
    "udp://tracker.openbittorrent.com:6969/announce",
    "udp://exodus.desync.com:6969/announce",
    "udp://tracker.torrent.eu.org:451/announce",
    "udp://tracker.dutchtracking.com:6969/announce",
    "udp://open.stealth.si:80/announce",
    "udp://ipv4.tracker.harry.lu:80/announce",
]

# (menu label, category, trusted_only). Labels go through icon()/t() at
# display time (see scope_labels below) so nerd mode + FR both apply.
SCOPES = [
    ("anime", "anime", False),
    ("english", "english", False),
    ("raw", "raw", False),
    ("manga", "manga", False),
    ("trusted", "anime", True),
    ("all", "all", False),
]

_SCOPE_LABELS = {
    # (icon-name, FR-ready label key)
    "anime": ("anime", "Anime (all)"),
    "english": ("globe", "Anime — English-translated"),
    "raw": ("globe", "Anime — Raw"),
    "manga": ("book", "Manga"),
    "trusted": ("verified", "Trusted uploads only"),
    "all": ("package", "Everything (all categories)"),
}


def _scope_labels():
    from ..icons import icon
    from ..i18n import t
    return [f"{icon(ic)} {t(label)}" for _k, (ic, label) in
            ((k, _SCOPE_LABELS[k]) for k, _, _ in SCOPES)]


def _aria2c_path():
    from ..player_manager import _resolve_tool
    return _resolve_tool("aria2c")


def _format_row(r: dict) -> str:
    trust = "✓" if r.get("trusted") else " "
    dead = f" [{t('dead')}]" if not r.get("seeders") else ""
    return (f"[S:{r['seeders']:>4}] [{r.get('quality', '?'):>5}]"
            f"[{trust}] {r['size']:>10}  {r['title']}{dead}")


def _base_aria_cmd(magnet: str, head: float = 0) -> list:
    # `_aria2c_path()` is None when aria2c is missing. Keep the command a list
    # of STRINGS in that case: callers that forgot the guard would otherwise
    # crash on subprocess/Popen with a None argv element instead of showing the
    # "install aria2" message. Callers still check availability first.
    aria = _aria2c_path() or "aria2c"
    cmd = [
        aria,
        "--enable-dht=true",
        "--enable-dht6=false",
        # DHT bootstrap routers : without these, a stale/missing dht.dat
        # leaves magnet metadata resolution stuck at 0B forever.
        "--dht-entry-point=router.bittorrent.com:6881",
        "--dht-entry-point6=router.bittorrent.com:6881",
        "--bt-enable-lpd=true",
        "--bt-max-peers=60",
        "--bt-tracker=" + ",".join(TRACKERS),
        "--bt-tracker-connect-timeout=10",
        # Give up a dead torrent instead of hanging at 0B forever : the
        # caller reports failure and the user can try another release.
        "--bt-stop-timeout=300",
        "--seed-ratio=0.0",
        "--seed-time=0",          # stop seeding immediately when done
        "--summary-interval=2",
        "--console-log-level=warn",
        f"--dir={TORRENT_DIR}",
    ]
    if head:
        # The start of the file first: aria2 knows no fully sequential mode.
        cmd += [
            f"--bt-prioritize-piece=head={int(head) >> 20}M,tail={_TAIL >> 20}M",
            "--file-allocation=none",
        ]
    cmd.append(magnet)
    return cmd


def _download_torrent(magnet: str, title: str, watch: bool = False) -> bool:
    os.makedirs(TORRENT_DIR, exist_ok=True)

    if not watch:
        from ..progress import run_download_with_bar
        cmd = _base_aria_cmd(magnet) + ["--continue=true"]
        print_info(f"{t('Downloading torrent into')} [cyan]{TORRENT_DIR}[/cyan]")
        print_info(t("(Re-select the same torrent later to resume an interrupted download)"))
        rc = run_download_with_bar(cmd, title)
        if rc != 0:
            print_error(f"aria2c {t('exited with code')} {rc}")
            return False
        print_success(f"{t('Torrent download finished:')} {title}")
        push_toast(f"{t('Torrent download finished:')} {title}", bell=True)
        return True

    return _download_and_watch(magnet, title)


def _new_video_files(since: float):
    """Video files under TORRENT_DIR created after `since` (largest first)."""
    found = []
    for root, _dirs, names in os.walk(TORRENT_DIR):
        for n in names:
            if n.endswith(".aria2"):
                continue
            if os.path.splitext(n)[1].lower() not in VIDEO_EXTS:
                continue
            full = os.path.join(root, n)
            try:
                # Some filesystems round mtime down to a whole second: a
                # video created just after t0 may look up to one second old.
                if os.path.getmtime(full) + 1.0 < since:
                    continue
                found.append((os.path.getsize(full), full))
            except OSError:
                continue
    found.sort(reverse=True)
    return [f for _s, f in found]


def _in_bytes(size: str) -> float:
    """"1.4 GiB" -> bytes, 0 when unreadable."""
    found = re.match(r"\s*([\d.]+)\s*([KMGT]?)i?B", str(size or ""), re.I)
    if not found:
        return 0.0
    return float(found.group(1)) * 1024 ** " KMGT".index(found.group(2).upper() or " ")


def _in_seconds(eta: str) -> float | None:
    """"1h2m3s" -> seconds, None when the tool gives none."""
    parts = dict((unit, int(n)) for n, unit in re.findall(r"(\d+)([dhms])", eta or ""))
    if not parts:
        return None
    return sum(parts.get(u, 0) * k for u, k in
               (("d", 86400), ("h", 3600), ("m", 60), ("s", 1)))


def _can_start(info: dict, head: float, length: float) -> bool:
    """Whether the player can be opened without catching up the download.

    aria2 brings the head of the file first, then the rest in no order: a
    player that goes past the head only finds holes. The rest must be there by
    the time the head has been watched.
    """
    if (info.get("frac") or 0) >= 0.99:
        return True
    done, total = _in_bytes(info.get("downloaded")), _in_bytes(info.get("total"))
    left = _in_seconds(info.get("eta"))
    if not total or left is None:
        return False
    head = min(head, total)
    return done >= head * 1.1 + _TAIL and left <= 0.8 * length * head / total


_TAIL = 8 * 1024 * 1024
#: Length of an episode when the file does not say it.
_EPISODE = 1300.0


def _download_and_watch(magnet: str, title: str, size: str = "") -> bool:
    """Watch while downloading: aria2 in the background, mpv on the file as
    soon as the rest will come in time. Closing the player stops aria2; what is
    there stays, and downloading the same torrent again goes on from it."""
    from ..cli_utils import console
    from ..player_manager import _ffprobe_file_info, _mpv_config_args
    from ..procenv import child_env
    from ..progress import parse_progress

    mpv = None
    try:
        mpv = get_mpv_path()
    except Exception:
        pass
    mpv = mpv or shutil.which("mpv")
    if not mpv:
        print_error(t("mpv is not installed (required to watch while downloading)."))
        return False

    os.makedirs(TORRENT_DIR, exist_ok=True)
    t0 = time.time()
    # A third first: with that much ahead, the rest arrives in time as soon as
    # the connection is twice as fast as the video.
    head = max(64 * 1024 * 1024, _in_bytes(size) * 0.35 or 300 * 1024 * 1024)
    print_info(t("Starting the download, the start of the video first…"))
    try:
        proc = subprocess.Popen(
            _base_aria_cmd(magnet, head=head),
            stdout=subprocess.PIPE, stderr=subprocess.STDOUT,
            env=child_env(),
        )
    except Exception as e:
        print_error(f"{t('Download error:')} {e}")
        return False

    info: dict = {}

    def _read():
        for raw in proc.stdout:
            line = raw.decode("utf-8", "replace")
            if line.lstrip().startswith("[#"):
                info.update(parse_progress(line))

    reader = threading.Thread(target=_read, daemon=True)
    reader.start()

    target, length = None, _EPISODE
    try:
        with console.status(t("fetching metadata…")) as status:
            while target is None:
                over = proc.poll() is not None
                if over and proc.returncode:
                    print_error(f"aria2c {t('exited with code')} {proc.returncode}")
                    return False
                videos = _new_video_files(t0)
                if videos and (over or _can_start(info, head, length)):
                    seconds = _ffprobe_file_info(videos[0], timeout=15)[0]
                    length = seconds or length
                    if over or _can_start(info, head, length):
                        target = videos[0]
                        if len(videos) > 1:
                            print_warning(t("Multi-file torrent: playing the largest file."))
                        break
                if over:
                    print_warning(t("The download produced no playable file."))
                    return False
                if info.get("frac") is not None:
                    status.update(" · ".join(x for x in (
                        f"{t('The video opens as soon as the rest can follow')}  "
                        f"{info['frac'] * 100:.0f}%",
                        info.get("speed"), info.get("eta")) if x))
                time.sleep(1)

        if proc.poll() is None:
            print_info(f"{t('Playing (download continues in background):')} {os.path.basename(target)}")
            print_info(t("(Close the player to stop the download ; progress is kept and resumable)"))
        subprocess.run([mpv, *_mpv_config_args(),
                        f"--force-media-title={title}", target], check=False)
        return True
    except KeyboardInterrupt:
        print_info(t("(Re-select the same torrent later to resume an interrupted download)"))
        return False
    finally:
        if proc.poll() is None:
            proc.terminate()
            try:
                proc.wait(timeout=10)
            except Exception:
                proc.kill()
        reader.join(timeout=1)
        proc.stdout.close()


def handle_nyaa():
    """Provider handler — registered from main.py.

    Back stack : mode → results → actions (search input between results
    and mode), one level per Esc.
    """
    from ..icons import icon
    print_header(f"{icon('wave')} {t('Nyaa.si Torrents')}")

    if not _aria2c_path():
        print_error(
            f"{t('aria2c is not installed (required for torrent downloads).')} "
            f"{t('Install with:')} {t('sudo apt install aria2 / sudo dnf install aria2 / brew install aria2')}"
        )
        pause()
        return

    scope_labels = _scope_labels() + [t("← Back")]
    scope_idx = select_from_list(scope_labels, t("Search scope:"))
    if scope_idx >= len(SCOPES):
        return
    _label, category, trusted_only = SCOPES[scope_idx]

    last_query = ""
    while True:  # ── Mode level ──
        mode = select_from_list(
            [f"{icon('new')} {t('Latest uploads')}",
             f"{icon('search')} {t('Search by title')}", t("← Back")],
            f"{icon('wave')} Nyaa",
        )
        if mode == 2:
            return

        if mode == 0:
            with skeleton(f"{t('Loading latest torrents…')}"):
                results = nyaa.latest(category, max_results=75)
            if not results:
                print_warning(t("No results."))
                pause()
                continue
            _nyaa_results_flow(results)  # Back → mode menu
            continue

        # Search mode: results Back → search input (not the mode menu).
        while True:
            clear_screen()  # each new search starts clean
            query = get_user_input(
                t("Search query (or 'exit' to back)"),
                default=last_query or None,
                header=f"{icon('wave')} Nyaa",
                history=tracker.get_search_history(),
            )
            if not query or query.lower() == "exit":
                break  # → mode menu
            last_query = query
            tracker.add_search_query(query)
            print_info(f"{t('Searching nyaa.si for')} [cyan]{query}[/cyan] ...")
            results = nyaa.search(query, max_results=75, category=category,
                                  trusted_only=trusted_only)
            if not results:
                if nyaa.last_error:
                    print_warning(f"{t('Search failed:')} {nyaa.last_error}")
                else:
                    print_warning(t("No results."))
                pause()
                continue
            _nyaa_results_flow(results)  # Back → search input again


def _nyaa_results_flow(results: list) -> None:
    """Results → actions loop. Returns on Back at the results list."""
    labels = [_format_row(r) for r in results] + [t("← Back")]
    while True:  # ── Results level ──
        idx = select_from_list(labels, t("Pick a torrent:"))
        if idx >= len(results):
            return
        chosen = results[idx]
        if not chosen.get("seeders"):
            print_warning(t("Warning: 0 seeders — this torrent may never complete."))

        while True:  # ── Actions level ──
            actions = [
                f"{icon('play')} {t('Stream')}",
                f"{icon('download')} {t('Download')}",
                f"{icon('play')} {t('Download + Watch')}",
                f"{icon('list')} {t('Batch download (multi-select)')}",
                t("← Back"),
            ]
            act = select_from_list(
                actions, chosen["title"][:60],
                clear_on_back=False, inline=True,
            )
            if act == 4:
                break  # → results
            if act == 0:
                from .yts import _stream_via_goldenanime
                _stream_via_goldenanime(chosen["title"])
            elif act == 1:
                _download_torrent(chosen["magnet"], chosen["title"], watch=False)
            elif act == 2:
                _download_and_watch(chosen["magnet"], chosen["title"],
                                    size=chosen.get("size", ""))
            elif act == 3:
                _batch_download(results)
            pause()
            break  # action done → results


def _batch_download(results: list) -> None:
    """Multi-select torrents (Space/a, like season batch) then download them
    one by one with the themed progress bar. Esc cancels the picker."""
    from ..cli_utils import icon
    labels = [_format_row(r) for r in results]
    picked = select_multiple(
        labels,
        f"{icon('download')} {t('Select torrents to download:')}",
    )
    if not picked:
        return
    ok, fail = 0, 0
    for n, i in enumerate(picked):
        r = results[i]
        print_info(f"\n[{n + 1}/{len(picked)}] {r['title'][:70]}")
        if _download_torrent(r["magnet"], r["title"], watch=False):
            ok += 1
        else:
            fail += 1
    if fail:
        print_warning(f"{t('Batch finished:')} {ok} ✓, {fail} ✗")
    else:
        print_success(f"{t('Batch finished:')} {ok} ✓")
    push_toast(f"{t('Batch finished:')} {ok} ✓")
