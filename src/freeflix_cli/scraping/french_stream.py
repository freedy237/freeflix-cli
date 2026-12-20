import json
import re
import threading
import time
import urllib.parse

from .objects import (
    SearchResult,
    FrenchStreamMovie,
    Player,
    FrenchStreamSeason,
    Episode,
)
from .utils import (
    cacheable_body, clean_text, parse_html, unwrap_protect_embed,
)

from curl_cffi import requests as cffi_requests, CurlOpt
from ..net_config import DNS_OPTIONS

from .config import portals
from .. import rust_engine as _rust

website_origin = portals["french-stream"]
if not website_origin.startswith("http"):
    website_origin = "https://" + website_origin

# The site rotates its public domain (.one -> .net -> fs26.lol). Keep the
# known mirrors so a stale config can still search/resume: the first one that
# answers is adopted for the rest of the session.
KNOWN_ORIGINS = (
    "https://fs26.lol",
    "https://french-stream.net",
    "https://french-stream.one",
)

scraper = cffi_requests.Session(impersonate="chrome", curl_options=DNS_OPTIONS)

_DOH_SESSION = None

def _doh_session():
    global _DOH_SESSION
    if _DOH_SESSION is None:
        _DOH_SESSION = cffi_requests.Session(
            impersonate="chrome",
            curl_options={
                CurlOpt.DOH_URL: "https://1.1.1.1/dns-query",
                CurlOpt.CONNECTTIMEOUT: 15,
            },
        )
    return _DOH_SESSION



from .. import cloudflare  # noqa: E402 (deliberate late import — order matters)
from .. import httpcache  # noqa: E402 (persistent search cache)


class FrenchStreamUnavailable(RuntimeError):
    """The site answered its anti-robot/challenge page on every attempt.

    Raised by ``search_page`` so the UI can say "the site is blocking" instead
    of the misleading "0 results" (a real empty search is a short, valid page
    and is NEVER turned into this exception).
    """


# Hosts whose fsschal cookie we already solved/pre-warmed in this process.
_solved_hosts: set[str] = set()

# The fsschal token is valid for a while: persist it so a NEW app launch does
# not start with a cold (challenged) session. 6 h is short enough to survive
# a token rotation (a rejected cookie is simply re-solved).
_FSSCHAL_TTL = 6 * 3600
_MIN_SEARCH_INTERVAL = 0.35   # avoid hammering the anti-bot
_last_search_at = 0.0


def _cookie_key(host: str) -> str:
    return f"french-stream:fsschal:{host}"


def _apply_cached_cookie(url: str) -> None:
    """Reuse the last solved fsschal token for *url*'s host, if any."""
    host = _host_of(url)
    if not host:
        return
    try:
        value = httpcache.get(_cookie_key(host), _FSSCHAL_TTL)
        if not value:
            return
        for domain in (host, "." + host):
            try:
                scraper.cookies.set("fsschal", value, domain=domain, path="/")
            except Exception:
                pass
    except Exception:
        pass


def _recover_session(origin: str) -> None:
    """Last resort before declaring the site blocked: fresh session + GET.

    A half-broken cookie jar / stale cf_clearance can keep failing on every
    POST even though the site is fine. A new session (no cookies) plus one
    GET (which solves the challenge) resets that state.
    """
    global scraper
    try:
        scraper = cffi_requests.Session(impersonate="chrome",
                                        curl_options=DNS_OPTIONS)
    except Exception:
        pass
    try:
        _get(origin.rstrip("/") + "/", timeout=10)
    except Exception:
        pass


def _is_challenge_page(body: str) -> bool:
    """True for the anti-robot interstitial (200 + spinner + cookie script)."""
    low = (body or "").lower()
    return (("anti-robot" in low and ("verification" in low or "fsschal" in low))
            or "cf-browser-verification" in low
            or "cf-chl" in low
            or "just a moment" in low
            or "checking your browser" in low
            or "attention required" in low)


def _host_of(url: str) -> str:
    try:
        return (urllib.parse.urlsplit(url or "").hostname or "").lower()
    except Exception:
        return ""


def _fsschal_value(body: str) -> str:
    """The cookie value the anti-robot page sets, or the historical "1"."""
    m = re.search(r"fsschal=([A-Za-z0-9_\-]{2,64})", body or "")
    return m.group(1) if m else "1"


