import 'dart:async';
import 'dart:io';

import 'package:flutter/foundation.dart';
import 'package:flutter/services.dart';

import '../../src/rust/api/controls.dart';
import '../i18n.dart';
import 'browser.dart';
import 'chromecast.dart';
import 'dlna.dart';
import 'relay.dart';
import 'screen.dart';

const _platform = MethodChannel('app.freeflix/platform');

/// Android hides the answers of the televisions, and lets the Wi-Fi sleep,
/// unless it is asked not to.
Future<void> holdCastNetwork({required bool hold}) async {
  if (!Platform.isAndroid) return;
  try {
    await _platform.invokeMethod<void>('castNetwork', hold);
  } catch (_) {
    // It may still work.
  }
}

/// Copy the whole screen, with the tool of the system.
Future<bool> openScreenSharing() async {
  if (!Platform.isAndroid) return false;
  try {
    return await _platform.invokeMethod<bool>('castScreen') ?? false;
  } catch (_) {
    return false;
  }
}

/// One video, on one television, from the first order to the last.
class CastSession {
  CastSession._(this.name, this.relay, this.screen);

  final String name;
  final CastRelay relay;
  final CastScreen screen;

  ValueListenable<CastStatus> get status => screen.status;

  /// What to type in the browser of the television, when that is the way.
  String? get address => switch (screen) {
    final BrowserScreen browser => browser.address,
    _ => null,
  };

  /// [device] is null for the browser of a television.
  static Future<CastSession> open(CastDevice? device) async {
    await holdCastNetwork(hold: true);
    final relay = CastRelay(
      decrypt: (data, key, iv) => openPiece(data: data, key: key, iv: iv),
    );
    final CastScreen screen = device == null
        ? BrowserScreen(relay, invitation: tr('Appuie sur OK pour lancer'))
        : device.dlna == null
        ? Chromecast(device, relay)
        : DlnaScreen(device, relay);
    try {
      await relay.open();
      final session = CastSession._(
        device?.name ?? tr('Navigateur de la télé'),
        relay,
        screen,
      );
      await screen.connect();
      return session;
    } catch (_) {
      try {
        // It may have opened a line already, and would go on asking.
        await screen.close();
      } catch (_) {
        // Nothing was open.
      }
      await relay.close();
      await holdCastNetwork(hold: false);
      rethrow;
    }
  }

  Future<void> close() async {
    try {
      await screen.close();
    } catch (_) {
      // The television is gone.
    }
    await relay.close();
    await holdCastNetwork(hold: false);
  }
}

/// A sentence for what went wrong.
String castError(Object error) => switch (error) {
  CastRefusal(reason: CastReason.separateSound) => tr(
    'Cette télé ne sait pas lire ce film directement. Essaie « Navigateur de la télé », ou un autre lecteur.',
  ),
  CastRefusal(reason: CastReason.format) => tr(
    'Cette télé ne sait pas lire cette vidéo. Essaie une autre qualité, un autre lecteur ou « Navigateur de la télé ».',
  ),
  _ => tr(
    'La télé ne répond pas. Vérifie qu’elle est allumée et sur le même Wi-Fi.',
  ),
};
