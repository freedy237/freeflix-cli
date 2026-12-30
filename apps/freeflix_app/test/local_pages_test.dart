import 'package:flutter_test/flutter_test.dart';
import 'package:freeflix_app/core/download_names.dart';
import 'package:freeflix_app/core/local_episodes.dart';
import 'package:freeflix_app/core/local_pages.dart';
import 'package:freeflix_app/src/rust/api/downloads.dart';

DownloadJob _job(
  String id,
  String folder,
  String title, [
  String status = 'completed',
]) => DownloadJob(
  id: id,
  title: title,
  folder: folder,
  status: status,
  percent: 40,
  speed: '',
  eta: '',
  received: 1,
  total: 1,
  path: '/d/$folder/$title.mp4',
  error: '',
  quality: '',
  image: '',
  source: 'Anime-Sama',
  watched: false,
  createdAt: 0,
);

LocalPage _page(
  String episode, {
  String season = 'Saison 1',
  String language = 'VF',
  String source = 'Anime-Sama',
}) => LocalPage(
  source: source,
  series: 'Black Clover',
  season: season,
  episode: episode,
  seriesUrl: 'https://a.example/black-clover/',
  language: language,
);

DownloadName _name(String episode) => DownloadName.episode(
  series: 'Black Clover',
  season: 'Saison 1',
  episode: episode,
);

void main() {
  test('an older download is found by its name, and forgotten once gone', () {
    final job = _job('old', 'Black Clover/Saison 1', 'Black Clover - S01E07');
    final index = DownloadIndex([job]);
    expect(index.of(_page('Épisode 7'), _name('Épisode 7')), job);
    expect(index.of(_page('Épisode 8'), _name('Épisode 8')), isNull);
    // Two seasons with the same file names: nobody knows.
    expect(
      index.of(_page('Épisode 7'), _name('Épisode 7'), sure: false),
      isNull,
    );
    expect(DownloadIndex().of(_page('Épisode 7'), _name('Épisode 7')), isNull);
  });

  test('cancelled and failed downloads are not marked', () {
    for (final status in ['cancelled', 'error']) {
      final index = DownloadIndex([
        _job('x', 'Black Clover/Saison 1', 'Black Clover - S01E07', status),
      ]);
      expect(index.of(_page('Épisode 7'), _name('Épisode 7')), isNull);
    }
  });

  test('the page says which season and which language it is', () async {
    final job = _job('hs', 'Black Clover/Saison 1', 'Black Clover - S01E09');
    await LocalPages.link({'hs': _page('Épisode 9', season: 'Saison 1hs')});
    // Another video with the same file name does not take its place.
    await LocalPages.link({'hs': _page('Épisode 9')});
    final index = DownloadIndex([job]);
    final name = _name('Épisode 9');
    expect(index.of(_page('Épisode 9', season: 'Saison 1hs'), name), job);
    expect(index.of(_page('Épisode 9'), name), isNull);
    expect(
      index.ready(_page('Épisode 9', season: 'Saison 1hs', language: 'VO')),
      isNull,
    );
    // The history gives no language for a title seen once.
    expect(
      index.ready(_page('Épisode 9', season: 'Saison 1hs', language: '')),
      job,
    );
  });

  test('a finished file goes before the one on its way', () {
    final index = DownloadIndex([
      _job('a', 'Black Clover/Saison 1', 'Black Clover - S01E03', 'running'),
      _job('b', 'Black Clover/Saison 1', 'Black Clover - S01E03'),
    ]);
    expect(index.of(_page('Épisode 3'), _name('Épisode 3'))!.id, 'b');
  });

  test('a film is found with or without its year', () {
    final index = DownloadIndex([_job('f', 'Films', 'Dune (2021)')]);
    const page = LocalPage(
      source: 'S',
      series: 'Dune',
      season: 'Movie',
      episode: 'Dune',
    );
    expect(index.of(page, DownloadName.film('Dune')), isNotNull);
    expect(index.of(page, DownloadName.film('Dune', year: '2021')), isNotNull);
    expect(index.of(page, DownloadName.film('Dune', year: '1984')), isNull);
  });

  test('the player learns the page of the file', () async {
    final job = _job('p', 'Black Clover/Saison 1', 'Black Clover - S01E11');
    expect(localMetadata(job)!.seriesUrl, '');
    await LocalPages.link({'p': _page('Épisode 11')});
    final about = localMetadata(job)!;
    expect(about.episodeTitle, 'Épisode 11');
    expect(about.seriesUrl, 'https://a.example/black-clover/');
    final query = Uri.parse(localRoute(job)).queryParameters;
    expect(query['url'], job.path);
    expect(query['seriesUrl'], about.seriesUrl);
    expect(query['language'], 'VF');
    await LocalPages.forget('p');
    expect(localMetadata(job)!.seriesUrl, '');
  });
}
