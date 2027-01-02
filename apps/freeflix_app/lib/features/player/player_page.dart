import 'dart:async';
import 'dart:convert';
import 'dart:io';
import 'dart:math' as math;
import 'dart:ui' as ui;

import 'package:flutter/services.dart';
import 'package:material_ui/material_ui.dart';
import 'package:go_router/go_router.dart';
import 'package:media_kit/media_kit.dart';
import 'package:shared_preferences/shared_preferences.dart';
import 'package:media_kit_video/media_kit_video.dart';
import 'package:window_manager/window_manager.dart';

import '../../core/cache.dart';
import '../../core/viewer_place.dart';
import '../../core/desktop_media.dart';
import '../../core/device.dart';
import '../../core/memory.dart';
import '../../core/next_ahead.dart';
import '../../core/next_season.dart';
import '../../core/i18n.dart';
import '../../core/local_episodes.dart';
import '../../core/error_text.dart';
import '../../core/facts.dart' show subtitleLanguage;
import '../../core/folders.dart' show picturesFolder;
import '../../core/picture_in_picture.dart';
import '../../core/broadcasters.dart';
import '../../core/playback_session.dart';
import '../../core/poster_provider.dart';
import '../../core/screen_controls.dart';
import '../../design/tokens.dart';
import '../../design/touches.dart';
import '../../design/poster.dart';
import '../../core/clock.dart';
import '../../core/test_session.dart';
import '../../src/rust/api/elsewhere.dart';
import '../../src/rust/api/skip.dart';
import '../../core/anilist_link.dart';
import '../../core/bitrate.dart';
import '../../core/cast/screen.dart';
import '../../core/cast/session.dart';
import 'cast_view.dart';
import '../../core/data_usage.dart';
import '../../core/give_way.dart';
import '../../core/prefs.dart';
import '../../core/preload.dart';
import '../../core/watching.dart';
import '../../core/link_ahead.dart';
import '../../core/live_players.dart';
import '../../core/network.dart';
import '../../core/pilot.dart' hide Step;
import '../../core/pilot.dart' as pilot show Step;
import '../../core/quality_guard.dart';
import '../../core/start_quality.dart';
import '../../core/segments.dart';
import '../../core/series_memory.dart';
import '../../core/stream_errors.dart';
import '../../core/tv_video.dart';
import '../../src/rust/api/downloads.dart';
import '../../src/rust/api/anilist_sync.dart';
import '../../src/rust/api/media.dart';
import '../../src/rust/api/sidecar.dart';
import '../../src/rust/api/subtitles.dart';
import '../../src/rust/api/state.dart';
import '../../src/rust/api/stats.dart';

class PlayerPage extends StatefulWidget {
  const PlayerPage({
    super.key,
    required this.url,
    required this.title,
    this.headersJson = '',
    this.sessionId = '',
    this.local,
    this.localSource = '',
    this.otherLanguage = '',
  });

  final String url;
  final String title;
  final String headersJson;
  final String sessionId;

  /// Series, season and episode of a downloaded file, and its source.
  final PlaybackMetadata? local;
  final String localSource;

  /// Language the page that opened the player can look for, "fr" or "en",
  /// when nothing can be played here. The player then closes with it.
  final String otherLanguage;

  @override
  State<PlayerPage> createState() => _PlayerPageState();
}

/// Where another quality begins: after the piece being read, at the picture on
/// the screen, or in place of the piece that is waited for.
enum _From { next, seen, waited }

const _traceEnabled = bool.fromEnvironment('PLAYER_TRACE');

/// Timings of the start of a video, with --dart-define=PLAYER_TRACE=true.
void _trace(String step) {
  if (_traceEnabled) {
    debugPrint('[player] ${DateTime.now().toIso8601String()} $step');
  }
}

/// One way to watch: a quality served by one player. Without a variant, the
/// player adapts (or only has one quality).
class _QualityChoice {
  const _QualityChoice({
    required this.player,
    required this.name,
    required this.stream,
    this.variant,
    this.height = 0,
    this.readyUrl = '',
  });

  final int player;
  final String name;
  final StreamResult stream;
  final StreamVariant? variant;
  final int height;

  /// Copy of its playlist kept on this device, which starts faster.
  final String readyUrl;

  _QualityChoice ready(String url) => _QualityChoice(
    player: player,
    name: name,
    stream: stream,
    variant: variant,
    height: height,
    readyUrl: url,
  );

  String get url => variant?.url ?? stream.url;

  String get openUrl => readyUrl.isEmpty ? url : readyUrl;
}

class _ResolvedPlayer {
  const _ResolvedPlayer(
    this.index, {
    this.stream,
    this.variants = const [],
    this.probe,
    this.error,
  });

  final int index;
  final StreamResult? stream;
  final List<StreamVariant> variants;
  final StreamProbe? probe;
  final String? error;
}

