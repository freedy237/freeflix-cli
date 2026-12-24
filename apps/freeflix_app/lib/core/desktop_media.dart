import 'dart:async';
import 'dart:io';

import 'package:dbus/dbus.dart';
import 'package:window_manager/window_manager.dart';

import '../src/rust/api/controls.dart';
import 'picture_in_picture.dart';

/// What the player shows, for the media controls of the system.
class NowPlaying {
  const NowPlaying({
    required this.playing,
    required this.title,
    this.subtitle = '',
    this.image = '',
    this.duration = Duration.zero,
    this.next = false,
    this.previous = false,
  });

  final bool playing;
  final String title;
  final String subtitle;
  final String image;

  /// Zero for a live stream, which cannot be moved.
  final Duration duration;
  final bool next;
  final bool previous;
}

/// FreeFlix among the players of the desktop: its media panel, its lock screen
/// and the media keys of the keyboard. Linux is asked directly (MPRIS), Windows
/// and macOS through the core. Exists only while a video is open; the buttons
/// go through [onSystemCommand].
class DesktopMedia {
  DesktopMedia._();

  static DBusClient? _client;
  static _MediaObject? _object;
  static Future<void>? _opening;

  static Future<void> update(
    NowPlaying now,
    Duration Function() position,
  ) async {
    if (Platform.isWindows || Platform.isMacOS) {
      _shown = now;
      _position = position;
      _listener ??= mediaCommands().listen(_obey, onError: (_) {});
      _show(position());
      return;
    }
    if (!Platform.isLinux) return;
    try {
      _MediaObject.now = now;
      _MediaObject.position = position;
      await (_opening ??= _open());
      await _object?.tell();
    } catch (_) {
      // A desktop without D-Bus plays videos all the same.
    }
  }

  static StreamSubscription<MediaCommand>? _listener;
  static NowPlaying? _shown;
  static Duration Function()? _position;

  static void _show(Duration at) {
    final now = _shown;
    if (now == null) return;
    showMedia(
      playing: now.playing,
      title: now.title,
      subtitle: now.subtitle,
      image: now.image,
      position: at.inMilliseconds / 1000,
      duration: now.duration.inMilliseconds / 1000,
    );
  }

  static void _obey(MediaCommand command) {
    final time = Duration(milliseconds: (command.seconds * 1000).round());
    if (command.name != 'move') {
      onSystemCommand?.call(command.name, time);
      return;
    }
    final to = (_position?.call() ?? Duration.zero) + time;
    onSystemCommand?.call('seek', to.isNegative ? Duration.zero : to);
  }

  static Future<void> _open() async {
    final client = _client = DBusClient.session();
    final object = _object = _MediaObject();
    await client.registerObject(object);
    await client.requestName(
      // Two windows must not fight for one name.
      'org.mpris.MediaPlayer2.freeflix.instance$pid',
      flags: {DBusRequestNameFlag.doNotQueue},
    );
  }

  /// The time jumped: the bar of the desktop would go on from the old place.
  static void moved(Duration position) {
    _show(position);
    if (_client == null) return;
    unawaited(_object?.seeked(position).catchError((_) {}));
  }

  static Future<void> close() async {
    if (_shown != null) {
      _shown = null;
      hideMedia();
      return;
    }
    final client = _client;
    _client = null;
    _object = null;
    _opening = null;
    try {
      await client?.close();
    } catch (_) {
      // Already gone.
    }
  }
}

class _MediaObject extends DBusObject {
  _MediaObject() : super(DBusObjectPath('/org/mpris/MediaPlayer2'));

  static const _root = 'org.mpris.MediaPlayer2';
  static const _player = 'org.mpris.MediaPlayer2.Player';

  static NowPlaying now = const NowPlaying(playing: false, title: '');
  static Duration Function() position = () => Duration.zero;

  static final _track = DBusObjectPath('/app/freeflix/video');

  bool get _movable => now.duration > Duration.zero;

