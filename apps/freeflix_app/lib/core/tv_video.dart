import 'dart:async';

import 'package:flutter/services.dart';
import 'package:media_kit/media_kit.dart';

/// Whether mpv says that its output cannot take the pictures of the decoder.
bool isOutputRefused(String message) {
  final lower = message.toLowerCase();
  return lower.contains('cannot convert decoder/filter output') ||
      lower.contains('could not initialize video chain');
}

/// The picture of a television, on a surface of its own under the interface.
///
/// The video chip gives its pictures to the screen by itself: no other chip
/// touches them, so none comes late. When it does not know the format of a
/// video, the processor decodes it and mpv draws it on the same surface.
class TvVideo {
  TvVideo(
    this._player, {
    required this._isLive,
    required this._onReopened,
    this._trace = _silent,
  });

  static void _silent(String _) {}

  static const _channel = MethodChannel('app.freeflix/tv_video');

  /// The one on the screen: a video that closes late leaves the next one alone.
  static TvVideo? _shown;

  final Player _player;
  final void Function(String) _trace;

  /// A live stream is joined where it is, not where it was.
  final bool Function() _isLive;

  /// The video was opened again: its subtitles and its language are to be
  /// chosen again.
  final void Function() _onReopened;
  final _ready = Completer<bool>();
  StreamSubscription<VideoParams>? _paramsSub;
  StreamSubscription<PlayerLog>? _logSub;

  /// The surface as mpv wants it named; 0 while there is none.
  int _wid = 0;
  (int, int) _surface = (0, 0);

  /// The video to open again once the new surface is there, and whether it was
  /// playing.
  (Media, bool)? _again;

  /// Size of the video as it must be seen.
  (int, int) _seen = (0, 0);

  bool _direct = true;
  bool _closed = false;

  /// The chip decodes, but its pictures never reached the screen.
  bool _refused = false;

  /// Went back to the chip after a video it did not know.
  bool _returned = false;
  int _blank = 0;

  /// One change of the output at a time.
  Future<void> _turn = Future.value();

  /// Whether the video chip feeds the screen by itself.
  bool get direct => _direct && _wid != 0;

  /// False when this television has no such surface.
  Future<bool> open() async {
    _shown = this;
    _channel.setMethodCallHandler(_onCall);
    _logSub = _player.stream.log.listen(_onLog);
    try {
      await _set(const {
        'vo': 'null',
        'opengl-es': 'yes',
        'gpu-context': 'android',
        'force-window': 'yes',
        'sub-use-margins': 'no',
        'sub-font-provider': 'none',
        'hwdec-codecs': 'h264,hevc,mpeg4,mpeg2video,vp8,vp9,av1',
      });
      await _channel.invokeMethod<void>('open');
      final found = await _ready.future.timeout(
        const Duration(seconds: 4),
        onTimeout: () => false,
      );
      if (!found) await close();
      return found;
    } catch (_) {
      await close();
      return false;
    }
  }

  Future<void> close() async {
    if (_closed) return;
    _closed = true;
    _wid = 0;
    await _paramsSub?.cancel();
    await _logSub?.cancel();
    if (_shown != this) return;
    _shown = null;
    _channel.setMethodCallHandler(null);
    try {
      await _channel.invokeMethod<void>('close');
    } catch (_) {
      // Nothing was open.
    }
  }

  Future<void> _onCall(MethodCall call) async {
    if (_closed) return;
    final told = (call.arguments as Map).cast<String, int>();
    final size = (told['width'] ?? 0, told['height'] ?? 0);
    switch (call.method) {
      case 'surface':
        final wid = told['wid'] ?? 0;
        _wid = wid;
        _surface = size;
        _trace('tv surface $wid $_surfaceSize');
        await _next(wid == 0 ? _detach : _attach);
        if (!_ready.isCompleted) _ready.complete(wid != 0);
        _paramsSub ??= _player.stream.videoParams.listen(_measure);
      case 'resized':
        if (size == _surface) return;
        _surface = size;
        if (!_direct && _wid != 0) {
          await _next(() => _set({'android-surface-size': _surfaceSize}));
        }
    }
  }

  Future<void> _next(Future<void> Function() change) {
    return _turn = _turn.then((_) async {
      try {
        await change();
      } catch (_) {
        // The next change tries again; the sound goes on.
      }
    });
  }

