import 'package:flutter_test/flutter_test.dart';
import 'package:freeflix_app/core/anilist_link.dart';

void main() {
  test('AniList address and token', () {
    expect(anilistTokenPage(' 1234 '), contains('client_id=1234&'));
    expect(anilistTokenPage('abc'), isEmpty);
    expect(anilistTokenIn('Bearer aa.bb.cc'), 'aa.bb.cc');
    expect(
      anilistTokenIn('https://x/pin#access_token=aa.bb&token_type=Bearer'),
      'aa.bb',
    );
    expect(looksLikeClientSecret('a1' * 20), isTrue);
    expect(looksLikeClientSecret('aa.bb.cc'), isFalse);
  });
}
