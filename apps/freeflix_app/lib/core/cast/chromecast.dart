import 'dart:async';
import 'dart:convert';
import 'dart:io';
import 'dart:typed_data';

import 'package:flutter/foundation.dart';

import 'relay.dart';
import 'screen.dart';

/// One message of the Cast protocol: five short fields around a JSON text.
@immutable
class CastMessage {
  const CastMessage(this.source, this.target, this.channel, this.text);

  final String source;
  final String target;
  final String channel;
  final String text;

  Uint8List encode() {
    final out = BytesBuilder();
    void number(int value) {
      var left = value;
      while (left > 0x7f) {
        out.addByte(left & 0x7f | 0x80);
        left >>= 7;
      }
      out.addByte(left);
    }

    void field(int index, String value) {
      final bytes = utf8.encode(value);
      out.addByte(index << 3 | 2);
      number(bytes.length);
      out.add(bytes);
    }

    // Version 1.0, and a text payload.
    out.add(const [1 << 3, 0]);
    field(2, source);
    field(3, target);
    field(4, channel);
    out.add(const [5 << 3, 0]);
    field(6, text);
    final body = out.takeBytes();
    return Uint8List.fromList([
      ...Uint8List(4)..buffer.asByteData().setUint32(0, body.length),
      ...body,
    ]);
  }

  static CastMessage decode(Uint8List body) {
    var at = 0;
    int number() {
      var value = 0;
      for (var shift = 0; ; shift += 7) {
        final byte = body[at++];
        value |= (byte & 0x7f) << shift;
        if (byte < 0x80) return value;
      }
    }

    final fields = <int, String>{};
    while (at < body.length) {
      final tag = number();
      if (tag & 7 == 2) {
        final size = number();
        fields[tag >> 3] = utf8.decode(
          Uint8List.sublistView(body, at, at + size),
          allowMalformed: true,
        );
        at += size;
      } else {
        number();
      }
    }
    return CastMessage(
      fields[2] ?? '',
      fields[3] ?? '',
      fields[4] ?? '',
      fields[6] ?? '',
    );
  }
}

/// Chromecast, Google TV, Android TV, and the televisions with "Chromecast
/// built-in".
class Chromecast implements CastScreen {
  Chromecast(this.device, this.relay);

  final CastDevice device;
  final CastRelay relay;

  static const _connection = 'urn:x-cast:com.google.cast.tp.connection';
  static const _heartbeat = 'urn:x-cast:com.google.cast.tp.heartbeat';
  static const _receiver = 'urn:x-cast:com.google.cast.receiver';
  static const _media = 'urn:x-cast:com.google.cast.media';

  /// The player that every Chromecast has.
  static const _player = 'CC1AD845';
  static const _self = 'sender-freeflix';

  @override
  final ValueNotifier<CastStatus> status = ValueNotifier(const CastStatus());

  SecureSocket? _socket;
  Timer? _pulse;
  DateTime _heard = DateTime.now();
  final _waiting = <int, Completer<Map<String, dynamic>>>{};
  final _received = BytesBuilder(copy: false);
  int _request = 0;
  String? _session;
  String? _transport;
  int? _mediaSession;
  bool _closed = false;

  @override
  Future<void> connect() async {
    final socket = await SecureSocket.connect(
      device.host,
      device.port,
      // Each Chromecast signs its own certificate.
      onBadCertificate: (_) => true,
      timeout: const Duration(seconds: 8),
    );
    socket.setOption(SocketOption.tcpNoDelay, true);
    _socket = socket;
    socket.listen(_hear, onError: (_) => _gone(), onDone: _gone);
    _heard = DateTime.now();
    _send('receiver-0', _connection, {'type': 'CONNECT'});
    _pulse = Timer.periodic(const Duration(seconds: 5), (_) => _beat());
    final launched = await _ask('receiver-0', _receiver, {
      'type': 'LAUNCH',
      'appId': _player,
    }, patience: const Duration(seconds: 25));
    _follow(launched);
    // It may first say that the player is on its way.
    for (var turn = 0; _transport == null && turn < 20; turn++) {
      await Future<void>.delayed(const Duration(milliseconds: 500));
      _follow(await _ask('receiver-0', _receiver, {'type': 'GET_STATUS'}));
    }
    if (_transport == null) throw const CastRefusal(CastReason.unreachable);
    _send(_transport!, _connection, {'type': 'CONNECT'});
  }

