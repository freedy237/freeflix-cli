"""`freeflix --test android` — a full, printed self-test for a phone.

Why: the Android playback paths (chosen quality, Match through the local
proxy, launch by intent, icons) cannot be exercised from a desk — they need a
real Termux install and a real player app. This command walks them one by one
on the device and prints PASS / FAIL / SKIP with the evidence, so a report can
be pasted back without guesswork.

Every check is isolated: one failing check never stops the others, and the
command always exits with a summary (exit code 1 only when something FAILed).
"""

from __future__ import annotations

import subprocess
import sys
import time

from .doctor import ERROR, FAIL, INFO, PASS, SKIP, WARN, _entry


def _out(text: str = "") -> None:
    from .doctor import _safe_print

    _safe_print(text)


def _need(platform_android) -> bool:
    try:
        return platform_android.is_android()
    except Exception:
        return False


# ── checks ───────────────────────────────────────────────────────────
def _check_environment(pa) -> list:
    out = []
    out.append(_entry("android", "platform", PASS if _need(pa) else WARN,
                      "Android detected" if _need(pa) else
                      "not an Android device (checks will be skipped)"))
    try:
        termux = pa.is_termux()
        proot = pa.is_proot()
        out.append(_entry("android", "userland", PASS,
                          ("Termux" if termux else "proot/other")))
        if proot:
            out.append(_entry(
                "android", "proot limitation", WARN,
                "Android's 'am' cannot start apps under proot",
                "run FreeFlix CLI directly in Termux for playback"))
    except Exception as exc:  # noqa: BLE001
        out.append(_entry("android", "userland", ERROR,
                          f"{type(exc).__name__}: {exc}"))
    return out


def _check_launcher(pa) -> list:
    out = []
    try:
        am = pa._am_binary()
        out.append(_entry("android", "am", PASS if am else FAIL, am or "missing",
                          None if am else "install Termux:API or run Termux "
                                           "itself"))
    except Exception as exc:  # noqa: BLE001
        out.append(_entry("android", "am", ERROR, str(exc)))
    try:
        import shutil
        to = shutil.which("termux-open")
        out.append(_entry("android", "termux-open", PASS if to else INFO,
                          to or "not installed (optional fallback)"))
    except Exception as exc:  # noqa: BLE001
        out.append(_entry("android", "termux-open", ERROR, str(exc)))
    return out


def _check_players(pa) -> list:
    out = []
    found = []
    for package, label in pa.ANDROID_PLAYER_PACKAGES:
        try:
            installed = _pm_installed(package)
        except Exception as exc:  # noqa: BLE001
            out.append(_entry("android", f"player {label}", WARN,
                              f"{type(exc).__name__}: {exc}"))
            continue
        if installed:
            found.append(label)
            out.append(_entry("android", f"player {label}", PASS, package))
        else:
            out.append(_entry("android", f"player {label}", INFO,
                              "not installed",
                              f"install {label} from F-Droid"))
    out.append(_entry("android", "playback target",
                      PASS if found else FAIL,
                      ", ".join(found) or "none",
                      None if found else "FreeFlix CLI needs mpv-android or VLC"))
    return out


def _pm_installed(package: str) -> bool:
    for binary in ("pm", "/system/bin/pm", "/system/xbin/pm"):
        try:
            res = subprocess.run([binary, "list", "packages", package],
                                 capture_output=True, text=True, timeout=8)
        except Exception:
            continue
        if package in (res.stdout or ""):
            return True
    return False


def _check_proxy(pa) -> list:
    """The local proxy is what carries headers to the external player."""
    out = []
    try:
        from .yacine_live_proxy import start_live_proxy

        proxy, url = start_live_proxy("http://127.0.0.1:9/none.m3u8", {})
        try:
            ok = url.startswith("http://127.0.0.1:")
            out.append(_entry("android", "proxy bind", PASS if ok else FAIL, url))
        finally:
            proxy.stop()
    except Exception as exc:  # noqa: BLE001
        out.append(_entry("android", "proxy bind", FAIL,
                          f"{type(exc).__name__}: {exc}",
                          "the external player could not read the stream"))
    return out


