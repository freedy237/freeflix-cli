import 'package:flutter_test/flutter_test.dart';
import 'package:freeflix_app/core/error_text.dart';
import 'package:freeflix_app/core/titles.dart';
import 'package:freeflix_app/features/search/search_page.dart';
import 'package:freeflix_app/src/rust/api/search.dart';

SearchHit _hit(String source, String title, {String kind = 'anime'}) =>
    SearchHit(
      source: source,
      title: title,
      url: title,
      image: '',
      kind: kind,
      year: '',
      genres: const [],
    );

void main() {
  test('typing mistakes', () {
    expect(typos('naruto', 'naurto'), 1, reason: 'two letters swapped');
    const known = ['Naruto', 'One Piece', 'Jujutsu Kaisen', 'From', 'Épée'];
    expect(correction('jujustu kaisen', known), 'Jujutsu Kaisen');
    expect(correction('one pice', known), 'One Piece');
    expect(correction('Naruto', known), isNull, reason: 'already right');
    expect(correction('form', ['From']), 'From');
    expect(correction('breaking bad', known), isNull);
  });

  test('accents never hide a title', () {
    expect(titleMatchRank('epee', 'Épée'), 0);
    expect(titleMatchRank('les miserables', 'Les Misérables'), 0);
  });

  test('one card for the same title on several sources', () {
    final groups = groupHits([
      _hit('Anime-Sama', 'Jujutsu Kaisen'),
      _hit('HiAnime', 'Jujutsu Kaisen (TV)'),
      _hit('HiAnime', 'Jujutsu Kaisen 0'),
      _hit('Coflix', 'Jujutsu Kaisen', kind: 'movie'),
      _hit('French-Stream', 'From - Saison 1', kind: 'series'),
      _hit('French-Stream', 'From - Saison 2', kind: 'series'),
    ]);
    expect(groups.map((group) => group.length), [2, 1, 1, 1, 1]);
    expect(groups.first.first.source, 'Anime-Sama');
  });

  test('a report says nothing about its author', () {
    final text = withoutPrivateParts(
      'open /home/marie/Vidéos/a.mp4 failed at '
      'https://host.example/v/file.m3u8?token=abc123 for a.b@mail.com '
      r'and C:\Users\marie\x',
    );
    for (final secret in ['marie', 'abc123', 'file.m3u8', 'mail.com']) {
      expect(text, isNot(contains(secret)));
    }
    expect(text, contains('host.example'));
  });
}
