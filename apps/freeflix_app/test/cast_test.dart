import 'dart:async';
import 'dart:convert';
import 'dart:io';

import 'dart:typed_data' show BytesBuilder;

import 'package:flutter/foundation.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:freeflix_app/core/cast/browser.dart';
import 'package:freeflix_app/core/cast/chromecast.dart';
import 'package:freeflix_app/core/cast/discovery.dart';
import 'package:freeflix_app/core/cast/dlna.dart';
import 'package:freeflix_app/core/cast/relay.dart';
import 'package:freeflix_app/core/cast/screen.dart';

/// Only signs the television made up below.
const _certificate = '''
-----BEGIN CERTIFICATE-----
MIIC4DCCAcigAwIBAgIUP7ijmQktvUscZ4SIXgJNXgscWaMwDQYJKoZIhvcNAQEL
BQAwDzENMAsGA1UEAwwEZmFrZTAgFw0yNjEyMjQxMjA2NThaGA8yMTI2MTEzMDEy
MDY1OFowDzENMAsGA1UEAwwEZmFrZTCCASIwDQYJKoZIhvcNAQEBBQADggEPADCC
AQoCggEBALL7Lhm7LqX7xHvanvuLcaAwTSYZMUWJjJFdBs5ifKF/M+0IC3g0+Rrm
LzTFP3mZgDWbjA6xH2OrYAEqFYVbTMssbcnqgI2bzsY7+wMLFL9hs3MeVX6HaN+k
AEOJZ9PmEXWUoE1V4R+7dM7o73EB+horxLRxhN3nzM52fk9xqEPiYsgY9P2cGAMP
M919kl7aJQIz59JLIHpA4Yfb0PyW56tVYKfsTcXuVPiHh0shsl9CRBTQUieaApvY
5EPoH4FOhuRZsxbySH+c5rc3h6vhSvBIcIAG8vSFFIuXYOlS/yi9MrJ7raKcdF/h
4rEt16v7NOy8NeyF5DDtHPJi3RkaxB8CAwEAAaMyMDAwHQYDVR0OBBYEFEwZ6mVI
j6voJWxFmzcxFnV7sXv0MA8GA1UdEwEB/wQFMAMBAf8wDQYJKoZIhvcNAQELBQAD
ggEBAF/iv9dXJKuqTWerCGEHfpAkd9idiWiGJNq7/FFhnjgUSm9qh92p6AZFYcDz
yIbZGVPglMdzoBwgkAQdncEaE24qjfwak61EuW4pcFhAF93KMoPQgBinAX7hHxz9
8xDOMHQFydr2r/2mvw0nKrybQeHUCtcBopGl9wpc5VwyMN8M178oJfLcTXWT7RJF
4GQxlXfN27Oft62+CPJRAqaPkzh/7iALfMky3ywwUOsL4uhg8ZIqUau8xipDw9J2
zrtAdGjItNYLZ4kVUOKmW3fbDsVlY7Xk4QPeSXfx4UQYbm7OLJuSgk/l4awQQis+
ShcVjyHaslUHhMSnVIWeSWWXfVQ=
-----END CERTIFICATE-----
''';
const _key = '''
-----BEGIN PRIVATE KEY-----
MIIEvwIBADANBgkqhkiG9w0BAQEFAASCBKkwggSlAgEAAoIBAQCy+y4Zuy6l+8R7
2p77i3GgME0mGTFFiYyRXQbOYnyhfzPtCAt4NPka5i80xT95mYA1m4wOsR9jq2AB
KhWFW0zLLG3J6oCNm87GO/sDCxS/YbNzHlV+h2jfpABDiWfT5hF1lKBNVeEfu3TO
6O9xAfoaK8S0cYTd58zOdn5PcahD4mLIGPT9nBgDDzPdfZJe2iUCM+fSSyB6QOGH
29D8luerVWCn7E3F7lT4h4dLIbJfQkQU0FInmgKb2ORD6B+BTobkWbMW8kh/nOa3
N4er4UrwSHCABvL0hRSLl2DpUv8ovTKye62inHRf4eKxLder+zTsvDXsheQw7Rzy
Yt0ZGsQfAgMBAAECggEABIz9vhUT+Y/Djiv1MODPHHXomu23DVU9qBCHyhrs9Po+
qr8yniAoA/a9qod9YVfKz7zLEds6Y2wJvoiAZZSjCONx+IP9jXGHD2PvskMc3Zox
WDL5lNmtNp/Sizpk08QcxjLnjy/TeogR+eooSbpKzqbgPdTzvjn/lhxN191ERv2L
/aDaBHcZg+HjOl2oywd0ZE+tYFEJNQR/GiwwrezAQH5kMpu6ACTuFTa1nwqSoCge
k9G+wv0Iu8UrZYWXvZgB+Fc+KSL0UEYug8KdU4ZEnCmXZvliMuBjmJWjp+1DkvAy
nevdgtZ6uI06/UA9dGbD5UqiGJv8yb1+mxwRdMZfWQKBgQDo1z3APsaQYXW0QZJr
1fledBj2DbXFWduiZ9e4Q9U45CDhuoyPB7r+640yDTo+TXp+PDF9ZepQsDjlSvo9
i0+2fsGNsI0FhDisdQcHeGh419DDC2bxFRdzwA7kpiJTB7801Z4O25h+QHAPH/QP
cD4Ptc5Lni80rw9OgwLEtnmuGwKBgQDEyIbdsMjVKpOKh3OnEax5+wTRgaO3gGi1
4ZjVdwn25VH9NjTkGFdabsUmoKirawccCtv9QOyGN4iROZwCJLze/Uws67q2rpo8
UN3vxE4+iz/5+qzVo2wE6kY7zeE4NYLmPI4GN2xlS6WEUoJXUZJj8DqrytFgHz5I
1k6LrwKSTQKBgQC2y7x8AAytbwYUNOJ57Guw3p52FX9d51TJ5JJz5DUyS88Qx/7v
j1ccKNsZr07JeNQw5JrJ4sgY/rA8OyfIR2WWVV8pGLEt4ocHxXx2Pe5u6KfJaFsx
66gUxHQsx8zsuIlBNm+3JGlMvNP8284kjK78cHP7470VtFXlAm+a9dMDfwKBgQCf
St/5dxCrleKHIeyZ0jG3MF6PJY0cjwK0MKFiMxFK3glHmuint5iGqOJIyYaf9Gx1
48h+sl6Eq1GOlX7XMVv+ejZ+qnejR6Wsq51saJEaCejI94WPDtHzDJ277YWh1ZdX
vq8NEzJYsSqT+aJvAqYo5h7oT667S69EkM5WPl4rhQKBgQCi71K20KibDMEo1BlR
bWm58Ia33Aaq1l4DALl/JGgHYDc7ddSnUR7TeZhoCbYwxiwExgX+DAnp616hsx61
W/C9xb0Hejc6iGINziHhyh3JxsVrp1R8ndqf2NNQyOv634gYAtth6XkkSRPpBMeT
SdRiB9PoahHYu6CSqcW6an6ymg==
-----END PRIVATE KEY-----
''';

