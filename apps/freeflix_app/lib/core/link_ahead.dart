import 'dart:async';
import 'dart:convert';
import 'dart:io';

import '../src/rust/api/media.dart';
import 'live_players.dart';

/// A link, and the check of its first piece.
typedef FoundLink = (StreamResult, StreamProbe);

/// Finding a link that works takes most of the wait before a video: it is
/// looked for while the viewer reads the page.
///
/// Only a head start: what is late, old or failed is asked again as usual.
class LinkAhead {
  LinkAhead._();

  /// These links do not live long.
  static const _lifetime = Duration(minutes: 4);
  static const _most = 6;

  static final Map<String, (DateTime, Future<FoundLink>)> _links = {};
  static final Map<String, (DateTime, Future<List<PlayOption>>)> _players = {};

  static String _key(String source, PlayOption option, int height) =>
      '${playerKey(source, option)}|$height';

  static bool _fresh(DateTime at) => DateTime.now().difference(at) < _lifetime;

  /// Ask for the link and check that it plays.
  static Future<FoundLink> find(
    String source,
    PlayOption option,
    int height,
  ) async {
    final stream = await resolvePlay(
      source: source,
      option: option,
    ).timeout(const Duration(seconds: 25));
    final probe = await probeStream(
      url: stream.url,
      headers: stream.headers,
      maxHeight: height,
      qualityUrl: '',
    ).timeout(const Duration(seconds: 16));
    return (stream, probe);
  }

  static void _keep<T>(
    Map<String, (DateTime, Future<T>)> all,
    String key,
    Future<T> Function() ask,
  ) {
    all.removeWhere((_, known) => !_fresh(known.$1));
    if (all.containsKey(key)) return;
    while (all.length >= _most) {
      all.remove(all.keys.first);
    }
    final asked = ask();
    all[key] = (DateTime.now(), asked);
    // A failure is not kept, and nobody has to hear about it.
    unawaited(
      asked.then<void>(
        (_) {},
        onError: (_) {
          if (identical(all[key]?.$2, asked)) all.remove(key);
        },
      ),
    );
  }

  /// [start]: where the video will begin, in seconds.
  static void prepare(
    String source,
    PlayOption option,
    int height, {
    double start = 0,
    Future<FoundLink> Function()? ask,
  }) => _keep(_links, _key(source, option, height), () async {
    final found = await (ask ?? () => find(source, option, height))();
    unawaited(_loadStart(found.$2.playUrl, start));
    return found;
  });

  /// Have the first piece of the video wait on this computer, and the one
  /// where the viewer stopped. The engine keeps them for mpv.
  static Future<void> _loadStart(String playUrl, double start) async {
    // Another address has nobody to keep the pieces.
    if (!playUrl.startsWith('http://127.0.0.1:')) return;
    final client = HttpClient()..connectionTimeout = const Duration(seconds: 3);
    Future<HttpClientResponse> get(String url) async =>
        (await client.getUrl(Uri.parse(url))).close();
    Future<String> read(String url) async => utf8.decodeStream(await get(url));
    Future<void> load(String list) async {
      for (final piece in startPieces(await read(list), start)) {
        await (await get('$piece?early')).drain<void>();
      }
    }

    try {
      final body = await read(playUrl).timeout(const Duration(seconds: 5));
      final lists = innerLists(body);
      await (lists.isEmpty ? load(playUrl) : Future.wait(lists.map(load)))
          .timeout(const Duration(seconds: 40));
    } catch (_) {
      // The player loads them itself.
    } finally {
      client.close(force: true);
    }
  }

  /// The picture and the sound, when they come apart.
  static List<String> innerLists(String body) =>
      !body.contains('#EXT-X-STREAM-INF')
      ? const []
      : RegExp(r'http://127\.0\.0\.1:[^"\s]+')
            .allMatches(body)
            .map((match) => match[0]!)
            .toList();

  /// Addresses of the pieces needed to show the video at [start].
  static Set<String> startPieces(String list, double start) {
    var (time, length) = (0.0, 0.0);
    String? first, wanted;
    for (final line in list.split('\n').map((line) => line.trim())) {
      if (line.startsWith('#EXTINF:')) {
        length = double.tryParse(line.substring(8).split(',').first) ?? 0;
      } else if (line.isNotEmpty && !line.startsWith('#')) {
        // Only those that come through the engine.
        if (!line.contains('/piece/')) return const {};
        first ??= line;
        wanted = line;
        time += length;
        if (time > start) break;
      }
    }
    return {?first, ?wanted};
  }

  /// The link on its way or found, given once: a second try needs a new one.
  static Future<FoundLink>? take(String source, PlayOption option, int height) {
    final known = _links.remove(_key(source, option, height));
    return known != null && _fresh(known.$1) ? known.$2 : null;
  }

  /// The players of an episode, asked once for the page and for the click.
  static Future<List<PlayOption>> players(
    String source,
    String url, {
    Future<List<PlayOption>> Function()? ask,
  }) {
    final key = '$source|$url';
    final get =
        ask ??
        () => episodePlayers(
          source: source,
          url: url,
        ).timeout(const Duration(seconds: 50));
    _keep(_players, key, get);
    final known = _players[key]!.$2;
    // One that fails is asked again: the head start must not cost a try.
    return known.then((found) {
      if (found.isEmpty) _players.remove(key);
      return found;
    });
  }

  static void clear() {
    _links.clear();
    _players.clear();
  }
}
