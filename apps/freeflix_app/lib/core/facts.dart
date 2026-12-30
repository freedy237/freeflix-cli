/// "- 2026" and "- 2h02", as some pages write them, without the dash.
String cleanFact(String text) =>
    text.replaceFirst(RegExp(r'^[\s\-–—:•]+'), '').trim();

/// Empty when the page put an advertisement in place of the summary.
String cleanSynopsis(String text) {
  final summary = text.trim();
  final advert = RegExp(
    r'en streaming\b.*\b(gratuit|complet|vostfr|inscription)',
    caseSensitive: false,
    dotAll: true,
  );
  return summary.length < 260 && advert.hasMatch(summary) ? '' : summary;
}

const _languages = {
  'Français': ['fr', 'fre', 'fra', 'french', 'français', 'francais', 'vf'],
  'English': ['en', 'eng', 'english', 'anglais'],
};

/// The language of a subtitle, as the sites write it: "fre" is "Français".
String subtitleLanguage(String code) {
  final asked = code.trim();
  final first = asked.toLowerCase().split(RegExp('[-_ (]')).first;
  for (final MapEntry(:key, :value) in _languages.entries) {
    if (value.contains(first)) return key;
  }
  return asked.length > 3 ? asked : asked.toUpperCase();
}
