from .cli_utils import (
    clear_screen,
    select_from_list,
    print_header,
    print_success,
    print_error,
    print_info,
    print_warning,
    get_user_input,
    pause,
    ask_yes_no,
    toast,
    crumb_reset,
    crumb_push,
    console,
    leave_alt_screen,
    restore_terminal,
)
from .i18n import t
from .icons import icon
from .update_checker import prompt_and_update, report_last_update
from . import logsetup, setup_assistant
from .tracker import tracker
from .providers_registry import registry
from .languages import get_language_display, get_all_languages
# Heavy modules (handlers, player_manager, scrapers) are imported lazily at
# their first use — startup only pays for what the home screen actually needs.
from . import history_ui
# NB: proxy is imported lazily (on first playback) so Flask stays out of
# FreeFlix startup — see player_manager.play_video / _stop_proxy_if_running.
import logging
import os
import re
import sys
import time
import traceback


def _stop_proxy_if_running():
    """Shut the proxy down at exit — but only if it was ever started.

    proxy is imported lazily on first playback, so if it's not already in
    sys.modules nothing played this session and there's nothing to stop
    (and no reason to import the proxy just to exit)."""
    mod = sys.modules.get(__package__ + ".proxy")
    if mod is not None:
        try:
            mod.stop_proxy_server()
        except Exception:
            pass


def _clean_exit(code: int = 0):
    """Leave the terminal exactly as we found it, then exit.

    Terminal restoration is centralised in ``cli_utils.restore_terminal()``:
    mouse/focus reports OFF, drop the reports already queued in the tty, leave
    the ALTERNATE SCREEN EXACTLY ONCE, show the cursor, flush. Rich's
    ``set_alt_screen()`` writes ``?1049l`` on every call, and the extra ones
    made Konsole redraw the home-menu echo line below the shell prompt (the
    exit artifact users reported). Then raise SystemExit so normal cleanup
    (proxy, logs) still runs.
    """
    try:
        restore_terminal()
    except Exception:
        pass
    _stop_proxy_if_running()
    raise SystemExit(code)



def _source_error_panel(source_name: str, exc: Exception) -> None:
    """Show a clean, friendly panel when a source handler fails (unreachable
    host, TLS/DNS reset, timeout…) instead of dumping a traceback and crashing.
    """
    from rich.panel import Panel
    from rich.text import Text
    from .themes import color

    try:
        logsetup._logger.error("Source '%s' failed", source_name, exc_info=exc)
    except Exception:
        pass

    msg = str(exc) or exc.__class__.__name__
    low = (msg + " " + exc.__class__.__name__).lower()
    network = any(k in low for k in (
        "connection reset", "reset by peer", "recv failure", "connection", "timed out",
        "timeout", "resolve", "getaddrinfo", "dns", "ssl", "curlerror", "(56)", "(35)",
        "(28)", "(7)", "(6)", "connect", "unreachable", "refused",
    ))

    body = Text()
    if network:
        body.append(f"  {icon('offline')} ", style=color("warning"))
        body.append(f"{source_name} : {t('source unreachable')}\n\n",
                    style=f"bold {color('warning')}")
        body.append(f"  {t('The site is down or your network/ISP is blocking it. Try again later, or another source.')}\n",
                    style=color("dim"))
        body.append(f"  {t('Tip: a VPN or the Cloudflare settings can help.')}",
                    style=color("dim"))
    else:
        body.append(f"  {icon('exit')} {t('Something went wrong with this source.')}\n\n",
                    style=f"bold {color('error')}")
        body.append(f"  {msg[:300]}", style=color("dim"))

    console.print(Panel(body, border_style=color("warning" if network else "error"),
                        title=f"[{color('header')}]{source_name}[/]", title_align="left"))
    pause()


def _handle_partial_download(it):
    """Resume or delete an interrupted download from .temp/."""
    import shutil as _sh
    from .player_manager import resume_download

    from .fdm import find_fdm, open_in_fdm

    # "Open with FDM" only when FDM is installed and the stream URL was saved.
    stream_url = (it.get("meta") or {}).get("stream_url") or ""
    with_fdm = bool(stream_url) and bool(find_fdm())
    actions = ["resume"] + (["fdm"] if with_fdm else []) + ["delete"]
    labels = {"resume": t("Resume download"),
              "fdm": f"{icon('download')} {t('Open with FDM')}",
              "delete": t("Delete partial")}
    pick = select_from_list(
        [labels[a] for a in actions] + [t("← Back")],
        f"{it['title']} — {t('interrupted')}",
    )
    act = {"resume": 0, "fdm": 2, "delete": 1}.get(
        actions[pick] if 0 <= pick < len(actions) else "", -1)
    if act == 2:
        # FDM gets the URL only (no Referer/cookies): hosts that insist on
        # them will refuse it there, and "Resume download" stays the way.
        if open_in_fdm(stream_url):
            print_success(t("Sent to Free Download Manager."))
            print_info(t("FDM does not receive the HTTP headers: if it "
                         "fails there, use Resume download."))
        else:
            print_warning(t("Could not start Free Download Manager."))
        pause()
    elif act == 0:
        clear_screen()
        if resume_download(it["meta"]):
            print_success(t("Download completed."))
        else:
            print_warning(
                t("Could not resume — the stream link may have expired; "
                  "re-download it from the source.")
            )
        pause()
    elif act == 1:
        _sh.rmtree(it["dir"], ignore_errors=True)
        print_success(t("Partial deleted."))
        pause()


def _downloads_summary(files, interrupted, DOWNLOAD_DIR):
    """Top panel for the downloads manager: disk space + totals."""
    import shutil
    from rich.panel import Panel
    from rich.text import Text
    from .themes import color

    total_mb = sum(s for _, _, s in files)
    free_gb = None
    try:
        du = shutil.disk_usage(DOWNLOAD_DIR if os.path.isdir(DOWNLOAD_DIR)
                               else os.path.expanduser("~"))
        free_gb = du.free / (1024 ** 3)
    except Exception:
        pass

    body = Text()
    body.append(f"  {icon('folder')} {t('Downloads')}: ", style=color("dim"))
    body.append(f"{len(files)}", style=f"bold {color('info')}")
    body.append(f"    {t('Total size')}: ", style=color("dim"))
    body.append(f"{total_mb/1024:.1f} GB" if total_mb >= 1024 else f"{total_mb:.0f} MB",
                style=f"bold {color('success')}")
    if interrupted:
        body.append(f"    {icon('download')} {t('interrupted')}: ", style=color("dim"))
        body.append(f"{len(interrupted)}", style=f"bold {color('warning')}")
    if free_gb is not None:
        body.append(f"\n  {t('Disk')}: ", style=color("dim"))
        body.append(f"{free_gb:.0f} GB {t('free')}", style=f"bold {color('accent')}")
    return Panel(body, border_style=color("border"),
                 title=f"[{color('header')}]{t('Downloads manager')}[/]", title_align="left")


def _remove_companions(video: str) -> None:
    """The subtitles of a deleted video go with it, and so does its folder
    once it is empty."""
    from .player_manager import DOWNLOAD_DIR

    folder, stem = os.path.dirname(video), os.path.splitext(video)[0]
    try:
        for name in os.listdir(folder):
            beside = os.path.join(folder, name)
            if beside.startswith(stem + ".") and name.lower().endswith(
                    (".srt", ".vtt", ".ass")):
                os.remove(beside)
        root = os.path.realpath(DOWNLOAD_DIR)
        while os.path.realpath(folder).startswith(root + os.sep):
            os.rmdir(folder)  # refuses one that still holds something
            folder = os.path.dirname(folder)
    except OSError:
        pass


