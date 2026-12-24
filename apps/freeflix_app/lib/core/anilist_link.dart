import 'dart:io';

import 'package:flutter/foundation.dart';
import 'package:flutter/services.dart';

import 'device.dart';

/// Grows each time the app writes on the AniList list of the viewer.
final anilistChanges = ValueNotifier<int>(0);

/// Where AniList lets anyone register a client; it gives the identifier.
const anilistClientPage = 'https://anilist.co/settings/developer';

/// Redirect address to give for that client: a page that shows the token.
const anilistRedirect = 'https://anilist.co/api/v2/oauth/pin';

/// Page that gives a token for [clientId], empty when it is not a number.
String anilistTokenPage(String clientId) {
  final id = int.tryParse(clientId.trim());
  return id == null || id <= 0
      ? ''
      : 'https://anilist.co/api/v2/oauth/authorize'
            '?client_id=$id&response_type=token';
}

/// The token inside whatever was pasted: alone, after "Bearer", or in the
/// address of the page.
String anilistTokenIn(String pasted) {
  final text = pasted.trim();
  final inAddress = RegExp(r'access_token=([^&\s]+)').firstMatch(text);
  if (inAddress != null) return inAddress.group(1)!;
  return text.replaceFirst(RegExp(r'^bearer\s+', caseSensitive: false), '');
}

/// The secret of the client is often pasted in place of the token.
bool looksLikeClientSecret(String token) =>
    RegExp(r'^[A-Za-z0-9]{32,64}$').hasMatch(token);

/// Open [address] in the browser; false when that is not possible.
Future<bool> openInBrowser(String address) async {
  try {
    if (isPhone) {
      const channel = MethodChannel('app.freeflix/platform');
      return await channel.invokeMethod<bool>('openLink', address) ?? false;
    }
    final (command, arguments) = Platform.isWindows
        ? ('rundll32', ['url.dll,FileProtocolHandler', address])
        : (Platform.isMacOS ? 'open' : 'xdg-open', [address]);
    await Process.start(command, arguments, mode: ProcessStartMode.detached);
    return true;
  } catch (_) {
    return false;
  }
}
