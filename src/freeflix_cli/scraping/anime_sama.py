from __future__ import annotations

from curl_cffi import requests as cffi_requests
from .objects import SearchResult, SamaSeason, SamaSeries, SeasonAccess, Episode
from .utils import (
    ANIME_SAMA_SIGNED_SENTINEL,
    parse_episodes_from_js, parse_html, clean_text, cacheable_body,
    load_origin as resilient_origin, store_origin, remove_origin,
)
from ..net_config import DNS_OPTIONS
from .. import httpcache
from . import resilient
from .. import rust_engine as _rust
from random import randint
import re
import urllib.parse

website_origin = ""

scraper = cffi_requests.Session(impersonate="chrome", curl_options=DNS_OPTIONS)

from .. import cloudflare  # noqa: E402 (deliberate late import — order matters)


def _get(url, cache_ttl=0, cache_key=None, **kw):
    """
    GET that rides a cf_clearance cookie if set, and — on a Cloudflare block
    — asks FlareSolverr to auto-solve the challenge, then retries once.

    When *cache_ttl* > 0 the (successful) body is served from / stored in the
    persistent HTTP cache — used for catalogue reads (search, series, seasons)
    that don't change minute-to-minute, so repeat browsing is instant.
    *cache_key* overrides the cache identity when the real URL carries a
    random cache-buster (e.g. episodes.js?filever=…) that must be ignored.
    """
    from .. import httpcache

    ckey = cache_key or url
    if cache_ttl:
        hit = httpcache.get(ckey, cache_ttl)
        if hit is not None:
            return httpcache.CachedResponse(hit)

    base_headers = kw.pop("headers", {})
    kw.setdefault("timeout", 20)  # never hang on a dead host

    # Route through the shared cascade (retries + plain request + DoH) instead
    # of calling scraper.get() directly. Without it a transient DNS/connection
    # hiccup on anime-sama.to made the WHOLE source look dead ("Could not
    # connect"), even though the site answers fine a second later / via DoH.
    # cf_get also carries the cf_clearance cookie and FlareSolverr retry.
    resp = cloudflare.cf_get(scraper, url, headers=base_headers, **kw)
    if (cache_ttl and getattr(resp, "status_code", None) == 200
            and cacheable_body(resp.text)):
        httpcache.store(ckey, resp.text)
    return resp

# info_class = "mt-0.5 text-gray-300 font-medium text-xs truncate"
info_class = "info-value"


from .config import portals  # noqa: E402 (deliberate late import — order matters)


# 2026-12-14: the official Anime-Sama is anime-sama.tv. The official status
# page (anime-sama.pw) explicitly lists animes-sama.fr / animesama.* as
# IMPOSTOR sites; the old .pw/.to/.si domains only show a transfer or status
# page. A cached origin (24 h) may therefore point at an impostor or a
# transfer URL: validate it against the official hosts and self-heal instead
# of serving a whole session with no catalogue.
_FALLBACK_ORIGIN = "https://anime-sama.tv"
# The official status page always carries the current "Accéder à Anime-Sama"
# link. It is only consulted when the configured origin fails, so a future
# domain move is picked up without a release.
_DISCOVERY_ORIGIN = "https://anime-sama.pw"
_OFFICIAL_HOSTS = (
    "anime-sama.tv",
    "anime-sama.to",
    "anime-sama.si",
    "anime-sama.org",
)


def _origin_usable(origin: str) -> bool:
    """True when *origin* is an OFFICIAL catalogue host (not a transfer page).

    animes-sama.fr is NOT official: it is listed by the site's own status page
    as an impostor. Keeping it here made every new install search a fake site.
    """
    low = (origin or "").strip().lower()
    if not low.startswith(("http://", "https://")):
        return False
    try:
        host = (urllib.parse.urlsplit(low).hostname or "").lower()
    except Exception:
        return False
    if host not in _OFFICIAL_HOSTS:
        return False
    return not any(bad in low for bad in ("/transfert", "/transfer"))


def _discover_origin() -> str:
    """Follow the official status page to the current catalogue domain."""
    try:
        r = cloudflare.cf_get(scraper, _DISCOVERY_ORIGIN + "/", timeout=20)
        if r is None or getattr(r, "status_code", 0) != 200:
            return ""
        soup = parse_html(r.text or "")
        link = ""
        for a in soup.find_all("a", href=True):
            label = a.get_text(" ", strip=True).lower()
            if "acc" in label and "anime" in label:
                link = str(a["href"])
                break
        if not link.startswith("http"):
            return ""
        r2 = cloudflare.cf_get(scraper, link, timeout=20)
        if r2 is None:
            return ""
        final = str(getattr(r2, "url", "") or link)
        if _origin_usable(final):
            return final.rstrip("/")
        # The status link often lands on a /transfert page whose body names
        # the new domain (e.g. anime-sama.tv). Prefer .tv, then any official.
        body = r2.text or ""
        found = re.findall(
            r'https?://[a-z0-9.-]*anime-sama\.[a-z]{2,}(?:/[^\s"\'<>]*)?',
            body, re.I)
        usable = [u.rstrip("/") for u in found if _origin_usable(u)]
        if usable:
            for u in usable:
                if "anime-sama.tv" in u:
                    return u
            return usable[0]
    except Exception:
        pass
    return ""


