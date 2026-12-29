import 'package:lockin_proto/lockin_proto.dart';
import 'package:test/test.dart';

void main() {
  test('keyword selector params round-trip through SelectorRef.params', () {
    final params = KeywordSelectorParams(
      keywords: const ['casino', 'poker'],
      scanScope: KeywordScanScope.KEYWORD_SCAN_SCOPE_BROWSERS_ONLY,
      scanPackages: const ['com.chrome'],
      exemptPackages: const ['com.bank'],
    );
    final ref = keywordSelectorRef(params);
    expect(ref.extensionId, keywordExtensionId);
    expect(ref.kind, keywordSelectorKind);
    expect(ref.key, 'casino');
    expect(ref.params[keywordParamKeywords], 'casino|poker');
    expect(ref.params[keywordParamScanScope], 'browsers_only');
    expect(ref.params[keywordParamScanPackages], 'com.chrome');
    expect(ref.params[keywordParamExemptPackages], 'com.bank');
    expect(ref.params.containsKey('browserEnforcement'), isFalse);

    final decoded = keywordParamsOf(ref);
    expect(decoded.keywords, ['casino', 'poker']);
    expect(
      decoded.scanScope,
      KeywordScanScope.KEYWORD_SCAN_SCOPE_BROWSERS_ONLY,
    );
    expect(decoded.scanPackages, ['com.chrome']);
    expect(decoded.exemptPackages, ['com.bank']);
  });

  test('only explicit Smart Filter survives the selector wire round-trip', () {
    const smart =
        KeywordBrowserEnforcement.KEYWORD_BROWSER_ENFORCEMENT_SMART_FILTER;
    final ref = keywordSelectorRef(
      KeywordSelectorParams(
        keywords: const ['one', 'two'],
        browserEnforcement: smart,
      ),
    );
    expect(ref.params['browserEnforcement'], 'smart_filter');
    final decoded = keywordParamsOf(
      SelectorRef.fromBuffer(ref.writeToBuffer()),
    );
    expect(decoded.browserEnforcement, smart);
    expect(keywordSelectorRef(decoded), ref);
  });

  test('missing and unknown browser modes stay strict and emit no key', () {
    for (final value in [null, '', 'SMART_FILTER', 'smart_filter ', 'future']) {
      final params = KeywordSelectorParamsCodec.fromParams({
        'browserEnforcement': ?value,
      });
      expect(
        params.browserEnforcement,
        KeywordBrowserEnforcement.KEYWORD_BROWSER_ENFORCEMENT_STRICT_BLOCK,
      );
      expect(
        keywordSelectorRef(params).params.containsKey('browserEnforcement'),
        isFalse,
      );
    }
  });
}
