import 'dart:typed_data';

import 'fakes/repo_fakes.dart';

import 'package:fixnum/fixnum.dart';
import 'package:flutter/material.dart';
import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:lockin/data/commitment_repo.dart';
import 'package:lockin/data/edit_result.dart';
import 'package:lockin/data/providers.dart';
import 'package:lockin/device/protect_page.dart';
import 'package:lockin/device/remembered_setup.dart';
import 'package:lockin/settings/clock.dart';
import 'package:lockin_proto/lockin_proto.dart';
import 'package:lockin_ui/lockin_ui.dart';

void main() {
  test('a fresh phone keeps the 1 hour default', () {
    expect(rememberedSetup(deviceCommitment()), isNull);
  });

  test('the last ways and wait are filled, and the passphrase text is not', () {
    final commitment = deviceCommitment();
    _level(commitment)
      ..lowerDelayMinutes = 240
      ..unlock = BarrierStack(
        routes: [
          UnlockRoute(
            id: 'way-1',
            steps: [
              UnlockPath(
                id: 'way-1.passphrase',
                window: WindowPath(
                  windows: [
                    WeeklyWindow(
                      days: [
                        DayOfWeek.DAY_OF_WEEK_SATURDAY,
                        DayOfWeek.DAY_OF_WEEK_SUNDAY,
                      ],
                      startMinute: 10 * 60,
                      endMinute: 14 * 60,
                    ),
                  ],
                  password: PasswordPath(hash: [1, 2, 3]),
                ),
              ),
              UnlockPath(
                id: 'way-1.phrase',
                phrase: PhrasePath(phrase: 'I am choosing to wait'),
              ),
            ],
          ),
          UnlockRoute(
            id: 'way-2',
            steps: [
              UnlockPath(
                id: 'way-2.typed',
                typedText: TypedTextPath(random: true, length: 100),
              ),
              UnlockPath(id: 'way-2.biometric', biometric: BiometricPath()),
            ],
          ),
        ],
      );
    final setup = rememberedSetup(commitment)!;
    expect(setup.delayId, '240');
    expect(setup.ways, hasLength(2));
    final first = setup.ways.first;
    expect(first.passphrase, isTrue);
    expect(first.pass.text, isEmpty);
    expect(first.passAgain.text, isEmpty);
    expect(first.sentence, isTrue);
    expect(first.sentenceText.text, 'I am choosing to wait');
    expect(first.passphraseWindow, isTrue);
    expect(first.passStart, 10 * 60);
    expect(first.passEnd, 14 * 60);
    expect(first.passDays, {5, 6});
    final second = setup.ways[1];
    expect(second.random, isTrue);
    expect(second.length.text, '128');
    expect(second.biometric, isTrue);
    for (final way in setup.ways) {
      way.dispose();
    }
  });

  test('a single saved way and a route wait come back as one form', () {
    final commitment = deviceCommitment();
    _level(commitment).unlock = BarrierStack(
      paths: [
        UnlockPath(id: passphrasePathId, password: PasswordPath()),
        UnlockPath(id: buddyPathId, buddy: BuddyPath(minApprovals: 1)),
        UnlockPath(id: waitPathId, wait: WaitPath(minutes: 15)),
      ],
    );
    final setup = rememberedSetup(commitment)!;
    expect(setup.delayId, '15');
    expect(setup.ways, hasLength(1));
    expect(setup.ways.single.passphrase, isTrue);
    expect(setup.ways.single.buddy, isTrue);
    expect(setup.ways.single.pass.text, isEmpty);
    setup.ways.single.dispose();
  });

  test('a waiting schedule is the last setup, and a code-only one is not', () {
    final older = deviceCommitment();
    _level(older)
      ..lowerDelayMinutes = 60
      ..unlock = BarrierStack(
        paths: [UnlockPath(id: passphrasePathId, password: PasswordPath())],
      );
    older.pendingActivation = PendingActivation(
      activateAtUnixMs: Int64(1_700_000_000_000),
      lowerDelayMinutes: 30,
      unlock: BarrierStack(
        routes: [
          UnlockRoute(
            id: 'way-1',
            steps: [
              UnlockPath(
                id: 'way-1.phrase',
                phrase: PhrasePath(phrase: 'Scheduled custom text'),
              ),
            ],
          ),
        ],
      ),
    );
    final scheduled = rememberedSetup(older)!;
    expect(scheduled.delayId, '30');
    expect(scheduled.ways.single.sentenceText.text, 'Scheduled custom text');
    expect(scheduled.ways.single.passphrase, isFalse);
    scheduled.ways.single.dispose();

    final code = deviceCommitment();
    _level(code)
      ..lowerDelayMinutes = 60
      ..unlock = BarrierStack(
        paths: [UnlockPath(id: passphrasePathId, password: PasswordPath())],
      );
    code.pendingActivation = PendingActivation(
      activateAtUnixMs: Int64(1_700_000_000_000),
      unlock: BarrierStack(
        paths: [
          UnlockPath(
            id: qrPathId,
            qrKey: QrKeyPath(keyHash: [1]),
          ),
        ],
      ),
    );
    final kept = rememberedSetup(code)!;
    expect(kept.delayId, '60');
    expect(kept.ways.single.passphrase, isTrue);
    kept.ways.single.dispose();
  });

  testWidgets(
    'the screen shows the last setup and does not turn protection on',
    (tester) async {
      final commitment = deviceCommitment();
      _level(commitment)
        ..lowerDelayMinutes = 240
        ..unlock = BarrierStack(
          routes: [
            UnlockRoute(
              id: 'way-1',
              steps: [
                UnlockPath(
                  id: 'way-1.phrase',
                  phrase: PhrasePath(phrase: 'I am choosing to wait'),
                ),
              ],
            ),
          ],
        );
      final turns = await _pump(tester, commitment);
      expect(find.text('I am choosing to wait'), findsOneWidget);
      expect(
        find.text('Off will take your custom text, then a 4 hour wait.'),
        findsOneWidget,
      );
      expect(find.text('Turn On Protection'), findsWidgets);
      expect(find.text('Schedule'), findsNothing);
      expect(
        tester
            .widget<LockinChip>(find.widgetWithText(LockinChip, 'Custom text'))
            .selected,
        isTrue,
      );
      expect(turns(), 0);
    },
  );

  testWidgets('a saved passphrase is selected and still has to be typed', (
    tester,
  ) async {
    final commitment = deviceCommitment();
    _level(commitment)
      ..lowerDelayMinutes = 0
      ..unlock = BarrierStack(
        paths: [UnlockPath(id: passphrasePathId, password: PasswordPath())],
      );
    final turns = await _pump(tester, commitment);
    expect(
      tester
          .widget<LockinChip>(find.widgetWithText(LockinChip, 'Passphrase'))
          .selected,
      isTrue,
    );
    expect(find.text('Off will take your passphrase.'), findsOneWidget);
    expect(
      tester
          .widget<LockinButton>(
            find.widgetWithText(LockinButton, 'Turn On Protection'),
          )
          .onPressed,
      isNull,
    );
    expect(turns(), 0);
  });

  testWidgets('a phone with no saved setup still starts at 1 hour', (
    tester,
  ) async {
    final turns = await _pump(tester, deviceCommitment());
    expect(find.text('Off will take a 1 hour wait.'), findsOneWidget);
    expect(
      tester
          .widget<LockinChip>(find.widgetWithText(LockinChip, 'Passphrase'))
          .selected,
      isFalse,
    );
    expect(turns(), 0);
  });
}

