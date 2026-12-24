#!/usr/bin/env python3
"""Write the page that SideStore and AltStore read to offer the updates.

Usage: write-source.py VERSION SIZE_IN_BYTES YYYY-MM-DD "What is new"
Run it once the .ipa of that version is published, then commit source.json.
"""

import json
import sys
from pathlib import Path

REPOSITORY = "https://github.com/freedy237/freeflix-cli"
RAW = "https://raw.githubusercontent.com/freedy237/freeflix-cli/main"
TARGET = Path(__file__).with_name("source.json")


def source(version: str, size: int, date: str, news: str) -> dict:
    icon = f"{RAW}/packaging/icons/freeflix-1024.png"
    return {
        "name": "FreeFlix CLI App",
        "identifier": "app.freeflix.source",
        "website": REPOSITORY,
        "iconURL": icon,
        "tintColor": "#E5B25D",
        "apps": [{
            "name": "FreeFlix CLI App",
            "bundleIdentifier": "app.freeflix.freeflixApp",
            "developerName": "freedy237",
            "subtitle": "Films, séries et animes",
            "localizedDescription": "Films, séries et animes, à regarder ou à télécharger.",
            "iconURL": icon,
            "tintColor": "#E5B25D",
            "versions": [{
                "version": version,
                "date": date,
                "size": size,
                "localizedDescription": news,
                "downloadURL": f"{REPOSITORY}/releases/download/app-v{version}/"
                               f"freeflix-app-{version}-ios.ipa",
                "minOSVersion": "15.0",
            }],
            "appPermissions": {
                "entitlements": [],
                "privacy": {
                    "NSLocalNetworkUsageDescription":
                        "FreeFlix CLI App cherche les télévisions du réseau.",
                },
            },
        }],
        "news": [],
    }


if __name__ == "__main__":
    if len(sys.argv) != 5:
        sys.exit(__doc__)
    version, size, date, news = sys.argv[1:]
    text = json.dumps(source(version, int(size), date, news), ensure_ascii=False, indent=2)
    TARGET.write_text(text + "\n", encoding="utf-8")
    print(f"written: {TARGET}")
