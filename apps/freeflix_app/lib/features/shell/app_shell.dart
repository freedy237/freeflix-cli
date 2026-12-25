import 'package:material_ui/material_ui.dart';
import 'package:go_router/go_router.dart';

import '../../core/device.dart';
import '../../core/i18n.dart';
import '../../core/releases.dart';
import '../../core/updates.dart';
import '../../design/brand_mark.dart';
import '../../design/focus_ring.dart';
import '../../design/tokens.dart';

class _Destination {
  const _Destination(this.label, this.icon, {this.top = false});

  final String label;
  final IconData icon;

  /// On a telephone only five places fit under the thumb: those opened now
  /// and then are at the top.
  final bool top;
}

const _destinations = [
  _Destination('Accueil', Icons.home_rounded),
  _Destination('Recherche', Icons.search_rounded),
  _Destination('Direct', Icons.live_tv_rounded),
  _Destination('Programme', Icons.calendar_month_rounded, top: true),
  _Destination('Ma liste', Icons.bookmark_rounded),
  _Destination('Téléchargements', Icons.download_rounded),
  _Destination('Réglages', Icons.tune_rounded, top: true),
];

class AppShell extends StatelessWidget {
  const AppShell({super.key, required this.shell});

  final StatefulNavigationShell shell;

  /// Back to a page as it was left; its own entry goes to its beginning.
  void _open(int index) =>
      shell.goBranch(index, initialLocation: index == shell.currentIndex);

  @override
  Widget build(BuildContext context) {
    // Back goes to the home page first, and only leaves from there.
    return PopScope(
      canPop: shell.currentIndex == 0,
      onPopInvokedWithResult: (popped, _) {
        if (!popped) shell.goBranch(0);
      },
      child: LayoutBuilder(
        builder: (context, constraints) {
          if (constraints.maxWidth >= 980 || isTv) {
            return _DesktopShell(
              selectedIndex: shell.currentIndex,
              onSelected: _open,
              child: shell,
            );
          }
          return _MobileShell(
            selectedIndex: shell.currentIndex,
            onSelected: _open,
            child: shell,
          );
        },
      ),
    );
  }
}

class _Brand extends StatelessWidget {
  const _Brand({this.compact = false});

  final bool compact;

  @override
  Widget build(BuildContext context) {
    return Row(
      mainAxisSize: MainAxisSize.min,
      children: [
        BrandMark(size: compact ? 30 : 36),
        const SizedBox(width: 10),
        Column(
          mainAxisSize: MainAxisSize.min,
          crossAxisAlignment: CrossAxisAlignment.start,
          children: [
            Text(
              'FreeFlix',
              style: TextStyle(
                fontFamily: 'Fraunces',
                fontSize: compact ? 20 : 24,
                fontWeight: FontWeight.w700,
                color: AppColors.text,
                height: 1,
              ),
            ),
            const SizedBox(height: 2),
            const Text(
              'CLI App',
              style: TextStyle(
                fontSize: 11,
                fontWeight: FontWeight.w600,
                color: AppColors.accent,
                height: 1,
              ),
            ),
          ],
        ),
      ],
    );
  }
}

class _DesktopShell extends StatefulWidget {
  const _DesktopShell({
    required this.selectedIndex,
    required this.onSelected,
    required this.child,
  });

  final int selectedIndex;
  final ValueChanged<int> onSelected;
  final Widget child;

  @override
  State<_DesktopShell> createState() => _DesktopShellState();
}

class _DesktopShellState extends State<_DesktopShell> {
  final _places = [for (final _ in _destinations) FocusNode()];

  @override
  void dispose() {
    for (final place in _places) {
      place.dispose();
    }
    _page.dispose();
    super.dispose();
  }

  final _page = FocusScopeNode(debugLabel: 'page');

  void _toMenu(TraversalDirection direction) {
    if (direction == TraversalDirection.left) {
      _places[widget.selectedIndex].requestFocus();
    }
  }

