import 'dart:convert';

import '../src/rust/api/live_tv.dart';

/// The shelves of a television shop. The service sorts its channels under more
/// than a hundred names, half of them countries or mistakes.
enum ChannelTheme {
  sport('Sport'),
  news('Info'),
  cinema('Films et séries'),
  kids('Enfants'),
  music('Musique'),
  knowledge('Découverte'),
  faith('Religion'),
  general('Généralistes');

  const ChannelTheme(this.label);

  /// To translate.
  final String label;
}

const _words = {
  ChannelTheme.sport: [
    'sport', 'football', 'foot ', 'futbol', 'futebol', 'soccer', 'laliga', //
    'liga', 'uefa', 'espn', 'dazn', 'eurosport', 'nba', 'nfl', 'ufc', 'wwe',
    'golf', 'tennis', 'racing', 'equipe', 'deport', 'esport', 'cricket',
    'auto', 'moto',
  ],
  ChannelTheme.kids: [
    'kids', 'kid ', 'junior', 'cartoon', 'nick', 'disney', 'boomerang', //
    'gulli', 'baby', 'toon', 'tiji', 'piwi', 'animation', 'enfant', 'anime',
  ],
  ChannelTheme.news: [
    'news',
    'info',
    'cnn',
    'bbc world',
    'al jazeera',
    'euronews',
    'france 24', //
    'bfm', 'lci', 'cnews', 'noticias', 'haber', 'legislative', 'weather',
    'business', 'bloomberg', 'cnbc', 'africanews', 'dw ',
  ],
  ChannelTheme.music: [
    'music', 'mtv', 'trace', 'hits', 'musica', 'musique', 'radio', 'mezzo', //
  ],
  ChannelTheme.faith: [
    'relig', 'islam', 'quran', 'church', 'gospel', 'kto', 'ewtn', 'god ', //
    'bible', 'peace tv', 'makkah',
  ],
  ChannelTheme.knowledge: [
    'document', 'discovery', 'nat geo', 'national geo', 'history', 'science', //
    'planet', 'ushuaia', 'animal', 'culture', 'education', 'arte', 'travel',
    'outdoor', 'wild', 'histoire', 'cooking', 'lifestyle', 'decouverte',
  ],
  ChannelTheme.cinema: [
    'movie', 'cinema', 'cine ', 'cine+', 'film', 'series', 'serie', 'hbo', //
    'box office', 'boxoffice', 'ocs', 'action', 'comedy', 'drama', 'rakuten',
    'premier', 'star', 'classic',
  ],
};

ChannelTheme themeOf(LiveTvChannel channel) {
  // The name of the channel says more than the shelf it was put on.
  for (final text in [channel.name, '${channel.category} ${channel.network}']) {
    final words = ' ${text.toLowerCase()} ';
    for (final MapEntry(key: theme, value: known) in _words.entries) {
      if (known.any((word) => words.contains(' $word'))) return theme;
    }
  }
  return ChannelTheme.general;
}