def _browse_local_downloads():
    """Downloads manager: completed files (play/delete), interrupted downloads
    (resume/delete), and a disk-space summary."""
    import shutil
    import subprocess

    from .player_manager import DOWNLOAD_DIR, list_interrupted_downloads

    video_exts = {".mp4", ".mkv", ".webm", ".avi", ".mov", ".m4v", ".ts"}

    while True:
        clear_screen()
        files = []
        if os.path.isdir(DOWNLOAD_DIR):
            for root, dirs, names in os.walk(DOWNLOAD_DIR):
                dirs[:] = [d for d in dirs if d != ".temp"]
                for n in names:
                    if os.path.splitext(n)[1].lower() in video_exts:
                        full = os.path.join(root, n)
                        rel = os.path.relpath(full, DOWNLOAD_DIR)
                        try:
                            size_mb = os.path.getsize(full) / (1024 * 1024)
                        except OSError:
                            size_mb = 0
                        files.append((rel, full, size_mb))
        # "Episode 2" before "Episode 10".
        files.sort(key=lambda x: [
            int(part) if part.isdigit() else part
            for part in re.split(r"(\d+)", x[0].lower())
        ])
        interrupted = list_interrupted_downloads()

        if not files and not interrupted:
            print_header(f"{icon('folder')} {t('My Downloads')}")
            print_info(f"{t('No downloads yet')} ({DOWNLOAD_DIR}).")
            print_info(t('Use the "download" option from a video to start.'))
            pause()
            return

        entries, labels, group_headers = [], [], {}
        for rel, full, size in files:
            entries.append(("file", full))
            labels.append(f"{rel}  ({size:.1f} MB)")
        if interrupted:
            group_headers[len(labels)] = t("Interrupted downloads")
            for it in interrupted:
                entries.append(("partial", it))
                pct = (f"{it['percent']}%" if it["percent"] is not None
                       else f"{it['size_mb']:.0f} MB")
                labels.append(f"{icon('download')} {it['title']} — "
                              f"{t('interrupted')} ({pct})")
        labels.append(t("← Back"))

        choice = select_from_list(labels, t("Select a file to play:"),
                                  group_headers=group_headers,
                                  top=_downloads_summary(files, interrupted, DOWNLOAD_DIR))
        if choice >= len(entries):
            return
        kind, payload = entries[choice]
        if kind == "partial":
            _handle_partial_download(payload)
            continue

        # Completed file : Play / Delete.
        act = select_from_list(
            [t("Play"), t("Delete"), t("← Back")],
            f"{os.path.basename(payload)}",
        )
        if act == 1:
            try:
                os.remove(payload)
                _remove_companions(payload)
                toast(t("Deleted."))
            except OSError as e:
                print_error(f"{e}")
                pause()
            continue
        if act != 0:
            continue

        # Android : no local mpv/vlc binary — hand the local FILE to the
        # external Android player (mpv-android) via a file:// intent.
        from . import platform_android
        if platform_android.is_android():
            import urllib.parse as _up
            file_uri = "file://" + _up.quote(os.path.abspath(payload))
            ok, label, diag = platform_android.launch_player(file_uri,
                                                             title=os.path.basename(payload))
            if ok:
                toast(f"{t('Playing in')} {label}")
            else:
                print_error(t("Could not launch the Android player."))
                if diag:
                    console.print(f"[dim]{diag[:300]}[/dim]")
                console.print(f"[dim]{platform_android.diagnose()}[/dim]")
                pause()
            continue

        preferred = tracker.get_player() or "mpv"
        from .player_manager import (
            get_mpv_path, get_vlc_path, _install_hint, _no_console_window,
        )
        player_bin = None
        for cand in [preferred, "mpv", "vlc"]:
            if cand in ("download", "browser", "manual", "android"):
                continue
            if cand == "mpv":
                b = get_mpv_path()
            elif cand == "vlc":
                b = get_vlc_path()
            else:
                b = shutil.which(cand)
            if b:
                player_bin = b
                break
        if not player_bin:
            print_error(t("No local player found (tried mpv, vlc).")
                        + f" {t('Install it with:')} {_install_hint('mpv')}")
            pause()
            continue
        try:
            subprocess.run([player_bin, payload], check=False,
                           **_no_console_window())
        except KeyboardInterrupt:
            pass


def _show_stats():
    """Render the viewing-stats dashboard."""
    from rich.panel import Panel
    from rich.text import Text
    from .themes import color

    clear_screen()
    print_header(f"{icon('stats')} {t('My Stats')}")
    stats = tracker.get_stats()

    if stats["total"] == 0:
        print_info(t("No viewing history yet — watch something first!"))
        pause()
        return

    body = Text()
    body.append(f"\n  {t('Total watched')} : ", style="white")
    body.append(f"{stats['total']}\n", style=f"bold {color('success')}")
    body.append(f"  {t('Today')} : ", style="white")
    body.append(f"{stats['today']}", style=f"bold {color('accent')}")
    body.append(f"   {t('This week')} : ", style="white")
    body.append(f"{stats['this_week']}", style=f"bold {color('accent')}")
    body.append(f"   {t('This month')} : ", style="white")
    body.append(f"{stats['this_month']}\n", style=f"bold {color('accent')}")
    body.append(f"  {icon('fire')} {t('Day streak')} : ", style="white")
    body.append(f"{stats['streak']}\n\n", style=f"bold {color('warning')}")

    def _top(d, n=5):
        return sorted(d.items(), key=lambda kv: kv[1], reverse=True)[:n]

    if stats["by_provider"]:
        body.append(f"  {t('By source')} :\n", style=f"bold {color('info')}")
        for name, cnt in _top(stats["by_provider"]):
            body.append(f"    {name:20s} {cnt}\n", style="white")
        body.append("\n")

    if stats["by_genre"]:
        body.append(f"  {t('Favorite genres')} :\n", style=f"bold {color('info')}")
        for name, cnt in _top(stats["by_genre"]):
            body.append(f"    {name:20s} {cnt}\n", style="white")
        body.append("\n")

    if stats["top_series"]:
        body.append(f"  {t('Most watched')} :\n", style=f"bold {color('info')}")
        for name, cnt in _top(stats["top_series"]):
            body.append(f"    {name:30s} {cnt}\n", style="white")

    console.print(
        Panel(body, border_style=color("border"), expand=False,
              title=f"[{color('header')}]{t('Viewing statistics')}[/]")
    )
    pause()


def _progress_bar_text(pct: int, width: int = 14):
    """Home-dashboard progress bar — delegates to the house ``▰▱`` style
    (progress.bar) so every bar in the app looks identical."""
    from .progress import bar as _house_bar
    from .themes import color
    pct = max(0, min(100, int(pct)))
    t = _house_bar(pct / 100, width)
    t.append(f" {pct}%", style=color("info"))
    return t


class _LiveStatsLine:
    """First dashboard line, rebuilt on EVERY repaint: greeting + a LIVE
    clock (HH:MM ticks while the menu idles) + cached counters. Numbers are
    frozen at build (they can't change mid-menu) — only the clock moves."""

    def __init__(self, stats, in_progress, new_count, streak_pop):
        self._stats = stats
        self._in_progress = in_progress
        self._new = new_count
        self._pop = streak_pop

    def __rich_console__(self, console, options):
        from datetime import datetime, timedelta, date as _date
        from rich.console import Group
        from rich.text import Text
        from .themes import color as _color

        stats = self._stats
        now = datetime.now()
        hour = now.hour
        greet = (t("Good night") if hour < 6 else t("Good morning") if hour < 12
                 else t("Good afternoon") if hour < 18 else t("Good evening"))
        width = options.max_width or console.size.width
        narrow = width < 72
        wide = width >= 108
        muted = _color("muted")

        # Keep the line inside the panel at 80×24: compact labels below the
        # wide layout, and the sparkline moves to its own row when space is
        # tight. This avoids the ugly mid-word wrap the old single line had.
        week_label = t("This week").upper() if wide else t("7d").upper()
        streak_label = t("Streak").upper() if wide else t("Days").upper()
        line = Text()
        line.append(f"  {greet} · {now.strftime('%H:%M')}",
                    style=f"bold {_color('accent')}")
        line.append(f"    {week_label} ", style=muted)
        line.append(f"{stats['this_week']}", style=f"bold {_color('text')}")
        if not narrow or width >= 48:
            line.append(f"    {streak_label} ", style=muted)
            _flame = ("bold bright_white" if self._pop
                      else f"bold {_color('warning')}")
            line.append(f"{stats['streak']}", style=_flame)
        if not narrow or width >= 62:
            line.append(f"    {t('In progress').upper()} ", style=muted)
            line.append(f"{self._in_progress}", style=f"bold {_color('success')}")

        # 7-day activity sparkline from the local watch log (no network).
        _spark = ""
        try:
            _today = _date.today()
            _counts = [
                stats["by_day"].get((_today - timedelta(days=i)).isoformat(), 0)
                for i in range(6, -1, -1)
            ]
            _mx = max(_counts) or 1
            _levels = "▁▂▃▄▅▆▇█"
            _spark = "".join(_levels[min(7, int(c / _mx * 7))] for c in _counts)
        except Exception:
            pass

        rows = [line]
        if _spark and narrow:
            spark = Text("  ")
            spark.append(f"{t('Week activity').upper()} ", style=muted)
            spark.append(_spark, style=_color("accent"))
            rows.append(spark)
        elif _spark:
            line.append("    ", style=muted)
            if wide:
                line.append(f"{t('Week activity').upper()} ", style=muted)
            line.append(_spark, style=_color("accent"))

        if self._new:
            new = Text("  ")
            new.append(f"{t('New releases').upper()} ", style=muted)
            new.append(f"{self._new}", style=f"bold {_color('accent')}")
            rows.append(new)

        yield from Group(*rows).__rich_console__(console, options)


