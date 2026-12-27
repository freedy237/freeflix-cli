"""Every ``cloudflare.<name>`` used by the CLI must exist in the module.

A helper removed from ``cloudflare.py`` but still called by a source only
fails when a site shows a Cloudflare page — which no offline test triggers.
"""

import re
from pathlib import Path

from freeflix_cli import cloudflare
from freeflix_cli.scraping import coflix

SRC = Path(cloudflare.__file__).parent


def test_every_cloudflare_helper_called_exists():
    called = set()
    for path in SRC.rglob("*.py"):
        text = path.read_text(encoding="utf-8")
        called |= set(re.findall(r"(?<![\w.\"'])cloudflare\.([A-Za-z_]\w*)\(", text))
    assert "cf_get" in called
    assert [name for name in sorted(called) if not hasattr(cloudflare, name)] == []


def test_coflix_returns_a_blocked_page_without_crashing(monkeypatch):
    class Blocked:
        status_code = 403
        text = "Just a moment... cloudflare"

    monkeypatch.setattr(coflix.scraper, "get", lambda *a, **k: Blocked())
    assert coflix._get("https://coflix.test/").status_code == 403
