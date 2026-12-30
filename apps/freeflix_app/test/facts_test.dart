import 'package:flutter_test/flutter_test.dart';
import 'package:freeflix_app/core/facts.dart';

void main() {
  test('what pages write badly is cleaned', () {
    expect(cleanFact('- 2h02'), '2h02');
    expect(cleanFact('2026'), '2026');
    expect(
      cleanSynopsis(
        'Résumé du film Club Kid en streaming complet vf et vostfr hd vod '
        'gratuit sans limite et sans inscription',
      ),
      isEmpty,
    );
    expect(
      cleanSynopsis(' Un père retrouve son fils. '),
      'Un père retrouve son fils.',
    );
  });

  test('the language of a subtitle is written the same way everywhere', () {
    expect(subtitleLanguage('fre'), 'Français');
    expect(subtitleLanguage('fr-FR'), 'Français');
    expect(subtitleLanguage('eng'), 'English');
    expect(subtitleLanguage('ger'), 'GER');
    expect(subtitleLanguage('Forced'), 'Forced');
    expect(subtitleLanguage(''), '');
  });
}
