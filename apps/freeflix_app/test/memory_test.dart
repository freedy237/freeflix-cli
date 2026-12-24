import 'package:flutter_test/flutter_test.dart';
import 'package:freeflix_app/core/memory.dart';

void main() {
  test('a small phone keeps less in memory', () {
    expect(videoMemory(1e9), 48);
    expect(videoMemory(2e9), 83);
    expect(videoMemory(8e9), 300);
    expect(videoMemory(8e9, phone: false), 571);
    expect(videoMemory(32e9, phone: false), 700);
    expect(pictureMemory(1e9, phone: true), 25);
    expect(pictureMemory(8e9, phone: true), 110);
    expect(pictureMemory(16e9, phone: false), 240);
  });
}
