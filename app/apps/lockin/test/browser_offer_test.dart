import 'package:flutter_test/flutter_test.dart';
import 'package:lockin/link/browser_offer.dart';
import 'package:lockin_proto/lockin_proto.dart';

void main() {
  test('an empty allow list offers Firefox when it is installed', () {
    final offered = browsersFromCatalog(
      catalog: _catalog(),
      allowed: const [],
      installed: {'org.mozilla.firefox'},
    );
    expect(offered.map((browser) => browser.appId), ['org.mozilla.firefox']);
  });

  test('a list that omits Firefox still omits it', () {
    final offered = browsersFromCatalog(
      catalog: _catalog(),
      allowed: const ['com.android.chrome'],
      installed: {'org.mozilla.firefox', 'com.android.chrome'},
    );
    expect(offered.map((browser) => browser.appId), ['com.android.chrome']);
  });

  test('firefoxFamilyAppIds reads Nightly from the shipped catalog', () async {
    final ids = await firefoxFamilyAppIds();
    expect(ids, contains('org.mozilla.fenix'));
    expect(ids, contains('org.mozilla.firefox'));
    expect(ids, isNot(contains('com.android.chrome')));
  });
}

BrowserCatalog _catalog() {
  return BrowserCatalog(
    entries: [
      BrowserEntry(
        id: 'firefox',
        displayName: 'Firefox',
        appIds: ['org.mozilla.firefox'],
      ),
      BrowserEntry(
        id: 'chrome',
        displayName: 'Chrome',
        appIds: ['com.android.chrome'],
      ),
    ],
  );
}
