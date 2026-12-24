import 'package:flutter/foundation.dart';
import 'package:flutter/services.dart';

import 'device.dart';

/// On mobile data, where every megabyte counts. Always false on a computer,
/// which cannot tell.
final meteredNetwork = ValueNotifier<bool>(false);

/// Follow the connection of the phone, which tells when it changes.
Future<void> watchNetwork() async {
  if (!isPhone) return;
  const channel = MethodChannel('app.freeflix/network');
  channel.setMethodCallHandler((call) async {
    if (call.method == 'metered') meteredNetwork.value = call.arguments == true;
  });
  try {
    meteredNetwork.value = await channel.invokeMethod<bool>('watch') ?? false;
  } catch (_) {
    // Unknown: as if it were free.
  }
}
