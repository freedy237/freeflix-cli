"""
Papystreaming — French movie/series catalog.

Papystreaming is a TMDB-based French site : every title lives at
``/movie/<tmdb_id>`` or ``/tv/<tmdb_id>``. Its own player is JS-rendered (not
scrapable without a browser), but since it hands us the TMDB id we resolve the
actual stream through the shared GoldenMS extractors (Vidlink/Hexa/…) — so this
source gives a clean **French search** on top of the proven resolvers.

``search()`` returns a list of dicts :
    {"title", "tmdb_id", "media_type" ("movie"|"tv"), "poster", "year"}
"""

from __future__ import annotations

import json
import re
import urllib.parse

from curl_cffi import requests as cffi_requests
from ..net_config import DNS_OPTIONS
from bs4 import BeautifulSoup
from .config import portals

# Portail hot-patchable (changement de miroir sans release), comme les
# autres scrapers — avec le domaine actuel en repli. Lu à chaque appel
# (pas à l'import) pour suivre les mises à jour distantes.
def _base() -> str:
    return portals.get("papystreaming", "https://papystreaming.fr").rstrip("/")


scraper = cffi_requests.Session(impersonate="chrome", curl_options=DNS_OPTIONS)

# True quand la dernière recherche a heurté le mur Cloudflare (plutôt qu'un
# vrai "aucun résultat") — le handler affiche la marche à suivre au lieu
# d'un panneau vide.
blocked_by_cloudflare = False

_YEAR = re.compile(r"\b(?:19|20)\d{2}\b")
_CARD = re.compile(r"/(movie|tv)/(\d+)(?:[/?#]|$)")


def _title_year(anchor, img) -> tuple[str, str]:
    """Clean title + year from a result card. The anchor text reads like
    'Film 8.2 Matrix 1999' ; the <img alt> holds the clean title."""
    raw = anchor.get_text(" ", strip=True)
    year_m = _YEAR.search(raw)
    year = year_m.group(0) if year_m else ""

    title = (img.get("alt") or "").strip() if img else ""
    if not title:
        # Fallback : strip the 'Film 8.2 ' / 'Série 6.1 ' prefix and the year.
        title = re.sub(r"^(?:Film|S[ée]rie)\s+[\d.]+\s*", "", raw)
        title = _YEAR.sub("", title).strip(" -·")
    return title, year


def _search_tmdb(base: str, query: str):
    """The historic TMDB front-end (``/movie/<id>`` cards)."""
    from .. import cloudflare
    try:
        r = cloudflare.cf_get(
            scraper,
            base + "/search?q=" + urllib.parse.quote(query),
            headers={"Referer": base + "/"},
            timeout=15,
        )
        if r is None:
            return [], False
        if cloudflare.is_blocked(r):
            return [], True
        r.raise_for_status()
    except Exception:
        return [], False

    soup = BeautifulSoup(r.text or "", "html.parser")
    results: list[dict] = []
    seen: set[tuple[str, str]] = set()

    for a in soup.find_all("a", href=True):
        m = _CARD.search(a["href"])
        if not m:
            continue
        media_type, tmdb_id = m.group(1), m.group(2)
        key = (media_type, tmdb_id)
        if key in seen:
            continue

        img = a.find("img")
        title, year = _title_year(a, img)
        if not title:
            continue

        poster = ""
        if img:
            poster = img.get("src") or img.get("data-src") or img.get("data-lazy-src") or ""
            if poster.startswith("//"):
                poster = "https:" + poster
            elif poster and not poster.startswith("http"):
                poster = base + "/" + poster.lstrip("/")

        seen.add(key)
        results.append({
            "title": title,
            "tmdb_id": int(tmdb_id),
            "media_type": media_type,
            "poster": poster,
            "year": year,
        })
    return results, False


# Live DLE mirrors of the brand (2026-12). The historic TMDB front-end
# (papystreaming.fr) is now behind a permanent Cloudflare "Attention
# required"; these two answer 200 and expose the classic DLE AJAX search.
# We only need their titles: streams are still resolved by GoldenMS.
_DLE_MIRRORS = (
    "https://papystreaming.group",
    "https://papystreaminghd.net",
)


def _dle_mirrors(base: str) -> list[str]:
    out = []
    for m in (base,) + _DLE_MIRRORS:
        m = (m or "").rstrip("/")
        if m and m not in out:
            out.append(m)
    return out


def _dle_search(base: str, query: str) -> list[tuple[str, str, str]]:
    """(title, year, url) rows from the mirror's AJAX search."""
    try:
        r = scraper.post(
            base + "/engine/ajax/search.php",
            data={"query": query, "story": query,
                  "do": "search", "subaction": "search"},
            headers={"Referer": base + "/",
                     "X-Requested-With": "XMLHttpRequest"},
            timeout=15,
        )
        if r.status_code != 200:
            return []
        body = r.text or ""
    except Exception:
        return []
    soup = BeautifulSoup(body, "html.parser")
    rows: list[tuple[str, str, str]] = []
    seen: set[str] = set()
    for a in soup.find_all("a", href=True):
        href = a["href"]
        if not re.search(r"/\d+-[^/]+\.html(?:$|\?)", href):
            continue
        if href in seen:
            continue
        heading = a.find(class_="searchheading") or a
        title = heading.get_text(" ", strip=True)
        if not title:
            continue
        title = re.sub(
            r"\s*\((?:s[ée]ries?|films?)(?:\s+tv)?\)\s*$", "", title,
            flags=re.I,
        ).strip()
        # DLE truncates long titles with "..."; they cannot be matched
        # reliably against Cinemeta, so drop them.
        if not title or "..." in title or " …" in title:
            continue
        year_m = _YEAR.search(title)
        year = year_m.group(0) if year_m else ""
        if year:
            title = re.sub(r"\s*\(?" + re.escape(year) + r"\)?\s*$", "", title).strip()
        if not title:
            continue
        # The endpoint also returns generic/popular rows when nothing
        # matches; keep only rows that actually contain every query token.
        want = _norm_title(query).split()
        words = _norm_title(title).split()
        if want and not all(tok in words for tok in want):
            continue
        url = href if href.startswith("http") else base + href
        seen.add(href)
        rows.append((title, year, url))
    return rows


