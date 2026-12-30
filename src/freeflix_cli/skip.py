"""Opening, recap and credits of an episode, as in the application.

The timings come from public databases filled in by viewers: AniSkip for
anime, IntroDB and TheIntroDB for series. Wrong timings are worse than none:
the title, the season and the length must match. Mirrors ``skip.rs``.
"""

from __future__ import annotations

import re
import unicodedata
from urllib.parse import quote

ANIME_SOURCES = ("Anime-Sama", "HiAnime", "GoldenAnime", "French-Manga")
# A cut of the episode moves everything: such timings are not used.
LENGTH_TOLERANCE = 20.0
_KINDS = {"op": "intro", "mixed-op": "intro", "ed": "outro",
          "mixed-ed": "outro", "recap": "recap"}


def _plain(text: str) -> str:
    text = unicodedata.normalize("NFKD", (text or "").replace("œ", "oe").lower())
    text = "".join(c for c in text if not unicodedata.combining(c))
    return " ".join(re.sub(r"[^\w]+", " ", text.replace("&", " and ")).split())


def _after(text: str, words: str):
    found = re.search(rf"\b(?:{words})\s*(\d+)", _plain(text))
    return int(found.group(1)) if found else None


def episode_number(title: str):
    number = _after(title, "episode|ep")
    if number is None:
        # "S02E05": the season comes first.
        found = re.search(r"\bs\d+ ?e(\d+)", _plain(title))
        number = int(found.group(1)) if found else None
    if number is None:
        found = re.search(r"\d+", title or "")
        number = int(found.group()) if found else None
    return number


def find_episode(episodes, title: str) -> int:
    """Index of the episode called *title*: exact name first, then its number
    (a source may rename "Episode 5" to "Épisode 5 VF"); 0 when unknown."""
    for index, episode in enumerate(episodes):
        if episode.title == title:
            return index
    wanted = episode_number(title or "")
    if wanted is not None:
        for index, episode in enumerate(episodes):
            if episode_number(episode.title) == wanted:
                return index
    return 0


def season_number(title: str):
    return _after(title, "saison|season")


def without_season(title: str) -> str:
    cut = re.search(r"[\s\-–:(]*\b(?:saison|season)\s+\d", title or "", re.I)
    return title[:cut.start()].strip() if cut and cut.start() else (title or "").strip()


def _later_part(name: str) -> bool:
    found = re.search(r" (?:part|cour) (\d+)", _plain(name))
    return bool(found) and int(found.group(1)) > 1


def anime_season(name: str) -> int:
    """Season a title stands for: "2nd Season", "Season 2", "Title 2"."""
    name = re.split(r" (?:part|cour) \d", _plain(name))[0]
    number = season_number(name)
    if number:
        return number
    found = re.search(r"\b(\d+)(?:st|nd|rd|th) season", name)
    if found:
        return int(found.group(1))
    words = name.split()
    if len(words) > 1:
        if words[-1] in ("ii", "iii"):
            return len(words[-1])
        if re.fullmatch(r"[2-9]", words[-1]):
            return int(words[-1])
    return 1


def _bare(name: str) -> str:
    """The title alone, without what says its season."""
    name = _plain(name)
    name = re.sub(r"\s*\b(?:\d+(?:st|nd|rd|th) season|season \d+|saison \d+)\b.*", "", name)
    return re.sub(r"(?<=\w) (?:ii|iii|[2-9])$", "", name)


def pick_anime(found: list, title: str, season: int, episode: int):
    wanted = _bare(title)

    def names(media):
        titles = media.get("title") or {}
        return [n for n in (titles.get("romaji"), titles.get("english")) if n]

    fitting = [
        m for m in found
        if m.get("idMal") and m.get("format") in ("TV", "TV_SHORT", "ONA")
        and (not m.get("episodes") or episode <= m["episodes"])
        and not any(_later_part(n) for n in names(m))
    ]

    def named(media, fits):
        return any(fits(_bare(n)) and anime_season(n) == season for n in names(media))

    for media in fitting:
        if named(media, lambda n: n == wanted):
            return media
    # "Demon Slayer" for "Demon Slayer: Kimetsu no Yaiba": the oldest one is
    # the season itself, the others are its sequels.
    longer = [m for m in fitting if named(m, lambda n: n.startswith(wanted + " "))]
    return min(longer, key=lambda m: m.get("seasonYear") or 9999, default=None)