  /// Back where the remote was on the page, or on its first button.
  void _toPage(TraversalDirection direction) {
    if (direction != TraversalDirection.right) return;
    _page.requestFocus();
    WidgetsBinding.instance
      ..addPostFrameCallback((_) {
        final now = FocusManager.instance.primaryFocus;
        if (mounted && now is FocusScopeNode) now.nextFocus();
      })
      ..ensureVisualUpdate();
  }

  Widget _menu(Widget child) => isTv
      ? FocusScope(
          child: RemoteEdge(onEdge: _toPage, child: child),
        )
      : child;

  @override
  Widget build(BuildContext context) {
    // A narrow menu: the width goes to the pictures.
    return Scaffold(
      body: Row(
        children: [
          SafeArea(
            right: false,
            child: SizedBox(
              width: 104,
              child: _menu(
                Column(
                  children: [
                    const Padding(
                      padding: EdgeInsets.fromLTRB(0, 24, 0, 28),
                      child: BrandMark(size: 38),
                    ),
                    for (final (index, destination)
                        in _destinations.indexed) ...[
                      // The settings stay apart, at the bottom.
                      if (index == _destinations.length - 1) const Spacer(),
                      _MenuItem(
                        destination: destination,
                        focusNode: _places[index],
                        selected: index == widget.selectedIndex,
                        onTap: () => widget.onSelected(index),
                      ),
                    ],
                    const SizedBox(height: 14),
                  ],
                ),
              ),
            ),
          ),
          Expanded(
            child: isTv
                ? FocusScope(
                    node: _page,
                    child: RemoteEdge(
                      onEdge: _toMenu,
                      leftIsOut: true,
                      child: widget.child,
                    ),
                  )
                : widget.child,
          ),
        ],
      ),
    );
  }
}

/// The icon of the list carries the number of new releases.
class _MenuIcon extends StatelessWidget {
  const _MenuIcon(this.icon, {this.size, this.color});

  final IconData icon;
  final double? size;
  final Color? color;

  @override
  Widget build(BuildContext context) {
    final child = Icon(icon, size: size, color: color);
    if (icon == Icons.tune_rounded) {
      return ValueListenableBuilder(
        valueListenable: newVersion,
        builder: (context, update, _) =>
            Badge(isLabelVisible: update != null, child: child),
      );
    }
    if (icon != Icons.bookmark_rounded) return child;
    return ValueListenableBuilder(
      valueListenable: unseenReleases,
      builder: (context, count, _) => Badge.count(
        count: count,
        isLabelVisible: count > 0,
        backgroundColor: AppColors.error,
        textColor: Colors.white,
        child: child,
      ),
    );
  }
}

class _MenuItem extends StatelessWidget {
  const _MenuItem({
    required this.destination,
    required this.selected,
    required this.onTap,
    required this.focusNode,
  });

  final FocusNode focusNode;

  final _Destination destination;
  final bool selected;
  final VoidCallback onTap;

  @override
  Widget build(BuildContext context) => Semantics(
    button: true,
    selected: selected,
    child: InkWell(
      focusNode: focusNode,
      borderRadius: BorderRadius.circular(14),
      // A ripple redraws the whole window for half a second.
      splashFactory: NoSplash.splashFactory,
      highlightColor: Colors.transparent,
      hoverDuration: Duration.zero,
      onTap: onTap,
      child: SizedBox(
        width: 100,
        height: 62,
        child: Column(
          mainAxisAlignment: MainAxisAlignment.center,
          children: [
            _MenuIcon(
              destination.icon,
              size: 24,
              color: selected ? AppColors.accent : AppColors.muted,
            ),
            const SizedBox(height: 5),
            Text(
              tr(destination.label),
              maxLines: 1,
              overflow: TextOverflow.ellipsis,
              style: TextStyle(
                fontSize: 11,
                fontWeight: selected ? FontWeight.w600 : FontWeight.w500,
                color: selected ? AppColors.text : AppColors.muted,
              ),
            ),
          ],
        ),
      ),
    ),
  );
}