class _PlayerPageState extends State<PlayerPage>
    with WindowListener, WidgetsBindingObserver {
  late final Player _player;

  /// Null while a television shows the video by its own way, see [_tv].
  VideoController? _controller;
  TvVideo? _tv;
  StreamSubscription<String>? _errorSub;
  StreamSubscription<bool>? _completedSub;
  Timer? _advanceTimer;
  Timer? _progressTimer;
  bool _savingProgress = false;
  bool _subtitleBusy = false;

  /// The search under way, and the episode it is for.
  (String, Future<void>)? _nextLookup;

  /// The last one was cut, which is not the same as finding nothing.
  bool _nextFailed = false;
  DateTime _nextAsked = DateTime(0);
  SubtitleOption? _selectedSubtitle;
  NextEpisode? _nextEpisode;

  /// A downloaded video: what it is, its file, and the episodes beside it.
  late PlaybackMetadata? _local = widget.local;
  late String _localSource = widget.localSource;
  late String _file = widget.url;
  List<DownloadJob> _files = const [];

  /// After the last downloaded episode, the next ones are played online.
  bool _leftFile = false;

  /// What is being watched, online or from the disk.
  PlaybackMetadata get _about => _local ?? _metadata;
  String get _aboutSource => _local == null ? _source : _localSource;

  /// It has a place in the history: a file only when its page is known.
  bool get _tracked =>
      _about.resumable &&
      !_isLive &&
      (_local == null || (_about.seriesUrl.isNotEmpty && _isFile));
  String? _error;
  String? _status;
  Map<String, String> _headers = const {};

  /// Every quality found so far, over all the players of this title.
  final ValueNotifier<List<_QualityChoice>> _qualities = ValueNotifier(
    const [],
  );
  final ValueNotifier<bool> _exploring = ValueNotifier(false);
  _QualityChoice? _choice;
  bool _switching = false;

  /// Height picked by hand, asked again for the next videos (0: automatic).
  int _preferredHeight = 0;

  /// Language of the subtitles in use, looked for again at the next episode.
  String _subtitleLanguage = '';

  /// Seconds before the next episode starts by itself.
  static const _countdownFrom = 8;
  int? _nextCountdown;
  StreamSubscription<Duration>? _segmentSub;

  /// Opening, recap and credits of the episode, and the one being shown.
  final _parts = SegmentFollower();

  /// Length of the video these parts were found for, in seconds.
  double _partsLength = 0;
  final ValueNotifier<SkipSegment?> _segment = ValueNotifier(null);
  Timer? _countdownTimer;
  String _masterUrl = '';
  String _currentUrl = '';

  /// ClearKey of the current CENC DASH stream, empty for clear/HLS streams.
  String _decryptionKey = '';
  String _title = '';
  List<PlayOption> _players = const [];
  String _source = '';

  /// The channel of a live session: refreshed links stay on that channel.
  String _liveLabel = '';
  int _attemptIndex = -1;
  final Set<int> _failedPlayers = {};
  int _token = 0;
  bool _trying = false;
  bool _hasPlayed = false;
  bool _watchRecorded = false;
  String? _attemptError;

  /// A decoder that did not open, for the link being tried.
  String? _codecDoubt;
  Completer<String?>? _attemptWatcher;
  PlaybackMetadata _metadata = emptyPlaybackMetadata;
  late Future<void> _cacheReady;
  bool _playerReleased = false;
  bool _mini = false;
  bool _miniBusy = false;
  bool _fullscreen = false;
  bool _wasMaximized = false;
  Size? _restoreSize;
  Offset? _restorePosition;

  bool get _supportsMiniWindow =>
      Platform.isLinux || Platform.isMacOS || Platform.isWindows;

  bool _portrait = false;

  Future<void> _applyOrientation() => SystemChrome.setPreferredOrientations(
    _portrait
        ? const [DeviceOrientation.portraitUp]
        : const [
            DeviceOrientation.landscapeLeft,
            DeviceOrientation.landscapeRight,
          ],
  );

  /// Works even when the rotation of the phone is locked.
  Future<void> _rotate() async {
    setState(() => _portrait = !_portrait);
    await _applyOrientation();
  }

  bool get _canMini => _supportsMiniWindow || Platform.isAndroid;

  StreamSubscription<bool>? _playingSub;

  /// Leaving the application while a video plays keeps it in a small window.
  void _followPictureInPicture() {
    onPictureInPicture = (active) {
      if (mounted) setState(() => _mini = active);
    };
    onPictureInPictureToggle = () => unawaited(_playOrPause());
  }

  /// Buttons of the lock screen, of a headset or of a car; and what the phone
  /// asks: a call begins, the headset is unplugged.
  void _obeySystem(String command, Duration position) {
    if (!mounted) return;
    final screen = _cast?.screen;
    if (screen != null) {
      final playing = _cast!.status.value.phase == CastPhase.playing;
      final order = switch (command) {
        'play' => screen.play(),
        'pause' => screen.pause(),
        'toggle' => playing ? screen.pause() : screen.play(),
        'seek' when !_isLive => screen.seek(position),
        _ => null,
      };
      if (order != null) {
        unawaited(order.catchError((Object _) {}));
        return;
      }
    }
    switch (command) {
      case 'play':
        unawaited(_resumePlay());
      case 'pause':
        unawaited(_player.pause());
      case 'toggle':
        unawaited(_playOrPause());
      case 'next':
        unawaited(_playNext());
      case 'previous':
        unawaited(_playPrevious());
      case 'seek' when !_isLive:
        unawaited(_jump(position));
    }
  }

  /// The television that plays instead of this device.
  CastSession? _cast;

  /// Its name while it is being reached, and as long as it plays.
  String? _castName;
  CastPhase? _castPhase;

  /// The time of the television is that of this very episode, and not of the
  /// one before.
  bool _castHolds = false;
  DateTime _castSaved = DateTime.now();

  /// Where the viewer is, here or on the television.
  Duration get _place => _castHolds ? _cast?.status.value.now ?? _here : _here;

  final _viewer = ViewerPlace();

  /// The same, without the television. Never the zero that mpv gives when a
  /// link fails.
  Duration get _here =>
      _isLive ? _player.state.position : _viewer.at(_player.state.position);

  /// Every link is opened here.
  Future<void> _open(String url, {Duration? start}) async {
    final from = start != null && start > Duration.zero ? start : null;
    final turn = _viewer.opening(from ?? Duration.zero);
    final platform = _player.platform;
    if (platform is NativePlayer && !_isLive) {
      // What comes through the engine is never given up by it: it waits for
      // the connection as long as needed. mpv would skip that passage.
      final patience = url.startsWith('http://127.0.0.1:') ? '600' : '20';
      try {
        await platform.setProperty('network-timeout', patience);
      } catch (_) {
        // As it was.
      }
    }
    await _player.open(
      Media(url, start: from, httpHeaders: _headers.isEmpty ? null : _headers),
    );
    _viewer.opened(turn);
  }

  /// Some videos never answer when asked for their very last moment: they are
  /// read whole to find it.
  Future<void> _jump(Duration target) {
    final length = _player.state.duration;
    final last = length - const Duration(seconds: 1);
    final to = length > const Duration(seconds: 2) && target > last
        ? last
        : target;
    _viewer.moved(to, DateTime.now());
    return _player.seek(to);
  }

  /// The library starts an ended video again from its beginning, even when it
  /// is the connection that ended it.
  Future<void> _resumePlay() async {
    if (_player.state.completed && !_isLive) {
      if (!_isFile && _cutShort) {
        unawaited(_recover(_here));
        return;
      }
      _viewer.moved(Duration.zero, DateTime.now());
    }
    await _player.play();
  }

  Future<void> _playOrPause() =>
      _player.state.playing ? _player.pause() : _resumePlay();
  Duration get _length {
    final elsewhere = _castHolds
        ? _cast?.status.value.duration ?? Duration.zero
        : Duration.zero;
    return elsewhere > Duration.zero ? elsewhere : _player.state.duration;
  }

  Future<void> _chooseTelevision() async {
    final choice = await chooseTelevision(context);
    if (choice == null) {
      if (_cast == null) await holdCastNetwork(hold: false);
      return;
    }
    if (mounted) await _castTo(choice);
  }

  Future<void> _castTo(CastChoice choice) async {
    await _player.pause();
    if (!mounted) return;
    setState(
      () => _castName = choice.device?.name ?? tr('Navigateur de la télé'),
    );
    CastSession? session;
    try {
      session = await CastSession.open(choice.device);
      // Given up meanwhile.
      if (!mounted || _castName == null) {
        await session.close();
        return;
      }
      session.status.addListener(_followCast);
      setState(() => _cast = session);
      await _sendToCast(_here);
    } catch (error) {
      _trace('cast: $error');
      if (_cast == null) {
        if (!mounted || _castName == null) return;
        setState(() => _castName = null);
        await _player.play();
      } else if (identical(_cast, session)) {
        await _stopCast();
      } else {
        return;
      }
      if (mounted) _message(castError(error));
    }
  }

  /// The video being watched, or the next episode.
  Future<void> _sendToCast(Duration start) async {
    final session = _cast;
    if (session == null) return;
    // This device only waits: not a sound.
    await _player.setVolume(0);
    await _player.pause();
    final about = _local ?? _metadata;
    final series = trName(about.seriesTitle);
    final loading = session.screen.load(
      CastVideo(
        source: _isFile ? _file : _choice?.openUrl ?? _currentUrl,
        headers: _headers,
        title: trName(_displayTitle),
        subtitle: series == _displayTitle ? '' : series,
        image: about.image,
        start: _isLive ? Duration.zero : start,
      ),
    );
    _castHolds = true;
    await loading;
  }

  void _followCast() {
    final session = _cast;
    if (session == null || !mounted) return;
    final phase = session.status.value.phase;
    if (DateTime.now().difference(_castSaved) > const Duration(seconds: 30)) {
      _castSaved = DateTime.now();
      unawaited(_saveProgress());
      unawaited(_saveLocalPosition());
    }
    if (phase == _castPhase) return;
    _castPhase = phase;
    _tellSystem();
    switch (phase) {
      case CastPhase.paused:
        unawaited(_saveProgress());
        unawaited(_saveLocalPosition());
      case CastPhase.ended:
        unawaited(_castEnded());
      case CastPhase.failed:
        unawaited(_stopCast());
        _message(castError(const CastRefusal(CastReason.format)));
      case CastPhase.lost:
        unawaited(_stopCast(resume: false));
        _message(tr('La télé s’est arrêtée. Tu peux continuer ici.'));
      case _:
    }
  }

  Future<void> _castEnded() async {
    await _saveProgress();
    unawaited(_syncAniList(completed: true));
    unawaited(_recordWatchOnce());
    await _prepareNextEpisode();
    if (!mounted || _cast == null) return;
    // The next episode goes to the same television, see [_afterStart].
    final goOn = !_isLive && prefs.autoNext && !_sleepAtEnd;
    if (goOn && await _playNext()) return;
    await _stopCast(resume: false);
  }

  /// Back to this device, at the same place.
  Future<void> _stopCast({bool resume = true}) async {
    final session = _cast;
    if (session == null) {
      setState(() => _castName = null);
      if (resume) await _player.play();
      return;
    }
    final place = _place;
    await _saveProgress();
    await _saveLocalPosition();
    session.status.removeListener(_followCast);
    _castPhase = null;
    _castHolds = false;
    if (mounted) {
      setState(() {
        _cast = null;
        _castName = null;
      });
    }
    unawaited(session.close());
    if (!mounted) return;
    await _player.setVolume(_supportsMiniWindow ? prefs.volume : 100);
    if (!_isLive && place > Duration.zero) await _jump(place);
    if (resume) await _player.play();
    _tellSystem();
  }

  /// A video begins here; with a television, it is for the television.
  void _afterStart() {
    if (_cast == null) return;
    unawaited(
      _sendToCast(_here).catchError((Object error) async {
        await _stopCast();
        if (mounted) _message(castError(error));
      }),
    );
  }

  DateTime? _pausedAt;

  /// A live stream left aside longer than this is joined again where it is
  /// now: its link has often expired, and nobody wants to be late.
  static const _livePause = Duration(seconds: 30);

  void _onPlaying(bool playing) {
    if (!mounted) return;
    _tellSystem();
    if (!playing) {
      _pausedAt ??= DateTime.now();
      unawaited(_saveProgress());
      unawaited(_saveLocalPosition());
      return;
    }
    final since = _pausedAt;
    _pausedAt = null;
    if (_isLive &&
        since != null &&
        !_trying &&
        !_switching &&
        DateTime.now().difference(since) > _livePause) {
      unawaited(_recover(_here, rejoin: true));
    }
  }

  /// Length and neighbours of the episode told to the system.
  (Duration, bool, bool, String)? _told;

  void _tellSystem() {
    final state = _player.state;
    final playing = _cast == null
        ? state.playing
        : _cast!.status.value.phase == CastPhase.playing;
    if (_supportsMiniWindow) {
      final about = _local ?? _metadata;
      final series = trName(about.seriesTitle);
      unawaited(
        DesktopMedia.update(
          NowPlaying(
            playing: playing,
            title: trName(_displayTitle),
            subtitle: _isLive || series == _displayTitle ? '' : series,
            image: about.image,
            duration: _isLive ? Duration.zero : _length,
            next: _hasNextEpisode,
            previous: _hasPreviousEpisode,
          ),
          () => _place,
        ),
      );
      return;
    }
    if (!isPhone) return;
    unawaited(
      updatePictureInPicture(
        playing: playing,
        elsewhere: _cast != null,
        title: _displayTitle,
        subtitle: _isLive ? '' : trName(_about.seriesTitle),
        position: _place,
        duration: _isLive ? Duration.zero : _length,
        next: _hasNextEpisode,
        previous: _hasPreviousEpisode,
      ),
    );
  }

  /// Screen off, or another application in front: the video stops, unless it
  /// went into the small window, which is not a pause for the system.
  @override
  void didChangeAppLifecycleState(AppLifecycleState state) {
    if (_supportsMiniWindow || state != AppLifecycleState.paused) return;
    if (_player.state.playing) unawaited(_player.pause());
  }

  @override
  void initState() {
    super.initState();
    WidgetsBinding.instance.addObserver(this);
    if (_supportsMiniWindow) {
      try {
        windowManager.addListener(this);
        // Closing the window must stop mpv first, see [onWindowClose].
        unawaited(windowManager.setPreventClose(true));
      } catch (_) {
        // Window manager is optional; playback works without it.
      }
    }
    if (!_supportsMiniWindow) {
      // On a phone a video always fills the screen, held sideways.
      unawaited(_applyOrientation());
      unawaited(
        SystemChrome.setEnabledSystemUIMode(SystemUiMode.immersiveSticky),
      );
    }
    final session = widget.sessionId.isEmpty
        ? null
        : PlaybackSessionStore.take(widget.sessionId);
    _title = (session?.title.isNotEmpty ?? false)
        ? session!.title
        : widget.title;
    _headers = _parseHeaders(widget.headersJson);
    _masterUrl = widget.url;
    _currentUrl = widget.url;
    ensurePlayer();
    watching.value = true;
    _player = Player(
      configuration: const PlayerConfiguration(
        bufferSize: 64 * 1024 * 1024,
        logLevel: _traceEnabled ? MPVLogLevel.v : MPVLogLevel.error,
      ),
    );
    if (isTv && Platform.isAndroid) {
      final tv = _tv = TvVideo(
        _player,
        isLive: () => _isLive,
        onReopened: () => unawaited(_chooseAgain()),
        trace: _trace,
      );
      _cacheReady = _configureCache().then((_) => _openTv(tv));
    } else {
      _controller = VideoController(_player);
      _cacheReady = _configureCache();
    }
    if (Platform.isAndroid) _followPictureInPicture();
    onSystemCommand = _obeySystem;
    _playingSub = _player.stream.playing.listen(_onPlaying);
    _cacheReady = _cacheReady.then((_) => _restoreLevels());
    if (_traceEnabled) {
      _player.stream.log.listen((log) => _trace('${log.prefix}: ${log.text}'));
    }
    _segmentSub = _player.stream.position.listen(_followSegments);
    _usageTimer = Timer.periodic(_usageStep, (_) => _countData());
    _pilotTimer = Timer.periodic(_pilotStep, (_) => unawaited(_steer()));
    _bufferingSub = _player.stream.buffering.listen(_onBuffering);
    if (isTv) {
      _rhythmSub = _player.stream.height.listen((height) {
        if ((height ?? 0) > 0) unawaited(_followRhythm());
      });
    }
    _errorSub = _player.stream.error.listen(_handleStreamError);
    _completedSub = _player.stream.completed.listen((completed) {
      // The connection was cut, or the file is incomplete: not the end.
      if (completed && !_cutShort) {
        _saveProgress();
        unawaited(_saveLocalPosition());
        unawaited(_syncAniList(completed: true));
        unawaited(_recordWatchOnce());
        unawaited(_leadOn());
      }
    });
    if (session != null) {
      _players = session.players;
      _source = session.source;
      if (_isLive) {
        _liveLabel = _players.isEmpty
            ? ''
            : channelOfPlayer(_players.first.name);
        _cacheReady = _cacheReady.then((_) => _tuneForLive());
      } else {
        _cacheReady = _cacheReady.then((_) => _tuneTvFilm());
      }
      _metadata = session.metadata;
      _playSession(start: session.startIndex);
    } else if (widget.sessionId.isNotEmpty) {
      _error = tr(
        'Session de lecture introuvable. Reviens à la fiche pour relancer.',
      );
    } else {
      _cacheReady = _cacheReady.then((_) => _tuneTvFilm());
      unawaited(_loadFiles());
      _openDirect();
    }
  }

  /// The usual way when this television has no surface to give.
  Future<void> _openTv(TvVideo tv) async {
    if (await tv.open() || !mounted) return;
    setState(() {
      _tv = null;
      _controller = VideoController(_player);
    });
  }

  /// Mirror the CLI's mpv cache tuning : a long read-ahead kept on disk so a
  /// flaky connection or a network switch is invisible during playback.
  Future<void> _configureCache() async {
    final platform = _player.platform;
    if (platform is! NativePlayer) return;
    final phone = Platform.isAndroid || Platform.isIOS;
    // A computer has enough memory for a long advance: writing every film on
    // its disk would only wear it out. A phone has less: the file is erased
    // when the video closes, and one that is nearly full does without it.
    // What is read in advance and never watched is lost data.
    final short = savingData;
    // A television is always on the same network, and has a slow processor and
    // a slow disk: writing half an hour ahead takes from the picture.
    final onDisk = !short && phone && !isTv && (await freeSpace() ?? 0) > 5e9;
    final inMemory = videoMemory(await deviceMemory(), phone: phone);
    // The pieces fetched ahead come on top of it.
    _usualAdvance = short || isTv
        ? (isTv ? 120 : 66)
        : onDisk
        ? 1800
        : 900;
    final properties = <String, String>{
      'cache': 'yes',
      'cache-on-disk': onDisk ? 'yes' : 'no',
      for (final name in ['cache-secs', 'demuxer-readahead-secs'])
        name: '$_usualAdvance',
      'demuxer-max-bytes': onDisk
          ? '2GiB'
          : '${short ? inMemory.clamp(48, 80) : inMemory}MiB',
      'demuxer-max-back-bytes': onDisk ? '300MiB' : '${inMemory ~/ 4}MiB',
      // Analyse the start of the stream, not five segments of it: this alone
      // took most of the wait before the first picture.
      'demuxer-lavf-analyzeduration': '0.1',
      'demuxer-lavf-probesize': '200000',
      // Without a time limit, one lost connection freezes the video for good.
      'network-timeout': '20',
      'stream-lavf-o': 'reconnect=1,reconnect_streamed=1,reconnect_delay_max=5',
      // Several hosts hide video segments behind .jpg, .html or no extension.
      'demuxer-lavf-o': _demuxerOptions(_decryptionKey),
      // Under hardware decoding the default VO screenshot can fail with
      // "Error when converting image."; the software scaler always works.
      'screenshot-sw': 'yes',
      if (isTv) ...tvPicture,
    };
    try {
      if (onDisk) {
        // Without a folder of its own, the cache silently stays in memory.
        final folder = Directory(
          '${PosterProvider.cacheRoot}${Platform.pathSeparator}video',
        );
        await folder.create(recursive: true);
        // The second name is the one of mpv 0.36, on iPhone and Mac.
        for (final name in ['demuxer-cache-dir', 'cache-dir']) {
          await platform.setProperty(name, folder.path);
        }
        final taken = [
          await platform.getProperty('demuxer-cache-dir'),
          await platform.getProperty('cache-dir'),
        ];
        // Two gigabytes kept in memory would get the application closed.
        if (!taken.contains(folder.path)) {
          _usualAdvance = 900;
          properties.addAll({
            'cache-on-disk': 'no',
            'cache-secs': '900',
            'demuxer-readahead-secs': '900',
            'demuxer-max-bytes': '${inMemory}MiB',
            'demuxer-max-back-bytes': '${inMemory ~/ 4}MiB',
          });
        }
      }
      for (final entry in properties.entries) {
        await platform.setProperty(entry.key, entry.value);
      }
    } catch (_) {
      // Cache tuning is best effort and must never block playback.
    }
  }

  /// For films and episodes only: live channels keep the usual settings.
  Future<void> _tuneTvFilm() async {
    if (!isTv || !Platform.isAndroid) return;
    // A television has little memory: the posters of the previous pages come
    // back from the disk when the film closes.
    PaintingBinding.instance.imageCache.clear();
    final platform = _player.platform;
    if (platform is! NativePlayer) return;
    try {
      final room = videoMemory(await deviceMemory()).clamp(48, 100);
      for (final MapEntry(:key, :value) in {
        ...tvSound,
        'demuxer-max-bytes': '${room}MiB',
        // Enough to go back by ten seconds without loading again.
        'demuxer-max-back-bytes': '${room ~/ 5}MiB',
      }.entries) {
        await platform.setProperty(key, value);
      }
    } catch (_) {
      // The usual settings are fine.
    }
  }

  /// Loudness and speed picked the last time.
  Future<void> _restoreLevels() async {
    final platform = _player.platform;
    if (platform is! NativePlayer) return;
    try {
      // Some films are recorded very low.
      await platform.setProperty('volume-max', '$loudest');
      // A phone has its own volume.
      if (_supportsMiniWindow) await _player.setVolume(prefs.volume);
      if (!_isLive && prefs.speed != 1) await _player.setRate(prefs.speed);
    } catch (_) {
      // The usual levels are fine.
    }
  }

  /// FFmpeg/libavformat options for the current stream. A ClearKey key is
  /// only added for a verified CENC DASH stream.
  String _demuxerOptions(String key) {
    final options = StringBuffer('extension_picky=0,allowed_extensions=ALL');
    if (_isLive) {
      options.write(',live_start_index=-4,seg_max_retry=3');
    }
    if (key.isNotEmpty) {
      options.write(',cenc_decryption_key=$key');
    }
    return options.toString();
  }

  /// Update mpv's demuxer options before opening a stream. Key changes happen
  /// when switching between clear, HLS and CENC DASH sources.
  Future<void> _applyDecryptionKey(String key) async {
    _decryptionKey = key;
    final platform = _player.platform;
    if (platform is! NativePlayer) return;
    try {
      await platform.setProperty(
        'demuxer-lavf-o',
        _demuxerOptions(_decryptionKey),
      );
    } catch (_) {
      // Best effort: the player reports a clear error if decryption fails.
    }
  }

  /// A live stream arrives as it is filmed: the only reserve is the distance
  /// kept behind it. After a cut, wait for a few seconds of video instead of
  /// starting and stopping again and again; and give up a dead link quickly.
  Future<void> _tuneForLive() async {
    final platform = _player.platform;
    if (platform is! NativePlayer) return;
    try {
      for (final MapEntry(:key, :value) in const {
        'cache-pause-wait': '3',
        'network-timeout': '10',
      }.entries) {
        await platform.setProperty(key, value);
      }
      await platform.setProperty(
        'demuxer-lavf-o',
        _demuxerOptions(_decryptionKey),
      );
    } catch (_) {
      // Best effort, like the cache.
    }
  }

  String get _displayTitle => _title.isEmpty ? widget.title : _title;

  /// Episode already written on AniList, or being written.
  String _anilistEpisode = '';

  /// Share of an episode after which it counts as watched: before the credits.
  static const _watchedShare = 0.85;

  /// Write the episode on the AniList account, if there is one. Never says
  /// anything over the picture; what fails is sent another time.
  Future<void> _syncAniList({bool completed = false}) async {
    // A downloaded file says itself what it is.
    final metadata = _local ?? _metadata;
    final episode = _local == null ? metadata.episodeUrl : _file;
    if (!metadata.resumable || episode.isEmpty || episode == _anilistEpisode) {
      return;
    }
    if (!completed) {
      final state = _player.state;
      if (_trying ||
          state.duration <= Duration.zero ||
          state.position.inMilliseconds <
              state.duration.inMilliseconds * _watchedShare) {
        return;
      }
    }
    _anilistEpisode = episode;
    if (_local != null) unawaited(markDownloadWatched(path: _file));
    try {
      final changed = await anilistRecordEpisode(
        source: _local == null ? _source : _localSource,
        seriesTitle: metadata.seriesTitle,
        seasonTitle: metadata.seasonTitle,
        episodeTitle: metadata.episodeTitle,
        seriesUrl: metadata.seriesUrl,
      );
      if (changed) anilistChanges.value++;
    } catch (_) {
      // Playback never depends on it.
    }
  }

  /// Add one viewing event to the TUI's shared statistics journal.
  ///
  /// Called once per episode (on completion or when leaving after playback),
  /// never from the periodic progress timer.
  Future<void> _recordWatchOnce() async {
    if (_watchRecorded || !_tracked) return;
    _watchRecorded = true;
    try {
      await recordWatch(
        provider: _aboutSource,
        seriesTitle: _about.seriesTitle,
        genres: _about.genres,
      ).timeout(const Duration(seconds: 5));
    } catch (_) {
      // Statistics must never interrupt playback.
    }
  }

  void _handleStreamError(String message) {
    if (!mounted) return;
    if (_isAudioOutputError(message)) {
      // The picture is fine: no headset or no sound card is not a dead player.
      if (!_audioWarned) {
        _audioWarned = true;
        _message(tr('Aucune sortie audio disponible : lecture sans le son.'));
      }
      return;
    }
    // Screenshot failures are reported by the capture button and must never
    // tear down a healthy playback.
    if (_isNonFatalPlayerError(message)) return;
    // Whether the video starts is judged on its picture, not on one lost piece.
    if (isSkippedPiece(message)) return;
    if (isDecoderTrouble(message)) {
      _codecDoubt = message;
      return;
    }
    _attemptError = message;
    if (_switching) {
      final waiting = _attemptWatcher;
      if (waiting != null && !waiting.isCompleted) waiting.complete(message);
      return;
    }
    final watcher = _attemptWatcher;
    if (watcher != null && !watcher.isCompleted) watcher.complete(message);
    // While a video plays, mpv also reports what it repairs by itself (a lost
    // piece, a closed connection). Only a picture that stops matters.
    if (!_trying) _troubled = true;
  }

  bool _troubled = false;
  Timer? _stallTimer;

  /// Times in a row that nothing could bring the picture back.
  int _lost = 0;

  /// The video says it ended long before its end.
  bool get _cutShort {
    final state = _player.state;
    // Without a length, nothing was read: the link died while opening.
    return state.duration > Duration.zero
        ? state.duration - _here > const Duration(seconds: 45)
        : state.position < const Duration(minutes: 1);
  }

  /// Change player without a word when the video really stopped arriving.
  void _watchStalls({bool doubt = false}) {
    _stallTimer?.cancel();
    _troubled = false;
    var position = _player.state.position;
    var buffer = _player.state.buffer;
    var stuck = 0;
    // A host that always starts from the beginning: what was already seen
    // passes by again before the picture goes on.
    final catchesUp =
        _opened.startsWith('http://127.0.0.1:') && _opened.contains('/file/');
    var received = BigInt.zero;
    var caughtUp = 0;
    _stallTimer = Timer.periodic(const Duration(seconds: 2), (_) {
      final state = _player.state;
      // A live stream that "ends" was cut, or its link has expired.
      final cut = state.completed && (_isLive || _cutShort);
      final moving = state.position != position || state.buffer != buffer;
      if (state.position > position &&
          !_trying &&
          !_switching &&
          (_isLive || _viewer.sure)) {
        _lost = 0;
      }
      // The service refuses the link: no need to wait for the picture to stop.
      if (_isLive &&
          !_trying &&
          !_switching &&
          state.playing &&
          liveLinkRefused(address: _currentUrl)) {
        _stallTimer?.cancel();
        unawaited(_recover(_here, rejoin: true));
        return;
      }
      position = state.position;
      buffer = state.buffer;
      if (_trying || _switching || moving || (!state.playing && !cut)) {
        if (moving) _troubled = false;
        stuck = 0;
        return;
      }
      if (state.completed && !cut) return;
      if (_isFile) {
        if (!cut) {
          // A damaged passage: other players jump over it, so does this one.
          stuck += 2;
          if (stuck < 10) return;
          stuck = 0;
          _trace('jump over a damaged passage');
          unawaited(_jump(state.position + const Duration(seconds: 6)));
          return;
        }
        // Opening it again would stop at the same place.
        _stallTimer?.cancel();
        unawaited(
          _giveUp(
            tr(
              'Ce fichier est incomplet ou abîmé. Supprime-le, puis télécharge-le de nouveau.',
            ),
          ),
        );
        return;
      }
      if (catchesUp && !cut) {
        final bytes = videoTraffic(address: _opened).bytes;
        final arrives = bytes > received;
        received = bytes;
        if (arrives && (caughtUp += 2) < 180) return;
      }
      stuck += 2;
      if (stuck == 4 && !_isLive) _askRelay();
      final patience = _isLive
          ? (cut ? 2 : 10)
          : (_troubled || cut || doubt && !_viewer.sure
                ? (isTv ? 16 : 8)
                : (isTv ? 40 : 24));
      if (stuck < patience) return;
      _stallTimer?.cancel();
      unawaited(_recover(_here));
    });
  }

  /// Another player gets ready while there is still hope for this one.
  (int, DateTime, Future<_ResolvedPlayer>)? _relay;

  void _askRelay() {
    final known = _relay;
    if (known != null && DateTime.now().difference(known.$2).inMinutes < 3) {
      return;
    }
    if (_players.isEmpty) return;
    final language = _players[math.max(0, _attemptIndex)].language;
    final index = _players.indexed
        .where(
          (entry) => entry.$1 != _attemptIndex && entry.$2.language == language,
        )
        .firstOrNull
        ?.$1;
    if (index != null) {
      _relay = (index, DateTime.now(), _resolvePlayer(index));
    }
  }

  /// Nothing helped: say it, with a button to try again from the same place.
  Future<void> _giveUp(String message) async {
    _stallTimer?.cancel();
    _progressTimer?.cancel();
    await _player.pause();
    if (!mounted) return;
    setState(() {
      _trying = false;
      _status = '';
      _error = message;
    });
    if (!_isFile) unawaited(_retryWhenBack());
  }

  /// Who must answer for the connection to be there.
  String get _host => _masterUrl.startsWith('http')
      ? _masterUrl
      : _players.firstOrNull?.url ?? '';

  /// The connection is lost: nothing can be asked until it comes back.
  bool _offline = false;

  /// Wait for the connection if it is lost; true when it was.
  Future<bool> _untilOnline(bool Function() leave) async {
    if (await isOnline(_host) || leave()) return false;
    _trace('offline');
    setState(() => _offline = true);
    while (!leave()) {
      await Future<void>.delayed(const Duration(seconds: 2));
      if (leave() || await isOnline(_host)) break;
    }
    _trace('online again');
    _offline = false;
    _refresh();
    return true;
  }

  /// The video did not open because there is no connection: it starts by
  /// itself when there is one again.
  Future<void> _retryWhenBack() async {
    final token = _token;
    bool given() => !mounted || token != _token || _error == null || _trying;
    if (await isOnline(_host) || given()) return;
    setState(
      () => _error = tr(
        'Pas de connexion. La vidéo repartira toute seule dès qu’elle revient.',
      ),
    );
    while (true) {
      await Future<void>.delayed(const Duration(seconds: 3));
      if (given()) return;
      if (await isOnline(_host)) break;
    }
    if (!given()) _retry();
  }

  /// When the link of each player was given.
  final Map<int, DateTime> _linkedAt = {};

  bool get _linkIsOld {
    final at = _linkedAt[_attemptIndex];
    return at != null &&
        DateTime.now().difference(at) > const Duration(minutes: 3);
  }

  bool _recovering = false;

  Future<void> _recover(Duration stoppedAt, {bool rejoin = false}) async {
    if (_recovering) return;
    _recovering = true;
    try {
      await _bringBack(stoppedAt, rejoin: rejoin);
    } finally {
      _recovering = false;
    }
  }

  /// The picture stays, with its waiting circle, until another player is
  /// ready. Only a stream that stays silent ends on an error page. With
  /// [rejoin], the new link replaces the old one even if it still plays.
  Future<void> _bringBack(Duration stoppedAt, {required bool rejoin}) async {
    final token = _token;
    // A live stream is joined where it is now.
    final position = _isLive ? Duration.zero : stoppedAt;
    bool leave() => !mounted || token != _token || _switching || _trying;
    if (leave()) return;
    _trace('stalled at $stoppedAt');
    // If the viewer gives up now, the place is not lost.
    unawaited(_saveProgress());
    final told = _player.state.position;
    // After a link that failed, mpv says zero: this is not coming back.
    bool back() =>
        (_isLive || _viewer.sure) &&
        _player.state.position != told &&
        !_player.state.completed;
    final held = !_player.state.playing && !_player.state.completed;
    var doubt = false;
    // Without a connection, no player can answer: changing would only lose the
    // one that works.
    if (await _untilOnline(leave)) {
      if (leave()) return;
      // What was asked goes on by itself, except for a match.
      // A link that failed, or a video that ended, will not.
      for (
        var i = 0;
        i < 20 && !_isLive && _viewer.sure && !_player.state.completed;
        i++
      ) {
        await Future<void>.delayed(const Duration(milliseconds: 500));
        if (leave()) return;
        if (back()) {
          _watchStalls();
          return;
        }
      }
    }
    if (_isLive) {
      await _renewLiveLinks();
      if (leave()) return;
    }
    final original = _choice;
    final others = [
      for (final (index, player) in _players.indexed)
        // The links of a live stream are new, and those of a film expire: the
        // same player goes first.
        if ((_isLive || index != _attemptIndex || _linkIsOld) &&
            player.language == _players[math.max(0, _attemptIndex)].language)
          index,
    ];
    // The player being watched first; for a match, ask them all at once.
    if (others.remove(_attemptIndex)) {
      others.insert(0, _attemptIndex);
    }
    final relay = _relay;
    _relay = null;
    final asked = {
      if (_isLive)
        for (final index in others.take(4)) index: _resolvePlayer(index)
      else if (relay != null)
        relay.$1: relay.$3,
    };
    for (final index in others.take(4)) {
      final resolved = await (asked[index] ?? _resolvePlayer(index));
      if (leave()) return;
      if (!rejoin && back()) {
        // It came back by itself.
        _watchStalls();
        return;
      }
      _QualityChoice? choice;
      String? failure = resolved.error ?? '';
      if (resolved.stream != null) {
        choice = _initialChoice(resolved);
        failure = await _openChoice(choice, position);
        if (leave()) return;
      }
      if (choice == null || failure != null) {
        // The connection is lost again: this is not the fault of the player.
        final offline = !await isOnline(_host);
        if (leave()) return;
        if (offline) return _bringBack(_here, rejoin: rejoin);
        continue;
      }
      _trace('recovered with $index at $_here');
      if (held) unawaited(_player.pause());
      PlayerMemory.remember(_source, _metadata.seriesTitle, _players[index]);
      setState(() {
        _choice = choice;
        _attemptIndex = index;
      });
      if (!_qualities.value.any((known) => known.player == index)) {
        _qualities.value = [
          ..._qualities.value,
          ..._choicesOf(
            index,
            resolved.stream!,
            resolved.variants,
            resolved.probe,
          ),
        ];
      }
      unawaited(_restoreTracks());
      _watchStalls();
      return;
    }
    _lost++;
    _trace('nobody answers, $_lost times');
    if (_isLive) {
      // Keep the last picture, and ask again, less and less often.
      if (_lost > _liveTries) {
        await _giveUp(
          tr('Le direct ne répond plus. Réessaie dans quelques minutes.'),
        );
        return;
      }
      final pause = Duration(seconds: math.min(30, 4 << (_lost - 1)));
      if (_lost > 1) {
        _message(
          tr('Le direct ne répond pas. Nouvel essai dans {0} s.', [
            pause.inSeconds,
          ]),
        );
      }
      await Future<void>.delayed(pause);
    } else if (_lost > 2) {
      await _saveProgress();
      if (leave()) return;
      await _giveUp(
        tr('La vidéo n’arrive plus. Vérifie ta connexion, puis réessaie.'),
      );
      return;
    } else if (original != null) {
      final failure = await _openChoice(original, position);
      doubt = failure != null;
      if (!doubt) unawaited(_restoreTracks());
    } else if (_currentUrl.isNotEmpty) {
      _newFlight(_currentUrl);
      await _open(_currentUrl, start: position);
    }
    if (!leave()) _watchStalls(doubt: doubt);
  }

  static const _liveTries = 7;

  /// Length of the video, still known once its link is dead.
  Duration _knownDuration = Duration.zero;

  /// Another stream forgets the subtitles and the sound that were chosen.
  Future<void> _restoreTracks() async {
    final subtitle = _selectedSubtitle;
    if (subtitle != null) await _loadSubtitle(subtitle);
    await _restoreSound();
  }

  /// The links of a match are signed for a short time.
  Future<void> _renewLiveLinks() async {
    if (_metadata.seriesUrl.isEmpty) return;
    try {
      final detail = await openMedia(
        source: _source,
        url: _metadata.seriesUrl,
      ).timeout(const Duration(seconds: 12));
      // Keep only the streams of the channel being watched: a refreshed
      // match must never bring the streams of another channel back.
      final refreshed = [
        for (final player in detail.players)
          if (_liveLabel.isEmpty || channelOfPlayer(player.name) == _liveLabel)
            player,
      ];
      if (!mounted || refreshed.isEmpty) return;
      // Nothing was tried yet when the first links are all dead (-1).
      final current = _attemptIndex < 0
          ? null
          : _players.elementAtOrNull(_attemptIndex)?.name;
      setState(() {
        _players = refreshed;
        _attemptIndex = math.max(
          0,
          refreshed.indexWhere((player) => player.name == current),
        );
        // Those listed point to the old links.
        _resetQualities();
      });
    } catch (_) {
      // The links at hand may still work.
    }
  }

  /// Seconds of video already received ahead of the picture beyond which the
  /// viewer is no longer watching the live action.
  static const _liveDelay = Duration(seconds: 30);

  Future<void> _returnToLive() async {
    final state = _player.state;
    // Keep a reserve, or the picture would stop at once.
    final target = state.buffer - const Duration(seconds: 8);
    if (target > state.position) await _player.seek(target);
    await _player.play();
  }

  bool _audioWarned = false;

  bool _isAudioOutputError(String message) {
    final lower = message.toLowerCase();
    return lower.contains('audio device') || lower.contains('no sound');
  }

  bool _isNonFatalPlayerError(String message) {
    final lower = message.toLowerCase();
    return lower.contains('converting image') || lower.contains('screenshot');
  }

  Future<void> _playSession({int start = 0, String label = ''}) async {
    if (_trying) return;
    if (_players.isEmpty) {
      setState(() {
        _error = tr('Aucun lecteur disponible pour ce média.');
      });
      return;
    }
    final token = ++_token;
    final startIndex = start.clamp(0, _players.length - 1);
    if (_isLive) {
      // Each link belongs to a channel and the viewer picked both. Never
      // replace that stream by another one from memory or by its height.
      _preferredHeight = heightInName(_players[startIndex].name);
      _liveHeight = _preferredHeight;
      _keepQuality = false;
      _guard.reset();
    }
    _advanceTimer?.cancel();
    _stallTimer?.cancel();
    setState(() {
      _trying = true;
      // Once something was shown, nothing is written over the picture except
      // the name of a new episode.
      _status = _hasPlayed ? label : tr('Lancement…');
      _error = null;
      _resetQualities();
      _resetPilot();
      _attemptError = _codecDoubt = null;
    });
    String? lastError;
    _trace('start ${_players.length} players');
    if (!_isLive) await _loadPreferredHeight();
    // The same video once more, after a breakdown: it goes on from where it
    // was, whatever was written.
    final reached = _isLive ? Duration.zero : _here;
    final again = reached > const Duration(seconds: 5);
    final resume = again ? null : await _loadResume(_metadata);
    if (!mounted || token != _token) return;
    final resumeAt = again
        ? reached - const Duration(seconds: 2)
        : resume == null
        ? null
        // A few seconds before, to find the thread again.
        : Duration(milliseconds: ((resume.position - 5) * 1000).round());
    // Ask several players at once and play the first that answers: a dead one
    // can take half a minute to say so. A player picked by hand goes alone.
    final waiting = [
      for (var index = startIndex; index < _players.length; index++)
        if (!_failedPlayers.contains(index)) index,
      for (var index = 0; index < startIndex; index++)
        if (!_failedPlayers.contains(index)) index,
    ];
    final running = <int, Future<_ResolvedPlayer>>{};
    // Links that answered but showed nothing in time: tried again, patiently,
    // once every other player had its chance.
    final slow = <int>{};
    var alone = startIndex > 0 || _isLive || _firstIsReady();
    // Nobody answers quickly: the other sources are asked meanwhile.
    var silent = true;
    Future<void>? search;
    var liveRenewals = 0;
    // A live host can be dead for a moment; ask the API for fresh links
    // instead of giving up after the first refusal.
    Future<void> renewLive() async {
      if (!_isLive || liveRenewals >= 2) return;
      liveRenewals++;
      _trace('renew live links $liveRenewals');
      await _renewLiveLinks();
      if (!mounted || token != _token) return;
      _failedPlayers.clear();
      waiting.addAll([
        for (var index = 0; index < _players.length; index++) index,
      ]);
      slow.clear();
      alone = false;
      silent = true;
      search = null;
    }

    // Those that failed. Nobody is dead for good as long as nothing works: the
    // connection may be to blame.
    final suspects = <int>{};
    // The last link given to mpv, which may start after it was given up.
    _ResolvedPlayer? opened;
    Future<void> started(_ResolvedPlayer resolved) async {
      setState(() {
        _trying = false;
        _status = '';
        _error = null;
        _hasPlayed = true;
      });
      // The connection works, since this one plays: those are really dead.
      for (final index in suspects) {
        if (index != resolved.index) _markPlayer(index, false);
      }
      PlayerMemory.remember(
        _source,
        _metadata.seriesTitle,
        _players[resolved.index],
      );
      _markPlayer(resolved.index, true);
      unawaited(_exploreQualities(resolved.variants));
      unawaited(_restoreSubtitles());
      unawaited(_restoreSound());
      await _startTracking(resume);
      _afterStart();
      _watchStalls();
      unawaited(_loadPlaylist());
      unawaited(_loadSegments());
    }

    while (true) {
      if (waiting.isEmpty && running.isEmpty) {
        await _lookElsewhere(waiting, token);
        if (!mounted || token != _token) return;
        if (waiting.isEmpty) break;
      }
      while (waiting.isNotEmpty &&
          running.length <
              (alone
                  ? 1
                  : isTv
                  ? 3
                  : 5)) {
        final index = waiting.removeAt(0);
        running[index] = _resolvePlayer(index);
      }
      alone = false;
      final first = _firstReady(running);
      if (silent) {
        final pending = search ??=
            Future<void>.delayed(Duration(seconds: isTv ? 15 : 8)).then((_) {
              if (silent && token == _token) {
                return _lookElsewhere(waiting, token);
              }
            });
        final early = await Future.any<_ResolvedPlayer?>([
          first,
          pending.then((_) => null),
        ]);
        if (!mounted || token != _token) return;
        if (early == null) {
          silent = false;
          continue;
        }
      }
      // A slow player may start while the others are asked: it is the one.
      var asking = true;
      final slowOne = opened;
      final (plays, resolved) = await Future.any([
        first.then((found) => (false, found)),
        if (slowOne != null)
          _whenItPlays(() => asking && mounted && token == _token)
              .then((_) => (true, slowOne)),
      ]);
      asking = false;
      if (!mounted || token != _token) return;
      if (plays) {
        _trace('late start of ${resolved.index}');
        _failedPlayers.remove(resolved.index);
        await started(resolved);
        return;
      }
      if (resolved.stream != null) silent = false;
      _trace(
        'link ${resolved.index} ${resolved.error ?? resolved.stream?.url}',
      );
      if (!mounted || token != _token) return;
      running.remove(resolved.index);
      final stream = resolved.stream;
      if (stream == null) {
        lastError = resolved.error;
        _failedPlayers.add(resolved.index);
        suspects.add(resolved.index);
        // The other links of the match keep their chance first.
        if (waiting.isEmpty && running.isEmpty) await renewLive();
        if (!mounted || token != _token) return;
        continue;
      }
      setState(() {
        _attemptIndex = resolved.index;
        _error = null;
        _attemptError = _codecDoubt = null;
      });
      try {
        _headers = {
          for (final header in stream.headers) header.name: header.value,
        };
        _masterUrl = stream.url;
        _currentUrl = stream.url;
        await _cacheReady;
        final choice = _initialChoice(resolved);
        _choice = choice;
        _qualities.value = _choicesOf(
          resolved.index,
          stream,
          resolved.variants,
          resolved.probe,
        );
        _currentUrl = choice.url;
        await _applyDecryptionKey(stream.decryptionKey);
        opened = resolved;
        await _keepPicture();
        if (!mounted || token != _token) return;
        _newFlight(choice.openUrl);
        unawaited(_hurry(token, resumeAt));
        // Start at the right place instead of loading the beginning first and
        // seeking afterwards.
        await _open(
          choice.openUrl,
          start: _viewer.sure || _here == Duration.zero ? resumeAt : _here,
        ).timeout(Duration(seconds: isTv ? 30 : 15));
        if (!mounted || token != _token) return;
        _trace('opened');
        final others = waiting.isNotEmpty || running.isNotEmpty;
        final failure = await _waitForAttemptOutcome(
          Duration(seconds: others ? 14 : 30),
          strict: others,
        );
        if (!mounted || token != _token) return;
        _trace('outcome ${failure ?? 'playing'}');
        if (failure == null) {
          await started(resolved);
          return;
        }
        lastError = failure;
        if (_attemptError == null && slow.add(resolved.index)) {
          waiting.add(resolved.index);
          continue;
        }
      } catch (error) {
        if (!mounted || token != _token) return;
        lastError = errorText(error);
      }
      _failedPlayers.add(resolved.index);
      suspects.add(resolved.index);
      if (waiting.isEmpty && running.isEmpty) await renewLive();
      if (!mounted || token != _token) return;
      if (!_hasPlayed) {
        setState(() => _status = tr('Recherche d’un lecteur disponible…'));
      }
    }
    if (!mounted || token != _token) return;
    // Never an error page over a video that plays.
    final late = opened;
    if (late != null && await _startedLate()) {
      if (!mounted || token != _token) return;
      _failedPlayers.remove(late.index);
      await started(late);
      return;
    }
    await _silence();
    if (!mounted || token != _token) return;
    setState(() {
      _trying = false;
      _status = '';
      _error =
          lastError ??
          tr('Aucun lecteur de cette source ne répond pour le moment.');
    });
    if (await isOnline(_host)) {
      for (final index in suspects) {
        if (mounted && token == _token) _markPlayer(index, false);
      }
      return;
    }
    await _retryWhenBack();
  }

  /// Completes when the video that is open moves; never once [wanted] is false.
  Future<void> _whenItPlays(bool Function() wanted) async {
    while (wanted()) {
      if (await _startedLate() && wanted()) return;
    }
    return Completer<void>().future;
  }

  /// Whether what was given up plays after all.
  Future<bool> _startedLate() async {
    final before = _player.state.position;
    await Future<void>.delayed(const Duration(milliseconds: 1500));
    if (!mounted) return false;
    final state = _player.state;
    return state.position > before && (state.width ?? 0) > 0;
  }

  /// An error page must not leave a sound behind it.
  Future<void> _silence() async {
    try {
      await _player.stop().timeout(const Duration(seconds: 5));
    } catch (_) {
      // Nothing was open.
    }
  }

  /// Episode already looked for on the other sources, and that search.
  PlaybackMetadata? _soughtElsewhere;
  Future<void>? _elsewhere;

  /// No player answers here: add those of the same episode on another source.
  Future<void> _lookElsewhere(List<int> waiting, int token) {
    final known = _elsewhere;
    if (known != null && identical(_soughtElsewhere, _metadata)) return known;
    _soughtElsewhere = _metadata;
    return _elsewhere = _addFromElsewhere(waiting, token);
  }

  Future<void> _addFromElsewhere(List<int> waiting, int token) async {
    if (_isLive) return;
    if (!_hasPlayed) {
      setState(() => _status = tr('Recherche sur une autre source…'));
    }
    List<PlayOption> found;
    try {
      found = await sameEpisodeElsewhere(
        source: _source,
        series: _metadata.seriesTitle,
        season: _metadata.seasonTitle,
        episode: _metadata.episodeTitle,
        language: _players.firstOrNull?.language ?? '',
      );
    } catch (_) {
      return;
    }
    _trace('elsewhere ${found.length} players');
    if (!mounted || token != _token || found.isEmpty) return;
    waiting.addAll([
      for (var index = 0; index < found.length; index++)
        _players.length + index,
    ]);
    setState(() => _players = [..._players, ...found]);
  }

  Future<_ResolvedPlayer> _resolvePlayer(int index) =>
      _resolveOption(index, _players[index]);

  Future<_ResolvedPlayer> _resolveOption(int index, PlayOption option) async {
    try {
      final height = _preferredHeight == 0
          ? _startHeight(option.name)
          : _preferredHeight;
      final early = LinkAhead.take(
        _source,
        option,
        _isLive ? heightInName(option.name) : height,
        // A channel is opened from its sheet, or not with this link.
        within: Duration(seconds: _isLive ? 60 : 240),
      );
      var found = _isLive
          ? null
          : _nextAhead.take(
              _source,
              _metadata.episodeUrl,
              option,
              _preferredHeight,
            );
      if (found != null) {
        _trace('its beginning is already here');
      } else if (early != null) {
        try {
          found = await early;
          _trace('link found in advance');
        } catch (_) {
          // Asked again, as if nothing had been tried.
        }
      }
      final (stream, probe) =
          found ??
          await LinkAhead.find(
            _source,
            option,
            height,
            rate: _preferredHeight == 0 && !_isLive ? StartQuality.rate() : 0,
          );
      if (index < _players.length && identical(_players[index], option)) {
        _linkedAt[index] = DateTime.now();
      }
      return _ResolvedPlayer(
        index,
        stream: stream,
        variants: probe.variants,
        probe: probe,
      );
    } catch (error) {
      return _ResolvedPlayer(index, error: errorText(error));
    }
  }

  /// First player with a link, with a short advance for the preferred one.
  Future<_ResolvedPlayer> _firstReady(
    Map<int, Future<_ResolvedPlayer>> running,
  ) async {
    final first = await Future.any(running.values);
    // Nobody else to wait for.
    if (running.length == 1) return first;
    final wanted = first.stream == null || _hasWantedQuality(first);
    if (first.stream != null && (!wanted || _hasSeparateSound(first))) {
      // Leave the others a moment to answer with the quality being watched.
      // Picture and sound in two streams also start twice as slowly.
      return Future.any([
        for (final entry in running.entries)
          if (entry.key != first.index)
            entry.value.then((found) async {
              if (found.stream != null &&
                  _hasWantedQuality(found) &&
                  (!wanted || !_hasSeparateSound(found))) {
                return found;
              }
              return Completer<_ResolvedPlayer>().future;
            }),
        Future.delayed(
          Duration(
            milliseconds: wanted
                ? 2500
                : isHighQuality(_initialChoice(first).height) ==
                      isHighQuality(_preferredHeight)
                ? 5000
                : 9000,
          ),
          () => first,
        ),
      ]);
    }
    final preferred = running.keys.first;
    if (first.stream == null || first.index == preferred) return first;
    final better = await running[preferred]!.timeout(
      const Duration(milliseconds: 1200),
      onTimeout: () => first,
    );
    return better.stream == null ? first : better;
  }

  bool _hasSeparateSound(_ResolvedPlayer resolved) =>
      _initialChoice(resolved).variant?.audioUrl.isNotEmpty ?? false;

  /// The first player was prepared during the episode before, in the quality
  /// being watched: the others need not be asked.
  bool _firstIsReady() {
    final found = _nextAhead.linkOf(_source, _metadata.episodeUrl);
    if (found == null || _failedPlayers.contains(0)) return false;
    final (stream, probe) = found;
    return _hasWantedQuality(
      _ResolvedPlayer(
        0,
        stream: stream,
        variants: probe.variants,
        probe: probe,
      ),
    );
  }

  /// Where to resume an episode, null to start from the beginning.
  Future<ResumeInfo?> _loadResume(PlaybackMetadata metadata) async {
    if (!metadata.resumable || _isLive) {
      return null;
    }
    try {
      final resume = await episodeResume(
        provider: _aboutSource,
        seriesTitle: metadata.seriesTitle,
        seasonTitle: metadata.seasonTitle,
        episodeTitle: metadata.episodeTitle,
        // Long, for a file of this device: not knowing it would start the
        // film again from its beginning, and write that down.
      ).timeout(const Duration(seconds: 30));
      if (resume.position <= 30) return null;
      final finished =
          resume.duration > 0 && resume.position / resume.duration >= 0.95;
      return finished ? null : resume;
    } catch (_) {
      return null;
    }
  }

  Future<void> _startTracking(ResumeInfo? resume) async {
    _progressTimer?.cancel();
    if (!_metadata.resumable || _isLive) {
      return;
    }
    await _saveProgress(
      positionOverride: resume?.position,
      durationOverride: resume?.duration,
    );
    _progressTimer = Timer.periodic(const Duration(seconds: 10), (timer) {
      if (!_trying) _followNext();
      // Pausing and leaving also save: this is only for a crash.
      if (timer.tick % 3 == 0 && _player.state.playing) _saveProgress();
    });
  }

  /// What was written last: the whole history is one file, not to be written
  /// again for nothing.
  (String, int)? _savedPlace;

  Future<void> _saveProgress({
    double? positionOverride,
    double? durationOverride,
  }) async {
    if (!_tracked || _savingProgress) return;
    // While a stream is opening, the player still reports the previous episode
    // or zero: saving it would destroy the real resume point.
    if (positionOverride == null &&
        (_trying || _place < const Duration(seconds: 1))) {
      return;
    }
    _savingProgress = true;
    try {
      final positionSeconds =
          positionOverride ?? _place.inMilliseconds / 1000.0;
      final durationSeconds =
          durationOverride ??
          (_length > Duration.zero ? _length : _knownDuration).inMilliseconds /
              1000.0;
      final about = _about;
      final place = (_playingEpisode, positionSeconds.round());
      if (place == _savedPlace) return;
      if (durationSeconds > 0) {
        _knownDuration = Duration(
          milliseconds: (durationSeconds * 1000).round(),
        );
      }
      await savePlayback(
        state: PlaybackProgress(
          provider: _aboutSource,
          seriesTitle: about.seriesTitle,
          seasonTitle: about.seasonTitle,
          episodeTitle: about.episodeTitle,
          seriesUrl: about.seriesUrl,
          seasonUrl: about.seasonUrl,
          episodeUrl: about.episodeUrl,
          image: about.image,
          position: positionSeconds,
          duration: durationSeconds,
        ),
      );
      _savedPlace = place;
    } catch (_) {
      // Progress persistence must never interrupt playback.
    } finally {
      _savingProgress = false;
    }
  }

  /// Episodes downloaded by the first versions may hold a clock that starts
  /// again in the middle: the picture freezes there. Looked at once per file.
  Future<void> _repairFile() async {
    if (!_file.toLowerCase().endsWith('.ts')) return;
    final known = prefs.checkedFiles;
    if (known.contains(_file)) return;
    final slow = Timer(const Duration(seconds: 1), () {
      if (mounted && _trying) {
        setState(() => _status = tr('Réparation de la vidéo…'));
      }
    });
    try {
      final changed = await repairVideo(path: _file);
      _trace('repaired: $changed');
      await prefs.set('play.checked', [
        ...known.skip(math.max(0, known.length - 299)),
        _file,
      ], quietly: true);
    } catch (error) {
      // Played as it is.
      _trace('repair failed: $error');
    } finally {
      slow.cancel();
    }
  }

  /// The same place as online; a file watched before its page was known has
  /// one of its own.
  Future<Duration?> _fileStart() async {
    if (_tracked) {
      final resume = await _loadResume(_about);
      if (resume != null) {
        return Duration(milliseconds: ((resume.position - 5) * 1000).round());
      }
    }
    return LocalPositions.of(_file);
  }

  Future<void> _openDirect() async {
    final token = ++_token;
    setState(() {
      _trying = true;
      _status = tr('Ouverture…');
      _error = null;
      _resetQualities();
      _attemptError = _codecDoubt = null;
    });
    try {
      await _cacheReady;
      _newFlight(_file);
      await _applyDecryptionKey('');
      if (_isFile) await _repairFile();
      if (!mounted || token != _token) return;
      final start = _here > const Duration(seconds: 5)
          ? _here
          : _isFile
          ? await _fileStart()
          : null;
      if (!mounted || token != _token) return;
      await _open(_file, start: start).timeout(const Duration(seconds: 20));
      if (!mounted || token != _token) return;
      final failure = await _waitForAttemptOutcome(
        Duration(seconds: isTv ? 30 : 15),
      );
      if (!mounted || token != _token) return;
      if (failure != null) await _silence();
      if (!mounted || token != _token) return;
      setState(() {
        _trying = false;
        _status = '';
        _error = failure;
        if (failure == null) _hasPlayed = true;
      });
      if (failure == null) {
        _afterStart();
        _watchStalls();
        unawaited(_exploreQualities());
        if (_isFile) {
          _progressTimer?.cancel();
          _progressTimer = Timer.periodic(
            const Duration(seconds: 30),
            (_) => unawaited(_saveLocalPosition()),
          );
        }
        if (_local != null) unawaited(_loadSegments());
      }
    } catch (error) {
      if (mounted && token == _token) {
        setState(() {
          _trying = false;
          _status = '';
          _error = errorText(error);
        });
      }
    }
  }

  /// Wait until the stream really plays, fails, or stays silent. Returns the
  /// failure, or null. When [strict], that is when another player can be tried,
  /// a slow stream fails too; otherwise only one that sent nothing at all.
  Future<String?> _waitForAttemptOutcome(
    Duration duration, {
    bool strict = false,
  }) async {
    if (_attemptError != null) return _attemptError;
    final watcher = Completer<String?>();
    _attemptWatcher = watcher;
    // A slow device, or a slow link: what is loading is not dead.
    var patient = strict;
    late Timer timer;
    void judge() {
      if (!watcher.isCompleted) {
        final state = _player.state;
        final arriving =
            state.buffer > Duration.zero ||
            state.duration > Duration.zero ||
            (state.width ?? 0) > 0;
        if (patient && arriving) {
          patient = false;
          timer = Timer(Duration(seconds: isTv ? 25 : 12), judge);
          return;
        }
        watcher.complete(
          strict || !arriving ? tr('Le flux ne démarre pas.') : null,
        );
      }
    }

    timer = Timer(duration, judge);
    // Two increasing positions: the first event may be the reset of the
    // previous media, or the start position itself.
    Duration? first;
    final positions = _player.stream.position.listen((position) {
      if (position <= Duration.zero || watcher.isCompleted) return;
      final start = first;
      if (start == null || position < start) {
        first = position;
      } else if (position > start) {
        watcher.complete(null);
      }
    });
    var result = await watcher.future;
    timer.cancel();
    await positions.cancel();
    // mpv often gets over it with another decoder; a sound without its
    // picture is a failure.
    final doubt = _codecDoubt;
    if (result == null && doubt != null) {
      for (var i = 0; i < 16 && (_player.state.width ?? 0) == 0; i++) {
        await Future<void>.delayed(const Duration(milliseconds: 500));
      }
      if ((_player.state.width ?? 0) == 0) result = doubt;
    }
    if (identical(_attemptWatcher, watcher)) _attemptWatcher = null;
    return result;
  }

  void _retry() {
    _advanceTimer?.cancel();
    if (_players.isNotEmpty) {
      _failedPlayers.clear();
      _playSession();
    } else {
      _openDirect();
    }
  }

  /// The page of the film then only shows those that work.
  void _markPlayer(int index, bool works) {
    if (!_isLive) LivePlayers.mark(_source, _players[index], works);
  }

  void _tryNext() {
    _failedPlayers.add(_attemptIndex);
    if (_failedPlayers.length < _players.length) _playSession();
  }

  void _resetQualities() {
    _qualities.value = const [];
    _exploring.value = false;
    _exploration++;
    _explored = false;
    _choice = null;
    _stopCountdown();
  }

  Future<List<StreamVariant>> _variantsOf(StreamResult stream) async {
    try {
      return await streamVariants(
        url: stream.url,
        headers: stream.headers,
      ).timeout(const Duration(seconds: 12));
    } catch (_) {
      return const [];
    }
  }

  String _playerName(int index) => index >= 0 && index < _players.length
      ? _players[index].name
      : tr('Lecteur');

  /// A wide film in 1920x800 is what everybody calls 1080p.
  static int _qualityOf(StreamVariant variant) {
    final wanted = math.max(variant.height, variant.width * 9 ~/ 16);
    return const [
      2160,
      1440,
      1080,
      720,
      576,
      480,
      360,
      240,
    ].firstWhere((step) => wanted + step ~/ 20 >= step, orElse: () => wanted);
  }

  List<_QualityChoice> _choicesOf(
    int player,
    StreamResult stream,
    List<StreamVariant> variants, [
    StreamProbe? probe,
  ]) {
    final name = _playerName(player);
    final seen = <int>{};
    final checked = variants
        .where((variant) => variant.url == probe?.checked)
        .firstOrNull;
    final chosen = checked == null ? 0 : _qualityOf(checked);
    return [
      for (final variant in variants)
        // Best bitrate first: the others of the same height add nothing, but
        // the one that was checked suits the connection.
        if (variant.height > 0 &&
            (_qualityOf(variant) != chosen || identical(variant, checked)) &&
            seen.add(_qualityOf(variant)))
          _QualityChoice(
            player: player,
            // A link of a live stream is itself named after one quality.
            name: _isLive ? '${_qualityOf(variant)}p' : name,
            stream: stream,
            variant: variant,
            height: _qualityOf(variant),
            readyUrl: variant.url == probe?.checked ? probe!.playUrl : '',
          ),
      if (seen.isEmpty)
        _QualityChoice(
          player: player,
          name: name,
          stream: stream,
          height: heightInName(name),
          // The only quality: what was checked is what will be opened.
          readyUrl: probe?.playUrl ?? '',
        ),
    ];
  }

  /// The best quality, or the height picked by hand last time. Opening one
  /// quality directly matters: given the whole list, mpv first downloads the
  /// playlist of each of them, one after the other.
  _QualityChoice _initialChoice(_ResolvedPlayer resolved) {
    final choices = _choicesOf(
      resolved.index,
      resolved.stream!,
      resolved.variants,
      resolved.probe,
    );
    if (_preferredHeight == 0) {
      // The engine chose it for the connection, and has it ready.
      final ready = choices
          .where((choice) => choice.variant != null && choice.readyUrl != '')
          .firstOrNull;
      if (ready != null && ready.height <= _automaticHeight) return ready;
      final most = _startHeight(_playerName(resolved.index));
      return choices.firstWhere(
        (choice) => choice.height <= most,
        orElse: () => choices.last,
      );
    }
    final index = closestQuality([
      for (final choice in choices) choice.height,
    ], _preferredHeight);
    return choices[index];
  }

  /// The quality picked by hand, or any when none was.
  bool _hasWantedQuality(_ResolvedPlayer resolved) =>
      _preferredHeight == 0 ||
      _initialChoice(resolved).height == _preferredHeight;

  Future<void> _loadPreferredHeight() async {
    await StartQuality.load();
    try {
      _preferredHeight =
          (await SharedPreferences.getInstance()).getInt(_heightKey) ?? 0;
    } catch (_) {
      _preferredHeight = 0;
    }
  }

  static const _heightKey = 'freeflix.play.height';

  /// 4K needs three times the connection of 1080p: only on demand.
  static int get _automaticHeight => savingData ? 480 : 1080;

  /// In automatic quality, what this player could hold the last time.
  int _startHeight(String player) => _isLive
      ? _automaticHeight
      : StartQuality.of(_source, player, _automaticHeight);

  /// List the qualities of the current player. The others are only asked when
  /// the menu opens: the connection belongs to the video.
  Future<void> _exploreQualities([List<StreamVariant>? known]) async {
    final token = _token;
    final current = _choice;
    final index = current?.player ?? -1;
    final stream =
        current?.stream ??
        StreamResult(
          url: _masterUrl,
          headers: [
            for (final entry in _headers.entries)
              Header(name: entry.key, value: entry.value),
          ],
          decryptionKey: _decryptionKey,
        );
    if (stream.url.isEmpty) return;
    _choice ??= _QualityChoice(
      player: index,
      name: _playerName(index),
      stream: stream,
    );
    bool stale() => !mounted || token != _token;
    final own = known ?? await _variantsOf(stream);
    if (stale()) return;
    var choices = _choicesOf(index, stream, own);
    if (choices.length == 1 && choices.first.variant == null) {
      choices = [
        _QualityChoice(
          player: index,
          name: _playerName(index),
          stream: stream,
          height: _player.state.height ?? choices.first.height,
        ),
      ];
    }
    _qualities.value = [
      ...choices,
      for (final choice in _qualities.value)
        if (choice.player != index) choice,
    ];
  }

  /// Changes with the episode: answers of the previous one are dropped.
  int _exploration = 0;
  bool _explored = false;

  /// Qualities of the other players in the same language.
  Future<void> _exploreOthers() async {
    final index = _choice?.player ?? -1;
    if (_explored || _players.length < 2 || index < 0) return;
    _explored = true;
    _exploring.value = true;
    final run = _exploration;
    bool stale() => !mounted || run != _exploration;
    void add(List<_QualityChoice> choices) {
      _qualities.value = [..._qualities.value, ...choices];
    }

    final language = _players[index].language;
    final known = {for (final choice in _qualities.value) choice.player};
    // Several qualities of a live stream may share one address, whose own list
    // is already shown.
    final addresses = {for (final player in known) _players[player].url};
    bool wanted(int other) =>
        !known.contains(other) &&
        _players[other].language == language &&
        (!_isLive || addresses.add(_players[other].url));
    // Those that did not answer at the start may only have been slow.
    final queue = [
      for (var other = 0; other < _players.length; other++)
        if (wanted(other) && !_failedPlayers.contains(other)) other,
      for (var other = 0; other < _players.length; other++)
        if (wanted(other) && _failedPlayers.contains(other)) other,
    ].take(10).toList();
    Future<void> worker() async {
      while (queue.isNotEmpty && !stale()) {
        final other = queue.removeAt(0);
        final found = await _resolvePlayer(other);
        final stream = found.stream;
        if (stream == null || stale()) continue;
        add(_choicesOf(other, stream, found.variants, found.probe));
      }
    }

    await Future.wait([worker(), worker()]);
    if (!stale()) _exploring.value = false;
  }

  Future<String?> _openChoice(_QualityChoice choice, Duration position) async {
    _attemptError = _codecDoubt = null;
    await _keepPicture();
    // A live stream only keeps its last seconds: it is joined where it is now,
    // and asking for a position makes it fail.
    final start = _isLive ? Duration.zero : position;
    _headers = {
      for (final header in choice.stream.headers) header.name: header.value,
    };
    _masterUrl = choice.stream.url;
    _currentUrl = choice.url;
    _newFlight(choice.openUrl);
    try {
      await _applyDecryptionKey(choice.stream.decryptionKey);
      await _open(
        choice.openUrl,
        start: start,
      ).timeout(Duration(seconds: _isLive ? 30 : 15));
      // A slow connection may take a while to fill the first live pieces:
      // what is arriving is not a quality that failed.
      return await _waitForAttemptOutcome(
        Duration(seconds: _isLive ? 35 : 15),
        strict: !_isLive,
      );
    } catch (error) {
      return errorText(error);
    }
  }

  /// The last picture, shown until the next one comes: a screen that turns
  /// black looks like a breakdown.
  final _still = ValueNotifier<ui.Image?>(null);
  StreamSubscription<Duration>? _stillSub;
  Timer? _stillTimer;

  Future<void> _keepPicture() async {
    // The picture of a television is not ours to copy.
    if (isTv || !_hasPlayed || _still.value != null) return;
    ui.Image? picture;
    try {
      picture = await _copyPicture().timeout(const Duration(milliseconds: 500));
    } catch (_) {
      // Only for the eyes.
    }
    if (picture == null) return;
    if (!mounted) return picture.dispose();
    _still.value = picture;
    // Two positions of the new video: its first picture is there.
    Duration? first;
    unawaited(_stillSub?.cancel());
    _stillSub = _player.stream.position.listen((position) {
      if (position <= Duration.zero || (_player.state.width ?? 0) == 0) return;
      final known = first;
      if (known == null || position < known) {
        first = position;
      } else if (position > known) {
        _dropPicture();
      }
    });
    _stillTimer?.cancel();
    _stillTimer = Timer(const Duration(seconds: 50), _dropPicture);
  }

  void _dropPicture() {
    unawaited(_stillSub?.cancel());
    _stillSub = null;
    _stillTimer?.cancel();
    _stillTimer = null;
    final picture = _still.value;
    _still.value = null;
    picture?.dispose();
  }

  /// What the screen shows, without the buttons. mpv cannot give it: most
  /// often its pictures stay inside the graphics card.
  Future<ui.Image?> _copyPicture() async {
    final controller = _controller;
    final texture = controller?.id.value;
    final size = controller?.rect.value;
    if (texture == null || size == null || size.width < 2 || size.height < 2) {
      return null;
    }
    final scale = math.min(1.0, 1280 / size.width);
    final (width, height) = (size.width * scale, size.height * scale);
    final scene =
        (ui.SceneBuilder()
              ..pushClipRect(Rect.fromLTWH(0, 0, width, height))
              ..addTexture(texture, width: width, height: height)
              ..pop())
            .build();
    try {
      return await scene.toImage(width.round(), height.round());
    } finally {
      scene.dispose();
    }
  }

  /// The same live choice with a link signed now: the one found when the
  /// stream started may have expired since.
  Future<_QualityChoice> _freshLink(_QualityChoice choice) async {
    // A quality inside the playlist being watched is still valid.
    if (choice.variant != null || _metadata.seriesUrl.isEmpty) return choice;
    try {
      final detail = await openMedia(
        source: _source,
        url: _metadata.seriesUrl,
      ).timeout(const Duration(seconds: 6));
      final option = detail.players
          .where((player) => player.name == choice.name)
          .firstOrNull;
      if (option == null) return choice;
      final stream = await resolvePlay(
        source: _source,
        option: option,
      ).timeout(const Duration(seconds: 6));
      return _QualityChoice(
        player: choice.player,
        name: choice.name,
        stream: stream,
        height: choice.height,
      );
    } catch (_) {
      return choice;
    }
  }

  /// Change the quality, and the player with it if needed, at the same place.
  /// Falls back on the previous one when the new one does not start.
  Future<void> _selectChoice(
    _QualityChoice choice, {
    bool automatic = false,
    BuildContext? host,
  }) async {
    final previous = _choice;
    if (_switching || _trying) return;
    if (choice.url == _currentUrl) {
      await _rememberHeight(automatic ? 0 : choice.height);
      return;
    }
    final token = _token;
    final subtitle = _selectedSubtitle;
    setState(() {
      _switching = true;
      _choice = choice;
    });
    await _saveProgress();
    // Most often the new picture simply takes the place of the old one.
    final followed = await _followOn(choice, from: _From.seen);
    if (!mounted || token != _token) {
      _switching = false;
      return;
    }
    if (followed) {
      setState(() => _switching = false);
      await _rememberHeight(automatic ? 0 : choice.height);
      return;
    }
    // Check it while the current picture keeps playing: no black screen for a
    // quality that does not answer. A live stream is opened directly: probing
    // it first downloads its first piece twice, and on a slow connection the
    // probe timeout rejects a quality that would play a few seconds later.
    String? failure;
    if (_isLive) {
      choice = await _freshLink(choice);
    } else {
      try {
        final probe = await probeStream(
          url: choice.stream.url,
          headers: choice.stream.headers,
          maxHeight: choice.height,
          maxRate: BigInt.zero,
          qualityUrl: choice.variant?.url ?? '',
        ).timeout(const Duration(seconds: 16));
        choice = choice.ready(probe.playUrl);
      } catch (error) {
        failure = errorText(error);
      }
    }
    if (!mounted || token != _token) {
      _switching = false;
      return;
    }
    if (failure != null) {
      setState(() {
        _switching = false;
        _choice = previous;
      });
      _message(
        tr('{0} ne répond pas : retour à la qualité précédente.', [
          choice.name,
        ]),
        host: host?.mounted ?? false ? host : null,
      );
      return;
    }
    final position = _here;
    final wasPlaying = _player.state.playing;
    _choice = choice;
    failure = await _openChoice(choice, position);
    if (!mounted || token != _token) {
      _switching = false;
      return;
    }
    if (failure != null && previous != null) {
      _choice = previous;
      _message(
        tr('{0} ne répond pas : retour à la qualité précédente.', [
          choice.name,
        ]),
        host: host,
      );
      failure = await _openChoice(previous, position);
      if (!mounted || token != _token) {
        _switching = false;
        return;
      }
    } else if (failure == null) {
      _attemptIndex = choice.player >= 0 ? choice.player : _attemptIndex;
      if (choice.player >= 0) {
        PlayerMemory.remember(
          _source,
          _metadata.seriesTitle,
          _players[choice.player],
        );
      }
      // Every quality of a match was picked: none is automatic.
      unawaited(_rememberHeight(automatic && !_isLive ? 0 : choice.height));
      if (_isLive && !automatic) _keepQuality = true;
    }
    if (!wasPlaying) await _player.pause();
    if (subtitle != null) await _loadSubtitle(subtitle);
    await _restoreSound();
    if (!mounted) return;
    final lost = failure != null && _isLive;
    setState(() {
      _switching = false;
      _error = lost ? null : failure;
    });
    // The links of a live stream expire: new ones are asked, on the picture.
    if (lost) unawaited(_recover(_here));
  }

  Future<void> _rememberHeight(int height) async {
    setState(() => _preferredHeight = height);
    // Not to watch the next film in the quality of a match.
    if (_isLive) return;
    try {
      await (await SharedPreferences.getInstance()).setInt(_heightKey, height);
    } catch (_) {
      // Only a convenience.
    }
  }

  Future<void> _loadSubtitle(SubtitleOption subtitle) =>
      _player.setSubtitleTrack(
        subtitle.url.startsWith(_inside)
            ? SubtitleTrack(
                subtitle.url.substring(_inside.length),
                subtitle.label,
                subtitle.language,
              )
            : SubtitleTrack.uri(
                subtitle.url,
                title: subtitle.label,
                language: subtitle.language,
              ),
      );

  /// Before the number of a subtitle that the video itself contains.
  static const _inside = 'inside:';

  /// The subtitles of the video itself, which need no connection.
  Future<List<SubtitleOption>> _ownSubtitles() async {
    final platform = _player.platform;
    if (platform is! NativePlayer) return const [];
    final found = <SubtitleOption>[];
    try {
      final count = int.parse(await platform.getProperty('track-list/count'));
      for (var at = 0; at < count; at++) {
        Future<String> read(String name) async {
          try {
            return await platform.getProperty('track-list/$at/$name');
          } catch (_) {
            return '';
          }
        }

        if (await read('type') != 'sub' || await read('external') == 'yes') {
          continue;
        }
        final id = await read('id');
        final title = await read('title');
        final language = subtitleLanguage(await read('lang'));
        final name = language.isEmpty
            ? title.isEmpty
                  ? tr('Piste {0}', [id])
                  : title
            : language;
        found.add(
          SubtitleOption(
            source: title.isEmpty || title == name
                ? tr('Dans la vidéo')
                : '${tr('Dans la vidéo')} · $title',
            language: name,
            label: title.isEmpty ? name : title,
            url: '$_inside$id',
          ),
        );
      }
    } catch (_) {
      // Those of the sites remain.
    }
    return found;
  }

  /// Source and series being watched, also for a downloaded file.
  (String, String) get _series => _local == null
      ? (_source, _metadata.seriesTitle)
      : (_localSource, _local!.seriesTitle);

  String _remembered(String name) =>
      SeriesMemory.get(_series.$1, _series.$2, name);

  void _rememberChoice(String name, String value) =>
      unawaited(SeriesMemory.set(_series.$1, _series.$2, name, value));

  /// Sound chosen for the series, and the same loudness when wanted.
  /// The television opened the video again in another way, see [TvVideo].
  Future<void> _chooseAgain() async {
    final token = _token;
    try {
      await _player.stream.tracks
          .firstWhere((tracks) => tracks.audio.any((it) => it.language != null))
          .timeout(const Duration(seconds: 12));
    } catch (_) {
      // Nothing to choose from.
    }
    // Those of a video that starts are chosen once it plays.
    if (!mounted || token != _token || _trying || _switching) return;
    final subtitle = _selectedSubtitle;
    if (subtitle != null) await _loadSubtitle(subtitle);
    await _restoreSound();
  }

  Future<void> _restoreSound() async {
    await _evenVolume();
    final wanted = _remembered('audio');
    if (wanted.isEmpty) return;
    final track = _player.state.tracks.audio
        .where((track) => track.language == wanted)
        .firstOrNull;
    if (track != null && _player.state.track.audio.id != track.id) {
      await _player.setAudioTrack(track);
    }
  }

  Future<void> _evenVolume() async {
    final platform = _player.platform;
    if (platform is! NativePlayer) return;
    try {
      await platform.setProperty(
        'af',
        prefs.evenVolume ? 'lavfi=[dynaudnorm=f=300:g=21:p=0.9:m=6]' : '',
      );
    } catch (_) {
      // The sound stays as it is in the file.
    }
  }

  double _subtitleDelay = 0;
  double _soundDelay = 0;

  /// For a sound that is early or late on the picture.
  Future<void> _delaySound(double seconds) async {
    _soundDelay = seconds;
    final platform = _player.platform;
    if (platform is NativePlayer) {
      await platform.setProperty('audio-delay', seconds.toStringAsFixed(2));
    }
  }

  Timer? _sleep;
  DateTime? _sleepAt;
  bool _sleepAtEnd = false;

  /// Pause in [minutes], at the end of this video with 0, never with null.
  void _sleepIn(int? minutes) {
    _sleep?.cancel();
    _sleep = null;
    _sleepAtEnd = minutes == 0;
    _sleepAt = minutes == null || minutes == 0
        ? null
        : DateTime.now().add(Duration(minutes: minutes));
    if (_sleepAt != null) {
      _sleep = Timer(Duration(minutes: minutes!), () {
        _sleepAt = null;
        unawaited(_player.pause());
        // The television is what is being watched.
        unawaited(_cast?.screen.pause().catchError((Object _) {}));
        _stopCountdown();
        _refresh();
      });
    }
    _refresh();
  }

  bool get _sleeping => _sleepAtEnd || _sleepAt != null;

  void _refresh() {
    if (mounted) setState(() {});
  }

  Future<void> _delaySubtitles(double seconds) async {
    _subtitleDelay = seconds;
    final platform = _player.platform;
    if (platform is NativePlayer) {
      await platform.setProperty('sub-delay', seconds.toStringAsFixed(1));
    }
  }

  /// The files of one series are often late by the same amount.
  Future<void> _pickDelay(double seconds) async {
    await _delaySubtitles(seconds);
    _rememberChoice('delay', seconds == 0 ? '' : seconds.toStringAsFixed(1));
  }

  /// Subtitles chosen for an episode come back with the next one.
  Future<void> _restoreSubtitles() async {
    final delay = double.tryParse(_remembered('delay')) ?? 0;
    if (delay != _subtitleDelay) await _delaySubtitles(delay);
    final wanted = _subtitleLanguage.isEmpty
        ? _remembered('subtitle')
        : _subtitleLanguage;
    if (wanted.isEmpty || _selectedSubtitle != null) return;
    final token = _token;
    // "fre" on a site, "French" on another.
    final spoken = subtitleLanguage(wanted);
    bool fits(SubtitleOption option) =>
        subtitleLanguage(option.language) == spoken;
    try {
      final match =
          (await _ownSubtitles()).where(fits).firstOrNull ??
          (await _searchSubtitles()).where(fits).firstOrNull;
      if (match == null || !mounted || token != _token) return;
      await _loadSubtitle(match);
      if (mounted && token == _token) {
        setState(() => _selectedSubtitle = match);
      }
    } catch (_) {
      // They can still be picked by hand.
    }
  }

  bool get _isFile =>
      widget.sessionId.isEmpty && !_leftFile && !_file.startsWith('http');

  Future<List<SubtitleOption>> _searchSubtitles() async {
    final beside = _isFile
        ? localSubtitles(path: _file)
        : const <SubtitleOption>[];
    final here = [...await _ownSubtitles(), ...beside];
    final about = _local ?? _metadata;
    // Those of the disk do not need the connection.
    if (beside.isNotEmpty || about.seriesTitle.isEmpty) return here;
    try {
      final found = await findSubtitles(
        seriesTitle: about.seriesTitle,
        seasonTitle: about.seasonTitle,
        episodeTitle: about.episodeTitle,
        isMovie: _isMovieMetadata,
        language: contentLanguage.value,
      ).timeout(const Duration(seconds: 45));
      return [...here, ...found];
    } catch (_) {
      if (here.isEmpty) rethrow;
      return here;
    }
  }

  /// For a live stream; a film has its [_pilot].
  final _guard = QualityGuard();
  StreamSubscription<bool>? _bufferingSub;
  StreamSubscription<int?>? _rhythmSub;

  /// Ask the television for a rhythm that suits the video.
  Future<void> _followRhythm() async {
    final platform = _player.platform;
    if (platform is! NativePlayer) return;
    try {
      final rate = double.tryParse(await platform.getProperty('container-fps'));
      if (mounted && rate != null) {
        await matchScreen(rate, exact: _tv != null);
      }
    } catch (_) {
      // The usual rhythm then.
    }
  }

  /// What the player really does, to understand a picture that is not smooth.
  Future<String> _pictureReport() async {
    final platform = _player.platform;
    if (platform is! NativePlayer) return '';
    Future<String> read(String name) async {
      try {
        return await platform.getProperty(name);
      } catch (_) {
        return '';
      }
    }

    String number(String value) =>
        double.tryParse(value)?.toStringAsFixed(1) ?? '?';
    final decoder = await read('hwdec-current');
    final hardware = decoder.isNotEmpty && decoder != 'no';
    return [
      '${await read('video-codec-name')} ${_player.state.height ?? '?'}p',
      tr('{0} images/s, {1} affichées', [
        number(await read('container-fps')),
        number(await read('estimated-vf-fps')),
      ]),
      tr('{0} images perdues', [
        '${(int.tryParse(await read('frame-drop-count')) ?? 0) + (int.tryParse(await read('decoder-frame-drop-count')) ?? 0)}',
      ]),
      hardware
          ? tr('décodage par la puce ({0})', [decoder])
          : tr('décodage par le processeur'),
      if (_tv?.direct ?? false) tr('image directe à l’écran'),
      if (isTv)
        tr('son {0}, écart {1} ms', [
          await read('current-ao'),
          ((double.tryParse(await read('avsync')) ?? 0) * 1000).round(),
        ]),
      if (await screenRate() case final rate?) '${rate.toStringAsFixed(1)} Hz',
    ].join(' · ');
  }

  Duration _seen = Duration.zero;

  /// After a jump or an opening, waiting is normal.
  DateTime _settled = DateTime.now();

  void _notePosition(Duration position) {
    if ((position - _seen).abs() > const Duration(seconds: 3)) {
      _settled = DateTime.now().add(const Duration(seconds: 10));
      DesktopMedia.moved(position);
      _told = null;
    }
    // Once a second: this is called for every picture, and looks through the
    // whole season.
    if (position.inSeconds != _seen.inSeconds) {
      // Known a moment after the start, and for an episode found later.
      final about = (
        _player.state.duration,
        _hasNextEpisode,
        _hasPreviousEpisode,
        _displayTitle,
      );
      if (about != _told) {
        _told = about;
        _tellSystem();
      }
    }
    _seen = position;
  }

  void _onBuffering(bool buffering) {
    final now = DateTime.now();
    if (!buffering || _trying || _switching || !_hasPlayed || _offline) return;
    if (now.isBefore(_settled)) return;
    if (_isLive) {
      final lower = _guard.cut(now);
      unawaited(
        _gather(
          Pilot.reserve(
            cuts: lower ? 2 : _guard.recent(now),
            speed: 0,
            need: 0,
            live: true,
          ),
        ),
      );
      if (lower && !_keepQuality && !_recovering) {
        final speed = _liveLast.fold(0.0, math.max);
        unawaited(_lowerLive(speed: speed > 100e3 ? speed : 0));
      }
      return;
    }
    if (_isFile || !_viewer.sure) return;
    final flight = _flight(now);
    final to = _pilot.cut(flight);
    final cuts = _pilot.recentCuts(now);
    unawaited(
      _gather(
        Pilot.reserve(cuts: cuts, speed: flight.speed, need: _needNow(flight)),
      ),
    );
    _trace('cut $cuts, ${_describe(flight)}');
    if (_preferredHeight != 0) {
      if (cuts < 3 || _advised) return;
      _advised = true;
      _message(
        tr(
          'Ta connexion ne suit pas en {0}p. Choisis « Automatique » dans les qualités.',
          [_choice?.height ?? _preferredHeight],
        ),
      );
    } else if (to != null) {
      unawaited(_fly(to, cut: true));
    } else if (_loweredLately(now)) {
      unawaited(_unstick());
    } else if (cuts >= 2) {
      unawaited(_lowerElsewhere());
    }
  }

  /// Chooses the quality of a film as it goes.
  final _pilot = Pilot();
  final _meter = SpeedMeter();

  /// Keeps a live stream close to what is being filmed.
  final _pace = LivePace();
  double _livePace = 1;

  /// The best that the connection gave to a live stream lately, which never
  /// asks for more than it needs.
  double _livePeak = 0;

  /// What it gave in the last seconds.
  final List<double> _liveLast = [];

  /// Seconds in a row with almost nothing in reserve.
  int _thin = 0;

  /// Height of the live stream that was opened, to come back to.
  int _liveHeight = 0;

  static const _pilotStep = Duration(seconds: 1);
  Timer? _pilotTimer;
  bool _steering = false;

  /// What mpv was given to read.
  String _opened = '';

  /// The qualities of this video cannot follow each other: it is opened again
  /// at each change.
  bool _rigid = false;

  /// Those that are not made like the others, and must be opened.
  final Set<String> _unfit = {};
  bool _following = false;
  bool _advised = false;

  /// Another source was already asked for a lighter video.
  bool _soughtLighter = false;
  DateTime? _lowered;
  DateTime _renewed = DateTime(0);

  /// Counters of the engine at the last call.
  (int, int)? _counted;

  /// For how long the next piece has not come.
  Duration _lostFor = Duration.zero;

  /// Bytes still missing in the piece that the player waits for.
  int _left = 0;

  int _usualAdvance = 900;
  int? _advance;
  int? _reserve;

  /// Something else is given to mpv.
  void _newFlight(String url) {
    if (url == _opened) return;
    _opened = url;
    _rigid = false;
    _unfit.clear();
    _lostFor = Duration.zero;
    _advance = null;
    _liveLast.clear();
    _thin = 0;
    _pace.reset();
    if (_livePace != 1) {
      _livePace = 1;
      unawaited(_player.setRate(1));
    }
  }

  /// Another episode: nothing of the one before counts, but the speed.
  void _resetPilot() {
    _pilot.reset();
    _advised = _soughtLighter = false;
    _lowered = null;
  }

  bool _loweredLately(DateTime now) =>
      _lowered != null && now.difference(_lowered!).inSeconds < 60;

  /// Another quality may take the place of this one in the same video. Not on
  /// a television, whose chip is given one size for the whole film.
  bool get _canFollowOn =>
      !isTv &&
      !_isLive &&
      !_isFile &&
      !_rigid &&
      _opened.startsWith('http://127.0.0.1:') &&
      !prefs.opensAgain;

  Flight _flight(DateTime now, {int realRate = 0}) {
    final state = _player.state;
    final current = _choice;
    double seconds(Duration value) => value.inMilliseconds / 1000;
    // The list announces the worst moments; what came tells the truth.
    final said = current?.variant?.bandwidth.toInt() ?? 0;
    if (said > 0 && realRate > 0) _truth = (realRate / said).clamp(0.4, 2.5);
    final factor = _truth * state.rate.clamp(0.25, 4);
    final most = math.max(_automaticHeight, current?.height ?? 0);
    final own = [
      for (final choice in _qualities.value)
        if (choice.player == current?.player &&
            choice.height > 0 &&
            choice.height <= most)
          choice,
    ];
    final fit = [
      for (final choice in own)
        if (choice.height == current?.height ||
            !_unfit.contains(choice.variant?.url))
          choice,
    ];
    final smooth =
        _canFollowOn &&
        current?.variant != null &&
        (_unfit.isEmpty || fit.length > 1);
    return Flight(
      now: now,
      steps: [
        for (final choice in smooth ? fit : own)
          (
            height: choice.height,
            rate: ((choice.variant?.bandwidth.toInt() ?? 0) * factor).round(),
          ),
      ],
      height: current?.height ?? 0,
      speed: _meter.speed,
      ahead: math.max(0, seconds(state.buffer - state.position)),
      left: state.duration > Duration.zero
          ? seconds(state.duration - state.position)
          : double.infinity,
      smooth: smooth,
      sure: _meter.sure,
    );
  }

  /// What the qualities really need, compared to what their list says.
  double _truth = 1;

  double _needNow(Flight flight) {
    final now = flight.steps
        .where((step) => step.height == flight.height)
        .firstOrNull;
    return now == null ? 0 : Pilot.needOf(now);
  }

  String _describe(Flight flight) =>
      '${flight.height}p ${flight.smooth ? 'smooth' : 'rigid'}'
      ' speed ${(flight.speed / 1000).round()}k'
      ' needs ${(_needNow(flight) / 1000).round()}k'
      ' ahead ${flight.ahead.toStringAsFixed(1)}'
      ' lost ${_lostFor.inSeconds}';

  /// Every second: measure the connection, and give the video what suits it.
  Future<void> _steer() async {
    if (!mounted || _playerReleased) return;
    _letPass();
    if (_steering || _isFile) return;
    _steering = true;
    try {
      await _steerNow();
    } catch (error) {
      // The video goes on as it is.
      _trace('steer: $error');
    } finally {
      _steering = false;
    }
  }

  final _giveWay = GiveWay();

  /// The downloads leave the connection to the video until it has enough.
  void _letPass() {
    final state = _player.state;
    final length = state.duration;
    videoNeedsLine.value =
        !_isFile &&
        _error == null &&
        _cast == null &&
        !state.completed &&
        _giveWay.follow(
          ahead: (state.buffer - state.position).inMilliseconds / 1000,
          whole:
              !_isLive &&
              length > Duration.zero &&
              state.buffer >= length - const Duration(seconds: 3),
          waiting: _trying || !_hasPlayed || (state.playing && state.buffering),
          live: _isLive,
        );
  }

  Future<void> _steerNow() async {
    final platform = _player.platform;
    if (platform is! NativePlayer || !_opened.startsWith('http')) return;
    final traffic = videoTraffic(address: _opened);
    final now = (traffic.bytes.toInt(), traffic.busyMs.toInt());
    final before = _counted;
    _counted = now;
    _lostFor = Duration(milliseconds: traffic.lostMs.toInt());
    _left = traffic.left.toInt();
    if (before != null && now.$2 > before.$2) {
      _meter.add((now.$1 - before.$1) * 8, (now.$2 - before.$2) / 1000);
    } else if (await platform.getProperty('demuxer-cache-idle') == 'no') {
      // mpv reads it by itself.
      final speed = double.tryParse(await platform.getProperty('cache-speed'));
      if (speed != null && _isLive) {
        _livePeak = math.max(_livePeak * 0.985, speed * 8);
        _liveLast.add(speed * 8);
        if (_liveLast.length > 8) _liveLast.removeAt(0);
      } else if (speed != null && traffic.rate == BigInt.zero) {
        _meter.add(speed * 8, _pilotStep.inMilliseconds / 1000);
      }
    }
    if (!mounted || _trying || _switching || _recovering || !_hasPlayed) return;
    if (_cast != null) return;
    if (_isLive) return _steerLive();
    await _checkPicture();
    if (_lostFor > const Duration(seconds: 3)) unawaited(_renewInPlace());

    final moment = DateTime.now();
    final flight = _flight(moment, realRate: traffic.rate.toInt());
    if (_traceEnabled && moment.second % 5 == 0) _trace(_describe(flight));
    if (_pilot.recentCuts(moment) == 0) await _gather(1);
    final next = flight.steps
        .where((step) => step.height > flight.height)
        .fold<pilot.Step?>(
          null,
          (low, step) => low == null || step.height < low.height ? step : low,
        );
    await _readAhead(
      _preferredHeight != 0 || !flight.smooth
          ? _usualAdvance
          : Pilot.advance(
              usual: _usualAdvance,
              speed: flight.speed,
              nextNeed: next == null ? null : Pilot.needOf(next),
              smooth: flight.smooth,
            ),
    );
    if (_preferredHeight != 0 || !_player.state.playing || _following) return;
    final to = _pilot.follow(flight);
    if (to != null) await _fly(to);
  }

  /// What the automatic quality would be now with this player.
  _QualityChoice? get _suited {
    final own = [
      for (final choice in _qualities.value)
        if (choice.player == _choice?.player &&
            choice.height <= _automaticHeight)
          choice,
    ];
    if (own.isEmpty || _isLive || _meter.speed <= 0) return own.firstOrNull;
    final height = Pilot.fitting([
      for (final choice in own)
        (
          height: choice.height,
          rate: ((choice.variant?.bandwidth.toInt() ?? 0) * _truth).round(),
        ),
    ], _meter.speed * Pilot.share).height;
    return own.firstWhere((choice) => choice.height == height);
  }

  /// Seconds of video to have in advance.
  Future<void> _readAhead(int seconds) async {
    final platform = _player.platform;
    if (_advance == seconds || platform is! NativePlayer) return;
    _advance = seconds;
    for (final name in const ['cache-secs', 'demuxer-readahead-secs']) {
      await platform.setProperty(name, '$seconds');
    }
  }

  /// Seconds of video to wait for after a cut.
  Future<void> _gather(int seconds) async {
    final platform = _player.platform;
    if (_reserve == seconds || platform is! NativePlayer) return;
    _reserve = seconds;
    await platform.setProperty('cache-pause-wait', '$seconds');
  }

  /// Go to the quality of [height] with the same player.
  Future<void> _fly(int height, {bool cut = false}) async {
    final current = _choice;
    final choice = _qualities.value
        .where(
          (choice) =>
              choice.player == current?.player && choice.height == height,
        )
        .firstOrNull;
    if (current == null || choice == null || height == current.height) return;
    final up = height > current.height;
    final flight = _flight(DateTime.now());
    final wanted = flight.steps
        .where((step) => step.height == height)
        .firstOrNull;
    // What is in advance would hide the better picture for a long time. It is
    // only thrown away when the connection gives much more than that.
    final refresh =
        up &&
        flight.ahead > 75 &&
        wanted != null &&
        flight.speed * Pilot.share >= Pilot.needOf(wanted);
    // The heavy piece on its way would come after the end of the advance.
    final late =
        !up &&
        (cut ||
            flight.speed > 0 && _left * 8 / flight.speed > flight.ahead - 2);
    _trace(
      'quality ${current.height} -> $height'
      '${cut ? ' after a cut' : ''}${late ? ', in place of this piece' : ''}',
    );
    final (smooth, token) = (flight.smooth, _token);
    var done = await _followOn(
      choice,
      from: late
          ? _From.waited
          : refresh
          ? _From.seen
          : _From.next,
    );
    if (!mounted || token != _token) return;
    if (!done && !identical(current, _choice)) return;
    if (!done) {
      // Opening again is another decision, see [Pilot.follow].
      if (smooth && !cut) return;
      await _selectChoice(choice, automatic: true);
      if (!mounted) return;
      done = _choice?.height == height;
    }
    if (!done) return;
    final now = DateTime.now();
    _pilot.changed(now, up: up);
    _lowered = up ? null : now;
    final player = _playerName(choice.player);
    if (up) {
      await StartQuality.raised(_source, player);
    } else {
      await StartQuality.lowered(_source, player, height);
    }
  }

  /// The heavy piece that was on its way when the quality went down holds
  /// everything: take the light one in its place.
  Future<void> _unstick() async {
    final choice = _choice;
    if (choice == null) return;
    await _followOn(choice, from: _From.waited);
  }

  /// Let [choice] take the place of the quality being watched, in the same
  /// video. False when it must be opened.
  Future<bool> _followOn(
    _QualityChoice choice, {
    _From from = _From.next,
  }) async {
    final variant = choice.variant;
    final current = _choice?.variant;
    while (_following) {
      await Future<void>.delayed(const Duration(milliseconds: 100));
      if (!mounted) return false;
      // It has just been done.
      if (!_following && choice.height == _choice?.height) return true;
    }
    if (!_canFollowOn ||
        variant == null ||
        _unfit.contains(variant.url) ||
        choice.player != _attemptIndex ||
        variant.audioUrl != (current?.audioUrl ?? '')) {
      return false;
    }
    final (token, opened) = (_token, _opened);
    bool stale() => !mounted || token != _token || opened != _opened;
    _following = true;
    try {
      final state = _player.state;
      // Time for the piece to come.
      final margin = state.playing && !state.buffering ? 2 * state.rate : 0;
      final at = state.position.inMilliseconds / 1000 + margin;
      final until = state.buffer.inMilliseconds / 1000;
      final start = await switchQuality(
        address: opened,
        qualityUrl: variant.url,
        at: switch (from) {
          _From.next => -1,
          _From.seen => at,
          _From.waited => double.infinity,
        },
      );
      if (stale()) return false;
      if (start < 0) {
        _trace('no way to follow with ${choice.height}p: $start');
        if (start == -1) _rigid = true;
        if (start == -3) _unfit.add(variant.url);
        return false;
      }
      _trace('${choice.height}p from ${start.toStringAsFixed(1)} s');
      // Later than asked: the piece being waited for was nearly there.
      final there = switch (from) {
        _From.next => false,
        _From.seen => start <= at,
        _From.waited => start <= until + 0.5,
      };
      if (there) await _showNow(start, stale);
      if (stale()) return false;
      _currentUrl = choice.url;
      _expected = (start, choice, DateTime.now());
      setState(() => _choice = choice.ready(opened));
      return true;
    } finally {
      _following = false;
    }
  }

  /// Read again from the picture on the screen: the piece that starts at
  /// [start] is ready. The picture stands still for a blink.
  Future<void> _showNow(double start, bool Function() stale) async {
    final platform = _player.platform;
    if (platform is! NativePlayer) return;
    // Until there, what is in advance is shown to its end.
    double place() => _player.state.position.inMilliseconds / 1000;
    for (var i = 0; i < 400; i++) {
      if (place() >= start || _player.state.buffering && place() > start - 1) {
        break;
      }
      await Future<void>.delayed(const Duration(milliseconds: 100));
      if (stale()) return;
    }
    _settled = DateTime.now().add(const Duration(seconds: 6));
    // Times mpv really read again, and not from what it has in memory.
    Future<int> reads() async {
      final state = await platform.getProperty('demuxer-cache-state');
      final count = RegExp(r'low-level-seeks"?\s*[:=]\s*(\d+)')
          .firstMatch(state);
      return int.tryParse(count?.group(1) ?? '') ?? -1;
    }

    final before = await reads();
    // What mpv has in advance is of the other quality: it must forget it.
    await platform.setProperty('demuxer-seekable-cache', 'no');
    try {
      for (var i = 0; i < 8; i++) {
        // It hears of the change above only between two reads: end this one.
        releasePiece(address: _opened);
        await Future<void>.delayed(const Duration(milliseconds: 40));
        if (stale()) return;
        final now = place();
        // The last images before it may be missing for a few hundredths.
        final to = now < start && now > start - 1 ? start : now;
        await _player.seek(Duration(milliseconds: (to * 1000).ceil()));
        releasePiece(address: _opened);
        await Future<void>.delayed(const Duration(milliseconds: 90));
        if (stale()) return;
        final after = await reads();
        if (after > before || (after < 0 && i >= 2)) break;
        _trace('read again: try ${i + 2}');
      }
    } finally {
      await platform.setProperty('demuxer-seekable-cache', 'auto');
    }
  }

  /// Where another quality should appear, and since when it is waited for.
  (double, _QualityChoice, DateTime)? _expected;
  (Duration, DateTime)? _frozen;

  /// Some chips cannot change the size of the picture on the way: the video is
  /// opened again, and the next ones too.
  Future<void> _checkPicture() async {
    final expected = _expected;
    if (expected == null || !_player.state.playing) return;
    final state = _player.state;
    final place = state.position.inMilliseconds / 1000;
    final ahead = (state.buffer - state.position).inMilliseconds / 1000;
    // Without anything to show, standing still says nothing.
    if (place < expected.$1 || state.buffering || ahead < 1.5) {
      _frozen = null;
      return;
    }
    final now = DateTime.now();
    if (place > expected.$1 + 6) {
      _expected = _frozen = null;
      return;
    }
    final since = _frozen;
    if (since == null || since.$1 != state.position) {
      _frozen = (state.position, now);
      return;
    }
    if (now.difference(since.$2) < const Duration(seconds: 5)) return;
    _expected = _frozen = null;
    _trace('this device does not take another size');
    _rigid = true;
    await prefs.set('play.again', true, quietly: true);
    if (!mounted || _switching || _trying) return;
    setState(() => _switching = true);
    final failure = await _openChoice(expected.$2, _here);
    if (!mounted) return;
    setState(() => _switching = false);
    if (failure == null) unawaited(_restoreTracks());
  }

  /// The link no longer gives anything, often because it has expired: take a
  /// new one, without touching the picture.
  Future<void> _renewInPlace() async {
    final index = _attemptIndex;
    final current = _choice;
    if (_following || current == null || index < 0 || isTv) return;
    if (DateTime.now().difference(_renewed) < const Duration(seconds: 15)) {
      return;
    }
    _renewed = DateTime.now();
    if (!await isOnline(_masterUrl)) return;
    final (token, opened) = (_token, _opened);
    bool stale() =>
        !mounted || token != _token || opened != _opened || _switching;
    if (stale()) return;
    final found = await _resolvePlayer(index);
    final stream = found.stream;
    if (stale() || stream == null || _following) return;
    final fresh = _choicesOf(index, stream, found.variants, found.probe);
    final same = fresh
        .where((choice) => choice.height == current.height)
        .firstOrNull;
    if (same == null) return;
    _following = true;
    try {
      final start = await switchQuality(
        address: opened,
        qualityUrl: same.url,
        at: -1,
      );
      _trace('link renewed: $start');
      if (stale() || start < 0) return;
      _masterUrl = stream.url;
      _currentUrl = same.url;
      _qualities.value = [
        ...fresh,
        for (final choice in _qualities.value)
          if (choice.player != index) choice,
      ];
      setState(() => _choice = same.ready(opened));
    } finally {
      _following = false;
    }
  }

  /// This player has nothing lighter: another one may.
  Future<void> _lowerElsewhere() async {
    final current = _choice;
    if (_soughtLighter || current == null || _players.length < 2) return;
    _soughtLighter = true;
    final height = current.height > 0
        ? current.height
        : _player.state.height ?? 0;
    if (height <= 360) return;
    await _exploreOthers();
    if (!mounted || !identical(current, _choice)) return;
    if (_switching || _trying || _recovering || _preferredHeight != 0) return;
    final lower = [
      for (final choice in _qualities.value)
        if (choice.height > 0 && choice.height < height) choice,
    ]..sort((a, b) => b.height.compareTo(a.height));
    if (lower.isEmpty) return;
    final to = Pilot.fitting([
      for (final choice in lower)
        (height: choice.height, rate: choice.variant?.bandwidth.toInt() ?? 0),
    ], _meter.speed * Pilot.share);
    _trace('lighter elsewhere: ${to.height}p');
    await _selectChoice(
      lower.firstWhere((choice) => choice.height == to.height),
      automatic: true,
    );
  }

  /// The first piece takes too long for this connection: take a lighter one
  /// before the viewer gets tired of waiting.
  Future<void> _hurry(int token, Duration? start) async {
    final opened = _opened;
    final before = videoTraffic(address: opened);
    for (final wait in const [4, 4, 6]) {
      await Future<void>.delayed(Duration(seconds: wait));
      if (!mounted || token != _token || opened != _opened || !_trying) return;
      if (_isLive || _preferredHeight != 0) return;
      if (_attemptWatcher == null) continue;
      final current = _choice;
      final variant = current?.variant;
      if (current == null || variant == null) return;
      final now = videoTraffic(address: opened);
      final seconds = (now.busyMs - before.busyMs).toInt() / 1000;
      if (seconds < 2) continue;
      final speed = (now.bytes - before.bytes).toInt() * 8 / seconds;
      if (speed <= 0 || speed > variant.bandwidth.toInt() * 0.6) continue;
      final lower = [
        for (final choice in _qualities.value)
          if (choice.player == current.player &&
              choice.variant != null &&
              choice.height < current.height)
            choice,
      ];
      if (lower.isEmpty) return;
      final height = Pilot.fitting([
        for (final choice in lower)
          (height: choice.height, rate: choice.variant!.bandwidth.toInt()),
      ], speed * 0.6).height;
      final choice = lower.firstWhere((choice) => choice.height == height);
      _trace('too heavy to start: ${current.height} -> $height');
      unawaited(StartQuality.measured(speed));
      try {
        final probe = await probeStream(
          url: choice.stream.url,
          headers: choice.stream.headers,
          maxHeight: choice.height,
          maxRate: BigInt.zero,
          qualityUrl: choice.variant!.url,
        ).timeout(const Duration(seconds: 12));
        if (!mounted || token != _token || opened != _opened || !_trying) {
          return;
        }
        final ready = choice.ready(probe.playUrl);
        _choice = ready;
        _currentUrl = ready.url;
        _newFlight(ready.openUrl);
        await _open(ready.openUrl, start: start);
      } catch (_) {
        // The heavy one may still come.
      }
      return;
    }
  }

  /// The speed of today is where the next video starts from.
  Future<void> _rememberSpeed() async {
    if (_isLive || _isFile) return;
    await StartQuality.measured(_meter.speed);
  }

  /// A little slower when the reserve melts, a little faster to catch up, and
  /// back to the first quality once the connection is better.
  Future<void> _steerLive() async {
    final state = _player.state;
    if (!state.playing || state.buffering) return;
    final ahead = (state.buffer - state.position).inMilliseconds / 1000;
    if (_traceEnabled && DateTime.now().second % 5 == 0) {
      _trace(
        'live ahead ${ahead.toStringAsFixed(1)} pace ${state.rate}'
        ' peak ${(_livePeak / 1000).round()}k',
      );
    }
    // Another speed was picked by hand, and a television has no strength left.
    if (!isTv && state.rate == _livePace) {
      final pace = _pace.follow(ahead);
      if (pace != _livePace) {
        _trace('live pace $pace, ${ahead.toStringAsFixed(1)} s in reserve');
        _livePace = pace;
        await _player.setRate(pace);
      }
    }
    final now = DateTime.now();
    if (_guard.recent(now) == 0) await _gather(3);
    // Nothing waits for the cut: a connection that gives less than the picture
    // needs will not catch up.
    final usual = _pace.usual;
    _thin = usual != null && ahead < math.min(4, usual * 0.5) ? _thin + 1 : 0;
    if (_thin >= 3 && !_keepQuality && _liveLast.length >= 5) {
      final speed = _liveLast.reduce(math.max);
      // Almost nothing comes: the stream itself is late.
      if (speed > 100e3 && speed < await _liveNeed() * 1.1) {
        _thin = 0;
        _trace('live too heavy: ${(speed / 1000).round()}k');
        _guard.lowered(now);
        await _lowerLive(speed: speed);
        return;
      }
    }
    final height = _choice?.height ?? 0;
    if (_keepQuality || height == 0 || height >= _liveHeight) return;
    final better = [
      for (final choice in _qualities.value)
        if (choice.height > height && choice.height <= _liveHeight) choice,
    ]..sort((a, b) => a.height.compareTo(b.height));
    if (better.isEmpty) return;
    final next = better.first;
    final need = Pilot.needOf((
      height: next.height,
      rate: next.variant?.bandwidth.toInt() ?? 0,
    ));
    if (!_guard.mayRaise(now, enough: ahead >= 5 && _livePeak > need * 1.4)) {
      return;
    }
    _message(tr('Connexion meilleure : retour en {0}p.', [next.height]));
    await _selectChoice(next, automatic: true);
  }

  /// What the live picture needs, in bits per second.
  Future<double> _liveNeed() async {
    final platform = _player.platform;
    if (platform is NativePlayer) {
      final real = double.tryParse(await platform.getProperty('video-bitrate'));
      if (real != null && real > 50e3) return real * 1.08;
    }
    final choice = _choice;
    return Pilot.needOf((
      height: choice?.height ?? 0,
      rate: choice?.variant?.bandwidth.toInt() ?? 0,
    ));
  }

  /// The viewer changed the quality of this match by hand: it stays.
  bool _keepQuality = false;

  /// The picture of a match keeps stopping: the next quality below.
  /// With the [speed] of the connection, straight to what it can carry.
  Future<void> _lowerLive({bool heavy = false, double speed = 0}) async {
    final height = _choice?.height ?? 0;
    if (height == 0) return;
    // Compared to what such a height usually needs.
    final usual = Pilot.needOf((height: height, rate: 0));
    final share = (await _liveNeed() / usual).clamp(0.3, 2.0);
    await _exploreOthers();
    if (!mounted || _switching || _trying || _recovering) return;
    final lower = [
      for (final choice in _qualities.value)
        if (choice.height > 0 && choice.height < height) choice,
    ]..sort((a, b) => b.height.compareTo(a.height));
    if (lower.isEmpty) return;
    final to = speed <= 0
        ? lower.first
        : lower.firstWhere(
            (choice) =>
                Pilot.needOf((height: choice.height, rate: 0)) * share <=
                speed * 0.8,
            orElse: () => lower.last,
          );
    _message(
      heavy
          ? tr('Vidéo trop lourde pour cette télé : passage en {0}p.', [
              to.height,
            ])
          : tr('Connexion trop lente : passage en {0}p.', [to.height]),
    );
    await _selectChoice(to, automatic: true);
  }

  /// One step down with the same player, only in automatic quality: the
  /// television cannot follow.
  Future<void> _lighten() async {
    final current = _choice;
    if (current == null || _preferredHeight != 0) return;
    final steps = [
      for (final choice in _qualities.value)
        if (choice.player == current.player &&
            choice.height > 0 &&
            choice.height < current.height)
          choice.height,
    ]..sort();
    if (steps.isNotEmpty) await _fly(steps.last, cut: true);
  }

  static const _usageStep = Duration(seconds: 3);
  Timer? _usageTimer;

  Duration _countedBuffer = Duration.zero;

  Future<void> _countData() async {
    // Paused with nothing more to read: nothing to count.
    final buffer = _player.state.buffer;
    final still = !_player.state.playing && buffer == _countedBuffer;
    _countedBuffer = buffer;
    if (still) return;
    if (isTv) unawaited(_watchPicture());
    final platform = _player.platform;
    if (platform is! NativePlayer || !_currentUrl.startsWith('http')) return;
    try {
      final speed = double.tryParse(await platform.getProperty('cache-speed'));
      DataUsage.addVideo((speed ?? 0) * _usageStep.inSeconds);
    } catch (_) {
      // Only an indication.
    }
  }

  final _pictures = PictureGuard();
  DateTime? _pictured;

  /// A television that cannot follow gets a lighter video, instead of one that
  /// stumbles until the end.
  Future<void> _watchPicture() async {
    final platform = _player.platform;
    if (platform is! NativePlayer) return;
    final now = DateTime.now();
    final since = _pictured;
    _pictured = now;
    if (!_player.state.playing ||
        _player.state.buffering ||
        _trying ||
        _switching ||
        !_hasPlayed) {
      return _pictures.reset();
    }
    try {
      await _tv?.check();
      if (_traceEnabled) {
        _trace(
          'sound ${await platform.getProperty('current-ao')}'
          ' gap ${await platform.getProperty('avsync')}'
          ' moved ${await platform.getProperty('total-avsync-change')}'
          ' lost ${await platform.getProperty('frame-drop-count')}',
        );
      }
      // After a jump or an opening, a few late pictures are normal.
      if (since == null || now.isBefore(_settled)) return _pictures.reset();
      final counts = [
        for (final name in ['frame-drop-count', 'decoder-frame-drop-count'])
          int.tryParse(await platform.getProperty(name)) ?? 0,
      ];
      final rate = double.tryParse(await platform.getProperty('container-fps'));
      final seconds = now.difference(since).inMilliseconds / 1000;
      final shown = (rate ?? 25).clamp(10, 60) * _player.state.rate * seconds;
      if (!_pictures.late(counts[0] + counts[1], shown)) return;
      _trace('late pictures ${counts.join('+')}');
      // The processor decodes: first let it skip the finishing touches.
      const finish = 'vd-lavc-skiploopfilter';
      final decoder = await platform.getProperty('hwdec-current');
      if (!decoder.startsWith('mediacodec') &&
          await platform.getProperty(finish) != 'all') {
        await platform.setProperty(finish, 'all');
        await platform.setProperty('framedrop', 'decoder+vo');
        return;
      }
      if (_isLive) {
        if (!_keepQuality && !_recovering) unawaited(_lowerLive(heavy: true));
      } else {
        unawaited(_lighten());
      }
    } catch (_) {
      // Only a help.
    }
  }

  Future<void> _loadSegments() async {
    final about = _local ?? _metadata;
    if (_isLive || (_local == null && !_metadata.resumable)) return;
    final episode = _playingEpisode;
    try {
      final duration = _player.state.duration > Duration.zero
          ? _player.state.duration
          : await _player.stream.duration
                .firstWhere((value) => value > Duration.zero)
                .timeout(const Duration(seconds: 20));
      final seconds = duration.inMilliseconds / 1000;
      if (!mounted || episode != _playingEpisode) return;
      // Another player may have another cut, where everything has moved.
      if ((seconds - _partsLength).abs() < 2) return;
      _partsLength = seconds;
      // Already there if nobody answers.
      _parts.segments = completeSegments(const [], seconds, series: _isSeries);
      final found = _traceEnabled && _source == 'Test'
          ? testSegments(seconds)
          : await skipSegments(
              source: _local == null ? _source : _localSource,
              seriesTitle: about.seriesTitle,
              seasonTitle: about.seasonTitle,
              episodeTitle: about.episodeTitle,
              duration: seconds,
            );
      if (!mounted || episode != _playingEpisode || seconds != _partsLength) {
        return;
      }
      _parts.segments = completeSegments(found, seconds, series: _isSeries);
    } catch (_) {
      // Only a convenience.
    }
  }

  void _followSegments(Duration position) {
    if (!_isLive) {
      final back = _viewer.tell(position, DateTime.now());
      if (back != null) {
        _trace('plays at $position instead of $back');
        unawaited(_player.seek(back));
      }
    }
    _notePosition(position);
    unawaited(_syncAniList());
    final current = _trying ? null : _parts.at(position.inMilliseconds / 1000);
    if (current == _segment.value) return;
    _segment.value = current;
    if (current?.kind == 'outro') {
      unawaited(_prepareNextEpisode().then((_) => _readyNext()));
    }
  }

  /// What the button of [segment] does: a scene that follows the credits is
  /// not to be missed.
  bool _leadsToNext(SkipSegment segment) =>
      segment.kind == 'outro' &&
      _hasNextEpisode &&
      !sceneFollows(segment, _partsLength);

  /// Only the end of the file leads to the next episode by itself.
  Future<void> _skipSegment() async {
    final segment = _segment.value;
    if (segment == null) return;
    _segment.value = null;
    if (_leadsToNext(segment)) {
      await _playNext();
      return;
    }
    _parts.skip(segment);
    // Some streams never answer when asked for their very last moment.
    final last = _partsLength > 0 ? _partsLength - 1 : segment.end;
    final target = Duration(
      milliseconds: (math.min(segment.end, last) * 1000).round(),
    );
    await (_cast?.screen.seek(target) ?? _jump(target));
  }

  /// The end was reached: find the next episode, even if the connection blinks,
  /// then count down.
  Future<void> _leadOn() async {
    final episode = _playingEpisode;
    for (final pause in const [0, 3, 8]) {
      await Future<void>.delayed(Duration(seconds: pause));
      if (!mounted || episode != _playingEpisode) return;
      if (!_player.state.completed) return;
      await _prepareNextEpisode();
      if (_nextEpisode != null || !_nextFailed) break;
    }
    if (!mounted || episode != _playingEpisode) return;
    _startCountdown();
    // The video was too short, or the list came late.
    unawaited(_readyNext());
  }

  void _startCountdown() {
    if (!mounted || !_hasNextEpisode || _nextCountdown != null) return;
    if (!prefs.autoNext || _sleepAtEnd) return;
    if (!_player.state.completed || _cutShort) return;
    setState(() => _nextCountdown = _countdownFrom);
    _countdownTimer = Timer.periodic(const Duration(seconds: 1), (timer) {
      final left = (_nextCountdown ?? 1) - 1;
      if (!mounted) return timer.cancel();
      if (left > 0) {
        setState(() => _nextCountdown = left);
      } else {
        setState(_stopCountdown);
        unawaited(_playNext());
      }
    });
  }

  void _cancelCountdown() => setState(_stopCountdown);

  void _stopCountdown() {
    _countdownTimer?.cancel();
    _countdownTimer = null;
    _nextCountdown = null;
  }

  @override
  void dispose() {
    _nextAhead.stop();
    _sleep?.cancel();
    if (_mini) {
      _mini = false;
      unawaited(_restoreWindow());
    } else if (_fullscreen) {
      _fullscreen = false;
      unawaited(_exitFullscreenWindow());
    }
    if (_supportsMiniWindow) {
      try {
        windowManager.removeListener(this);
        unawaited(windowManager.setPreventClose(false));
      } catch (_) {
        // Window manager is optional; playback works without it.
      }
    }
    if (!_supportsMiniWindow) {
      unawaited(SystemChrome.setPreferredOrientations(const []));
      unawaited(SystemChrome.setEnabledSystemUIMode(SystemUiMode.edgeToEdge));
    }
    // Not while the page is being removed: others listen to it.
    scheduleMicrotask(() {
      watching.value = false;
      videoNeedsLine.value = false;
    });
    _usageTimer?.cancel();
    _pilotTimer?.cancel();
    unawaited(_stillSub?.cancel());
    _stillTimer?.cancel();
    // Whoever still shows it has its own copy.
    _still.value?.dispose();
    unawaited(_rememberSpeed());
    _bufferingSub?.cancel();
    _rhythmSub?.cancel();
    if (isTv) unawaited(matchScreen(0));
    unawaited(DataUsage.save());
    _segmentSub?.cancel();
    _segment.dispose();
    _advanceTimer?.cancel();
    _progressTimer?.cancel();
    _countdownTimer?.cancel();
    _stallTimer?.cancel();
    if (isPhone) {
      onPictureInPicture = null;
      onPictureInPictureToggle = null;
      unawaited(updatePictureInPicture(playing: false, leave: true));
      unawaited(resetScreenBrightness());
    }
    final cast = _cast;
    if (cast != null) {
      cast.status.removeListener(_followCast);
      unawaited(cast.close());
    }
    _playingSub?.cancel();
    if (onSystemCommand == _obeySystem) {
      onSystemCommand = null;
      unawaited(DesktopMedia.close());
    }
    WidgetsBinding.instance.removeObserver(this);
    unawaited(_saveLocalPosition());
    if (_tracked) {
      unawaited(_saveProgress());
      if (!_watchRecorded && !_trying && _here > const Duration(seconds: 10)) {
        unawaited(_recordWatchOnce());
      }
    }
    _completedSub?.cancel();
    _errorSub?.cancel();
    if (!_playerReleased) {
      // The surface goes last: mpv may still be writing on it.
      final tv = _tv;
      final live = _isLive;
      unawaited(
        _player.dispose().whenComplete(() async {
          await tv?.close();
          if (live) return;
          if (isPhone) await forgetVideo();
          if (isTv) await PosterProvider.prune();
        }),
      );
    }
    _qualities.dispose();
    _exploring.dispose();
    super.dispose();
  }

  /// mpv calls back into Dart from its own threads: if the application goes
  /// away first, it crashes, and the position of the last seconds is lost.
  @override
  Future<void> onWindowClose() async {
    if (_playerReleased) return;
    _playerReleased = true;
    _token++;
    _advanceTimer?.cancel();
    _progressTimer?.cancel();
    try {
      if (_tracked) {
        await _saveProgress().timeout(const Duration(seconds: 2));
        if (_here > const Duration(seconds: 10)) {
          await _recordWatchOnce().timeout(const Duration(seconds: 1));
        }
      }
      await _saveLocalPosition().timeout(const Duration(seconds: 1));
      await DataUsage.save().timeout(const Duration(seconds: 1));
      await _cast?.close().timeout(const Duration(seconds: 3));
      await _player.dispose().timeout(const Duration(seconds: 3));
    } catch (_) {
      // Never keep the window open because of the player.
    }
    await windowManager.destroy();
  }

  Map<String, String> _parseHeaders(String raw) {
    if (raw.trim().isEmpty) return const {};
    try {
      final decoded = jsonDecode(raw);
      if (decoded is! List) return const {};
      return {
        for (final item in decoded)
          if (item is Map && item['name'] is String && item['value'] is String)
            item['name'] as String: item['value'] as String,
      };
    } catch (_) {
      return const {};
    }
  }

  /// Sport and channels: no beginning, no end, nothing to resume.
  bool get _isLive =>
      _source == 'Live TV' ||
      _source == 'live' ||
      _source == 'FreeFlix Live' ||
      _source == 'FreeFlix Sports' ||
      _source == guideSource;

  bool get _isSeries {
    if (_local != null) return _files.length > 1;
    final season = _metadata.seasonTitle.toLowerCase();
    return _metadata.resumable &&
        season != 'movie' &&
        season != 'film' &&
        (_metadata.playlist.length > 1 || _metadata.seasonUrl.isNotEmpty);
  }

  Future<void>? _playlistLoading;

  /// The season is known when the video starts from its page, but not when it
  /// is resumed from the home page.
  Future<void> _loadPlaylist() {
    if (_local != null) return _loadFiles();
    if (_metadata.playlist.length > 1 || !_isSeries) return Future.value();
    return _playlistLoading ??= _fetchPlaylist().whenComplete(
      () => _playlistLoading = null,
    );
  }

  /// Asked again each time: a download may have ended meanwhile.
  Future<void> _loadFiles() async {
    if (_local == null) return;
    try {
      final jobs = await downloadJobs();
      final found = localEpisodes(jobs, _file)
          .where((job) => job.path == _file || File(job.path).existsSync())
          .toList();
      if (mounted) setState(() => _files = found);
    } catch (_) {
      // The episode being watched does not need the list.
    }
  }

  Future<void> _openFile(String path) async {
    final job = _files.where((job) => job.path == path).firstOrNull;
    if (job == null || path == _file) return;
    if (_hasPlayed) {
      unawaited(_player.pause());
      if (_place > const Duration(seconds: 10)) unawaited(_recordWatchOnce());
    }
    await _saveLocalPosition();
    if (!mounted) return;
    _castHolds = false;
    setState(() {
      _stopCountdown();
      _file = _masterUrl = _currentUrl = path;
      _local = localMetadata(job);
      _localSource = localSource(job);
      _watchRecorded = false;
      _title = job.title;
      _nextEpisode = null;
      _selectedSubtitle = null;
      _parts.clear();
      _partsLength = 0;
      _segment.value = null;
      _hasPlayed = false;
    });
    await _openDirect();
  }

  Future<void> _saveLocalPosition() async {
    if (!_isFile || _trying || !_hasPlayed) return;
    if (_tracked) {
      await _saveProgress();
      await LocalPositions.forget(_file);
      return;
    }
    final (position, duration) = (_place, _length);
    final place = (_file, position.inSeconds);
    if (place == _savedPlace) return;
    _savedPlace = place;
    await LocalPositions.save(_file, position, duration);
  }

  Future<void> _fetchPlaylist() async {
    try {
      final season = await openSeason(
        source: _source,
        url: _metadata.seasonUrl,
      ).timeout(const Duration(seconds: 40));
      if (!mounted) return;
      final language = _players.firstOrNull?.language ?? '';
      final lists = [
        // The version being watched first.
        for (final group in [
          ...season.groups.where((group) => group.language == language),
          ...season.groups.where((group) => group.language != language),
        ])
          [
            for (final episode in group.episodes)
              PlaylistEntry(
                title: episode.title,
                url: episode.url,
                players: episode.players,
              ),
          ],
      ].where((list) => list.isNotEmpty).toList();
      if (lists.isEmpty) return;
      final list = lists.firstWhere(
        (list) =>
            _currentEntry(list) >= 0 &&
            list.any(
              (entry) =>
                  entry.players.any((player) => player.language == language),
            ),
        orElse: () => lists.firstWhere(
          (list) => _currentEntry(list) >= 0,
          orElse: () => lists.first,
        ),
      );
      setState(() => _metadata = _metadata.copyWith(playlist: list));
    } catch (_) {
      // The episode being watched does not need the list.
    }
  }

  static final _digits = RegExp(r'\d+');

  /// Place of the current episode. Older history entries only share its number.
  int _currentEntry(List<PlaylistEntry> entries) {
    if (_local != null) return entries.indexWhere((e) => e.url == _file);
    final url = _metadata.episodeUrl;
    if (url.isNotEmpty) {
      final index = entries.indexWhere((entry) => entry.url == url);
      if (index >= 0) return index;
    }
    final title = _metadata.episodeTitle;
    if (title.isEmpty) return -1;
    final index = entries.indexWhere((entry) => entry.title == title);
    if (index >= 0) return index;
    final number = _digits.firstMatch(title)?.group(0);
    if (number == null) return -1;
    return entries.indexWhere(
      (entry) => _digits.firstMatch(entry.title)?.group(0) == number,
    );
  }

  String get _playingEpisode => _local == null ? _metadata.episodeUrl : _file;

  /// Whoever asks waits for the search already under way, unless it is for the
  /// episode before.
  Future<void> _prepareNextEpisode() {
    final episode = _playingEpisode;
    final running = _nextLookup;
    if (running != null && running.$1 == episode) return running.$2;
    final lookup = _findNextEpisode();
    _nextLookup = (episode, lookup);
    return lookup.whenComplete(() {
      if (identical(_nextLookup?.$2, lookup)) _nextLookup = null;
    });
  }

  Future<void> _findNextEpisode() async {
    if (_local != null) {
      await _loadFiles();
      final entries = _playlistEntries();
      final index = _currentEntry(entries);
      if (!mounted || index < 0) return;
      if (index + 1 >= entries.length) return await _findNextOnline();
      final next = entries[index + 1];
      setState(
        () => _nextEpisode = NextEpisode(
          episodeTitle: next.title,
          episodeUrl: next.url,
          players: const [],
        ),
      );
      return;
    }
    if (_nextEpisode != null || !_metadata.resumable) return;
    final season = _metadata.seasonTitle.toLowerCase();
    if (season == 'movie' || season == 'film') return;
    final current = _metadata.episodeUrl;
    _nextFailed = false;
    try {
      // The list keeps the language being watched (VF or VOSTFR).
      await _loadPlaylist();
      if (!mounted || current != _metadata.episodeUrl) return;
      final entries = _metadata.playlist;
      final index = _currentEntry(entries);
      if (index >= 0) {
        if (index + 1 >= entries.length) return await _findNextSeason();
        final entry = entries[index + 1];
        final players = entry.players.isNotEmpty
            ? entry.players
            : await episodePlayers(
                source: _source,
                url: entry.url,
              ).timeout(const Duration(seconds: 45));
        if (!mounted || players.isEmpty || current != _metadata.episodeUrl) {
          return;
        }
        setState(
          () => _nextEpisode = NextEpisode(
            episodeTitle: entry.title,
            episodeUrl: entry.url,
            players: players,
          ),
        );
        return;
      }
      final next = await nextEpisode(
        source: _source,
        seriesTitle: _metadata.seriesTitle,
        seasonTitle: _metadata.seasonTitle,
        sourceSeasonUrl: _metadata.seasonUrl,
        episodeTitle: _metadata.episodeTitle,
        seriesUrl: _metadata.seriesUrl,
        episodeUrl: _metadata.episodeUrl,
        image: _metadata.image,
        language: _players.firstOrNull?.language ?? '',
      ).timeout(const Duration(seconds: 45));
      // Another episode was chosen meanwhile: this is the next of the old one.
      if (!mounted || current != _metadata.episodeUrl) return;
      if (next == null) return await _findNextSeason();
      setState(() => _nextEpisode = next);
    } catch (_) {
      // Playback does not depend on it; the end of the video asks again.
      if (current == _metadata.episodeUrl) _nextFailed = true;
    }
  }

  /// The next one is not on the disk: its page is known, so it can be played
  /// online. Never by itself on a connection that is counted.
  Future<void> _findNextOnline() async {
    if (_nextEpisode != null || !_tracked || _isMovieMetadata || savingData) {
      return;
    }
    final about = _about;
    final current = _playingEpisode;
    _nextFailed = false;
    try {
      final next = await nextEpisode(
        source: _aboutSource,
        seriesTitle: about.seriesTitle,
        seasonTitle: about.seasonTitle,
        sourceSeasonUrl: about.seasonUrl,
        episodeTitle: about.episodeTitle,
        seriesUrl: about.seriesUrl,
        episodeUrl: about.episodeUrl,
        image: about.image,
        language: about.language,
      ).timeout(const Duration(seconds: 45));
      if (!mounted || current != _playingEpisode) return;
      if (next == null) return await _findNextSeason();
      if (next.players.isNotEmpty) setState(() => _nextEpisode = next);
    } catch (_) {
      if (current == _playingEpisode) _nextFailed = true;
    }
  }

  /// Season of [_nextEpisode] when it is not this one.
  PlaybackMetadata? _nextSeason;

  /// The last episode of a season leads to the first of the next one.
  Future<void> _findNextSeason() async {
    final current = _playingEpisode;
    final about = _about;
    final source = _aboutSource;
    final language = _local == null
        ? _players.firstOrNull?.language ?? ''
        : about.language;
    if (about.seriesUrl.isEmpty) return;
    final page = await openMedia(
      source: source,
      url: about.seriesUrl,
    ).timeout(const Duration(seconds: 45));
    final season = seasonAfter(
      page.seasons,
      about.seasonTitle,
      about.seasonUrl,
    );
    if (season == null || !mounted) return;
    final group = await versionOf(
      source,
      about.seriesTitle,
      season,
      language,
    ).timeout(const Duration(seconds: 45));
    final first = group?.episodes.firstOrNull;
    if (group == null || first == null || !mounted) return;
    final players = first.players.isNotEmpty
        ? first.players
        : await episodePlayers(
            source: source,
            url: first.url,
          ).timeout(const Duration(seconds: 45));
    if (!mounted || players.isEmpty || current != _playingEpisode) return;
    setState(() {
      _nextSeason = about.copyWith(
        seasonTitle: season.title,
        seasonUrl: season.url,
        playlist: [
          for (final episode in group.episodes)
            PlaylistEntry(
              title: episode.title,
              url: episode.url,
              players: episode.players,
            ),
        ],
      );
      _nextEpisode = NextEpisode(
        episodeTitle: first.title,
        episodeUrl: first.url,
        players: players,
      );
    });
  }

  /// The next episode, ready before the end of this one.
  final _nextAhead = NextAhead();

  Future<void> _readyNext() async {
    final next = _nextEpisode;
    // To the end of this one, and no further.
    if (next == null || next.players.isEmpty || _sleepAtEnd) return;
    final metadata = _nextSeason ?? _about;
    await _nextAhead.follow(
      source: _aboutSource,
      episode: next.episodeUrl,
      players: PlayerMemory.sort(
        _aboutSource,
        metadata.seriesTitle,
        next.players,
      ),
      heightOf: (player) =>
          _preferredHeight == 0 ? _startHeight(player.name) : _preferredHeight,
      startOf: () async {
        final resume = await _loadResume(
          metadata.copyWith(
            episodeTitle: next.episodeTitle,
            episodeUrl: next.episodeUrl,
          ),
        );
        return resume == null ? 0 : resume.position - 5;
      },
      roomy: _nextHasRoom,
      picked: _preferredHeight != 0,
      total: _length.inMilliseconds / 1000,
      // A minute and a half of a heavy film; less where memory is short.
      memory:
          (isTv
              ? 56
              : isPhone
              ? 80
              : 180) <<
          20,
    );
  }

  /// Whether the pieces of the next episode may be loaded: never against the
  /// picture on screen, nor for nothing on a connection that is counted.
  bool _nextHasRoom() {
    if (!mounted || savingData || !prefs.autoNext || _castHolds) return false;
    final state = _player.state;
    if (state.completed) return true;
    return !state.buffering &&
        (state.buffer >= state.duration - const Duration(seconds: 3) ||
            state.buffer - state.position >= const Duration(seconds: 30));
  }

  /// Near the end: look the next episode up, then have it ready.
  void _followNext() {
    final near = nextEpisodeIsNear(_place, _length, _parts.segments);
    if (near.look) unawaited(_prepareNextEpisode());
    // Paused for the night, it would ask for new links until the morning.
    if (near.ready && (_castHolds || _player.state.playing)) {
      unawaited(_readyNext());
    }
  }

  Future<void> _playNextEpisode() async {
    final next = _nextEpisode;
    if (next == null) return;
    // Those of the disk need no player.
    if (_local != null && next.players.isEmpty) {
      return _openFile(next.episodeUrl);
    }
    await _startEpisode(
      next.episodeTitle,
      next.players,
      (_nextSeason ?? _about).copyWith(
        episodeTitle: next.episodeTitle,
        episodeUrl: next.episodeUrl,
      ),
    );
  }

  /// Play the next episode from the known lookup or the season playlist.
  Future<bool> _playNext() async {
    // Pressed twice, it would jump over an episode.
    final now = DateTime.now();
    if (now.difference(_nextAsked) < const Duration(seconds: 1)) return true;
    _nextAsked = now;
    if (_nextEpisode != null) {
      await _playNextEpisode();
      return true;
    }
    final entries = _playlistEntries();
    final index = _currentEntry(entries);
    if (index >= 0 && index + 1 < entries.length) {
      await _playPlaylistEntry(entries[index + 1]);
      return true;
    }
    return false;
  }

  Future<bool> _playPrevious() async {
    final entries = _playlistEntries();
    final index = _currentEntry(entries);
    if (index < 1) return false;
    await _playPlaylistEntry(entries[index - 1]);
    return true;
  }

  Future<void> _startEpisode(
    String title,
    List<PlayOption> players,
    PlaybackMetadata metadata,
  ) async {
    _progressTimer?.cancel();
    _nextAhead.stop();
    _entryAsked++;
    _resumeAfter = false;
    _lost = 0;
    if (_hasPlayed) {
      // Left during the credits, it was watched all the same.
      if (_place > const Duration(seconds: 10)) unawaited(_recordWatchOnce());
      unawaited(_player.pause());
      await _saveProgress();
      if (!mounted) return;
    }
    _castHolds = false;
    setState(() {
      if (_local != null) {
        _source = _localSource;
        _local = null;
        _files = const [];
        _file = '';
        _leftFile = true;
      }
      _trying = false;
      // The one that is ready goes first, else the one being watched.
      _players = _nextAhead.sort(
        _source,
        metadata.episodeUrl,
        PlayerMemory.sort(_source, metadata.seriesTitle, players),
      );
      _attemptIndex = -1;
      _failedPlayers.clear();
      _title = title;
      _metadata = metadata;
      _viewer.forget();
      _knownDuration = Duration.zero;
      _relay = null;
      _guard.reset();
      _watchRecorded = false;
      _selectedSubtitle = null;
      _nextEpisode = null;
      _nextSeason = null;
      _parts.clear();
      _partsLength = 0;
      _segment.value = null;
      _resetQualities();
    });
    await _playSession(label: trName(title));
  }

  /// Queue shown by the playlist button : the season episodes carried by the
  /// detail page, or the current episode plus the lazily discovered next one.
  List<PlaylistEntry> _playlistEntries() {
    if (_local != null) return localEntries(_files);
    final entries = <PlaylistEntry>[..._metadata.playlist];
    if (entries.isEmpty && _metadata.episodeUrl.isNotEmpty) {
      entries.add(
        PlaylistEntry(
          title: _metadata.episodeTitle.isEmpty
              ? _displayTitle
              : _metadata.episodeTitle,
          url: _metadata.episodeUrl,
        ),
      );
    }
    final next = _nextEpisode;
    if (next == null) return entries;
    if (entries.any((entry) => entry.url == next.episodeUrl)) return entries;
    entries.add(
      PlaylistEntry(
        title: next.episodeTitle,
        url: next.episodeUrl,
        players: next.players,
      ),
    );
    return entries;
  }

  String get _panelTitle => _local == null
      ? trName(_metadata.seasonTitle)
      // Only what is on the device: say so.
      : '${_local!.seriesTitle} · ${tr('Téléchargés')}';

  bool get _hasNextEpisode {
    if (_nextEpisode != null) return true;
    final entries = _playlistEntries();
    final index = _currentEntry(entries);
    return index >= 0 && index + 1 < entries.length;
  }

  bool get _hasPreviousEpisode => _currentEntry(_playlistEntries()) > 0;

  /// Only the last episode clicked counts, however long the others take.
  int _entryAsked = 0;

  /// The video was playing when another episode was asked.
  bool _resumeAfter = false;

  /// The episode asked cannot be played: back to the one on screen.
  void _keepWatching() {
    setState(() {
      _trying = false;
      _status = '';
    });
    if (_resumeAfter) unawaited(_player.play());
    _resumeAfter = false;
  }

  Future<void> _playPlaylistEntry(PlaylistEntry entry) async {
    if (_local != null) return _openFile(entry.url);
    final asked = ++_entryAsked;
    final currentUrl = _metadata.episodeUrl;
    if (currentUrl.isNotEmpty && entry.url == currentUrl) {
      if (_resumeAfter) _keepWatching();
      return;
    }
    var players = entry.players;
    if (players.isEmpty) {
      // Nothing is saved any more once another episode is being opened.
      unawaited(_saveProgress());
      if (_hasPlayed && _player.state.playing) {
        _resumeAfter = true;
        unawaited(_player.pause());
      }
      setState(() {
        _trying = true;
        _status = trName(entry.title);
        _error = null;
        _attemptError = _codecDoubt = null;
      });
      try {
        players = await episodePlayers(
          source: _source,
          url: entry.url,
        ).timeout(const Duration(seconds: 50));
      } catch (error) {
        if (mounted && asked == _entryAsked) {
          _keepWatching();
          _message(tr('Lecteurs indisponibles : {0}', [errorText(error)]));
        }
        return;
      }
    }
    if (!mounted || asked != _entryAsked) return;
    if (players.isEmpty) {
      _keepWatching();
      _message(tr('Aucun lecteur disponible pour cet épisode.'));
      return;
    }
    await _startEpisode(
      entry.title,
      players,
      _metadata.copyWith(episodeTitle: entry.title, episodeUrl: entry.url),
    );
  }

  void _back() {
    if (context.canPop()) {
      context.pop();
    } else {
      context.go('/');
    }
  }

  /// Shrink the whole application window into a small always-on-top player,
  /// like a picture-in-picture window. On mobile there is no desktop window
  /// manager, so the shortcut is hidden.
  Future<void> _setMini(bool value) async {
    if (_mini == value || _miniBusy || !_canMini) return;
    if (!_supportsMiniWindow) {
      // The system owns the small window, and says when it opens and closes.
      if (value && !await enterPictureInPicture() && mounted) {
        _message(
          tr(
            'Active « Image dans l’image » pour FreeFlix CLI App dans les réglages du téléphone.',
          ),
        );
      }
      return;
    }
    _miniBusy = true;
    try {
      if (value) {
        if (_fullscreen) {
          await windowManager.setFullScreen(false);
          _fullscreen = false;
          await Future<void>.delayed(const Duration(milliseconds: 250));
        }
        _wasMaximized = await windowManager.isMaximized();
        if (_wasMaximized) {
          await windowManager.unmaximize();
          await Future<void>.delayed(const Duration(milliseconds: 250));
        } else {
          _restoreSize = await windowManager.getSize();
          _restorePosition = await windowManager.getPosition();
        }
        if (mounted) setState(() => _mini = true);
        await windowManager.setTitleBarStyle(TitleBarStyle.hidden);
        // The window stays resizable: Linux ignores the size of a fixed one.
        await windowManager.setMinimumSize(_miniMinimum);
        await windowManager.setSize(await _miniSize());
        await windowManager.setAspectRatio(16 / 9);
        await windowManager.setAlignment(Alignment.bottomRight);
        await windowManager.setAlwaysOnTop(true);
      } else {
        await _rememberMiniSize();
        await _restoreWindow();
        if (mounted) setState(() => _mini = false);
      }
    } catch (error) {
      if (mounted) {
        _message(tr('Fenêtre miniature indisponible : {0}', [error]));
      }
    } finally {
      _miniBusy = false;
    }
  }

  static const _miniMinimum = Size(256, 144);
  static const _miniWidthKey = 'freeflix.play.mini_width';

  /// The size the small window was given the last time.
  Future<Size> _miniSize() async {
    var width = 400.0;
    try {
      width =
          (await SharedPreferences.getInstance()).getDouble(_miniWidthKey) ??
          width;
    } catch (_) {
      // The default size.
    }
    width = width.clamp(_miniMinimum.width, 960);
    return Size(width, width * 9 / 16);
  }

  Future<void> _rememberMiniSize() async {
    try {
      final size = await windowManager.getSize();
      await (await SharedPreferences.getInstance()).setDouble(
        _miniWidthKey,
        size.width,
      );
    } catch (_) {
      // Only a convenience.
    }
  }

  Future<void> _restoreWindow() async {
    try {
      await windowManager.setAlwaysOnTop(false);
      await windowManager.setAspectRatio(0);
      await windowManager.setMinimumSize(const Size(360, 480));
      await windowManager.setTitleBarStyle(TitleBarStyle.normal);
      if (_wasMaximized) {
        await windowManager.maximize();
      } else {
        final size = _restoreSize;
        final position = _restorePosition;
        if (size != null) await windowManager.setSize(size);
        if (position != null) await windowManager.setPosition(position);
      }
    } catch (_) {
      // The window may already be closing; restoring is best effort.
    }
  }

  Future<void> _toggleFullscreen() async {
    if (!_supportsMiniWindow) return;
    try {
      final next = !_fullscreen;
      if (next && _mini) {
        await _setMini(false);
      }
      await windowManager.setFullScreen(next);
      if (mounted) setState(() => _fullscreen = next);
    } catch (error) {
      if (mounted) _message(tr('Plein écran indisponible : {0}', [error]));
    }
  }

  Future<void> _exitFullscreenWindow() async {
    try {
      await windowManager.setFullScreen(false);
    } catch (_) {
      // Window manager may be unavailable while the app is closing.
    }
  }

  @override
  void onWindowEnterFullScreen() {
    if (!mounted || _fullscreen) return;
    setState(() => _fullscreen = true);
  }

  @override
  void onWindowLeaveFullScreen() {
    if (!mounted || !_fullscreen) return;
    setState(() => _fullscreen = false);
  }

  Future<String> _captureScreenshot() async {
    try {
      final directory = await _screenshotDirectory();
      final now = DateTime.now();
      String two(int value) => value.toString().padLeft(2, '0');
      final name =
          'freeflix_${now.year}${two(now.month)}${two(now.day)}'
          '_${two(now.hour)}${two(now.minute)}${two(now.second)}'
          '_${now.millisecond.toString().padLeft(3, '0')}.png';
      final file = File('${directory.path}${Platform.pathSeparator}$name');
      try {
        final bytes = await _player.screenshot(
          format: 'image/png',
          includeLibassSubtitles: true,
        );
        if (bytes != null && bytes.isNotEmpty) {
          await file.writeAsBytes(bytes, flush: true);
          return tr('Capture enregistrée : {0}', [file.path]);
        }
      } catch (error) {
        debugPrint('media_kit screenshot failed: $error');
      }
      // Fallback: let libmpv write the file itself (works on more VOs).
      final platform = _player.platform;
      if (platform is NativePlayer) {
        // Pictures kept inside the graphics card cannot be saved: decode them
        // on the processor for a moment.
        final decoder = await platform.getProperty('hwdec');
        try {
          await platform.setProperty('hwdec', 'no');
          await Future<void>.delayed(const Duration(milliseconds: 500));
          await platform.command([
            'screenshot-to-file',
            file.path,
            'subtitles',
          ]);
          for (var attempt = 0; attempt < 30; attempt++) {
            await Future<void>.delayed(const Duration(milliseconds: 100));
            if (await file.exists() && await file.length() > 0) {
              return tr('Capture enregistrée : {0}', [file.path]);
            }
          }
        } catch (error) {
          debugPrint('mpv screenshot-to-file failed: $error');
        } finally {
          await platform.setProperty('hwdec', decoder);
        }
      }
      return tr('Capture impossible : aucune image reçue.');
    } catch (error) {
      return tr('Capture impossible : {0}', [error]);
    }
  }

  Future<Directory> _screenshotDirectory() async {
    Directory? base;
    if (Platform.isAndroid || Platform.isIOS) {
      base = Directory.systemTemp;
    } else {
      final pictures = await picturesFolder();
      if (pictures != null) base = Directory(pictures);
    }
    base ??= Directory.systemTemp;
    final directory = Directory(
      '${base.path}${Platform.pathSeparator}FreeFlix',
    );
    if (!await directory.exists()) {
      await directory.create(recursive: true);
    }
    return directory;
  }

  /// Set by the controls: their notices never cover a button.
  void Function(String message)? _notify;

  void _message(String message, {BuildContext? host}) {
    final notify = _notify;
    if (notify != null && !_mini) {
      notify(message);
      return;
    }
    final messenger = ScaffoldMessenger.maybeOf(host ?? context);
    if (messenger == null) return;
    messenger
      ..hideCurrentSnackBar()
      ..showSnackBar(SnackBar(content: Text(message)));
  }

  bool get _isMovieMetadata {
    final season = _about.seasonTitle.toLowerCase();
    return season == 'movie' || season == 'film';
  }

  Future<void> _chooseSubtitle({BuildContext? host}) async {
    if (!_metadata.resumable && !_isFile) {
      _message(tr('Sous-titres indisponibles pour cette lecture.'), host: host);
      return;
    }
    final sheetHost = host ?? context;
    setState(() => _subtitleBusy = true);
    try {
      final options = await _searchSubtitles();
      if (!mounted) return;
      if (host != null && !host.mounted) return;
      if (options.isEmpty) {
        _message(tr('Aucun sous-titre trouvé pour ce titre.'), host: host);
        return;
      }
      await showModalBottomSheet<void>(
        context: sheetHost,
        backgroundColor: Look.surface,
        isScrollControlled: true,
        builder: (sheetContext) {
          return SafeArea(
            child: ConstrainedBox(
              constraints: BoxConstraints(
                maxHeight: MediaQuery.of(sheetContext).size.height * 0.75,
              ),
              child: Column(
                mainAxisSize: MainAxisSize.min,
                children: [
                  Padding(
                    padding: const EdgeInsets.fromLTRB(20, 18, 12, 8),
                    child: Row(
                      children: [
                        Icon(Icons.subtitles_rounded, color: Look.accent),
                        const SizedBox(width: 10),
                        Expanded(
                          child: Text(
                            tr('Sous-titres'),
                            style: Theme.of(sheetContext).textTheme.titleLarge,
                          ),
                        ),
                        IconButton(
                          tooltip: tr('Fermer'),
                          onPressed: () => Navigator.pop(sheetContext),
                          icon: const Icon(Icons.close_rounded),
                        ),
                      ],
                    ),
                  ),
                  ListTile(
                    leading: const Icon(Icons.subtitles_off_rounded),
                    title: Text(tr('Désactiver les sous-titres')),
                    onTap: () {
                      Navigator.pop(sheetContext);
                      _applySubtitle(null, host: host);
                    },
                  ),
                  _SubtitleTuning(page: this),
                  const Divider(height: 1),
                  Flexible(
                    child: ListView.builder(
                      shrinkWrap: true,
                      itemCount: options.length,
                      itemBuilder: (context, index) {
                        final option = options[index];
                        final chosen = option == _selectedSubtitle;
                        return ListTile(
                          selected: chosen,
                          leading: Icon(
                            chosen
                                ? Icons.check_circle_rounded
                                : option.url.startsWith(_inside)
                                ? Icons.movie_outlined
                                : option.url.toLowerCase().contains('.srt')
                                ? Icons.description_outlined
                                : Icons.subtitles_outlined,
                          ),
                          title: Text(subtitleLanguage(option.language)),
                          subtitle: Text(option.source),
                          onTap: () {
                            Navigator.pop(sheetContext);
                            _applySubtitle(option, host: host);
                          },
                        );
                      },
                    ),
                  ),
                ],
              ),
            ),
          );
        },
      );
    } catch (error) {
      if (!mounted) return;
      if (host != null && !host.mounted) return;
      _message(
        tr('Recherche de sous-titres impossible : {0}', [errorText(error)]),
        host: host,
      );
    } finally {
      if (mounted) setState(() => _subtitleBusy = false);
    }
  }

  Future<void> _applySubtitle(
    SubtitleOption? option, {
    BuildContext? host,
  }) async {
    try {
      if (option == null) {
        await _player.setSubtitleTrack(SubtitleTrack.no());
      } else {
        await _loadSubtitle(option);
      }
      if (!mounted) return;
      setState(() {
        _selectedSubtitle = option;
        _subtitleLanguage = option?.language ?? '';
      });
      _rememberChoice('subtitle', _subtitleLanguage);
      if (host != null && !host.mounted) return;
      _message(
        option == null
            ? tr('Sous-titres désactivés.')
            : tr('Sous-titres chargés : {0}', [option.label]),
        host: host,
      );
    } catch (error) {
      if (mounted && (host == null || host.mounted)) {
        _message(
          tr('Impossible de charger ce sous-titre : {0}', [errorText(error)]),
          host: host,
        );
      }
    }
  }

  @override
  Widget build(BuildContext context) {
    final tv = _tv;
    final waiting = _error != null || (_trying && !_hasPlayed);
    final page = Scaffold(
      // On a television the video is under the interface.
      backgroundColor: tv != null && !waiting
          ? Colors.transparent
          : Colors.black,
      body: _castName != null && _error == null
          ? CastRemote(
              session: _cast,
              name: _castName!,
              title: trName(_displayTitle),
              subtitle: _metadata.seriesTitle == _displayTitle
                  ? ''
                  : trName(_metadata.seriesTitle),
              image: _metadata.image,
              live: _isLive,
              onStop: () => unawaited(_stopCast()),
              onBack: _back,
              onNext: _hasNextEpisode ? () => unawaited(_playNext()) : null,
              onPrevious: _hasPreviousEpisode
                  ? () => unawaited(_playPrevious())
                  : null,
            )
          : _Curtain(
              // The surface of a television cannot be seen through a fade.
              instant: tv != null,
              waiting: waiting ? _buildNonVideo() : null,
              child: waiting ? null : _buildVideo(tv),
            ),
    );
    // Opened alone, the video has nothing under it: going back would close the
    // application while mpv still talks to it.
    return PopScope(
      canPop: context.canPop(),
      onPopInvokedWithResult: (popped, _) {
        if (!popped) _back();
      },
      child: page,
    );
  }

  Widget _buildVideo(TvVideo? tv) => tv != null
      ? Stack(
          fit: StackFit.expand,
          children: [
            _TvSubtitles(player: _player),
            _PlayerOverlay(playerPage: this, videoState: null, mini: false),
          ],
        )
      : SizedBox.expand(
          child: Video(
            controller: _controller!,
            fit: BoxFit.contain,
            pauseUponEnteringBackgroundMode: false,
            subtitleViewConfiguration: SubtitleViewConfiguration(
              style: _subtitleStyle(32),
            ),
            controls: (state) => Stack(
              fit: StackFit.expand,
              children: [
                _LastPicture(picture: _still),
                _PlayerOverlay(
                  playerPage: this,
                  videoState: state,
                  mini: _mini,
                ),
              ],
            ),
          ),
        );

  /// Before the first image only a few keys make sense. Without this, the
  /// arrows select the back button and Space leaves the player.
  KeyEventResult _onLoadingKey(FocusNode node, KeyEvent event) {
    if (event is! KeyDownEvent) return KeyEventResult.handled;
    final key = event.logicalKey;
    if (key == LogicalKeyboardKey.escape || key == LogicalKeyboardKey.goBack) {
      _back();
    } else if (_error != null &&
        (key == LogicalKeyboardKey.enter || key == LogicalKeyboardKey.space)) {
      _retry();
    }
    return KeyEventResult.handled;
  }

  Widget _buildNonVideo() {
    if (!_supportsMiniWindow) return _buildNonVideoContent();
    return Focus(
      autofocus: true,
      onKeyEvent: _onLoadingKey,
      child: ExcludeFocus(child: _buildNonVideoContent()),
    );
  }

  Widget _buildNonVideoContent() {
    final textTheme = Theme.of(context).textTheme;
    final image = _about.image;
    final title = trName(_displayTitle);
    final series = trName(_about.seriesTitle);
    return Stack(
      children: [
        if (image.isNotEmpty)
          Positioned.fill(
            child: _Backdrop(image: image, moving: _trying),
          ),
        Center(
          child: _trying
              ? Padding(
                  padding: const EdgeInsets.symmetric(horizontal: 32),
                  child: Column(
                    mainAxisSize: MainAxisSize.min,
                    children: [
                      if (series.isNotEmpty && series != title) ...[
                        Text(
                          series,
                          textAlign: TextAlign.center,
                          maxLines: 1,
                          overflow: TextOverflow.ellipsis,
                          style: textTheme.titleSmall?.copyWith(
                            color: Colors.white70,
                          ),
                        ),
                        const SizedBox(height: 6),
                      ],
                      Text(
                        title,
                        textAlign: TextAlign.center,
                        maxLines: 2,
                        overflow: TextOverflow.ellipsis,
                        style: textTheme.headlineSmall?.copyWith(
                          color: Colors.white,
                          fontWeight: FontWeight.w700,
                        ),
                      ),
                      const SizedBox(height: 26),
                      SizedBox(
                        width: 220,
                        child: ClipRRect(
                          borderRadius: BorderRadius.circular(2),
                          child: LinearProgressIndicator(
                            minHeight: 3,
                            color: Look.accent,
                            backgroundColor: Colors.white12,
                          ),
                        ),
                      ),
                      const SizedBox(height: 16),
                      AnimatedSwitcher(
                        duration: MediaQuery.disableAnimationsOf(context)
                            ? Duration.zero
                            : const Duration(milliseconds: 220),
                        child: Text(
                          _status ?? tr('Lecture…'),
                          key: ValueKey(_status),
                          textAlign: TextAlign.center,
                          style: textTheme.bodyMedium?.copyWith(
                            color: Colors.white70,
                          ),
                        ),
                      ),
                    ],
                  ),
                )
              : Padding(
                  padding: const EdgeInsets.all(24),
                  child: Column(
                    mainAxisSize: MainAxisSize.min,
                    children: [
                      const Icon(
                        Icons.error_outline_rounded,
                        color: AppColors.error,
                        size: 44,
                      ),
                      const SizedBox(height: 14),
                      Text(
                        tr('Lecture impossible'),
                        style: textTheme.titleLarge,
                      ),
                      const SizedBox(height: 8),
                      ConstrainedBox(
                        constraints: const BoxConstraints(maxWidth: 640),
                        child: Text(
                          _error ?? tr('Erreur inconnue.'),
                          textAlign: TextAlign.center,
                          style: textTheme.bodyMedium?.copyWith(
                            color: AppColors.muted,
                          ),
                        ),
                      ),
                      const SizedBox(height: 18),
                      Wrap(
                        spacing: 10,
                        runSpacing: 10,
                        alignment: WrapAlignment.center,
                        children: [
                          if (_players.isNotEmpty &&
                              _failedPlayers.length < _players.length)
                            OutlinedButton.icon(
                              onPressed: _tryNext,
                              icon: const Icon(
                                Icons.skip_next_rounded,
                                size: 18,
                              ),
                              label: Text(tr('Lecteur suivant')),
                            ),
                          FilledButton.icon(
                            autofocus: isTv,
                            onPressed: _retry,
                            icon: const Icon(Icons.refresh_rounded, size: 18),
                            label: Text(tr('Réessayer')),
                          ),
                          if (widget.otherLanguage.isNotEmpty)
                            OutlinedButton.icon(
                              onPressed: () =>
                                  context.pop(widget.otherLanguage),
                              icon: const Icon(
                                Icons.translate_rounded,
                                size: 18,
                              ),
                              label: Text(
                                widget.otherLanguage == 'en'
                                    ? tr('Regarder en anglais')
                                    : tr('Regarder en français'),
                              ),
                            ),
                        ],
                      ),
                    ],
                  ),
                ),
        ),
        Positioned(
          left: 8,
          top: 8,
          child: SafeArea(
            child: _PlayerIconButton(
              icon: Icons.arrow_back_rounded,
              tooltip: tr('Retour'),
              onPressed: _back,
            ),
          ),
        ),
      ],
    );
  }
}

