from __future__ import annotations

from curl_cffi import requests as cffi_requests
from .objects import SearchResult, SamaSeason, SamaSeries, SeasonAccess, Episode
from .utils import (
    ANIME_SAMA_SIGNED_SENTINEL,
    parse_episodes_from_js, parse_html, clean_text, cacheable_body,
    load_origin as resilient_origin, store_origin,
)
from ..net_config import DNS_OPTIONS
from .. import httpcache
from . import resilient
from random import randint
import re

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


def get_website_url(portal=portals["anime-sama"]):
    global website_origin

    if website_origin:
        return

    # Cached settled mirror (24 h) — skips the 2-request resolution entirely.
    cached = resilient_origin("anime-sama")
    if cached:
        website_origin = cached
        return

    base = portal if portal.startswith("http") else "https://" + portal

    # Route through cf_get : it retries transient "Connection reset by peer"
    # errors, then falls back to a plain request and finally DoH (bypasses ISP
    # DNS blocking of these hosts) — so a flaky first hit doesn't fail outright.
    response = cloudflare.cf_get(scraper, base, timeout=20)
    if response is None:
        raise RuntimeError("Anime-Sama unreachable (network/DNS/TLS).")
    response.raise_for_status()

    soup = parse_html(response.text)

    btn = soup.find("a", {"class": "btn-primary"})
    recommanded_url = (btn.attrs.get("href") if btn else None) or base

    # Resolve the final mirror (follows redirects). cf_get already follows them,
    # so response.url is the settled origin.
    resp2 = cloudflare.cf_get(scraper, recommanded_url, timeout=20)
    if resp2 is None:
        website_origin = recommanded_url.rstrip("/")
    else:
        resp2.raise_for_status()
        website_origin = str(resp2.url).rstrip("/")
    store_origin("anime-sama", website_origin)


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


def search(query: str) -> list[SearchResult]:
    import urllib.parse as _up
    page = website_origin + f"/catalogue/?search={_up.quote(query)}"

    try:
        response = _get(page, cache_ttl=1800)
        response.raise_for_status()
    except Exception:
        # A hiccup on anime-sama.to used to empty the whole search. Serve the
        # last good catalogue answer instead (7 days), like GoldenMS does.
        from .. import httpcache
        stale = _archived_body(page)
        if stale is None:
            raise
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


def _fetch_inline_pages(base: str, first_lang: str) -> dict:
    """Season pages that inline the ``var epsN`` arrays, keyed by language.

    Starts with the requested language and then follows the page's own
    ``languesDispo`` list, so a one-language season costs one request instead
    of nine. Returns {} on the legacy layouts, where episodes.js still exists.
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
            mm = re.search(r"languesDispo\s*=\s*\[([^\]]*)\]", html)
            if mm:
                declared = [c for c in re.findall(r'"([^"]+)"', mm.group(1)) if c]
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

    # animes-sama.fr no longer publishes <lang>/episodes.js (it answers 404)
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


def resolve_signed_player(season_url: str, episode_number: int,
                          lecteur: int = 1) -> str | None:
    """Mint a fresh player URL for animes-sama.fr's signed API.

    That mirror stopped publishing player URLs: the season page only says
    whether each reader exists, and the real link is obtained in two steps —
    an authenticated POST to ``/api/player/sign`` (which returns a single-use
    ``/player/...`` page), then ``/api/player/resolve`` for the media URL.
    Public access is enough: the CSRF token is embedded in the season page.

    Returns the /player/... path (to be prefixed with the origin) or None.
    """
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
        if not tok:
            # No resolve token: the /player/ page itself is the embed
            # (older mirror layout) — hand it back unchanged.
            return player_path
        rr = sess.post(
            f"{website_origin}/api/player/resolve",
            json={"token": tok.group(1)},
            headers={"X-Requested-With": "XMLHttpRequest",
                     "Origin": website_origin, "Referer": base_season},
            timeout=20,
        )
        data = _json.loads(rr.text or "{}")
        media = data.get("play_url") or ""
        if not media:
            return player_path
        return media if media.startswith("http") else f"{website_origin}{media}"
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

    return SamaSeries(title, url, img, genres, seasons)


if __name__ == "__main__":
    print(
        get_season(
            "https://anime-sama.fr/catalogue/le-chateau-dans-le-ciel/film/vostfr"
        )
    )
