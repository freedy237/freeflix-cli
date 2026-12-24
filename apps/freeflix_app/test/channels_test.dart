import 'package:flutter_test/flutter_test.dart';
import 'package:freeflix_app/core/bitrate.dart';
import 'package:freeflix_app/core/channels.dart';
import 'package:freeflix_app/core/i18n.dart';
import 'package:freeflix_app/src/rust/api/live_tv.dart';

LiveTvSource source(
  String url, {
  String label = 'S',
  String key = '',
  String keyValue = '',
}) => LiveTvSource(
  label: label,
  url: url,
  ua: '',
  referer: '',
  cookies: '',
  clearKeyId: key,
  clearKeyVal: keyValue,
);

LiveTvChannel channel(
  String name, {
  String category = '',
  String origin = '',
  String key = '',
  String keyValue = '',
  String url = 'https://a.b/c',
  List<LiveTvSource> more = const [],
}) => LiveTvChannel(
  id: name,
  name: name,
  category: category,
  logo: '',
  origin: origin,
  network: '',
  networkLogo: '',
  ua: '',
  referer: '',
  epgId: '',
  iptvOrgId: '',
  clearKeyId: '',
  clearKeyVal: '',
  isRadio: false,
  sources: [
    source(url, key: key, keyValue: keyValue),
    ...more,
  ],
);

void main() {
  test('a channel finds its shelf, whatever the service says', () {
    ChannelTheme shelf(String name, [String category = '']) =>
        themeOf(channel(name, category: category));
    expect(shelf('beIN SPORTS 1', 'reezntv.com'), ChannelTheme.sport);
    expect(shelf('TF1 Series Films', 'Movies'), ChannelTheme.cinema);
    expect(shelf('LCI', 'News'), ChannelTheme.news);
    expect(shelf('Gulli', 'Uncategorized'), ChannelTheme.kids);
    expect(shelf('CANAL+ Sport', 'France'), ChannelTheme.sport);
    expect(shelf('France 5', 'General'), ChannelTheme.general);
    expect(shelf('Planet+', 'Documentary'), ChannelTheme.knowledge);
  });

  test('near countries first, and nothing that cannot be opened', () {
    final shelf = ChannelShelf([
      channel('ESPN', origin: 'us'),
      channel('Sans pays'),
      channel('Équinoxe', origin: 'cm'),
      channel('TF1', origin: 'fr'),
      channel('Fermée', origin: 'fr', key: 'abc'),
    ], english: false);
    expect(
      [for (final one in shelf.channels) one.name],
      ['TF1', 'Équinoxe', 'ESPN', 'Sans pays'],
    );
    expect(shelf.find(text: 'equinoxe').single.name, 'Équinoxe');
    expect(shelf.find(text: 'cameroun').single.name, 'Équinoxe');
    expect(shelf.find(country: 'us', theme: ChannelTheme.sport), hasLength(1));
    expect(shelf.named(['TF1', 'partie']).single.name, 'TF1');
  });

  test('clear-key channels are offered again when the key is usable', () {
    final hex = channel(
      'Chiffrée hex',
      key: '433ffba670963e70857859a9dff4be04',
      keyValue: '51ede3a821229fe81e71282c8eff80e3',
    );
    final base64 = channel(
      'Chiffrée base64',
      key: '433ffba670963e70857859a9dff4be04',
      keyValue: 'Ue3jqCEin+gecSgsjv+A4w==',
    );
    final broken = channel(
      'Clé cassée',
      key: '433ffba670963e70857859a9dff4be04',
      keyValue: '7b2322a273843921a43e2c61dac7cae',
    );
    expect(isOpen(hex), isTrue);
    expect(isOpen(base64), isTrue);
    expect(isOpen(broken), isFalse);
  });

  test('unsupported DRM is removed, temporarily offline links stay', () {
    const key = '51ede3a821229fe81e71282c8eff80e3';
    final widevine = channel(
      'Widevine',
      keyValue: key,
      url: 'https://host.example/bpk-tv/DCF/wv-pr/manifest.mpd',
    );
    final cbcs = channel(
      'cbcs',
      url: 'https://host.example/live/cbcs/manifest.mpd',
    );
    final offline = channel(
      'Hors ligne',
      url: 'https://dead.invalid/live/index.m3u8',
    );
    final mixed = channel(
      'Mixte',
      url: 'https://host.example/bpk-tv/DCF/wv-pr/manifest.mpd',
      more: [source('https://host.example/live/clear.m3u8', label: 'Clair')],
    );
    final cbcSofra = channel(
      'CBC Sofra',
      url: 'https://redperch.space/dramacardinalv2.php?id=cbcsofra',
      more: [source('https://host.example/bpk-tv/CBS/wv-pr/manifest.mpd')],
    );
    final cbcSports = channel(
      'CBC Sports',
      url: 'https://cbcsports-live.lg.mncdn.com/cbcsports_live/cbcsports/playlist.m3u8',
    );
    expect(isOpen(widevine), isFalse);
    expect(isOpen(cbcs), isFalse);
    expect(isOpen(offline), isTrue);
    expect(isOpen(mixed), isTrue);
    expect(isOpen(cbcSofra), isTrue);
    expect(isOpen(cbcSports), isTrue);
  });

  test('countries have a name, never a code', () {
    for (final (code, name) in [
      ('sk', 'Slovaquie'),
      ('ve', 'Venezuela'),
      ('mr', 'Mauritanie'),
      ('cm', 'Cameroun'),
      ('sa, eg', 'Arabie saoudite, Égypte'),
      ('zz', ''),
    ]) {
      expect(countryName(code, english: false), name);
    }
    final two = channel('MBC Masr', origin: 'sa, eg');
    final shelf = ChannelShelf([two], english: false);
    expect(shelf.find(country: 'eg'), [two]);
    expect(countriesOf([two], english: false, names: false), ['sa', 'eg']);
  });

  test('a quality says what it asks of the connection', () {
    interfaceLanguage.value = 'fr';
    expect(aboutQuality(720), 'HD · débit min. 2,5 Mb/s · 1,1 Go/h');
    expect(aboutQuality(1080, rate: 6.2), contains('débit min. 6,2 Mb/s'));
    expect(aboutQuality(360), 'débit min. 0,7 Mb/s · 0,3 Go/h');
    expect(aboutQuality(0), 'Qualité connue au lancement');
  });
}
