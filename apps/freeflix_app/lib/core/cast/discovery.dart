import 'dart:async';
import 'dart:convert';
import 'dart:io';
import 'dart:typed_data';

import 'package:flutter/services.dart';

import 'dlna.dart';
import 'screen.dart';

/// Looks for the televisions of the home network. Each one is added as it
/// answers; the search goes on until [stop].
class CastSearch {
  CastSearch(this.onFound);

  final void Function(List<CastDevice> devices) onFound;
  final _found = <String, CastDevice>{};
  final _described = <String>{};
  final _sockets = <RawDatagramSocket>[];
  final HttpClient _client = HttpClient()
    ..connectionTimeout = const Duration(seconds: 4);
  Timer? _timer;
  bool _stopped = false;

  static final _names = InternetAddress('224.0.0.251');
  static final _search = InternetAddress('239.255.255.250');

  Future<void> start() async {
    for (final address in await _addresses()) {
      if (_stopped) return;
      try {
        final socket = await RawDatagramSocket.bind(address, 0);
        if (_stopped) {
          socket.close();
          return;
        }
        socket.multicastHops = 4;
        // The right network when there are several (Wi-Fi, cable, VPN).
        _through(socket, address);
        socket.listen((event) {
          if (event == RawSocketEvent.read) _read(socket);
        }, onError: (_) {});
        _sockets.add(socket);
      } catch (_) {
        // This network does not allow it.
      }
    }
    _ask();
    unawaited(_knock());
    if (Platform.isIOS) unawaited(_askTheSystem());
    // One question may be lost, and a television takes its time to wake up.
    _timer = Timer.periodic(const Duration(seconds: 3), (_) => _ask());
  }

  void stop() {
    _stopped = true;
    if (Platform.isIOS) {
      _system.setMethodCallHandler(null);
      unawaited(_system.invokeMethod<void>('stop').catchError((_) {}));
    }
    _timer?.cancel();
    for (final socket in _sockets) {
      socket.close();
    }
    _client.close(force: true);
  }

  static Future<List<InternetAddress>> _addresses() async {
    try {
      final all = await NetworkInterface.list(type: InternetAddressType.IPv4);
      return [for (final network in all) ...network.addresses];
    } catch (_) {
      return [InternetAddress.anyIPv4];
    }
  }

  static void _through(RawDatagramSocket socket, InternetAddress address) {
    try {
      socket.setRawOption(
        RawSocketOption(
          RawSocketOption.levelIPv4,
          RawSocketOption.IPv4MulticastInterface,
          address.rawAddress,
        ),
      );
    } catch (_) {
      // The usual network then.
    }
  }

  void _ask() {
    for (final socket in _sockets) {
      try {
        socket.send(_question, _names, 5353);
        for (final kind in const [
          'urn:schemas-upnp-org:device:MediaRenderer:1',
          'urn:schemas-upnp-org:service:AVTransport:1',
        ]) {
          socket.send(
            ascii.encode(
              'M-SEARCH * HTTP/1.1\r\nHOST: 239.255.255.250:1900\r\n'
              'MAN: "ssdp:discover"\r\nMX: 2\r\nST: $kind\r\n\r\n',
            ),
            _search,
            1900,
          );
        }
      } catch (_) {
        // The network just went away.
      }
    }
  }

  /// Some boxes lose the questions asked to everybody, and an iPhone may not
  /// ask them: each address of the house is then asked by itself.
  Future<void> _knock() async {
    for (var turn = 0; turn < 2; turn++) {
      for (final socket in [..._sockets]) {
        final own = socket.address.rawAddress;
        if (own.length != 4 || !_atHome(own)) continue;
        for (var last = 1; last < 255; last++) {
          if (_stopped) return;
          if (last == own[3]) continue;
          final to = InternetAddress('${own[0]}.${own[1]}.${own[2]}.$last');
          try {
            socket.send(
              ascii.encode(
                'M-SEARCH * HTTP/1.1\r\nHOST: ${to.address}:1900\r\n'
                'MAN: "ssdp:discover"\r\nMX: 1\r\n'
                'ST: urn:schemas-upnp-org:device:MediaRenderer:1\r\n\r\n',
              ),
              to,
              1900,
            );
          } catch (_) {
            // Nobody there.
          }
          // Not all at once: a small box would drop them.
          if (last % 16 == 0) {
            await Future<void>.delayed(const Duration(milliseconds: 25));
          }
        }
      }
      await Future<void>.delayed(const Duration(seconds: 4));
    }
  }

  /// The addresses kept for homes; never those of the Internet.
  static bool _atHome(Uint8List own) =>
      own[0] == 192 && own[1] == 168 ||
      own[0] == 10 ||
      own[0] == 172 && own[1] >= 16 && own[1] < 32;

  static const _system = MethodChannel('app.freeflix/cast');

