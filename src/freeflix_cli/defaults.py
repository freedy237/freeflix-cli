# Default configurations acting as fallback
# These values are used if remote configuration cannot be loaded

DEFAULT_PLAYERS = {
    "wishonly": {
        "type": "default",
        "referrer": "full",
        "alt-used": True,
        "sec_headers": "Sec-Fetch-Dest:empty;Sec-Fetch-Mode:cors;Sec-Fetch-Site:cross-site;Content-Cache: no-cache",
        "mode": "proxy",
    },
    "hgbazooka": {"type": "default"},
    "hailindihg": {"type": "default"},
    "gradehgplus": {"type": "default"},
    "taylorplayer": {"type": "default"},
    "vidmoly": {"type": "vidmoly"},
    "tipfly": {"type": "default"},
    "ups2up": {"type": "default"},
    "ico3c": {"type": "default"},
    "fsvid": {"type": "fsvid", "referrer": "https://fsvid.lol"},
    "darkibox": {"type": "default"},
    "minochinos": {"type": "default"},
    "movearnpre": {
        "type": "default",
        "referrer": "full",
        "alt-used": False,
        "sec_headers": "Sec-Fetch-Dest:empty;Sec-Fetch-Mode:cors;Sec-Fetch-Site:same-origin",
    },
    "smoothpre": {
        "type": "default",
        "referrer": "full",
        "alt-used": True,
        "sec_headers": "Sec-Fetch-Dest:empty;Sec-Fetch-Mode:cors;Sec-Fetch-Site:cross-site;Content-Cache: no-cache",
        "mode": "proxy",
    },
    "vidhideplus": {"type": "default"},
    "dinisglows": {
        "type": "default",
        "referrer": "full",
        "alt-used": True,
        "sec_headers": "Sec-Fetch-Dest:empty;Sec-Fetch-Mode:cors;Sec-Fetch-Site:same-origin",
    },
    "mivalyo": {"type": "default"},
    # lplaygo.com : French-Manga's "luluvid" mirror (packed JWPlayer setup,
    # like the other rotating luluvid/luluvdo domains).
    "lplaygo": {"type": "default"},
    "dingtezuni": {"type": "default"},
    "bingezove": {"type": "default"},
    "vidzy": {"type": "fsvid", "referrer": "https://vidzy.org"},
    # luluvid (french-manga). Rotating domain ; packed-JS like the
    # default extractor. May be unreachable when its domain rotates —
    # users fall back to vidzy in that case.
    "vidhsareup": {"type": "default"},
    "luluvid": {"type": "default"},
    "ok.ru": {"type": "default"},
    "videzz": {
        "type": "vidoza",
        "mode": "proxy",
        "no-header": True,
        "ext": "mp4",
    },
    "vidoza": {
        "type": "vidoza",
        "mode": "proxy",
        "no-header": True,
        "ext": "mp4",
    },
    "sendvid": {"type": "sendvid", "mode": "proxy", "ext": "mp4"},
    "sibnet": {
        "type": "sibnet",
        "mode": "proxy",
        "ext": "mp4",
        "referrer": "full",
        "no-header": True,
    },
    "uqload": {
        "type": "uqload",
        # uqload now serves a signed fsvid-family HLS (…/.urlset/master.m3u8)
        # that needs the embed's Origin (like the browser sends) — not the old
        # mp4. is-hls detection forces the /stream endpoint regardless of `ext`.
        "origin": True,
        "sec_headers": "Sec-Fetch-Dest:empty;Sec-Fetch-Mode:cors;Sec-Fetch-Site:same-site",
        "ext": "mp4",
    },
    # Byse Frontend family (2026): the old AES/JSON filemoon payload is
    # gone — the shell loads a React bundle and the stream comes from
    # /api/videos/<code>/embed/playback. "byse" = JSON probe + placeholder
    # detection (removed files answer HTTP 200 with "video record missing").
    "filemoon": {
        "type": "byse",
        "referrer": "https://filemoon.sx",
        "no-header": True,
    },
    "bysebuho": {
        "type": "byse",
        "referrer": "https://bysebuho.com",
        "no-header": True,
    },
    "bysekoze": {
        "type": "byse",
        "referrer": "https://bysekoze.com",
        "no-header": True,
    },
    "bysewihe": {
        "type": "byse",
        "referrer": "https://bysewihe.com",
        "no-header": True,
    },
    "kakaflix": {"type": "kakaflix"},
    # api.moviez.ac (French-Stream "mov"): a ticket in the page is exchanged
    # for the stream; the pieces want the embed's Referer and Origin.
    "moviez": {"type": "moviez", "origin": True},
    # vidara.to (French-Stream "filmoon"): its API gives the stream.
    "vidara": {"type": "vidara", "origin": True},
    # ansembed.net — Anime-Sama's own embed (JWPlayer). The real stream is a
    # plain vmpx.online HLS (fsvid family, NOT Akamai), served only with the
    # embed's Origin+Referer. This is the player that actually works for recent
    # episodes (One Piece, Mushoku Tensei…) where embed4me now hits Akamai.
    "ansembed": {
        "type": "default",
        "referrer": "https://ansembed.net",
        "origin": True,
    },
    "embed4me": {
        "type": "embed4me",
        # embed4me now streams from external CDNs (e.g. TikTok) that hotlink-
        # check the browser's Origin + Sec-Fetch headers ; without them the CDN
        # 403s even with a valid Referer. Mirror the browser player's request.
        "origin": True,
        "sec_headers": "Sec-Fetch-Dest:empty;Sec-Fetch-Mode:cors;Sec-Fetch-Site:cross-site",
    },
    "coflix.upn": {"type": "embed4me"},
    "veev": {"type": "veev", "ext": "mp4"},
    "xtremestream": {"type": "xtremestream"},
    # french-stream's kokoflix.lol proxy : *_go.php?id=… 302-redirects to the
    # real mirror (playmogo/dood, luluvdo/voe, …) which is then dispatched
    # on its final host.
    "kokoflix": {"type": "kokoflix"},
    # DoodStream mirrors (playmogo.com…) : /e/ page + pass_md5 AJAX token.
    # `referrer` names the REAL player host so a kokoflix proxy link
    # (*_go.php?id=…) asks pass_md5 on the mirror, not on the proxy.
    "playmogo": {"type": "dood", "ext": "mp4", "referrer": "https://playmogo.com"},
    "dood": {"type": "dood", "ext": "mp4", "referrer": "https://dood.li"},
    "doodstream": {"type": "dood", "ext": "mp4", "referrer": "https://dood.li"},
    # Voe mirrors (luluvdo.com, lulust.com…) : word-substitution packed
    # JWPlayer setup. French-Anime's "luluvid" player rotates between them.
    "luluvdo": {"type": "voe"},
    "lulust": {"type": "voe"},
    # voe.sx : same Voe software on its own domain (served by Coflix).
    "voe": {"type": "voe"},
    # lulustream.com : alias that now 302-redirects lulustream.com -> lplaygo
    # -> luplaylu.com (same Voe software). luluvdo.com no longer resolves.
    "lulustream": {"type": "voe"},
    "luplaylu": {"type": "voe"},
    # Anime-Sama serves the SAME Voe player under a rotating set of random
    # domains (…/e/<id>). Each host 302s through one or two more throwaway
    # hostnames before landing on the page that carries the stream, so they
    # must be recognised by hostname or the whole row is hidden as
    # "unsupported" even though the episode plays. Confirmed working
    # 2026-11: claireguessthousand, derricknationtop, jeremyparticipant…,
    # megankiddifference, teresapoliticallearn, shannoncoldalready,
    # susanexpectcare. Add new ones here as they rotate in.
    "claireguessthousand": {"type": "voe"},
    "derricknationtop": {"type": "voe"},
    "jeremyparticipantanything": {"type": "voe"},
    "megankiddifference": {"type": "voe"},
    "teresapoliticallearn": {"type": "voe"},
    "shannoncoldalready": {"type": "voe"},
    "susanexpectcare": {"type": "voe"},
    # d0000d.com / d000d.com : DoodStream mirrors (redirect to playmogo.com).
    "d0000d": {"type": "dood", "ext": "mp4"},
    "d000d": {"type": "dood", "ext": "mp4"},
    # do0od.com : DoodStream mirror too (302 → playmogo.com). Its zero (0)
    # made the substring matcher miss it, so the host was hidden even when
    # the file was alive.
    "do0od": {"type": "dood", "ext": "mp4", "referrer": "https://playmogo.com"},

}