def _solve_challenge(resp, url: str) -> bool:
    """Set the fsschal cookie from a challenge page, for the REAL host(s).

    The old code used ``website_origin`` first: while trying a mirror, the
    cookie was set on the WRONG domain, so the retry stayed blocked. Use the
    requested URL AND the post-redirect URL (.one → .net → fs26.lol).
    """
    try:
        if cloudflare.is_blocked(resp):
            return False
        body = resp.text or ""
        if not _is_challenge_page(body):
            return False
        value = _fsschal_value(body)
        hosts = {h for h in (_host_of(url), _host_of(getattr(resp, "url", ""))) if h}
        for host in hosts:
            for domain in (host, "." + host):
                try:
                    scraper.cookies.set("fsschal", value, domain=domain, path="/")
                except Exception:
                    pass
            try:
                httpcache.store(_cookie_key(host), value)
            except Exception:
                pass
            _solved_hosts.add(host)
        return True
    except Exception:
        return False


def _get(url, **kw):
    """Cloudflare-aware GET (cf_clearance + FlareSolverr cascade).

    Also detects the site JS challenge (status 200 with
    ``verification`` + ``anti-robot`` in the body) and retries with the
    ``fsschal=1`` cookie set, same as `_post`.

    Falls back to DNS-over-HTTPS (1.1.1.1) when the system DNS fails."""
    from time import sleep as _sl

    _apply_cached_cookie(url)
    base_headers = kw.pop("headers", {})

    def _headers():
        cf = cloudflare.get_cf_headers(url)
        return {**cf, **base_headers} if cf else dict(base_headers)

    def _fetch(session=None):
        s = session or scraper
        h = _headers()
        return s.get(url, headers=h, **kw) if h else s.get(url, **kw)

    try:
        resp = cloudflare.cf_get(scraper, url, headers=base_headers, **kw)
    except Exception:
        resp = _fetch(_doh_session())

    need_retry = _solve_challenge(resp, url)
    if need_retry:
        _sl(0.5)
        resp = _fetch()

    return resp


def _post(url, data=None, **kw):
    """Cloudflare-aware POST — handles both standard Cloudflare challenges
    (cf_clearance + FlareSolverr cascade) and the custom JS challenge used
    by the site which sets a ``fsschal`` cookie.

    Falls back to DNS-over-HTTPS (1.1.1.1) when the system DNS fails."""
    _apply_cached_cookie(url)
    base_headers = kw.pop("headers", {})

    def _headers():
        cf = cloudflare.get_cf_headers(url)
        return {**cf, **base_headers} if cf else dict(base_headers)

    def _fetch(session=None):
        s = session or scraper
        h = _headers()
        return s.post(url, data=data, headers=h, **kw) if h else s.post(url, data=data, **kw)

    try:
        resp = _fetch()
    except Exception:
        resp = _fetch(_doh_session())

    # Detect challenge page (status 200 JS challenge with fsschal)
    need_retry = _solve_challenge(resp, url)
    if need_retry:
        resp = _fetch()

    return resp

def _abs_img(src: str) -> str:
    """Resolve an <img> src : leave absolute URLs (e.g. TMDB) untouched,
    prefix the site origin only for relative paths."""
    if not src:
        return ""
    if src.startswith("http") or src.startswith("//"):
        return src
    return website_origin + "/" + src.lstrip("/")


# Hosts verified dead (Sept 2026) — filtered so menus only offer working
# players instead of entries that can never resolve :
#   * trakx.lol (old dood/voe proxy) : "No video found with that id" / timeouts
#   * multiup.us (netu) : ad-wall redirector, no static stream + movie entries
#     are short codes, not URLs
#   * bysesayeveum.com (filemoon "Byse Frontend" SPA) : client-side rendered,
#     no static stream to extract — same for the kokoflix chamber_go.php
#     endpoint, which always lands on that SPA (tokyo_go→dood and
#     rosewood_go→voe are both supported, chamber_go never is)
# waaw.to (Netu clone) : the stream is resolved client-side via
# DNS-over-HTTPS + websocket handshake (needs JS) — never extractable
# server-side, so listing it only offers a dead player.
_DEAD_PLAYER_HOSTS = ("trakx.lol", "multiup.us", "multiup.io", "bysesayeveum.com", "waaw.to")
_DEAD_PLAYER_PATHS = ("chamber_go.php",)


def _is_usable_player_link(link: str) -> bool:
    """True if a player link is a fetchable http(s) URL on a live host."""
    if not link or not isinstance(link, str):
        return False
    import urllib.parse as _up
    low = link.strip().lower()
    if not (low.startswith("http://") or low.startswith("https://")):
        return False  # e.g. netu short codes
    # Hosts morts jugés sur le HOSTNAME seul : ?x=trakx.lol ne doit pas
    # disqualifier un host valide.
    try:
        host = _up.urlparse(low).hostname or ""
    except Exception:
        return False
    if any(h in host for h in _DEAD_PLAYER_HOSTS):
        return False
    return not any(p in low for p in _DEAD_PLAYER_PATHS)