/// The waiting page, which fades away over the first pictures instead of
/// leaving in the middle of a black screen.
class _Curtain extends StatefulWidget {
  const _Curtain({
    required this.instant,
    required this.waiting,
    required this.child,
  });

  final bool instant;
  final Widget? waiting;
  final Widget? child;

  @override
  State<_Curtain> createState() => _CurtainState();
}

class _CurtainState extends State<_Curtain>
    with SingleTickerProviderStateMixin {
  late final AnimationController _leaving =
      AnimationController(
        vsync: this,
        duration: const Duration(milliseconds: 480),
      )..addStatusListener((status) {
        if (status.isCompleted && mounted) setState(() => _last = null);
      });

  /// The waiting page, as long as something of it is seen.
  Widget? _last;

  @override
  void initState() {
    super.initState();
    _last = widget.waiting;
  }

  @override
  void didUpdateWidget(_Curtain old) {
    super.didUpdateWidget(old);
    if (widget.waiting != null) {
      _last = widget.waiting;
      _leaving.value = 0;
    } else if (old.waiting != null) {
      if (widget.instant || MediaQuery.disableAnimationsOf(context)) {
        _last = null;
      } else {
        unawaited(_leaving.forward(from: 0));
      }
    }
  }

  @override
  void dispose() {
    _leaving.dispose();
    super.dispose();
  }

  @override
  Widget build(BuildContext context) {
    final last = _last;
    return Stack(
      fit: StackFit.expand,
      children: [
        ?widget.child,
        if (last != null)
          IgnorePointer(
            key: const ValueKey('waiting'),
            ignoring: widget.waiting == null,
            child: FadeTransition(
              opacity: ReverseAnimation(
                CurvedAnimation(parent: _leaving, curve: Curves.easeInOut),
              ),
              child: ColoredBox(color: Colors.black, child: last),
            ),
          ),
      ],
    );
  }
}