const _countries = {
  'fr': ('France', 'France'),
  'cm': ('Cameroun', 'Cameroon'),
  'be': ('Belgique', 'Belgium'),
  'ch': ('Suisse', 'Switzerland'),
  'ca': ('Canada', 'Canada'),
  'ci': ('Côte d’Ivoire', 'Ivory Coast'),
  'sn': ('Sénégal', 'Senegal'),
  'cd': ('RD Congo', 'DR Congo'),
  'cg': ('Congo', 'Congo'),
  'ga': ('Gabon', 'Gabon'),
  'ml': ('Mali', 'Mali'),
  'bf': ('Burkina Faso', 'Burkina Faso'),
  'bj': ('Bénin', 'Benin'),
  'tg': ('Togo', 'Togo'),
  'gn': ('Guinée', 'Guinea'),
  'ht': ('Haïti', 'Haiti'),
  'lu': ('Luxembourg', 'Luxembourg'),
  'ma': ('Maroc', 'Morocco'),
  'dz': ('Algérie', 'Algeria'),
  'tn': ('Tunisie', 'Tunisia'),
  'us': ('États-Unis', 'United States'),
  'uk': ('Royaume-Uni', 'United Kingdom'),
  'gb': ('Royaume-Uni', 'United Kingdom'),
  'ie': ('Irlande', 'Ireland'),
  'au': ('Australie', 'Australia'),
  'nz': ('Nouvelle-Zélande', 'New Zealand'),
  'ng': ('Nigeria', 'Nigeria'),
  'gh': ('Ghana', 'Ghana'),
  'za': ('Afrique du Sud', 'South Africa'),
  'ke': ('Kenya', 'Kenya'),
  'in': ('Inde', 'India'),
  'pk': ('Pakistan', 'Pakistan'),
  'bd': ('Bangladesh', 'Bangladesh'),
  'es': ('Espagne', 'Spain'),
  'it': ('Italie', 'Italy'),
  'de': ('Allemagne', 'Germany'),
  'at': ('Autriche', 'Austria'),
  'pt': ('Portugal', 'Portugal'),
  'br': ('Brésil', 'Brazil'),
  'ar': ('Argentine', 'Argentina'),
  'pe': ('Pérou', 'Peru'),
  'mx': ('Mexique', 'Mexico'),
  'co': ('Colombie', 'Colombia'),
  'cl': ('Chili', 'Chile'),
  'ec': ('Équateur', 'Ecuador'),
  'do': ('République dominicaine', 'Dominican Republic'),
  'tr': ('Turquie', 'Turkey'),
  'pl': ('Pologne', 'Poland'),
  'ro': ('Roumanie', 'Romania'),
  'bg': ('Bulgarie', 'Bulgaria'),
  'gr': ('Grèce', 'Greece'),
  'cz': ('Tchéquie', 'Czechia'),
  'hu': ('Hongrie', 'Hungary'),
  'rs': ('Serbie', 'Serbia'),
  'hr': ('Croatie', 'Croatia'),
  'al': ('Albanie', 'Albania'),
  'nl': ('Pays-Bas', 'Netherlands'),
  'se': ('Suède', 'Sweden'),
  'no': ('Norvège', 'Norway'),
  'dk': ('Danemark', 'Denmark'),
  'ru': ('Russie', 'Russia'),
  'ua': ('Ukraine', 'Ukraine'),
  'eg': ('Égypte', 'Egypt'),
  'sa': ('Arabie saoudite', 'Saudi Arabia'),
  'ae': ('Émirats arabes unis', 'United Arab Emirates'),
  'qa': ('Qatar', 'Qatar'),
  'iq': ('Irak', 'Iraq'),
  'ir': ('Iran', 'Iran'),
  'jo': ('Jordanie', 'Jordan'),
  'lb': ('Liban', 'Lebanon'),
  'ps': ('Palestine', 'Palestine'),
  'il': ('Israël', 'Israel'),
  'cn': ('Chine', 'China'),
  'kr': ('Corée du Sud', 'South Korea'),
  'jp': ('Japon', 'Japan'),
  'id': ('Indonésie', 'Indonesia'),
  'my': ('Malaisie', 'Malaysia'),
  'sg': ('Singapour', 'Singapore'),
  'th': ('Thaïlande', 'Thailand'),
  'vn': ('Viêt Nam', 'Vietnam'),
  'ph': ('Philippines', 'Philippines'),
  'aw': ('Aruba', 'Aruba'),
  'af': ('Afghanistan', 'Afghanistan'),
  'ao': ('Angola', 'Angola'),
  'ai': ('Anguilla', 'Anguilla'),
  'ax': ('Îles Åland', 'Åland Islands'),
  'ad': ('Andorre', 'Andorra'),
  'am': ('Arménie', 'Armenia'),
  'as': ('Samoa américaines', 'American Samoa'),
  'aq': ('Antarctique', 'Antarctica'),
  'tf': ('Terres australes françaises', 'French Southern Territories'),
  'ag': ('Antigua-et-Barbuda', 'Antigua and Barbuda'),
  'az': ('Azerbaïdjan', 'Azerbaijan'),
  'bi': ('Burundi', 'Burundi'),
  'bq': ('Pays-Bas caribéens', 'Caribbean Netherlands'),
  'bh': ('Bahreïn', 'Bahrain'),
  'bs': ('Bahamas', 'Bahamas'),
  'ba': ('Bosnie-Herzégovine', 'Bosnia and Herzegovina'),
  'bl': ('Saint-Barthélemy', 'Saint Barthélemy'),
  'by': ('Bélarus', 'Belarus'),
  'bz': ('Belize', 'Belize'),
  'bm': ('Bermudes', 'Bermuda'),
  'bo': ('Bolivie', 'Bolivia'),
  'bb': ('Barbade', 'Barbados'),
  'bn': ('Brunei', 'Brunei'),
  'bt': ('Bhoutan', 'Bhutan'),
  'bv': ('Île Bouvet', 'Bouvet Island'),
  'bw': ('Botswana', 'Botswana'),
  'cf': ('Centrafrique', 'Central African Republic'),
  'cc': ('Îles Cocos', 'Cocos Islands'),
  'ck': ('Îles Cook', 'Cook Islands'),
  'km': ('Comores', 'Comoros'),
  'cv': ('Cap-Vert', 'Cape Verde'),
  'cr': ('Costa Rica', 'Costa Rica'),
  'cu': ('Cuba', 'Cuba'),
  'cw': ('Curaçao', 'Curaçao'),
  'cx': ('Île Christmas', 'Christmas Island'),
  'ky': ('Îles Caïmans', 'Cayman Islands'),
  'cy': ('Chypre', 'Cyprus'),
  'dj': ('Djibouti', 'Djibouti'),
  'dm': ('Dominique', 'Dominica'),
  'er': ('Érythrée', 'Eritrea'),
  'eh': ('Sahara occidental', 'Western Sahara'),
  'ee': ('Estonie', 'Estonia'),
  'et': ('Éthiopie', 'Ethiopia'),
  'fi': ('Finlande', 'Finland'),
  'fj': ('Fidji', 'Fiji'),
  'fk': ('Îles Malouines', 'Falkland Islands'),
  'fo': ('Îles Féroé', 'Faroe Islands'),
  'fm': ('Micronésie', 'Micronesia'),
  'ge': ('Géorgie', 'Georgia'),
  'gg': ('Guernesey', 'Guernsey'),
  'gi': ('Gibraltar', 'Gibraltar'),
  'gp': ('Guadeloupe', 'Guadeloupe'),
  'gm': ('Gambie', 'Gambia'),
  'gw': ('Guinée-Bissau', 'Guinea-Bissau'),
  'gq': ('Guinée Équatoriale', 'Equatorial Guinea'),
  'gd': ('Grenade', 'Grenada'),
  'gl': ('Groënland', 'Greenland'),
  'gt': ('Guatemala', 'Guatemala'),
  'gf': ('Guyane française', 'French Guiana'),
  'gu': ('Guam', 'Guam'),
  'gy': ('Guyana', 'Guyana'),
  'hk': ('Hong Kong', 'Hong Kong'),
  'hm': ('Îles Heard-et-MacDonald', 'Heard Island and McDonald Islands'),
  'hn': ('Honduras', 'Honduras'),
  'im': ('Île de Man', 'Isle of Man'),
  'io': (
    'Territoire britannique de l’océan Indien',
    'British Indian Ocean Territory',
  ),
  'is': ('Islande', 'Iceland'),
  'jm': ('Jamaïque', 'Jamaica'),
  'je': ('Jersey', 'Jersey'),
  'kz': ('Kazakhstan', 'Kazakhstan'),
  'kg': ('Kirghizistan', 'Kyrgyzstan'),
  'kh': ('Cambodge', 'Cambodia'),
  'ki': ('Kiribati', 'Kiribati'),
  'kn': ('Saint-Christophe-et-Niévès', 'Saint Kitts and Nevis'),
  'kw': ('Koweït', 'Kuwait'),
  'la': ('Laos', 'Laos'),
  'lr': ('Libéria', 'Liberia'),
  'ly': ('Libye', 'Libya'),
  'lc': ('Sainte-Lucie', 'Saint Lucia'),
  'li': ('Liechtenstein', 'Liechtenstein'),
  'lk': ('Sri Lanka', 'Sri Lanka'),
  'ls': ('Lesotho', 'Lesotho'),
  'lt': ('Lituanie', 'Lithuania'),
  'lv': ('Lettonie', 'Latvia'),
  'mo': ('Macao', 'Macao'),
  'mf': ('Saint-Martin', 'Saint Martin'),
  'mc': ('Monaco', 'Monaco'),
  'md': ('Moldavie', 'Moldova'),
  'mg': ('Madagascar', 'Madagascar'),
  'mv': ('Maldives', 'Maldives'),
  'mh': ('Îles Marshall', 'Marshall Islands'),
  'mk': ('Macédoine du Nord', 'North Macedonia'),
  'mt': ('Malte', 'Malta'),
  'mm': ('Birmanie', 'Myanmar'),
  'me': ('Monténégro', 'Montenegro'),
  'mn': ('Mongolie', 'Mongolia'),
  'mp': ('Îles Mariannes du Nord', 'Northern Mariana Islands'),
  'mz': ('Mozambique', 'Mozambique'),
  'mr': ('Mauritanie', 'Mauritania'),
  'ms': ('Montserrat', 'Montserrat'),
  'mq': ('Martinique', 'Martinique'),
  'mu': ('Maurice', 'Mauritius'),
  'mw': ('Malawi', 'Malawi'),
  'yt': ('Mayotte', 'Mayotte'),
  'na': ('Namibie', 'Namibia'),
  'nc': ('Nouvelle-Calédonie', 'New Caledonia'),
  'ne': ('Niger', 'Niger'),
  'nf': ('Île Norfolk', 'Norfolk Island'),
  'ni': ('Nicaragua', 'Nicaragua'),
  'nu': ('Nioue', 'Niue'),
  'np': ('Népal', 'Nepal'),
  'nr': ('Nauru', 'Nauru'),
  'om': ('Oman', 'Oman'),
  'pa': ('Panama', 'Panama'),
  'pn': ('Îles Pitcairn', 'Pitcairn'),
  'pw': ('Palaos', 'Palau'),
  'pg': ('Papouasie-Nouvelle-Guinée', 'Papua New Guinea'),
  'pr': ('Porto Rico', 'Puerto Rico'),
  'kp': ('Corée du Nord', 'North Korea'),
  'py': ('Paraguay', 'Paraguay'),
  'pf': ('Polynésie française', 'French Polynesia'),
  're': ('La Réunion', 'Réunion'),
  'rw': ('Rwanda', 'Rwanda'),
  'sd': ('Soudan', 'Sudan'),
  'gs': (
    'Géorgie du Sud et les îles Sandwich du Sud',
    'South Georgia and the South Sandwich Islands',
  ),
  'sh': ('Sainte-Hélène', 'Saint Helena'),
  'sj': ('Svalbard et île Jan Mayen', 'Svalbard and Jan Mayen'),
  'sb': ('Îles Salomon', 'Solomon Islands'),
  'sl': ('Sierra Leone', 'Sierra Leone'),
  'sv': ('Salvador', 'El Salvador'),
  'sm': ('Saint-Marin', 'San Marino'),
  'so': ('Somalie', 'Somalia'),
  'pm': ('Saint-Pierre-et-Miquelon', 'Saint Pierre and Miquelon'),
  'ss': ('Soudan du Sud', 'South Sudan'),
  'st': ('Sao Tomé-et-Principe', 'Sao Tome and Principe'),
  'sr': ('Surinam', 'Suriname'),
  'sk': ('Slovaquie', 'Slovakia'),
  'si': ('Slovénie', 'Slovenia'),
  'sz': ('Eswatini', 'Eswatini'),
  'sx': ('Sint Maarten', 'Sint Maarten'),
  'sc': ('Seychelles', 'Seychelles'),
  'sy': ('Syrie', 'Syria'),
  'tc': ('Îles Turques-et-Caïques', 'Turks and Caicos Islands'),
  'td': ('Tchad', 'Chad'),
  'tj': ('Tadjikistan', 'Tajikistan'),
  'tk': ('Tokelau', 'Tokelau'),
  'tm': ('Turkménistan', 'Turkmenistan'),
  'tl': ('Timor oriental', 'Timor-Leste'),
  'to': ('Tonga', 'Tonga'),
  'tt': ('Trinité-et-Tobago', 'Trinidad and Tobago'),
  'tv': ('Tuvalu', 'Tuvalu'),
  'tw': ('Taïwan', 'Taiwan'),
  'tz': ('Tanzanie', 'Tanzania'),
  'ug': ('Ouganda', 'Uganda'),
  'um': (
    'Îles mineures éloignées des États-Unis',
    'United States Minor Outlying Islands',
  ),
  'uy': ('Uruguay', 'Uruguay'),
  'uz': ('Ouzbékistan', 'Uzbekistan'),
  'va': ('Vatican', 'Vatican'),
  'vc': ('Saint-Vincent-et-les-Grenadines', 'Saint Vincent and the Grenadines'),
  've': ('Venezuela', 'Venezuela'),
  'vg': ('Îles Vierges britanniques', 'British Virgin Islands'),
  'vi': ('Îles Vierges américaines', 'US Virgin Islands'),
  'vu': ('Vanuatu', 'Vanuatu'),
  'wf': ('Wallis et Futuna', 'Wallis and Futuna'),
  'ws': ('Samoa', 'Samoa'),
  'ye': ('Yémen', 'Yemen'),
  'zm': ('Zambie', 'Zambia'),
  'zw': ('Zimbabwe', 'Zimbabwe'),
  'xk': ('Kosovo', 'Kosovo'),
};

