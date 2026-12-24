import 'dart:async';
import 'dart:convert';
import 'dart:io';
import 'dart:math';

import 'package:flutter/foundation.dart';

/// Decrypts a piece of video (AES-128, CBC); given by the core.
typedef Decrypt = Uint8List Function(
  Uint8List data,
  Uint8List key,
  Uint8List iv,
);

/// What a stream is made of, for a television that is particular.
@immutable
class StreamFacts {
  const StreamFacts({
    required this.kind,
    this.live = false,
    this.fragmented = false,
    this.separateSound = false,
    this.duration = Duration.zero,
  });

  final StreamKind kind;
  final bool live;

  /// Fragmented MP4 pieces instead of MPEG-TS.
  final bool fragmented;
  final bool separateSound;
  final Duration duration;
}

enum StreamKind { hls, dash, mp4, webm, matroska, transport }

String mimeOf(StreamKind kind) => switch (kind) {
  StreamKind.hls => 'application/vnd.apple.mpegurl',
  StreamKind.dash => 'application/dash+xml',
  StreamKind.mp4 => 'video/mp4',
  StreamKind.webm => 'video/webm',
  StreamKind.matroska => 'video/x-matroska',
  StreamKind.transport => 'video/mp2t',
};

/// Gives a video to a television. Most hosts want the headers of their own
/// page, which a television cannot send, and some streams only exist on this
/// device: everything goes through here, on the home network only.
class CastRelay {
  CastRelay({this.decrypt});

  final Decrypt? decrypt;
  HttpServer? _server;
  final HttpClient _client = HttpClient()
    ..connectionTimeout = const Duration(seconds: 12)
    ..autoUncompress = true
    ..maxConnectionsPerHost = 8;

  /// Nobody else on the network can guess the addresses.
  final String _secret = List.generate(
    20,
    (_) => Random.secure().nextInt(36).toRadixString(36),
  ).join();

  Map<String, String> _headers = const {};
  Uri? _origin;
  File? _file;
  final _addresses = <String, Uri>{};
  final _names = <Uri, String>{};
  int _next = 0;

  /// A page for the browser of a television; null unless it was asked for.
  String? page;

  /// Answers to that page: what it says of itself, then what it must do.
  Map<String, dynamic> Function(Map<String, String> said)? onPage;

  int get port => _server!.port;

  /// This device on the home network, for an address typed by hand.
  static Future<InternetAddress?> self() async {
    final all = await NetworkInterface.list(type: InternetAddressType.IPv4);
    final homes = [
      for (final network in all)
        for (final address in network.addresses)
          if (RegExp(r'^(192\.168|10|172\.(1[6-9]|2\d|3[01]))\.')
              .hasMatch(address.address))
            (network.name.toLowerCase(), address),
    ];
    // Mobile data and the networks of virtual machines also look like homes.
    bool odd(String name) =>
        RegExp('rmnet|ccmni|tun|tap|docker|virbr|veth|vbox|vmnet|wsl|zt|br-')
            .hasMatch(name);
    return (homes.where((home) => !odd(home.$1)).firstOrNull ??
            homes.firstOrNull)
        ?.$2;
  }

  /// The last sign that the television reads the video.
  DateTime? lastAsked;

  Future<void> open() async {
    if (_server != null) return;
    HttpServer? opened;
    // Easy to type with a remote, when it is free.
    for (final port in const [8080, 8090, 0]) {
      try {
        opened = await HttpServer.bind(InternetAddress.anyIPv4, port);
        break;
      } catch (_) {
        if (port == 0) rethrow;
      }
    }
    final server = opened!;
    server.idleTimeout = const Duration(seconds: 60);
    _server = server;
    server.listen((request) => unawaited(_answer(request)), onError: (_) {});
  }

  Future<void> close() async {
    await _server?.close(force: true);
    _server = null;
    _client.close(force: true);
  }

