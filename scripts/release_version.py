#!/usr/bin/env python3
"""Change or check the release version in every file of the project.

Usage:
    python3 scripts/release_version.py bump 3.4.0
    python3 scripts/release_version.py bump patch
    python3 scripts/release_version.py check

The version in pyproject.toml is the source of truth. bump updates the
terminal, Flutter (Android/iOS/macOS/Windows/Linux), documentation, installer
and lock files together and increments the Flutter build number.
"""

import re
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
SEMVER = re.compile(r"^\d+\.\d+\.\d+(?:-[0-9A-Za-z.-]+)?$")
DOC_FILES = (
    "README.md",
    "apps/freeflix_app/README.md",
    "docs/index.html",
    "docs/RELEASE.md",
)


def read(rel):
    return (ROOT / rel).read_text(encoding="utf-8")


def write(rel, text):
    (ROOT / rel).write_text(text, encoding="utf-8")


def change_once(text, pattern, replacement, rel, what):
    changed, count = re.subn(pattern, replacement, text, count=1, flags=re.M)
    if count != 1:
        raise SystemExit("{}: {} introuvable".format(rel, what))
    return changed


def current_version():
    match = re.search(r'^version = "([^"]+)"', read("pyproject.toml"), re.M)
    if not match:
        raise SystemExit("pyproject.toml: version introuvable")
    return match.group(1)


def pubspec_version():
    match = re.search(r"^version: ([^+\s]+)\+(\d+)\s*$", read("apps/freeflix_app/pubspec.yaml"), re.M)
    if not match:
        raise SystemExit("apps/freeflix_app/pubspec.yaml: version build introuvable")
    return match.group(1), int(match.group(2))


def target_version(spec, current):
    if spec in ("major", "minor", "patch"):
        parts = current.split("-", 1)[0].split(".")
        numbers = [int(part) for part in parts]
        if spec == "major":
            numbers = [numbers[0] + 1, 0, 0]
        elif spec == "minor":
            numbers = [numbers[0], numbers[1] + 1, 0]
        else:
            numbers = [numbers[0], numbers[1], numbers[2] + 1]
        return ".".join(str(part) for part in numbers)
    if not SEMVER.match(spec):
        raise SystemExit("version invalide: {!r}".format(spec))
    return spec


def bump(spec):
    old = current_version()
    new = target_version(spec, old)
    if new == old:
        raise SystemExit("la nouvelle version est identique à l'actuelle")
    current_pubspec, old_build = pubspec_version()
    if current_pubspec != old:
        raise SystemExit(
            "pubspec.yaml ({}) et pyproject.toml ({}) ne correspondent déjà pas".format(
                current_pubspec, old
            )
        )
    new_build = old_build + 1
    pending = {}

    pending["pyproject.toml"] = change_once(
        read("pyproject.toml"),
        r'^version = "[^"]+"',
        'version = "{}"'.format(new),
        "pyproject.toml",
        "version",
    )
    pending["uv.lock"] = change_once(
        read("uv.lock"),
        r'(\[\[package\]\]\nname = "freeflix-cli"\nversion = ")[^"]+(")',
        r"\g<1>{}\g<2>".format(new),
        "uv.lock",
        "entrée freeflix-cli",
    )
    pending["apps/freeflix_app/pubspec.yaml"] = change_once(
        read("apps/freeflix_app/pubspec.yaml"),
        r"^version: [^\n]+$",
        "version: {}+{}".format(new, new_build),
        "apps/freeflix_app/pubspec.yaml",
        "version",
    )
    pending["apps/freeflix_app/lib/core/demo.dart"] = change_once(
        read("apps/freeflix_app/lib/core/demo.dart"),
        r"(const appVersionLabel = ')[^']+(')",
        r"\g<1>{}\g<2>".format(new),
        "apps/freeflix_app/lib/core/demo.dart",
        "appVersionLabel",
    )
    pending["scripts/install.py"] = change_once(
        read("scripts/install.py"),
        r'^VERSION = "[^"]+"',
        'VERSION = "{}"'.format(new),
        "scripts/install.py",
        "VERSION",
    )
    terminal = read("src/freeflix_cli/app_terminal.py")
    marker = "def _app_version()"
    if marker not in terminal:
        raise SystemExit("src/freeflix_cli/app_terminal.py: _app_version introuvable")
    before, after = terminal.split(marker, 1)
    after, count = re.subn(
        r'return "[^"]+"',
        'return "{}"'.format(new),
        after,
        count=1,
    )
    if count != 1:
        raise SystemExit("src/freeflix_cli/app_terminal.py: version de secours introuvable")
    pending["src/freeflix_cli/app_terminal.py"] = before + marker + after
    pending["src/freeflix_cli/install_health.py"] = change_once(
        read("src/freeflix_cli/install_health.py"),
        r'^CODE_VERSION = "[^"]+"',
        'CODE_VERSION = "{}"'.format(new),
        "src/freeflix_cli/install_health.py",
        "CODE_VERSION",
    )
    for rel in DOC_FILES:
        text = read(rel)
        if old not in text:
            raise SystemExit("{}: version {} introuvable".format(rel, old))
        pending[rel] = text.replace(old, new)

    changelog = read("CHANGELOG.md")
    if not re.search(r"^## {}\b".format(re.escape(new)), changelog, re.M):
        heading = "# Changelog\n\n"
        if not changelog.startswith(heading):
            raise SystemExit("CHANGELOG.md: en-tête inattendu")
        changelog = heading + "## {}\n\n- À compléter avant publication.\n\n".format(new) + changelog[len(heading):]
        pending["CHANGELOG.md"] = changelog

    for rel, text in pending.items():
        write(rel, text)
    print("version {} -> {} (build {})".format(old, new, new_build))
    print("fichiers mis à jour: {}".format(", ".join(sorted(pending))))
    problems = check(quiet=True)
    if problems:
        for problem in problems:
            print("ERREUR: {}".format(problem), file=sys.stderr)
        return 1
    print("version cohérente partout")
    return 0


