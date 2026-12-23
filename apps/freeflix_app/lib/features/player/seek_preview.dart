import 'dart:async';

import 'package:material_ui/material_ui.dart';
import 'package:media_kit/media_kit.dart';
import 'package:media_kit_video/media_kit_video.dart';

/// Small picture of the place aimed at on the bar. Only for a file on the
/// disk: online it would use the connection the video needs.
class SeekPreview extends StatefulWidget {
  const SeekPreview({super.key, required this.path, required this.position});

  final String path;
  final Duration position;

  @override
  State<SeekPreview> createState() => _SeekPreviewState();
}

class _SeekPreviewState extends State<SeekPreview> {
  late final _player = Player(
    configuration: const PlayerConfiguration(bufferSize: 4 * 1024 * 1024),
  );
  late final _controller = VideoController(
    _player,
    configuration: const VideoControllerConfiguration(width: 320, height: 180),
  );
  Timer? _timer;
  bool _ready = false;

  @override
  void initState() {
    super.initState();
    unawaited(_open());
  }

  Future<void> _open() async {
    try {
      final platform = _player.platform;
      if (platform is NativePlayer) {
        // The nearest full picture is enough, and immediate.
        await platform.setProperty('hr-seek', 'no');
        await platform.setProperty('aid', 'no');
      }
      await _player.open(
        Media(widget.path, start: widget.position),
        play: false,
      );
      if (mounted) setState(() => _ready = true);
    } catch (_) {
      // The time under the finger is still shown.
    }
  }

  @override
  void didUpdateWidget(SeekPreview old) {
    super.didUpdateWidget(old);
    if (old.position == widget.position) return;
    _timer ??= Timer(const Duration(milliseconds: 90), () {
      _timer = null;
      if (mounted && _ready) unawaited(_player.seek(widget.position));
    });
  }

  @override
  void dispose() {
    _timer?.cancel();
    unawaited(_player.dispose());
    super.dispose();
  }

  @override
  Widget build(BuildContext context) => ClipRRect(
    borderRadius: BorderRadius.circular(10),
    child: SizedBox(
      width: 192,
      height: 108,
      child: ColoredBox(
        color: Colors.black,
        child: _ready
            ? Video(controller: _controller, controls: NoVideoControls)
            : null,
      ),
    ),
  );
}