  Map<String, DBusValue> get _about => {
    'CanQuit': const DBusBoolean(false),
    'CanRaise': const DBusBoolean(true),
    'HasTrackList': const DBusBoolean(false),
    'Identity': const DBusString('FreeFlix CLI App'),
    'DesktopEntry': const DBusString('app.freeflix.freeflix_app'),
    'SupportedUriSchemes': DBusArray.string(const []),
    'SupportedMimeTypes': DBusArray.string(const []),
  };

  Map<String, DBusValue> get _state => {
    'PlaybackStatus': DBusString(now.playing ? 'Playing' : 'Paused'),
    'Rate': const DBusDouble(1),
    'MinimumRate': const DBusDouble(1),
    'MaximumRate': const DBusDouble(1),
    'Metadata': DBusDict.stringVariant({
      'mpris:trackid': _track,
      'xesam:title': DBusString(now.title),
      if (now.subtitle.isNotEmpty)
        'xesam:artist': DBusArray.string([now.subtitle]),
      if (now.image.startsWith('http')) 'mpris:artUrl': DBusString(now.image),
      if (_movable) 'mpris:length': DBusInt64(now.duration.inMicroseconds),
    }),
    'CanGoNext': DBusBoolean(now.next),
    'CanGoPrevious': DBusBoolean(now.previous),
    'CanPlay': const DBusBoolean(true),
    'CanPause': const DBusBoolean(true),
    'CanSeek': DBusBoolean(_movable),
    'CanControl': const DBusBoolean(true),
  };

  Map<String, DBusValue> _sent = {};

  /// Only what changed.
  Future<void> tell() async {
    final state = _state;
    final changed = {
      for (final MapEntry(:key, :value) in state.entries)
        if (_sent[key] != value) key: value,
    };
    _sent = state;
    if (changed.isEmpty) return;
    await emitPropertiesChanged(_player, changedProperties: changed);
  }

  Future<void> seeked(Duration position) =>
      emitSignal(_player, 'Seeked', [DBusInt64(position.inMicroseconds)]);

  Map<String, DBusValue> _all(String interface) => switch (interface) {
    _root => _about,
    _player => {..._state, 'Position': DBusInt64(position().inMicroseconds)},
    _ => const {},
  };

  @override
  Future<DBusMethodResponse> getProperty(String interface, String name) async {
    final value = _all(interface)[name];
    return value == null
        ? DBusMethodErrorResponse.unknownProperty()
        : DBusGetPropertyResponse(value);
  }

  @override
  Future<DBusMethodResponse> getAllProperties(String interface) async =>
      DBusGetAllPropertiesResponse(_all(interface));

  @override
  Future<DBusMethodResponse> handleMethodCall(DBusMethodCall call) async {
    void ask(String name, [Duration to = Duration.zero]) =>
        onSystemCommand?.call(name, to);
    Duration micros(int index) =>
        Duration(microseconds: call.values[index].asInt64());
    if (call.interface == _root && call.name == 'Raise') {
      await windowManager.show();
      await windowManager.focus();
      return DBusMethodSuccessResponse();
    }
    if (call.interface != _player) {
      return DBusMethodErrorResponse.unknownInterface();
    }
    switch (call.name) {
      case 'Play':
        ask('play');
      case 'Pause' || 'Stop':
        ask('pause');
      case 'PlayPause':
        ask('toggle');
      case 'Next':
        ask('next');
      case 'Previous':
        ask('previous');
      case 'Seek' when call.values.length == 1:
        final to = position() + micros(0);
        ask('seek', to.isNegative ? Duration.zero : to);
      case 'SetPosition' when call.values.length == 2:
        ask('seek', micros(1));
      default:
        return DBusMethodErrorResponse.unknownMethod();
    }
    return DBusMethodSuccessResponse();
  }

  @override
  List<DBusIntrospectInterface> introspect() => [
    for (final (name, methods) in const [
      (_root, ['Raise']),
      (_player, ['Play', 'Pause', 'PlayPause', 'Stop', 'Next', 'Previous']),
    ])
      DBusIntrospectInterface(
        name,
        methods: [for (final method in methods) DBusIntrospectMethod(method)],
        properties: [
          for (final MapEntry(:key, :value) in _all(name).entries)
            DBusIntrospectProperty(
              key,
              value.signature,
              access: DBusPropertyAccess.read,
            ),
        ],
      ),
  ];
}
