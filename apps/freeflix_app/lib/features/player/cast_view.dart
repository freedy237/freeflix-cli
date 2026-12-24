import 'dart:async';
import 'dart:io';

import 'package:material_ui/material_ui.dart';

import '../../core/cast/discovery.dart';
import '../../core/cast/screen.dart';
import '../../core/cast/session.dart';
import '../../core/i18n.dart';
import '../../design/poster.dart';
import '../../design/tokens.dart';

/// Where to send the video: a television, or its browser when null.
class CastChoice {
  const CastChoice(this.device);

  final CastDevice? device;
}

Future<CastChoice?> chooseTelevision(BuildContext context) =>
    showModalBottomSheet<CastChoice>(
      context: context,
      backgroundColor: AppColors.surface,
      isScrollControlled: true,
      builder: (_) => const _Televisions(),
    );

class _Televisions extends StatefulWidget {
  const _Televisions();

  @override
  State<_Televisions> createState() => _TelevisionsState();
}

class _TelevisionsState extends State<_Televisions> {
  List<CastDevice> _devices = const [];
  late final CastSearch _search = CastSearch((devices) {
    if (mounted) setState(() => _devices = devices);
  });
  bool _long = false;
  Timer? _timer;

  @override
  void initState() {
    super.initState();
    unawaited(
      holdCastNetwork(hold: true).then((_) {
        if (mounted) unawaited(_search.start());
      }),
    );
    _timer = Timer(const Duration(seconds: 8), () {
      if (mounted) setState(() => _long = true);
    });
  }

  @override
  void dispose() {
    _timer?.cancel();
    _search.stop();
    super.dispose();
  }

  @override
  Widget build(BuildContext context) => SafeArea(
    child: ConstrainedBox(
      constraints: BoxConstraints(
        maxHeight: MediaQuery.sizeOf(context).height * 0.85,
      ),
      child: ListView(
        shrinkWrap: true,
        padding: const EdgeInsets.symmetric(vertical: 10),
        children: [
          Padding(
            padding: const EdgeInsets.fromLTRB(20, 8, 12, 8),
            child: Row(
              children: [
                const Icon(Icons.cast_rounded, color: AppColors.accent),
                const SizedBox(width: 10),
                Expanded(
                  child: Text(
                    tr('Regarder sur la télé'),
                    style: Theme.of(context).textTheme.titleLarge,
                  ),
                ),
                IconButton(
                  tooltip: tr('Fermer'),
                  onPressed: () => Navigator.pop(context),
                  icon: const Icon(Icons.close_rounded),
                ),
              ],
            ),
          ),
          for (final device in _devices)
            ListTile(
              leading: const Icon(Icons.tv_rounded, color: AppColors.accent),
              title: Text(device.name),
              subtitle: device.model.isEmpty || device.model == device.name
                  ? null
                  : Text(device.model),
              onTap: () => Navigator.pop(context, CastChoice(device)),
            ),
          if (_devices.isEmpty)
            ListTile(
              leading: const SizedBox.square(
                dimension: 22,
                child: CircularProgressIndicator(strokeWidth: 2.4),
              ),
              title: Text(tr('Recherche des télés…')),
              subtitle: Text(
                _long
                    ? tr(
                        'Rien pour l’instant. La télé doit être allumée et sur le même Wi-Fi. Sinon, utilise une des solutions ci-dessous.',
                      )
                    : tr('La télé doit être allumée et sur le même Wi-Fi.'),
              ),
            ),
          const Divider(height: 18),
          ListTile(
            leading: const Icon(Icons.language_rounded),
            title: Text(tr('Navigateur de la télé')),
            subtitle: Text(
              tr(
                'Pour toute télé qui a Internet : tu tapes une petite adresse, et la vidéo arrive.',
              ),
            ),
            onTap: () => Navigator.pop(context, const CastChoice(null)),
          ),
          if (Platform.isAndroid)
            ListTile(
              leading: const Icon(Icons.screen_share_rounded),
              title: Text(tr('Copier l’écran du téléphone')),
              subtitle: Text(
                tr(
                  'Pour Kindlink, Miracast et les clés HDMI : ouvre-le d’abord sur la télé, puis choisis-la ici.',
                ),
              ),
              onTap: () async {
                final messenger = ScaffoldMessenger.maybeOf(context);
                Navigator.pop(context);
                if (await openScreenSharing()) return;
                messenger?.showSnackBar(
                  SnackBar(
                    content: Text(
                      tr('Ce téléphone ne propose pas la copie d’écran.'),
                    ),
                  ),
                );
              },
            ),
        ],
      ),
    ),
  );
}