/// A few channels belong to several countries: "sa, eg".
List<String> originsOf(LiveTvChannel channel) => [
  for (final code in channel.origin.toLowerCase().split(','))
    if (code.trim().isNotEmpty) code.trim(),
];

/// Always a full name: a code means nothing to the viewer. Empty for a country
/// that does not exist.
String countryName(String code, {required bool english}) => [
  for (final one in code.toLowerCase().split(','))
    if (_countries[one.trim()] case final names?) english ? names.$2 : names.$1,
].join(', ');

const _french = [
  'fr', 'cm', 'be', 'ch', 'ca', 'ci', 'sn', 'cd', 'cg', 'ga', 'ml', 'bf', //
  'bj', 'tg', 'gn', 'ht', 'lu',
];
const _english = ['uk', 'gb', 'us', 'ca', 'ie', 'au', 'nz', 'ng', 'gh', 'za'];

/// Countries whose language the viewer chose come first, then the others by
/// name; the channels without a country are the last.
int _rank(String country, bool english) {
  final own = english ? _english : _french;
  final places = [
    for (final code in country.toLowerCase().split(','))
      if (own.contains(code.trim())) own.indexOf(code.trim()),
  ]..sort();
  return places.firstOrNull ??
      (countryName(country, english: true).isEmpty ? 1000 : 100);
}

