from curl_cffi import requests as cffi_requests
from .objects import (
    SearchResult,
    CoflixSeason,
    CoflixSeries,
    SeasonAccess,
    EpisodeAccess,
    Episode,
    Player,
    CoflixMovie,
)
from .utils import (cacheable_body, clean_text, load_origin as resilient_origin,
                    parse_html, store_origin)
import base64
import json
import re
import threading
import urllib.parse
from ..net_config import DNS_OPTIONS

website_origin = ""
scraper = cffi_requests.Session(impersonate="chrome", curl_options=DNS_OPTIONS)

from .. import cloudflare  # noqa: E402 (deliberate late import — order matters)
from .. import httpcache  # noqa: E402 (persistent search cache)
from .. import rust_engine as _rust




def _rust_fallback(what: str, exc: Exception) -> None:
    try:
        from .. import logsetup
        logsetup.warning(
            f"coflix rust {what} failed, falling back to Python: "
            f"{type(exc).__name__}: {exc}"
        )
    except Exception:
        pass


def _get(url, **kw):
    """
    GET that rides a cf_clearance cookie if set, and — on a Cloudflare block
    — asks FlareSolverr to auto-solve the challenge, then retries once.
    Cascade : curl_cffi → FlareSolverr → manual cf_clearance → block message.
    On HTTP 429 (rate‑limit) sleeps 3 s and retries once.
    """
    import time as _time

    base_headers = kw.pop("headers", {})
    kw.setdefault("timeout", (6, 20))  # fail fast on a dead mirror

    def _fetch():
        cf = cloudflare.get_cf_headers(url)
        h = {**cf, **base_headers} if cf else dict(base_headers)
        return scraper.get(url, headers=h, **kw) if h else scraper.get(url, **kw)

    for attempt in range(2):
        resp = _fetch()
        if cloudflare.is_blocked(resp) and cloudflare.solve_and_store(url):
            resp = _fetch()
        if resp.status_code == 429 and attempt == 0:
            _time.sleep(3)
            continue
        return resp
    return resp


from .config import portals  # noqa: E402 (deliberate late import — order matters)

from ..i18n import t  # noqa: E402 (late import like cloudflare — order matters)


def _get_cached(url: str, ttl: int = 600) -> str:
    """GET a catalogue/content page with a short TTL cache.

    Coflix pages are heavy (400-450 KB) and a content view needs TWO of them
    (movie page + player aggregator), which cost ~3 s on a slow link. Caching
    the body makes every revisit instantaneous while a 10-minute TTL keeps
    new episodes visible quickly."""
    ckey = f"coflix:page:{url}"
    body = httpcache.get(ckey, ttl)
    if body is not None:
        return body
    response = _get(url)
    response.raise_for_status()
    body = response.text or ""
    if cacheable_body(body):
        httpcache.store(ckey, body)
    return body


def forget_origin() -> None:
    """Drop the settled mirror so the next call re-resolves it.

    Coflix rotates domains every few days (coflix.ac → coflix.cymru → …) and
    the settled origin is persisted for 24 h. Serving a DEAD mirror made the
    source look like it "no longer gives anything" — every request failing on
    a host that had moved. Callers use this after a network failure so the
    next attempt heals itself instead of staying broken for a day.
    """
    global website_origin
    website_origin = ""
    try:
        from .utils import remove_origin

        remove_origin("coflix")     # only OUR entry: other sources keep theirs
    except Exception:
        pass


def _origin_alive(origin: str, timeout: float = 8.0) -> bool:
    """Cheap liveness check for a CACHED mirror (one small GET)."""
    if not origin:
        return False
    try:
        resp = cloudflare.cf_get(scraper, origin.rstrip("/") + "/",
                                 timeout=timeout)
        if resp is None:
            return False
        status = getattr(resp, "status_code", 0) or 0
        if status >= 400 or status == 0:
            return False
        return not cloudflare.is_blocked(resp)
    except Exception:
        return False