def check(quiet=False):
    problems = []
    version = current_version()
    if not SEMVER.match(version):
        problems.append("pyproject.toml: version invalide {}".format(version))

    def expect(rel, found, what, pattern=None):
        if found != version:
            problems.append("{}: {} = {!r}, attendu {!r}".format(rel, what, found, version))

    try:
        pubspec, build = pubspec_version()
        expect("apps/freeflix_app/pubspec.yaml", pubspec, "version")
        if build <= 0:
            problems.append("apps/freeflix_app/pubspec.yaml: build invalide {}".format(build))
    except SystemExit as error:
        problems.append(str(error))

    demo = re.search(r"const appVersionLabel = '([^']+)'", read("apps/freeflix_app/lib/core/demo.dart"))
    expect("apps/freeflix_app/lib/core/demo.dart", demo.group(1) if demo else None, "appVersionLabel")
    install = re.search(r'^VERSION = "([^"]+)"', read("scripts/install.py"), re.M)
    expect("scripts/install.py", install.group(1) if install else None, "VERSION")
    health = re.search(r'^CODE_VERSION = "([^"]+)"', read("src/freeflix_cli/install_health.py"), re.M)
    expect("src/freeflix_cli/install_health.py", health.group(1) if health else None, "CODE_VERSION")
    lock = re.search(
        r'\[\[package\]\]\nname = "freeflix-cli"\nversion = "([^"]+)"',
        read("uv.lock"),
    )
    expect("uv.lock", lock.group(1) if lock else None, "version freeflix-cli")
    terminal = read("src/freeflix_cli/app_terminal.py")
    marker = "def _app_version()"
    fallback = re.search(r'return "([^"]+)"', terminal.split(marker, 1)[1]) if marker in terminal else None
    expect("src/freeflix_cli/app_terminal.py", fallback.group(1) if fallback else None, "version de secours")

    for rel in DOC_FILES:
        text = read(rel)
        versions = set(re.findall(r"\b\d+\.\d+\.\d+\b", text))
        if versions != {version}:
            problems.append("{}: versions trouvées {}, attendu {}".format(rel, sorted(versions), version))

    changelog = read("CHANGELOG.md")
    if not re.search(r"^## {}\b".format(re.escape(version)), changelog, re.M):
        problems.append("CHANGELOG.md: section ## {} manquante".format(version))

    gradle = read("apps/freeflix_app/android/app/build.gradle.kts")
    if "versionName = flutter.versionName" not in gradle or "versionCode = flutter.versionCode" not in gradle:
        problems.append("Android build.gradle.kts: la version doit venir de pubspec.yaml")
    for rel in ("apps/freeflix_app/ios/Runner/Info.plist", "apps/freeflix_app/macos/Runner/Info.plist"):
        plist = read(rel)
        if "$(FLUTTER_BUILD_NAME)" not in plist or "$(FLUTTER_BUILD_NUMBER)" not in plist:
            problems.append("{}: la version doit venir de Flutter".format(rel))

    if not quiet:
        if problems:
            for problem in problems:
                print("ERREUR: {}".format(problem), file=sys.stderr)
        else:
            print("version {} cohérente partout (build {})".format(version, pubspec_version()[1]))
    return problems


def main(argv):
    if len(argv) == 2 and argv[1] == "check":
        return 1 if check() else 0
    if len(argv) == 3 and argv[1] == "bump":
        return bump(argv[2])
    print(__doc__.strip(), file=sys.stderr)
    return 2


if __name__ == "__main__":
    raise SystemExit(main(sys.argv))
