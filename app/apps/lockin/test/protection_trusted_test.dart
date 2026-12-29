import 'fakes/repo_fakes.dart';

import 'package:fixnum/fixnum.dart';
import 'package:flutter/material.dart';
import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:lockin/data/commitment_repo.dart';
import 'package:lockin/data/edit_result.dart';
import 'package:lockin/data/providers.dart';
import 'package:lockin/device/protection_facts.dart';
import 'package:lockin/main.dart';
import 'package:lockin/settings/clock.dart';
import 'package:lockin_enforcer/lockin_enforcer.dart';
import 'package:lockin_proto/lockin_proto.dart';

void main() {
  test('setup copy no longer offers a trusted secret as its own way', () {
    expect(
      setupSummary(passphrase: true, buddy: false, delayMinutes: 15),
      'Off will take your passphrase, then a 15 minute wait.',
    );
    expect(
      setupSummary(passphrase: false, buddy: false, delayMinutes: 60),
      'Off will take a 1 hour wait.',
    );

    final both = CommitmentLevel(
      lowerDelayMinutes: 60,
      unlock: BarrierStack(
        paths: [
          UnlockPath(id: passphrasePathId, password: PasswordPath()),
          UnlockPath(
            id: trustedPersonPathId,
            trustedPerson: TrustedPersonPath(),
          ),
          UnlockPath(id: buddyPathId, buddy: BuddyPath()),
        ],
      ),
    );
    expect(needsTrustedPerson(both), isTrue);
    expect(
      unlockSummary(both),
      "Turning it off takes your passphrase and buddy approval, or a trusted person's secret, then a 1 hour wait.",
    );

    final only = CommitmentLevel(
      lowerDelayMinutes: 60,
      unlock: BarrierStack(
        paths: [
          UnlockPath(
            id: trustedPersonPathId,
            trustedPerson: TrustedPersonPath(),
          ),
        ],
      ),
    );
    expect(
      unlockSummary(only),
      "Turning it off takes a trusted person's secret, then a 1 hour wait.",
    );
  });

  testWidgets('turn off enables on the trusted check alone', (tester) async {
    final on = deviceCommitment()..activeLevelId = deviceLockLevelId;
    for (final level in on.levels) {
      if (level.id != deviceLockLevelId) continue;
      level
        ..lowerDelayMinutes = 60
        ..unlock = BarrierStack(
          paths: [
            UnlockPath(id: passphrasePathId, password: PasswordPath()),
            UnlockPath(
              id: trustedPersonPathId,
              trustedPerson: TrustedPersonPath(),
            ),
          ],
        );
    }
    final commitments = FakeCommitmentRepo()..current = on.writeToBuffer();
    commitments.onCheckTrustedSecret = (
      secret,
      _, {
      utcOffsetMinutes = 0,
      routeId = '',
    }) async => secret == 'other door';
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
          if (trustedSecret != 'other door') {
            return const EditResult.refused('wrong_trusted_secret');
          }
          final next = Commitment.fromBuffer(commitments.current).deepCopy()
            ..pending = PendingLowering(
              toLevelId: offLevelId,
              requestedAtUnixMs: Int64(nowUnixMs),
              eligibleAtUnixMs: Int64(nowUnixMs + 60 * 60 * 1000),
            );
          commitments.current = next.writeToBuffer();
          return const EditResult.ok();
        };

    await tester.binding.setSurfaceSize(const Size(800, 1800));
    addTearDown(() => tester.binding.setSurfaceSize(null));
    await tester.pumpWidget(
      ProviderScope(
        overrides: [
          enforcerProvider.overrideWithValue(Enforcer()),
          deviceRepoProvider.overrideWithValue(FakeDeviceRepo()),
          commitmentRepoProvider.overrideWithValue(commitments),
          settingsClockProvider.overrideWithValue(() => 0),
        ],
        child: const LockinApp(),
      ),
    );
    await tester.pumpAndSettle();

    await tester.tap(find.text('Settings'));
    await tester.pumpAndSettle();
    await tester.tap(find.text('Device Protection'));
    await tester.pumpAndSettle();
    await tester.tap(find.text('Turn protection off'));
    await tester.pumpAndSettle();

    expect(
      find.text(
        "Turning it off takes your passphrase, or a trusted person's secret, then a 1 hour wait.",
      ),
      findsOneWidget,
    );
    final start = find.widgetWithText(FilledButton, 'Start the wait');
    expect(tester.widget<FilledButton>(start).onPressed, isNull);

    await tester.enterText(find.byType(TextField).at(1), 'other door');
    await tester.tap(find.text('Check').at(1));
    await tester.pumpAndSettle();

    expect(find.text('Checked on this phone.'), findsOneWidget);
    expect(
      find.text('The one you set when protection turned on.'),
      findsOneWidget,
    );
    expect(tester.widget<FilledButton>(start).onPressed, isNotNull);
  });
}