def get_website_url(portal=None):
    global website_origin

    if portal is None:
        # Read at call time: the remote source_portal.jsonc may update the
        # mirror after import (the old default argument was frozen).
        portal = portals.get("anime-sama") or _FALLBACK_ORIGIN

    if website_origin and _origin_usable(website_origin):
        return website_origin
    website_origin = ""

    # Cached settled mirror (24 h) — skips the 2-request resolution entirely.
    cached = resilient_origin("anime-sama")
    if cached and _origin_usable(cached):
        website_origin = cached
        return website_origin
    if cached:
        try:
            remove_origin("anime-sama")
        except Exception:
            pass

    base = portal if portal.startswith("http") else "https://" + portal
    origin = ""
    try:
        # Route through cf_get : it retries transient "Connection reset by
        # peer" errors, then falls back to a plain request and finally DoH
        # (bypasses ISP DNS blocking of these hosts) — so a flaky first hit
        # doesn't fail outright.
        response = cloudflare.cf_get(scraper, base, timeout=20)
        if response is None:
            raise RuntimeError("Anime-Sama unreachable (network/DNS/TLS).")
        response.raise_for_status()

        soup = parse_html(response.text)

        btn = soup.find("a", {"class": "btn-primary"})
        recommanded_url = (btn.attrs.get("href") if btn else None) or base

        # Resolve the final mirror (follows redirects). cf_get already follows
        # them, so resp2.url is the settled origin.
        resp2 = cloudflare.cf_get(scraper, recommanded_url, timeout=20)
        if resp2 is None:
            origin = recommanded_url.rstrip("/")
        else:
            resp2.raise_for_status()
            origin = str(resp2.url).rstrip("/")
    except Exception:
        origin = ""

    if not _origin_usable(origin):
        origin = _discover_origin()
    if not _origin_usable(origin):
        origin = _FALLBACK_ORIGIN
    website_origin = origin
    try:
        store_origin("anime-sama", website_origin)
    except Exception:
        pass
    return website_origin


def _archived_body(url: str) -> str | None:
    """Any archived copy of *url*, whatever its age (offline fallback)."""
    try:
        import json
        from .. import httpcache
        path = httpcache._path(url)
        with open(path, encoding="utf-8") as f:
            return json.load(f).get("text")
    except Exception:
        return None




def _rust_fallback(what: str, exc: Exception) -> None:
    """Log a Rust-engine failure and let the caller use the Python path."""
    try:
        from .. import logsetup
        logsetup.warning(
            f"anime-sama rust {what} failed, falling back to Python: "
            f"{type(exc).__name__}: {exc}"
        )
    except Exception:
        pass


