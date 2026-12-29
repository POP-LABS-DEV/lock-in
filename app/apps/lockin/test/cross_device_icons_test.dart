import 'dart:typed_data';

import 'package:flutter_test/flutter_test.dart';
import 'package:lockin/rules/cross_device_apps.dart';

void main() {
  test('lookupAppIcon matches exact, case-insensitive, .desktop, and unambiguous tails', () {
    final discordBytes = Uint8List.fromList([1, 2, 3]);
    final zenBytes = Uint8List.fromList([4, 5, 6]);
    final icons = <String, Uint8List>{
      'discord': discordBytes,
      'app.zen_browser.zen.desktop': zenBytes,
    };

    expect(lookupAppIcon(icons, 'discord'), discordBytes);
    expect(lookupAppIcon(icons, 'Discord'), discordBytes);
    expect(lookupAppIcon(icons, 'com.discordapp.Discord'), discordBytes);
    expect(lookupAppIcon(icons, 'zen'), zenBytes);
    expect(lookupAppIcon(icons, 'zen-browser'), zenBytes);
    expect(lookupAppIcon(icons, 'app.zen_browser.zen'), zenBytes);
    expect(lookupAppIcon(icons, 'unknown.app'), isNull);
  });

  test('lookupAppIcon returns null on ambiguous stem collisions', () {
    final icons = <String, Uint8List>{
      'org.foo.reader': Uint8List.fromList([1]),
      'com.bar.reader': Uint8List.fromList([2]),
    };

    expect(lookupAppIcon(icons, 'reader'), isNull);
    expect(lookupAppIcon(icons, 'org.foo.reader'), Uint8List.fromList([1]));
  });
}
