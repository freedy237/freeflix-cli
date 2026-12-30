from __future__ import annotations

import atexit
import glob
import shutil
import platform
import os
import re
import subprocess
import tempfile
import sys
import json
import urllib.parse
import time
import webbrowser
from rich.progress import Progress, SpinnerColumn, TextColumn
from .cli_utils import (
    select_from_list,
    print_info,
    print_error,
    print_success,
    print_warning,
    console,
    _suppress_print,
)
from .scraping import player
from .scraping.utils import mask_url
from .net_config import shared_session
from typing import Dict
from .tracker import tracker
from .i18n import t
from .logsetup import log
from .icons import icon


DEFAULT_USER_AGENT = (
    "Mozilla/5.0 (X11; Linux x86_64; rv:144.0) Gecko/20100101 Firefox/144.0"
)

# Set after each mpv playback (via IPC) : did the video reach end-of-file
# (finished) or did the user quit? Consumed by the auto-play-next / binge flow.
_LAST_PLAYBACK = {"finished": False}
# What the next play_video() call is about, for the player (see below).
_NEXT_PLAYBACK = {}
_VLC_KEEPALIVE = []  # proxies kept alive when VLC detaches its window


def _is_windows() -> bool:
    """True on Windows. Looked up at CALL time (not cached at import) so tests
    and embedded uses can simulate the other platform."""
    return os.name == "nt" or sys.platform in ("win32", "cygwin")


def _no_console_window() -> dict:
    """``subprocess`` kwargs that avoid a spurious console window on Windows.

    FreeFlix may run without an attached console (``pythonw.exe``, a shortcut,
    the frozen .exe). Every console child (ffmpeg, the probe, …) would then pop
    a black window over the TUI. ``CREATE_NO_WINDOW`` only hides the console —
    it does not touch the GUI window of mpv/VLC — and is absent on POSIX, where
    the helper returns ``{}``. ``getattr`` keeps it safe when tests replace
    ``subprocess`` with a stub.
    """
    if not _is_windows():
        return {}
    flags = getattr(subprocess, "CREATE_NO_WINDOW", 0)
    return {"creationflags": flags} if flags else {}


def _stop_vlc_keepalive() -> None:
    while _VLC_KEEPALIVE:
        try:
            _VLC_KEEPALIVE.pop().stop()
        except Exception:
            pass


atexit.register(_stop_vlc_keepalive)


def last_playback_finished_naturally() -> bool:
    """True if the last mpv playback ended at EOF (not a user quit). Only
    meaningful right after a play_video() call that used mpv + IPC."""
    return bool(_LAST_PLAYBACK.get("finished"))


def prepare_playback(source: str, series: str, season: str, episode: str,
                     has_next: bool = False, auto: bool = False) -> None:
    """Describe the episode the NEXT play_video() call opens.

    It gives mpv what the player of the application has: skip the opening and
    the credits, go on to the next episode, keep the languages of the series.
    ``auto``: the viewer asked for this episode from the player, so the
    quality of the previous one is kept without a question.
    """
    _NEXT_PLAYBACK.clear()
    _NEXT_PLAYBACK.update(source=source, series=series, season=season or "",
                          episode=episode or "", has_next=has_next, auto=auto)


def next_episode_asked() -> bool:
    """The viewer asked for the next episode inside the player."""
    return bool(_LAST_PLAYBACK.get("next"))


def stream_was_dead() -> bool:
    """The last play_video() failed because the host gave no video."""
    return bool(_LAST_PLAYBACK.get("dead"))


# ─── Live terminal title + EQ ──────────────────────────────────────
# While mpv plays, the terminal tab itself shows ▶ title · pos/dur plus a
# tiny animated equalizer — zero scrollback spam, and the window list /
# taskbar stays informative. Driven by the existing PlaybackMonitor polls.
_EQ_LEVELS = "▁▂▃▄▅▆▇"


def _set_term_title(text: str):
    """Set the terminal window/tab title (OSC 0). Silent when piped."""
    try:
        if sys.stdout.isatty():
            sys.stdout.write(f"\033]0;{str(text)[:80]}\a")
            sys.stdout.flush()
    except Exception:
        pass


def _chain_title_updater(monitor, title: str):
    """Wrap a PlaybackMonitor's on_position so the terminal tab tracks
    playback (▶ title · pos/dur + animated EQ). The original callback
    still runs first ; failures never break position saving."""
    prev = getattr(monitor, "on_position", None)
    short = title or "FreeFlix Stream"
    short = short if len(short) <= 40 else short[:39] + "…"
    state = {"last": ""}

    def _fmt(sec):
        try:
            sec = max(0, int(sec))
            return f"{sec // 60}:{sec % 60:02d}"
        except Exception:
            return "?"

    def _cb(pos, dur):
        try:
            if callable(prev):
                prev(pos, dur)
        except Exception:
            pass
        try:
            eq = "".join(
                _EQ_LEVELS[int(time.monotonic() * 2.5 + i * 1.7) % len(_EQ_LEVELS)]
                for i in range(4)
            )
            txt = (f"▶ {short} · {_fmt(pos)}/{_fmt(dur)} {eq}"
                   if dur else f"▶ {short} {eq}")
            if txt != state["last"]:
                state["last"] = txt
                _set_term_title(txt)
        except Exception:
            pass

    try:
        monitor.on_position = _cb
    except Exception:
        pass
    _set_term_title(f"▶ {short}")
    return monitor


# ─── Stream-resolution prefetch cache ──────────────────────────────
# Resolving a player URL to its real HLS link (scrape embed + decrypt +
# follow redirects) costs a few seconds. While the user is reading the
# player-selection menu, we resolve the likely pick in the background so
# pressing Enter plays instantly. Cached results are short-lived because
# stream tokens expire — but even a just-expired URL self-heals via the
# proxy's re-resolution refresher, so a stale hit is never fatal.
import threading as _threading

_resolve_cache: Dict[str, tuple] = {}   # player_url -> (stream_url, ts)
_resolve_lock = _threading.Lock()
_RESOLVE_TTL = 90.0


_prefetch_inflight: set = set()  # urls avec un prefetch déjà en cours


def prefetch_stream(url: str, headers: dict) -> None:
    """Resolve *url*'s stream in a daemon thread and cache it. Best-effort."""
    if not url:
        return
    with _resolve_lock:
        ent = _resolve_cache.get(url)
        if ent and time.time() - ent[1] < _RESOLVE_TTL:
            return  # already warm
        if url in _prefetch_inflight:
            return  # un thread le résout déjà
        _prefetch_inflight.add(url)

    def _work():
        try:
            s = player.get_hls_link(url, headers)
            if s:
                with _resolve_lock:
                    _resolve_cache[url] = (s, time.time())
        except Exception:
            pass
        finally:
            with _resolve_lock:
                _prefetch_inflight.discard(url)

    _threading.Thread(target=_work, name="freeflix-prefetch", daemon=True).start()


def _cached_resolve(url: str, headers: dict):
    """get_hls_link with a short-lived cache (fed by prefetch_stream)."""
    with _resolve_lock:
        ent = _resolve_cache.get(url)
        if ent and time.time() - ent[1] < _RESOLVE_TTL:
            return ent[0]
    s = player.get_hls_link(url, headers)
    if s:
        with _resolve_lock:
            _resolve_cache[url] = (s, time.time())
    return s

# ─── Optimus / PRIME : detect dGPU and offload mpv onto it ──────────
# On hybrid Linux laptops (iGPU + dGPU), launching mpv with the right
# env vars routes rendering to the dedicated card :
#   - Nvidia : __NV_PRIME_RENDER_OFFLOAD + __GLX_VENDOR_LIBRARY_NAME
#   - AMD    : DRI_PRIME=1
# Both give 5-10× shader headroom for Anime4K. Results are cached for
# the process to avoid shelling out repeatedly.
_gpu_cache = {"nvidia": None, "amd": None}


def _has_nvidia_dgpu() -> bool:
    if _gpu_cache["nvidia"] is not None:
        return _gpu_cache["nvidia"]
    nv = shutil.which("nvidia-smi")
    if not nv:
        _gpu_cache["nvidia"] = False
        return False
    try:
        r = subprocess.run([nv, "-L"], capture_output=True, text=True, timeout=2,
                           encoding="utf-8", errors="replace")
        _gpu_cache["nvidia"] = r.returncode == 0 and "GPU" in r.stdout
    except Exception:
        _gpu_cache["nvidia"] = False
    return _gpu_cache["nvidia"]


def _has_amd_dgpu() -> bool:
    """
    True if lspci sees an AMD/ATI/Radeon graphics device. We don't
    distinguish iGPU vs dGPU here ; DRI_PRIME=1 on a system with
    only one AMD GPU is a no-op anyway.
    """
    if _gpu_cache["amd"] is not None:
        return _gpu_cache["amd"]
    if not sys.platform.startswith("linux"):
        _gpu_cache["amd"] = False
        return False
    if not shutil.which("lspci"):
        _gpu_cache["amd"] = False
        return False
    try:
        r = subprocess.run(["lspci"], capture_output=True, text=True, timeout=2,
                           encoding="utf-8", errors="replace")
        out = (r.stdout or "").lower()
        _gpu_cache["amd"] = (
            r.returncode == 0
            and ("amd" in out or "ati " in out or "radeon" in out)
            and ("vga" in out or "3d controller" in out or "display" in out)
        )
    except Exception:
        _gpu_cache["amd"] = False
    return _gpu_cache["amd"]


def _gpu_offload_env(base_env=None) -> dict:
    """
    Return an env dict augmented with PRIME offload variables when the
    user setting is auto + a dGPU is detected (Nvidia preferred over AMD
    if both are present), or 'on'. PRIME is Linux-only ; on macOS and
    Windows the OS picks the GPU automatically and we return env as-is.
    """
    from .procenv import child_env
    env = child_env(base_env)
    if not sys.platform.startswith("linux"):
        return env

    setting = tracker.get_nvidia_offload()  # "auto" | "on" | "off"
    if setting == "off":
        return env

    # 'auto' / 'on' : prefer Nvidia (richer feature set), fall back to AMD
    if _has_nvidia_dgpu():
        env["__NV_PRIME_RENDER_OFFLOAD"] = "1"
        env["__GLX_VENDOR_LIBRARY_NAME"] = "nvidia"
        env["__VK_LAYER_NV_optimus"] = "NVIDIA_only"
    elif _has_amd_dgpu():
        env["DRI_PRIME"] = "1"
    return env


# Backwards-compat alias — older code paths still call _nvidia_env().
_nvidia_env = _gpu_offload_env


def get_freeflix_mpv_config_dir() -> str:
    """
    Dedicated mpv config dir for FreeFlix, so our tuned config (Anime4K,
    big cache, position-resume hook) applies ONLY when mpv is launched by
    FreeFlix — never to the user's normal `mpv file.mkv` usage.

    Linux/macOS : ~/.config/freeflix/mpv
    Windows     : %APPDATA%/freeflix/mpv
    """
    if sys.platform in ("win32", "cygwin"):
        base = os.environ.get("APPDATA", os.path.expanduser("~"))
        return os.path.join(base, "freeflix", "mpv")
    return os.path.expanduser("~/.config/freeflix/mpv")


def _mpv_resilience_args() -> list:
    """
    mpv flags that let playback ride out a flaky connection : a big read-ahead
    cache so mpv plays from buffer while the proxy reconnects/re-resolves, and
    NO network timeout so a Wi-Fi/operator switch (or a long outage) does not
    make mpv abort: it simply waits for the proxy, which keeps retrying the
    exact byte range until the player closes or the network returns.
    """
    # reconnect=1 + reconnect_streamed=1: applies to the proxy's HTTP stream;
    # ffmpeg reconnects instead of ending the demuxer on a dropped connection.
    stream_opts = (
        "--stream-lavf-o=reconnect=1,reconnect_streamed=1,reconnect_delay_max=5"
    )
    # Same start as the application.
    start = [
        # Analyse the start of the stream, not five segments of it: this alone
        # takes most of the wait before the first picture.
        "--demuxer-lavf-analyzeduration=0.1",
        "--demuxer-lavf-probesize=200000",
        # Several hosts hide video segments behind .jpg, .html or nothing.
        "--demuxer-lavf-o=extension_picky=0,allowed_extensions=ALL",
        # Under hardware decoding the usual screenshot can fail.
        "--screenshot-sw=yes",
    ]
    if tracker.get_disk_cache():
        # Aggressive DISK cache : buffer FAR ahead (up to ~30 min / 2 GiB) onto
        # disk, not RAM — so "leave the video buffering" works and a network
        # drop is invisible, without any risk of eating memory. mpv cleans the
        # cache file on exit.
        return [
            "--cache=yes",
            "--cache-on-disk=yes",
            "--cache-secs=1800",              # keep up to 30 min
            "--demuxer-readahead-secs=1800",  # read far ahead
            "--demuxer-max-bytes=2GiB",
            "--demuxer-max-back-bytes=300MiB",
            "--network-timeout=0",            # never give up while proxy retries
            stream_opts,
            *start,
        ]
    # Modest RAM cache (kept for anyone who turns disk cache off in Settings).
    return [
        "--cache=yes",
        "--cache-secs=120",            # keep up to ~2 min buffered
        "--demuxer-max-bytes=200MiB",
        "--demuxer-max-back-bytes=50MiB",
        "--demuxer-readahead-secs=120",
        "--network-timeout=0",         # survive a long outage / network switch
        stream_opts,
        *start,
    ]


def _mpv_config_args() -> list:
    """Isolate mpv from the machine's global ~/.config/mpv.

    The tuned FreeFlix config lives in a dedicated dir. If it is missing we
    pass --no-config rather than letting mpv load the user's global config
    (which would silently change shaders/cache/subtitles for FreeFlix).
    """
    cfg = get_freeflix_mpv_config_dir()
    try:
        os.makedirs(cfg, exist_ok=True)
    except OSError:
        pass
    if os.path.isfile(os.path.join(cfg, "mpv.conf")):
        try:
            from .setup_assistant import refresh_player_script
            refresh_player_script()
        except Exception:
            pass
        return [f"--config-dir={cfg}"]
    return ["--no-config"]


def _proxy_request_headers(url: str, player_config: dict, is_direct: bool,
                           headers: dict) -> dict:
    """
    Build the exact header set the proxy uses to fetch a stream from a
    given player host : the per-host Referer (most CDNs reject a fetch
    without their own embed domain as referer), plus Alt-Used and any
    sec_headers from the player config. Used by the quality/block probe
    so it sees the SAME thing the proxy will — otherwise hosts like
    embed4me / minochinos reject the probe (wrong referer) and the
    quality menu never appears for them.
    """
    out = dict(headers) if headers else {}
    # Referer (same logic as the proxy-mode block)
    if not is_direct:
        try:
            domain = url.split("/")[2].lower()
            referer = f"https://{domain}"
            rc = player_config.get("referrer")
            if rc == "full":
                referer = url
            elif rc == "path":
                referer = f"https://{domain}/"
            elif isinstance(rc, str):
                referer = rc
            referer = f"{referer}/"
        except IndexError:
            referer = ""
    else:
        referer = (headers or {}).get("Referer", "")
    if referer:
        out["Referer"] = referer

    origin_base = referer or out.get("Referer", "")
    if origin_base and "Origin" not in out:
        out["Origin"] = "/".join(origin_base.split("/")[:3])

    if player_config.get("alt-used") is True:
        try:
            out["Alt-Used"] = url.split("/")[2].lower()
        except Exception:
            pass

    sec_headers = player_config.get("sec_headers")
    if isinstance(sec_headers, str):
        for part in sec_headers.split(";"):
            if ":" in part:
                k, v = part.split(":", 1)
                out[k.strip()] = v.strip()
    return out


#: What the menu has just read about a stream: playing it needs the same.
_probe_kept: Dict[str, tuple] = {}


def _keep_probe(stream_url: str, probe: dict) -> None:
    now = time.time()
    for old in [u for u, (at, _) in list(_probe_kept.items())
                if now - at > _RESOLVE_TTL]:
        _probe_kept.pop(old, None)
    _probe_kept[stream_url] = (now, probe)


def _kept_probe(stream_url: str) -> dict | None:
    at, probe = _probe_kept.get(stream_url, (0.0, None))
    return probe if time.time() - at < _RESOLVE_TTL else None


def _probe_stream(stream_url: str, headers: dict,
                  session=None, timeout: int = 12) -> dict:
    """
    One fetch of the resolved stream that serves two purposes :
      1. detect an upstream block (Cloudflare 403, etc.) so we can warn
         the user clearly instead of letting mpv fail cryptically ;
      2. parse HLS quality variants for the quality-selection menu.

    If *session* is provided (a curl_cffi Session), it is used instead of
    creating a new one — needed when a CDN expects cookies or TLS state
    from the extractor session (e.g. ``cdn.montmyoboku.net``).

    Returns {"variants": [...], "blocked": "cloudflare" | "httpNNN" | None}.
    Each variant : {"label","bandwidth","height","uri"}.
    """
    result = {"variants": [], "blocked": None}
    if not stream_url:
        return result
    # Skip obvious direct video files (no HLS master to parse). We do NOT
    # gate on ".m3u8" : some CDNs serve the master with a .txt / extension-
    # less / .urlset name (e.g. Smoothpre's '…/master.txt'), so we detect
    # HLS by content (#EXTM3U) instead.
    path_lower = stream_url.split("?")[0].lower()
    if path_lower.endswith((".mp4", ".mkv", ".avi", ".webm", ".mov", ".mpd")):
        return result
    sess = None
    owned = False
    try:
        import m3u8 as _m3u8

        if session is None:
            # Reuse this thread's persistent session (keep-alive + cached DoH)
            # instead of paying DNS+TLS for a throwaway one. It's shared, so we
            # must NOT close it (owned stays False).
            sess = shared_session()
        else:
            sess = session
        # Plain GET (HLS playlists — incl. .txt / .urlset masters — are
        # small text files ; we already skipped obvious direct video files
        # by extension above). A non-stream GET is reliable ; curl_cffi's
        # stream=True + early break can hang. Garde-fou : si le serveur
        # annonce > 2 Mo c'est une vidéo directe sans extension, pas une
        # playlist — on ne la charge pas en RAM.
        try:
            if path_lower.endswith(".m3u8"):
                raise ValueError("a playlist: no need to ask for its size")
            _h = sess.head(stream_url, headers=headers or {}, timeout=timeout)
            _cl = _h.headers.get("Content-Length") or _h.headers.get("content-length")
            if _cl is not None and int(_cl) > _PROBE_MAX_BYTES:
                return result
        except Exception:
            pass
        r = sess.get(stream_url, headers=headers or {}, timeout=timeout)
        text = r.text or ""
        if len(text) > _PROBE_MAX_BYTES:
            return result

        if r.status_code != 200:
            hl = text[:1500].lower()
            if r.status_code == 403 and (
                "cloudflare" in hl
                or "attention required" in hl
                or "cf-ray" in hl
                or "/cdn-cgi/" in hl
            ):
                result["blocked"] = "cloudflare"
            else:
                result["blocked"] = f"http{r.status_code}"
            return result

        if "#EXTM3U" not in text[:256]:
            return result  # not an HLS playlist (direct video, etc.)

        obj = _m3u8.loads(text, uri=stream_url)
        if not obj.playlists:
            return result  # media playlist → single quality, nothing to choose

        variants = []
        for p in obj.playlists:
            si = p.stream_info
            bw = si.bandwidth or 0
            res = si.resolution
            height = res[1] if res else None
            if height:
                label = f"{height}p"
            elif bw:
                label = f"{bw // 1000} kbps"
            else:
                label = "?"
            try:
                uri = p.absolute_uri
            except Exception:
                uri = p.uri
            variants.append({
                "label": label, "bandwidth": bw, "height": height, "uri": uri,
            })

        seen = {}
        for v in variants:
            key = v["label"]
            if key not in seen or v["bandwidth"] > seen[key]["bandwidth"]:
                seen[key] = v
        result["variants"] = sorted(
            seen.values(), key=lambda v: v["bandwidth"], reverse=True
        )
        return result
    except Exception:
        return result
    finally:
        if owned and sess is not None:
            try:
                sess.close()
            except Exception:
                pass


_PROBE_MAX_BYTES = 2_000_000  # une playlist HLS fait des Ko, jamais des Mo


# HLS playlists can be huge on long series (One Piece: ~1100 segments), yet
# they are text measured in a few hundred KB — never a video. Without this
# exemption the 2 MB probe cap rejected them and the "expected duration"
# check was skipped (so a 30 s or truncated file could pass).
_HLS_LIST_MAX_BYTES = 4 * 1024 * 1024


def _safe_probe_text(sess, url: str, headers: dict, timeout: int = 12,
                     sloppy: bool = False) -> str | None:
    """GET capé pour les sondes : HEAD d'abord (skip si > _PROBE_MAX_BYTES),
    sinon GET. Évite de charger des Go en RAM quand l'URL est une vidéo
    directe sans extension. ``sloppy`` = appelant va parser un manifeste HLS :
    un 404/403 ne casse plus tout (on réessaie), et la limite est élargie
    (playlist texte volumineuse). Fail-open : en cas de doute on tente le GET."""
    limit = _HLS_LIST_MAX_BYTES if sloppy else _PROBE_MAX_BYTES
    try:
        if url.split("?")[0].lower().endswith(".m3u8"):
            raise ValueError("a playlist: no need to ask for its size")
        h = sess.head(url, headers=headers or {}, timeout=timeout)
        cl = h.headers.get("Content-Length") or h.headers.get("content-length")
        if cl is not None and int(cl) > limit:
            return None
    except Exception:
        pass
    try:
        text = sess.get(url, headers=headers or {}, timeout=timeout).text or ""
    except Exception:
        return None
    if len(text) > limit:
        return None
    return text


def _same_quality(variants: list):
    """For an episode reached from the player: the quality being watched, or
    the closest below. None to ask, {} for the best one."""
    if not (_LAST_PLAYBACK.get("about") or {}).get("auto"):
        return None
    wanted = _LAST_PLAYBACK.get("height")
    if wanted is None:
        return None
    if not wanted:
        return {}
    sized = [v for v in variants if v.get("height")]
    if not sized:
        return {}
    below = [v for v in sized if v["height"] <= wanted]
    if below:
        return max(below, key=lambda v: v["height"])
    return min(sized, key=lambda v: v["height"])


def _prompt_hls_quality(variants: list):
    """
    Show a quality menu for a multi-variant HLS stream.
    Returns the chosen variant dict (with its 'uri'), or None for
    'Auto (best)' which keeps the original master playlist.
    """
    opts = []
    for v in variants:
        mbps = v["bandwidth"] / 1_000_000 if v["bandwidth"] else 0
        opts.append(f"{v['label']}  ({mbps:.1f} Mbps)" if mbps else v["label"])
    opts.append(t("Auto (best)"))
    opts.append(t("← Back"))
    idx = select_from_list(
        opts, f"{icon('tv')} {t('Select quality:')}",
        clear_on_back=False, inline=True,
    )
    if idx == len(variants):  # Auto
        return None
    if idx > len(variants):  # Back → previous level (cancel playback)
        return False
    return variants[idx]