  /// Choose the video: an address with its headers, or a file.
  void serve(String source, Map<String, String> headers) {
    _addresses.clear();
    _names.clear();
    _headers = headers;
    _file = null;
    _origin = null;
    if (source.startsWith('http')) {
      _origin = Uri.parse(source);
    } else {
      _file = File(source);
    }
  }

  String _url(InternetAddress self, String path) =>
      'http://${self.address}:${_server!.port}/$_secret/$path';

  /// Address for a player that understands the stream as it is. [self] is this
  /// device, as the television sees it.
  String address(InternetAddress self, StreamFacts facts) {
    if (_file != null) return _url(self, 'file.${_ending(facts.kind)}');
    if (facts.kind == StreamKind.dash) {
      final origin = _origin!;
      final folder = origin.replace(
        pathSegments: [
          ...origin.pathSegments.take(origin.pathSegments.length - 1),
          '',
        ],
        query: null,
      );
      return _url(
        self,
        '${_nameOf(folder.removeFragment(), 'dir')}/${origin.pathSegments.last}'
        '${origin.hasQuery ? '?${origin.query}' : ''}',
      );
    }
    return _url(self, _nameOf(_origin!, _ending(facts.kind)));
  }

  /// Address of one continuous stream, for a television that does not know
  /// playlists. It starts at [from].
  String joined(InternetAddress self, Duration from) =>
      _url(self, 'joined.ts?from=${from.inSeconds}&n=${_next++}');

  static String _ending(StreamKind kind) => switch (kind) {
    StreamKind.hls => 'm3u8',
    StreamKind.dash => 'mpd',
    StreamKind.mp4 => 'mp4',
    StreamKind.webm => 'webm',
    StreamKind.matroska => 'mkv',
    StreamKind.transport => 'ts',
  };

  String _nameOf(Uri address, String ending) => _names.putIfAbsent(address, () {
    final name = '${_next++}.$ending';
    _addresses[name] = address;
    // A live match lists new pieces for hours.
    if (_addresses.length > 6000) {
      for (final old in _addresses.keys.take(1000).toList()) {
        _names.remove(_addresses.remove(old));
      }
    }
    return name;
  });

  Future<HttpClientResponse> _ask(Uri address, {String? range}) async {
    final request = await _client
        .getUrl(address)
        .timeout(const Duration(seconds: 15));
    _headers.forEach((name, value) {
      final lower = name.toLowerCase();
      if (const {
        'host',
        'range',
        'connection',
        'accept-encoding',
      }.contains(lower)) {
        return;
      }
      try {
        request.headers.set(name, value);
      } catch (_) {
        // A value Dart refuses: the local proxy of the core sends those.
      }
    });
    if (range != null) request.headers.set(HttpHeaders.rangeHeader, range);
    return request.close().timeout(const Duration(seconds: 20));
  }

  Future<(String, Uri)> _text(Uri address) async {
    Object? last;
    for (var attempt = 0; attempt < 3; attempt++) {
      if (attempt > 0) {
        await Future<void>.delayed(Duration(milliseconds: 500 * attempt));
      }
      try {
        final answer = await _ask(address);
        final bytes = await consolidateHttpClientResponseBytes(answer)
            .timeout(const Duration(seconds: 20));
        if (answer.statusCode != 200) {
          throw HttpException('status ${answer.statusCode}');
        }
        final moved = answer.redirects.isEmpty
            ? address
            : address.resolveUri(answer.redirects.last.location);
        return (utf8.decode(bytes, allowMalformed: true), moved);
      } catch (error) {
        last = error;
      }
    }
    throw last!;
  }