def _home_dashboard():
    """The 2.0 home panel: Cinema Noir, editorial, poster-first and local.

    A wordmark, a live stats line, Continue-watching with real progress and
    the newest releases — all from local data, framed by the rounded
    NeonPanel border and its travelling amber light.
    """
    from rich import box
    from rich.console import Group
    from rich.table import Table
    from rich.text import Text
    from .themes import color
    from . import ui

    stats = tracker.get_stats()
    history = tracker.get_history()
    in_progress = len(tracker.data.get("episode_positions", {}))
    from . import recent
    _new = recent.get_items()

    # Fresh streak record → the number pops bright for this home visit.
    try:
        _last = int(tracker.data.get("ui_last_streak") or 0)
    except Exception:
        _last = 0
    streak_pop = stats["streak"] > _last
    if stats["streak"] != _last:
        # Persist only on change: the dashboard is rebuilt on every menu loop,
        # and a full fsync write per repaint is pointless disk I/O.
        try:
            tracker.data["ui_last_streak"] = stats["streak"]
            tracker._save_data()
        except Exception:
            pass

    topline = _LiveStatsLine(stats, in_progress, len(_new), streak_pop)
    parts = [topline]

    if history:
        from .player_manager import episode_progress
        parts += [Text(""), ui.section(t("Continue watching"),
                                       f"{len(history)}")]

        # A borderless grid so title, meta and bar line up in clean columns.
        grid = Table.grid(padding=(0, 2), expand=False)
        grid.add_column(no_wrap=True, overflow="ellipsis", max_width=30)
        grid.add_column(no_wrap=True, overflow="ellipsis", max_width=22)
        grid.add_column(no_wrap=True, justify="left")
        for e in history[:4]:
            s_ = e.get("series_title", "?")
            se = e.get("season_title", "") or ""
            ep = e.get("episode_title", "") or ""
            title_cell = Text(f"   {s_}", style=color("text"))
            meta = " · ".join(x for x in (se, ep) if x)
            meta_cell = Text(meta, style=color("muted"))
            pos, dur = episode_progress(s_, se, ep)
            if pos and dur and dur > 0:
                bar_cell = _progress_bar_text(int(pos / dur * 100), width=12)
            elif pos and pos > 30:
                bar_cell = Text(f"▸ {int(pos // 60)}m", style=color("info"))
            else:
                bar_cell = Text("")
            grid.add_row(title_cell, meta_cell, bar_cell)
        parts += [grid]

        if _new:
            parts += [Text(""), ui.section(t("New releases"), f"{len(_new)}")]
            for it in _new[:3]:
                row = Text("   ◆ ", style=color("accent"))
                row.append(it.get("title", "?"), style=color("text"))
                ep = it.get("latest_episode") or ""
                se = it.get("latest_season") or ""
                if se or ep:
                    row.append("  " + " · ".join(x for x in (se, ep) if x),
                               style=color("muted"))
                parts.append(row)
    else:
        parts += [
            Text(""),
            ui.section(t("Start watching"), ""),
            Text(f"   {t('Nothing watched yet — pick a source below to start!')}",
                 style=color("muted")),
        ]

    from .neon import NeonPanel
    return NeonPanel(
        Group(*parts),
        # Frame colour matches the top banner (border_soft); the interior
        # keeps Cinema Noir's deep surface so only the frame and the amber
        # light define the panel.
        border_style=color("surface_alt"),
        static_edge_style=color("border_soft"),
        light_style=color("accent"),
        title=ui.wordmark(),
        title_style=f"bold {color('text')}",
        subtitle=t('anime · manga · movies · series'),
        subtitle_style=color("muted"),
        animate=True,
        box_style=box.ROUNDED,
        cell_speed=30.0,
        pad_y=0,
        pad_x=1,
    )


def _theme_preview_panel(theme: dict, title: str):
    """A small sample panel rendered in a given theme dict (for live preview).

    Shows every house element — menu cursor, message colours, the ▰▱ bar and
    the language/quality badges — so the preview matches the real UI.
    """
    from rich.panel import Panel
    from rich.text import Text
    text = theme.get("text") or theme.get("header", "white")
    muted = theme.get("muted") or theme.get("dim", "dim")
    body = Text()
    body.append("  ▸ ▌ Menu item (selected)\n", style=f"bold {text}")
    body.append("    Another item\n", style=text)
    body.append("  ", style="")
    body.append("─" * 30 + "\n", style=theme.get("border_soft") or theme.get("border", "dim"))
    body.append(f"  {t('recommended')} ✓  ", style=f"bold {theme['success']}")
    body.append("warning  ", style=theme["warning"])
    body.append("error  ", style=theme["error"])
    body.append("info\n", style=theme["info"])
    body.append("  ", style="")
    body.append("▰" * 6, style=f"bold {theme['accent']}")
    body.append("▱" * 4, style=muted)
    body.append("  62%\n", style=theme["info"])
    body.append("  [VF] ", style=f"bold {theme['success']}")
    body.append("[VOSTFR] ", style=f"bold {theme['info']}")
    body.append("1080p", style=f"bold {theme['accent']}")
    return Panel(body, border_style=theme["accent"],
                 title=f"[{theme['header']}]{title}[/]", title_align="left")


def _theme_settings():
    """Appearance → Theme : pick a theme or a custom accent, with a live preview
    panel shown before you commit."""
    from . import themes as th
    while True:
        cur = tracker.get_theme()
        acc = tracker.get_custom_accent()
        choice = select_from_list(
            [t("Choose a theme"),
             f"{t('Custom accent colour')} ({acc or t('none')})",
             t("Reset accent"),
             t("← Back")],
            f"{icon('theme')} {t('Theme')}",
        )
        if choice == 0:
            tlist = th.list_themes()
            # Show each theme name painted in its own accent for a quick glance.
            labels = []
            for key, label in tlist:
                a = th.THEMES[key]["accent"]
                labels.append(f"[{a}]●[/] {label}")
            labels.append(t("← Back"))
            idx = select_from_list(labels, t("Select theme:"),
                                   default_index=next((i for i, (k, _) in enumerate(tlist) if k == cur), 0))
            if idx >= len(tlist):
                continue
            key = tlist[idx][0]
            clear_screen()
            console.print(_theme_preview_panel(th.preview_theme(key, acc or None), tlist[idx][1]))
            if select_from_list([t("Apply"), t("← Back")], t("Apply this theme?")) == 0:
                tracker.set_theme(key)
                toast(f"{t('Theme set to:')} {tlist[idx][1]}")
        elif choice == 1:
            val = get_user_input(t("Accent colour (hex like #bd93f9 or a name), blank to cancel"))
            if val:
                clear_screen()
                console.print(_theme_preview_panel(th.preview_theme(cur, val.strip()), val.strip()))
                if select_from_list([t("Apply"), t("← Back")], t("Apply this accent?")) == 0:
                    tracker.set_custom_accent(val.strip())
                    toast(t("Accent updated."))
        elif choice == 2:
            tracker.set_custom_accent("")
            toast(t("Accent reset."))
        else:
            return


def _home_choice_is_valid(choice_idx) -> bool:
    """True when the home menu returned a real row index.

    ``select_from_list`` returns ``None`` when Esc is pressed and the menu is
    configured with ``esc_selects_last=False`` (Home). Any non-index answer
    must redraw Home; only an explicit row can reach the Exit branch.
    """
    return isinstance(choice_idx, int) and choice_idx >= 0