def search(query: str) -> list[SearchResult]:
    import urllib.parse as _up
    global website_origin

    if not website_origin or not _origin_usable(website_origin):
        website_origin = ""
        try:
            get_website_url()
        except Exception:
            pass

    if _rust.enabled():
        try:
            origin = website_origin if _origin_usable(website_origin) else _FALLBACK_ORIGIN
            return _rust.search(query, origin)
        except Exception as e:
            _rust_fallback("search", e)

    q = _up.quote(query)
    origins = list(dict.fromkeys(
        o for o in (website_origin, _FALLBACK_ORIGIN) if o))
    response = None
    last_error = None
    page = ""
    for origin in origins:
        page = origin.rstrip("/") + f"/catalogue/?search={q}"
        try:
            response = _get(page, cache_ttl=1800)
            response.raise_for_status()
            final_url = str(getattr(response, "url", "") or page)
            if not _origin_usable(final_url):
                # .to/.si/.org now redirect to /transfert; accepting that page
                # would cache an empty catalogue and switch to a dead mirror.
                raise RuntimeError("Anime-Sama transfer/unsupported mirror")
            if origin != website_origin:
                # The cached/default mirror was dead: remember the working one.
                website_origin = origin.rstrip("/")
                try:
                    store_origin("anime-sama", website_origin)
                except Exception:
                    pass
            break
        except Exception as e:  # try the next known mirror
            last_error = e
            response = None

    if response is None:
        # A hiccup on the mirror used to empty the whole search. Serve the
        # last good catalogue answer instead (7 days), like GoldenMS does.
        from .. import httpcache
        stale = _archived_body(page)
        if stale is None:
            if last_error is not None:
                raise last_error
            return []
        try:
            from .. import logsetup
            logsetup.warning("anime-sama search: serving stale catalogue copy")
        except Exception:
            pass
        response = httpcache.CachedResponse(stale)

    results: list[SearchResult] = []

    soup = parse_html(response.text)

    # Selectors are hot-patchable via the remote selectors.jsonc (see
    # scraping.resilient) — a layout change on Anime-Sama can be fixed for
    # everyone without a release. The [0] default mirrors today's behavior.
    def _css(key: str, default: str) -> str:
        vals = resilient.get("anime-sama", key, [default])
        return vals[0] if vals else default  # remote [] corrompu → défaut

    container_css = _css("search_container", "#list_catalog")
    info_css = _css("search_info", "p.info-value")

    result_container = soup.select_one(container_css)

    def _first(node, key, default):
        """First match among the ordered selectors (old + new layouts)."""
        for sel in resilient.get("anime-sama", key, [default]):
            el = node.select_one(sel)
            if el is not None:
                return el
        return None

    # Check if the container exists to avoid errors if no results
    if result_container:
        for result in result_container.find_all("div", recursive=False):
            # Skip SCAN-ONLY cards on the 2026-10 layout (an "Anime" badge
            # means the title is watchable; the scan badge alone does not).
            if result.select_one(".as-badge-scan") and not result.select_one(
                ".as-badge-anime"
            ):
                continue

            is_scan_only = False
            for info in result.select(info_css):
                if info.get_text(strip=True) == "Scans":
                    is_scan_only = True
                    break
            if is_scan_only:
                continue

            link_tag = _first(result, "search_link", "a")
            if not link_tag:
                continue
            url: str = link_tag.attrs.get("href", "")
            if url and not url.startswith("http"):
                url = website_origin.rstrip("/") + "/" + url.lstrip("/")
            img_tag = _first(link_tag, "search_img", "img")
            if img_tag is None:
                img_tag = _first(result, "search_img", "img")
            img: str = img_tag.attrs.get("src", "") if img_tag else ""
            # New cards also expose a high-res poster in data-img.
            if not img and result.attrs.get("data-img"):
                img = str(result.attrs["data-img"])
            title_tag = _first(result, "search_title", "h3")
            title: str = clean_text(title_tag.get_text(strip=True) if title_tag else "")
            if not title and result.attrs.get("data-nom"):
                title = clean_text(result.attrs["data-nom"])
            genre_p = _first(result, "search_genre", "p.info-value")
            genres: list[str] = genre_p.text.split(", ") if genre_p else []
            if not title:
                continue
            results.append(SearchResult(title, url, img, genres))

    return results


lang_codes = ["vostfr", "vf", "vj", "vcn", "vqc", "vkr", "va", "vf1", "vf2"]


def _switch_languages(html: str, base: str = "") -> list[str]:
    """Languages exposed by the season page's VO/VF switch links.

    animes-sama.fr lists the season's other languages as plain links
    (``id="switchVF"``/``id="switchVOSTFR"``); the series page only links the
    primary language. Without this, opening a vostfr season never offered VF.
    Restrict matches to ``<base>/<lang>`` so unrelated header links are ignored.
    """
    from urllib.parse import urlparse
    base_path = urlparse(base).path.rstrip("/") if base else ""
    found = []
    for href in re.findall(r'href="([^"]+)"', html or ""):
        path = urlparse(href).path.rstrip("/")
        for lang in lang_codes:
            if (base_path and path == f"{base_path}/{lang}") or (
                not base_path and path.endswith(f"/{lang}")
            ):
                found.append(lang)
                break
    return list(dict.fromkeys(found))


def _fetch_inline_pages(base: str, first_lang: str) -> dict:
    """Season pages that inline the ``var epsN`` arrays, keyed by language.

    Starts with the requested language and then follows the page's own
    ``languesDispo`` list and VO/VF switch links, so a one-language season
    costs one request instead of nine. Returns {} on the legacy layouts, where
    episodes.js still exists.
    """
    pages: dict[str, str] = {}
    pending = [first_lang]
    declared = None
    while pending:
        lang = pending.pop(0)
        if lang in pages:
            continue
        try:
            r = _get(f"{base}/{lang}/", cache_ttl=600)
        except Exception:
            continue
        if getattr(r, "status_code", 0) != 200:
            continue
        html = r.text or ""
        if "var eps" not in html:
            continue
        pages[lang] = html
        if declared is None:
            declared = []
            mm = re.search(r"languesDispo\s*=\s*\[([^\]]*)\]", html)
            if mm:
                declared = [c for c in re.findall(r'"([^"]+)"', mm.group(1)) if c]
            declared = list(dict.fromkeys(declared + _switch_languages(html, base)))
            if declared:
                pending = [c for c in declared if c not in pages]
    return pages