/// The last picture of a video that is being opened again, which fades away
/// over the new one.
class _LastPicture extends StatefulWidget {
  const _LastPicture({required this.picture});

  final ValueNotifier<ui.Image?> picture;

  @override
  State<_LastPicture> createState() => _LastPictureState();
}

class _LastPictureState extends State<_LastPicture>
    with SingleTickerProviderStateMixin {
  late final AnimationController _leaving =
      AnimationController(
        vsync: this,
        duration: const Duration(milliseconds: 260),
      )..addStatusListener((status) {
        if (status.isCompleted) _forget();
      });
  ui.Image? _shown;

  @override
  void initState() {
    super.initState();
    widget.picture.addListener(_follow);
    _follow();
  }

  void _follow() {
    final picture = widget.picture.value;
    if (picture == null) {
      if (_shown != null) unawaited(_leaving.forward(from: 0));
      return;
    }
    _leaving.value = 0;
    if (!mounted) return;
    setState(() {
      _shown?.dispose();
      _shown = picture.clone();
    });
  }

  void _forget() {
    if (!mounted) return;
    setState(() {
      _shown?.dispose();
      _shown = null;
    });
  }

  @override
  void dispose() {
    widget.picture.removeListener(_follow);
    _leaving.dispose();
    _shown?.dispose();
    super.dispose();
  }

  @override
  Widget build(BuildContext context) {
    final shown = _shown;
    if (shown == null) return const SizedBox.shrink();
    return IgnorePointer(
      child: FadeTransition(
        opacity: ReverseAnimation(_leaving),
        child: ColoredBox(
          color: Colors.black,
          child: RawImage(image: shown, fit: BoxFit.contain),
        ),
      ),
    );
  }
}