def _browse_new_releases(items=None):
    """Show the background-fetched new releases with posters (sixel preview
    pane); selecting one jumps straight into its latest season. When the silent
    background feed hasn't landed yet, wait for it (bounded) with a spinner.

    Back stack: players → episodes → language → releases list → home. Every
    exit returns exactly one level up; leaving a release used to jump straight
    to the home menu, skipping the list the user came from.
    """
    from .cli_utils import select_with_preview, make_preview, crumb, spinner
    from .scraping import anime_sama
    from .handlers.playback import play_episode_flow
    from .player_manager import episode_badges
    from . import recent

    if not items:
        with spinner(t("Checking for new releases...")):
            items = recent.wait_ready()
    if not items:
        print_info(t("No new releases right now."))
        pause()
        return

    def _item_label(it):
        label = f"{it['title']} — {it['latest_season']}"
        if it.get("latest_episode"):
            label += f" · {it['latest_episode']}"
        return label

    while True:  # ── Releases list ──
        # Keep the snapshot taken at entry: an opened release is dismissed for
        # the home badge, and it must not vanish from the list under the user.
        if not items:
            return
        previews = [
            make_preview(
                cover=it.get("poster", ""),
                title=it["title"],
                lines=[
                    f"{icon('sparkle')} {it['latest_season']}",
                    str(it.get("latest_episode") or ""),
                ],
                panel_title=t("New releases"),
            )
            for it in items
        ]
        labels = [_item_label(it) for it in items]
        idx = select_with_preview(
            labels, f"{icon('sparkle')} {t('New releases')}", previews)
        if idx < 0 or idx >= len(items):
            return
        it = items[idx]

        # Keep the selected artwork on screen while choosing language/episode.
        from . import terminal_image
        terminal_image.show_poster(
            it.get("poster", ""),
            info_lines=[it.get("latest_season", "")],
        )

        try:
            with spinner(f"{t('Loading')} {it['latest_season']}…"):
                season = anime_sama.get_season(it["season_url"])
        except Exception:
            print_warning(t(
                "The source may be down or rate-limiting — try again in a moment."))
            pause()
            continue  # → releases list
        langs = list(season.episodes.keys())
        if not langs:
            print_warning(t("No episodes found."))
            pause()
            continue  # → releases list

        # The user has opened/seen this release: remove it from the home badge.
        # A later episode gets a different key and reappears automatically.
        recent.dismiss(it)

        def _default_ep_idx(episodes, _it=it):
            wanted = _it.get("latest_episode") or ""
            wanted_num = recent._ep_num(wanted)
            for i, ep in enumerate(episodes):
                title = getattr(ep, "title", "")
                if title == wanted or (
                    wanted_num and recent._ep_num(title) == wanted_num
                ):
                    return i
            return 0

        with crumb(it["title"]), crumb(it["latest_season"]):
            while True:  # ── Language ──
                if len(langs) == 1:
                    lang = langs[0]
                else:
                    li = select_from_list(
                        langs + [t("← Back")],
                        f"{icon('globe')} {t('Select Language:')}",
                        clear_on_back=False, inline=True,
                    )
                    if li >= len(langs):
                        break  # → releases list
                    lang = langs[li]
                episodes = season.episodes[lang]
                ep_idx = _default_ep_idx(episodes)
                while True:  # ── Episode ──
                    ep_labels = [
                        e.title + episode_badges(
                            it["title"], it["latest_season"], e.title)
                        for e in episodes
                    ]
                    with crumb(lang):
                        ep_idx = select_from_list(
                            ep_labels + [t("← Back")],
                            f"{icon('tv')} {t('Select Episode:')}",
                            default_index=min(ep_idx, len(episodes) - 1),
                            clear_on_back=False, inline=True,
                        )
                    if ep_idx >= len(episodes):
                        break  # → language (or releases when single)
                    play_episode_flow(
                        provider_name="Anime-Sama",
                        series_title=it["title"],
                        season_title=it["latest_season"],
                        episode=episodes[ep_idx],
                        series_url=it["url"],
                        season_url=it["season_url"],
                        logo_url=it.get("poster"),
                        headers={"Referer": anime_sama.website_origin},
                    )
                    # Back from the players → episode list (one level up).
                if len(langs) == 1:
                    break  # → releases list
        # Loop back: the list is rebuilt (the opened item is now dismissed).


def _show_about(version: str):
    """Render the About panel with version, links, credits — themed."""
    from rich.panel import Panel
    from rich.text import Text
    from .themes import color

    accent = color("accent")
    link = f"{color('info')} underline"

    body = Text()
    body.append("\n  FreeFlix CLI", style=f"bold {accent}")
    body.append(f"  v{version}\n\n", style=f"bold {color('warning')}")
    body.append("  " + t("Watch movies, series and anime from your terminal.\n"),
                style="white")
    body.append("\n")
    body.append("  GitHub  : ", style=color("dim"))
    body.append("https://github.com/freedy237/freeflix-cli\n", style=link)
    body.append("  PyPI    : ", style=color("dim"))
    body.append("https://pypi.org/project/freeflix-cli/\n", style=link)
    body.append("  Issues  : ", style=color("dim"))
    body.append("https://github.com/freedy237/freeflix-cli/issues\n", style=link)
    body.append("\n")
    body.append(f"  {t('License')} : ", style=color("dim"))
    body.append("GPL-3.0-or-later\n", style="white")
    body.append(f"  {t('Author')}  : ", style=color("dim"))
    body.append("freedy237 ", style="white")
    body.append("<joresdomche@gmail.com>\n", style=color("dim"))
    body.append("\n")
    body.append(f"  {t('Based on')} ", style=color("dim"))
    body.append("autoflix-cli", style="bold white")
    body.append(f" {t('by')} ", style=color("dim"))
    body.append("PaulExplorer\n", style="white")
    body.append("    ", style=color("dim"))
    body.append("https://github.com/PaulExplorer/autoflix-cli\n", style=link)
    body.append(f"\n  {t('Anime4K shaders by')} ", style=color("dim"))
    body.append("bloc97", style="white")
    body.append(" — https://github.com/bloc97/Anime4K\n", style=link)
    body.append("\n")

    console.print(
        Panel(
            body,
            title=f"[bold {color('header')}]{icon('info')}  {t('About')}[/]",
            subtitle=f"[{color('dim')}]freeflix v{version}[/]",
            border_style=color("border"),
            expand=False,
        )
    )


def _set_cloudflare_token():
    """
    Settings : paste a cf_clearance cookie (+ User-Agent) so FreeFlix can
    ride a Cloudflare-cleared browser session for a blocked source.
    """
    clear_screen()
    print_header(t("Cloudflare token"))
    print_info(t("If a source is Cloudflare-blocked, pass the check in your browser,"))
    print_info(t("then paste the 'cf_clearance' cookie value + your User-Agent here."))
    print_info(t("(cf_clearance is tied to your IP + User-Agent — both must match.)"))

    hosts = [
        ("__proxy__", f"{t('Set a network proxy (blocked ISP)')}"),
        ("coflix.cymru", "Coflix"),
        ("anime-sama.to", "Anime-Sama"),
        ("__other__", t("Other host…")),
        ("__clear__", t("Clear all tokens")),
        ("__back__", t("← Back")),
    ]
    idx = select_from_list([label for _, label in hosts], t("Which source?"))
    key, _label = hosts[idx]
    if key == "__back__":
        return
    if key == "__proxy__":
        print_info(t("Route FreeFlix CLI's requests through a proxy. Empty = "
                     "system default."))
        print_info(t("Useful when a source blocks your network (Match: "
                     "'you have been blocked')."))
        cur = tracker.get_network_proxy() or ""
        url = get_user_input(t("Proxy URL [http://host:port]"), default=cur or None)
        tracker.set_network_proxy((url or "").strip())
        print_success(t("Network proxy updated."))
        pause()
        return
    if key == "__clear__":
        tracker.clear_cf_clearance()
        print_success(t("All Cloudflare tokens cleared."))
        pause()
        return
    if key == "__other__":
        key = get_user_input(t("Host (e.g. coflix.cymru)"))
        if not key:
            return

    token = get_user_input(t("Paste cf_clearance cookie value"))
    if not token:
        return
    ua = get_user_input(t("Paste your browser User-Agent (recommended)"))
    tracker.set_cf_clearance(key.strip(), token.strip(), (ua or "").strip() or None)
    print_success(f"{t('Cloudflare token saved for')} {key}")
    pause()


def _prompt_anime_language(force=False):
    """
    First-launch step 1 : ask which language the user wants their anime in,
    BEFORE the interface language is chosen. Runs once, unless ``force`` is
    set (e.g. from ``freeflix --setup``) to let the user redo the choice.

    The interface language isn't set yet at this point, so the prompt is
    intentionally bilingual (FR + EN).
    """
    if tracker.get_anime_language() and not force:
        return

    clear_screen()
    print_header(f"{icon('anime')} Anime language  /  Langue des animes")
    print_info(
        "Do you want anime in English (VO/sub) or in French (VF/VOSTFR)?"
    )
    print_info(
        "Voulez-vous les animes en anglais (VO/sous-titres) "
        "ou en français (VF/VOSTFR) ?"
    )

    # Order: English first, then French (codes map to anime_language).
    options = [
        ("en", f"{icon('flag_us')} English  (VO / Subtitles)"),
        ("fr", f"{icon('flag_fr')} Français  (VF / VOSTFR)"),
    ]
    choice = select_from_list([label for _, label in options], "Choice / Choix:")
    code, label = options[choice]
    tracker.set_anime_language(code)
    print_success(f"Anime language set to / Langue des animes : {label}")
    pause()


def check_language_setup(force=False):
    """
    First-launch setup wizard. Two ordered steps :
      1. anime content language (English VO vs French VF) — asked first
      2. interface language (English / Français)

    Normally each step runs only if unset. With ``force=True`` (from
    ``freeflix --setup``) both steps are asked again so the user can redo
    the choices they made on first launch.
    """
    # Step 1 — anime content language (before interface language).
    _prompt_anime_language(force=force)

    # Step 2 — interface language.
    if force or not tracker.get_language():
        clear_screen()
        print_header(t("First Launch Setup"))
        print_info(t("Please select your preferred language."))
        print_info(t(
            "This will filter available providers and set default subtitle languages."
        ))

        langs = get_all_languages()

        choice = select_from_list([lang[1] for lang in langs], t("Choice:"))
        selected_lang = langs[choice][0]
        tracker.set_language(selected_lang)
        print_success(f"{t('Language set to:')} {langs[choice][1]}")
        pause()


