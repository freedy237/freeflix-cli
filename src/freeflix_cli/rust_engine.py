"""Optional bridge to the Rust engine (PyO3).

The bridge is automatic when the ``freeflix_engine`` extension is installed;
``FREEFLIX_RUST_ENGINE=0`` forces the Python scrapers. The callers catch every
error and fall back to Python, so a broken bridge can never empty the catalogue.

The extension returns JSON for the complex types; helpers here map them back
to the existing ``scraping.objects`` classes so the handlers do not change.
"""

from __future__ import annotations

import importlib
import json
import os

from .scraping.objects import (
    CoflixMovie,
    CoflixSeries,
    CoflixSeason,
    Episode,
    EpisodeAccess,
    FrenchStreamMovie,
    FrenchStreamSeason,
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
    except Exception:  # noqa: BLE001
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


def _search_results_from_raw(raw) -> list:
    out = []
    for r in raw or []:
        seasons = [
            {
                "n": s.get("n", i + 1),
                "url": s.get("url", ""),
                "poster": s.get("poster", ""),
            }
            for i, s in enumerate(r.get("seasons") or [])
        ]
        out.append(
            SearchResult(
                r.get("title", ""),
                r.get("url", ""),
                r.get("image", ""),
                list(r.get("genres") or []),
                seasons,
            )
        )
    return out


def _search_from_json(payload: str) -> list:
    return _search_results_from_raw(json.loads(payload))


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


def _player_from_json(p) -> Player:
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
    return Player(p.get("name", ""), p.get("url", ""), meta)


def _episodes_from_raw(raw) -> dict:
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
        episodes[lang] = [
            Episode(
                ep.get("title", ""),
                [_player_from_json(p) for p in ep.get("players") or []],
            )
            for ep in episodes_raw.get(lang) or []
        ]
    return episodes


def _season_from_json(payload: str) -> SamaSeason:
    raw = json.loads(payload)
    return SamaSeason(
        raw.get("title", ""),
        raw.get("url", ""),
        list(raw.get("languages") or []),
        _episodes_from_raw(raw),
    )


def _french_stream_search_from_json(payload: str):
    raw = json.loads(payload)
    return (
        _search_results_from_raw(raw.get("results") or []),
        bool(raw.get("has_more")),
    )


def _french_stream_content_from_json(payload: str):
    raw = json.loads(payload)
    kind = raw.get("kind")
    data = raw.get("data") or {}
    if kind == "movie":
        return FrenchStreamMovie(
            data.get("title", ""),
            data.get("url", ""),
            data.get("image", ""),
            list(data.get("genres") or []),
            [_player_from_json(p) for p in data.get("players") or []],
        )
    if kind == "season":
        return FrenchStreamSeason(
            data.get("title", ""),
            data.get("url", ""),
            _episodes_from_raw(data),
            data.get("image", ""),
        )
    raise ValueError(f"unknown French-Stream content kind: {kind!r}")


def _coflix_content_from_json(payload: str):
    raw = json.loads(payload)
    kind = raw.get("kind")
    data = raw.get("data") or {}
    if kind == "movie":
        return CoflixMovie(
            data.get("title", ""),
            data.get("url", ""),
            data.get("image", ""),
            list(data.get("genres") or []),
            data.get("year", "Unknown"),
            [_player_from_json(p) for p in data.get("players") or []],
        )
    if kind == "series":
        seasons = [
            SeasonAccess(s.get("title", ""), s.get("url", ""))
            for s in data.get("seasons") or []
        ]
        return CoflixSeries(
            data.get("title", ""),
            data.get("url", ""),
            data.get("image", ""),
            list(data.get("genres") or []),
            seasons,
        )
    raise ValueError(f"unknown Coflix content kind: {kind!r}")


def _coflix_season_from_json(payload: str):
    raw = json.loads(payload)
    episodes = [
        EpisodeAccess(e.get("title", ""), e.get("url", ""))
        for e in raw.get("episodes") or []
    ]
    return CoflixSeason(
        raw.get("title", ""),
        raw.get("url", ""),
        episodes,
    )


def _coflix_episode_from_json(payload: str):
    raw = json.loads(payload)
    return Episode(
        raw.get("title", ""),
        [_player_from_json(p) for p in raw.get("players") or []],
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


def coflix_search(query: str, origin: str):
    return _search_from_json(_require().coflix_search(query, origin))


def coflix_content(url: str, origin: str):
    return _coflix_content_from_json(_require().coflix_content(url, origin))


def coflix_season(url: str, origin: str):
    return _coflix_season_from_json(_require().coflix_season(url, origin))


def coflix_episode(url: str, origin: str):
    return _coflix_episode_from_json(_require().coflix_episode(url, origin))


def french_stream_search(query: str, page: int, origin: str):
    return _french_stream_search_from_json(
        _require().french_stream_search(query, int(page), origin)
    )


def french_stream_content(url: str, origin: str):
    return _french_stream_content_from_json(
        _require().french_stream_content(url, origin)
    )


def version():
    module = _module()
    return getattr(module, "version", lambda: None)()
