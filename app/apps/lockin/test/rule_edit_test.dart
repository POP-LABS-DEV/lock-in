import 'fakes/repo_fakes.dart';

import 'dart:typed_data';

import 'package:flutter/material.dart' hide Flow;
import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:lockin/data/device_repo.dart';
import 'package:lockin/data/edit_result.dart';
import 'package:lockin/data/policy_repo.dart';
import 'package:lockin/data/providers.dart';
import 'package:lockin/main.dart';
import 'package:lockin/rules/present.dart';
import 'package:lockin/rules/save_flow.dart';
import 'package:lockin/rules/stored_save.dart';
import 'package:lockin_proto/lockin_proto.dart';
import 'package:lockin_ui/lockin_ui.dart';

void main() {
  test('ruleCardFromFlow separates rule name from auto summary', () {
    final autoNamed = Flow(
      id: 'auto-1',
      title: 'Instagram is blocked from 9:00 pm to 7:00 am.',
      summary: 'Instagram is blocked from 9:00 pm to 7:00 am.',
      enabled: true,
      selects: [
        SelectorRef(
          extensionId: 'lockin.builtin.apps',
          kind: 'app',
          key: 'com.instagram.android',
          label: 'Instagram',
        ),
      ],
    );
    final autoCard = ruleCardFromFlow(autoNamed, PolicyBundle());
    expect(autoCard.title, 'Instagram');
    expect(autoCard.summary, 'Instagram is blocked from 9:00 pm to 7:00 am.');
    expect(draftFromFlow(autoNamed).title, isEmpty);

    final customNamed = autoNamed.deepCopy()..title = 'Evening Lockout';
    final customCard = ruleCardFromFlow(customNamed, PolicyBundle());
    expect(customCard.title, 'Evening Lockout');
    expect(customCard.summary, 'Instagram is blocked from 9:00 pm to 7:00 am.');
    expect(draftFromFlow(customNamed).title, 'Evening Lockout');
  });

  test('stopMedia on a block does not clear the block oneof', () {
    final stored = Flow(
      id: 'rule-media',
      summary: 'Media stays.',
      respond: ResponseLadder(
        steps: [
          ResponseStep(
            fromAttempt: 1,
            block: BlockAction(stopMedia: false, abandonAudioFocus: false),
          ),
        ],
      ),
    );
    final loaded = draftFromFlow(stored);
    final edited = RuleDraft(
      id: loaded.id,
      summary: loaded.summary,
      when: loaded.when,
      action: loaded.action,
      stopMedia: true,
      abandonAudioFocus: true,
      lockoutMinutes: loaded.lockoutMinutes,
      suspendPackage: loaded.suspendPackage,
      lockoutRestOfDay: loaded.lockoutRestOfDay,
    );
    final saved = flowFromStored(stored, edited);
    final step = saved.respond.steps.single;
    expect(step.hasBlock(), isTrue);
    expect(step.hasStopMedia(), isFalse);
    expect(step.block.stopMedia, isTrue);
    expect(step.block.abandonAudioFocus, isTrue);
    expect(storedHeldAction(saved), isNull);
    expect(draftFromFlow(saved).stopMedia, isTrue);
    expect(draftFromFlow(saved).abandonAudioFocus, isTrue);
  });

  test('warn and legacy stopMedia steps are editable phone actions', () {
    final warn = Flow(
      id: 'rule-warn',
      summary: 'Warn',
      respond: ResponseLadder(
        steps: [ResponseStep(fromAttempt: 1, warn: WarnAction())],
      ),
    );
    expect(storedHeldAction(warn), isNull);
    expect(draftFromFlow(warn).action, 'notify');

    final legacy = Flow(
      id: 'rule-legacy-media',
      summary: 'Legacy media',
      respond: ResponseLadder(
        steps: [
          ResponseStep(
            fromAttempt: 1,
            stopMedia: StopMediaAction(abandonFocus: true),
          ),
        ],
      ),
    );
    expect(storedHeldAction(legacy), isNull);
    final legacyDraft = draftFromFlow(legacy);
    expect(legacyDraft.action, 'launch');
    expect(legacyDraft.stopMedia, isTrue);
    expect(legacyDraft.abandonAudioFocus, isTrue);

    final repaired = flowFromStored(legacy, legacyDraft);
    expect(repaired.respond.steps.single.hasBlock(), isTrue);
    expect(repaired.respond.steps.single.hasStopMedia(), isFalse);
    expect(repaired.respond.steps.single.block.stopMedia, isTrue);
    expect(repaired.respond.steps.single.block.abandonAudioFocus, isTrue);
  });

  test('close keeps lockoutMinutes and suspendPackage', () {
    final flow = flowFromDraft(
      const RuleDraft(
        action: 'close',
        lockoutMinutes: 30,
        suspendPackage: true,
        stopMedia: true,
      ),
    );
    final step = flow.respond.steps.single;
    expect(step.hasBlock(), isTrue);
    expect(step.block.dismiss, isTrue);
    expect(step.block.lockoutMinutes, 30);
    expect(step.block.suspendPackage, isTrue);
    expect(step.block.stopMedia, isTrue);
    expect(step.hasStopMedia(), isFalse);

    final back = draftFromFlow(flow);
    expect(back.action, 'close');
    expect(back.lockoutMinutes, 30);
    expect(back.suspendPackage, isTrue);
    expect(back.stopMedia, isTrue);
    expect(storedLockoutEditable(flow), isTrue);
  });

  testWidgets('home is the rules screen with only Night and Profiles rows', (
    tester,
  ) async {
    await _pump(tester, FakePolicyRepo());

    expect(find.text('Create rule'), findsOneWidget);
    expect(find.text('Night'), findsOneWidget);
    expect(find.text('Profiles'), findsOneWidget);
    expect(find.text('Draft from a sentence'), findsNothing);
    expect(find.text('Alarms'), findsNothing);
    expect(find.text('Blocking'), findsNothing);
  });

  testWidgets(
    'Create rule opens New Rule Hub with Draft, Basic, Advanced, and installed-extension templates',
    (tester) async {
      final repo = FakePolicyRepo()
        ..bundle = PolicyBundle(
          extensions: [
            InstalledExtension(
              manifest: ExtensionManifest(id: 'lock-in.extension.driving'),
            ),
          ],
        ).writeToBuffer();
      await _pump(tester, repo);

      await tester.tap(find.text('Create rule'));
      await tester.pumpAndSettle();

      expect(find.text('Draft From a Sentence'), findsOneWidget);
      expect(find.text('Basic Rule'), findsOneWidget);
      expect(find.text('Advanced Flow'), findsOneWidget);
      await tester.scrollUntilVisible(
        find.text('Speeding Lockout'),
        200,
        scrollable: find.byType(Scrollable).first,
      );
      expect(find.text('Speeding Lockout'), findsOneWidget);
      expect(find.text('Download Guard'), findsNothing);
    },
  );

  testWidgets('saving a Basic block rule with no targets does not write', (
    tester,
  ) async {
    final repo = FakePolicyRepo();
    await _pump(tester, repo);

    await tester.tap(find.text('Create rule'));
    await tester.pumpAndSettle();
    await tester.tap(find.text('Basic Rule'));
    await tester.pumpAndSettle();

    await tester.tap(find.text('Save Rule'));
    await tester.pumpAndSettle();

    expect(
      find.text('Pick an app first, or switch action to Ring Alarm.'),
      findsOneWidget,
    );
    expect(PolicyBundle.fromBuffer(repo.bundle).flows, isEmpty);
  });

  testWidgets('picking an installed app in Basic editor writes that flow', (
    tester,
  ) async {
    final repo = FakePolicyRepo();
    final devices = FakeDeviceRepo()
      ..apps = InstalledApps(
        apps: [
          InstalledApp(
            packageName: 'com.google.android.youtube',
            label: 'YouTube',
          ),
        ],
      ).writeToBuffer();
    await _pump(tester, repo, devices: devices);

    await tester.tap(find.text('Create rule'));
    await tester.pumpAndSettle();
    await tester.tap(find.text('Basic Rule'));
    await tester.pumpAndSettle();

    await tester.tap(find.text('+ Add').first);
    await tester.pumpAndSettle();
    await tester.tap(find.text('YouTube'));
    await tester.pumpAndSettle();
    await tester.tap(find.text('Save 1 target'));
    await tester.pumpAndSettle();

    await tester.tap(find.text('Save Rule'));
    await tester.pumpAndSettle();

    final saved = PolicyBundle.fromBuffer(repo.bundle).flows.single;
    expect(saved.selects.single.key, 'com.google.android.youtube');
    expect(saved.respond.steps.single.hasBlock(), isTrue);
  });

  testWidgets(
    'Basic Ring Alarm rule saves without app targets and shows clean alarm sound picker',
    (tester) async {
      final repo = FakePolicyRepo();
      await _pump(tester, repo);

      await tester.tap(find.text('Create rule'));
      await tester.pumpAndSettle();
      await tester.tap(find.text('Basic Rule'));
      await tester.pumpAndSettle();

      final alarmChip = find.text('Ring Alarm');
      await tester.scrollUntilVisible(
        alarmChip,
        200,
        scrollable: find.byType(Scrollable).first,
      );
      await tester.ensureVisible(alarmChip);
      await tester.pumpAndSettle();
      await tester.tap(alarmChip);
      await tester.pumpAndSettle();

      expect(find.text('ALARM SOUND'), findsOneWidget);
      expect(find.text('Protected Audio'), findsNothing);
      await tester.tap(find.text('Save Rule'));
      await tester.pumpAndSettle();

      final saved = PolicyBundle.fromBuffer(repo.bundle).flows.single;
      expect(saved.selects, isEmpty);
      expect(saved.respond.steps.single.hasAlarm(), isTrue);
      expect(find.text('Alarm'), findsWidgets);
    },
  );

  testWidgets('delete rule removes the saved flow', (tester) async {
    final repo = FakePolicyRepo()
      ..bundle = PolicyBundle(
        flows: [
          Flow(
            id: 'r-del',
            title: 'YouTube Lock',
            summary: 'YouTube is blocked.',
            enabled: true,
            selects: [
              SelectorRef(
                extensionId: 'lockin.builtin.apps',
                kind: 'app',
                key: 'com.google.android.youtube',
                label: 'YouTube',
              ),
            ],
            respond: ResponseLadder(
              steps: [ResponseStep(fromAttempt: 1, block: BlockAction())],
            ),
          ),
        ],
      ).writeToBuffer();
    await _pump(tester, repo);

    await tester.scrollUntilVisible(
      find.text('YouTube Lock'),
      200,
      scrollable: find.byType(Scrollable).first,
    );
    await tester.tap(find.text('YouTube Lock'));
    await tester.pumpAndSettle();

    final deleteBtn = find.text('Delete Rule');
    await tester.scrollUntilVisible(
      deleteBtn,
      200,
      scrollable: find.byType(Scrollable).first,
    );
    await tester.ensureVisible(deleteBtn);
    await tester.pumpAndSettle();
    await tester.tap(deleteBtn);
    await tester.pumpAndSettle();

    expect(PolicyBundle.fromBuffer(repo.bundle).flows, isEmpty);
  });

  testWidgets('loosening a protected rule opens the ease challenge', (
    tester,
  ) async {
    final repo = _GatedPolicyRepo()
      ..bundle = PolicyBundle(
        flows: [
          Flow(
            id: 'r-locked',
            title: 'Protected Rule',
            summary: 'YouTube is blocked.',
            enabled: true,
            selects: [
              SelectorRef(
                extensionId: 'lockin.builtin.apps',
                kind: 'app',
                key: 'com.google.android.youtube',
                label: 'YouTube',
              ),
            ],
            respond: ResponseLadder(
              steps: [ResponseStep(fromAttempt: 1, block: BlockAction())],
            ),
          ),
        ],
      ).writeToBuffer();
    await _pump(tester, repo);

    await tester.scrollUntilVisible(
      find.text('Protected Rule'),
      200,
      scrollable: find.byType(Scrollable).first,
    );
    await tester.tap(find.text('Protected Rule'));
    await tester.pumpAndSettle();

    await tester.tap(find.text('Save Rule'));
    await tester.pumpAndSettle();

    expect(repo.flowApplies, 1);
  });

  testWidgets(
    'opening Driving Advanced Flow template and saving persists PunishmentBranches',
    (tester) async {
      final repo = FakePolicyRepo()
        ..bundle = PolicyBundle(
          extensions: [
            InstalledExtension(
              manifest: ExtensionManifest(id: 'lock-in.extension.driving'),
            ),
          ],
        ).writeToBuffer();
      await _pump(tester, repo);

      await tester.tap(find.text('Create rule'));
      await tester.pumpAndSettle();
      await tester.scrollUntilVisible(
        find.text('Speeding Lockout'),
        200,
        scrollable: find.byType(Scrollable).first,
      );
      await tester.ensureVisible(find.text('Speeding Lockout'));
      await tester.pumpAndSettle();
      await tester.tap(find.text('Speeding Lockout'));
      await tester.pumpAndSettle();

      expect(find.byType(AdvancedFlowEditorScreen), findsOneWidget);
      await tester.tap(find.text('Save'));
      await tester.pumpAndSettle();

      final saved = PolicyBundle.fromBuffer(repo.bundle).flows.single;
      expect(saved.hasDrivingConfig(), isTrue);
      expect(saved.punishments, hasLength(2));
      expect(find.text('Flow'), findsOneWidget);
    },
  );
}

