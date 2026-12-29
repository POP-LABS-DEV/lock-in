import 'package:flutter_test/flutter_test.dart';
import 'package:lockin/rules/save_flow.dart';
import 'package:lockin_proto/lockin_proto.dart';
import 'package:lockin_ui/lockin_ui.dart';

void main() {
  test('morning gym schedule + outside place round-trips cleanly', () {
    const draft = RuleDraft(
      id: 'gym-morning',
      title: 'Morning Gym',
      when: 1,
      days: {0, 1, 2, 3, 4},
      startMinute: 6 * 60,
      endMinute: 8 * 60,
      locationPlaceIds: {'gym'},
      locationMode: LocationRuleMode.outsideAll,
      locationFailClosed: true,
    );

    final flow = flowFromDraft(draft);
    expect(flow.hasGate(), isTrue);
    expect(flow.gate.whichKind(), Gate_Kind.all);
    expect(flow.gate.all.gates, hasLength(2));

    final restored = draftFromFlow(flow);
    expect(restored.when, 1);
    expect(restored.startMinute, 6 * 60);
    expect(restored.endMinute, 8 * 60);
    expect(restored.locationPlaceIds, {'gym'});
    expect(restored.locationMode, LocationRuleMode.outsideAll);
    expect(restored.locationFailClosed, isTrue);
    expect(restored.signals, isEmpty);
  });

  test('location daily dwell goal round-trips cleanly', () {
    const draft = RuleDraft(
      id: 'gym-dwell',
      title: 'Gym 30m Goal',
      when: 0,
      locationPlaceIds: {'gym'},
      locationMode: LocationRuleMode.dwellGoal,
      locationDwellMinutes: 30,
      locationFailClosed: false,
    );

    final flow = flowFromDraft(draft);
    final restored = draftFromFlow(flow);
    expect(restored.locationPlaceIds, {'gym'});
    expect(restored.locationMode, LocationRuleMode.dwellGoal);
    expect(restored.locationDwellMinutes, 30);
    expect(restored.locationFailClosed, isFalse);
  });

  test(
    'network condition with unknown wifi, offline, and invert round-trips',
    () {
      const draft = RuleDraft(
        id: 'net-rule',
        title: 'Office Only',
        when: 0,
        networkIds: {'wifi:Office', 'cellular:any'},
        networkIncludeUnknownWifi: true,
        networkIncludeOffline: true,
        networkMode: NetworkRuleMode.notOnAny,
        networkFailClosed: true,
      );

      final flow = flowFromDraft(draft);
      final restored = draftFromFlow(flow);
      expect(restored.networkIds, {'wifi:Office', 'cellular:any'});
      expect(restored.networkIncludeUnknownWifi, isTrue);
      expect(restored.networkIncludeOffline, isTrue);
      expect(restored.networkMode, NetworkRuleMode.notOnAny);
      expect(restored.networkFailClosed, isTrue);
    },
  );

  test('bluetooth disconnected fail-closed round-trips cleanly', () {
    const draft = RuleDraft(
      id: 'car-audio',
      title: 'Car Only Audio',
      when: 0,
      bluetoothDeviceIds: {'bt:AA:BB:CC:DD:EE:FF'},
      bluetoothMode: BluetoothRuleMode.disconnectedAll,
      bluetoothFailClosed: true,
    );

    final flow = flowFromDraft(draft);
    final restored = draftFromFlow(flow);
    expect(restored.bluetoothDeviceIds, {'bt:AA:BB:CC:DD:EE:FF'});
    expect(restored.bluetoothMode, BluetoothRuleMode.disconnectedAll);
    expect(restored.bluetoothFailClosed, isTrue);
  });

  test(
    'goal unlock, launch count, rolling media, and per-target pool round-trip',
    () {
      const goalDraft = RuleDraft(
        id: 'anki-goal',
        title: 'Anki First',
        when: 2,
        limitMinutes: 30,
        quotaMetric: QuotaMetric.QUOTA_METRIC_FOREGROUND_MINUTES,
        quotaWindow: QuotaWindow.QUOTA_WINDOW_DAY,
        quotaDirection: QuotaDirection.QUOTA_DIRECTION_NOT_REACHED,
        goalTargets: [RuleTarget(name: 'Anki', package: 'com.ichi2.anki')],
      );
      final goalRestored = draftFromFlow(flowFromDraft(goalDraft));
      expect(goalRestored.when, 2);
      expect(goalRestored.limitMinutes, 30);
      expect(
        goalRestored.quotaDirection,
        QuotaDirection.QUOTA_DIRECTION_NOT_REACHED,
      );
      expect(goalRestored.goalTargets.map((t) => t.package), [
        'com.ichi2.anki',
      ]);

      const mediaDraft = RuleDraft(
        id: 'media-rolling',
        title: 'Rolling Audio Cap',
        when: 2,
        limitMinutes: 45,
        quotaWindow: QuotaWindow.QUOTA_WINDOW_ROLLING,
        quotaRollingMinutes: 120,
        quotaCountMedia: true,
      );
      final mediaRestored = draftFromFlow(flowFromDraft(mediaDraft));
      expect(mediaRestored.quotaWindow, QuotaWindow.QUOTA_WINDOW_ROLLING);
      expect(mediaRestored.quotaRollingMinutes, 120);
      expect(mediaRestored.quotaCountMedia, isTrue);
      expect(mediaRestored.quotaPool, QuotaPool.QUOTA_POOL_UNSPECIFIED);

      const opensDraft = RuleDraft(
        id: 'opens-day',
        title: 'Max 5 Opens Per App',
        when: 2,
        limitMinutes: 5,
        quotaMetric: QuotaMetric.QUOTA_METRIC_OPENS,
        quotaWindow: QuotaWindow.QUOTA_WINDOW_DAY,
        quotaPool: QuotaPool.QUOTA_POOL_PER_TARGET,
      );
      final opensRestored = draftFromFlow(flowFromDraft(opensDraft));
      expect(opensRestored.quotaMetric, QuotaMetric.QUOTA_METRIC_OPENS);
      expect(opensRestored.quotaPool, QuotaPool.QUOTA_POOL_PER_TARGET);
    },
  );
}
