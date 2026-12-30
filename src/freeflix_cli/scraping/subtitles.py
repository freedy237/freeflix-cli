from curl_cffi import requests
import random


class SubtitleExtractor:
    """
    Subtitle extractor optimized to be used as a library.
    Results are sorted by order of confidence (OpenSubtitles > WYZIE > Subsense).
    """

    # Order of confidence of sources (lower = higher in the list)
    SOURCE_PRIORITY = {
        "OpenSubtitles (Stremio)": 1,
        "OpenSubtitles (AI)": 2,
        "WYZIE": 3,
        "Subsense": 4,
    }

    def _fetch_stremio(self, base_url, imdb_id, season=None, episode=None):
        """Helper for Stremio-style subtitle APIs."""
        if season and episode:
            endpoint = f"{base_url}/subtitles/series/{imdb_id}:{season}:{episode}.json"
        else:
            endpoint = f"{base_url}/subtitles/movie/{imdb_id}.json"

        try:
            response = requests.get(endpoint, timeout=10, impersonate="chrome")
            response.raise_for_status()
            data = response.json()
            return data.get("subtitles", [])
        except Exception:
            # In library mode, we stay discreet about network errors
            return []

    def get_opensubtitles_stremio(self, imdb_id, season=None, episode=None):
        """OpenSubtitles via Stremio bridge (French support included)."""
        # Using OpenSubtitles v3
        base_url = "https://opensubtitles-v3.strem.io"
        subs = self._fetch_stremio(base_url, imdb_id, season, episode)
        for s in subs:
            if isinstance(s, dict):
                s["source"] = "OpenSubtitles (Stremio)"
        return [s for s in subs if isinstance(s, dict)]

    def get_opensubtitles_ai(self, imdb_id, season=None, episode=None):
        """OpenSubtitles via AI-translated Stremio bridge."""
        # Using Stremio Homes AI translated config (with URL encoded pipes and French added)
        base_url = "https://opensubtitles.stremio.homes/en%7Cfr%7Chi%7Cde%7Car%7Ctr%7Ces%7Cta%7Cte%7Cru%7Cko/ai-translated=true%7Cfrom=all%7Cauto-adjustment=true"
        subs = self._fetch_stremio(base_url, imdb_id, season, episode)
        for s in subs:
            if isinstance(s, dict):
                s["source"] = "OpenSubtitles (AI)"
        return [s for s in subs if isinstance(s, dict)]

    def get_subsense(self, imdb_id, season=None, episode=None):
        """Subsense via Stremio bridge (French support included)."""
        # Adding 'fr' to the config and URL encoding JSON
        import urllib.parse
        config_json = '{"languages":["en","fr","hi","ta","es","ar"],"maxSubtitles":10}'
        config = f"n0tcjfba-{urllib.parse.quote(config_json)}"
        base_url = f"https://subsense.nepiraw.com/{config}"
        subs = self._fetch_stremio(base_url, imdb_id, season, episode)
        for s in subs:
            if isinstance(s, dict):
                s["source"] = "Subsense"
        return [s for s in subs if isinstance(s, dict)]

    def get_wyzie(self, imdb_id, season=None, episode=None):
        """WYZIE Subtitles API."""
        base_url = "https://sub.wyzie.io"
        url = f"{base_url}/search?id={imdb_id}&source=all"
        if season and episode:
            url = f"{base_url}/search?id={imdb_id}&season={season}&episode={episode}&source=all"

        try:
            response = requests.get(url, timeout=10, impersonate="chrome")
            response.raise_for_status()
            data = response.json()
            normalized = []
            for item in data:
                normalized.append(
                    {
                        "lang": item.get("display") or item.get("language"),
                        "url": item.get("url"),
                        "source": "WYZIE",
                    }
                )
            return normalized
        except Exception:
            return []

    def search(self, imdb_id, season=None, episode=None, lang_filter=None):
        """
        Search, filter and sort subtitles by order of confidence.
        :param lang_filter: Language code or name (e.g., 'French', 'fr').
        :return: Sorted list of dictionaries.
        """
        # All at the same time: one after the other, a slow site made the
        # viewer wait for the sum of them.
        from concurrent.futures import ThreadPoolExecutor

        sites = (self.get_opensubtitles_stremio, self.get_opensubtitles_ai,
                 self.get_wyzie, self.get_subsense)
        with ThreadPoolExecutor(max_workers=len(sites)) as pool:
            answers = pool.map(lambda ask: ask(imdb_id, season, episode), sites)
            all_subs = [sub for answer in answers for sub in answer]

        # 1. Filter by language (case insensitive)
        if lang_filter:
            f = lang_filter.lower()
            # Dynamic mapping from languages.py
            from ..languages import get_language_aliases

            aliases = get_language_aliases()
            target = aliases.get(f, f)

            import re as _re

            def _lang_ok(lg: str) -> bool:
                # Match sur mots entiers + préfixe de codes 2 lettres :
                # "en" ne matche plus "french", mais "eng"/"fra" passent.
                toks = set(_re.findall(r"[a-z]+", (lg or "").lower()))
                if f in toks or target in toks:
                    return True
                for code in (f, target):
                    if len(code) == 2 and any(
                        len(t) > 2 and t.startswith(code) for t in toks
                    ):
                        return True
                return False

            filtered = []
            for sub in all_subs:
                if not isinstance(sub, dict):
                    continue
                lg = sub.get("lang") or sub.get("lang_code") or ""
                if _lang_ok(lg):
                    filtered.append(sub)
            all_subs = filtered

        # 2. Sort by source priority (OpenSubs > WYZIE > Subsense)
        # First shuffle to have a random order between links from the same source
        random.shuffle(all_subs)
        all_subs.sort(key=lambda x: self.SOURCE_PRIORITY.get(
            x.get("source") if isinstance(x, dict) else None, 99))
        return all_subs


# Instantiate a global instance for easy use
subtitle_extractor = SubtitleExtractor()
