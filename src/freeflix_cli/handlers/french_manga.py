"""French-Manga provider handler."""

from ..scraping import french_manga
from ..cli_utils import (
    clear_screen,
    select_from_list,
    select_with_preview,
    make_preview,
    print_warning,
    print_info,
    get_user_input,
    pause,
    skeleton,
    spinner,
    crumb,
)
from .playback import (
    play_episode_flow, download_episodes_batch, _pick_player_for_batch, go_to_next,
)
from ..i18n import t
from ..player_manager import episode_badges
from ..icons import icon
from ..tracker import tracker


def _episode_sort_key(ep_num):
    try:
        return (0, int(ep_num))
    except (TypeError, ValueError):
        return (1, str(ep_num))


class _Ep:
    """Lightweight episode object accepted by play_episode_flow."""

    def __init__(self, title, players, url):
        self.title = title
        self.players = players
        self.url = url


def _play_episodes(series_title, series_url, lang, episodes, ep_nums, ep_idx, cover=""):
    """
    Play episode at index ``ep_idx`` and chain into the next ones on request.
    Shared by the normal flow and the resume-from-history flow.
    """
    headers = {"Referer": french_manga.website_origin + "/"}
    while True:
        ep_num = ep_nums[ep_idx]
        ep_obj = _Ep(f"{t('Episode')} {ep_num}", episodes[ep_num], series_url)

        success = play_episode_flow(
            provider_name="French-Manga",
            series_title=series_title,
            season_title=lang.upper(),
            episode=ep_obj,
            series_url=series_url,
            season_url=series_url,
            logo_url=cover,
            headers=headers,
            has_next=ep_idx + 1 < len(ep_nums),
        )

        if not success:
            return
        if ep_idx + 1 < len(ep_nums):
            nxt = ep_nums[ep_idx + 1]
            if go_to_next(f"{t('Play next episode:')} {t('Episode')} {nxt}?"):
                ep_idx += 1
                continue
        break


def handle_french_manga():
    """French-Manga provider flow : search → series → lang → episode → play.

    Back stack : results ← languages ← episodes ← players, one level per Esc.
    """
    last_query = ""
    while True:  # ── Search level ──
        clear_screen()  # each new search starts clean
        query = get_user_input(
            t("Search query (or 'exit' to back)"),
            default=last_query or None,
            header=f"{icon('manga')} French-Manga",
            history=tracker.get_search_history(),
        )
        if not query or query.lower() == "exit":
            return
        last_query = query
        tracker.add_search_query(query)

        with skeleton(f"{t('Searching for')} {query}…"):
            results = french_manga.search(query)
        print_info(f"{icon('search')} {len(results)} {t('result(s) found')}")
        if not results:
            print_warning(t("No results found."))
            pause()
            continue

        # Preview pane : poster (TMDB thumbnail) beside the result list.
        previews = [
            make_preview(
                cover=getattr(r, "img", ""),
                title=r.title,
                panel_title="French-Manga",
            )
            for r in results
        ]

        while True:  # ── Results level ──
            choice = select_with_preview(
                [r.title for r in results],
                f"{icon('tv')} {t('Search Results:')}", previews,
            )
            if choice >= len(results):
                break  # → search input
            selection = results[choice]

            try:
                with spinner(f"{t('Loading')} {selection.title}…"):
                    data = french_manga.get_episodes(selection.url)
            except Exception:
                print_warning(t("Failed to load (network/source issue)."))
                pause()
                continue

            langs = [lng for lng in ("vf", "vostfr") if data.get(lng)]
            if not langs:
                print_warning(t("No episodes found."))
                pause()
                continue

            from .. import terminal_image
            terminal_image.show_poster(
                data.get("cover"),
                info_lines=[f"{t('Languages')}: {', '.join(lg.upper() for lg in langs)}"],
            )

            while True:  # ── Language level ──
                if len(langs) == 1:
                    selected_lang = langs[0]
                else:
                    with crumb(selection.title):
                        lang_idx = select_from_list(
                            langs + [t("← Back")],
                            f"{icon('globe')} {t('Select Language:')}",
                            clear_on_back=False, inline=True,
                        )
                    if lang_idx >= len(langs):
                        break  # → results
                    selected_lang = langs[lang_idx]

                episodes = data[selected_lang]
                ep_nums = sorted(episodes.keys(), key=_episode_sort_key)
                ep_idx = 0

                while True:  # ── Episodes level ──
                    ep_options = [
                        f"{t('Episode')} {n}" + episode_badges(
                            data.get("title") or selection.title,
                            selected_lang.upper(), f"{t('Episode')} {n}")
                        for n in ep_nums
                    ] + [f"{icon('download')} {t('Download')}", t("← Back")]
                    with crumb(selection.title), crumb(selected_lang.upper()):
                        ep_idx = select_from_list(
                            ep_options, f"{icon('tv')} {t('Select Episode:')}",
                            default_index=min(ep_idx, len(ep_nums) - 1),
                            clear_on_back=False, inline=True,
                        )
                    if ep_idx == len(ep_nums):  # Download ALL
                        ep_objects = [
                            _Ep(f"{t('Episode')} {n}", episodes[n], selection.url)
                            for n in ep_nums
                        ]
                        preferred = _pick_player_for_batch(
                            ep_objects,
                            {"Referer": french_manga.website_origin + "/"},
                        )
                        if preferred is None:
                            continue
                        download_episodes_batch(
                            provider_name="French-Manga",
                            series_title=data.get("title") or selection.title,
                            season_title=selected_lang.upper(),
                            episodes=ep_objects,
                            series_url=selection.url,
                            season_url=selection.url,
                            logo_url=data.get("cover", ""),
                            headers={"Referer": french_manga.website_origin + "/"},
                            preferred_player=preferred,
                        )
                        continue
                    if ep_idx > len(ep_nums):
                        break  # → language (or results when single-language)

                    _play_episodes(
                        data.get("title") or selection.title,
                        selection.url, selected_lang, episodes, ep_nums, ep_idx,
                        cover=data.get("cover", ""),
                    )
                    # Back from players → episodes list again.

                if len(langs) == 1:
                    break  # → results


