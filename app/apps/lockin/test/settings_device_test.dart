import 'fakes/repo_fakes.dart';

import 'package:fixnum/fixnum.dart';
import 'package:flutter/material.dart';
import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:lockin/data/commitment_repo.dart';
import 'package:lockin/data/edit_result.dart';
import 'package:lockin/data/providers.dart';
import 'package:lockin/device/app_lock.dart';
import 'package:lockin/main.dart';
import 'package:lockin/settings/clock.dart';
import 'package:lockin_enforcer/lockin_enforcer.dart';
import 'package:lockin_proto/lockin_proto.dart';

void main() {
  testWidgets('settings rows open account and request the browser role', (
    tester,
  ) async {
    final devices = CountingDeviceRepo()
      ..current = DeviceState(
        browserRoleHeld: false,
        provisioning: ProvisioningStatus(deviceOwner: true),
      ).writeToBuffer();
    final commitments = FakeCommitmentRepo()
      ..current = Commitment(
        activeLevelId: 'on',
        levels: [
          CommitmentLevel(
            id: 'on',
            title: 'On',
            rank: 2,
            protections: Protections(
              android: AndroidProtections(
                guardSettings: true,
                freezeInstalls: true,
              ),
            ),
          ),
        ],
      ).writeToBuffer();
    await _pump(
      tester,
      devices: devices,
      commitments: commitments,
      now: () => 0,
    );

    await tester.tap(find.text('Settings'));
    await tester.pumpAndSettle();

    expect(find.text('Device Protection'), findsOneWidget);
    expect(find.text('Protection Health'), findsOneWidget);
    expect(find.text('Blocking Defaults'), findsOneWidget);
    expect(find.text('VPN Upstreams'), findsOneWidget);
    expect(find.text('Browsers and Links'), findsOneWidget);
    expect(find.text('Buddy'), findsWidgets);
    await tester.scrollUntilVisible(
      find.text('Other Devices'),
      300,
      scrollable: find.byType(Scrollable).first,
    );
    expect(find.text('Account'), findsOneWidget);
    expect(find.text('Other Devices'), findsOneWidget);
    await tester.drag(find.byType(Scrollable).first, const Offset(0, 600));
    await tester.pumpAndSettle();
    expect(find.text('Not the default browser'), findsWidgets);
    expect(find.text('2 on'), findsOneWidget);

    await tester.ensureVisible(find.text('Browsers and Links'));
    await tester.tap(find.text('Browsers and Links'));
    await tester.pumpAndSettle();
    await tester.tap(find.text('Default browser'));
    await tester.pumpAndSettle();
    expect(devices.browserCalls, 1);

    await tester.tap(find.byIcon(Icons.arrow_back_rounded));
    await tester.pumpAndSettle();

    await tester.scrollUntilVisible(
      find.text('Account'),
      300,
      scrollable: find.byType(Scrollable).first,
    );
    await tester.tap(find.text('Account'));
    await tester.pumpAndSettle();
    expect(find.text('No relay session'), findsOneWidget);

    await tester.tap(find.byIcon(Icons.arrow_back_rounded));
    await tester.pumpAndSettle();
    await tester.drag(find.byType(Scrollable).first, const Offset(0, 600));
    await tester.pumpAndSettle();
    expect(find.text('Browsers and Links'), findsOneWidget);
  });

  testWidgets('turn off waits out the delay before it can finish', (
    tester,
  ) async {
    var now = 1_700_000_000_000;
    final devices = FakeDeviceRepo()
      ..current = DeviceState(
        provisioning: ProvisioningStatus(deviceOwner: true),
      ).writeToBuffer();
    final commitments = FakeCommitmentRepo()
      ..current = Commitment(
        activeLevelId: 'device-lock',
        levels: [
          CommitmentLevel(id: 'off', title: 'Off'),
          CommitmentLevel(
            id: 'device-lock',
            title: 'Device lock',
            rank: 1,
            lowerDelayMinutes: 1,
            protections: Protections(
              android: AndroidProtections(guardSettings: true),
            ),
          ),
        ],
      ).writeToBuffer();
    commitments.onRequestOff =
        (
          passphrase,
          grant,
          buddyLinked,
          nowUnixMs, {
          sentence = '',
          trustedSecret = '',
          typed = '',
          utcOffsetMinutes = 0,
          routeId = '',
          targetLevelId = '',
        }) async {
          final next = Commitment.fromBuffer(commitments.current).deepCopy()
            ..pending = PendingLowering(
              toLevelId: 'off',
              requestedAtUnixMs: Int64(nowUnixMs),
              eligibleAtUnixMs: Int64(nowUnixMs + 60 * 1000),
            );
          commitments.current = next.writeToBuffer();
          return const EditResult.ok();
        };
    commitments.onCompleteLower = (nowUnixMs) async {
      final commitment = Commitment.fromBuffer(commitments.current);
      if (!commitment.hasPending()) {
        return const EditResult.refused('nothing_pending');
      }
      if (nowUnixMs < commitment.pending.eligibleAtUnixMs.toInt()) {
        return const EditResult.refused('not_eligible');
      }
      final toLevelId = commitment.pending.toLevelId;
      final next = commitment.deepCopy()
        ..activeLevelId = toLevelId
        ..clearPending();
      commitments.current = next.writeToBuffer();
      return const EditResult.ok();
    };
    await _pump(
      tester,
      devices: devices,
      commitments: commitments,
      now: () => now,
    );

    await tester.tap(find.text('Settings'));
    await tester.pumpAndSettle();
    await _openTurnOff(tester);

    expect(find.text('Turning it off takes a 1 minute wait.'), findsOneWidget);
    await tester.tap(find.widgetWithText(FilledButton, 'Start the wait'));
    await tester.pump();
    await tester.pump();

    expect(find.text('1 minute left'), findsWidgets);
    now += 2000;
    await tester.pump(const Duration(seconds: 1));
    expect(find.text('58 seconds left'), findsWidgets);

    now += 58000;
    await tester.pump(const Duration(seconds: 1));
    expect(find.text('The wait is over.'), findsWidgets);
    await tester.tap(find.widgetWithText(FilledButton, 'Turn it off now'));
    await tester.pump();
    await tester.pump();

    final next = Commitment.fromBuffer(commitments.current);
    expect(next.activeLevelId, 'off');
    expect(next.hasPending(), isFalse);
    expect(find.text('Protection is off'), findsOneWidget);
  });

  testWidgets('setup still offers the wait chips', (tester) async {
    await _pump(
      tester,
      devices: FakeDeviceRepo()..current = DeviceState().writeToBuffer(),
      commitments: FakeCommitmentRepo()
        ..current = deviceCommitment().writeToBuffer(),
      now: () => 1_700_000_000_000,
    );
    await tester.tap(find.text('Settings'));
    await tester.pumpAndSettle();
    await tester.tap(find.text('Device Protection'));
    await tester.pumpAndSettle();
    await tester.tap(find.widgetWithText(FilledButton, 'Turn On Protection'));
    await tester.pumpAndSettle();
    // Slider ticks (9 options → ends + 25/50/75%) plus the selected title.
    expect(find.text('None'), findsWidgets);
    expect(find.text('15 min'), findsWidgets);
    expect(find.text('1 hour'), findsWidgets);
    expect(find.text('4 hours'), findsWidgets);
    expect(find.text('1 day'), findsWidgets);
    expect(find.text('None – 1 day'), findsOneWidget);
  });

  testWidgets(
    'turn off shows the custom text sentence and completes in one press',
    (tester) async {
      const targetSentence = 'I am choosing to pause my focus commitment now.';
      final devices = FakeDeviceRepo()
        ..current = DeviceState(
          provisioning: ProvisioningStatus(deviceOwner: true),
        ).writeToBuffer();
      final commitments = FakeCommitmentRepo()
        ..current = Commitment(
          activeLevelId: 'device-lock',
          levels: [
            CommitmentLevel(id: 'off', title: 'Off'),
            CommitmentLevel(
              id: 'device-lock',
              title: 'Device lock',
              rank: 1,
              lowerDelayMinutes: 0,
              unlock: BarrierStack(
                routes: [
                  UnlockRoute(
                    id: 'way-1',
                    steps: [
                      UnlockPath(
                        id: 'way-1.phrase',
                        phrase: PhrasePath(phrase: targetSentence),
                      ),
                    ],
                  ),
                ],
              ),
              protections: Protections(
                android: AndroidProtections(guardSettings: true),
              ),
            ),
          ],
        ).writeToBuffer();
      var submittedSentence = '';
      commitments.onRequestOff =
          (
            passphrase,
            grant,
            buddyLinked,
            nowUnixMs, {
            sentence = '',
            trustedSecret = '',
            typed = '',
            utcOffsetMinutes = 0,
            routeId = '',
            targetLevelId = '',
          }) async {
            submittedSentence = sentence;
            if (sentence != targetSentence) {
              return const EditResult.refused('wrong_sentence');
            }
            // A zero wait turns protection off in this call. The screen
            // reloads that commitment instead of leaving a pending lower.
            final next = Commitment.fromBuffer(commitments.current).deepCopy()
              ..activeLevelId = 'off'
              ..clearPending();
            commitments.current = next.writeToBuffer();
            return const EditResult.ok();
          };
      commitments.onCompleteLower = (nowUnixMs) async {
        final next = Commitment.fromBuffer(commitments.current).deepCopy()
          ..activeLevelId = 'off'
          ..clearPending();
        commitments.current = next.writeToBuffer();
        return const EditResult.ok();
      };

      await _pump(
        tester,
        devices: devices,
        commitments: commitments,
        now: () => 1_700_000_000_000,
      );

      await tester.tap(find.text('Settings'));
      await tester.pumpAndSettle();
      await _openTurnOff(tester);

      // The exact sentence to type is displayed on the screen.
      final sentence = find.byKey(const Key('sentence-challenge'));
      expect(sentence, findsOneWidget);
      final sentenceField = find.descendant(
        of: sentence,
        matching: find.byType(TextField),
      );
      final sentenceText = tester.widget<TextField>(sentenceField);
      expect(
        sentenceText.controller!
            .buildTextSpan(
              context: tester.element(sentenceField),
              style: const TextStyle(),
              withComposing: false,
            )
            .toPlainText(),
        targetSentence,
      );

      // Typing the sentence enables the primary button directly without tapping 'Check' first.
      // Each keystroke adds one character. The grey tail is not part of the field.
      await tester.showKeyboard(sentenceField);
      var typed = '';
      for (var i = 0; i < targetSentence.length; i++) {
        typed = targetSentence.substring(0, i + 1);
        tester.testTextInput.updateEditingValue(
          TextEditingValue(
            text: typed,
            selection: TextSelection.collapsed(offset: typed.length),
          ),
        );
        await tester.pump();
      }

      await tester.tap(
        find.widgetWithText(FilledButton, 'Turn protection off'),
      );
      await tester.pumpAndSettle();

      expect(submittedSentence, targetSentence);
      expect(find.text('Protection is off'), findsOneWidget);
    },
  );

  testWidgets('lock app with device lock toggles on from device protection', (
    tester,
  ) async {
    appLockEnabled.value = false;
    addTearDown(() => appLockEnabled.value = false);
    await _pump(
      tester,
      devices: FakeDeviceRepo()..current = DeviceState().writeToBuffer(),
      commitments: FakeCommitmentRepo()
        ..current = deviceCommitment().writeToBuffer(),
      now: () => 1_700_000_000_000,
    );

    await tester.tap(find.text('Settings'));
    await tester.pumpAndSettle();
    await tester.tap(find.text('Device Protection'));
    await tester.pumpAndSettle();

    expect(find.text('Lock App With Device Lock'), findsOneWidget);
    expect(appLockEnabled.value, isFalse);

    await tester.tap(find.text('Lock App With Device Lock'));
    await tester.pumpAndSettle();
    expect(appLockEnabled.value, isTrue);

    await tester.tap(find.text('Lock App With Device Lock'));
    await tester.pumpAndSettle();
    expect(appLockEnabled.value, isFalse);
  });
}

class CountingDeviceRepo extends FakeDeviceRepo {
  int browserCalls = 0;

  @override
  Future<EditResult> requestBrowserRole() async {
    browserCalls += 1;
    return super.requestBrowserRole();
  }
}

Future<void> _openTurnOff(WidgetTester tester) async {
  await tester.tap(find.text('Device Protection'));
  await tester.pumpAndSettle();
  await tester.tap(find.text('Turn protection off'));
  await tester.pumpAndSettle();
}

Future<void> _pump(
  WidgetTester tester, {
  required FakeDeviceRepo devices,
  required FakeCommitmentRepo commitments,
  required int Function() now,
}) async {
  await tester.binding.setSurfaceSize(const Size(800, 1800));
  addTearDown(() => tester.binding.setSurfaceSize(null));
  await tester.pumpWidget(
    ProviderScope(
      overrides: [
        enforcerProvider.overrideWithValue(Enforcer()),
        deviceRepoProvider.overrideWithValue(devices),
        commitmentRepoProvider.overrideWithValue(commitments),
        settingsClockProvider.overrideWithValue(now),
      ],
      child: const LockinApp(),
    ),
  );
  await tester.pumpAndSettle();
}
