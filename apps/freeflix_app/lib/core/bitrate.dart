import 'i18n.dart';

/// Megabits per second that a connection must hold for a picture of [height],
/// when the stream does not say it itself. The same as in the terminal.
double minimumRate(int height) => switch (height) {
  >= 2160 => 15,
  >= 1440 => 8,
  >= 1080 => 5,
  >= 720 => 2.5,
  >= 480 => 1,
  >= 360 => 0.7,
  > 0 => 0.4,
  _ => 0,
};

String _number(double value) {
  final text = value >= 10
      ? value.round().toString()
      : value.toStringAsFixed(1).replaceFirst(RegExp(r'\.0$'), '');
  return interfaceLanguage.value == 'en' ? text : text.replaceFirst('.', ',');
}

/// "HD · débit min. 2,5 Mb/s · 1,1 Go/h". [rate] is what the stream announces,
/// 0 when it says nothing.
String aboutQuality(int height, {double rate = 0}) {
  final needed = rate > 0 ? rate : minimumRate(height);
  return [
    if (height >= 2160)
      '4K'
    else if (height >= 1080)
      'Full HD'
    else if (height >= 720)
      'HD',
    if (needed > 0) ...[
      tr('débit min. {0} Mb/s', [_number(needed)]),
      tr('{0} Go/h', [_number(needed * 3600 / 8 / 1000)]),
    ] else
      tr('Qualité connue au lancement'),
  ].join(' · ');
}