  /// See Televisions in Phone.swift.
  Future<void> _askTheSystem() async {
    _system.setMethodCallHandler((call) async {
      if (call.method != 'found') return;
      final about = call.arguments as Map;
      _add(
        CastDevice(
          name: about['name'] as String,
          model: about['model'] as String,
          host: about['host'] as String,
          port: about['port'] as int,
        ),
      );
    });
    try {
      await _system.invokeMethod<void>('search');
    } catch (_) {
      // The others may still answer.
    }
  }

  void _read(RawDatagramSocket socket) {
    final packet = socket.receive();
    if (packet == null) return;
    try {
      if (packet.data.length > 5 &&
          ascii.decode(packet.data.sublist(0, 5), allowInvalid: true) ==
              'HTTP/') {
        final text = utf8.decode(packet.data, allowMalformed: true);
        final location = RegExp(
          r'^location:\s*(\S+)',
          caseSensitive: false,
          multiLine: true,
        ).firstMatch(text)?[1];
        if (location != null && _described.add(location)) {
          unawaited(_describe(location));
        }
        return;
      }
      final device = readChromecast(packet.data, packet.address.address);
      if (device != null) _add(device);
    } catch (_) {
      // Not for us.
    }
  }

  Future<void> _describe(String location) async {
    try {
      final device = await describeDlna(_client, Uri.parse(location));
      if (device != null) _add(device);
    } catch (_) {
      _described.remove(location);
    }
  }

  void _add(CastDevice device) {
    if (_stopped) return;
    _found[device.id] = device;
    // Many televisions speak both: the first way does more.
    final casts = {
      for (final known in _found.values)
        if (known.dlna == null) known.host,
    };
    onFound(
      _found.values
          .where((known) => known.dlna == null || !casts.contains(known.host))
          .toList()
        ..sort((a, b) => a.name.toLowerCase().compareTo(b.name.toLowerCase())),
    );
  }

  /// "Who is a _googlecast._tcp.local?", answered to us only.
  static final Uint8List _question = Uint8List.fromList([
    0, 0, 0, 0, 0, 1, 0, 0, 0, 0, 0, 0, //
    for (final part in ['_googlecast', '_tcp', 'local']) ...[
      part.length,
      ...ascii.encode(part),
    ],
    0, 0, 12, 0x80, 1,
  ]);
}

/// The Chromecast described by a DNS answer, null for anything else.
CastDevice? readChromecast(Uint8List data, String from) {
  if (data.length < 12) return null;
  final view = ByteData.sublistView(data);
  var at = 12;

  String name(int start, {bool move = true}) {
    final parts = <String>[];
    var here = start;
    var jumped = false;
    for (var turn = 0; turn < 64; turn++) {
      final size = data[here];
      if (size >= 0xc0) {
        if (move && !jumped) at = here + 2;
        jumped = true;
        here = (size & 0x3f) << 8 | data[here + 1];
        continue;
      }
      here++;
      if (size == 0) break;
      parts.add(
        utf8.decode(data.sublist(here, here + size), allowMalformed: true),
      );
      here += size;
    }
    if (move && !jumped) at = here;
    return parts.join('.');
  }

  for (var left = view.getUint16(4); left > 0; left--) {
    name(at);
    at += 4;
  }
  final records = view.getUint16(6) + view.getUint16(8) + view.getUint16(10);
  final facts = <String, String>{};
  var cast = false;
  int? port;
  String? host;
  for (var left = records; left > 0 && at + 10 < data.length; left--) {
    final owner = name(at);
    final kind = view.getUint16(at);
    final size = view.getUint16(at + 8);
    at += 10;
    final end = at + size;
    if (owner.contains('_googlecast._tcp')) cast = true;
    if (kind == 33 && owner.contains('_googlecast._tcp')) {
      port = view.getUint16(at + 4);
    } else if (kind == 1 && size == 4) {
      host ??= data.sublist(at, end).join('.');
    } else if (kind == 16 && owner.contains('_googlecast._tcp')) {
      var here = at;
      while (here < end) {
        final length = data[here++];
        final text = utf8.decode(
          data.sublist(here, here + length),
          allowMalformed: true,
        );
        here += length;
        final cut = text.indexOf('=');
        if (cut > 0) facts[text.substring(0, cut)] = text.substring(cut + 1);
      }
    }
    at = end;
  }
  if (!cast || port == null) return null;
  // The first ability is the picture: a speaker does not have it.
  final abilities = int.tryParse(facts['ca'] ?? '');
  if (abilities != null && abilities & 1 == 0) return null;
  return CastDevice(
    name: facts['fn'] ?? 'Chromecast',
    model: facts['md'] ?? '',
    // The one that answered can be reached, whatever it says.
    host: from.isEmpty ? host ?? '' : from,
    port: port,
  );
}