  String get _surfaceSize => '${_surface.$1}x${_surface.$2}';

  Future<void> _set(Map<String, String> properties) async {
    final platform = _player.platform;
    if (platform is! NativePlayer) return;
    for (final MapEntry(:key, :value) in properties.entries) {
      await platform.setProperty(key, value);
    }
  }

  Future<String> _get(String name) async {
    final platform = _player.platform;
    return platform is NativePlayer ? platform.getProperty(name) : '';
  }

  /// The order matters: mpv takes the surface when the output is created, and
  /// the decoder takes it from the output.
  Future<void> _attach() async {
    if (_closed || _wid == 0) return;
    await _set(const {'vid': 'no', 'vo': 'null'});
    await _set({
      'android-surface-size': _surfaceSize,
      'wid': '$_wid',
      'hwdec': _direct ? 'mediacodec' : 'auto-safe',
      'vo': _direct ? 'mediacodec_embed' : 'gpu',
      'vid': 'auto',
    });
    final again = _again;
    _again = null;
    // Another video may have been asked for meanwhile.
    if (again == null || _player.state.playlist.medias.isNotEmpty) return;
    final (media, playing) = again;
    await _player.open(media, play: playing);
    _onReopened();
  }

  Future<void> _detach() => _set(const {'vid': 'no', 'vo': 'null', 'wid': '0'});

  Future<void> _measure(VideoParams params) => _next(() async {
    final (width, height) = switch (params.rotate) {
      90 || 270 => (params.dh ?? 0, params.dw ?? 0),
      _ => (params.dw ?? 0, params.dh ?? 0),
    };
    if (_closed || width <= 0 || height <= 0) return;
    _blank = 0;
    if (_wid == 0) return;
    // Known at once: the pictures of the chip never leave it.
    final chip = (await _get('hwdec-current')).startsWith('mediacodec');
    if (chip != _direct && !(chip && _refused)) {
      _returned = chip;
      await _change(direct: chip, size: (width, height));
    } else if ((width, height) != _seen) {
      _seen = (width, height);
      await _resize('size');
    }
  });

  /// Changing the output under a video that plays loses what was read ahead,
  /// and a chip told to jump before its first picture may never answer. So the
  /// video is opened again, on a new surface that comes with [_onCall].
  Future<void> _change({required bool direct, (int, int)? size}) async {
    _trace('tv ${direct ? 'chip to screen' : 'drawn by mpv'}');
    _direct = direct;
    _seen = size ?? _seen;
    _blank = 0;
    final Playlist(:medias, :index) = _player.state.playlist;
    final media = medias.elementAtOrNull(index);
    if (media != null) {
      final reached = _player.state.position;
      final start = media.start ?? Duration.zero;
      // Just opened: not a second of it is to be lost.
      final early = reached - start < const Duration(seconds: 5);
      _again = (
        Media(
          media.uri,
          extras: media.extras,
          httpHeaders: media.httpHeaders,
          start: _isLive() || early ? media.start : reached,
        ),
        _player.state.playing,
      );
      await _player.stop();
    }
    await _detach();
    _wid = 0;
    await _resize('renew');
  }

  /// The chip does not know this format: the processor takes over at once. The
  /// player only tells it in its log.
  void _onLog(PlayerLog log) {
    if (!direct || !isOutputRefused(log.text)) return;
    unawaited(
      _next(() async {
        if (!_direct || _wid == 0) return;
        // Twice is enough: never from one to the other without end.
        _refused = _returned;
        final size = (
          int.tryParse(await _get('video-dec-params/dw')) ?? 0,
          int.tryParse(await _get('video-dec-params/dh')) ?? 0,
        );
        await _change(direct: false, size: size.$1 > 0 ? size : null);
      }),
    );
  }

  /// To be asked now and then while the video plays: a sound without its
  /// picture means that the chip and this surface do not get along.
  Future<void> check() async {
    if (_closed || !direct) return;
    if (await _get('vo-configured') == 'yes') {
      _blank = 0;
      return;
    }
    if (++_blank < 2) return;
    await _next(() async {
      if (!_direct) return;
      _refused = (await _get('hwdec-current')).startsWith('mediacodec');
      await _change(direct: false);
    });
  }

  Future<void> _resize(String how) => _channel.invokeMethod<void>(how, {
    'width': _seen.$1,
    'height': _seen.$2,
    'drawn': !_direct,
  });
}