/// A host that wants its own page, and whose video comes in three pieces.
Future<HttpServer> _host({bool apart = false, bool live = false}) async {
  final server = await HttpServer.bind(InternetAddress.loopbackIPv4, 0);
  server.listen((request) async {
    final answer = request.response;
    if (request.headers.value('referer') != 'https://page.example/') {
      answer.statusCode = 403;
      return answer.close();
    }
    final name = request.uri.pathSegments.last;
    switch (name) {
      case 'master.m3u8':
        answer.write(
          '#EXTM3U\n'
          '${apart ? '#EXT-X-MEDIA:TYPE=AUDIO,GROUP-ID="a",NAME="en",URI="v/list.m3u8"\n' : ''}'
          '#EXT-X-STREAM-INF:BANDWIDTH=1${apart ? ',AUDIO="a"' : ''}\nv/list.m3u8?t=1\n',
        );
      case 'list.m3u8':
        answer.write(
          '#EXTM3U\n#EXT-X-TARGETDURATION:10\n'
          '#EXT-X-KEY:METHOD=AES-128,URI="k.bin"\n'
          '#EXTINF:10,\n1.jpg?s=a\n#EXTINF:10,\n2.jpg\n#EXTINF:10,\n3.jpg\n'
          '${live ? '' : '#EXT-X-ENDLIST\n'}',
        );
      case 'k.bin':
        answer.add(List.filled(16, 7));
      default:
        answer.headers.contentType = ContentType('image', 'jpeg');
        answer.write('G$name');
    }
    return answer.close();
  });
  return server;
}