def get_website_url(portal=portals["coflix"]):
    global website_origin

    if website_origin:
        return

    cached = resilient_origin("coflix")
    if cached:
        # A cached mirror is only trusted after ONE cheap probe: domains move,
        # and a dead entry used to break the source for the whole 24 h TTL.
        if not _origin_alive(cached):
            forget_origin()
        else:
            website_origin = cached
            return

    base = portal if portal.startswith("http") else "https://" + portal

    # Route through cf_get : retries transient DNS / "connection reset" errors,
    # then falls back to a plain request and DoH (bypasses ISP DNS blocking of
    # the coflix mirror) — and follows the redirect to the live domain, so
    # website_origin settles on the current mirror (coflix.cymru → coflix.esq…).
    response = cloudflare.cf_get(scraper, base, timeout=20)
    if response is None:
        raise RuntimeError("Coflix unreachable (network/DNS/TLS).")
    response.raise_for_status()

    website_origin = str(response.url).rstrip("/")
    store_origin("coflix", website_origin)





def _norm_img(src: str) -> str:
    """Normalise a cover URL (Coflix serves protocol-relative //image.tmdb.org)."""
    src = (src or "").strip()
    if src.startswith("//"):
        return "https:" + src
    return src


def _cards_from_soup(soup) -> list[SearchResult]:
    """Result cards (anchor /film|serie/ + img alt/src) from any Coflix
    listing page — shared by text search and the homepage latest grid."""
    results: list[SearchResult] = []
    seen = set()
    for a in soup.find_all("a", href=True):
        href = a["href"]
        if not re.search(r"/(film|serie)/[^/]+/?$", href) or href in seen:
            continue
        if href and not href.startswith("http"):
            href = website_origin.rstrip("/") + "/" + href.lstrip("/")
        # Poster de LA carte uniquement : remonter au parent prenait le
        # poster d'une carte voisine sur les liens texte sans image.
        img = a.find("img")
        if img is None:
            continue
        title = clean_text(img.get("alt") or "")
        cover = _norm_img(img.get("src") or img.get("data-src") or "")
        if not title:
            continue
        seen.add(href)
        results.append(SearchResult(title, href, cover, []))
    return results


def _homepage_shortlinks(soup) -> list[tuple[int, str, str]]:
    """Homepage cards using WordPress short links (``/?p=<id>``).

    The 2026 homepage stopped emitting canonical ``/film/…`` anchors: the
    same card links to ``?p=<id>`` instead, so ``_cards_from_soup`` (which
    requires /film|serie/) returned an empty "latest" list.
    """
    out: list[tuple[int, str, str]] = []
    seen: set[int] = set()
    for a in soup.find_all("a", href=True):
        m = re.search(r"[?&]p=(\d+)", a["href"])
        if not m:
            continue
        img = a.find("img")
        if img is None:
            continue
        title = clean_text(img.get("alt") or "")
        if not title:
            continue
        post_id = int(m.group(1))
        if post_id in seen:
            continue
        seen.add(post_id)
        out.append((post_id, title,
                    _norm_img(img.get("src") or img.get("data-src") or "")))
    return out


def _canonical_links(post_ids: list[int]) -> dict[int, str]:
    """id → canonical URL, in two batched WP REST calls (movies + series)."""
    if not post_ids:
        return {}
    ids = ",".join(str(i) for i in post_ids)
    links: dict[int, str] = {}
    for kind in ("movies", "series"):
        try:
            r = _get(
                f"{website_origin.rstrip('/')}/wp-json/wp/v2/{kind}"
                f"?include={ids}&per_page=100"
            )
            for row in r.json() or []:
                if not isinstance(row, dict):
                    continue
                if row.get("id") and row.get("link"):
                    links[int(row["id"])] = str(row["link"])
        except Exception:
            continue
    return links


def latest(limit: int = 12) -> list[SearchResult]:
    """Newest homepage additions (the front-page grid is reverse-chronological)."""
    try:
        body = _get_cached(website_origin.rstrip("/") + "/", 120)
    except Exception:
        return []
    soup = parse_html(body)
    results = _cards_from_soup(soup)
    if results:
        return results[:limit]

    cards = _homepage_shortlinks(soup)
    links = _canonical_links([c[0] for c in cards[:limit]])
    return [
        SearchResult(title, links[post_id], cover, [])
        for post_id, title, cover in cards[:limit]
        if post_id in links
    ]