/// The telephone becomes the remote of the television.
class CastRemote extends StatefulWidget {
  const CastRemote({
    super.key,
    required this.session,
    required this.name,
    required this.title,
    required this.subtitle,
    required this.image,
    required this.live,
    required this.onStop,
    required this.onBack,
    this.onNext,
    this.onPrevious,
  });

  /// Null while the television is being reached.
  final CastSession? session;
  final String name;
  final String title;
  final String subtitle;
  final String image;
  final bool live;
  final VoidCallback onStop;
  final VoidCallback onBack;
  final VoidCallback? onNext;
  final VoidCallback? onPrevious;

  @override
  State<CastRemote> createState() => _CastRemoteState();
}

class _CastRemoteState extends State<CastRemote> {
  late final Timer _timer;
  double? _aim;

  @override
  void initState() {
    super.initState();
    // The time goes on between two news of the television.
    _timer = Timer.periodic(const Duration(milliseconds: 500), (_) {
      if (widget.session?.status.value.phase == CastPhase.playing) {
        setState(() {});
      }
    });
  }

  @override
  void dispose() {
    _timer.cancel();
    super.dispose();
  }

  static String _clock(Duration value) {
    String two(int number) => number.toString().padLeft(2, '0');
    final minutes = '${two(value.inMinutes % 60)}:${two(value.inSeconds % 60)}';
    return value.inHours > 0 ? '${value.inHours}:$minutes' : minutes;
  }

  /// An order that the television refuses must not stop the application.
  void _do(Future<void> Function(CastScreen screen) order) {
    final screen = widget.session?.screen;
    if (screen == null) return;
    unawaited(order(screen).catchError((Object _) {}));
  }

  @override
  Widget build(BuildContext context) {
    final session = widget.session;
    if (session == null) return _page(context, const CastStatus());
    return ValueListenableBuilder(
      valueListenable: session.status,
      builder: (context, status, _) => _page(context, status),
    );
  }

  Widget _page(BuildContext context, CastStatus status) {
    final text = Theme.of(context).textTheme;
    final address = widget.session?.address;
    final waiting =
        widget.session == null ||
        status.phase == CastPhase.connecting ||
        status.phase == CastPhase.loading;
    return ColoredBox(
      color: AppColors.bg,
      child: SafeArea(
        child: Stack(
          children: [
            Center(
              child: SingleChildScrollView(
                padding: const EdgeInsets.fromLTRB(24, 56, 24, 24),
                child: ConstrainedBox(
                  constraints: const BoxConstraints(maxWidth: 560),
                  child: Column(
                    mainAxisSize: MainAxisSize.min,
                    children: [
                      if (widget.image.isNotEmpty)
                        ClipRRect(
                          borderRadius: BorderRadius.circular(12),
                          child: SizedBox(
                            width: 110,
                            height: 165,
                            child: PosterImage(
                              image: widget.image,
                              decodeWidth: 330,
                            ),
                          ),
                        )
                      else
                        const Icon(
                          Icons.cast_connected_rounded,
                          size: 64,
                          color: AppColors.accent,
                        ),
                      const SizedBox(height: 16),
                      Text(
                        widget.title,
                        textAlign: TextAlign.center,
                        style: text.titleLarge,
                      ),
                      if (widget.subtitle.isNotEmpty)
                        Text(
                          widget.subtitle,
                          textAlign: TextAlign.center,
                          style: text.bodyMedium?.copyWith(
                            color: AppColors.muted,
                          ),
                        ),
                      const SizedBox(height: 6),
                      Text(
                        waiting
                            ? tr('Connexion à {0}…', [widget.name])
                            : tr('Sur {0}', [widget.name]),
                        textAlign: TextAlign.center,
                        style: text.bodyMedium?.copyWith(
                          color: AppColors.accent,
                        ),
                      ),
                      if (address != null &&
                          status.phase == CastPhase.connecting) ...[
                        const SizedBox(height: 18),
                        Text(
                          tr(
                            'Ouvre le navigateur Internet de la télé et tape cette adresse :',
                          ),
                          textAlign: TextAlign.center,
                        ),
                        const SizedBox(height: 8),
                        SelectableText(
                          address,
                          textAlign: TextAlign.center,
                          style: text.headlineMedium?.copyWith(
                            color: AppColors.accent,
                            fontWeight: FontWeight.w700,
                          ),
                        ),
                      ],
                      const SizedBox(height: 18),
                      if (widget.session != null &&
                          status.phase != CastPhase.connecting)
                        ..._controls(status, waiting)
                      else
                        const CircularProgressIndicator(),
                      const SizedBox(height: 18),
                      OutlinedButton.icon(
                        onPressed: widget.onStop,
                        icon: const Icon(Icons.phone_android_rounded, size: 18),
                        label: Text(tr('Arrêter et reprendre ici')),
                      ),
                    ],
                  ),
                ),
              ),
            ),
            Positioned(
              left: 8,
              top: 8,
              child: IconButton(
                tooltip: tr('Retour'),
                onPressed: widget.onBack,
                icon: const Icon(Icons.arrow_back_rounded),
              ),
            ),
          ],
        ),
      ),
    );
  }

