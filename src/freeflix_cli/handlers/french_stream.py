import re

from ..scraping import french_stream, player
from ..scraping.objects import FrenchStreamMovie, FrenchStreamSeason
from ..cli_utils import (
    clear_screen,
    select_from_list,
    select_with_preview,
    make_preview,
    print_info,
    print_warning,
    get_user_input,
    pause,
    skeleton,
    spinner,
    crumb,
)
from ..tracker import tracker
from ..icons import icon
from ..i18n import t
from .playback import (
    play_episode_flow, download_episodes_batch, _pick_player_for_batch, go_to_next,
)
from ..player_manager import episode_badges
from ..skip import find_episode


def _series_from_season_page(title: str) -> str:
    """Series name from a season page title ("FROM - Saison 1" -> "FROM").

    French-Stream used to pass the season page title as BOTH the series and
    the season, which built titles/folders like
    "FROM - Saison 1 - FROM - Saison 1 - Episode 1" and made batch folder
    names huge. Stripping the season suffix fixes both.
    """
    clean = re.sub(
        r"\s*[-–]\s*(?:s[ée]rie|saison\s*\d+.*|season\s*\d+.*)$",
        "", title or "", flags=re.I,
    ).strip(" -")
    return clean or (title or "")


def resolve_url(url, base):
    """Helper to resolve partial URLs."""
    if not url:
        return ""
    if url.startswith("http"):
        return url
    return base.rstrip("/") + "/" + url.lstrip("/")


