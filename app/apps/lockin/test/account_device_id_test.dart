import 'dart:async';
import 'dart:typed_data';

import 'package:flutter/material.dart';
import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:lockin/buddy/buddy_channel.dart';
import 'package:lockin/buddy/buddy_provider.dart';
import 'package:lockin/data/providers.dart';
import 'package:lockin/settings/account_page.dart';
import 'package:lockin/settings/account_provider.dart';
import 'package:lockin_enforcer/lockin_enforcer.dart'
    show debugLinuxDesktopOverride;
import 'package:lockin_proto/lockin_proto.dart';
import 'package:lockin_ui/lockin_ui.dart';

import 'fakes/repo_fakes.dart';

void main() {
  testWidgets(
    'cold-start Android Account shows saved device ID before relay connects',
    (tester) async {
      const savedId = 'fln7vcwny5xcmfk3y5rao4geem';
      await tester.pumpWidget(
        ProviderScope(
          overrides: [
            commitmentRepoProvider.overrideWithValue(_FailingCommitmentRepo()),
            accountSavedEnrollmentProvider.overrideWithValue(
              () async => const SavedAccountEnrollment(
                deviceId: savedId,
                accountId: '998ee2f2e65439f9',
                customDisplayName: 'Pixel 11 Pro',
              ),
            ),
          ],
          child: MaterialApp(
            theme: LockinTheme.dark(),
            home: const AccountPage(),
          ),
        ),
      );
      await tester.pumpAndSettle();

      expect(find.text('Device ID'), findsOneWidget);
      expect(find.text(savedId), findsOneWidget);
      expect(find.text('Pixel 11 Pro'), findsOneWidget);
      expect(find.text('Account 998ee2f2…'), findsOneWidget);
      expect(find.text('Not registered with the relay'), findsNothing);
    },
  );

  testWidgets(
    'cold-start Android Account reloads when buddySessionProvider arrives',
    (tester) async {
      var enrollmentReads = 0;
      final container = ProviderContainer(
        overrides: [
          commitmentRepoProvider.overrideWithValue(_FailingCommitmentRepo()),
          accountSavedEnrollmentProvider.overrideWithValue(() async {
            enrollmentReads += 1;
            return enrollmentReads == 1
                ? null
                : const SavedAccountEnrollment(
                    deviceId: 'late-arrival-device-id',
                    accountId: 'acct1234567890',
                  );
          }),
        ],
      );
      addTearDown(container.dispose);

      await tester.pumpWidget(
        UncontrolledProviderScope(
          container: container,
          child: MaterialApp(
            theme: LockinTheme.dark(),
            home: const AccountPage(),
          ),
        ),
      );
      await tester.pumpAndSettle();

      expect(find.text('Not registered with the relay'), findsOneWidget);
      expect(enrollmentReads, 1);

      container.read(liveBuddySessionProvider.notifier).state = _StubChannel();
      await tester.pumpAndSettle();

      expect(enrollmentReads, 2);
      expect(find.text('late-arrival-device-id'), findsOneWidget);
      expect(find.text('Not registered with the relay'), findsNothing);
    },
  );

  testWidgets(
    'cold-start Linux Account shows device ID even when commitment read fails',
    (tester) async {
      debugLinuxDesktopOverride = true;
      addTearDown(() => debugLinuxDesktopOverride = null);
      const linuxDeviceId = '2vgk66hpcbfxfsaxewkv5vej2a';
      final completer = Completer<SyncStatusEvent>();

      await tester.pumpWidget(
        ProviderScope(
          overrides: [
            commitmentRepoProvider.overrideWithValue(_FailingCommitmentRepo()),
            accountLinuxSyncStatusProvider.overrideWithValue(
              () => completer.future,
            ),
            accountLinuxProfileProvider.overrideWithValue(
              () async => throw StateError('profile unavailable'),
            ),
            accountLinuxRecoveryProvider.overrideWithValue(
              () async => GetAccountRecoveryStatusResponse(),
            ),
            accountIdentityProvider.overrideWith(_NoopIdentityNotifier.new),
          ],
          child: MaterialApp(
            theme: LockinTheme.dark(),
            home: const AccountPage(),
          ),
        ),
      );
      await tester.pump();
      expect(find.text('Loading…'), findsOneWidget);
      expect(find.text('Not paired yet'), findsNothing);

      completer.complete(
        SyncStatusEvent(
          deviceId: linuxDeviceId,
          accountId: '998ee2f2e65439f9',
          displayName: 'cappx13',
          connected: true,
          linkedDeviceCount: 2,
          relayAddr: 'https://lockin.poplabs.dev',
        ),
      );
      await tester.pumpAndSettle();

      expect(find.text(linuxDeviceId), findsOneWidget);
      expect(find.text('cappx13'), findsOneWidget);
      expect(find.text('Not paired yet'), findsNothing);
    },
  );
}

class _FailingCommitmentRepo extends FakeCommitmentRepo {
  @override
  Future<Uint8List> read() async => throw StateError('commitment unavailable');
}

class _NoopIdentityNotifier extends AccountIdentityNotifier {
  @override
  AccountIdentityState build() => const AccountIdentityState();

  @override
  Future<void> refresh() async {}
}

class _StubChannel implements BuddyChannel {
  @override
  String? code;

  @override
  bool get devServer => false;

  @override
  bool get linked => false;

  @override
  bool get sharesAllowed => false;

  @override
  Future<void> approve({
    required String requestId,
    required int minutes,
  }) async {}

  @override
  Future<void> deny({required String requestId}) async {}

  @override
  Future<void> enterCode(String raw) async {}

  @override
  Future<void> push() async {}

  @override
  Future<void> showCode() async {}
}