def _check_icons() -> list:
    out = []
    try:
        from .tracker import tracker as trk

        style = trk.get_icon_style()
        if style == "nerd":
            out.append(_entry(
                "android", "icon style", WARN,
                "nerd (Termux usually draws these as boxes)",
                "Settings → Icon Style → emoji unless you installed a Nerd Font"))
        else:
            out.append(_entry("android", "icon style", PASS, style))
    except Exception as exc:  # noqa: BLE001
        out.append(_entry("android", "icon style", ERROR, str(exc)))
    return out


def _check_hls_quality() -> list:
    """Prove the chosen quality maps to its own media playlist.

    Served over a throwaway local HTTP server (exactly how the real proxy
    presents it to the player), so this verifies the hand-off contract:
    a master KEY lists the variants, and each variant URI loads as a media
    playlist — what mpv-android receives instead of the master.
    """
    out = []
    server = None
    try:
        import threading
        from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer

        master = (
            "#EXTM3U\n"
            "#EXT-X-STREAM-INF:BANDWIDTH=800000,RESOLUTION=640x360\n"
            "low/index.m3u8\n"
            "#EXT-X-STREAM-INF:BANDWIDTH=4000000,RESOLUTION=1920x1080\n"
            "high/index.m3u8\n"
        )
        media = "#EXTM3U\n#EXT-X-TARGETDURATION:6\n#EXTINF:6,\nseg1.ts\n"
        bodies = {"/master.m3u8": master,
                  "/low/index.m3u8": media,
                  "/high/index.m3u8": media}

        class Handler(BaseHTTPRequestHandler):
            protocol_version = "HTTP/1.1"

            def log_message(self, *a):
                pass

            def do_HEAD(self):  # noqa: N802 - http.server API
                self.do_GET(head_only=True)

            def do_GET(self, head_only=False):  # noqa: N802
                body = bodies.get(self.path.split("?")[0], "")
                data = body.encode("utf-8")
                self.send_response(200 if data else 404)
                self.send_header("Content-Type", "application/vnd.apple.mpegurl")
                self.send_header("Content-Length", str(len(data)))
                self.send_header("Connection", "close")
                self.end_headers()
                if not head_only:
                    self.wfile.write(data)

        server = ThreadingHTTPServer(("127.0.0.1", 0), Handler)
        server.daemon_threads = True
        threading.Thread(target=server.serve_forever, daemon=True).start()
        base = f"http://127.0.0.1:{server.server_address[1]}"

        from .player_manager import _probe_stream

        probe = _probe_stream(f"{base}/master.m3u8", {})
        variants = probe.get("variants") or []
        labels = [v.get("label") for v in variants]
        ok = "360p" in labels and "1080p" in labels
        out.append(_entry("android", "quality list", PASS if ok else FAIL,
                          ", ".join(str(x) for x in labels) or "none"))
        chosen = next((v for v in variants if v.get("label") == "360p"), None)
        picked = ""
        if chosen:
            # The chosen URI must itself be a playable MEDIA playlist.
            import urllib.request
            try:
                with urllib.request.urlopen(chosen["uri"], timeout=5) as resp:
                    body = resp.read().decode("utf-8", "replace")
                picked = "media playlist" if "#EXTINF" in body else "master"
            except Exception as exc:  # noqa: BLE001
                picked = f"unreadable: {exc}"
        out.append(_entry(
            "android", "chosen variant",
            PASS if chosen and picked == "media playlist" else FAIL,
            f"{chosen['label']} -> {picked}" if chosen else "not found",
            None if chosen else "the player would fall back to the master"))
    except Exception as exc:  # noqa: BLE001
        out.append(_entry("android", "quality list", ERROR,
                          f"{type(exc).__name__}: {exc}"))
    finally:
        if server is not None:
            try:
                server.shutdown()
                server.server_close()
            except Exception:
                pass
    return out