def _page_has_more(body: str) -> bool:
    """True when the AJAX page carries the site's "Afficher la suite" card."""
    try:
        soup = parse_html(body)
        return soup.select_one(".search-item.search-more") is not None
    except Exception:
        return "search-more" in (body or "") or 'data-page="' in (body or "")




def _rust_fallback(what: str, exc: Exception) -> None:
    try:
        from .. import logsetup
        logsetup.warning(
            f"french-stream rust {what} failed, falling back to Python: "
            f"{type(exc).__name__}: {exc}"
        )
    except Exception:
        pass


_poster_local = threading.local()


def _poster_session():
    """One curl_cffi session per worker thread (sessions are not thread-safe)."""
    session = getattr(_poster_local, "session", None)
    if session is None:
        session = cffi_requests.Session(
            impersonate="chrome", curl_options=DNS_OPTIONS
        )
        _poster_local.session = session
    return session


def _page_cover(url: str) -> str:
    """Return the poster URL from a French-Stream content page.

    The AJAX search endpoint (when it answers) ships the cover in the card.
    Its sitemap fallback only has titles, so search results need one page read
    per card to obtain the same poster. Results are cached for 6 h; a failed
    read is cached briefly so a broken page is not hammered.
    """
    if not url:
        return ""
    key = f"french-stream:cover-v1:{url}"
    cached = httpcache.get(key, _SITEMAP_TTL)
    if cached is not None:
        try:
            payload = json.loads(cached)
            if isinstance(payload, dict):
                return str(payload.get("cover") or "")
        except Exception:
            pass
    cover = ""
    try:
        resp = cloudflare.cf_get(_poster_session(), url, timeout=15)
        if getattr(resp, "status_code", 0) == 200:
            soup = parse_html(resp.text or "")
            img = soup.find("img", {"class": "dvd-thumbnail"})
            src = ""
            if img is not None:
                src = img.attrs.get("src") or img.attrs.get("data-src") or ""
            if not src:
                meta = soup.find("meta", {"property": "og:image"})
                if meta is not None:
                    src = meta.attrs.get("content") or ""
            cover = _abs_img(src)
    except Exception:
        cover = ""
    try:
        httpcache.store(key, json.dumps({"cover": cover}))
    except Exception:
        pass
    return cover


def enrich_posters(results: list[SearchResult]) -> list[SearchResult]:
    """Fill missing search-card posters in place, concurrently.

    Used by the interactive flow after both the AJAX and sitemap paths. No
    network call is made when a card already carries a poster; the TUI keeps
    its fast path on the normal endpoint.
    """
    pending = [r for r in results if not getattr(r, "img", "")]
    if not pending:
        return results
    try:
        from concurrent.futures import ThreadPoolExecutor
        with ThreadPoolExecutor(max_workers=min(6, len(pending))) as pool:
            covers = list(pool.map(lambda r: _page_cover(r.url), pending))
    except Exception:
        covers = []
    for result, cover in zip(pending, covers):
        if cover:
            result.img = cover
    # A series card may already carry a poster while its first season does
    # not; keep the season picker consistent with the card.
    for result in results:
        image = getattr(result, "img", "")
        seasons = getattr(result, "seasons", None) or []
        if image and seasons and not seasons[0].get("poster"):
            seasons[0]["poster"] = image
    return results