def _probe_dash(stream_url: str, headers: dict, timeout: int = 12) -> list:
    """Parse a DASH manifest for resolution + bandwidth pairs.

    HLS has ``_probe_stream``; DASH (Vidlink, etc.) is XML — no ffprobe needed,
    and signed CloudFront cookies/headers are forwarded by the shared session.
    Returns ``[{"height": 1080, "mbps": 5.3}, …]``.
    """
    try:
        import xml.etree.ElementTree as ET

        text = _safe_probe_text(
            shared_session(), stream_url, headers or {}, timeout=timeout
        )
        if not text or "<mpd" not in text[:1000].lower():
            return []
        root = ET.fromstring(text)
        best = {}
        for parent in root.iter():
            for child in list(parent):
                if child.tag.rsplit("}", 1)[-1] != "Representation":
                    continue
                h = child.attrib.get("height") or parent.attrib.get("height")
                try:
                    h = int(h)
                except (TypeError, ValueError):
                    continue
                try:
                    bw = int(child.attrib.get("bandwidth") or 0)
                except (TypeError, ValueError):
                    bw = 0
                if h not in best or bw > best[h]:
                    best[h] = bw
        return [
            {"height": h, "mbps": round(best[h] / 1_000_000, 1)}
            for h in sorted(best, reverse=True)
        ]
    except Exception:
        return []


def _ffprobe_quality(url: str, headers: dict, timeout: int = 12):
    """
    Fallback for single-quality / non-master streams (media playlist,
    direct mp4, DASH) : use ffprobe to read the actual resolution + bitrate.
    Returns {"height":h, "mbps":m} or None.
    """
    ff = _resolve_tool("ffprobe")
    if not ff:
        return None
    # Forward every useful header (Cookie for signed CDNs, X-Playback-*…),
    # not just Referer/Origin/UA — otherwise Vidlink's DASH probe gets 403.
    supplied = {}
    for key, val in (headers or {}).items():
        if not val or str(key).lower() in (
            "host", "content-length", "connection", "accept-encoding",
        ):
            continue
        supplied[str(key)] = str(val).replace("\r", " ").replace("\n", " ")
    low = {k.lower() for k in supplied}
    referer = supplied.get("Referer") or (headers or {}).get("Referer") or ""
    if referer and "referer" not in low:
        supplied["Referer"] = referer
        low.add("referer")
    if referer and "origin" not in low:
        supplied["Origin"] = "/".join(str(referer).split("/")[:3])
        low.add("origin")
    if "user-agent" not in low:
        supplied["User-Agent"] = (
            "Mozilla/5.0 (Windows NT 10.0; Win64; x64) "
            "AppleWebKit/537.36 (KHTML, like Gecko) "
            "Chrome/120.0.0.0 Safari/537.36"
        )
    hdr = "".join(f"{k}: {v}\r\n" for k, v in supplied.items())
    cmd = [ff, "-v", "quiet", "-print_format", "json",
           "-show_entries",
           "stream=width,height,bit_rate:format=bit_rate,duration"]
    if hdr:
        cmd += ["-headers", hdr]
    cmd.append(url)
    try:
        r = subprocess.run(cmd, capture_output=True, text=True, timeout=timeout,
                           encoding="utf-8", errors="replace")
        data = json.loads(r.stdout or "{}")
    except Exception:
        return None
    height, bitrate = None, 0
    for s in data.get("streams", []):
        if s.get("height"):
            height = s["height"]
            try:
                bitrate = int(s.get("bit_rate") or 0)
            except (TypeError, ValueError):
                bitrate = 0
            break
    if not bitrate:
        try:
            bitrate = int((data.get("format") or {}).get("bit_rate") or 0)
        except (TypeError, ValueError):
            bitrate = 0
    duration = 0.0
    try:
        duration = float((data.get("format") or {}).get("duration") or 0)
    except (TypeError, ValueError):
        duration = 0.0
    if height:
        out = {"height": height,
               "mbps": round(bitrate / 1_000_000, 1) if bitrate else 0}
        if duration > 0:
            # Lets is_likely_ad_placeholder reject a 15-30 s MP4 ad served
            # instead of the episode (previously only HLS was duration-checked).
            out["duration"] = round(duration, 1)
        return out
    return None


def is_likely_ad_placeholder(info: dict) -> bool:
    """True when an analysed stream looks like a short ad/preview, not an episode.

    Some hosts answer with a ~30 s clip instead of the episode (uqload ads,
    wishonly 404 pages, xtremestream without its player Referer). The quality
    menu used to show them as valid streams. Rule: a resolved HLS stream whose
    real duration is shorter than 90 s. Unknown duration is never flagged.
    """
    dur = (info or {}).get("duration")
    return isinstance(dur, (int, float)) and 0 < dur < 90


def _analyze_stream_quality_uncached(url: str, headers: dict = None, timeout: int = 9) -> dict:
    """
    Resolve a player URL and probe its HLS master, to know — BEFORE playing —
    which resolutions it offers and the bitrate needed for stable playback.

    Returns {"ok": bool, "qualities": [{"height":1080,"mbps":5.0}, …],
             "blocked": bool}. Each quality carries ITS OWN minimum bitrate
             (the HLS variant bandwidth), never a sum. Network-bound : meant
             to be run in a thread pool.
    """
    out = {"ok": False, "qualities": [], "blocked": False}
    headers = headers or {}
    try:
        u = url
        if hasattr(player, "new_url") and isinstance(player.new_url, dict):
            for old, new in player.new_url.items():
                u = u.replace(old, new)

        player_config = {}
        for pname, cfg in player.players.items():
            if pname in u.lower():
                player_config = cfg
                break

        # GoldenAnime & co pass DIRECT stream URLs (m3u8/mp4), not player
        # embeds — use them as-is. Detect by the URL shape (a resolved
        # stream URL may itself contain a player name, so is_supported is not
        # reliable here ; player embeds are /embed-…html, /e/… etc.).
        low = u.split("?")[0].lower()
        is_dash = low.endswith(".mpd") or ".mpd" in low
        is_direct_stream = (
            is_dash
            or low.endswith((".m3u8", ".mp4", ".mkv", ".txt"))
            or ".m3u8" in low
            or "master" in low
            or "/api/streams" in low
            # No player to look inside: the stream itself, whatever its name
            # (VixSrc, some Xpass rows). A web page is refused further down.
            or not player.is_supported(u)
        )
        if is_direct_stream:
            stream_url = u
            probe_headers = headers
        else:
            stream_url = player.get_hls_link(u, headers)
            if stream_url and stream_url.startswith("/"):
                stream_url = "https://" + u.split("/")[2] + stream_url
            if not stream_url:
                return out
            probe_headers = _proxy_request_headers(u, player_config, False, headers)
            # A player embed can resolve to a DASH manifest even when the
            # embed URL itself didn't contain ".mpd".
            is_dash = is_dash or ".mpd" in stream_url.split("?")[0].lower()
        # Merge resolver-learned headers (Vidzy gate cookie, etc.).
        try:
            probe_headers = {**probe_headers,
                             **player.get_stream_headers(stream_url)}
        except Exception:
            pass
        # IMPORTANT: the quality menu has just resolved this embed. Remember
        # the result for playback, otherwise the same embed is scraped a
        # second time when the user presses Enter. fsvid/vidzy rate-limit
        # that burst and answer with the /troll/ decoy — the user sees the
        # quality, then "Could not resolve stream URL". The 90 s resolution
        # TTL (and the proxy refresher) still handles expired tokens.
        if not is_direct_stream:
            try:
                with _resolve_lock:
                    _resolve_cache[u] = (stream_url, time.time())
                    if u != url:
                        _resolve_cache[url] = (stream_url, time.time())
            except Exception:
                pass
        # First, and briefly: the menu waits for the slowest of them all.
        if stream_is_dead(stream_url, probe_headers, timeout=min(8, timeout)):
            return out
        _note_alive(stream_url)
        probe = _probe_stream(stream_url, probe_headers, timeout=timeout)
        if not probe.get("blocked"):
            _keep_probe(stream_url, probe)
        blocked = probe.get("blocked")
        if blocked == "cloudflare":
            out["blocked"] = True
            return out

        variants = probe.get("variants", [])
        # One bitrate PER resolution (variants are already de-duped per
        # resolution by _probe_stream). Each variant's bandwidth is the
        # minimum link speed to play THAT quality — never summed.
        best = {}
        for v in variants:
            h, bw = v.get("height"), v.get("bandwidth") or 0
            if h and (h not in best or bw > best[h]):
                best[h] = bw
        out["qualities"] = [
            {"height": h, "mbps": round(best[h] / 1_000_000, 1)}
            for h in sorted(best, reverse=True)
        ]
        # Single-quality / direct stream (no HLS master variants) : ask
        # ffprobe for the real resolution + bitrate. Skip it when the master
        # was access-blocked (e.g. vidmoly's CDN 403 anti-leech) — ffprobe
        # would 403 too, so don't burn the timeout.
        if not out["qualities"] and not blocked:
            # DASH manifests are XML: parse resolution/bandwidth directly,
            # forwarding the signed cookies (Vidlink). HLS/direct MP4 still
            # fall back to ffprobe (throttled hosts may need 12-18 s; the
            # menu's TOTAL wait is capped by the caller's analysis budget).
            if is_dash:
                out["qualities"] = _probe_dash(
                    stream_url, probe_headers, timeout=timeout
                )
            if not out["qualities"]:
                q = _ffprobe_quality(stream_url, probe_headers, timeout=timeout)
                if q:
                    out["qualities"] = [q]
                    if q.get("duration"):
                        out["duration"] = q["duration"]
        # Keep what's needed to estimate episode duration later (one media
        # playlist holds the same EXTINF total for every variant), so the
        # batch-download menu can show an approximate size per episode without
        # re-resolving the player.
        out["stream_url"] = stream_url
        out["probe_headers"] = probe_headers
        if variants:
            out["variant_uri"] = variants[0].get("uri")
        # Short provenance: lets the quality menu flag a 30 s ad and lets
        # playback/download reject it, instead of showing "720p ~1.0 Mbps"
        # for what is actually a placeholder. ANY HLS-ish provider may point
        # to an extension-less manifest (xtremestream: /player/xs1.php?data=…),
        # so probe whenever the URL isn't a plain video file.
        if not is_dash and not str(
                stream_url.split("?")[0]).lower().endswith(_DIRECT_MEDIA_EXTS):
            try:
                _dur, _short = _expected_hls_info(
                    stream_url, probe_headers, timeout=min(8, timeout)
                )
                if _dur:
                    out["duration"] = round(float(_dur), 1)
            except Exception:
                pass
        out["ok"] = True
    except Exception:
        return out
    return out


# ─── Player-analysis cache ────────────────────────────────────────
# The quality menu analyses every player of an episode; without a cache,
# leaving and re-entering the same episode re-runs the whole extraction
# (slow hosts: 5-20 s each). Successful results are stable for a while;
# failures are retried sooner so a recovered host comes back.
_quality_cache: Dict[tuple, tuple] = {}
_quality_lock = _threading.Lock()
_QUALITY_TTL_OK = 300.0
_QUALITY_TTL_FAIL = 120.0


def analyze_stream_quality(url: str, headers: dict = None, timeout: int = 20) -> dict:
    """Cached wrapper around the extractor probe (TTL 10 min / 2 min on fail)."""
    headers = headers or {}
    key = (url, headers.get("Referer", ""))
    now = time.time()
    with _quality_lock:
        ent = _quality_cache.get(key)
    if ent is not None:
        age = now - ent[1]
        ttl = _QUALITY_TTL_OK if ent[0].get("ok") else _QUALITY_TTL_FAIL
        if age < ttl:
            return dict(ent[0])
    out = _analyze_stream_quality_uncached(url, headers, timeout=timeout)
    with _quality_lock:
        _quality_cache[key] = (dict(out), time.time())
        if len(_quality_cache) > 300:  # bound memory on long sessions
            oldest = sorted(_quality_cache.items(), key=lambda kv: kv[1][1])[:100]
            for k, _ in oldest:
                _quality_cache.pop(k, None)
    return out


def estimate_episode_seconds(info: dict) -> float | None:
    """
    Best-effort episode duration (seconds) from an HLS media playlist : sum its
    ``#EXTINF`` segment durations. One small text fetch, no ffprobe. Returns
    None for direct (non-HLS) files or on any failure.
    """
    if not info:
        return None
    media_url = info.get("variant_uri") or info.get("stream_url")
    if not media_url:
        return None
    low = media_url.split("?")[0].lower()
    if low.endswith((".mp4", ".mkv", ".avi", ".webm", ".mov")):
        return None  # would need ffprobe; not worth it for a size estimate
    try:
        import m3u8 as _m3u8

        # Reuse this thread's persistent session (don't close it — it's shared).
        sess = shared_session()
        headers = info.get("probe_headers") or {}
        text = _safe_probe_text(sess, media_url, headers, timeout=10)
        if text is None:
            return None
        # If we landed on a master, descend into its first media playlist.
        if "#EXT-X-STREAM-INF" in text:
            obj = _m3u8.loads(text, uri=media_url)
            if obj.playlists:
                media_url = obj.playlists[0].absolute_uri
                text = _safe_probe_text(sess, media_url, headers, timeout=10)
                if text is None:
                    return None
        total = 0.0
        for line in text.splitlines():
            if line.startswith("#EXTINF:"):
                try:
                    total += float(line[8:].split(",", 1)[0])
                except ValueError:
                    pass
        return total or None
    except Exception:
        return None


def format_quality_label(info: dict) -> str:
    """
    Each quality with ITS OWN minimum bitrate, e.g.
    '1080p ~5.0 · 720p ~2.5 · 480p ~0.8 Mbps'. Not a sum.
    '✗' = unresolved, '🔒' = Cloudflare, 'direct' = single/non-HLS.
    """
    if not info or not info.get("ok"):
        return "✗" if not (info or {}).get("blocked") else "🔒"
    if is_likely_ad_placeholder(info):
        # e.g. a 30 s ad served by uqload: show it instead of a fake quality.
        return f"⚠ {info.get('duration')}s"
    qs = info.get("qualities") or []
    if not qs:
        return "✓"  # resolves, but resolution/bitrate couldn't be read
    any_mbps = any(q.get("mbps") for q in qs)
    parts = [
        f"{q['height']}p ~{q['mbps']:.1f}" if q.get("mbps") else f"{q['height']}p"
        for q in qs[:4]
    ]
    return " · ".join(parts) + (" Mbps" if any_mbps else "")


PLAYERS: Dict[str, Dict[str, str]] = {
    "mpv": {"display": "mpv"},
    "vlc": {"display": "vlc"},
    "android": {"display": "android (mpv-android / VLC)"},
    "browser": {"display": "browser"},
    "download": {"display": "download"},
    "manual": {"display": "manual"},
}


def _android_download_dir() -> str:
    """On Android, prefer the shared /sdcard/Download (visible in the gallery /
    file manager) when it's reachable, else the home Downloads folder."""
    for cand in ("/sdcard/Download", os.path.expanduser("~/storage/downloads")):
        parent = os.path.dirname(cand)
        if os.path.isdir(cand) or os.path.isdir(parent):
            return os.path.join(cand, "FreeFlix")
    return os.path.expanduser("~/Downloads/FreeFlix")


try:
    from . import platform_android as _pa
    _ON_ANDROID = _pa.is_android()
except Exception:
    _ON_ANDROID = False

def _default_download_dir() -> str:
    """The OS's real Downloads known folder + FreeFlix.

    ``~/Downloads`` is wrong on Windows when OneDrive (or a locale-specific
    folder) redirects Downloads; platformdirs asks the shell for CSIDL_DOWNLOADS,
    so the app writes where Explorer and the user actually look.
    """
    try:
        from platformdirs import user_downloads_dir
        base = user_downloads_dir()
    except Exception:
        base = os.path.expanduser("~/Downloads")
    if not base:
        base = os.path.expanduser("~/Downloads")
    return os.path.join(base, "FreeFlix")


DOWNLOAD_DIR = (_android_download_dir() if _ON_ANDROID
                else _default_download_dir())
TEMP_DIR = os.path.join(DOWNLOAD_DIR, ".temp")
_TEMP_HIDDEN = False


def _hide_windows_temp_dir() -> None:
    """Mark ``.temp`` Hidden on Windows (dot-prefix is not special there).

    Without the attribute Explorer and OneDrive show/sync gigabytes of
    in-progress fragments; POSIX already hides dotfolders.
    """
    global _TEMP_HIDDEN
    if _TEMP_HIDDEN or not _is_windows():
        return
    try:
        import ctypes
        attrs = ctypes.windll.kernel32.GetFileAttributesW(TEMP_DIR)
        if attrs != 0xFFFFFFFF and not (attrs & 0x2):
            ctypes.windll.kernel32.SetFileAttributesW(TEMP_DIR, attrs | 0x2)
        _TEMP_HIDDEN = True
    except Exception:
        pass


def _download_out_dir(subfolder: str = None) -> str:
    """Final destination for a download (season subfolder aware).

    The season folder gets its own budget (leaving room for the episode file)
    so a long OneDrive Downloads path + long series name cannot push the
    final path over the Windows MAX_PATH limit.
    """
    if subfolder:
        return os.path.join(
            DOWNLOAD_DIR,
            _sanitize_filename(
                subfolder, max_len=_path_budget(DOWNLOAD_DIR, reserve=64)),
        )
    return DOWNLOAD_DIR


def _path_budget(base_dir: str, reserve: int = 24) -> int:
    """Filename length budget that keeps a full Windows path under MAX_PATH.

    ``_sanitize_filename`` caps names at 200 chars, but a long OneDrive
    Downloads path + season folder + title can still exceed 260 and make every
    download fail with error 206. Keep ~240 bytes for the directory + file.
    """
    if not _is_windows():
        return 200
    budget = 240 - len(os.path.abspath(base_dir)) - 1 - reserve
    return max(40, min(200, budget))


def _download_stem(title: str, subfolder: str = None) -> str:
    """Sanitized filename stem, path-length aware on Windows."""
    return _sanitize_filename(
        title, max_len=_path_budget(_download_out_dir(subfolder)))


def get_player_display(code: str, default: str = "manual") -> str:

    return PLAYERS.get(code, {}).get("display", default)


def get_all_players():

    return [(code, f"{player['display']}") for code, player in PLAYERS.items()]


def _managed_tool_path(name: str) -> str | None:
    """Path of a FreeFlix self-managed binary (``setup_assistant`` bin dir).

    The managed dir is deliberately NOT added to PATH, and on Windows the
    first-run setup downloads mpv.exe / ffmpeg.exe there. Resolving players
    and tools through ``shutil.which()`` alone therefore reported them as
    missing ("mpv is not installed or not in PATH") even though the binary
    was installed — the Windows playback bug. Windows executables also carry a
    ``.exe`` suffix that a bare ``_managed_bin("mpv")`` lookup never matches.
    """
    try:
        from .setup_assistant import _managed_bin
    except Exception:
        return None
    names = [name]
    if _is_windows() and not name.lower().endswith(".exe"):
        # The managed dir stores the real Windows executable: mpv.exe.
        names = [name + ".exe", name]
    for cand_name in names:
        try:
            cand = _managed_bin(cand_name)
            if cand.is_file():
                return str(cand)
        except OSError:
            continue
    return None


def get_vlc_path():
    """
    Find the VLC executable path.

    Returns:
        Path to VLC executable if found, None otherwise
    """
    # Check PATH first
    path = shutil.which("vlc")
    if path:
        return path

    # PATH can be stale/absent (Windows winget shims, pythonw launches…); the
    # self-managed dir is a first-class install location.
    managed = _managed_tool_path("vlc")
    if managed:
        return managed

    if platform.system() == "Windows":
        # Check Registry
        try:
            import winreg

            for key_path in [
                r"SOFTWARE\VideoLAN\VLC",
                r"SOFTWARE\WOW6432Node\VideoLAN\VLC",
            ]:
                try:
                    with winreg.OpenKey(winreg.HKEY_LOCAL_MACHINE, key_path) as key:
                        install_dir = winreg.QueryValueEx(key, "InstallDir")[0]
                        exe_path = os.path.join(install_dir, "vlc.exe")
                        if os.path.exists(exe_path):
                            return exe_path
                except FileNotFoundError:
                    continue
        except Exception:
            pass

        # Check common paths
        common_paths = [
            os.path.expandvars(r"%ProgramFiles%\VideoLAN\VLC\vlc.exe"),
            os.path.expandvars(r"%ProgramFiles(x86)%\VideoLAN\VLC\vlc.exe"),
        ]
        for p in common_paths:
            if os.path.exists(p):
                return p

    return None


def get_mpv_path():
    """
    Find the mpv executable.

    Windows notes:
      * ``shinchiro.mpv`` / ``mpv-player.mpv-CI.MSVC`` install a real
        ``mpv.exe`` CLI; use those first.
      * ``mpv.net`` only ships ``mpvnet.exe`` (a GUI wrapper) and is kept as
        a last resort, because some mpv CLI flags (stdin playback, IPC,
        ``--config-dir``) are not guaranteed to behave the same there.

    Returns the executable path, or None if not found.
    """
    # 1. Real mpv CLI on PATH.
    p = shutil.which("mpv")
    if p:
        return p

    # 1b. FreeFlix's own managed install (Windows first-run downloads mpv.exe
    # into a dir that is NOT on PATH; without this the app claimed mpv was
    # missing and no stream could be played).
    managed = _managed_tool_path("mpv")
    if managed:
        return managed

    if platform.system() == "Windows":
        candidates = [
            os.path.expandvars(r"%LOCALAPPDATA%\Microsoft\WinGet\Links\mpv.exe"),
            os.path.expandvars(r"%ProgramFiles%\mpv\mpv.exe"),
            os.path.expandvars(r"%LOCALAPPDATA%\Programs\mpv\mpv.exe"),
            os.path.expandvars(r"%USERPROFILE%\scoop\apps\mpv\current\mpv.exe"),
            os.path.expandvars(r"%ProgramData%\chocolatey\bin\mpv.exe"),
        ]
        for c in candidates:
            if os.path.exists(c):
                return c

        # Winget portable installs live under a versioned package folder and
        # are not always linked into Links\ (e.g. when PATH was not refreshed).
        winget_root = os.path.expandvars(
            r"%LOCALAPPDATA%\Microsoft\WinGet\Packages")
        for pattern in (
            "shinchiro.mpv*",
            "mpv-player.mpv-CI.MSVC*",
            "mpv.net*",
        ):
            for found in glob.glob(
                os.path.join(winget_root, pattern, "**", "mpv.exe"),
                recursive=True,
            ):
                return found

    # 2. mpv.net's GUI binary (last resort; still accepts most mpv flags).
    p = shutil.which("mpvnet")
    if p:
        return p

    if platform.system() == "Windows":
        mpvnet_candidates = [
            os.path.expandvars(
                r"%LOCALAPPDATA%\Microsoft\WinGet\Links\mpvnet.exe"),
            os.path.expandvars(r"%ProgramFiles%\mpv.net\mpvnet.exe"),
            os.path.expandvars(
                r"%LOCALAPPDATA%\Programs\mpv.net\mpvnet.exe"),
        ]
        for c in mpvnet_candidates:
            if os.path.exists(c):
                return c

    return None


