import '../src/rust/api/media.dart';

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
  });

  final String source;
  final String title;
  final List<PlayOption> players;
  final int startIndex;
}

class PlaybackSessionStore {
  static int _nextId = 0;
  static final Map<String, PlaybackSession> _sessions = {};

  static String create({
    required String source,
    required String title,
    required List<PlayOption> players,
    int startIndex = 0,
  }) {
    final id = 'play-${_nextId++}';
    _sessions[id] = PlaybackSession(
      source: source,
      title: title,
      players: List<PlayOption>.unmodifiable(players),
      startIndex: players.isEmpty ? 0 : startIndex.clamp(0, players.length - 1),
    );
    return id;
  }

  static PlaybackSession? take(String id) => _sessions.remove(id);
}