def _search_html(query: str) -> list[SearchResult]:
    """
    Search via the site's own results page (/?s=…). Each result is a
    ``.md-manga-card`` whose <a> gives the /film|serie/ URL and whose <img>
    carries BOTH the poster (src) and the title (alt) — so the preview pane
    gets real posters, unlike the imageless WP REST endpoint.
    """
    page = website_origin.rstrip("/") + "/?s=" + urllib.parse.quote(query)
    ckey = f"coflix:search:{query.strip().lower()}"
    body = httpcache.get(ckey, 600)
    if body is None:
        response = _get(page)
        response.raise_for_status()
        body = response.text or ""
        if cacheable_body(body):
            httpcache.store(ckey, body)
    return _cards_from_soup(parse_html(body))


def _search_rest(query: str, per_page: int = 100) -> list[SearchResult]:
    """WordPress REST search: titles + URLs, up to 100 items.

    This is the COMPLETE index — the ``/?s=`` results page only renders a
    handful of cards (coflix.ac lists 3 for "Naruto" while the index has 5),
    which silently hid series (Boruto Next Generations, Shippuden) and the
    ``/anime/`` URLs that ``_cards_from_soup`` ignores.

    100 is enough to exceed the site's visible first page (16 cards for
    "the") without the 15-18 s per-page cost of walking pages 2+; the HTML
    page + this index are merged below.
    """
    page = (website_origin.rstrip("/")
            + f"/wp-json/wp/v2/search?per_page={per_page}&search="
            + urllib.parse.quote(query))
    response = _get(page)
    if getattr(response, "status_code", None) == 429:
        raise RuntimeError("Coflix 429 — search temporarily blocked by the site")
    response.raise_for_status()
    data = response.json()
    if not isinstance(data, list):
        return []
    out: list[SearchResult] = []
    seen: set[str] = set()
    for r in data:
        if not (isinstance(r, dict) and r.get("title") and r.get("url")):
            continue
        title = r["title"]
        if isinstance(title, dict):
            title = title.get("rendered") or ""
        key = str(r["url"]).rstrip("/").lower()
        if key in seen:
            continue
        seen.add(key)
        out.append(SearchResult(str(title), r["url"], "", []))
    return out


def _merge_results(html_results: list, rest_results: list) -> list:
    """Merge the results page (posters) with the complete REST index."""
    def _norm(u: str) -> str:
        return (u or "").rstrip("/").lower()

    have = {_norm(r.url) for r in html_results}
    # A film/serie card and its /anime/ REST twin are the SAME work.
    slugs = {_norm(r.url).rsplit("/", 1)[-1] for r in html_results}
    merged = list(html_results)
    for r in rest_results:
        if _norm(r.url) in have or _norm(r.url).rsplit("/", 1)[-1] in slugs:
            continue
        have.add(_norm(r.url))
        merged.append(r)
    return merged


def _has_network_error(exc: Exception) -> bool:
    """True when *exc* looks like "the mirror is gone" rather than a site bug."""
    text = f"{type(exc).__name__} {exc}".lower()
    return any(m in text for m in (
        "connection", "timeout", "timed out", "dns", "resolve", "ssl", "tls",
        "unreachable", "reset", "refused", "403", "429", "blocked",
        "curl", "name or service",
    ))


_coflix_poster_local = threading.local()


def _coflix_poster_session():
    session = getattr(_coflix_poster_local, "session", None)
    if session is None:
        session = cffi_requests.Session(
            impersonate="chrome", curl_options=DNS_OPTIONS
        )
        _coflix_poster_local.session = session
    return session


