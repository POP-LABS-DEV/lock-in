import 'package:flutter/material.dart';
import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:lockin/data/providers.dart';
import 'package:lockin/device/device_owner_protection_page.dart';
import 'package:lockin/settings/decommission_page.dart';
import 'package:lockin_proto/lockin_proto.dart';
import 'package:lockin_ui/lockin_ui.dart';

import 'fakes/repo_fakes.dart';

void main() {
  test('wait labels format days, hours, and zero cleanly', () {
    expect(waitLabel(60), '1 hour');
    expect(waitLabel(1440), '1 day');
    expect(waitLabel(0), 'No wait');
  });

  testWidgets(
    'confirm screen shows read-only wait & barrier without inline editor',
    (tester) async {
      var confirmed = false;
      await tester.pumpWidget(
        MaterialApp(
          theme: LockinTheme.dark(),
          home: DecommissionScreen(
            kind: DecommissionKind.confirm,
            waitLabel: '1 hour',
            waitBreakdown: 'Mirrors your general protection (1 hour)',
            protectionSummary: 'Follows general protection',
            onConfirm: () => confirmed = true,
          ),
        ),
      );
      expect(find.text('Remove device owner'), findsOneWidget);
      expect(find.text('EXTRA DEVICE OWNER LAYER'), findsNothing);
      expect(find.text('1 hour'), findsOneWidget);
      expect(find.text('Follows general protection'), findsOneWidget);
      await tester.tap(find.text('Start the wait'));
      expect(confirmed, isTrue);
    },
  );

  testWidgets(
    'DeviceOwnerProtectionPage edits full ways when protection is off',
    (tester) async {
      final commitment = Commitment(
        activeLevelId: 'off',
        levels: [
          CommitmentLevel(id: 'off', title: 'Off', rank: 0),
          CommitmentLevel(id: 'device-lock', title: 'Device Lock', rank: 1),
        ],
      );
      final commitments = FakeCommitmentRepo()
        ..current = commitment.writeToBuffer();
      final policy = FakePolicyRepo()
        ..bundle = PolicyBundle(commitment: commitment).writeToBuffer();

      await tester.pumpWidget(
        ProviderScope(
          overrides: [
            commitmentRepoProvider.overrideWithValue(commitments),
            policyRepoProvider.overrideWithValue(policy),
          ],
          child: MaterialApp(
            theme: LockinTheme.dark(),
            home: DeviceOwnerProtectionPage(onBack: () {}),
          ),
        ),
      );
      await tester.pumpAndSettle();

      expect(find.text('Device Owner Protection'), findsOneWidget);
      expect(find.text('TO REMOVE DEVICE OWNER'), findsOneWidget);
      expect(find.text('Way 1'), findsOneWidget);
      expect(find.text('Passphrase'), findsOneWidget);
      expect(find.text('Custom text'), findsOneWidget);
      expect(find.text('Random'), findsOneWidget);

      await tester.tap(find.text('Custom text'));
      await tester.pump();
      await tester.enterText(
        find.byType(TextField).first,
        'my dedicated device owner text',
      );
      await tester.pump();
      await tester.tap(find.text('Save Device Owner Protection'));
      await tester.pumpAndSettle();

      final saved = PolicyBundle.fromBuffer(policy.bundle);
      final off = saved.commitment.levels.firstWhere((l) => l.id == 'off');
      expect(off.decommissionUnlock.routes, isNotEmpty);
      expect(
        off.decommissionUnlock.routes.first.steps.first.phrase.phrase,
        'my dedicated device owner text',
      );
    },
  );

  testWidgets(
    'DeviceOwnerProtectionPage is read-only while general protection is on',
    (tester) async {
      final commitment = Commitment(
        activeLevelId: 'device-lock',
        levels: [
          CommitmentLevel(id: 'off', title: 'Off', rank: 0),
          CommitmentLevel(
            id: 'device-lock',
            title: 'Device Lock',
            rank: 1,
            decommissionDelayMinutes: 1440,
            decommissionUnlock: BarrierStack(
              routes: [
                UnlockRoute(
                  id: 'way-1',
                  steps: [
                    UnlockPath(
                      id: 'way-1.passphrase',
                      password: PasswordPath(),
                    ),
                  ],
                ),
              ],
            ),
          ),
        ],
      );
      final commitments = FakeCommitmentRepo()
        ..current = commitment.writeToBuffer();
      final policy = FakePolicyRepo()
        ..bundle = PolicyBundle(commitment: commitment).writeToBuffer();

      await tester.pumpWidget(
        ProviderScope(
          overrides: [
            commitmentRepoProvider.overrideWithValue(commitments),
            policyRepoProvider.overrideWithValue(policy),
          ],
          child: MaterialApp(
            theme: LockinTheme.dark(),
            home: DeviceOwnerProtectionPage(onBack: () {}),
          ),
        ),
      );
      await tester.pumpAndSettle();

      expect(find.text('Locked while protection is on'), findsOneWidget);
      expect(
        find.text(
          'Turn off general protection to add, change, or clear Device Owner protection.',
        ),
        findsOneWidget,
      );
      expect(find.text('Save Device Owner Protection'), findsNothing);
    },
  );

  testWidgets('the waiting screen can cancel', (tester) async {
    var cancelled = false;
    await tester.pumpWidget(
      MaterialApp(
        theme: LockinTheme.dark(),
        home: DecommissionScreen(
          kind: DecommissionKind.waiting,
          remaining: '58 minutes left',
          onCancel: () => cancelled = true,
        ),
      ),
    );
    await tester.tap(find.text('Cancel'));
    expect(cancelled, isTrue);
  });

  testWidgets('the code screen does not expose a reset action', (tester) async {
    await tester.pumpWidget(
      const MaterialApp(home: EmergencyCodeScreen(code: '482913')),
    );
    expect(find.text('4'), findsWidgets);
    expect(find.text('8'), findsWidgets);
    expect(find.text('2'), findsOneWidget);
    expect(find.text('9'), findsOneWidget);
    expect(find.text('1'), findsOneWidget);
    expect(find.text('3'), findsOneWidget);
    expect(
      find.text('Give this code to an admin. They sign it on their side.'),
      findsOneWidget,
    );
    expect(find.text('Copy code'), findsOneWidget);
    expect(find.text('Cancel'), findsNothing);
    expect(find.text('Start the wait'), findsNothing);
    expect(find.text('Request a code'), findsNothing);
    expect(find.text('Turn protection off'), findsNothing);
  });
}
