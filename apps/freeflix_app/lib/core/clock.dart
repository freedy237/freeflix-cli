import 'i18n.dart';

/// "22 h 40", or "22:40" in English.
String clockLabel(DateTime time) {
  final minutes = time.minute.toString().padLeft(2, '0');
  return interfaceLanguage.value == 'en'
      ? '${time.hour}:$minutes'
      : '${time.hour} h $minutes';
}

const _days = {
  'fr': [
    'lundi', 'mardi', 'mercredi', 'jeudi', 'vendredi', 'samedi', 'dimanche', //
  ],
  'en': [
    'Monday', 'Tuesday', 'Wednesday', 'Thursday', 'Friday', 'Saturday', //
    'Sunday',
  ],
};
const _months = {
  'fr': [
    'janvier', 'février', 'mars', 'avril', 'mai', 'juin', 'juillet', 'août', //
    'septembre', 'octobre', 'novembre', 'décembre',
  ],
  'en': [
    'January', 'February', 'March', 'April', 'May', 'June', 'July', 'August', //
    'September', 'October', 'November', 'December',
  ],
};

/// "mercredi 30 décembre", or "Wednesday 30 December".
String dateLabel(DateTime time) {
  final language = interfaceLanguage.value == 'en' ? 'en' : 'fr';
  return '${_days[language]![time.weekday - 1]} ${_dayAndMonth(time)}';
}

String _dayAndMonth(DateTime time) {
  final language = interfaceLanguage.value == 'en' ? 'en' : 'fr';
  final first = language == 'fr' && time.day == 1 ? '1er' : '${time.day}';
  return '$first ${_months[language]![time.month - 1]}';
}

/// When something was watched: "21 h 10" today and yesterday, whose name is
/// above; "lundi, 21 h 10" this week; "12 novembre", with its year if it is
/// not this one. Empty when it is not known. [alone]: nothing above says it.
String whenLabel(DateTime? time, DateTime now, {bool alone = false}) {
  if (time == null) return '';
  final clock = clockLabel(time);
  final part = dayPart(time, now);
  switch (part) {
    case 'today' || 'yesterday':
      return alone ? '${dayPartLabel(part)}, $clock' : clock;
    case 'week':
      final language = interfaceLanguage.value == 'en' ? 'en' : 'fr';
      return '${_days[language]![time.weekday - 1]}, $clock';
    default:
      final date = _dayAndMonth(time);
      return time.year == now.year ? date : '$date ${time.year}';
  }
}

/// "il y a 5 min".
String agoLabel(DateTime at, DateTime now) {
  final minutes = now.difference(at).inMinutes;
  if (minutes < 1) return tr('à l’instant');
  if (minutes < 60) return tr('il y a {0} min', [minutes]);
  if (minutes < 60 * 24) return tr('il y a {0} h', [minutes ~/ 60]);
  return trCount(minutes ~/ (60 * 24), 'il y a {0} jour', 'il y a {0} jours');
}

String endLabel(DateTime now, Duration left) =>
    tr('Fin vers {0}', [clockLabel(now.add(left))]);

String greeting(DateTime now) => switch (now.hour) {
  >= 5 && < 12 => tr('Bonjour'),
  >= 12 && < 18 => tr('Bon après-midi'),
  _ => tr('Bonsoir'),
};

/// 'today', 'yesterday', 'week' or 'before'.
String dayPart(DateTime? time, DateTime now) {
  if (time == null) return 'before';
  // Noon: the change of hour never moves it to another day.
  int day(DateTime one) =>
      DateTime.utc(one.year, one.month, one.day, 12).millisecondsSinceEpoch ~/
      Duration.millisecondsPerDay;
  return switch (day(now) - day(time)) {
    <= 0 => 'today',
    1 => 'yesterday',
    < 7 => 'week',
    _ => 'before',
  };
}

String dayPartLabel(String part) => switch (part) {
  'today' => tr('Aujourd’hui'),
  'yesterday' => tr('Hier'),
  'week' => tr('Cette semaine'),
  _ => tr('Plus ancien'),
};

/// "00:06:12", "6m12s" or "6 min" as the engine says it, in minutes; null
/// when it says nothing useful.
int? minutesLeft(String eta) {
  final parts = eta.trim().split(':').map(int.tryParse).toList();
  if (parts.length > 1 && !parts.contains(null)) {
    final seconds = parts.fold<int>(0, (sum, part) => sum * 60 + part!);
    return (seconds / 60).ceil();
  }
  int read(String unit) =>
      int.parse(RegExp('(\\d+)\\s*$unit').firstMatch(eta)?[1] ?? '0');
  final seconds = read('h') * 3600 + read('m') * 60 + read('s');
  return seconds == 0 ? null : (seconds / 60).ceil();
}

String etaLabel(String eta) {
  final minutes = minutesLeft(eta);
  if (minutes == null) return eta.isEmpty ? '' : tr('reste {0}', [eta]);
  if (minutes <= 1) return tr('Encore 1 min environ');
  return minutes < 60
      ? tr('Encore {0} min environ', [minutes])
      : tr('Encore {0} h {1} environ', [
          minutes ~/ 60,
          (minutes % 60).toString().padLeft(2, '0'),
        ]);
}
