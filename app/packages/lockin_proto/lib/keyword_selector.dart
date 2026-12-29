import 'src/gen/lockin/builtin/v1/keyword.pb.dart';
import 'src/gen/lockin/extension/v1/selector.pb.dart';

const keywordExtensionId = 'lockin.builtin.keyword';
const keywordSelectorKind = 'keyword';

/// SelectorRef.params key for [KeywordSelectorParams.keywords] (pipe-joined).
const keywordParamKeywords = 'keywords';

/// SelectorRef.params key for [KeywordSelectorParams.scanScope].
const keywordParamScanScope = 'scanScope';

/// SelectorRef.params key for [KeywordSelectorParams.scanPackages] (comma-joined).
const keywordParamScanPackages = 'scanPackages';

/// SelectorRef.params key for [KeywordSelectorParams.exemptPackages] (comma-joined).
const keywordParamExemptPackages = 'exemptPackages';

/// Only this exact value opts a browser into item-level filtering.
const keywordParamBrowserEnforcement = 'browserEnforcement';
const keywordSmartFilter = 'smart_filter';

extension KeywordBrowserEnforcementWire on KeywordBrowserEnforcement {
  bool get isSmartFilter =>
      this ==
      KeywordBrowserEnforcement.KEYWORD_BROWSER_ENFORCEMENT_SMART_FILTER;

  static KeywordBrowserEnforcement parse(Object? wire) =>
      wire == keywordSmartFilter
      ? KeywordBrowserEnforcement.KEYWORD_BROWSER_ENFORCEMENT_SMART_FILTER
      : KeywordBrowserEnforcement.KEYWORD_BROWSER_ENFORCEMENT_STRICT_BLOCK;
}

extension KeywordScanScopeWire on KeywordScanScope {
  /// Value stored in SelectorRef.params[scanScope]. Matches Rust/Kotlin readers.
  String get wireName => switch (this) {
    KeywordScanScope.KEYWORD_SCAN_SCOPE_BROWSERS_ONLY => 'browsers_only',
    KeywordScanScope.KEYWORD_SCAN_SCOPE_SELECTED_PACKAGES_ONLY =>
      'selected_packages_only',
    _ => 'all_except_exempt',
  };

  static KeywordScanScope parse(String? wire) => switch (wire) {
    'browsers_only' => KeywordScanScope.KEYWORD_SCAN_SCOPE_BROWSERS_ONLY,
    'selected_packages_only' =>
      KeywordScanScope.KEYWORD_SCAN_SCOPE_SELECTED_PACKAGES_ONLY,
    _ => KeywordScanScope.KEYWORD_SCAN_SCOPE_ALL_EXCEPT_EXEMPT,
  };
}

extension KeywordSelectorParamsCodec on KeywordSelectorParams {
  /// Encode into SelectorRef.params entries (existing string-map wire shape).
  Iterable<MapEntry<String, String>> toParamEntries() sync* {
    yield MapEntry(keywordParamKeywords, keywords.join('|'));
    yield MapEntry(keywordParamScanScope, scanScope.wireName);
    yield MapEntry(keywordParamScanPackages, scanPackages.join(','));
    yield MapEntry(keywordParamExemptPackages, exemptPackages.join(','));
    if (browserEnforcement.isSmartFilter) {
      yield const MapEntry(keywordParamBrowserEnforcement, keywordSmartFilter);
    }
  }

  static KeywordSelectorParams fromParams(Map<String, String> params) {
    return KeywordSelectorParams(
      keywords: _splitPipe(params[keywordParamKeywords]),
      scanScope: KeywordScanScopeWire.parse(params[keywordParamScanScope]),
      scanPackages: _splitComma(params[keywordParamScanPackages]),
      exemptPackages: _splitComma(params[keywordParamExemptPackages]),
      browserEnforcement: KeywordBrowserEnforcementWire.parse(
        params[keywordParamBrowserEnforcement],
      ),
    );
  }
}

SelectorRef keywordSelectorRef(KeywordSelectorParams params) {
  final terms = params.keywords;
  final preview = terms.take(3).join(', ');
  final suffix = terms.length > 3 ? '...' : '';
  return SelectorRef(
    extensionId: keywordExtensionId,
    kind: keywordSelectorKind,
    key: terms.isEmpty ? '' : terms.first,
    label: 'Keywords: $preview$suffix',
    params: params.toParamEntries(),
  );
}

bool isKeywordSelector(SelectorRef s) =>
    s.extensionId == keywordExtensionId && s.kind == keywordSelectorKind;

KeywordSelectorParams keywordParamsOf(SelectorRef s) =>
    KeywordSelectorParamsCodec.fromParams(Map<String, String>.from(s.params));

List<String> _splitPipe(String? raw) =>
    (raw == null || raw.isEmpty) ? const [] : raw.split('|');

List<String> _splitComma(String? raw) => (raw == null || raw.isEmpty)
    ? const []
    : raw.split(',').where((s) => s.isNotEmpty).toList();