def _register_providers():
    """Register every provider in source-menu order (anime first, then
    movies/series, then torrents). Called once at startup."""
    # Lazy imports: pulling in every handler (and its scraper) at module load
    # cost ~100 ms on each launch even though the home screen needs none of
    # them. They are imported here, during the splash animation, so the cost
    # is hidden instead of paid up front.
    from .handlers import (
        anime_sama,
        coflix,
        french_stream,
        french_manga,
        papystreaming,
        goldenanime,
        goldenms,
        hianime,
        yts as yts_handler,
        nyaa as nyaa_handler,
    )

    _reco = f"  {icon('star')} {t('recommended')}"
    _en = (tracker.get_anime_language() or tracker.get_language() or "en") == "en"
    # ── Anime / Manga sources ──────────────────────────────────
    # English audience : HiAnime first + recommended (direct sub/dub HLS),
    # then GoldenAnime, then Anime-Sama (no badge in English).
    # French audience : Anime-Sama first + recommended.
    if _en:
        registry.register(
            f"{icon('sparkle')} HiAnime ({t('EN sub + dub')}){_reco}",
            hianime.handle_hianime,
            supported_languages=["en"],
            category="anime",
        )
        registry.register(
            f"{icon('sparkle')} GoldenAnime ({t('VO and Subtitles')})",
            goldenanime.handle_goldenanime,
            supported_languages=["en", "fr"],
            category="anime",
        )
    registry.register(
        f"{icon('anime')} Anime-Sama ({t('Anime and animated movies')})"
        + ("" if _en else _reco),
        anime_sama.handle_anime_sama,
        supported_languages=["en", "fr"],
        category="anime",
    )
    registry.register(
        f"{icon('manga')} French-Anime ({t('Anime VF/VOSTFR')})"
        + ("" if _en else _reco),
        french_manga.handle_french_manga,
        supported_languages=["fr"],
        category="anime",
    )
    registry.register(
        f"{icon('wave')} Nyaa ({t('Torrents — high-quality anime releases')})",
        nyaa_handler.handle_nyaa,
        supported_languages=["en"],
        category="anime",
    )


    # ── Films & Series sources ─────────────────────────────────
    registry.register(
        f"{icon('star')} GoldenMS ({t('Movies & Series')})",
        goldenms.handle_goldenms,
        supported_languages=["en"],
        category="movies",
    )
    registry.register(
        f"{icon('movie')} YTS ({t('Latest EN movies, torrents')})",
        yts_handler.handle_yts,
        supported_languages=["en"],
        category="movies",
    )
    registry.register(
        f"{icon('flag_fr')} French-Stream ({t('Series and movies')}){_reco}",
        french_stream.handle_french_stream,
        supported_languages=["fr"],
        category="movies",
    )
    registry.register(
        f"{icon('movie')} Papystreaming ({t('Movies & Series')})",
        papystreaming.handle_papystreaming,
        supported_languages=["en"],
        category="movies",
    )
    # Coflix : self-heals (coflix.dance/.cymru…) ; on a Cloudflare captcha it
    # raises a clean "protégée par Cloudflare" message instead of crashing.
    registry.register(
        f"{icon('movie')} Coflix ({t('Series and movies')})",
        coflix.handle_coflix,
        supported_languages=["fr"],
        category="movies",
    )