def _decode_resolution(url: str, headers: dict, seconds: float = 6.0):
    """(width, height) actually decoded from *url* by ffmpeg, or None.

    This is the only way to answer "did the player really get 360p?": asking
    the CDN politely what it intends proves nothing, so we decode a few
    seconds and read the real frame size.
    """
    try:
        from .player_manager import _resolve_tool

        ffmpeg = _resolve_tool("ffmpeg")
        if not ffmpeg:
            return None
        from .player_manager import _probe_stream

        probe = _probe_stream(url, headers)
        if probe.get("variants"):
            # A master: play its highest variant so the size is comparable.
            variants = sorted(probe["variants"],
                              key=lambda v: v.get("bandwidth") or 0)
            url = variants[-1]["uri"]
        parts = ["ffmpeg", "-hide_banner", "-nostdin", "-loglevel", "info"]
        if headers:
            parts += ["-headers", "".join(f"{k}: {v}\r\n"
                                          for k, v in headers.items())]
        parts += ["-allowed_segment_extensions", "ALL",
                  "-extension_picky", "0", "-i", url,
                  "-frames:v", "25", "-f", "null", "-"]
        res = subprocess.run(parts, capture_output=True, text=True,
                             timeout=seconds + 25, encoding="utf-8",
                             errors="replace")
        # ffmpeg reports the decoded size on stderr; -loglevel info guarantees
        # the Stream line is present (error would hide it).
        import re as _re

        size = _re.search(r"(\d{2,5})x(\d{2,5})",
                          res.stdout + "\n" + res.stderr)
        return (int(size.group(1)), int(size.group(2))) if size else None
    except Exception:
        return None


def _find_multi_variant(hard_queries=("frieren", "one piece", "naruto"),
                        budget: float = 90.0):
    """Search a few real series until a master with 2+ variants is found.

    A single query is not enough: at a given moment most players expose one
    rendition (the probe then had nothing to compare and skipped). This walks
    series → season → languages → players until it finds a genuine
    multi-quality master, within a bounded budget.
    """
    from .handlers import playback
    from .player_manager import _probe_stream
    from .scraping import anime_sama, player as player_extractor

    deadline = time.monotonic() + budget
    anime_sama.get_website_url()
    headers = {"Referer": anime_sama.website_origin}
    for query in hard_queries:
        if time.monotonic() > deadline:
            break
        try:
            hits = anime_sama.search(query)[:2]
        except Exception:
            continue
        for hit in hits:
            if time.monotonic() > deadline:
                break
            try:
                series = anime_sama.get_series(hit.url)
            except Exception:
                continue
            for access in (series.seasons or [])[:1]:
                if time.monotonic() > deadline:
                    break
                try:
                    season = anime_sama.get_season(access.url)
                except Exception:
                    continue
                for lane in list(season.episodes)[:2]:
                    episodes = season.episodes.get(lane) or []
                    if not episodes:
                        continue
                    try:
                        players, _n = playback._resolve_slots(
                            list(episodes[0].players), headers)
                    except Exception:
                        continue
                    for cand in players:
                        if time.monotonic() > deadline:
                            break
                        url = cand.url
                        if ".m3u8" not in url:
                            try:
                                url = player_extractor.get_hls_link(
                                    url, headers) or ""
                            except Exception:
                                continue
                        if ".m3u8" not in url:
                            continue
                        probe = _probe_stream(url, headers)
                        variants = probe.get("variants") or []
                        if len(variants) > 1:
                            return (f"{series.title} · {access.title} · {lane}",
                                    headers, variants)
    return None


def _check_quality_really_applies() -> list:
    """Prove the CHOSEN variant is what the player receives (real stream).

    Reproduces an Android hand-off: take a real multi-quality master, pick the
    SMALLEST variant (like choosing 360p), decode it, then decode the master's
    BEST variant. PASS only when the small one really decodes smaller — that
    is the only evidence that the choice is honoured rather than ignored.
    """
    out = []
    try:
        found = _find_multi_variant()
        if not found:
            return [_entry("android", "quality proof", SKIP,
                           "no multi-quality stream reachable right now")]
        where, headers, variants = found
        small = min(variants, key=lambda v: v.get("bandwidth") or 0)
        best = max(variants, key=lambda v: v.get("bandwidth") or 0)
        if small["label"] == best["label"]:
            return [_entry("android", "quality proof", SKIP,
                           f"{where}: only one rendition right now")]
        small_size = _decode_resolution(small["uri"], headers)
        best_size = _decode_resolution(best["uri"], headers)
        detail = (f"{where} | choisi {small['label']} -> "
                  + (f"{small_size[0]}x{small_size[1]}" if small_size else "?")
                  + f" | meilleur {best['label']} -> "
                  + (f"{best_size[0]}x{best_size[1]}" if best_size else "?"))
        honoured = bool(small_size and best_size
                        and small_size[1] < best_size[1])
        out.append(_entry(
            "android", "quality proof", PASS if honoured else WARN, detail,
            None if honoured else
            "the CDN may serve the same rendition for both variants"))
        out.append(_entry("android", "variant url sent", INFO,
                          small["uri"][:64],
                          "exactly what mpv-android receives for that choice"))
    except Exception as exc:  # noqa: BLE001
        out.append(_entry("android", "quality proof", ERROR,
                          f"{type(exc).__name__}: {exc}"))
    return out


