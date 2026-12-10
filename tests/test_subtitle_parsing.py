"""OpenSubtitles title parsing: only real S/E tokens, never ordinary numbers."""

from freeflix_cli.subtitles import _parse_episode_info


def test_movie_titles_do_not_become_season_or_episode():
    # The old single-letter alternatives matched these and sent bogus
    # season/episode numbers to OpenSubtitles (no results, no subtitles).
    assert _parse_episode_info("Fast & Furious 9")["season"] is None
    assert _parse_episode_info("The 100")["episode"] is None
    assert _parse_episode_info("Se7en")["episode"] is None


def test_explicit_season_and_episode_tokens_are_parsed():
    info = _parse_episode_info("Naruto - Saison 1 - Episode 5")
    assert (info["season"], info["episode"]) == (1, 5)
    info = _parse_episode_info("Some Show S02E10 1080p")
    assert (info["season"], info["episode"]) == (2, 10)
    info = _parse_episode_info("Another Show Season 3 Episode 12")
    assert (info["season"], info["episode"]) == (3, 12)
