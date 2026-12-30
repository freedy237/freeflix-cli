import 'dart:async';
import 'dart:convert';
import 'dart:io';

import 'package:flutter/foundation.dart';

import 'relay.dart';
import 'screen.dart';

/// Only what XML requires: a television may not know more.
String _escape(String text) => text
    .replaceAll('&', '&amp;')
    .replaceAll('<', '&lt;')
    .replaceAll('>', '&gt;')
    .replaceAll('"', '&quot;');

String? _tag(String xml, String name) {
  final found = RegExp(
    '<(?:[\\w-]+:)?$name(?:\\s[^>]*)?>(.*?)</(?:[\\w-]+:)?$name>',
    dotAll: true,
  ).firstMatch(xml);
  return found?[1]
      ?.replaceAll('&lt;', '<')
      .replaceAll('&gt;', '>')
      .replaceAll('&quot;', '"')
      .replaceAll('&apos;', "'")
      .replaceAll('&#39;', "'")
      .replaceAll('&amp;', '&')
      .trim();
}

/// The television described at [location], null when it plays no video.
Future<CastDevice?> describeDlna(HttpClient client, Uri location) async {
  final request = await client
      .getUrl(location)
      .timeout(const Duration(seconds: 4));
  final answer = await request.close().timeout(const Duration(seconds: 4));
  final xml = await answer
      .transform(const Utf8Decoder(allowMalformed: true))
      .join()
      .timeout(const Duration(seconds: 4));
  final written = _tag(xml, 'URLBase');
  final base = written == null || written.isEmpty
      ? location
      : Uri.parse(written);
  Uri? transport;
  Uri? volume;
  final services = RegExp('<service>(.*?)</service>', dotAll: true);
  for (final service in services.allMatches(xml)) {
    final kind = _tag(service[1]!, 'serviceType') ?? '';
    final control = _tag(service[1]!, 'controlURL');
    if (control == null) continue;
    if (kind.contains(':AVTransport:')) transport = base.resolve(control);
    if (kind.contains(':RenderingControl:')) volume = base.resolve(control);
  }
  if (transport == null) return null;
  return CastDevice(
    name: _tag(xml, 'friendlyName') ?? location.host,
    model: _tag(xml, 'modelName') ?? '',
    host: location.host,
    port: location.port,
    dlna: DlnaServices(transport: transport, volume: volume),
  );
}

class _Way {
  const _Way({this.joined = false, this.mime = ''});

  /// All the pieces as one long video.
  final bool joined;
  final String mime;
}

/// Most televisions without Chromecast: Samsung, LG, Sony, Panasonic, Hisense,
/// Philips, and boxes that say "media renderer".
class DlnaScreen implements CastScreen {
  DlnaScreen(this.device, this.relay);

  final CastDevice device;
  final CastRelay relay;
  final HttpClient _client = HttpClient()
    ..connectionTimeout = const Duration(seconds: 6);

  static const _transport = 'urn:schemas-upnp-org:service:AVTransport:1';
  static const _rendering = 'urn:schemas-upnp-org:service:RenderingControl:1';

  @override
  final ValueNotifier<CastStatus> status = ValueNotifier(const CastStatus());

  InternetAddress? _self;
  Timer? _timer;
  bool _asking = false;
  bool _closed = false;
  int _silent = 0;
  bool _started = false;
  CastVideo? _video;
  StreamFacts? _facts;

  /// Where the stream sent to the television begins in the video.
  Duration _offset = Duration.zero;

  /// How the video is given. Televisions disagree, above all the cheap ones:
  /// each way is tried until one shows a picture.
  _Way _way = const _Way();

  bool get _joined => _way.joined;

  /// How long a television may take to show the first picture.
  Duration patience = const Duration(seconds: 15);

  @override
  Future<void> connect() async {
    final target = device.dlna!.transport;
    final socket = await Socket.connect(
      target.host,
      target.port,
      timeout: const Duration(seconds: 6),
    );
    _self = socket.address;
    socket.destroy();
    try {
      final said = await _call(_rendering, 'GetVolume', {'Channel': 'Master'});
      final level = int.tryParse(_tag(said, 'CurrentVolume') ?? '');
      if (level != null) {
        status.value = status.value.copyWith(volume: level / 100);
      }
    } catch (_) {
      // It keeps its own remote for that.
    }
  }