class _MobileShell extends StatefulWidget {
  const _MobileShell({
    required this.selectedIndex,
    required this.onSelected,
    required this.child,
  });

  final int selectedIndex;
  final ValueChanged<int> onSelected;
  final Widget child;

  @override
  State<_MobileShell> createState() => _MobileShellState();
}

class _MobileShellState extends State<_MobileShell> {
  /// The home page went under the bar at the top, which must stay readable.
  bool _scrolled = false;

  bool _follow(ScrollNotification notice) {
    if (widget.selectedIndex == 0 && notice.metrics.axis == Axis.vertical) {
      final scrolled = notice.metrics.pixels > 24;
      if (scrolled != _scrolled) setState(() => _scrolled = scrolled);
    }
    return false;
  }

  @override
  Widget build(BuildContext context) {
    final selectedIndex = widget.selectedIndex;
    final onSelected = widget.onSelected;
    // The picture of the home page goes to the edges of the screen.
    final clear = selectedIndex == 0 && !_scrolled;
    final media = MediaQuery.of(context);
    final below = [
      for (final (index, destination) in _destinations.indexed)
        if (!destination.top) index,
    ];
    final above = _destinations[selectedIndex].top;
    return Scaffold(
      extendBody: true,
      extendBodyBehindAppBar: true,
      appBar: AppBar(
        flexibleSpace: AnimatedOpacity(
          duration: const Duration(milliseconds: 180),
          opacity: clear ? 0.75 : 1,
          child: DecoratedBox(
            decoration: BoxDecoration(
              gradient: LinearGradient(
                begin: Alignment.topCenter,
                end: Alignment.bottomCenter,
                colors: clear
                    ? const [AppColors.bg, Color(0x000B0B0F)]
                    : const [AppColors.bg, Color(0xF20B0B0F)],
              ),
            ),
            child: const SizedBox.expand(),
          ),
        ),
        actions: [
          for (final (index, destination) in _destinations.indexed)
            if (destination.top)
              IconButton(
                tooltip: tr(destination.label),
                isSelected: index == selectedIndex,
                color: index == selectedIndex
                    ? AppColors.accent
                    : clear
                    ? AppColors.text
                    : AppColors.muted,
                onPressed: () => onSelected(index),
                icon: _MenuIcon(destination.icon),
              ),
          const SizedBox(width: 8),
        ],
        title: const _Brand(compact: true),
        centerTitle: false,
        backgroundColor: Colors.transparent,
      ),
      body: NotificationListener<ScrollNotification>(
        onNotification: _follow,
        child: widget.child,
      ),
      bottomNavigationBar: MediaQuery(
        // The line of the iPhone needs less room than it asks for.
        data: media.copyWith(
          padding: media.padding.copyWith(
            top: 0,
            bottom: media.padding.bottom.clamp(0, 20),
          ),
        ),
        child: NavigationBarTheme(
          data: above
              ? const NavigationBarThemeData(
                  iconTheme: WidgetStatePropertyAll(
                    IconThemeData(color: AppColors.muted),
                  ),
                  labelTextStyle: WidgetStatePropertyAll(
                    TextStyle(fontSize: 11, color: AppColors.muted),
                  ),
                )
              : NavigationBarTheme.of(context),
          child: NavigationBar(
            animationDuration: const Duration(milliseconds: 150),
            height: 62,
            backgroundColor: const Color(0xF0101016),
            elevation: 0,
            selectedIndex: above ? 0 : below.indexOf(selectedIndex),
            indicatorColor: above ? Colors.transparent : null,
            labelBehavior: NavigationDestinationLabelBehavior.alwaysShow,
            onDestinationSelected: (place) => onSelected(below[place]),
            destinations: [
              for (final destination in _destinations.where((one) => !one.top))
                NavigationDestination(
                  icon: _MenuIcon(destination.icon),
                  selectedIcon: _MenuIcon(destination.icon),
                  label: destination.icon == Icons.download_rounded
                      ? tr('Hors ligne')
                      : tr(destination.label),
                ),
            ],
          ),
        ),
      ),
    );
  }
}