class _GatedPolicyRepo extends FakePolicyRepo {
  @override
  Future<EditResult> applyFlow(Uint8List flow, {bool remove = false}) async {
    flowApplies += 1;
    return const EditResult.challenge(
      'ch-1',
      'passphrase',
      'Enter your passphrase.',
    );
  }
}

Future<void> _pump(
  WidgetTester tester,
  PolicyRepo repo, {
  DeviceRepo? devices,
}) {
  tester.view.physicalSize = const Size(1080, 2400);
  tester.view.devicePixelRatio = 2.625;
  addTearDown(tester.view.reset);
  return tester
      .pumpWidget(
        ProviderScope(
          overrides: [
            policyRepoProvider.overrideWithValue(repo),
            commitmentRepoProvider.overrideWithValue(FakeCommitmentRepo()),
            deviceRepoProvider.overrideWithValue(devices ?? FakeDeviceRepo()),
            healthRepoProvider.overrideWithValue(FakeHealthRepo()),
            linkRepoProvider.overrideWithValue(FakeLinkRepo()),
            networkRepoProvider.overrideWithValue(FakeNetworkRepo()),
            powerRepoProvider.overrideWithValue(FakePowerRepo()),
          ],
          child: const LockinApp(),
        ),
      )
      .then((_) => tester.pumpAndSettle());
}