def search_page(query: str, page: int = 1):
    """One result page + whether the site has a next page.

    The endpoint is paginated (page 1 = 19 cards, then 25/page). The UI now
    shows ONE page at a time with an "Afficher la suite" row, exactly like the
    site — instead of dumping 191 rows (or, before 1.16.5, stopping at page 1).
    """
    page_search = "/engine/ajax/search.php"

    def _diag(msg: str):
        try:
            from .. import logsetup as _ls
            _ls.warning(f"french-stream search: {msg}")
        except Exception:
            pass

    page = max(1, int(page or 1))
    global website_origin
    if _rust.enabled():
        try:
            origin = website_origin or KNOWN_ORIGINS[0]
            return _rust.french_stream_search(query, page, origin)
        except Exception as e:
            _rust_fallback("search", e)

    ckey = f"french-stream:search-page-v4:{query.strip().lower()}:{page}"
    # 1 h: the catalogue barely changes and a cached page is what makes a
    # repeated search instant instead of hitting the anti-bot again.
    cached = httpcache.get(ckey, 3600)
    if cached is not None:
        try:
            data = json.loads(cached)
            cards = [
                SearchResult(c[0], c[1], c[2], list(c[3] or []),
                             (c[4] if len(c) > 4 else None))
                for c in (data.get("cards") or [])
            ]
            if cards:
                return cards, bool(data.get("has_more"))
        except Exception:
            pass

    origins = [website_origin] + [
        o for o in KNOWN_ORIGINS
        if o.rstrip("/") != website_origin.rstrip("/")
    ]
    response = None
    last_error = ""
    challenge_size = 0
    # Two full passes: the first can hit a cold anti-robot challenge while
    # the cookie is being minted; the second runs after a short backoff.
    # A genuine empty result is a valid short page and is accepted (never
    # turned into a "blocked" error).
    global _last_search_at
    for attempt in range(2):
        hard_403 = True
        for origin in origins:
            try:
                wait = _MIN_SEARCH_INTERVAL - (time.monotonic() - _last_search_at)
                if wait > 0:
                    time.sleep(wait)
                _last_search_at = time.monotonic()
                candidate = _post(
                    origin + page_search,
                    data={"query": query, "page": page},
                    headers={"Referer": f"{origin}/"},
                    timeout=15,
                )
                candidate.raise_for_status()
                hard_403 = False
                candidate_body = candidate.text or ""
                if _is_challenge_page(candidate_body):
                    last_error = f"blocked at {origin} ({len(candidate_body)} B)"
                    challenge_size = len(candidate_body)
                    continue
                response = candidate
                if origin.rstrip("/") != website_origin.rstrip("/"):
                    _diag(f"mirror switched to {origin}")
                    website_origin = origin.rstrip("/")
                break
            except Exception as e:
                last_error = f"{type(e).__name__}: {e}"
                # A plain 403 from every mirror is a blocked endpoint: retrying
                # the same requests only makes the user wait. Fall through to
                # the caller's sitemap fallback immediately.
                if "403" not in str(e) and getattr(
                        getattr(e, "response", None), "status_code", None) != 403:
                    hard_403 = False
                continue
        if response is not None:
            break
        if hard_403:
            break
        if attempt == 0:
            # Fresh session + challenge GET before the second full pass.
            time.sleep(0.6)
            _recover_session(origins[0])
    if response is None:
        _diag(f"request failed page={page} err={last_error}")
        if challenge_size:
            _diag(f"anti-robot challenge page (page {page}, "
                  f"{challenge_size} bytes)")
        # The UI must say "blocked/unreachable", NOT "0 results" — a block is
        # not an empty catalogue. `search()` below keeps the old [] contract
        # for compatibility; the interactive handler catches this exception.
        raise FrenchStreamUnavailable(last_error or "blocked")

    body = response.text or ""
    low = body.lower()
    if "verification" in low and "anti-robot" in low:
        _diag(f"anti-robot challenge page (page {page}, {len(body)} bytes)")
    elif "cloudflare" in low or "cf-ray" in low or "just a moment" in low:
        _diag(f"cloudflare challenge page (page {page}, {len(body)} bytes)")

    cards = _parse_search_cards(body)
    has_more = bool(cards) and _page_has_more(body)
    if cards:
        try:
            httpcache.store(ckey, json.dumps({
                "cards": [[r.title, r.url, r.img, r.genres, r.seasons]
                          for r in cards],
                "has_more": has_more,
            }, ensure_ascii=False))
        except Exception:
            pass
    else:
        _diag(f"0 results parsed from {len(body)}-byte response "
              f"(page {page}, status={getattr(response, 'status_code', '?')})")
    return cards, has_more


def search(query: str) -> list[SearchResult]:
    """Backward-compatible helper: the FIRST page, [] when blocked/dead.

    The site's AJAX search endpoint has started answering HTTP 403 even to a
    real browser (the public sitemaps still answer 200). In that case fall
    back to a local title search over the sitemap URLs so the source keeps
    listing titles instead of a misleading "0 results".
    """
    try:
        cards, _has_more = search_page(query, 1)
    except FrenchStreamUnavailable:
        return sitemap_search(query)
    return cards


# ── Sitemap fallback ──────────────────────────────────────────────────
# Used only when the AJAX search is blocked. The three sitemap files carry
# roughly 50k catalogue URLs; parsing them once and caching the URL list
# makes the fallback cheap on the next search. Titles are derived from the
# slug, which is enough to pick a result: get_content() loads the real page
# (title, poster, players) once the user selects it.
_SITEMAP_TTL = 6 * 3600
_SITEMAP_MAX_FILES = 12
_SITEMAP_MAX_RESULTS = 40
_SLUG_JUNK = {
    "film", "films", "streaming", "complet", "complete", "gratuit",
    "vf", "vostfr", "vfq", "hd", "1080p", "720p", "4k", "en", "ligne",
    "regarder", "voir", "series", "serie", "saison",
}


