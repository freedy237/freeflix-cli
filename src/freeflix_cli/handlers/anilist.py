from ..anilist import anilist_client
from ..tracker import tracker
import re
from ..cli_utils import (
    select_from_list,
    select_with_preview,
    make_preview,
    print_info,
    print_warning,
    print_error,
    print_success,
    get_user_input,
    clean_title,
    pause,
)
from .anime_sama import anime_sama
from . import goldenanime
from ..i18n import t
from ..icons import icon
from ..skip import episode_number


def handle_anilist_continue():
    """Handle the 'Continue from AniList' flow."""
    token = tracker.get_anilist_token()
    if not token:
        print_error(t("Please configure your AniList token in Settings > AniList first."))
        pause()
        return

    anilist_client.set_token(token)
    print_info(t("Fetching your watching list from AniList..."))

    # Needs user ID first
    user = anilist_client.validate_token()
    if not user:
        # The reason was told just above; the token may be fine, and the
        # connection down.
        if anilist_client.last_status in (400, 401, 403):
            print_error(t("Invalid AniList token."))
        pause()
        return

    entries = anilist_client.get_user_watching(user["id"])
    if not entries:
        print_warning(t("No anime currently watching found on AniList."))
        pause()
        return

    # Selection list WITH sixel posters, like the regular source flows.
    labels, previews = [], []
    for e in entries:
        title = e["media"]["title"]["english"] or e["media"]["title"]["romaji"]
        progress = e["progress"] or 0
        total = e["media"]["episodes"] or "?"
        if isinstance(total, int) and progress >= total:
            status = f"{t('Finished')} {progress}/{total}"
        else:
            status = f"{t('Ep')} {progress+1}/{total}"
        _ci = e["media"].get("coverImage", {}) or {}
        cover = _ci.get("extraLarge") or _ci.get("large") or _ci.get("medium") or ""
        labels.append(f"{title} ({status})")
        previews.append(make_preview(cover=cover, title=title,
                                     lines=[status], panel_title="AniList"))

    choice_idx = select_with_preview(labels, t("Select Anime to Continue:"), previews)
    if choice_idx >= len(entries):  # Esc / Back
        return

    selected_entry = entries[choice_idx]
    media_title = (
        selected_entry["media"]["title"]["english"]
        or selected_entry["media"]["title"]["romaji"]
    )
    media_id = selected_entry["mediaId"]
    progress = selected_entry["progress"] or 0
    total = selected_entry["media"]["episodes"] or "?"
    next_episode_num = progress + 1

    if isinstance(total, int) and progress >= total:
        print_info(
            f"{t('Target:')} [cyan]{media_title}[/cyan] - [yellow]{t('Completed')} ({progress}/{total})[/yellow]"
        )
        # Reset to last episode for easier replay or just stay at progress
        next_episode_num = progress
    else:
        print_info(f"{t('Target:')} [cyan]{media_title}[/cyan] - {t('Episode')} {next_episode_num}")

    # Extract cover URL for both providers (extraLarge = sharpest) and keep
    # the artwork visible while choosing the source.
    _ci = selected_entry["media"].get("coverImage", {}) or {}
    cover_url = _ci.get("extraLarge") or _ci.get("large") or _ci.get("medium")
    from .. import terminal_image
    terminal_image.show_poster(
        cover_url or "",
        info_lines=[f"{t('Episode')} {next_episode_num}"],
    )

    # --- Provider Selection ---
    providers = ["Anime-Sama (VF/VOSTFR)", "GoldenAnime (VO)", t("← Back")]
    p_choice = select_from_list(
        providers, t("Select a Provider:"),
        clear_on_back=False, inline=True,
    )

    if p_choice == 2:  # Back
        return

    if p_choice == 1:  # GoldenAnime
        goldenanime.handle_goldenanime_episode(
            title=media_title,
            anilist_id=media_id,
            start_episode=next_episode_num,
            cover_url=cover_url,
        )
        return

    # --- Anime-Sama path : search → match → seasons → languages → episodes,
    #     one level per Back (state kept, no refetch). ---
    _anilist_anime_sama_flow(
        media_title,
        selected_entry["media"]["title"]["romaji"],
        media_id,
        next_episode_num,
    )