def _norm_title(text: str) -> str:
    import unicodedata
    text = unicodedata.normalize("NFKD", text or "")
    text = "".join(ch for ch in text if not unicodedata.combining(ch))
    text = re.sub(r"[^a-z0-9]+", " ", text.lower()).strip()
    text = re.sub(r"^(?:the|le|la|les|un|une|des)\s+", "", text)
    return text


def _cinemeta_lookup(title: str, year: str):
    """TMDB id + media type for a DLE result (via Cinemeta, cached)."""
    from .. import httpcache
    key = f"papystreaming:cinemeta-v1:{_norm_title(title)}:{year or ''}"
    cached = httpcache.get(key, 6 * 3600)
    if cached is not None:
        try:
            data = json.loads(cached)
            if isinstance(data, dict):
                return data
        except Exception:
            pass

    def _detail(media_type: str, kind: str, mid: str,
                fallback_poster: str = ""):
        try:
            d = cffi_requests.get(
                "https://v3-cinemeta.strem.io/meta/" + media_type
                + "/" + str(mid) + ".json",
                timeout=10, impersonate="chrome",
                curl_options=DNS_OPTIONS,
            ).json().get("meta", {}) or {}
        except Exception:
            return None
        tmdb = d.get("moviedb_id")
        if not tmdb:
            return None
        out = {
            "tmdb_id": int(tmdb),
            "media_type": kind,
            "poster": d.get("poster") or fallback_poster,
        }
        try:
            httpcache.store(key, json.dumps(out))
        except Exception:
            pass
        return out

    want = _norm_title(title)
    fallback = None  # exact title, but the mirror's year disagrees (typo)
    for media_type, kind in (("movie", "movie"), ("series", "tv")):
        url = ("https://v3-cinemeta.strem.io/catalog/" + media_type
               + "/top/search=" + urllib.parse.quote(title) + ".json")
        try:
            r = cffi_requests.get(url, timeout=10, impersonate="chrome",
                                  curl_options=DNS_OPTIONS)
            metas = r.json().get("metas", []) or []
        except Exception:
            continue
        for m in metas:
            cand = _norm_title(m.get("name") or "")
            # Cinemeta often adds/omits a leading article ("The Matrix
            # Resurrections" vs "Matrix Resurrections"); accept prefix forms.
            if not cand or not (cand == want or cand.startswith(want + " ")
                                or want.startswith(cand + " ")):
                continue
            rel = str(m.get("releaseInfo") or m.get("year") or "")
            mid = m.get("id")
            if not mid:
                continue
            if year and year in rel:
                got = _detail(media_type, kind, mid,
                              m.get("poster") or "")
                if got:
                    return got
            elif fallback is None:
                fallback = (media_type, kind, mid, m.get("poster") or "")
    if fallback:
        return _detail(*fallback)
    return None

def _enrich_dle(rows: list[tuple[str, str, str]]) -> list[dict]:
    """Attach tmdb_id/media_type to DLE rows, dropping unplayable ones."""
    import json  # local: keeps module import light
    from concurrent.futures import ThreadPoolExecutor
    rows = rows[:8]
    with ThreadPoolExecutor(max_workers=min(4, max(1, len(rows)))) as pool:
        metas = list(pool.map(lambda row: _cinemeta_lookup(row[0], row[1]), rows))
    results: list[dict] = []
    seen: set[tuple[str, int]] = set()
    for (title, year, _url), meta in zip(rows, metas):
        if not meta:
            continue
        key = (meta["media_type"], int(meta["tmdb_id"]))
        if key in seen:
            continue
        seen.add(key)
        results.append({
            "title": title,
            "tmdb_id": int(meta["tmdb_id"]),
            "media_type": meta["media_type"],
            "poster": meta.get("poster") or "",
            "year": year,
        })
    return results


def search(query: str) -> list[dict]:
    """Search Papystreaming. Returns [] on any network/parse error."""
    global blocked_by_cloudflare
    blocked_by_cloudflare = False
    base = _base()

    results, blocked = _search_tmdb(base, query)
    if results:
        return results

    # The historic front-end is dead: use the live DLE mirrors. Their titles
    # are resolved to TMDB ids through Cinemeta so GoldenMS can fetch streams.
    any_answer = False
    for mirror in _dle_mirrors(base):
        # Even the configured base may be a live DLE mirror (the historical
        # TMDB route above is a different endpoint), so try its AJAX search.
        rows = _dle_search(mirror, query)
        if rows:
            any_answer = True
            enriched = _enrich_dle(rows)
            if enriched:
                return enriched
    if not any_answer:
        blocked_by_cloudflare = bool(blocked)
    return []