def _page_cover(url: str) -> str:
    """Return the poster URL for a Coflix search result.

    The HTML results page carries posters for its own cards, but the complete
    WordPress REST index (series, /anime/ pages) does not. Reading those pages
    fills the gap; the cover is cached for 6 h like the other Coflix pages.
    """
    if not url:
        return ""
    key = f"coflix:poster-v1:{url}"
    cached = httpcache.get(key, 6 * 3600)
    if cached is not None:
        try:
            payload = json.loads(cached)
            if isinstance(payload, dict):
                return str(payload.get("cover") or "")
        except Exception:
            pass
    cover = ""
    try:
        resp = cloudflare.cf_get(_coflix_poster_session(), url, timeout=15)
        if getattr(resp, "status_code", 0) == 200:
            body = resp.text or ""
            cover = _extract_cover(parse_html(body), body)
    except Exception:
        cover = ""
    try:
        httpcache.store(key, json.dumps({"cover": cover}))
    except Exception:
        pass
    return cover


def enrich_posters(results: list[SearchResult]) -> list[SearchResult]:
    """Fill missing Coflix posters in place, concurrently (best effort)."""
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
    return results


def search(query: str, with_posters: bool = False) -> list[SearchResult]:
    if _rust.enabled() and website_origin:
        try:
            rows = _rust.coflix_search(query, website_origin)
            return enrich_posters(rows) if with_posters else rows
        except Exception as e:
            _rust_fallback("search", e)
    """
    Search Coflix (WordPress site — the old /suggest.php 500s).

    BOTH indexes are merged, not swapped: the HTML page carries posters but
    only a few cards, while the REST endpoint is complete (series +
    ``/anime/`` pages included). HTML rows keep their poster; REST-only rows
    are appended, so the list is never shorter than the catalogue.

    The MERGED list is cached (10 min): re-running the same search used to
    re-hit the 400 KB results page AND the REST index (~44 s on a slow link).

    SELF-HEALING MIRROR: Coflix rotates domains every few days. When every
    request fails, that is almost always a moved domain — not "this source has
    nothing". The cached origin is dropped, re-resolved, and the search retried
    ONCE, so a user never has to clear a cache by hand.
    """
    ckey = f"coflix:search-merged:{query.strip().lower()}"
    cached = httpcache.get(ckey, 600)
    if cached is not None:
        try:
            import json as _json
            rows = _json.loads(cached)
            if isinstance(rows, list) and rows:
                cards = [SearchResult(r[0], r[1], r[2], list(r[3] or []))
                         for r in rows]
                return enrich_posters(cards) if with_posters else cards
        except Exception:
            pass

    def _attempt() -> list:
        html_results: list[SearchResult] = []
        failure: Exception | None = None
        try:
            html_results = _search_html(query)
        except Exception as exc:      # noqa: BLE001 - reported to the caller
            failure = exc
        rest_results: list[SearchResult] = []
        try:
            rest_results = _search_rest(query)
        except RuntimeError as exc:
            # 429 = the site is throttling us: surface it, do not hide it.
            if not html_results:
                raise exc
        except Exception as exc:      # noqa: BLE001
            failure = failure or exc
        if not html_results and not rest_results and failure is not None:
            raise failure
        return _merge_results(html_results, rest_results)

    try:
        results = _attempt()
    except Exception as exc:          # noqa: BLE001
        if not _has_network_error(exc):
            raise
        # The mirror moved: resolve a fresh one and try exactly once more.
        try:
            forget_origin()
            get_website_url()
        except Exception:
            raise exc from None
        results = _attempt()

    if not results:
        return []
    if with_posters:
        results = enrich_posters(results)
    try:
        import json as _json
        httpcache.store(ckey, _json.dumps(
            [[r.title, r.url, r.img, r.genres] for r in results],
            ensure_ascii=False,
        ))
    except Exception:
        pass
    return results


