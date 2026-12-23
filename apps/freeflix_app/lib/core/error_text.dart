import 'package:flutter/foundation.dart' show debugPrint;

import 'i18n.dart';

/// The last technical details, for a report the viewer may send.
final recentErrors = <String>[];

/// Without folders, links, addresses or tokens: only what helps to repair.
String withoutPrivateParts(String text) => text
    .replaceAllMapped(
      RegExp(r'(https?://)([^/\s?#]+)[^\s)]*'),
      (match) => '${match[1]}${match[2]}/…',
    )
    .replaceAll(RegExp(r'[\w.+-]+@[\w-]+\.[\w.]+'), '…')
    .replaceAll(RegExp(r'(/home/|/Users/|/storage/|/data/)\S*'), '…')
    .replaceAll(RegExp(r'[A-Za-z]:\\\S*'), '…')
    .replaceAll(RegExp(r'[A-Za-z0-9_-]{32,}'), '…');

/// Plain sentence for an error; the technical detail only goes to the log.
String errorText(Object error) {
  debugPrint('$error');
  recentErrors.add(
    '${DateTime.now().toIso8601String().substring(11, 19)} $error',
  );
  if (recentErrors.length > 15) recentErrors.removeAt(0);
  final text = '$error'.toLowerCase();
  bool has(List<String> words) => words.any(text.contains);
  if (has(['timeout', 'timed out'])) {
    return tr(
      'La source met trop de temps à répondre. Réessayez dans un instant.',
    );
  }
  if (has(['error sending request', 'connect', 'dns', 'socket', 'reset by'])) {
    return tr(
      'La source est injoignable. Vérifiez votre connexion, puis réessayez.',
    );
  }
  if (has(['404', 'not found'])) {
    return tr('Cette page n’existe plus sur la source.');
  }
  if (has(['http status', 'challenge', '403', '503', '522'])) {
    return tr(
      'La source refuse de répondre pour le moment. Réessayez plus tard.',
    );
  }
  return tr('Une erreur est survenue. Réessayez.');
}