Future<(int, String, HttpHeaders)> _get(String address) async {
  final client = HttpClient();
  final answer = await (await client.getUrl(Uri.parse(address))).close();
  final body = await answer.transform(latin1.decoder).join();
  client.close();
  return (answer.statusCode, body, answer.headers);
}

/// What a real Chromecast does with an address: list, quality, key, pieces.
Future<List<String>> _watch(String address) async {
  final seen = <String>[];
  var at = Uri.parse(address);
  var (status, body, headers) = await _get('$at');
  expect(status, 200);
  expect(headers.value('access-control-allow-origin'), '*');
  expect('${headers.contentType}', 'application/vnd.apple.mpegurl');
  Iterable<String> plain() => const LineSplitter()
      .convert(body)
      .where((line) => line.isNotEmpty && !line.startsWith('#'));
  if (body.contains('STREAM-INF')) {
    at = at.resolve(plain().first);
    (status, body, headers) = await _get('$at');
    expect(status, 200);
  }
  final key = RegExp('URI="([^"]+)"').firstMatch(body)![1]!;
  final (_, secret, _) = await _get('${at.resolve(key)}');
  expect(secret.length, 16);
  for (final piece in plain()) {
    final (_, data, about) = await _get('${at.resolve(piece)}');
    expect('${about.contentType}', 'video/mp2t');
    seen.add(data);
  }
  return seen;
}

class _FakeChromecast {
  late SecureServerSocket server;
  final said = <String>[];
  final asked = <Map<String, dynamic>>[];
  List<String> pieces = const [];
  Socket? _socket;
  bool refuses = false;

  Future<void> open() async {
    final context = SecurityContext()
      ..useCertificateChainBytes(utf8.encode(_certificate))
      ..usePrivateKeyBytes(utf8.encode(_key));
    server = await SecureServerSocket.bind(
      InternetAddress.loopbackIPv4,
      0,
      context,
    );
    server.listen((socket) {
      _socket = socket;
      var left = <int>[];
      socket.listen((data) async {
        left = [...left, ...data];
        while (left.length >= 4) {
          final size = ByteData.sublistView(Uint8List.fromList(left))
              .getUint32(0);
          if (left.length < size + 4) return;
          final body = Uint8List.fromList(left.sublist(4, size + 4));
          left = left.sublist(size + 4);
          await _hear(CastMessage.decode(body));
        }
      }, onError: (_) {});
    });
  }

  void say(String from, String channel, Map<String, dynamic> message) {
    final bytes = CastMessage(from, '*', channel, jsonEncode(message)).encode();
    // In two halves: a network does not respect the messages.
    _socket!
      ..add(bytes.sublist(0, bytes.length ~/ 2))
      ..add(bytes.sublist(bytes.length ~/ 2));
  }

  void state(String player, double time, {int request = 0, String? idle}) =>
      say('web-1', 'urn:x-cast:com.google.cast.media', {
        'type': 'MEDIA_STATUS',
        'requestId': request,
        'status': [
          {
            'mediaSessionId': 5,
            'playerState': player,
            'idleReason': ?idle,
            'currentTime': time,
            'media': {'duration': 30},
          },
        ],
      });

  Future<void> _hear(CastMessage message) async {
    final text = jsonDecode(message.text) as Map<String, dynamic>;
    asked.add(text);
    final type = '${text['type']}';
    said.add('${message.target}:$type');
    final id = text['requestId'] as int? ?? 0;
    if (type == 'LAUNCH') {
      say('receiver-0', 'urn:x-cast:com.google.cast.receiver', {
        'type': 'RECEIVER_STATUS',
        'requestId': id,
        'status': {
          'volume': {'level': 0.4},
          'applications': [
            {'appId': text['appId'], 'sessionId': 's1', 'transportId': 'web-1'},
          ],
        },
      });
    } else if (type == 'LOAD') {
      if (refuses) {
        return say('web-1', 'urn:x-cast:com.google.cast.media', {
          'type': 'LOAD_FAILED',
          'requestId': id,
        });
      }
      pieces = await _watch('${(text['media'] as Map)['contentId']}');
      state(
        'PLAYING',
        (text['currentTime'] as num?)?.toDouble() ?? 0,
        request: id,
      );
    } else if (type == 'PAUSE') {
      state('PAUSED', 14, request: id);
    } else if (type == 'SEEK') {
      state('PLAYING', (text['currentTime'] as num).toDouble(), request: id);
    }
  }
}

