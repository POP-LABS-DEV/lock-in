import 'package:lockin_ui/lockin_ui.dart';

import '../deck_page.dart';

const _rule = BasicRuleModel(
  id: 'spoilers',
  title: 'Avoid Spoilers',
  keywords: ['spoiler', 'season finale'],
  whenKind: BasicWhenKind.always,
);

final keywordRules = <DeckPage>[
  DeckPage(
    'rules_v2_keywords_basic',
    'Keywords · Strict Block',
    (nav) => BasicRuleEditorScreen(
      initialModel: _rule,
      onBack: nav.onBack,
      onSave: (_) {},
      onAddTarget: () {},
      onSwitchToAdvanced: (_) {},
    ),
  ),
  DeckPage(
    'rules_v2_keywords_advanced',
    'Keywords · Smart Filter',
    (nav) => AdvancedFlowEditorScreen(
      initialGraph: RuleFlowGraph.fromBasicModel(
        _rule.copyWith(smartFilter: true),
      ),
      initialSelectedNodeId: 'detect_keywords',
      initiallyShowInspector: true,
      onBack: nav.onBack,
      onSave: (_) {},
    ),
  ),
];