def get_players(players_url: str) -> list[Player]:
    """
    Get list of players from a player URL.

    Args:
        players_url: URL to fetch players from

    Returns:
        List of Player objects
    """

    headers = {
        "Accept": "text/html,application/xhtml+xml,application/xml;q=0.9,*/*;q=0.8",
        "Accept-Language": "fr-FR,en-US;q=0.7,en;q=0.3",
        "Sec-GPC": "1",
        "Upgrade-Insecure-Requests": "1",
        "Sec-Fetch-Dest": "document",
        "Sec-Fetch-Mode": "navigate",
        "Sec-Fetch-Site": "cross-site",
        "Sec-Fetch-User": "?1",
        "Priority": "u=0, i",
        "Referer": website_origin,
    }

    ckey = f"coflix:page:{players_url}"
    cached = httpcache.get(ckey, 600)
    if cached is not None:
        content = cached
        response = None
    else:
        response = _get(players_url, headers=headers)
        content = response.text or ""
    # coflix's player aggregator (lecteurvideo.com) sits behind Cloudflare
    # and returns a 403 challenge page no terminal can pass. Surface a
    # clear message instead of a raw HTTPError.
    head = content[:1500].lower()
    if response is not None and response.status_code != 200 and (
        "cloudflare" in head or "cf-ray" in head or "attention required" in head
    ):
        hint = (
            " Astuce : Réglages → Cloudflare token (colle ton cookie "
            "cf_clearance + ton User-Agent) pour débloquer."
            if not cloudflare.has_token(players_url)
            else " (ton cf_clearance ne passe plus — régénère-le dans le navigateur.)"
        )
        raise RuntimeError(
            "Source Coflix protégée par Cloudflare en ce moment." + hint
        )
    if response is not None:
        response.raise_for_status()
        if cacheable_body(content):
            httpcache.store(ckey, content)

    soup = parse_html(content)

    players = []
    for li in soup.find_all("li"):
        if "onclick" in li.attrs and "showVideo" in li.attrs["onclick"]:
            try:
                span = li.find("span")
                player_name = span.text.strip() if span else "Unknown"
                player_name = player_name.split(" /")[0]
                raw = li.attrs["onclick"].split("'")[1].split("'")[0]
                link = base64.b64decode(raw)
                players.append(Player(player_name, str(link, "utf-8")))
            except (IndexError, ValueError, UnicodeDecodeError):
                continue  # un <li> malformé ne tue plus tous les players

    return players


def _cfservers_entries(html: str) -> list[Player]:
    """Playable entries from the Coflix ``var cfServers = [...]`` array.

    Episode pages now list the mirrors DIRECTLY (LECTEUR MyTV → vidmoly,
    LECTEUR VOE → voe.sx, …) instead of pointing at the Lecteurvideo
    aggregator. Reading only the first URL therefore produced an empty
    player list on every episode. Pure + testable.
    """
    m = re.search(r"var\s+cfServers\s*=\s*(\[.*?\])\s*;", html or "", re.DOTALL)
    if not m:
        return []
    try:
        data = json.loads(m.group(1))
    except (ValueError, TypeError):
        return []
    if not isinstance(data, list):
        return []
    out: list[Player] = []
    for entry in data:
        if not isinstance(entry, dict):
            continue
        url = str(entry.get("embed_url") or "").strip()
        if not url:
            continue
        out.append(Player(str(entry.get("nombre") or "Lecteur"), url))
    return out


def _cfservers_url(html: str) -> str:
    """First cfServers embed URL (legacy helper, kept for callers/tests)."""
    entries = _cfservers_entries(html)
    return entries[0].url if entries else ""


def _players_url_from_page(soup, html: str) -> str:
    """Player aggregator URL from a Coflix movie/episode page : legacy
    <iframe src>, else the new cfServers embed URL. Absolute URL or ""."""
    iframe = soup.find("iframe")
    players_url = (iframe.attrs.get("src") or "") if iframe else ""
    if not players_url:
        players_url = _cfservers_url(html)
    if players_url and not players_url.startswith("http"):
        players_url = website_origin.rstrip("/") + "/" + players_url.lstrip("/")
    return players_url


def _players_from_page(soup, html: str) -> list[Player]:
    """All players of a Coflix movie/episode page, whatever the layout.

    1. Legacy ``<iframe>`` → fetch the (aggregator) page and parse its rows.
    2. ``cfServers`` with a Lecteurvideo aggregator → expand that page.
    3. ``cfServers`` listing the mirrors directly → use them as-is.
    """
    iframe = soup.find("iframe")
    if iframe:
        src = iframe.attrs.get("src") or ""
        if src:
            if not src.startswith("http"):
                src = website_origin.rstrip("/") + "/" + src.lstrip("/")
            return get_players(src)

    entries = _cfservers_entries(html)
    if not entries:
        return []

    aggregator = next(
        (p for p in entries if "lecteurvideo." in (p.url or "").lower()), None
    )
    if aggregator:
        try:
            expanded = get_players(aggregator.url)
        except Exception:
            expanded = []
        if expanded:
            return expanded
    return entries