def _check_match() -> list:
    """Catalogue + stream URLs, over the scheme fallback (HTTPS → HTTP)."""
    out = []
    try:
        from .scraping import yacine_match as ym

        events, cached = ym.fetch_events()
        out.append(_entry("android", "match catalogue",
                          PASS if events else WARN,
                          f"{len(events)} fixtures"
                          + (" (cached)" if cached else "")
                          + f" | scheme {ym._SCHEME or '-'}"))
        if not events:
            return out
        now = int(time.time())
        live = [e for e in events if e.start <= now <= e.end]
        target = (live or events)[0]
        streams = ym.fetch_streams(target.id)
        names = [s.get("name") for s in streams]
        out.append(_entry("android", "match streams",
                          PASS if streams else FAIL,
                          f"{target.home} vs {target.away}: "
                          + (", ".join(str(n) for n in names) or "none"),
                          None if streams else
                          "the provider refuses the stream for this network"))
    except Exception as exc:  # noqa: BLE001
        out.append(_entry("android", "match catalogue", WARN,
                          f"{type(exc).__name__}: {exc}"))
    return out


def _check_playback_call(pa) -> list:
    """Ask the launcher WITHOUT opening a player (dry run of the intent)."""
    out = []
    try:
        from .player_manager import _is_android_playback

        on = _is_android_playback()
        out.append(_entry("android", "playback routing", PASS if on else FAIL,
                          "external Android player" if on else "desktop path",
                          None if on else "Match/Anime playback would try a "
                                           "desktop mpv binary"))
    except Exception as exc:  # noqa: BLE001
        out.append(_entry("android", "playback routing", ERROR, str(exc)))
    try:
        awake = pa.keep_awake(True)
        pa.keep_awake(False)
        out.append(_entry("android", "wake lock", PASS if awake else INFO,
                          "termux-wake-lock" if awake else
                          "Termux:API not installed (screen may sleep)"))
    except Exception as exc:  # noqa: BLE001
        out.append(_entry("android", "wake lock", WARN, str(exc)))
    return out


def _check_open_intent(pa, timeout: float = 0.0) -> list:
    """Optional (--open): hand a REAL live match to the player.

    The old version launched a placeholder playlist that serves nothing, so a
    PASS only proved the intent worked. This one starts the header-injecting
    proxy on an actual fixture stream, so what opens is what a user watches.
    """
    if timeout <= 0:
        return [_entry("android", "open player", SKIP,
                       "not requested (re-run with --open to test the launch)")]
    try:
        from .scraping import yacine_match as ym
        from .yacine_live_proxy import start_live_proxy

        events, _cached = ym.fetch_events()
        now = int(__import__("time").time())
        live = [e for e in events if e.start <= now <= e.end]
        if not (live or events):
            return [_entry("android", "open player", SKIP,
                           "no fixture available to open")]
        event = (live or events)[0]
        streams = ym.fetch_streams(event.id)
        if not streams:
            return [_entry("android", "open player", SKIP,
                           "no stream URL for that fixture")]
        chosen = streams[0]
        proxy, url = start_live_proxy(chosen["url"], chosen.get("headers") or {})
        try:
            ok, label, diag = pa.launch_player(
                url, title=f"{event.home} vs {event.away}")
        finally:
            time.sleep(timeout)   # let the player pull a few segments
            proxy.stop()
        detail = (f"{label} | {chosen.get('name')} | "
                  f"{event.home} vs {event.away}")
        return [_entry("android", "open player", PASS if ok else FAIL,
                       detail,
                       None if ok else "the player did not accept the intent; "
                                       "check mpv-android and cleartext HTTP")]
    except Exception as exc:  # noqa: BLE001
        return [_entry("android", "open player", ERROR,
                       f"{type(exc).__name__}: {exc}")]


