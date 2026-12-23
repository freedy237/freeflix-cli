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
