FreeFlix — how to launch
========================

Normal use: click the "FreeFlix" entry in your applications menu (or the
FreeFlix icon). It opens its own window (WezTerm / Konsole / foot / kitty) with
the app inside: no shell prompt, sharp sixel posters, Nerd icons.

From a terminal:  freeflix --app

Requirements on a bare machine
------------------------------
The package bundles Python and every Python dependency: neither python nor
pip/uv is needed. It does need a few system tools, which the package manager
installs with it (mpv, ffmpeg, yt-dlp) and a terminal to draw its window:
Konsole or WezTerm are recommended (real sixel posters). If no terminal is
found, FreeFlix shows a dialog explaining the exact install command.

Optional tools (aria2 for faster downloads, ImageMagick/chafa for posters) are
offered on the first launch, never installed silently.

First launch
------------
FreeFlix checks its dependencies (mpv, ffmpeg, yt-dlp, aria2, ImageMagick,
chafa, Nerd Font) and offers to install what is missing through your package
manager. Nothing is installed silently. It then writes its own mpv config
(ModernZ controls, thumbnails, icon font) inside ~/.config/freeflix/mpv — your
~/.config/mpv is never touched.

Windows (unsigned .exe)
-----------------------
The .exe is NOT code-signed (a certificate costs money), so Windows may show
"Windows protected your PC" the first time:
    More info  ->  Run anyway
That warning appears only once. Verify the download with the .sha256 file
published next to it.

macOS (.dmg, ad-hoc signed)
---------------------------
macOS may refuse the first open:
    right-click the app  ->  Open  ->  Open
or: System Settings -> Privacy & Security -> "Open Anyway".
Full notarization would require a paid Apple Developer account.

Uninstall
---------
rpm : sudo dnf remove freeflix
deb : sudo apt remove freeflix
AppImage : delete the file
Windows : delete freeflix.exe

Icons
-----
packaging/icons/ holds one master (freeflix-1024.png) plus every generated size,
the Windows multi-resolution freeflix.ico and the macOS freeflix.icns. They are
regenerated from the master with:

    for s in 16 22 24 32 48 64 128 256 512; do
      magick freeflix-1024.png -filter Lanczos -resize ${s}x${s} -strip freeflix-${s}.png
    done
