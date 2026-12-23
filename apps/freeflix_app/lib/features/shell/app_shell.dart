import 'package:material_ui/material_ui.dart';
import 'package:go_router/go_router.dart';

import '../../core/device.dart';
import '../../core/i18n.dart';
import '../../core/releases.dart';
import '../../core/updates.dart';
import '../../design/brand_mark.dart';
import '../../design/tokens.dart';

class _Destination {
  const _Destination(this.label, this.icon);

  final String label;
  final IconData icon;
}

const _destinations = [
  _Destination('Accueil', Icons.home_rounded),
  _Destination('Recherche', Icons.search_rounded),
  _Destination('Programme', Icons.calendar_month_rounded),
  _Destination('Ma liste', Icons.bookmark_rounded),
  _Destination('Téléchargements', Icons.download_rounded),
  _Destination('Réglages', Icons.tune_rounded),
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
        Text(
          'FreeFlix',
          style: TextStyle(
            fontFamily: 'Fraunces',
            fontSize: compact ? 22 : 26,
            fontWeight: FontWeight.w700,
            color: AppColors.text,
            height: 1,
          ),
        ),
      ],
    );
  }
}

class _DesktopShell extends StatelessWidget {
  const _DesktopShell({
    required this.selectedIndex,
    required this.onSelected,
    required this.child,
  });

  final int selectedIndex;
  final ValueChanged<int> onSelected;
  final Widget child;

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
              child: Column(
                children: [
                  const Padding(
                    padding: EdgeInsets.fromLTRB(0, 24, 0, 28),
                    child: BrandMark(size: 38),
                  ),
                  for (final (index, destination) in _destinations.indexed) ...[
                    // The settings stay apart, at the bottom.
                    if (index == _destinations.length - 1) const Spacer(),
                    _MenuItem(
                      destination: destination,
                      selected: index == selectedIndex,
                      onTap: () => onSelected(index),
                    ),
                  ],
                  const SizedBox(height: 14),
                ],
              ),
            ),
          ),
          Expanded(child: child),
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
  });

  final _Destination destination;
  final bool selected;
  final VoidCallback onTap;

  @override
  Widget build(BuildContext context) => Semantics(
    button: true,
    selected: selected,
    child: InkWell(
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

class _MobileShell extends StatelessWidget {
  const _MobileShell({
    required this.selectedIndex,
    required this.onSelected,
    required this.child,
  });

  final int selectedIndex;
  final ValueChanged<int> onSelected;
  final Widget child;

  @override
  Widget build(BuildContext context) {
    // Five places at most at the bottom of a phone: the settings, seldom
    // opened, are at the top.
    final settings = _destinations.length - 1;
    final inSettings = selectedIndex == settings;
    return Scaffold(
      appBar: AppBar(
        actions: [
          IconButton(
            tooltip: tr('Réglages'),
            isSelected: inSettings,
            color: inSettings ? AppColors.accent : AppColors.muted,
            onPressed: () => onSelected(settings),
            icon: const _MenuIcon(Icons.tune_rounded),
          ),
          const SizedBox(width: 8),
        ],
        title: const _Brand(compact: true),
        centerTitle: false,
        backgroundColor: AppColors.bg,
      ),
      body: child,
      bottomNavigationBar: NavigationBarTheme(
        data: inSettings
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
          selectedIndex: inSettings ? 0 : selectedIndex,
          indicatorColor: inSettings ? Colors.transparent : null,
          labelBehavior: NavigationDestinationLabelBehavior.alwaysShow,
          onDestinationSelected: onSelected,
          destinations: [
            for (final destination in _destinations.take(settings))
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
    );
  }
}
