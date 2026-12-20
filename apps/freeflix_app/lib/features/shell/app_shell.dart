import 'package:material_ui/material_ui.dart';
import 'package:go_router/go_router.dart';

import '../../design/brand_mark.dart';
import '../../design/tokens.dart';

class _Destination {
  const _Destination(this.label, this.icon, this.route);

  final String label;
  final IconData icon;
  final String route;
}

const _destinations = [
  _Destination('Accueil', Icons.home_rounded, '/'),
  _Destination('Recherche', Icons.search_rounded, '/search'),
  _Destination('Ma liste', Icons.bookmark_rounded, '/library'),
  _Destination('Téléch.', Icons.download_rounded, '/downloads'),
  _Destination('Réglages', Icons.tune_rounded, '/settings'),
];

class AppShell extends StatelessWidget {
  const AppShell({super.key, required this.location, required this.child});

  final String location;
  final Widget child;

  int get _selectedIndex {
    // Statistics is reached from "Ma liste"; keep that destination highlighted
    // instead of showing Accueil while the page is open.
    if (location == '/stats' || location.startsWith('/stats/')) {
      final libraryIndex = _destinations.indexWhere(
        (destination) => destination.route == '/library',
      );
      if (libraryIndex >= 0) return libraryIndex;
    }
    if (location == '/notifications' ||
        location.startsWith('/notifications/')) {
      final settingsIndex = _destinations.indexWhere(
        (destination) => destination.route == '/settings',
      );
      if (settingsIndex >= 0) return settingsIndex;
    }
    for (var index = 0; index < _destinations.length; index++) {
      final route = _destinations[index].route;
      if (route == '/') {
        if (location == '/') return index;
      } else if (location == route || location.startsWith('$route/')) {
        return index;
      }
    }
    return 0;
  }

  @override
  Widget build(BuildContext context) {
    return LayoutBuilder(
      builder: (context, constraints) {
        if (constraints.maxWidth >= 980) {
          return _DesktopShell(
            location: location,
            selectedIndex: _selectedIndex,
            child: child,
          );
        }
        return _MobileShell(selectedIndex: _selectedIndex, child: child);
      },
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
    required this.location,
    required this.selectedIndex,
    required this.child,
  });

  final String location;
  final int selectedIndex;
  final Widget child;

  @override
  Widget build(BuildContext context) {
    return Scaffold(
      body: Row(
        children: [
          Container(
            width: 252,
            color: AppColors.surface,
            child: Column(
              crossAxisAlignment: CrossAxisAlignment.stretch,
              children: [
                Padding(
                  padding: const EdgeInsets.fromLTRB(24, 28, 20, 8),
                  child: _Brand(),
                ),
                Padding(
                  padding: const EdgeInsets.fromLTRB(26, 4, 24, 24),
                  child: Text(
                    'Le cinéma, sans abonnement.',
                    style: Theme.of(context).textTheme.labelMedium
                        ?.copyWith(height: 1.5),
                  ),
                ),
                Expanded(
                  child: NavigationRail(
                    selectedIndex: selectedIndex,
                    extended: true,
                    minExtendedWidth: 252,
                    labelType: NavigationRailLabelType.none,
                    onDestinationSelected: (index) {
                      context.go(_destinations[index].route);
                    },
                    destinations: [
                      for (final destination in _destinations)
                        NavigationRailDestination(
                          icon: Icon(destination.icon),
                          selectedIcon: Icon(destination.icon),
                          label: Text(destination.label),
                        ),
                    ],
                  ),
                ),
                Padding(
                  padding: const EdgeInsets.fromLTRB(24, 16, 24, 24),
                  child: Row(
                    children: [
                      const Icon(
                        Icons.terminal_rounded,
                        color: AppColors.muted,
                        size: 15,
                      ),
                      const SizedBox(width: 8),
                      Expanded(
                        child: Text(
                          'TUI FreeFlix CLI conservé',
                          style: Theme.of(context).textTheme.labelMedium,
                        ),
                      ),
                    ],
                  ),
                ),
              ],
            ),
          ),
          const VerticalDivider(width: 1),
          Expanded(child: child),
        ],
      ),
    );
  }
}

class _MobileShell extends StatelessWidget {
  const _MobileShell({required this.selectedIndex, required this.child});

  final int selectedIndex;
  final Widget child;

  @override
  Widget build(BuildContext context) {
    return Scaffold(
      appBar: AppBar(
        title: const _Brand(compact: true),
        centerTitle: false,
        backgroundColor: AppColors.bg,
      ),
      body: child,
      bottomNavigationBar: NavigationBar(
        selectedIndex: selectedIndex,
        labelBehavior: NavigationDestinationLabelBehavior.alwaysShow,
        onDestinationSelected: (index) {
          context.go(_destinations[index].route);
        },
        destinations: [
          for (final destination in _destinations)
            NavigationDestination(
              icon: Icon(destination.icon),
              selectedIcon: Icon(destination.icon),
              label: destination.label,
            ),
        ],
      ),
    );
  }
}
