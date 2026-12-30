"""
Tiny persistent HTTP cache for idempotent GETs (searches, episode/season lists,
metadata). NOT for stream resolution — those URLs are short-lived.

Design :
  • one small JSON file per URL under the user cache dir, keyed by a hash ;
  • TTL-based freshness (caller passes the TTL, 0 disables) ;
  • a `CachedResponse` shim so scrapers can treat a cache hit exactly like a
    curl_cffi response (`.text`, `.status_code`, `.json()`, `.raise_for_status()`)
    and their call sites stay unchanged.

Everything is best-effort : any I/O error just behaves as a cache miss, so the
cache can never break a fetch — at worst it re-downloads.
"""

from __future__ import annotations

import hashlib
import json
import os
import threading
import time
from pathlib import Path

from platformdirs import user_cache_dir

_DIR = Path(user_cache_dir("freeflix-cli", "PaulExplorer")) / "http"
DEFAULT_TTL = 3600  # 1 hour
_WRITING = threading.Lock()


class CachedResponse:
    """Minimal stand-in for a curl_cffi response served from the cache."""

    def __init__(self, text: str, status_code: int = 200):
        self.text = text
        self.status_code = status_code
        self.from_cache = True

    def json(self):
        return json.loads(self.text)

    def raise_for_status(self):
        return None  # only 200 bodies are ever cached


def _path(url: str) -> Path:
    h = hashlib.sha256(url.encode("utf-8")).hexdigest()
    return _DIR / f"{h}.json"


def get(url: str, ttl: int = DEFAULT_TTL) -> str | None:
    """Return the cached body for *url* if present and younger than *ttl*, else None."""
    if not ttl or ttl <= 0:
        return None
    try:
        with open(_path(url), encoding="utf-8") as f:
            rec = json.load(f)
    except (OSError, ValueError):
        return None
    if time.time() - rec.get("ts", 0) > ttl:
        return None
    return rec.get("text")


def store(url: str, text: str) -> None:
    """Persist *text* as the cached body for *url* (atomic, best-effort)."""
    p = _path(url)
    # A name of its own: two threads may store the same page at once.
    tmp = p.with_suffix(f".{os.getpid()}-{threading.get_ident()}.tmp")
    try:
        _DIR.mkdir(parents=True, exist_ok=True)
        with open(tmp, "w", encoding="utf-8") as f:
            json.dump({"url": url, "ts": time.time(), "text": text}, f, ensure_ascii=False)
        # Windows refuses to replace a file that another thread is replacing.
        with _WRITING:
            os.replace(tmp, p)
    except OSError:
        # Refused all the same (the page is being read): nothing stays behind.
        try:
            tmp.unlink()
        except OSError:
            pass


def clear() -> int:
    """Delete every cached entry. Returns how many files were removed."""
    n = 0
    try:
        for p in _DIR.glob("*.json"):
            try:
                p.unlink()
                n += 1
            except OSError:
                pass
    except OSError:
        pass
    return n


def stats() -> tuple[int, float]:
    """Return (entry_count, total_MB) for the cache — for the settings screen."""
    count = 0
    size = 0
    try:
        for p in _DIR.glob("*.json"):
            try:
                size += p.stat().st_size
                count += 1
            except OSError:
                pass
    except OSError:
        pass
    return count, size / (1024 * 1024)


# ── Eviction ──────────────────────────────────────────────────────────
# Nothing ever deleted expired entries before, so the cache grew unbounded
# (thousands of tiny .json files over months). prune() drops anything older
# than `max_age_s` and then, if still over `max_mb`, deletes the OLDEST files
# (by mtime) until back under the cap. Best-effort; runs in the background at
# startup so it never blocks launch.

MAX_AGE_S = 7 * 24 * 3600   # a week — well past any list/metadata TTL
MAX_MB = 50.0               # hard size cap for the whole HTTP cache


def prune(max_age_s: int = MAX_AGE_S, max_mb: float = MAX_MB) -> int:
    """Delete stale/oversized cache entries. Returns how many files were removed."""
    removed = 0
    now = time.time()
    kept: list[tuple[float, int, Path]] = []  # (mtime, size, path) for survivors
    try:
        entries = list(_DIR.glob("*.json"))
        # Left by a write that never ended.
        for p in _DIR.glob("*.tmp"):
            if now - p.stat().st_mtime > 3600:
                p.unlink()
    except OSError:
        return 0
    for p in entries:
        try:
            st = p.stat()
        except OSError:
            continue
        if now - st.st_mtime > max_age_s:
            try:
                p.unlink()
                removed += 1
            except OSError:
                pass
        else:
            kept.append((st.st_mtime, st.st_size, p))

    # Size cap: evict oldest-first until under max_mb.
    total = sum(s for _, s, _ in kept)
    limit = max_mb * 1024 * 1024
    if total > limit:
        for _mtime, size, p in sorted(kept):  # oldest mtime first
            if total <= limit:
                break
            try:
                p.unlink()
                removed += 1
                total -= size
            except OSError:
                pass
    return removed


def prune_async() -> None:
    """Fire prune() on a daemon thread so startup never waits on cache I/O."""
    threading.Thread(target=prune, name="freeflix-cache-prune", daemon=True).start()