def _parse_inline_season(html: str, base: str, lang_code: str):
    """Parse one inlined season page into Episode objects, slots completed."""
    if not html or "var eps" not in html:
        return []
    # 2026-11-12 format: arrays hold "lien:<row id>" and the real embed comes
    # from /api/lien.php?j=<epsJeton>&l=<id>. epsMeta maps id → host (and
    # flags deleted rows); the older flag format is resolved by the signed API.
    host_map = {}
    m_meta = re.search(r"var\s+epsMeta\s*=\s*(\{.*?\})\s*;", html, re.S)
    if m_meta:
        try:
            import json as _json
            host_map = _json.loads(m_meta.group(1))
        except Exception:
            host_map = {}
    m_jeton = re.search(r'epsJeton\s*=\s*"([^"]+)"', html)
    jeton = m_jeton.group(1) if m_jeton else ""
    parsed = parse_episodes_from_js(html, host_map=host_map)
    for ep in parsed:
        for pl in getattr(ep, "players", []) or []:
            slot = dict((getattr(pl, "meta", None) or {}).get("slot") or {})
            if not slot:
                continue
            slot["mode"] = "lien" if slot.get("lien_id") else "sign"
            if jeton:
                slot["jeton"] = jeton
            slot["season_url"] = f"{base}/{lang_code}"
            pl.meta = {**(getattr(pl, "meta", None) or {}), "slot": slot}
    return parsed


