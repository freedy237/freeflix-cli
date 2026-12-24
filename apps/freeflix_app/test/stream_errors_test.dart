import 'package:flutter_test/flutter_test.dart';
import 'package:freeflix_app/core/stream_errors.dart';

void main() {
  test('a piece that cannot be decoded does not close the video', () {
    expect(isSkippedPiece('Error decoding audio.'), isTrue);
    expect(
      isSkippedPiece('Error while decoding frame (hardware decoding)!'),
      isTrue,
    );
  });

  test('a decoder that does not open waits for the picture', () {
    expect(isDecoderTrouble('Could not open codec.'), isTrue);
    expect(
      isDecoderTrouble('Failed to open https://host/video.m3u8.'),
      isFalse,
    );
  });

  test('a video that cannot open is still a failure', () {
    expect(isSkippedPiece('Failed to open https://host/video.m3u8.'), isFalse);
    expect(
      isSkippedPiece("Failed to initialize a decoder for codec 'hevc'."),
      isFalse,
    );
    expect(isSkippedPiece('Failed to recognize file format.'), isFalse);
  });
}