List<String> countriesOf(
  List<LiveTvChannel> channels, {
  required bool english,
  required bool names,
}) {
  final all = {
    for (final channel in channels)
      for (final code in originsOf(channel))
        // Two codes for one country: "uk" and "gb".
        if (_countries.containsKey(code)) code == 'gb' ? 'uk' : code,
  }.toList();
  return all..sort((a, b) {
    final near = _rank(a, english).compareTo(_rank(b, english));
    return near != 0
        ? near
        : countryName(
            a,
            english: names,
          ).compareTo(countryName(b, english: names));
  });
}

/// Accents and case do not matter when somebody types.
String plain(String text) {
  const from = 'àáâãäåçèéêëìíîïñòóôõöùúûüýÿ';
  const to = 'aaaaaaceeeeiiiinooooouuuuyy';
  final out = StringBuffer();
  for (final letter in text.toLowerCase().split('')) {
    final at = from.indexOf(letter);
    out.write(at < 0 ? letter : to[at]);
  }
  return '$out';
}

/// Normalize a ClearKey AES-128 value to 32 lowercase hex characters.
/// Accepts 32 hex digits (with an optional `0x` prefix) or base64 of 16 bytes,
/// standard or URL-safe, padded or not. Returns an empty string when invalid.
String normalizeClearKey(String raw) {
  final value = raw.trim().replaceAll(RegExp(r'\s+'), '');
  if (value.isEmpty) return '';
  final hex = value.startsWith('0x') || value.startsWith('0X')
      ? value.substring(2)
      : value;
  if (RegExp(r'^[0-9a-fA-F]{32}$').hasMatch(hex)) {
    return hex.toLowerCase();
  }
  var normalized = value.replaceAll('-', '+').replaceAll('_', '/');
  if (normalized.length % 4 == 1) return '';
  normalized = normalized.padRight(
    normalized.length + (4 - normalized.length % 4) % 4,
    '=',
  );
  try {
    final bytes = base64.decode(normalized);
    if (bytes.length != 16) return '';
    return [for (final byte in bytes) byte.toRadixString(16).padLeft(2, '0')]
        .join();
  } catch (_) {
    return '';
  }
}

