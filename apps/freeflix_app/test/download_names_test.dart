import 'package:flutter_test/flutter_test.dart';
import 'package:freeflix_app/core/download_names.dart';

void main() {
  String episode(
    String series,
    String season,
    String episode, [
    String version = '',
  ]) {
    final name = DownloadName.episode(
      series: series,
      season: season,
      episode: episode,
      version: version,
    );
    return '${name.folder} | ${name.title}';
  }

  test('an episode says which series and season it belongs to', () {
    expect(
      episode('From', 'From - Saison 1', 'Episode 3 - Choosing Day'),
      'From/Saison 1 | From - S01E03 - Choosing Day',
    );
    expect(
      episode('Tracker - Saison 4', 'Tracker - Saison 4', 'Épisode 12'),
      'Tracker/Saison 4 | Tracker - S04E12',
    );
    expect(
      episode('Frieren', 'Saison 2', 'Episode 1', 'VOSTFR'),
      'Frieren/Saison 2 (VOSTFR) | Frieren - S02E01',
    );
    expect(
      episode('Fate/Zero', 'Season 1', 'Episode 12.5', 'VF'),
      'Fate-Zero/Saison 1 | Fate-Zero - S01E12.5',
    );
    expect(
      episode('Naruto', 'OAV', 'Episode 2'),
      'Naruto/OAV | Naruto - OAV E02',
    );
    expect(
      episode('Naruto', 'Film', 'La légende'),
      'Naruto/Film | Naruto - La légende',
    );
  });

  test('downloads of older versions find their place', () {
    expect(shelfOf('', 'Episode 3'), 'Épisodes');
    expect(shelfOf('', 'Club Kid'), 'Films');
    expect(seriesAndSeason('From/Saison 1'), ('From', 'Saison 1'));
    expect(seriesAndSeason('From - Saison 1'), ('From', 'Saison 1'));
    expect(seriesAndSeason('Films'), ('Films', ''));
  });

  test('labels of one source are left out', () {
    expect(seriesName('Jujutsu Kaisen (TV)'), 'Jujutsu Kaisen');
    expect(seriesName('Jujutsu Kaisen 2nd Season'), 'Jujutsu Kaisen');
    expect(seasonIn('Jujutsu Kaisen 2nd Season'), 2);
    expect(seasonIn('Saison 4'), 4);
    expect(seasonIn('Films'), isNull);
    expect(seriesName('Reality TV'), 'Reality TV');
    expect(
      episode('Jujutsu Kaisen (TV)', 'Season 2', 'Episode 4'),
      'Jujutsu Kaisen/Saison 2 | Jujutsu Kaisen - S02E04',
    );
  });

  test('a downloaded episode can be followed', () {
    final name = DownloadName.episode(
      series: 'Frieren',
      season: 'Saison 2',
      episode: 'Episode 4 - Le voyage',
      version: 'VOSTFR',
    );
    expect(seriesAndSeason(name.folder), ('Frieren', 'Saison 2 (VOSTFR)'));
    expect(episodeOf(name.title), 'Episode 4 - Le voyage');
    expect(sourceOf('', 'https://x/Anime-Sama/IMG/a.webp'), 'Anime-Sama');
    expect(sourceOf('', 'https://image.tmdb.org/a.jpg'), '');
    expect(sourceOf('HiAnime', ''), 'HiAnime');
  });

  test('a film has its year', () {
    final film = DownloadName.film('Club Kid', year: '- 2026');
    expect('${film.folder} | ${film.title}', 'Films | Club Kid (2026)');
    expect(DownloadName.film('Blade Runner 2049').title, 'Blade Runner 2049');
    expect(DownloadName.film('1917', year: '1917').title, '1917');
  });

  test('on screen, an episode is not named twice', () {
    expect(
      episodeOf('From - S01E03 - Choosing Day'),
      'Episode 3 - Choosing Day',
    );
    expect(episodeOf('From - S01E10'), 'Episode 10');
    expect(episodeOf('Club Kid (2026)'), 'Club Kid (2026)');
    expect(episodeOrder('24 - S02E03'), 3);
    expect(episodeOrder('Episode 11'), 11);
  });
}
