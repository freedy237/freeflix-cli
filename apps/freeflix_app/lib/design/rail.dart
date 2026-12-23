import 'dart:async';

import 'package:material_ui/material_ui.dart';

import '../core/i18n.dart';
import '../core/preload.dart';
import '../core/ratings.dart';
import '../src/rust/api/media.dart';
import 'poster.dart';
import 'tokens.dart';

/// A poster and its title. Every poster has the same size, whatever the
/// length of the title.
class PosterCard extends StatefulWidget {
  const PosterCard({
    super.key,
    required this.image,
    required this.title,
    required this.onTap,
    this.subtitle = '',
    this.icon = Icons.movie_rounded,
    this.progress = 0,
    this.watched = false,
    this.rating = '',
    this.card,
    this.onTitle,
  });

  /// Room for one line of title and one of subtitle.
  static double textHeight(BuildContext context) =>
      MediaQuery.textScalerOf(context).scale(46);

  final String image;
  final String title;
  final String subtitle;
  final IconData icon;
  final VoidCallback onTap;

  /// What the name opens, when it is not what the picture does.
  final VoidCallback? onTitle;

  /// From 0 to 1; 0 shows nothing.
  final double progress;
  final bool watched;

  /// "7.4"; looked up for [card] when it is given instead.
  final String rating;
  final MediaCard? card;

  @override
  State<PosterCard> createState() => _PosterCardState();
}

class _PosterCardState extends State<PosterCard> {
  bool _active = false;
  Timer? _rest;

  @override
  void dispose() {
    _rest?.cancel();
    super.dispose();
  }

  void _hover(bool active) {
    setState(() => _active = active);
    _rest?.cancel();
    final card = widget.card;
    if (active && card != null) {
      _rest = Timer(
        const Duration(milliseconds: 280),
        () => Preload.page(card),
      );
    }
  }

  @override
  Widget build(BuildContext context) {
    final textTheme = Theme.of(context).textTheme;
    final still = MediaQuery.disableAnimationsOf(context);
    final onTitle = widget.onTitle;
    final name = Column(
      crossAxisAlignment: CrossAxisAlignment.start,
      children: [
        Text(
          widget.title,
          maxLines: 1,
          overflow: TextOverflow.ellipsis,
          style: textTheme.titleSmall,
        ),
        if (widget.subtitle.isNotEmpty)
          Text(
            widget.subtitle,
            maxLines: 1,
            overflow: TextOverflow.ellipsis,
            style: textTheme.labelMedium,
          ),
      ],
    );
    final picture = Semantics(
      button: true,
      label: onTitle == null ? widget.title : tr('Lire {0}', [widget.title]),
      excludeSemantics: true,
      child: InkWell(
        onTap: widget.onTap,
        onHover: _hover,
        onFocusChange: (active) => setState(() => _active = active),
        splashFactory: NoSplash.splashFactory,
        overlayColor: const WidgetStatePropertyAll(Colors.transparent),
        child: Column(
          crossAxisAlignment: CrossAxisAlignment.start,
          children: [
            AspectRatio(
              aspectRatio: 2 / 3,
              child: AnimatedScale(
                scale: _active && !still ? 1.035 : 1,
                duration: const Duration(milliseconds: 140),
                curve: Curves.easeOut,
                child: DecoratedBox(
                  position: DecorationPosition.foreground,
                  decoration: BoxDecoration(
                    borderRadius: BorderRadius.circular(10),
                    border: Border.all(
                      width: 2,
                      color: _active ? AppColors.accent : Colors.transparent,
                    ),
                  ),
                  child: ClipRRect(
                    borderRadius: BorderRadius.circular(10),
                    child: Stack(
                      fit: StackFit.expand,
                      children: [
                        PosterImage(image: widget.image, icon: widget.icon),
                        if (widget.card != null)
                          CardRatingBadge(card: widget.card!)
                        else if (widget.rating.isNotEmpty)
                          RatingBadge(widget.rating),
                        if (widget.watched)
                          const Positioned(
                            right: 8,
                            top: 8,
                            child: Icon(
                              Icons.check_circle_rounded,
                              color: AppColors.success,
                              size: 20,
                            ),
                          ),
                        if (widget.progress > 0)
                          Positioned(
                            left: 0,
                            right: 0,
                            bottom: 0,
                            child: LinearProgressIndicator(
                              value: widget.progress,
                              minHeight: 4,
                              color: AppColors.accent,
                              backgroundColor: Colors.black54,
                            ),
                          ),
                      ],
                    ),
                  ),
                ),
              ),
            ),
            if (onTitle == null) ...[const SizedBox(height: 8), name],
          ],
        ),
      ),
    );
    if (onTitle == null) return picture;
    return Column(
      crossAxisAlignment: CrossAxisAlignment.start,
      children: [
        picture,
        Tooltip(
          message: tr('Voir la fiche'),
          child: InkWell(
            onTap: onTitle,
            borderRadius: BorderRadius.circular(6),
            child: Padding(
              padding: const EdgeInsets.only(top: 8),
              child: SizedBox(width: double.infinity, child: name),
            ),
          ),
        ),
      ],
    );
  }
}

/// The rating in the corner of a poster.
class RatingBadge extends StatelessWidget {
  const RatingBadge(this.rating, {super.key});

  final String rating;

  @override
  Widget build(BuildContext context) => Align(
    alignment: Alignment.topLeft,
    child: Container(
      margin: const EdgeInsets.all(6),
      padding: const EdgeInsets.fromLTRB(5, 3, 7, 3),
      decoration: BoxDecoration(
        color: const Color(0xD90B0B0F),
        borderRadius: BorderRadius.circular(6),
      ),
      child: Row(
        mainAxisSize: MainAxisSize.min,
        children: [
          const Icon(Icons.star_rounded, size: 14, color: AppColors.accent),
          const SizedBox(width: 3),
          Text(
            rating,
            style: const TextStyle(
              fontSize: 11.5,
              height: 1.1,
              fontWeight: FontWeight.w700,
              color: AppColors.text,
            ),
          ),
        ],
      ),
    ),
  );
}

