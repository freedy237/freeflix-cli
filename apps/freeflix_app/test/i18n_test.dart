import 'dart:io';

import 'package:flutter_test/flutter_test.dart';
import 'package:freeflix_app/core/i18n.dart';

void main() {
  tearDown(() => interfaceLanguage.value = 'fr');

  test('every text of the interface has an English version', () {
    final call = RegExp(
      r"\btr(?:Count)?\(\s*(?:[\w.]+,\s*)?((?:'(?:[^'\\]|\\.)*'(?:,\s*)?)+)",
    );
    final literal = RegExp(r"'((?:[^'\\]|\\.)*)'");
    final missing = <String>{};
    for (final file in Directory('lib').listSync(recursive: true)) {
      if (file is! File || !file.path.endsWith('.dart')) continue;
      if (file.path.endsWith('i18n.dart')) continue;
      for (final match in call.allMatches(file.readAsStringSync())) {
        for (final text in literal.allMatches(match[1]!)) {
          final key = text[1]!.replaceAll(r'\n', '\n').replaceAll(r"\'", "'");
          if (!english.containsKey(key)) missing.add(key);
        }
      }
    }
    expect(missing, isEmpty);
  });

  test('both versions of a text take the same values', () {
    Set<String?> values(String text) =>
        RegExp(r'\{\d\}').allMatches(text).map((match) => match[0]).toSet();
    for (final entry in english.entries) {
      expect(values(entry.value), values(entry.key), reason: entry.key);
    }
  });

  test('season and episode names follow the interface', () {
    expect(trName('Season 2 · Episode 3'), 'Saison 2 · Épisode 3');
    interfaceLanguage.value = 'en';
    expect(trName('From - Saison 2'), 'From - Season 2');
    expect(trName('Épisode 12'), 'Episode 12');
    expect(tr('Accueil'), 'Home');
  });
}
