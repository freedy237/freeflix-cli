import 'package:material_ui/material_ui.dart';

import '../core/device.dart';
import '../core/i18n.dart';
import '../core/prefs.dart';
import '../design/focus_ring.dart';
import '../design/tokens.dart';
import '../features/welcome/welcome_page.dart';
import 'router.dart';
import 'theme.dart';

class FreeFlixApp extends StatefulWidget {
  const FreeFlixApp({super.key});

  @override
  State<FreeFlixApp> createState() => _FreeFlixAppState();
}

class _FreeFlixAppState extends State<FreeFlixApp> {
  @override
  void initState() {
    super.initState();
    interfaceLanguage.addListener(_translate);
    _paint();
    _posters = prefs.posters;
    prefs.addListener(_look);
  }

  @override
  void dispose() {
    interfaceLanguage.removeListener(_translate);
    prefs.removeListener(_look);
    super.dispose();
  }

  late double _posters;

  bool _paint() => Look.paint(accent: prefs.accent, black: prefs.black);

  /// The colours and the size of the posters are read while building too.
  void _look() {
    if (!_paint() && _posters == prefs.posters) return;
    _posters = prefs.posters;
    setState(() {});
    _translate();
  }

  /// Texts are read while building: build every widget again, constant ones
  /// included, without losing the state of the pages.
  void _translate() {
    void rebuild(Element element) {
      element.markNeedsBuild();
      element.visitChildren(rebuild);
    }

    (context as Element).visitChildren(rebuild);
  }

  static Widget _framed(Widget child) => isTv ? FocusRing(child: child) : child;

  @override
  Widget build(BuildContext context) {
    return MaterialApp.router(
      title: 'FreeFlix CLI App',
      debugShowCheckedModeBanner: false,
      theme: buildAppTheme(),
      darkTheme: buildAppTheme(),
      themeMode: ThemeMode.dark,
      routerConfig: appRouter,
      builder: (context, child) => _framed(
        ValueListenableBuilder(
          valueListenable: languagesChosen,
          builder: (context, chosen, _) =>
              chosen ? child ?? const SizedBox.shrink() : const WelcomePage(),
        ),
      ),
    );
  }
}
