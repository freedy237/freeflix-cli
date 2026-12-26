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

  test('the small pictures of Anime-Sama lead to the large ones', () {
    const folder = 'https://cdn.jsdelivr.net/gh/Anime-Sama/IMG@img/contenu';
    expect(sharpPicture('$folder/thumb/2.43-x.webp'), '$folder/2.43-x.jpg');
    expect(sharpPicture('$folder/dragon-ball-super0.jpg'), isNull);
    expect(sharpPicture('https://image.tmdb.org/t/p/w500/a.jpg'), isNull);
  });
}
