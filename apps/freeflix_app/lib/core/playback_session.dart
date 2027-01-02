import 'dart:async';

import '../src/rust/api/media.dart';
import 'broadcasters.dart';
import 'series_memory.dart';

/// The channel part of a player name: "beIN Sports EN 1 · 1080p" belongs to
/// "beIN Sports EN 1". A name without quality stays whole.
String channelOfPlayer(String name) {
  final cut = name.lastIndexOf(' · ');
  return cut > 0 ? name.substring(0, cut) : name;
}

/// The source a live quality comes from when a channel has two of them,
/// written after an em dash: "beIN Sports 1 · 720p — YacineTV" gives
/// "YacineTV". Empty when the channel has a single source.
String sourceOfPlayer(String name) {
  final cut = name.lastIndexOf(' — ');
  return cut > 0 ? name.substring(cut + 3) : '';
}

/// The same player name without its source suffix.
String qualityOfPlayer(String name) {
  final cut = name.lastIndexOf(' — ');
  return cut > 0 ? name.substring(0, cut) : name;
}

/// One episode of the season playlist carried from the detail page to the
/// player. [players] may be empty for sources that resolve them lazily.
class PlaylistEntry {
  const PlaylistEntry({
    required this.title,
    required this.url,
    this.players = const [],
  });

  final String title;
  final String url;
  final List<PlayOption> players;
}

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
    this.playlist = const [],
    this.language = '',
  });

  final String seriesTitle;
  final String seasonTitle;
  final String episodeTitle;
  final String seriesUrl;
  final String seasonUrl;
  final String episodeUrl;
  final String image;
  final List<String> genres;
  final List<PlaylistEntry> playlist;

  /// Of a downloaded file; the players say it otherwise.
  final String language;

  bool get resumable => seriesTitle.isNotEmpty;

  PlaybackMetadata copyWith({
    String? seriesTitle,
    String? seasonTitle,
    String? episodeTitle,
    String? seriesUrl,
    String? seasonUrl,
    String? episodeUrl,
    String? image,
    List<String>? genres,
    List<PlaylistEntry>? playlist,
  }) {
    return PlaybackMetadata(
      seriesTitle: seriesTitle ?? this.seriesTitle,
      seasonTitle: seasonTitle ?? this.seasonTitle,
      episodeTitle: episodeTitle ?? this.episodeTitle,
      seriesUrl: seriesUrl ?? this.seriesUrl,
      seasonUrl: seasonUrl ?? this.seasonUrl,
      episodeUrl: episodeUrl ?? this.episodeUrl,
      image: image ?? this.image,
      genres: genres ?? this.genres,
      playlist: playlist ?? this.playlist,
      language: language,
    );
  }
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

/// Height a player announces in its name: "1080p", "FHD", "SD"… 0 if none.
int heightInName(String name) {
  final number = RegExp(r'(?<!\d)(2160|1440|1080|720|576|480|360|240)p?(?!\d)')
      .firstMatch(name)
      ?.group(1);
  if (number != null) return int.parse(number);
  final words = name.toUpperCase().split(RegExp(r'[^A-Z0-9]+'));
  for (final (word, height) in const [
    ('4K', 2160),
    ('UHD', 2160),
    ('2K', 1440),
    ('FHD', 1080),
    ('HD', 1080),
    ('SD', 720),
    ('LOW', 480),
  ]) {
    if (words.contains(word)) return height;
  }
  return 0;
}

bool isHighQuality(int height) => height >= 720;

/// Place in [heights] of the quality to use when [wanted] may be missing. Low
/// stays low (a slow connection), high stays high; then the nearest one.
int closestQuality(List<int> heights, int wanted) {
  double distance(int height) {
    if (height <= 0) return double.infinity;
    final ratio = height > wanted ? height / wanted : wanted / height;
    return isHighQuality(height) == isHighQuality(wanted) ? ratio : 100 + ratio;
  }

  var best = 0;
  for (var index = 1; index < heights.length; index++) {
    if (distance(heights[index]) < distance(heights[best])) best = index;
  }
  return best;
}

/// Players that worked during this session, tried first the next time: most
/// of the wait before a video comes from dead players.
class PlayerMemory {
  static final Map<String, String> _working = {};

  static void remember(String source, String series, PlayOption player) {
    _working['$source|${player.language}'] = player.name;
    unawaited(SeriesMemory.set(source, series, 'player', player.name));
    if (player.language.isNotEmpty) {
      unawaited(SeriesMemory.set(source, series, 'language', player.language));
    }
  }

  /// The player that worked for this series, else for this source, first.
  static List<PlayOption> sort(
    String source,
    String series,
    List<PlayOption> players,
  ) {
    if (players.length < 2) return players;
    final language = players.first.language;
    final known = SeriesMemory.get(source, series, 'player');
    final name =
        players.any(
          (player) => player.name == known && player.language == language,
        )
        ? known
        : _working['$source|$language'];
    final index = players.indexWhere(
      (player) => player.name == name && player.language == language,
    );
    if (index <= 0) return players;
    return [
      players[index],
      for (final (other, player) in players.indexed)
        if (other != index) player,
    ];
  }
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
      players: List<PlayOption>.unmodifiable(
        // The quality of a live stream was just picked by hand.
        startIndex == 0 &&
                source != 'Live TV' &&
                source != 'FreeFlix Live' &&
                source != 'FreeFlix Sports' &&
                source != guideSource
            ? PlayerMemory.sort(source, metadata.seriesTitle, players)
            : players,
      ),
      startIndex: players.isEmpty ? 0 : startIndex.clamp(0, players.length - 1),
      metadata: metadata,
    );
    return id;
  }

  static PlaybackSession? take(String id) => _sessions.remove(id);
}
