import 'package:material_ui/material_ui.dart';
import 'package:media_kit/media_kit.dart';

import 'app/freeflix_app.dart';
import 'core/rust_bootstrap.dart';

Future<void> main() async {
  WidgetsFlutterBinding.ensureInitialized();
  try {
    await initRust();
  } catch (error) {
    // The home and the player do not need Rust; the search page reports a
    // bridge failure itself instead of blocking the whole app.
    debugPrint('Rust bridge unavailable: $error');
  }
  MediaKit.ensureInitialized();
  runApp(const FreeFlixApp());
}
