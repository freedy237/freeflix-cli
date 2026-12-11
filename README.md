<p align="center">
  <img src="https://raw.githubusercontent.com/freedy237/freeflix-cli/main/assets/logo.png" alt="FreeFlix" width="220">
</p>

<h1 align="center">FreeFlix 🍿</h1>

<p align="center">
  <em>Movies, series and anime in a real application window — powered by WezTerm.</em>
</p>

<p align="center">
  <a href="https://github.com/freedy237/freeflix-cli/releases/tag/v3.0.1"><img src="https://img.shields.io/github/v/release/freedy237/freeflix-cli?label=release" alt="Release"></a>
  <a href="https://github.com/freedy237/freeflix-cli/actions/workflows/ci.yml"><img src="https://github.com/freedy237/freeflix-cli/actions/workflows/ci.yml/badge.svg" alt="CI"></a>
  <a href="LICENSE"><img src="https://img.shields.io/badge/License-GPLv3-blue.svg" alt="License: GPL v3"></a>
</p>

---

## Download FreeFlix 3.0.1

FreeFlix is an application now: its own **WezTerm** window, sharp posters, a
menu icon, and no terminal setup. The version below is the exact **3.0.1**
release — previous 2.7 terminal installs migrate to it.

| Platform | Download |
|---|---|
| **Windows 10/11 — x64** | [FreeFlix 3.0.1 installer](https://github.com/freedy237/freeflix-cli/releases/download/v3.0.1/freeflix-3.0.1-windows-x86_64-setup.exe) |
| **Windows 11 — ARM64** | [FreeFlix 3.0.1 installer](https://github.com/freedy237/freeflix-cli/releases/download/v3.0.1/freeflix-3.0.1-windows-arm64-setup.exe) |
| **Fedora / RHEL — x64** | [FreeFlix 3.0.1 RPM](https://github.com/freedy237/freeflix-cli/releases/download/v3.0.1/freeflix-3.0.1-1.x86_64.rpm) |
| **Debian / Ubuntu — x64** | [FreeFlix 3.0.1 DEB](https://github.com/freedy237/freeflix-cli/releases/download/v3.0.1/freeflix_3.0.1_amd64.deb) |
| **Linux — x64** | [FreeFlix 3.0.1 AppImage](https://github.com/freedy237/freeflix-cli/releases/download/v3.0.1/freeflix-3.0.1-x86_64.AppImage) |
| **Fedora / RHEL — ARM64** | [FreeFlix 3.0.1 RPM](https://github.com/freedy237/freeflix-cli/releases/download/v3.0.1/freeflix-3.0.1-1.arm64.rpm) |
| **Debian / Ubuntu — ARM64** | [FreeFlix 3.0.1 DEB](https://github.com/freedy237/freeflix-cli/releases/download/v3.0.1/freeflix_3.0.1_arm64.deb) |
| **macOS — Apple Silicon** | [FreeFlix 3.0.1 DMG](https://github.com/freedy237/freeflix-cli/releases/download/v3.0.1/freeflix-3.0.1-arm64.dmg) |
| **macOS — Intel** | [FreeFlix 3.0.1 DMG](https://github.com/freedy237/freeflix-cli/releases/download/v3.0.1/freeflix-3.0.1-x86_64.dmg) |
| **Python package** | [freeflix-cli 3.0.1 on PyPI](https://pypi.org/project/freeflix-cli/3.0.1/) |

[All 3.0.1 downloads and checksums](https://github.com/freedy237/freeflix-cli/releases/tag/v3.0.1)

The installers are unsigned: Windows SmartScreen asks once for
“More info → Run anyway”; macOS asks for “Open Anyway”. The SHA-256 files are
published next to every asset.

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
- **A real app**: WezTerm window, menu icon, sharp posters, Nerd icons,
  keyboard and mouse navigation.
- **Movies, series and anime** with AniList sync, OpenSubtitles fallback and a
  weekly Anime-Sama planning.
- **Live football** (Match) with HD/SD/Low/Auto and mpv or VLC.
- **Downloads**: single episodes or a whole season, resume, quality choice,
  watched/downloaded badges, and a Local Downloads browser.
- **Anime4K** shaders pre-bundled but **off by default**; enable them when you
  want GPU upscaling.
- **Isolated player configs**: your own mpv/VLC settings are never touched.

---

## Moving from 2.7 to 3.0

FreeFlix 3.0 keeps your settings, history, follows and downloads: the data
folders are the same.

On the first launch of a terminal install, you get a **one-time choice**:

1. **Open the app now** — FreeFlix runs in its own WezTerm window.
2. **Download the app** — the exact 3.0.1 installer for your system.
3. **Stay in this terminal** — the terminal UI keeps working exactly as
   before, and the prompt never comes back.

Nothing is forced. The installed application is recommended because it brings
WezTerm, the engine, the menu icon and — on Windows — ImageMagick and chafa,
with nothing else to install. If WezTerm is already present, opening the app is
immediate; if it is missing, option 2 points to the right download.

**Windows defaults to chafa** (Unicode-block posters, bundled) because
WezTerm's Windows sixel output is not reliable; sixel/iTerm2 remains available
as an explicit choice in the settings. Servers, SSH and Termux keep the
terminal automatically.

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