/// Whether a ClearKey value is valid: 32 hex digits or base64 of 16 bytes.
bool validClearKey(String raw) => normalizeClearKey(raw).isNotEmpty;

/// DRM that this player can never decrypt: Widevine/PlayReady (`wv-pr`) and
/// `cbcs`. A channel that only has such sources is removed from the catalogue;
/// channels that are merely offline stay because their link can come back.
bool _unsupportedDrm(String url) {
  final lower = url.trim().toLowerCase();
  if (lower.isEmpty) return true;
  if (lower.contains('wv-pr') ||
      lower.contains('widevine') ||
      lower.contains('playready') ||
      lower.contains('/pr-pr/')) {
    return true;
  }
  // `cbcs` is a DRM scheme only as a separate token; "cbcsofra" and
  // "cbcsports" are channel names and must stay open.
  return RegExp(r'(^|[^a-z0-9])cbcs([^a-z0-9]|$)').hasMatch(lower);
}

/// Whether something can be played. ClearKey-encrypted DASH sources are
/// offered again when their key is valid, or when the viewer saved a valid
/// ClearKey in the settings; malformed keys and unsupported DRM stay hidden.
/// Sources without any protection metadata remain open.
bool isOpen(LiveTvChannel channel, {String clearKey = ''}) {
  final hasClearKey = validClearKey(clearKey);
  return channel.sources.any((source) {
    if (_unsupportedDrm(source.url)) return false;
    final protected =
        source.clearKeyId.trim().isNotEmpty ||
        source.clearKeyVal.trim().isNotEmpty ||
        channel.clearKeyId.trim().isNotEmpty ||
        channel.clearKeyVal.trim().isNotEmpty;
    if (!protected) return true;
    return validClearKey(source.clearKeyVal) ||
        validClearKey(channel.clearKeyVal) ||
        hasClearKey;
  });
}