  /// Look at the video before asking a television to play it.
  Future<StreamFacts> inspect() async {
    final file = _file;
    if (file != null) {
      final name = file.path.toLowerCase();
      return StreamFacts(
        kind: name.endsWith('.ts')
            ? StreamKind.transport
            : name.endsWith('.mkv')
            ? StreamKind.matroska
            : name.endsWith('.webm')
            ? StreamKind.webm
            : StreamKind.mp4,
      );
    }
    final origin = _origin!;
    final path = origin.path.toLowerCase();
    if (path.endsWith('.mpd')) return const StreamFacts(kind: StreamKind.dash);
    final answer = await _ask(origin, range: 'bytes=0-4095');
    final type = '${answer.headers.contentType ?? ''}'.toLowerCase();
    final start = <int>[];
    await for (final part in answer) {
      start.addAll(part);
      if (start.length >= 16) break;
    }
    if (answer.statusCode >= 400) {
      throw HttpException('status ${answer.statusCode}');
    }
    final text = String.fromCharCodes(start.take(64));
    if (!text.contains('#EXTM3U') && !type.contains('mpegurl')) {
      if (type.contains('dash'))
        return const StreamFacts(kind: StreamKind.dash);
      if (start.isNotEmpty && start.first == 0x47) {
        return const StreamFacts(kind: StreamKind.transport);
      }
      if (start.length > 3 && start[0] == 0x1a && start[1] == 0x45) {
        return StreamFacts(
          kind: type.contains('webm') || path.endsWith('.webm')
              ? StreamKind.webm
              : StreamKind.matroska,
        );
      }
      return const StreamFacts(kind: StreamKind.mp4);
    }
    var (body, base) = await _text(origin);
    final separate = RegExp('#EXT-X-MEDIA:[^\n]*TYPE=AUDIO[^\n]*URI=')
        .hasMatch(body);
    if (body.contains('#EXT-X-STREAM-INF')) {
      final first = _lines(body).firstWhere(
        (line) => !line.startsWith('#'),
        orElse: () => throw const HttpException('no quality'),
      );
      (body, base) = await _text(base.resolve(first));
    }
    final list = PieceList.parse(body, base);
    return StreamFacts(
      kind: StreamKind.hls,
      live: !list.ended,
      fragmented: list.header != null,
      separateSound: separate,
      duration: list.ended ? list.duration : Duration.zero,
    );
  }

  static Iterable<String> _lines(String body) => const LineSplitter()
      .convert(body)
      .map((line) => line.trim())
      .where((line) => line.isNotEmpty);

  /// The same list, whose addresses all come back here.
  String _rewrite(String body, Uri base) {
    final fragmented = body.contains('#EXT-X-MAP');
    final master = body.contains('#EXT-X-STREAM-INF');
    final out = StringBuffer();
    var quality = false;
    for (var line in _lines(body)) {
      if (!line.startsWith('#')) {
        out.writeln(
          _nameOf(
            base.resolve(line),
            master || quality ? 'm3u8' : (fragmented ? 'm4s' : 'ts'),
          ),
        );
        quality = false;
        continue;
      }
      if (line.startsWith('#EXT-X-STREAM-INF')) {
        quality = true;
        // With the sound apart, a Chromecast must be told what it will read.
        if (line.contains('AUDIO=') && !line.contains('CODECS=')) {
          line = '$line,CODECS="avc1.640028,mp4a.40.2"';
        }
      }
      line = line.replaceAllMapped(RegExp('URI="([^"]+)"'), (match) {
        final ending =
            line.startsWith('#EXT-X-MEDIA') || line.startsWith('#EXT-X-I-FRAME')
            ? 'm3u8'
            : line.startsWith('#EXT-X-KEY')
            ? 'key'
            : fragmented
            ? 'm4s'
            : 'ts';
        return 'URI="${_nameOf(base.resolve(match[1]!), ending)}"';
      });
      out.writeln(line);
    }
    return '$out';
  }

