import 'package:flutter/foundation.dart' show debugPrint;

import 'i18n.dart';

/// Plain sentence for an error; the technical detail only goes to the log.
String errorText(Object error) {
  debugPrint('$error');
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
