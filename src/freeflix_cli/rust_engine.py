"""Optional bridge to the Rust engine (PyO3).

The bridge is **opt-in** while it is being validated:

    FREEFLIX_RUST_ENGINE=1 freeflix

Without the flag, or when the ``freeflix_engine`` extension is not installed,
the TUI keeps using its Python scrapers. The callers catch every error and
fall back to Python, so a broken bridge can never empty the catalogue.

The extension returns JSON for the complex types; helpers here map them back
to the existing ``scraping.objects`` classes so the handlers do not change.
"""

from __future__ import annotations

import importlib
import json
import os

from .scraping.objects import (
    Episode,
    Player,
    SamaSeason,
    SamaSeries,
    SearchResult,
    SeasonAccess,
)

FLAG = "FREEFLIX_RUST_ENGINE"
_TRUTHY = {"1", "true", "yes", "on"}


def _module():
    """The compiled extension, or None when it is not installed."""
    try:
        return importlib.import_module("freeflix_engine")
    except Exception:
        return None


def enabled() -> bool:
    """Use Rust when the extension is installed unless explicitly disabled.

    ``FREEFLIX_RUST_ENGINE=0`` forces the Python engine; ``=1`` forces Rust when
    available (used by tests/dev). Unset means "auto".
    """
    raw = os.environ.get(FLAG)
    if raw is not None and raw.strip().lower() not in _TRUTHY:
        return False
    return _module() is not None


def _search_from_json(payload: str) -> list:
    raw = json.loads(payload)
    return [
        SearchResult(
            r.get("title", ""),
            r.get("url", ""),
            r.get("image", ""),
            list(r.get("genres") or []),
        )
        for r in (raw or [])
    ]


def _series_from_json(payload: str) -> SamaSeries:
    raw = json.loads(payload)
    seasons = [
        SeasonAccess(s.get("title", ""), s.get("url", ""))
        for s in (raw.get("seasons") or [])
    ]
    return SamaSeries(
        raw.get("title", ""),
        raw.get("url", ""),
        raw.get("image", ""),
        list(raw.get("genres") or []),
        seasons,
    )


def _season_from_json(payload: str) -> SamaSeason:
    raw = json.loads(payload)
    episodes_raw = raw.get("episodes") or {}
    languages = list(raw.get("languages") or [])

    # The Rust Season stores episodes in a BTreeMap, so JSON keys are sorted
    # alphabetically. Rebuild the dict in the site's language order: the TUI
    # language picker uses episodes.keys().
    ordered = []
    for lang in languages:
        if lang in episodes_raw and lang not in ordered:
            ordered.append(lang)
    for lang in episodes_raw:
        if lang not in ordered:
            ordered.append(lang)

    episodes = {}
    for lang in ordered:
        parsed_eps = []
        for ep in episodes_raw.get(lang) or []:
            players = []
            for p in ep.get("players") or []:
                slot_raw = p.get("slot")
                meta = {}
                if slot_raw:
                    slot = {}
                    for key in (
                        "ep",
                        "lecteur",
                        "mode",
                        "lien_id",
                        "jeton",
                        "season_url",
                        "host",
                        "dead",
                    ):
                        value = slot_raw.get(key)
                        if value is not None:
                            slot[key] = value
                    meta["slot"] = slot
                    if slot_raw.get("host"):
                        meta["host"] = slot_raw["host"]
                    if slot_raw.get("dead"):
                        meta["dead"] = True
                players.append(
                    Player(
                        p.get("name", ""),
                        p.get("url", ""),
                        meta,
                    )
                )
            parsed_eps.append(Episode(ep.get("title", ""), players))
        episodes[lang] = parsed_eps

    return SamaSeason(
        raw.get("title", ""),
        raw.get("url", ""),
        languages,
        episodes,
    )


def _require():
    module = _module()
    if module is None:
        raise RuntimeError("freeflix_engine is not installed")
    return module


def search(query: str, origin: str) -> list:
    return _search_from_json(_require().anime_sama_search(query, origin))


def series(url: str, origin: str) -> SamaSeries:
    return _series_from_json(_require().anime_sama_series(url, origin))


def season(url: str, origin: str) -> SamaSeason:
    return _season_from_json(_require().anime_sama_season(url, origin))


def resolve_signed(season_url: str, episode: int, lecteur: int, origin: str) -> str:
    return _require().anime_sama_resolve_signed(
        season_url, int(episode), int(lecteur), origin
    )


def version():
    module = _module()
    return getattr(module, "version", lambda: None)()