/// Sorted once: thousands of channels must not be looked at for each letter.
class ChannelShelf {
  ChannelShelf(
    List<LiveTvChannel> all, {
    required this.english,
    String clearKey = '',
  }) : channels = [
         for (final channel in all)
           if (isOpen(channel, clearKey: clearKey)) channel,
       ] {
    final ranks = {
      for (final channel in channels)
        channel.id: _rank(channel.origin, english),
    };
    final places = {
      for (final (index, channel) in channels.indexed) channel.id: index,
    };
    channels.sort((a, b) {
      final near = ranks[a.id]!.compareTo(ranks[b.id]!);
      return near != 0 ? near : places[a.id]!.compareTo(places[b.id]!);
    });
    for (final channel in channels) {
      themes[channel.id] = themeOf(channel);
      _texts[channel.id] = plain(
        '${channel.name} ${channel.network} ${channel.category} '
        '${countryName(channel.origin, english: false)} '
        '${countryName(channel.origin, english: true)}',
      );
    }
  }

  /// Language in which the viewer watches.
  final bool english;
  final List<LiveTvChannel> channels;
  final themes = <String, ChannelTheme>{};
  final _texts = <String, String>{};

  List<LiveTvChannel> find({
    String text = '',
    ChannelTheme? theme,
    String country = '',
  }) {
    final words = plain(text).split(RegExp(r'\s+')).where((w) => w.isNotEmpty);
    return [
      for (final channel in channels)
        if ((theme == null || themes[channel.id] == theme) &&
            (country.isEmpty || _isFrom(channel, country)) &&
            words.every(_texts[channel.id]!.contains))
          channel,
    ];
  }

  static bool _isFrom(LiveTvChannel channel, String country) =>
      originsOf(channel)
          .any((code) => code == country || code == 'gb' && country == 'uk');

  /// In the order of [ids]; those that the service took back are left out.
  List<LiveTvChannel> named(Iterable<String> ids) {
    final known = {for (final channel in channels) channel.id: channel};
    return [for (final id in ids) ?known[id]];
  }
}
