import 'dart:async';

import 'package:flutter/foundation.dart';

/// `connecting` lasts until the television answers, or until its browser opens
/// the page.
enum CastPhase { connecting, loading, playing, paused, ended, failed, lost }

/// What the television says of itself.
@immutable
class CastStatus {
  const CastStatus({
    this.phase = CastPhase.connecting,
    this.position = Duration.zero,
    this.duration = Duration.zero,
    this.volume,
    this.at,
  });

  final CastPhase phase;
  final Duration position;

  /// Zero for a live stream, or while it is not known.
  final Duration duration;

  /// From 0 to 1, null when the television does not say.
  final double? volume;

  /// When [position] was true.
  final DateTime? at;

  /// The television only speaks now and then: the time goes on in between.
  Duration get now {
    final since = at;
    if (phase != CastPhase.playing || since == null) return position;
    final value = position + DateTime.now().difference(since);
    return duration > Duration.zero && value > duration ? duration : value;
  }

  CastStatus copyWith({
    CastPhase? phase,
    Duration? position,
    Duration? duration,
    double? volume,
  }) => CastStatus(
    phase: phase ?? this.phase,
    position: position ?? now,
    duration: duration ?? this.duration,
    volume: volume ?? this.volume,
    at: DateTime.now(),
  );
}

@immutable
class CastVideo {
  const CastVideo({
    required this.source,
    required this.title,
    this.headers = const {},
    this.subtitle = '',
    this.image = '',
    this.start = Duration.zero,
  });

  /// Address of a stream, or path of a file.
  final String source;
  final Map<String, String> headers;
  final String title;
  final String subtitle;
  final String image;
  final Duration start;
}

/// The television understands, but cannot play this very video.
class CastRefusal implements Exception {
  const CastRefusal(this.reason);

  final CastReason reason;
}

enum CastReason { format, separateSound, unreachable }

/// A television found on the network.
@immutable
class CastDevice {
  const CastDevice({
    required this.name,
    required this.host,
    required this.port,
    this.model = '',
    this.dlna,
  });

  final String name;
  final String model;
  final String host;
  final int port;

  /// Where a DLNA television takes its orders; null for a Chromecast.
  final DlnaServices? dlna;

  String get id => '$host:$port';
}

@immutable
class DlnaServices {
  const DlnaServices({required this.transport, this.volume});

  final Uri transport;
  final Uri? volume;
}

/// Something that plays a video elsewhere than here.
abstract class CastScreen {
  ValueListenable<CastStatus> get status;

  Future<void> connect();
  Future<void> load(CastVideo video);
  Future<void> play();
  Future<void> pause();
  Future<void> seek(Duration position);
  Future<void> setVolume(double level);

  /// Stop the video and let the television go.
  Future<void> close();
}