def get_season(url: str) -> SamaSeason:
    if _rust.enabled():
        try:
            origin = website_origin if _origin_usable(website_origin) else _FALLBACK_ORIGIN
            season = _rust.season(url, origin)
            _ensure_signed_resolver()
            return season
        except Exception as e:
            _rust_fallback("season", e)

    episodes: dict[str, list[Episode]] = {}
    valid_lang = []
    # Ne remplace que le SEGMENT de langue final (…/saison1/vostfr/) : un
    # replace("vostfr") aveugle dupliquait toutes les langues quand l'URL
    # d'entrée était déjà en vf, et corrompait les slugs contenant "vostfr".
    m = re.search(r"/(vostfr|vf|vj|vcn|vqc|vkr|va|vf1|vf2)/?$", url)
    base = url[:m.start()] if m else url.rstrip("/")
    first_lang = m.group(1) if m else lang_codes[0]

    # Fast path (2026-11): BOTH mirrors now inline the `var epsN` arrays in
    # the season page and answer 404 for <lang>/episodes.js. Reading one page
    # instead of probing nine dead URLs takes a cold season from ~11 s to ~2 s,
    # which is what the New-releases feed waits on.
    inline_pages = _fetch_inline_pages(base, first_lang)
    for lang_code, html in inline_pages.items():
        parsed = _parse_inline_season(html, base, lang_code)
        if parsed:
            episodes[lang_code] = parsed
            valid_lang.append(lang_code)

    # The 9 language probes are INDEPENDENT network fetches: run them in a
    # small pool instead of one after another (first visit to a season was
    # ~3-9 s sequential, now ~0.8-1.5 s). Each worker uses its own one-shot
    # request (curl_cffi sessions are not shared across threads) and the
    # persistent cache serves repeat visits instantly.
    def _probe(lang_code: str):
        stable = f"{base}/{lang_code}/episodes.js"
        cached = httpcache.get(stable, 3600)
        if cached is not None:
            return lang_code, cached, True
        nurl = stable + f"?filever={randint(1, 100000)}"
        try:
            # Same Referer/Origin as the browser: without them the CDN
            # answers 403 to the parallel (fresh-session) requests.
            origin = website_origin or base
            r = cffi_requests.get(
                nurl,
                impersonate="chrome",
                # episodes.js is a few KB: it either answers at once or not at
                # all (404/403). A 6 s connect + 20 s read budget spent up to
                # 12 s per season for files that no longer exist there.
                timeout=(3, 6),
                curl_options=DNS_OPTIONS,
                headers={"Referer": origin + "/", "Origin": origin},
            )
            if r.status_code == 404:
                # Negative cache: this language doesn't exist for the season.
                # Without it every revisit re-probed 7 dead URLs (~2 s).
                httpcache.store(stable, "")
                return lang_code, None, False
            r.raise_for_status()
            text = r.text or ""
            if "var eps" in text:
                httpcache.store(stable, text)
            else:
                httpcache.store(stable, "")  # announced but unpublished
            return lang_code, text, False
        except Exception:
            return lang_code, None, False

    seen_stable = set()
    todo = []
    for lang_code in lang_codes:
        stable = f"{base}/{lang_code}/episodes.js"
        if stable in seen_stable:
            continue
        seen_stable.add(stable)
        todo.append(lang_code)

    try:
        from concurrent.futures import ThreadPoolExecutor
        with ThreadPoolExecutor(max_workers=5) as pool:
            probed = list(pool.map(_probe, todo))
    except Exception:
        probed = [_probe(lc) for lc in todo]

    for lang_code, text, _cached in probed:
        if not text or "var eps" not in text:
            continue
        parsed = parse_episodes_from_js(text)
        if not parsed:
            continue
        episodes[lang_code] = parsed
        valid_lang.append(lang_code)

    # anime-sama.tv no longer publishes <lang>/episodes.js (it answers 404)
    # and inlines the SAME `var epsN = [...]` arrays in the season page
    # instead. Without this fallback every episode list was empty on that
    # mirror — the season opened on "No episodes found".
    if not episodes:
        # Only the languages the page itself declares are worth fetching: the
        # old loop tried all nine, turning a 1-language season into nine page
        # downloads (~8 s). The first successful page tells us the real list.
        pending = list(lang_codes)
        declared = None
        while pending:
            lang_code = pending.pop(0)
            try:
                r = _get(f"{base}/{lang_code}/", cache_ttl=600)
            except Exception:
                continue
            if getattr(r, "status_code", 0) != 200:
                continue
            inline = r.text or ""
            if "var eps" not in inline:
                continue
            # 12/11/2026 format: arrays hold "lien:<row id>" and the real
            # embed comes from /api/lien.php?j=<epsJeton>&l=<id>. epsMeta
            # maps the id to its host (and flags deleted ones).
            host_map = {}
            m_meta = re.search(r"var\s+epsMeta\s*=\s*(\{.*?\})\s*;", inline, re.S)
            if m_meta:
                try:
                    import json as _json
                    host_map = _json.loads(m_meta.group(1))
                except Exception:
                    host_map = {}
            m_jeton = re.search(r'epsJeton\s*=\s*"([^"]+)"', inline)
            jeton = m_jeton.group(1) if m_jeton else ""
            parsed = parse_episodes_from_js(inline, host_map=host_map)
            if not parsed:
                continue
            for _ep in parsed:
                for _pl in getattr(_ep, "players", []) or []:
                    _slot = dict((getattr(_pl, "meta", None) or {}).get("slot") or {})
                    if not _slot:
                        continue
                    _slot["mode"] = ("lien" if _slot.get("lien_id") else "sign")
                    if jeton:
                        _slot["jeton"] = jeton
                    _slot["season_url"] = base + "/" + lang_code
                    _pl.meta = {**(getattr(_pl, "meta", None) or {}),
                                "slot": _slot}
            episodes[lang_code] = parsed
            valid_lang.append(lang_code)
            if declared is None:
                m_langs = re.search(r"languesDispo\s*=\s*\[([^\]]*)\]", inline)
                if m_langs:
                    declared = set(re.findall(r'"([^"]+)"', m_langs.group(1)))
                    if declared:
                        pending = [c for c in pending if c in declared]

    # Stable display order (pool completion order is not deterministic).
    # Unknown codes (a new language announced by the site) sort last instead
    # of raising ValueError and aborting the whole season.
    valid_lang.sort(
        key=lambda c: lang_codes.index(c) if c in lang_codes else len(lang_codes))

    # Clean up the title based on the URL
    parts = url.removesuffix("/").split("/")
    # Take the second to last element if the url ends with the language, otherwise adjust according to structure
    name = parts[-2].title() if len(parts) >= 2 else "Unknown"

    # Espace entre lettres et groupes de chiffres : "Saison 10", pas "Saison 1 0".
    name = re.sub(r"(?<=[^\W\d_])(\d+)", r" \1", name)

    # Signed-slot bookkeeping. Both mirrors now publish only availability
    # flags ("1"/"") and mint the real player URL on demand. Attach the season
    # to each slot HERE, so every later path — series flow, history resume,
    # planning, AniList — can resolve it without a handler having registered a
    # per-season closure first (that binding was the reason playback ended on
    # the placeholder "anime-sama:signed" and failed).
    for _lang_eps in episodes.values():
        for _ep in _lang_eps:
            for _pl in getattr(_ep, "players", []) or []:
                if getattr(_pl, "url", "") == ANIME_SAMA_SIGNED_SENTINEL:
                    _slot = dict((getattr(_pl, "meta", None) or {}).get("slot") or {})
                    _slot["season_url"] = url
                    _pl.meta = {**(getattr(_pl, "meta", None) or {}),
                                "slot": _slot}
    _ensure_signed_resolver()

    return SamaSeason(name, url, valid_lang, episodes)


