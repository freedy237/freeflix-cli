import 'dart:async';
import 'dart:convert';

import 'package:material_ui/material_ui.dart';
import 'package:go_router/go_router.dart';
import 'package:media_kit/media_kit.dart';
import 'package:media_kit_video/media_kit_video.dart';

import '../../design/tokens.dart';
import '../../design/widgets.dart';
import '../../src/rust/api/media.dart';

class PlayerPage extends StatefulWidget {
  const PlayerPage({
    super.key,
    required this.url,
    required this.title,
    this.headersJson = '',
  });

  final String url;
  final String title;
  final String headersJson;

  @override
  State<PlayerPage> createState() => _PlayerPageState();
}

class _PlayerPageState extends State<PlayerPage> {
  late final Player _player;
  late final VideoController _controller;
  StreamSubscription<String>? _errorSub;
  String? _error;
  Map<String, String> _headers = const {};
  List<StreamVariant> _variants = const [];
  String _selectedQuality = 'Auto';
  late String _currentUrl;

  @override
  void initState() {
    super.initState();
    _headers = _parseHeaders(widget.headersJson);
    _currentUrl = widget.url;
    _player = Player();
    _controller = VideoController(_player);
    _errorSub = _player.stream.error.listen((message) {
      if (mounted) setState(() => _error = message);
    });
    _open();
    _loadVariants();
  }

  void _open() {
    setState(() => _error = null);
    _player.open(
      Media(_currentUrl, httpHeaders: _headers.isEmpty ? null : _headers),
    );
  }

  Future<void> _loadVariants() async {
    try {
      final variants = await streamVariants(
        url: widget.url,
        headers: [
          for (final entry in _headers.entries)
            Header(name: entry.key, value: entry.value),
        ],
      );
      if (!mounted) return;
      setState(() => _variants = variants);
    } catch (_) {
      // Native HLS variants are not required for playback; the media_kit
      // adaptive stream remains usable when the manifest cannot be read.
    }
  }

  Future<void> _selectVariant(String value) async {
    StreamVariant? variant;
    for (final item in _variants) {
      if (item.url == value) {
        variant = item;
        break;
      }
    }
    final target = variant?.url ?? widget.url;
    if (target == _currentUrl) {
      setState(() => _selectedQuality = variant?.label ?? 'Auto');
      return;
    }
    final position = _player.state.position;
    final duration = _player.state.duration;
    final wasPlaying = _player.state.playing;
    setState(() {
      _currentUrl = target;
      _selectedQuality = variant?.label ?? 'Auto';
      _error = null;
    });
    await _player.open(
      Media(target, httpHeaders: _headers.isEmpty ? null : _headers),
    );
    if (!wasPlaying) await _player.pause();
    if (position > Duration.zero && duration > Duration.zero) {
      await Future<void>.delayed(const Duration(milliseconds: 250));
      await _player.seek(position);
    }
  }

  @override
  void dispose() {
    _errorSub?.cancel();
    _player.dispose();
    super.dispose();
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

  @override
  Widget build(BuildContext context) {
    final textTheme = Theme.of(context).textTheme;
    return Scaffold(
      backgroundColor: Colors.black,
      body: SafeArea(
        child: Column(
          children: [
            Container(
              height: 64,
              padding: const EdgeInsets.symmetric(horizontal: 16),
              color: Colors.black,
              child: Row(
                children: [
                  IconButton(
                    tooltip: 'Retour',
                    onPressed: () {
                      if (context.canPop()) {
                        context.pop();
                      } else {
                        context.go('/');
                      }
                    },
                    icon: const Icon(Icons.arrow_back_rounded),
                  ),
                  const SizedBox(width: 4),
                  Expanded(
                    child: Text(
                      widget.title,
                      maxLines: 1,
                      overflow: TextOverflow.ellipsis,
                      style: textTheme.titleMedium,
                    ),
                  ),
                  if (_variants.isNotEmpty) ...[
                    PopupMenuButton<String>(
                      tooltip: 'Qualité vidéo',
                      onSelected: _selectVariant,
                      itemBuilder: (context) => [
                        const PopupMenuItem(
                          value: 'auto',
                          child: Text('Auto (adaptatif)'),
                        ),
                        for (final variant in _variants)
                          PopupMenuItem(
                            value: variant.url,
                            child: Text(variant.label),
                          ),
                      ],
                      child: Container(
                        padding: const EdgeInsets.symmetric(
                            horizontal: 10, vertical: 7),
                        decoration: BoxDecoration(
                          color: AppColors.surfaceAlt,
                          borderRadius: BorderRadius.circular(10),
                          border: Border.all(color: AppColors.borderSoft),
                        ),
                        child: Row(
                          mainAxisSize: MainAxisSize.min,
                          children: [
                            const Icon(Icons.high_quality_rounded,
                                color: AppColors.accent, size: 16),
                            const SizedBox(width: 6),
                            Text(
                              _selectedQuality,
                              style: const TextStyle(
                                fontFamily: 'Inter',
                                fontSize: 11,
                                color: AppColors.text,
                                fontWeight: FontWeight.w600,
                              ),
                            ),
                          ],
                        ),
                      ),
                    ),
                    const SizedBox(width: 8),
                  ],
                  const InfoPill(label: 'media_kit'),
                ],
              ),
            ),
            Expanded(
              child: _error != null
                  ? Center(
                      child: Padding(
                        padding: const EdgeInsets.all(24),
                        child: Column(
                          mainAxisSize: MainAxisSize.min,
                          children: [
                            const Icon(Icons.error_outline_rounded,
                                color: AppColors.error, size: 44),
                            const SizedBox(height: 14),
                            Text('Lecture impossible',
                                style: textTheme.titleLarge),
                            const SizedBox(height: 8),
                            ConstrainedBox(
                              constraints: const BoxConstraints(maxWidth: 640),
                              child: Text(
                                _error!,
                                textAlign: TextAlign.center,
                                style: textTheme.bodyMedium
                                    ?.copyWith(color: AppColors.muted),
                              ),
                            ),
                            const SizedBox(height: 18),
                            FilledButton.icon(
                              onPressed: _open,
                              icon: const Icon(Icons.refresh_rounded, size: 18),
                              label: const Text('Réessayer'),
                            ),
                          ],
                        ),
                      ),
                    )
                  : Video(
                      controller: _controller,
                      controls: AdaptiveVideoControls,
                    ),
            ),
            Container(
              color: Colors.black,
              padding: const EdgeInsets.fromLTRB(18, 10, 18, 14),
              child: Row(
                children: [
                  const Icon(Icons.hd_rounded,
                      color: AppColors.muted, size: 16),
                  const SizedBox(width: 8),
                  Expanded(
                    child: Text(
                      'Lecteur intégré · HLS/MP4 · libmpv',
                      style: textTheme.labelMedium,
                    ),
                  ),
                  Flexible(
                    child: Text(
                      _variants.isEmpty
                          ? widget.url
                          : 'Qualité : $_selectedQuality',
                      maxLines: 1,
                      overflow: TextOverflow.ellipsis,
                      style: textTheme.labelMedium,
                    ),
                  ),
                ],
              ),
            ),
          ],
        ),
      ),
    );
  }
}