def _settings_menu(version: str):
    """The Settings screen (AniList, language, player, downloads, themes…).

    Extracted from main() so the home loop stays readable; every sub-picker
    appends an explicit Back row, so Esc always means "one level up".
    """
    while True:
        crumb_reset(f"{icon('home')} {t('Home')}", t("Settings"))
        clear_screen()
        print_header(f"{icon('settings')} {t('Settings')}")
        token = tracker.get_anilist_token()
        lang = tracker.get_language()
        player = tracker.get_player()


        lang_display = get_language_display(lang)
        from .player_manager import get_player_display
        player_display = t(get_player_display(player))
        anime_lang = tracker.get_anime_language()
        anime_lang_display = get_language_display(anime_lang)

        quality = tracker.get_download_quality()
        os_key = tracker.get_opensubtitles_key()
        par_n = tracker.get_parallel_downloads()
        nv_mode = tracker.get_nvidia_offload()
        from . import notifications as notif_mod
        from . import themes as themes_mod
        theme_label = themes_mod.active_theme().get("label", "?")
        notif_on = notif_mod.is_daily_notify_installed()
        # Sub-menu picker that always has a Back row, so Esc (which
        # select_from_list maps to the last option) reliably goes back
        # instead of silently picking the last item.
        def _pick(items, prompt):
            i = select_from_list(list(items) + [t("← Back")], prompt)
            return None if i >= len(items) else i

        # ── Actions (each setting's handler) ──
        def _a_token():
            # When a token is already set, let the user CHANGE it or
            # REMOVE it (removing also hides the AniList resume on the
            # home screen, which is gated on the token being present).
            if tracker.get_anilist_token():
                i = _pick([t("Change token"), t("Remove AniList")],
                          t("AniList account:"))
                if i is None:
                    return
                if i == 1:
                    tracker.set_anilist_token("")
                    toast(t("AniList removed."))
                    return
            nt = get_user_input(
                t("Enter new AniList Token"),
            )
            if nt:
                nt = nt.strip()
                if nt.lower().startswith("bearer "):
                    nt = nt[7:].strip()
                # Guard against pasting the OAuth CLIENT SECRET from
                # anilist.co/apps/developer (a 40-char hex string):
                # it is not a user token, so AniList answers 400
                # "Invalid token" and every AniList screen fails.
                import re as _re
                if (32 <= len(nt) <= 64
                        and _re.fullmatch(r"[A-Za-z0-9]+", nt)
                        and "." not in nt):
                    print_warning(t(
                        "This looks like the API Client SECRET, not a user "
                        "token. Open the AniList authorize page and copy "
                        "the token from the URL."
                    ))
                    print_info(t(
                        "AniList → Settings → Developer → Create client "
                        "(use the authorize link)."
                    ))
                else:
                    tracker.set_anilist_token(nt)
                    toast(t("Token saved."))

        def _a_lang():
            ls = get_all_languages()
            c = _pick([x[1] for x in ls], t("Select Language:"))
            if c is not None:
                tracker.set_language(ls[c][0])
                # Rebuild the registry so source names are translated
                # immediately instead of keeping the old language until
                # the next launch (labels are built with t() once).
                registry.clear()
                _register_providers()
                toast(f"{t('Language updated to:')} {ls[c][1]}")

        def _a_anime_lang():
            ls = get_all_languages()
            c = _pick([x[1] for x in ls], t("Anime language:"))
            if c is not None:
                tracker.set_anime_language(ls[c][0])
                # The source list is filtered by the *content* language:
                # rebuild it so EN/FR sources switch without a restart.
                registry.clear()
                _register_providers()
                toast(f"{t('Anime language updated to:')} {ls[c][1]}")

        def _a_theme():
            _theme_settings()

        def _a_player():
            from .player_manager import get_all_players
            ps = get_all_players()
            c = _pick([t(p[1]) for p in ps], t("Select default player:"))
            if c is not None:
                tracker.set_player(ps[c][0])
                toast(f"{t('Player updated to:')} {t(ps[c][1])}")

        def _a_quality():
            q_opts = [t("auto (best available)"), t("1080p max"), t("720p max"), t("480p max")]
            q_vals = ["auto", "1080", "720", "480"]
            c = _pick(q_opts, t("Select download quality:"))
            if c is not None:
                tracker.set_download_quality(q_vals[c])
                toast(f"{t('Download quality set to:')} {q_opts[c]}")

        def _a_ossub():
            print_info(t("Register at https://www.opensubtitles.com/en/consumers"))
            print_info(t("to get a free API key, then paste it here."))
            nk = get_user_input(t("Enter OpenSubtitles API key"))
            if nk:
                tracker.set_opensubtitles_key(nk.strip())
                toast(t("OpenSubtitles key saved."))

        def _a_parallel():
            n_opts = [t("1 (sequential)"), "2", "3", "4"]
            c = _pick(n_opts, t("Max parallel downloads:"))
            if c is not None:
                tracker.set_parallel_downloads(c + 1)
                toast(f"{t('Parallel downloads set to')} {c + 1}")

        def _a_notif(notif_on=notif_on):
            if notif_on:
                if select_from_list([t("Yes"), t("No")], t("Disable daily notifications?")) == 0:
                    ok = notif_mod.uninstall_daily_notify()
                    toast(t("Notifications disabled.") if ok else t("Failed to disable notifications."),
                          "success" if ok else "error")
            else:
                if os.name == "nt":
                    print_info(t("This installs a daily scheduled task (09:00)"))
                    print_info(t("and shows a Windows notification about new episodes."))
                else:
                    print_info(t("This installs a systemd --user timer that runs once a day"))
                    print_info(t("and uses notify-send to alert you about new episodes."))
                if select_from_list([t("Yes"), t("No")], t("Enable daily notifications?")) == 0:
                    if notif_mod.install_daily_notify():
                        toast(t("Notifications enabled (runs daily)."))
                    else:
                        if os.name == "nt":
                            print_error(t("Failed to enable. Make sure Task Scheduler is available."))
                        else:
                            _pkg = setup_assistant.linux_pkg_hint(
                                "libnotify-bin", "libnotify")
                            print_error(
                                f'{t("Failed to enable. Make sure systemd --user works and notify-send is installed")} ({_pkg}).')
                        pause()

        def _a_nvidia():
            print_info(t("On laptops with Intel/AMD iGPU + Nvidia dGPU, route"))
            print_info(t("mpv to the Nvidia card for far better Anime4K perf."))
            nv_opts = [t("auto (detect nvidia-smi)"), t("on (force Nvidia)"), t("off (always iGPU)")]
            nv_vals = ["auto", "on", "off"]
            c = _pick(nv_opts, t("Nvidia GPU offload:"))
            if c is not None:
                tracker.set_nvidia_offload(nv_vals[c])
                toast(f"{t('Nvidia offload:')} {nv_vals[c]}")

        def _a_posters():
            from . import terminal_image
            p_opts = [t("auto (sixel, else chafa blocks)"),
                      t("sixel (sharp photo quality)"),
                      t("chafa (Unicode blocks, works everywhere)"),
                      t("off (no posters)")]
            p_vals = ["auto", "sixel", "chafa", "off"]
            if not terminal_image.posters_available():
                print_warning(t("No poster renderer installed — install "
                                "ImageMagick (sixel) or chafa (blocks)."))
            # Tell the user what this terminal can actually do.
            print_info(f"{t('Sixel support')}: "
                       + ("[green]✓[/green]"
                          if terminal_image._sixel_usable()
                          else f"[yellow]{t('not detected')}[/yellow]"))
            if not terminal_image.chafa_available():
                if os.name == "nt":
                    _hint = "winget install hpjansson.Chafa"
                elif sys.platform == "darwin":
                    _hint = "brew install chafa"
                else:
                    _cmd = setup_assistant._linux_pkg_cmd("chafa")
                    _hint = (" ".join(_cmd) if _cmd else
                             "sudo apt install chafa / sudo dnf install chafa")
                print_info(
                    f"{t('chafa is not installed — the blocks fallback is unavailable.')} ({_hint})")
            hint = terminal_image.sixel_hint()
            if hint:
                print_warning(hint)
            c = _pick(p_opts, t("Show Posters:"))
            if c is not None:
                chosen = p_vals[c]
                # VTE terminals (Ptyxis / GNOME Terminal / Tilix) silently
                # drop sixel: forcing it would leave the poster invisible.
                if chosen == "sixel" and terminal_image.is_vte_terminal():
                    print_warning(t("This terminal cannot display sixel — "
                                    "posters will use Unicode blocks. In a "
                                    "sixel-capable terminal (kitty, WezTerm, "
                                    "Konsole, foot) they switch automatically."))
                    chosen = "auto"
                tracker.set_poster_mode(chosen)
                terminal_image.reset_cache()
                toast(f"{t('Show Posters')}: {chosen}")

        def _a_icons():
            i_opts = [t("emoji (works everywhere)"), t("nerd (crisp icons, needs a Nerd Font)")]
            i_vals = ["emoji", "nerd"]
            c = _pick(i_opts, t("Icon Style:"))
            if c is None:
                return
            picked = i_vals[c]
            if picked == "nerd":
                status = setup_assistant.terminal_nerd_font_status()
                if status is False:
                    print_warning(t("Nerd icons need the terminal's own font to "
                                    "be a Nerd Font — otherwise they show as "
                                    "boxes."))
                    _fam = setup_assistant._strip_font_size(
                        setup_assistant.terminal_font_family())
                    if _fam:
                        print_info(f"{t('Terminal font:')} {_fam}")
                    print_info(t("Set the terminal font to 'CaskaydiaCove Nerd "
                                 "Font Mono' for the glyphs to render."))
                elif not setup_assistant.detect_nerd_font():
                    print_info(t("CaskaydiaCove Nerd Font not found on this system."))
                    if ask_yes_no(t("Install it now?"), default=True):
                        setup_assistant.install_nerd_font()
            tracker.set_icon_style(picked)
            # A deliberate choice must survive the automatic "this terminal
            # can't draw nerd glyphs" fallback on the next launch.
            tracker.data["icon_style_explicit"] = True
            tracker._save_data()
            print_success(f"{t('Icon Style')}: {picked}")
            print_info(t("Restart FreeFlix CLI to apply icons everywhere."))
            pause()

        def _a_analyze():
            new = not tracker.get_analyze_players()
            tracker.set_analyze_players(new)
            toast(f"{t('Player analysis:')} {'ON' if new else 'OFF'}")

        def _a_motion():
            new = not bool(tracker.data.get("reduced_motion", False))
            tracker.data["reduced_motion"] = new
            tracker._save_data()
            toast(f"{t('Reduce motion:')} {'ON' if new else 'OFF'}")

        def _a_subs():
            new = not tracker.get_subtitle_search()
            tracker.set_subtitle_search(new)
            toast(f"{t('Subtitle download:')} {'ON' if new else 'OFF'}")

        def _a_disk_cache():
            new = not tracker.get_disk_cache()
            tracker.set_disk_cache(new)
            toast(f"{t('Aggressive disk cache:')} {'ON' if new else 'OFF'}")

        def _a_clear_cache():
            from . import httpcache
            from .scraping import utils as _su
            n = httpcache.clear()
            _su.clear_origin_cache()  # mirrors are re-resolved next time
            toast(f"{t('HTTP cache cleared')} ({n})")

        def _cache_label():
            from . import httpcache
            count, mb = httpcache.stats()
            return f"{count} · {mb:.1f} MB" if count else t("empty")

        def _a_update():
            from . import update_checker
            if update_checker.manual_update_flow():
                update_checker.reload_process()

        # ── (category, label, action) — grouped in the menu ──
        PLY, DL, APP, ACC, AB = (t("Playback"), t("Downloads"),
                                 t("Appearance"), t("Accounts"), t("About"))
        # Sub-settings carry NO icon — the icon lives on the category
        # header only (below), so the list stays clean.
        entries = [
            (PLY, f"{t('Choose default Player')} ({player_display})", _a_player),
            (PLY, f"{t('Nvidia GPU offload')} ({nv_mode})", _a_nvidia),
            (PLY, f"{t('Analyze players (resolutions/bitrate)')} ({'ON' if tracker.get_analyze_players() else 'OFF'})", _a_analyze),
            (PLY, f"{t('Reduce motion')} ({'ON' if tracker.data.get('reduced_motion') else 'OFF'})", _a_motion),
            (PLY, f"{t('Buffer far ahead (disk cache)')} ({'ON' if tracker.get_disk_cache() else 'OFF'})", _a_disk_cache),
            (DL, f"{t('Download Quality')} ({quality})", _a_quality),
            (DL, f"{t('Parallel Downloads')} ({par_n})", _a_parallel),
            (DL, f"{t('Download subtitles')} ({'ON' if tracker.get_subtitle_search() else 'OFF'})", _a_subs),
            (APP, f"{t('Theme')} ({theme_label})", _a_theme),
            (APP, f"{t('Show Posters')} ({tracker.get_poster_mode()})", _a_posters),
            (APP, f"{t('Icon Style')} ({tracker.get_icon_style()})", _a_icons),
            (APP, f"{t('Update Language')} ({lang_display})", _a_lang),
            (APP, f"{t('Update Anime Language')} ({anime_lang_display})", _a_anime_lang),
            (APP, f"{t('Clear HTTP cache')} ({_cache_label()})", _a_clear_cache),
            (ACC, f"{t('Update AniList Token')} ({t('Set') if token else t('Not Set')})", _a_token),
            (ACC, f"{t('OpenSubtitles API Key')} ({t('Set') if os_key else t('Not Set')})", _a_ossub),
            (ACC, f"{t('Cloudflare token')}", _set_cloudflare_token),
            (ACC, f"{t('Daily New-Episode Notifications')} ({'ON' if notif_on else 'OFF'})", _a_notif),
            (AB, f"{t('Update FreeFlix CLI')} (v{version})", _a_update),
            (AB, f"{t('About')}", lambda: (_show_about(version), pause())),
        ]

        # Category → icon : icons appear ONLY on the big section titles.
        cat_icon = {
            PLY: icon("play"), DL: icon("download"), APP: icon("theme"),
            ACC: icon("globe"), AB: icon("info"),
        }

        labels, actions, group_headers, last_cat = [], [], {}, None
        for cat, label, fn in entries:
            if cat != last_cat:
                ic = cat_icon.get(cat, "")
                group_headers[len(labels)] = f"{ic} {cat}".strip()
                last_cat = cat
            labels.append(label)
            actions.append(fn)
        labels.append(t("Back"))

        s_choice = select_from_list(labels, t("Select Setting:"),
                                    group_headers=group_headers)
        if s_choice >= len(actions):
            break
        actions[s_choice]()