  Future<String> _call(
    String service,
    String action, [
    Map<String, String> values = const {},
  ]) async {
    final services = device.dlna!;
    final target = service == _transport ? services.transport : services.volume;
    if (target == null) throw const CastRefusal(CastReason.unreachable);
    final arguments = {'InstanceID': '0', ...values}.entries
        .map((entry) => '<${entry.key}>${_escape(entry.value)}</${entry.key}>')
        .join();
    final body = utf8.encode(
      '<?xml version="1.0" encoding="utf-8"?>'
      '<s:Envelope xmlns:s="http://schemas.xmlsoap.org/soap/envelope/" '
      's:encodingStyle="http://schemas.xmlsoap.org/soap/encoding/"><s:Body>'
      '<u:$action xmlns:u="$service">$arguments</u:$action>'
      '</s:Body></s:Envelope>',
    );
    final request = await _client.postUrl(target);
    request.headers
      ..set('Content-Type', 'text/xml; charset="utf-8"')
      // Several televisions compare this name letter by letter.
      ..set('SOAPACTION', '"$service#$action"', preserveHeaderCase: true);
    request.contentLength = body.length;
    request.add(body);
    final answer = await request.close().timeout(const Duration(seconds: 12));
    final text = await answer
        .transform(const Utf8Decoder(allowMalformed: true))
        .join();
    if (answer.statusCode != 200) {
      throw HttpException(
        '$action: ${_tag(text, 'errorDescription') ?? answer.statusCode}',
      );
    }
    return text;
  }

  @override
  Future<void> load(CastVideo video) async {
    _video = video;
    status.value = CastStatus(
      phase: CastPhase.loading,
      position: video.start,
      volume: status.value.volume,
      at: DateTime.now(),
    );
    relay.serve(video.source, video.headers);
    final facts = _facts = await relay.inspect();
    final hls = facts.kind == StreamKind.hls;
    final whole = hls && !facts.fragmented && !facts.separateSound;
    final ways = [
      // Playlists are for telephones: most read one long video.
      if (whole) ...const [
        _Way(joined: true, mime: 'video/mp2t'),
        _Way(joined: true, mime: 'video/mpeg'),
      ],
      _Way(mime: mimeOf(facts.kind)),
      if (hls) const _Way(mime: 'application/x-mpegURL'),
      // Those that judge a video by its label only want this one.
      if (!hls) const _Way(mime: 'video/mpeg'),
      if (!hls) const _Way(mime: '*'),
    ];
    _timer?.cancel();
    Object? last;
    for (final way in ways) {
      if (_closed) return;
      _way = way;
      try {
        await _give(video.start);
        if (await _begins()) {
          _timer = Timer.periodic(const Duration(seconds: 1), (_) => _look());
          return;
        }
      } on SocketException {
        rethrow;
      } catch (error) {
        last = error;
        debugPrint('dlna ${way.mime}: $error');
      }
    }
    debugPrint('dlna: every way refused, $last');
    throw CastRefusal(
      facts.separateSound ? CastReason.separateSound : CastReason.format,
    );
  }

  /// Whether the picture comes. One that stops at once has refused.
  Future<bool> _begins() async {
    final end = DateTime.now().add(patience);
    var stopped = 0;
    while (DateTime.now().isBefore(end) && !_closed) {
      String state;
      try {
        state = await _state();
      } catch (_) {
        state = '';
      }
      if (state == 'PLAYING' || state == 'PAUSED_PLAYBACK') {
        _started = true;
        return true;
      }
      if (state == 'STOPPED' || state == 'NO_MEDIA_PRESENT') {
        if (++stopped > 6) return false;
      }
      await Future<void>.delayed(const Duration(milliseconds: 700));
    }
    // Some never say that they play, and yet ask for the video.
    final asked = relay.lastAsked;
    final reading =
        asked != null &&
        DateTime.now().difference(asked) < const Duration(seconds: 6);
    _started = reading;
    return reading;
  }

  Future<void> _give(Duration start) async {
    final video = _video!;
    final facts = _facts!;
    _started = false;
    _offset = _joined && !facts.live ? start : Duration.zero;
    final address = _joined
        ? relay.joined(_self!, _offset)
        : relay.address(_self!, facts);
    final mime = _way.mime;
    // Samsung and LG refuse a video whose kind is not said.
    final about =
        '<DIDL-Lite xmlns="urn:schemas-upnp-org:metadata-1-0/DIDL-Lite/" '
        'xmlns:dc="http://purl.org/dc/elements/1.1/" '
        'xmlns:upnp="urn:schemas-upnp-org:metadata-1-0/upnp/">'
        '<item id="0" parentID="-1" restricted="1">'
        '<dc:title>${_escape(video.title)}</dc:title>'
        '<upnp:class>object.item.videoItem</upnp:class>'
        '${video.image.startsWith('http') ? '<upnp:albumArtURI>${_escape(video.image)}</upnp:albumArtURI>' : ''}'
        '<res protocolInfo="http-get:*:$mime:'
        '${CastRelay.dlnaFeatures(seekable: !_joined)}">'
        '${_escape(address)}</res></item></DIDL-Lite>';
    try {
      await _call(_transport, 'Stop');
    } catch (_) {
      // It was not playing.
    }
    try {
      await _call(_transport, 'SetAVTransportURI', {
        'CurrentURI': address,
        'CurrentURIMetaData': about,
      });
    } on HttpException {
      // Some only like the address.
      await _call(_transport, 'SetAVTransportURI', {
        'CurrentURI': address,
        'CurrentURIMetaData': '',
      });
    }
    await _playWhenReady();
    if (!_joined && !facts.live && start > Duration.zero) {
      // It only accepts to jump once it plays.
      if (!await _begins()) throw const CastRefusal(CastReason.format);
      try {
        await _jump(start);
      } catch (_) {
        // From the beginning then: better than nothing.
      }
    }
  }