class CardRatingBadge extends StatelessWidget {
  const CardRatingBadge({super.key, required this.card});

  final MediaCard card;

  @override
  Widget build(BuildContext context) => ListenableBuilder(
    listenable: Ratings.instance,
    builder: (context, _) {
      final rating = Ratings.instance.of(card);
      return rating.isEmpty ? const SizedBox() : RatingBadge(rating);
    },
  );
}

/// A row that runs from one edge of the window to the other. With a mouse,
/// arrows appear on the side where there is more to see.
class Rail extends StatefulWidget {
  const Rail({
    super.key,
    required this.title,
    required this.itemCount,
    required this.itemBuilder,
    required this.gutter,
    this.onMore,
    this.itemWidth,
    this.height,
  });

  final String title;
  final int itemCount;
  final IndexedWidgetBuilder itemBuilder;

  /// Margin of the page, kept by the first item and by the title.
  final double gutter;
  final VoidCallback? onMore;

  /// Those of a poster when absent.
  final double? itemWidth;
  final double? height;

  /// Posters are larger on a larger window.
  static double posterWidth(BuildContext context) {
    final width = MediaQuery.sizeOf(context).width;
    return width < 600 ? 118 : (width / 8.2).clamp(140, 196);
  }

  @override
  State<Rail> createState() => _RailState();
}

class _RailState extends State<Rail> {
  static const _gap = 12.0;
  final _scroll = ScrollController();
  bool _hovered = false;

  @override
  void dispose() {
    _scroll.dispose();
    super.dispose();
  }

  void _move(int direction) {
    final position = _scroll.position;
    final target =
        (position.pixels + direction * position.viewportDimension * 0.8).clamp(
          0.0,
          position.maxScrollExtent,
        );
    if (MediaQuery.disableAnimationsOf(context)) {
      _scroll.jumpTo(target);
    } else {
      _scroll.animateTo(
        target,
        duration: const Duration(milliseconds: 380),
        curve: Curves.easeOutCubic,
      );
    }
  }

  @override
  Widget build(BuildContext context) {
    final width = widget.itemWidth ?? Rail.posterWidth(context);
    final height =
        widget.height ?? width * 1.5 + PosterCard.textHeight(context);
    return Padding(
      padding: const EdgeInsets.only(bottom: 30),
      child: Column(
        crossAxisAlignment: CrossAxisAlignment.start,
        children: [
          Padding(
            padding: EdgeInsets.symmetric(horizontal: widget.gutter),
            child: SizedBox(
              height: 40,
              child: Row(
                children: [
                  Expanded(
                    child: Text(
                      widget.title,
                      maxLines: 1,
                      overflow: TextOverflow.ellipsis,
                      style: Theme.of(context).textTheme.titleLarge,
                    ),
                  ),
                  if (widget.onMore != null)
                    TextButton(
                      onPressed: widget.onMore,
                      child: Text(tr('Voir tout')),
                    ),
                ],
              ),
            ),
          ),
          const SizedBox(height: 6),
          MouseRegion(
            onEnter: (_) => setState(() => _hovered = true),
            onExit: (_) => setState(() => _hovered = false),
            child: SizedBox(
              height: height,
              child: Stack(
                children: [
                  ListView.builder(
                    controller: _scroll,
                    scrollDirection: Axis.horizontal,
                    // The next posters are ready before they are seen.
                    scrollCacheExtent: ScrollCacheExtent.pixels(
                      (width + _gap) * 4,
                    ),
                    // A hovered poster grows over the edge of the row.
                    clipBehavior: Clip.none,
                    padding: EdgeInsets.only(
                      left: widget.gutter,
                      right: widget.gutter - _gap,
                    ),
                    itemExtent: width + _gap,
                    itemCount: widget.itemCount,
                    itemBuilder: (context, index) => Padding(
                      padding: const EdgeInsets.only(right: _gap),
                      child: widget.itemBuilder(context, index),
                    ),
                  ),
                  if (_hovered)
                    ListenableBuilder(
                      listenable: _scroll,
                      builder: (context, _) {
                        if (!_scroll.hasClients ||
                            !_scroll.position.hasContentDimensions) {
                          return const SizedBox();
                        }
                        final position = _scroll.position;
                        return Stack(
                          children: [
                            if (position.pixels > 1)
                              _arrow(-1, Icons.chevron_left_rounded),
                            if (position.pixels < position.maxScrollExtent - 1)
                              _arrow(1, Icons.chevron_right_rounded),
                          ],
                        );
                      },
                    ),
                ],
              ),
            ),
          ),
        ],
      ),
    );
  }

  Widget _arrow(int direction, IconData icon) => Positioned(
    left: direction < 0 ? 6 : null,
    right: direction > 0 ? 6 : null,
    top: 0,
    // Centred on the pictures, not on the titles.
    bottom: widget.height == null ? PosterCard.textHeight(context) : 0,
    child: Center(
      child: IconButton(
        tooltip: direction < 0 ? tr('Précédent') : tr('Suivant'),
        onPressed: () => _move(direction),
        style: IconButton.styleFrom(
          backgroundColor: const Color(0xE60B0B0F),
          foregroundColor: AppColors.text,
          fixedSize: const Size(46, 46),
        ),
        icon: Icon(icon, size: 30),
      ),
    ),
  );
}