def _main():
    # ── Diagnostics : always log to a rotating file ; --verbose also to stderr.
    _verbose = "--verbose" in sys.argv or "-v" in sys.argv
    try:

        if _verbose:
            os.environ["FREEFLIX_VERBOSE"] = "1"
        logsetup.setup(verbose=_verbose)
        logsetup.log("FreeFlix CLI starting")
    except Exception:
        pass

    # ── CLI flags (lightweight, before anything else) ──────────
    if "--setup" in sys.argv:
        # Redo the full first-launch experience : the language wizard
        # (anime language, then interface language) AND the dependency
        # setup assistant.
        check_language_setup(force=True)
        setup_assistant.run_setup(force=True)
        return 0

    # --version / --help / --doctor are handled by cli.py before this module
    # is even imported; keeping a second copy here made the help text drift
    # from the real one.

    # Kill terminal focus/mouse/paste reports so their escape sequences can't
    # be misread as a stray Esc (looked like FreeFlix closing by itself), and
    # drain whatever the terminal already emitted at startup.
    from .cli_utils import disable_terminal_reports, drain_stdin
    disable_terminal_reports()
    drain_stdin()

    # Probe the terminal's image capability ONCE here, on the main thread and
    # before any Rich Live grabs the tty — so the sixel DA1 query can't race the
    # UI. Result is cached; posters then render as real pixels where supported.
    try:
        from . import terminal_image
        terminal_image.warm_up()
    except Exception:
        pass

    # Background "new releases" feed (personalised to your history) — never
    # blocks the home; results appear once ready.
    from . import recent
    recent.start_background_fetch()

    # Evict stale/oversized HTTP-cache entries in the background so the cache
    # dir can't grow unbounded over months. Best-effort, never blocks launch.
    try:
        from . import httpcache
        httpcache.prune_async()
    except Exception:
        pass

    # ── Resumable dependency gate ──────────────────────────────
    #    Until the "all good" flag is cached, every launch re-checks what's
    #    installed and finishes ONLY the missing pieces (instead of jumping
    #    ahead with half the tools missing).
    setup_assistant.ensure_runtime_deps()

    # Linux: route the Nerd icon codepoints to the installed Nerd Font so the
    # icons are LARGE even when the terminal keeps its own text font (Arial/
    # Verdana/DejaVu otherwise shadow the private-use glyphs).
    setup_assistant.ensure_icon_font_fallback()

    # ── First launch only : default to nerd icons if a Nerd Font is present ──
    setup_assistant.maybe_default_nerd_icons()
    # Linux: make sure the icon style matches what the terminal can DRAW
    # (a Nerd Font on disk is useless if the terminal still uses Monospace).
    setup_assistant.ensure_icons_renderable()
    # Linux: a stored "sixel" poster choice on a VTE terminal (Ptyxis/GNOME
    # Terminal) paints invisible escapes — restore visible posters.
    setup_assistant.ensure_poster_mode_renderable()
    # Windows: make sure the terminal actually USES the Nerd Font (once).
    setup_assistant.ensure_nerd_terminal_font()

    # ── First-launch setup (only if user hasn't declined) ──────
    if setup_assistant.should_prompt_setup():
        setup_assistant.run_setup(force=False)
    # The setup may have just installed the Nerd Font: install the large-icon
    # fontconfig fallback immediately (idempotent).
    setup_assistant.ensure_icon_font_fallback()

    # ── Resolve version (used for splash + post-upgrade migrations) ──
    try:
        import importlib.metadata as _im
        _v = _im.version("freeflix-cli")
    except Exception:
        _v = ""

    # ── Post-upgrade migrations : first launch after an upgrade finishes
    #    installing whatever the new version needs (and cleans up removals).
    setup_assistant.run_pending_migrations(_v)

    # Safety net (runs every launch, idempotent + cheap): the migration above
    # is skipped for users coming from a pre-migration version (last_setup
    # unknown), so fix a stale Anime4K input.conf unconditionally — a no-op once
    # it's already in the cross-platform format.
    setup_assistant._fix_anime4k_input_conf()

    # ── Splash + provider registration ─────────────────────────
    #    Big FreeFlix wordmark with an animated ▰▰▱ loading bar while the
    #    quiet startup work (provider registration) runs underneath.
    from . import progress
    with progress.LoadingScreen(version=_v, handoff_alt_screen=True) as _ls:
        # A short, smooth 0 -> 100% sequence: the work below is genuinely
        # instant, so the splash is just enough to feel intentional without
        # delaying launch (total ≈ 0.7 s instead of the old 1.9 s).
        _ls.status(t("Starting up…"), frac=0.25)
        time.sleep(0.18)
        _ls.status(t("Loading providers…"), frac=0.6)
        _register_providers()
        time.sleep(0.22)
        _ls.status(t("Preparing the library…"), frac=0.9)
        time.sleep(0.18)
        _ls.status(t("Ready"), frac=1.0)
        time.sleep(0.28)

    # Check for updates: ask y/n (o/n in French), install, then reload on Enter.
    try:
        report_last_update()
        prompt_and_update()
    except KeyboardInterrupt:
        pass
    except Exception:
        # Never block startup on the updater (network/installer issues).
        pass

    # Check for language setup
    check_language_setup()

    # The M3U8 proxy is started lazily on first playback (proxy.ensure_started),
    # so launching FreeFlix no longer imports Flask or binds a port up front.

    # Housekeeping : sweep abandoned .temp/ download staging in the background
    # so crashed / aborted downloads don't pile up. Never blocks startup.
    try:
        import threading as _th
        from .player_manager import cleanup_temp as _cleanup_temp
        _th.Thread(target=_cleanup_temp, daemon=True).start()
    except Exception:
        pass

    # Warm the source health cache in the background so the sources menu can
    # show an 'offline' badge without ever blocking. Best-effort.
    try:
        from . import health as _health
        from .scraping.config import portals as _portals
        _health.refresh(_portals)
    except Exception:
        pass

    # Resolve installed version once, for the home header and About panel.
    try:
        import importlib.metadata as _im
        _VERSION = _im.version("freeflix-cli")
    except Exception:
        _VERSION = "dev"

    while True:
        clear_screen()

        # 1. Continue Watching (History)
        last_watch = tracker.get_last_global()
        menu_items = []
        resume_idx = -1
        anilist_resume_idx = -1

        if last_watch:
            series_name = last_watch["series_title"]
            season_name = last_watch["season_title"]
            ep_name = last_watch["episode_title"]

            # Formatting logic similar to history_ui
            if last_watch["provider"] == "Coflix":
                if season_name == "Movie" or ep_name == "Movie":
                    resume_text = f"{t('▶ Resume:')}{series_name} ({t('Movie')})"
                else:
                    clean_season = season_name.replace(series_name, "").strip(" -")
                    if not clean_season:
                        clean_season = season_name
                    resume_text = (
                        f"{t('▶ Resume:')}{series_name} - {clean_season} - {ep_name}"
                    )
            elif last_watch["provider"] == "French-Stream":
                if season_name == "Movie" or ep_name == "Movie":
                    resume_text = f"{t('▶ Resume:')}{series_name} ({t('Movie')})"
                else:
                    resume_text = f"{t('▶ Resume:')}{series_name} - {ep_name}"
            elif last_watch["provider"] == "GoldenAnime":
                resume_text = f"{t('▶ Resume:')}{series_name} - {ep_name}"
            elif last_watch["provider"] == "GoldenMS":
                if season_name == "Movie" or ep_name == "Movie":
                    resume_text = f"{t('▶ Resume:')}{series_name} ({t('Movie')})"
                else:
                    resume_text = f"{t('▶ Resume:')}{series_name} - {season_name} - {ep_name}"
            else:
                resume_text = f"{t('▶ Resume:')}{series_name} - {season_name} - {ep_name}"

            menu_items.append(resume_text)
            resume_idx = 0

        # A version put off at launch stays one press away.
        from .update_checker import known_update
        try:
            new_version = known_update()
        except Exception:
            new_version = None
        update_idx = -1
        if new_version:
            menu_items.append(
                f"{icon('up')} {t('Update FreeFlix CLI')}  "
                f"{new_version[0]} → {new_version[1]}")
            update_idx = len(menu_items) - 1

        # 2. Continue from AniList (only if a token is configured)
        if tracker.get_anilist_token():
            menu_items.append(f"{icon('play')} {t('Continue from AniList')}")
            anilist_resume_idx = len(menu_items) - 1

        # 3. Browse the catalogue — label says Films / Séries / Anime.
        menu_items.append(f"{icon('globe')} {t('Movies, Series & Anime')}")
        providers_idx = len(menu_items) - 1

        # 4. Live football.
        menu_items.append(f"{icon('football')} {t('Match')}")
        match_idx = len(menu_items) - 1

        # 5. New releases — present whenever the feed has items OR the user
        # follows an Anime-Sama series (the background fetch may simply not be
        # finished yet; opening it then waits, bounded, instead of hiding the
        # entry until the next home visit).
        from . import recent
        new_releases = recent.get_items()
        has_anime_history = any(
            e.get("provider") == "Anime-Sama" for e in tracker.get_history()
        )
        has_follows = bool(tracker.get_followed_series())
        new_idx = -1
        if new_releases or has_anime_history or has_follows:
            label = f"{icon('sparkle')} {t('New releases')}"
            if new_releases:
                label += f" ({len(new_releases)})"
            menu_items.append(label)
            new_idx = len(menu_items) - 1

        # 5. My History
        menu_items.append(f"{icon('history')} {t('My History')}")
        history_idx = len(menu_items) - 1

        # 6. My Downloads (local files in ~/Downloads/FreeFlix/)
        menu_items.append(f"{icon('folder')} {t('My Downloads')}")
        downloads_idx = len(menu_items) - 1

        # 7. My Stats
        menu_items.append(f"{icon('stats')} {t('My Stats')}")
        stats_idx = len(menu_items) - 1

        # 8. Settings / Exit
        menu_items.append(f"{icon('settings')} {t('Settings (AniList)')}")
        settings_idx = len(menu_items) - 1

        menu_items.append(f"{icon('exit')} {t('Exit')}")

        crumb_reset(f"{icon('home')} {t('Home')}")
        # The dashboard reads a lot of persisted state (counts, positions,
        # posters). A malformed key must never prevent the menu from showing:
        # degrade to no dashboard instead of crashing the whole app.
        try:
            _dash = _home_dashboard()
        except Exception:
            _dash = None
        choice_idx = select_from_list(
            menu_items,
            t("What would you like to do?"),
            header=f"{icon('home')} {t('FreeFlix CLI - Home')}  •  v{_VERSION}"
                   + (f"  →  {new_version[1]}" if new_version else ""),
            top=_dash,
            flush_input=True,        # drop the startup terminal-query burst first
            # Esc on Home must NOT quit. Everywhere else Esc = "one level up";
            # Home has no parent, and silently selecting the last row ("Exit")
            # meant a stray Esc closed the app — it looked like a bug and lost
            # whatever the user was about to do. Quitting is an explicit pick.
            esc_selects_last=False,
        )

        if last_watch and choice_idx == resume_idx:
            history_ui.handle_resume(last_watch)
            continue

        if update_idx >= 0 and choice_idx == update_idx:
            from . import update_checker
            print()
            if update_checker.run_update():
                update_checker._announce_restart()
                update_checker.reload_process()
            else:
                from .cli_utils import pause
                pause()
            continue

        if choice_idx == anilist_resume_idx:
            from .handlers import anilist
            anilist.handle_anilist_continue()
            continue

        if choice_idx == match_idx:
            crumb_reset(f"{icon('home')} {t('Home')}", t("Match"))
            from .handlers import match as match_ui
            match_ui.handle_match()
            continue

        if new_idx >= 0 and choice_idx == new_idx:
            crumb_reset(f"{icon('home')} {t('Home')}", t("New releases"))
            _browse_new_releases(new_releases)
            continue

        if choice_idx == history_idx:
            crumb_reset(f"{icon('home')} {t('Home')}", t("My History"))
            history_ui.handle_history()
            continue

        if choice_idx == downloads_idx:
            crumb_reset(f"{icon('home')} {t('Home')}", t("My Downloads"))
            _browse_local_downloads()
            continue

        if choice_idx == stats_idx:
            _show_stats()
            continue

        if choice_idx == providers_idx:
            # Sources are filtered by the chosen content (anime) language,
            # not the interface language. Fall back to interface language,
            # then to all sources, if it was never set.
            content_lang = tracker.get_anime_language() or tracker.get_language()
            available_providers = registry.get_providers(content_lang)

            # Group the sources : anime / manga first, then films & series
            # (stable order within each group), under section headers.
            anime = [p for p in available_providers if p.get("category") == "anime"]
            movies = [p for p in available_providers if p.get("category") == "movies"]
            others = [p for p in available_providers
                      if p.get("category") not in ("anime", "movies")]
            ordered = anime + movies + others

            group_headers = {}
            if anime:
                group_headers[0] = (
                    f"{icon('anime')} {t('Anime / Manga')} ({len(anime)})"
                )
            if movies:
                group_headers[len(anime)] = (
                    f"{icon('movie')} {t('Movies & Series')} ({len(movies)})"
                )
            if others:
                group_headers[len(anime) + len(movies)] = (
                    f"{t('Other')} ({len(others)})"
                )

            # Stay in the source list : when a provider's flow ends (search
            # cancelled with Esc, finished, or backed out), come back HERE —
            # not to the home menu. Only the list's "← Back" returns home.
            # Refresh the health cache when entering the menu (no-op if fresh),
            # so a source that just went down gets badged on the next visit.
            try:
                from . import health
                from .scraping.config import portals as _hp
                health.refresh(_hp)
            except Exception:
                health = None

            while True:
                crumb_reset(f"{icon('home')} {t('Home')}", t("Sources"))
                p_items = [
                    p["name"] + (health.badge_for(p["name"]) if health else "")
                    for p in ordered
                ] + [t("← Back")]
                p_idx = select_from_list(
                    p_items,
                    t("Select a Provider:"),
                    header=f"{icon('globe')} {t('Sources')}",
                    group_headers=group_headers,
                )
                if p_idx >= len(ordered):
                    break  # ← Back → home menu
                # Deeper menus inside the handler inherit this trail.
                crumb_push(ordered[p_idx]["name"])
                # Safety net : a source being unreachable (connection reset,
                # DNS/TLS failure, timeout…) must show a clean message and
                # return to the source list — never crash the whole app.
                try:
                    clear_screen()  # every provider starts on a clean screen
                    ordered[p_idx]["handler"]()
                except KeyboardInterrupt:
                    pass  # Ctrl-C inside a source → back to the source list
                except Exception as exc:
                    _source_error_panel(ordered[p_idx]["name"], exc)
            continue

        if choice_idx == settings_idx:
            _settings_menu(_VERSION)
            continue

        # No selection (Esc on Home, now that Esc no longer picks the Exit
        # row): just redraw the home screen instead of falling through to the
        # quit path below, which used to treat *any* unmatched answer as "Exit".
        if not _home_choice_is_valid(choice_idx):
            continue

        # Exit
        # Leave the alternate screen exactly ONCE, before printing the goodbye:
        # the menu's Live already restored it, so a second ?1049l is what made
        # the last menu echo line reappear under the shell prompt (Konsole).
        leave_alt_screen()
        print_success(t("Goodbye!"))
        _clean_exit(0)


