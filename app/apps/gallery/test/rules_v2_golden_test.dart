import 'package:alchemist/alchemist.dart';
import 'package:flutter/material.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:gallery/slides/active_blocks_slide.dart';
import 'package:gallery/slides/rule_assistant_slide.dart';
import 'package:gallery/slides/rules_v2_deck.dart';

import 'golden_slide.dart';

void main() {
  slideGolden('rules_v2_home', buildRulesV2Home());
  slideGolden('rules_v2_active_blocks', buildActiveBlocksHome());
  slideGolden(
    'rules_v2_active_blocks_screen',
    buildActiveBlocksScreen(),
    height: 1450,
  );
  slideGolden('rule_assistant_phone', buildRuleAssistantPhone());
  slideGolden(
    'rule_assistant_desktop',
    buildRuleAssistantDesktop(),
    width: 1280,
    height: 800,
  );
  slideGolden('rules_v2_new_hub', buildNewRuleHub());
  slideGolden('rules_v2_pick_target', buildPickTargetV2());
  slideGolden('rules_v2_basic_editor', buildBasicRuleEditor(), height: 1280);
  slideGolden(
    'rules_v2_list_exceptions',
    buildSiteListExceptions(),
    height: 844,
  );
  slideGolden(
    'rules_v2_basic_sliders_actions',
    buildBasicSlidersAndAlarm(),
    height: 1650,
  );
  slideGolden('rules_v2_add_block_sheet', buildAddBlockSheetPreview());
  slideGolden('rules_v2_advanced_mobile', buildAdvancedMobileCanvas());
  slideGolden('rules_v2_connect_selected', buildAdvancedConnectBlocks());
  _connectionGolden('rules_v2_connect_mobile', width: 390, height: 844);
  _connectionGolden('rules_v2_connect_desktop', width: 1280, height: 800);
  slideGolden('rules_v2_mobile_inspector', buildAdvancedMobileInspector());
  slideGolden(
    'rules_v2_inspector_condition',
    buildAdvancedConditionInspector(),
  );
  slideGolden(
    'rules_v2_advanced_desktop',
    buildAdvancedDesktopEditor(),
    width: 1280,
    height: 800,
  );
  slideGolden(
    'rules_v2_advanced_desktop_narrow',
    buildAdvancedDesktopNarrow(),
    width: 920,
    height: 800,
  );
  slideGolden(
    'rules_v2_advanced_desktop_slideover',
    buildAdvancedDesktopSlideOver(),
    width: 920,
    height: 800,
  );
  slideGolden(
    'rules_v2_advanced_code_desktop',
    buildAdvancedDesktopCodeEditor(),
    width: 1280,
    height: 800,
  );
  slideGolden(
    'rules_v2_advanced_split_desktop',
    buildAdvancedDesktopSplitEditor(),
    width: 1280,
    height: 800,
  );
  slideGolden('rules_v2_advanced_code_mobile', buildAdvancedMobileCodeEditor());
  slideGolden(
    'rules_v2_vision_thresholds_mobile',
    buildAdvancedVisionInspector(),
  );
  slideGolden(
    'rules_v2_vision_thresholds_desktop',
    buildAdvancedVisionInspector(),
    width: 1280,
    height: 800,
  );
  slideGolden('rules_v2_simulate_diff', buildSimulateImpactSheet());
  slideGolden('rules_v2_simulate_screen_watch', buildScreenWatchSimulation());
  slideGolden('rules_v2_alarm_sounds', buildAlarmSoundsScreen());
}

void _connectionGolden(
  String name, {
  required double width,
  required double height,
}) {
  goldenTest(
    name,
    fileName: name,
    pumpBeforeTest: (tester) async {
      await tester.pump();
      await tester.tap(find.byKey(const Key('flow-connect')));
      await tester.pump();
      await tester.tap(find.byKey(const Key('flow-kind-clear')));
      await tester.pump();
      await tester.pump(const Duration(milliseconds: 250));
    },
    builder: () => GoldenTestGroup(
      columns: 1,
      children: [
        GoldenTestScenario(
          name: name,
          constraints: BoxConstraints.tightFor(width: width, height: height),
          child: buildAdvancedConnectBlocks(),
        ),
      ],
    ),
  );
}