/// The poster, blurred and barely moving, behind what is said.
class _Backdrop extends StatefulWidget {
  const _Backdrop({required this.image, required this.moving});

  final String image;
  final bool moving;

  @override
  State<_Backdrop> createState() => _BackdropState();
}

class _BackdropState extends State<_Backdrop>
    with SingleTickerProviderStateMixin {
  late final AnimationController _drift = AnimationController(
    vsync: this,
    duration: const Duration(seconds: 14),
  );

  @override
  void didChangeDependencies() {
    super.didChangeDependencies();
    _move();
  }

  @override
  void didUpdateWidget(_Backdrop old) {
    super.didUpdateWidget(old);
    _move();
  }

  void _move() {
    // The processor of a television has better to do while a video opens.
    final still = isTv || MediaQuery.disableAnimationsOf(context);
    if (widget.moving && !still) {
      if (!_drift.isAnimating) _drift.repeat(reverse: true);
    } else {
      _drift.stop();
    }
  }

  @override
  void dispose() {
    _drift.dispose();
    super.dispose();
  }

  @override
  Widget build(BuildContext context) => ClipRect(
    child: ScaleTransition(
      scale: Tween(
        begin: 1.06,
        end: 1.16,
      ).animate(CurvedAnimation(parent: _drift, curve: Curves.easeInOut)),
      child: RepaintBoundary(
        child: ImageFiltered(
          imageFilter: ui.ImageFilter.blur(sigmaX: 24, sigmaY: 24),
          child: Image(
            // Blurred anyway: a few pixels are enough.
            image: ResizeImage(PosterProvider(widget.image), width: 48),
            fit: BoxFit.cover,
            opacity: const AlwaysStoppedAnimation(0.38),
            filterQuality: FilterQuality.medium,
            gaplessPlayback: true,
            errorBuilder: (context, error, stackTrace) => const SizedBox(),
          ),
        ),
      ),
    ),
  );
}

/// Modern mpv-like overlay : title bar, buffered seek bar and a bottom row
/// with playlist, audio, quality, volume, ±10 s, cache, screenshot, mini
/// player, subtitles and fullscreen.
TextStyle _subtitleStyle(double size) => TextStyle(
  height: 1.35,
  fontSize: size * prefs.subtitleScale,
  color: prefs.subtitleColor == 1 ? const Color(0xFFFFE45C) : Colors.white,
  backgroundColor: prefs.subtitleBackground ? const Color(0xB3000000) : null,
  fontWeight: FontWeight.w600,
  shadows: const [
    Shadow(blurRadius: 6),
    Shadow(blurRadius: 2, offset: Offset(0, 1)),
  ],
);

/// Subtitles over a video that is not drawn by Flutter, as in [Video].
class _TvSubtitles extends StatelessWidget {
  const _TvSubtitles({required this.player});

  final Player player;

  @override
  Widget build(BuildContext context) => StreamBuilder<List<String>>(
    stream: player.stream.subtitle,
    initialData: player.state.subtitle,
    builder: (context, lines) {
      final size = MediaQuery.sizeOf(context);
      final share = (size.width * size.height / (1920 * 1080)).clamp(0.0, 1.0);
      return Container(
        padding: const EdgeInsets.fromLTRB(16, 0, 16, 24),
        alignment: Alignment.bottomCenter,
        child: Text(
          [
            for (final line in lines.data ?? const <String>[])
              if (line.trim().isNotEmpty) line.trim(),
          ].join('\n'),
          style: _subtitleStyle(32),
          textAlign: TextAlign.center,
          textScaler: TextScaler.linear(math.sqrt(share)),
        ),
      );
    },
  );
}

/// Size and timing of the subtitles, for a file that is early or late.
class _SubtitleTuning extends StatefulWidget {
  const _SubtitleTuning({required this.page});

  final _PlayerPageState page;

  @override
  State<_SubtitleTuning> createState() => _SubtitleTuningState();
}

class _SubtitleTuningState extends State<_SubtitleTuning> {
  Widget _row(String label, String value, void Function(int) change) => Row(
    children: [
      Expanded(child: Text(label)),
      IconButton(
        tooltip: tr('Moins'),
        onPressed: () => change(-1),
        icon: const Icon(Icons.remove_rounded),
      ),
      SizedBox(width: 62, child: Text(value, textAlign: TextAlign.center)),
      IconButton(
        tooltip: tr('Plus'),
        onPressed: () => change(1),
        icon: const Icon(Icons.add_rounded),
      ),
    ],
  );

