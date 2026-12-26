import 'dart:async';

import 'package:material_ui/material_ui.dart';

import '../../core/i18n.dart';
import '../../core/live_players.dart';
import '../../design/tokens.dart';
import '../../src/rust/api/media.dart';

/// The players that answer, one button each, as they are found.
class LivePlayerList extends StatefulWidget {
  const LivePlayerList({
    required this.source,
    required this.players,
    required this.onPick,
    super.key,
  });

  final String source;
  final List<PlayOption> players;
  final ValueChanged<PlayOption>? onPick;

  @override
  State<LivePlayerList> createState() => _LivePlayerListState();
}

class _LivePlayerListState extends State<LivePlayerList> {
  late LivePlayers _live;

  @override
  void initState() {
    super.initState();
    _open();
  }

  @override
  void didUpdateWidget(LivePlayerList old) {
    super.didUpdateWidget(old);
    String all(LivePlayerList list) =>
        [for (final player in list.players) playerKey(list.source, player)]
            .join('\n');
    if (all(old) == all(widget)) return;
    _live.dispose();
    _open();
  }

  void _open() {
    _live = LivePlayers(widget.source, widget.players);
    unawaited(_live.start());
  }

  @override
  void dispose() {
    _live.dispose();
    super.dispose();
  }

  @override
  Widget build(BuildContext context) {
    final muted = Theme.of(context).textTheme.bodyMedium
        ?.copyWith(color: AppColors.muted);
    return ListenableBuilder(
      listenable: _live,
      builder: (context, _) {
        final working = _live.working;
        final onPick = widget.onPick;
        return Column(
          crossAxisAlignment: CrossAxisAlignment.start,
          mainAxisSize: MainAxisSize.min,
          children: [
            if (working.isNotEmpty)
              Wrap(
                spacing: 10,
                runSpacing: 10,
                children: [
                  for (final player in working)
                    OutlinedButton.icon(
                      key: ValueKey(playerKey(widget.source, player)),
                      onPressed: onPick == null ? null : () => onPick(player),
                      icon: const Icon(Icons.play_arrow_rounded, size: 18),
                      label: Text(
                        player.language.isEmpty
                            ? player.name
                            : '${player.name} · ${player.language}',
                      ),
                    ),
                ],
              ),
            if (_live.checking)
              Padding(
                padding: EdgeInsets.only(top: working.isEmpty ? 0 : 12),
                child: Row(
                  mainAxisSize: MainAxisSize.min,
                  children: [
                    const SizedBox.square(
                      dimension: 16,
                      child: CircularProgressIndicator(strokeWidth: 2),
                    ),
                    const SizedBox(width: 10),
                    Flexible(
                      child: Text(
                        tr('Vérification des lecteurs…'),
                        style: muted,
                      ),
                    ),
                  ],
                ),
              )
            else if (working.isEmpty) ...[
              Text(tr('Aucun lecteur ne répond pour le moment.'), style: muted),
              const SizedBox(height: 10),
              OutlinedButton.icon(
                onPressed: _live.retry,
                icon: const Icon(Icons.refresh_rounded, size: 18),
                label: Text(tr('Réessayer')),
              ),
            ],
          ],
        );
      },
    );
  }
}