  void _beat() {
    if (DateTime.now().difference(_heard) > const Duration(seconds: 20)) {
      _gone();
      return;
    }
    _send('receiver-0', _heartbeat, {'type': 'PING'});
    final phase = status.value.phase;
    if (_mediaSession != null &&
        phase != CastPhase.ended &&
        phase != CastPhase.failed) {
      _order({'type': 'GET_STATUS'});
    }
  }

  void _send(String target, String channel, Map<String, dynamic> message) {
    try {
      _socket?.add(
        CastMessage(_self, target, channel, jsonEncode(message)).encode(),
      );
    } catch (_) {
      _gone();
    }
  }

  Future<Map<String, dynamic>> _ask(
    String target,
    String channel,
    Map<String, dynamic> message, {
    Duration patience = const Duration(seconds: 10),
  }) {
    final id = ++_request;
    final answer = _waiting[id] = Completer<Map<String, dynamic>>();
    _send(target, channel, {...message, 'requestId': id});
    return answer.future
        .timeout(patience)
        .whenComplete(() => _waiting.remove(id));
  }

  /// To the video itself. A refusal changes nothing: the status tells.
  void _order(Map<String, dynamic> message) {
    final transport = _transport;
    if (transport == null || _mediaSession == null) return;
    _send(transport, _media, {
      ...message,
      'mediaSessionId': _mediaSession,
      'requestId': ++_request,
    });
  }

  void _hear(Uint8List data) {
    _heard = DateTime.now();
    _received.add(data);
    var all = _received.takeBytes();
    while (all.length >= 4) {
      final size = ByteData.sublistView(all).getUint32(0);
      if (all.length < size + 4) break;
      final body = Uint8List.sublistView(all, 4, size + 4);
      all = Uint8List.sublistView(all, size + 4);
      try {
        _understand(CastMessage.decode(body));
      } catch (error) {
        debugPrint('chromecast: $error');
      }
    }
    _received.add(Uint8List.fromList(all));
  }

  void _understand(CastMessage message) {
    if (message.channel == _heartbeat) {
      if (message.text.contains('PING')) {
        _send(message.source, _heartbeat, {'type': 'PONG'});
      }
      return;
    }
    if (message.text.isEmpty) return;
    final said = jsonDecode(message.text) as Map<String, dynamic>;
    final type = said['type'];
    if (message.channel == _connection) {
      // Somebody else took the television, or its player closed.
      if (type == 'CLOSE' && message.source == _transport) _gone();
      return;
    }
    final waiting = _waiting[said['requestId']];
    if (type == 'RECEIVER_STATUS') _follow(said);
    if (type == 'MEDIA_STATUS') _watch(said);
    if (waiting != null && !waiting.isCompleted) waiting.complete(said);
  }

  void _follow(Map<String, dynamic> said) {
    final state = said['status'];
    if (state is! Map) return;
    final level = state['volume'] is Map ? state['volume']['level'] : null;
    if (level is num && !_closed) {
      status.value = status.value.copyWith(volume: level.toDouble());
    }
    final applications = state['applications'];
    if (applications is! List) return;
    for (final application in applications) {
      if (application is Map && application['appId'] == _player) {
        _session = application['sessionId'] as String?;
        _transport = application['transportId'] as String?;
        return;
      }
    }
    // Another application is now on the television.
    if (_mediaSession != null && applications.isNotEmpty) _gone();
  }

