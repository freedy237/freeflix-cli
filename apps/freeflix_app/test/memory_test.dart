import 'package:flutter_test/flutter_test.dart';
import 'package:freeflix_app/core/memory.dart';

void main() {
  test('a small phone keeps less in memory', () {
    expect(videoMemory(1e9), 48);
    expect(videoMemory(2e9), 83);
    expect(videoMemory(8e9), 300);
    expect(pictureMemory(1e9, phone: true), 24);
    expect(pictureMemory(8e9, phone: true), 56);
    expect(pictureMemory(16e9, phone: false), 140);
  });
}