DEFAULT_NEW_URL = {
    "lulustream": "luplaylu",
    "luluvdo": "luplaylu",
    "vidoza.net": "videzz.net",
    "oneupload.to": "oneupload.net",
    "uqload.cx": "uqload.is",
    # Dinisglows Player
    "mivalyo": "dinisglows",
    "vidhideplus": "dinisglows",
    "dingtezuni": "dinisglows",
    # Vidmoly Player — live domain is .net ; .to is parked, .biz/.me are 404.
    "vidmoly.to": "vidmoly.net",
    "vidmoly.biz": "vidmoly.net",
    "vidmoly.me": "vidmoly.net",
}

DEFAULT_KAKAFLIX_PLAYERS = {
    "moon2": "ico3c",
    "viper": "ico3c",
}

DEFAULT_SOURCE_PORTAL = {
    # 2026-12: the site rotated to fs26.lol (the .one/.net mirrors now
    # redirect there and answer the anti-robot challenge).
    "french-stream": "https://fs26.lol",
    "french-manga": "https://w16.french-manga.net",
    # 2026-12-14: official domain; animes-sama.fr is an impostor (see the
    # site's own status page at anime-sama.pw).
    "anime-sama": "https://anime-sama.tv",
    "coflix": "https://coflix.cymru",

    "sudatchi": "https://sudatchi.com",
    "animetsu": "https://animetsu.live",
    "animetsu-api": "https://b.animetsu.live",
    "animetsu-proxy": "https://ani.metsu.site/proxy",
    "allanime-api": "https://api.allanime.day/api",
    "allanime-referer": "https://allmanga.to",
    "allanime-base": "https://allanime.day",
    "anizone": "https://anizone.to",
    "hianime": "https://hianime.at",
    "papystreaming": "https://papystreaming.group",
    "yts": "https://yts.lt",
    "videasy": "https://api.videasy.net",
    "videasy-referer": "https://cineby.gd",
    "vidlink": "https://vidlink.pro",
    "hexa": "https://themoviedb.hexa.su",
    "hexa-referer": "https://hexa.su",
    "multi-decrypt": "https://enc-dec.app/api",
    "mapple": "https://mapple.uk",
    "xpass": "https://play.xpass.top",
}