/// A television that follows the rules of DLNA, and complains when we do not.
class _FakeTelevision {
  late HttpServer server;
  final orders = <String>[];
  String state = 'NO_MEDIA_PRESENT';
  String address = '';
  String received = '';
  int seconds = 0;

  /// The only label that this television accepts.
  String only = '';

  Future<void> open() async {
    server = await HttpServer.bind(InternetAddress.loopbackIPv4, 0);
    server.listen((request) async {
      final answer = request.response;
      if (request.uri.path == '/about.xml') {
        answer.write('''
<root><device><friendlyName>Salon &amp; Cie</friendlyName><modelName>TV</modelName>
<serviceList><service><serviceType>urn:schemas-upnp-org:service:RenderingControl:1</serviceType>
<controlURL>/volume</controlURL></service><service>
<serviceType>urn:schemas-upnp-org:service:AVTransport:1</serviceType>
<controlURL>control/av</controlURL></service></serviceList></device></root>''');
        return answer.close();
      }
      final body = await utf8.decoder.bind(request).join();
      final action = request.headers
          .value('soapaction')!
          .split('#')
          .last
          .replaceAll('"', '');
      if (!action.startsWith('Get')) orders.add(action);
      String said(String name) =>
          RegExp('<$name>(.*?)</$name>').firstMatch(body)?[1] ?? '';
      var out = '';
      switch (action) {
        case 'SetAVTransportURI':
          address = said('CurrentURI').replaceAll('&amp;', '&');
          state = 'STOPPED';
          if (!body.contains('object.item.videoItem') ||
              !body.contains('http-get:*:$only')) {
            answer.statusCode = 500;
            return answer.close();
          }
        case 'Play':
          if (orders.where((order) => order == 'Play').length == 1) {
            // Not ready the first time, like many.
            answer.statusCode = 500;
            return answer.close();
          }
          final (_, data, headers) = await _get(address);
          received = data;
          expect('${headers.contentType}', matches('^(video|application)/'));
          state = 'PLAYING';
        case 'Pause':
          state = 'PAUSED_PLAYBACK';
        case 'Seek':
          orders.add(said('Target'));
        case 'Stop':
          state = 'STOPPED';
        case 'GetTransportInfo':
          out = '<CurrentTransportState>$state</CurrentTransportState>';
        case 'GetPositionInfo':
          out =
              '<TrackDuration>00:00:30</TrackDuration>'
              '<RelTime>${DlnaScreen.clock(Duration(seconds: seconds))}</RelTime>';
        case 'GetVolume':
          out = '<CurrentVolume>35</CurrentVolume>';
      }
      answer.write('<s:Envelope><s:Body>$out</s:Body></s:Envelope>');
      return answer.close();
    });
  }
}

const _headers = {'Referer': 'https://page.example/'};

/// Not a real decryption: enough to know that each piece went through it.
Uint8List _open(Uint8List data, Uint8List key, Uint8List iv) {
  expect(key, List.filled(16, 7));
  return Uint8List.fromList([...data, 0x30 + iv.last]);
}