  Future<void> _answer(HttpRequest request) async {
    final response = request.response;
    // Without these, a Chromecast refuses to read the pieces.
    response.headers
      ..set('Access-Control-Allow-Origin', '*')
      ..set('Access-Control-Allow-Headers', '*')
      ..set(
        'Access-Control-Expose-Headers',
        'Content-Length, Content-Range, Accept-Ranges',
      )
      // For DLNA: the video can be asked by bytes.
      ..set('transferMode.dlna.org', 'Streaming');
    try {
      final parts = request.uri.pathSegments;
      final page = this.page;
      if (page != null && parts.where((part) => part.isNotEmpty).isEmpty) {
        response.headers.contentType = ContentType.html;
        response.write(page);
        return;
      }
      if (page != null && parts.length == 1 && parts.first == 'state') {
        response.headers.contentType = ContentType.json;
        response.headers.set(HttpHeaders.cacheControlHeader, 'no-store');
        response.write(jsonEncode(onPage?.call(request.uri.queryParameters)));
        return;
      }
      if (parts.length < 2 || parts.first != _secret) {
        response.statusCode = HttpStatus.notFound;
        return;
      }
      if (request.method == 'OPTIONS') {
        response.statusCode = HttpStatus.noContent;
        return;
      }
      lastAsked = DateTime.now();
      final name = parts[1];
      if (name.startsWith('file.') && _file != null) {
        await _sendFile(request, _file!);
      } else if (name == 'joined.ts') {
        await _sendJoined(
          request,
          Duration(
            seconds:
                int.tryParse(request.uri.queryParameters['from'] ?? '') ?? 0,
          ),
        );
      } else {
        await _sendRemote(request, name, parts.skip(2).toList());
      }
    } catch (error) {
      debugPrint('cast relay: $error');
      try {
        response.statusCode = HttpStatus.badGateway;
      } catch (_) {
        // Already on its way.
      }
    } finally {
      try {
        await response.close();
      } catch (_) {
        // The television hung up: it seeks, or it has enough.
      }
    }
  }

  Future<void> _sendRemote(
    HttpRequest request,
    String name,
    List<String> rest,
  ) async {
    final response = request.response;
    var address = _addresses[name];
    if (address == null) {
      response.statusCode = HttpStatus.notFound;
      return;
    }
    if (rest.isNotEmpty) {
      // The pieces of a DASH list, named from its folder.
      address = address.resolve(rest.map(Uri.encodeComponent).join('/'));
      if (request.uri.hasQuery) {
        address = address.replace(query: request.uri.query);
      }
    }
    if (name.endsWith('.m3u8')) {
      final (body, base) = await _text(address);
      final list = utf8.encode(_rewrite(body, base));
      response.headers
        ..contentType = ContentType.parse(mimeOf(StreamKind.hls))
        ..set(HttpHeaders.cacheControlHeader, 'no-cache')
        ..contentLength = list.length;
      if (request.method != 'HEAD') response.add(list);
      return;
    }
    final range = request.headers.value(HttpHeaders.rangeHeader);
    HttpClientResponse answer;
    try {
      answer = await _ask(address, range: range);
      if (answer.statusCode >= 500) throw const HttpException('busy');
    } catch (_) {
      // These hosts often miss one request and answer the next.
      await Future<void>.delayed(const Duration(milliseconds: 400));
      answer = await _ask(address, range: range);
    }
    response.statusCode = answer.statusCode;
    response.headers.contentType = ContentType.parse(
      name.endsWith('.ts')
          ? mimeOf(StreamKind.transport)
          : name.endsWith('.m4s') || name.endsWith('.mp4')
          ? mimeOf(StreamKind.mp4)
          : name.endsWith('.key')
          ? 'application/octet-stream'
          : '${answer.headers.contentType ?? 'application/octet-stream'}',
    );
    for (final header in [
      HttpHeaders.contentRangeHeader,
      HttpHeaders.acceptRangesHeader,
    ]) {
      final value = answer.headers.value(header);
      if (value != null) response.headers.set(header, value);
    }
    if (answer.contentLength >= 0 &&
        answer.compressionState ==
            HttpClientResponseCompressionState.notCompressed) {
      response.contentLength = answer.contentLength;
    }
    if (request.method == 'HEAD') {
      unawaited(answer.listen((_) {}).cancel());
      return;
    }
    await response.addStream(answer);
  }

