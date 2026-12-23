import 'dart:async';
import 'dart:io';

import 'package:flutter/foundation.dart';
import 'package:flutter/services.dart';
import 'package:flutter/widgets.dart';

import 'prefs.dart';

/// On mobile data, where every megabyte counts. Always false on a computer,
/// which cannot tell.
final meteredNetwork = ValueNotifier<bool>(false);

Timer? _timer;

/// Follow the connection of the phone.
void watchNetwork() {
  if (!Platform.isAndroid || _timer != null) return;
  Future<void> look() async {
    try {
      const channel = MethodChannel('app.freeflix/platform');
      meteredNetwork.value =
          await channel.invokeMethod<bool>('metered') ?? false;
    } catch (_) {
      // Unknown: as if it were free.
    }
  }

  unawaited(look());
  _timer = Timer.periodic(const Duration(seconds: 12), (_) {
    // Downloads that wait for the Wi-Fi need to know, even in the background.
    if (prefs.wifiOnly ||
        WidgetsBinding.instance.lifecycleState != AppLifecycleState.paused) {
      look();
    }
  });
}
