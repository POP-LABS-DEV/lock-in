import 'dart:convert';
import 'dart:io';

import 'package:lockin_proto/lockin_proto.dart';
import 'package:test/test.dart';

void main() {
  test('catalog/browsers.json parses strictly as a BrowserCatalog', () {
    final json = jsonDecode(
      File('../../../catalog/browsers.json').readAsStringSync(),
    );
    final catalog = BrowserCatalog()..mergeFromProto3Json(json);

    final ids = catalog.entries.map((entry) => entry.id).toList();
    expect(ids.toSet(), hasLength(ids.length));
    for (final entry in catalog.entries) {
      expect(entry.appIds, isNotEmpty, reason: entry.id);
      final installable =
          entry.support != ExtensionSupport.EXTENSION_SUPPORT_NONE;
      expect(
        entry.install == InstallMethod.INSTALL_METHOD_NOT_POSSIBLE,
        !installable,
        reason: entry.id,
      );
      // Focus and Klar are privacy browsers with no extension support. Sending
      // their user to a store listing dead-ends, so they carry no install URL.
      if (!installable) {
        expect(entry.installUrl, isEmpty, reason: entry.id);
      }
    }
  });
}