  Future<void> _sendFile(HttpRequest request, File file) async {
    final response = request.response;
    final size = await file.length();
    var start = 0;
    var end = size - 1;
    final asked = RegExp(r'bytes=(\d*)-(\d*)')
        .firstMatch(request.headers.value(HttpHeaders.rangeHeader) ?? '');
    if (asked != null) {
      if (asked[1]!.isEmpty) {
        start = max(0, size - (int.tryParse(asked[2]!) ?? 0));
      } else {
        start = int.parse(asked[1]!);
        if (asked[2]!.isNotEmpty) end = min(end, int.parse(asked[2]!));
      }
      if (start > end) {
        response.statusCode = HttpStatus.requestedRangeNotSatisfiable;
        response.headers.set(HttpHeaders.contentRangeHeader, 'bytes */$size');
        return;
      }
      response.statusCode = HttpStatus.partialContent;
      response.headers.set(
        HttpHeaders.contentRangeHeader,
        'bytes $start-$end/$size',
      );
    }
    response.headers
      ..contentType = ContentType.parse(mimeOf((await inspect()).kind))
      ..set(HttpHeaders.acceptRangesHeader, 'bytes')
      ..set('contentFeatures.dlna.org', dlnaFeatures(seekable: true));
    response.contentLength = end - start + 1;
    if (request.method == 'HEAD') return;
    await response.addStream(file.openRead(start, end + 1));
  }

  /// All the pieces one after the other, as one long video.
  Future<void> _sendJoined(HttpRequest request, Duration from) async {
    final response = request.response;
    response.headers
      ..contentType = ContentType.parse(mimeOf(StreamKind.transport))
      ..set('contentFeatures.dlna.org', dlnaFeatures(seekable: false));
    if (request.method == 'HEAD') return;
    var (body, base) = await _text(_origin!);
    if (body.contains('#EXT-X-STREAM-INF')) {
      final first = _lines(body).firstWhere((line) => !line.startsWith('#'));
      base = base.resolve(first);
      (body, base) = await _text(base);
    }
    final keys = <Uri, Uint8List>{};
    var list = PieceList.parse(body, base);
    var skipped = Duration.zero;
    var last = -1;
    var quiet = 0;
    // A live stream is joined near its end.
    if (!list.ended && list.pieces.length > 3) {
      last = list.pieces[list.pieces.length - 4].number;
    }
    while (true) {
      var sent = false;
      for (final piece in list.pieces) {
        if (piece.number <= last) continue;
        last = piece.number;
        if (list.ended && skipped + piece.length <= from) {
          skipped += piece.length;
          continue;
        }
        final data = await _piece(piece, keys);
        // One that is lost costs a few seconds, not the film.
        if (data == null) continue;
        response.add(data);
        // Wait for the television: it reads as it plays.
        await response.flush();
        lastAsked = DateTime.now();
        sent = true;
      }
      if (list.ended) return;
      quiet = sent ? 0 : quiet + 1;
      if (quiet > 20) return;
      await Future<void>.delayed(const Duration(seconds: 2));
      try {
        final (again, moved) = await _text(base);
        list = PieceList.parse(again, moved);
      } catch (_) {
        // Asked again in a moment.
      }
    }
  }

  Future<Uint8List?> _piece(Piece piece, Map<Uri, Uint8List> keys) async {
    for (var attempt = 0; attempt < 3; attempt++) {
      try {
        final range = piece.range;
        final answer = await _ask(
          piece.address,
          range: range == null
              ? null
              : 'bytes=${range.$1}-${range.$1 + range.$2 - 1}',
        );
        final data = await consolidateHttpClientResponseBytes(answer)
            .timeout(const Duration(seconds: 40));
        if (answer.statusCode >= 400) continue;
        final key = piece.key;
        if (key == null) return data;
        final secret = keys[key] ??= await consolidateHttpClientResponseBytes(
          await _ask(key),
        );
        return decrypt?.call(data, secret, piece.iv);
      } catch (_) {
        await Future<void>.delayed(Duration(milliseconds: 600 * (attempt + 1)));
      }
    }
    return null;
  }