def _anilist_target_season(media_title, romaji_title):
    """Detect 'Season X' / 'S X' / 'Part X' in an AniList title (or None)."""
    for cand in (media_title, romaji_title):
        if not cand:
            continue
        for pat in (r"Season\s+(\d+)", r"\s+S(\d+)", r"Part\s+(\d+)"):
            m = re.search(pat, cand, re.IGNORECASE)
            if m:
                return int(m.group(1))
    return None


def _search(query):
    """Results of Anime-Sama, [] when it does not answer."""
    try:
        return anime_sama.search(query)
    except Exception as e:
        print_warning(f"{t('Search failed (network/source issue):')} {type(e).__name__}")
        return []


def _anilist_anime_sama_flow(media_title, romaji_title, media_id, next_episode_num):
    """Anime-Sama leg of 'Continue from AniList', with a one-level Back stack."""
    anime_sama.get_website_url()
    cleaned_title = clean_title(media_title)

    print_info(f"{t('Searching for')} '{media_title}' {t('on Anime-Sama')}...")
    results = _search(media_title)
    if not results and cleaned_title != media_title:
        print_info(f"{t('No results for full title. Trying cleaned:')} '{cleaned_title}'...")
        results = _search(cleaned_title)
    if not results and romaji_title and romaji_title != media_title:
        print_warning(
            f"{t('No results for English title. Trying Romaji:')} '{romaji_title}'..."
        )
        results = _search(romaji_title)
    if not results:
        cleaned_romaji = clean_title(romaji_title)
        if cleaned_romaji and cleaned_romaji != romaji_title:
            print_info(f"{t('Trying cleaned Romaji:')} '{cleaned_romaji}'...")
            results = _search(cleaned_romaji)

    if not results:
        print_warning(t("No results found on Anime-Sama."))
        if select_from_list(
            [t("Try Manual Search"), t("← Back")],
            t("What would you like to do?"),
            clear_on_back=False, inline=True,
        ) != 0:
            return
        manual_query = get_user_input(t("Enter search query"))
        if not manual_query:
            return
        results = _search(manual_query)
        if not results:
            print_error(t("Still no results found."))
            pause()
            return

    target_season_num = _anilist_target_season(media_title, romaji_title)
    from .playback import go_to_next, play_episode_flow
    from ..player_manager import episode_badges

    previews = [
        make_preview(
            cover=getattr(r, "img", ""),
            title=r.title,
            lines=[", ".join(getattr(r, "genres", []) or [])],
            panel_title="AniList → Anime-Sama",
        )
        for r in results
    ]

    while True:  # ── Match level ──
        r_idx = select_with_preview(
            [r.title for r in results],
            t("Select the matching result:"),
            previews,
        )
        if r_idx >= len(results):
            return  # → home
        selection = results[r_idx]

        print_info(f"{t('Loading')} [cyan]{selection.title}[/cyan]...")
        try:
            series = anime_sama.get_series(selection.url)
        except Exception as e:
            print_error(f"{t('Failed to load (network/source issue):')} {type(e).__name__}")
            pause()
            continue
        if not series.seasons:
            print_warning(t("No seasons found."))
            pause()
            continue

        from .. import terminal_image
        terminal_image.show_poster(
            getattr(series, "img", "") or getattr(selection, "img", ""),
            info_lines=[
                f"{len(series.seasons)} "
                f"{t('season') if len(series.seasons) == 1 else t('seasons')}",
                ", ".join(getattr(series, "genres", []) or []),
            ],
        )

        default_season_idx = 0
        if target_season_num is not None:
            for i, sea in enumerate(series.seasons):
                s_match = re.search(r"(?:Saison|Season)\s+(\d+)", sea.title, re.IGNORECASE)
                if s_match and int(s_match.group(1)) == target_season_num:
                    default_season_idx = i
                    break
                if (target_season_num == 1
                        and "Saison" not in sea.title
                        and "Season" not in sea.title
                        and len(series.seasons) == 1):
                    default_season_idx = 0
                    break

        while True:  # ── Season level ──
            season_idx = select_from_list(
                [sea.title for sea in series.seasons] + [t("← Back")],
                f"{icon('tv')} {t('Select Season:')}",
                default_index=default_season_idx,
                clear_on_back=False, inline=True,
            )
            if season_idx >= len(series.seasons):
                break  # → match list
            selected_season_access = series.seasons[season_idx]
            if target_season_num is not None:
                print_info(
                    f"AniList {t('suggests')} [bold]{t('Season')} {target_season_num}[/bold]."
                )
            print_info(f"{t('Loading')} [cyan]{selected_season_access.title}[/cyan]...")
            try:
                season = anime_sama.get_season(selected_season_access.url)
            except Exception as e:
                print_error(f"{t('Failed to load season (network/source issue):')} {type(e).__name__}")
                pause()
                continue
            if not season.episodes:
                print_warning(t("No episodes found."))
                pause()
                continue
            tracker.set_anilist_mapping("Anime-Sama", series.title, media_id, season.title)
            langs = list(season.episodes.keys())

            while True:  # ── Language level ──
                if len(langs) == 1:
                    selected_lang = langs[0]
                else:
                    lang_idx = select_from_list(
                        langs + [t("← Back")],
                        f"{icon('globe')} {t('Select Language:')}",
                        clear_on_back=False, inline=True,
                    )
                    if lang_idx >= len(langs):
                        break  # → season
                    selected_lang = langs[lang_idx]
                episodes = season.episodes[selected_lang]

                # Default cursor on the episode AniList says comes next.
                start_ep_idx = 0
                for i, ep in enumerate(episodes):
                    if episode_number(ep.title) == next_episode_num:
                        start_ep_idx = i
                        break

                # Auto-continues like before, but every exit from the player
                # list now lands on the EPISODE list — one level up — instead
                # of jumping to the language menu (Back) or straight home
                # (end of playback). Back stack:
                # players → episodes → language → season → results.
                ep_idx = start_ep_idx
                while True:  # ── Play level (auto-continues) ──
                    selected_episode = episodes[ep_idx]

                    def _anilist_update(ep=selected_episode):
                        number = episode_number(ep.title)
                        if number and anilist_client.update_progress(
                                media_id, number):
                            print_success(t("AniList updated!"))

                    success = play_episode_flow(
                        provider_name="Anime-Sama",
                        series_title=series.title,
                        season_title=season.title,
                        episode=selected_episode,
                        series_url=series.url,
                        season_url=selected_season_access.url,
                        logo_url=series.img,
                        headers={"Referer": anime_sama.website_origin},
                        anilist_callback=_anilist_update,
                        has_next=ep_idx + 1 < len(episodes),
                    )
                    if success and ep_idx + 1 < len(episodes) and go_to_next(
                            f"{t('Play next:')} {episodes[ep_idx + 1].title} ?"):
                        ep_idx += 1
                        continue

                    # Back from the players, or the episode finished: show the
                    # episode list (one level up) so the flow stays coherent.
                    chosen = select_from_list(
                        [e.title + episode_badges(series.title, season.title, e.title)
                         for e in episodes] + [t("← Back")],
                        f"{icon('tv')} {t('Select Episode:')}",
                        default_index=min(ep_idx, len(episodes) - 1),
                        clear_on_back=False, inline=True,
                    )
                    if chosen >= len(episodes):
                        break  # → language (one level up)
                    ep_idx = chosen
                if len(langs) == 1:
                    break  # single language → season menu