def resume_french_manga(data):
    """Resume French-Manga playback from history."""
    series_url = data.get("series_url") or data.get("episode_url") or ""
    series_title = data.get("series_title", "")
    lang = (data.get("season_title") or "vf").lower()
    if lang not in ("vf", "vostfr"):
        lang = "vf"
    ep_str = (data.get("episode_title") or "").replace("Épisode", "").replace("Episode", "").strip()

    if not series_url:
        print_warning(t("Cannot resume this entry (missing link)."))
        pause()
        return

    try:
        with spinner(f"{t('Loading')} {series_title}…"):
            epdata = french_manga.get_episodes(series_url)
    except Exception:
        print_warning(t("Failed to load (network/source issue)."))
        pause()
        return
    episodes = epdata.get(lang) or {}
    if not episodes:
        # The stored language has no episodes anymore — fall back to the other.
        for alt in ("vf", "vostfr"):
            if epdata.get(alt):
                lang, episodes = alt, epdata[alt]
                break
    if not episodes:
        print_warning(t("No episodes found."))
        pause()
        return

    ep_nums = sorted(episodes.keys(), key=_episode_sort_key)
    try:
        cur_idx = ep_nums.index(ep_str)
    except ValueError:
        cur_idx = 0

    cur_ep = ep_nums[cur_idx]
    has_next = cur_idx + 1 < len(ep_nums)

    options = []
    if has_next:
        options.append(f"▶ {t('Continue')} ({t('Episode')} {ep_nums[cur_idx + 1]})")
    options.append(f"{icon('repeat')} {t('Watch again')} ({t('Episode')} {cur_ep})")
    options.append(t("← Cancel"))

    choice = select_from_list(
        options, t("What would you like to do?"),
        clear_on_back=False, inline=True,
    )
    if options[choice] == t("← Cancel"):
        return

    start_idx = cur_idx + 1 if (has_next and choice == 0) else cur_idx
    _play_episodes(
        series_title, series_url, lang, episodes, ep_nums, start_idx,
        cover=epdata.get("cover", ""),
    )