def _check_display() -> list:
    """Terminal geometry/encoding: wrong size or UTF-8 breaks the TUI."""
    out = []
    try:
        import shutil
        cols, lines = shutil.get_terminal_size((0, 0))
        ok = cols >= 60 and lines >= 20
        out.append(_entry("android", "terminal size", PASS if ok else WARN,
                          f"{cols}x{lines}",
                          None if ok else "rotate to landscape / enlarge the "
                                          "font for posters and menus"))
        enc = (sys.stdout.encoding or "").lower()
        out.append(_entry("android", "stdout encoding",
                          PASS if "utf" in enc else WARN, enc or "unknown",
                          None if "utf" in enc else "set LANG=C.UTF-8"))
    except Exception as exc:  # noqa: BLE001
        out.append(_entry("android", "terminal size", ERROR, str(exc)))
    return out


def _check_decoder() -> list:
    """The proxy serves TS; the player needs a working decoder path."""
    out = []
    try:
        from .player_manager import _resolve_tool
        for tool in ("ffmpeg", "ffprobe"):
            path = _resolve_tool(tool)
            version = ""
            if path:
                try:
                    res = subprocess.run([path, "-version"], capture_output=True,
                                         text=True, timeout=8,
                                         encoding="utf-8", errors="replace")
                    version = (res.stdout or "").splitlines()[0][:40]
                except Exception:
                    version = "installed"
            out.append(_entry("android", tool, PASS if path else WARN,
                              version or "not found",
                              None if path else "pkg install ffmpeg"))
    except Exception as exc:  # noqa: BLE001
        out.append(_entry("android", "decoder", ERROR, str(exc)))
    return out


def _check_storage() -> list:
    out = []
    try:
        import shutil
        from .player_manager import DOWNLOAD_DIR
        free_mb = 0
        try:
            free_mb = shutil.disk_usage(DOWNLOAD_DIR).free // (1024 * 1024)
        except OSError:
            import os
            free_mb = shutil.disk_usage(os.path.expanduser("~")).free // (1024 * 1024)
        out.append(_entry("android", "free space", PASS if free_mb > 300 else WARN,
                          f"{free_mb} MB",
                          None if free_mb > 300 else "free some storage before "
                                                    "downloading"))
        writable = True
        try:
            import tempfile
            with tempfile.NamedTemporaryFile(dir=".", delete=True):
                pass
        except Exception:
            writable = False
        out.append(_entry("android", "cwd writable", PASS if writable else WARN,
                          "yes" if writable else "no (downloads go elsewhere)"))
    except Exception as exc:  # noqa: BLE001
        out.append(_entry("android", "storage", ERROR, str(exc)))
    return out


def _check_network() -> list:
    """DNS/TLS to the hosts the app actually uses."""
    out = []
    try:
        import socket
        for host in ("def33.ycnapi.com", "anime-sama.to", "pypi.org"):
            try:
                socket.getaddrinfo(host, 443, proto=socket.IPPROTO_TCP)
                out.append(_entry("android", f"dns {host}", PASS, "resolves"))
            except Exception as exc:  # noqa: BLE001
                out.append(_entry("android", f"dns {host}", WARN,
                                  f"{type(exc).__name__}: {exc}"))
    except Exception as exc:  # noqa: BLE001
        out.append(_entry("android", "network", ERROR, str(exc)))
    return out