def main():
    """Application entry point: always leave a clean terminal behind.

    Renamed body ``_main`` keeps the home loop untouched while this wrapper
    guarantees that Ctrl-C (a normal way to close a TUI) or EOF restores the
    terminal and prints the goodbye — previously an uncaught KeyboardInterrupt
    dumped a Python traceback and left the alternate screen / mouse tracking
    enabled for the shell (another "weird thing when I close it").
    """
    for left in (2, 1, 0):
        try:
            return _main()
        except (KeyboardInterrupt, EOFError):
            try:
                leave_alt_screen()
                print_success(t("Goodbye!"))
            except Exception:
                pass
            _clean_exit(0)
        except Exception as exc:
            # One page that breaks must not close everything, nor show code.
            logsetup.log("".join(traceback.format_exception(
                type(exc), exc, exc.__traceback__)), logging.ERROR)
            if not left or not sys.stdin.isatty():
                raise
            try:
                leave_alt_screen()
                print_warning(t("Something went wrong on this page. "
                                "FreeFlix CLI goes back to the start."))
                pause()
            except (KeyboardInterrupt, EOFError):
                _clean_exit(0)


if __name__ == "__main__":
    try:
        main()
    except KeyboardInterrupt:
        print(f"\n{t('Goodbye!')}")
        _clean_exit(0)