def _resolve_or_install(player_name: str):
    """
    Resolve a player's executable. If it's missing, offer to install it
    (mpv / vlc) via the OS package manager, then re-resolve. Returns the
    path or None.
    """
    def _resolve():
        if player_name == "vlc":
            return get_vlc_path()
        if player_name == "mpv":
            return get_mpv_path()
        return shutil.which(player_name)

    exe = _resolve()
    if exe:
        return exe

    if player_name in ("mpv", "vlc"):
        print_warning(f"{player_name} {t('is not installed.')}")
        try:
            from . import setup_assistant
            if setup_assistant.install_media_player(player_name):
                exe = _resolve()
        except Exception:
            pass
    return exe


def _run_with_data_meter(cmd, env=None, quiet=False):
    """
    Launch the player (proxy mode) and report the TOTAL data consumed once
    it exits. We deliberately do NOT print a live counter during playback :
    mpv writes its own status lines to the same terminal, and a competing
    \\r line garbles both. So the player's output stays clean, and we print
    the total on a fresh line afterwards.

    `quiet` hides the player's console spam (VLC floods stderr with libav /
    libva / codec chatter the user doesn't want).
    """
    from .icons import icon
    from . import proxy

    proxy.reset_bytes_counter()
    out = subprocess.DEVNULL if quiet else None
    from .procenv import child_env
    rc = subprocess.run(cmd, env=child_env(env), stdout=out, stderr=out,
                        **_no_console_window()).returncode
    # mpv/vlc may leave terminal focus/mouse reporting enabled — reset it so the
    # next menu doesn't misread a focus event as a stray Esc. Then purge any
    # keys hammered during playback so they don't leak into the next screen.
    from .cli_utils import disable_terminal_reports, flush_input_settled
    disable_terminal_reports()
    flush_input_settled()

    total = proxy.get_bytes_served() / (1024 * 1024)
    if total > 0:
        print_info(f"{icon('stats')} {t('Data used')}: {total:.1f} MB")
    # mpv exit code 4 = "quit due to a signal" (Ctrl+C in the video window) —
    # a normal stop, not a failure. Treating it as an error showed the
    # "player failed" menu after a successful playback.
    _is_mpv = "mpv" in os.path.basename(str(cmd[0])).lower() if cmd else False
    if rc != 0 and not (_is_mpv and rc == 4):
        raise subprocess.CalledProcessError(rc, cmd)
    return rc


def handle_player_error(context: str = "player") -> int:
    """
    Handle player errors and ask user what they want to do.

    Args:
        context: Context of the error (default: "player")

    Returns:
        User's choice index: 0 = try another, 1 = back
    """
    if context == "player":
        _msg = t("The player failed. What would you like to do?")
    else:
        _msg = f"{t('The')} {context} {t('failed. What would you like to do?')}"
    return select_from_list(
        [t("Try another player"), t("← Back")],
        _msg, inline=True,
    )


def _stable_temp_dir(safe_title: str, subfolder: str = None) -> str:
    """
    Return a *deterministic* temp dir for download fragments, enabling
    yt-dlp resume on re-launch. The directory is **hidden** (``.temp/``)
    so it never shows up in My Downloads.

    Namespacé par subfolder : deux saisons avec les mêmes noms d'épisodes
    (ex. deux "Episode 1" en batch parallèle) ne mélangent plus fragments
    ni resume-meta. Déterministe → le resume inter-sessions survit.
    """
    key = safe_title if not subfolder else (
        _sanitize_filename(subfolder) + "__" + safe_title)
    limit = _path_budget(TEMP_DIR, reserve=48)
    d = os.path.join(TEMP_DIR, key[:limit])
    os.makedirs(d, exist_ok=True)
    _hide_windows_temp_dir()
    return d


_RESUME_META = ".freeflix-resume.json"


_SENSITIVE_HEADERS = {"cookie", "authorization", "proxy-authorization",
                      "x-api-key", "x-auth-token"}


def _redact_headers(headers: dict) -> dict:
    """Drop credentials before a header set is written to disk."""
    if not isinstance(headers, dict):
        return {}
    return {k: v for k, v in headers.items()
            if str(k).lower() not in _SENSITIVE_HEADERS}


def _write_resume_meta(frag_tmp: str, **fields) -> None:
    """Persist what's needed to resume this download later (kept in .temp/,
    deleted with the dir on success).

    Signed cookies / Authorization headers are stripped: the metadata is a
    plain JSON file under ~/Downloads and must never contain live credentials.
    The file is written 0600.
    """
    if "headers" in fields:
        fields["headers"] = _redact_headers(fields.get("headers") or {})
    path = os.path.join(frag_tmp, _RESUME_META)
    try:
        fd = os.open(path, os.O_WRONLY | os.O_CREAT | os.O_TRUNC, 0o600)
        with os.fdopen(fd, "w", encoding="utf-8") as f:
            json.dump(fields, f)
    except Exception:
        pass


def _partial_size_mb(d: str) -> float:
    """MB already on disk for a temp dir (its largest file)."""
    best = 0
    try:
        for n in os.listdir(d):
            if n == _RESUME_META:
                continue
            p = os.path.join(d, n)
            if os.path.isfile(p):
                best = max(best, os.path.getsize(p))
    except OSError:
        pass
    return best / (1024 * 1024)


def _hls_percent(d: str):
    """For yt-dlp HLS, derive % from the .ytdl resume state (fragment index)."""
    try:
        for n in os.listdir(d):
            if n.endswith(".ytdl"):
                with open(os.path.join(d, n), encoding="utf-8") as f:
                    data = json.load(f)
                dl = data.get("downloader", {}) or {}
                cur = (dl.get("current_fragment", {}) or {}).get("index")
                total = dl.get("fragment_count")
                if cur and total:
                    return min(99, int(cur / total * 100))
    except Exception:
        pass
    return None


def list_interrupted_downloads() -> list:
    """
    Scan the hidden .temp/ for interrupted downloads (a partial file + a stored
    resume-meta). Returns dicts: {title, percent|None, size_mb, dir, meta}.
    """
    out = []
    if not os.path.isdir(TEMP_DIR):
        return out
    try:
        for name in sorted(os.listdir(TEMP_DIR)):
            d = os.path.join(TEMP_DIR, name)
            meta_p = os.path.join(d, _RESUME_META)
            if not os.path.isdir(d) or not os.path.isfile(meta_p):
                continue
            try:
                with open(meta_p, encoding="utf-8") as f:
                    meta = json.load(f)
            except Exception:
                meta = {}
            out.append({
                "title": meta.get("title", name),
                "percent": _hls_percent(d),
                "size_mb": _partial_size_mb(d),
                "dir": d,
                "meta": meta,
            })
    except OSError:
        pass
    return out


def cleanup_temp(orphan_age_h: float = 24.0, stale_age_days: float = 14.0) -> int:
    """
    Housekeeping for the hidden .temp/ download-staging dir so crashed / aborted
    downloads don't accumulate forever :
      • orphaned dirs (no resume-meta — an interrupted move / crashed run) are
        removed once older than `orphan_age_h` hours,
      • resumable dirs (with meta) are kept, but purged once older than
        `stale_age_days` days (an abandoned resume the user never came back to),
      • stray files sitting directly in .temp/ are removed.
    Returns the number of entries deleted. Safe to call from a daemon thread at
    startup ; never raises.
    """
    if not os.path.isdir(TEMP_DIR):
        return 0
    now = time.time()
    removed = 0
    try:
        entries = os.listdir(TEMP_DIR)
    except OSError:
        return 0
    for name in entries:
        path = os.path.join(TEMP_DIR, name)
        try:
            if os.path.isfile(path):
                # stray file (not a staging dir) → remove
                os.remove(path)
                removed += 1
                continue
            if not os.path.isdir(path):
                continue
            has_meta = os.path.isfile(os.path.join(path, _RESUME_META))
            age_s = now - os.path.getmtime(path)
            if has_meta:
                if age_s > stale_age_days * 86400:
                    shutil.rmtree(path, ignore_errors=True)
                    removed += 1
            else:
                if age_s > orphan_age_h * 3600:
                    shutil.rmtree(path, ignore_errors=True)
                    removed += 1
        except OSError:
            continue
    # Temporary subtitle files (freeflix_sub_*) live in the SYSTEM temp dir,
    # not in .temp/: sweep the stale ones so streaming sessions don't leak
    # files forever. Old enough that a still-running player can't need them.
    try:
        sys_tmp = tempfile.gettempdir()
        for name in os.listdir(sys_tmp):
            if not name.startswith(("freeflix_sub_", "freeflix_os_")):
                continue
            p = os.path.join(sys_tmp, name)
            try:
                if os.path.isfile(p) and now - os.path.getmtime(p) > orphan_age_h * 3600:
                    os.unlink(p)
                    removed += 1
            except OSError:
                pass
    except OSError:
        pass
    return removed


def resume_download(meta: dict) -> bool:
    """Re-run a download from stored resume-meta. The stable .temp dir + aria2
    --continue / yt-dlp .ytdl make it pick up where it stopped (works while the
    stream URL is still valid). Returns True on completion."""
    if not meta or not meta.get("stream_url"):
        return False
    return _download_stream(
        stream_url=meta["stream_url"],
        referer=meta.get("referer", ""),
        user_agent=meta.get("user_agent", ""),
        title=meta.get("title", "video"),
        is_mp4=meta.get("is_mp4", False),
        quality=meta.get("quality"),
        subfolder=meta.get("subfolder"),
        headers=meta.get("headers") or {},
    )


def _dedupe_title_segments(title: str) -> str:
    """
    Collapse repeated ' - ' segments in a title, so a movie that arrives as
    ``"Meilleurs ennemis - Movie - Meilleurs ennemis"`` becomes
    ``"Meilleurs ennemis - Movie"``. Keeps the first occurrence of each segment
    (case-insensitive), preserving order.
    """
    if " - " not in title:
        return title
    seen = set()
    out = []
    for seg in title.split(" - "):
        key = seg.strip().lower()
        if key and key in seen:
            continue
        seen.add(key)
        out.append(seg)
    return " - ".join(out)


_WINDOWS_RESERVED = re.compile(
    r"^(con|prn|aux|nul|com[1-9]|lpt[1-9])(\..*)?$", re.I)


def _sanitize_filename(name: str, max_len: int = 200) -> str:
    """Make a string safe to use as a filename across filesystems.

    Also covers the Windows-only traps: reserved device names (CON, NUL,
    COM1…), trailing dots/spaces, and control characters. A 200-char cap keeps
    the full path under the legacy MAX_PATH limit for the usual
    ``Downloads/FreeFlix/<season>/`` depth.
    """
    name = _dedupe_title_segments(name)
    cleaned = re.sub(r'[<>:"/\\|?*\x00-\x1f]', "_", name)
    cleaned = re.sub(r"\s+", " ", cleaned).strip(" .")
    if _WINDOWS_RESERVED.match(cleaned):
        cleaned = "_" + cleaned
    if not cleaned:
        cleaned = "video"
    return cleaned[:max_len].rstrip(" .")


def clean_season_title(series_title: str, season_title: str) -> str:
    """Remove the series name from the start of a season title."""
    series_title = (series_title or "").strip()
    season_title = (season_title or "").strip()
    cleaned = season_title.replace(series_title, "", 1).strip(" -") if series_title else season_title
    return cleaned if cleaned else season_title


def download_subfolder(series_title: str, season_title: str) -> str:
    """Season folder name for batch downloads, never duplicating the series.

    French-Stream passes the *season page title* ("FROM - Saison 1") as BOTH
    ``series_title`` and ``season_title``. The old
    ``f"{series_title} - {clean_season}"`` then built
    ``"FROM - Saison 1 - FROM - Saison 1"``: ugly, long (Windows MAX_PATH) and
    impossible to match again from the badges. This keeps a single copy:
      * ("FROM", "FROM - Saison 1")      -> "FROM - Saison 1"
      * ("FROM - Saison 1", same)        -> "FROM - Saison 1"
      * ("FROM", "Saison 4")             -> "FROM - Saison 4"
      * ("Blade Runner", "Movie")        -> "Blade Runner - Movie"
    """
    series = (series_title or "").strip()
    season = (season_title or "").strip()
    if not season:
        return series
    # The season title already carries the show name? Use it as-is instead of
    # prefixing it a second time.
    if not series or season.lower().startswith(series.lower()):
        return season
    return f"{series} - {season}"


def clean_episode_title(series_title: str, season_title: str, episode_title: str) -> str:
    """
    Remove *series_title* and *season_title* from the start of *episode_title*
    when the episode title already embeds the full path (e.g. Coflix returns
    ``"FROM - Saison 4 - Episode 7"`` instead of just ``"Episode 7"``).

    Strips series first, then the (already-cleaned) season part.
    """
    ep = episode_title
    if ep.lower().startswith(series_title.lower()):
        ep = ep[len(series_title):].strip(" -")
    clean_season = clean_season_title(series_title, season_title)
    if ep.lower().startswith(clean_season.lower()):
        ep = ep[len(clean_season):].strip(" -")
    return ep if ep else episode_title


def _episode_window_title(series_title, season_title, episode_title) -> str:
    """The exact title used for the player window AND the resume/watched key —
    the single source of truth so badges match what playback stores."""
    cs = clean_season_title(series_title, season_title or "")
    ce = clean_episode_title(series_title, season_title or "", episode_title or "")
    return f"{series_title} - {cs} - {ce}"


def episode_badges(series_title, season_title, episode_title) -> str:
    """
    Trailing badges for an episode row in the lists:
      24min duration (when known) · ⬇ downloaded · ▸NNm resume · ✓ watched
    Returns "" when there's nothing to show. Cheap (a hash + a couple lookups).
    """
    import hashlib
    wt = _episode_window_title(series_title, season_title, episode_title)
    key = hashlib.md5(wt.encode("utf-8")).hexdigest()
    tags = []
    dur = tracker.get_episode_duration(key)
    if dur and dur > 0:
        tags.append(f"{int(dur // 60)}min")
    if is_already_downloaded(wt) or is_already_downloaded(
        clean_episode_title(series_title, season_title or "", episode_title or ""),
        download_subfolder(series_title, season_title or ""),
    ):
        tags.append(icon("arrow_down"))
    pos = tracker.get_episode_position(key)
    if pos and pos > 30:
        tags.append(f"▸{int(pos // 60)}m")
    elif tracker.is_episode_watched(key):
        tags.append("✓")
    return ("  " + " ".join(tags)) if tags else ""


def episode_progress(series_title, season_title, episode_title):
    """Return (position_seconds, duration_seconds) for an episode's resume, or
    (None, None). Used to draw the home-screen progress bars."""
    import hashlib
    wt = _episode_window_title(series_title, season_title, episode_title)
    key = hashlib.md5(wt.encode("utf-8")).hexdigest()
    return tracker.get_episode_position(key), tracker.get_episode_duration(key)


def _mpv_position_args(title: str):
    """
    Return extra CLI args for mpv to enable position tracking via the
    autoflix_position.lua script, plus the out-file path and key the
    Python side will read back after mpv exits.

    Returns (args_list, position_file_path, key) or ([], None, None)
    if no saved position needs restoring AND no key can be built.
    """
    import hashlib
    import uuid

    if not title or title == "FreeFlix Stream":
        return [], None, None

    key = hashlib.md5(title.encode("utf-8")).hexdigest()
    out_path = os.path.join(
        tempfile.gettempdir(), f"freeflix-pos-{uuid.uuid4().hex}.txt"
    )

    args = [f"--script-opts=freeflix-key={key},freeflix-out={out_path}"]
    about = _LAST_PLAYBACK.get("about") or {}
    args.append(f"--script-opts-append=freeflix-lang={tracker.get_language() or 'en'}")
    if about.get("series"):
        name = f"{about['source']}|{about['series']}".lower()
        args.append("--script-opts-append=freeflix-series="
                    + hashlib.md5(name.encode("utf-8")).hexdigest())
    if about.get("has_next"):
        args.append("--script-opts-append=freeflix-next=1")

    saved = tracker.get_episode_position(key)
    if saved and saved > 30:
        args.append(f"--start={saved:.2f}")
        print_info(f"{t('Resuming at')} {int(saved // 60)}m{int(saved % 60):02d}s")

    return args, out_path, key


def _save_mpv_position(out_path: str, key: str, completion_threshold: float = 0.95):
    """
    Read the position file written by autoflix_position.lua and update
    tracker. If the episode was watched past `completion_threshold` of
    its duration, clear the saved position (treated as fully watched).
    """
    if not out_path or not key or not os.path.exists(out_path):
        return

    pos = None
    dur = None
    try:
        with open(out_path, "r", encoding="utf-8") as f:
            for line in f:
                line = line.strip()
                if line.startswith("pos="):
                    try:
                        pos = float(line[4:])
                    except ValueError:
                        pass
                elif line.startswith("dur="):
                    try:
                        dur = float(line[4:])
                    except ValueError:
                        pass
    except OSError:
        pass
    finally:
        try:
            os.unlink(out_path)
        except OSError:
            pass

    if pos is None:
        return

    if dur and dur > 0:
        tracker.set_episode_duration(key, dur)   # for the home progress bar
    if dur and dur > 0 and (pos / dur) >= completion_threshold:
        tracker.clear_episode_position(key)
    elif pos > 30:
        tracker.set_episode_position(key, pos)


def _segment_finder():
    """Function giving the opening and the credits of the episode, or None."""
    about = dict(_LAST_PLAYBACK.get("about") or {})
    if not about.get("series"):
        return None

    def _find(duration):
        from . import skip
        if skip.episode_number(about["episode"]) is None:
            return []
        found = skip.segments(about["source"], about["series"],
                              about["season"], about["episode"], duration)
        # Nobody described the credits: offer the next episode at the end.
        if (about.get("has_next") and duration > 600
                and not any(s["kind"] == "outro" for s in found)):
            found.append({"kind": "outro", "start": duration - 35,
                          "end": duration})
        return found

    return _find


def _after_mpv(monitor, key: str) -> None:
    """Keep what the viewer did in mpv for the flow of episodes."""
    if not monitor:
        return
    _LAST_PLAYBACK["finished"] = monitor.finished_naturally()
    if not getattr(monitor, "next_requested", False):
        return
    _LAST_PLAYBACK["next"] = True
    # Left during the credits: the episode is over, nothing to resume.
    # The monitor only looks every ten seconds; the file knows the last one.
    pos = max(monitor.last_pos or 0, tracker.get_episode_position(key) or 0)
    dur = monitor.last_dur
    if key and pos and dur and pos / dur >= 0.8:
        tracker.clear_episode_position(key)


def _mpv_ipc_args(key: str):
    """
    Set up mpv's JSON IPC so we can save the position LIVE (survives a crash,
    unlike the lua-on-exit file) and learn WHY mpv stopped (eof vs quit — used
    for auto-play-next). Returns (cli_args, monitor) ; ([], None) if unavailable.

    Strictly additive : the lua-file path stays the authoritative fallback, so
    if IPC isn't supported the resume still works exactly as before.
    """
    if not key:
        return [], None
    try:
        from . import mpv_ipc
    except Exception:
        return [], None

    path = mpv_ipc.make_ipc_path()
    kept = None

    def _save(pos, dur):
        nonlocal kept
        if pos is None:
            return
        # The player is asked every ten seconds for the credits. The history is
        # written every half minute: only a crash needs this copy.
        if kept is not None and abs(pos - kept) < 25 and not (
                dur and pos / dur >= 0.95):
            return
        kept = pos
        try:
            if dur and dur > 0:
                tracker.set_episode_duration(key, dur)   # for the home progress bar
            if dur and dur > 0 and (pos / dur) >= 0.95:
                tracker.clear_episode_position(key)
            elif pos > 30:
                tracker.set_episode_position(key, pos)
        except Exception:
            pass

    try:
        mon = mpv_ipc.PlaybackMonitor(path, on_position=_save, poll=10.0,
                                      find_segments=_segment_finder())
    except Exception:
        return [], None
    return [f"--input-ipc-server={path}"], mon


def _sweep_download_litter():
    """Remove leftover HLS fragment / temp clutter (the `*-Frag*`, `*.aria2`,
    `*.frag.urls` files the old aria2c-per-fragment path left behind) so the
    download folder stays clean. These patterns are never a finished file."""
    import glob
    try:
        for pat in ("*-Frag*", "*.aria2", "*.frag.urls"):
            for p in glob.glob(os.path.join(DOWNLOAD_DIR, pat)):
                try:
                    os.remove(p)
                except OSError:
                    pass
    except Exception:
        pass


# Headers that must not be forwarded to a downloader: they describe the
# probe request (Range/Content-Length/Connection) and would break a full file.
_DOWNLOAD_SKIP_HEADERS = {
    "host", "content-length", "connection", "accept-encoding",
    "range", "if-range",
}


def _tool_works(path: str) -> bool:
    """True when a downloader binary actually runs (`--version`), not just
    exists on PATH. Windows users can end up with a stale/broken yt-dlp shim;
    checking first turns a cryptic download failure into a clear install hint."""
    if not path:
        return False
    try:
        return subprocess.run(
            [path, "--version"], capture_output=True, timeout=8
        ).returncode == 0
    except Exception:
        return False


def _install_hint(*tools: str) -> str:
    """Platform-appropriate installer command for a missing downloader."""
    if os.name == "nt":
        ids = {
            "mpv": "shinchiro.mpv",
            "vlc": "VideoLAN.VLC",
            "yt-dlp": "yt-dlp.yt-dlp",
            "ffmpeg": "Gyan.FFmpeg",
            "aria2": "aria2.aria2",
            "aria2c": "aria2.aria2",
        }
        return "winget install " + " ".join(ids.get(x, x) for x in tools)
    if sys.platform == "darwin":
        return "brew install " + " ".join(tools)
    # Linux: show the command for THIS distro, not Fedora's by default.
    pkg_names = [{"aria2c": "aria2", "yt-dlp": "yt-dlp"}.get(x, x)
                 for x in tools]
    if shutil.which("dnf") or shutil.which("yum"):
        return "sudo dnf install " + " ".join(pkg_names)
    if shutil.which("pacman"):
        return "sudo pacman -S --needed " + " ".join(pkg_names)
    if shutil.which("zypper"):
        return "sudo zypper install " + " ".join(pkg_names)
    return "sudo apt install " + " ".join(pkg_names)