def _slug_norm(text: str) -> str:
    import unicodedata
    text = unicodedata.normalize("NFKD", text or "")
    text = "".join(ch for ch in text if not unicodedata.combining(ch))
    return re.sub(r"[^a-z0-9]+", " ", text.lower()).strip()


def _sitemap_page_urls(origin: str) -> list[str]:
    """All content URLs from the sitemap index, cached for a few hours."""
    host = _host_of(origin)
    key = f"french-stream:sitemap-pages-v1:{host}"
    cached = httpcache.get(key, _SITEMAP_TTL)
    if cached:
        try:
            data = json.loads(cached)
            if isinstance(data, list) and data:
                return data
        except Exception:
            pass
    urls: list[str] = []
    try:
        base = origin.rstrip("/")
        index = _get(base + "/sitemap.xml", timeout=20)
        if getattr(index, "status_code", 0) == 200:
            locs = [
                sm for sm in re.findall(r"<loc>([^<]+)</loc>", index.text or "")
                if sm.startswith("http")
            ][:_SITEMAP_MAX_FILES]
            if locs:
                # Fetch the sitemap shards concurrently: they are several MB
                # each and a first fallback should not take 10+ seconds.
                from concurrent.futures import ThreadPoolExecutor
                import threading as _threading
                tls = _threading.local()

                def _fetch(sm):
                    s = getattr(tls, "sess", None)
                    if s is None:
                        s = cffi_requests.Session(
                            impersonate="chrome", curl_options=DNS_OPTIONS)
                        tls.sess = s
                    try:
                        r = s.get(sm, timeout=30)
                        return r.text if r.status_code == 200 else ""
                    except Exception:
                        return ""

                with ThreadPoolExecutor(max_workers=min(4, len(locs))) as pool:
                    for text in pool.map(_fetch, locs):
                        if text:
                            urls.extend(re.findall(r"<loc>([^<]+)</loc>", text))
    except Exception:
        urls = []
    # Only real content pages: /<numeric id>-<slug>.html
    urls = [
        u for u in dict.fromkeys(urls)
        if re.search(r"/\d+-[^/]*\.html(?:$|\?)", u)
    ]
    if urls:
        try:
            httpcache.store(key, json.dumps(urls))
        except Exception:
            pass
    return urls


def _slug_of(url: str) -> str:
    try:
        path = urllib.parse.urlsplit(url).path
    except Exception:
        return ""
    name = path.rstrip("/").rsplit("/", 1)[-1]
    if name.endswith(".html"):
        name = name[:-5]
    m = re.match(r"^\d+-(.*)$", name)
    return m.group(1) if m else name


def _display_title(slug: str) -> str:
    parts = [p for p in slug.split("-") if p]
    while parts and (parts[-1].lower() in _SLUG_JUNK
                     or re.fullmatch(r"(?:19|20)\d{2}", parts[-1])):
        parts.pop()
    return " ".join(parts).strip() or slug.replace("-", " ").strip()


def sitemap_search(query: str) -> list[SearchResult]:
    """Title search over the catalogue sitemap (AJAX search blocked)."""
    q = _slug_norm(query)
    q_tokens = [t for t in q.split() if t]
    if not q_tokens:
        return []
    origins = [website_origin] + [
        o for o in KNOWN_ORIGINS
        if o.rstrip("/") != website_origin.rstrip("/")
    ]
    urls: list[str] = []
    for origin in origins:
        urls = _sitemap_page_urls(origin)
        if urls:
            break
    if not urls:
        return []

    movies: list[tuple[str, str]] = []
    series: dict[str, dict[int, str]] = {}
    for url in urls:
        slug = _slug_of(url)
        if not slug:
            continue
        words = _slug_norm(slug).split()
        if not all(tok in words for tok in q_tokens):
            continue
        m = re.match(r"^(.+?)-saison-(\d+)(?:-.*)?$", slug, re.I)
        if m:
            base = m.group(1)
            seasons = series.setdefault(base.lower(), {})
            seasons.setdefault(int(m.group(2)), url)
        else:
            movies.append((slug, url))

    out: list[tuple[int, int, str, SearchResult]] = []
    for slug, url in movies:
        title = _display_title(slug)
        norm = _slug_norm(title)
        score = 0 if norm == " ".join(q_tokens) else (
            1 if norm.startswith(" ".join(q_tokens)) else 2)
        out.append((score, len(title), title, SearchResult(
            title, url, "", [],
        )))
    for base, seasons in series.items():
        if not seasons:
            continue
        title = _display_title(base)
        ordered = [
            {"n": n, "url": seasons[n], "poster": ""}
            for n in sorted(seasons)
        ]
        norm = _slug_norm(title)
        score = 0 if norm == " ".join(q_tokens) else (
            1 if norm.startswith(" ".join(q_tokens)) else 2)
        out.append((score, len(title), title, SearchResult(
            title, ordered[0]["url"], "", [], ordered,
        )))
    out.sort(key=lambda row: (row[0], row[1], row[2].lower()))
    return [row[3] for row in out[:_SITEMAP_MAX_RESULTS]]


