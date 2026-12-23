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
}