def _resolve_tool(name: str) -> str | None:
    """PATH first, then FreeFlix's self-managed bin dir (Windows installs often
    live outside PATH; the setup gate already considers them installed)."""
    found = shutil.which(name)
    if found:
        return found
    return _managed_tool_path(name)


def m3u8_has_variants(text: str) -> bool:
    """True when a playlist text is a MASTER (variants), not a media list.

    #EXT-X-STREAM-INF is the canonical marker, but a variant URI line can be
    parsed by the m3u8 library even when a host emits a slightly different
    header. Prefer the library's own parse, with a text fallback.
    """
    if not text:
        return False
    if "#EXT-X-STREAM-INF" in text or "#EXT-X-MEDIA:" in text:
        return "#EXTM3U" in text[:4096]
    try:
        import m3u8 as _m3u8
        return bool(_m3u8.loads(text).playlists)
    except Exception:
        return False


def _expected_hls_info_uncached(stream_url: str, headers: dict = None,
                                timeout: int = 12):
    """``(expected_duration, shortest_segment)`` for a VOD HLS stream.

    The shortest segment gives the verification tolerance: a tolerance smaller
    than one segment is what makes a *missing* segment detectable. Returns
    ``(None, None)`` for live playlists, direct files, or probe failures.
    """
    if not stream_url:
        return (None, None)
    try:
        import m3u8 as _m3u8

        sess = shared_session()
        text = _safe_probe_text(sess, stream_url, headers or {},
                                timeout=timeout, sloppy=True)
        if not text or "#EXTM3U" not in text[:4096]:
            return (None, None)
        # A "#EXTM3U" without any variant IS a media playlist: parse it as-is.
        # Same for a master whose variants are all unusable.
        obj = None
        # m3u8 always fills `.playlists` for #EXT-X-STREAM-INF, but some
        # builds also expose variants without that tag in a direct child.
        if m3u8_has_variants(text):
            obj = _m3u8.loads(text, uri=stream_url)
            variants = sorted(
                obj.playlists,
                key=lambda p: (p.stream_info.bandwidth or 0),
                reverse=True,
            )
            for p in variants[:4]:
                try:
                    media = p.absolute_uri
                except Exception:
                    media = p.uri
                t2 = _safe_probe_text(sess, media, headers or {},
                                      timeout=timeout, sloppy=True)
                if t2 and "#EXTINF" in t2:
                    text = t2
                    obj = _m3u8.loads(t2, uri=media)
                    break
            else:
                obj = None
        if obj is None:
            if "#EXTINF" not in (text or ""):
                return (None, None)
            obj = _m3u8.loads(text, uri=stream_url)
        is_vod = bool(getattr(obj, "is_endlist", False)) or (
            (getattr(obj, "playlist_type", "") or "").upper() == "VOD"
        )
        if not is_vod:
            return (None, None)
        total = 0.0
        shortest = None
        for seg in getattr(obj, "segments", []) or []:
            try:
                dur = float(seg.duration or 0)
            except (TypeError, ValueError):
                continue
            if dur <= 0:
                continue
            total += dur
            if shortest is None or dur < shortest:
                shortest = dur
        if total <= 1.0:
            return (None, None)
        return (total, shortest)
    except Exception:
        return (None, None)


_hls_info_cache: dict = {}
_hls_info_lock = _threading.Lock()
_HLS_INFO_TTL = 180.0


def _expected_hls_info(stream_url: str, headers: dict = None,
                       timeout: int = 12):
    """Cached wrapper: quality analysis and the download both need the same
    playlist duration; fetching a 1100-segment playlist twice per episode was
    pure latency. Only successful VOD results are cached."""
    import time as _time
    try:
        key = (stream_url, tuple(sorted((headers or {}).items())))
    except Exception:
        key = (stream_url, ())
    now = _time.time()
    with _hls_info_lock:
        ent = _hls_info_cache.get(key)
        if ent and now - ent[0] < _HLS_INFO_TTL:
            return ent[1]
    result = _expected_hls_info_uncached(stream_url, headers, timeout)
    if result and result[0]:
        with _hls_info_lock:
            _hls_info_cache[key] = (now, result)
            if len(_hls_info_cache) > 256:
                for old in sorted(_hls_info_cache.items(),
                                  key=lambda kv: kv[1][0])[:64]:
                    _hls_info_cache.pop(old[0], None)
    return result


def _expected_hls_seconds(stream_url: str, headers: dict = None,
                          timeout: int = 12):
    """Expected duration of a VOD HLS stream (sum of ``#EXTINF``), or None."""
    return _expected_hls_info(stream_url, headers, timeout)[0]


def _remote_size(url: str, headers: dict = None, timeout: int = 12):
    """Announced size of a direct media file (HEAD, then a 1-byte Range GET)."""
    if not url or not str(url).lower().startswith(("http://", "https://")):
        return None
    try:
        host = (urllib.parse.urlparse(url).hostname or "").lower()
        if host in ("127.0.0.1", "localhost", "::1"):
            # Local proxy endpoint: its Content-Length reflects the player's
            # Range, not the real file size. Let the ffprobe check decide.
            return None
    except Exception:
        pass
    hdrs = dict(headers or {})
    try:
        sess = shared_session()
        r = sess.head(url, headers=hdrs, timeout=timeout)
        try:
            cl = r.headers.get("Content-Length") or r.headers.get("content-length")
            if r.status_code in (200, 206) and cl and str(cl).isdigit():
                size = int(cl)
                if size > 0:
                    return size
        finally:
            try:
                r.close()
            except Exception:
                pass
    except Exception:
        pass
    try:
        h2 = dict(hdrs)
        h2["Range"] = "bytes=0-0"
        r = shared_session().get(url, headers=h2, timeout=timeout)
        try:
            cr = r.headers.get("Content-Range") or r.headers.get("content-range")
            if cr and "/" in cr:
                grand = cr.rsplit("/", 1)[-1].strip()
                if grand.isdigit() and int(grand) > 0:
                    return int(grand)
            cl = r.headers.get("Content-Length") or r.headers.get("content-length")
            if r.status_code == 200 and cl and str(cl).isdigit():
                return int(cl) or None
        finally:
            try:
                r.close()
            except Exception:
                pass
    except Exception:
        pass
    return None


def _ffprobe_file_info(path: str, timeout: int = 45):
    """(duration_seconds, size_bytes) read locally by ffprobe, or (None, size)."""
    try:
        size = os.path.getsize(path)
    except OSError:
        return (None, None)
    ff = _resolve_tool("ffprobe")
    if not ff:
        return (None, size)
    cmd = [
        ff, "-v", "error", "-show_entries", "format=duration,size",
        "-of", "json", path,
    ]
    try:
        r = subprocess.run(cmd, capture_output=True, text=True, timeout=timeout,
                           encoding="utf-8", errors="replace")
        data = json.loads(r.stdout or "{}")
        fmt = data.get("format") or {}
        dur = fmt.get("duration")
        duration = float(dur) if dur not in (None, "N/A") else None
        fsize = fmt.get("size")
        if fsize not in (None, "N/A"):
            try:
                size = int(fsize)
            except (TypeError, ValueError):
                pass
        return (duration, size)
    except Exception:
        return (None, size)


def _verify_download(path: str, expected_duration=None,
                     expected_size=None, tolerance=None) -> tuple:
    """Return ``(ok, reason)`` for a staged media file.

    Catches the two failure modes that make a video "jump":
      • missing HLS segments → duration shorter than the playlist;
      • interrupted multi-connection MP4 → file shorter than Content-Length.
    Also refuses unreadable/empty files. ffprobe absence is not fatal (we
    cannot invent a duration), but a present-and-short duration always is.
    """
    try:
        size = os.path.getsize(path)
    except OSError:
        return False, "missing"
    if size <= 0:
        return False, "empty"

    if expected_size:
        try:
            if size < int(expected_size):
                return False, "size"
        except (TypeError, ValueError):
            pass

    duration, probed_size = _ffprobe_file_info(path)
    if probed_size and size < probed_size:
        return False, "size"
    if duration is None:
        # ffprobe missing or container unreadable. If ffprobe exists, the file
        # is genuinely unreadable; otherwise accept on size alone.
        if _resolve_tool("ffprobe"):
            return False, "unreadable"
        return True, "ok"
    if duration <= 0:
        return False, "unreadable"
    if expected_duration:
        # Playlist rounding is normally tiny. The tolerance must stay SMALLER
        # than one segment, otherwise a missing 2-3 s segment would look like
        # normal drift and the video would silently lose a part. When the
        # caller knows the shortest segment, use half of it (capped at 1 s).
        if tolerance is None:
            tolerance = max(0.5, min(1.0, float(expected_duration) * 0.001))
        if duration + float(tolerance) < float(expected_duration):
            return False, "short"
    return True, "ok"


def _has_hole(path: str, longest: float = 1.0) -> bool:
    """True when the picture stops for more than *longest* seconds inside the
    file. The duration does not tell: the clock keeps running over a hole."""
    ff = _resolve_tool("ffprobe")
    if not ff:
        return False
    cmd = [ff, "-v", "error", "-select_streams", "v:0", "-show_entries",
           "packet=dts_time", "-of", "csv=p=0", path]
    try:
        r = subprocess.run(cmd, capture_output=True, text=True, timeout=300,
                           encoding="utf-8", errors="replace")
    except Exception:
        return False
    previous = None
    for line in r.stdout.splitlines():
        try:
            now = float(line.strip().rstrip(","))
        except ValueError:
            continue
        if previous is not None and now - previous > longest:
            return True
        previous = now
    return False


def _find_staged_output(temp_dir: str, safe_title: str):
    """Largest finished media file produced in the temp dir (ignore .part,
    .ytdl, .aria2 and previous .incomplete attempts)."""
    exts = (".mp4", ".mkv", ".webm", ".avi", ".mov", ".m4v", ".ts")
    exact = []
    others = []
    try:
        for name in os.listdir(temp_dir):
            low = name.lower()
            if low.endswith((".part", ".ytdl", ".aria2")):
                continue
            if ".incomplete" in low:
                continue
            if not low.endswith(exts):
                continue
            p = os.path.join(temp_dir, name)
            if not os.path.isfile(p):
                continue
            if name.startswith(safe_title + "."):
                exact.append(p)
            else:
                others.append(p)
    except OSError:
        return None
    pool = exact or others
    if not pool:
        return None
    try:
        return max(pool, key=os.path.getsize)
    except OSError:
        return pool[0]


def _keep_incomplete(path: str) -> None:
    """Rename a rejected file so a retry does not skip it (``--no-overwrites``)
    while keeping it around for manual inspection / debugging."""
    try:
        base, ext = os.path.splitext(path)
        dst = base + ".incomplete" + ext
        if os.path.exists(dst):
            os.remove(dst)
        os.replace(path, dst)
    except OSError:
        try:
            os.remove(path)
        except OSError:
            pass


def _purge_download_temp(temp_dir: str, keep_incomplete: bool = True) -> None:
    """Delete yt-dlp/aria2c state (`.part`, `.ytdl`, `-Frag*`, `.aria2`).

    Use this only when the downloaded DATA is known to be wrong (a truncated
    file failed verification): resuming from it would reproduce the same gap.
    For a transient network/process failure use ``_reset_partial_download``
    instead — it keeps every COMPLETE fragment so the retry resumes.
    """
    try:
        names = os.listdir(temp_dir)
    except OSError:
        return
    for name in names:
        if keep_incomplete and ".incomplete" in name:
            continue
        p = os.path.join(temp_dir, name)
        try:
            if os.path.isdir(p):
                shutil.rmtree(p, ignore_errors=True)
            else:
                os.remove(p)
        except OSError:
            pass


def _hls_resume_ready(temp_dir: str) -> bool:
    """True when ``temp_dir`` holds a consistent yt-dlp HLS resume state.

    yt-dlp needs BOTH the ``.ytdl`` fragment index AND the ``.part`` it
    indexes. With only one of the two it either appends new fragments to an
    old mux (duplicating the beginning) or treats a stale index as valid —
    both yield a broken video. When the pair is incomplete the caller purges
    and starts clean.
    """
    try:
        names = os.listdir(temp_dir)
    except OSError:
        return False
    has_ytdl = any(n.lower().endswith(".ytdl") for n in names)
    has_part = any(
        n.lower().endswith(".part") and "-frag" not in n.lower()
        for n in names
    )
    return has_ytdl and has_part


def _reset_partial_download(temp_dir: str) -> None:
    """Drop only the UNFINISHED fragment state before a retry.

    Complete fragments (``…-FragN``) and the ``.ytdl`` index are kept, so
    yt-dlp resumes at the first missing fragment instead of re-downloading a
    whole 1 GB episode after a single CDN reset. Incomplete fragments
    (``…-FragN.part``) are removed because yt-dlp could otherwise mistake a
    truncated file for a finished fragment; the mux ``.part`` stays (it is
    opened in append mode).
    """
    try:
        names = os.listdir(temp_dir)
    except OSError:
        return
    for name in names:
        low = name.lower()
        if "-frag" in low and low.endswith(".part"):
            try:
                os.remove(os.path.join(temp_dir, name))
            except OSError:
                pass


def _probe_direct_media(stream_url: str, headers: dict = None,
                        timeout: int = 12):
    """Announced size when the URL serves a DIRECT video file, else None.

    Some resolvers (kokoflix/dood → cloudatacdn) return a plain MP4 with NO
    extension. The old ``.m3u8``/extension test classified it as HLS and
    yt-dlp then ran with fragment options against a single file, which can
    fail or produce a file the verifier refuses. Only called when the HLS
    probe found no VOD playlist, so a real manifest still takes the fast path.
    """
    if not stream_url or not str(stream_url).lower().startswith("http"):
        return None
    try:
        host = (urllib.parse.urlparse(stream_url).hostname or "").lower()
        if host in ("127.0.0.1", "localhost", "::1"):
            return None  # local proxy: its Content-Length is not the file size
    except Exception:
        return None
    try:
        r = shared_session().head(stream_url, headers=dict(headers or {}),
                                  timeout=timeout)
    except Exception:
        return None
    try:
        if r.status_code not in (200, 206):
            return None
        ctype = (r.headers.get("Content-Type")
                 or r.headers.get("content-type") or "").lower()
        cl = (r.headers.get("Content-Length")
              or r.headers.get("content-length") or "")
        size = int(cl) if str(cl).isdigit() else 0
        if size <= 1024 * 1024:
            return None  # playlists/ads are tiny — never a real episode
        if ctype.startswith("video/") or "octet-stream" in ctype or "mp4" in ctype:
            return size
    finally:
        try:
            r.close()
        except Exception:
            pass
    return None


def _proxy_download_url(stream_url: str, headers: dict, player_config: dict,
                        is_mp4: bool) -> str:
    """Route a fingerprint-gated HLS download through the local proxy.

    Vidzy/fsvid/uqload reject yt-dlp's TLS fingerprint (or serve it a 30 s ad)
    even though the same URL streams fine through curl_cffi. The proxy URL must
    carry the per-process capability token AND the opaque header handle: a bare
    ``?url=`` is rejected with 403 since 2.1.
    """
    try:
        from urllib.parse import quote, urlparse
        from . import proxy

        host = (urlparse(stream_url).hostname or "").lower()
        needs_proxy = (
            (player_config or {}).get("type") in ("fsvid", "uqload", "moviez", "vidara")
            or any(h in host for h in ("vidzy", "fsvid", "uqload"))
        )
        if not (".m3u8" in stream_url.lower() and needs_proxy):
            return stream_url
        proxy.ensure_started()
        if not proxy.PROXY_URL:
            return stream_url
        endpoint = _proxy_endpoint(stream_url, player_config or {}, bool(is_mp4))
        token = proxy._headers_token(headers or {})
        handle = f"&h={token}" if token else ""
        return (f"{proxy.PROXY_URL}/{endpoint}?url={quote(stream_url)}"
                f"{handle}&k={proxy.PROXY_TOKEN}")
    except Exception:
        return stream_url


def _download_headers(headers: dict, referer: str = "",
                      user_agent: str = "") -> dict:
    """Sanitised headers for yt-dlp/aria2c (cookies, signed-CDN tokens…)."""
    out = {}
    for key, val in (headers or {}).items():
        if not val or str(key).lower() in _DOWNLOAD_SKIP_HEADERS:
            continue
        out[str(key)] = str(val).replace("\r", " ").replace("\n", " ")
    low = {k.lower() for k in out}
    if referer and "referer" not in low:
        out["Referer"] = referer
    if user_agent and "user-agent" not in low:
        out["User-Agent"] = user_agent
    return out


def _ytdlp_download_cmd(ytdlp: str, stream_url: str, safe_title: str,
                        home_dir: str, temp_dir: str, dl_headers: dict,
                        format_arg: str = None, concurrent: int = 8,
                        resume: bool = False) -> list:
    """Build a conservative, gap-proof yt-dlp command.

    Every fragment is retried; if one still cannot be fetched, yt-dlp ABORTS
    (leaving the resumable .part/.ytdl in ``temp_dir``) instead of skipping it
    and producing a video that jumps. The final file is written to
    ``home_dir`` (our hidden temp) and only moved to Downloads after a
    duration/size check.
    """
    cmd = [
        ytdlp,
        "--no-warnings",
        "--newline",
        "--no-overwrites",
        "--no-playlist",
        *(("--continue",) if resume else ("--no-continue",)),
        "--downloader", "native",
        "--concurrent-fragments", str(concurrent),
        # NEVER skip a fragment: retry hard, then abort (resumable) rather
        # than leave a hole in the timeline.
        "--abort-on-unavailable-fragments",
        "--fragment-retries", "50",
        "--retries", "20",
        "--file-access-retries", "10",
        "--retry-sleep", "2",
        "--socket-timeout", "30",
        "--merge-output-format", "mp4",
        "-P", f"home:{home_dir}",
        "-P", f"temp:{temp_dir}",
        "-o", f"{safe_title}.%(ext)s",
    ]
    for key, val in (dl_headers or {}).items():
        cmd += ["--add-header", f"{key}:{val}"]
    if format_arg:
        cmd.extend(["-f", format_arg])
    cmd.append(stream_url)
    return cmd


def _aria2c_download_cmd(aria: str, stream_url: str, safe_title: str,
                         temp_dir: str, dl_headers: dict) -> list:
    """Build a resumable aria2c command with sane retry/timeout limits.

    8 connections (not 16) avoids the CDN throttling/error bursts that can
    leave holes; ``--max-tries`` + ``--continue`` retry the exact missing
    ranges, and the file stays in temp until its size is verified.
    """
    cmd = [
        aria,
        "--no-conf",
        "--continue=true",
        "--max-connection-per-server=8",
        "--split=8",
        "--min-split-size=4M",
        "--max-tries=10",
        "--retry-wait=2",
        "--timeout=60",
        "--connect-timeout=20",
        "--lowest-speed-limit=1K",
        "--file-allocation=none",
        "--auto-file-renaming=false",
        "--allow-overwrite=false",
        "--conditional-get=false",
        "--remote-time=false",
        "--summary-interval=1",
        "--console-log-level=warn",
        f"--dir={temp_dir}",
        f"--out={safe_title}.mp4",
    ]
    for key, val in (dl_headers or {}).items():
        cmd.append(f"--header={key}: {val}")
    cmd.append(stream_url)
    return cmd


# Last yt-dlp HLS command per stream URL, so a failed batch episode can be
# retried sequentially (the batch retry comes from the UI thread, long after
# the worker's temp dir is gone).
_ytdlp_meta: dict = {}


def _remember_ytdlp_meta(stream_url: str, title: str, meta: dict) -> None:
    """Remember how to retry this HLS stream sequentially (bounded cache).

    The key is (URL, filename): two episodes/languages can legitimately share
    one resolved URL, and a URL-only key made them overwrite each other's temp
    dir — the retry then ran against the wrong file. Entries were also never
    removed, so a later episode with the same title could pick a stale URL.
    """
    key = (stream_url, title)
    if len(_ytdlp_meta) >= 64:
        for old in list(_ytdlp_meta)[:16]:
            _ytdlp_meta.pop(old, None)
    _ytdlp_meta[key] = meta


def _retry_hls_sequential(stream_url: str, attempts: int = 3,
                          progress_cb=None, cancel_check=None,
                          batch_callback=None) -> bool:
    """Re-run a failed HLS download ONE fragment at a time.

    Parallel fragments (8) are fast, but uqload/fsvid CDNs sometimes reset
    several connections at once: the batch finishes episode 1-2 then every
    later episode fails instantly. Sequential retries are slow but reliable.

    ``batch_callback`` must be passed by batch workers: it keeps the progress
    in the shared BatchView instead of opening a SECOND full-screen rich
    ``Live`` from a worker thread, which corrupted/froze the batch display.
    Returns True when the staged file was verified and published.
    """
    meta = _ytdlp_meta.get(stream_url)
    if not meta:
        return False
    ytdlp = _resolve_tool("yt-dlp")
    if not _tool_works(ytdlp):
        return False
    title = meta["title"]
    frag_tmp = meta["dir"]
    dl_headers = meta.get("headers") or {}
    for n in range(max(1, attempts)):
        if cancel_check is not None and cancel_check():
            _ytdlp_meta.pop(stream_url, None)
            return False
        # Resume from the fragments the failed attempt already completed;
        # only truncated fragment files are dropped. `--no-continue` on an
        # existing .part makes yt-dlp APPEND a second copy of the beginning.
        _reset_partial_download(frag_tmp)
        cmd = _ytdlp_download_cmd(
            ytdlp, meta["url"], title, frag_tmp, frag_tmp, dl_headers,
            meta.get("format"), concurrent=1,
            resume=_hls_resume_ready(frag_tmp),
        )
        if progress_cb is not None:
            try:
                progress_cb(n)
            except Exception:
                pass
        try:
            from . import progress as _pg
            code = _pg.run_download_with_bar(
                cmd, f"{title} — {t('sequential retry')}",
                cancel_check=cancel_check,
                batch_callback=batch_callback,
            )
        except KeyboardInterrupt:
            return False  # user cancelled: stop the retry loop immediately
        except Exception:
            code = subprocess.run(cmd, stdout=subprocess.DEVNULL,
                                  stderr=subprocess.DEVNULL).returncode
        if code != 0:
            continue
        staged = _find_staged_output(frag_tmp, title)
        if not staged:
            continue
        expected, shortest = _expected_hls_info(meta["url"], dl_headers)
        tol = (max(0.25, min(1.0, shortest * 0.5))
               if expected and shortest else None)
        ok, _reason = _verify_download(staged, expected, None, tol)
        if not ok:
            # Rename the rejected mux so yt-dlp does not treat it as a
            # finished download on the next attempt, but keep the fragment
            # files: resume reuses every completed segment.
            _keep_incomplete(staged)
            continue
        try:
            dst_dir = meta.get("out_dir") or DOWNLOAD_DIR
            os.makedirs(dst_dir, exist_ok=True)
            dst = os.path.join(dst_dir, os.path.basename(staged))
            # Downloads dir and /tmp can live on different filesystems.
            try:
                os.replace(staged, dst)
            except OSError:
                shutil.move(staged, dst)
            _invalidate_download_index()
            _ytdlp_meta.pop(stream_url, None)
            # Left there, the episode stayed listed as an interrupted download.
            shutil.rmtree(frag_tmp, ignore_errors=True)
            return True
        except Exception:
            continue
    # Every attempt failed: keep whatever was produced as `.incomplete` so a
    # later "resume download" can pick it up instead of losing the progress.
    last = _find_staged_output(frag_tmp, title)
    if last:
        _keep_incomplete(last)
    _ytdlp_meta.pop(stream_url, None)
    return False


