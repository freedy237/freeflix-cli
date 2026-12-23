import 'dart:convert';

/// How long each source takes to answer, on this connection and lately.
class SourcePace {
  SourcePace([Map<String, int>? known]) : _times = {...?known};

  factory SourcePace.read(String text) {
    try {
      return SourcePace(
        (jsonDecode(text) as Map<String, dynamic>).map(
          (source, time) => MapEntry(source, (time as num).round()),
        ),
      );
    } catch (_) {
      return SourcePace();
    }
  }

  final Map<String, int> _times;

  static const _failure = Duration(seconds: 15);

  String write() => jsonEncode(_times);

  /// The last answers count the most, one alone does not decide.
  void answered(String source, Duration time) {
    final now = time.inMilliseconds;
    final before = _times[source];
    _times[source] = before == null ? now : (before * 2 + now) ~/ 3;
  }

  void failed(String source) => answered(source, _failure);

  /// The order of [sources] is the one of their quality: only a source much
  /// slower than the quickest gives up its place, to the end.
  List<String> order(List<String> sources) {
    final known = sources.map((source) => _times[source]).nonNulls;
    if (known.length < 2) return sources;
    final quickest = known.reduce((a, b) => a < b ? a : b);
    bool slow(String source) {
      final time = _times[source];
      return time != null && time > 3000 && time > quickest * 3;
    }

    return [
      ...sources.where((source) => !slow(source)),
      ...sources.where(slow),
    ];
  }
}
