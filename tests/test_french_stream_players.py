"""French-Stream player coverage: fsprotect.link unwrapping + naming.

The site wraps uqload/voe/netu/dood/filmoon in its own ``fsprotect.link``
redirector. Before the fix every wrapped row was "unsupported", so the app
only ever offered fsvid + vidzy and a download with no working premium row
failed with no fallback at all.
"""

import pytest
import base64


def _wrap(inner: str, host_tag: str = "c191cWxvYWQ") -> str:
    payload = base64.b64encode(inner.encode()).decode()
    token = base64.b64encode(
        f"url:{payload}|{host_tag}|1797018088|signature".encode()
    ).decode()
    return f"https://fsprotect.link/protect/embed.php?t={token}"


def test_unwrap_protect_embed_decodes_real_target():
    from freeflix_cli.scraping.utils import unwrap_protect_embed

    inner = "https://uqload.vc/embed-c084vxpce1k1.html"
    assert unwrap_protect_embed(_wrap(inner)) == inner


def test_unwrap_protect_embed_keeps_unknown_urls():
    from freeflix_cli.scraping.utils import unwrap_protect_embed

    assert unwrap_protect_embed("https://fsvid.lol/embed-x.html") == \
        "https://fsvid.lol/embed-x.html"
    assert unwrap_protect_embed("") == ""


def test_unwrap_protect_embed_handles_bad_token():
    from freeflix_cli.scraping.utils import unwrap_protect_embed

    bad = "https://fsprotect.link/protect/embed.php?t=not-base64!!"
    assert unwrap_protect_embed(bad) == bad


@pytest.fixture(autouse=True)
def _no_probe(monkeypatch):
    """An unknown host is asked over the network: here it does not answer."""
    from freeflix_cli.scraping import player

    def silent(*a, **k):
        raise TimeoutError("no network in the tests")

    monkeypatch.setattr(player, "_get", silent)
    monkeypatch.setattr(player, "_VOE_UNKNOWN", {})


def test_wrapped_uqload_is_supported_and_dead_target_is_not():
    from freeflix_cli.scraping import player

    uq = _wrap("https://uqload.vc/embed-abc.html")
    dead = _wrap("https://1.multiup.us/e/abc")
    assert player.is_supported(uq) is True
    assert player.is_supported(dead) is False


def test_french_stream_unwraps_dedupes_and_drops_dead_hosts():
    from freeflix_cli.scraping import french_stream

    info = {"vf": {"1": {
        "premium": "https://fsvid.lol/embed-a.html",
        "uqload": _wrap("https://uqload.vc/embed-b.html"),
        "uqload bis": _wrap("https://uqload.vc/embed-b.html"),
        "netu": _wrap("https://1.multiup.us/e/dead"),
        "voe": _wrap("https://trakx.lol/sydney/newPlayer.php?id=dead"),
    }}}
    eps = french_stream.get_episodes_from_lang("vf", info)
    assert len(eps) == 1
    urls = [p.url for p in eps[0].players]
    assert urls == [
        "https://fsvid.lol/embed-a.html",
        "https://uqload.vc/embed-b.html",
    ]


def test_french_stream_series_and_season_names_are_not_duplicated():
    from freeflix_cli.handlers.french_stream import _series_from_season_page
    from freeflix_cli.player_manager import download_subfolder

    assert _series_from_season_page("FROM - Saison 1") == "FROM"
    assert _series_from_season_page("Mercredi - Saison 2") == "Mercredi"
    assert _series_from_season_page("FROM") == "FROM"

    # The old code produced "FROM - Saison 1 - FROM - Saison 1".
    assert download_subfolder("FROM", "FROM - Saison 1") == "FROM - Saison 1"
    assert download_subfolder("FROM - Saison 1", "FROM - Saison 1") == \
        "FROM - Saison 1"
    assert download_subfolder("FROM", "Saison 4") == "FROM - Saison 4"
    assert download_subfolder("Blade Runner", "Movie") == "Blade Runner - Movie"
