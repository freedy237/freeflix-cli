import 'dart:async';
import 'dart:io';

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

/// Whether the connection works: the host of [address] answers, or else the
/// Internet does. A host that is down is not a lost connection.
Future<bool> isOnline(
  String address, {
  @visibleForTesting Future<void> Function(String host, int port)? reach,
}) async {
  final uri = Uri.tryParse(address);
  final doors = [
    if (uri != null && uri.host.isNotEmpty) (uri.host, uri.port),
    // By number: names need the connection too.
    ('1.1.1.1', 443),
    ('8.8.8.8', 443),
  ];
  Future<void> knock(String host, int port) async {
    final socket = await Socket.connect(
      host,
      port,
      timeout: const Duration(seconds: 4),
    );
    socket.destroy();
  }

  final answered = Completer<bool>();
  var left = doors.length;
  for (final (host, port) in doors) {
    unawaited(
      (reach ?? knock)(host, port)
          .timeout(const Duration(seconds: 5))
          .then<void>(
            (_) {
              if (!answered.isCompleted) answered.complete(true);
            },
            onError: (Object _) {
              if (--left == 0 && !answered.isCompleted) {
                answered.complete(false);
              }
            },
          ),
    );
  }
  return answered.future;
}