  /// What a DLNA television wants to know: whether it may jump, and that the
  /// video is not converted.
  static String dlnaFeatures({required bool seekable}) =>
      'DLNA.ORG_OP=${seekable ? '01' : '00'};DLNA.ORG_CI=0;'
      'DLNA.ORG_FLAGS=01700000000000000000000000000000';
}

@immutable
class Piece {
  const Piece({
    required this.number,
    required this.address,
    required this.length,
    required this.iv,
    this.key,
    this.range,
  });

  final int number;
  final Uri address;
  final Duration length;
  final Uri? key;
  final Uint8List iv;
  final (int, int)? range;
}

class PieceList {
  PieceList._(this.pieces, this.ended, this.header);

  final List<Piece> pieces;
  final bool ended;
  final Uri? header;

  Duration get duration =>
      pieces.fold(Duration.zero, (sum, piece) => sum + piece.length);

  factory PieceList.parse(String body, Uri base) {
    final pieces = <Piece>[];
    var number = 0;
    var length = Duration.zero;
    Uri? key;
    Uint8List? iv;
    Uri? header;
    (int, int)? range;
    var rangeEnd = 0;
    String? attribute(String line, String name) =>
        RegExp('$name=(?:"([^"]*)"|([^,]*))')
            .firstMatch(line)
            ?.let((match) => match[1] ?? match[2]);
    for (final line in CastRelay._lines(body)) {
      if (line.startsWith('#EXT-X-MEDIA-SEQUENCE:')) {
        number = int.tryParse(line.split(':').last.trim()) ?? 0;
      } else if (line.startsWith('#EXTINF:')) {
        final seconds = double.tryParse(line.substring(8).split(',').first);
        length = Duration(milliseconds: ((seconds ?? 0) * 1000).round());
      } else if (line.startsWith('#EXT-X-KEY:')) {
        final method = attribute(line, 'METHOD');
        final address = attribute(line, 'URI');
        key = method == 'AES-128' && address != null
            ? base.resolve(address)
            : null;
        final hex = attribute(line, 'IV')?.replaceFirst(RegExp('^0[xX]'), '');
        iv = hex == null ? null : _bytes(hex.padLeft(32, '0'));
      } else if (line.startsWith('#EXT-X-MAP:')) {
        header = attribute(line, 'URI')?.let(base.resolve);
      } else if (line.startsWith('#EXT-X-BYTERANGE:')) {
        final parts = line.substring(17).split('@');
        final size = int.tryParse(parts.first) ?? 0;
        final start = parts.length > 1 ? int.tryParse(parts[1]) : null;
        range = (start ?? rangeEnd, size);
        rangeEnd = range.$1 + size;
      } else if (!line.startsWith('#')) {
        pieces.add(
          Piece(
            number: number,
            address: base.resolve(line),
            length: length,
            key: key,
            iv: iv ?? _bytes(number.toRadixString(16).padLeft(32, '0')),
            range: range,
          ),
        );
        number++;
        range = null;
      }
    }
    return PieceList._(
      pieces,
      body.contains('#EXT-X-ENDLIST') || body.contains('PLAYLIST-TYPE:VOD'),
      header,
    );
  }

  static Uint8List _bytes(String hex) => Uint8List.fromList([
    for (var at = 0; at < 32; at += 2)
      int.parse(hex.substring(at, at + 2), radix: 16),
  ]);
}

extension<T extends Object> on T {
  R let<R>(R Function(T value) use) => use(this);
}