  @override
  Widget build(BuildContext context) {
    final page = widget.page;
    return Padding(
      padding: const EdgeInsets.fromLTRB(20, 0, 12, 6),
      child: Column(
        children: [
          // On a bright and a dark half, like a real picture.
          Container(
            height: 84,
            width: double.infinity,
            alignment: Alignment.center,
            margin: const EdgeInsets.only(right: 8, bottom: 8),
            padding: const EdgeInsets.symmetric(horizontal: 12),
            clipBehavior: Clip.hardEdge,
            decoration: BoxDecoration(
              borderRadius: BorderRadius.circular(12),
              gradient: const LinearGradient(
                colors: [Color(0xFF26323F), Color(0xFF8FA3B4)],
              ),
            ),
            child: Text(
              tr('Voilà tes sous-titres.'),
              maxLines: 1,
              softWrap: false,
              style: _subtitleStyle(19),
            ),
          ),
          _row(tr('Taille'), '${(prefs.subtitleScale * 100).round()} %', (
            step,
          ) async {
            final scale = (prefs.subtitleScale + step * 0.1).clamp(0.6, 2.0);
            await prefs.set('subtitle.scale', scale);
            page._refresh();
            if (mounted) setState(() {});
          }),
          _row(tr('Décalage'), '${page._subtitleDelay.toStringAsFixed(1)} s', (
            step,
          ) async {
            await page._pickDelay(page._subtitleDelay + step * 0.5);
            if (mounted) setState(() {});
          }),
          Row(
            children: [
              Expanded(child: Text(tr('Fond sombre'))),
              Switch(
                value: prefs.subtitleBackground,
                onChanged: (value) async {
                  await prefs.set('subtitle.background', value);
                  page._refresh();
                  if (mounted) setState(() {});
                },
              ),
            ],
          ),
          Row(
            children: [
              Expanded(child: Text(tr('Couleur'))),
              for (final (index, label) in [
                tr('Blanc'),
                tr('Jaune'),
              ].indexed) ...[
                const SizedBox(width: 8),
                ChoiceChip(
                  label: Text(label),
                  showCheckmark: false,
                  selected: prefs.subtitleColor == index,
                  onSelected: (_) async {
                    await prefs.set('subtitle.color', index);
                    page._refresh();
                    if (mounted) setState(() {});
                  },
                ),
              ],
            ],
          ),
        ],
      ),
    );
  }
}

class _PlayerOverlay extends StatefulWidget {
  const _PlayerOverlay({
    required this.playerPage,
    required this.videoState,
    required this.mini,
  });

  final _PlayerPageState playerPage;

  /// Null on a television, always full screen.
  final VideoState? videoState;
  final bool mini;

  @override
  State<_PlayerOverlay> createState() => _PlayerOverlayState();
}

class _PlayerOverlayState extends State<_PlayerOverlay> {
  final List<StreamSubscription<dynamic>> _subscriptions = [];
  Timer? _hideTimer;
  bool _visible = true;
  bool _playing = false;
  bool _buffering = false;
  double _volume = 100;
  double _lastAudibleVolume = 100;
  final ValueNotifier<Duration> _positionNotifier = ValueNotifier(
    Duration.zero,
  );
  final ValueNotifier<Duration> _durationNotifier = ValueNotifier(
    Duration.zero,
  );
  final ValueNotifier<Duration> _bufferNotifier = ValueNotifier(Duration.zero);
  final ValueNotifier<Duration?> _dragPositionNotifier = ValueNotifier(null);
  late final Listenable _seekListenable;
  Tracks _tracks = const Tracks();
  Track _track = const Track();
  String? _notice;
  Timer? _noticeTimer;
  DateTime? _lastBump;
  final ValueNotifier<_Flash?> _flash = ValueNotifier(null);
  Timer? _flashTimer;
  Timer? _volumeTimer;
  Timer? _seekTimer;
  Duration? _pendingSeek;
  bool _overBar = false;

  /// Where the mouse is over the bar, from its left edge; null elsewhere.
  final ValueNotifier<double?> _aim = ValueNotifier(null);

  /// Episodes of the panel, by their title.
  Map<String, ResumeInfo> _seen = const {};

  Player get _player => widget.playerPage._player;
  bool get _isLive => widget.playerPage._isLive;

  @override
  void initState() {
    super.initState();
    _playing = _player.state.playing;
    _buffering = _player.state.buffering;
    _positionNotifier.value = widget.playerPage._here;
    _durationNotifier.value = _player.state.duration;
    _bufferNotifier.value = _player.state.buffer;
    widget.playerPage._notify = _showNotice;
    _seekListenable = Listenable.merge([
      _positionNotifier,
      _durationNotifier,
      _bufferNotifier,
      _dragPositionNotifier,
    ]);
    _volume = _player.state.volume;
    _lastAudibleVolume = _volume > 0 ? _volume : 100;
    _tracks = _player.state.tracks;
    _track = _player.state.track;
    _subscriptions.addAll([
      _player.stream.playing.listen((value) {
        if (!mounted) return;
        setState(() => _playing = value);
        _scheduleHide();
      }),
      _player.stream.buffering.listen((value) {
        if (!mounted) return;
        setState(() => _buffering = value);
      }),
      _player.stream.position.listen((told) {
        final value = _isLive ? told : widget.playerPage._viewer.at(told);
        if (!mounted || !_worthDrawing(_positionNotifier.value, value)) return;
        _positionNotifier.value = value;
      }),
      _player.stream.duration.listen((value) {
        if (!mounted) return;
        // The same film is opened again.
        if (value == Duration.zero &&
            !_isLive &&
            widget.playerPage._here > Duration.zero) {
          return;
        }
        _durationNotifier.value = value;
      }),
      _player.stream.buffer.listen((value) {
        if (!mounted || !_worthDrawing(_bufferNotifier.value, value)) return;
        _bufferNotifier.value = value;
      }),
      _player.stream.volume.listen((value) {
        if (!mounted) return;
        setState(() {
          _volume = value;
          if (value > 0) _lastAudibleVolume = value;
        });
      }),
      _player.stream.tracks.listen((value) {
        if (!mounted) return;
        setState(() => _tracks = value);
      }),
      _player.stream.track.listen((value) {
        if (!mounted) return;
        setState(() => _track = value);
      }),
      _player.stream.completed.listen((completed) {
        if (!mounted || !completed) return;
        // Reveal the "next episode" button.
        _hideTimer?.cancel();
        setState(() => _visible = true);
      }),
      _player.stream.height.listen((value) {
        if (!mounted) return;
        setState(() {});
      }),
    ]);
    if (widget.playerPage._supportsMiniWindow) {
      HardwareKeyboard.instance.addHandler(_handleKeyEvent);
    } else if (!isTv) {
      unawaited(_introduceGestures());
    }
    _scheduleHide();
  }

  @override
  void dispose() {
    if (widget.playerPage._notify == _showNotice) {
      widget.playerPage._notify = null;
    }
    _hideTimer?.cancel();
    _noticeTimer?.cancel();
    _flashTimer?.cancel();
    _seekTimer?.cancel();
    _flash.dispose();
    for (final subscription in _subscriptions) {
      subscription.cancel();
    }
    _remote.dispose();
    _playFocus.dispose();
    _positionNotifier.dispose();
    _durationNotifier.dispose();
    _bufferNotifier.dispose();
    _dragPositionNotifier.dispose();
    _aim.dispose();
    if (widget.playerPage._supportsMiniWindow) {
      HardwareKeyboard.instance.removeHandler(_handleKeyEvent);
    }
    super.dispose();
  }

  /// The player tells the time with every picture: drawing the bar that often
  /// would take from the video.
  bool _worthDrawing(Duration shown, Duration now) =>
      (now - shown).inMilliseconds.abs() >= (_visible ? 200 : 900);

  void _scheduleHide() {
    _hideTimer?.cancel();
    if (!_playing) return;
    _hideTimer = Timer(const Duration(seconds: 4), () {
      if (!mounted) return;
      if (isTv) _remote.requestFocus();
      setState(() => _visible = false);
    });
  }

  void _showNotice(String message) {
    if (!mounted) return;
    _noticeTimer?.cancel();
    setState(() => _notice = message);
    _noticeTimer = Timer(const Duration(seconds: 4), () {
      if (!mounted) return;
      setState(() => _notice = null);
    });
  }

  Future<void> _captureScreenshot() async {
    final message = await widget.playerPage._captureScreenshot();
    if (!mounted) return;
    _showNotice(message);
  }

  void _bump() {
    final now = DateTime.now();
    final previous = _lastBump;
    if (previous != null &&
        now.difference(previous) < const Duration(milliseconds: 300)) {
      return;
    }
    _lastBump = now;
    if (!_visible) {
      setState(() => _visible = true);
    }
    _scheduleHide();
  }

  /// Left third: 10 s back. Right third: 10 s forward. Middle: pause.
  void _onTouchDoubleTap(TapDownDetails details, double width) {
    final x = details.localPosition.dx;
    unawaited(HapticFeedback.lightImpact());
    if (_isLive) {
      unawaited(widget.playerPage._playOrPause());
    } else if (x < width / 3) {
      _seekBy(-10);
    } else if (x > width * 2 / 3) {
      _seekBy(10);
    } else {
      unawaited(widget.playerPage._playOrPause());
    }
  }

  _Drag? _drag;
  double _dragLevel = 0;
  Offset _dragOrigin = Offset.zero;
  Duration _dragFrom = Duration.zero;
  double? _rateBeforeHold;

  /// Left half, up or down: brightness. Right half: volume. Sideways: seek.
  void _onDragStart(DragStartDetails details, Size size) {
    final at = details.localPosition;
    _drag = null;
    // The edges belong to the gestures of the phone.
    final ignored =
        at.dy < size.height * 0.08 ||
        at.dy > size.height * 0.92 ||
        at.dx < 24 ||
        at.dx > size.width - 24;
    _dragOrigin = ignored ? Offset.infinite : at;
  }

  void _onDragUpdate(DragUpdateDetails details, Size size) {
    if (!_dragOrigin.isFinite) return;
    final moved = details.localPosition - _dragOrigin;
    final drag = _drag;
    if (drag == null) {
      if (moved.distance < 14) return;
      if (moved.dx.abs() > moved.dy.abs()) {
        if (_isLive || _durationNotifier.value <= Duration.zero) return;
        _dragFrom = _pendingSeek ?? _positionNotifier.value;
        _drag = _Drag.seek;
      } else {
        final brightness = _dragOrigin.dx < size.width / 2;
        _drag = _Drag.waiting;
        unawaited(_startLevelDrag(brightness));
      }
      _dragOrigin = details.localPosition;
      return;
    }
    switch (drag) {
      case _Drag.waiting:
        _dragOrigin = details.localPosition;
      case _Drag.seek:
        // The whole width is two minutes: precise, and still quick.
        final delta = Duration(
          milliseconds: (moved.dx / size.width * 120000).round(),
        );
        var target = _dragFrom + delta;
        if (target < Duration.zero) target = Duration.zero;
        if (target > _durationNotifier.value) target = _durationNotifier.value;
        _dragPositionNotifier.value = target;
        _showFlash(
          _Flash(
            _FlashKind.scrub,
            (target - _dragFrom).inSeconds,
            label: _formatDuration(target),
          ),
        );
      case _Drag.brightness || _Drag.volume:
        // Above the loudest of the phone, the player adds its own.
        _dragLevel = (_dragLevel - details.delta.dy / (size.height * 0.75))
            .clamp(0.0, drag == _Drag.volume ? loudest / 100 : 1.0);
        final percent = (_dragLevel * 100).round();
        if (drag == _Drag.volume) {
          unawaited(setPhoneVolume(math.min(1, _dragLevel)));
          _setVolume(
            Platform.isIOS ? _dragLevel * 100 : math.max(100, _dragLevel * 100),
          );
          _showFlash(_Flash(_FlashKind.volume, percent));
        } else {
          // Never fully black: the screen must stay readable.
          unawaited(setScreenBrightness(math.max(0.01, _dragLevel)));
          _showFlash(_Flash(_FlashKind.brightness, percent));
        }
    }
  }

  Future<void> _startLevelDrag(bool brightness) async {
    final level = brightness
        ? await screenBrightness()
        // The iPhone keeps its volume to itself: the player has its own.
        : Platform.isIOS
        ? math.min(1.0, _volume / 100)
        : await phoneVolume();
    if (!mounted || _drag != _Drag.waiting || level == null) return;
    // Sound turned off inside the player would hide the phone's volume.
    if (!brightness && _volume <= 0 && !Platform.isIOS) _setVolume(100);
    _dragLevel = !brightness && level >= 0.99 && _volume > 100
        ? _volume / 100
        : level;
    _drag = brightness ? _Drag.brightness : _Drag.volume;
  }

  void _onDragEnd() {
    final target = _dragPositionNotifier.value;
    final seeking = _drag == _Drag.seek && target != null;
    _drag = null;
    if (seeking) _seekTo(target);
  }

  /// The bar stays on [target] until the video is there.
  void _seekTo(Duration target) {
    _dragPositionNotifier.value = _pendingSeek = target;
    _seekTimer?.cancel();
    unawaited(
      widget.playerPage._jump(target).whenComplete(() {
        if (!mounted || _pendingSeek != target) return;
        _pendingSeek = null;
        _dragPositionNotifier.value = null;
      }),
    );
  }

  /// Hold the screen: double speed until the finger leaves.
  void _onHoldStart() {
    if (!_playing || _isLive) return;
    _rateBeforeHold = _player.state.rate;
    unawaited(_player.setRate(2));
    _flashTimer?.cancel();
    _flash.value = const _Flash(_FlashKind.speed, 2);
  }

  void _onHoldEnd() {
    final rate = _rateBeforeHold;
    if (rate == null) return;
    _rateBeforeHold = null;
    unawaited(_player.setRate(rate));
    _flash.value = null;
  }

  /// The gestures are invisible: say once that they exist.
  Future<void> _introduceGestures() async {
    const key = 'freeflix.play.gestures_shown';
    try {
      final preferences = await SharedPreferences.getInstance();
      if (preferences.getBool(key) ?? false) return;
      await preferences.setBool(key, true);
    } catch (_) {
      return;
    }
    if (!mounted) return;
    _showNotice(
      tr('Glisse à gauche : luminosité. À droite : volume. De côté : avancer.'),
    );
  }

  void _toggleVisible() {
    setState(() => _visible = !_visible);
    if (_visible) _scheduleHide();
  }

  String _formatDuration(Duration value) {
    final total = value.inSeconds;
    final hours = total ~/ 3600;
    final minutes = (total % 3600) ~/ 60;
    final seconds = total % 60;
    String two(int number) => number.toString().padLeft(2, '0');
    if (hours > 0) return '$hours:${two(minutes)}:${two(seconds)}';
    return '${two(minutes)}:${two(seconds)}';
  }

  /// Quick presses add up: the player only seeks once, to the final target.
  void _seekBy(int seconds) {
    if (_isLive) {
      _showNotice(tr('En direct, on ne peut ni avancer ni reculer.'));
      return;
    }
    final base = _pendingSeek ?? _positionNotifier.value;
    var target = base + Duration(seconds: seconds);
    if (target < Duration.zero) target = Duration.zero;
    final duration = _durationNotifier.value;
    if (duration > Duration.zero && target > duration) target = duration;
    _pendingSeek = target;
    _dragPositionNotifier.value = target;
    final previous = _flash.value;
    final sameSide =
        previous != null &&
        previous.kind == _FlashKind.seek &&
        previous.value.sign == seconds.sign;
    _showFlash(
      _Flash(_FlashKind.seek, (sameSide ? previous.value : 0) + seconds),
    );
    _seekTimer?.cancel();
    _seekTimer = Timer(const Duration(milliseconds: 180), () async {
      await widget.playerPage._jump(target);
      if (!mounted || _pendingSeek != target) return;
      _pendingSeek = null;
      _dragPositionNotifier.value = null;
    });
  }

  /// Short feedback of a key, without bringing the control bars back.
  void _showFlash(_Flash flash) {
    _flash.value = flash;
    _flashTimer?.cancel();
    _flashTimer = Timer(const Duration(milliseconds: 750), () {
      if (mounted) _flash.value = null;
    });
  }

  void _togglePlay() {
    // The buttons in the middle of a phone already say it.
    if (!(_onPhone && _visible)) {
      _showFlash(_Flash(_FlashKind.play, _playing ? 0 : 1));
    }
    unawaited(widget.playerPage._playOrPause());
  }

  void _toggleMute() {
    if (_volume > 0) {
      _lastAudibleVolume = _volume;
      unawaited(_player.setVolume(0));
    } else {
      unawaited(_player.setVolume(_lastAudibleVolume));
    }
  }

  void _setVolume(double value) {
    setState(() => _volume = value);
    unawaited(_player.setVolume(value));
    _volumeTimer?.cancel();
    if (_onPhone || value <= 0) return;
    // Once the slider has stopped.
    _volumeTimer = Timer(
      const Duration(milliseconds: 600),
      () => unawaited(prefs.set('play.volume', value, quietly: true)),
    );
  }

  void _changeVolume(double delta) {
    final next = (_volume + delta).clamp(0.0, loudest).toDouble();
    _setVolume(next);
    _showFlash(_Flash(_FlashKind.volume, next.round()));
  }

  IconData get _volumeIcon {
    if (_volume <= 0) return Icons.volume_off_rounded;
    if (_volume < 50) return Icons.volume_down_rounded;
    return Icons.volume_up_rounded;
  }

  String get _volumeTooltip => _volume <= 0
      ? tr('Rétablir le son (M)')
      : tr('Couper le son (M) · flèches ↑↓ pour le volume');

  bool get _isFullscreen => widget.playerPage._supportsMiniWindow
      ? widget.playerPage._fullscreen
      : widget.videoState?.isFullscreen() ?? false;

  Future<void> _handleBack() async {
    if (_isFullscreen) {
      await _toggleFullscreen();
      return;
    }
    widget.playerPage._back();
  }

  Future<void> _toggleFullscreen() async {
    if (widget.playerPage._supportsMiniWindow) {
      await widget.playerPage._toggleFullscreen();
    } else {
      await widget.videoState?.toggleFullscreen();
    }
    if (mounted) setState(() {});
  }

  Future<void> _handleEscape() async {
    if (_isFullscreen) {
      await _toggleFullscreen();
      return;
    }
    if (widget.playerPage._mini) {
      await widget.playerPage._setMini(false);
    }
  }

  Future<void> _playPreviousFromShortcut() async {
    final played = await widget.playerPage._playPrevious();
    if (!played && mounted) {
      _showNotice(tr('Aucun épisode précédent.'));
    }
  }

  Future<void> _playNextFromShortcut() async {
    final played = await widget.playerPage._playNext();
    if (!played && mounted) {
      _showNotice(tr('Aucun épisode suivant.'));
    }
  }

  /// Holds the focus on a television while the buttons are hidden.
  final _remote = FocusNode(debugLabel: 'remote');
  final _playFocus = FocusNode(debugLabel: 'play');

  /// Nothing on screen: the remote drives the video, and up or down brings the
  /// buttons. Once they are there, it moves among them.
  KeyEventResult _onRemoteKey(FocusNode node, KeyEvent event) {
    if (event is KeyUpEvent) return KeyEventResult.ignored;
    final key = event.logicalKey;
    if (key == LogicalKeyboardKey.mediaPlayPause ||
        key == LogicalKeyboardKey.mediaPlay ||
        key == LogicalKeyboardKey.mediaPause) {
      if (event is KeyDownEvent) _togglePlay();
      return KeyEventResult.handled;
    }
    if (key == LogicalKeyboardKey.mediaFastForward ||
        key == LogicalKeyboardKey.mediaRewind) {
      _seekBy(key == LogicalKeyboardKey.mediaRewind ? -30 : 30);
      return KeyEventResult.handled;
    }
    // Back puts the buttons away before it leaves the video.
    if (key == LogicalKeyboardKey.goBack && _visible && _playing) {
      _hideTimer?.cancel();
      _remote.requestFocus();
      setState(() => _visible = false);
      return KeyEventResult.handled;
    }
    if (_visible && !_remote.hasPrimaryFocus) {
      _bump();
      return KeyEventResult.ignored;
    }
    switch (key) {
      // Held down, it goes faster.
      case LogicalKeyboardKey.arrowLeft:
        _seekBy(event is KeyRepeatEvent ? -30 : -10);
      case LogicalKeyboardKey.arrowRight:
        _seekBy(event is KeyRepeatEvent ? 30 : 10);
      case LogicalKeyboardKey.select || LogicalKeyboardKey.enter:
        if (event is! KeyDownEvent) break;
        if (widget.playerPage._segment.value != null) {
          unawaited(widget.playerPage._skipSegment());
        } else {
          _togglePlay();
          _showButtons();
        }
      case LogicalKeyboardKey.arrowUp || LogicalKeyboardKey.arrowDown:
        _showButtons();
      default:
        return KeyEventResult.ignored;
    }
    return KeyEventResult.handled;
  }

  void _showButtons() {
    _lastBump = null;
    _bump();
    WidgetsBinding.instance.addPostFrameCallback((_) {
      if (mounted && _visible) _playFocus.requestFocus();
    });
  }

  bool _handleKeyEvent(KeyEvent event) {
    if (event is KeyUpEvent) return false;
    if (!mounted) return false;
    final page = widget.playerPage;
    if (!page._supportsMiniWindow) return false;
    final route = ModalRoute.of(context);
    if (route != null && !route.isCurrent) return false;
    final keyboard = HardwareKeyboard.instance;
    if (keyboard.isControlPressed ||
        keyboard.isAltPressed ||
        keyboard.isMetaPressed) {
      return false;
    }
    final key = event.logicalKey;
    // Holding a key only makes sense for seeking and volume.
    final repeatable = {
      LogicalKeyboardKey.arrowLeft,
      LogicalKeyboardKey.arrowRight,
      LogicalKeyboardKey.arrowUp,
      LogicalKeyboardKey.arrowDown,
      LogicalKeyboardKey.keyJ,
      LogicalKeyboardKey.keyL,
    };
    if (event is KeyRepeatEvent && !repeatable.contains(key)) return false;
    switch (key) {
      case LogicalKeyboardKey.space:
      case LogicalKeyboardKey.keyK:
      case LogicalKeyboardKey.mediaPlayPause:
      case LogicalKeyboardKey.mediaPlay:
      case LogicalKeyboardKey.mediaPause:
        _bump();
        _togglePlay();
        return true;
      case LogicalKeyboardKey.arrowLeft:
      case LogicalKeyboardKey.keyJ:
        _seekBy(-10);
        return true;
      case LogicalKeyboardKey.arrowRight:
      case LogicalKeyboardKey.keyL:
        _seekBy(10);
        return true;
      case LogicalKeyboardKey.arrowUp:
        _changeVolume(5);
        return true;
      case LogicalKeyboardKey.arrowDown:
        _changeVolume(-5);
        return true;
      case LogicalKeyboardKey.keyM:
        _toggleMute();
        _showFlash(
          _Flash(
            _FlashKind.volume,
            _volume > 0 ? 0 : _lastAudibleVolume.round(),
          ),
        );
        return true;
      case LogicalKeyboardKey.keyF:
        _bump();
        unawaited(_toggleFullscreen());
        return true;
      case LogicalKeyboardKey.escape:
        _bump();
        unawaited(_handleEscape());
        return true;
      case LogicalKeyboardKey.keyS:
        _bump();
        unawaited(_captureScreenshot());
        return true;
      case LogicalKeyboardKey.keyI:
        unawaited(widget.playerPage._skipSegment());
        return true;
      case LogicalKeyboardKey.keyN:
      case LogicalKeyboardKey.mediaTrackNext:
        _bump();
        unawaited(_playNextFromShortcut());
        return true;
      case LogicalKeyboardKey.keyB:
      case LogicalKeyboardKey.mediaTrackPrevious:
        _bump();
        unawaited(_playPreviousFromShortcut());
        return true;
      case LogicalKeyboardKey.keyC:
        _bump();
        unawaited(page._chooseSubtitle(host: context));
        return true;
      case LogicalKeyboardKey.keyA:
        _bump();
        unawaited(_showAudioTracks());
        return true;
      case LogicalKeyboardKey.keyQ:
        _bump();
        unawaited(_showQuality());
        return true;
      case LogicalKeyboardKey.keyP:
        _bump();
        unawaited(_showPlaylist());
        return true;
      default:
        if (event.character == '?') {
          _bump();
          unawaited(_showKeyboardShortcuts());
          return true;
        }
        return false;
    }
  }

  String _audioTrackLabel(AudioTrack track) {
    if (track.id == 'auto') return tr('Auto (par défaut)');
    if (track.id == 'no') return tr('Sans audio');
    final parts = <String>[];
    if (track.title != null && track.title!.isNotEmpty) parts.add(track.title!);
    if (track.language != null && track.language!.isNotEmpty) {
      final language = track.language!.toUpperCase();
      if (!parts.any((part) => part.toUpperCase() == language)) {
        parts.add(language);
      }
    }
    if (track.channels != null && track.channels!.isNotEmpty) {
      parts.add(track.channels!);
    }
    if (track.codec != null && track.codec!.isNotEmpty) {
      parts.add(track.codec!.toUpperCase());
    }
    return parts.isEmpty ? tr('Piste {0}', [track.id]) : parts.join(' · ');
  }

  /// Episodes of the season, beside the picture that keeps playing.
  Future<void> _showPlaylist() async {
    final page = widget.playerPage;
    if (!page._isSeries) return;
    final loading = page._loadPlaylist().then((_) => _readSeen());
    await showGeneralDialog<void>(
      context: context,
      barrierDismissible: true,
      barrierLabel: tr('Fermer'),
      barrierColor: Colors.black38,
      transitionDuration: const Duration(milliseconds: 180),
      transitionBuilder: (context, animation, _, child) => SlideTransition(
        position: Tween(
          begin: const Offset(1, 0),
          end: Offset.zero,
        ).animate(CurvedAnimation(parent: animation, curve: Curves.easeOut)),
        child: child,
      ),
      pageBuilder: (panelContext, _, _) => Align(
        alignment: Alignment.centerRight,
        child: Material(
          color: Look.surface,
          child: SizedBox(
            width: math.min(MediaQuery.sizeOf(panelContext).width * 0.86, 400),
            height: double.infinity,
            child: SafeArea(
              left: false,
              child: FutureBuilder<void>(
                future: loading,
                builder: (context, snapshot) => _buildEpisodePanel(
                  panelContext,
                  snapshot.connectionState != ConnectionState.done,
                ),
              ),
            ),
          ),
        ),
      ),
    );
  }

  Future<void> _readSeen() async {
    final page = widget.playerPage;
    // The files of the device follow each other over several seasons.
    if (!mounted || page._local != null) return;
    final about = page._metadata;
    final titles = [for (final entry in page._playlistEntries()) entry.title];
    try {
      final points = await seasonProgress(
        seriesTitle: about.seriesTitle,
        seasonTitle: about.seasonTitle,
        episodeTitles: titles,
      ).timeout(const Duration(seconds: 3));
      _seen = Map.fromIterables(titles, points);
    } catch (_) {
      _seen = const {};
    }
  }

  Widget _buildEpisodePanel(BuildContext panelContext, bool loading) {
    final page = widget.playerPage;
    final entries = page._playlistEntries();
    final current = page._currentEntry(entries);
    final textTheme = Theme.of(panelContext).textTheme;
    const rowHeight = 60.0;
    return Column(
      crossAxisAlignment: CrossAxisAlignment.start,
      children: [
        Padding(
          padding: const EdgeInsets.fromLTRB(20, 14, 8, 8),
          child: Row(
            children: [
              Expanded(
                child: Column(
                  crossAxisAlignment: CrossAxisAlignment.start,
                  children: [
                    Text(tr('Épisodes'), style: textTheme.titleLarge),
                    if (page._panelTitle.isNotEmpty)
                      Text(
                        page._panelTitle,
                        maxLines: 1,
                        overflow: TextOverflow.ellipsis,
                        style: textTheme.labelMedium,
                      ),
                  ],
                ),
              ),
              IconButton(
                tooltip: tr('Fermer'),
                onPressed: () => Navigator.pop(panelContext),
                icon: const Icon(Icons.close_rounded),
              ),
            ],
          ),
        ),
        if (loading) const LinearProgressIndicator(minHeight: 2),
        Expanded(
          child: ListView.builder(
            // The season often arrives after the panel: placed again then.
            key: ValueKey(loading),
            controller: ScrollController(
              initialScrollOffset: math.max(0, current - 1) * rowHeight,
            ),
            itemExtent: rowHeight,
            itemCount: entries.length,
            itemBuilder: (context, index) {
              final entry = entries[index];
              final playing = index == current;
              final point = page._local == null ? _seen[entry.title] : null;
              final watched = !playing && (point?.watched ?? false);
              final left = point == null || watched || point.position <= 0
                  ? 0
                  : ((point.duration - point.position) / 60).round();
              final note = playing
                  ? tr('En cours de lecture')
                  : index == current + 1 && current >= 0
                  ? tr('Épisode suivant')
                  : left > 0
                  ? tr('Reste {0} min', [left])
                  : null;
              return ListTile(
                selected: playing,
                selectedTileColor: Look.accent.withValues(alpha: 0.12),
                leading: Icon(
                  playing
                      ? Icons.graphic_eq_rounded
                      : watched
                      ? Icons.check_circle_rounded
                      : Icons.play_circle_outline_rounded,
                  color: playing
                      ? Look.accent
                      : watched
                      ? AppColors.success
                      : AppColors.muted,
                ),
                title: Text(
                  trName(entry.title),
                  maxLines: 1,
                  overflow: TextOverflow.ellipsis,
                  style: TextStyle(
                    fontWeight: playing ? FontWeight.w700 : FontWeight.w500,
                    color: watched ? AppColors.muted : AppColors.text,
                  ),
                ),
                subtitle: note == null
                    ? null
                    : Text(
                        note,
                        style: TextStyle(
                          color: playing ? Look.accent : AppColors.muted,
                          fontSize: 11,
                        ),
                      ),
                onTap: playing
                    ? null
                    : () {
                        Navigator.pop(panelContext);
                        unawaited(page._playPlaylistEntry(entry));
                      },
              );
            },
          ),
        ),
      ],
    );
  }

  Future<void> _showAudioTracks() async {
    final tracks = _tracks.audio;
    final selected = _track.audio;
    await showModalBottomSheet<void>(
      context: context,
      backgroundColor: Look.surface,
      showDragHandle: true,
      isScrollControlled: true,
      shape: const RoundedRectangleBorder(
        borderRadius: BorderRadius.vertical(top: Radius.circular(26)),
      ),
      builder: (sheetContext) {
        return SafeArea(
          child: ConstrainedBox(
            constraints: BoxConstraints(
              maxHeight: MediaQuery.sizeOf(sheetContext).height * 0.72,
            ),
            child: Column(
              mainAxisSize: MainAxisSize.min,
              crossAxisAlignment: CrossAxisAlignment.start,
              children: [
                Padding(
                  padding: const EdgeInsets.fromLTRB(22, 4, 18, 8),
                  child: Row(
                    children: [
                      Icon(
                        Icons.graphic_eq_rounded,
                        color: Look.accent,
                        size: 24,
                      ),
                      const SizedBox(width: 10),
                      Expanded(
                        child: Text(
                          tr('Piste audio'),
                          style: Theme.of(sheetContext).textTheme.titleLarge,
                        ),
                      ),
                    ],
                  ),
                ),
                if (tracks.isEmpty)
                  Padding(
                    padding: const EdgeInsets.fromLTRB(22, 10, 22, 28),
                    child: Text(
                      tr('Aucune piste audio détectée.'),
                      style: Theme.of(sheetContext).textTheme.bodyMedium
                          ?.copyWith(color: AppColors.muted),
                    ),
                  )
                else
                  Flexible(
                    child: ListView.builder(
                      shrinkWrap: true,
                      itemCount: tracks.length,
                      itemBuilder: (context, index) {
                        final track = tracks[index];
                        final current = track.id == selected.id;
                        return ListTile(
                          dense: true,
                          leading: Icon(
                            current
                                ? Icons.check_circle_rounded
                                : Icons.audiotrack_rounded,
                            color: current ? Look.accent : AppColors.muted,
                          ),
                          title: Text(
                            _audioTrackLabel(track),
                            style: TextStyle(
                              fontWeight: current
                                  ? FontWeight.w700
                                  : FontWeight.w500,
                              color: AppColors.text,
                            ),
                          ),
                          onTap: () {
                            Navigator.pop(sheetContext);
                            unawaited(_player.setAudioTrack(track));
                            widget.playerPage._rememberChoice(
                              'audio',
                              track.language ?? '',
                            );
                          },
                        );
                      },
                    ),
                  ),
                ListenableBuilder(
                  listenable: prefs,
                  builder: (context, _) => SwitchListTile(
                    contentPadding: const EdgeInsets.symmetric(horizontal: 22),
                    title: Text(tr('Même volume partout')),
                    subtitle: Text(
                      tr(
                        'Les voix faibles montent, les bruits forts baissent.',
                      ),
                      style: const TextStyle(color: AppColors.muted),
                    ),
                    value: prefs.evenVolume,
                    onChanged: (value) async {
                      await prefs.set('play.even', value);
                      await widget.playerPage._evenVolume();
                    },
                  ),
                ),
                StatefulBuilder(
                  builder: (context, update) {
                    final page = widget.playerPage;
                    Future<void> change(double by) async {
                      await page._delaySound(
                        (page._soundDelay + by).clamp(-5.0, 5.0),
                      );
                      if (context.mounted) update(() {});
                    }

                    return ListTile(
                      contentPadding: const EdgeInsets.only(
                        left: 22,
                        right: 12,
                      ),
                      title: Text(tr('Décalage du son')),
                      trailing: Row(
                        mainAxisSize: MainAxisSize.min,
                        children: [
                          IconButton(
                            tooltip: tr('Moins'),
                            onPressed: () => unawaited(change(-0.1)),
                            icon: const Icon(Icons.remove_rounded),
                          ),
                          Text('${page._soundDelay.toStringAsFixed(1)} s'),
                          IconButton(
                            tooltip: tr('Plus'),
                            onPressed: () => unawaited(change(0.1)),
                            icon: const Icon(Icons.add_rounded),
                          ),
                        ],
                      ),
                    );
                  },
                ),
                const SizedBox(height: 8),
              ],
            ),
          ),
        );
      },
    );
  }

