import 'dart:math' as math;

const _accents = {
  'à': 'a', 'â': 'a', 'ä': 'a', 'á': 'a', 'ã': 'a', 'å': 'a', 'ā': 'a',
  'ç': 'c', 'é': 'e', 'è': 'e', 'ê': 'e', 'ë': 'e', 'ē': 'e', 'í': 'i',
  'î': 'i', 'ï': 'i', 'ì': 'i', 'ñ': 'n', 'ó': 'o', 'ô': 'o', 'ö': 'o',
  'ò': 'o', 'õ': 'o', 'ō': 'o', 'ø': 'o', 'ú': 'u', 'û': 'u', 'ü': 'u',
  'ù': 'u', 'ū': 'u', 'ÿ': 'y', 'œ': 'oe', 'æ': 'ae', //
};

/// Lower case, without accents.
String plain(String text) => text.toLowerCase().split('').map((letter) {
  return _accents[letter] ?? letter;
}).join();

/// Letters to change, add, remove or swap to go from [a] to [b].
int typos(String a, String b) {
  var before = <int>[];
  var previous = List.generate(b.length + 1, (index) => index);
  for (var i = 1; i <= a.length; i++) {
    final current = [i, ...List.filled(b.length, 0)];
    for (var j = 1; j <= b.length; j++) {
      final same = a[i - 1] == b[j - 1];
      current[j] = math.min(
        math.min(current[j - 1], previous[j]) + 1,
        previous[j - 1] + (same ? 0 : 1),
      );
      if (i > 1 && j > 1 && a[i - 1] == b[j - 2] && a[i - 2] == b[j - 1]) {
        current[j] = math.min(current[j], before[j - 2] + 1);
      }
    }
    before = previous;
    previous = current;
  }
  return previous.last;
}

/// Whether [query] is [title] with a few typing mistakes.
bool looksMistyped(String query, String title) {
  final a = plain(query).trim();
  final b = plain(title).trim();
  if (a.length < 4 || a == b) return false;
  return typos(a, b) <= math.max(1, math.max(a.length, b.length) ~/ 5);
}

/// What the viewer meant, among [known] titles; null when nothing is close.
String? correction(String query, Iterable<String> known) {
  final wanted = plain(query).trim();
  String? best;
  var least = 1 << 30;
  for (final title in known) {
    if (!looksMistyped(query, title)) continue;
    final count = typos(wanted, plain(title).trim());
    if (count < least) {
      least = count;
      best = title;
    }
  }
  return best;
}
