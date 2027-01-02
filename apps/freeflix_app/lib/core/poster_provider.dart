import 'dart:async';
import 'dart:convert';
import 'dart:io';
import 'dart:ui' as ui;

import 'package:flutter/foundation.dart';
import 'package:flutter/painting.dart';

import 'device.dart';

/// Anime-Sama lists pictures of 440 x 248, lying down: upright on a card, only
/// 165 x 248 of them are left, stretched and blurred. The one they were made
/// from is next to them, under the same name. Null when there is none.
String? sharpPicture(String url) {
  final found = RegExp(
    r'^(https://.+/Anime-Sama/IMG.*/contenu/)thumb/([^/?]+)\.\w+$',
  ).firstMatch(url);
  return found == null ? null : '${found[1]}${found[2]}.jpg';
}

/// Network image kept on disk, so posters show up at once on the next launch.
@immutable
class PosterProvider extends ImageProvider<PosterProvider> {
  const PosterProvider(this.url);

  final String url;

  static final HttpClient _client = HttpClient()
    ..connectionTimeout = const Duration(seconds: 12)
    ..maxConnectionsPerHost = 8;

  static final Directory _directory = _resolveDirectory();

  /// Folder of everything the app keeps only to be faster.
  static String get cacheRoot => _directory.parent.path;
  static const _maxAge = Duration(days: 21);

  /// A television often has only a few gigabytes for everything.
  static int get _maxBytes => (isTv ? 50 : 250) << 20;

  /// A host that accepts the connection and then says nothing.
  static const _patience = Duration(seconds: 12);

  static Directory _resolveDirectory() {
    final env = Platform.environment;
    String? root;
    if (Platform.isLinux) {
      final home = env['HOME'] ?? '';
      root = env['XDG_CACHE_HOME'] ?? (home.isEmpty ? null : '$home/.cache');
    } else if (Platform.isIOS) {
      // The temporary folder is emptied whenever the system likes.
      final home = env['HOME'] ?? '';
      root = home.isEmpty ? null : '$home/Library/Caches';
    } else if (Platform.isWindows) {
      root = env['LOCALAPPDATA'];
    }
    if (root == null || root.isEmpty) root = Directory.systemTemp.path;
    return Directory('$root/freeflix-app/posters');
  }

  /// Drop the posters that have not been downloaded again for a while, then
  /// the oldest ones when they still take too much room.
  static Future<void> prune() async {
    try {
      if (!await _directory.exists()) return;
      final limit = DateTime.now().subtract(_maxAge);
      final kept = <(DateTime, int, File)>[];
      await for (final entry in _directory.list()) {
        if (entry is! File) continue;
        final about = await entry.stat();
        if (about.modified.isBefore(limit)) {
          await entry.delete();
        } else {
          kept.add((about.modified, about.size, entry));
        }
      }
      var total = kept.fold(0, (sum, entry) => sum + entry.$2);
      kept.sort((a, b) => a.$1.compareTo(b.$1));
      for (final (_, size, file) in kept) {
        if (total <= _maxBytes) break;
        await file.delete();
        total -= size;
      }
    } catch (_) {
      // The cache is only an optimisation.
    }
  }

  /// Two FNV-1a passes: a stable name whatever the length of the URL.
  static String fileName(String url) {
    int hash(int seed) {
      var value = seed;
      for (final unit in url.codeUnits) {
        value = (value ^ unit) * 0x100000001b3;
      }
      return value;
    }

    // Split in two: a 64-bit Dart integer prints as negative.
    String half(int value) =>
        value.toUnsigned(32).toRadixString(16).padLeft(8, '0');
    String hex(int value) => '${half(value >> 32)}${half(value)}';
    return '${hex(hash(0x4bf29ce484222325))}${hex(hash(0x1a2b3c4d5e6f7081))}';
  }

  @override
  Future<PosterProvider> obtainKey(ImageConfiguration configuration) =>
      SynchronousFuture(this);

  @override
  ImageStreamCompleter loadImage(
    PosterProvider key,
    ImageDecoderCallback decode,
  ) => MultiFrameImageStreamCompleter(
    codec: _load(key, decode),
    scale: 1,
    debugLabel: url,
  );

  Future<ui.Codec> _load(
    PosterProvider key,
    ImageDecoderCallback decode,
  ) async {
    final file = File('${_directory.path}/${fileName(url)}');
    try {
      final cached = await _readCached(file);
      if (cached != null) {
        try {
          return await decode(await ui.ImmutableBuffer.fromUint8List(cached));
        } catch (_) {
          // Truncated or invalid file: download it again.
          await file.delete();
        }
      }
      final bytes = await _download();
      final codec = await decode(await ui.ImmutableBuffer.fromUint8List(bytes));
      unawaited(_store(file, bytes));
      return codec;
    } catch (_) {
      // Let a later rebuild try again instead of caching the failure.
      scheduleMicrotask(() => PaintingBinding.instance.imageCache.evict(key));
      rethrow;
    }
  }

  static Future<Uint8List?> _readCached(File file) async {
    try {
      final bytes = await file.readAsBytes();
      return bytes.isEmpty ? null : bytes;
    } on FileSystemException {
      return null;
    }
  }

  /// Cinemeta posters live on a host that some networks block. They are named
  /// after the IMDb id, which is enough to find the same poster elsewhere.
  Future<Uint8List> _download() async {
    try {
      return await _fetch(url);
    } catch (_) {
      final id = RegExp(r'metahub\.space/.*/(tt\d+)/')
          .firstMatch(url)
          ?.group(1);
      if (id == null) rethrow;
      final answer = jsonDecode(
        utf8.decode(
          await _fetch('https://v3.sg.media-imdb.com/suggestion/t/$id.json'),
        ),
      );
      for (final entry in (answer['d'] as List? ?? const [])) {
        final image = entry is Map && entry['id'] == id ? entry['i'] : null;
        final link = image is Map ? image['imageUrl'] : null;
        if (link is String) {
          // Ask for a card-sized picture instead of the original scan.
          return _fetch(link.replaceFirst('._V1_.', '._V1_SX500.'));
        }
      }
      rethrow;
    }
  }

  static Future<Uint8List> _fetch(String url) async {
    final request = await _client.getUrl(Uri.parse(url)).timeout(_patience);
    final response = await request.close().timeout(
      _patience,
      onTimeout: () {
        request.abort();
        throw TimeoutException(url);
      },
    );
    if (response.statusCode != HttpStatus.ok) {
      await response.drain<void>();
      throw NetworkImageLoadException(
        statusCode: response.statusCode,
        uri: Uri.parse(url),
      );
    }
    return consolidateHttpClientResponseBytes(response)
        .timeout(const Duration(seconds: 30));
  }

  static Future<void> _store(File file, Uint8List bytes) async {
    try {
      await _directory.create(recursive: true);
      final partial = File('${file.path}.$pid.part');
      await partial.writeAsBytes(bytes);
      await partial.rename(file.path);
    } catch (_) {
      // A full disk must not hide the poster.
    }
  }

  @override
  bool operator ==(Object other) => other is PosterProvider && other.url == url;

  @override
  int get hashCode => url.hashCode;
}