def handle_french_stream():
    """Handle French-Stream provider flow.

    Back stack : results ← languages ← episodes ← players, one level per Esc.
    """
    last_query = ""
    while True:  # ── Search level ──
        clear_screen()  # each new search starts clean
        query = get_user_input(
            t("Search query (or 'exit' to back)"),
            default=last_query or None,
            header=f"{icon('flag_fr')} French-Stream",
            history=tracker.get_search_history(),
        )
        if not query or query.lower() == "exit":
            return
        last_query = query
        tracker.add_search_query(query)

        try:
            with skeleton(f"{t('Searching for')} {query}…"):
                results, has_more = french_stream.search_page(query, 1)
                results = french_stream.enrich_posters(results)
        except french_stream.FrenchStreamUnavailable:
            # The AJAX search endpoint is blocked (403), but the public
            # sitemap still lists the catalogue. Search titles locally so the
            # provider keeps working instead of pretending it has no results.
            with spinner(f"{t('Searching for')} {query}…"):
                results = french_stream.enrich_posters(
                    french_stream.sitemap_search(query)
                )
            has_more = False
            if not results:
                print_warning(t(
                    "French-Stream may be unreachable or blocking the request."))
                pause()
                continue
        # Live counter: an empty/short list must never look like a silent
        # failure.
        print_info(f"{icon('search')} {len(results)} "
                   f"{t('result(s) found')}")

        if not results:
            # A genuine empty search (the anti-robot block raises above).
            print_warning(t("No results found."))
            pause()
            continue

        page = 1
        while True:  # ── Results level (one page at a time) ──
            labels = [r.title for r in results]
            previews = [
                make_preview(
                    cover=getattr(r, "img", ""),
                    title=r.title,
                    lines=[", ".join(getattr(r, "genres", []) or [])],
                    panel_title="French-Stream",
                )
                for r in results
            ]
            if has_more:
                labels.append(f"{icon('list')} {t('Show more')}")
                previews.append(make_preview(
                    title=t("Show more"),
                    lines=[t("Load the next page")],
                    panel_title="French-Stream",
                ))

            choice_idx = select_with_preview(
                labels, f"{icon('tv')} {t('Search Results:')}", previews,
            )
            if has_more and choice_idx == len(results):
                page += 1
                try:
                    with skeleton(f"{t('Loading')}…"):
                        more, has_more = french_stream.search_page(query, page)
                        more = french_stream.enrich_posters(more)
                except french_stream.FrenchStreamUnavailable:
                    print_warning(t(
                        "French-Stream may be unreachable or blocking the request."))
                    pause()
                    continue
                if not more:
                    has_more = False
                    print_warning(t("No more results."))
                    continue
                known = {r.url for r in results}
                added = [r for r in more if r.url not in known]
                results.extend(added)
                print_info(f"{icon('search')} {len(results)} "
                           f"{t('result(s) found')}")
                continue
            if choice_idx >= len(results):
                break  # → search input
            selection = results[choice_idx]

            from .. import terminal_image

            # ── Series card: choose the season FIRST ──────────────────
            # French-Stream search returns whole shows as one card with a
            # data-seasons list (e.g. "FROM - série", 4 seasons). Without this
            # picker the app only ever opened season 1 — or, before the parser
            # fix, hid the show entirely.
            season_url = selection.url
            season_poster = getattr(selection, "img", "")
            season_info = [", ".join(getattr(selection, "genres", []) or [])]
            if getattr(selection, "seasons", None):
                terminal_image.show_poster(
                    season_poster,
                    info_lines=season_info[:1] + [
                        f"{len(selection.seasons)} "
                        f"{t('season') if len(selection.seasons) == 1 else t('seasons')}"
                    ],
                )
                s_labels = [
                    f"{icon('tv')} {t('Season')} {s.get('n')}"
                    for s in selection.seasons
                ] + [t("← Back")]
                s_idx = select_from_list(
                    s_labels,
                    f"{icon('tv')} {t('Select Season:')}",
                    clear_on_back=False, inline=True,
                )
                if s_idx >= len(selection.seasons):
                    continue  # → results
                chosen = selection.seasons[s_idx]
                season_url = chosen.get("url") or season_url
                season_poster = chosen.get("poster") or season_poster
                season_info = [f"{t('Season')} {chosen.get('n')}"]

            try:
                with spinner(f"{t('Loading')} {selection.title}…"):
                    content = french_stream.get_content(season_url)
            except Exception:
                print_warning(t("Failed to load (network/source issue)."))
                pause()
                continue

            if getattr(content, "blocked", False):
                print_warning(t(
                    "French-Stream is blocking requests (anti-robot). "
                    "Wait a few seconds and try again."))
                pause()
                continue

            terminal_image.show_poster(
                getattr(content, "img", "") or season_poster,
                info_lines=season_info,
            )

            if isinstance(content, FrenchStreamMovie):
                if not content.players:
                    print_warning(t("No players found."))
                    pause()
                    continue
                if not [p for p in content.players if player.is_supported(p.url)]:
                    print_warning(t("No supported players found."))
                    pause()
                    continue
                play_episode_flow(
                    provider_name="French-Stream",
                    series_title=content.title,
                    season_title="Movie",
                    series_url=content.url,
                    season_url=content.url,
                    logo_url=content.img,
                    headers={"Referer": french_stream.website_origin},
                    episode=content,
                )
                continue  # Back from players → results

            # ── Series ──
            # Clean split: series "FROM", season "FROM - Saison 1". The handler
            # used to pass content.title as BOTH, duplicating every name.
            series_name = _series_from_season_page(content.title)
            season_name = content.title
            saved_progress = (
                tracker.get_series_progress("French-Stream", series_name)
                or tracker.get_series_progress("French-Stream", content.title)
            )
            if saved_progress:
                choice = select_from_list(
                    [
                        f"{t('Resume')} {saved_progress['season_title']} - {saved_progress['episode_title']}",
                        t("Browse Episodes"),
                        t("← Back"),
                    ],
                    f"{t('Found saved progress for')} {content.title} :",
                    clear_on_back=False, inline=True,
                )
                if choice == 0:
                    resume_french_stream(saved_progress)
                    continue  # → results
                if choice == 2:
                    continue  # ← Back / Esc → results

            langs = list(content.episodes.keys())
            if not langs:
                print_warning(t("No episodes found."))
                # The API can return an empty object when the site is busy /
                # blocking, or when every announced player is dead. Say so
                # instead of letting the user think the season has no episodes.
                print_info(t("French-Stream may be unreachable or blocking the request."))
                pause()
                continue

            while True:  # ── Language level ──
                if len(langs) == 1:
                    lang = langs[0]
                else:
                    l_idx = select_from_list(
                        langs + [t("← Back")],
                        f"{icon('globe')} {t('Select Language:')}",
                        clear_on_back=False, inline=True,
                    )
                    if l_idx >= len(langs):
                        break  # → results
                    lang = langs[l_idx]
                episodes = content.episodes[lang]
                ep_idx = 0

                while True:  # ── Episodes level ──
                    with crumb(content.title), crumb(lang):
                        ep_labels = [
                            e.title + episode_badges(series_name, season_name, e.title)
                            for e in episodes
                        ]
                        ep_idx = select_from_list(
                            ep_labels + [f"{icon('download')} {t('Download')}", t("← Back")],
                            f"{icon('tv')} {t('Select Episode:')}",
                            default_index=min(ep_idx, len(episodes) - 1),
                            clear_on_back=False, inline=True,
                        )
                    if ep_idx == len(episodes):  # Download ALL
                        preferred = _pick_player_for_batch(
                            episodes, {"Referer": french_stream.website_origin}
                        )
                        if preferred is None:
                            continue
                        download_episodes_batch(
                            provider_name="French-Stream",
                            series_title=series_name,
                            season_title=season_name,
                            episodes=episodes,
                            series_url=content.url,
                            season_url=content.url,
                            logo_url=getattr(content, "img", None),
                            headers={"Referer": french_stream.website_origin},
                            preferred_player=preferred,
                        )
                        continue
                    if ep_idx > len(episodes):
                        break  # → language (or results when single)

                    while play_episode_flow(
                        provider_name="French-Stream",
                        series_title=series_name,
                        season_title=season_name,
                        series_url=content.url,
                        season_url=content.url,
                        logo_url=getattr(content, "img", None) or season_poster,
                        headers={"Referer": french_stream.website_origin},
                        episode=episodes[ep_idx],
                        has_next=ep_idx + 1 < len(episodes),
                    ) and ep_idx + 1 < len(episodes) and go_to_next(
                        f"{t('Play next:')} {episodes[ep_idx + 1].title} ?"
                    ):
                        ep_idx += 1
                    # Back from players → episodes list again.

                if len(langs) == 1:
                    break  # → results