CommitmentLevel _level(Commitment commitment) {
  return commitment.levels.firstWhere((level) => level.id == deviceLockLevelId);
}

Future<int Function()> _pump(WidgetTester tester, Commitment commitment) async {
  var turns = 0;
  final repo = FakeCommitmentRepo()..current = commitment.writeToBuffer();
  repo.onTurnOn =
      ({
        required String passphrase,
        required bool buddy,
        required int delayMinutes,
        required int nowUnixMs,
        String sentence = '',
        String trustedSecret = '',
        int typedLength = 0,
        int passphraseWindowStart = -1,
        int passphraseWindowEnd = 0,
        int passphraseWindowDays = 0,
        int buddyWindowStart = -1,
        int buddyWindowEnd = 0,
        int buddyWindowDays = 0,
      }) async {
        turns += 1;
        return const EditResult.ok();
      };
  repo.onTurnOnWays = (Uint8List plan, int nowUnixMs) async {
    turns += 1;
    return const EditResult.ok();
  };
  repo.onScheduleProtection =
      (Uint8List plan, int activateAtUnixMs, int nowUnixMs) async {
        turns += 1;
        return const EditResult.ok();
      };
  await tester.pumpWidget(
    ProviderScope(
      overrides: [
        deviceRepoProvider.overrideWithValue(FakeDeviceRepo()),
        commitmentRepoProvider.overrideWithValue(repo),
        settingsClockProvider.overrideWithValue(() => 1700000000000),
      ],
      child: MaterialApp(theme: LockinTheme.dark(), home: const ProtectPage()),
    ),
  );
  await tester.pump();
  await tester.pump();
  return () => turns;
}
