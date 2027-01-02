import 'dart:async';
import 'dart:io';

import '../src/rust/api/downloads.dart';
import 'download_names.dart';
import '../src/rust/api/media.dart';
import '../src/rust/api/skip.dart';
import 'playback_session.dart';

const _series = String.fromEnvironment(
  'TEST_SERIES',
  defaultValue: 'Série test',
);

/// Season made of local files, to try the player without a source. Only
/// reachable in builds made with `--dart-define=PLAYER_TRACE=true`.
String testSession(String server) {
  if (Platform.environment['TEST_KIND'] == 'live') return _testLive(server);
  // One whole file instead of pieces.
  final whole = Platform.environment['TEST_KIND'] == 'mp4';
  List<PlayOption> players(int episode) => [
    for (final (name, path) in const [
      ('Lecteur mort', 'absent/master.m3u8'),
      ('Alpha', 'a/master.m3u8'),
      ('Beta', 'b/master.m3u8'),
      ('Gamma', 'c/master.m3u8'),
    ])
      PlayOption(
        name: name,
        url:
            '$server/e$episode/'
            '${whole ? path.replaceFirst('master.m3u8', 'film.mp4') : path}',
        language: 'VF',
        headers: const [],
        slotJson: '',
        decryptionKey: '',
      ),
  ];
  final playlist = [
    for (var episode = 1; episode <= 12; episode++)
      PlaylistEntry(
        title: 'Episode $episode',
        url: '$server/e$episode',
        players: players(episode),
      ),
  ];
  // Beside the video, they would take a part of its connection.
  if (const bool.fromEnvironment('TEST_DOWNLOADS'))
    unawaited(
      downloadSeason(
        source: 'Test',
        episodes: [
          for (final entry in playlist.take(3))
            EpisodeOption(
              title: DownloadName.episode(
                series: _series,
                season: 'Saison 1',
                episode: entry.title,
              ).title,
              url: entry.url,
              players: entry.players,
            ),
        ],
        subfolder: '$_series/Saison 1',
        height: 1080,
        image: const String.fromEnvironment('TEST_IMAGE'),
      ),
    );
  return PlaybackSessionStore.create(
    source: 'Test',
    title: 'Episode 1',
    players: players(1),
    metadata: PlaybackMetadata(
      seriesTitle: _series,
      seasonTitle: 'Saison 1',
      episodeTitle: 'Episode 1',
      seriesUrl: server,
      seasonUrl: '$server/season',
      episodeUrl: '$server/e1',
      playlist: playlist,
    ),
  );
}

List<SkipSegment> testSegments(double duration) => [
  const SkipSegment(kind: 'intro', start: 3, end: 30),
  SkipSegment(kind: 'outro', start: duration - 30, end: duration),
];

/// A channel with three qualities, each with its own address.
String _testLive(String server) => PlaybackSessionStore.create(
  source: 'live',
  title: 'Direct test',
  players: [
    for (final height in const [1080, 720, 480])
      PlayOption(
        name: 'Essai · ${height}p',
        url: '$server/live/h$height/index.m3u8',
        language: '',
        headers: const [],
        slotJson: '',
        decryptionKey: '',
      ),
  ],
);
