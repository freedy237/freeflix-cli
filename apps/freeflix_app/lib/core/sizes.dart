import 'i18n.dart';

/// "312 Mo", "1.1 Go".
String sizeLabel(double bytes) {
  final megabytes = bytes / 1e6;
  return megabytes >= 1000
      ? tr('{0} Go', [(megabytes / 1000).toStringAsFixed(1)])
      : tr('{0} Mo', [megabytes.toStringAsFixed(megabytes < 10 ? 1 : 0)]);
}

/// Minutes in "2h02", "1 h 45 min", "47 min" or "24"; 0 when there are none.
double minutesIn(String runtime) {
  final text = runtime.toLowerCase();
  final hours = RegExp(r'(\d+)\s*h\s*(\d{1,2})?').firstMatch(text);
  if (hours != null) {
    return int.parse(hours.group(1)!) * 60.0 +
        (int.tryParse(hours.group(2) ?? '') ?? 0);
  }
  return double.tryParse(RegExp(r'\d+').firstMatch(text)?.group(0) ?? '') ?? 0;
}

/// Usual bitrates of the sources, in bits per second.
double _usualRate(int height) => switch (height) {
  >= 2160 => 14e6,
  >= 1440 => 8e6,
  >= 1080 => 4.2e6,
  >= 720 => 2.2e6,
  >= 480 => 1e6,
  _ => 0.6e6,
};

/// Size of a video, in bytes. [bandwidth] is the peak announced by the
/// source, a bit more than what it really uses.
double estimatedSize({
  required int height,
  required double minutes,
  double bandwidth = 0,
}) {
  final rate = bandwidth > 0 ? bandwidth * 0.85 : _usualRate(height);
  return rate / 8 * minutes * 60;
}