def resume_french_stream(data):
    """Resume French-Stream playback."""
    print_info(f"{t('Resuming')} [cyan]{data['series_title']}[/cyan]...")

    data["series_url"] = resolve_url(data["series_url"], french_stream.website_origin)
    data["season_url"] = resolve_url(data["season_url"], french_stream.website_origin)
    if "episode_url" in data:
        data["episode_url"] = resolve_url(
            data["episode_url"], french_stream.website_origin
        )

    # We load content from SERIES URL (or movie url)
    try:
        content = french_stream.get_content(data["series_url"])
    except Exception:
        # Including the anti-robot challenge: report it instead of crashing.
        print_warning(t("Failed to load (network/source issue)."))
        pause()
        return

    if getattr(content, "blocked", False):
        print_warning(t(
            "French-Stream is blocking requests (anti-robot). "
            "Wait a few seconds and try again."))
        pause()
        return

    if isinstance(content, FrenchStreamMovie):
        if not content.players:
            print_warning(t("No players found."))
            pause()
            return

        play_episode_flow(
            provider_name="French-Stream",
            series_title=content.title,
            season_title="Movie",
            series_url=content.url,
            season_url=content.url,
            logo_url=content.img,
            headers={"Referer": french_stream.website_origin},
            episode=content,
        )
        return

    elif isinstance(content, FrenchStreamSeason):
        langs = list(content.episodes.keys())
        if not langs:
            print_warning(t("No episodes found."))
            pause()
            return

        # Ask language (simple assumption: user knows which lang they watched, or we could save it)
        if len(langs) == 1:
            lang = langs[0]
        else:
            l_idx = select_from_list(
                langs + [t("← Back")],
                f"{icon('globe')} {t('Select Language:')}",
                clear_on_back=False, inline=True,
            )
            if l_idx >= len(langs):
                return  # → history list
            lang = langs[l_idx]

        episodes = content.episodes[lang]
        series_name = _series_from_season_page(content.title)
        season_name = content.title

        start_ep_idx = find_episode(episodes, data["episode_title"])

        options = [
            (
                f"{t('Continue')} ({t('Next:')} {episodes[start_ep_idx+1].title})"
                if start_ep_idx + 1 < len(episodes)
                else t("No next episode")
            ),
            f"{t('Watch again')} ({data['episode_title']})",
            t("Cancel"),
        ]
        choice = select_from_list(
            options, t("What would you like to do?"),
            clear_on_back=False, inline=True,
        )
        if choice == 2:
            return
        elif choice == 0:
            if start_ep_idx + 1 < len(episodes):
                start_ep_idx += 1
            else:
                return

        ep_idx = start_ep_idx
        while True:
            selected_episode = episodes[ep_idx]
            if not selected_episode.players:
                print_warning(t("No players found."))
                pause()
                return

            success = play_episode_flow(
                provider_name="French-Stream",
                series_title=series_name,
                season_title=season_name,
                series_url=content.url,
                season_url=content.url,
                logo_url=getattr(content, "img", None) or data.get("logo_url"),
                headers={"Referer": french_stream.website_origin},
                episode=selected_episode,
                has_next=ep_idx + 1 < len(episodes),
            )

            if success:
                if ep_idx + 1 < len(episodes):
                    if go_to_next(f"{t('Play next:')} {episodes[ep_idx+1].title} ?"):
                        ep_idx += 1
                        continue
            break
