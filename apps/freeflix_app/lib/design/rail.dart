import 'dart:async';

import 'package:flutter/services.dart';
import 'package:material_ui/material_ui.dart';

import '../core/device.dart';
import '../core/i18n.dart';
import '../core/preload.dart';
import '../core/prefs.dart';
import '../core/ratings.dart';
import '../core/shelf.dart';
import '../src/rust/api/media.dart';
import 'poster.dart';
import 'poster_flight.dart';
import 'poster_menu.dart';
import 'tokens.dart';
import 'touches.dart';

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
    this.onPlay,
    this.rank = 0,
    this.typed = '',
    this.tellFresh = true,
    this.kind = '',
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

  /// Play at once, on a button that comes under the mouse.
  final VoidCallback? onPlay;

  /// Place in a list of the most watched, 0 when it has none.
  final int rank;

  /// What was searched, in bold in the title.
  final String typed;

  /// 'movie', 'series'… when there is no [card] to say it.
  final String kind;

  /// Say that it just came out; useless in a row where everything did.
  final bool tellFresh;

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
  bool _hovered = false;
  bool _down = false;

  /// The title does not fit under the picture: the mouse shows all of it.
  bool _cut = false;
  final _flight = Object();
  Timer? _rest;
  DateTime _tapped = DateTime(0);

  /// A double click opens the page once.
  void _tap() {
    final now = DateTime.now();
    if (now.difference(_tapped).inMilliseconds.abs() < 700) return;
    _tapped = now;
    PosterFlight.leave(_flight);
    widget.onTap();
  }

  @override
  void dispose() {
    _rest?.cancel();
    super.dispose();
  }

  /// What a right click, or holding the poster, shows.
  VoidCallback? get _menu {
    final card = widget.card;
    if (widget.onMenu != null || card == null || card.kind == 'live') {
      return widget.onMenu;
    }
    return () => unawaited(showPosterMenu(context, card, _tap));
  }

  bool _tooLong() {
    final width = context.size?.width;
    if (width == null) return false;
    final painter = TextPainter(
      text: TextSpan(
        text: widget.title,
        style: Theme.of(context).textTheme.titleSmall,
      ),
      maxLines: 1,
      textDirection: Directionality.of(context),
      textScaler: MediaQuery.textScalerOf(context),
    )..layout(maxWidth: width);
    final cut = painter.didExceedMaxLines;
    painter.dispose();
    return cut;
  }

  void _hover(bool active) {
    setState(() {
      _active = _hovered = active;
      if (active) _cut = _tooLong();
    });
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
    if (!active) _pressed = false;
  }

  bool _pressed = false;

  /// On a remote, OK opens and holding it shows the menu.
  KeyEventResult _onKey(FocusNode node, KeyEvent event) {
    if (!isTv) return KeyEventResult.ignored;
    final menu = _menu;
    if (menu == null) return KeyEventResult.ignored;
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
    final lines = Column(
      crossAxisAlignment: CrossAxisAlignment.start,
      children: [
        Text.rich(
          highlighted(widget.title, widget.typed),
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
    final name = onTitle != null || !_cut
        ? lines
        : Tooltip(
            message: widget.title,
            waitDuration: const Duration(milliseconds: 350),
            child: lines,
          );
    final button = Semantics(
      button: true,
      label: onTitle == null ? widget.title : tr('Lire {0}', [widget.title]),
      excludeSemantics: true,
      child: InkWell(
        onTap: _tap,
        onLongPress: _menu,
        onSecondaryTap: _menu,
        onHover: _hover,
        onFocusChange: _focus,
        onHighlightChanged: (down) => setState(() => _down = down),
        splashFactory: NoSplash.splashFactory,
        overlayColor: const WidgetStatePropertyAll(Colors.transparent),
        child: Column(
          crossAxisAlignment: CrossAxisAlignment.start,
          children: [
            AspectRatio(
              aspectRatio: 2 / 3,
              child: AnimatedScale(
                scale: still
                    ? 1
                    : _down
                    ? 0.965
                    : _active
                    ? 1.035
                    : 1,
                duration: const Duration(milliseconds: 140),
                curve: Curves.easeOut,
                child: DecoratedBox(
                  // Its own light under the poster that is looked at.
                  decoration: BoxDecoration(
                    borderRadius: BorderRadius.circular(10),
                    boxShadow: [
                      if (_active)
                        BoxShadow(
                          color: Look.accent.withValues(alpha: 0.26),
                          blurRadius: 22,
                          offset: const Offset(0, 6),
                        ),
                    ],
                  ),
                  position: DecorationPosition.background,
                  child: DecoratedBox(
                    position: DecorationPosition.foreground,
                    decoration: BoxDecoration(
                      borderRadius: BorderRadius.circular(10),
                      border: Border.all(
                        width: 2,
                        color: _active ? Look.accent : Colors.transparent,
                      ),
                    ),
                    child: ClipRRect(
                      borderRadius: BorderRadius.circular(10),
                      child: Stack(
                        fit: StackFit.expand,
                        children: [
                          HeroMode(
                            enabled: !still,
                            child: Hero(
                              tag: _flight,
                              flightShuttleBuilder: PosterFlight.shuttle,
                              child: PosterImage(
                                image: widget.image,
                                icon: widget.icon,
                                title: widget.title,
                              ),
                            ),
                          ),
                          if (widget.rank > 0) _Rank(widget.rank),
                          if (widget.card != null || widget.kind.isNotEmpty)
                            _Marks(
                              title: widget.title,
                              kind: widget.card?.kind ?? widget.kind,
                              url: widget.card?.url ?? '',
                              languages: languagesIn(
                                widget.card?.subtitle ?? '',
                              ),
                              fresh: widget.tellFresh && widget.rank == 0,
                              looked: _active,
                            ),
                          if (_hovered && !isTv && widget.onPlay != null)
                            Center(
                              child: IconButton.filled(
                                tooltip: tr('Regarder'),
                                onPressed: widget.onPlay,
                                style: IconButton.styleFrom(
                                  backgroundColor: Look.accent,
                                  foregroundColor: AppColors.bg,
                                  fixedSize: const Size(48, 48),
                                ),
                                icon: const Icon(
                                  Icons.play_arrow_rounded,
                                  size: 28,
                                ),
                              ),
                            ),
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
                                color: Look.accent,
                                backgroundColor: Colors.black54,
                              ),
                            ),
                        ],
                      ),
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
            message: _cut
                ? '${widget.title}\n${tr('Voir la fiche')}'
                : tr('Voir la fiche'),
            child: InkWell(
              onHover: (over) {
                if (over) setState(() => _cut = _tooLong());
              },
              onTap: () {
                PosterFlight.leave(_flight);
                onTitle();
              },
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

/// A large number, like the lists of the most watched.
class _Rank extends StatelessWidget {
  const _Rank(this.rank);

  final int rank;

  @override
  Widget build(BuildContext context) => Align(
    alignment: Alignment.bottomLeft,
    child: Container(
      width: double.infinity,
      padding: const EdgeInsets.fromLTRB(8, 26, 8, 2),
      decoration: const BoxDecoration(
        gradient: LinearGradient(
          begin: Alignment.topCenter,
          end: Alignment.bottomCenter,
          colors: [Color(0x000B0B0F), Color(0xD90B0B0F)],
        ),
      ),
      child: Text(
        '$rank',
        textScaler: TextScaler.noScaling,
        style: const TextStyle(
          fontFamily: 'Fraunces',
          fontSize: 46,
          height: 1,
          fontWeight: FontWeight.w700,
          color: AppColors.text,
        ),
      ),
    ),
  );
}

/// "Anime · VF/VOSTFR" and the like, as short as a corner: "VF · VOSTFR".
String languagesIn(String subtitle) => {
  for (final match in RegExp(r'\b(VOSTFR|VF|VO)\b').allMatches(subtitle))
    match[0]!,
}.join(' · ');

/// In the corners the rating leaves free: the languages, "Nouveau", and what
/// the viewer did with it.
class _Marks extends StatelessWidget {
  const _Marks({
    required this.title,
    required this.kind,
    required this.url,
    required this.languages,
    required this.fresh,
    required this.looked,
  });

  /// Under the mouse: its colours come back.
  final bool looked;
  final String title;
  final String kind;
  final String url;
  final String languages;
  final bool fresh;

  static Widget _label(String text, Color back, Color front) => Container(
    padding: const EdgeInsets.symmetric(horizontal: 6, vertical: 3),
    decoration: BoxDecoration(
      color: back,
      borderRadius: BorderRadius.circular(6),
    ),
    child: Text(
      text,
      textScaler: TextScaler.noScaling,
      style: TextStyle(
        fontSize: 10,
        height: 1.1,
        fontWeight: FontWeight.w800,
        color: front,
      ),
    ),
  );

  @override
  Widget build(BuildContext context) {
    const dark = Color(0xD90B0B0F);
    return ListenableBuilder(
      listenable: shelf,
      builder: (context, _) {
        final kept = shelf.kept(title);
        final seen = kind == 'movie' && shelf.seen(title);
        final marks = Padding(
          padding: const EdgeInsets.all(6),
          child: Stack(
            children: [
              if (languages.isNotEmpty)
                Align(
                  alignment: Alignment.topRight,
                  child: _label(languages, dark, AppColors.text),
                ),
              if (fresh && shelf.fresh(url))
                Align(
                  alignment: Alignment.bottomLeft,
                  child: _label(tr('Nouveau'), Look.accent, AppColors.bg),
                ),
              if (kept || seen)
                Align(
                  alignment: Alignment.bottomRight,
                  child: Container(
                    padding: const EdgeInsets.all(3),
                    decoration: BoxDecoration(
                      color: dark,
                      borderRadius: BorderRadius.circular(6),
                    ),
                    child: Row(
                      mainAxisSize: MainAxisSize.min,
                      children: [
                        if (kept)
                          Icon(
                            Icons.bookmark_rounded,
                            size: 16,
                            color: Look.accent,
                          ),
                        if (seen)
                          const Icon(
                            Icons.check_circle_rounded,
                            size: 16,
                            color: AppColors.success,
                          ),
                      ],
                    ),
                  ),
                ),
            ],
          ),
        );
        if (!seen || looked) return marks;
        // Already seen: it steps back behind the others.
        return ColoredBox(color: const Color(0x8C0B0B0F), child: marks);
      },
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
          Icon(Icons.star_rounded, size: 14, color: Look.accent),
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
    this.count = 0,
    this.note = '',
  });

  final String title;

  /// Said more quietly after the title: how many there are.
  final String note;

  /// Titles behind "Voir tout", 0 not to say.
  final int count;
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
    return prefs.posters * (width < 600 ? 118 : (width / 8.2).clamp(140, 196));
  }

  @override
  State<Rail> createState() => _RailState();
}

class _RailState extends State<Rail> {
  static const _gap = 12.0;
  final _scroll = ScrollController();
  bool _hovered = false;
  bool _overTitle = false;

  /// Enough posters to be far from the first one. Not on a television, where
  /// the arrows would lose their place.
  bool get _returns =>
      widget.itemWidth == null && widget.itemCount > 8 && !isTv;

  @override
  void dispose() {
    _scroll.dispose();
    super.dispose();
  }

  void _move(int direction) {
    final position = _scroll.position;
    _glide(
      (position.pixels + direction * position.viewportDimension * 0.8).clamp(
        0.0,
        position.maxScrollExtent,
      ),
    );
  }

  void _glide(double target) {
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
                    child: Align(
                      alignment: Alignment.centerLeft,
                      child: _title(context),
                    ),
                  ),
                  if (widget.onMore != null)
                    TextButton(
                      onPressed: widget.onMore,
                      child: Text(
                        widget.count == 0
                            ? tr('Voir tout')
                            : '${tr('Voir tout')} (${widget.count})',
                      ),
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
                    itemCount: widget.itemCount + (_returns ? 1 : 0),
                    itemBuilder: (context, index) => Padding(
                      padding: const EdgeInsets.only(right: _gap),
                      child: index == widget.itemCount
                          ? _BackToFirst(onTap: () => _glide(0))
                          : widget.itemBuilder(context, index),
                    ),
                  ),
                  // The row fades where it goes on. Only from one edge of the
                  // window to the other, where the background is plain.
                  if (widget.gutter > 0)
                    for (final side in const [-1, 1])
                      _Fade(scroll: _scroll, side: side, width: widget.gutter),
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

  /// It leads where "Voir tout" does, and says so with an arrow.
  Widget _title(BuildContext context) {
    final style = Theme.of(context).textTheme;
    final more = widget.onMore;
    final words = Text.rich(
      TextSpan(
        text: widget.title,
        children: [
          if (widget.note.isNotEmpty)
            TextSpan(
              text: '   ${widget.note}',
              style: style.titleSmall?.copyWith(color: AppColors.muted),
            ),
        ],
      ),
      maxLines: 1,
      overflow: TextOverflow.ellipsis,
      style: style.titleLarge,
    );
    if (more == null) return words;
    return InkWell(
      // The button at the other end is already a stop for the keys.
      canRequestFocus: false,
      borderRadius: BorderRadius.circular(8),
      splashFactory: NoSplash.splashFactory,
      overlayColor: const WidgetStatePropertyAll(Colors.transparent),
      onHover: (over) => setState(() => _overTitle = over),
      onTap: more,
      child: Row(
        mainAxisSize: MainAxisSize.min,
        children: [
          Flexible(child: words),
          AnimatedSlide(
            offset: Offset(
              _overTitle && !MediaQuery.disableAnimationsOf(context) ? 0.22 : 0,
              0.04,
            ),
            duration: const Duration(milliseconds: 160),
            curve: Curves.easeOut,
            child: Icon(
              Icons.chevron_right_rounded,
              size: 26,
              color: _overTitle ? Look.accent : AppColors.muted,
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

/// After the last poster of a long row.
class _BackToFirst extends StatelessWidget {
  const _BackToFirst({required this.onTap});

  final VoidCallback onTap;

  @override
  Widget build(BuildContext context) => Align(
    alignment: Alignment.topCenter,
    child: AspectRatio(
      aspectRatio: 2 / 3,
      child: Material(
        color: Look.surface,
        shape: RoundedRectangleBorder(
          borderRadius: BorderRadius.circular(10),
          side: const BorderSide(color: AppColors.borderSoft),
        ),
        child: InkWell(
          borderRadius: BorderRadius.circular(10),
          onTap: onTap,
          child: Padding(
            padding: const EdgeInsets.all(10),
            child: Column(
              mainAxisAlignment: MainAxisAlignment.center,
              children: [
                Icon(Icons.first_page_rounded, size: 34, color: Look.accent),
                const SizedBox(height: 10),
                Text(
                  tr('Revenir au début'),
                  textAlign: TextAlign.center,
                  maxLines: 2,
                  overflow: TextOverflow.ellipsis,
                  style: Theme.of(context).textTheme.labelMedium,
                ),
              ],
            ),
          ),
        ),
      ),
    ),
  );
}

/// The end of a row melts into the page while there is more to see.
class _Fade extends StatelessWidget {
  const _Fade({required this.scroll, required this.side, required this.width});

  final ScrollController scroll;
  final int side;
  final double width;

  @override
  Widget build(BuildContext context) => Positioned(
    left: side < 0 ? 0 : null,
    right: side > 0 ? 0 : null,
    // A hovered poster is a little larger than the row.
    top: -8,
    bottom: 0,
    width: width,
    child: IgnorePointer(
      child: ListenableBuilder(
        listenable: scroll,
        builder: (context, child) {
          // Before the first layout, a row is at its beginning.
          final ready =
              scroll.hasClients && scroll.position.hasContentDimensions;
          final more = !ready
              ? side > 0
              : side < 0
              ? scroll.position.pixels > 1
              : scroll.position.pixels < scroll.position.maxScrollExtent - 1;
          return more ? child! : const SizedBox();
        },
        child: DecoratedBox(
          decoration: BoxDecoration(
            gradient: LinearGradient(
              begin: side < 0 ? Alignment.centerRight : Alignment.centerLeft,
              end: side < 0 ? Alignment.centerLeft : Alignment.centerRight,
              colors: [Look.bg.withValues(alpha: 0), Look.bg],
            ),
          ),
        ),
      ),
    ),
  );
}