  Future<void> _showQuality() async {
    final page = widget.playerPage;
    unawaited(page._exploreOthers());
    void pick(
      BuildContext sheet,
      _QualityChoice choice, {
      bool automatic = false,
    }) {
      Navigator.pop(sheet);
      final change = page._selectChoice(
        choice,
        automatic: automatic,
        host: context,
      );
      unawaited(
        change.then((_) {
          if (mounted) setState(() {});
        }),
      );
    }

    await showModalBottomSheet<void>(
      context: context,
      backgroundColor: Look.surface,
      showDragHandle: true,
      isScrollControlled: true,
      shape: const RoundedRectangleBorder(
        borderRadius: BorderRadius.vertical(top: Radius.circular(26)),
      ),
      builder: (sheetContext) => SafeArea(
        child: ConstrainedBox(
          constraints: BoxConstraints(
            maxHeight: MediaQuery.sizeOf(sheetContext).height * 0.78,
          ),
          child: ListenableBuilder(
            listenable: Listenable.merge([page._qualities, page._exploring]),
            builder: (sheetContext, _) {
              final textTheme = Theme.of(sheetContext).textTheme;
              final groups = <int, List<_QualityChoice>>{};
              for (final choice in page._qualities.value) {
                groups.putIfAbsent(choice.height, () => []).add(choice);
              }
              final heights = groups.keys.toList()
                ..sort((left, right) => right.compareTo(left));
              return ListView(
                shrinkWrap: true,
                padding: const EdgeInsets.fromLTRB(22, 4, 22, 20),
                children: [
                  Row(
                    children: [
                      Icon(Icons.hd_rounded, color: Look.accent),
                      const SizedBox(width: 10),
                      Expanded(
                        child: Text(
                          tr('Qualité vidéo'),
                          style: textTheme.titleLarge,
                        ),
                      ),
                      if (page._exploring.value) ...[
                        const SizedBox(
                          width: 14,
                          height: 14,
                          child: CircularProgressIndicator(strokeWidth: 2),
                        ),
                        const SizedBox(width: 8),
                        Text(
                          tr('Recherche d’autres lecteurs…'),
                          style: textTheme.labelMedium,
                        ),
                      ],
                    ],
                  ),
                  const SizedBox(height: 10),
                  if (heights.isEmpty)
                    Padding(
                      padding: const EdgeInsets.symmetric(vertical: 18),
                      child: Row(
                        children: [
                          const SizedBox(
                            width: 18,
                            height: 18,
                            child: CircularProgressIndicator(strokeWidth: 2),
                          ),
                          const SizedBox(width: 12),
                          Text(tr('Chargement…')),
                        ],
                      ),
                    ),
                  if (heights.isNotEmpty)
                    ListTile(
                      contentPadding: EdgeInsets.zero,
                      autofocus: true,
                      leading: Icon(
                        page._preferredHeight == 0
                            ? Icons.check_circle_rounded
                            : Icons.auto_awesome_rounded,
                        color: page._preferredHeight == 0
                            ? Look.accent
                            : AppColors.muted,
                      ),
                      title: Text(tr('Automatique')),
                      subtitle: Text(
                        tr('S’adapte à ta connexion, sans coupure'),
                      ),
                      onTap: () => pick(
                        sheetContext,
                        page._suited ?? groups[heights.first]!.first,
                        automatic: true,
                      ),
                    ),
                  // One line for each picture: who sends it is our business.
                  for (final height in heights)
                    _buildQualityLine(
                      groups[height]!,
                      (choice) => pick(sheetContext, choice),
                    ),
                ],
              );
            },
          ),
        ),
      ),
    );
  }

  Widget _buildQualityLine(
    List<_QualityChoice> choices,
    void Function(_QualityChoice) pick,
  ) {
    final height = choices.first.height;
    final current = choices.indexWhere(
      (choice) => choice.url == widget.playerPage._currentUrl,
    );
    final chosen = current >= 0 && widget.playerPage._preferredHeight != 0;
    final bandwidth = choices[math.max(0, current)].variant?.bandwidth;
    final rate = bandwidth == null || bandwidth <= BigInt.zero
        ? 0.0
        : bandwidth / BigInt.from(1000000);
    final about = [
      aboutQuality(height, rate: rate),
      if (current >= 0) tr('en cours'),
    ].join(' · ');
    return ListTile(
      contentPadding: EdgeInsets.zero,
      leading: Icon(
        chosen ? Icons.check_circle_rounded : Icons.hd_outlined,
        color: chosen ? Look.accent : AppColors.muted,
      ),
      title: Text(
        height > 0 ? '${height}p' : tr('Qualité connue au lancement'),
      ),
      subtitle: about.isEmpty ? null : Text(about),
      trailing: choices.length > 1
          ? TextButton(
              onPressed: () => pick(choices[(current + 1) % choices.length]),
              child: Text(tr('Autre lecteur')),
            )
          : null,
      onTap: () => pick(choices[math.max(0, current)]),
    );
  }

  static const _speeds = [0.5, 0.75, 1.0, 1.25, 1.5, 1.75, 2.0];

  Widget _buildSpeedButton() {
    final rate = _player.state.rate;
    return PopupMenuButton<double>(
      tooltip: tr('Vitesse de lecture'),
      initialValue: rate,
      color: Look.surfaceAlt,
      onOpened: () => _hideTimer?.cancel(),
      onCanceled: _scheduleHide,
      onSelected: (value) {
        _setSpeed(value);
        _scheduleHide();
      },
      itemBuilder: (context) => [
        for (final speed in _speeds)
          PopupMenuItem(
            value: speed,
            child: Text(speed == 1 ? tr('Normale') : '$speed×'),
          ),
      ],
      child: Padding(
        padding: const EdgeInsets.all(8),
        child: rate == 1
            ? const Icon(Icons.speed_rounded, color: Colors.white, size: 22)
            : Text(
                '$rate×',
                style: TextStyle(
                  color: Look.accent,
                  fontWeight: FontWeight.w700,
                ),
              ),
      ),
    );
  }

  Future<void> _showKeyboardShortcuts() async {
    final shortcuts = <String, String>{
      tr('Espace / K'): tr('Lecture ou pause'),
      '← / J': tr('Reculer de 10 s'),
      '→ / L': tr('Avancer de 10 s'),
      '↑ / ↓': tr('Volume + / −'),
      'M': tr('Couper le son'),
      'F': tr('Plein écran'),
      tr('Échap'): tr('Quitter le plein écran ou la miniature'),
      'I': tr('Passer l’intro ou le générique'),
      'N': tr('Épisode suivant'),
      'B': tr('Épisode précédent'),
      'S': tr('Capture d’écran'),
      'C': tr('Sous-titres'),
      'A': tr('Piste audio'),
      'Q': tr('Qualité vidéo'),
      'P': tr('Liste de lecture'),
      '?': tr('Cette liste'),
    };
    await showModalBottomSheet<void>(
      context: context,
      backgroundColor: Look.surface,
      showDragHandle: true,
      isScrollControlled: true,
      shape: const RoundedRectangleBorder(
        borderRadius: BorderRadius.vertical(top: Radius.circular(26)),
      ),
      builder: (sheetContext) {
        final theme = Theme.of(sheetContext);
        return SafeArea(
          child: ConstrainedBox(
            constraints: BoxConstraints(
              maxHeight: MediaQuery.sizeOf(sheetContext).height * 0.78,
            ),
            child: Column(
              mainAxisSize: MainAxisSize.min,
              crossAxisAlignment: CrossAxisAlignment.start,
              children: [
                Padding(
                  padding: const EdgeInsets.fromLTRB(22, 4, 18, 8),
                  child: Row(
                    children: [
                      Icon(
                        Icons.keyboard_rounded,
                        color: Look.accent,
                        size: 24,
                      ),
                      const SizedBox(width: 10),
                      Expanded(
                        child: Text(
                          tr('Raccourcis clavier'),
                          style: theme.textTheme.titleLarge,
                        ),
                      ),
                    ],
                  ),
                ),
                Flexible(
                  child: ListView.separated(
                    shrinkWrap: true,
                    itemCount: shortcuts.length,
                    separatorBuilder: (_, _) =>
                        const Divider(height: 1, color: AppColors.borderSoft),
                    itemBuilder: (context, index) {
                      final entry = shortcuts.entries.elementAt(index);
                      return Padding(
                        padding: const EdgeInsets.symmetric(
                          horizontal: 22,
                          vertical: 11,
                        ),
                        child: Row(
                          children: [
                            Container(
                              constraints: const BoxConstraints(minWidth: 92),
                              padding: const EdgeInsets.symmetric(
                                horizontal: 10,
                                vertical: 5,
                              ),
                              decoration: BoxDecoration(
                                color: Colors.white.withValues(alpha: 0.08),
                                borderRadius: BorderRadius.circular(8),
                                border: Border.all(
                                  color: Colors.white.withValues(alpha: 0.14),
                                ),
                              ),
                              child: Text(
                                entry.key,
                                textAlign: TextAlign.center,
                                style: const TextStyle(
                                  fontFamily: 'Inter',
                                  fontSize: 11,
                                  fontWeight: FontWeight.w700,
                                  color: Colors.white,
                                ),
                              ),
                            ),
                            const SizedBox(width: 16),
                            Expanded(
                              child: Text(
                                entry.value,
                                style: theme.textTheme.bodyMedium?.copyWith(
                                  color: AppColors.text,
                                ),
                              ),
                            ),
                          ],
                        ),
                      );
                    },
                  ),
                ),
                const SizedBox(height: 8),
              ],
            ),
          ),
        );
      },
    );
  }

  /// What the viewer waits for, when the picture stands still.
  Widget _buildWaiting() {
    final page = widget.playerPage;
    final shown =
        page._offline ||
        page._trying ||
        (_buffering && _playing && !page._switching);
    return IgnorePointer(
      child: _WaitingRing(
        shown: shown,
        compact: widget.mini,
        // The button in the middle already turns.
        ring: !(_onPhone && _visible && !_locked && !page._trying),
        share: page._trying || page._offline
            ? const Stream<double>.empty()
            : _player.stream.bufferingPercentage,
        label: () {
          if (page._offline) {
            return tr('Connexion perdue. La vidéo reprendra toute seule.');
          }
          if (page._trying) return page._status ?? '';
          if (page._lostFor > const Duration(seconds: 3)) {
            return tr('Reconnexion… La vidéo reprendra toute seule.');
          }
          final speed = page._meter.speed;
          final need = page._needNow(page._flight(DateTime.now()));
          // The host is late, not the connection.
          if (_isLive || speed < 1000 || speed > need * 1.3) {
            return tr('Chargement…');
          }
          return tr('Connexion lente · {0} Mb/s', [
            (speed / 1e6).toStringAsFixed(speed < 1e6 ? 2 : 1),
          ]);
        },
        // Most waits are too short to need a word.
        patience: page._trying || page._offline
            ? Duration.zero
            : const Duration(seconds: 3),
      ),
    );
  }

  /// In place of the timeline: a live stream has no length.
  Widget _buildLiveBar() => ListenableBuilder(
    listenable: _seekListenable,
    builder: (context, _) {
      final ahead = _bufferNotifier.value - _positionNotifier.value;
      final late = ahead > _PlayerPageState._liveDelay;
      return Align(
        alignment: Alignment.centerLeft,
        child: TextButton.icon(
          onPressed: late
              ? () => unawaited(widget.playerPage._returnToLive())
              : null,
          style: TextButton.styleFrom(
            foregroundColor: Colors.white,
            disabledForegroundColor: Colors.white,
            backgroundColor: Colors.white.withValues(alpha: 0.1),
          ),
          icon: Icon(
            Icons.circle,
            size: 10,
            color: late ? AppColors.muted : AppColors.error,
          ),
          label: Text(
            late
                ? tr('Revenir au direct (-{0})', [_formatDuration(ahead)])
                : tr('EN DIRECT'),
            style: const TextStyle(fontWeight: FontWeight.w700, fontSize: 12),
          ),
        ),
      );
    },
  );

  Widget _buildSeekBar() {
    if (widget.playerPage._isLive) return _buildLiveBar();
    return ListenableBuilder(
      listenable: _seekListenable,
      builder: (context, _) {
        return _buildSeekBarContent(
          _dragPositionNotifier.value ?? _positionNotifier.value,
          _durationNotifier.value,
          _bufferNotifier.value,
        );
      },
    );
  }

  void _switchTime() {
    _bump();
    unawaited(
      prefs.set('play.left', !prefs.showLeft, quietly: true).then((_) {
        if (mounted) setState(() {});
      }),
    );
  }

  /// The margins that the bar keeps for its handle.
  static const _barEdge = 14.0;

  /// [bar] with the time under the mouse, and the name of the part it is in.
  Widget _withAim(Duration duration, Widget bar) {
    if (duration <= Duration.zero || _onPhone) return bar;
    return LayoutBuilder(
      builder: (context, constraints) {
        final width = constraints.maxWidth;
        return Stack(
          clipBehavior: Clip.none,
          children: [
            bar,
            ValueListenableBuilder(
              valueListenable: _aim,
              builder: (context, aim, _) {
                if (aim == null || width <= _barEdge * 2) {
                  return const SizedBox.shrink();
                }
                final at =
                    duration *
                    ((aim - _barEdge) / (width - _barEdge * 2)).clamp(0.0, 1.0);
                final seconds = at.inMilliseconds / 1000;
                final part = widget.playerPage._parts.segments
                    .where((one) => seconds >= one.start && seconds < one.end)
                    .firstOrNull;
                return Positioned(
                  // Its middle stays under the mouse, inside of the bar.
                  left: aim.clamp(44.0, math.max(44.0, width - 44)) - 80,
                  width: 160,
                  bottom: 29,
                  child: IgnorePointer(
                    child: Center(
                      child: Container(
                        padding: const EdgeInsets.symmetric(
                          horizontal: 9,
                          vertical: 5,
                        ),
                        decoration: BoxDecoration(
                          color: Colors.black.withValues(alpha: 0.86),
                          borderRadius: BorderRadius.circular(8),
                          border: Border.all(color: Colors.white24),
                        ),
                        child: Text(
                          [
                            if (part != null)
                              switch (part.kind) {
                                'intro' => tr('Intro'),
                                'recap' => tr('Résumé'),
                                _ => tr('Générique'),
                              },
                            _formatDuration(at),
                          ].join(' · '),
                          maxLines: 1,
                          style: const TextStyle(
                            fontFamily: 'Inter',
                            fontSize: 12,
                            fontWeight: FontWeight.w700,
                            color: Colors.white,
                          ),
                        ),
                      ),
                    ),
                  ),
                );
              },
            ),
          ],
        );
      },
    );
  }

  Widget _buildSeekBarContent(
    Duration position,
    Duration duration,
    Duration buffer,
  ) {
    final enabled = duration > Duration.zero;
    final totalMs = enabled ? duration.inMilliseconds.toDouble() : 1.0;
    final value = (position.inMilliseconds / totalMs)
        .clamp(0.0, 1.0)
        .toDouble();
    final buffered = (buffer.inMilliseconds / totalMs).clamp(0.0, 1.0);
    final secondary = math.max(value, buffered.toDouble());
    const timeStyle = TextStyle(
      fontFamily: 'Inter',
      fontSize: 12,
      fontWeight: FontWeight.w600,
      color: Colors.white70,
    );
    final left = duration - position;
    return Row(
      children: [
        SizedBox(
          width: 52,
          child: Text(_formatDuration(position), style: timeStyle),
        ),
        Expanded(
          child: MouseRegion(
            onEnter: (_) => setState(() => _overBar = true),
            onHover: (event) => _aim.value = event.localPosition.dx,
            onExit: (_) {
              _aim.value = null;
              setState(() => _overBar = false);
            },
            child: _withAim(
              enabled ? duration : Duration.zero,
              SliderTheme(
                data: SliderTheme.of(context).copyWith(
                  trackHeight: _overBar || _dragPositionNotifier.value != null
                      ? 6
                      : 3,
                  trackShape: _PartsTrack([
                    if (enabled)
                      for (final part in widget.playerPage._parts.segments)
                        (
                          (part.start * 1000 / totalMs).clamp(0.0, 1.0),
                          (part.end * 1000 / totalMs).clamp(0.0, 1.0),
                        ),
                  ]),
                  thumbShape: const RoundSliderThumbShape(
                    enabledThumbRadius: 6,
                  ),
                  overlayShape: const RoundSliderOverlayShape(
                    overlayRadius: 14,
                  ),
                  activeTrackColor: Look.accent,
                  inactiveTrackColor: Colors.white.withValues(alpha: 0.22),
                  secondaryActiveTrackColor: Colors.white.withValues(
                    alpha: 0.42,
                  ),
                  thumbColor: Look.accent,
                  overlayColor: Look.accent.withValues(alpha: 0.18),
                ),
                child: Slider(
                  value: value,
                  secondaryTrackValue: secondary,
                  min: 0,
                  max: 1,
                  onChanged: enabled
                      ? (next) {
                          _hideTimer?.cancel();
                          _dragPositionNotifier.value = Duration(
                            milliseconds: (next * totalMs).round(),
                          );
                        }
                      : null,
                  onChangeEnd: enabled
                      ? (next) {
                          _seekTo(
                            Duration(milliseconds: (next * totalMs).round()),
                          );
                          _scheduleHide();
                        }
                      : null,
                ),
              ),
            ),
          ),
        ),
        // The whole length, or what is left of it: one click for the other.
        Tooltip(
          message: enabled ? tr('Durée ou temps restant') : '',
          waitDuration: const Duration(milliseconds: 700),
          child: MouseRegion(
            cursor: enabled ? SystemMouseCursors.click : MouseCursor.defer,
            child: GestureDetector(
              behavior: HitTestBehavior.opaque,
              onTap: enabled ? _switchTime : null,
              child: Container(
                width: 62,
                padding: const EdgeInsets.symmetric(vertical: 8),
                child: Text(
                  enabled && prefs.showLeft
                      ? '−${_formatDuration(left.isNegative ? Duration.zero : left)}'
                      : _formatDuration(duration),
                  textAlign: TextAlign.right,
                  style: timeStyle,
                ),
              ),
            ),
          ),
        ),
        if (enabled &&
            duration > const Duration(minutes: 1) &&
            !widget.mini &&
            MediaQuery.sizeOf(context).width >= 640) ...[
          const SizedBox(width: 14),
          // Its place stays: the bar must not grow under the mouse.
          Visibility.maintain(
            visible: left > const Duration(minutes: 1),
            child: Text(
              endLabel(
                DateTime.now(),
                // Faster than usual, it ends earlier.
                left * (1 / _player.state.rate.clamp(0.25, 4)),
              ),
              style: timeStyle,
            ),
          ),
        ],
      ],
    );
  }

  Widget _buildQualityChip() {
    final page = widget.playerPage;
    final choice = page._choice;
    final height = _player.state.height ?? 0;
    final shown = page._switching
        ? tr('Changement…')
        : [
            if (page._preferredHeight == 0) 'Auto',
            if ((choice?.height ?? 0) > 0)
              '${choice!.height}p'
            else if (height > 0)
              '${height}p',
          ].join(' · ');
    return Tooltip(
      message: tr('Qualité vidéo (Q)'),
      child: InkWell(
        borderRadius: BorderRadius.circular(14),
        onTap: _showQuality,
        child: Container(
          padding: const EdgeInsets.symmetric(horizontal: 12, vertical: 7),
          decoration: BoxDecoration(
            color: Colors.white.withValues(alpha: 0.09),
            borderRadius: BorderRadius.circular(14),
            border: Border.all(color: Colors.white.withValues(alpha: 0.16)),
          ),
          child: Row(
            mainAxisSize: MainAxisSize.min,
            children: [
              Icon(Icons.hd_rounded, size: 20, color: Look.accent),
              const SizedBox(width: 8),
              Column(
                crossAxisAlignment: CrossAxisAlignment.start,
                mainAxisSize: MainAxisSize.min,
                children: [
                  Text(
                    tr('QUALITÉ'),
                    style: TextStyle(
                      fontFamily: 'Inter',
                      fontSize: 8,
                      fontWeight: FontWeight.w700,
                      letterSpacing: 1.2,
                      color: Colors.white.withValues(alpha: 0.6),
                    ),
                  ),
                  ConstrainedBox(
                    constraints: const BoxConstraints(maxWidth: 120),
                    child: Text(
                      shown,
                      maxLines: 1,
                      overflow: TextOverflow.ellipsis,
                      style: const TextStyle(
                        fontFamily: 'Inter',
                        fontSize: 12,
                        fontWeight: FontWeight.w700,
                        color: Colors.white,
                      ),
                    ),
                  ),
                ],
              ),
              const SizedBox(width: 2),
              const Icon(
                Icons.expand_more_rounded,
                size: 18,
                color: Colors.white70,
              ),
            ],
          ),
        ),
      ),
    );
  }

  Widget _buildVolumeSlider() {
    return SliderTheme(
      data: SliderTheme.of(context).copyWith(
        trackHeight: 2,
        thumbShape: const RoundSliderThumbShape(enabledThumbRadius: 5),
        overlayShape: const RoundSliderOverlayShape(overlayRadius: 12),
        activeTrackColor: Colors.white,
        inactiveTrackColor: Colors.white.withValues(alpha: 0.24),
        thumbColor: Colors.white,
        overlayColor: Colors.white.withValues(alpha: 0.12),
      ),
      child: Slider(
        value: _volume.clamp(0, loudest).toDouble(),
        min: 0,
        max: loudest,
        onChanged: _setVolume,
      ),
    );
  }

  Widget _buildCacheChip() {
    // Like mpv: what is ready ahead of the picture, not the whole cache.
    return AnimatedBuilder(
      animation: _seekListenable,
      builder: (context, _) {
        final ahead = _bufferNotifier.value - _positionNotifier.value;
        final buffer = ahead.isNegative ? Duration.zero : ahead;
        final chip = Container(
          padding: const EdgeInsets.symmetric(horizontal: 10, vertical: 7),
          decoration: BoxDecoration(
            color: Colors.white.withValues(alpha: 0.08),
            borderRadius: BorderRadius.circular(11),
            border: Border.all(color: Colors.white.withValues(alpha: 0.12)),
          ),
          child: Row(
            mainAxisSize: MainAxisSize.min,
            children: [
              if (_buffering)
                SizedBox(
                  width: 15,
                  height: 15,
                  child: CircularProgressIndicator(
                    strokeWidth: 1.8,
                    color: Look.accent,
                  ),
                )
              else
                Icon(
                  Icons.cloud_download_rounded,
                  size: 18,
                  color: Look.accent,
                ),
              const SizedBox(width: 6),
              Text(
                _buffering
                    ? tr('Mise en cache…')
                    : 'Cache ${_formatDuration(buffer)}',
                style: const TextStyle(
                  fontFamily: 'Inter',
                  fontSize: 12,
                  fontWeight: FontWeight.w600,
                  color: Colors.white,
                ),
              ),
            ],
          ),
        );
        return InkWell(
          borderRadius: BorderRadius.circular(11),
          onTap: () async =>
              _showNotice(await widget.playerPage._pictureReport()),
          child: chip,
        );
      },
    );
  }

  /// Stays when the controls are hidden, like the picture it is about.
  Widget _buildSkipButton() {
    final page = widget.playerPage;
    return Positioned(
      right: _inHand ? 16 : 24,
      // One place only: a button that moves with the controls is missed.
      bottom: _inHand ? 104 : 128,
      child: SafeArea(
        child: ValueListenableBuilder<SkipSegment?>(
          valueListenable: page._segment,
          builder: (context, segment, _) {
            if (segment == null || page._nextCountdown != null) {
              return const SizedBox.shrink();
            }
            final next = page._leadsToNext(segment);
            return FilledButton.icon(
              style: FilledButton.styleFrom(
                backgroundColor: Colors.white,
                foregroundColor: Colors.black,
                padding: _inHand
                    ? const EdgeInsets.symmetric(horizontal: 14, vertical: 9)
                    : const EdgeInsets.symmetric(horizontal: 18, vertical: 14),
                shape: RoundedRectangleBorder(
                  borderRadius: BorderRadius.circular(14),
                ),
              ),
              onPressed: () => unawaited(page._skipSegment()),
              icon: Icon(
                next ? Icons.skip_next_rounded : Icons.fast_forward_rounded,
                size: 20,
              ),
              label: Text(
                next
                    ? tr('Épisode suivant')
                    : switch (segment.kind) {
                        'intro' => tr('Passer l’intro'),
                        'recap' => tr('Passer le résumé'),
                        _ => tr('Passer le générique'),
                      },
                style: const TextStyle(fontWeight: FontWeight.w700),
              ),
            );
          },
        ),
      ),
    );
  }

  Widget _buildNextEpisodeBar() {
    final page = widget.playerPage;
    final countdown = page._nextCountdown;
    // Before the end, the button of the credits offers it.
    if (countdown == null) return const SizedBox.shrink();
    final image = (page._nextSeason ?? page._about).image;
    return Padding(
      padding: const EdgeInsets.only(bottom: 6),
      child: Row(
        mainAxisAlignment: MainAxisAlignment.end,
        children: [
          if (image.isNotEmpty) ...[
            ClipRRect(
              borderRadius: BorderRadius.circular(8),
              child: SizedBox(
                width: 48,
                height: 72,
                child: PosterImage(image: image, decodeWidth: 144),
              ),
            ),
            const SizedBox(width: 10),
          ],
          TextButton(
            onPressed: page._cancelCountdown,
            child: Text(tr('Annuler')),
          ),
          const SizedBox(width: 8),
          FilledButton.icon(
            style: FilledButton.styleFrom(
              backgroundColor: Colors.white,
              foregroundColor: Colors.black,
              padding: const EdgeInsets.symmetric(horizontal: 16, vertical: 12),
              shape: RoundedRectangleBorder(
                borderRadius: BorderRadius.circular(14),
              ),
            ),
            onPressed: () => unawaited(page._playNext()),
            // A ring that empties until it starts.
            icon: SizedBox.square(
              dimension: 24,
              child: Stack(
                alignment: Alignment.center,
                children: [
                  Positioned.fill(
                    child: TweenAnimationBuilder(
                      tween: Tween<double>(
                        begin: 1,
                        end: (countdown - 1) / _PlayerPageState._countdownFrom,
                      ),
                      duration: MediaQuery.disableAnimationsOf(context)
                          ? Duration.zero
                          : const Duration(seconds: 1),
                      builder: (context, value, _) => CircularProgressIndicator(
                        value: value,
                        strokeWidth: 2.4,
                        color: Colors.black,
                        backgroundColor: Colors.black12,
                      ),
                    ),
                  ),
                  const Icon(Icons.skip_next_rounded, size: 16),
                ],
              ),
            ),
            label: ConstrainedBox(
              constraints: const BoxConstraints(maxWidth: 300),
              child: Text(
                tr('Épisode suivant dans {0} s', [countdown]),
                maxLines: 1,
                overflow: TextOverflow.ellipsis,
                style: const TextStyle(fontWeight: FontWeight.w700),
              ),
            ),
          ),
        ],
      ),
    );
  }

  bool get _onPhone => !widget.playerPage._supportsMiniWindow;

  /// Held in the hand: small buttons on one line, the rest behind "Plus". A
  /// television keeps large ones, seen from the sofa.
  bool get _inHand => _onPhone && !isTv;

  /// On a phone the main buttons are in the middle of the picture, under the
  /// thumbs, away from the small ones.
  Widget _buildCenterTransport() {
    Widget skip(IconData icon, String tooltip, VoidCallback onPressed) =>
        IconButton(
          tooltip: tooltip,
          onPressed: onPressed,
          iconSize: _inHand ? 28 : 38,
          padding: EdgeInsets.all(_inHand ? 10 : 12),
          color: Colors.white,
          style: IconButton.styleFrom(backgroundColor: Colors.black38),
          icon: Icon(icon),
        );
    return Center(
      child: Row(
        mainAxisSize: MainAxisSize.min,
        children: [
          if (!_isLive) ...[
            skip(Icons.replay_10_rounded, tr('Reculer de 10 s'), () {
              _seekBy(-10);
              _scheduleHide();
            }),
            SizedBox(width: _inHand ? 28 : 34),
          ],
          SizedBox.square(
            dimension: _inHand ? 58 : 76,
            child: IconButton(
              tooltip: _playing ? tr('Pause') : tr('Lecture'),
              focusNode: _playFocus,
              onPressed: _togglePlay,
              style:
                  IconButton.styleFrom(
                    backgroundColor: Look.accent,
                    foregroundColor: Colors.black,
                    shape: const CircleBorder(),
                  ).copyWith(
                    // Seen from the sofa.
                    side: WidgetStateProperty.resolveWith(
                      (states) => isTv && states.contains(WidgetState.focused)
                          ? const BorderSide(color: Colors.white, width: 4)
                          : null,
                    ),
                  ),
              icon: _buffering && _playing
                  ? SizedBox.square(
                      dimension: _inHand ? 24 : 30,
                      child: const CircularProgressIndicator(
                        strokeWidth: 3,
                        color: Colors.black,
                      ),
                    )
                  : Icon(
                      _playing ? Icons.pause_rounded : Icons.play_arrow_rounded,
                      size: _inHand ? 34 : 44,
                    ),
            ),
          ),
          if (!_isLive) ...[
            SizedBox(width: _inHand ? 28 : 34),
            skip(Icons.forward_10_rounded, tr('Avancer de 10 s'), () {
              _seekBy(10);
              _scheduleHide();
            }),
          ],
        ],
      ),
    );
  }

  /// "24 min", empty without a timer.
  String get _sleepLeft {
    final left = widget.playerPage._sleepAt?.difference(DateTime.now());
    if (left == null || left.isNegative) return '';
    return tr('{0} min', [left.inMinutes + 1]);
  }

  Future<void> _showSleepTimer() async {
    final page = widget.playerPage;
    final left = page._sleepAt?.difference(DateTime.now()).inMinutes;
    await showModalBottomSheet<void>(
      context: context,
      backgroundColor: Look.surface,
      showDragHandle: true,
      builder: (sheetContext) => SafeArea(
        child: SingleChildScrollView(
          padding: const EdgeInsets.fromLTRB(22, 0, 22, 22),
          child: Column(
            mainAxisSize: MainAxisSize.min,
            crossAxisAlignment: CrossAxisAlignment.start,
            children: [
              Text(
                tr('Mettre en pause dans'),
                style: Theme.of(sheetContext).textTheme.titleLarge,
              ),
              if (left != null) ...[
                const SizedBox(height: 6),
                Text(
                  tr('Reste {0} min', [left + 1]),
                  style: const TextStyle(color: AppColors.muted),
                ),
              ],
              const SizedBox(height: 14),
              Wrap(
                spacing: 8,
                runSpacing: 8,
                children: [
                  for (final (minutes, label) in [
                    (null, tr('Jamais')),
                    for (final minutes in const [15, 30, 45, 60, 90])
                      (minutes, tr('{0} min', [minutes])),
                    if (!_isLive) (0, tr('Fin de la vidéo')),
                  ])
                    ChoiceChip(
                      label: Text(label),
                      showCheckmark: false,
                      selected: minutes == null
                          ? !page._sleeping
                          : minutes == 0 && page._sleepAtEnd,
                      onSelected: (_) {
                        page._sleepIn(minutes);
                        Navigator.pop(sheetContext);
                      },
                    ),
                ],
              ),
            ],
          ),
        ),
      ),
    );
  }

  /// Nothing answers to the fingers but the button that unlocks.
  bool _locked = false;

  Widget _buildLock() => Align(
    alignment: Alignment.bottomCenter,
    child: SafeArea(
      child: Padding(
        padding: const EdgeInsets.only(bottom: 24),
        child: AnimatedOpacity(
          opacity: _visible ? 1 : 0,
          duration: const Duration(milliseconds: 150),
          child: FilledButton.icon(
            onPressed: () {
              if (!_visible) return _toggleVisible();
              setState(() => _locked = false);
              _scheduleHide();
            },
            icon: const Icon(Icons.lock_open_rounded, size: 20),
            label: Text(tr('Déverrouiller')),
          ),
        ),
      ),
    ),
  );

  Widget _buildTransport({bool compact = false}) {
    final hasNext = widget.playerPage._hasNextEpisode;
    return Row(
      mainAxisSize: MainAxisSize.min,
      children: [
        if (widget.playerPage._hasPreviousEpisode) ...[
          _PlayerIconButton(
            icon: Icons.skip_previous_rounded,
            tooltip: tr('Épisode précédent (B)'),
            size: 24,
            onPressed: () => unawaited(_playPreviousFromShortcut()),
          ),
          const SizedBox(width: 8),
        ],
        if (!_isLive) ...[
          _PlayerIconButton(
            icon: Icons.replay_10_rounded,
            tooltip: tr('Reculer de 10 s (←)'),
            size: 24,
            onPressed: () => _seekBy(-10),
          ),
          const SizedBox(width: 8),
        ],
        _PlayPauseButton(
          playing: _playing,
          onPressed: _togglePlay,
          compact: compact,
        ),
        if (!_isLive) ...[
          const SizedBox(width: 8),
          _PlayerIconButton(
            icon: Icons.forward_10_rounded,
            tooltip: tr('Avancer de 10 s (→)'),
            size: 24,
            onPressed: () => _seekBy(10),
          ),
        ],
        if (hasNext) ...[
          const SizedBox(width: 8),
          _PlayerIconButton(
            icon: Icons.skip_next_rounded,
            tooltip: tr('Épisode suivant (N)'),
            size: 24,
            onPressed: () => unawaited(_playNextFromShortcut()),
          ),
        ],
      ],
    );
  }

  List<Widget> _buildLeftUtilities() {
    return [
      if (widget.playerPage._isSeries)
        TextButton.icon(
          onPressed: _showPlaylist,
          style: TextButton.styleFrom(
            foregroundColor: Colors.white,
            padding: const EdgeInsets.symmetric(horizontal: 10),
          ),
          icon: const Icon(Icons.format_list_bulleted_rounded, size: 20),
          label: Text(tr('Épisodes')),
        ),
      _PlayerIconButton(
        icon: Icons.graphic_eq_rounded,
        tooltip: tr('Piste audio (A)'),
        onPressed: _showAudioTracks,
      ),
      _buildQualityChip(),
      if (!_isLive) _buildSpeedButton(),
    ];
  }

