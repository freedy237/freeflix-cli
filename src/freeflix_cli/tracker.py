import contextlib
import copy
import json
import os
import shutil
import tempfile
import time
from datetime import datetime
from pathlib import Path
from typing import Optional, Dict, Any
from platformdirs import user_data_dir
from urllib.parse import urlparse
from .i18n import t
from .skip import episode_number


@contextlib.contextmanager
def _shared_lock(path: Path, patience: float = 2.0):
    """Lock shared with the desktop app, which writes the same file.

    A frozen program must not block the other one: after `patience` seconds
    the save goes on without the lock.
    """
    try:
        handle = open(path, "a+b")
    except OSError:
        yield
        return
    try:
        if os.name == "nt":
            import msvcrt

            def lock():
                handle.seek(0)
                msvcrt.locking(handle.fileno(), msvcrt.LK_NBLCK, 1)

            def unlock():
                handle.seek(0)
                msvcrt.locking(handle.fileno(), msvcrt.LK_UNLCK, 1)
        else:
            import fcntl

            def lock():
                fcntl.flock(handle, fcntl.LOCK_EX | fcntl.LOCK_NB)

            def unlock():
                fcntl.flock(handle, fcntl.LOCK_UN)

        held = False
        end = time.monotonic() + patience
        while not held:
            try:
                lock()
                held = True
            except OSError:
                if time.monotonic() >= end:
                    break
                time.sleep(0.02)
        try:
            yield
        finally:
            if held:
                with contextlib.suppress(OSError):
                    unlock()
    finally:
        handle.close()


def _merge_changes(base: Dict[str, Any], ours: Dict[str, Any], disk: Dict[str, Any]) -> Dict[str, Any]:
    """What is on disk, plus what changed here between `base` and `ours`."""
    merged = dict(disk)
    for key in {**base, **ours}:
        if key not in ours:
            merged.pop(key, None)
            continue
        mine, before, theirs = ours[key], base.get(key), disk.get(key)
        if key in base and mine == before:
            continue
        if isinstance(mine, dict) and isinstance(theirs, dict):
            before = before if isinstance(before, dict) else {}
            table = dict(theirs)
            for name in before:
                if name not in mine:
                    table.pop(name, None)
            for name, value in mine.items():
                if name not in before or before[name] != value:
                    table[name] = value
            merged[key] = table
        elif key in ("watched_episodes", "watch_events") and isinstance(theirs, list):
            before = before if isinstance(before, list) else []
            # Only ever added to: what is new here goes after what is there.
            known = {json.dumps(item, sort_keys=True) for item in before + theirs}
            merged[key] = theirs + [
                item for item in mine if json.dumps(item, sort_keys=True) not in known
            ]
        else:
            merged[key] = mine
    return merged


