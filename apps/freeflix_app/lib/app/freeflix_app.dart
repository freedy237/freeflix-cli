import 'package:material_ui/material_ui.dart';

import 'router.dart';
import 'theme.dart';

class FreeFlixApp extends StatelessWidget {
  const FreeFlixApp({super.key});

  @override
  Widget build(BuildContext context) {
    return MaterialApp.router(
      title: 'FreeFlix',
      debugShowCheckedModeBanner: false,
      theme: buildAppTheme(),
      darkTheme: buildAppTheme(),
      themeMode: ThemeMode.dark,
      routerConfig: appRouter,
    );
  }
}
