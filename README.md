<p align="center">
  <img src="https://raw.githubusercontent.com/freedy237/freeflix-cli/main/assets/logo.png" alt="FreeFlix" width="220">
</p>

<h1 align="center">FreeFlix 🍿</h1>

<p align="center">
  <em>Movies, series and anime in your terminal — or in their own WezTerm window.</em>
</p>

<p align="center">
  <a href="https://github.com/freedy237/freeflix-cli/releases/latest"><img src="https://img.shields.io/github/v/release/freedy237/freeflix-cli?label=release" alt="Release"></a>
  <a href="https://github.com/freedy237/freeflix-cli/actions/workflows/ci.yml"><img src="https://github.com/freedy237/freeflix-cli/actions/workflows/ci.yml/badge.svg" alt="CI"></a>
  <a href="LICENSE"><img src="https://img.shields.io/badge/License-GPLv3-blue.svg" alt="License: GPL v3"></a>
</p>

---

## Download FreeFlix

**[Download FreeFlix](https://github.com/freedy237/freeflix-cli/releases/latest)** — always the latest version.

The native app window is **optional**. A terminal install keeps updating in
place through PyPI/uv/pip (a small wheel), with no application installer to
download. Use this link only if you want the WezTerm window and the menu icon.

- **Windows 10/11** — `.exe` installer, x64 and ARM64
- **Fedora / RHEL** — `.rpm`
- **Debian / Ubuntu** — `.deb`
- **Other Linux** — `.AppImage`
- **macOS** — `.dmg`, Apple Silicon and Intel
- **Python package** — [freeflix-cli on PyPI](https://pypi.org/project/freeflix-cli/)

[Checksums and all releases](https://github.com/freedy237/freeflix-cli/releases)

The installers are unsigned: Windows SmartScreen asks once for
“More info → Run anyway”; macOS asks for “Open Anyway”. The SHA-256 files are
published next to every asset.

---

## New: Flutter app (preview)

A desktop/mobile Flutter shell is now in proof of concept under
[`apps/freeflix_app`](apps/freeflix_app/README.md): Cinema Noir theme, global
search that calls the Rust core for **Anime-Sama, French-Stream and Coflix**
through `flutter_rust_bridge`, and a `media_kit` player for a test HLS stream.
**Installable previews** are published on the
[FreeFlix App 0.1.0 preview release](https://github.com/freedy237/freeflix-cli/releases/tag/app-preview-0.1.0):
Linux `.deb`, Windows `.exe`, macOS Apple Silicon `.dmg` and Android `.apk`.
No command line is needed. Detail pages, real playback from search, and
downloads are the next steps. The terminal TUI remains the official, complete
client.

---

## The window is WezTerm

**FreeFlix would not exist as an application without
[WezTerm](https://wezterm.org), the GPU-accelerated terminal by
[Wez Furlong](https://github.com/wez).** WezTerm is embedded in every package:
it draws the window, the sixel posters, the Nerd Fonts and the colours. Huge
thanks to the WezTerm project and its contributors.

- [WezTerm website](https://wezterm.org) · [WezTerm on GitHub](https://github.com/wezterm/wezterm)
- Every FreeFlix package — Windows, Linux, macOS — contains its own native
  WezTerm. No terminal needs to be installed separately.

---

## What you get

- **Streaming in VF / VOSTFR / VO**: Anime-Sama, HiAnime, GoldenAnime,
  GoldenMS, Coflix, French-Stream, Papystreaming, YTS/EZTV and Nyaa.
- **Optional app window**: WezTerm, menu icon, sharp posters, Nerd icons,
  keyboard and mouse navigation — the terminal UI remains the default.
- **Movies, series and anime** with AniList sync, OpenSubtitles fallback and a
  weekly Anime-Sama planning.
- **Live football** (Match) with HD/SD/Low/Auto and mpv or VLC.
- **Downloads**: single episodes or a whole season, resume, quality choice,
  watched/downloaded badges, and a Local Downloads browser.
- **Anime4K** shaders pre-bundled but **off by default**; enable them when you
  want GPU upscaling.
- **Isolated player configs**: your own mpv/VLC settings are never touched.

---

## Updates

- **Terminal install** (`uv`/`pip`): updates in place through PyPI — a small
  wheel, no app installer and no migration screen.
- **Native app**: the first install is the full app. After that, FreeFlix
  downloads only the **engine** for the new version, verifies its SHA-256 and
  restarts inside the same app. WezTerm, ImageMagick and chafa are never
  re-downloaded.
- New users download the app once; the download link never changes.

---

## Moving from 2.7 to 3.0

FreeFlix keeps your settings, history, follows and downloads: the data folders
are the same.

**Your terminal install keeps working exactly as before.** It updates in place
through PyPI/uv/pip — a small wheel, not the application installer — so the
version in the system changes without a large download. There is no migration
screen and no app to install.

The native app window is optional: the **Download FreeFlix** link above opens
the WezTerm app and the menu icon if you want them. Servers, SSH and Termux
keep the terminal automatically.

**Windows defaults to chafa** (Unicode-block posters, bundled) because
WezTerm's Windows sixel output is not reliable; sixel/iTerm2 remains available
as an explicit choice in the settings.

---

## Requirements

The application package is self-contained: **Python, WezTerm, ImageMagick and
chafa are bundled** (ImageMagick and chafa on Windows), and the package
manager installs **mpv, ffmpeg and yt-dlp**. Optional extras — aria2 for faster
downloads, ImageMagick/chafa on Linux/macOS — are offered at first launch,
never installed silently.

---

## Credits

FreeFlix is built on excellent open-source work. Thank you to all of it.

**The window**
- **[WezTerm](https://wezterm.org)** by [Wez Furlong](https://github.com/wez) —
  the terminal that IS the FreeFlix window, embedded in every package.
  [GitHub](https://github.com/wezterm/wezterm)
- **[autoflix-cli](https://github.com/PaulExplorer/autoflix-cli)** by
  [PaulExplorer](https://github.com/PaulExplorer) — the original project and
  the scraping foundation.

**Playback and downloads**
- **[mpv](https://mpv.io)** ([GitHub](https://github.com/mpv-player/mpv)) and
  **[VLC](https://www.videolan.org/vlc/)** ([GitHub mirror](https://github.com/videolan/vlc)) — the players.
- **[FFmpeg](https://ffmpeg.org)** ([GitHub mirror](https://github.com/FFmpeg/FFmpeg)),
  **[yt-dlp](https://github.com/yt-dlp/yt-dlp)** and
  **[aria2](https://aria2.github.io)** ([GitHub](https://github.com/aria2/aria2)) —
  HLS, extraction and downloads.
- **[Anime4K](https://github.com/bloc97/Anime4K)** by bloc97 — GPU upscaling.
- **[ModernZ](https://github.com/Samillion/ModernZ)** by Samillion and
  **[thumbfast](https://github.com/po5/thumbfast)** by po5 — mpv controls and
  thumbnails.

**Posters and terminal UI**
- **[ImageMagick](https://imagemagick.org)**
  ([GitHub](https://github.com/ImageMagick/ImageMagick)) — sixel/PNG poster
  encoding.
- **[chafa](https://hpjansson.org/chafa/)** by Hans Petter Jansson
  ([GitHub](https://github.com/hpjansson/chafa)) — Unicode block posters.
- **[Rich](https://github.com/Textualize/rich)** by
  [Will McGugan](https://github.com/willmcgugan) — the UI.
- **[readchar](https://github.com/magmax/python-readchar)** — keyboard input.
- **[Nerd Fonts](https://www.nerdfonts.com/)** and **CaskaydiaCove**
  ([GitHub](https://github.com/ryanoasis/nerd-fonts)) — icons and glyphs.

**Scraping and data**
- **[curl_cffi](https://github.com/lexiforest/curl_cffi)**,
  **[Beautiful Soup](https://www.crummy.com/software/BeautifulSoup/)**,
  **[lxml](https://lxml.de)**, **[html5lib](https://github.com/html5lib/html5lib-python)**,
  **[m3u8](https://github.com/globocom/m3u8)**,
  **[PyCryptodome](https://www.pycryptodome.org)**,
  **[jsbeautifier](https://github.com/beautify-web/js-beautify)** and
  **[platformdirs](https://github.com/platformdirs/platformdirs)**.
- **[AniList](https://anilist.co)** ([API docs](https://github.com/AniList/ApiV2-GraphQL-Docs))
  and **[OpenSubtitles](https://www.opensubtitles.com)** APIs,
  **[Nyaa](https://nyaa.si)** for torrents, and the streaming sites the app
  browses (Anime-Sama, HiAnime, GoldenAnime, GoldenMS, Coflix, French-Stream,
  Papystreaming, YTS, EZTV, YacineTV). FreeFlix is not affiliated with them.

**Build and packaging**
- **[Python](https://www.python.org)** ([GitHub](https://github.com/python/cpython)),
  **[PyInstaller](https://pyinstaller.org)**
  ([GitHub](https://github.com/pyinstaller/pyinstaller)),
  **[Inno Setup](https://jrsoftware.org/isinfo.php)** by Jordan Russell
  ([GitHub](https://github.com/jrsoftware/issrc)),
  **[linuxdeploy](https://github.com/linuxdeploy/linuxdeploy)**,
  **[AppImage](https://appimage.org)**
  ([GitHub](https://github.com/AppImage/AppImageKit)),
  **[uv](https://github.com/astral-sh/uv)** and
  **[GitHub Actions](https://github.com/features/actions)**.

**Maintainer**
- **[@freedy237](https://github.com/freedy237)** — FreeFlix.

---

## Disclaimer

FreeFlix is an automated search tool, not a host: it only displays links and
metadata from independent third-party websites. No media is hosted or stored
by the project. The user is responsible for complying with the laws of their
country. Copyright holders should contact the actual file hosts. This project
is for educational purposes only.

## License

GNU General Public License v3.0 — see [LICENSE](./LICENSE).