  Future<void> _playWhenReady() async {
    for (var turn = 0; ; turn++) {
      try {
        await _call(_transport, 'Play', {'Speed': '1'});
        return;
      } catch (_) {
        if (turn == 5 || _closed) rethrow;
        // Still opening the address.
        await Future<void>.delayed(const Duration(milliseconds: 700));
      }
    }
  }

  Future<String> _state() async =>
      _tag(
        await _call(_transport, 'GetTransportInfo'),
        'CurrentTransportState',
      ) ??
      '';

  Future<void> _jump(Duration to) =>
      _call(_transport, 'Seek', {'Unit': 'REL_TIME', 'Target': clock(to)});

  static String clock(Duration value) {
    String two(int number) => number.toString().padLeft(2, '0');
    return '${two(value.inHours)}:${two(value.inMinutes % 60)}'
        ':${two(value.inSeconds % 60)}';
  }

  static Duration? readClock(String? text) {
    final parts = RegExp(r'^(\d+):(\d+):(\d+)').firstMatch(text ?? '');
    if (parts == null) return null;
    return Duration(
      hours: int.parse(parts[1]!),
      minutes: int.parse(parts[2]!),
      seconds: int.parse(parts[3]!),
    );
  }

  /// A television does not call: it is asked.
  Future<void> _look() async {
    if (_asking || _closed) return;
    _asking = true;
    try {
      final state = await _state();
      final about = await _call(_transport, 'GetPositionInfo');
      if (_closed) return;
      _silent = 0;
      final time = readClock(_tag(about, 'RelTime'));
      final length = readClock(_tag(about, 'TrackDuration'));
      final known = _facts!.duration > Duration.zero
          ? _facts!.duration
          : length ?? Duration.zero;
      final position = time == null ? null : _offset + time;
      final before = status.value;
      final phase = switch (state) {
        'PLAYING' => CastPhase.playing,
        'PAUSED_PLAYBACK' => CastPhase.paused,
        'TRANSITIONING' => CastPhase.loading,
        // Stopped by its own remote, or arrived at the end.
        'STOPPED' || 'NO_MEDIA_PRESENT' when _started =>
          known > Duration.zero &&
                  known - before.now < const Duration(seconds: 20)
              ? CastPhase.ended
              : CastPhase.lost,
        _ => before.phase,
      };
      if (state == 'PLAYING') _started = true;
      final over = phase == CastPhase.ended || phase == CastPhase.lost;
      status.value = before.copyWith(
        phase: phase,
        position: over ? null : position,
        duration: known,
      );
      if (over) _timer?.cancel();
    } catch (_) {
      // One question lost is nothing.
      if (++_silent > 8 && !_closed) {
        _timer?.cancel();
        status.value = status.value.copyWith(phase: CastPhase.lost);
      }
    } finally {
      _asking = false;
    }
  }

  @override
  Future<void> play() => _call(_transport, 'Play', {'Speed': '1'});

  @override
  Future<void> pause() => _call(_transport, 'Pause');

  @override
  Future<void> seek(Duration position) async {
    if (_facts?.live ?? true) return;
    status.value = status.value.copyWith(
      position: position,
      phase: _joined ? CastPhase.loading : null,
    );
    if (_joined) {
      // One long video cannot be moved: another begins at that place.
      await _give(position);
    } else {
      await _jump(position);
    }
  }

  /// The last one wanted while the television takes the one before.
  double? _louder;
  bool _tuning = false;

  @override
  Future<void> setVolume(double level) async {
    status.value = status.value.copyWith(volume: level);
    _louder = level;
    // A finger on the slider gives dozens of values a second.
    if (_tuning) return;
    _tuning = true;
    try {
      while (_louder != null && !_closed) {
        final wanted = _louder!;
        _louder = null;
        await _call(_rendering, 'SetVolume', {
          'Channel': 'Master',
          'DesiredVolume': '${(wanted * 100).round()}',
        });
      }
    } finally {
      _tuning = false;
    }
  }

  @override
  Future<void> close() async {
    if (_closed) return;
    _closed = true;
    _timer?.cancel();
    try {
      if (status.value.phase != CastPhase.lost) {
        await _call(_transport, 'Stop').timeout(const Duration(seconds: 3));
      }
    } catch (_) {
      // Off already.
    }
    _client.close(force: true);
  }
}
