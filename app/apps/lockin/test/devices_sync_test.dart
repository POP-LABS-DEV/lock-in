import 'fakes/repo_fakes.dart';

import 'dart:io';

import 'package:fixnum/fixnum.dart';
import 'package:flutter/material.dart' hide Flow;
import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:lockin/buddy/buddy_provider.dart';
import 'package:lockin/buddy/session.dart';
import 'package:lockin/data/providers.dart';
import 'package:lockin/relay/devices.dart';
import 'package:lockin/relay/sync_icon.dart';
import 'package:lockin/relay/envelope.dart';
import 'package:lockin/settings/devices_page.dart';
import 'package:lockin_proto/lockin_proto.dart';

import 'support/local_relay.dart';

void main() {
  testWidgets(
    'DevicesPage displays Backup section and syncs/restores from server',
    (tester) async {
      final relay = await tester.runAsync(() => startRelay());
      final crypto = await tester.runAsync(() => EnvelopeHelper.start());
      final tempDir = await tester.runAsync(
        () => Directory.systemTemp.createTemp('lockin-device-sync-'),
      );
      try {
        final session = await tester.runAsync(
          () => BuddySession.attach(
            client: relay!,
            crypto: crypto!,
            directory: tempDir!.path,
          ),
        );
        expect(session!.deviceLink, isNotNull);

        final fakeRepo = FakePolicyRepo()
          ..bundle = PolicyBundle(
            flows: [Flow(id: 'flow-test-1', title: 'Test Block Rule')],
          ).writeToBuffer();

        await tester.pumpWidget(
          ProviderScope(
            overrides: [
              buddySessionProvider.overrideWithValue(session),
              policyRepoProvider.overrideWithValue(fakeRepo),
            ],
            child: const MaterialApp(home: DevicesPage()),
          ),
        );
        await tester.pumpAndSettle();

        expect(find.text('Sync now'), findsOneWidget);
        expect(find.text('Pull latest'), findsOneWidget);
        expect(find.text('Send account key'), findsNothing);
        expect(find.text('ACCOUNT KEY'), findsNothing);

        // 1. Sync rules to server
        await tester.runAsync(() async {
          await tester.tap(find.text('Sync now'));
          for (var i = 0; i < 50; i++) {
            await Future<void>.delayed(const Duration(milliseconds: 50));
            if (find
                .textContaining('Synced version 1 to server')
                .evaluate()
                .isNotEmpty) {
              break;
            }
          }
        });
        await tester.pump();

        expect(
          find.textContaining('Synced version 1 to server (1 rules).'),
          findsOneWidget,
        );

        // 2. Clear local bundle
        fakeRepo.bundle = PolicyBundle().writeToBuffer();
        expect(PolicyBundle.fromBuffer(fakeRepo.bundle).flows.isEmpty, isTrue);

        // 3. Restore rules from server
        await tester.runAsync(() async {
          await tester.tap(find.text('Pull latest'));
          for (var i = 0; i < 50; i++) {
            await Future<void>.delayed(const Duration(milliseconds: 50));
            if (find
                .textContaining('Restored version 1')
                .evaluate()
                .isNotEmpty) {
              break;
            }
          }
        });
        await tester.pump();

        expect(
          find.textContaining('Restored version 1 (1 rules, 0 profiles).'),
          findsOneWidget,
        );
        final restored = PolicyBundle.fromBuffer(fakeRepo.bundle);
        expect(restored.flows.single.id, 'flow-test-1');
        expect(restored.flows.single.title, 'Test Block Rule');
      } finally {
        await tester.runAsync(() async {
          if (tempDir != null && tempDir.existsSync()) {
            await tempDir.delete(recursive: true);
          }
          await relay?.close();
          await crypto?.close();
        });
      }
      // The relay's HTTP/2 connect timer is on the fake clock and outlives close.
      await tester.pump(const Duration(milliseconds: 50));
    },
  );

  test('DeviceLink syncRuntimeState round-trips live Lychnikon prayer facts via StateBlob', () async {
    final relay = await startRelay();
    final crypto = await EnvelopeHelper.start();
    final dir = await Directory.systemTemp.createTemp('lockin-facts-sync-');
    try {
      final session = await BuddySession.attach(
        client: relay,
        crypto: crypto,
        directory: dir.path,
      );
      final link = session.deviceLink!;

      SignalValue boolSig(String id, bool v, int at) => SignalValue(
        extensionId: DeviceLink.lychnikonExtensionId,
        signalId: id,
        value: Value(boolValue: v),
        observedAtUnixMs: Int64(at),
      );

      // An empty proto3 runtime state (0-byte plaintext) must seal and open cleanly.
      final empty = await link.syncRuntimeState(
        SyncedRuntimeState(),
        nowUnixMs: 900,
      );
      expect(empty.version, 1);
      expect(empty.state.signals, isEmpty);

      // Push initial open prayers from phone on top of empty v1.
      final first = await link.syncRuntimeState(
        SyncedRuntimeState(
          signals: [
            boolSig('morning_enabled', true, 1000),
            boolSig('morning_done', false, 1000),
            boolSig('readings_enabled', true, 1000),
            boolSig('readings_done', false, 1000),
          ],
        ),
        nowUnixMs: 1500,
      );
      expect(first.version, 2);
      expect(first.state.signals.length, 4);
      expect(
        summarizeRuntimeFacts(first.state.signals),
        'Morning prayers open · Readings open · 4 facts',
      );

      // No-op sync does not bump relay version.
      final noop = await link.syncRuntimeState(first.state, nowUnixMs: 1600);
      expect(noop.version, 2);

      // Completing morning prayers bumps version and merges LWW.
      final updated = await link.syncRuntimeState(
        SyncedRuntimeState(signals: [boolSig('morning_done', true, 2000)]),
        nowUnixMs: 2500,
      );
      expect(updated.version, 3);
      expect(updated.state.signals.length, 4);
      expect(
        summarizeRuntimeFacts(updated.state.signals),
        'Morning prayers done · Readings open · 4 facts',
      );

      // SyncedDeviceApps round-trip merges phone + desktop inventories per device.
      final phoneApps = DeviceAppInventory(
        deviceId: link.deviceId,
        displayName: 'Pixel 11 Pro',
        platform: Platform.PLATFORM_ANDROID,
        updatedAtUnixMs: Int64(3000),
        apps: [
          SyncedAppEntry(
            appId: 'com.discord',
            label: 'Discord',
            icon: const [1, 2, 3, 4],
          ),
          SyncedAppEntry(
            appId: 'com.msob7y.namida',
            label: 'Namida',
            icon: List<int>.filled(syncedIconMaxBytes + 1, 9),
          ),
        ],
      );
      final syncedApps = await link.syncDeviceApps(phoneApps, nowUnixMs: 3000);
      expect(syncedApps.version, 1);
      expect(
        syncedApps.apps.byDevice[link.deviceId]?.displayName,
        'Pixel 11 Pro',
      );
      final stored = syncedApps.apps.byDevice[link.deviceId]!.apps;
      expect(stored.length, 2);
      expect(
        stored.firstWhere((app) => app.appId == 'com.discord').icon,
        const [1, 2, 3, 4],
      );
      expect(
        stored.firstWhere((app) => app.appId == 'com.msob7y.namida').icon,
        isEmpty,
      );

      // Steady-state re-sync of unchanged device apps does not bump relay version.
      final appsNoop = await link.syncDeviceApps(phoneApps, nowUnixMs: 4000);
      expect(appsNoop.version, 1);

      // SyncedDayUsage round-trip preserves per-device daily usage counters.
      final dayUsage = await link.syncDayUsage('2026-11-28', [
        UsageCounter(
          selector: SelectorRef(
            extensionId: 'lockin.builtin.apps',
            kind: 'app',
            key: 'com.discord',
          ),
          foregroundMsDay: Int64(600000),
          opensDay: 4,
        ),
      ], nowUnixMs: 3000);
      expect(dayUsage.version, 1);
      expect(dayUsage.usage.usageDay, '2026-11-28');
      expect(
        dayUsage.usage.byDevice[link.deviceId]?.counters.single.foregroundMsDay,
        Int64(600000),
      );
      final cachedDays = await link.loadCachedUsageDays();
      expect(cachedDays, hasLength(1));
      expect(cachedDays.single.usageDay, '2026-11-28');

      // SyncedBuddyVault round-trip stores and merges paired buddy signers.
      final vault = await link.syncBuddyVault(
        SyncedBuddyVault(
          links: [
            SyncedBuddyLink(
              partnershipId: 'p-1',
              partnerDisplayName: 'Alex',
              partnerEd25519PublicKey: List<int>.filled(32, 7),
              lamport: Int64(1),
              originDeviceId: link.deviceId,
            ),
          ],
        ),
      );
      expect(vault.version, 1);
      expect(vault.vault.links.single.partnershipId, 'p-1');

      // Cross-device rule toggle propagation + zero-write steady state:
      // Phone starts with browser-extension OFF (lamport 0).
      final phoneBefore = PolicyBundle(
        revision: Int64(1),
        flows: [Flow(id: 'browser-extension', enabled: false)],
      );
      final initialPush = await link.syncPolicyBundle(phoneBefore);
      expect(initialPush.version, 1);

      // PC toggles browser-extension ON with Lamport clock 1 and syncs to relay.
      final pcEdited = PolicyBundle(
        revision: Int64(2),
        flows: [Flow(id: 'browser-extension', enabled: true)],
        clocks: [
          ItemClock(
            itemId: 'browser-extension',
            kind: ItemKind.ITEM_KIND_FLOW,
            lamport: Int64(1),
            originDeviceId: 'pc-device',
          ),
        ],
      );
      final pcPush = await link.syncPolicyBundle(pcEdited);
      expect(pcPush.version, 2);
      expect(pcPush.bundle.flows.single.enabled, isTrue);

      // Phone refreshes against relay: receives PC's toggle (changedLocally: true)
      // WITHOUT bumping relay self_blob version (zero-write no-op on server!).
      final phonePull = await link.syncPolicyBundle(phoneBefore);
      expect(phonePull.version, 2);
      expect(phonePull.changedLocally, isTrue);
      expect(phonePull.bundle.flows.single.enabled, isTrue);
      expect(phonePull.bundle.clocks.single.lamport, Int64(1));

      // Second steady-state sync is a complete no-op (version stays 2, changedLocally false).
      final steady = await link.syncPolicyBundle(phonePull.bundle);
      expect(steady.version, 2);
      expect(steady.changedLocally, isFalse);

      // Guarded sync must NEVER write stale remote state over a concurrent local edit:
      // simulate a local rule toggle occurring mid-flight during attempt 0.
      var localBundle = PolicyBundle(
        revision: Int64(2),
        flows: [Flow(id: 'browser-extension', enabled: true)],
        clocks: [
          ItemClock(
            itemId: 'browser-extension',
            kind: ItemKind.ITEM_KIND_FLOW,
            lamport: Int64(1),
            originDeviceId: 'pc-device',
          ),
        ],
      );
      var readCount = 0;
      var writeCount = 0;
      final guarded = await link.syncPolicyBundleGuarded(
        readLocal: () async {
          readCount++;
          final snap = localBundle.deepCopy();
          if (readCount == 1) {
            // User toggles browser-extension OFF locally while sync #1 is in flight!
            link.noteLocalEdit();
            // A real toggle stamps the edit time. Without one, an older on
            // that also has no time is the stricter copy and would be written
            // back over this off.
            localBundle = PolicyBundle(
              revision: Int64(3),
              flows: [Flow(id: 'browser-extension', enabled: false)],
              clocks: [
                ItemClock(
                  itemId: 'browser-extension',
                  kind: ItemKind.ITEM_KIND_FLOW,
                  lamport: Int64(2),
                  originDeviceId: link.deviceId,
                  updatedAtUnixMs: Int64(1_700_000_000_000),
                ),
              ],
            );
          }
          return snap;
        },
        writeLocal: (merged) async {
          writeCount++;
          localBundle = merged;
        },
      );
      expect(readCount, 2);
      expect(writeCount, 0);
      expect(guarded, isNotNull);
      expect(guarded!.bundle.flows.single.enabled, isFalse);
      expect(localBundle.flows.single.enabled, isFalse);
    } finally {
      if (dir.existsSync()) await dir.delete(recursive: true);
      await relay.close();
      await crypto.close();
    }
  });
}