  void _watch(Map<String, dynamic> said) {
    final list = said['status'];
    if (list is! List || list.isEmpty || _closed) return;
    final state = list.first as Map<String, dynamic>;
    _mediaSession = state['mediaSessionId'] as int? ?? _mediaSession;
    final media = state['media'];
    final length = media is Map ? media['duration'] : null;
    final time = state['currentTime'];
    final phase = switch (state['playerState']) {
      'PLAYING' => CastPhase.playing,
      'PAUSED' => CastPhase.paused,
      'BUFFERING' || 'LOADING' => CastPhase.loading,
      'IDLE' => switch (state['idleReason']) {
        'FINISHED' => CastPhase.ended,
        'ERROR' => CastPhase.failed,
        'CANCELLED' || 'INTERRUPTED' => CastPhase.loading,
        _ => status.value.phase,
      },
      _ => status.value.phase,
    };
    status.value = status.value.copyWith(
      phase: phase,
      // An idle player says zero: keep where it was.
      position: time is num && state['playerState'] != 'IDLE'
          ? _seconds(time)
          : null,
      duration: length is num && length > 0 ? _seconds(length) : null,
    );
  }

  static Duration _seconds(num value) =>
      Duration(milliseconds: (value * 1000).round());

  void _gone() {
    if (_closed || status.value.phase == CastPhase.lost) return;
    _pulse?.cancel();
    _socket?.destroy();
    for (final waiting in _waiting.values.toList()) {
      if (!waiting.isCompleted) {
        waiting.completeError(const CastRefusal(CastReason.unreachable));
      }
    }
    status.value = status.value.copyWith(phase: CastPhase.lost);
  }

  @override
  Future<void> load(CastVideo video) async {
    status.value = CastStatus(
      phase: CastPhase.loading,
      position: video.start,
      volume: status.value.volume,
      at: DateTime.now(),
    );
    relay.serve(video.source, video.headers);
    final facts = await relay.inspect();
    // It has no player for these.
    if (facts.kind == StreamKind.transport ||
        facts.kind == StreamKind.matroska) {
      throw const CastRefusal(CastReason.format);
    }
    final hls = facts.kind == StreamKind.hls;
    final answer = await _ask(_transport!, _media, {
      'type': 'LOAD',
      'sessionId': _session,
      'autoplay': true,
      if (!facts.live) 'currentTime': video.start.inMilliseconds / 1000,
      'media': {
        'contentId': relay.address(_socket!.address, facts),
        'contentType': mimeOf(facts.kind),
        'streamType': facts.live ? 'LIVE' : 'BUFFERED',
        if (facts.duration > Duration.zero)
          'duration': facts.duration.inMilliseconds / 1000,
        if (hls) ...{
          'hlsSegmentFormat': facts.fragmented ? 'fmp4' : 'ts',
          'hlsVideoSegmentFormat': facts.fragmented ? 'fmp4' : 'mpeg2_ts',
        },
        'metadata': {
          'metadataType': 0,
          'title': video.title,
          'subtitle': video.subtitle,
          'images': [
            if (video.image.startsWith('http')) {'url': video.image},
          ],
        },
      },
    }, patience: const Duration(seconds: 40));
    if (answer['type'] != 'MEDIA_STATUS') {
      throw const CastRefusal(CastReason.format);
    }
  }

  @override
  Future<void> play() async => _order({'type': 'PLAY'});

  @override
  Future<void> pause() async => _order({'type': 'PAUSE'});

  @override
  Future<void> seek(Duration position) async {
    status.value = status.value.copyWith(position: position);
    _order({
      'type': 'SEEK',
      'currentTime': position.inMilliseconds / 1000,
      'resumeState': 'PLAYBACK_START',
    });
  }

  @override
  Future<void> setVolume(double level) async {
    status.value = status.value.copyWith(volume: level);
    _send('receiver-0', _receiver, {
      'type': 'SET_VOLUME',
      'volume': {'level': level},
      'requestId': ++_request,
    });
  }

  @override
  Future<void> close() async {
    if (_closed) return;
    _closed = true;
    _pulse?.cancel();
    final socket = _socket;
    if (socket != null && status.value.phase != CastPhase.lost) {
      _send('receiver-0', _receiver, {
        'type': 'STOP',
        'sessionId': _session,
        'requestId': ++_request,
      });
      try {
        await socket.flush().timeout(const Duration(seconds: 2));
      } catch (_) {
        // The television is gone already.
      }
    }
    socket?.destroy();
  }
}
