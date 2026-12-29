import 'dart:typed_data';

import 'package:fixnum/fixnum.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:lockin/rules/active_blocks_view.dart';
import 'package:lockin/rules/present.dart';
import 'package:lockin_proto/lockin_proto.dart';

void main() {
  final discordIcon = Uint8List.fromList([1, 2, 3, 4]);

  Flow crossDeviceDiscordFlow() => Flow(
    id: 'rule-1796535660529',
    title: '',
    summary: 'Closes Discord after 90 min a day.',
    enabled: true,
    selects: [
      SelectorRef(
        extensionId: 'lockin.builtin.apps',
        kind: 'app',
        key: 'com.discord',
        label: 'Discord',
      ),
      SelectorRef(
        extensionId: 'lockin.builtin.apps',
        kind: 'app',
        key: 'discord',
        label: 'Discord',
      ),
    ],
  );

  test('flowDisplayTitle deduplicates cross-device targets and never leaks rule id', () {
    expect(flowDisplayTitle(crossDeviceDiscordFlow()), 'Discord');
    expect(flowDisplayTitle(Flow(id: 'rule-1796535660529', title: '')), 'Rule');
    expect(isGeneratedRuleId('rule-1796535660529'), isTrue);
    expect(isGeneratedRuleId('evening-prayers'), isFalse);
  });

  test('activeQuotaRows recovers cross-device Discord title and icon from legacy daemon payload', () {
    final flow = crossDeviceDiscordFlow();
    final blocks = ActiveBlocks(
      quotas: [
        ActiveQuota(
          flowId: flow.id,
          targetKey: '',
          title: flow.id,
          ruleTitle: flow.id,
          usedMs: Int64(0),
          limitMs: Int64(90 * 60000),
          remainingMs: Int64(90 * 60000),
          unit: QuotaUnit.QUOTA_UNIT_MINUTES,
          targetKind: 'rule',
        ),
      ],
    );
    final rows = activeQuotaRows(
      blocks,
      const {'discord': 'Discord'},
      0,
      icons: {'discord': discordIcon},
      flowTitles: {flow.id: flowDisplayTitle(flow)},
      flows: {flow.id: flow},
    );
    expect(rows, hasLength(1));
    expect(rows.single.title, 'Discord');
    expect(rows.single.ruleTitle, 'Discord');
    expect(rows.single.targetKey, 'discord');
    expect(rows.single.image, discordIcon);
  });

  test(
    'activeQuotaRows formats untitled multi-app quota without raw rule id',
    () {
      final multi = Flow(
        id: 'rule-1796535660530',
        title: '',
        selects: [
          SelectorRef(kind: 'app', key: 'com.discord', label: 'Discord'),
          SelectorRef(
            kind: 'app',
            key: 'com.instagram.android',
            label: 'Instagram',
          ),
        ],
      );
      final blocks = ActiveBlocks(
        quotas: [
          ActiveQuota(
            flowId: multi.id,
            targetKey: '',
            title: multi.id,
            ruleTitle: multi.id,
            limitMs: Int64(60 * 60000),
            remainingMs: Int64(30 * 60000),
            unit: QuotaUnit.QUOTA_UNIT_MINUTES,
            targetKind: 'rule',
          ),
        ],
      );
      final rows = activeQuotaRows(
        blocks,
        const {},
        0,
        flowTitles: {multi.id: flowDisplayTitle(multi)},
        flows: {multi.id: multi},
      );
      expect(rows.single.title, 'Discord & Instagram');
      expect(rows.single.ruleTitle, 'Discord & Instagram');
    },
  );

  test('activeBlockGroups and upcomingBlockRows never fall back to generated rule id', () {
    final flow = crossDeviceDiscordFlow();
    final blocks = ActiveBlocks(
      blocks: [
        ActiveBlock(
          flowId: flow.id,
          targetKey: 'discord',
          title: 'Discord',
          reason: '',
          cause: 'Daily limit reached',
          untilUnixMs: Int64(1000),
          targetKind: 'app',
        ),
      ],
      upcoming: [
        UpcomingBlock(
          flowId: flow.id,
          targetKey: '',
          title: flow.id,
          ruleTitle: flow.id,
          startsAtUnixMs: Int64(60 * 60000),
          endsAtUnixMs: Int64(120 * 60000),
          kind: 'schedule',
          targetKind: 'rule',
        ),
      ],
    );
    final titles = {flow.id: flowDisplayTitle(flow)};
    final flows = {flow.id: flow};

    final groups = activeBlockGroups(
      blocks,
      const {'discord': 'Discord'},
      icons: {'discord': discordIcon},
      flowTitles: titles,
    );
    expect(groups.single.title, 'Discord');

    final upcoming = upcomingBlockRows(
      blocks,
      const {'discord': 'Discord'},
      0,
      icons: {'discord': discordIcon},
      flowTitles: titles,
      flows: flows,
    );
    expect(upcoming.single.title, 'Discord');
    expect(upcoming.single.ruleTitle, 'Discord');
    expect(upcoming.single.image, discordIcon);
  });
}
