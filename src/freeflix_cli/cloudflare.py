"""
Optional Cloudflare cf_clearance fallback.

Some sources (Coflix, Anime-Sama…) occasionally put up a Cloudflare
challenge — typically under heavy load, when the captcha hits everyone.
There's no clean automatic bypass, but a user who solved the challenge in
their browser can paste their **cf_clearance** cookie (and the matching
User-Agent) so FreeFlix rides their already-cleared session.

cf_clearance is bound to IP + User-Agent, so the UA must match the browser
that obtained the cookie — that's why we let the user provide it.

Idea borrowed from SertraFurr/Anime-Sama-Downloader.
"""

from urllib.parse import urlparse

from .tracker import tracker

try:
    from curl_cffi import requests as _cffi, CurlOpt as _CurlOpt
except Exception:  # pragma: no cover
    _cffi = None
    _CurlOpt = None

def host_of(url: str) -> str:
    """Registrable-ish host (last two labels): coflix.cymru, anime-sama.to."""
    try:
        h = (urlparse(url).hostname or "").lower()
    except Exception:
        return ""
    parts = h.split(".")
    return ".".join(parts[-2:]) if len(parts) >= 2 else h


def get_cf_headers(url: str) -> dict:
    """
    Cookie / User-Agent headers to ride the user's cf_clearance for this
    host, or {} if none is set. Safe to merge into any request.
    """
    rec = tracker.get_cf_clearance(host_of(url))
    if not rec:
        return {}
    headers = {}
    token = (rec.get("token") or "").strip()
    if token:
        # Keep just the value if the user pasted "cf_clearance=…".
        if token.lower().startswith("cf_clearance="):
            token = token.split("=", 1)[1]
        headers["Cookie"] = f"cf_clearance={token}"
    ua = (rec.get("ua") or "").strip()
    if ua:
        headers["User-Agent"] = ua
    return headers


def has_token(url: str) -> bool:
    rec = tracker.get_cf_clearance(host_of(url))
    return bool(rec and rec.get("token"))


_MARKERS = (
    "cloudflare",
    "cf-ray",
    "cdn-cgi",
    "attention required",
    "just a moment",
    "checking your browser",
    "botblocker",
    "globus.studio",
)


def is_blocked(response) -> bool:
    """Heuristic : does this response look like a Cloudflare/BotBlocker challenge?"""
    try:
        body = (response.text or "").lower()
    except Exception:
        return False
    if response.status_code in (403, 429, 503):
        return any(m in body for m in _MARKERS)
    # BotBlocker returns 200 with challenge page
    if response.status_code == 200:
        return any(m in body for m in ("botblocker", "globus.studio"))
    return False


CF_HELP = (
    "Cloudflare is challenging this source (often happens under load).\n"
    "  To get past it : open the site in your browser, pass the check, then\n"
    "  copy the 'cf_clearance' cookie value + your browser User-Agent into\n"
    "  Settings → Cloudflare token. FreeFlix CLI will reuse them for this host."
)


def cf_get(session, url, **kw):
    """
    Central Cloudflare-aware GET for any scraper session.

    Rides a stored cf_clearance cookie when the user pasted one, and retries
    network hiccups. Fully transparent when no Cloudflare is involved, so it's
    safe to use everywhere.
    """
    import time as _t

    base_headers = kw.pop("headers", {})
    # Fast failure on dead mirrors: 6 s to connect, 20 s max to read. The
    # cascade (retries/DoH) then reaches a live mirror quickly instead of
    # each attempt stalling for the full 20 s.
    kw.setdefault("timeout", (6, 20))

    def _headers():
        cf = get_cf_headers(url)
        return {**cf, **base_headers} if cf else dict(base_headers)

    def _fetch():
        h = _headers()
        return session.get(url, headers=h, **kw) if h else session.get(url, **kw)

    # Transient "Connection reset by peer" / DNS hiccups are common with
    # these hosts (often the DoH resolver flaking). Retry a few times, then
    # fall back to a plain request (system DNS, no DoH), and finally to
    # DNS-over-HTTPS (bypasses ISP DNS blocks) as a last resort.
    resp = None
    last_exc = None
    # A refusal comes at once and deserves all these tries. A host that never
    # answers does not: five times the timeout held a whole menu.
    started = _t.monotonic()
    asked = kw["timeout"]
    patience = 1.5 * (max(asked) if isinstance(asked, (tuple, list)) else asked)
    for attempt in range(3):
        try:
            resp = _fetch()
            last_exc = None
            break
        except Exception as e:
            last_exc = e
            if _t.monotonic() - started > patience:
                raise
            # Exponential backoff (0.4s, 0.8s, 1.6s) + jitter: spacing out
            # retries recovers better from a flaky link than a fixed pause and
            # avoids hammering a struggling host in lock-step.
            import random as _r
            _t.sleep(0.4 * (2 ** attempt) + _r.uniform(0, 0.3))
    if last_exc is not None:
        kw.pop("impersonate", None)  # given below, and only once
        try:
            from curl_cffi import requests as _rq
            h = _headers()
            resp = _rq.get(url, impersonate="chrome", headers=h or None, **kw)
        except Exception:
            if _t.monotonic() - started > patience:
                raise last_exc from None
            try:
                _doh = _rq.Session(
                    impersonate="chrome",
                    curl_options={
                        _CurlOpt.DOH_URL: "https://1.1.1.1/dns-query",
                    },
                )
                h = _headers()
                resp = _doh.get(url, headers=h or None, **kw) if h else _doh.get(url, **kw)
            except Exception:
                raise last_exc from None

    return resp
