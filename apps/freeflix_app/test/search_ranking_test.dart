import 'package:flutter_test/flutter_test.dart';

import 'package:freeflix_app/features/search/search_page.dart';
import 'package:freeflix_app/src/rust/api/search.dart';

SearchHit _hit(String title, String kind) => SearchHit(
  source: 'test',
  title: title,
  url: title,
  image: '',
  kind: kind,
  year: '',
  genres: const [],
);

void main() {
  final looseAnime = [for (var i = 0; i < 30; i++) _hit('Anime $i', 'anime')];

  test('un titre exact de série passe avant les animes approchants', () {
    final hits = [...looseAnime, _hit('From', 'series')];
    expect(looksLikeAnimeSearch('from', hits, complete: true), isFalse);
  });

  test('un titre exact d’anime est reconnu avant la fin de la recherche', () {
    final hits = [_hit('Naruto', 'anime')];
    expect(looksLikeAnimeSearch('naruto', hits, complete: false), isTrue);
  });

  test('sans titre exact, la majorité décide une fois tout reçu', () {
    expect(looksLikeAnimeSearch('xyz', looseAnime, complete: false), isFalse);
    expect(looksLikeAnimeSearch('xyz', looseAnime, complete: true), isTrue);
    expect(looksLikeAnimeSearch('xyz', const [], complete: true), isFalse);
  });

  test('le titre exact passe devant les titres voisins', () {
    expect(titleMatchRank('from', 'From'), 0);
    expect(titleMatchRank('from', 'From - Saison 2'), 0);
    expect(titleMatchRank('from', 'From Hell'), 1);
    expect(titleMatchRank('from', 'Spider-Man: Far from Home'), 2);
    expect(titleMatchRank('from', 'Fromage'), 3);
  });

  test('a page that moved is found again by its title', () {
    SearchHit hit(String title) => SearchHit(
      year: '',
      genres: const [],
      source: 'Anime-Sama',
      title: title,
      url: title,
      image: '',
      kind: 'anime',
    );
    final hits = [
      hit('Tracker Academy'),
      hit('Tracker - Saison 3'),
      hit('Tracker - Saison 4'),
    ];
    expect(sameTitle(hits, 'Tracker - Saison 4')?.title, 'Tracker - Saison 4');
    expect(sameTitle(hits, 'Tracker')?.title, 'Tracker - Saison 3');
    // Never something else that only looks like it.
    expect(sameTitle(hits, 'Track'), isNull);
  });
}
