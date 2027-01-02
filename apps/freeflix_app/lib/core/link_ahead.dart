import 'dart:async';
import 'dart:convert';
import 'dart:io';
import 'dart:math' as math;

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

  /// Ask for the link and check that it plays. [rate]: what the connection can
  /// carry, when the quality is ours to choose.
  static Future<FoundLink> find(
    String source,
    PlayOption option,
    int height, {
    int rate = 0,
  }) async {
    final stream = await resolvePlay(
      source: source,
      option: option,
    ).timeout(const Duration(seconds: 25));
    final probe = await probeStream(
      url: stream.url,
      headers: stream.headers,
      maxHeight: height,
      maxRate: BigInt.from(rate),
      qualityUrl: '',
    ).timeout(const Duration(seconds: 16));
    return (stream, probe);
  }

  static Future<T> _keep<T>(
    Map<String, (DateTime, Future<T>)> all,
    String key,
    Future<T> Function() ask,
  ) {
    all.removeWhere((_, known) => !_fresh(known.$1));
    final known = all[key];
    if (known != null) return known.$2;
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
    return asked;
  }

  /// [start]: where the video will begin, in seconds. [pieces]: load that
  /// part of the video too.
  static Future<FoundLink> prepare(
    String source,
    PlayOption option,
    int height, {
    double start = 0,
    int rate = 0,
    bool pieces = true,
    Future<FoundLink> Function()? ask,
  }) => _keep(_links, _key(source, option, height), () async {
    final found =
        await (ask ?? () => find(source, option, height, rate: rate))();
    if (pieces) unawaited(loadStart(found, start));
    return found;
  });

  /// Have the beginning of the video wait on this computer, or the place where
  /// the viewer stopped. The engine keeps it for mpv.
  ///
  /// [length]: seconds wanted from there, a single piece when it is zero.
  /// [total]: length of the video, or of one like it. [most]: bytes that the
  /// memory can spare. [go]: asked before each piece, null to stop there and
  /// false to wait a little. True once everything is there.
  static Future<bool> loadStart(
    FoundLink found,
    double start, {
    double length = 0,
    double total = 0,
    int most = 64 << 20,
    bool? Function()? go,
  }) async {
    final playUrl = found.$2.playUrl;
    // Another address has nobody to keep the pieces.
    if (!playUrl.startsWith('http://127.0.0.1:')) return false;
    final client = HttpClient()..connectionTimeout = const Duration(seconds: 3);
    Future<HttpClientResponse> get(String url) async {
      final request = await client.getUrl(Uri.parse(url));
      // Sent elsewhere, it would be loaded for nothing.
      request.followRedirects = false;
      return request.close();
    }

    Future<String> read(String url) async => utf8.decodeStream(await get(url));
    Future<bool> mayGo() async {
      while (true) {
        final now = go == null ? true : go();
        if (now == null) return false;
        if (now) return true;
        await Future<void>.delayed(const Duration(seconds: 1));
      }
    }

    var bytes = 0;
    Future<bool> load(String list) async {
      final pieces = startPieces(await read(list), start, length: length);
      if (pieces.isEmpty) return false;
      final left = pieces.toList();
      var fine = true;
      Future<void> one() async {
        while (fine && left.isNotEmpty && bytes < most) {
          final piece = left.removeAt(0);
          if (!await mayGo()) {
            fine = false;
            return;
          }
          final answer = await get('$piece?early');
          fine = fine && answer.statusCode == HttpStatus.ok;
          await answer
              .listen((part) => bytes += part.length)
              .asFuture<void>()
              .timeout(const Duration(seconds: 90));
        }
      }

      // The first picture alone, then two at a time.
      final others = left.sublist(1);
      left.length = 1;
      await one();
      left.addAll(others);
      await Future.wait([one(), one()]);
      return fine;
    }

    try {
      if (Uri.parse(playUrl).path.startsWith('/file/')) {
        // One file: a share of it. Its first bytes come first.
        if (!await mayGo()) return false;
        final whole = total > 0 ? total : 2400.0;
        final share = length <= 0 ? 0.0 : math.min(0.5, length / whole);
        final from = start <= 0 ? 0.0 : math.min(0.98, start / whole);
        final answer = await get(
          '$playUrl?early=${from.toStringAsFixed(5)},'
          '${share.toStringAsFixed(5)},$most',
        ).timeout(const Duration(minutes: 4));
        await answer.drain<void>();
        return answer.statusCode == HttpStatus.ok;
      }
      final body = await read(playUrl).timeout(const Duration(seconds: 5));
      final lists = innerLists(body);
      final done = await Future.wait(
        (lists.isEmpty ? [playUrl] : lists).map(load),
      );
      return done.every((fine) => fine);
    } catch (_) {
      // The player loads them itself.
      return false;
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

  /// Addresses of the pieces needed to show the video at [start], and for
  /// [length] seconds.
  static Set<String> startPieces(
    String list,
    double start, {
    double length = 0,
  }) {
    var (time, piece) = (0.0, 0.0);
    String? first, last;
    final wanted = <String>{};
    for (final line in list.split('\n').map((line) => line.trim())) {
      if (line.startsWith('#EXTINF:')) {
        piece = double.tryParse(line.substring(8).split(',').first) ?? 0;
      } else if (line.isNotEmpty && !line.startsWith('#')) {
        // Only those that come through the engine.
        if (!line.contains('/piece/')) return const {};
        first ??= line;
        last = line;
        time += piece;
        if (time <= start) continue;
        wanted.add(line);
        if (time >= start + length) break;
      }
    }
    return {?first, ...wanted, if (wanted.isEmpty) ?last};
  }

  /// The link on its way or found, given once: a second try needs a new one.
  /// [within]: how old it may be at most, when it does not live long.
  static Future<FoundLink>? take(
    String source,
    PlayOption option,
    int height, {
    Duration within = _lifetime,
  }) {
    final known = _links.remove(_key(source, option, height));
    return known != null && DateTime.now().difference(known.$1) < within
        ? known.$2
        : null;
  }

  /// What [option] gives, without taking the link away from the player: the
  /// one the page prepared is known already.
  static Future<FoundLink> look(String source, PlayOption option) async {
    final wanted = '${playerKey(source, option)}|';
    for (final MapEntry(:key, :value) in _links.entries.toList()) {
      if (!key.startsWith(wanted) || !_fresh(value.$1)) continue;
      try {
        return await value.$2;
      } catch (_) {
        break;
      }
    }
    return find(source, option, 480);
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
    final known = _keep(_players, key, get);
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
