import 'dart:io' as io;

import 'package:flutter_test/flutter_test.dart';
import 'package:lockin/relay/account_key_store.dart';
import 'package:lockin/relay/devices.dart';
import 'package:lockin/relay/envelope.dart';

void main() {
  TestWidgetsFlutterBinding.ensureInitialized();

  test('a missing account key file reads as absent', () async {
    final dir = await io.Directory.systemTemp.createTemp('lockin_key_missing');
    try {
      expect(await readAccountKey(dir.path), isNull);
    } finally {
      await dir.delete(recursive: true);
    }
  });

  test('a 32-byte account key file is reused', () async {
    final dir = await io.Directory.systemTemp.createTemp('lockin_key_plain');
    try {
      final key = List<int>.generate(32, (i) => i + 1);
      await io.File('${dir.path}/account.key').writeAsBytes(key, flush: true);
      expect(await readAccountKey(dir.path), key);
    } finally {
      await dir.delete(recursive: true);
    }
  });

  test('an unreadable account key file is left in place', () async {
    final dir = await io.Directory.systemTemp.createTemp('lockin_key_bad');
    final crypto = await EnvelopeHelper.start();
    try {
      final path = '${dir.path}/account.key';
      const junk = <int>[1, 2, 3, 4];
      await io.File(path).writeAsBytes(junk, flush: true);
      await expectLater(
        DeviceLink.loadOrCreateAccountKey(dir.path, crypto),
        throwsA(isA<StateError>()),
      );
      expect(await io.File(path).readAsBytes(), junk);
    } finally {
      await crypto.close();
      await dir.delete(recursive: true);
    }
  });
}
