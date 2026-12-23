import 'package:flutter_test/flutter_test.dart';
import 'package:freeflix_app/core/local_episodes.dart';
import 'package:freeflix_app/src/rust/api/downloads.dart';

DownloadJob job(String folder, String title, {String status = 'completed'}) =>
    DownloadJob(
      id: '$folder/$title',
      title: title,
      folder: folder,
      status: status,
      percent: 100,
      speed: '',
      eta: '',
      received: 1,
      total: 1,
      path: '/d/$folder/$title.mp4',
      error: '',
      quality: '',
      image: '',
      source: '',
      watched: false,
      createdAt: 0,
    );

void main() {
  final jobs = [
    job('From/Saison 2', 'From - S02E01'),
    job('From/Saison 1', 'From - S01E10'),
    job('From/Saison 1', 'From - S01E02'),
    job('From/Saison 1', 'From - S01E03', status: 'running'),
    job('From/Saison 1 (VOSTFR)', 'From - S01E01'),
    job('Frieren/Saison 1', 'Frieren - S01E01'),
    job('Films', 'Club Kid (2026)'),
  ];

  test('the episodes of the series follow each other', () {
    final found = localEpisodes(jobs, jobs[2].path);
    expect(found.map((job) => job.title), [
      'From - S01E02',
      'From - S01E10',
      'From - S02E01',
    ]);
    expect(localEntries(found).first.title, 'Saison 1 · Episode 2');
  });

  test('one season needs no label, a film has no episodes', () {
    final one = localEpisodes(jobs, jobs[5].path);
    expect(localEntries(one).single.title, 'Episode 1');
    expect(localEpisodes(jobs, jobs[6].path), isEmpty);
    expect(localMetadata(jobs[6]), isNull);
    expect(localEpisodes(jobs, '/elsewhere.mp4'), isEmpty);
  });
}