  List<Widget> _controls(CastStatus status, bool waiting) {
    final total = status.duration.inMilliseconds;
    final now = status.now;
    final movable = !widget.live && total > 0;
    final playing = status.phase == CastPhase.playing;
    Widget jump(IconData icon, String tooltip, int seconds) => IconButton(
      tooltip: tooltip,
      iconSize: 34,
      onPressed: movable
          ? () {
              final to = now + Duration(seconds: seconds);
              _do(
                (screen) => screen.seek(
                  to.isNegative
                      ? Duration.zero
                      : to > status.duration
                      ? status.duration
                      : to,
                ),
              );
            }
          : null,
      icon: Icon(icon),
    );
    return [
      if (movable) ...[
        Slider(
          value: (_aim ?? now.inMilliseconds / total).clamp(0.0, 1.0),
          onChanged: (value) => setState(() => _aim = value),
          onChangeEnd: (value) {
            setState(() => _aim = null);
            _do(
              (screen) =>
                  screen.seek(Duration(milliseconds: (value * total).round())),
            );
          },
        ),
        Row(
          mainAxisAlignment: MainAxisAlignment.spaceBetween,
          children: [
            Text(
              _clock(
                _aim == null
                    ? now
                    : Duration(milliseconds: (_aim! * total).round()),
              ),
            ),
            Text(_clock(status.duration)),
          ],
        ),
      ],
      const SizedBox(height: 8),
      Row(
        mainAxisAlignment: MainAxisAlignment.center,
        children: [
          if (widget.onPrevious != null)
            IconButton(
              tooltip: tr('Épisode précédent'),
              iconSize: 30,
              onPressed: widget.onPrevious,
              icon: const Icon(Icons.skip_previous_rounded),
            ),
          if (!widget.live)
            jump(Icons.replay_10_rounded, tr('Reculer de 10 s'), -10),
          const SizedBox(width: 10),
          SizedBox.square(
            dimension: 70,
            child: IconButton.filled(
              tooltip: playing ? tr('Pause') : tr('Lecture'),
              style: IconButton.styleFrom(
                backgroundColor: AppColors.accent,
                foregroundColor: Colors.black,
              ),
              onPressed: waiting
                  ? null
                  : () => _do(
                      (screen) => playing ? screen.pause() : screen.play(),
                    ),
              icon: waiting
                  ? const SizedBox.square(
                      dimension: 26,
                      child: CircularProgressIndicator(
                        strokeWidth: 3,
                        color: AppColors.accent,
                      ),
                    )
                  : Icon(
                      playing ? Icons.pause_rounded : Icons.play_arrow_rounded,
                      size: 38,
                    ),
            ),
          ),
          const SizedBox(width: 10),
          if (!widget.live)
            jump(Icons.forward_10_rounded, tr('Avancer de 10 s'), 10),
          if (widget.onNext != null)
            IconButton(
              tooltip: tr('Épisode suivant'),
              iconSize: 30,
              onPressed: widget.onNext,
              icon: const Icon(Icons.skip_next_rounded),
            ),
        ],
      ),
      if (status.volume != null) ...[
        const SizedBox(height: 10),
        Row(
          children: [
            const Icon(Icons.volume_down_rounded, color: AppColors.muted),
            Expanded(
              child: Slider(
                value: status.volume!.clamp(0.0, 1.0),
                onChanged: (value) => _do((screen) => screen.setVolume(value)),
              ),
            ),
            const Icon(Icons.volume_up_rounded, color: AppColors.muted),
          ],
        ),
      ],
    ];
  }
}