def get_episode(url: str) -> Episode:
    if _rust.enabled() and website_origin:
        try:
            return _rust.coflix_episode(url, website_origin)
        except Exception as e:
            _rust_fallback("episode", e)
    """
    Get episode details including players. On the WordPress theme the episode
    page embeds the player aggregator in an <iframe> (same as movies), so the
    players come straight from get_players() ; the title falls back to the h1.
    """
    body = _get_cached(url, 600)
    soup = parse_html(body)

    h1 = soup.find("h1")
    title: str = clean_text(h1.get_text(strip=True)) if h1 else ""

    players = _players_from_page(soup, body)

    return Episode(title, players)


def get_season(url: str) -> CoflixSeason:
    if _rust.enabled() and website_origin:
        try:
            return _rust.coflix_season(url, website_origin)
        except Exception as e:
            _rust_fallback("season", e)
    """
    Episodes for one season. The WordPress theme ships EVERY season's episodes
    in the series page, split into ``<div class="cf-episodes-panel" data-panel=K>``
    blocks. We encode the panel index in the URL fragment (``…#panel=K``, set by
    get_series) and pull that panel's episode items (each an ``/episode/…`` link).
    """
    page_url, _, frag = url.partition("#")
    panel = ""
    if frag.startswith("panel="):
        # N'accepte que [A-Za-z0-9_-] : le fragment vient de l'historique et
        # est injecté tel quel dans un sélecteur CSS (SelectorSyntaxError).
        raw = frag[len("panel="):]
        panel = raw if re.fullmatch(r"[A-Za-z0-9_-]+", raw) else ""

    season_body = _get_cached(page_url, 600)
    soup = parse_html(season_body)

    panels = soup.select(f".cf-episodes-panel[data-panel='{panel}']") if panel != "" \
        else soup.select(".cf-episodes-panel")

    # Real season label from the matching tab (data-panel index ≠ season number).
    season_title = f"Saison {panel}" if panel != "" else "Episodes"
    btn = soup.select_one(f"button[data-season='{panel}']") if panel != "" else None
    if btn:
        lang = btn.find("span", {"class": "cf-server-tab-lang"})
        if lang:
            lang.extract()
        season_title = btn.get_text(strip=True) or season_title

    episodes: list[EpisodeAccess] = []
    seen = set()
    for panel_el in panels:
        for item in panel_el.select(".cf-episode-item"):
            ep_url = _onclick_url(item.get("onclick", ""))
            if not ep_url or ep_url in seen:
                continue
            seen.add(ep_url)
            title_el = item.select_one(".cf-episode-title")
            name = title_el.get_text(strip=True) if title_el else f"Episode {len(episodes) + 1}"
            episodes.append(EpisodeAccess(name, url=ep_url))

    return CoflixSeason(season_title, url, episodes)


def _onclick_url(onclick: str) -> str:
    """Extract the target URL from a `window.location.href='…'` onclick."""
    m = re.search(r"href=['\"]([^'\"]+)['\"]", onclick or "")
    return m.group(1) if m else ""


def _extract_cover(soup, html: str = "") -> str:
    """
    Robust Coflix cover URL so the poster ALWAYS shows : tries og:image,
    then .title-img / .poster, then the first TMDB image in the page, and
    normalises it to an absolute https URL (Coflix serves protocol-relative
    //image.tmdb.org/… URLs that curl can't fetch as-is).
    """
    candidates = []
    og = soup.find("meta", {"property": "og:image"})
    if og and og.attrs.get("content"):
        candidates.append(og.attrs["content"])
    for cls in ("title-img", "poster"):
        d = soup.find("div", {"class": cls})
        if d and d.find("img"):
            candidates.append(d.find("img").attrs.get("src", ""))
    # WordPress theme : the main poster is an <img> whose src is a TMDB poster
    # (…/t/p/w500/…). Prefer w500 (the cover) over w342 (episode/related thumbs).
    tmdb_imgs = [
        i.get("src", "") for i in soup.find_all("img")
        if "image.tmdb.org/t/p/" in (i.get("src") or "")
    ]
    candidates += [s for s in tmdb_imgs if "/w500/" in s]
    candidates += tmdb_imgs
    if html:
        # protocol-relative //image.tmdb.org/… (no scheme) too.
        m = re.search(r'(?:https?:)?//image\.tmdb\.org/t/p/w\d+/[^"\'\s>]+', html)
        if m:
            candidates.append(m.group(0))

    for c in candidates:
        c = (c or "").strip()
        if not c:
            continue
        if c.startswith("//"):
            return "https:" + c
        if c.startswith("http"):
            return c
        return website_origin.rstrip("/") + "/" + c.lstrip("/")
    return ""