def _check_intent_permissions(pa) -> list:
    """Can this shell actually START an activity? (dry run, no app opened)"""
    out = []
    am = None
    try:
        am = pa._am_binary()
    except Exception:
        am = None
    if not am:
        return [_entry("android", "intent dry-run", SKIP, "no am binary")]
    try:
        res = subprocess.run(
            [am, "start", "-a", "android.intent.action.MAIN",
             "-c", "android.intent.category.HOME"],
            capture_output=True, text=True, timeout=10,
            encoding="utf-8", errors="replace")
        text = (res.stdout or "") + (res.stderr or "")
        denied = ("permission denial" in text.lower()
                  or "not allowed" in text.lower()
                  or "cannot link executable" in text.lower())
        out.append(_entry("android", "intent dry-run",
                          FAIL if denied else PASS,
                          (text.strip().splitlines() or ["ok"])[0][:70],
                          None if not denied else
                          "Termux:API is required, or run without proot"))
    except Exception as exc:  # noqa: BLE001
        out.append(_entry("android", "intent dry-run", WARN, str(exc)))
    return out


def _check_config() -> list:
    out = []
    try:
        from .tracker import tracker as trk
        player = trk.get_match_player() or trk.get_player() or "(default)"
        out.append(_entry("android", "configured player", INFO, str(player),
                          "Match prefers the external Android player whatever "
                          "this says"))
        out.append(_entry("android", "icon style", INFO,
                          str(trk.get_icon_style())))
        out.append(_entry("android", "poster mode", INFO,
                          str(trk.get_poster_mode())))
    except Exception as exc:  # noqa: BLE001
        out.append(_entry("android", "config", ERROR, str(exc)))
    return out


# ── entry point ──────────────────────────────────────────────────────
def run_android_test(open_player: bool = False) -> int:
    """Print the Android self-test and return an exit code."""
    from . import platform_android as pa

    started = time.monotonic()
    entries: list = []
    for fn, args in (
        (_check_environment, (pa,)),
        (_check_launcher, (pa,)),
        (_check_intent_permissions, (pa,)),
        (_check_players, (pa,)),
        (_check_proxy, (pa,)),
        (_check_display, ()),
        (_check_decoder, ()),
        (_check_storage, ()),
        (_check_network, ()),
        (_check_config, ()),
        (_check_icons, ()),
        (_check_hls_quality, ()),
        (_check_quality_really_applies, ()),
        (_check_match, ()),
        (_check_playback_call, (pa,)),
        (_check_open_intent, (pa, 6.0 if open_player else 0.0)),
    ):
        try:
            entries.extend(fn(*args) or [])
        except Exception as exc:  # noqa: BLE001 - never lose the report
            entries.append(_entry("android", fn.__name__, ERROR,
                                  f"{type(exc).__name__}: {exc}"))

    counts: dict = {}
    for entry in entries:
        counts[entry["status"]] = counts.get(entry["status"], 0) + 1
    elapsed = time.monotonic() - started

    width = 78
    _out("=" * width)
    _out(" " * 12 + "FreeFlix CLI - ANDROID SELF-TEST")
    _out("=" * width)
    try:
        import platform as _pl
        _out(f"Device     : {_pl.platform()} {_pl.machine()}")
    except Exception:
        pass
    _out(f"Python     : {sys.version.split()[0]}")
    _out(f"Summary    : {counts.get(PASS, 0)} PASS / {counts.get(WARN, 0)} WARN"
         f" / {counts.get(FAIL, 0)} FAIL / {counts.get(SKIP, 0)} SKIP"
         f"  ({elapsed:.1f} s)")
    _out("-" * width)
    for entry in entries:
        _out(f"  {entry['status']:<5} {entry['label'][:28]:<28} "
             f"{entry['detail']}")
        action = entry.get("action") or ""
        if action and action != "None":
            _out(f"        -> {action}")
    _out("=" * width)
    if counts.get(FAIL, 0):
        _out("Some checks FAILED: copy this whole output when reporting.")
        return 1
    _out("Everything that can be verified on this device passed.")
    return 0


def write_report(path: str | None = None) -> str:
    """Same content as a file (for --report style sharing)."""
    import io
    from contextlib import redirect_stdout

    buf = io.StringIO()
    with redirect_stdout(buf):
        run_android_test()
    text = buf.getvalue()
    if path:
        try:
            with open(path, "w", encoding="utf-8") as fh:
                fh.write(text)
        except OSError:
            pass
    return text


__all__ = ["run_android_test", "write_report"]