  List<Widget> _buildRightUtilities(bool showVolumeSlider) {
    final page = widget.playerPage;
    final fullscreen = _isFullscreen;
    final subtitlesOn = _subtitlesOn;
    return [
      _PlayerIconButton(
        icon: _volumeIcon,
        tooltip: _volumeTooltip,
        onPressed: _toggleMute,
      ),
      if (showVolumeSlider) SizedBox(width: 86, child: _buildVolumeSlider()),
      const SizedBox(width: 4),
      _buildCacheChip(),
      if (page._supportsMiniWindow)
        _PlayerIconButton(
          icon: Icons.screenshot_rounded,
          tooltip: tr('Capture d’écran (S)'),
          onPressed: () => unawaited(_captureScreenshot()),
        ),
      _PlayerIconButton(
        icon: Icons.bedtime_outlined,
        tooltip: tr('Minuterie de sommeil'),
        active: page._sleeping,
        onPressed: () => unawaited(_showSleepTimer()),
      ),
      if (page._sleepAt != null)
        Padding(
          padding: const EdgeInsets.only(right: 8),
          child: Ticking(
            builder: (context) => Text(
              _sleepLeft,
              style: TextStyle(
                fontFamily: 'Inter',
                fontSize: 12,
                fontWeight: FontWeight.w700,
                color: Look.accent,
              ),
            ),
          ),
        ),
      if (!isTv)
        _PlayerIconButton(
          icon: Icons.cast_rounded,
          tooltip: tr('Regarder sur la télé'),
          onPressed: () => unawaited(page._chooseTelevision()),
        ),
      if (page._canMini)
        _PlayerIconButton(
          icon: Icons.picture_in_picture_rounded,
          tooltip: tr('Réduire en miniature'),
          onPressed: () => page._setMini(!page._mini),
        ),
      _PlayerIconButton(
        icon: subtitlesOn
            ? Icons.subtitles_rounded
            : Icons.subtitles_off_rounded,
        tooltip: page._subtitleBusy
            ? tr('Recherche de sous-titres…')
            : tr('Sous-titres (C)'),
        active: subtitlesOn,
        onPressed: page._subtitleBusy
            ? null
            : () => unawaited(page._chooseSubtitle(host: context)),
      ),
      if (!isTv)
        _PlayerIconButton(
          icon: fullscreen
              ? Icons.fullscreen_exit_rounded
              : Icons.fullscreen_rounded,
          tooltip: fullscreen
              ? tr('Quitter le plein écran (Échap)')
              : tr('Plein écran (F)'),
          onPressed: () => unawaited(_toggleFullscreen()),
        ),
    ];
  }

  /// One thin line under the bar of the time: what is used while watching.
  Widget _buildHandRow(double width) {
    final page = widget.playerPage;
    // Upright, the least used ones are only behind "Plus".
    final roomy = width >= 520;
    final subtitlesOn = _subtitlesOn;
    return Row(
      children: [
        if (page._isSeries)
          _PlayerIconButton(
            icon: Icons.format_list_bulleted_rounded,
            tooltip: tr('Épisodes'),
            small: true,
            onPressed: _showPlaylist,
          ),
        if (roomy && page._hasPreviousEpisode)
          _PlayerIconButton(
            icon: Icons.skip_previous_rounded,
            tooltip: tr('Épisode précédent'),
            small: true,
            onPressed: () => unawaited(_playPreviousFromShortcut()),
          ),
        if (page._hasNextEpisode)
          _PlayerIconButton(
            icon: Icons.skip_next_rounded,
            tooltip: tr('Épisode suivant'),
            small: true,
            onPressed: () => unawaited(_playNextFromShortcut()),
          ),
        const Spacer(),
        _buildQualityText(),
        if (roomy && !_isLive) _buildSpeedButton(),
        _PlayerIconButton(
          icon: Icons.graphic_eq_rounded,
          tooltip: tr('Piste audio'),
          small: true,
          onPressed: _showAudioTracks,
        ),
        _PlayerIconButton(
          icon: subtitlesOn
              ? Icons.subtitles_rounded
              : Icons.subtitles_off_rounded,
          tooltip: tr('Sous-titres'),
          active: subtitlesOn,
          small: true,
          onPressed: page._subtitleBusy
              ? null
              : () => unawaited(page._chooseSubtitle(host: context)),
        ),
        _PlayerIconButton(
          icon: Icons.screen_rotation_rounded,
          tooltip: page._portrait
              ? tr('Passer en paysage')
              : tr('Passer en portrait'),
          small: true,
          onPressed: () => unawaited(page._rotate()),
        ),
      ],
    );
  }

  /// "1080p", without a box around it.
  Widget _buildQualityText() {
    final page = widget.playerPage;
    final chosen = page._choice?.height ?? 0;
    final height = chosen > 0 ? chosen : _player.state.height ?? 0;
    return TextButton(
      onPressed: _showQuality,
      style: TextButton.styleFrom(
        foregroundColor: Colors.white,
        minimumSize: const Size(42, 42),
        padding: const EdgeInsets.symmetric(horizontal: 8),
        tapTargetSize: MaterialTapTargetSize.shrinkWrap,
        textStyle: const TextStyle(
          fontFamily: 'Inter',
          fontSize: 13,
          fontWeight: FontWeight.w700,
        ),
      ),
      child: Text(
        page._switching
            ? '…'
            : height > 0
            ? '${height}p'
            : 'Auto',
      ),
    );
  }

  /// What is seldom used, away from the picture.
  Future<void> _showMore() async {
    final page = widget.playerPage;
    _hideTimer?.cancel();
    await showModalBottomSheet<void>(
      context: context,
      backgroundColor: Look.surface,
      showDragHandle: true,
      isScrollControlled: true,
      builder: (sheetContext) {
        Widget line(IconData icon, String title, VoidCallback onTap) =>
            ListTile(
              dense: true,
              leading: Icon(icon, size: 22),
              title: Text(title),
              onTap: () {
                Navigator.pop(sheetContext);
                onTap();
              },
            );
        return SafeArea(
          child: ConstrainedBox(
            constraints: BoxConstraints(
              maxHeight: MediaQuery.sizeOf(sheetContext).height * 0.8,
            ),
            child: SingleChildScrollView(
              padding: const EdgeInsets.only(bottom: 12),
              child: Column(
                mainAxisSize: MainAxisSize.min,
                crossAxisAlignment: CrossAxisAlignment.start,
                children: [
                  if (!_isLive)
                    Padding(
                      padding: const EdgeInsets.fromLTRB(16, 0, 16, 8),
                      child: Column(
                        crossAxisAlignment: CrossAxisAlignment.start,
                        children: [
                          Text(tr('Vitesse de lecture')),
                          const SizedBox(height: 8),
                          Wrap(
                            spacing: 6,
                            runSpacing: 6,
                            children: [
                              for (final speed in _speeds)
                                ChoiceChip(
                                  label: Text(
                                    speed == 1 ? tr('Normale') : '$speed×',
                                  ),
                                  showCheckmark: false,
                                  selected: _player.state.rate == speed,
                                  onSelected: (_) {
                                    Navigator.pop(sheetContext);
                                    _setSpeed(speed);
                                  },
                                ),
                            ],
                          ),
                        ],
                      ),
                    ),
                  if (page._hasPreviousEpisode)
                    line(
                      Icons.skip_previous_rounded,
                      tr('Épisode précédent'),
                      () => unawaited(_playPreviousFromShortcut()),
                    ),
                  line(
                    Icons.bedtime_outlined,
                    [
                      tr('Minuterie de sommeil'),
                      _sleepLeft,
                    ].where((part) => part.isNotEmpty).join(' · '),
                    () => unawaited(_showSleepTimer()),
                  ),
                  line(
                    _volumeIcon,
                    // The tooltip talks about the keys of a keyboard.
                    _volumeTooltip.split(' (').first,
                    _toggleMute,
                  ),
                  if (page._canMini)
                    line(
                      Icons.picture_in_picture_rounded,
                      tr('Réduire en miniature'),
                      () => page._setMini(!page._mini),
                    ),
                  line(
                    Icons.info_outline_rounded,
                    tr('État de la lecture'),
                    () async => _showNotice(await page._pictureReport()),
                  ),
                ],
              ),
            ),
          ),
        );
      },
    );
    _scheduleHide();
  }

  void _setSpeed(double value) => unawaited(
    _player.setRate(value).then((_) {
      unawaited(prefs.set('play.speed', value, quietly: true));
      if (mounted) setState(() {});
    }),
  );

  bool get _subtitlesOn =>
      widget.playerPage._selectedSubtitle != null ||
      (_track.subtitle.id != 'no' && _track.subtitle.id != 'auto');

  Widget _buildControlsRow(double width) {
    // Below, the buttons of the right side do not fit beside the others.
    final compact = width < 1200;
    final showVolumeSlider = width >= 1340;
    final left = _buildLeftUtilities();
    final right = _buildRightUtilities(showVolumeSlider);
    if (_inHand) return _buildHandRow(width);
    if (_onPhone) {
      return Wrap(
        alignment: WrapAlignment.center,
        crossAxisAlignment: WrapCrossAlignment.center,
        spacing: 2,
        runSpacing: 2,
        children: [
          ...left,
          ...right,
          if (widget.playerPage._hasPreviousEpisode)
            _PlayerIconButton(
              icon: Icons.skip_previous_rounded,
              tooltip: tr('Épisode précédent'),
              size: 24,
              onPressed: () => unawaited(_playPreviousFromShortcut()),
            ),
          if (widget.playerPage._hasNextEpisode)
            _PlayerIconButton(
              icon: Icons.skip_next_rounded,
              tooltip: tr('Épisode suivant'),
              size: 24,
              onPressed: () => unawaited(_playNextFromShortcut()),
            ),
        ],
      );
    }
    if (compact) {
      return Column(
        mainAxisSize: MainAxisSize.min,
        children: [
          _buildTransport(),
          const SizedBox(height: 4),
          Wrap(
            alignment: WrapAlignment.center,
            crossAxisAlignment: WrapCrossAlignment.center,
            spacing: 2,
            runSpacing: 2,
            children: [...left, ...right],
          ),
        ],
      );
    }
    return Row(
      children: [
        Expanded(child: Row(children: left)),
        _buildTransport(),
        Expanded(
          child: Row(mainAxisAlignment: MainAxisAlignment.end, children: right),
        ),
      ],
    );
  }

  Widget _buildTopBar() {
    final page = widget.playerPage;
    final metadata = page._metadata;
    final shown = trName(page._displayTitle);
    final series = trName(metadata.seriesTitle);
    final season = trName(metadata.seasonTitle);
    final sameTitle = series.isEmpty || series == shown;
    final heading = sameTitle ? shown : series;
    final subtitleParts = <String>[
      if (!sameTitle) shown,
      if (season.isNotEmpty &&
          season != heading &&
          season != 'Movie' &&
          season != 'Film')
        season,
      if (page._source.isNotEmpty) page._source,
    ];
    return Positioned(
      left: 0,
      right: 0,
      top: 0,
      child: Container(
        decoration: BoxDecoration(
          gradient: LinearGradient(
            begin: Alignment.topCenter,
            end: Alignment.bottomCenter,
            colors: [Colors.black.withValues(alpha: 0.82), Colors.transparent],
          ),
        ),
        padding: const EdgeInsets.only(bottom: 28),
        child: SafeArea(
          bottom: false,
          child: Padding(
            padding: const EdgeInsets.fromLTRB(10, 8, 14, 0),
            child: Row(
              children: [
                _PlayerIconButton(
                  icon: Icons.arrow_back_rounded,
                  tooltip: tr('Retour'),
                  onPressed: () => unawaited(_handleBack()),
                ),
                const SizedBox(width: 8),
                Expanded(
                  child: Column(
                    crossAxisAlignment: CrossAxisAlignment.start,
                    mainAxisSize: MainAxisSize.min,
                    children: [
                      Text(
                        heading,
                        maxLines: 1,
                        overflow: TextOverflow.ellipsis,
                        style: Theme.of(context).textTheme.titleMedium
                            ?.copyWith(
                              color: Colors.white,
                              fontWeight: FontWeight.w700,
                              fontSize: _inHand ? 15 : 18,
                            ),
                      ),
                      if (subtitleParts.isNotEmpty)
                        Padding(
                          padding: const EdgeInsets.only(top: 2),
                          child: Text(
                            subtitleParts.join(' · '),
                            maxLines: 1,
                            overflow: TextOverflow.ellipsis,
                            style: Theme.of(context).textTheme.labelSmall
                                ?.copyWith(color: Colors.white70),
                          ),
                        ),
                    ],
                  ),
                ),
                // The clock of the system is hidden.
                if (_isFullscreen || _onPhone) ...[
                  const SizedBox(width: 10),
                  EndClock(
                    style: Theme.of(context).textTheme.titleSmall
                        ?.copyWith(color: Colors.white),
                  ),
                  const SizedBox(width: 10),
                ],
                if (page._supportsMiniWindow)
                  _PlayerIconButton(
                    icon: Icons.keyboard_rounded,
                    tooltip: tr('Raccourcis clavier'),
                    size: 20,
                    onPressed: _showKeyboardShortcuts,
                  ),
                if (_inHand) ...[
                  _PlayerIconButton(
                    icon: Icons.cast_rounded,
                    tooltip: tr('Regarder sur la télé'),
                    small: true,
                    onPressed: () => unawaited(page._chooseTelevision()),
                  ),
                  _PlayerIconButton(
                    icon: Icons.lock_outline_rounded,
                    tooltip: tr('Verrouiller l’écran'),
                    small: true,
                    onPressed: () => setState(() => _locked = true),
                  ),
                  _PlayerIconButton(
                    icon: Icons.more_vert_rounded,
                    tooltip: tr('Plus'),
                    small: true,
                    active: page._sleeping,
                    onPressed: () => unawaited(_showMore()),
                  ),
                ],
              ],
            ),
          ),
        ),
      ),
    );
  }

  Widget _buildBottomBar() {
    return Positioned(
      left: 0,
      right: 0,
      bottom: 0,
      child: Container(
        decoration: BoxDecoration(
          gradient: LinearGradient(
            begin: Alignment.bottomCenter,
            end: Alignment.topCenter,
            colors: [
              Colors.black.withValues(alpha: 0.92),
              Colors.black.withValues(alpha: 0.55),
              Colors.transparent,
            ],
          ),
        ),
        padding: EdgeInsets.only(top: _inHand ? 28 : 44),
        child: SafeArea(
          top: false,
          child: Padding(
            padding: _inHand
                ? const EdgeInsets.fromLTRB(12, 0, 12, 4)
                : const EdgeInsets.fromLTRB(16, 0, 16, 10),
            child: Column(
              mainAxisSize: MainAxisSize.min,
              children: [
                _buildNextEpisodeBar(),
                _buildSeekBar(),
                const SizedBox(height: 2),
                LayoutBuilder(
                  builder: (context, constraints) =>
                      _buildControlsRow(constraints.maxWidth),
                ),
              ],
            ),
          ),
        ),
      ),
    );
  }

  Widget _buildMini() {
    final page = widget.playerPage;
    // On a phone the system draws its own buttons over the picture.
    if (!page._supportsMiniWindow) return const SizedBox.expand();
    return DragToResizeArea(resizeEdgeSize: 10, child: _buildMiniWindow(page));
  }

  Widget _buildMiniWindow(_PlayerPageState page) {
    return MouseRegion(
      onHover: (_) => _bump(),
      child: GestureDetector(
        behavior: HitTestBehavior.opaque,
        onTap: _toggleVisible,
        onPanStart: (_) => unawaited(windowManager.startDragging()),
        onDoubleTap: () => unawaited(page._setMini(false)),
        child: Stack(
          fit: StackFit.expand,
          children: [
            Positioned(
              left: 6,
              top: 6,
              child: Icon(
                Icons.drag_indicator_rounded,
                size: 16,
                color: Colors.white.withValues(alpha: 0.55),
              ),
            ),
            Positioned.fill(child: _buildWaiting()),
            if (_visible)
              Positioned(
                left: 0,
                right: 0,
                bottom: 0,
                child: Container(
                  decoration: BoxDecoration(
                    gradient: LinearGradient(
                      begin: Alignment.bottomCenter,
                      end: Alignment.topCenter,
                      colors: [
                        Colors.black.withValues(alpha: 0.9),
                        Colors.black.withValues(alpha: 0.45),
                        Colors.transparent,
                      ],
                    ),
                  ),
                  padding: const EdgeInsets.fromLTRB(8, 28, 8, 6),
                  child: Column(
                    mainAxisSize: MainAxisSize.min,
                    children: [
                      _buildSeekBar(),
                      Row(
                        children: [
                          Expanded(
                            child: Align(
                              alignment: Alignment.centerLeft,
                              child: _buildCacheChip(),
                            ),
                          ),
                          _buildTransport(compact: true),
                          const SizedBox(width: 4),
                          _PlayerIconButton(
                            icon: Icons.open_in_full_rounded,
                            tooltip: tr('Agrandir'),
                            size: 18,
                            onPressed: () => unawaited(page._setMini(false)),
                          ),
                        ],
                      ),
                    ],
                  ),
                ),
              )
            else
              Positioned(
                right: 6,
                top: 6,
                child: _PlayerIconButton(
                  icon: Icons.open_in_full_rounded,
                  tooltip: tr('Agrandir'),
                  size: 16,
                  onPressed: () => unawaited(page._setMini(false)),
                ),
              ),
          ],
        ),
      ),
    );
  }

  @override
  Widget build(BuildContext context) {
    final Widget content = widget.mini
        ? _buildMini()
        : MouseRegion(
            onHover: (_) => _bump(),
            cursor: _isFullscreen && !_visible
                ? SystemMouseCursors.none
                : SystemMouseCursors.basic,
            child: Stack(
              fit: StackFit.expand,
              children: [
                if (widget.playerPage._supportsMiniWindow)
                  GestureDetector(
                    behavior: HitTestBehavior.opaque,
                    onTap: _togglePlay,
                    onDoubleTap: () => unawaited(_toggleFullscreen()),
                    child: const SizedBox.expand(),
                  )
                else if (_locked)
                  GestureDetector(
                    behavior: HitTestBehavior.opaque,
                    onTap: _toggleVisible,
                    child: const SizedBox.expand(),
                  )
                else
                  LayoutBuilder(
                    builder: (context, constraints) => GestureDetector(
                      behavior: HitTestBehavior.opaque,
                      onTap: _toggleVisible,
                      onDoubleTapDown: (details) =>
                          _onTouchDoubleTap(details, constraints.maxWidth),
                      // Needed for the position given by onDoubleTapDown.
                      onDoubleTap: () {},
                      onPanStart: (details) =>
                          _onDragStart(details, constraints.biggest),
                      onPanUpdate: (details) =>
                          _onDragUpdate(details, constraints.biggest),
                      onPanEnd: (_) => _onDragEnd(),
                      onPanCancel: _onDragEnd,
                      onLongPressStart: (_) => _onHoldStart(),
                      onLongPressEnd: (_) => _onHoldEnd(),
                      onLongPressCancel: _onHoldEnd,
                      child: const SizedBox.expand(),
                    ),
                  ),
                _buildWaiting(),
                if (_onPhone)
                  _Fading(
                    visible: _visible && !_locked && !widget.playerPage._trying,
                    // The buttons leave their place to the time aimed at.
                    builder: () => ValueListenableBuilder<Duration?>(
                      valueListenable: _dragPositionNotifier,
                      builder: (context, target, child) => Visibility(
                        visible: target == null || _drag != _Drag.seek,
                        child: child!,
                      ),
                      child: _buildCenterTransport(),
                    ),
                  ),
                _Fading(
                  visible: _visible && !_locked,
                  builder: () => Stack(
                    fit: StackFit.expand,
                    children: [_buildTopBar(), _buildBottomBar()],
                  ),
                ),
                if (_locked) _buildLock() else _buildSkipButton(),
                if (_notice != null)
                  Positioned(
                    left: 16,
                    right: 16,
                    // Under the title, below the notch of a phone.
                    top:
                        MediaQuery.paddingOf(context).top + (_inHand ? 58 : 84),
                    child: IgnorePointer(
                      child: Center(
                        child: Container(
                          padding: const EdgeInsets.symmetric(
                            horizontal: 14,
                            vertical: 10,
                          ),
                          decoration: BoxDecoration(
                            color: Colors.black.withValues(alpha: 0.82),
                            borderRadius: BorderRadius.circular(14),
                            border: Border.all(
                              color: Colors.white.withValues(alpha: 0.16),
                            ),
                          ),
                          child: Row(
                            mainAxisSize: MainAxisSize.min,
                            children: [
                              Icon(
                                Icons.info_outline_rounded,
                                size: 16,
                                color: Look.accent,
                              ),
                              const SizedBox(width: 8),
                              Flexible(
                                child: Text(
                                  _notice!,
                                  maxLines: 2,
                                  overflow: TextOverflow.ellipsis,
                                  style: const TextStyle(
                                    fontFamily: 'Inter',
                                    fontSize: 12,
                                    fontWeight: FontWeight.w500,
                                    color: Colors.white,
                                  ),
                                ),
                              ),
                            ],
                          ),
                        ),
                      ),
                    ),
                  ),
              ],
            ),
          );
    // media_kit_video pushes its fullscreen route with Flutter's legacy
    // Material. The app uses the standalone material_ui package, whose
    // Material is a distinct class, so give the overlay its own ancestor.
    return Material(
      type: MaterialType.transparency,
      // On desktop every key goes through `_handleKeyEvent`. A slider or a
      // button that keeps the focus after a click would also react to it: the
      // volume keys moved the seek bar, space pressed the last button.
      child: ExcludeFocus(
        excluding: widget.playerPage._supportsMiniWindow,
        child: Stack(
          fit: StackFit.expand,
          children: [
            if (isTv)
              Focus(
                focusNode: _remote,
                autofocus: true,
                onKeyEvent: _onRemoteKey,
                child: content,
              )
            else
              content,
            IgnorePointer(
              child: ValueListenableBuilder<_Flash?>(
                valueListenable: _flash,
                builder: (context, flash, _) => flash == null
                    ? const SizedBox.shrink()
                    : _FlashIndicator(flash: flash, compact: widget.mini),
              ),
            ),
          ],
        ),
      ),
    );
  }
}

/// A ring that fills while the video gathers, and a word when it lasts.
class _WaitingRing extends StatefulWidget {
  const _WaitingRing({
    required this.shown,
    required this.compact,
    required this.ring,
    required this.share,
    required this.label,
    required this.patience,
  });

  final bool shown;
  final bool compact;
  final bool ring;

  /// Percentage of what is needed to go on.
  final Stream<double> share;
  final String Function() label;
  final Duration patience;

  @override
  State<_WaitingRing> createState() => _WaitingRingState();
}

class _WaitingRingState extends State<_WaitingRing> {
  /// Shorter than this, nobody needs to be told.
  static const _blink = Duration(milliseconds: 350);

  Timer? _timer;
  DateTime? _since;

  @override
  void initState() {
    super.initState();
    _follow();
  }

  @override
  void didUpdateWidget(_WaitingRing old) {
    super.didUpdateWidget(old);
    _follow();
  }

  void _follow() {
    if (!widget.shown) {
      _timer?.cancel();
      _timer = null;
      _since = null;
      return;
    }
    if (_since != null) return;
    _since = DateTime.now();
    _timer = Timer.periodic(const Duration(milliseconds: 350), (_) {
      if (mounted) setState(() {});
    });
  }

  @override
  void dispose() {
    _timer?.cancel();
    super.dispose();
  }

  @override
  Widget build(BuildContext context) {
    final since = _since;
    final waited = since == null
        ? Duration.zero
        : DateTime.now().difference(since);
    final ready = since != null && waited >= _blink;
    final label = ready && waited >= widget.patience ? widget.label() : '';
    final size = widget.compact ? 34.0 : 58.0;
    return AnimatedOpacity(
      opacity: ready ? 1 : 0,
      duration: MediaQuery.disableAnimationsOf(context)
          ? Duration.zero
          : const Duration(milliseconds: 180),
      child: !ready
          ? const SizedBox.expand()
          : Center(
              child: Column(
                mainAxisSize: MainAxisSize.min,
                children: [
                  if (widget.ring)
                    StreamBuilder<double>(
                      stream: widget.share,
                      builder: (context, now) => _ring(size, now.data),
                    )
                  else
                    // Below the button that turns.
                    SizedBox(height: size * 2.4),
                  if (label.isNotEmpty && !widget.compact) ...[
                    const SizedBox(height: 14),
                    Container(
                      margin: const EdgeInsets.symmetric(horizontal: 24),
                      padding: const EdgeInsets.symmetric(
                        horizontal: 14,
                        vertical: 8,
                      ),
                      decoration: BoxDecoration(
                        color: Colors.black.withValues(alpha: 0.72),
                        borderRadius: BorderRadius.circular(18),
                      ),
                      child: Text(
                        label,
                        textAlign: TextAlign.center,
                        style: const TextStyle(
                          fontFamily: 'Inter',
                          fontSize: 13,
                          fontWeight: FontWeight.w600,
                          color: Colors.white,
                        ),
                      ),
                    ),
                  ],
                ],
              ),
            ),
    );
  }

  Widget _ring(double size, double? percent) {
    final share = percent == null || percent <= 0 || percent >= 100
        ? null
        : percent / 100;
    return Container(
      width: size,
      height: size,
      padding: EdgeInsets.all(size * 0.12),
      decoration: BoxDecoration(
        color: Colors.black.withValues(alpha: 0.6),
        shape: BoxShape.circle,
      ),
      child: Stack(
        fit: StackFit.expand,
        children: [
          CircularProgressIndicator(
            strokeWidth: widget.compact ? 2.4 : 3.4,
            color: Look.accent,
            backgroundColor: Colors.white24,
            value: share,
          ),
          if (share != null && !widget.compact)
            Center(
              child: Text(
                '${percent!.round()}',
                style: const TextStyle(
                  fontFamily: 'Inter',
                  fontSize: 13,
                  fontWeight: FontWeight.w700,
                  color: Colors.white,
                ),
              ),
            ),
        ],
      ),
    );
  }
}

/// Comes and goes softly. Once gone, nothing of it is left to draw.
class _Fading extends StatelessWidget {
  const _Fading({required this.visible, required this.builder});

  final bool visible;
  final Widget Function() builder;

  @override
  Widget build(BuildContext context) => AnimatedSwitcher(
    // On a television the focus leaves with the buttons, at once.
    duration: isTv || MediaQuery.disableAnimationsOf(context)
        ? Duration.zero
        : const Duration(milliseconds: 170),
    layoutBuilder: (current, previous) => Stack(
      fit: StackFit.expand,
      children: [
        // On its way out, it no longer answers.
        for (final child in previous) IgnorePointer(child: child),
        ?current,
      ],
    ),
    child: visible ? builder() : const SizedBox.shrink(),
  );
}

/// The bar with the intro, the summary and the credits in another colour.
class _PartsTrack extends RoundedRectSliderTrackShape {
  const _PartsTrack(this.parts);

  /// From 0 to 1 of the video.
  final List<(double, double)> parts;

  @override
  void paint(
    PaintingContext context,
    Offset offset, {
    required RenderBox parentBox,
    required SliderThemeData sliderTheme,
    required Animation<double> enableAnimation,
    required TextDirection textDirection,
    required Offset thumbCenter,
    Offset? secondaryOffset,
    bool isDiscrete = false,
    bool isEnabled = false,
    double additionalActiveTrackHeight = 2,
  }) {
    super.paint(
      context,
      offset,
      parentBox: parentBox,
      sliderTheme: sliderTheme,
      enableAnimation: enableAnimation,
      textDirection: textDirection,
      thumbCenter: thumbCenter,
      secondaryOffset: secondaryOffset,
      isDiscrete: isDiscrete,
      isEnabled: isEnabled,
      additionalActiveTrackHeight: additionalActiveTrackHeight,
    );
    final bar = getPreferredRect(
      parentBox: parentBox,
      offset: offset,
      sliderTheme: sliderTheme,
      isEnabled: isEnabled,
      isDiscrete: isDiscrete,
    );
    final paint = Paint()..color = AppColors.brandCyan;
    for (final (from, to) in parts) {
      if (to <= from) continue;
      context.canvas.drawRRect(
        RRect.fromLTRBR(
          bar.left + bar.width * from,
          bar.top,
          bar.left + bar.width * to,
          bar.bottom,
          Radius.circular(bar.height / 2),
        ),
        paint,
      );
    }
  }
}

enum _FlashKind { seek, volume, brightness, scrub, speed, play }

/// What the finger is changing. `waiting`: the current level is being read.
enum _Drag { waiting, seek, brightness, volume }

class _Flash {
  const _Flash(this.kind, this.value, {this.label = ''});

  final _FlashKind kind;

  /// Signed seconds, percentage, or speed; 1 when it plays, 0 when it stops.
  final int value;

  /// Time reached by a sideways drag.
  final String label;
}

/// "10 s" on the side of the jump, or the volume level at the top.
class _FlashIndicator extends StatelessWidget {
  const _FlashIndicator({required this.flash, required this.compact});

  final _Flash flash;
  final bool compact;

  @override
  Widget build(BuildContext context) {
    final value = flash.value;
    final textStyle = TextStyle(
      fontFamily: 'Inter',
      fontSize: compact ? 12 : 16,
      fontWeight: FontWeight.w700,
      color: Colors.white,
    );
    if (flash.kind == _FlashKind.play) {
      final side = compact ? 54.0 : 88.0;
      return Center(
        child: TweenAnimationBuilder(
          key: ValueKey(value),
          tween: Tween(begin: 0.0, end: 1.0),
          duration: const Duration(milliseconds: 520),
          curve: Curves.easeOut,
          builder: (context, step, child) => Opacity(
            opacity: 1 - step * 0.9,
            child: Transform.scale(
              scale: MediaQuery.disableAnimationsOf(context)
                  ? 1
                  : 0.8 + step * 0.35,
              child: child,
            ),
          ),
          child: Container(
            width: side,
            height: side,
            decoration: BoxDecoration(
              color: Colors.black.withValues(alpha: 0.6),
              shape: BoxShape.circle,
            ),
            child: Icon(
              value == 1 ? Icons.play_arrow_rounded : Icons.pause_rounded,
              color: Colors.white,
              size: side * 0.56,
            ),
          ),
        ),
      );
    }
    if (flash.kind == _FlashKind.scrub || flash.kind == _FlashKind.speed) {
      final scrub = flash.kind == _FlashKind.scrub;
      return Align(
        alignment: Alignment(0, scrub ? -0.1 : -0.75),
        child: Container(
          padding: const EdgeInsets.symmetric(horizontal: 18, vertical: 11),
          decoration: BoxDecoration(
            color: Colors.black.withValues(alpha: 0.66),
            borderRadius: BorderRadius.circular(22),
          ),
          child: Row(
            mainAxisSize: MainAxisSize.min,
            children: [
              Icon(
                value < 0
                    ? Icons.fast_rewind_rounded
                    : Icons.fast_forward_rounded,
                color: Look.accent,
                size: 22,
              ),
              const SizedBox(width: 10),
              Text(
                scrub
                    ? '${flash.label}  (${value < 0 ? '−' : '+'}${value.abs()} s)'
                    : '$value×',
                style: textStyle,
              ),
            ],
          ),
        ),
      );
    }
    if (flash.kind == _FlashKind.volume ||
        flash.kind == _FlashKind.brightness) {
      return Align(
        alignment: const Alignment(0, -0.75),
        child: Container(
          padding: const EdgeInsets.symmetric(horizontal: 16, vertical: 11),
          decoration: BoxDecoration(
            color: Colors.black.withValues(alpha: 0.66),
            borderRadius: BorderRadius.circular(22),
          ),
          child: Row(
            mainAxisSize: MainAxisSize.min,
            children: [
              Icon(
                flash.kind == _FlashKind.brightness
                    ? Icons.brightness_6_rounded
                    : value <= 0
                    ? Icons.volume_off_rounded
                    : value < 50
                    ? Icons.volume_down_rounded
                    : Icons.volume_up_rounded,
                color: Colors.white,
                size: 22,
              ),
              const SizedBox(width: 12),
              SizedBox(
                width: compact ? 70 : 130,
                child: LinearProgressIndicator(
                  value:
                      (value /
                              (flash.kind == _FlashKind.volume && value > 100
                                  ? loudest
                                  : 100))
                          .clamp(0.0, 1.0),
                  minHeight: 4,
                  borderRadius: BorderRadius.circular(2),
                  color: Look.accent,
                  backgroundColor: Colors.white24,
                ),
              ),
              const SizedBox(width: 12),
              Text('$value %', style: textStyle),
            ],
          ),
        ),
      );
    }
    final forward = value > 0;
    final size = compact ? 64.0 : 112.0;
    return Align(
      alignment: Alignment(forward ? 0.68 : -0.68, 0),
      child: Container(
        width: size,
        height: size,
        decoration: BoxDecoration(
          color: Colors.black.withValues(alpha: 0.55),
          shape: BoxShape.circle,
        ),
        child: Column(
          mainAxisAlignment: MainAxisAlignment.center,
          children: [
            Icon(
              forward ? Icons.fast_forward_rounded : Icons.fast_rewind_rounded,
              color: Colors.white,
              size: compact ? 24 : 40,
            ),
            const SizedBox(height: 2),
            Text('${forward ? '+' : '−'}${value.abs()} s', style: textStyle),
          ],
        ),
      ),
    );
  }
}

class _PlayerIconButton extends StatelessWidget {
  const _PlayerIconButton({
    required this.icon,
    required this.tooltip,
    this.onPressed,
    this.active = false,
    this.size = 22,
    this.small = false,
  });

  final IconData icon;
  final String tooltip;
  final VoidCallback? onPressed;
  final bool active;
  final double size;

  /// On a phone: still wide enough for a thumb, without the extra margin.
  final bool small;

  @override
  Widget build(BuildContext context) {
    final foreground = active ? Look.accent : Colors.white;
    return IconButton(
      tooltip: tooltip,
      onPressed: onPressed,
      icon: Icon(icon, size: size),
      style:
          IconButton.styleFrom(
            foregroundColor: foreground,
            disabledForegroundColor: Colors.white30,
            minimumSize: small ? const Size(42, 42) : const Size(46, 46),
            tapTargetSize: small ? MaterialTapTargetSize.shrinkWrap : null,
            padding: EdgeInsets.zero,
            shape: const CircleBorder(),
          ).copyWith(
            backgroundColor: WidgetStateProperty.resolveWith((states) {
              if (states.contains(WidgetState.hovered) ||
                  states.contains(WidgetState.focused) ||
                  states.contains(WidgetState.pressed)) {
                return Colors.white.withValues(alpha: 0.16);
              }
              if (active) return Look.accent.withValues(alpha: 0.18);
              return Colors.transparent;
            }),
          ),
    );
  }
}

class _PlayPauseButton extends StatelessWidget {
  const _PlayPauseButton({
    required this.playing,
    required this.onPressed,
    this.compact = false,
  });

  final bool playing;
  final VoidCallback onPressed;
  final bool compact;

  @override
  Widget build(BuildContext context) {
    final dimension = compact ? 42.0 : 60.0;
    return IconButton(
      tooltip: playing ? tr('Pause (Espace)') : tr('Lecture (Espace)'),
      onPressed: onPressed,
      icon: Icon(
        playing ? Icons.pause_rounded : Icons.play_arrow_rounded,
        size: compact ? 26 : 34,
      ),
      style: IconButton.styleFrom(
        backgroundColor: Look.accent,
        foregroundColor: Colors.black,
        minimumSize: Size(dimension, dimension),
        padding: EdgeInsets.zero,
        shape: const CircleBorder(),
      ),
    );
  }
}