def _extract_media_url(html: str) -> str | None:
    """Media URL from an embed page (JWPlayer sources {file: '…m3u8'})."""
    text = html or ""
    patterns = (
        r"""file\s*:\s*['"]((?:https?:)?//[^'"]+\.m3u8[^'"]*)['"]""",
        r"""sources\s*:\s*\[[^\]]*?file\s*:\s*['"]([^'"]+)['"]""",
        r"""((?:https?:)?//[^'"\s<>]+\.(?:m3u8|mp4)[^'"\s<>]*)""",
    )
    for pat in patterns:
        m = re.search(pat, text, re.I)
        if m:
            url = m.group(1) if m.lastindex else m.group(0)
            if url.startswith("//"):
                url = "https:" + url
            return url
    return None


def resolve_signed_player(season_url: str, episode_number: int,
                          lecteur: int = 1) -> str | None:
    """Mint a fresh player URL for anime-sama.tv's signed API.

    That mirror stopped publishing player URLs: the season page only says
    whether each reader exists, and the real link is obtained in two steps —
    an authenticated POST to ``/api/player/sign`` (which returns a single-use
    ``/player/...`` page), then ``/api/player/resolve`` for the media URL.
    Public access is enough: the CSRF token is embedded in the season page.

    Returns the /player/... path (to be prefixed with the origin) or None.
    """
    if _rust.enabled():
        try:
            origin = website_origin if _origin_usable(website_origin) else _FALLBACK_ORIGIN
            return _rust.resolve_signed(
                season_url, episode_number, lecteur, origin
            )
        except Exception as e:
            _rust_fallback("resolve", e)

    import json as _json

    base_season = season_url.rstrip("/")
    # Fetch the page and sign with the SAME session: the CSRF token is bound
    # to the cookie jar that issued it, so mixing sessions answers 419.
    sess = cffi_requests.Session(impersonate="chrome")
    try:
        sess.curl_options.update(DNS_OPTIONS)
    except Exception:
        pass
    try:
        page = sess.get(base_season, timeout=20)
        page.raise_for_status()
        m = re.search(r'csrf:\s*"([a-f0-9]{32,})"', page.text)
        if not m:
            return None
        csrf = m.group(1)

        # /api/player/sign/<slug>/<season>/<lang> = everything after /catalogue/
        m2 = re.search(r"/catalogue/(.+)$", base_season)
        if not m2:
            return None
        rel = m2.group(1).rstrip("/")
        r = sess.post(
            f"{website_origin}/api/player/sign/{rel}",
            headers={
                "Content-Type": "application/json",
                "X-CSRF-Token": csrf,
                "X-Requested-With": "XMLHttpRequest",
                "Referer": base_season,
                "Origin": website_origin,
            },
            data=_json.dumps({"ep": int(episode_number),
                              "lecteur": int(lecteur)}),
            timeout=20,
        )
        payload = _json.loads(r.text)
        if not payload.get("ok") or not payload.get("url"):
            return None
        player_path = str(payload["url"])

        # Step 2: the /player/… page carries a one-shot resolve token that
        # yields the actual media URL (a /player/media?t=… stream).
        pl = sess.get(f"{website_origin}{player_path}", timeout=20,
                      headers={"Referer": base_season})
        tok = re.search(r'data-resolve-token="([^"]+)"', pl.text or "")
        fallback = re.search(r'data-fallback-url="([^"]+)"', pl.text or "")

        def _fallback_media():
            """The resolve API can fail (422) and point to an iframe fallback.

            That page redirects to an embed (vidmoly/ansembed/uqload…) whose
            HTML carries the real stream in its JWPlayer setup. Return it so
            the player can actually play the row.
            """
            if not fallback:
                return None
            fb = fallback.group(1)
            fb_url = fb if fb.startswith("http") else f"{website_origin}{fb}"
            try:
                fpl = sess.get(fb_url, timeout=20,
                               headers={"Referer": base_season})
            except Exception:
                return None
            final = str(getattr(fpl, "url", "") or fb_url)
            media = _extract_media_url(fpl.text or "")
            if media:
                return media
            try:
                # Normal extractor for a known embed host (vidmoly, uqload…).
                from . import player as _player
                resolved = _player.get_hls_link(final, {"Referer": base_season})
                if resolved:
                    return resolved
            except Exception:
                pass
            return None

        if tok:
            try:
                rr = sess.post(
                    f"{website_origin}/api/player/resolve",
                    json={"token": tok.group(1)},
                    headers={"X-Requested-With": "XMLHttpRequest",
                             "Origin": website_origin, "Referer": base_season},
                    timeout=20,
                )
                data = _json.loads(rr.text or "{}")
                media = data.get("play_url") or ""
            except Exception:
                media = ""
            if media:
                return media if media.startswith("http") else f"{website_origin}{media}"

        # No play_url: follow the iframe fallback; last resort, hand back the
        # /player/ page (older mirrors embed the player directly there).
        return _fallback_media() or player_path
    except Exception:
        return None
    finally:
        try:
            sess.close()
        except Exception:
            pass


