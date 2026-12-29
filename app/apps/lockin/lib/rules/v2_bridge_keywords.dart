import 'package:lockin_proto/lockin_proto.dart';
import 'package:lockin_ui/lockin_ui.dart';

// Each selector owns its words, browser response and native scan scope. Even
// two lists with the same first word may have different responses.
List<KeywordSelectorParams> keywordLists(Flow flow) => [
  for (final selector in flow.selects)
    if (selector.kind == keywordSelectorKind) _readKeywords(selector),
];

KeywordSelectorParams _readKeywords(SelectorRef selector) {
  final params = isKeywordSelector(selector)
      ? keywordParamsOf(selector)
      : KeywordSelectorParams();
  params.keywords.removeWhere((word) => word.isEmpty);
  // Older keyword selectors stored just the key.
  if (params.keywords.isEmpty && selector.key.isNotEmpty) {
    params.keywords.add(selector.key);
  }
  return params;
}

String editorScanScope(KeywordScanScope? scope) => switch (scope) {
  KeywordScanScope.KEYWORD_SCAN_SCOPE_SELECTED_PACKAGES_ONLY => 'onlyListed',
  KeywordScanScope.KEYWORD_SCAN_SCOPE_BROWSERS_ONLY => 'browsersOnly',
  _ => 'allExceptExempt',
};

SelectorRef editorKeywordSelector({
  required List<String> words,
  required bool smartFilter,
  required Object? scanScope,
  required List<String> scanPackages,
  required List<String> exemptPackages,
}) => keywordSelectorRef(
  KeywordSelectorParams(
    keywords: words,
    browserEnforcement: smartFilter
        ? KeywordBrowserEnforcement.KEYWORD_BROWSER_ENFORCEMENT_SMART_FILTER
        : KeywordBrowserEnforcement.KEYWORD_BROWSER_ENFORCEMENT_STRICT_BLOCK,
    scanScope: switch (scanScope) {
      'onlyListed' =>
        KeywordScanScope.KEYWORD_SCAN_SCOPE_SELECTED_PACKAGES_ONLY,
      'browsersOnly' => KeywordScanScope.KEYWORD_SCAN_SCOPE_BROWSERS_ONLY,
      _ => KeywordScanScope.KEYWORD_SCAN_SCOPE_ALL_EXCEPT_EXEMPT,
    },
    scanPackages: scanPackages,
    exemptPackages: exemptPackages,
  ),
);

FlowNode keywordNode(String id, KeywordSelectorParams list) {
  final words = list.keywords;
  return FlowNode(
    id: id,
    category: FlowNodeCategory.detect,
    kind: FlowNodeKind.keywords,
    title: 'Keywords',
    summary: words.length <= 3 ? words.join(', ') : '${words.length} keywords',
    params: {
      'keywords': words.toList(),
      if (list.browserEnforcement.isSmartFilter)
        keywordParamBrowserEnforcement: keywordSmartFilter,
      'scanScope': editorScanScope(list.scanScope),
      'scanPackages': list.scanPackages.toList(),
      'exemptPackages': list.exemptPackages.toList(),
    },
  );
}

/// Layout can be saved before a protected change is approved. It only owns
/// node IDs and wiring, never the list, scope or browser response. If the
/// number of lists changed, rebuild from the compiled flow instead.
List<FlowNode>? restoreKeywordNodes(
  List<FlowNode> nodes,
  List<KeywordSelectorParams> lists,
) {
  var index = 0;
  final restored = <FlowNode>[];
  for (final node in nodes) {
    if (node.kind != FlowNodeKind.keywords || node.disabled) {
      restored.add(node);
    } else if (node.params['keywords'] case []) {
      // The editor can save an unconfigured placeholder without a selector.
      restored.add(keywordNode(node.id, KeywordSelectorParams()));
    } else {
      if (index == lists.length) return null;
      restored.add(keywordNode(node.id, lists[index++]));
    }
  }
  return index == lists.length ? restored : null;
}