def _parse_search_cards(body: str) -> list[SearchResult]:
    results: list[SearchResult] = []

    soup = parse_html(body)

    for result in soup.find_all("div", {"class": "search-item"}):
        title_tag = result.find("div", {"class": "search-title"})
        title: str = clean_text(title_tag.text) if title_tag is not None else ""
        if not title:
            # Une carte sans .search-title mais avec un <img alt>/<a> reste
            # un résultat : on la garde au lieu de la jeter.
            img_alt = result.find("img")
            title = clean_text(
                (img_alt.get("alt") or "") if img_alt is not None else ""
            )

        # ── Series card ──────────────────────────────────────────────
        # `search-item search-series` has NO onclick/<a>: the seasons live in
        # a data-seasons JSON attribute. Skipping it hid whole shows (e.g.
        # "FROM - série", first result on the site) from the app.
        classes = result.get("class") or []
        raw_seasons = result.attrs.get("data-seasons")
        if raw_seasons or "search-series" in classes:
            seasons = []
            try:
                parsed = json.loads(raw_seasons or "[]")
                for season in parsed if isinstance(parsed, list) else []:
                    if not isinstance(season, dict):
                        continue
                    rel = season.get("l") or ""
                    if not rel:
                        continue
                    url = rel if str(rel).startswith("http") else website_origin + rel
                    seasons.append({
                        "n": season.get("n") or len(seasons) + 1,
                        "url": url,
                        "poster": _abs_img(season.get("p") or ""),
                    })
            except Exception:
                seasons = []
            if seasons:
                first = seasons[0]
                if not title:
                    title = clean_text(first["url"].rstrip("/").rsplit("/", 1)[-1])
                link = first["url"]
                if any(r.url == link for r in results):
                    continue
                results.append(SearchResult(
                    title, link, first.get("poster") or "", [], seasons,
                ))
            continue

        # Single or double quotes, and an <a href> template as a fallback:
        # the skin has shipped both layouts.
        onclick = result.attrs.get("onclick", "") or ""
        if "location.href" not in onclick:
            onclick = str(
                [v for k, v in result.attrs.items() if k == "onclick"] or ""
            )
        m = re.search(r"""location\.href\s*=\s*['"]([^'"]+)['"]""", onclick)
        rel = m.group(1) if m else ""
        if not rel:
            anchor = result.find("a", href=True)
            rel = anchor["href"] if anchor is not None else ""
        if not rel:
            continue  # bandeau pub sans lien : on saute, pas tout le reste
        if not title:
            title = clean_text(rel.rstrip("/").rsplit("/", 1)[-1].split("-", 1)[-1])
        link: str = rel if rel.startswith("http") else website_origin + rel
        try:
            img_tag = result.find("img")
            img: str = _abs_img((img_tag.attrs.get("src") or "") if img_tag else "")
        except AttributeError:
            img: str = ""  # no image

        genres: list[str] = []  # unknow

        if any(r.url == link for r in results):
            continue  # site sends the same card twice (promo + real)
        results.append(SearchResult(title, link, img, genres))

    return results


def _cached_json(url: str, ttl: int = 300):
    """Small JSON GET cache for the studio API (ep-data/film_api).

    Backing out of a season and selecting it again used to re-download the
    same JSON every time. 5 min is short enough for new episodes to appear.
    """
    key = f"french-stream:json:{url}"
    cached = httpcache.get(key, ttl)
    if cached is not None:
        try:
            data = json.loads(cached)
            if isinstance(data, dict):
                return data
        except Exception:
            pass
    try:
        r = _get(url, timeout=15)
        r.raise_for_status()
        data = r.json()
        if isinstance(data, dict):
            httpcache.store(key, json.dumps(data))
            return data
    except Exception:
        pass
    return None


_player_alive_cache: dict = {}
_player_alive_lock = __import__("threading").Lock()
_PLAYER_ALIVE_TTL = 300.0
_PLAYER_DEAD_TTL = 120.0


def _probe_embed(link: str):
    """One cheap HEAD on an embed page (per-thread session, hard timeout)."""
    from . import player as _player
    host = link.split("/")[2]
    return _player._scraper().head(
        link,
        headers={"Referer": f"https://{host}/"},
        impersonate="chrome",
        timeout=(3, 4),
    )


