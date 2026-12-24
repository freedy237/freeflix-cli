import 'package:material_ui/material_ui.dart';

import '../core/device.dart';
import '../core/i18n.dart';
import '../design/focus_ring.dart';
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
  }

  @override
  void dispose() {
    interfaceLanguage.removeListener(_translate);
    super.dispose();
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
