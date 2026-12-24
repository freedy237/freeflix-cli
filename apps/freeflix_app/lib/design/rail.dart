import 'dart:async';

import 'package:flutter/services.dart';
import 'package:material_ui/material_ui.dart';

import '../core/device.dart';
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
    this.onMenu,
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

  /// What can be done with it, on a button and by holding the picture.
  final VoidCallback? onMenu;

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
  DateTime _tapped = DateTime(0);

  /// A double click opens the page once.
  void _tap() {
    final now = DateTime.now();
    if (now.difference(_tapped).inMilliseconds.abs() < 700) return;
    _tapped = now;
    widget.onTap();
  }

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

  void _focus(bool active) {
    setState(() => _active = active);
    if (!active) {
      _pressed = false;
      return;
    }
    if (!isTv) return;
    // In the middle: what comes next is seen on every side.
    unawaited(
      Scrollable.ensureVisible(
        context,
        alignment: 0.5,
        duration: const Duration(milliseconds: 180),
        curve: Curves.easeOut,
      ),
    );
  }

  bool _pressed = false;

  /// On a remote, OK opens and holding it shows the menu.
  KeyEventResult _onKey(FocusNode node, KeyEvent event) {
    final menu = widget.onMenu;
    if (!isTv || menu == null) return KeyEventResult.ignored;
    final key = event.logicalKey;
    if (key == LogicalKeyboardKey.contextMenu) {
      if (event is KeyDownEvent) menu();
      return KeyEventResult.handled;
    }
    if (key != LogicalKeyboardKey.select && key != LogicalKeyboardKey.enter) {
      return KeyEventResult.ignored;
    }
    if (event is KeyDownEvent) {
      _pressed = true;
    } else if (_pressed) {
      _pressed = false;
      event is KeyRepeatEvent ? menu() : _tap();
    }
    return KeyEventResult.handled;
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
    final button = Semantics(
      button: true,
      label: onTitle == null ? widget.title : tr('Lire {0}', [widget.title]),
      excludeSemantics: true,
      child: InkWell(
        onTap: _tap,
        onLongPress: widget.onMenu,
        onHover: _hover,
        onFocusChange: _focus,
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
                          Positioned(
                            // The other corner holds the menu.
                            right: widget.onMenu == null ? 8 : null,
                            left: widget.onMenu == null ? null : 8,
                            top: 8,
                            child: const Icon(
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
    final onMenu = widget.onMenu;
    final picture = Focus(
      canRequestFocus: false,
      skipTraversal: true,
      onKeyEvent: _onKey,
      child: button,
    );
    if (onTitle == null && onMenu == null) return picture;
    final under = onTitle == null
        ? const SizedBox()
        : Tooltip(
            message: tr('Voir la fiche'),
            child: InkWell(
              onTap: onTitle,
              // One stop for each poster with a remote.
              canRequestFocus: !isTv,
              borderRadius: BorderRadius.circular(6),
              child: Padding(
                padding: const EdgeInsets.only(top: 8),
                child: SizedBox(width: double.infinity, child: name),
              ),
            ),
          );
    return Column(
      crossAxisAlignment: CrossAxisAlignment.start,
      children: [
        if (onMenu == null)
          picture
        else
          Stack(
            children: [
              picture,
              Positioned(
                right: 2,
                top: 2,
                child: ExcludeFocus(
                  excluding: isTv,
                  child: IconButton(
                    tooltip: tr('Options'),
                    onPressed: onMenu,
                    iconSize: 18,
                    visualDensity: VisualDensity.compact,
                    style: IconButton.styleFrom(
                      backgroundColor: const Color(0xB30B0B0F),
                      foregroundColor: AppColors.text,
                    ),
                    icon: const Icon(Icons.more_vert_rounded),
                  ),
                ),
              ),
            ],
          ),
        under,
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

class CardRatingBadge extends StatefulWidget {
  const CardRatingBadge({super.key, required this.card});

  final MediaCard card;

  @override
  State<CardRatingBadge> createState() => _CardRatingBadgeState();
}

class _CardRatingBadgeState extends State<CardRatingBadge> {
  late String _rating = Ratings.instance.of(widget.card);

  @override
  void initState() {
    super.initState();
    Ratings.instance.addListener(_look);
  }

  @override
  void didUpdateWidget(CardRatingBadge oldWidget) {
    super.didUpdateWidget(oldWidget);
    _rating = Ratings.instance.of(widget.card);
  }

  @override
  void dispose() {
    Ratings.instance.removeListener(_look);
    super.dispose();
  }

  /// Answers come for every poster at once: only this one matters here.
  void _look() {
    final rating = Ratings.instance.of(widget.card);
    if (rating != _rating) setState(() => _rating = rating);
  }

  @override
  Widget build(BuildContext context) =>
      _rating.isEmpty ? const SizedBox() : RatingBadge(_rating);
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
                      right: widget.gutter > _gap ? widget.gutter - _gap : 0,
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
