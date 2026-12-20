import '../src/rust/api/media.dart';

/// Series/season/episode identity used for the shared TUI history and resume
/// keys. Empty fields mean the playback is not a resumable catalogue item
/// (live TV, a local file, etc.).
class PlaybackMetadata {
  const PlaybackMetadata({
    this.seriesTitle = '',
    this.seasonTitle = '',
    this.episodeTitle = '',
    this.seriesUrl = '',
    this.seasonUrl = '',
    this.episodeUrl = '',
    this.image = '',
    this.genres = const [],
  });

  final String seriesTitle;
  final String seasonTitle;
  final String episodeTitle;
  final String seriesUrl;
  final String seasonUrl;
  final String episodeUrl;
  final String image;
  final List<String> genres;

  bool get resumable => seriesTitle.isNotEmpty;
}

const emptyPlaybackMetadata = PlaybackMetadata();

/// A transient playback request shared between the detail page and the
/// player. Keeping the playlist in memory avoids putting signed URLs and
/// headers in navigation query parameters, and lets the player retry another
/// reader after a media_kit failure.
class PlaybackSession {
  PlaybackSession({
    required this.source,
    required this.title,
    required this.players,
    required this.startIndex,
    required this.metadata,
  });

  final String source;
  final String title;
  final List<PlayOption> players;
  final int startIndex;
  final PlaybackMetadata metadata;
}

class PlaybackSessionStore {
  static int _nextId = 0;
  static final Map<String, PlaybackSession> _sessions = {};

  static String create({
    required String source,
    required String title,
    required List<PlayOption> players,
    int startIndex = 0,
    PlaybackMetadata metadata = emptyPlaybackMetadata,
  }) {
    final id = 'play-${_nextId++}';
    _sessions[id] = PlaybackSession(
      source: source,
      title: title,
      players: List<PlayOption>.unmodifiable(players),
      startIndex: players.isEmpty ? 0 : startIndex.clamp(0, players.length - 1),
      metadata: metadata,
    );
    return id;
  }

  static PlaybackSession? take(String id) => _sessions.remove(id);
}