class ProgressTracker:
    # The file as last read or written: what differs from it was changed here.
    _base: Dict[str, Any] = {}
    _seen = None

    def __init__(self):
        self.app_name = "AutoFlixCLI"
        self.app_author = "PaulExplorer"
        self.data_dir = Path(user_data_dir(self.app_name, self.app_author))
        self.data_file = self.data_dir / "progress.json"

        self.data = self._load_data()
        self._remember()

    # Container keys whose shape the rest of the code assumes. A manual edit,
    # an old version or a downgrade can leave e.g. history as a list; rather
    # than crashing on the next `.get()` (the Home dashboard is outside any
    # try), drop the malformed key and let the default be recreated.
    _CONTAINERS = {
        "history": dict,
        "followed_series": dict,
        "episode_positions": dict,
        "episode_durations": dict,
        "watched_episodes": list,
        "watch_events": list,
        "search_history": list,
        "cf_clearance": dict,
        "anilist_mappings": dict,
    }

    def _load_data(self) -> Dict[str, Any]:
        """Load progress data from JSON file, tolerating a wrong shape."""
        if not self.data_file.exists():
            return {}

        try:
            with open(self.data_file, "r", encoding="utf-8") as f:
                data = json.load(f)
        except OSError:
            return {}
        except ValueError:
            self._keep_aside()
            return {}
        if not isinstance(data, dict):
            self._keep_aside()
            return {}
        for key, typ in self._CONTAINERS.items():
            if key in data and not isinstance(data[key], typ):
                data.pop(key, None)
        return data

    def _keep_aside(self):
        """An unreadable file is about to be replaced: keep it, it holds the
        whole history."""
        with contextlib.suppress(OSError):
            if self.data_file.stat().st_size:
                shutil.copy2(self.data_file,
                             self.data_file.with_name("progress.broken.json"))

    def _stamp(self):
        try:
            stat = os.stat(self.data_file)
        except OSError:
            return None
        return (stat.st_mtime_ns, stat.st_size, stat.st_ino)

    def _remember(self):
        """The file and the memory are the same at this moment."""
        self._base = copy.deepcopy(self.data)
        self._seen = self._stamp()

    def _take_in(self):
        """Take in what the desktop app wrote meanwhile, keeping our changes."""
        stamp = self._stamp()
        if stamp in (None, self._seen):
            return
        disk = self._load_data()
        if disk:
            merged = _merge_changes(self._base, self.data, disk)
            self.data.clear()
            self.data.update(merged)
            self._base, self._seen = copy.deepcopy(disk), stamp

    def _save_data(self):
        self.data_dir.mkdir(parents=True, exist_ok=True)
        with _shared_lock(self.data_dir / "progress.lock"):
            self._take_in()
            self._write_data()
            self._remember()

    def _write_data(self):
        """
        Save progress data ATOMICALLY: write to a temp file in the same dir then
        os.replace() it over the real file. A crash/power-loss mid-write can no
        longer corrupt progress.json (which held ALL history + settings).
        """
        try:
            fd, tmp = tempfile.mkstemp(dir=self.data_dir, prefix=".progress-", suffix=".tmp")
            try:
                with os.fdopen(fd, "w", encoding="utf-8") as f:
                    json.dump(self.data, f, indent=4, ensure_ascii=False)
                    f.flush()
                    os.fsync(f.fileno())
                os.replace(tmp, self.data_file)   # atomic on POSIX & Windows
            except Exception:
                try:
                    os.unlink(tmp)
                except OSError:
                    pass
                raise
        except OSError as e:
            print(f"{t('Warning: Could not save progress:')} {e}")

    def _to_relative(self, url: str) -> str:
        """Convert an absolute URL to a relative path."""
        if not url:
            return ""
        try:
            parsed = urlparse(url)
            # Only convert standard web URLs to relative paths.
            # Custom schemes like 'anilist:', 'tmdb:', 'imdb:' should be kept as is.
            if parsed.scheme in ["http", "https"]:
                path = parsed.path
                if parsed.query:
                    path += "?" + parsed.query
                return path
            return url  # Keep custom schemes or relative paths as is
        except Exception:
            return url

    def save_progress(
        self,
        provider: str,
        series_title: str,
        season_title: str,
        episode_title: str,
        series_url: str,
        season_url: str,
        episode_url: str,
        logo_url: Optional[str] = None,
    ):
        """
        Save the progress for a specific episode.

        Args:
            provider: The name of the provider (e.g., 'Anime-Sama').
            series_title: Title of the series.
            season_title: Title of the season.
            episode_title: Title of the episode (e.g., 'Episode 1').
            series_url: URL of the series page.
            season_url: URL of the season page.
            episode_url: URL of the episode page or player.
            logo_url: Optional URL for the series cover image.
        """
        if "history" not in self.data:
            self.data["history"] = {}

        # Convert URLs to relative paths (except logo which is external)
        series_rel = self._to_relative(series_url)
        season_rel = self._to_relative(season_url)
        episode_rel = self._to_relative(episode_url)

        # Update specific series progress
        key = f"{provider}|{series_title}"
        if not logo_url:
            # Some pages do not give it again: the poster known stays.
            logo_url = (self.data["history"].get(key) or {}).get("logo_url")
        entry = {
            "provider": provider,
            "series_title": series_title,
            "season_title": season_title,
            "episode_title": episode_title,
            "series_url": series_rel,
            "season_url": season_rel,
            "episode_url": episode_rel,
            "last_watched": datetime.now().isoformat(),
            "logo_url": logo_url,
        }
        self.data["history"][key] = entry
        self._note_followed(provider, series_title, season_title, episode_title)

        # Update last global watched for "Quick Resume"
        self.data["last_watched_global"] = entry

        self._save_data()

    def get_last_global(self) -> Optional[Dict[str, Any]]:
        """Get the absolute last thing watched."""
        return self.data.get("last_watched_global")

    def get_series_progress(
        self, provider: str, series_title: str
    ) -> Optional[Dict[str, Any]]:
        """Get the last progress for a specific series."""
        if "history" not in self.data:
            return None
        return self.data["history"].get(f"{provider}|{series_title}")

    # ── Followed series (planning "Suivre", no episode required) ─────
    def get_followed_series(self) -> list[Dict[str, Any]]:
        data = self.data.get("followed_series") or {}
        return list(data.values()) if isinstance(data, dict) else []

    def is_following(self, provider: str, series_title: str) -> bool:
        key = f"{provider}|{series_title}"
        return key in (self.data.get("followed_series") or {})

    def follow_series(self, provider: str, series_title: str, series_url: str,
                      season_url: str = "", logo_url: str = "",
                      last_season: str = "", last_episode_num: int = 0,
                      last_episode_title: str = ""):
        key = f"{provider}|{series_title}"
        followed = self.data.setdefault("followed_series", {})
        followed[key] = {
            "provider": provider,
            "title": series_title,
            "series_url": series_url,
            "season_url": season_url,
            "logo_url": logo_url,
            "last_season": last_season,
            "last_episode_num": int(last_episode_num or 0),
            "last_episode_title": last_episode_title,
            "added_at": datetime.now().isoformat(),
        }
        self._save_data()

    def unfollow_series(self, provider: str, series_title: str):
        followed = self.data.get("followed_series") or {}
        if followed.pop(f"{provider}|{series_title}", None) is not None:
            self._save_data()

    def update_followed_progress(self, provider: str, series_title: str,
                                 season_title: str, episode_title: str):
        """Keep the follow baseline in sync when an episode is watched."""
        if self._note_followed(provider, series_title, season_title,
                               episode_title):
            self._save_data()

    def _note_followed(self, provider: str, series_title: str,
                       season_title: str, episode_title: str) -> bool:
        """The same without writing the file; False when it is not followed."""
        followed = self.data.get("followed_series") or {}
        entry = followed.get(f"{provider}|{series_title}")
        if not isinstance(entry, dict):
            return False
        entry["last_season"] = season_title
        entry["last_episode_title"] = episode_title
        entry["last_episode_num"] = episode_number(str(episode_title or "")) or 0
        return True

    def get_history(self) -> list[Dict[str, Any]]:
        """Get all history entries sorted by last_watched (descending)."""
        self._take_in()
        if "history" not in self.data:
            return []

        entries = list(self.data["history"].values())
        # Parse date and sort — but one corrupted entry (missing/invalid
        # last_watched) must never crash the Home screen or the History menu.
        def _when(entry):
            try:
                return datetime.fromisoformat(entry["last_watched"])
            except (KeyError, ValueError, TypeError):
                return datetime.min
        entries.sort(key=_when, reverse=True)
        return entries

    def delete_history_item(self, provider: str, series_title: str):
        """Delete a specific history entry."""
        if "history" not in self.data:
            return

        key = f"{provider}|{series_title}"
        if key in self.data["history"]:
            del self.data["history"][key]

            # If this was the last global watched, we might want to clear it or find the next one
            # For simplicity, we just check if it matches and clear it
            last_global = self.data.get("last_watched_global")
            if (
                last_global
                and last_global.get("provider") == provider
                and last_global.get("series_title") == series_title
            ):
                self.data["last_watched_global"] = None

            self._save_data()

    # --- AniList Integration ---

    def get_anilist_token(self) -> Optional[str]:
        """Get the stored AniList token."""
        return self.data.get("anilist_token")

    def set_anilist_token(self, token: str):
        """Save the AniList token."""
        self.data["anilist_token"] = token
        self._save_data()

    # --- Language Preferences ---

    def get_language(self) -> Optional[str]:
        return self.data.get("language")

    def set_language(self, lang_code: str):
        self.data["language"] = lang_code
        self._save_data()

    # Anime content language ('fr' = VF/VOSTFR sources, 'en' = VO/sub
    # sources). Chosen first on the very first launch, before the
    # interface language, and used to filter the anime sources.
    def get_anime_language(self) -> Optional[str]:
        return self.data.get("anime_language")

    def set_anime_language(self, lang_code: str):
        self.data["anime_language"] = lang_code
        self._save_data()

    # Poster display for anime covers in the terminal (SIXEL only) :
    #   "sixel" → sharpest renderer, the default and only engine
    #   "sixel" → force sixel (photo quality ; needs Konsole Sixel enabled)
    #   "off"   → never draw posters
    def get_poster_mode(self) -> str:
        """Poster renderer: "auto" (sixel, else chafa blocks), "sixel",
        "chafa", or "off".

        Old configs stored "blocks": that maps to "chafa" (same renderer).
        """
        mode = str(self.data.get("poster_mode") or "auto").lower()
        if mode == "blocks":
            mode = "chafa"
        if mode not in ("auto", "sixel", "chafa", "off"):
            mode = "auto"
        return mode

    def set_poster_mode(self, mode: str):
        mode = str(mode).lower()
        if mode == "blocks":
            mode = "chafa"
        self.data["poster_mode"] = (
            mode if mode in ("auto", "sixel", "chafa", "off") else "auto")
        self._save_data()

    # Icon style : "emoji" (default, universal) or "nerd" (needs a Nerd Font
    # selected in the terminal). Used by icons.icon().
    def get_icon_style(self) -> str:
        return self.data.get("icon_style", "emoji")

    def set_icon_style(self, style: str):
        self.data["icon_style"] = style
        self._save_data()

    def get_last_server(self) -> str:
        """Name of the last stream server/host the user picked (e.g. 'vidmoly'),
        so the player menu can pre-select it next time."""
        return self.data.get("last_server", "")

    def set_last_server(self, name: str):
        if name:
            self.data["last_server"] = name
            self._save_data()

    # Cloudflare cf_clearance fallback, per host. Stored as
    #   {"coflix.cymru": {"token": "...", "ua": "..."}}
    # The UA must match the browser that obtained the cookie (cf_clearance
    # is bound to IP + User-Agent).
    def get_cf_clearance(self, host: str) -> Optional[dict]:
        return (self.data.get("cf_clearance") or {}).get(host)

    def set_cf_clearance(self, host: str, token: str, ua: Optional[str] = None):
        d = self.data.setdefault("cf_clearance", {})
        d[host] = {"token": token, "ua": ua}
        self._save_data()

    def clear_cf_clearance(self, host: Optional[str] = None):
        if host:
            (self.data.get("cf_clearance") or {}).pop(host, None)
        else:
            self.data["cf_clearance"] = {}
        self._save_data()

    def get_network_proxy(self) -> str:
        """Optional HTTP(S) proxy for outbound scraping requests.

        ycnapi (Match) refuses the stream endpoint for some networks while
        keeping the catalogue open ("Sorry, you have been blocked" — Cloudflare
        WAF). A proxy is then the ONLY way to reach it: this setting routes the
        scraper requests through it. Empty = system/environment default.
        """
        return str(self.data.get("network_proxy", "") or "")

    def set_network_proxy(self, url: str):
        self.data["network_proxy"] = (url or "").strip()
        self._save_data()

    # Version for which post-upgrade migrations last ran. Lets the first
    # launch after an upgrade install new deps / clean up removed features.
    def get_last_setup_version(self) -> Optional[str]:
        return self.data.get("last_setup_version")

    def set_last_setup_version(self, version: str):
        self.data["last_setup_version"] = version
        self._save_data()

    # Analyse each player's resolutions + bitrate before showing the menu
    # (adds a short network probe ; the user can turn it off for speed).
    def get_analyze_players(self) -> bool:
        return self.data.get("analyze_players", True)

    def set_analyze_players(self, on: bool):
        self.data["analyze_players"] = bool(on)
        self._save_data()

    # Offer external-subtitle search before playback (on every source).
    def get_subtitle_search(self) -> bool:
        # Off by default — opt-in from Settings.
        return self.data.get("subtitle_search", False)

    def set_subtitle_search(self, on: bool):
        self.data["subtitle_search"] = bool(on)
        self._save_data()

    def get_disk_cache(self) -> bool:
        # Aggressive DISK buffering for mpv (buffers far ahead onto disk instead
        # of the modest 120s RAM cache). On by default.
        return self.data.get("disk_cache", True)

    def set_disk_cache(self, on: bool):
        self.data["disk_cache"] = bool(on)
        self._save_data()

    # --- Player Preferences ---

    def get_player(self) -> Optional[str]:
        return self.data.get("player")

    def set_player(self, player_code: str):
        self.data["player"] = player_code
        self._save_data()

    def get_match_player(self) -> Optional[str]:
        """Player override for live Match streams (mpv/vlc), or None."""
        return self.data.get("match_player")

    def set_match_player(self, player_code: str):
        self.data["match_player"] = player_code
        self._save_data()

    # --- Theme preference ---

    def get_theme(self) -> str:
        return self.data.get("theme", "noir")

    def set_theme(self, name: str):
        self.data["theme"] = name
        self._save_data()

    # --- Watch stats (episodes/day, by provider, by genre) ---

    def record_watch(self, provider: str, series_title: str, genres=None):
        """Append a lightweight watch event for the stats dashboard."""
        if "watch_events" not in self.data:
            self.data["watch_events"] = []
        self.data["watch_events"].append(
            {
                "ts": datetime.now().isoformat(),
                "provider": provider,
                "series": series_title,
                "genres": list(genres) if genres else [],
            }
        )
        # Keep the log bounded (last 5000 events is plenty).
        if len(self.data["watch_events"]) > 5000:
            self.data["watch_events"] = self.data["watch_events"][-5000:]
        self._save_data()

    def get_stats(self) -> Dict[str, Any]:
        """Compute aggregate viewing stats from the watch event log."""
        events = self.data.get("watch_events", [])
        total = len(events)
        stats = {
            "total": total,
            "today": 0,
            "this_week": 0,
            "this_month": 0,
            "by_provider": {},
            "by_genre": {},
            "by_day": {},
            "top_series": {},
            "streak": 0,
        }
        if not events:
            return stats

        now = datetime.now()
        today = now.date()
        days_seen = set()

        for e in events:
            try:
                ts = datetime.fromisoformat(e["ts"])
            except (KeyError, ValueError, TypeError):
                continue
            d = ts.date()
            days_seen.add(d)
            delta = (today - d).days
            if delta == 0:
                stats["today"] += 1
            if delta < 7:
                stats["this_week"] += 1
            if delta < 30:
                stats["this_month"] += 1

            prov = e.get("provider", "?")
            stats["by_provider"][prov] = stats["by_provider"].get(prov, 0) + 1
            for g in e.get("genres", []):
                g = g.strip()
                if g:
                    stats["by_genre"][g] = stats["by_genre"].get(g, 0) + 1
            ser = e.get("series", "?")
            stats["top_series"][ser] = stats["top_series"].get(ser, 0) + 1
            stats["by_day"][d.isoformat()] = stats["by_day"].get(d.isoformat(), 0) + 1

        # Current consecutive-day streak ending today (or yesterday).
        streak = 0
        from datetime import timedelta
        cur = today
        if cur not in days_seen:
            cur = today - timedelta(days=1)
        while cur in days_seen:
            streak += 1
            cur = cur - timedelta(days=1)
        stats["streak"] = streak
        return stats

    # --- Nvidia PRIME offload for hybrid Linux laptops ---

    def get_nvidia_offload(self) -> str:
        """One of 'auto' (detect via nvidia-smi), 'on', 'off'. Default: auto."""
        val = self.data.get("nvidia_offload", "auto")
        return val if val in ("auto", "on", "off") else "auto"

    def set_nvidia_offload(self, val: str):
        if val not in ("auto", "on", "off"):
            val = "auto"
        self.data["nvidia_offload"] = val
        self._save_data()

    # --- Parallel download workers (1..4) ---

    def get_parallel_downloads(self) -> int:
        try:
            n = int(self.data.get("parallel_downloads", 1))
        except (TypeError, ValueError):
            n = 1
        return max(1, min(4, n))

    def set_parallel_downloads(self, n: int):
        try:
            n = int(n)
        except (TypeError, ValueError):
            n = 1
        self.data["parallel_downloads"] = max(1, min(4, n))
        self._save_data()

    # --- OpenSubtitles API Key (free, requires registration at opensubtitles.com) ---

    def get_opensubtitles_key(self) -> Optional[str]:
        return self.data.get("opensubtitles_api_key")

    def set_opensubtitles_key(self, key: str):
        self.data["opensubtitles_api_key"] = key
        self._save_data()

    # --- Download Quality Preference ---

    def get_download_quality(self) -> str:
        """'auto' ou une hauteur en px ('1080', '720', '480', '2160'…).
        Defaults to 'auto'."""
        return self.data.get("download_quality", "auto")

    def set_download_quality(self, q: str):
        q = str(q or "auto").strip().lower().removesuffix("p")
        if q != "auto" and not (q.isdigit() and 144 <= int(q) <= 4320):
            q = "auto"
        self.data["download_quality"] = q
        self._save_data()

    # --- Episode position (resume mid-episode) ---

    def get_episode_position(self, key: str) -> Optional[float]:
        positions = self.data.get("episode_positions", {})
        val = positions.get(key)
        try:
            return float(val) if val is not None else None
        except (TypeError, ValueError):
            return None

    def set_episode_position(self, key: str, seconds: float):
        if "episode_positions" not in self.data:
            self.data["episode_positions"] = {}
        self.data["episode_positions"][key] = float(seconds)
        self._save_data()

    def clear_episode_position(self, key: str):
        if key in (self.data.get("episode_positions") or {}):
            self.data["episode_positions"].pop(key, None)
            self._save_data()

    def get_episode_duration(self, key: str) -> Optional[float]:
        """Total runtime (seconds) last seen for an episode, if known — used to
        draw a real progress bar on the home screen."""
        val = self.data.get("episode_durations", {}).get(key)
        try:
            return float(val) if val is not None else None
        except (TypeError, ValueError):
            return None

    def set_episode_duration(self, key: str, seconds: float):
        if not seconds or seconds <= 0:
            return
        known = self.data.setdefault("episode_durations", {})
        # The length does not change while the episode plays: the whole file
        # is not written again every time.
        before = known.get(key)
        if isinstance(before, (int, float)) and abs(before - seconds) < 1:
            return
        known[key] = float(seconds)
        self._save_data()

    # --- Search history (most-recent-first, deduped, capped) ---
    def add_search_query(self, query: str, cap: int = 12):
        q = (query or "").strip()
        if not q or q.lower() == "exit":
            return
        hist = self.data.get("search_history", [])
        hist = [h for h in hist if h.lower() != q.lower()]
        hist.insert(0, q)
        self.data["search_history"] = hist[:cap]
        self._save_data()

    def get_search_history(self) -> list:
        return self.data.get("search_history", [])

    # --- Custom accent colour (overlays the active theme) ---
    def get_custom_accent(self) -> str:
        return self.data.get("custom_accent", "")

    def set_custom_accent(self, hex_or_name: str):
        self.data["custom_accent"] = (hex_or_name or "").strip()
        self._save_data()

    # --- Watched episodes (for the ✓ badge in episode lists) ---
    def mark_episode_watched(self, key: str):
        if not key:
            return
        seen = self.data.setdefault("watched_episodes", [])
        if key not in seen:
            seen.append(key)
            self._save_data()

    def is_episode_watched(self, key: str) -> bool:
        return key in self.data.get("watched_episodes", [])

    # ── "Nouveautés" seen markers ────────────────────────────────────
    # An item is identified by series + season + latest episode. Dismissing
    # it stores that exact key, so a LATER episode changes the key and the
    # show comes back in New releases.
    def get_seen_releases(self) -> set[str]:
        return set(self.data.get("seen_releases", []) or [])

    def mark_release_seen(self, key: str):
        if not key:
            return
        seen = self.data.setdefault("seen_releases", [])
        if key not in seen:
            seen.append(key)
            # bound the list so it cannot grow forever on long installs
            if len(seen) > 500:
                del seen[:len(seen) - 500]
            self._save_data()

    def get_anilist_mapping(
        self, provider: str, series_title: str, season_title: Optional[str] = None
    ) -> Optional[int]:
        """Get the AniList media ID for a given series and season."""
        if "anilist_mappings" not in self.data:
            return None

        # Try specific season mapping first if provided
        if season_title:
            key = f"{provider}|{series_title}|{season_title}"
            if key in self.data["anilist_mappings"]:
                return self.data["anilist_mappings"][key]

        # Fallback to series-only mapping (legacy support or if no season provided)
        # However, for fixing the bug, we might want to be stricter?
        # Let's keep fallback only if season_title is NOT provided.
        if not season_title:
            key = f"{provider}|{series_title}"
            return self.data["anilist_mappings"].get(key)

        return None

    def set_anilist_mapping(
        self,
        provider: str,
        series_title: str,
        media_id: int,
        season_title: Optional[str] = None,
    ):
        """Save the mapping between a series and an AniList media ID."""
        if "anilist_mappings" not in self.data:
            self.data["anilist_mappings"] = {}

        if season_title:
            key = f"{provider}|{series_title}|{season_title}"
        else:
            key = f"{provider}|{series_title}"

        self.data["anilist_mappings"][key] = media_id
        self._save_data()


# Global instance
tracker = ProgressTracker()