def resolve_lien_id(season_url: str, lien_id: str, jeton: str = ""):
    """Resolve a ``lien:<id>`` row to the real embed URL.

    Since 2026-11-12 the season page no longer carries player URLs at all: the
    arrays hold a row id, and ``/api/lien.php?j=<epsJeton>&l=<id>`` returns
    ``{"u": "<embed url>"}``. The page token expires after ~24 h, so a stale
    token is refreshed by re-reading the season page once.
    """
    import json as _json
    import urllib.parse as _up

    page_url = season_url.rstrip("/") + "/"
    base = (website_origin or season_url).rstrip("/")

    def _call(token: str):
        try:
            r = scraper.get(
                f"{base}/api/lien.php?j={_up.quote(token)}"
                f"&l={_up.quote(str(lien_id))}",
                headers={
                    "Referer": page_url,
                    "Origin": base,
                    "X-Requested-With": "XMLHttpRequest",
                    "Accept": "application/json",
                    # The endpoint rejects anything it considers cross-site:
                    # browser impersonation sends "Sec-Fetch-Site: none" for a
                    # direct navigation, which it answers 403 {"erreur":
                    # "origine"} even with a valid page token. Declaring the
                    # real same-origin fetch makes it accept the call.
                    "Sec-Fetch-Site": "same-origin",
                    "Sec-Fetch-Mode": "cors",
                    "Sec-Fetch-Dest": "empty",
                },
                impersonate="chrome", timeout=20,
            )
            data = _json.loads(r.text or "{}")
            return data.get("u") or None, data.get("erreur")
        except Exception:
            return None, None

    if jeton:
        found, err = _call(str(jeton))
        if found:
            return found
        if err != "expire":
            # "absent" = the row is gone; anything else is not fixable here.
            return None
    # No token yet, or the page one expired: read a fresh one.
    try:
        page = _get(page_url, cache_ttl=0)
    except Exception:
        return None
    m = re.search(r'epsJeton\s*=\s*"([^"]+)"', page.text or "")
    if not m:
        return None
    found, _err = _call(m.group(1))
    return found


def _resolve_signed_slot(headers: dict):
    """Player-layer callback: turn a signed slot into a real URL.

    The slot travels in the player headers, so the resolution is stateless and
    works from any caller (series flow, resume, planning, downloads) without a
    per-season global. Two site generations coexist:

    * ``lien_id`` → ``/api/lien.php`` returns the embed page (then the normal
      extractor takes over);
    * plain availability flag → ``/api/player/sign`` + ``/api/player/resolve``
      returns the final media URL.
    """
    slot = (headers or {}).get("_anime_sama_slot") or {}
    season_url = slot.get("season_url")
    if not season_url:
        return None
    if slot.get("lien_id"):
        return resolve_lien_id(str(season_url), str(slot["lien_id"]),
                               str(slot.get("jeton") or ""))
    try:
        ep = int(slot.get("ep") or 1)
        lecteur = int(slot.get("lecteur") or 1)
    except (TypeError, ValueError):
        return None
    return resolve_signed_player(str(season_url), ep, lecteur)


def _ensure_signed_resolver() -> None:
    """Install the signed-slot resolver once (cheap, no network)."""
    from . import player as _player
    if getattr(_player, "_signed_resolver", None) is not _resolve_signed_slot:
        _player.set_signed_player_resolver(_resolve_signed_slot)