def _player_alive(link: str) -> bool:
    """Fast cached liveness probe for one embed row.

    The studio API keeps deleted embeds for a long time (voe → 404); probing
    every row on every content load used to cost 8-30 s. This is now a HEAD
    with a hard 4 s budget, never a full stream extraction: the expensive
    resolution (and the 30 s-ad check) already runs in parallel in the player
    menu, where the user expects a short wait. A slow/blocked host is kept
    (fail-open) so a hiccup never hides a working source.
    """
    import time as _time
    now = _time.time()
    with _player_alive_lock:
        ent = _player_alive_cache.get(link)
        if ent and now - ent[1] < ent[2]:
            return ent[0]
    from . import player as _player
    ok = True
    try:
        r = _probe_embed(link)
        ok = _player.embed_status(getattr(r, "status_code", 0)) != "dead"
    except Exception as exc:
        code = getattr(getattr(exc, "response", None), "status_code", None)
        if code is None:
            import re as _re
            m = _re.search(r"\b(40[0-9]|41[0-9])\b", str(exc))
            code = int(m.group(1)) if m else None
        if code and _player.embed_status(code) == "dead":
            ok = False
        # Any other failure: keep the row (do not hide a working source).
    ttl = _PLAYER_ALIVE_TTL if ok else _PLAYER_DEAD_TTL
    with _player_alive_lock:
        _player_alive_cache[link] = (ok, now, ttl)
        if len(_player_alive_cache) > 400:
            for old in sorted(_player_alive_cache.items(),
                              key=lambda kv: kv[1][1])[:80]:
                _player_alive_cache.pop(old[0], None)
    return ok


def get_movie(url: str, content: str) -> FrenchStreamMovie:
    soup = parse_html(content)

    og = soup.find("meta", {"property": "og:title"})
    if og and og.attrs.get("content"):
        title = og.attrs["content"]
    else:
        title = clean_text(soup.title.get_text(strip=True)) if soup.title else url.rstrip("/").split("/")[-1].replace("-", " ").title()

    img: str = ""
    try:
        img: str = _abs_img(soup.find("img", {"class": "dvd-thumbnail"}).attrs["src"])
    except AttributeError:
        img: str = ""
    genres: list[str] = []
    slist = soup.find("ul", {"id": "s-list"})
    if slist:
        li_tags = slist.find_all("li")
        if len(li_tags) > 1:
            for genre in li_tags[1].find_all("a"):
                if genre.text:
                    genres.append(genre.text)

    players: list[Player] = []
    movie_id = url.rstrip("/").split("/")[-1].split("-")[0]

    movie_info = _cached_json(
        f"{website_origin}/engine/ajax/film_api.php?id={movie_id}"
    )
    if not movie_info:
        return FrenchStreamMovie(title, url, img, genres, players)

    raw_players = movie_info.get("players") if isinstance(movie_info, dict) else None
    if not isinstance(raw_players, dict):
        return FrenchStreamMovie(title, url, img, genres, players)
    # Build the candidate rows first, then probe them CONCURRENTLY. The
    # probes are independent network calls (2-8 s each on slow hosts); doing
    # them one after another made the first movie selection take 7-30 s.
    # Order is preserved so the player menu stays stable between visits.
    rows: list[tuple[str, str]] = []
    seen: set[str] = set()
    for player_name, player_links in raw_players.items():
        if not isinstance(player_links, dict):
            continue
        for lang, link in player_links.items():
            # Unwrap fsprotect.link first: the wrapper host hides the real
            # embed, and the dead-host filter must see the real target.
            link = unwrap_protect_embed(link)
            if not _is_usable_player_link(link) or link in seen:
                continue  # dead host (trakx/netu) or non-URL code
            # dedup: most films expose the SAME embed under default/vostfr/vff,
            # which used to show 3 indistinguishable rows.
            seen.add(link)
            rows.append((player_name + " " + lang, link))

    if rows:
        try:
            from concurrent.futures import ThreadPoolExecutor
            with ThreadPoolExecutor(max_workers=min(8, len(rows))) as pool:
                alive = list(pool.map(lambda row: _player_alive(row[1]), rows))
        except Exception:
            alive = [_player_alive(row[1]) for row in rows]
        for (label, link), ok in zip(rows, alive):
            if ok:
                players.append(Player(label, link))

    return FrenchStreamMovie(title, url, img, genres, players)