def parse_aniskip(body, duration: float) -> list:
    out = []
    for entry in (body or {}).get("results") or []:
        length = entry.get("episodeLength") or 0
        if length and duration and abs(length - duration) > LENGTH_TOLERANCE:
            continue
        kind = _KINDS.get(entry.get("skipType"))
        between = entry.get("interval") or {}
        if kind and "startTime" in between and "endTime" in between:
            out.append({"kind": kind, "start": float(between["startTime"]),
                        "end": float(between["endTime"])})
    return out


def parse_introdb(body) -> list:
    """Both bases use the same names; one gives lists, the other objects."""
    out = []
    for name, kind in (("intro", "intro"), ("recap", "recap"),
                       ("outro", "outro"), ("credits", "outro")):
        entry = (body or {}).get(name)
        if isinstance(entry, list):
            entry = entry[0] if entry else None
        if not isinstance(entry, dict):
            continue
        start, end = entry.get("start_ms"), entry.get("end_ms")
        if start is None and end is None:
            continue
        # Without an end, the credits last until the end.
        out.append({"kind": kind, "start": (start or 0) / 1000,
                    "end": 1e9 if end is None else end / 1000})
    return out


def sensible(found: list, duration: float) -> list:
    """One segment of each kind, inside the video, at a believable place."""
    kept = {}
    for segment in found:
        kind, start = segment["kind"], segment["start"]
        end = min(segment["end"], duration) if duration else segment["end"]
        placed = not duration or (
            start > duration / 2 if kind == "outro" else end < duration / 2)
        long_enough = end - start >= 5 and (kind == "outro" or end - start <= 300)
        if placed and long_enough and kind not in kept:
            kept[kind] = {"kind": kind, "start": start, "end": end}
    return list(kept.values())


def _json(url: str, payload=None):
    from curl_cffi import requests
    try:
        if payload is not None:
            answer = requests.post(url, json=payload, timeout=8, impersonate="chrome")
        else:
            answer = requests.get(url, timeout=8, impersonate="chrome")
        return answer.json() if answer.status_code == 200 else {}
    except Exception:
        return {}


_ANILIST = """query ($search: String) { Page(perPage: 20) {
  media(search: $search, type: ANIME, sort: SEARCH_MATCH) {
    idMal format episodes seasonYear title { romaji english } } } }"""


def _anime(title, season, episode, duration) -> list:
    body = _json("https://graphql.anilist.co",
                 {"query": _ANILIST, "variables": {"search": title}})
    found = (((body or {}).get("data") or {}).get("Page") or {}).get("media") or []
    media = pick_anime(found, title, season, episode)
    if not media:
        return []
    kinds = "&".join(f"types[]={kind}" for kind in _KINDS)
    return parse_aniskip(_json(
        f"https://api.aniskip.com/v2/skip-times/{media['idMal']}/{episode}"
        f"?{kinds}&episodeLength=0"), duration)


def _series(title, season, episode) -> list:
    body = _json("https://v3.sg.media-imdb.com/suggestion/x/"
                 f"{quote(title.lower(), safe='')}.json")
    wanted = _plain(title)
    imdb = next((entry["id"] for entry in (body or {}).get("d") or []
                 if str(entry.get("id", "")).startswith("tt")
                 and str(entry.get("qid", "")) in ("tvSeries", "tvMiniSeries")
                 and _plain(entry.get("l", "")) == wanted), None)
    if not imdb:
        return []
    query = f"imdb_id={imdb}&season={season}&episode={episode}"
    found = parse_introdb(_json(f"https://api.introdb.app/segments?{query}"))
    known = {segment["kind"] for segment in found}
    if not {"intro", "outro"} <= known:
        found += parse_introdb(_json(f"https://api.theintrodb.org/v2/media?{query}"))
    return found


def segments(source: str, series: str, season: str, episode: str,
             duration: float) -> list:
    """Empty when nobody described this episode. ``duration`` in seconds."""
    number = episode_number(episode)
    if number is None:
        return []
    season_no = season_number(season) or season_number(series) or 1
    title = without_season(series)
    if source in ANIME_SOURCES:
        found = _anime(title, season_no, number, duration)
    else:
        found = _series(title, season_no, number)
    return sensible(found, duration)