# season_container_class = "flex flex-wrap overflow-y-hidden justify-start bg-slate-900 bg-opacity-70 rounded mt-2 h-auto"
def get_series(url: str) -> SamaSeries:
    if _rust.enabled():
        try:
            origin = website_origin if _origin_usable(website_origin) else _FALLBACK_ORIGIN
            return _rust.series(url, origin)
        except Exception as e:
            _rust_fallback("series", e)

    response = _get(url, cache_ttl=3600)
    response.raise_for_status()

    soup = parse_html(response.text)

    # Title : newer anime-sama layout dropped <h4 id="titreOeuvre"> in favour
    # of a plain <h1>. The selector list (old id, then h1) is hot-patchable;
    # fall back to the URL slug if none match.
    title = clean_text(resilient.first_text(soup, "anime-sama", "series_title"))
    if not title:
        title = url.rstrip("/").split("/")[-1].replace("-", " ").title()

    # Cover : the <img id="coverOeuvre"> tag is missing on many catalogue
    # pages (One Piece, Frieren…), which left the poster empty "when it
    # felt like it". The og:image meta tag is ALWAYS present though, so the
    # selector list tries it first, then coverOeuvre / a lazy-load attribute.
    img = resilient.first_attr(
        soup, "anime-sama", "series_cover",
        "content", "src", "data-src", "data-lazy-src",
    ).strip()
    if img and img.startswith("//"):
        img = "https:" + img
    elif img and not img.startswith("http"):
        img = website_origin.rstrip("/") + "/" + img.lstrip("/")

    # Genres (optional — missing on some pages)
    genres_el = resilient.first(soup, "anime-sama", "series_genres")
    genres = genres_el.get_text(strip=True).split(", ") if genres_el else []

    seasons: list[SeasonAccess] = []

    # Seasons are declared as panneauAnime("<title>", "<path>") calls in a JS
    # block. The old split+break parser stopped early and missed later seasons
    # (e.g. Dr Stone's "Saison 4 Partie 2/3"). Match ALL calls across the whole
    # page instead, skipping the template call panneauAnime("nom", "url").
    #
    # The template ships Saison 1 active and seasons 2→10 + Film/OAV commented
    # out inside /* ... */. Matching the raw HTML counted those placeholders:
    # a brand-new anime (Dreamland, The Exiled…) advertised 12 seasons even
    # though only Saison 1 exists. Strip JS comments first.
    script = re.sub(r"/\*.*?\*/", "", response.text, flags=re.S)
    script = re.sub(r"(?m)^\s*//[^\n]*", "", script)
    base = url.rstrip("/")
    seen_urls = set()
    for name, path in re.findall(r'panneauAnime\("([^"]*)",\s*"([^"]*)"\)', script):
        name = name.strip()
        path = path.strip()
        if not name or not path or name.lower() == "nom" or path.lower() == "url":
            continue  # skip the template / commented example
        season_url = base + "/" + path.lstrip("/")
        if season_url in seen_urls:
            continue
        seen_urls.add(season_url)
        seasons.append(SeasonAccess(name, season_url))

    # 2026-12: anime-sama.tv no longer emits panneauAnime() calls. Seasons are
    # plain links (<a href="/catalogue/<slug>/saison1/vostfr">) whose label is
    # the card text ("Avec Fillers", "Kai", "FILM"…). Parse both layouts so
    # every mirror keeps working.
    try:
        from urllib.parse import urljoin, urlparse
        base_path = urlparse(base + "/").path.rstrip("/") + "/"
        seen_segments = set()
        for existing in seasons:
            p = urlparse(existing.url).path
            if p.startswith(base_path):
                seg = p[len(base_path):].strip("/").split("/")[0].lower()
                if seg:
                    seen_segments.add(seg)
        for a_tag in soup.find_all("a", href=True):
            href = str(a_tag.get("href") or "").strip()
            if not href or href.startswith(("#", "javascript:", "mailto:")):
                continue
            absolute = urljoin(base + "/", href)
            path = urlparse(absolute).path
            if not path.startswith(base_path):
                continue
            rest = path[len(base_path):].strip("/")
            parts = rest.split("/")
            if not parts or not parts[0]:
                continue
            seg = parts[0].lower()
            if seg in ("scan", "scans", "episode", "episodes",
                       "personnage", "personnages", "staff",
                       "commentaire", "commentaires", "avis"):
                continue
            if not (seg.startswith("saison") or seg in (
                    "film", "films", "oav", "ova", "oad", "special",
                    "specials", "hs")):
                continue
            if seg in seen_segments:
                continue  # language variants collapse to one season
            label = clean_text(a_tag.get_text(" ", strip=True))
            seasons.append(SeasonAccess(
                _season_title_from_link(seg, label), absolute))
            seen_segments.add(seg)
    except Exception:
        pass

    return SamaSeries(title, url, img, genres, seasons)


def _season_title_from_link(segment: str, label: str) -> str:
    """Readable title from a season link: "Saison 1 — Avec Fillers"."""
    label = " ".join((label or "").split()).strip()
    m = re.fullmatch(r"saison\s*(\d+)", segment)
    if m:
        n = int(m.group(1))
        if not label or re.fullmatch(rf"(?:saison|season)\s*{n}", label, re.I):
            return f"Saison {n}"
        return f"Saison {n} — {label}"
    if segment.startswith("film"):
        base_title = "Film"
    elif segment.startswith(("oav", "ova", "oad")):
        base_title = "OAV"
    elif segment in ("special", "specials"):
        base_title = "Spécial"
    else:
        base_title = label or segment.replace("-", " ").title()
    if not label:
        return base_title
    low = label.lower()
    if low in (base_title.lower(), segment.lower()):
        return base_title
    if low.startswith(base_title.lower() + " "):
        return label
    return f"{base_title} — {label}"


if __name__ == "__main__":
    print(
        get_season(
            "https://anime-sama.fr/catalogue/le-chateau-dans-le-ciel/film/vostfr"
        )
    )