void main() {
  late HttpServer host;
  late CastRelay relay;

  setUp(() async {
    host = await _host();
    relay = CastRelay(decrypt: _open);
    await relay.open();
  });
  tearDown(() async {
    await relay.close();
    await host.close(force: true);
  });

  String master() => 'http://127.0.0.1:${host.port}/film/master.m3u8';

  test('a Chromecast plays, obeys and gives the time back', () async {
    final fake = _FakeChromecast();
    await fake.open();
    final screen = Chromecast(
      CastDevice(name: 'x', host: '127.0.0.1', port: fake.server.port),
      relay,
    );
    await screen.connect();
    expect(screen.status.value.volume, 0.4);
    await screen.load(
      CastVideo(
        source: master(),
        headers: _headers,
        title: 'Film',
        start: const Duration(seconds: 12),
      ),
    );
    expect(fake.pieces, ['G1.jpg', 'G2.jpg', 'G3.jpg']);
    final load = fake.asked.firstWhere((text) => text['type'] == 'LOAD');
    expect(load['currentTime'], 12);
    expect((load['media'] as Map)['streamType'], 'BUFFERED');
    expect(screen.status.value.phase, CastPhase.playing);
    expect(screen.status.value.duration, const Duration(seconds: 30));

    await screen.pause();
    await _until(() => screen.status.value.phase == CastPhase.paused);
    expect(screen.status.value.now, const Duration(seconds: 14));
    await screen.seek(const Duration(seconds: 20));
    await _until(() => screen.status.value.phase == CastPhase.playing);
    expect(screen.status.value.now.inSeconds, 20);
    fake.state('IDLE', 0, idle: 'FINISHED');
    await _until(() => screen.status.value.phase == CastPhase.ended);
    await screen.close();
    await _until(() => fake.said.last == 'receiver-0:STOP');
    await fake.server.close();
  });

  test('a Chromecast that refuses, or goes away, is told', () async {
    final fake = _FakeChromecast()..refuses = true;
    await fake.open();
    final screen = Chromecast(
      CastDevice(name: 'x', host: '127.0.0.1', port: fake.server.port),
      relay,
    );
    await screen.connect();
    final video = CastVideo(source: master(), headers: _headers, title: 'F');
    await expectLater(screen.load(video), throwsA(isA<CastRefusal>()));
    fake._socket!.destroy();
    await _until(() => screen.status.value.phase == CastPhase.lost);
    await screen.close();
    await fake.server.close();
  });

  test('a DLNA television reads one long video', () async {
    final fake = _FakeTelevision();
    await fake.open();
    final client = HttpClient();
    final device = await describeDlna(
      client,
      Uri.parse('http://127.0.0.1:${fake.server.port}/about.xml'),
    );
    client.close();
    expect(device!.name, 'Salon & Cie');
    expect(device.dlna!.transport.path, '/control/av');
    final screen = DlnaScreen(device, relay);
    await screen.connect();
    expect(screen.status.value.volume, 0.35);
    await screen.load(
      CastVideo(source: master(), headers: _headers, title: 'A & B'),
    );
    // Every piece, opened with its own number.
    expect(fake.received, 'G1.jpg0G2.jpg1G3.jpg2');
    fake.seconds = 4;
    await _until(() => screen.status.value.phase == CastPhase.playing);
    expect(screen.status.value.duration, const Duration(seconds: 30));

    // Moving: the stream begins again at that piece, and the time follows.
    await screen.seek(const Duration(seconds: 20));
    expect(fake.received, 'G3.jpg2');
    await _until(() => screen.status.value.now.inSeconds >= 24);
    await screen.pause();
    await _until(() => screen.status.value.phase == CastPhase.paused);
    fake.state = 'STOPPED';
    await _until(() => screen.status.value.phase == CastPhase.ended);
    await screen.close();
    await fake.server.close();
  });

  test('a difficult television is given the video another way', () async {
    final fake = _FakeTelevision()..only = 'application/x-mpegURL';
    fake.orders.add('Play');
    await fake.open();
    final client = HttpClient();
    final device = await describeDlna(
      client,
      Uri.parse('http://127.0.0.1:${fake.server.port}/about.xml'),
    );
    client.close();
    final screen = DlnaScreen(device!, relay);
    await screen.connect();
    // It never accepts the empty description either.
    await screen.load(
      CastVideo(source: master(), headers: _headers, title: 'F'),
    );
    expect(fake.received, startsWith('#EXTM3U'));
    await _until(() => screen.status.value.phase == CastPhase.playing);
    await screen.close();
    await fake.server.close();
  });

  test('the browser of a television plays and obeys', () async {
    final screen = BrowserScreen(relay, invitation: 'OK </script>');
    await screen.connect();
    final base = 'http://127.0.0.1:${relay.port}';
    final (_, page, _) = await _get('$base/');
    expect(page, contains(r'OK \u003c/script>'));
    await screen.load(
      CastVideo(
        source: master(),
        headers: _headers,
        title: 'Film',
        start: const Duration(seconds: 9),
      ),
    );
    Future<Map<String, dynamic>> say(String text) async =>
        jsonDecode((await _get('$base/state?$text')).$2)
            as Map<String, dynamic>;
    expect(screen.status.value.phase, CastPhase.connecting);
    final first = await say('film=0&state=');
    expect((first['film'], first['start']), (1, 9.0));
    final source = Uri.parse(first['src'] as String);
    expect(await _watch('${source.replace(host: '127.0.0.1')}'), hasLength(3));
    await say('film=1&state=playing&time=11.5&length=30');
    expect(screen.status.value.phase, CastPhase.playing);
    expect(screen.status.value.duration, const Duration(seconds: 30));
    await screen.pause();
    final order = await say('film=1&state=playing&time=12&length=30');
    expect((order['do'], order['order']), ('pause', 1));
    await say('film=1&state=paused&time=12&length=30');
    expect(screen.status.value.phase, CastPhase.paused);
    await screen.close();
    expect((await _get('$base/')).$1, 404);
  });

  test('a television is warned before a film it cannot read', () async {
    final apart = await _host(apart: true);
    final fake = _FakeTelevision()..only = 'nothing';
    await fake.open();
    final screen = DlnaScreen(
      CastDevice(
        name: 'x',
        host: '127.0.0.1',
        port: fake.server.port,
        dlna: DlnaServices(
          transport: Uri.parse('http://127.0.0.1:${fake.server.port}/av'),
        ),
      ),
      relay,
    );
    await screen.connect();
    await expectLater(
      screen.load(
        CastVideo(
          source: 'http://127.0.0.1:${apart.port}/f/master.m3u8',
          headers: _headers,
          title: 'F',
        ),
      ),
      throwsA(
        isA<CastRefusal>().having(
          (refusal) => refusal.reason,
          'reason',
          CastReason.separateSound,
        ),
      ),
    );
    await apart.close(force: true);
    await fake.server.close(force: true);
  });

  test('a file is given by parts, and only to who knows the address', () async {
    final folder = await Directory.systemTemp.createTemp('cast');
    final file = File('${folder.path}/film.mp4')
      ..writeAsBytesSync(List.generate(1000, (index) => index % 256));
    relay.serve(file.path, const {});
    final facts = await relay.inspect();
    final address = relay.address(InternetAddress.loopbackIPv4, facts);
    final client = HttpClient();
    final request = await client.getUrl(Uri.parse(address));
    request.headers.set('range', 'bytes=990-');
    final answer = await request.close();
    expect(answer.statusCode, 206);
    expect(answer.headers.value('content-range'), 'bytes 990-999/1000');
    expect(await consolidateHttpClientResponseBytes(answer), hasLength(10));
    client.close();
    final uri = Uri.parse(address);
    final (status, _, _) = await _get(
      '${uri.replace(pathSegments: ['guess', uri.pathSegments.last])}',
    );
    expect(status, 404);
    await folder.delete(recursive: true);
  });

  test('a live match says so', () async {
    final live = await _host(live: true);
    relay.serve('http://127.0.0.1:${live.port}/m/master.m3u8', _headers);
    final facts = await relay.inspect();
    expect((facts.live, facts.kind), (true, StreamKind.hls));
    await live.close(force: true);
  });

  test('the answer of a Chromecast is understood', () {
    Uint8List answer(int abilities) {
      final out = BytesBuilder()..add([0, 0, 0x84, 0, 0, 0, 0, 1, 0, 0, 0, 2]);
      void name(List<String> parts) {
        for (final part in parts) {
          out
            ..addByte(part.length)
            ..add(utf8.encode(part));
        }
        out.addByte(0);
      }

      final short = BytesBuilder();
      void put(List<int> value) => short.add([0, value.length, ...value]);
      name(['_googlecast', '_tcp', 'local']);
      out.add([0, 12, 0, 1, 0, 0, 0, 120, 0, 6, 3, 97, 98, 99, 0xc0, 12]);
      // Its place and its description, named by a pointer.
      out.add([0xc0, 46, 0, 33, 0, 1, 0, 0, 0, 120]);
      put([0, 0, 0, 0, 0x1f, 0x49, 1, 120, 0]);
      out.add([...short.takeBytes(), 0xc0, 46, 0, 16, 0, 1, 0, 0, 0, 120]);
      final facts = ['fn=Télé du salon', 'md=Chromecast', 'ca=$abilities'];
      put([
        for (final fact in facts) ...[
          utf8.encode(fact).length,
          ...utf8.encode(fact),
        ],
      ]);
      out.add(short.takeBytes());
      return out.takeBytes();
    }

    final found = readChromecast(answer(4101), '192.168.1.9')!;
    expect(
      (found.name, found.host, found.port),
      ('Télé du salon', '192.168.1.9', 8009),
    );
    expect(readChromecast(answer(2052), '192.168.1.9'), isNull);
  });
}

Future<void> _until(bool Function() test) async {
  for (var turn = 0; turn < 120; turn++) {
    if (test()) return;
    await Future<void>.delayed(const Duration(milliseconds: 50));
  }
  fail('nothing happened');
}