#: How the last download ended: a cancel must not start another player.
_LAST_DOWNLOAD = {"failed": False, "interrupted": False}


def download_needs_relay() -> bool:
    """Whether the last download failed by itself, once per failure."""
    failed = _LAST_DOWNLOAD["failed"] and not _LAST_DOWNLOAD["interrupted"]
    _LAST_DOWNLOAD["failed"] = False
    return failed


def _download_stream(
    stream_url: str,
    referer: str,
    user_agent: str,
    title: str,
    is_mp4: bool = False,
    local_subtitle_path: str = None,
    quality: int = None,
    _with_ui: bool = True,
    batch_view=None,
    subfolder: str = None,
    batch_label: str = None,
    headers: dict = None,
) -> bool:
    """
    Download a resolved stream to ~/Downloads/FreeFlix/ (or a `subfolder` of it,
    e.g. one folder per season for batch downloads).

    Routing:
      - HLS (.m3u8)     -> yt-dlp native fragments (abort on any missing one)
      - Direct mp4      -> aria2c (multi-connection, resumable)
                           falls back to yt-dlp if aria2c is missing.

    Every download is STAGED in the hidden ``.temp/`` dir, then validated
    (ffprobe duration vs the HLS playlist, or size vs Content-Length) before
    being moved to the user's folder. An incomplete file is never published;
    it is kept as ``.incomplete`` so the next attempt re-downloads it, and the
    whole command is retried automatically (resuming where possible).

    Subtitles, if previously downloaded, are copied next to the video.
    """
    out_dir = _download_out_dir(subfolder)
    safe_title = _download_stem(title, subfolder)
    try:
        os.makedirs(out_dir, exist_ok=True)
    except OSError as e:
        print_error(f"{t('Cannot write to download folder')} {out_dir}: {e}")
        return False
    _sweep_download_litter()  # clear any old fragment clutter up front

    url_lower = stream_url.lower()
    _direct_exts = (".mp4", ".mkv", ".webm", ".avi", ".mov", ".m4v")
    is_hls = ".m3u8" in url_lower or (
        not is_mp4 and not url_lower.split("?")[0].endswith(_direct_exts)
    )

    frag_tmp = _stable_temp_dir(safe_title, subfolder)
    backend_name = None
    cmd = None

    # Use user-selected quality from probe, or fall back to tracker default.
    # Toute hauteur numérique est honorée (2160/1440/480/360…), pas seulement
    # le trio historique — sinon le choix batch était silencieusement ignoré.
    quality_str = str(quality or getattr(batch_view, "quality", None)
                      or tracker.get_download_quality())
    format_arg = None
    if quality_str.isdigit() and 144 <= int(quality_str) <= 4320:
        format_arg = (
            f"bv*[height<={quality_str}]+ba/b[height<={quality_str}]/bv*+ba/b"
        )

    # Signed CDNs (Vidlink → CloudFront) require Cookie/X-Playback-Environment
    # on the manifest AND every segment. Passing only Referer/UA yielded 403s
    # in yt-dlp/aria2c even though playback (mpv) worked.
    dl_headers = _download_headers(headers, referer, user_agent)

    # Expected duration/size are computed ONCE, before downloading, and used
    # to prove the final file is complete. A missing fragment shows up as a
    # short duration; an interrupted MP4 as a short file.
    expected_duration = None
    expected_tolerance = None
    if is_hls:
        expected_duration, shortest_segment = _expected_hls_info(
            stream_url, dl_headers
        )
        if expected_duration and shortest_segment:
            expected_tolerance = max(0.25, min(1.0, shortest_segment * 0.5))
        # Defensive: a 30 s uqload ad/placeholder must never be published as
        # an episode, even if it reached this function via old resume metadata.
        if (expected_duration and expected_duration < 90
                and "uqload" in stream_url.lower()):
            print_error(t("This uqload stream is a short placeholder. "
                          "Choose another player."))
            return False
        if not expected_duration:
            # No VOD playlist behind a URL the shape test called HLS. Some
            # resolvers (kokoflix/dood → cloudatacdn) return a DIRECT mp4
            # with no extension; treating it as HLS ran yt-dlp with fragment
            # options and could fail the download. Probe before deciding.
            direct_size = _probe_direct_media(stream_url, dl_headers)
            if direct_size:
                is_hls = False
    expected_size = None if is_hls else _remote_size(stream_url, dl_headers)

    # Several batch workers hammering the same CDN with 8 fragments each is
    # what made FrenchStream/uqload reset connections after the first two
    # episodes. Keep a global fragment budget: 8 alone, 6 for 2 workers,
    # 4 for 3, 3 for 4.
    parallel = 1
    try:
        parallel = max(1, int(getattr(batch_view, "parallel", 1) or 1))
    except Exception:
        parallel = 1
    concurrent = 8 if parallel <= 1 else max(3, min(8, 12 // parallel))
    backend_name = None
    cmd = None
    _builder = None   # attempt -> fresh command (resume/concurrency aware)

    if is_hls:
        ytdlp = _resolve_tool("yt-dlp")
        if not _tool_works(ytdlp):
            print_error(
                f"{t('yt-dlp is required for HLS streams but is not installed.')} "
                f"{t('Install with:')} {_install_hint('yt-dlp')}"
            )
            return False
        # Only resume a CHECKED pair (.ytdl + .part). Anything else is stale
        # state: yt-dlp would append new fragments to an old mux, producing a
        # duplicated/broken video that the duration check cannot catch.
        if not _hls_resume_ready(frag_tmp):
            _purge_download_temp(frag_tmp)
        resume_first = _hls_resume_ready(frag_tmp)

        def _hls_builder(attempt):
            return _ytdlp_download_cmd(
                ytdlp, stream_url, safe_title, frag_tmp, frag_tmp, dl_headers,
                format_arg,
                concurrent=concurrent if attempt == 1 else max(2, concurrent // 2),
                # Attempt 1 resumes only a consistent previous session; the
                # retry ALWAYS resumes (completed fragments are kept), so a
                # single CDN hiccup no longer throws away 90 % of an episode.
                resume=resume_first if attempt == 1 else True,
            )

        _builder = _hls_builder
        cmd = _hls_builder(1)
        backend_name = f"yt-dlp ({concurrent} fragments)"
        _remember_ytdlp_meta(stream_url, safe_title, {
            "url": stream_url, "title": safe_title, "dir": frag_tmp,
            "headers": dl_headers, "format": format_arg,
            "out_dir": out_dir, "subfolder": subfolder,
        })
    else:
        aria = _resolve_tool("aria2c")
        if aria and _tool_works(aria):
            backend_name = "aria2c"
            cmd = _aria2c_download_cmd(
                aria, stream_url, safe_title, frag_tmp, dl_headers,
            )
        else:
            print_info(t("aria2c not found, falling back to yt-dlp."))
            ytdlp = _resolve_tool("yt-dlp")
            if not _tool_works(ytdlp):
                print_error(
                    f"{t('Neither aria2c nor yt-dlp is installed.')} "
                    f"{t('Install with:')} {_install_hint('aria2', 'yt-dlp')}"
                )
                return False

            def _direct_builder(attempt):
                return _ytdlp_download_cmd(
                    ytdlp, stream_url, safe_title, frag_tmp, frag_tmp,
                    dl_headers, format_arg,
                    concurrent=concurrent if attempt == 1 else 4,
                    resume=True,
                )

            _builder = _direct_builder
            cmd = _direct_builder(1)
            backend_name = "yt-dlp"
            _remember_ytdlp_meta(stream_url, safe_title, {
                "url": stream_url, "title": safe_title, "dir": frag_tmp,
                "headers": dl_headers, "format": format_arg,
                "out_dir": out_dir, "subfolder": subfolder,
            })

    # Remember how to resume this exact download if the connection drops.
    _write_resume_meta(
        frag_tmp,
        stream_url=stream_url, referer=referer, user_agent=user_agent,
        title=title, is_mp4=is_mp4, quality=quality, subfolder=subfolder,
        headers=dl_headers, expected_duration=expected_duration,
        expected_size=expected_size,
    )

    output_suppressed = getattr(_suppress_print, "active", False)

    if not output_suppressed:
        print_info(
            f"{t('Downloading')} [bold cyan]{safe_title}[/bold cyan] {t('via')} "
            f"[bold cyan]{backend_name}[/bold cyan]"
        )
        print_info(f"{t('Output:')} [cyan]{out_dir}[/cyan]")

    from . import progress as _progress

    def _run(cmd_to_run):
        if _with_ui:
            # The BatchView is keyed by the DISPLAY label ("[i/total] title"),
            # which differs from `title` once a clean per-episode filename is
            # used — so update by `batch_label` to keep the bar moving.
            label = batch_label or title
            cb = (lambda _safe, info: batch_view.update(label, info)) if batch_view else None
            cancel = batch_view.is_cancelled if batch_view else None
            return _progress.run_download_with_bar(
                cmd_to_run, safe_title, batch_callback=cb, cancel_check=cancel
            )
        from .procenv import child_env
        return subprocess.run(cmd_to_run, env=child_env(),
                              stdout=subprocess.DEVNULL,
                              stderr=subprocess.DEVNULL).returncode

    def _conservative(cmd_to_run):
        """Second attempt: fewer parallel fragments (CDNs throttle bursts)."""
        out = list(cmd_to_run)
        for i, part in enumerate(out):
            if part == "--concurrent-fragments" and i + 1 < len(out):
                out[i + 1] = "4"
        return out

    dl_ok = False
    interrupted = False
    staged = None
    data_bad = False      # True only when the produced file failed verification
    max_attempts = 2
    attempt = 0
    hole_seen = False
    # Attempt 2 resumes: completed HLS fragments are kept, so a single CDN
    # reset does not restart a 1 GB episode from zero.
    retry_cmd = None
    while attempt < max_attempts:
        attempt += 1
        if attempt > 1:
            # Never resume an inconsistent pair (.part without .ytdl): yt-dlp
            # would append the beginning a second time.
            if is_hls and not _hls_resume_ready(frag_tmp):
                _purge_download_temp(frag_tmp)
            retry_cmd = _builder(2) if _builder else _conservative(cmd)
        resumed = is_hls and _hls_resume_ready(frag_tmp)
        rc = None
        try:
            rc = _run(cmd if attempt == 1 else retry_cmd)
            dl_ok = rc == 0
            if not dl_ok and not output_suppressed:
                log(f"download failed: {cmd[0]} returned {rc}")
                print_warning(f"{t('Download failed')}.")
        except KeyboardInterrupt:
            interrupted = True
            if not output_suppressed:
                print_info(f"\n{t('Download interrupted by user.')}")
            break
        except Exception as e:
            if not output_suppressed:
                log(f"download error: {e!r}")
                print_warning(f"{t('Download failed')}.")
            dl_ok = False
        finally:
            _sweep_download_litter()

        # Batch cancellation terminates the subprocess and returns a non-zero
        # code; never treat that as a transient failure and restart it.
        if rc is not None and rc < 0:
            interrupted = True
            break
        if batch_view is not None:
            try:
                if batch_view.is_cancelled():
                    interrupted = True
                    break
            except Exception:
                pass

        if not dl_ok:
            if attempt < max_attempts:
                # Keep every COMPLETE fragment and the .ytdl index: the retry
                # resumes where the CDN dropped us. Only the truncated
                # `*-FragN.part` files are removed (yt-dlp treats leftovers
                # as finished fragments otherwise). The data was not verified
                # as wrong, so purging the whole episode here was the bug that
                # made FrenchStream downloads restart forever.
                if is_hls:
                    _reset_partial_download(frag_tmp)
                if not output_suppressed:
                    print_info(t("Retrying download to fetch the missing parts…"))
                time.sleep(2)
                continue
            break

        # Exit code 0 is not proof: validate the actual media before moving it
        # out of temp. This catches skipped fragments and truncated MP4s.
        staged = _find_staged_output(frag_tmp, safe_title)
        if not staged:
            dl_ok = False
            if not output_suppressed:
                print_error(t("The download produced no playable file."))
            if attempt < max_attempts:
                time.sleep(1)
                continue
            break

        ok, reason = _verify_download(
            staged, expected_duration, expected_size, expected_tolerance
        )
        # yt-dlp fetches several fragments at once and may note as done one
        # that never came: the resumed file then skips it without a word.
        # A host may also answer one piece with a web page: it is written in the
        # file as it came, and the length stays right. A picture that stops
        # because the source jumps makes the file longer than announced instead.
        if ok and is_hls:
            if resumed:
                holed = _has_hole(staged)
            else:
                length = _ffprobe_file_info(staged)[0]
                holed = bool(expected_duration and length
                             and length <= float(expected_duration) + 1
                             and _has_hole(staged, 2.0))
            if holed:
                ok, reason = False, "hole"
                if not hole_seen:
                    max_attempts = attempt + 1  # once more, from a clean start
                hole_seen = True
        if ok:
            dl_ok = True
            break

        dl_ok = False
        if not output_suppressed:
            print_warning(
                f"{t('The downloaded file is incomplete or unreadable')} "
                f"({_download_reason(reason)}). "
                f"{t('Retrying to fetch the missing parts…')}"
            )
        if reason == "short" and expected_duration:
            # Often the host itself served an ad/preview instead of the
            # episode: retrying the same URL cannot fix that. Tell the user
            # to pick another player instead of pretending it is a gap.
            _dur, _ = _ffprobe_file_info(staged, timeout=20)
            if _dur and _dur < 90:
                if not output_suppressed:
                    print_error(t(
                        "This player returned a very short video "
                        "(ad/preview), not the episode. Pick another server."
                    ))
                _keep_incomplete(staged)
                _purge_download_temp(frag_tmp)
                return False
        # Keep it under a name yt-dlp/aria2c won't consider "already complete".
        data_bad = True
        _keep_incomplete(staged)
        staged = None
        # Purge all resumable state: the downloaded fragment set is known to
        # be incomplete, so resuming from it would reproduce the same gap.
        _purge_download_temp(frag_tmp)
        if attempt < max_attempts:
            time.sleep(1)
            continue
        break

    if dl_ok and staged:
        # Move ONLY a verified file. Existing destination: validate it first;
        # keep it if good, otherwise replace it with the verified staged file.
        dst = os.path.join(out_dir, os.path.basename(staged))
        try:
            os.makedirs(out_dir, exist_ok=True)
            if os.path.exists(dst):
                existing_ok, _ = _verify_download(
                    dst, expected_duration, expected_size, expected_tolerance
                )
                if existing_ok:
                    try:
                        os.remove(staged)
                    except OSError:
                        pass
                else:
                    os.replace(staged, dst)
            else:
                os.replace(staged, dst)
        except Exception as e:
            if not output_suppressed:
                print_error(f"{t('Could not finalize download:')} {e}")
            dl_ok = False

    # On success remove the staging dir; on user interrupt keep the partial
    # for a manual resume. A file that failed verification is known-bad: purge
    # all of it. A transient process failure keeps the completed fragments so
    # a later retry (or "resume download") continues instead of restarting.
    if dl_ok:
        _ytdlp_meta.pop((stream_url, safe_title), None)
        shutil.rmtree(frag_tmp, ignore_errors=True)
    elif is_hls and not interrupted:
        if data_bad:
            _purge_download_temp(frag_tmp)
        else:
            _reset_partial_download(frag_tmp)
    if interrupted:
        # No sequential retry will follow a user cancel: drop the retry state.
        _ytdlp_meta.pop((stream_url, safe_title), None)

    _LAST_DOWNLOAD["interrupted"] = interrupted
    if not dl_ok:
        if interrupted and staged is None:
            pass  # already reported
        return False

    if local_subtitle_path and os.path.exists(local_subtitle_path):
        sub_ext = os.path.splitext(local_subtitle_path)[1] or ".srt"
        final_sub = os.path.join(out_dir, f"{safe_title}{sub_ext}")
        try:
            shutil.copy2(local_subtitle_path, final_sub)
            print_success(f"{t('Subtitle saved:')} {final_sub}")
        except Exception as e:
            print_info(f"{t('Could not save subtitle next to video:')} {e}")
        finally:
            # Les sous-titres téléchargés en temp (freeflix_sub_*) ne doivent
            # pas s'accumuler dans /tmp d'une lecture à l'autre.
            try:
                base = os.path.basename(local_subtitle_path)
                tmpd = os.path.realpath(tempfile.gettempdir())
                if base.startswith("freeflix_sub_") and os.path.realpath(
                        local_subtitle_path).startswith(tmpd + os.sep):
                    os.unlink(local_subtitle_path)
            except OSError:
                pass

    print_success(f"{t('Download completed in')} {out_dir}")
    _invalidate_download_index()  # new file → refresh badges immediately
    return True


def _download_reason(code: str) -> str:
    """Human-readable cause for a rejected staged download."""
    return {
        "short": t("video is shorter than expected (missing segments)"),
        "hole": t("video is shorter than expected (missing segments)"),
        "size": t("file size does not match the server (missing data)"),
        "unreadable": t("file cannot be decoded"),
        "empty": t("file is empty"),
        "missing": t("file is missing"),
    }.get(code, code)


# ── Downloaded-files index cache ──────────────────────────────────────
# Rendering a long episode list (e.g. One Piece, 1000+ rows) calls
# is_already_downloaded twice per row → previously 6 os.path.isfile() stat
# syscalls per episode. Instead we list each output dir ONCE and cache the set
# of filenames for a few seconds, turning the per-row cost into a set lookup.
_dl_index_cache: dict = {}   # out_dir -> (timestamp, set_of_filenames)
_DL_INDEX_TTL = 5.0


def _downloaded_names(out_dir: str) -> dict:
    """Names in *out_dir*: lower case -> as written."""
    now = time.time()
    ent = _dl_index_cache.get(out_dir)
    if ent and now - ent[0] < _DL_INDEX_TTL:
        return ent[1]
    try:
        names = {name.lower(): name for name in os.listdir(out_dir)}
    except OSError:
        names = {}
    _dl_index_cache[out_dir] = (now, names)
    return names


def _invalidate_download_index() -> None:
    """Drop the cached listings (call right after a download completes so its
    badge shows immediately instead of waiting out the TTL)."""
    _dl_index_cache.clear()


def is_already_downloaded(title: str, subfolder: str = None) -> bool:
    """
    True if a completed download for `title` already exists on disk (so a batch
    can skip it). Mirrors the path `_download_stream` writes to.
    """
    out_dir = _download_out_dir(subfolder)
    base = _download_stem(title, subfolder).lower()
    names = _downloaded_names(out_dir)
    return any(base + ext in names
               for ext in (".mp4", ".mkv", ".webm", ".avi", ".mov", ".m4v"))


def is_download_usable(title: str, subfolder: str = None,
                       min_seconds: float = 90.0) -> bool:
    """True when an existing download is a real, long-enough video.

    Used by the batch picker before marking an episode "already downloaded":
    a 30 s uqload ad/placeholder saved earlier must be re-downloaded, not
    silently skipped. Unknown duration (ffprobe missing) is treated as usable.
    """
    out_dir = _download_out_dir(subfolder)
    base = _download_stem(title, subfolder).lower()
    path = None
    names = _downloaded_names(out_dir)
    for ext in ("", ".mp4", ".mkv", ".webm", ".avi", ".mov", ".m4v"):
        if base + ext in names:
            path = os.path.join(out_dir, names[base + ext])
            break
    if not path or not os.path.isfile(path):
        return False
    duration, _size = _ffprobe_file_info(path, timeout=20)
    if duration is None:
        return True
    return duration >= min_seconds


def _refresh_stream_url(u: str, h: dict):
    """Re-resolve a player URL to a FRESH stream URL (used by the proxy when the
    current CDN token expires). Mirrors play_video's resolution + normalization."""
    try:
        s = player.get_hls_link(u, h)
        if s and s.startswith("/"):
            s = "https://" + u.removeprefix("https://").removeprefix("http://").split("/")[0] + s
        return s
    except Exception:
        return None


_DIRECT_MEDIA_EXTS = (".mp4", ".mkv", ".webm", ".avi", ".mov", ".m4v")


def _proxy_endpoint(stream_url: str, player_config: dict, is_mp4: bool) -> str:
    """Choose the local proxy endpoint for a resolved stream.

    Direct media MUST use /video (raw byte + Range passthrough); only real HLS
    playlists may use /stream (manifest rewriting). The test is done on the URL
    PATH: a signed CDN URL like ``.../abc.mp4?sign=...&t=...`` is a direct file
    even when no player config matched the CDN host and the resolver did not set
    ``is_mp4``. Previously such a URL fell through to /stream, whose rewrite
    answered an unplayable playlist (mpv: "Failed to open").
    """
    try:
        path = urllib.parse.urlparse(stream_url).path.lower()
    except Exception:
        path = str(stream_url).lower().split("?")[0]
    if path.endswith(".m3u8") or path.endswith(".txt") or ".m3u8" in path:
        return "stream"
    if path.endswith(_DIRECT_MEDIA_EXTS):
        return "video"
    if is_mp4 or (player_config.get("ext") == "mp4"):
        return "video"
    return "stream"



def _play_dash_mpv(player_executable, stream_url, headers, title,
                   subtitle_path=None, live=False):
    """Play a DASH manifest with mpv, forwarding the signed CDN headers.

    Vidlink's DASH manifest lives on CloudFront and needs the signed Cookie on
    the manifest AND on every segment. The local proxy only rewrites HLS, so
    DASH goes straight to mpv with --http-header-fields: mpv applies those
    headers to all HTTP requests it makes for the stream.
    """
    fields = []
    for k, v in (headers or {}).items():
        if not v:
            continue
        if str(k).lower() in (
            "connection", "accept-encoding", "transfer-encoding",
            "host", "content-length",
        ):
            continue
        sv = str(v).replace("\r", " ").replace("\n", " ")
        if "," in sv:
            # mpv splits this option on commas; a comma inside a value would
            # corrupt the header list. Current CDN cookies never contain one.
            continue
        fields.append(f"{k}: {sv}")
    header_arg = ",".join(fields)

    cmd = [
        player_executable,
        *_mpv_config_args(),
        *_mpv_resilience_args(),
        f"--title={title}",
        f"--http-header-fields={header_arg}",
    ]
    if subtitle_path:
        cmd.append(f"--sub-files={subtitle_path}")
    if live:
        # Live HLS: never resume a saved position, and don't create IPC state
        # that only makes sense for on-demand episodes. yt-dlp would bypass
        # the local proxy and lose the exact headers.
        cmd.append("--no-resume-playback")
        cmd.append("--force-window=yes")
        cmd.append("--ytdl=no")
        # The VOD config buffers 30 min and writes it to disk; on a live HLS
        # that delays the first frame for minutes. Keep a small memory cache.
        # Live: a short buffer keeps playback near the edge instead of
        # drifting minutes behind (the VOD config buffers 30 min). Too small
        # (<2 s) makes ffmpeg give up on the first unavailable edge segment.
        cmd.extend(["--cache=yes", "--cache-secs=20",
                    "--demuxer-readahead-secs=20", "--cache-pause=no",
                    "--cache-on-disk=no"])
        pos_file = pos_key = None
        ipc_monitor = None
    else:
        cmd.append("--network-timeout=20")  # straight to the host, no proxy
        pos_args, pos_file, pos_key = _mpv_position_args(title)
        cmd.extend(pos_args)
        ipc_args, ipc_monitor = _mpv_ipc_args(pos_key)
        cmd.extend(ipc_args)
    cmd.append(stream_url)

    if ipc_monitor:
        _chain_title_updater(ipc_monitor, title)
        ipc_monitor.start()
    try:
        subprocess.run(cmd, check=True, env=_nvidia_env(),
                       **_no_console_window())
        if not live:
            _save_mpv_position(pos_file, pos_key)
            if ipc_monitor:
                ipc_monitor.stop()
                _after_mpv(ipc_monitor, pos_key)
        print_success(t("Playback completed successfully!"))
        return True
    except subprocess.CalledProcessError as e:
        print_error(f"{t('Error running player:')} {e}")
        return False
    except Exception as e:
        print_error(f"{t('An unexpected error occurred:')} {e}")
        return False
    finally:
        if ipc_monitor:
            ipc_monitor.stop()
            _LAST_PLAYBACK["finished"] = ipc_monitor.finished_naturally()
        _set_term_title("FreeFlix CLI")


def _ffmpeg_failure_reason(log_path: str, stream_url: str = "") -> str:
    """One short, actionable sentence from ffmpeg's own error log.

    The pipe used to discard ffmpeg's stderr, so every failure surfaced as a
    bare "Failed to recognize file format" from mpv and the user could not
    tell a dead CDN from a broken build. The most common causes are mapped to
    plain language; anything else shows ffmpeg's last error line.
    """
    try:
        with open(log_path, "r", encoding="utf-8", errors="replace") as fh:
            lines = [ln.strip() for ln in fh.readlines() if ln.strip()]
    except OSError:
        return ""
    if not lines:
        return ""
    tail = " | ".join(lines[-4:]).lower()
    if "404" in tail or "not found" in tail:
        return t("The channel's CDN answers 404 for the video segments "
                 "(temporary outage or geo-block). Try another source.")
    if "403" in tail or "forbidden" in tail:
        return t("The channel's server refuses this stream (403). "
                 "Try another match.")
    if any(k in tail for k in ("timed out", "timeout", "connection refused",
                               "could not resolve", "name not known")):
        return t("The channel's server is unreachable right now.")
    if "invalid data" in tail or "decode" in tail:
        return t("The channel sent an undecodable stream. Try another match.")
    return lines[-1][:160]


class _LiveFeed:
    """Hand a live stream to a player as MPEG-TS, across network cuts.

    ffmpeg gives up as soon as one playlist refresh fails, which closed the
    player for a Wi-Fi that blinked. It is started again here, while the player
    keeps its window and its last picture.
    """

    PAUSES = (1, 2, 4, 8, 8, 8)

    def __init__(self, ffmpeg: str, stream_url: str, headers: dict,
                 log_path: str | None = None):
        self._url = stream_url
        self._headers = dict(headers or {})
        self._log_path = log_path
        hdr = "".join(
            f"{k}: {str(v).replace(chr(13), ' ').replace(chr(10), ' ')}\r\n"
            for k, v in self._headers.items() if v
        )
        self._cmd = [
            # -nostdin: never steal the TUI's keystrokes / the console's stdin.
            ffmpeg, "-hide_banner", "-nostdin", "-loglevel", "error",
            "-headers", hdr,
            "-allowed_segment_extensions", "ALL", "-extension_picky", "0",
            # A silent connection must fail, or nothing ever starts again.
            "-rw_timeout", "15000000",
            "-fflags", "+genpts+discardcorrupt",
            "-i", stream_url, "-c", "copy",
            "-muxdelay", "0", "-muxpreload", "0",
            "-avoid_negative_ts", "make_zero", "-f", "mpegts", "pipe:1",
        ]
        self._proc = None
        self._stop = _threading.Event()
        #: Nothing more will come.
        self.ended = _threading.Event()
        #: It ended because the stream could not be reached any more.
        self.lost = False

    def open(self) -> None:
        """Start the first ffmpeg; raises when it cannot be started."""
        # A log FILE, never a pipe nobody reads: it tells "the CDN refuses the
        # stream" from "the player crashed".
        log = open(self._log_path, "ab") if self._log_path else subprocess.DEVNULL
        try:
            self._proc = subprocess.Popen(
                self._cmd, stdin=subprocess.DEVNULL, env=_nvidia_env(),
                stdout=subprocess.PIPE, stderr=log, **_no_console_window())
        finally:
            if self._log_path:
                log.close()

    def pump(self, write, finish) -> None:
        """Copy to *write* in a thread; *finish* is called once at the end."""
        _threading.Thread(target=self._run, args=(write, finish),
                          name="freeflix-live-feed", daemon=True).start()

    def _run(self, write, finish) -> None:
        failures = 0
        received = False
        try:
            while not self._stop.is_set():
                started = time.monotonic()
                fresh = self._copy(write)
                if self._stop.is_set() or fresh is None:
                    return
                received = received or fresh
                # A run that lasted is a new start; short ones are failures.
                if fresh and time.monotonic() - started > 20:
                    failures = 0
                # Never seen anything: another source deserves its chance.
                allowed = len(self.PAUSES) if received else 1
                if self._finished():
                    return
                if failures >= allowed:
                    self.lost = True
                    return
                if self._stop.wait(self.PAUSES[failures]):
                    return
                failures += 1
                self.open()
        except Exception:  # noqa: BLE001 - told through `lost`
            self.lost = not self._stop.is_set()
        finally:
            self.ended.set()
            try:
                finish()
            except Exception:  # noqa: BLE001 - player already gone
                pass

    def _copy(self, write):
        """True when data came, None when the player went away."""
        out = self._proc.stdout
        got = False
        try:
            while True:
                chunk = out.read1(65536)
                if not chunk:
                    return got
                got = True
                try:
                    write(chunk)
                except (OSError, ValueError):
                    return None
        finally:
            out.close()
            self._kill()

    def _finished(self) -> bool:
        """The match is over: its list says so, and must not be replayed."""
        from .yacine_live_proxy import _LiveProxy, _close_quietly

        try:
            conn, resp = _LiveProxy._request(self._url, self._headers)
            try:
                return b"#EXT-X-ENDLIST" in resp.read(2_000_000)
            finally:
                _close_quietly(conn)
        except Exception:  # noqa: BLE001 - unreachable is not finished
            return False

    def _kill(self) -> None:
        proc = self._proc
        if proc is None:
            return
        try:
            proc.terminate()
            proc.wait(timeout=3)
        except Exception:  # noqa: BLE001
            try:
                proc.kill()
            except Exception:  # noqa: BLE001
                pass

    def close(self) -> None:
        self._stop.set()
        self._kill()


def _feed_stdin(feed: _LiveFeed, player) -> None:
    """Send the stream to the standard input of *player*."""
    def write(chunk):
        player.stdin.write(chunk)
        player.stdin.flush()

    feed.pump(write, lambda: player.stdin.close())


def _play_ffmpeg_pipe(player_executable, stream_url: str, headers: dict,
                      title: str) -> bool:
    """ExoPlayer-like path: ffmpeg handles HLS, mpv plays the remuxed TS.

    ffmpeg tolerates the CDN's ``.php`` segments (``allowed_segment_extensions
    ALL``), sends the exact UTF-8 Referer bytes, and normalises live
    timestamps. mpv only sees a continuous MPEG-TS stream on stdin, so its own
    HLS demuxer can no longer reset/seek the live timeline.
    """
    ffmpeg = _resolve_tool("ffmpeg")
    if not ffmpeg:
        return False
    mpv_cmd = [
        player_executable, *_mpv_config_args(),
        f"--title={title}", "--no-resume-playback", "--force-window=yes",
        "--ytdl=no", "--cache=yes", "--cache-secs=20",
        "--demuxer-readahead-secs=20", "--cache-pause=no",
        "--cache-on-disk=no", "-",
    ]
    feed = None
    try:
        ff_log_path = os.path.join(tempfile.gettempdir(),
                                   "freeflix-ffmpeg.log")
        try:
            os.unlink(ff_log_path)
        except OSError:
            pass
        feed = _LiveFeed(ffmpeg, stream_url, headers, ff_log_path)
        feed.open()
        mpv = subprocess.Popen(mpv_cmd, stdin=subprocess.PIPE,
                               env=_nvidia_env(), **_no_console_window())
        _feed_stdin(feed, mpv)
        # Once nothing more comes, mpv shows what it has left; past that it
        # could stay frozen, so the caller can try another source.
        grace = 25
        ended_at = None
        while True:
            try:
                rc = mpv.wait(timeout=0.25)
                break
            except subprocess.TimeoutExpired:
                pass
            if feed.ended.is_set():
                ended_at = ended_at or time.monotonic()
                if time.monotonic() - ended_at > grace:
                    mpv.terminate()
                    try:
                        mpv.wait(timeout=3)
                    except Exception:
                        mpv.kill()
                    rc = 1
                    break
        if feed.lost:
            rc = rc or 1
        if rc != 0:
            reason = _ffmpeg_failure_reason(ff_log_path, stream_url)
            if reason:
                print_warning(t("The stream ended unexpectedly."))
                print_info(f"[dim]{reason}[/dim]")
            else:
                print_error(t("The stream ended unexpectedly."))
            return False
        print_success(t("Playback completed successfully!"))
        return True
    except Exception as e:
        print_error(f"{t('Error running player:')} {e}")
        return False
    finally:
        if feed is not None:
            feed.close()


def _play_vlc_pipe(player_executable, stream_url: str, headers: dict,
                   title: str) -> bool:
    """Same ffmpeg->TS pipe as mpv, but VLC reads it on stdin.

    VLC's adaptive HLS module ends the playlist when the CDN briefly stops
    publishing segments; giving it a continuous TS from ffmpeg removes that
    failure mode entirely.
    """
    ffmpeg = _resolve_tool("ffmpeg")
    if not ffmpeg:
        return False
    # --intf dummy makes VLC consume stdin (plain VLC treats it as CLI
    # commands); the video window is still created by the normal vout.
    vlc_log = os.path.join(tempfile.gettempdir(), "freeflix-vlc.log")
    try:
        os.unlink(vlc_log)
    except OSError:
        pass
    vlc_cmd = [
        player_executable, "--no-one-instance", "--intf", "dummy",
        "--demux=ts", "--play-and-exit", "--quiet",
        "--avcodec-hw=none", "--clock-synchro=0",
        "--ignore-config", "--no-media-library", "--no-plugins-cache",
        "--file-logging", f"--logfile={vlc_log}", "--log-verbose=1",
    ]
    # With the dummy interface, auto-vout can fall back to terminal ASCII art
    # when no display is detected; force the X11 window when one is available.
    if os.name == "posix" and os.environ.get("DISPLAY"):
        vlc_cmd.append("--vout=xcb_x11")
    vlc_cmd.append("-")
    feed = None
    try:
        feed = _LiveFeed(ffmpeg, stream_url, headers)
        feed.open()
        vlc = subprocess.Popen(vlc_cmd, stdin=subprocess.PIPE,
                               env=_nvidia_env(),
                               stdout=subprocess.DEVNULL,
                               stderr=subprocess.DEVNULL,
                               **_no_console_window())
        _feed_stdin(feed, vlc)
        rc = vlc.wait()
        if rc != 0 or feed.lost:
            print_error(t("Error running player:"))
            return False
        print_success(t("Playback completed successfully!"))
        return True
    except Exception as e:
        print_error(f"{t('Error running player:')} {e}")
        return False
    finally:
        if feed is not None:
            feed.close()


class _TsRelay:
    """Serve an ffmpeg-produced MPEG-TS stream on localhost HTTP.

    Why this exists: the POSIX path pipes ffmpeg's TS output straight into the
    player's stdin. VLC's Windows stdin input is unreliable (the ``-`` input can
    never start, leaving a black window), so VLC used to fall back to its own
    HLS module — which is LESS robust than the ffmpeg remux (the CDN can stop
    publishing segments and VLC then ends the playlist). This relay gives
    Windows VLC the exact same ffmpeg remux as the POSIX pipe (UTF-8 headers,
    ``.php``/``.pdf`` segments allowed, live timestamps normalised) over a
    plain localhost HTTP stream, which VLC plays perfectly. Fully automatic:
    used only when ffmpeg is present, with the local HLS proxy as fallback.
    """

    def __init__(self):
        import queue as _queue
        self._queue = _queue.Queue(maxsize=256)
        self._closed = False
        self.first_chunk_event = _threading.Event()
        self._httpd = None
        self._thread = None
        self._port = 0

    # ── HTTP server ───────────────────────────────────────────────
    def start(self) -> bool:
        import http.server

        relay = self

        class _Handler(http.server.BaseHTTPRequestHandler):
            protocol_version = "HTTP/1.1"

            def log_message(self, *args):  # silence the TUI
                pass

            def do_GET(self):  # noqa: N802 - http.server API
                if self.path.split("?", 1)[0] != "/live.ts":
                    self.send_error(404)
                    return
                self.send_response(200)
                self.send_header("Content-Type", "video/mp2t")
                self.send_header("Cache-Control", "no-store")
                self.send_header("Connection", "close")
                self.end_headers()
                try:
                    while True:
                        # Longer than the pauses between two attempts.
                        chunk = relay._queue.get(timeout=60)
                        if chunk is None:
                            break
                        self.wfile.write(chunk)
                        self.wfile.flush()
                except Exception:  # player closed the connection
                    pass

        try:
            self._httpd = http.server.ThreadingHTTPServer(
                ("127.0.0.1", 0), _Handler)
        except OSError:
            return False
        self._httpd.daemon_threads = True
        self._port = self._httpd.server_address[1]
        self._thread = _threading.Thread(
            target=self._httpd.serve_forever, daemon=True,
            name="freeflix-ts-relay")
        self._thread.start()
        return True

    @property
    def url(self) -> str:
        return f"http://127.0.0.1:{self._port}/live.ts"

    # ── data feed ────────────────────────────────────────────────
    def feed(self, chunk: bytes) -> None:
        if not chunk or self._closed:
            return
        try:
            self._queue.put(chunk, timeout=5)
        except Exception:
            return
        self.first_chunk_event.set()

    def finish(self) -> None:
        """Signal end-of-stream to the player (it then exits cleanly)."""
        self._closed = True
        try:
            self._queue.put_nowait(None)
        except Exception:
            pass

    def close(self) -> None:
        self.finish()
        httpd, thread = self._httpd, self._thread
        self._httpd = self._thread = None
        if httpd is not None:
            try:
                httpd.shutdown()
                httpd.server_close()
            except Exception:
                pass
        if thread is not None:
            try:
                thread.join(timeout=2)
            except Exception:
                pass


def _play_vlc_http_ts(player_executable, stream_url: str, headers: dict,
                      title: str) -> bool:
    """Windows: same ffmpeg remux as the stdin pipe, delivered over HTTP.

    Returns True on a clean playback. Any failure (no ffmpeg, no data, VLC
    error) returns False so the caller can fall back to the local HLS proxy —
    the user never sees a difference.
    """
    ffmpeg = _resolve_tool("ffmpeg")
    if not ffmpeg:
        return False
    vlc_log = os.path.join(tempfile.gettempdir(), "freeflix-vlc.log")
    try:
        os.unlink(vlc_log)
    except OSError:
        pass
    relay = _TsRelay()
    feed = None
    try:
        if not relay.start():
            return False
        vlc_cmd = [
            player_executable, "--no-one-instance", "--intf", "dummy",
            "--demux=ts", "--play-and-exit", "--quiet",
            "--avcodec-hw=none", "--clock-synchro=0",
            "--ignore-config", "--no-media-library", "--no-plugins-cache",
            "--file-logging", f"--logfile={vlc_log}", "--log-verbose=1",
            relay.url,
        ]
        feed = _LiveFeed(ffmpeg, stream_url, headers)
        feed.open()
        feed.pump(relay.feed, relay.finish)
        # Do not open a VLC window on a dead stream: if ffmpeg produces no
        # data quickly (CDN refused / expired), let the caller use the proxy
        # fallback instead of showing a black window.
        if not relay.first_chunk_event.wait(4.0):
            return False
        vlc = subprocess.Popen(vlc_cmd, stdin=subprocess.DEVNULL, env=_nvidia_env(),
                               stdout=subprocess.DEVNULL,
                               stderr=subprocess.DEVNULL,
                               **_no_console_window())
        rc = vlc.wait()
        if rc != 0 or feed.lost:
            print_error(t("Error running player:"))
            return False
        print_success(t("Playback completed successfully!"))
        return True
    except Exception as e:
        print_error(f"{t('Error running player:')} {e}")
        return False
    finally:
        if feed is not None:
            feed.close()
        relay.close()


#: Streams the menu has just checked down to their first piece.
_alive_at: Dict[str, float] = {}
_ALIVE_FOR = 60.0


def _note_alive(stream_url: str) -> None:
    now = time.time()
    for old in [u for u, at in list(_alive_at.items()) if now - at > _ALIVE_FOR]:
        _alive_at.pop(old, None)
    _alive_at[stream_url] = now


def _seen_alive(stream_url: str) -> bool:
    return time.time() - _alive_at.get(stream_url, 0) < _ALIVE_FOR


def stream_is_dead(stream_url: str, headers: dict = None,
                   timeout: int = 8) -> bool:
    """Whether a stream gives no video, down to its first piece.

    Sites keep the links of files deleted long ago, and some hosts still serve
    the playlist of a video whose pieces are all gone. The player menus only
    offer what passes this. Stricter than ``probe_hls_playable``, which must
    never stop a playback: here a host that does not answer is a dead one,
    after a second try.
    """
    # No User-Agent of our own: several hosts tie their links to the browser
    # that the session imitates, as the local proxy does while playing.
    hdrs = {k: v for k, v in (headers or {}).items() if v}
    for _ in range(2):
        try:
            return _gives_nothing(stream_url or "", hdrs, timeout)
        except Exception:  # noqa: BLE001 - too slow, cut, unreachable
            continue
    return True


def _gives_nothing(stream_url: str, hdrs: dict, timeout: int) -> bool:
    from .proxy import _with_signature

    sess = shared_session()
    path = stream_url.split("?")[0].lower()
    start = {**hdrs, "Range": "bytes=0-1023"}

    def refused(resp) -> bool:
        # 429: alive, only busy.
        code = getattr(resp, "status_code", 200)
        return code >= 400 and code != 429

    if path.endswith(".mpd"):
        return refused(sess.get(stream_url, headers=hdrs, timeout=timeout))
    listed = ".m3u8" in path or path.endswith("/master.txt")
    if not listed:
        # Never the whole film: first what the host says about it.
        try:
            head = sess.head(stream_url, headers=hdrs, timeout=timeout,
                             allow_redirects=True)
            size = int(head.headers.get("Content-Length") or 0)
            kind = str(head.headers.get("Content-Type") or "").lower()
            known = not refused(head)
        except Exception as error:  # noqa: BLE001 - many do not know HEAD
            if "timed out" in str(error).lower():
                raise
            size, kind, known = 0, "", False
        if path.endswith(_DIRECT_MEDIA_EXTS) or size > _HLS_LIST_MAX_BYTES:
            if known:
                return kind.startswith("text/html")
            return refused(sess.get(stream_url, headers=start, timeout=timeout))
    address = stream_url
    for _ in range(2):  # the list of qualities, then the one of its pieces
        resp = sess.get(address, headers=hdrs, timeout=timeout)
        if refused(resp):
            return True
        text = resp.text or ""
        if "#EXTM3U" not in text[:4096]:
            return "<html" in text[:4096].lower()
        text = _with_signature(address, text)
        lines = [line.strip() for line in text.splitlines()
                 if line.strip() and not line.startswith("#")]
        if not lines:
            return True
        address = urllib.parse.urljoin(address, lines[0])
        if "#EXT-X-STREAM-INF" not in text:
            break
    return refused(sess.get(address, headers=start, timeout=timeout))


def probe_hls_playable(stream_url: str, headers: dict = None,
                       timeout: int = 8):
    """Check that an HLS stream is *actually* playable, not just listed.

    Some CDNs answer the playlist with 200 and refuse every segment with 403
    (an expired signed token, or a rights takedown). mpv then dies with a
    cryptic ``[lavf] avformat_open_input() failed`` and VLC shows a black
    window, so the user cannot tell "link expired" from "broken install".

    Returns ``(ok, reason_key)`` where ``reason_key`` is one of ``""``,
    ``"expired"`` (manifest loads, segments refused) or ``"offline"``.
    Best-effort: any unexpected network noise resolves to ``True`` so a
    working stream is never blocked by a probe hiccup.
    """
    import urllib.parse as _up

    if ".m3u8" not in (stream_url or "").lower():
        return True, ""
    if _seen_alive(stream_url):
        return True, ""
    hdrs = {k: v for k, v in (headers or {}).items() if v}
    hdrs.setdefault("User-Agent", DEFAULT_USER_AGENT)
    try:
        resp = shared_session().get(stream_url, headers=hdrs,
                                    timeout=timeout, allow_redirects=True)
    except Exception:  # noqa: BLE001 - network noise must not block playback
        return True, ""
    if getattr(resp, "status_code", 200) not in (200, 206):
        return True, ""  # the player path has its own, better error for this
    try:
        text = resp.text
    except Exception:
        return True, ""
    if "#EXTM3U" not in text[:4096]:
        return True, ""  # direct media mislabelled as HLS: not our business
    base = stream_url
    if "#EXT-X-STREAM-INF" in text:
        # Master playlist: the first variant is the cheapest reliable test.
        variants = [ln.strip() for ln in text.splitlines()
                    if ln.strip() and not ln.startswith("#")]
        if variants:
            base = _up.urljoin(stream_url, variants[0])
            try:
                resp = shared_session().get(base, headers=hdrs,
                                           timeout=timeout)
                text = resp.text
            except Exception:  # noqa: BLE001
                return True, ""
    segments = [ln.strip() for ln in text.splitlines()
                if ln.strip() and not ln.startswith("#")]
    if not segments:
        return True, ""  # empty live playlist: nothing to verify yet
    first = _up.urljoin(base, segments[0])
    try:
        # Its first bytes are enough: a whole piece weighs several megabytes,
        # paid before every playback.
        seg = shared_session().get(first,
                                   headers={**hdrs, "Range": "bytes=0-1023"},
                                   timeout=timeout, allow_redirects=True)
        code = getattr(seg, "status_code", 200)
        if code in (416, 429):
            return True, ""  # alive, it only refuses the way of asking
    except Exception:  # noqa: BLE001
        return True, ""
    if code in (401, 403, 410):
        return False, "expired"
    if code >= 400:
        return False, "offline"
    return True, ""


def _iter_stderr_lines(proc, deadline: float):
    """Yield ``proc.stderr`` lines until EOF or *deadline* — portably.

    ``select.select()`` accepts pipes only on POSIX; on Windows it raises
    ``OSError: [WinError 10038] An operation was attempted on something that
    is not a socket``. That exception escaped the live-stream preflight and
    made Match playback fail on Windows with an unhandled error. A daemon
    reader thread feeding a queue behaves the same on both platforms and still
    honours the deadline (``readline()`` on a Windows pipe blocks forever).
    """
    import queue as _queue
    import threading as _threading_mod

    stderr = getattr(proc, "stderr", None)
    if stderr is None:
        return
    lines: "_queue.Queue" = _queue.Queue()

    def _pump():
        try:
            while True:
                line = stderr.readline()
                if not line:
                    break
                lines.put(line)
        except Exception:  # noqa: BLE001 - pipe closed under us
            pass
        finally:
            lines.put(None)

    _threading_mod.Thread(target=_pump, name="freeflix-probe-stderr",
                          daemon=True).start()
    while time.time() < deadline:
        try:
            line = lines.get(timeout=0.2)
        except _queue.Empty:
            continue
        if line is None:
            return
        yield line


def match_stream_reachable(stream_url: str, headers: dict,
                           timeout: int = 8) -> tuple[bool, str]:
    """Preflight a live Match stream: is the CDN manifest reachable at all?

    Some catalogue entries point to hosts that no longer resolve (a sports
    rights takedown) or that only answer with the exact Referer. Checking once
    here turns "player opens then dies" into a clear, actionable message.
    """
    import urllib.parse

    host = ""
    try:
        host = urllib.parse.urlsplit(stream_url).hostname or ""
    except Exception:
        pass
    try:
        import socket
        if host:
            socket.getaddrinfo(host, 443, proto=socket.IPPROTO_TCP)
    except Exception:
        return False, t("Channel server unreachable (DNS).")
    # Probe with ffmpeg DIRECTLY (same path as playback): the CDN pins some
    # feeds to the client that opened the playlist, so going through our
    # local proxy reported "offline" for streams that actually play.
    ffmpeg = _resolve_tool("ffmpeg")
    if ffmpeg:
        hdr = "".join(
            f"{k}: {str(v).replace(chr(13), ' ').replace(chr(10), ' ')}\r\n"
            for k, v in (headers or {}).items() if v)
        cmd = [ffmpeg, "-hide_banner", "-nostdin", "-loglevel", "error",
               "-headers", hdr,
               "-allowed_segment_extensions", "ALL", "-extension_picky", "0",
               "-rw_timeout", str(max(4, timeout) * 1000000),
               "-analyzeduration", "3000000", "-probesize", "1000000",
               # Live playlists never end: bound the read so the probe cannot
               # hang on a continuous stream (-t BEFORE -i is an input cap).
               "-t", "4", "-i", stream_url,
               "-t", "1", "-f", "null", "-"]
        # IMPORTANT: a live playlist may play forever, so "no exit" is a
        # best-case result, not a failure. Read stderr while it runs and stop
        # as soon as the verdict is known.
        try:
            proc = subprocess.Popen(cmd, stdin=subprocess.DEVNULL,
                                    stdout=subprocess.DEVNULL,
                                    stderr=subprocess.PIPE, text=True,
                                    encoding="utf-8", errors="replace",
                                    env=_nvidia_env(),
                                    **_no_console_window())
        except Exception:
            proc = None
        if proc is not None:
            deadline = time.time() + max(8, timeout + 4)
            lines: list[str] = []
            verdict = None
            try:
                for raw in _iter_stderr_lines(proc, deadline):
                    line = str(raw).strip()
                    if not line:
                        continue
                    lines.append(line)
                    blob = " ".join(lines).lower()
                    if "403 forbidden" in blob:
                        verdict = ("refused",
                                   t("Channel server refused the stream."))
                        break
                    if any(k in blob for k in ("detected", "video:", "audio:",
                                               "frame=", "stream #")):
                        verdict = ("ok", "")
                        break
                    if "invalid data" in blob or "404" in blob:
                        verdict = ("empty",
                                   t("The stream has no data (offline)."))
                        break
            finally:
                try:
                    proc.terminate()
                    proc.wait(timeout=3)
                except Exception:
                    try:
                        proc.kill()
                    except Exception:
                        pass
            if verdict:
                if verdict[0] == "ok":
                    return True, ""
                return False, verdict[1]
            # No verdict in time: the stream keeps flowing (live) → playable.
            # TerminateProcess makes returncode 1 on Windows (vs -SIGTERM on
            # POSIX), so a healthy-but-silent live feed must not look dead.
            if proc.returncode in (0, None) or proc.returncode == -15:
                return True, ""
            if _is_windows() and proc.returncode == 1:
                return True, ""
            return False, t("The stream has no data (offline).")

    try:
        from .yacine_live_proxy import start_live_proxy
        proxy, local = start_live_proxy(stream_url, headers or {})
        try:
            import urllib.request
            with urllib.request.urlopen(local, timeout=timeout) as r:
                body = r.read()
            text = body.decode("utf-8", "replace")
            if "#EXTM3U" not in text and "#EXT-X" not in text:
                return False, t("Channel server refused the stream.")
            segs = [ln.strip() for ln in text.splitlines()
                    if ln.strip() and not ln.startswith("#")]
            if segs and segs[0].startswith("/p/"):
                base = f"http://127.0.0.1:{proxy.httpd.server_address[1]}"
                try:
                    with urllib.request.urlopen(base + segs[-1],
                                                timeout=timeout) as seg:
                        if not seg.read(64):
                            return False, t("The stream has no data (offline).")
                except Exception:
                    return False, t("The stream has no data (offline).")
            return True, ""
        finally:
            proxy.stop()
    except Exception as e:  # noqa: BLE001 - network noise
        msg = str(e) or type(e).__name__
        return False, f"{t('Channel server refused the stream.')} ({msg[:60]})"


def _is_android_playback() -> bool:
    """True when playback must go to an external Android player."""
    try:
        from . import platform_android
        return platform_android.is_android()
    except Exception:
        return False


def play_direct_stream(stream_url: str, headers: dict, title: str,
                       player_name: str = None) -> bool:
    """Play a live stream that needs UTF-8 HTTP headers (YacineTV).

    The local curl_cffi proxy cannot carry header values containing characters
    above U+00FF (the CDN's Referer uses zero-width characters), so this path
    goes straight to mpv/VLC with the exact header strings.
    """
    from .tracker import tracker

    name = (player_name or tracker.get_match_player()
            or tracker.get_player() or "mpv").lower()

    from .yacine_live_proxy import start_live_proxy

    # Match streams need exact HTTP headers and a rewritten HLS proxy; the
    # browser player cannot consume that local manifest. Fall back to mpv (or
    # VLC) instead of showing a dead-end "impossible".
    on_android = _is_android_playback()
    if not on_android and name not in ("mpv", "mpv.net", "mpvnet", "vlc"):
        print_info(t("Match streams use mpv or VLC; launching mpv."))
        name = "mpv"

    # Android has no display for a subprocess player: hand the header-injecting
    # local proxy to mpv-android/VLC via an intent. Without this, Match forced
    # "mpv" and failed with "mpv is not installed" on a phone that perfectly
    # well has mpv-android installed.
    if name == "android" or on_android:
        from . import platform_android

        if not platform_android.available():
            print_error(t("No Android player found — install mpv-android "
                          "(F-Droid)."))
            return False
        try:
            proxy, local_url = start_live_proxy(stream_url, headers)
        except Exception as e:  # noqa: BLE001 - surface a clean player error
            print_error(f"{t('Error running player:')} {e}")
            return False
        try:
            ok, label, diag = platform_android.launch_player(local_url,
                                                             title=title)
        finally:
            # Keep the proxy alive while the external app reads it: stopping it
            # here would kill the stream mid-play. The intent hands over now,
            # so wait for the user like the episode path does.
            pass
        if not ok:
            proxy.stop()
            print_error(t("Could not launch the Android player."))
            if platform_android.is_proot():
                print_warning(t("Under proot, Android's 'am' can't launch apps. "
                                "Run FreeFlix CLI directly in Termux."))
            if diag:
                console.print(f"[dim]{diag[:400]}[/dim]")
            console.print(f"[dim]{platform_android.diagnose()}[/dim]")
            return False
        platform_android.keep_awake(True)
        print_success(f"{t('Playing in')} {label} …")
        try:
            from .cli_utils import pause
            pause()
        except (KeyboardInterrupt, EOFError):
            pass
        platform_android.keep_awake(False)
        proxy.stop()
        return True

    if name in ("mpv", "mpv.net", "mpvnet"):
        exe = _resolve_or_install("mpv")
        if not exe:
            print_error(t("mpv is not installed or not in PATH."))
            return False
        # Direct ffmpeg pipe first: the CDN answers 404 when the playlist is
        # relayed through the local proxy, but serves ffmpeg directly.
        if _resolve_tool("ffmpeg") and _play_ffmpeg_pipe(
                exe, stream_url, headers, title):
            return True
        try:
            proxy, local_url = start_live_proxy(stream_url, headers)
        except Exception as e:  # noqa: BLE001 - surface a clean player error
            print_error(f"{t('Error running player:')} {e}")
            return False
        try:
            return _play_dash_mpv(exe, local_url, {}, title, live=True)
        finally:
            proxy.stop()

    if name == "vlc":
        exe = _resolve_or_install("vlc")
        if not exe:
            print_error(t("VLC is not installed or not in PATH."))
            return False
        # VLC only reads a TS stream from stdin reliably on POSIX: on Windows
        # its stdin input is unreliable (the '-' input may never start, so the
        # window stays black forever instead of exiting). Go straight to the
        # local HLS proxy there — VLC then talks plain localhost, which works.
        if _resolve_tool("ffmpeg"):
            if not _is_windows() and _play_vlc_pipe(
                    exe, stream_url, headers, title):
                return True
            # Windows: VLC's stdin input is unreliable, but it plays a plain
            # localhost HTTP stream perfectly. Same ffmpeg remux as the POSIX
            # pipe, so live matches keep the pipe's robustness on Windows too.
            if _is_windows() and _play_vlc_http_ts(
                    exe, stream_url, headers, title):
                return True
        # Fallback without ffmpeg: normal VLC + local HLS proxy.
        try:
            proxy, local_url = start_live_proxy(stream_url, headers)
        except Exception as e:  # noqa: BLE001 - surface a clean player error
            print_error(f"{t('Error running player:')} {e}")
            return False
        # --no-one-instance is mandatory:
        # otherwise it forwards the URL to an existing instance and exits.
        vlc_log = os.path.join(tempfile.gettempdir(), "freeflix-vlc.log")
        try:
            os.unlink(vlc_log)
        except OSError:
            pass
        cmd = [exe, "--no-one-instance", "--play-and-exit", "--quiet",
               # Decoding on the processor heats a laptop for a whole match.
               "--avcodec-hw=any", "--ignore-config",
               "--no-media-library", "--no-plugins-cache",
               "--file-logging", f"--logfile={vlc_log}",
               "--log-verbose=1", local_url]
        # Stop a previous detached VLC proxy before starting a new one.
        _stop_vlc_keepalive()
        # VLC's libva/DBus warnings would otherwise be printed over the TUI.
        proc = subprocess.Popen(cmd, env=_nvidia_env(),
                                stdout=subprocess.DEVNULL,
                                stderr=subprocess.DEVNULL,
                                **_no_console_window())
        try:
            rc = proc.wait(timeout=3)
        except subprocess.TimeoutExpired:
            # VLC stayed in the foreground: wait until the window is closed.
            try:
                rc = proc.wait()
                if rc == 0:
                    print_success(t("Playback completed successfully!"))
                else:
                    print_error(t("Error running player:"))
                return rc == 0
            finally:
                proxy.stop()
        if rc == 0:
            try:
                with open(vlc_log, encoding="utf-8", errors="replace") as f:
                    vlc_text = f.read()
            except OSError:
                vlc_text = ""
            low = vlc_text.lower()
            if ("connection failure" in low or "cannot connect" in low
                    or "http error" in low or "error: http" in low):
                print_warning(f"{t('VLC stopped early. Log:')} {vlc_log}")
                proxy.stop()
                return False
            # VLC detached its window and returned immediately: the local
            # proxy must survive in the background so the window can play.
            _VLC_KEEPALIVE.append(proxy)
            print_success(t("Playing in VLC…"))
            return True
        print_warning(f"{t('VLC stopped early. Log:')} {vlc_log}")
        proxy.stop()
        print_error(t("Error running player:"))
        return False

    print_error(t("This stream needs mpv or VLC: the required HTTP headers cannot be forwarded to a browser."))
    return False


def _play_android_external(stream_url, headers, player_config, domain, is_mp4,
                           title, proxy, selected_quality=None,
                           selected_variant_uri=None) -> bool:
    """Hand playback to an external Android player (mpv-android / VLC).

    Extracted from ``play_video`` on purpose: the hand-off needs its own
    variables (proxy headers, chosen variant, encoded URL). They used to be
    locals of ``play_video`` guarded by ``if player_name == "android"``, so a
    careless edit could leak one into the desktop branches — which is exactly
    what broke PC playback with "cannot open mpv" (an ``android_stream``
    reference reached the desktop proxy paths). Nothing here can affect the
    desktop flow now.
    """
    from . import platform_android

    proxy_headers = dict(headers or {})
    referer = proxy_headers.get("Referer")
    if referer:
        proxy_headers["Referer"] = referer
    if (player_config or {}).get("alt-used") is True:
        proxy_headers["Alt-Used"] = domain
    sec_headers = (player_config or {}).get("sec_headers")
    if isinstance(sec_headers, str):
        for part in sec_headers.split(";"):
            if ":" in part:
                k, v = part.split(":", 1)
                proxy_headers[k.strip()] = v.strip()

    target = selected_variant_uri or stream_url
    encoded_url = urllib.parse.quote(target)
    encoded_headers = urllib.parse.quote(json.dumps(proxy_headers))

    proxy.ensure_started()
    if not proxy.PROXY_URL:
        print_error(t("Proxy server not initialized."))
        return False

    endpoint = _proxy_endpoint(target, player_config or {}, is_mp4)
    local_stream_url = (f"{proxy.PROXY_URL}/{endpoint}?url={encoded_url}"
                        f"&headers={encoded_headers}&k={proxy.PROXY_TOKEN}")

    if not platform_android.available():
        print_error(t("No Android player found — install mpv-android (F-Droid)."))
        return False

    ok, label, diag = platform_android.launch_player(local_stream_url,
                                                     title=title)
    if not ok:
        print_error(t("Could not launch the Android player."))
        if platform_android.is_proot():
            print_warning(t("Under proot, Android's 'am' can't launch apps. "
                            "Run FreeFlix CLI directly in Termux "
                            "(pip install curl_cffi --pre), "
                            "or use Termux:X11 + mpv."))
        if diag:
            console.print(f"[dim]{diag[:400]}[/dim]")
        console.print(f"[dim]{platform_android.diagnose()}[/dim]")
        return False

    quality_note = f" · {selected_quality}p" if selected_quality else ""
    platform_android.keep_awake(True)
    print_success(f"{t('Playing in')} {label}{quality_note} …")
    # The external app's lifecycle is not observable: wait for the user (this
    # also keeps the proxy — and its headers — alive while the player reads).
    try:
        from .cli_utils import pause
        pause()
    except (KeyboardInterrupt, EOFError):
        pass
    platform_android.keep_awake(False)
    _LAST_PLAYBACK["finished"] = True  # assume watched → allow auto-next
    return True


def play_video(
    url: str,
    headers: dict,
    title: str = "FreeFlix Stream",
    subtitle_url: str = None,
    is_direct: bool = False,
    is_mp4: bool = False,
    is_dash: bool = False,
    force_player: str = None,
    _with_ui: bool = True,
    batch_view=None,
    subfolder: str = None,
    batch_label: str = None,
    relay_download: bool = False,
) -> bool:
    """
    Attempt to play a video with the chosen player.

    Args:
        url: Video player URL
        headers: HTTP headers for the request
        title: Title of the video to display in the player

    Returns:
        True if playback succeeded, False otherwise
    """

    # Lazy import : keeps the proxy (+ m3u8 lib / server) out of startup (the proxy is only
    # imported / started the first time something is actually played).
    from . import proxy

    _LAST_PLAYBACK["finished"] = False  # reset the auto-next signal per playback
    _LAST_PLAYBACK["next"] = _LAST_PLAYBACK["dead"] = False
    _LAST_PLAYBACK["about"] = dict(_NEXT_PLAYBACK)
    _NEXT_PLAYBACK.clear()

    if hasattr(player, "new_url") and isinstance(player.new_url, dict):
        for old, new in player.new_url.items():
            url = url.replace(old, new)

    output_suppressed = getattr(_suppress_print, "active", False)

    headers = headers or {}
    if not output_suppressed:
        print_info(f"{t('Resolving stream for:')} [cyan]{mask_url(url)}[/cyan]")

    # Determine player configuration
    player_config = {}
    _host = player._url_host(url)
    for player_name, config in player.players.items():
        # Host/label matching, not substring: a query like "?ref=sibnet" or a
        # path containing "veev"/"ok.ru" used to select the WRONG player config
        # (wrong Referer/mode → CDN 403 or a bypassed proxy).
        if player._host_matches(_host, player_name):
            player_config = config
            break

    if is_direct:
        stream_url = url
    else:
        try:
            if output_suppressed:
                stream_url = _cached_resolve(url, headers)
            else:
                with Progress(
                    SpinnerColumn(),
                    TextColumn("[progress.description]{task.description}"),
                    console=console,
                ) as progress:
                    progress.add_task(description=t("Getting stream URL..."), total=None)
                    stream_url = _cached_resolve(url, headers)
            if stream_url and stream_url.startswith("/"):
                stream_url = (
                    "https://"
                    + url.removeprefix("https://")
                    .removeprefix("http://")
                    .split("/")[0]
                    + stream_url
                )
        except Exception as e:
            if not output_suppressed:
                print_error(f"{t('Error resolving stream URL:')} {e}")
            _LAST_PLAYBACK["dead"] = True
            return False

    if not stream_url:
        if not output_suppressed:
            print_error(t("Could not resolve stream URL."))
        _LAST_PLAYBACK["dead"] = True
        return False

    # Merge headers learned by the resolver (Vidzy's gate Cookie/Referer).
    # Without this, mpv/yt-dlp get HTTP 403 while the browser player works.
    try:
        resolver_headers = player.get_stream_headers(stream_url)
        if resolver_headers:
            headers = {**headers, **resolver_headers}
    except Exception:
        pass

    # Register a refresher so the proxy can RE-RESOLVE this stream if the CDN
    # token expires mid-playback (403/410) — playback recovers instead of dying.
    if not is_direct:
        try:
            proxy.set_stream_refresher(
                lambda u=url, h=dict(headers or {}): _refresh_stream_url(u, h)
            )
        except Exception:
            pass

    if not output_suppressed:
        print_success(f"{t('Stream URL:')} [cyan]{mask_url(stream_url)}[/cyan]")

    local_subtitle_path = subtitle_url
    if subtitle_url and subtitle_url.startswith("http"):
        print_info(t("Downloading subtitle file for compatibility..."))
        try:
            from curl_cffi import requests

            # Reuse the stream headers : subtitle files often live on the
            # same hotlink-protected CDN (HiAnime answers 403 HTML without
            # the embed Referer).
            r = requests.get(subtitle_url, headers=headers or {},
                             timeout=10, impersonate="chrome")
            content = r.content
            if len(content or b"") > 5 * 1024 * 1024:
                raise ValueError("subtitle file too large (>5 MB)")
            head = (content[:512] or b"").lower()
            if b"<html" in head or b"<!doctype" in head:
                raise ValueError("subtitle URL returned an HTML page, not subtitles")
            sub_ext = ".vtt" if "vtt" in subtitle_url.lower() else ".srt"
            # Many subtitle hosts (OpenSubtitles & co, used by GoldenAnime)
            # serve the .srt GZIPPED or inside a ZIP — writing the raw bytes
            # as .srt gives mpv an unreadable file. Decompress first.
            if content[:2] == b"\x1f\x8b":  # gzip
                import gzip
                content = gzip.decompress(content)
            elif content[:2] == b"PK":  # zip
                import zipfile
                import io
                try:
                    z = zipfile.ZipFile(io.BytesIO(content))
                    names = [
                        n for n in z.namelist()
                        if n.lower().endswith((".srt", ".vtt", ".ass", ".ssa"))
                    ]
                    if names:
                        content = z.read(names[0])
                        sub_ext = os.path.splitext(names[0])[1] or ".srt"
                except Exception:
                    pass
            fd, temp_sub = tempfile.mkstemp(suffix=sub_ext, prefix="freeflix_sub_")
            with os.fdopen(fd, "wb") as f:
                f.write(content)
            local_subtitle_path = temp_sub
            print_success(t("Subtitles downloaded locally."))
        except Exception as e:
            print_error(f"{t('Failed to download subtitles:')} {e}")

    # Fallback: if no subtitle and the user has configured an OpenSubtitles key,
    # try to fetch one automatically by title.
    if not local_subtitle_path and tracker.get_opensubtitles_key():
        try:
            from . import subtitles as os_subs
            # Subtitles follow the chosen *content* (anime) language : pick
            # English → English subs, French → French subs. Fall back to the
            # interface language, then English.
            sub_lang = (
                tracker.get_anime_language()
                or tracker.get_language()
                or "en"
            )
            print_info(f"{t('No source subtitles; trying OpenSubtitles fallback')} ({sub_lang})…")
            fetched = os_subs.fetch_best_subtitle(title, languages=sub_lang)
            if fetched:
                local_subtitle_path = fetched
                print_success(f"{t('OpenSubtitles match downloaded:')} {fetched}")
            else:
                print_info(t("No OpenSubtitles match found."))
        except Exception as e:
            print_info(f"{t('OpenSubtitles lookup skipped:')} {e}")

    # Quality selection : if the resolved stream is a multi-variant HLS
    # master (e.g. vidmoly 1080p/480p, anizone 1080p…360p), let the user
    # pick. We apply the choice via mpv's --hls-bitrate on the MASTER
    # rather than swapping stream_url to a single variant playlist :
    # masters with a SEPARATE audio rendition (EXT-X-MEDIA TYPE=AUDIO,
    # e.g. anizone) would otherwise lose their audio track when reduced
    # to a video-only variant. Keeping the master preserves audio for
    # both muxed and split-audio streams.
    # Also doubles as a Cloudflare-block probe. Skipped for batch.
    selected_hls_bitrate = None
    selected_quality = None  # height for yt-dlp download (e.g. 1080)
    # External players (Android) cannot be told "use variant N": they pick
    # their own rendition from a master playlist, which is why choosing 320p
    # still played 1080p. Handing them the CHOSEN variant's media playlist
    # instead makes the selection authoritative.
    selected_variant_uri = None
    if not force_player and not is_dash:
        try:
            probe_headers = _proxy_request_headers(
                url, player_config, is_direct, headers
            )
            probe = (_kept_probe(stream_url)
                     or _probe_stream(stream_url, probe_headers))
            if probe.get("blocked") == "cloudflare":
                print_error(t(
                    "This source is Cloudflare-protected and can't be played "
                    "from the terminal."
                ))
                print_info(t(
                    "→ Pick ANOTHER source from the list (e.g. Vidlink, another "
                    "server), or try again later."
                ))
                _LAST_PLAYBACK["dead"] = True
                return False
            _variants = probe.get("variants", [])
            if len(_variants) > 1:
                chosen = _same_quality(_variants)
                if chosen is None:
                    chosen = _prompt_hls_quality(_variants)
                if chosen is False:
                    return False  # ← Back → previous level (don't play)
                _LAST_PLAYBACK["height"] = (chosen or {}).get("height") or 0
                if chosen and chosen.get("bandwidth"):
                    selected_hls_bitrate = chosen["bandwidth"]
                    selected_quality = chosen.get("height")
                    selected_variant_uri = chosen.get("uri")
                    print_info(f"{t('Quality:')} [cyan]{chosen['label']}[/cyan]")
        except Exception:
            pass

    force_manual_mode = False
    while True:  # Loop to allow retrying with another player
        if force_player:
            # Caller-imposed choice (e.g. batch download). No prompts, no fallbacks.
            player_name = force_player
            player_executable = None
        else:
            player_pref = tracker.get_player()
            # A fresh install starts with no saved player (progress.json has
            # "player": null). mpv is the recommended engine and already
            # installed on most machines: use it straight away instead of
            # stopping the playback flow to ask again. The interactive picker
            # is still shown whenever mpv is missing, when the user saved
            # "manual", or after a playback failure ("Try another player").
            if (not player_pref and not force_manual_mode
                    and not _ON_ANDROID and get_mpv_path()):
                player_pref = "mpv"
            if force_manual_mode or not player_pref or player_pref == "manual":
                # Separate display labels from the internal values so the
                # "(recommended)" tag on mpv doesn't leak into player_name.
                if _ON_ANDROID:
                    # No subprocess mpv on Android — hand off to mpv-android.
                    player_values = ["android", "browser", "download"]
                    player_labels = [
                        f"android ({t('recommended')})",
                        t("browser"),
                        t("download"),
                        t("← Back"),
                    ]
                else:
                    player_values = ["mpv", "vlc", "browser", "download"]
                    player_labels = [
                        f"mpv ({t('recommended')})",
                        "vlc",
                        t("browser"),
                        t("download"),
                        t("← Back"),
                    ]
                player_choice = select_from_list(
                    player_labels,
                    f"{icon('gamepad')} {t('Select video player:')}",
                    clear_on_back=False, inline=True,
                )

                if player_choice == len(player_values):  # Back
                    return False

                player_name = player_values[player_choice]
                player_executable = None
            else:
                player_name = player_pref
                player_executable = None
                # A desktop player can't run headless on Android — hand off to
                # the external Android player instead.
                if _ON_ANDROID and player_name in ("mpv", "vlc"):
                    player_name = "android"

        # --- 1. Preparation of Headers & Referer for both players ---
        # Calculate Referer
        domain = ""
        if not is_direct:
            try:
                domain = url.split("/")[2].lower()
                referer = f"https://{domain}"
                if player_config.get("referrer") == "full":
                    referer = url
                elif player_config.get("referrer") == "path":
                    referer = f"https://{domain}/"
                elif isinstance(player_config.get("referrer"), str):
                    referer = player_config.get("referrer")

                referer = f"{referer}/"
            except IndexError:
                referer = headers.get("Referer", "")
        else:
            referer = headers.get("Referer", "")

        user_agent = headers.get("User-Agent", DEFAULT_USER_AGENT)

        if player_name in ("android", "browser", "download"):
            pass  # No specific executable needed at this stage
        elif player_name == "vlc":
            # Resolve VLC, offering to install it if missing.
            player_executable = _resolve_or_install("vlc")
            if not player_executable:
                print_error(t("VLC not found. Please install it or add it to your PATH."))
                retry = handle_player_error("VLC")
                if retry == 1:  # Back
                    return False
                force_manual_mode = True
                continue
        else:
            # mpv (Windows-aware: mpv.net → mpvnet.exe) and others, with an
            # install offer when the binary is missing.
            player_executable = _resolve_or_install(player_name)
            if not player_executable:
                print_error(f"{player_name} {t('is not installed or not in PATH.')}")
                retry = handle_player_error(player_name)
                if retry == 1:  # Back
                    return False
                force_manual_mode = True
                continue

        if is_dash:
            if player_name != "mpv":
                print_warning(t(
                    "DASH streams require mpv. Choose mpv (recommended) or "
                    "another source."
                ))
                return False
            return _play_dash_mpv(
                player_executable=player_executable,
                stream_url=stream_url,
                headers=headers,
                title=title,
                subtitle_path=local_subtitle_path,
            )

        if player_name == "download":
            # Vidzy/fsvid/uqload reject yt-dlp's TLS fingerprint (or serve it
            # a 30 s ad) even though the same URL streams correctly through
            # our curl_cffi proxy. Route the download through the SAME local
            # proxy endpoint, so yt-dlp talks to localhost while the proxy
            # fetches with the browser fingerprint and real headers/cookies.
            #
            # The provider passes its catalogue Referer (french-stream.net).
            # The CDN needs the EMBED's Referer, exactly like playback (which
            # overrides it in proxy_headers). Without this, voe/other hosts
            # answered 403 to yt-dlp while mpv played fine.
            dl_headers = dict(headers or {})
            if referer:
                dl_headers["Referer"] = referer
            if player_config.get("origin") and domain:
                dl_headers["Origin"] = f"https://{domain}"
            dl_url = _proxy_download_url(
                stream_url, dl_headers, player_config, bool(is_mp4))
            success = _download_stream(
                stream_url=dl_url,
                referer=referer,
                user_agent=user_agent,
                title=title,
                is_mp4=is_mp4,
                local_subtitle_path=local_subtitle_path,
                quality=selected_quality,
                _with_ui=_with_ui,
                batch_view=batch_view,
                subfolder=subfolder,
                batch_label=batch_label,
                headers=dl_headers,
            )
            if success:
                return True
            if force_player:
                # Non-interactive caller (batch). Just report failure.
                return False
            if relay_download:
                # The caller knows the other players and goes on by itself.
                _LAST_DOWNLOAD["failed"] = True
                return False
            retry = select_from_list(
                [
                    t("Try another player/backend"),
                    t("Retry download"),
                    t("← Back"),
                ],
                t("The download failed. What would you like to do?"),
            )
            if retry == 0:
                force_manual_mode = True
                continue
            elif retry == 1:
                continue
            else:
                return False

        if player_name == "android":
            return _play_android_external(
                stream_url, headers, player_config, domain, is_mp4, title,
                proxy, selected_quality, selected_variant_uri)

        if player_name == "browser":
            print_info(t("Launching [bold cyan]Browser[/bold cyan] Player..."))

            # Construct Proxy URL
            proxy_headers = headers.copy()
            if referer:
                proxy_headers["Referer"] = referer

            if player_config.get("alt-used") is True:
                proxy_headers["Alt-Used"] = domain

            sec_headers = player_config.get("sec_headers")
            if sec_headers:
                if isinstance(sec_headers, str):
                    for part in sec_headers.split(";"):
                        if ":" in part:
                            k, v = part.split(":", 1)
                            proxy_headers[k.strip()] = v.strip()

            headers_json = json.dumps(proxy_headers)
            encoded_url = urllib.parse.quote(stream_url)
            encoded_headers = urllib.parse.quote(headers_json)

            # Start the local proxy lazily on first playback.
            proxy.ensure_started()
            if not proxy.PROXY_URL:
                print_error(t("Proxy server not initialized."))
                return False

            endpoint = _proxy_endpoint(stream_url, player_config, is_mp4)

            local_stream_url = (f"{proxy.PROXY_URL}/{endpoint}?url={encoded_url}"
                               f"&headers={encoded_headers}&k={proxy.PROXY_TOKEN}")

            encoded_local_stream_url = urllib.parse.quote(local_stream_url)
            browser_player_url = (
                f"{proxy.PROXY_URL}/player?url={encoded_local_stream_url}"
            )

            if local_subtitle_path:
                abs_sub_path = os.path.abspath(local_subtitle_path)
                encoded_sub = urllib.parse.quote(abs_sub_path)
                browser_player_url += f"&sub_path={encoded_sub}"

            # Reset heartbeat and event
            proxy.player_finished_event.clear()
            proxy.player_heartbeat_time = time.time()

            webbrowser.open(browser_player_url)
            print_info(
                t("Waiting for playback to finish in browser... (Close the tab to continue)")
            )

            try:
                # Polling loop
                while True:
                    time.sleep(1)
                    if proxy.player_finished_event.is_set():
                        print_success(
                            t("Playback finished (end of video or manually marked).")
                        )
                        return True

                    # A browser that starts cold takes its time, and one that
                    # hides the tab only lets it speak once a minute. A closed
                    # tab says so itself.
                    if time.time() - proxy.player_heartbeat_time > 75.0:
                        print_success(t("Browser tab closed or playback stopped."))
                        return True
            except KeyboardInterrupt:
                print_info(f"\n{t('Playback interrupted by user.')}")
                return True
            except Exception as e:
                print_error(f"{t('Error monitoring browser player:')} {e}")
                return False

        # Determine Launch Mode from config
        mode = player_config.get("mode", "proxy")  # Default to proxy

        if mode == "proxy":
            # Preflight BEFORE opening the player. A signed CDN link that
            # expired between resolution and playback answers the playlist
            # with 200 and every segment with 403; mpv then reports only
            # "[lavf] avformat_open_input() failed" and VLC shows a black
            # window. Ask once, and say what actually happened.
            probe_headers = dict(headers or {})
            if referer:
                probe_headers.setdefault("Referer", referer)
            playable, why = probe_hls_playable(stream_url, probe_headers)
            if not playable:
                if why == "expired":
                    print_error(t("This stream link has expired (CDN refused the segments)."))
                    print_info(t("Reopen the episode or pick another source to get a fresh link."))
                else:
                    print_error(t("The stream is offline (no playable data)."))
                _LAST_PLAYBACK["dead"] = True
                return False

            print_info(
                f"{t('Launching')} [bold cyan]{player_name}[/bold cyan] {t('via Proxy')} ({player_executable})..."
            )

            # Construct Proxy URL
            # We need to pass the headers to the proxy
            # Combine all necessary headers
            proxy_headers = headers.copy()
            if referer:
                proxy_headers["Referer"] = referer

            # Some CDNs (e.g. embed4me → TikTok CDN) only serve the stream when
            # the request carries the embed's Origin, exactly like the browser
            # player does — Referer alone gets a 403. Send it when configured.
            if player_config.get("origin") and domain:
                proxy_headers["Origin"] = f"https://{domain}"

            # Add specific headers from config
            if player_config.get("alt-used") is True:
                proxy_headers["Alt-Used"] = domain

            sec_headers = player_config.get("sec_headers")
            if sec_headers:
                # Parse sec_headers string if needed, or just add them
                if isinstance(sec_headers, str):
                    for part in sec_headers.split(";"):
                        if ":" in part:
                            k, v = part.split(":", 1)
                            proxy_headers[k.strip()] = v.strip()

            headers_json = json.dumps(proxy_headers)
            encoded_url = urllib.parse.quote(stream_url)
            encoded_headers = urllib.parse.quote(headers_json)

            # Start the local proxy lazily on first playback.
            proxy.ensure_started()
            if not proxy.PROXY_URL:
                print_error(t("Proxy server not initialized."))
                return False

            endpoint = _proxy_endpoint(stream_url, player_config, is_mp4)

            local_stream_url = (f"{proxy.PROXY_URL}/{endpoint}?url={encoded_url}"
                               f"&headers={encoded_headers}&k={proxy.PROXY_TOKEN}")

            try:
                cmd = [player_executable]
                if player_name == "vlc":
                    # MANDATORY: a configured/leftover one-instance VLC would
                    # forward the URL to an EXISTING window and exit(0). That
                    # existing instance may be a --intf dummy one (live/pipe
                    # fallback): the user then hears the audio but never sees
                    # an interface. Same reason as the direct/live paths.
                    cmd.append("--no-one-instance")
                cmd.append(local_stream_url)
                if player_name == "vlc":
                    # Quiet the libav/libva/codec flood, and cap the adaptive
                    # (HLS) ladder to the chosen resolution so VLC doesn't ramp
                    # up to the highest variant, ignoring the picked quality.
                    cmd.append("--quiet")
                    if selected_quality:
                        cmd.append(f"--adaptive-maxheight={selected_quality}")
                    if local_subtitle_path:
                        print_warning(
                            t("Note: VLC natively struggles to sync external subtitles on HLS/M3U8 streams (subtitles may flash). Strongly recommend using MPV instead.")
                        )
                    cmd.append(f"--meta-title={title}")
                    if local_subtitle_path:
                        cmd.append(f"--sub-file={local_subtitle_path}")
                elif player_name == "mpv":
                    cmd.extend(_mpv_config_args())  # FreeFlix-only mpv config
                    cmd.extend(_mpv_resilience_args())  # big cache to ride out stalls
                    cmd.append(f"--title={title}")
                    if selected_hls_bitrate:
                        # Cap to the chosen variant ; mpv keeps the master's
                        # audio rendition.
                        cmd.append(f"--hls-bitrate={selected_hls_bitrate}")
                    if local_subtitle_path:
                        cmd.append(f"--sub-files={local_subtitle_path}")

                pos_args, pos_file, pos_key = ([], None, None)
                ipc_monitor = None
                if player_name == "mpv":
                    pos_args, pos_file, pos_key = _mpv_position_args(title)
                    cmd.extend(pos_args)
                    ipc_args, ipc_monitor = _mpv_ipc_args(pos_key)
                    cmd.extend(ipc_args)

                run_env = _nvidia_env() if player_name == "mpv" else None
                # Proxy mode : show live data usage and the total at the end.
                if ipc_monitor:
                    _chain_title_updater(ipc_monitor, title)
                    ipc_monitor.start()
                started = time.time()
                try:
                    _run_with_data_meter(cmd, env=run_env, quiet=(player_name == "vlc"))
                finally:
                    if ipc_monitor:
                        ipc_monitor.stop()
                        _LAST_PLAYBACK["finished"] = ipc_monitor.finished_naturally()
                    _set_term_title("FreeFlix CLI")
                if player_name == "mpv":
                    _save_mpv_position(pos_file, pos_key)
                    _after_mpv(ipc_monitor, pos_key)
                # mpv exits within a couple of seconds when the demuxer could
                # not open the stream (expired manifest, CDN hiccup). A real
                # playback, even a short one, always lasts longer than this.
                if player_name == "mpv" and time.time() - started < 3.0:
                    playable, why = probe_hls_playable(stream_url, probe_headers,
                                                       timeout=6)
                    if not playable:
                        if why == "expired":
                            print_error(t("This stream link has expired (CDN refused the segments)."))
                            print_info(t("Reopen the episode or pick another source to get a fresh link."))
                        else:
                            print_error(t("The stream is offline (no playable data)."))
                        _LAST_PLAYBACK["dead"] = True
                        return False
                    print_info(t("mpv closed immediately — retrying once."))
                    try:
                        _run_with_data_meter(cmd, env=run_env, quiet=False)
                    finally:
                        _save_mpv_position(pos_file, pos_key)
                print_success(t("Playback completed successfully!"))
                return True
            except Exception as e:
                print_error(f"{t('Error running player via proxy:')} {e}")

        elif mode == "direct":
            print_info(
                f"{t('Launching')} [bold cyan]{player_name}[/bold cyan] {t('directly')} ({player_executable})..."
            )
            try:
                if player_name == "vlc":
                    # VLC Command construction (quiet + capped adaptive quality)
                    cmd = [
                        player_executable,
                        # A configured one-instance VLC would forward the URL
                        # to an existing window and exit(0), so FreeFlix would
                        # report success while nothing played.
                        "--no-one-instance",
                        "--quiet",
                        stream_url,
                        f":http-referrer={referer}",
                        f":http-user-agent={user_agent}",
                        f"--meta-title={title}",
                    ]
                    if selected_quality:
                        cmd.append(f"--adaptive-maxheight={selected_quality}")
                    if local_subtitle_path:
                        print_warning(
                            t("Note: VLC natively struggles to sync external subtitles on HLS/M3U8 streams (subtitles may flash). Strongly recommend using MPV instead.")
                        )
                        cmd.append(f"--sub-file={local_subtitle_path}")
                    subprocess.run(cmd, check=True,
                                   stdout=subprocess.DEVNULL,
                                   stderr=subprocess.DEVNULL,
                                   **_no_console_window())
                else:
                    # MPV Command construction
                    try:
                        origin_domain = referer.split('/')[2] if referer else ""
                    except IndexError:
                        origin_domain = ""
                    # --http-header-fields is a COMMA-separated list option:
                    # joining the fields with ';' (as this used to) made mpv
                    # see ONE malformed header and the CDN answered 403.
                    header_fields = []
                    if origin_domain:
                        header_fields.append(f"Origin: https://{origin_domain}")
                    add_default_sec_headers = False

                    if player_config.get("alt-used") is True:
                        # In direct mode `domain` (from the player URL) is not
                        # computed, so fall back to the stream host instead of
                        # sending an empty Alt-Used value.
                        alt_host = domain
                        if not alt_host:
                            try:
                                alt_host = (
                                    urllib.parse.urlsplit(stream_url).hostname
                                    or ""
                                )
                            except Exception:
                                alt_host = ""
                        if alt_host:
                            header_fields.insert(0, f"Alt-Used: {alt_host}")

                    sec_headers = player_config.get("sec_headers")
                    if sec_headers:
                        if isinstance(sec_headers, str):
                            for part in sec_headers.split(";"):
                                part = part.strip()
                                if part:
                                    header_fields.append(part)
                        elif isinstance(sec_headers, bool) and sec_headers is True:
                            add_default_sec_headers = True
                    else:
                        add_default_sec_headers = True

                    if add_default_sec_headers:
                        header_fields.extend([
                            "Sec-Fetch-Dest: iframe",
                            "Sec-Fetch-Mode: navigate",
                            "Sec-Fetch-Site: same-origin",
                        ])

                    if player_config.get("no-header") is True:
                        header_fields = []

                    # A comma inside a value would corrupt mpv's list; drop
                    # that header only (same policy as the DASH path).
                    clean_fields = []
                    for field in header_fields:
                        field = str(field).replace("\r", " ").replace("\n", " ")
                        if field.strip() and "," not in field:
                            clean_fields.append(field)
                    headers_mpv = ",".join(clean_fields)

                    print_info(f"{t('Headers:')} {headers_mpv}")

                    # Args are passed as a LIST, so no shell quoting: wrapping
                    # values in literal '"' made mpv send quotes inside the
                    # Referer/UA/header values (rejected by several CDNs).
                    cmd = [
                        player_executable,
                        *_mpv_config_args(),  # FreeFlix-only mpv config
                        *_mpv_resilience_args(),  # big cache to ride out stalls
                        f"--referrer={referer}",
                        f"--user-agent={user_agent}",
                        f"--http-header-fields={headers_mpv}",
                        f"--title={title}",
                    ]
                    # No proxy retries behind this one: a lost connection must
                    # not freeze the video for good.
                    cmd.append("--network-timeout=20")
                    if selected_hls_bitrate:
                        cmd.append(f"--hls-bitrate={selected_hls_bitrate}")
                    if local_subtitle_path:
                        cmd.append(f"--sub-files={local_subtitle_path}")
                    pos_args_d, pos_file_d, pos_key_d = _mpv_position_args(title)
                    cmd.extend(pos_args_d)
                    ipc_args_d, ipc_mon_d = _mpv_ipc_args(pos_key_d)
                    cmd.extend(ipc_args_d)
                    cmd.append(stream_url)
                    if ipc_mon_d:
                        _chain_title_updater(ipc_mon_d, title)
                        ipc_mon_d.start()
                    try:
                        subprocess.run(cmd, check=True, env=_nvidia_env(),
                                       **_no_console_window())
                    finally:
                        if ipc_mon_d:
                            ipc_mon_d.stop()
                            _LAST_PLAYBACK["finished"] = ipc_mon_d.finished_naturally()
                        _set_term_title("FreeFlix CLI")
                    _save_mpv_position(pos_file_d, pos_key_d)
                    _after_mpv(ipc_mon_d, pos_key_d)

                print_success(t("Playback completed successfully!"))
                return True

            except subprocess.CalledProcessError as e:
                print_error(f"{t('Error running player:')} {e}")
                # Retry logic below
            except Exception as e:
                print_error(f"{t('An unexpected error occurred:')} {e}")
                # Retry logic below

        # Common retry logic
        if force_player:
            # Non-interactive caller (batch). Don't prompt; just bail.
            return False
        retry = select_from_list(
            [
                t("Try another player"),
                t("Retry with same player"),
                t("← Back"),
            ],
            t("The player failed. What would you like to do?"),
            inline=True,
        )
        if retry == 0:  # Try another player
            continue
        elif retry == 1:  # Retry with same player
            continue
        else:  # Back
            force_manual_mode = True
            return False