def get_series_season(url: str, content: str) -> FrenchStreamSeason:
    soup = parse_html(content)

    og = soup.find("meta", {"property": "og:title"})
    if og and og.attrs.get("content"):
        title = og.attrs["content"]
    else:
        title = soup.title.get_text(strip=True) if soup.title else url.rstrip("/").split("/")[-1].replace("-", " ").title()
    img = ""
    try:
        img = _abs_img(soup.find("img", {"class": "dvd-thumbnail"}).attrs["src"])
    except AttributeError:
        img = ""
    serie_id = url.rstrip("/").split("/")[-1].split("-")[0]

    serie_info = _cached_json(f"{website_origin}/ep-data.php?id={serie_id}")
    if not isinstance(serie_info, dict):
        return FrenchStreamSeason(title, url, {}, img)

    episodes: dict[str, list[Episode]] = {}

    # The API exposes one dict per language (vo/vostfr/vf, sometimes vff/vfq)
    # plus a metadata "info" dict. Read the language keys dynamically so a
    # renamed/added track is never silently dropped.
    for lang, payload in serie_info.items():
        if lang == "info" or not isinstance(payload, dict):
            continue
        lang_eps = get_episodes_from_lang(lang, serie_info)
        if lang_eps:
            episodes[lang] = lang_eps

    return FrenchStreamSeason(title, url, episodes, img)


def get_episodes_from_lang(lang: str, serie_info: dict):
    episodes_raw = (serie_info or {}).get(lang) or {}
    if not isinstance(episodes_raw, dict):
        return []
    episodes: list[Episode] = []

    def _num(key):
        try:
            return (0, int(key))
        except (TypeError, ValueError):
            return (1, str(key))

    # API dicts arrive in JSON order; numeric sort keeps 2 before 10 and
    # avoids a jumbled / seemingly longer episode list.
    for number, players_raw in sorted(episodes_raw.items(),
                                      key=lambda kv: _num(kv[0])):
        if not isinstance(players_raw, dict):
            continue
        players: list[Player] = []
        seen_links: set[str] = set()
        for player_name, link in players_raw.items():
            # French-Stream wraps uqload/voe/netu/dood/filmoon in its
            # fsprotect.link redirector; unwrapping restores a real host so
            # the resolver (and the dead-host filter) can handle the row.
            link = unwrap_protect_embed(link)
            if not _is_usable_player_link(link) or link in seen_links:
                continue  # dead host (trakx/netu), duplicate or non-URL code
            seen_links.add(link)
            players.append(Player(player_name, link))
        # Do not list announced-but-empty episodes (no playable host).
        if players:
            episodes.append(Episode(f"Episode {number}", players))

    return episodes


def get_content(url: str):
    if _rust.enabled():
        try:
            origin = website_origin or KNOWN_ORIGINS[0]
            return _rust.french_stream_content(url, origin)
        except Exception as e:
            _rust_fallback("content", e)

    # A saved/resumed URL may still use the previous domain. Season and movie
    # pages are host-agnostic, so follow the mirror that actually answers.
    try:
        cur = urllib.parse.urlsplit(website_origin)
        parts = urllib.parse.urlsplit(url)
        known_hosts = {
            (urllib.parse.urlsplit(o).hostname or "").lower()
            for o in KNOWN_ORIGINS
        }
        if ((parts.hostname or "").lower() in known_hosts
                and parts.netloc.lower() != cur.netloc.lower()):
            url = urllib.parse.urlunsplit(
                (cur.scheme, cur.netloc, parts.path, parts.query,
                 parts.fragment))
    except Exception:
        pass
    ckey = f"french-stream:content:{url}"
    content = httpcache.get(ckey, 300)
    if content is None:
        response = _get(url)
        response.raise_for_status()
        content = response.text or ""
        if _is_challenge_page(content):
            # Never hand the spinner page to the parser: it lacks the
            # "episodes-" marker, so the season used to be treated as a MOVIE
            # with zero players ("no players found", no VF/VOSTFR). Return a
            # FLAGGED (empty) season instead of raising, so every caller can
            # show a precise "site is blocking" message without crashing.
            slug = url.rstrip("/").split("/")[-1].rsplit(".", 1)[0]
            blocked = FrenchStreamSeason(slug, url, {})
            blocked.blocked = True
            return blocked
        if cacheable_body(content):
            httpcache.store(ckey, content)

    # The site's season pages carry an "episodes-" marker, but a skin change
    # can remove it while the URL still says "-saison-N". Without this hint
    # such a season was parsed as a MOVIE: zero players, no VF/VOSTFR, and
    # the user saw "no players found" instead of the episode list.
    if ('"episodes-' in content
            or re.search(r"[-/](?:saison|season)[-_]?\d+", url, re.I)):
        return get_series_season(url, content)
    return get_movie(url, content)


if __name__ == "__main__":
    print(
        get_series_season(
            "https://fs26.lol/s-tv/15112935-mercredi-saison-1.html"
        )
    )
