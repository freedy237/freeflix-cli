FreeFlix — how to launch
========================

Normal use: click the "FreeFlix" entry in your applications menu (or the
FreeFlix icon). It opens its own window — the WezTerm terminal that ships
INSIDE FreeFlix — with the app inside: no shell prompt, sharp sixel posters,
Nerd icons, GPU rendering.

From a terminal:  freeflix --app

You do not need to install or configure a terminal: FreeFlix brings its own.

Requirements on a bare machine
------------------------------
The package bundles Python, every Python dependency AND its own terminal
(WezTerm): neither python nor pip/uv is needed, and no other terminal has to be
installed. It does need a few system tools, which the package manager installs
with it (mpv, ffmpeg, yt-dlp).

Optional tools (aria2 for faster downloads, ImageMagick/chafa for posters) are
offered on the first launch, never installed silently.

First launch
------------
FreeFlix checks its dependencies (mpv, ffmpeg, yt-dlp, aria2, ImageMagick,
chafa, Nerd Font) and offers to install what is missing through your package
manager. Nothing is installed silently. If a required tool cannot be installed,
FreeFlix shows a dialog with the exact install command instead of failing. It then writes its own mpv config
(ModernZ controls, thumbnails, icon font) inside ~/.config/freeflix/mpv — your
~/.config/mpv is never touched.

Windows (one installer .exe)
----------------------------
Download the single freeflix-<version>-windows-<arch>-setup.exe and run it.
It installs FreeFlix for the current user in %LOCALAPPDATA%\FreeFlix, creates a
Start-menu (and optional desktop) FreeFlix icon, and starts the app. WezTerm,
the FreeFlix engine AND ImageMagick (the sixel poster encoder) are inside that
installer: nothing else to download, no winget, no terminal setup.

The installer is NOT code-signed (a certificate costs money), so Windows may
show "Windows protected your PC" the first time:
    More info  ->  Run anyway
That warning appears only once. Verify the download with the .sha256 file
published next to it.

macOS (.dmg, ad-hoc signed)
---------------------------
Open the .dmg and drag FreeFlix into Applications. WezTerm is inside the app.
macOS may refuse the first open:
    right-click the app  ->  Open  ->  Open
or: System Settings -> Privacy & Security -> "Open Anyway".
Full notarization would require a paid Apple Developer account.

Uninstall
---------
rpm : sudo dnf remove freeflix
deb : sudo apt remove freeflix
AppImage : delete the file
Windows : Settings -> Apps -> FreeFlix -> Uninstall (or the Start-menu entry)
macOS : move FreeFlix.app to the Trash

Icons
-----
packaging/icons/ holds one master (freeflix-1024.png) plus every generated size,
the Windows multi-resolution freeflix.ico and the macOS freeflix.icns. They are
regenerated from the master with:

    for s in 16 22 24 32 48 64 128 256 512; do
      magick freeflix-1024.png -filter Lanczos -resize ${s}x${s} -strip freeflix-${s}.png
    done
