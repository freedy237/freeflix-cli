import 'package:flutter_test/flutter_test.dart';

import 'package:freeflix_app/core/poster_provider.dart';

void main() {
  test('chaque affiche a son propre fichier de cache', () {
    final names = {
      for (var i = 0; i < 500; i++)
        PosterProvider.fileName('https://image.tmdb.org/t/p/w500/$i.jpg'),
    };
    expect(names, hasLength(500));
    expect(names.every(RegExp(r'^[0-9a-f]{32}$').hasMatch), isTrue);
    expect(
      PosterProvider.fileName('https://a/b.jpg'),
      PosterProvider.fileName('https://a/b.jpg'),
    );
  });
}