def get_movie(url: str) -> CoflixMovie:
    body = _get_cached(url, 600)
    soup = parse_html(body)

    h1 = soup.find("h1")
    title: str = clean_text(h1.text) if h1 else url.rstrip("/").split("/")[-1].replace("-", " ").title()
    img: str = _extract_cover(soup, body)

    genres: list[str] = []
    genres_container = soup.find("div", {"class": "ctgrs"})

    if genres_container:
        for genre_link in genres_container.find_all("a"):
            genres.append(genre_link.text)

    year_elem = soup.find("span", {"class": "fwb fz20 e-fz25 dib"})
    year = year_elem.text.strip() if year_elem else "Unknown"

    players = _players_from_page(soup, body)

    return CoflixMovie(title, url, img, genres, year, players)


def get_series(url: str) -> CoflixSeries:
    body = _get_cached(url, 600)
    soup = parse_html(body)

    h1 = soup.find("h1")
    title: str = h1.text.strip() if h1 else url.rstrip("/").split("/")[-1].replace("-", " ").title()
    img: str = _extract_cover(soup, body)

    genres: list[str] = []
    genres_container = soup.find("div", {"class": "ctgrs"})

    if genres_container:
        for genre_link in genres_container.find_all("a"):
            genres.append(genre_link.text)

    # WordPress theme : seasons are tabs <button data-season="K">Saison N
    # <span class="cf-server-tab-lang">…</span></button>, and each season's
    # episodes live in <div class="cf-episodes-panel" data-panel="K">. Every
    # episode is already in the page, so get_season() just re-reads the panel;
    # we encode the panel index in the SeasonAccess URL fragment.
    base_url = url.split("#")[0].rstrip("/")
    seasons: list[SeasonAccess] = []
    for btn in soup.select("button[data-season]"):
        k = btn.get("data-season")
        if k is None:
            continue
        # Clean label : button text minus the "N ép" count span.
        lang = btn.find("span", {"class": "cf-server-tab-lang"})
        if lang:
            lang.extract()
        label = btn.get_text(strip=True) or f"Saison {k}"
        # Episode count from the matching panel (same page, no extra fetch).
        try:
            _n = len(soup.select(
                f".cf-episodes-panel[data-panel='{k}'] .cf-episode-item"))
        except Exception:
            _n = 0
        if _n:
            label = f"{label} · {_n} {t('ep')}"
        seasons.append(SeasonAccess(label, f"{base_url}#panel={k}"))

    # Fallback : no tabs but episodes present (single-season) → one pseudo-season.
    if not seasons and soup.select(".cf-episode-item"):
        seasons.append(SeasonAccess("Episodes", f"{base_url}#panel=0"))

    return CoflixSeries(title, url, img, genres, seasons)


def get_content(url: str):
    if _rust.enabled() and website_origin:
        try:
            return _rust.coflix_content(url, website_origin)
        except Exception as e:
            _rust_fallback("content", e)
    """
    Auto-detect and get content (movie or series) based on URL.

    Args:
        url: Content URL

    Returns:
        CoflixMovie if URL contains '/film/', CoflixSeries otherwise
    """
    if "/film/" in url:
        return get_movie(url)
    return get_series(url)


if __name__ == "__main__":
    print(get_episode("https://coflix.foo/episode/game-of-thrones-4x9/"))
