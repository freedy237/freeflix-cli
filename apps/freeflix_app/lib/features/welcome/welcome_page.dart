import 'dart:async';

import 'package:material_ui/material_ui.dart';

import '../../core/error_text.dart';
import '../../core/i18n.dart';
import '../../design/brand_mark.dart';
import '../../design/tokens.dart';
import '../../src/rust/api/media.dart';

/// First launch: language of the app, then language of the videos.
class WelcomePage extends StatefulWidget {
  const WelcomePage({super.key});

  @override
  State<WelcomePage> createState() => _WelcomePageState();
}

class _WelcomePageState extends State<WelcomePage> {
  bool _contentStep = false;
  bool _saving = false;
  String? _error;
  late String _content = contentLanguage.value;

  @override
  void initState() {
    super.initState();
    _prepareHome(_content);
  }

  final Set<String> _prepared = {};

  /// Fetch the catalogue while the user reads: the home page opens full.
  Future<void> _prepareHome(String language) async {
    if (!_prepared.add(language)) return;
    try {
      final feed = await homePart(name: 'catalogue', language: language);
      if (feed.sections.isNotEmpty) {
        await saveHomeFeed(feed: feed, language: language);
      }
    } catch (_) {
      // The home page loads it itself.
    }
  }

  void _pickContent(String code) {
    setState(() => _content = code);
    unawaited(_prepareHome(code));
  }

  Future<void> _finish() async {
    setState(() {
      _saving = true;
      _error = null;
    });
    try {
      await saveLanguages(content: _content);
    } catch (error) {
      if (!mounted) return;
      setState(() {
        _saving = false;
        _error = errorText(error);
      });
    }
  }

  @override
  Widget build(BuildContext context) {
    final textTheme = Theme.of(context).textTheme;
    return Material(
      color: AppColors.bg,
      child: SafeArea(
        child: Center(
          child: SingleChildScrollView(
            padding: const EdgeInsets.all(24),
            child: ConstrainedBox(
              constraints: const BoxConstraints(maxWidth: 520),
              child: Column(
                crossAxisAlignment: CrossAxisAlignment.stretch,
                children: [
                  const Center(child: BrandMark(size: 64)),
                  const SizedBox(height: 22),
                  Text(
                    _contentStep
                        ? tr('Dans quelle langue veux-tu regarder ?')
                        : tr('Bienvenue sur FreeFlix CLI App'),
                    textAlign: TextAlign.center,
                    style: textTheme.headlineMedium,
                  ),
                  const SizedBox(height: 10),
                  Text(
                    _contentStep
                        ? tr(
                            'Quel que soit le titre choisi, la lecture se fait dans cette langue, depuis les meilleures sources.',
                          )
                        : tr(
                            'Deux réglages et c’est parti. Tu pourras les changer à tout moment.',
                          ),
                    textAlign: TextAlign.center,
                    style: textTheme.bodyLarge?.copyWith(
                      color: AppColors.muted,
                    ),
                  ),
                  const SizedBox(height: 28),
                  if (!_contentStep) ...[
                    Text(
                      tr('Langue de l’application'),
                      style: textTheme.titleMedium,
                    ),
                    const SizedBox(height: 12),
                    for (final (code, name) in const [
                      ('fr', 'Français'),
                      ('en', 'English'),
                    ])
                      _Choice(
                        title: name,
                        selected: interfaceLanguage.value == code,
                        onTap: () => setState(() {
                          interfaceLanguage.value = code;
                          _pickContent(code);
                        }),
                      ),
                  ] else
                    for (final (code, name, detail) in [
                      (
                        'fr',
                        'Français',
                        tr('Doublé (VF) ou sous-titré français'),
                      ),
                      (
                        'en',
                        'English',
                        tr('Voix anglaises, animes doublés ou sous-titrés'),
                      ),
                    ])
                      _Choice(
                        title: name,
                        subtitle: detail,
                        selected: _content == code,
                        onTap: () => _pickContent(code),
                      ),
                  if (_error != null) ...[
                    const SizedBox(height: 8),
                    Text(
                      _error!,
                      style: const TextStyle(color: AppColors.error),
                    ),
                  ],
                  const SizedBox(height: 18),
                  Row(
                    children: [
                      if (_contentStep)
                        TextButton(
                          onPressed: _saving
                              ? null
                              : () => setState(() => _contentStep = false),
                          child: Text(tr('Retour')),
                        ),
                      const Spacer(),
                      FilledButton(
                        autofocus: true,
                        onPressed: _saving
                            ? null
                            : _contentStep
                            ? _finish
                            : () => setState(() => _contentStep = true),
                        child: Text(
                          _contentStep
                              ? tr('Commencer à regarder')
                              : tr('Continuer'),
                        ),
                      ),
                    ],
                  ),
                ],
              ),
            ),
          ),
        ),
      ),
    );
  }
}

class _Choice extends StatelessWidget {
  const _Choice({
    required this.title,
    required this.selected,
    required this.onTap,
    this.subtitle = '',
  });

  final String title;
  final String subtitle;
  final bool selected;
  final VoidCallback onTap;

  @override
  Widget build(BuildContext context) {
    final textTheme = Theme.of(context).textTheme;
    return Padding(
      padding: const EdgeInsets.only(bottom: 10),
      child: Material(
        color: selected ? AppColors.surfaceAlt : AppColors.surface,
        shape: RoundedRectangleBorder(
          borderRadius: BorderRadius.circular(16),
          side: BorderSide(
            color: selected ? AppColors.accent : AppColors.borderSoft,
            width: selected ? 1.6 : 1,
          ),
        ),
        clipBehavior: Clip.antiAlias,
        child: InkWell(
          onTap: onTap,
          child: Padding(
            padding: const EdgeInsets.symmetric(horizontal: 20, vertical: 16),
            child: Row(
              children: [
                Expanded(
                  child: Column(
                    crossAxisAlignment: CrossAxisAlignment.start,
                    children: [
                      Text(title, style: textTheme.titleMedium),
                      if (subtitle.isNotEmpty) ...[
                        const SizedBox(height: 4),
                        Text(
                          subtitle,
                          style: textTheme.bodyMedium?.copyWith(
                            color: AppColors.muted,
                          ),
                        ),
                      ],
                    ],
                  ),
                ),
                Icon(
                  selected ? Icons.check_circle_rounded : Icons.circle_outlined,
                  color: selected ? AppColors.accent : AppColors.border,
                ),
              ],
            ),
          ),
        ),
      ),
    );
  }
}
