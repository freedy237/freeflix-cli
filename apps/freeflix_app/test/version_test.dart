import 'dart:io';

import 'package:flutter_test/flutter_test.dart';
import 'package:freeflix_app/core/demo.dart';

void main() {
  test('the version shown is the one that is built', () {
    final version = File('pubspec.yaml')
        .readAsLinesSync()
        .firstWhere((line) => line.startsWith('version: '))
        .substring('version: '.length);
    expect(version.split('+').first, appVersionLabel);
  });
}
